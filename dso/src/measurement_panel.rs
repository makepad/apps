//! The Measurements and Statistics pages of the edited channel.
use crate::{
    capture::Channel,
    gated_measurement::Metric,
    panel_state::{reading, seconds_reading, Reading, Text},
    *,
};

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

/// `mod.dso.state.timing`: the Measurements page.
#[derive(ScriptState)]
pub struct TimingState {
    frequency: Reading,
    period: Reading,
    duty: Reading,
    /// Whether RAW samples were timed, the aperture and its complete cycles; or why there is no timing.
    note: Text<Result<(bool, f64, u32), &'static str>>,
    voltage: Text<(Option<f64>, Option<f64>)>,
}

/// `mod.dso.state.statistics`: a row for each measurement.
#[derive(ScriptState)]
pub struct StatisticsState {
    rows: Vec<StatisticsRow>,
    gate_start: u8,
    gate_end: u8,
    window: usize,
    /// Whether RAW samples were measured, their first and last second, and their count.
    aperture: Text<Option<(bool, f64, f64, usize)>>,
    missing: Text<[Option<&'static str>; 8]>,
}

#[derive(ScriptState)]
pub struct StatisticsRow {
    name: &'static str,
    unit: &'static str,
    current: Cell,
    min: Cell,
    max: Cell,
    mean: Cell,
    sd: Cell,
    count: usize,
}

/// A value and the scale of its row's unit.
type Cell = Text<(Option<f64>, f64)>;

/// `mod.dso.send.statistics`. A `bool` is a step up.
#[derive(Script, ScriptHook, Clone, Debug, PartialEq)]
pub enum StatisticsCmd {
    #[pick] Copy,
    Reset,
    Window,
    #[live(false)] GateStart(bool),
    #[live(false)] GateEnd(bool),
}

/// The gate, in percent, and the window after `cmd`.
fn gate_and_window(cmd: &StatisticsCmd, [lo, hi]: [u8; 2], window: usize) -> ([u8; 2], usize) {
    let moved = |edge: u8, up: bool| i16::from(edge) + if up { 10 } else { -10 };
    match *cmd {
        StatisticsCmd::GateStart(up) => ([moved(lo, up).clamp(0, i16::from(hi) - 1) as u8, hi], window),
        StatisticsCmd::GateEnd(up) => ([lo, moved(hi, up).clamp(i16::from(lo) + 1, 100) as u8], window),
        StatisticsCmd::Window => ([lo, hi], match window { 1..=15 => 16, 16..=63 => 64, 64..=255 => 256, _ => 4 }),
        StatisticsCmd::Copy | StatisticsCmd::Reset => ([lo, hi], window),
    }
}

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
        let ch = self.edited_channel(state);
        let text = state.statistics[ch.index()].tsv(ch.number(), availability(state, ch));
        if let Event::TextCopy(e) = event {
            *e.response.borrow_mut() = Some(text);
        } else {
            cx.copy_to_clipboard(&text);
        }
        true
    }
    pub(super) fn statistics_command(&mut self, cx: &mut Cx, cmd: &StatisticsCmd) {
        let state = cx.get_global::<Instrument>();
        let ch = self.edited_channel(state);
        if *cmd == StatisticsCmd::Copy {
            let text = state.statistics[ch.index()].tsv(ch.number(), availability(state, ch));
            return cx.copy_to_clipboard(&text);
        }
        let s = &mut state.statistics[ch.index()];
        if *cmd == StatisticsCmd::Reset {
            s.clear();
        } else {
            let (gate, window) = gate_and_window(cmd, s.gate, s.window);
            s.configure(gate, s.metric, window);
        }
        state.refresh_statistics(ch);
    }

    pub(super) fn timing_state(&self, s: &Instrument) -> TimingState {
        let edit = self.edited_channel(s);
        let frame = s.reading(edit);
        let f = frame.as_deref();
        let on = s.snapshot.as_ref().and_then(|s| s.channel_enabled).is_some_and(|on| on[edit.index()]);
        let result = f.map(Frame::timing).unwrap_or(Err(if on { "Waiting for waveform" } else { "Input off" }));
        let timing = result.ok();
        TimingState {
            frequency: reading!(timing.map(|r| r.frequency_hz), |hz| quantity(hz, 4, "Hz", &[(1e9, "G"), (1e6, "M"), (1e3, "k"), (1., ""), (0.001, "m")])),
            period: seconds_reading(timing.map(|r| r.period_seconds)),
            duty: reading!(timing.map(|r| r.positive_duty_percent), |duty| format!("{duty:.1} %")),
            note: Text(result.map(|r| (r.source == "timed_raw", r.aperture_seconds, r.cycles)), |result| result.map_or_else(str::to_owned,
                |(raw, aperture, cycles)| format!("{}  ·  {} aperture  ·  {cycles} complete cycles",
                    if raw { "RAW samples" } else { "Display samples" }, seconds(aperture, 4)))),
            voltage: Text((dc_reading(f).0, f.filter(|f| !f.clipped).map(|f| f.max_volts - f.min_volts)), |(dc, vpp)| {
                let text = |v: Option<f64>| v.map_or_else(|| "—".into(), |v| volts(v, 4));
                format!("DC  {}     ·     Peak to peak  {}", text(dc), text(vpp))
            }),
        }
    }

    pub(super) fn statistics_state(&self, state: &Instrument) -> StatisticsState {
        let ch = self.edited_channel(state);
        let s = &state.statistics[ch.index()];
        let unavailable = availability(state, ch).or_else(|| state.reading(ch).is_none().then_some("Waiting for waveform"));
        let ready = unavailable.is_none();
        StatisticsState {
            rows: Metric::TABLE_ORDER.iter().map(|&metric| {
                let row = s.row(metric);
                let (current, summary) = (row.current.ok().filter(|_| ready), row.summary.filter(|_| ready));
                let [min, max, mean, sd] = [summary.map(|x| x.min), summary.map(|x| x.max), summary.map(|x| x.mean), summary.map(|x| x.deviation)];
                let peak = [current, min, max, mean, sd].into_iter().flatten().fold(0., |peak: f64, v| peak.max(v.abs()));
                let (scale, unit) = display_unit(metric, peak);
                let cell = |value| Text((value, scale), |(value, scale)| cell_text(value, scale));
                StatisticsRow {
                    name: metric.label(), unit,
                    current: cell(current), min: cell(min), max: cell(max), mean: cell(mean), sd: cell(sd),
                    count: if ready { row.count } else { 0 },
                }
            }).collect(),
            gate_start: s.gate[0],
            gate_end: s.gate[1],
            window: s.window,
            aperture: Text(s.aperture.filter(|_| ready).map(|a| (a.source == "timed_raw", a.first, a.last, a.points)),
                |aperture| aperture.map_or_else(String::new, |(raw, first, last, points)| format!("{}   ·   {} to {}   ·   {points} samples",
                    if raw { "RAW page" } else { "Timed display" }, seconds(first, 3), seconds(last, 3)))),
            missing: Text(Metric::TABLE_ORDER.map(|metric| unavailable.or(s.row(metric).current.err())), |reasons| {
                let mut seen = Vec::new();
                for reason in reasons.into_iter().flatten() { if !seen.contains(&reason) { seen.push(reason); } }
                seen.join(" · ")
            }),
        }
    }
}

#[test]
fn gate_edges_never_cross_and_the_window_cycles() {
    use StatisticsCmd as C;
    for (cmd, gate, window, expected) in [
        (C::GateStart(true), [0, 100], 16, ([10, 100], 16)), (C::GateStart(false), [0, 100], 16, ([0, 100], 16)),
        (C::GateStart(true), [90, 95], 16, ([94, 95], 16)), (C::GateEnd(false), [90, 95], 16, ([90, 91], 16)),
        (C::GateEnd(true), [0, 95], 16, ([0, 100], 16)), (C::Window, [0, 100], 256, ([0, 100], 4)), (C::Window, [0, 100], 4, ([0, 100], 16)),
    ] { assert_eq!(gate_and_window(&cmd, gate, window), expected, "{cmd:?} from {gate:?}"); }
}
