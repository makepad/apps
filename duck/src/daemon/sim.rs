//! The simulated duck: 500 Hz physics under the robot's own 50 Hz control step, with what the
//! robot's other daemons do in strict order after it (animatronics, depth sensor, tags, ball).
//!
//! The built-in gait drives it. It cannot get up from the ground or roll over; the trained policies
//! that can take [`PosedGait`]'s place.
use super::emotion::Blender;
use super::tof::{self, HEAD_LINK};
use super::world::SimWorld;
use super::Ends;
use crate::link::SkillRequest;
use crate::types::{DuckSnapshot, DuckSource, FallRecoveryBadge, Notice, OperatorStop, SimSpeed, UiCmd, DEADMAN_MS};
use fab_microduck::behavior::{DuckCommand, DuckMode, StopCause};
use fab_microduck::cad::{Duck, DuckDimensions, Joint, BEAK_LINK};
use fab_microduck::control::{Controller, GaitController, Observation, ACTION_SCALE, CONTROL_PERIOD};
use fab_microduck::dynamixel::DxlError;
use fab_microduck::imu::{roll_pitch_yaw, tilt};
use fab_microduck::policy::PolicyError;
use fab_microduck::sim::{FootContact, Physics, SimulatedDuck, LINK_POSES};
use fab_microduck::{JOINTS, SERVOS};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const DEADMAN_STEPS: u32 = (DEADMAN_MS as f32 * 1e-3 / CONTROL_PERIOD) as u32;
/// Control steps of the way to the resting pose, and of each try to get up after it.
const RAMP_STEPS: u32 = 30;
const TRY_STEPS: u32 = 50;
const TRIES: u32 = 3;
/// How far the knees give when the duck sits, rad.
const SIT_RAD: f32 = 0.45;

/// The built-in gait with a pose laid over it.
pub struct PosedGait {
    gait: GaitController,
    /// Added to the joints' goals, rad.
    pub offsets: [f32; JOINTS],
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

#[derive(Clone, Copy, Default, PartialEq)]
enum Power {
    Idle,
    #[default]
    Stand,
    Limp,
}

pub struct SimTransport {
    model: Duck,
    duck: SimulatedDuck<PosedGait>,
    world: SimWorld,
    blender: Blender,
    power: Power,
    /// The operator stopped the duck. The brain keeps only its first cause, so a stop after a fall
    /// would be lost there, and getting up and Reset clear the brain's. Only Init takes this back.
    operator_estop: bool,
    drive: [f32; 3],
    /// Control steps since the last drive command.
    drive_age: u32,
    head: [f32; 4],
    body: [f32; 3],
    beak: f32,
    sitting: bool,
    crouch: f32,
    neck: f32,
    skill: Option<(SkillRequest, f32)>,
    /// Steps since the duck began to get up.
    getting_up: Option<u32>,
    parked: bool,
    pub speed: SimSpeed,
    shoves: u32,
    scan_in: u32,
    tag_in: u32,
    feet: [FootContact; 8],
    /// How loud the voice is now, f32 bits from 0 to 1; the beak follows it.
    voice: Arc<AtomicU32>,
    pub snapshot: DuckSnapshot,
}

impl SimTransport {
    pub fn new(voice: Arc<AtomicU32>) -> Result<Self, DxlError> {
        let model = DuckDimensions::default().build().expect("the default duck can be built");
        let duck = Self::fresh_duck(&model)?;
        let mut sim = Self {
            feet: duck.simulator.foot_contacts(),
            model, duck, voice,
            world: SimWorld::default(),
            blender: Blender::default(),
            power: Power::default(),
            operator_estop: false,
            drive: [0.; 3],
            drive_age: 0,
            head: [0.; 4],
            body: [0.; 3],
            beak: 0.,
            sitting: false,
            crouch: 0.,
            neck: 0.,
            skill: None,
            getting_up: None,
            parked: false,
            speed: SimSpeed::Full,
            shoves: 0,
            scan_in: 0,
            tag_in: 0,
            snapshot: DuckSnapshot::new(DuckSource::Sim),
        };
        sim.snapshot.connected = true;
        sim.observe();
        Ok(sim)
    }

