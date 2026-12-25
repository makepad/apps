//! Knots and degree of a free curve: a knot inserted or removed, the degree raised or lowered,
//! the curve split in two at a parameter. The curve is the record's ([`Curve`], a clamped
//! spline or rational spline); every step is the kernel's ([`NurbCurve::insert_knot`],
//! [`NurbCurve::remove_knot`], [`NurbCurve::elevate_degree`], [`NurbCurve::reduce_degree_once`],
//! [`NurbCurve::split`]: The NURBS Book's algorithms A5.1, A5.8, A5.9 and A5.11, and knot
//! insertion to full multiplicity), and a change that is not exact is kept only within a
//! tolerance of the kernel's certified bound ([`certified_distance`]). Ops checks the inputs
//! and converts.
//! A closed periodic curve (unclamped knots, as `curve_fit::closed_cv_curve` makes) is refused
//! for now: the kernel's knot routines take clamped knots. A curve's joints, where its knots make
//! it at most continuous ([`joints`]), are read from its knots as they are, clamped or not.
//! Loose Bézier pieces are sorted into the chains that run on smoothly ([`bezier_chains`], the kernel's).

use solidcore::error::nurbs::NurbsFailure;
use solidcore::nurbs::crv_basic::Curve as NurbCurve;
use solidcore::nurbs::crv_deviation::{certified_distance, certified_rational_distance_by_span};
use solidcore::nurbs::crv_reduce::{reduce_to_points as reduce_to_points_of, Reduction};
use solidcore::nurbs::math::{CPoint, NOW};
use solidcore_record::brep::{check_curve, Budget, Curve, Natural, MAX_SPLINE_DEGREE};

use crate::session::run;
use crate::{Error, Result};

/// Which way round the line through `origin` along `axis` `curve` turns over `interval` of its
/// parameter, as the kernel proves it ([`solidcore::nurbs::certificate::turn_about_axis`]):
/// `Some(1.0)` counter-clockwise seen from the tip of `axis`, `Some(-1.0)` clockwise, `None`
/// when that is not proved (the curve turns back or stands still about the line somewhere, or
/// the bound cannot tell). Any knots the record takes.
///
/// # Errors
/// [`Error::Argument`] for a curve that is not a valid spline or rational spline, or a
/// coordinate or interval end that is not finite; the kernel's status otherwise (an interval
/// that is not increasing).
pub fn turn_about_axis(
    curve: &Curve,
    interval: [f64; 2],
    origin: [f64; 3],
    axis: [f64; 3],
) -> Result<Option<f64>> {
    let nurb = net_of(curve)?;
    if !origin
        .iter()
        .chain(&axis)
        .chain(&interval)
        .all(|x| x.is_finite())
    {
        return Err(Error::Argument);
    }
    let ([ox, oy, oz], [ax, ay, az]) = (origin, axis);
    let (o, a) = (
        solidcore::Point3::new(ox, oy, oz),
        solidcore::Vec3::new(ax, ay, az),
    );
    run("curve_knots::turn_about_axis", |_| {
        Ok(Ok(solidcore::nurbs::certificate::turn_about_axis(
            &nurb, o, a, interval,
        )?))
    })?
}

/// `curve` with the knot `t` inserted once: the same curve, one control point more.
///
/// # Errors
/// [`Error::Argument`] for a curve that is not a valid clamped spline or rational spline, a `t`
/// not strictly inside its domain, or a knot already as many times as the degree (one more would
/// break the curve); the kernel's status otherwise.
pub fn insert_knot(curve: &Curve, t: f64) -> Result<Curve> {
    let nurb = nurb_of(curve)?;
    if !interior(curve, t) || multiplicity(nurb.knots(), t) >= nurb.degree() {
        return Err(Error::Argument);
    }
    run("curve_knots::insert_knot", |_| {
        Ok(record_of(&nurb.insert_knot(t, 1)?))
    })?
}

/// `curve` with a knot inserted at the middle of each of its spans
/// ([`solidcore::nurbs::knots::span_midpoints`]; Boehm's insertion, [`NurbCurve::insert_knot`]):
/// the same curve, twice the spans, so a curve fitted on its knots has twice the freedom.
///
/// # Errors
/// [`Error::Argument`] for a curve that is not a valid clamped spline or rational spline, or a
/// result the record cannot hold (more control points than it takes); the kernel's status
/// otherwise.
pub fn halve_spans(curve: &Curve) -> Result<Curve> {
    let nurb = nurb_of(curve)?;
    let Natural::Range(t0, t1) = curve.natural() else {
        return Err(Error::Argument);
    };
    let mids = solidcore::nurbs::knots::span_midpoints(nurb.knots(), [t0, t1]);
    run("curve_knots::halve_spans", |_| {
        let mut halved = nurb;
        for t in mids {
            halved = halved.insert_knot(t, 1)?;
        }
        Ok(record_of(&halved))
    })?
}

