//! A persistent client for the OOS 0.1.14 raw TCP SCPI service (port 5555).
//! The OOS process remains the sole owner of the ADC. One worker owns this
//! client's socket, with one outstanding read and one replaceable publication.

use std::collections::VecDeque;
use std::fmt::{self, Display, Write as _};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::mpsc::{self, SyncSender, TrySendError};

#[path = "deep_capture.rs"]
pub(crate) mod deep_capture;
#[path = "remote_capture.rs"]
mod remote_capture;
#[path = "startup.rs"]
pub(crate) mod startup;
#[path = "logic_capture.rs"]
mod logic_capture;
pub use logic_capture::{LogicSnapshot, LogicTrace};
pub(crate) use logic_capture::MAX_LOGIC_WORDS;
#[cfg(target_os = "macos")]
#[path = "discovery.rs"]
mod discovery;
#[cfg(any(makepad_os, test))]
#[path = "dho900_direct.rs"]
mod dho900_direct;
#[cfg(makepad_os)]
pub(crate) use dho900_direct::set_usb_trigger;
/// Only the scope's own acquisition can trigger on its USB port.
#[cfg(not(makepad_os))]
pub(crate) fn set_usb_trigger(_on: bool) -> i32 { 0 }
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use crate::host::Instant;
use crate::math_channel::MathUnit;
use crate::readout::rewrite;
use std::time::Duration;

pub(crate) const WARMUP_INTERVAL: Duration = Duration::from_millis(16);
pub(crate) const WARMUP_STATUS: &str = "Initializing FPGA...";
const TIMEOUT: Duration = Duration::from_secs(3);
// The service limits a complete SCPI reply to 64 MiB, including its header.
const RESPONSE_LIMIT: usize = 64 << 20;
const CONTROL_CAPACITY: usize = 32;
static ACTIVE: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Ch1,
    Ch2,
    Ch3,
    Ch4,
}

impl Channel {
    pub const ALL: [Self; 4] = [Self::Ch1, Self::Ch2, Self::Ch3, Self::Ch4];

    pub fn index(self) -> usize { self.number() as usize - 1 }

    pub fn number(self) -> u8 {
        match self {
            Self::Ch1 => 1,
            Self::Ch2 => 2,
            Self::Ch3 => 3,
            Self::Ch4 => 4,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Coupling {
    DC,
    AC,
    Ground,
    DC50,
}

impl Coupling {
    pub(crate) fn token(self) -> &'static str {
        match self {
            Self::DC => "DC",
            Self::AC => "AC",
            Self::Ground => "GND",
            Self::DC50 => "DC50",
        }
    }
    pub(crate) fn parse(value: &str) -> io::Result<Self> {
        match value {
            "DC" => Ok(Self::DC),
            "AC" => Ok(Self::AC),
            "GND" => Ok(Self::Ground),
            "DC50" => Ok(Self::DC50),
            _ => Err(invalid(format!("Unknown channel coupling {value}"))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerStatus {
    Stopped,
    Triggered,
    Auto,
    Waiting,
}

impl TriggerStatus {
    pub(crate) fn wire(self) -> u8 {
        match self {
            Self::Stopped => 0,
            Self::Triggered => 1,
            Self::Auto => 2,
            Self::Waiting => 3,
        }
    }
    fn from_wire(byte: u8) -> io::Result<Self> {
        match byte {
            0 => Ok(Self::Stopped),
            1 => Ok(Self::Triggered),
            2 => Ok(Self::Auto),
            3 => Ok(Self::Waiting),
            _ => Err(invalid("Invalid stream trigger state")),
        }
    }
    fn parse(value: &str) -> io::Result<Self> {
        match value {
            "STOP" => Ok(Self::Stopped),
            "TD" => Ok(Self::Triggered),
            "AUTO" => Ok(Self::Auto),
            "WAIT" => Ok(Self::Waiting),
            _ => Err(invalid(format!("Unknown trigger status {value}"))),
        }
    }
}

/// The configured sweep, separate from the current trigger/acquisition status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TriggerSweep {
    FreeRun = 1,
    Auto,
    Normal,
    Single,
}

impl TriggerSweep {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FreeRun => "free",
            Self::Auto => "auto",
            Self::Normal => "normal",
            Self::Single => "single",
        }
    }
    fn scpi(self) -> &'static str {
        match self {
            Self::FreeRun => "FREE",
            Self::Auto => "AUTO",
            Self::Normal => "NORM",
            Self::Single => "SING",
        }
    }
}
impl std::str::FromStr for TriggerSweep {
    type Err = &'static str;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "free" | "FREE" => Ok(Self::FreeRun),
            "auto" | "AUTO" => Ok(Self::Auto),
            "normal" | "NORM" => Ok(Self::Normal),
            "single" | "SING" => Ok(Self::Single),
            _ => Err("Expected free, auto, normal or single"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TriggerSlope {
    Rising = 1,
    Falling,
    Either,
}
impl TriggerSlope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rising => "rising",
            Self::Falling => "falling",
            Self::Either => "either",
        }
    }
    fn scpi(self) -> &'static str {
        match self {
            Self::Rising => "POS",
            Self::Falling => "NEG",
            Self::Either => "RFAL",
        }
    }
}
impl std::str::FromStr for TriggerSlope {
    type Err = &'static str;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "rising" | "POS" => Ok(Self::Rising),
            "falling" | "NEG" => Ok(Self::Falling),
            "either" | "RFAL" => Ok(Self::Either),
            _ => Err("Expected rising, falling or either"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerSource {
    Channel(Channel),
    Digital(u8),
    Reference(u8),
}
impl TriggerSource {
    fn scpi(s: &str) -> io::Result<Self> {
        if let Some(n) = s
            .strip_prefix("D")
            .and_then(|s| s.parse::<u8>().ok())
            .filter(|n| *n < 16)
        {
            return Ok(Self::Digital(n));
        }
        if let Some(n) = s
            .strip_prefix("R")
            .and_then(|s| s.parse::<u8>().ok())
            .filter(|n| (1..=10).contains(n))
        {
            return Ok(Self::Reference(n));
        }
        match s {
            "CHAN1" => Ok(Self::Channel(Channel::Ch1)),
            "CHAN2" => Ok(Self::Channel(Channel::Ch2)),
            "CHAN3" => Ok(Self::Channel(Channel::Ch3)),
            "CHAN4" => Ok(Self::Channel(Channel::Ch4)),
            _ => Err(invalid(format!("Unknown trigger source {s}"))),
        }
    }
}
impl std::fmt::Display for TriggerSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Channel(ch) => write!(f, "CHAN{}", ch.number()),
            Self::Digital(n) => write!(f, "D{n}"),
            Self::Reference(n) => write!(f, "R{n}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TriggerSettings {
    pub sweep: TriggerSweep,
    pub source: TriggerSource,
    pub slope: TriggerSlope,
    pub level_volts: f64,
    pub status: TriggerStatus,
}
impl TriggerSettings {
    pub(crate) fn wire(self) -> [u8; 4] {
        let source = match self.source {
            TriggerSource::Channel(ch) => ch.number(),
            TriggerSource::Digital(n) => 16 + n,
            TriggerSource::Reference(n) => 32 + n,
        };
        [self.sweep as u8, self.slope as u8, source, 0]
    }
    fn from_wire(bytes: &[u8], level_volts: f64, status: TriggerStatus) -> io::Result<Self> {
        let sweep = match bytes[0] {
            1 => TriggerSweep::FreeRun,
            2 => TriggerSweep::Auto,
            3 => TriggerSweep::Normal,
            4 => TriggerSweep::Single,
            _ => return Err(invalid("Invalid stream trigger sweep")),
        };
        let slope = match bytes[1] {
            1 => TriggerSlope::Rising,
            2 => TriggerSlope::Falling,
            3 => TriggerSlope::Either,
            _ => return Err(invalid("Invalid stream trigger slope")),
        };
        let source = match bytes[2] {
            1 => TriggerSource::Channel(Channel::Ch1),
            2 => TriggerSource::Channel(Channel::Ch2),
            3 => TriggerSource::Channel(Channel::Ch3),
            4 => TriggerSource::Channel(Channel::Ch4),
            n @ 16..=31 => TriggerSource::Digital(n - 16),
            n @ 33..=42 => TriggerSource::Reference(n - 32),
            _ => return Err(invalid("Invalid stream trigger source")),
        };
        if bytes[3] != 0 || !level_volts.is_finite() {
            return Err(invalid("Invalid stream trigger metadata"));
        }
        Ok(Self {
            sweep,
            source,
            slope,
            level_volts,
            status,
        })
    }
}

// A guarded edge copy runs alone, after earlier queued mode changes have completed.
fn control_batch_end(queue:&VecDeque<Control>)->usize {
    for (i,control) in queue.iter().enumerate() {
        match control {
            Control::Autoset|Control::DefaultSetup|Control::Generator(crate::generator::Change::Output(_),_)=>return i+1,
            Control::EdgeCriteria(..)=>return i.max(1),
            _=>{}
        }
    }
    queue.len()
}

fn allow_edge_copy<T:Read+Write>(input:&mut BufReader<T>)->io::Result<bool> {
    input.get_mut().write_all(b":TRIG:MODE?\n")?;
    let mut reply=Response{input,scratch:Vec::new()};
    Ok(crate::trigger_family::Family::parse(reply.field(b'\n')?)==Some(crate::trigger_family::Family::Edge))
}

struct Inputs {
    focus: Channel,
    enabled: [bool; 4],
}

impl Inputs {
    fn active(&self) -> Option<Channel> {
        self.enabled[self.focus.index()].then_some(self.focus)
            .or_else(|| Channel::ALL.into_iter().find(|ch| self.enabled[ch.index()]))
    }

    fn reconcile(&mut self, enabled: [bool; 4]) {
        self.enabled = enabled;
        if let Some(channel) = self.active() { self.focus = channel; }
    }

    fn enable(&mut self, channel: Channel, on: bool, focus: bool) {
        self.enabled[channel.index()] = on;
        if on && focus { self.focus = channel; }
        self.reconcile(self.enabled);
    }
}

/// Channel controls address the selected input, in submission order. Selecting
/// a channel also enables it on the instrument. Opening a session is passive.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Control {
    SelectChannel(Channel),
    /// Route subsequent vertical controls to an already enabled input.
    FocusChannel(Channel),
    ToggleChannel(Channel),
    ChannelEnabled(Channel, bool),
    EnablePair(Channel, Channel),
    ChannelVoltsPerDiv(Channel, f64),
    /// Coarse BNC-input V/div, independent of the configured vertical expansion reference.
    ChannelInputScaleStep(Channel, f64),
    ChannelOffset(Channel, f64),
    ChannelCoupling(Channel, Coupling),
    ProbeRatio(Channel, f64),
    Bandwidth(Channel, crate::input_options::Bandwidth),
    VoltsPerDiv(f64),
    OffsetVolts(f64),
    SecondsPerDiv(f64),
    DelaySeconds(f64),
    Coupling(Coupling),
    Running(bool),
    TriggerLevel(f64),
    EdgeCriteria(Channel, TriggerSlope, f64),
    TriggerSweep(TriggerSweep),
    TriggerSlope(TriggerSlope),
    Generator(crate::generator::Change, bool),
    TriggerSetting(crate::trigger_family::Setting),
    TriggerSource(Channel),
    Single,
    ForceTrigger,
    Autoset,
    ClearDisplay,
    DefaultSetup,
    LogicEnabled(bool),
    LogicLine(u8, bool),
    LogicThreshold(u8, f64),
}

impl Control {
    pub(crate) fn validate(self) -> Result<(), String> {
        let representable =
            |v: f64| v.is_finite() && (v as f32).is_finite() && (v == 0.0 || v as f32 != 0.0);
        match self {
            Self::ProbeRatio(_,v) if crate::input_options::InputOptions::probe(v).is_none() =>
                Err("Probe ratio must be a positive finite number.".into()),
            Self::LogicLine(n, _) if n > 15 => Err("Choose a digital line from D0 to D15.".into()),
            Self::LogicThreshold(pod, v) if !(1..=2).contains(&pod) || !(-15.0..=15.0).contains(&v) =>
                Err("Choose pod 1 or 2 and a threshold from -15 to +15 V.".into()),
            Self::EnablePair(a, b) if a == b => Err("Choose two different channels.".into()),
            Self::VoltsPerDiv(v) | Self::ChannelVoltsPerDiv(_, v) if !representable(v) || v <= 0.0 => {
                Err("Volts/div must be a positive finite scale.".into())
            }
            Self::ChannelInputScaleStep(_, v) if !(-4..=1).any(|decade: i32| [1., 2., 5.].iter().any(|&m| {
                let step = m * 10f64.powi(decade);
                step <= 10. && (v - step).abs() <= step * 1e-6
            })) => Err("Choose a 1–2–5 input gain step from 100 µV/div to 10 V/div.".into()),
            Self::SecondsPerDiv(v) if !(50e-12..=1000.0).contains(&v) => {
                Err("Time/div must be between 50 ps and 1000 s.".into())
            }
            Self::OffsetVolts(v) | Self::ChannelOffset(_, v) | Self::TriggerLevel(v) | Self::EdgeCriteria(_, _, v) | Self::DelaySeconds(v)
                if !representable(v) =>
            {
                Err("The requested setting must be a finite instrument value.".into())
            }
            Self::Coupling(Coupling::DC50) | Self::ChannelCoupling(_, Coupling::DC50) => {
                Err("The DHO924S supports DC, AC and ground coupling.".into())
            }
            _ => Ok(()),
        }
    }

