#![forbid(unsafe_code)]
use crate::{
    trigger_family::{Condition, Family, Setting, Settings},
    trigger_path::Coupling,
    trigger_qualifier::{self as q, Change, Values},
    *,
};

pub(super) const FAMILIES: [(LiveId, Family); 12] = [
    (id!(family_edge), Family::Edge),
    (id!(family_pulse), Family::Pulse),
    (id!(family_runt), Family::Runt),
    (id!(family_timeout), Family::Timeout),
    (id!(family_slope), Family::Slope),
    (id!(family_window), Family::Window),
    (id!(family_video), Family::Video),
    (id!(family_nth), Family::NthEdge),
    (id!(family_pattern), Family::Pattern),
    (id!(family_duration), Family::Duration),
    (id!(family_delay), Family::Delay),
    (id!(family_setup_hold), Family::SetupHold),
];
pub(super) const COUPLINGS: [(LiveId, Coupling); 4] = [
    (id!(path_dc), Coupling::Dc),
    (id!(path_ac), Coupling::Ac),
    (id!(path_lfr), Coupling::LowReject),
    (id!(path_hfr), Coupling::HighReject),
];

const NOISE: [(LiveId, bool); 2] = [(id!(noise_on), true), (id!(noise_off), false)];

impl App {
    pub(super) fn show_trigger_family(&self, cx: &mut Cx, s: Settings) {
        let path = inst(cx).snapshot.as_ref().map_or_else(Default::default, |s| s.setup.trigger_path);
        let (page, family, qual) = (self.trigger_page, s.family, path.qualifier);
        let is = |f: Family| family == Some(f);
        let conditions = family.is_some_and(|f| f != Family::Edge);
        self.show_multi_trigger(cx, family, qual);

        let ui = &mut self.panel.ui(cx);
        ui.show(id!(trigger_main), page == TriggerPage::Main)
            .show(id!(trigger_conditions), page == TriggerPage::Conditions)
            .choose_key(&FAMILIES, family)
            // Only the Edge trigger has its own coupling. The other types have conditions there.
            .show(id!(path_couplings), !conditions)
            .choose_key(&COUPLINGS, path.coupling)
            .show(id!(qualifiers_open), conditions)
            .text(id!(qualifiers_open), format_args!("{} conditions", OrDash(family.map(Family::name))))
            .choose(&NOISE, path.noise)
            .text(id!(path_holdoff), OrDash(path.holdoff.map(|t| if t == 0. { "Off".into() } else { seconds(t, 4) })));

        let mode = if let Values::Window(v) = qual { v } else { "—" };
        ui.show(id!(window_choices), is(Family::Window))
            .text(id!(window_qualifier), format_args!("Window   {mode}"))
            .show(id!(nth_qualifier), is(Family::NthEdge))
            .show(id!(video_qualifier), is(Family::Video));
        if is(Family::NthEdge) {
            let nth = if let Values::Nth(n, t) = qual { Some((n, t)) } else { None };
            ui.text(id!(nth_count), OrDash(nth.map(|v| v.0))).text(id!(nth_idle), OrDash(nth.map(|v| seconds(v.1, 4))));
        }
        if is(Family::Video) {
            let video = if let Values::Video(a, b, n) = qual { Some((a, b, n)) } else { None };
            ui.text(id!(video_standard), format_args!("Standard   {}", OrDash(video.map(|v| v.0.to_uppercase()))))
                .text(id!(video_sync), OrDash(video.map(|v| q::sync_label(v.1))))
                .show(id!(video_line_row), video.is_some_and(|v| v.1 == "Line"))
                .text(id!(video_line), OrDash(video.map(|v| v.2)));
        }

        let condition = family.is_some_and(Family::has_condition) || is(Family::Window) && mode == "Inside";
        let timed = condition && s.condition.is_some_and(|c| c != Condition::Off) || is(Family::Timeout);
        let range = matches!(s.condition, Some(Condition::Inside | Condition::Outside));
        ui.show(id!(family_condition_row), condition)
            .show(id!(family_polarity), is(Family::Pulse) || is(Family::Runt))
            .show(id!(family_time_row), timed)
            .show(id!(family_upper_row), timed && !is(Family::Timeout) && range)
            .show(id!(family_thresholds), is(Family::Runt) || is(Family::Slope) || is(Family::Window))
            .text(id!(family_condition), OrDash(s.condition.map(Condition::label)))
            .text(id!(family_polarity), OrDash(s.positive.map(|p| if p { "Positive pulse" } else { "Negative pulse" })))
            .text(id!(family_time), OrDash(s.time.map(|n| seconds(n, 4))))
            .text(id!(family_upper), OrDash(s.upper_time.map(|n| seconds(n, 4))))
            .text(id!(family_low), OrDash(s.low.map(|n| volts(n, 4))))
            .text(id!(family_high), OrDash(s.high.map(|n| volts(n, 4))));
    }

