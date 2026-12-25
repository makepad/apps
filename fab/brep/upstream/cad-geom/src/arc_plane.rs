//! A circular arc in space and a plane: whether a sampled polyline spans the arc, and whether the
//! arc lies in a plane and which way round it runs there.

use cad_values::Vec3;

use crate::vec_geom::Vec3Geom;
use crate::vector::{EFF_ZERO_SQ, parallel_sense};

/// Whether a polyline from `first` to `last` runs from the arc's `start` to its `end`: each end
/// within `tol` of the arc's.
#[must_use]
pub fn samples_span_arc(first: Vec3, last: Vec3, start: Vec3, end: Vec3, tol: f64) -> bool {
    first.dist(start) <= tol && last.dist(end) <= tol
}

/// How a circular arc (`center`, `normal`, `radius`, running counter-clockwise about `normal`)
/// lies in the plane `n·p = off` (`n` a unit normal). `Some(reversed)` when it lies in it: its
/// radius finite and longer than `tol`, its centre within `tol` of the plane and its normal within
/// `ang_tol_deg` degrees of `n` either way; `reversed` when its normal points against `n`, so the
/// arc runs clockwise seen along `n` (its ends swap for a counter-clockwise arc in the plane).
/// `None` otherwise.
#[must_use]
pub fn arc_sense_in_plane(
    center: Vec3,
    normal: Vec3,
    radius: f64,
    n: Vec3,
    off: f64,
    tol: f64,
    ang_tol_deg: f64,
) -> Option<bool> {
    let fits = radius.is_finite() && radius > tol && (n.dot(center) - off).abs() <= tol;
    let (parallel, against) = parallel_sense(normal.into(), n.into(), ang_tol_deg, EFF_ZERO_SQ);
    if fits && parallel { against } else { None }
}

#[cfg(test)]
#[path = "arc_plane_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