    fn append(self, message: &mut String, inputs: &mut Inputs) {
        let n = match self {
            Self::ChannelVoltsPerDiv(ch, _) | Self::ChannelOffset(ch, _) | Self::ChannelCoupling(ch, _) | Self::ProbeRatio(ch,_) | Self::Bandwidth(ch,_) => ch,
            _ => inputs.focus,
        }.number();
        match self {
            Self::EnablePair(a, b) => {
                for ch in [a, b] {
                    if !inputs.enabled[ch.index()] {
                        Self::ChannelEnabled(ch, true).append(message, inputs);
                    }
                }
                inputs.focus = a;
            }
            Self::FocusChannel(ch) => {
                if inputs.enabled[ch.index()] { inputs.focus = ch; }
            }
            Self::SelectChannel(ch) | Self::ToggleChannel(ch) | Self::ChannelEnabled(ch, _) => {
                let on = match self {
                    Self::ChannelEnabled(_, value) => value,
                    Self::ToggleChannel(_) => !inputs.enabled[ch.index()],
                    _ => true,
                };
                inputs.enable(ch, on, !matches!(self, Self::ChannelEnabled(_, _)));
                let _ = write!(message, ":CHAN{}:DISP {};", ch.number(), if on { "ON" } else { "OFF" });
            }
            Self::VoltsPerDiv(v) | Self::ChannelVoltsPerDiv(_, v) => {
                let _ = write!(message, ":CHAN{n}:SCAL {v:e};");
            }
            Self::ChannelInputScaleStep(ch, v) => {
                // The ordinary :SCAL setter also shifts the offset in OOS's expand-around-ground mode.
                // These two setup fields set the coarse gain directly while preserving that preference.
                let n = ch.number();
                let _ = write!(message, ":SYST:SET ch{n}.vdiv={v:e};:SYST:SET ch{n}.vfine=1;");
            }
            Self::OffsetVolts(v) | Self::ChannelOffset(_, v) => {
                let _ = write!(message, ":CHAN{n}:OFFS {v:e};");
            }
            Self::SecondsPerDiv(v) => {
                let _ = write!(message, ":TIM:SCAL {v:e};");
            }
            Self::DelaySeconds(v) => {
                let _ = write!(message, ":TIM:OFFS {v:e};");
            }
            Self::ProbeRatio(_, ratio) => { let _ = write!(message, ":CHAN{n}:PROB {ratio:e};"); }
            Self::Bandwidth(_, band) => { let _ = write!(message, ":CHAN{n}:BWL {};", band.token()); }
            Self::Coupling(c) | Self::ChannelCoupling(_, c) => {
                let _ = write!(message, ":CHAN{n}:COUP {};", c.token());
            }
            Self::Running(true) => message.push_str(":RUN;"),
            Self::Running(false) => message.push_str(":STOP;"),
            Self::EdgeCriteria(ch,slope,v) => {
                let _ = write!(message, ":TRIG:EDGE:SOUR CHAN{};:TRIG:EDGE:SLOP {};:TRIG:EDGE:LEV {v:e};",ch.number(),slope.scpi());
            }
            Self::TriggerLevel(v) => {
                let _ = write!(message, ":TRIG:EDGE:LEV {v:e};");
            }
            Self::TriggerSweep(sweep) => {
                let _ = write!(message, ":TRIG:SWE {};", sweep.scpi());
            }
            Self::Generator(change, _) => {
                let (_, command, value) = change.field();
                let _ = write!(message, ":SOUR1:{command} {value};");
            }
            Self::TriggerSetting(setting) => message.push_str(&setting.scpi()),
            Self::TriggerSlope(slope) => {
                let _ = write!(message, ":TRIG:EDGE:SLOP {};", slope.scpi());
            }
            Self::TriggerSource(ch) => {
                let _ = write!(message, ":TRIG:EDGE:SOUR CHAN{};", ch.number());
            }
            Self::Single => message.push_str(":SING;"),
            Self::ForceTrigger => message.push_str(":TFOR;"),
            Self::Autoset => message.push_str(":AUToscale;"),
            Self::ClearDisplay => message.push_str(":CLEar;"),
            Self::DefaultSetup => message.push_str("*RST;"),
            Self::LogicEnabled(on) => { let _ = write!(message, ":LA:STAT {};", u8::from(on)); }
            Self::LogicLine(n, on) => { let _ = write!(message, ":LA:DIG{n}:DISP {};", u8::from(on)); }
            Self::LogicThreshold(pod, volts) => { let _ = write!(message, ":LA:POD{pod}:THR {volts:e};"); }
        }
    }
}

#[cfg(test)]
mod trigger_tests {
    use super::*;

    #[test]
    fn queued_family_changes_and_unknown_readbacks_cannot_activate_an_edge_copy() {
        use std::io::{Cursor,Read,Write};
        struct Wire {input:Cursor<Vec<u8>>,sent:Vec<u8>}
        impl Read for Wire {
            fn read(&mut self,b:&mut[u8])->io::Result<usize>{self.input.read(b)}
        }
        impl Write for Wire {
            fn write(&mut self,b:&[u8])->io::Result<usize>{self.sent.write(b)}
            fn flush(&mut self)->io::Result<()>{Ok(())}
        }
        let copy=Control::EdgeCriteria(Channel::Ch4,TriggerSlope::Either,0.125);
        let mode=Control::TriggerSetting(crate::trigger_family::Setting::Family(crate::trigger_family::Family::Window));
        for (input,expected) in [(vec![mode,copy,mode],1),(vec![copy,mode],1),(vec![mode,mode,copy],2)]{
            assert_eq!(control_batch_end(&input.into()),expected);
        }
        for token in ["EDGE","WIND","PULS","VID","UNKNOWN"] {
            let wire=Wire{input:Cursor::new(format!("{token}\n").into_bytes()),sent:Vec::new()};
            let mut reader=BufReader::new(wire);
            assert_eq!(allow_edge_copy(&mut reader).unwrap(),token=="EDGE");
            assert_eq!(reader.get_ref().sent,b":TRIG:MODE?\n");
        }
    }

    #[test]
    fn edge_copy_enqueues_only_source_slope_and_level() {
        let mut inputs=Inputs{focus:Channel::Ch1,enabled:[true,false,false,false]};
        let mut command=String::new();
        let level=Control::EdgeCriteria(Channel::Ch3,TriggerSlope::Falling,-0.25);
        level.validate().unwrap();
        level.append(&mut command,&mut inputs);
        assert_eq!(command,":TRIG:EDGE:SOUR CHAN3;:TRIG:EDGE:SLOP NEG;:TRIG:EDGE:LEV -2.5e-1;");
        assert_eq!(inputs.focus,Channel::Ch1);
        assert_eq!(inputs.enabled,[true,false,false,false]);
        assert!(Control::EdgeCriteria(Channel::Ch2,TriggerSlope::Either,f64::NAN).validate().is_err());
    }

    #[test]
    fn centered_zoom_writes_only_the_addressed_input_gain_and_vernier() {
        let mut inputs = Inputs { focus: Channel::Ch1, enabled: [true, true, false, false] };
        let mut message = String::new();
        let gain = Control::ChannelInputScaleStep(Channel::Ch2, 0.02);
        gain.validate().unwrap();
        gain.append(&mut message, &mut inputs);
        assert_eq!(message, ":SYST:SET ch2.vdiv=2e-2;:SYST:SET ch2.vfine=1;");
        for v in [f64::NAN, 0.00005, 0.003, 20.] {
            assert!(Control::ChannelInputScaleStep(Channel::Ch2, v).validate().is_err());
        }
    }

    #[test]
    fn pair_activation_only_enables_missing_inputs_and_focuses_first_key() {
        let control = Control::EnablePair(Channel::Ch4, Channel::Ch2);
        let mut inputs = Inputs { focus: Channel::Ch1, enabled: [true, true, false, false] };
        let mut message = String::new();
        control.append(&mut message, &mut inputs);
        assert_eq!(message, ":CHAN4:DISP ON;");
        assert_eq!(inputs.enabled, [true, true, false, true]);
        assert_eq!(inputs.focus, Channel::Ch4);
        message.clear();
        control.append(&mut message, &mut inputs);
        assert!(message.is_empty());
        assert!(Control::EnablePair(Channel::Ch1, Channel::Ch1).validate().is_err());
    }

    #[test]
    fn timebase_adjustment_preserves_free_run_and_single_arm_is_explicit() {
        let mut message = String::new();
        let mut channel = Inputs { focus: Channel::Ch1, enabled: [true, false, false, false] };
        for command in [
            Control::TriggerSweep(TriggerSweep::FreeRun),
            Control::SecondsPerDiv(0.001),
            Control::TriggerSweep(TriggerSweep::Single),
        ] {
            command.append(&mut message, &mut channel);
        }
        assert_eq!(message, ":TRIG:SWE FREE;:TIM:SCAL 1e-3;:TRIG:SWE SING;");
        message.clear();
        Control::Single.append(&mut message, &mut channel);
        assert_eq!(message, ":SING;");
    }

    #[test]
    fn addressed_controls_configure_an_off_channel_without_changing_focus() {
        let mut inputs = Inputs { focus: Channel::Ch1, enabled: [true, false, false, false] };
        let mut message = String::new();
        for c in [Control::ChannelVoltsPerDiv(Channel::Ch3, 0.5), Control::ChannelOffset(Channel::Ch3, -1.0),
            Control::ChannelCoupling(Channel::Ch3, Coupling::AC), Control::VoltsPerDiv(1.0)] {
            c.validate().unwrap();
            c.append(&mut message, &mut inputs);
        }
        assert_eq!(message, ":CHAN3:SCAL 5e-1;:CHAN3:OFFS -1e0;:CHAN3:COUP AC;:CHAN1:SCAL 1e0;");
        assert_eq!(inputs.active(), Some(Channel::Ch1));
        assert!(!inputs.enabled[2]);
        assert!(Control::ChannelVoltsPerDiv(Channel::Ch3, 0.).validate().is_err());
        assert!(Control::ChannelOffset(Channel::Ch3, f64::NAN).validate().is_err());
    }

    #[test]
    fn focus_routes_queued_vertical_controls_only_to_enabled_channels() {
        let enabled = [true, false, true, false];
        let mut inputs = Inputs { focus: Channel::Ch1, enabled };
        let mut commands = String::new();
        Control::FocusChannel(Channel::Ch3).append(&mut commands, &mut inputs);
        assert!(commands.is_empty());
        assert_eq!(inputs.active(), Some(Channel::Ch3));
        Control::VoltsPerDiv(0.5).append(&mut commands, &mut inputs);
        Control::FocusChannel(Channel::Ch2).append(&mut commands, &mut inputs);
        Control::OffsetVolts(1.0).append(&mut commands, &mut inputs);
        Control::FocusChannel(Channel::Ch1).append(&mut commands, &mut inputs);
        Control::Coupling(Coupling::AC).append(&mut commands, &mut inputs);
        assert_eq!(commands, ":CHAN3:SCAL 5e-1;:CHAN3:OFFS 1e0;:CHAN1:COUP AC;");
        assert_eq!(inputs.enabled, enabled);
    }

    #[test]
    fn repeated_channel_keys_toggle_independently_and_retarget_vertical_controls() {
        let mut inputs = Inputs { focus: Channel::Ch1, enabled: [true, false, false, false] };
        let mut cmd = String::new();
        for op in [Control::ToggleChannel(Channel::Ch2), Control::ToggleChannel(Channel::Ch1),
            Control::ToggleChannel(Channel::Ch1), Control::ToggleChannel(Channel::Ch1),
            Control::VoltsPerDiv(0.5), Control::ToggleChannel(Channel::Ch2)] {
            op.append(&mut cmd, &mut inputs);
        }
        assert_eq!(cmd, ":CHAN2:DISP ON;:CHAN1:DISP OFF;:CHAN1:DISP ON;:CHAN1:DISP OFF;:CHAN2:SCAL 5e-1;:CHAN2:DISP OFF;");
        assert_eq!(inputs.active(), None);
        let mut query = String::new();
        append_frame_query(&mut query, inputs.enabled, 0);
        assert!(!query.contains("WAV:DATA?"));
        Control::ChannelEnabled(Channel::Ch3, true).append(&mut cmd, &mut inputs);
        Control::ChannelEnabled(Channel::Ch4, true).append(&mut cmd, &mut inputs);
        assert_eq!(inputs.active(), Some(Channel::Ch3));
        Control::SelectChannel(Channel::Ch4).append(&mut cmd, &mut inputs);
        assert_eq!(inputs.active(), Some(Channel::Ch4));
        assert!(!cmd.contains("TRIG"));
    }

