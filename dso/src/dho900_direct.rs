//! Direct bare-metal MakepadOS acquisition bridge for the Rigol DHO924S.
//!
//! When running on MakepadOS (`--cfg makepad_os`), `makepad-dso` acquires live 12-bit ADC
//! waveforms directly from the resident XDMA + Zynq FPGA hardware driver via C-ABI host
//! symbols registered by `makepad-relax` (no Linux OOS process or TCP SCPI socket required).
use super::{
    Buffers, Channel, Control, Coupling, Frame, InputSetup, Shared, TriggerSettings, TriggerSlope,
    TriggerSource, TriggerStatus, TriggerSweep,
};
use crate::generator::{Change, DirectLink, LevelCal, Request, Settings, WAVES};
use crate::input_options::{self, Bandwidth};
use crate::readout::rewrite;
use crate::usb_sync::TriggerClock;
#[cfg(makepad_os)]
use makepad_widgets::SignalToUI;
use std::collections::VecDeque;
#[cfg(makepad_os)]
use std::net::Ipv4Addr;
#[cfg(makepad_os)]
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::sync::OnceLock;
use crate::host::Instant;
use std::time::Duration;

#[cfg(makepad_os)]
extern "C" {
    fn setpriority(which: i32, who: u32, prio: i32) -> i32;
    /// Configures hardware acquisition parameters (`ch_mask`, `rate_hz`, `points`, `volts_per_div`,
    /// `trig_ch`, `trig_rising`, `trig_level_v`, `auto_trig`). Returns 0 on success.
    fn __mkp_dho900_configure(
        ch_mask: u8,
        rate_hz: u64,
        points: u32,
        volts_per_div: f64,
        trig_ch: u8,
        trig_rising: u8,
        trig_level_v: f64,
        auto_trig: u8,
    ) -> i32;

    /// Captures one hardware frame for enabled channels into caller-provided `u16` raw ADC buffers
    /// (4 channels × `cap_per_ch` samples, `out_counts[0..4]` filled with sample count per channel).
    /// Returns `> 0` hardware frame counter on success, `0` on timeout/stopped, `< 0` on error.
    fn __mkp_dho900_capture(
        ch_mask: u8,
        out_samples: *mut u16,
        cap_per_ch: u32,
        out_counts: *mut u32,
        out_forced: *mut u8,
    ) -> i64;
}

#[cfg(any(makepad_os, test))]
const RAW_MID: f64 = 32768.0;
#[cfg(any(makepad_os, test))]
const COUNTS_PER_DIV: f64 = 7500.0;
#[cfg(makepad_os)]
const CAP_PER_CH: usize = 1024;
const BASELINE_POINTS: usize = 1000;
/// How often a stopped scope's record is published again.
const HOLD_PERIOD: Duration = Duration::from_secs(1);
const SOURCE: &str = "MakepadOS Direct FPGA";
/// The bridge's answer while the FPGA still attaches after power-on (`-EAGAIN`).
const ATTACHING: i64 = -11;
/// The bridge's answer without an FPGA to acquire from (`-ENODEV`).
const NO_FPGA: i64 = -19;
const EINVAL: i32 = 22;
/// The output range has no measured level scale (`-ENODATA`).
const NO_SCALE: i32 = -61;

/// A front end call's errno with what it means to the user.
type Answer = Result<(), (i32, String)>;

fn answer(rc: i32) -> Answer {
    if rc == 0 { Ok(()) } else { Err((rc, refusal(rc))) }
}

fn waits(result: &Answer) -> bool {
    matches!(result, Err((rc, _)) if i64::from(*rc) == ATTACHING)
}

/// What the front end's error means to the user.
fn refusal(rc: i32) -> String {
    match rc {
        NO_SCALE => "GEN OUT stays off: this output range has no level calibration".into(),
        UNSUPPORTED => "This system image has no input stage or generator control".into(),
        rc if rc == -EINVAL => "The generator or input cannot make this setting".into(),
        rc => format!("The front end refused the setting ({rc})"),
    }
}

/// What the bridge's last answer said about the FPGA, shown while no frames arrive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FpgaLink {
    Live,
    /// Still booting after a cold power-on.
    Initializing,
    Unavailable,
}

impl FpgaLink {
    /// The link a capture that returned no frame (`rc <= 0`) reports, and the wait before the
    /// next try: `0` is a trigger timeout on a live FPGA; None, a passing error (retried).
    fn after_capture(rc: i64) -> (Option<Self>, Duration) {
        match rc {
            0 => (Some(Self::Live), Duration::from_millis(10)),
            ATTACHING => (Some(Self::Initializing), super::WARMUP_INTERVAL),
            NO_FPGA => (Some(Self::Unavailable), Duration::from_millis(200)),
            _ => (None, Duration::from_millis(10)),
        }
    }

    fn status(self) -> &'static str {
        match self {
            Self::Live => SOURCE,
            Self::Initializing => super::WARMUP_STATUS,
            Self::Unavailable => "FPGA unavailable",
        }
    }
}

/// What one channel's record says, at the probe's tip.
#[cfg(any(makepad_os, test))]
struct Reading {
    samples: Vec<f32>,
    mean: f64,
    rms: f64,
    min: f64,
    max: f64,
    clipped: bool,
}

#[cfg(any(makepad_os, test))]
impl Reading {
    /// The front end's offset DAC stays at its 0 V code (its scale is not known), so a code is
    /// the input's voltage whatever offset the channel has: that only moves the picture. The
    /// trigger's comparator counts the same codes. The volts take the storage of `samples`.
    fn new(raw: &[u16], volts_per_div: f64, mut samples: Vec<f32>) -> Self {
        let scale = volts_per_div / COUNTS_PER_DIV;
        samples.clear();
        samples.reserve_exact(raw.len());
        let mut r = Self { samples, mean: 0.0, rms: 0.0, min: f64::INFINITY, max: f64::NEG_INFINITY, clipped: false };
        for &w in raw {
            r.clipped |= w <= 16 || w >= 65519;
            let v = (f64::from(w) - RAW_MID) * scale;
            r.samples.push(v as f32);
            r.mean += v;
            r.rms += v * v;
            r.min = r.min.min(v);
            r.max = r.max.max(v);
        }
        let n = raw.len() as f64;
        r.mean /= n;
        r.rms = (r.rms / n).sqrt();
        r
    }
}

/// The input stage and the generator behind the bridge; each call answers 0 or a negative errno.
trait FrontEnd {
    fn set_input(&mut self, ch: Channel, coupling: Coupling, bandwidth_mhz: u32) -> i32;
    fn configure(&mut self, s: &Settings) -> i32;
    fn load_wave(&mut self, samples: &[i16]) -> i32;
    fn set_level_cal(&mut self, cal: LevelCal) -> i32;
    fn output(&mut self, on: bool) -> i32;
    fn safe_off(&mut self) -> i32;
}

/// The system image is from before these functions (`-ENOSYS`).
const UNSUPPORTED: i32 = -38;

#[cfg(makepad_os)]
mod bridge {
    use super::*;

    /// Looked up by name, so the scope also runs on an image from before them.
    fn symbol(name: &std::ffi::CStr) -> Option<*mut std::ffi::c_void> {
        extern "C" {
            fn dlsym(handle: *mut std::ffi::c_void, name: *const std::ffi::c_char) -> *mut std::ffi::c_void;
        }
        // SAFETY: dlsym takes any handle on MakepadOS and a C string.
        let entry = unsafe { dlsym(std::ptr::null_mut(), name.as_ptr()) };
        (!entry.is_null()).then_some(entry)
    }

    type Clock = extern "C" fn() -> u64;

    /// When the newest frame triggered, and the packet that made it. An image from before
    /// them captures as ever; its frames only have no place on the packets' clock.
    pub fn trigger_times() -> Option<(Clock, Option<Clock>)> {
        // SAFETY: the bridge registers both names only for functions of this type.
        let clock = |entry| unsafe { std::mem::transmute::<*mut std::ffi::c_void, Clock>(entry) };
        Some((clock(symbol(c"__mkp_dho900_last_trigger_ns")?), symbol(c"__mkp_dho900_last_usb_trigger_ns").map(clock)))
    }
    pub fn trigger_clock(times: Option<(Clock, Option<Clock>)>) -> Option<TriggerClock> {
        let (trigger, usb) = times?;
        TriggerClock::new(trigger(), usb.map_or(0, |usb| usb()))
    }
    pub fn set_usb_trigger(on: bool) -> i32 {
        let Some(entry) = symbol(c"__mkp_dho900_set_usb_trigger") else { return UNSUPPORTED };
        // SAFETY: the bridge registers this name only for a function of this type.
        let set = unsafe { std::mem::transmute::<*mut std::ffi::c_void, extern "C" fn(u8) -> i32>(entry) };
        set(u8::from(on))
    }