    fn fresh_duck(model: &Duck) -> Result<SimulatedDuck<PosedGait>, DxlError> {
        SimulatedDuck::new(model, Physics::default(), PosedGait { gait: GaitController::new(model), offsets: [0.; JOINTS] })
    }

    fn mode(&self) -> DuckMode {
        self.duck.robot.control.brain.mode()
    }

    pub fn emergency_stop(&mut self) {
        self.operator_estop = true;
        self.duck.robot.control.brain.stop(StopCause::Requested);
        (self.power, self.getting_up, self.skill) = (Power::Limp, None, None);
        self.halt();
    }

    fn halt(&mut self) {
        (self.drive, self.snapshot.waypoint) = ([0.; 3], None);
    }

    /// Only from a fall: another stop has a cause that getting up does not mend.
    fn get_up(&mut self) {
        let brain = &self.duck.robot.control.brain;
        if self.operator_estop || brain.mode() == DuckMode::EmergencyStop && brain.stop_cause() != Some(StopCause::Fell) {
            self.snapshot.notice = Notice::Stopped;
            return;
        }
        self.duck.robot.control.brain.reset();
        (self.power, self.getting_up, self.parked, self.sitting) = (Power::Stand, Some(0), false, false);
    }

    pub fn command(&mut self, command: UiCmd) {
        self.snapshot.notice = Notice::None;
        // The head's and the body's pose are only noted: without torque they move nothing.
        if self.operator_estop && command.moves() && !matches!(command, UiCmd::Head(_) | UiCmd::BodyPose(_) | UiCmd::Beak(_)) {
            self.snapshot.notice = Notice::Stopped;
            return;
        }
        match command {
            UiCmd::Init => {
                self.operator_estop = false;
                self.duck.robot.control.brain.reset();
                (self.power, self.parked, self.sitting, self.getting_up) = (Power::Idle, false, false, None);
                self.halt();
            }
            UiCmd::Enable => self.power = Power::Stand,
            UiCmd::Relax => {
                (self.power, self.getting_up, self.skill) = (Power::Limp, None, None);
                self.halt();
            }
            UiCmd::Drive(stick) => {
                self.halt();
                (self.drive, self.drive_age) = (stick.speeds, 0);
            }
            UiCmd::Head(head) => self.head = head,
            UiCmd::BodyPose(body) => self.body = body,
            UiCmd::Beak(open) => self.beak = open,
            UiCmd::Skill(skill) => self.start_skill(skill),
            UiCmd::Flashlight(rgb) => self.snapshot.flashlight_rgb = rgb,
            UiCmd::Quack => {}
            UiCmd::Express(emotion) => self.blender.express(emotion),
            UiCmd::WalkTo(at) => {
                self.halt();
                self.snapshot.waypoint = Some(at);
            }
            UiCmd::Shove => {
                // From one side, then the other.
                let side = if self.shoves % 2 == 0 { 0.045 } else { -0.045 };
                self.duck.simulator.push([0.03, side, 0.]);
                self.shoves += 1;
            }
            UiCmd::DropFront => self.drop_duck(1.),
            UiCmd::DropBack => self.drop_duck(-1.),
            UiCmd::Reset => self.reset(),
            UiCmd::Speed(speed) => self.speed = speed,
            UiCmd::DropPerMille(chance) => self.duck.robot.bus.transport.drop_per_mille = chance,
            UiCmd::ToggleServo(id) if (1..=SERVOS as u8).contains(&id) => {
                let bus = &mut self.duck.robot.bus.transport;
                bus.set_disconnected(bus.disconnected_mask() ^ 1 << (id - 1));
            }
            UiCmd::ToggleServo(_) => {}
        }
    }

    fn start_skill(&mut self, skill: SkillRequest) {
        match skill {
            SkillRequest::StandUp => self.get_up(),
            SkillRequest::Roulade => self.snapshot.notice = Notice::NeedsPolicy(skill),
            _ if self.mode() != DuckMode::Stand => self.snapshot.notice = Notice::MustStand,
            SkillRequest::SitToggle => self.sitting = !self.sitting,
            _ => self.skill = Some((skill, 0.)),
        }
    }

