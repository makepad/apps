//! A curve refitted to a tolerance: the clamped spline of a given degree, through the source's
//! two end points and leaving each given end along its direction, with the fewest spans a
//! halving search finds whose certified distance from the source is within the tolerance.
//!
//! Upstream: none (not upstream; solidcore-native).
//!
//! | Rust               | Upstream |
//! |--------------------|----------|
//! | [`WithinFit`]      | none     |
//! | [`refit_within`]   | none     |
//!
//! The search starts with one span (two even spans for degree 2 with both directions given:
//! one span of degree 2 has a single inner control point, which cannot lie on both end
//! lines). Each round samples the source, fits the samples by least squares at their
//! parameters ([`approx_end_directions`]), and certifies the fit span by span
//! ([`certified_distance_by_span`]). While a span of the fit is past the tolerance, the span
//! with the largest bound is halved (a new simple knot at its middle); while the start's
//! reach is not positive the first span is halved instead, and the last while the end's is
//! not (the fit turns back at that end: Schneider's fit of one Bézier piece splits there
//! too). One knot a round keeps the spans few: a span next to the worst one often comes
//! within the tolerance once the worst is halved. Which span is halved does not depend on
//! the tolerance, so a looser tolerance stops on a fit that a tighter one passes through:
//! its knots are among the tighter one's. The search stops when every span is within the
//! tolerance and every reach is positive, or when the next knots would need more control
//! points than allowed, or a middle has no floating-point room inside its span. It makes one
//! fit and one certificate for every span it adds. A tolerance below what the certificate's
//! rounding terms come to for the source ([`certified_distance_floor`]) is one no span's
//! bound can come within: the search then stops after its first fit.
//!
//! A held end's leg is formed along its direction, `P_0 + s T_0`, and stored in floating
//! point: each coordinate of the second control point rounds once. On a leg many such
//! roundings long the stored leg is the direction to within nothing that matters; on a leg a
//! few roundings long (a short leg far from the origin) it is not, and no fit can make it so.
//! The result therefore says how far each stored leg is from its direction
//! ([`WithinFit::start_turn`], [`WithinFit::end_turn`]), and [`WithinFit::ends_held`] is the
//! question a caller asks before it relies on the directions.
//!
//! The samples: the source's two end points, and in every span of the fit `2 (p + 1)`
//! parameters at even steps strictly inside it and its right break. Every span then holds at
//! least `p + 1` distinct parameters, so the samples fix the fit: a spline of degree `p` that
//! vanishes at `p + 1` distinct parameters of a span is zero on that span, and one that is
//! zero on every span is zero. The normal equations are therefore regular (up to their
//! rounding, which the fit checks against its pivot tolerance).
//!
//! Numerics: the parameters and the middles are formed in plain floating point
//! (`a (1 - s) + b s`, `a / 2 + b / 2`: neither overflows on a finite domain), each checked to
//! lie strictly inside its span; the fit is a least-squares solve in plain floating point
//! (not a certificate); the bound is the certificate's, every rounding included.
//!
//! Deviations: none (no upstream counterpart).

use crate::math::det;
use std::f64::consts::PI;

use crate::error::query::QueryFailure;
use crate::error::{Result, SolidError};
use crate::limits;
use crate::math::{Vec3, EFF_ZERO_RAD};
use crate::nurbs::crv_basic::Curve;
use crate::nurbs::crv_deviation::{
    certified_distance_by_span, certified_distance_floor, SpanDistance,
};
use crate::nurbs::crv_fit::end_directions::approx_end_directions;
use crate::nurbs::knots::{KnotVector, Side, MAX_DEGREE};
use crate::nurbs::math::CPoint;

const OP: &str = "nurbs::crv_fit::within::refit_within";

/// A curve refitted to a tolerance ([`refit_within`]).
#[derive(Clone, Debug, PartialEq)]
pub struct WithinFit {
    /// The last fit made.
    pub curve: Curve,
    /// The certified bound of how far `curve` is from the source at every parameter.
    pub bound: f64,
    /// How many fits were made.
    pub fits: usize,
    /// The start's reach, where a start direction was given.
    pub start_reach: Option<f64>,
    /// The end's reach, where an end direction was given.
    pub end_reach: Option<f64>,
    /// The angle, in radians, between the curve's first leg as it is stored (from its first
    /// control point to its second) and the start's direction, where one was given. The leg
    /// is formed along the direction and each coordinate of the second control point rounds
    /// once, so the angle is that rounding's: next to nothing on a leg many roundings long,
    /// and as much as the direction is lost on a leg a few roundings long (a short leg far
    /// from the origin). π for a leg of no length.
    pub start_turn: Option<f64>,
    /// The same for the curve's last leg (from its last control point but one to its last)
    /// and the end's direction.
    pub end_turn: Option<f64>,
}

