//! The Trigger page: what it shows of the instrument's trigger, and what its controls ask for.
use crate::{
    capture::InputSetup,
    panel_state::{reading, seconds_reading, volts_reading, Reading, Text},
    trigger_family::{Condition, Family, Setting},
    trigger_multi::{multi_change, pattern_bit},
    trigger_path::Coupling as PathCoupling,
    trigger_qualifier::{self as q, Change, Values},
    *,
};

/// `mod.dso.state.trigger`. Nil is a value the instrument has not reported.
#[derive(ScriptState)]
pub struct TriggerState {
    /// "main", "families", "conditions" or "path"
    page: &'static str,
    status: &'static str,
    sweep: Option<&'static str>,
    channel: Option<u8>,
    source: Text<Option<TriggerSource>>,
    slope: Option<&'static str>,
    level: Reading,
    family: Option<&'static str>,

    path_read: bool,
    coupling: Option<&'static str>,
    noise: Option<bool>,
    holdoff: Reading,

    condition: Option<&'static str>,
    /// Which of the condition's rows apply.
    conditional: bool,
    timed: bool,
    ranged: bool,
    positive: Option<bool>,
    time: Reading,
    upper: Reading,
    low: Reading,
    high: Reading,

    window: Option<&'static str>,
    rails: bool,
    count: Option<u16>,
    idle: Reading,
    standard: Option<&'static str>,
    sync: Option<&'static str>,
    line: Option<u16>,

    pad: usize,
    bit1: Option<&'static str>,
    bit2: Option<&'static str>,
    bit3: Option<&'static str>,
    bit4: Option<&'static str>,
    pad_state: Option<&'static str>,
    pad_level: Reading,

    /// The second input's editor is open.
    second: bool,
    second_source: Text<Option<&'static str>>,
    second_slope: Option<&'static str>,
    second_level: Reading,
    setup: Reading,
    hold: Reading,
}

/// `mod.dso.send.trigger`. A `bool` is a step up.
#[derive(Script, ScriptHook, Clone, Debug, PartialEq)]
pub enum TriggerCmd {
    #[pick] Main,
    Families,
    Conditions,
    Path,
    Rails,
    Second,
    #[live(1)] Pad(u32),

    #[live(Default::default())] Sweep(String),
    #[live(1)] Source(u32),
    #[live(Default::default())] Slope(String),
    #[live(false)] Level(bool),
    Mid,
    Arm,
    Force,

    #[live(Default::default())] Family(String),
    Condition,
    Polarity,
    #[live(false)] Time(bool),
    #[live(false)] Upper(bool),
    #[live(false)] Low(bool),
    #[live(false)] High(bool),
    Window,
    #[live(false)] Count(bool),
    #[live(false)] Idle(bool),
    Standard,
    Sync,
    #[live(false)] Line(bool),
    Bit,
    #[live(false)] PadLevel(bool),
    SecondSource,
    SecondSlope,
    #[live(false)] SecondLevel(bool),
    #[live(false)] Setup(bool),
    #[live(false)] Hold(bool),
}

/// `mod.dso.send.path`: the signal path between the input and the trigger.
#[derive(Script, ScriptHook, Clone, Debug, PartialEq)]
pub enum PathCmd {
    #[pick] Noise,
    #[live(Default::default())] Coupling(String),
    HoldoffOff,
    #[live(false)] Holdoff(bool),
}

/// The change `cmd` asks for, from what the instrument last reported.
fn path_setting(cmd: &PathCmd, setup: &InputSetup) -> Option<Setting> {
    let path = setup.trigger_path;
    Some(match cmd {
        PathCmd::Coupling(name) => {
            let (now, next) = (path.coupling?, PathCoupling::ALL.into_iter().find(|c| c.label() == name)?);
            if setup.trigger_family.family != Some(Family::Edge) || now == next { return None; }
            Setting::Coupling(next)
        }
        PathCmd::Noise => Setting::Noise(!path.noise?),
        PathCmd::HoldoffOff => path.holdoff.map(|_| Setting::Holdoff(0.))?,
        PathCmd::Holdoff(true) => Setting::Holdoff(path.holdoff.map(|t| if t < 1e-7 { 1e-7 } else { step_125(t, true).min(10.) })?),
        PathCmd::Holdoff(false) => Setting::Holdoff(path.holdoff.map(|t| if t <= 1e-7 { 0. } else { step_125(t, false) })?),
    })
}

