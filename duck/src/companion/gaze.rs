//! Where the head looks: from a point in the room to the neck's four joints, and the smooth way there.
//!
//! All angles here are the drawn duck's: neck and pitch positive nose down, yaw positive to the left,
//! roll positive to the right. [`for_body`] turns them into the command for the body that is there.
use crate::daemon::tof::sensor_m;
use fab_microduck::imu::normalized;

/// Neck, pitch, yaw, roll, rad.
pub type Head = [f32; 4];

/// How far each joint may be asked to go from rest, rad: the least of what the drawn duck's joints, the
/// policies and the model's own tool allow.
pub const HEAD_MOST: Head = [0.5, 0.5, 0.87, 0.43];
/// The fastest that a target is followed, rad/s and rad/s².
pub const HEAD_SPEED: Head = [1.5, 1.5, 3., 2.];
pub const HEAD_ACCEL: Head = [14., 14., 26., 20.];
/// The same for the whole pose, with all that is laid over the gaze: room for a nod on the beat, and none
/// for a jerk.
pub const POSE_SPEED: f32 = 5.;
pub const POSE_ACCEL: f32 = 40.;
/// How directly a small error is closed, 1/s: by the gaze, and by the whole pose.
const STIFFNESS: f32 = 9.;
const POSE_STIFFNESS: f32 = 25.;

/// The same pose as the joints of this body take it. The stock robot's neck and roll servos turn the
/// other way round, see [`fab_microduck::alpha`].
pub fn for_body([neck, pitch, yaw, roll]: Head, is_stock: bool) -> Head {
    if is_stock { [-neck, pitch, yaw, -roll] } else { [neck, pitch, yaw, roll] }
}

/// A look to the side and down, shared between neck and head.
pub fn look(yaw: f32, down: f32, roll: f32) -> Head {
    clamped([down / 2., down / 2., yaw, roll])
}

pub fn clamped(head: Head) -> Head {
    std::array::from_fn(|i| if head[i].is_finite() { head[i].clamp(-HEAD_MOST[i], HEAD_MOST[i]) } else { 0. })
}

/// `v` as seen from a body turned by `quat`, w first.
fn unturned([w, x, y, z]: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let t = [2. * (z * v[1] - y * v[2]), 2. * (x * v[2] - z * v[0]), 2. * (y * v[0] - x * v[1])];
    [v[0] + w * t[0] + z * t[1] - y * t[2], v[1] + w * t[1] + x * t[2] - z * t[0], v[2] + w * t[2] + y * t[0] - x * t[1]]
}

/// The pose with which the eye looks at `target`. `torso` is how the body is turned, `pivot` where the
/// head is; all in the room's frame, in m. `is_stock` tells whose eye it is. A target out of reach is looked towards. `None` for one that
/// is no place, or inside the head.
pub fn aim(torso: [f32; 4], pivot: [f32; 3], target: [f32; 3], roll: f32, is_stock: bool) -> Option<Head> {
    let [x, y, z] = unturned(normalized(torso)?, [0, 1, 2].map(|i| target[i] - pivot[i]));
    let far = (x * x + y * y + z * z).sqrt();
    if !far.is_finite() || far < 0.05 {
        return None;
    }
    // The eye sits over the pivot, so it must look down a little more.
    let up = (z / far).clamp(-1., 1.).asin() - (sensor_m(is_stock)[2] as f32 / far).asin();
    // First what the neck can turn: from there on, up and down stay well defined.
    let side = y.atan2(x).clamp(-HEAD_MOST[2], HEAD_MOST[2]);
    let to = [up.cos() * side.cos(), up.cos() * side.sin(), up.sin()];
    // The head yaws on top of its pitch.
    Some(look(to[1].clamp(-1., 1.).asin(), (-to[2]).atan2(to[0]), roll))
}

/// One joint's way to its target: as fast as it may, and braking in time, so that it does not swing past.
fn approach(at: &mut f32, speed: &mut f32, target: f32, stiffness: f32, most_speed: f32, most_accel: f32, seconds: f32) {
    let error = target - *at;
    // Braking at less than the limit leaves room for the steps in time. Close by, the error dies away
    // by itself; the two meet with the same slope.
    let brake = 0.7 * most_accel;
    let near = brake / (stiffness * stiffness);
    let wanted = if error.abs() <= near { stiffness * error.abs() } else { (2. * brake * (error.abs() - near / 2.)).sqrt() };
    let wanted = wanted.min(most_speed).copysign(error);
    *speed += (wanted - *speed).clamp(-most_accel * seconds, most_accel * seconds);
    *at += *speed * seconds;
}

/// The head on its way.
#[derive(Clone, Copy, Debug, Default)]
pub struct Gaze {
    pub at: Head,
    speed: Head,
}

impl Gaze {
    pub fn from(at: Head) -> Self {
        Self { at: clamped(at), speed: [0.; 4] }
    }

    pub fn step(&mut self, target: Head, seconds: f32) -> Head {
        let target = clamped(target);
        for i in 0..4 {
            approach(&mut self.at[i], &mut self.speed[i], target[i], STIFFNESS, HEAD_SPEED[i], HEAD_ACCEL[i], seconds);
        }
        self.at = clamped(self.at);
        self.at
    }

