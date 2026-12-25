//! The end rib of a fillet at a tangent end, solved from the tangent end outward.
//!
//! Upstream: the SolidCraft fork's `source/SMLib/src/SmFilletGeom.cpp`
//! (tangency-labs/smlib@856b54e; the zero-speed rib in `t` of an odd order past 1,
//! tangency-labs/smlib@cd47efd; WR-600).
//!
//! | Rust                         | Upstream                    |
//! |------------------------------|-----------------------------|
//! | [`section_contact_order`]    | `sm_SectionContactOrder`    |
//! | `tangent_end_rib_point` (private) | `sm_TangentEndRibPoint` |
//! | [`tangent_end_rib`]          | `sm_TangentEndRib`          |
//!
//! Deviations: out-params become return values (`None` for `rbFound == FALSE`); the
//! context argument is dropped. No recursion: the station count doubles from 8 to 1024
//! in a loop (a zero-speed rib's grows by the spans it halves, to at most 1024), each
//! Newton solve takes at most 40 steps. Not upstream: a tangent end whose end surface
//! stands off it within the model's tolerances (its seam held as a touch) takes the rib of
//! that standoff where the rib of the surfaces as they are is not certified ([`Standoff`]):
//! at most one more pass of the same loop. Not upstream: a round's rib at a tangent end the
//! end surface crosses at a small angle has a knee there ([`TransverseStart`]); its spans are
//! halved where they are off the rib, on enclosed faces and on others alike, and the knee's
//! end is returned with the rib ([`TangentEndRib::knee`]).
//!
//! Failures (#15034): no check here decides a refusal. A step that fails through the
//! kernel's fault (a contact order of a generator the kernel does not build, a rib end, or
//! a stop of #10876, that the kernel placed on a surface or a rail and that lies off it, a
//! rib that does not reach its other end, a list or an interpolation that does not hold
//! what was just put in it) is a [`BlendFailure::Defect`] whose reason (one of the named
//! `const`s at the end of the file) says why, built where it happens (its origin is that
//! file and line). A drop of a rib point that stops without a foot is a solve that stopped
//! ([`BlendFailure::RibPointNotDropped`], a defect with its numbers); one that finds its
//! foot farther than the tolerance is a [`BlendFailure::Defect`]. A zero-speed rib's
//! station or midpoint whose Newton solve stops is [`BlendFailure::RibStationNotSolved`], a rib on a
//! face not enclosed that no station count fits [`BlendFailure::RibFitCap`], and an end
//! surface singular at the tangent end a construction not built
//! ([`BlendFailure::TangentEndSingular`]). Each keeps upstream's status for the goldens:
//! `SM_ERR_NULL_POINTER` for the missing surface generator (a `NER`), `SM_ERR` otherwise.
//! The caller, `calc_fillet_int_side_face`, returns an order's failure at once and takes a
//! rib's down its failure branch, keeping it as the cause, as upstream.

mod certificate;

use crate::blend::fillet_section::certificate::NurbsCurve;
use crate::blend::fillet_section::section::GnSectionFsg;
use crate::blend::fillet_solver::p1::{FilletSolver, FilletSurfaceGeneratorType};
use crate::curve::curve::Curve;
use crate::error::blend::{BlendFailure, RibPoint};
use crate::error::{Failure, Result, SolidError, SM_ERR_NULL_POINTER};
use crate::geom::extent2d::Extent2d;
use crate::geom::global_solver::SolverOperation;
use crate::geom::krawczyk::{inverse_of_columns3, newton, Linearised};
use crate::geom::tol::within_contact_tol;
use crate::geom::vector2d::Point2;
use crate::kernel::Kernel;
use crate::math::det;
use crate::math::{Point3, Vec3, BIG_DOUBLE, EFF_ZERO, EFF_ZERO_SQRT};
use crate::nurbs::b_spline_curve::p2::ControlPointForm;
use crate::nurbs::b_spline_curve::BSplineCurve;
use crate::nurbs::b_spline_surface::p1::SurfParamType;
use crate::nurbs::b_spline_surface_n_lib::p2::EvaluateFlags;
use crate::nurbs::crv_fit::p1::ParamMethod;
use crate::nurbs::knots::Side;
use crate::query::curve_surface_gap::trim_same_parameter_gap_bound_within;
use crate::surface::surface::p5::DropPointOptions;
use crate::surface::surface::Surface;

const OP_ORDER: &str = "blend::fillet_geom::tangent_end_rib::section_contact_order";
const OP_RIB: &str = "blend::fillet_geom::tangent_end_rib::tangent_end_rib";

/// `smos_Max`.
fn smax(a: f64, b: f64) -> f64 {
    if a > b {
        a
    } else {
        b
    }
}

/// `sm_SectionContactOrder`: the order of contact `k` of a fillet's cross-section with
/// the faces it meets: 1 for a chamfer's straight section, 2 for a round's circular
/// one; a G^n section's is [`gn_section_contact_order`]'s. The section stands off its face as
/// `c s^k` at distance `s` from the contact line; where the face runs tangent into an
/// end face whose normal curvature across the seam differs by `dk`, the end rib leaves
/// the tangent end as `a ~ s^(k/2)` along the rail.
///
/// # Errors
///
/// `SM_ERR_NULL_POINTER` without surface generator; `SM_ERR` for an unknown one.
pub fn section_contact_order(solver: &FilletSolver) -> Result<u32> {
    let fsg = solver
        .fillet_surface_generator()
        .ok_or_else(|| broken_link(OP_ORDER, NO_SURFACE_GENERATOR))?;
    match fsg.fillet_surface_generator_type() {
        FilletSurfaceGeneratorType::Linear => Ok(1),
        FilletSurfaceGeneratorType::Circular | FilletSurfaceGeneratorType::Conic => Ok(2),
        // ((SmBlendCurveCrossSectionFSG*)pFSG)->GetContinuity() + 1: that generator is
        // retired (WR-685); a G^n section's order is [`gn_section_contact_order`]'s
        FilletSurfaceGeneratorType::BlendCurve | FilletSurfaceGeneratorType::Unknown => {
            Err(defect(OP_ORDER, GENERATOR_WITHOUT_ORDER))
        }
    }
}

/// The fork's `sm_SectionContactOrder` for a G^n section (`SM_FSG_BLEND_CURVE`, WR-685;
/// tangency-labs/smlib@11ea2d9): the order of
/// contact k of the section with the face it meets at `at`, a point of one of its rails:
/// `n + 1`, or `n + 2` where its jets make the `t^(n+1)` term vanish (two planes), found at
/// that rail's station (`SmGnSectionFSG::ContactOrderAt`). The rail through `at` is the one
/// whose drop of `at` (over its natural interval, within `tol`) is nearest.
///
/// # Errors
///
/// `SM_ERR` when `at` is on no rail within `tol`; those of
/// the drops, the evaluations and [`GnSectionFsg::contact_order_at`].
#[allow(clippy::too_many_arguments)]
pub fn gn_section_contact_order(
    k: &Kernel,
    g: &GnSectionFsg,
    faces: [&Surface; 2],
    center: &BSplineCurve,
    rails: [&Curve; 2],
    uvs: [&Curve; 2],
    tol: f64,
    at: Point3,
) -> Result<u32> {
    // the rail through crAt, and its parameter there
    let mut rail = 2usize;
    let mut s = 0.0;
    let mut best = BIG_DOUBLE;
    for (r, c) in rails.iter().enumerate() {
        let d = c.drop_point(
            k,
            &c.natural_interval(),
            at,
            None,
            tol,
            None,
            SolverOperation::Minimize,
        )?;
        if d.success && d.distance < best {
            best = d.distance;
            rail = r;
            s = d.parameter;
        }
    }
    if rail > 1 || best > tol {
        // "sm_SectionContactOrder(): the point is on no rail"
        return Err(defect(OP_ORDER, TANGENT_END_ON_NO_RAIL));
    }
    let [uv0, uv1] = uvs;
    let [r0, r1] = rails;
    let w0 = uv0.evaluate_point(k, s)?;
    let w1 = uv1.evaluate_point(k, s)?;
    let seed = [w0.x, w0.y, w1.x, w1.y];
    let points = [r0.evaluate_point(k, s)?, r1.evaluate_point(k, s)?];
    let order = g.contact_order_at(k, faces, center, s, seed, points, rail)?;
    u32::try_from(order).map_err(|_| defect(OP_ORDER, ORDER_PAST_U32))
}

/// `D[0][0]`, `D[1][0]` (u) and `D[0][1]` (v) of `surface` at `uv`
/// (`Evaluate(uv, 1, 1, TRUE, TRUE, TRUE, .., FALSE)`).
fn first_derivs(k: &Kernel, surface: &Surface, uv: Point2) -> Result<(Vec3, Vec3, Vec3)> {
    let flags = EvaluateFlags {
        u_side: Side::Left,
        v_side: Side::Left,
        only_upper_half: true,
        non_zero_tangents: false,
    };
    let d = surface.evaluate(k, uv, 1, 1, flags)?;
    let at = |i: usize, j: usize| {
        d.get(i)
            .and_then(|row| row.get(j))
            .copied()
            .ok_or_else(|| defect(OP_RIB, NO_FIRST_DERIVATIVES))
    };
    Ok((at(0, 0)?, at(1, 0)?, at(0, 1)?))
}

/// First and second partial derivatives `(S_u, S_v, S_uu, S_uv, S_vv)` of `surface` at `uv`,
/// or `None` when the evaluation does not return them.
fn second_derivs(k: &Kernel, surface: &Surface, uv: Point2) -> Result<Option<[Vec3; 5]>> {
    let flags = EvaluateFlags {
        u_side: Side::Left,
        v_side: Side::Left,
        only_upper_half: true,
        non_zero_tangents: false,
    };
    let d = match surface.evaluate(k, uv, 2, 2, flags) {
        Ok(d) => d,
        Err(e) if e.is_unported_or_cancelled() => return Err(e),
        Err(_) => return Ok(None),
    };
    let at = |i: usize, j: usize| d.get(i).and_then(|row| row.get(j)).copied();
    Ok(match (at(1, 0), at(0, 1), at(2, 0), at(1, 1), at(0, 2)) {
        (Some(su), Some(sv), Some(suu), Some(suv), Some(svv)) => Some([su, sv, suu, suv, svv]),
        _ => None,
    })
}

