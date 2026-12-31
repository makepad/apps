//! The policies the stock robot ships with, run as they were trained: one observation of 61 numbers,
//! fourteen actions, scaled and smoothed into joint targets. One walks and stands, the others sit it
//! down, pick from the ground, kick and roll, and hand back to the first.
//!
//! After construction nothing here allocates.

use crate::cad::{Joint, DEFAULT_POSE};
use crate::control::CONTROL_PERIOD;
use crate::dynamixel::JointReading;
use crate::imu::{normalized, projected_gravity, ImuSample};
use crate::policy::{MlpPolicy, PolicyError, PolicyScratch};
use crate::JOINTS;
use std::f32::consts::TAU;
use std::fmt;

/// The policies' joints in their order, which is not [`Joint::ALL`]'s.
pub const POLICY_JOINTS: [Joint; JOINTS] = [
    Joint::LeftHipYaw,
    Joint::LeftHipRoll,
    Joint::LeftHipPitch,
    Joint::LeftKnee,
    Joint::LeftAnkle,
    Joint::NeckPitch,
    Joint::HeadPitch,
    Joint::HeadYaw,
    Joint::HeadRoll,
    Joint::RightHipYaw,
    Joint::RightHipRoll,
    Joint::RightHipPitch,
    Joint::RightKnee,
    Joint::RightAnkle,
];

/// The standing pose that actions and joint positions are relative to, in the policies' order and in
/// the robot's own joint angles: its right leg turns against its left.
pub const DEFAULT_JOINT_POS: [f32; JOINTS] = [0., -0.087, -0.458, -0.005, 0.453, 0.349, 0.349, 0., 0., 0., 0.087, 0.458, 0.005, -0.453];

/// Where each part of the observation starts. Joints come in [`POLICY_JOINTS`]'s order.
pub mod observation61 {
    use crate::JOINTS;
    /// rad/s, body frame.
    pub const GYRO: usize = 0;
    /// Down in the body frame, a unit vector.
    pub const GRAVITY: usize = 3;
    /// From the standing pose, rad.
    pub const POSITION: usize = 6;
    /// rad/s.
    pub const VELOCITY: usize = POSITION + JOINTS;
    /// The policy's last output, before scaling and smoothing.
    pub const LAST_ACTION: usize = VELOCITY + JOINTS;
    /// Three numbers whose meaning is the policy's own: a speed, a posture or a phase.
    pub const COMMAND: usize = LAST_ACTION + JOINTS;
    /// Neck pitch, head pitch, yaw and roll.
    pub const HEAD: usize = COMMAND + 3;
    /// x, y, z, roll, pitch and yaw of the body.
    pub const BODY: usize = HEAD + 4;
    pub const SIZE: usize = BODY + 6;
}
const _: () = assert!(observation61::SIZE == 61);

pub type Observation61 = [f32; observation61::SIZE];

/// How the joints of a body in [`Joint::ALL`]'s order and angles are the policies' joints.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JointAxisMap {
    pub policy_to_joint: [Joint; JOINTS],
    /// 1, or -1 for a joint whose angle runs against the policies'. In the policies' order, as are the
    /// two below.
    pub axis_sign: [f32; JOINTS],
    /// The policies' angles in the standing pose.
    pub default_pos: [f32; JOINTS],
    /// The body's own angles in the same pose.
    pub standing: [f32; JOINTS],
}
const _: () = assert!(size_of::<JointAxisMap>() <= 288 && !std::mem::needs_drop::<JointAxisMap>());

impl JointAxisMap {
    /// The robot, and [`crate::alpha::body`] in the simulator: its own angles, only in another order.
    pub const fn real_hardware() -> Self {
        Self { policy_to_joint: POLICY_JOINTS, axis_sign: [1.; JOINTS], default_pos: DEFAULT_JOINT_POS, standing: DEFAULT_JOINT_POS }
    }

    /// The drawn duck of [`crate::cad`], whose legs are alike and whose knees bend forwards. The
    /// policies keep it standing, but its legs are not the ones they know: it does not get up from the
    /// floor, whatever the signs. That takes [`crate::alpha::body`].
    pub fn sim_cad() -> Self {
        // Every joint turns the way the robot's does, so a positive action straightens the left knee
        // here and bends it there. Balancing goes by that: with knees that bend alike it falls.
        let axis_sign = [-1., 1., 1., -1., 1., -1., 1., 1., -1., -1., 1., -1., 1., -1.];
        Self { policy_to_joint: POLICY_JOINTS, axis_sign, default_pos: DEFAULT_JOINT_POS, standing: POLICY_JOINTS.map(|joint| DEFAULT_POSE[joint as usize]) }
    }

