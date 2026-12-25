//! Curves fitted to points: through points (edit points), closed, rebuilt to a degree and span
//! count or to a degree and a tolerance, and a body's edge as a free curve. The curve is the
//! record's ([`Curve`]); the knots, the fits, the edge's trimmed curve and the bound are the
//! kernel's ([`interp`]: global interpolation, The NURBS Book's §9.2.1; [`periodic_uniform`];
//! [`approx_knots`]: least squares at given parameters, §9.4.1; [`refit_within`]: least squares
//! with the fewest spans a halving search finds within a tolerance;
//! [`create_trimmed_nurbs_curve`]; [`certified_distance`] and [`interpolation_bound`]). Ops
//! checks the inputs and converts; every fit comes with the kernel's certified bound of how far
//! it is from what it fits. A fit made elsewhere, as cubic pieces through its points, gets the
//! same bounds ([`fit_spline_bounds`]).

use solidcore::curve::from_parameters::{from_parameters, record_of as kernel_record, EdgeCurve};
use solidcore::error::nurbs::NurbsFailure;
use solidcore::geom::tol::{context_zone_tol_3d, SmallTopoType};
use solidcore::kernel::Kernel;
use solidcore::nurbs::crv_deviation::{certified_distance, interpolation_bound};
use solidcore::nurbs::crv_fit::end_directions::{interp_end_directions, square_to_plane};
use solidcore::nurbs::crv_fit::p1::{approx_knots, param_values, DerivEnd, ParamMethod};
use solidcore::nurbs::crv_fit::p2::interp;
use solidcore::nurbs::crv_fit::p3::{approx_closed_conditions, interp_high_derivs};
use solidcore::nurbs::crv_fit::within::refit_within;
use solidcore::nurbs::geom::Interval;
use solidcore::nurbs::knots::{clamped_uniform, periodic_uniform, KnotVector, Side, MAX_DEGREE};
use solidcore::topology::edge::create_trimmed_nurbs_curve;
use solidcore::{SolidError, Vec3};
use solidcore_record::brep::{check_curve, Budget, Curve, Invalid, Natural, MAX_SPLINE_DEGREE};

use crate::body::Body;
use crate::curve_knots::{nurb_of, record_of};
use crate::order::{self, Order};
use crate::session::{read_body, run, Answer};
use crate::sweep::{coord_ok, CURVE_MAX_POINTS};
use crate::{Error, Result};

/// Test a centre-relative point against a circle's radius and plane within `tol`.
/// `axes` is an orthonormal frame with the circle's normal last.
#[must_use]
pub fn point_on_circle(q: [f64; 3], axes: [[f64; 3]; 3], radius: f64, tol: f64) -> bool {
    solidcore::eval::sphere::point_on_circle(q, axes, radius, tol)
}

/// Refine a circle fitted on one knot span with a wider fit certified over the trimmed arc.
#[must_use]
pub fn refine_circle(
    knots: &[f64],
    homogeneous: &[[f64; 4]],
    single: [f64; 2],
    trim: [f64; 2],
    fit: Option<([f64; 3], f64, [f64; 3])>,
) -> Option<([f64; 3], f64, [f64; 3])> {
    solidcore::eval::sphere::refine_circle(knots, homogeneous, single, trim, fit)
}

/// The clamped B-spline of `degree` through `points` in order, on `[0, 1]`, each point at its
/// share of the polygon's length (chord-length parameters) and the knots their averages (The
/// NURBS Book, eq. 9.8), and the kernel's certified bound of how far the curve misses a point
/// at its parameter ([`interpolation_bound`]): interpolation in floating point is not exact.
///
/// # Errors
/// [`Error::Argument`] for fewer than two points, more than [`CURVE_MAX_POINTS`] (or than a
/// record holds), a coordinate that is not finite or past the coordinate bound, a point
/// repeating the one before it (a chord of no length), or a degree of 0, not below the number
/// of points, or past the kernel's most; the kernel's status otherwise (points so close the fit
/// is singular).
pub fn ep_curve(points: &[[f64; 3]], degree: usize) -> Result<(Curve, f64)> {
    if points.len() < 2 || points.len() > CURVE_MAX_POINTS || !points.iter().all(|p| coord_ok(p)) {
        return Err(Error::Argument);
    }
    if points.windows(2).any(|w| w.first() == w.get(1)) {
        return Err(Error::Argument);
    }
    if degree == 0 || degree >= points.len() || degree > MAX_DEGREE {
        return Err(Error::Argument);
    }
    let data: Vec<Vec3> = points.iter().map(|&[x, y, z]| Vec3::new(x, y, z)).collect();
    run("curve_fit::ep_curve", |_| {
        let params = param_values(&data, ParamMethod::ChordLength)?;
        let fit = interp(&data, degree, ParamMethod::ChordLength)?;
        let bound = interpolation_bound(&fit, &params, &data)?;
        Ok(record_of(&fit).map(|c| (c, bound)))
    })?
}

