//! Global interpolation of points with a direction given at either end (not upstream): the
//! curve through the points whose tangent at each given end runs along that direction. A half
//! section whose end at a mirror plane runs square to it then joins its mirror smoothly.
//!
//! The direction becomes the end derivative the interpolation takes ([`interp_knots_and_derivs`],
//! [`interp_knots_and_deriv`]: The NURBS Book, §9.2.2), its length the data polygon's length,
//! the magnitude the book suggests for parameters on `[0, 1]` (what upstream's own estimate of a
//! missing end derivative scales by). The knots are upstream's for that system
//! ([`knot_vector_end_derivs`], [`knot_vector_deriv`]).
//!
//! An end asked to run square to a plane takes its direction from [`square_to_plane`], which
//! decides whether the points allow it: a curve through points that all lie in a plane square
//! to the normal cannot leave that plane square to it without turning out of it and back.
//!
//! [`approx_end_directions`] (not upstream) is the least-squares counterpart at given knots:
//! the curve through the first and the last point, as [`approx_knots`] (The NURBS Book,
//! §9.4.1), whose start leaves along a given direction and whose end arrives along another.
//! Only the direction is held: the second control point lies on the line from the first along
//! the start's direction, the last but one on the line back from the last along the end's,
//! and how far along each line (the reach) is an unknown of the fit. A curve refitted in pieces
//! then meets its neighbour without a corner, whatever the lengths of the two fits' ends.
//!
//! The fit solves its normal equations by eliminating the free control points first: the
//! banded matrix `NᵀN` over them, as [`approx_knots`] builds it, decomposed by the kernel's LU
//! without pivoting ([`RealMatrix::lu_decompose`]), one solve for the points and one for the
//! two scalar right sides of the reaches; then a 2 by 2 system for the reaches, by
//! elimination. Plain floating point in the order written, as [`approx_knots`]: a
//! least-squares solve is not a certificate, and a caller measures the result with
//! `crv_deviation`.

use crate::error::{nurbs::NurbsFailure, Result, SolidError};
use crate::math::Vec3;
use crate::nurbs::crv_basic::Curve;
use crate::nurbs::crv_fit::p1::{
    approx_knots, interp_knots_and_deriv, interp_knots_and_derivs, knot_vector_deriv,
    knot_vector_end_derivs, param_values, DerivEnd, ParamMethod,
};
use crate::nurbs::crv_fit::p2::interp;
use crate::nurbs::fit_arrays::{alloc, sg};
use crate::nurbs::knots::{KnotVector, Side};
use crate::nurbs::math::{CPoint, MatrixType, RealMatrix, LU_TOL};

const OP: &str = "nurbs::crv_fit::end_directions::interp_end_directions";

/// The curve of degree `p` through the points `a`, parametrised by `par`, whose tangent at the
/// start runs along `start` and at the end along `end` where they are given; with neither, the
/// plain interpolation ([`interp`]). A given direction is scaled to the data polygon's length
/// and taken as the end derivative.
///
/// # Errors
///
/// `InvalidInput` for a direction that is not finite or has no length, or points whose polygon
/// has no length; those of the parametrisation, the knot vectors and the interpolation (a
/// degree below 2 with a direction given, or too high for the points).
pub fn interp_end_directions(
    a: &[Vec3],
    p: usize,
    start: Option<Vec3>,
    end: Option<Vec3>,
    par: ParamMethod,
) -> Result<Curve> {
    if start.is_none() && end.is_none() {
        return interp(a, p, par);
    }
    let length: f64 = a
        .windows(2)
        .map(|w| match w {
            [x, y] => (*y - *x).length(),
            _ => 0.0,
        })
        .sum();
    if !(length.is_finite() && length > 0.0) {
        return Err(SolidError::invalid_input(
            OP,
            "points whose polygon has no length",
        ));
    }
    let derivative = |d: Vec3| -> Result<Vec3> {
        let l = d.length();
        if !(l.is_finite() && l > 0.0) {
            return Err(SolidError::invalid_input(OP, "a direction of no length"));
        }
        Ok(d * (length / l))
    };
    let u = param_values(a, par)?;
    match (start, end) {
        (Some(s), Some(e)) => {
            let knots = knot_vector_end_derivs(&u, p)?;
            let kv = KnotVector::from_slice(&knots)?;
            interp_knots_and_derivs(a, &u, &kv, p, derivative(s)?, derivative(e)?)
        }
        (Some(s), None) => {
            let knots = knot_vector_deriv(&u, p, DerivEnd::Start)?;
            let kv = KnotVector::from_slice(&knots)?;
            interp_knots_and_deriv(a, &u, &kv, p, derivative(s)?, DerivEnd::Start)
        }
        (None, Some(e)) => {
            let knots = knot_vector_deriv(&u, p, DerivEnd::End)?;
            let kv = KnotVector::from_slice(&knots)?;
            interp_knots_and_deriv(a, &u, &kv, p, derivative(e)?, DerivEnd::End)
        }
        (None, None) => interp(a, p, par),
    }
}

