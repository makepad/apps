//! Annotations for the selected live input. The plot projects the sample coordinates
//! from Statistics. Only the handles and their last drawn hit regions belong to a plot.
#![forbid(unsafe_code)]

use super::{cursor_plot::{Axis, Scale}, *};
use crate::{
    desktop_mode::{CardKind, CardRoom}, desktop_theme::Ink, display_appearance::Theme,
    gated_measurement::{anchors_in_gate, MeasurementAnchors, Metric, Statistics},
    math_channel::MathUnit,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GizmoKind { Gate, Vpp, Vavg, FreqPeriod, Duty, ReferenceLines, OffsetDelay }

impl GizmoKind {
    pub(crate) const ALL: [Self; 7] = [Self::Gate, Self::Vpp, Self::Vavg, Self::FreqPeriod,
        Self::Duty, Self::ReferenceLines, Self::OffsetDelay];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Gate => "Gate", Self::Vpp => "Vpp", Self::Vavg => "Vavg",
            Self::FreqPeriod => "Freq/T", Self::Duty => "Duty", Self::ReferenceLines => "Ref",
            Self::OffsetDelay => "Delay",
        }
    }

    fn bit(self) -> u8 { 1 << self as u8 }
}

impl Statistics {
    pub(crate) fn gizmo_reading(&self, metric: Metric) -> impl Display + 'static {
        let (value, unit) = (self.row(metric).current, self.unit);
        fmt::from_fn(move |f| {
            let Ok(value) = value else { return f.write_str("—") };
            match metric {
                Metric::Frequency => Quantity::new(value, 4, "Hz", &[(1e9, "G"), (1e6, "M"), (1e3, "k"), (1., ""), (1e-3, "m")]).fmt(f),
                Metric::Period => Quantity::seconds(value, 4).fmt(f),
                Metric::Duty => write!(f, "{value:.1}%"),
                _ => Quantity::amount(value, 4, unit).fmt(f),
            }
        })
    }
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
enum Reference {
    #[default]
    Initial,
    Fixed(f64),
    Mean,
}

impl Reference {
    const INITIAL_FRACTIONS: [f64; 2] = [0.25, 0.75];

    fn value(self, i: usize, scale: Scale, mean: Option<f64>) -> Option<f64> {
        match self {
            Self::Initial => Some(scale.value(Self::INITIAL_FRACTIONS[i])),
            Self::Fixed(v) => Some(v),
            Self::Mean => mean,
        }
    }

    fn moved(value: f64, mean: Option<f64>, tolerance: f64) -> Self {
        if mean.is_some_and(|v| (value - v).abs() < value.abs().min(tolerance)) {
            Self::Mean
        } else if value.abs() < tolerance {
            Self::Fixed(0.)
        } else {
            Self::Fixed(value)
        }
    }
}

#[derive(Default)]
pub(crate) struct Gizmos {
    pub(crate) enabled: bool,
    pins: u8,
    pub(crate) hovered: Option<GizmoKind>,
    references: [[Reference; 2]; 4],
    // None measures from the trigger to the selected channel.
    targets: [Option<Channel>; 4],
    other: Option<OtherEdge>,
    pub(crate) card_room: CardRoom,
}

impl Gizmos {
    pub(crate) fn invalidate_peer(&mut self) { self.other = None; }
    pub(crate) fn pinned(&self, kind: GizmoKind) -> bool { self.pins & kind.bit() != 0 }
    fn visible(&self, kind: GizmoKind) -> bool {
        self.enabled && (self.pinned(kind) || self.hovered == Some(kind))
    }

    fn target(&self, ch: Channel, on: [bool; 4]) -> Option<Channel> {
        self.targets[ch.index()].filter(|other| on[other.index()])
    }
}

#[derive(Clone, Copy)]
struct OtherEdge {
    channel: Channel,
    acquisition: u64,
    received: Instant,
    gate: (f64, f64),
    edge: Option<(f64, f64)>,
}

impl Instrument {
    pub(crate) fn toggle_gizmos(&mut self) {
        self.gizmos.enabled = !self.gizmos.enabled;
        self.gizmos.hovered = None;
        if self.gizmos.enabled && self.gizmos.pins == 0 { self.gizmos.pins = GizmoKind::Gate.bit(); }
        self.dirty = true;
    }

    pub(crate) fn toggle_gizmo(&mut self, kind: GizmoKind) {
        if self.gizmos.enabled { self.gizmos.pins ^= kind.bit(); }
        else { self.gizmos.enabled = true; self.gizmos.pins |= kind.bit(); }
        self.dirty = true;
    }

    pub(crate) fn hover_gizmo(&mut self, kind: Option<GizmoKind>) {
        if self.gizmos.hovered != kind {
            self.gizmos.hovered = kind;
            self.dirty = true;
        }
    }

