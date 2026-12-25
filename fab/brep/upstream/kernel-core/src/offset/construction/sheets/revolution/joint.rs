//! (#28775) The turned net at a knot of its profile: the exact offset's one-sided derivatives
//! there made one geometric jet, and the control points that give the net those derivatives.
//!
//! The offset of a plane curve keeps the curve's geometric continuity: in the curve's arc
//! length `s` its offset runs at `ds_o = (1 - d k) ds` with curvature `k / (1 - d k)`, so where
//! the curvature `k` is `C^(n - 2)` in `s` the offset's is too (`G^n` stays `G^n` wherever the
//! offset is regular, `1 - d k > 0`). At a knot where the profile is `G^n` the turned net holds,
//! on each side, the offset's derivatives in the profile's parameter up to order `n`, both sides
//! rebuilt from one jet of the curve in its own arc length `sigma`: the unit tangent `T`, the
//! curvature `k` and its derivatives `k_sigma`, `k_sigma_sigma`, with each side's own speeds
//! `sigma', sigma'', ...`. With `N = J T` (`T` turned a quarter, positive) the arc-length
//! derivatives of the curve are
//!
//! - `G' = T`,
//! - `G'' = k N`,
//! - `G''' = k_s N - k^2 T`,
//! - `G'''' = (k_ss - k^3) N - 3 k k_s T`,
//!
//! and a side's derivatives in its parameter are those composed with `sigma(t)` (Faa di Bruno):
//!
//! - `O' = G' s1`,
//! - `O'' = G'' s1^2 + G' s2`,
//! - `O''' = G''' s1^3 + 3 G'' s1 s2 + G' s3`,
//! - `O'''' = G'''' s1^4 + 6 G''' s1^2 s2 + G'' (3 s2^2 + 4 s1 s3) + G' s4`.
//!
//! Their components along `T` and `N` give the jet back ([`decompose`]), each order from the
//! ones below it. The two sides' jets agree where the profile is `G^n` (to their rounding), and
//! the net takes their mean, one jet: it is `G^n` there exactly, not within the rounding of two
//! evaluations, and each side's derivatives are the exact offset's.
//!
//! The control points: at a knot of full multiplicity `q` (the net's degree) the derivatives on
//! one side are those of the control points beside it alone ([`held_before`], [`held_after`]):
//! the `r`-th derivative there is the last (first) control point of the `r`-th derivative's
//! B-spline, `D^r_j = (q - r + 1) (D^(r-1)_(j+1) - D^(r-1)_j) / (u_(j+q+1) - u_(j+r))`, solved
//! for the next control point out, order by order.

use crate::error::Result;
use crate::math::Vec3;

use super::super::{invalid, positive};

/// The highest order of geometric continuity the turned net carries at a knot of its profile.
/// G3: its fourth-order hold would take the base's fifth derivatives, past the NURBS evaluation's
/// [`crate::nurbs::math::MAX_DERIVATIVE`] (see [`super::profile_jets`], the one place that takes
/// them). Every other part of the construction is written to [`JET_ORDER`] and raised with it.
pub(in crate::offset::construction::sheets) const MAX_ORDER: usize = 3;

/// The highest order this module's jets are written to: G4.
const JET_ORDER: usize = 4;

const _: () = assert!(MAX_ORDER <= JET_ORDER);

/// `v` turned a quarter in the profile's plane (`z = 0`), positive.
fn quarter(v: Vec3) -> Vec3 {
    Vec3::new(-v.y, v.x, 0.0)
}

/// A curve's jet at a point in its own arc length: the unit tangent and the curvature with its
/// derivatives, `kappa[0] = k`, `kappa[1] = k_s`, `kappa[2] = k_ss` (those the order reaches).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Geometric {
    pub tangent: Vec3,
    pub kappa: [f64; JET_ORDER - 1],
}

