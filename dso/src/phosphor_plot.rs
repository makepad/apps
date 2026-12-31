//! Retained analog exposures and calibrated sample occurrence counts.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum FrontStroke {
    Hidden,
    Live,
    Fading(f32),
}

// One soft texel spans about four points. Its compact radial kernel ends
// three texels from the vertical interval swept by a physical column.
const GLOW_RADIUS: f32 = 3.0;

/// The device pixels along a side of a texel of the glow.
fn glow_step(cal: &PlotCalibration) -> usize { (4.0 / cal.pixel).ceil() as usize }

fn glow_size(cal: &PlotCalibration) -> (usize, usize) {
    let step = glow_step(cal);
    (cal.columns.div_ceil(step), cal.rows.div_ceil(step))
}

/// Lights the mask around the columns from `x.0` to `x.1`.
fn light_columns(mask: &mut [u8], width: usize, x: (f32, f32), top: f32, bottom: f32) {
    let left = (x.0 - GLOW_RADIUS).ceil() as usize;
    let right = ((x.1 + GLOW_RADIUS).ceil() as usize).min(width);
    let start = (top - GLOW_RADIUS).ceil() as usize;
    let end = ((bottom + GLOW_RADIUS).ceil() as usize).min(mask.len() / width);
    for y in start..end {
        let dy = (top - y as f32).max(y as f32 - bottom).max(0.);
        let row = &mut mask[y * width..(y + 1) * width];
        for col in left..right {
            let dx = (x.0 - col as f32).max(col as f32 - x.1).max(0.);
            let k = (1. - (dx*dx + dy*dy) / (GLOW_RADIUS * GLOW_RADIUS)).max(0.);
            // Repeated samples within the same spot cannot blow out the glow.
            row[col] = row[col].max((255. * k*k*k) as u8);
        }
    }
}

/// The stamps kept on the GPU: a pass that is never cleared draws each new sweep over the last
/// ones. A browser copies every upload to its GPU process, and a sweep that swings over the
/// whole plot dirties most of the image's rows.
struct DrawnStamps {
    pass: DrawPass,
    list: DrawList2d,
    /// The sweep to draw: columns from and to, rows from and to.
    spans: Vec<[usize; 4]>,
}

impl DrawnStamps {
    fn wanted(cx: &Cx) -> bool { cfg!(target_arch = "wasm32") && cx.gpu_info().float_color_targets }

    /// The image itself, zero everywhere.
    fn new(cx: &mut Cx, width: usize, height: usize) -> (Texture, Self) {
        let texture = Texture::new_with_format(cx, TextureFormat::RenderRf32 { size: TextureSize::Fixed { width, height }, initial: true });
        texture.set_transient(cx, false);
        let pass = DrawPass::new_with_name(cx, "phosphor stamps");
        pass.set_color_texture(cx, &texture, DrawPassClearColor::InitWith(vec4(0.0, 0.0, 0.0, 0.0)));
        pass.set_size(cx, dvec2(width as f64, height as f64));
        (texture, Self { pass, list: DrawList2d::new(cx), spans: Vec::new() })
    }

    fn add(&mut self, col: usize, start: usize, stop: usize) {
        match self.spans.last_mut() {
            Some([_, to, top, bottom]) if *to == col && (*top, *bottom) == (start, stop) => *to = col + 1,
            _ => self.spans.push([col, col + 1, start, stop]),
        }
    }

    fn draw(&mut self, cx: &mut Cx2d, sweep: &mut DrawPhosphorSweep, stamp: f32, width: usize, height: usize) {
        cx.make_child_pass(&self.pass);
        cx.begin_pass(&self.pass, Some(1.0));
        self.list.begin_always(cx);
        cx.begin_root_turtle(dvec2(width as f64, height as f64), Layout::flow_overlay());
        sweep.stamp = stamp;
        sweep.begin_many_instances(cx);
        for [from, to, top, bottom] in self.spans.drain(..) {
            sweep.draw_abs(cx, rectangle(from as f64, top as f64, (to - from) as f64, (bottom - top) as f64));
        }
        sweep.end_many_instances(cx);
        cx.end_pass_sized_turtle();
        self.list.end(cx);
        cx.end_pass(&self.pass);
    }
}

