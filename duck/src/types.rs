//! What the daemons and the screen pass each other: plain copies, without locks or allocations.
use crate::link::{FaceReflexState, SkillRequest, Telemetry, TofFrame, TOF_ZONES};
use fab_microduck::behavior::{DuckMode, StopCause};
use fab_microduck::cad::DEFAULT_POSE;
use fab_microduck::dynamixel::{xl330, BusStats, ServoHealth};
use fab_microduck::imu::ImuSample;
use fab_microduck::policy_set::JointAxisMap;
use fab_microduck::sim::{FootContact, LinkPose, LINK_POSES};
use fab_microduck::{JOINTS, SERVOS};
use std::time::Instant;

/// A duck that heard no drive command for this long stops walking.
pub const DEADMAN_MS: u64 = 500;
/// The joints in the order of [`DuckSnapshot::servo_health`], the beak last.
pub const JOINT_NAMES: [&str; SERVOS] = [
    "L hip yaw", "L hip roll", "L hip pitch", "L knee", "L ankle", "R hip yaw", "R hip roll", "R hip pitch", "R knee", "R ankle",
    "Neck pitch", "Head pitch", "Head yaw", "Head roll", "Beak",
];
/// Control steps shown in the sparklines: 2.56 s of them.
pub const HISTORY: usize = 128;
pub const EMOTIONS: usize = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DuckSource {
    #[default]
    Sim,
    LiveLink,
}

/// Where the duck is between a fall and standing again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FallRecoveryBadge {
    /// Standing, or ready to; the fall guard watches.
    #[default]
    Armed,
    /// Nobody watches for falls: it is not standing yet, or goes over on purpose.
    Disarmed,
    /// On its way down, its joints already soft.
    Falling,
    Limp,
    /// Moving slowly to the resting pose.
    PoseRamp,
    /// Trying to get up, and which try it is.
    StandUpRetry(u8),
    /// Gave up getting up, and waits to be put on its feet.
    Parked,
    /// Something failed: torque off until it is asked for again.
    Stopped,
}

impl FallRecoveryBadge {
    pub fn name(self) -> &'static str {
        match self {
            Self::Armed => "standing",
            Self::Disarmed => "not guarded",
            Self::Falling => "falling",
            Self::Limp => "limp",
            Self::PoseRamp | Self::StandUpRetry(_) => "getting up",
            Self::Parked => "waits for a hand",
            Self::Stopped => "stopped",
        }
    }

    pub fn is_getting_up(self) -> bool {
        matches!(self, Self::PoseRamp | Self::StandUpRetry(_))
    }
}

/// The mode and the model of the built-in gait, which has no policy.
pub const NO_POLICY: [&str; 2] = ["procedural", "none (procedural)"];

/// The simulated robot's trained policies. Which one runs is in its [`Telemetry`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PolicyStatus {
    /// Files in the models folder that hold a policy for this robot, and those that are broken or for
    /// something else.
    pub loaded: u8,
    pub refused: u8,
    /// How long the policy thinks, in us, over the last steps.
    pub eval_us: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(usize)]
pub enum Emotion {
    #[default]
    Neutral,
    Happy,
    Curious,
    Alert,
    Sleepy,
    Excited,
    HeadTilt,
    Celebrate,
}

impl Emotion {
    pub const ALL: [Self; EMOTIONS] = [Self::Neutral, Self::Happy, Self::Curious, Self::Alert, Self::Sleepy, Self::Excited, Self::HeadTilt, Self::Celebrate];

    pub fn name(self) -> &'static str {
        ["Neutral", "Happy", "Curious", "Alert", "Sleepy", "Excited", "Head tilt", "Celebrate"][self as usize]
    }
}

/// Something the person at the screen should know about what they asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Notice {
    #[default]
    None,
    /// The skill needs a trained policy that was not found.
    NeedsPolicy(SkillRequest),
    /// The models folder has no policies to walk with.
    NoPolicies,
    /// This skill is still under way.
    Busy(SkillRequest),
    /// The operator's stop holds: nothing moves before Init, or Get Up, which begins with it.
    Stopped,
    /// The duck must stand for this skill.
    MustStand,
    /// It could not get up by itself.
    CannotGetUp,
    ServoFault,
    /// The robot answered that it cannot do this kind of command.
    Refused(u8),
    Connecting,
    CannotReach,
    LinkLost,
    /// The link is there, but the robot tells no state.
    NoState,
    /// What answered does not speak DuckLink, or another version of it.
    WrongProtocol,
}

