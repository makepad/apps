//! A developed patch of a certified-flat surface: the bounds of the neutral surface over a parameter box.
//!
//! The neutral surface is the flat's B-spline offset by `depth` along its normal. Over a box it
//! has a proved stretch (`|D w| <= stretch |w|`), shrink (`|D w| >= shrink |w|`) and bend (normal
//! curvature at most `bend`), from the first form's eigenvalues and the shape operator's (do
//! Carmo §3-2, §3-3). The box's cells are the flat's certified cells only.
//!
//! Upstream: none (not in SMLib).
//!
//! References: M. P. do Carmo, *Differential Geometry of Curves and Surfaces* (1976), §3-2, §3-3
//! (the shape operator, Weingarten's equations); H. Pottmann and J. Wallner, *Computational Line
//! Geometry* (2001), §6.1 (parallel surfaces); R. E. Moore, *Interval Analysis* (1966), for the
//! enclosures.
//!
//! | Rust                  | Upstream |
//! |-----------------------|----------|
//! | [`Patch`]             | (none)   |
//! | [`Unproved`]          | (none)   |
//! | [`patch`]             | (none)   |
//! | [`tangents`]          | (none)   |
//!
//! Refusals: a box that is not proved (`Unproved`) is returned as `Ok(Err(_))`; the reading
//! errors of the flat's B-spline are returned as they are.
//!
//! Deviations: no upstream counterpart. No recursion. The knot spans a box needs are the
//! flat's knot spans of its B-spline, at most the knot count of each direction.

#![allow(clippy::neg_cmp_op_on_partial_ord)]

use crate::blend::fillet_section::certificate::nurbs_partials_over_piece;
use crate::blend::fillet_section::interval::Ivl;
use crate::blend::fillet_section::series::V3;
use crate::develop::edge::{cross, dot, vdiv};
use crate::develop::flat::Flat;
use crate::math::Vec3;
use crate::Result;

/// Bounds over a parameter box of the neutral surface `S + depth n` and its parameters:
/// `|D(w)| <= stretch |w|` and `|D(w)| >= shrink |w|` for its differential `D`, and no normal
/// curvature above `bend`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Patch {
    /// The largest stretch of the differential over the box.
    pub stretch: f64,
    /// The least shrink of the differential over the box.
    pub shrink: f64,
    /// The largest magnitude of the normal curvature over the box.
    pub bend: f64,
}

/// Why a box has no bounds: the normal is not proved non-zero, the depth is not proved short of
/// the centres of curvature, or the box is not inside the certified cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unproved {
    /// The normal `S_u x S_v` is not proved non-zero.
    Singular,
    /// The depth is not proved short of a centre of curvature.
    Focal,
    /// The box is not inside the certified cells (or not inside the knots).
    Off,
}

/// The neutral surface's partials and the unit normal at a point, in doubles (a solver's step, no proof).
pub(crate) struct Tangents {
    /// The neutral surface's `d/du`.
    pub du: Vec3,
    /// The neutral surface's `d/dv`.
    pub dv: Vec3,
    /// The unit normal (read by the tests of the Weingarten step).
    #[cfg(test)]
    pub normal: Vec3,
}

/// One knot span of a direction with the part of a box in it.
type Part = (usize, [f64; 2]);

/// The knot spans of one direction a box needs, each with the part of the box in it, as
/// alternatives: one, the spans the box overlaps inside; or, for a box that is a single knot,
/// each span that knot bounds on its own (either closed span holds it), the lowest first. A span
/// the box only touches at its end is not needed. `None` for a box not inside the knots.
fn parts_of(knots: &[f64], p: usize, n: usize, b: Ivl) -> Option<Vec<Vec<Part>>> {
    let (Some(&first), Some(&last)) = (knots.get(p), knots.get(n)) else {
        return None;
    };
    let (lo, hi) = (b.lo, b.hi);
    if !(first <= lo && lo <= hi && hi <= last) {
        return None;
    }
    let span = |k: usize| match (knots.get(k), knots.get(k + 1)) {
        (Some(&a), Some(&c)) if a < c => Some((k, [a.max(lo), c.min(hi)], a, c)),
        _ => None,
    };
    let inside: Vec<Part> = (p..n)
        .filter_map(span)
        .filter(|&(_, _, a, c)| a < hi && lo < c)
        .map(|(k, part, _, _)| (k, part))
        .collect();
    if !inside.is_empty() {
        return Some(vec![inside]);
    }
    let bounded: Vec<Vec<Part>> = (p..n)
        .filter_map(span)
        .filter(|&(_, _, a, c)| a <= lo && hi <= c)
        .map(|(k, part, _, _)| vec![(k, part)])
        .collect();
    (!bounded.is_empty()).then_some(bounded)
}

/// The parts of the box `bx` in each direction whose cells are all certified: the first such
/// choice among [`parts_of`]'s alternatives; `None` when no choice is.
fn certified_parts(flat: &Flat, bx: [Ivl; 2]) -> Option<(Vec<Part>, Vec<Part>)> {
    let cn = flat.nurbs();
    let us = parts_of(&cn.u, cn.p, cn.nu, bx[0])?;
    let vs = parts_of(&cn.v, cn.q, cn.nv, bx[1])?;
    us.iter()
        .flat_map(|u| vs.iter().map(move |v| (u, v)))
        .find(|(u, v)| {
            u.iter()
                .all(|&(ku, _)| v.iter().all(|&(kv, _)| flat.covers([ku, kv])))
        })
        .map(|(u, v)| (u.clone(), v.clone()))
}

