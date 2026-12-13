use crate::{capture::Channel, gated_measurement::Metric, *};

impl Instrument {
    pub fn start_statistics(&mut self, ch: Channel) {
        if !self.statistics[ch.index()].watching {
            self.statistics[ch.index()].watching = true;
            self.refresh_statistics(ch);
        }
    }
    pub fn refresh_statistics(&mut self, ch: Channel) {
        let session = self.capture.as_ref().and_then(Capture::session_started);
        let frames = self.channel_frames();
        let options = self
            .snapshot
            .as_ref()
            .map(|s| s.setup.options[ch.index()])
            .unwrap_or_default();
        self.statistics[ch.index()].observe(frames[ch.index()].as_deref(), options, session);
        self.dirty = true;
    }
}

const TABLE_ROWS: [&[LiveId]; 8] = [
    ids!(stats_vmean),
    ids!(stats_vrms),
    ids!(stats_vmin),
    ids!(stats_vmax),
    ids!(stats_vpp),
    ids!(stats_freq),
    ids!(stats_period),
    ids!(stats_duty),
];
fn display_unit(metric: Metric, peak: f64) -> (f64, &'static str) {
    let units: &[(f64, &str)] = match metric {
        Metric::Frequency => &[
            (1e9, "GHz"),
            (1e6, "MHz"),
            (1e3, "kHz"),
            (1., "Hz"),
            (1e-3, "mHz"),
        ],
        Metric::Period => &[
            (1., "s"),
            (1e-3, "ms"),
            (1e-6, "µs"),
            (1e-9, "ns"),
            (1e-12, "ps"),
        ],
        Metric::Duty => return (1., "%"),
        _ => &[
            (1e3, "kV"),
            (1., "V"),
            (1e-3, "mV"),
            (1e-6, "µV"),
            (1e-9, "nV"),
        ],
    };
    if peak == 0. {
        return (1., metric.unit());
    }
    units
        .iter()
        .copied()
        .find(|(scale, _)| peak >= *scale)
        .unwrap_or(*units.last().unwrap())
}
fn cell_text(value: Option<f64>, scale: f64) -> String {
    let Some(v) = value.map(|v| v / scale) else {
        return "—".into();
    };
    if v == 0. {
        return "0".into();
    }
    if v.abs() < 0.001 || v.abs() >= 1e4 {
        return format!("{v:.1e}");
    }
    let digits = if v.abs() >= 100. {
        1
    } else if v.abs() >= 10. {
        2
    } else {
        3
    };
    format!("{v:.digits$}")
}
fn availability(state: &Instrument, ch: Channel) -> Option<&'static str> {
    if state
        .snapshot
        .as_ref()
        .and_then(|s| s.channel_enabled)
        .is_some_and(|on| !on[ch.index()])
    {
        Some("Input off")
    } else if state.channel_frames()[ch.index()].is_none() {
        Some("Waiting for waveform")
    } else {
        None
    }
}
impl App {
    pub fn handle_statistics_copy_event(&self, cx: &mut Cx, event: &Event) -> bool {
        let copying = matches!(event, Event::TextCopy(_))
            || matches!(event,Event::KeyDown(k) if
            k.key_code==KeyCode::KeyC && (k.modifiers.logo || k.modifiers.control) && !k.modifiers.alt && !k.modifiers.shift);
        if !copying || self.channel_page != ChannelPage::Statistics || self.settings_logic || self.settings_system {
            return false;
        }
        let Some(state) = cx.get_global_ref::<Instrument>() else {
            return false;
        };
        if state.focus || state.trigger_menu || state.confirm_default || state.touch_locked {
            return false;
        }
        let ch = if self.has_channel_tabs {
            self.settings_channel.unwrap_or(Channel::Ch1)
        } else {
            state.selected_channel()
        };
        let text = state.statistics[ch.index()].tsv(ch.number(), availability(state, ch));
        if let Event::TextCopy(e) = event {
            *e.response.borrow_mut() = Some(text);
        } else {
            cx.copy_to_clipboard(&text);
        }
        true
    }
    pub fn handle_statistics(&mut self, cx: &mut Cx, actions: &Actions, ch: Channel) {
        let panel = self.panel.clone();
        let clicked = |cx: &mut Cx, id: &[LiveId]| panel.button(cx, id).clicked(actions);
        let open = clicked(cx, ids!(stats_open));
        if open || clicked(cx, ids!(stats_back)) {
            self.open_channel_page(cx, if open { ChannelPage::Statistics } else { ChannelPage::Measurements });
        }
        if self.channel_page != ChannelPage::Statistics {
            return;
        }
        if clicked(cx, ids!(stats_copy)) {
            let state = cx.get_global::<Instrument>();
            let text = state.statistics[ch.index()].tsv(ch.number(), availability(state, ch));
            cx.copy_to_clipboard(&text);
            return;
        }
        let window = clicked(cx, ids!(stats_window));
        let reset = clicked(cx, ids!(stats_reset));
        let start = (clicked(cx, ids!(stats_start_more)) as i16
            - clicked(cx, ids!(stats_start_less)) as i16)
            * 10;
        let end = (clicked(cx, ids!(stats_end_more)) as i16
            - clicked(cx, ids!(stats_end_less)) as i16)
            * 10;
        if !(window || reset || start != 0 || end != 0) {
            return;
        }
        let state = cx.get_global::<Instrument>();
        let s = &mut state.statistics[ch.index()];
        if reset {
            s.clear();
        } else {
            let [lo, hi] = s.gate.map(i16::from);
            let gate = [
                (lo + start).clamp(0, hi - 1) as u8,
                (hi + end).clamp(lo + 1, 100) as u8,
            ];
            let window = if window {
                match s.window {
                    1..=15 => 16,
                    16..=63 => 64,
                    64..=255 => 256,
                    _ => 4,
                }
            } else {
                s.window
            };
            s.configure(gate, s.metric, window);
        }
        state.refresh_statistics(ch);
    }
    pub fn show_statistics(&self, cx: &mut Cx, ch: Channel, enabled: bool, fresh: bool) {
        let state = cx.get_global::<Instrument>();
        let s = &state.statistics[ch.index()];
        let confirmed_off = !enabled
            && state
                .snapshot
                .as_ref()
                .and_then(|v| v.channel_enabled)
                .is_some_and(|mask| !mask[ch.index()]);
        let unavailable = if confirmed_off {
            Some("Input off")
        } else if !fresh {
            Some("Waiting for waveform")
        } else {
            None
        };
        let mut cells = Vec::with_capacity(TABLE_ROWS.len());
        let mut missing = Vec::new();
        for (metric, id) in Metric::TABLE_ORDER.into_iter().zip(TABLE_ROWS) {
            let row = s.row(metric);
            let summary = row.summary.filter(|_| unavailable.is_none());
            let values = [
                row.current.ok().filter(|_| unavailable.is_none()),
                summary.map(|x| x.min),
                summary.map(|x| x.max),
                summary.map(|x| x.mean),
                summary.map(|x| x.deviation),
            ];
            let peak = values
                .iter()
                .flatten()
                .fold(0.0_f64, |max, v| max.max(v.abs()));
            let (scale, unit) = display_unit(metric, peak);
            let count = if unavailable.is_none() { row.count } else { 0 };
            cells.push((
                id,
                metric.label(),
                unit,
                values.map(|v| cell_text(v, scale)),
                count.to_string(),
            ));
            if let Some(reason) = unavailable.or(row.current.err()) {
                if !missing.contains(&reason) {
                    missing.push(reason);
                }
            }
        }
        let gate = format!("Gate   {}–{}%", s.gate[0], s.gate[1]);
        let window = format!("Window   {} acquisitions", s.window);
        let provenance = s
            .aperture
            .filter(|_| unavailable.is_none())
            .map(|a| {
                format!(
                    "{}   ·   {} to {}   ·   {} samples",
                    if a.source == "timed_raw" {
                        "RAW page"
                    } else {
                        "Timed display"
                    },
                    seconds(a.first, 3),
                    seconds(a.last, 3),
                    a.points
                )
            })
            .unwrap_or_default();
        let missing = missing.join(" · ");
        for (id, name, unit, values, count) in cells {
            let r = self.panel.widget(cx, id);
            for (cell, value) in [
                (ids!(cell_name), name),
                (ids!(cell_unit), unit),
                (ids!(cell_current), values[0].as_str()),
                (ids!(cell_min), &values[1]),
                (ids!(cell_max), &values[2]),
                (ids!(cell_mean), &values[3]),
                (ids!(cell_sd), &values[4]),
                (ids!(cell_count), count.as_str()),
            ] {
                r.widget(cx, cell).set_text(cx, value);
            }
        }
        self.panel
            .widget(cx, ids!(stats_aperture))
            .set_visible(cx, !provenance.is_empty());
        self.panel
            .widget(cx, ids!(stats_missing))
            .set_visible(cx, !missing.is_empty());
        for (id, text) in [
            (ids!(stats_title), format!("CH{} statistics", ch.number())),
            (ids!(stats_gate), gate),
            (ids!(stats_window), window),
            (ids!(stats_aperture), provenance),
            (ids!(stats_missing), missing),
        ] {
            self.panel.widget(cx, id).set_text(cx, &text);
        }
    }
}