/// How far the operator's emergency stop is. Init takes it back, or the operator with
/// [`crate::daemon::Worker::clear_stop`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OperatorStop {
    #[default]
    None,
    /// The robot was not told yet: there is no link.
    Unsent,
    /// It was told, and has not said that it stopped.
    Unconfirmed,
    Holds,
}

/// The newest state of a duck, whichever it is.
#[derive(Clone, Copy, Debug)]
pub struct DuckSnapshot {
    /// Counts the control steps published; the screen redraws when it changes.
    pub step: u64,
    pub source: DuckSource,
    pub link_poses: [LinkPose; LINK_POSES],
    pub foot_contacts: [FootContact; 8],
    /// Left and right, in N.
    pub foot_loads: [f64; 2],
    pub com_world: [f64; 3],
    pub servo_health: [ServoHealth; SERVOS],
    /// The servos' currents in mA: measured on a robot, from the torque in the simulator.
    pub current_ma: [f32; SERVOS],
    /// What it runs, how it is driven and how it fares.
    pub telemetry: Telemetry,
    /// It is the stock robot's body, whose knees bend backwards, and not the drawn duck's.
    pub is_stock_body: bool,
    pub bus_stats: BusStats,
    pub body_imu: ImuSample,
    pub head_imu: ImuSample,
    pub tof_dist_mm: [u16; TOF_ZONES],
    pub tof_status: [u8; TOF_ZONES],
    /// When these ranges came; `None` while there are none. It also tells one frame from the next.
    pub tof_at: Option<Instant>,
    /// Where the head was when it measured them.
    pub tof_head: LinkPose,
    pub battery_v: f32,
    /// Zero when not measured.
    pub cpu_temp_c: f32,
    pub fallen: bool,
    pub limp: bool,
    pub picked_up: bool,
    pub mode: DuckMode,
    pub stop: Option<StopCause>,
    pub operator_stop: OperatorStop,
    pub recovery: FallRecoveryBadge,
    pub skill: Option<SkillRequest>,
    pub policy: PolicyStatus,
    pub notice: Notice,
    pub loop_hz: f32,
    /// How late the last control step began, in us.
    pub jitter_us: f32,
    pub missed_ticks: u32,
    /// 0 closed to 1 open, as measured.
    pub beak_open: f32,
    pub flashlight_rgb: [u8; 3],
    /// How loud the microphone hears it and how loud the voice is here, RMS from 0 to 1. The screen fills
    /// these in; `None` while no microphone is open.
    pub mic_rms: Option<f32>,
    pub spk_rms: f32,
    pub emotion_weights: [f32; EMOTIONS],
    /// The body's lean, rad, and how far the joints' goals are from the resting pose, rad RMS.
    pub obs_ring: [f32; HISTORY],
    pub action_ring: [f32; HISTORY],
    /// Where the oldest entry of both rings is.
    pub ring_start: u16,
    pub waypoint: Option<[f32; 2]>,
    pub ball: [f32; 3],
    pub connected: bool,
    /// Counts the times a robot began to answer. A stick held since before does not count for it.
    pub session: u32,
    /// The robot plays what it is given to say, and its microphone can be opened. Neither counts any more
    /// once it has refused it.
    pub has_speaker: bool,
    pub has_mic: bool,
    /// A robot on its stock system: it is not driven from here, and takes no pose of its body and its beak.
    pub is_bridge: bool,
    /// How many channels its microphone sends now, 0 while it is closed.
    pub mic_channels: u8,
    /// What its own eyes see. `None` until it was called by its name: the robot tells it only from then on.
    pub face_reflex: Option<FaceReflexState>,
}
const _: () = assert!(size_of::<DuckSnapshot>() <= 8192 && !std::mem::needs_drop::<DuckSnapshot>());