    pub struct Bridge {
        set_input: unsafe extern "C" fn(u8, u8, u32) -> i32,
        configure: unsafe extern "C" fn(u32, f64, f64, f64, f64, f64) -> i32,
        load_wave: unsafe extern "C" fn(*const i16, usize) -> i32,
        set_level_cal: unsafe extern "C" fn(u32, f64, f64, f64) -> i32,
        output: unsafe extern "C" fn(u8) -> i32,
        safe_off: unsafe extern "C" fn() -> i32,
    }

    impl Bridge {
        pub fn find() -> Option<Self> {
            use std::{ffi::c_void, mem::transmute};
            // SAFETY: the bridge registers each name only for the function of this type
            // (relax_host's dho900_afg_afe).
            unsafe {
                Some(Self {
                    set_input: transmute::<*mut c_void, unsafe extern "C" fn(u8, u8, u32) -> i32>(symbol(c"__mkp_dho900_set_input_afe")?),
                    configure: transmute::<*mut c_void, unsafe extern "C" fn(u32, f64, f64, f64, f64, f64) -> i32>(symbol(c"__mkp_dho900_afg_configure")?),
                    load_wave: transmute::<*mut c_void, unsafe extern "C" fn(*const i16, usize) -> i32>(symbol(c"__mkp_dho900_afg_load_wave")?),
                    set_level_cal: transmute::<*mut c_void, unsafe extern "C" fn(u32, f64, f64, f64) -> i32>(symbol(c"__mkp_dho900_afg_set_level_cal")?),
                    output: transmute::<*mut c_void, unsafe extern "C" fn(u8) -> i32>(symbol(c"__mkp_dho900_afg_output")?),
                    safe_off: transmute::<*mut c_void, unsafe extern "C" fn() -> i32>(symbol(c"__mkp_dho900_afg_safe_off")?),
                })
            }
        }
    }

    // SAFETY (every call): the functions stay for the life of the system, take plain values, and
    // `load_wave` reads `len` samples during the call only.
    impl FrontEnd for Bridge {
        fn set_input(&mut self, ch: Channel, coupling: Coupling, bandwidth_mhz: u32) -> i32 {
            let coupling = match coupling {
                Coupling::AC => 1,
                Coupling::Ground => 2,
                _ => 0,
            };
            unsafe { (self.set_input)(ch.number(), coupling, bandwidth_mhz) }
        }
        fn configure(&mut self, s: &Settings) -> i32 {
            let percent = if WAVES[s.wave].0 == "RAMP" { s.symmetry } else { s.duty };
            unsafe { (self.configure)(s.wave as u32, s.hz, s.vpp, s.offset, 0.0, percent) }
        }
        fn load_wave(&mut self, samples: &[i16]) -> i32 {
            unsafe { (self.load_wave)(samples.as_ptr(), samples.len()) }
        }
        fn set_level_cal(&mut self, c: LevelCal) -> i32 {
            unsafe { (self.set_level_cal)(c.range, c.amp_per_volt, c.offset_zero, c.offset_per_volt) }
        }
        fn output(&mut self, on: bool) -> i32 {
            unsafe { (self.output)(u8::from(on)) }
        }
        fn safe_off(&mut self) -> i32 {
            unsafe { (self.safe_off)() }
        }
    }
}

/// The front end while acquisition runs. However that ends, `GEN OUT` goes off.
struct Session<'a, H: FrontEnd> {
    hw: Option<H>,
    link: &'a DirectLink,
}

impl<'a, H: FrontEnd> Session<'a, H> {
    fn new(hw: Option<H>, link: &'a DirectLink) -> Self {
        link.set_present(hw.is_some());
        Self { hw, link }
    }
}

impl<H: FrontEnd> Drop for Session<'_, H> {
    fn drop(&mut self) {
        self.link.set_present(false);
        if let Some(hw) = &mut self.hw {
            let rc = hw.safe_off();
            if rc != 0 {
                eprintln!("DSO: GEN OUT may still be on ({rc})");
            }
        }
    }
}

struct FrameValues {
    channel: Channel,
    synthetic_warmup: bool,
    samples: Vec<f32>,
    dc_volts: f64,
    mean_volts: f64,
    rms_volts: f64,
    min_volts: f64,
    max_volts: f64,
    clipped: bool,
    trigger: TriggerSettings,
    rate_hz: u64,
    now: Instant,
    transfer_fps: f64,
    hardware_frames: u64,
    hardware_fps: f64,
    clock: Option<TriggerClock>,
}

pub(super) struct DirectState {
    enabled: [bool; 4],
    focus: Channel,
    volts_per_div: [f64; 4],
    offset_volts: [f64; 4],
    coupling: [Coupling; 4],
    /// Volts at the probe's tip per volt at the BNC. V/div, offsets and trigger levels are the
    /// tip's, as the samples are.
    probe: [f64; 4],
    bandwidth: [Bandwidth; 4],
    /// None until the bridge confirmed that the output is off.
    generator: Option<Settings>,
    changes: VecDeque<(Change, bool)>,
    /// The front end's refusal, shown until a later setting succeeds.
    fault: Option<String>,
    setup_dirty: bool,
    seconds_per_div: f64,
    delay_seconds: f64,
    running: bool,
    single_armed: bool,
    trigger: TriggerSettings,
    cfg_dirty: bool,
    force_pending: bool,
    has_live_frame: bool,
    stopped_dirty: bool,
    /// What a new probe ratio makes of the volts of the record a stopped scope holds.
    held_ratio: [f64; 4],
    all_off_published: bool,
    link: FpgaLink,
    seq: u64,
}

impl DirectState {
    fn new() -> Self {
        Self {
            enabled: [true, false, false, false],
            focus: Channel::Ch1,
            volts_per_div: [1.0; 4],
            offset_volts: [0.0; 4],
            coupling: [Coupling::DC; 4],
            probe: [1.0; 4],
            bandwidth: [Bandwidth::Full; 4],
            generator: None,
            changes: VecDeque::new(),
            fault: None,
            setup_dirty: false,
            seconds_per_div: 100e-6, // 100 us/div => 1 ms window at 1 MSa/s
            delay_seconds: 0.0,
            running: true,
            single_armed: false,
            trigger: TriggerSettings {
                sweep: TriggerSweep::Auto,
                source: TriggerSource::Channel(Channel::Ch1),
                slope: TriggerSlope::Rising,
                level_volts: 0.0,
                status: TriggerStatus::Auto,
            },
            cfg_dirty: true,
            force_pending: false,
            has_live_frame: false,
            stopped_dirty: false,
            held_ratio: [1.0; 4],
            all_off_published: false,
            link: FpgaLink::Live,
            seq: 0,
        }
    }

    /// The state acquisition starts from, already published: until the bridge first answers,
    /// the FPGA counts as attaching, so the first UI frame draws the 0 V trace and status.
    pub(super) fn starting(shared: &Shared, now: Instant) -> Self {
        let mut state = Self::new();
        state.handle_non_live(shared, ATTACHING, now);
        state
    }

    fn reconcile_focus(&mut self) {
        if !self.enabled[self.focus.index()] {
            if let Some(ch) = Channel::ALL.into_iter().find(|c| self.enabled[c.index()]) {
                self.focus = ch;
            }
        }
    }