/// Local geometry at `tangent_end` when the rail meets the end surface transversely at a small
/// acute angle (`f_alpha · n_end != 0`) instead of at an exact `0°` tangency.
///
/// With signed normal separation `h(sigma, alpha) = (S(sigma, alpha) - E) · n_end`:
/// `h ≈ c * s^k + h_a * da + 0.5 * h_aa * da^2 = 0` (`s` normalised to `[0, 1]`).
/// When `h_a != 0` and `h_aa != 0` bend the same way against `c`, `da(t)` has a hyperbolic knee
/// at `t0 = |h_a| / sqrt(-2 * h_aa * c)`:
/// - for contact order `1` (chamfer), taking `s(t) = lin * t + (1 - lin) * t^2` with
///   `lin = 2 * |h_a| / (sqrt(h_a^2 - 2 * h_aa * c) + |h_a|)` turns the discriminant into a
///   perfect square `(1 + q t)^2`, removing the knee altogether (and reducing to `t^2` as
///   `h_a -> 0`);
/// - for contact order `2` (round), `s(t) = t` keeps the knee at `t0`, which adaptive span
///   halving resolves locally instead of exhausting uniform doubling, on enclosed faces and
///   on those that are not (a cylinder, a cone) alike, each span measured as the rib's other
///   spans are there; `t0` is kept ([`TangentEndRib::knee`]), for the rib's edge to be cut
///   there where the knee is too sharp for one edge;
/// - because `f_alpha · n_end != 0`, the rib Jacobian is regular at `t = 0`, so span `0` can be
///   certified directly by `span_bound` (falling back to `first_span_bound` if unenclosed).
#[derive(Debug, Clone, Copy)]
struct TransverseStart {
    sigma_lin: f64,
    regular_at_start: bool,
    adaptive: bool,
    /// The knee's `t0` of a round's rib, where it lies inside the rib.
    knee: Option<f64>,
}

impl TransverseStart {
    const NONE: Self = Self {
        sigma_lin: 0.0,
        regular_at_start: false,
        adaptive: false,
        knee: None,
    };
}

/// Detect whether the rib starts at a smooth transverse crossing (`f_alpha · n_end != 0`) and
/// compute the section-parameter linear term and refinement strategy for `order` 1 or 2.
#[allow(clippy::too_many_arguments)]
fn transverse_start(
    k: &Kernel,
    fillet: &Surface,
    end: &Surface,
    section: usize,
    order: u32,
    fil0: Point2,
    end0: Point2,
    d_sigma: f64,
    d_alpha: f64,
) -> Result<TransverseStart> {
    if order != 1 && order != 2 {
        return Ok(TransverseStart::NONE);
    }
    let (Some([fu, fv, fuu, _, fvv]), Some([eu, ev, euu, euv, evv])) = (
        second_derivs(k, fillet, fil0)?,
        second_derivs(k, end, end0)?,
    ) else {
        return Ok(TransverseStart::NONE);
    };
    let (f_sigma, f_alpha, f_ss, f_aa) = if section == 0 {
        (fu, fv, fuu, fvv)
    } else {
        (fv, fu, fvv, fuu)
    };
    let normal = eu.cross(ev);
    let n_len = normal.length();
    if !n_len.is_finite() || n_len <= EFF_ZERO * eu.length() * ev.length() || n_len <= 0.0 {
        return Ok(TransverseStart::NONE);
    }
    let n = normal / n_len;
    let f_a_len = f_alpha.length();
    if !f_a_len.is_finite() || f_a_len <= EFF_ZERO {
        return Ok(TransverseStart::NONE);
    }
    let h_a = f_alpha.dot(n);
    if !h_a.is_finite() || h_a.abs() <= EFF_ZERO_SQRT * f_a_len {
        return Ok(TransverseStart::NONE);
    }
    // Relative second derivative along the rail: (S_aa - E''(u_a, v_a)) · n, where
    // E_u u_a + E_v v_a is the tangential projection of S_alpha onto T_P E.
    let g00 = eu.dot(eu);
    let g01 = eu.dot(ev);
    let g11 = ev.dot(ev);
    let g_det = g00 * g11 - g01 * g01;
    if !g_det.is_finite() || g_det <= EFF_ZERO * g00 * g11 {
        return Ok(TransverseStart::NONE);
    }
    let f_a_tan = f_alpha - n * h_a;
    let ru = eu.dot(f_a_tan);
    let rv = ev.dot(f_a_tan);
    let u_a = (g11 * ru - g01 * rv) / g_det;
    let v_a = (g00 * rv - g01 * ru) / g_det;
    let e_aa = euu * (u_a * u_a) + euv * (2.0 * u_a * v_a) + evv * (v_a * v_a);
    let h_aa = (f_aa - e_aa).dot(n);
    if !h_aa.is_finite() {
        return Ok(TransverseStart::NONE);
    }
    let linear_term = h_a * d_alpha;
    let quad_term = 0.5 * h_aa * d_alpha * d_alpha;
    let curved = quad_term.abs() > EFF_ZERO_SQRT * f_a_len * d_alpha.abs();
    if order == 1 {
        let c1 = f_sigma.dot(n) * d_sigma;
        if !(c1.is_finite() && linear_term * c1 < 0.0 && h_aa * c1 <= 0.0) {
            return Ok(TransverseStart::NONE);
        }
        let a = h_a.abs();
        let prod = -2.0 * h_aa * c1;
        let b = if prod > 0.0 { prod.sqrt() } else { 0.0 };
        let denom = (a * a + b * b).sqrt() + a;
        let sigma_lin = if denom.is_finite() && denom > 0.0 {
            (2.0 * a / denom).clamp(0.0, 1.0)
        } else {
            0.0
        };
        Ok(TransverseStart {
            sigma_lin,
            regular_at_start: true,
            adaptive: curved,
            knee: None,
        })
    } else {
        let c2 = 0.5 * f_ss.dot(n) * d_sigma * d_sigma;
        if !(c2.is_finite() && curved && linear_term * c2 < 0.0 && h_aa * c2 < 0.0) {
            return Ok(TransverseStart::NONE);
        }
        // `c2 t^2 + linear_term a + quad_term a^2 = 0` on the other end's side:
        // `a = A (sqrt(1 + (t / t0)^2) - 1)`, `t0^2 = linear_term^2 / (-4 quad_term c2)`
        let t0 = 0.5 * linear_term.abs() / (-quad_term * c2).sqrt();
        Ok(TransverseStart {
            sigma_lin: 0.0,
            regular_at_start: true,
            adaptive: true,
            knee: (t0 > 0.0 && t0 < 1.0).then_some(t0),
        })
    }
}

/// `sm_TangentEndRibPoint`: the end rib's point at one fillet section, the point of the
/// fillet surface at section parameter `sigma` on the end surface, by Newton on
/// (`alpha`, the end surface's uv) from the guesses. `section` is the fillet surface's
/// section parameter (0 = u, 1 = v), `alpha` the other one. Returns the solution
/// `(alpha, end uv, point)`, or `None` when Newton does not converge in 40 steps or the
/// system is singular.
///
/// Not upstream: with `shift` (a standoff's `lambda(t) n` at this section, [`Standoff`])
/// the point is the fillet surface's point `X` with `X + shift` on the end surface.
#[allow(clippy::too_many_arguments)]
fn tangent_end_rib_point(
    k: &Kernel,
    fillet: &Surface,
    end: &Surface,
    section: usize,
    sigma: f64,
    alpha: f64,
    end_uv: Point2,
    shift: Option<Vec3>,
) -> Result<Option<(f64, Point2, Point3)>> {
    let mut alpha = alpha;
    let mut end_uv = end_uv;
    for iter in 0..40 {
        let fil_uv = if section == 0 {
            Point2::new(sigma, alpha)
        } else {
            Point2::new(alpha, sigma)
        };
        let (f, f_u, f_v) = first_derivs(k, fillet, fil_uv)?;
        let (e, e_u, e_v) = first_derivs(k, end, end_uv)?;
        let r = match shift {
            Some(shift) => f + shift - e,
            None => f - e,
        };
        let a = if section == 0 { f_v } else { f_u }; // d/d alpha
        let eu = -e_u;
        let ev = -e_v;
        let scale = smax(1.0, f.max_dimension());
        if r.length() <= 4.0 * EFF_ZERO * scale && iter > 0 {
            // the rib's point: on both surfaces, or with a standoff the fillet surface's
            return Ok(Some((alpha, end_uv, if shift.is_some() { f } else { e })));
        }
        let det = a.dot(eu.cross(ev));
        if det.abs() <= EFF_ZERO * a.length() * eu.length() * ev.length() {
            return Ok(None);
        }
        let minus_r = -r;
        let d_a = minus_r.dot(eu.cross(ev)) / det;
        let d_eu = a.dot(minus_r.cross(ev)) / det;
        let d_ev = a.dot(eu.cross(minus_r)) / det;
        alpha += d_a;
        end_uv.x += d_eu;
        end_uv.y += d_ev;
    }
    Ok(None)
}