    /// Lets the duck fall from a hand's height, on its beak (`forward` 1) or on its back (-1).
    fn drop_duck(&mut self, forward: f64) {
        let sim = &mut self.duck.simulator;
        let half = forward * std::f64::consts::FRAC_PI_4 * 0.95;
        sim.position[2] = 0.22;
        sim.quat_wxyz = [half.cos(), 0., half.sin(), 0.];
        (sim.velocity, sim.spin) = ([0.; 3], [0.; 3]);
        // In the air the ground gives nothing, also before the next step finds that out.
        self.feet = sim.foot_contacts().map(|foot| FootContact { force: [0.; 3], ..foot });
    }

    /// The duck, its pose, the ball and the wires as they were at the start. The bus's fault rate and
    /// an operator's stop stay.
    fn reset(&mut self) {
        let drops = self.duck.robot.bus.transport.drop_per_mille;
        match Self::fresh_duck(&self.model) {
            Ok(mut duck) => {
                duck.robot.bus.transport.drop_per_mille = drops;
                self.feet = duck.simulator.foot_contacts();
                self.duck = duck;
            }
            Err(_) => self.snapshot.notice = Notice::ServoFault,
        }
        (self.world, self.power, self.skill, self.getting_up) = (SimWorld::default(), Power::Stand, None, None);
        (self.parked, self.sitting, self.crouch, self.neck) = (false, false, 0., 0.);
        (self.head, self.body, self.beak) = ([0.; 4], [0.; 3], 0.);
        self.halt();
        if self.operator_estop {
            self.emergency_stop();
        }
    }

    /// The speeds in force: the operator's while they hold the stick, else towards the waypoint.
    fn wanted_drive(&mut self) -> [f32; 3] {
        self.drive_age = self.drive_age.saturating_add(1);
        if self.drive_age > DEADMAN_STEPS {
            self.drive = [0.; 3];
        }
        let Some(to) = self.snapshot.waypoint else { return self.drive };
        let [x, y, _] = self.duck.simulator.position;
        let [_, _, yaw] = roll_pitch_yaw(self.duck.simulator.imu().quat_wxyz);
        let (dx, dy) = (to[0] - x as f32, to[1] - y as f32);
        let far = dx.hypot(dy);
        if far < 0.05 {
            self.snapshot.waypoint = None;
            return [0.; 3];
        }
        let bearing = dy.atan2(dx) - yaw;
        let bearing = bearing.sin().atan2(bearing.cos());
        // Turn first, then walk, more slowly while off course.
        [(0.8 * far).min(0.1) * (1. - bearing.abs() / 0.7).max(0.), 0., (1.6 * bearing).clamp(-0.6, 0.6)]
    }

    /// One control step, 20 ms of the duck's time, without allocating.
    pub fn step(&mut self) {
        let seconds = CONTROL_PERIOD;
        let gesture = self.blender.tick(seconds);
        let mut pose = SkillPose::default();
        if let Some((skill, t)) = &mut self.skill {
            match SkillPose::at(*skill, *t) {
                Some(now) => pose = now,
                None => self.skill = None,
            }
        }
        if let Some((_, t)) = &mut self.skill {
            *t += seconds;
        }
        let drive = self.wanted_drive();
        let wants_to_walk = drive != [0.; 3] && !self.sitting && self.skill.is_none();
        let mode = match self.power {
            Power::Idle => DuckMode::Idle,
            Power::Limp => DuckMode::Limp,
            Power::Stand if wants_to_walk => DuckMode::Walk,
            Power::Stand => DuckMode::Stand,
        };
        self.lay_pose(pose, gesture.neck, gesture.crouch, seconds);
        let voice = f32::from_bits(self.voice.load(Ordering::Relaxed));
        let command = DuckCommand {
            vx: drive[0],
            vy: drive[1],
            yaw_rate: drive[2],
            head_pitch: self.head[1] + gesture.pitch + pose.pitch,
            head_yaw: self.head[2] + gesture.yaw,
            head_roll: self.head[3] + gesture.roll,
            beak_open: self.beak.max(gesture.beak).max(pose.beak).max(voice),
            ear_flap: 0.,
            mode,
        };
        // Refused only for a number that is not finite, and then the last command stays in force.
        let now_us = self.duck.simulator.time_us();
        if self.duck.robot.control.brain.command(command, now_us).is_err() || self.duck.tick().is_err() {
            self.snapshot.notice = Notice::ServoFault;
        }
        self.follow_recovery();
        let feet = self.duck.simulator.foot_contacts();
        self.world.roll(&feet, &self.feet, f64::from(seconds));
        self.feet = feet;
        self.observe();
    }