    #[test]
    fn enabled_channels_share_one_record_with_independent_bin_calibrations() {
        let enabled = [true, false, true, true];
        let mut request = String::new();
        append_frame_query(&mut request, enabled, 0);
        assert_eq!(request.matches(":WAV:DATA?").count(), 3);
        assert_eq!(request.matches(":SYST:STAT?").count(), 1);
        assert_eq!(request.matches('\n').count(), 1);
        assert!(!request.contains("WAV:SOUR CHAN2"));
        let header = "scope hw frames 52 eth0 192.0.2.90;CHAN2;FREE;POS;1;0;1;1;0.001;0;1e9;TD;0.25";
        let mut reply = header.as_bytes().to_vec();
        for (i, scale, unit) in [(0, 1.0, "VOLT"), (2, 0.25, "VOLT"), (3, 2.0, "AMP")] {
            let meta = format!(";{unit};{scale};{};DC;{};1,0,2,1,0.00001,-0.0005,0,{},0,32768;#14",
                i, 0.1 * i as f64, scale / 32768.0);
            reply.extend_from_slice(meta.as_bytes());
            // Delimiters in a WORD are data, even at read-buffer boundaries.
            reply.extend_from_slice(&[b';', b'\n', 0, 128]);
        }
        reply.extend_from_slice(b"\r\n");
        let mut input = BufReader::with_capacity(3, reply.as_slice());
        let batch = read_acquisition(&mut input, &mut Buffers::default(), enabled, 7, 0).unwrap();
        assert_eq!(batch.trigger.source, TriggerSource::Channel(Channel::Ch2));
        assert!(batch.frames[1].is_none() && batch.frames[3].is_none() && batch.non_voltage[3]);
        let a = batch.frames[0].as_ref().unwrap();
        let b = batch.frames[2].as_ref().unwrap();
        assert_eq!((a.hardware_frames, b.hardware_frames, a.sequence, b.sequence), (52, 52, 7, 7));
        assert_eq!(a.received_at, b.received_at);
        assert_eq!(a.samples.len(), 2);
        assert_eq!(b.samples[0], a.samples[0] * 0.25);
        assert_eq!((b.offset_volts, b.volts_per_div, b.dc_volts), (2.0, 0.25, 0.2));
        assert_eq!((b.x_increment, b.x_origin), (0.00001, -0.0005));
        assert!(input.fill_buf().unwrap().is_empty());
        let idle = b"scope hw frames 53 ;CHAN2;NORM;NEG;0;0;0;0;0.001;0;0;WAIT;0.25\n";
        let batch = read_acquisition(&mut &idle[..], &mut Buffers::default(), [false; 4], 8, 0).unwrap();
        assert!(batch.frames.iter().all(Option::is_none));
        assert_eq!(batch.trigger.status, TriggerStatus::Waiting);
    }

    /// Acquisitions take over the storage of the frames that readers let go, and only of those.
    #[test]
    fn a_running_scope_reuses_the_storage_of_retired_frames() {
        const POINTS: usize = 512;
        let shared = Shared::new(String::new(), false);
        let mut buffers = Buffers::default();
        let mut acquire = |n: u16, raw: bool| {
            let flags = if raw { " wave_pairs yes wave_raw yes" } else { "" };
            let mut reply = format!("scope hw frames 52{flags};CHAN1;FREE;POS;1;1;0;0;0.001;0;1e9;TD;0.25").into_bytes();
            for _ in 0..2 {
                reply.extend_from_slice(format!(";VOLT;1;0;DC;0;1,0,{POINTS},1,0.00001,-0.0005,0,1,0,32768;#4{}", 2 * POINTS).as_bytes());
                reply.extend((32768 + n).to_le_bytes().repeat(POINTS));
            }
            for _ in 0..if raw { 2 } else { 0 } {
                reply.extend_from_slice(format!(";1,2,{POINTS},1,1e-8,-1e-3,0,1,0,32768;#4{}", 2 * POINTS).as_bytes());
                reply.extend((32768 + n).to_le_bytes().repeat(POINTS));
            }
            reply.push(b'\n');
            crate::test_alloc::measured(|| {
                shared.mailbox.lock().unwrap().retired.refill(&mut buffers);
                let batch = read_acquisition(&mut reply.as_slice(), &mut buffers, [true, true, false, false], u64::from(n), if raw { 3 } else { 0 }).unwrap();
                shared.publish_channels(format_args!("Waiting for CH{}", n % 4 + 1), batch.frames, Some(Channel::Ch1), Some(batch.enabled), Some(batch.trigger), None, Some(batch.setup));
            })
        };
        assert!((0..4).map(|n| acquire(n, false)).max() > Some(4), "premise: the first acquisitions make the storage");
        for n in 4..8 { assert_eq!(acquire(n, false), 0); }
        assert!((0..4).map(|n| acquire(n, true)).max() >= Some(4), "premise: two raw pages and their samples are new");
        for n in 4..8 { assert_eq!(acquire(n, true), 0); }

        let held = shared.mailbox.lock().unwrap().latest.clone();
        for n in 8..14 { acquire(n, true); }
        assert_eq!((held.status.as_str(), held.frames.iter().flatten().count()), ("Waiting for CH4", 2), "a snapshot that is being read never changes");
        for frame in held.frames.iter().flatten() {
            assert!(frame.sequence == 7 && frame.samples == [7.; POINTS] && frame.phase_raw.as_ref().unwrap().samples == [7.; POINTS]);
        }
        let latest = shared.mailbox.lock().unwrap().latest.clone();
        assert!(latest.frames[1].as_ref().is_some_and(|f| f.sequence == 13 && f.samples == [13.; POINTS]));
        assert!(Arc::ptr_eq(latest.frame.as_ref().unwrap(), latest.frames[0].as_ref().unwrap()));
    }

    #[test]
    fn raw_phase_page_shares_the_screen_record_and_keeps_its_own_sample_grid() {
        let mask = [true,true,false,false];
        let mut query=String::new();
        append_frame_query(&mut query,mask,3);
        assert_eq!(query.matches(":SYST:STAT?").count(),1);
        assert!(query.contains(&format!(":WAV:MODE RAW;:WAV:STAR 1;:WAV:STOP {ANALYSIS_POINTS};")));
        fn reply(raw: &str) -> Vec<u8> {
            let mut r = format!("scope hw frames 21 wave_pairs yes wave_raw {raw};CHAN1;FREE;POS;1;1;0;0;0.001;0;1e8;TD;0").into_bytes();
            for _ in 0..2 {
                r.extend_from_slice(b";VOLT;1;0;DC;0;1,0,2,1,1e-5,-1e-3,0,1,0,32768;#14");
                r.extend_from_slice(&[0,128,1,128]);
            }
            for y in [3,5] {
                r.extend_from_slice(b";1,2,2,1,1e-8,-1e-3,0,0.5,0,32768;#14");
                r.extend_from_slice(&[0,128,y,128]);
            }
            r.push(b'\n');r
        }
        for flag in ["yes","no"] {
            let bytes=reply(flag);let mut input=&bytes[..];
            let batch=read_acquisition(&mut input,&mut Buffers::default(),mask,9,3).unwrap();
            assert!(input.is_empty());
            for (i,peak) in [(0,1.5),(1,2.5)] {
                let frame=batch.frames[i].as_ref().unwrap();
                assert_eq!(frame.hardware_frames,21);
                if flag=="yes" {
                    let data=frame.phase_raw.as_ref().unwrap();
                    assert_eq!((data.x_origin,data.x_increment),(-1e-3,1e-8));
                    assert_eq!(data.samples,[0.,peak]);
                } else {assert!(frame.phase_raw.is_none());}
            }
        }
    }

    #[test]
    fn stream_preserves_free_run_and_rejects_unknown_source() {
        let trigger = TriggerSettings {
            sweep: TriggerSweep::FreeRun,
            source: TriggerSource::Channel(Channel::Ch3),
            slope: TriggerSlope::Falling,
            level_volts: 0.5,
            status: TriggerStatus::Auto,
        };
        let decode = |bytes: &[u8]| TriggerSettings::from_wire(bytes, trigger.level_volts, trigger.status);
        assert_eq!(decode(&trigger.wire()).unwrap(), trigger);
        let mut invalid = trigger.wire();
        invalid[2] = 0xff;
        assert!(decode(&invalid).is_err());
    }
}

#[derive(Debug)]
pub struct PhaseSamples {
    pub samples: Vec<f32>,
    pub x_increment: f64,
    pub x_origin: f64,
}

#[derive(Clone, Debug)]
pub struct Frame {
    pub(crate) timing_cache: OnceLock<crate::timing::Measurement>,
    /// A simultaneous raw memory window when the display transfer contains min/max pairs.
    pub phase_raw: Option<Arc<PhaseSamples>>,
    /// True for time-aligned screen samples, false for independent min/max pairs.
    /// None means the acquisition source did not certify the representation.
    pub timed_samples: Option<bool>,
    /// A display-only baseline while waiting for the first FPGA acquisition.
    pub synthetic_warmup: bool,
    /// Monotonic count of published waveforms, including warm-up frames.
    pub sequence: u64,
    pub channel: Channel,
    pub channel_enabled: [bool; 4],
    /// NORM screen waveform in calibrated volts, in increasing sample time.
    pub samples: Vec<f32>,
    /// OOS VAVG of the acquired channel. NaN if the instrument has no valid
    /// sample mean or if AC/ground coupling cannot measure the input DC.
    pub dc_volts: f64,
    /// Statistics of the transferred display points (possibly peak envelopes).
    pub mean_volts: f64,
    pub rms_volts: f64,
    pub min_volts: f64,
    pub max_volts: f64,
    /// The integer transfer reached a representable rail at least once.
    pub clipped: bool,
    /// Seconds between adjacent display samples.
    pub x_increment: f64,
    /// Instrument-reported ADC rate in samples per second.
    pub adc_sample_rate_hz: f64,
    pub x_origin: f64,
    /// What the samples and every voltage of this frame count: a current probe's are amperes.
    pub unit: MathUnit,
    pub volts_per_div: f64,
    pub offset_volts: f64,
    pub seconds_per_div: f64,
    pub delay_seconds: f64,
    pub coupling: Coupling,
    pub trigger_status: TriggerStatus,
    pub trigger: Option<TriggerSettings>,
    pub running: bool,
    pub trigger_level: f64,
    /// Monotonic acquisition observation on the publishing scope, when transported.
    pub source_elapsed_ns: Option<u64>,
    /// The trigger on the clock of USB packets. Only this machine's own acquisition has it.
    pub trigger_clock: Option<crate::usb_sync::TriggerClock>,
    pub received_at: Instant,
    pub transfer_fps: f64,
    /// The OOS HW source's decoded-frame counter. A new SCPI reply can read
    /// the same accepted picture while stopped or waiting for a trigger.
    pub hardware_frames: u64,
    pub hardware_fps: f64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct InputSetup {
    pub generator: Option<crate::generator::Settings>,
    pub trigger_family: crate::trigger_family::Settings,
    pub trigger_path: crate::trigger_path::Settings,
    pub(crate) options: crate::input_options::All,
    pub vertical: [Option<(f64, f64, Coupling)>; 4],
    pub horizontal: Option<(f64, f64)>,
}

impl InputSetup {
    fn from_frames(frames: &[Option<Frame>; 4]) -> Self {
        let mut setup = Self::default();
        for f in frames.iter().flatten() {
            setup.vertical[f.channel.index()] = Some((f.volts_per_div, f.offset_volts, f.coupling));
            setup.horizontal = Some((f.seconds_per_div, f.delay_seconds));
        }
        setup
    }
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub setup: InputSetup,
    pub ethernet_ip: Option<std::net::Ipv4Addr>,
    pub trigger: Option<TriggerSettings>,
    pub status: String,
    pub frame: Option<Arc<Frame>>,
    pub frames: [Option<Arc<Frame>>; 4],
    pub active_channel: Option<Channel>,
    /// Physical CH1..CH4 readback, including while the selected input is off.
    pub channel_enabled: Option<[bool; 4]>,
}

impl Snapshot {
    /// All enabled channels in a publication come from the same source.
    pub(crate) fn acquired_frames(&self) -> &[Option<Arc<Frame>>; 4] {
        static EMPTY: [Option<Arc<Frame>>; 4] = [None, None, None, None];
        if self.frames.iter().flatten().any(|f| f.synthetic_warmup) {
            &EMPTY
        } else {
            &self.frames
        }
    }
}

/// The retired frames kept: two publications of every channel, as readers may still hold the last.
const RETIRED_FRAMES: usize = 8;

const RETIRED_SNAPSHOTS: usize = 3;

/// Frames and snapshots that left the mailbox. Their storage carries later ones once no reader
/// holds it.
#[derive(Default)]
struct Retired { frames: VecDeque<Arc<Frame>>, snapshots: VecDeque<Arc<Snapshot>> }

impl Retired {
    /// Takes a snapshot in, and returns the oldest one when there are too many.
    fn keep(&mut self, snapshot: Arc<Snapshot>) -> Option<Arc<Snapshot>> {
        for frame in snapshot.frames.iter().flatten() {
            if self.frames.len() == RETIRED_FRAMES { self.frames.pop_front(); }
            self.frames.push_back(frame.clone());
        }
        self.snapshots.push_back(snapshot);
        if self.snapshots.len() > RETIRED_SNAPSHOTS { self.snapshots.pop_front() } else { None }
    }

