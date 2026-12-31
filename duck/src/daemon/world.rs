//! What stands around the simulated duck: blocks and a ball for its depth sensor and its feet, and
//! tag pads on the floor. The duck itself does not collide with the blocks, only the ball does.
use fab_microduck::sim::FootContact;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

/// A tag on the floor: its id and its middle.
pub struct Pad {
    pub id: u8,
    pub name: &'static str,
    pub at: [f64; 2],
}

pub const PADS: [Pad; 4] = [
    Pad { id: 1, name: "treat", at: [0.55, 0.] },
    Pad { id: 2, name: "home dock", at: [-0.4, 0.] },
    Pad { id: 3, name: "dance", at: [0.1, 0.55] },
    Pad { id: 4, name: "sleep mat", at: [0.1, -0.55] },
];
pub const PAD_RADIUS_M: f64 = 0.045;

pub const BALL_RADIUS_M: f64 = 0.021;
/// A foot seen from above, as a disc about its middle.
const FOOT_RADIUS_M: f64 = 0.034;
/// How fast a rolling ball slows down, m/s^2.
const ROLLING_DRAG: f64 = 0.12;
/// The speed a moving foot gives the ball, as a share of its own.
const KICK: f64 = 1.4;

#[derive(Clone, Copy, Debug)]
pub struct SimWorld {
    pub blocks: [Block; 3],
    pub ball: [f64; 3],
    pub ball_velocity: [f64; 2],
}

impl Default for SimWorld {
    fn default() -> Self {
        Self {
            blocks: [
                Block { min: [0.85, 0.2, 0.], max: [0.97, 0.38, 0.16] },
                Block { min: [0.95, -0.45, 0.], max: [1.05, -0.15, 0.09] },
                Block { min: [-0.55, 0.42, 0.], max: [-0.4, 0.57, 0.24] },
            ],
            ball: [0.3, -0.09, BALL_RADIUS_M],
            ball_velocity: [0.; 2],
        }
    }
}

impl SimWorld {
    /// How far along the unit vector `direction` something is; infinite for nothing.
    pub fn cast(&self, from: [f64; 3], direction: [f64; 3]) -> f64 {
        let mut nearest = if direction[2] < 0. && from[2] > 0. { -from[2] / direction[2] } else { f64::INFINITY };
        for block in &self.blocks {
            let (mut enter, mut leave) = (0f64, f64::INFINITY);
            for axis in 0..3 {
                let [a, b] = [block.min[axis], block.max[axis]].map(|side| (side - from[axis]) / direction[axis]);
                // A ray along a side's plane gives NaN there, which min and max pass over.
                (enter, leave) = (enter.max(a.min(b)), leave.min(a.max(b)));
            }
            if enter <= leave {
                nearest = nearest.min(enter);
            }
        }
        let offset = [0, 1, 2].map(|i| from[i] - self.ball[i]);
        let along: f64 = (0..3).map(|i| offset[i] * direction[i]).sum();
        let beside = offset.iter().map(|v| v * v).sum::<f64>() - BALL_RADIUS_M * BALL_RADIUS_M;
        let root = along * along - beside;
        if root >= 0. && -along - root.sqrt() > 0. {
            nearest = nearest.min(-along - root.sqrt());
        }
        nearest
    }

    /// Rolls the ball on, off the feet and the blocks. `before` is where the soles' corners were.
    pub fn roll(&mut self, feet: &[FootContact; 8], before: &[FootContact; 8], seconds: f64) {
        for first in [0, 4] {
            let middle = |feet: &[FootContact; 8]| [0, 1, 2].map(|axis| feet[first..first + 4].iter().map(|c| c.point[axis]).sum::<f64>() / 4.);
            let (now, was) = (middle(feet), middle(before));
            if now[2] > 2. * BALL_RADIUS_M {
                continue;
            }
            let away = [self.ball[0] - now[0], self.ball[1] - now[1]];
            let gap = away[0].hypot(away[1]);
            if gap >= FOOT_RADIUS_M + BALL_RADIUS_M || gap < 1e-6 {
                continue;
            }
            let normal = away.map(|v| v / gap);
            let speed = (0..2).map(|i| (now[i] - was[i]) / seconds * normal[i]).sum::<f64>() * KICK;
            let have = self.ball_velocity[0] * normal[0] + self.ball_velocity[1] * normal[1];
            for i in 0..2 {
                self.ball[i] = now[i] + normal[i] * (FOOT_RADIUS_M + BALL_RADIUS_M);
                self.ball_velocity[i] += normal[i] * (speed - have).max(0.);
            }
        }
        for i in 0..2 {
            self.ball[i] += self.ball_velocity[i] * seconds;
        }
        for block in &self.blocks {
            let [x, y] = [0, 1].map(|i| {
                let (low, high) = (block.min[i] - BALL_RADIUS_M, block.max[i] + BALL_RADIUS_M);
                if self.ball[i] - low < high - self.ball[i] { (self.ball[i] - low, low, -1.) } else { (high - self.ball[i], high, 1.) }
            });
            if x.0 > 0. && y.0 > 0. {
                // Out through the nearer side, and back the way it came.
                let (axis, (_, side, out)) = if x.0 < y.0 { (0, x) } else { (1, y) };
                self.ball[axis] = side;
                self.ball_velocity[axis] = self.ball_velocity[axis].abs() * out * 0.6;
            }
        }
        let speed = self.ball_velocity[0].hypot(self.ball_velocity[1]);
        let kept = if speed > 0. { (speed - ROLLING_DRAG * seconds).max(0.) / speed } else { 0. };
        self.ball_velocity = self.ball_velocity.map(|v| v * kept);
    }

    /// The tag under this point; the pads' fields reach up to a standing duck's beak.
    pub fn tag_at(&self, point: [f64; 3]) -> u8 {
        PADS.iter().find(|pad| (point[0] - pad.at[0]).hypot(point[1] - pad.at[1]) < PAD_RADIUS_M).map_or(0, |pad| pad.id)
    }
}