impl WithinFit {
    /// Whether every end that was given a direction leaves along it (or is reached along
    /// it): its reach positive, and its stored leg within [`EFF_ZERO_RAD`] of the direction.
    /// Two curves held to one direction at a point they share then meet there within twice
    /// that angle.
    #[must_use]
    pub fn ends_held(&self) -> bool {
        let held = |reach: Option<f64>, turn: Option<f64>| match (reach, turn) {
            (None, None) => true,
            (Some(r), Some(t)) => positive(r) && t < EFF_ZERO_RAD,
            _ => false,
        };
        held(self.start_reach, self.start_turn) && held(self.end_reach, self.end_turn)
    }
}

/// `source` refitted as a clamped spline of degree `p` on the same domain, through the
/// source's two end points, leaving the start along `start` and reaching the end along `end`
/// where they are given, its interior knots simple, with the fewest spans the halving search
/// of the module docs finds within `tolerance` of the source at every parameter.
///
/// `source` is a clamped, non-rational 3D B-spline curve on any domain. The result is always
/// the last fit made, with its certified bound (the largest of its spans') and the count of
/// fits made. The caller compares `bound` with its tolerance and asks
/// [`WithinFit::ends_held`]. The bound is within and every reach positive unless the search
/// stopped because the next knots would need more than `most` control points (or more samples
/// than the kernel allocates), a middle had no floating-point room inside its span, or the
/// tolerance is below [`certified_distance_floor`] of the source (one fit is made). An end is
/// not held, with its reach positive, where its leg is too short against the rounding of its
/// end point's coordinates to lie along its direction.
///
/// # Errors
///
/// `InvalidInput` for a tolerance not finite or not positive, a degree of 0 or past
/// [`MAX_DEGREE`], `most` below `p + 1` (or below the four control points the first fit of
/// degree 2 with both directions needs), a direction given on a degree below 2, a direction
/// not finite or of no length, a direction against the source's own tangent at that end (the
/// curve cannot leave or reach the end along it), or a source whose domain is not finite or
/// has no length (or too short to hold the first samples); those of the evaluation, the fit
/// ([`approx_end_directions`]) and the certificate ([`certified_distance_by_span`]: a
/// rational, 2D or unclamped source).
pub fn refit_within(
    source: &Curve,
    p: usize,
    tolerance: f64,
    start: Option<Vec3>,
    end: Option<Vec3>,
    most: usize,
) -> Result<WithinFit> {
    if !positive(tolerance) {
        return Err(SolidError::invalid_input(
            OP,
            "a tolerance not finite and positive",
        ));
    }
    if p == 0 || p > MAX_DEGREE {
        return Err(SolidError::invalid_input(
            OP,
            "a degree of 0 or past the most",
        ));
    }
    if (start.is_some() || end.is_some()) && p < 2 {
        return Err(SolidError::invalid_input(
            OP,
            "a direction given on a degree below 2",
        ));
    }
    if [start, end]
        .into_iter()
        .flatten()
        .any(|d| d.length_and_unit().is_none())
    {
        return Err(SolidError::invalid_input(
            OP,
            "a direction not finite or of no length",
        ));
    }
    let (Some(&lo), Some(&hi)) = (source.knots().first(), source.knots().last()) else {
        return Err(SolidError::invalid_input(OP, "a source without knots"));
    };
    if !(lo.is_finite() && hi.is_finite() && lo < hi) {
        return Err(SolidError::invalid_input(
            OP,
            "a source whose domain is not finite or has no length",
        ));
    }
    // The unit directions (each has one: checked above).
    let unit = |d: Option<Vec3>| d.and_then(Vec3::length_and_unit).map(|(_, t)| t);
    let (start_unit, end_unit) = (unit(start), unit(end));
    // A direction against the source's own tangent at that end cannot be held: the reach
    // would stay negative however short the end span became, and the search would only stop
    // at its limit. Unit against unit: a product of the raw lengths can overflow to
    // infinities of both signs, whose sum is not a number and compares as not against.
    let against = |d: Option<Vec3>, u: f64, side: Side| -> Result<bool> {
        let Some(d) = d else {
            return Ok(false);
        };
        let derivs = source.derivs(u, side, 1)?;
        let Some(tangent) = derivs.get(1) else {
            return Err(SolidError::query(
                OP,
                QueryFailure::Defect {
                    why: "the first derivative was asked for, so the evaluation returns it",
                },
            ));
        };
        Ok(tangent
            .length_and_unit()
            .is_some_and(|(_, t)| t.dot(d) < 0.0))
    };
    if against(start_unit, lo, Side::Right)? {
        return Err(SolidError::invalid_input(
            OP,
            "a start direction against the source's own",
        ));
    }
    if against(end_unit, hi, Side::Left)? {
        return Err(SolidError::invalid_input(
            OP,
            "an end direction against the source's own",
        ));
    }
    // What no span's bound against the source can be below: a tolerance under it is one no
    // refinement reaches, so one fit is made and given back with its bound.
    let floor = certified_distance_floor(source)?;
    // one span of degree 2 has a single inner control point, which cannot lie on both lines
    let both_on_quadratic = p == 2 && start.is_some() && end.is_some();
    let first_spans: usize = if both_on_quadratic { 2 } else { 1 };
    if most < p.saturating_add(first_spans) {
        return Err(SolidError::invalid_input(
            OP,
            "fewer control points allowed than the first fit needs",
        ));
    }
    let too_short = || SolidError::invalid_input(OP, "a source domain too short to sample");
    let mut breaks = if both_on_quadratic {
        let mid = middle(lo, hi).ok_or_else(too_short)?;
        vec![lo, mid, hi]
    } else {
        vec![lo, hi]
    };
    let mut params = samples(&breaks, p).ok_or_else(too_short)?;
    let mut fits = 0_usize;
    // Every round that goes on adds one break and keeps the control points within `most`, so
    // there are at most `most` rounds.
    loop {
        let knots = knots_of(&breaks, p).ok_or_else(|| {
            SolidError::query(
                OP,
                QueryFailure::Defect {
                    why: "the breaks of the search always hold the domain's two ends",
                },
            )
        })?;
        // control points: the spans plus the degree, `breaks.len() - 1 + p`; `n` the last index
        let n = breaks.len().saturating_sub(2).saturating_add(p);
        let data = params
            .iter()
            .map(|&t| source.eval(t, Side::Left))
            .collect::<Result<Vec<Vec3>>>()?;
        let fit = approx_end_directions(
            &data,
            &params,
            &KnotVector::from_slice(&knots)?,
            n,
            p,
            start,
            end,
        )?;
        fits = fits.saturating_add(1);
        let worst = per_fit_span(&breaks, &certified_distance_by_span(source, &fit.curve)?)?;
        let bound = worst.iter().copied().fold(0.0_f64, f64::max);
        let start_short = fit.start_reach.is_some_and(|r| !positive(r));
        let end_short = fit.end_reach.is_some_and(|r| !positive(r));
        // The end legs as the fit stores them, against their directions.
        let cpts = fit.curve.cpts();
        let before_last = cpts.len().checked_sub(2).and_then(|i| cpts.get(i));
        let start_turn = start_unit.map(|t| leg_turn(cpts.first(), cpts.get(1), t));
        let end_turn = end_unit.map(|t| leg_turn(before_last, cpts.last(), t));
        let done = WithinFit {
            curve: fit.curve,
            bound,
            fits,
            start_reach: fit.start_reach,
            end_reach: fit.end_reach,
            start_turn,
            end_turn,
        };
        // Within the tolerance with every reach positive: the search is over. A leg that the
        // rounding of its end point's coordinates has taken off its direction stays as it is
        // (`ends_held` tells): more knots would only shorten it.
        if !start_short && !end_short && worst.iter().all(|&w| w <= tolerance) {
            return Ok(done);
        }
        // Under the floor of the source's own rounding no span's bound comes within the
        // tolerance, whatever is halved.
        if floor > tolerance {
            return Ok(done);
        }
        // The span to halve: the first when the start's reach is not positive, else the last
        // when the end's is not, else the span with the largest bound (the first of equals).
        // The choice does not look at the tolerance, so the knots of a looser tolerance are
        // the first knots a tighter one takes.
        let last = worst.len().saturating_sub(1);
        let mut at = 0_usize;
        if end_short && !start_short {
            at = last;
        } else if !start_short {
            let mut largest = f64::NEG_INFINITY;
            for (j, &d) in worst.iter().enumerate() {
                if d > largest {
                    largest = d;
                    at = j;
                }
            }
        }
        let mut next = Vec::new();
        for (j, w) in breaks.windows(2).enumerate() {
            let &[a, b] = w else {
                return Err(SolidError::query(
                    OP,
                    QueryFailure::Defect {
                        why: "windows of two of the breaks hold two breaks",
                    },
                ));
            };
            next.push(a);
            if j == at {
                let Some(mid) = middle(a, b) else {
                    return Ok(done);
                };
                next.push(mid);
            }
        }
        next.push(hi);
        // control points of the next fit: its spans plus the degree; its samples: one start
        // point and `2 (p + 1) + 1` per span
        let spans = next.len().saturating_sub(1);
        let count = spans.saturating_add(p);
        let per_span = p.saturating_mul(2).saturating_add(3);
        let sampled = spans.saturating_mul(per_span).saturating_add(1);
        if count > most || !limits::fits::<Vec3>(sampled) {
            return Ok(done);
        }
        let Some(u) = samples(&next, p) else {
            return Ok(done);
        };
        breaks = next;
        params = u;
    }
}

