//! A ray against a cylinder in closed form: the crossings of a line with the cylinder's
//! implicit form `|w - (w . Z) Z| = r`, for the topology solver's ray fire
//! (`SmTLSPointFace::SolveIt` with `SmRayfire`), which otherwise runs the general
//! line-surface solve ([`crate::surface::surface::Surface::global_line_intersect`]) on the
//! cylinder's net.
//!
//! Not upstream. The answer is the general solve's to rounding: the same crossings, at the
//! same line parameters and surface parameters up to the last digits. Every case where
//! rounding could change which crossings are reported is handed back to the general
//! solve ([`CylinderRay::Undecided`]): a line nearly along the axis, a line grazing the
//! cylinder, a crossing near the ray's start or near a side of the face's parameter box,
//! and any cylinder whose frame or parameterisation the closed form does not reproduce to
//! `1e-9` of its size.
//!
//! Deviations: none (no upstream counterpart). No recursion.

use crate::geom::extent2d::Extent2d;
use crate::geom::vector2d::Point2;
use crate::geom::vector3d::{Point3, Vec3};
use crate::kernel::Kernel;
use crate::math::{det, PI};
use crate::surface::cone::Cone;

/// What [`Cone::ray_crossings`] found.
#[derive(Debug, Clone, PartialEq)]
pub enum CylinderRay {
    /// The crossings ahead of the ray's start inside the parameter box, nearest first,
    /// each `(t, uv)`: the line parameter and the cylinder's NURB parameters.
    Crossings(Vec<(f64, Point2)>),
    /// Rounding could change the answer here (or the surface is not a cylinder the closed
    /// form covers): the caller runs the general solve.
    Undecided,
}

/// The margin, in model units, inside which a crossing near the ray's start or a side of
/// the parameter box, or a line near tangency, is left to the general solve: far above
/// the closed form's rounding and above the solve's own tolerance band.
fn margin(distance_tolerance: f64, size: f64) -> f64 {
    16.0 * distance_tolerance + 1.0e-9 * size
}

impl Cone {
    /// The crossings of the ray `point + t direction` (`t > 0`) with this cylinder inside
    /// `uv_domain` (the face's box in the cylinder's NURB parameters), or
    /// [`CylinderRay::Undecided`] where the general solve must decide (module docs).
    /// `direction` need not be unit; `t` is in its units.
    #[must_use]
    pub fn ray_crossings(
        &self,
        k: &Kernel,
        uv_domain: &Extent2d,
        point: Point3,
        direction: Vec3,
        distance_tolerance: f64,
    ) -> CylinderRay {
        self.ray_crossings_or_none(k, uv_domain, point, direction, distance_tolerance)
            .unwrap_or(CylinderRay::Undecided)
    }

    fn ray_crossings_or_none(
        &self,
        k: &Kernel,
        uv_domain: &Extent2d,
        point: Point3,
        direction: Vec3,
        distance_tolerance: f64,
    ) -> Option<CylinderRay> {
        if !self.is_cylinder() || !self.rev.planar_generator || !distance_tolerance.is_finite() {
            return None;
        }
        let frame = &self.rev.position;
        let (x, y, z) = (frame.x_axis(), frame.y_axis(), frame.z_axis());
        let unit = |v: Vec3| (v.length() - 1.0).abs() <= 1.0e-12;
        let square =
            x.dot(y).abs() <= 1.0e-12 && x.dot(z).abs() <= 1.0e-12 && y.dot(z).abs() <= 1.0e-12;
        if !(unit(x) && unit(y) && unit(z) && square) {
            return None;
        }
        let r = self.base_radius.abs();
        let speed = direction.length();
        if !(r > 0.0 && speed > 0.0 && r.is_finite() && speed.is_finite()) {
            return None;
        }
        let dir = direction / speed;
        let origin = frame.origin();
        let w = point - origin;
        let size = 1.0 + w.length() + r;
        let m = margin(distance_tolerance, size);
        if m >= 0.25 * r {
            return None;
        }

        // the line across the axis: w_p + s d_p, s along the unit direction
        let dp = dir - dir.dot(z) * z;
        let wp = w - w.dot(z) * z;
        let a = dp.dot(dp);
        // within about 1e-3 rad of the axis the crossings run far along it
        if a < 1.0e-6 {
            return None;
        }
        // the line's closest approach to the axis
        let s_mid = -wp.dot(dp) / a;
        let closest = wp + s_mid * dp;
        let h = det::sqrt(closest.dot(closest));
        if h > r + m {
            return Some(CylinderRay::Crossings(Vec::new()));
        }
        // grazing: the two crossings close together, or a touch within tolerance
        if r - h <= m || r - h <= 1.0e-3 * r {
            return None;
        }
        let half = det::sqrt((r - h) * (r + h) / a);
        let mut out = Vec::with_capacity(2);
        // the face's box in STEP parameters (angle in degrees, height)
        let lo = self
            .convert_uv_from_nurbs_to_step(k, uv_domain.min())
            .ok()?;
        let hi = self
            .convert_uv_from_nurbs_to_step(k, uv_domain.max())
            .ok()?;
        let (a_lo, a_hi) = (lo.x.min(hi.x), lo.x.max(hi.x));
        let (h_lo, h_hi) = (lo.y.min(hi.y), lo.y.max(hi.y));
        if !(a_lo.is_finite() && a_hi.is_finite() && h_lo.is_finite() && h_hi.is_finite()) {
            return None;
        }
        if a_hi - a_lo > 360.0 + 1.0e-9 {
            return None;
        }
        let m_deg = m / r * (180.0 / PI);
        for s in [s_mid - half, s_mid + half] {
            if s.abs() <= m {
                return None;
            }
            if s < 0.0 {
                continue;
            }
            let hit = point + s * dir;
            let d = hit - origin;
            let height = d.dot(z);
            if height < h_lo - m || height > h_hi + m {
                continue;
            }
            if height < h_lo + m || height > h_hi - m {
                return None;
            }
            let theta = det::atan2(d.dot(y), d.dot(x)) * (180.0 / PI);
            let theta = a_lo + (theta - a_lo).rem_euclid(360.0);
            if theta > a_hi + m_deg && theta < a_lo + 360.0 - m_deg {
                continue;
            }
            if theta < a_lo + m_deg || theta > a_hi - m_deg {
                return None;
            }
            let uv = self
                .convert_uv_from_step_to_nurbs(k, Point2::new(theta, height))
                .ok()?;
            // the parameterisation reproduces the crossing, or the general solve decides
            let back = self.evaluate_point(k, uv).ok()?;
            if back.distance(hit) > 1.0e-9 * size || !uv_domain.contains_point(uv, 0.0) {
                return None;
            }
            out.push((s / speed, uv));
        }
        Some(CylinderRay::Crossings(out))
    }
}

#[cfg(test)]
#[path = "ray_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
