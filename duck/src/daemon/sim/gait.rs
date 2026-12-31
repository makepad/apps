//! The drawn duck on the built-in gait, for a machine without the trained policies. It walks and does
//! small skills; it cannot get up from the ground or roll over.
use super::{Body, Power, Runs, State, Wish};
use crate::link::{ShortStr, SkillRequest};
use crate::types::{FallRecoveryBadge, Notice, NO_POLICY};
use fab_microduck::behavior::{DuckCommand, DuckMode, StopCause};
use fab_microduck::cad::{Duck, DuckDimensions, Joint};
use fab_microduck::control::{Controller, GaitController, Observation, ACTION_SCALE, CONTROL_PERIOD};
use fab_microduck::dynamixel::{DxlError, MockServoBus, ServoBus};
use fab_microduck::policy::PolicyError;
use fab_microduck::sim::{Physics, SimulatedDuck, Simulator};
use fab_microduck::JOINTS;

/// Control steps of the way to the resting pose, and of each try to get up after it.
const RAMP_STEPS: u32 = 30;
const TRY_STEPS: u32 = 50;
const TRIES: u32 = 3;
/// How far the knees give when the duck sits, rad.
const SIT_RAD: f32 = 0.45;

/// The most that the gait bears forward and to the side (m/s) and turning (rad/s), each alone. The pad
/// asks for what the policies do, which is more.
const MOST: [f32; 3] = [0.1, 0.02, 0.6];

/// The built-in gait with a pose laid over it.
struct PosedGait {
    gait: GaitController,
    /// Added to the joints' goals, rad.
    offsets: [f32; JOINTS],
}

impl Controller for PosedGait {
    fn act(&mut self, observation: &Observation, action: &mut [f32; JOINTS]) -> Result<(), PolicyError> {
        self.gait.act(observation, action)?;
        for (action, offset) in action.iter_mut().zip(self.offsets) {
            *action += offset / ACTION_SCALE;
        }
        Ok(())
    }

    fn gait_hz(&self) -> f32 {
        self.gait.gait_hz
    }
}

/// What a skill asks of the duck at one moment, on top of the rest.
#[derive(Clone, Copy, Default)]
struct SkillPose {
    crouch: f32,
    neck: f32,
    pitch: f32,
    beak: f32,
    /// The kicking leg's first joint, and how far into the kick it is, 0 to 1.
    kick: Option<(usize, f32)>,
}

const PICK_S: f32 = 3.2;
const KICK_S: f32 = 0.24;

impl SkillPose {
    /// The skill's pose at `t` seconds, or `None` when it is over or is no movement here.
    fn at(skill: SkillRequest, t: f32) -> Option<Self> {
        match skill {
            SkillRequest::GroundPick if t < PICK_S => {
                // Down, a grab, and up again.
                let down = (t / 0.9).min((PICK_S - t) / 0.9).clamp(0., 1.);
                let beak = if (0.7..1.7).contains(&t) { 0.9 } else { 0. };
                Some(Self { crouch: SIT_RAD * down, neck: 0.35 * down, pitch: 0.5 * down, beak, kick: None })
            }
            SkillRequest::KickLeft | SkillRequest::KickRight if t < KICK_S => {
                let leg = if skill == SkillRequest::KickLeft { Joint::LeftHipYaw } else { Joint::RightHipYaw };
                Some(Self { kick: Some((leg as usize, t / KICK_S)), ..Self::default() })
            }
            _ => None,
        }
    }
}

pub struct GaitDuck {
    model: Duck,
    duck: SimulatedDuck<PosedGait>,
    power: Power,
    sitting: bool,
    crouch: f32,
    neck: f32,
    skill: Option<(SkillRequest, f32)>,
    /// Steps since the duck began to get up.
    getting_up: Option<u32>,
    parked: bool,
    /// The speeds that the gait was last asked for. It gets there by and by.
    aim: [f32; 3],
}

impl GaitDuck {
    pub fn new() -> Result<Self, DxlError> {
        let model = DuckDimensions::default().build().expect("the default duck can be built");
        let duck = Self::fresh(&model)?;
        Ok(Self { model, duck, power: Power::Stand, sitting: false, crouch: 0., neck: 0., skill: None, getting_up: None, parked: false, aim: [0.; 3] })
    }

    fn fresh(model: &Duck) -> Result<SimulatedDuck<PosedGait>, DxlError> {
        SimulatedDuck::new(model, Physics::default(), PosedGait { gait: GaitController::new(model), offsets: [0.; JOINTS] })
    }

