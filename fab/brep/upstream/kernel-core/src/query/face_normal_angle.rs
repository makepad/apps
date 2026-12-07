//! (not upstream) How far a face's outward normals turn from a direction: a proved interval
//! of the angle between the direction and the face's outward normal at every point of it,
//! from the surface's definition, rounding included, never samples.
//!
//! Upstream: none.
//!
//! | Rust                      | Kinds                                                  |
//! |---------------------------|--------------------------------------------------------|
//! | [`normal_angle_interval`] | plane, cylinder, cone, sphere, ring torus, ball patch  |
//! |                           | B-spline net, extrusion of a B-spline generator        |
//!
//! **Closed forms** (plane, cylinder, cone, sphere, ring torus; a ball patch by its sphere,
//! where its net is certified on it). The ball that holds the face's proved box (for a ball
//! patch, the box of its net's piece over the face's proved UV box) gives the cone holding
//! the surface's normal lines there
//! ([`Surface::normal_cone_in_ball`](crate::surface::surface::Surface), closed form), and the
//! cone the interval (`NormalCone::angle_interval`): its sense is the outward normal at a
//! point of the face's surface inside the ball (the surface within the ball is one sheet
//! whose normals stay in one nappe, so any such point decides it). The point is the first of
//! the UV domain's centre and the middles of the UV trim curves of the face's edge uses that
//! the surface puts inside the ball; where the uv came from does not matter, only that its
//! surface point is checked to lie in the ball. A plane's normal is the same everywhere, so a
//! plane needs no ball and any point of it decides the sense. On a cylinder the ball may
//! give a loose bound or reach the axis. The exact surface net over the proved UV box can
//! tighten the bound or supply one where the ball could not.
//!
//! **Nets** (a B-spline surface; an extrusion of a B-spline generator, through its own net,
//! the generator's net translated by the extrusion vector times the extrusion range's ends,
//! in the face's UV parameters whether its generator runs along `u` or, swapped, along `v`).
//! The face's UV box is proved (`query::face::p1::proved_uv_box`: the certified box
//! of its trim curves, cut to the surface's natural domain, every strip outside it classified
//! outside the face). Over that box the net's normal `Du x Dv` lies, piece by piece, in a
//! cone (`surface::surface::fold_certificate::NetNormals`); the face's use turns the whole
//! field one way, read at one point of the box from the outward normal there and the cone of
//! the piece that holds it. The interval is the hull of the pieces' intervals, over the box,
//! not the trimmed region: a face that covers little of its box gets a looser interval, never
//! a wrong one. An extrusion's net is taken within the rounding of its translated control
//! points of the extrusion `C(u) + v E` itself (`SurfOfExtrusion::make_nurb`).
//!
//! Nothing is proved (`None`) for another surface kind (revolution, offset, blend,
//! curve-bounded, a STEP wrapper of a net), a net stored as a fitted approximation of a
//! definition (a swept wall, a Setback or Mixed corner: the net's normals are not the
//! definition's), an extrusion of another generator, a net whose normal vanishes on the box
//! (a pole, a collapsed side: no cone holds a zero normal) or is not held in a cone below a
//! quarter turn by the last split, a face whose box is not proved (no loop, a trim without a
//! certified box, a periodic trim past the seam), a closed-form cone a quarter turn or wider
//! with no tighter net bound (for example, a large spherical cap), a ball patch whose net
//! is not certified on its sphere, no candidate point with a normal, a faceuse of another face
//! or of unknown orientation, a direction of no length, or a construction the kernel refuses
//! on the way (a refusal is not an error here).
//!
//! What it gives: where the interval's upper end is below a quarter turn, the projection of
//! the face along the direction is a local diffeomorphism (near each point, the lines along
//! the direction meet the face once). It does not make the projection one-to-one: a
//! helical ramp, `(r cos t, r sin t, c t)` over two turns, keeps its normals within
//! `atan(c)` of its axis and covers the plane twice. A caller that needs one crossing per
//! line checks that separately. Uses: a face turned toward a direction, draft and undercut
//! against a pull direction, a notice naming how far a face tilts; thresholds and words are
//! the caller's.
//!
//! Deviations: not a port.

