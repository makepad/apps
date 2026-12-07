//! Whether a curve lies on a face (not upstream, #16713): on the face's surface, over the whole
//! of its interval, and inside the face's trim. The test of a section a split makes, which must
//! be a piece of the face it was cut by.
//!
//! The curve is on the surface by the kernel's simple coincidence check
//! ([`crate::surface::surface::Surface::simple_coincidence_checker`], the one the B-rep's
//! coincidence validator runs on an edge and a face), with every sampled point of the interval
//! within the tolerance of the surface and the curve tangent to it there. It is inside the trim
//! by the kernel's classification of each part of the interval against the face's boundary
//! (`classify_interval_on_face`): each part is in the face or on
//! an edge of it, none outside.

use crate::curve::curve::Curve;
use crate::error::{Result, SolidError};
use crate::geom::extent1d::Extent1d;
use crate::geom::solution_array::SolutionType;
use crate::intersect::point_class::PointClassType;
use crate::kernel::Kernel;
use crate::query::brep::BrepFaceServices;
use crate::topology::brep_cache::CacheObject;
use crate::topology::face::{p1, p2};
use crate::topology::{Brep, FaceId};

const OP: &str = "topology::face::curve_on";

/// Whether `curve` over `interval` lies on face `f` of `b` within `tol` (3D): every sampled
/// point of the interval on the face's surface with the curve tangent to it, and the whole
/// interval inside the face's trim loops or on their edges. A curve with a part off the
/// surface or outside the trim is `false`, not an error. The classification may add UV trim
/// curves to `b`.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for a face without a surface or for a `tol` that is not finite
/// and positive; [`SolidError::NotFound`] for a dangling id; the kernel's errors from the
/// evaluations and the classification.
pub fn curve_lies_on_face(
    k: &Kernel,
    b: &mut Brep,
    f: FaceId,
    curve: &Curve,
    interval: Extent1d,
    tol: f64,
) -> Result<bool> {
    if !(tol.is_finite() && tol > 0.0) {
        return Err(SolidError::invalid_input(
            OP,
            "the tolerance is not positive",
        ));
    }
    let domain = p1::calculate_uv_domain_from_uv_trim_curves(k, b, f, true, false, false)?.domain;
    let Some(surface) = b.face(f)?.surface.as_ref() else {
        return Err(SolidError::invalid_input(OP, "the face has no surface"));
    };
    let surface = surface.clone_for_evaluation()?;
    // Full coincidence (no partial), so a part of the interval off the surface is no. The
    // face's own surface: its trimmed-surface services come from the B-rep.
    let found = {
        let mut services = BrepFaceServices::new(b);
        surface.simple_coincidence_checker_with_context(
            k,
            &domain,
            curve,
            &interval,
            tol,
            false,
            [None::<CacheObject>, Some(CacheObject::Surface(f))],
            None,
            &mut services,
        )?
    };
    let Some(found) = found else {
        return Ok(false);
    };
    if found.solution_type != SolutionType::RangeOfValues
        || found.start.solution_value > tol
        || found.end.solution_value > tol
    {
        return Ok(false);
    }
    Ok(
        p2::classify_interval_on_face(k, b, f, curve, interval, tol)?
            .iter()
            .all(|class| matches!(class, PointClassType::Face | PointClassType::Edge)),
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
#[path = "curve_on_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
