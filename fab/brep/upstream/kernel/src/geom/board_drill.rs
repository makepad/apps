//! Drilled holes on a printed circuit board: the direction a slot points, and whether a hole
//! reaches a closed outline (the board's edge or a cutout's).
//!
//! Original plane geometry; no implementation is ported from another product. A slot is a
//! stadium: the points within its radius of its centre segment. It reaches an outline segment
//! when the distance between the two segments is at most that radius.

use crate::geom::vector2d::Vec2;
use crate::math::det;

/// The direction from `from` to `to`, in radians anticlockwise from +X, in `-π..=π`; `0` when
/// the points coincide or a coordinate is not finite.
#[must_use]
pub fn direction_angle(from: [f64; 2], to: [f64; 2]) -> f64 {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    if !(dx.is_finite() && dy.is_finite()) || (dx == 0.0 && dy == 0.0) {
        return 0.0;
    }
    det::atan2(dy, dx)
}

/// Whether a drilled hole touches or crosses any of the closed `loops`, each a list of corners
/// that closes back to its first. The hole is a stadium centred at `center`, `size[0]` wide along
/// `angle` (radians anticlockwise from +X) and `size[1]` across; equal sides make a round hole.
/// A hole with a non-finite or negative input reaches nothing.
///
/// An outline segment whose bounding box, grown by the hole's reach from its centre, misses the
/// centre is skipped before any distance is measured.
#[must_use]
pub fn hole_reaches_loops(
    center: [f64; 2],
    size: [f64; 2],
    angle: f64,
    loops: &[Vec<[f64; 2]>],
) -> bool {
    let [width, height] = size;
    let finite = center.iter().chain(&size).all(|v| v.is_finite()) && angle.is_finite();
    if !finite || width < 0.0 || height < 0.0 {
        return false;
    }
    let radius = width.min(height) * 0.5;
    let half = (width.max(height) - width.min(height)) * 0.5;
    let along = if width >= height {
        angle
    } else {
        angle + std::f64::consts::FRAC_PI_2
    };
    let c = Vec2::from_array(center);
    let axis = Vec2::new(det::cos(along), det::sin(along)) * half;
    let (p, q) = (c - axis, c + axis);
    let reach = half + radius;
    loops.iter().any(|corners| {
        // Each corner with the next one, the last with the first.
        let next = corners.iter().cycle().skip(1);
        corners.iter().zip(next).any(|(&a, &b)| {
            let (a, b) = (Vec2::from_array(a), Vec2::from_array(b));
            let outside = c.x < a.x.min(b.x) - reach
                || c.x > a.x.max(b.x) + reach
                || c.y < a.y.min(b.y) - reach
                || c.y > a.y.max(b.y) + reach;
            !outside && segment_distance(p, q, a, b) <= radius
        })
    })
}

/// Whether `point` lies on the wall of a drilled hole, the stadium of [`hole_reaches_loops`]: its
/// distance from the hole's centre segment is the hole's radius, within 0.6 % of that radius
/// (at least 1e-6). The slack takes in a slot's ends drawn as chords. A non-finite or negative
/// input is on no wall.
#[must_use]
pub fn on_hole_wall(center: [f64; 2], size: [f64; 2], angle: f64, point: [f64; 2]) -> bool {
    wall_gap(center, size, angle, point)
        .is_some_and(|(gap, radius)| gap <= (radius * 0.006).max(1e-6))
}

/// Whether a side of a board's outline lies on the wall of a drilled hole: every one of `points`
/// (its ends and its middle, say) is on the wall of [`on_hole_wall`], within `chord` or that
/// test's slack, whichever is larger. `chord` takes in a wall drawn as chords, whose middles fall
/// inside it by up to the chords' sag. No points, or a non-finite or negative input, is on no wall.
#[must_use]
pub fn side_on_hole_wall(
    center: [f64; 2],
    size: [f64; 2],
    angle: f64,
    points: &[[f64; 2]],
    chord: f64,
) -> bool {
    if !chord.is_finite() || chord < 0.0 {
        return false;
    }
    !points.is_empty()
        && points.iter().all(|&point| {
            wall_gap(center, size, angle, point)
                .is_some_and(|(gap, radius)| gap <= (radius * 0.006).max(chord).max(1e-6))
        })
}

/// How far `point` is from the wall of the hole of [`on_hole_wall`], with the hole's radius; `None`
/// for a non-finite or negative input.
fn wall_gap(center: [f64; 2], size: [f64; 2], angle: f64, point: [f64; 2]) -> Option<(f64, f64)> {
    let [width, height] = size;
    let finite = center
        .iter()
        .chain(&size)
        .chain(&point)
        .all(|v| v.is_finite())
        && angle.is_finite();
    if !finite || width < 0.0 || height < 0.0 {
        return None;
    }
    let radius = width.min(height) * 0.5;
    let half = (width.max(height) - width.min(height)) * 0.5;
    let along = if width >= height {
        angle
    } else {
        angle + std::f64::consts::FRAC_PI_2
    };
    let c = Vec2::from_array(center);
    let axis = Vec2::new(det::cos(along), det::sin(along)) * half;
    let distance = point_segment_distance(Vec2::from_array(point), c - axis, c + axis);
    Some(((distance - radius).abs(), radius))
}

fn cross(a: Vec2, b: Vec2) -> f64 {
    a.x * b.y - a.y * b.x
}

/// Distance from `point` to the segment `a`..`b` (a point when they coincide).
fn point_segment_distance(point: Vec2, a: Vec2, b: Vec2) -> f64 {
    let ab = b - a;
    let length = ab.length_squared();
    let t = if length > 0.0 {
        ((point - a).dot(ab) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (a + ab * t).distance(point)
}

/// Distance between the segments `p`..`q` and `a`..`b`: zero when they cross, else the nearest
/// end to the other segment.
fn segment_distance(p: Vec2, q: Vec2, a: Vec2, b: Vec2) -> f64 {
    let opposite = |s: f64, t: f64| (s > 0.0 && t < 0.0) || (s < 0.0 && t > 0.0);
    if opposite(cross(q - p, a - p), cross(q - p, b - p))
        && opposite(cross(b - a, p - a), cross(b - a, q - a))
    {
        return 0.0;
    }
    point_segment_distance(p, a, b)
        .min(point_segment_distance(q, a, b))
        .min(point_segment_distance(a, p, q))
        .min(point_segment_distance(b, p, q))
}

#[cfg(test)]
#[path = "board_drill_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
