//! Wire formats: UFACTORY's "Data Description of TCP port" and private Modbus/TCP manual.
//! https://docs.supportarticle.ufactory.cc/support_articles/developer/firmware/data-description-of-tcp-port.html
//! https://docs.api.ufactory.cc/private_modbus_tcp/p08-system-state-11-20.html
//! https://docs.api.ufactory.cc/private_modbus_tcp/p09-basic-motion-21-30.html
//! https://docs.api.ufactory.cc/private_modbus_tcp/p12-other-robotic-arm-function-51-100.html
//! https://github.com/xArm-Developer/xArm-Python-SDK/blob/master/xarm/core/config/x_config.py
//! Connecting opens only read-only report ports (30000 and 30002). Port 502 opens only on
//! explicit operator actions.

use crate::recording::{FrameSample, MAX_SAMPLE_GAP_US};
use crate::workspace::valid_pose;
use makepad_widgets::{ThreadOptions, ThreadSpawner};
use std::{
    io::{self, Read, Write},
    net::{IpAddr, SocketAddr, TcpStream},
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};

const ACTUAL_PORT: u16 = 30000;
const RICH_PORT: u16 = 30002;
const COMMAND_PORT: u16 = 502;
const ACTUAL_AGE: Duration = Duration::from_millis(200); // actual measurements run at 200–250 Hz
const RICH_AGE: Duration = Duration::from_millis(700); // rich reports run at 5 Hz
const SOCKET_TIMEOUT: Duration = Duration::from_secs(3);
const STREAM_GAP_IDLE: Duration = Duration::from_secs(3);
const SLOW_TCP: f32 = 10.0;
const SLOW_JOINT: f32 = 2.0_f32 * std::f32::consts::PI / 180.0;

pub const MIN_JOINT_SPEED_RAD_S: f64 = 1.0 * std::f64::consts::PI / 180.0;
pub const MAX_JOINT_SPEED_RAD_S: f64 = 180.0 * std::f64::consts::PI / 180.0;
pub const DEFAULT_JOINT_ACCEL_RAD_S2: f64 = 1.0;
pub const MAX_JOINT_ACCEL_RAD_S2: f64 = 10.0;
const MOVE_SETTLE: Duration = Duration::from_millis(250);
const ORIGIN_TOLERANCE_RAD: f64 = 0.005;
const MIN_MOVE_DELTA_RAD: f64 = 1e-4;
const TGPIO_POLL_INTERVAL: Duration = Duration::from_millis(40);
const TGPIO_RELEASE_MIN: Duration = Duration::from_millis(100);
const TGPIO_DEBOUNCE: Duration = Duration::from_millis(280);
/// A hold-to-move release must last this long, so a brief finger slip never locks the brakes.
const TGPIO_HOLD_RELEASE: Duration = Duration::from_millis(80);
/// Lets alarm bits (C37 collision, servo errors) drop after a clear before the servos re-enable.
const FREE_DRIVE_SETTLE: Duration = Duration::from_millis(120);
const MODE_SETTLE_WAIT: Duration = Duration::from_millis(800);
const FLANGE_INTERRUPT: &str = "Flange button pressed — entering Free-drive";
/// UF850 end-flange physical button flips bit 0 (0x0001) of Tool Digital Input register 0x0A12.
const TGPIO_BUTTON_BIT: u32 = 1 << 0;
/// While a joint servo error is active, its reg 106 servo codes are re-read this often.
const SERVO_DIAG_INTERVAL: Duration = Duration::from_secs(1);

/// What the physical end-flange button does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlangeButtonMode {
    /// Presses teach Point A and Point B, then the arm loops between them.
    #[default]
    AbLoop,
    /// Holding the button free-drives the arm; releasing it locks the arm in Position mode.
    HoldToMove,
    /// The button is ignored and its register is not polled.
    Off,
}

impl FlangeButtonMode {
    /// Choices in the order of the toolbar drop-down.
    pub const ALL: [Self; 3] = [Self::AbLoop, Self::HoldToMove, Self::Off];

    pub fn polls_button(self) -> bool {
        self != Self::Off
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ControlMode {
    Position = 0,
    Manual = 2,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlowLimits {
    pub enabled: bool,
    pub tcp_mm_s: f64,
    pub joint_deg_s: f64,
}

#[derive(Clone, Debug)]
pub struct Sample {
    pub joints: [f64; 6],
    pub tcp_mm: [f64; 3],
    pub tcp_offset: [f64; 6],
    pub mode: u8,
    pub state: u8,
    pub rich_state: u8,
    pub error: u8,
    pub warning: u8,
    /// Servo fault codes of Joints 1..6 (reg 106), read only while a joint servo error is active.
    pub servo_errors: [u8; 6],
    pub slow: Option<SlowLimits>,
    pub busy: bool,
    pub notice: String,
}

impl Sample {
    pub fn move_ready(&self) -> bool {
        !self.busy
            && self.error == 0
            && self.warning == 0
            && self.mode == 0
            && matches!(self.state, 0 | 2)
            && matches!(self.rich_state, 0 | 2)
    }

    pub fn in_free_drive(&self) -> bool {
        self.error == 0 && self.mode == 2 && matches!(self.state, 0 | 2)
    }
}

#[derive(Clone, Debug)]
pub enum Link {
    Disconnected,
    Connecting,
    Live(Sample),
    Fault(String),
}

#[derive(Clone, Copy)]
struct Measured {
    time_us: u64,
    joints: [f64; 6],
    tcp_mm: [f64; 3],
    mode: u8,
    state: u8,
}

#[derive(Clone, Copy)]
struct Metadata {
    tcp_offset: [f64; 6],
    payload: [f64; 4],
    gravity: [f64; 3],
    mode: u8,
    state: u8,
    error: u8,
    warning: u8,
    slow: Option<SlowLimits>,
}

pub struct CompletedCapture {
    pub samples: Vec<FrameSample>,
    pub tool_offset: [f64; 6],
    pub reason: String,
    pub auto_loop: bool,
}

// Only the actual-report reader appends. It may grow this Vec outside the feed lock,
// so a long take cannot hold up painting, stopping, or the other report reader.
type SampleBuffer = Arc<Mutex<Vec<FrameSample>>>;

struct Capture {
    samples: SampleBuffer,
    setup: Metadata,
    armed: Instant,
    first_us: Option<u64>,
    prev_us: u64,
    count: usize,
    button_triggered: bool,
}

struct Finished {
    samples: SampleBuffer,
    tool_offset: [f64; 6],
    reason: String,
    auto_loop: bool,
}

fn take_finished(slot: &mut Option<Finished>) -> Option<CompletedCapture> {
    // A reader that accepted a packet just before Stop may be finishing its append.
    // Once the take closes no new reader can acquire a reference.
    if Arc::strong_count(&slot.as_ref()?.samples) != 1 {
        return None;
    }
    let finished = slot.take().unwrap();
    let samples = Arc::into_inner(finished.samples).unwrap().into_inner().unwrap();
    Some(CompletedCapture {
        samples,
        tool_offset: finished.tool_offset,
        reason: finished.reason,
        auto_loop: finished.auto_loop,
    })
}

#[derive(Default)]
struct Feed {
    /// The instant a test reads as now (it moves timestamps by hand); the app reads the system clock.
    #[cfg(test)]
    clock: Option<Instant>,
    capture: Option<Capture>,
    finished: Option<Finished>,
    actual: Option<(Instant, Measured)>,
    rich: Option<(Instant, Metadata)>,
    /// Servo fault codes of Joints 1..6; zero unless the controller reports error 11..=16.
    servo_errors: [u8; 6],
    prev_actual_mode: Option<u8>,
    flange_mode: FlangeButtonMode,
    ui_manual_active: bool,
    flange_presses: u64,
    flange_button_down: bool,
    /// Free-drive was entered by a hold-to-move press; its release locks the arm.
    flange_hold: bool,
    button_interrupt: bool,
    closed: bool,
    pending: Option<Action>,
    in_flight: Option<Action>,
    last_move_sent: Option<Instant>,
    fault: Option<String>,
    notice: String,
    /// The latest failure the UI has not surfaced yet.
    failure: Option<String>,
}

impl Feed {
    /// The feed's time: the system's monotonic clock, or a test's fixed instant.
    fn now(&self) -> Instant {
        #[cfg(test)]
        if let Some(now) = self.clock {
            return now;
        }
        Instant::now()
    }

    fn active(&self) -> bool {
        !self.closed && self.fault.is_none()
    }

    fn fresh_reports(&self) -> Result<(Measured, Metadata), &'static str> {
        if !self.active() {
            return Err("Controller is disconnected");
        }
        let (Some((at, actual)), Some((rt, rich))) = (self.actual, self.rich) else {
            return Err("Waiting for live UF850 reports");
        };
        let now = self.now();
        if now.saturating_duration_since(at) > ACTUAL_AGE
            || now.saturating_duration_since(rt) > RICH_AGE
        {
            return Err("Controller telemetry is stale");
        }
        Ok((actual, rich))
    }

    fn finish_capture(&mut self, reason: &str) {
        self.finish_capture_with(reason, false);
    }

    fn finish_capture_with(&mut self, reason: &str, auto_loop: bool) {
        if let Some(capture) = self.capture.take() {
            self.finished = Some(Finished {
                samples: capture.samples,
                tool_offset: capture.setup.tcp_offset,
                reason: reason.to_owned(),
                auto_loop,
            });
        }
    }

    fn report_fault(&mut self, reason: String) {
        if self.active() {
            self.finish_capture(&reason);
            self.fault = Some(reason);
        }
    }

    fn teaching_setup(&self, now: Instant) -> Result<Metadata, &'static str> {
        if !self.active() { return Err("Controller is disconnected"); }
        let (Some((at, actual)), Some((rt, rich))) = (self.actual, self.rich) else {
            return Err("Waiting for measured joints and controller settings");
        };
        if now.saturating_duration_since(at) > ACTUAL_AGE || now.saturating_duration_since(rt) > RICH_AGE {
            return Err("Controller telemetry is stale");
        }
        if rich.error != 0 || rich.warning != 0 { return Err("Controller reported an alarm or warning"); }
        let button_grace = self.capture.as_ref().is_some_and(|c| {
            c.button_triggered && now.saturating_duration_since(c.armed) <= RICH_AGE
        });
        if actual.mode != 2 || (!button_grace && rich.mode != 2) {
            return Err("Hand-guided recording requires Manual Mode");
        }
        if !matches!(actual.state, 0..=2) || (!button_grace && !matches!(rich.state, 0..=2)) {
            return Err("Controller left its active teaching state");
        }
        if !valid_pose(actual.joints) { return Err("Measured joint outside the UF850 range"); }
        if let Some(capture) = &self.capture {
            if capture.setup.tcp_offset != rich.tcp_offset { return Err("Tool offset changed"); }
            if capture.setup.gravity != rich.gravity { return Err("Mounting direction changed"); }
            if capture.setup.payload != rich.payload { return Err("Tool payload changed"); }
        }
        Ok(rich)
    }

    fn check_capture(&mut self, now: Instant) {
        if let Some(button_triggered) = self.capture.as_ref().map(|c| c.button_triggered) {
            if let Err(reason) = self.teaching_setup(now) {
                if button_triggered {
                    let released_cleanly = self.actual.is_some_and(|(_, a)| a.mode != 2 && a.state != 4)
                        && self.rich.is_some_and(|(_, r)| r.error == 0 && r.warning == 0);
                    if released_cleanly {
                        self.finish_capture_with("Recorded via arm button", true);
                    } else {
                        self.finish_capture_with(reason, false);
                    }
                } else {
                    self.finish_capture(reason);
                }
            }
        }
    }

    fn on_measurement(&mut self, now: Instant, actual: Measured) -> Option<(SampleBuffer, FrameSample)> {
        let prev_mode = self.prev_actual_mode.replace(actual.mode);
        self.actual = Some((now, actual));
        if actual.mode != 2 {
            self.ui_manual_active = false;
        }
        // Pressing the physical Manual/Free-Drive button on the UF850 arm switches actual.mode
        // to 2 at 250 Hz. In A-B loop mode, auto-start a button-triggered recording unless the
        // app itself requested Manual mode.
        if self.flange_mode == FlangeButtonMode::AbLoop
            && !self.ui_manual_active
            && self.capture.is_none()
            && prev_mode.is_some_and(|m| m != 2)
            && actual.mode == 2
        {
            if let Some((rt, rich)) = self.rich {
                if now.saturating_duration_since(rt) <= RICH_AGE
                    && rich.error == 0
                    && rich.warning == 0
                    && matches!(actual.state, 0..=2)
                    && valid_pose(actual.joints)
                {
                    let samples: SampleBuffer = Arc::default();
                    self.finished = None;
                    self.capture = Some(Capture {
                        samples: samples.clone(),
                        setup: rich,
                        armed: now,
                        first_us: Some(actual.time_us),
                        prev_us: actual.time_us,
                        count: 1,
                        button_triggered: true,
                    });
                    self.notice = "Arm button held — recording movement…".into();
                    return Some((samples, FrameSample {
                        time_us: 0,
                        joints: actual.joints,
                        tcp_mm: actual.tcp_mm,
                    }));
                }
            }
        }
        self.check_capture(now);
        let capture = self.capture.as_mut()?;
        if now < capture.armed {
            capture.prev_us = actual.time_us;
            return None;
        }
        let step = actual.time_us.checked_sub(capture.prev_us);
        if !matches!(step, Some(1..=MAX_SAMPLE_GAP_US)) {
            self.finish_capture("Gap in the controller sample clock");
            return None;
        }
        let first_us = *capture.first_us.get_or_insert(actual.time_us);
        capture.prev_us = actual.time_us;
        capture.count += 1;
        Some((capture.samples.clone(), FrameSample {
            time_us: actual.time_us - first_us, joints: actual.joints, tcp_mm: actual.tcp_mm,
        }))
    }

    fn link(&self) -> Link {
        if self.closed {
            return Link::Disconnected;
        }
        if let Some(reason) = &self.fault {
            return Link::Fault(reason.clone());
        }
        let (Some((at, actual)), Some((rt, rich))) = (self.actual, self.rich) else {
            return Link::Connecting;
        };
        let now = self.now();
        if now.saturating_duration_since(at) > ACTUAL_AGE || now.saturating_duration_since(rt) > RICH_AGE {
            return Link::Fault("Controller telemetry is stale".into());
        }
        // The independently timed reports must agree on the teach mode before admitting a capture.
        if actual.mode != rich.mode {
            return Link::Connecting;
        }
        Link::Live(Sample {
            joints: actual.joints,
            tcp_mm: actual.tcp_mm,
            tcp_offset: rich.tcp_offset,
            mode: actual.mode,
            state: actual.state,
            rich_state: rich.state,
            error: rich.error,
            warning: rich.warning,
            servo_errors: self.servo_errors,
            slow: rich.slow,
            busy: self.pending.is_some() || self.in_flight.is_some(),
            notice: self.notice.clone(),
        })
    }

    /// Logs a failure and keeps it for the UI, so a rejected command is never masked.
    fn report_failure(&mut self, what: &str, reason: &str) {
        eprintln!("[robot] {what} failed: {reason}");
        self.notice = format!("Unconfirmed: {reason}");
        self.failure = Some(self.notice.clone());
    }

    /// Records the control worker's outcome for `action`.
    fn finish_action(&mut self, action: &Action, outcome: Result<String, String>) {
        self.in_flight = None;
        match outcome {
            Ok(text) => {
                if matches!(
                    action,
                    Action::MoveJoint { .. }
                        | Action::MoveJointPath { .. }
                        | Action::LoopJointPath { .. }
                        | Action::TweenPoses { .. }
                ) {
                    self.last_move_sent = Some(self.now());
                }
                self.notice = text;
            }
            // A motion the flange button interrupted hands over to Free-drive; it did not fail.
            Err(e) if e == FLANGE_INTERRUPT => self.notice = e,
            Err(e) => self.report_failure(action.name(), &e),
        }
    }

    /// Hold-to-move press: interrupt any motion and enter Free-drive at once.
    fn press_to_move(&mut self, send: &mpsc::SyncSender<()>) {
        match queue_free_drive(self, send) {
            Ok(()) => self.flange_hold = true,
            Err(e) => self.report_failure("Flange Free-drive", &e),
        }
    }

    /// Hold-to-move release: lock the arm where the operator left it. Only a release that
    /// follows a hold-to-move press locks; an operator command since then takes precedence.
    fn release_to_hold(&mut self, send: &mpsc::SyncSender<()>) {
        if !std::mem::take(&mut self.flange_hold) {
            return;
        }
        if let Err(e) = eligible(self, &Action::HoldPosition, false) {
            self.report_failure("HoldPosition", &e);
            return;
        }
        if matches!(self.pending, None | Some(Action::ButtonFreeDrive)) {
            if let Err(e) = dispatch(self, send, Action::HoldPosition) {
                self.report_failure("HoldPosition", &e);
            }
        }
    }
}

/// Puts `action` in the single pending slot and wakes the control worker.
fn dispatch(feed: &mut Feed, send: &mpsc::SyncSender<()>, action: Action) -> Result<(), String> {
    feed.pending = Some(action);
    match send.try_send(()) {
        Ok(()) | Err(mpsc::TrySendError::Full(())) => Ok(()),
        Err(mpsc::TrySendError::Disconnected(())) => {
            feed.pending = None;
            Err("Controller worker is unavailable".into())
        }
    }
}

/// Supersedes any queued command with Free-drive and interrupts a running motion.
fn queue_free_drive(feed: &mut Feed, send: &mpsc::SyncSender<()>) -> Result<(), String> {
    eligible(feed, &Action::ButtonFreeDrive, false)?;
    feed.button_interrupt = true;
    feed.ui_manual_active = true;
    dispatch(feed, send, Action::ButtonFreeDrive)
}

#[derive(Clone, Debug)]
enum Action {
    LowerLimits,
    EnablePosition,
    EnableManual,
    ButtonFreeDrive,
    /// Locks the arm in Position mode where it stands (hold-to-move release).
    HoldPosition,
    Disable,
    MoveJoint {
        origin: [f64; 6],
        target: [f64; 6],
        speed_rad_s: f64,
        accel_rad_s2: f64,
    },
    MoveJointPath {
        origin: [f64; 6],
        waypoints: Vec<[f64; 6]>,
        speed_rad_s: f64,
        accel_rad_s2: f64,
        auto_enable: bool,
    },
    LoopJointPath {
        waypoints: Vec<[f64; 6]>,
        speed_rad_s: f64,
        accel_rad_s2: f64,
    },
    TweenPoses {
        pos_a: [f64; 6],
        pos_b: [f64; 6],
        speed_rad_s: f64,
        accel_rad_s2: f64,
    },
    Stop,
}

impl Action {
    fn name(&self) -> &'static str {
        match self {
            Self::LowerLimits => "LowerLimits",
            Self::EnablePosition => "EnablePosition",
            Self::EnableManual => "EnableManual",
            Self::ButtonFreeDrive => "ButtonFreeDrive",
            Self::HoldPosition => "HoldPosition",
            Self::Disable => "Disable",
            Self::MoveJoint { .. } => "MoveJoint",
            Self::MoveJointPath { .. } => "MoveJointPath",
            Self::LoopJointPath { .. } => "LoopJointPath",
            Self::TweenPoses { .. } => "TweenPoses",
            Self::Stop => "Stop",
        }
    }
}

