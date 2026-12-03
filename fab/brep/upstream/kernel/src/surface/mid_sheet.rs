//! The plane geometry of a mid-sheet: what lies inside a thin wall (so a face no wider than the
//! wall, its rim, is told from one that needs a sheet of its own), a planar polygon's area, a
//! point dropped onto a plane, and a point's coordinates in a plane's frame and back.
//!
//! A wall is the material between two faces that face each other
//! ([`face_pair`](crate::surface::face_pair) for planes,
//! [`face_pair_cylinder`](crate::surface::face_pair_cylinder) for cylinders): a flat wall is the
//! slab behind its first face, as thick as the pair is; a round wall is the shell between the two
//! radii about the shared axis. A point lies in it when it is within `slack` of that slab or shell.
//!
//! Not upstream: no counterpart in SMLib. Deviations: none. No recursion.

use crate::error::{Result, SolidError};
use crate::geom::vector3d::{Point3, Vec3};
use crate::surface::face_pair::OutwardPlane;

const HOLDS: &str = "surface::mid_sheet::wall_holds";
const AREA: &str = "surface::mid_sheet::polygon_area";
const FRAME: &str = "surface::mid_sheet::frame";

/// The most points one call takes.
pub const MAX_POINTS: usize = 1_000_000;

/// A thin wall, as two faces that face each other bound it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Wall {
    /// A flat wall: the slab behind `face` (its outward normal points out of the wall),
    /// `thickness` deep.
    Flat {
        /// The wall's first face.
        face: OutwardPlane,
        /// The distance to the other face (positive).
        thickness: f64,
    },
    /// A round wall: the shell between two radii about one axis.
    Round {
        /// A point on the axis.
        axis_point: Point3,
        /// The axis direction (any nonzero length).
        axis: Vec3,
        /// The inner face's radius (positive).
        inner: f64,
        /// The outer face's radius (more than the inner).
        outer: f64,
    },
}

/// A plane frame: an origin and two unit axes at right angles in the plane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    /// The frame's origin.
    pub origin: Point3,
    /// The first axis (unit length).
    pub x: Vec3,
    /// The second axis (unit length, at right angles to `x`).
    pub y: Vec3,
}

fn finite(v: Vec3) -> bool {
    v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
}

/// Whether every one of `points` lies in `wall`, within `slack`: no farther in front of the
/// first face or behind the second than `slack` (flat), or no nearer the axis than the inner
/// radius less `slack` nor farther than the outer radius and `slack` (round). True for no points.
///
/// # Errors
/// [`SolidError::InvalidInput`] for a wall, point or slack that is not finite, a negative slack, a
/// thickness or radius that is not positive, an outer radius no larger than the inner, a normal
/// or axis of zero length, or more than [`MAX_POINTS`] points.
pub fn wall_holds(wall: &Wall, points: &[Point3], slack: f64) -> Result<bool> {
    let bad = |reason| SolidError::InvalidInput {
        operation: HOLDS,
        reason,
    };
    if points.len() > MAX_POINTS {
        return Err(bad("too many points"));
    }
    if !slack.is_finite() || slack < 0.0 {
        return Err(bad("the slack must be a finite number, zero or more"));
    }
    if !points.iter().all(|p| finite(*p)) {
        return Err(bad("every point must be finite"));
    }
    match *wall {
        Wall::Flat { face, thickness } => {
            if !(finite(face.point) && finite(face.outward) && thickness.is_finite()) {
                return Err(bad("a flat wall's face and thickness must be finite"));
            }
            if thickness <= 0.0 {
                return Err(bad("a flat wall's thickness must be positive"));
            }
            let n = face.outward.unitize()?;
            // How deep behind the first face: 0 on it, the thickness on the other face.
            Ok(points.iter().all(|p| {
                let depth = face.point.distance_along(*p, n);
                depth >= -slack && depth <= thickness + slack
            }))
        }
        Wall::Round {
            axis_point,
            axis,
            inner,
            outer,
        } => {
            if !(finite(axis_point) && finite(axis) && inner.is_finite() && outer.is_finite()) {
                return Err(bad("a round wall's axis and radii must be finite"));
            }
            if inner <= 0.0 || outer <= inner {
                return Err(bad(
                    "a round wall's radii must be positive, the outer larger than the inner",
                ));
            }
            let u = axis.unitize()?;
            Ok(points.iter().all(|p| {
                let from = *p - axis_point;
                let radial = (from - (u * from.dot(u))).length();
                radial >= inner - slack && radial <= outer + slack
            }))
        }
    }
}

