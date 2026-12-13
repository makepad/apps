//! Zoom live waveform scales from contact separations or wheel detents. Only a local input event
//! creates a target. The display (including a mirror) follows acquisition readback.
use super::*;
use crate::capture::Control;
use makepad_widgets::event::{TouchState, TouchUpdateEvent};
use std::time::Duration;

const WRITE_PERIOD: Duration = Duration::from_millis(80);
const WHEEL_BURST: Duration = Duration::from_millis(350);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Scales {
    seconds: f64,
    volts: f64,
}

#[derive(Clone, Copy, PartialEq)]
struct Target {
    ch: Channel,
    pane: Rect,
    session: Instant,
    probe: Option<f64>,
}

impl Target {
    fn read(self, state: &Instrument) -> Option<Scales> {
        if !state.focus
            || state.touch_locked
            || state.raw.source.is_some()
            || state.history_record().is_some()
            || !state.preset(self.ch).is_wave()
        {
            return None;
        }
        let capture = state.capture.as_ref()?;
        if !capture.can_control() || capture.session_started()? != self.session {
            return None;
        }
        let s = state.snapshot.as_ref()?;
        if !s.channel_enabled?[self.ch.index()]
            || s.setup.options[self.ch.index()].probe_ratio != self.probe
        {
            return None;
        }
        let (seconds, _) = s.setup.horizontal?;
        let (volts, _, _) = s.setup.vertical[self.ch.index()]?;
        (seconds.is_finite() && seconds > 0. && volts.is_finite() && volts > 0.)
            .then_some(Scales { seconds, volts })
    }

    fn limits(self, vertical: bool) -> (f64, f64) {
        if !vertical {
            return (50e-12, 1000.);
        }
        self.probe
            .filter(|r| r.is_finite() && *r > 0.)
            .map_or((1e-12, 1e12), |r| (100e-6 * r, 10. * r))
    }

    fn step(self, value: f64, steps: i32, vertical: bool) -> f64 {
        let ratio = if vertical {
            let Some(probe) = self.probe else {
                return value;
            };
            probe
        } else {
            1.
        };
        let (lo, hi) = self.limits(vertical);
        (crate::shift_scale(value / ratio, steps) * ratio).clamp(lo, hi)
    }
}

#[derive(Clone, Copy)]
struct Pinch {
    target: Target,
    base: Scales,
    span: Vec2d,
    last: Scales,
}

impl Pinch {
    fn new(target: Target, base: Scales, a: Vec2d, b: Vec2d) -> Self {
        Self {
            target,
            base,
            span: a - b,
            last: base,
        }
    }

    /// Each axis responds to its own separation. A nearly horizontal pair cannot
    /// accidentally zoom volts when one finger jitters a few pixels vertically.
    fn scale(&self, start: f64, current: f64, vertical: bool) -> f64 {
        let initial = if vertical {
            self.base.volts
        } else {
            self.base.seconds
        };
        if start.abs() < 24. {
            return initial;
        }
        let (lo, hi) = self.target.limits(vertical);
        let wanted = (initial * start.abs() / current.abs().max(12.)).clamp(lo, hi);
        let mut result = if vertical {
            self.last.volts
        } else {
            self.last.seconds
        };
        for _ in 0..45 {
            let next = self
                .target
                .step(result, if wanted > result { 1 } else { -1 }, vertical);
            // Move past the geometric midpoint with a small hysteresis. This also
            // handles non-decimal probe ratios (the ladder is in probe-tip volts).
            if next == result || (wanted / next).ln().abs() + 0.065 >= (wanted / result).ln().abs()
            {
                break;
            }
            result = next;
        }
        result
    }

    fn update(&mut self, a: Vec2d, b: Vec2d) -> Option<Scales> {
        let span = a - b;
        let next = Scales {
            seconds: self.scale(self.span.x, span.x, false),
            volts: self.scale(self.span.y, span.y, true),
        };
        if self.last == next {
            return None;
        }
        self.last = next;
        Some(next)
    }
}

