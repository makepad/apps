//! Where two mid-planes meet, and moving a mid-sheet's boundary edge onto that line: the
//! geometry of a joint between two mid-surfaces. A mid-sheet is the part of a wall's halfway
//! plane that its two faces share; where it meets another wall's sheet, its boundary edge there
//! stands where the wall's faces end, not on the line the two halfway planes meet in. Moving
//! the edge onto that line, and meeting the edges beside it again, extends the sheet at an inside
//! corner (an L bracket) and trims it where it runs past the other wall (a T junction).
//!
//! A sheet is a polygon of straight edges in one plane, as a list of 3D corners in order.
//! Planes and lines meet within the kernel's angular tolerance ([`Tolerances::ang_tol_rad`]) and
//! lines that are meant to cross in a plane must come within its zone tolerance of one another
//! ([`Tolerances::zone_tol_3d`]).
//!
//! Not upstream: no counterpart in SMLib. Deviations: none. No recursion.
//!
//! [`Tolerances::ang_tol_rad`]: crate::kernel::Tolerances::ang_tol_rad
//! [`Tolerances::zone_tol_3d`]: crate::kernel::Tolerances::zone_tol_3d

use crate::error::{Result, SolidError};
use crate::geom::vector3d::{Point3, Vec3};
use crate::kernel::Kernel;
use crate::math::det;
use crate::surface::face_pair::OutwardPlane;

const MEET: &str = "surface::mid_joint::planes_meeting";
const MOVE: &str = "surface::mid_joint::move_edge_onto_line";

/// The most corners a polygon may have.
pub const MAX_CORNERS: usize = 100_000;

/// A line: a point on it and its unit direction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Line3 {
    /// A point on the line.
    pub point: Point3,
    /// The line's unit direction.
    pub direction: Vec3,
}

fn finite(v: Vec3) -> bool {
    v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
}

/// The line two planes meet in, or `None` when they are parallel within the angular tolerance
/// (whether they face the same way or opposite ways), or so near parallel that no point of the
/// line can be placed within the zone tolerance of both at this precision.
///
/// # Errors
/// [`SolidError::InvalidInput`] for a point or normal that is not finite, or a normal of zero
/// length.
pub fn planes_meeting(
    kernel: &Kernel,
    a: &OutwardPlane,
    b: &OutwardPlane,
) -> Result<Option<Line3>> {
    if !(finite(a.point) && finite(b.point) && finite(a.outward) && finite(b.outward)) {
        return Err(SolidError::InvalidInput {
            operation: MEET,
            reason: "a plane's point and normal must be finite",
        });
    }
    let (ua, ub) = (a.outward.unitize()?, b.outward.unitize()?);
    let along = ua.cross(ub);
    let sine_squared = along.length_squared();
    let tol = det::sin(kernel.tolerances.ang_tol_rad());
    // Parallel within the angular tolerance, or to working precision (no direction to unitize).
    if sine_squared <= tol * tol || sine_squared < crate::math::EFF_ZERO_SQ {
        return Ok(None);
    }
    // The point of both planes nearest the origin: with n = ua × ub and d the planes' offsets,
    // p = (da (ub × n) + db (n × ua)) / |n|^2, for p . ua = da (ua . (ub × n) = n . n), p . ub = db
    // and p . n = 0. It is built from n alone, not from 1 - (ua . ub)^2, which loses its digits
    // to cancellation as the planes near parallel.
    let (da, db) = (a.point.dot(ua), b.point.dot(ub));
    let point = ((ub.cross(along) * da) + (along.cross(ua) * db)) * (1.0 / sine_squared);
    // Planes so near parallel (under a tiny angular tolerance) that rounding moves the point off
    // either plane by more than the zone tolerance meet in no line this precision can place; nor
    // do planes whose point overflows (a NaN residual fails the test).
    let zone = kernel.tolerances.zone_tol_3d;
    if !(point.distance_along(a.point, ua).abs() <= zone
        && point.distance_along(b.point, ub).abs() <= zone)
    {
        return Ok(None);
    }
    Ok(Some(Line3 {
        point,
        direction: along.unitize()?,
    }))
}