#[derive(Default)]
pub struct Controller {
    detached: Option<Finished>,
    session: Option<(Arc<Mutex<Feed>>, mpsc::SyncSender<()>)>,
    flange_mode: FlangeButtonMode,
}

impl Drop for Controller {
    fn drop(&mut self) {
        self.disconnect();
    }
}

impl Controller {
    pub fn disconnect(&mut self) {
        if let Some((feed, _)) = self.session.take() {
            let mut feed = feed.lock().unwrap();
            feed.finish_capture("Controller disconnected");
            feed.closed = true;
            if let Some(finished) = feed.finished.take() {
                debug_assert!(self.detached.is_none());
                self.detached = Some(finished);
            }
        }
    }

    pub fn start_capture(&mut self) -> Result<(), String> {
        let (feed, _) = self.session.as_ref().ok_or("Connect to the UF850 first")?;
        let mut feed = feed.lock().unwrap();
        if self.detached.is_some() || feed.finished.is_some() {
            return Err("Collect the previous recording first".into());
        }
        if feed.capture.is_some() { return Err("Already recording".into()); }
        let armed = feed.now();
        let setup = feed.teaching_setup(armed)?;
        let (_, previous) = feed.actual.unwrap();
        feed.capture = Some(Capture {
            samples: Arc::default(),
            setup,
            armed,
            first_us: None,
            prev_us: previous.time_us,
            count: 0,
            button_triggered: false,
        });
        Ok(())
    }

    /// Switching modes forgets presses and a pending hold release from the previous mode.
    pub fn set_flange_mode(&mut self, mode: FlangeButtonMode) {
        self.flange_mode = mode;
        if let Some((feed, _)) = &self.session {
            let mut feed = feed.lock().unwrap();
            feed.flange_mode = mode;
            feed.flange_presses = 0;
            feed.flange_hold = false;
        }
    }

    pub fn flange_mode(&self) -> FlangeButtonMode {
        self.flange_mode
    }

    /// The operator is holding the flange button in hold-to-move mode.
    pub fn is_flange_holding(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|(feed, _)| feed.lock().unwrap().flange_hold)
    }

    /// A hold-to-move release is locking the arm in Position mode.
    pub fn is_locking_position(&self) -> bool {
        self.session.as_ref().is_some_and(|(feed, _)| {
            let g = feed.lock().unwrap();
            matches!(g.pending, Some(Action::HoldPosition))
                || matches!(g.in_flight, Some(Action::HoldPosition))
        })
    }

    /// The latest controller failure the UI has not shown yet.
    pub fn take_failure(&self) -> Option<String> {
        self.session.as_ref()?.0.lock().unwrap().failure.take()
    }

    pub fn is_looping(&self) -> bool {
        self.session.as_ref().is_some_and(|(feed, _)| {
            let g = feed.lock().unwrap();
            matches!(
                g.in_flight,
                Some(Action::LoopJointPath { .. } | Action::TweenPoses { .. })
            ) || matches!(
                g.pending,
                Some(Action::LoopJointPath { .. } | Action::TweenPoses { .. })
            )
        })
    }

    pub fn is_tweening(&self) -> bool {
        self.session.as_ref().is_some_and(|(feed, _)| {
            let g = feed.lock().unwrap();
            matches!(g.in_flight, Some(Action::TweenPoses { .. }))
                || matches!(g.pending, Some(Action::TweenPoses { .. }))
        })
    }

    pub fn take_flange_presses(&self) -> u64 {
        let Some((feed, _)) = &self.session else {
            return 0;
        };
        let mut g = feed.lock().unwrap();
        let n = g.flange_presses;
        g.flange_presses = 0;
        n
    }

    pub fn is_flange_button_down(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|(feed, _)| feed.lock().unwrap().flange_button_down)
    }

    pub fn is_button_capturing(&self) -> bool {
        self.session.as_ref().is_some_and(|(feed, _)| {
            feed.lock()
                .unwrap()
                .capture
                .as_ref()
                .is_some_and(|c| c.button_triggered)
        })
    }

    pub fn stop_capture(&mut self) {
        if let Some((feed, _)) = &self.session {
            let mut feed = feed.lock().unwrap();
            let now = feed.now();
            feed.check_capture(now);
            feed.finish_capture("Stopped by operator");
        }
    }

    /// Sample count and elapsed robot microseconds while a take is active.
    pub fn capture_status(&self) -> Option<(usize, u64)> {
        let mut feed = self.session.as_ref()?.0.lock().unwrap();
        let now = feed.now();
        feed.check_capture(now);
        let capture = feed.capture.as_ref()?;
        Some((capture.count, capture.first_us.map_or(0, |t| capture.prev_us - t)))
    }

    pub fn take_completed_capture(&mut self) -> Option<CompletedCapture> {
        if self.detached.is_some() { return take_finished(&mut self.detached); }
        let mut feed = self.session.as_ref()?.0.lock().unwrap();
        let now = feed.now();
        feed.check_capture(now);
        take_finished(&mut feed.finished)
    }

    pub fn status(&self) -> Link {
        self.session.as_ref().map_or(Link::Disconnected, |(feed, _)| {
            feed.lock().unwrap().link()
        })
    }

    pub fn connect(&mut self, spawner: &ThreadSpawner, ip: IpAddr) {
        self.disconnect();
        let feed = Arc::new(Mutex::new(Feed {
            flange_mode: self.flange_mode,
            ..Default::default()
        }));
        let (send, actions) = mpsc::sync_channel(1);
        self.session = Some((feed.clone(), send.clone()));
        let launch = || -> Result<(), String> {
            if ip.is_unspecified() || ip.is_multicast() || matches!(ip, IpAddr::V4(v) if v.is_broadcast()) {
                return Err("Enter the unicast IP of one UF850 controller".into());
            }
            for port in [ACTUAL_PORT, RICH_PORT] {
                let feed = feed.clone();
                spawner.spawn_worker(ThreadOptions::default(), move || {
                    if let Err(e) = stream_reports(ip, port, &feed) {
                        let mut feed = feed.lock().unwrap();
                        feed.report_fault(format!("Port {port}: {e}"));
                    }
                }).map_err(|e| format!("Could not start report worker: {e:?}"))?.detach();
            }
            {
                let feed = feed.clone();
                let send = send.clone();
                spawner.spawn_worker(ThreadOptions::default(), move || {
                    poll_flange_button(ip, &feed, &send);
                }).map_err(|e| format!("Could not start flange button worker: {e:?}"))?.detach();
            }
            let feed = feed.clone();
            spawner.spawn_worker(ThreadOptions::default(), move || {
                while actions.recv().is_ok() {
                    let action = {
                        let mut guard = feed.lock().unwrap();
                        let Some(action) = guard.pending.take() else { continue };
                        guard.in_flight = Some(action.clone());
                        action
                    };
                    // Bind every action to this particular link; never retry after a lost response.
                    let outcome = command(ip, &feed, &action);
                    feed.lock().unwrap().finish_action(&action, outcome);
                }
            }).map_err(|e| format!("Could not start control worker: {e:?}"))?.detach();
            Ok(())
        };
        if let Err(e) = launch() {
            feed.lock().unwrap().report_fault(e);
        }
    }

    fn queue(&self, action: Action) -> Result<(), String> {
        let (feed, send) = self.session.as_ref().ok_or("Connect to the UF850 first")?;
        let mut guard = feed.lock().unwrap();
        eligible(&guard, &action, false)?;
        if matches!(action, Action::Stop) {
            guard.button_interrupt = true;
        } else if guard.in_flight.is_some() || guard.pending.is_some() {
            return Err("Another controller action is pending".into());
        } else {
            guard.button_interrupt = false;
        }
        // An operator command takes over from a held flange button: its release no longer locks.
        guard.flange_hold = false;
        // A stop replaces a pending command and interrupts a multi-step sequence between requests.
        dispatch(&mut guard, send, action)
    }

    pub fn apply_slow_limits(&self) -> Result<(), String> {
        self.queue(Action::LowerLimits)
    }

    pub fn enable_position(&self) -> Result<(), String> {
        self.queue(Action::EnablePosition)
    }

    pub fn enable_manual(&self) -> Result<(), String> {
        if let Some((feed, _)) = &self.session {
            feed.lock().unwrap().ui_manual_active = true;
        }
        self.queue(Action::EnableManual)
    }

    pub fn disable_servos(&self) -> Result<(), String> {
        self.queue(Action::Disable)
    }

    pub fn move_joint(
        &self,
        origin: [f64; 6],
        target: [f64; 6],
        speed_rad_s: f64,
        accel_rad_s2: f64,
    ) -> Result<(), String> {
        self.queue(Action::MoveJoint { origin, target, speed_rad_s, accel_rad_s2 })
    }

    pub fn move_joint_path(
        &self,
        origin: [f64; 6],
        waypoints: Vec<[f64; 6]>,
        speed_rad_s: f64,
        accel_rad_s2: f64,
        auto_enable: bool,
    ) -> Result<(), String> {
        self.queue(Action::MoveJointPath {
            origin,
            waypoints,
            speed_rad_s,
            accel_rad_s2,
            auto_enable,
        })
    }

    pub fn loop_joint_path(
        &self,
        waypoints: Vec<[f64; 6]>,
        speed_rad_s: f64,
        accel_rad_s2: f64,
    ) -> Result<(), String> {
        self.queue(Action::LoopJointPath {
            waypoints,
            speed_rad_s,
            accel_rad_s2,
        })
    }

    /// Stops any active tween/motion and puts the UF850 into Manual (Free-Drive) mode
    /// in response to a physical flange button press.
    pub fn enter_manual_from_button(&self) -> Result<(), String> {
        let (feed, send) = self.session.as_ref().ok_or("Connect to the UF850 first")?;
        queue_free_drive(&mut feed.lock().unwrap(), send)
    }

    /// Switches to Position mode and smoothly tweens back and forth between two poses in a loop.
    pub fn tween_two_poses(
        &self,
        pos_a: [f64; 6],
        pos_b: [f64; 6],
        speed_rad_s: f64,
        accel_rad_s2: f64,
    ) -> Result<(), String> {
        let (feed, send) = self.session.as_ref().ok_or("Connect to the UF850 first")?;
        let action = Action::TweenPoses { pos_a, pos_b, speed_rad_s, accel_rad_s2 };
        let mut guard = feed.lock().unwrap();
        eligible(&guard, &action, false)?;
        if guard.in_flight.is_some() || guard.pending.is_some() {
            return Err("Another controller action is pending".into());
        }
        guard.button_interrupt = false;
        guard.ui_manual_active = false;
        guard.flange_hold = false;
        dispatch(&mut guard, send, action)
    }

    /// Requests UFACTORY stop state 4 over Ethernet. The physical E-stop is independent.
    pub fn request_stop(&self) -> Result<(), String> {
        self.queue(Action::Stop)
    }
}

fn validate_move_params(
    joints: [f64; 6],
    origin: [f64; 6],
    target: [f64; 6],
    speed_rad_s: f64,
    accel_rad_s2: f64,
) -> Result<(), String> {
    if !speed_rad_s.is_finite()
        || !(MIN_JOINT_SPEED_RAD_S..=MAX_JOINT_SPEED_RAD_S).contains(&speed_rad_s)
    {
        return Err("Joint speed must be between 1°/s and 180°/s".into());
    }
    if !accel_rad_s2.is_finite() || accel_rad_s2 <= 0.0 || accel_rad_s2 > MAX_JOINT_ACCEL_RAD_S2 {
        return Err("Joint acceleration must be > 0 and <= 10.0 rad/s²".into());
    }
    if !crate::workspace::valid_measured_pose(origin) || !valid_pose(target) {
        return Err("Target joint angle outside UF850 limits".into());
    }
    let wire_target = target.map(|v| (v as f32) as f64);
    if !valid_pose(wire_target) {
        return Err("Quantized target joint angle outside UF850 limits".into());
    }
    if joints
        .iter()
        .zip(origin.iter())
        .any(|(&live, &orig)| (live - orig).abs() > ORIGIN_TOLERANCE_RAD)
    {
        return Err("Arm moved since path check; re-stage the move".into());
    }
    if joints
        .iter()
        .zip(target.iter())
        .all(|(&live, &tgt)| (live - tgt).abs() < MIN_MOVE_DELTA_RAD)
    {
        return Err("Arm is already at the requested joint pose".into());
    }
    Ok(())
}

