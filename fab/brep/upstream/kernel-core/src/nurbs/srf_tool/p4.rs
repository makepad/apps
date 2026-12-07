//! Surface knot removal that keeps a given set of knots, and compatibility of a set
//! of surfaces in both directions.
//!
//! Upstream: `source/SMLib/src/NL_SrfTool.cpp`, `source/SMLib/inc/NL_SrfTool.h`.
//!
//! | Rust                         | Upstream                      |
//! |------------------------------|-------------------------------|
//! | [`remove_knots_constrained`] | `N_SrfRemoveKnotsConstraints` |
//! | [`make_compatible_uv`]       | `N_MakeSrfsCompatibleUV`      |
//!
//! Deviations:
//! - `N_SrfRemoveKnotsConstraints` is `N_SrfRemoveAllKnots` with one change: a
//!   distinct interior knot listed in `UK` / `VK` starts with the "not removable"
//!   bound instead of its one-step removal bound. Both share one implementation
//!   (`nurbs::srf_tool::p3`), so every deviation listed there applies here too (new
//!   surface instead of an out-param, the handling of a failed basis-maximum search,
//!   bounds-checked arrays).
//! - The constraint arrays with their highest indices (`UK, mu`, `VK, mv`, `NULL` for
//!   none) become `Option<&[f64]>`; the highest index is the slice length minus one.
//!   Upstream skips the leading entries equal to the first knot without a bound
//!   check; a list that is empty or holds nothing but that value (upstream reads
//!   past the array) returns [`SolidError::InvalidInput`]. A list is only read for a
//!   direction that is removed.
//! - `N_MakeSrfsCompatibleUV` passes `k` (the highest index); [`make_compatible_uv`]
//!   takes the slice of surfaces (see `nurbs::srf_tool::p3::make_compatible`).

use crate::error::Result;
#[cfg(doc)]
use crate::error::SolidError;
use crate::nurbs::srf_basic::{Direction, Surface};

use super::p3::{make_compatible, remove_knots_kept};

/// Removes every knot of `sur` (in u, v or both) whose removal keeps the surface
/// within `tol`, except the knots listed in `keep_u` / `keep_v`
/// (`N_SrfRemoveKnotsConstraints`). Knots are removed one at a time, always the one
/// with the smallest error bound, accumulating the bounds per span pair; weights must
/// stay within the allowed range, and the tolerance is scaled for rational surfaces
/// by `wmin / (1 + pmax)`.
///
/// Each list is sorted ascending and may hold the end knots and repeated values; it
/// is matched against the distinct interior knots in order, as upstream: the list
/// only advances on a match, so an entry that is not one of the knots keeps every
/// later entry from matching.
///
/// Errors: as `nurbs::srf_tool::p3::remove_all_knots`; [`SolidError::InvalidInput`]
/// for a list that is empty or contains only the first knot.
pub fn remove_knots_constrained(
    sur: &Surface,
    keep_u: Option<&[f64]>,
    keep_v: Option<&[f64]>,
    tol: f64,
    dir: Direction,
) -> Result<Surface> {
    remove_knots_kept(
        sur,
        [keep_u, keep_v],
        tol,
        dir,
        "nurbs::srf_tool::p4::remove_knots_constrained",
    )
}

/// Makes the surfaces compatible in both directions (`N_MakeSrfsCompatibleUV`):
/// `nurbs::srf_tool::p3::make_compatible` with [`Direction::UV`].
///
/// Errors: as `make_compatible`.
pub fn make_compatible_uv(sur: &mut [Surface]) -> Result<()> {
    make_compatible(sur, Direction::UV)
}

#[cfg(test)]
#[path = "p4_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
