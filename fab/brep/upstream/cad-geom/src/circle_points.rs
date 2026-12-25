//! Points on one circle in the plane, and lines straight out from a circle's centre: the
//! plain-number steps a drawing's pitch circle (a centre line circle through hole centres, with a
//! radial centre line through each hole) is built from. The circle through three points is the
//! kernel's (`three_point_circle`); these choose the three and check the rest against it, or find
//! the ends of points that lie on one line instead (a centre line through hole centres). A centre
//! mark's arm or a centre line's end, dragged along its own line, is moved here too.

use crate::prelude::*;
use cad_values::{Plane, Vec2, Vec3};

/// The distances from the projected centre of an open arc to its supporting ellipse
/// along the two axes of an orthonormal view. A closed rim or an edge-on projection
/// has no open-arc reading. The axis and view are in the same frame.
#[must_use]
pub fn projected_arc_radii(
    axis: Vec3,
    angle: f64,
    radius: f64,
    view: &Plane,
    same_angle: f64,
    edge_on: f64,
) -> Option<[f64; 2]> {
    if !(same_angle..std::f64::consts::TAU - same_angle).contains(&angle)
        || !radius.is_finite()
        || radius <= 0.0
    {
        return None;
    }
    let cosine = |v: Vec3| crate::affine::direction_cosine(axis.into(), v.into());
    let depth = cosine(view.normal())?.abs();
    if depth <= edge_on {
        return None;
    }
    // Lift a unit step along u back to the circle's plane along the view normal.
    // Its length there is hypot(1, (axis . u) / (axis . normal)). Scale to the
    // model radius before projecting back, keeping the denominator well scaled.
    let along = |u| Some(radius * (depth / crate::det::hypot(depth, cosine(u)?)));
    Some([along(view.x)?, along(view.y)?])
}

/// The horizontal and vertical strokes of a cross through a projected circle.
/// Each arm extends beyond its own radius by the given distance (+x, +y, -x, -y).
#[must_use]
pub fn centre_cross_ends(
    centre: Vec2,
    [rx, ry]: [f64; 2],
    [px, py, nx, ny]: [f64; 4],
    min_arm: f64,
) -> Option<[[Vec2; 2]; 2]> {
    let [px, py, nx, ny] = [rx + px, ry + py, rx + nx, ry + ny];
    if !centre.is_finite()
        || ![px, py, nx, ny]
            .iter()
            .all(|arm| arm.is_finite() && *arm > min_arm)
    {
        return None;
    }
    let ends = [
        [centre - Vec2::new(nx, 0.0), centre + Vec2::new(px, 0.0)],
        [centre - Vec2::new(0.0, ny), centre + Vec2::new(0.0, py)],
    ];
    ends.iter().flatten().all(|p| p.is_finite()).then_some(ends)
}

/// How far `p` stands off the line through `a` along the unit `along`: positive on its left.
#[must_use]
pub fn off_line(a: Vec2, along: Vec2, p: Vec2) -> f64 {
    along.cross(p - a)
}

/// Three of `points` spread as far apart as they go, as indices: the first, the one farthest from
/// it, and the one farthest from the line through those two (of points as far, the last listed).
/// A circle through them is the best placed of the circles through three of the points. `None` when there are no points, when the
/// first two coincide (or aren't finite), or when every point lies within `tol` of one line.
#[must_use]
#[allow(clippy::neg_cmp_op_on_partial_ord)] // `!(off <= tol)`: a NaN never passes as within
pub fn spread_three(points: &[Vec2], tol: f64) -> Option<[usize; 3]> {
    let a = *points.first()?;
    let farthest = |key: &dyn Fn(Vec2) -> f64| {
        points
            .iter()
            .enumerate()
            .max_by(|(_, p), (_, q)| key(**p).total_cmp(&key(**q)))
            .map(|(i, _)| i)
    };
    let b = farthest(&|p| p.dist(a))?;
    let along = (*points.get(b)? - a).normalized()?;
    let c = farthest(&|p| off_line(a, along, p).abs())?;
    // A NaN `tol` never says "on one line": the points then fail the circle check instead.
    (!(off_line(a, along, *points.get(c)?).abs() <= tol)).then_some([0, b, c])
}

/// The ends of `points` that lie on one line, as indices: the point farthest from the first, then
/// the point farthest from that one (of points as far, the last listed). On one line the point
/// farthest from any of them is an end, and the point farthest from an end is the other end.
/// `None` when there are no points.
#[must_use]
pub fn line_ends(points: &[Vec2]) -> Option<[usize; 2]> {
    let farthest_from = |from: Vec2| {
        points
            .iter()
            .enumerate()
            .max_by(|(_, p), (_, q)| p.dist(from).total_cmp(&q.dist(from)))
            .map(|(i, _)| i)
    };
    let a = farthest_from(*points.first()?)?;
    let b = farthest_from(*points.get(a)?)?;
    Some([a, b])
}

/// The first of `points` farther than `tol` off the circle of `radius` about `centre`, and how far
/// off it is. A point, centre, radius or `tol` that isn't finite counts as off, so nothing hostile
/// passes as on the circle.
#[must_use]
#[allow(clippy::neg_cmp_op_on_partial_ord)] // `!(off <= tol)`: a NaN never passes as on
pub fn first_off_circle(
    points: &[Vec2],
    centre: Vec2,
    radius: f64,
    tol: f64,
) -> Option<(usize, f64)> {
    points
        .iter()
        .map(|p| (p.dist(centre) - radius).abs())
        .enumerate()
        .find(|(_, off)| !(*off <= tol))
}

/// The line through `at` straight out from `centre`, reaching `half` either side of `at`, and the
/// angle `at` stands at about `centre` (radians from +x, as `atan2` gives it). `None` when `at` is
/// on the centre, or a value isn't finite.
#[must_use]
pub fn radial_through(centre: Vec2, at: Vec2, half: f64) -> Option<([Vec2; 2], f64)> {
    let out = at - centre;
    let len = out.len();
    if !(at.is_finite() && half.is_finite() && len.is_finite() && len > 0.0) {
        return None;
    }
    // The unit direction first, as the drawing code this came from did, so its strokes are unchanged.
    let unit = out * (1.0 / len);
    let reach = unit * half;
    Some(([at - reach, at + reach], unit.angle()))
}

/// How far a pointer that went `by` takes the end of the straight stroke from `from` out through
/// `end`, along the stroke's own way: a move across the stroke takes it nowhere, one back towards
/// `from` is negative. With [`moved_along`], a centre mark's arm or a centre line's end dragged on
/// a drawing sheet. `None` when the stroke has no length or a value isn't finite.
#[must_use]
pub fn along(from: Vec2, end: Vec2, by: Vec2) -> Option<f64> {
    let way = (end - from).normalized()?;
    by.is_finite().then(|| by.dot(way))
}

/// The end of the straight stroke from `from` out through `end`, moved `by` along the stroke's own
/// way (back towards `from` when negative). `None` when the stroke has no length or a value isn't
/// finite.
#[must_use]
pub fn moved_along(from: Vec2, end: Vec2, by: f64) -> Option<Vec2> {
    let way = (end - from).normalized()?;
    by.is_finite().then(|| end + way * by)
}

#[cfg(test)]
#[path = "circle_points_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
