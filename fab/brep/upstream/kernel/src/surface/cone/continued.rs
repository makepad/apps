//! A cone or cylinder continued naturally past one side of a face's parameter box: the
//! analytic itself over a wider STEP domain, so a sheet extended past a side keeps its kind.
//!
//! Not upstream: SolidCraft's composition (`cone_continued`), moved into the kernel so the
//! modelling layer computes no geometry (docs/layers.md §1). It is an exact class at bound 0
//! (owner rule 13564): the result is a [`Cone`] with the source's placement, radius and
//! semi-angle (its label), and its NURBS form is proved on that one implicit surface
//! ([`AnalyticSupport::check`]); a continuation is refused unless both hold.
//!
//! Deviations: none (no upstream counterpart). No recursion.

use crate::error::{Result, SolidError};
use crate::geom::extent2d::Extent2d;
use crate::kernel::Kernel;
use crate::math::det;
use crate::nurbs::math::gamma;
use crate::surface::cone::Cone;
use crate::surface::continued::{at_most_a_turn, step_rows, widen};
use crate::surface::extend::ExtendRefusal;
use crate::surface::implicit::AnalyticSupport;
use crate::surface::side::BoxSide;
use crate::surface::surface::Surface;

const OP: &str = "surface::cone::Cone::continued";

impl Cone {
    /// The cone continued naturally `distance` past side `side` of the face box `dom` (in the
    /// cone's NURBS parameters): its STEP domain widened at that side, by the angle
    /// `distance / r` (degrees) where the side runs along the axis (`r` the radius at the
    /// side's middle), or by the height `distance cos(semi-angle)` where it runs round it
    /// (so the slant length added is `distance`). The rest of the domain is `dom`'s.
    ///
    /// Which STEP coordinate the side holds constant follows from the parametrisation (the
    /// NURBS u is the height when the cone's uv is swapped), not from a measurement. A
    /// sweep that comes out over a turn by no more than the rounding of the sum is a full
    /// turn.
    ///
    /// # Errors
    ///
    /// `InvalidInput` for a distance not finite and positive, a side along the axis at a
    /// radius not positive, a sweep proved over a turn, a height past the apex (from
    /// [`Cone::adjust_step_uv_domain`]), or a result whose label or NURBS form is not the
    /// source's surface; those of the parameter conversions and of
    /// [`AnalyticSupport::check`].
    pub fn continued(
        &self,
        k: &Kernel,
        dom: &Extent2d,
        side: BoxSide,
        distance: f64,
    ) -> Result<Self> {
        if !(distance.is_finite() && distance > 0.0) {
            return Err(SolidError::invalid_input(
                OP,
                "the distance is not finite and positive",
            ));
        }
        // the source an exact class first: a form moved off its label is refused, not remade
        AnalyticSupport::check(k, &Surface::from(self.clone()))?;
        let step = |uv| self.convert_uv_from_nurbs_to_step(k, uv);
        let swap = self.canonical().swap_uv;
        let rows = step_rows(&step, dom, side, swap)?;
        let (mut angle, mut height) = (rows.sweep, rows.generator);
        // the side holds the NURBS u constant for a u side; that is the height when swapped
        let in_height = side.is_u() == swap;
        if in_height {
            let theta = self.semi_angle_deg().to_radians();
            let old = height;
            let high = widen(&mut height, rows.at, distance * det::cos(theta));
            // not past the apex, proved: the radius at both ends above its rounding (`base +
            // tan h`: the product and sum's, gamma_8, and the tangent's own error from the
            // angle's rounding to radians, (1 + tan^2) |d theta| |h|, d theta a few ulps of it)
            let tan = det::tan(theta);
            let rounding = |h: f64| {
                gamma(8) * (self.radius(0.0).abs() + (tan * h).abs())
                    + (1.0 + tan * tan) * gamma(4) * theta.abs() * h.abs()
            };
            let past = height.iter().any(|&h| {
                let r = self.radius(h);
                r.is_nan() || r <= rounding(h)
            });
            if past {
                // the slant length from the side to where the radius meets twice its rounding,
                // the radius shrinking by |sin(theta)| per unit of slant (theta < 0 narrows upward)
                let end = if high { old[1] } else { old[0] };
                let room = (self.radius(end) - 2.0 * rounding(end)) / det::sin(theta).abs();
                return Err(SolidError::ExtendRefused {
                    operation: OP,
                    refusal: ExtendRefusal::PastApex,
                    distance: (room > 0.0).then_some(room * (1.0 - gamma(8))),
                });
            }
        } else {
            let r = self.radius(rows.mid.y);
            if r.is_nan() || r <= 0.0 {
                return Err(SolidError::invalid_input(
                    OP,
                    "the side runs along the axis at a radius not positive",
                ));
            }
            let old = angle;
            let high = widen(&mut angle, rows.at, (distance / r).to_degrees());
            at_most_a_turn(&mut angle, old, high, r, OP)?;
        }
        let wider = Extent2d::from_bounds(angle[0], height[0], angle[1], height[1]);
        let mut cone = self.clone();
        cone.adjust_step_uv_domain(k, &wider)?;
        // bound 0: the source's label, and the result's form on its implicit surface
        let was = AnalyticSupport::of(&Surface::from(self.clone()));
        let now = AnalyticSupport::check(k, &Surface::from(cone.clone()))?;
        if was != Some(now) {
            return Err(SolidError::invalid_input(
                OP,
                "the continuation is not the source's surface",
            ));
        }
        Ok(cone)
    }
}

#[cfg(test)]
#[path = "continued_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