    /// The pose laid over the gait: the knees and the neck, the body's lean, and a kicking leg.
    fn lay_pose(&mut self, pose: SkillPose, neck: f32, crouch: f32, seconds: f32) {
        let [height, roll, pitch] = self.body;
        let sit = if self.sitting { SIT_RAD } else { 0. };
        // 0.092 m of leg, bent by 0.5 rad at rest: how much more bend lowers the hips by this much.
        let lower = ((0.5f32.cos() * 0.092 + height.clamp(-0.03, 0.008)) / 0.092).clamp(-1., 1.).acos() - 0.5;
        let crouch = (sit + lower + crouch + pose.crouch).clamp(-0.4, 0.6);
        self.crouch += (crouch - self.crouch).clamp(-0.8 * seconds, 0.8 * seconds);
        let neck = (self.head[0] + neck + pose.neck).clamp(-0.5, 0.5);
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

    fn follow_recovery(&mut self) {
        let mode = self.mode();
        self.snapshot.recovery = match self.getting_up {
            Some(_) if mode.is_balancing() => {
                self.getting_up = None;
                FallRecoveryBadge::Armed
            }
            Some(steps) => {
                self.getting_up = Some(steps + 1);
                match steps.checked_sub(RAMP_STEPS).map(|steps| steps / TRY_STEPS) {
                    None => FallRecoveryBadge::PoseRamp,
                    Some(tries) if tries < TRIES => FallRecoveryBadge::StandUpRetry(tries as u8 + 1),
                    Some(_) => {
                        (self.power, self.getting_up, self.parked) = (Power::Limp, None, true);
                        self.snapshot.notice = Notice::CannotGetUp;
                        FallRecoveryBadge::Parked
                    }
                }
            }
            None if self.parked => FallRecoveryBadge::Parked,
            None if !mode.has_torque() => FallRecoveryBadge::Limp,
            None => FallRecoveryBadge::Armed,
        };
    }

    /// Writes the snapshot from what the duck is and measures now.
    fn observe(&mut self) {
        let poses = self.duck.simulator.link_poses();
        let out = &mut self.snapshot;
        if self.scan_in == 0 {
            out.set_tof(&tof::scan(&poses[HEAD_LINK], &self.world));
            // 15 times a second: every third or fourth step.
            self.scan_in = if out.step % 3 == 0 { 4 } else { 3 };
        }
        if self.tag_in == 0 {
            let beak = self.model.beak.origin_m;
            out.nfc_tag_id = self.world.tag_at(tof::place(&poses[BEAK_LINK], [beak[0] + 0.02, 0., beak[2]]));
            self.tag_in = 5;
        }
        (self.scan_in, self.tag_in) = (self.scan_in - 1, self.tag_in - 1);
        self.refresh();
        self.snapshot.remember(tilt(self.snapshot.body_imu.quat_wxyz));
    }

    /// The part of the snapshot that a command can change while the clock stands still.
    fn refresh(&mut self) {
        let (sim, robot) = (&self.duck.simulator, &self.duck.robot);
        let imu = sim.imu();
        let out = &mut self.snapshot;
        out.step += 1;
        out.link_poses = sim.link_poses();
        out.foot_contacts = self.feet;
        out.foot_loads = [0, 4].map(|first| self.feet[first..first + 4].iter().map(|foot| foot.force[2]).sum());
        out.com_world = sim.com_world();
        (out.servo_health, out.bus_stats) = (robot.bus.health, robot.bus.stats);
        (out.body_imu, out.head_imu) = (imu, sim.head_imu());
        out.battery_v = sim.voltage_v as f32;
        out.mode = robot.control.brain.mode();
        out.stop = if self.operator_estop { Some(StopCause::Requested) } else { robot.control.brain.stop_cause() };
        out.operator_stop = if self.operator_estop { OperatorStop::Holds } else { OperatorStop::None };
        // On its belly it leans less than a duck about to fall, but lies low.
        let lean = tilt(imu.quat_wxyz);
        out.fallen = lean > 0.8 || lean > 0.3 && sim.position[2] < 0.06;
        out.limp = !out.mode.has_torque();
        out.skill = self.skill.map(|(skill, _)| skill).or(self.sitting.then_some(SkillRequest::SitToggle));
        out.beak_open = (sim.beak.angle_rad / self.model.beak.max_rad) as f32;
        out.emotion_weights = self.blender.weights;
        out.ball = self.world.ball.map(|v| v as f32);
    }

    /// Does what the screen asked for since the last time. Returns whether it asked for anything.
    fn take_commands(&mut self, ends: &mut Ends) -> bool {
        let mut changed = ends.take_emergency_stop();
        if changed {
            self.emergency_stop();
        }
        while let Some(command) = ends.commands.pop() {
            changed = true;
            self.command(command);
        }
        changed
    }

    /// One turn of the clock. Paused, only what a command changed is shown anew, so that a resting
    /// duck draws nothing.
    fn turn(&mut self, changed: bool) {
        if self.speed != SimSpeed::Paused {
            self.step();
        } else if changed {
            if self.getting_up.is_none() {
                self.follow_recovery();
            }
            self.refresh();
        }
    }

    /// The worker's loop: control steps on the clock, commands before each.
    pub fn run(mut self, mut ends: Ends) {
        let mut due = Instant::now();
        let (mut last, mut took) = (due, CONTROL_PERIOD);
        while !ends.must_quit() {
            let changed = self.take_commands(&mut ends);
            let step = Duration::from_secs_f32(CONTROL_PERIOD);
            let period = if self.speed == SimSpeed::Quarter { step * 4 } else { step };
            self.turn(changed);
            let now = Instant::now();
            // The mean of the periods: that of the rates would come out too high when steps jitter.
            took += (now.duration_since(last).as_secs_f32() - took) * 0.05;
            last = now;
            self.snapshot.loop_hz = 1. / took.max(1e-4);
            ends.snapshots.publish(self.snapshot);
            due += period;
            match due.checked_duration_since(Instant::now()) {
                Some(rest) => {
                    std::thread::sleep(rest);
                    self.snapshot.jitter_us = due.elapsed().as_secs_f32() * 1e6;
                }
                None => {
                    // Too late for this step: the clock starts anew instead of hurrying after it.
                    self.snapshot.missed_ticks += 1;
                    due = Instant::now();
                }
            }
        }
    }
}

const _: () = assert!(BEAK_LINK + 1 == LINK_POSES);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_alloc::measured;
    use crate::daemon::channels;
    use crate::types::{Emotion, Stick};

