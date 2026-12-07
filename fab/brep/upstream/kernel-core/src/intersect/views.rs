//! A curve from two views: the 3D curves seen as one curve along one direction and as another
//! along a second, where the two curves' extrusions along their directions meet.
//!
//! Upstream: none.
//!
//! | Rust                    | Upstream        |
//! |-------------------------|-----------------|
//! | [`curves_from_views`]   | (not upstream)  |
//! | [`views_do_not_meet`]   | (not upstream)  |
//!
//! Each curve is extruded along its unit direction both ways from itself, far enough that no
//! meeting point is left out, and the two extrusions are intersected
//! ([`intersect_surfaces_within`]) at the kernel's default approximation tolerance
//! ([`approx_tol3d`] of [`USE_DEFAULT`]: half its zone tolerance). The intersector's own default,
//! a thousandth of the surfaces' size, is not taken: these sheets reach far past the curves, so
//! at model scale it is a thousand times coarser than the curves need.
//!
//! How far is a bound, not a search: a point `X` seen on both curves is
//! `X = p + s â = q + t b̂` with `p` on the first curve and `q` on the second. Its component
//! across `b̂` gives `s (â - (â·b̂) b̂) = (q - p) - ((q - p)·b̂) b̂`, so `|s| sin θ <= |q - p| <= D`,
//! with `θ` the angle between the directions and `D` the diagonal of the box around both
//! curves' control polygons (a NURBS curve with positive weights lies in the convex hull of its
//! control points, so in that box); `|t|` likewise. Each extrusion
//! reaches [`REACH_MARGIN`] times `D / sin θ` on either side, so the meeting curves end on the
//! curves' own ends, never on an extrusion's far edge.
//!
//! Deviations: none (no upstream counterpart). No recursion.

#![allow(clippy::neg_cmp_op_on_partial_ord)] // NaN-refusing tests

use crate::curve::curve::Curve;
use crate::curve::from_parameters::b_spline_part;
use crate::error::intersect::IntersectFailure;
use crate::error::{Result, SolidError};
use crate::geom::tol::{approx_tol3d, USE_DEFAULT};
use crate::geom::vector3d::Vec3;
use crate::intersect::api_intersectors::intersect_surfaces_within;
use crate::kernel::Kernel;
use crate::math::EFF_ZERO_RAD;
use crate::nurbs::b_spline_curve::BSplineCurve;
use crate::nurbs::b_spline_surface::BSplineSurface;
use crate::nurbs::crv_basic::Curve as NurbCurve;
use crate::nurbs::geom::MinMaxBox;
use crate::surface::surface::Surface;

const OP: &str = "intersect::views::curves_from_views";

/// How many times the bound on a meeting point's distance from its curve each extrusion
/// reaches on either side of the curve: past the bound by as much again, so that no meeting
/// curve ends on an extrusion's far edge.
pub const REACH_MARGIN: f64 = 2.0;

