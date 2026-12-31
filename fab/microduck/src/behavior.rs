//! What the duck is asked to do and what it is doing: the command an operator, a Splash script or
//! Fab sends, the modes it moves through, and the telemetry it answers with.
//!
//! Commands and telemetry are plain numbers that also go by name ([`DuckCommand::set`],
//! [`DuckTelemetry::channels`]), so a script binds to them without this crate knowing of scripts.

use crate::dynamixel::JointReading;
use crate::imu::{roll_pitch_yaw, tilt, ImuSample, FRESH_US};
use crate::JOINTS;
use std::fmt;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DuckMode {
    /// Holding the resting pose, without balancing.
    #[default]
    Idle,
    /// Balancing in place.
    Stand,
    Walk,
    /// Torque off, to be posed or carried.
    Limp,
    /// Torque off and staying so until [`DuckBrain::reset`].
    EmergencyStop,
}

impl DuckMode {
    pub const ALL: [DuckMode; 5] = [DuckMode::Idle, DuckMode::Stand, DuckMode::Walk, DuckMode::Limp, DuckMode::EmergencyStop];

    pub fn name(self) -> &'static str {
        match self {
            DuckMode::Idle => "idle",
            DuckMode::Stand => "stand",
            DuckMode::Walk => "walk",
            DuckMode::Limp => "limp",
            DuckMode::EmergencyStop => "emergency_stop",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.name() == name)
    }

    /// The servos push.
    pub fn has_torque(self) -> bool {
        !matches!(self, DuckMode::Limp | DuckMode::EmergencyStop)
    }

    /// A policy keeps the balance.
    pub fn is_balancing(self) -> bool {
        matches!(self, DuckMode::Stand | DuckMode::Walk)
    }
}

/// Why the duck stopped itself, or was stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopCause {
    Requested,
    Fell,
    ServoLost,
    ServoFault,
    ImuLost,
    PolicyFailed,
}

impl StopCause {
    pub fn name(self) -> &'static str {
        match self {
            StopCause::Requested => "requested",
            StopCause::Fell => "fell",
            StopCause::ServoLost => "servo_lost",
            StopCause::ServoFault => "servo_fault",
            StopCause::ImuLost => "imu_lost",
            StopCause::PolicyFailed => "policy_failed",
        }
    }
}

/// Everything the duck is asked for. Speeds in m/s and rad/s, head angles in rad, the beak and the
/// ear flaps from 0 (closed, down) to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DuckCommand {
    pub vx: f32,
    pub vy: f32,
    pub yaw_rate: f32,
    pub head_pitch: f32,
    pub head_yaw: f32,
    pub head_roll: f32,
    pub beak_open: f32,
    pub ear_flap: f32,
    pub mode: DuckMode,
}

/// The number channels of a command: name, lowest, highest, and most change a second.
const CHANNELS: [(&str, f32, f32, f32); 8] = [
    ("vx", -0.1, 0.15, 0.3),
    ("vy", -0.06, 0.06, 0.2),
    ("yaw_rate", -0.6, 0.6, 2.),
    ("head_pitch", -0.5, 0.5, 2.5),
    ("head_yaw", -0.9, 0.9, 3.),
    ("head_roll", -0.5, 0.5, 2.5),
    ("beak_open", 0., 1., 12.),
    ("ear_flap", 0., 1., 12.),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandError {
    UnknownChannel(String),
    NotFinite(&'static str),
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownChannel(name) => write!(f, "the duck has no channel {name}"),
            Self::NotFinite(name) => write!(f, "{name} must be a finite number"),
        }
    }
}

impl std::error::Error for CommandError {}

impl DuckCommand {
    fn channels_mut(&mut self) -> [&mut f32; 8] {
        [&mut self.vx, &mut self.vy, &mut self.yaw_rate, &mut self.head_pitch, &mut self.head_yaw, &mut self.head_roll, &mut self.beak_open, &mut self.ear_flap]
    }