/// As [`ep_curve`], the points taken at evenly spaced parameters instead of by their chord
/// lengths: for points sampled evenly along a smooth parameter of their own (a curve's image
/// under a smooth map), which a fit on that spacing follows with far fewer points where the
/// image turns sharply.
///
/// # Errors
/// As [`ep_curve`].
pub fn ep_curve_uniform(points: &[[f64; 3]], degree: usize) -> Result<(Curve, f64)> {
    if points.len() < 2 || points.len() > CURVE_MAX_POINTS || !points.iter().all(|p| coord_ok(p)) {
        return Err(Error::Argument);
    }
    if points.windows(2).any(|w| w.first() == w.get(1)) {
        return Err(Error::Argument);
    }
    if degree == 0 || degree >= points.len() || degree > MAX_DEGREE {
        return Err(Error::Argument);
    }
    let data: Vec<Vec3> = points.iter().map(|&[x, y, z]| Vec3::new(x, y, z)).collect();
    run("curve_fit::ep_curve_uniform", |_| {
        let params = param_values(&data, ParamMethod::Uniform)?;
        let fit = interp(&data, degree, ParamMethod::Uniform)?;
        let bound = interpolation_bound(&fit, &params, &data)?;
        Ok(record_of(&fit).map(|c| (c, bound)))
    })?
}

/// As [`ep_curve`], with the tangent at the start along `start` and at the end along `end`
/// where they are given (the kernel's [`interp_end_directions`]: each direction taken as the end
/// derivative, scaled to the points' polygon length): a half section whose end at a mirror
/// plane runs square to it joins its mirror smoothly. With neither given it is [`ep_curve`].
///
/// # Errors
/// As [`ep_curve`]; [`Error::Argument`] also for a direction with a coordinate that is not
/// finite or of no length, or one given on a curve of degree below 2.
pub fn ep_curve_with_ends(
    points: &[[f64; 3]],
    degree: usize,
    start: Option<[f64; 3]>,
    end: Option<[f64; 3]>,
) -> Result<(Curve, f64)> {
    if start.is_none() && end.is_none() {
        return ep_curve(points, degree);
    }
    if points.len() < 2 || points.len() > CURVE_MAX_POINTS || !points.iter().all(|p| coord_ok(p)) {
        return Err(Error::Argument);
    }
    if points.windows(2).any(|w| w.first() == w.get(1)) {
        return Err(Error::Argument);
    }
    if !(2..=MAX_DEGREE).contains(&degree) {
        return Err(Error::Argument);
    }
    let direction = |d: Option<[f64; 3]>| -> Result<Option<Vec3>> {
        match d {
            Some([x, y, z]) if [x, y, z].iter().all(|c| c.is_finite()) => {
                Ok(Some(Vec3::new(x, y, z)))
            }
            Some(_) => Err(Error::Argument),
            None => Ok(None),
        }
    };
    let (start, end) = (direction(start)?, direction(end)?);
    let data: Vec<Vec3> = points.iter().map(|&[x, y, z]| Vec3::new(x, y, z)).collect();
    run("curve_fit::ep_curve_with_ends", |_| {
        let params = param_values(&data, ParamMethod::ChordLength)?;
        let fit = match interp_end_directions(&data, degree, start, end, ParamMethod::ChordLength) {
            Ok(fit) => fit,
            Err(SolidError::InvalidInput { .. }) => return Ok(Err(Error::Argument)),
            Err(e) => return Err(e),
        };
        let bound = interpolation_bound(&fit, &params, &data)?;
        Ok(record_of(&fit).map(|c| (c, bound)))
    })?
}

