//! The curve where a surface meets a plane between two points known on both, traced on the
//! plane's equation.
//!
//! Upstream: the SolidCraft fork's `source/SMLib/src/SmFilletGeom.cpp`
//! (tangency-labs/smlib@5bdcddf, with @14a6daa's quarter points and start direction; WR-682).
//!
//! | Rust                  | Upstream               |
//! |-----------------------|------------------------|
//! | [`surface_plane_curve`] | `sm_SurfacePlaneCurve` |
//!
//! Deviations: out-params become return values; the context argument is dropped; `UVRate`'s
//! `(void)Eval` becomes `?`, where upstream would read an unset derivative array after a
//! failed evaluation. A blend by its definition is evaluated as its certified net where the
//! net's bound is within the tenth of `tol` the curve is held to (#2510). An end goes onto
//! the crossing by the least 3D step, not `OntoPlane`'s least uv step, and the curve ends
//! there, not at the given point (#2907): a point within `tol` of both surfaces is what the
//! vertices are, and the curve is held to the crossing itself. Not the fork's (#15767): a start
//! tangent the heading orients out through an open side of the domain is reversed into it. A
//! start within `tol` of that side, in 3D, is on it: an End's rib from a rail's end on the side
//! of a round's section starts that close inside it, and where the rib turns back, its chord
//! heads out (a cone's rim round running out into a chamfer's plane: the rib leaves the cone's
//! rail up the ridge and turns back to the top's rail, 105 degrees off its chord).
//! Not the fork's: the march's
//! last step, onto the end, takes no turn test, so one turning past a right angle leaves the
//! end's tangent reversed, and a span ending on it can't be fitted however often it is split
//! (the goldens' generated `blend.fillet_geom_p2` case `gen0177`, at `ang_tol` 1.2, was fitted
//! only by chance in its last pass); each refinement pass orients every station's tangent
//! along the tangent of the station before it. Not the fork's: a station off
//! the surface's domain in a direction the surface is not closed in is rejected; the step is
//! halved first (as for a turn past `ang_tol`), because on a surface whose parameter speed
//! varies steeply (a chamfer's ruled surface between rational rails with unequal weights, #2797)
//! a linear UV step from a slow side can overshoot the entire domain before landing on the
//! crossing. When the halved step vanishes while still off the domain, the trace reports leaving
//! its domain (`SM_ERR`), where the fork marches on along the B-spline's extrapolation (the
//! goldens' generated `blend.fillet_geom_p2` case `gen0014` reached u = -6e5 on a surface of
//! domain [0, 1]). Bounds: the march
//! and the refinement together hold at most [`MAX_STATIONS`] stations; a curve whose spans
//! still miss the exact curve when refining would pass it can't be fitted (`SM_ERR`), as when
//! its 20 passes run out. Each pass splits every span that misses, so without the bound a
//! curve that never fits doubles its stations each pass (the goldens' generated
//! `blend.fillet_geom_p2` case `gen0014` ran out of memory). Not the fork's: a span off the
//! exact curve is split at a point of the crossing in the middle half of its chord, marched
//! from its first station, not at the uv cubic's middle put back on the plane. Where the
//! surface's speed varies steeply along the crossing (a chamfer's ruled surface between rails
//! whose weights differ 58-fold, #19967), a station's uv rate is large, the uv cubic leaves
//! the span, and its middle put back on the plane lies outside the span: every pass split the
//! same spans again until the passes ran out. A span with no such point is left as it is; a pass
//! that splits no span while one still misses ends the fit as one past its cap
//! ([`BlendFailure::PlaneCurveFitCap`]), as every later pass would repeat it. Not the
//! fork's (tangency-labs/solidcore#3441): the plane's frame is read at the point of its domain
//! nearest uv (0, 0), where the fork read it at (0, 0) itself, and the curve's uv on the plane
//! is counted from that point. A plane is evaluated with its uv clamped to its domain, so on
//! a plane whose domain misses (0, 0) every uv came out short by the clamped point's (a
//! chamfer's plane over u in [40, 120] gave uv 40 short, and an End's rib on it 40 mm off its
//! curve). Not the fork's (SolidCraft #26813): an end placed just past a parameter value where
//! the surface's parameter speed jumps (two spans of a blend's spine meet there with different
//! speeds; `onto_plane_nearest` lands within rounding of it, on either side) is taken on the
//! curve's side of that value: the side the curve leaves its start to (its start tangent's
//! uv rate) and reaches its end from (the uv rate of the march's last station before it), and
//! only where that moves the end by no more than a thousandth of `tol` from the accepted
//! point and from the plane; an end that would move further stays where it was accepted. The
//! surface's derivatives are read at the station itself, so
//! past the jump the end station's uv rate was the far span's, not the one the curve arrives
//! with: the uv cubic into the end missed the crossing however often its span was split, and
//! the splits left a hook in uv at the end, of a radius under the check's (a round's end rib
//! ending at the corner of its face's domain, 2e-13 past the next span, with 14 passes).
//!
//! Failures (#15034): three reviewed defects report a successful evaluation missing its
//! promised first derivatives, a non-positive plane Gram determinant after its axes' cross
//! product was unitized, or no speed on re-evaluating an accepted unit-speed station. The
//! named causes are [`BlendFailure::PlaneCurveTouches`], [`BlendFailure::PlaneCurveEndOff`],
//! [`BlendFailure::PlaneCurveLeavesDomain`], [`BlendFailure::PlaneCurveStepVanished`] (a
//! stopped march, a defect), and [`BlendFailure::PlaneCurveFitCap`]. All keep `SM_ERR`.
//! Four unreachable checks are deleted: no last station (the trace starts with one and only
//! grows), a reversed end tangent (the tangent is oriented to the previous one), and two
//! missing span arc lengths (one arc-length entry is built for every station).