    fn apply_control(&mut self, ctrl: Control) {
        match ctrl {
            Control::SelectChannel(ch) => {
                self.enabled[ch.index()] = true;
                self.focus = ch;
                self.all_off_published = false;
                self.cfg_dirty = true;
            }
            Control::FocusChannel(ch) => {
                if self.enabled[ch.index()] {
                    self.focus = ch;
                }
            }
            Control::ToggleChannel(ch) => {
                self.enabled[ch.index()] = !self.enabled[ch.index()];
                if self.enabled[ch.index()] {
                    self.focus = ch;
                    self.all_off_published = false;
                } else {
                    self.reconcile_focus();
                }
                self.cfg_dirty = true;
            }
            Control::ChannelEnabled(ch, on) => {
                self.enabled[ch.index()] = on;
                if on {
                    self.all_off_published = false;
                } else {
                    self.reconcile_focus();
                }
                self.cfg_dirty = true;
            }
            Control::EnablePair(a, b) => {
                self.enabled[a.index()] = true;
                self.enabled[b.index()] = true;
                self.focus = a;
                self.all_off_published = false;
                self.cfg_dirty = true;
            }
            Control::VoltsPerDiv(v) => {
                self.volts_per_div[self.focus.index()] = v;
                self.cfg_dirty = true;
            }
            Control::ChannelVoltsPerDiv(ch, v) => {
                self.volts_per_div[ch.index()] = v;
                self.cfg_dirty = true;
            }
            Control::ChannelInputScaleStep(ch, v) => {
                self.volts_per_div[ch.index()] = v * self.probe[ch.index()];
                self.cfg_dirty = true;
            }
            Control::ProbeRatio(ch, ratio) => self.set_probe(ch, ratio),
            Control::Bandwidth(ch, band) => match band {
                Bandwidth::Megahertz(20 | 70 | 100 | 125) | Bandwidth::Full | Bandwidth::Ground => {
                    self.bandwidth[ch.index()] = band;
                    self.cfg_dirty = true;
                    self.setup_dirty = true;
                }
                Bandwidth::Auto | Bandwidth::Megahertz(250) => {
                    self.bandwidth[ch.index()] = Bandwidth::Full;
                    self.cfg_dirty = true;
                    self.setup_dirty = true;
                }
                Bandwidth::Megahertz(_) => self.refuse("The bandwidth limits are 20, 70, 100 and 125 MHz".into()),
            },
            Control::Generator(change, expected) => self.changes.push_back((change, expected)),
            Control::OffsetVolts(v) => {
                self.offset_volts[self.focus.index()] = v;
                self.cfg_dirty = true;
            }
            Control::ChannelOffset(ch, v) => {
                self.offset_volts[ch.index()] = v;
                self.cfg_dirty = true;
            }
            Control::SecondsPerDiv(v) => {
                self.seconds_per_div = v;
                self.cfg_dirty = true;
            }
            Control::DelaySeconds(v) => {
                self.delay_seconds = v;
                self.cfg_dirty = true;
            }
            Control::Coupling(c) => {
                self.coupling[self.focus.index()] = c;
                self.cfg_dirty = true;
            }
            Control::ChannelCoupling(ch, c) => {
                self.coupling[ch.index()] = c;
                self.cfg_dirty = true;
            }
            Control::Running(on) => {
                self.running = on;
                self.single_armed = false;
                if !on {
                    self.force_pending = false;
                    self.trigger.status = TriggerStatus::Stopped;
                    self.stopped_dirty = true;
                } else {
                    self.trigger.status = if matches!(self.trigger.sweep, TriggerSweep::Normal | TriggerSweep::Single) {
                        TriggerStatus::Waiting
                    } else {
                        TriggerStatus::Auto
                    };
                    self.stopped_dirty = false;
                }
            }
            Control::TriggerLevel(v) => {
                self.trigger.level_volts = v;
                self.cfg_dirty = true;
            }
            Control::TriggerSlope(s) => {
                self.trigger.slope = s;
                self.cfg_dirty = true;
            }
            Control::TriggerSource(ch) => {
                self.trigger.source = TriggerSource::Channel(ch);
                self.cfg_dirty = true;
            }
            Control::TriggerSweep(sw) => {
                self.trigger.sweep = sw;
                self.cfg_dirty = true;
            }
            Control::EdgeCriteria(ch, slope, level) => {
                self.trigger.source = TriggerSource::Channel(ch);
                self.trigger.slope = slope;
                self.trigger.level_volts = level;
                self.cfg_dirty = true;
            }
            Control::Single => {
                self.running = true;
                self.single_armed = true;
                self.force_pending = false;
                self.stopped_dirty = false;
                self.trigger.sweep = TriggerSweep::Single;
                self.trigger.status = TriggerStatus::Waiting;
                self.cfg_dirty = true;
            }
            Control::ForceTrigger => {
                self.force_pending = true;
            }
            Control::Autoset | Control::DefaultSetup => {
                self.enabled = [true, false, false, false];
                self.focus = Channel::Ch1;
                self.volts_per_div = [1.0; 4];
                self.offset_volts = [0.0; 4];
                self.seconds_per_div = 100e-6;
                self.delay_seconds = 0.0;
                self.running = true;
                self.single_armed = false;
                self.force_pending = false;
                self.stopped_dirty = false;
                self.all_off_published = false;
                self.trigger.sweep = TriggerSweep::Auto;
                self.trigger.status = TriggerStatus::Auto;
                self.trigger.level_volts = 0.0;
                self.cfg_dirty = true;
                if matches!(ctrl, Control::DefaultSetup) {
                    self.probe = [1.0; 4];
                    self.coupling = [Coupling::DC; 4];
                    self.bandwidth = [Bandwidth::Full; 4];
                    self.changes.clear();
                    if let Some(g) = self.generator {
                        self.changes.push_back((Change::Output(false), g.on));
                    }
                }
                // One volt per division at the BNC, whatever probe is on it.
                self.volts_per_div = self.probe;
                self.setup_dirty = true;
            }
            _ => {}
        }
        // A stopped scope shows its record at the new settings.
        self.stopped_dirty |= self.cfg_dirty && !self.running;
    }

    /// The probe changes what the trace means, not where it is on the screen.
    fn set_probe(&mut self, ch: Channel, ratio: f64) {
        let i = ch.index();
        let change = ratio / self.probe[i];
        self.probe[i] = ratio;
        self.held_ratio[i] *= change;
        self.volts_per_div[i] *= change;
        self.offset_volts[i] *= change;
        if self.trigger.source == TriggerSource::Channel(ch) {
            self.trigger.level_volts *= change;
        }
        self.cfg_dirty = true;
        self.setup_dirty = true;
    }

    /// The trigger channel (1 to 4) with its V/div and level at the BNC, for the hardware.
    fn hardware_trigger(&self) -> (u8, f64, f64) {
        let ch = match self.trigger.source {
            TriggerSource::Channel(c) => c,
            _ => Channel::Ch1,
        };
        let i = ch.index();
        (ch.number(), self.volts_per_div[i] / self.probe[i], self.trigger.level_volts / self.probe[i])
    }

    fn refuse(&mut self, fault: String) {
        self.fault = Some(fault);
        self.setup_dirty = true;
    }

    fn status(&self) -> &str {
        match (&self.fault, self.link) {
            (Some(fault), FpgaLink::Live) => fault,
            _ => self.link.status(),
        }
    }

    /// Coupling and filter of all four inputs: new acquisition settings reset what grounds one.
    fn send_inputs(&mut self, hw: Option<&mut impl FrontEnd>) {
        let Some(hw) = hw else {
            let plain = |i: usize| self.coupling[i] == Coupling::DC && self.bandwidth[i] == Bandwidth::Full;
            if !(0..4).all(plain) {
                self.refuse(refusal(UNSUPPORTED));
            }
            return;
        };
        for ch in Channel::ALL {
            let i = ch.index();
            let (coupling, mhz) = match self.bandwidth[i] {
                Bandwidth::Ground => (Coupling::Ground, 0),
                Bandwidth::Megahertz(mhz) => (self.coupling[i], u32::from(mhz)),
                _ => (self.coupling[i], 0),
            };
            let rc = hw.set_input(ch, coupling, mhz);
            if rc != 0 {
                self.cfg_dirty |= i64::from(rc) == ATTACHING;
                return self.refuse(refusal(rc));
            }
        }
    }

    /// Carries out what the UI and scripts asked of the generator. While the FPGA attaches
    /// everything waits; the first thing it hears is off, as a killed app may have left it on.
    fn drive_generator<H: FrontEnd>(&mut self, session: &mut Session<H>) -> bool {
        let Some(hw) = &mut session.hw else {
            if !self.changes.is_empty() {
                self.changes.clear();
                self.refuse(refusal(UNSUPPORTED));
            }
            return false;
        };
        if self.generator.is_none() {
            if hw.safe_off() != 0 {
                return true;
            }
            self.generator = Some(Settings::default());
            self.setup_dirty = true;
        }
        while let Some((ticket, request)) = session.link.next() {
            let result = match request {
                Request::Configure(next) => self.configure(hw, next),
                Request::Table(samples) => answer(hw.load_wave(&samples)),
                // The bridge ends an output whose range got a new scale; so does this side for
                // any, which keeps the two agreed.
                Request::LevelCal(cal) => answer(hw.set_level_cal(cal)).and_then(|()| self.output(hw, false)),
                Request::Output(on) => self.output(hw, on),
            };
            if waits(&result) {
                return true;
            }
            session.link.finish(ticket, self.outcome(result));
        }
        while let Some(&(change, expected)) = self.changes.front() {
            let Some(current) = self.generator else { return false };
            if current.on != expected {
                self.changes.pop_front();
                self.refuse("Generator output changed or could not be confirmed".into());
                continue;
            }
            let (used, result) = if let Change::Output(on) = change {
                (1, self.output(hw, on))
            } else {
                // One turn of a knob is many changes: only the last matters.
                let mut next = current;
                let mut used = 0;
                for &(change, _) in self.changes.iter().take_while(|(c, e)| *e == expected && !matches!(c, Change::Output(_))) {
                    match change {
                        Change::Wave(v) => next.wave = v,
                        Change::Hz(v) => next.hz = v,
                        Change::Vpp(v) => next.vpp = v,
                        Change::Offset(v) => next.offset = v,
                        Change::Duty(v) => next.duty = v,
                        Change::Symmetry(v) => next.symmetry = v,
                        Change::Output(_) => {}
                    }
                    used += 1;
                }
                (used, self.configure(hw, next))
            };
            if waits(&result) {
                return true;
            }
            self.changes.drain(..used);
            let _ = self.outcome(result);
        }
        false
    }