/// As [`ep_curve_with_ends`], taking each given vector as the exact end first derivative with
/// respect to the chord-length parameter on `[0, 1]` — both its direction and its length are
/// preserved ([`interp_high_derivs`]). With neither given it is [`ep_curve`].
///
/// # Errors
/// As [`ep_curve`]; [`Error::Argument`] also for a derivative with a non-finite coordinate,
/// a degree below 2 when a derivative is given, a degree above `(points.len() - 1)` plus the
/// number of given end derivatives, or a resulting control polygon past the record's bounds.
pub fn ep_curve_with_end_derivatives(
    points: &[[f64; 3]],
    degree: usize,
    start: Option<[f64; 3]>,
    end: Option<[f64; 3]>,
) -> Result<(Curve, f64)> {
    if start.is_none() && end.is_none() {
        return ep_curve(points, degree);
    }
    if points.len() < 2 || points.len() > CURVE_MAX_POINTS || !points.iter().all(|p| coord_ok(p)) {
        return Err(Error::Argument);
    }
    if points.windows(2).any(|w| w.first() == w.get(1)) {
        return Err(Error::Argument);
    }
    let given = usize::from(start.is_some()) + usize::from(end.is_some());
    if !(2..=MAX_DEGREE).contains(&degree) || degree > (points.len() - 1) + given {
        return Err(Error::Argument);
    }
    let deriv_vec = |d: Option<[f64; 3]>| -> Result<Vec<Vec3>> {
        match d {
            Some([x, y, z]) if [x, y, z].iter().all(|c| c.is_finite()) => {
                Ok(vec![Vec3::new(x, y, z)])
            }
            Some(_) => Err(Error::Argument),
            None => Ok(Vec::new()),
        }
    };
    let (ds, de) = (deriv_vec(start)?, deriv_vec(end)?);
    let data: Vec<Vec3> = points.iter().map(|&[x, y, z]| Vec3::new(x, y, z)).collect();
    run("curve_fit::ep_curve_with_end_derivatives", |_| {
        let params = param_values(&data, ParamMethod::ChordLength)?;
        let fit = match interp_high_derivs(&data, degree, &ds, &de, ParamMethod::ChordLength) {
            Ok(fit) => fit,
            Err(SolidError::InvalidInput { .. }) => return Ok(Err(Error::Argument)),
            Err(e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input)) => {
                return Ok(Err(Error::Argument));
            }
            Err(e) => return Err(e),
        };
        let bound = interpolation_bound(&fit, &params, &data)?;
        Ok(record_of(&fit).map(|c| (c, bound)))
    })?
}

/// The clamped closed B-spline of `degree` through `points` in cyclic order (closing from the
/// last point back to the first), on `[0, 1]` with chord-length parameters, joining smoothly
/// with continuity `degree - 1` across the seam ([`approx_closed_conditions`] for `degree >= 2`,
/// [`interp`] for `degree == 1`), and the kernel's certified bound of how far the curve misses a
/// point at its parameter ([`interpolation_bound`]).
///
/// Unlike [`closed_cv_curve`], which builds an unclamped periodic control-polygon spline, this
/// returns a clamped closed spline on `[0, 1]` so clamped-only operations such as [`rebuild`]
/// and [`refit_within`] accept it directly.
///
/// # Errors
/// [`Error::Argument`] for fewer than three points, more than `CURVE_MAX_POINTS - 1` points
/// (or a fitted polygon past the record's cap), a coordinate that is not finite or past the
/// coordinate bound, any equal adjacent pair (including last back to first), or a degree of 0,
/// above `points.len()`, or past the kernel's most; the kernel's status otherwise.
pub fn closed_ep_curve(points: &[[f64; 3]], degree: usize) -> Result<(Curve, f64)> {
    if points.len() < 3 || points.len() >= CURVE_MAX_POINTS || !points.iter().all(|p| coord_ok(p)) {
        return Err(Error::Argument);
    }
    if points.windows(2).any(|w| w.first() == w.get(1)) || points.first() == points.last() {
        return Err(Error::Argument);
    }
    if degree == 0 || degree > points.len() || degree > MAX_DEGREE {
        return Err(Error::Argument);
    }
    let mut data: Vec<Vec3> = points.iter().map(|&[x, y, z]| Vec3::new(x, y, z)).collect();
    if let Some(&first) = data.first() {
        data.push(first);
    }
    run("curve_fit::closed_ep_curve", |_| {
        let params = param_values(&data, ParamMethod::ChordLength)?;
        let fit_res = if degree == 1 {
            interp(&data, 1, ParamMethod::ChordLength)
        } else {
            approx_closed_conditions(&data, degree, None, degree - 1, ParamMethod::ChordLength)
        };
        let fit = match fit_res {
            Ok(fit) => fit,
            Err(SolidError::InvalidInput { .. }) => return Ok(Err(Error::Argument)),
            Err(e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input)) => {
                return Ok(Err(Error::Argument));
            }
            Err(e) => return Err(e),
        };
        let bound = interpolation_bound(&fit, &params, &data)?;
        Ok(record_of(&fit).map(|c| (c, bound)))
    })?
}

