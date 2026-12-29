//! The duck in simulation: fourteen joints on a free body, feet on springs and Coulomb friction,
//! servos with their real torque and speed, stepped at 500 Hz under the 50 Hz control step.
//!
//! The tree is solved in generalized coordinates (the torso's velocity and the joints'), so joints
//! cannot drift apart. Contact springs, friction and the servos' stiffness are taken at the end of
//! the step (linearly implicit), which keeps stiff feet stable at 2 ms. Deterministic.

use crate::cad::{Duck, Joint, JointFrame, RigidBody, DEFAULT_POSE};
use crate::control::{Controller, Robot, CONTROL_PERIOD};
use crate::dynamixel::{xl330, DxlError, JointReading, JointServo, MockServoBus, ServoBus, TICKS_PER_TURN};
use crate::imu::ImuSample;
use crate::math::*;
use crate::JOINTS;

/// Physics steps in one control step.
pub const SUBSTEPS: usize = 10;
/// Seconds per physics step.
pub const STEP: f64 = CONTROL_PERIOD as f64 / SUBSTEPS as f64;

const GRAVITY: f64 = 9.81;
/// The torso's six velocities, linear then angular, then the joints'.
const DOFS: usize = 6 + JOINTS;
const LINKS: usize = 1 + JOINTS;
const FOOT_CONTACTS: usize = 8;
/// Both feet's sole corners, then the torso's and head's corners, which hold a fallen duck up.
const CONTACTS: usize = FOOT_CONTACTS + 16;

/// What the ground and the servos are like, beyond the duck's own drawing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Physics {
    /// Each contact point's spring and damper, along and across the ground, in N/m and N s/m.
    pub stiffness: f64,
    pub damping: f64,
    pub friction: f64,
    /// The rotor's inertia seen at the horn, kg m^2. An estimate for the XL330's gears.
    pub rotor_inertia: f64,
    /// Friction in the gears, N m s/rad.
    pub gear_damping: f64,
    /// The servos' Position P Gain register.
    pub position_p_gain: u16,
}

impl Default for Physics {
    fn default() -> Self {
        Self { stiffness: 3000., damping: 12., friction: 0.8, rotor_inertia: 1.5e-3, gear_damping: 0.005, position_p_gain: 900 }
    }
}

/// One servo's orders for a tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drive {
    /// `None` with the torque off.
    pub goal: Option<f64>,
    /// Full drive per rad of error.
    pub gain: f64,
    pub max_torque_nm: f64,
}

/// Full drive per rad of position error for a Position P Gain register value: the servo's PWM is
/// the register over 128 for each tick of error.
pub fn drive_per_rad(position_p_gain: u16) -> f64 {
    f64::from(position_p_gain) / 128. * f64::from(TICKS_PER_TURN) / std::f64::consts::TAU / xl330::FULL_PWM
}

#[derive(Clone, Copy, Debug)]
struct Contact {
    link: usize,
    /// In the link's frame.
    point: Vec3,
    /// Where the point stuck to the ground, while it touches.
    anchor: Option<[f64; 2]>,
    force: Vec3,
}

/// How a contact acts during one solve.
#[derive(Clone, Copy, PartialEq)]
enum Grip {
    Off,
    Stick,
    /// Slides, held back by this viscosity, which gives the Coulomb force at the present speed.
    Slide(f64),
}

/// A link's place and motion in the world.
#[derive(Clone, Copy)]
struct Pose {
    rotation: Mat3,
    origin: Vec3,
    com: Vec3,
}

/// Everything that moves. Positions in m, world frame, ground at z = 0.
#[derive(Clone, Debug)]
pub struct Simulator {
    pub physics: Physics,
    torso: RigidBody,
    joints: [JointFrame; JOINTS],
    /// Per joint, the link index it hangs on; link 0 is the torso, link i + 1 joint i's.
    parents: [usize; JOINTS],
    contacts: [Contact; CONTACTS],
    pub position: Vec3,
    pub quat_wxyz: [f64; 4],
    pub velocity: Vec3,
    /// World frame.
    pub spin: Vec3,
    pub angles: [f64; JOINTS],
    pub rates: [f64; JOINTS],
    /// Torque each servo gave in the last step.
    pub torques: [f64; JOINTS],
    acceleration: Vec3,
    steps: u64,
}