fn eligible(feed: &Feed, action: &Action, in_flight_step: bool) -> Result<(), String> {
    let stop_pending = matches!(feed.pending, Some(Action::Stop));
    match action {
        Action::Stop => {
            if !feed.active() {
                return Err("Controller is disconnected".into());
            }
            if feed.rich.is_none() {
                return Err("Waiting for verified UF850 controller metadata".into());
            }
            Ok(())
        }
        Action::Disable => {
            if stop_pending {
                return Err("Disable superseded by stop request".into());
            }
            if in_flight_step {
                if !feed.active() || feed.rich.is_none() {
                    return Err("Controller link lost during disable".into());
                }
            } else {
                feed.fresh_reports().map_err(str::to_owned)?;
            }
            Ok(())
        }
        Action::EnablePosition | Action::EnableManual => {
            if stop_pending {
                return Err("Enable superseded by stop request".into());
            }
            if in_flight_step {
                feed.fresh_reports().map_err(str::to_owned)?;
                return Ok(());
            }
            let Link::Live(sample) = feed.link() else {
                return Err("Waiting for live, matching UF850 reports".into());
            };
            if sample.state == 1 {
                return Err("Stop the arm before changing power or mode".into());
            }
            if feed.capture.is_some() {
                return Err("Stop hand-guiding recording before changing mode".into());
            }
            Ok(())
        }
        Action::LowerLimits => {
            if stop_pending {
                return Err("Speed change superseded by stop request".into());
            }
            let Link::Live(sample) = feed.link() else {
                return Err("Waiting for live, matching UF850 reports".into());
            };
            if sample.error != 0 || sample.warning != 0 {
                return Err("Inspect controller alarms before changing its limits".into());
            }
            if !matches!(sample.state, 2 | 4) {
                return Err("Wait for the controller to be idle or stopped before applying limits".into());
            }
            Ok(())
        }
        Action::MoveJoint { origin, target, speed_rad_s, accel_rad_s2 } => {
            if stop_pending {
                return Err("Move superseded by stop request".into());
            }
            let Link::Live(sample) = feed.link() else {
                return Err("Waiting for live, matching UF850 reports".into());
            };
            if sample.error != 0 || sample.warning != 0 {
                return Err("Clear controller error or warning before moving".into());
            }
            if sample.mode != 0 {
                return Err("Enable Position Mode (mode 0) before moving".into());
            }
            if !matches!(sample.state, 0 | 2) || !matches!(sample.rich_state, 0 | 2) {
                return Err("Wait for the arm to be enabled and idle before moving".into());
            }
            let now = feed.now();
            if feed
                .last_move_sent
                .is_some_and(|t| now.saturating_duration_since(t) < MOVE_SETTLE)
            {
                return Err("Wait briefly after the previous move command".into());
            }
            validate_move_params(sample.joints, *origin, *target, *speed_rad_s, *accel_rad_s2)
        }
        Action::MoveJointPath { origin, waypoints, speed_rad_s, accel_rad_s2, auto_enable } => {
            if stop_pending {
                return Err("Path superseded by stop request".into());
            }
            let Link::Live(sample) = feed.link() else {
                return Err("Waiting for live, matching UF850 reports".into());
            };
            if in_flight_step {
                if feed.button_interrupt {
                    return Err(FLANGE_INTERRUPT.into());
                }
                if sample.error != 0 || sample.warning != 0 {
                    return Err("Controller reported error or warning during path".into());
                }
                if sample.mode != 0 || !matches!(sample.state, 0 | 1 | 2) {
                    return Err("Arm stopped during path execution".into());
                }
                return Ok(());
            }
            if *auto_enable {
                if sample.state == 1 {
                    return Err("Wait for the arm to stop before starting a new drawing".into());
                }
                if feed.capture.is_some() {
                    return Err("Stop hand-guiding recording before drawing".into());
                }
            } else {
                if sample.error != 0 || sample.warning != 0 {
                    return Err("Clear controller error or warning before moving".into());
                }
                if sample.mode != 0 {
                    return Err("Enable Position Mode (mode 0) before moving".into());
                }
                if !matches!(sample.state, 0 | 2) || !matches!(sample.rich_state, 0 | 2) {
                    return Err("Wait for the arm to be enabled and idle before moving".into());
                }
            }
            if waypoints.is_empty() {
                return Err("Path has no waypoints".into());
            }
            let now = feed.now();
            if feed
                .last_move_sent
                .is_some_and(|t| now.saturating_duration_since(t) < MOVE_SETTLE)
            {
                return Err("Wait briefly after the previous move command".into());
            }
            if !speed_rad_s.is_finite()
                || !(MIN_JOINT_SPEED_RAD_S..=MAX_JOINT_SPEED_RAD_S).contains(speed_rad_s)
            {
                return Err("Joint speed must be between 1°/s and 180°/s".into());
            }
            if !accel_rad_s2.is_finite() || *accel_rad_s2 <= 0.0 || *accel_rad_s2 > MAX_JOINT_ACCEL_RAD_S2 {
                return Err("Joint acceleration must be > 0 and <= 10.0 rad/s²".into());
            }
            if !crate::workspace::valid_measured_pose(*origin) {
                return Err("Origin joint angle outside UF850 limits".into());
            }
            if sample
                .joints
                .iter()
                .zip(origin.iter())
                .any(|(&live, &orig)| (live - orig).abs() > ORIGIN_TOLERANCE_RAD)
            {
                return Err("Arm moved since path check; re-stage the move".into());
            }
            for &wp in waypoints {
                let wire_wp = wp.map(|v| (v as f32) as f64);
                if !valid_pose(wp) || !valid_pose(wire_wp) {
                    return Err("Path waypoint outside UF850 joint limits".into());
                }
            }
            Ok(())
        }
        Action::ButtonFreeDrive => {
            if stop_pending {
                return Err("Free-drive superseded by stop request".into());
            }
            feed.fresh_reports().map_err(str::to_owned)?;
            Ok(())
        }
        Action::HoldPosition => {
            if stop_pending {
                return Err("Position hold superseded by stop request".into());
            }
            feed.fresh_reports().map_err(str::to_owned)?;
            Ok(())
        }
        Action::TweenPoses { pos_a, pos_b, speed_rad_s, accel_rad_s2 } => {
            if stop_pending {
                return Err("Tween stopped by operator".into());
            }
            let (actual, rich) = feed.fresh_reports().map_err(str::to_owned)?;
            if in_flight_step {
                if feed.button_interrupt {
                    return Err(FLANGE_INTERRUPT.into());
                }
                if rich.error != 0 || rich.warning != 0 {
                    return Err("Controller reported error or warning during tween".into());
                }
                if actual.mode != 0 || !matches!(actual.state, 0 | 1 | 2) {
                    return Err("Arm stopped during tween playback".into());
                }
                return Ok(());
            }
            if !speed_rad_s.is_finite()
                || !(MIN_JOINT_SPEED_RAD_S..=MAX_JOINT_SPEED_RAD_S).contains(speed_rad_s)
            {
                return Err("Joint speed must be between 1°/s and 180°/s".into());
            }
            if !accel_rad_s2.is_finite()
                || *accel_rad_s2 <= 0.0
                || *accel_rad_s2 > MAX_JOINT_ACCEL_RAD_S2
            {
                return Err("Joint acceleration must be > 0 and <= 10.0 rad/s²".into());
            }
            for &wp in [pos_a, pos_b] {
                let wire_wp = wp.map(|v| (v as f32) as f64);
                if !valid_pose(wp) || !valid_pose(wire_wp) {
                    return Err("Tween position outside UF850 joint limits".into());
                }
            }
            Ok(())
        }
        Action::LoopJointPath { waypoints, speed_rad_s, accel_rad_s2 } => {
            if stop_pending {
                return Err("Loop stopped by operator".into());
            }
            let (actual, rich) = feed.fresh_reports().map_err(str::to_owned)?;
            if rich.error != 0 || rich.warning != 0 {
                return Err("Controller reported error or warning".into());
            }
            if actual.mode == 2 {
                return Err("Arm button pressed — recording new track".into());
            }
            if in_flight_step {
                if feed.button_interrupt {
                    return Err(FLANGE_INTERRUPT.into());
                }
                if actual.mode != 0 || !matches!(actual.state, 0 | 1 | 2) {
                    return Err("Arm stopped during loop playback".into());
                }
                return Ok(());
            }
            if feed.capture.is_some() {
                return Err("Recording in progress".into());
            }
            if waypoints.len() < 2 {
                return Err("Recorded track needs at least two waypoints".into());
            }
            if !speed_rad_s.is_finite()
                || !(MIN_JOINT_SPEED_RAD_S..=MAX_JOINT_SPEED_RAD_S).contains(speed_rad_s)
            {
                return Err("Joint speed must be between 1°/s and 180°/s".into());
            }
            if !accel_rad_s2.is_finite()
                || *accel_rad_s2 <= 0.0
                || *accel_rad_s2 > MAX_JOINT_ACCEL_RAD_S2
            {
                return Err("Joint acceleration must be > 0 and <= 10.0 rad/s²".into());
            }
            for &wp in waypoints {
                let wire_wp = wp.map(|v| (v as f32) as f64);
                if !valid_pose(wp) || !valid_pose(wire_wp) {
                    return Err("Track waypoint outside UF850 joint limits".into());
                }
            }
            Ok(())
        }
    }
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn socket(ip: IpAddr, port: u16) -> io::Result<TcpStream> {
    let stream = TcpStream::connect_timeout(&SocketAddr::new(ip, port), SOCKET_TIMEOUT)?;
    stream.set_read_timeout(Some(SOCKET_TIMEOUT))?;
    stream.set_write_timeout(Some(SOCKET_TIMEOUT))?;
    Ok(stream)
}

fn read_frame(reader: &mut impl Read, buf: &mut Vec<u8>) -> io::Result<()> {
    let mut header = [0; 4];
    reader.read_exact(&mut header)?;
    let size = u32::from_be_bytes(header) as usize;
    // Rich and real-time reports occupy <1 KiB today. Bound allocation from an untrusted endpoint.
    if !(4..=u16::MAX as usize).contains(&size) {
        return Err(invalid("Invalid report length"));
    }
    buf.resize(size, 0);
    buf[..4].copy_from_slice(&header);
    reader.read_exact(&mut buf[4..])
}

fn numbers<const N: usize>(frame: &[u8], offset: usize) -> io::Result<[f64; N]> {
    let data = frame.get(offset..offset + N * 4).ok_or_else(|| invalid("Incomplete measurement"))?;
    let mut values = [0.0; N];
    for (value, bytes) in values.iter_mut().zip(data.chunks_exact(4)) {
        *value = f32::from_le_bytes(bytes.try_into().unwrap()) as f64;
        if !value.is_finite() {
            return Err(invalid("Non-finite controller measurement"));
        }
    }
    Ok(values)
}

fn measured(frame: &[u8]) -> io::Result<Measured> {
    if frame.len() < 496 {
        return Err(invalid("Unsupported actual-position report format"));
    }
    Ok(Measured {
        time_us: u64::from_be_bytes(frame[4..12].try_into().unwrap()),
        joints: numbers(frame, 116)?,
        tcp_mm: numbers(frame, 472)?,
        mode: frame[12] >> 4,
        state: frame[12] & 0x0f,
    })
}

fn limits(mode: u8, tcp: f64, joint: f64) -> io::Result<SlowLimits> {
    if mode > 1 || !tcp.is_finite() || tcp <= 0.0 || !joint.is_finite() || joint <= 0.0 {
        return Err(invalid("Invalid reduced-mode limits; inspect UFACTORY Studio"));
    }
    Ok(SlowLimits { enabled: mode == 1, tcp_mm_s: tcp, joint_deg_s: joint.to_degrees() })
}

fn metadata(frame: &[u8]) -> io::Result<Metadata> {
    if frame.len() < 315 {
        return Err(invalid("Firmware omits the base frame or simulation status"));
    }
    // Vendor XArm.is_850 uses both fields; other six-axis models have different kinematics.
    if (frame[145], frame[146]) != (12, 6) {
        return Err(invalid("Controller is not a six-axis UFACTORY 850"));
    }
    if frame[314] != 0 {
        return Err(invalid("Controller is in simulation mode"));
    }
    if numbers::<6>(frame, 288)?.iter().any(|&n| n != 0.0) {
        return Err(invalid("Select the base coordinate system in UFACTORY Studio before teaching"));
    }
    let slow = if frame.len() >= 516 {
        let [tcp, joint] = numbers(frame, 508)?;
        limits(frame[495], tcp, joint).ok()
    } else {
        None
    };
    Ok(Metadata {
        mode: frame[4] >> 4,
        state: frame[4] & 0x0f,
        tcp_offset: numbers(frame, 91)?,
        payload: numbers(frame, 115)?,
        gravity: numbers(frame, 133)?,
        error: frame[89],
        warning: frame[90],
        slow,
    })
}

fn stream_reports(ip: IpAddr, port: u16, feed: &Mutex<Feed>) -> io::Result<()> {
    receive_reports(&mut socket(ip, port)?, port, feed)
}

fn receive_reports(stream: &mut impl Read, port: u16, feed: &Mutex<Feed>) -> io::Result<()> {
    let mut buf = Vec::new();
    let mut previous_timestamp = None;
    let mut clock: Option<(u64, Instant)> = None;
    let mut last_arrival: Option<Instant> = None;
    while feed.lock().unwrap().active() {
        read_frame(stream, &mut buf)?;
        let (now, capturing) = {
            let guard = feed.lock().unwrap();
            (guard.now(), guard.capture.is_some())
        };
        let max_gap = if capturing {
            if port == ACTUAL_PORT { ACTUAL_AGE } else { RICH_AGE }
        } else {
            STREAM_GAP_IDLE
        };
        if last_arrival.is_some_and(|last| now.duration_since(last) > max_gap) {
            return Err(invalid("Report gap; reconnect to acquire a fresh session"));
        }
        last_arrival = Some(now);
        if port == ACTUAL_PORT {
            let actual = measured(&buf)?;
            if previous_timestamp.is_some_and(|t| t >= actual.time_us) {
                return Err(invalid("Controller timestamp stalled or restarted"));
            }
            previous_timestamp = Some(actual.time_us);
            let (start_us, start) = *clock.get_or_insert((actual.time_us, now));
            let elapsed = Duration::from_micros(actual.time_us - start_us);
            let local = now.duration_since(start);
            if local.saturating_sub(elapsed) > ACTUAL_AGE {
                if capturing {
                    return Err(invalid("Measured position stream fell behind"));
                }
                // Re-anchor quietly outside recordings so normal crystal clock drift never drops live sessions.
                clock = Some((actual.time_us, now));
            } else if elapsed > local {
                // Re-anchor when the robot clock runs ahead or connection latency improves.
                clock = Some((actual.time_us, now));
            }
            let append = feed.lock().unwrap().on_measurement(now, actual);
            if let Some((samples, packet)) = append {
                let mut samples = samples.lock().unwrap();
                samples.try_reserve(1).map_err(|_| invalid("Insufficient memory for the next measured packet"))?;
                samples.push(packet);
            }
        } else {
            let rich = metadata(&buf)?;
            let mut feed = feed.lock().unwrap();
            feed.rich = Some((now, rich));
            feed.check_capture(now);
        }
    }
    Ok(())
}

fn parse_tgpio_mask(data: &[u8]) -> Option<u32> {
    match data.len() {
        4 => Some(u32::from_be_bytes([data[0], data[1], data[2], data[3]])),
        2 => Some(u32::from(u16::from_be_bytes([data[0], data[1]]))),
        _ => None,
    }
}

/// Servo fault codes of Joints 1..6 from the reg 106 servo report: `[status, code]` per servo.
fn parse_servo_errors(data: &[u8]) -> [u8; 6] {
    let mut codes = [0; 6];
    for (code, pair) in codes.iter_mut().zip(data.chunks_exact(2)) {
        *code = pair[1];
    }
    codes
}

struct FlangeButtonEdge {
    released_since: Option<Instant>,
    last_press: Option<Instant>,
    down: bool,
}

impl FlangeButtonEdge {
    fn new(now: Instant) -> Self {
        Self {
            released_since: Some(now),
            last_press: None,
            down: false,
        }
    }

    fn update(&mut self, now: Instant, pressed: bool) -> bool {
        if pressed {
            let was_armed = !self.down
                && self
                    .released_since
                    .is_some_and(|t| now.saturating_duration_since(t) >= TGPIO_RELEASE_MIN)
                && self
                    .last_press
                    .is_none_or(|t| now.saturating_duration_since(t) >= TGPIO_DEBOUNCE);
            self.down = true;
            self.released_since = None;
            if was_armed {
                self.last_press = Some(now);
                return true;
            }
            false
        } else {
            if self.down || self.released_since.is_none() {
                self.released_since = Some(now);
            }
            self.down = false;
            false
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HoldEdge {
    Pressed,
    Released,
}

/// Hold-to-move debounce: a press acts on its first sample, a release only once it has lasted
/// `TGPIO_HOLD_RELEASE`.
#[derive(Default)]
struct FlangeHold {
    held: bool,
    released_since: Option<Instant>,
}

impl FlangeHold {
    fn update(&mut self, now: Instant, pressed: bool) -> Option<HoldEdge> {
        if pressed {
            self.released_since = None;
            return (!std::mem::replace(&mut self.held, true)).then_some(HoldEdge::Pressed);
        }
        if !self.held {
            return None;
        }
        let since = *self.released_since.get_or_insert(now);
        if now.saturating_duration_since(since) < TGPIO_HOLD_RELEASE {
            return None;
        }
        *self = Self::default();
        Some(HoldEdge::Released)
    }
}

/// The poller's debounce state for the mode it was last reset for.
struct FlangeButton {
    mode: FlangeButtonMode,
    edge: FlangeButtonEdge,
    hold: FlangeHold,
}

impl FlangeButton {
    fn new(now: Instant, mode: FlangeButtonMode) -> Self {
        Self { mode, edge: FlangeButtonEdge::new(now), hold: FlangeHold::default() }
    }

    fn sample(&mut self, feed: &mut Feed, send: &mpsc::SyncSender<()>, now: Instant, pressed: bool) {
        if self.mode != feed.flange_mode {
            *self = Self::new(now, feed.flange_mode);
        }
        feed.flange_button_down = pressed;
        match self.mode {
            FlangeButtonMode::HoldToMove => match self.hold.update(now, pressed) {
                Some(HoldEdge::Pressed) => feed.press_to_move(send),
                Some(HoldEdge::Released) => feed.release_to_hold(send),
                None => {}
            },
            FlangeButtonMode::AbLoop => {
                if self.edge.update(now, pressed) {
                    feed.flange_presses = feed.flange_presses.saturating_add(1);
                }
            }
            FlangeButtonMode::Off => {}
        }
    }
}

/// Polls the flange button and, only while a joint servo error (11..=16) is active, reads that
/// error's servo fault codes (reg 106) on each new error and every `SERVO_DIAG_INTERVAL`.
fn poll_flange_button(ip: IpAddr, feed: &Mutex<Feed>, send: &mpsc::SyncSender<()>) {
    let mut stream: Option<TcpStream> = None;
    let mut counter: u16 = 0;
    let mut button = FlangeButton::new(Instant::now(), feed.lock().unwrap().flange_mode);
    let mut last_mask: Option<u32> = None;
    // The joint servo error whose codes were last requested, and when.
    let mut servo_read: Option<(u8, Instant)> = None;
    loop {
        let (polls_button, servo_error) = {
            let mut guard = feed.lock().unwrap();
            if !guard.active() {
                return;
            }
            let servo_error = guard.rich.map(|(_, r)| r.error).filter(|e| (11..=16).contains(e));
            if servo_error.is_none() {
                guard.servo_errors = [0; 6];
            }
            let polls_button = guard.flange_mode.polls_button();
            if !polls_button {
                guard.flange_button_down = false;
            }
            (polls_button, servo_error)
        };
        if servo_error.is_none() {
            servo_read = None;
        }
        let servo_due = servo_error.filter(|&e| {
            servo_read.is_none_or(|(prev, at)| prev != e || at.elapsed() >= SERVO_DIAG_INTERVAL)
        });
        if !polls_button {
            button = FlangeButton::new(Instant::now(), FlangeButtonMode::Off);
            if servo_error.is_none() {
                stream = None;
            }
            if servo_due.is_none() {
                std::thread::sleep(Duration::from_millis(120));
                continue;
            }
        }
        if stream.is_none() {
            match socket(ip, COMMAND_PORT) {
                Ok(s) => {
                    let _ = s.set_read_timeout(Some(Duration::from_millis(400)));
                    let _ = s.set_write_timeout(Some(Duration::from_millis(400)));
                    stream = Some(s);
                }
                Err(_) => {
                    std::thread::sleep(Duration::from_millis(400));
                    continue;
                }
            }
        }
        if let Some(error) = servo_due {
            let first = servo_read.is_none_or(|(prev, _)| prev != error);
            servo_read = Some((error, Instant::now()));
            counter = counter.wrapping_add(1).max(1);
            match exchange(stream.as_mut().unwrap(), counter, Request::ReadServoDebugMsg) {
                Ok((_, data)) => {
                    let codes = parse_servo_errors(&data);
                    let mut guard = feed.lock().unwrap();
                    if guard.servo_errors != codes {
                        eprintln!("[robot] Error {error}: reg 106 servo codes (Joints 1..6) {codes:?}");
                        guard.servo_errors = codes;
                    }
                }
                Err(e) => {
                    if first {
                        eprintln!("[robot] Error {error}: reg 106 servo report failed: {e}");
                    }
                    // `servo_read` already throttles the retry; reconnect for the button at once.
                    stream = None;
                    continue;
                }
            }
        }
        if !polls_button {
            std::thread::sleep(Duration::from_millis(120));
            continue;
        }
        counter = counter.wrapping_add(1).max(1);
        let res = exchange(stream.as_mut().unwrap(), counter, Request::ReadToolDigitalIn);
        match res {
            Ok((_, data)) => {
                if let Some(mask) = parse_tgpio_mask(&data) {
                    if last_mask != Some(mask) {
                        eprintln!(
                            "[robot] TGPIO 0x0A12 mask changed: {:?} -> {mask:#06x} (btn={})",
                            last_mask,
                            (mask & TGPIO_BUTTON_BIT) != 0
                        );
                        last_mask = Some(mask);
                    }
                    let pressed = (mask & TGPIO_BUTTON_BIT) != 0;
                    button.sample(&mut feed.lock().unwrap(), send, Instant::now(), pressed);
                }
                std::thread::sleep(TGPIO_POLL_INTERVAL);
            }
            Err(_) => {
                stream = None;
                std::thread::sleep(Duration::from_millis(300));
            }
        }
    }
}

// Command allowlist. No generic register or user-configurable payload goes through the UI.
#[derive(Clone, Copy, Debug)]
enum Request {
    ReadLimits,
    ReadToolDigitalIn,
    ReadServoDebugMsg,
    TcpLimit,
    JointLimit,
    EnableReduced,
    CleanErr,
    CleanWar,
    MotionEn(bool),
    SetMode(ControlMode),
    SetStateReady,
    Stop,
    MoveJoint {
        target: [f64; 6],
        speed_rad_s: f64,
        accel_rad_s2: f64,
    },
    MoveJointB {
        target: [f64; 6],
        speed_rad_s: f64,
        accel_rad_s2: f64,
        radius_mm: f64,
    },
}

impl Request {
    fn wire(&self) -> (u8, Vec<u8>) {
        match *self {
            Self::ReadLimits => (53, vec![]),
            Self::ReadToolDigitalIn => (128, vec![0x09, 0x0A, 0x12]),
            Self::ReadServoDebugMsg => (106, vec![]),
            Self::TcpLimit => (47, SLOW_TCP.to_le_bytes().to_vec()),
            Self::JointLimit => (48, SLOW_JOINT.to_le_bytes().to_vec()),
            Self::EnableReduced => (50, vec![1]),
            Self::CleanErr => (16, vec![]),
            Self::CleanWar => (17, vec![]),
            Self::MotionEn(enable) => (11, vec![8, u8::from(enable)]),
            Self::SetMode(mode) => (19, vec![mode as u8, 0]),
            Self::SetStateReady => (12, vec![0]),
            Self::Stop => (12, vec![4]),
            Self::MoveJoint { target, speed_rad_s, accel_rad_s2 } => {
                let mut payload = Vec::with_capacity(40);
                for q in target {
                    payload.extend_from_slice(&(q as f32).to_le_bytes());
                }
                payload.extend_from_slice(&0.0_f32.to_le_bytes());
                payload.extend_from_slice(&(speed_rad_s as f32).to_le_bytes());
                payload.extend_from_slice(&(accel_rad_s2 as f32).to_le_bytes());
                payload.extend_from_slice(&0.0_f32.to_le_bytes());
                (23, payload)
            }
            Self::MoveJointB { target, speed_rad_s, accel_rad_s2, radius_mm } => {
                let mut payload = Vec::with_capacity(40);
                for q in target {
                    payload.extend_from_slice(&(q as f32).to_le_bytes());
                }
                payload.extend_from_slice(&0.0_f32.to_le_bytes());
                payload.extend_from_slice(&(speed_rad_s as f32).to_le_bytes());
                payload.extend_from_slice(&(accel_rad_s2 as f32).to_le_bytes());
                payload.extend_from_slice(&(radius_mm as f32).to_le_bytes());
                (24, payload)
            }
        }
    }

    fn valid_len(&self, len: u16) -> bool {
        match self {
            Self::ReadLimits => len == 81,
            Self::ReadToolDigitalIn => len == 6 || len == 4,
            // Eight `[status, code]` pairs (Joints 1..6 and two more); at least the six joints.
            Self::ReadServoDebugMsg => len >= 14 && len % 2 == 0,
            Self::MoveJoint { .. } | Self::MoveJointB { .. } => len == 4 || len == 2,
            _ => len == 2,
        }
    }

    fn reject_mask(&self) -> u8 {
        match self {
            Self::CleanErr
            | Self::CleanWar
            | Self::MotionEn(false)
            | Self::Stop
            | Self::ReadToolDigitalIn
            | Self::ReadServoDebugMsg => 0x08,
            Self::MoveJoint { .. } | Self::MoveJointB { .. } => 0x78,
            Self::ReadLimits
            | Self::TcpLimit
            | Self::JointLimit
            | Self::EnableReduced
            | Self::MotionEn(true)
            | Self::SetMode(_)
            | Self::SetStateReady => 0x68,
        }
    }
}

fn describe_state_bits(bits: u8) -> String {
    let mut parts = Vec::new();
    if bits & 0x40 != 0 {
        parts.push("error");
    }
    if bits & 0x20 != 0 {
        parts.push("warning");
    }
    if bits & 0x10 != 0 {
        parts.push("not ready");
    }
    if bits & 0x08 != 0 {
        parts.push("invalid");
    }
    if parts.is_empty() {
        format!("0x{bits:02x}")
    } else {
        parts.join("/")
    }
}

fn exchange(stream: &mut (impl Read + Write), id: u16, request: Request) -> io::Result<(u8, Vec<u8>)> {
    let (reg, value) = request.wire();
    let mut bytes = Vec::with_capacity(7 + value.len());
    bytes.extend_from_slice(&id.to_be_bytes());
    bytes.extend_from_slice(&2u16.to_be_bytes());
    bytes.extend_from_slice(&(1 + value.len() as u16).to_be_bytes());
    bytes.push(reg);
    bytes.extend_from_slice(&value);
    stream.write_all(&bytes)?;
    let mut header = [0; 8];
    stream.read_exact(&mut header)?;
    let len = u16::from_be_bytes([header[4], header[5]]);
    let state_bits = header[7];
    if header[..4] != bytes[..4] || header[6] != reg || len < 2 || !request.valid_len(len) {
        return Err(invalid("Unexpected controller response frame"));
    }
    let bad = state_bits & request.reject_mask();
    if bad != 0 {
        return Err(invalid(format!(
            "Controller rejected reg {reg} ({})",
            describe_state_bits(bad)
        )));
    }
    let mut data = vec![0; (len - 2) as usize];
    stream.read_exact(&mut data)?;
    Ok((state_bits, data))
}

struct Settings {
    bytes: Vec<u8>,
    tcp: f32,
    joint: f32,
    enabled: bool,
}

impl Settings {
    fn parse(bytes: Vec<u8>) -> io::Result<Self> {
        if bytes.len() != 79 {
            return Err(invalid("Firmware omits reduced-mode safety settings"));
        }
        let [tcp, joint] = numbers(&bytes, 13)?;
        let enabled = limits(bytes[0], tcp, joint)?.enabled;
        Ok(Self { bytes, tcp: tcp as f32, joint: joint as f32, enabled })
    }

    fn same_boundaries(&self, other: &Self) -> bool {
        self.bytes[1..13] == other.bytes[1..13] && self.bytes[21..] == other.bytes[21..]
    }
}

fn submit_action(
    action: &Action,
    mut send: impl FnMut(Request) -> io::Result<(u8, Vec<u8>)>,
) -> io::Result<String> {
    match action {
        Action::Stop => {
            let (bits, _) = send(Request::Stop)?;
            let suffix = if bits & 0x60 != 0 {
                " (alarm/warning active)"
            } else {
                ""
            };
            Ok(format!("Controller acknowledged stop request{suffix}"))
        }
        Action::Disable => {
            send(Request::Stop)?;
            send(Request::MotionEn(false))?;
            Ok("Servos disabled".into())
        }
        Action::EnablePosition => {
            send(Request::CleanErr)?;
            send(Request::CleanWar)?;
            send(Request::MotionEn(true))?;
            send(Request::SetMode(ControlMode::Position))?;
            send(Request::SetStateReady)?;
            Ok("Position mode enabled (ready to move)".into())
        }
        Action::EnableManual => {
            send(Request::CleanErr)?;
            send(Request::CleanWar)?;
            send(Request::MotionEn(true))?;
            send(Request::SetMode(ControlMode::Manual))?;
            send(Request::SetStateReady)?;
            Ok("Manual hand-guiding mode enabled".into())
        }
        // `command` runs Free-drive's stop, retries, and mode wait itself.
        Action::ButtonFreeDrive => Err(invalid("Free-drive runs its own command sequence")),
        Action::HoldPosition => {
            send(Request::SetMode(ControlMode::Position))?;
            send(Request::SetStateReady)?;
            Ok("Position mode requested".into())
        }
        Action::TweenPoses { pos_a, pos_b, speed_rad_s, accel_rad_s2 } => {
            send(Request::MoveJoint {
                target: *pos_a,
                speed_rad_s: *speed_rad_s,
                accel_rad_s2: *accel_rad_s2,
            })?;
            send(Request::MoveJoint {
                target: *pos_b,
                speed_rad_s: *speed_rad_s,
                accel_rad_s2: *accel_rad_s2,
            })?;
            Ok("Tween A-B complete".into())
        }
        Action::MoveJoint { target, speed_rad_s, accel_rad_s2, .. } => {
            send(Request::MoveJoint {
                target: *target,
                speed_rad_s: *speed_rad_s,
                accel_rad_s2: *accel_rad_s2,
            })?;
            Ok(format!(
                "Joint move accepted at {:.0}°/s",
                speed_rad_s.to_degrees()
            ))
        }
        Action::MoveJointPath { waypoints, speed_rad_s, accel_rad_s2, .. }
        | Action::LoopJointPath { waypoints, speed_rad_s, accel_rad_s2 } => {
            for &wp in waypoints {
                send(Request::MoveJoint {
                    target: wp,
                    speed_rad_s: *speed_rad_s,
                    accel_rad_s2: *accel_rad_s2,
                })?;
            }
            Ok(format!(
                "Drawing path complete ({} waypoints at {:.0}°/s)",
                waypoints.len(),
                speed_rad_s.to_degrees()
            ))
        }
        Action::LowerLimits => {
            let before = Settings::parse(send(Request::ReadLimits)?.1)?;
            if before.tcp > SLOW_TCP {
                send(Request::TcpLimit)?;
            }
            if before.joint > SLOW_JOINT {
                send(Request::JointLimit)?;
            }
            // Verify stored limits before turning them on. If a controller only supplies partial
            // settings or clamps a value above our cap, leave activation to the operator in Studio.
            if before.tcp > SLOW_TCP || before.joint > SLOW_JOINT {
                let staged = Settings::parse(send(Request::ReadLimits)?.1)?;
                if staged.tcp > before.tcp.min(SLOW_TCP)
                    || staged.joint > before.joint.min(SLOW_JOINT)
                    || !before.same_boundaries(&staged)
                {
                    return Err(invalid("Controller did not stage both requested caps"));
                }
            }
            // Reassert ON even if already active after setting a cap, as required by UFACTORY.
            if !before.enabled || before.tcp > SLOW_TCP || before.joint > SLOW_JOINT {
                send(Request::EnableReduced)?;
            }
            let after = Settings::parse(send(Request::ReadLimits)?.1)?;
            if !after.enabled
                || after.tcp > before.tcp.min(SLOW_TCP)
                || after.joint > before.joint.min(SLOW_JOINT)
                || !before.same_boundaries(&after)
            {
                return Err(invalid("Limit readback differs from requested slow caps"));
            }
            Ok(format!(
                "Controller verified {:.1} mm/s and {:.2}°/s",
                after.tcp,
                after.joint.to_degrees()
            ))
        }
    }
}

/// One Free-drive attempt: clear alarms, let them settle, then enable Manual mode. A first
/// attempt whose clear still reports an error clears once more before going on.
fn free_drive_step(
    first_attempt: bool,
    mut send: impl FnMut(Request) -> io::Result<(u8, Vec<u8>)>,
    mut settle: impl FnMut(),
) -> io::Result<()> {
    let (bits, _) = send(Request::CleanErr)?;
    if first_attempt && bits & 0x40 != 0 {
        send(Request::CleanErr)?;
        settle();
    }
    send(Request::CleanWar)?;
    settle();
    send(Request::MotionEn(true))?;
    send(Request::SetMode(ControlMode::Manual))?;
    send(Request::SetStateReady)?;
    Ok(())
}

fn command(ip: IpAddr, feed: &Mutex<Feed>, action: &Action) -> Result<String, String> {
    eligible(&feed.lock().unwrap(), action, false)?;
    let mut stream = socket(ip, COMMAND_PORT).map_err(|e| e.to_string())?;
    let mut counter: u16 = 0;
    if let Action::MoveJointPath { waypoints, speed_rad_s, accel_rad_s2, auto_enable, .. } = action {
        if *auto_enable {
            let needs_enable = {
                let guard = feed.lock().unwrap();
                match guard.link() {
                    Link::Live(s) => !(s.error == 0 && s.warning == 0 && s.mode == 0 && matches!(s.state, 0 | 2) && matches!(s.rich_state, 0 | 2)),
                    _ => true,
                }
            };
            if needs_enable {
                feed.lock().unwrap().notice = "Switching to Position mode…".into();
                for req in [
                    Request::CleanErr,
                    Request::CleanWar,
                    Request::MotionEn(true),
                    Request::SetMode(ControlMode::Position),
                    Request::SetStateReady,
                ] {
                    if matches!(feed.lock().unwrap().pending, Some(Action::Stop)) {
                        return Err("Drawing superseded by stop request".into());
                    }
                    counter = counter.wrapping_add(1).max(1);
                    exchange(&mut stream, counter, req).map_err(|e| e.to_string())?;
                }
                let enable_wait = Instant::now();
                loop {
                    {
                        let guard = feed.lock().unwrap();
                        if matches!(guard.pending, Some(Action::Stop)) {
                            return Err("Drawing superseded by stop request".into());
                        }
                        if let Link::Live(s) = guard.link() {
                            if s.error == 0 && s.warning == 0 && s.mode == 0 && matches!(s.state, 0 | 2) && matches!(s.rich_state, 0 | 2) {
                                break;
                            }
                        }
                    }
                    if enable_wait.elapsed() > Duration::from_secs(3) {
                        return Err("Controller did not enter Position mode (check E-stop)".into());
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
            }
        }
        const LOOKAHEAD: usize = 3;
        let total = waypoints.len();
        for (idx, &wp) in waypoints.iter().enumerate() {
            if idx >= LOOKAHEAD {
                let anchor = waypoints[idx - LOOKAHEAD];
                let wait_start = Instant::now();
                loop {
                    {
                        let guard = feed.lock().unwrap();
                        eligible(&guard, action, true)?;
                        if let Link::Live(sample) = guard.link() {
                            let max_err = sample
                                .joints
                                .iter()
                                .zip(anchor.iter())
                                .map(|(&a, &b)| (a - b).abs())
                                .fold(0.0_f64, f64::max);
                            if max_err < 0.08 || sample.state == 2 {
                                break;
                            }
                        }
                    }
                    if wait_start.elapsed() > Duration::from_secs(30) {
                        return Err("Timed out waiting for waypoint progress".into());
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
            {
                let mut guard = feed.lock().unwrap();
                eligible(&guard, action, idx > 0)?;
                guard.notice = format!(
                    "Drawing {}/{} at {:.0}°/s…",
                    idx + 1,
                    total,
                    speed_rad_s.to_degrees()
                );
            }
            counter = counter.wrapping_add(1).max(1);
            exchange(
                &mut stream,
                counter,
                Request::MoveJoint {
                    target: wp,
                    speed_rad_s: *speed_rad_s,
                    accel_rad_s2: *accel_rad_s2,
                },
            )
            .map_err(|e| e.to_string())?;
        }
        return Ok(format!(
            "Drawing sent ({total} waypoints at {:.0}°/s)",
            speed_rad_s.to_degrees()
        ));
    }
    if let Action::LoopJointPath { waypoints, speed_rad_s, accel_rad_s2 } = action {
        // Ensure Position mode (mode 0, ready/idle) once after releasing the arm button.
        let needs_enable = {
            let guard = feed.lock().unwrap();
            match guard.fresh_reports() {
                Ok((a, r)) => !(r.error == 0 && r.warning == 0 && a.mode == 0 && r.mode == 0 && matches!(a.state, 0 | 2)),
                Err(_) => true,
            }
        };
        if needs_enable {
            feed.lock().unwrap().notice = "Preparing Position mode for loop playback…".into();
            for req in [
                Request::CleanErr,
                Request::CleanWar,
                Request::MotionEn(true),
                Request::SetMode(ControlMode::Position),
                Request::SetStateReady,
            ] {
                {
                    let guard = feed.lock().unwrap();
                    if matches!(guard.pending, Some(Action::Stop)) {
                        return Err("Loop stopped by operator".into());
                    }
                    if guard.actual.is_some_and(|(_, a)| a.mode == 2) {
                        return Ok("Arm button pressed — recording new track".into());
                    }
                }
                counter = counter.wrapping_add(1).max(1);
                exchange(&mut stream, counter, req).map_err(|e| e.to_string())?;
            }
            let wait_enable = Instant::now();
            loop {
                {
                    let guard = feed.lock().unwrap();
                    if matches!(guard.pending, Some(Action::Stop)) {
                        return Err("Loop stopped by operator".into());
                    }
                    if guard.actual.is_some_and(|(_, a)| a.mode == 2) {
                        return Ok("Arm button pressed — recording new track".into());
                    }
                    if let Ok((a, r)) = guard.fresh_reports() {
                        if r.error == 0 && r.warning == 0 && a.mode == 0 && matches!(a.state, 0 | 2) {
                            break;
                        }
                    }
                }
                if wait_enable.elapsed() > Duration::from_secs(3) {
                    return Err("Controller did not enter Position mode (check E-stop)".into());
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        }

        const LOOKAHEAD: usize = 3;
        const BLEND_RADIUS_MM: f64 = 25.0;
        let total = waypoints.len();
        let mut use_blend = true;
        let mut pass: usize = 0;

        loop {
            pass += 1;
            // Smoothly return to the start pose before each loop pass.
            let first = waypoints[0];
            let need_return = {
                let guard = feed.lock().unwrap();
                if let Err(e) = eligible(&guard, action, pass > 1) {
                    if guard.actual.is_some_and(|(_, a)| a.mode == 2) {
                        return Ok("Arm button pressed — recording new track".into());
                    }
                    return Err(e);
                }
                guard
                    .actual
                    .map(|(_, a)| {
                        a.joints
                            .iter()
                            .zip(first.iter())
                            .map(|(&x, &y)| (x - y).abs())
                            .fold(0.0_f64, f64::max)
                            > 0.02
                    })
                    .unwrap_or(true)
            };
            if need_return {
                feed.lock().unwrap().notice = format!(
                    "Loop pass {pass} · moving to start ({:.0}°/s)…",
                    speed_rad_s.to_degrees()
                );
                counter = counter.wrapping_add(1).max(1);
                exchange(
                    &mut stream,
                    counter,
                    Request::MoveJoint {
                        target: first,
                        speed_rad_s: *speed_rad_s,
                        accel_rad_s2: *accel_rad_s2,
                    },
                )
                .map_err(|e| e.to_string())?;
                let wait_start = Instant::now();
                loop {
                    {
                        let guard = feed.lock().unwrap();
                        if guard.actual.is_some_and(|(_, a)| a.mode == 2) {
                            return Ok("Arm button pressed — recording new track".into());
                        }
                        eligible(&guard, action, true)?;
                        if let Ok((a, _)) = guard.fresh_reports() {
                            let max_err = a
                                .joints
                                .iter()
                                .zip(first.iter())
                                .map(|(&x, &y)| (x - y).abs())
                                .fold(0.0_f64, f64::max);
                            if max_err < 0.04 || (wait_start.elapsed() > Duration::from_millis(250) && a.state == 2) {
                                break;
                            }
                        }
                    }
                    if wait_start.elapsed() > Duration::from_secs(30) {
                        return Err("Timed out moving to loop start".into());
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
            }

            // Stream the recorded path smoothly in a loop.
            for (idx, &wp) in waypoints.iter().skip(1).enumerate() {
                if idx >= LOOKAHEAD {
                    let anchor = waypoints[1 + idx - LOOKAHEAD];
                    let wait_start = Instant::now();
                    loop {
                        {
                            let guard = feed.lock().unwrap();
                            if guard.actual.is_some_and(|(_, a)| a.mode == 2) {
                                return Ok("Arm button pressed — recording new track".into());
                            }
                            eligible(&guard, action, true)?;
                            if let Ok((a, _)) = guard.fresh_reports() {
                                let max_err = a
                                    .joints
                                    .iter()
                                    .zip(anchor.iter())
                                    .map(|(&x, &y)| (x - y).abs())
                                    .fold(0.0_f64, f64::max);
                                if max_err < 0.08 || a.state == 2 {
                                    break;
                                }
                            }
                        }
                        if wait_start.elapsed() > Duration::from_secs(30) {
                            return Err("Timed out waiting for loop waypoint".into());
                        }
                        std::thread::sleep(Duration::from_millis(20));
                    }
                }
                {
                    let mut guard = feed.lock().unwrap();
                    if guard.actual.is_some_and(|(_, a)| a.mode == 2) {
                        return Ok("Arm button pressed — recording new track".into());
                    }
                    eligible(&guard, action, true)?;
                    guard.notice = format!(
                        "Looping track (pass {pass} · {}/{total} at {:.0}°/s) — hold arm button to re-record or STOP",
                        idx + 2,
                        speed_rad_s.to_degrees()
                    );
                }
                let is_last = idx + 2 >= total;
                counter = counter.wrapping_add(1).max(1);
                if use_blend && !is_last {
                    match exchange(
                        &mut stream,
                        counter,
                        Request::MoveJointB {
                            target: wp,
                            speed_rad_s: *speed_rad_s,
                            accel_rad_s2: *accel_rad_s2,
                            radius_mm: BLEND_RADIUS_MM,
                        },
                    ) {
                        Ok(_) => continue,
                        Err(e) if e.to_string().contains("invalid") => {
                            use_blend = false;
                            counter = counter.wrapping_add(1).max(1);
                        }
                        Err(e) => return Err(e.to_string()),
                    }
                }
                exchange(
                    &mut stream,
                    counter,
                    Request::MoveJoint {
                        target: wp,
                        speed_rad_s: *speed_rad_s,
                        accel_rad_s2: *accel_rad_s2,
                    },
                )
                .map_err(|e| e.to_string())?;
            }

            // Wait for the arm to finish reaching the final waypoint of this pass before repeating.
            let end_pose = *waypoints.last().unwrap();
            let wait_end = Instant::now();
            loop {
                {
                    let guard = feed.lock().unwrap();
                    if guard.actual.is_some_and(|(_, a)| a.mode == 2) {
                        return Ok("Arm button pressed — recording new track".into());
                    }
                    eligible(&guard, action, true)?;
                    if let Ok((a, _)) = guard.fresh_reports() {
                        let max_err = a
                            .joints
                            .iter()
                            .zip(end_pose.iter())
                            .map(|(&x, &y)| (x - y).abs())
                            .fold(0.0_f64, f64::max);
                        if max_err < 0.05 || (wait_end.elapsed() > Duration::from_millis(250) && a.state == 2) {
                            break;
                        }
                    }
                }
                if wait_end.elapsed() > Duration::from_secs(30) {
                    return Err("Timed out waiting for pass completion".into());
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
    if let Action::ButtonFreeDrive = action {
        let engaged = |feed: &Feed| -> String {
            if feed.flange_hold {
                "Free-drive ON — move arm by hand, release flange button to lock".into()
            } else {
                "Free-drive ON — move arm to Point A, then press flange button".into()
            }
        };
        // A stop or the button's release ends the attempt between requests.
        let superseded = |feed: &Feed| -> Option<Result<String, String>> {
            match feed.pending {
                Some(Action::Stop) => Some(Err("Free-drive stopped by operator".into())),
                Some(Action::HoldPosition) => {
                    Some(Ok("Flange button released before Free-drive engaged".into()))
                }
                _ => None,
            }
        };
        {
            let guard = feed.lock().unwrap();
            if let Ok((a, r)) = guard.fresh_reports() {
                if a.mode == 2 && r.error == 0 && r.warning == 0 && matches!(a.state, 0 | 2) {
                    return Ok(engaged(&guard));
                }
            }
        }
        let need_stop = feed
            .lock()
            .unwrap()
            .actual
            .is_some_and(|(_, a)| a.state == 1 || a.mode == 0);
        if need_stop {
            counter = counter.wrapping_add(1).max(1);
            let _ = exchange(&mut stream, counter, Request::Stop);
            let wait_stop = Instant::now();
            while wait_stop.elapsed() < Duration::from_millis(1200) {
                let stopped = feed
                    .lock()
                    .unwrap()
                    .actual
                    .is_some_and(|(_, a)| a.state != 1);
                if stopped {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            std::thread::sleep(Duration::from_millis(80));
        }
        let mut last_err = String::new();
        for attempt in 0..3 {
            if let Some(outcome) = superseded(&feed.lock().unwrap()) {
                return outcome;
            }
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(180));
            }
            let step = free_drive_step(
                attempt == 0,
                |request| {
                    counter = counter.wrapping_add(1).max(1);
                    exchange(&mut stream, counter, request)
                },
                || std::thread::sleep(FREE_DRIVE_SETTLE),
            );
            last_err = match step {
                Ok(()) => {
                    let wait_manual = Instant::now();
                    while wait_manual.elapsed() < MODE_SETTLE_WAIT {
                        {
                            let guard = feed.lock().unwrap();
                            if let Some(outcome) = superseded(&guard) {
                                return outcome;
                            }
                            if let Ok((a, r)) = guard.fresh_reports() {
                                if a.mode == 2 && r.error == 0 && matches!(a.state, 0 | 2) {
                                    return Ok(engaged(&guard));
                                }
                            }
                        }
                        std::thread::sleep(Duration::from_millis(25));
                    }
                    "Controller did not settle into Free-drive (mode 2)".into()
                }
                Err(e) => e.to_string(),
            };
        }
        return Err(format!("{last_err}; check E-stop or power-cycle the control box"));
    }
    if let Action::HoldPosition = action {
        let warning = {
            let guard = feed.lock().unwrap();
            let (a, r) = guard.fresh_reports().map_err(str::to_owned)?;
            if a.mode == 0 && r.error == 0 && matches!(a.state, 0 | 2) {
                return Ok("Position held".into());
            }
            if r.error != 0 {
                return Err(
                    "Arm not locked while the controller reports an error; check E-stop or power-cycle the control box"
                        .into(),
                );
            }
            r.warning != 0
        };
        if warning {
            counter = counter.wrapping_add(1).max(1);
            exchange(&mut stream, counter, Request::CleanWar).map_err(|e| e.to_string())?;
        }
        submit_action(action, |request| {
            eligible(&feed.lock().unwrap(), action, true).map_err(invalid)?;
            counter = counter.wrapping_add(1).max(1);
            exchange(&mut stream, counter, request)
        })
        .map_err(|e| e.to_string())?;
        let wait_position = Instant::now();
        while wait_position.elapsed() < MODE_SETTLE_WAIT {
            {
                let guard = feed.lock().unwrap();
                match guard.pending {
                    Some(Action::Stop) => return Err("Position hold superseded by stop request".into()),
                    Some(_) => return Ok("Position hold superseded by the next command".into()),
                    None => {}
                }
                if let Ok((a, _)) = guard.fresh_reports() {
                    if a.mode == 0 && matches!(a.state, 0 | 2) {
                        return Ok("Arm locked in Position mode".into());
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        return Err("Controller did not settle into Position mode (mode 0)".into());
    }
    if let Action::TweenPoses { pos_a, pos_b, speed_rad_s, accel_rad_s2 } = action {
        let needs_enable = {
            let guard = feed.lock().unwrap();
            match guard.fresh_reports() {
                Ok((a, r)) => !(r.error == 0 && r.warning == 0 && a.mode == 0 && r.mode == 0 && matches!(a.state, 0 | 2)),
                Err(_) => true,
            }
        };
        if needs_enable {
            feed.lock().unwrap().notice = "Switching to Position mode for A <-> B tween…".into();
            for req in [
                Request::CleanErr,
                Request::CleanWar,
                Request::MotionEn(true),
                Request::SetMode(ControlMode::Position),
                Request::SetStateReady,
            ] {
                {
                    let guard = feed.lock().unwrap();
                    if matches!(guard.pending, Some(Action::Stop)) {
                        return Err("Tween stopped by operator".into());
                    }
                    if guard.button_interrupt {
                        return Ok(FLANGE_INTERRUPT.into());
                    }
                }
                counter = counter.wrapping_add(1).max(1);
                exchange(&mut stream, counter, req).map_err(|e| e.to_string())?;
            }
            let wait_enable = Instant::now();
            loop {
                {
                    let guard = feed.lock().unwrap();
                    if matches!(guard.pending, Some(Action::Stop)) {
                        return Err("Tween stopped by operator".into());
                    }
                    if guard.button_interrupt {
                        return Ok(FLANGE_INTERRUPT.into());
                    }
                    if let Ok((a, r)) = guard.fresh_reports() {
                        if r.error == 0 && r.warning == 0 && a.mode == 0 && matches!(a.state, 0 | 2) {
                            break;
                        }
                    }
                }
                if wait_enable.elapsed() > Duration::from_secs(3) {
                    return Err("Controller did not enter Position mode (check E-stop)".into());
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        }

        let max_diff = |p: [f64; 6], q: [f64; 6]| -> f64 {
            p.iter()
                .zip(q.iter())
                .map(|(&x, &y)| (x - y).abs())
                .fold(0.0_f64, f64::max)
        };
        // Start by moving toward whichever pose is farther from the current live pose
        // (normally Position A right after capturing Position B).
        let mut to_a = {
            let guard = feed.lock().unwrap();
            guard
                .actual
                .map(|(_, a)| max_diff(a.joints, *pos_a) >= max_diff(a.joints, *pos_b))
                .unwrap_or(true)
        };
        let mut cycle: usize = 0;

        loop {
            let target = if to_a { *pos_a } else { *pos_b };
            let label = if to_a { "A" } else { "B" };
            if to_a {
                cycle += 1;
            }
            {
                let mut guard = feed.lock().unwrap();
                if guard.button_interrupt {
                    counter = counter.wrapping_add(1).max(1);
                    let _ = exchange(&mut stream, counter, Request::Stop);
                    return Ok(FLANGE_INTERRUPT.into());
                }
                eligible(&guard, action, true)?;
                guard.notice = format!(
                    "Tweening A <-> B (cycle {cycle} -> {label} at {:.0}°/s) — press flange button to re-teach or STOP",
                    speed_rad_s.to_degrees()
                );
            }
            counter = counter.wrapping_add(1).max(1);
            exchange(
                &mut stream,
                counter,
                Request::MoveJoint {
                    target,
                    speed_rad_s: *speed_rad_s,
                    accel_rad_s2: *accel_rad_s2,
                },
            )
            .map_err(|e| e.to_string())?;

            let wait_leg = Instant::now();
            loop {
                {
                    let guard = feed.lock().unwrap();
                    if matches!(guard.pending, Some(Action::Stop)) {
                        return Err("Tween stopped by operator".into());
                    }
                    if guard.button_interrupt {
                        drop(guard);
                        counter = counter.wrapping_add(1).max(1);
                        let _ = exchange(&mut stream, counter, Request::Stop);
                        return Ok(FLANGE_INTERRUPT.into());
                    }
                    eligible(&guard, action, true)?;
                    if let Ok((a, _)) = guard.fresh_reports() {
                        if max_diff(a.joints, target) < 0.04
                            || (wait_leg.elapsed() > Duration::from_millis(150) && a.state == 2)
                        {
                            break;
                        }
                    }
                }
                if wait_leg.elapsed() > Duration::from_secs(30) {
                    return Err("Timed out waiting for tween leg".into());
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            to_a = !to_a;
        }
    }
    submit_action(action, |request| {
        eligible(&feed.lock().unwrap(), action, counter > 0).map_err(invalid)?;
        counter = counter.wrapping_add(1).max(1);
        exchange(&mut stream, counter, request)
    })
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Test feeds use a fixed clock because first-call JIT compilation on a loaded box can outlast the 200 ms freshness window.
    fn rich_frame() -> Vec<u8> {
        let mut frame = vec![0; 574];
        frame[..4].copy_from_slice(&574u32.to_be_bytes());
        frame[145..147].copy_from_slice(&[12, 6]);
        frame[508..512].copy_from_slice(&10.0f32.to_le_bytes());
        frame[512..516].copy_from_slice(&SLOW_JOINT.to_le_bytes());
        frame
    }

    #[test]
    fn only_measured_pose_in_the_uf850_base_is_eligible() {
        let mut rich = rich_frame();
        let at = Instant::now();
        let mut rt = vec![0; 784];
        // Target deliberately differs from the measured encoder and TCP.
        rt[32..36].copy_from_slice(&0.7f32.to_le_bytes());
        rt[424..428].copy_from_slice(&999.0f32.to_le_bytes());
        rt[116..120].copy_from_slice(&0.25f32.to_le_bytes());
        rt[472..476].copy_from_slice(&120.0f32.to_le_bytes());
        let mut feed = Feed { clock: Some(at), actual: Some((at, measured(&rt).unwrap())), ..Default::default() };
        assert!(matches!(feed.link(), Link::Connecting));
        feed.rich = Some((at, metadata(&rich).unwrap()));
        feed.servo_errors[0] = 39;
        let Link::Live(sample) = feed.link() else { panic!("valid pose") };
        assert_eq!(sample.joints[0], 0.25);
        assert_eq!(sample.tcp_mm[0], 120.0);
        assert_eq!(sample.servo_errors, [39, 0, 0, 0, 0, 0]);
        feed.actual.as_mut().unwrap().0 -= Duration::from_secs(1);
        assert!(matches!(feed.link(), Link::Fault(_)));
        assert!(eligible(&feed, &Action::LowerLimits, false).is_err());
        rt[116..120].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(measured(&rt).is_err());
        rich[145] = 9;
        assert!(metadata(&rich).is_err()); // Lite6 has six axes too
        rich[145] = 12;
        rich[314] = 1;
        assert!(metadata(&rich).is_err());
        rich[314] = 0;
        rich[288..292].copy_from_slice(&100.0f32.to_le_bytes());
        assert!(metadata(&rich).is_err());
        assert!(metadata(&rich[..146]).is_err());
    }

    #[test]
    fn stop_supersedes_pending_configuration_and_disconnect_invalidates_it() {
        let at = Instant::now();
        let mut rt = vec![0; 784];
        rt[12] = 2;
        let feed = Arc::new(Mutex::new(Feed {
            clock: Some(at),
            actual: Some((at, measured(&rt).unwrap())), rich: Some((at, metadata(&rich_frame()).unwrap())),
            ..Default::default()
        }));
        let (send, receive) = mpsc::sync_channel(1);
        let mut app = Controller { session: Some((feed.clone(), send)), detached: None, flange_mode: FlangeButtonMode::HoldToMove };
        app.apply_slow_limits().unwrap();
        app.request_stop().unwrap();
        assert!(matches!(feed.lock().unwrap().pending, Some(Action::Stop)));
        assert!(app.apply_slow_limits().is_err());
        receive.try_recv().unwrap(); // one wake is enough for the latest, higher-priority stop
        feed.lock().unwrap().pending = None;
        feed.lock().unwrap().actual.as_mut().unwrap().1.state = 1;
        assert!(app.apply_slow_limits().is_err());
        assert!(app.request_stop().is_ok());
        app.disconnect();
        assert!(eligible(&feed.lock().unwrap(), &Action::Stop, false).is_err());
        assert!(matches!(app.status(), Link::Disconnected));
    }

    fn actual_frame(time_us: u64, angle: f32) -> Vec<u8> {
        let mut f = vec![0; 784];
        f[..4].copy_from_slice(&784u32.to_be_bytes());
        f[4..12].copy_from_slice(&time_us.to_be_bytes());
        f[12] = 0x21; // hand guiding in motion
        f[116..120].copy_from_slice(&angle.to_le_bytes());
        f[472..476].copy_from_slice(&(100.0 + angle).to_le_bytes());
        f
    }

    fn teaching_session() -> (Controller, Arc<Mutex<Feed>>, mpsc::Receiver<()>) {
        let now = Instant::now();
        let mut rich = rich_frame();
        rich[4] = 0x22;
        rich[91..95].copy_from_slice(&25.0f32.to_le_bytes());
        rich[141..145].copy_from_slice(&(-1.0f32).to_le_bytes()); // base gravity -Z
        let feed = Arc::new(Mutex::new(Feed {
            clock: Some(now),
            actual: Some((now, measured(&actual_frame(12_000, 0.)).unwrap())),
            rich: Some((now, metadata(&rich).unwrap())),
            ..Default::default()
        }));
        let (tx, rx) = mpsc::sync_channel(1);
        (Controller { session: Some((feed.clone(), tx)), detached: None, flange_mode: FlangeButtonMode::HoldToMove }, feed, rx)
    }

    #[test]
    fn hand_guiding_records_each_wire_packet_and_preserves_it_after_disconnect() {
        let (mut app, feed, commands) = teaching_session();
        app.start_capture().unwrap();
        assert!(app.start_capture().is_err());
        let mut frames = Vec::new();
        for i in 1..=4 {
            frames.extend(actual_frame(12_000 + 4_000*i, 0.25*i as f32));
        }
        // Four TCP packets reach the actual-report reader between two UI calls.
        assert_eq!(receive_reports(&mut frames.as_slice(), ACTUAL_PORT, &feed).unwrap_err().kind(),
                   io::ErrorKind::UnexpectedEof);
        assert_eq!(app.capture_status(), Some((4, 12_000)));
        assert!(app.take_completed_capture().is_none());
        app.disconnect();
        let data = app.take_completed_capture().unwrap();
        assert!(data.reason.contains("disconnected"));
        assert_eq!(data.tool_offset[0], 25.);
        for (i, frame) in data.samples.iter().enumerate() {
            assert_eq!(frame.time_us, 4000 * i as u64);
            assert_eq!(frame.joints[0], 0.25 * (i+1) as f64);
            assert_eq!(frame.tcp_mm[0], 100. + frame.joints[0]);
        }
        assert!(commands.try_recv().is_err()); // no stop, resume, or movement was queued
        assert!(app.take_completed_capture().is_none());
    }

    #[test]
    fn capture_closes_at_the_first_gap_and_keeps_its_prefix_until_collected() {
        let (mut app, feed, _) = teaching_session();
        app.start_capture().unwrap();
        let t = 16_000 + MAX_SAMPLE_GAP_US + 1;
        let packets = [actual_frame(16_000, 0.1), actual_frame(t, 0.2), actual_frame(t+4000, 0.3)].concat();
        let _ = receive_reports(&mut packets.as_slice(), ACTUAL_PORT, &feed);
        assert_eq!(app.capture_status(), None);
        assert!(app.start_capture().is_err()); // completed output cannot be overwritten
        let data = app.take_completed_capture().unwrap();
        assert!(data.reason.contains("Gap"));
        assert_eq!(data.samples.len(), 1);
        assert_eq!(data.samples[0].time_us, 0);
        app.start_capture().unwrap();
        app.stop_capture();
        assert!(app.take_completed_capture().unwrap().samples.is_empty());
    }

    #[test]
    fn changed_setup_alarms_stale_reports_and_invalid_joints_end_the_recording() {
        for (which, reason) in [
            (0, "Tool offset"), (1, "Mounting"), (2, "payload"), (3, "alarm"),
            (4, "stale"), (5, "joint"), (6, "Manual"), (7, "state"), (8, "Port"),
        ] {
            let (mut app, shared, _) = teaching_session();
            app.start_capture().unwrap();
            let _ = receive_reports(&mut actual_frame(16_000, 0.1).as_slice(), ACTUAL_PORT, &shared);
            let mut feed = shared.lock().unwrap();
            let (at, rich) = feed.rich.as_mut().unwrap();
            match which {
                0 => rich.tcp_offset[0] += 1.,
                1 => rich.gravity[2] = 1.,
                2 => rich.payload[0] = 1.,
                3 => rich.warning = 20,
                4 => *at -= Duration::from_secs(1),
                5 => feed.actual.as_mut().unwrap().1.joints[2] = 9.0,
                6 => rich.mode = 1,
                7 => rich.state = 4,
                _ => feed.report_fault("Port closed".into()),
            }
            drop(feed);
            assert_eq!(app.capture_status(), None);
            let data = app.take_completed_capture().unwrap();
            assert!(data.reason.contains(reason), "{}", data.reason);
            assert_eq!(data.samples.len(), 1);
            assert!(app.capture_status().is_none());
            // An explicit new take may use a newly configured tool, payload or mounting.
            assert_eq!(app.start_capture().is_ok(), which < 3);
        }
    }

    #[test]
    fn stopping_during_a_pending_append_waits_for_the_last_accepted_packet() {
        let (mut app, feed, _) = teaching_session();
        app.start_capture().unwrap();
        let (buffer, packet) = {
            let mut feed = feed.lock().unwrap();
            let now = feed.now();
            feed.on_measurement(now, measured(&actual_frame(16_000, 0.4)).unwrap()).unwrap()
        };
        app.disconnect();
        assert!(app.take_completed_capture().is_none());
        buffer.lock().unwrap().push(packet);
        drop(buffer);
        assert_eq!(app.take_completed_capture().unwrap().samples.len(), 1);
    }

    #[test]
    fn partial_reports_and_bad_length_are_rejected() {
        let frame = rich_frame();
        let mut data = Vec::new();
        read_frame(&mut &frame[..], &mut data).unwrap();
        assert_eq!(data, frame);
        assert!(read_frame(&mut &frame[..99], &mut data).is_err());
        assert!(read_frame(&mut &[255, 255, 255, 255][..], &mut data).is_err());
    }

    #[test]
    fn passive_loopback_session_reads_both_streams_without_writing() {
        use std::net::{Shutdown, TcpListener};

        // Keep both endpoints on ephemeral loopback ports; a test cannot reach lab hardware.
        let feed = Mutex::new(Feed { clock: Some(Instant::now()), ..Default::default() });
        let mut rt = vec![0; 784];
        rt[..4].copy_from_slice(&784u32.to_be_bytes());
        rt[4..12].copy_from_slice(&1000u64.to_be_bytes());
        rt[12] = 0x22;
        rt[116..120].copy_from_slice(&0.5f32.to_le_bytes());
        rt[472..476].copy_from_slice(&72.0f32.to_le_bytes());
        let mut rich = rich_frame();
        rich[4] = 0x22;
        for (port, frame) in [(RICH_PORT, rich), (ACTUAL_PORT, rt)] {
            let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let mut receiver = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (mut controller, _) = listener.accept().unwrap();
            controller.write_all(&frame).unwrap();
            controller.shutdown(Shutdown::Write).unwrap();
            assert_eq!(receive_reports(&mut receiver, port, &feed).unwrap_err().kind(),
                       io::ErrorKind::UnexpectedEof);
            drop(receiver);
            let mut sent_by_app = Vec::new();
            controller.read_to_end(&mut sent_by_app).unwrap();
            assert!(sent_by_app.is_empty());
        }
        let Link::Live(s) = feed.lock().unwrap().link() else { panic!("two fresh streams required") };
        assert_eq!((s.joints[0], s.tcp_mm[0], s.mode, s.state), (0.5, 72., 2, 2));
    }

    // Local register-level test controller. It can acknowledge while ignoring a setting,
    // as a mismatched firmware might; the client must detect this before enabling limits.
    fn emulated(tcp: f32, joint: f32, apply: bool) -> (io::Result<String>, Vec<u8>, Vec<u8>) {
        let mut settings = vec![0u8; 79];
        settings[13..17].copy_from_slice(&tcp.to_le_bytes());
        settings[17..21].copy_from_slice(&joint.to_le_bytes());
        settings[77] = 1;
        let mut registers = Vec::new();
        let result = submit_action(&Action::LowerLimits, |request| {
            let (register, data) = request.wire();
            registers.push(register);
            match register {
                53 => return Ok((0x10, settings.clone())),
                47 if apply => settings[13..17].copy_from_slice(&data),
                48 if apply => settings[17..21].copy_from_slice(&data),
                50 => settings[0] = data[0],
                _ => (),
            }
            Ok((0x10, Vec::new()))
        });
        (result, registers, settings)
    }

    #[test]
    fn lowering_skips_stricter_values_preserves_fence_and_reads_back_activation() {
        let (result, registers, settings) = emulated(1.0, 0.8, true);
        assert!(result.is_ok());
        assert_eq!(registers, [53, 48, 53, 50, 53]);
        assert_eq!(numbers::<1>(&settings, 13).unwrap(), [1.0]);
        assert_eq!(settings[77], 1);
        let (result, registers, _) = emulated(3.0, 0.02, true);
        assert!(result.is_ok());
        assert_eq!(registers, [53, 50, 53]);
        let (result, registers, _) = emulated(500.0, 0.02, false);
        assert!(result.is_err());
        assert_eq!(registers, [53, 47, 53]);
        let (result, registers, _) = emulated(0.0, 0.2, true);
        assert!(result.is_err());
        assert_eq!(registers, [53]);
    }

    struct Wire {
        rx: io::Cursor<Vec<u8>>,
        tx: Vec<u8>,
    }
    impl Read for Wire {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            self.rx.read(out)
        }
    }
    impl Write for Wire {
        fn write(&mut self, src: &[u8]) -> io::Result<usize> {
            self.tx.write(src)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn stop_request_and_response_are_bound_to_the_same_transaction() {
        let ack = vec![0, 1, 0, 2, 0, 2, 12, 0x10];
        let mut wire = Wire { rx: io::Cursor::new(ack.clone()), tx: Vec::new() };
        assert!(exchange(&mut wire, 1, Request::Stop).unwrap().1.is_empty());
        assert_eq!(wire.tx, [0, 1, 0, 2, 0, 2, 12, 4]);
        for (field, value) in [(1, 2), (3, 0), (5, 4), (6, 13), (7, 0x08)] {
            let mut bad = ack.clone();
            bad[field] = value;
            wire.rx = io::Cursor::new(bad);
            assert!(exchange(&mut wire, 1, Request::Stop).is_err());
        }
    }

    #[test]
    fn wire_encodings_match_ufactory_private_modbus_spec() {
        let send_frame = |req: Request, rx: Vec<u8>| -> Vec<u8> {
            let mut wire = Wire { rx: io::Cursor::new(rx), tx: Vec::new() };
            exchange(&mut wire, 1, req).unwrap();
            wire.tx
        };
        assert_eq!(send_frame(Request::CleanErr, vec![0, 1, 0, 2, 0, 2, 16, 0x10]), [0, 1, 0, 2, 0, 1, 16]);
        assert_eq!(send_frame(Request::CleanWar, vec![0, 1, 0, 2, 0, 2, 17, 0x10]), [0, 1, 0, 2, 0, 1, 17]);
        assert_eq!(send_frame(Request::MotionEn(true), vec![0, 1, 0, 2, 0, 2, 11, 0x10]), [0, 1, 0, 2, 0, 3, 11, 8, 1]);
        assert_eq!(send_frame(Request::MotionEn(false), vec![0, 1, 0, 2, 0, 2, 11, 0x10]), [0, 1, 0, 2, 0, 3, 11, 8, 0]);
        assert_eq!(send_frame(Request::SetMode(ControlMode::Position), vec![0, 1, 0, 2, 0, 2, 19, 0x10]), [0, 1, 0, 2, 0, 3, 19, 0, 0]);
        assert_eq!(send_frame(Request::SetMode(ControlMode::Manual), vec![0, 1, 0, 2, 0, 2, 19, 0x10]), [0, 1, 0, 2, 0, 3, 19, 2, 0]);
        assert_eq!(send_frame(Request::SetStateReady, vec![0, 1, 0, 2, 0, 2, 12, 0x00]), [0, 1, 0, 2, 0, 2, 12, 0]);
        assert_eq!(send_frame(Request::Stop, vec![0, 1, 0, 2, 0, 2, 12, 0x10]), [0, 1, 0, 2, 0, 2, 12, 4]);

        let target = [0.5, -0.25, -1.0, 0.1, 0.2, -0.3];
        let speed = 10.0_f64.to_radians();
        let accel = 1.0_f64;
        let frame = send_frame(
            Request::MoveJoint { target, speed_rad_s: speed, accel_rad_s2: accel },
            vec![0, 1, 0, 2, 0, 4, 23, 0x00, 0, 1],
        );
        assert_eq!(frame.len(), 47);
        assert_eq!(&frame[..7], [0, 1, 0, 2, 0, 41, 23]);
        let floats: Vec<f32> = frame[7..].chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect();
        assert_eq!(floats.len(), 10);
        for i in 0..6 {
            assert_eq!(floats[i], target[i] as f32);
        }
        assert_eq!(floats[6], 0.0);
        assert_eq!(floats[7], speed as f32);
        assert_eq!(floats[8], accel as f32);
        assert_eq!(floats[9], 0.0);
    }

    #[test]
    fn exchange_validates_state_bits_and_lengths_per_request() {
        let move_req = Request::MoveJoint {
            target: [0.1, 0.0, -0.5, 0.0, 0.0, 0.0],
            speed_rad_s: 0.2,
            accel_rad_s2: 1.0,
        };
        let mut wire = Wire { rx: io::Cursor::new(vec![0, 1, 0, 2, 0, 4, 23, 0x00, 0, 1]), tx: Vec::new() };
        assert_eq!(exchange(&mut wire, 1, move_req).unwrap().1, [0, 1]);
        wire.rx = io::Cursor::new(vec![0, 1, 0, 2, 0, 2, 23, 0x00]);
        assert!(exchange(&mut wire, 1, move_req).unwrap().1.is_empty());
        wire.rx = io::Cursor::new(vec![0, 1, 0, 2, 0, 3, 23, 0x00, 0]);
        assert!(exchange(&mut wire, 1, move_req).is_err());
        for bad in [0x40, 0x20, 0x10, 0x08] {
            wire.rx = io::Cursor::new(vec![0, 1, 0, 2, 0, 4, 23, bad, 0, 1]);
            assert!(exchange(&mut wire, 1, move_req).is_err());
        }
        for (req, reg) in [
            (Request::Stop, 12),
            (Request::CleanErr, 16),
            (Request::CleanWar, 17),
            (Request::MotionEn(false), 11),
        ] {
            for ok in [0x40, 0x20, 0x10, 0x00] {
                wire.rx = io::Cursor::new(vec![0, 1, 0, 2, 0, 2, reg, ok]);
                assert!(exchange(&mut wire, 1, req).is_ok());
            }
            wire.rx = io::Cursor::new(vec![0, 1, 0, 2, 0, 2, reg, 0x08]);
            assert!(exchange(&mut wire, 1, req).is_err());
        }
        for (req, reg) in [
            (Request::MotionEn(true), 11),
            (Request::SetMode(ControlMode::Position), 19),
            (Request::SetStateReady, 12),
        ] {
            wire.rx = io::Cursor::new(vec![0, 1, 0, 2, 0, 2, reg, 0x10]);
            assert!(exchange(&mut wire, 1, req).is_ok());
            for bad in [0x40, 0x20, 0x08] {
                wire.rx = io::Cursor::new(vec![0, 1, 0, 2, 0, 2, reg, bad]);
                assert!(exchange(&mut wire, 1, req).is_err());
            }
        }
    }

    #[test]
    fn enable_manual_and_disable_sequences_issue_exact_register_order() {
        let run = |action: Action, fail_reg: Option<u8>| -> (io::Result<String>, Vec<(u8, Vec<u8>)>) {
            let mut log = Vec::new();
            let res = submit_action(&action, |req| {
                let (reg, data) = req.wire();
                log.push((reg, data));
                if fail_reg == Some(reg) {
                    return Err(invalid("hardware alarm"));
                }
                Ok((0x00, Vec::new()))
            });
            (res, log)
        };
        let (res, log) = run(Action::EnablePosition, None);
        assert!(res.is_ok());
        assert_eq!(log, vec![
            (16, vec![]), (17, vec![]), (11, vec![8, 1]), (19, vec![0, 0]), (12, vec![0]),
        ]);
        let (res, log) = run(Action::EnableManual, None);
        assert!(res.is_ok());
        assert_eq!(log, vec![
            (16, vec![]), (17, vec![]), (11, vec![8, 1]), (19, vec![2, 0]), (12, vec![0]),
        ]);
        let (res, log) = run(Action::Disable, None);
        assert!(res.is_ok());
        assert_eq!(log, vec![(12, vec![4]), (11, vec![8, 0])]);
        let (res, log) = run(Action::EnablePosition, Some(11));
        assert!(res.is_err());
        assert_eq!(log, vec![(16, vec![]), (17, vec![]), (11, vec![8, 1])]);
        // Free-drive has its own sequence in `command`; this path sends nothing.
        let (res, log) = run(Action::ButtonFreeDrive, None);
        assert!(res.is_err());
        assert!(log.is_empty());
    }

    fn position_ready_feed(at: Instant) -> Feed {
        let mut rt = vec![0; 784];
        rt[12] = 0x02; // mode 0 (Position), state 2 (Idle)
        let mut rich = rich_frame();
        rich[4] = 0x02;
        Feed {
            clock: Some(at),
            actual: Some((at, measured(&rt).unwrap())),
            rich: Some((at, metadata(&rich).unwrap())),
            ..Default::default()
        }
    }

    #[test]
    fn move_joint_rejects_unsafe_state_limits_speed_drift_and_rapid_stacking() {
        let at = Instant::now();
        let origin = [0.0; 6];
        let target = [0.05, 0.0, 0.0, 0.0, 0.0, 0.0];
        let ok_move = Action::MoveJoint { origin, target, speed_rad_s: 0.2, accel_rad_s2: 1.0 };

        let mut feed = position_ready_feed(at);
        assert!(eligible(&feed, &ok_move, false).is_ok());

        feed.rich.as_mut().unwrap().1.error = 1;
        assert!(eligible(&feed, &ok_move, false).is_err());
        feed.rich.as_mut().unwrap().1.error = 0;

        feed.rich.as_mut().unwrap().1.warning = 1;
        assert!(eligible(&feed, &ok_move, false).is_err());
        feed.rich.as_mut().unwrap().1.warning = 0;

        feed.actual.as_mut().unwrap().1.mode = 2;
        feed.rich.as_mut().unwrap().1.mode = 2;
        assert!(eligible(&feed, &ok_move, false).is_err());
        feed.actual.as_mut().unwrap().1.mode = 0;
        feed.rich.as_mut().unwrap().1.mode = 0;

        for bad_state in [1, 3, 4, 5] {
            feed.actual.as_mut().unwrap().1.state = bad_state;
            assert!(eligible(&feed, &ok_move, false).is_err());
        }
        feed.actual.as_mut().unwrap().1.state = 2;
        feed.rich.as_mut().unwrap().1.state = 4;
        assert!(eligible(&feed, &ok_move, false).is_err());
        feed.rich.as_mut().unwrap().1.state = 2;

        // Invalid targets / speeds / accels / drift
        for bad in [
            Action::MoveJoint { origin, target: [f64::NAN, 0., 0., 0., 0., 0.], speed_rad_s: 0.2, accel_rad_s2: 1.0 },
            Action::MoveJoint { origin, target: [0., 0., 1.0, 0., 0., 0.], speed_rad_s: 0.2, accel_rad_s2: 1.0 },
            Action::MoveJoint { origin, target, speed_rad_s: 185.0_f64.to_radians(), accel_rad_s2: 1.0 },
            Action::MoveJoint { origin, target, speed_rad_s: 0.0, accel_rad_s2: 1.0 },
            Action::MoveJoint { origin, target, speed_rad_s: 0.2, accel_rad_s2: 10.5 },
            Action::MoveJoint { origin: [0.01, 0., 0., 0., 0., 0.], target, speed_rad_s: 0.2, accel_rad_s2: 1.0 },
            Action::MoveJoint { origin, target: origin, speed_rad_s: 0.2, accel_rad_s2: 1.0 },
        ] {
            assert!(eligible(&feed, &bad, false).is_err());
        }

        // MOVE_SETTLE cooldown
        feed.last_move_sent = Some(at);
        assert!(eligible(&feed, &ok_move, false).is_err());
        feed.clock = Some(at + Duration::from_millis(251));
        feed.actual.as_mut().unwrap().0 = feed.clock.unwrap();
        feed.rich.as_mut().unwrap().0 = feed.clock.unwrap();
        assert!(eligible(&feed, &ok_move, false).is_ok());
    }

    #[test]
    fn stop_preempts_in_flight_enable_and_works_during_mode_transition() {
        let at = Instant::now();
        let mut feed = position_ready_feed(at);
        // Simulate mode transition lag: actual switched to mode 0 while rich still says mode 2
        feed.rich.as_mut().unwrap().1.mode = 2;
        assert!(matches!(feed.link(), Link::Connecting));
        assert!(eligible(&feed, &Action::EnablePosition, true).is_ok());
        assert!(eligible(&feed, &Action::Stop, false).is_ok());
        assert!(eligible(&feed, &Action::MoveJoint {
            origin: [0.0; 6],
            target: [0.05, 0., 0., 0., 0., 0.],
            speed_rad_s: 0.2,
            accel_rad_s2: 1.0,
        }, false).is_err());

        // Restore matching mode and verify Stop preempts in-flight EnablePosition and pending MoveJoint
        feed.rich.as_mut().unwrap().1.mode = 0;
        let shared = Arc::new(Mutex::new(feed));
        let (tx, _rx) = mpsc::sync_channel(1);
        let ctrl = Controller { session: Some((shared.clone(), tx)), detached: None, flange_mode: FlangeButtonMode::HoldToMove };
        shared.lock().unwrap().in_flight = Some(Action::EnablePosition);
        assert!(ctrl.move_joint([0.0; 6], [0.05, 0., 0., 0., 0., 0.], 0.2, 1.0).is_err());
        ctrl.request_stop().unwrap();
        assert!(matches!(shared.lock().unwrap().pending, Some(Action::Stop)));
        assert!(eligible(&shared.lock().unwrap(), &Action::EnablePosition, true).is_err());
    }

    #[test]
    fn move_joint_path_allows_in_flight_moving_state_and_aborts_on_stop() {
        let at = Instant::now();
        let mut feed = position_ready_feed(at);
        let path = Action::MoveJointPath {
            origin: [0.0; 6],
            waypoints: vec![[0.05, 0., 0., 0., 0., 0.], [0.10, 0., 0., 0., 0., 0.]],
            speed_rad_s: 0.5,
            accel_rad_s2: 2.0,
            auto_enable: false,
        };
        assert!(eligible(&feed, &path, false).is_ok());
        // With auto_enable = true, starting straight from Manual mode (mode 2) is allowed
        let path_auto = Action::MoveJointPath {
            origin: [0.0; 6],
            waypoints: vec![[0.05, 0., 0., 0., 0., 0.]],
            speed_rad_s: 0.5,
            accel_rad_s2: 2.0,
            auto_enable: true,
        };
        feed.actual.as_mut().unwrap().1.mode = 2;
        feed.rich.as_mut().unwrap().1.mode = 2;
        assert!(eligible(&feed, &path, false).is_err());
        assert!(eligible(&feed, &path_auto, false).is_ok());
        feed.actual.as_mut().unwrap().1.mode = 0;
        feed.rich.as_mut().unwrap().1.mode = 0;
        // While moving (state 1), initial start is refused but in-flight next waypoint is allowed
        feed.actual.as_mut().unwrap().1.state = 1;
        assert!(eligible(&feed, &path, false).is_err());
        assert!(eligible(&feed, &path, true).is_ok());
        // Stop immediately aborts in-flight streaming
        feed.pending = Some(Action::Stop);
        assert!(eligible(&feed, &path, true).is_err());
    }

    #[test]
    fn button_press_records_at_250hz_and_release_marks_auto_loop() {
        let now = Instant::now();
        let mut rich = rich_frame();
        rich[4] = 0x02; // Position mode idle before button press
        let feed = Arc::new(Mutex::new(Feed {
            clock: Some(now),
            rich: Some((now, metadata(&rich).unwrap())),
            flange_mode: FlangeButtonMode::AbLoop,
            ..Default::default()
        }));
        let (tx, _rx) = mpsc::sync_channel(1);
        let mut app = Controller {
            session: Some((feed.clone(), tx)),
            detached: None,
            flange_mode: FlangeButtonMode::AbLoop,
        };
        let make_frame = |time_us: u64, mode_state: u8, angle: f32| {
            let mut f = vec![0; 784];
            f[..4].copy_from_slice(&784u32.to_be_bytes());
            f[4..12].copy_from_slice(&time_us.to_be_bytes());
            f[12] = mode_state;
            f[116..120].copy_from_slice(&angle.to_le_bytes());
            f
        };
        // First packet in Position mode establishes baseline (does not capture).
        let mut packets = Vec::new();
        packets.extend(make_frame(10_000, 0x02, 0.0));
        // Physical button pressed -> mode switches to 2 even before 5 Hz rich report updates.
        for i in 1..=12u64 {
            packets.extend(make_frame(10_000 + 4_000 * i, 0x21, 0.05 * i as f32));
        }
        // Physical button released -> mode returns to 0.
        packets.extend(make_frame(10_000 + 4_000 * 13, 0x02, 0.60));
        let _ = receive_reports(&mut packets.as_slice(), ACTUAL_PORT, &feed);
        assert!(app.capture_status().is_none());
        let done = app.take_completed_capture().expect("completed button capture");
        assert!(done.auto_loop);
        assert_eq!(done.samples.len(), 12);
        assert_eq!(done.samples[0].time_us, 0);
        assert!(done.reason.contains("arm button"));
        // Eligible for loop playback once back in mode 0; interrupted immediately if mode == 2.
        let loop_act = Action::LoopJointPath {
            waypoints: vec![[0.0; 6], [0.5, 0.0, 0.0, 0.0, 0.0, 0.0]],
            speed_rad_s: 0.5,
            accel_rad_s2: 2.0,
        };
        assert!(eligible(&feed.lock().unwrap(), &loop_act, false).is_ok());
        feed.lock().unwrap().actual.as_mut().unwrap().1.mode = 2;
        assert!(eligible(&feed.lock().unwrap(), &loop_act, true).is_err());
    }

    #[test]
    fn ui_manual_mode_does_not_trigger_button_auto_loop_and_move_jointb_encodes_radius() {
        let now = Instant::now();
        let mut rich = rich_frame();
        rich[4] = 0x02;
        let feed = Arc::new(Mutex::new(Feed {
            clock: Some(now),
            rich: Some((now, metadata(&rich).unwrap())),
            prev_actual_mode: Some(0),
            flange_mode: FlangeButtonMode::AbLoop,
            ui_manual_active: true,
            ..Default::default()
        }));
        let m = measured(&actual_frame(16_000, 0.2)).unwrap();
        assert!(feed.lock().unwrap().on_measurement(now, m).is_none());
        assert!(feed.lock().unwrap().capture.is_none());
        let (reg, payload) = Request::MoveJointB {
            target: [0.1, -0.2, 0.3, -0.4, 0.5, -0.6],
            speed_rad_s: 0.5,
            accel_rad_s2: 2.0,
            radius_mm: 25.0,
        }
        .wire();
        assert_eq!(reg, 24);
        assert_eq!(payload.len(), 40);
        assert_eq!(f32::from_le_bytes(payload[36..40].try_into().unwrap()), 25.0);
    }

    #[test]
    fn servo_report_reads_through_alarms_and_decodes_joint_codes() {
        // Joint 1 latched S39 while the controller reports error | not ready (0x50).
        let mut reply = vec![0, 1, 0, 2, 0, 18, 106, 0x50, 1, 39];
        reply.extend_from_slice(&[0; 14]);
        let mut wire = Wire { rx: io::Cursor::new(reply), tx: Vec::new() };
        let (bits, data) = exchange(&mut wire, 1, Request::ReadServoDebugMsg).unwrap();
        assert_eq!(wire.tx, [0, 1, 0, 2, 0, 1, 106]);
        assert_eq!(bits, 0x50);
        assert_eq!(parse_servo_errors(&data), [39, 0, 0, 0, 0, 0]);
        // Firmware that reports only the six joints is read too; a frame without them is not.
        wire.rx = io::Cursor::new(vec![0, 1, 0, 2, 0, 14, 106, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 21]);
        assert_eq!(parse_servo_errors(&exchange(&mut wire, 1, Request::ReadServoDebugMsg).unwrap().1), [0, 0, 0, 0, 0, 21]);
        for bad_len in [12, 15] {
            wire.rx = io::Cursor::new(vec![0, 1, 0, 2, 0, bad_len, 106, 0x00]);
            assert!(exchange(&mut wire, 1, Request::ReadServoDebugMsg).is_err());
        }
        wire.rx = io::Cursor::new(vec![0, 1, 0, 2, 0, 18, 106, 0x08]);
        assert!(exchange(&mut wire, 1, Request::ReadServoDebugMsg).is_err());
        assert_eq!(parse_servo_errors(&[0, 0, 1, 11]), [0, 11, 0, 0, 0, 0]);
    }

    #[test]
    fn flange_button_tgpio_wire_parse_and_debounce() {
        let mut wire = Wire {
            rx: io::Cursor::new(vec![0, 1, 0, 2, 0, 6, 128, 0x70, 0x00, 0x00, 0x00, 0x01]),
            tx: Vec::new(),
        };
        let (_, data) = exchange(&mut wire, 1, Request::ReadToolDigitalIn).unwrap();
        assert_eq!(wire.tx, [0, 1, 0, 2, 0, 4, 128, 0x09, 0x0A, 0x12]);
        assert_eq!(parse_tgpio_mask(&data), Some(0x01));
        assert!((parse_tgpio_mask(&data).unwrap() & TGPIO_BUTTON_BIT) != 0);

        let t0 = Instant::now();
        let mut edge = FlangeButtonEdge::new(t0);
        assert!(!edge.update(t0 + Duration::from_millis(50), true)); // release window not met yet
        assert!(!edge.update(t0 + Duration::from_millis(100), false));
        assert!(!edge.update(t0 + Duration::from_millis(180), true)); // < 100ms release
        assert!(!edge.update(t0 + Duration::from_millis(200), false));
        assert!(edge.update(t0 + Duration::from_millis(320), true)); // clean press 1
        assert!(!edge.update(t0 + Duration::from_millis(360), true)); // still held
        assert!(!edge.update(t0 + Duration::from_millis(400), false));
        assert!(!edge.update(t0 + Duration::from_millis(510), true)); // within 280ms debounce
        assert!(!edge.update(t0 + Duration::from_millis(550), false));
        assert!(edge.update(t0 + Duration::from_millis(700), true)); // clean press 2
    }

    #[test]
    fn tween_poses_and_button_free_drive_eligibility() {
        let now = Instant::now();
        let mut rich = rich_frame();
        rich[4] = 0x22; // Manual mode (mode 2, state 2)
        let feed = Arc::new(Mutex::new(Feed {
            clock: Some(now),
            actual: Some((now, measured(&actual_frame(16_000, 0.2)).unwrap())),
            rich: Some((now, metadata(&rich).unwrap())),
            ..Default::default()
        }));
        let tween = Action::TweenPoses {
            pos_a: [0.0; 6],
            pos_b: [0.4, -0.2, -0.8, 0.1, 0.3, 0.0],
            speed_rad_s: 0.5,
            accel_rad_s2: 2.0,
        };
        assert!(eligible(&feed.lock().unwrap(), &tween, false).is_ok());
        assert!(eligible(&feed.lock().unwrap(), &Action::ButtonFreeDrive, false).is_ok());
        // Once in Position mode and running, button_interrupt immediately fails eligibility.
        feed.lock().unwrap().actual.as_mut().unwrap().1.mode = 0;
        assert!(eligible(&feed.lock().unwrap(), &tween, true).is_ok());
        feed.lock().unwrap().button_interrupt = true;
        assert!(eligible(&feed.lock().unwrap(), &tween, true).is_err());
    }

    #[test]
    fn hold_debounce_presses_at_once_and_releases_after_80ms() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut hold = FlangeHold::default();
        assert_eq!(hold.update(ms(0), false), None);
        assert_eq!(hold.update(ms(40), true), Some(HoldEdge::Pressed)); // first sample, no release wait
        assert_eq!(hold.update(ms(80), true), None); // held: no repeat
        assert_eq!(hold.update(ms(120), false), None);
        assert_eq!(hold.update(ms(160), false), None);
        assert_eq!(hold.update(ms(180), true), None); // 60 ms slip: still held, no new press
        assert_eq!(hold.update(ms(220), false), None);
        assert_eq!(hold.update(ms(260), false), None);
        assert_eq!(hold.update(ms(300), false), Some(HoldEdge::Released)); // released for 80 ms
        assert_eq!(hold.update(ms(340), false), None);
        assert_eq!(hold.update(ms(380), true), Some(HoldEdge::Pressed));
    }

    #[test]
    fn ab_loop_is_default_and_hold_to_move_frees_on_press_and_locks_on_release() {
        assert_eq!(FlangeButtonMode::default(), FlangeButtonMode::AbLoop);
        assert_eq!(FlangeButtonMode::ALL[0], FlangeButtonMode::AbLoop);
        assert_eq!(Controller::default().flange_mode(), FlangeButtonMode::AbLoop);
        let at = Instant::now();
        let ms = |n| at + Duration::from_millis(n);
        let mut feed = position_ready_feed(at);
        feed.flange_mode = FlangeButtonMode::HoldToMove;
        let (tx, rx) = mpsc::sync_channel(1);
        let mut button = FlangeButton::new(at, feed.flange_mode);
        button.sample(&mut feed, &tx, ms(0), true);
        assert!(matches!(feed.pending, Some(Action::ButtonFreeDrive)));
        assert!(feed.flange_hold && feed.button_interrupt && feed.ui_manual_active);
        rx.try_recv().unwrap();
        feed.in_flight = feed.pending.take();
        button.sample(&mut feed, &tx, ms(40), true);
        button.sample(&mut feed, &tx, ms(80), false);
        button.sample(&mut feed, &tx, ms(120), true); // 40 ms slip never locks
        assert!(feed.pending.is_none() && feed.flange_hold);
        for t in [160, 200] {
            button.sample(&mut feed, &tx, ms(t), false);
        }
        assert!(feed.pending.is_none());
        button.sample(&mut feed, &tx, ms(240), false);
        // Queued behind the Free-drive still in flight.
        assert!(matches!(feed.pending, Some(Action::HoldPosition)));
        assert!(!feed.flange_hold);
        assert!(eligible(&feed, &Action::HoldPosition, false).is_ok());
    }

    #[test]
    fn release_locks_only_after_a_hold_press_and_never_after_an_operator_command() {
        let at = Instant::now();
        let (tx, _rx) = mpsc::sync_channel(1);
        // Free-drive entered with the UI Guide button: a release without a press never locks.
        let mut feed = position_ready_feed(at);
        feed.release_to_hold(&tx);
        assert!(feed.pending.is_none());
        let shared = Arc::new(Mutex::new(position_ready_feed(at)));
        let ctrl = Controller { session: Some((shared.clone(), tx.clone())), detached: None, flange_mode: FlangeButtonMode::HoldToMove };
        shared.lock().unwrap().press_to_move(&tx);
        assert!(ctrl.is_flange_holding());
        ctrl.request_stop().unwrap();
        assert!(!ctrl.is_flange_holding());
        shared.lock().unwrap().release_to_hold(&tx);
        assert!(matches!(shared.lock().unwrap().pending, Some(Action::Stop)));
        assert!(!ctrl.is_locking_position());
        // A press on stale telemetry is refused out loud.
        let mut stale = position_ready_feed(at);
        stale.clock = Some(at + Duration::from_secs(1));
        stale.press_to_move(&tx);
        assert!(stale.pending.is_none() && !stale.flange_hold);
        assert_eq!(stale.failure.as_deref(), Some("Unconfirmed: Controller telemetry is stale"));
    }

    #[test]
    fn ab_loop_counts_presses_and_off_ignores_the_button() {
        let at = Instant::now();
        let ms = |n| at + Duration::from_millis(n);
        let (tx, _rx) = mpsc::sync_channel(1);
        let shared = Arc::new(Mutex::new(position_ready_feed(at)));
        let mut ctrl = Controller { session: Some((shared.clone(), tx.clone())), detached: None, flange_mode: FlangeButtonMode::HoldToMove };
        ctrl.set_flange_mode(FlangeButtonMode::AbLoop);
        let mut button = FlangeButton::new(at, FlangeButtonMode::HoldToMove);
        let mut feed = shared.lock().unwrap();
        button.sample(&mut feed, &tx, ms(0), false);
        button.sample(&mut feed, &tx, ms(150), true);
        assert_eq!(feed.flange_presses, 1);
        assert!(feed.pending.is_none() && !feed.flange_hold);
        drop(feed);
        assert_eq!(ctrl.take_flange_presses(), 1);
        ctrl.set_flange_mode(FlangeButtonMode::Off);
        assert!(!ctrl.flange_mode().polls_button());
        let mut feed = shared.lock().unwrap();
        button.sample(&mut feed, &tx, ms(300), false);
        button.sample(&mut feed, &tx, ms(600), true);
        assert!(feed.flange_presses == 0 && feed.pending.is_none());
        // Only A-B loop mode starts a recording when the arm enters Manual mode by itself.
        let mut rich = rich_frame();
        rich[4] = 0x02;
        let mut idle = Feed {
            clock: Some(at),
            rich: Some((at, metadata(&rich).unwrap())),
            prev_actual_mode: Some(0),
            flange_mode: FlangeButtonMode::HoldToMove,
            ..Default::default()
        };
        assert!(idle.on_measurement(at, measured(&actual_frame(16_000, 0.2)).unwrap()).is_none());
        assert!(idle.capture.is_none());
    }

    #[test]
    fn hold_position_and_free_drive_retry_wire_sequences() {
        let mut log = Vec::new();
        submit_action(&Action::HoldPosition, |req| {
            log.push(req.wire());
            Ok((0, Vec::new()))
        })
        .unwrap();
        assert_eq!(log, [(19, vec![0, 0]), (12, vec![0])]);
        let run = |first_attempt: bool, clean_bits: u8| {
            let log = std::cell::RefCell::new(Vec::new());
            free_drive_step(
                first_attempt,
                |req| {
                    let (reg, _) = req.wire();
                    log.borrow_mut().push(Some(reg));
                    Ok((if reg == 16 { clean_bits } else { 0 }, Vec::new()))
                },
                || log.borrow_mut().push(None), // settle
            )
            .unwrap();
            log.into_inner()
        };
        let plain = vec![Some(16), Some(17), None, Some(11), Some(19), Some(12)];
        assert_eq!(run(true, 0), plain);
        assert_eq!(run(false, 0x40), plain);
        assert_eq!(
            run(true, 0x40),
            [Some(16), Some(16), None, Some(17), None, Some(11), Some(19), Some(12)]
        );
    }

    #[test]
    fn worker_failures_are_surfaced_once_and_interrupts_are_not_failures() {
        let at = Instant::now();
        let shared = Arc::new(Mutex::new(position_ready_feed(at)));
        let (tx, _rx) = mpsc::sync_channel(1);
        let ctrl = Controller { session: Some((shared.clone(), tx)), detached: None, flange_mode: FlangeButtonMode::HoldToMove };
        let rejected = "Controller rejected reg 11 (error); check E-stop or power-cycle the control box";
        {
            let mut feed = shared.lock().unwrap();
            feed.in_flight = Some(Action::ButtonFreeDrive);
            feed.finish_action(&Action::ButtonFreeDrive, Err(rejected.into()));
            assert!(feed.in_flight.is_none());
            assert_eq!(feed.notice, format!("Unconfirmed: {rejected}"));
        }
        assert_eq!(ctrl.take_failure(), Some(format!("Unconfirmed: {rejected}")));
        assert_eq!(ctrl.take_failure(), None);
        let Link::Live(sample) = ctrl.status() else { panic!("live feed") };
        assert!(sample.notice.starts_with("Unconfirmed:"));
        // A flange press interrupts a running path; that hand-over is not a failure.
        let path = Action::MoveJointPath {
            origin: [0.0; 6],
            waypoints: vec![[0.05, 0., 0., 0., 0., 0.]],
            speed_rad_s: 0.5,
            accel_rad_s2: 2.0,
            auto_enable: false,
        };
        let mut feed = shared.lock().unwrap();
        feed.button_interrupt = true;
        assert_eq!(eligible(&feed, &path, true), Err(FLANGE_INTERRUPT.into()));
        feed.finish_action(&path, Err(FLANGE_INTERRUPT.into()));
        assert_eq!(feed.notice, FLANGE_INTERRUPT);
        assert!(feed.failure.is_none() && feed.last_move_sent.is_none());
        drop(feed);
        // A new operator command clears the stale interrupt.
        ctrl.move_joint_path([0.0; 6], vec![[0.05, 0., 0., 0., 0., 0.]], 0.5, 2.0, false).unwrap();
        assert!(!shared.lock().unwrap().button_interrupt);
    }
}