    fn configure(&mut self, hw: &mut impl FrontEnd, next: Settings) -> Answer {
        next.check().map_err(|error| (-EINVAL, error))?;
        answer(hw.configure(&next))?;
        self.generator = self.generator.map(|g| Settings { on: g.on, ..next });
        Ok(())
    }

    fn output(&mut self, hw: &mut impl FrontEnd, on: bool) -> Answer {
        if on {
            // The bridge has no settings before the first change of them.
            if let Some(settings) = self.generator {
                answer(hw.configure(&settings))?;
            }
            answer(hw.output(true))?;
        } else {
            answer(hw.safe_off())?;
        }
        self.generator = self.generator.map(|g| Settings { on, ..g });
        Ok(())
    }

    fn outcome(&mut self, result: Answer) -> Result<(), String> {
        self.setup_dirty = true;
        let result = result.map_err(|(_, error)| error);
        self.fault = result.clone().err();
        result
    }

    /// Shows settings that changed without a waveform to carry them.
    fn announce_setup(&mut self, shared: &Shared) {
        if std::mem::take(&mut self.setup_dirty) {
            rewrite(&mut Arc::make_mut(&mut shared.mailbox.lock().unwrap().latest).status, self.status());
            shared.revise_setup(|setup| *setup = self.input_setup());
        }
    }

    fn ch_mask(&self) -> u8 {
        let mut mask = 0u8;
        for (i, &on) in self.enabled.iter().enumerate() {
            if on {
                mask |= 1 << i;
            }
        }
        mask
    }

    /// Target sample rate from 10 horizontal divisions and 1000 points, clamped to the
    /// hardware per-channel ceiling (1.25 GSa/s 1-ch, 625 MSa/s 2-ch, 312.5 MSa/s 3/4-ch).
    fn rate_hz(&self) -> u64 {
        let ratio = match (self.ch_mask() & 0x0f).count_ones() {
            0 | 1 => 1u64,
            2 => 2,
            _ => 4,
        };
        let max_rate_hz = 1_250_000_000u64 / ratio;
        let window_s = (self.seconds_per_div * 10.0).max(1e-6);
        ((1000.0 / window_s).round() as u64).clamp(100_000, max_rate_hz)
    }

    fn active_channel(&self) -> Option<Channel> {
        if self.enabled[self.focus.index()] {
            Some(self.focus)
        } else {
            Channel::ALL.into_iter().find(|c| self.enabled[c.index()])
        }
    }

    fn input_setup(&self) -> InputSetup {
        let mut setup = InputSetup::default();
        setup.horizontal = Some((self.seconds_per_div, self.delay_seconds));
        for i in 0..4 {
            setup.vertical[i] = Some((self.volts_per_div[i], self.offset_volts[i], self.coupling[i]));
            setup.options[i] = input_options::InputOptions { probe_ratio: Some(self.probe[i]), bandwidth: Some(self.bandwidth[i]) };
        }
        setup.generator = self.generator;
        setup
    }

    fn make_frame(&self, v: FrameValues) -> Frame {
        let i = v.channel.index();
        Frame {
            timing_cache: OnceLock::new(),
            unit: Default::default(),
            phase_raw: None,
            synthetic_warmup: v.synthetic_warmup,
            timed_samples: (!v.synthetic_warmup).then_some(true),
            sequence: self.seq,
            channel: v.channel,
            channel_enabled: self.enabled,
            samples: v.samples,
            dc_volts: v.dc_volts,
            mean_volts: v.mean_volts,
            rms_volts: v.rms_volts,
            min_volts: v.min_volts,
            max_volts: v.max_volts,
            clipped: v.clipped,
            x_increment: (self.seconds_per_div * 10.0) / 1000.0,
            adc_sample_rate_hz: v.rate_hz as f64,
            // The FPGA always records the trigger in the middle: a delay moves the picture only.
            x_origin: -5.0 * self.seconds_per_div,
            volts_per_div: self.volts_per_div[i],
            offset_volts: self.offset_volts[i],
            seconds_per_div: self.seconds_per_div,
            delay_seconds: self.delay_seconds,
            coupling: self.coupling[i],
            trigger_status: v.trigger.status,
            trigger: Some(v.trigger),
            running: self.running,
            trigger_level: v.trigger.level_volts,
            source_elapsed_ns: v.clock.map(|c| c.trigger_ns),
            trigger_clock: v.clock,
            received_at: v.now,
            transfer_fps: v.transfer_fps,
            hardware_frames: v.hardware_frames,
            hardware_fps: v.hardware_fps,
        }
    }

    /// Publishes synthetic 0 V warm-up traces with `NaN` measurement stats and `timed_samples: None`
    /// so meter history and statistics never mistake warm-up traces for calibrated ADC measurements.
    fn publish_baseline(&mut self, shared: &Shared, status: &'static str, now: Instant) {
        let trig_status = if matches!(self.trigger.sweep, TriggerSweep::Normal | TriggerSweep::Single) {
            TriggerStatus::Waiting
        } else {
            TriggerStatus::Auto
        };
        let baseline_trigger = TriggerSettings { status: trig_status, ..self.trigger };
        let rate_hz = self.rate_hz();
        self.seq += 1;
        let mut frames: [Option<Frame>; 4] = std::array::from_fn(|_| None);
        for ch in Channel::ALL {
            let i = ch.index();
            if !self.enabled[i] {
                continue;
            }
            frames[i] = Some(self.make_frame(FrameValues {
                channel: ch,
                synthetic_warmup: true,
                samples: vec![0.0f32; BASELINE_POINTS],
                dc_volts: f64::NAN,
                mean_volts: f64::NAN,
                rms_volts: f64::NAN,
                min_volts: f64::NAN,
                max_volts: f64::NAN,
                clipped: false,
                trigger: baseline_trigger,
                rate_hz,
                now,
                transfer_fps: 0.0,
                hardware_frames: 0,
                hardware_fps: 0.0,
                clock: None,
            }));
        }
        shared.publish_channels(
            status,
            frames,
            self.active_channel(),
            Some(self.enabled),
            Some(baseline_trigger),
            None,
            Some(self.input_setup()),
        );
    }

    fn publish_all_off_if_needed(&mut self, shared: &Shared) {
        if self.ch_mask() == 0 && !self.all_off_published {
            self.all_off_published = true;
            self.stopped_dirty = false;
            shared.publish_channels(
                self.status(),
                std::array::from_fn(|_| None),
                None,
                Some(self.enabled),
                Some(self.trigger),
                None,
                Some(self.input_setup()),
            );
        }
    }

    /// A stopped scope keeps its last record, at the settings of now. It is sent again once in a
    /// while, as what shows it takes one that is not for an instrument that went away.
    fn publish_stopped_if_needed(&mut self, shared: &Shared, now: Instant) {
        if self.running || self.force_pending { return; }
        let (held, ip) = {
            let mailbox = shared.mailbox.lock().unwrap();
            (mailbox.latest.acquired_frames().clone(), mailbox.latest.ethernet_ip)
        };
        let mut held = held.into_iter().flatten().filter(|f| self.enabled[f.channel.index()]).peekable();
        let due = held.peek().is_some_and(|f| now.saturating_duration_since(f.received_at) >= HOLD_PERIOD);
        if !std::mem::take(&mut self.stopped_dirty) && !due { return; }
        self.seq += 1;
        let mut frames: [Option<Frame>; 4] = std::array::from_fn(|_| None);
        for f in held {
            let i = f.channel.index();
            let ratio = std::mem::replace(&mut self.held_ratio[i], 1.0);
            let samples = if ratio == 1.0 { f.samples.clone() } else { f.samples.iter().map(|v| (f64::from(*v) * ratio) as f32).collect() };
            frames[i] = Some(Frame {
                samples, dc_volts: f.dc_volts * ratio, mean_volts: f.mean_volts * ratio, rms_volts: f.rms_volts * ratio,
                min_volts: f.min_volts * ratio, max_volts: f.max_volts * ratio, timing_cache: OnceLock::new(),
                sequence: self.seq, channel_enabled: self.enabled, running: false, received_at: now,
                volts_per_div: self.volts_per_div[i], offset_volts: self.offset_volts[i],
                seconds_per_div: self.seconds_per_div, delay_seconds: self.delay_seconds,
                trigger: Some(self.trigger), trigger_status: self.trigger.status, trigger_level: self.trigger.level_volts,
                timed_samples: f.timed_samples, phase_raw: None, unit: f.unit, synthetic_warmup: false, channel: f.channel,
                clipped: f.clipped, x_increment: f.x_increment, adc_sample_rate_hz: f.adc_sample_rate_hz, x_origin: f.x_origin,
                coupling: f.coupling, source_elapsed_ns: f.source_elapsed_ns, trigger_clock: f.trigger_clock,
                transfer_fps: f.transfer_fps, hardware_frames: f.hardware_frames, hardware_fps: f.hardware_fps,
            });
        }
        shared.publish_channels(self.status(), frames, self.active_channel(), Some(self.enabled), Some(self.trigger), ip, Some(self.input_setup()));
    }