    /// Follows the whole pose closely, within [`POSE_SPEED`] and [`POSE_ACCEL`].
    pub fn chase(&mut self, target: Head, seconds: f32) {
        let target = clamped(target);
        for i in 0..4 {
            approach(&mut self.at[i], &mut self.speed[i], target[i], POSE_STIFFNESS, POSE_SPEED, POSE_ACCEL, seconds);
        }
        self.at = clamped(self.at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::tof::{place, turn, HEAD_LINK};
    use fab_microduck::cad::{DuckDimensions, Joint};
    use fab_microduck::sim::{Physics, Simulator};
    use fab_microduck::{alpha, JOINTS};

    const DT: f32 = 0.02;

    /// Both bodies, standing, and turned somewhere.
    fn bodies() -> [(Simulator, bool); 2] {
        let mut drawn = Simulator::new(&DuckDimensions::default().build().unwrap(), Physics::default());
        let mut stock = alpha::init_sim(Physics::default());
        for sim in [&mut drawn, &mut stock] {
            (sim.position, sim.quat_wxyz) = ([0.4, -0.2, 0.12], [0.9553365, 0., 0., 0.2955202]);
        }
        [(drawn, false), (stock, true)]
    }

    #[test]
    fn both_bodies_look_at_what_they_are_told_to() {
        for (mut sim, is_stock) in bodies() {
            let rest = sim.angles;
            // A face, a ball on the floor, a toy to the right, each from the duck.
            for (ahead, left, up) in [(0.65, 0.1, 0.55), (0.35, 0.08, -0.1), (0.5, -0.35, 0.2), (2., 0., 0.4)] {
                let target = place(&sim.link_poses()[0], [ahead, left, up]);
                // The pivot moves with the neck, so it is looked up again as it goes.
                for _ in 0..12 {
                    let poses = sim.link_poses();
                    let head = aim(poses[0].quat.map(|v| v as f32), poses[HEAD_LINK].pos.map(|v| v as f32), target.map(|v| v as f32), 0., is_stock).unwrap();
                    for (i, angle) in for_body(head, is_stock).into_iter().enumerate() {
                        let joint = Joint::NeckPitch as usize + i;
                        sim.angles[joint] = rest[joint] + f64::from(angle);
                    }
                }
                let head = sim.link_poses()[HEAD_LINK];
                let (eye, forward) = (place(&head, sensor_m(is_stock)), turn(head.quat, [1., 0., 0.]));
                let to = [0, 1, 2].map(|i| target[i] - eye[i]);
                let far = to.iter().map(|v| v * v).sum::<f64>().sqrt();
                let off = (to.iter().zip(forward).map(|(a, b)| a * b).sum::<f64>() / far).clamp(-1., 1.).acos();
                assert!(off < 0.05, "stock {is_stock}, {ahead} {left} {up}: off by {off:.3} rad");
            }
        }
    }

    #[test]
    fn no_joint_is_asked_for_more_than_it_has() {
        let servos = DuckDimensions::default().build().unwrap().servos();
        let stock = alpha::body().servos();
        let rest = fab_microduck::policy_set::JointAxisMap::real_hardware().standing_pose();
        for i in 0..4 {
            let joint = JOINTS - 4 + i;
            assert!(servos[joint].min_rad <= -HEAD_MOST[i] && servos[joint].max_rad >= HEAD_MOST[i], "{joint}");
            assert!(stock[joint].min_rad <= rest[joint] - HEAD_MOST[i] && stock[joint].max_rad >= rest[joint] + HEAD_MOST[i], "{joint}");
            assert!(HEAD_SPEED[i] < servos[joint].max_rad_s);
        }
        let mut gaze = Gaze::default();
        for step in 0..4000u32 {
            // Targets all around, also behind and far over it, and some that are no numbers.
            let angle = step as f32 * 0.7;
            let target = [angle.cos() * 0.4, angle.sin() * 0.4, (angle * 0.3).sin() * 3.];
            let target = if step % 97 == 0 { [f32::NAN; 3] } else { target };
            let head = aim([1., 0., 0., 0.], [0., 0., 0.2], target, angle.sin(), false).unwrap_or([f32::INFINITY, f32::NAN, 9., -9.]);
            for (at, most) in gaze.step(head, DT).into_iter().zip(HEAD_MOST) {
                assert!(at.abs() <= most, "{at}");
            }
        }
        assert_eq!(aim([1., 0., 0., 0.], [0.; 3], [0.01, 0., 0.], 0., false), None);
        assert_eq!(aim([0.; 4], [0.; 3], [1., 0., 0.], 0., false), None);
    }

    #[test]
    fn the_head_glides_there_within_its_limits_and_does_not_swing_past() {
        let target = [0.45, -0.45, 0.8, 0.3];
        let mut gaze = Gaze::default();
        let (mut last, mut speed) = (gaze.at, [0.; 4]);
        for step in 0..100 {
            let now = gaze.step(target, DT);
            for i in 0..4 {
                let v = (now[i] - last[i]) / DT;
                assert!(v.abs() <= HEAD_SPEED[i] * 1.001 && (v - speed[i]).abs() <= HEAD_ACCEL[i] * DT * 1.01, "joint {i}, step {step}");
                assert!(now[i].abs() <= target[i].abs() + 0.004, "joint {i} went past: {}", now[i]);
                speed[i] = v;
            }
            last = now;
        }
        assert!(last.iter().zip(target).all(|(at, to)| (at - to).abs() < 0.005), "{last:?}");
    }
}
