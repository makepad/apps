use super::*;
use crate::math_channel::MathUnit;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Axis { Time, Voltage }

#[derive(Clone, Copy, PartialEq)]
struct Scale { axis: Axis, center: f64, span: f64, unit: MathUnit }

impl Scale {
    fn for_frame(axis: Axis, f: &Frame, zoom: bool) -> Option<Self> {
        let (center, span) = match axis {
            Axis::Time => (f.delay_seconds, 10.0 * displayed_time_div(f, zoom)),
            Axis::Voltage => (-f.offset_volts, -8.0 * f.volts_per_div),
        };
        (center.is_finite() && span.is_finite() && span != 0.0 && !f.samples.is_empty()).then_some(Self { axis, center, span, unit: f.unit })
    }

    fn value(self, fraction: f64) -> f64 { self.center + (fraction - 0.5) * self.span }
    fn fraction(self, value: f64) -> f64 { 0.5 + (value - self.center) / self.span }
    fn at(self, pane: Rect, pos: Vec2d) -> f64 {
        match self.axis {
            Axis::Time => (pos.x - pane.pos.x) / pane.size.x,
            Axis::Voltage => (pos.y - pane.pos.y) / pane.size.y,
        }
    }
    fn label(self, value: f64) -> String {
        match self.axis { Axis::Time => seconds(value, 4), Axis::Voltage => amount(value, 4, self.unit) }
    }
}

#[derive(Default)]
pub(crate) struct Cursors {
    axis: Option<Axis>,
    times: [Option<[f64; 2]>; 4],
    voltages: [Option<[f64; 2]>; 4],
}

impl Cursors {
    pub(crate) fn screen_positions(&self) -> crate::screen_sync::CursorPositions {
        crate::screen_sync::CursorPositions { axis: match self.axis { None => 0, Some(Axis::Time) => 1, Some(Axis::Voltage) => 2 },
            times: self.times, voltages: self.voltages }
    }
    pub(crate) fn apply_screen_positions(&mut self, p: crate::screen_sync::CursorPositions) {
        self.axis = match p.axis { 1 => Some(Axis::Time), 2 => Some(Axis::Voltage), _ => None };
        self.times = p.times;
        self.voltages = p.voltages;
    }

    pub(crate) fn mode_name(&self) -> &'static str {
        match self.axis { None => "off", Some(Axis::Time) => "time", Some(Axis::Voltage) => "voltage" }
    }
    fn read(&self, frame: &Frame, zoom: bool) -> Option<CursorOverlay> {
        let axis = self.axis?;
        let scale = Scale::for_frame(axis, frame, zoom)?;
        let saved = match axis { Axis::Time => self.times, Axis::Voltage => self.voltages };
        let values = saved[frame.channel.index()].unwrap_or([
            scale.center - scale.span.abs() * 0.2, scale.center + scale.span.abs() * 0.2,
        ]);
        Some(CursorOverlay { channel: frame.channel, scale, values })
    }
    fn store(&mut self, overlay: CursorOverlay) {
        let slots = match overlay.scale.axis { Axis::Time => &mut self.times, Axis::Voltage => &mut self.voltages };
        slots[overlay.channel.index()] = Some(overlay.values);
    }
}

#[derive(Clone, Copy)]
pub(super) struct CursorOverlay {
    pub(super) channel: Channel,
    scale: Scale,
    values: [f64; 2],
}

impl CursorOverlay {
    fn hit(self, pane: Rect, pos: Vec2d) -> Option<usize> {
        let position = self.scale.at(pane, pos);
        let extent = if self.scale.axis == Axis::Time { pane.size.x } else { pane.size.y };
        let distances = self.values.map(|v| (self.scale.fraction(v).clamp(0.0, 1.0) - position).abs() * extent);
        let nearest = usize::from(distances[1] < distances[0]);
        (distances[nearest] <= 13.0).then_some(nearest)
    }
    fn moved(mut self, index: usize, position: f64) -> Self {
        self.values[index] = self.scale.value(position.clamp(0.0, 1.0));
        self
    }
    fn nudged(self, index: usize, delta: i32) -> Self {
        let position = self.scale.fraction(self.values[index]).clamp(0.0, 1.0);
        // Clockwise increases time/voltage. The voltage axis runs upwards.
        self.moved(index, position + self.scale.span.signum() * f64::from(delta) / 200.0)
    }
}

