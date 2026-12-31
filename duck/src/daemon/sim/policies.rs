//! The stock robot's body under the policies it ships with, run as the robot runs them: sensors, fall
//! watch, policy and servo bus in every control step. It goes limp in a fall and gets up by itself.
//!
//! The policies are files on this machine and no part of the repository. Loading allocates; a control
//! step does not.
use super::{Body, Power, Runs, State, Wish};
use crate::link::{PolicySlotInfo, ShortStr, SkillRequest};
use crate::types::{FallRecoveryBadge, Notice, PolicyStatus};
use fab_microduck::alpha;
use fab_microduck::behavior::{DuckMode, StopCause};
use fab_microduck::control::CONTROL_PERIOD;
use fab_microduck::dynamixel::{DxlError, JointReading, MockServoBus, ServoBus};
use fab_microduck::fall_recovery::{FallAction, FallRecoveryState, LimpFallController, RecoverySafety};
use fab_microduck::imu::projected_gravity;
use fab_microduck::policy::MlpPolicy;
use fab_microduck::policy_set::{Alpha61Policy, JointAxisMap, PolicyCommand, PolicyGoals, PolicySet, PolicySetError, PolicySlot};
use fab_microduck::sim::{Physics, Simulator};
use fab_microduck::JOINTS;
use std::fmt;
use std::io;
use std::path::Path;
use std::time::Instant;

/// The robot's servos are taken to hang on its battery, at 7.4 V; the simulated ones turn as on 5 V, so
/// they need this much more gain to push alike.
const SUPPLY: f32 = 7.4 / 5.;
/// The gain that the robot enables its servos with.
const GAIN: u16 = 200;
const ENABLE_GAIN: u16 = (GAIN as f32 * SUPPLY) as u16;
/// How fast the joints go to the resting pose before the policy has them, rad/s, and the gain there.
const IDLE_RAD_S: f32 = 1.2;
const IDLE_GAIN: u16 = 160;
/// How often a joint is asked in one control step. One that is silent stops the duck in that very step,
/// so on a line that loses packets the usual three tries are too few.
const ATTEMPTS: u32 = 8;
/// What the walking policy is asked for on its way to a place, in m/s and rad/s. Below about 0.25 m/s
/// and 1.2 rad/s it stands where it is.
const WALK_M_S: f32 = 0.4;
const TURN_RAD_S: f32 = 1.2;

/// The one that everything else hands back to: it walks, stands and gets up.
const WALK: &str = "velstand";
/// The others, by their files' names, and what the simulated duck does with them. Without a slot are the
/// other gait and those for skates, which the simulator has not: they are only checked.
const OTHERS: [(&str, Option<PolicySlot>); 10] = [
    ("alpha_stand", Some(PolicySlot::Stand)),
    ("alpha_sitstand", Some(PolicySlot::SitStand)),
    ("alpha_ground_pick", Some(PolicySlot::GroundPick)),
    ("ball_kick_left", Some(PolicySlot::KickLeft)),
    ("ball_kick_right", Some(PolicySlot::KickRight)),
    ("roulade", Some(PolicySlot::Roulade)),
    ("alpha_walking", None),
    ("roller", None),
    ("roller_crouch", None),
    ("roller_stand_up", None),
];

/// The file whose policy runs in a slot.
fn file_of<const N: usize>(slot: PolicySlot) -> ShortStr<N> {
    let mut file = ShortStr::of(OTHERS.iter().find(|(_, of)| *of == Some(slot)).map_or(WALK, |(name, _)| name));
    file.push(".onnx");
    file
}

/// The policies of a folder.
pub struct Loaded {
    set: PolicySet,
    /// Files that hold a policy for this robot, and those that do not.
    fit: u8,
    refused: u8,
    /// The files in the set's slots.
    files: [PolicySlotInfo; PolicySlot::COUNT],
}

/// Why a file gives no policy.
pub enum Refusal {
    Read(io::Error),
    Policy(String),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read(error) => error.fmt(f),
            Self::Policy(why) => f.write_str(why),
        }
    }
}

fn read(folder: &Path, name: &str) -> Result<MlpPolicy, Refusal> {
    let bytes = std::fs::read(folder.join(name).with_extension("onnx")).map_err(Refusal::Read)?;
    MlpPolicy::from_onnx(&bytes).map_err(|error| Refusal::Policy(error.to_string()))
}