impl Simulator {
    /// The duck in its default pose, its soles on the ground.
    pub fn new(duck: &Duck, physics: Physics) -> Self {
        // The box around everything printed on a link.
        let bounds = |link: Option<Joint>| {
            duck.parts.iter().filter(|part| part.link == link).map(|part| part.mesh.bounds()).fold([[f64::MAX; 3], [f64::MIN; 3]], |[low, high], (min, max)| {
                [std::array::from_fn(|axis| low[axis].min(f64::from(min[axis]) * 1e-3)), std::array::from_fn(|axis| high[axis].max(f64::from(max[axis]) * 1e-3))]
            })
        };
        let (torso, head) = (bounds(None), bounds(Some(Joint::HeadRoll)));
        let corner = |i: usize, bounds: &[Vec3; 2]| [0, 1, 2].map(|axis| bounds[i >> axis & 1][axis]);
        let contact = |link: usize, point: Vec3| Contact { link, point, anchor: None, force: [0.; 3] };
        let mut sim = Self {
            physics,
            torso: duck.torso,
            joints: duck.joints,
            parents: duck.joints.map(|frame| frame.joint.parent().map_or(0, |parent| parent as usize + 1)),
            contacts: std::array::from_fn(|i| match i {
                0..4 => contact(5, duck.sole_corners_m[i]),
                4..8 => contact(10, duck.sole_corners_m[i - 4]),
                8..16 => contact(0, corner(i, &torso)),
                _ => contact(JOINTS, corner(i, &head)),
            }),
            position: [0.; 3],
            quat_wxyz: [1., 0., 0., 0.],
            velocity: [0.; 3],
            spin: [0.; 3],
            angles: DEFAULT_POSE.map(f64::from),
            rates: [0.; JOINTS],
            torques: [0.; JOINTS],
            acceleration: [0.; 3],
            steps: 0,
        };
        let poses = sim.poses();
        let lowest = sim.contacts.iter().map(|c| sim.contact_point(c, &poses)[2]).fold(f64::MAX, f64::min);
        sim.position[2] = -lowest;
        sim
    }

    fn link(&self, link: usize) -> &RigidBody {
        if link == 0 { &self.torso } else { &self.joints[link - 1].link }
    }

    fn poses(&self) -> [Pose; LINKS] {
        let rotation = quat_matrix(self.quat_wxyz);
        let mut poses = [Pose { rotation, origin: self.position, com: add(self.position, rotate(&rotation, self.torso.com_m)) }; LINKS];
        for (i, frame) in self.joints.iter().enumerate() {
            let parent = poses[self.parents[i]];
            let rotation = multiply(&parent.rotation, &axis_angle(frame.axis, self.angles[i]));
            let origin = add(parent.origin, rotate(&parent.rotation, frame.origin_m));
            poses[i + 1] = Pose { rotation, origin, com: add(origin, rotate(&rotation, frame.link.com_m)) };
        }
        poses
    }

    fn contact_point(&self, contact: &Contact, poses: &[Pose; LINKS]) -> Vec3 {
        let pose = &poses[contact.link];
        add(pose.origin, rotate(&pose.rotation, contact.point))
    }

    /// The duck's centre of mass.
    pub fn com(&self) -> Vec3 {
        let poses = self.poses();
        let (sum, mass) = (0..LINKS).fold(([0.; 3], 0.), |(sum, mass), i| {
            let m = self.link(i).mass_kg;
            (add(sum, scale(poses[i].com, m)), mass + m)
        });
        scale(sum, 1. / mass)
    }

    /// The upward force on the left and on the right foot, in N.
    pub fn foot_loads(&self) -> [f64; 2] {
        [0, 4].map(|first| self.contacts[first..first + 4].iter().map(|contact| contact.force[2]).sum())
    }

    pub fn time_us(&self) -> u64 {
        (self.steps as f64 * STEP * 1e6).round() as u64
    }

    /// Hits the torso: an impulse in N s, world frame, at its origin.
    pub fn push(&mut self, impulse: Vec3) {
        let mass: f64 = (0..LINKS).map(|i| self.link(i).mass_kg).sum();
        self.velocity = add(self.velocity, scale(impulse, 1. / mass));
    }

