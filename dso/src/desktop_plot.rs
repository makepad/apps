//! The live plot in the desktop bench: the panes for the math trace and the spectrum below the
//! signals, other views in panes of their own, stored references, and a mouse that drags the
//! picture and the flags at its sides.
use super::{surface_plot::SpectrumView, *};
use crate::{capture::Control, desktop_actions::MATH_VIEW, desktop_mode::{Flag, Grip, Show, Space}, math_channel::MathConfig, reference::COLORS};
use std::time::Duration;

/// How often a drag sends its setting on. The release sends the last one at once.
const SEND_PERIOD: Duration = Duration::from_millis(60);
/// How long the setting a drag left is shown without a readback of it.
const READBACK: Duration = Duration::from_millis(700);
/// The mouse moves this far before a press becomes a drag.
const SLOP: f64 = 4.;
/// A flag at the left or right side of a pane, and the marker at its top.
const FLAG: Vec2d = Vec2d { x: 24., y: 17. };
const MARKER: Vec2d = Vec2d { x: 15., y: 11. };
/// The part of the spectrum view above its own history, which has a pane of its own here.
const SPECTRUM_PART: f64 = 0.63;
/// The same for the spectra in perspective.
const SPATIAL_PART: f64 = 0.73;

/// What of the plot is the bench's own.
#[derive(Clone, Copy)]
pub(super) struct BenchView {
    pub math: Option<MathConfig>,
    pub spectrum: bool,
    trigger: Option<crate::TriggerSettings>,
    /// The shares of the height above the math trace and above the spectrum.
    cuts: [f64; 2],
    /// The sides of the picture hold flags.
    flags: bool,
    /// What a pane of its own shows, whatever view its channel has.
    view: Option<Preset>,
}

impl BenchView {
    pub(super) fn read(state: &Instrument) -> Option<Self> {
        if !state.desk.on { return None; }
        let mode = state.preset(state.selected_channel());
        let math = state.math(MATH_VIEW);
        Some(Self {
            math: (math.enabled && state.desk.space != Space::Quad && mode.is_wave()).then_some(math),
            spectrum: state.desk.split() && mode.is_wave(),
            trigger: state.trigger(),
            cuts: state.desk.scene_cuts(),
            flags: true,
            view: None,
        })
    }

    /// The room for the signals, and for the math trace and the spectrum below them.
    pub(super) fn split(self, rect: Rect, pixel: f64) -> (Rect, [Option<Rect>; 2]) {
        let below = |top: &mut Rect, cut: f64| {
            let height = (top.size.y * cut / pixel).round() * pixel;
            let pane = rectangle(top.pos.x, top.pos.y + height, top.size.x, top.size.y - height);
            top.size.y = height;
            pane
        };
        let mut top = rect;
        let spectrum = self.spectrum.then(|| below(&mut top, self.cuts[1]));
        let math = self.math.map(|_| below(&mut top, self.cuts[0]));
        (top, [math, spectrum])
    }
}

/// A drag of the picture or of a flag.
#[derive(Clone, Copy)]
pub(super) struct BenchDrag {
    grip: Grip,
    digit: DigitId,
    pane: Rect,
    start: Vec2d,
    /// Seconds per division, delay, volts per division and offset at the press.
    base: [f64; 4],
    level: f64,
    wanted: Option<Control>,
    /// The last setting sent, and when.
    sent: Option<(Instant, Control)>,
}

impl BenchDrag {
    /// The setting that puts what was gripped under the mouse.
    fn control(&mut self, pos: Vec2d) -> Option<Control> {
        let [scale, delay, volts, offset] = self.base;
        let moved = pos - self.start;
        let up = -moved.y / self.pane.size.y * 8. * volts;
        let earlier = moved.x / self.pane.size.x * 10. * scale;
        Some(match &mut self.grip {
            Grip::Level { .. } => Control::TriggerLevel(self.level + up),
            Grip::Offset(ch) => Control::ChannelOffset(*ch, offset + up),
            Grip::Position => Control::DelaySeconds(delay - earlier),
            Grip::Picture { ch, across } => {
                if across.is_none() && moved.x.abs().max(moved.y.abs()) < SLOP { return None; }
                if *across.get_or_insert(moved.x.abs() >= moved.y.abs()) { Control::DelaySeconds(delay - earlier) } else { Control::ChannelOffset(*ch, offset + up) }
            }
        })
    }
}