impl Loaded {
    /// Every policy in the folder that is for this robot. A file that is missing leaves its skill out,
    /// one that is broken is told to `refuse` too. Without the walking policy there is no set.
    pub fn from_folder(folder: &Path, mut refuse: impl FnMut(&str, &Refusal)) -> Option<Self> {
        let not_for_us = |error: PolicySetError| Refusal::Policy(error.to_string());
        let walk = read(folder, WALK).and_then(|walk| PolicySet::new(JointAxisMap::real_hardware(), walk).map_err(not_for_us));
        let set = match walk {
            Ok(set) => set,
            Err(why) => {
                if !matches!(&why, Refusal::Read(error) if error.kind() == io::ErrorKind::NotFound) {
                    refuse(WALK, &why);
                }
                return None;
            }
        };
        let mut loaded = Self { set, fit: 1, refused: 0, files: Default::default() };
        loaded.files[PolicySlot::Walk as usize].model = file_of(PolicySlot::Walk);
        for (name, slot) in OTHERS {
            let taken = read(folder, name).and_then(|policy| match slot {
                Some(slot) => loaded.set.load(slot, policy).map_err(not_for_us),
                None => Alpha61Policy::new(PolicySlot::Walk, policy).map(|_| ()).map_err(not_for_us),
            });
            match taken {
                Ok(()) => {
                    loaded.fit += 1;
                    if let Some(slot) = slot {
                        loaded.files[slot as usize].model = file_of(slot);
                    }
                }
                Err(Refusal::Read(error)) if error.kind() == io::ErrorKind::NotFound => {}
                Err(why) => {
                    refuse(name, &why);
                    loaded.refused += 1;
                }
            }
        }
        Some(loaded)
    }
}

pub struct PolicyDuck {
    simulator: Simulator,
    bus: ServoBus<MockServoBus>,
    fall: LimpFallController,
    loaded: Loaded,
    power: Power,
    /// The servos have their torque.
    torque: bool,
    /// Asked to stand up, in the next step.
    asked_up: bool,
    /// Something failed. It lasts until Init, or until the duck is asked to get up and all is well.
    stop: Option<StopCause>,
    /// The joints' last readings.
    joints: [JointReading; JOINTS],
    walks: bool,
    /// A policy gave this step's goals, and which one. A skill's last step hands back to walking.
    thinks: bool,
    thinker: PolicySlot,
    /// The speeds it was given, and the gain sent with its goals.
    applied: [f32; 3],
    gain: u16,
    eval_us: f32,
}

impl PolicyDuck {
    pub fn new(loaded: Loaded) -> Result<Self, DxlError> {
        let (simulator, bus) = Self::fresh()?;
        Ok(Self {
            joints: found(&simulator),
            simulator, bus, loaded,
            fall: watching(),
            power: Power::Stand,
            torque: true,
            asked_up: false,
            stop: None,
            walks: false,
            thinks: false,
            thinker: PolicySlot::Walk,
            applied: [0.; 3],
            gain: GAIN,
            eval_us: 0.,
        })
    }

    /// The robot standing by its own pose, its servos holding that.
    fn fresh() -> Result<(Simulator, ServoBus<MockServoBus>), DxlError> {
        let (body, simulator) = (alpha::body(), alpha::init_sim(Physics::default()));
        let (servos, beak) = (body.servos(), body.beak_servo());
        let mut transport = MockServoBus::new(servos.iter().chain([&beak]).map(|servo| servo.id));
        servos.iter().zip(found(&simulator)).for_each(|(servo, reading)| transport.set_joint(servo, reading));
        transport.set_joint(&beak, JointReading::default());
        let mut bus = ServoBus::new(transport, servos).with_beak(beak);
        bus.fast_sync_read = true;
        bus.attempts = ATTEMPTS;
        bus.enable(ENABLE_GAIN)?;
        Ok((simulator, bus))
    }

    /// Whether the duck may push now, going by this step's answers alone: a joint's last reading says
    /// nothing of whether it is still there.
    fn safety(&mut self, readings: &[Option<JointReading>; JOINTS], servo_fault: bool, e_stop: bool) -> RecoverySafety {
        for (joint, reading) in self.joints.iter_mut().zip(readings) {
            *joint = reading.unwrap_or(*joint);
        }
        RecoverySafety::new(self.simulator.time_us(), &self.simulator.imu(), readings, e_stop, servo_fault)
    }

