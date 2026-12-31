//! The whole recovery on the stock robot's body: sensors, fall watch, policies and servo bus, as the
//! robot runs them, and what it allocates. Its policy only keeps its balance: the shipped ones, which
//! also get it up, are no part of this repository.

use fab_microduck::alpha;
use fab_microduck::dynamixel::{register, JointReading, MockServoBus, ServoBus};
use fab_microduck::fall_recovery::{FallAction, FallRecoveryState, LimpFallController};
use fab_microduck::imu::projected_gravity;
use fab_microduck::policy::MlpPolicy;
use fab_microduck::policy_set::{observation61, JointAxisMap, PolicyCommand, PolicyGoals, PolicySet, PolicySlot};
use fab_microduck::sim::{Physics, Simulator};
use fab_microduck::JOINTS;

#[path = "../../../../../platform/src/test_alloc.rs"]
mod test_alloc;

/// The simulated servos turn as on 5 V; the robot's have 7.4 V, and as much more torque for an error.
const SUPPLY: f32 = 7.4 / 5.;

struct Rig {
    sim: Simulator,
    bus: ServoBus<MockServoBus>,
    fall: LimpFallController,
    policies: PolicySet,
    joints: [JointReading; JOINTS],
    gain: u16,
}

impl Rig {
    fn new(policies: PolicySet) -> Self {
        let body = alpha::body();
        let servos = body.servos();
        let mut sim = Simulator::new(&body, Physics::default());
        let standing = policies.map.standing_pose();
        sim.angles = standing.map(f64::from);
        sim.position[2] = 0.;
        sim.position[2] = -sim.foot_contacts().iter().map(|contact| contact.point[2]).fold(f64::MAX, f64::min);
        let mut transport = MockServoBus::new(servos.iter().map(|servo| servo.id));
        servos.iter().zip(standing).for_each(|(servo, position_rad)| transport.set_joint(servo, JointReading { position_rad, ..Default::default() }));
        let mut bus = ServoBus::new(transport, servos);
        bus.fast_sync_read = true;
        bus.enable(200).unwrap();
        Self { sim, bus, fall: LimpFallController::default(), policies, joints: Default::default(), gain: 0 }
    }

    fn tick(&mut self, command: &PolicyCommand) {
        for (joint, reading) in self.joints.iter_mut().zip(self.bus.read_joints().unwrap()) {
            *joint = reading.unwrap_or(*joint);
        }
        let imu = self.sim.imu();
        let (measured, standing) = (self.joints.map(|joint| joint.position_rad), self.policies.map.standing_pose());
        let PolicyGoals { goals, gain } = match self.fall.tick(projected_gravity(imu.quat_wxyz), imu.gyro_rad_s, &measured, &standing, self.policies.tumbles()) {
            FallAction::Hold { goals, gain } => PolicyGoals { goals, gain },
            FallAction::Policy { standing_up, restart } => {
                if restart {
                    self.policies.restart();
                }
                let command = if standing_up { PolicyCommand::default() } else { *command };
                self.policies.tick(&command, &imu, &self.joints, None).unwrap()
            }
        };
        if gain != std::mem::replace(&mut self.gain, gain) {
            let gain = (f32::from(gain) * SUPPLY) as u16;
            self.bus.joints.into_iter().for_each(|joint| self.bus.write(joint.id, register::POSITION_P_GAIN, gain.to_le_bytes()).unwrap());
        }
        self.bus.write_goals(&goals).unwrap();
        self.sim.run_servos(&mut self.bus.transport, &self.bus.joints, None);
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
        (0..50).for_each(|_| rig.tick(&still));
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
        (0..50).for_each(|_| rig.tick(&still));
        let standing = rig.policies.map.standing_pose();
        assert!(rig.joints.iter().zip(standing).all(|(joint, goal)| (joint.position_rad - goal).abs() < 0.3));
        // Somebody puts it on its feet, and holds it until it holds itself.
        let up = self::rig().sim;
        while !matches!(rig.fall.state(), FallRecoveryState::Armed) {
            assert!(matches!(rig.fall.state(), FallRecoveryState::Parked { upright_still_ms: 0..1000 }));
            (rig.sim.position, rig.sim.quat_wxyz, rig.sim.velocity, rig.sim.spin) = (up.position, up.quat_wxyz, [0.; 3], [0.; 3]);
            rig.tick(&still);
        }
        (0..100).for_each(|_| rig.tick(&still));
        assert_eq!(rig.fall.state(), &FallRecoveryState::Armed);
        assert!(rig.gravity_z() < -0.99);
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
                210 => rig.bus.transport.drop_per_mille = 20,
                230 => rig.sim.push([0.9, 0., 0.]),
                _ => {}
            }
            rig.tick(&command);
        }
    });
    assert!(!matches!(rig.fall.state(), FallRecoveryState::Armed | FallRecoveryState::Disarmed), "it fell: {:?}", rig.fall.state());
    assert!(rig.bus.stats.retries > 0);
    assert_eq!(allocations, 0);
}