    /// Whether it is a map at all: every joint once, each turning one way or the other, no angle that is
    /// no number.
    pub fn check(&self) -> Result<(), PolicySetError> {
        let joints = self.policy_to_joint.iter().fold(0u32, |seen, &joint| seen | 1 << joint as u32);
        if joints != (1 << JOINTS) - 1 {
            return Err(PolicySetError::Map("joints"));
        }
        if self.axis_sign.iter().any(|sign| sign.abs() != 1.) {
            return Err(PolicySetError::Map("signs"));
        }
        if self.default_pos.iter().chain(&self.standing).any(|angle| !angle.is_finite()) {
            return Err(PolicySetError::Map("standing pose"));
        }
        Ok(())
    }

    /// The standing pose in [`Joint::ALL`]'s order, as [`crate::fall_recovery`] takes it.
    pub fn standing_pose(&self) -> [f32; JOINTS] {
        self.to_joints(&self.default_pos)
    }

    /// The policies' angles as the body's, in [`Joint::ALL`]'s order.
    pub fn to_joints(&self, policy: &[f32; JOINTS]) -> [f32; JOINTS] {
        let mut out = [0.; JOINTS];
        for (i, joint) in self.policy_to_joint.into_iter().enumerate() {
            out[joint as usize] = self.standing[i] + self.axis_sign[i] * (policy[i] - self.default_pos[i]);
        }
        out
    }

    /// The body's angles as the policies'. The other way round from [`Self::to_joints`].
    pub fn to_policy(&self, joints: &[f32; JOINTS]) -> [f32; JOINTS] {
        std::array::from_fn(|i| self.default_pos[i] + self.axis_sign[i] * (joints[self.policy_to_joint[i] as usize] - self.standing[i]))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum PolicySlot {
    /// Walks as told, and stands and gets up when told nothing.
    Walk,
    Stand,
    SitStand,
    GroundPick,
    KickLeft,
    KickRight,
    Roulade,
}

/// How long a policy runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PolicyKind {
    /// Until another is asked for.
    Perpetual,
    /// Sits until told to rise; rising takes `ramp_s` and settling after it `unwind_s`.
    Scripted { ramp_s: f32, unwind_s: f32 },
    /// Once. With a period, its command is a phase that goes from 0 to `end_phase` meanwhile.
    Episodic { duration_s: f32, phase_period_s: Option<f32>, end_phase: f32 },
}

impl PolicySlot {
    pub const COUNT: usize = 7;
    pub const ALL: [PolicySlot; Self::COUNT] =
        [PolicySlot::Walk, PolicySlot::Stand, PolicySlot::SitStand, PolicySlot::GroundPick, PolicySlot::KickLeft, PolicySlot::KickRight, PolicySlot::Roulade];

    pub fn name(self) -> &'static str {
        match self {
            PolicySlot::Walk => "walk",
            PolicySlot::Stand => "stand",
            PolicySlot::SitStand => "sitstand",
            PolicySlot::GroundPick => "ground_pick",
            PolicySlot::KickLeft => "kick_left",
            PolicySlot::KickRight => "kick_right",
            PolicySlot::Roulade => "roulade",
        }
    }

    /// The times the shipped set is trained with.
    pub fn kind(self) -> PolicyKind {
        let once = |duration_s| PolicyKind::Episodic { duration_s, phase_period_s: None, end_phase: 1. };
        match self {
            PolicySlot::Walk | PolicySlot::Stand => PolicyKind::Perpetual,
            PolicySlot::SitStand => PolicyKind::Scripted { ramp_s: 2., unwind_s: 1. },
            PolicySlot::GroundPick => PolicyKind::Episodic { duration_s: 2.8, phase_period_s: Some(4.), end_phase: 0.7 },
            PolicySlot::KickLeft | PolicySlot::KickRight => once(0.5),
            PolicySlot::Roulade => once(1.),
        }
    }

    /// The share of its action the policy is run with. Not what its file says, which is the training's.
    pub fn action_scale(self) -> f32 {
        if self == PolicySlot::Walk { 0.9 } else { 1. }
    }

    /// Position P Gain to run it at.
    pub fn gain(self) -> u16 {
        if self == PolicySlot::Stand { STANDING_GAIN } else { WALKING_GAIN }
    }
}

const WALKING_GAIN: u16 = 200;
const STANDING_GAIN: u16 = 160;
/// How much of the way to a new target the smoothed one goes each step, as in training.
const HEAD_LOWPASS: f32 = 0.5;
const LEGS_LOWPASS: f32 = 0.7;
const _: () = assert!(HEAD_LOWPASS > 0. && HEAD_LOWPASS <= 1. && LEGS_LOWPASS > 0. && LEGS_LOWPASS <= 1.);
/// The supply that the actions are scaled for, and the range that a measured one is believed in.
const NOMINAL_V: f32 = 7.4;
const SUPPLY_V: [f32; 2] = [6., 9.5];

