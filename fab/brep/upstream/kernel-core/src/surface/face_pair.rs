//! Facing planes: whether two planar faces look at each other across material, how far apart
//! they are, and the plane halfway between them. The geometry under a mid-surface of a thin
//! wall (the face pairing of a wall's two sides).
//!
//! A face's plane is given as a point on it and its outward unit normal, as the face's side of
//! its shell has it. Two planes face each other across material when their outward normals run
//! opposite ways (within the kernel's angular tolerance, [`Tolerances::ang_tol_rad`]) and each
//! lies behind the other: the material is between them, so the outward normals point away from
//! each other. Planes whose outward normals point toward each other bound air, not a wall, and
//! two planes at the same place bound nothing between them: neither pairs.
//!
//! The thickness is measured along the first plane's normal from its point to where that line
//! meets the second plane (so any point of the second plane gives it), and the plane halfway
//! is parallel to it. That is exact when the planes are parallel and stands within the angular
//! tolerance's error otherwise; a pair tilted past the tolerance (a drafted wall) is not paired
//! here: [`drafted_planes`] gives its bisector.
//!
//! Drafted planes: two planes whose outward normals point apart but are tilted past the angular
//! tolerance (a moulded or cast wall, its sides drafted). The plane halfway between them is their
//! bisector: the points as far behind one as behind the other, through the line the two planes
//! meet in. With `da` and `db` how far a point stands in front of each plane (negative behind
//! it), the bisector is `da = db`, the plane with normal `ua - ub` (the two unit outward normals),
//! and the wall's thickness at a point is the length of the bisector's normal line through it
//! between the two planes, `-(da + db) / cos(draft / 2)`: positive where the point lies behind
//! both (in the wall), zero on the line they meet in. Exact: every quantity is a closed form of
//! the two planes. Whether the material is between them where the faces overlap is the caller's
//! to read from the thickness at the overlap's points.
//!
//! Not upstream: no counterpart in SMLib. Deviations: none. No recursion.
//!
//! [`Tolerances::ang_tol_rad`]: crate::kernel::Tolerances::ang_tol_rad

use crate::error::{Result, SolidError};
use crate::geom::vector3d::{Point3, Vec3};
use crate::kernel::Kernel;
use crate::math::det;

const OP: &str = "surface::face_pair::facing_planes";

/// A planar face's plane: a point on it and the face's outward normal (any nonzero length).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutwardPlane {
    /// A point on the plane.
    pub point: Point3,
    /// The face's outward normal, as its shell has the face's side.
    pub outward: Vec3,
}

/// Two planes that face each other across material.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FacingPlanes {
    /// The distance between the planes, along the first plane's normal: the wall's thickness.
    /// Always greater than the kernel's zone tolerance.
    pub thickness: f64,
    /// A point on the plane halfway between them.
    pub mid_point: Point3,
    /// The unit normal of the first plane: the halfway plane's side toward the first plane.
    pub toward_first: Vec3,
}

fn finite(v: Vec3) -> bool {
    v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
}

/// Whether `a` and `b` face each other across material, and if so across how much.
///
/// `Ok(None)` is an answer, not a failure: the planes are not opposite within the angular
/// tolerance, or bound air, or are no farther apart than the zone tolerance.
///
/// # Errors
/// [`SolidError::InvalidInput`] for a point or normal that is not finite, or a normal of zero
/// length.
pub fn facing_planes(
    kernel: &Kernel,
    a: &OutwardPlane,
    b: &OutwardPlane,
) -> Result<Option<FacingPlanes>> {
    if !(finite(a.point) && finite(b.point) && finite(a.outward) && finite(b.outward)) {
        return Err(SolidError::InvalidInput {
            operation: OP,
            reason: "a plane's point and normal must be finite",
        });
    }
    let (ua, ub) = (a.outward.unitize()?, b.outward.unitize()?);
    // Opposite normals: pointing apart, and the sine of the angle between them within tolerance.
    let tol = kernel.tolerances;
    if ua.dot(ub) >= 0.0 || ua.cross(ub).length() > det::sin(tol.ang_tol_rad()) {
        return Ok(None);
    }
    // How far behind `a.point`, along `ua`, the normal line through it meets `b`'s plane:
    // `(a.point - t ua - b.point) . ub = 0` gives `t = (a.point - b.point) . ub / (ua . ub)`,
    // whichever point represents `b`. Positive when `b` lies behind `a`: the material is between
    // them. `ua . ub` is below `-cos(ang_tol)` here, so the division is safe.
    let thickness = a.point.distance_along(b.point, ub) / ua.dot(ub);
    if thickness <= tol.zone_tol_3d {
        return Ok(None);
    }
    Ok(Some(FacingPlanes {
        thickness,
        mid_point: a.point - (ua * (thickness * 0.5)),
        toward_first: ua,
    }))
}

