//! `A op B(t - delay)` in the place of the X–Y picture. X is A and Y is B.
use super::*;
use crate::{math_channel::{MathConfig, MathOp, MathUnit, MathScratch, MathSource, MathTrace}, record_history::Frames, step_125};

/// The operators that have a key.
pub(crate) const MATH_OPS: [MathOp; 7] = [MathOp::Sub, MathOp::Add, MathOp::Mul, MathOp::Div, MathOp::AbsDiff,
    MathOp::Derivative, MathOp::Integral];
/// What a step of the delay moves B, in samples of A.
const DELAY_STEPS: [f64; 4] = [0.1, 1., 10., 100.];

/// The math of the four X–Y panes.
#[derive(Clone, Copy, Default)]
pub(crate) struct MathViews { views: [MathConfig; 4], steps: [usize; 4] }

impl Instrument {
    /// The math of the pane of `view`, on or off. Its inputs are those of the X–Y picture.
    pub(crate) fn math(&self, view: Channel) -> MathConfig {
        let [a, b] = self.phase_inputs[view.index()].map(|ch| ch.index() as u8);
        MathConfig { source_a: a, source_b: b, ..self.math.views[view.index()] }
    }

    pub(crate) fn set_math(&mut self, view: Channel, change: impl FnOnce(&mut MathConfig)) {
        change(&mut self.math.views[view.index()]);
        self.dirty = true;
    }

    /// Seconds that a tap of the delay keys moves B.
    pub(crate) fn math_delay_step(&self, view: Channel) -> Option<f64> {
        let a = self.phase_inputs[view.index()][0];
        let dt = self.channel_frames()[a.index()].as_ref()?.timed_record()?.1;
        Some(dt * DELAY_STEPS[self.math.steps[view.index()]])
    }

    pub(crate) fn next_math_delay_step(&mut self, view: Channel) {
        let step = &mut self.math.steps[view.index()];
        *step = (*step + 1) % DELAY_STEPS.len();
        self.dirty = true;
    }

    pub(crate) fn step_math_delay(&mut self, view: Channel, direction: f64) -> Result<(), String> {
        let step = self.math_delay_step(view).ok_or("Waiting for timed samples of A")?;
        self.set_math(view, |math| {
            math.delay_b_s += direction * step;
            if math.delay_b_s.abs() < 1e-3 * step { math.delay_b_s = 0.; }
        });
        Ok(())
    }
}

/// The operation with its channels' names, as in `CH1 − CH2`.
pub(crate) fn math_text(config: &MathConfig) -> impl Display + 'static {
    let (label, a, b) = (config.op.label(), config.source_a + 1, config.source_b + 1);
    fmt::from_fn(move |f| label.chars().try_for_each(|c| match c {
        'A' => write!(f, "CH{a}"),
        'B' => write!(f, "CH{b}"),
        c => write!(f, "{c}"),
    }))
}

/// The scale per division for a trace of this height. It stays while the trace fills a part of the
/// screen, so a changing signal does not make it jump back and forth.
fn math_scale(peak: f64, now: f64) -> f64 {
    if !peak.is_finite() || peak <= 0. { return if now > 0. { now } else { 1. }; }
    if peak <= 4. * now && peak >= 0.8 * now { now } else { step_125(peak / 3.2, true) }
}

#[derive(Default)]
pub(super) struct MathRecord {
    config: MathConfig,
    sources: [std::sync::Weak<Frame>; 2],
    trace: MathTrace,
    scratch: MathScratch,
    problem: Option<String>,
    scale: f64,
}

impl MathRecord {
    /// Computes the trace once for each acquisition and setting.
    fn refresh(&mut self, config: MathConfig, frames: &Frames) {
        let inputs = [config.source_a, config.source_b].map(|i| frames[usize::from(i)].as_ref());
        let sources = inputs.map(|f| f.map_or_else(Default::default, Arc::downgrade));
        if self.config == config && self.scale > 0. && sources.iter().zip(&self.sources).all(|(new, old)| new.ptr_eq(old)) { return; }
        let previous = self.trace.unit;
        if self.config.op != config.op { self.scale = 0.; }
        (self.config, self.sources) = (config, sources);
        self.problem = self.compute(inputs).err();
        if self.trace.unit != previous { self.scale = 0.; }
        self.scale = math_scale(f64::from(self.trace.max.abs().max(self.trace.min.abs())), self.scale);
    }

    fn compute(&mut self, inputs: [Option<&Arc<Frame>>; 2]) -> Result<(), String> {
        let used = if self.config.op.uses_b() { 2 } else { 1 };
        let mut sources = [None; 4];
        for (f, index) in inputs.into_iter().zip([self.config.source_a, self.config.source_b]).take(used) {
            let f = f.ok_or_else(|| format!("Waiting for CH{}", index + 1))?;
            let (samples, dt, t0) = f.timed_record().ok_or("Time-aligned samples unavailable")?;
            sources[usize::from(index)] = Some(MathSource { samples, t0, dt, unit: f.unit });
        }
        if let ([Some(a), Some(b)], 2) = (inputs, used) {
            if (a.hardware_frames, a.sequence) != (b.hardware_frames, b.sequence) { return Err("Waiting for a shared acquisition".into()); }
        }
        self.config.compute(&sources, &mut self.trace, &mut self.scratch).map_err(|e| e.to_string())
    }
}

