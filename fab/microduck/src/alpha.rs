//! The stock robot's body for the simulator: the one the shipped policies are trained on.
//!
//! Its knees bend backwards, a bird's way, and [`cad`](crate::cad)'s bend forwards, so no choice of
//! signs and zeros puts those policies on the drawn duck's legs in a way that gets it off the floor.
//! Here every joint's axis and zero are the robot's own.
//!
//! The joints' places and axes are measured: they follow from the link poses and joint angles that a
//! robot reports of itself, which fit each other to a hundredth of a millimetre. Masses, hulls, feet and
//! joint ranges are estimates, for a robot of 25 cm and under 0.8 kg: weigh and measure one.

use crate::cad::{box_mesh, BeakHinge, Bounds, Duck, DuckDimensions, Joint, JointFrame, Material, Part, PartMesh, RigidBody, BEAK_LINK, BEAK_OPEN_RAD};
use crate::math::{add, scale, sub, Vec3};
use crate::policy_set::JointAxisMap;
use crate::sim::{Physics, Simulator};
use crate::JOINTS;

/// Where each joint is with all angles zero, in the torso's frame in mm, and its axis. In
/// [`Joint::ALL`]'s order.
const JOINT_FRAMES: [(Vec3, Vec3); JOINTS] = [
    ([7.14, 17.5, -5.], [0., 0., -1.]),
    ([23.74, 17.5, -17.5], [1., 0., 0.]),
    ([5.24, 38.5, -17.5], [0., 1., 0.]),
    ([-30.53, 38.5, -39.5], [0., -1., 0.]),
    ([-30.53, 65., -81.5], [0., 1., 0.]),
    ([7.14, -17.5, -5.], [0., 0., -1.]),
    ([23.74, -17.5, -17.5], [1., 0., 0.]),
    ([5.24, -38.5, -17.5], [0., -1., 0.]),
    ([-30.53, -38.5, -39.5], [0., 1., 0.]),
    ([-30.53, -65., -81.5], [0., -1., 0.]),
    ([27.14, 14.5, 32.5], [0., -1., 0.]),
    ([27.15, 14.5, 82.52], [0., 1., 0.]),
    ([27.15, -0.1, 99.32], [0., 0., 1.]),
    ([11.15, -0.1, 115.82], [-1., 0., 0.]),
];
/// The beak's hinge, as above. It is closed at zero.
const BEAK_HINGE: Vec3 = [27.15, 0., 119.02];

/// Estimates, in kg: electronics and battery in the torso; the head with its boards; a servo with the
/// printed part around it; a foot.
const TORSO_KG: f64 = 0.29;
const HEAD_KG: f64 = 0.105;
const LINK_KG: f64 = 0.026;
const FOOT_KG: f64 = 0.025;
const JAW_KG: f64 = 0.005;
/// Hulls in mm, the torso's in its own frame and the others about their joints. The battery hangs
/// behind the hips; the camera and the distance sensor are in the head's front.
const TORSO: Bounds = ([-55., -32., -20.], [45., 32., 45.]);
const HEAD: Bounds = ([-15., -40., -20.], [75., 40., 32.]);
const FOOT: Bounds = ([-30., -18., -22.], [40., 18., -10.]);
const JAW: Bounds = ([16., -15., -10.], [70., 15., -2.]);
/// Where the torso's weight sits, in mm.
const TORSO_COM: Vec3 = [0., 0., 10.];
const LINK_SIZE: f64 = 22.;
const LEG_RANGE_RAD: f64 = 2.;
const NECK_RANGE_RAD: f64 = 2.5;

fn moved((min, max): Bounds, by: Vec3) -> Bounds {
    (add(min, by), add(max, by))
}