pub(super) struct PhosphorHistory {
    calibration: PlotCalibration,
    texture: Texture,
    /// Vector sweeps where `texture` is drawn, not uploaded.
    drawn: Option<DrawnStamps>,
    // Graded samples store a full-resolution count, vectors a soft R8 image
    // of the latest sweep. Sample dots leave this filtered binding unused.
    detail: Texture,
    graded: bool,
    dot_radius: usize,
    sample_source: Option<(crate::spectrum::SampleSource, usize)>,
    pub(super) observations: u32,
    clock: crate::persistence::Clock,
    pub(super) epoch: u64,
    record: Option<WaveformRecord>,
    latest_stamp: f32,
    row_stamps: Vec<f32>,
    latest_rows: std::ops::Range<usize>,
}

impl PhosphorHistory {
    fn new(cx: &mut Cx, calibration: PlotCalibration, origin: Instant, epoch: u64, sample_source: Option<(crate::spectrum::SampleSource, usize)>, graded: bool, dot_radius: usize) -> Self {
        let (width, height) = (calibration.columns, calibration.rows);
        let (texture, drawn) = if !graded && sample_source.is_none() && DrawnStamps::wanted(cx) {
            let (texture, drawn) = DrawnStamps::new(cx, width, height);
            (texture, Some(drawn))
        } else {
            (Texture::new_with_format(cx, TextureFormat::VecRf32 {
                width, height, data: Some(vec![0.0; width * height]), updated: TextureUpdated::Full,
            }), None)
        };
        let detail = Texture::new_with_format(cx, if graded {
            TextureFormat::VecBGRAu8_32 {
                width, height, data: Some(vec![0; width * height]), updated: TextureUpdated::Full,
            }
        } else {
            let (width, height) = if sample_source.is_some() { (1, 1) } else { glow_size(&calibration) };
            TextureFormat::VecRu8 {
                width, height, data: Some(vec![0; width * height]), unpack_row_length: None, updated: TextureUpdated::Full,
            }
        });
        Self {
            calibration, texture, drawn, detail, graded, dot_radius, sample_source, observations: 0, clock: crate::persistence::Clock::new(origin), epoch, record: None, latest_stamp: 0.0,
            row_stamps: vec![0.0; height], latest_rows: 0..0,
        }
    }

