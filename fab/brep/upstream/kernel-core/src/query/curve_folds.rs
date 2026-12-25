//! Where a curve, seen along a direction, turns back on itself (not upstream): the parameters
//! where a curve projected along that direction onto a surface crosses the surface's outline.
//!
//! | Rust            | Upstream |
//! |-----------------|----------|
//! | [`folds_along`] | (none)   |
//!
//! A spline's turns are isolated on Bernstein coefficients with
//! [`super::tangent_edge::bernstein_roots`], which is why this is a query and not part of
//! [`crate::eval`]: the evaluator sits below the B-rep queries. No recursion.

#![allow(clippy::neg_cmp_op_on_partial_ord)] // NaN-refusing tests

use super::tangent_edge::{bernstein_roots, MAX_DEPTH, MAX_SUBDIVISIONS};
use crate::eval::spline::EvalCurve;
use crate::eval::vec::VecExt;
use crate::eval::CurveEval;
use crate::math::det;
use crate::math::Vec3;

/// How small, against the speed, the part of the derivative across the direction is at a turn
/// of [`folds_along`].
const FOLD_TOL: f64 = 1e-6;
/// How small, against the size of the products it is computed from, a Bernstein coefficient of
/// one part across is for that part to be taken as none on a piece: rounding, many times over.
/// The size is the part's own, never another part's, so a part across that is small beside the
/// part along the direction (a curve that turns while it runs almost along it) keeps its roots.
const ROUNDING: f64 = 1e-12;
/// The most half turns of a conic's parameter [`folds_along`] looks through.
const FOLD_HALF_TURNS: f64 = 64.0;

/// The parameters inside `[a, b]` where `curve`, seen along `direction`, turns back on itself:
/// where the part of its derivative square to `direction` passes through zero and reverses. A
/// curve projected along `direction` onto a surface does this where it crosses the surface's
/// outline seen that way (a line across a cylinder, at the cylinder's sides): between two of
/// them the curve lies on one side of the surface, the near or the far.
///
/// Each of two directions square to `direction` and to each other gives a part of the
/// derivative across. A turn reverses the whole part across, so one of the two changes sign
/// there. A conic's part is `A sin t + B cos t`, zero at `atan2(-B, A) + kπ`. A spline's is
/// found on each knot span's Bézier piece: the numerator `A'W - AW'` of the part's derivative
/// (`A` the homogeneous part, `W` the weight) in Bernstein form, its sign changes isolated by
/// subdivision ([`bernstein_roots`]). Neither is sampled, so two turns as close as rounding
/// allows are both found. A root is a turn when the whole part across vanishes there (within
/// 1e-6 of the speed), so a bend that does not run along `direction` is none. A line's
/// derivative is fixed and a polyline's fixed on each segment: no turn. Ascending; empty for an
/// interval or a direction that is not finite and nonzero, or a traced intersection (its
/// tangent is not held). `None` when a spline's roots could not all be isolated (a part across
/// that touches zero without crossing, or roots closer than the subdivision resolves), when a
/// conic's interval spans more than 64 half turns, or a piece has no Bézier form: the turns are
/// then not known.
pub fn folds_along(curve: &CurveEval, [a, b]: [f64; 2], direction: Vec3) -> Option<Vec<f64>> {
    let Some(d) = direction.normalized() else {
        return Some(Vec::new());
    };
    if !(a.is_finite() && b.is_finite() && a < b) {
        return Some(Vec::new());
    }
    // Two unit directions square to `d` and to each other: `d` crossed with the world axis it
    // is least along, then `d` crossed with that.
    let least = if d.x.abs() <= d.y.abs() && d.x.abs() <= d.z.abs() {
        Vec3::new(1.0, 0.0, 0.0)
    } else if d.y.abs() <= d.z.abs() {
        Vec3::new(0.0, 1.0, 0.0)
    } else {
        Vec3::new(0.0, 0.0, 1.0)
    };
    let u = d.cross(least).normalized()?;
    let v = d.cross(u);
    let mut roots = Vec::new();
    match curve {
        CurveEval::Line { .. } | CurveEval::Polyline(_) | CurveEval::Intersection(_) => {
            return Some(Vec::new());
        }
        CurveEval::Conic { axes, radii } => {
            if (b - a) / std::f64::consts::PI > FOLD_HALF_TURNS {
                return None;
            }
            for e in [u, v] {
                // The part along `e`: -rx (x·e) sin t + ry (y·e) cos t.
                let (sin, cos) = (-radii[0] * axes.x.dot(e), radii[1] * axes.y.dot(e));
                if sin == 0.0 && cos == 0.0 {
                    continue;
                }
                let first = det::atan2(-cos, sin);
                let pi = std::f64::consts::PI;
                let mut t = first + pi * ((a - first) / pi).floor();
                while t < b {
                    roots.push(t);
                    t += pi;
                }
            }
        }
        CurveEval::Spline(spline) => spline_turn_roots(spline, [a, b], [u, v], &mut roots)?,
    }
    // The part of the derivative square to `d`, and the speed.
    let across = |t: f64| -> Option<(Vec3, f64)> {
        let (_, w) = curve.derivs(t)?;
        Some((w - d * w.dot(d), w.len()))
    };
    let mut out: Vec<f64> = roots
        .into_iter()
        .filter(|t| *t > a && *t < b)
        .filter(|t| across(*t).is_some_and(|(side, speed)| side.len() <= FOLD_TOL * speed))
        .collect();
    out.sort_by(f64::total_cmp);
    // A turn both parts change sign at, or that ends one piece and starts the next, once.
    out.dedup_by(|x, y| (*x - *y).abs() <= 1e-9 * (b - a));
    Some(out)
}