    /// Snapshots that nobody reads any more let go of their frames.
    fn release(&mut self) {
        for snapshot in self.snapshots.iter_mut().filter_map(Arc::get_mut) {
            snapshot.frame = None;
            snapshot.frames = Default::default();
        }
    }

    /// Gives `buffers` the samples' storage of the frames that nobody reads any more.
    fn refill(&mut self, buffers: &mut Buffers) {
        self.release();
        for frame in self.frames.iter_mut().filter_map(Arc::get_mut) {
            if frame.samples.capacity() > 0 && buffers.samples.len() < 4 { buffers.samples.push(std::mem::take(&mut frame.samples)); }
            if buffers.phase.len() < 4 { buffers.phase.extend(frame.phase_raw.take_if(|raw| Arc::get_mut(raw).is_some())); }
        }
    }

    /// A snapshot that nobody reads any more, or a new one.
    fn snapshot(&mut self) -> Arc<Snapshot> {
        self.snapshots.iter_mut().position(|s| Arc::get_mut(s).is_some()).and_then(|i| self.snapshots.remove(i)).unwrap_or_default()
    }

    /// `frame` in the place of one that nobody reads any more, and that one: first those whose
    /// samples' storage is already in use again.
    fn share(&mut self, frame: Frame) -> (Arc<Frame>, Option<Frame>) {
        let mut free = |emptied: bool| self.frames.iter_mut().position(|f| Arc::get_mut(f).is_some_and(|f| !emptied || f.samples.capacity() == 0));
        let Some(mut slot) = free(true).or_else(|| free(false)).and_then(|i| self.frames.remove(i)) else { return (Arc::new(frame), None) };
        let old = std::mem::replace(Arc::get_mut(&mut slot).unwrap(), frame);
        (slot, Some(old))
    }
}

struct Mailbox {
    latest: Arc<Snapshot>,
    retired: Retired,
    online: bool,
    controls: VecDeque<Control>,
    viewer_control_error: Option<String>,
}

struct Shared {
    deep_endpoint: Mutex<Option<(SocketAddr,String)>>,
    deep_busy: AtomicBool,
    phase_mask: std::sync::atomic::AtomicU8,
    /// The channels whose spectrum something shows or compares. The others get no FFT.
    spectrum_mask: std::sync::atomic::AtomicU8,
    /// How many more display ticks a status read keeps every channel's spectrum computed.
    spectrum_reads: std::sync::atomic::AtomicU8,
    generator_wanted: AtomicBool,
    trigger_path_wanted: AtomicBool,
    session_started: Mutex<Option<Instant>>,
    logic: Arc<logic_capture::LogicBus>,
    spectra: [OnceLock<crate::spectrum::SpectrumWorker>; 4],
    /// Starts the threads a page may have. Without it the page's own thread does their work.
    #[cfg(target_arch = "wasm32")]
    spawner: OnceLock<makepad_widgets::makepad_platform::thread::ThreadSpawner>,
    /// The channel where [`Capture::step_spectra`] continues, and not before when.
    next_spectrum: Mutex<(usize, Option<Instant>)>,
    mailbox: Mutex<Mailbox>,
    stopping: AtomicBool,
    /// This process acquires, so its stream subscribers get each publication at once. Never
    /// set for a viewer, which would pass on the stream it shows.
    publish_stream: bool,
}

impl Shared {
    fn new(status: String, publish_stream: bool) -> Self {
        Self {
            deep_endpoint: Default::default(), deep_busy: Default::default(),
            phase_mask: Default::default(), spectrum_mask: Default::default(), spectrum_reads: Default::default(), generator_wanted: Default::default(), trigger_path_wanted: Default::default(),
            session_started: Mutex::new(None),
            logic: Arc::new(logic_capture::LogicBus::new(publish_stream)),
            spectra: Default::default(),
            #[cfg(target_arch = "wasm32")]
            spawner: Default::default(),
            next_spectrum: Default::default(),
            stopping: AtomicBool::new(false),
            publish_stream,
            mailbox: Mutex::new(Mailbox {
                latest: Arc::new(Snapshot { status, ..Default::default() }),
                retired: Retired::default(),
                online: false,
                controls: VecDeque::new(),
                viewer_control_error: None,
            }),
        }
    }

    fn spectrum(&self, i: usize) -> &crate::spectrum::SpectrumWorker {
        #[cfg(target_arch = "wasm32")]
        return self.spectra[i].get_or_init(|| crate::spectrum::SpectrumWorker::in_page(self.spawner.get()));
        #[cfg(not(target_arch = "wasm32"))]
        self.spectra[i].get_or_init(Default::default)
    }

    fn phase_wanted(&self) -> bool { self.phase_mask.load(Ordering::Relaxed) != 0 }

    /// Queues the FFT of each frame whose channel is in `mask`. The caller holds the mailbox, so
    /// a frame arriving as its channel becomes wanted is offered once and in order.
    fn offer_spectra(&self, frames: &[Option<Arc<Frame>>; 4], mask: u8) {
        for (i, (slot, frame)) in self.spectra.iter().zip(frames).enumerate() {
            if let Some(f) = frame.as_ref().filter(|f| !f.synthetic_warmup) {
                if mask & (1 << i) != 0 { self.spectrum(i).offer(Arc::clone(f)); }
            } else if let Some(worker) = slot.get() {
                worker.clear();
            }
        }
    }

    /// Computes the spectra of the channels in `mask` from now on. A channel new to it starts
    /// with the frame on display: a stopped scope sends no other.
    fn watch_spectrum(&self, mask: u8) {
        let reads = self.spectrum_reads.load(Ordering::Relaxed);
        if reads > 0 { self.spectrum_reads.store(reads - 1, Ordering::Relaxed); }
        let mask = if reads > 0 { 0x0f } else { mask };
        if self.spectrum_mask.load(Ordering::Relaxed) == mask { return; }
        let mailbox = self.mailbox.lock().unwrap();
        let fresh = mask & !self.spectrum_mask.swap(mask, Ordering::Relaxed);
        self.offer_spectra(&mailbox.latest.frames, fresh);
    }

    fn publish(
        &self,
        status: impl Display,
        frame: Option<Frame>,
        channel_enabled: Option<[bool; 4]>,
        trigger: Option<TriggerSettings>,
        ethernet_ip: Option<std::net::Ipv4Addr>,
    ) {
        let active = frame.as_ref().map(|f| f.channel);
        let mut frames = std::array::from_fn(|_| None);
        if let Some(ch) = active { frames[ch.index()] = frame; }
        self.publish_channels(status, frames, active, channel_enabled, trigger, ethernet_ip, None);
    }

    fn publish_channels(&self, status: impl Display, frames: [Option<Frame>; 4], active_channel: Option<Channel>,
        channel_enabled: Option<[bool; 4]>, trigger: Option<TriggerSettings>, ethernet_ip: Option<std::net::Ipv4Addr>, setup: Option<InputSetup>)
    {
        let setup = setup.unwrap_or_else(|| InputSetup::from_frames(&frames));
        let mut mailbox = self.mailbox.lock().unwrap();
        mailbox.retired.release();
        // What the reused frames held, dropped after the mailbox is free again.
        let mut spent = [const { None::<Frame> }; 4];
        let mut frames = frames.into_iter().zip(&mut spent).map(|(entry, spent)| {
            let (frame, old) = mailbox.retired.share(entry?);
            *spent = old;
            Some(frame)
        });
        let frames: [_; 4] = std::array::from_fn(|_| frames.next().flatten());
        let frame = active_channel.and_then(|ch| frames[ch.index()].clone());
        self.offer_spectra(&frames, self.spectrum_mask.load(Ordering::Relaxed));
        let mut next = mailbox.retired.snapshot();
        let snapshot = Arc::get_mut(&mut next).unwrap();
        let mut text = std::mem::take(&mut snapshot.status);
        match mailbox.viewer_control_error.as_ref().filter(|_| frame.is_some()) {
            Some(error) => rewrite(&mut text, error),
            None => rewrite(&mut text, status),
        };
        *snapshot = Snapshot { setup, ethernet_ip, trigger, status: text, frame, frames, active_channel, channel_enabled };
        let old = std::mem::replace(&mut mailbox.latest, next);
        let old = mailbox.retired.keep(old);
        let published = mailbox.latest.clone();
        drop(mailbox);
        if self.publish_stream { crate::stream::publish(Some(&published)); }
        #[cfg(target_os = "macos")]
        crate::data_log::observe(&published, &self.session_started);
        drop(old);
    }

    /// Changes the settings shown with the current waveform.
    fn revise_setup(&self, revise: impl FnOnce(&mut InputSetup)) {
        let mut mailbox = self.mailbox.lock().unwrap();
        revise(&mut Arc::make_mut(&mut mailbox.latest).setup);
        let published = mailbox.latest.clone();
        drop(mailbox);
        if self.publish_stream { crate::stream::publish(Some(&published)); }
    }
}

enum ScopeTarget {
    Configured(String),
    #[cfg(target_os = "macos")]
    Bonjour,
}

impl ScopeTarget {
    fn status(&self) -> String {
        match self {
            Self::Configured(address) => format!("Connecting to {address}"),
            #[cfg(target_os = "macos")]
            Self::Bonjour => "Searching for a Rigol DHO924S on the local network".into(),
        }
    }

    fn endpoints(&self, _stop: &AtomicBool) -> io::Result<Vec<SocketAddr>> {
        match self {
            Self::Configured(address) => address.to_socket_addrs().map(Iterator::collect),
            #[cfg(target_os = "macos")]
            Self::Bonjour => discovery::endpoints(_stop),
        }
    }
}

enum Source {
    Scope(ScopeTarget),
    Viewer(remote_capture::Input, Option<PathBuf>),
    #[cfg(makepad_os)]
    DirectDho900,
    /// The web page that hosts this viewer delivers a scope's stream.
    #[cfg(any(target_arch = "wasm32", test))]
    HostPage,
}

enum ControlTransport {
    Scope,
    ReadOnly,
    /// A viewer's controls, forwarded by a worker. The path is its Splash control socket.
    Remote(SyncSender<Control>, Option<PathBuf>),
    /// The hosting page's link, which carries the records in and the controls out.
    #[cfg(any(target_arch = "wasm32", test))]
    HostPage(Mutex<remote_capture::HostLink>),
}

pub struct Capture {
    shared: Arc<Shared>,
    worker: thread::Thread,
    control: ControlTransport,
    pub(crate) fixture_authority:Arc<crate::fixture_drive::Authority>,
    /// Routes LAN subscribers' controls to this instrument while it acquires.
    _control_sink: Option<crate::stream::ControlSinkGuard>,
    _owner: Arc<Owner>,
}

#[cfg(test)]
pub(crate) fn session_active() -> bool {
    ACTIVE.load(Ordering::Acquire)
}

/// Checks a control before any transport takes it.
fn admit(control: Control, fixture: &crate::fixture_drive::Authority) -> Result<(), String> {
    control.validate()?;
    if fixture.occupied() && matches!(control, Control::Generator(..) | Control::DefaultSetup) {
        return Err("Stop component testing before changing generator or restoring setup".into());
    }
    Ok(())
}

/// Hands a control to the acquiring worker without blocking. A full mailbox can be
/// retried; the effective setting comes back from the scope in a snapshot.
fn queue(shared: &Shared, worker: &thread::Thread, control: Control) -> Result<(), String> {
    let mut mailbox = shared.mailbox.lock().unwrap();
    if !mailbox.online {
        return Err("The instrument is disconnected.".into());
    }
    if mailbox.controls.len() == CONTROL_CAPACITY {
        return Err("Controls are busy. Retry the setting.".into());
    }
    mailbox.controls.push_back(control);
    drop(mailbox);
    worker.unpark();
    Ok(())
}

// Lives in the worker so a replacement cannot overlap an in-flight operation.
struct Owner;

impl Drop for Owner {
    fn drop(&mut self) {
        ACTIVE.store(false, Ordering::Release);
    }
}

impl Capture {
    pub fn start(endpoint: SocketAddr) -> io::Result<Self> {
        Self::start_named(endpoint.to_string())
    }

    pub fn start_named(endpoint: String) -> io::Result<Self> {
        Self::open(Source::Scope(ScopeTarget::Configured(endpoint)))
    }

    #[cfg(target_os = "macos")]
    pub fn discover() -> io::Result<Self> {
        Self::open(Source::Scope(ScopeTarget::Bonjour))
    }