    /// The motion each velocity gives a point of a link: which coordinate, and the point's
    /// velocity and turn per unit of it. The torso's six come first, then the joints up from the link.
    fn columns(&self, link: usize, point: Vec3, poses: &[Pose; LINKS], out: &mut [(usize, Vec3, Vec3); DOFS]) -> usize {
        let arm = sub(point, poses[0].origin);
        for axis in 0..3 {
            let e = IDENTITY[axis];
            out[axis] = (axis, e, [0.; 3]);
            out[3 + axis] = (3 + axis, cross(e, arm), e);
        }
        let (mut count, mut link) = (6, link);
        while link > 0 {
            let axis = rotate(&poses[link].rotation, self.joints[link - 1].axis);
            out[count] = (5 + link, cross(axis, sub(point, poses[link].origin)), axis);
            count += 1;
            link = self.parents[link - 1];
        }
        count
    }

    /// One physics step.
    pub fn step(&mut self, drives: &[Drive; JOINTS]) {
        let poses = self.poses();
        let mut velocity = [0.; DOFS];
        velocity[..3].copy_from_slice(&self.velocity);
        velocity[3..6].copy_from_slice(&self.spin);
        velocity[6..].copy_from_slice(&self.rates);
        let mut columns = [(0, [0.; 3], [0.; 3]); DOFS];

        // Mass matrix, and the forces of gravity and of motion alone.
        let mut mass = [[0.; DOFS]; DOFS];
        let mut bias = [0.; DOFS];
        let mut motion = [([0.; 3], [0.; 3], [0.; 3]); LINKS];
        for i in 0..LINKS {
            // Spin, spin change, and the frame's acceleration, were the coordinates' rates to hold.
            motion[i] = if i == 0 {
                (self.spin, [0.; 3], [0., 0., GRAVITY])
            } else {
                let parent = self.parents[i - 1];
                let (spin, change, acceleration) = motion[parent];
                let arm = sub(poses[i].origin, poses[parent].origin);
                let turn = scale(rotate(&poses[i].rotation, self.joints[i - 1].axis), self.rates[i - 1]);
                (add(spin, turn), add(change, cross(spin, turn)), add(acceleration, add(cross(change, arm), cross(spin, cross(spin, arm)))))
            };
            let (spin, change, acceleration) = motion[i];
            let body = self.link(i);
            let arm = sub(poses[i].com, poses[i].origin);
            let force = scale(add(acceleration, add(cross(change, arm), cross(spin, cross(spin, arm)))), body.mass_kg);
            let r = &poses[i].rotation;
            let inertia = multiply(&multiply(r, &body.inertia), &transpose(r));
            let torque = add(rotate(&inertia, change), cross(spin, rotate(&inertia, spin)));
            let count = self.columns(i, poses[i].com, &poses, &mut columns);
            for a in 0..count {
                let (row, linear, angular) = columns[a];
                bias[row] += dot(linear, force) + dot(angular, torque);
                let (linear, angular) = (scale(linear, body.mass_kg), rotate(&inertia, angular));
                for &(column, l, t) in &columns[..count] {
                    if column <= row {
                        mass[row][column] += dot(linear, l) + dot(angular, t);
                    }
                }
            }
        }

        // Momentum balance over the step: `mass` picks up what acts through the end velocity.
        let mut momentum = [0.; DOFS];
        for i in 0..JOINTS {
            mass[6 + i][6 + i] += self.physics.rotor_inertia;
        }
        for row in 0..DOFS {
            momentum[row] = (0..DOFS).map(|c| mass[row.max(c)][row.min(c)] * velocity[c]).sum::<f64>() - STEP * bias[row];
        }
        // Each servo as a torque and what an end velocity takes from it.
        let back_emf = xl330::STALL_TORQUE_NM / xl330::NO_LOAD_RAD_S;
        let mut servos = [(0., 0.); JOINTS];
        for i in 0..JOINTS {
            let (angle, rate, frame) = (self.angles[i], self.rates[i], &self.joints[i]);
            if let Some(goal) = drives[i].goal {
                let duty = drives[i].gain * (goal - angle);
                servos[i] = if duty.abs() < 1. {
                    (xl330::STALL_TORQUE_NM * duty, back_emf + STEP * xl330::STALL_TORQUE_NM * drives[i].gain)
                } else {
                    (xl330::STALL_TORQUE_NM * duty.signum(), back_emf)
                };
                let torque = servos[i].0 - servos[i].1 * rate;
                if torque.abs() > drives[i].max_torque_nm {
                    servos[i] = (drives[i].max_torque_nm * torque.signum(), 0.);
                }
            }
            let (mut torque, mut drag) = (servos[i].0, servos[i].1 + self.physics.gear_damping);
            let beyond = angle - angle.clamp(frame.min_rad, frame.max_rad);
            if beyond != 0. {
                // The end stop.
                torque -= 20. * beyond;
                drag += 0.05 + STEP * 20.;
            }
            mass[6 + i][6 + i] += STEP * drag;
            momentum[6 + i] += STEP * torque;
        }

        // The contacts' grips and the end velocity settle together in a few rounds.
        let (k, c, friction) = (self.physics.stiffness, self.physics.damping, self.physics.friction);
        let points = self.contacts.map(|contact| self.contact_point(&contact, &poses));
        let mut grips = points.map(|point| if point[2] < 0. { Grip::Stick } else { Grip::Off });
        for (contact, (point, grip)) in self.contacts.iter_mut().zip(points.iter().zip(grips)) {
            contact.force = [0.; 3];
            contact.anchor = (grip == Grip::Stick).then(|| contact.anchor.unwrap_or([point[0], point[1]]));
        }
        let mut end = velocity;
        for round in 0..6 {
            let (mut matrix, mut right) = (mass, momentum);
            for i in 0..CONTACTS {
                if grips[i] == Grip::Off {
                    continue;
                }
                let (contact, point) = (&self.contacts[i], points[i]);
                // Force at rest, and what an end velocity takes from it, along x, y and z.
                let across = if let Grip::Slide(viscosity) = grips[i] { viscosity } else { c + STEP * k };
                let resist = [across, across, c + STEP * k];
                let mut rest = [0., 0., -k * point[2]];
                if let (Grip::Stick, Some(anchor)) = (grips[i], contact.anchor) {
                    (rest[0], rest[1]) = (k * (anchor[0] - point[0]), k * (anchor[1] - point[1]));
                }
                let count = self.columns(contact.link, point, &poses, &mut columns);
                for &(row, linear, _) in &columns[..count] {
                    right[row] += STEP * dot(linear, rest);
                    let weighted = [0, 1, 2].map(|axis| STEP * resist[axis] * linear[axis]);
                    for &(column, other, _) in &columns[..count] {
                        if column <= row {
                            matrix[row][column] += dot(weighted, other);
                        }
                    }
                }
            }
            solve(&mut matrix, &mut right);
            end = right;
            // What the contacts gave at that velocity, and whether they could have.
            let mut settled = true;
            for i in 0..CONTACTS {
                if grips[i] == Grip::Off {
                    continue;
                }
                let (contact, point) = (&mut self.contacts[i], points[i]);
                let count = Self::point_velocity(&self.joints, &self.parents, contact.link, point, &poses, &end);
                let up = -k * point[2] - (c + STEP * k) * count[2];
                if up < 0. {
                    (grips[i], contact.force, settled) = (Grip::Off, [0.; 3], false);
                    continue;
                }
                let speed = count[0].hypot(count[1]);
                let across = match (grips[i], contact.anchor) {
                    (Grip::Slide(viscosity), _) => [-viscosity * count[0], -viscosity * count[1]],
                    (_, Some(anchor)) => [0, 1].map(|axis| k * (anchor[axis] - point[axis]) - (c + STEP * k) * count[axis]),
                    _ => [0.; 2],
                };
                contact.force = [across[0], across[1], up];
                let pull = across[0].hypot(across[1]);
                let most = friction * up;
                let off_by = (pull - most).abs() > 0.02 * most + 1e-6;
                if matches!(grips[i], Grip::Slide(_)) && off_by || pull > most * 1.0001 + 1e-9 {
                    // Slower than this the sliding force falls off instead of flipping about.
                    grips[i] = Grip::Slide(most / speed.max(1e-3));
                    settled = false;
                }
            }
            if settled || round == 5 {
                break;
            }
        }
        self.acceleration = std::array::from_fn(|axis| (end[axis] - velocity[axis]) / STEP);
        self.velocity = [end[0], end[1], end[2]];
        self.spin = [end[3], end[4], end[5]];
        self.position = add(self.position, scale(self.velocity, STEP));
        self.quat_wxyz = quat_turn(self.quat_wxyz, scale(self.spin, STEP));
        for i in 0..JOINTS {
            self.rates[i] = end[6 + i];
            self.torques[i] = servos[i].0 - servos[i].1 * end[6 + i];
            self.angles[i] += STEP * end[6 + i];
        }
        // A sliding contact drags its anchor along, leaving the spring at the friction's force.
        let poses = self.poses();
        for i in 0..CONTACTS {
            let point = self.contact_point(&self.contacts[i], &poses);
            let contact = &mut self.contacts[i];
            match grips[i] {
                Grip::Off => contact.anchor = None,
                Grip::Stick => {}
                Grip::Slide(_) => contact.anchor = Some([point[0] + contact.force[0] / k, point[1] + contact.force[1] / k]),
            }
        }
        self.steps += 1;
    }

