//! The duck's 50 Hz control step, the same in the simulator and on the robot: sensor readings in,
//! an observation, a controller (a trained policy or the built-in gait), limited joint goals out.
//! After construction nothing here allocates.

use crate::behavior::{DuckBrain, DuckMode, DuckTelemetry, Senses, StopCause};
use crate::cad::{Duck, Joint, DEFAULT_POSE};
use crate::dynamixel::{DxlError, JointReading, JointServo, ServoBus, ServoTransport};
use crate::imu::{projected_gravity, FallDetector, ImuSample};
use crate::policy::{MlpPolicy, PolicyError, PolicyScratch};
use crate::JOINTS;
use std::f32::consts::TAU;

/// Seconds between control steps.
pub const CONTROL_PERIOD: f32 = 0.02;

/// Where each part of the observation starts. Joints come in [`Joint::ALL`]'s order.
pub mod observation {
    use crate::JOINTS;
    /// Down in the body frame, a unit vector.
    pub const GRAVITY: usize = 0;
    /// rad/s, body frame.
    pub const GYRO: usize = 3;
    /// Forward, left (m/s) and turning left (rad/s).
    pub const COMMAND: usize = 6;
    /// From the default pose, rad.
    pub const POSITION: usize = 9;
    /// rad/s.
    pub const VELOCITY: usize = POSITION + JOINTS;
    /// The controller's last output, before limits.
    pub const LAST_ACTION: usize = VELOCITY + JOINTS;
    /// Sine and cosine of the gait's phase while walking, zeros while standing.
    pub const PHASE: usize = LAST_ACTION + JOINTS;
    pub const SIZE: usize = PHASE + 2;
}

pub type Observation = [f32; observation::SIZE];

/// Joint goal = default pose + this many rad per unit of action.
pub const ACTION_SCALE: f32 = 0.5;

/// Turns an observation into the fourteen actions.
pub trait Controller {
    fn act(&mut self, observation: &Observation, action: &mut [f32; JOINTS]) -> Result<(), PolicyError>;

    /// Gait cycles (two steps) a second: the speed of the phase it is shown while walking.
    fn gait_hz(&self) -> f32 {
        2.
    }
}

/// A trained policy as the controller.
pub struct PolicyController {
    policy: MlpPolicy,
    scratch: PolicyScratch,
}

impl PolicyController {
    /// Refuses a policy that does not take the duck's observation or give its actions.
    pub fn new(policy: MlpPolicy) -> Result<Self, PolicyError> {
        for (expected, got) in [(observation::SIZE, policy.input_size()), (JOINTS, policy.output_size())] {
            if expected != got {
                return Err(PolicyError::BufferSize { expected, got });
            }
        }
        Ok(Self { scratch: policy.scratch(), policy })
    }
}

impl Controller for PolicyController {
    fn act(&mut self, observation: &Observation, action: &mut [f32; JOINTS]) -> Result<(), PolicyError> {
        self.policy.eval(observation, action, &mut self.scratch)
    }
}

/// The built-in gait: feet stepped along fixed curves by the phase, legs solved from them, and the
/// body's lean and rates fed back into ankles, hips and foot placement. It needs no training and
/// stands wherever no policy is loaded.
#[derive(Clone, Copy, Debug)]
pub struct GaitController {
    thigh_m: f32,
    shin_m: f32,
    /// Gait cycles a second.
    pub gait_hz: f32,
    /// How high a foot lifts.
    pub lift_m: f32,
    /// Ankle and hip rad per rad of lean and per rad/s.
    pub pitch_gain: [f32; 2],
    pub roll_gain: [f32; 2],
    /// Foot placement ahead per rad/s of pitching.
    pub step_gain_s: f32,
    /// Hip roll towards the standing foot.
    pub sway_rad: f32,
    /// Where the feet sit from under the hips.
    pub foot_forward_m: f32,
}

impl GaitController {
    pub fn new(duck: &Duck) -> Self {
        let length = |joint: Joint| -duck.joints[joint as usize].origin_m[2] as f32;
        Self {
            thigh_m: length(Joint::LeftKnee),
            shin_m: length(Joint::LeftAnkle),
            gait_hz: 3.1,
            lift_m: 0.008,
            pitch_gain: [0.6, 0.09],
            roll_gain: [-0.65, -0.025],
            step_gain_s: 0.0065,
            sway_rad: -0.09,
            foot_forward_m: -0.011,
        }
    }

