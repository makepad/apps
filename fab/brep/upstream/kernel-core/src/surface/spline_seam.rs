//! (not upstream) A closed B-spline surface's seam moved to another of its u isolines: the
//! same point set, its parameter starting at that isoline and running once round.
//!
//! Upstream: none (SolidCraft #19691). A seam is the surface's parameterisation, not a
//! feature of the body (#2864); [`crate::surface::step_seam::seam_into_widest_gap`] turns the
//! analytic closed kinds about their axes, and this does the same for a B-spline surface closed
//! in u, for [`crate::topology::brep::seam_turn::turn_seam`].
//!
//! | Rust                 | What                                                     |
//! |----------------------|----------------------------------------------------------|
//! | [`spline_seam_at`]   | the surface with its seam on the isoline at `u`: a B-spline net's, an extrusion's generator's |
//!
//! **The construction** (Piegl and Tiller, *The NURBS Book*, 2nd ed., §5.2 knot insertion,
//! §5.3 splitting): the net is split at `u` by knot insertion to the degree's multiplicity
//! ([`split_srf`]), giving the part over `[u0, u]` and the part over `[u, u1]`, and the two are
//! joined the other way round, the part over `[u, u1]` first, along the old seam. The old seam's
//! two boundary rows are one row there (the surface is closed: they agree within `tol`), so the
//! joined net is the same surface on `[u, u1]` and the old one shifted by the period on
//! `[u1, u1 + u - u0]`; the new seam's two rows are the one row knot insertion made at `u`,
//! taken as computed by both parts, so the surface is closed there exactly. The joint knot keeps
//! the degree's multiplicity: the old seam becomes an inner isoline of the surface, as smooth as
//! the seam was. Knot insertion is a sequence of convex combinations of the control points, so
//! the moved surface is the input's to the rounding of those combinations.
//!
//! **What it takes.** A B-spline surface ([`SurfaceKind::BSpline`]), or the
//! extrusion of a B-spline generator along v ([`SurfaceKind::SurfOfExtrusion`]: the
//! generator is moved the same way, as a net of one point per row, and the extrusion is made
//! again on it over its domain shifted with it), whose u knots are clamped at both ends, closed in u (its first and last rows within `tol`), G1 across its
//! seam: its two seam rows one row, weights included, and each leg from the seam on one side
//! along the other side's by one positive factor, `w1 / w0 (P1 - P0) = lambda wn-1 / wn
//! (Pn - Pn-1)` within `tol` for every column (the end derivatives of a rational curve are
//! `p / h` times those: the u derivatives on the two sides then point the same way along the
//! whole seam). A seam that is
//! only C0 is a crease, not a parameterisation: it is not moved. `None` for every other surface.
//!
//! Deviations: not a port. No recursion.

use crate::curve::curve::{Curve, CurveKind};
use crate::error::{Result, SolidError};
use crate::geom::extent1d::Extent1d;
use crate::kernel::Kernel;
use crate::math::EFF_ZERO;
use crate::nurbs::b_spline_curve::BSplineCurve;
use crate::nurbs::b_spline_surface::BSplineSurface;
use crate::nurbs::crv_basic::Curve as Nurb1;
use crate::nurbs::math::{CPoint, NOW};
use crate::nurbs::nurbs_srf::split_srf;
use crate::nurbs::srf_basic::{Direction, Surface as Nurb};
use crate::surface::surf_of_extrusion::SurfOfExtrusion;
use crate::surface::surface::{Surface, SurfaceKind};

const OP: &str = "surface::spline_seam::spline_seam_at";

