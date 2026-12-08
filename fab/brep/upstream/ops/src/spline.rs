//! Planar B-splines as the kernel holds them: a spline built from its degree, knots and control
//! points, evaluated with derivatives, clamped, split, cut into Bezier pieces and lowered in
//! degree, with the kernel's certified distance between two of them, its knot-span and basis
//! functions on plain data, and its banded linear solve. A spline lies in the plane `z = 0` of
//! the kernel's space and is not weighted. Every function is the kernel's routine on plain
//! numbers, so a caller shares its one implementation.

use solidcore::nurbs::crv_basic::Curve as NurbCurve;
use solidcore::nurbs::crv_deviation::certified_distance;
use solidcore::nurbs::iges::clamp_curve;
use solidcore::nurbs::knots::{KnotVector, Side, MAX_DEGREE as KERNEL_MAX_DEGREE};
use solidcore::nurbs::math::{CPoint, MatrixType, RealMatrix, LU_TOL, NOW};
use solidcore::nurbs::nurbs_crv::crv_derivs_into;
use solidcore::Vec3;

use crate::error::status;
use crate::Result;

/// The highest degree the kernel holds a spline of.
pub const MAX_DEGREE: usize = KERNEL_MAX_DEGREE;

/// A planar B-spline held by the kernel.
#[derive(Clone, Debug, PartialEq)]
pub struct Spline {
    curve: NurbCurve,
}

fn side(from_left: bool) -> Side {
    if from_left {
        Side::Left
    } else {
        Side::Right
    }
}

fn planar(p: &CPoint) -> [f64; 2] {
    [p.x, p.y]
}

/// The spline of `degree`, `knots` and `control` points (unweighted, in the plane `z = 0`).
/// Nothing but the kernel's own checks is made.
///
/// # Errors
/// The kernel's refusal of the degree, knots or points.
pub fn spline(degree: usize, knots: &[f64], control: &[[f64; 2]]) -> Result<Spline> {
    let pw = control
        .iter()
        .map(|&[x, y]| CPoint::new(x, y, 0.0, NOW))
        .collect();
    NurbCurve::new(pw, degree, knots.to_vec())
        .map(|curve| Spline { curve })
        .map_err(status)
}

/// The spline's degree.
#[must_use]
pub fn degree(spline: &Spline) -> usize {
    spline.curve.degree()
}

/// The spline's knots.
#[must_use]
pub fn knots(spline: &Spline) -> &[f64] {
    spline.curve.knots()
}

/// The spline's control points.
#[must_use]
pub fn control(spline: &Spline) -> Vec<[f64; 2]> {
    spline.curve.cpts().iter().map(planar).collect()
}

/// The spline's point at `u`, as the kernel's curve evaluation gives it (`from_left`: at a knot the span
/// that starts there, else the one that ends there).
///
/// # Errors
/// The kernel's refusal: `u` outside the knot range.
pub fn point(spline: &Spline, u: f64, from_left: bool) -> Result<[f64; 2]> {
    spline
        .curve
        .eval(u, side(from_left))
        .map(|p| [p.x, p.y])
        .map_err(status)
}

/// The derivatives of the spline at `u`, orders 0 (the point) to `order`.
///
/// # Errors
/// The kernel's refusal: `u` outside the knot range, or an order past its largest.
pub fn derivatives(
    spline: &Spline,
    u: f64,
    order: usize,
    from_left: bool,
) -> Result<Vec<[f64; 2]>> {
    let mut out = vec![Vec3::ZERO; order.saturating_add(1)];
    crv_derivs_into(&spline.curve, u, side(from_left), &mut out).map_err(status)?;
    Ok(out.iter().map(|d| [d.x, d.y]).collect())
}

/// The knot span of `degree` that `knots` hold `u` in (`knots[span] <= u < knots[span + 1]`, the
/// end spans for a parameter at or past an end); `None` where the knots are not a knot vector
/// or are too few for the degree.
#[must_use]
pub fn knot_span(degree: usize, knots: &[f64], u: f64, from_left: bool) -> Option<usize> {
    KnotVector::from_slice(knots)
        .and_then(|k| k.find_span(degree, u, side(from_left)))
        .ok()
}

/// The knot span of `u` and the `degree + 1` basis functions that are not zero on it; `None`
/// where the kernel refuses (knots too few for the degree, two knots of the span too close to
/// divide by).
#[must_use]
pub fn basis_functions(
    degree: usize,
    knots: &[f64],
    u: f64,
    from_left: bool,
) -> Option<(usize, Vec<f64>)> {
    let vector = KnotVector::from_slice(knots).ok()?;
    let mut values = vec![0.0; degree.checked_add(1)?];
    let span = vector
        .basis_eval_into(degree, u, side(from_left), &mut values)
        .ok()?;
    Some((span, values))
}

