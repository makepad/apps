//! The duck in simulation: fourteen joints on a free body, feet on springs and Coulomb friction,
//! servos with their real torque and speed, stepped at 500 Hz under the 50 Hz control step.
//!
//! The tree is solved in generalized coordinates (the torso's velocity and the joints'), so joints
//! cannot drift apart. Contact springs, friction and the servos' stiffness are taken at the end of
//! the step (linearly implicit), which keeps stiff feet stable at 2 ms. Deterministic, and nothing
//! allocates after construction.
//!
//! The beak is outside the tree: its jaw weighs a gram or two, so it feels the head's motion and the
//! head does not feel its own.

use crate::cad::{BeakHinge, Duck, Joint, JointFrame, RigidBody, BEAK_LINK, DEFAULT_POSE};
use crate::control::{Controller, Robot, CONTROL_PERIOD};
use crate::dynamixel::{xl330, DxlError, JointReading, JointServo, MockServoBus, ServoBus, TICKS_PER_TURN};
use crate::imu::ImuSample;
use crate::math::*;
use crate::{JOINTS, SERVOS};

/// Physics steps in one control step.
pub const SUBSTEPS: usize = 10;
/// Seconds per physics step.
pub const STEP: f64 = CONTROL_PERIOD as f64 / SUBSTEPS as f64;

const GRAVITY: f64 = 9.81;
/// The torso's six velocities, linear then angular, then the joints'.
const DOFS: usize = 6 + JOINTS;
const LINKS: usize = 1 + JOINTS;
const HEAD: usize = Joint::HeadRoll as usize + 1;
/// The torso's pose, the joints' links' in their order, and the lower beak's ([`BEAK_LINK`]).
pub const LINK_POSES: usize = LINKS + 1;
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
    /// The air around the servos, in degrees Celsius.
    pub ambient_c: f64,
    /// How fast a servo warms at a torque, in K/s per (N m)^2: the winding's loss at stall, 7.4 W,
    /// into 18 g. An estimate.
    pub heating: f64,
    /// The share of its excess over the air a servo loses each second. An estimate.
    pub cooling: f64,
    /// The servos' supply without load, and the resistance of it and its wires, in ohm. The sag is
    /// reported and trips the servos' voltage limits; their torque is that of 5 V all the same.
    pub supply_v: f64,
    pub supply_ohm: f64,
}

impl Default for Physics {
    fn default() -> Self {
        Self { stiffness: 3000., damping: 12., friction: 0.8, rotor_inertia: 1.5e-3, gear_damping: 0.005, position_p_gain: 900, ambient_c: 25., heating: 1.7, cooling: 0.0033, supply_v: 5., supply_ohm: 0.07 }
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

impl Drive {
    const OFF: Self = Self { goal: None, gain: 0., max_torque_nm: 0. };

    /// The servo as a torque, and what an end velocity takes from it.
    fn torque(&self, angle: f64, rate: f64) -> (f64, f64) {
        let Some(goal) = self.goal else { return (0., 0.) };
        let back_emf = xl330::STALL_TORQUE_NM / xl330::NO_LOAD_RAD_S;
        let duty = self.gain * (goal - angle);
        let servo = if duty.abs() < 1. {
            (xl330::STALL_TORQUE_NM * duty, back_emf + STEP * xl330::STALL_TORQUE_NM * self.gain)
        } else {
            (xl330::STALL_TORQUE_NM * duty.signum(), back_emf)
        };
        let torque = servo.0 - servo.1 * rate;
        if torque.abs() > self.max_torque_nm { (self.max_torque_nm * torque.signum(), 0.) } else { servo }
    }
}

/// The jaw's angle and speed at the head and at the end of its travel, which are hard stops: it goes
/// no further, and what touches one has no speed towards it.
fn hard_stops(angle: f64, rate: f64, max_rad: f64) -> (f64, f64) {
    let outward = angle <= 0. && rate < 0. || angle >= max_rad && rate > 0.;
    (angle.clamp(0., max_rad), if outward { 0. } else { rate })
}

/// An end stop's torque, and what an end velocity takes from it.
fn end_stop(angle: f64, min_rad: f64, max_rad: f64) -> (f64, f64) {
    let beyond = angle - angle.clamp(min_rad, max_rad);
    if beyond == 0. { (0., 0.) } else { (-20. * beyond, 0.05 + STEP * 20.) }
}

/// Where a link's frame is in the world: a point `p` of its meshes, in m, is at `pos` + `quat` turning `p`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinkPose {
    pub pos: [f64; 3],
    /// Unit length, w first.
    pub quat: [f64; 4],
}
const _: () = assert!(size_of::<LinkPose>() <= 56 && !std::mem::needs_drop::<LinkPose>());

/// The lower beak's motion about its hinge.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BeakState {
    /// Zero when closed.
    pub angle_rad: f64,
    pub vel_rad_s: f64,
    /// What its servo gave in the last step.
    pub torque_nm: f64,
}
const _: () = assert!(size_of::<BeakState>() <= 24 && !std::mem::needs_drop::<BeakState>());

impl BeakState {
    /// The torque as a share of the stall torque.
    pub fn load_pct(&self) -> f64 {
        100. * self.torque_nm.abs() / xl330::STALL_TORQUE_NM
    }
}