    fn cause(&self, safety: RecoverySafety) -> StopCause {
        match safety {
            RecoverySafety { e_stop: true, .. } => StopCause::Requested,
            RecoverySafety { servo_fault: true, .. } => StopCause::ServoFault,
            _ if self.joints.iter().any(|joint| joint.alert) => StopCause::ServoFault,
            RecoverySafety { joints_ok: false, .. } => StopCause::ServoLost,
            // Not fresh, or no number.
            _ => StopCause::ImuLost,
        }
    }

    /// The resting pose, a gentle step from where the joints are.
    fn rest(&self) -> PolicyGoals {
        let standing = self.loaded.set.map().standing_pose();
        let most = IDLE_RAD_S * CONTROL_PERIOD;
        let from = |i: usize| if self.torque { self.bus.health[i].goal_rad } else { self.joints[i].position_rad };
        PolicyGoals { goals: std::array::from_fn(|i| from(i) + (standing[i] - from(i)).clamp(-most, most)), gain: IDLE_GAIN }
    }

    /// The running policy's goals.
    fn think(&mut self, command: &PolicyCommand) -> Option<PolicyGoals> {
        let imu = self.simulator.imu();
        self.thinker = self.loaded.set.active();
        let began = Instant::now();
        let goals = self.loaded.set.tick(command, &imu, &self.joints, None);
        let took = began.elapsed().as_secs_f32() * 1e6;
        self.eval_us += (took - self.eval_us) * if self.eval_us == 0. { 1. } else { 0.05 };
        self.thinks = goals.is_ok();
        if goals.is_err() {
            self.stop = Some(StopCause::PolicyFailed);
        }
        goals.ok()
    }

    /// What the joints do in this step, sent to them.
    fn control(&mut self, wish: &Wish) -> Result<Notice, DxlError> {
        let readings = match self.bus.read_joints() {
            Ok(readings) => readings,
            // Someone still talks on the line. Nothing may be sent into that, and nothing is known.
            Err(DxlError::BusBusy) => {
                if self.power != Power::Limp {
                    self.stop.get_or_insert(StopCause::ServoLost);
                }
                return Ok(Notice::None);
            }
            Err(error) => return Err(error),
        };
        let servo_fault = self.bus.poll_health()?.is_some() || self.bus.health[..JOINTS].iter().any(|servo| servo.hw_error != 0);
        let safety = self.safety(&readings, servo_fault, wish.e_stop);
        let measured = self.joints.map(|joint| joint.position_rad);
        let mut notice = Notice::None;
        (self.walks, self.thinks, self.applied) = (false, false, [0.; 3]);
        if std::mem::take(&mut self.asked_up) {
            if self.fall.stand_up(safety, &measured) {
                (self.power, self.stop) = (Power::Stand, None);
            } else {
                // Whatever is wrong, it is still so.
                self.stop.get_or_insert(self.cause(safety));
                notice = if wish.e_stop { Notice::Stopped } else { Notice::ServoFault };
            }
        }
        let goals = match self.power {
            _ if self.stop.is_some() || self.power == Power::Limp => {
                self.fall.disarm();
                None
            }
            Power::Idle if safety.is_safe() => Some(self.rest()),
            Power::Stand => {
                let imu = self.simulator.imu();
                let standing = self.loaded.set.map().standing_pose();
                match self.fall.tick(safety, projected_gravity(imu.quat_wxyz), imu.gyro_rad_s, &measured, &standing, self.loaded.set.tumbles()) {
                    FallAction::Stop => None,
                    FallAction::Hold { goals, gain } => Some(PolicyGoals { goals, gain }),
                    FallAction::Policy { standing_up, restart } => {
                        if restart {
                            self.loaded.set.restart();
                        }
                        let command = if standing_up { PolicyCommand::default() } else { command(wish) };
                        self.walks = !standing_up && command.twist != [0.; 3] && self.loaded.set.active() == PolicySlot::Walk;
                        if self.walks {
                            self.applied = command.twist;
                        }
                        self.think(&command)
                    }
                }
            }
            _ => None,
        };
        if goals.is_none() && self.power != Power::Limp {
            self.stop.get_or_insert(self.cause(safety));
        }
        self.send(goals, wish.beak)?;
        Ok(notice)
    }

    /// The servos stop pushing now, whatever becomes of the packet that tells them.
    fn cut_torque(&mut self) {
        (self.torque, self.thinks, self.applied, self.gain) = (false, false, [0.; 3], 0);
        self.bus.transport.cut_torque();
    }