#![allow(clippy::neg_cmp_op_on_partial_ord)] // a NaN must take the failing branch, as upstream

use crate::curve::curve::Curve;
use crate::error::blend::BlendFailure;
use crate::error::{Result, SolidError};
use crate::geom::vector2d::Point2;
use crate::kernel::Kernel;
use crate::math::det;
use crate::math::{Point3, Vec3};
use crate::nurbs::b_spline_curve::p1::{BSplineCurveForm, CanonicalData, KnotType};
use crate::nurbs::b_spline_curve::BSplineCurve;
use crate::nurbs::b_spline_surface::SurfParamType;
use crate::nurbs::b_spline_surface_n_lib::p2::EvaluateFlags;
use crate::nurbs::knots::Side;
use crate::surface::procedural_blend::NetScope;
use crate::surface::surface::p4::NoObject;
use crate::surface::surface::p5::DropPointOptions;
use crate::surface::surface::Surface;

const OP: &str = "blend::fillet_geom::surface_plane_curve::surface_plane_curve";

/// The most stations the trace holds, marched and refined.
const MAX_STATIONS: usize = 100_000;

/// The three curves of [`surface_plane_curve`].
#[derive(Debug)]
pub struct SurfacePlaneCurves {
    /// `rp3D`.
    pub curve_3d: Curve,
    /// `rpUVSurf`: its uv on the surface.
    pub uv_surface: Curve,
    /// `rpUVPlane`: its uv on the plane.
    pub uv_plane: Curve,
}

/// `smos_Max`.
fn smax(a: f64, b: f64) -> f64 {
    if a > b {
        a
    } else {
        b
    }
}

/// `D`, `Du` and `Dv` of `surface` at `uv` (`Evaluate(uv, 1, 1, TRUE, TRUE, FALSE, .., FALSE)`).
fn first_derivs(k: &Kernel, surface: &Surface, uv: Point2) -> Result<(Vec3, Vec3, Vec3)> {
    let flags = EvaluateFlags {
        u_side: Side::Left,
        v_side: Side::Left,
        only_upper_half: false,
        non_zero_tangents: false,
    };
    let d = surface.evaluate(k, uv, 1, 1, flags)?;
    let at = |i: usize, j: usize| {
        d.get(i).and_then(|row| row.get(j)).copied().ok_or_else(|| {
            SolidError::blend(OP, BlendFailure::Defect {
                why: "the surface's evaluation succeeded but returned no first derivative at the requested order, which the evaluator promises for the orders asked",
            })
        })
    };
    Ok((at(0, 0)?, at(1, 0)?, at(0, 1)?))
}

/// What the routine solves on: the surface and the plane's point, axes and normal.
struct Tracer<'a> {
    k: &'a Kernel,
    surf: &'a Surface,
    origin: Point3,
    normal: Vec3,
    plane_u: Vec3,
    plane_v: Vec3,
    g11: f64,
    g12: f64,
    g22: f64,
    det_g: f64,
    scale: f64,
}

