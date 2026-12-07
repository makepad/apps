//! The plane a sweep path lies in, within an angle: the plane a pipe or a pattern along a path
//! needs before it turns the profile or the copies along it (#16084).
//!
//! Upstream: none (not in SMLib).
//!
//! | Rust                  | Upstream |
//! |-----------------------|----------|
//! | [`path_plane_normal`] | (none)   |
//! | [`PathPlanePiece`]    | (none)   |
//! | [`PieceFit`]          | (none)   |
//!
//! The candidate normal is the axis of the path's first arc, or else the turn between its first
//! two directions of travel that are not parallel; a straight path lies in many planes and gets
//! one of them. Every piece is then checked against it over its whole length: a line by its
//! directions of travel, an arc by its axis, and a free-form span by its control points. A
//! rational Bézier span with positive weights lies in the convex hull of its control points, and
//! a span in a plane has all of them in that plane, so the control points decide the whole span,
//! not sampled points of it.
//!
//! Deviations: no upstream counterpart. A vector of length at most [`MIN_LENGTH`] has no
//! direction, as the application's own normalisation reads it.

use crate::math::det;
use crate::math::Vec3;

/// The length at or below which a vector has no direction.
pub const MIN_LENGTH: f64 = 1e-9;

/// How one piece of the path is checked against the candidate plane.
#[derive(Clone, Debug, PartialEq)]
pub enum PieceFit {
    /// A line: each of its directions of travel (its start and end tangents) lies in the plane.
    /// A line with no direction fits no plane.
    Directions(Vec<[f64; 3]>),
    /// An arc: its axis (any length, either sense) is along the plane's normal.
    Axis([f64; 3]),
    /// A free-form rational Bézier span with positive weights: its start, and its control
    /// points in space (`None` when one of them has no Euclidean point, which fits no plane).
    /// Every control point lies in the plane through the start, within the angle as seen from
    /// the start. A span whose [`PathPlanePiece::directions`] is empty fits no plane.
    ControlPoints {
        /// Where the span starts.
        start: [f64; 3],
        /// The span's Euclidean control points.
        points: Option<Vec<[f64; 3]>>,
    },
}

/// One piece of a path, as [`path_plane_normal`] reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct PathPlanePiece {
    /// The piece's unit directions of travel that the candidate normal's turn is read from, in
    /// order along the path (a line's or an arc's two end tangents, points along a free-form
    /// span).
    pub directions: Vec<[f64; 3]>,
    /// The axis of an arc, which gives the candidate normal when it is the path's first arc;
    /// `None` for any other piece.
    pub arc_axis: Option<[f64; 3]>,
    /// How the piece is checked against the candidate plane.
    pub fit: PieceFit,
}

/// `v` made unit; `None` for a vector of length at most [`MIN_LENGTH`] or not finite.
fn unit(v: Vec3) -> Option<Vec3> {
    let l = v.length();
    (l > MIN_LENGTH && l.is_finite()).then(|| v * (1.0 / l))
}

/// The unit normal of a plane the whole path lies in, within `tol` radians (see the module
/// documentation). `None` for a path that leaves every plane, has no direction, or has no
/// pieces.
#[must_use]
pub fn path_plane_normal(pieces: &[PathPlanePiece], tol: f64) -> Option<[f64; 3]> {
    let within = det::sin(tol);
    let dirs: Vec<Vec3> = pieces
        .iter()
        .flat_map(|p| p.directions.iter().map(|d| Vec3::from(*d)))
        .collect();
    let first = *dirs.first()?;
    let arc = pieces
        .iter()
        .find_map(|p| p.arc_axis.and_then(|a| unit(Vec3::from(a))));
    let turn = || {
        dirs.iter().find_map(|d| {
            let c = first.cross(*d);
            unit(c).filter(|_| c.length() > within)
        })
    };
    // A straight path: any plane through its line.
    let straight = || {
        let other = if first.x.abs() < 0.9 {
            Vec3::new(1.0, 0.0, 0.0)
        } else {
            Vec3::new(0.0, 1.0, 0.0)
        };
        unit(first.cross(other))
    };
    let n = arc.or_else(turn).or_else(straight)?;
    let fits = |p: &PathPlanePiece| match &p.fit {
        PieceFit::Axis(a) => unit(Vec3::from(*a)).is_some_and(|k| k.cross(n).length() <= within),
        PieceFit::Directions(d) => {
            !d.is_empty() && d.iter().all(|d| Vec3::from(*d).dot(n).abs() <= within)
        }
        PieceFit::ControlPoints { start, points } => {
            let start = Vec3::from(*start);
            !p.directions.is_empty()
                && points.as_ref().is_some_and(|q| {
                    q.iter().all(|q| {
                        let v = Vec3::from(*q) - start;
                        v.dot(n).abs() <= within * v.length()
                    })
                })
        }
    };
    pieces.iter().all(fits).then(|| n.to_array())
}

#[cfg(test)]
#[path = "path_plane_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