/// Where a voltage lies in a pane, from its top.
fn height_of(volts: f64, volts_per_div: f64, offset: f64) -> f64 { 0.5 - (volts + offset) / (8. * volts_per_div) }

impl Instrument {
    /// The scope read this setting back, to a thousandth of a division.
    fn reads_back(&self, control: Control) -> bool {
        let near = |a: f64, b: f64, scale: f64| (a - b).abs() <= 1e-3 * scale;
        match control {
            Control::ChannelOffset(ch, to) => self.channel_setup(ch).is_some_and(|(volts, offset, _)| near(offset, to, volts)),
            Control::DelaySeconds(to) => self.snapshot.as_ref().and_then(|s| s.setup.horizontal).is_some_and(|(scale, delay)| near(delay, to, scale)),
            Control::TriggerLevel(to) => self.trigger().is_some_and(|t| match t.source {
                TriggerSource::Channel(ch) => self.channel_setup(ch).is_some_and(|(volts, ..)| near(t.level_volts, to, volts)),
                _ => t.level_volts == to,
            }),
            _ => true,
        }
    }
}

impl DsoPlot {
    /// The setting that the mouse has now, or that a drag left on its way to the scope.
    fn wanted(&self) -> Option<Control> {
        match self.bench_drag { Some(drag) => drag.wanted, None => self.bench_sent.map(|(_, control)| control) }
    }

    /// The records where a drag has them. Their samples stay the voltages and times they are.
    pub(super) fn dragged(&self, frames: &[Option<Arc<Frame>>; 4]) -> [Option<Arc<Frame>>; 4] {
        let mut frames = frames.clone();
        if self.history_record.is_some() { return frames; }
        match self.wanted() {
            Some(Control::ChannelOffset(ch, to)) => if let Some(f) = frames[ch.index()].as_mut().filter(|f| f.offset_volts != to) {
                *f = Arc::new(Frame { offset_volts: to, ..Frame::clone(f) });
            },
            Some(Control::DelaySeconds(to)) => for f in frames.iter_mut().flatten().filter(|f| f.delay_seconds != to) {
                *f = Arc::new(Frame { delay_seconds: to, ..Frame::clone(f) });
            },
            _ => {}
        }
        frames
    }

    /// The panes of the last drawing with a time axis, and the channels in them.
    pub(crate) fn wave_panes<'a>(&'a self, state: &'a Instrument) -> impl Iterator<Item = (Rect, u8, usize)> + 'a {
        self.panes.iter().flatten().copied().filter(move |(.., first)| self.shown_preset(state, *first).is_wave())
    }

    /// Those whose picture the mouse moves. It turns the histories in perspective instead.
    pub(crate) fn flat_panes<'a>(&'a self, state: &'a Instrument) -> impl Iterator<Item = (Rect, u8, usize)> + 'a {
        let presets = std::array::from_fn(|i| self.shown_preset(state, i));
        self.wave_panes(state).filter(move |(_, group, first)| !spatial_wave(*group, *first, presets[*first], &presets))
    }

    fn shown_preset(&self, state: &Instrument, i: usize) -> Preset { self.bench.and_then(|bench| bench.view).unwrap_or_else(|| state.preset(CHANNELS[i])) }

    /// The whole plot, and the panes for the math trace and the spectrum below the signals.
    pub(crate) fn lower_panes(&self, cx: &Cx, state: &Instrument) -> (Rect, [Option<Rect>; 2]) {
        let all = self.area.rect(cx);
        (all, BenchView::read(state).map_or([None; 2], |view| view.split(all, 1.).1))
    }