/// `surface` with its seam on the u isoline at `u`, inside its u domain: see the module docs.
/// `tol` is the distance within which the old seam's rows agree, and within which the rows next
/// to it are parallel (so G1). `None`, and nothing made, for a surface the construction does not
/// take: another kind, u knots not clamped, a net not closed or not G1 in u
/// within `tol`, or `u` not strictly inside the domain.
///
/// # Errors
/// [`SolidError::InvalidInput`] for a `u` or `tol` that is not finite or a negative `tol`;
/// those of the split and of the extrusion's construction.
pub fn spline_seam_at(k: &Kernel, surface: &Surface, u: f64, tol: f64) -> Result<Option<Surface>> {
    if !(u.is_finite() && tol.is_finite() && tol >= 0.0) {
        return Err(SolidError::invalid_input(OP, "u or tolerance not finite"));
    }
    match surface.kind() {
        SurfaceKind::BSpline(bs) => {
            let Some(net) = bs.gw_nurb() else {
                return Ok(None);
            };
            Ok(net_seam_at(net, u, tol)?.map(|turned| {
                Surface::new(SurfaceKind::BSpline(BSplineSurface::from_nurb(
                    turned, false,
                )))
            }))
        }
        // the generator's seam moved, the extrusion made again on it over the shifted domain
        SurfaceKind::SurfOfExtrusion(e) if !e.swap_uv => {
            let Some(CurveKind::BSpline(generator)) = e.gen_curve.as_ref().map(Curve::kind) else {
                return Ok(None);
            };
            let Some(nurb) = generator.nurb.as_ref() else {
                return Ok(None);
            };
            let p = nurb.degree();
            let rows: Vec<Vec<CPoint>> = nurb.cpts().iter().map(|&c| vec![c]).collect();
            let split = |at: f64| {
                let (low, high) = nurb.split(at)?;
                let rows = |c: &Nurb1| c.cpts().iter().map(|&q| vec![q]).collect::<Vec<_>>();
                Ok((
                    rows(&low),
                    low.knots().to_vec(),
                    rows(&high),
                    high.knots().to_vec(),
                ))
            };
            let Some((rows, knots)) = moved(&rows, nurb.knots(), p, u, tol, split)? else {
                return Ok(None);
            };
            let (Some(&start), Some(&end)) = (knots.first(), knots.last()) else {
                return Ok(None);
            };
            let points: Vec<CPoint> = rows
                .into_iter()
                .filter_map(|r| r.first().copied())
                .collect();
            let turned = Curve::from(BSplineCurve::from_nurb(
                Nurb1::new(points, p, knots)?,
                generator.dim,
                false,
            ));
            let mut domain = e.anal_uv_domain;
            domain.set_u_interval(&Extent1d::from_min_max(start, end));
            let mut x = SurfOfExtrusion::new(k, turned, e.origin, e.extrusion_vec, domain, false)?;
            x.make_nurb(k)?;
            Ok(Some(Surface::new(SurfaceKind::SurfOfExtrusion(Box::new(
                x,
            )))))
        }
        _ => Ok(None),
    }
}

/// `net` with its u seam at `u` ([`moved`] on its rows).
fn net_seam_at(net: &Nurb, u: f64, tol: f64) -> Result<Option<Nurb>> {
    let rows: Vec<Vec<CPoint>> = net.rows().map(<[CPoint]>::to_vec).collect();
    let knots = net.u_knots().get(..=net.r()).unwrap_or_default();
    let split = |at: f64| {
        let (low, high) = split_srf(net, at, Direction::U)?;
        let rows = |s: &Nurb| s.rows().map(<[CPoint]>::to_vec).collect::<Vec<_>>();
        let knots = |s: &Nurb| s.u_knots().get(..=s.r()).unwrap_or_default().to_vec();
        Ok((rows(&low), knots(&low), rows(&high), knots(&high)))
    };
    let Some((rows, knots)) = moved(&rows, knots, net.p(), u, tol, split)? else {
        return Ok(None);
    };
    let v = net.v_knots().get(..=net.s()).unwrap_or_default().to_vec();
    let turned = Nurb::new(rows, net.p(), net.q(), knots, v)?;
    turned.is_valid()?;
    Ok(Some(turned))
}

/// The parts over `[u0, u]` and `[u, u1]`, rows and knots each.
type Parts = (Vec<Vec<CPoint>>, Vec<f64>, Vec<Vec<CPoint>>, Vec<f64>);

