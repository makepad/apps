//! Wire formats: UFACTORY's "Data Description of TCP port" and private Modbus/TCP manual.
//! https://docs.supportarticle.ufactory.cc/support_articles/developer/firmware/data-description-of-tcp-port.html
//! https://docs.api.ufactory.cc/private_modbus_tcp/p08-system-state-11-20.html
//! https://docs.api.ufactory.cc/private_modbus_tcp/p09-basic-motion-21-30.html
//! https://docs.api.ufactory.cc/private_modbus_tcp/p12-other-robotic-arm-function-51-100.html
//! https://github.com/xArm-Developer/xArm-Python-SDK/blob/master/xarm/core/config/x_config.py
//! Connecting opens only read-only report ports (30000 and 30002). Port 502 opens only on
//! explicit operator actions.

use crate::playback::{Leg, Route};
use crate::pose::{max_delta, valid_measured_pose, valid_pose, Pose};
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
const STREAM_GAP: Duration = Duration::from_secs(3);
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
const PLAYBACK_STOPPED: &str = "Playback stopped";
/// The next leg is queued once every joint is this close, so the arm never waits at a pose.
const LEG_REACHED_RAD: f64 = 0.04;
const LEG_TIMEOUT: Duration = Duration::from_secs(30);
/// UF850 end-flange physical button flips bit 0 (0x0001) of Tool Digital Input register 0x0A12.
const TGPIO_BUTTON_BIT: u32 = 1 << 0;
/// While a joint servo error is active, its reg 106 servo codes are re-read this often.
const SERVO_DIAG_INTERVAL: Duration = Duration::from_secs(1);

/// What the physical end-flange button does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlangeButtonMode {
    /// Presses teach Pose 1 and Pose 2, then the arm loops between them.
    #[default]
    AbLoop,
    /// Holding the button free-drives the arm; releasing it locks the arm in Position mode.
    HoldToMove,
    /// The button is ignored and its register is not polled.
    Off,
}

impl FlangeButtonMode {
    /// Choices in the order of the drop-down.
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
    mode: u8,
    state: u8,
    error: u8,
    warning: u8,
    slow: Option<SlowLimits>,
}

#[derive(Default)]
struct Feed {
    /// The instant a test reads as now (it moves timestamps by hand); the app reads the system clock.
    #[cfg(test)]
    clock: Option<Instant>,
    actual: Option<(Instant, Measured)>,
    rich: Option<(Instant, Metadata)>,
    /// Servo fault codes of Joints 1..6; zero unless the controller reports error 11..=16.
    servo_errors: [u8; 6],
    flange_mode: FlangeButtonMode,
    flange_presses: u64,
    /// Free-drive was entered by a hold-to-move press; its release locks the arm.
    flange_hold: bool,
    button_interrupt: bool,
    closed: bool,
    pending: Option<Action>,
    in_flight: Option<Action>,
    /// The leg the running playback is on.
    leg: Option<Leg>,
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