    fn mode(&self) -> DuckMode {
        self.duck.robot.control.brain.mode()
    }

    /// The pose laid over the gait: the knees and the neck, the body's lean, and a kicking leg.
    fn lay_pose(&mut self, pose: SkillPose, wish: &Wish) {
        let seconds = CONTROL_PERIOD;
        let [height, roll, pitch] = wish.body;
        let sit = if self.sitting { SIT_RAD } else { 0. };
        // 0.092 m of leg, bent by 0.5 rad at rest: how much more bend lowers the hips by this much.
        let lower = ((0.5f32.cos() * 0.092 + height.clamp(-0.03, 0.008)) / 0.092).clamp(-1., 1.).acos() - 0.5;
        let crouch = (sit + lower + wish.crouch + pose.crouch).clamp(-0.4, 0.6);
        self.crouch += (crouch - self.crouch).clamp(-0.8 * seconds, 0.8 * seconds);
        let neck = (wish.head[0] + pose.neck).clamp(-0.5, 0.5);
        self.neck += (neck - self.neck).clamp(-1.5 * seconds, 1.5 * seconds);
        let mut offsets = [0.; JOINTS];
        offsets[Joint::NeckPitch as usize] = self.neck;
        for leg in [Joint::LeftHipYaw as usize, Joint::RightHipYaw as usize] {
            offsets[leg + 1] = roll.clamp(-0.08, 0.08);
            // Thigh and shin are equally long, so this keeps the feet flat and under the hips.
            offsets[leg + 2] = pitch.clamp(-0.12, 0.12) - self.crouch;
            offsets[leg + 3] = 2. * self.crouch;
            offsets[leg + 4] = -self.crouch;
        }
        if let Some((leg, t)) = pose.kick {
            let swing = (t * std::f32::consts::PI).sin();
            offsets[leg + 2] -= 0.55 * swing;
            offsets[leg + 3] += 0.25 * swing;
            offsets[leg + 4] += 0.3 * swing;
            // Over the standing foot meanwhile, as the gait sways.
            let sway = if leg == 0 { -0.09 } else { 0.09 } * swing;
            offsets[1] += sway;
            offsets[6] += sway;
        }
        self.duck.robot.control.controller.offsets = offsets;
    }

    /// [`SimulatedDuck::tick`], but a duck that stopped is let go even when the packet for that is lost.
    fn tick(&mut self) -> Result<(), DxlError> {
        let SimulatedDuck { simulator, robot } = &mut self.duck;
        robot.tick(simulator.time_us(), &simulator.imu())?;
        if !robot.control.brain.mode().has_torque() {
            robot.bus.transport.cut_torque();
        }
        simulator.run_servos(&mut robot.bus.transport, &robot.bus.joints, robot.bus.beak.as_ref());
        Ok(())
    }

    /// Counts the tries to get up. The last one leaves it limp, waiting for a hand.
    fn follow_getting_up(&mut self) -> Notice {
        let Some(steps) = self.getting_up else { return Notice::None };
        if self.mode().is_balancing() {
            self.getting_up = None;
        } else if steps < RAMP_STEPS + TRIES * TRY_STEPS {
            self.getting_up = Some(steps + 1);
        } else {
            (self.power, self.getting_up, self.parked) = (Power::Limp, None, true);
            return Notice::CannotGetUp;
        }
        Notice::None
    }
}

impl Body for GaitDuck {
    fn simulator(&self) -> &Simulator {
        &self.duck.simulator
    }

    fn simulator_mut(&mut self) -> &mut Simulator {
        &mut self.duck.simulator
    }

    fn bus(&self) -> &ServoBus<MockServoBus> {
        &self.duck.robot.bus
    }

    fn bus_mut(&mut self) -> &mut ServoBus<MockServoBus> {
        &mut self.duck.robot.bus
    }

    fn beak_m(&self) -> [f64; 3] {
        let [x, _, z] = self.model.beak.origin_m;
        [x + 0.02, 0., z]
    }

    fn shove(&self) -> [f64; 2] {
        // Any harder, and it falls and stays down.
        [0.03, 0.045]
    }

    fn walk_to(&self, far: f32, bearing: f32) -> Option<[f32; 3]> {
        // Turn first, then walk, more slowly while off course.
        (far >= 0.05).then(|| [(0.8 * far).min(0.1) * (1. - bearing.abs() / 0.7).max(0.), 0., (1.6 * bearing).clamp(-0.6, 0.6)])
    }