    /// The flags of a pane: each trace's zero at the left, the trigger's level at the right and
    /// its place in time at the top. One that is dragged is where the mouse has it.
    pub(crate) fn flags(&self, state: &Instrument) -> Vec<Flag> {
        let mut flags = Vec::new();
        let Some((middle, span)) = state.time_window().filter(|_| self.bench.is_some_and(|bench| bench.flags)) else { return flags };
        let trigger = state.trigger().filter(|t| t.sweep != TriggerSweep::FreeRun);
        let wanted = self.wanted();
        for (pane, group, first) in self.wave_panes(state) {
            // The histories in perspective have no straight line for a voltage.
            if !matches!(state.preset(CHANNELS[first]), Preset::Wave(RenderMode::Trace | RenderMode::Phosphor)) { continue; }
            let beside = |x: f64, share: f64| rectangle(x, (pane.pos.y + pane.size.y * share).clamp(pane.pos.y + FLAG.y * 0.5, pane.pos.y + pane.size.y - FLAG.y * 0.5) - FLAG.y * 0.5, FLAG.x, FLAG.y);
            let setup = |ch: Channel| state.channel_setup(ch).filter(|_| group & 1 << ch.index() != 0).map(|(volts, offset, _)| {
                (volts, match wanted { Some(Control::ChannelOffset(moved, to)) if moved == ch => to, _ => offset })
            });
            let first_flag = flags.len();
            for ch in CHANNELS {
                if let Some((volts, offset)) = setup(ch) {
                    let mut rect = beside(pane.pos.x, height_of(0., volts, offset));
                    // Flags at one height stand beside each other.
                    while flags[first_flag..].iter().any(|flag: &Flag| flag.rect.pos.x == rect.pos.x && (flag.rect.pos.y - rect.pos.y).abs() < FLAG.y) { rect.pos.x += FLAG.x; }
                    flags.push(Flag { grip: Grip::Offset(ch), rect, ink: self.channel_colors(ch).0 });
                }
            }
            let Some((trigger, source)) = trigger.and_then(|t| if let TriggerSource::Channel(source) = t.source { Some((t, source)) } else { None }) else { continue };
            let Some((volts, offset)) = setup(source) else { continue };
            let ink = self.channel_colors(source).0;
            let level = match wanted { Some(Control::TriggerLevel(level)) => level, _ => trigger.level_volts };
            flags.push(Flag { grip: Grip::Level { source }, rect: beside(pane.pos.x + pane.size.x - FLAG.x, height_of(level, volts, offset)), ink });
            let delay = match wanted { Some(Control::DelaySeconds(delay)) => delay, _ => middle };
            let x = (pane.size.x * (0.5 - delay / span)).clamp(MARKER.x * 0.5, pane.size.x - MARKER.x * 0.5);
            flags.push(Flag { grip: Grip::Position, rect: rectangle(pane.pos.x + x - MARKER.x * 0.5, pane.pos.y, MARKER.x, MARKER.y), ink });
        }
        flags
    }

    /// Takes hold of what lies under the mouse. Whether anything did.
    pub(crate) fn bench_press(&mut self, cx: &mut Cx, pos: Vec2d, digit: DigitId) -> bool {
        if self.bench_drag.is_some() { return false; }
        if self.press_gizmo(cx, pos, digit, true) { return true; }
        let state = cx.get_global::<Instrument>();
        let Some((pane, _, first)) = self.flat_panes(state).find(|(rect, ..)| rect.contains(pos)) else { return false; };
        let near = |r: Rect| Rect { pos: r.pos - dvec2(5., 4.), size: r.size + dvec2(10., 8.) }.contains(pos);
        // The trigger's flags lie over those of the traces.
        let grip = self.flags(state).into_iter().rev().find(|flag| near(flag.rect)).map_or(Grip::Picture { ch: CHANNELS[first], across: None }, |flag| flag.grip);
        if matches!(grip, Grip::Picture { .. }) && self.press_gizmo(cx, pos, digit, false) { return true; }
        self.grab_bench(cx.get_global::<Instrument>(), grip, CHANNELS[first], pane, digit, pos)
    }

    pub(super) fn grab_offset(&mut self, state: &Instrument, ch: Channel, pane: Rect, digit: DigitId, pos: Vec2d) -> bool {
        self.grab_bench(state, Grip::Offset(ch), ch, pane, digit, pos)
    }

    pub(super) fn offset_drag(&self, ch: Channel) -> Option<(f64, f64)> {
        let drag = self.bench_drag?;
        match drag.wanted? {
            Control::ChannelOffset(moved, offset) if moved == ch => Some((offset, offset - drag.base[3])),
            _ => None,
        }
    }