/// What an end of a curve through edit points is held to ([`ep_curve_with_end_conditions`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EndCondition {
    /// Free: the interpolation's own end.
    Free,
    /// Square to the plane of this normal. Asked, the normal is in either sense and of any
    /// length; answered, it is the unit tangent there, in the sense the curve runs.
    SquareTo([f64; 3]),
}

/// A curve through edit points, the kernel's bound of how far it misses them, and the condition
/// each end got ([`ep_curve_with_end_conditions`]).
#[derive(Clone, Debug, PartialEq)]
pub struct EpCurve {
    /// The curve.
    pub curve: Curve,
    /// How far, at most, the curve misses a point at its parameter.
    pub bound: f64,
    /// The condition the start got.
    pub start: EndCondition,
    /// The condition the end got.
    pub end: EndCondition,
}

/// As [`ep_curve_with_ends`], with each end asked a condition instead of given a direction;
/// the fit decides which it can hold and says what each end got. An end square to a plane
/// leaves or reaches its point along the plane's normal, in the sense the points take from
/// that end (the kernel's [`square_to_plane`]: the side they first leave the plane through the
/// end to, more than the model's zone tolerance off it). An end square to a plane that every
/// point lies in, within that tolerance, is left free and answered [`EndCondition::Free`]: the
/// curve could not leave the plane square to it without hooking out of it and back. With both
/// ends free it is [`ep_curve`].
///
/// # Errors
/// As [`ep_curve_with_ends`]; [`Error::Argument`] also for a normal with a coordinate that is
/// not finite or past the coordinate bound, or of no length.
pub fn ep_curve_with_end_conditions(
    points: &[[f64; 3]],
    degree: usize,
    start: EndCondition,
    end: EndCondition,
) -> Result<EpCurve> {
    if points.len() < 2 || points.len() > CURVE_MAX_POINTS || !points.iter().all(|p| coord_ok(p)) {
        return Err(Error::Argument);
    }
    let normal_ok = |c: EndCondition| match c {
        EndCondition::Free => true,
        EndCondition::SquareTo(n) => coord_ok(&n),
    };
    if !normal_ok(start) || !normal_ok(end) {
        return Err(Error::Argument);
    }
    let data: Vec<Vec3> = points.iter().map(|&[x, y, z]| Vec3::new(x, y, z)).collect();
    let (start, end) = run("curve_fit::ep_curve_with_end_conditions", |k| {
        let tol = context_zone_tol_3d(k, None, SmallTopoType::NormalSize);
        let held = |c: EndCondition, at: DerivEnd| match c {
            EndCondition::Free => Ok(None),
            EndCondition::SquareTo([x, y, z]) => {
                square_to_plane(&data, Vec3::new(x, y, z), at, tol)
            }
        };
        match (held(start, DerivEnd::Start), held(end, DerivEnd::End)) {
            (Ok(s), Ok(e)) => Ok(Ok((s, e))),
            (Err(SolidError::InvalidInput { .. }), _)
            | (_, Err(SolidError::InvalidInput { .. })) => Ok(Err(Error::Argument)),
            (Err(e), _) | (_, Err(e)) => Err(e),
        }
    })??;
    let array = |d: Option<Vec3>| d.map(|v| [v.x, v.y, v.z]);
    let (start, end) = (array(start), array(end));
    let (curve, bound) = ep_curve_with_ends(points, degree, start, end)?;
    let got = |d: Option<[f64; 3]>| d.map_or(EndCondition::Free, EndCondition::SquareTo);
    Ok(EpCurve {
        curve,
        bound,
        start: got(start),
        end: got(end),
    })
}

/// The closed B-spline of `degree` (below the number of points) with `points`
/// as its control polygon, closing from the last back to the first, on `[0, 1]`: periodic,
/// so it joins itself smoothly (continuity `degree - 1`) and passes through none of its
/// points. The record holds it as a spline whose polygon repeats its first `degree` points
/// after its last, on the kernel's unclamped uniform knots ([`periodic_uniform`]);
/// [`crate::curve::move_cv`] moves a repeated point with its copy.
///
/// # Errors
/// [`Error::Argument`] for fewer than three points, more than [`CURVE_MAX_POINTS`] (or than a
/// record holds), a coordinate that is not finite or past the coordinate bound, or a degree
/// of 0, not below the number of points, or past the kernel's most.
pub fn closed_cv_curve(points: &[[f64; 3]], degree: usize) -> Result<Curve> {
    if points.len() < 3 || points.len() > CURVE_MAX_POINTS || !points.iter().all(|p| coord_ok(p)) {
        return Err(Error::Argument);
    }
    if degree == 0 || degree >= points.len() || degree > MAX_DEGREE {
        return Err(Error::Argument);
    }
    let knots = periodic_uniform(points.len(), degree).map_err(|_| Error::Argument)?;
    let mut wrapped = points.to_vec();
    wrapped.extend_from_slice(points.get(..degree).ok_or(Error::Argument)?);
    let curve = Curve::Spline {
        knots,
        points: wrapped,
    };
    check_curve(&curve, &mut Budget::input()).map_err(|_| Error::Argument)?;
    Ok(curve)
}