impl Tracer<'_> {
    /// `PlaneUV`: the plane's uv of a vector in it.
    fn plane_uv(&self, v: Vec3) -> Vec3 {
        let (a, b) = (v.dot(self.plane_u), v.dot(self.plane_v));
        Vec3::new(
            (self.g22 * a - self.g12 * b) / self.det_g,
            (self.g11 * b - self.g12 * a) / self.det_g,
            0.0,
        )
    }

    /// `Eval`: `D`, `Du`, `Dv` on the surface and the plane's equation there.
    fn eval(&self, uv: Point2) -> Result<(Vec3, Vec3, Vec3, f64)> {
        let (d, du, dv) = first_derivs(self.k, self.surf, uv)?;
        Ok((d, du, dv, (d - self.origin).dot(self.normal)))
    }

    /// `OntoPlane`: onto the plane's equation from a guess, by minimum-norm Newton steps.
    fn onto_plane(&self, uv: &mut Point2) -> Result<bool> {
        for _ in 0..40 {
            let (_, su, sv, g) = self.eval(*uv)?;
            let (gu, gv) = (su.dot(self.normal), sv.dot(self.normal));
            let gg = gu * gu + gv * gv;
            if !(gg > 0.0) {
                return Ok(false);
            }
            let (du, dv) = (-g * gu / gg, -g * gv / gg);
            *uv = Point2::new(uv.x + du, uv.y + dv);
            if g.abs() <= 1.0e-12 * self.scale
                && du.abs() + dv.abs() <= 1.0e-14 * (1.0 + uv.x.abs() + uv.y.abs())
            {
                return Ok(true);
            }
        }
        let (_, _, _, g) = self.eval(*uv)?;
        Ok(g.abs() <= 1.0e-10 * self.scale)
    }

    /// From `uv`, the crossing's point nearest in 3D: Newton steps of least 3D length, the
    /// surface's first fundamental form weighing the uv step. [`Tracer::onto_plane`]'s
    /// least uv step runs along the crossing wherever the parameters' speeds differ.
    fn onto_plane_nearest(&self, uv: &mut Point2) -> Result<bool> {
        for _ in 0..40 {
            let (_, su, sv, g) = self.eval(*uv)?;
            let (gu, gv) = (su.dot(self.normal), sv.dot(self.normal));
            let (e, f, h) = (su.dot(su), su.dot(sv), sv.dot(sv));
            let (mu, mv) = (h * gu - f * gv, e * gv - f * gu);
            let gg = gu * mu + gv * mv;
            if !(gg > 0.0) {
                return Ok(false);
            }
            let (du, dv) = (-g * mu / gg, -g * mv / gg);
            *uv = Point2::new(uv.x + du, uv.y + dv);
            if g.abs() <= 1.0e-12 * self.scale
                && du.abs() + dv.abs() <= 1.0e-14 * (1.0 + uv.x.abs() + uv.y.abs())
            {
                return Ok(true);
            }
        }
        let (_, _, _, g) = self.eval(*uv)?;
        Ok(g.abs() <= 1.0e-10 * self.scale)
    }

    /// The end `uv` of a curve that leaves it towards `inward` (a uv direction), on the curve's
    /// side of a jump in the surface's parameter speed: `uv` itself where the first derivatives
    /// a step of 1e-10 (of the parameters' size) inward are the ones at `uv`, to 1e-4 of
    /// their lengths; else the last parameter, by bisection between the two, whose derivatives
    /// are still the inward ones. A smooth surface's derivatives change over that step by its
    /// length over the parameter's radius of curvature, far under 1e-4, so only a jump moves
    /// the end, and by less than the step.
    fn on_curve_side(&self, uv: Point2, inward: Point2) -> Result<Point2> {
        let length = (inward.x * inward.x + inward.y * inward.y).sqrt();
        if !(length > 0.0) {
            return Ok(uv);
        }
        let step = 1.0e-10 * (1.0 + uv.x.abs() + uv.y.abs()) / length;
        let mut inside = Point2::new(uv.x + step * inward.x, uv.y + step * inward.y);
        let (_, su, sv, _) = self.eval(inside)?;
        let same = |at: Point2| -> Result<bool> {
            let (_, u, v, _) = self.eval(at)?;
            Ok((u - su).length() <= 1.0e-4 * su.length()
                && (v - sv).length() <= 1.0e-4 * sv.length())
        };
        if same(uv)? {
            return Ok(uv);
        }
        let mut outside = uv;
        for _ in 0..80 {
            let middle = Point2::new(0.5 * (inside.x + outside.x), 0.5 * (inside.y + outside.y));
            if (middle.x == inside.x && middle.y == inside.y)
                || (middle.x == outside.x && middle.y == outside.y)
            {
                break;
            }
            if same(middle)? {
                inside = middle;
            } else {
                outside = middle;
            }
        }
        Ok(inside)
    }

    /// The accepted end `uv` (the surface's point `x` there), taken on the curve's side of a
    /// jump in the surface's parameter speed ([`Tracer::on_curve_side`], `inward` the uv
    /// direction the curve runs in from the end): its parameters and point there. `None`
    /// where the end stays as accepted: no jump is found, or the end on the curve's side is
    /// further than a thousandth of `tol` from `x` or from the plane (a jump the end is
    /// really past, or derivatives that only vary steeply over the probe's step), or further
    /// than `tol` from `asked`, the point the end was given as.
    fn sided_end(
        &self,
        uv: Point2,
        x: Point3,
        asked: Point3,
        inward: Point2,
        tol: f64,
    ) -> Result<Option<(Point2, Point3)>> {
        let sided = self.on_curve_side(uv, inward)?;
        if sided.x == uv.x && sided.y == uv.y {
            return Ok(None);
        }
        let at = self.surf.evaluate_point(self.k, sided)?;
        let off = smax(at.distance(x), (at - self.origin).dot(self.normal).abs());
        if !(off <= 1.0e-3 * tol && at.distance(asked) <= tol) {
            return Ok(None);
        }
        Ok(Some((sided, at)))
    }

    /// `Tangent`: the unit 3D tangent at `uv` along the level line and its uv rate, oriented
    /// by `dir`.
    fn tangent(&self, uv: Point2, dir: Vec3) -> Result<(Vec3, Point2)> {
        let (_, su, sv, _) = self.eval(uv)?;
        let (gu, gv) = (su.dot(self.normal), sv.dot(self.normal));
        let t = su * gv - sv * gu;
        let len = t.length();
        if !(len > 0.0) {
            return Err(SolidError::blend(
                OP,
                BlendFailure::PlaneCurveTouches { u: uv.x, v: uv.y },
            ));
        }
        let (mut a, mut b) = (gv / len, -gu / len);
        let mut t = t * (1.0 / len);
        if t.dot(dir) < 0.0 {
            t = -t;
            a = -a;
            b = -b;
        }
        Ok((t, Point2::new(a, b)))
    }

    /// A point of the crossing between two stations, to split their span at, marched from
    /// `a` as the trace marches: a step along the tangent, onto the plane's equation by
    /// [`Tracer::onto_plane`], its tangent turning by at most `ang_tol`, halved where it turns
    /// too far and grown by half where it turns by under a quarter of that. Each step starts on
    /// the stretch of the crossing `a` lies on, so its point is on that stretch as far as the
    /// trace's own stations are, not on another branch passing between the stations (where a
    /// point put back on the plane from the chord's middle in uv can land). Taken once it lies
    /// in the middle half of their chord (its side of the plane through the chord's middle,
    /// normal to it, at most a quarter of the chord's length from that plane), so each new
    /// span keeps at least a quarter of the old one; a step landing past the middle half is
    /// halved. The crossing runs from `a` behind the middle half to `b` past it, so it crosses
    /// the middle half on the way; neither its distance to the stations nor its side tells
    /// its progress: on a deep span (a hairpin, its chord across the bend) it first runs away
    /// from the chord, and the point in the middle lies farther from either station than the
    /// chord is long. The first step is half the chord. `None` where a station has no speed,
    /// a side is not a number, or 256 steps find no point in the middle half.
    fn between_in_domain(
        &self,
        a: &Station,
        b: &Station,
        ang_tol: f64,
        on_domain: &impl Fn(Point2) -> bool,
    ) -> Result<Option<Point2>> {
        let chord = b.x - a.x;
        let mid = a.x + chord * 0.5;
        let length = chord.length();
        if !(length > 0.0) {
            return Ok(None);
        }
        let (mut last, mut h) = (*a, 0.5 * length);
        for _ in 0..256 {
            let (_, su, sv, _) = self.eval(last.uv)?;
            let speed = (su * last.rate.x + sv * last.rate.y).length();
            if !(speed > 0.0) {
                return Ok(None);
            }
            let predicted = Point2::new(
                last.uv.x + h * last.rate.x / speed,
                last.uv.y + h * last.rate.y / speed,
            );
            let mut uv = predicted;
            let ok = match self.onto_plane(&mut uv) {
                Ok(ok) => ok,
                Err(_) if !on_domain(predicted) || !on_domain(uv) => false,
                Err(err) => return Err(err),
            };
            if !ok || !on_domain(uv) {
                h *= 0.5;
                continue;
            }
            let (t, rate) = self.tangent(uv, last.t)?;
            let x = self.eval(uv)?.0;
            // the signed distance from the middle plane, along the chord
            let side = (x - mid).dot(chord) / length;
            if !side.is_finite() {
                return Ok(None);
            }
            let turn = t.angle_between(last.t)?;
            if !(turn <= ang_tol) || side > 0.25 * length {
                h *= 0.5;
                continue;
            }
            if side >= -0.25 * length {
                return Ok(Some(uv));
            }
            if turn < 0.25 * ang_tol {
                h *= 1.5;
            }
            last = Station { uv, x, t, rate };
        }
        Ok(None)
    }

    /// `UVRate`: the uv rate of station `rate` per unit 3D length.
    fn uv_rate_per_length(&self, uv: Point2, rate: Point2) -> Result<Vec3> {
        let (_, su, sv, _) = self.eval(uv)?;
        let speed = (su * rate.x + sv * rate.y).length();
        Ok(Vec3::new(rate.x / speed, rate.y / speed, 0.0))
    }
}