    fn grab_bench(&mut self, state: &Instrument, grip: Grip, first: Channel, pane: Rect, digit: DigitId, pos: Vec2d) -> bool {
        let ch = match grip { Grip::Level { source } => source, Grip::Offset(ch) => ch, _ => first };
        let (Some((delay, span)), Some((volts, offset, _))) = (state.time_window(), state.channel_setup(ch)) else { return false };
        self.bench_sent = None;
        self.bench_drag = Some(BenchDrag { grip, digit, pane, start: pos, base: [span * 0.1, delay, volts, offset],
            level: state.trigger().map_or(0., |t| t.level_volts), wanted: None, sent: None });
        true
    }

    pub(crate) fn bench_move(&mut self, cx: &mut Cx, pos: Vec2d, digit: DigitId) {
        if self.move_gizmo(cx, pos, digit) { return; }
        let Some(drag) = self.bench_drag.as_mut().filter(|d| d.digit == digit) else { return };
        if pos == drag.start && drag.wanted.is_none() { return; }
        let Some(control) = drag.control(pos) else { return };
        drag.wanted = Some(control);
        self.area.redraw(cx);
        self.flush_bench_drag(cx, false);
    }

    /// Lets go. A press that never moved selects the channel under it.
    pub(crate) fn bench_release(&mut self, cx: &mut Cx, pos: Vec2d, digit: DigitId, cancelled: bool) {
        if self.release_gizmo(cx, pos, digit, cancelled) { return; }
        if !cancelled { self.bench_move(cx, pos, digit); }
        if self.bench_drag.is_none_or(|d| d.digit != digit) { return; }
        self.flush_bench_drag(cx, true);
        let Some(drag) = self.bench_drag.take() else { return };
        self.bench_sent = drag.sent.map(|(_, control)| (Instant::now(), control));
        self.area.redraw(cx);
        if drag.wanted.is_some() || cancelled { return; }
        let state = cx.get_global::<Instrument>();
        let hit = (0..4).find(|&i| self.channel_targets[i].is_some_and(|t| t.hit(pos, state.overlays_visible)));
        match drag.grip {
            Grip::Picture { ch, .. } => _ = state.focus_pane_channel(hit.map_or(ch, |i| CHANNELS[i])),
            Grip::Offset(ch) => _ = state.focus_pane_channel(ch),
            Grip::Level { .. } | Grip::Position => {}
        }
    }

    /// Sends the wanted setting when it is due, and after a drag waits for its readback.
    pub(super) fn flush_bench_drag(&mut self, cx: &mut Cx, last: bool) {
        let Some(drag) = self.bench_drag.as_mut() else {
            if self.bench_sent.is_some_and(|(at, control)| at.elapsed() > READBACK || cx.get_global::<Instrument>().reads_back(control)) {
                self.bench_sent = None;
                self.area.redraw(cx);
            }
            return;
        };
        let Some(control) = drag.wanted else { return };
        let now = Instant::now();
        if drag.sent.is_some_and(|(at, sent)| sent == control || !last && now.duration_since(at) < SEND_PERIOD) { return; }
        drag.sent = Some((now, control));
        if cx.get_global::<Instrument>().set(control).is_err() { self.bench_drag = None; }
    }

    pub(crate) fn send_bench_drag(&mut self, cx: &mut Cx) { self.flush_bench_drag(cx, false); }

    /// The trigger level's line across the pane of its source while its flag is dragged.
    pub(super) fn draw_trigger_tag(&mut self, cx: &mut Cx2d, view: BenchView, pane: Rect, pixel: f64, group: u8, frames: &[Option<Arc<Frame>>; 4]) {
        let Some(BenchDrag { grip: Grip::Level { source }, .. }) = self.bench_drag else { return };
        let Some(frame) = frames[source.index()].as_deref().filter(|_| group & 1 << source.index() != 0) else { return };
        let level = match (self.wanted(), view.trigger) { (Some(Control::TriggerLevel(level)), _) => level, (_, Some(t)) => t.level_volts, _ => return };
        let height = height_of(level, frame.volts_per_div, frame.offset_volts);
        if !(0. ..=1.).contains(&height) { return; }
        self.draw_rect.color = self.channel_colors(source).0;
        self.draw_rect.begin_many_instances(cx);
        for n in 0..((pane.size.x - FLAG.x) / 8.) as usize {
            self.draw_rect.draw_abs(cx, rectangle(pane.pos.x + n as f64 * 8., pane.pos.y + pane.size.y * height, 4., pixel));
        }
        self.draw_rect.end_many_instances(cx);
    }