use crate::curve::curve::{Curve, CurveKind};
use crate::error::native_failure;
use crate::geom::certified::above;
use crate::geom::extent3d::Extent3d;
use crate::nurbs::b_spline_surface::p1::BSplineSurfaceForm;
use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
use crate::nurbs::math::{gamma, NOW};
use crate::nurbs::srf_basic::Surface as NlSurface;
use crate::query::api_queries::face_normal_at_uv;
use crate::query::brep as qbrep;
use crate::query::face::p1::proved_uv_box;
use crate::surface::surf_of_extrusion::SurfOfExtrusion;
use crate::surface::surface::fold_certificate::NetNormals;
use crate::surface::surface::p2::SurfaceKind;
use crate::surface::surface::Surface;
use crate::topology::edgeuse::p1 as eu1;
use crate::topology::face::p2 as fp2;
use crate::topology::face::p4 as fp4;
use crate::topology::FaceuseId;
use crate::{Brep, FaceId, Kernel, Point2, Result, SolidError, Vec3};

/// A proved interval `[lo, hi]` (radians, within `0..=pi`) of the angle between `direction`
/// and the outward normal of face `f` (the sense of its use `fu`) at every point of it
/// (module docs); `None` where nothing is proved.
///
/// # Errors
///
/// Cancellation and the errors [`native_failure`] passes on (an unported call, the port's
/// invariants, a dangling id); a refused construction is `None`.
pub fn normal_angle_interval(
    k: &Kernel,
    b: &Brep,
    f: FaceId,
    fu: FaceuseId,
    direction: Vec3,
) -> Result<Option<[f64; 2]>> {
    Ok(native_failure(interval(k, b, f, fu, direction))?.flatten())
}

/// [`normal_angle_interval`], a construction's refusal as an error.
fn interval(
    k: &Kernel,
    b: &Brep,
    f: FaceId,
    fu: FaceuseId,
    direction: Vec3,
) -> Result<Option<[f64; 2]>> {
    let len = direction.length();
    if !(len.is_finite() && above(len, 0.0)) {
        return Ok(None);
    }
    let d = direction / len;
    let use_ = b.faceuse(fu)?;
    if use_.face != Some(f) || use_.orientation == OrientType::Unknown {
        return Ok(None);
    }
    let Some(surface) = fp2::surface(b, f)? else {
        return Ok(None);
    };
    match surface.kind() {
        SurfaceKind::BSpline(_) | SurfaceKind::SurfOfExtrusion(_) => {
            net_interval(k, b, f, fu, surface, d)
        }
        // a revolution's cone holds its normal lines, not one sense: its generator can turn
        // back inside a ball, so the surface there can be two sheets facing apart, and one
        // point's outward normal does not decide the sense of the rest
        SurfaceKind::SurfOfRevolution(_) => Ok(None),
        SurfaceKind::Cone(c) if c.semi_angle_deg() == 0.0 => {
            let ball = native_failure(closed_form_interval(k, b, f, fu, surface, d))?.flatten();
            let trimmed = native_failure(net_interval(k, b, f, fu, surface, d))?
                .flatten()
                .filter(|&[lo, hi]| lo > 0.0 || hi < core::f64::consts::PI);
            Ok(match (ball, trimmed) {
                (Some([ball_lo, ball_hi]), Some([trim_lo, trim_hi])) => {
                    let lo = ball_lo.max(trim_lo);
                    let hi = ball_hi.min(trim_hi);
                    (lo <= hi).then_some([lo, hi])
                }
                (ball, trimmed) => ball.or(trimmed),
            })
        }
        _ => closed_form_interval(k, b, f, fu, surface, d),
    }
}