/// How far apart two splines of the same domain are at the same parameter, at most: the
/// kernel's certified bound, every rounding counted.
///
/// # Errors
/// The kernel's refusal: knots not clamped, different domains, a bound past the floating range.
pub fn distance_bound(a: &Spline, b: &Spline) -> Result<f64> {
    certified_distance(&a.curve, &b.curve).map_err(status)
}

/// The spline's polynomial pieces between knots, each a Bezier spline, in order.
///
/// # Errors
/// The kernel's refusal of the decomposition.
pub fn bezier_pieces(spline: &Spline) -> Result<Vec<Spline>> {
    let pieces = spline.curve.decompose_bez().map_err(status)?;
    Ok(pieces.into_iter().map(|curve| Spline { curve }).collect())
}

/// The spline over `[from, to]` only, each end held `degree + 1` times by the knots; one that is
/// clamped there is left as it is.
///
/// # Errors
/// The kernel's refusal of the bounds.
pub fn clamped(spline: &Spline, [from, to]: [f64; 2]) -> Result<Spline> {
    let mut curve = spline.curve.clone();
    clamp_curve(&mut curve, [from, to]).map_err(status)?;
    Ok(Spline { curve })
}

/// The spline cut at the parameter `u` into the part before and the part after.
///
/// # Errors
/// The kernel's refusal of `u`.
pub fn split(spline: &Spline, u: f64) -> Result<(Spline, Spline)> {
    let (before, after) = spline.curve.split(u).map_err(status)?;
    Ok((Spline { curve: before }, Spline { curve: after }))
}

/// The spline reduced by one degree, whatever it moves (no tolerance); `None` where the kernel
/// refuses or gives no reduced curve.
#[must_use]
pub fn degree_reduced(spline: &Spline) -> Option<Spline> {
    spline
        .curve
        .reduce_degree_once(f64::MAX)
        .ok()?
        .curve
        .map(|curve| Spline { curve })
}

/// The solution `x` of `A x = right` for a banded `size` by `size` matrix of half-width `band`
/// (`rows`: `size` rows of `2 * band + 1` numbers, row `i` holding `A[i][j]` at `j - i + band`,
/// the cells outside the matrix ignored), by the kernel's LU decomposition. The equations are
/// first scaled so that the largest diagonal number is `LU_TOL / least_pivot`, so that the
/// kernel's least pivot stands for the share `least_pivot` of that number; every pivot is then
/// checked to be at least that and positive. `None` for no unknowns, where the numbers are not finite, the sizes
/// do not agree, the diagonal has no positive number, or the matrix is not positive definite to
/// within that share.
#[must_use]
// Moved in with the kernel's banded solve: its scaling and LU are the kernel's own arithmetic, and
// `!(a >= b)` refuses a NaN pivot.
#[allow(
    clippy::disallowed_methods,
    clippy::float_arithmetic,
    clippy::neg_cmp_op_on_partial_ord
)]
pub fn solve_banded(
    size: usize,
    band: usize,
    rows: &[f64],
    right: &[f64],
    least_pivot: f64,
) -> Option<Vec<f64>> {
    let width = band.checked_mul(2)?.checked_add(1)?;
    if size.checked_mul(width) != Some(rows.len())
        || right.len() != size
        || rows.iter().chain(right).any(|v| !v.is_finite())
    {
        return None;
    }
    let last = size.checked_sub(1)?;
    let at = |i: usize, c: usize| rows.get(i * width + c).copied().unwrap_or(0.0);
    let largest = (0..size).map(|i| at(i, band).abs()).fold(0.0, f64::max);
    let scale = LU_TOL / least_pivot / largest;
    if !(largest > 0.0 && scale.is_finite()) {
        return None;
    }
    let mut lu = RealMatrix::new(last, last, MatrixType::Banded, width).ok()?;
    for i in 0..size {
        for c in 0..width {
            let Some(j) = (i + c).checked_sub(band) else {
                continue;
            };
            if j > last {
                continue;
            }
            lu.set(i, c, at(i, c) * scale).ok()?;
        }
    }
    lu.lu_decompose().ok()?;
    for i in 0..size {
        if !(lu.get(i, band).ok()? >= LU_TOL) {
            return None;
        }
    }
    let scaled: Vec<f64> = right.iter().map(|&r| r * scale).collect();
    let x = lu.right_for_back(&scaled).ok()?;
    if x.len() != size || x.iter().any(|v| !v.is_finite()) {
        return None;
    }
    Some(x)
}

#[cfg(test)]
#[path = "spline_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