/// `curve` refitted as a clamped spline of `degree` with `spans` uniform spans on `[0, 1]`,
/// and the kernel's certified bound of how far it is from `curve` at every parameter
/// ([`certified_distance`]): `curve` is sampled at even steps of its parameter (mapped onto
/// `[0, 1]`), four per control point, and the samples fitted by least squares at those
/// parameters through its two ends ([`approx_knots`]).
///
/// # Errors
/// [`Error::Argument`] for a curve that is not a valid clamped spline (a rational spline,
/// whose bound the kernel does not certify yet, and a closed periodic one are refused), a
/// degree of 0 or past the record's most ([`MAX_SPLINE_DEGREE`]), no spans, fewer than three
/// control points (`spans + degree`) or more than a record holds; the kernel's status
/// otherwise.
pub fn rebuild(curve: &Curve, degree: usize, spans: usize) -> Result<(Curve, f64)> {
    let nurb = nurb_of(curve)?;
    if !matches!(curve, Curve::Spline { .. })
        || degree == 0
        || degree > MAX_SPLINE_DEGREE
        || spans == 0
    {
        return Err(Error::Argument);
    }
    let count = spans.checked_add(degree).ok_or(Error::Argument)?;
    if !(3..=4096).contains(&count) {
        return Err(Error::Argument);
    }
    let samples = count
        .checked_mul(4)
        .and_then(|s| s.checked_add(1))
        .ok_or(Error::Argument)?;
    // even steps on [0, 1]: the distinct knots of a polyline of that many points
    let steps = clamped_uniform(samples, 1).map_err(|_| Error::Argument)?;
    let params = steps.get(1..=samples).ok_or(Error::Argument)?.to_vec();
    let knots = clamped_uniform(count, degree).map_err(|_| Error::Argument)?;
    run("curve_fit::rebuild", |_| {
        let mut unit = nurb.clone();
        unit.reparam_to_interval(Interval { ul: 0.0, ur: 1.0 })?;
        let data = params
            .iter()
            .map(|&t| unit.eval(t, Side::Left))
            .collect::<solidcore::Result<Vec<Vec3>>>()?;
        let fit = approx_knots(
            &data,
            &params,
            &KnotVector::from_slice(&knots)?,
            count - 1,
            degree,
        )?;
        let bound = certified_distance(&unit, &fit)?;
        Ok(record_of(&fit).map(|c| (c, bound)))
    })?
}

/// How far apart the spline curves `a` and `b` are at the same parameter, at most, over their
/// common domain: the kernel's certified bound ([`certified_distance`]), every rounding
/// counted, so no point `a(t)` is farther than it from `b(t)`. For a caller that fits a curve
/// of its own and must know it lies within a tolerance of what it fits (laid on the fit's
/// parameters). It is the bound [`rebuild`] and [`rebuild_within`] already report; asking it
/// adds no proof to them.
///
/// # Errors
/// [`Error::Argument`] for a curve that is not a valid spline; the kernel's status otherwise
/// (curves on different domains, a rational spline it does not certify yet).
pub fn curve_distance(a: &Curve, b: &Curve) -> Result<f64> {
    let (na, nb) = (nurb_of(a)?, nurb_of(b)?);
    run("curve_fit::curve_distance", |_| {
        Ok(Ok(certified_distance(&na, &nb)?))
    })?
}