/// [`interval`] of a face whose surface has a cone in closed form over a ball (module docs).
fn closed_form_interval(
    k: &Kernel,
    b: &Brep,
    f: FaceId,
    fu: FaceuseId,
    surface: &Surface,
    d: Vec3,
) -> Result<Option<[f64; 2]>> {
    // a plane's cone does not depend on the ball, and its sense not on the point
    let plane = matches!(surface.kind(), SurfaceKind::Plane(_));
    let (centre, radius) = if plane {
        (Vec3::new(0.0, 0.0, 0.0), 0.0)
    } else {
        // a ball patch has no proved box there (its net is not among the certified nets):
        // its net's piece over the face's proved UV box holds the face
        let bx = match surface.kind() {
            SurfaceKind::BallPatch(bp) => proved_uv_box(k, b, f, &mut None)?
                .and_then(|uv| bp.net().piece_box(&uv))
                .filter(Extent3d::is_defined),
            _ => crate::query::face::p1::proved_bounding_box(k, b, f, &mut None)?,
        };
        let Some(bx) = bx else {
            return Ok(None);
        };
        let centre = bx.mid();
        (centre, bx.max_distance_to_point(centre) * (1.0 + gamma(4)))
    };
    let Some(cone) = surface.normal_cone_in_ball(centre, radius) else {
        return Ok(None);
    };
    // the sense: the outward normal at a point of the surface inside the ball (anywhere on
    // a plane)
    let first = fp2::uv_domain(b, f)?.evaluate(0.5, 0.5);
    for uv in candidate_uvs(k, b, f, first)? {
        let p = match qbrep::evaluate_surface_point(k, Some(surface), uv) {
            Ok(p) => p,
            Err(SolidError::InvalidInput { .. }) => continue,
            Err(e) => return Err(e),
        };
        let off = (p - centre).length();
        if !(off.is_finite() && (plane || above(radius, off * (1.0 + gamma(4))))) {
            continue;
        }
        if let Some(n) = outward_at(k, b, f, uv, fu)? {
            return Ok(cone.angle_interval(n.value, d));
        }
    }
    Ok(None)
}

/// [`interval`] of a face whose normals are given by its exact control net (module docs).
fn net_interval(
    k: &Kernel,
    b: &Brep,
    f: FaceId,
    fu: FaceuseId,
    surface: &Surface,
    d: Vec3,
) -> Result<Option<[f64; 2]>> {
    if surface.net_is_fitted() || surface.kept_sweep().is_some() {
        return Ok(None);
    }
    let Some(domain) = proved_uv_box(k, b, f, &mut None)? else {
        return Ok(None);
    };
    let normals = match surface.kind() {
        SurfaceKind::BSpline(net) => match net.gw_nurb() {
            Some(nurb) if net.form() != BSplineSurfaceForm::Polynomial => {
                NetNormals::of(nurb, 0.0, true)?
            }
            _ => None,
        },
        // On a cylinder the normal turns only around its axis. The net is the one
        // the kernel differentiates, including when the angular parameter is v.
        SurfaceKind::Cone(c) => {
            let rev = c.rev();
            let natural = surface.natural_uv_domain_with_nurb(k)?;
            let full_angle = if rev.swap_uv() {
                domain.v_interval() == natural.v_interval()
            } else {
                domain.u_interval() == natural.u_interval()
            };
            // A full turn offers no trim-specific bound. Avoid subdividing the entire barrel.
            if full_angle && rev.end_angle_deg() - rev.start_angle_deg() >= 360.0 {
                return Ok(None);
            }
            match surface.analytic_base_with_nurb(k)?.gw_nurb() {
                Some(nurb) => NetNormals::of(nurb, 0.0, rev.swap_uv())?,
                None => None,
            }
        }
        SurfaceKind::SurfOfExtrusion(e) => extrusion_normals(k, e)?,
        _ => None,
    };
    let Some(normals) = normals else {
        return Ok(None);
    };
    // the sense: the outward normal at a point of the box against the net's `Du x Dv` there
    for uv in candidate_uvs(k, b, f, domain.evaluate(0.5, 0.5))? {
        if !domain.contains_point(uv, 0.0) {
            continue;
        }
        let Some(n) = outward_at(k, b, f, uv, fu)? else {
            continue;
        };
        if let Some(reversed) = normals.reversed_at(k, &domain, uv, n.value)? {
            return normals.interval(k, &domain, reversed, d);
        }
    }
    Ok(None)
}