    pub fn start_stream(stream_path: PathBuf, control_path: Option<PathBuf>) -> io::Result<Self> {
        Self::open(Source::Viewer(
            remote_capture::Input::Socket(stream_path),
            control_path,
        ))
    }

    pub fn start_stdin(control_path: Option<PathBuf>) -> io::Result<Self> {
        Self::open(Source::Viewer(remote_capture::Input::Stdin, control_path))
    }

    /// Views a MakepadOS scope's LAN stream at `host:port`. Controls travel on the same connection.
    pub fn start_tcp_stream(address: String) -> io::Result<Self> {
        Self::open(Source::Viewer(remote_capture::Input::Tcp(address, Default::default()), None))
    }

    /// Views the stream that the hosting page passes to [`Self::host_bytes`]. It needs no
    /// thread: the page's events and the display's frames drive it.
    #[cfg(any(target_arch = "wasm32", test))]
    pub fn start_host_page() -> io::Result<Self> {
        Self::open(Source::HostPage)
    }

    /// Bytes from the hosting page. Channel 0 is its connection, one byte: 1 is up and
    /// 0 is lost. Channel 1 is one publication of the scope's stream and may come twice.
    /// Channel 3 is the records that come only when they change, each once and in order.
    #[cfg(any(target_arch = "wasm32", test))]
    pub fn host_bytes(&self, channel: u32, bytes: &[u8]) {
        let ControlTransport::HostPage(link) = &self.control else { return };
        let mut link = link.lock().unwrap();
        match (channel, bytes) {
            (0, [up]) => link.connected(*up != 0, &self.shared),
            (1 | 3, records) => link.publication(records, &self.shared),
            _ => {}
        }
    }

    /// Stream request and control lines for the hosting page to send. Call once per frame.
    #[cfg(any(target_arch = "wasm32", test))]
    pub fn host_lines(&self) -> Option<Vec<u8>> {
        let ControlTransport::HostPage(link) = &self.control else { return None };
        link.lock().unwrap().lines(&self.shared)
    }

    #[cfg(makepad_os)]
    pub fn start_dho900_direct() -> io::Result<Self> {
        Self::open(Source::DirectDho900)
    }

    fn open(source: Source) -> io::Result<Self> {
        ACTIVE
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| {
                io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "A capture session is already active",
                )
            })?;
        let owner = Arc::new(Owner);
        let status = match &source {
            Source::Scope(target) => target.status(),
            Source::Viewer(input, _) => input.waiting(),
            // Seeded below with the 0 V trace before the first frame reads it.
            #[cfg(makepad_os)]
            Source::DirectDho900 => String::new(),
            #[cfg(any(target_arch = "wasm32", test))]
            Source::HostPage => format!("{} · connecting", remote_capture::HOST_PAGE),
        };
        let publish_stream = match &source {
            Source::Scope(_) => true,
            Source::Viewer(..) => false,
            #[cfg(makepad_os)]
            Source::DirectDho900 => true,
            #[cfg(any(target_arch = "wasm32", test))]
            Source::HostPage => false,
        };
        let shared = Arc::new(Shared::new(status, publish_stream));
        // Subscribers hear that there is no logic status yet.
        if publish_stream { shared.logic.reset(); }
        let route = match &source {
            Source::Viewer(remote_capture::Input::Tcp(_, link), _) => Some(remote_capture::ControlRoute::Tcp(link.clone())),
            Source::Viewer(_, path) => path.clone().map(remote_capture::ControlRoute::Socket),
            _ => None,
        };
        let control = match route {
            Some(route) => {
                let (tx, rx) = mpsc::sync_channel(CONTROL_CAPACITY);
                let state = Arc::clone(&shared);
                let control_owner = owner.clone();
                let socket = route.socket();
                thread::Builder::new()
                    .name("dso-viewer-controls".into())
                    .spawn(move || {
                        let _owner = control_owner;
                        remote_capture::controls(route, rx, state);
                    })?;
                ControlTransport::Remote(tx, socket)
            }
            None if matches!(source, Source::Viewer(..)) => ControlTransport::ReadOnly,
            #[cfg(any(target_arch = "wasm32", test))]
            None if matches!(source, Source::HostPage) => ControlTransport::HostPage(Default::default()),
            None => ControlTransport::Scope,
        };
        let can_control = !matches!(control, ControlTransport::ReadOnly);
        let state = Arc::clone(&shared);
        let reader_owner = owner.clone();
        let acquire: Option<Box<dyn FnOnce() + Send>> = match source {
            Source::Scope(endpoint) => Some(Box::new(move || run(endpoint, state))),
            Source::Viewer(input, _) => Some(Box::new(move || remote_capture::run(input, can_control, state))),
            #[cfg(any(target_arch = "wasm32", test))]
            Source::HostPage => None,
            // The first frame draws the 0 V trace while the FPGA still attaches.
            #[cfg(makepad_os)]
            Source::DirectDho900 => {
                let direct = dho900_direct::DirectState::starting(&state, Instant::now());
                Some(Box::new(move || dho900_direct::run(direct, state)))
            }
        };
        let worker = match acquire {
            Some(acquire) => thread::Builder::new()
                .name("dso-acquisition".into())
                .spawn(move || {
                    let _owner = reader_owner;
                    acquire()
                })?.thread().clone(),
            None => thread::current(),
        };
        let fixture_authority: Arc<crate::fixture_drive::Authority> = Default::default();
        let control_sink = matches!(control, ControlTransport::Scope).then(|| {
            let (shared, worker, fixture) = (shared.clone(), worker.clone(), fixture_authority.clone());
            crate::stream::register_control_sink(Arc::new(move |control| {
                admit(control, &fixture)?;
                queue(&shared, &worker, control)
            }))
        });
        Ok(Self {
            shared,
            worker,
            control,
            fixture_authority,
            _control_sink: control_sink,
            _owner: owner,
        })
    }

    /// Lets this capture's analyses run on the page's worker threads. Call it before the first.
    #[cfg(target_arch = "wasm32")]
    pub fn use_threads(&self, spawner: makepad_widgets::makepad_platform::thread::ThreadSpawner) { let _ = self.shared.spawner.set(spawner); }

    pub fn spectrum_for(&self, channel: Channel) -> &crate::spectrum::SpectrumWorker {
        self.shared.spectrum(channel.index())
    }

    pub fn latest(&self) -> Arc<Snapshot> {
        self.shared.mailbox.lock().unwrap().latest.clone()
    }

    pub fn watch_generator(&self, on:bool) { self.shared.generator_wanted.store(on,Ordering::Release); }
    pub fn watch_trigger_path(&self, on:bool) { self.shared.trigger_path_wanted.store(on,Ordering::Release); }

    pub fn watch_phase(&self, mask: u8) {
        self.shared.phase_mask.store(mask, Ordering::Relaxed);
    }

    /// The channels whose spectrum the display shows or compares, told each display tick.
    pub fn set_spectrum_mask(&self, mask: u8) { self.shared.watch_spectrum(mask); }

    /// The spectrum of `frame` for a reader without a pane. A channel without FFTs gets one here
    /// and is computed for a while, so that readings in a row cost no more.
    pub fn read_spectrum(&self, frame: &Frame) -> Option<Arc<crate::spectrum::Spectrum>> {
        if frame.synthetic_warmup { return None; }
        self.shared.spectrum_reads.store(120, Ordering::Relaxed);
        let worker = self.spectrum_for(frame.channel);
        if self.shared.spectrum_mask.load(Ordering::Relaxed) & (1 << frame.channel.index()) != 0 {
            return worker.latest_for(frame);
        }
        worker.analyze_here(frame).map(Arc::new)
    }

    pub fn watch_logic(&self, wanted: bool) {
        self.shared.logic.watch(wanted);
    }

    pub fn logic(&self) -> Arc<LogicSnapshot> { self.shared.logic.latest() }

    pub fn session_started(&self) -> Option<Instant> { *self.shared.session_started.lock().unwrap() }

    /// Local I/O belongs only to the instrument acquiring from its verified OOS hardware source.
    pub(crate) fn is_on_scope(&self) -> bool {
        cfg!(all(target_os = "linux", target_arch = "aarch64"))
            && matches!(self.control, ControlTransport::Scope)
            && self.shared.deep_endpoint.lock().unwrap().as_ref().is_some_and(|(addr, serial)| {
                addr.ip().is_loopback() && addr.port() == 5555 && !serial.is_empty() && serial != "0"
            })
    }

    pub(crate) fn verified_endpoint(&self)->Option<(SocketAddr,String)> { self.shared.deep_endpoint.lock().unwrap().clone() }

    pub fn fixture_route(&self)->Option<crate::fixture_drive::Route>{
        use crate::fixture_drive::Route;
        match &self.control {
            ControlTransport::ReadOnly=>None,
            ControlTransport::Remote(_,path)=>path.clone().map(Route::Socket),
            #[cfg(any(target_arch = "wasm32", test))]
            ControlTransport::HostPage(_)=>None,
            ControlTransport::Scope=>{
                let (addr,serial)=self.shared.deep_endpoint.lock().unwrap().clone()?;
                if serial.is_empty() || serial=="0"{return None;}
                if addr.ip().is_loopback() { return cfg!(target_os="linux").then_some(Route::Local(addr,serial)); }
                #[cfg(target_os="macos")] {Some(Route::Ssh(addr.ip(),serial))}
                #[cfg(not(target_os="macos"))] {None}
            }
        }
    }
    pub fn can_control(&self) -> bool {
        !matches!(self.control, ControlTransport::ReadOnly)
    }

    /// Submission is nonblocking. A full mailbox can be retried on the next UI
    /// frame. The effective setting comes back from the scope in a snapshot.
    pub fn set(&self, control: Control) -> Result<(), String> {
        admit(control, &self.fixture_authority)?;
        match &self.control {
            ControlTransport::ReadOnly => Err(
                "Read-only stream viewer. Open a control socket to change the scope.".into(),
            ),
            ControlTransport::Remote(tx,_) => tx.try_send(control).map_err(|error| match error {
                TrySendError::Full(_) => "Controls are busy. Retry the setting.".into(),
                TrySendError::Disconnected(_) => {
                    "The remote control worker has stopped.".into()
                }
            }),
            #[cfg(any(target_arch = "wasm32", test))]
            ControlTransport::HostPage(link) => link.lock().unwrap().send(control),
            ControlTransport::Scope => queue(&self.shared, &self.worker, control),
        }
    }

    /// Runs one waiting spectrum here when no thread does, a channel at a time so that a
    /// frame never pays for all of them. They get a fifth of the time: a page whose code the
    /// browser only interprets keeps its frames, and shows the spectra it has the time for.
    pub fn step_spectra(&self) {
        let mut next = self.shared.next_spectrum.lock().unwrap();
        let begun = Instant::now();
        if next.1.is_some_and(|at| begun < at) { return; }
        for i in (0..4).map(|i| (next.0 + i) % 4) {
            if self.shared.spectra[i].get().is_some_and(|worker| worker.step()) {
                let done = Instant::now();
                *next = ((i + 1) % 4, Some(done + (done - begun) * 4));
                return;
            }
        }
    }

    /// The app shuts down: its threads leave, whoever still holds it.
    pub fn end(&self) {
        self.fixture_authority.shutdown();
        self.shared.stopping.store(true, Ordering::Release);
        self.worker.unpark();
        for worker in self.shared.spectra.iter().filter_map(OnceLock::get) { worker.stop(); }
    }
}

impl Drop for Capture {
    fn drop(&mut self) { self.end(); }
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn finite(text: &str, field: &str) -> io::Result<f64> {
    text.parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .ok_or_else(|| invalid(format!("Invalid {field}: {text}")))
}

fn positive(text: &str, field: &str) -> io::Result<f64> {
    let value = finite(text, field)?;
    if value <= 0.0 {
        return Err(invalid(format!("Nonpositive {field}")));
    }
    Ok(value)
}

/// Read one text field; never line-scan an arbitrary binary payload. A valid
/// diagnostic field is a few hundred ASCII bytes on 0.1.14.
fn text_field(input: &mut impl BufRead, end: u8, out: &mut Vec<u8>) -> io::Result<()> {
    out.clear();
    loop {
        let bytes = input.fill_buf()?;
        if bytes.is_empty() {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let n = bytes
            .iter()
            .position(|&b| b == end || b == b'\n')
            .unwrap_or(bytes.len());
        if out.len() + n > 8192 {
            return Err(invalid("Oversized SCPI metadata field"));
        }
        out.extend_from_slice(&bytes[..n]);
        let terminator = bytes.get(n).copied();
        input.consume(n + usize::from(terminator.is_some()));
        match terminator {
            Some(b) if b == end => return Ok(()),
            Some(_) => {
                return Err(invalid(format!(
                    "Incomplete SCPI response: {}",
                    String::from_utf8_lossy(out)
                )))
            }
            None => {}
        }
    }
}

struct Response<'a, R> {
    input: &'a mut R,
    scratch: Vec<u8>,
}

impl<R: BufRead> Response<'_, R> {
    fn field(&mut self, end: u8) -> io::Result<&str> {
        text_field(self.input, end, &mut self.scratch)?;
        std::str::from_utf8(&self.scratch)
            .map(str::trim)
            .map_err(|_| invalid("Invalid SCPI text"))
    }
}

