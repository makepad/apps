//! The order poses play in, shared by the real arm and the offline 3D twin, and the twin's motion.
use crate::pose::{interpolate, max_delta, Pose};

/// One move of a playback, as indices into its pose list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leg {
    /// `None` on the way from wherever the arm stood to the first pose.
    pub from: Option<usize>,
    pub to: usize,
    /// Counts the loops, from 1.
    pub cycle: usize,
}

/// Visits poses in order, once or forever.
#[derive(Clone, Debug)]
pub struct Route {
    count: usize,
    loop_forever: bool,
    first: usize,
    leg: Leg,
}

impl Route {
    /// A looping pair starts with the pose farther from `at`: right after teaching Pose 2 the arm
    /// still stands there, so its first move is the way back to Pose 1. `poses` is not empty.
    pub fn new(poses: &[Pose], loop_forever: bool, at: Pose) -> Self {
        let first = match poses {
            [a, b] if loop_forever && max_delta(at, *b) > max_delta(at, *a) => 1,
            _ => 0,
        };
        Self { count: poses.len(), loop_forever, first, leg: Leg { from: None, to: first, cycle: 1 } }
    }

    pub fn leg(&self) -> Leg {
        self.leg
    }

    /// Goes on to the next leg; `false` once every pose was visited.
    pub fn advance(&mut self) -> bool {
        let Leg { to, cycle, .. } = self.leg;
        let next = (to + 1) % self.count;
        if !self.loop_forever && next == 0 {
            return false;
        }
        self.leg = Leg { from: Some(to), to: next, cycle: cycle + usize::from(next == self.first) };
        true
    }
}

/// How far a joint has turned `t` seconds into a `distance` rad move from rest to rest, and how
/// long that move takes.
fn eased(distance: f64, speed: f64, accel: f64, t: f64) -> (f64, f64) {
    let peak = speed.min((distance * accel).sqrt());
    let ramp = peak / accel;
    let total = distance / peak + ramp;
    let done = if t < ramp {
        0.5 * accel * t * t
    } else if t < total - ramp {
        peak * (t - 0.5 * ramp)
    } else {
        distance - 0.5 * accel * (total - t).max(0.0).powi(2)
    };
    (done, total)
}

/// Plays poses on the 3D twin with the speed and acceleration the arm would use.
pub struct Twin {
    poses: Vec<Pose>,
    route: Route,
    from: Pose,
    time: f64,
    speed: f64,
    accel: f64,
}

impl Twin {
    pub fn new(poses: Vec<Pose>, loop_forever: bool, at: Pose, speed: f64, accel: f64) -> Self {
        Self { route: Route::new(&poses, loop_forever, at), poses, from: at, time: 0.0, speed, accel }
    }

    pub fn leg(&self) -> Leg {
        self.route.leg()
    }

    /// The pose `dt` seconds on, and whether the playback goes on after it.
    pub fn advance(&mut self, dt: f64) -> (Pose, bool) {
        self.time += dt;
        let to = self.poses[self.route.leg().to];
        let distance = max_delta(self.from, to);
        if distance > 1e-6 {
            let (done, total) = eased(distance, self.speed, self.accel, self.time);
            if self.time < total {
                return (interpolate(self.from, to, done / distance), true);
            }
            self.time -= total;
        }
        self.from = to;
        (to, self.route.advance())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eased_moves_start_and_end_at_rest_and_keep_to_the_speed() {
        // A long move cruises; a short one never reaches full speed.
        for distance in [2.0, 0.1] {
            let (speed, accel) = (1.0, 2.0);
            let (_, total) = eased(distance, speed, accel, 0.0);
            let steps = 1000;
            let dt = total / steps as f64;
            let at = |i: usize| eased(distance, speed, accel, i as f64 * dt).0;
            assert!(at(0) == 0.0 && (at(steps) - distance).abs() < 1e-9);
            for i in 0..steps {
                let v = (at(i + 1) - at(i)) / dt;
                assert!(v >= -1e-9 && v <= speed + 1e-9, "{v} at {i} of {distance}");
            }
            assert!((at(1) - at(0)) / dt < 0.01 && (at(steps) - at(steps - 1)) / dt < 0.01);
        }
    }

    #[test]
    fn the_twin_visits_every_pose_and_stops_or_loops() {
        let poses = vec![[0.0; 6], [0.5; 6], [-0.5; 6]];
        let run = |loop_forever: bool| {
            let mut twin = Twin::new(poses.clone(), loop_forever, [0.2; 6], 3.0, 4.5);
            let mut visited = Vec::new();
            for _ in 0..2000 {
                let leg = twin.leg();
                let (q, more) = twin.advance(1.0 / 60.0);
                if !more || twin.leg() != leg {
                    assert_eq!(q, poses[leg.to]);
                    visited.push(leg.to);
                }
                if !more || visited.len() == 5 {
                    break;
                }
            }
            visited
        };
        assert_eq!(run(false), [0, 1, 2]);
        assert_eq!(run(true), [0, 1, 2, 0, 1]);
    }
}