    /// The second input may have a different sample clock and its own independent
    /// statistics gate. Compare over the first input's absolute aperture, once per record.
    pub(crate) fn update_gizmos(&mut self) {
        if !self.gizmos.enabled { return; }
        let ch = self.selected_channel();
        self.start_statistics(ch);
        // A preview follows the view. Pinning makes both references physical voltages.
        let i = ch.index();
        if self.gizmos.pinned(GizmoKind::ReferenceLines) && self.gizmos.references[i].contains(&Reference::Initial) {
            if let Some(scale) = self.channel_frames()[i].as_deref().filter(|f| !f.synthetic_warmup)
                .and_then(|f| Scale::for_frame(Axis::Voltage, f, false)) {
                for (j, reference) in self.gizmos.references[i].iter_mut().enumerate() {
                    if *reference == Reference::Initial { *reference = Reference::Fixed(scale.value(Reference::INITIAL_FRACTIONS[j])); }
                }
            }
        }
        if !self.gizmos.visible(GizmoKind::OffsetDelay) { return; }
        let Some(target) = self.gizmos.target(ch, self.channels_on()) else { return };
        let Some(a) = self.statistics[ch.index()].anchors else { return };
        let frames = self.channel_frames();
        let (Some(f), Some(other)) = (&frames[ch.index()], &frames[target.index()]) else { return };
        if f.hardware_frames != other.hardware_frames || f.sequence != other.sequence {
            self.gizmos.other = None;
            return;
        }
        if self.gizmos.other.is_some_and(|o| o.channel == target && o.acquisition == other.hardware_frames
            && o.received == other.received_at && o.gate == a.gate_time) { return; }
        let edge = anchors_in_gate(other, a.gate_time).and_then(|b| b.first_edge_t.zip(b.mid_v));
        self.gizmos.other = Some(OtherEdge { channel: target, acquisition: other.hardware_frames,
            received: other.received_at, gate: a.gate_time, edge });
    }
}

#[derive(Clone, Copy)]
struct Axes {
    pane: Rect,
    time: Scale,
    volts: Scale,
    channel: Channel,
    domain: Option<(f64, f64)>,
}

impl Axes {
    fn x(self, t: f64) -> f64 { self.pane.pos.x + self.pane.size.x * self.time.fraction(t) }
    fn y(self, v: f64) -> f64 { self.pane.pos.y + self.pane.size.y * self.volts.fraction(v) }
    fn voltage(self, y: f64) -> f64 { self.volts.value(((y - self.pane.pos.y) / self.pane.size.y).clamp(0., 1.)) }

