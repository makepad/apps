//! Calibrated, one-sided dBV RMS spectrum and scrolling time-frequency history.
//! Each displayed column keeps the extrema of every FFT bin that falls into it.
use super::{rectangle, DrawSpectrumFlyout, DrawSpectrumImage, DrawSpectrumTrace, DsoPlot};
use crate::{capture::{Channel, Coupling, Frame, TriggerStatus}, spectrum::{CompareMode, Comparison, Spectrum}};
use makepad_widgets::*;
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

struct PanelRibbons {
    columns: usize,
    previous: Vec<Knot>,
    current: Vec<Knot>,
    geometry: Vec<Geometry>,
    indices: Vec<u32>,
    vertices: Vec<f32>,
}

impl PanelRibbons {
    fn deposit(&mut self, cx: &mut Cx, slot: usize, bins: &[f32]) {
        panel_edge(bins, self.columns, &mut self.current);
        if !self.previous.is_empty() {
            panel_ribbon(&self.current, &self.previous, &mut self.indices, &mut self.vertices);
            self.geometry[slot].update_with_recycled_buffers(cx, &mut self.indices, &mut self.vertices);
        }
        std::mem::swap(&mut self.current, &mut self.previous);
    }
}

const STRIPS_PER_BLOCK: u64 = 4;

// Strip i connects sweeps i−1 and i. Keep the newest strip live at the
// front and partition all older strips, inclusive, in fixed ordinal groups.
fn flyout_blocks(oldest: u64, newest: u64) -> impl Iterator<Item = (u64, u64, u64)> {
    (oldest / STRIPS_PER_BLOCK..newest.saturating_sub(1).div_ceil(STRIPS_PER_BLOCK)).filter_map(move |group| {
        let first = (group * STRIPS_PER_BLOCK + 1).max(oldest + 1);
        let last = ((group + 1) * STRIPS_PER_BLOCK).min(newest.saturating_sub(1));
        (first <= last).then_some((group, first, last))
    })
}

fn sweep_scale(rate: f32, age: u64) -> f32 { (-rate * age as f32).exp2() }

struct FlyoutRows {
    atlas: FlyoutAtlas,
    sampled: Option<(Texture, GeometryId)>,
    ribbons: Option<PanelRibbons>,
    arrivals: Vec<Instant>,
    // The ordinal counts only distinct completed FFTs and advances across
    // texture-ring wraps. It gives cached strips a stable acquisition identity.
    deposits: u64,
    bounds: Vec<(f32, f32)>,
    blocks: Vec<Option<FlyoutBlock>>,
    next: usize,
    occupied: usize,
}

#[derive(PartialEq)]
struct BlockStamp {
    theme: crate::display_appearance::Theme,
    first: u64,
    last: u64,
    width: u32,
    height: u32,
    rate: f32,
    floor: f32,
}

struct FlyoutBlock {
    target: RenderTarget,
    stamp: Option<BlockStamp>,
    top: u32,
}

impl FlyoutRows {
    fn new(cx: &mut Cx, bins: usize, capacity: usize, panel_columns: Option<usize>) -> Self {
        let atlas = FlyoutAtlas::new(bins);
        let sampled = panel_columns.is_none().then(|| {
            let height = capacity * atlas.rows_per_sweep;
            let texture = Texture::new_with_format(cx, TextureFormat::VecRf32 {
                width: atlas.width, height, data: Some(vec![f32::NEG_INFINITY; atlas.width * height]),
                updated: TextureUpdated::Full,
            });
            let key = LiveId::from_num(id!(dso_fft_native_strip).0, bins as u64);
            let geometry = cx.shared_geometry(key, |cx| {
                let (vertices, indices) = flyout_strip(bins);
                let geometry = Geometry::new(cx);
                geometry.update(cx, indices, vertices);
                geometry
            });
            (texture, geometry)
        });
        let ribbons = panel_columns.map(|columns| PanelRibbons {
            columns, previous: Vec::new(), current: Vec::new(), geometry: (0..capacity).map(|_| Geometry::new(cx)).collect(),
            indices: Vec::new(), vertices: Vec::new(),
        });
        let pool_size = if ribbons.is_some() { capacity.div_ceil(STRIPS_PER_BLOCK as usize) + 1 } else { 0 };
        Self { sampled, ribbons, atlas, arrivals: vec![Instant::now(); capacity], deposits: 0,
            bounds: vec![(0.0, 0.0); capacity], blocks: (0..pool_size).map(|_| None).collect(), next: 0, occupied: 0 }
    }