/// `curve` with one copy of its interior knot `t` removed (The NURBS Book, A5.8; a knot of
/// multiplicity `m` keeps `m - 1`), and the kernel's certified bound of how far the result is
/// from `curve` (measured against the curve as it was, never the removal's own estimate), kept
/// when within `tol`. A spline's bound is
/// [`solidcore::nurbs::crv_deviation::certified_distance`]; a rational spline's is the largest
/// span bound of [`solidcore::nurbs::crv_deviation::certified_rational_distance_by_span`], which
/// bounds the curves' own points (the homogeneous ones divided by their weights) and needs every
/// weight positive: a removal that leaves a weight that is not is refused.
///
/// # Errors
/// [`Error::Argument`] for a curve that is not a valid clamped spline or rational spline (a
/// closed periodic one is refused), a `t` that is not one of its interior knots, or a `tol` not
/// finite or negative; [`Error::PastTolerance`] with the bound when it is past `tol`;
/// [`Error::Refused`] for a rational removal that leaves a weight that is not positive; the
/// kernel's status otherwise.
pub fn remove_knot(curve: &Curve, t: f64, tol: f64) -> Result<(Curve, f64)> {
    let nurb = nurb_of(curve)?;
    if !matches!(curve, Curve::Spline { .. } | Curve::RationalSpline { .. })
        || !interior(curve, t)
        || multiplicity(nurb.knots(), t) == 0
        || !tol.is_finite()
        || tol < 0.0
    {
        return Err(Error::Argument);
    }
    run("curve_knots::remove_knot", |_| {
        Ok(remove_one(&nurb, t)?.and_then(|(c, bound)| {
            if bound <= tol {
                record_of(&c).map(|c| (c, bound))
            } else {
                Err(Error::PastTolerance { bound })
            }
        }))
    })?
}

/// `nurb` with one copy of its interior knot `t` removed, whatever it moves, and the kernel's
/// certified bound of the move against `nurb` as it is ([`certified_distance`], or for a rational
/// curve the largest span bound of [`certified_rational_distance_by_span`]); [`Error::NoEffect`]
/// when the kernel removes nothing, [`Error::Refused`] with [`WEIGHT_NOT_POSITIVE`] when a
/// rational removal leaves a weight that is not positive (the rational bound needs them all
/// positive, and such a curve leaves its control points' hull).
fn remove_one(nurb: &NurbCurve, t: f64) -> solidcore::Result<Result<(NurbCurve, f64)>> {
    let removal = nurb.remove_knot(t, 1, f64::MAX)?;
    if removal.removed == 0 {
        return Ok(Err(Error::NoEffect));
    }
    if !nurb.is_rational() {
        let bound = certified_distance(nurb, &removal.curve)?;
        return Ok(Ok((removal.curve, bound)));
    }
    if !removal.curve.cpts().iter().all(|p| p.w > 0.0) {
        return Ok(Err(Error::Refused {
            operation: "curve_knots::remove_knot",
            reason: WEIGHT_NOT_POSITIVE,
        }));
    }
    let bound = certified_rational_distance_by_span(nurb, &removal.curve)?
        .iter()
        .map(|s| s.bound)
        .fold(0.0_f64, f64::max);
    Ok(Ok((removal.curve, bound)))
}

/// `curve` (a clamped spline or rational spline) with the joints it does not need taken out, and
/// the largest of the certified bounds it moved by (0 where it moved nowhere): the kernel's
/// [`solidcore::nurbs::crv_reduce::without_smooth_joints`], which takes copies of each joint's knot
/// out one at a time, each removal certified on the stretch of the curve it can move, while every
/// point stays within `tol` of where it was.
///
/// # Errors
/// [`Error::Argument`] for a curve that is not a valid clamped spline or rational spline, or a
/// `tol` not finite or negative; the kernel's status otherwise. A removal past `tol`, one that
/// leaves a weight that is not positive, or one the kernel refuses or cannot bound ends that
/// joint's removals: it is not an error.
pub fn without_smooth_joints(curve: &Curve, tol: f64) -> Result<(Curve, f64)> {
    let nurb = nurb_of(curve)?;
    if !tol.is_finite() || tol < 0.0 {
        return Err(Error::Argument);
    }
    run("curve_knots::without_smooth_joints", |_| {
        let (out, moved) = solidcore::nurbs::crv_reduce::without_smooth_joints(&nurb, tol)?;
        Ok(record_of(&out).map(|c| (c, moved)))
    })?
}