    pub fn channels(mut self) -> [(&'static str, f32); 8] {
        let values = self.channels_mut().map(|v| *v);
        std::array::from_fn(|i| (CHANNELS[i].0, values[i]))
    }

    /// Sets one channel by its field's name, clamped to its range.
    pub fn set(&mut self, name: &str, value: f32) -> Result<(), CommandError> {
        let Some(i) = CHANNELS.iter().position(|channel| channel.0 == name) else { return Err(CommandError::UnknownChannel(name.to_owned())) };
        let (name, low, high, _) = CHANNELS[i];
        if !value.is_finite() {
            return Err(CommandError::NotFinite(name));
        }
        *self.channels_mut()[i] = value.clamp(low, high);
        Ok(())
    }

    /// The command with every channel in range, or the channel that is not a number.
    fn checked(self) -> Result<Self, CommandError> {
        let mut out = self;
        for (name, value) in self.channels() {
            out.set(name, value)?;
        }
        Ok(out)
    }

    /// Moves every channel towards `target` by no more than `seconds` allow.
    fn approach(&mut self, mut target: Self, seconds: f32) {
        for ((value, target), (.., rate)) in self.channels_mut().into_iter().zip(target.channels_mut()).zip(CHANNELS) {
            *value += (*target - *value).clamp(-rate * seconds, rate * seconds);
        }
    }
}

/// What the brain looks at each tick.
#[derive(Clone, Copy, Debug)]
pub struct Senses {
    pub now_us: u64,
    pub imu: ImuSample,
    /// The fall detector's word.
    pub fallen: bool,
    /// Ticks in a row that some joint did not answer.
    pub silent_ticks: u32,
    /// Any joint reported the Protocol 2.0 hardware-error alert bit (`0x80`).
    pub servo_alert: bool,
    /// How far the joint furthest from the resting pose is from it.
    pub pose_error_rad: f32,
}

/// The duck's modes and its rate-limited command.
#[derive(Clone, Copy, Debug)]
pub struct DuckBrain {
    wanted: DuckCommand,
    wanted_at_us: Option<u64>,
    applied: DuckCommand,
    stop: Option<StopCause>,
    /// Speeds go to zero when no command came for this long.
    pub command_timeout_us: u64,
    /// The stop comes when the orientation or the turning rate is older than this: two control
    /// periods, as the IMU's specification asks.
    pub imu_timeout_us: u64,
}

impl Default for DuckBrain {
    fn default() -> Self {
        Self { wanted: DuckCommand::default(), wanted_at_us: None, applied: DuckCommand::default(), stop: None, command_timeout_us: 500_000, imu_timeout_us: FRESH_US }
    }
}

/// Silent ticks before a servo counts as lost: a tenth of a second.
const LOST_AFTER_TICKS: u32 = 5;

impl DuckBrain {
    /// Takes a command. An emergency stop acts at once; other modes are reached one step at a time
    /// as the duck becomes ready for them.
    pub fn command(&mut self, command: DuckCommand, now_us: u64) -> Result<(), CommandError> {
        // A stop goes through whatever the rest of the command looks like.
        if command.mode == DuckMode::EmergencyStop {
            self.stop(StopCause::Requested);
        }
        self.wanted = command.checked()?;
        self.wanted_at_us = Some(now_us);
        Ok(())
    }

    /// Stops the duck. The first cause stays.
    pub fn stop(&mut self, cause: StopCause) {
        self.stop.get_or_insert(cause);
        self.applied = DuckCommand { mode: DuckMode::EmergencyStop, ..DuckCommand::default() };
    }

    /// Leaves an emergency stop, limp. The duck moves again only on a new command.
    pub fn reset(&mut self) {
        if self.stop.take().is_some() {
            self.applied.mode = DuckMode::Limp;
            self.wanted = DuckCommand { mode: DuckMode::Limp, ..DuckCommand::default() };
        }
    }

    pub fn mode(&self) -> DuckMode {
        self.applied.mode
    }

    pub fn stop_cause(&self) -> Option<StopCause> {
        self.stop
    }

    /// The command as it is in force now, after limits.
    pub fn applied(&self) -> &DuckCommand {
        &self.applied
    }