const DRAFT_OP: &str = "surface::face_pair::drafted_planes";

/// Two planes whose outward normals point apart, tilted past the angular tolerance: a drafted
/// wall's two sides, and the plane halfway between them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DraftedPlanes {
    /// The angle between the two planes (radians), more than the angular tolerance and less than
    /// a right angle.
    pub draft: f64,
    /// The same angle in degrees.
    pub draft_degrees: f64,
    /// The bisector: a point on it (the first plane's point dropped onto it) and its unit normal,
    /// toward the first plane's side.
    pub bisector: OutwardPlane,
    /// A frame in the bisector: the unit direction of the line the two planes meet in, and the
    /// unit direction at right angles to it in the bisector, so that `x` cross `y` is the
    /// bisector's normal.
    pub x: Vec3,
    /// See `x`.
    pub y: Vec3,
}

fn check_planes(op: &'static str, a: &OutwardPlane, b: &OutwardPlane) -> Result<(Vec3, Vec3)> {
    if !(finite(a.point) && finite(b.point) && finite(a.outward) && finite(b.outward)) {
        return Err(SolidError::InvalidInput {
            operation: op,
            reason: "a plane's point and normal must be finite",
        });
    }
    Ok((unit_normal(op, a.outward)?, unit_normal(op, b.outward)?))
}

/// `n`'s unit direction: as [`Vec3::unitize`] gives it for a normal of ordinary length, and
/// scaled before it is measured otherwise, so a finite normal whose squared length is past the
/// representable range (or below it) still gives its direction; one of zero length is refused.
pub(crate) fn unit_normal(op: &'static str, n: Vec3) -> Result<Vec3> {
    let squared = n.length_squared();
    if squared.is_finite() && squared >= crate::math::EFF_ZERO_SQ {
        return n.unitize();
    }
    n.length_and_unit()
        .map(|(_, u)| u)
        .ok_or(SolidError::InvalidInput {
            operation: op,
            reason: "a normal must not be of zero length",
        })
}

/// The bisector of `a` and `b` when their outward normals point apart (the angle between the
/// planes under a right angle) and are tilted past the kernel's angular tolerance.
///
/// `Ok(None)` is an answer, not a failure: the planes are parallel within the angular tolerance
/// (see [`facing_planes`]), or their normals do not point apart. Whether material lies between
/// them is read with [`drafted_thickness`] at the points where the faces overlap.
///
/// # Errors
/// [`SolidError::InvalidInput`] for a point or normal that is not finite, or a normal of zero
/// length.
pub fn drafted_planes(
    kernel: &Kernel,
    a: &OutwardPlane,
    b: &OutwardPlane,
) -> Result<Option<DraftedPlanes>> {
    let (ua, ub) = check_planes(DRAFT_OP, a, b)?;
    let cross = ua.cross(ub);
    let sine = cross.length();
    if ua.dot(ub) >= 0.0 || sine <= det::sin(kernel.tolerances.ang_tol_rad()) {
        return Ok(None);
    }
    // `ua - ub` is at least sqrt 2 long here (the normals point apart), so both unitize.
    let m = (ua - ub).unitize()?;
    let x = cross.unitize()?;
    let y = m.cross(x);
    // The bisector `da = db` is `p . (ua - ub) = pa . ua - pb . ub`. Its point nearest `pa`,
    // `pa + t m`, has `t |ua - ub| = (pa - pb) . ub`: read from `pa`, so neither point's distance
    // from the origin enters (two planes far out with one point give that point).
    let along = a.point.distance_along(b.point, ub) / (ua - ub).length();
    let point = a.point + (m * along);
    if !finite(point) {
        return Err(SolidError::InvalidInput {
            operation: DRAFT_OP,
            reason: "the bisector's point is past the representable range",
        });
    }
    let draft = det::atan2(sine, -ua.dot(ub));
    Ok(Some(DraftedPlanes {
        draft,
        draft_degrees: draft * 180.0 / crate::math::PI,
        bisector: OutwardPlane { point, outward: m },
        x,
        y,
    }))
}

