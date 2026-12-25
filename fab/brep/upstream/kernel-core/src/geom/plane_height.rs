//! Whether a plane is one of the planes square to a direction at a given height along it
//! (not upstream, #16713): the test of a prism's planar cap, which an extrusion's start and
//! end faces are. And whether a point, or a planar face by its corners, lies on such a plane
//! (not upstream, #16864): Delete Face extending a neighbour's plane across a gap.
//!
//! For a loft (not upstream, #17580): whether a section faces back from the one before it
//! ([`faces_back`]), and where a polyline leaves a plane ([`plane_departures`]): a closed guide
//! rail is opened where it leaves the first section.

use crate::geom::geom_utility::p1::{determinant_3_vectors, intersect_three_planes};
use crate::geom::vector3d::Vec3;

/// How far from parallel two unit normals may be for their planes to be square to each other:
/// the length of their cross product.
const SQUARE_TO: f64 = 1.0e-9;

/// Whether the plane through `face_origin` with unit normal `face_normal` is square to the unit
/// direction `normal` (the length of the cross product of the two normals under `1e-9`, so
/// either way round) and lies at `height` along `normal` from `origin`, to within `tol`. A
/// value that is not finite is no plane square to anything: `false`.
#[must_use]
pub fn is_square_plane_at(
    face_origin: Vec3,
    face_normal: Vec3,
    origin: Vec3,
    normal: Vec3,
    height: f64,
    tol: f64,
) -> bool {
    face_normal.cross(normal).length() < SQUARE_TO
        && ((face_origin - origin).dot(normal) - height).abs() <= tol
}

/// How far from the same direction two unit normals may be for their planes to face the same
/// way: one less their dot product.
const SAME_WAY: f64 = 1.0e-9;

/// Whether `point` lies within `tol` of the plane at `height` along the unit direction `normal`
/// from the world origin. A value that is not finite is on no plane: `false`.
#[must_use]
pub fn is_point_at(point: Vec3, normal: Vec3, height: f64, tol: f64) -> bool {
    (point.dot(normal) - height).abs() <= tol
}

/// Whether a planar face with unit normal `face_normal`, whose boundary has the corners
/// `corners`, lies on the plane at `height` along the unit direction `normal` from the world
/// origin, within `tol`: the normals point the same way (their dot within `1e-9` of one) and
/// every corner is on the plane ([`is_point_at`]). The normals alone do not settle it on a
/// large face: two within `1e-9` in dot (4.5e-5 rad) still part by 0.045 across a metre. No
/// corners, or a value that is not finite: `false`.
#[must_use]
pub fn is_face_on_plane_at(
    face_normal: Vec3,
    corners: &[Vec3],
    normal: Vec3,
    height: f64,
    tol: f64,
) -> bool {
    face_normal.dot(normal) > 1.0 - SAME_WAY
        && !corners.is_empty()
        && corners.iter().all(|p| is_point_at(*p, normal, height, tol))
}

/// Whether a loft section with plane normal `normal` and middle `middle` faces back from the
/// section before it, with normal `before_normal` (as turned to face along the loft) and middle
/// `before_middle`: whether the two normals point to opposite sides of the step from the one
/// middle to the other, one along the loft and the other against it. The rule is the same at
/// every angle between the planes: parallel planes face the same way when their normals do,
/// and at a quarter turn, where the normals are square whichever way the sections were drawn,
/// only the step tells. A normal square to the step faces neither way, and a section with it
/// does not face back; so does a value that is not finite.
#[must_use]
pub fn faces_back(before_normal: Vec3, before_middle: Vec3, normal: Vec3, middle: Vec3) -> bool {
    let step = middle - before_middle;
    let (a, b) = (before_normal.dot(step), normal.dot(step));
    (a < 0.0 && b > 0.0) || (a > 0.0 && b < 0.0)
}

/// Where the polyline `points` leaves the plane through `origin` with unit normal `normal`, in
/// order along it: each as the index of the segment it is on and the point. A segment leaves
/// the plane where it crosses it (its ends on opposite sides, each farther than `tol`: the
/// point where the segment meets the plane) or where it starts on the plane (within `tol`) and
/// ends off it (its start). A run along the plane leaves it at its last point; a segment that
/// ends on the plane arrives and does not leave.
#[must_use]
pub fn plane_departures(
    points: &[Vec3],
    origin: Vec3,
    normal: Vec3,
    tol: f64,
) -> Vec<(usize, Vec3)> {
    let side = |q: Vec3| (q - origin).dot(normal);
    points
        .windows(2)
        .enumerate()
        .filter_map(|(k, w)| {
            let [a, b] = w else { return None };
            let (fa, fb) = (side(*a), side(*b));
            if fa.abs() <= tol && fb.abs() > tol {
                Some((k, *a))
            } else if fa.abs() > tol && fb.abs() > tol && (fa < 0.0) != (fb < 0.0) {
                Some((k, *a + (*b - *a) * (fa / (fa - fb))))
            } else {
                None
            }
        })
        .collect()
}

/// The triple product of three unit normals under which their planes share a line (or two
/// are parallel) instead of meeting in one point.
const DEPENDENT: f64 = 1.0e-9;

/// Where the planes `n · x = d` of `planes` (unit normals) meet: one point when the normals'
/// triple product is at least [`DEPENDENT`] ([`intersect_three_planes`]), else `None`. Delete
/// Face's corner across a gap, where three neighbours' planes meet.
#[must_use]
pub fn three_planes_meet(planes: [(Vec3, f64); 3]) -> Option<Vec3> {
    let [(a, da), (b, db), (c, dc)] = planes;
    if determinant_3_vectors(a, b, c).abs() < DEPENDENT {
        return None;
    }
    intersect_three_planes(a * da, a, b * db, b, c * dc, c)
        .ok()
        .filter(|x| x.x.is_finite() && x.y.is_finite() && x.z.is_finite())
}

/// Where the line through `from` and `to` meets each plane `normal · x = height` of `planes`
/// (unit normals), with each point's distance from `from`: none for a plane the line runs
/// along (`|normal · (to − from)|` within 1e-9 of the segment's length), and none at all when
/// `from` and `to` lie within `close` of each other.
#[must_use]
pub fn line_planes_meet(
    from: Vec3,
    to: Vec3,
    planes: &[(Vec3, f64)],
    close: f64,
) -> Vec<(f64, Vec3)> {
    let dir = to - from;
    let len = dir.length();
    if len.is_nan() || len <= close {
        return Vec::new();
    }
    planes
        .iter()
        .filter_map(|&(n, d)| {
            let along = n.dot(dir);
            if along.abs() <= 1e-9 * len {
                return None;
            }
            let x = from + dir * ((d - n.dot(from)) / along);
            (x.x.is_finite() && x.y.is_finite() && x.z.is_finite()).then(|| (x.distance(from), x))
        })
        .collect()
}

#[cfg(test)]
#[path = "plane_height_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