/// One station of the trace.
#[derive(Clone, Copy)]
struct Station {
    uv: Point2,
    x: Point3,
    t: Vec3,
    rate: Point2,
}

/// A cubic B-spline with Bézier knots: `dim` 3 for the curve, 2 for its uv.
fn hermite(dim: u64, control: &[Point3], mult: &[usize], knots: &[f64]) -> Result<Curve> {
    Ok(Curve::from(BSplineCurve::create_canonical(
        &CanonicalData {
            dim,
            degree: 3,
            control_points: control,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: mult,
            knots,
            knot_type: KnotType::PiecewiseBezierKnots,
            weights: None,
            trim: None,
        },
    )?))
}

/// `sm_SurfacePlaneCurve`: the curve where `surf` meets `plane` between two points known on
/// both: the zero set of `g(u, v) = (S(u, v) - O) . N` on `surf`, traced from `start` to
/// `end`, its points solved on `surf` onto the plane's equation. A plane is unbounded: its
/// own domain does not limit the curve.
///
/// Each station is the surface's point nearest the predicted one on `g = 0`, the step along
/// the level line cut to keep the turn of its 3D tangent under `ang_tol`. The three curves are
/// cubic Hermite interpolants of the stations, a span split where a quarter point is off the
/// exact curve by more than a tenth of `tol`, at a point of the crossing in the middle half of
/// the span's chord.
///
/// `start_dir`: the way the curve leaves `start`; `None`: towards `end`.
///
/// # Errors
///
/// Typed blend causes with status `SM_ERR` for an end off the crossing, a surface that
/// touches the plane, a trace leaving the surface's domain or whose step vanishes, and a
/// fit past its work cap; reviewed defects with the same status for broken evaluation or
/// tracing invariants; those of the evaluations and the point drops.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)] // one upstream routine
pub fn surface_plane_curve(
    k: &Kernel,
    surf: &Surface,
    plane: &Surface,
    start: Point3,
    end: Point3,
    start_dir: Option<Vec3>,
    tol: f64,
    ang_tol: f64,
) -> Result<SurfacePlaneCurves> {
    // the curve is held to a tenth of `tol` of the exact one: a blend by its definition
    // whose net's bound is within that evaluates as its net (#2510)
    let _scope = NetScope::within(k, 0.1 * tol);
    // the plane: O + (u - u0) Pu + (v - v0) Pv, read at (u0, v0), the point of its STEP domain
    // nearest (0, 0) ((0, 0) itself where the domain holds it): a plane is evaluated with its
    // uv clamped to that domain, so O is the point the plane gives there, and a uv on the
    // plane is (u0, v0) plus its offset from O
    let base = plane
        .step_uv_domain_with_nurb(k)?
        .clamp_point(Point2::new(0.0, 0.0));
    let (origin, plane_u, plane_v) = first_derivs(k, plane, base)?;
    let normal = plane_u.cross(plane_v).unitize()?;
    let (g11, g12, g22) = (
        plane_u.dot(plane_u),
        plane_u.dot(plane_v),
        plane_v.dot(plane_v),
    );
    let det_g = g11 * g22 - g12 * g12;
    if !(det_g > 0.0) {
        return Err(SolidError::blend(OP, BlendFailure::Defect {
            why: "the cutting plane's Gram determinant is not positive though its axes' cross product was just unitized, so the axes are independent and only the determinant's arithmetic can have failed",
        }));
    }
    let tr = Tracer {
        k,
        surf,
        origin,
        normal,
        plane_u,
        plane_v,
        g11,
        g12,
        g22,
        det_g,
        scale: smax(1.0, start.distance(end)),
    };

    // both ends on the surface
    let dom = surf.natural_uv_domain_with_nurb(k)?;
    let mut end_uv = [Point2::new(0.0, 0.0); 2];
    let mut end_x = [start, end];
    for (((uv, x), &p), at_end) in end_uv
        .iter_mut()
        .zip(end_x.iter_mut())
        .zip([start, end].iter())
        .zip([false, true])
    {
        let d = surf.drop_point::<NoObject>(k, p, &dom, &DropPointOptions::default())?;
        *uv = d.result_uv;
        let ok = if d.success {
            tr.onto_plane_nearest(uv)?
        } else {
            false
        };
        let on = surf.evaluate_point(k, *uv)?;
        if !ok || on.distance(p) > tol || (p - origin).dot(normal).abs() > tol {
            return Err(SolidError::blend(
                OP,
                BlendFailure::PlaneCurveEndOff {
                    at_end,
                    distance: if ok {
                        Some(smax(on.distance(p), (p - origin).dot(normal).abs()))
                    } else {
                        None
                    },
                },
            ));
        }
        *x = on;
    }
    let [mut start_uv, mut stop_uv] = end_uv;
    let [mut start_x, mut stop_x] = end_x;
    // the curve stays on the surface: within its domain (widened to the accepted end
    // parameters, which `onto_plane_nearest` may place within `tol` of an open side), but
    // across a seam it is closed over
    let closed =
        |param| -> Result<bool> { Ok(surf.is_closed(k, &dom, param, Some(tol), false)?.0) };
    let (closed_u, closed_v) = (closed(SurfParamType::U)?, closed(SurfParamType::V)?);
    let trace_lo = Point2::new(
        dom.min().x.min(start_uv.x).min(stop_uv.x),
        dom.min().y.min(start_uv.y).min(stop_uv.y),
    );
    let trace_hi = Point2::new(
        dom.max().x.max(start_uv.x).max(stop_uv.x),
        dom.max().y.max(start_uv.y).max(stop_uv.y),
    );
    let pad = |a: f64, b: f64| 1.0e-12 * (1.0 + a.abs() + b.abs());
    let (pu, pv) = (pad(trace_lo.x, trace_hi.x), pad(trace_lo.y, trace_hi.y));
    let on_domain = |uv: Point2| {
        (closed_u || (uv.x >= trace_lo.x - pu && uv.x <= trace_hi.x + pu))
            && (closed_v || (uv.y >= trace_lo.y - pv && uv.y <= trace_hi.y + pv))
    };

    // the stations: from the start, along the level line, to the end
    let (mut t0, mut r0) = tr.tangent(start_uv, start_dir.unwrap_or(end - start))?;
    // Not the fork's (#15767): a curve on the surface between two points cannot start by
    // leaving its domain. From a start on an open side of the domain, a tangent oriented by
    // the heading (the chord to the end, where none is given) that leaves through that side
    // by more than `ang_tol` is the level line's other branch: the curve takes the one into
    // the domain. The chord heads the wrong way where the curve turns through more than a
    // half turn, as a round's end rib does where the round nearly fills the end face.
    // A start within `tol` of a side, in 3D, is on it: the ends are placed to `tol`.
    let (_, su0, sv0, _) = tr.eval(start_uv)?;
    let side_pad = |pad: f64, speed: f64| {
        if speed > 0.0 {
            pad.max(tol / speed)
        } else {
            pad
        }
    };
    let (su_pad, sv_pad) = (side_pad(pu, su0.length()), side_pad(pv, sv0.length()));
    let leaves = |rate: Point2| {
        let out = |at: f64, lo: f64, hi: f64, pad: f64, rate: f64| {
            (at <= lo + pad && rate < 0.0) || (at >= hi - pad && rate > 0.0)
        };
        (
            !closed_u && out(start_uv.x, trace_lo.x, trace_hi.x, su_pad, rate.x),
            !closed_v && out(start_uv.y, trace_lo.y, trace_hi.y, sv_pad, rate.y),
        )
    };
    let steep = |rate: Point2, (out_u, out_v): (bool, bool)| {
        (out_u && (rate.x * su0.length()).abs() > det::sin(ang_tol))
            || (out_v && (rate.y * sv0.length()).abs() > det::sin(ang_tol))
    };
    let flipped = Point2::new(-r0.x, -r0.y);
    if steep(r0, leaves(r0)) && leaves(flipped) == (false, false) {
        t0 = -t0;
        r0 = flipped;
    }
    // the start on the curve's side of a jump in the surface's parameter speed (#26813): the
    // side its tangent leaves it to
    if let Some((uv, x)) = tr.sided_end(start_uv, start_x, start, r0, tol)? {
        start_uv = uv;
        start_x = x;
        (t0, r0) = tr.tangent(start_uv, t0)?;
    }
    let mut last = Station {
        uv: start_uv,
        x: start_x,
        t: t0,
        rate: r0,
    };
    let mut st = vec![last];
    let mut h = 0.0625 * start.distance(end);
    for _ in 0..MAX_STATIONS {
        if last.x.distance(end) <= 1.5 * h {
            // the last step: onto the end itself; tangent already orients te to last.t,
            // so its dot with last.t cannot be negative (nor can a NaN compare less than 0)
            // on the curve's side of a jump in the surface's parameter speed (#26813): the
            // side the march arrives from
            let back = Point2::new(-last.rate.x, -last.rate.y);
            if let Some((uv, x)) = tr.sided_end(stop_uv, stop_x, end, back, tol)? {
                stop_uv = uv;
                stop_x = x;
            }
            let (te, re) = tr.tangent(stop_uv, last.t)?;
            last = Station {
                uv: stop_uv,
                x: stop_x,
                t: te,
                rate: re,
            };
            st.push(last);
            break;
        }
        // predict: a step of h along the tangent, in uv by its rate
        let (_, su, sv, _) = tr.eval(last.uv)?;
        let speed = (su * last.rate.x + sv * last.rate.y).length();
        if !(speed > 0.0) {
            return Err(SolidError::blend(OP, BlendFailure::Defect {
                why: "re-evaluating an accepted station found no speed along the uv rate the tracer built there to have unit 3D speed on the same surface",
            }));
        }
        let predicted = Point2::new(
            last.uv.x + h * last.rate.x / speed,
            last.uv.y + h * last.rate.y / speed,
        );
        let mut next = predicted;
        let ok = match tr.onto_plane(&mut next) {
            Ok(ok) => ok,
            Err(_) if !on_domain(predicted) || !on_domain(next) => false,
            Err(err) => return Err(err),
        };
        let in_domain = ok && on_domain(next);
        let mut turned = None;
        if in_domain {
            let (tn, rn) = tr.tangent(next, last.t)?;
            turned = Some((tn, rn, tn.angle_between(last.t)?));
        }
        match turned {
            Some((tn, rn, turn)) if turn <= ang_tol => {
                let x = surf.evaluate_point(k, next)?;
                last = Station {
                    uv: next,
                    x,
                    t: tn,
                    rate: rn,
                };
                st.push(last);
                if turn < 0.25 * ang_tol {
                    h *= 1.5;
                }
            }
            _ => {
                h *= 0.5;
                if h < 1.0e-9 * tr.scale {
                    if ok && !in_domain {
                        return Err(SolidError::blend(
                            OP,
                            BlendFailure::PlaneCurveLeavesDomain {
                                u: next.x,
                                v: next.y,
                            },
                        ));
                    }
                    return Err(SolidError::blend(
                        OP,
                        BlendFailure::PlaneCurveStepVanished {
                            u: last.uv.x,
                            v: last.uv.y,
                            step: h,
                            minimum: 1.0e-9 * tr.scale,
                        },
                    ));
                }
            }
        }
    }

    // the Hermite spans, by arc length estimated by the chords, split until their quarter
    // points are on the exact curve
    for pass in 0..20 {
        // each station's tangent along the one before it (the march's last step takes no
        // turn test; a split station takes the one before it, which may lie across a bend)
        let mut before: Option<Vec3> = None;
        for here in &mut st {
            if before.is_some_and(|t| here.t.dot(t) < 0.0) {
                here.t = -here.t;
                here.rate = Point2::new(-here.rate.x, -here.rate.y);
            }
            before = Some(here.t);
        }
        // one arc-length entry per station: neither span loop below can lack its pair
        let mut s = Vec::with_capacity(st.len());
        let mut along = 0.0;
        s.push(along);
        for pair in st.windows(2) {
            if let [a, b] = pair {
                along += b.x.distance(a.x);
                s.push(along);
            }
        }
        let last_index = st.len().saturating_sub(1);
        let mult: Vec<usize> = (0..st.len())
            .map(|j| if j == 0 || j == last_index { 4 } else { 3 })
            .collect();
        let (mut cp3, mut cp_uv, mut cp_pl) = (Vec::new(), Vec::new(), Vec::new());
        for (j, ((a, b), (&sa, &sb))) in st
            .iter()
            .zip(st.iter().skip(1))
            .zip(s.iter().zip(s.iter().skip(1)))
            .enumerate()
        {
            let third = (sb - sa) / 3.0;
            let (ra, rb) = (
                tr.uv_rate_per_length(a.uv, a.rate)?,
                tr.uv_rate_per_length(b.uv, b.rate)?,
            );
            let (ua, ub) = (
                Vec3::new(a.uv.x, a.uv.y, 0.0),
                Vec3::new(b.uv.x, b.uv.y, 0.0),
            );
            let corner = Vec3::new(base.x, base.y, 0.0);
            let (pa, pb) = (
                corner + tr.plane_uv(a.x - origin),
                corner + tr.plane_uv(b.x - origin),
            );
            if j == 0 {
                cp3.push(a.x);
                cp_uv.push(ua);
                cp_pl.push(pa);
            }
            cp3.extend([a.x + a.t * third, b.x - b.t * third, b.x]);
            cp_uv.extend([ua + ra * third, ub - rb * third, ub]);
            cp_pl.extend([
                pa + tr.plane_uv(a.t) * third,
                pb - tr.plane_uv(b.t) * third,
                pb,
            ]);
        }
        let c3d = hermite(3, &cp3, &mult, &s)?;
        let uv_surface = hermite(2, &cp_uv, &mult, &s)?;
        let uv_plane = hermite(2, &cp_pl, &mult, &s)?;

        // each span at its quarters against the exact curve there, to a tenth of the tolerance;
        // a span off is split at the crossing's point between its stations
        let mut off: Vec<(usize, Point2)> = Vec::new();
        // a span that misses with no point to split at stays as it is
        let mut missed = false;
        for (j, ((&sa, &sb), (a, b))) in s
            .iter()
            .zip(s.iter().skip(1))
            .zip(st.iter().zip(st.iter().skip(1)))
            .enumerate()
        {
            let mut span_ok = true;
            for q in 1..=3 {
                let at = sa + 0.25 * f64::from(q) * (sb - sa);
                let m = c3d.evaluate_point(k, at)?;
                let w = uv_surface.evaluate_point(k, at)?;
                let w_uv = Point2::new(w.x, w.y);
                if !on_domain(w_uv) {
                    span_ok = false;
                    break;
                }
                let mut on_uv = w_uv;
                let ok = match tr.onto_plane(&mut on_uv) {
                    Ok(ok) => ok,
                    Err(_) if !on_domain(on_uv) => false,
                    Err(err) => return Err(err),
                };
                if !ok || !on_domain(on_uv) {
                    span_ok = false;
                    break;
                }
                let exact = surf.evaluate_point(k, on_uv)?;
                let on_surface = surf.evaluate_point(k, w_uv)?;
                if m.distance(exact) > 0.1 * tol || on_surface.distance(exact) > 0.1 * tol {
                    span_ok = false;
                }
            }
            if !span_ok {
                match tr.between_in_domain(a, b, ang_tol, &on_domain)? {
                    Some(mid_uv) => off.push((j, mid_uv)),
                    None => missed = true,
                }
            }
        }
        if off.is_empty() {
            if missed {
                // nothing to split: the next pass would repeat this one exactly
                return Err(SolidError::blend(
                    OP,
                    BlendFailure::PlaneCurveFitCap {
                        stations: st.len(),
                        passes: pass + 1,
                    },
                ));
            }
            return Ok(SurfacePlaneCurves {
                curve_3d: c3d,
                uv_surface,
                uv_plane,
            });
        }
        // insert those middles as stations
        if st.len() + off.len() > MAX_STATIONS {
            return Err(SolidError::blend(
                OP,
                BlendFailure::PlaneCurveFitCap {
                    stations: st.len(),
                    passes: pass + 1,
                },
            ));
        }
        let mut refined = Vec::with_capacity(st.len() + off.len());
        let mut pending = off.iter().peekable();
        for (j, station) in st.iter().enumerate() {
            refined.push(*station);
            if let Some(&&(_, uv)) = pending.peek().filter(|&&&(at, _)| at == j) {
                let x = surf.evaluate_point(k, uv)?;
                let (t, rate) = tr.tangent(uv, station.t)?;
                refined.push(Station { uv, x, t, rate });
                pending.next();
            }
        }
        st = refined;
    }
    Err(SolidError::blend(
        OP,
        BlendFailure::PlaneCurveFitCap {
            stations: st.len(),
            passes: 20,
        },
    ))
}