#[derive(Clone, Copy)]
struct Pending {
    target: Target,
    sent: Scales,
    wanted: Scales,
    sent_at: Option<Instant>,
    edited: Instant,
}

impl Pending {
    fn send(&mut self, now: Instant, settled: bool, mut submit: impl FnMut(Control) -> bool) {
        if self.sent == self.wanted
            || !settled
                && self
                    .sent_at
                    .is_some_and(|t| now.duration_since(t) < WRITE_PERIOD)
        {
            return;
        }
        let w = self.wanted;
        if self.sent.seconds != w.seconds && submit(Control::SecondsPerDiv(w.seconds)) {
            self.sent.seconds = w.seconds;
        }
        if let Some(probe) = self.target.probe {
            if self.sent.volts != w.volts
                && submit(Control::ChannelInputScaleStep(
                    self.target.ch,
                    w.volts / probe,
                ))
            {
                self.sent.volts = w.volts;
            }
        }
        self.sent_at = Some(now);
    }
}

#[derive(Clone, Copy)]
struct Contact {
    id: u64,
    pos: Vec2d,
    start: Option<Target>,
    on_plot: bool,
    reported: bool,
}

#[derive(Default)]
pub(super) struct Navigation {
    contacts: Vec<Contact>,
    claimed: bool,
    pinch: Option<Pinch>,
    pending: Option<Pending>,
    trackpad_horizontal: Option<bool>,
    wheel: Option<(Target, bool, Instant, f64)>,
}

impl Navigation {
    fn baseline(&self, target: Target, actual: Scales, now: Instant) -> Scales {
        self.pending
            .filter(|p| {
                p.target == target
                    && (p.wanted != p.sent || now.duration_since(p.edited) < WHEEL_BURST)
            })
            .map_or(actual, |p| p.wanted)
    }

    fn target(&mut self, t: Target, from: Scales, to: Scales, now: Instant) {
        if from == to && self.pending.is_none_or(|p| p.target != t) {
            return;
        }
        let p = self.pending.get_or_insert(Pending {
            target: t,
            sent: from,
            wanted: from,
            sent_at: None,
            edited: now,
        });
        if p.target != t {
            *p = Pending {
                target: t,
                sent: from,
                wanted: from,
                sent_at: None,
                edited: now,
            };
        }
        p.wanted = to;
        p.edited = now;
    }
}

impl DsoPlot {
    fn navigation_target(&self, cx: &mut Cx, pos: Vec2d) -> Option<(Target, Scales)> {
        let &(pane, group, first) = self
            .panes
            .iter()
            .flatten()
            .find(|(r, _, _)| r.contains(pos))?;
        let state = cx.get_global::<Instrument>();
        if !state.preset(CHANNELS[first]).is_wave() {
            return None;
        }
        let index = (0..4)
            .find(|&i| {
                group & (1 << i) != 0
                    && self.channel_targets[i].is_some_and(|t| t.hit(pos, state.overlays_visible))
            })
            .unwrap_or(first);
        let target = Target {
            ch: CHANNELS[index],
            pane,
            session: state.capture.as_ref()?.session_started()?,
            probe: state.snapshot.as_ref()?.setup.options[index].probe_ratio,
        };
        let actual = target.read(state)?;
        Some((
            target,
            self.navigation.baseline(target, actual, Instant::now()),
        ))
    }

    fn queue_zoom(&mut self, cx: &mut Cx, target: Target, base: Scales, wanted: Scales) {
        let state = cx.get_global::<Instrument>();
        if target.read(state).is_none() {
            return;
        }
        if state.selected_channel() != target.ch {
            state.focus_pane_channel(target.ch);
        }
        state.pending_plot_tap = None;
        if self.navigation.pending.is_some_and(|p| p.target != target) {
            self.flush(cx, true);
        }
        self.navigation.target(target, base, wanted, Instant::now());
        self.flush_navigation(cx);
    }