/// The roots, on each knot span of `spline` inside `[a, b]`, of the part of its derivative
/// along `dirs[0]` and along `dirs[1]` ([`folds_along`]): where each changes sign, isolated on
/// the Bernstein coefficients of the span's Bézier piece. A part whose coefficients all lie
/// within rounding of the products they are computed from ([`ROUNDING`]) is taken as none on
/// that piece. Each knot span has its own subdivision budget ([`MAX_SUBDIVISIONS`], shared by
/// its two parts), so a long fitted curve of many spans is not refused for its length. `None`
/// when a piece has no Bézier form or its roots could not all be isolated.
fn spline_turn_roots(
    spline: &EvalCurve,
    [a, b]: [f64; 2],
    dirs: [Vec3; 2],
    out: &mut Vec<f64>,
) -> Option<()> {
    let knots = spline.knots();
    let (lo, hi) = (
        *knots.get(spline.degree())?,
        *knots.get(spline.ctrl().len())?,
    );
    let (a, b) = (a.max(lo), b.min(hi));
    if !(a < b) {
        return Some(());
    }
    let mut cuts = vec![a];
    cuts.extend(knots.iter().copied().filter(|k| *k > a && *k < b));
    cuts.push(b);
    cuts.dedup();
    for w in cuts.windows(2) {
        let &[s0, s1] = w else { continue };
        if !(s0 < s1) {
            continue;
        }
        let mut work = MAX_SUBDIVISIONS;
        let poles = spline.bezier(s0, s1)?;
        let weights: Vec<f64> = poles.iter().map(|(p, _)| p[3]).collect();
        for e in dirs {
            let along: Vec<f64> = poles
                .iter()
                .map(|(p, _)| p[0] * e.x + p[1] * e.y + p[2] * e.z)
                .collect();
            let (part, size) = turn_numerator(&along, &weights);
            if !size.is_finite() || part.iter().any(|c| !c.is_finite()) {
                return None;
            }
            if part.iter().all(|c| c.abs() <= ROUNDING * size) {
                continue;
            }
            if !bernstein_roots(&part, s0, s1, MAX_DEPTH, &mut work, out) {
                return None;
            }
        }
    }
    Some(())
}

/// The Bernstein coefficients of `A'W - AW'` on a Bézier piece, `A` and `W` given by theirs
/// (`along` and `weights`, one degree): the numerator of the derivative of `A / W`, whose sign
/// it has where `W` is positive, of degree `2p - 1` (the derivative's own factor `p` and the
/// piece's width, both positive, left out). With it, the size its rounding is measured
/// against: the largest `|A'| |W| + |A| |W'|` over the coefficients. A constant piece gives a
/// zero of size zero.
fn turn_numerator(along: &[f64], weights: &[f64]) -> (Vec<f64>, f64) {
    let diff = |c: &[f64]| -> Vec<f64> {
        c.windows(2)
            .map(|w| if let [x, y] = w { y - x } else { 0.0 })
            .collect()
    };
    let largest = |c: &[f64]| c.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
    if along.len() < 2 || along.len() != weights.len() {
        return (vec![0.0], 0.0);
    }
    let (da, dw) = (diff(along), diff(weights));
    let (left, right) = (
        bernstein_product(&da, weights),
        bernstein_product(along, &dw),
    );
    let size = largest(&da) * largest(weights) + largest(along) * largest(&dw);
    (left.iter().zip(&right).map(|(l, r)| l - r).collect(), size)
}

/// The Bernstein coefficients of the product of two polynomials given by theirs, of degrees
/// `m` and `n`: `c_k = Σ_{i+j=k} C(m,i) C(n,j) / C(m+n,k) a_i b_j`.
fn bernstein_product(x: &[f64], y: &[f64]) -> Vec<f64> {
    let (Some(m), Some(n)) = (x.len().checked_sub(1), y.len().checked_sub(1)) else {
        return Vec::new();
    };
    let binomial = |top: usize, k: usize| -> f64 {
        (0..k).fold(1.0, |acc, i| acc * (top - i) as f64 / (i + 1) as f64)
    };
    let mut out = vec![0.0; m + n + 1];
    for (i, xi) in x.iter().enumerate() {
        for (j, yj) in y.iter().enumerate() {
            if let Some(c) = out.get_mut(i + j) {
                *c += binomial(m, i) * binomial(n, j) / binomial(m + n, i + j) * xi * yj;
            }
        }
    }
    out
}

#[cfg(test)]
#[path = "curve_folds_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