#[derive(Debug)]
struct Calibration {
    points: usize,
    time_step: f64,
    first_time: f64,
    volts_per_code: f64,
    zero_code: f64,
}

impl Calibration {
    fn parse_mode(text: &str, mode: &str) -> io::Result<Self> {
        let mut fields = text.split(',');
        let mut next = || {
            fields
                .next()
                .map(str::trim)
                .ok_or_else(|| invalid("Truncated waveform preamble"))
        };
        if next()? != "1" || next()? != mode {
            return Err(invalid("Unexpected waveform transfer mode or word format"));
        }
        let points = next()?
            .parse::<usize>()
            .map_err(|_| invalid("Invalid waveform point count"))?;
        if points > RESPONSE_LIMIT / 2 || next()? != "1" {
            return Err(invalid("Invalid waveform dimensions"));
        }
        let time_step = finite(next()?, "sample interval")?;
        let origin = finite(next()?, "time origin")?;
        let reference = finite(next()?, "time reference")?;
        let volts_per_code = positive(next()?, "volts per code")?;
        let zero_code = finite(next()?, "Y origin")? + finite(next()?, "Y reference")?;
        let first_time = origin - reference * time_step;
        if fields.next().is_some()
            || (points > 0 && time_step <= 0.0)
            || !first_time.is_finite()
            || !zero_code.is_finite()
        {
            return Err(invalid("Invalid waveform calibration"));
        }
        Ok(Self {
            points,
            time_step,
            first_time,
            volts_per_code,
            zero_code,
        })
    }
}

fn read_block(input: &mut impl Read, points: usize, payload: &mut Vec<u8>, terminator: u8) -> io::Result<()> {
    let mut header = [0; 2];
    input.read_exact(&mut header)?;
    if header[0] != b'#' || !(b'1'..=b'9').contains(&header[1]) {
        return Err(invalid("Expected a definite-length SCPI block"));
    }
    let mut digits = [0; 9];
    let digits = &mut digits[..usize::from(header[1] - b'0')];
    input.read_exact(digits)?;
    let mut length = 0usize;
    for &digit in digits.iter() {
        if !digit.is_ascii_digit() {
            return Err(invalid("Invalid SCPI block length"));
        }
        length = length * 10 + usize::from(digit - b'0');
    }
    if length > RESPONSE_LIMIT || Some(length) != points.checked_mul(2) {
        return Err(invalid(format!(
            "Waveform block has {length} bytes for {points} WORD samples"
        )));
    }
    payload.resize(length, 0);
    input.read_exact(payload)?;
    let mut end = [0];
    input.read_exact(&mut end)?;
    if terminator == b'\n' && end[0] == b'\r' {
        input.read_exact(&mut end)?;
    }
    if end[0] != terminator {
        return Err(invalid("Missing waveform terminator"));
    }
    Ok(())
}

struct Trace {
    samples: Vec<f32>,
    mean: f64,
    rms: f64,
    min: f64,
    max: f64,
    clipped: bool,
}

/// Decodes into the storage of `samples`.
fn decode(cal: &Calibration, payload: &[u8], mut samples: Vec<f32>) -> io::Result<Trace> {
    samples.clear();
    samples.reserve_exact(cal.points);
    let (mut sum, mut squares, mut min, mut max) = (0.0, 0.0, f64::INFINITY, f64::NEG_INFINITY);
    let mut clipped = false;
    for word in payload.chunks_exact(2) {
        let code = u16::from_le_bytes([word[0], word[1]]);
        let volts = (f64::from(code) - cal.zero_code) * cal.volts_per_code;
        if !(volts as f32).is_finite() {
            return Err(invalid("Calibrated voltage is out of range"));
        }
        samples.push(volts as f32);
        clipped |= code == 0 || code == u16::MAX;
        min = min.min(volts);
        max = max.max(volts);
        sum += volts;
        squares += volts * volts;
    }
    let n = samples.len() as f64;
    Ok(Trace {
        samples,
        mean: sum / n,
        rms: (squares / n).sqrt(),
        min,
        max,
        clipped,
    })
}

// In 0.1.14 the "hw frames" field exists exclusively on the physical HW source.
// The generic frames/fps fields count OOS UI activity, including on the demo.
fn hardware_counter(state: &str) -> io::Result<u64> {
    state
        .split_once(" hw frames ")
        .and_then(|(_, tail)| tail.split_whitespace().next())
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| invalid("OOS physical acquisition source is unavailable"))
}

fn check_instrument(input: &mut BufReader<TcpStream>) -> io::Result<String> {
    input.get_mut().write_all(b"*IDN?;:SYST:STAT?\n")?;
    let mut reply = Response {
        input,
        scratch: Vec::new(),
    };
    let id = reply.field(b';')?;
    let mut fields = id.split(',');
    if fields.next() != Some("OOS") || fields.next() != Some("DHO924S") {
        return Err(invalid(format!("Expected OOS on a DHO924S, received {id}")));
    }
    let serial = fields.next().unwrap_or_default().trim().to_owned();
    hardware_counter(reply.field(b'\n')?)?;
    Ok(serial)
}

fn confirm_scope(remembered: &mut Option<String>, serial: String) -> io::Result<()> {
    if let Some(expected) = remembered {
        if *expected != serial { return Err(invalid("Waiting for the previously connected Rigol")); }
    } else if !serial.is_empty() && serial != "0" {
        *remembered = Some(serial);
    }
    Ok(())
}

const MASK_QUERY: &str = ":CHAN1:DISP?;:CHAN2:DISP?;:CHAN3:DISP?;:CHAN4:DISP?";

fn read_mask<R: BufRead>(reply: &mut Response<'_, R>, end: u8) -> io::Result<[bool; 4]> {
    let mut mask = [false; 4];
    for (i, on) in mask.iter_mut().enumerate() {
        *on = match reply.field(if i == 3 { end } else { b';' })? {
            "0" => false,
            "1" => true,
            _ => return Err(invalid("Invalid channel display state")),
        };
    }
    Ok(mask)
}

// OOS writes all four pattern cells at once. Resolve addressed edits from a fresh
// readback and fold queued edits in order so another cell keeps its current value.
fn resolve_pattern_edits(input:&mut BufReader<TcpStream>,controls:&mut VecDeque<Control>)->io::Result<bool>{
    use crate::{trigger_family::Setting::Qualifier,trigger_qualifier::Change};
    if !controls.iter().any(|c|matches!(c,Control::TriggerSetting(Qualifier(v)) if v.addressed())){return Ok(true);}
    input.get_mut().write_all(b":SYST:GET? pat;:SYST:GET? pat_levels;*OPC?\n")?;
    let mut reply=Response{input,scratch:Vec::new()};
    let fields:Vec<_>=reply.field(b'\n')?.split(';').map(str::trim).collect();
    let (mut bits,mut levels)=(None,None);
    if let [b,v,"1"]=fields.as_slice(){
        if let Some(Change::Pattern(all))=Change::parse("pat",b){bits=Some(all);}
        if let Some(Change::Levels(all))=Change::parse("pat_levels",v){levels=Some(all);}
    }
    let mut resolved=true;
    controls.retain_mut(|control|{
        let Control::TriggerSetting(Qualifier(edit))=control else{return true;};
        match *edit{
            Change::Pattern(all)=>bits=Some(all),Change::Levels(all)=>levels=Some(all),
            Change::BitAt(i,v)=>{let Some(all)=&mut bits else{resolved=false;return false;};all[i as usize]=v;*edit=Change::Pattern(*all);}
            Change::LevelAt(i,v)=>{let Some(all)=&mut levels else{resolved=false;return false;};all[i as usize]=v;*edit=Change::Levels(*all);}
            _=>{}
        }
        true
    });
    Ok(resolved)
}

fn query_mask(input: &mut BufReader<TcpStream>) -> io::Result<[bool; 4]> {
    writeln!(input.get_mut(), "{MASK_QUERY}")?;
    read_mask(&mut Response { input, scratch: Vec::new() }, b'\n')
}

/// Longest time-domain window accepted by the spectrum analyzer.
pub(crate) const ANALYSIS_POINTS: usize = 32_768;

fn append_frame_query(message: &mut String, requested: [bool; 4], raw_mask: u8) {
    // OOS executes a semicolon program without yielding. All channels see
    // the same decoded hardware record, including with other SCPI clients.
    let _ = write!(message, ":SYST:STAT?;:TRIG:EDGE:SOUR?;:TRIG:SWE?;:TRIG:EDGE:SLOP?;{MASK_QUERY};\
        :TIM:SCAL?;:TIM:OFFS?;:ACQ:SRAT?;:TRIG:STAT?;:TRIG:EDGE:LEV?");
    let count = requested.iter().filter(|&&on| on).count();
    if count != 0 {
        // Budget room for metadata and all definite-length blocks in the
        // service's 64 MiB limit. Normal display waveforms are much smaller.
        let raw_bytes = raw_mask.count_ones() as usize * ANALYSIS_POINTS * 2;
        let limit = (RESPONSE_LIMIT - 8192 - raw_bytes) / (2 * count);
        let _ = write!(message, ";:WAV:MODE NORM;:WAV:FORM WORD;:WAV:STAR 1;:WAV:STOP {limit}");
        for ch in Channel::ALL.into_iter().filter(|ch| requested[ch.index()]) {
            let n = ch.number();
            let _ = write!(message, ";:WAV:SOUR CHAN{n};:CHAN{n}:UNIT?;:CHAN{n}:SCAL?;:CHAN{n}:OFFS?;\
                :CHAN{n}:COUP?;:MEAS:ITEM? VAVG,CHAN{n};:WAV:PRE?;:WAV:DATA?");
        }
    }
    if raw_mask != 0 {
        // Page the same absolute sample indices on both axes, in the same
        // compound transaction as the screen frames. No hardware mode changes.
        let _ = write!(message, ";:WAV:MODE RAW;:WAV:STAR 1;:WAV:STOP {ANALYSIS_POINTS}");
        for ch in Channel::ALL.into_iter().filter(|ch| raw_mask & (1<<ch.index()) != 0) {
            let _ = write!(message, ";:WAV:SOUR CHAN{};:WAV:PRE?;:WAV:DATA?", ch.number());
        }
        message.push_str(";:WAV:MODE NORM");
    }
    message.push('\n');
}

struct Acquisition {
    phase_raw_available: bool,
    setup: InputSetup,
    frames: [Option<Frame>; 4],
    enabled: [bool; 4],
    trigger: TriggerSettings,
    ethernet_ip: Option<std::net::Ipv4Addr>,
    non_voltage: [bool; 4],
}

/// What reading an acquisition writes into, kept from one to the next.
#[derive(Default)]
struct Buffers {
    field: Vec<u8>,
    payload: Vec<u8>,
    /// The samples' storage of retired frames, for the next ones.
    samples: Vec<Vec<f32>>,
    /// Raw pages of retired frames, which nothing else holds.
    phase: Vec<Arc<PhaseSamples>>,
}

/// A raw page whose samples `fill` writes, in the storage of a spare one.
fn raw_page(spare: &mut Vec<Arc<PhaseSamples>>, x_origin: f64, x_increment: f64, fill: impl FnOnce(&mut Vec<f32>) -> io::Result<()>) -> io::Result<Arc<PhaseSamples>> {
    let mut page = spare.pop().unwrap_or_else(|| Arc::new(PhaseSamples { samples: Vec::new(), x_increment, x_origin }));
    let raw = Arc::get_mut(&mut page).unwrap();
    (raw.x_origin, raw.x_increment) = (x_origin, x_increment);
    raw.samples.clear();
    fill(&mut raw.samples)?;
    Ok(page)
}

