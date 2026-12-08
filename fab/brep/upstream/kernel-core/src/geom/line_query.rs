//! Where lines meet, as queries: the parameters at which two lines come closest
//! ([`closest_params`]) and the parameter at which a line crosses a plane ([`plane_crossing`]).
//! Each answers with the kernel's own solve ([`p1::line_line_closest_point`],
//! [`p1::line_plane_intersect`]) or not at all.
//!
//! Not upstream: the query face of those solves, for callers that read the answer and not why
//! it failed (SolidCraft's frame members first).
//!
//! Deviations: none (no upstream counterpart). No recursion.

use crate::geom::geom_utility::p1;
use crate::geom::vector3d::{Point3, Vec3};

/// The parameters `(t, s)` of the closest points of the lines `p + t·u` and `q + s·v`
/// ([`p1::line_line_closest_point`]). `None` for a direction of no length (within the kernel's
/// zero), lines that run parallel, or a crossing that fails.
#[must_use]
pub fn closest_params(p: Point3, u: Vec3, q: Point3, v: Vec3) -> Option<(f64, f64)> {
    p1::line_line_closest_point(p, u, q, v).ok()
}

/// The parameter `t` at which the line `p + t·u` crosses the plane through `o` with normal `n`
/// ([`p1::line_plane_intersect`]). `None` for a direction or normal of no length, or a line that
/// runs along the plane (within the kernel's zero, scaled by the direction's largest coordinate).
#[must_use]
pub fn plane_crossing(p: Point3, u: Vec3, o: Point3, n: Vec3) -> Option<f64> {
    p1::line_plane_intersect(p, u, o, n).ok()
}

#[cfg(test)]
#[path = "line_query_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
