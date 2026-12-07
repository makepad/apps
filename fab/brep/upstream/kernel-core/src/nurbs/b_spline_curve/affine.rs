//! The image of a B-spline curve under an affine map: the same degree, knots and
//! weights, each control point carried by the map ([`crv_nurb::Curve::transform`], the
//! kernel's own carrying of a net by a 4x4 matrix). An affine map carries a NURBS curve
//! exactly by its control points (it commutes with the curve's convex combinations,
//! and leaves the weights alone), so the image is exact up to the rounding of each
//! carried point. The weights must be positive: only then is every point of the curve
//! a convex combination of its control points, so within their bound.
//!
//! Not upstream: SolidCraft's station sweep (`placed`). Deviations: none (no upstream
//! counterpart). No recursion.
//!
//! [`crv_nurb::Curve::transform`]: crate::nurbs::crv_nurb::Curve::transform

use crate::error::{Result, SolidError};
use crate::geom::certified::gamma;
use crate::math::Transform;
use crate::nurbs::b_spline_curve::p1::matrix_of;
use crate::nurbs::b_spline_curve::{BSplineCurve, BSplineCurveForm, CanonicalData, KnotType};

const OP: &str = "nurbs::b_spline_curve::affine::BSplineCurve::affine_image";

impl BSplineCurve {
    /// The image of this curve under the affine map `t`: a new plain B-spline of the
    /// same degree, knots and weights, its control points carried by `t`; with the
    /// bound on how far any of its control points (so any of its points: with positive
    /// weights the curve is their convex combination) lies from the exact image. Each
    /// coordinate of a carried point is its Euclidean point (one division by the
    /// weight) times a column of `t` summed (three products, three sums), weighted again
    /// and divided once more where the curve is evaluated: `gamma_9` of the sizes of its
    /// terms, doubled from a coordinate to the vector (`sqrt 3 < 2`).
    ///
    /// # Errors
    ///
    /// `InvalidInput` for a map not proved regular ([`Transform::is_regular`] at ratio
    /// 0: a singular map flattens the curve), a curve not of dimension 3, or a weight
    /// not finite and positive; those of [`BSplineCurve::canonical`],
    /// [`BSplineCurve::create_canonical`] and the carrying.
    pub fn affine_image(&self, t: &Transform) -> Result<(Self, f64)> {
        if !t.is_regular(0.0).is_yes() {
            return Err(SolidError::invalid_input(
                OP,
                "the map is not proved regular",
            ));
        }
        let can = self.canonical()?;
        if can.dim != 3 {
            return Err(SolidError::invalid_input(OP, "the curve is not 3D"));
        }
        if !can.weights.iter().all(|w| w.is_finite() && *w > 0.0) {
            return Err(SolidError::invalid_input(
                OP,
                "a weight not finite and positive",
            ));
        }
        let [x, y, z, w] = t.m;
        let mut bound = 0.0_f64;
        for &p in &can.control_points {
            // Each coordinate's terms: the rows' entries in its column.
            for ((mx, my), (mz, mw)) in x.iter().zip(&y).zip(z.iter().zip(&w)).take(3) {
                let size = (mx * p.x).abs() + (my * p.y).abs() + (mz * p.z).abs() + mw.abs();
                bound = bound.max(gamma(9) * size);
            }
        }
        // A plain copy of the curve's numbers, then carried by the kernel's matrix
        // (column `j` of `t`'s linear part and translation as row `j`).
        let data = CanonicalData {
            dim: 3,
            degree: can.degree,
            control_points: &can.control_points,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &can.knot_multiplicities,
            knots: &can.knots,
            knot_type: KnotType::Unspecified,
            weights: (!can.weights.is_empty()).then_some(can.weights.as_slice()),
            trim: None,
        };
        let mut image = Self::create_canonical(&data)?;
        let matrix = matrix_of(&[
            [x[0], y[0], z[0], w[0]],
            [x[1], y[1], z[1], w[1]],
            [x[2], y[2], z[2], w[2]],
            [x[3], y[3], z[3], w[3]],
        ])?;
        image.get_or_create_gw_nurb()?.transform(&matrix)?;
        Ok((image, 2.0 * bound))
    }
}

#[cfg(test)]
#[path = "affine_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