impl Instrument {
    pub(crate) fn cycle_cursors(&mut self) -> bool {
        let ch = self.selected_channel();
        if !self.preset(ch).is_wave() { return false; }
        self.cursors.axis = match self.cursors.axis { None => Some(Axis::Time), Some(Axis::Time) => Some(Axis::Voltage), Some(Axis::Voltage) => None };
        if self.cursors.axis.is_some() {
            if let Some(overlay) = self.active_cursor() { self.cursors.store(overlay); }
        }
        self.dirty = true;
        true
    }

    pub(crate) fn adjust_cursor(&mut self, index: usize, detents: i32) -> bool {
        if index >= 2 || detents == 0 { return false; }
        let Some(overlay) = self.active_cursor() else { return false; };
        self.cursors.store(overlay.nudged(index, detents));
        self.dirty = true;
        true
    }

    /// The two cursors and what lies between them.
    pub(crate) fn cursor_text(&self) -> Option<([String; 2], String)> {
        let o = self.active_cursor()?;
        let delta = o.values[1] - o.values[0];
        let between = match o.scale.axis {
            Axis::Voltage => format!("ΔV {}", o.scale.label(delta)),
            Axis::Time if delta == 0. => "Δt 0 s".into(),
            Axis::Time => format!("Δt {}   1/Δt {}", o.scale.label(delta), crate::conditioning::hertz(1. / delta.abs())),
        };
        Some((o.values.map(|v| o.scale.label(v)), between))
    }

    pub(super) fn active_cursor(&self) -> Option<CursorOverlay> {
        let ch = self.selected_channel();
        if !self.overlays_visible || !self.preset(ch).is_wave() || self.cursors.axis.is_none() { return None; }
        self.display_frames()[ch.index()].as_ref().and_then(|f| self.cursors.read(f, self.wave_zoom))
    }
}

#[derive(Clone, Copy)]
pub(super) struct CursorDrag {
    channel: Channel,
    scale: Scale,
    index: usize,
    pub(super) digit: DigitId,
    pane: Rect,
    viewport: Rect,
    context: SwipeContext,
    // A press within the finger target must not move the line on contact.
    offset: f64,
}

impl DsoPlot {
    pub(super) fn start_cursor_drag(&mut self, state: &Instrument, pane: Rect, viewport: Rect, pos: Vec2d, digit: DigitId) -> bool {
        if !state.focus || state.appearance.cursor_brightness == 0 { return false; }
        let Some(overlay) = state.active_cursor() else { return false; };
        let Some(index) = overlay.hit(pane, pos) else { return false; };
        self.cursor_drag = Some(CursorDrag { channel: overlay.channel, scale: overlay.scale, index, digit, pane, viewport,
            context: SwipeContext::new(state), offset: overlay.scale.fraction(overlay.values[index]).clamp(0.0, 1.0) - overlay.scale.at(pane, pos) });
        true
    }

    pub(super) fn move_cursor_drag(&mut self, cx: &mut Cx, pos: Vec2d, digit: Option<DigitId>) -> bool {
        let Some(drag) = self.cursor_drag else { return false; };
        if digit != Some(drag.digit) { return true; }
        let viewport = self.area.rect(cx);
        let state = cx.get_global::<Instrument>();
        if let Some(overlay) = state.active_cursor().filter(|o| state.focus && state.appearance.cursor_brightness > 0 && o.channel == drag.channel && o.scale == drag.scale &&
            viewport == drag.viewport && SwipeContext::new(state) == drag.context) {
            let position = overlay.scale.at(drag.pane, pos) + drag.offset;
            state.cursors.store(overlay.moved(drag.index, position));
            self.area.redraw(cx);
        }
        true
    }

    pub(super) fn end_cursor_drag(&mut self, digit: Option<DigitId>) -> bool {
        let Some(drag) = self.cursor_drag else { return false; };
        if digit == Some(drag.digit) { self.cursor_drag = None; }
        true
    }