/// Whether `x` is finite and positive.
fn positive(x: f64) -> bool {
    x.is_finite() && x > 0.0
}

/// The angle, in radians, between the leg from `from` to `to` (two control points as they are
/// stored) and the unit direction `t`: the arc tangent of the cross product's length over the
/// dot product, exact near 0 where the arc cosine of a dot product loses half its digits. π for
/// a leg of no length or with a coordinate that is not finite, and for a missing point: such a
/// leg is along no direction.
fn leg_turn(from: Option<&CPoint>, to: Option<&CPoint>, t: Vec3) -> f64 {
    let (Some(a), Some(b)) = (from, to) else {
        return PI;
    };
    match Vec3::new(b.x - a.x, b.y - a.y, b.z - a.z).length_and_unit() {
        Some((_, leg)) => det::atan2(leg.cross(t).length(), leg.dot(t)),
        None => PI,
    }
}

/// The middle of `[a, b]`, `None` when it is not strictly inside (no floating-point room).
fn middle(a: f64, b: f64) -> Option<f64> {
    let m = 0.5 * a + 0.5 * b;
    (a < m && m < b).then_some(m)
}

/// The clamped knots of degree `p` on `breaks`: the first and last `p + 1` times each, every
/// interior break once. `None` for fewer than two breaks.
fn knots_of(breaks: &[f64], p: usize) -> Option<Vec<f64>> {
    let (&lo, &hi) = (breaks.first()?, breaks.last()?);
    let inner = breaks.get(1..breaks.len().checked_sub(1)?)?;
    let ends = p.checked_add(1)?;
    let mut knots = Vec::new();
    knots.extend(std::iter::repeat_n(lo, ends));
    knots.extend_from_slice(inner);
    knots.extend(std::iter::repeat_n(hi, ends));
    Some(knots)
}