    pub(super) fn flush_navigation(&mut self, cx: &mut Cx) {
        self.flush(cx, false);
    }

    fn flush(&mut self, cx: &mut Cx, settled: bool) {
        let Some(p) = self.navigation.pending.as_mut() else {
            return;
        };
        let now = Instant::now();
        let state = cx.get_global::<Instrument>();
        if (p.sent == p.wanted && now.duration_since(p.edited) > WHEEL_BURST)
            || p.target.read(state).is_none()
            || !self
                .panes
                .iter()
                .flatten()
                .any(|(r, g, _)| *r == p.target.pane && g & (1 << p.target.ch.index()) != 0)
        {
            self.navigation.pending = None;
            return;
        }
        p.send(now, settled, |cmd| state.set(cmd).is_ok());
    }

    /// Keep contact IDs across changed-only reports as well as full Linux MT reports.
    /// After a pair releases, the remaining finger remains consumed until it lifts.
    pub(crate) fn touch_navigation(
        &mut self,
        cx: &mut Cx,
        e: &TouchUpdateEvent,
        allowed: bool,
    ) -> (bool, Option<TouchUpdateEvent>) {
        let was = self.navigation.claimed;
        for p in &e.touches {
            if p.state == TouchState::Start {
                let start = if allowed {
                    self.navigation_target(cx, p.abs).map(|(t, _)| t)
                } else {
                    None
                };
                if !self.navigation.contacts.iter().any(|c| c.id == p.uid) {
                    self.navigation.contacts.push(Contact {
                        id: p.uid,
                        pos: p.abs,
                        start,
                        on_plot: allowed
                            && self
                                .panes
                                .iter()
                                .flatten()
                                .any(|(pane, _, _)| pane.contains(p.abs)),
                        reported: false,
                    });
                }
            } else if let Some(c) = self.navigation.contacts.iter_mut().find(|c| c.id == p.uid) {
                c.pos = p.abs;
                c.reported = true;
            }
        }
        let c = &self.navigation.contacts;
        if !was && c.len() >= 2 && c.iter().filter(|c| c.on_plot).count() >= 2 {
            self.navigation.claimed = true;
            let a = c[0];
            let b = c[1];
            // Contacts spanning different panes do not move either pane.
            if let Some(t) = a
                .start
                .filter(|t| b.start.is_some_and(|b| b.pane == t.pane))
            {
                if let Some(base) = t.read(cx.get_global::<Instrument>()) {
                    let base = self.navigation.baseline(t, base, Instant::now());
                    self.navigation.pinch = Some(Pinch::new(t, base, a.pos, b.pos));
                }
            }
            for c in &mut self.navigation.contacts {
                c.reported = false;
            }
            self.cancel_plot_gesture(cx);
            cx.get_global::<Instrument>().pending_plot_tap = None;
        }
        let consumed = self.navigation.claimed;
        if self.navigation.contacts.len() != 2
            || e.touches.iter().any(|p| p.state == TouchState::Cancel)
        {
            self.navigation.pinch = None;
        }
        // Native protocol-B reports include both contacts, including a stable finger.
        // A changed-only source can deliver the two positions in adjacent reports.
        // Pair those reports before measuring separation so translation sends no transient zoom.
        let terminal = e.touches.iter().any(|p| p.state == TouchState::Stop);
        if let Some(mut pinch) = self.navigation.pinch {
            let c = &self.navigation.contacts;
            if terminal || c.iter().all(|c| c.reported) {
                if let Some(wanted) = pinch.update(c[0].pos, c[1].pos) {
                    self.queue_zoom(cx, pinch.target, pinch.base, wanted);
                }
                for c in &mut self.navigation.contacts {
                    c.reported = false;
                }
            }
            self.navigation.pinch = Some(pinch);
        }
        let cancel = if consumed && !was {
            let mut cancel = e.clone();
            if let Some(template) = e.touches.first() {
                for c in &self.navigation.contacts {
                    if !cancel.touches.iter().any(|p| p.uid == c.id) {
                        let mut p = template.clone();
                        p.uid = c.id;
                        p.abs = c.pos;
                        cancel.touches.push(p);
                    }
                }
            }
            for p in &mut cancel.touches {
                p.state = TouchState::Cancel;
            }
            Some(cancel)
        } else {
            None
        };
        self.navigation.contacts.retain(|c| {
            !e.touches
                .iter()
                .any(|p| p.uid == c.id && matches!(p.state, TouchState::Stop | TouchState::Cancel))
        });
        if self.navigation.contacts.len() != 2 && self.navigation.pinch.take().is_some() {
            self.flush(cx, true);
        }
        if self.navigation.contacts.is_empty() {
            self.navigation.claimed = false;
        }
        (consumed, cancel)
    }

