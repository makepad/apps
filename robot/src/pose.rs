//! Joint poses in radians and the flange tip's path between them (base frame, mm).
use crate::kinematics::{joint_origins, JOINT_LIMITS};

pub use crate::kinematics::Point;
pub type Pose = [f64; 6];

pub const STUDIO_POSE: Pose = [0.0, -0.52, -1.25, 0.20, 0.77, 0.25];

/// Presets by name; any other pose shows as "Custom".
pub const PRESETS: [(&str, Pose); 3] = [
    ("Studio", STUDIO_POSE),
    ("Extended", [0.1, 0.8, -1.82, 0.2, 0.55, 0.0]),
    ("Folded", [0.0, -0.25, -3.30, 0.15, 0.7, 0.3]),
];

fn within_limits(q: Pose, margin: f64) -> bool {
    q.iter()
        .zip(JOINT_LIMITS)
        .all(|(a, (lo, hi))| a.is_finite() && (lo - margin..=hi + margin).contains(a))
}

pub fn valid_pose(q: Pose) -> bool {
    within_limits(q, 0.0)
}

/// Measured joints may rest a fraction of a degree past a nominal stop (encoder calibration).
pub fn valid_measured_pose(q: Pose) -> bool {
    within_limits(q, 0.035)
}

/// `q` just inside the joint limits, so rounding to the wire's 32-bit floats stays inside too.
pub fn clamp_pose_wire(q: Pose) -> Pose {
    std::array::from_fn(|i| {
        let (lo, hi) = JOINT_LIMITS[i];
        q[i].clamp(lo + 1e-4, hi - 1e-4)
    })
}

/// The largest single joint difference.
pub fn max_delta(a: Pose, b: Pose) -> f64 {
    a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max)
}

pub fn interpolate(a: Pose, b: Pose, t: f64) -> Pose {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

pub fn flange_tip(q: Pose) -> Point {
    joint_origins(q)[6]
}

/// The flange tip's path while the joints move together from `a` to `b`, a point every 3°.
pub fn flange_arc(a: Pose, b: Pose) -> impl Iterator<Item = Point> {
    let steps = (max_delta(a, b).to_degrees() / 3.0).ceil().max(1.0) as usize;
    (0..=steps).map(move |i| flange_tip(interpolate(a, b, i as f64 / steps as f64)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_hold_for_targets_and_give_measured_poses_a_little_room() {
        assert!(PRESETS.iter().all(|&(_, q)| valid_pose(q)));
        // A real UF850 rests at J3 = +3.535°, just past the nominal stop.
        let measured = [0.1042, 1.7239, 0.0617, -0.0061, -0.0040, -0.0021];
        assert!(valid_measured_pose(measured) && !valid_pose(measured));
        let clamped = clamp_pose_wire(measured);
        assert!(valid_pose(clamped.map(|v| (v as f32) as f64)));
        assert!(max_delta(measured, clamped) < 0.001);
        assert!(!valid_measured_pose([0.0, 0.0, 0.5, 0.0, 0.0, 0.0]));
        assert!(!valid_measured_pose([f64::NAN; 6]));
    }

    #[test]
    fn the_arc_runs_from_tip_to_tip() {
        let (a, b) = (PRESETS[0].1, PRESETS[1].1);
        let arc: Vec<_> = flange_arc(a, b).collect();
        assert_eq!((arc[0], *arc.last().unwrap()), (flange_tip(a), flange_tip(b)));
        assert!(arc.len() > 10);
    }
}