/// Rows and u knots.
type Net = (Vec<Vec<CPoint>>, Vec<f64>);

/// The rows (one per u control point, each across) and u `knots` of degree `p` with their seam
/// moved to `u`: `split` cuts them at `u` into the parts over `[u0, u]` and `[u, u1]`, joined
/// the other way round on the old seam's row (the high part's last; the low part's first, within
/// `tol` of it, dropped), the low part's knots shifted by the period, the joint knot of
/// multiplicity `p`. `None` where the knots are not clamped, `u` is not strictly inside, or the
/// rows are not closed and G1 ([`closed_g1`]).
fn moved(
    rows: &[Vec<CPoint>],
    knots: &[f64],
    p: usize,
    u: f64,
    tol: f64,
    split: impl Fn(f64) -> Result<Parts>,
) -> Result<Option<Net>> {
    let (Some(&u0), Some(&u1)) = (knots.first(), knots.last()) else {
        return Ok(None);
    };
    // clamped at both ends: the first and last p + 1 knots equal
    let clamped = knots.get(..=p).is_some_and(|k| k.iter().all(|&x| x == u0))
        && (knots.len().saturating_sub(1))
            .checked_sub(p)
            .and_then(|from| knots.get(from..))
            .is_some_and(|k| k.iter().all(|&x| x == u1));
    if !(clamped && u0 < u && u < u1 && closed_g1(rows, tol)) {
        return Ok(None);
    }
    let (low, low_knots, high, high_knots) = split(u)?;
    let mut joined = high;
    joined.extend(low.into_iter().skip(1));
    let period = u1 - u0;
    let mut knots = high_knots
        .get(..high_knots.len().saturating_sub(1))
        .unwrap_or_default()
        .to_vec();
    knots.extend(low_knots.iter().skip(p + 1).map(|&x| x + period));
    Ok(Some((joined, knots)))
}

/// Whether the rows are closed within `tol` and G1 across their seam: every
/// column's first and last points within `tol`, and one positive factor `lambda` with
/// `w1 / w0 (P1 - P0)` within `tol` of `lambda wn-1 / wn (Pn - Pn-1)` in every column.
fn closed_g1(rows: &[Vec<CPoint>], tol: f64) -> bool {
    let n = rows.len();
    let (Some(first), Some(second), Some(before_last), Some(last)) = (
        rows.first(),
        rows.get(1),
        n.checked_sub(2).and_then(|i| rows.get(i)),
        rows.last(),
    ) else {
        return false;
    };
    if n < 3 {
        return false;
    }
    // a point's weight, 1 where the net is not rational
    let weight = |c: &CPoint| if c.w == NOW { 1.0 } else { c.w };
    let mut legs = Vec::new();
    for (((a, b), c), d) in first.iter().zip(second).zip(before_last).zip(last) {
        // the seam's two rows one row, weights included, so the parts join on it
        let (wa, wd) = (weight(a), weight(d));
        if wa.is_nan() || wa <= 0.0 || (wa - wd).abs() > EFF_ZERO * wa {
            return false;
        }
        // the end derivatives' directions: w1 / w0 (P1 - P0) and w(n-1) / wn (Pn - P(n-1))
        let (ra, rd) = (weight(b) / wa, weight(c) / wd);
        let (a, b, c, d) = (a.to_euclid(), b.to_euclid(), c.to_euclid(), d.to_euclid());
        if (a - d).length() > tol {
            return false;
        }
        legs.push(((b - a) * ra, (d - c) * rd));
    }
    // lambda from the longest leg before the seam
    let Some(&(start, end)) = legs
        .iter()
        .max_by(|x, y| x.1.length().total_cmp(&y.1.length()))
    else {
        return false;
    };
    let along = end.length();
    if along.is_nan() || along <= tol {
        return false;
    }
    let lambda = start.dot(end) / (along * along);
    lambda > 0.0 && legs.iter().all(|&(s, e)| (s - e * lambda).length() <= tol)
}

#[cfg(test)]
#[path = "spline_seam_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
