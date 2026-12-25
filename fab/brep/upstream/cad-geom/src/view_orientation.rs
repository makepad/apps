//! A drawing view's line of sight and its turn in the paper plane, from the view's paper basis.
//! The basis is paper x and paper y; the view looks along `y × x`. Also the orbit angles of a
//! camera given by the point it looks from ([`eye_angles`]).

use cad_values::{Vec2, Vec3};

use crate::det;
use crate::vec_geom::{Vec2Geom, Vec3Geom};

/// Two unit sight directions closer than this (one minus their dot product) are the same view.
const SAME_SIGHT: f64 = 1e-6;

/// The direction a paper basis `(x, y)` looks along: `y × x`.
#[must_use]
pub fn paper_sight(x: Vec3, y: Vec3) -> Vec3 {
    y.cross(x)
}

/// Sight direction and `up` for paper basis `(x, y)` turned anticlockwise by an angle whose sine
/// and cosine are `sin` and `cos`. `up` is `x sin + y cos`, which is paper y at a turn of zero.
#[must_use]
pub fn turned_looking(x: Vec3, y: Vec3, sin: f64, cos: f64) -> (Vec3, Vec3) {
    (paper_sight(x, y), x * sin + y * cos)
}

/// Whether `a` and `b` are the same sight direction.
#[must_use]
pub fn same_sight(a: Vec3, b: Vec3) -> bool {
    a.dot(b) > 1.0 - SAME_SIGHT
}

/// Anticlockwise degrees of paper `y` measured in the basis `(base_x, base_y)`.
#[must_use]
pub fn in_plane_degrees(y: Vec3, base_x: Vec3, base_y: Vec3) -> f64 {
    det::atan2(y.dot(base_x), y.dot(base_y)).to_degrees()
}

/// A horizontal sight shorter than this (in a unit direction) looks straight up or down: the
/// heading is then 0.
const VERTICAL_SIGHT: f64 = 1e-10;

/// The orbit angles of a camera that looks from an eye point at a target, about a Z-up world:
/// `yaw` turns the heading clockwise seen from above (0 looks along +Y), `pitch` lifts the eye
/// above the target's level, `distance` is from the eye to the target and `roll` turns the
/// screen anticlockwise from the level view's up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EyeAngles {
    /// Radians clockwise seen from above; 0 looks along +Y.
    pub yaw: f64,
    /// Radians of the eye above the target's level, within ±π/2.
    pub pitch: f64,
    /// From the eye to the target.
    pub distance: f64,
    /// Radians anticlockwise from the level view's screen up, within ±π.
    pub roll: f64,
}

/// Why [`eye_angles`] gives no angles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EyeRefusal {
    /// The eye is on the target, or the line between them is not finite: there is no direction.
    EyeOnTarget,
    /// The screen's up lies along the line of sight, so it gives no turn.
    UpAlongSight,
}

/// The orbit angles ([`EyeAngles`]) of a camera at `eye` looking at `target`, its screen's up
/// leaning toward the world direction `up` (`None`: the level view, roll 0). Looking straight
/// up or down the heading is 0. Pitch comes from `atan2`, not `asin`: near a pole `asin` of the
/// height loses the angle's last digits.
///
/// # Errors
/// [`EyeRefusal::EyeOnTarget`] when the eye is on the target, [`EyeRefusal::UpAlongSight`] when
/// `up` is zero or along the line from `eye` to `target`.
pub fn eye_angles(eye: Vec3, target: Vec3, up: Option<Vec3>) -> Result<EyeAngles, EyeRefusal> {
    let offset = eye - target;
    let distance = offset.len();
    let back = offset
        .normalized()
        .filter(|_| distance.is_finite())
        .ok_or(EyeRefusal::EyeOnTarget)?;
    let level = det::hypot(back.x, back.y);
    let vertical = level < VERTICAL_SIGHT;
    let yaw = if vertical {
        0.0
    } else {
        det::atan2(-back.x, -back.y)
    };
    let pitch = det::atan2(back.z, level);
    let roll = match up {
        None => 0.0,
        Some(up) => {
            // The level view's screen right is horizontal, a quarter turn clockwise from the
            // heading seen from above: (cos yaw, -sin yaw, 0).
            let right = if vertical {
                Vec3::X
            } else {
                Vec3::new(-back.y / level, back.x / level, 0.0)
            };
            let screen_up = back.cross(right).normalized().unwrap_or(Vec3::Z);
            let (across, along) = (up.dot(right), up.dot(screen_up));
            // Not greater, NaN included: no turn can be read from it.
            let turn = det::hypot(across, along);
            if turn.partial_cmp(&(1e-9 * up.len())) != Some(std::cmp::Ordering::Greater) {
                return Err(EyeRefusal::UpAlongSight);
            }
            det::atan2(-across, along)
        }
    };
    Ok(EyeAngles {
        yaw,
        pitch,
        distance,
        roll,
    })
}

/// Why a requested line alignment cannot be resolved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AlignmentRefused(pub &'static str);

impl std::fmt::Display for AlignmentRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for AlignmentRefused {}

/// The longest of the supplied exact straight outer edges. Equal lengths retain their source order.
/// The caller supplies only actual line segments, never display chords or hole boundaries.
pub fn longest_straight(
    edges: impl IntoIterator<Item = [Vec2; 2]>,
) -> Result<[Vec2; 2], AlignmentRefused> {
    let mut best = None;
    for edge in edges {
        let [a, b] = edge;
        let length = (b - a).len();
        if !edge.iter().all(|p| p.is_finite()) || !length.is_finite() {
            return Err(AlignmentRefused("the outer edge is not finite"));
        }
        if length > 0.0 && best.as_ref().is_none_or(|(_, previous)| length > *previous) {
            best = Some((edge, length));
        }
    }
    best.map(|(edge, _)| edge)
        .ok_or(AlignmentRefused("the flat has no straight outer edge"))
}

/// Additional rotation for `edge` to lie horizontal (`vertical` false) or vertical on paper.
/// `quarter` is the legacy flat turn, `rotation` its existing additional turn, all in degrees.
/// The two undirected solutions differ by 180 degrees; choose the one nearest the current pose.
/// At an exact quarter-turn tie, choose the clockwise solution. The caller applies saved rounding.
pub fn aligned_rotation(
    edge: [Vec2; 2],
    vertical: bool,
    quarter: f64,
    rotation: f64,
) -> Result<f64, AlignmentRefused> {
    let [a, b] = edge;
    let delta = b - a;
    if !edge.iter().all(|p| p.is_finite())
        || !delta.is_finite()
        || !quarter.is_finite()
        || !rotation.is_finite()
    {
        return Err(AlignmentRefused("the alignment is not finite"));
    }
    if delta == Vec2::ZERO {
        return Err(AlignmentRefused("the selected line has no direction"));
    }
    let target = if vertical { 90.0 } else { 0.0 };
    let angle = det::atan2(delta.y, delta.x).to_degrees();
    let current = quarter.rem_euclid(360.0) + rotation.rem_euclid(360.0);
    let by = (target - angle - current + 90.0).rem_euclid(180.0) - 90.0;
    Ok((rotation.rem_euclid(360.0) + by).rem_euclid(360.0))
}

#[cfg(test)]
#[path = "view_orientation_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