    /// Hip pitch, knee and ankle that put a level foot at `forward`, `down` from the hip.
    fn leg(&self, forward: f32, down: f32) -> [f32; 3] {
        let (a, b) = (self.thigh_m, self.shin_m);
        let reach = forward.hypot(down).clamp((a - b).abs() + 1e-4, a + b - 1e-4);
        let knee = ((reach * reach - a * a - b * b) / (2. * a * b)).clamp(-1., 1.).acos();
        let hip = (-forward).atan2(down) - (b * knee.sin()).atan2(a + b * knee.cos());
        [hip, knee, -hip - knee]
    }
}

impl Controller for GaitController {
    fn act(&mut self, observation: &Observation, action: &mut [f32; JOINTS]) -> Result<(), PolicyError> {
        let at = |start: usize, i: usize| observation[start + i];
        // Small angles: nose down is positive pitch, leaning right is positive roll.
        let (pitch, roll) = (at(observation::GRAVITY, 0), -at(observation::GRAVITY, 1));
        let (roll_rate, pitch_rate) = (at(observation::GYRO, 0), at(observation::GYRO, 1));
        let [vx, vy, turn] = [0, 1, 2].map(|i| at(observation::COMMAND, i));
        let (sine, cosine) = (at(observation::PHASE, 0), at(observation::PHASE, 1));
        let walking = sine != 0. || cosine != 0.;
        let [knee_a, knee_b] = [DEFAULT_POSE[2], DEFAULT_POSE[2] + DEFAULT_POSE[3]];
        let height = self.thigh_m * knee_a.cos() + self.shin_m * knee_b.cos();
        let mut goals = DEFAULT_POSE;
        let lean = self.pitch_gain[0] * pitch + self.pitch_gain[1] * pitch_rate;
        let tip = self.roll_gain[0] * roll + self.roll_gain[1] * roll_rate;
        for (leg, side) in [(0, 1.), (JOINTS_PER_LEG, -1.)] {
            // The left foot swings in the first half of the cycle, the right in the second.
            let swing = if walking { (side * sine).max(0.) } else { 0. };
            // From 1 at the front of the stride to -1 at its back; the swing brings it forward again.
            let along = if walking { -side * cosine } else { 0. };
            let half_period = 0.5 / self.gait_hz;
            let forward = self.foot_forward_m + along * vx * half_period / 2. + self.step_gain_s * swing * pitch_rate;
            let [hip, knee, ankle] = self.leg(forward, height - self.lift_m * swing);
            let sideways = along * vy * half_period / 2. / height;
            let sway = if walking { self.sway_rad * sine } else { 0. };
            goals[leg] = along * turn * half_period / 2.;
            goals[leg + 1] = sideways + sway - tip;
            goals[leg + 2] = hip + 0.3 * lean;
            goals[leg + 3] = knee;
            goals[leg + 4] = ankle + lean;
        }
        for i in 0..JOINTS {
            action[i] = (goals[i] - DEFAULT_POSE[i]) / ACTION_SCALE;
        }
        Ok(())
    }

    fn gait_hz(&self) -> f32 {
        self.gait_hz
    }
}

const JOINTS_PER_LEG: usize = 5;

/// The control step's state. `tick` is all the simulator and the robot call.
pub struct DuckControl<C> {
    pub brain: DuckBrain,
    pub controller: C,
    servos: [JointServo; JOINTS],
    fall: FallDetector,
    joints: [JointReading; JOINTS],
    /// The last goals sent; they follow the joints while the torque is off.
    goals: [f32; JOINTS],
    last_action: [f32; JOINTS],
    /// Cycles, 0 to 1.
    phase: f32,
    silent_ticks: u32,
    /// Every joint has answered once.
    started: bool,
    /// No goal was sent yet since the servos were resumed: the first one is gentle in every mode.
    waking: bool,
    pub telemetry: DuckTelemetry,
}