/// One side's derivatives split into its geometric jet and its speeds `sigma^(1 ..= order)`
/// (`speeds[0] = sigma'`): `o[0]` the point, `o[r]` the `r`-th derivative, `order = o.len() - 1`
/// at most [`JET_ORDER`]. `None` where the speed vanishes or a number is not finite.
pub(super) fn decompose(o: &[Vec3]) -> Option<(Geometric, [f64; JET_ORDER])> {
    let order = o.len().checked_sub(1)?;
    if order == 0 || order > JET_ORDER {
        return None;
    }
    let s1 = o.get(1)?.length();
    if !(s1 > 0.0 && s1.is_finite()) {
        return None;
    }
    let t = *o.get(1)? * (1.0 / s1);
    let n = quarter(t);
    let mut kappa = [0.0; JET_ORDER - 1];
    let mut speeds = [0.0; JET_ORDER];
    speeds[0] = s1;
    if let Some(&o2) = o.get(2) {
        let s2 = o2.dot(t);
        let k = o2.dot(n) / (s1 * s1);
        speeds[1] = s2;
        kappa[0] = k;
        if let Some(&o3) = o.get(3) {
            let s3 = o3.dot(t) + k * k * s1 * s1 * s1;
            let ks = (o3.dot(n) - 3.0 * k * s1 * s2) / (s1 * s1 * s1);
            speeds[2] = s3;
            kappa[1] = ks;
            if let Some(&o4) = o.get(4) {
                let s1sq = s1 * s1;
                speeds[3] = o4.dot(t) + 3.0 * k * ks * s1sq * s1sq + 6.0 * k * k * s1sq * s2;
                kappa[2] = (o4.dot(n) - 6.0 * ks * s1sq * s2 - k * (3.0 * s2 * s2 + 4.0 * s1 * s3))
                    / (s1sq * s1sq)
                    + k * k * k;
            }
        }
    }
    let finite =
        t.x.is_finite() && t.y.is_finite() && kappa.iter().chain(&speeds).all(|x| x.is_finite());
    finite.then_some((Geometric { tangent: t, kappa }, speeds))
}

/// The derivatives `0 ..= order` of a side running along the jet `g` from `point` at the speeds
/// `speeds` (the inverse of [`decompose`]).
pub(super) fn recompose(
    point: Vec3,
    g: &Geometric,
    speeds: &[f64; JET_ORDER],
    order: usize,
) -> Vec<Vec3> {
    let t = g.tangent;
    let n = quarter(t);
    let [k, ks, kss] = g.kappa;
    let [s1, s2, s3, s4] = *speeds;
    // the curve's derivatives in its arc length
    let g2 = n * k;
    let g3 = n * ks - t * (k * k);
    let g4 = n * (kss - k * k * k) - t * (3.0 * k * ks);
    let all = [
        point,
        t * s1,
        g2 * (s1 * s1) + t * s2,
        g3 * (s1 * s1 * s1) + g2 * (3.0 * s1 * s2) + t * s3,
        g4 * (s1 * s1 * s1 * s1)
            + g3 * (6.0 * s1 * s1 * s2)
            + g2 * (3.0 * s2 * s2 + 4.0 * s1 * s3)
            + t * s4,
    ];
    all.into_iter().take(order + 1).collect()
}

/// The two sides' derivatives up to `order` at one knot (`before`, `after`: each the point and
/// its derivatives in the profile's parameter), rebuilt on one jet: the mean of the two points,
/// the unit tangent along the sum of the two, the mean of each curvature derivative; each side
/// keeps its own speeds. The net that takes them is `G^order` there exactly.
///
/// # Errors
///
/// Invalid where a side has no regular jet ([`decompose`]) or the two sides turn back on each
/// other (no common tangent: not a joint of this construction).
pub(super) fn one_jet(before: &[Vec3], after: &[Vec3], order: usize) -> Result<[Vec<Vec3>; 2]> {
    let take = |o: &[Vec3]| {
        o.get(..=order)
            .map(<[Vec3]>::to_vec)
            .ok_or_else(|| invalid("a joint's derivatives"))
    };
    let (before, after) = (take(before)?, take(after)?);
    let (Some((gb, sb)), Some((ga, sa))) = (decompose(&before), decompose(&after)) else {
        return Err(invalid("a profile joint's offset has no regular jet"));
    };
    let sum = gb.tangent + ga.tangent;
    let len = sum.length();
    if !(len > 0.0 && len.is_finite()) || gb.tangent.dot(ga.tangent) <= 0.0 {
        return Err(invalid("a profile joint's offset turns back"));
    }
    let mut kappa = [0.0; JET_ORDER - 1];
    for (slot, (a, b)) in kappa.iter_mut().zip(gb.kappa.iter().zip(&ga.kappa)) {
        *slot = 0.5 * (a + b);
    }
    let g = Geometric {
        tangent: sum * (1.0 / len),
        kappa,
    };
    let (pb, pa) = (
        *before.first().ok_or_else(|| invalid("a joint's point"))?,
        *after.first().ok_or_else(|| invalid("a joint's point"))?,
    );
    let point = (pb + pa) * 0.5;
    Ok([
        recompose(point, &g, &sb, order),
        recompose(point, &g, &sa, order),
    ])
}