    fn deposit(&mut self, cx: &mut Cx, plot: Rect, frame: &Frame) {
        if self.record == Some(frame.waveform_record()) { return; }
        self.record = Some(frame.waveform_record());
        // The frozen clock can give distinct stopped acquisitions the same time.
        // Preserve their order so the shader can distinguish the latest stroke.
        let stamp = self.clock.stamp(frame.received_at).max(self.latest_stamp.next_up());
        self.latest_stamp = stamp;
        let (width, height) = (self.calibration.columns, self.calibration.rows);
        let pixel = self.calibration.pixel;
        let mut data = if self.drawn.is_some() { Vec::new() } else { self.texture.take_vec_f32(cx) };
        let mut counts = self.graded.then(|| self.detail.take_vec_u32(cx));
        if counts.is_some() { self.observations += 1; }
        let mut first = height;
        let mut end = 0;
        if let Some(hits) = &mut counts {
            let (_, samples, _, _) = crate::spectrum::source(frame);
            sample_pixels(&self.calibration, samples, |col, row| {
                let index = row * width + col;
                // One vote per pixel per acquisition, even if many ADC samples
                // from this record land there.
                if data[index] != stamp {
                    hits[index] += 1;
                    data[index] = stamp;
                    first = first.min(row);
                    end = end.max(row + 1);
                }
            });
        } else if self.sample_source.is_some() {
            let (_, samples, _, _) = crate::spectrum::source(frame);
            let radius = self.dot_radius;
            let mut previous = None;
            sample_pixels(&self.calibration, samples, |col, row| {
                if previous == Some((col, row)) { return; }
                previous = Some((col, row));
                let top = row.saturating_sub(radius);
                let bottom = (row + radius + 1).min(height);
                first = first.min(top);
                end = end.max(bottom);
                for y in top..bottom {
                    let dy = y.abs_diff(row);
                    let reach = (radius * radius - dy * dy).isqrt();
                    let left = col.saturating_sub(reach);
                    let right = (col + reach + 1).min(width);
                    data[y * width + left..y * width + right].fill(stamp);
                }
            });
        } else {
            let (w, h) = glow_size(&self.calibration);
            let mut mask = self.detail.take_vec_u8(cx);
            mask.fill(0);
            let scale_x = w as f32 / width as f32;
            let scale_y = h as f32 / (height as f64 * pixel) as f32;
            let at = |col: usize| (col as f32 + 0.5) * scale_x - 0.5;
            // The columns of half a texel light the soft mask as one.
            let half = (glow_step(&self.calibration) / 2).max(1);
            let mut light = |(first, last, top, bottom): (usize, usize, f64, f64)|
                light_columns(&mut mask, w, (at(first), at(last)), top as f32 * scale_y - 0.5, bottom as f32 * scale_y - 0.5);
            let mut lit: Option<(usize, usize, f64, f64)> = None;
            trace_columns(plot, frame, &self.calibration, |col, top, bottom| {
                let row = |y: f64| (y / pixel - 0.5).ceil().clamp(0.0, height as f64) as usize;
                let (start, stop) = (row(top), row(bottom));
                if start >= stop { return; }
                lit = Some(match lit {
                    Some((from, _, a, b)) if from / half == col / half => (from, col, a.min(top), b.max(bottom)),
                    before => { if let Some(part) = before { light(part); } (col, col, top, bottom) }
                });
                first = first.min(start);
                end = end.max(stop);
                if let Some(drawn) = &mut self.drawn { drawn.add(col, start, stop); }
                else { for y in start..stop { data[y * width + col] = stamp; } }
            });
            if let Some(part) = lit { light(part); }
            self.detail.put_back_vec_u8(cx, mask, None);
        }
        if first < end {
            self.row_stamps[first..end].fill(stamp);
            self.latest_rows = first..end;
        } else {
            self.latest_rows = 0..0;
        }
        if self.drawn.is_some() { return; }
        // DHO flat traces usually touch very few rows. The retained texture
        // uploads those rows on acquisition and needs no writes during decay.
        let dirty = if first < end {
            RectUsize::new(PointUsize::new(0, first), SizeUsize::new(width, end - first))
        } else {
            RectUsize::new(PointUsize::new(0, 0), SizeUsize::new(0, 0))
        };
        self.texture.put_back_vec_f32(cx, data, Some(dirty));
        if let Some(counts) = counts {
            self.detail.put_back_vec_u32(cx, counts, Some(dirty));
        }
    }

    fn visible_rows(&self, now: f32, stopped: bool, cutoff: f32) -> std::ops::Range<usize> {
        let visible = |stamp: &f32| *stamp > 0.0 && now - *stamp < cutoff;
        let mut first = self.row_stamps.iter().position(visible).unwrap_or(self.calibration.rows);
        let mut end = self.row_stamps.iter().rposition(visible).map_or(0, |row| row + 1);
        if stopped && !self.latest_rows.is_empty() {
            first = first.min(self.latest_rows.start);
            end = end.max(self.latest_rows.end);
        }
        first.min(end)..end
    }
}