/// Why [`remove_knot`] refuses a rational removal: it leaves a weight that is not positive.
pub const WEIGHT_NOT_POSITIVE: &str = "the removal leaves a weight that is not positive";

/// Why [`reduce_to_points`] refuses a curve that runs out of knots to take out before it reaches
/// its cap.
pub const TOO_FEW_KNOTS: &str = "too few of its knots can be taken out (a corner's, and those whose removal would move a point held, stay)";

/// `curve`, a clamped spline with any number of control points, with knots taken out until it has
/// at most `cap`, and the kernel's certified distance of the result from `curve` (the largest
/// distance between them, over the whole curve), kept within `budget`. A curve with at most `cap`
/// points is returned as it is, bound 0.
///
/// A knot is left in where the curve has a corner (a knot held as many times as the degree whose
/// two sides meet at more than a tiny angle) and where taking it out would move the curve at one
/// of `keep`, or at the ends of its domain, by more than rounding: those points stay where they are.
/// Knots are taken out greedily, the one whose removal moves the curve least first, and the
/// result is checked against `budget` once.
///
/// # Errors
/// [`Error::Argument`] for a curve that is not a clamped spline (a rational one is refused: the
/// kernel does not certify its bound), a `cap` the degree does not allow or the record does not
/// hold, a `budget` that is not finite or is not positive and normal, or a `keep` not finite;
/// [`Error::PastTolerance`] with the certified distance of the curve with all the removals made,
/// past `budget`, when that curve reaches `cap`; [`Error::Refused`] with [`TOO_FEW_KNOTS`] when no
/// knot is left to take out before `cap` is reached.
pub fn reduce_to_points(
    curve: &Curve,
    cap: usize,
    budget: f64,
    keep: &[f64],
) -> Result<(Curve, f64)> {
    let Curve::Spline { knots, points } = curve else {
        return Err(Error::Argument);
    };
    if !budget.is_finite() || budget < f64::MIN_POSITIVE || !keep.iter().all(|t| t.is_finite()) {
        return Err(Error::Argument);
    }
    let nurb = long_nurb_of(knots, points)?;
    if cap > 4096 || cap <= nurb.degree() {
        return Err(Error::Argument);
    }
    if nurb.cpts().len() <= cap {
        return Ok((curve.clone(), 0.0));
    }
    run("curve_knots::reduce_to_points", |_| {
        Ok(match reduce_to_points_of(nurb, cap, budget, keep)? {
            Reduction::Reached { curve, bound } => record_of(&curve).map(|c| (c, bound)),
            Reduction::PastBudget { bound } => Err(Error::PastTolerance { bound }),
            Reduction::TooFewKnots { .. } => Err(Error::Refused {
                operation: "curve_knots::reduce_to_points",
                reason: TOO_FEW_KNOTS,
            }),
        })
    })?
}

/// The kernel's curve of a clamped spline of any size, valid as the record takes a spline but for
/// the number of its control points.
fn long_nurb_of(knots: &[f64], points: &[[f64; 3]]) -> Result<NurbCurve> {
    let degree = knots
        .len()
        .checked_sub(points.len() + 1)
        .ok_or(Error::Argument)?;
    let n = points.len();
    let flat =
        |ends: Option<&[f64]>| ends.is_some_and(|e| e.windows(2).all(|w| w.first() == w.get(1)));
    let valid = (1..=MAX_SPLINE_DEGREE).contains(&degree)
        && n > degree
        && knots.iter().all(|k| k.is_finite())
        && knots.windows(2).all(|w| w.first() <= w.get(1))
        && points
            .iter()
            .flatten()
            .all(|x| x.is_finite() && x.abs() <= 1e12)
        && flat(knots.get(..=degree))
        && flat(knots.get(n..))
        && knots.get(degree) < knots.get(n);
    if !valid {
        return Err(Error::Argument);
    }
    let pw: Vec<CPoint> = points
        .iter()
        .map(|&[x, y, z]| CPoint::new(x, y, z, NOW))
        .collect();
    NurbCurve::new(pw, degree, knots.to_vec()).map_err(|_| Error::Argument)
}