/// Not upstream (#17744): the rib point `(alpha, end uv, x)` of [`tangent_end_rib_point`]
/// at `sigma`, its Newton steps continued until they settle (`geom::krawczyk::newton`), or
/// the point as it is where they do not move it or fail. The residual stop leaves alpha off
/// by the residual over the Jacobian's least singular value, which vanishes toward the
/// tangent end: on a G3 round's rib 4e-5 along the rail, which the certificate sees at the
/// stations. Only a rib on enclosed faces takes it; one on a face not enclosed keeps
/// upstream's point.
///
/// # Errors
///
/// A cancellation.
fn settled_point(
    k: &Kernel,
    fillet: &Surface,
    end: &Surface,
    section: usize,
    sigma: f64,
    (a, e, x): (f64, Point2, Point3),
    shift: Option<Vec3>,
) -> Result<(f64, Point2, Point3)> {
    let settle = |y: [f64; 3]| -> Result<Linearised<3>> {
        let [a, u, v] = y;
        let fil_uv = if section == 0 {
            Point2::new(sigma, a)
        } else {
            Point2::new(a, sigma)
        };
        let (Ok((f, f_u, f_v)), Ok((x, e_u, e_v))) = (
            first_derivs(k, fillet, fil_uv),
            first_derivs(k, end, Point2::new(u, v)),
        ) else {
            return Ok(None);
        };
        let f_a = if section == 0 { f_v } else { f_u };
        let r = match shift {
            Some(shift) => f + shift - x,
            None => f - x,
        };
        let col = |c: Vec3| [c.x, c.y, c.z];
        Ok(Some(([r.x, r.y, r.z], [col(f_a), col(-e_u), col(-e_v)])))
    };
    let start = [a, e.x, e.y];
    Ok(match newton(start, &settle, &inverse_of_columns3)? {
        Some([a1, u, v]) if [a1, u, v] != start => {
            let e1 = Point2::new(u, v);
            let x1 = first_derivs(k, end, e1).ok().map(|(x1, _, _)| x1);
            // (with a standoff the rib's point is the fillet surface's, `shift` back)
            x1.map_or((a, e, x), |x1| {
                (a1, e1, shift.map_or(x1, |shift| x1 - shift))
            })
        }
        _ => (a, e, x),
    })
}

/// A split bevel ending across a smooth seam. At a near touch a trace can run
/// out on the continuation of the rail beyond its face. Instead hold the two
/// rail crossings and solve across the round that runs on past the seam.
/// Prove the resulting crease over its whole length against both rounds.
pub(super) fn split_mitre(
    k: &Kernel,
    [a, b]: [&Surface; 2],
    [p, q]: [Point3; 2],
    second: bool,
    tol: f64,
) -> Result<super::p4::SrfSrfCurves> {
    use crate::blend::blend_corner::proved_trim::{held_in_domain, proved_trim_gap};
    use crate::surface::procedural_blend::NetScope;
    use crate::surface::surface::p4::NoObject;

    let refused = |reason| SolidError::Unsupported {
        operation: "blend::fillet_geom::tangent_end_rib::split_mitre",
        reason,
    };
    let _scope = NetScope::exact(k);
    let (f, e) = if second { (b, a) } else { (a, b) };
    let foot = |s: &Surface, x| {
        let d = s.drop_point::<NoObject>(
            k,
            x,
            &s.natural_uv_domain_with_nurb(k)?,
            &DropPointOptions::default(),
        )?;
        if d.success && d.gap <= tol {
            Ok(d.result_uv)
        } else {
            Err(refused("the split mitre's end is off its round"))
        }
    };
    let (u0, u1) = (foot(f, p)?, foot(f, q)?);
    let (v0, v1) = (foot(e, p)?, foot(e, q)?);
    let xyz = |uv: Point2| Point3::new(uv.x, uv.y, 0.0);
    // As in section_mitre_curve, double the intervals up to the mitre's work limit.
    // The fillet runs along u. Fix v across it, solving for u and both
    // parameters of the other round from the chord between the known ends.
    let mut spans = 8;
    while spans <= 256 {
        k.check_cancelled(OP_RIB)?;
        let mut ts = vec![0.0];
        let mut xs = vec![p];
        let mut us = vec![xyz(u0)];
        let mut vs = vec![xyz(v0)];
        for i in 1..spans {
            let t = f64::from(i) / f64::from(spans);
            let u = u0 + (u1 - u0) * t;
            let v = v0 + (v1 - v0) * t;
            let (alpha, uv, x) = tangent_end_rib_point(k, f, e, 1, u.y, u.x, v, None)?
                .ok_or_else(|| refused("the split mitre has no crossing at a section"))?;
            ts.push(t);
            xs.push(x);
            us.push(Point3::new(alpha, u.y, 0.0));
            vs.push(xyz(uv));
        }
        ts.push(1.0);
        xs.push(q);
        us.push(xyz(u1));
        vs.push(xyz(v1));
        let fit = |points: &[Point3], dim| {
            BSplineCurve::create_interpolating_curve_with_params(
                ParamMethod::Uniform,
                dim,
                3,
                points,
                &[],
                None,
                false,
                Some(&ts),
            )
        };
        let curve = Curve::from(fit(&xs, 3)?);
        let mut trims = Vec::new();
        for (s, pts) in [(f, us), (e, vs)] {
            let mut trim = fit(&pts, 2)?;
            held_in_domain(&mut trim, &s.natural_uv_domain_with_nurb(k)?)?;
            let trim = Curve::from(trim);
            let proof = proved_trim_gap(k, s, &trim, &curve, curve.natural_interval(), tol)?;
            if proof.is_none() {
                break;
            }
            trims.push(trim);
        }
        if let Ok([u, v]) = <[Curve; 2]>::try_from(trims) {
            let (u, v) = if second { (v, u) } else { (u, v) };
            return Ok(super::p4::SrfSrfCurves {
                curve_3d: Some(curve),
                uv_curve1: Some(u),
                uv_curve2: Some(v),
            });
        }
        spans *= 2;
    }
    Err(refused("the split mitre is not proved on both rounds"))
}

/// The curves of [`tangent_end_rib`].
#[derive(Debug, Clone)]
pub struct TangentEndRib {
    /// `rp3DCurve`.
    pub curve_3d: BSplineCurve,
    /// `rpFilletUV`: its UV curve on the fillet surface.
    pub fillet_uv: BSplineCurve,
    /// `rpEndUV`: its UV curve on the end surface.
    pub end_uv: BSplineCurve,
    /// Not upstream (#17744): the largest distance, certified span by span, of each curve
    /// from the rib of the surfaces as the kernel evaluates them, at the same parameter (the
    /// 3D curve's point, a UV curve's point on its surface), at most the tolerance. A blend
    /// inside a scope that answers by its net is that net; one evaluated by its definition
    /// is the definition. `None` where the rib makes no claim:
    ///
    /// - a face is not enclosed (a STEP, offset, curve-bounded or in-volume face, a cone or
    ///   cylinder, a face in power-basis form, or a definition of contact order 2): the rib
    ///   is built as upstream builds it, on upstream's points and its spans' midpoints;
    /// - the faces are enclosed, but near the tangent end, `[0, t*]`, the rib is not bounded
    ///   within the tolerance (`t*` where the certificate's graded pieces stop): every other
    ///   part of the rib is certified within the tolerance as for `Some`, the first span is
    ///   compared at its midpoint as upstream, and `[0, t*]` carries no claim.
    ///
    /// With a [`Self::standoff`] the rib is the fillet surface's against the end surface
    /// moved by `lambda(t) n` at section `t` ([`Standoff`]), and the end surface's UV
    /// curve is bounded from that rib's foot on the end surface.
    pub bound: Option<f64>,
    /// Not upstream: the standoff `lambda0` of the end surface from the tangent end the rib
    /// was built with ([`Standoff`]), `None` for the rib of the surfaces as they are.
    pub standoff: Option<f64>,
    /// Not upstream: the curves' parameter where the knee of a round's rib ends, at a
    /// tangent end the end surface crosses at a small angle `theta` (a seam taken as
    /// tangent within the angle tolerance): there the rib is the branch of a hyperbola
    /// through the tangent end, `a = A (sqrt(1 + (t / t0)^2) - 1)`, which leaves the tangent
    /// end along the section and turns onto its asymptote within `t0`, on a radius of the
    /// order of `r theta`. This is `t0` from the tangent end, the parameter where the two
    /// terms balance: the rib's edge is cut there where the turn is too sharp for one edge
    /// (`FilletBrep::end_rib_knees`). `None` for every other rib, and where `t0` lies past
    /// the rib.
    pub knee: Option<f64>,
}

/// Not upstream: the standoff of the end surface at a tangent end whose seam the model
/// holds as a touch.
///
/// Where the end face stands off the rail's face by up to what the model allows between
/// their seam and the end face (a side a hair inside or outside a cylinder's tangent plane,
/// joined along one line at the touch, `docs/booleans.md` §6), the tangent end `P`, where
/// the rail crosses the seam, is on the fillet surface and `lambda0` off the end surface
/// along its normal `n` there. The fillet surface `S` then meets the end surface `E` on a
/// curve that misses `P`: it reaches the rail `sqrt(2 |lambda0| / dk)` along it from `P`,
/// `dk` the faces' relative curvature across the seam, or not at all. No curve from `P` is
/// within the tolerance of it near `P`.
///
/// The rib of such an end is the fillet surface's against the end surface moved to the
/// touch, the move taken off toward the far rail: at the curves' parameter `t` the point
/// `X` of the section `sigma(t)` of `S` with `X + lambda(t) n` on `E`,
/// `lambda(t) = lambda0 (1 - s^q)`, `s` the section parameter normalised to `[0, 1]`
/// (`t`, or `t^2` for an odd contact order) and `q` the contact order. It passes through
/// `P`, where it is a true tangent end, and ends on `S ∩ E` at the far rail; `q` at least
/// the contact order keeps the along offset's law `a ~ s^(k/2)` at `P`. Every point of
/// the rib is within `|lambda(t)| <= |lambda0|` of `E`.
#[derive(Debug, Clone, Copy)]
pub(super) struct Standoff {
    /// The end surface's unit normal at the tangent end's foot.
    pub n: Vec3,
    /// The end surface's foot less the tangent end, along `n`.
    pub lambda0: f64,
    /// `lambda(t) = lambda0 (1 - t^power)`: the contact order, twice it where the section
    /// parameter runs as `t^2`.
    pub power: i32,
}