/// The sample parameters on `breaks` (module docs): the first break, then in every span
/// `2 (p + 1)` parameters at even steps strictly inside it and its right break. `None` when a
/// parameter is not strictly past the one before it and strictly before its span's end (a span
/// too short for its samples in floating point), or for no span.
fn samples(breaks: &[f64], p: usize) -> Option<Vec<f64>> {
    let inside = p.checked_add(1)?.checked_mul(2)?;
    let steps = inside.checked_add(1)? as f64;
    let &first = breaks.first()?;
    if breaks.len() < 2 {
        return None;
    }
    let mut u = vec![first];
    let mut last = first;
    for w in breaks.windows(2) {
        let &[a, b] = w else {
            return None;
        };
        for i in 1..=inside {
            let s = i as f64 / steps;
            let t = a * (1.0 - s) + b * s;
            if !(t > last && t < b) {
                return None;
            }
            u.push(t);
            last = t;
        }
        // `b` is past the last parameter, which is below it
        u.push(b);
        last = b;
    }
    Some(u)
}

/// The largest bound of the common spans `by_span` inside each span of the fit on `breaks`,
/// in order. The common spans are cut at every break of the fit, so each lies in one span of
/// the fit, in the same order.
fn per_fit_span(breaks: &[f64], by_span: &[SpanDistance]) -> Result<Vec<f64>> {
    let defect = || {
        SolidError::query(
            OP,
            QueryFailure::Defect {
                why: "the certificate cuts at every break of the fit, so its spans nest in them",
            },
        )
    };
    let mut rest = by_span.iter().peekable();
    let mut worst = Vec::new();
    for w in breaks.windows(2) {
        let &[a, b] = w else {
            return Err(defect());
        };
        let mut largest: Option<f64> = None;
        while let Some(s) = rest.next_if(|s| s.from >= a && s.to <= b) {
            largest = Some(largest.map_or(s.bound, |m| m.max(s.bound)));
        }
        worst.push(largest.ok_or_else(defect)?);
    }
    if rest.next().is_some() {
        return Err(defect());
    }
    Ok(worst)
}

#[cfg(test)]
#[path = "within_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