    fn point_velocity(joints: &[JointFrame; JOINTS], parents: &[usize; JOINTS], mut link: usize, point: Vec3, poses: &[Pose; LINKS], velocity: &[f64; DOFS]) -> Vec3 {
        let mut out = add([velocity[0], velocity[1], velocity[2]], cross([velocity[3], velocity[4], velocity[5]], sub(point, poses[0].origin)));
        while link > 0 {
            let axis = rotate(&poses[link].rotation, joints[link - 1].axis);
            out = add(out, scale(cross(axis, sub(point, poses[link].origin)), velocity[5 + link]));
            link = parents[link - 1];
        }
        out
    }

    /// What the duck's IMU reads now.
    pub fn imu(&self) -> ImuSample {
        let into_body = transpose(&quat_matrix(self.quat_wxyz));
        ImuSample {
            quat_wxyz: self.quat_wxyz.map(|v| v as f32),
            gyro_rad_s: rotate(&into_body, self.spin).map(|v| v as f32),
            accel_m_s2: rotate(&into_body, add(self.acceleration, [0., 0., GRAVITY])).map(|v| v as f32),
            timestamp_us: self.time_us(),
        }
    }

    /// One control step's worth of physics with the servos of `bus`: takes their goals, and leaves
    /// their registers reading what the joints did.
    pub fn run_servos(&mut self, bus: &mut MockServoBus, servos: &[JointServo; JOINTS]) {
        let drives = std::array::from_fn(|i| {
            let (gain, max_torque_nm) = bus.drive(&servos[i]).unwrap_or_default();
            Drive { goal: bus.goal(&servos[i]).map(f64::from), gain: drive_per_rad(gain), max_torque_nm }
        });
        for _ in 0..SUBSTEPS {
            self.step(&drives);
        }
        self.write_registers(bus, servos);
    }

