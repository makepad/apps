//! Not upstream: a skin's flat walls as planes (WR-782), always (upstream every wall is a B-spline).
//!
//! `SmApiCreateSkinPrimitive` makes every side wall a B-spline surface, also where the wall is
//! flat: a loft whose sections' corners line up (through three or more sections, or with lines
//! beside arcs) gets planar trapezoids as bilinear, quadratic or cubic B-splines. Such a face is
//! free-form to everything that asks for a plane (sheet metal, offsets, a sketch on it,
//! solidcraft#13331). A B-spline (or a NURBS with positive weights) lies in the hull of its
//! control points, so where those lie within `d` of one plane the wall does too: each wall whose
//! net is that flat ([`plane_within`], `IsPlanar` within a hundredth of the B-rep's tolerance,
//! [`wall_flatness`]) takes the plane, and its UV trims are made again from its edges' 3D curves
//! (`ReplaceSurface` with `bCreateUVTrimCurves`).

use crate::blend::fillet_cliff_overflow::{plane_within, PlaneFrame};
use crate::error::{EntityRef, Result};
use crate::geom::extent2d::Extent2d;
use crate::kernel::Kernel;
use crate::math::{Vec2, Vec3, EFF_ZERO};
use crate::nurbs::knots::Side;
use crate::nurbs::math::NOW;
use crate::surface::plane::Plane;
use crate::surface::surface::p2::SurfaceKind;
use crate::surface::surface::Surface;
use crate::topology::brep::p2::{replace_surface, with_reused_arena_env, OldSurface};
use crate::topology::{Brep, FaceId};

/// How far the plane's domain reaches past the wall's control net, as a fraction of its size.
const MARGIN: f64 = 0.01;

/// The share of the B-rep's tolerance a wall's control net may stand off its plane and still be
/// that plane.
const FLAT_SHARE: f64 = 0.01;

/// How far a wall's control net may lie from its plane for the wall to be that plane: a hundredth
/// of the B-rep's tolerance `tol` (`EFF_ZERO` for a tolerance that is not a positive number). A
/// wall flat within `IsPlanar`'s scaled zero of the box is its plane whatever this gives.
///
/// Sections drawn to a few decimals put their corners a few 1e-9 off the plane a wall was meant
/// to lie in (a pleat's sides at ±4.5° with corners given to 8 decimals: 1.0e-9 to 5.2e-9), over
/// `IsPlanar`'s scaled zero of the box (1e-12 times its size, about 2e-10 for a 170 mm loft), so
/// such a wall stayed a B-spline. The wall lies in the hull of its control net (positive
/// weights), so within the net's distance of the plane through the middle of the net's box, and
/// taking the plane moves it by no more. A skin's edges are its walls' boundary curves, on the
/// B-spline, so they lie within that hundredth of the tolerance of the plane: far inside their
/// tolerance (the skin is checked after, in the tests).
pub(crate) fn wall_flatness(tol: f64) -> f64 {
    let share = tol * FLAT_SHARE;
    if share.is_finite() && share > 0.0 {
        share
    } else {
        EFF_ZERO
    }
}

/// Each of `faces` of `b` whose surface is a flat B-spline made that plane, its natural normal
/// the way the B-spline's points, its UV trims made from its edges. A face that is not flat, has
/// no clear side, or whose replacement fails is left as it was (the replacement is rolled back):
/// a skin that builds never fails here. Returns the faces made planes.
///
/// The whole pass runs on one snapshot of `b` (not upstream, #32999): a snapshot copies the
/// whole B-rep, so one taken for each face made a skin of `n` flat walls cost `n` copies of
/// `n` faces (a loft through two zigzags of 800 lines spent 1.3 s here). When every flat face
/// is replaced, that is the result, the same one face-by-face rollbacks keep, since each
/// replacement then runs on the same B-rep. When one fails, the snapshot is put back and the
/// faces are replaced again one at a time, each rolled back on its own failure
/// ([`flat_walls_one_by_one`]), as before. Each replacement notifies through the kernel's
/// reused records ([`with_reused_arena_env`]), not a record for every object of `b` made
/// again for each face.
///
/// # Errors
///
/// Those of [`Brep::snapshot`] only.
pub fn flat_walls_as_planes(k: &mut Kernel, b: &mut Brep, faces: &[FaceId]) -> Result<Vec<FaceId>> {
    let flat = wall_flatness(b.tolerance());
    let planes: Vec<(FaceId, Surface)> = faces
        .iter()
        .filter_map(|&f| Some((f, wall_plane(k, b, f, flat)?)))
        .collect();
    if planes.is_empty() {
        return Ok(Vec::new());
    }
    k.work_counters.add_flat_wall_snapshot();
    let all = b.with_rollback(
        |b| {
            let mut made = Vec::new();
            for (f, plane) in &planes {
                replace_wall(k, b, *f, plane.clone())?;
                made.push(*f);
            }
            Ok(made)
        },
        Result::is_ok,
    );
    match all {
        Ok(made) => Ok(made),
        Err(_) => Ok(flat_walls_one_by_one(k, b, planes)),
    }
}