/// `curve` refitted as a clamped spline of `degree` on `[0, 1]` within `tolerance` of it at
/// every parameter (mapped onto `[0, 1]`), through its two ends, the start leaving along
/// `start` and the end reached along `end` where they are given, and the kernel's certified
/// bound of how far it is from `curve` ([`refit_within`]: least squares on simple knots, the
/// span with the largest bound halved until every span is within the tolerance, at most 4096
/// control points, as many as [`rebuild`] takes).
///
/// The fit is made on the curve's own domain, so the bound is against the curve as it is
/// given, every span of it; the rebuilt curve is then mapped onto `[0, 1]`. An end that is
/// given a direction leaves along it to within the kernel's numeric zero for angles
/// (`EFF_ZERO_RAD`, a ten-thousandth of a degree): two curves rebuilt with one direction at
/// a point they share meet there within twice that.
///
/// # Errors
/// [`Error::Argument`] for a curve that is not a valid clamped spline (a rational spline and a
/// closed periodic one are refused, as by [`rebuild`]), a degree of 0 or past the record's most
/// ([`MAX_SPLINE_DEGREE`]), a direction given on a degree below 2, a direction with a
/// coordinate that is not finite, of no length, or against the curve's own tangent at that
/// end, or a tolerance not finite or not positive; [`Error::PastTolerance`] with the bound
/// reached when 4096 control points (or the floating-point room of the parameter) do not
/// reach the tolerance, or the tolerance is below what the rounding of the curve's own
/// coordinates allows any bound to be; [`Error::Unsupported`] when they reach it but an end
/// does not leave along its direction (a direction square to the curve's own there, or an end
/// leg only a few roundings of its coordinates long, as on a small curve far from the
/// origin), or when the rebuilt curve has knots that `[0, 1]` cannot keep apart; the
/// kernel's status otherwise.
pub fn rebuild_within(
    curve: &Curve,
    degree: usize,
    tolerance: f64,
    start: Option<[f64; 3]>,
    end: Option<[f64; 3]>,
) -> Result<(Curve, f64)> {
    let nurb = nurb_of(curve)?;
    if !matches!(curve, Curve::Spline { .. })
        || degree == 0
        || degree > MAX_SPLINE_DEGREE
        || !tolerance.is_finite()
        || tolerance <= 0.0
    {
        return Err(Error::Argument);
    }
    if (start.is_some() || end.is_some()) && degree < 2 {
        return Err(Error::Argument);
    }
    let direction = |d: Option<[f64; 3]>| -> Result<Option<Vec3>> {
        match d {
            Some([x, y, z]) if [x, y, z].iter().all(|c| c.is_finite()) => {
                Ok(Some(Vec3::new(x, y, z)))
            }
            Some(_) => Err(Error::Argument),
            None => Ok(None),
        }
    };
    let (start, end) = (direction(start)?, direction(end)?);
    // How many spans of non-zero length a knot vector has.
    let spans = |knots: &[f64]| {
        knots
            .windows(2)
            .filter(|w| matches!(w, [a, b] if a < b))
            .count()
    };
    run("curve_fit::rebuild_within", |_| {
        // The fit is made on the curve's own domain, so its bound is against the curve as it
        // was given: mapped onto [0, 1] first, two knots the mapping rounds together would
        // lose the span between them, and the bound would be against another curve.
        let fit = match refit_within(&nurb, degree, tolerance, start, end, 4096) {
            Ok(fit) => fit,
            Err(SolidError::InvalidInput { .. }) => return Ok(Err(Error::Argument)),
            Err(e) => return Err(e),
        };
        if fit.bound > tolerance {
            return Ok(Err(Error::PastTolerance { bound: fit.bound }));
        }
        // within the tolerance, but an end does not leave along its direction: the search
        // stopped at its limit before the end's reach was positive, or the end's leg is too
        // short against the rounding of its coordinates to lie along the direction
        if !fit.ends_held() {
            return Ok(Err(Error::Unsupported(
                "an end the fit cannot bring to leave along its direction",
            )));
        }
        // Onto [0, 1], as every curve of this module. The rebuilt curve's own knots are
        // mapped; two of them rounded together would lose a span of it.
        let bound = fit.bound;
        let mut unit = fit.curve;
        let before = spans(unit.knots());
        unit.reparam_to_interval(Interval { ul: 0.0, ur: 1.0 })?;
        if spans(unit.knots()) != before {
            return Ok(Err(Error::Unsupported(
                "a rebuilt curve whose knots cannot be kept apart on [0, 1]",
            )));
        }
        Ok(record_of(&unit).map(|c| (c, bound)))
    })?
}

pub use solidcore_record::curve_query::FitSplineBounds;

impl Answer for FitSplineBounds {}