    /// The stored references on the time and voltage axes of the live traces.
    pub(super) fn draw_references(&mut self, cx: &mut Cx2d, pane: Rect, pixel: f64, group: u8, primary: usize, frames: &[Option<Arc<Frame>>; 4]) {
        let Some(state) = cx.get_global_ref::<Instrument>() else { return };
        let shown: [_; 2] = std::array::from_fn(|slot| state.raw.refs.slots[slot].clone().filter(|r| state.desk.refs[slot] && group & 1 << r.channel.index() != 0));
        let Some((scale, delay)) = state.snapshot.as_ref().and_then(|s| s.setup.horizontal) else { return };
        let span = 10. * if self.wave_zoom { scale * 0.25 } else { scale };
        for (slot, record) in shown.into_iter().enumerate() {
            let Some(r) = record else { continue };
            let live = frames[r.channel.index()].as_deref().or(frames[primary].as_deref());
            let (volts, offset) = live.map_or((r.scale, r.offset), |f| (f.volts_per_div, f.offset_volts));
            let [red, green, blue] = COLORS[slot].1;
            // Light traces fade into Paper's ground: there they are drawn darker.
            let dark = self.surface_color.x > 0.5;
            let ink = if dark { vec4(red * 0.45, green * 0.45, blue * 0.45, 0.9) } else { vec4(red, green, blue, 0.7) };
            self.raw_stroke(cx, pane, &r.data.samples, (delay - 0.5 * span - r.data.x_origin) / r.data.x_increment, span / r.data.x_increment,
                volts, offset, (self.line_weight() * 0.7).max(1.), ink, pixel, &r.extrema, false);
            let text = format!("Ref {}  CH{}", ['A', 'B'][slot], r.channel.number());
            let width = Self::text_width(&self.draw_text, cx, &text);
            let old = std::mem::replace(&mut self.draw_text.color, vec4(ink.x, ink.y, ink.z, 1.));
            self.annotation(cx, pane.pos + dvec2(pane.size.x - width - 34., 32. + 18. * slot as f64), &text, width, false);
            self.draw_text.color = old;
        }
    }