    fn deposit(&mut self, cx: &mut Cx, bins: &[f32], now: Instant) {
        let slot = self.next;
        self.arrivals[slot] = now;
        self.deposits += 1;
        if let Some(ribbons) = &mut self.ribbons {
            ribbons.deposit(cx, slot, bins);
            self.bounds[slot] = bins.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), &db| (low.min(db), high.max(db)));
        }
        self.next = (slot + 1) % self.arrivals.len();
        self.occupied = (self.occupied + 1).min(self.arrivals.len());
        let Some((texture, _)) = &self.sampled else { return; };
        let mut texels = texture.take_vec_f32(cx);
        self.atlas.store(&mut texels, slot, bins);
        let rows = self.atlas.rows_per_sweep;
        let dirty = RectUsize::new(PointUsize::new(0, slot * rows), SizeUsize::new(self.atlas.width, rows));
        texture.put_back_vec_f32(cx, texels, Some(dirty));
    }

    fn prepare_strip(&self, draw: &mut DrawSpectrumFlyout, floor: f32, depth: f32) {
        let height = (self.arrivals.len() * self.atlas.rows_per_sweep) as f32;
        draw.axes = vec4f(floor, 1.0 / RANGE_DB, depth, 1.0 / (self.atlas.bins - 1) as f32);
        draw.atlas_pixel = vec2f(1.0 / self.atlas.width as f32, 1.0 / height);
        if let Some((texture, geometry)) = &self.sampled {
            draw.draw_vars.geometry_id = Some(*geometry);
            draw.draw_vars.set_texture(0, texture);
        }
    }

    fn draw_panel(&mut self, cx: &mut Cx2d, front: &mut DrawSpectrumFlyout, mesh: &mut DrawSpectrumFlyout,
        image: &mut DrawSpectrumImage, rect: Rect, clock: Vec4f, depth: f64, floor: f32, pixel: f64, theme: crate::display_appearance::Theme)
    {
        if self.occupied < 2 { return; }
        let capacity = self.arrivals.len();
        let newest = self.deposits - 1;
        let oldest = self.deposits - self.occupied as u64;
        let slot = |ordinal: u64| (ordinal % capacity as u64) as usize;
        let ribbons = &self.ribbons.as_ref().unwrap().geometry;
        let rate = 1.5 * depth.clamp(0.2, 1.0) as f32 / (capacity - 1) as f32;
        let width = (rect.size.x / pixel).ceil().max(1.0) as u32;
        let height = (rect.size.y / pixel).ceil().max(1.0) as u32;
        self.prepare_strip(mesh, floor, rate);
        self.prepare_strip(front, floor, rate);
        image.clock = clock;
        for (group, first, last) in flyout_blocks(oldest, newest) {
            let stamp = BlockStamp { first, last, width, height, rate, floor, theme };
            let pool_slot = (group % self.blocks.len() as u64) as usize;
            let block = self.blocks[pool_slot].get_or_insert_with(|| FlyoutBlock {
                target: RenderTarget::new(cx, "DSO full-bin FFT block"), stamp: None, top: 0,
            });
            if block.stamp.as_ref() != Some(&stamp) {
                // All triangle interiors lie within the projected bounds of
                // their measured vertices. Allow a texel for bilinear edges.
                let (mut top, mut bottom) = (1.0_f32, 0.0_f32);
                for sweep in first - 1..=last {
                    let (low, high) = self.bounds[slot(sweep)];
                    let scale = sweep_scale(rate, last - sweep);
                    let y = |db: f32| 0.045 + (0.955 - ((db - floor) / RANGE_DB).clamp(0.0, 1.0)) * scale;
                    top = top.min(y(high));
                    bottom = bottom.max(y(low));
                }
                // Align the crop to tile rows so a few pixels of changing
                // noise seldom force the reusable edge target to reallocate.
                let y0 = (((top * height as f32).floor() as u32).saturating_sub(2) / 32) * 32;
                let y1 = (((bottom * height as f32).ceil() as u32 + 2).div_ceil(32) * 32).min(height);
                block.target.ensure_kept(cx, (width, (y1 - y0).max(1)), RenderTargetFormat::Bgra8);
                block.target.begin(cx, vec4f(0.0, 0.0, 0.0, 0.0));
                let local = rectangle(0.0, -f64::from(y0), f64::from(width), f64::from(height));
                for i in first..=last {
                    mesh.draw_vars.geometry_id = Some(ribbons[slot(i)].geometry_id());
                    mesh.layers = vec4f(0.0, 0.0, sweep_scale(rate, last - i), sweep_scale(rate, last - i + 1));
                    mesh.draw_abs(cx, local);
                }
                block.target.end(cx);
                block.top = y0;
                block.stamp = Some(stamp);
            }
            image.view = vec4f((newest - last) as f32, rate, block.top as f32 / height as f32,
                block.target.size().1 as f32 / height as f32);
            image.draw_vars.set_texture(0, &block.target.texture);
            image.draw_abs(cx, rect);
        }
        // Its youngest edge stays exactly on the calibrated dBV axes while the
        // previous acquisition recedes. No image warp can satisfy both edges.
        front.clock = clock;
        front.draw_vars.geometry_id = Some(ribbons[slot(newest)].geometry_id());
        front.draw_abs(cx, rect);
    }

    fn draw(&self, cx: &mut Cx2d, draw: &mut DrawSpectrumFlyout, rect: Rect, mut clock: Vec4f, depth: f64, floor: f32) {
        if self.occupied < 2 { return; }
        let capacity = self.arrivals.len();
        let slot = |rank: usize| (self.next + capacity - 1 - rank) % capacity;
        let latest = self.arrivals[slot(0)];
        let age = |index: usize| latest.saturating_duration_since(self.arrivals[index]).as_secs_f32();
        let height = (capacity * self.atlas.rows_per_sweep) as f32;
        let v = |index: usize| ((index * self.atlas.rows_per_sweep) as f32 + 0.5) / height;
        // A duplicate FFT never advances the observed time interval.
        clock.w = age(slot(1)).min(1.0);
        draw.clock = clock;
        self.prepare_strip(draw, floor, depth.clamp(0.2, 1.0) as f32);
        draw.begin_many_instances(cx);
        for rank in (1..self.occupied).rev() {
            let (near, far) = (slot(rank - 1), slot(rank));
            draw.layers = vec4f(v(near), v(far), age(near), age(far));
            draw.draw_abs(cx, rect);
        }
        draw.end_many_instances(cx);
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
            panel_trace: (!horizontal && !desktop && preview.is_none()).then(|| PanelTrace::new(cx)), comparison: ComparisonInk::default(), flyout, history: Some(history), suspended_rows: Vec::new(), reference: Reference::new(frame), hardware_id: None, result_id: None, next: 0, occupied: 0 }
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
            flyout.deposit(cx, if flyout.atlas.bins == bins.len() { bins } else { row }, now);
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

