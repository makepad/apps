//! The curvature of a surface's normal section and its first two derivatives by arc length, from
//! the surface's exact partial derivatives ([`Partials`]): what a seam's G2, G3 and G4 compare.
//!
//! At a point `p` with unit normal `n`, the normal section along a unit tangent direction `w` is
//! the curve the plane through `p` spanned by `n` and `w` cuts from the surface. Written as a
//! height over that plane's `w` axis, `h(x) = (r − p) · n` with `x = (r − p) · w`, it starts flat
//! (`h(0) = h′(0) = 0`), and its signed curvature `κ = h″ / (1 + h′²)^(3/2)` has, at `p`,
//!
//! - `κ = h″` (the normal curvature in direction `w`: `n · r″`),
//! - `dκ/ds = h‴` (a curvature that changes along `w`: the G3 quantity),
//! - `d²κ/ds² = h⁗ − 3 h″³` (the G4 quantity).
//!
//! The height's Taylor coefficients come from the surface's: the section is the curve
//! `(u(x), v(x))` on which `(r − p) · w = x` and `(r − p) · t = 0` (`t = w × n`, the cutting
//! plane's normal). Expanding `r` about `p` in its partials and solving those two conditions order
//! by order gives each coefficient of `u` and `v` from the 2 × 2 system of the first partials
//! (the lower orders' terms on the right), and the height's coefficient is the normal part of the
//! same expansion. Nothing is sampled: the answer is exact up to rounding.

#![allow(clippy::neg_cmp_op_on_partial_ord)] // NaN-refusing tests

use super::spline::{orders, Partials, MAX_PARTIAL_ORDER};
use super::vec::VecExt;
use crate::math::det;
use crate::math::Vec3;

/// Taylor coefficients in `x` up to the fourth power (index = power).
type Series<T> = [T; MAX_PARTIAL_ORDER + 1];

/// The normal section's curvature and its first two arc-length derivatives at a point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SectionJet {
    /// `κ = n · r″`, 1/mm: negative where the surface bends away from `n`.
    pub curvature: f64,
    /// `dκ/ds` along the direction, 1/mm².
    pub curvature_change: f64,
    /// `d²κ/ds²` along the direction, 1/mm³.
    pub curvature_change_rate: f64,
}

impl SectionJet {
    /// The three values in order: curvature, its change, the change's rate.
    pub fn values(&self) -> [f64; 3] {
        [
            self.curvature,
            self.curvature_change,
            self.curvature_change_rate,
        ]
    }
}

/// The normal section at the point of `d` (`d[0][0]`) with unit normal `normal`, along the unit
/// tangent `direction`. `None` where the first partials do not span the tangent plane across the
/// section (a pole, a degenerate point) or a value is not finite.
pub fn normal_section(d: &Partials, normal: Vec3, direction: Vec3) -> Option<SectionJet> {
    let cut = direction.cross(normal);
    let (ru, rv) = (d[1][0], d[0][1]);
    // [ru·w  rv·w; ru·t  rv·t] [a; b] = rhs, solved by Cramer's rule.
    let (m11, m12, m21, m22) = (
        ru.dot(direction),
        rv.dot(direction),
        ru.dot(cut),
        rv.dot(cut),
    );
    let det = m11 * m22 - m12 * m21;
    let scale = ru.len() * rv.len();
    if !(det.abs() > 1e-12 * scale && scale.is_finite()) {
        return None;
    }
    let mut du: Series<f64> = [0.0; MAX_PARTIAL_ORDER + 1];
    let mut dv: Series<f64> = [0.0; MAX_PARTIAL_ORDER + 1];
    let mut height: Series<f64> = [0.0; MAX_PARTIAL_ORDER + 1];
    for k in 1..=MAX_PARTIAL_ORDER {
        // The terms of order two and up, which only reach x^k through the coefficients below k.
        let rest = *nonlinear(d, &du, &dv)?.get(k)?;
        let target = if k == 1 { 1.0 } else { 0.0 };
        let (r1, r2) = (target - rest.dot(direction), -rest.dot(cut));
        *du.get_mut(k)? = (r1 * m22 - m12 * r2) / det;
        *dv.get_mut(k)? = (m11 * r2 - r1 * m21) / det;
        *height.get_mut(k)? = rest.dot(normal);
    }
    let [_, _, h2, h3, h4] = height;
    let (curvature, change) = (2.0 * h2, 6.0 * h3);
    let rate = 24.0 * h4 - 3.0 * det::powi(curvature, 3);
    let jet = SectionJet {
        curvature,
        curvature_change: change,
        curvature_change_rate: rate,
    };
    jet.values().iter().all(|x| x.is_finite()).then_some(jet)
}

