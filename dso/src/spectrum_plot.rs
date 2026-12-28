//! Calibrated, one-sided dBV RMS spectrum and scrolling time-frequency history.
//! Each displayed column keeps the extrema of every FFT bin that falls into it.
use super::surface_plot::{ring_slot, SpectrumView, StripOrder};
use super::{rectangle, DrawWaterfall, DrawSpectrumTrace, DsoPlot};
use crate::{capture::{Channel, Coupling, Frame, TriggerStatus}, readout::{rewrite, Quantity}, spectrum::{CompareMode, Comparison, Spectrum}};
use makepad_widgets::{makepad_platform::smallvec::{smallvec, SmallVec}, *};
use std::fmt::{self, Display};
use crate::host::Instant;

const RANGE_DB: f32 = 100.0;
const NO_ENERGY_DB: f32 = -1000.0;
const MAX_TEXTURE_PIXELS: usize = 4096;

fn image_dimensions(width: usize, height: usize, horizontal: bool, desktop: bool) -> (usize, usize) {
    let frequency = if horizontal { height } else { width };
    let acquisitions = if horizontal { width.clamp(2, MAX_TEXTURE_PIXELS) } else if desktop { 192 } else { 96 };
    (frequency.clamp(2, MAX_TEXTURE_PIXELS), acquisitions)
}

// DC and Nyquist own the first and last pixels. Every bin between them is
// assigned to a frequency bucket; a narrow peak survives even at 1 pixel wide.
fn frequency_maxima(bins: &[f32], pixels: &mut [f32], accumulate: bool) {
    let last = bins.len() - 1;
    let width = pixels.len();
    if !accumulate { pixels.fill(NO_ENERGY_DB); }
    if width > last {
        // A sparse FFT uses the nearest measured frequency in between bin
        // centers, rather than inserting an energy floor in empty pixels.
        for (x, dest) in pixels.iter_mut().enumerate() {
            let nearest = (((x as f64 + 0.5) * last as f64 / width as f64).round() as usize).min(last);
            if bins[nearest].is_finite() { *dest = dest.max(bins[nearest]); }
        }
    }
    for (k, &db) in bins.iter().enumerate() {
        if db.is_finite() {
            let x = ((k as u64 * width as u64) / last as u64).min(width as u64 - 1) as usize;
            pixels[x] = pixels[x].max(db);
        }
    }
}

// A sweep occupies whole physical rows, so one dirty rectangle uploads every
// FFT bin (including Nyquist) without touching another acquisition.
const FLYOUT_ATLAS_WIDTH: usize = 1024;

struct FlyoutAtlas {
    bins: usize,
    width: usize,
    rows_per_sweep: usize,
}

impl FlyoutAtlas {
    fn new(bins: usize) -> Self {
        let width = bins.min(FLYOUT_ATLAS_WIDTH);
        Self { bins, width, rows_per_sweep: bins.div_ceil(width) }
    }

    fn geometry(&self, cx: &mut Cx) -> Geometry {
        let (vertices, indices) = flyout_strip(self.bins);
        let geometry = Geometry::new(cx);
        geometry.update(cx, indices, vertices);
        geometry
    }

    fn store(&self, texels: &mut [f32], slot: usize, bins: &[f32]) {
        let start = slot * self.rows_per_sweep * self.width;
        texels[start..start + self.bins].copy_from_slice(bins);
    }
}

// An indexed quad connects equal-frequency samples in neighboring FFTs.
// The positions in the static mesh identify bins; the shader fetches dBV.
fn flyout_strip(bins: usize) -> (Vec<f32>, Vec<u32>) {
    let mut vertices = Vec::with_capacity(4 * bins);
    let mut indices = Vec::with_capacity(6 * (bins - 1));
    for bin in 0..bins {
        vertices.extend_from_slice(&[bin as f32, 0.0, bin as f32, 1.0]);
        if bin + 1 < bins {
            let i = 2 * bin as u32;
            indices.extend_from_slice(&[i, i + 1, i + 2, i + 2, i + 1, i + 3]);
        }
    }
    (vertices, indices)
}

// Trace each sweep once, keeping both extrema at their original frequencies
// in every physical panel column. The same edge is shared by the surfaces on
// either side of it, at the same native resolution throughout the history.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Knot { bin: usize, db: f32 }

fn panel_edge(bins: &[f32], columns: usize, knots: &mut Vec<Knot>) {
    knots.clear();
    let mut push = |bin: usize| {
        if knots.last().is_none_or(|k| k.bin != bin) { knots.push(Knot { bin, db: bins[bin] }); }
    };
    if bins.len() <= 2 * columns {
        for k in 0..bins.len() { push(k); }
        return;
    }
    push(0);
    let last = bins.len() - 1;
    for x in 0..columns {
        let a = (x * last).div_ceil(columns);
        let b = if x+1 == columns { bins.len() } else { ((x+1) * last).div_ceil(columns) };
        let (mut low, mut high) = (a, a);
        for k in a+1..b {
            if bins[k] < bins[low] { low = k; }
            if bins[k] > bins[high] { high = k; }
        }
        push(low.min(high));
        push(low.max(high));
    }
    push(last);
}

// Join the two ordered edges with a triangle each time one advances. This
// avoids evaluating a second vertex on the far edge for every near-edge
// extremum and makes neighboring ribbons meet along the exact same polyline.
fn panel_ribbon(near: &[Knot], far: &[Knot], indices: &mut Vec<u32>, vertices: &mut Vec<f32>) {
    for (edge, sign) in [(near, 1.), (far, -1.)] {
        for k in edge { vertices.extend_from_slice(&[sign * (k.bin+1) as f32, k.db]); }
    }
    let offset = near.len() as u32;
    let (mut n, mut f) = (0, 0);
    while n+1 < near.len() || f+1 < far.len() {
        let (i, j) = (n as u32, offset+f as u32);
        if f+1 == far.len() || n+1 < near.len() && near[n+1].bin <= far[f+1].bin {
            indices.extend_from_slice(&[i, j, i+1]);
            n += 1;
        } else {
            indices.extend_from_slice(&[i, j, j+1]);
            f += 1;
        }
    }
}

// Keep the panel's extrema mesh in a single buffer. Each acquisition
// replaces one ribbon, and only the index order changes on a ring wrap.
struct PanelRibbons {
    columns: usize,
    stride: usize,
    slot_vertices: usize,
    previous: Vec<Knot>,
    current: Vec<Knot>,
    geometry: Geometry,
    by_slot: Vec<Vec<u32>>,
    order: StripOrder,
    vertices: Vec<f32>,
    /// Sweeps since the strips were last put in order.
    fresh: usize,
}

impl PanelRibbons {
    fn new(cx: &mut Cx, columns: usize, bins: usize, capacity: usize) -> Self {
        let geometry = Geometry::new(cx);
        let slot_vertices = 2 * bins.min(2 * columns + 2);
        geometry.resize_vertices_f32(cx, capacity * slot_vertices * 2);
        Self { columns, stride: bins.next_power_of_two(), slot_vertices, geometry,
            previous: Vec::new(), current: Vec::new(), by_slot: vec![Vec::new(); capacity],
            order: StripOrder::new(3 * slot_vertices, capacity), vertices: Vec::new(), fresh: 0 }
    }

    fn deposit(&mut self, cx: &mut Cx, slot: usize, bins: &[f32]) {
        panel_edge(bins, self.columns, &mut self.current);
        if !self.previous.is_empty() {
            let indices = &mut self.by_slot[slot];
            indices.clear();
            self.vertices.clear();
            panel_ribbon(&self.current, &self.previous, indices, &mut self.vertices);
            let base = slot * self.slot_vertices;
            for index in indices { *index += base as u32; }
            // Sign selects the edge. A power-of-two stride keeps slot and
            // original bin exactly separable in the vertex shader.
            for v in self.vertices.chunks_exact_mut(2) {
                v[0] += v[0].signum() * (slot * self.stride) as f32;
            }
            self.geometry.update_vertex_slice_f32(cx, base * 2, &self.vertices);
            self.fresh += 1;
        }
        std::mem::swap(&mut self.current, &mut self.previous);
    }

    fn batch(&mut self, cx: &mut Cx, next: usize, count: usize) -> GeometryId {
        if self.fresh > 0 {
            let by_slot = &self.by_slot;
            self.order.lay(cx, &self.geometry, count.saturating_sub(1), self.fresh == 1,
                |rank, indices| indices.extend_from_slice(&by_slot[ring_slot(next, by_slot.len(), rank)]));
            self.fresh = 0;
        }
        self.geometry.geometry_id()
    }
}

enum FlyoutStorage {
    Atlas(Texture, Geometry),
    Ribbons(PanelRibbons),
}

struct FlyoutRows {
    atlas: FlyoutAtlas,
    storage: FlyoutStorage,
    capacity: usize,
    next: usize,
    occupied: usize,
}