    /// Draws another view of the live data, with the renderers and histories of a plot of its own.
    pub(crate) fn draw_bench_pane(&mut self, cx: &mut Cx2d, walk: Walk, show: Show) {
        let rect = cx.walk_turtle_with_area(&mut self.area, walk);
        self.controls.clear();
        self.gizmo_overlay.clear();
        self.panes = [None; 4];
        self.channel_targets = [None; 4];
        if rect.size.x < 60. || rect.size.y < 40. { return; }
        let Some((appearance, theme)) = cx.get_global_ref::<Instrument>().map(|s| (s.appearance, s.theme)) else { return };
        self.appearance = appearance;
        self.apply_plot_theme(cx, theme);
        let pixel = 1. / cx.current_dpi_factor().max(1.);
        let Some(state) = cx.get_global_ref::<Instrument>() else { return };
        self.trace_weight = state.trace_weight;
        self.trace_overrides = state.trace_colors;
        self.wave_zoom = state.wave_zoom;
        self.history_record = state.history_record();
        let own = matches!(show, Show::Channel(_));
        let other = if let Show::View(mode, _) = show { Some(Preset::Wave(mode)) } else { None };
        self.bench = BenchView::read(state).map(|view| BenchView { flags: own, view: other, ..view });
        let bench = self.bench;
        let frames = if self.history_record.is_some() { state.display_frames() } else { state.plot_frames() };
        let (ch, preset) = match show {
            Show::Channel(ch) => (ch, state.preset(ch)),
            Show::View(mode, _) => (state.selected_channel(), Preset::Wave(mode)),
            Show::Math => {
                let math = state.math(MATH_VIEW);
                self.clipped(cx, rect, |plot, cx| plot.math_plot(cx, rect, pixel, MATH_VIEW.index(), math, &frames, true, false, false));
                return;
            }
        };
        let i = ch.index();
        // The histories belong to one channel. Those of others would keep their textures for nothing.
        for other in (0..4).filter(|&other| other != i || frames[i].is_none()) { self.clear_channel(other); }
        let spectral = matches!(preset, Preset::Wave(mode) if mode.is_spectrum());
        let mut spectra = [None, None, None, None];
        if spectral { spectra[i] = frames[i].as_ref().and_then(|f| state.spectrum_for(f)); }
        let overlays = if own { CHANNELS.map(|ch| PaneOverlay::ALL.map(|kind| state.overlay_carrier(ch, kind).filter(|&by| by == i))) } else { Default::default() };
        if overlays[i][PaneOverlay::Fft as usize].is_some() { spectra[i] = frames[i].as_ref().and_then(|f| state.spectrum_for(f)); }
        let logic = overlays[i][PaneOverlay::Logic as usize].and_then(|_| state.capture.as_ref().map(|c| c.logic()));
        let meter = Preset::Wave(RenderMode::Multimeter);
        let mut status = std::mem::take(&mut self.status_text);
        rewrite(&mut status, plot_status_for_frames(&frames, self.history_record, state.status()));
        let data = PlotReadings {
            meters: std::array::from_fn(|n| (n == i && preset == meter).then(|| {
                let mut text = self.meter_texts[i].take().unwrap_or_default();
                state.write_pane_meter(ch, state.meter_functions[i], &mut text);
                text
            })),
            meter_driver: state.driving_meter_pane(), meter_functions: state.meter_functions, phase_inputs: state.phase_inputs,
            math: CHANNELS.map(|ch| MathConfig { enabled: false, ..state.math(ch) }), filters: CHANNELS.map(|ch| state.prefilter_badge(ch)),
            trends: std::array::from_fn(|n| if n == i && preset == Preset::Meter { MeterTrend::read(&state.meter_history[i], Instant::now(), &mut self.trend_bins[i]) } else { None }),
            presets: [preset; 4], overlays, logic, horizontal: state.snapshot.as_ref().and_then(|s| s.setup.horizontal),
            status, waves: self.dragged(&frames), frames, spectra, active: i, multiple: false,
            overlays_visible: state.overlays_visible, cursor: None, depth: state.waterfall_depth, trigger: None,
        };
        // The axes of a history in perspective belong to its front plane.
        let plane = if spatial_wave(1 << i, i, preset, &data.presets) { self.camera.project(rect, data.depth).front } else { rect };
        if preset.is_wave() { self.panes[0] = Some((plane, 1 << i, i)); }
        // The spectrum's own history has a pane beside it, so its curve gets all of this one.
        let part = if state.spectrum_view(ch) == SpectrumView::Trace { SPECTRUM_PART } else { SPATIAL_PART };
        let picture = if preset == Preset::Wave(RenderMode::Spectrum) { rectangle(rect.pos.x, rect.pos.y, rect.size.x, rect.size.y / part) } else { rect };
        self.clipped(cx, rect, |plot, cx| {
            plot.picture(cx, picture, pixel, 1 << i, i, preset, false, &data);
            if let Some(bench) = bench.filter(|_| own && preset.is_wave()) {
                plot.draw_references(cx, plane, pixel, 1 << i, i, &data.waves);
                plot.draw_trigger_tag(cx, bench, plane, pixel, 1 << i, &data.waves);
            }
        });
        self.keep_texts(data);
    }

