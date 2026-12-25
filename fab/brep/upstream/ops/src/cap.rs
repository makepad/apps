//! Whether a face of a body is a prism's planar cap: the kernel's
//! [`solidcore::geom::plane_height::is_square_plane_at`] on records' numbers. Ops converts.
//! The same for a point or a planar face on a plane ([`is_point_on_plane`],
//! [`is_face_on_plane`], #16864).
//!
//! And whether a prism cut at a face of a target is kept ([`prism_part`]): the cap tests on
//! the part's planar faces, and the section's edges on the target's face, each curve lying on
//! the face's surface and inside its trim by the kernel's
//! [`solidcore::topology::face::curve_on::curve_lies_on_face`] (#16713).

use solidcore::geom::plane_height::{
    is_face_on_plane_at, is_point_at, is_square_plane_at, line_planes_meet, three_planes_meet,
};
use solidcore::geom::vector3d::Vec3;
use solidcore::topology::face::curve_on::curve_lies_on_face;

use crate::body::Body;
use crate::order::{self, Order};
use crate::session::{read_body, with_body};
use crate::{Error, Result};

fn vec(p: [f64; 3]) -> Vec3 {
    Vec3::new(p[0], p[1], p[2])
}

/// Whether the plane through `face_origin` with unit normal `face_normal` is square to the
/// unit direction `normal` and lies at `height` along it from `origin`, within `tol` (the
/// kernel's [`is_square_plane_at`]). The application sequences it over a body's planar faces.
#[must_use]
pub fn is_square_plane_at_height(
    face_origin: [f64; 3],
    face_normal: [f64; 3],
    origin: [f64; 3],
    normal: [f64; 3],
    height: f64,
    tol: f64,
) -> bool {
    is_square_plane_at(
        vec(face_origin),
        vec(face_normal),
        vec(origin),
        vec(normal),
        height,
        tol,
    )
}

/// Whether `point` lies within `tol` of the plane `normal · x = height` (`normal` unit; the
/// kernel's [`is_point_at`]).
#[must_use]
pub fn is_point_on_plane(point: [f64; 3], normal: [f64; 3], height: f64, tol: f64) -> bool {
    is_point_at(vec(point), vec(normal), height, tol)
}

/// Where the planes `normal · x = height` of `planes` (unit normals) meet, when in one point
/// (the kernel's [`three_planes_meet`]).
#[must_use]
pub fn three_planes_point(planes: [([f64; 3], f64); 3]) -> Option<[f64; 3]> {
    three_planes_meet(planes.map(|(n, d)| (vec(n), d))).map(|p| [p.x, p.y, p.z])
}

/// Where the line through `from` and `to` meets each plane `normal · x = height` of `planes`
/// (unit normals), with each point's distance from `from` (the kernel's
/// [`line_planes_meet`]): none for a plane the line runs along, none at all when `from` and
/// `to` lie within `close` of each other.
#[must_use]
pub fn line_planes_points(
    from: [f64; 3],
    to: [f64; 3],
    planes: &[([f64; 3], f64)],
    close: f64,
) -> Vec<(f64, [f64; 3])> {
    let planes: Vec<(Vec3, f64)> = planes.iter().map(|&(n, d)| (vec(n), d)).collect();
    line_planes_meet(vec(from), vec(to), &planes, close)
        .into_iter()
        .map(|(gap, p)| (gap, [p.x, p.y, p.z]))
        .collect()
}

/// Whether a planar face with unit normal `face_normal` and boundary corners `corners` lies on
/// the plane `normal · x = height` within `tol`: facing the same way, every corner on it (the
/// kernel's [`is_face_on_plane_at`]).
#[must_use]
pub fn is_face_on_plane(
    face_normal: [f64; 3],
    corners: &[[f64; 3]],
    normal: [f64; 3],
    height: f64,
    tol: f64,
) -> bool {
    let corners: Vec<Vec3> = corners.iter().map(|p| vec(*p)).collect();
    is_face_on_plane_at(vec(face_normal), &corners, vec(normal), height, tol)
}

/// A planar face of a part: a point on it and its unit normal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlanarFace {
    /// A point on the face's plane.
    pub origin: [f64; 3],
    /// The plane's unit normal.
    pub normal: [f64; 3],
}