    fn gate_at(self, mut gate: [u8; 2], i: usize, x: f64) -> [u8; 2] {
        let Some((lo, hi)) = self.domain else { return gate };
        let p = (100. * (x - self.x(lo)) / (self.x(hi) - self.x(lo))).round().clamp(0., 100.) as u8;
        gate[i] = if i == 0 { p.min(gate[1] - 1) } else { p.max(gate[0] + 1) };
        gate
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Handle { Gate(usize), Ref(usize), Delay, Offset }

#[derive(Clone, Copy)]
struct Target {
    handle: Handle,
    bounds: Rect,
    badge: bool,
    line: f64,
}

#[derive(Clone, Copy)]
struct Drag {
    axes: Axes,
    digit: DigitId,
    start: Vec2d,
    target: Target,
    other: Option<Channel>,
    moved: bool,
}

impl Drag {
    fn move_to(&mut self, state: &mut Instrument, pos: Vec2d, tap: bool) {
        let ch = self.axes.channel;
        let idx = ch.index();
        let delta = pos - self.start;
        if !self.moved && !tap && delta.x.abs().max(delta.y.abs()) < 2. { return; }
        self.moved |= !tap;
        let s = &mut state.statistics[idx];
        match self.target.handle {
            Handle::Gate(i) => {
                let gate = self.axes.gate_at(s.gate, i, self.target.line + delta.x);
                if s.gate == gate { return; }
                s.configure(gate, s.metric, s.window);
                state.refresh_statistics(ch);
            }
            Handle::Ref(i) => {
                let v = self.axes.voltage(self.target.line + delta.y);
                let tolerance = (self.axes.volts.value(8. / self.axes.pane.size.y) - self.axes.volts.value(0.)).abs();
                let next = Reference::moved(v, s.anchors.and_then(|a| a.mean_v), tolerance);
                if state.gizmos.references[idx][i] == next { return; }
                state.gizmos.references[idx][i] = next;
            }
            Handle::Delay => {
                let on = state.channels_on();
                let choices = || std::iter::once(None).chain(CHANNELS.into_iter().filter(|&c| c != ch && on[c.index()]).map(Some));
                let from = choices().position(|c| c == self.other).unwrap_or(0) as i32;
                let steps = if tap { 1 } else { (delta.x / 48.).round() as i32 };
                let to = (from + steps).rem_euclid(choices().count() as i32);
                let target = choices().nth(to as usize).flatten();
                if target == state.gizmos.targets[idx] { return; }
                state.gizmos.targets[idx] = target;
            }
            Handle::Offset => return,
        }
        state.update_gizmos();
        state.dirty = true;
    }
}

#[derive(Default)]
pub(super) struct Overlay {
    axes: Option<Axes>,
    targets: Vec<Target>,
    labels: Vec<Label>,
    /// The labels' texts.
    texts: TextLines,
    occupied: Vec<Rect>,
    drag: Option<Drag>,
}

impl Overlay {
    pub(super) fn clear(&mut self) {
        self.axes = None;
        self.targets.clear();
        self.labels.clear();
        self.texts.clear();
        self.occupied.clear();
    }

    pub(super) fn cancel(&mut self) { self.drag = None; }

    pub(super) fn readout_x(&self, mut x: f64, y: f64, width: f64) -> f64 {
        while let Some(mark) = self.occupied.iter().find(|r| r.intersects(rectangle(x - 4., y - 2., width + 8., 22.))) {
            x = mark.pos.x + mark.size.x + 6.;
        }
        x
    }

    fn hit(&self, pos: Vec2d) -> Option<Target> {
        if !self.axes?.pane.contains(pos) { return None; }
        self.targets.iter().copied().filter(|t| t.bounds.contains(pos)).min_by(|a, b| {
            let distance = |t: &Target| if t.badge { t.bounds.center().distance(&pos) }
                else if matches!(t.handle, Handle::Gate(_)) { (t.line - pos.x).abs() } else { (t.line - pos.y).abs() };
            b.badge.cmp(&a.badge).then_with(|| distance(a).total_cmp(&distance(b)))
        })
    }
}

impl DsoPlot {
    pub(crate) fn gizmo_cursor(&self, at: Vec2d, badge_only: bool) -> Option<MouseCursor> {
        let t = self.gizmo_overlay.hit(at).filter(|t| !badge_only || t.badge)?;
        Some(match t.handle {
            Handle::Gate(_) => MouseCursor::EwResize,
            Handle::Ref(_) => MouseCursor::NsResize,
            Handle::Delay | Handle::Offset => MouseCursor::Grab,
        })
    }

    pub(super) fn press_gizmo(&mut self, cx: &mut Cx, pos: Vec2d, digit: DigitId, badge_only: bool) -> bool {
        if self.gizmo_overlay.drag.is_some() { return true; }
        let Some(target) = self.gizmo_overlay.hit(pos).filter(|t| !badge_only || t.badge) else { return false };
        let Some(axes) = self.gizmo_overlay.axes else { return false };
        let state = cx.get_global::<Instrument>();
        if !state.gizmos.enabled || state.touch_locked || axes.channel != state.selected_channel() { return false; }
        if target.handle == Handle::Offset {
            return self.grab_offset(state, axes.channel, axes.pane, digit, pos);
        }
        let other = state.gizmos.target(axes.channel, state.channels_on());
        self.gizmo_overlay.drag = Some(Drag { axes, digit, start: pos, target, other, moved: false });
        true
    }

    pub(super) fn move_gizmo(&mut self, cx: &mut Cx, pos: Vec2d, digit: DigitId) -> bool {
        let Some(drag) = &mut self.gizmo_overlay.drag else { return false };
        if digit == drag.digit {
            let state = cx.get_global::<Instrument>();
            if state.selected_channel() == drag.axes.channel && state.gizmos.enabled && !state.touch_locked {
                drag.move_to(state, pos, false);
                self.area.redraw(cx);
            }
        }
        true
    }

    pub(super) fn release_gizmo(&mut self, cx: &mut Cx, pos: Vec2d, digit: DigitId, cancelled: bool) -> bool {
        let Some(mut drag) = self.gizmo_overlay.drag.take_if(|d| d.digit == digit) else { return false };
        let state = cx.get_global::<Instrument>();
        if !cancelled && state.selected_channel() == drag.axes.channel && state.gizmos.enabled && !state.touch_locked {
            let tap = drag.target.handle == Handle::Delay && !drag.moved && drag.start.distance(&pos) < 8.;
            drag.move_to(state, pos, tap);
        }
        self.area.redraw(cx);
        true
    }
}

struct Label {
    rect: Rect,
    /// Its line of `Overlay::texts`.
    text: usize,
    ink: Vec4f,
    handle: Option<(Handle, f64)>,
}

fn alpha(mut color: Vec4f, a: f32) -> Vec4f {
    color.w = a;
    color
}

fn delay(a: MeasurementAnchors, other: Option<f64>) -> Option<(f64, Option<f64>)> {
    let edge = a.first_edge_t?;
    let dt = other.map_or(edge, |t| t - edge);
    Some((dt, a.period_span.map(|(t0, t1)| 360. * dt / (t1 - t0))))
}

struct Painter<'a, 'b, 'c> {
    cx: &'a mut Cx2d<'b, 'c>,
    draw: &'a mut DrawGizmo,
    text: &'a mut DrawText,
    overlay: &'a mut Overlay,
    cards: [Option<Rect>; CardKind::ALL.len()],
    theme: Theme,
    pane: Rect,
    pixel: f64,
}

impl Painter<'_, '_, '_> {
    fn shape(&mut self, rect: Rect, ink: Vec4f, radius: f32, dash: Vec2f) {
        if rect.size.x <= 0. || rect.size.y <= 0. || !self.pane.intersects(rect) { return; }
        self.draw.ink = ink;
        self.draw.radius = radius;
        self.draw.dash = dash;
        self.draw.draw_abs(self.cx, rect);
    }