fn trigger_setting(cmd: &TriggerCmd, snapshot: &Snapshot, pad: usize) -> Option<Setting> {
    let (s, now) = (snapshot.setup.trigger_family, snapshot.setup.trigger_path.qualifier);
    let step = |input: usize| snapshot.setup.vertical[input].map(|v| v.0 / 10.);
    let source_step = || match snapshot.trigger?.source { TriggerSource::Channel(ch) => step(ch.index()), _ => None };
    let time = |t: Option<f64>, up| t.map(|t| step_125(t.max(1e-12), up));
    let level = |v: Option<f64>, up| Some(v? + source_step()? * if up { 1. } else { -1. });
    Some(match (cmd, now) {
        (TriggerCmd::Family(name), _) => {
            let family = Family::parse(name)?;
            if s.family? == family { return None; }
            Setting::Family(family)
        }
        (TriggerCmd::Condition, _) => {
            let all = &Condition::ALL[usize::from(s.family? != Family::Runt)..];
            let now = s.condition?;
            Setting::Condition(all[all.iter().position(|&c| c == now).map_or(0, |i| (i + 1) % all.len())])
        }
        (TriggerCmd::Polarity, _) => Setting::Positive(!s.positive?),
        (&TriggerCmd::Time(up), _) => Setting::Time(time(s.time, up)?),
        (&TriggerCmd::Upper(up), _) => Setting::UpperTime(time(s.upper_time, up)?),
        (&TriggerCmd::Low(up), _) => Setting::Low(level(s.low, up)?),
        (&TriggerCmd::High(up), _) => Setting::High(level(s.high, up)?),
        _ => Setting::Qualifier(match (cmd, s.family?, now) {
            (TriggerCmd::Window, Family::Window, Values::Window(mode)) => Change::Window(q::next(&q::WINDOWS, mode)),
            (TriggerCmd::Count(true), Family::NthEdge, Values::Nth(n, _)) => Change::Nth(n.saturating_add(1)),
            (TriggerCmd::Count(false), Family::NthEdge, Values::Nth(n, _)) => Change::Nth(n.saturating_sub(1).max(1)),
            (&TriggerCmd::Idle(up), Family::NthEdge, Values::Nth(_, t)) => Change::Idle(time(Some(t), up)?),
            (TriggerCmd::Standard, Family::Video, Values::Video(s, _, _)) => Change::Standard(q::next(&q::STANDARDS, s)),
            (TriggerCmd::Sync, Family::Video, Values::Video(_, s, _)) => Change::Sync(q::next(&q::SYNCS, s)),
            (TriggerCmd::Line(true), Family::Video, Values::Video(s, "Line", n)) =>
                Change::Line(n.saturating_add(1).min(if s == "Pal" { 302 } else { 252 })),
            (TriggerCmd::Line(false), Family::Video, Values::Video(_, "Line", n)) => Change::Line(n.saturating_sub(1).max(1)),
            _ => multi_change(cmd, s.family, now, pad, step)?,
        }),
    })
}

const SWEEPS: [(TriggerSweep, &str); 4] = [(TriggerSweep::FreeRun, "free"), (TriggerSweep::Auto, "auto"),
    (TriggerSweep::Normal, "normal"), (TriggerSweep::Single, "single")];
const SLOPES: [(TriggerSlope, &str); 3] = [(TriggerSlope::Rising, "rising"), (TriggerSlope::Falling, "falling"),
    (TriggerSlope::Either, "either")];