/// [`flat_walls_as_planes`] one face at a time: each replacement on its own snapshot, rolled
/// back when it fails.
fn flat_walls_one_by_one(
    k: &mut Kernel,
    b: &mut Brep,
    planes: Vec<(FaceId, Surface)>,
) -> Vec<FaceId> {
    let mut made = Vec::new();
    for (f, plane) in planes {
        k.work_counters.add_flat_wall_snapshot();
        if b.with_rollback(|b| replace_wall(k, b, f, plane), Result::is_ok)
            .is_ok()
        {
            made.push(f);
        }
    }
    made
}

/// The plane face `f` of `b` lies in, when its surface is a flat B-spline within `flat`
/// ([`flat_spline_plane_within`], else [`flat_spline_plane`]).
fn wall_plane(k: &Kernel, b: &Brep, f: FaceId, flat: f64) -> Option<Surface> {
    b.face(f)
        .ok()
        .and_then(|face| face.surface.as_ref())
        .and_then(|s| flat_spline_plane_within(k, s, flat).or_else(|| flat_spline_plane(k, s)))
}

/// Face `f` of `b` given the surface `plane`, its old surface deleted and its UV trims made from
/// its edges ([`replace_surface`]), notifying through the kernel's reused records.
fn replace_wall(k: &mut Kernel, b: &mut Brep, f: FaceId, plane: Surface) -> Result<()> {
    with_reused_arena_env(k, b, |k, b, env| {
        let face_ref = (env.key_of)(EntityRef::Face(f));
        replace_surface(k, b, env, f, plane, face_ref, OldSurface::Delete, true).map(|_| ())
    })
}

/// The plane's axes in `frame` with its natural normal (x × y) the way `normal` points (the
/// B-spline's, which `plane_of`'s may oppose): `frame`'s, or with y reversed. `None` when
/// `normal` does not lie along the plane's: no clear side.
fn axes(frame: &PlaneFrame, normal: Vec3) -> Option<(Vec3, Vec3)> {
    let side = normal.dot(frame.z);
    if side.abs() < 0.5 {
        None
    } else if side > 0.0 {
        Some((frame.x, frame.y))
    } else {
        Some((frame.x, -frame.y))
    }
}

/// The plane of a B-spline surface lying in one: axes so that its natural
/// normal (x × y) points the way the B-spline's does at the middle of its domain, over the box
/// of its control points in the plane with a margin. `None` otherwise.
pub fn flat_spline_plane(k: &Kernel, surface: &Surface) -> Option<Surface> {
    flat_spline_plane_within(k, surface, EFF_ZERO)
}

/// [`flat_spline_plane`] for a control net within `tol_3d` of its plane ([`plane_within`]).
pub fn flat_spline_plane_within(k: &Kernel, surface: &Surface, tol_3d: f64) -> Option<Surface> {
    let SurfaceKind::BSpline(spline) = surface.kind() else {
        return None;
    };
    let frame = plane_within(k, surface, tol_3d).ok()??;
    let middle = surface
        .natural_uv_domain_with_nurb(k)
        .ok()?
        .evaluate(0.5, 0.5);
    let normal = surface
        .evaluate_normal(k, middle, Side::Left, Side::Left)
        .ok()?;
    let (x, y) = axes(&frame, normal)?;
    let (_, _, points) = spline.control_points().ok()?;
    let (mut u0, mut v0) = (f64::INFINITY, f64::INFINITY);
    let (mut u1, mut v1) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    for p in points {
        let w = if p.w == NOW { 1.0 } else { p.w };
        if w.is_nan() || w <= 0.0 {
            return None;
        }
        let d = Vec3::new(p.x / w, p.y / w, p.z / w) - frame.origin;
        let (u, v) = (d.dot(x), d.dot(y));
        (u0, u1, v0, v1) = (u0.min(u), u1.max(u), v0.min(v), v1.max(v));
    }
    let size = (u1 - u0).max(v1 - v0);
    if !size.is_finite() || size <= 0.0 {
        return None;
    }
    let m = MARGIN * size;
    let domain = Extent2d::from_bounds(u0 - m, v0 - m, u1 + m, v1 + m);
    Some(Surface::from(Plane::new(
        frame.origin,
        x,
        y,
        Vec2::new(1.0, 1.0),
        &domain,
    )))
}

#[cfg(test)]
#[path = "skin_flat_walls_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