impl FlyoutRows {
    fn new(cx: &mut Cx, bins: usize, capacity: usize, panel_columns: Option<usize>) -> Self {
        let atlas = FlyoutAtlas::new(bins);
        let storage = if let Some(columns) = panel_columns {
            FlyoutStorage::Ribbons(PanelRibbons::new(cx, columns, bins, capacity))
        } else {
            let height = capacity * atlas.rows_per_sweep;
            FlyoutStorage::Atlas(Texture::new_with_format(cx, TextureFormat::VecRf32 {
                width: atlas.width, height, data: Some(vec![f32::NEG_INFINITY; atlas.width * height]),
                updated: TextureUpdated::Full,
            }), atlas.geometry(cx))
        };
        Self { storage, atlas, capacity, next: 0, occupied: 0 }
    }

    fn deposit(&mut self, cx: &mut Cx, bins: &[f32]) {
        let slot = self.next;
        self.next = (slot + 1) % self.capacity;
        self.occupied = (self.occupied + 1).min(self.capacity);
        match &mut self.storage {
            FlyoutStorage::Ribbons(ribbons) => ribbons.deposit(cx, slot, bins),
            FlyoutStorage::Atlas(texture, _) => {
                let mut texels = texture.take_vec_f32(cx);
                self.atlas.store(&mut texels, slot, bins);
                let rows = self.atlas.rows_per_sweep;
                let dirty = RectUsize::new(PointUsize::new(0, slot * rows), SizeUsize::new(self.atlas.width, rows));
                texture.put_back_vec_f32(cx, texels, Some(dirty));
            }
        }
    }
}

impl DrawWaterfall {
    fn fft_strips(&mut self, cx: &mut Cx2d, rect: Rect, texture: &Texture, geometry: &Geometry, atlas: &FlyoutAtlas,
        next: usize, slots: usize, count: usize)
    {
        self.draw_vars.geometry_id = Some(geometry.geometry_id());
        let dy = 1.0 / (slots * atlas.rows_per_sweep) as f32;
        let bias = (1.0 - atlas.rows_per_sweep as f32) * 0.5 * dy;
        self.draw_vars.set_uniform(cx, id!(atlas_pixel), &[1.0 / atlas.width as f32, dy, bias]);
        self.draw_vars.set_texture(0, texture);
        self.strips(cx, rect, next, slots, count);
    }
}

#[derive(PartialEq)]
struct SpectrumAxes {
    width: usize,
    capacity: usize,
    channel: Channel,
    coupling: Coupling,
    scales: [f64; 5],
    generation: u64,
    bins: usize,
    bin_hz: f64,
}

struct RowReveal {
    last_arrival: Option<Instant>,
    start_pass: f32,
    period: f32,
    held: Option<f32>,
}

impl RowReveal {
    fn new(hardware_fps: f64) -> Self {
        let period = if hardware_fps.is_finite() && hardware_fps > 0.0 {
            (1.0 / hardware_fps) as f32
        } else { 0.2 };
        Self { last_arrival: None, start_pass: 0.0, period: period.clamp(0.016, 1.0), held: Some(1.0) }
    }

    fn deposit(&mut self, now: Instant, pass: f32, running: bool) {
        let previous = self.last_arrival.replace(now);
        if let Some(t) = previous {
            let elapsed = now.saturating_duration_since(t).as_secs_f32();
            if (0.008..=1.5).contains(&elapsed) {
                self.period = (0.5 * self.period + 0.5 * elapsed).clamp(0.016, 1.0);
            }
        }
        self.start_pass = pass;
        // A warm snapshot or a single acquisition captured in STOP is
        // immediately readable. Subsequent running sweeps reveal over one row.
        self.held = if previous.is_none() || !running { Some(1.0) } else { None };
    }

    fn shader_clock(&mut self, current_pass: f32, running: bool, footprint: f32) -> Vec4f {
        if current_pass < self.start_pass {
            // The platform rebased the animation clock while the plot was idle.
            self.held = Some(1.0);
        }
        if !running && self.held.is_none() {
            self.held = Some(((current_pass - self.start_pass) / self.period).clamp(0.0, 1.0));
        }
        // A foreground redraw keeps the same anchor. Only a new FFT moves it.
        let rate = if self.held.is_some() { 0.0 } else { 1.0 / self.period };
        vec4f(self.held.unwrap_or(0.0), self.start_pass, rate, (0.5 * footprint).clamp(0.0001, 0.5))
    }
}

// Aggregate all observed extrema exactly as for the native live foreground.
fn trace_pixels(bins: &[f32], clip_floor: f32, trace: &mut [f32]) {
    let width = trace.len() / 4;
    let last = bins.len() - 1;
    let db = |i: usize| if bins[i].is_finite() { bins[i] } else { NO_ENERGY_DB };
    let edge = |p: f64| {
        let index = (p.floor() as usize).min(last);
        let a = db(index).max(clip_floor);
        let b = db((index + 1).min(last)).max(clip_floor);
        a + (b - a) * p.fract() as f32
    };
    for (i, texel) in trace.chunks_exact_mut(4).enumerate() {
        let a = i as f64 * last as f64 / width as f64;
        let b = (i + 1) as f64 * last as f64 / width as f64;
        let (left, right) = (edge(a), edge(b));
        let mut low = left.min(right);
        let mut high = left.max(right);
        for k in a.ceil() as usize..=b.floor() as usize {
            let amplitude = db(k);
            low = low.min(amplitude);
            high = high.max(amplitude);
        }
        texel.copy_from_slice(&[left, right, low, high]);
    }
}

pub(super) fn drawable(f: &Frame, s: &Spectrum) -> bool {
    // The worker matched the frame to its selected FFT source. A RAW
    // sidecar can coexist with the display record used for this scan.
    f.channel == s.channel && s.bins_dbv.len() >= 2
        && s.bin_hz.is_finite() && s.bin_hz > 0.0 && s.nyquist_hz.is_finite() && s.nyquist_hz > 0.0
}

/// The top of the dBV axis. It starts at the input range, latches the first measured scale and
/// then only expands, when a stronger acquisition needs headroom.
#[derive(Clone, Copy)]
struct Reference { db: f32, saw_energy: bool }

impl Reference {
    fn new(frame: &Frame) -> Self {
        let volts = (4.0 * frame.volts_per_div + frame.offset_volts.abs()).max(1e-12);
        Self { db: ((20.0 * volts.log10()) / 10.0).ceil() as f32 * 10.0, saw_energy: false }
    }

    fn observe(&mut self, bins: &[f32]) {
        let Some(peak) = bins.iter().copied().filter(|v| v.is_finite()).reduce(f32::max) else { return; };
        let top = ((peak + 4.0) / 10.0).ceil() * 10.0;
        if !self.saw_energy || top > self.db { self.db = top; }
        self.saw_energy = true;
    }
}

/// One spectrum as a line for another picture's grid, without a history of its own.
pub(super) struct FftInk {
    axes: (usize, usize, u64, [u64; 2]),
    result: Option<u64>,
    texture: Option<Texture>,
    panel: Option<PanelTrace>,
    reference: Reference,
}

impl FftInk {
    /// Draws the line over what is there, in the theme's spectrum colours without a `color`.
    pub(super) fn draw(&mut self, cx: &mut Cx2d, draw: &mut DrawSpectrumTrace, rect: Rect, pixel: f64, reference: f32, color: Option<Vec4f>, opacity: f32) {
        let Some(texture) = &self.texture else { return; };
        let (columns, height) = (self.axes.0, (rect.size.y / pixel) as f32);
        draw.levels = vec4f(reference, height / RANGE_DB, columns as f32, height);
        draw.style = vec2f(0.0, 0.0);
        draw.tint = color.map_or_else(Vec4f::default, |c| vec4f(c.x, c.y, c.z, 1.0));
        draw.opacity = opacity;
        draw.draw_vars.set_texture(0, texture);
        if let Some(panel) = &mut self.panel { panel.draw(cx, draw, rect, reference, columns, height, self.result.unwrap_or(0)); }
        else { draw.draw_abs(cx, rect); }
        (draw.tint, draw.opacity) = (Vec4f::default(), 1.0);
    }
}

#[derive(Default)]
struct ComparisonInk {
    key: Option<(u64,u64,CompareMode,u32)>,
    comparison: Option<Texture>,
    live_key: Option<(u64,u32)>,
    live: Option<Texture>,
}

fn upload_profile(cx: &mut Cx, texture: &mut Option<Texture>, width: usize, reference: f32, bins: &[f32]) {
    let texture = texture.get_or_insert_with(|| Texture::new_with_format(cx, TextureFormat::VecRGBAf32 {
        width, height: 1, data: Some(vec![0.0; width * 4]), updated: TextureUpdated::Full,
    }));
    let mut data = texture.take_vec_f32(cx);
    trace_pixels(bins, reference - RANGE_DB - 12.0, &mut data);
    texture.put_back_vec_f32(cx, data, None);
}

impl ComparisonInk {
    fn update(&mut self, cx: &mut Cx, width: usize, reference: f32, data: Option<&Comparison>, side_live: Option<&Spectrum>) {
        if let Some(c) = data {
            let key = (c.epoch,c.result_id,c.mode,reference.to_bits());
            if self.key != Some(key) {
                upload_profile(cx, &mut self.comparison, width, reference, &c.bins_dbv);
                self.key = Some(key);
            }
        }
        if let Some(s) = side_live {
            let key = (s.result_id,reference.to_bits());
            if self.live_key != Some(key) {
                upload_profile(cx, &mut self.live, width, reference, &s.bins_dbv);
                self.live_key = Some(key);
            }
        }
    }
}