fn read_acquisition(
    input: &mut impl BufRead,
    buffers: &mut Buffers,
    requested: [bool; 4],
    sequence: u64,
    raw_mask: u8,
) -> io::Result<Acquisition> {
    let mut reply = Response { input, scratch: std::mem::take(&mut buffers.field) };
    let payload = &mut buffers.payload;
    let status = reply.field(b';')?;
    let timed_samples = match status.split_once(" wave_pairs ").and_then(|(_, tail)| tail.split_whitespace().next()) {
        Some("no") => Some(true), Some("yes") => Some(false), _ => None,
    };
    let phase_raw_available = status.split_once(" wave_pairs ").is_some_and(|(_,t)| t.split_whitespace().next() == Some("yes"))
        && status.split_once(" wave_raw ").is_some_and(|(_,t)| t.split_whitespace().next() == Some("yes"));
    let hardware_frames = hardware_counter(status)?;
    let ethernet_ip = status.split_once(" eth0 ").and_then(|(_, tail)| tail.split_whitespace().next()?.parse().ok());
    let source = TriggerSource::scpi(reply.field(b';')?)?;
    let sweep = reply.field(b';')?.parse::<TriggerSweep>().map_err(invalid)?;
    let slope = reply.field(b';')?.parse::<TriggerSlope>().map_err(invalid)?;
    let enabled = read_mask(&mut reply, b';')?;
    let seconds_per_div = positive(reply.field(b';')?, "s/div")?;
    let delay_seconds = finite(reply.field(b';')?, "horizontal delay")?;
    let adc_sample_rate_hz = finite(reply.field(b';')?, "ADC sample rate")?;
    let trigger_status = TriggerStatus::parse(reply.field(b';')?)?;
    let last = requested.iter().rposition(|&on| on);
    let trigger_level = finite(reply.field(if last.is_some() {b';'} else {b'\n'})?, "trigger level")?;
    let trigger = TriggerSettings { source, sweep, slope, level_volts: trigger_level, status: trigger_status };
    let received_at = Instant::now();
    let mut frames: [Option<Frame>; 4] = Default::default();
    let mut setup = InputSetup { horizontal: Some((seconds_per_div, delay_seconds)), ..Default::default() };
    let mut non_voltage = [false; 4];
    for channel in Channel::ALL.into_iter().filter(|ch| requested[ch.index()]) {
        let i = channel.index();
        non_voltage[i] = !reply.field(b';')?.starts_with("VOLT");
        let volts_per_div = positive(reply.field(b';')?, "V/div")?;
        let offset_volts = finite(reply.field(b';')?, "channel offset")?;
        let coupling = Coupling::parse(reply.field(b';')?)?;
        setup.vertical[i] = Some((volts_per_div, offset_volts, coupling));
        let dc = finite(reply.field(b';')?, "instrument VAVG")?;
        let cal = Calibration::parse_mode(reply.field(b';')?, "0")?;
        read_block(reply.input, cal.points, payload, if Some(i) == last && raw_mask == 0 {b'\n'} else {b';'})?;
        if !enabled[i] || non_voltage[i] || cal.points == 0 || adc_sample_rate_hz <= 0.0 ||
            matches!(source, TriggerSource::Reference(_)) { continue; }
        let trace = decode(&cal, payload, buffers.samples.pop().unwrap_or_default())?;
        let dc_volts = if dc.abs() < 9e37 && matches!(coupling, Coupling::DC | Coupling::DC50) { dc } else { f64::NAN };
        frames[i] = Some(Frame {
            timing_cache: Default::default(), unit: Default::default(), synthetic_warmup: false, phase_raw: None, timed_samples, sequence, channel, channel_enabled: enabled, samples: trace.samples, dc_volts,
            mean_volts: trace.mean, rms_volts: trace.rms, min_volts: trace.min, max_volts: trace.max,
            clipped: trace.clipped, x_increment: cal.time_step, x_origin: cal.first_time, adc_sample_rate_hz,
            volts_per_div, offset_volts, seconds_per_div, delay_seconds, coupling, trigger_status,
            trigger: Some(trigger), running: trigger_status != TriggerStatus::Stopped, trigger_level,
            source_elapsed_ns: None, trigger_clock: None, received_at, transfer_fps: 0.0, hardware_frames, hardware_fps: 0.0,
        });
    }
    for ch in Channel::ALL.into_iter().filter(|ch| raw_mask & (1<<ch.index()) != 0) {
        let i = ch.index();
        let cal = Calibration::parse_mode(reply.field(b';')?, "2")?;
        if cal.points > ANALYSIS_POINTS { return Err(invalid("Raw analysis page exceeded the requested window")); }
        let last = raw_mask >> (i+1) == 0;
        read_block(reply.input,cal.points,payload,if last { b'\n' } else { b';' })?;
        if phase_raw_available && cal.points > 1 {
            if let Some(frame) = &mut frames[i] {
                frame.phase_raw = Some(raw_page(&mut buffers.phase, cal.first_time, cal.time_step, |points| {
                    points.reserve_exact(cal.points);
                    for word in payload.chunks_exact(2) {
                        let code = u16::from_le_bytes([word[0], word[1]]);
                        frame.clipped |= code == 0 || code == u16::MAX;
                        let volts = ((f64::from(code) - cal.zero_code) * cal.volts_per_code) as f32;
                        if !volts.is_finite() { return Err(invalid("Invalid RAW voltage")); }
                        points.push(volts);
                    }
                    Ok(())
                })?);
            }
        }
    }
    buffers.field = reply.scratch;
    Ok(Acquisition { phase_raw_available, setup, frames, enabled, trigger, ethernet_ip, non_voltage })
}

struct Rates {
    start: Instant,
    transfers: u64,
    hardware_start: Option<u64>,
    transfer_fps: f64,
    hardware_fps: f64,
}

impl Rates {
    fn new() -> Self {
        Self {
            start: Instant::now(),
            transfers: 0,
            hardware_start: None,
            transfer_fps: 0.0,
            hardware_fps: 0.0,
        }
    }

    fn update(&mut self, frame: &mut Frame) {
        self.transfers += 1;
        let base = *self.hardware_start.get_or_insert(frame.hardware_frames);
        let elapsed = frame.received_at.duration_since(self.start).as_secs_f64();
        if elapsed >= 1.0 {
            self.transfer_fps = self.transfers as f64 / elapsed;
            self.hardware_fps = frame.hardware_frames.saturating_sub(base) as f64 / elapsed;
            self.start = frame.received_at;
            self.transfers = 0;
            self.hardware_start = Some(frame.hardware_frames);
        }
        frame.transfer_fps = self.transfer_fps;
        frame.hardware_fps = self.hardware_fps;
    }
}

fn session(
    endpoint: SocketAddr,
    shared: &Shared,
    sequence: &mut u64,
    channel: &mut Channel,
    remembered: Option<&mut Option<String>>,
    power_on: &mut Option<PathBuf>,
) -> io::Result<()> {
    let socket = TcpStream::connect_timeout(&endpoint, TIMEOUT)?;
    socket.set_read_timeout(Some(TIMEOUT))?;
    socket.set_write_timeout(Some(TIMEOUT))?;
    socket.set_nodelay(true)?;
    let mut input = BufReader::new(socket);
    let serial = check_instrument(&mut input)?;
    if endpoint.ip().is_loopback() {
        if let Some(path) = power_on.take() { startup::apply_scpi(&mut input, &path)?; }
    }
    let mut inputs = Inputs { focus: *channel, enabled: [false; 4] };
    inputs.reconcile(query_mask(&mut input)?);
    if let Some(remembered) = remembered { confirm_scope(remembered, serial.clone())?; }
    *shared.session_started.lock().unwrap() = Some(Instant::now());
    *shared.deep_endpoint.lock().unwrap() = Some((endpoint,serial.clone()));
    crate::screen_link::verified(endpoint, &serial);
    let mut screen_address = None;
    let mut logic = logic_capture::Session::new(&shared.logic);
    shared.mailbox.lock().unwrap().online = true;
    let mut rates = Rates::new();
    let mut message = String::new();
    let mut buffers = Buffers::default();
    let mut command_error = None;
    let mut controls = VecDeque::new();
    let mut family = crate::trigger_family::Settings::default();
    let mut generator = None;
    let mut generator_polled = false;
    let mut path=None;
    let mut input_options = crate::input_options::All::default();
    let mut inactive_setup = [None; 4];
    let mut last_setup_read = None::<Instant>;
    let mut observe_autoset = false;
    let mut phase_raw_available = false;
    while !shared.stopping.load(Ordering::Acquire) {
        logic.poll(endpoint, &serial);
        message.clear();
        {
            let mut mailbox = shared.mailbox.lock().unwrap();
            // Autoset and Default may change the hardware channel mask. Route
            // the next queued control only after the resulting mask is read back.
            let end = control_batch_end(&mailbox.controls);
            controls.extend(mailbox.controls.drain(..end));
            mailbox.retired.refill(&mut buffers);
        }
        let requested_sweep = controls.iter().rev().find_map(|action| match action {
            Control::TriggerSweep(mode) => Some(*mode),
            Control::Single => Some(TriggerSweep::Single),
            _ => None,
        });
        let mut rejected = None;
        if controls.iter().any(|c|matches!(c,Control::EdgeCriteria(..))) && !allow_edge_copy(&mut input)? {
            controls.clear();
            rejected=Some("Active trigger family changed; Edge settings were not submitted".to_owned());
            last_setup_read=None;
        }
        if controls.contains(&Control::LogicEnabled(true)) {
            input.get_mut().write_all(b":SYST:STAT?\n")?;
            let mut reply = Response { input: &mut input, scratch: Vec::new() };
            if logic_capture::probe_status(reply.field(b'\n')?) == Some(false) {
                controls.retain(|c| *c != Control::LogicEnabled(true));
                rejected = Some("Connect the digital probe before enabling logic acquisition".to_owned());
            }
        }
        let requested_autoset = controls.contains(&Control::Autoset);
        let refresh_logic = controls.iter().any(|c| matches!(c, Control::LogicEnabled(_) | Control::LogicLine(_, _) |
            Control::LogicThreshold(_, _) | Control::DefaultSetup | Control::ClearDisplay));
        observe_autoset |= requested_autoset;
        // A second SCPI client may have changed visibility since our previous
        // capture. Refresh it before routing this batch's vertical controls.
        if controls.iter().any(|c| matches!(c, Control::ToggleChannel(_) | Control::SelectChannel(_) |
            Control::FocusChannel(_) | Control::ChannelEnabled(_, _) | Control::EnablePair(_, _))) {
            inputs.reconcile(query_mask(&mut input)?);
        }
        if controls.iter().any(|c| matches!(c, Control::Generator(..))) {
            input.get_mut().write_all(crate::generator::OUTPUT_QUERY)?;
            let mut reply = Response { input: &mut input, scratch: Vec::new() };
            let on = crate::generator::output_reply(reply.field(b'\n')?);
            controls.retain(|c| {
                if let Control::Generator(_, expected) = c {
                    if on != Some(*expected) {
                        rejected = Some("Generator output changed or could not be confirmed".into());
                        return false;
                    }
                }
                true
            });
            generator_polled = false;
        }
        if !resolve_pattern_edits(&mut input,&mut controls)?{rejected=Some("Waiting for four confirmed pattern inputs".to_owned());}
        for control in controls.drain(..) { control.append(&mut message, &mut inputs); }
        let sent_control = !message.is_empty();
        if sent_control { message.push_str(":SYST:ERR?;"); }
        if observe_autoset { message.push_str(":AUToscale?;"); }
        let requested = inputs.enabled;
        // Disabled channels have no waveform preamble. Batch their settings on
        // first use, immediately after a setter and at 1 Hz for other clients.
        let refresh = sent_control || last_setup_read.is_none_or(|t| t.elapsed() >= Duration::from_secs(1));
        if refresh {
            message.push_str(crate::trigger_family::QUERY);
            for ch in Channel::ALL {
                let n = ch.number();
                let _ = write!(message, ":CHAN{n}:PROB?;:CHAN{n}:BWL?;");
            }
        }
        let read_inactive = requested.map(|on| refresh && !on);
        for ch in Channel::ALL.into_iter().filter(|ch| read_inactive[ch.index()]) {
            let n = ch.number();
            let _ = write!(message, ":CHAN{n}:SCAL?;:CHAN{n}:OFFS?;:CHAN{n}:COUP?;");
        }
        let phase_mask = if phase_raw_available {
            let enabled = Channel::ALL.into_iter().fold(0u8, |mask,ch| mask | (u8::from(requested[ch.index()]) << ch.index()));
            shared.phase_mask.load(Ordering::Relaxed) & enabled
        } else { 0 };
        append_frame_query(&mut message, requested, phase_mask);
        input.get_mut().write_all(message.as_bytes())?;
        if sent_control {
            let mut reply = Response {
                input: &mut input,
                scratch: Vec::new(),
            };
            let result = reply.field(b';')?;
            command_error =
                (!result.starts_with("0,")).then(|| format!("Instrument error {result}"));
        }
        if observe_autoset {
            let mut reply = Response { input: &mut input, scratch: Vec::new() };
            observe_autoset = match reply.field(b';')? {
                "1" => true, "0" => false, _ => return Err(invalid("Invalid Autoset status")),
            };
        }
        if refresh {
            let mut reply = Response { input: &mut input, scratch: Vec::new() };
            let mut fields = [String::new(),String::new(),String::new(),String::new(),String::new(),String::new(),String::new()];
            for field in &mut fields { field.push_str(reply.field(b';')?); }
            family = crate::trigger_family::Settings::from_fields(fields.each_ref().map(String::as_str));
            for ch in Channel::ALL {
                let ratio = reply.field(b';')?.parse::<f64>().ok().and_then(crate::input_options::InputOptions::probe);
                let band = crate::input_options::Bandwidth::parse(reply.field(b';')?);
                input_options[ch.index()] = crate::input_options::InputOptions { probe_ratio: ratio, bandwidth: band };
            }
            for ch in Channel::ALL.into_iter().filter(|ch| read_inactive[ch.index()]) {
                let scale = positive(reply.field(b';')?, "V/div")?;
                let offset = finite(reply.field(b';')?, "channel offset")?;
                let coupling = Coupling::parse(reply.field(b';')?)?;
                inactive_setup[ch.index()] = Some((scale, offset, coupling));
            }
            last_setup_read = Some(Instant::now());
        }
        let mut batch = read_acquisition(&mut input, &mut buffers, requested, *sequence + 1, phase_mask)?;
        phase_raw_available = batch.phase_raw_available;
        if refresh_logic { shared.logic.settings_changed(); }
        if requested_autoset && !observe_autoset && (!batch.enabled.iter().any(|on| *on)
            || matches!(batch.trigger.source, TriggerSource::Reference(_))) {
            rejected = Some("Autoset requires an enabled live analog input".to_owned());
        }
        if rejected.is_some() { command_error = rejected; }
        if shared.trigger_path_wanted.load(Ordering::Acquire) {
            if refresh || path.is_none() {
                input.get_mut().write_all(&crate::trigger_path::Settings::query(family.family))?;
                let mut reply=Response {input:&mut input,scratch:Vec::new()};
                path=Some(crate::trigger_path::Settings::from_reply(reply.field(b'\n')?));
            }
        } else { path=None; }
        if shared.generator_wanted.load(Ordering::Acquire) {
            if refresh || !generator_polled {
                input.get_mut().write_all(crate::generator::QUERY)?;
                let mut reply = Response { input: &mut input, scratch: Vec::new() };
                generator = crate::generator::Settings::from_reply(reply.field(b'\n')?);
                generator_polled = true;
            }
            batch.setup.generator = generator;
        } else {
            generator_polled = false;
        }
        batch.setup.trigger_path=path.unwrap_or_default();
        batch.setup.trigger_family = family;
        batch.setup.options = input_options;
        for (current, cached) in batch.setup.vertical.iter_mut().zip(&mut inactive_setup) {
            if current.is_some() { *cached = *current; } else { *current = *cached; }
        }
        inputs.reconcile(batch.enabled);
        *channel = inputs.focus;
        let active = inputs.active();
        if requested_sweep == Some(TriggerSweep::FreeRun) && batch.trigger.sweep != TriggerSweep::FreeRun {
            command_error = Some("Free Run requires the Makepad OOS acquisition sidecar".into());
        }
        let acquired = batch.frames.iter().any(Option::is_some);
        if let Some(frame) = batch.frames.iter_mut().flatten().next() {
            *sequence += 1;
            rates.update(frame);
            for other in batch.frames.iter_mut().flatten() {
                other.transfer_fps = rates.transfer_fps;
                other.hardware_fps = rates.hardware_fps;
            }
        }
        let stopped = batch.trigger.status == TriggerStatus::Stopped;
        let waiting = active.is_some_and(|ch| batch.frames[ch.index()].is_none());
        let status = fmt::from_fn(|f| match (&command_error, active) {
            (Some(error), _) => f.write_str(error),
            _ if observe_autoset => f.write_str("Autoset in progress"),
            (_, None) => f.write_str("All analog channels are off"),
            _ if matches!(batch.trigger.source, TriggerSource::Reference(_)) => f.write_str("Stored reference trigger selected"),
            (_, Some(ch)) if batch.non_voltage[ch.index()] => write!(f, "CH{} is configured for non-voltage units", ch.number()),
            _ if stopped => f.write_str("Stopped"),
            (_, Some(ch)) if waiting => write!(f, "Waiting for CH{} acquisition", ch.number()),
            _ => f.write_str("Connected"),
        });
        if cfg!(target_os = "linux") && screen_address != batch.ethernet_ip {
            screen_address = batch.ethernet_ip;
            crate::screen_link::scope_address(screen_address);
        }
        shared.publish_channels(status, batch.frames, active, Some(batch.enabled), Some(batch.trigger), batch.ethernet_ip, Some(batch.setup));
        if (stopped || !acquired) && requested == batch.enabled {
            thread::park_timeout(Duration::from_millis(150));
        }

    }
    crate::screen_link::lost();
    Ok(())
}

