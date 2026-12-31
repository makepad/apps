//! The simulated VL53L8CX in the head: 64 rays over 45 by 45 degrees. No allocation, no search.
use super::world::SimWorld;
use crate::link::{TofFrame, TOF_ZONES};
use crate::types::{TOF_NO_TARGET, TOF_VALID};
use fab_microduck::cad::Joint;
use fab_microduck::sim::LinkPose;

/// The head's place among the link poses.
pub const HEAD_LINK: usize = Joint::HeadRoll as usize + 1;
/// Where the sensor sits in the drawn duck's head, in m: in the forehead, over the beak.
const SENSOR_M: [f64; 3] = [0.036, 0., 0.03];
/// And in the stock robot's: in its face's window, as far from the camera as its ring takes to stay out of view.
pub const STOCK_SENSOR_M: [f64; 3] = [0.05475, 0.018, 0.0097];
const FIELD_RAD: f64 = std::f64::consts::FRAC_PI_4;
const RANGE_M: f64 = 4.;

pub fn sensor_m(is_stock_body: bool) -> [f64; 3] {
    if is_stock_body { STOCK_SENSOR_M } else { SENSOR_M }
}

/// Where a zone looks, in the head's frame, unit length. Zone 0 is the top left as the duck sees it.
pub fn direction(zone: usize) -> [f64; 3] {
    let angle = |i: usize| (3.5 - i as f64) / 8. * FIELD_RAD;
    let (left, up) = (angle(zone % 8).tan(), angle(zone / 8).tan());
    let length = (1. + left * left + up * up).sqrt();
    [1. / length, left / length, up / length]
}

/// `v` turned by the unit quaternion, w first.
pub fn turn([w, x, y, z]: [f64; 4], v: [f64; 3]) -> [f64; 3] {
    let t = [2. * (y * v[2] - z * v[1]), 2. * (z * v[0] - x * v[2]), 2. * (x * v[1] - y * v[0])];
    [v[0] + w * t[0] + y * t[2] - z * t[1], v[1] + w * t[1] + z * t[0] - x * t[2], v[2] + w * t[2] + x * t[1] - y * t[0]]
}

/// A point of a link's frame in the world.
pub fn place(pose: &LinkPose, point: [f64; 3]) -> [f64; 3] {
    let turned = turn(pose.quat, point);
    [0, 1, 2].map(|i| pose.pos[i] + turned[i])
}

/// What the sensor at `sensor` ([`sensor_m`]) sees from the head. Distances are along the rays.
pub fn scan(head: &LinkPose, sensor: [f64; 3], world: &SimWorld) -> TofFrame {
    let from = place(head, sensor);
    let mut frame = TofFrame { dist_mm: [0; TOF_ZONES], status: [TOF_NO_TARGET; TOF_ZONES] };
    for zone in 0..TOF_ZONES {
        let distance = world.cast(from, turn(head.quat, direction(zone)));
        if distance <= RANGE_M {
            (frame.dist_mm[zone], frame.status[zone]) = ((distance * 1e3) as u16, TOF_VALID);
        }
    }
    frame
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::world::Block;

    fn head(height: f64, nose_down: f64) -> LinkPose {
        LinkPose { pos: [-SENSOR_M[0], 0., height - SENSOR_M[2]], quat: [(nose_down / 2.).cos(), 0., (nose_down / 2.).sin(), 0.] }
    }

    const EMPTY: SimWorld = SimWorld { blocks: [Block { min: [9.; 3], max: [9.; 3] }; 3], ball: [9.; 3], ball_velocity: [0.; 2] };

    #[test]
    fn it_ranges_the_floor_and_the_open() {
        let frame = scan(&head(0.2, 0.), SENSOR_M, &EMPTY);
        for zone in 0..TOF_ZONES {
            let down = -direction(zone)[2];
            // The upper half looks over the horizon, and the rows under it nearly so.
            let seen = down > 0.2 / RANGE_M;
            assert_eq!(frame.status[zone], if seen { TOF_VALID } else { TOF_NO_TARGET }, "zone {zone}");
            if seen {
                assert!((f64::from(frame.dist_mm[zone]) - 200. / down).abs() <= 1., "zone {zone}: {}", frame.dist_mm[zone]);
            }
        }
        // Looking down, everything is floor, and the nearest zone is the steepest.
        let frame = scan(&head(0.2, 1.), SENSOR_M, &EMPTY);
        assert!(frame.status.iter().all(|&status| status == TOF_VALID));
        assert!(frame.dist_mm[56] < frame.dist_mm[0]);
    }

    #[test]
    fn it_sees_things_on_the_side_where_they_are() {
        let mut world = EMPTY;
        // A block to the left, its face 0.5 m ahead.
        world.blocks[0] = Block { min: [0.5, 0.05, 0.], max: [0.6, 0.4, 0.4] };
        let frame = scan(&head(0.2, 0.), SENSOR_M, &world);
        let ahead = |zone: usize| f64::from(frame.dist_mm[zone]) * direction(zone)[0];
        assert!((ahead(3 * 8) - 500.).abs() <= 1.5, "{}", ahead(3 * 8));
        assert_eq!(frame.status[3 * 8 + 7], TOF_NO_TARGET, "nothing on the right");
        // The ball is found by the middle zones only.
        let mut world = EMPTY;
        world.ball = [0.3, 0., 0.2];
        let frame = scan(&head(0.2, 0.), SENSOR_M, &world);
        let middle = frame.dist_mm[3 * 8 + 3];
        assert!((260..300).contains(&middle), "{middle}");
        assert_eq!(frame.status[0], TOF_NO_TARGET);
    }
}