    fn solid(&mut self, rect: Rect, ink: Vec4f, radius: f32) {
        self.shape(rect, ink, radius, vec2f(0., 0.));
    }

    fn snap(&self, x: f64) -> f64 { (x / self.pixel).round() * self.pixel }

    fn horizontal(&mut self, a: f64, b: f64, y: f64, width: f64, ink: Vec4f, dashed: bool) {
        let start = a.min(b).max(self.pane.pos.x);
        let end = a.max(b).min(self.pane.pos.x + self.pane.size.x);
        let rect = rectangle(start, self.snap(y - width * 0.5), end - start, width);
        self.shape(rect, ink, 0., vec2f(if dashed { 0.1 } else { 0. }, 0.));
    }

    fn vertical(&mut self, x: f64, a: f64, b: f64, width: f64, ink: Vec4f, dashed: bool) {
        let start = a.min(b).max(self.pane.pos.y);
        let end = a.max(b).min(self.pane.pos.y + self.pane.size.y);
        let rect = rectangle(self.snap(x - width * 0.5), start, width, end - start);
        self.shape(rect, ink, 0., vec2f(0., if dashed { 0.1 } else { 0. }));
    }

    fn bracket(&mut self, x1: f64, x2: f64, y: f64, ink: Vec4f) {
        self.horizontal(x1, x2, y, 2., ink, false);
        for x in [x1, x2] { self.vertical(x, y - 6., y + 6., 2., ink, false); }
    }

    fn dot(&mut self, x: f64, y: f64, ink: Vec4f) {
        if !self.pane.contains(dvec2(x, y)) { return; }
        self.overlay.occupied.push(rectangle(x - 8., y - 8., 16., 16.));
        for (r, color) in [(9., alpha(ink, 0.20)), (6., ink), (4., Ink::Well.color(self.theme)), (2., ink)] {
            self.solid(rectangle(x - r, y - r, r * 2., r * 2.), color, r as f32);
        }
    }

    fn target(&mut self, handle: Handle, line: f64, bounds: Rect, badge: bool) {
        self.overlay.targets.push(Target { handle, bounds, badge, line });
    }

    fn label(&mut self, center: Vec2d, text: impl Display, ink: Vec4f, handle: Option<(Handle, f64)>) {
        let text = self.overlay.texts.push(text);
        let width = DsoPlot::text_width(self.text, self.cx, self.overlay.texts.get(text)).ceil() + 16.;
        let rect = rectangle(center.x - width * 0.5, center.y - 11., width, 22.);
        self.overlay.labels.push(Label { rect, text, ink, handle });
    }

    // Place labels after all dots are known, keeping each badge clear of measured samples.
    fn place(&mut self, label: &mut Label) -> bool {
        let width = label.rect.size.x;
        let center = label.rect.center();
        let room = self.pane.add_margin(dvec2(-5., -4.));
        if width > room.size.x { return false; }
        let bounds = |p: Vec2d| room.contain(rectangle(p.x - width * 0.5, p.y - 11., width, 22.));
        let base = bounds(center);
        let reference = matches!(label.handle, Some((Handle::Ref(_), _)));
        let along = self.cards.iter().flatten().filter(|r| reference && r.intersects(base))
            .map(|r| bounds(dvec2(r.pos.x - width * 0.5 - 8., center.y)));
        let vertical = (1..=(room.size.y / 25.).ceil() as usize)
            .flat_map(|i| [-1., 1.].map(move |d| bounds(base.center() + dvec2(0., d * i as f64 * 25.))));
        let mut candidates = std::iter::once(base).chain(along).chain(vertical);
        let free = |rect: &Rect| {
            let outer = rect.add_margin(dvec2(3., 2.));
            !self.overlay.occupied.iter().any(|&r| outer.intersects(r))
                && !self.cards.iter().flatten().any(|&r| outer.intersects(r))
        };
        let Some(mut rect) = candidates.find(free).or_else(|| {
            [room.pos.x, room.pos.x + room.size.x].into_iter().map(|x| bounds(dvec2(x, center.y))).find(free)
        }) else { return false };
        rect.pos = dvec2(self.snap(rect.pos.x), self.snap(rect.pos.y));
        if let Some((kind, line)) = label.handle { self.target(kind, line, rect.add_margin(dvec2(5., 7.)), true); }
        self.overlay.occupied.push(rect);
        label.rect = rect;
        true
    }