    fn clipped(&mut self, cx: &mut Cx2d, rect: Rect, draw: impl FnOnce(&mut Self, &mut Cx2d)) {
        cx.begin_turtle(Walk::abs_rect(rect), Layout { clip_x: true, clip_y: true, ..Layout::default() });
        draw(self, cx);
        cx.end_turtle();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panes_share_the_height_without_gaps() {
        let rect = rectangle(228., 100., 900., 500.);
        let view = BenchView { math: None, spectrum: false, trigger: None, cuts: [0.7, 0.6], flags: true, view: None };
        assert_eq!(view.split(rect, 0.5).0, rect);
        let (top, [math, spectrum]) = BenchView { math: Some(MathConfig::default()), spectrum: true, ..view }.split(rect, 0.5);
        let (math, spectrum) = (math.unwrap(), spectrum.unwrap());
        assert_eq!((top.size.y, math.pos.y), (210., 310.));
        assert_eq!(math.pos.y + math.size.y, spectrum.pos.y);
        assert_eq!((spectrum.pos.y, spectrum.pos.y + spectrum.size.y), (400., 600.));
    }

    #[test]
    fn a_dragged_record_moves_with_its_flag_until_the_scope_reads_it_back() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.init_cx_os();
        let mut plot = cx.with_vm(|vm| { makepad_widgets::script_mod(vm); super::super::script_mod(vm); DsoPlot::script_new_with_default(vm) });
        let mut frame = super::super::test_waveform(1);
        frame.samples.fill(0.5);
        let frames = [None, Some(Arc::new(frame)), None, None];
        let row = |f: &Frame| { let mut bins = [0.; 64]; reduce_history(f, f.seconds_per_div, &mut bins); f64::from(bins[33]) };
        let before = frames[1].as_ref().unwrap();
        assert!((row(before) - height_of(0.5, 1., 0.25)).abs() < 1e-6);

        // During the drag, and after it while its setting is on the way.
        let mut drag = BenchDrag { grip: Grip::Offset(Channel::Ch2), digit: live_id!(mouse).into(), pane: rectangle(0., 0., 1000., 400.),
            start: dvec2(0., 200.), base: [4e-3, 3e-3, 1., 0.25], level: 0., wanted: None, sent: None };
        drag.wanted = drag.control(dvec2(0., 100.));
        let control = drag.wanted.unwrap();
        for release in [false, true] {
            plot.bench_drag = (!release).then_some(drag);
            plot.bench_sent = release.then(|| (Instant::now(), control));
            let moved = plot.dragged(&frames)[1].clone().unwrap();
            assert!((row(before) - row(&moved) - 0.25).abs() < 1e-6, "two divisions up, as the mouse went");
            assert_eq!((&moved.samples, moved.dc_volts), (&before.samples, before.dc_volts));
            assert!(Arc::ptr_eq(before, frames[1].as_ref().unwrap()));
        }
        cx.set_global(Instrument::default());
        plot.flush_bench_drag(&mut cx, false);
        assert!(plot.bench_sent.is_some(), "no readback yet");
        plot.bench_sent = Some((Instant::now() - READBACK * 2, control));
        plot.flush_bench_drag(&mut cx, false);
        assert!(plot.bench_sent.is_none());

        // The marker at the top moves the record along the time axis.
        plot.bench_sent = Some((Instant::now(), Control::DelaySeconds(0.)));
        let moved = plot.dragged(&frames)[1].clone().unwrap();
        assert_eq!((moved.delay_seconds, moved.x_origin), (0., before.x_origin));
    }

    #[test]
    fn a_drag_keeps_the_picture_and_the_flags_under_the_mouse() {
        let pane = rectangle(0., 0., 1000., 400.);
        let drag = BenchDrag { grip: Grip::Picture { ch: Channel::Ch2, across: None }, digit: live_id!(mouse).into(), pane, start: dvec2(500., 200.),
            base: [1e-3, 0., 0.5, 0.], level: 1., wanted: None, sent: None };
        let mut across = drag;
        assert!(across.control(dvec2(502., 201.)).is_none());
        // One division to the right shows a time one division earlier, whatever the height does later.
        assert!(matches!(across.control(dvec2(600., 210.)), Some(Control::DelaySeconds(d)) if (d + 1e-3).abs() < 1e-12));
        assert!(matches!(across.control(dvec2(500., 400.)), Some(Control::DelaySeconds(d)) if d.abs() < 1e-12));
        let mut down = drag;
        assert!(matches!(down.control(dvec2(505., 250.)), Some(Control::ChannelOffset(Channel::Ch2, v)) if (v + 0.5).abs() < 1e-12));
        let mut level = BenchDrag { grip: Grip::Level { source: Channel::Ch1 }, ..drag };
        assert!(matches!(level.control(dvec2(500., 150.)), Some(Control::TriggerLevel(v)) if (v - 1.5).abs() < 1e-12));
        // A flag moves along its own side only.
        let mut offset = BenchDrag { grip: Grip::Offset(Channel::Ch3), ..drag };
        assert!(matches!(offset.control(dvec2(700., 150.)), Some(Control::ChannelOffset(Channel::Ch3, v)) if (v - 0.5).abs() < 1e-12));
        let mut position = BenchDrag { grip: Grip::Position, ..drag };
        assert!(matches!(position.control(dvec2(400., 390.)), Some(Control::DelaySeconds(d)) if (d - 1e-3).abs() < 1e-12));
    }
}