/// Why a policy is not one for this set, or did not act.
#[derive(Clone, Debug, PartialEq)]
pub enum PolicySetError {
    /// It does not take 61 numbers or does not give fourteen.
    Size { expected: usize, got: usize },
    /// Its file names other joints, another pose or another observation than this set's.
    Metadata(&'static str),
    /// These of a [`JointAxisMap`] make no sense.
    Map(&'static str),
    /// A share of the action that is not above zero, or no number.
    ActionScale(f32),
    /// The action asks this joint for an angle beyond all numbers.
    GoalNotFinite(Joint),
    /// There is no policy in the slot.
    Empty(PolicySlot),
    /// Another one-shot is under way.
    Busy(PolicySlot),
    Policy(PolicyError),
}

impl fmt::Display for PolicySetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Size { expected, got } => write!(f, "the policy has {got} inputs or outputs where {expected} are needed"),
            Self::Metadata(what) => write!(f, "the policy is trained with other {what}"),
            Self::Map(what) => write!(f, "the joint map's {what} make no sense"),
            Self::ActionScale(scale) => write!(f, "an action cannot be scaled by {scale}"),
            Self::GoalNotFinite(joint) => write!(f, "the policy's goal for {} is not finite", joint.name()),
            Self::Empty(slot) => write!(f, "no {} policy is loaded", slot.name()),
            Self::Busy(slot) => write!(f, "{} is still under way", slot.name()),
            Self::Policy(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for PolicySetError {}

impl From<PolicyError> for PolicySetError {
    fn from(error: PolicyError) -> Self {
        Self::Policy(error)
    }
}

/// A policy that is known to fit the robot, and how it is run.
#[derive(Clone, Debug)]
pub struct Alpha61Policy {
    policy: MlpPolicy,
    pub kind: PolicyKind,
    action_scale: f32,
    pub gain: u16,
}

impl Alpha61Policy {
    /// The share of its action it is run with, from now on.
    pub fn set_action_scale(&mut self, scale: f32) -> Result<(), PolicySetError> {
        if !(scale.is_finite() && scale > 0.) {
            return Err(PolicySetError::ActionScale(scale));
        }
        self.action_scale = scale;
        Ok(())
    }

    /// Refuses a policy of another shape, or whose file says that it is for something else. A file that
    /// says nothing is taken by its shape.
    pub fn new(slot: PolicySlot, policy: MlpPolicy) -> Result<Self, PolicySetError> {
        for (expected, got) in [(observation61::SIZE, policy.input_size()), (JOINTS, policy.output_size())] {
            if expected != got {
                return Err(PolicySetError::Size { expected, got });
            }
        }
        const OBSERVED: [&str; 8] = ["base_ang_vel", "projected_gravity", "joint_pos", "joint_vel", "actions", "command", "head_command", "body_command"];
        let said = policy.metadata();
        if !said.joint_names.is_empty() && !said.joint_names.iter().eq(POLICY_JOINTS.iter().map(|joint| joint.name())) {
            return Err(PolicySetError::Metadata("joints"));
        }
        let pose = &said.default_joint_pos;
        if !pose.is_empty() && (pose.len() != JOINTS || pose.iter().zip(DEFAULT_JOINT_POS).any(|(a, b)| (a - b).abs() > 1e-3)) {
            return Err(PolicySetError::Metadata("standing pose"));
        }
        if !said.observation_names.is_empty() && said.observation_names != OBSERVED {
            return Err(PolicySetError::Metadata("observations"));
        }
        // Each leaves out the commands it is not trained with, from the last on.
        const COMMANDS: [&str; 3] = ["twist", "head_pose", "body_pose"];
        if said.command_names.len() > COMMANDS.len() || said.command_names.iter().zip(COMMANDS).any(|(a, b)| a != b) {
            return Err(PolicySetError::Metadata("commands"));
        }
        Ok(Self { policy, kind: slot.kind(), action_scale: slot.action_scale(), gain: slot.gain() })
    }
}

/// What the running policy is asked for. Each takes the parts it is trained with.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PolicyCommand {
    /// Forward and left in m/s, turning left in rad/s.
    pub twist: [f32; 3],
    /// Neck pitch, head pitch, yaw and roll from the standing pose, in rad.
    pub head: [f32; 4],
    /// The body's x, y, z in m and roll, pitch, yaw in rad, from the standing pose.
    pub body: [f32; 6],
}

/// What the servos are told in one control step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PolicyGoals {
    /// In [`Joint::ALL`]'s order, in the body's angles.
    pub goals: [f32; JOINTS],
    /// Position P Gain.
    pub gain: u16,
}

/// The shipped policies and the one that runs.
#[derive(Clone, Debug)]
pub struct PolicySet {
    map: JointAxisMap,
    policies: [Option<Alpha61Policy>; PolicySlot::COUNT],
    scratch: PolicyScratch,
    active: PolicySlot,
    /// Control steps since the active policy was asked for, or since a seated duck was told to rise.
    steps: u32,
    /// Told to rise from its seat.
    rising: bool,
    last_action: [f32; JOINTS],
    /// The smoothed targets, in the policies' order and angles.
    targets: [f32; JOINTS],
}

fn control_steps(seconds: f32) -> u32 {
    (seconds / CONTROL_PERIOD).round() as u32
}

impl PolicySet {
    /// The set with the policy that everything else hands back to.
    pub fn new(map: JointAxisMap, walk: MlpPolicy) -> Result<Self, PolicySetError> {
        map.check()?;
        let scratch = walk.scratch();
        let mut set = Self {
            map,
            policies: std::array::from_fn(|_| None),
            scratch,
            active: PolicySlot::Walk,
            steps: 0,
            rising: false,
            last_action: [0.; JOINTS],
            targets: map.default_pos,
        };
        set.load(PolicySlot::Walk, walk)?;
        Ok(set)
    }