impl Standoff {
    /// `lambda(t)`.
    fn at(&self, t: f64) -> f64 {
        self.lambda0 * (1.0 - det::powi(t, self.power))
    }

    /// `lambda(t) n`.
    fn shift(&self, t: f64) -> Vec3 {
        self.n * self.at(t)
    }
}

/// The standoff of `end` at `tangent_end` ([`Standoff`]) where it is one the rib is built
/// with: not zero (past what two copies of one point differ by in rounding,
/// [`within_contact_tol`]) and within `standoff_tol`, what the model allows between the
/// seam and the end face. `None` otherwise.
fn standoff_at(
    k: &Kernel,
    end: &Surface,
    order: u32,
    tangent_end: Point3,
    standoff_tol: f64,
) -> Result<Option<Standoff>> {
    // (a NaN allows none)
    if standoff_tol.is_nan() || standoff_tol <= 0.0 {
        return Ok(None);
    }
    let dom = end.natural_uv_domain_with_nurb(k)?;
    let foot = end.drop_point::<crate::surface::surface::p4::NoObject>(
        k,
        tangent_end,
        &dom,
        &DropPointOptions::default(),
    )?;
    if !foot.success {
        return Ok(None);
    }
    let (at, e_u, e_v) = first_derivs(k, end, foot.result_uv)?;
    let normal = e_u.cross(e_v);
    let length = normal.length();
    if length.is_nan() || length <= 0.0 {
        return Ok(None);
    }
    let n = normal / length;
    let lambda0 = (at - tangent_end).dot(n);
    let size = smax(at.max_dimension(), tangent_end.max_dimension());
    let odd = order % 2 == 1;
    let Some(power) = i32::try_from(order)
        .ok()
        .and_then(|q| q.checked_mul(if odd { 2 } else { 1 }))
    else {
        return Ok(None);
    };
    let held = !within_contact_tol(lambda0.abs(), 0.0, size)
        && within_contact_tol(lambda0.abs(), standoff_tol, size);
    Ok(held.then_some(Standoff { n, lambda0, power }))
}

/// `sm_TangentEndRib`: the end rib of a fillet at a tangent end, the fillet surface's
/// intersection with the end surface from the tangent end `tangent_end` (on one rail,
/// where the fillet surface touches the end surface) to `other_end` (on the other rail).
///
/// The rib is solved section by section from the tangent end outward, each point exact
/// (`sm_TangentEndRibPoint`), and never marched into the tangent end, where the two
/// surfaces touch. With `s` the section parameter from the tangent end's rail and `a`
/// the along parameter, `a ~ s^(k/2)` there (`order` is `k`,
/// [`section_contact_order`]); the rib is taken in `t` with `s ~ t^2` for odd `k` and
/// `s ~ t` for even `k`, in which `a` is analytic. The three curves (3D, on the fillet
/// surface, on the end surface) interpolate the same exact points in `t`, the stations
/// doubled from 8 to 1024 until each span is certified within `approx_tol` (not upstream,
/// #17744: upstream compares the span's midpoint with the exact point there; the certificate
/// bounds every parameter of the span, `certificate`, and the largest bound is
/// [`TangentEndRib::bound`]; where a face is not enclosed, the span's midpoint is compared
/// as upstream; where only the tangent end's piece `[0, t*]` is not bounded, the first span
/// is compared at its midpoint as upstream, the rest certified, and the rib has no bound).
/// For odd `k` past 1 (the fork's tangency-labs/smlib@cd47efd) the
/// curves have zero speed at the tangent end: their first derivative there is zero
/// (the first two control points coincide) and their second the exact
/// `2 (s1 - s0) dX/ds`, `X` the fillet surface along its section, both interpolated as
/// end conditions; only the spans not certified are halved, from 8 uniform ones. With `reverse` the rib runs from `other_end` to `tangent_end`.
///
/// Not upstream (#10876): with `stop`, the rib is the piece from the tangent end to `stop`, a
/// point of the fillet surface and the end surface between the rails (where the rib passes
/// onto the next cliff face across a tangent seam, `FilletCorner::seam_cap`). `other_end`, on
/// the other rail, then only orients the section (it need not lie on the end surface), and
/// the piece is solved and fitted from the tangent end to `stop` as the whole rib is to
/// `other_end`; with `reverse` it runs from `stop` to the tangent end.
///
/// Not upstream: `standoff_tol` is what the model allows between the tangent end's seam
/// and the end face (the gap its edge check takes, 0 where the end surface is no face's). A
/// rib that no station count certifies, at a tangent end the end surface stands off by a
/// standoff within it, is the rib of that standoff ([`Standoff`]); every other rib is the
/// rib of the surfaces as they are, built as without it.
///
/// # Errors
///
/// `SM_ERR` throughout: [`BlendFailure::RibPointNotDropped`] when the drop of an end or
/// of the stop onto either surface stops without a foot; a [`BlendFailure::Defect`] when an
/// end or the stop lies off either surface, the ends are not on the fillet surface's two
/// rails or lie on one section, the stop is not strictly between the rails on the other
/// rail's side, the rib does not reach its other end, or, for a zero-speed rib, the fillet
/// surface's section leaves the end surface's tangent plane there or an interpolation's
/// second control point leaves its end; [`BlendFailure::TangentEndSingular`] when the end
/// surface is singular at a zero-speed rib's tangent end;
/// [`BlendFailure::RibStationNotSolved`] when a zero-speed rib's midpoint, or a station or a
/// span's midpoint at the last span count tried, has no exact point;
/// [`BlendFailure::RibFitCap`] where a face is not enclosed and no station count gives the
/// rib's midpoints within tolerance; [`BlendFailure::NotCertified`] (#17744)
/// where both faces are enclosed and no station count certifies the rib within tolerance;
/// those of the drops, evaluations and fits.
#[allow(clippy::too_many_arguments)] // one upstream routine
pub fn tangent_end_rib(
    k: &Kernel,
    fillet: &Surface,
    end: &Surface,
    order: u32,
    tangent_end: Point3,
    other_end: Point3,
    stop: Option<Point3>,
    reverse: bool,
    approx_tol: f64,
    standoff_tol: f64,
) -> Result<TangentEndRib> {
    tangent_end_rib_at_seam(
        k,
        fillet,
        end,
        order,
        tangent_end,
        other_end,
        stop,
        reverse,
        approx_tol,
        standoff_tol,
        false,
    )
}

/// Not upstream (#14073): the other end of the fillet surface's section through
/// `tangent_end`, a point of one of its rails: the `other_end` that orients a rib run to a
/// stop (the split end of a bevel at a tangent seam, where the smaller round's rail crosses
/// this round). The rails bound the fillet surface across its sections, so the point is the
/// surface at the far side of the section parameter's interval.
///
/// # Errors
///
/// [`BlendFailure::RibPointNotDropped`] when `tangent_end` does not drop onto the fillet
/// surface; a [`BlendFailure::Defect`] when it lies off the surface, or on no rail (on no
/// side of either parameter's interval, or on a side of both); those of the evaluation.
pub(super) fn section_other_rail_end(
    k: &Kernel,
    fillet: &Surface,
    tangent_end: Point3,
    approx_tol: f64,
) -> Result<Point3> {
    let dom = fillet.natural_uv_domain_with_nurb(k)?;
    let d = fillet.drop_point::<crate::surface::surface::p4::NoObject>(
        k,
        tangent_end,
        &dom,
        &DropPointOptions::default(),
    )?;
    if !d.success {
        return Err(not_dropped(RibPoint::TangentEnd, false, approx_tol));
    }
    if d.gap > approx_tol {
        return Err(defect(OP_RIB, END_OFF_FILLET));
    }
    let uv = d.result_uv;
    // the far side of `ivl` where `x` is on one of its sides, as the rib's own test reads it
    let far = |x: f64, ivl: crate::geom::extent1d::Extent1d| {
        let tol = EFF_ZERO_SQRT * smax(1.0, ivl.length());
        if (x - ivl.min()).abs() <= tol {
            Some(ivl.max())
        } else if (x - ivl.max()).abs() <= tol {
            Some(ivl.min())
        } else {
            None
        }
    };
    let across = match (far(uv.x, dom.u_interval()), far(uv.y, dom.v_interval())) {
        (Some(u), None) => Point2::new(u, uv.y),
        (None, Some(v)) => Point2::new(uv.x, v),
        _ => return Err(defect(OP_RIB, TANGENT_END_OFF_ONE_RAIL)),
    };
    fillet.evaluate_point(k, across)
}