fn run(target: ScopeTarget, shared: Arc<Shared>) {
    let mut sequence = 0;
    let mut channel = Channel::Ch1;
    let mut remembered = None;
    let mut power_on = matches!(target, ScopeTarget::Configured(_)).then(startup::scpi_path).flatten();
    while !shared.stopping.load(Ordering::Acquire) {
        match target.endpoints(&shared.stopping) {
            Ok(endpoints) if endpoints.is_empty() => shared.publish(target.status(), None, None, None, None),
            Err(err) => {
                if shared.stopping.load(Ordering::Acquire) { return; }
                shared.publish(format_args!("{} · {err}", target.status()), None, None, None, None);
            }
            Ok(endpoints) => {
                for endpoint in endpoints {
                    if shared.stopping.load(Ordering::Acquire) { return; }
                    let pin = (!matches!(target, ScopeTarget::Configured(_))).then_some(&mut remembered);
                    let Err(err) = session(endpoint, &shared, &mut sequence, &mut channel, pin, &mut power_on) else { return; };
                    crate::screen_link::lost();
                    let mut mailbox = shared.mailbox.lock().unwrap();
                    *shared.deep_endpoint.lock().unwrap() = None;
                    let had_session = mailbox.online;
                    mailbox.online = false;
                    // A one-shot action cannot safely be replayed on reconnection.
                    mailbox.controls.clear();
                    drop(mailbox);
                    shared.publish(format_args!("{endpoint} · {err} · reconnecting"), None, None, None, None);
                    // A formerly working address can now belong to another host after DHCP.
                    if had_session { break; }
                }
            }
        }
        if !shared.stopping.load(Ordering::Acquire) { thread::park_timeout(Duration::from_millis(600)); }
    }
}

#[cfg(test)]
mod publication_tests {
    use super::*;

    #[test]
    fn an_acquiring_source_reaches_stream_subscribers_without_the_ui_and_a_viewer_never_does() {
        for publish_stream in [true, false] {
            let shared = Shared::new(String::new(), publish_stream);
            // Panel tests share this process's stream and can publish in between.
            let picture = (1..=100).any(|sequence| {
                let frame = Arc::into_inner(crate::stream::lan_tests::frame(Channel::Ch1, vec![0.5], 1.0, sequence)).unwrap();
                shared.publish("Connected", Some(frame), Some([true, false, false, false]), None, None);
                let own = shared.mailbox.lock().unwrap().latest.frame.clone().unwrap();
                crate::stream::latest_channel(0).is_some_and(|sent| Arc::ptr_eq(&sent, &own))
            });
            let setting = (1..=100).any(|n| {
                let ratio = Some(f64::from(n) + if publish_stream { 0.25 } else { 0.75 });
                shared.revise_setup(|setup| setup.options[0].probe_ratio = ratio);
                crate::stream::latest_options()[0].probe_ratio == ratio
            });
            let logic = (0..100).any(|_| {
                shared.logic.publish_remote(LogicSnapshot::default());
                crate::stream::latest_logic().is_some_and(|sent| Arc::ptr_eq(&sent, &shared.logic.latest()))
            });
            assert_eq!([picture, setting, logic], [publish_stream; 3]);
        }
    }
}

#[cfg(test)]
mod spectrum_demand_tests {
    use super::*;
    use crate::{pane_overlays::PaneOverlay, spectrum::CompareMode, *};

    /// A sweep of each of the first two channels.
    fn publish(shared: &Shared, sequence: u64) {
        let frames = std::array::from_fn(|i| (i < 2).then(|| Arc::into_inner(crate::stream::lan_tests::frame(
            Channel::ALL[i], (0..256).map(|n| (n as f32 * 0.4).sin()).collect(), 1.0, sequence)).unwrap()));
        shared.publish_channels("", frames, Some(Channel::Ch1), Some([true, true, false, false]), None, None, None);
    }

    /// The spectrum of the newest sweep, which its worker makes in its own time.
    fn arrives(shared: &Shared, i: usize) -> u64 {
        let frame = shared.mailbox.lock().unwrap().latest.frames[i].clone().unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            let done = shared.spectra[i].get().unwrap().latest_for(&frame);
            if let Some(done) = done.filter(|s| s.sequence == frame.sequence) { return done.sequence; }
            assert!(Instant::now() < end, "no spectrum of sweep {}", frame.sequence);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn only_wanted_channels_are_transformed_and_a_new_one_starts_with_the_sweep_on_display() {
        let shared = Shared::new(String::new(), false);
        for n in 1..=3 { publish(&shared, n); }
        assert!(shared.spectra.iter().all(|slot| slot.get().is_none()), "nothing shows a spectrum: no thread, no FFT");
        shared.watch_spectrum(0b01);
        assert_eq!(arrives(&shared, 0), 3, "a stopped scope sends no other sweep");
        publish(&shared, 4);
        assert_eq!(arrives(&shared, 0), 4);
        assert!(shared.spectra[1].get().is_none());
        shared.watch_spectrum(0b10);
        assert_eq!(arrives(&shared, 1), 4);
        publish(&shared, 5);
        assert_eq!(arrives(&shared, 1), 5);
        let hidden = shared.mailbox.lock().unwrap().latest.frames[0].clone().unwrap();
        assert_eq!(shared.spectra[0].get().unwrap().latest_for(&hidden).unwrap().sequence, 4);
    }

    #[test]
    fn a_shown_overlay_a_comparison_and_a_status_read_each_ask_for_their_channels() {
        let _session = crate::stream::lan_tests::SESSION.lock().unwrap_or_else(|e| e.into_inner());
        let (mut cx, mut app) = panels::panel_app();
        let shared = {
            let capture = Capture::start_host_page().unwrap();
            let shared = capture.shared.clone();
            let s = inst(&mut cx);
            s.channel_modes = [RenderMode::Trace; 4];
            s.capture = Some(capture);
            shared
        };
        let mut mask_after = |change: &dyn Fn(&mut Instrument)| {
            change(inst(&mut cx));
            publish(&shared, 1);
            app.tick(&mut cx, true);
            shared.spectrum_mask.load(Ordering::Relaxed)
        };
        assert_eq!(mask_after(&|_| {}), 0);
        assert_eq!(mask_after(&|s| s.set_pane_overlay(Channel::Ch1, PaneOverlay::Fft, true).unwrap()) & 1, 1);
        assert_eq!(arrives(&shared, 0), 1);
        assert_eq!(mask_after(&|s| s.set_pane_overlay(Channel::Ch1, PaneOverlay::Fft, false).unwrap()), 0);
        assert_eq!(mask_after(&|s| s.channel_modes[1] = RenderMode::Spectrum) & 0b10, 0b10);
        assert_eq!(mask_after(&|s| s.channel_modes[1] = RenderMode::Trace), 0);
        assert_eq!(mask_after(&|s| s.fft_comparison[1] = CompareMode::Average), 0b10);
        assert_eq!(mask_after(&|s| s.fft_comparison[1] = CompareMode::Live), 0);
        let read = |s: &mut Instrument| {
            let frame = s.channel_frames()[0].clone().unwrap();
            assert!(s.capture.as_ref().unwrap().read_spectrum(&frame).unwrap().peak_hz.is_some());
        };
        assert_eq!(mask_after(&read), 0x0f, "further reads find the spectrum made");
        for _ in 0..120 { app.tick(&mut cx, false); }
        assert_eq!(shared.spectrum_mask.load(Ordering::Relaxed), 0);
    }
}

#[cfg(test)]
mod connection_identity_tests {
    use super::*;
    use std::net::TcpListener;

    fn probe(listener: &TcpListener, reply: &'static [u8]) -> io::Result<String> {
        let address = listener.local_addr().unwrap();
        let listener = listener.try_clone().unwrap();
        let server = thread::spawn(move || {
            let mut socket = BufReader::new(listener.accept().unwrap().0);
            let mut request = String::new();
            socket.read_line(&mut request).unwrap();
            assert_eq!(request, "*IDN?;:SYST:STAT?\n");
            socket.get_mut().write_all(reply).unwrap();
        });
        let socket = TcpStream::connect(address).unwrap();
        socket.set_read_timeout(Some(TIMEOUT)).unwrap();
        let result = check_instrument(&mut BufReader::new(socket));
        server.join().unwrap();
        result
    }

    #[test]
    fn rediscovery_verifies_hardware_and_preserves_serial_across_address_changes() {
        let mut remembered = None;
        let original = b"OOS,DHO924S,scope-a,oos-ui;acquiring hw frames 42\n";
        let initial = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let moved = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        confirm_scope(&mut remembered, probe(&initial, original).unwrap()).unwrap();
        assert!(probe(&initial, b"RIGOL,DHO924S,scope-a,fw;acquiring hw frames 12\n").is_err());
        assert!(probe(&initial, b"OOS,DHO924S,scope-a,oos-ui;demo frames 777\n").is_err());
        let other = probe(&initial, b"OOS,DHO924S,scope-b,oos-ui;acquiring hw frames 52\n");
        assert!(confirm_scope(&mut remembered, other.unwrap()).is_err());
        confirm_scope(&mut remembered, probe(&moved, original).unwrap()).unwrap();
        assert_eq!(remembered.as_deref(), Some("scope-a"));
    }
}