    /// Puts a policy in its slot. On an error the slot keeps what it had.
    pub fn load(&mut self, slot: PolicySlot, policy: MlpPolicy) -> Result<(), PolicySetError> {
        let policy = Alpha61Policy::new(slot, policy)?;
        self.scratch.fit(&policy.policy);
        self.policies[slot as usize] = Some(policy);
        Ok(())
    }

    /// The policy in a slot, to run it otherwise than the shipped set does.
    pub fn policy_mut(&mut self, slot: PolicySlot) -> Option<&mut Alpha61Policy> {
        self.policies[slot as usize].as_mut()
    }

    /// The map it was made with, which [`Self::new`] has checked.
    pub fn map(&self) -> &JointAxisMap {
        &self.map
    }

    pub fn active(&self) -> PolicySlot {
        self.active
    }

    /// The running policy goes over on purpose: no fall ([`crate::fall_recovery::LimpFallController::tick`]).
    pub fn tumbles(&self) -> bool {
        self.active == PolicySlot::Roulade
    }

    fn switch(&mut self, slot: PolicySlot) {
        (self.active, self.steps, self.rising) = (slot, 0, false);
    }

    /// Asks for a policy. [`PolicySlot::SitStand`] sits a standing duck down, and has a seated one rise.
    /// Walking or standing is asked for from the seat by rising first. One-shots start from standing
    /// or walking only, and run to their end.
    pub fn request(&mut self, slot: PolicySlot) -> Result<(), PolicySetError> {
        if self.policies[slot as usize].is_none() {
            return Err(PolicySetError::Empty(slot));
        }
        match (self.active, slot) {
            (PolicySlot::SitStand, PolicySlot::SitStand) => (self.rising, self.steps) = (!self.rising, 0),
            (PolicySlot::SitStand, PolicySlot::Walk | PolicySlot::Stand) => {
                if !self.rising {
                    (self.rising, self.steps) = (true, 0);
                }
            }
            (PolicySlot::Walk | PolicySlot::Stand, _) => {
                if slot != self.active {
                    self.switch(slot);
                }
            }
            (busy, _) => return Err(PolicySetError::Busy(busy)),
        }
        Ok(())
    }

    /// Back to walking from the standing pose, with whatever ran before forgotten: after a fall, or when
    /// the joints were moved by something else.
    pub fn restart(&mut self) {
        self.switch(PolicySlot::Walk);
        (self.last_action, self.targets) = ([0.; JOINTS], self.map.default_pos);
    }

    /// The command as the active policy is trained to read it.
    fn command(&self, asked: &PolicyCommand) -> PolicyCommand {
        let PolicyCommand { twist, head, body } = *asked;
        match self.active {
            PolicySlot::Walk | PolicySlot::Stand => PolicyCommand { twist, head, body },
            PolicySlot::SitStand => PolicyCommand { twist: [if self.rising { 0. } else { 1. }, 0., 0.], head, ..Default::default() },
            slot => {
                let kind = self.policies[slot as usize].as_ref().map(|policy| policy.kind);
                let Some(PolicyKind::Episodic { phase_period_s: Some(period), end_phase, .. }) = kind else { return PolicyCommand::default() };
                let (sine, cosine) = ((self.steps as f32 * CONTROL_PERIOD / period).min(end_phase) * TAU).sin_cos();
                PolicyCommand { twist: [sine, cosine, 0.], ..Default::default() }
            }
        }
    }