// The full-width spectrogram always shows the same wall-clock interval. A
// column records the strongest measured bin during that time bucket. Hold a
// measured spectrum between normal arrivals; leave longer gaps visibly empty.
const SCROLL_SECONDS: u32 = 30;

#[derive(Default)]
struct ScrollTime {
    origin: Option<Instant>,
    latest: u64,
    hold_until: u64,
    stopped_offset: Option<f32>,
}

impl ScrollTime {
    fn position(&self, at: Instant, columns: usize) -> f64 {
        self.origin.map_or(0., |origin|
            at.saturating_duration_since(origin).as_secs_f64() * columns as f64 / f64::from(SCROLL_SECONDS))
    }

    fn deposit(&mut self, at: Instant, columns: usize, running: bool, period: f32) -> (usize, usize) {
        let first = self.origin.is_none();
        self.origin.get_or_insert(at);
        let position = self.position(at, columns);
        let current = (position.floor() as u64).max(self.latest);
        let steps = if first { 1 } else { (current - self.latest).min(columns as u64 + 1) as usize };
        let held = self.hold_until.saturating_sub(current.saturating_sub(steps as u64))
            .min(steps.saturating_sub(1) as u64) as usize;
        // Allow one sweep of scheduling jitter. A stall leaves a gap after the
        // same deadline on the live edge and in the committed history columns.
        self.hold_until = (position + 2.0 * f64::from(period) * columns as f64 / f64::from(SCROLL_SECONDS)).floor() as u64;
        self.latest = current;
        self.stopped_offset = if running { None } else { Some(1.) };
        (steps, held)
    }

    fn clock(&mut self, now: Instant, pass: f32, columns: usize, running: bool) -> Vec4f {
        let hold = self.hold_until.saturating_sub(self.latest) as f32;
        let offset = (self.position(now, columns) - self.latest as f64)
            .clamp(0., columns as f64 + f64::from(hold) + 2.) as f32;
        if running {
            self.stopped_offset = None;
            vec4f(offset, pass, columns as f32 / SCROLL_SECONDS as f32, hold)
        } else {
            let frozen = *self.stopped_offset.get_or_insert(offset);
            vec4f(frozen, pass, 0., hold)
        }
    }
}

// A group of eight columns shares only raster bounds. The original RGBA
// trace texture still supplies the exact sample edges and extrema per pixel.
struct PanelTrace {
    bounds: Vec<(f32, f32)>,
    outline: Geometry,
    fill: Geometry,
    indices: Vec<u32>,
    vertices: Vec<f32>,
    stamp: Option<(u32, u32, u64)>,
}

impl PanelTrace {
    const COLUMNS: usize = 8;

    fn new(cx: &mut Cx) -> Self {
        Self { bounds: Vec::new(), outline: Geometry::new(cx), fill: Geometry::new(cx),
            indices: Vec::new(), vertices: Vec::new(), stamp: None }
    }

    fn observe(&mut self, trace: &[f32]) {
        self.bounds.clear();
        for chunk in trace.chunks(4 * Self::COLUMNS) {
            let mut low = f32::INFINITY;
            let mut high = f32::NEG_INFINITY;
            for band in chunk.chunks_exact(4) {
                low = low.min(band[2]);
                high = high.max(band[3]);
            }
            self.bounds.push((low, high));
        }
        self.stamp = None;
    }

    fn draw(&mut self, cx: &mut Cx2d, draw: &mut DrawSpectrumTrace, rect: Rect, reference: f32,
        width: usize, height: f32, result: u64) {
        let stamp = (reference.to_bits(), height.to_bits(), result);
        if self.stamp != Some(stamp) {
            let aa = 3.0 / height.max(1.);
            for (geometry, solid) in [(&self.outline, false), (&self.fill, true)] {
                for (x, &(low, high)) in self.bounds.iter().enumerate() {
                    let crest = ((reference - high) / RANGE_DB - aa).clamp(0., 1.);
                    let base = ((reference - low) / RANGE_DB + aa).clamp(0., 1.);
                    let (y0, y1) = if solid { (base, 1.) } else { (crest, base) };
                    if y0 >= y1 { continue; }
                    let x0 = (x * Self::COLUMNS) as f32 / width as f32;
                    let x1 = ((x+1) * Self::COLUMNS).min(width) as f32 / width as f32;
                    let i = (self.vertices.len() / 2) as u32;
                    self.vertices.extend_from_slice(&[x0,y0, x1,y0, x0,y1, x1,y1]);
                    self.indices.extend_from_slice(&[i,i+1,i+2, i+2,i+1,i+3]);
                }
                geometry.update_with_recycled_buffers(cx, &mut self.indices, &mut self.vertices);
            }
            self.stamp = Some(stamp);
        }
        let stock = draw.draw_vars.geometry_id;
        draw.style = vec2f(2.,0.);
        draw.draw_vars.geometry_id = Some(self.fill.geometry_id());
        draw.draw_abs(cx, rect);
        draw.style = vec2f(0.,0.);
        draw.draw_vars.geometry_id = Some(self.outline.geometry_id());
        draw.draw_abs(cx, rect);
        draw.draw_vars.geometry_id = stock;
    }
}

pub(super) struct SpectrumHistory {
    axes: SpectrumAxes,
    reveal: RowReveal,
    time_axis: Option<ScrollTime>,
    trace: Option<Texture>,
    panel_trace: Option<PanelTrace>,
    comparison: ComparisonInk,
    flyout: Option<FlyoutRows>,
    strip: Option<Geometry>,
    history: Option<Texture>,
    suspended_rows: Vec<f32>,
    reference: Reference,
    hardware_id: Option<u64>,
    result_id: Option<u64>,
    next: usize,
    occupied: usize,
}

impl SpectrumHistory {
    fn new(cx: &mut Cx, axes: SpectrumAxes, frame: &Frame, horizontal: bool, desktop: bool, preview: Option<bool>, want_flyout: bool) -> Self {
        let (width, height) = (axes.width, axes.capacity + 1);
        let trace = (!horizontal).then(|| Texture::new_with_format(cx, TextureFormat::VecRGBAf32 {
            width, height: 1, data: Some(vec![NO_ENERGY_DB; width * 4]), updated: TextureUpdated::Full,
        }));
        let history = Texture::new_with_format(cx, TextureFormat::VecRf32 {
            width, height, data: Some(vec![NO_ENERGY_DB; width * height]), updated: TextureUpdated::Full,
        });
        let flyout = match preview {
            Some(true) => Some(FlyoutRows::new(cx, width, axes.capacity, None)),
            Some(false) => None,
            None if !horizontal && want_flyout => Some(FlyoutRows::new(cx, axes.bins, if desktop { 64 } else { 24 }, (!desktop).then_some(width))),
            None => None,
        };
        Self { axes, reveal: RowReveal::new(frame.hardware_fps), time_axis: horizontal.then(ScrollTime::default), trace,
            panel_trace: (!horizontal && !desktop && preview.is_none()).then(|| PanelTrace::new(cx)), comparison: ComparisonInk::default(), flyout, strip: None, history: Some(history), suspended_rows: Vec::new(), reference: Reference::new(frame), hardware_id: None, result_id: None, next: 0, occupied: 0 }
    }

    // Horizontal histories may outlast the worker's full-bin FFT ring. Keep
    // their already measured rows in CPU memory across mode switches; taking
    // the texture's backing Vec performs no GPU readback or hidden uploads.
    pub(super) fn suspend(&mut self, cx: &mut Cx) -> Option<TextureId> {
        let texture = self.history.take()?;
        self.suspended_rows = texture.take_vec_f32(cx);
        Some(texture.texture_id())
    }

    fn resume(&mut self, cx: &mut Cx) {
        if self.history.is_none() {
            self.history = Some(Texture::new_with_format(cx, TextureFormat::VecRf32 {
                width: self.axes.width, height: self.axes.capacity+1,
                data: Some(std::mem::take(&mut self.suspended_rows)), updated: TextureUpdated::Full,
            }));
        }
    }