    pub(super) fn handle_trigger_family(&mut self, cx: &mut Cx, actions: &Actions) {
        if !inst(cx).trigger_menu {
            return;
        }
        for id in self.panel.clicks(cx, actions) {
            if let Some(setting) = self.trigger_click(cx, id) {
                let sent = inst(cx).set(Control::TriggerSetting(setting));
                self.report(sent);
            }
        }
    }

    /// Opens the conditions, or gives the setting it asks for.
    fn trigger_click(&mut self, cx: &mut Cx, id: LiveId) -> Option<Setting> {
        if id == id!(qualifiers_open) { self.open_trigger_page(cx, TriggerPage::Conditions); }
        let snapshot = inst(cx).snapshot.clone()?;
        let (s, p) = (snapshot.setup.trigger_family, snapshot.setup.trigger_path);
        if let Some(f) = choice_of(&FAMILIES, id) {
            return (s.family? != f).then_some(Setting::Family(f));
        }
        if let Some(c) = choice_of(&COUPLINGS, id) {
            return (s.family? == Family::Edge && p.coupling? != c).then_some(Setting::Coupling(c));
        }
        if let Some(on) = choice_of(&NOISE, id) {
            return (p.noise? != on).then_some(Setting::Noise(on));
        }
        // A tenth of the source channel's scale.
        let rail = || match snapshot.trigger?.source {
            TriggerSource::Channel(ch) => snapshot.setup.vertical[ch.index()].map(|a| a.0 / 10.),
            _ => None,
        };
        let time = |t: Option<f64>, up| Some(step_125(t?.max(1e-12), up));
        Some(match id {
            id!(path_off) => Setting::Holdoff(p.holdoff.map(|_| 0.)?),
            id!(path_more) => Setting::Holdoff(if p.holdoff? < 1e-7 { 1e-7 } else { step_125(p.holdoff?, true).min(10.) }),
            id!(path_less) => Setting::Holdoff(if p.holdoff? <= 1e-7 { 0. } else { step_125(p.holdoff?, false) }),
            id!(family_condition) => Setting::Condition(cycle(&Condition::ALL[usize::from(s.family? != Family::Runt)..], s.condition?)),
            id!(family_polarity) => Setting::Positive(!s.positive?),
            id!(family_time_less) => Setting::Time(time(s.time, false)?),
            id!(family_time_more) => Setting::Time(time(s.time, true)?),
            id!(family_upper_less) => Setting::UpperTime(time(s.upper_time, false)?),
            id!(family_upper_more) => Setting::UpperTime(time(s.upper_time, true)?),
            id!(family_high_less) => Setting::High(s.high? - rail()?),
            id!(family_high_more) => Setting::High(s.high? + rail()?),
            id!(family_low_less) => Setting::Low(s.low? - rail()?),
            id!(family_low_more) => Setting::Low(s.low? + rail()?),
            _ => Setting::Qualifier(match (s.family?, p.qualifier, id) {
                (Family::Window, Values::Window(m), id!(window_qualifier)) => Change::Window(q::next(&q::WINDOWS, m)),
                (Family::NthEdge, Values::Nth(n, _), id!(nth_more)) => Change::Nth(n.saturating_add(1)),
                (Family::NthEdge, Values::Nth(n, _), id!(nth_less)) => Change::Nth(n.saturating_sub(1).max(1)),
                (Family::NthEdge, Values::Nth(_, t), id!(nth_idle_less)) => Change::Idle(time(Some(t), false)?),
                (Family::NthEdge, Values::Nth(_, t), id!(nth_idle_more)) => Change::Idle(time(Some(t), true)?),
                (Family::Video, Values::Video(s, _, _), id!(video_standard)) => Change::Standard(q::next(&q::STANDARDS, s)),
                (Family::Video, Values::Video(_, s, _), id!(video_sync)) => Change::Sync(q::next(&q::SYNCS, s)),
                (Family::Video, Values::Video(s, "Line", n), id!(video_more)) => Change::Line(n.saturating_add(1).min(if s == "Pal" { 302 } else { 252 })),
                (Family::Video, Values::Video(_, "Line", n), id!(video_less)) => Change::Line(n.saturating_sub(1).max(1)),
                (f, ..) => self.multi_trigger_click(cx, id, f, &snapshot)?,
            }),
        })
    }
}
