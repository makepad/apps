//! Retained analog exposures and calibrated sample occurrence counts.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum FrontStroke {
    Hidden,
    Live,
    Fading(f32),
}

pub(super) struct PhosphorHistory {
    calibration: PlotCalibration,
    texture: Texture,
    counts: Option<Texture>,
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
        let texture = Texture::new_with_format(cx, TextureFormat::VecRf32 {
            width, height, data: Some(vec![0.0; width * height]), updated: TextureUpdated::Full,
        });
        let counts = graded.then(|| Texture::new_with_format(cx, TextureFormat::VecBGRAu8_32 {
            width, height, data: Some(vec![0; width * height]), updated: TextureUpdated::Full,
        }));
        Self {
            calibration, texture, counts, dot_radius, sample_source, observations: 0, clock: crate::persistence::Clock::new(origin), epoch, record: None, latest_stamp: 0.0,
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
        let mut data = self.texture.take_vec_f32(cx);
        let mut counts = self.counts.as_ref().map(|t| t.take_vec_u32(cx));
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
            trace_columns(plot, frame, &self.calibration, |col, top, bottom| {
                let row = |y: f64| (y / pixel - 0.5).ceil().clamp(0.0, height as f64) as usize;
                let (start, stop) = (row(top), row(bottom));
                if start >= stop { return; }
                first = first.min(start);
                end = end.max(stop);
                for y in start..stop { data[y * width + col] = stamp; }
            });
        }
        if first < end {
            self.row_stamps[first..end].fill(stamp);
            self.latest_rows = first..end;
        } else {
            self.latest_rows = 0..0;
        }
        // DHO flat traces usually touch very few rows. The retained texture
        // uploads those rows on acquisition and needs no writes during decay.
        let dirty = if first < end {
            RectUsize::new(PointUsize::new(0, first), SizeUsize::new(width, end - first))
        } else {
            RectUsize::new(PointUsize::new(0, 0), SizeUsize::new(0, 0))
        };
        self.texture.put_back_vec_f32(cx, data, Some(dirty));
        if let (Some(texture), Some(counts)) = (&self.counts, counts) {
            texture.put_back_vec_u32(cx, counts, Some(dirty));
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
    pub(super) fn draw_front(&mut self, cx: &mut Cx2d, plot: Rect, frame: &Frame, pixel: f64, ink: Vec4f, front: FrontStroke) {
        match front {
            FrontStroke::Live => self.live_trace(cx, plot, frame, pixel, ink),
            FrontStroke::Fading(time) => self.stroke_front(cx, plot, frame, pixel, ink, Some(time)),
            FrontStroke::Hidden => {}
        }
    }

    pub(super) fn phosphor_layer(&mut self, cx: &mut Cx2d, plot: Rect, frame: &Frame, pixel: f64, mode: crate::persistence::Persistence) -> FrontStroke {
        let i = usize::from(frame.channel.number() - 1);
        let (ink, tail) = self.waveform_colors(frame.channel);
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
            || h.sample_source != source || h.dot_radius != radius || h.counts.is_some() != graded
            || (h.observations == u32::MAX && h.record != Some(frame.waveform_record()))
            || h.record.is_some_and(|id| frame.waveform_record() < id));
        if reset { self.phosphor[i] = Some(PhosphorHistory::new(cx, calibration, frame.received_at, self.appearance.phosphor_epoch, source, graded, radius)); }
        let history = self.phosphor[i].as_mut().unwrap();
        let browsing = self.history_record.is_some();
        let stopped = !frame.running || browsing;
        let now = history.clock.advance(if browsing { frame.received_at } else { Instant::now() }, stopped);
        history.deposit(cx, plot, frame);
        let last_only = minimum || stopped && !self.appearance.hold_history;
        if last_only && !sampled {
            return FrontStroke::Live;
        }
        let now = now.max(history.latest_stamp);
        let (half_life, cutoff) = if minimum { crate::persistence::Persistence::Infinite.decay() } else { mode.decay() };
        let decay = vec2f(half_life, if cutoff.is_finite() { cutoff } else { 0.0 });
        let hold_front = stopped || !cutoff.is_finite();
        let rows = if last_only { history.latest_rows.clone() } else { history.visible_rows(now, stopped, cutoff) };
        if rows.is_empty() { return FrontStroke::Hidden; }

        self.draw_rect.end_many_instances(cx);
        let last_pass_time = cx.passes[cx.current_pass_id()].pass_uniforms.time;
        let draw = &mut self.draw_phosphor;
        draw.ink = ink;
        draw.tail_ink = tail;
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
        draw.draw_vars.set_texture(1, history.counts.as_ref().unwrap_or(&history.texture));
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
        let text = if self.appearance.color_grade {
            format!("CH{}  {} {} captures   Hit rate 0–100%", channel + 1, history.observations, source)
        } else { format!("CH{}  {} sample dots", channel + 1, source) };
        let text = if Self::text_width(&self.draw_text, cx, &text) + 12.0 > plot.size.x && self.appearance.color_grade {
            format!("{} captures   0–100%", history.observations)
        } else { text };
        let width = Self::text_width(&self.draw_text, cx, &text);
        if width + 12.0 > plot.size.x { return; }
        let x = plot.pos.x + plot.size.x - width - 10.0;
        let y = plot.pos.y + plot.size.y - 44.0;
        self.annotation(cx, dvec2(x, y), &text, width, false);
        if !self.appearance.color_grade { return; }
        self.draw_phosphor.grade.w = 1.0;
        self.draw_phosphor.draw_abs(cx, rectangle(x, y + 15.0, width, 3.0));
        self.draw_phosphor.grade.w = 0.0;
    }
}
