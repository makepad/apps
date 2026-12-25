//! Exact partial derivatives of the display evaluator's surfaces up to the fourth order, and the
//! derivatives of a rational spline curve: what a seam's change of curvature (G3) and the change
//! of that change (G4) are read from. Splines differentiate their basis functions
//! ([`super::basis::basis_derivatives`]) and divide out the weight by Leibniz's rule (NURBS
//! Book eq. 4.8 and 4.20); a revolution turns its profile's derivatives by the rotation's own.

use cad_geom::det;
use super::{EvalCurve, EvalSurface, affine, linear, onto_knots};
use super::{MAX_SPLINE_DEGREE, W};
use super::basis::{basis_derivatives_array, binomial};
use crate::plan::vec::VecExt as _;
use cad_values::Vec3;

/// The highest total order of [`Partials`].
pub const MAX_PARTIAL_ORDER: usize = 4;

/// A surface's partial derivatives at a point: `d[i][j]` is `∂^(i+j) S / ∂u^i ∂v^j`, filled for
/// `i + j ≤` [`MAX_PARTIAL_ORDER`] (`d[0][0]` the point itself) and zero past it.
pub type Partials = [[Vec3; MAX_PARTIAL_ORDER + 1]; MAX_PARTIAL_ORDER + 1];

/// The pairs `(i, j)` with `i + j ≤ MAX_PARTIAL_ORDER`.
pub fn orders() -> impl Iterator<Item = (usize, usize)> {
    (0..=MAX_PARTIAL_ORDER).flat_map(|i| (0..=MAX_PARTIAL_ORDER - i).map(move |j| (i, j)))
}

/// A table of partials from `f(i, j)`; `None` when one is missing or not finite.
pub fn tabulate(mut f: impl FnMut(usize, usize) -> Option<Vec3>) -> Option<Partials> {
    let mut d = [[Vec3::ZERO; MAX_PARTIAL_ORDER + 1]; MAX_PARTIAL_ORDER + 1];
    for (i, j) in orders() {
        let x = f(i, j).filter(|x| x.is_finite())?;
        *d.get_mut(i)?.get_mut(j)? = x;
    }
    Some(d)
}

impl EvalSurface {
    /// The partial derivatives at (u, v) up to the fourth order ([`Partials`]), exactly: a closed
    /// spline's parameters wrapped first as in [`EvalSurface::derivs`]. `None` where the surface
    /// cannot be evaluated (a malformed spline, a vanishing weight).
    pub fn partials(&self, u: f64, v: f64) -> Option<Partials> {
        if !(u.is_finite() && v.is_finite()) {
            return None;
        }
        match self {
            EvalSurface::Plane { origin, du, dv } => tabulate(|i, j| {
                Some(match (i, j) {
                    (0, 0) => *origin + *du * u + *dv * v,
                    (1, 0) => *du,
                    (0, 1) => *dv,
                    _ => Vec3::ZERO,
                })
            }),
            EvalSurface::Nurbs { degree, knots, count, ctrl, .. } => {
                let [u, v] = self.wrap([u, v]);
                nurbs_partials(*degree, knots, *count, ctrl, u, v)
            }
            EvalSurface::Revolved { profile, origin, axis, transform, swap } => {
                let [u, v] = self.wrap([u, v]);
                let (s, a) = if *swap { (v, u) } else { (u, v) };
                let c = profile.derivatives(s, MAX_PARTIAL_ORDER)?;
                let turned = |i: usize, j: usize| -> Option<Vec3> {
                    // The profile's i-th derivative (its point taken about the axis), turned by
                    // the j-th derivative of the rotation.
                    let x = if i == 0 { *c.first()? - *origin } else { *c.get(i)? };
                    let r = rotation_derivative(*axis, x, a, j);
                    Some(if i == 0 && j == 0 { affine(transform, *origin + r) } else { linear(transform, r) })
                };
                tabulate(|i, j| if *swap { turned(j, i) } else { turned(i, j) })
            }
        }
    }
}

/// The `j`-th derivative by the angle `a` of `x` turned by `a` about the unit `axis` (Rodrigues:
/// `x cos a + (axis × x) sin a + axis (axis · x)(1 − cos a)`).
fn rotation_derivative(axis: Vec3, x: Vec3, a: f64, j: usize) -> Vec3 {
    let (cos, sin) = trig_derivative(a, j);
    let along = axis * axis.dot(x);
    let constant = if j == 0 { along } else { Vec3::ZERO };
    x * cos + axis.cross(x) * sin - along * cos + constant
}

/// The `k`-th derivatives of cos and sin at `t`: `cos(t + kπ/2)` and `sin(t + kπ/2)`.
pub fn trig_derivative(t: f64, k: usize) -> (f64, f64) {
    let (sin, cos) = det::sin_cos(t);
    match k % 4 {
        0 => (cos, sin),
        1 => (-sin, cos),
        2 => (-cos, -sin),
        _ => (sin, -cos),
    }
}

