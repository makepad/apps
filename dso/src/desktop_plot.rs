//! The live plot in the desktop bench: a second pane for the spectrum or the math trace, stored
//! references, and a mouse that drags the picture, the trigger level and the cursors.
use super::*;
use crate::{capture::Control, desktop_actions::MATH_VIEW, desktop_mode::Space, math_channel::MathConfig, reference::COLORS};
use std::time::Duration;

/// How often a drag sends its setting on. The release sends the last one at once.
const SEND_PERIOD: Duration = Duration::from_millis(60);
/// The mouse moves this far before a press becomes a drag.
const SLOP: f64 = 4.;
/// The tag at the right edge that holds the trigger level.
const TAG: Vec2d = Vec2d { x: 20., y: 15. };

/// What of the plot is the bench's own.
#[derive(Clone, Copy)]
pub(super) struct BenchView {
    pub math: Option<MathConfig>,
    pub spectrum: bool,
    trigger: Option<crate::TriggerSettings>,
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
        })
    }

    /// The room for the signals, and for the math trace and the spectrum below them.
    pub(super) fn split(self, rect: Rect, pixel: f64) -> (Rect, [Option<Rect>; 2]) {
        let wanted = [self.math.is_some(), self.spectrum];
        let part = match wanted { [false, false] => return (rect, [None; 2]), [true, true] => 0.28, [true, false] => 0.34, _ => 0.46 };
        let height = (rect.size.y * part / pixel).round() * pixel;
        let count = wanted.iter().filter(|on| **on).count() as f64;
        let top = rectangle(rect.pos.x, rect.pos.y, rect.size.x, rect.size.y - count * height);
        let mut y = top.pos.y + top.size.y;
        let below = wanted.map(|on| on.then(|| {
            let pane = rectangle(rect.pos.x, y, rect.size.x, height);
            y += height;
            pane
        }));
        (top, below)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Grip { Level { source: Channel }, Picture { ch: Channel, across: Option<bool> } }

/// A drag of the picture or of the trigger's tag.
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
        match &mut self.grip {
            Grip::Level { .. } => Some(Control::TriggerLevel(self.level - moved.y / self.pane.size.y * 8. * volts)),
            Grip::Picture { ch, across } => {
                if across.is_none() && moved.x.abs().max(moved.y.abs()) < SLOP { return None; }
                Some(if *across.get_or_insert(moved.x.abs() >= moved.y.abs()) { Control::DelaySeconds(delay - moved.x / self.pane.size.x * 10. * scale) }
                    else { Control::ChannelOffset(*ch, offset - moved.y / self.pane.size.y * 8. * volts) })
            }
        }
    }
}

/// Where a voltage lies in a pane, from its top.
fn height_of(volts: f64, frame: &Frame) -> f64 { 0.5 - (volts + frame.offset_volts) / (8. * frame.volts_per_div) }

impl DsoPlot {
    fn tag(&self, pane: Rect, y: f64) -> Rect {
        let y = (pane.pos.y + pane.size.y * y).clamp(pane.pos.y + TAG.y * 0.5, pane.pos.y + pane.size.y - TAG.y * 0.5);
        Rect { pos: dvec2(pane.pos.x + pane.size.x - TAG.x, y - TAG.y * 0.5), size: TAG }
    }

    /// The level a drag asks for, else the one read back.
    fn shown_level(&self, trigger: crate::TriggerSettings) -> f64 {
        match self.bench_drag.and_then(|d| d.wanted) { Some(Control::TriggerLevel(level)) => level, _ => trigger.level_volts }
    }

    /// Takes hold of what lies under the mouse. Whether anything did.
    pub(crate) fn bench_press(&mut self, cx: &mut Cx, pos: Vec2d, digit: DigitId) -> bool {
        if self.bench_drag.is_some() || self.cursor_drag.is_some() { return false; }
        let Some(&(pane, group, first)) = self.panes.iter().flatten().find(|(rect, _, _)| rect.contains(pos)) else { return false; };
        let viewport = self.area.rect(cx);
        let state = cx.get_global::<Instrument>();
        if !state.preset(CHANNELS[first]).is_wave() { return false; }
        if first == state.selected_channel().index() && self.start_cursor_drag(state, pane, viewport, pos, digit) { return true; }
        let frames = state.plot_frames();
        let level = state.trigger().and_then(|t| {
            let TriggerSource::Channel(source) = t.source else { return None };
            let frame = frames[source.index()].as_deref().filter(|_| group & 1 << source.index() != 0)?;
            let tag = self.tag(pane, height_of(t.level_volts, frame));
            let near = Rect { pos: tag.pos - dvec2(6., 5.), size: tag.size + dvec2(6., 10.) };
            near.contains(pos).then_some((source, t.level_volts))
        });
        let ch = level.map_or(CHANNELS[first], |l| l.0);
        let Some((scale, delay)) = state.snapshot.as_ref().and_then(|s| s.setup.horizontal) else { return false };
        let Some((volts, offset, _)) = state.channel_setup(ch) else { return false };
        self.bench_drag = Some(BenchDrag {
            grip: level.map_or(Grip::Picture { ch, across: None }, |(source, _)| Grip::Level { source }),
            digit, pane, start: pos, base: [if state.wave_zoom { scale * 0.25 } else { scale }, delay, volts, offset],
            level: level.map_or(0., |l| l.1), wanted: None, sent: None,
        });
        true
    }