    pub(crate) fn navigate_scroll(&mut self, cx: &mut Cx, e: &ScrollEvent, accept: bool) {
        // Preserve the sideways trackpad preset swipe. Lock direction before
        // handling deltas, so a diagonal gesture cannot both swipe and zoom.
        if !e.is_mouse && e.phase != ScrollPhase::None {
            match e.phase {
                ScrollPhase::Began => {
                    self.navigation.trackpad_horizontal = None;
                    self.navigation.wheel = None;
                    self.scroll_swipe(cx, e, accept);
                    return;
                }
                ScrollPhase::Changed if accept && (e.scroll.x != 0. || e.scroll.y != 0.) => {
                    let horizontal = *self
                        .navigation
                        .trackpad_horizontal
                        .get_or_insert(!e.modifiers.shift && e.scroll.x.abs() > e.scroll.y.abs());
                    if horizontal {
                        self.scroll_swipe(cx, e, accept);
                        return;
                    }
                    if self.swipe.is_some_and(|s| s.digit.is_none()) {
                        self.cancel_plot_gesture(cx);
                    }
                }
                ScrollPhase::Ended => {
                    self.scroll_swipe(cx, e, accept);
                    self.navigation.trackpad_horizontal = None;
                    return;
                }
                _ => return,
            }
        }
        if !accept || e.handled_y.get() || e.handled_x.get() {
            return;
        }
        let Some((t, base)) = self.navigation_target(cx, e.abs) else {
            return;
        };
        let vertical = e.modifiers.shift;
        let delta = if vertical && e.scroll.x.abs() > e.scroll.y.abs() {
            e.scroll.x
        } else {
            e.scroll.y
        };
        if delta == 0. || !delta.is_finite() {
            return;
        }
        let now = Instant::now();
        let rem = self
            .navigation
            .wheel
            .filter(|(last, v, when, _)| {
                *last == t && *v == vertical && now.duration_since(*when) < WHEEL_BURST
            })
            .map_or(0., |v| v.3);
        let step = if e.is_mouse { 32. } else { 48. };
        let units = if e.is_mouse && delta.abs() < 2.0 {
            delta.signum()
        } else {
            delta / step
        };
        let sum = rem + units;
        let detents = sum.trunc();
        self.navigation.wheel = Some((t, vertical, now, sum - detents));
        e.handled_y.set(true);
        e.handled_x.set(true);
        if detents == 0. {
            return;
        }
        let mut seconds = base.seconds;
        let mut volts = base.volts;
        let scale = if vertical { &mut volts } else { &mut seconds };
        *scale = t.step(*scale, detents.clamp(-6., 6.) as i32, vertical);
        let wanted = Scales { seconds, volts };
        if wanted != base {
            self.queue_zoom(cx, t, base, wanted);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calibration() -> (Target, Scales) {
        (
            Target {
                ch: Channel::Ch2,
                pane: Rect {
                    pos: dvec2(50., 70.),
                    size: dvec2(1000., 400.),
                },
                session: Instant::now(),
                probe: Some(1.),
            },
            Scales {
                seconds: 2e-6,
                volts: 0.5,
            },
        )
    }
    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-12, "{a} vs {b}");
    }