impl<C: Controller> DuckControl<C> {
    pub fn new(servos: [JointServo; JOINTS], controller: C) -> Self {
        Self {
            brain: DuckBrain::default(),
            controller,
            servos,
            fall: FallDetector::new(0.8, 100_000),
            joints: [JointReading::default(); JOINTS],
            goals: DEFAULT_POSE,
            last_action: [0.; JOINTS],
            phase: 0.,
            silent_ticks: 0,
            started: false,
            waking: false,
            telemetry: DuckTelemetry::default(),
        }
    }

    /// Stops the duck for a reason that is found after its step.
    fn stop(&mut self, cause: StopCause) {
        self.brain.stop(cause);
        (self.telemetry.mode, self.telemetry.stop, self.telemetry.command) = (self.brain.mode(), self.brain.stop_cause(), *self.brain.applied());
    }

    fn observation(&self, imu: &ImuSample) -> Observation {
        let mut out = [0.; observation::SIZE];
        let mut put = |start: usize, values: &[f32]| out[start..start + values.len()].copy_from_slice(values);
        let command = self.brain.applied();
        put(observation::GRAVITY, &projected_gravity(imu.quat_wxyz));
        put(observation::GYRO, &imu.gyro_rad_s);
        put(observation::COMMAND, &[command.vx, command.vy, command.yaw_rate]);
        put(observation::POSITION, &std::array::from_fn::<_, JOINTS, _>(|i| self.joints[i].position_rad - DEFAULT_POSE[i]));
        put(observation::VELOCITY, &self.joints.map(|joint| joint.velocity_rad_s));
        put(observation::LAST_ACTION, &self.last_action);
        if self.brain.mode() == DuckMode::Walk {
            let (sine, cosine) = (self.phase * TAU).sin_cos();
            put(observation::PHASE, &[sine, cosine]);
        }
        out
    }

    /// One control step. Returns the joints' goals, or `None` where the torque must be off.
    /// A joint that did not answer keeps its last reading.
    pub fn tick(&mut self, now_us: u64, imu: &ImuSample, readings: &[Option<JointReading>; JOINTS]) -> Option<&[f32; JOINTS]> {
        let silent = readings.iter().filter(|reading| reading.is_none()).count() as u32;
        if !self.started {
            // The first goals start from where the joints are, so nothing moves before all are known.
            if silent > 0 {
                let senses = Senses { now_us, imu: *imu, fallen: false, silent_ticks: self.silent_ticks, servo_alert: false, pose_error_rad: 0. };
                self.telemetry = DuckTelemetry::new(&self.brain, &senses, &self.joints, silent);
                return None;
            }
            self.goals = std::array::from_fn(|i| readings[i].map_or(DEFAULT_POSE[i], |reading| reading.position_rad));
            self.started = true;
        }
        self.silent_ticks = if silent == 0 { 0 } else { self.silent_ticks.saturating_add(1) };
        for (joint, reading) in self.joints.iter_mut().zip(readings) {
            *joint = reading.unwrap_or(*joint);
        }
        let servo_alert = self.joints.iter().any(|joint| joint.alert);
        let pose_error_rad = self.joints.iter().zip(DEFAULT_POSE).fold(0f32, |most, (joint, rest)| most.max((joint.position_rad - rest).abs()));
        let senses = Senses { now_us, imu: *imu, fallen: self.fall.update(imu), silent_ticks: self.silent_ticks, servo_alert, pose_error_rad };
        let before = self.brain.mode();
        self.brain.tick(&senses, CONTROL_PERIOD);
        let mode = self.brain.mode();
        if mode != before && !before.is_balancing() {
            self.last_action = [0.; JOINTS];
        }
        self.phase = if mode == DuckMode::Walk { (self.phase + self.controller.gait_hz() * CONTROL_PERIOD).fract() } else { 0. };
        let mut action = [0.; JOINTS];
        if mode.is_balancing() {
            let observation = self.observation(imu);
            // The error itself was made while running; its kind is the stop's cause.
            if self.controller.act(&observation, &mut action).is_err() {
                self.brain.stop(StopCause::PolicyFailed);
            }
        }
        if self.brain.mode().has_torque() {
            self.last_action = action;
            let command = *self.brain.applied();
            let mut head = [0.; JOINTS];
            for (joint, angle) in [(Joint::HeadPitch, command.head_pitch), (Joint::HeadYaw, command.head_yaw), (Joint::HeadRoll, command.head_roll)] {
                head[joint as usize] = angle;
            }
            // Gentle homing speed while settling into DEFAULT_POSE so boot never kicks folded legs.
            const IDLE_MAX_RAD_S: f32 = 1.2;
            let gentle = self.waking || self.brain.mode() == DuckMode::Idle;
            for (i, servo) in self.servos.iter().enumerate() {
                let goal = DEFAULT_POSE[i] + ACTION_SCALE * action[i] + head[i];
                let capped = if gentle { JointServo { max_rad_s: servo.max_rad_s.min(IDLE_MAX_RAD_S), ..*servo } } else { *servo };
                match capped.limit_goal(goal, self.goals[i], CONTROL_PERIOD) {
                    Some(goal) => self.goals[i] = goal,
                    None => self.brain.stop(StopCause::PolicyFailed),
                }
            }
        }
        self.telemetry = DuckTelemetry::new(&self.brain, &senses, &self.joints, silent);
        if self.brain.mode().has_torque() {
            return Some(&self.goals);
        }
        self.goals = self.joints.map(|joint| joint.position_rad);
        None
    }
}

