use crate::{capture::Channel, gated_measurement::Metric, measurement_gizmos::GizmoKind, *};
use makepad_widgets::makepad_platform::smallvec::SmallVec;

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

const GIZMO_KEYS: [LiveId; 7] = [id!(gizmo_gate), id!(gizmo_vpp), id!(gizmo_vavg), id!(gizmo_period),
    id!(gizmo_duty), id!(gizmo_ref), id!(gizmo_delay)];

const TABLE_ROWS: [LiveId; 8] = [
    id!(stats_vmean), id!(stats_vrms), id!(stats_vmin), id!(stats_vmax), id!(stats_vpp), id!(stats_freq),
    id!(stats_period), id!(stats_duty),
];
const CELLS: [LiveId; 8] = [
    id!(cell_name), id!(cell_unit), id!(cell_current), id!(cell_min), id!(cell_max), id!(cell_mean), id!(cell_sd),
    id!(cell_count),
];
pub(super) fn display_unit(metric: Metric, peak: f64, input: MathUnit) -> (f64, &'static str) {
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
        _ if input == MathUnit::Amps => &[(1e3, "kA"), (1., "A"), (1e-3, "mA"), (1e-6, "µA"), (1e-9, "nA")],
        _ => &[
            (1e3, "kV"),
            (1., "V"),
            (1e-3, "mV"),
            (1e-6, "µV"),
            (1e-9, "nV"),
        ],
    };
    if peak == 0. {
        return (1., metric.unit(input));
    }
    units
        .iter()
        .copied()
        .find(|(scale, _)| peak >= *scale)
        .unwrap_or(*units.last().unwrap())
}
/// A value of the table, in the unit of its row.
struct Cell {
    value: Option<f64>,
    scale: f64,
}
impl Display for Cell {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let Some(v) = self.value.map(|v| v / self.scale) else {
            return f.write_str("—");
        };
        if v == 0. {
            return f.write_str("0");
        }
        if v.abs() < 0.001 || v.abs() >= 1e4 {
            return write!(f, "{v:.1e}");
        }
        let digits = if v.abs() >= 100. {
            1
        } else if v.abs() >= 10. {
            2
        } else {
            3
        };
        write!(f, "{v:.digits$}")
    }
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
        if !copying || self.channel_page != ChannelPage::Statistics {
            return false;
        }
        let Some(state) = cx.get_global_ref::<Instrument>() else {
            return false;
        };
        if state.focus || state.trigger_menu || state.confirm_default || state.touch_locked {
            return false;
        }
        if self.has_channel_tabs && !matches!(self.settings_page(state), Page::Channel(_)) {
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
        for id in self.panel.clicks(cx, actions) {
            match id {
                id!(stats_open) => self.open_channel_page(cx, ChannelPage::Statistics),
                _ if self.channel_page == ChannelPage::Measurements => {
                    let s = inst(cx);
                    if id == id!(gizmo_trace) {
                        for input in CHANNELS {
                            if s.group_mask(ch) & (1 << input.index()) != 0 && (input == ch || s.preset(input).is_wave()) {
                                s.set_channel_render_mode(input, RenderMode::Trace);
                            }
                        }
                    } else if id == id!(gizmos) {
                        s.toggle_gizmos();
                    } else if let Some(i) = GIZMO_KEYS.iter().position(|key| *key == id) {
                        s.toggle_gizmo(GizmoKind::ALL[i]);
                    } else { continue; }
                    if s.gizmos.enabled && ch != s.selected_channel() { s.focus_pane_channel(ch); }
                }
                _ if self.channel_page == ChannelPage::Statistics => statistics_click(cx, id, ch),
                _ => {}
            }
        }
    }
    pub(super) fn show_gizmo_settings(&self, cx: &mut Cx, ch: Channel, fresh: bool) -> bool {
        let state = inst(cx);
        let on = state.gizmos.enabled;
        let trace_needed = !matches!(state.preset(ch), Preset::Wave(RenderMode::Trace | RenderMode::Phosphor))
            || CHANNELS.into_iter().any(|c| state.channels_on()[c.index()] && state.group_mask(ch) & (1 << c.index()) != 0
                && matches!(state.preset(c), Preset::Wave(RenderMode::Surface | RenderMode::Waterfall)));
        let pins = GizmoKind::ALL.map(|kind| on && state.gizmos.pinned(kind));
        let values = on.then(|| {
            state.start_statistics(ch);
            let s = &state.statistics[ch.index()];
            let [from, to] = s.gate;
            let info = if !fresh { "Waiting for waveform" } else {
                s.row(Metric::Period).current.err().unwrap_or("First complete cycle")
            };
            let cells = [Metric::Frequency, Metric::Period, Metric::Duty, Metric::PeakToPeak, Metric::Mean]
                .map(|m| OrDash(fresh.then(|| s.gizmo_reading(m))));
            (cells, [from, to], info)
        });
        let ui = &mut self.panel.ui(cx);
        ui.active(id!(gizmos), on).show(id!(gizmo_trace), on && trace_needed);
        for (key, active) in GIZMO_KEYS.into_iter().zip(pins) { ui.active(key, active); }
        if let Some(([hz, period, duty, pp, mean], [from, to], info)) = values {
            ui.text(id!(timing_frequency), hz).text(id!(timing_period), period).text(id!(timing_duty), duty)
                .text(id!(timing_voltage), format_args!("Vavg  {mean}     ·     Vpp  {pp}")).text(id!(timing_note), format_args!("Gate {from}–{to}%   ·   {info}"));
        }
        on
    }
    pub fn show_statistics(&self, cx: &mut Cx, ch: Channel, enabled: bool, fresh: bool) {
        let state = inst(cx);
        let s = &state.statistics[ch.index()];
        let confirmed_off = !enabled
            && state.snapshot.as_ref().and_then(|v| v.channel_enabled).is_some_and(|mask| !mask[ch.index()]);
        let unavailable = if confirmed_off {
            Some("Input off")
        } else if !fresh {
            Some("Waiting for waveform")
        } else {
            None
        };
        let mut missing = SmallVec::<[&str; 4]>::new();
        let rows = Metric::TABLE_ORDER.map(|metric| {
            let row = s.row(metric);
            let summary = row.summary.filter(|_| unavailable.is_none());
            let values = [
                row.current.ok().filter(|_| unavailable.is_none()),
                summary.map(|x| x.min),
                summary.map(|x| x.max),
                summary.map(|x| x.mean),
                summary.map(|x| x.deviation),
            ];
            let peak = values.iter().flatten().fold(0.0_f64, |max, v| max.max(v.abs()));
            let (scale, unit) = display_unit(metric, peak, s.unit);
            let count = if unavailable.is_none() { row.count } else { 0 };
            if let Some(reason) = unavailable.or(row.current.err()) {
                if !missing.contains(&reason) {
                    missing.push(reason);
                }
            }
            (metric.label(), unit, values.map(|value| Cell { value, scale }), count)
        });
        let ([from, to], window) = (s.gate, s.window);
        let provenance = s.aperture.filter(|_| unavailable.is_none()).map(|a| {
            let source = if a.source == "timed_raw" { "RAW page" } else { "Timed display" };
            let [first, last] = [a.first, a.last].map(|t| Quantity::seconds(t, 3));
            fmt::from_fn(move |f| write!(f, "{source}   ·   {first} to {last}   ·   {} samples", a.points))
        });
        let ui = &mut self.panel.ui(cx);
        let [name, unit, values @ .., count] = CELLS;
        for (id, (label, unit_name, row, n)) in TABLE_ROWS.into_iter().zip(rows) {
            let ui = &mut ui.within(id);
            ui.text(name, label).text(unit, unit_name).text(count, n);
            for (cell, value) in values.into_iter().zip(row) {
                ui.text(cell, value);
            }
        }
        ui.text(id!(stats_title), format_args!("CH{} statistics", ch.number()))
            .text(id!(stats_gate), format_args!("Gate   {from}–{to}%"))
            .text(id!(stats_window), format_args!("Window   {window} acquisitions"))
            .text_or_hide(id!(stats_aperture), provenance)
            .text_or_hide(id!(stats_missing), (!missing.is_empty()).then(|| fmt::from_fn(|f| {
                missing.iter().enumerate().try_for_each(|(i, reason)| write!(f, "{}{reason}", if i > 0 { " · " } else { "" }))
            })));
    }
}
fn statistics_click(cx: &mut Cx, id: LiveId, ch: Channel) {
    let state = inst(cx);
    let s = &state.statistics[ch.index()];
    let ([lo, hi], window) = (s.gate, s.window);
    let (gate, window) = match id {
        id!(stats_copy) => {
            let text = s.tsv(ch.number(), availability(state, ch));
            return cx.copy_to_clipboard(&text);
        }
        id!(stats_window) => ([lo, hi], match window {
            1..=15 => 16,
            16..=63 => 64,
            64..=255 => 256,
            _ => 4,
        }),
        id!(stats_start_less) => ([lo.saturating_sub(10), hi], window),
        id!(stats_start_more) => ([(lo + 10).min(hi - 1), hi], window),
        id!(stats_end_less) => ([lo, hi.saturating_sub(10).max(lo + 1)], window),
        id!(stats_end_more) => ([lo, (hi + 10).min(100)], window),
        id!(stats_reset) => {
            state.statistics[ch.index()].clear();
            return state.refresh_statistics(ch);
        }
        _ => return,
    };
    let s = &mut state.statistics[ch.index()];
    s.configure(gate, s.metric, window);
    state.refresh_statistics(ch);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_measured_again_is_written_without_an_allocation() {
        let mut texts = readout::TextLines::default();
        let mut row = |metric, value: f64, shown: [&str; 3]| crate::test_alloc::measured(|| {
            let (scale, unit) = display_unit(metric, value, MathUnit::Volts);
            texts.clear();
            for value in [Some(value), None] { texts.push(Cell { value, scale }); }
            texts.push(unit);
            assert_eq!([0, 1, 2].map(|i| texts.get(i)), shown);
        });
        assert!(row(Metric::Frequency, 12_500., ["12.50", "—", "kHz"]) > 0, "premise: the first row makes the storage");
        for (metric, value, shown) in [
            (Metric::Period, 0.0025, ["2.500", "—", "ms"]), (Metric::Duty, 50.25, ["50.25", "—", "%"]), (Metric::PeakToPeak, 0.25, ["250.0", "—", "mV"]),
        ] {
            assert_eq!(row(metric, value, shown), 0);
        }
    }
}