    #[test]
    fn pinch_changes_only_the_axis_whose_separation_changes() {
        let (t, a) = calibration();
        let center = dvec2(750., 170.);
        let mut p = Pinch::new(t, a, center - dvec2(50., 0.), center + dvec2(50., 0.));
        let z = p
            .update(center - dvec2(100., 2.), center + dvec2(100., 2.))
            .unwrap();
        near(z.seconds, 1e-6);
        near(z.volts, a.volts);
        let mut p = Pinch::new(t, a, center - dvec2(0., 40.), center + dvec2(0., 40.));
        let z = p
            .update(center - dvec2(1., 100.), center + dvec2(1., 100.))
            .unwrap();
        near(z.seconds, a.seconds);
        near(z.volts, 0.2);
    }

    #[test]
    fn parallel_translation_never_requests_a_zoom_even_after_zooming() {
        let (t, a) = calibration();
        let left = dvec2(200., 75.);
        let right = dvec2(400., 175.);
        let mut p = Pinch::new(t, a, left, right);
        let delta = dvec2(105., 78.);
        assert!(p.update(left + delta, right + delta).is_none());
        let right = right + dvec2(200., 130.);
        let z = p.update(left, right).unwrap();
        near(z.seconds, 1e-6);
        near(z.volts, 0.2);
        assert!(p.update(left + delta, right + delta).is_none());
    }

    #[test]
    fn limits_and_steps_are_in_probe_tip_units() {
        let (mut t, _) = calibration();
        t.probe = Some(3.);
        near(t.step(0.6, 1, true), 1.5);
        near(t.step(0.6, -1, true), 0.3);
        near(t.step(30., 1, true), 30.);
        near(t.step(0.0003, -1, true), 0.0003);
        near(t.step(50e-12, -1, false), 50e-12);
        near(t.step(1000., 1, false), 1000.);
    }

    #[test]
    fn latest_moves_coalesce_and_release_flushes_final_calibration() {
        let (t, a) = calibration();
        let now = Instant::now();
        let mut nav = Navigation::default();
        let mut writes = Vec::new();
        for i in 1..=1000 {
            let z = Scales {
                seconds: a.seconds + (i as f64) * 1e-8,
                ..a
            };
            nav.target(t, a, z, now);
            nav.pending.as_mut().unwrap().send(now, false, |c| {
                writes.push(c);
                true
            });
        }
        assert_eq!(writes.len(), 1);
        nav.pending.as_mut().unwrap().send(now, true, |c| {
            writes.push(c);
            true
        });
        assert_eq!(writes.len(), 2);
        assert!(matches!(writes[1],Control::SecondsPerDiv(d) if (d-a.seconds-1e-5).abs()<1e-12));
    }

    #[test]
    fn vertical_zoom_uses_only_the_probe_corrected_input_step_and_retries_a_busy_submission() {
        let (mut t, a) = calibration();
        t.probe = Some(10.);
        let now = Instant::now();
        let mut nav = Navigation::default();
        nav.target(t, a, Scales { volts: 0.2, ..a }, now);
        let p = nav.pending.as_mut().unwrap();
        let mut writes = Vec::new();
        p.send(now, false, |c| {
            writes.push(c);
            false
        });
        p.send(now + WRITE_PERIOD, false, |c| {
            writes.push(c);
            true
        });
        assert_eq!(
            writes,
            vec![Control::ChannelInputScaleStep(Channel::Ch2, 0.02); 2]
        );
        assert_eq!(p.sent, p.wanted);
    }
}
