//! The edge "on face edge form" check: the edge curve within the cross-section
//! tolerance of every face it bounds (`SmEdge::AssertValid` test 13).
//!
//! Upstream: `source/SMLib/src/SmEdge.cpp`, `source/SMLib/inc/SmEdge.h`.
//!
//! | Rust                       | Upstream                    |
//! |----------------------------|-----------------------------|
//! | [`is_on_face_edge_form`]   | `SmEdge::IsOnFaceEdgeForm`  |
//! | [`assert_test_edge13`]     | `sm_AssertTestEdge13`       |
//!
//! Deviations: the optional `double*` max-gap output is the second tuple member,
//! always returned. `GetMaxEdgeFaceGap` fills the edge uses' gap cache, so the B-rep
//! is `&mut`. `SmTol::GetXSectTol3d(this, pFace)` is the sum of the two
//! `SmTopology::GetTolerance` zone tolerances (`SM_USE_OLDTOL`), the system zone
//! tolerance for a null face. `dMaxGap3d < *pMaxEdgeFaceGap` resolves to
//! `operator<(double, const SmGap&)` (`fabs(d) < gap`); `*pMaxEdgeFaceGap >
//! sXSectTol3d` to `operator>(double, const SmTol3d&)` on the gap's `m_dGap3d`. No
//! recursion; the face loop is bounded by the edge's edge uses.

use crate::error::Result;
use crate::geom::tol::{self, SmallTopoType};
use crate::kernel::Kernel;
use crate::topology::edgeuse::p1 as eu1;
use crate::topology::face::p2 as face2;
use crate::topology::{Brep, EdgeId};

/// `SmEdge::IsOnFaceEdgeForm(&dMaxGap3d)`: `(ok, max_gap_3d)`. `ok` is false when the
/// cached max edge/face gap of an edge use on any of the edge's faces exceeds
/// `SmTol::GetXSectTol3d(edge, face)`; `max_gap_3d` is the largest such gap (`0.0`
/// when there is none).
///
/// # Errors
///
/// [`crate::SolidError::NotFound`] for a dangling id; those of
/// [`eu1::max_edge_face_gap`] (the gap calculation's own status is ignored, as
/// upstream).
pub fn is_on_face_edge_form(k: &Kernel, b: &mut Brep, e: EdgeId) -> Result<(bool, f64)> {
    // locals
    let mut ok = true;
    let mut max_gap_3d = 0.0_f64;
    let faces = super::faces(b, e, None)?;

    // for every face - check for Max Edge/Face gaps
    for f in faces {
        // When Edge is connected to Face through an Edgeuse
        let Some(eu) = super::edgeuse_of_face(b, e, Some(f))? else {
            continue;
        };
        let face = eu1::face(b, eu)?;

        // gap free Edge/Face XSectTol3d
        let edge_zone = tol::zone_tol3d(k, super::tolerance(b, e)?);
        let face_zone = match face {
            Some(face) => tol::zone_tol3d(k, face2::tolerance(b, face)?),
            None => tol::zone_tol_3d(k, SmallTopoType::NormalSize),
        };
        let xsect_tol_3d = tol::xsect_tol_3d_from_zones(k, edge_zone, face_zone);

        // Find the Max Edge/Face gap
        if let Some(gap) = eu1::max_edge_face_gap(k, b, eu, false)? {
            // Save the largest MaxEdgeFaceGap
            if max_gap_3d.abs() < gap.gap_3d {
                max_gap_3d = gap.gap_3d;
            }
            // update the output
            if gap.gap_3d > xsect_tol_3d {
                ok = false;
            }
        }
    }
    Ok((ok, max_gap_3d))
}

/// `sm_AssertTestEdge13(pEdge, &dMaxGap3d)`: `(ok, max_gap_3d)` of
/// [`is_on_face_edge_form`] (`SmEdge::AssertValid` test 13, level 2).
///
/// # Errors
///
/// Those of [`is_on_face_edge_form`].
pub fn assert_test_edge13(k: &Kernel, b: &mut Brep, e: EdgeId) -> Result<(bool, f64)> {
    // bRtn == FALSE when Vertex Point is more than ScaledZero from best corner pos defined by connected faces
    is_on_face_edge_form(k, b, e)
}

#[cfg(test)]
#[path = "edge_form_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