impl DuckSnapshot {
    pub fn new(source: DuckSource) -> Self {
        Self {
            step: 0,
            source,
            link_poses: [LinkPose { pos: [0.; 3], quat: [1., 0., 0., 0.] }; LINK_POSES],
            foot_contacts: [FootContact { point: [0.; 3], force: [0.; 3] }; 8],
            foot_loads: [0.; 2],
            com_world: [0.; 3],
            servo_health: [ServoHealth::default(); SERVOS],
            current_ma: [0.; SERVOS],
            telemetry: Telemetry::default(),
            is_stock_body: source == DuckSource::LiveLink,
            bus_stats: BusStats::default(),
            body_imu: ImuSample::default(),
            head_imu: ImuSample::default(),
            tof_dist_mm: [0; TOF_ZONES],
            tof_status: [TOF_NO_TARGET; TOF_ZONES],
            tof_at: None,
            tof_head: LinkPose { pos: [0.; 3], quat: [1., 0., 0., 0.] },
            battery_v: 0.,
            cpu_temp_c: 0.,
            fallen: false,
            limp: false,
            picked_up: false,
            mode: DuckMode::Limp,
            stop: None,
            operator_stop: OperatorStop::None,
            recovery: FallRecoveryBadge::Armed,
            skill: None,
            policy: PolicyStatus::default(),
            notice: Notice::None,
            loop_hz: 0.,
            jitter_us: 0.,
            missed_ticks: 0,
            beak_open: 0.,
            flashlight_rgb: [0; 3],
            mic_rms: None,
            spk_rms: 0.,
            emotion_weights: [0.; EMOTIONS],
            obs_ring: [0.; HISTORY],
            action_ring: [0.; HISTORY],
            ring_start: 0,
            waypoint: None,
            ball: [0.; 3],
            connected: false,
            session: 0,
            has_speaker: false,
            is_bridge: false,
            has_mic: false,
            mic_channels: 0,
            face_reflex: None,
        }
    }

    /// New ranges, and where the head is that measured them.
    pub fn set_tof(&mut self, frame: &TofFrame, head: LinkPose) {
        (self.tof_dist_mm, self.tof_status, self.tof_at, self.tof_head) = (frame.dist_mm, frame.status, Some(Instant::now()), head);
    }

    /// What was near the duck before it was away says nothing about now.
    pub fn forget_tof(&mut self) {
        (self.tof_dist_mm, self.tof_status, self.tof_at) = ([0; TOF_ZONES], [TOF_NO_TARGET; TOF_ZONES], None);
    }

    /// Adds a control step to the sparklines.
    pub fn remember(&mut self, lean_rad: f32) {
        let rest = if self.is_stock_body { JointAxisMap::real_hardware().standing_pose() } else { DEFAULT_POSE };
        let goals = self.servo_health[..JOINTS].iter().zip(rest);
        let square = goals.map(|(servo, rest)| (servo.goal_rad - rest).powi(2)).sum::<f32>();
        let at = usize::from(self.ring_start);
        (self.obs_ring[at], self.action_ring[at]) = (lean_rad, (square / JOINTS as f32).sqrt());
        self.ring_start = ((at + 1) % HISTORY) as u16;
    }
}

/// A servo's current for its torque, in mA.
pub fn milliamps(torque_nm: f32) -> f32 {
    torque_nm / xl330::TORQUE_PER_AMP as f32 * 1e3
}

/// The depth sensor's codes for a valid range and for nothing in sight.
pub const TOF_VALID: u8 = 5;
pub const TOF_NO_TARGET: u8 = 255;