    fn finish(mut self) {
        let mut labels = std::mem::take(&mut self.overlay.labels);
        labels.retain_mut(|label| self.place(label));
        self.overlay.labels = labels;
        let back = Ink::Panel.color(self.theme);
        for label in &self.overlay.labels {
            for (inset, color) in [(0., alpha(label.ink, 0.83)), (1., back)] {
                self.draw.ink = color;
                self.draw.radius = 6. - inset as f32;
                self.draw.dash = vec2f(0., 0.);
                self.draw.draw_abs(self.cx, label.rect.add_margin(dvec2(-inset, -inset)));
            }
        }
        self.draw.end_many_instances(self.cx);
        let old = self.text.color;
        for label in &self.overlay.labels {
            self.text.color = label.ink;
            self.text.draw_abs(self.cx, label.rect.pos + dvec2(8., 4.), self.overlay.texts.get(label.text));
        }
        self.text.color = old;
    }

    fn gate(&mut self, x1: f64, x2: f64) {
        let Rect { pos, size } = self.pane;
        let bottom = pos.y + size.y;
        let right = pos.x + size.x;
        let ink = Ink::Accent.color(self.theme);
        let veil = vec4f(0., 0., 0., 0.15);
        self.solid(rectangle(pos.x, pos.y, x1.min(right) - pos.x, size.y), veil, 0.);
        self.solid(rectangle(x2.max(pos.x), pos.y, right - x2.max(pos.x), size.y), veil, 0.);
        for (i, x) in [x1, x2].into_iter().enumerate() {
            let handle = Handle::Gate(i);
            let edge = x.clamp(pos.x + 1., right - 1.);
            let grip = edge.clamp(pos.x + 12., right - 12.);
            self.vertical(edge, pos.y, bottom, 1., alpha(ink, 0.86), false);
            self.target(handle, edge, rectangle(edge - 10., pos.y, 20., size.y), false);
            for y in [pos.y + 4., bottom - 4.] {
                self.solid(rectangle(grip - 11., y - 3., 22., 6.), ink, 3.);
                self.target(handle, edge, rectangle(grip - 17., y - 13., 34., 26.), true);
            }
            self.label(dvec2(edge, pos.y + 44.), format_args!("G{}", i + 1), ink, Some((handle, edge)));
        }
    }

    fn references(&mut self, axes: Axes, values: [Reference; 2], unit: MathUnit, mean: Option<f64>) {
        let left = self.pane.pos.x;
        let right = left + self.pane.size.x;
        for (i, reference) in values.into_iter().enumerate() {
            let ink = Ink::Lead([1, 2][i]).color(self.theme);
            let value = reference.value(i, axes.volts, mean);
            let y = value.map_or(self.pane.center().y, |v| axes.y(v));
            self.horizontal(left, right, y, 1., ink, true);
            self.target(Handle::Ref(i), y, rectangle(left, y - 10., right - left, 20.), false);
            let label = if reference == Reference::Mean { "Vavg  " } else { "" };
            let value = Quantity::amount(value.unwrap_or(f64::NAN), 4, unit);
            let line = y.clamp(self.pane.pos.y, self.pane.pos.y + self.pane.size.y);
            self.label(dvec2(right, y), format_args!("Ref {}  {label}{value}", i + 1), ink, Some((Handle::Ref(i), line)));
        }
    }

    fn offset(&mut self, y: f64, offset: f64, delta: Option<f64>, unit: MathUnit) {
        let ink = Ink::Warn.color(self.theme);
        let center = self.pane.center().y;
        let x = self.pane.pos.x + 76.;
        self.horizontal(self.pane.pos.x, self.pane.pos.x + self.pane.size.x, y, 1., alpha(ink, 0.74), true);
        self.vertical(x, center, y, 2., ink, false);
        self.horizontal(x - 5., x + 5., center, 2., ink, false);
        for i in 0..6 {
            let w = f64::from(i);
            self.horizontal(x - w, x + w, y + w * (center - y).signum(), 1., ink, false);
        }
        let (name, value) = delta.map_or(("Offset", offset), |v| ("Δ", v));
        self.label(dvec2(x + 94., y), format_args!("0 {}  ·  {name} {}", unit.symbol(), Quantity::amount(value, 4, unit)), ink, Some((Handle::Offset, y)));
        self.target(Handle::Offset, y, rectangle(x - 14., y - 14., 28., 28.), true);
    }
}