/// Project actual timed samples only. Intermediate voltages on a vector
/// connecting two samples provide no evidence of an acquisition at that pixel.
fn sample_pixels(cal: &PlotCalibration, samples: &[f32], mut visit: impl FnMut(usize, usize)) {
    let span = cal.seconds_per_div * 10.0;
    let left = cal.delay_seconds - span * 0.5;
    let start = ((left - cal.x_origin) / cal.x_increment).ceil().max(0.0) as usize;
    let end = (((left + span - cal.x_origin) / cal.x_increment).floor() + 1.0).max(0.0) as usize;
    let end = end.min(samples.len());
    if start >= end || cal.columns == 0 || cal.rows == 0 { return; }
    let x0 = (cal.x_origin - left) / span;
    for (i, &sample) in samples[start..end].iter().enumerate() {
        let y = 0.5 - (f64::from(sample) + cal.offset_volts) / (8.0 * cal.volts_per_div);
        if !(0.0..=1.0).contains(&y) { continue; }
        let x = x0 + (start + i) as f64 * (cal.x_increment / span);
        let col = ((x * cal.width / cal.pixel).floor() as usize).min(cal.columns - 1);
        let row = ((y * cal.height / cal.pixel).floor() as usize).min(cal.rows - 1);
        visit(col, row);
    }
}

impl DsoPlot {
    pub(super) fn beam_core(&self, ink: Vec4f) -> Vec4f {
        let (target, strength) = if self.applied_theme.is_some_and(|theme| theme.is_light()) {
            (vec4f(0.07, 0.08, 0.11, ink.w), 0.28)
        } else {
            (vec4f(1.0, 1.0, 1.0, ink.w), 0.54)
        };
        let gain = (f32::from(self.appearance.trace_intensity) / 50.).min(1.);
        Vec4f::from_lerp(ink, target, gain * strength)
    }

    pub(super) fn draw_front(&mut self, cx: &mut Cx2d, plot: Rect, frame: &Frame, pixel: f64, ink: Vec4f, front: FrontStroke) {
        let ink = self.beam_core(ink);
        match front {
            FrontStroke::Live => self.live_trace(cx, plot, frame, pixel, ink),
            FrontStroke::Fading(time) => self.stroke_front(cx, plot, frame, pixel, ink, Some(time)),
            FrontStroke::Hidden => {}
        }
    }

