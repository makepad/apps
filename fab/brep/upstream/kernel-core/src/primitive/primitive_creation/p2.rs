//! Partial analytic primitives, tapered extrusions, curve and pipe sweeps,
//! planar-path sweeps, skins and face blends.
//!
//! Upstream: `source/SMLib/src/SmPrimitiveCreation.cpp`,
//! `source/SMLib/inc/SmPrimitiveCreation.h`.
//!
//! | Rust | Upstream |
//! |------|----------|
//! | [`PrimitiveCreation::create_partial_cone`] | six-argument `CreateCone` |
//! | [`PrimitiveCreation::create_partial_sphere`] | four-argument `CreateSphere` |
//! | [`PrimitiveCreation::create_partial_torus`] | five-argument `CreateTorus` |
//! | [`PrimitiveCreation::create_taper_extrude`] | `CreateTaperExtrude` |
//! | [`PrimitiveCreation::create_curve_sweep_from_edges`] | `CreateCurveSweepFromEdges` |
//! | [`PrimitiveCreation::create_curve_sweep_from_faces`] | `CreateCurveSweepFromFaces` |
//! | [`PrimitiveCreation::create_pipe_sweep`] | `CreatePipeSweep` |
//! | [`PrimitiveCreation::create_sweep_along_planar_path`] | eight-argument static `CreateSweepAlongPlanarPath` |
//! | `sweep_profiles_along_path` (private) | `SweepProfilesAlongPath` |
//! | [`PrimitiveCreation::create_skin_primitive`] | nine-argument `CreateSkinPrimitive` |
//! | `skin_primitive_internal` (private) | `sm_CreateSkinPrimitiveInternal` |
//! | [`PrimitiveCreation::create_blend_primitive_between_faces`] | face/edge `CreateBlendPrimitive` |
//! | [`PrimitiveCreationAccess`] | B-rep services these entry points call |
//!
//! Deviations: typed ids and owned curve slots replace pointers; the caller's
//! [`PrimitiveCreationAccess`] resolves B-reps, contexts and services, and its
//! defaults return `Unported` for units that are not ported yet. Every caller
//! tail after such a call is ported. Upstream null dereferences (a missing edge
//! curve, a failed copy) become errors. Ignored statuses keep their outputs and
//! pass only `Unported` on. Debug drawing (`SM_DEBUG_CODE`) is not ported. No
//! recursion; loops are bounded by their input lists.

mod access;
mod blend;
mod curve_sweeps;
pub mod planar_path;
mod rotational;
mod skin;
mod taper;
mod taper_walls;

pub use super::p1::PrimitiveCreation;
pub use access::PrimitiveCreationAccess;
pub use skin::points_on_a_line;
pub use taper_walls::{CornerRefusal, TaperCornerRefusal};

use crate::curve::curve::Curve;
use crate::error::Result;
use crate::kernel::Kernel;
use crate::nurbs::b_spline_curve::p1::BSplineCurve;

/// The B-spline an `SmBSplineCurve` cast reaches: B-splines and the analytic kinds
/// built on one, with the NURB upstream's `SmLine` and `SmEllipse` hold (#15938; the
/// port builds theirs lazily, and a copy of the bare base refuses with 1001). `None`
/// for the kinds upstream's cast would misread.
///
/// # Errors
///
/// `Unported` from `MakeNurb`.
fn as_bspline(kernel: &Kernel, curve: &Curve) -> Result<Option<BSplineCurve>> {
    super::p3::bspline_with_nurb(kernel, curve)
}

#[cfg(test)]
#[path = "p2_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