/// The thickness of the drafted wall between `a` and `b` at each of `points`: the length of the
/// bisector's normal line through the point between the two planes, positive where the point
/// lies behind both planes (in the wall), negative in front of both, zero on the line they meet
/// in. A sheet's corners on the bisector give the wall's thickness there.
///
/// # Errors
/// [`SolidError::InvalidInput`] for a plane or point that is not finite, a normal of zero length,
/// more than [`crate::surface::mid_sheet::MAX_POINTS`] points, planes that are not drafted
/// ([`drafted_planes`] answers `None`), or a thickness past the representable range (a point far
/// from planes far from it).
pub fn drafted_thickness(
    kernel: &Kernel,
    a: &OutwardPlane,
    b: &OutwardPlane,
    points: &[Point3],
) -> Result<Vec<f64>> {
    const OP: &str = "surface::face_pair::drafted_thickness";
    if points.len() > crate::surface::mid_sheet::MAX_POINTS {
        return Err(SolidError::InvalidInput {
            operation: OP,
            reason: "too many points",
        });
    }
    if !points.iter().all(|p| finite(*p)) {
        return Err(SolidError::InvalidInput {
            operation: OP,
            reason: "every point must be finite",
        });
    }
    let Some(d) = drafted_planes(kernel, a, b)? else {
        return Err(SolidError::InvalidInput {
            operation: OP,
            reason: "the two planes are not drafted: parallel, or their normals do not point apart",
        });
    };
    let (ua, ub) = check_planes(OP, a, b)?;
    // `cos(draft / 2)`: the bisector's normal against the first plane's, above cos 45 degrees.
    let half_cos = d.bisector.outward.dot(ua);
    points
        .iter()
        .map(|p| {
            let t = -(p.distance_along(a.point, ua) + p.distance_along(b.point, ub)) / half_cos;
            if t.is_finite() {
                Ok(t)
            } else {
                Err(SolidError::InvalidInput {
                    operation: OP,
                    reason: "a point's thickness is past the representable range",
                })
            }
        })
        .collect()
}

/// How the thickness of the drafted wall between `a` and `b` changes across its bisector: the
/// gradient of [`drafted_thickness`] (mm per mm). It lies in the bisector, square to the line the
/// two planes meet in, pointing away from it, and is `2 tan(draft / 2)` long: the thickness at
/// a point `p` of the bisector is the thickness at any other, `q`, plus this vector's dot with
/// `p - q`. With the mean over a sheet and the sheet's centroid, where the mean holds, it gives
/// the thickness everywhere on the sheet.
///
/// # Errors
/// [`SolidError::InvalidInput`] for a plane that is not finite, a normal of zero length, or
/// planes that are not drafted ([`drafted_planes`] answers `None`).
pub fn drafted_thickness_gradient(
    kernel: &Kernel,
    a: &OutwardPlane,
    b: &OutwardPlane,
) -> Result<Vec3> {
    const OP: &str = "surface::face_pair::drafted_thickness_gradient";
    let Some(d) = drafted_planes(kernel, a, b)? else {
        return Err(SolidError::InvalidInput {
            operation: OP,
            reason: "the two planes are not drafted: parallel, or their normals do not point apart",
        });
    };
    let (ua, ub) = check_planes(OP, a, b)?;
    // The thickness is -(p . ua + p . ub) / cos(draft / 2) plus a constant: its gradient is
    // -(ua + ub) / cos(draft / 2), square to the bisector's normal ua - ub.
    let half_cos = d.bisector.outward.dot(ua);
    Ok((ua + ub) * (-1.0 / half_cos))
}

/// How far apart a drafted wall's region and a neighbour's can stand where they only touch, as
/// a mid-sheet reads them (mm): its region is its faces seen along its bisector's normal, which
/// stands off a neighbour's, seen along its own, by up to half its thickness times
/// tan(draft / 2). Counted generously as `thickest` times the draft (radians) over 2, which is
/// more than that for every draft a wall pairs across.
///
/// # Errors
/// [`SolidError::InvalidInput`] for a thickness or draft that is not finite or is negative.
pub fn drafted_contact_offset(thickest: f64, draft_degrees: f64) -> Result<f64> {
    if !(thickest.is_finite()
        && draft_degrees.is_finite()
        && thickest >= 0.0
        && draft_degrees >= 0.0)
    {
        return Err(SolidError::InvalidInput {
            operation: "surface::face_pair::drafted_contact_offset",
            reason: "the thickness and the draft must be finite and not negative",
        });
    }
    Ok(thickest * (draft_degrees * crate::math::PI / 180.0) * 0.5)
}

/// `plane` moved `by` behind itself, against its outward normal (a negative `by` moves it in
/// front): the face of a wall's material `by` in from that face.
///
/// # Errors
/// [`SolidError::InvalidInput`] for a plane or distance that is not finite, or a normal of zero
/// length.
pub fn inset(plane: &OutwardPlane, by: f64) -> Result<OutwardPlane> {
    if !(finite(plane.point) && finite(plane.outward) && by.is_finite()) {
        return Err(SolidError::InvalidInput {
            operation: "surface::face_pair::inset",
            reason: "the plane and the distance must be finite",
        });
    }
    let n = unit_normal("surface::face_pair::inset", plane.outward)?;
    let point = plane.point - (n * by);
    if !finite(point) {
        return Err(SolidError::InvalidInput {
            operation: "surface::face_pair::inset",
            reason: "the moved plane's point is past the representable range",
        });
    }
    Ok(OutwardPlane { point, outward: n })
}

#[cfg(test)]
#[path = "face_pair_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