    fn sim() -> SimTransport {
        SimTransport::new(Arc::default()).unwrap()
    }

    fn drive(x: f32) -> UiCmd {
        UiCmd::Drive(Stick::now([x, 0., 0.], 0))
    }

    fn run(sim: &mut SimTransport, steps: usize) {
        (0..steps).for_each(|_| sim.step());
    }

    #[test]
    fn a_step_allocates_nothing_whatever_it_does() {
        let mut sim = sim();
        let (mut writer, mut reader) = makepad_lock_free::triple_buffer(sim.snapshot);
        sim.command(UiCmd::DropPerMille(30));
        run(&mut sim, 5);
        let allocations = measured(|| {
            for step in 0..400 {
                match step {
                    20 => sim.command(UiCmd::Express(Emotion::Celebrate)),
                    30 => sim.command(UiCmd::Skill(SkillRequest::KickLeft)),
                    60 => sim.command(UiCmd::WalkTo([0.4, 0.1])),
                    200 => sim.command(UiCmd::ToggleServo(15)),
                    230 => sim.command(UiCmd::ToggleServo(15)),
                    260 => sim.command(UiCmd::DropFront),
                    320 => sim.command(UiCmd::Skill(SkillRequest::StandUp)),
                    380 => sim.emergency_stop(),
                    _ => {}
                }
                sim.step();
                writer.publish(sim.snapshot);
                reader.latest();
            }
        });
        assert_eq!(allocations, 0);
    }