const SQUARE_OP: &str = "nurbs::crv_fit::end_directions::square_to_plane";

/// The direction the end `at` of a curve through the points `a`, in order, takes when held
/// square to a plane of normal `normal` (either sense, any length), as [`interp_end_directions`]
/// takes it: the unit normal in the sense the curve runs there. That is the side of the plane
/// through the end point the points first leave it to, walking from that end, more than `tol`
/// off it: the curve leaves the start toward it and reaches the end from it.
///
/// `None` when every point lies within `tol` of that plane: the curve lies in a plane square to
/// the normal and cannot leave it square to it (it would hook out of the plane and back), so
/// the end is left free.
///
/// # Errors
///
/// `InvalidInput` for no points, a coordinate or a distance that is not finite, a normal that
/// is not finite or is zero, or a tolerance not finite and positive.
pub fn square_to_plane(a: &[Vec3], normal: Vec3, at: DerivEnd, tol: f64) -> Result<Option<Vec3>> {
    if !(tol.is_finite() && tol > 0.0) {
        return Err(SolidError::invalid_input(
            SQUARE_OP,
            "a tolerance not finite and positive",
        ));
    }
    let Some((_, n)) = normal.length_and_unit() else {
        return Err(SolidError::invalid_input(
            SQUARE_OP,
            "a normal not finite or zero",
        ));
    };
    let end = match at {
        DerivEnd::Start => a.first(),
        DerivEnd::End => a.last(),
    }
    .copied()
    .ok_or_else(|| SolidError::invalid_input(SQUARE_OP, "no points"))?;
    // each point's signed distance from the plane through the end, from that end inward
    let mut distances: Vec<f64> = a.iter().map(|&q| n.dot(q - end)).collect();
    if !distances.iter().all(|d| d.is_finite()) {
        return Err(SolidError::invalid_input(
            SQUARE_OP,
            "a distance not finite",
        ));
    }
    if at == DerivEnd::End {
        distances.reverse();
    }
    let Some(&first_off) = distances.iter().find(|d| d.abs() > tol) else {
        return Ok(None);
    };
    // toward the points' side at the start; from it, so away from it, at the end
    let into = if first_off > 0.0 { n } else { -n };
    Ok(Some(match at {
        DerivEnd::Start => into,
        DerivEnd::End => -into,
    }))
}

const APPROX_OP: &str = "nurbs::crv_fit::end_directions::approx_end_directions";

/// A least-squares fit with a direction held at an end ([`approx_end_directions`]).
#[derive(Clone, Debug, PartialEq)]
pub struct EndDirectionFit {
    /// The curve.
    pub curve: Curve,
    /// How far along the start's direction the second control point lies from the first;
    /// `None` where no start direction was given.
    pub start_reach: Option<f64>,
    /// How far back along the end's direction the last control point but one lies from the
    /// last; `None` where no end direction was given.
    pub end_reach: Option<f64>,
}

