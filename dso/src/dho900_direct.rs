//! Direct bare-metal MakepadOS acquisition bridge for the Rigol DHO924S.
//!
//! When running on MakepadOS (`--cfg makepad_os`), `makepad-dso` acquires live 12-bit ADC
//! waveforms directly from the resident XDMA + Zynq FPGA hardware driver via C-ABI host
//! symbols registered by `makepad-jit` (no Linux OOS process or TCP SCPI socket required).
use super::{
    Channel, Control, Coupling, Frame, InputSetup, Shared, TriggerSettings, TriggerSlope,
    TriggerSource, TriggerStatus, TriggerSweep,
};
#[cfg(makepad_os)]
use std::net::Ipv4Addr;
#[cfg(makepad_os)]
use std::sync::{atomic::Ordering, Arc};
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

#[cfg(makepad_os)]
const RAW_MID: f64 = 32768.0;
#[cfg(makepad_os)]
const COUNTS_PER_DIV: f64 = 7500.0;
#[cfg(makepad_os)]
const CAP_PER_CH: usize = 1024;
const BASELINE_POINTS: usize = 1000;
const SOURCE: &str = "MakepadOS Direct FPGA";
/// The bridge's answer while the FPGA still attaches after power-on (`-EAGAIN`).
const ATTACHING: i64 = -11;
/// The bridge's answer without an FPGA to acquire from (`-ENODEV`).
const NO_FPGA: i64 = -19;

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
}

pub(super) struct DirectState {
    enabled: [bool; 4],
    focus: Channel,
    volts_per_div: [f64; 4],
    offset_volts: [f64; 4],
    coupling: [Coupling; 4],
    seconds_per_div: f64,
    delay_seconds: f64,
    running: bool,
    single_armed: bool,
    trigger: TriggerSettings,
    cfg_dirty: bool,
    force_pending: bool,
    has_live_frame: bool,
    stopped_dirty: bool,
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
            Control::ChannelVoltsPerDiv(ch, v) | Control::ChannelInputScaleStep(ch, v) => {
                self.volts_per_div[ch.index()] = v;
                self.cfg_dirty = true;
            }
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
            }
            _ => {}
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
        }
        setup
    }

    fn make_frame(&self, v: FrameValues) -> Frame {
        let i = v.channel.index();
        Frame {
            timing_cache: OnceLock::new(),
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
            x_origin: -5.0 * self.seconds_per_div + self.delay_seconds,
            volts_per_div: self.volts_per_div[i],
            offset_volts: self.offset_volts[i],
            seconds_per_div: self.seconds_per_div,
            delay_seconds: self.delay_seconds,
            coupling: self.coupling[i],
            trigger_status: v.trigger.status,
            trigger: Some(v.trigger),
            running: self.running,
            trigger_level: v.trigger.level_volts,
            source_elapsed_ns: None,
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
            }));
        }
        shared.publish_channels(
            status.into(),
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
                self.link.status().into(),
                std::array::from_fn(|_| None),
                None,
                Some(self.enabled),
                Some(self.trigger),
                None,
                Some(self.input_setup()),
            );
        }
    }

    fn publish_stopped_if_needed(&mut self, shared: &Shared) {
        if !self.running && !self.force_pending && std::mem::take(&mut self.stopped_dirty) {
            shared.publish(
                self.link.status().into(),
                None,
                Some(self.enabled),
                Some(self.trigger),
                None,
            );
        }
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
            shared.publish(now_link.status().into(), None, Some(self.enabled), Some(self.trigger), None);
        } else {
            self.publish_stopped_if_needed(shared);
        }
        wait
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
    let mut ethernet_ip: Option<Ipv4Addr> = None;
    let mut next_ip_probe = Instant::now();

    while !shared.stopping.load(Ordering::Acquire) {
        refresh_ethernet_ip(&mut ethernet_ip, &mut next_ip_probe);
        // Drain queued UI / front-panel controls.
        {
            let mut mailbox = shared.mailbox.lock().unwrap();
            while let Some(ctrl) = mailbox.controls.pop_front() {
                state.apply_control(ctrl);
            }
        }

        let ch_mask = state.ch_mask();
        if ch_mask == 0 {
            state.publish_all_off_if_needed(&shared);
            std::thread::park_timeout(Duration::from_millis(20));
            continue;
        }

        let rate_hz = state.rate_hz();
        if state.cfg_dirty {
            let trig_ch = match state.trigger.source {
                TriggerSource::Channel(c) => c.number(),
                _ => 1,
            };
            let trig_scale = state.volts_per_div[usize::from(trig_ch.saturating_sub(1)).min(3)];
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
                    state.trigger.level_volts,
                    auto_trig,
                )
            };
            if cfg_rc != 0 {
                let wait = state.handle_non_live(&shared, i64::from(cfg_rc), Instant::now());
                std::thread::park_timeout(wait);
                continue;
            }
            state.cfg_dirty = false;
            if state.link != FpgaLink::Live {
                state.link = FpgaLink::Live;
                last_fps_at = Instant::now();
                fps_frames = 0;
                transfer_fps = 0.0;
                if !state.running && !state.force_pending {
                    state.stopped_dirty = false;
                    shared.publish(SOURCE.into(), None, Some(state.enabled), Some(state.trigger), None);
                }
            }
        }

        if !state.running && !state.force_pending {
            state.publish_stopped_if_needed(&shared);
            std::thread::park_timeout(Duration::from_millis(25));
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
            let scale = state.volts_per_div[i] / COUNTS_PER_DIV;
            let mut samples = Vec::with_capacity(n);
            let mut sum = 0.0f64;
            let mut sum_sq = 0.0f64;
            let mut min_v = f64::INFINITY;
            let mut max_v = f64::NEG_INFINITY;
            let mut clipped = false;
            for &w in raw {
                if w <= 16 || w >= 65519 {
                    clipped = true;
                }
                let v = (f64::from(w) - RAW_MID) * scale - state.offset_volts[i];
                samples.push(v as f32);
                sum += v;
                sum_sq += v * v;
                min_v = min_v.min(v);
                max_v = max_v.max(v);
            }
            let mean = sum / n as f64;
            let rms = (sum_sq / n as f64).sqrt();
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
                min_volts: min_v,
                max_volts: max_v,
                clipped,
                trigger: state.trigger,
                rate_hz,
                now,
                transfer_fps,
                hardware_frames: hw_frame as u64,
                hardware_fps: transfer_fps,
            }));
        }

        shared.publish_channels(
            SOURCE.into(),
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
    use super::super::{Mailbox, Snapshot};
    use std::collections::VecDeque;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};

    fn test_shared() -> Arc<Shared> {
        Arc::new(Shared {
            deep_endpoint: Default::default(),
            deep_busy: Default::default(),
            phase_mask: Default::default(),
            generator_wanted: Default::default(),
            trigger_path_wanted: Default::default(),
            session_started: Mutex::new(None),
            logic: Default::default(),
            spectra: Default::default(),
            next_spectrum: Default::default(),
            stopping: AtomicBool::new(false),
            mailbox: Mutex::new(Mailbox {
                latest: Arc::new(Snapshot {
                    setup: InputSetup::default(),
                    ethernet_ip: None,
                    trigger: None,
                    status: String::new(),
                    frame: None,
                    frames: Default::default(),
                    active_channel: None,
                    channel_enabled: None,
                }),
                online: true,
                controls: VecDeque::new(),
                viewer_control_error: None,
            }),
        })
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
}