/// [`tangent_end_rib`] at a tangent end on a continued seam. The rail's point is on its
/// own support and proved within the seam's tolerance of the end face, so the seam is a
/// touch. Where that point stands off the end surface ([`standoff_at`]: not zero, within
/// what the model allows), the curve of the surfaces as they are misses it and no rib
/// from it is certified (`docs/generic-blend.md` §3.1), so the end is the rib of the
/// standoff, chosen before any rib is built; its trims are proved on both surfaces as
/// they are, within the tolerances, and its failures are returned as they are. Where it
/// does not, the end is the tangent end of [`tangent_end_rib`].
#[allow(clippy::too_many_arguments)] // the same inputs as tangent_end_rib
pub(super) fn tangent_end_rib_at_seam(
    k: &Kernel,
    fillet: &Surface,
    end: &Surface,
    order: u32,
    tangent_end: Point3,
    other_end: Point3,
    stop: Option<Point3>,
    reverse: bool,
    approx_tol: f64,
    standoff_tol: f64,
    continued_seam: bool,
) -> Result<TangentEndRib> {
    // the touch's standoff, from the contact geometry alone (an event, not a retry)
    let touch = if continued_seam {
        standoff_at(k, end, order, tangent_end, standoff_tol)?
    } else {
        None
    };
    if let Some(standoff) = touch {
        let rib = rib_of(
            k,
            fillet,
            end,
            order,
            tangent_end,
            other_end,
            stop,
            reverse,
            approx_tol,
            Some(standoff),
            &core::cell::Cell::new(false),
            true,
        )?;
        prove_rib_trims(
            k,
            &rib,
            [fillet, end],
            [approx_tol, standoff_tol.max(approx_tol)],
        )?;
        return Ok(rib);
    }
    // "Certify geometry" off: the rib sampled, as upstream builds it (its spans' midpoints
    // against the exact points there, no enclosure, no bound), as the fast blends decide their
    // spans by their sampled error. A rib that does not build that way is built as the proofs
    // build it, below, its standoff included
    if k.uncertified() {
        match rib_of(
            k,
            fillet,
            end,
            order,
            tangent_end,
            other_end,
            stop,
            reverse,
            approx_tol,
            None,
            &core::cell::Cell::new(false),
            false,
        ) {
            Ok(rib) => return Ok(rib),
            Err(e) if e.is_unported_or_cancelled() => return Err(e),
            Err(_) => {}
        }
    }
    // whether the rib of the surfaces as they are found no certified rib on enclosed faces:
    // not certified, or its stations stopped where a certified rib was sought
    let not_certified = core::cell::Cell::new(false);
    let plain = rib_of(
        k,
        fillet,
        end,
        order,
        tangent_end,
        other_end,
        stop,
        reverse,
        approx_tol,
        None,
        &not_certified,
        true,
    );
    if !(plain.is_err() && not_certified.get()) {
        return plain;
    }
    let Some(standoff) = standoff_at(k, end, order, tangent_end, standoff_tol)? else {
        return plain;
    };
    rib_of(
        k,
        fillet,
        end,
        order,
        tangent_end,
        other_end,
        stop,
        reverse,
        approx_tol,
        Some(standoff),
        &core::cell::Cell::new(false),
        true,
    )
}

/// Prove each finished trim in its surface's own chart. The rib's solution
/// certificate does not enclose every surface kind, including cones and cylinders.
pub(super) fn prove_rib_trims(
    k: &Kernel,
    rib: &TangentEndRib,
    [fillet, end]: [&Surface; 2],
    [fillet_tol, end_tol]: [f64; 2],
) -> Result<()> {
    let edge = Curve::from(rib.curve_3d.clone());
    let interval = edge.natural_interval();
    for (face, uv, tol) in [
        (fillet, &rib.fillet_uv, fillet_tol),
        (end, &rib.end_uv, end_tol),
    ] {
        let uv = Curve::from(uv.clone());
        let gap = trim_same_parameter_gap_bound_within(
            k,
            face,
            &edge,
            &uv,
            [interval.min(), interval.max()],
            0.0,
            [tol, tol],
            None,
        )?;
        if !gap.is_some_and(|gap| gap <= tol) {
            return Err(SolidError::blend(
                OP_RIB,
                BlendFailure::NotCertified {
                    halvings: 0,
                    stations: rib.curve_3d.number_control_points()?,
                },
            ));
        }
    }
    Ok(())
}

/// [`tangent_end_rib`]'s rib: of the surfaces as they are, or with `standoff` of the end
/// surface moved by it ([`Standoff`]); certified where `enclose` and both faces are enclosed,
/// else built as upstream builds it. `not_certified` is set where the rib fails on
/// enclosed faces without a certified rib ([`tangent_end_rib_with`]).
#[allow(clippy::too_many_arguments)] // one upstream routine
fn rib_of(
    k: &Kernel,
    fillet: &Surface,
    end: &Surface,
    order: u32,
    tangent_end: Point3,
    other_end: Point3,
    stop: Option<Point3>,
    reverse: bool,
    approx_tol: f64,
    standoff: Option<Standoff>,
    not_certified: &core::cell::Cell<bool>,
    enclose: bool,
) -> Result<TangentEndRib> {
    tangent_end_rib_with(
        k,
        fillet,
        end,
        order,
        [tangent_end, other_end],
        stop,
        reverse,
        approx_tol,
        standoff,
        not_certified,
        enclose,
        &|solve, t, alpha, uv| solve(t, alpha, uv),
    )
}

/// The exact rib point at `t` from a guess `(alpha, end uv)`: `(alpha, end uv, point)`, or
/// `None` where its solve stops.
type RibSolve<'a> = dyn Fn(f64, f64, Point2) -> Result<Option<(f64, Point2, Point3)>> + 'a;