/// The normals of the extrusion `e`'s own net, in the face's UV parameters (swapped or not),
/// for a B-spline generator; `None` for another generator or a net with no form here. Its
/// control points are the generator's translated by `E v0` and `E v1` (`E` the extrusion
/// vector, `v0`, `v1` the extrusion range's ends) and taken to homogeneous form, a few
/// roundings each of the sizes `|X| + |w| |E| |v|` (`X` a stored coordinate, `w` its weight):
/// `gamma_16` of the largest such size bounds how far a coefficient is from the exact
/// `C(u) + v E` ([`NetNormals::of`]'s `extra`). `|v|` is the larger of the extrusion range's
/// and the net's knots in that direction (a net reparameterised since it was made keeps its
/// control points). Its normal does not depend on the extrusion parameter: unswapped, the
/// pieces are halved across the generator only.
fn extrusion_normals(k: &Kernel, e: &SurfOfExtrusion) -> Result<Option<NetNormals>> {
    if !matches!(e.gen_curve().map(Curve::kind), Some(CurveKind::BSpline(_))) {
        return Ok(None);
    }
    let net = e.base_with_nurb(k)?;
    let Some(nurb) = net.gw_nurb() else {
        return Ok(None);
    };
    let Some(extra) = translation_error(nurb, e) else {
        return Ok(None);
    };
    NetNormals::of(nurb, extra, e.swap_uv())
}

/// The `extra` of [`extrusion_normals`]; `None` where a size is not finite.
fn translation_error(nurb: &NlSurface, e: &SurfOfExtrusion) -> Option<f64> {
    let v = e.step_uv_domain().v_interval();
    let knots = if e.swap_uv() {
        nurb.u_knots()
    } else {
        nurb.v_knots()
    };
    let reach = knots
        .iter()
        .chain(&[v.min(), v.max()])
        .fold(0.0_f64, |m, &x| m.max(x.abs()));
    let ev = e.extrusion_vector();
    let along = ev.x.abs().max(ev.y.abs()).max(ev.z.abs()) * reach;
    let mut size = 0.0_f64;
    for row in nurb.rows() {
        for c in row {
            let w = if c.w == NOW { 1.0 } else { c.w.abs() };
            size = size.max(c.x.abs().max(c.y.abs()).max(c.z.abs()) + w * along);
        }
    }
    let extra = gamma(16) * size;
    extra.is_finite().then_some(extra)
}

/// UV points to try for a sense, in order: `first`, then the middle of each UV trim curve
/// face `f`'s edge uses hold (or read from their mates). Each is only a guess: the caller
/// checks it.
fn candidate_uvs(k: &Kernel, b: &Brep, f: FaceId, first: Point2) -> Result<Vec<Point2>> {
    let mut uvs = vec![first];
    for lu in fp4::upward_loopuses(b, f, false, None)? {
        for eu in eu1::loopuse_edgeuses(b, lu)? {
            if let (Some(c), _) = eu1::uv_trim_curve(b, eu)? {
                match c.evaluate_point(k, c.natural_interval().mid()) {
                    Ok(p) => uvs.push(Point2::new(p.x, p.y)),
                    Err(SolidError::InvalidInput { .. }) => {}
                    Err(e) => return Err(e),
                }
            }
        }
    }
    Ok(uvs)
}

/// The outward normal of `f` at `uv` ([`face_normal_at_uv`]); `None` where it is not
/// defined there (a zero normal, a pole).
fn outward_at(
    k: &Kernel,
    b: &Brep,
    f: FaceId,
    uv: Point2,
    fu: FaceuseId,
) -> Result<Option<crate::query::normal::UnitVector>> {
    match face_normal_at_uv(k, b, f, uv, fu) {
        Ok(n) => Ok(Some(n)),
        Err(SolidError::InvalidInput { .. } | SolidError::Degenerate { .. }) => Ok(None),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
#[path = "face_normal_angle_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