    /// What the active policy sees now. `joints` are in [`Joint::ALL`]'s order.
    pub fn observation(&self, asked: &PolicyCommand, imu: &ImuSample, joints: &[JointReading; JOINTS]) -> Observation61 {
        let mut out = [0.; observation61::SIZE];
        let mut put = |start: usize, values: &[f32]| out[start..start + values.len()].copy_from_slice(values);
        let positions = self.map.to_policy(&joints.map(|joint| joint.position_rad));
        let command = self.command(asked);
        put(observation61::GYRO, &imu.gyro_rad_s);
        // Without a direction there is no observation: the policy refuses it.
        put(observation61::GRAVITY, &normalized(imu.quat_wxyz).map_or([f32::NAN; 3], projected_gravity));
        put(observation61::POSITION, &std::array::from_fn::<_, JOINTS, _>(|i| positions[i] - self.map.default_pos[i]));
        put(observation61::VELOCITY, &std::array::from_fn::<_, JOINTS, _>(|i| self.map.axis_sign[i] * joints[self.map.policy_to_joint[i] as usize].velocity_rad_s));
        put(observation61::LAST_ACTION, &self.last_action);
        put(observation61::COMMAND, &command.twist);
        put(observation61::HEAD, &command.head);
        put(observation61::BODY, &command.body);
        out
    }