    pub(super) fn phosphor_layer(&mut self, cx: &mut Cx2d, plot: Rect, frame: &Frame, pixel: f64, mode: crate::persistence::Persistence) -> FrontStroke {
        let i = usize::from(frame.channel.number() - 1);
        let (ink, tail) = self.waveform_colors(frame.channel);
        let tail = if self.applied_theme == Some(crate::display_appearance::Theme::Graphite) && i == 0 && self.trace_overrides[i].is_none() {
            self.appearance.trace_color(crate::display_appearance::Theme::Graphite.spectrum_ramp()[2], self.surface_color)
        } else { tail };
        // Warm-up can illuminate the trace, but never counts as an ADC hit.
        let graded = self.appearance.color_grade && !frame.synthetic_warmup;
        // At native Rigol size and on Retina, a two-point cell makes individual
        // probabilities readable. Count and display the same calibrated cells.
        let pixel = if graded { pixel.max(2.0) } else { pixel };
        let sampled = graded || self.appearance.sample_dots && !frame.synthetic_warmup;
        let radius = if sampled && !graded { (self.line_weight() * 0.5 / pixel).floor() as usize } else { 0 };
        let minimum = mode == crate::persistence::Persistence::Minimum;
        if minimum && !sampled {
            self.phosphor[i] = None;
            return FrontStroke::Live;
        }

        let mut calibration = PlotCalibration::new(plot, pixel, frame, self.wave_zoom);
        let source = if sampled {
            let (kind, samples, dt, origin) = crate::spectrum::source(frame);
            if !kind.timed() || samples.is_empty() {
                self.phosphor[i] = None;
                return if self.appearance.sample_dots { FrontStroke::Hidden } else { FrontStroke::Live };
            }
            calibration.x_origin = origin;
            calibration.x_increment = dt;
            Some((kind, samples.len()))
        } else { None };
        let height = calibration.rows;
        let reset = self.phosphor[i].as_ref().is_none_or(|h| h.calibration != calibration || h.epoch != self.appearance.phosphor_epoch
            || h.sample_source != source || h.dot_radius != radius || h.graded != graded
            || (h.observations == u32::MAX && h.record != Some(frame.waveform_record()))
            || h.record.is_some_and(|id| frame.waveform_record() < id));
        if reset { self.phosphor[i] = Some(PhosphorHistory::new(cx, calibration, frame.received_at, self.appearance.phosphor_epoch, source, graded, radius)); }
        let history = self.phosphor[i].as_mut().unwrap();
        let browsing = self.history_record.is_some();
        let stopped = !frame.running || browsing;
        let now = history.clock.advance(if browsing { frame.received_at } else { Instant::now() }, stopped);
        history.deposit(cx, plot, frame);
        if let Some(drawn) = history.drawn.as_mut().filter(|drawn| !drawn.spans.is_empty()) {
            self.draw_rect.end_many_instances(cx);
            drawn.draw(cx, &mut self.draw_phosphor_sweep, history.latest_stamp, history.calibration.columns, height);
            self.draw_rect.begin_many_instances(cx);
        }
        let last_only = minimum || stopped && !self.appearance.hold_history;
        if last_only && !sampled {
            return FrontStroke::Live;
        }
        let now = now.max(history.latest_stamp);
        let (half_life, cutoff) = if minimum { crate::persistence::Persistence::Infinite.decay() } else { mode.decay() };
        let decay = vec2f(half_life, if cutoff.is_finite() { cutoff } else { 0.0 });
        let hold_front = stopped || !cutoff.is_finite();
        let mut rows = if last_only { history.latest_rows.clone() } else { history.visible_rows(now, stopped, cutoff) };
        if rows.is_empty() { return FrontStroke::Hidden; }
        let gain = if sampled {
            0.0
        } else {
            // Include the entire kernel and its bilinear footprint in the same quad.
            let pad = (GLOW_RADIUS as usize + 1) * height.div_ceil(glow_size(&history.calibration).1);
            rows.start = rows.start.saturating_sub(pad);
            rows.end = (rows.end + pad).min(height);
            if self.applied_theme.is_some_and(|theme| theme.is_light()) { 0.095 } else { 0.52 }
        };

        self.draw_rect.end_many_instances(cx);
        let last_pass_time = cx.passes[cx.current_pass_id()].pass_uniforms.time;
        let draw = &mut self.draw_phosphor;
        draw.ink = ink;
        draw.tail_ink = tail;
        draw.beam = vec2f(history.latest_stamp, gain);
        draw.decay = decay;
        draw.grade = vec4f(history.observations as f32, if last_only { 1.0 } else { 0.0 }, f32::from(self.appearance.trace_intensity) / 50.0, 0.0);
        draw.clock = vec4f(now, last_pass_time, if hold_front { history.latest_stamp } else { -1.0 }, if stopped { 1.0 } else { 0.0 });
        let top = rows.start as f64 * pixel;
        let bottom = (rows.end as f64 * pixel).min(plot.size.y);
        let texture_height = height as f64 * pixel;
        let width_scale = plot.size.x / (history.calibration.columns as f64 * pixel);
        draw.uv_window = vec4f(0.0, (top / texture_height) as f32,
            width_scale as f32, ((bottom - top) / texture_height) as f32);
        draw.draw_vars.set_texture(0, &history.texture);
        draw.draw_vars.set_texture(1, &history.detail);
        draw.draw_abs(cx, rectangle(plot.pos.x, plot.pos.y + top, plot.size.x, bottom - top));
        let front = if sampled { FrontStroke::Hidden } else if hold_front { FrontStroke::Live } else { FrontStroke::Fading(last_pass_time - (now - history.latest_stamp)) };
        self.draw_fading_stroke.decay = decay;
        self.draw_rect.begin_many_instances(cx);
        front
    }
    pub(super) fn grade_legend(&mut self, cx: &mut Cx2d, plot: Rect, channel: usize) {
        if plot.size.x < 190.0 || plot.size.y < 100.0 { return; }
        let Some(history) = &self.phosphor[channel] else {
            let text = if self.appearance.sample_dots { "Sample dots need timed samples" } else { "Color grade needs timed samples" };
            let width = Self::text_width(&self.draw_text, cx, text);
            self.annotation(cx, dvec2(plot.pos.x + plot.size.x - width - 10.0, plot.pos.y + plot.size.y - 44.0), text, width, false);
            return;
        };
        let Some((source, _)) = history.sample_source else { return; };
        let source = if source == crate::spectrum::SampleSource::Raw { "RAW" } else { "timed display" };
        let observations = history.observations;
        let mut text = std::mem::take(&mut self.line_text);
        if self.appearance.color_grade {
            rewrite(&mut text, format_args!("CH{}  {observations} {source} captures   Hit rate 0–100%", channel + 1));
        } else { rewrite(&mut text, format_args!("CH{}  {source} sample dots", channel + 1)); }
        let mut width = Self::text_width(&self.draw_text, cx, &text);
        if width + 12.0 > plot.size.x && self.appearance.color_grade {
            rewrite(&mut text, format_args!("{observations} captures   0–100%"));
            width = Self::text_width(&self.draw_text, cx, &text);
        }
        if width + 12.0 > plot.size.x {
            self.line_text = text;
            return;
        }
        let x = plot.pos.x + plot.size.x - width - 10.0;
        let y = plot.pos.y + plot.size.y - 44.0;
        self.annotation(cx, dvec2(x, y), &text, width, false);
        self.line_text = text;
        if !self.appearance.color_grade { return; }
        self.draw_phosphor.grade.w = 1.0;
        self.draw_phosphor.draw_abs(cx, rectangle(x, y + 15.0, width, 3.0));
        self.draw_phosphor.grade.w = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beam_spill_follows_the_latest_record_without_spreading_exposure() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let plot = rectangle(0., 0., 161., 81.);
        let mut f = test_waveform(1);
        f.offset_volts = 0.;
        f.samples.fill(0.);
        let cal = PlotCalibration::new(plot, 1., &f, false);
        let (w, h) = glow_size(&cal);
        let mut history = PhosphorHistory::new(&mut cx, cal, f.received_at, 0, None, false, 0);
        history.deposit(&mut cx, plot, &f);
        let center = h / 2 * w + w / 2;
        let mask = history.detail.take_vec_u8(&mut cx);
        assert_eq!(mask[center], 255);
        assert!(mask[center] > mask[center+w] && mask[center+w] > mask[center+2*w]);
        history.detail.put_back_vec_u8(&mut cx, mask, None);
        f.hardware_frames += 1;
        f.samples.fill(2.);
        history.deposit(&mut cx, plot, &f);
        let mask = history.detail.take_vec_u8(&mut cx);
        assert_eq!(mask[center], 0);
        assert!(mask[center-5*w] > 240);
        let stamps = history.texture.take_vec_f32(&mut cx);
        assert_eq!(stamps[20*161 + 80], history.latest_stamp);
        assert_eq!(stamps[40*161 + 80], 1.);
        assert_eq!(stamps[39*161 + 80], 0.);
    }

    #[test]
    fn graded_cells_keep_one_vote_per_acquisition_without_optical_spill() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let plot = rectangle(0., 0., 160., 80.);
        let mut f = test_waveform(1);
        f.offset_volts = 0.;
        f.samples.fill(0.);
        f.timed_samples = Some(true);
        let cal = PlotCalibration::new(plot, 2., &f, false);
        let source = Some((crate::spectrum::SampleSource::TimedDisplay, f.samples.len()));
        let mut history = PhosphorHistory::new(&mut cx, cal, f.received_at, 0, source, true, 0);
        for id in [1, 1, 2] {
            f.hardware_frames = id;
            history.deposit(&mut cx, plot, &f);
        }
        assert_eq!(history.observations, 2);
        let hits = history.detail.take_vec_u32(&mut cx);
        assert_eq!(hits[20*80 + 40], 2);
        assert!(hits.iter().enumerate().all(|(i, &v)| v == 0 || (v == 2 && i / 80 == 20)));
    }
}