/// Whether the two end points lie on both surfaces, within `tol`, and the surfaces cross at
/// both: their normals aren't parallel there (the condition of the call in
/// `sm_SrfSrfIntersection`).
///
/// # Errors
///
/// Those of the point drops and evaluations.
pub fn ends_on_both(
    k: &Kernel,
    surfaces: [&Surface; 2],
    ends: [Point3; 2],
    tol: f64,
) -> Result<bool> {
    let mut normals = [[Vec3::new(0.0, 0.0, 0.0); 2]; 2];
    for (surface, row) in surfaces.iter().zip(normals.iter_mut()) {
        let dom = surface.natural_uv_domain_with_nurb(k)?;
        for (&p, normal) in ends.iter().zip(row.iter_mut()) {
            let d = surface.drop_point::<NoObject>(k, p, &dom, &DropPointOptions::default())?;
            if !d.success {
                return Ok(false);
            }
            let on = surface.evaluate_point(k, d.result_uv)?;
            *normal = surface.evaluate_normal(k, d.result_uv, Side::Left, Side::Left)?;
            // Not the fork's: a plane goes on as
            // itself past the face it was made for, so a point is on it by its distance to the
            // plane, not to the plane's domain, which ends at the face's edge (an end past a
            // shallow concave crease lies on the side face's plane continued)
            let off = if matches!(
                surface.kind(),
                crate::surface::surface::p2::SurfaceKind::Plane(_)
            ) && normal.length() > crate::math::EFF_ZERO
            {
                ((p - on).dot(*normal) / normal.length()).abs()
            } else {
                on.distance(p)
            };
            if off > tol {
                return Ok(false);
            }
        }
    }
    let [[a0, a1], [b0, b1]] = normals;
    for (a, b) in [(a0, b0), (a1, b1)] {
        if a.cross(b).length() <= crate::math::EFF_ZERO_SQRT * a.length() * b.length() {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(test)]
impl Tracer<'_> {
    fn between(&self, a: &Station, b: &Station, ang_tol: f64) -> Result<Option<Point2>> {
        self.between_in_domain(a, b, ang_tol, &|_| true)
    }
}

#[cfg(test)]
#[path = "surface_plane_curve_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