/// The sensor measured something there. Beside 5 and 9, a moving target comes back as 4, 6, 10, 12
/// or 13 with a distance that is still good.
pub fn tof_is_usable(status: u8) -> bool {
    matches!(status, 4 | TOF_VALID | 6 | 9 | 10 | 12 | 13)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SimSpeed {
    Paused,
    Quarter,
    #[default]
    Full,
}

/// What the screen asks of a duck. The emergency stop has a way of its own, see
/// [`crate::daemon::Worker::emergency_stop`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum UiCmd {
    Init,
    Enable,
    Relax,
    Drive(Stick),
    /// Neck, pitch, yaw, roll, rad.
    Head([f32; 4]),
    /// Height offset (m), roll, pitch (rad).
    BodyPose([f32; 3]),
    Beak(f32),
    Skill(SkillRequest),
    Flashlight([u8; 3]),
    /// The robot's own voice; the simulator's is played here.
    Quack,
    /// Discard audio already queued for playback.
    Hush,
    /// Somebody called the robot by its name: its own eyes look for whoever that was.
    WakeScan,
    /// A movement for the duck in that [`DuckSnapshot::session`] alone: it is dropped if that one was
    /// away since.
    Scoped(u32, Motion),
    // The simulator alone.
    Express(Emotion),
    WalkTo([f32; 2]),
    Shove,
    DropFront,
    DropBack,
    Reset,
    /// Reads the policies anew, and stands the duck up with what is found.
    LoadModels,
    Speed(SimSpeed),
    DropPerMille(u16),
    /// Pulls the servo's cable, or plugs it in again.
    ToggleServo(u8),
}

/// A movement asked for once, unlike the stick, which is held.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Motion {
    Enable,
    Head([f32; 4]),
    BodyPose([f32; 3]),
    Beak(f32),
    Skill(SkillRequest),
    WakeScan,
}

impl UiCmd {
    /// A movement asked for once, for that session alone; any other command as it is.
    pub fn scoped(self, session: u32) -> Self {
        let motion = match self {
            Self::Enable => Motion::Enable,
            Self::Head(head) => Motion::Head(head),
            Self::BodyPose(pose) => Motion::BodyPose(pose),
            Self::Beak(open) => Motion::Beak(open),
            Self::Skill(skill) => Motion::Skill(skill),
            Self::WakeScan => Motion::WakeScan,
            command => return command,
        };
        Self::Scoped(session, motion)
    }

    /// The command itself, whichever session it is for.
    pub fn unscoped(self) -> Self {
        match self {
            Self::Scoped(_, Motion::Enable) => Self::Enable,
            Self::Scoped(_, Motion::Head(head)) => Self::Head(head),
            Self::Scoped(_, Motion::BodyPose(pose)) => Self::BodyPose(pose),
            Self::Scoped(_, Motion::Beak(open)) => Self::Beak(open),
            Self::Scoped(_, Motion::Skill(skill)) => Self::Skill(skill),
            Self::Scoped(_, Motion::WakeScan) => Self::WakeScan,
            command => command,
        }
    }

    /// The duck pushes or walks for this one, so an emergency stop forbids it.
    pub fn moves(self) -> bool {
        match self {
            Self::Drive(stick) => stick.speeds != [0.; 3],
            Self::Enable | Self::Head(_) | Self::BodyPose(_) | Self::Beak(_) | Self::Skill(_) | Self::WakeScan | Self::Scoped(..) | Self::WalkTo(_) => true,
            _ => false,
        }
    }
}

/// How the drive stick was held at one moment. Repeated while it is meant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stick {
    /// Forward, left (m/s), turning left (rad/s).
    pub speeds: [f32; 3],
    pub at: Instant,
    /// The [`DuckSnapshot::session`] that whoever held it saw.
    pub session: u32,
}

impl Stick {
    pub fn now(speeds: [f32; 3], session: u32) -> Self {
        Self { speeds, at: Instant::now(), session }
    }
}

/// What a worker hands over besides snapshots.
pub enum Feed {
    /// What the robot's microphones hear at 16 kHz; two channels in turns, the left one first.
    /// `at` is when it came here, however late it is looked at.
    Mic { pcm: Vec<i16>, channels: u8, at: Instant },
}

/// The mean of the channels.
pub fn mono(mut pcm: Vec<i16>, channels: u8) -> Vec<i16> {
    if channels == 2 {
        let pairs = pcm.len() / 2;
        (0..pairs).for_each(|i| pcm[i] = ((i32::from(pcm[2 * i]) + i32::from(pcm[2 * i + 1])) / 2) as i16);
        pcm.truncate(pairs);
    }
    pcm
}