/// The bounds of one cell's piece from its partials of order 2.
fn cell_patch(
    pd: &crate::blend::fillet_section::station::Partials<Ivl>,
    depth: f64,
) -> core::result::Result<Patch, Unproved> {
    let su = pd.at(1, 0);
    let sv = pd.at(0, 1);
    let (suu, suv, svv) = (pd.at(2, 0), pd.at(1, 1), pd.at(0, 2));
    let e = dot(su, su);
    let f = dot(su, sv);
    let g = dot(sv, sv);
    let nv = cross(su, sv);
    let w2 = dot(nv, nv);
    if !(w2.lo > 0.0) {
        return Err(Unproved::Singular);
    }
    let nh = vdiv(nv, w2.sqrt());
    let l = dot(suu, nh);
    let m = dot(suv, nh);
    let n = dot(svv, nh);
    let two = Ivl::from(2.0);
    let kappa = (e * n - two * f * m + g * l) / w2;
    let focus = Ivl::from(1.0) - Ivl::from(depth) * kappa;
    if !(focus.lo > 0.0) {
        return Err(Unproved::Focal);
    }
    let diff = e - g;
    let lmax = (e + g + (diff * diff + Ivl::from(4.0) * f * f).sqrt()) / two;
    let lmin = w2 / lmax;
    let stretch = (lmax.sqrt() * Ivl::from(focus.hi.max(1.0))).hi;
    let shrink = (lmin.sqrt() * Ivl::from(focus.lo.min(1.0))).lo;
    let bend = (kappa / focus).mag();
    if !(stretch.is_finite() && bend.is_finite() && shrink.is_finite() && shrink > 0.0) {
        return Err(Unproved::Singular);
    }
    Ok(Patch {
        stretch,
        shrink,
        bend,
    })
}

/// The bounds of the neutral surface of `flat` at `depth` over the parameter box `bx`, taken over
/// the cells the box needs ([`parts_of`]); a box not inside the knots, or needing a cell that is
/// not certified, is `Off`.
///
/// # Errors
///
/// The B-spline reading errors of the certificate; `Ok(Err(_))` names an unproved box.
pub(crate) fn patch(
    flat: &Flat,
    depth: f64,
    bx: [Ivl; 2],
) -> Result<core::result::Result<Patch, Unproved>> {
    let cn = flat.nurbs();
    let Some((us, vs)) = certified_parts(flat, bx) else {
        return Ok(Err(Unproved::Off));
    };
    let mut acc: Option<Patch> = None;
    for &(ku, [ua, ub]) in &us {
        for &(kv, [va, vb]) in &vs {
            let pd = nurbs_partials_over_piece(cn, ku, kv, ua, ub, va, vb, 2)?;
            let cell = match cell_patch(&pd, depth) {
                Ok(p) => p,
                Err(why) => return Ok(Err(why)),
            };
            acc = Some(match acc {
                None => cell,
                Some(a) => Patch {
                    stretch: a.stretch.max(cell.stretch),
                    shrink: a.shrink.min(cell.shrink),
                    bend: a.bend.max(cell.bend),
                },
            });
        }
    }
    Ok(acc.ok_or(Unproved::Off))
}

/// The neutral surface's `d/du`, `d/dv` and unit normal at `uv`, in doubles, from the first
/// touched cell (the middles of the enclosures; no proof).
pub(crate) fn tangents(
    flat: &Flat,
    depth: f64,
    uv: [f64; 2],
) -> Result<core::result::Result<Tangents, Unproved>> {
    let cn = flat.nurbs();
    let Some((us, vs)) = certified_parts(flat, [Ivl::from(uv[0]), Ivl::from(uv[1])]) else {
        return Ok(Err(Unproved::Off));
    };
    let (Some(&(ku, [ua, ub])), Some(&(kv, [va, vb]))) = (us.first(), vs.first()) else {
        return Ok(Err(Unproved::Off));
    };
    let pd = nurbs_partials_over_piece(cn, ku, kv, ua, ub, va, vb, 2)?;
    let (su_i, sv_i) = (pd.at(1, 0), pd.at(0, 1));
    let nv = cross(su_i, sv_i);
    let w2 = dot(nv, nv);
    if !(w2.lo > 0.0) {
        return Ok(Err(Unproved::Singular));
    }
    let nh = vdiv(nv, w2.sqrt());
    let mid = |v: V3<Ivl>| Vec3 {
        x: v.x.mid(),
        y: v.y.mid(),
        z: v.z.mid(),
    };
    let (su, sv) = (mid(su_i), mid(sv_i));
    let (suu, suv, svv) = (mid(pd.at(2, 0)), mid(pd.at(1, 1)), mid(pd.at(0, 2)));
    let normal = mid(nh);
    let e = su.dot(su);
    let f = su.dot(sv);
    let g = sv.dot(sv);
    let l = suu.dot(normal);
    let m = suv.dot(normal);
    let n = svv.dot(normal);
    let d = e * g - f * f;
    if !(d > 0.0) {
        return Ok(Err(Unproved::Singular));
    }
    let nu = comb((f * m - g * l) / d, su, (f * l - e * m) / d, sv);
    let nvec = comb((f * n - g * m) / d, su, (f * m - e * n) / d, sv);
    Ok(Ok(Tangents {
        du: comb(1.0, su, depth, nu),
        dv: comb(1.0, sv, depth, nvec),
        #[cfg(test)]
        normal,
    }))
}

/// `a p + b q`, componentwise.
fn comb(a: f64, p: Vec3, b: f64, q: Vec3) -> Vec3 {
    Vec3 {
        x: a * p.x + b * q.x,
        y: a * p.y + b * q.y,
        z: a * p.z + b * q.z,
    }
}

#[cfg(test)]
#[path = "patch_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