    /// Moves modes and channels on by one tick.
    pub fn tick(&mut self, senses: &Senses, seconds: f32) {
        if self.stop.is_some() {
            return;
        }
        let mode = self.applied.mode;
        let imu_fresh = senses.imu.balance_us().is_some_and(|at| senses.now_us.saturating_sub(at) <= self.imu_timeout_us);
        let fault = if mode.has_torque() && senses.servo_alert {
            Some(StopCause::ServoFault)
        } else if mode.has_torque() && senses.silent_ticks >= LOST_AFTER_TICKS {
            Some(StopCause::ServoLost)
        } else if !mode.is_balancing() {
            None
        } else if !imu_fresh {
            Some(StopCause::ImuLost)
        } else {
            senses.fallen.then_some(StopCause::Fell)
        };
        if let Some(cause) = fault {
            return self.stop(cause);
        }
        let mut wanted = self.wanted;
        let stale = self.wanted_at_us.is_none_or(|at| senses.now_us.saturating_sub(at) > self.command_timeout_us);
        if stale && wanted.mode == DuckMode::Walk {
            wanted.mode = DuckMode::Stand;
        }
        let upright = crate::imu::normalized(senses.imu.quat_wxyz).is_some_and(|q| tilt(q) < 0.3)
            && senses.imu.gyro_rad_s.iter().all(|v| v.is_finite())
            && !senses.fallen
            && imu_fresh;
        let still = [self.applied.vx, self.applied.vy, self.applied.yaw_rate].iter().all(|v| v.abs() < 1e-3);
        let next = match (mode, wanted.mode) {
            (_, DuckMode::Limp) => DuckMode::Limp,
            (DuckMode::Limp, _) => DuckMode::Idle,
            (DuckMode::Idle, DuckMode::Stand | DuckMode::Walk) if upright && senses.pose_error_rad < 0.25 => DuckMode::Stand,
            (DuckMode::Stand, DuckMode::Walk) if upright => DuckMode::Walk,
            (DuckMode::Stand, DuckMode::Idle) => DuckMode::Idle,
            // Out of a walk only after slowing down.
            (DuckMode::Walk, DuckMode::Stand | DuckMode::Idle) if still => DuckMode::Stand,
            (mode, _) => mode,
        };
        if next != DuckMode::Walk || wanted.mode != DuckMode::Walk {
            (wanted.vx, wanted.vy, wanted.yaw_rate) = (0., 0., 0.);
        }
        wanted.mode = next;
        self.applied.approach(wanted, seconds);
        self.applied.mode = next;
    }
}

/// One tick's state for a screen or a log.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DuckTelemetry {
    pub time_us: u64,
    pub mode: DuckMode,
    pub stop: Option<StopCause>,
    pub roll_pitch_yaw: [f32; 3],
    pub gyro_rad_s: [f32; 3],
    /// The command in force.
    pub command: DuckCommand,
    pub joints: [JointReading; JOINTS],
    /// Joints whose answer was lost this tick.
    pub silent_joints: u32,
}

impl DuckTelemetry {
    pub fn new(brain: &DuckBrain, senses: &Senses, joints: &[JointReading; JOINTS], silent_joints: u32) -> Self {
        Self {
            time_us: senses.now_us,
            mode: brain.mode(),
            stop: brain.stop_cause(),
            roll_pitch_yaw: roll_pitch_yaw(senses.imu.quat_wxyz),
            gyro_rad_s: senses.imu.gyro_rad_s,
            command: brain.applied,
            joints: *joints,
            silent_joints,
        }
    }

