use crate::{
    trigger_family::{Condition, Family, Setting, Settings},
    *,
};

const FAMILIES: [(&[LiveId], Family); 12] = [
    (ids!(family_edge), Family::Edge),
    (ids!(family_pulse), Family::Pulse),
    (ids!(family_runt), Family::Runt),
    (ids!(family_timeout), Family::Timeout),
    (ids!(family_slope), Family::Slope),
    (ids!(family_window), Family::Window),
    (ids!(family_video), Family::Video),
    (ids!(family_nth), Family::NthEdge),
    (ids!(family_pattern), Family::Pattern),
    (ids!(family_duration), Family::Duration),
    (ids!(family_delay), Family::Delay),
    (ids!(family_setup_hold), Family::SetupHold),
];

const COUPLING_KEYS: [&[LiveId]; 4] =
    [ids!(path_dc), ids!(path_ac), ids!(path_lfr), ids!(path_hfr)];
impl App {
    pub(super) fn show_trigger_family(&self, cx: &mut Cx, settings: Settings) {
        let instrument = cx.get_global::<Instrument>();
        let path = instrument
            .snapshot
            .as_ref()
            .map_or_else(Default::default, |s| s.setup.trigger_path);
        let open = instrument.trigger_path_open;
        let qual = path.qualifier;
        let paged = !self.panel.widget(cx, ids!(trigger_links)).is_empty();
        let page = self.trigger_page;
        let root = !open && page == TriggerPage::Main;
        let title = if open { "Signal path" } else { match page {
            TriggerPage::Main => "Trigger", TriggerPage::Families => "Trigger family", TriggerPage::Conditions => "Trigger conditions",
        }};
        self.panel.widget(cx, ids!(trigger_page_title)).set_text(cx, title);
        self.panel.widget(cx, ids!(trigger_page_back)).set_visible(cx, !root);
        self.panel.widget(cx, ids!(trigger_links)).set_visible(cx, root);
        self.panel.widget(cx, ids!(qualifiers_open)).set_visible(cx, settings.family.is_some_and(|f| f != Family::Edge));
        self.panel.widget(cx, ids!(trigger_sweep_page)).set_visible(cx, root);
        self.panel.widget(cx, ids!(trigger_conditions)).set_visible(cx, !open && page == TriggerPage::Conditions);
        self.panel.widget(cx, ids!(path_open)).set_text(cx, if paged { "Signal path" } else if open { "‹  Trigger controls" } else { "Signal path   ›" });
        self.panel
            .widget(cx, ids!(family_main))
            .set_visible(cx, !open);
        self.panel
            .widget(cx, ids!(path_controls))
            .set_visible(cx, open);
        let family = settings.family;
        self.show_multi_trigger(cx, family, qual);
        if open {
            let edge = family == Some(Family::Edge);
            self.panel
                .widget(cx, ids!(path_couplings))
                .set_visible(cx, edge);
            for (k, c) in COUPLING_KEYS
                .into_iter()
                .zip(crate::trigger_path::Coupling::ALL)
            {
                highlight_button(cx, &self.panel, k, path.coupling == Some(c));
            }
            self.panel.widget(cx, ids!(path_noise)).set_text(
                cx,
                match path.noise {
                    Some(true) => "Noise rejection    On",
                    Some(false) => "Noise rejection    Off",
                    None => "Noise rejection    —",
                },
            );
            self.panel.widget(cx, ids!(path_holdoff)).set_text(
                cx,
                &path.holdoff.map_or_else(
                    || "—".into(),
                    |t| if t == 0. { "Off".into() } else { seconds(t, 4) },
                ),
            );
            let note = if path == Default::default() {
                "Waiting for instrument path readback".into()
            } else if !edge {
                "Trigger coupling is available in Edge mode".into()
            } else {
                format!(
                    "Edge coupling   {}",
                    path.coupling.map_or("—", |c| c.label())
                )
            };
            self.panel.widget(cx, ids!(path_status)).set_text(cx, &note);
        }
        self.panel.widget(cx, ids!(family_open)).set_text(
            cx,
            &format!("Family   {}{}", family.map_or("—", Family::name), if paged { "" } else { "   ›" }),
        );
        self.panel
            .widget(cx, ids!(family_grid))
            .set_visible(cx, page == TriggerPage::Families);
        if self.trigger_page == TriggerPage::Families {
            for (id, mode) in FAMILIES {
                highlight_button(cx, &self.panel, id, family == Some(mode));
            }
        }
        use crate::trigger_qualifier::{sync_label, Values};
        self.panel
            .widget(cx, ids!(window_choices))
            .set_visible(cx, family == Some(Family::Window));
        self.panel
            .widget(cx, ids!(nth_qualifier))
            .set_visible(cx, family == Some(Family::NthEdge));
        self.panel
            .widget(cx, ids!(video_qualifier))
            .set_visible(cx, family == Some(Family::Video));
        let mode = if let Values::Window(v) = qual {
            v
        } else {
            "—"
        };
        self.panel
            .widget(cx, ids!(window_qualifier))
            .set_text(cx, &format!("Window   {mode}"));
        if family == Some(Family::NthEdge) {
            let (n, t) = if let Values::Nth(n, t) = qual {
                (n.to_string(), seconds(t, 4))
            } else {
                ("—".into(), "—".into())
            };
            self.panel.widget(cx, ids!(nth_count)).set_text(cx, &n);
            self.panel.widget(cx, ids!(nth_idle)).set_text(cx, &t);
        }
        if family == Some(Family::Video) {
            let (standard, sync, line) = if let Values::Video(a, b, n) = qual {
                (a.to_uppercase(), sync_label(b), n.to_string())
            } else {
                ("—".into(), "—", "—".into())
            };
            self.panel
                .widget(cx, ids!(video_standard))
                .set_text(cx, &format!("Standard   {standard}"));
            self.panel.widget(cx, ids!(video_sync)).set_text(cx, sync);
            self.panel
                .widget(cx, ids!(video_line_row))
                .set_visible(cx, sync == "Selected line");
            self.panel.widget(cx, ids!(video_line)).set_text(cx, &line);
        }
        let rails = family == Some(Family::Window) && self.window_rails_open;
        self.panel.widget(cx, ids!(window_rails)).set_text(
            cx,
            if rails {
                "‹  Window controls"
            } else {
                "Voltage thresholds   ›"
            },
        );
        let condition = !(family == Some(Family::Delay) && self.trigger_secondary_open)
            && !rails
            && (family.is_some_and(Family::has_condition)
                || family == Some(Family::Window) && mode == "Inside");
        let timed = condition && settings.condition.is_some_and(|c| c != Condition::Off)
            || family == Some(Family::Timeout);
        self.panel
            .widget(cx, ids!(family_condition_row))
            .set_visible(cx, condition);
        self.panel
            .widget(cx, ids!(family_polarity))
            .set_visible(cx, matches!(family, Some(Family::Pulse | Family::Runt)));
        self.panel
            .widget(cx, ids!(family_time_row))
            .set_visible(cx, timed);
        self.panel.widget(cx, ids!(family_upper_row)).set_visible(
            cx,
            timed
                && family != Some(Family::Timeout)
                && matches!(
                    settings.condition,
                    Some(Condition::Inside | Condition::Outside)
                ),
        );
        self.panel.widget(cx, ids!(family_thresholds)).set_visible(
            cx,
            matches!(family, Some(Family::Runt | Family::Slope)) || rails,
        );
        for (id, text) in [
            (
                ids!(family_condition),
                settings.condition.map_or("—", Condition::label).to_owned(),
            ),
            (
                ids!(family_polarity),
                settings
                    .positive
                    .map_or("—", |p| {
                        if p {
                            "Positive pulse"
                        } else {
                            "Negative pulse"
                        }
                    })
                    .to_owned(),
            ),
            (
                ids!(family_time),
                settings.time.map_or_else(|| "—".into(), |n| seconds(n, 4)),
            ),
            (
                ids!(family_upper),
                settings
                    .upper_time
                    .map_or_else(|| "—".into(), |n| seconds(n, 4)),
            ),
            (
                ids!(family_low),
                settings.low.map_or_else(|| "—".into(), |n| volts(n, 4)),
            ),
            (
                ids!(family_high),
                settings.high.map_or_else(|| "—".into(), |n| volts(n, 4)),
            ),
        ] {
            self.panel.widget(cx, id).set_text(cx, &text);
        }
    }
    pub(super) fn handle_trigger_family(&mut self, cx: &mut Cx, actions: &Actions) {
        if !cx.get_global::<Instrument>().trigger_menu {
            return;
        }
        let panel = self.panel.clone();
        let clicked = |cx: &mut Cx, id: &[LiveId]| panel.button(cx, id).clicked(actions);
        if clicked(cx, ids!(trigger_page_back)) {
            self.open_trigger_page(cx, TriggerPage::Main);
        } else if clicked(cx, ids!(qualifiers_open)) {
            self.open_trigger_page(cx, TriggerPage::Conditions);
        } else if clicked(cx, ids!(path_open)) {
            let show_path = !cx.get_global::<Instrument>().trigger_path_open;
            self.open_trigger_page(cx, TriggerPage::Main);
            cx.get_global::<Instrument>().trigger_path_open = show_path;
        }
        if clicked(cx, ids!(window_rails)) {
            self.window_rails_open = !self.window_rails_open;
            cx.get_global::<Instrument>().dirty = true;
        }
        if clicked(cx, ids!(family_open)) {
            let next = if self.trigger_page == TriggerPage::Families { TriggerPage::Main } else { TriggerPage::Families };
            self.open_trigger_page(cx, next);
        }
        let Some(snapshot) = cx.get_global::<Instrument>().snapshot.clone() else {
            return;
        };
        let s = snapshot.setup.trigger_family;
        let mut setting = self
            .change_multi_trigger(cx, actions, s.family, &snapshot)
            .map(Setting::Qualifier);
        if cx.get_global::<Instrument>().trigger_path_open {
            let p = snapshot.setup.trigger_path;
            if s.family == Some(Family::Edge) && p.coupling.is_some() {
                for (key, kind) in COUPLING_KEYS
                    .into_iter()
                    .zip(crate::trigger_path::Coupling::ALL)
                {
                    if clicked(cx, key) && p.coupling != Some(kind) {
                        setting = Some(Setting::Coupling(kind));
                    }
                }
            }
            if clicked(cx, ids!(path_noise)) {
                setting = p.noise.map(|n| Setting::Noise(!n));
            }
            if let Some(t) = p.holdoff {
                if clicked(cx, ids!(path_off)) {
                    setting = Some(Setting::Holdoff(0.));
                }
                if clicked(cx, ids!(path_more)) {
                    setting = Some(Setting::Holdoff(if t < 1e-7 {
                        1e-7
                    } else {
                        step_125(t, true).min(10.)
                    }));
                }
                if clicked(cx, ids!(path_less)) {
                    setting = Some(Setting::Holdoff(if t <= 1e-7 {
                        0.
                    } else {
                        step_125(t, false)
                    }));
                }
            }
        }
        use crate::trigger_qualifier::{self as q, Change, Values};
        let target = match (s.family, snapshot.setup.trigger_path.qualifier) {
            (Some(Family::Window), Values::Window(mode)) if clicked(cx, ids!(window_qualifier)) => {
                Some(Change::Window(q::next(&q::WINDOWS, mode)))
            }
            (Some(Family::NthEdge), Values::Nth(n, _)) if clicked(cx, ids!(nth_more)) => {
                Some(Change::Nth(n.saturating_add(1)))
            }
            (Some(Family::NthEdge), Values::Nth(n, _)) if clicked(cx, ids!(nth_less)) => {
                Some(Change::Nth(n.saturating_sub(1).max(1)))
            }
            (Some(Family::NthEdge), Values::Nth(_, t)) if clicked(cx, ids!(nth_idle_less)) => {
                Some(Change::Idle(step_125(t.max(1e-12), false)))
            }
            (Some(Family::NthEdge), Values::Nth(_, t)) if clicked(cx, ids!(nth_idle_more)) => {
                Some(Change::Idle(step_125(t.max(1e-12), true)))
            }
            (Some(Family::Video), Values::Video(s, _, _)) if clicked(cx, ids!(video_standard)) => {
                Some(Change::Standard(q::next(&q::STANDARDS, s)))
            }
            (Some(Family::Video), Values::Video(_, s, _)) if clicked(cx, ids!(video_sync)) => {
                Some(Change::Sync(q::next(&q::SYNCS, s)))
            }
            (Some(Family::Video), Values::Video(s, "Line", n)) if clicked(cx, ids!(video_more)) => {
                Some(Change::Line(n.saturating_add(1).min(if s == "Pal" {
                    302
                } else {
                    252
                })))
            }
            (Some(Family::Video), Values::Video(_, "Line", n)) if clicked(cx, ids!(video_less)) => {
                Some(Change::Line(n.saturating_sub(1).max(1)))
            }
            _ => None,
        };
        if let Some(v) = target {
            setting = Some(Setting::Qualifier(v));
        }
        if self.trigger_page == TriggerPage::Families {
            for (id, f) in FAMILIES {
                if clicked(cx, id) {
                    let details = !panel.widget(cx, ids!(trigger_conditions)).is_empty() && f != Family::Edge;
                    self.open_trigger_page(cx, if details { TriggerPage::Conditions } else { TriggerPage::Main });
                    cx.get_global::<Instrument>().dirty = true;
                    if s.family.is_some() && s.family != Some(f) {
                        setting = Some(Setting::Family(f));
                    }
                }
            }
        }
        if clicked(cx, ids!(family_condition)) {
            if let (Some(f), Some(c)) = (s.family, s.condition) {
                let all = &Condition::ALL[usize::from(f != Family::Runt)..];
                setting = Some(Setting::Condition(
                    all[all
                        .iter()
                        .position(|&v| v == c)
                        .map_or(0, |i| (i + 1) % all.len())],
                ));
            }
        }
        if clicked(cx, ids!(family_polarity)) {
            setting = s.positive.map(|p| Setting::Positive(!p));
        }
        for (minus, plus, value, cmd) in [
            (
                ids!(family_time_less),
                ids!(family_time_more),
                s.time,
                Setting::Time as fn(f64) -> Setting,
            ),
            (
                ids!(family_upper_less),
                ids!(family_upper_more),
                s.upper_time,
                Setting::UpperTime,
            ),
        ] {
            let up = clicked(cx, plus);
            if up || clicked(cx, minus) {
                setting = value.map(|v| cmd(step_125(v.max(1e-12), up)));
            }
        }
        let step = snapshot.trigger.and_then(|t| match t.source {
            TriggerSource::Channel(ch) => snapshot.setup.vertical[ch.index()].map(|a| a.0 / 10.),
            _ => None,
        });
        if let Some(step) = step {
            for (minus, plus, value, cmd) in [
                (
                    ids!(family_high_less),
                    ids!(family_high_more),
                    s.high,
                    Setting::High as fn(f64) -> Setting,
                ),
                (
                    ids!(family_low_less),
                    ids!(family_low_more),
                    s.low,
                    Setting::Low,
                ),
            ] {
                let up = clicked(cx, plus);
                if up || clicked(cx, minus) {
                    setting = value.map(|v| cmd(if up { v + step } else { v - step }));
                }
            }
        }
        if let Some(setting) = setting {
            if let Err(e) = cx
                .get_global::<Instrument>()
                .set(Control::TriggerSetting(setting))
            {
                self.last_error = Some((Instant::now(), e));
            }
        }
    }
}
