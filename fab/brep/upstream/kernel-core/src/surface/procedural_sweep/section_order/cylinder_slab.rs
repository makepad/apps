//! Ray intersections with the retained cylinder placement over a finite axial slab.

use crate::blend::fillet_section::interval::box3::{boxed, cross, dot, norm, scale, subtract};
use crate::blend::fillet_section::interval::Ivl;
use crate::geom::axis2_placement::Axis2Placement;
use crate::math::Vec3;

/// Where the cylindrical support meets a ray transverse to the screw axis.
/// The bounds cover every azimuth, height and nominal radius in the supplied slab.
pub struct CylinderSlab {
    /// Distance from the screw axis.
    pub radius: Ivl,
    /// Derivative with respect to the nominal cylinder radius.
    pub radius_by_cylinder_radius: Ivl,
    /// Upper bound on the magnitude of the derivative with respect to azimuth.
    pub radius_by_angle: f64,
    /// Upper bound on the magnitude of the derivative with respect to axial height.
    pub radius_by_height: f64,
}

/// Enclose the unique positive ray intersection on a cylindrical support.
/// The placement need not be orthonormal or exactly parallel to the screw axis.
/// This bounds the continued cylinder; callers must prove finite trim coverage.
pub fn slab_cylinder_band(
    placement: &Axis2Placement,
    origin: Vec3,
    axis: Vec3,
    height: Ivl,
    cylinder_radius: Ivl,
) -> Option<CylinderSlab> {
    if !height.is_finite() || !cylinder_radius.is_finite() || cylinder_radius.lo <= 0.0 {
        return None;
    }
    let (centre, x, y) = placement.canonical();
    let x = boxed(x.to_array());
    let y = boxed(y.to_array());
    let z = boxed(placement.z_axis().to_array());
    // The first two rows L of the inverse of [x y z] recover the exact
    // circle coordinates from a world point, including a non-unit x or y.
    let yz = cross(y, z);
    let zx = cross(z, x);
    let determinant = dot(x, yz);
    if !determinant.is_finite() || determinant.mig() == 0.0 {
        return None;
    }
    let inverse_determinant = Ivl::from(1.0) / determinant;
    let [u, v] = [yz, zx].map(|row| scale(row, inverse_determinant));
    let axis = boxed(axis.to_array());
    let length = norm(axis);
    if !length.is_finite() || length.lo <= 0.0 {
        return None;
    }
    let axis = scale(axis, Ivl::from(1.0) / length);
    let centre_delta = subtract(boxed(origin.to_array()), boxed(centre.to_array()));
    let drift = [dot(u, axis), dot(v, axis)];
    let intercept = [dot(u, centre_delta), dot(v, centre_delta)];
    let sum_squares = |[a, b]: [Ivl; 2]| (a.square() + b.square()).sqrt();
    let centre_distance = Ivl::from(
        sum_squares([
            intercept[0] + drift[0] * height,
            intercept[1] + drift[1] * height,
        ])
        .hi,
    );

    // On the screw's transverse unit circle, P = I - k k^T is the identity.
    // The Frobenius norm of L^T L - P bounds the change in squared length and
    // the mixed term e^T L^T L e' for an orthonormal azimuth ray and tangent.
    let mut defect_squared = Ivl::from(0.0);
    for (i, ((ui, vi), ki)) in u.into_iter().zip(v).zip(axis).enumerate() {
        for (j, ((uj, vj), kj)) in u.into_iter().zip(v).zip(axis).enumerate() {
            let identity = Ivl::from(f64::from(i == j));
            let defect = ui * uj + vi * vj - (identity - ki * kj);
            defect_squared = defect_squared + defect.square();
        }
    }
    let defect = Ivl::from(defect_squared.sqrt().hi);
    let ray_scale = (Ivl::from(1.0) + Ivl::new(-defect.hi, defect.hi)).sqrt();
    if !ray_scale.is_finite() || ray_scale.lo <= 0.0 || centre_distance.hi >= cylinder_radius.lo {
        return None;
    }

    // Write |q + r w| = R, with q = L(o - c + h k), w = L e. The origin of
    // the ray is strictly inside the cylinder. The positive root has
    // derivative R/(|w| sqrt(R² - |q|² + (q·w/|w|)²)) with respect to R.
    let radius = (cylinder_radius + Ivl::new(-centre_distance.hi, centre_distance.hi)) / ray_scale;
    let miss_ratio = centre_distance / Ivl::from(cylinder_radius.lo);
    let root_ratio = (Ivl::from(1.0) - miss_ratio.square()).sqrt();
    let radius_by_cylinder_radius = Ivl::new(
        (Ivl::from(1.0) / Ivl::from(ray_scale.hi)).lo,
        (Ivl::from(1.0) / (Ivl::from(ray_scale.lo) * root_ratio)).hi,
    );
    let radius_by_height = (sum_squares(drift) * radius_by_cylinder_radius).hi;
    let radius_by_angle = (radius * (centre_distance * Ivl::from(ray_scale.hi) + radius * defect)
        / (Ivl::from(ray_scale.lo) * Ivl::from(cylinder_radius.lo) * root_ratio))
        .hi;
    if !radius.is_finite()
        || radius.lo <= 0.0
        || !radius_by_cylinder_radius.is_finite()
        || !radius_by_height.is_finite()
        || !radius_by_angle.is_finite()
    {
        return None;
    }
    Some(CylinderSlab {
        radius,
        radius_by_cylinder_radius,
        radius_by_angle,
        radius_by_height,
    })
}

#[cfg(test)]
#[path = "cylinder_slab_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