    #[test]
    fn it_walks_while_driven_and_to_a_waypoint() {
        let mut sim = sim();
        run(&mut sim, 20);
        assert_eq!(sim.snapshot.mode, DuckMode::Stand);
        for _ in 0..10 {
            sim.command(drive(0.1));
            run(&mut sim, 10);
        }
        assert_eq!(sim.snapshot.mode, DuckMode::Walk);
        let x = sim.duck.simulator.position[0];
        assert!(x > 0.08, "{x}");
        // Nobody holds the stick any more.
        run(&mut sim, 80);
        assert_eq!(sim.snapshot.mode, DuckMode::Stand);
        sim.command(UiCmd::WalkTo([0.35, 0.25]));
        run(&mut sim, 700);
        let [x, y, _] = sim.duck.simulator.position;
        assert!((x - 0.35).hypot(y - 0.25) < 0.08, "it is at {x:.2}, {y:.2}");
        assert_eq!((sim.snapshot.waypoint, sim.snapshot.mode), (None, DuckMode::Stand));
    }

    #[test]
    fn skills_and_poses_keep_it_on_its_feet() {
        for (name, commands) in [
            ("sit", &[UiCmd::Skill(SkillRequest::SitToggle)][..]),
            ("pick", &[UiCmd::Skill(SkillRequest::GroundPick)]),
            ("kick left", &[UiCmd::Skill(SkillRequest::KickLeft)]),
            ("kick right", &[UiCmd::Skill(SkillRequest::KickRight)]),
            ("low", &[UiCmd::BodyPose([-0.03, 0.08, 0.])]),
            ("lean", &[UiCmd::BodyPose([0.008, -0.08, 0.12]), UiCmd::Head([0.5, 0.5, 0.9, 0.5])]),
            ("shove", &[UiCmd::Shove]),
            ("sleepy", &[UiCmd::Express(Emotion::Sleepy)]),
            ("celebrate", &[UiCmd::Express(Emotion::Celebrate)]),
        ] {
            let mut sim = sim();
            run(&mut sim, 25);
            let height = sim.duck.simulator.position[2];
            commands.iter().for_each(|&command| sim.command(command));
            run(&mut sim, 90);
            if matches!(name, "sit" | "low") {
                assert!(height - sim.duck.simulator.position[2] > 0.02, "{name}: it went down");
            }
            run(&mut sim, 200);
            assert_eq!((sim.snapshot.mode, sim.snapshot.stop, sim.snapshot.notice), (DuckMode::Stand, None, Notice::None), "{name}");
        }
    }

    #[test]
    fn a_drop_stops_it_and_getting_up_ends_honestly() {
        for (drop, forward) in [(UiCmd::DropFront, true), (UiCmd::DropBack, false)] {
            let mut sim = sim();
            run(&mut sim, 25);
            sim.command(drop);
            run(&mut sim, 60);
            assert_eq!((sim.snapshot.stop, sim.snapshot.recovery), (Some(StopCause::Fell), FallRecoveryBadge::Limp));
            assert!(sim.snapshot.fallen && sim.snapshot.limp);
            let up = tof::turn(sim.duck.simulator.quat_wxyz, [1., 0., 0.])[2];
            assert_eq!(up < 0., forward, "it lies on its {}", if forward { "front" } else { "back" });
            // The built-in gait cannot get up from there, and says so.
            sim.command(UiCmd::Skill(SkillRequest::StandUp));
            let mut seen = Vec::new();
            for _ in 0..260 {
                sim.step();
                if seen.last() != Some(&sim.snapshot.recovery) {
                    seen.push(sim.snapshot.recovery);
                }
            }
            use FallRecoveryBadge::*;
            assert_eq!(seen, [PoseRamp, StandUpRetry(1), StandUpRetry(2), StandUpRetry(3), Parked]);
            assert_eq!((sim.snapshot.notice, sim.snapshot.mode), (Notice::CannotGetUp, DuckMode::Limp));
            sim.command(UiCmd::Reset);
            run(&mut sim, 30);
            assert_eq!((sim.snapshot.mode, sim.snapshot.recovery), (DuckMode::Stand, Armed));
        }
    }