/// `curve` of degree `degree`, and the kernel's certified bound of how far it is from `curve`
/// ([`solidcore::nurbs::crv_deviation::certified_distance`]). Raising it is exact in exact
/// arithmetic (the same curve, more control points; `tol` is not used), its bound the
/// rounding; the same degree is the curve as it is, bound 0; lowering it (The NURBS Book,
/// A5.11, once per degree) is kept when the bound is within `tol`. A rational spline is raised
/// with no bound (`None`): the kernel's bound does not take rational curves yet.
///
/// # Errors
/// [`Error::Argument`] for a curve that is not a valid clamped spline or rational spline (a
/// closed periodic one is refused), a degree of 0 or past the record's most
/// ([`MAX_SPLINE_DEGREE`]), a `tol` not finite or negative, or a lower degree of a rational
/// spline (whose bound the kernel does not certify yet); [`Error::PastTolerance`] with the
/// bound when it is past `tol`; [`Error::NoEffect`] when the kernel does not lower it; the
/// kernel's status otherwise.
pub fn set_degree(curve: &Curve, degree: usize, tol: f64) -> Result<(Curve, Option<f64>)> {
    let nurb = nurb_of(curve)?;
    if degree == 0 || degree > MAX_SPLINE_DEGREE || !tol.is_finite() || tol < 0.0 {
        return Err(Error::Argument);
    }
    if let Some(raise) = degree.checked_sub(nurb.degree()) {
        if raise == 0 {
            return Ok((curve.clone(), Some(0.0)));
        }
        let rational = !matches!(curve, Curve::Spline { .. });
        return run("curve_knots::set_degree", |_| {
            let raised = nurb.elevate_degree(raise)?;
            if rational {
                return Ok(record_of(&raised).map(|c| (c, None)));
            }
            let bound = certified_distance(&nurb, &raised)?;
            Ok(record_of(&raised).map(|c| (c, Some(bound))))
        })?;
    }
    if !matches!(curve, Curve::Spline { .. }) {
        return Err(Error::Argument);
    }
    run("curve_knots::set_degree", |_| {
        let mut lowered = nurb.clone();
        while lowered.degree() > degree {
            // lowered whatever it moves; the certified bound decides
            match lowered.reduce_degree_once(f64::MAX)?.curve {
                Some(c) => lowered = c,
                None => return Ok(Err(Error::NoEffect)),
            }
        }
        Ok(within(&nurb, &lowered, tol)?.map(|(c, bound)| (c, Some(bound))))
    })?
}

/// `curve` cut at `t`, strictly inside its domain: the piece before (over `[start, t]`) and
/// the piece after (over `[t, end]`), each a clamped curve of `curve`'s degree, rational where
/// `curve` is, together the same shape ([`NurbCurve::split`]: `t` inserted to full
/// multiplicity and the control points shared out). A `t` within `1e-6` of the domain's length
/// of a knot is moved onto that knot (the kernel's snap), so the pieces meet on it.
///
/// # Errors
/// [`Error::Argument`] for a curve that is not a valid clamped spline or rational spline (a
/// closed periodic one is refused: cut it open at its seam first), or a `t` not strictly inside
/// its domain or within the kernel's snap of an end; the kernel's status otherwise.
pub fn split_at(curve: &Curve, t: f64) -> Result<(Curve, Curve)> {
    let nurb = nurb_of(curve)?;
    if !interior(curve, t) {
        return Err(Error::Argument);
    }
    run("curve_knots::split_at", |_| {
        let (before, after) = match nurb.split(t) {
            Ok(pieces) => pieces,
            Err(e) if e.nurbs_failure() == Some(&NurbsFailure::Parameter) => {
                return Ok(Err(Error::Argument))
            }
            Err(e) => return Err(e),
        };
        Ok(record_of(&before).and_then(|b| record_of(&after).map(|a| (b, a))))
    })?
}

/// The joints of spline `curve` strictly inside `interval`, in order: its knots held at least
/// as many times as its degree, where it is at most continuous, as where the pieces of a chain
/// meet ([`solidcore::nurbs::knots::joints`]).
///
/// # Errors
/// [`Error::Argument`] for a curve that is not a spline or rational spline, or whose knots are
/// fewer than its control points need.
pub fn joints(curve: &Curve, interval: [f64; 2]) -> Result<Vec<f64>> {
    let (knots, count) = match curve {
        Curve::Spline { knots, points } => (knots, points.len()),
        Curve::RationalSpline { knots, homogeneous } => (knots, homogeneous.len()),
        _ => return Err(Error::Argument),
    };
    let degree = knots.len().checked_sub(count + 1).ok_or(Error::Argument)?;
    Ok(solidcore::nurbs::knots::joints(knots, degree, interval))
}

