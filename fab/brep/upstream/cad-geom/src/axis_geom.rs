//! An axis (a line through a point along a direction) and what is seen about it: whether a
//! direction is square to it, the way it runs in a plane, how far a run of points turns round it
//! and reaches along it, whether a direction at a point points to it, and how wide a cone about
//! it is within a box.
//!
//! Each function writes its formula out operation for operation, so a caller that had the same
//! formula inline gets the same bits.

use std::f64::consts::{PI, TAU};

use cad_values::{Plane, Vec2, Vec3};

use crate::det::DetMath;
use crate::vec_geom::{Vec2Geom, Vec3Geom, span_along};

/// Whether directions `a` and `b` are square to each other: their dot product is within `slack`
/// of zero. For unit directions the dot product is the cosine of the angle between them, so
/// `slack` is about how far from square, in radians, they may be.
#[must_use]
pub fn is_square_to(a: Vec3, b: Vec3, slack: f64) -> bool {
    a.dot(b).abs() <= slack
}

/// The unit direction in `plane` that `direction` runs along, seen square on: its components
/// along the plane's x and y axes, normalised ([`Vec2Geom::normalized`]). `None` where
/// `direction` is square to the plane, its shadow shorter than [`EPS`](crate::vec_geom::EPS).
#[must_use]
pub fn direction_in_plane(plane: &Plane, direction: Vec3) -> Option<Vec2> {
    Vec2::new(direction.dot(plane.x), direction.dot(plane.y)).normalized()
}

/// How far the run of points `points` turns round the axis through `on_axis` along `axis`, in
/// radians: the sum of the turns from each point to the next, each the shorter way round (from
/// -π up to π), positive from `zero` toward `axis × zero`. The angle of a point is measured
/// from the half-plane `zero` points into; `axis` and `zero` are unit directions square to each
/// other. A run that closes once round the axis turns by ±2π (or nearly, where its points are
/// far apart), one that does not by less. 0 for fewer than two points.
#[must_use]
pub fn winding_turn(points: &[Vec3], on_axis: Vec3, axis: Vec3, zero: Vec3) -> f64 {
    let side = axis.cross(zero);
    let angle = |p: Vec3| {
        let from = p - on_axis;
        from.dot(side).det_atan2(from.dot(zero))
    };
    points.windows(2).fold(0.0, |turned, pair| match *pair {
        [last, p] => turned + (angle(p) - angle(last) + PI).rem_euclid(TAU) - PI,
        _ => turned,
    })
}

/// How far the points `points` reach along the axis through `on_axis` along `axis` (any length
/// but zero, taken as its unit direction): the least and the most of `(p - on_axis) · unit`.
/// `None` for no points, or an `axis` with no direction ([`Vec3Geom::normalized`]).
#[must_use]
pub fn span_along_axis(points: &[Vec3], on_axis: Vec3, axis: Vec3) -> Option<[f64; 2]> {
    let unit = axis.normalized()?;
    let mut along = points.iter().map(|p| (*p - on_axis).dot(unit));
    let first = along.next()?;
    Some(along.fold([first, first], |[lo, hi], t| [lo.min(t), hi.max(t)]))
}

/// The ends of a segment of the axis through `on_axis` along `axis` (any length but zero) that
/// runs past the box `min`..`max` at both ends by the box's diagonal (at least 1). The point of
/// the axis nearest any point of the box lies on it, so whatever is in the box is as near the
/// segment as it is to the whole axis. `None` for an `axis` with no direction.
#[must_use]
pub fn segment_past_box(on_axis: Vec3, axis: Vec3, min: Vec3, max: Vec3) -> Option<(Vec3, Vec3)> {
    let unit = axis.normalized()?;
    let [near, far] = span_along(min, max, on_axis, unit);
    let past = (max - min).len().max(1.0);
    Some((
        on_axis + unit * (near - past),
        on_axis + unit * (far + past),
    ))
}

/// Whether `direction`, at `point`, points to the axis through `on_axis` along the unit `axis`:
/// its dot product with the way out from the axis to `point` (`point - on_axis` less its part
/// along the axis) is below `-slack` times their two lengths, so `slack` is the cosine of the
/// least angle it must make past square. False for a point on the axis.
#[must_use]
pub fn points_to_axis(direction: Vec3, point: Vec3, on_axis: Vec3, axis: Vec3, slack: f64) -> bool {
    let from = (point - on_axis) - axis * (point - on_axis).dot(axis);
    direction.dot(from) < -slack * direction.len() * from.len()
}

/// The radius of the cone with its apex at `apex`, about the unit `axis`, of half angle
/// `half_angle` (radians), where the box `min`..`max` reaches farthest along the half of the
/// cone that `on` lies on: the half along `axis` where `on` is level with the apex or past it
/// that way, else the half along `-axis`. That is how far the box reaches that way from the apex
/// ([`span_along`]; 0 where all of it is behind the apex) times the tangent of the half angle.
/// The widest the cone is anywhere in the box, on that half.
#[must_use]
pub fn cone_radius_within(
    apex: Vec3,
    axis: Vec3,
    half_angle: f64,
    on: Vec3,
    min: Vec3,
    max: Vec3,
) -> f64 {
    let way = if (on - apex).dot(axis) >= 0.0 {
        axis
    } else {
        -axis
    };
    let [_, far] = span_along(min, max, apex, way);
    far.max(0.0) * half_angle.det_tan()
}

#[cfg(test)]
#[path = "axis_geom_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