    /// Handles a non-live return code (`<= 0`) from configure or capture. While initializing
    /// and running, emits a live 0 V baseline trace without disarming `Single` or dropping
    /// pending configuration; when unavailable, publishes only the status with no waveform.
    fn handle_non_live(&mut self, shared: &Shared, rc: i64, now: Instant) -> Duration {
        if rc == ATTACHING {
            self.cfg_dirty = true;
        }
        let (reported, wait) = FpgaLink::after_capture(rc);
        if reported == Some(FpgaLink::Initializing) && self.running {
            self.link = FpgaLink::Initializing;
            self.stopped_dirty = false;
            self.publish_baseline(shared, FpgaLink::Initializing.status(), now);
            return wait;
        }
        if reported == Some(FpgaLink::Live) && self.running && !self.has_live_frame {
            self.link = FpgaLink::Live;
            self.stopped_dirty = false;
            self.publish_baseline(shared, SOURCE, now);
            return wait;
        }
        if let Some(now_link) = reported.filter(|&now_link| now_link != self.link) {
            self.link = now_link;
            self.stopped_dirty = false;
            shared.publish(now_link.status(), None, Some(self.enabled), Some(self.trigger), None);
        } else {
            self.publish_stopped_if_needed(shared, now);
        }
        wait
    }
}

/// Lets a matching USB packet trigger the capture too. Refused with a negative errno.
#[cfg(makepad_os)]
pub(crate) fn set_usb_trigger(on: bool) -> i32 {
    bridge::set_usb_trigger(on)
}

/// Between two tries of a setting the bridge does not take yet.
#[cfg(any(makepad_os, test))]
const RETRY: Duration = Duration::from_millis(25);
/// Between two looks at the scripts' generator requests, which wake nobody.
#[cfg(any(makepad_os, test))]
const REQUEST_LOOK: Duration = Duration::from_millis(100);

/// How long a scope that captures nothing sleeps. A control or the end of the app unparks it.
#[cfg(any(makepad_os, test))]
fn rest(retry: bool, takes_requests: bool, next_probe: Instant, now: Instant) -> Duration {
    let most = if retry { RETRY } else if takes_requests { REQUEST_LOOK } else { Duration::MAX };
    most.min(next_probe.saturating_duration_since(now))
}

/// What a UI nobody sees must hear of: whether the scope runs, its inputs and its state.
#[cfg(any(makepad_os, test))]
type Told = (Option<TriggerSettings>, Option<[bool; 4]>, String, [Option<(f64, f64, Coupling)>; 4], Option<(f64, f64)>);

/// Wakes the UI when one of them changed. It looks at a waveform when it draws.
#[cfg(any(makepad_os, test))]
fn tell_ui(shared: &Shared, told: &mut Option<Told>, wake: impl FnOnce()) {
    let latest = shared.mailbox.lock().unwrap().latest.clone();
    let now = &*latest;
    let same = told.as_ref().is_some_and(|(trigger, enabled, status, vertical, horizontal)| *trigger == now.trigger && *enabled == now.channel_enabled
        && *status == now.status && *vertical == now.setup.vertical && *horizontal == now.setup.horizontal);
    if !same {
        let (trigger, enabled, status, vertical, horizontal) = told.get_or_insert_default();
        (*trigger, *enabled, *vertical, *horizontal) = (now.trigger, now.channel_enabled, now.setup.vertical, now.setup.horizontal);
        status.clone_from(&now.status);
        wake();
    }
}

#[cfg(makepad_os)]
fn refresh_ethernet_ip(current: &mut Option<Ipv4Addr>, next_probe: &mut Instant) {
    let now = Instant::now();
    if now < *next_probe {
        return;
    }
    *next_probe = now + Duration::from_secs(1);
    let ip = crate::web_remote::lan_address();
    if *current != ip {
        *current = ip;
        crate::lan_api::address(ip);
    }
}

/// One long record of a channel, for the probe of the generator's test tone. The traces pause
/// for it, and the next capture needs the scope's own settings again.
#[cfg(makepad_os)]
fn probe_record(request: &crate::usb_audio::RecordRequest) -> Result<Vec<u16>, crate::usb_audio::Fault> {
    use crate::usb_audio::Fault;
    let channel = request.channel.min(3);
    let mask = 1u8 << channel;
    let mut raw = vec![0u16; 4 * request.points];
    let mut counts = [0u32; 4];
    let mut forced = 0u8;
    // SAFETY: plain values; the capture writes at most `cap_per_ch` samples for each of the four
    // channels and four counts, and keeps no pointer.
    let (configured, captured) = unsafe {
        let configured = __mkp_dho900_configure(mask, request.rate.into(), request.points as u32, request.volts / 4.0, Channel::ALL[channel].number(), 1, 0.0, 1);
        let captured = if configured == 0 {
            __mkp_dho900_capture(mask, raw.as_mut_ptr(), request.points as u32, counts.as_mut_ptr(), &mut forced)
        } else {
            configured.into()
        };
        (configured, captured)
    };
    let count = counts[channel] as usize;
    match captured {
        _ if configured != 0 => Err(Fault::NoScope),
        // The image gives up on a record that takes longer than its trigger timeout.
        0 => Err(Fault::ShortRecord),
        1.. if count == request.points => Ok(raw[channel * request.points..][..count].to_vec()),
        1.. => Err(Fault::ShortRecord),
        _ => Err(Fault::NoScope),
    }
}