    fn observe(&mut self, cx: &mut Cx, spectrum: &Spectrum, pass_time: f32, running: bool) {
        if self.hardware_id == Some(spectrum.hardware_frames) { return; }
        self.hardware_id = Some(spectrum.hardware_frames);
        self.result_id = Some(spectrum.result_id);
        let now = spectrum.received_at;
        self.reveal.deposit(now, pass_time, running);
        let bins = &spectrum.bins_dbv;
        // Previous rows store calibrated dB and rescale too.
        self.reference.observe(bins);
        let width = self.axes.width;
        let rows = self.axes.capacity + 1;
        let (steps, held) = self.time_axis.as_mut().map_or((1, 0), |axis|
            axis.deposit(now, self.axes.capacity, running, self.reveal.period));
        let slot = (self.next + rows + steps - 1) % rows;
        let texture = self.history.as_ref().unwrap();
        let mut history = texture.take_vec_f32(cx);
        let previous = (self.next + rows - 1) % rows;
        for n in 0..steps.saturating_sub(1) {
            let start = ((self.next + n) % rows) * width;
            if n < held {
                history.copy_within(previous * width..(previous + 1) * width, start);
            } else {
                history[start..start + width].fill(NO_ENERGY_DB);
            }
        }
        let row = &mut history[slot * width..(slot + 1) * width];
        if let Some(texture) = &self.trace {
            let mut trace = texture.take_vec_f32(cx);
            trace_pixels(bins, self.reference.db - RANGE_DB - 12.0, &mut trace);
            if let Some(panel) = &mut self.panel_trace { panel.observe(&trace); }
            for (value, texel) in row.iter_mut().zip(trace.chunks_exact(4)) { *value = texel[3]; }
            texture.put_back_vec_f32(cx, trace, None);
        } else {
            frequency_maxima(bins, row, steps == 0);
        }
        if let Some(flyout) = &mut self.flyout {
            // Full-size views retain every FFT bin. The tile uses the same
            // measured peak per display column already prepared for its trace.
            flyout.deposit(cx, if flyout.atlas.bins == bins.len() { bins } else { row });
        }
        let (start, changed) = if steps <= 1 { (slot, 1) } else if self.next + steps <= rows {
            (self.next, steps)
        } else {
            (0, rows)
        };
        texture.put_back_vec_f32(cx, history, Some(RectUsize::new(PointUsize::new(0, start), SizeUsize::new(width, changed))));
        self.next = (slot + 1) % rows;
        self.occupied = (self.occupied + steps).min(rows);
    }
}

/// The name of the `i`th peak: its place in a harmonic family, else its rank.
fn peak_tag(order: Option<u8>, i: usize) -> impl Display {
    fmt::from_fn(move |f| match order {
        Some(1) => f.pad("f₀"),
        Some(2) => f.pad("2f₀"),
        Some(3) => f.pad("3f₀"),
        _ => (i + 1).fmt(f),
    })
}

fn frequency_ticks(max: f64, available: f64) -> SmallVec<[f64; 12]> {
    let raw = max / (available / 135.0).clamp(1.0, 9.0);
    let decade = 10.0_f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0].into_iter().find(|m| m * decade >= raw).unwrap_or(10.0) * decade;
    let mut ticks = smallvec![0.0];
    for i in 1..=10 {
        let f = i as f64 * step;
        if f >= max || (max - f) / max * available < 90.0 { break; }
        ticks.push(f);
    }
    ticks.push(max);
    ticks
}

impl DsoPlot {
    /// Brings the line of channel `i` up to its spectrum. Returns the top of its dBV axis.
    pub(super) fn fft_ink(&mut self, cx: &mut Cx, i: usize, frame: &Frame, spectrum: &Spectrum, width: f64, pixel: f64) -> f32 {
        let columns = ((width / pixel).ceil() as usize).clamp(2, MAX_TEXTURE_PIXELS);
        let axes = (columns, spectrum.bins_dbv.len(), spectrum.generation, [frame.volts_per_div, frame.offset_volts].map(f64::to_bits));
        if self.fft_inks[i].as_ref().is_none_or(|ink| ink.axes != axes) {
            let desktop = cfg!(target_os = "macos") || pixel < 0.8;
            self.fft_inks[i] = Some(FftInk { axes, result: None, texture: None, panel: (!desktop).then(|| PanelTrace::new(cx)), reference: Reference::new(frame) });
        }
        let ink = self.fft_inks[i].as_mut().unwrap();
        if ink.result != Some(spectrum.result_id) {
            ink.result = Some(spectrum.result_id);
            ink.reference.observe(&spectrum.bins_dbv);
            upload_profile(cx, &mut ink.texture, columns, ink.reference.db, &spectrum.bins_dbv);
            if let (Some(panel), Some(texture)) = (&mut ink.panel, &ink.texture) {
                let trace = texture.take_vec_f32(cx);
                panel.observe(&trace);
                texture.put_back_vec_f32(cx, trace, None);
            }
        }
        ink.reference.db
    }

    fn spectral_markers(&mut self, cx: &mut Cx2d, rect: Rect, trace: Rect, pixel: f64, spectrum: &Spectrum,
        floor: f32, scroll: bool, below_header: f64) {
        if rect.size.x < 105.0 || rect.size.y < 76.0 { return; }
        let ink = self.applied_theme.unwrap_or_default().spectrum_ramp()[3];
        let mut list = std::mem::take(&mut self.peak_lines);
        list.clear();
        let mut markers = SmallVec::<[_; 4]>::new();
        let mut occupied = SmallVec::<[Rect; 16]>::new();
        if !spectrum.source.timed() {
            list.push("Peak markers need timed samples");
        } else if spectrum.peaks.is_empty() {
            list.push("No spectral peaks");
        } else {
            list.push(format_args!("Peaks  ·  Hann ENBW {}", Quantity::hertz(1.5 * spectrum.resolution_hz, 3)));
            let orders = crate::spectrum::SpectralPeak::harmonic_orders(&spectrum.peaks, spectrum.resolution_hz);
            for (i, (p, order)) in spectrum.peaks.iter().zip(orders).enumerate() {
                let tag = peak_tag(order, i);
                if p.hz == 0.0 { list.push(format_args!("{tag:>3}  DC  {:.1} dBV RMS", p.dbv)); }
                else { list.push(format_args!("{tag:>3}  {}  {:.1} dBV RMS", Quantity::hertz(p.hz, 5), p.dbv)); }
                let freq = p.hz / spectrum.nyquist_hz;
                let level = (p.dbv - f64::from(floor)) / f64::from(RANGE_DB);
                if !(0.0..=1.0).contains(&level) && !scroll { continue; }
                let at = if scroll { dvec2(trace.size.x - 4.0, (1.0-freq)*trace.size.y) }
                    else { dvec2(freq*trace.size.x, (1.0-level)*trace.size.y) };
                // Keep the tip on the measured peak. Only the base and label move.
                let tip = trace.pos + at;
                if tip.y < below_header || tip.y > rect.pos.y + rect.size.y - 22.0 { continue; }
                let stem = if !scroll && at.x < 8.0 { dvec2(9.0, 0.0) }
                    else if scroll || at.x > trace.size.x - 8.0 { dvec2(-9.0, 0.0) }
                    else if tip.y < below_header + 11.0 || at.y < 11.0 { dvec2(0.0, 9.0) }
                    else { dvec2(0.0, -9.0) };
                markers.push(((order, i), tip, tip + stem, dvec2(-stem.y, stem.x) * 0.55));
                occupied.push(rectangle(tip.x - 11.0, tip.y - 11.0, 22.0, 22.0));
            }
        }

        let old = self.draw_readout.color;
        self.draw_readout.color = ink;
        let right = rect.pos.x + rect.size.x - 10.0;
        let widths: SmallVec<[f64; 4]> = (0..list.len()).map(|n| Self::text_width(&self.draw_readout, cx, list.get(n))).collect();
        let width = widths.iter().copied().fold(0.0, f64::max);
        let start = (right - width).max(rect.pos.x + 6.0);
        let top = (rect.pos.y + 51.0).max(below_header);
        let height = list.len() as f64 * 20.0;
        // Move the list away from a cluster at Nyquist or the scrolling edge.
        let left = rect.pos.x + 70.0;
        let table = |x| rectangle(x - 4.0, top - 2.0, width + 8.0, height + 2.0);
        let x = if left + width < right && occupied.iter().any(|r| r.intersects(table(start)))
            && !occupied.iter().any(|r| r.intersects(table(left))) { left } else { start };
        for (n, w) in widths.into_iter().enumerate() {
            let y = top + n as f64 * 20.0;
            if y + 20.0 > rect.pos.y + rect.size.y - 19.0 { break; }
            if x + w <= right + 0.5 {
                self.annotation(cx, dvec2(x,y), list.get(n), w, true);
                occupied.push(rectangle(x - 4.0, y - 1.0, w + 8.0, 20.0));
            }
        }
        self.peak_lines = list;
        if !markers.is_empty() {
            cx.push_clip_rect(trace);
            let draw = &mut self.draw_meter_stroke;
            draw.begin_stroke(cx, ink, 1.65, pixel);
            for &(_, tip, base, wing) in &markers {
                draw.stroke_segment(cx, tip, base + wing);
                draw.stroke_segment(cx, tip, base - wing);
                draw.stroke_segment(cx, base - wing, base + wing);
            }
            draw.end_many_instances(cx);
            cx.pop_clip_rect();
        }

        // Try above, then beside the triangle. The list retains the precise
        // reading when the local plate would cover a neighbour or an axis.
        let room = rectangle(rect.pos.x + 62.0, below_header, rect.size.x - 66.0,
            trace.pos.y + trace.size.y - 21.0 - below_header);
        let mut tag = std::mem::take(&mut self.line_text);
        for ((order, i), tip, base, _) in markers {
            rewrite(&mut tag, peak_tag(order, i));
            let w = Self::text_width(&self.draw_readout, cx, &tag);
            let options = [
                dvec2(base.x - 0.5*w, base.y + if base.y > tip.y { 4.0 } else { -22.0 }),
                dvec2(base.x + 16.0, base.y - 9.0),
                dvec2(base.x - w - 16.0, base.y - 9.0),
            ];
            for pos in options {
                let plate = rectangle(pos.x - 4.0, pos.y - 1.0, w + 8.0, 20.0);
                if plate.is_inside_of(room) && !occupied.iter().any(|r| r.intersects(plate)) {
                    self.annotation(cx, pos, &tag, w, true);
                    occupied.push(plate);
                    break;
                }
            }
        }
        self.line_text = tag;
        self.draw_readout.color = old;
    }