/// The basis functions alive at `t` and their derivatives up to `order`: the index of the first
/// and, for each, element `k` its `k`-th derivative (a `t` past an end by rounding is that end).
fn basis(knots: &[f64], p: usize, n: usize, t: f64, order: usize) -> Option<(usize, [[f64; W]; MAX_PARTIAL_ORDER + 1])> {
    basis_derivatives_array::<{ MAX_PARTIAL_ORDER + 1 }>(knots, p, n, onto_knots(knots, p, n, t)?, order)
}

fn valid(p: usize, n: usize, knots: &[f64]) -> bool {
    (1..=MAX_SPLINE_DEGREE).contains(&p) && n > p && knots.len() == n + p + 1
}

fn xyz(h: [f64; 4]) -> Vec3 {
    Vec3::new(h[0], h[1], h[2])
}

fn nurbs_partials(degree: [usize; 2], knots: &[Vec<f64>; 2], count: [usize; 2], ctrl: &[[f64; 4]], u: f64, v: f64) -> Option<Partials> {
    let [pu, pv] = degree;
    let [nu, nv] = count;
    if !valid(pu, nu, &knots[0]) || !valid(pv, nv, &knots[1]) || nu.checked_mul(nv)? != ctrl.len() {
        return None;
    }
    let ((fu, bu), (fv, bv)) = (basis(&knots[0], pu, nu, u, MAX_PARTIAL_ORDER)?, basis(&knots[1], pv, nv, v, MAX_PARTIAL_ORDER)?);
    // The homogeneous partials A_ij = Σ N_a^(i) N_b^(j) P_ab (weights in the fourth place).
    let mut a = [[[0.0f64; 4]; MAX_PARTIAL_ORDER + 1]; MAX_PARTIAL_ORDER + 1];
    for jb in 0..=pv {
        for ia in 0..=pu {
            let c = ctrl.get((fv + jb) * nu + fu + ia)?;
            for (i, j) in orders() {
                let w = bu.get(i)?.get(ia)? * bv.get(j)?.get(jb)?;
                let sum = a.get_mut(i)?.get_mut(j)?;
                for (s, c) in sum.iter_mut().zip(c) {
                    *s += w * c;
                }
            }
        }
    }
    let w = a[0][0][3];
    if !(w.abs() > 1e-300) {
        return None;
    }
    // S_kl = (A_kl − Σ_{(i,j) ≠ (0,0)} C(k,i) C(l,j) w_ij S_(k−i)(l−j)) / w, lower orders first.
    let mut d = [[Vec3::ZERO; MAX_PARTIAL_ORDER + 1]; MAX_PARTIAL_ORDER + 1];
    for total in 0..=MAX_PARTIAL_ORDER {
        for k in 0..=total {
            let l = total - k;
            let mut x = xyz(*a.get(k)?.get(l)?);
            for (i, j) in (0..=k).flat_map(|i| (0..=l).map(move |j| (i, j))).filter(|ij| *ij != (0, 0)) {
                x -= *d.get(k - i)?.get(l - j)? * (binomial(k, i) * binomial(l, j) * a.get(i)?.get(j)?[3]);
            }
            *d.get_mut(k)?.get_mut(l)? = x * (1.0 / w);
        }
    }
    tabulate(|i, j| d.get(i)?.get(j).copied())
}

impl EvalCurve {
    /// The point and derivatives up to `order` at `t` (element `k` the `k`-th), exactly: the
    /// weight divided out by Leibniz's rule. `None` if the curve is malformed or its weight
    /// vanishes there.
    pub fn derivatives(&self, t: f64, order: usize) -> Option<Vec<Vec3>> {
        let (p, n) = (self.degree, self.ctrl.len());
        if !valid(p, n, &self.knots) || !t.is_finite() || order > MAX_PARTIAL_ORDER {
            return None;
        }
        let (first, b) = basis(&self.knots, p, n, t, order)?;
        let mut a = vec![[0.0f64; 4]; order + 1];
        for k in 0..=p {
            let c = self.ctrl.get(first + k)?;
            for (ak, w) in a.iter_mut().zip(b.iter().map(|row| row.get(k).copied().unwrap_or(0.0))) {
                for (s, c) in ak.iter_mut().zip(c) {
                    *s += w * c;
                }
            }
        }
        let w = a.first()?[3];
        if !(w.abs() > 1e-300) {
            return None;
        }
        let mut d: Vec<Vec3> = Vec::new();
        for k in 0..=order {
            let mut x = xyz(*a.get(k)?);
            for i in 1..=k {
                x -= *d.get(k - i)? * (binomial(k, i) * a.get(i)?[3]);
            }
            d.push(x * (1.0 / w));
        }
        d.iter().all(|x| x.is_finite()).then_some(d)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[path = "partials_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