/// The record of `changed` and the kernel's certified bound of its distance from `original`,
/// when that is within `tol`, else [`Error::PastTolerance`] with the bound.
fn within(
    original: &NurbCurve,
    changed: &NurbCurve,
    tol: f64,
) -> solidcore::Result<Result<(Curve, f64)>> {
    let bound = certified_distance(original, changed)?;
    Ok(if bound <= tol {
        record_of(changed).map(|c| (c, bound))
    } else {
        Err(Error::PastTolerance { bound })
    })
}

/// The kernel's curve of a record spline or rational spline that is valid and clamped (its
/// first and last `degree + 1` knots equal), as the kernel's knot routines take it.
///
/// # Errors
/// [`Error::Argument`] for another curve, one the record refuses, or knots not clamped.
pub(crate) fn nurb_of(curve: &Curve) -> Result<NurbCurve> {
    let nurb = net_of(curve)?;
    let (knots, degree) = (nurb.knots(), nurb.degree());
    let flat =
        |ends: Option<&[f64]>| ends.is_some_and(|e| e.windows(2).all(|w| w.first() == w.get(1)));
    let last = knots.len().checked_sub(degree + 1);
    if !flat(knots.get(..=degree)) || !flat(last.and_then(|s| knots.get(s..))) {
        return Err(Error::Argument);
    }
    Ok(nurb)
}

/// The kernel's curve of a record spline or rational spline that is valid, on any knots the
/// record takes (clamped, or a closed curve's periodic ones): its control points and their
/// weights, its degree and knots as they are.
///
/// # Errors
/// [`Error::Argument`] for another curve, or one the record refuses.
pub(crate) fn net_of(curve: &Curve) -> Result<NurbCurve> {
    check_curve(curve, &mut Budget::input()).map_err(|_| Error::Argument)?;
    let (knots, pw): (&[f64], Vec<CPoint>) = match curve {
        Curve::Spline { knots, points } => (
            knots,
            points
                .iter()
                .map(|&[x, y, z]| CPoint::new(x, y, z, NOW))
                .collect(),
        ),
        Curve::RationalSpline { knots, homogeneous } => (
            knots,
            homogeneous
                .iter()
                .map(|&[x, y, z, w]| CPoint::new(x, y, z, w))
                .collect(),
        ),
        _ => return Err(Error::Argument),
    };
    let degree = knots
        .len()
        .checked_sub(pw.len() + 1)
        .ok_or(Error::Argument)?;
    NurbCurve::new(pw, degree, knots.to_vec()).map_err(|_| Error::Argument)
}

/// The record of the kernel's curve `nurb`: a spline where no control point carries a weight,
/// a rational spline where every one does.
///
/// # Errors
/// [`Error::Argument`] for a curve mixing the two, or one the record refuses (more control
/// points or a higher degree than a record holds).
pub(crate) fn record_of(nurb: &NurbCurve) -> Result<Curve> {
    let pw = nurb.cpts();
    let knots = nurb.knots().to_vec();
    let curve = if pw.iter().all(|p| p.w == NOW) {
        Curve::Spline {
            knots,
            points: pw.iter().map(|p| [p.x, p.y, p.z]).collect(),
        }
    } else if pw.iter().all(|p| p.w != NOW) {
        Curve::RationalSpline {
            knots,
            homogeneous: pw.iter().map(|p| [p.x, p.y, p.z, p.w]).collect(),
        }
    } else {
        return Err(Error::Argument);
    };
    check_curve(&curve, &mut Budget::input()).map_err(|_| Error::Argument)?;
    Ok(curve)
}

/// Bézier `pieces` (each its control points, in a plane) sorted into the chains that run on
/// smoothly, each its pieces in order with whether it runs backwards (the kernel's
/// [`solidcore::nurbs::bezier_chain::chains`]: ends within `tol`, tangents within about a
/// microradian, never round a corner). The chains of loose pieces that one curve was cut into are
/// what [`joints`] and [`remove_knot`] then make one curve with as few control points as its
/// smoothness allows.
#[must_use]
pub fn bezier_chains(pieces: &[Vec<[f64; 2]>], tol: f64) -> Vec<Vec<(usize, bool)>> {
    solidcore::nurbs::bezier_chain::chains(pieces, tol)
}

/// Whether `t` lies strictly inside the domain of the (valid) spline `curve`.
fn interior(curve: &Curve, t: f64) -> bool {
    matches!(curve.natural(), Natural::Range(a, b) if a < t && t < b)
}

/// How many times `t` appears among `knots`.
fn multiplicity(knots: &[f64], t: f64) -> usize {
    knots.iter().filter(|k| **k == t).count()
}

#[cfg(test)]
// the oracles are closed forms, not ops geometry
#[allow(clippy::disallowed_methods)]
#[path = "curve_knots_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
