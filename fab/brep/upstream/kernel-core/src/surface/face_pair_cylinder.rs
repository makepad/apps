//! Facing cylinders: whether two cylindrical faces look at each other across material (the two
//! sides of a tube's wall, or of a rounded bend), how thick the wall is, and the cylinder halfway
//! between them. The round counterpart of [`face_pair`](crate::surface::face_pair).
//!
//! A face's cylinder is given by a point on its axis, the axis direction, the radius, and which
//! way the face's material lies: toward the axis (the outside of a tube or a boss) or away from
//! it (a bore, the inside of a tube). Two cylinders face each other across material when they
//! share one axis (parallel within the kernel's angular tolerance, and the second axis passing
//! within its zone tolerance of the first axis's point, where the shared axis is reported), the
//! outer one has its material toward the axis and the inner one away from it,
//! so that the material lies between them, and their radii differ by more than the zone
//! tolerance. A pair whose material lies the same way on both (two outsides, two bores) bounds a
//! solid or air, not a wall.
//!
//! Also the small readings an application needs about one such face: which side its material
//! lies on ([`material_toward_axis`]), the directions that stay on it from one of its points
//! ([`round_directions`]), the directions that stay inside the wall between two such faces
//! ([`wall_steps`]), and one cylinder's axial range in another's coordinates ([`axial_range_in`]).
//!
//! Not upstream: no counterpart in SMLib. Deviations: none. No recursion.

use crate::error::{Result, SolidError};
use crate::geom::vector3d::{Point3, Vec3};
use crate::kernel::Kernel;
use crate::math::det;

const OP: &str = "surface::face_pair_cylinder::facing_cylinders";

/// A cylindrical face's cylinder.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CylinderFace {
    /// A point on the axis.
    pub axis_point: Point3,
    /// The axis direction (any nonzero length).
    pub axis: Vec3,
    /// The radius (positive).
    pub radius: f64,
    /// Whether the face's material lies toward the axis (the outside of a tube) and not away
    /// from it (a bore).
    pub material_toward_axis: bool,
}

/// Two cylinders that face each other across material.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FacingCylinders {
    /// The wall's thickness: the outer radius less the inner. Always greater than the kernel's
    /// zone tolerance.
    pub thickness: f64,
    /// The radius of the cylinder halfway between them.
    pub mid_radius: f64,
    /// A point on the shared axis (the first cylinder's).
    pub axis_point: Point3,
    /// The shared axis's unit direction (the first cylinder's).
    pub axis: Vec3,
}

fn finite(v: Vec3) -> bool {
    v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
}

/// Whether `a` and `b` face each other across material, and if so across how much. `Ok(None)` is
/// an answer, not a failure: the axes differ, or the material lies the same way on both, or the
/// radii are within the zone tolerance of each other.
///
/// # Errors
/// [`SolidError::InvalidInput`] for a point, axis or radius that is not finite, a radius that is
/// not positive, or an axis of zero length.
pub fn facing_cylinders(
    kernel: &Kernel,
    a: &CylinderFace,
    b: &CylinderFace,
) -> Result<Option<FacingCylinders>> {
    let bad = |reason| SolidError::InvalidInput {
        operation: OP,
        reason,
    };
    for c in [a, b] {
        if !(finite(c.axis_point) && finite(c.axis) && c.radius.is_finite()) {
            return Err(bad("a cylinder's point, axis and radius must be finite"));
        }
        if c.radius <= 0.0 {
            return Err(bad("a cylinder's radius must be positive"));
        }
    }
    let (ua, ub) = (a.axis.unitize()?, b.axis.unitize()?);
    let tol = kernel.tolerances;
    // One axis: parallel within the angular tolerance, and the second axis line through the first
    // axis's point (the shared axis reported), whichever point represents the second axis.
    if ua.cross(ub).length() > det::sin(tol.ang_tol_rad()) {
        return Ok(None);
    }
    if (a.axis_point - b.axis_point).cross(ub).length() > tol.zone_tol_3d {
        return Ok(None);
    }
    // The material lies between them when the outer has it toward the axis and the inner away.
    let (outer, inner) = match (a.material_toward_axis, b.material_toward_axis) {
        (true, false) => (a, b),
        (false, true) => (b, a),
        _ => return Ok(None),
    };
    let thickness = outer.radius - inner.radius;
    if thickness <= tol.zone_tol_3d {
        return Ok(None);
    }
    Ok(Some(FacingCylinders {
        thickness,
        mid_radius: inner.radius + (thickness * 0.5),
        axis_point: a.axis_point,
        axis: ua,
    }))
}

