//! The whole recovery on the stock robot's body: sensors, fall watch, policies and servo bus, as the
//! robot runs them, and what it allocates. Its policy only keeps its balance: the shipped ones, which
//! also get it up, are no part of this repository.

use fab_microduck::alpha;
use fab_microduck::control::CONTROL_PERIOD;
use fab_microduck::dynamixel::{JointReading, MockServoBus, ServoBus};
use fab_microduck::fall_recovery::{FallAction, FallRecoveryState, LimpFallController, RecoverySafety};
use fab_microduck::imu::{projected_gravity, ImuSample};
use fab_microduck::policy::MlpPolicy;
use fab_microduck::policy_set::{observation61, JointAxisMap, PolicyCommand, PolicyGoals, PolicySet, PolicySlot};
use fab_microduck::sim::{Physics, Simulator};
use fab_microduck::JOINTS;

#[path = "../../../../../platform/src/test_alloc.rs"]
mod test_alloc;

/// The simulated servos turn as on 5 V. The robot's are taken to hang on its battery, at 7.4 V, and push
/// as much more for an error: to be measured.
const SUPPLY: f32 = 7.4 / 5.;

struct Rig {
    sim: Simulator,
    bus: ServoBus<MockServoBus>,
    fall: LimpFallController,
    policies: PolicySet,
    joints: [JointReading; JOINTS],
    e_stop: bool,
    /// The body's IMU says no more: this is what it said last.
    frozen_imu: Option<ImuSample>,
    /// Somebody asks it to stand up.
    asked_up: bool,
    /// The servos have their torque.
    torque: bool,
    /// The most that any joint's goal moved in one step.
    fastest: f32,
}

impl Rig {
    fn new(policies: PolicySet) -> Self {
        let (sim, servos) = (alpha::init_sim(Physics::default()), alpha::body().servos());
        let mut transport = MockServoBus::new(servos.iter().map(|servo| servo.id));
        servos.iter().zip(policies.map().standing_pose()).for_each(|(servo, position_rad)| transport.set_joint(servo, JointReading { position_rad, ..Default::default() }));
        let mut bus = ServoBus::new(transport, servos);
        bus.fast_sync_read = true;
        bus.enable(200).unwrap();
        Self { sim, bus, fall: LimpFallController::default(), policies, joints: Default::default(), e_stop: false, frozen_imu: None, asked_up: false, torque: true, fastest: 0. }
    }

    /// What the joints do in this step, sent to them.
    fn tick(&mut self, command: &PolicyCommand) -> FallAction {
        let readings = self.bus.read_joints().unwrap();
        for (joint, reading) in self.joints.iter_mut().zip(readings) {
            *joint = reading.unwrap_or(*joint);
        }
        let imu = self.frozen_imu.unwrap_or_else(|| self.sim.imu());
        let servo_fault = self.bus.poll_health().unwrap().is_some() || self.bus.health[..JOINTS].iter().any(|servo| servo.hw_error != 0);
        let safety = RecoverySafety::new(self.sim.time_us(), &imu, &readings, self.e_stop, servo_fault);
        let (measured, standing) = (self.joints.map(|joint| joint.position_rad), self.policies.map().standing_pose());
        // Its torque comes back first: the servos are told to hold the pose they are found in.
        if std::mem::take(&mut self.asked_up) && self.fall.stand_up(safety, &measured) && !self.torque {
            self.bus.resume().unwrap();
            self.torque = true;
        }
        let action = self.fall.tick(safety, projected_gravity(imu.quat_wxyz), imu.gyro_rad_s, &measured, &standing, self.policies.tumbles());
        let goals = match action {
            FallAction::Stop => None,
            FallAction::Hold { goals, gain } => Some(PolicyGoals { goals, gain }),
            FallAction::Policy { standing_up, restart } => {
                if restart {
                    self.policies.restart();
                }
                let command = if standing_up { PolicyCommand::default() } else { *command };
                Some(self.policies.tick(&command, &imu, &self.joints, None).unwrap())
            }
        };
        if let Some(PolicyGoals { goals, gain }) = goals {
            let before = self.bus.health;
            self.bus.write_gains((f32::from(gain) * SUPPLY) as u16).unwrap();
            self.bus.move_joints(&goals, CONTROL_PERIOD).unwrap();
            self.fastest = self.bus.health[..JOINTS].iter().zip(before).fold(self.fastest, |most, (now, before)| most.max((now.goal_rad - before.goal_rad).abs()));
        } else {
            // Every step: nothing confirms it.
            self.bus.release().unwrap();
            self.torque = false;
        }
        self.sim.run_servos(&mut self.bus.transport, &self.bus.joints, None);
        action
    }