    #[test]
    fn an_emergency_stop_holds_until_init() {
        let mut sim = sim();
        run(&mut sim, 25);
        sim.emergency_stop();
        sim.command(UiCmd::Enable);
        sim.command(drive(0.1));
        run(&mut sim, 10);
        assert_eq!((sim.snapshot.mode, sim.snapshot.stop), (DuckMode::EmergencyStop, Some(StopCause::Requested)));
        assert!((0..15).all(|i| sim.duck.robot.bus.joints.get(i).is_none_or(|servo| sim.duck.robot.bus.transport.goal(servo).is_none())));
        sim.command(UiCmd::Init);
        sim.command(UiCmd::Enable);
        run(&mut sim, 60);
        assert_eq!((sim.snapshot.mode, sim.snapshot.stop), (DuckMode::Stand, None));
    }

    fn has_torque(sim: &SimTransport) -> bool {
        let bus = &sim.duck.robot.bus;
        (0..15).any(|i| bus.joints.get(i).is_some_and(|servo| bus.transport.goal(servo).is_some()))
    }

    #[test]
    fn nothing_but_init_takes_an_emergency_stop_back() {
        // Also one that comes after a fall, whose cause the brain keeps instead.
        for falls in [false, true] {
            let mut sim = sim();
            run(&mut sim, 25);
            assert!(has_torque(&sim));
            if falls {
                sim.command(UiCmd::DropFront);
                run(&mut sim, 60);
                assert_eq!((sim.snapshot.stop, sim.snapshot.operator_stop), (Some(StopCause::Fell), OperatorStop::None));
            }
            sim.emergency_stop();
            for command in [UiCmd::Skill(SkillRequest::StandUp), UiCmd::Reset, UiCmd::Skill(SkillRequest::StandUp), UiCmd::Enable, drive(0.1), UiCmd::WalkTo([1., 0.]), UiCmd::Relax] {
                sim.command(command);
                let refused = sim.snapshot.notice == Notice::Stopped;
                assert_eq!(refused, command.moves(), "{command:?}");
                for _ in 0..40 {
                    sim.step();
                    assert!(!has_torque(&sim), "{command:?}");
                }
                let s = &sim.snapshot;
                assert_eq!((s.mode, s.stop, s.operator_stop, s.waypoint), (DuckMode::EmergencyStop, Some(StopCause::Requested), OperatorStop::Holds, None), "{command:?}");
            }
            // It lay limp for a while, so it is also put on its feet.
            sim.command(UiCmd::Init);
            sim.command(UiCmd::Reset);
            run(&mut sim, 60);
            assert_eq!((sim.snapshot.mode, sim.snapshot.stop, sim.snapshot.operator_stop), (DuckMode::Stand, None, OperatorStop::None));
        }
    }

    #[test]
    fn getting_up_mends_no_broken_servo() {
        let mut sim = sim();
        run(&mut sim, 25);
        sim.command(UiCmd::ToggleServo(3));
        run(&mut sim, 25);
        let cause = sim.snapshot.stop;
        assert!(sim.snapshot.mode == DuckMode::EmergencyStop && !matches!(cause, None | Some(StopCause::Fell)), "{cause:?}");
        sim.command(UiCmd::Skill(SkillRequest::StandUp));
        assert_eq!(sim.snapshot.notice, Notice::Stopped);
        run(&mut sim, 5);
        assert_eq!((sim.snapshot.stop, sim.getting_up), (cause, None));
        // Servos that do not exist are left alone.
        let mask = sim.duck.robot.bus.transport.disconnected_mask();
        [0, 16, 255].into_iter().for_each(|id| sim.command(UiCmd::ToggleServo(id)));
        assert_eq!(sim.duck.robot.bus.transport.disconnected_mask(), mask);
    }

