//! A torus as a drawing view shows it: where its tube reads its radius true.
//!
//! Seen square to its axis, a torus shows its tube as a circle on each side of the axis: the
//! view's plane through the axis cuts the ring there, and each cut is a circle of the tube's
//! radius lying flat on the view. Any other view shows the tube as no circle.

use cad_values::Vec3;

use crate::vec_geom::Vec3Geom;

/// Why a view shows no tube circle of a torus ([`tube_centres`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoTubeCircle {
    /// The view leans to the torus's axis, or looks along it.
    Leans,
    /// The axis or the view's normal has no direction.
    NoDirection,
}

/// The centres of the two circles the tube of a torus (ring centre `center`, axis `axis`, ring
/// radius `major`) shows on a view with the unit normal `normal`: the first on the side
/// `normal × axis` points to, the second opposite it. The view must be square to the axis: the
/// normal and the axis may differ from square by a sine of `lean` at most.
///
/// # Errors
/// [`NoTubeCircle::Leans`] for a view not square to the axis; [`NoTubeCircle::NoDirection`] for an
/// axis or a normal that is no direction.
pub fn tube_centres(
    center: Vec3,
    axis: Vec3,
    major: f64,
    normal: Vec3,
    lean: f64,
) -> Result<[Vec3; 2], NoTubeCircle> {
    let axis = axis.normalized().ok_or(NoTubeCircle::NoDirection)?;
    let normal = normal.normalized().ok_or(NoTubeCircle::NoDirection)?;
    if normal.dot(axis).abs() > lean {
        return Err(NoTubeCircle::Leans);
    }
    let side = normal.cross(axis).normalized().ok_or(NoTubeCircle::Leans)?;
    Ok([center + side * major, center - side * major])
}

/// The four points of a torus (ring centre `center`, axis `axis`, ring radius `major`, tube radius
/// `minor`) whose tangent planes are square to `way`, a direction square to the axis (to a sine of
/// `lean`), each with how far it reaches along `way` from the centre, farthest first. They lie on
/// the plane through the axis and `way`, where each of the tube's two circles touches two lines
/// square to `way`: at `major + minor`, `major - minor`, `minor - major` and `-(major + minor)`.
/// The farthest of them on a face of the torus is where that face reaches farthest along `way`,
/// unless its edges reach farther; a tube wider than its ring (a turned barrel's side) reaches it
/// at `minor - major`. A negative `major` (a lemon's, its tube circles about the ring point across
/// the axis) gives the same four points.
///
/// # Errors
/// [`NoTubeCircle::Leans`] for a `way` not square to the axis; [`NoTubeCircle::NoDirection`] for an
/// axis or a `way` that is no direction.
pub fn tangents_along(
    center: Vec3,
    axis: Vec3,
    major: f64,
    minor: f64,
    way: Vec3,
    lean: f64,
) -> Result<[(f64, Vec3); 4], NoTubeCircle> {
    let axis = axis.normalized().ok_or(NoTubeCircle::NoDirection)?;
    let way = way.normalized().ok_or(NoTubeCircle::NoDirection)?;
    let off = way.dot(axis);
    if off.abs() > lean {
        return Err(NoTubeCircle::Leans);
    }
    // Square to the axis exactly, so the points lie on the torus.
    let way = (way - axis * off).normalized().ok_or(NoTubeCircle::Leans)?;
    let mut reach = [
        major + minor,
        major - minor,
        minor - major,
        -(major + minor),
    ];
    reach.sort_by(|a, b| b.total_cmp(a));
    Ok(reach.map(|r| (r, center + way * r)))
}

/// The point `angle` round a circle of `radius` about `centre` that lies flat on a view with the
/// unit axes `x` and `y`: from `x` towards `y`.
#[must_use]
pub fn circle_point(centre: Vec3, x: Vec3, y: Vec3, radius: f64, angle: f64) -> Vec3 {
    centre + (x * crate::det::cos(angle) + y * crate::det::sin(angle)) * radius
}

/// Whether two tori are one, to `tol` in their centres and radii and `same_way` in the cosine
/// between their axes. A torus is the same turned over, so its axis reads either way.
#[must_use]
pub fn same_torus(
    a: (Vec3, Vec3, f64, f64),
    b: (Vec3, Vec3, f64, f64),
    tol: f64,
    same_way: f64,
) -> bool {
    a.0.dist(b.0) < tol
        && a.1.dot(b.1).abs() > same_way
        && (a.2 - b.2).abs() < tol
        && (a.3 - b.3).abs() < tol
}

#[cfg(test)]
#[path = "torus_view_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
