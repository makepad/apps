//! Whether two tolerant points are one point: each is a ball, its point with its tolerance as
//! the radius (a tolerant vertex), and the two are one when the balls touch. A file may write
//! one corner as two vertices at one point; a reader joins them by this test.
//!
//! Upstream: none (not in SMLib).
//!
//! | Rust              | Upstream |
//! |-------------------|----------|
//! | [`points_meet`]   | (none)   |
//!
//! Deviations: no upstream counterpart.

use crate::math::Point3;

/// Whether the tolerant point `a` (tolerance `a_tol`) and `b` (tolerance `b_tol`) are one: their
/// distance is no more than the sum of their tolerances. When they are, the tolerance `a` takes
/// as the one point: the radius of the least ball about `a` that holds `b`'s ball,
/// `max(a_tol, b_tol + distance)`. `None` when they are apart, or when a point or tolerance is
/// not finite or a tolerance is negative.
#[must_use]
pub fn points_meet(a: Point3, a_tol: f64, b: Point3, b_tol: f64) -> Option<f64> {
    let finite = |p: Point3| p.x.is_finite() && p.y.is_finite() && p.z.is_finite();
    let tolerance = |t: f64| t.is_finite() && t >= 0.0;
    if !(finite(a) && finite(b) && tolerance(a_tol) && tolerance(b_tol)) {
        return None;
    }
    let gap = a.distance(b);
    if gap <= a_tol + b_tol {
        Some(a_tol.max(b_tol + gap))
    } else {
        None
    }
}

#[cfg(test)]
#[path = "vertex_meet_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