    #[test]
    fn a_paused_duck_shows_commands_at_once_and_rests_otherwise() {
        let mut sim = sim();
        run(&mut sim, 25);
        let (mut worker, mut ends) = channels(DuckSource::Sim);
        let mut turn = |sim: &mut SimTransport, worker: &mut crate::daemon::Worker, command: Option<UiCmd>| {
            match command {
                Some(command) => worker.send(command),
                None => worker.emergency_stop(),
            }
            let step = sim.snapshot.step;
            let changed = sim.take_commands(&mut ends);
            sim.turn(changed);
            assert_eq!(sim.snapshot.step, step + 1, "{command:?}");
            let changed = sim.take_commands(&mut ends);
            sim.turn(changed);
            assert_eq!(sim.snapshot.step, step + 1, "nothing new after {command:?}");
        };
        turn(&mut sim, &mut worker, Some(UiCmd::Speed(SimSpeed::Paused)));
        turn(&mut sim, &mut worker, None);
        let stopped = |s: &DuckSnapshot| (s.mode, s.stop, s.operator_stop, s.limp) == (DuckMode::EmergencyStop, Some(StopCause::Requested), OperatorStop::Holds, true);
        assert!(stopped(&sim.snapshot) && sim.snapshot.recovery == FallRecoveryBadge::Limp);
        for command in [UiCmd::Skill(SkillRequest::StandUp), UiCmd::Reset, UiCmd::Enable, UiCmd::Speed(SimSpeed::Paused)] {
            turn(&mut sim, &mut worker, Some(command));
            assert!(stopped(&sim.snapshot), "{command:?}");
        }
        assert!(sim.snapshot.foot_loads == [0.; 2], "put anew on its feet");
        turn(&mut sim, &mut worker, Some(UiCmd::Init));
        sim.command(UiCmd::Enable);
        run(&mut sim, 25);
        assert!(sim.snapshot.foot_loads.iter().sum::<f64>() > 1.);
        turn(&mut sim, &mut worker, Some(UiCmd::DropBack));
        let s = &sim.snapshot;
        assert!(s.foot_loads == [0.; 2] && s.foot_contacts.iter().all(|foot| foot.force == [0.; 3] && foot.point[2] > 0.05), "in the air");
        assert!(sim.snapshot.link_poses[0].pos[2] > 0.2 && sim.snapshot.fallen, "it hangs where it was put");
        turn(&mut sim, &mut worker, Some(UiCmd::Init));
        assert_eq!((sim.snapshot.stop, sim.snapshot.operator_stop), (None, OperatorStop::None));
    }

    #[test]
    fn reset_centres_the_pose() {
        let mut sim = sim();
        for command in [UiCmd::Head([0.3; 4]), UiCmd::BodyPose([-0.02, 0.05, 0.05]), UiCmd::Beak(1.), UiCmd::Reset] {
            sim.command(command);
        }
        assert_eq!((sim.head, sim.body, sim.beak), ([0.; 4], [0.; 3], 0.));
        run(&mut sim, 30);
        assert!(sim.snapshot.beak_open < 0.05);
    }

    #[test]
    fn a_kick_moves_the_ball_and_the_voice_the_beak() {
        let mut sim = sim();
        run(&mut sim, 25);
        sim.world.ball[0] = 0.07;
        sim.world.ball[1] = -0.025;
        let before = sim.world.ball[0];
        sim.command(UiCmd::Skill(SkillRequest::KickRight));
        sim.voice.store(0.8f32.to_bits(), Ordering::Relaxed);
        run(&mut sim, 60);
        assert!(sim.world.ball[0] > before + 0.03, "{:?}", sim.world.ball);
        assert!(sim.snapshot.beak_open > 0.6, "{}", sim.snapshot.beak_open);
    }
}