    pub(super) fn spectrum_plot(&mut self, cx: &mut Cx2d, rect: Rect, pixel: f64, mode: crate::RenderMode, depth: f64, frame: Option<&Frame>, result: Option<&Spectrum>, status: &str, channel: Channel, label: &str, at_origin: bool, overlays_visible: bool, others: super::overlay_plot::SharedSpectra) {
        let horizontal = mode == crate::RenderMode::SpectrumScroll;
        let flyout = mode == crate::RenderMode::SpectrumFlyout;
        let title = if horizontal { "Spectrogram" } else if flyout { "FFT Flyout" } else { "Spectrum" };
        let selectable = mode == crate::RenderMode::Spectrum && self.preview_kind == 0;
        let view = if selectable {
            cx.get_global_ref::<crate::Instrument>().map_or(SpectrumView::Trace, |s| s.spectrum_view(channel))
        } else { SpectrumView::Trace };
        let spatial = flyout || view != SpectrumView::Trace;
        let split = if spatial { 0.73 } else { 0.63 };
        let chart = if flyout { rect } else { rectangle(rect.pos.x, rect.pos.y, rect.size.x, (rect.size.y * split / pixel).round() * pixel) };
        let mut film = if horizontal || flyout { rect } else { rectangle(rect.pos.x, rect.pos.y + chart.size.y, rect.size.x, rect.size.y - chart.size.y) };
        let projection = self.camera.project(chart, depth);
        let top = if spatial { projection.front } else { chart };
        let inset = if at_origin && cfg!(target_os = "macos") { 90.0 } else { 10.0 };
        let header = dvec2(rect.pos.x + inset, rect.pos.y + 9.0);
        let i = usize::from(channel.number() - 1);
        let result = frame.zip(result).filter(|(f, s)| drawable(f, s));
        let Some((frame, spectrum)) = result else {
            self.spectrum_history[i] = None;
            self.scroll_history[i] = None;
            self.paint_surface(cx, rect);
            let reason = if status.is_empty() { "Waiting for FFT" } else { status };
            if overlays_visible { self.draw_readout.draw_abs(cx, header, rewrite(&mut self.line_text, format_args!("{label}   {title}   {reason}"))); }
            else { self.empty_notice(cx, rect, at_origin, reason); }
            return;
        };

        // Every spectrum of the pane stands on one frequency and dBV grid.
        let span_hz = others.iter().flatten().fold(spectrum.nyquist_hz, |span, (_, s)| span.max(s.nyquist_hz));
        let lane = |r: Rect, nyquist: f64| rectangle(r.pos.x, r.pos.y, (r.size.x * nyquist / span_hz / pixel).round().max(1.0) * pixel, r.size.y);
        let mut shared_db = f32::NEG_INFINITY;
        for (j, other) in others.iter().enumerate() {
            if let Some((f, s)) = other { shared_db = shared_db.max(self.fft_ink(cx, j, f, s, lane(top, s.nyquist_hz).size.x, pixel)); }
        }
        let shared = others.iter().any(Option::is_some);
        let inks = crate::CHANNELS.map(|ch| self.channel_colors(ch).0);
        let desktop = cfg!(target_os = "macos") || pixel < 0.8;
        let preview = self.preview_kind != 0;
        let compare_mode = if preview { CompareMode::Live } else {
            cx.get_global_ref::<crate::Instrument>().map_or(CompareMode::Live, |s| s.fft_comparison[i])
        };
        let comparing = compare_mode != CompareMode::Live;
        let theme = self.applied_theme.unwrap_or_default();
        let comparison_ink = theme.spectrum_comparison();
        let comparison = if comparing { cx.get_global_ref::<crate::Instrument>().and_then(|s| s.comparison_for(spectrum)) } else { None };
        let side = (horizontal && comparing && rect.size.x >= 110.0).then(|| {
            let width = (rect.size.x * 0.19).clamp(42.0,155.0);
            film.size.x -= width;
            rectangle(film.pos.x + film.size.x, film.pos.y, width, film.size.y)
        });
        let own_film = lane(film, spectrum.nyquist_hz);
        let own_top = lane(top, spectrum.nyquist_hz);
        let (width, mut capacity) = image_dimensions((own_film.size.x / pixel).ceil() as usize,
            (rect.size.y / pixel).ceil() as usize, horizontal, desktop);
        if preview {
            capacity = capacity.min(if flyout { super::preview_plot::HISTORY_ROWS } else if horizontal { 32 } else { 14 });
        }
        let axes = SpectrumAxes {
            width, capacity, channel: frame.channel, coupling: frame.coupling,
            scales: [frame.volts_per_div, frame.offset_volts, frame.seconds_per_div, frame.delay_seconds, spectrum.x_increment],
            generation: spectrum.generation, bins: spectrum.bins_dbv.len(), bin_hz: spectrum.bin_hz,
        };
        // Keep each layout's native-resolution samples while switching between
        // FFT views. Only the visible view consumes and uploads new records.
        let history = if horizontal { &mut self.scroll_history[i] } else { &mut self.spectrum_history[i] };
        if history.as_ref().is_none_or(|h| h.axes != axes || h.hardware_id.is_some_and(|id| id > spectrum.hardware_frames)) {
            *history = Some(SpectrumHistory::new(cx, axes, frame, horizontal, desktop, preview.then_some(flyout),flyout));
        }
        let cache = history.as_mut().unwrap();
        if flyout && !preview && cache.flyout.is_none() {
            // The 2-D spectrum never samples this atlas. Allocate it on the
            // first 3-D view and seed the retained FFTs that the 2-D cache
            // already observed; normal observation below adds any newer rows.
            let rows=if desktop {64} else {24};
            let mut surface=FlyoutRows::new(cx,cache.axes.bins,rows,(!desktop).then_some(width));
            if let (Some(last),Some(s))=(cache.result_id,cx.get_global_ref::<crate::Instrument>()) {
                let history=s.spectrum_history_for(frame);
                let end=history.partition_point(|r|r.result_id<=last);
                for r in &history[end.saturating_sub(rows)..end] {surface.deposit(cx,&r.bins_dbv);}
            }
            cache.flyout=Some(surface);
        }
        cache.resume(cx);
        let pass_time = cx.passes[cx.current_pass_id()].pass_uniforms.time;
        let trigger = if self.history_record.is_some() { frame.trigger_status } else {
            cx.get_global_ref::<crate::Instrument>().and_then(crate::Instrument::trigger)
                .map_or(frame.trigger_status, |t| t.status)
        };
        let running = self.history_record.is_none() && trigger != TriggerStatus::Stopped;
        if let Some(instrument) = cx.get_global_ref::<crate::Instrument>() {
            let scans = match cache.result_id {
                None => instrument.spectrum_history_for(frame),
                Some(id) if id < spectrum.result_id => instrument.capture.as_ref().map_or_else(Vec::new, |c|
                    c.spectrum_for(channel).intervening(id, spectrum, capacity.saturating_sub(1))),
                _ => Vec::new(),
            };
            // An empty view seeds itself from the CPU's continuously collected
            // FFTs. Leave one slot for the current result, included by the
            // initial history query and submitted exactly once below.
            let end = scans.partition_point(|s| s.result_id < spectrum.result_id);
            for scan in &scans[end.saturating_sub(capacity.saturating_sub(1))..end] {
                cache.observe(cx, scan, pass_time, running);
            }
        }
        cache.observe(cx, spectrum, pass_time, running);
        let reference = cache.reference.db.max(shared_db);
        let floor = reference - RANGE_DB;
        let newest = (cache.next + capacity) % (capacity + 1);
        let count = cache.occupied.min(capacity);
        let ticks = frequency_ticks(span_hz, if horizontal { rect.size.y } else { top.size.x });
        let scroll_extent = if horizontal { film.size.x } else { film.size.y };
        let clock = cache.reveal.shader_clock(pass_time, running, (capacity as f64 * pixel / scroll_extent) as f32);

        if comparing {
            cache.comparison.update(cx,width,reference,comparison.as_deref(),side.map(|_| spectrum));
        }
        let mut history_count = 0;
        if let Some(texture) = &cache.trace {
            if !self.on_surface {
                self.draw_rect.color = self.surface_color;
                self.draw_rect.draw_abs(cx, chart);
            }
            self.draw_rect.begin_many_instances(cx);
            self.draw_rect.color = self.grid_color;
            for &f in &ticks {
                let x = (top.size.x * f / span_hz / pixel).round() * pixel;
                self.draw_rect.draw_abs(cx, rectangle(top.pos.x + x.min(top.size.x - pixel), top.pos.y, pixel, top.size.y));
            }
            for n in 0..=5 {
                let y = (top.size.y * n as f64 / 5.0 / pixel).round() * pixel;
                self.draw_rect.draw_abs(cx, rectangle(top.pos.x, top.pos.y + y.min(top.size.y - pixel), top.size.x, pixel));
            }
            self.draw_rect.end_many_instances(cx);

            let rows = cache.flyout.as_mut().filter(|_| flyout);
            let limit = if desktop { super::DESKTOP_HISTORY_ROWS } else { super::DEVICE_HISTORY_ROWS };
            let visible = rows.as_ref().map_or(count.min(limit), |r| r.occupied);
            let mesh = spatial && visible >= 2;
            if mesh {
                history_count = visible;
                let panel = rows.as_ref().is_some_and(|r| matches!(r.storage, FlyoutStorage::Ribbons(_)));
                let draw = if panel { &mut self.draw_fft_panel } else { &mut self.draw_fft_flyout };
                let surface = view != SpectrumView::Waterfall;
                let ridge = if surface { (1.0 / pixel).max(1.0) } else { (1.35 / pixel).max(1.35) } as f32;
                let list = self.history_layers.begin(cx, draw, projection, inks[i], ridge, self.detached_preview);
                let bins = rows.as_ref().map_or(width, |r| r.atlas.bins);
                draw.format = vec4f(if surface { 1.0 } else { 0.0 }, 1.0 / (bins - 1) as f32, 1.0 / RANGE_DB, floor);
                if let Some(rows) = rows {
                    match &mut rows.storage {
                        FlyoutStorage::Ribbons(ribbons) => {
                            let newest = ring_slot(rows.next, rows.capacity, 0);
                            draw.pair = vec4f(newest as f32, rows.capacity as f32, 1.0 / (visible - 1) as f32, ribbons.stride as f32);
                            draw.draw_vars.geometry_id = Some(ribbons.batch(cx, rows.next, visible));
                            draw.draw_abs(cx, own_top);
                        }
                        FlyoutStorage::Atlas(texture, strip) => draw.fft_strips(cx, own_top, texture, strip, &rows.atlas, rows.next, rows.capacity, visible),
                    }
                } else {
                    // Both styles sample the spectrogram's measured R32F
                    // ring directly, with no second FFT or texture upload.
                    let atlas = FlyoutAtlas { bins: width, width, rows_per_sweep: 1 };
                    // A resized pane releases the previous width's geometry.
                    let strip = cache.strip.get_or_insert_with(|| atlas.geometry(cx));
                    draw.fft_strips(cx, own_top, cache.history.as_ref().unwrap(), strip, &atlas, cache.next, capacity + 1, visible);
                }
                list.end(cx);
            }
            let physical_height = (top.size.y / pixel) as f32;
            for (j, other) in others.iter().enumerate() {
                if let (Some((_, s)), Some(line)) = (other, &mut self.fft_inks[j]) {
                    line.draw(cx, &mut self.draw_spectrum, lane(top, s.nyquist_hz), pixel, reference, Some(inks[j]), 1.0);
                }
            }
            self.draw_spectrum.levels = vec4f(reference, physical_height / RANGE_DB, width as f32, physical_height);
            if let Some(t) = comparison.as_ref().and(cache.comparison.comparison.as_ref()) {
                self.draw_spectrum.style = vec2f(1.0,0.0);
                self.draw_spectrum.tint = comparison_ink;
                self.draw_spectrum.draw_vars.set_texture(0,t);
                self.draw_spectrum.draw_abs(cx,own_top);
                self.draw_spectrum.tint = Vec4f::default();
            }
            if shared {
                self.draw_spectrum.tint = vec4f(inks[i].x, inks[i].y, inks[i].z, 1.0);
            }
            if !mesh {
                self.draw_spectrum.style = vec2f(0.0,0.0);
                self.draw_spectrum.draw_vars.set_texture(0, texture);
                if let Some(panel) = &mut cache.panel_trace {
                    panel.draw(cx, &mut self.draw_spectrum, own_top, reference, width, physical_height, spectrum.result_id);
                } else {
                    self.draw_spectrum.draw_abs(cx, own_top);
                }
            }
            self.draw_spectrum.tint = Vec4f::default();
        }
        self.draw_spectrogram.ring = vec4f(capacity as f32, newest as f32, cache.occupied as f32, if horizontal { 2.0 } else { 0.0 });
        self.draw_spectrogram.scroll = clock;
        self.draw_spectrogram.time_axis = cache.time_axis.as_mut().map_or(Vec4f::default(), |axis|
            axis.clock(Instant::now(), pass_time, capacity, running));
        self.draw_spectrogram.levels = vec2f(floor, RANGE_DB);
        self.draw_spectrogram.draw_vars.set_texture(0, cache.history.as_ref().unwrap());
        if !flyout {
            if own_film.size.x < film.size.x && !self.on_surface {
                self.draw_rect.color = self.surface_color;
                self.draw_rect.draw_abs(cx, film);
            }
            self.draw_spectrogram.draw_abs(cx, own_film);
        }
        if let Some(side) = side {
            if !self.on_surface {
                self.draw_rect.color = self.surface_color;
                self.draw_rect.draw_abs(cx, side);
            }
            self.draw_rect.color = self.grid_color;
            for i in 0..5 {
                let x = side.pos.x + side.size.x * i as f64 / 5.0;
                self.draw_rect.draw_abs(cx, rectangle(x,side.pos.y,pixel,side.size.y));
            }
            let amplitude = (side.size.x/pixel) as f32;
            self.draw_spectrum.levels = vec4f(reference,amplitude/RANGE_DB,width as f32,amplitude);
            for (ink, texture) in [(1.0,comparison.as_ref().and(cache.comparison.comparison.as_ref())),(0.0,cache.comparison.live.as_ref())] {
                if let Some(t) = texture {
                    self.draw_spectrum.style = vec2f(ink,1.0);
                    self.draw_spectrum.tint = if ink > 0.0 { comparison_ink } else { Vec4f::default() };
                    self.draw_spectrum.draw_vars.set_texture(0,t);
                    self.draw_spectrum.draw_abs(cx,side);
                }
            }
            self.draw_spectrum.tint = Vec4f::default();
        }
        let gizmo = if spatial && !preview {
            // Below the header, the comparison and the names of the other spectra.
            let names = others.iter().flatten().count() as f64;
            let rows = if chart.size.x < 80.0 + 250.0 * names { names } else { 0.0 };
            let top = chart.pos.y + 40.0 + if comparing { 23.0 } else { 0.0 } + 22.0 * rows;
            self.rotate_gizmo(cx, chart, top, pixel)
        } else { None };
        if !overlays_visible { return; }

        if history_count > 0 { self.history_scale(cx, chart, projection, history_count, pixel, gizmo); }
        let old_header = self.draw_readout.color;
        let ink = self.channel_colors(channel).0;
        let run = match trigger { TriggerStatus::Stopped => "STOP", TriggerStatus::Waiting => "WAIT", _ => "RUN" };
        let mut text = std::mem::take(&mut self.line_text);
        let right_inset = if at_origin { 80.0 } else { 10.0 };
        let limit = rect.pos.x + rect.size.x - right_inset;
        let mut x = header.x;
        for idx in 0..4 {
            match (idx, spectrum.peak_hz, spectrum.peak_dbv) {
                (0, ..) => rewrite(&mut text, label),
                (1, ..) => rewrite(&mut text, run),
                (2, ..) => rewrite(&mut text, format_args!("{title} · {}", spectrum.source.label())),
                (_, Some(f), Some(db)) if spectrum.source.timed() => rewrite(&mut text, format_args!("Peak {}  {db:.1} dBV RMS", Quantity::hertz(f, 5))),
                (_, Some(f), Some(db)) => rewrite(&mut text, format_args!("Display estimate ~{}  {db:.1} dBV", Quantity::hertz(f, 4))),
                _ => rewrite(&mut text, "Peak —"),
            };
            let w = Self::text_width(&self.draw_readout, cx, &text);
            if x + w > limit { break; }
            self.draw_readout.color = if idx == 0 { ink } else { old_header };
            self.annotation(cx, dvec2(x, header.y), &text, w, true);
            x += w + 14.0;
        }
        self.draw_readout.color = old_header;

        if comparing {
            let mode = compare_mode.label();
            match comparison.as_ref() {
                _ if !spectrum.source.timed() => rewrite(&mut text, format_args!("{mode}  ·  timed samples required")),
                None => rewrite(&mut text, format_args!("{mode}  ·  waiting for sweep")),
                Some(c) => rewrite(&mut text, format_args!("{mode}  ·  {} {}", c.count, if c.count == 1 { "sweep" } else { "sweeps" })),
            };
            let w = Self::text_width(&self.draw_readout,cx,&text);
            let x = rect.pos.x + inset;
            if x + w + 9.0 <= rect.pos.x + rect.size.x {
                self.draw_readout.color = comparison_ink;
                self.annotation(cx,dvec2(x,header.y+23.0),&text,w,true);
                self.draw_readout.color = if shared { ink } else { theme.spectrum_ramp()[3] };
                if x+w+62.0 < rect.pos.x+rect.size.x {
                    self.annotation(cx,dvec2(x+w+16.0,header.y+23.0),"Live",30.0,true);
                }
                self.draw_readout.color = old_header;
            }
        }
        let mut timing_x = film.pos.x + 8.0;
        if horizontal {
            // The image runs all the way to each edge. Mark the DC and
            // Nyquist ends explicitly, clear of the window controls and footer.
            for &f in &ticks {
                if f <= 0.0 || f >= spectrum.nyquist_hz { continue; }
                let y = rect.pos.y + (rect.size.y * (1.0 - f / spectrum.nyquist_hz) / pixel).round() * pixel;
                self.draw_rect.color = self.axis_color;
                self.draw_rect.draw_abs(cx, rectangle(rect.pos.x, y, 14.0, pixel));
                rewrite(&mut text, Quantity::hertz(f, 4));
                let w = Self::text_width(&self.draw_text, cx, &text);
                self.annotation(cx, dvec2(rect.pos.x + 7.0, y - 16.0), &text, w, false);
            }
            rewrite(&mut text, format_args!("{} Nyquist", Quantity::hertz(spectrum.nyquist_hz, 4)));
            let w = Self::text_width(&self.draw_text, cx, &text);
            let high_x = film.pos.x + film.size.x - w - right_inset;
            let high_y = if high_x > x + 8.0 { header.y } else { header.y + if comparing { 45.0 } else { 23.0 } };
            self.annotation(cx, dvec2(high_x.max(rect.pos.x + 7.0), high_y), &text, w, false);
            let dc = "DC · 0 Hz";
            let w = Self::text_width(&self.draw_text, cx, dc);
            self.annotation(cx, dvec2(rect.pos.x + 8.0, rect.pos.y + rect.size.y - 19.0), dc, w, false);
            timing_x += w + 23.0;
            rewrite(&mut text, format_args!("{SCROLL_SECONDS} s history  ·  newest →"));
            let w = Self::text_width(&self.draw_text, cx, &text);
            if rect.size.x > w + 130.0 {
                self.annotation(cx, dvec2((film.pos.x + film.size.x - w - 9.0).max(film.pos.x), rect.pos.y + rect.size.y - 39.0), &text, w, false);
            }
        } else {
            // Keep the axis labels on the data grid without covering the endpoints
            // of the frequency axis or the window controls.
            let frequency_label_y = chart.pos.y + chart.size.y - if flyout { 39.0 } else { 18.0 };
            let mut last_y = header.y + 2.0;
            for n in 1..5 {
                rewrite(&mut text, format_args!("{:.0} dBV", reference - n as f32 * 20.0));
                let y = top.pos.y + top.size.y * n as f64 / 5.0 - 15.0;
                if y < last_y + 18.0 || y + 18.0 > frequency_label_y { continue; }
                last_y = y;
                let w = Self::text_width(&self.draw_text, cx, &text);
                self.annotation(cx, dvec2(top.pos.x + 7.0, y), &text, w, false);
            }
            for f in ticks {
                rewrite(&mut text, Quantity::hertz(f, 4));
                let w = Self::text_width(&self.draw_text, cx, &text);
                let x = (top.size.x * f / span_hz - w * 0.5).clamp(7.0, (top.size.x - w - 7.0).max(7.0));
                self.annotation(cx, dvec2(top.pos.x + x, frequency_label_y), &text, w, false);
            }
            if !flyout {
                self.draw_rect.color = self.axis_color;
                self.draw_rect.draw_abs(cx, rectangle(film.pos.x, film.pos.y, film.size.x, pixel));
                if shared { rewrite(&mut text, format_args!("CH{}  Spectrogram   ↑ newest   {count} sweeps", channel.number())); }
                else { rewrite(&mut text, format_args!("Spectrogram   ↑ newest   {count} sweeps")); }
                let w = Self::text_width(&self.draw_text, cx, &text);
                self.annotation(cx, dvec2(film.pos.x + 8.0, film.pos.y + 5.0), &text, w, false);
            }

        }
        // The ends of the key and of the slice beside it: the floor, then the reference.
        let mut ends = std::mem::take(&mut self.peak_lines);
        ends.clear();
        ends.push(format_args!("{floor:.0}"));
        ends.push(format_args!("{reference:.0} dBV"));
        let [lw, rw] = [0, 1].map(|n| Self::text_width(&self.draw_text, cx, ends.get(n)));
        rewrite(&mut text, format_args!("FFT bin {}    1/T {}    Aperture {}", Quantity::hertz(spectrum.bin_hz, 3),
            Quantity::hertz(spectrum.resolution_hz, 3), Quantity::seconds(spectrum.record_duration_s, 3)));
        let w = Self::text_width(&self.draw_text, cx, &text);
        let key_w = if rect.size.x >= 640.0 { 100.0 } else { 48.0 };
        let key_x = film.pos.x + film.size.x - 13.0 - rw - key_w;
        let footer = rect.pos.y + rect.size.y - 19.0;
        if timing_x + w + 12.0 < key_x - lw - 8.0 {
            self.annotation(cx, dvec2(timing_x, footer), &text, w, false);
        }
        self.annotation(cx, dvec2(key_x - lw - 6.0, footer), ends.get(0), lw, false);
        self.draw_spectrogram.ring.w = 1.0;
        self.draw_spectrogram.draw_abs(cx, rectangle(key_x, footer + 4.0, key_w, 6.0));
        self.annotation(cx, dvec2(key_x + key_w + 6.0, footer), ends.get(1), rw, false);
        if let Some(side) = side {
            // End labels align with the amplitude axis of the live/held slice.
            if lw+rw+14.0 < side.size.x {
                self.annotation(cx,dvec2(side.pos.x+3.0,footer),ends.get(0),lw,false);
                self.annotation(cx,dvec2(side.pos.x+side.size.x-rw-4.0,footer),ends.get(1),rw,false);
            }
        }
        self.line_text = text;
        self.peak_lines = ends;
        let enabled = cx.get_global_ref::<crate::Instrument>().is_some_and(|s| s.fft_markers[channel.index()]);
        if enabled && !preview {
            self.spectral_markers(cx, rect, if horizontal {film} else {own_top}, pixel, spectrum, floor, horizontal,
                header.y + if comparing { 44.0 } else { 21.0 });
        }
    }
}

