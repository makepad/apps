//! Trims on rounds kept as their definitions, proved against their edges (#23151).
//!
//! Upstream: none (solidcore-native; the fork joins the two vertices of a cross section on
//! each round with `sm_CreateUVCurve`, and takes a mitre's trims from the rounds' traced
//! intersection).
//!
//! | Rust                 | Upstream |
//! |----------------------|----------|
//! | [`proved_trim_gap`]  | none     |
//! | [`held_in_domain`]   | none     |
//! | [`lifted_trim`]      | none     |
//!
//! An edge on a round is a curve in space and a trim, a curve in the round's parameters.
//! The round's face is cut where the trim runs, so the trim must map onto the edge: the
//! distance between the round at the trim and the edge, at one parameter, over the whole
//! edge, within the corner's tolerance. A check at sample points proves nothing of the
//! stretch between them (`docs/definitions-and-certificates.md` §4): the distance is
//! enclosed, by [`certified_lift`], which takes a surface that is its net. A round kept as
//! its definition S is not; its net B is proved within the definition's bound of S at
//! every parameter, so the distance is enclosed on B and the bound added.
//!
//! Deviations: none (no upstream counterpart). No recursion.

use crate::blend::blend_corner::patch::foot_on_surface;
use crate::curve::curve::Curve;
use crate::error::{Result, SolidError};
use crate::geom::extent1d::Extent1d;
use crate::geom::extent2d::Extent2d;
use crate::kernel::Kernel;
use crate::math::Point3;
use crate::nurbs::b_spline_curve::p2::ControlPointForm;
use crate::nurbs::b_spline_curve::BSplineCurve;
use crate::nurbs::crv_fit::p1::ParamMethod;
use crate::surface::surface::exact_pieces::certified_lift;
use crate::surface::surface::p4::NoObject;
use crate::surface::surface::p5::DropPointOptions;
use crate::surface::surface::{Surface, SurfaceKind};

const OP: &str = "blend::blend_corner::proved_trim::lifted_trim";

/// The most intervals a lifted trim is cut into.
const MOST: usize = 256;

/// A proved bound on how far the trim `uv` of `surface` stands from its edge `curve`: for
/// every `t` of `ivl`, the interval the two share, `surface(uv(t))` is within the returned distance of
/// `curve(t)`. Enclosed, with its rounding ([`certified_lift`]). A round kept as its
/// definition is read on its net, and the net's proved distance from the definition is
/// added (module docs). `None` where the distance is not proved within `tol`.
///
/// # Errors
///
/// Those of the enclosure other than its refusal (`Unsupported`: a distance not proved
/// within `tol`, or a curve kind it does not take), which is `None` here.
pub fn proved_trim_gap(
    k: &Kernel,
    surface: &Surface,
    uv: &Curve,
    curve: &Curve,
    ivl: Extent1d,
    tol: f64,
) -> Result<Option<f64>> {
    let (net, bound) = match surface.kind() {
        SurfaceKind::ProceduralBlend(blend) => {
            (Some(Surface::from(blend.net().copy())), blend.bound())
        }
        _ => (None, 0.0),
    };
    // the two roundings of the budget and of the sum
    let room = (tol - bound) * (1.0 - 4.0 * f64::EPSILON);
    if room.partial_cmp(&0.0) != Some(core::cmp::Ordering::Greater) {
        return Ok(None);
    }
    match certified_lift(k, net.as_ref().unwrap_or(surface), uv, curve, ivl, room) {
        Ok(gap) => Ok(Some((gap + bound) * (1.0 + 4.0 * f64::EPSILON))),
        Err(SolidError::Unsupported { .. }) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Holds the fitted trim `uv` inside `domain`: every control point outside is put on the
/// side it is past, and the curve, which has no weights, then lies in the box its control
/// points lie in. A trim that touches a side of the domain along the side has a fit
/// whose control points stand past it by the fit's error, and one that ends on a side by
/// its rounding. The trim is proved against its edge after this ([`proved_trim_gap`]), so
/// a move that takes it off the edge is not accepted.
///
/// # Errors
///
/// Those of reading and writing the control points.
pub fn held_in_domain(uv: &mut BSplineCurve, domain: &Extent2d) -> Result<()> {
    let (lo, hi) = (domain.min(), domain.max());
    let (points, _) = uv.control_polygon()?;
    for (index, point) in points.into_iter().enumerate() {
        let held = Point3::new(
            point.x.max(lo.x).min(hi.x),
            point.y.max(lo.y).min(hi.y),
            0.0,
        );
        if held != point {
            uv.set_control_point(ControlPointForm::NonRational, index, held, 1.0)?;
        }
    }
    Ok(())
}

/// The trim of the edge `curve` on the round `surface` it runs across: the curve through
/// the feet of the edge's points on the round, at the edge's own parameters, cut finer
/// until its distance from the edge is proved within `tol` ([`proved_trim_gap`]). `None`
/// where a point of the edge has no foot on the round or the distance is not proved at
/// [`MOST`] intervals. The trim is held in the round's domain ([`held_in_domain`]).
///
/// # Errors
///
/// Those of the evaluations, the drop, the fit and the enclosure; cancellation.
pub fn lifted_trim(
    k: &Kernel,
    surface: &Surface,
    curve: &Curve,
    tol: f64,
) -> Result<Option<Curve>> {
    let ivl = curve.natural_interval();
    let (t0, t1) = (ivl.min(), ivl.max());
    let domain = surface.natural_uv_domain_with_nurb(k)?;
    let from = curve.evaluate_point(k, t0)?;
    let dropped = surface.drop_point::<NoObject>(k, from, &domain, &DropPointOptions::default())?;
    if !dropped.success || dropped.gap > tol {
        return Ok(None);
    }
    let mut count = 8;
    loop {
        k.check_cancelled(OP)?;
        let mut params = Vec::new();
        let mut feet = Vec::new();
        let mut guess = dropped.result_uv;
        for ii in 0..=count {
            let t = if ii == count {
                t1
            } else {
                t0 + (t1 - t0) * (ii as f64 / count as f64)
            };
            let Some(foot) = foot_on_surface(k, surface, curve.evaluate_point(k, t)?, guess)?
            else {
                return Ok(None);
            };
            guess = foot;
            params.push(t);
            feet.push(Point3::new(foot.x, foot.y, 0.0));
        }
        let mut fitted = BSplineCurve::create_interpolating_curve_with_params(
            ParamMethod::ChordLength,
            2,
            3,
            &feet,
            &[],
            None,
            false,
            Some(&params),
        )?;
        held_in_domain(&mut fitted, &domain)?;
        let uv = Curve::from(fitted);
        if proved_trim_gap(k, surface, &uv, curve, ivl, tol)?.is_some() {
            return Ok(Some(uv));
        }
        if count >= MOST {
            return Ok(None);
        }
        count *= 2;
    }
}

#[cfg(test)]
#[path = "proved_trim_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
