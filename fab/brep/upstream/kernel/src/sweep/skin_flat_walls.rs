//! Not upstream: a skin's flat walls as planes (WR-782), always (upstream every wall is a B-spline).
//!
//! `SmApiCreateSkinPrimitive` makes every side wall a B-spline surface, also where the wall is
//! flat: a loft whose sections' corners line up (through three or more sections, or with lines
//! beside arcs) gets planar trapezoids as bilinear, quadratic or cubic B-splines. Such a face is
//! free-form to everything that asks for a plane (sheet metal, offsets, a sketch on it,
//! solidcraft#13331). A B-spline (or a NURBS with positive weights) whose control points lie in
//! one plane lies in that plane, so the wall is that plane exactly: each such wall takes the
//! plane ([`plane_of`], `IsPlanar` at [`EFF_ZERO`]) and its UV trims are made again from its
//! edges' 3D curves (`ReplaceSurface` with `bCreateUVTrimCurves`).

use crate::blend::fillet_cliff_overflow::{plane_of, PlaneFrame};
use crate::error::{EntityRef, Result};
use crate::geom::extent2d::Extent2d;
use crate::kernel::Kernel;
use crate::math::{Vec2, Vec3};
use crate::nurbs::knots::Side;
use crate::nurbs::math::NOW;
use crate::surface::plane::Plane;
use crate::surface::surface::p2::SurfaceKind;
use crate::surface::surface::Surface;
use crate::topology::brep::p2::{replace_surface, ArenaNotifyState, OldSurface};
use crate::topology::{Brep, FaceId};

/// How far the plane's domain reaches past the wall's control net, as a fraction of its size.
const MARGIN: f64 = 0.01;

/// Each of `faces` of `b` whose surface is a flat B-spline made that plane, its natural normal
/// the way the B-spline's points, its UV trims made from its edges. A face that is not flat, has
/// no clear side, or whose replacement fails is left as it was (the replacement is rolled back):
/// a skin that builds never fails here. Returns the faces made planes.
///
/// # Errors
///
/// Those of [`Brep::with_rollback`]'s snapshot only.
pub fn flat_walls_as_planes(k: &Kernel, b: &mut Brep, faces: &[FaceId]) -> Result<Vec<FaceId>> {
    let mut made = Vec::new();
    for &f in faces {
        let Some(plane) = b
            .face(f)
            .ok()
            .and_then(|face| face.surface.as_ref())
            .and_then(|s| flat_spline_plane(k, s))
        else {
            continue;
        };
        let replaced = b.with_rollback(
            |b| {
                let mut state = ArenaNotifyState::new(b);
                let mut env = state.env(None);
                let face_ref = (env.key_of)(EntityRef::Face(f));
                replace_surface(k, b, &mut env, f, plane, face_ref, OldSurface::Delete, true)
            },
            Result::is_ok,
        );
        if replaced.is_ok() {
            made.push(f);
        }
    }
    Ok(made)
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
pub(crate) fn flat_spline_plane(k: &Kernel, surface: &Surface) -> Option<Surface> {
    let SurfaceKind::BSpline(spline) = surface.kind() else {
        return None;
    };
    let frame = plane_of(k, surface).ok()??;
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