impl DsoPlot {
    /// The math trace of a view peak to peak, once it was drawn.
    pub(crate) fn math_span(&self, view: Channel) -> Option<(f64, MathUnit)> {
        let record = self.math_records[view.index()].as_ref().filter(|r| r.problem.is_none())?;
        Some((f64::from(record.trace.max) - f64::from(record.trace.min), record.trace.unit))
    }

    pub(super) fn math_plot(&mut self, cx: &mut Cx2d, plot: Rect, pixel: f64, pane: usize, config: MathConfig, frames: &Frames,
        overlays: bool, preview: bool, at_origin: bool) {
        self.grid(cx, plot, pixel);
        self.draw_rect.end_many_instances(cx);
        let mut record = self.math_records[pane].take().unwrap_or_default();
        record.refresh(config, frames);
        let start = plot.pos + dvec2(if preview { 3. } else if at_origin && cfg!(target_os = "macos") { 90. } else { 10. }, if preview { 6. } else { 9. });
        let name = math_text(&config);
        let a = frames[usize::from(config.source_a)].as_deref();
        if let (Some(a), None) = (a, &record.problem) {
            let time_div = displayed_time_div(a, self.wave_zoom);
            // The bench's math trace has the colour of its row and keys.
            let ink = match self.applied_theme.filter(|_| self.bench.is_some()) {
                Some(theme) => crate::desktop_theme::Ink::Lead(crate::desktop_theme::MATH).color(theme),
                None => self.waveform_colors(CHANNELS[pane]).0,
            };
            self.math_stroke(cx, plot, pixel, a, &record, ink);
            if overlays && !preview { self.math_labels(cx, plot, start, &name, a, time_div, &record, ink); }
        } else {
            self.draw_text.draw_abs(cx, start, rewrite(&mut self.line_text, name));
            if !preview { self.draw_text.draw_abs(cx, start + dvec2(0., 18.), record.problem.as_deref().unwrap_or("Waiting for A")); }
        }
        self.math_records[pane] = Some(record);
    }

    /// The trace of `view`'s math on the time axis of a pane. Adds its name to `names`.
    pub(super) fn math_overlay(&mut self, cx: &mut Cx2d, plot: Rect, pixel: f64, view: usize, config: MathConfig, frames: &Frames, ink: Vec4f, names: &mut Legend) {
        // The phase view switches its own math trace on and off. Here the overlay's key does.
        let config = MathConfig { enabled: true, ..config };
        let mut record = self.math_records[view].take().unwrap_or_default();
        record.refresh(config, frames);
        let name = math_text(&config);
        match (frames[usize::from(config.source_a)].as_deref(), &record.problem) {
            (Some(a), None) => {
                self.math_stroke(cx, plot, pixel, a, &record, ink);
                names.push(format_args!("{name}  {}/div", Quantity::amount(record.scale, 2, record.trace.unit)), ink, None);
            }
            (_, problem) => names.push(format_args!("{name}  {}", problem.as_deref().unwrap_or("waiting")), ink, None),
        }
        self.math_records[view] = Some(record);
    }

    fn math_stroke(&mut self, cx: &mut Cx2d, plot: Rect, pixel: f64, a: &Frame, record: &MathRecord, ink: Vec4f) {
        let trace = &record.trace;
        let span = 10. * displayed_time_div(a, self.wave_zoom);
        let weight = self.line_weight();
        self.raw_stroke(cx, plot, &trace.samples, (a.delay_seconds - 0.5 * span - trace.t0) / trace.dt, span / trace.dt,
            record.scale, 0., weight, ink, pixel, &[], false);
    }