/// The normal matrix `NᵀN` of a least-squares fit on knots `knt` of degree `p` (control points
/// `0..=n`) at the parameters `u`, over the free control points `free` (row and column
/// `i - free.start`; the others held), LU-decomposed; `None` when no control point is free. The
/// one build of this matrix for the fits here that hold control points at the ends
/// ([`approx_end_directions`], [`super::shared::fit_shared_knots`]): banded, storage column
/// `j - i + p`, entries summed in the order of `u`.
///
/// # Errors
///
/// No fit ([`NurbsFailure::Input`]) for a parameter whose span is past `n`, or a pivot of the
/// decomposition that is not a number or below [`LU_TOL`] (the LU checks every pivot but the
/// last; all are checked here); those of the basis evaluation.
pub(crate) fn free_normal_matrix(
    u: &[f64],
    knt: &KnotVector<'_>,
    n: usize,
    p: usize,
    free: std::ops::Range<usize>,
) -> Result<Option<RealMatrix>> {
    let (lo, hi_end) = (free.start, free.end);
    let nf = hi_end.saturating_sub(lo);
    let sbw = p;
    let bw = p
        .checked_mul(2)
        .and_then(|x| x.checked_add(1))
        .ok_or_else(no_fit)?;
    let Some(mut cm) = nf
        .checked_sub(1)
        .map(|top| RealMatrix::new(top, top, MatrixType::Banded, bw))
        .transpose()?
    else {
        return Ok(None);
    };
    for &uk in u {
        let b = knt.basis_eval(p, uk, Side::Left)?;
        let first = b.span.checked_sub(p).ok_or_else(no_fit)?;
        if b.span > n {
            return Err(no_fit());
        }
        for (i, &ni) in (first..).zip(&b.values) {
            if !(lo..hi_end).contains(&i) {
                continue;
            }
            let row = i - lo;
            for (j, &nj) in (first..).zip(&b.values) {
                if !(lo..hi_end).contains(&j) {
                    continue;
                }
                let col = (j + sbw).checked_sub(i).ok_or_else(no_fit)?;
                let v = cm.get(row, col)? + ni * nj;
                cm.set(row, col, v)?;
            }
        }
    }
    let bad = |x: f64| x.is_nan() || x.abs() < LU_TOL;
    cm.lu_decompose().map_err(|_| no_fit())?;
    for row in 0..nf {
        if bad(cm.get(row, sbw)?) {
            return Err(no_fit());
        }
    }
    Ok(Some(cm))
}

/// The error of data that do not fix the fit (and of the shapes [`approx_knots`] refuses).
fn no_fit() -> SolidError {
    SolidError::nurbs(APPROX_OP, NurbsFailure::Input)
}

/// `len` copies of `v`, reserved fallibly.
fn filled<T: Clone>(len: usize, v: T) -> Result<Vec<T>> {
    alloc(sg(len, APPROX_OP)? - 1, v, APPROX_OP)
}

/// `Σ x_i y_i` in order.
fn dot(x: &[f64], y: &[f64]) -> f64 {
    x.iter().zip(y).map(|(a, b)| a * b).sum()
}

