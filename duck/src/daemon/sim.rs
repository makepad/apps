//! The simulated duck: 500 Hz physics under the robot's own 50 Hz control step, with what the
//! robot's other daemons do in strict order after it (animatronics, depth sensor, tags, ball).
//!
//! With the robot's policies in the models folder it is the stock robot, which gets up by itself
//! ([`policies`]). Without them it is the drawn duck on the built-in gait ([`gait`]).
mod gait;
mod policies;

use super::emotion::Blender;
use super::tof::{self, HEAD_LINK};
use super::world::SimWorld;
use super::Ends;
use crate::link::{PolicySlotInfo, ShortStr, SkillRequest, Telemetry, POLICY_SLOTS};
use crate::types::{milliamps, DuckSnapshot, DuckSource, FallRecoveryBadge, Notice, OperatorStop, PolicyStatus, SimSpeed, UiCmd, DEADMAN_MS, JOINT_NAMES};
use fab_microduck::behavior::{DuckMode, StopCause};
use fab_microduck::cad::BEAK_LINK;
use fab_microduck::control::CONTROL_PERIOD;
use fab_microduck::dynamixel::{DxlError, MockServoBus, ServoBus};
use fab_microduck::imu::{roll_pitch_yaw, tilt};
use fab_microduck::sim::{FootContact, Simulator, LINK_POSES};
use fab_microduck::SERVOS;
use gait::GaitDuck;
use makepad_widgets::makepad_platform::home::app_state_home;
use policies::{Loaded, PolicyDuck};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const DEADMAN_STEPS: u32 = (DEADMAN_MS as f32 * 1e-3 / CONTROL_PERIOD) as u32;

/// How far a dropped duck leans when it is let go, and how fast it tips on.
const DROP_RAD: f64 = 0.9;
const DROP_RAD_S: f64 = 2.5;

/// Whether the servos push, and whether the legs keep the balance.
#[derive(Clone, Copy, PartialEq)]
enum Power {
    Idle,
    Stand,
    Limp,
}

/// All that is wanted of the duck in one control step, the animatronics' share included.
struct Wish {
    /// Forward, left (m/s), turning left (rad/s).
    drive: [f32; 3],
    /// Neck, pitch, yaw, roll, rad.
    head: [f32; 4],
    /// Height offset (m), roll, pitch (rad).
    body: [f32; 3],
    /// How far the knees give, rad.
    crouch: f32,
    beak: f32,
    /// The operator's stop holds.
    e_stop: bool,
}

/// How a body is after its step.
struct State {
    mode: DuckMode,
    stop: Option<StopCause>,
    recovery: FallRecoveryBadge,
    skill: Option<SkillRequest>,
    policy: PolicyStatus,
    runs: Runs,
}

/// What drives the joints.
#[derive(Default)]
struct Runs {
    mode: &'static str,
    model: ShortStr<32>,
    slots: [PolicySlotInfo; POLICY_SLOTS.len()],
    /// The speeds it was given in the last step.
    applied: [f32; 3],
    /// It is still on its way to the speeds it aims at, up or down.
    ramps: bool,
    /// The joints' gain; 0 where it is not the robot's own.
    gain: u16,
}

/// A simulated body with what moves it. The notices are what the operator should know of it.
trait Body {
    fn simulator(&self) -> &Simulator;
    fn simulator_mut(&mut self) -> &mut Simulator;
    fn bus(&self) -> &ServoBus<MockServoBus>;
    fn bus_mut(&mut self) -> &mut ServoBus<MockServoBus>;
    /// The beak's tip in the lower beak's frame, in m, where the tag reader is.
    fn beak_m(&self) -> [f64; 3];
    /// A shove it is worth seeing, forward and to one side, in N s.
    fn shove(&self) -> [f64; 2];
    /// The speeds towards a place this far away, in m, and this far to the left, in rad. `None` when it
    /// is as near as this body gets.
    fn walk_to(&self, far: f32, bearing: f32) -> Option<[f32; 3]>;
    /// Puts it on its feet as at the start, with new wires.
    fn stand_anew(&mut self) -> Result<(), DxlError>;
    fn emergency_stop(&mut self);
    fn init(&mut self);
    fn enable(&mut self) -> Notice;
    fn relax(&mut self);
    fn stand_up(&mut self) -> Notice;
    fn skill(&mut self, skill: SkillRequest) -> Notice;
    /// One control step and the physics it causes.
    fn step(&mut self, wish: &Wish) -> Notice;
    fn state(&self) -> State;
}

pub struct SimTransport {
    /// Where the policies are looked for.
    models: PathBuf,
    duck: Box<dyn Body>,
    world: SimWorld,
    blender: Blender,
    /// The operator stopped the duck. It is kept here, apart from the faults a body stops for by
    /// itself, which getting up and Reset clear. Only Init takes this back.
    operator_estop: bool,
    drive: [f32; 3],
    /// The speeds wanted in the last step, the operator's or the waypoint's.
    asked: [f32; 3],
    /// Control steps since the last drive command.
    drive_age: u32,
    head: [f32; 4],
    body: [f32; 3],
    beak: f32,
    pub speed: SimSpeed,
    shoves: u32,
    scan_in: u32,
    tag_in: u32,
    feet: [FootContact; 8],
    /// How loud the voice is now, f32 bits from 0 to 1; the beak follows it.
    voice: Arc<AtomicU32>,
    pub snapshot: DuckSnapshot,
}