/// The control step on a servo bus: the whole robot but its IMU.
pub struct Robot<T, C> {
    pub bus: ServoBus<T>,
    pub control: DuckControl<C>,
    torque: bool,
}

impl<T: ServoTransport, C: Controller> Robot<T, C> {
    /// Sets the servos up, holding the pose they are in.
    pub fn start(mut bus: ServoBus<T>, controller: C, position_p_gain: u16) -> Result<Self, DxlError> {
        bus.enable(position_p_gain)?;
        let control = DuckControl::new(bus.joints, controller);
        Ok(Self { bus, control, torque: true })
    }

    /// Lets the servos go. If the port does not take that, the duck stops, and lets go again every
    /// tick; either way it wakes only through [`ServoBus::resume`].
    pub fn release(&mut self) -> Result<(), DxlError> {
        self.torque = false;
        let released = self.bus.release();
        if released.is_err() {
            self.control.stop(StopCause::ServoFault);
        }
        released
    }

    /// The joints move on from the goals that their servos were last sent.
    fn go_on_from_sent(&mut self) {
        self.control.goals = std::array::from_fn(|i| self.bus.health[i].goal_rad);
    }

    /// Reads the joints, thinks, and sends the goals. When the port itself fails the servos' own
    /// watchdog lets them go. When the torque cannot be taken up again the duck stops, limp.
    pub fn tick(&mut self, now_us: u64, imu: &ImuSample) -> Result<(), DxlError> {
        let started_us = self.bus.transport.busy_us();
        let readings = self.bus.read_joints()?;
        let mut sent = Ok(());
        match self.control.tick(now_us, imu, &readings) {
            Some(goals) => {
                if self.torque {
                    sent = self.bus.write_goals(goals);
                    if sent.is_ok() {
                        self.control.waking = false;
                    } else {
                        self.go_on_from_sent();
                    }
                } else {
                    if let Err(error) = self.bus.resume() {
                        self.control.stop(StopCause::ServoFault);
                        return Err(error);
                    }
                    // The joints hold the pose they were found in now.
                    self.go_on_from_sent();
                    (self.torque, self.control.waking) = (true, true);
                }
                sent = sent.and_then(|()| self.bus.write_beak(self.control.brain.applied().beak_open, CONTROL_PERIOD));
            }
            // Every tick: one lost packet must not leave a servo pushing.
            None => self.release()?,
        }
        // Whatever became of the goals: a joint may have lost its torque meanwhile.
        if self.bus.poll_health()?.is_some() {
            // A joint does not push although it should, or the beak takes its goals: no balancing on
            // that, not for one step more.
            self.control.stop(StopCause::ServoFault);
            self.release()?;
        }
        self.bus.stats.bus_load_pct = (self.bus.transport.busy_us() - started_us) as f32 * 1e-4 / CONTROL_PERIOD;
        sent
    }
}