/// A corner of a sole: where it is, and the force the ground gave it in the last step, in N.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FootContact {
    pub point: [f64; 3],
    pub force: [f64; 3],
}
const _: () = assert!(size_of::<FootContact>() <= 48 && !std::mem::needs_drop::<FootContact>());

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
    pub beak: BeakState,
    /// The beak servo's orders, which hold until they change.
    pub beak_drive: Drive,
    /// The servos' temperatures: the joints' in their order, then the beak's.
    pub temps_c: [f64; SERVOS],
    /// What is left of the servos' supply under the last step's current.
    pub voltage_v: f64,
    hinge: BeakHinge,
    /// The jaw's inertia about its hinge.
    jaw_inertia: f64,
    acceleration: Vec3,
    /// Of the head link's origin, where the head's IMU sits.
    head_acceleration: Vec3,
    /// Of the lower beak's hinge, which is in front of that.
    hinge_acceleration: Vec3,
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
        let (hinge, jaw) = (duck.beak, duck.beak.jaw);
        let arm = cross(hinge.axis, sub(jaw.com_m, hinge.origin_m));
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
            beak: BeakState::default(),
            beak_drive: Drive::OFF,
            temps_c: [physics.ambient_c; SERVOS],
            voltage_v: physics.supply_v,
            hinge,
            jaw_inertia: dot(hinge.axis, rotate(&jaw.inertia, hinge.axis)) + jaw.mass_kg * dot(arm, arm),
            acceleration: [0.; 3],
            head_acceleration: [0.; 3],
            hinge_acceleration: [0.; 3],
            steps: 0,
        };
        sim.pose(DEFAULT_POSE);
        sim
    }

    /// Puts the joints at these angles and the lowest point on the ground.
    pub(crate) fn pose(&mut self, angles: [f32; JOINTS]) {
        self.angles = angles.map(f64::from);
        self.position[2] = 0.;
        let poses = self.poses();
        self.position[2] = -self.contacts.iter().map(|c| self.contact_point(c, &poses)[2]).fold(f64::MAX, f64::min);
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

    /// Every link's pose in the world, for whoever draws the duck: a part goes at its
    /// [`Part::pose`](crate::cad::Part::pose), its millimetres scaled to metres.
    ///
    /// The lower beak's mesh is drawn closed in the head's frame, so its pose is the head's, turned
    /// about the hinge by the beak's angle.
    pub fn link_poses(&self) -> [LinkPose; LINK_POSES] {
        let poses = self.poses();
        let mut out = [LinkPose { pos: self.position, quat: self.quat_wxyz }; LINK_POSES];
        for (i, frame) in self.joints.iter().enumerate() {
            out[i + 1] = LinkPose { pos: poses[i + 1].origin, quat: quat_multiply(out[self.parents[i]].quat, axis_quat(frame.axis, self.angles[i])) };
        }
        let (hinge, angle) = (&self.hinge, self.beak.angle_rad);
        let slid = sub(hinge.origin_m, rotate(&axis_angle(hinge.axis, angle), hinge.origin_m));
        out[BEAK_LINK] = LinkPose {
            pos: add(poses[HEAD].origin, rotate(&poses[HEAD].rotation, slid)),
            quat: quat_multiply(out[HEAD].quat, axis_quat(hinge.axis, angle)),
        };
        out
    }

    /// The duck's centre of mass in the world.
    pub fn com_world(&self) -> Vec3 {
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

    /// The soles' corners, the left foot's four and then the right's. Around those that bear a load
    /// lies the support polygon.
    pub fn foot_contacts(&self) -> [FootContact; FOOT_CONTACTS] {
        let poses = self.poses();
        std::array::from_fn(|i| FootContact { point: self.contact_point(&self.contacts[i], &poses), force: self.contacts[i].force })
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
        let servos: [(f64, f64); JOINTS] = std::array::from_fn(|i| drives[i].torque(self.angles[i], self.rates[i]));
        for (i, frame) in self.joints.iter().enumerate() {
            let stop = end_stop(self.angles[i], frame.min_rad, frame.max_rad);
            mass[6 + i][6 + i] += STEP * (servos[i].1 + self.physics.gear_damping + stop.1);
            momentum[6 + i] += STEP * (servos[i].0 + stop.0);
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
        let (head_before, hinge_before) = self.head_velocities(&poses, &velocity);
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
        let (head_after, hinge_after) = self.head_velocities(&poses, &end);
        self.head_acceleration = scale(sub(head_after, head_before), 1. / STEP);
        self.hinge_acceleration = scale(sub(hinge_after, hinge_before), 1. / STEP);
        self.step_beak(&poses[HEAD].rotation);
        self.warm_servos();
        self.steps += 1;
    }

    /// The velocities of the head link's origin and of the lower beak's hinge.
    fn head_velocities(&self, poses: &[Pose; LINKS], velocity: &[f64; DOFS]) -> (Vec3, Vec3) {
        let head = &poses[HEAD];
        let hinge = add(head.origin, rotate(&head.rotation, self.hinge.origin_m));
        let at = |point: Vec3| Self::point_velocity(&self.joints, &self.parents, HEAD, point, poses, velocity);
        (at(head.origin), at(hinge))
    }

    /// The jaw on its servo, hanging in the moving head. The jaw's weight feels how its hinge is
    /// moved. What the head's turning does to the jaw's own inertia about the hinge is left out:
    /// that is a few thousandths of the rotor's.
    fn step_beak(&mut self, head: &Mat3) {
        let (jaw, hinge, BeakState { angle_rad: angle, vel_rad_s: rate, .. }) = (&self.hinge.jaw, &self.hinge, self.beak);
        let arm = rotate(&axis_angle(hinge.axis, angle), sub(jaw.com_m, hinge.origin_m));
        let weight = scale(self.felt(self.hinge_acceleration, head), -jaw.mass_kg);
        let servo = self.beak_drive.torque(angle, rate);
        let inertia = self.jaw_inertia + self.physics.rotor_inertia;
        let torque = servo.0 + dot(hinge.axis, cross(arm, weight));
        let end = (inertia * rate + STEP * torque) / (inertia + STEP * (servo.1 + self.physics.gear_damping));
        let (angle, end) = hard_stops(angle + STEP * end, end, hinge.max_rad);
        self.beak = BeakState { angle_rad: angle, vel_rad_s: end, torque_nm: servo.0 - servo.1 * end };
    }

    /// The servos' losses warm them, the air cools them, and their current pulls the supply down.
    fn warm_servos(&mut self) {
        let Physics { ambient_c, heating, cooling, supply_v, supply_ohm, .. } = self.physics;
        let mut current = 0.;
        for (i, temp) in self.temps_c.iter_mut().enumerate() {
            let torque = self.torques.get(i).copied().unwrap_or(self.beak.torque_nm);
            *temp += STEP * (heating * torque * torque - cooling * (*temp - ambient_c));
            current += torque.abs() / xl330::TORQUE_PER_AMP;
        }
        self.voltage_v = (supply_v - supply_ohm * current).max(0.);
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

    /// What an accelerometer feels at this world acceleration, in the frame of `rotation`.
    fn felt(&self, acceleration: Vec3, rotation: &Mat3) -> Vec3 {
        rotate(&transpose(rotation), add(acceleration, [0., 0., GRAVITY]))
    }

    fn sample(&self, quat: [f64; 4], spin: Vec3, acceleration: Vec3) -> ImuSample {
        let rotation = quat_matrix(quat);
        ImuSample {
            quat_wxyz: quat.map(|v| v as f32),
            gyro_rad_s: rotate(&transpose(&rotation), spin).map(|v| v as f32),
            accel_m_s2: self.felt(acceleration, &rotation).map(|v| v as f32),
            orientation_us: Some(self.time_us()),
            gyro_us: Some(self.time_us()),
        }
    }

    /// What the IMU in the body reads now.
    pub fn imu(&self) -> ImuSample {
        self.sample(self.quat_wxyz, self.spin, self.acceleration)
    }

    /// What the IMU in the head reads now, in the head's frame. It sits at the head link's origin.
    pub fn head_imu(&self) -> ImuSample {
        let poses = self.poses();
        let (mut spin, mut link) = (self.spin, HEAD);
        while link > 0 {
            spin = add(spin, scale(rotate(&poses[link].rotation, self.joints[link - 1].axis), self.rates[link - 1]));
            link = self.parents[link - 1];
        }
        self.sample(self.link_poses()[HEAD].quat, spin, self.head_acceleration)
    }

    /// One control step's worth of physics with the servos of `bus`: takes their goals, and leaves
    /// their registers reading what the joints did. A servo that shuts down or whose watchdog trips
    /// on the way stops pushing in the next physics step.
    pub fn run_servos(&mut self, bus: &mut MockServoBus, servos: &[JointServo; JOINTS], beak: Option<&JointServo>) {
        for _ in 0..SUBSTEPS {
            let drive = |servo: &JointServo| {
                let (gain, max_torque_nm) = bus.drive(servo).unwrap_or_default();
                Drive { goal: bus.goal(servo).map(f64::from), gain: drive_per_rad(gain), max_torque_nm }
            };
            let drives = std::array::from_fn(|i| drive(&servos[i]));
            self.beak_drive = beak.map_or(Drive::OFF, drive);
            self.step(&drives);
            bus.pass_time((STEP * 1e6).round() as u32);
            self.supply(bus, servos, beak);
        }
        self.write_motion(bus, servos, beak);
    }

    /// Gives every servo its voltage and temperature, which may make it shut down.
    fn supply(&self, bus: &mut MockServoBus, servos: &[JointServo; JOINTS], beak: Option<&JointServo>) {
        for (servo, temp) in servos.iter().chain(beak).zip(self.temps_c) {
            bus.set_supply(servo.id, self.voltage_v, temp);
        }
    }

    fn write_motion(&self, bus: &mut MockServoBus, servos: &[JointServo; JOINTS], beak: Option<&JointServo>) {
        for (i, servo) in servos.iter().enumerate() {
            bus.set_joint(servo, JointReading { position_rad: self.angles[i] as f32, velocity_rad_s: self.rates[i] as f32, torque_nm: self.torques[i] as f32, alert: false });
        }
        if let Some(servo) = beak {
            let BeakState { angle_rad, vel_rad_s, torque_nm } = self.beak;
            bus.set_joint(servo, JointReading { position_rad: angle_rad as f32, velocity_rad_s: vel_rad_s as f32, torque_nm: torque_nm as f32, alert: false });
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
        let (simulator, servos, beak) = (Simulator::new(duck, physics), duck.servos(), duck.beak_servo());
        let mut transport = MockServoBus::new(servos.iter().chain([&beak]).map(|servo| servo.id));
        simulator.supply(&mut transport, &servos, Some(&beak));
        simulator.write_motion(&mut transport, &servos, Some(&beak));
        Ok(Self { simulator, robot: Robot::start(ServoBus::new(transport, servos).with_beak(beak), controller, physics.position_p_gain)? })
    }

    /// One 50 Hz tick: the control step, then the physics it causes.
    pub fn tick(&mut self) -> Result<(), DxlError> {
        self.robot.tick(self.simulator.time_us(), &self.simulator.imu())?;
        let bus = &mut self.robot.bus;
        self.simulator.run_servos(&mut bus.transport, &bus.joints, bus.beak.as_ref());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BEAK_SERVO_ID;
    use crate::behavior::{DuckCommand, DuckMode, StopCause};
    use crate::cad::DuckDimensions;
    use crate::control::{observation, GaitController, PolicyController};
    use crate::imu::{projected_gravity, tilt};
    use crate::policy::{onnx_writer, MlpPolicy};

    /// The servos' resolution.
    const TICK_RAD: f64 = std::f64::consts::TAU / TICKS_PER_TURN as f64;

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
            let (poses, com) = (sim.poses(), sim.com_world());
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
        let (start, before) = (sim.com_world(), angular(&sim));
        let limp = [Drive { goal: None, gain: 0., max_torque_nm: 0. }; JOINTS];
        sim.step(&limp);
        let launch = scale(sub(sim.com_world(), start), 1. / STEP);
        for _ in 1..100 {
            sim.step(&limp);
        }
        let (moved, after) = (sub(sim.com_world(), start), angular(&sim));
        // 0.2 s of fall from the launch speed, and no turning force.
        assert!((moved[2] - (launch[2] * 0.2 - GRAVITY * 0.02)).abs() < 2e-3, "{moved:?} from {launch:?}");
        assert!((moved[0] - launch[0] * 0.2).abs() < 1e-3 && (moved[1] - launch[1] * 0.2).abs() < 1e-3);
        assert!(norm(sub(after, before)) < 0.03 * norm(before), "{before:?} became {after:?}");
        assert!(mass > 0.3);
    }

    fn placed(pose: &LinkPose, point: Vec3) -> Vec3 {
        add(pose.pos, rotate(&quat_matrix(pose.quat), point))
    }

    #[test]
    fn link_poses_put_the_parts_where_the_physics_has_them() {
        let model = duck();
        let mut sim = Simulator::new(&model, Physics::default());
        let lowest = |sim: &Simulator| {
            let poses = sim.link_poses();
            model.parts.iter().flat_map(|part| part.mesh.vertices.iter().map(|v| placed(&poses[part.pose], v.map(|v| f64::from(v) * 1e-3))[2]).collect::<Vec<_>>()).fold(f64::MAX, f64::min)
        };
        assert!(lowest(&sim).abs() < 1e-6, "the drawn soles stand on the ground: {}", lowest(&sim));
        // Any pose at all: the quaternions turn as the physics' matrices do.
        sim.quat_wxyz = quat_multiply(axis_quat([0., 0., 1.], 2.), axis_quat([1., 0., 0.], -0.7));
        sim.position = [1., -2., 0.5];
        sim.angles = std::array::from_fn(|i| (i as f64 * 1.3).sin() * 0.5);
        let (poses, own) = (sim.link_poses(), sim.poses());
        for (pose, own) in poses.iter().zip(&own) {
            assert_eq!(pose.pos, own.origin);
            let (drawn, exact) = (quat_matrix(pose.quat), own.rotation);
            assert!((0..9).all(|i| (drawn[i / 3][i % 3] - exact[i / 3][i % 3]).abs() < 1e-12));
        }
        for (contact, seen) in sim.contacts.iter().zip(sim.foot_contacts()) {
            assert!(norm(sub(placed(&poses[contact.link], contact.point), seen.point)) < 1e-12);
        }
        // The beak: with the head while closed; open, its hinge stays and its tip goes down.
        assert_eq!(poses[BEAK_LINK], poses[HEAD]);
        sim.beak.angle_rad = 0.5;
        let open = sim.link_poses();
        let (hinge, tip) = (model.beak.origin_m, add(model.beak.origin_m, [0.03, 0., 0.]));
        assert!(norm(sub(placed(&open[BEAK_LINK], hinge), placed(&open[HEAD], hinge))) < 1e-12);
        let moved = rotate(&transpose(&own[HEAD].rotation), sub(placed(&open[BEAK_LINK], tip), placed(&open[HEAD], tip)));
        assert!(norm(sub(moved, [0.03 * (0.5f64.cos() - 1.), 0., -0.03 * 0.5f64.sin()])) < 1e-12, "{moved:?}");
        // Open all the way it stays clear of the head's front and of the upper beak.
        let lower = model.parts.iter().find(|part| part.pose == BEAK_LINK).unwrap();
        assert_eq!(lower.mesh.name, "beak_lower");
        let turn = axis_angle(model.beak.axis, model.beak.max_rad);
        for v in &lower.mesh.vertices {
            let closed = sub(v.map(|v| f64::from(v) * 1e-3), hinge);
            let [x, _, z] = rotate(&turn, closed);
            assert!(x > -1e-6 && z < closed[2] + 1e-9, "{closed:?} went to {x}, {z}");
        }
    }

    #[test]
    fn the_head_imu_turns_with_the_neck_and_head() {
        let mut sim = Simulator::new(&duck(), Physics::default());
        assert_eq!(sim.head_imu(), sim.imu());
        let near = |a: [f32; 3], b: [f64; 3]| (0..3).all(|i| (f64::from(a[i]) - b[i]).abs() < 1e-5);
        // Nose down by the neck and the head pitch together, turning at both joints' speeds.
        let (neck, pitch, yaw) = (Joint::NeckPitch as usize, Joint::HeadPitch as usize, Joint::HeadYaw as usize);
        (sim.angles[neck], sim.angles[pitch]) = (0.2, 0.3);
        (sim.rates[neck], sim.rates[pitch]) = (1., 2.);
        let head = sim.head_imu();
        assert!(near(head.gyro_rad_s, [0., 3., 0.]), "{head:?}");
        assert!(near(projected_gravity(head.quat_wxyz), [0.5f64.sin(), 0., -0.5f64.cos()]), "{head:?}");
        assert!(near(head.accel_m_s2, [-GRAVITY * 0.5f64.sin(), 0., GRAVITY * 0.5f64.cos()]), "{head:?}");
        assert!((tilt(sim.imu().quat_wxyz), sim.imu().gyro_rad_s) == (0., [0.; 3]), "the body has not moved");
        // Looking left: the head's nod is about what is now its own right-forward axis.
        sim.angles[yaw] = std::f64::consts::FRAC_PI_2;
        assert!(near(sim.head_imu().gyro_rad_s, [3., 0., 0.]), "{:?}", sim.head_imu());
        // Falling freely, neither feels its weight; the head's turns keep the rest.
        let mut sim = Simulator::new(&duck(), Physics::default());
        sim.position[2] = 5.;
        sim.angles = [0.; JOINTS];
        sim.step(&[Drive::OFF; JOINTS]);
        assert!(norm(sim.head_imu().accel_m_s2.map(f64::from)) < 0.5, "{:?}", sim.head_imu());
    }

    #[test]
    fn the_beak_follows_the_command_over_the_bus() {
        let mut duck = gait_duck();
        let say = |beak_open| DuckCommand { beak_open, mode: DuckMode::Stand, ..Default::default() };
        let full = duck.simulator.hinge.max_rad;
        (0..50).for_each(|_| command(&mut duck, say(0.5)));
        assert!((duck.simulator.beak.angle_rad - 0.5 * full).abs() < 0.02, "{:?}", duck.simulator.beak);
        assert!(duck.simulator.beak.load_pct() < 5.);
        let health = duck.robot.bus.health[JOINTS];
        assert_eq!((health.id, health.online), (BEAK_SERVO_ID, true));
        assert!((f64::from(health.angle_rad) - duck.simulator.beak.angle_rad).abs() < 0.01 && (f64::from(health.goal_rad) - 0.5 * full).abs() < TICK_RAD);
        // Unplugged it lets go and the duck stands on; plugged in again it follows.
        duck.robot.bus.transport.set_disconnected(1 << (BEAK_SERVO_ID - 1));
        (0..50).for_each(|_| command(&mut duck, say(1.)));
        assert!(!duck.robot.bus.health[JOINTS].online && duck.simulator.beak.torque_nm == 0.);
        assert_eq!(duck.robot.control.brain.mode(), DuckMode::Stand);
        duck.robot.bus.transport.set_disconnected(0);
        (0..50).for_each(|_| command(&mut duck, say(1.)));
        assert!((duck.simulator.beak.angle_rad - full).abs() < 0.02 && duck.robot.bus.health[JOINTS].online);
        (0..50).for_each(|_| command(&mut duck, say(0.)));
        assert!(duck.simulator.beak.angle_rad.abs() < 0.02);
        assert!(lean(&duck.simulator) < 0.12);
    }

    #[test]
    fn servos_warm_with_their_torque_and_overheating_stops_it() {
        let (duck_model, mut duck) = (duck(), gait_duck());
        let stand = DuckCommand { mode: DuckMode::Stand, ..Default::default() };
        (0..100).for_each(|_| command(&mut duck, stand));
        let sim = &duck.simulator;
        assert!(sim.temps_c.iter().all(|temp| (25. ..30.).contains(temp)), "{:?}", sim.temps_c);
        assert!(sim.temps_c[3] > sim.temps_c[12], "the knee works harder than the head's yaw: {:?}", sim.temps_c);
        assert!((4.5..5.).contains(&sim.voltage_v), "{}", sim.voltage_v);
        let health = duck.robot.bus.health[3];
        assert!((f64::from(health.voltage_v) - sim.voltage_v).abs() < 0.2 && health.temp_c >= 25., "{health:?}");
        assert!((1. ..50.).contains(&duck.robot.bus.stats.bus_load_pct), "{:?}", duck.robot.bus.stats);
        // At a torque held it settles where heating and cooling are even, along the exponential.
        let mut still = Simulator::new(&duck_model, Physics { cooling: 0.5, ..Physics::default() });
        still.torques[0] = 0.4;
        (0..1000).for_each(|_| still.warm_servos());
        let settled = 1.7 * 0.16 / 0.5;
        assert!((still.temps_c[0] - 25. - settled * (1. - (-1f64).exp())).abs() < 1e-3, "{}", still.temps_c[0]);
        assert_eq!(still.temps_c[1], 25.);
        assert!((still.voltage_v - (5. - 0.07 * 0.4 / 0.354)).abs() < 1e-12);
        // A knee past its limit reports it, and the duck lets go.
        duck.simulator.temps_c[3] = 75.;
        (0..5).for_each(|_| command(&mut duck, stand));
        assert_eq!(duck.robot.control.brain.stop_cause(), Some(StopCause::ServoFault));
    }

    #[test]
    fn bus_faults_are_counted_and_a_lost_joint_stops_it() {
        let mut duck = gait_duck();
        let stand = DuckCommand { mode: DuckMode::Stand, ..Default::default() };
        duck.robot.bus.transport.drop_per_mille = 20;
        (0..100).for_each(|_| command(&mut duck, stand));
        let stats = duck.robot.bus.stats;
        println!("{stats:?}");
        assert!(stats.retries > 10 && stats.crc_errors == 0);
        assert_eq!(duck.robot.control.brain.mode(), DuckMode::Stand, "it stands through a few lost packets");
        duck.robot.bus.transport.drop_per_mille = 0;
        duck.robot.bus.transport.set_disconnected(1 << 3);
        (0..6).for_each(|_| command(&mut duck, stand));
        assert_eq!(duck.robot.control.brain.stop_cause(), Some(StopCause::ServoLost));
        assert!(!duck.robot.bus.health[3].online && duck.robot.bus.health[4].online);
        assert!(duck.robot.bus.stats.dropped >= stats.dropped + 5);
    }

    #[test]
    fn a_joint_that_loses_its_power_for_a_tick_stops_it() {
        let mut duck = gait_duck();
        let stand = DuckCommand { mode: DuckMode::Stand, ..Default::default() };
        (0..50).for_each(|_| command(&mut duck, stand));
        duck.robot.bus.transport.set_disconnected(1 << 3);
        command(&mut duck, stand);
        duck.robot.bus.transport.set_disconnected(0);
        assert_eq!(duck.robot.control.brain.mode(), DuckMode::Stand, "one silent tick alone is no loss");
        command(&mut duck, stand);
        assert_eq!(duck.robot.control.brain.stop_cause(), Some(StopCause::ServoFault));
        assert_eq!((duck.robot.control.telemetry.mode, duck.robot.control.telemetry.stop), (DuckMode::EmergencyStop, Some(StopCause::ServoFault)));
        assert!(duck.robot.bus.joints.iter().all(|servo| duck.robot.bus.transport.goal(servo).is_none()));
        // Limp and up again: the joint is back with the rest, its volatile settings too.
        duck.robot.control.brain.reset();
        command(&mut duck, DuckCommand { mode: DuckMode::Limp, ..Default::default() });
        command(&mut duck, DuckCommand::default());
        let bus = &duck.robot.bus;
        assert!(bus.joints.iter().all(|servo| bus.transport.goal(servo).is_some()));
        assert_eq!(bus.transport.drive(&bus.joints[3]), bus.transport.drive(&bus.joints[4]));
    }

    #[test]
    fn the_beak_wakes_where_it_was_put() {
        let mut duck = gait_duck();
        let say = |mode| DuckCommand { beak_open: 1., mode, ..Default::default() };
        (0..50).for_each(|_| command(&mut duck, say(DuckMode::Idle)));
        let full = duck.simulator.hinge.max_rad;
        assert!((duck.simulator.beak.angle_rad - full).abs() < 0.02);
        (0..5).for_each(|_| command(&mut duck, say(DuckMode::Limp)));
        // Closed by hand while limp.
        let beak = duck.robot.bus.beak.unwrap();
        duck.simulator.beak = BeakState { angle_rad: 0.1, ..Default::default() };
        duck.robot.bus.transport.set_joint(&beak, JointReading { position_rad: 0.1, ..Default::default() });
        // Up again, its first goal lost: the last packet but the health poll's two requests and answers.
        // The joints get no goal in that tick: they hold where they were found.
        let mut bus_only = |lost: bool| {
            let us = duck.simulator.time_us();
            duck.robot.control.brain.command(say(DuckMode::Idle), us).unwrap();
            if lost {
                // The reading, then each servo's settings, 6 writes and 1 read, and its torque.
                let before = 1 + SERVOS + 2 * SERVOS * (1 + 7 + 1);
                duck.robot.bus.transport.faults = (0..before).map(|_| None).chain([Some(crate::dynamixel::Fault::Drop)]).collect();
            }
            duck.robot.tick(us, &duck.simulator.imu()).unwrap();
            assert!(duck.robot.bus.transport.faults.is_empty());
            (f64::from(duck.robot.bus.transport.goal(&beak).unwrap()), f64::from(duck.robot.bus.health[JOINTS].goal_rad))
        };
        let (held, sent) = bus_only(true);
        assert!((held - 0.1).abs() < TICK_RAD, "it holds where it was put: {held}");
        assert!((sent - 0.26).abs() < 2. * TICK_RAD, "the lost goal: {sent}");
        // The next goal goes on from there, no faster than the beak may move.
        let (next, _) = bus_only(false);
        assert!((next - 0.42).abs() < 3. * TICK_RAD, "{next}");
    }

    #[test]
    fn servos_let_go_when_every_packet_is_lost() {
        let mut duck = gait_duck();
        let stand = DuckCommand { mode: DuckMode::Stand, ..Default::default() };
        (0..50).for_each(|_| command(&mut duck, stand));
        duck.robot.bus.transport.drop_per_mille = 1000;
        (0..4).for_each(|_| command(&mut duck, stand));
        assert!(duck.simulator.torques.iter().any(|torque| *torque != 0.), "nobody could tell them yet");
        (0..2).for_each(|_| command(&mut duck, stand));
        assert_eq!(duck.robot.control.brain.stop_cause(), Some(StopCause::ServoLost));
        assert!(duck.simulator.torques.iter().chain([&duck.simulator.beak.torque_nm]).all(|torque| *torque == 0.));
        duck.robot.bus.transport.drop_per_mille = 0;
        duck.robot.control.brain.reset();
        command(&mut duck, DuckCommand { mode: DuckMode::Limp, ..Default::default() });
        (0..5).for_each(|_| command(&mut duck, DuckCommand::default()));
        assert_eq!(duck.robot.control.brain.mode(), DuckMode::Idle);
        assert!(duck.robot.bus.joints.iter().all(|servo| duck.robot.bus.transport.goal(servo).is_some()));
    }

    #[test]
    fn a_sag_shorter_than_a_tick_shuts_a_servo_down() {
        let model = duck();
        let (servos, beak) = (model.servos(), model.beak_servo());
        // The beak alone on a weak supply: its first push pulls the voltage under the limit.
        let mut sim = Simulator::new(&model, Physics { supply_v: 3.7, supply_ohm: 0.5, ..Physics::default() });
        let mut bus = ServoBus::new(MockServoBus::new(1..=BEAK_SERVO_ID), servos).with_beak(beak);
        sim.supply(&mut bus.transport, &servos, Some(&beak));
        sim.write_motion(&mut bus.transport, &servos, Some(&beak));
        bus.enable(900).unwrap();
        servos.iter().for_each(|servo| bus.write(servo.id, crate::dynamixel::register::TORQUE_ENABLE, [0]).unwrap());
        bus.write_beak(0.125, 1.).unwrap();
        sim.run_servos(&mut bus.transport, &servos, Some(&beak));
        assert!(sim.voltage_v > 3.55, "it is over by the end of the tick: {}", sim.voltage_v);
        assert_eq!(bus.read(BEAK_SERVO_ID, crate::dynamixel::register::HARDWARE_ERROR_STATUS), Ok([crate::dynamixel::hardware_error::INPUT_VOLTAGE]));
        assert_eq!((bus.transport.goal(&beak), sim.beak.torque_nm), (None, 0.));
        assert!(sim.beak.angle_rad < 0.02, "it let go after the first step: {:?}", sim.beak);
    }

    #[test]
    fn the_jaw_stays_between_the_beak_and_its_end() {
        let model = duck();
        let mut sim = Simulator::new(&model, Physics::default());
        let part = |name| model.parts.iter().find(|part| part.mesh.name == name).unwrap();
        let mouth = part("beak_upper").mesh.vertices.iter().map(|v| f64::from(v[2]) * 1e-3).fold(f64::MAX, f64::min);
        let (hinge, full) = (model.beak, model.beak.max_rad);
        let jaw: Vec<Vec3> = part("beak_lower").mesh.vertices.iter().map(|v| sub(v.map(|v| f64::from(v) * 1e-3), hinge.origin_m)).collect();
        let (mut fastest, mut stops) = (0f64, [0; 2]);
        for step in 0..600 {
            // Slammed open and shut as hard as the servo can, with goals past both ends.
            let goal = if step / 100 % 2 == 0 { 2. } else { -2. };
            sim.beak_drive = Drive { goal: Some(goal), gain: drive_per_rad(900), max_torque_nm: xl330::STALL_TORQUE_NM };
            sim.step(&DEFAULT_POSE.map(|goal| Drive { goal: Some(goal.into()), gain: drive_per_rad(900), max_torque_nm: 0.45 }));
            let BeakState { angle_rad: angle, vel_rad_s: rate, .. } = sim.beak;
            assert!((0. ..=full).contains(&angle), "step {step}: {angle}");
            assert!((angle > 0. || rate >= 0.) && (angle < full || rate <= 0.), "step {step}: {rate}");
            let turn = axis_angle(hinge.axis, angle);
            for point in &jaw {
                let [x, _, z] = rotate(&turn, *point);
                assert!(x > -1e-6 && hinge.origin_m[2] + z < mouth, "step {step}: {point:?} at {x}, {z}");
            }
            fastest = fastest.max(rate.abs());
            stops[0] += usize::from(angle == 0. && step > 0);
            stops[1] += usize::from(angle == full);
        }
        assert!(fastest > 5. && stops.iter().all(|&steps| steps > 100), "{fastest} rad/s, {stops:?}");
        // Exactly at a stop, past it, and on the way back.
        for (moved, rate, after) in [(0., -1., (0., 0.)), (full, 1., (full, 0.)), (-0.1, -1., (0., 0.)), (full + 0.1, 1., (full, 0.)), (0., 1., (0., 1.)), (full, -1., (full, -1.))] {
            assert_eq!(hard_stops(moved, rate, full), after, "{moved} at {rate}");
        }
    }

    #[test]
    fn the_jaw_feels_its_hinge_and_not_the_heads_origin() {
        let mut sim = Simulator::new(&duck(), Physics::default());
        sim.position[2] = 5.;
        sim.spin = [0., 0., 10.];
        sim.rates[Joint::HeadPitch as usize] = 5.;
        // Half open, so that it is free to swing.
        sim.beak.angle_rad = 0.3;
        let head_spin = |sim: &Simulator| rotate(&quat_matrix(sim.link_poses()[HEAD].quat), sim.head_imu().gyro_rad_s.map(f64::from));
        let arm = |sim: &Simulator| rotate(&quat_matrix(sim.link_poses()[HEAD].quat), sim.hinge.origin_m);
        let (before, from) = (head_spin(&sim), arm(&sim));
        sim.step(&[Drive::OFF; JOINTS]);
        let (after, to) = (head_spin(&sim), arm(&sim));
        let (turning, spin, arm) = (scale(sub(after, before), 1. / STEP), scale(add(before, after), 0.5), scale(add(from, to), 0.5));
        let expected = add(cross(turning, arm), cross(spin, cross(spin, arm)));
        let offset = sub(sim.hinge_acceleration, sim.head_acceleration);
        assert!(norm(expected) > 3., "{expected:?}");
        assert!(norm(sub(offset, expected)) < 0.05 * norm(expected), "{offset:?} is not {expected:?}");
        // The jaw, hanging free, takes up the speed that its hinge's acceleration gives it.
        let (jaw, hinge, head) = (&sim.hinge.jaw, &sim.hinge, quat_matrix(sim.link_poses()[HEAD].quat));
        let com = rotate(&axis_angle(hinge.axis, 0.3), sub(jaw.com_m, hinge.origin_m));
        let swing = |acceleration: Vec3| {
            let felt = rotate(&transpose(&head), add(acceleration, [0., 0., GRAVITY]));
            let torque = dot(hinge.axis, cross(com, scale(felt, -jaw.mass_kg)));
            STEP * torque / (sim.jaw_inertia + sim.physics.rotor_inertia + STEP * sim.physics.gear_damping)
        };
        let (by_hinge, by_head) = (swing(add(sim.head_acceleration, expected)), swing(sim.head_acceleration));
        println!("jaw {} rad/s, by its hinge {by_hinge}, by the head's origin {by_head}", sim.beak.vel_rad_s);
        assert!((sim.beak.vel_rad_s - by_hinge).abs() < 0.1 * (by_hinge - by_head).abs(), "{} is not {by_hinge}", sim.beak.vel_rad_s);
    }

    #[test]
    fn it_balances_only_on_a_live_orientation_and_a_live_rate() {
        use crate::imu::{fifo_tag, Lsm6dsv16x};
        // Upright and still, as the FIFO says it.
        let [rotation, gyro, accel] = [fifo_tag::GAME_ROTATION_VECTOR, fifo_tag::GYROSCOPE, fifo_tag::ACCELEROMETER].map(|tag| [tag << 3, 0, 0, 0, 0, 0, 0]);
        let stand = DuckCommand { mode: DuckMode::Stand, ..Default::default() };
        // What still comes after a second: without the orientation, and without the rate.
        for (start, rest) in [([gyro, accel], None), ([rotation, accel], None), ([rotation, gyro], Some([gyro, accel])), ([rotation, gyro], Some([rotation, accel]))] {
            let (mut duck, mut imu) = (gait_duck(), Lsm6dsv16x::default());
            let mut tick = |words: [[u8; 7]; 2]| {
                let now = duck.simulator.time_us();
                imu.take_fifo(words.as_flattened(), now).unwrap();
                duck.robot.control.brain.command(stand, now).unwrap();
                duck.robot.tick(now, &imu.sample.imu).unwrap();
                duck.simulator.run_servos(&mut duck.robot.bus.transport, &duck.robot.bus.joints, None);
                (duck.robot.control.brain.mode(), duck.robot.control.brain.stop_cause())
            };
            let after = (0..50).map(|_| tick(start)).last().unwrap();
            let Some(rest) = rest else {
                assert_eq!(after, (DuckMode::Idle, None), "never both measured, it does not rise");
                continue;
            };
            assert_eq!(after, (DuckMode::Stand, None));
            // Two periods old is still good; at three it stops.
            assert_eq!([tick(rest), tick(rest)], [(DuckMode::Stand, None); 2]);
            assert_eq!(tick(rest), (DuckMode::EmergencyStop, Some(StopCause::ImuLost)));
        }
    }

    #[test]
    fn it_stands_for_five_seconds() {
        let mut duck = gait_duck();
        let (weight, start) = (duck.simulator.com_world(), std::time::Instant::now());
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
        let (sim, com) = (&duck.simulator, duck.simulator.com_world());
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
        let start = duck.simulator.com_world();
        let mut order = Vec::new();
        for _ in 0..300 {
            command(&mut duck, DuckCommand { vx: 0.1, mode: DuckMode::Walk, ..Default::default() });
            let [left, right] = duck.simulator.foot_loads().map(|load| load > 0.3);
            if left != right && order.last() != Some(&left) {
                order.push(left);
            }
        }
        let moved = sub(duck.simulator.com_world(), start);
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
        assert_eq!(first.2.balance_us(), Some(1_200_000));
    }
}