#[cfg(test)]
mod scroll_tests {
    use super::*;

    fn phase(clock: Vec4f, pass: f32) -> f32 {
        (clock.x + (pass - clock.y).max(0.0) * clock.z).clamp(0.0, 1.0)
    }

    #[test]
    fn narrow_frequency_axes_keep_room_for_the_nyquist_label() {
        for width in [140., 240., 396., 544., 926., 1280.] {
            for span in [40_000., 50_000., 125_000., 1_000_000.] {
                let ticks = frequency_ticks(span, width);
                assert_eq!(ticks.first(), Some(&0.));
                assert_eq!(ticks.last(), Some(&span));
                assert!(ticks.windows(2).all(|p| (p[1] - p[0]) * width / span >= 90.));
            }
        }
    }

    #[test]
    fn normal_sweeps_cover_adjacent_columns_and_an_outage_stays_empty() {
        let start = Instant::now();
        let t = |ms| start + std::time::Duration::from_millis(ms);
        let mut axis = ScrollTime::default();
        // 960 physical columns over 30 s, updated by an 8 Hz scope.
        assert_eq!(axis.deposit(t(0), 960, true, 0.125), (1, 0));
        assert_eq!(axis.deposit(t(125), 960, true, 0.125), (4, 3));
        assert_eq!(axis.deposit(t(250), 960, true, 0.125), (4, 3));
        assert_eq!(axis.clock(t(260), 0., 960, true).w, 8.);
        assert_eq!(axis.deposit(t(1250), 960, true, 0.125), (32, 8));
        assert_eq!(axis.deposit(t(1251), 960, true, 0.125), (0, 0));
        assert_eq!(axis.deposit(t(65_000), 960, true, 0.125), (961, 0));
    }