    pub(crate) fn bench_move(&mut self, cx: &mut Cx, pos: Vec2d, digit: DigitId) {
        if self.move_cursor_drag(cx, pos, Some(digit)) { return; }
        let Some(drag) = self.bench_drag.as_mut().filter(|d| d.digit == digit) else { return };
        let Some(control) = drag.control(pos) else { return };
        drag.wanted = Some(control);
        self.area.redraw(cx);
        self.flush_bench_drag(cx, false);
    }

    /// Lets go. A press that never moved selects the channel under it.
    pub(crate) fn bench_release(&mut self, cx: &mut Cx, pos: Vec2d, digit: DigitId, cancelled: bool) {
        if !cancelled { self.bench_move(cx, pos, digit); }
        if self.end_cursor_drag(Some(digit)) { return; }
        if self.bench_drag.is_none_or(|d| d.digit != digit) { return; }
        self.flush_bench_drag(cx, true);
        let Some(drag) = self.bench_drag.take() else { return };
        self.area.redraw(cx);
        if drag.wanted.is_some() || cancelled { return; }
        let state = cx.get_global::<Instrument>();
        let hit = (0..4).find(|&i| self.channel_targets[i].is_some_and(|t| t.hit(pos, state.overlays_visible)));
        if let Grip::Picture { ch, .. } = drag.grip { state.focus_pane_channel(hit.map_or(ch, |i| CHANNELS[i])); }
    }

    /// Sends the wanted setting when it is due. The picture follows the readback.
    pub(super) fn flush_bench_drag(&mut self, cx: &mut Cx, last: bool) {
        let Some(drag) = self.bench_drag.as_mut() else { return };
        let Some(control) = drag.wanted else { return };
        let now = Instant::now();
        if drag.sent.is_some_and(|(at, sent)| sent == control || !last && now.duration_since(at) < SEND_PERIOD) { return; }
        drag.sent = Some((now, control));
        if cx.get_global::<Instrument>().set(control).is_err() { self.bench_drag = None; }
    }

    /// The trigger level's line while it is dragged, and its tag, over the pane of its source.
    pub(super) fn draw_trigger_tag(&mut self, cx: &mut Cx2d, view: BenchView, pane: Rect, pixel: f64, group: u8, frames: &[Option<Arc<Frame>>; 4]) {
        let Some(trigger) = view.trigger.filter(|t| t.sweep != TriggerSweep::FreeRun) else { return };
        let TriggerSource::Channel(source) = trigger.source else { return };
        let Some(frame) = frames[source.index()].as_deref().filter(|_| group & 1 << source.index() != 0) else { return };
        let ink = self.channel_colors(source).0;
        let height = height_of(self.shown_level(trigger), frame);
        let tag = self.tag(pane, height);
        if self.bench_drag.is_some_and(|d| matches!(d.grip, Grip::Level { .. })) && (0. ..=1.).contains(&height) {
            self.draw_rect.color = ink;
            self.draw_rect.begin_many_instances(cx);
            for n in 0..((pane.size.x - TAG.x) / 8.) as usize {
                self.draw_rect.draw_abs(cx, rectangle(pane.pos.x + n as f64 * 8., pane.pos.y + pane.size.y * height, 4., pixel));
            }
            self.draw_rect.end_many_instances(cx);
        }
        self.draw_rect.color = ink;
        self.draw_rect.draw_abs(cx, tag);
        let old = std::mem::replace(&mut self.draw_text.color, self.surface_color);
        self.draw_text.draw_abs(cx, tag.pos + dvec2(6.5, 1.5), "T");
        self.draw_text.color = old;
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panes_share_the_height_without_gaps() {
        let rect = rectangle(228., 100., 900., 500.);
        let view = BenchView { math: None, spectrum: false, trigger: None };
        assert_eq!(view.split(rect, 0.5).0, rect);
        let (top, [math, spectrum]) = BenchView { math: Some(MathConfig::default()), spectrum: true, ..view }.split(rect, 0.5);
        let (math, spectrum) = (math.unwrap(), spectrum.unwrap());
        assert_eq!(top.pos.y + top.size.y, math.pos.y);
        assert_eq!(math.pos.y + math.size.y, spectrum.pos.y);
        assert_eq!(spectrum.pos.y + spectrum.size.y, 600.);
    }

    #[test]
    fn a_drag_keeps_the_picture_and_the_level_under_the_mouse() {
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
    }
}