    fn write_registers(&self, bus: &mut MockServoBus, servos: &[JointServo; JOINTS]) {
        for (i, servo) in servos.iter().enumerate() {
            bus.set_joint(servo, JointReading { position_rad: self.angles[i] as f32, velocity_rad_s: self.rates[i] as f32, torque_nm: self.torques[i] as f32, alert: false });
        }
    }
}

/// Solves the symmetric `matrix` (its lower triangle) for `right`, in place, by Cholesky.
fn solve(matrix: &mut [[f64; DOFS]; DOFS], right: &mut [f64; DOFS]) {
    for row in 0..DOFS {
        let (above, rest) = matrix.split_at_mut(row);
        let current = &mut rest[0];
        for column in 0..row {
            let sum: f64 = current[..column].iter().zip(&above[column][..column]).map(|(a, b)| a * b).sum();
            current[column] = (current[column] - sum) / above[column][column];
        }
        let sum: f64 = current[..row].iter().map(|v| v * v).sum();
        current[row] = (current[row] - sum).sqrt();
        let sum: f64 = current[..row].iter().zip(&right[..row]).map(|(a, b)| a * b).sum();
        right[row] = (right[row] - sum) / current[row];
    }
    for row in (0..DOFS).rev() {
        right[row] /= matrix[row][row];
        for column in 0..row {
            right[column] -= matrix[row][column] * right[row];
        }
    }
}

/// The whole robot in simulation: its control step on simulated servos on simulated legs. What
/// drives it is the code that drives the robot.
pub struct SimulatedDuck<C> {
    pub simulator: Simulator,
    pub robot: Robot<MockServoBus, C>,
}