    fn send(&mut self, goals: Option<PolicyGoals>, beak: f32) -> Result<(), DxlError> {
        let Some(PolicyGoals { goals, gain }) = goals else {
            // Every step: nothing confirms it.
            (self.torque, self.gain) = (false, 0);
            return self.bus.release();
        };
        if !self.torque {
            // The servos come back holding the pose they are found in.
            if let Err(error) = self.bus.resume() {
                self.stop = Some(StopCause::ServoFault);
                return Err(error);
            }
            self.torque = true;
        }
        self.gain = gain;
        // Every step too: going limp must not hang on one packet.
        self.bus.write_gains((f32::from(gain) * SUPPLY) as u16)?;
        self.bus.move_joints(&goals, CONTROL_PERIOD)?;
        self.bus.write_beak(beak, CONTROL_PERIOD)
    }
}

/// The joints as the simulator has them.
fn found(simulator: &Simulator) -> [JointReading; JOINTS] {
    simulator.angles.map(|angle| JointReading { position_rad: angle as f32, ..Default::default() })
}

/// The fall watch of a duck that was just put on its feet.
fn watching() -> LimpFallController {
    let mut fall = LimpFallController::default();
    fall.arm();
    fall
}

/// The command as the policies take it, inside what the robot's neck and trunk can do.
fn command(wish: &Wish) -> PolicyCommand {
    let [neck, pitch, yaw, roll] = wish.head;
    let [height, lean_roll, lean_pitch] = wish.body;
    // Bending the knees by an angle lowers the hips about as on the drawn duck.
    let crouch = 0.092 * (0.5f32.cos() - (0.5 + wish.crouch).cos());
    PolicyCommand {
        twist: wish.drive,
        head: [neck.clamp(-0.5, 0.5), pitch.clamp(-0.5, 0.5), yaw.clamp(-0.9, 0.9), roll.clamp(-0.5, 0.5)],
        body: [0., 0., height - crouch, lean_roll, lean_pitch, 0.],
    }
}

fn slot_of(skill: SkillRequest) -> PolicySlot {
    match skill {
        SkillRequest::StandUp => PolicySlot::Walk,
        SkillRequest::SitToggle => PolicySlot::SitStand,
        SkillRequest::GroundPick => PolicySlot::GroundPick,
        SkillRequest::KickLeft => PolicySlot::KickLeft,
        SkillRequest::KickRight => PolicySlot::KickRight,
        SkillRequest::Roulade => PolicySlot::Roulade,
    }
}

fn skill_of(slot: PolicySlot) -> Option<SkillRequest> {
    SkillRequest::ALL.into_iter().find(|&skill| skill != SkillRequest::StandUp && slot_of(skill) == slot)
}

impl Body for PolicyDuck {
    fn simulator(&self) -> &Simulator {
        &self.simulator
    }

    fn simulator_mut(&mut self) -> &mut Simulator {
        &mut self.simulator
    }

    fn bus(&self) -> &ServoBus<MockServoBus> {
        &self.bus
    }

    fn bus_mut(&mut self) -> &mut ServoBus<MockServoBus> {
        &mut self.bus
    }

    fn beak_m(&self) -> [f64; 3] {
        [0.07, 0., -0.01]
    }

    fn shove(&self) -> [f64; 2] {
        // Hard enough to knock it over: it gets up.
        [0., 0.9]
    }

    fn walk_to(&self, far: f32, bearing: f32) -> Option<[f32; 3]> {
        // Turning on the spot takes a speed of its own; walking, it follows small ones.
        let speeds = if bearing.abs() > 0.6 { [0., 0., TURN_RAD_S.copysign(bearing)] } else { [WALK_M_S, 0., (2.5 * bearing).clamp(-TURN_RAD_S, TURN_RAD_S)] };
        (far >= 0.07).then_some(speeds)
    }

    fn stand_anew(&mut self) -> Result<(), DxlError> {
        (self.simulator, self.bus) = Self::fresh()?;
        (self.power, self.torque, self.gain, self.asked_up, self.stop) = (Power::Stand, true, GAIN, false, None);
        (self.joints, self.walks, self.thinks, self.applied) = (found(&self.simulator), false, false, [0.; 3]);
        self.fall = watching();
        self.loaded.set.restart();
        Ok(())
    }