    fn report_fault(&mut self, reason: String) {
        if self.active() {
            self.fault = Some(reason);
        }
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
        // The independently timed reports must agree on the mode before the arm counts as live.
        if actual.mode != rich.mode {
            return Link::Connecting;
        }
        Link::Live(Sample {
            joints: actual.joints,
            tcp_mm: actual.tcp_mm,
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
        self.leg = None;
        match outcome {
            Ok(text) => {
                if matches!(action, Action::MoveJoint { .. } | Action::PlayPoses { .. }) {
                    self.last_move_sent = Some(self.now());
                }
                self.notice = text;
            }
            // A playback the operator interrupted did what they asked; it did not fail.
            Err(e) if e == FLANGE_INTERRUPT || e == PLAYBACK_STOPPED => self.notice = e,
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
    /// Plays `poses` in order from wherever the arm stands, switching to Position mode first.
    PlayPoses {
        poses: Vec<Pose>,
        loop_forever: bool,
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
            Self::PlayPoses { .. } => "PlayPoses",
            Self::Stop => "Stop",
        }
    }
}

#[derive(Default)]
pub struct Controller {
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
            feed.lock().unwrap().closed = true;
        }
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

    /// Poses are playing, or about to.
    pub fn is_playing(&self) -> bool {
        self.session.as_ref().is_some_and(|(feed, _)| {
            let g = feed.lock().unwrap();
            matches!(g.in_flight, Some(Action::PlayPoses { .. }))
                || matches!(g.pending, Some(Action::PlayPoses { .. }))
        })
    }

    /// The leg the arm is playing, once it moves.
    pub fn playback_leg(&self) -> Option<Leg> {
        self.session.as_ref()?.0.lock().unwrap().leg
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

    /// Stops any playback or motion and puts the UF850 into Manual (Free-Drive) mode
    /// in response to a physical flange button press.
    pub fn enter_free_drive(&self) -> Result<(), String> {
        let (feed, send) = self.session.as_ref().ok_or("Connect to the UF850 first")?;
        queue_free_drive(&mut feed.lock().unwrap(), send)
    }

    /// Plays `poses` once or in a loop until STOP or the flange button.
    pub fn play_poses(
        &self,
        poses: Vec<Pose>,
        loop_forever: bool,
        speed_rad_s: f64,
        accel_rad_s2: f64,
    ) -> Result<(), String> {
        self.queue(Action::PlayPoses { poses, loop_forever, speed_rad_s, accel_rad_s2 })
    }

    /// Requests UFACTORY stop state 4 over Ethernet. The physical E-stop is independent.
    pub fn request_stop(&self) -> Result<(), String> {
        self.queue(Action::Stop)
    }
}

fn validate_speed(speed_rad_s: f64, accel_rad_s2: f64) -> Result<(), String> {
    if !speed_rad_s.is_finite()
        || !(MIN_JOINT_SPEED_RAD_S..=MAX_JOINT_SPEED_RAD_S).contains(&speed_rad_s)
    {
        return Err("Joint speed must be between 1°/s and 180°/s".into());
    }
    if !accel_rad_s2.is_finite() || accel_rad_s2 <= 0.0 || accel_rad_s2 > MAX_JOINT_ACCEL_RAD_S2 {
        return Err("Joint acceleration must be > 0 and <= 10.0 rad/s²".into());
    }
    Ok(())
}

/// `target` is inside the joint limits, also once rounded to the wire's 32-bit floats.
fn validate_target(target: Pose) -> Result<(), String> {
    if !valid_pose(target) || !valid_pose(target.map(|v| (v as f32) as f64)) {
        return Err("Target joint angle outside UF850 limits".into());
    }
    Ok(())
}

fn validate_move_params(
    joints: Pose,
    origin: Pose,
    target: Pose,
    speed_rad_s: f64,
    accel_rad_s2: f64,
) -> Result<(), String> {
    validate_speed(speed_rad_s, accel_rad_s2)?;
    validate_target(target)?;
    if !valid_measured_pose(origin) {
        return Err("Origin joint angle outside UF850 limits".into());
    }
    if max_delta(joints, origin) > ORIGIN_TOLERANCE_RAD {
        return Err("Arm moved since path check; re-stage the move".into());
    }
    if max_delta(joints, target) < MIN_MOVE_DELTA_RAD {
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
        Action::PlayPoses { poses, speed_rad_s, accel_rad_s2, .. } => {
            if stop_pending {
                return Err(PLAYBACK_STOPPED.into());
            }
            if in_flight_step && feed.button_interrupt {
                return Err(FLANGE_INTERRUPT.into());
            }
            let (actual, rich) = feed.fresh_reports().map_err(str::to_owned)?;
            if in_flight_step {
                if rich.error != 0 || rich.warning != 0 {
                    return Err("Controller reported error or warning during playback".into());
                }
                if actual.mode != 0 || !matches!(actual.state, 0 | 1 | 2) {
                    return Err("Arm stopped during playback".into());
                }
                return Ok(());
            }
            if rich.error != 0 {
                return Err("Clear the controller error before playing".into());
            }
            if poses.is_empty() {
                return Err("Set a pose first".into());
            }
            validate_speed(*speed_rad_s, *accel_rad_s2)?;
            poses.iter().try_for_each(|&pose| validate_target(pose))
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
    let mut last_arrival: Option<Instant> = None;
    while feed.lock().unwrap().active() {
        read_frame(stream, &mut buf)?;
        let now = feed.lock().unwrap().now();
        if last_arrival.is_some_and(|last| now.duration_since(last) > STREAM_GAP) {
            return Err(invalid("Report gap; reconnect to acquire a fresh session"));
        }
        last_arrival = Some(now);
        if port == ACTUAL_PORT {
            let actual = measured(&buf)?;
            if previous_timestamp.is_some_and(|t| t >= actual.time_us) {
                return Err(invalid("Controller timestamp stalled or restarted"));
            }
            previous_timestamp = Some(actual.time_us);
            feed.lock().unwrap().actual = Some((now, actual));
        } else {
            let rich = metadata(&buf)?;
            feed.lock().unwrap().rich = Some((now, rich));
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
            (guard.flange_mode.polls_button(), servo_error)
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
        }
    }

    fn valid_len(&self, len: u16) -> bool {
        match self {
            Self::ReadLimits => len == 81,
            Self::ReadToolDigitalIn => len == 6 || len == 4,
            // Eight `[status, code]` pairs (Joints 1..6 and two more); at least the six joints.
            Self::ReadServoDebugMsg => len >= 14 && len % 2 == 0,
            Self::MoveJoint { .. } => len == 4 || len == 2,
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
            Self::MoveJoint { .. } => 0x78,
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
        // `command` runs these itself: they retry, wait for the arm and yield to the operator.
        Action::ButtonFreeDrive | Action::PlayPoses { .. } => {
            Err(invalid("This action runs its own command sequence"))
        }
        Action::HoldPosition => {
            send(Request::SetMode(ControlMode::Position))?;
            send(Request::SetStateReady)?;
            Ok("Position mode requested".into())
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

/// Clears alarms and warnings, enables the servos and waits for idle Position mode, unless the
/// arm is there already.
fn position_for_playback(
    feed: &Mutex<Feed>,
    send: &mut impl FnMut(Request) -> io::Result<(u8, Vec<u8>)>,
) -> Result<(), String> {
    // STOP and the flange button end the preparation between requests.
    let interrupted = |feed: &Feed| -> Result<(), String> {
        if matches!(feed.pending, Some(Action::Stop)) {
            return Err(PLAYBACK_STOPPED.into());
        }
        if feed.button_interrupt { Err(FLANGE_INTERRUPT.into()) } else { Ok(()) }
    };
    let ready = |(a, r): (Measured, Metadata)| {
        r.error == 0 && r.warning == 0 && a.mode == 0 && matches!(a.state, 0 | 2)
    };
    let already = feed.lock().unwrap().fresh_reports().is_ok_and(|(a, r)| r.mode == 0 && ready((a, r)));
    if already {
        return Ok(());
    }
    feed.lock().unwrap().notice = "Switching to Position mode…".into();
    for request in [
        Request::CleanErr,
        Request::CleanWar,
        Request::MotionEn(true),
        Request::SetMode(ControlMode::Position),
        Request::SetStateReady,
    ] {
        interrupted(&feed.lock().unwrap())?;
        send(request).map_err(|e| e.to_string())?;
    }
    let wait = Instant::now();
    loop {
        {
            let guard = feed.lock().unwrap();
            interrupted(&guard)?;
            if guard.fresh_reports().is_ok_and(ready) {
                return Ok(());
            }
        }
        if wait.elapsed() > Duration::from_secs(3) {
            return Err("Controller did not enter Position mode (check E-stop)".into());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Plays `poses` leg by leg. Every wait re-checks the arm, STOP and the flange button.
fn play_poses(
    feed: &Mutex<Feed>,
    action: &Action,
    send: &mut impl FnMut(Request) -> io::Result<(u8, Vec<u8>)>,
) -> Result<String, String> {
    let Action::PlayPoses { poses, loop_forever, speed_rad_s, accel_rad_s2 } = action else {
        return Err("Not a playback".into());
    };
    position_for_playback(feed, send)?;
    let joints = |feed: &Feed| feed.fresh_reports().map(|(a, _)| a.joints).map_err(str::to_owned);
    let mut route = Route::new(poses, *loop_forever, joints(&feed.lock().unwrap())?);
    loop {
        let target = poses[route.leg().to];
        let distance = {
            let mut guard = feed.lock().unwrap();
            eligible(&guard, action, true)?;
            guard.leg = Some(route.leg());
            max_delta(joints(&guard)?, target)
        };
        if distance >= MIN_MOVE_DELTA_RAD {
            send(Request::MoveJoint { target, speed_rad_s: *speed_rad_s, accel_rad_s2: *accel_rad_s2 })
                .map_err(|e| e.to_string())?;
            // Short legs need a tighter match, or they would count as done before they start.
            let reached = LEG_REACHED_RAD.min(distance * 0.25);
            let wait = Instant::now();
            loop {
                {
                    let guard = feed.lock().unwrap();
                    eligible(&guard, action, true)?;
                    let (a, _) = guard.fresh_reports().map_err(str::to_owned)?;
                    if max_delta(a.joints, target) < reached
                        || (wait.elapsed() > Duration::from_millis(150) && a.state == 2)
                    {
                        break;
                    }
                }
                if wait.elapsed() > LEG_TIMEOUT {
                    return Err("Timed out waiting for the arm to reach the next pose".into());
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        if !route.advance() {
            return Ok("Playback complete".into());
        }
    }
}

fn command(ip: IpAddr, feed: &Mutex<Feed>, action: &Action) -> Result<String, String> {
    eligible(&feed.lock().unwrap(), action, false)?;
    let mut stream = socket(ip, COMMAND_PORT).map_err(|e| e.to_string())?;
    let mut counter: u16 = 0;
    if let Action::PlayPoses { .. } = action {
        let mut send = |request| {
            counter = counter.wrapping_add(1).max(1);
            exchange(&mut stream, counter, request)
        };
        let outcome = play_poses(feed, action, &mut send);
        if outcome.as_ref().is_err_and(|e| e == FLANGE_INTERRUPT) {
            // Halt at once; the Free-drive queued behind this playback takes over.
            let _ = send(Request::Stop);
        }
        return outcome;
    }
    if let Action::ButtonFreeDrive = action {
        let engaged = |feed: &Feed| -> String {
            if feed.flange_hold {
                "Free-drive ON — move arm by hand, release flange button to lock".into()
            } else {
                "Free-drive ON — move arm to Pose 1, then press flange button".into()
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
        let mut app = Controller { session: Some((feed.clone(), send)), flange_mode: FlangeButtonMode::HoldToMove };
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
        let ctrl = Controller { session: Some((shared.clone(), tx)), flange_mode: FlangeButtonMode::HoldToMove };
        shared.lock().unwrap().in_flight = Some(Action::EnablePosition);
        assert!(ctrl.move_joint([0.0; 6], [0.05, 0., 0., 0., 0., 0.], 0.2, 1.0).is_err());
        ctrl.request_stop().unwrap();
        assert!(matches!(shared.lock().unwrap().pending, Some(Action::Stop)));
        assert!(eligible(&shared.lock().unwrap(), &Action::EnablePosition, true).is_err());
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
        assert!(feed.flange_hold && feed.button_interrupt);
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
        let ctrl = Controller { session: Some((shared.clone(), tx.clone())), flange_mode: FlangeButtonMode::HoldToMove };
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
        let mut ctrl = Controller { session: Some((shared.clone(), tx.clone())), flange_mode: FlangeButtonMode::HoldToMove };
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
        let ctrl = Controller { session: Some((shared.clone(), tx)), flange_mode: FlangeButtonMode::HoldToMove };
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
        // A flange press or STOP ends a playback on purpose; neither is a failure.
        let play = play(&[[0.05; 6], [-0.1; 6]], true);
        for (interrupt, pending, reason) in
            [(true, None, FLANGE_INTERRUPT), (false, Some(Action::Stop), PLAYBACK_STOPPED)]
        {
            let mut feed = shared.lock().unwrap();
            feed.button_interrupt = interrupt;
            feed.pending = pending;
            assert_eq!(eligible(&feed, &play, true), Err(reason.into()));
            feed.finish_action(&play, Err(reason.into()));
            assert_eq!(feed.notice, reason);
            assert!(feed.failure.is_none() && feed.last_move_sent.is_none());
            feed.pending = None;
        }
        // A new operator command clears the stale interrupt.
        shared.lock().unwrap().button_interrupt = true;
        ctrl.play_poses(vec![[0.05; 6], [-0.1; 6]], true, 0.5, 2.0).unwrap();
        assert!(ctrl.is_playing());
        assert!(!shared.lock().unwrap().button_interrupt);
    }

    fn play(poses: &[Pose], loop_forever: bool) -> Action {
        Action::PlayPoses { poses: poses.to_vec(), loop_forever, speed_rad_s: 0.5, accel_rad_s2: 2.0 }
    }

    /// Plays on an arm that follows every request at once; the flange button is pressed after
    /// `presses_after` moves. Returns the outcome, the moves' targets and the legs reported.
    fn played(action: &Action, mut feed: Feed, presses_after: usize) -> (Result<String, String>, Vec<Pose>, Vec<Leg>) {
        feed.in_flight = Some(action.clone());
        let feed = Mutex::new(feed);
        let (mut moves, mut legs) = (Vec::new(), Vec::new());
        let outcome = play_poses(&feed, action, &mut |request| {
            let mut guard = feed.lock().unwrap();
            match request {
                Request::MoveJoint { target, .. } => {
                    guard.actual.as_mut().unwrap().1.joints = target;
                    moves.push(target);
                    legs.push(guard.leg.unwrap());
                    guard.button_interrupt = moves.len() == presses_after;
                }
                Request::SetMode(mode) => guard.actual.as_mut().unwrap().1.mode = mode as u8,
                _ => {}
            }
            Ok((0, Vec::new()))
        });
        (outcome, moves, legs)
    }

    #[test]
    fn two_poses_bounce_from_the_farther_one_until_the_flange_button_interrupts() {
        let at = Instant::now();
        let (a, b) = ([0.0; 6], [0.4, -0.2, -0.8, 0.1, 0.3, 0.0]);
        // Right after teaching Pose 2 by hand the arm stands there, still in Free-drive.
        let mut feed = position_ready_feed(at);
        let actual = &mut feed.actual.as_mut().unwrap().1;
        (actual.joints, actual.mode) = (b, 2);
        feed.rich.as_mut().unwrap().1.mode = 2;
        let action = play(&[a, b], true);
        assert!(eligible(&feed, &action, false).is_ok());
        let (outcome, moves, legs) = played(&action, feed, 5);
        assert_eq!(outcome, Err(FLANGE_INTERRUPT.into()));
        assert_eq!(moves, [a, b, a, b, a]);
        assert_eq!(legs[0], Leg { from: None, to: 0, cycle: 1 });
        assert_eq!(legs[1], Leg { from: Some(0), to: 1, cycle: 1 });
        assert_eq!(legs[2], Leg { from: Some(1), to: 0, cycle: 2 });
    }

    #[test]
    fn pose_sequences_play_in_order_once_or_looped() {
        let at = Instant::now();
        let poses = [[0.05; 6], [-0.2; 6], [-0.5; 6]];
        let (outcome, moves, _) = played(&play(&poses, false), position_ready_feed(at), 0);
        assert_eq!(outcome, Ok("Playback complete".into()));
        assert_eq!(moves, poses);
        let (outcome, moves, legs) = played(&play(&poses, true), position_ready_feed(at), 5);
        assert_eq!(outcome, Err(FLANGE_INTERRUPT.into()));
        assert_eq!(moves, [poses[0], poses[1], poses[2], poses[0], poses[1]]);
        assert_eq!(legs[3], Leg { from: Some(2), to: 0, cycle: 2 });
        // An arm already at the first pose is not asked to move there.
        let mut feed = position_ready_feed(at);
        feed.actual.as_mut().unwrap().1.joints = poses[0];
        assert_eq!(played(&play(&poses, false), feed, 0).1, poses[1..]);
    }

    #[test]
    fn playback_refuses_errors_empty_lists_limits_and_ends_when_the_arm_stops() {
        let mut feed = position_ready_feed(Instant::now());
        let good = play(&[[0.0; 6], [-0.2; 6]], true);
        assert!(eligible(&feed, &play(&[], true), false).is_err());
        assert!(eligible(&feed, &play(&[[0.0; 6], [0., 0., 1., 0., 0., 0.]], true), false).is_err());
        assert!(eligible(&feed, &good, true).is_ok());
        feed.actual.as_mut().unwrap().1.state = 4;
        assert!(eligible(&feed, &good, true).is_err()); // stopped mid-way
        assert!(eligible(&feed, &good, false).is_ok()); // Play enables the servos again
        feed.rich.as_mut().unwrap().1.error = 31;
        assert!(eligible(&feed, &good, false).is_err());
        assert!(eligible(&feed, &good, true).is_err());
    }
}