/// The area of the planar polygon through `corners` in order (the length of half the sum of
/// the cross products of consecutive corners; for a polygon that is not planar, the area of its
/// projection onto its best plane). Zero for fewer than three corners.
///
/// # Errors
/// [`SolidError::InvalidInput`] for a corner that is not finite or more than [`MAX_POINTS`]
/// corners.
pub fn polygon_area(corners: &[Point3]) -> Result<f64> {
    if corners.len() > MAX_POINTS {
        return Err(SolidError::InvalidInput {
            operation: AREA,
            reason: "too many corners",
        });
    }
    if !corners.iter().all(|p| finite(*p)) {
        return Err(SolidError::InvalidInput {
            operation: AREA,
            reason: "every corner must be finite",
        });
    }
    // Measured from the first corner, so the products follow the polygon's size and not its
    // distance from the origin (the sum is the same in exact arithmetic: the terms in the
    // origin's cross product cancel round a closed polygon).
    let Some(&o) = corners.first() else {
        return Ok(0.0);
    };
    let next = corners.iter().cycle().skip(1);
    let sum = corners
        .iter()
        .zip(next)
        .fold(Vec3::new(0.0, 0.0, 0.0), |s, (a, b)| {
            s + (*a - o).cross(*b - o)
        });
    Ok(sum.length() * 0.5)
}

/// `point` dropped onto `plane` along its normal.
///
/// # Errors
/// [`SolidError::InvalidInput`] for a point or plane that is not finite, or a normal of zero
/// length.
pub fn onto_plane(plane: &OutwardPlane, point: Point3) -> Result<Point3> {
    if !(finite(point) && finite(plane.point) && finite(plane.outward)) {
        return Err(SolidError::InvalidInput {
            operation: FRAME,
            reason: "the point and the plane must be finite",
        });
    }
    let n = plane.outward.unitize()?;
    Ok(point - (n * point.distance_along(plane.point, n)))
}

fn check_frame(frame: &Frame) -> Result<()> {
    if finite(frame.origin) && finite(frame.x) && finite(frame.y) {
        Ok(())
    } else {
        Err(SolidError::InvalidInput {
            operation: FRAME,
            reason: "the frame must be finite",
        })
    }
}

/// `point`'s coordinates in `frame`: how far along each axis it stands from the origin (the
/// point dropped onto the frame's plane, read in its axes).
///
/// # Errors
/// [`SolidError::InvalidInput`] for a point or frame that is not finite.
pub fn in_frame(frame: &Frame, point: Point3) -> Result<[f64; 2]> {
    check_frame(frame)?;
    if !finite(point) {
        return Err(SolidError::InvalidInput {
            operation: FRAME,
            reason: "the point must be finite",
        });
    }
    Ok([
        point.distance_along(frame.origin, frame.x),
        point.distance_along(frame.origin, frame.y),
    ])
}

/// The point at coordinates `uv` of `frame`.
///
/// # Errors
/// [`SolidError::InvalidInput`] for coordinates or a frame that are not finite.
pub fn from_frame(frame: &Frame, uv: [f64; 2]) -> Result<Point3> {
    check_frame(frame)?;
    let [u, v] = uv;
    if !(u.is_finite() && v.is_finite()) {
        return Err(SolidError::InvalidInput {
            operation: FRAME,
            reason: "the coordinates must be finite",
        });
    }
    Ok(frame.origin + (frame.x * u) + (frame.y * v))
}

#[cfg(test)]
#[path = "mid_sheet_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