#[cfg(makepad_os)]
pub(super) fn run(mut state: DirectState, shared: Arc<Shared>) {
    unsafe { setpriority(0, 0, 4); }

    {
        let mut started = shared.session_started.lock().unwrap();
        if started.is_none() {
            *started = Some(Instant::now());
        }
        shared.mailbox.lock().unwrap().online = true;
    }

    let mut last_fps_at = Instant::now();
    let mut fps_frames = 0u64;
    let mut transfer_fps = 0.0f64;
    let mut raw_buf = vec![32768u16; 4 * CAP_PER_CH];
    let mut buffers = Buffers::default();
    let mut ethernet_ip: Option<Ipv4Addr> = None;
    let mut next_ip_probe = Instant::now();
    let times = bridge::trigger_times();
    // Leaves with the thread, also when it unwinds.
    let mut session = Session::new(bridge::Bridge::find(), &crate::generator::DIRECT);

    let mut told = None;

    while !shared.stopping.load(Ordering::Acquire) {
        tell_ui(&shared, &mut told, SignalToUI::set_ui_signal);
        refresh_ethernet_ip(&mut ethernet_ip, &mut next_ip_probe);
        // Drain queued UI / front-panel controls.
        {
            let mut mailbox = shared.mailbox.lock().unwrap();
            while let Some(ctrl) = mailbox.controls.pop_front() {
                state.apply_control(ctrl);
            }
            mailbox.retired.refill(&mut buffers);
        }
        let retry = state.drive_generator(&mut session);
        if let Some(request) = crate::usb_audio_record::RECORDS.take() {
            crate::usb_audio_record::RECORDS.put(probe_record(&request));
            state.cfg_dirty = true;
        }

        let ch_mask = state.ch_mask();
        if ch_mask == 0 {
            state.publish_all_off_if_needed(&shared);
            state.announce_setup(&shared);
            tell_ui(&shared, &mut told, SignalToUI::set_ui_signal);
            std::thread::park_timeout(rest(retry, session.hw.is_some(), next_ip_probe, Instant::now()));
            continue;
        }

        let rate_hz = state.rate_hz();
        if state.cfg_dirty {
            let (trig_ch, trig_scale, trig_level) = state.hardware_trigger();
            let trig_rising = u8::from(!matches!(state.trigger.slope, TriggerSlope::Falling));
            let auto_trig = u8::from(matches!(state.trigger.sweep, TriggerSweep::Auto | TriggerSweep::FreeRun));
            // Refused (`-EAGAIN`) while the FPGA attaches: sent again until the bridge takes them,
            // and never capture or disarm `Single` before these settings reach the hardware.
            let cfg_rc = unsafe {
                __mkp_dho900_configure(
                    ch_mask,
                    rate_hz,
                    1000,
                    trig_scale,
                    trig_ch,
                    trig_rising,
                    trig_level,
                    auto_trig,
                )
            };
            if cfg_rc != 0 {
                let wait = state.handle_non_live(&shared, i64::from(cfg_rc), Instant::now());
                std::thread::park_timeout(wait);
                continue;
            }
            state.cfg_dirty = false;
            state.send_inputs(session.hw.as_mut());
            if state.link != FpgaLink::Live {
                state.link = FpgaLink::Live;
                last_fps_at = Instant::now();
                fps_frames = 0;
                transfer_fps = 0.0;
                if !state.running && !state.force_pending {
                    state.stopped_dirty = false;
                    shared.publish(SOURCE, None, Some(state.enabled), Some(state.trigger), None);
                }
            }
        }

        if !state.running && !state.force_pending {
            state.publish_stopped_if_needed(&shared, Instant::now());
            state.announce_setup(&shared);
            tell_ui(&shared, &mut told, SignalToUI::set_ui_signal);
            std::thread::park_timeout(rest(retry, session.hw.is_some(), next_ip_probe, Instant::now()));
            continue;
        }
        let force_now = state.force_pending;

        let mut counts = [0u32; 4];
        let mut forced = 0u8;
        let hw_frame = unsafe {
            __mkp_dho900_capture(
                ch_mask,
                raw_buf.as_mut_ptr(),
                CAP_PER_CH as u32,
                counts.as_mut_ptr(),
                &mut forced,
            )
        };
        if hw_frame <= 0 {
            let wait = state.handle_non_live(&shared, hw_frame, Instant::now());
            std::thread::park_timeout(wait);
            continue;
        }
        state.force_pending &= !force_now;
        if state.link != FpgaLink::Live {
            state.link = FpgaLink::Live;
            last_fps_at = Instant::now();
            fps_frames = 0;
            transfer_fps = 0.0;
        }
        state.has_live_frame = true;
        state.held_ratio = [1.0; 4];
        let clock = bridge::trigger_clock(times);

        state.seq += 1;
        fps_frames += 1;
        let now = Instant::now();
        let elapsed = now.duration_since(last_fps_at).as_secs_f64();
        if elapsed >= 0.5 {
            transfer_fps = fps_frames as f64 / elapsed;
            fps_frames = 0;
            last_fps_at = now;
        }
        let completed_single = state.single_armed;
        if completed_single {
            state.running = false;
            state.single_armed = false;
            state.stopped_dirty = false;
            state.trigger.status = TriggerStatus::Stopped;
        } else {
            state.trigger.status = if !state.running {
                TriggerStatus::Stopped
            } else if forced != 0 {
                TriggerStatus::Auto
            } else {
                TriggerStatus::Triggered
            };
        }

        let mut frames: [Option<Frame>; 4] = std::array::from_fn(|_| None);
        for ch in Channel::ALL {
            let i = ch.index();
            let n = (counts[i] as usize).min(CAP_PER_CH);
            if !state.enabled[i] || n == 0 {
                continue;
            }
            let raw = &raw_buf[i * CAP_PER_CH..i * CAP_PER_CH + n];
            // V/div is the probe tip's, so this holds the probe's ratio.
            let Reading { samples, mean, rms, min, max, clipped } = Reading::new(raw, state.volts_per_div[i], buffers.samples.pop().unwrap_or_default());
            let dc_volts = if matches!(state.coupling[i], Coupling::DC) && !clipped {
                mean
            } else {
                f64::NAN
            };
            frames[i] = Some(state.make_frame(FrameValues {
                channel: ch,
                synthetic_warmup: false,
                samples,
                dc_volts,
                mean_volts: mean,
                rms_volts: rms,
                min_volts: min,
                max_volts: max,
                clipped,
                trigger: state.trigger,
                rate_hz,
                now,
                transfer_fps,
                hardware_frames: hw_frame as u64,
                hardware_fps: transfer_fps,
                clock,
            }));
        }

        state.setup_dirty = false;
        shared.publish_channels(
            state.status(),
            frames,
            state.active_channel(),
            Some(state.enabled),
            Some(state.trigger),
            ethernet_ip,
            Some(state.input_setup()),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn test_shared() -> Arc<Shared> {
        let shared = Shared::new(String::new(), false);
        shared.mailbox.lock().unwrap().online = true;
        Arc::new(shared)
    }

    #[test]
    fn a_scope_at_rest_sleeps_and_tells_the_ui_only_what_changed() {
        let now = Instant::now();
        let probe = now + Duration::from_secs(1);
        assert_eq!(rest(false, false, probe, now), Duration::from_secs(1));
        assert_eq!(rest(false, true, probe, now), REQUEST_LOOK);
        assert_eq!(rest(true, true, probe, now), RETRY);
        assert_eq!(rest(true, true, now, probe), Duration::ZERO);

        let shared = test_shared();
        let mut state = DirectState::starting(&shared, now);
        let (mut told, mut woken) = (None, 0);
        let mut tell = |shared: &Shared| { tell_ui(shared, &mut told, || woken += 1); woken };
        assert_eq!((tell(&shared), tell(&shared)), (1, 1));
        state.publish_baseline(&shared, "Initializing FPGA...", now);
        assert_eq!(tell(&shared), 1, "one more waveform wakes nobody");
        state.trigger.status = TriggerStatus::Stopped;
        shared.publish(SOURCE, None, Some(state.enabled), Some(state.trigger), None);
        assert_eq!((tell(&shared), tell(&shared)), (2, 2));
    }

    /// The loop of a scope that captures: what it reads into, publishes and tells the UI of.
    #[test]
    fn a_capturing_scope_allocates_nothing() {
        let shared = test_shared();
        let mut state = DirectState::starting(&shared, Instant::now());
        state.apply_control(Control::ChannelEnabled(Channel::Ch3, true));
        state.link = FpgaLink::Live;
        let (mut buffers, mut told, mut woken) = (Buffers::default(), None, 0);
        let mut raw = [32768u16; 256];
        let mut capture = |n: u16| {
            raw.fill(32768 + 750 * n);
            state.trigger.status = if n % 2 == 0 { TriggerStatus::Auto } else { TriggerStatus::Triggered };
            crate::test_alloc::measured(|| {
                shared.mailbox.lock().unwrap().retired.refill(&mut buffers);
                state.seq += 1;
                let frames = std::array::from_fn(|i| state.enabled[i].then(|| {
                    let r = Reading::new(&raw, state.volts_per_div[i], buffers.samples.pop().unwrap_or_default());
                    state.make_frame(FrameValues {
                        channel: Channel::ALL[i], synthetic_warmup: false, samples: r.samples, dc_volts: r.mean, mean_volts: r.mean,
                        rms_volts: r.rms, min_volts: r.min, max_volts: r.max, clipped: r.clipped, trigger: state.trigger, rate_hz: 1,
                        now: Instant::now(), transfer_fps: 0.0, hardware_frames: 1, hardware_fps: 0.0, clock: None,
                    })
                }));
                shared.publish_channels(state.status(), frames, state.active_channel(), Some(state.enabled), Some(state.trigger), None, Some(state.input_setup()));
                tell_ui(&shared, &mut told, || woken += 1);
            })
        };
        assert!((0..4).map(&mut capture).max() > Some(1), "premise: the first captures make the storage");
        for n in 4..8 { assert_eq!(capture(n), 0); }
        assert_eq!(woken, 8, "every capture changed the trigger's state");
        let shown = shared.mailbox.lock().unwrap().latest.clone();
        assert_eq!((shown.status.as_str(), shown.frames[2].as_ref().unwrap().samples[255]), (SOURCE, (0.7 * state.volts_per_div[2]) as f32));
    }

    #[test]
    fn a_frame_carries_its_trigger_on_the_clock_of_the_packets() {
        let shared = test_shared();
        let state = DirectState::starting(&shared, Instant::now());
        let frame = |clock| state.make_frame(FrameValues {
            channel: Channel::Ch1, synthetic_warmup: false, samples: vec![0.0; 4], dc_volts: 0.0, mean_volts: 0.0,
            rms_volts: 0.0, min_volts: 0.0, max_volts: 0.0, clipped: false, trigger: state.trigger, rate_hz: 1,
            now: Instant::now(), transfer_fps: 0.0, hardware_frames: 1, hardware_fps: 0.0, clock,
        });
        let packet = frame(TriggerClock::new(5_000, 4_000));
        assert_eq!(packet.source_elapsed_ns, Some(5_000));
        assert_eq!(packet.trigger_clock.unwrap().usb_ns, Some(4_000));
        let old_image = frame(TriggerClock::new(0, 0));
        assert_eq!((old_image.source_elapsed_ns, old_image.trigger_clock), (None, None));
    }

    #[test]
    fn starting_state_seeds_zero_volt_trace_then_hands_over_to_live_or_unavailable() {
        let shared = test_shared();
        let state = DirectState::starting(&shared, Instant::now());
        assert_eq!((state.link, state.cfg_dirty, state.running, state.has_live_frame), (FpgaLink::Initializing, true, true, false));
        let snap = shared.mailbox.lock().unwrap().latest.clone();
        assert_eq!(snap.status, "Initializing FPGA...");
        assert_eq!(snap.active_channel, Some(Channel::Ch1));
        assert!(snap.frames[1..].iter().all(Option::is_none));
        let ch1 = snap.frame.as_deref().expect("the first UI frame draws CH1 at 0 V");
        assert!(std::ptr::eq(ch1, snap.frames[0].as_deref().unwrap()));
        assert!(ch1.synthetic_warmup);
        assert!(shared.spectra[0].get().is_none());
        assert!(snap.acquired_frames().iter().all(Option::is_none));
        assert!(ch1.timing().is_err());
        let mut instrument = crate::Instrument::default();
        instrument.start_statistics(Channel::Ch1);
        instrument.accept_snapshot(snap.clone());
        assert!(instrument.plot_frames()[0].is_some());
        assert!(instrument.channel_frames()[0].is_none() && instrument.frame().is_none());
        assert!(instrument.statistics[0].summary.is_none() && instrument.statistics[0].current.is_err());
        assert!(instrument.meter_history[0].range(Instant::now()).is_none());
        assert!(!instrument.record_history.toggle());
        assert_eq!((ch1.samples.len(), ch1.timed_samples, ch1.hardware_frames, ch1.sequence), (BASELINE_POINTS, None, 0, 1));
        assert!(ch1.samples.iter().all(|&v| v == 0.0));
        assert!([ch1.dc_volts, ch1.mean_volts, ch1.rms_volts, ch1.min_volts, ch1.max_volts].iter().all(|v| v.is_nan()));

        // The FPGA came up: a trigger timeout before the first frame keeps the trace under the live source.
        let mut live = state;
        live.link = FpgaLink::Live;
        assert_eq!(live.handle_non_live(&shared, 0, Instant::now()), Duration::from_millis(10));
        let snap = shared.mailbox.lock().unwrap().latest.clone();
        assert_eq!(snap.status, SOURCE);
        assert_eq!(snap.frame.as_deref().map(|f| (f.sequence, f.hardware_frames)), Some((2, 0)));

        // No FPGA: the warm-up trace goes away and only the status remains.
        let shared = test_shared();
        let mut absent = DirectState::starting(&shared, Instant::now());
        assert_eq!(absent.handle_non_live(&shared, NO_FPGA, Instant::now()), Duration::from_millis(200));
        assert_eq!(absent.link, FpgaLink::Unavailable);
        let snap = shared.mailbox.lock().unwrap().latest.clone();
        assert_eq!(snap.status, "FPGA unavailable");
        assert!(snap.frame.is_none() && snap.frames.iter().all(Option::is_none));
    }

    #[test]
    fn initializing_emits_zero_volt_baseline_and_preserves_single_and_unavailable_draws_nothing() {
        let shared = test_shared();
        let mut state = DirectState::new();
        state.apply_control(Control::ChannelEnabled(Channel::Ch2, true));
        state.apply_control(Control::ChannelVoltsPerDiv(Channel::Ch2, 0.5));
        state.apply_control(Control::ChannelOffset(Channel::Ch2, -0.25));
        state.apply_control(Control::SecondsPerDiv(50e-6));
        state.apply_control(Control::DelaySeconds(10e-6));
        state.apply_control(Control::Single);
        state.apply_control(Control::ForceTrigger);

        let wait = state.handle_non_live(&shared, ATTACHING, Instant::now());
        assert_eq!(wait, Duration::from_millis(16));
        assert_eq!(state.link, FpgaLink::Initializing);
        assert!(state.cfg_dirty);
        assert!(state.single_armed);
        assert!(state.force_pending);
        assert!(state.running);

        let snap = shared.mailbox.lock().unwrap().latest.clone();
        assert_eq!(snap.status, "Initializing FPGA...");
        assert_eq!(snap.active_channel, Some(Channel::Ch1));
        assert_eq!(snap.channel_enabled, Some([true, true, false, false]));
        assert_eq!(snap.trigger.unwrap().status, TriggerStatus::Waiting);
        assert_eq!(snap.setup.horizontal, Some((50e-6, 10e-6)));

        let ch1 = snap.frames[0].as_ref().expect("CH1 0V baseline frame");
        let ch2 = snap.frames[1].as_ref().expect("CH2 0V baseline frame");
        assert!(snap.frames[2].is_none() && snap.frames[3].is_none());
        assert!(ch1.synthetic_warmup && ch2.synthetic_warmup);
        assert_eq!(ch1.samples.len(), BASELINE_POINTS);
        assert!(ch1.samples.iter().all(|&v| v == 0.0));
        assert!(ch2.samples.iter().all(|&v| v == 0.0));
        assert_eq!((ch2.volts_per_div, ch2.offset_volts, ch2.seconds_per_div, ch2.delay_seconds), (0.5, -0.25, 50e-6, 10e-6));
        assert!(ch1.dc_volts.is_nan() && ch1.mean_volts.is_nan() && ch1.rms_volts.is_nan());
        assert_eq!(ch1.timed_samples, None);
        assert_eq!(ch1.hardware_frames, 0);
        assert_eq!(ch1.trigger.unwrap().status, TriggerStatus::Waiting);
        state.handle_non_live(&shared, ATTACHING, ch1.received_at + wait);
        let next = shared.mailbox.lock().unwrap().latest.clone();
        let next = next.frame.as_deref().unwrap();
        assert!(next.synthetic_warmup);
        assert_eq!((next.sequence, next.hardware_frames), (ch1.sequence + 1, 0));

        // Stop during Initializing publishes Stopped without emitting fake waveforms.
        state.apply_control(Control::Running(false));
        let wait = state.handle_non_live(&shared, ATTACHING, Instant::now());
        assert_eq!(wait, Duration::from_millis(16));
        let snap = shared.mailbox.lock().unwrap().latest.clone();
        assert_eq!(snap.trigger.unwrap().status, TriggerStatus::Stopped);
        assert!(snap.frame.is_none());

        // Autoset clears Single and restores Auto sweep; all-off clears active waveforms.
        state.apply_control(Control::Single);
        state.apply_control(Control::Autoset);
        assert!(!state.single_armed);
        assert_eq!(state.trigger.sweep, TriggerSweep::Auto);
        state.apply_control(Control::ChannelEnabled(Channel::Ch1, false));
        assert_eq!(state.ch_mask(), 0);
        state.publish_all_off_if_needed(&shared);
        let snap = shared.mailbox.lock().unwrap().latest.clone();
        assert_eq!(snap.channel_enabled, Some([false; 4]));
        assert!(snap.frames.iter().all(Option::is_none));

        // Unavailable must never emit fake waveforms.
        state.apply_control(Control::SelectChannel(Channel::Ch1));
        let wait = state.handle_non_live(&shared, NO_FPGA, Instant::now());
        assert_eq!(wait, Duration::from_millis(200));
        assert_eq!(state.link, FpgaLink::Unavailable);
        let snap = shared.mailbox.lock().unwrap().latest.clone();
        assert_eq!(snap.status, "FPGA unavailable");
        assert!(snap.frame.is_none());
        assert!(snap.frames.iter().all(Option::is_none));
    }

    #[test]
    fn an_offset_moves_the_picture_and_neither_the_voltage_nor_the_trigger() {
        let shared = test_shared();
        let mut s = DirectState::new();
        s.apply_control(Control::ChannelVoltsPerDiv(Channel::Ch1, 0.5));
        s.apply_control(Control::TriggerLevel(0.25));
        // The FPGA's comparator code of a level: 7500 counts a division around the middle.
        let code = |s: &DirectState| { let (_, scale, level) = s.hardware_trigger(); (32768.0 + 7500.0 * level / scale) as u16 };
        let raw = [32768 - 3750, 32768 + 3750, code(&s), code(&s)];
        let before = Reading::new(&raw, s.volts_per_div[0], Vec::new());
        assert_eq!(before.samples, [-0.25, 0.25, 0.25, 0.25], "the comparator's code is the sample at the level");
        assert!((before.mean - 0.125).abs() < 1e-9 && !before.clipped);

        let publish = |s: &mut DirectState| {
            let r = Reading::new(&raw, s.volts_per_div[0], Vec::new());
            s.seq += 1;
            let frame = s.make_frame(FrameValues {
                channel: Channel::Ch1, synthetic_warmup: false, samples: r.samples, dc_volts: r.mean, mean_volts: r.mean,
                rms_volts: r.rms, min_volts: r.min, max_volts: r.max, clipped: r.clipped, trigger: s.trigger, rate_hz: 1,
                now: Instant::now(), transfer_fps: 0.0, hardware_frames: 5, hardware_fps: 0.0, clock: None,
            });
            shared.publish_channels("", [Some(frame), None, None, None], Some(Channel::Ch1), Some(s.enabled), Some(s.trigger), None, Some(s.input_setup()));
        };
        let shown = || shared.mailbox.lock().unwrap().latest.frames[0].clone().expect("the record stays");
        for offset in [1.67, -0.8] {
            s.apply_control(Control::ChannelOffset(Channel::Ch1, offset));
            publish(&mut s);
            let f = shown();
            assert_eq!((f.offset_volts, &f.samples, f.dc_volts), (offset, &before.samples, before.mean));
            assert_eq!(code(&s), raw[2], "the trigger stays at its voltage");
        }

        // Stopped, the record follows the settings, and nothing else of it changes.
        s.apply_control(Control::Running(false));
        s.apply_control(Control::ChannelOffset(Channel::Ch1, 0.5));
        s.apply_control(Control::DelaySeconds(2e-4));
        s.apply_control(Control::TriggerLevel(-0.1));
        let now = Instant::now();
        s.publish_stopped_if_needed(&shared, now);
        let f = shown();
        assert_eq!((f.offset_volts, f.delay_seconds, f.trigger_level, f.running), (0.5, 2e-4, -0.1, false));
        assert_eq!((&f.samples, f.dc_volts, f.x_origin, f.hardware_frames), (&before.samples, before.mean, -5e-4, 5));
        s.publish_stopped_if_needed(&shared, now);
        assert_eq!(shown().sequence, f.sequence, "nothing new, nothing sent");
        s.publish_stopped_if_needed(&shared, now + HOLD_PERIOD);
        assert_eq!(shown().received_at, now + HOLD_PERIOD, "a held record does not grow old");
        s.apply_control(Control::ProbeRatio(Channel::Ch1, 10.0));
        s.publish_stopped_if_needed(&shared, now);
        assert_eq!((shown().samples[1], shown().volts_per_div), (2.5, 5.0));
    }

    #[derive(Default)]
    struct Fake {
        log: Vec<String>,
        attaching: bool,
        uncalibrated: bool,
        on: bool,
    }
    impl Fake {
        fn note(&mut self, call: String) -> i32 {
            if self.attaching { return ATTACHING as i32; }
            self.log.push(call);
            0
        }
    }
    impl FrontEnd for &std::cell::RefCell<Fake> {
        fn set_input(&mut self, ch: Channel, coupling: Coupling, mhz: u32) -> i32 { self.borrow_mut().note(format!("input {} {coupling:?} {mhz}", ch.number())) }
        fn configure(&mut self, s: &Settings) -> i32 { self.borrow_mut().note(format!("{} {} {} {}", WAVES[s.wave].0, s.hz, s.vpp, s.offset)) }
        fn load_wave(&mut self, samples: &[i16]) -> i32 { self.borrow_mut().note(format!("table {}", samples.len())) }
        fn set_level_cal(&mut self, cal: LevelCal) -> i32 { self.borrow_mut().note(format!("cal {:#x}", cal.range)) }
        fn output(&mut self, on: bool) -> i32 {
            let mut fake = self.borrow_mut();
            if fake.uncalibrated { return NO_SCALE; }
            let rc = fake.note(format!("output {on}"));
            if rc == 0 { fake.on = on; }
            rc
        }
        fn safe_off(&mut self) -> i32 {
            let mut fake = self.borrow_mut();
            let rc = fake.note("off".into());
            if rc == 0 { fake.on = false; }
            rc
        }
    }

    #[test]
    fn a_probe_scales_samples_offset_and_trigger_alike_and_the_hardware_not_at_all() {
        let mut s = DirectState::new();
        for ctrl in [Control::ChannelVoltsPerDiv(Channel::Ch1, 0.5), Control::ChannelOffset(Channel::Ch1, 0.25), Control::TriggerLevel(0.2)] { s.apply_control(ctrl); }
        let before = s.hardware_trigger();
        s.apply_control(Control::ProbeRatio(Channel::Ch1, 10.0));
        assert_eq!((s.volts_per_div[0], s.offset_volts[0], s.trigger.level_volts), (5.0, 2.5, 2.0));
        assert_eq!(s.hardware_trigger(), before, "the BNC sees what it saw");
        s.apply_control(Control::ProbeRatio(Channel::Ch2, 100.0));
        assert_eq!(s.trigger.level_volts, 2.0, "only the trigger's own probe moves its level");
        s.apply_control(Control::ChannelInputScaleStep(Channel::Ch1, 0.2));
        assert_eq!(s.volts_per_div[0], 2.0, "input steps are the BNC's");
        let setup = s.input_setup();
        assert_eq!((setup.options[0].probe_ratio, setup.options[1].probe_ratio), (Some(10.0), Some(100.0)));
        s.apply_control(Control::Autoset);
        assert_eq!((s.probe[0], s.volts_per_div[0]), (10.0, 10.0), "Autoset keeps the probe");
        s.apply_control(Control::DefaultSetup);
        assert_eq!((s.probe[0], s.volts_per_div[0]), (1.0, 1.0));
    }

    #[test]
    fn coupling_and_bandwidth_reach_every_input_after_a_configure() {
        let fake = std::cell::RefCell::new(Fake::default());
        let mut s = DirectState::new();
        s.apply_control(Control::ChannelCoupling(Channel::Ch1, Coupling::AC));
        s.apply_control(Control::Bandwidth(Channel::Ch1, Bandwidth::Megahertz(20)));
        s.apply_control(Control::ChannelCoupling(Channel::Ch2, Coupling::Ground));
        s.apply_control(Control::Bandwidth(Channel::Ch3, Bandwidth::Ground));
        s.apply_control(Control::Bandwidth(Channel::Ch4, Bandwidth::Auto));
        s.send_inputs(Some(&mut &fake));
        assert_eq!(fake.borrow().log, ["input 1 AC 20", "input 2 Ground 0", "input 3 Ground 0", "input 4 DC 0"]);
        assert!(s.fault.is_none());
        s.apply_control(Control::Bandwidth(Channel::Ch1, Bandwidth::Megahertz(33)));
        assert!(s.fault.is_some() && s.bandwidth[0] == Bandwidth::Megahertz(20), "refused, and the old one stays");
        let mut old_image = DirectState::new();
        old_image.send_inputs(None::<&mut &std::cell::RefCell<Fake>>);
        assert!(old_image.fault.is_none(), "DC and full bandwidth are what it has");
        old_image.apply_control(Control::Coupling(Coupling::AC));
        old_image.send_inputs(None::<&mut &std::cell::RefCell<Fake>>);
        assert!(old_image.fault.is_some());
    }

    #[test]
    fn the_generator_waits_for_the_fpga_starts_off_and_ends_off() {
        let fake = std::cell::RefCell::new(Fake { attaching: true, on: true, ..Default::default() });
        let link = DirectLink::new();
        let mut session = Session::new(Some(&fake), &link);
        let mut s = DirectState::new();
        s.apply_control(Control::Generator(Change::Hz(5_000.0), false));
        s.apply_control(Control::Generator(Change::Vpp(2.0), false));
        s.apply_control(Control::Generator(Change::Output(true), false));
        s.drive_generator(&mut session);
        assert!(s.generator.is_none() && s.changes.len() == 3, "nothing is lost and nothing claimed");
        fake.borrow_mut().attaching = false;
        s.drive_generator(&mut session);
        assert_eq!(fake.borrow().log, ["off", "SIN 5000 2 0", "SIN 5000 2 0", "output true"], "a knob's turns are one change");
        assert_eq!(s.input_setup().generator, Some(Settings { on: true, hz: 5_000.0, vpp: 2.0, ..Default::default() }));

        // A stale view of the output, and a level out of range: refused, the output as it was.
        s.apply_control(Control::Generator(Change::Hz(1.0), false));
        s.drive_generator(&mut session);
        assert!(s.fault.take().is_some());
        s.apply_control(Control::Generator(Change::Offset(4.5), true));
        s.drive_generator(&mut session);
        assert!(s.fault.as_deref().unwrap().contains("within 5 V") && s.generator.unwrap().offset == 0.0 && fake.borrow().on);

        let table = link.submit(Request::Table(vec![0, 100])).unwrap();
        let arb = link.submit(Request::Configure(Settings { wave: 6, ..Default::default() })).unwrap();
        s.drive_generator(&mut session);
        assert!([table, arb].iter().all(|t| link.wait(*t, Duration::ZERO).is_ok()) && s.fault.is_none());
        assert!(s.generator.unwrap().on, "new settings leave the output as it is");
        s.apply_control(Control::DefaultSetup);
        s.drive_generator(&mut session);
        assert!(!fake.borrow().on && !s.generator.unwrap().on);

        fake.borrow_mut().uncalibrated = true;
        let on = link.submit(Request::Output(true)).unwrap();
        s.drive_generator(&mut session);
        assert!(link.wait(on, Duration::ZERO).unwrap_err().contains("no level calibration") && !s.generator.unwrap().on);
        assert!(s.status().contains("no level calibration"));
        let shared = test_shared();
        s.announce_setup(&shared);
        let shown = shared.mailbox.lock().unwrap().latest.clone();
        assert!(shown.status.contains("no level calibration") && shown.setup.generator == s.generator && !s.setup_dirty);

        fake.borrow_mut().on = true;
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let _session = session;
            panic!("acquisition died");
        }));
        assert!(unwound.is_err() && !fake.borrow().on && !link.present());
    }
}