/// Where two lines in one plane cross, or `None` when they are parallel within the angular
/// tolerance.
fn crossing(
    kernel: &Kernel,
    (p, d): (Point3, Vec3),
    (q, e): (Point3, Vec3),
) -> Result<Option<Point3>> {
    let n = d.cross(e);
    let n2 = n.length_squared();
    let sine = det::sin(kernel.tolerances.ang_tol_rad());
    if n2 <= sine * sine {
        return Ok(None);
    }
    let r = q - p;
    let (t, s) = (r.cross(e).dot(n) / n2, r.cross(d).dot(n) / n2);
    let (on_first, on_second) = (p + (d * t), q + (e * s));
    // Lines meant to cross in a plane do; skew ones are not this polygon's plane.
    if (on_first - on_second).length() > kernel.tolerances.zone_tol_3d {
        return Err(SolidError::InvalidInput {
            operation: MOVE,
            reason: "the line is not in the polygon's plane",
        });
    }
    Ok(Some(on_first))
}

/// The index after `i` among `n`, going round.
fn next(i: usize, n: usize) -> usize {
    if i + 1 >= n {
        0
    } else {
        i + 1
    }
}

/// The index before `i` among `n`, going round.
fn before(i: usize, n: usize) -> usize {
    if i == 0 {
        n.saturating_sub(1)
    } else {
        i - 1
    }
}

/// Moves edge `edge` of `polygon` (from corner `edge` to the corner after it) onto `line`, and
/// meets the edges beside it again there: the two corners of the edge slide along their
/// neighbouring edges to the line. The sheet grows where the line lies outside the polygon and
/// shrinks where it lies inside. `None` when the edge is not parallel to the line within the
/// angular tolerance, or a neighbouring edge is.
///
/// # Errors
/// [`SolidError::InvalidInput`] for fewer than three or more than [`MAX_CORNERS`] corners, a
/// corner or line that is not finite, an edge index past the corners, two corners at one place
/// where an edge's direction is needed, or a line that is not in the polygon's plane (it does
/// not meet a neighbouring edge within the zone tolerance).
pub fn move_edge_onto_line(
    kernel: &Kernel,
    polygon: &[Point3],
    edge: usize,
    line: &Line3,
) -> Result<Option<Vec<Point3>>> {
    let bad = |reason| SolidError::InvalidInput {
        operation: MOVE,
        reason,
    };
    let n = polygon.len();
    if !(3..=MAX_CORNERS).contains(&n) {
        return Err(bad("a polygon has three or more corners, and not too many"));
    }
    if !polygon.iter().all(|p| finite(*p)) || !finite(line.point) || !finite(line.direction) {
        return Err(bad("corners and the line must be finite"));
    }
    // Before `next(edge, n)`, whose `edge + 1` would overflow at `usize::MAX`.
    if edge >= n {
        return Err(bad("an edge past the corners"));
    }
    let corner = |i: usize| {
        polygon
            .get(i)
            .copied()
            .ok_or_else(|| bad("an edge past the corners"))
    };
    let (k, k1) = (edge, next(edge, n));
    let (a, b) = (corner(k)?, corner(k1)?);
    let along = line.direction.unitize()?;
    let sine = det::sin(kernel.tolerances.ang_tol_rad());
    if (b - a).unitize()?.cross(along).length() > sine {
        return Ok(None);
    }
    let (p, q) = (corner(before(k, n))?, corner(next(k1, n))?);
    let line_of =
        |from: Point3, to: Point3| -> Result<(Point3, Vec3)> { Ok((from, (to - from).unitize()?)) };
    let target = (line.point, along);
    let Some(new_a) = crossing(kernel, line_of(p, a)?, target)? else {
        return Ok(None);
    };
    let Some(new_b) = crossing(kernel, line_of(b, q)?, target)? else {
        return Ok(None);
    };
    let moved = polygon
        .iter()
        .enumerate()
        .map(|(i, c)| {
            if i == k {
                new_a
            } else if i == k1 {
                new_b
            } else {
                *c
            }
        })
        .collect();
    Ok(Some(moved))
}

#[cfg(test)]
#[path = "mid_joint_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