/// The prism a part was cut from and where it was cut.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrismCut {
    /// A point on the prism's start plane.
    pub origin: [f64; 3],
    /// The unit direction the prism runs along.
    pub normal: [f64; 3],
    /// The height along `normal` of the start cap.
    pub start: f64,
    /// The height of the far end, where the unbounded prism was cut off.
    pub far: f64,
    /// How near a cap's plane must be to a height: the body's own, never over a quarter of the
    /// distance between the two heights.
    pub cap_tolerance: f64,
    /// How near a section curve must lie to the target's surface.
    pub section_tolerance: f64,
}

/// What becomes of one part of a prism cut at a face.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrismPart {
    /// The part does not start at the prism's start: not the piece asked for.
    Dropped,
    /// The part reaches past the face: its far cap is still there, or its section is not a
    /// piece of the face.
    ReachesPast,
    /// The part starts at the start and ends at the face.
    Kept,
}

/// Whether every one of `edges` (record edges of `part`, through `part_order`) lies on face
/// `face` (a record index) of `target`: each edge's own kernel curve and interval, as the
/// B-rep validator reads an edge (a traced surface-intersection curve too), on the face's
/// surface (checked at sampled points) and inside its trim (each part of the interval
/// classified against the face's boundary) ([`curve_lies_on_face`]), within
/// `tolerance`. No edges vacuously lie on any face. `target` may gain UV trim curves.
///
/// # Errors
/// [`Error::Argument`] for a face or edge past its body's, an edge without a curve, or a
/// tolerance not finite and positive; the kernel's errors.
pub fn edges_lie_on_face(
    target: &Body,
    order: &Order,
    face: usize,
    part: &Body,
    part_order: &Order,
    edges: &[usize],
    tolerance: f64,
) -> Result<bool> {
    let f = order::face(order, face)?;
    if !(tolerance.is_finite() && tolerance > 0.0) {
        return Err(Error::Argument);
    }
    let ids = edges
        .iter()
        .map(|e| order::edge(part_order, *e))
        .collect::<Result<Vec<_>>>()?;
    let curves = read_body("section_curves", part, |_, b| {
        let mut out = Vec::new();
        for e in &ids {
            let data = b.edge(*e)?;
            let interval = data.interval;
            let Some(curve) = data.curve.as_ref() else {
                return Ok(Err(Error::Argument));
            };
            out.push((curve.clone_for_evaluation()?, interval));
        }
        Ok(Ok(out))
    })??;
    with_body("edges_lie_on_face", target, |k, b| {
        for (curve, interval) in &curves {
            if !curve_lies_on_face(k, b, f, curve, *interval, tolerance)? {
                return Ok(false);
            }
        }
        Ok(true)
    })
}

/// What becomes of `part` (a body, its `planar` faces), one piece of the prism `cut` cut at face `face` of `target`:
/// [`PrismPart::Dropped`] unless one of its `planar` faces is the start cap; else
/// [`PrismPart::ReachesPast`] when one is the far cap, or when an edge of its `section` (record edges of
/// the face the cut made, which came from no face of the prism) is not on the target's face
/// ([`edges_lie_on_face`]), or when the section is empty (nothing shows the piece ends at the face);
/// else [`PrismPart::Kept`].
///
/// # Errors
/// As [`edges_lie_on_face`].
pub fn prism_part(
    target: &Body,
    order: &Order,
    face: usize,
    part: &Body,
    part_order: &Order,
    planar: &[PlanarFace],
    section: &[usize],
    cut: &PrismCut,
) -> Result<PrismPart> {
    let cap_at = |height: f64| {
        planar.iter().any(|p| {
            is_square_plane_at_height(
                p.origin,
                p.normal,
                cut.origin,
                cut.normal,
                height,
                cut.cap_tolerance,
            )
        })
    };
    Ok(if !cap_at(cut.start) {
        PrismPart::Dropped
    } else if cap_at(cut.far)
        || section.is_empty()
        || !edges_lie_on_face(
            target,
            order,
            face,
            part,
            part_order,
            section,
            cut.section_tolerance,
        )?
    {
        PrismPart::ReachesPast
    } else {
        PrismPart::Kept
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
#[path = "cap_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