/// The robot, standing straight up by [`crate::policy_set::DEFAULT_JOINT_POS`]. Its parts are plain
/// boxes. [`Duck::dimensions`] are the drawn duck's and say nothing about it, so the built-in gait,
/// which goes by the drawn legs, does not fit it either.
pub fn body() -> Duck {
    let origin = |joint: Option<Joint>| joint.map_or([0.; 3], |joint| JOINT_FRAMES[joint as usize].0);
    let mut parts = vec![part(None, box_mesh("alpha_torso", Material::Shell, TORSO))];
    let joints = Joint::ALL.map(|joint| {
        let (at, axis) = JOINT_FRAMES[joint as usize];
        let range = if joint as usize >= Joint::NeckPitch as usize { NECK_RANGE_RAD } else { LEG_RANGE_RAD };
        let link = match joint {
            Joint::HeadRoll => {
                parts.push(part(Some(joint), box_mesh("alpha_head", Material::Shell, HEAD)));
                RigidBody::cuboid(HEAD, HEAD_KG)
            }
            Joint::LeftAnkle | Joint::RightAnkle => {
                let name = if joint == Joint::LeftAnkle { "alpha_left_foot" } else { "alpha_right_foot" };
                parts.push(part(Some(joint), box_mesh(name, Material::Rubber, FOOT)));
                RigidBody::cuboid(FOOT, FOOT_KG)
            }
            // The rest carry the next joint's servo.
            _ => {
                let next = scale(sub(origin(Some(Joint::ALL[joint as usize + 1])), at), 0.6);
                let half = [LINK_SIZE / 2.; 3];
                let hull = moved((half.map(|v| -v), half), next);
                parts.push(part(Some(joint), box_mesh(joint.name(), Material::Shell, hull)));
                RigidBody::cuboid(hull, LINK_KG)
            }
        };
        JointFrame { joint, origin_m: scale(sub(at, origin(joint.parent())), 1e-3), axis, min_rad: -range, max_rad: range, link }
    });
    let hinge = sub(BEAK_HINGE, origin(Some(Joint::HeadRoll)));
    let beak = BeakHinge { origin_m: scale(hinge, 1e-3), axis: [0., 1., 0.], max_rad: BEAK_OPEN_RAD, jaw: RigidBody::cuboid(moved(JAW, [0., 0., -20.]), JAW_KG) };
    parts.push(Part { link: Some(Joint::HeadRoll), pose: BEAK_LINK, mesh: box_mesh("alpha_beak_lower", Material::Beak, moved(JAW, [0., 0., -20.])) });
    let ([heel, right, sole], [toe, left, _]) = FOOT;
    Duck {
        dimensions: DuckDimensions::default(),
        parts,
        // The shell's turning inertia, about where the weight is.
        torso: RigidBody { com_m: scale(TORSO_COM, 1e-3), ..RigidBody::cuboid(TORSO, TORSO_KG) },
        joints,
        beak,
        sole_corners_m: [[toe, left, sole], [toe, right, sole], [heel, left, sole], [heel, right, sole]].map(|p| scale(p, 1e-3)),
    }
}

/// The simulator with [`body`] in it, standing by its own pose with its soles on the ground.
pub fn init_sim(physics: Physics) -> Simulator {
    let mut sim = Simulator::new(&body(), physics);
    sim.pose(JointAxisMap::real_hardware().standing_pose());
    sim
}

fn part(link: Option<Joint>, mesh: PartMesh) -> Part {
    Part { link, pose: link.map_or(0, |joint| joint as usize + 1), mesh }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::norm;

    #[test]
    fn it_stands_flat_and_alike_on_both_sides() {
        let sim = init_sim(Physics::default());
        let (contacts, links) = (sim.foot_contacts(), sim.link_poses());
        let soles = contacts.map(|contact| contact.point[2]);
        let (low, high) = soles.iter().fold((f64::MAX, f64::MIN), |(low, high), z| (low.min(*z), high.max(*z)));
        // The hips splay the soles by five degrees; nose to tail they are level.
        assert!(low.abs() < 1e-9 && sim.angles == JointAxisMap::real_hardware().standing_pose().map(f64::from), "{low}");
        assert!((soles[0] - soles[2]).abs() < 1e-3 && (soles[4] - soles[6]).abs() < 1e-3 && high - low < 4e-3, "{soles:?}");
        for joint in 0..5 {
            let ([x, y, z], right) = (links[1 + joint].pos, links[6 + joint].pos);
            assert!(norm(sub([x, -y, z], right)) < 1e-6, "{:?}", Joint::ALL[joint]);
        }
        // The knees are behind the hips and the ankles, a bird's way.
        let [hip, knee, ankle] = [Joint::LeftHipPitch, Joint::LeftKnee, Joint::LeftAnkle].map(|joint| links[joint as usize + 1].pos[0]);
        assert!(knee < hip - 0.02 && knee < ankle - 0.015, "{hip} {knee} {ankle}");
        let com = sim.com_world();
        assert!((contacts[2].point[0]..contacts[0].point[0]).contains(&com[0]) && com[1].abs() < 2e-3, "it does not tip: {com:?}");
    }

    #[test]
    fn the_drawn_ducks_signs_are_its_axes_against_these() {
        let (drawn, map) = (DuckDimensions::default().build().unwrap(), JointAxisMap::sim_cad());
        for (joint, sign) in map.policy_to_joint.into_iter().zip(map.axis_sign) {
            let axis = drawn.joints[joint as usize].axis;
            assert_eq!(scale(JOINT_FRAMES[joint as usize].1, f64::from(sign)).map(|v| v + 0.), axis, "{joint:?}");
        }
    }

    #[test]
    fn its_parts_are_solid_and_its_weight_is_in_reach() {
        let body = body();
        assert!((0.6..0.8).contains(&body.mass_kg()), "{}", body.mass_kg());
        for part in &body.parts {
            assert_eq!(part.mesh.check(), Ok(()), "{}", part.mesh.name);
        }
        // One part for each link and one for the lower beak.
        let mut poses: Vec<_> = body.parts.iter().map(|part| part.pose).collect();
        poses.sort_unstable();
        assert!(poses.into_iter().eq(0..crate::sim::LINK_POSES));
    }
}