impl DsoPlot {
    pub(super) fn draw_gizmos(&mut self, cx: &mut Cx2d, pane: Rect, pixel: f64, group: u8, frames: &[Option<Arc<Frame>>; 4]) {
        let Some(s) = cx.get_global_ref::<Instrument>() else { return };
        let g = &s.gizmos;
        if !g.enabled || pane.size.x < 60. || pane.size.y < 50. { return; }
        let ch = s.selected_channel();
        let i = ch.index();
        if group & (1 << i) == 0 { return; }
        let Some(f) = frames[i].as_deref().filter(|f| !f.synthetic_warmup) else { return };
        let Some(time) = Scale::for_frame(Axis::Time, f, self.wave_zoom) else { return };
        let Some(volts) = Scale::for_frame(Axis::Voltage, f, self.wave_zoom) else { return };
        let stats = &s.statistics[i];
        let domain = stats.gate_domain();
        let axes = Axes { pane, time, volts, channel: ch, domain };
        let a = stats.anchors.unwrap_or_default();
        // An empty slice still needs its two handles so the gate can be widened.
        let gate = stats.anchors.map(|a| a.gate_time).or_else(|| stats.aperture.map(|a| (a.first, a.last))).or_else(|| domain.map(|(t0, t1)| {
            let [from, to] = stats.gate.map(|percent| t0 + (t1 - t0) * f64::from(percent) / 100.);
            (from, to)
        }));
        let [gate_on, pp, avg, period, duty, refs, offset] = GizmoKind::ALL.map(|kind| g.visible(kind));
        if !(gate_on || pp || avg || period || duty || refs || offset) { return; }
        let pp_text = pp.then(|| stats.gizmo_reading(Metric::PeakToPeak));
        let avg_text = avg.then(|| stats.gizmo_reading(Metric::Mean));
        let period_text = period.then(|| (stats.gizmo_reading(Metric::Period), stats.gizmo_reading(Metric::Frequency)));
        let duty_text = duty.then(|| stats.gizmo_reading(Metric::Duty));
        let references = g.references[i];
        let other = g.target(ch, s.channels_on());
        let can_select = s.channels_on().into_iter().filter(|&on| on).count() > 1;
        let peer = g.other.filter(|o| Some(o.channel) == other && o.acquisition == f.hardware_frames
            && o.gate == a.gate_time && frames[o.channel.index()].as_ref().is_some_and(|b| b.received_at == o.received))
            .and_then(|o| o.edge);
        let theme = s.theme;
        let cards = CardKind::ALL.map(|kind| {
            let card = s.desk.card(kind);
            (s.desk.on && card.open).then(|| card.rect(g.card_room.of(card)))
        });
        let (drag_offset, delta) = self.offset_drag(ch).map_or((f.offset_volts, None), |(v, d)| (v, Some(d)));
        let left = pane.pos.x;
        let right = left + pane.size.x;
        let top = pane.pos.y;
        let height = pane.size.y;
        let (x1, x2) = gate.map_or((left, right), |(t0, t1)| (axes.x(t0), axes.x(t1)));
        self.gizmo_overlay.axes = Some(axes);
        cx.push_clip_rect(pane);
        self.draw_gizmo.begin_many_instances(cx);
        let mut p = Painter { cx, draw: &mut self.draw_gizmo, text: &mut self.draw_text, overlay: &mut self.gizmo_overlay,
            cards, theme, pane, pixel };
        if gate_on && gate.is_some() { p.gate(x1, x2); }
        if refs { p.references(axes, references, f.unit, a.mean_v); }
        if offset {
            let ground = top + height * (0.5 - drag_offset / (8. * f.volts_per_div));
            p.offset(ground, drag_offset, delta, f.unit);
            let ink = Ink::Lead(6).color(theme);
            let y = top + height * 0.81;
            let mut center = pane.center().x;
            let mut reading = None;
            if let Some((edge, mid)) = a.first_edge_t.zip(a.mid_v).filter(|_| other.is_none() || peer.is_some()) {
                let (u, v) = (axes.x(edge), axes.y(mid));
                let (x, y2) = match (other, peer) {
                    (Some(target), Some((t, level))) => {
                        let other_scale = frames[target.index()].as_ref().filter(|_| group & (1 << target.index()) != 0)
                            .and_then(|b| Scale::for_frame(Axis::Voltage, b, self.wave_zoom));
                        (axes.x(t), other_scale.map(|scale| top + height * scale.fraction(level)))
                    }
                    _ => (axes.x(0.), None),
                };
                center = (u + x) * 0.5;
                p.vertical(u, v, y, 1., ink, true);
                p.vertical(x, y2.unwrap_or(top), y, 1., alpha(ink, 0.76), true);
                p.bracket(u, x, y, ink);
                p.dot(u, v, ink);
                if let Some(level) = y2 { p.dot(x, level, ink); }
                reading = delay(a, peer.map(|(t, _)| t));
                if can_select {
                    p.dot(x, y, ink);
                    p.target(Handle::Delay, x, rectangle(x - 15., y - 15., 30., 30.), true);
                }
            }
            let handle = can_select.then_some((Handle::Delay, center));
            let text = fmt::from_fn(|f| {
                if can_select { f.write_str("‹  ")?; }
                match other {
                    None => write!(f, "Trig → CH{}", ch.number())?,
                    Some(b) => write!(f, "CH{} → CH{}", ch.number(), b.number())?,
                }
                match reading {
                    None => f.write_str("  ·  No edge")?,
                    Some((dt, phase)) => {
                        write!(f, "   Δt {}", Quantity::seconds(dt, 4))?;
                        if let Some(degrees) = phase { write!(f, "  ·  {degrees:.1}°")?; }
                    }
                }
                if can_select { f.write_str("  ›")?; }
                Ok(())
            });
            p.label(dvec2(center, y + 21.), text, ink, handle);
        }
        if x1 > right || x2 < left {
            p.finish();
            cx.pop_clip_rect();
            return;
        }
        if let (Some((t0, low)), Some((t1, high)), Some(value)) = (a.min_pt, a.max_pt, pp_text) {
            let ink = Ink::Warn.color(theme);
            let (y0, y1) = (axes.y(low), axes.y(high));
            let mut x = x2.min(right) - 25.;
            for card in cards.into_iter().flatten() {
                if card.intersects(rectangle(x - 7., y1, 14., y0 - y1)) && card.pos.x > x1 + 50. {
                    x = card.pos.x - 20.;
                }
            }
            let (start, end) = (x1.max(left), x2.min(right));
            x = if end - start < 20. { (start + end) * 0.5 } else { x.clamp(start + 10., end - 10.) };
            for y in [y0, y1] {
                p.horizontal(x1, x2, y, 1., alpha(ink, 0.8), true);
                p.horizontal(x - 6., x + 6., y, 2., ink, false);
            }
            p.vertical(x, y0, y1, 2., ink, false);
            p.dot(axes.x(t0), y0, ink);
            p.dot(axes.x(t1), y1, ink);
            let y = if avg || period || duty { y1 + (y0 - y1) * 0.36 } else { (y0 + y1) * 0.5 };
            p.label(dvec2(x - 68., y), format_args!("Vpp {value}"), ink, None);
        }
        if let (Some(mean), Some(value)) = (a.mean_v, avg_text) {
            let ink = Ink::Lead(1).color(theme);
            let y = axes.y(mean);
            p.horizontal(x1, x2, y, 1., ink, true);
            p.label(dvec2(x1.max(left) + 78., y - 17.), format_args!("Vavg {value}"), ink, None);
        }
        if let (Some((start, end)), Some((_, fall)), Some(mid)) = (a.period_span, a.duty_high_span, a.mid_v) {
            let (x, next, down, y) = (axes.x(start), axes.x(end), axes.x(fall), axes.y(mid));
            let timing = Ink::Lead(1).color(theme);
            let high = Ink::Lead(2).color(theme);
            if period || duty { p.horizontal(x1, x2, y, 1., alpha(timing, 0.65), true); }
            if let Some((period, frequency)) = period_text {
                let line = top + (0.16 * height).max(28.);
                for x in [x, next] { p.vertical(x, line, y, 1., alpha(timing, 0.8), true); }
                p.bracket(x, next, line, timing);
                p.label(dvec2((x + next) * 0.5, line - 19.), format_args!("T {period}  ·  {frequency}"), timing, None);
                p.dot(next, y, timing);
            }
            if let Some(duty) = duty_text {
                p.horizontal(x, down, y, 10., alpha(high, 0.20), false);
                p.bracket(x, down, y, high);
                p.label(dvec2((x + down) * 0.5, y + 23.), format_args!("Duty {duty}"), high, None);
                p.dot(down, y, high);
            }
            if period || duty { p.dot(x, y, if period { timing } else { high }); }
        }
        p.finish();
        cx.pop_clip_rect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::Snapshot;

    fn square(ch: Channel, lag: usize) -> Arc<Frame> {
        let mut f = test_waveform(17);
        f.channel = ch;
        f.channel_enabled = [true, true, false, false];
        f.timed_samples = Some(true);
        f.x_increment = 1e-6;
        f.x_origin = -200e-6;
        f.seconds_per_div = 40e-6;
        f.delay_seconds = 0.;
        f.offset_volts = 0.;
        f.samples = (0..=400).map(|i| if (i + 32 - lag) % 40 < 20 { 2. } else { -1. }).collect();
        Arc::new(f)
    }

    fn scope() -> Instrument {
        let mut state = Instrument::default();
        let a = square(Channel::Ch1, 0);
        state.accept_snapshot(Arc::new(Snapshot {
            setup: Default::default(), ethernet_ip: None, trigger: None, status: String::new(),
            active_channel: Some(a.channel), channel_enabled: Some(a.channel_enabled), frame: Some(a.clone()),
            frames: [Some(a), Some(square(Channel::Ch2, 10)), None, None],
        }));
        state.toggle_gizmos();
        state.update_gizmos();
        state
    }

    fn drag(state: &mut Instrument, handle: Handle, start: Vec2d, end: Vec2d) {
        let f = state.frame().unwrap();
        let axes = Axes { pane: rectangle(50., 100., 1000., 800.), channel: f.channel,
            time: Scale::for_frame(Axis::Time, &f, false).unwrap(), volts: Scale::for_frame(Axis::Voltage, &f, false).unwrap(),
            domain: state.statistics[0].gate_domain() };
        let line = if matches!(handle, Handle::Gate(_)) { start.x } else { start.y };
        let target = Target { handle, bounds: axes.pane, line, badge: false };
        Drag { axes, target, digit: live_id!(mouse).into(), start, other: None, moved: false }.move_to(state, end, false);
    }

    #[test]
    fn preview_adds_one_kind_and_never_mutates_pins() {
        let mut state = Instrument::default();
        state.toggle_gizmo(GizmoKind::Vpp);
        state.hover_gizmo(Some(GizmoKind::Vavg));
        assert!(state.gizmos.visible(GizmoKind::Vpp) && state.gizmos.visible(GizmoKind::Vavg));
        assert!(!state.gizmos.visible(GizmoKind::Duty) && !state.gizmos.pinned(GizmoKind::Vavg));
        state.hover_gizmo(None);
        assert!(state.gizmos.visible(GizmoKind::Vpp) && !state.gizmos.visible(GizmoKind::Vavg));
        state.toggle_gizmos();
        assert!(!state.gizmos.visible(GizmoKind::Vpp) && state.gizmos.pinned(GizmoKind::Vpp));
    }

    #[test]
    fn dragging_both_ends_remeasures_a_stopped_record_in_the_same_event() {
        let mut s = scope();
        drag(&mut s, Handle::Gate(0), dvec2(50., 500.), dvec2(250., 500.));
        drag(&mut s, Handle::Gate(1), dvec2(1050., 500.), dvec2(650., 500.));
        assert_eq!(s.statistics[0].gate, [20, 60]);
        let a = s.statistics[0].anchors.unwrap();
        assert!((a.gate_time.0 + 120e-6).abs() < 1e-16 && (a.gate_time.1 - 40e-6).abs() < 1e-16);
        assert!((a.first_edge_t.unwrap() + 112.5e-6).abs() < 1e-16);
        assert_eq!(s.statistics[0].count(), 1);
        drag(&mut s, Handle::Gate(0), dvec2(250., 500.), dvec2(920., 500.));
        assert_eq!(s.statistics[0].gate, [59, 60]);
        assert!(s.statistics[0].anchors.unwrap().period_span.is_none());
        drag(&mut s, Handle::Gate(1), dvec2(650., 500.), dvec2(45., 500.));
        assert_eq!(s.statistics[0].gate, [59, 60]);
    }

    #[test]
    fn both_references_snap_in_pixels_and_mean_tracks_the_next_record() {
        let mut s = scope();
        s.toggle_gizmo(GizmoKind::ReferenceLines);
        s.update_gizmos();
        assert_eq!(s.gizmos.references[0], [Reference::Fixed(2.), Reference::Fixed(-2.)]);
        drag(&mut s, Handle::Ref(0), dvec2(750., 300.), dvec2(750., 502.));
        drag(&mut s, Handle::Ref(1), dvec2(250., 700.), dvec2(250., 453.));
        assert_eq!(s.gizmos.references[0], [Reference::Fixed(0.), Reference::Mean]);
        let scale = Scale::for_frame(Axis::Voltage, &s.frame().unwrap(), false).unwrap();
        assert_eq!(s.gizmos.references[0][1].value(1, scale, Some(1.65)), Some(1.65));
        drag(&mut s, Handle::Ref(1), dvec2(250., 450.), dvec2(250., 625.));
        assert_eq!(s.gizmos.references[0], [Reference::Fixed(0.), Reference::Fixed(-1.25)]);
    }

    #[test]
    fn delay_drag_selects_a_coherent_second_channel_without_changing_its_gate() {
        let mut s = scope();
        s.toggle_gizmo(GizmoKind::OffsetDelay);
        let a = s.statistics[0].anchors.unwrap();
        assert_eq!(delay(a, None).unwrap().0, a.first_edge_t.unwrap());
        s.statistics[1].configure([50, 80], Metric::Mean, 4);
        drag(&mut s, Handle::Delay, dvec2(200., 700.), dvec2(248., 700.));
        let other = s.gizmos.other.unwrap();
        assert_eq!(other.channel, Channel::Ch2);
        let (dt, phase) = delay(a, Some(other.edge.unwrap().0)).unwrap();
        assert!((dt - 10e-6).abs() < 1e-16 && (phase.unwrap() - 90.).abs() < 1e-9);
        assert_eq!(s.statistics[1].gate, [50, 80]);
        let snapshot = Arc::get_mut(s.snapshot.as_mut().unwrap()).unwrap();
        let mut unrelated = square(Channel::Ch2, 10);
        Arc::get_mut(&mut unrelated).unwrap().hardware_frames += 1;
        snapshot.frames[1] = Some(unrelated);
        s.update_gizmos();
        assert!(s.gizmos.other.is_none());
    }
}