/// The two principal curvatures `[k1, k2]` (1/mm, `k1 >= k2`) at the point of `d` (`d[i][j]` the
/// derivative `i` times in u and `j` times in v), signed positive where the surface bends towards
/// its natural normal `r_u × r_v`: the surface evaluator's own
/// ([`crate::surface::surface::p2::evaluate_geometric`]), from the first and second derivatives.
/// `None` where the normal is zero (a pole, a degenerate point), where the evaluator refuses the
/// fundamental forms, or where a value is not finite.
pub fn principal_curvatures(d: &Partials) -> Option<[f64; 2]> {
    // Only the first and second derivatives; [2][2] is where the evaluator looks for a stored
    // normal, which a table of partials does not hold.
    let [[p, rv, rvv, ..], [ru, ruv, ..], [ruu, ..], ..] = *d;
    let mut eval = [
        [p, rv, rvv],
        [ru, ruv, Vec3::ZERO],
        [ruu, Vec3::ZERO, Vec3::ZERO],
    ];
    let g = crate::surface::surface::p2::evaluate_geometric(&mut eval).ok()?;
    let k = [g.principle_curvature1, g.principle_curvature2];
    k.iter().all(|x| x.is_finite()).then_some(k)
}

/// `Σ_{2 ≤ i+j ≤ 4} d[i][j] du^i dv^j / (i! j!)`, as a series in `x`.
fn nonlinear(d: &Partials, du: &Series<f64>, dv: &Series<f64>) -> Option<Series<Vec3>> {
    let pu = powers(du);
    let pv = powers(dv);
    let mut out: Series<Vec3> = [Vec3::ZERO; MAX_PARTIAL_ORDER + 1];
    for (i, j) in orders().filter(|(i, j)| i + j >= 2) {
        let term = times(pu.get(i)?, pv.get(j)?);
        let weight = 1.0 / (factorial(i) * factorial(j));
        let dij = *d.get(i)?.get(j)?;
        for (o, t) in out.iter_mut().zip(term) {
            *o += dij * (t * weight);
        }
    }
    Some(out)
}

/// `s^0 … s^4`, truncated to the fourth power of `x`.
fn powers(s: &Series<f64>) -> [Series<f64>; MAX_PARTIAL_ORDER + 1] {
    let mut out = [[0.0; MAX_PARTIAL_ORDER + 1]; MAX_PARTIAL_ORDER + 1];
    out[0][0] = 1.0;
    let mut last = out[0];
    for o in out.iter_mut().skip(1) {
        last = times(&last, s);
        *o = last;
    }
    out
}

/// The product of two series, truncated to the fourth power.
fn times(a: &Series<f64>, b: &Series<f64>) -> Series<f64> {
    let mut out = [0.0; MAX_PARTIAL_ORDER + 1];
    for (i, x) in a.iter().enumerate() {
        for (o, y) in out.iter_mut().skip(i).zip(b) {
            *o += x * y;
        }
    }
    out
}

fn factorial(n: usize) -> f64 {
    (1..=n).map(|k| k as f64).product()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[path = "normal_section_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