    fn stand_anew(&mut self) -> Result<(), DxlError> {
        self.duck = Self::fresh(&self.model)?;
        (self.power, self.skill, self.getting_up) = (Power::Stand, None, None);
        (self.parked, self.sitting, self.crouch, self.neck) = (false, false, 0., 0.);
        Ok(())
    }

    fn emergency_stop(&mut self) {
        self.duck.robot.control.brain.stop(StopCause::Requested);
        self.relax();
    }

    fn init(&mut self) {
        self.duck.robot.control.brain.reset();
        (self.power, self.parked, self.sitting, self.getting_up) = (Power::Idle, false, false, None);
    }

    fn enable(&mut self) -> Notice {
        self.power = Power::Stand;
        Notice::None
    }

    fn relax(&mut self) {
        (self.power, self.getting_up, self.skill) = (Power::Limp, None, None);
        // At once, also while the clock stands still. A port that fails has stopped the brain.
        _ = self.duck.robot.release();
        self.bus_mut().transport.cut_torque();
    }

    /// Only from a fall: another stop has a cause that getting up does not mend.
    fn stand_up(&mut self) -> Notice {
        let brain = &mut self.duck.robot.control.brain;
        if brain.mode() == DuckMode::EmergencyStop && brain.stop_cause() != Some(StopCause::Fell) {
            return Notice::Stopped;
        }
        brain.reset();
        (self.power, self.getting_up, self.parked, self.sitting) = (Power::Stand, Some(0), false, false);
        Notice::None
    }

    fn skill(&mut self, skill: SkillRequest) -> Notice {
        match skill {
            SkillRequest::StandUp => return self.stand_up(),
            SkillRequest::Roulade => return Notice::NeedsPolicy(skill),
            _ if self.mode() != DuckMode::Stand => return Notice::MustStand,
            SkillRequest::SitToggle => self.sitting = !self.sitting,
            _ => self.skill = Some((skill, 0.)),
        }
        Notice::None
    }

    fn step(&mut self, wish: &Wish) -> Notice {
        let mut pose = SkillPose::default();
        if let Some((skill, t)) = self.skill {
            let now = SkillPose::at(skill, t);
            pose = now.unwrap_or_default();
            self.skill = now.map(|_| (skill, t + CONTROL_PERIOD));
        }
        let wants_to_walk = wish.drive != [0.; 3] && !self.sitting && self.skill.is_none();
        let mode = match self.power {
            Power::Idle => DuckMode::Idle,
            Power::Limp => DuckMode::Limp,
            Power::Stand if wants_to_walk => DuckMode::Walk,
            Power::Stand => DuckMode::Stand,
        };
        self.lay_pose(pose, wish);
        let [vx, vy, yaw_rate] = std::array::from_fn(|i| wish.drive[i].clamp(-MOST[i], MOST[i]));
        self.aim = [vx, vy, yaw_rate];
        let command = DuckCommand {
            vx,
            vy,
            yaw_rate,
            head_pitch: wish.head[1] + pose.pitch,
            head_yaw: wish.head[2],
            head_roll: wish.head[3],
            beak_open: wish.beak.max(pose.beak),
            ear_flap: 0.,
            mode,
        };
        // Refused only for a number that is not finite, and then the last command stays in force.
        let now_us = self.duck.simulator.time_us();
        let failed = self.duck.robot.control.brain.command(command, now_us).is_err() || self.tick().is_err();
        match self.follow_getting_up() {
            Notice::None if failed => Notice::ServoFault,
            notice => notice,
        }
    }

    fn state(&self) -> State {
        let mode = self.mode();
        let recovery = match self.getting_up {
            Some(steps) => match steps.checked_sub(RAMP_STEPS) {
                None => FallRecoveryBadge::PoseRamp,
                Some(steps) => FallRecoveryBadge::StandUpRetry((steps / TRY_STEPS).min(TRIES - 1) as u8 + 1),
            },
            None if self.parked => FallRecoveryBadge::Parked,
            None if !mode.has_torque() => FallRecoveryBadge::Limp,
            None => FallRecoveryBadge::Armed,
        };
        let skill = self.skill.map(|(skill, _)| skill).or(self.sitting.then_some(SkillRequest::SitToggle));
        let brain = &self.duck.robot.control.brain;
        let applied = if mode == DuckMode::Walk { [brain.applied().vx, brain.applied().vy, brain.applied().yaw_rate] } else { [0.; 3] };
        let [name, file] = NO_POLICY;
        let runs = Runs { mode: name, model: ShortStr::of(file), applied, ramps: applied != self.aim, ..Default::default() };
        State { mode, stop: brain.stop_cause(), recovery, skill, policy: Default::default(), runs }
    }
}