/// Whether a cylindrical face's material lies toward its axis, read at one `point` of the face
/// from the face's `outward` normal there: the normal points away from the axis exactly when the
/// material lies toward it (the outside of a tube), and toward the axis on a bore. The point's
/// part at right angles to the axis is the direction away from the axis; the answer is whether
/// the normal has a positive part along it.
///
/// # Errors
/// [`SolidError::InvalidInput`] for a point or vector that is not finite, an axis or normal of
/// zero length, or a point on the axis (where no direction is away from it).
pub fn material_toward_axis(
    axis_point: Point3,
    axis: Vec3,
    point: Point3,
    outward: Vec3,
) -> Result<bool> {
    let bad = |reason| SolidError::InvalidInput {
        operation: "surface::face_pair_cylinder::material_toward_axis",
        reason,
    };
    if !(finite(axis_point) && finite(axis) && finite(point) && finite(outward)) {
        return Err(bad("the axis, point and normal must be finite"));
    }
    let u = axis.unitize()?;
    if outward.length_squared() < crate::math::EFF_ZERO_SQ {
        return Err(bad("the normal must not be of zero length"));
    }
    let from = point - axis_point;
    let away = from - (u * from.dot(u));
    if away.length_squared() < crate::math::EFF_ZERO_SQ {
        return Err(bad("the point lies on the axis"));
    }
    Ok(outward.dot(away) > 0.0)
}

/// The unit directions to step along from a point of a cylindrical face to stay on the face:
/// along the axis both ways, then round it both ways, where `along` is the direction of a curve on
/// the face through the point (an edge's tangent). The face's tangent plane there holds the axis
/// and the direction round it, so the round one is `along` with its part along the axis taken
/// away, made unit. When the curve runs along the axis (that remainder shorter than a billionth
/// of `along`) no direction round the axis follows from it and only the two along the axis are
/// given.
///
/// # Errors
/// [`SolidError::InvalidInput`] for a vector that is not finite, or an axis of zero length.
pub fn round_directions(axis: Vec3, along: Vec3) -> Result<Vec<Vec3>> {
    if !(finite(axis) && finite(along)) {
        return Err(SolidError::InvalidInput {
            operation: "surface::face_pair_cylinder::round_directions",
            reason: "the axis and the curve's direction must be finite",
        });
    }
    let u = axis.unitize()?;
    // The unit direction, so neither the projection overflows nor the remainder underflows.
    let Some((_, along)) = along.length_and_unit() else {
        return Ok(vec![u, -u]);
    };
    let round = along - (u * along.dot(u));
    if round.length() <= 1e-9 {
        return Ok(vec![u, -u]);
    }
    let round = round.unitize()?;
    Ok(vec![u, -u, round, -round])
}

/// The unit directions to step along from a point inside a round wall (the material between two
/// coaxial cylindrical faces) to keep, to first order, its distance from the axis: along the axis
/// both ways, then round it both ways. `across` points from the point across the wall, at right
/// angles to the axis (toward a face's nearest point): the direction round the axis is the unit
/// axis crossed with it, made unit. A vector is made unit by dividing it by its length, which must
/// be finite and more than a billionth ([`UNIT_MIN`]).
///
/// # Errors
/// [`SolidError::InvalidInput`] for a vector that is not finite, an axis no longer than
/// [`UNIT_MIN`], or an `across` that runs along the axis (their cross product no longer than it),
/// where no direction round the axis follows.
pub fn wall_steps(axis: Vec3, across: Vec3) -> Result<[Vec3; 4]> {
    let bad = |reason| SolidError::InvalidInput {
        operation: "surface::face_pair_cylinder::wall_steps",
        reason,
    };
    if !(finite(axis) && finite(across)) {
        return Err(bad(
            "the axis and the direction across the wall must be finite",
        ));
    }
    let unit = |v: Vec3| {
        let length = v.length();
        (length > UNIT_MIN && length.is_finite()).then(|| v / length)
    };
    let u = unit(axis).ok_or_else(|| bad("the axis must not be of zero length"))?;
    let round = unit(u.cross(across))
        .ok_or_else(|| bad("the direction across the wall must not run along the axis"))?;
    Ok([u, -u, round, -round])
}

/// The shortest vector [`wall_steps`] makes unit (mm): a billionth.
pub const UNIT_MIN: f64 = 1e-9;

/// The axial range `range` of cylinder `b` (distances from its axis point along its unit axis)
/// read in cylinder `a`'s axial coordinates (distances from `a`'s axis point along `a`'s unit
/// axis), low end first. A coordinate `x` on `b`'s axis is the point `pb + x·ub`; its coordinate
/// on `a`'s axis is `(pb + x·ub − pa)·ua = shift + x·turn`, with `shift = (pb − pa)·ua` and
/// `turn = ub·ua` (±1 for one axis run either way). The radii and the material's sides play no
/// part.
///
/// # Errors
/// [`SolidError::InvalidInput`] for an axis point, axis or range end that is not finite, or an
/// axis of zero length.
pub fn axial_range_in(a: &CylinderFace, b: &CylinderFace, range: [f64; 2]) -> Result<[f64; 2]> {
    let [lo, hi] = range;
    if !(finite(a.axis_point)
        && finite(a.axis)
        && finite(b.axis_point)
        && finite(b.axis)
        && lo.is_finite()
        && hi.is_finite())
    {
        return Err(SolidError::InvalidInput {
            operation: "surface::face_pair_cylinder::axial_range_in",
            reason: "the axis points, axes and range must be finite",
        });
    }
    let (ua, ub) = (a.axis.unitize()?, b.axis.unitize()?);
    let shift = (b.axis_point - a.axis_point).dot(ua);
    let turn = ub.dot(ua);
    let ends = [shift + (lo * turn), shift + (hi * turn)];
    Ok([ends[0].min(ends[1]), ends[0].max(ends[1])])
}

#[cfg(test)]
#[path = "face_pair_cylinder_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