    #[test]
    fn scroll_uses_fixed_time_buckets_and_holds_only_while_stopped() {
        let start = Instant::now();
        let t = |ms| start + std::time::Duration::from_millis(ms);
        let mut axis = ScrollTime::default();
        let columns = 300;
        assert_eq!(axis.deposit(t(0), columns, true, 0.1).0, 1);
        assert_eq!(axis.deposit(t(50), columns, true, 0.1).0, 0);
        assert_eq!(axis.deposit(t(150), columns, true, 0.1).0, 1);
        assert_eq!(axis.deposit(t(1150), columns, true, 0.1).0, 10);
        let live = axis.clock(t(1250), 5., columns, true);
        assert_eq!((live.x, live.z), (1.5, 10.));
        let stop = axis.clock(t(1350), 5.1, columns, false);
        assert_eq!(stop.x, axis.clock(t(9000), 13., columns, false).x);
        assert_eq!(stop.z, 0.);
        assert!(axis.clock(t(40_000), 45., columns, true).x > columns as f32);
        assert_eq!(axis.deposit(t(40_000), columns, true, 0.1).0, columns + 1);
        assert_eq!(axis.deposit(t(40_020), columns, false, 0.1).0, 0);
        assert_eq!(axis.clock(t(60_000), 65., columns, false).x, 1.);
    }