/// Where the robot's policies are looked for: `MAKEPAD_DUCK_MODELS_DIR`, or this person's own folder.
pub fn models_dir() -> PathBuf {
    match std::env::var_os("MAKEPAD_DUCK_MODELS_DIR").filter(|dir| !dir.is_empty()) {
        Some(dir) => dir.into(),
        None => app_state_home().join("duck").join("models"),
    }
}

/// The robot's body if its policies are there, else the drawn duck.
fn body_for(models: &Path) -> Result<Box<dyn Body>, DxlError> {
    Ok(match Loaded::from_folder(models, |file, why| makepad_widgets::log!("The policy {file} is not used: {why}")) {
        Some(loaded) => Box::new(PolicyDuck::new(loaded)?),
        None => Box::new(GaitDuck::new()?),
    })
}

impl SimTransport {
    pub fn new(voice: Arc<AtomicU32>, models: PathBuf) -> Result<Self, DxlError> {
        let duck = body_for(&models)?;
        let mut sim = Self {
            feet: duck.simulator().foot_contacts(),
            models, duck, voice,
            world: SimWorld::default(),
            blender: Blender::default(),
            operator_estop: false,
            drive: [0.; 3],
            asked: [0.; 3],
            drive_age: 0,
            head: [0.; 4],
            body: [0.; 3],
            beak: 0.,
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

    pub fn emergency_stop(&mut self) {
        self.operator_estop = true;
        self.duck.emergency_stop();
        self.halt();
    }

    fn halt(&mut self) {
        (self.drive, self.asked, self.snapshot.waypoint) = ([0.; 3], [0.; 3], None);
    }

    pub fn command(&mut self, command: UiCmd) {
        // The simulated duck is never away.
        let command = command.unscoped();
        self.snapshot.notice = Notice::None;
        // The head's and the body's pose are only noted: without torque they move nothing.
        if self.operator_estop && command.moves() && !matches!(command, UiCmd::Head(_) | UiCmd::BodyPose(_) | UiCmd::Beak(_)) {
            self.snapshot.notice = Notice::Stopped;
            return;
        }
        match command {
            UiCmd::Init => {
                self.operator_estop = false;
                self.duck.init();
                self.halt();
            }
            UiCmd::Enable => self.snapshot.notice = self.duck.enable(),
            UiCmd::Relax => {
                self.duck.relax();
                self.halt();
            }
            UiCmd::Drive(stick) => {
                self.halt();
                (self.drive, self.drive_age) = (stick.speeds, 0);
            }
            UiCmd::Head(head) => self.head = head,
            UiCmd::BodyPose(body) => self.body = body,
            UiCmd::Beak(open) => self.beak = open,
            UiCmd::Skill(skill) => self.snapshot.notice = self.duck.skill(skill),
            UiCmd::Flashlight(rgb) => self.snapshot.flashlight_rgb = rgb,
            UiCmd::Quack => {}
            UiCmd::Express(emotion) => self.blender.express(emotion),
            UiCmd::WalkTo(at) => {
                self.halt();
                self.snapshot.waypoint = Some(at);
            }
            UiCmd::Shove => {
                // From one side, then the other.
                let [forward, side] = self.duck.shove();
                let side = if self.shoves % 2 == 0 { side } else { -side };
                self.duck.simulator_mut().push([forward, side, 0.]);
                self.shoves += 1;
            }
            UiCmd::DropFront => self.drop_duck(1.),
            UiCmd::DropBack => self.drop_duck(-1.),
            UiCmd::Reset => self.reset(),
            UiCmd::LoadModels => match body_for(&self.models) {
                Ok(duck) => {
                    let drops = self.duck.bus().transport.drop_per_mille;
                    self.duck = duck;
                    self.duck.bus_mut().transport.drop_per_mille = drops;
                    self.start_over();
                    if self.duck.state().policy.loaded == 0 {
                        self.snapshot.notice = Notice::NoPolicies;
                    }
                }
                Err(_) => self.snapshot.notice = Notice::ServoFault,
            },
            UiCmd::Speed(speed) => self.speed = speed,
            UiCmd::DropPerMille(chance) => self.duck.bus_mut().transport.drop_per_mille = chance,
            UiCmd::ToggleServo(id) if (1..=SERVOS as u8).contains(&id) => {
                let bus = &mut self.duck.bus_mut().transport;
                bus.set_disconnected(bus.disconnected_mask() ^ 1 << (id - 1));
            }
            UiCmd::ToggleServo(_) | UiCmd::Scoped(..) => {}
        }
    }

    /// Lets the duck go at a hand's height, tipping over its beak (`forward` 1) or its back (-1).
    fn drop_duck(&mut self, forward: f64) {
        let sim = self.duck.simulator_mut();
        // The way it looks stays.
        let [_, _, yaw] = roll_pitch_yaw(sim.imu().quat_wxyz).map(f64::from);
        let ((sy, cy), (sp, cp)) = ((yaw / 2.).sin_cos(), (forward * DROP_RAD / 2.).sin_cos());
        sim.position[2] = 0.22;
        sim.quat_wxyz = [cy * cp, -sy * sp, cy * sp, sy * cp];
        let spin = forward * DROP_RAD_S;
        (sim.velocity, sim.spin) = ([0.; 3], [-yaw.sin() * spin, yaw.cos() * spin, 0.]);
        // In the air the ground gives nothing, also before the next step finds that out.
        self.feet = sim.foot_contacts().map(|foot| FootContact { force: [0.; 3], ..foot });
        (self.scan_in, self.tag_in) = (0, 0);
    }

    /// The duck, its pose, the ball and the wires as they were at the start. The bus's fault rate and
    /// an operator's stop stay.
    fn reset(&mut self) {
        let drops = self.duck.bus().transport.drop_per_mille;
        if self.duck.stand_anew().is_err() {
            self.snapshot.notice = Notice::ServoFault;
        }
        self.duck.bus_mut().transport.drop_per_mille = drops;
        self.start_over();
    }

    /// All around a duck that was just put on its feet. A stop that holds takes its torque off again.
    fn start_over(&mut self) {
        self.feet = self.duck.simulator().foot_contacts();
        self.world = SimWorld::default();
        (self.scan_in, self.tag_in) = (0, 0);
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
        let sim = self.duck.simulator();
        let ([x, y, _], [_, _, yaw]) = (sim.position, roll_pitch_yaw(sim.imu().quat_wxyz));
        let (dx, dy) = (to[0] - x as f32, to[1] - y as f32);
        let far = dx.hypot(dy);
        let bearing = dy.atan2(dx) - yaw;
        let bearing = bearing.sin().atan2(bearing.cos());
        let speeds = self.duck.walk_to(far, bearing);
        if speeds.is_none() {
            self.snapshot.waypoint = None;
        }
        speeds.unwrap_or_default()
    }

    /// One control step, 20 ms of the duck's time, without allocating.
    pub fn step(&mut self) {
        let seconds = CONTROL_PERIOD;
        let gesture = self.blender.tick(seconds);
        let voice = f32::from_bits(self.voice.load(Ordering::Relaxed));
        self.asked = self.wanted_drive();
        let wish = Wish {
            drive: self.asked,
            head: [self.head[0] + gesture.neck, self.head[1] + gesture.pitch, self.head[2] + gesture.yaw, self.head[3] + gesture.roll],
            body: self.body,
            crouch: gesture.crouch,
            beak: self.beak.max(gesture.beak).max(voice),
            e_stop: self.operator_estop,
        };
        match self.duck.step(&wish) {
            Notice::None => {}
            notice => self.snapshot.notice = notice,
        }
        let feet = self.duck.simulator().foot_contacts();
        self.world.roll(&feet, &self.feet, f64::from(seconds));
        self.feet = feet;
        self.observe();
    }

    /// Writes the snapshot from what the duck is and measures now.
    fn observe(&mut self) {
        self.sense();
        (self.scan_in, self.tag_in) = (self.scan_in - 1, self.tag_in - 1);
        self.refresh();
        self.snapshot.remember(tilt(self.snapshot.body_imu.quat_wxyz));
    }

    /// Reads the range and tag sensors that are due. A duck that was just put elsewhere is due at once.
    fn sense(&mut self) {
        let poses = self.duck.simulator().link_poses();
        let out = &mut self.snapshot;
        if self.scan_in == 0 {
            out.set_tof(&tof::scan(&poses[HEAD_LINK], tof::sensor_m(self.duck.state().policy.loaded > 0), &self.world), poses[HEAD_LINK]);
            // 15 times a second: every third or fourth step.
            self.scan_in = if out.step % 3 == 0 { 4 } else { 3 };
        }
        if self.tag_in == 0 {
            out.nfc_tag_id = self.world.tag_at(tof::place(&poses[BEAK_LINK], self.duck.beak_m()));
            self.tag_in = 5;
        }
    }

    /// The part of the snapshot that a command can change while the clock stands still.
    fn refresh(&mut self) {
        let (sim, bus, state) = (self.duck.simulator(), self.duck.bus(), self.duck.state());
        let imu = sim.imu();
        let out = &mut self.snapshot;
        out.step += 1;
        out.link_poses = sim.link_poses();
        out.foot_contacts = self.feet;
        out.foot_loads = [0, 4].map(|first| self.feet[first..first + 4].iter().map(|foot| foot.force[2]).sum());
        out.com_world = sim.com_world();
        (out.servo_health, out.bus_stats) = (bus.health, bus.stats);
        (out.body_imu, out.head_imu) = (imu, sim.head_imu());
        out.battery_v = sim.voltage_v as f32;
        (out.mode, out.stop) = if self.operator_estop { (DuckMode::EmergencyStop, Some(StopCause::Requested)) } else { (state.mode, state.stop) };
        (out.recovery, out.skill, out.policy) = (state.recovery, state.skill, state.policy);
        out.is_stock_body = state.policy.loaded > 0;
        out.operator_stop = if self.operator_estop { OperatorStop::Holds } else { OperatorStop::None };
        // On its belly it leans less than a duck about to fall, but lies low.
        let lean = tilt(imu.quat_wxyz);
        out.fallen = lean > 0.8 || lean > 0.3 && sim.position[2] < 0.06;
        out.limp = !out.mode.has_torque();
        out.beak_open = bus.beak.map_or(0., |beak| sim.beak.angle_rad as f32 / beak.max_rad);
        out.emotion_weights = self.blender.weights;
        out.ball = self.world.ball.map(|v| v as f32);
        out.current_ma = out.servo_health.map(|servo| milliamps(servo.torque_nm));
        let answers = || out.servo_health.iter().enumerate().filter(|(_, servo)| servo.online);
        let hottest = answers().max_by(|(_, a), (_, b)| a.temp_c.total_cmp(&b.temp_c));
        let asks_nothing = out.waypoint.is_none() && self.drive_age > DEADMAN_STEPS;
        out.telemetry = Telemetry {
            policy_mode: ShortStr::of(state.runs.mode),
            policy_model: state.runs.model,
            policy_slots: state.runs.slots,
            move_requested: self.asked,
            move_applied: state.runs.applied,
            limited_by: ShortStr::of(match state.recovery {
                _ if out.operator_stop != OperatorStop::None || out.stop.is_some() => "stopped",
                badge if out.fallen || badge.is_getting_up() => "fallen",
                _ if out.limp => "limp",
                _ if state.skill.is_some() => "skill",
                _ if self.asked != state.runs.applied && state.runs.applied == [0.; 3] => "held",
                _ if self.asked != state.runs.applied && state.runs.ramps => "accel",
                _ if self.asked != state.runs.applied => "top speed",
                _ if asks_nothing => "deadman",
                _ => "none",
            }),
            safety_gain: state.runs.gain,
            // Its supply never runs down.
            battery_pct: 100.,
            motor_max_c: hottest.map_or(0., |(_, servo)| servo.temp_c),
            motor_mean_c: answers().map(|(_, servo)| servo.temp_c).sum::<f32>() / answers().count().max(1) as f32,
            hottest_motor: ShortStr::of(hottest.map_or("", |(i, _)| JOINT_NAMES[i])),
            ..Default::default()
        };
    }

    /// Does what the screen asked for since the last time. Returns whether it asked for anything.
    fn take_commands(&mut self, ends: &mut Ends) -> bool {
        let mut changed = false;
        loop {
            // Before each command and after the last: reading the policies takes long enough to press it.
            if ends.take_emergency_stop() {
                changed = true;
                self.emergency_stop();
            }
            let Some(command) = ends.commands.pop() else { return changed };
            changed = true;
            self.command(command);
        }
    }

    /// One turn of the clock. Paused, only what a command changed is shown anew, so that a resting
    /// duck draws nothing.
    fn turn(&mut self, changed: bool) {
        if self.speed != SimSpeed::Paused {
            self.step();
        } else if changed {
            self.sense();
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
    use fab_microduck::cad::Joint;
    use fab_microduck::imu::projected_gravity;
    use crate::types::NO_POLICY;
    use fab_microduck::policy_set::{observation61, PolicySlot};
    use fab_microduck::JOINTS;

    /// The drawn duck: there are no policies.
    fn sim() -> SimTransport {
        SimTransport::new(Arc::default(), PathBuf::new()).unwrap()
    }

    /// A models folder that goes with the test.
    struct Models(PathBuf);

    impl Models {
        fn new(test: &str, files: &[(&str, &[u8])]) -> Self {
            let folder = std::env::temp_dir().join(format!("duck-models-{}-{test}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            files.iter().for_each(|(name, bytes)| std::fs::write(folder.join(name).with_extension("onnx"), bytes).unwrap());
            Self(folder)
        }

        fn sim(&self) -> SimTransport {
            SimTransport::new(Arc::default(), self.0.clone()).unwrap()
        }
    }

    impl Drop for Models {
        fn drop(&mut self) {
            _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// An ONNX file of one layer from `inputs` numbers to the joints: the standing pose, with the ankles
    /// held against leaning and pitching. It keeps its balance, and can neither walk nor get up. It
    /// looks to the side by the forward speed that it is asked for.
    fn balancing(inputs: u8) -> Vec<u8> {
        fn varint(mut value: usize, out: &mut Vec<u8>) {
            while value >= 0x80 {
                out.push(value as u8 | 0x80);
                value >>= 7;
            }
            out.push(value as u8);
        }
        fn field(number: usize, content: &[u8]) -> Vec<u8> {
            let mut out = Vec::new();
            varint(number << 3 | 2, &mut out);
            varint(content.len(), &mut out);
            out.extend_from_slice(content);
            out
        }
        let node = [field(1, b"obs"), field(1, b"w"), field(2, b"act"), field(4, b"MatMul")].concat();
        let mut values = vec![0f32; usize::from(inputs) * JOINTS];
        for (input, gain) in [(observation61::GRAVITY, 0.7), (observation61::GYRO + 1, 0.1)] {
            (values[input * JOINTS + 4], values[input * JOINTS + 13]) = (gain, -gain);
        }
        if usize::from(inputs) == observation61::SIZE {
            values[observation61::COMMAND * JOINTS + 7] = 1.;
        }
        let values: Vec<u8> = values.into_iter().flat_map(f32::to_le_bytes).collect();
        // Two sizes, float32, a name and the weights.
        let weights = [vec![8, inputs, 8, JOINTS as u8, 16, 1], field(8, b"w"), field(9, &values)].concat();
        field(7, &[field(1, &node), field(5, &weights), field(11, &field(1, b"obs")), field(12, &field(1, b"act"))].concat())
    }

    /// Runs until the badge is there, at most so many steps.
    fn run_until(sim: &mut SimTransport, steps: usize, is_there: fn(FallRecoveryBadge) -> bool) {
        assert!((0..steps).any(|_| { sim.step(); is_there(sim.snapshot.recovery) }), "{:?}, {:?}", sim.snapshot.recovery, sim.snapshot.stop);
    }

    /// A hand puts it on its feet, wherever it lies, and holds it there until it holds itself.
    fn hold_up(sim: &mut SimTransport) {
        let standing = fab_microduck::alpha::init_sim(Default::default());
        for _ in 0..150 {
            let body = sim.duck.simulator_mut();
            (body.position, body.quat_wxyz, body.velocity, body.spin) = (standing.position, standing.quat_wxyz, [0.; 3], [0.; 3]);
            sim.step();
            if sim.snapshot.recovery == FallRecoveryBadge::Armed {
                return;
            }
        }
        panic!("{:?}", sim.snapshot.recovery);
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
        let x = sim.duck.simulator().position[0];
        assert!(x > 0.08, "{x}");
        // Nobody holds the stick any more.
        run(&mut sim, 80);
        assert_eq!(sim.snapshot.mode, DuckMode::Stand);
        sim.command(UiCmd::WalkTo([0.35, 0.25]));
        run(&mut sim, 700);
        let [x, y, _] = sim.duck.simulator().position;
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
            let height = sim.duck.simulator().position[2];
            commands.iter().for_each(|&command| sim.command(command));
            run(&mut sim, 90);
            if matches!(name, "sit" | "low") {
                assert!(height - sim.duck.simulator().position[2] > 0.02, "{name}: it went down");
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
            let up = tof::turn(sim.duck.simulator().quat_wxyz, [1., 0., 0.])[2];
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
        assert!((0..15).all(|i| sim.duck.bus().joints.get(i).is_none_or(|servo| sim.duck.bus().transport.goal(servo).is_none())));
        sim.command(UiCmd::Init);
        sim.command(UiCmd::Enable);
        run(&mut sim, 60);
        assert_eq!((sim.snapshot.mode, sim.snapshot.stop), (DuckMode::Stand, None));
    }

    fn has_torque(sim: &SimTransport) -> bool {
        let bus = sim.duck.bus();
        bus.joints.iter().chain(&bus.beak).any(|servo| bus.transport.goal(servo).is_some())
    }

    #[test]
    fn a_stop_takes_the_torque_off_without_the_clock_or_the_wire() {
        let models = Models::new("torque", &[("velstand", &balancing(61))]);
        for folder in [PathBuf::new(), models.0.clone()] {
            for drops in [0, 1000] {
                let mut sim = SimTransport::new(Arc::default(), folder.clone()).unwrap();
                run(&mut sim, 25);
                assert!(has_torque(&sim));
                sim.command(UiCmd::DropPerMille(drops));
                sim.command(UiCmd::Speed(SimSpeed::Paused));
                sim.emergency_stop();
                assert!(!has_torque(&sim), "before any step");
                for command in [UiCmd::Reset, UiCmd::LoadModels, UiCmd::Enable, UiCmd::Skill(SkillRequest::StandUp)] {
                    sim.command(command);
                    sim.turn(true);
                    assert!(!has_torque(&sim) && sim.snapshot.operator_stop == OperatorStop::Holds, "{command:?}");
                }
                // Nor in any step after, and nothing turns the joints but the fall.
                for _ in 0..20 {
                    sim.step();
                    assert!(!has_torque(&sim));
                    assert!(sim.duck.simulator().torques.iter().all(|torque| torque.abs() < 0.05), "{:?}", sim.duck.simulator().torques);
                }
                // Stopped and taken back while paused, it takes its torque up again.
                sim.command(UiCmd::DropPerMille(0));
                [UiCmd::Reset, UiCmd::Init, UiCmd::Enable].into_iter().for_each(|command| sim.command(command));
                run(&mut sim, 100);
                assert_eq!((sim.snapshot.mode, sim.snapshot.stop), (DuckMode::Stand, None));
                // A stop of its own: nothing answers any more, nor hears that it is to let go.
                sim.command(UiCmd::DropPerMille(1000));
                run(&mut sim, 10);
                assert!(sim.snapshot.stop.is_some() && !has_torque(&sim), "{:?}", sim.snapshot.stop);
            }
        }
    }

    #[test]
    fn it_does_not_get_up_on_old_readings() {
        let models = Models::new("fresh", &[("velstand", &balancing(61))]);
        for steps in [0, 25] {
            let mut sim = models.sim();
            run(&mut sim, steps);
            sim.command(UiCmd::ToggleServo(4));
            sim.command(UiCmd::Skill(SkillRequest::StandUp));
            for _ in 0..10 {
                sim.step();
                assert!(sim.snapshot.stop.is_some() && !sim.snapshot.recovery.is_getting_up() && !has_torque(&sim), "{:?}", sim.snapshot.recovery);
            }
            assert_eq!(sim.snapshot.notice, Notice::ServoFault);
            // Back again, all is well.
            sim.command(UiCmd::ToggleServo(4));
            sim.step();
            sim.command(UiCmd::Skill(SkillRequest::StandUp));
            sim.step();
            assert!(sim.snapshot.recovery.is_getting_up());
        }
    }

    #[test]
    fn falls_are_watched_for_as_soon_as_it_was_put_on_its_feet() {
        let models = Models::new("armed", &[("velstand", &balancing(61))]);
        for command in [UiCmd::Reset, UiCmd::LoadModels] {
            let mut sim = models.sim();
            run(&mut sim, 25);
            sim.command(command);
            sim.turn(true);
            assert_eq!(sim.snapshot.recovery, FallRecoveryBadge::Armed);
            sim.command(UiCmd::DropFront);
            run_until(&mut sim, 60, |badge| badge == FallRecoveryBadge::Falling);
            run_until(&mut sim, 200, |badge| badge == FallRecoveryBadge::PoseRamp);
            // Init leaves it to whoever pressed it.
            sim.command(UiCmd::Init);
            sim.step();
            assert_eq!(sim.snapshot.recovery, FallRecoveryBadge::Disarmed);
        }
    }

    #[test]
    fn the_pads_full_speed_reaches_the_policy() {
        let models = Models::new("drive", &[("velstand", &balancing(61))]);
        let look = |speed: f32| {
            let mut sim = models.sim();
            for _ in 0..10 {
                sim.command(drive(speed));
                run(&mut sim, 10);
            }
            assert_eq!(sim.snapshot.mode, if speed == 0. { DuckMode::Stand } else { DuckMode::Walk });
            sim.snapshot.servo_health[Joint::HeadYaw as usize].goal_rad
        };
        let [still, slow, full] = [0., 0.2, crate::SIM_SPEEDS[0]].map(look);
        assert!((slow - still).abs() > 0.05, "{still}, {slow}");
        assert!(((full - still) / (slow - still) - 2.).abs() < 0.05, "{still}, {slow}, {full}: not cut to less");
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
        assert!(sim.snapshot.stop == cause && !sim.snapshot.recovery.is_getting_up());
        // Servos that do not exist are left alone.
        let mask = sim.duck.bus().transport.disconnected_mask();
        [0, 16, 255].into_iter().for_each(|id| sim.command(UiCmd::ToggleServo(id)));
        assert_eq!(sim.duck.bus().transport.disconnected_mask(), mask);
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

    #[test]
    fn the_drawn_duck_stays_up_at_the_pads_full_speeds() {
        let [forward, sideways, turn] = crate::SIM_SPEEDS;
        for speeds in [[forward, 0., 0.], [-forward, 0., 0.], [0., sideways, 0.], [0., 0., turn], crate::SIM_SPEEDS] {
            let mut sim = sim();
            run(&mut sim, 25);
            for _ in 0..25 {
                sim.command(UiCmd::Drive(Stick::now(speeds, 0)));
                run(&mut sim, 10);
            }
            let ([x, y, _], s) = (sim.duck.simulator().position, &sim.snapshot);
            assert_eq!((s.mode, s.fallen), (DuckMode::Walk, false), "{speeds:?}");
            // It is slower than the robot: at most 0.1 m/s.
            assert!(speeds[0] <= 0. || speeds[2] != 0. || x > 0.08 * 5., "{speeds:?}: {x:.2}, {y:.2}");
        }
    }

    #[test]
    fn without_policies_the_drawn_duck_walks_and_says_so() {
        let models = Models::new("none", &[]);
        for folder in [PathBuf::new(), models.0.join("missing"), models.0.clone()] {
            let mut sim = SimTransport::new(Arc::default(), folder).unwrap();
            run(&mut sim, 25);
            assert_eq!((sim.snapshot.policy, sim.snapshot.mode), (PolicyStatus::default(), DuckMode::Stand));
            let t = &sim.snapshot.telemetry;
            assert_eq!([t.policy_mode.as_str(), t.policy_model.as_str()], NO_POLICY);
            assert!(t.policy_slots.iter().all(|slot| slot.model.is_empty() && !slot.active) && !sim.snapshot.is_stock_body);
            sim.command(UiCmd::LoadModels);
            assert_eq!(sim.snapshot.notice, Notice::NoPolicies);
            sim.command(UiCmd::Skill(SkillRequest::Roulade));
            assert_eq!(sim.snapshot.notice, Notice::NeedsPolicy(SkillRequest::Roulade));
        }
    }

    #[test]
    fn policies_are_taken_from_the_folder_and_bad_ones_refused() {
        let (good, wrong) = (balancing(61), balancing(51));
        let models = Models::new("load", &[("velstand", &wrong), ("alpha_stand", &good)]);
        let mut sim = models.sim();
        assert!(!sim.snapshot.is_stock_body, "nothing to walk with");
        for (name, bytes) in [("velstand", &good[..]), ("ball_kick_left", &wrong), ("ball_kick_right", b"no onnx"), ("roller", &good)] {
            std::fs::write(models.0.join(name).with_extension("onnx"), bytes).unwrap();
        }
        // An operator's stop outlasts the change of bodies.
        sim.emergency_stop();
        sim.command(UiCmd::LoadModels);
        run(&mut sim, 5);
        let s = &sim.snapshot;
        assert_eq!((s.telemetry.policy_model.as_str(), s.policy.loaded, s.policy.refused, s.notice), ("velstand.onnx", 3, 2, Notice::None));
        assert!(s.mode == DuckMode::EmergencyStop && !has_torque(&sim));
        sim.command(UiCmd::Init);
        sim.command(UiCmd::Reset);
        run(&mut sim, 25);
        assert_eq!((sim.snapshot.mode, sim.snapshot.recovery), (DuckMode::Stand, FallRecoveryBadge::Armed));
        assert!(sim.snapshot.policy.eval_us > 0.);
        sim.command(UiCmd::Skill(SkillRequest::KickLeft));
        assert_eq!(sim.snapshot.notice, Notice::NeedsPolicy(SkillRequest::KickLeft), "its file was refused");
    }

    #[test]
    fn a_paused_change_of_bodies_measures_anew() {
        let models = Models::new("sensor", &[]);
        let mut sim = models.sim();
        run(&mut sim, 25);
        sim.command(UiCmd::Speed(SimSpeed::Paused));
        let policy = models.0.join("velstand.onnx");
        for is_stock in [true, false] {
            if is_stock {
                std::fs::write(&policy, balancing(61)).unwrap();
            } else {
                std::fs::remove_file(&policy).unwrap();
            }
            let before = sim.snapshot.tof_dist_mm;
            sim.command(UiCmd::LoadModels);
            sim.turn(true);
            let s = &sim.snapshot;
            let now = tof::scan(&s.link_poses[HEAD_LINK], tof::sensor_m(is_stock), &sim.world);
            assert_eq!((s.is_stock_body, s.tof_dist_mm, s.tof_status), (is_stock, now.dist_mm, now.status));
            assert_ne!(s.tof_dist_mm, before, "stock: {is_stock}");
        }
    }

    #[test]
    fn it_tells_which_model_runs_and_what_holds_a_drive_back() {
        assert_eq!(PolicySlot::ALL.map(PolicySlot::name), POLICY_SLOTS);
        let good = balancing(61);
        let models = Models::new("told", &["velstand", "ball_kick_left"].map(|name| (name, &good[..])));
        let mut sim = models.sim();
        /// Mode, model, the slot that drives, and what limits the drive.
        fn told(sim: &SimTransport) -> [&str; 4] {
            let t = &sim.snapshot.telemetry;
            let active = t.policy_slots.iter().position(|slot| slot.active).map_or("", |slot| POLICY_SLOTS[slot]);
            [t.policy_mode.as_str(), t.policy_model.as_str(), active, t.limited_by.as_str()]
        }
        assert_eq!(sim.snapshot.telemetry.safety_gain, 200, "before its first step");
        run(&mut sim, 30);
        assert_eq!(told(&sim), ["walk", "velstand.onnx", "walk", "deadman"]);
        let t = &sim.snapshot.telemetry;
        assert_eq!(t.policy_slots.map(|slot| slot.model.as_str().len()), [13, 0, 0, 0, 19, 0, 0]);
        assert!(t.safety_gain > 0 && t.motor_max_c >= t.motor_mean_c && t.motor_mean_c > 0. && !t.hottest_motor.is_empty());
        sim.command(drive(0.2));
        run(&mut sim, 2);
        let t = &sim.snapshot.telemetry;
        assert_eq!((t.move_requested, t.move_applied, t.limited_by.as_str()), ([0.2, 0., 0.], [0.2, 0., 0.], "none"));
        // The kick does not walk meanwhile.
        sim.command(UiCmd::Skill(SkillRequest::KickLeft));
        sim.command(drive(0.2));
        run(&mut sim, 2);
        assert_eq!(told(&sim), ["kick_left", "ball_kick_left.onnx", "kick_left", "skill"]);
        assert_eq!(sim.snapshot.telemetry.move_applied, [0.; 3]);
        // Half a second of steps, the last of them its own too.
        for step in 3..=26 {
            sim.step();
            let runs = if step <= 25 { ["kick_left", "ball_kick_left.onnx", "kick_left", "skill"] } else { ["walk", "velstand.onnx", "walk", "deadman"] };
            assert_eq!(told(&sim), runs, "{step}");
        }
        sim.command(UiCmd::Skill(SkillRequest::KickLeft));
        run(&mut sim, 2);
        // At once, also while the clock stands still.
        sim.emergency_stop();
        sim.refresh();
        assert_eq!((told(&sim), sim.snapshot.telemetry.safety_gain), (["limp", "ball_kick_left.onnx", "", "stopped"], 0));
        [UiCmd::Init, UiCmd::Reset].into_iter().for_each(|command| sim.command(command));
        sim.command(UiCmd::Init);
        run(&mut sim, 2);
        assert_eq!(told(&sim)[..3], ["held", "velstand.onnx", ""]);
        // The built-in gait is slower than it is asked to be.
        let mut sim = self::sim();
        run(&mut sim, 25);
        sim.command(drive(0.4));
        run(&mut sim, 2);
        let t = &sim.snapshot.telemetry;
        // 0.3 m/s2 for two steps, and in the end its most.
        assert!((t.move_applied[0] - 0.012).abs() < 1e-5, "{:?}", t.move_applied);
        assert_eq!((t.move_requested[0], t.limited_by.as_str()), (0.4, "accel"));
        run(&mut sim, 18);
        let t = &sim.snapshot.telemetry;
        assert_eq!((t.move_requested[0], t.move_applied[0], t.limited_by.as_str()), (0.4, 0.1, "top speed"));
    }

    /// The robot's own policies get it up; this one only balances, and a hand helps.
    #[test]
    fn dropped_with_policies_it_goes_limp_tries_and_stands_again() {
        let models = Models::new("drop", &[("velstand", &balancing(61))]);
        for drop in [UiCmd::DropFront, UiCmd::DropBack, UiCmd::Shove] {
            let mut sim = models.sim();
            run(&mut sim, 25);
            sim.command(drop);
            run_until(&mut sim, 60, |badge| badge == FallRecoveryBadge::Falling);
            run_until(&mut sim, 100, |badge| badge == FallRecoveryBadge::Limp);
            run_until(&mut sim, 100, |badge| badge == FallRecoveryBadge::PoseRamp);
            assert!(sim.snapshot.fallen, "{drop:?}");
            run_until(&mut sim, 100, |badge| badge == FallRecoveryBadge::StandUpRetry(1));
            assert_eq!(sim.snapshot.stop, None);
            hold_up(&mut sim);
            run(&mut sim, 100);
            let s = &sim.snapshot;
            assert_eq!((s.mode, s.recovery, s.fallen), (DuckMode::Stand, FallRecoveryBadge::Armed, false), "{drop:?}");
            assert!(projected_gravity(s.body_imu.quat_wxyz)[2] < -0.9, "{drop:?}");
        }
    }

    #[test]
    fn an_emergency_stop_comes_before_the_policies() {
        let models = Models::new("stop", &[("velstand", &balancing(61))]);
        // Standing, falling and getting up.
        for steps in [0, 12, 120] {
            let mut sim = models.sim();
            run(&mut sim, 25);
            if steps > 0 {
                sim.command(UiCmd::DropFront);
                run(&mut sim, steps);
            }
            sim.emergency_stop();
            for command in [UiCmd::Skill(SkillRequest::StandUp), UiCmd::Enable, drive(0.4), UiCmd::Reset, UiCmd::LoadModels, UiCmd::Skill(SkillRequest::StandUp)] {
                sim.command(command);
                for _ in 0..20 {
                    sim.step();
                    assert!(!has_torque(&sim), "{steps}, {command:?}");
                }
                assert_eq!((sim.snapshot.mode, sim.snapshot.operator_stop), (DuckMode::EmergencyStop, OperatorStop::Holds), "{steps}, {command:?}");
            }
            sim.command(UiCmd::Init);
            sim.command(UiCmd::Reset);
            run(&mut sim, 50);
            assert_eq!((sim.snapshot.mode, sim.snapshot.stop), (DuckMode::Stand, None), "{steps}");
        }
    }

    #[test]
    fn a_step_under_the_policies_allocates_nothing() {
        let good = balancing(61);
        let models = Models::new("alloc", &["velstand", "alpha_ground_pick", "ball_kick_left"].map(|name| (name, &good[..])));
        let mut sim = models.sim();
        run(&mut sim, 5);
        let mut fell = false;
        let allocations = measured(|| {
            for step in 0..500 {
                match step {
                    20 => sim.command(UiCmd::Skill(SkillRequest::KickLeft)),
                    80 => sim.command(UiCmd::WalkTo([0.4, 0.1])),
                    120 => sim.command(UiCmd::DropFront),
                    400 => sim.command(UiCmd::ToggleServo(3)),
                    450 => sim.emergency_stop(),
                    480 => sim.command(UiCmd::Init),
                    _ => {}
                }
                sim.step();
                fell |= sim.snapshot.recovery.is_getting_up();
            }
        });
        assert!(fell);
        assert_eq!(allocations, 0);
    }
}