/// How [`tangent_end_rib_with`] takes each exact rib point: given the routine's own solve and
/// the point's `(t, alpha, end uv)`.
type RibSolveWith<'a> =
    dyn Fn(&RibSolve<'_>, f64, f64, Point2) -> Result<Option<(f64, Point2, Point3)>> + 'a;

/// [`rib_of`], each of its exact rib points (the stations', the midpoints' and the
/// certificate's) taken through `solve_with`, its faces enclosed for the certificate only with
/// `enclose` (otherwise as upstream builds the rib, on its spans' midpoints), given the routine's own solve and the point's
/// `(t, alpha, end uv)`, and `not_certified` set where, on enclosed faces, no station count
/// certified a rib: [`BlendFailure::NotCertified`], or a station's or a regular rib's
/// midpoint's solve that stopped at the last span count ([`BlendFailure::RibStationNotSolved`]),
/// so [`tangent_end_rib`] tries the rib at a standoff for each as before those stops were
/// named. [`rib_of`] passes the solve on as it is; a test stops chosen
/// solves to reach the refinement's ends.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)] // one upstream routine
fn tangent_end_rib_with(
    k: &Kernel,
    fillet: &Surface,
    end: &Surface,
    order: u32,
    [tangent_end, other_end]: [Point3; 2],
    stop: Option<Point3>,
    reverse: bool,
    approx_tol: f64,
    standoff: Option<Standoff>,
    not_certified: &core::cell::Cell<bool>,
    enclose: bool,
    solve_with: &RibSolveWith<'_>,
) -> Result<TangentEndRib> {
    // both ends on the fillet surface and on the end surface
    let fil_dom = fillet.natural_uv_domain_with_nurb(k)?;
    let end_dom = end.natural_uv_domain_with_nurb(k)?;
    let opts = DropPointOptions::default();
    let mut fil_uv = [Point2::new(0.0, 0.0); 2];
    let mut end_uv = [Point2::new(0.0, 0.0); 2];
    for (kk, p) in [tangent_end, other_end].into_iter().enumerate() {
        let point = if kk == 0 {
            RibPoint::TangentEnd
        } else {
            RibPoint::OtherEnd
        };
        let d =
            fillet.drop_point::<crate::surface::surface::p4::NoObject>(k, p, &fil_dom, &opts)?;
        if !d.success {
            return Err(not_dropped(point, false, approx_tol));
        }
        if d.gap > approx_tol {
            // an end of the rib is off the fillet surface
            return Err(defect(OP_RIB, END_OFF_FILLET));
        }
        // with a stop, the other rail's end orients the section only: it is off the end
        // surface where the rib passes onto the next face before reaching it
        if kk == 1 && stop.is_some() {
            if let Some(f) = fil_uv.get_mut(kk) {
                *f = d.result_uv;
            }
            continue;
        }
        let e = end.drop_point::<crate::surface::surface::p4::NoObject>(k, p, &end_dom, &opts)?;
        if !e.success {
            return Err(not_dropped(point, true, approx_tol));
        }
        if e.gap > approx_tol {
            // an end of the rib is off the end surface
            return Err(defect(OP_RIB, END_OFF_END_SURFACE));
        }
        if let (Some(f), Some(g)) = (fil_uv.get_mut(kk), end_uv.get_mut(kk)) {
            *f = d.result_uv;
            *g = e.result_uv;
        }
    }
    let [fil0, fil1] = fil_uv;
    let [mut end0, mut end1] = end_uv;

    // the section parameter: the rails bound the fillet surface across it, one end on each
    let u_ivl = fil_dom.u_interval();
    let v_ivl = fil_dom.v_interval();
    let tol_u = EFF_ZERO_SQRT * smax(1.0, u_ivl.length());
    let tol_v = EFF_ZERO_SQRT * smax(1.0, v_ivl.length());
    let across = |a: f64, b: f64, ivl: crate::geom::extent1d::Extent1d, tol: f64| {
        ((a - ivl.min()).abs() <= tol && (b - ivl.max()).abs() <= tol)
            || ((a - ivl.max()).abs() <= tol && (b - ivl.min()).abs() <= tol)
    };
    let section = if across(fil0.x, fil1.x, u_ivl, tol_u) {
        0
    } else if across(fil0.y, fil1.y, v_ivl, tol_v) {
        1
    } else {
        // the rib's ends are not on the fillet surface's two rails
        return Err(defect(OP_RIB, ENDS_NOT_ON_RAILS));
    };
    let (sigma0, mut sigma1, alpha0, mut alpha1) = if section == 0 {
        (fil0.x, fil1.x, fil0.y, fil1.y)
    } else {
        (fil0.y, fil1.y, fil0.x, fil1.x)
    };
    // Not upstream (#10876): the piece to `stop`, between the rails on the other rail's side
    let mut last_point = other_end;
    if let Some(stop) = stop {
        let d =
            fillet.drop_point::<crate::surface::surface::p4::NoObject>(k, stop, &fil_dom, &opts)?;
        if !d.success {
            return Err(not_dropped(RibPoint::Stop, false, approx_tol));
        }
        if d.gap > approx_tol {
            return Err(defect(OP_RIB, STOP_OFF_FILLET)); // the rib's stop is off the fillet surface
        }
        let e =
            end.drop_point::<crate::surface::surface::p4::NoObject>(k, stop, &end_dom, &opts)?;
        if !e.success {
            return Err(not_dropped(RibPoint::Stop, true, approx_tol));
        }
        if e.gap > approx_tol {
            return Err(defect(OP_RIB, STOP_OFF_END_SURFACE)); // the rib's stop is off the end surface
        }
        let (sigma_stop, alpha_stop) = if section == 0 {
            (d.result_uv.x, d.result_uv.y)
        } else {
            (d.result_uv.y, d.result_uv.x)
        };
        let tol_sigma = if section == 0 { tol_u } else { tol_v };
        // strictly inside, towards the other rail (a NaN fails)
        let between = (sigma_stop - sigma0) * (sigma1 - sigma0) > 0.0
            && (sigma_stop - sigma0).abs() > tol_sigma
            && (sigma1 - sigma_stop).abs() > tol_sigma
            && (sigma1 - sigma_stop) * (sigma1 - sigma0) > 0.0;
        if !between {
            return Err(defect(OP_RIB, STOP_NOT_BETWEEN_RAILS)); // the rib's stop is not between the rails
        }
        sigma1 = sigma_stop;
        alpha1 = alpha_stop;
        end1 = e.result_uv;
        last_point = stop;
    }
    align_closed_end_uv(
        k,
        end,
        &end_dom,
        &mut end0,
        &mut end1,
        tangent_end,
        last_point,
        approx_tol,
    )?;
    if (alpha1 - alpha0).abs() <= EFF_ZERO_SQRT * smax(1.0, alpha0.abs()) {
        // the rib's ends lie on one section
        return Err(defect(OP_RIB, ENDS_ON_ONE_SECTION));
    }
    let odd = order % 2 == 1;
    // The curves' parameter is t. For an odd order past 1 the rib leaves the tangent end
    // with zero speed in t (a ~ t^k with s ~ t^2): the curves' end conditions there, the
    // first derivative zero and the second 2 (s1 - s0) times the fillet surface's
    // derivative along its section (on the fillet surface's UV: that section direction;
    // on the end surface's: the uv derivative that maps to it, in its tangent plane)
    // (the fork's tangency-labs/smlib@cd47efd).
    let zero_speed = odd && order > 1;

    // the faces as the certificate encloses them (#17744): the surfaces the kernel
    // evaluates; where one is not enclosed, the rib is built as upstream builds it, its
    // spans' midpoints against the exact points there, with no bound
    let faces = match (
        enclose
            .then(|| certificate::Face::of(k, fillet))
            .transpose()?
            .flatten(),
        enclose
            .then(|| certificate::Face::of(k, end))
            .transpose()?
            .flatten(),
    ) {
        (Some(f), Some(e)) => Some((f, e)),
        _ => None,
    };
    let certified = faces.is_some();

    let transverse = if standoff.is_none() && !zero_speed {
        transverse_start(
            k,
            fillet,
            end,
            section,
            order,
            fil0,
            end0,
            sigma1 - sigma0,
            alpha1 - alpha0,
        )?
    } else {
        TransverseStart::NONE
    };
    let sigma_lin = transverse.sigma_lin;
    let sigma_at = |t: f64| {
        let s = if odd {
            if sigma_lin > 0.0 {
                t * (sigma_lin + (1.0 - sigma_lin) * t)
            } else {
                t * t
            }
        } else {
            t
        };
        sigma0 + (sigma1 - sigma0) * s
    };
    let adaptive = zero_speed || transverse.adaptive;
    let (d2_x, d2_fil, d2_end) = if zero_speed {
        let (_, f_u, f_v) = first_derivs(k, fillet, fil0)?;
        let (_, e_u, e_v) = first_derivs(k, end, end0)?;
        let two_d_sigma = 2.0 * (sigma1 - sigma0);
        let d2_x = (if section == 0 { f_u } else { f_v }) * two_d_sigma;
        let d2_fil = if section == 0 {
            Vec3::new(two_d_sigma, 0.0, 0.0)
        } else {
            Vec3::new(0.0, two_d_sigma, 0.0)
        };
        // E_u u'' + E_v v'' = X'': the normal equations of the end surface's tangent plane
        let a = e_u.dot(e_u);
        let b = e_u.dot(e_v);
        let c = e_v.dot(e_v);
        let det = a * c - b * b;
        if det <= EFF_ZERO * a * c {
            // the end surface is singular at the tangent end: no zero-speed rib is built
            // at a singular point of its parametrization
            return Err(SolidError::blend(
                OP_RIB,
                BlendFailure::TangentEndSingular {
                    u: end0.x,
                    v: end0.y,
                },
            ));
        }
        let r_u = e_u.dot(d2_x);
        let r_v = e_v.dot(d2_x);
        let d2_end = Vec3::new((c * r_u - b * r_v) / det, (a * r_v - b * r_u) / det, 0.0);
        // X'' lies in the end surface's tangent plane: the fillet surface touches it there
        let off_plane = d2_x - e_u * d2_end.x - e_v * d2_end.y;
        if off_plane.length() > EFF_ZERO_SQRT * smax(1.0, d2_x.length()) {
            // the fillet surface's section leaves the end surface's tangent plane at the
            // tangent end
            return Err(defect(OP_RIB, SECTION_OFF_TANGENT_PLANE));
        }
        (d2_x, d2_fil, d2_end)
    } else {
        (Vec3::ZERO, Vec3::ZERO, Vec3::ZERO)
    };
    // One curve through the points at their stations `ts`: in the zero-speed case with
    // those end conditions.
    let interpolate = |pts: &[Point3], ts: &[f64], d2: Vec3| -> Result<BSplineCurve> {
        if zero_speed {
            let mut c = BSplineCurve::create_interpolating_curve_with_params(
                ParamMethod::Uniform,
                3,
                3,
                pts,
                &[Vec3::ZERO],
                Some(&[d2]),
                false,
                Some(ts),
            )?;
            // The zero first derivative is the first two control points' coincidence:
            // the interpolation's solve gives the second to rounding, and it is the
            // first.
            if c.number_control_points()? < 2 {
                return Err(defect(OP_RIB, INTERPOLATION_TOO_FEW_POINTS));
            }
            let (cpt0, _) = c.control_point(ControlPointForm::NonRational, 0)?;
            let (cpt1, _) = c.control_point(ControlPointForm::NonRational, 1)?;
            if cpt1.distance(cpt0) > EFF_ZERO_SQRT * smax(1.0, cpt0.max_dimension()) {
                // the zero-speed end's interpolation leaves its end
                return Err(defect(OP_RIB, ZERO_SPEED_END_MOVED));
            }
            c.set_control_point(ControlPointForm::NonRational, 1, cpt0, 1.0)?;
            return Ok(c);
        }
        BSplineCurve::interpolate_points(pts, Some(ts), 3, None, None, false, ParamMethod::Uniform)
    };

    // the exact rib point at t, from a guess; on the other end's side of the tangent end;
    // settled where both faces are enclosed (#17744, [`settled_point`]), upstream's point
    // where a face is not
    // (`<= 0.0` fails the point; a NaN product keeps it, as upstream's test)
    #[allow(clippy::neg_cmp_op_on_partial_ord)]
    let on_other_ends_side = |a: f64| !((a - alpha0) * (alpha1 - alpha0) <= 0.0);
    let exact = |t: f64, alpha: f64, uv: Point2| -> Result<Option<(f64, Point2, Point3)>> {
        let sigma = sigma_at(t);
        let shift = standoff.map(|s| s.shift(t));
        let Some(mut point) =
            tangent_end_rib_point(k, fillet, end, section, sigma, alpha, uv, shift)?
        else {
            return Ok(None);
        };
        // Not upstream (T-6526): near a tangent end the fillet surface and the end surface
        // cross in two branches through it, one each side, and from a guess close to the end
        // the solve can take the branch on the tangent end's far side. That point mirrored
        // through the tangent end (in alpha and the end surface's uv) is the guess for the
        // branch towards the other end.
        if !on_other_ends_side(point.0) {
            let (a, e, _) = point;
            let mirrored = (
                2.0 * alpha0 - a,
                Point2::new(2.0 * end0.x - e.x, 2.0 * end0.y - e.y),
            );
            match tangent_end_rib_point(
                k, fillet, end, section, sigma, mirrored.0, mirrored.1, shift,
            )? {
                Some(again) if on_other_ends_side(again.0) => point = again,
                _ => return Ok(None),
            }
        }
        let found = if certified {
            settled_point(k, fillet, end, section, sigma, point, shift)?
        } else {
            point
        };
        Ok(Some(found).filter(|&(a, _, _)| on_other_ends_side(a)))
    };
    let solve = |t: f64, alpha: f64, uv: Point2| solve_with(&exact, t, alpha, uv);
    let rib_newton = |t: f64, y: [f64; 3]| -> Result<Option<[f64; 3]>> {
        let [a, u, v] = y;
        Ok(solve(t, a, Point2::new(u, v))?.map(|(a, e, _)| [a, e.x, e.y]))
    };

    // The stations, and the exact points there. A regular rib's stations are
    // t = j / spans, the spans doubled until the curves are within the tolerance. A
    // zero-speed rib's are refined where they are not: only the spans not certified
    // (#17744; upstream: whose midpoint is off) are halved, at their exact midpoint, so the stations follow the rib's own
    // smoothness in t, the tangent end costing none.
    let mut ts: Vec<f64> = Vec::new();
    let mut alphas: Vec<f64> = Vec::new();
    let mut es: Vec<Point2> = Vec::new();
    let mut xs: Vec<Point3> = Vec::new();
    let max_spans: usize = 1024;
    let mut spans: usize = 8;
    let mut stations = false;
    let mut halvings = 0;
    // a zero-speed rib's midpoint without an exact point ends the refinement (upstream's
    // break), with upstream's failure, not as not certified
    let mut unsolved = false;
    // the station or midpoint whose exact point was last not found
    let mut unsolved_at = f64::NAN;
    // the last span count tried stopped at a station or a span's midpoint without its exact
    // point: no fit was built, or the one built was not measured against the tolerance
    let mut stations_stopped = false;
    while spans <= max_spans {
        if !stations {
            // stations t = j / spans, solved from the tangent end outward
            ts.clear();
            alphas.clear();
            es.clear();
            xs.clear();
            ts.push(0.0);
            alphas.push(alpha0);
            es.push(end0);
            xs.push(tangent_end);
            let mut all = true;
            for jj in 1..=spans {
                #[allow(clippy::cast_precision_loss)] // at most 1024
                let t = jj as f64 / spans as f64;
                // guess: the chord to the other end first, then the last two points
                // carried on
                let (mut alpha, mut uv) = if jj == 1 {
                    (
                        alpha0 + (alpha1 - alpha0) * t,
                        Point2::new(
                            end0.x + (end1.x - end0.x) * t,
                            end0.y + (end1.y - end0.y) * t,
                        ),
                    )
                } else {
                    let (Some(&a1), Some(&a2), Some(&e1), Some(&e2)) = (
                        alphas.get(jj - 1),
                        alphas.get(jj - 2),
                        es.get(jj - 1),
                        es.get(jj - 2),
                    ) else {
                        return Err(defect(OP_RIB, GUESS_STATIONS_GONE));
                    };
                    (
                        2.0 * a1 - a2,
                        Point2::new(2.0 * e1.x - e2.x, 2.0 * e1.y - e2.y),
                    )
                };
                if jj == spans {
                    alpha = alpha1;
                    uv = end1;
                }
                let Some((a, e, x)) = solve(t, alpha, uv)? else {
                    all = false;
                    unsolved_at = t;
                    break;
                };
                ts.push(t);
                alphas.push(a);
                es.push(e);
                xs.push(x);
            }
            if !all {
                stations_stopped = true;
                spans *= 2;
                continue;
            }
            stations_stopped = false;
            let last = xs
                .get_mut(spans)
                .ok_or_else(|| defect(OP_RIB, LAST_STATION_GONE))?;
            if last.distance(last_point) > approx_tol {
                // the rib does not reach its other end
                return Err(defect(OP_RIB, RIB_MISSES_OTHER_END));
            }
            *last = last_point;
            stations = true;
        }

        // the three curves through the exact points
        let mut fil_pts = Vec::new();
        let mut end_pts = Vec::new();
        for ((&t, &a), e) in ts.iter().zip(&alphas).zip(&es) {
            let sig = sigma_at(t);
            fil_pts.push(if section == 0 {
                Point3::new(sig, a, 0.0)
            } else {
                Point3::new(a, sig, 0.0)
            });
            end_pts.push(Point3::new(e.x, e.y, 0.0));
        }
        let mut c3d = interpolate(&xs, &ts, d2_x)?;
        let mut c_fil = interpolate(&fil_pts, &ts, d2_fil)?;
        let mut c_end = interpolate(&end_pts, &ts, d2_end)?;

        // each span's certified bound (#17744); the spans not bounded within the tolerance,
        // with the exact rib point at their midpoint
        let rib = match &faces {
            Some((fillet, end)) => Some(certificate::Rib {
                kernel: k,
                fillet,
                end,
                section,
                sigma0,
                d_sigma: sigma1 - sigma0,
                sigma_lin,
                odd,
                order,
                curves: [
                    NurbsCurve::of(&c3d)?,
                    NurbsCurve::of(&c_fil)?,
                    NurbsCurve::of(&c_end)?,
                ],
                standoff,
                start: core::cell::Cell::new(0),
            }),
            None => None,
        };
        let mut solved = true;
        let mut off: Vec<(usize, f64, Point2, Point3)> = Vec::new();
        let mut bound = 0.0_f64;
        // the tangent end's span certified down to t* only: [0, t*] carries no claim
        let mut open = false;
        for jj in 0..spans {
            if !(adaptive || off.is_empty()) {
                break;
            }
            let (Some(&t0), Some(&t1), Some(&a0), Some(&a1), Some(&e0), Some(&e1)) = (
                ts.get(jj),
                ts.get(jj + 1),
                alphas.get(jj),
                alphas.get(jj + 1),
                es.get(jj),
                es.get(jj + 1),
            ) else {
                return Err(defect(OP_RIB, SPAN_ENDS_GONE));
            };
            let t = 0.5 * (t0 + t1);
            let alpha = 0.5 * (a0 + a1);
            let uv = Point2::new(0.5 * (e0.x + e1.x), 0.5 * (e0.y + e1.y));
            let mut upstream_check = rib.is_none();
            if let Some(rib) = &rib {
                let ends = ((t0, [a0, e0.x, e0.y]), (t1, [a1, e1.x, e1.y]));
                let within = if jj == 0 {
                    let direct = if transverse.regular_at_start {
                        rib.span_bound(&rib_newton, ends.0, ends.1, approx_tol)?
                    } else {
                        certificate::Bound::Unenclosed
                    };
                    match direct {
                        certificate::Bound::Unenclosed => {
                            // the span at the tangent end, on pieces graded toward it
                            rib.first_span_bound(&rib_newton, ends.0 .1, ends.1, approx_tol)?
                        }
                        other => other,
                    }
                } else {
                    rib.span_bound(&rib_newton, ends.0, ends.1, approx_tol)?
                };
                match within {
                    certificate::Bound::Within(d) if d <= approx_tol => {
                        bound = bound.max(d);
                        continue;
                    }
                    // certified down to t* below t1, [0, t*] not bounded: the span is
                    // compared at its midpoint as upstream compares it, and the rib makes
                    // no claim
                    certificate::Bound::Open => {
                        open = true;
                        upstream_check = true;
                    }
                    _ => {}
                }
            }
            let Some((alpha, uv, exact)) = solve(t, alpha, uv)? else {
                solved = false;
                unsolved_at = t;
                break;
            };
            // a face not enclosed, or the tangent end's span open: upstream's check, the
            // span's midpoint against the exact rib point there
            if upstream_check {
                let off_at = |t: f64, exact: Point3| -> Result<bool> {
                    let on_3d = c3d.evaluate_point(t)?;
                    let on_fil_uv = c_fil.evaluate_point(t)?;
                    let on_end_uv = c_end.evaluate_point(t)?;
                    let on_fil = fillet.evaluate_point(k, Point2::new(on_fil_uv.x, on_fil_uv.y))?;
                    let on_end = end.evaluate_point(k, Point2::new(on_end_uv.x, on_end_uv.y))?;
                    // the rib's foot on the end surface: the rib's point, or with a standoff
                    // that point moved by it
                    let foot = standoff.map_or(exact, |s| exact + s.shift(t));
                    Ok(on_3d.distance(exact) > approx_tol
                        || on_fil.distance(exact) > approx_tol
                        || on_end.distance(foot) > approx_tol)
                };
                if !off_at(t, exact)? {
                    // Not upstream: a rib sampled instead of certified ("Certify geometry"
                    // off, `enclose` false) is compared at its span's quarter points too,
                    // a quarter point whose solve stops counting as off, so a rib that leaves
                    // a surface between a station and the midpoint (#17744) is refined
                    let mut sampled_off = false;
                    if !enclose {
                        let mid = |a: Point2, b: Point2| {
                            Point2::new(0.5 * (a.x + b.x), 0.5 * (a.y + b.y))
                        };
                        for (q, a_guess, uv_guess) in [
                            (0.25, 0.5 * (a0 + alpha), mid(e0, uv)),
                            (0.75, 0.5 * (alpha + a1), mid(uv, e1)),
                        ] {
                            let tq = t0 + q * (t1 - t0);
                            match solve(tq, a_guess, uv_guess)? {
                                Some((_, _, at)) if !off_at(tq, at)? => {}
                                _ => {
                                    sampled_off = true;
                                    break;
                                }
                            }
                        }
                    }
                    if !sampled_off {
                        continue;
                    }
                }
            }
            off.push((jj, alpha, uv, exact));
        }

        if solved && off.is_empty() {
            c_fil.convert_to_2d()?;
            c_end.convert_to_2d()?;
            let ivl = c3d.natural_interval();
            if reverse {
                c3d.reverse_parameterization(&ivl)?;
                c_fil.reverse_parameterization(&ivl)?;
                c_end.reverse_parameterization(&ivl)?;
            }
            // the knee's end in the curves' parameter: the stations' `t`, from the other
            // end where the rib is reversed
            let knee = transverse.knee.map(|t0| {
                if reverse {
                    ivl.min() + ivl.max() - t0
                } else {
                    t0
                }
            });
            return Ok(TangentEndRib {
                curve_3d: c3d,
                fillet_uv: c_fil,
                end_uv: c_end,
                bound: (rib.is_some() && !open).then_some(bound),
                standoff: standoff.map(|s| s.lambda0),
                knee,
            });
        }

        if !adaptive {
            // a midpoint whose solve stopped leaves this count's fit unmeasured; the next
            // count retries, and past the cap it is reported as the stopped solve
            stations_stopped = !solved;
            // (only a fit the loop attempts counts: none past `max_spans`)
            if spans < max_spans {
                halvings += spans;
            }
            spans *= 2;
            stations = false;
            continue;
        }

        // adaptive refinement (zero-speed ribs and transverse curved crossings): each span off
        // the rib halved at its exact midpoint
        if !solved {
            if zero_speed {
                unsolved = true;
            } else {
                stations_stopped = true;
            }
            break;
        }
        let can_split = off.iter().all(|&(jj, ..)| {
            matches!(
                (ts.get(jj), ts.get(jj + 1)),
                (Some(&t0), Some(&t1)) if t0 < 0.5 * (t0 + t1) && 0.5 * (t0 + t1) < t1
            )
        });
        if !can_split {
            break;
        }
        for &(jj, alpha, uv, exact) in off.iter().rev() {
            let at = jj + 1;
            let (Some(&t0), Some(&t1)) = (ts.get(at - 1), ts.get(at)) else {
                return Err(defect(OP_RIB, SPAN_ENDS_GONE));
            };
            ts.insert(at, 0.5 * (t0 + t1));
            alphas.insert(at, alpha);
            es.insert(at, uv);
            xs.insert(at, exact);
        }
        halvings += off.len();
        spans += off.len();
    }

    // a station's or a midpoint's solve that stopped, at the last span count tried, left no
    // fit measured
    // on enclosed faces, every failure here but a zero-speed rib's stopped midpoint is one
    // with no certified rib
    not_certified.set(faces.is_some() && !unsolved);
    let unsolved = unsolved || stations_stopped;
    // no station count certifies the rib within the tolerance (#17744); upstream's check:
    // no stations give the rib within tolerance
    if faces.is_some() && !unsolved {
        return Err(SolidError::blend(
            OP_RIB,
            BlendFailure::NotCertified {
                halvings,
                stations: ts.len(),
            },
        ));
    }
    // a station (or a zero-speed rib's midpoint) whose solve stopped; else no station count
    // gives the rib within the tolerance
    Err(SolidError::blend(
        OP_RIB,
        if unsolved {
            BlendFailure::RibStationNotSolved { t: unsolved_at }
        } else {
            BlendFailure::RibFitCap {
                stations: ts.len(),
                halvings,
            }
        },
    ))
}

/// Aligns a rib endpoint sitting on the seam of a closed `end` surface with the
/// seam boundary nearest the other endpoint, keeping the rib's UV path inside
/// `end_dom` without wrapping across the full period.
#[allow(clippy::too_many_arguments)]
fn align_closed_end_uv(
    k: &Kernel,
    end: &Surface,
    end_dom: &Extent2d,
    end0: &mut Point2,
    end1: &mut Point2,
    p0: Point3,
    p1: Point3,
    approx_tol: f64,
) -> Result<()> {
    for (param, is_u) in [(SurfParamType::U, true), (SurfParamType::V, false)] {
        let (closed, _) = end.is_closed(k, end_dom, param, Some(approx_tol), false)?;
        if !closed {
            continue;
        }
        let ivl = if is_u {
            end_dom.u_interval()
        } else {
            end_dom.v_interval()
        };
        let period = ivl.length();
        if !(period.is_finite() && period > 0.0) {
            continue;
        }
        let lo = ivl.min();
        let hi = ivl.max();
        let seam_tol = EFF_ZERO_SQRT * smax(1.0, period);
        let half = 0.5 * period;

        let get = |uv: Point2| if is_u { uv.x } else { uv.y };
        let with_coord = |uv: Point2, coord: f64| {
            if is_u {
                Point2::new(coord, uv.y)
            } else {
                Point2::new(uv.x, coord)
            }
        };

        let c0 = get(*end0);
        let c1 = get(*end1);
        if (c0 - lo).abs() <= seam_tol && c1 - lo > half {
            let twin = with_coord(*end0, hi);
            if end.evaluate_point(k, twin)?.distance(p0) <= approx_tol {
                *end0 = twin;
                continue;
            }
        }
        if (c0 - hi).abs() <= seam_tol && hi - c1 > half {
            let twin = with_coord(*end0, lo);
            if end.evaluate_point(k, twin)?.distance(p0) <= approx_tol {
                *end0 = twin;
                continue;
            }
        }
        if (c1 - lo).abs() <= seam_tol && c0 - lo > half {
            let twin = with_coord(*end1, hi);
            if end.evaluate_point(k, twin)?.distance(p1) <= approx_tol {
                *end1 = twin;
                continue;
            }
        }
        if (c1 - hi).abs() <= seam_tol && hi - c0 > half {
            let twin = with_coord(*end1, lo);
            if end.evaluate_point(k, twin)?.distance(p1) <= approx_tol {
                *end1 = twin;
            }
        }
    }
    Ok(())
}

/// The drop of the rib's `point` onto the fillet surface (or, `onto_end`, the end surface)
/// that stopped without a foot within `tolerance` ([`BlendFailure::RibPointNotDropped`]).
#[track_caller]
fn not_dropped(point: RibPoint, onto_end: bool, tolerance: f64) -> SolidError {
    SolidError::blend(
        OP_RIB,
        BlendFailure::RibPointNotDropped {
            point,
            onto_end,
            tolerance,
        },
    )
}

/// A defect ([`BlendFailure::Defect`]) with the status `SM_ERR` of the `SER` it replaces.
#[track_caller]
fn defect(op: &'static str, why: &'static str) -> SolidError {
    SolidError::blend(op, BlendFailure::Defect { why })
}

/// A defect ([`BlendFailure::Defect`]) of an object the kernel built and that is not
/// there, with the status `SM_ERR_NULL_POINTER` of the `NER` it replaces.
#[track_caller]
fn broken_link(op: &'static str, why: &'static str) -> SolidError {
    Failure::new(op, BlendFailure::Defect { why })
        .with_status(SM_ERR_NULL_POINTER)
        .into_error()
}

// Why each step that fails here is the kernel's fault (`BlendFailure::Defect`).

/// Why a solver has no surface generator ([`section_contact_order`]).
const NO_SURFACE_GENERATOR: &str = "the fillet's solver has no surface generator, though the \
     solver traced the fillet surface with it";
/// Why a generator's contact order is not known ([`section_contact_order`]).
const GENERATOR_WITHOUT_ORDER: &str = "the fillet's surface generator is neither linear nor \
     circular, though a G^n section's order is taken by its own routine and the kernel builds \
     no other generator";
/// Why the tangent end is on no rail ([`gn_section_contact_order`]).
const TANGENT_END_ON_NO_RAIL: &str = "the tangent end does not drop onto either rail of the \
     G^n fillet within its tolerance, though the corner placed it at a rail's end";
/// Why the tangent end is not on exactly one rail ([`section_other_rail_end`]).
const TANGENT_END_OFF_ONE_RAIL: &str = "the tangent end lies on neither rail of the fillet \
     surface or at a corner of its domain, though the corner placed it where one rail crosses \
     the side edge";
/// Why a contact order does not fit 32 bits ([`gn_section_contact_order`]).
const ORDER_PAST_U32: &str = "the G^n section's contact order does not fit 32 bits, though it \
     is its order of continuity plus one or two";
/// Why an evaluation has no first derivatives (`first_derivs`).
const NO_FIRST_DERIVATIVES: &str = "the surface's evaluation succeeded but returned no point or \
     first derivative, which it returns for every order asked";
/// Why an end of the rib is off the fillet surface.
const END_OFF_FILLET: &str = "an end of the rib lies farther than the tolerance from the fillet \
     surface, though the corner placed both ends at the ends of the fillet's rails, on that \
     surface";
/// Why an end of the rib is off the end surface.
const END_OFF_END_SURFACE: &str = "an end of the rib lies farther than the tolerance from the \
     end surface, though the corner placed both ends where the fillet's rails meet the end \
     face";
/// Why the rib's ends are not on the rails.
const ENDS_NOT_ON_RAILS: &str = "the rib's ends do not lie on the fillet surface's two rails, \
     its boundaries across a section parameter, though they are the rails' own ends";
/// Why the rib's stop is off the fillet surface.
const STOP_OFF_FILLET: &str = "the rib's stop lies farther than the tolerance from the fillet \
     surface, though the kernel computed it on that surface (the rollover's seam end)";
/// Why the rib's stop is off the end surface.
const STOP_OFF_END_SURFACE: &str = "the rib's stop lies farther than the tolerance from the end \
     surface, though it lies on the end face's seam line by construction";
/// Why the rib's stop is not between the rails.
const STOP_NOT_BETWEEN_RAILS: &str = "the rib's stop is not strictly between the rails on the \
     other rail's side, though the kernel computed it where the rib crosses a tangent seam \
     between the two rails";
/// Why the rib's ends lie on one section.
const ENDS_ON_ONE_SECTION: &str = "the rib's two ends lie on one section of the fillet surface, \
     though at a tangent end the rib leaves along the rail (a ~ s^(k/2)), so its other end \
     lies past that section";
/// Why the section leaves the end surface's tangent plane.
const SECTION_OFF_TANGENT_PLANE: &str = "the fillet surface's section leaves the end surface's \
     tangent plane at the tangent end, though the corner marks an end tangent only where the \
     fillet surface touches the end face";
/// Why an interpolation has fewer than two control points.
const INTERPOLATION_TOO_FEW_POINTS: &str = "the zero-speed interpolation has fewer than two \
     control points, though it interpolates at least nine stations";
/// Why a zero-speed interpolation's second control point leaves its end.
const ZERO_SPEED_END_MOVED: &str = "the zero-speed interpolation's second control point is off \
     its first, though its zero first derivative at the tangent end puts them together";
/// Why the guesses' stations are not there.
const GUESS_STATIONS_GONE: &str = "the last two solved stations are not there, though the \
     loop solves each station after the two before it";
/// Why the last station is not there.
const LAST_STATION_GONE: &str = "the rib's last station is not there, though every station was \
     just solved";
/// Why the rib does not reach its other end.
const RIB_MISSES_OTHER_END: &str = "the rib's exact point at its other end's section lies \
     farther than the tolerance from that end, though the end lies on both surfaces at that \
     section and seeds the solve there";
/// Why a span's ends are not there.
const SPAN_ENDS_GONE: &str = "a span's end stations are not there, though the spans are taken \
     between consecutive stations of the list";

#[cfg(test)]
#[path = "tangent_end_rib_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