/// The control points `P_(i - r)`, `r = 0 ..= order` (in that order), of the degree-`q`
/// B-spline on the knots `u` whose derivatives on the span ending at `u[first]` are `o` there
/// (`o[r]` the `r`-th), `u[first .. first + q]` that knot `q` times and `i = first - 1`: the
/// inverse of the derivative control points' recursion, one point further out per order.
///
/// # Errors
///
/// Invalid where the knots do not hold that knot `q` times after a span, or a span the
/// recursion divides by is empty.
pub(super) fn held_before(u: &[f64], q: usize, first: usize, o: &[Vec3]) -> Result<Vec<Vec3>> {
    let order = o
        .len()
        .checked_sub(1)
        .ok_or_else(|| invalid("a joint's derivatives"))?;
    let i = first
        .checked_sub(1)
        .ok_or_else(|| invalid("a joint at the start"))?;
    let at = |j: usize| u.get(j).copied().ok_or_else(|| invalid("a joint's knots"));
    let t = at(first)?;
    if (first..first + q).any(|j| u.get(j) != Some(&t)) || at(i)? >= t || order >= q || order > i {
        return Err(invalid(
            "a profile joint is not a knot of full multiplicity",
        ));
    }
    // d[r][s]: the s-th derivative control point D^s_(i - r), s = 0 ..= r
    let mut d: Vec<Vec<Vec3>> = vec![vec![*o
        .first()
        .ok_or_else(|| invalid("a joint's point"))?]];
    for r in 1..=order {
        let j = i - r;
        // the row from its last point `D^r` down to `D^0`: each from the one after it
        let mut next = *o.get(r).ok_or_else(|| invalid("a joint's derivatives"))?;
        let mut row = vec![next];
        for s in (0..r).rev() {
            let span = at(j + q + 1)? - at(j + s + 1)?;
            if !positive(span) {
                return Err(invalid("a joint's empty span"));
            }
            #[allow(clippy::cast_precision_loss)] // a degree
            let factor = span / (q - s) as f64;
            let inner = *d
                .get(r - 1)
                .and_then(|p| p.get(s))
                .ok_or_else(|| invalid("a joint's recursion"))?;
            next = inner - next * factor;
            row.push(next);
        }
        row.reverse();
        d.push(row);
    }
    d.into_iter()
        .map(|row| {
            row.first()
                .copied()
                .ok_or_else(|| invalid("a joint's recursion"))
        })
        .collect()
}

/// [`held_before`] on the span starting at the knot: the control points `P_(i + r)`,
/// `r = 0 ..= order`, `i = first - 1`, whose derivatives there are `o`. The knots reflected
/// (`u -> -u`, the points and the derivatives' signs with them) make it the span ending there.
///
/// # Errors
///
/// Those of [`held_before`].
pub(super) fn held_after(u: &[f64], q: usize, first: usize, o: &[Vec3]) -> Result<Vec<Vec3>> {
    let last = u
        .len()
        .checked_sub(1)
        .ok_or_else(|| invalid("a joint's knots"))?;
    let reflected: Vec<f64> = u.iter().rev().map(|&x| -x).collect();
    // the run u[first .. first + q] is reflected[last + 1 - first - q ..]
    let first_r = (last + 1)
        .checked_sub(first + q)
        .ok_or_else(|| invalid("a joint's knots"))?;
    let o_r: Vec<Vec3> = o
        .iter()
        .enumerate()
        .map(|(r, &x)| if r % 2 == 0 { x } else { -x })
        .collect();
    held_before(&reflected, q, first_r, &o_r)
}

#[cfg(test)]
#[path = "joint_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