/// The kernel's bounds for a cubic spline fitted elsewhere through points (a sketch's fit
/// point spline): `pieces` are its spans in order, each as four Bezier control points, the last
/// point of one the first of the next, so its fit points are the pieces' ends. `near` lists
/// points that stand for a fit point without being it (points merged into it), each with the
/// fit point's index (0 to the number of pieces).
///
/// The spline is the clamped cubic B-spline with those control points and every interior
/// break three times, the polygon the degree 1 spline through the fit points on the same
/// breaks (even steps on `[0, 1]`: the bounds compare span with span, so they do not depend
/// on where the breaks are).
///
/// # Errors
/// [`Error::Argument`] without pieces, for more control points than [`CURVE_MAX_POINTS`] (or
/// than a record holds), a coordinate that is not finite or past the coordinate bound, a piece
/// that does not start where the one before it ends, or an index past the fit points; the
/// kernel's status otherwise.
pub fn fit_spline_bounds(
    pieces: &[[[f64; 3]; 4]],
    near: &[(usize, [f64; 3])],
) -> Result<FitSplineBounds> {
    let first = pieces.first().ok_or(Error::Argument)?;
    let fit_points = pieces.len().checked_add(1).ok_or(Error::Argument)?;
    let count = pieces
        .len()
        .checked_mul(3)
        .and_then(|c| c.checked_add(1))
        .ok_or(Error::Argument)?;
    if count > CURVE_MAX_POINTS
        || !pieces.iter().flatten().all(|p| coord_ok(p))
        || !near.iter().all(|(i, p)| *i < fit_points && coord_ok(p))
        || pieces.windows(2).any(|w| match w {
            [a, b] => a[3] != b[0],
            _ => true,
        })
    {
        return Err(Error::Argument);
    }
    // the fit points' parameters: the distinct knots of the polygon through them
    let polygon_knots = clamped_uniform(fit_points, 1).map_err(|_| Error::Argument)?;
    let breaks = polygon_knots.get(1..=fit_points).ok_or(Error::Argument)?;
    let (start, end) = match (breaks.first(), breaks.last()) {
        (Some(s), Some(e)) => (*s, *e),
        _ => return Err(Error::Argument),
    };
    let interior = breaks.get(1..pieces.len()).ok_or(Error::Argument)?;
    let mut spline_knots = vec![start; 4];
    spline_knots.extend(interior.iter().flat_map(|t| [*t; 3]));
    spline_knots.extend([end; 4]);
    let mut spline_points = vec![first[0]];
    let mut polygon_points = vec![first[0]];
    for [_, b, c, d] in pieces {
        spline_points.extend([*b, *c, *d]);
        polygon_points.push(*d);
    }
    let spline = nurb_of(&Curve::Spline {
        knots: spline_knots,
        points: spline_points,
    })?;
    let polygon = nurb_of(&Curve::Spline {
        knots: polygon_knots.clone(),
        points: polygon_points,
    })?;
    let params = near
        .iter()
        .map(|(i, _)| breaks.get(*i).copied().ok_or(Error::Argument))
        .collect::<Result<Vec<f64>>>()?;
    let data: Vec<Vec3> = near
        .iter()
        .map(|&(_, [x, y, z])| Vec3::new(x, y, z))
        .collect();
    run("curve_fit::fit_spline_bounds", |_| {
        let bulge = certified_distance(&spline, &polygon)?;
        let deviation = if data.is_empty() {
            0.0
        } else {
            interpolation_bound(&spline, &params, &data)?
        };
        Ok(FitSplineBounds { deviation, bulge })
    })
}