fn name_of<T: PartialEq>(names: &[(T, &'static str)], value: T) -> Option<&'static str> {
    names.iter().find(|(v, _)| *v == value).map(|(_, name)| *name)
}
fn named<T: Copy>(names: &[(T, &'static str)], name: &str) -> Option<T> {
    names.iter().find(|(_, n)| *n == name).map(|(v, _)| *v)
}

fn trigger_control(cmd: &TriggerCmd, snapshot: Option<&Snapshot>, pad: usize) -> Option<Control> {
    Some(match cmd {
        TriggerCmd::Sweep(name) => Control::TriggerSweep(named(&SWEEPS, name)?),
        TriggerCmd::Slope(name) => Control::TriggerSlope(named(&SLOPES, name)?),
        TriggerCmd::Source(number) => Control::TriggerSource(*CHANNELS.get((*number as usize).checked_sub(1)?)?),
        TriggerCmd::Arm => Control::Single,
        TriggerCmd::Force => Control::ForceTrigger,
        _ => Control::TriggerSetting(trigger_setting(cmd, snapshot?, pad)?),
    })
}

impl App {
    pub(super) fn trigger_state(&self, s: &Instrument) -> TriggerState {
        let setup = s.snapshot.as_ref().map(|s| s.setup).unwrap_or_default();
        let (now, path) = (setup.trigger_family, setup.trigger_path);
        let trigger = s.trigger();
        let family = now.family;
        let is = |f| family == Some(f);
        let window = match path.qualifier { Values::Window(mode) => Some(mode), _ => None };
        let nth = match path.qualifier { Values::Nth(n, t) if is(Family::NthEdge) => Some((n, t)), _ => None };
        let video = match path.qualifier { Values::Video(a, b, n) if is(Family::Video) => Some((a, b, n)), _ => None };
        let pattern = match path.qualifier { Values::Pattern(f, bits, v) if is(f) => Some((bits.map(|b| pattern_bit(f, b)), v)), _ => None };
        let (second, times) = match path.qualifier {
            Values::Delay(b) if is(Family::Delay) => (Some(b), None),
            Values::SetupHold(b, setup, hold) if is(Family::SetupHold) => (Some(b), Some((setup, hold))),
            _ => (None, None),
        };
        let rails = is(Family::Window) && self.window_rails_open;
        let conditional = !(is(Family::Delay) && self.trigger_secondary_open) && !rails
            && (family.is_some_and(Family::has_condition) || is(Family::Window) && window == Some("Inside"));
        let timed = conditional && now.condition.is_some_and(|c| c != Condition::Off) || is(Family::Timeout);
        let bit = |i: usize| pattern.map(|(bits, _)| q::BIT_NAMES[bits[i] as usize]);
        let pad = self.pattern_input;
        TriggerState {
            page: if s.trigger_path_open { "path" } else { match self.trigger_page {
                TriggerPage::Main => "main", TriggerPage::Families => "families", TriggerPage::Conditions => "conditions",
            }},
            status: if s.free_running() { "FREE RUN" } else { s.trigger_status().map_or("NO READBACK", trigger_status_text) },
            sweep: trigger.and_then(|t| name_of(&SWEEPS, t.sweep)),
            channel: trigger.and_then(|t| match t.source { TriggerSource::Channel(ch) => Some(ch.number()), _ => None }),
            source: Text(trigger.map(|t| t.source), |source| match source {
                Some(TriggerSource::Channel(_)) => String::new(),
                Some(TriggerSource::Digital(n)) => format!("   D{n}"),
                Some(TriggerSource::Reference(n)) => format!("   REF{n}"),
                None => "   —".into(),
            }),
            slope: trigger.and_then(|t| name_of(&SLOPES, t.slope)),
            level: reading!(trigger.map(|t| t.level_volts).or_else(|| s.frame().map(|f| f.trigger_level)), |v| volts(v, 3)),
            family: family.map(Family::name),
            path_read: path != Default::default(),
            coupling: path.coupling.map(PathCoupling::label),
            noise: path.noise,
            holdoff: reading!(path.holdoff, |t| if t == 0. { "Off".into() } else { seconds(t, 4) }),
            condition: now.condition.map(Condition::label),
            conditional, timed,
            ranged: timed && !is(Family::Timeout) && matches!(now.condition, Some(Condition::Inside | Condition::Outside)),
            positive: now.positive,
            time: seconds_reading(now.time),
            upper: seconds_reading(now.upper_time),
            low: volts_reading(now.low),
            high: volts_reading(now.high),
            window, rails,
            count: nth.map(|n| n.0),
            idle: seconds_reading(nth.map(|n| n.1)),
            standard: video.map(|v| if v.0 == "Pal" { "PAL" } else { "NTSC" }),
            sync: video.map(|v| q::sync_label(v.1)),
            line: video.map(|v| v.2),
            pad: pad + 1,
            bit1: bit(0), bit2: bit(1), bit3: bit(2), bit4: bit(3),
            pad_state: pattern.map(|(bits, _)| q::bit_label(bits[pad])),
            pad_level: volts_reading(pattern.map(|(_, v)| v[pad])),
            second: self.trigger_secondary_open,
            second_source: Text(second.map(|b| b.source), |s| s.map_or_else(|| "—".into(), |s| s.replace("CHAN", "CH"))),
            second_slope: second.map(|b| b.slope),
            second_level: volts_reading(second.map(|b| b.volts)),
            setup: seconds_reading(times.map(|t| t.0)),
            hold: seconds_reading(times.map(|t| t.1)),
        }
    }

    pub(super) fn trigger_command(&mut self, cx: &mut Cx, cmd: &TriggerCmd) {
        match cmd {
            TriggerCmd::Main => self.open_trigger_page(cx, TriggerPage::Main),
            TriggerCmd::Families => self.open_trigger_page(cx, TriggerPage::Families),
            TriggerCmd::Conditions => self.open_trigger_page(cx, TriggerPage::Conditions),
            TriggerCmd::Path => {
                self.open_trigger_page(cx, TriggerPage::Main);
                cx.get_global::<Instrument>().trigger_path_open = true;
            }
            TriggerCmd::Rails => self.window_rails_open = !self.window_rails_open,
            TriggerCmd::Second => self.trigger_secondary_open = !self.trigger_secondary_open,
            &TriggerCmd::Pad(number) => self.pattern_input = (number as usize).clamp(1, 4) - 1,
            TriggerCmd::Mid | TriggerCmd::Level(_) => {
                let steps = match cmd { TriggerCmd::Level(true) => 1, TriggerCmd::Level(false) => -1, _ => 0 };
                let result = cx.get_global::<Instrument>().adjust(Adjustment::Trigger, steps);
                self.report(result);
            }
            _ => {
                if let TriggerCmd::Family(name) = cmd {
                    self.open_trigger_page(cx, if Family::parse(name) == Some(Family::Edge) { TriggerPage::Main } else { TriggerPage::Conditions });
                }
                let control = trigger_control(cmd, cx.get_global::<Instrument>().snapshot.as_deref(), self.pattern_input);
                self.control(cx, control);
            }
        }
        cx.get_global::<Instrument>().dirty = true;
    }

    pub(super) fn path_command(&mut self, cx: &mut Cx, cmd: &PathCmd) {
        let setting = cx.get_global::<Instrument>().snapshot.as_deref().and_then(|s| path_setting(cmd, &s.setup));
        self.control(cx, setting.map(Control::TriggerSetting));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(family: Family, qualifier: &str) -> Snapshot {
        let mut setup = InputSetup { vertical: [Some((0.5, 0., Coupling::DC)); 4], ..Default::default() };
        setup.trigger_path = crate::trigger_path::Settings::from_reply(&format!("DC;0;0.0000001{qualifier};1"));
        setup.trigger_family = crate::trigger_family::Settings { family: Some(family), condition: Some(Condition::Outside), positive: Some(true),
            time: Some(1e-6), upper_time: Some(2e-6), low: Some(-0.5), high: Some(1.5) };
        Snapshot { setup, channel_enabled: Some([true; 4]), active_channel: Some(Channel::Ch1), frames: Default::default(), frame: None,
            ethernet_ip: None, status: String::new(),
            trigger: Some(TriggerSettings { sweep: TriggerSweep::Auto, source: TriggerSource::Channel(Channel::Ch1), slope: TriggerSlope::Rising,
                level_volts: 0.25, status: TriggerStatus::Triggered }) }
    }

    #[test]
    fn path_commands_start_from_the_readback() {
        let edge = snapshot(Family::Edge, "").setup;
        let ask = |cmd: PathCmd, setup: &InputSetup| path_setting(&cmd, setup).map(Setting::pair);
        let is = |key, value: &str| Some((key, value.to_owned()));
        assert_eq!(ask(PathCmd::Coupling("HF reject".into()), &edge), is("coupling", "HFR"));
        assert_eq!(ask(PathCmd::Coupling("DC".into()), &edge), None, "already so");
        assert_eq!(ask(PathCmd::Coupling("AC".into()), &snapshot(Family::Pulse, "").setup), None, "edge mode alone");
        assert_eq!(ask(PathCmd::Noise, &edge), is("noise_reject", "1"));
        assert_eq!(ask(PathCmd::Holdoff(true), &edge), is("holdoff", "0.0000002"));
        assert_eq!(ask(PathCmd::Holdoff(false), &edge), is("holdoff", "0"));
        assert_eq!(ask(PathCmd::HoldoffOff, &edge), is("holdoff", "0"));
        for cmd in [PathCmd::Noise, PathCmd::HoldoffOff, PathCmd::Holdoff(true), PathCmd::Holdoff(false), PathCmd::Coupling("AC".into())] {
            assert_eq!(ask(cmd, &InputSetup::default()), None, "nothing was read back");
        }
    }

    #[test]
    fn trigger_commands_start_from_the_readback() {
        use {Family::*, TriggerCmd as C};
        for (family, qualifier, cmd, expected) in [
            (Edge, "", C::Family("Runt".into()), Some("family RUNT")), (Edge, "", C::Family("Edge".into()), None),
            (Pulse, "", C::Condition, Some("condition Gt")), (Runt, "", C::Condition, Some("condition Off")),
            (Pulse, "", C::Polarity, Some("polarity Neg")), (Pulse, "", C::Time(true), Some("time 0.000002")),
            (Pulse, "", C::Upper(false), Some("upper_time 0.000001")), (Runt, "", C::Low(false), Some("low -0.55")),
            (Slope, "", C::High(true), Some("high 1.55")),
            (Window, ";WIND;Inside", C::Window, Some("win_mode Enter")), (Pulse, ";WIND;Inside", C::Window, None),
            (NthEdge, ";NEDG;1;0.00005", C::Count(false), Some("nth_n 1")), (NthEdge, ";NEDG;4;0.00005", C::Idle(true), Some("nth_idle 0.0001")),
            (Video, ";VID;Pal;Line;302", C::Line(true), Some("video_line 302")), (Video, ";VID;Ntsc;Line;252", C::Line(true), Some("video_line 252")),
            (Video, ";VID;Ntsc;Odd;22", C::Line(true), None), (Video, ";VID;Ntsc;Line;22", C::Standard, Some("video_std Pal")),
            (Pattern, ";PATT;H L R X;0.25 -0.5 0 1", C::Bit, Some("pat_ch2 X")),
            (Pattern, ";PATT;H L R X;0.25 -0.5 0 1", C::PadLevel(true), Some("pat_level_ch2 -0.45")),
            (Duration, ";DUR;X F L X;0 1 2 3", C::Bit, Some("pat_ch2 H")),
            (Delay, ";DEL;CHAN4;Fall;0.25", C::SecondSource, Some("source_b CHAN1")),
            (Delay, ";DEL;CHAN2;Fall;0.25", C::SecondSlope, Some("trig_slope2 Either")),
            (SetupHold, ";SET;CHAN2;Fall;0.25;0.00002;0.00001", C::SecondLevel(false), Some("trig_level2 0.2")),
            (SetupHold, ";SET;CHAN2;Fall;0.25;0.00002;0.00001", C::Setup(false), Some("setup 0.00001")),
            (SetupHold, ";SET;CHAN2;Fall;0.25;0.00002;0.00001", C::Hold(true), Some("hold 0.00002")),
            (Pulse, ";SET;CHAN2;Fall;0.25;0.00002;0.00001", C::Hold(true), None),
        ] {
            let asked = trigger_setting(&cmd, &snapshot(family, qualifier), 1).map(|s| { let (key, value) = s.pair(); format!("{key} {value}") });
            assert_eq!(asked.as_deref(), expected, "{cmd:?} in {family:?}");
            if let C::Family(_) = cmd { continue; }
            assert_eq!(trigger_control(&cmd, None, 1), None, "{cmd:?} before a readback");
        }
        assert_eq!(trigger_control(&C::Source(3), None, 0), Some(Control::TriggerSource(Channel::Ch3)));
        assert_eq!(trigger_control(&C::Source(5), None, 0), None);
        for (sweep, name) in SWEEPS { assert_eq!(trigger_control(&C::Sweep(name.into()), None, 0), Some(Control::TriggerSweep(sweep))); }
        for (slope, name) in SLOPES { assert_eq!(trigger_control(&C::Slope(name.into()), None, 0), Some(Control::TriggerSlope(slope))); }
    }
}