    #[test]
    fn panel_batch_covers_every_retained_fft_strip_front_to_back_across_wraps() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut ribbons = PanelRibbons::new(&mut cx, 7, 13, 24);
        for sweep in 0..150 {
            let db = |s: usize, bin: usize| -(s as f32) - bin as f32 / 32.0;
            let bins: Vec<_> = (0..13).map(|bin| db(sweep, bin)).collect();
            ribbons.deposit(&mut cx, sweep % 24, &bins);
            if sweep == 0 { continue; }
            let count = (sweep + 1).min(24);
            let gid = ribbons.batch(&mut cx, (sweep + 1) % 24, count);
            let v = cx.geometries[gid].vertices.as_f32().unwrap();
            let strips = crate::plot::surface_plot::tests::strips_drawn(cx.geometries[gid].indices.as_u32().unwrap(), 3 * ribbons.slot_vertices);
            assert!(strips.len() == count - 1 && strips.iter().all(|strip| strip.len() == 6 * 12));
            for (rank, strip) in strips.into_iter().enumerate() {
                let mut found = [[false; 13]; 2];
                for index in strip {
                    let i = 2 * index as usize;
                    let edge = usize::from(v[i] < 0.0);
                    let address = v[i].abs() as usize - 1;
                    let bin = address % ribbons.stride;
                    assert_eq!(address / ribbons.stride, (sweep - rank) % 24);
                    assert_eq!(v[i + 1], db(sweep - rank - edge, bin));
                    found[edge][bin] = true;
                }
                assert!(found.into_iter().flatten().all(|v| v));
            }
        }
    }

    #[test]
    fn panel_ribbons_keep_both_sweeps_extrema_at_the_original_bin() {
        let mut near = vec![-90.; 79];
        let mut far = near.clone();
        let columns = 7;
        for k in 0..near.len() {
            let other = near.len() - 1 - k;
            near[k] = -4.;
            far[other] = f32::NEG_INFINITY;
            let (mut a, mut b) = (Vec::new(), Vec::new());
            panel_edge(&near, columns, &mut a);
            panel_edge(&far, columns, &mut b);
            for edge in [&a, &b] {
                assert_eq!(edge[0].bin, 0);
                assert_eq!(edge.last().unwrap().bin, 78);
                assert!(edge.windows(2).all(|w| w[0].bin < w[1].bin));
            }
            assert!(a.contains(&Knot {bin: k, db: near[k]}));
            assert!(b.contains(&Knot {bin: other, db: far[other]}));
            let (mut indices, mut vertices) = (Vec::new(), Vec::new());
            panel_ribbon(&a, &b, &mut indices, &mut vertices);
            assert_eq!(indices.len(), 3 * (a.len() + b.len() - 2));
            assert!(indices.iter().all(|&i| 2*(i as usize) < vertices.len()));
            for ((sign, knot), vertex) in a.iter().map(|k| (1., k))
                .chain(b.iter().map(|k| (-1., k))).zip(vertices.chunks_exact(2)) {
                assert_eq!(vertex, [sign * (knot.bin + 1) as f32, knot.db]);
            }
            near[k] = -90.;
            far[other] = -90.;
        }
    }

    #[test]
    fn flyout_connects_every_original_fft_bin_and_uploads_it_at_every_depth() {
        for count in [112, 8193, 16385] {
            let atlas = FlyoutAtlas::new(count);
            assert_eq!(atlas.width, count.min(FLYOUT_ATLAS_WIDTH));
            let (vertices, indices) = flyout_strip(count);
            assert_eq!(vertices.len(), 4 * count);
            assert_eq!(indices.len(), 6 * (count - 1));
            for (bin, segment) in indices.chunks_exact(6).enumerate() {
                let i = 2 * bin as u32;
                assert_eq!(segment, [i, i + 1, i + 2, i + 2, i + 1, i + 3]);
                assert_eq!(&vertices[4 * bin..4 * bin + 8],
                    &[bin as f32, 0.0, bin as f32, 1.0, (bin + 1) as f32, 0.0, (bin + 1) as f32, 1.0]);
            }
            for capacity in [super::super::preview_plot::HISTORY_ROWS, 24, 64] {
                let stride = atlas.width * atlas.rows_per_sweep;
                let mut texels = vec![f32::NAN; capacity * stride];
                let mut input = vec![0.0; count];
                for slot in 0..capacity {
                    for (k, db) in input.iter_mut().enumerate() { *db = (k + slot * count) as f32; }
                    input[0] = f32::NEG_INFINITY;
                    atlas.store(&mut texels, slot, &input);
                }
                for slot in 0..capacity {
                    for k in 0..count {
                        // Reproduce the shader's float UV addressing, including
                        // both sides of each physical row seam and Nyquist.
                        let packed = k as f32 / atlas.width as f32;
                        let u = packed.fract() + 0.5 / atlas.width as f32;
                        let height = (capacity * atlas.rows_per_sweep) as f32;
                        let first = ((slot * atlas.rows_per_sweep) as f32 + 0.5) / height;
                        let v = first + packed.floor() * (1.0 / height);
                        let texel = (v * height) as usize * atlas.width + (u * atlas.width as f32) as usize;
                        assert_eq!(texels[texel], if k == 0 { f32::NEG_INFINITY } else { (k + slot * count) as f32 });
                    }
                    assert!(texels[slot * stride + count..(slot + 1) * stride].iter().all(|v| v.is_nan()));
                }
            }
        }
    }

    #[test]
    fn horizontal_fft_uses_physical_height_for_frequency_and_width_for_acquisitions() {
        assert_eq!(image_dimensions(1024, 600, true, false), (600, 1024));
        assert_eq!(image_dimensions(3072, 1664, true, true), (1664, 3072));
        assert_eq!(image_dimensions(6144, 4608, true, true), (4096, 4096));
        assert_eq!(image_dimensions(1024, 600, false, false), (1024, 96));
    }

    #[test]
    fn horizontal_fft_preserves_narrow_peaks_at_dc_interior_and_nyquist() {
        let mut bins = vec![-116.0; 8193];
        let mut pixels = vec![0.0; 600];
        bins[0] = -15.5;
        bins[2961] = -19.75;
        bins[2962] = -24.0;
        bins[8192] = -3.0;
        frequency_maxima(&bins, &mut pixels, false);
        assert_eq!(pixels[0], -15.5);
        assert_eq!(pixels[2961 * 600 / 8192], -19.75);
        assert_eq!(pixels[599], -3.0);
        assert_eq!(pixels.iter().filter(|&&db| db > -116.0).count(), 3);
        bins.fill(f32::NEG_INFINITY);
        frequency_maxima(&bins, &mut pixels, false);
        assert!(pixels.iter().all(|&db| db == NO_ENERGY_DB));
    }

    #[test]
    fn sparse_fft_uses_nearest_measured_levels_between_bin_centers() {
        let mut pixels = vec![0.0; 24];
        frequency_maxima(&[-96.0, -60.0, -32.0, -91.0], &mut pixels, false);
        assert_eq!(pixels[0], -96.0);
        assert_eq!(pixels[23], -91.0);
        assert!(pixels.iter().all(|p| [-96.0, -60.0, -32.0, -91.0].contains(p)));
    }

    #[test]
    fn spectrogram_scroll_preserves_phase_across_redraw_stop_and_generation_reset() {
        let origin = Instant::now();
        let mut reveal = RowReveal::new(5.0);
        reveal.deposit(origin, 1.0, true);
        assert_eq!(phase(reveal.shader_clock(1.0, true, 0.5), 1.0), 1.0);
        reveal.deposit(origin + std::time::Duration::from_millis(200), 1.2, true);
        let moving = reveal.shader_clock(1.2, true, 0.5);
        assert!((phase(moving, 1.3) - 0.5).abs() < 0.0001);
        assert_eq!(phase(reveal.shader_clock(1.3, true, 0.5), 1.3), phase(moving, 1.3));
        assert_eq!(phase(moving, 3.0), 1.0);
        let stopped = reveal.shader_clock(1.3, false, 0.5);
        assert_eq!(phase(stopped, 4.0), phase(stopped, 1.3));
        assert_eq!(phase(reveal.shader_clock(4.1, true, 0.5), 4.2), phase(stopped, 1.3));
        reveal.deposit(origin + std::time::Duration::from_secs(3), 4.3, false);
        assert_eq!(phase(reveal.shader_clock(4.3, false, 0.5), 4.3), 1.0);
        let mut fresh_generation = RowReveal::new(0.0);
        fresh_generation.deposit(origin, 0.0, true);
        assert_eq!(phase(fresh_generation.shader_clock(0.0, true, 0.5), 0.0), 1.0);
    }
}