/// Record edge `edge` of `body` (through `order`, its record's [`Order`]) as a free curve: the
/// edge's curve trimmed to the edge ([`create_trimmed_nurbs_curve`]: its B-spline over the
/// edge's interval, a trimmed or intersection edge's included) as a clamped spline of `degree`
/// (2 or 3) with at most `spans` spans on `[0, 1]`, running the way the edge's curve runs, and
/// the largest distance in mm between it and the edge, kept when within `tol`.
///
/// A trimmed curve that already fits (its degree at most `degree`, its spans at most `spans`:
/// a skin's section edge on the section's own knots) is the edge itself: raised to `degree`
/// exactly ([`crate::curve_knots::set_degree`]) and put on `[0, 1]`, its bound the kernel's
/// certified rounding. Any other is refitted with `spans` uniform spans ([`rebuild`]), and the
/// distance is measured. The distance is between the shapes, whatever their parameters: the
/// kernel's sampled closest-point maximum taken both ways
/// ([`solidcore::curve::curve::Curve::curve_max_distance_between`], its samples by the knot
/// counts and the largest gap refined by a local maximisation). It is measured, not certified:
/// a gap narrower than the kernel's sampling can be missed. The span count is used as given:
/// a refit past `tol` is refused, and more spans fit closer.
///
/// # Errors
/// [`Error::Argument`] for an index past the record's edges, a degree outside `2..=3`, no
/// spans, or a `tol` not finite or negative; [`Error::Unsupported`] for an edge whose curve has
/// no B-spline form, or a rational one (a circle's, an ellipse's: the refit takes polynomial
/// splines); [`Error::PastTolerance`] with the distance when it is past `tol`;
/// [`Error::Record`] for an edge curve the record cannot hold; the kernel's status otherwise.
pub fn edge_as_curve(
    body: &Body,
    order: &Order,
    edge: usize,
    degree: usize,
    spans: usize,
    tol: f64,
) -> Result<(Curve, f64)> {
    if !(2..=3).contains(&degree) || spans == 0 || !tol.is_finite() || tol < 0.0 {
        return Err(Error::Argument);
    }
    let e = order::edge(order, edge)?;
    let trimmed = read_body("curve_fit::edge_as_curve", body, |k, b| {
        let Some(curve) = create_trimmed_nurbs_curve(k, b, e)? else {
            return Ok(Err(Error::Unsupported(
                "an edge whose curve has no B-spline form",
            )));
        };
        let made = kernel_record(k, &curve, &curve.natural_interval())?;
        Ok(match solidcore_convert::record_curve(made.curve) {
            Ok(curve) => Ok(curve),
            Err(Invalid(why)) => Err(Error::Record(why.to_owned())),
        })
    })??;
    if !matches!(trimmed, Curve::Spline { .. }) {
        return Err(Error::Unsupported(
            "a rational edge: the refit takes polynomial splines (its fit's certified bound)",
        ));
    }
    if let Some((own, bound)) = as_itself(&trimmed, degree, spans, tol)? {
        return if bound <= tol {
            Ok((own, bound))
        } else {
            Err(Error::PastTolerance { bound })
        };
    }
    // rebuild's own bound compares the two at one parameter; the edge's parameter is not the
    // refit's spacing, so that bound can stand far above the gap between the shapes
    let (fit, _) = rebuild(&trimmed, degree, spans)?;
    let bound = run("curve_fit::edge_as_curve", |k| {
        let (Some(edge), Some(refit)) = (kernel_curve(k, &trimmed)?, kernel_curve(k, &fit)?) else {
            return Ok(Err(Error::Argument));
        };
        // each curve's samples dropped onto the other, the largest gap refined (0 samples:
        // the kernel's count from the knots, then its local maximisation)
        let there = refit.curve.curve_max_distance_between(
            k,
            &refit.interval,
            &edge.curve,
            edge.interval.min(),
            edge.interval.max(),
            0,
            None,
        )?;
        let back = edge.curve.curve_max_distance_between(
            k,
            &edge.interval,
            &refit.curve,
            refit.interval.min(),
            refit.interval.max(),
            0,
            None,
        )?;
        Ok(Ok(there.distance.max(back.distance)))
    })??;
    if bound <= tol {
        Ok((fit, bound))
    } else {
        Err(Error::PastTolerance { bound })
    }
}

/// The polynomial spline `curve` as itself when it fits `degree` and `spans` (its degree and
/// its span count at most those): raised to `degree` (exact, with the kernel's certified bound
/// of the rounding) and its parameter mapped onto `[0, 1]`; `None` when it does not fit.
fn as_itself(curve: &Curve, degree: usize, spans: usize, tol: f64) -> Result<Option<(Curve, f64)>> {
    let Curve::Spline { knots, .. } = curve else {
        return Ok(None);
    };
    let own_spans = knots
        .windows(2)
        .filter(|w| matches!(w, [a, b] if b > a))
        .count();
    if nurb_of(curve)?.degree() > degree || own_spans > spans {
        return Ok(None);
    }
    let (raised, bound) = crate::curve_knots::set_degree(curve, degree, tol)?;
    let bound = bound.ok_or(Error::Argument)?;
    let mut unit = nurb_of(&raised)?;
    run("curve_fit::edge_as_curve", |_| {
        unit.reparam_to_interval(Interval { ul: 0.0, ur: 1.0 })?;
        Ok(record_of(&unit).map(|c| Some((c, bound))))
    })?
}

/// The kernel's curve of the record spline `curve` over its whole domain; `None` for a curve
/// the conversion refuses.
fn kernel_curve(k: &Kernel, curve: &Curve) -> solidcore::Result<Option<EdgeCurve>> {
    let (Ok(record), Natural::Range(lo, hi)) = (solidcore_convert::curve(curve), curve.natural())
    else {
        return Ok(None);
    };
    from_parameters(k, &record, [lo, hi]).map(Some)
}

#[cfg(test)]
#[path = "curve_fit_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