    fn pushes(&self) -> bool {
        self.bus.joints.iter().any(|joint| self.bus.transport.goal(joint).is_some())
    }

    fn gravity_z(&self) -> f32 {
        projected_gravity(self.sim.imu().quat_wxyz)[2]
    }
}

/// An ONNX file of one layer: the standing pose, with the ankles held against leaning and pitching.
fn balancing_policy() -> MlpPolicy {
    fn varint(mut value: usize, out: &mut Vec<u8>) {
        while value >= 0x80 {
            out.push(value as u8 | 0x80);
            value >>= 7;
        }
        out.push(value as u8);
    }
    fn bytes(number: usize, content: &[u8], out: &mut Vec<u8>) {
        varint(number << 3 | 2, out);
        varint(content.len(), out);
        out.extend_from_slice(content);
    }
    let named = |number: usize, name: &str| {
        let mut out = Vec::new();
        bytes(number, name.as_bytes(), &mut out);
        out
    };
    let node = [named(1, "obs"), named(1, "w"), named(2, "act"), named(4, "MatMul")].concat();
    // Two sizes, float32, a name and the weights.
    let mut weights = [vec![8, 61, 8, JOINTS as u8, 16, 1], named(8, "w")].concat();
    let mut values = [0f32; 61 * JOINTS];
    // Gravity's x and the pitching rate; the right ankle turns against the left.
    for (input, gain) in [(observation61::GRAVITY, 0.7), (observation61::GYRO + 1, 0.1)] {
        (values[input * JOINTS + 4], values[input * JOINTS + 13]) = (gain, -gain);
    }
    bytes(9, &values.map(f32::to_le_bytes).concat(), &mut weights);
    let mut graph = Vec::new();
    for (number, part) in [(1, node), (5, weights), (11, named(1, "obs")), (12, named(1, "act"))] {
        bytes(number, &part, &mut graph);
    }
    let mut model = Vec::new();
    bytes(7, &graph, &mut model);
    MlpPolicy::from_onnx(&model).unwrap()
}

fn rig() -> Rig {
    let mut policies = PolicySet::new(JointAxisMap::real_hardware(), balancing_policy()).unwrap();
    PolicySlot::ALL.iter().for_each(|&slot| policies.load(slot, balancing_policy()).unwrap());
    Rig::new(policies)
}

#[test]
fn it_goes_down_limp_tries_again_and_is_put_on_its_feet() {
    for push in [[0.9, 0., 0.], [-0.9, 0., 0.]] {
        let mut rig = rig();
        let still = PolicyCommand::default();
        (0..50).for_each(|_| _ = rig.tick(&still));
        assert_eq!(rig.fall.state(), &FallRecoveryState::Armed);
        assert!(rig.gravity_z() < -0.99, "it stands: {}", rig.gravity_z());
        rig.sim.push(push);
        let ticks = (0..100).position(|_| {
            rig.tick(&still);
            matches!(rig.fall.state(), FallRecoveryState::Limp { .. })
        });
        let at = rig.gravity_z();
        assert!(ticks.is_some() && at < -0.4, "limp after {ticks:?} steps, before it lies: {at}");
        // Pushed about by the floor and held by nobody it soon lies still.
        let ticks = (0..76).position(|_| {
            rig.tick(&still);
            matches!(rig.fall.state(), FallRecoveryState::PoseRamp { .. })
        });
        assert!(ticks.is_some() && rig.gravity_z() > -0.5, "{ticks:?}, {}", rig.gravity_z());
        // Its ankles do not get it up: four times, then it waits.
        let ticks = (0..800).position(|_| {
            rig.tick(&still);
            matches!(rig.fall.state(), FallRecoveryState::Parked { .. })
        });
        assert!(ticks.is_some_and(|ticks| (4 * 180..4 * 183).contains(&ticks)), "{ticks:?}");
        (0..50).for_each(|_| _ = rig.tick(&still));
        let standing = rig.policies.map().standing_pose();
        assert!(rig.joints.iter().zip(standing).all(|(joint, goal)| (joint.position_rad - goal).abs() < 0.3));
        // Somebody puts it on its feet, and holds it until it holds itself.
        let up = self::rig().sim;
        while !matches!(rig.fall.state(), FallRecoveryState::Armed) {
            assert!(matches!(rig.fall.state(), FallRecoveryState::Parked { upright_still_ms: 0..1000 }));
            (rig.sim.position, rig.sim.quat_wxyz, rig.sim.velocity, rig.sim.spin) = (up.position, up.quat_wxyz, [0.; 3], [0.; 3]);
            rig.tick(&still);
        }
        (0..100).for_each(|_| _ = rig.tick(&still));
        assert_eq!(rig.fall.state(), &FallRecoveryState::Armed);
        assert!(rig.gravity_z() < -0.99);
    }
}