    fn emergency_stop(&mut self) {
        self.relax();
    }

    fn init(&mut self) {
        (self.power, self.stop, self.asked_up) = (Power::Idle, None, false);
        self.fall.disarm();
    }

    fn enable(&mut self) -> Notice {
        if self.stop.is_some() {
            return Notice::Stopped;
        }
        // From wherever it lies or hangs; what already runs goes on.
        self.asked_up |= self.power != Power::Stand;
        Notice::None
    }

    fn relax(&mut self) {
        (self.power, self.asked_up) = (Power::Limp, false);
        self.fall.disarm();
        // At once, also while the clock stands still. A port that fails is told again in every step.
        _ = self.bus.release();
        self.cut_torque();
    }

    fn stand_up(&mut self) -> Notice {
        self.asked_up = true;
        Notice::None
    }

    fn skill(&mut self, skill: SkillRequest) -> Notice {
        if skill == SkillRequest::StandUp {
            return self.stand_up();
        }
        if !self.state().mode.is_balancing() || !matches!(self.fall.state(), FallRecoveryState::Armed | FallRecoveryState::Disarmed) {
            return Notice::MustStand;
        }
        match self.loaded.set.request(slot_of(skill)) {
            Ok(()) => Notice::None,
            Err(PolicySetError::Busy(slot)) => Notice::Busy(skill_of(slot).unwrap_or(skill)),
            Err(_) => Notice::NeedsPolicy(skill),
        }
    }

    fn step(&mut self, wish: &Wish) -> Notice {
        let began_us = self.bus.transport.elapsed_us;
        let result = self.control(wish);
        self.bus.stats.bus_load_pct = (self.bus.transport.elapsed_us - began_us) as f32 * 1e-4 / CONTROL_PERIOD;
        if self.stop.is_some() || self.power == Power::Limp {
            self.cut_torque();
        }
        self.simulator.run_servos(&mut self.bus.transport, &self.bus.joints, self.bus.beak.as_ref());
        // After an error of the port the servos' own watchdog lets them go.
        result.unwrap_or(Notice::ServoFault)
    }

    fn state(&self) -> State {
        let fall = self.fall.state();
        let mode = match self.power {
            _ if self.stop.is_some() => DuckMode::EmergencyStop,
            Power::Limp => DuckMode::Limp,
            Power::Idle => DuckMode::Idle,
            Power::Stand => match fall {
                FallRecoveryState::Limp { .. } => DuckMode::Limp,
                FallRecoveryState::PoseRamp { .. } | FallRecoveryState::Parked { .. } => DuckMode::Idle,
                _ if self.walks => DuckMode::Walk,
                _ => DuckMode::Stand,
            },
        };
        let recovery = match fall {
            _ if self.stop.is_some() => FallRecoveryBadge::Stopped,
            _ if self.power == Power::Limp => FallRecoveryBadge::Limp,
            // Still turning, so not on the floor yet, or not at rest there.
            FallRecoveryState::Limp { still_ms: 0, .. } => FallRecoveryBadge::Falling,
            FallRecoveryState::Limp { .. } => FallRecoveryBadge::Limp,
            FallRecoveryState::PoseRamp { .. } => FallRecoveryBadge::PoseRamp,
            FallRecoveryState::StandUpWatch { retries_used, .. } => FallRecoveryBadge::StandUpRetry(retries_used + 1),
            FallRecoveryState::Parked { .. } => FallRecoveryBadge::Parked,
            FallRecoveryState::Stopped => FallRecoveryBadge::Stopped,
            FallRecoveryState::Disarmed => FallRecoveryBadge::Disarmed,
            FallRecoveryState::Armed => FallRecoveryBadge::Armed,
        };
        let next = self.loaded.set.active();
        let active = if self.thinks { self.thinker } else { next };
        let policy = PolicyStatus { loaded: self.loaded.fit, refused: self.loaded.refused, eval_us: self.eval_us };
        let mut slots = self.loaded.files;
        slots[active as usize].active = self.thinks;
        let runs = Runs {
            mode: match (self.thinks, self.torque) {
                (true, _) => active.name(),
                (_, true) => "held",
                _ => "limp",
            },
            model: file_of(active),
            slots,
            applied: self.applied,
            // It has its speeds at once.
            ramps: false,
            gain: self.gain,
        };
        State { mode, stop: self.stop, recovery, skill: skill_of(next).or(skill_of(active)), policy, runs }
    }
}