/// The 3D curves seen as `a` along `a_dir` and as `b` along `b_dir`: where `a` extruded along
/// `a_dir` meets `b` extruded along `b_dir`, both ways from each curve (the module docs give
/// how far). Each curve is returned as a B-spline, as the intersector traces it to the kernel's
/// default approximation tolerance ([`approx_tol3d`] of [`USE_DEFAULT`]) of both extrusions: each
/// of its spans checked at interior samples against both (docs/ssi.md, §4.3), not certified.
/// The directions need not be
/// unit vectors, nor the curves planar: a curve that is not flat across its direction is seen
/// as its shadow along it.
///
/// # Errors
///
/// `InvalidInput` for a direction not finite or shorter than the kernel's zero, directions
/// within [`EFF_ZERO_RAD`] of parallel (either way), or curves whose box has no size or one
/// not finite; [`crate::SolidError::Failed`] with [`IntersectFailure::NoIntersection`] when
/// the extrusions do not meet ([`views_do_not_meet`]); `Unsupported` for a
/// meeting curve with no B-spline form; those of the extrusions and of
/// [`intersect_surfaces_within`].
pub fn curves_from_views(
    k: &Kernel,
    a: &NurbCurve,
    a_dir: Vec3,
    b: &NurbCurve,
    b_dir: Vec3,
) -> Result<Vec<Curve>> {
    let finite = |v: Vec3| v.x.is_finite() && v.y.is_finite() && v.z.is_finite();
    if !finite(a_dir) || !finite(b_dir) {
        return Err(SolidError::invalid_input(OP, "a direction not finite"));
    }
    let (a_unit, b_unit) = (a_dir.unitize()?, b_dir.unitize()?);
    let sine = a_unit.cross(b_unit).length();
    if !(sine >= EFF_ZERO_RAD) {
        return Err(SolidError::invalid_input(OP, "the directions are parallel"));
    }
    let span = union(&a.bbox()?, &b.bbox()?).diagonal();
    if !(span.is_finite() && span > 0.0) {
        return Err(SolidError::invalid_input(
            OP,
            "the curves' box has no size or is not finite",
        ));
    }
    let reach = REACH_MARGIN * span / sine;
    if !reach.is_finite() {
        return Err(SolidError::invalid_input(
            OP,
            "the extrusions' reach is not finite",
        ));
    }
    let a_sweep = both_ways(a, a_unit, reach)?;
    let b_sweep = both_ways(b, b_unit, reach)?;
    let tol = approx_tol3d(k, USE_DEFAULT);
    let (curves, status) = intersect_surfaces_within(k, &a_sweep, &b_sweep, Some(tol));
    match status {
        Ok(()) => curves.iter().map(|c| spline(k, c)).collect(),
        // the extrusions do not meet: an empty search (rule 7), refused as this routine's
        Err(e)
            if curves.is_empty()
                && e.intersect_failure() == Some(&IntersectFailure::NoIntersection) =>
        {
            Err(SolidError::intersect(OP, IntersectFailure::NoIntersection))
        }
        Err(e) => Err(e),
    }
}

/// Whether `e` is [`curves_from_views`]'s refusal of two views that do not meet.
#[must_use]
pub fn views_do_not_meet(e: &SolidError) -> bool {
    e.operation() == OP && e.intersect_failure() == Some(&IntersectFailure::NoIntersection)
}

/// The smallest box holding both boxes.
fn union(a: &MinMaxBox, b: &MinMaxBox) -> MinMaxBox {
    MinMaxBox::new(
        a.xl.min(b.xl),
        a.xr.max(b.xr),
        a.yb.min(b.yb),
        a.yt.max(b.yt),
        a.zn.min(b.zn),
        a.zf.max(b.zf),
    )
}

/// `curve` extruded along the unit vector `unit` from `-reach` to `reach`: a copy moved back by
/// `reach`, swept forward by twice it ([`BSplineSurface::create_linear_sweep`]: linear in u, the
/// curve's parameter in v).
fn both_ways(curve: &NurbCurve, unit: Vec3, reach: f64) -> Result<Surface> {
    let mut start = curve.clone();
    start.translate(unit * -reach);
    let mut start = BSplineCurve::from_nurb(start, 3, false);
    Ok(Surface::from(BSplineSurface::create_linear_sweep(
        &mut start,
        unit * (2.0 * reach),
    )?))
}

/// The meeting curve `c` as a B-spline ([`b_spline_part`]: a traced curve is one already, a
/// line made of its two points).
fn spline(k: &Kernel, c: &Curve) -> Result<Curve> {
    let base = b_spline_part(k, c)?.ok_or(SolidError::Unsupported {
        operation: OP,
        reason: "a meeting curve with no B-spline form",
    })?;
    Ok(Curve::from(base.into_owned()))
}

#[cfg(test)]
#[path = "views_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