/// The least-squares curve of degree `p` with control points `0..=n` and the knots `knt`
/// (`n + p + 2` of them) through the first and last of the points `a[0..=m]`, taken at the
/// parameters `u`, as [`approx_knots`]; where `start` is given, the curve leaves the first
/// point along it, and where `end` is given, it reaches the last point running along it.
/// Each direction's length does not matter.
///
/// A held start puts the second control point at `P_0 + s T_0` (`T_0` the start's unit
/// direction), a held end the last but one at `P_n - e T_1`; the reaches `s` and `e` are
/// unknowns of the fit, with the free control points, and are returned as solved, whatever
/// their sign. A reach that is not positive means the points do not leave (or reach) that end
/// along the direction: the curve turns back there, and the caller decides what to do.
///
/// With neither direction the result is [`approx_knots`]'s curve itself and both reaches are
/// `None`.
///
/// Not upstream. Plain floating point, as [`approx_knots`]: the free control points are
/// eliminated through the banded normal matrix `NᵀN` (the kernel's LU without pivoting),
/// then a 2 by 2 system gives the reaches. The result is not certified.
///
/// # Errors
///
/// With neither direction, those of [`approx_knots`]. Otherwise: `InvalidInput` for a
/// direction that is not finite or has no length, a degree below 2, no points, or fewer
/// parameters than points; [`NurbsFailure::Input`] when `n < p`, `knt` does not have
/// `n + p + 2` knots, `m < n`, `n < 3` with both directions (`n < 2` with one), a basis span
/// past the control points, data that do not fix the unknowns (a pivot of the normal
/// equations or of the 2 by 2 system below [`LU_TOL`]), or a reach or a control point of the
/// solve that is not finite (data not finite, or past what the arithmetic holds);
/// [`NurbsFailure::Knots`] for knots not clamped to the degree ([`KnotVector::validate`]: an
/// end's leg is its tangent, and the curve runs through its end points, only on such knots);
/// those of [`KnotVector::basis_eval`] and of the solve.
pub fn approx_end_directions(
    a: &[Vec3],
    u: &[f64],
    knt: &KnotVector<'_>,
    n: usize,
    p: usize,
    start: Option<Vec3>,
    end: Option<Vec3>,
) -> Result<EndDirectionFit> {
    const OP: &str = APPROX_OP;
    if start.is_none() && end.is_none() {
        return Ok(EndDirectionFit {
            curve: approx_knots(a, u, knt, n, p)?,
            start_reach: None,
            end_reach: None,
        });
    }
    let unit = |d: Option<Vec3>| -> Result<Option<Vec3>> {
        let Some(d) = d else {
            return Ok(None);
        };
        match d.length_and_unit() {
            Some((_, t)) => Ok(Some(t)),
            None => Err(SolidError::invalid_input(
                OP,
                "a direction not finite or zero",
            )),
        }
    };
    let t0 = unit(start)?;
    let t1 = unit(end)?;
    if p < 2 {
        return Err(SolidError::invalid_input(
            OP,
            "a degree below 2 with a direction",
        ));
    }
    let m = a
        .len()
        .checked_sub(1)
        .ok_or_else(|| SolidError::invalid_input(OP, "no data points"))?;
    if n < p {
        return Err(no_fit());
    }
    if n.checked_add(p).and_then(|x| x.checked_add(1)) != Some(knt.last_index()) {
        return Err(no_fit());
    }
    // An end's leg is its tangent, and the curve runs through its end points, only on knots
    // clamped to the degree.
    knt.validate(p)?;
    if m < n {
        return Err(no_fit());
    }
    let least = if t0.is_some() && t1.is_some() { 3 } else { 2 };
    if n < least {
        return Err(no_fit());
    }
    if u.len() < a.len() {
        return Err(SolidError::invalid_input(
            OP,
            "fewer parameters than points",
        ));
    }
    let (Some(&q0), Some(&qm)) = (a.first(), a.last()) else {
        return Err(SolidError::invalid_input(OP, "no data points"));
    };

    // The free control points lo..hi_end (hi_end exclusive; none when lo == hi_end), row
    // i - lo of the banded matrix ([`free_normal_matrix`]).
    let lo = if t0.is_some() { 2 } else { 1 };
    let hi_end = if t1.is_some() { n - 1 } else { n };
    let nf = hi_end.saturating_sub(lo);
    let cm = free_normal_matrix(u.get(1..m).unwrap_or(&[]), knt, n, p, lo..hi_end)?;
    // N^T R per free control point, and N^T alpha, N^T beta
    let mut ntr = filled(nf, Vec3::ZERO)?;
    let mut g = filled(nf, 0.0)?;
    let mut h = filled(nf, 0.0)?;
    // alpha.alpha, beta.beta, alpha.beta, sum alpha_k R_k, sum beta_k R_k
    let (mut aa, mut bb, mut ab) = (0.0, 0.0, 0.0);
    let (mut ra, mut rb) = (Vec3::ZERO, Vec3::ZERO);

    // The interior data k = 1..m.
    for (&ak, &uk) in a.iter().zip(u).take(m).skip(1) {
        let b = knt.basis_eval(p, uk, Side::Left)?;
        let first = b.span.checked_sub(p).ok_or_else(no_fit)?;
        if b.span > n {
            return Err(no_fit());
        }
        let nv = |i: usize| -> f64 {
            i.checked_sub(first)
                .and_then(|j| b.values.get(j))
                .copied()
                .unwrap_or(0.0)
        };
        let alpha = if t0.is_some() { nv(1) } else { 0.0 };
        let beta = if t1.is_some() { nv(n - 1) } else { 0.0 };
        let mut fixed = q0 * nv(0) + qm * nv(n);
        if t0.is_some() {
            fixed += q0 * alpha;
        }
        if t1.is_some() {
            fixed += qm * beta;
        }
        let r = ak - fixed;
        aa += alpha * alpha;
        bb += beta * beta;
        ab += alpha * beta;
        ra += r * alpha;
        rb += r * beta;
        for (i, &ni) in (first..).zip(&b.values) {
            if !(lo..hi_end).contains(&i) {
                continue;
            }
            let row = i - lo;
            *ntr.get_mut(row).ok_or_else(no_fit)? += r * ni;
            *g.get_mut(row).ok_or_else(no_fit)? += ni * alpha;
            *h.get_mut(row).ok_or_else(no_fit)? += ni * beta;
        }
    }

    // X_R = M^-1 N^T R; x_a, x_b = M^-1 N^T alpha, M^-1 N^T beta in one solve (x and y).
    let bad = |x: f64| x.is_nan() || x.abs() < LU_TOL;
    let (xr, xa, xb) = match cm {
        Some(cm) => {
            let xr: Vec<Vec3> = cm
                .for_back_points(&ntr)?
                .into_iter()
                .map(|c| Vec3::new(c.x, c.y, c.z))
                .collect();
            let gh: Vec<Vec3> = g
                .iter()
                .zip(&h)
                .map(|(&gi, &hi)| Vec3::new(gi, hi, 0.0))
                .collect();
            let (mut xa, mut xb) = (Vec::new(), Vec::new());
            for c in cm.for_back_points(&gh)? {
                xa.push(c.x);
                xb.push(c.y);
            }
            (xr, xa, xb)
        }
        None => (Vec::new(), Vec::new(), Vec::new()),
    };

    // The reaches: the normal equations of s and e with the free points eliminated.
    let a11 = aa - dot(&g, &xa);
    let a22 = bb - dot(&h, &xb);
    let a12 = ab - dot(&g, &xb);
    let mut gx = Vec3::ZERO;
    let mut hx = Vec3::ZERO;
    for ((&gi, &hi), &x) in g.iter().zip(&h).zip(&xr) {
        gx += x * gi;
        hx += x * hi;
    }
    let rho_a = gx - ra;
    let rho_b = hx - rb;
    let (s, e) = match (t0, t1) {
        (Some(t0), Some(t1)) => {
            // [A11, -c A12; c A12, -A22] (s, e) = (-T_0.rho_a, -T_1.rho_b), by elimination
            let c = t0.dot(t1);
            let b1 = -t0.dot(rho_a);
            let b2 = -t1.dot(rho_b);
            if bad(a11) {
                return Err(no_fit());
            }
            let l = c * a12 / a11;
            let u22 = l * (c * a12) - a22;
            if bad(u22) {
                return Err(no_fit());
            }
            let e = (b2 - l * b1) / u22;
            let s = (b1 + c * a12 * e) / a11;
            (Some(s), Some(e))
        }
        (Some(t0), None) => {
            if bad(a11) {
                return Err(no_fit());
            }
            (Some(-t0.dot(rho_a) / a11), None)
        }
        (None, Some(t1)) => {
            if bad(a22) {
                return Err(no_fit());
            }
            (None, Some(t1.dot(rho_b) / a22))
        }
        (None, None) => (None, None),
    };
    // A reach or a control point that is not finite (data not finite, or past what the
    // arithmetic holds) is no fit: the curve is not built of such numbers.
    if [s, e].into_iter().flatten().any(|r| !r.is_finite()) {
        return Err(no_fit());
    }
    let finite = |q: Vec3| q.x.is_finite() && q.y.is_finite() && q.z.is_finite();

    // P_1 = P_0 + s T_0, P_(n-1) = P_n - e T_1, P_i = X_R,i - s x_a,i T_0 + e x_b,i T_1.
    let p1 = t0.zip(s).map(|(t, s)| q0 + t * s);
    let pn1 = t1.zip(e).map(|(t, e)| qm - t * e);
    let mut pw = Vec::new();
    for i in 0..=n {
        let q = match (p1, pn1) {
            _ if i == 0 => q0,
            _ if i == n => qm,
            (Some(q), _) if i == 1 => q,
            (_, Some(q)) if i + 1 == n => q,
            _ => {
                let r = i.checked_sub(lo).ok_or_else(no_fit)?;
                let mut q = xr.get(r).copied().ok_or_else(no_fit)?;
                if let (Some(t0), Some(s)) = (t0, s) {
                    q -= t0 * (s * xa.get(r).copied().ok_or_else(no_fit)?);
                }
                if let (Some(t1), Some(e)) = (t1, e) {
                    q += t1 * (e * xb.get(r).copied().ok_or_else(no_fit)?);
                }
                q
            }
        };
        if !finite(q) {
            return Err(no_fit());
        }
        pw.push(CPoint::from_point(q));
    }
    Ok(EndDirectionFit {
        curve: Curve::new(pw, p, knt.knots().to_vec())?,
        start_reach: s,
        end_reach: e,
    })
}

#[cfg(test)]
#[path = "end_directions_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