    pub(super) fn draw_cursors(&mut self, cx: &mut Cx2d, plot: Rect, pixel: f64, overlay: CursorOverlay, at_origin: bool) {
        if plot.size.x < 20.0 || plot.size.y < 18.0 { return; }
        let a = vec4f(0.68, 0.86, 0.92, 1.0);
        let b = vec4f(0.98, 0.74, 0.63, 1.0);
        let horizontal = overlay.scale.axis == Axis::Voltage;
        let old = self.draw_text.color;
        let brightness = f32::from(self.appearance.cursor_brightness) / 100.0;
        if brightness > 0.0 {
            let mut colors = [a, b];
            for ink in &mut colors { ink.w = brightness; }
            self.draw_rect.begin_many_instances(cx);
            for (i, value) in overlay.values.into_iter().enumerate() {
                let t = overlay.scale.fraction(value);
                if !(0.0..=1.0).contains(&t) { continue; }
                self.draw_rect.color = colors[i];
                let length = if horizontal { plot.size.x } else { plot.size.y };
                let across = if horizontal { plot.size.y } else { plot.size.x };
                let offset = (t * (across - pixel) / pixel).round() * pixel;
                for n in 0..(length / 10.0).ceil() as usize {
                    let start = n as f64 * 10.0;
                    let run = (length - start).min(5.0);
                    self.draw_rect.draw_abs(cx, if horizontal { rectangle(plot.pos.x + start, plot.pos.y + offset, run, pixel) }
                        else { rectangle(plot.pos.x + offset, plot.pos.y + start, pixel, run) });
                }
            }
            self.draw_rect.end_many_instances(cx);
            for (i, value) in overlay.values.into_iter().enumerate() {
                let t = overlay.scale.fraction(value);
                if !(0.0..=1.0).contains(&t) { continue; }
                let pos = if horizontal { dvec2(plot.size.x - 17., (plot.size.y * t - 13.).clamp(2., plot.size.y - 15.)) }
                    else { dvec2((plot.size.x * t + 3.).min(plot.size.x - 12.), (plot.size.y - 58.).max(2.)) };
                self.draw_text.color = colors[i];
                self.annotation(cx, plot.pos + pos, if i == 0 { "A" } else { "B" }, 8., false);
            }
        }
        // The bench has a strip of its own for the numbers.
        if self.bench.is_some() { self.draw_text.color = old; return; }
        let delta = overlay.values[1] - overlay.values[0];
        let mut labels = Vec::with_capacity(4);
        for (i, value) in overlay.values.into_iter().enumerate() {
            let off = if (0.0..=1.0).contains(&overlay.scale.fraction(value)) { "" } else { " (off)" };
            labels.push(format!("{} {}{off}", if i == 0 { "A" } else { "B" }, overlay.scale.label(value)));
        }
        labels.push(format!("{} {}", if horizontal { "ΔV" } else { "Δt" }, overlay.scale.label(delta)));
        if !horizontal && delta != 0.0 {
            let frequency = crate::quantity(1.0 / delta.abs(), 4, "Hz", &[(1e9, "G"), (1e6, "M"), (1e3, "k"), (1., "")]);
            labels.push(format!("1/|Δt| {frequency}"));
        }
        let mut pos = plot.pos + dvec2(8.0, if plot.size.x < 390.0 || at_origin && cfg!(target_os = "macos") { 68.0 } else { 32.0 });
        for (i, label) in labels.iter().enumerate() {
            let w = Self::text_width(&self.draw_text, cx, label);
            if pos.x > plot.pos.x + 8.0 && pos.x + w > plot.pos.x + plot.size.x - 3.0 {
                pos.x = plot.pos.x + 8.0;
                pos.y += 17.0;
            }
            self.draw_text.color = if i == 0 { a } else if i == 1 { b } else { old };
            self.annotation(cx, pos, label, w, false);
            pos.x += w + 12.0;
        }
        self.draw_text.color = old;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
use crate::math_channel::MathUnit;

    #[test]
    fn manual_cursors_use_calibrated_screen_axes_and_let_a_and_b_cross() {
        let t = Scale { axis: Axis::Time, center: -0.003, span: 0.010, unit: MathUnit::Volts };
        let mut overlay = CursorOverlay { channel: Channel::Ch2, scale: t, values: [0.0; 2] };
        overlay = overlay.moved(0, 0.70).moved(1, 0.30);
        assert!((overlay.values[0] + 0.001).abs() < 1e-15 && (overlay.values[1] + 0.005).abs() < 1e-15);
        assert!((1.0 / (overlay.values[1] - overlay.values[0]).abs() - 250.0).abs() < 1e-9);
        let v = Scale { axis: Axis::Voltage, center: -0.75, span: -4.0, unit: MathUnit::Volts };
        overlay.scale = v;
        overlay = overlay.moved(0, 0.75).moved(1, 0.25);
        assert_eq!(overlay.values, [-1.75, 0.25]);
        assert!((overlay.nudged(1, 5).values[1] - 0.35).abs() < 1e-15);
        assert_eq!(overlay.nudged(1, 500).values[1], 1.25);
        assert_eq!(overlay.nudged(0, -500).values[0], -2.75);
    }

    #[test]
    fn grabbing_a_cursor_uses_its_own_pane_and_scalar_units_survive_zoom() {
        let r = rectangle(307.0, 201.0, 400.0, 200.0);
        let mut overlay = CursorOverlay { channel: Channel::Ch3, scale: Scale { axis: Axis::Voltage, center: -0.75, span: -4.0, unit: MathUnit::Volts },
            values: [-1.75, 0.25] };
        assert_eq!(overlay.hit(r, r.pos + dvec2(180.0, 50.0)), Some(1));
        assert_eq!(overlay.hit(r, r.pos + dvec2(180.0, 150.0)), Some(0));
        assert_eq!(overlay.hit(r, r.pos + dvec2(180.0, 100.0)), None);
        overlay.scale.span = -1.0;
        assert_eq!(overlay.values, [-1.75, 0.25]);
        assert_eq!(overlay.hit(r, r.pos + dvec2(180.0, 0.0)), Some(1));
        assert!((overlay.nudged(1, -1).values[1] + 0.255).abs() < 1e-15);
    }

    #[test]
    fn fourfold_zoom_maps_real_samples_histories_and_cursors_to_the_same_delayed_window() {
        let f = test_waveform(24);
        let r = rectangle(40., 30., 100., 100.);
        for (zoom, expected_x) in [(false, 57.5), (true, 80.)] {
            let cal = PlotCalibration::new(r, 1., &f, zoom);
            let time = Scale::for_frame(Axis::Time, &f, zoom).unwrap();
            assert!((time.fraction(0.006) * r.size.x - expected_x).abs() < 1e-8);
            assert_eq!(time.value(0.5), f.delay_seconds);
            let mut high = Vec::new();
            let mut negative_spike = false;
            trace_columns(r, &f, &cal, |col, a, b| {
                if a < 24.0 { high.push(col as f64); }
                negative_spike |= b > 70.0;
            });
            assert!(high.iter().any(|x| (x - expected_x).abs() < 2.0));
            assert_eq!(negative_spike, !zoom);
            let mut row = [0_f32; 64 * 4];
            reduce_history(&f, cal.seconds_per_div, &mut row);
            assert!(row.chunks_exact(2).any(|p| (f64::from(p[0]) * 100.0 - expected_x).abs() < 1e-5 && p[1] < 0.23));
            assert_eq!(row.chunks_exact(2).any(|p| p[1] > 0.7), !zoom);
            assert_eq!(f.seconds_per_div, 0.004);
        }
    }

    #[test]
    fn cursor_steps_in_settings_follow_the_calibration_of_the_browsed_record() {
        let mut instrument = Instrument::default();
        let mask = [false, true, false, false];
        for (id, tdiv) in [(24, 0.004), (25, 0.040)] {
            let mut f = test_waveform(id);
            f.seconds_per_div = tdiv;
            f.channel_enabled = mask;
            let f = Arc::new(f);
            instrument.accept_snapshot(Arc::new(crate::capture::Snapshot {
                status: "OK".into(), setup: Default::default(), ethernet_ip: None,
                trigger: None, active_channel: Some(Channel::Ch2), channel_enabled: Some(mask),
                frames: [None, Some(f.clone()), None, None], frame: Some(f),
            }));
        }
        assert!(instrument.step_record_history(-1));
        assert_eq!(instrument.history_record(), Some(24));
        instrument.set_focus(false);
        assert!(instrument.cycle_cursors());
        let initial = instrument.active_cursor().unwrap();
        assert_eq!(initial.channel, Channel::Ch2);
        assert_eq!(initial.scale.span, 0.040);
        assert!(instrument.adjust_cursor(0, 10));
        let adjusted = instrument.active_cursor().unwrap();
        assert!((adjusted.values[0] - initial.values[0] - 0.002).abs() < 1e-14);
        assert_eq!(adjusted.values[1], initial.values[1]);
        assert!(instrument.toggle_record_history());
        assert_eq!(instrument.active_cursor().unwrap().scale.span, 0.40);
    }

    #[test]
    fn advancing_to_off_is_a_successful_cursor_key_action() {
        let mut instrument = Instrument::default();
        for mode in ["time", "voltage", "off"] {
            assert!(instrument.cycle_cursors());
            assert_eq!(instrument.cursors.mode_name(), mode);
        }
        assert!(!instrument.adjust_cursor(0, 1));
    }
}