pub(super) fn hz(value: f64, digits: usize) -> String {
    crate::quantity(value, digits, "Hz", &[(1e9, "G"), (1e6, "M"), (1e3, "k"), (1.0, "")])
}

fn frequency_ticks(max: f64, available: f64) -> Vec<f64> {
    let raw = max / (available / 135.0).clamp(3.0, 9.0);
    let decade = 10.0_f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0].into_iter().find(|m| m * decade >= raw).unwrap_or(10.0) * decade;
    let mut ticks = vec![0.0];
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

    fn spectral_markers(&mut self, cx: &mut Cx2d, rect: Rect, trace: Rect, pixel: f64, spectrum: &Spectrum, floor: f32, scroll: bool) {
        if rect.size.x < 105.0 || rect.size.y < 76.0 { return; }
        let ink = vec4f(1.0, 0.83, 0.60, 1.0);
        let old = self.draw_readout.color;
        self.draw_readout.color = ink;
        let mut list = Vec::with_capacity(4);
        if !spectrum.source.timed() {
            list.push("Peak markers need timed samples".to_owned());
        } else if spectrum.peaks.is_empty() {
            list.push("No spectral peaks".to_owned());
        } else {
            list.push(format!("Peaks  ·  Hann ENBW {}", hz(1.5 * spectrum.resolution_hz, 3)));
            let mut tags: Vec<Vec2d> = Vec::new();
            for (i, p) in spectrum.peaks.iter().enumerate() {
                let f = if p.hz == 0.0 { "DC".into() } else { hz(p.hz, 5) };
                list.push(format!("{}   {f}   {:.1} dBV RMS", i + 1, p.dbv));
                let freq = p.hz / spectrum.nyquist_hz;
                let level = (p.dbv - f64::from(floor)) / f64::from(RANGE_DB);
                if !(0.0..=1.0).contains(&level) && !scroll { continue; }
                let at = if scroll { dvec2(trace.size.x - 4.0, (1.0-freq)*trace.size.y) }
                    else { dvec2(freq*trace.size.x, (1.0-level)*trace.size.y) };
                // Keep the on-trace tip at its measured coordinates. If the
                // title covers it, the ranked list still gives its exact value.
                if at.y < 28.0 { continue; }
                let pos = trace.pos + at;
                let draw = &mut self.draw_meter_stroke;
                cx.push_clip_rect(trace);
                draw.begin_stroke(cx, ink, 1.7, pixel);
                let stem = if !scroll && at.x < 8.0 { dvec2(9.0, 0.0) }
                    else if scroll || at.x > trace.size.x - 8.0 { dvec2(-9.0, 0.0) } else if at.y < 42.0 { dvec2(0.0, 9.0) } else { dvec2(0.0, -9.0) };
                let wing = dvec2(-stem.y, stem.x) * 0.47;
                let wing_end = |point: Vec2d| dvec2(point.x.clamp(trace.pos.x+pixel,trace.pos.x+trace.size.x-pixel),
                    point.y.clamp(trace.pos.y+pixel,trace.pos.y+trace.size.y-pixel));
                draw.stroke_segment(cx, pos, wing_end(pos + stem + wing));
                draw.stroke_segment(cx, pos, wing_end(pos + stem - wing));
                draw.end_many_instances(cx);
                let tag = (i+1).to_string();
                let label = dvec2((pos.x + stem.x - 4.0).clamp(rect.pos.x + 2.0, rect.pos.x + rect.size.x - 11.0),
                    (pos.y + stem.y + if stem.y > 0.0 { 2.0 } else { -13.0 }).clamp(rect.pos.y+27.0, rect.pos.y+rect.size.y-15.0));
                // The numbered list remains authoritative when a cluster lies
                // against the dBV axis or two number plates would overlap.
                if (scroll || pos.x >= trace.pos.x + 60.0) && tags.iter().all(|p| (p.x-label.x).abs() > 17.0 || (p.y-label.y).abs() > 18.0) {
                    self.annotation(cx,label,&tag,8.0,true);
                    tags.push(label);
                }
                cx.pop_clip_rect();
            }
        }
        let widths: Vec<_> = list.iter().map(|s| Self::text_width(&self.draw_readout, cx, s)).collect();
        let right = rect.pos.x + rect.size.x - 10.0;
        let start = (right-widths.iter().copied().fold(0.0,f64::max)).max(rect.pos.x+6.0);
        for (n,(line,w)) in list.iter().zip(widths).enumerate() {
            let y = rect.pos.y + 51.0 + n as f64*19.0;
            if y+17.0 > rect.pos.y+rect.size.y-19.0 { break; }
            if start+w <= right+0.5 { self.annotation(cx,dvec2(start,y),line,w,true); }
        }
        self.draw_readout.color = old;
    }

    pub(super) fn spectrum_plot(&mut self, cx: &mut Cx2d, rect: Rect, pixel: f64, mode: crate::RenderMode, depth: f64, frame: Option<&Frame>, result: Option<&Spectrum>, status: &str, channel: Channel, label: &str, at_origin: bool, overlays_visible: bool, others: super::overlay_plot::SharedSpectra) {
        let horizontal = mode == crate::RenderMode::SpectrumScroll;
        let flyout = mode == crate::RenderMode::SpectrumFlyout;
        let title = if horizontal { "Spectrogram" } else if flyout { "FFT Flyout" } else { "Spectrum" };
        let top = if flyout { rect } else { rectangle(rect.pos.x, rect.pos.y, rect.size.x, (rect.size.y * 0.63 / pixel).round() * pixel) };
        let mut film = if horizontal || flyout { rect } else { rectangle(rect.pos.x, rect.pos.y + top.size.y, rect.size.x, rect.size.y - top.size.y) };
        let inset = if at_origin && cfg!(target_os = "macos") { 90.0 } else { 10.0 };
        let header = dvec2(rect.pos.x + inset, rect.pos.y + 9.0);
        let i = usize::from(channel.number() - 1);
        let result = frame.zip(result).filter(|(f, s)| drawable(f, s));
        let Some((frame, spectrum)) = result else {
            self.spectrum_history[i] = None;
            self.scroll_history[i] = None;
            self.paint_surface(cx, rect);
            let reason = if status.is_empty() { "Waiting for FFT" } else { status };
            if overlays_visible { self.draw_readout.draw_abs(cx, header, &format!("{label}   {title}   {reason}")); }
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
                for r in &history[end.saturating_sub(rows)..end] {surface.deposit(cx,&r.bins_dbv,r.received_at);}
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
        let ticks = frequency_ticks(span_hz, if horizontal { rect.size.y } else { rect.size.x });
        let scroll_extent = if horizontal { film.size.x } else { film.size.y };
        let clock = cache.reveal.shader_clock(pass_time, running, (capacity as f64 * pixel / scroll_extent) as f32);

        if comparing {
            cache.comparison.update(cx,width,reference,comparison.as_deref(),side.map(|_| spectrum));
        }
        if let Some(texture) = &cache.trace {
            if !self.on_surface {
                self.draw_rect.color = self.surface_color;
                self.draw_rect.draw_abs(cx, top);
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

            if flyout {
                if let Some(rows) = &mut cache.flyout {
                    if desktop || preview {
                        rows.draw(cx, &mut self.draw_fft_flyout, own_top, clock, depth, floor);
                    } else {
                        rows.draw_panel(cx, &mut self.draw_fft_panel, &mut self.draw_fft_block, &mut self.draw_fft_image,
                            own_top, clock, depth, floor, pixel, self.applied_theme.unwrap_or_default());
                    }
                }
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
                self.draw_spectrum.draw_vars.set_texture(0,t);
                self.draw_spectrum.draw_abs(cx,own_top);
            }
            if shared {
                self.draw_spectrum.tint = vec4f(inks[i].x, inks[i].y, inks[i].z, 1.0);
            }
            self.draw_spectrum.style = vec2f(0.0,0.0);
            self.draw_spectrum.draw_vars.set_texture(0, texture);
            if let Some(panel) = &mut cache.panel_trace {
                panel.draw(cx, &mut self.draw_spectrum, own_top, reference, width, physical_height, spectrum.result_id);
            } else {
                self.draw_spectrum.draw_abs(cx, own_top);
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
            self.draw_rect.color = vec4f(0.22,0.26,0.35,1.0);
            for i in 0..5 {
                let x = side.pos.x + side.size.x * i as f64 / 5.0;
                self.draw_rect.draw_abs(cx, rectangle(x,side.pos.y,pixel,side.size.y));
            }
            let amplitude = (side.size.x/pixel) as f32;
            self.draw_spectrum.levels = vec4f(reference,amplitude/RANGE_DB,width as f32,amplitude);
            for (ink, texture) in [(1.0,comparison.as_ref().and(cache.comparison.comparison.as_ref())),(0.0,cache.comparison.live.as_ref())] {
                if let Some(t) = texture {
                    self.draw_spectrum.style = vec2f(ink,1.0);
                    self.draw_spectrum.draw_vars.set_texture(0,t);
                    self.draw_spectrum.draw_abs(cx,side);
                }
            }
        }
        if !overlays_visible { return; }

        let old_header = self.draw_readout.color;
        let ink = self.channel_colors(channel).0;
        let peak = match (spectrum.peak_hz, spectrum.peak_dbv) {
            (Some(f), Some(db)) if spectrum.source.timed() => format!("Peak {}  {db:.1} dBV RMS", hz(f, 5)),
            (Some(f), Some(db)) => format!("Display estimate ~{}  {db:.1} dBV", hz(f, 4)),
            _ => "Peak —".to_owned(),
        };
        let run = match trigger { TriggerStatus::Stopped => "STOP", TriggerStatus::Waiting => "WAIT", _ => "RUN" };
        let headers = [label.to_owned(), run.to_owned(), format!("{title} · {}", spectrum.source.label()), peak];
        let right_inset = if at_origin { 80.0 } else { 10.0 };
        let mut x = header.x;
        for (idx, text) in headers.iter().enumerate() {
            let w = Self::text_width(&self.draw_readout, cx, text);
            if x + w > rect.pos.x + rect.size.x - right_inset { break; }
            self.draw_readout.color = if idx == 0 { ink } else { old_header };
            self.annotation(cx, dvec2(x, header.y), text, w, true);
            x += w + 14.0;
        }
        self.draw_readout.color = old_header;

        if comparing {
            let detail = if !spectrum.source.timed() { "timed samples required".to_owned() }
                else { comparison.as_ref().map_or_else(|| "waiting for sweep".to_owned(), |c| format!("{} {}", c.count, if c.count == 1 { "sweep" } else { "sweeps" })) };
            let badge = format!("{}  ·  {detail}",compare_mode.label());
            let w = Self::text_width(&self.draw_readout,cx,&badge);
            let x = rect.pos.x + inset;
            if x + w + 9.0 <= rect.pos.x + rect.size.x {
                self.draw_readout.color = vec4f(0.39,0.94,0.87,1.0);
                self.annotation(cx,dvec2(x,header.y+23.0),&badge,w,true);
                self.draw_readout.color = vec4f(1.0,0.88,0.69,1.0);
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
                self.draw_rect.color = vec4f(0.67, 0.64, 0.72, 0.72);
                self.draw_rect.draw_abs(cx, rectangle(rect.pos.x, y, 14.0, pixel));
                let text = hz(f, 4);
                let w = Self::text_width(&self.draw_text, cx, &text);
                self.annotation(cx, dvec2(rect.pos.x + 7.0, y - 16.0), &text, w, false);
            }
            let high = format!("{} Nyquist", hz(spectrum.nyquist_hz, 4));
            let w = Self::text_width(&self.draw_text, cx, &high);
            let high_x = film.pos.x + film.size.x - w - right_inset;
            let high_y = if high_x > x + 8.0 { header.y } else { header.y + if comparing { 45.0 } else { 23.0 } };
            self.annotation(cx, dvec2(high_x.max(rect.pos.x + 7.0), high_y), &high, w, false);
            let dc = "DC · 0 Hz";
            let w = Self::text_width(&self.draw_text, cx, dc);
            self.annotation(cx, dvec2(rect.pos.x + 8.0, rect.pos.y + rect.size.y - 19.0), dc, w, false);
            timing_x += w + 23.0;
            let latest = format!("{SCROLL_SECONDS} s history  ·  newest →");
            let w = Self::text_width(&self.draw_text, cx, &latest);
            if rect.size.x > w + 130.0 {
                self.annotation(cx, dvec2((film.pos.x + film.size.x - w - 9.0).max(film.pos.x), rect.pos.y + rect.size.y - 39.0), &latest, w, false);
            }
        } else {
            // Keep the axis labels on the data grid without covering the endpoints
            // of the frequency axis or the window controls.
            let frequency_label_y = top.pos.y + top.size.y - if flyout { 39.0 } else { 18.0 };
            for n in 1..5 {
                let text = format!("{:.0} dBV", reference - n as f32 * 20.0);
                let y = top.pos.y + top.size.y * n as f64 / 5.0 - 15.0;
                if y <= header.y + 19.0 || y + 18.0 > frequency_label_y { continue; }
                let w = Self::text_width(&self.draw_text, cx, &text);
                self.annotation(cx, dvec2(top.pos.x + 7.0, y), &text, w, false);
            }
            for f in ticks {
                let text = hz(f, 4);
                let w = Self::text_width(&self.draw_text, cx, &text);
                let x = (top.size.x * f / span_hz - w * 0.5).clamp(7.0, (top.size.x - w - 7.0).max(7.0));
                self.annotation(cx, dvec2(top.pos.x + x, frequency_label_y), &text, w, false);
            }
            if !flyout {
                self.draw_rect.color = vec4f(0.36, 0.29, 0.48, 1.0);
                self.draw_rect.draw_abs(cx, rectangle(film.pos.x, film.pos.y, film.size.x, pixel));
                let latest = format!("{}Spectrogram   ↑ newest   {count} sweeps", if shared { format!("CH{}  ", channel.number()) } else { String::new() });
                let w = Self::text_width(&self.draw_text, cx, &latest);
                self.annotation(cx, dvec2(film.pos.x + 8.0, film.pos.y + 5.0), &latest, w, false);
            }

        }
        let timing = format!("FFT bin {}    1/T {}    Aperture {}", hz(spectrum.bin_hz, 3), hz(spectrum.resolution_hz, 3),
            crate::seconds(spectrum.record_duration_s, 3));
        let w = Self::text_width(&self.draw_text, cx, &timing);
        let key_w = if rect.size.x >= 640.0 { 100.0 } else { 48.0 };
        let left_label = format!("{floor:.0}");
        let right_label = format!("{reference:.0} dBV");
        let lw = Self::text_width(&self.draw_text, cx, &left_label);
        let rw = Self::text_width(&self.draw_text, cx, &right_label);
        let key_x = film.pos.x + film.size.x - 13.0 - rw - key_w;
        let footer = rect.pos.y + rect.size.y - 19.0;
        if timing_x + w + 12.0 < key_x - lw - 8.0 {
            self.annotation(cx, dvec2(timing_x, footer), &timing, w, false);
        }
        self.annotation(cx, dvec2(key_x - lw - 6.0, footer), &left_label, lw, false);
        self.draw_spectrogram.ring.w = 1.0;
        self.draw_spectrogram.draw_abs(cx, rectangle(key_x, footer + 4.0, key_w, 6.0));
        self.annotation(cx, dvec2(key_x + key_w + 6.0, footer), &right_label, rw, false);
        if let Some(side) = side {
            // End labels align with the amplitude axis of the live/held slice.
            let low = format!("{floor:.0}");
            let high = format!("{reference:.0} dBV");
            let a = Self::text_width(&self.draw_text,cx,&low);
            let b = Self::text_width(&self.draw_text,cx,&high);
            if a+b+14.0 < side.size.x {
                self.annotation(cx,dvec2(side.pos.x+3.0,footer),&low,a,false);
                self.annotation(cx,dvec2(side.pos.x+side.size.x-b-4.0,footer),&high,b,false);
            }
        }
        let enabled = cx.get_global_ref::<crate::Instrument>().is_some_and(|s| s.fft_markers[channel.index()]);
        if enabled && !preview { self.spectral_markers(cx, rect, if horizontal {film} else {own_top}, pixel, spectrum, floor, horizontal); }
    }
}

#[cfg(test)]
mod scroll_tests {
    use super::*;

    fn phase(clock: Vec4f, pass: f32) -> f32 {
        (clock.x + (pass - clock.y).max(0.0) * clock.z).clamp(0.0, 1.0)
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
    fn cached_blocks_cover_every_retained_strip_and_project_continuously() {
        for newest in 0_u64..150 {
            let oldest = newest.saturating_sub(23);
            let mut strips = Vec::new();
            let mut used = [false; 7];
            for (group, first, last) in flyout_blocks(oldest, newest) {
                let pool = group as usize % used.len();
                assert!(!used[pool]);
                used[pool] = true;
                assert!(last - first < STRIPS_PER_BLOCK);
                strips.extend(first..=last);
                for i in first - 1..=last {
                    for rate in [0.013_f32, 0.042, 0.065] {
                        for phase in [0.0, 0.25, 0.5, 1.0] {
                            let block_age = (newest - last) as f32 - 1.0 + phase;
                            let total_age = (newest - i) as f32 - 1.0 + phase;
                            let image_scale = (-block_age * rate).exp2() * sweep_scale(rate, last - i);
                            assert!((image_scale - (-total_age * rate).exp2()).abs() < 2e-7);
                        }
                    }
                }
            }
            if newest > oldest { strips.push(newest); }
            assert_eq!(strips, (oldest + 1..=newest).collect::<Vec<_>>());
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