    /// One control step: the active policy's goals. `supply_v` is the battery's smoothed voltage where it
    /// is known: servos push by their supply, so on a weak one the actions grow. After an error nothing
    /// has moved on, and there are no goals to send.
    pub fn tick(&mut self, asked: &PolicyCommand, imu: &ImuSample, joints: &[JointReading; JOINTS], supply_v: Option<f32>) -> Result<PolicyGoals, PolicySetError> {
        let observation = self.observation(asked, imu, joints);
        let Some(Alpha61Policy { policy, kind, action_scale, gain }) = &self.policies[self.active as usize] else { return Err(PolicySetError::Empty(self.active)) };
        let mut action = [0.; JOINTS];
        policy.eval(&observation, &mut action, &mut self.scratch)?;
        let [low, high] = SUPPLY_V;
        let supply = supply_v.filter(|v| v.is_finite()).map_or(NOMINAL_V, |v| v.clamp(low, high));
        let (scale, gain, kind) = (action_scale * NOMINAL_V / supply, *gain, *kind);
        let mut targets = self.targets;
        for (i, joint) in self.map.policy_to_joint.into_iter().enumerate() {
            let share = if joint as usize >= Joint::NeckPitch as usize { HEAD_LOWPASS } else { LEGS_LOWPASS };
            targets[i] += share * (self.map.default_pos[i] + scale * action[i] - targets[i]);
        }
        let goals = self.map.to_joints(&targets);
        // Finite actions may still scale past all numbers, and one such target would stay for good.
        if let Some(&joint) = self.map.policy_to_joint.iter().enumerate().find(|&(i, &joint)| !(targets[i].is_finite() && goals[joint as usize].is_finite())).map(|(_, joint)| joint) {
            return Err(PolicySetError::GoalNotFinite(joint));
        }
        (self.targets, self.last_action) = (targets, action);
        self.steps = self.steps.saturating_add(1);
        let over = match kind {
            PolicyKind::Perpetual => false,
            PolicyKind::Scripted { ramp_s, unwind_s } => self.rising && self.steps >= control_steps(ramp_s + unwind_s),
            PolicyKind::Episodic { duration_s, .. } => self.steps >= control_steps(duration_s),
        };
        if over {
            // The next one goes on from these targets and this action.
            self.switch(PolicySlot::Walk);
        }
        Ok(PolicyGoals { goals, gain })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::onnx_writer::{elu_network, model, node, tensor, with_metadata, Attr, Store};

    /// A policy whose actions are `gain` times the observation from `first` on.
    fn echo(first: usize, gain: f32) -> MlpPolicy {
        let mut weights = vec![0.; JOINTS * observation61::SIZE];
        (0..JOINTS.min(observation61::SIZE - first)).for_each(|i| weights[i * observation61::SIZE + first + i] = gain);
        let nodes = [node("Gemm", &["obs", "w"], "act", &[("transB", Attr::I(1))])];
        MlpPolicy::from_onnx(&model(&nodes, &[tensor("w", &[JOINTS as i64, observation61::SIZE as i64], &weights, Store::Raw)], Some(61))).unwrap()
    }

    /// Every slot filled, each showing its command as its first three actions.
    fn full(map: JointAxisMap) -> PolicySet {
        let mut set = PolicySet::new(map, echo(observation61::COMMAND, 1.)).unwrap();
        PolicySlot::ALL[1..].iter().for_each(|&slot| set.load(slot, echo(observation61::COMMAND, 1.)).unwrap());
        set
    }

    fn upright() -> ImuSample {
        ImuSample { quat_wxyz: [1., 0., 0., 0.], ..Default::default() }
    }

    fn at_rest(map: &JointAxisMap) -> [JointReading; JOINTS] {
        map.standing_pose().map(|position_rad| JointReading { position_rad, ..Default::default() })
    }

    #[test]
    fn the_maps_turn_angles_both_ways() {
        let real = JointAxisMap::real_hardware();
        let standing = real.standing_pose();
        for (joint, angle) in [(Joint::LeftHipPitch, -0.458), (Joint::RightHipPitch, 0.458), (Joint::NeckPitch, 0.349), (Joint::HeadYaw, 0.), (Joint::RightAnkle, -0.453)] {
            assert_eq!(standing[joint as usize], angle);
        }
        let cad = JointAxisMap::sim_cad();
        assert_eq!(cad.standing_pose(), DEFAULT_POSE);
        for map in [real, cad] {
            let angles: [f32; JOINTS] = std::array::from_fn(|i| (i as f32 * 1.7).sin());
            let back = map.to_joints(&map.to_policy(&angles));
            assert!(back.iter().zip(angles).all(|(a, b)| (a - b).abs() < 1e-6), "{back:?}");
        }
        // A pose that is the same on both sides is so on the drawn duck, too.
        let mut bent = DEFAULT_JOINT_POS;
        (bent[3], bent[12]) = (0.5, -0.5);
        let drawn = cad.to_joints(&bent);
        assert!((drawn[Joint::LeftKnee as usize] - 0.495).abs() < 1e-6 && (drawn[Joint::LeftKnee as usize] - drawn[Joint::RightKnee as usize]).abs() < 1e-6, "{drawn:?}");
    }

    #[test]
    fn the_observation_is_laid_out_as_trained() {
        let mut set = full(JointAxisMap::real_hardware());
        set.last_action = std::array::from_fn(|i| i as f32 * 0.01);
        // Nose down by a third of a right angle.
        let imu = ImuSample { quat_wxyz: [15f32.to_radians().cos(), 0., 15f32.to_radians().sin(), 0.], gyro_rad_s: [1., 2., 3.], ..Default::default() };
        let mut joints = at_rest(&set.map);
        joints[Joint::RightKnee as usize].position_rad += 0.25;
        joints[Joint::NeckPitch as usize].velocity_rad_s = 7.;
        let asked = PolicyCommand { twist: [0.1, 0.2, 0.3], head: [1., 2., 3., 4.], body: [5., 6., 7., 8., 9., 10.] };
        let seen = set.observation(&asked, &imu, &joints);
        assert_eq!(seen[..3], [1., 2., 3.]);
        assert!(seen[3..6].iter().zip([0.5, 0., -0.75f32.sqrt()]).all(|(a, b)| (a - b).abs() < 1e-6), "{:?}", &seen[3..6]);
        let only = |at: usize, value: f32| -> [f32; JOINTS] { std::array::from_fn(|i| if i == at { value } else { 0. }) };
        assert!(seen[6..20].iter().zip(only(12, 0.25)).all(|(a, b)| (a - b).abs() < 1e-6), "{:?}", &seen[6..20]);
        assert_eq!(seen[20..34], only(5, 7.));
        assert_eq!(seen[34..48], set.last_action);
        assert_eq!(seen[48..], [0.1, 0.2, 0.3, 1., 2., 3., 4., 5., 6., 7., 8., 9., 10.]);
        // On the drawn duck the right hip's pitch runs the other way.
        let set = full(JointAxisMap::sim_cad());
        let mut joints = at_rest(&set.map);
        joints[Joint::RightHipPitch as usize] = JointReading { position_rad: -0.25, velocity_rad_s: 2., ..Default::default() };
        let seen = set.observation(&asked, &upright(), &joints);
        assert_eq!((seen[6 + 11], seen[20 + 11]), (-0.25, -2.));
    }

    #[test]
    fn actions_are_scaled_and_smoothed_into_goals() {
        let mut set = full(JointAxisMap::real_hardware());
        // Every joint is asked for one rad.
        set.load(PolicySlot::Walk, echo(observation61::POSITION, 4.)).unwrap();
        let mut joints = at_rest(&set.map);
        joints.iter_mut().for_each(|joint| joint.position_rad += 0.25);
        let standing = set.map.standing_pose();
        let mut tick = |supply| {
            let PolicyGoals { goals, gain } = set.tick(&PolicyCommand::default(), &upright(), &joints, supply).unwrap();
            assert_eq!(gain, 200);
            [Joint::LeftKnee, Joint::RightAnkle, Joint::HeadYaw].map(|joint| goals[joint as usize] - standing[joint as usize])
        };
        let near = |got: [f32; 3], legs: f32, head: f32| assert!(got.iter().zip([legs, legs, head]).all(|(a, b)| (a - b).abs() < 1e-5), "{got:?}");
        near(tick(None), 0.9 * 0.7, 0.9 * 0.5);
        near(tick(None), 0.9 * (1. - 0.3 * 0.3), 0.9 * 0.75);
        (0..40).for_each(|_| _ = tick(Some(7.4)));
        near(tick(Some(f32::NAN)), 0.9, 0.9);
        (0..40).for_each(|_| _ = tick(Some(3.)));
        near(tick(Some(6.)), 0.9 * 7.4 / 6., 0.9 * 7.4 / 6.);
        // No direction, no goals, and nothing remembered of it.
        let before = (set.targets, set.last_action);
        let lost = ImuSample { quat_wxyz: [0.; 4], ..Default::default() };
        assert!(matches!(set.tick(&PolicyCommand::default(), &lost, &joints, None), Err(PolicySetError::Policy(PolicyError::NonFiniteValue { .. }))));
        assert_eq!((set.targets, set.last_action), before);
        set.restart();
        assert_eq!((set.targets, set.last_action), (DEFAULT_JOINT_POS, [0.; JOINTS]));
    }

    #[test]
    fn a_goal_beyond_all_numbers_changes_nothing() {
        let mut set = full(JointAxisMap::real_hardware());
        let joints = at_rest(&set.map);
        // On the last step of a kick, so that handing back would show too.
        set.load(PolicySlot::KickLeft, echo(observation61::GYRO, 1.)).unwrap();
        set.policy_mut(PolicySlot::KickLeft).unwrap().set_action_scale(0.9).unwrap();
        set.request(PolicySlot::KickLeft).unwrap();
        let turning = |rate| ImuSample { gyro_rad_s: [0., rate, 0.], ..upright() };
        (0..24).for_each(|_| _ = set.tick(&PolicyCommand::default(), &turning(0.1), &joints, Some(6.)).unwrap());
        let state = |set: &PolicySet| (set.targets, set.last_action, set.steps, set.active, set.rising);
        let before = state(&set);
        for rate in [f32::MAX, f32::MIN] {
            assert_eq!(set.tick(&PolicyCommand::default(), &turning(rate), &joints, Some(6.)), Err(PolicySetError::GoalNotFinite(Joint::LeftHipRoll)));
            assert_eq!(state(&set), before);
        }
        let next = set.tick(&PolicyCommand::default(), &turning(0.), &joints, Some(6.)).unwrap();
        assert!(next.goals.iter().all(|goal| goal.abs() < 1.), "{next:?}");
        assert_eq!((set.active(), set.steps), (PolicySlot::Walk, 0));
    }

    #[test]
    fn maps_and_scales_that_make_no_sense_are_refused() {
        let good = JointAxisMap::real_hardware();
        let (mut twice, mut sign, mut pose, mut standing) = (good, good, good, good);
        twice.policy_to_joint[0] = Joint::LeftKnee;
        sign.axis_sign[3] = f32::NAN;
        pose.default_pos[2] = f32::INFINITY;
        standing.standing[13] = f32::NAN;
        for (map, what) in [(twice, "joints"), (sign, "signs"), (pose, "standing pose"), (standing, "standing pose")] {
            assert_eq!(PolicySet::new(map, echo(0, 1.)).map(|_| ()), Err(PolicySetError::Map(what)));
        }
        assert_eq!((good.check(), JointAxisMap::sim_cad().check()), (Ok(()), Ok(())));
        let mut set = full(good);
        let policy = set.policy_mut(PolicySlot::Walk).unwrap();
        for scale in [0., -1., f32::NAN, f32::INFINITY] {
            assert!(matches!(policy.set_action_scale(scale), Err(PolicySetError::ActionScale(_))));
        }
        assert_eq!(policy.action_scale, 0.9);
    }

    /// Runs until the set walks again and returns the commands each step's policy was shown.
    fn run(set: &mut PolicySet, slot: PolicySlot, limit: usize) -> Vec<[f32; 3]> {
        let joints = at_rest(&set.map);
        let asked = PolicyCommand { twist: [0.1, 0., 0.], head: [0.5; 4], body: [0.5; 6] };
        let mut shown = Vec::new();
        while set.active() == slot && shown.len() < limit {
            let seen = set.observation(&asked, &upright(), &joints);
            assert_eq!(seen[observation61::HEAD], if slot == PolicySlot::SitStand { 0.5 } else { 0. });
            assert_eq!(seen[observation61::BODY..], [0.; 6], "only walking and standing steer the body");
            set.tick(&asked, &upright(), &joints, None).unwrap();
            shown.push([0, 1, 2].map(|i| set.last_action[i]));
        }
        shown
    }

    #[test]
    fn it_sits_and_rises() {
        let mut set = full(JointAxisMap::real_hardware());
        set.request(PolicySlot::SitStand).unwrap();
        assert_eq!(run(&mut set, PolicySlot::SitStand, 500), [[1., 0., 0.]; 500], "it sits until told");
        assert_eq!(set.request(PolicySlot::KickLeft), Err(PolicySetError::Busy(PolicySlot::SitStand)));
        set.request(PolicySlot::Walk).unwrap();
        run(&mut set, PolicySlot::SitStand, 60);
        // Asked again it goes on rising; two seconds to rise and one to settle.
        set.request(PolicySlot::Walk).unwrap();
        assert_eq!(run(&mut set, PolicySlot::SitStand, 500), [[0.; 3]; 90]);
        assert_eq!(set.active(), PolicySlot::Walk);
        // Down, up, and down again before it is up.
        (0..3).for_each(|_| set.request(PolicySlot::SitStand).unwrap());
        assert_eq!(run(&mut set, PolicySlot::SitStand, 200), [[1., 0., 0.]; 200]);
    }

    #[test]
    fn one_shots_run_once_and_hand_back() {
        let mut set = full(JointAxisMap::real_hardware());
        for (slot, steps) in [(PolicySlot::GroundPick, 140), (PolicySlot::KickLeft, 25), (PolicySlot::KickRight, 25), (PolicySlot::Roulade, 50)] {
            set.request(slot).unwrap();
            assert_eq!(set.request(PolicySlot::Walk), Err(PolicySetError::Busy(slot)));
            assert_eq!(set.tumbles(), slot == PolicySlot::Roulade);
            let targets = set.targets;
            let shown = run(&mut set, slot, 500);
            assert_eq!((shown.len(), set.active()), (steps, PolicySlot::Walk), "{slot:?}");
            assert_ne!(targets, set.targets);
            if slot == PolicySlot::GroundPick {
                assert_eq!(shown[0], [0., 1., 0.]);
                assert!((shown[50][0] - 1.).abs() < 1e-6 && shown[50][1].abs() < 1e-6, "a quarter of four seconds: {:?}", shown[50]);
            } else {
                assert_eq!(shown[0], [0.; 3]);
            }
            // Walking goes on from where the one-shot left the targets.
            let targets = set.targets;
            set.tick(&PolicyCommand::default(), &upright(), &at_rest(&set.map), None).unwrap();
            assert!((0..JOINTS).all(|i| (set.targets[i] - targets[i]).abs() <= 0.7 * (targets[i] - DEFAULT_JOINT_POS[i]).abs() + 1e-6));
        }
        // A restart ends any of them.
        set.request(PolicySlot::Roulade).unwrap();
        set.restart();
        assert_eq!(set.active(), PolicySlot::Walk);
        set.request(PolicySlot::Stand).unwrap();
        assert_eq!(set.tick(&PolicyCommand::default(), &upright(), &at_rest(&set.map), None).unwrap().gain, 160);
    }

    #[test]
    fn only_policies_for_this_robot_are_taken() {
        let load = |bytes: &[u8]| PolicySet::new(JointAxisMap::real_hardware(), MlpPolicy::from_onnx(bytes).unwrap()).map(|_| ());
        let good = elu_network(&[61, 8, 14], 1.);
        assert_eq!(load(&good), Ok(()));
        assert_eq!(load(&elu_network(&[53, 8, 14], 1.)), Err(PolicySetError::Size { expected: 61, got: 53 }));
        assert_eq!(load(&elu_network(&[61, 8, 12], 1.)), Err(PolicySetError::Size { expected: 14, got: 12 }));
        let names = POLICY_JOINTS.map(Joint::name).join(",");
        let pose = DEFAULT_JOINT_POS.map(|v| format!("{v:.3}")).join(",");
        let observed = "base_ang_vel,projected_gravity,joint_pos,joint_vel,actions,command,head_command,body_command";
        let said = |names: &str, pose: &str, observed: &str| load(&with_metadata(good.clone(), &[("joint_names", names), ("default_joint_pos", pose), ("observation_names", observed)]));
        assert_eq!(said(&names, &pose, observed), Ok(()));
        assert_eq!(said(&Joint::ALL.map(Joint::name).join(","), &pose, observed), Err(PolicySetError::Metadata("joints")));
        assert_eq!(said(&names, &pose.replace("0.349", "0.0"), observed), Err(PolicySetError::Metadata("standing pose")));
        assert_eq!(said(&names, &pose, "projected_gravity,base_ang_vel"), Err(PolicySetError::Metadata("observations")));
        for (commands, fits) in [("twist", true), ("twist,head_pose,body_pose", true), ("head_pose", false), ("twist,head_pose,body_pose,more", false)] {
            let expected = if fits { Ok(()) } else { Err(PolicySetError::Metadata("commands")) };
            assert_eq!(load(&with_metadata(good.clone(), &[("command_names", commands)])), expected);
        }
        let mut set = PolicySet::new(JointAxisMap::real_hardware(), echo(0, 1.)).unwrap();
        assert_eq!(set.request(PolicySlot::Roulade), Err(PolicySetError::Empty(PolicySlot::Roulade)));
        // A wider policy than the first makes the shared buffers grow.
        set.load(PolicySlot::KickLeft, MlpPolicy::from_onnx(&elu_network(&[61, 200, 14], 0.1)).unwrap()).unwrap();
        set.request(PolicySlot::KickLeft).unwrap();
        set.tick(&PolicyCommand::default(), &upright(), &at_rest(&set.map), None).unwrap();
    }
}