    fn math_labels(&mut self, cx: &mut Cx2d, plot: Rect, start: Vec2d, name: &impl Display, a: &Frame, time_div: f64, record: &MathRecord, ink: Vec4f) {
        let trace = &record.trace;
        let show = |v: f64, digits| Quantity::amount(v, digits, trace.unit);
        let normal = self.draw_readout.color;
        let mut line = std::mem::take(&mut self.line_text);
        let mut x = start.x;
        for i in 0..7 {
            match i {
                0 => rewrite(&mut line, name),
                1 => rewrite(&mut line, format_args!("{}/div", show(record.scale, 2))),
                2 => rewrite(&mut line, format_args!("{}/div", Quantity::seconds(time_div, 2))),
                3 if !record.config.op.uses_b() || record.config.delay_b_s == 0. => continue,
                3 => rewrite(&mut line, format_args!("B delay {}", Quantity::seconds(record.config.delay_b_s, 4))),
                4 => rewrite(&mut line, format_args!("pp {}", show(f64::from(trace.max) - f64::from(trace.min), 4))),
                5 => rewrite(&mut line, format_args!("mean {}", show(trace.mean.into(), 4))),
                _ => rewrite(&mut line, format_args!("rms {}", show(trace.rms.into(), 4))),
            };
            let width = Self::text_width(&self.draw_readout, cx, &line);
            if x + width > plot.pos.x + plot.size.x - 80. { break; }
            self.draw_readout.color = if i == 0 { ink } else { normal };
            self.annotation(cx, dvec2(x, start.y), &line, width, true);
            x += width + 15.;
        }
        self.draw_readout.color = normal;
        if !self.appearance.show_scale || plot.size.y < 125. || plot.size.x < 205. {
            self.line_text = line;
            return;
        }
        for div in [-2, 0, 2] {
            rewrite(&mut line, show(f64::from(-div) * record.scale, 3));
            let width = Self::text_width(&self.draw_text, cx, &line);
            let y = plot.pos.y + plot.size.y * (0.5 + f64::from(div) / 8.) - 15.;
            self.annotation(cx, dvec2(plot.pos.x + 7., y), &line, width, false);
        }
        for div in [-5, 0, 5] {
            rewrite(&mut line, Quantity::seconds(a.delay_seconds + f64::from(div) * time_div, 3));
            let width = Self::text_width(&self.draw_text, cx, &line);
            let x = (plot.size.x * (0.5 + f64::from(div) / 10.) - width * 0.5).clamp(7., (plot.size.x - width - 7.).max(7.));
            self.annotation(cx, dvec2(plot.pos.x + x, plot.pos.y + plot.size.y - 18.), &line, width, false);
        }
        self.line_text = line;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math_channel::MathUnit;

    fn frames(units: [MathUnit; 2]) -> Frames {
        std::array::from_fn(|i| (i < 2).then(|| {
            let mut f = test_waveform(7);
            (f.channel, f.timed_samples, f.unit) = (CHANNELS[i], Some(true), units[i]);
            // B is A, 2.5 samples early.
            f.samples = (0..401).map(|n| (0.1 * (n as f32 + 2.5 * i as f32)).sin()).collect();
            Arc::new(f)
        }))
    }

    #[test]
    fn a_minus_delayed_b_cancels_and_every_operator_carries_its_unit() {
        let mut record = MathRecord::default();
        let volts = frames([MathUnit::Volts; 2]);
        let config = MathConfig { enabled: true, ..Default::default() };
        record.refresh(config, &volts);
        assert!(record.problem.is_none() && record.trace.max > 0.2, "{:?} {}", record.problem, record.trace.max);
        assert_eq!(record.scale, 0.1);
        record.refresh(MathConfig { delay_b_s: 2.5e-4, ..config }, &volts);
        assert!(record.trace.max < 0.002, "{}", record.trace.max);
        let units = MATH_OPS.map(|op| { record.refresh(MathConfig { op, ..config }, &volts); record.trace.unit.symbol() });
        assert_eq!(units, ["V", "V", "V²", "", "V", "V/s", "V·s"]);
        record.refresh(MathConfig { op: MathOp::Mul, ..config }, &frames([MathUnit::Volts, MathUnit::Amps]));
        assert_eq!(record.trace.unit.symbol(), "W");
        assert_eq!(math_text(&MathConfig { source_a: 2, source_b: 0, op: MathOp::AbsDiff, ..config }).to_string(), "|CH3 − CH1|");
    }

    #[test]
    fn a_math_trace_waits_for_its_inputs_and_is_computed_once_per_record() {
        let mut record = MathRecord::default();
        let mut pair = frames([MathUnit::Volts; 2]);
        let config = MathConfig { enabled: true, ..Default::default() };
        record.refresh(config, &pair);
        record.trace.samples[0] = 99.;
        record.refresh(config, &pair);
        assert_eq!(record.trace.samples[0], 99.);
        let b = pair[1].take();
        record.refresh(config, &pair);
        assert_eq!(record.problem.as_deref(), Some("Waiting for CH2"));
        record.refresh(MathConfig { op: MathOp::Derivative, ..config }, &pair);
        assert!(record.problem.is_none(), "one input is enough");
        let mut later = Arc::try_unwrap(b.unwrap()).unwrap();
        later.sequence += 1;
        pair[1] = Some(Arc::new(later));
        record.refresh(config, &pair);
        assert_eq!(record.problem.as_deref(), Some("Waiting for a shared acquisition"));
        // The scale holds while the trace fits it.
        assert_eq!([math_scale(3., 1.), math_scale(0.9, 1.), math_scale(5., 1.), math_scale(0., 2.)], [1., 1., 2., 2.]);
    }
}