impl<C: Controller> SimulatedDuck<C> {
    pub fn new(duck: &Duck, physics: Physics, controller: C) -> Result<Self, DxlError> {
        let (simulator, servos) = (Simulator::new(duck, physics), duck.servos());
        let mut transport = MockServoBus::new(servos.map(|servo| servo.id));
        simulator.write_registers(&mut transport, &servos);
        Ok(Self { simulator, robot: Robot::start(ServoBus::new(transport, servos), controller, physics.position_p_gain)? })
    }

    /// One 50 Hz tick: the control step, then the physics it causes.
    pub fn tick(&mut self) -> Result<(), DxlError> {
        self.robot.tick(self.simulator.time_us(), &self.simulator.imu())?;
        let bus = &mut self.robot.bus;
        self.simulator.run_servos(&mut bus.transport, &bus.joints);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::behavior::{DuckCommand, DuckMode, StopCause};
    use crate::cad::DuckDimensions;
    use crate::control::{observation, GaitController, PolicyController};
    use crate::imu::{projected_gravity, tilt};
    use crate::policy::{onnx_writer, MlpPolicy};

    fn duck() -> Duck {
        DuckDimensions::default().build().unwrap()
    }

    fn gait_duck() -> SimulatedDuck<GaitController> {
        let duck = duck();
        SimulatedDuck::new(&duck, Physics::default(), GaitController::new(&duck)).unwrap()
    }

    fn command<C: Controller>(duck: &mut SimulatedDuck<C>, command: DuckCommand) {
        duck.robot.control.brain.command(command, duck.simulator.time_us()).unwrap();
        duck.tick().unwrap();
    }

    fn lean(sim: &Simulator) -> f64 {
        f64::from(tilt(sim.imu().quat_wxyz))
    }

    #[test]
    fn momentum_is_kept_in_free_flight() {
        let mut sim = Simulator::new(&duck(), Physics { gear_damping: 0., rotor_inertia: 0., ..Physics::default() });
        sim.position[2] = 50.;
        sim.spin = [1., -2., 0.5];
        sim.rates = std::array::from_fn(|i| (i as f64 * 1.7).sin() * 2.);
        let mass: f64 = (0..LINKS).map(|i| sim.link(i).mass_kg).sum();
        // Angular momentum about the centre of mass, from two poses a moment apart.
        let angular = |sim: &Simulator| {
            let (poses, com) = (sim.poses(), sim.com());
            let mut velocity = [0.; DOFS];
            velocity[..3].copy_from_slice(&sim.velocity);
            velocity[3..6].copy_from_slice(&sim.spin);
            velocity[6..].copy_from_slice(&sim.rates);
            let mut sum = [0.; 3];
            for i in 0..LINKS {
                let (body, r) = (sim.link(i), &poses[i].rotation);
                let v = Simulator::point_velocity(&sim.joints, &sim.parents, i, poses[i].com, &poses, &velocity);
                let mut spin = sim.spin;
                let mut link = i;
                while link > 0 {
                    spin = add(spin, scale(rotate(&poses[link].rotation, sim.joints[link - 1].axis), sim.rates[link - 1]));
                    link = sim.parents[link - 1];
                }
                let own = rotate(r, rotate(&body.inertia, rotate(&transpose(r), spin)));
                sum = add(sum, add(own, scale(cross(sub(poses[i].com, com), v), body.mass_kg)));
            }
            sum
        };
        let (start, before) = (sim.com(), angular(&sim));
        let limp = [Drive { goal: None, gain: 0., max_torque_nm: 0. }; JOINTS];
        sim.step(&limp);
        let launch = scale(sub(sim.com(), start), 1. / STEP);
        for _ in 1..100 {
            sim.step(&limp);
        }
        let (moved, after) = (sub(sim.com(), start), angular(&sim));
        // 0.2 s of fall from the launch speed, and no turning force.
        assert!((moved[2] - (launch[2] * 0.2 - GRAVITY * 0.02)).abs() < 2e-3, "{moved:?} from {launch:?}");
        assert!((moved[0] - launch[0] * 0.2).abs() < 1e-3 && (moved[1] - launch[1] * 0.2).abs() < 1e-3);
        assert!(norm(sub(after, before)) < 0.03 * norm(before), "{before:?} became {after:?}");
        assert!(mass > 0.3);
    }

    #[test]
    fn it_stands_for_five_seconds() {
        let mut duck = gait_duck();
        let (weight, start) = (duck.simulator.com(), std::time::Instant::now());
        println!("centre of mass {weight:.3?}, torso at {:.3}", duck.simulator.position[2]);
        for _ in 0..250 {
            command(&mut duck, DuckCommand { mode: DuckMode::Stand, ..Default::default() });
            assert!(duck.simulator.position.iter().chain(&duck.simulator.angles).all(|v| v.is_finite()));
        }
        println!("2500 steps with control: {:.1} ms", start.elapsed().as_secs_f64() * 1e3);
        let (mut free, held) = (duck.simulator.clone(), DEFAULT_POSE.map(|goal| Drive { goal: Some(goal.into()), gain: drive_per_rad(900), max_torque_nm: 0.45 }));
        let start = std::time::Instant::now();
        (0..500).for_each(|_| free.step(&held));
        println!("one physics step: {:.2} us", start.elapsed().as_secs_f64() * 1e6 / 500.);
        let (sim, com) = (&duck.simulator, duck.simulator.com());
        println!("after 5 s: centre of mass {com:.3?}, lean {:.3}, loads {:.2?}", lean(sim), sim.foot_loads());
        assert_eq!(duck.robot.control.brain.mode(), DuckMode::Stand);
        assert!(lean(sim) < 0.12 && (com[2] - weight[2]).abs() < 0.02 && norm(sim.velocity) < 0.02);
        let load: f64 = sim.foot_loads().iter().sum();
        let mass: f64 = (0..LINKS).map(|i| sim.link(i).mass_kg).sum();
        assert!((load / (mass * GRAVITY) - 1.).abs() < 0.05, "the feet carry the weight: {load}");
    }

    #[test]
    fn it_walks_forward_on_alternating_feet() {
        let mut duck = gait_duck();
        for _ in 0..50 {
            command(&mut duck, DuckCommand { mode: DuckMode::Stand, ..Default::default() });
        }
        let start = duck.simulator.com();
        let mut order = Vec::new();
        for _ in 0..300 {
            command(&mut duck, DuckCommand { vx: 0.1, mode: DuckMode::Walk, ..Default::default() });
            let [left, right] = duck.simulator.foot_loads().map(|load| load > 0.3);
            if left != right && order.last() != Some(&left) {
                order.push(left);
            }
        }
        let moved = sub(duck.simulator.com(), start);
        println!("walked {moved:.3?} m in 6 s, {} single-foot phases", order.len());
        assert_eq!(duck.robot.control.brain.mode(), DuckMode::Walk);
        assert!((0.4..0.8).contains(&moved[0]) && moved[1].abs() < 0.5 * moved[0], "{moved:?}");
        assert!(order.len() >= 12, "{}", order.len());
    }

    #[test]
    fn a_nudge_is_caught_and_a_shove_stops_it() {
        let mut duck = gait_duck();
        let stand = DuckCommand { mode: DuckMode::Stand, ..Default::default() };
        (0..25).for_each(|_| command(&mut duck, stand));
        duck.simulator.push([0.03, 0.03, 0.]);
        (0..100).for_each(|_| command(&mut duck, stand));
        assert_eq!(duck.robot.control.brain.mode(), DuckMode::Stand);
        assert!(lean(&duck.simulator) < 0.1);
        duck.simulator.push([0.1, 0.5, 0.]);
        let ticks = (0..100).find(|_| {
            command(&mut duck, stand);
            duck.robot.control.brain.mode() == DuckMode::EmergencyStop
        });
        println!("stopped {ticks:?} ticks after the shove, at lean {:.2}", lean(&duck.simulator));
        assert!(ticks.is_some_and(|ticks| ticks < 60));
        assert_eq!(duck.robot.control.brain.stop_cause(), Some(StopCause::Fell));
        (0..100).for_each(|_| command(&mut duck, stand));
        let sim = &duck.simulator;
        assert!(duck.robot.bus.joints.iter().all(|servo| duck.robot.bus.transport.goal(servo).is_none()), "the servos are off");
        assert!(sim.position[2] > 0. && sim.position[2] < 0.12 && norm(sim.velocity) < 0.1, "it lies still: {:?}", sim.position);
    }

    /// A network that balances: the gait's ankle and hip feedback, as one unit a number it needs,
    /// small enough for `Tanh` to pass straight through.
    fn balancing_network(gait: &GaitController) -> Vec<u8> {
        use onnx_writer::{model, node, tensor, Attr, Store};
        const HIDDEN: usize = 4;
        const SMALL: f32 = 0.05;
        let (mut first, mut second) = (vec![0.; HIDDEN * observation::SIZE], vec![0.; HIDDEN * JOINTS]);
        for (unit, input) in [observation::GRAVITY, observation::GRAVITY + 1, observation::GYRO, observation::GYRO + 1].into_iter().enumerate() {
            first[unit * observation::SIZE + input] = SMALL;
        }
        let gain = |g: f32| g / SMALL / crate::control::ACTION_SCALE;
        for leg in [0, 5] {
            for (unit, joint, value) in [
                (0, 4, gait.pitch_gain[0]),
                (3, 4, gait.pitch_gain[1]),
                (0, 2, 0.3 * gait.pitch_gain[0]),
                (3, 2, 0.3 * gait.pitch_gain[1]),
                (1, 1, gait.roll_gain[0]),
                (2, 1, -gait.roll_gain[1]),
            ] {
                second[unit * JOINTS + leg + joint] = gain(value);
            }
        }
        model(
            &[
                node("Gemm", &["obs", "w0", "b0"], "h", &[("transB", Attr::I(1))]),
                node("Tanh", &["h"], "t", &[]),
                node("MatMul", &["t", "w1"], "act", &[]),
            ],
            &[
                tensor("w0", &[HIDDEN as i64, observation::SIZE as i64], &first, Store::Raw),
                tensor("b0", &[HIDDEN as i64], &[0.; HIDDEN], Store::Raw),
                tensor("w1", &[HIDDEN as i64, JOINTS as i64], &second, Store::Packed),
            ],
            Some(observation::SIZE as i64),
        )
    }

    #[test]
    fn an_onnx_policy_balances_it_over_a_noisy_servo_bus() {
        let model = duck();
        let policy = MlpPolicy::from_onnx(&balancing_network(&GaitController::new(&model))).unwrap();
        let mut duck = SimulatedDuck::new(&model, Physics::default(), PolicyController::new(policy).unwrap()).unwrap();
        duck.robot.bus.transport.fault_per_mille = 5;
        let stand = DuckCommand { mode: DuckMode::Stand, head_yaw: 0.5, ..Default::default() };
        for tick in 0..150 {
            if tick == 50 {
                duck.simulator.push([0.03, 0., 0.]);
            }
            command(&mut duck, stand);
        }
        let telemetry = duck.robot.control.telemetry;
        println!("lean {:.3}, {} us of bus time a tick", lean(&duck.simulator), duck.robot.bus.transport.elapsed_us / 150);
        assert_eq!((telemetry.mode, telemetry.stop), (DuckMode::Stand, None));
        assert!(lean(&duck.simulator) < 0.12);
        assert!((duck.simulator.angles[12] - 0.5).abs() < 0.05, "the head turned: {}", duck.simulator.angles[12]);
        // A policy of another shape is refused before it can drive anything.
        let other = MlpPolicy::from_onnx(&onnx_writer::elu_network(&[48, 8, 14], 1.)).unwrap();
        assert!(PolicyController::new(other).is_err());
    }

    #[test]
    fn a_dead_servo_stops_it() {
        let mut duck = gait_duck();
        let stand = DuckCommand { mode: DuckMode::Stand, ..Default::default() };
        (0..10).for_each(|_| command(&mut duck, stand));
        duck.robot.bus.transport.latency_us = 5000;
        (0..5).for_each(|_| command(&mut duck, stand));
        assert_eq!(duck.robot.control.brain.stop_cause(), Some(StopCause::ServoLost));
    }

    #[test]
    fn the_same_run_twice_is_the_same_and_the_imu_agrees_with_the_body() {
        let run = || {
            let mut duck = gait_duck();
            for _ in 0..60 {
                command(&mut duck, DuckCommand { vx: 0.1, mode: DuckMode::Walk, ..Default::default() });
            }
            (duck.simulator.position, duck.simulator.angles, duck.simulator.imu())
        };
        let (first, second) = (run(), run());
        assert_eq!(first, second);
        let standing = Simulator::new(&duck(), Physics::default()).imu();
        assert_eq!((projected_gravity(standing.quat_wxyz), standing.accel_m_s2), ([0., 0., -1.], [0., 0., GRAVITY as f32]));
        assert_eq!(first.2.timestamp_us, 1_200_000);
    }
}