/// Whatever goes wrong, wherever it is in its recovery: the torque goes, and comes back only when all
/// is well and it is asked for.
#[test]
fn a_fault_lets_it_go_until_it_is_asked_to_stand_up() {
    let still = PolicyCommand::default();
    let faults: [(&str, fn(&mut Rig), fn(&mut Rig)); 4] = [
        ("e-stop", |rig| rig.e_stop = true, |rig| rig.e_stop = false),
        ("servo alert", |rig| rig.bus.transport.set_supply(4, 5., 90.), |rig| rig.bus.reboot(4).unwrap()),
        ("lost joint", |rig| rig.bus.transport.set_disconnected(1 << 8), |rig| rig.bus.transport.set_disconnected(0)),
        ("stale IMU", |rig| rig.frozen_imu = Some(rig.sim.imu()), |rig| rig.frozen_imu = None),
    ];
    let states: [fn(&FallRecoveryState) -> bool; 4] = [
        |state| matches!(state, FallRecoveryState::Armed),
        |state| matches!(state, FallRecoveryState::Limp { .. }),
        |state| matches!(state, FallRecoveryState::PoseRamp { .. }),
        |state| matches!(state, FallRecoveryState::StandUpWatch { .. }),
    ];
    for (what, fault, repair) in faults {
        for (at, reached) in states.iter().enumerate() {
            let mut rig = rig();
            (0..20).for_each(|_| _ = rig.tick(&still));
            if at > 0 {
                rig.sim.push([0.9, 0., 0.]);
            }
            assert!((0..300).any(|_| reached(rig.fall.state()) || { rig.tick(&still); false }), "{what} {at}");
            fault(&mut rig);
            // The IMU's last word is good for two steps after its own; the rest shows at once.
            let steps = (0..5).position(|_| rig.tick(&still) == FallAction::Stop);
            assert!(steps.is_some_and(|steps| steps <= if what == "stale IMU" { 3 } else { 0 }), "{what} {at}: {steps:?}");
            assert!(!rig.pushes(), "{what} {at}");
            rig.asked_up = true;
            assert!((0..50).all(|_| rig.tick(&still) == FallAction::Stop && !rig.pushes()), "{what} {at}: refused");
            repair(&mut rig);
            // Its health is asked for one servo a step.
            assert!((0..50).all(|_| rig.tick(&still) == FallAction::Stop && !rig.pushes()), "{what} {at}: it waits");
            rig.asked_up = true;
            assert!(matches!(rig.tick(&still), FallAction::Hold { gain: 160, .. }) && rig.pushes(), "{what} {at}: {:?}", rig.fall.state());
            assert!(rig.fastest <= 0.161, "{what} {at}: {}", rig.fastest);
        }
    }
}

#[test]
fn four_hundred_steps_allocate_nothing() {
    let mut rig = rig();
    let command = PolicyCommand { twist: [0.1, 0., 0.], head: [0.1; 4], body: [0.; 6] };
    let allocations = test_alloc::measured(|| {
        for step in 0..400 {
            match step {
                20 => rig.policies.request(PolicySlot::GroundPick).unwrap(),
                170 => rig.policies.request(PolicySlot::KickLeft).unwrap(),
                // Few enough that asking again brings every joint.
                210 => rig.bus.transport.drop_per_mille = 5,
                230 => rig.sim.push([0.9, 0., 0.]),
                _ => {}
            }
            rig.tick(&command);
        }
    });
    assert!(!matches!(rig.fall.state(), FallRecoveryState::Armed | FallRecoveryState::Disarmed | FallRecoveryState::Stopped), "it fell: {:?}", rig.fall.state());
    assert!(rig.bus.stats.retries > 0);
    assert_eq!(allocations, 0);
}