    /// The whole-body numbers by name; joints go by their own names in [`Self::joints`].
    pub fn channels(&self) -> impl Iterator<Item = (&'static str, f32)> {
        let [roll, pitch, yaw] = self.roll_pitch_yaw;
        let peak = self.joints.iter().fold(0f32, |most, joint| most.max(joint.torque_nm.abs()));
        let own = [("roll", roll), ("pitch", pitch), ("yaw", yaw), ("peak_torque_nm", peak), ("silent_joints", self.silent_joints as f32)];
        own.into_iter().chain(self.command.channels())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TICK: f32 = 0.02;

    fn senses(now_us: u64) -> Senses {
        Senses {
            now_us,
            imu: ImuSample { orientation_us: Some(now_us), gyro_us: Some(now_us), ..Default::default() },
            fallen: false,
            silent_ticks: 0,
            servo_alert: false,
            pose_error_rad: 0.,
        }
    }

    /// Runs `ticks` with the same command and returns the modes passed through.
    fn run(brain: &mut DuckBrain, command: DuckCommand, now_us: &mut u64, ticks: usize) -> Vec<DuckMode> {
        let mut modes = vec![brain.mode()];
        for _ in 0..ticks {
            *now_us += 20_000;
            brain.command(command, *now_us).unwrap();
            brain.tick(&senses(*now_us), TICK);
            if modes.last() != Some(&brain.mode()) {
                modes.push(brain.mode());
            }
        }
        modes
    }

    #[test]
    fn modes_are_passed_one_at_a_time() {
        let (mut brain, mut now) = (DuckBrain::default(), 0);
        let walk = DuckCommand { vx: 0.1, mode: DuckMode::Walk, ..Default::default() };
        assert_eq!(run(&mut brain, walk, &mut now, 40), [DuckMode::Idle, DuckMode::Stand, DuckMode::Walk]);
        assert_eq!(brain.applied().vx, 0.1);
        assert_eq!(run(&mut brain, DuckCommand::default(), &mut now, 1), [DuckMode::Walk], "it slows down first");
        assert_eq!(run(&mut brain, DuckCommand::default(), &mut now, 40), [DuckMode::Walk, DuckMode::Stand, DuckMode::Idle]);
        // A stop stays until it is reset, and leaves the duck limp.
        assert_eq!(run(&mut brain, DuckCommand { mode: DuckMode::EmergencyStop, ..walk }, &mut now, 1), [DuckMode::Idle, DuckMode::EmergencyStop]);
        assert_eq!((brain.mode(), brain.stop_cause()), (DuckMode::EmergencyStop, Some(StopCause::Requested)));
        assert_eq!(run(&mut brain, walk, &mut now, 40), [DuckMode::EmergencyStop]);
        brain.reset();
        brain.tick(&senses(now), TICK);
        assert_eq!((brain.mode(), brain.stop_cause()), (DuckMode::Limp, None));
        assert_eq!(run(&mut brain, walk, &mut now, 3), [DuckMode::Limp, DuckMode::Idle, DuckMode::Stand, DuckMode::Walk]);
        let limp = DuckCommand { mode: DuckMode::Limp, ..Default::default() };
        assert_eq!(run(&mut brain, limp, &mut now, 1), [DuckMode::Walk, DuckMode::Limp]);
    }

    #[test]
    fn it_does_not_rise_until_it_can() {
        let mut brain = DuckBrain::default();
        brain.command(DuckCommand { mode: DuckMode::Walk, ..Default::default() }, 0).unwrap();
        brain.tick(&Senses { pose_error_rad: 1., ..senses(0) }, TICK);
        assert_eq!(brain.mode(), DuckMode::Idle);
        let leaning = ImuSample { quat_wxyz: [0.9, 0.436, 0., 0.], ..senses(0).imu };
        brain.tick(&Senses { imu: leaning, ..senses(0) }, TICK);
        assert_eq!(brain.mode(), DuckMode::Idle);
        let zero_quat = ImuSample { quat_wxyz: [0., 0., 0., 0.], ..senses(0).imu };
        brain.tick(&Senses { imu: zero_quat, ..senses(0) }, TICK);
        assert_eq!(brain.mode(), DuckMode::Idle, "zero quaternion must not look upright");
        let nan_gyro = ImuSample { gyro_rad_s: [f32::NAN, 0., 0.], ..senses(0).imu };
        brain.tick(&Senses { imu: nan_gyro, ..senses(0) }, TICK);
        assert_eq!(brain.mode(), DuckMode::Idle, "non-finite gyro must not enter Stand");
        for unmeasured in [ImuSample { orientation_us: None, ..senses(0).imu }, ImuSample { gyro_us: None, ..senses(0).imu }] {
            brain.tick(&Senses { imu: unmeasured, ..senses(0) }, TICK);
            assert_eq!(brain.mode(), DuckMode::Idle, "both must have been measured: {unmeasured:?}");
        }
        brain.tick(&senses(0), TICK);
        assert_eq!(brain.mode(), DuckMode::Stand);
    }

    #[test]
    fn faults_stop_it() {
        let walking = || {
            let (mut brain, mut now) = (DuckBrain::default(), 0);
            run(&mut brain, DuckCommand { mode: DuckMode::Walk, ..Default::default() }, &mut now, 5);
            assert_eq!(brain.mode(), DuckMode::Walk);
            (brain, now)
        };
        for (cause, change) in [
            (StopCause::Fell, (|s| s.fallen = true) as fn(&mut Senses)),
            (StopCause::ServoLost, |s| s.silent_ticks = 5),
            (StopCause::ServoFault, |s| s.servo_alert = true),
            (StopCause::ImuLost, |s| s.imu.orientation_us = Some(s.now_us - 40_001)),
            (StopCause::ImuLost, |s| s.imu.gyro_us = Some(s.now_us - 40_001)),
            (StopCause::ImuLost, |s| s.imu.orientation_us = None),
        ] {
            let (mut brain, now) = walking();
            let mut senses = senses(now + 20_000);
            change(&mut senses);
            brain.tick(&senses, TICK);
            assert_eq!(brain.stop_cause(), Some(cause));
            assert!(!brain.mode().has_torque());
            brain.stop(StopCause::Requested);
            assert_eq!(brain.stop_cause(), Some(cause), "the first cause stays");
        }
        // One late sample is none either.
        let (mut brain, now) = walking();
        let mut late = senses(now + 40_000);
        late.imu.orientation_us = Some(now);
        brain.tick(&late, TICK);
        assert_eq!(brain.stop_cause(), None);
        // Silence from the operator is no fault: the duck stops walking and stands.
        let (mut brain, now) = walking();
        for tick in 0..60 {
            brain.tick(&senses(now + tick * 20_000), TICK);
        }
        assert_eq!(brain.mode(), DuckMode::Stand);
    }

    #[test]
    fn channels_are_limited_in_range_and_rate() {
        let mut command = DuckCommand { mode: DuckMode::Walk, ..Default::default() };
        command.set("vx", 9.).unwrap();
        command.set("head_yaw", -9.).unwrap();
        command.set("beak_open", 1.).unwrap();
        assert_eq!((command.vx, command.head_yaw), (0.15, -0.9));
        assert_eq!(command.set("vx", f32::NAN), Err(CommandError::NotFinite("vx")));
        assert_eq!(command.set("tail", 1.), Err(CommandError::UnknownChannel("tail".into())));
        let (mut brain, mut now) = (DuckBrain::default(), 0);
        let mut last = *brain.applied();
        for _ in 0..60 {
            run(&mut brain, command, &mut now, 1);
            for ((after, before), (name, _, _, rate)) in brain.applied().channels().iter().zip(last.channels()).zip(CHANNELS) {
                assert!((after.1 - before.1).abs() <= rate * TICK + 1e-6, "{name}");
            }
            last = *brain.applied();
        }
        assert_eq!((last.vx, last.head_yaw, last.beak_open), (0.15, -0.9, 1.));
        // A stop goes through even in a command that is refused.
        let broken = DuckCommand { vx: f32::NAN, mode: DuckMode::EmergencyStop, ..Default::default() };
        assert_eq!(brain.command(broken, now), Err(CommandError::NotFinite("vx")));
        assert_eq!(brain.mode(), DuckMode::EmergencyStop);
        assert!(DuckMode::ALL.iter().all(|&mode| DuckMode::from_name(mode.name()) == Some(mode)));
    }

    #[test]
    fn telemetry_is_a_snapshot() {
        let brain = DuckBrain::default();
        let mut joints = [JointReading::default(); JOINTS];
        joints[3].torque_nm = -0.3;
        let telemetry = DuckTelemetry::new(&brain, &senses(40), &joints, 2);
        let channel = |name| telemetry.channels().find(|c| c.0 == name).map(|c| c.1);
        assert_eq!((telemetry.time_us, telemetry.mode, channel("pitch")), (40, DuckMode::Idle, Some(0.)));
        assert_eq!((channel("peak_torque_nm"), channel("silent_joints"), channel("vx")), (Some(0.3), Some(2.), Some(0.)));
    }
}
