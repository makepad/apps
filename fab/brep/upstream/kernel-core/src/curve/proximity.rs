//! (not upstream) Whether one curve stays within a distance of another over an interval of
//! each, certified: an enclosure of the two curves as defined, rounding included, never
//! samples.
//!
//! Upstream: none. `SmTools::FindCoincidentEdge` ([`crate::geom::tools::find_coincident_edge`])
//! samples the distance at 30 points; a decision that two curves are one edge needs every
//! point of each within the tolerance of the other (docs/booleans.md, "One edge or two").
//!
//! | Rust                       | Kind                                                    |
//! |----------------------------|---------------------------------------------------------|
//! | [`Curve::proved_near`]     | a line, a B-spline, and a conic by its rational B-spline |
//! | [`Curve::proved_together`] | both ways                                               |
//! | [`Curve::proved_overlap`]  | where two curves run together, the run proved both ways |
//!
//! **A tube.** A piece of a curve is enclosed by its chord and a radius `rho`: every point
//! of the piece lies within `rho` of the chord's segment. A line's piece is its segment,
//! `rho` the rounding of its ends ([`Line::segment_over`](crate::curve::line::Line::segment_over)).
//! A B-spline's piece within a knot span lies in the convex hull of its Bezier control
//! points (positive weights; Piegl and Tiller, *The NURBS Book*, 2nd ed., §4.4), read off
//! the span by blossoming on the piece's own interval with a derived rounding bound
//! ([`Span::hull`]); the distance to a segment is convex, so `rho` is the largest distance
//! of a control point from the chord, plus the points' rounding. A piece over several knot
//! spans takes the points of each span's part against the one chord between its ends.
//!
//! At a full-multiplicity interior knot, the one-sided endpoints must coincide for a
//! piece touching the knot to receive a tube.
//!
//! The converse holds too: the piece is a continuous path between the chord's ends (to
//! their rounding `e`) within `rho` of the chord, so its projection onto the chord's line
//! covers the chord but for `e` at each end, and the point of the piece above a point of
//! the chord is within `rho` of it. Every point of the chord is within `rho` of the piece,
//! `rho` taken at least `2e`.
//!
//! **The bound.** For a piece of `A` with tube `(S_A, rho_A)` and a piece of `B` with tube
//! `(S_B, rho_B)`: a point of the piece of `A` is within `rho_A` of `S_A`; a point of `S_A`
//! is no farther from `S_B` than the farther of its two ends (convexity again); a point of
//! `S_B` is within `rho_B` of the piece of `B`. So the piece of `A` lies within
//! `rho_A + max(d(a_0, S_B), d(a_1, S_B)) + rho_B` of `B`, each distance an upper bound
//! (the foot's parameter is clamped to the segment, so its rounding only moves the foot
//! along the segment; the difference and the norm round by `gamma_4`).
//!
//! **The search.** `A`'s interval is cut at its knots, and each piece is tried against the
//! piece of `B` between the feet of its two ends (`B`'s own point drop: only a guess of
//! where to look, any piece of `B` inside its interval gives a true bound). A piece whose
//! bound exceeds the radius is halved, at most [`DEPTH`] times and [`MAX_PIECES`] pieces
//! in all; past that nothing is proved. A tube's radius falls with the square of its
//! length (the sagitta), so pieces whose curves run `d` apart are proved within any radius
//! above `d` once they are about `sqrt(8 R (radius - d))` long, `R` their radius of
//! curvature.
//!
//! **A seam.** A closed curve's two ends are one point, its seam, and a point about the seam
//! drops on either end of its interval. Where the other curve is closed within the radius
//! (its ends within the radius of each other), the piece of it between two feet may run
//! either way round: between the feet, or from the higher foot to the interval's end and
//! from its start to the lower one. Each of those parts is a piece of the other curve, so
//! each gives a true bound and the least is kept. This curve is cut where the other's seam
//! drops on it, so that no piece of it runs past the other's seam and the pieces on either
//! side are each faced by one of those parts (#18163).
//!
//! **The run.** Two curves that run together over part of each (two sheets' edges along one
//! seam, one shorter or shifted along the other) meet over a run whose ends are ends of the
//! curves: at each end of the run, one curve ends on the other. [`Curve::proved_overlap`] drops
//! each curve's two ends on the other; the ends that land within the radius bound the run
//! (on this curve, the first and last of them by its parameter), and the run is then proved by
//! [`Curve::proved_together`] over its two intervals. The drops only find where to look: a run
//! is reported only as proved, or as found and not proved.
//!
//! **A loop.** Where the first and last of those ends lie within the radius of each other, the
//! run's two ends are one point. Between them this curve either stays at that point (the
//! curves touch) or goes round a loop back to it: the whole of a closed curve, whose two ends
//! are its seam (#18163). Its parameters alone cannot tell which: two closed curves that touch
//! where both their seams are have both of each curve's ends at the point of contact, as two
//! coincident ones do. The middle of the run's interval tells: a loop leaves the ball of the
//! radius about its ends there, and runs along the other curve only if the middle lies within
//! the radius of it. The run then spans the ends' parameters on each curve (on a closed curve
//! the seam's foot may fall at either end of its interval, so the first and last ends by this
//! curve's parameter need not hold the other's), and the other runs the loop's way where their
//! tangents at the middle and its foot agree.
//!
//! Deviations: not a port. Curves of other kinds (offset, composite, iso, projected and
//! curve-on-surface curves, a Hermite curve, a conic without its B-spline) have no hull
//! here, and nothing is proved for them. No recursion: the pieces wait on a stack bounded
//! by [`MAX_PIECES`].

use crate::curve::curve::{Curve, CurveKind};
use crate::curve::length_bound::Span;
use crate::error::Result;
use crate::geom::certified::{next_down, next_up};
use crate::geom::context::ProofWork;
use crate::geom::extent1d::Extent1d;
use crate::geom::extent3d::Extent3d;
use crate::geom::global_solver::SolverOperation;
use crate::geom::vector3d::Vec3;
use crate::kernel::Kernel;
use crate::math::det;
use crate::math::EFF_ZERO;
use crate::nurbs::b_spline_curve::BSplineCurve;
use crate::nurbs::math::gamma;
use std::cell::OnceCell;

const OP: &str = "curve::proximity::proved_near";
const OP_DISJOINT: &str = "curve::proximity::proved_disjoint";

/// How many times a piece is halved at most.
pub const DEPTH: usize = 32;

/// How many windows, each four times the last, [`Curve::crossing_reach`] tries.
pub const CROSSING_WINDOWS: usize = 8;

/// How many 1.5x steps [`Curve::crossing_reach`] tries on each one-sided exit search.
const EXIT_WIDTH_STEPS: usize = 24;

/// How many bisections [`Curve::crossing_reach`] runs when bracketing a parallel turn.
const EXIT_BISECT_STEPS: usize = 8;

/// Maximum tube-subdivision depth for [`point_past_curve`].
const EXIT_SUBDIV_DEPTH: usize = 6;

/// Maximum tube evaluations per [`point_past_curve`] check.
const EXIT_MAX_PIECES: usize = 64;

/// The most pieces tried for one bound.
pub const MAX_PIECES: usize = 4096;

/// A piece of a curve enclosed by a segment: the piece lies within `rho` of the segment
/// from `a` to `b`, and the segment within `rho` of the piece (module docs).
#[derive(Clone, Copy, Debug)]
struct Tube {
    a: Vec3,
    b: Vec3,
    rho: f64,
}

/// The form a curve is enclosed by.
enum Form<'c> {
    Line(&'c crate::curve::line::Line),
    /// The B-spline, and whether its knots can be searched ([`searchable_knots`]), found by
    /// the first piece that asks.
    Spline(&'c BSplineCurve, OnceCell<bool>),
}

/// The knots of `c` where they are the ones its spans are read with
/// ([`raw_knots_exact`](crate::curve::length_bound::raw_knots_exact)) and do not decrease, so
/// that the span of a piece is found by bisection; `None` otherwise. Whether they are is a
/// pass over all of them, kept in `seen`: a proof asks for thousands of pieces of one curve,
/// and a pass for each made it cost the pieces times the knots (#27212).
fn searchable_knots<'c>(c: &'c BSplineCurve, seen: &OnceCell<bool>) -> Option<&'c [f64]> {
    let nurb = c.nurb_ref().ok()?;
    let knots = nurb.knot_vector().ok()?.knots();
    seen.get_or_init(|| {
        crate::curve::length_bound::raw_knots_exact(knots) && nurb.knots_are_nondecreasing()
    })
    .then_some(knots)
}

/// The enclosing form of `curve`: `None` for a kind without one (module docs).
fn form(curve: &Curve) -> Option<Form<'_>> {
    let spline = match curve.kind() {
        CurveKind::Line(l) => return Some(Form::Line(l)),
        CurveKind::BSpline(c) => c,
        CurveKind::Ellipse(c) => c.base(),
        CurveKind::Hyperbola(c) => c.base(),
        CurveKind::Parabola(c) => c.base(),
        _ => return None,
    };
    spline
        .nurb
        .is_some()
        .then(|| Form::Spline(spline, OnceCell::new()))
}

/// A whole native piece's convex hull, including each coordinate's outward
/// rounding allowance. No sampled or approximation box participates in separation.
fn native_piece_box(curve: &Curve, domain: &Extent1d) -> Option<Extent3d> {
    let points = curve.piece_hull_points(domain)?;
    let mut bounds = Extent3d::new();
    for (p, error) in points {
        if !(p.x.is_finite()
            && p.y.is_finite()
            && p.z.is_finite()
            && error.is_finite()
            && error >= 0.0)
        {
            return None;
        }
        bounds.add_point(Vec3::new(
            next_down(p.x - error),
            next_down(p.y - error),
            next_down(p.z - error),
        ));
        bounds.add_point(Vec3::new(
            next_up(p.x + error),
            next_up(p.y + error),
            next_up(p.z + error),
        ));
    }
    bounds.is_defined().then_some(bounds)
}

/// A failed evaluation proves nothing (`None`); a cancellation and an unported callee are
/// passed on.
fn soft<T>(r: Result<T>) -> Result<Option<T>> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.is_unported_or_cancelled() => Err(e),
        Err(_) => Ok(None),
    }
}

/// The foot of `p` on `curve` over `interval`: its parameter, clamped to the interval, and the
/// drop's distance. Where to look, never part of a proof (the drop snaps a foot to an end of
/// the interval only within the scaled zero). `None` where the drop finds none.
pub(crate) fn foot_on(
    k: &Kernel,
    curve: &Curve,
    interval: &Extent1d,
    p: Vec3,
) -> Result<Option<(f64, f64)>> {
    let zero = EFF_ZERO * (1.0 + p.x.abs().max(p.y.abs()).max(p.z.abs()));
    let dropped =
        soft(curve.drop_point(k, interval, p, None, zero, None, SolverOperation::Minimize))?;
    Ok(dropped
        .filter(|d| d.success && d.parameter.is_finite())
        .map(|d| {
            (
                d.parameter.max(interval.min()).min(interval.max()),
                d.distance,
            )
        }))
}

/// Where two curves run together ([`Curve::proved_overlap`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Overlap {
    /// No run: fewer than two ends of the curves lie within the radius of the other, or the
    /// ends that do are within the radius of each other and the curves touch at a point there
    /// or meet only there (module docs, "A loop").
    Apart,
    /// The curves run together over the run, proved: every point of each part within the
    /// radius of the other part.
    Proved(Run),
    /// The run's ends were found within the radius, but the run is not proved: the curves may
    /// part between its ends, be of a kind without a hull, or be closer than the pieces tried
    /// could show.
    Unproved(Run),
}

/// The run of two curves ([`Overlap`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Run {
    /// The run's part of this curve's interval, then of the other's.
    pub intervals: [Extent1d; 2],
    /// The same as fractions of the intervals given (0 at the start, 1 at the end), this
    /// curve's, then the other's, each `[low, high]`.
    pub fractions: [[f64; 2]; 2],
    /// Whether the other curve runs along the run in this curve's sense.
    pub same_sense: bool,
}

/// An upper bound of the distance from `p` to the segment from `a` to `b` (module docs).
fn segment_distance(p: Vec3, a: Vec3, b: Vec3) -> f64 {
    let along = b - a;
    let w = p - a;
    let len2 = along.dot(along);
    let t = if len2 > 0.0 {
        (w.dot(along) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    ((w - along * t).length() + gamma(4) * (w.length() + along.length())) * (1.0 + gamma(2))
}

fn charged_order(values: &mut [f64], mut spend: impl FnMut(usize) -> bool) -> Option<()> {
    fn exchange(
        values: &mut [f64],
        a: usize,
        b: usize,
        spend: &mut impl FnMut(usize) -> bool,
    ) -> Option<()> {
        if !spend(4) {
            return None;
        }
        let first = *values.get(a)?;
        let second = *values.get(b)?;
        *values.get_mut(a)? = second;
        *values.get_mut(b)? = first;
        Some(())
    }
    fn sift(
        values: &mut [f64],
        mut root: usize,
        end: usize,
        spend: &mut impl FnMut(usize) -> bool,
    ) -> Option<()> {
        if !spend(1) {
            return None;
        }
        loop {
            let left = root.checked_mul(2)?.checked_add(1)?;
            if left >= end {
                return Some(());
            }
            let right = left.checked_add(1)?;
            let mut greatest = left;
            if right < end {
                if !spend(1) {
                    return None;
                }
                if values.get(left)?.total_cmp(values.get(right)?).is_lt() {
                    greatest = right;
                }
            }
            if !spend(1) {
                return None;
            }
            if !values.get(root)?.total_cmp(values.get(greatest)?).is_lt() {
                return Some(());
            }
            exchange(values, root, greatest, spend)?;
            root = greatest;
        }
    }
    let n = values.len();
    for root in (0..n / 2).rev() {
        sift(values, root, n, &mut spend)?;
    }
    for end in (1..n).rev() {
        exchange(values, 0, end, &mut spend)?;
        sift(values, 0, end, &mut spend)?;
    }
    Some(())
}

// Checked accounting for the same native span/hull helpers, not a new hull.
fn proof_spline_counts(c: &BSplineCurve) -> Option<(u64, u64, u64)> {
    let nurb = c.nurb.as_ref()?;
    let k = u64::try_from(nurb.knots().len()).ok()?;
    let p = u64::try_from(nurb.degree()).ok()?;
    (p < 32).then_some((k, p, p.checked_add(1)?))
}

fn charge_optional(work: Option<&ProofWork>, cost: Option<u64>) -> Result<()> {
    if let Some(work) = work {
        if !work.charge(cost) {
            return Err(work.stopped(OP));
        }
    }
    Ok(())
}

fn charge_span_hull(c: &BSplineCurve, work: Option<&ProofWork>) -> Result<()> {
    let Some(work) = work else {
        return Ok(());
    };
    let cost = (|| {
        let (k, p, q) = proof_spline_counts(c)?;
        let growth = k.checked_mul(2)?.checked_add(8)?;
        // Two unique-knot/multiplicity vectors plus expanded knots and H points.
        let span_storage = growth
            .checked_mul(48)?
            .checked_add(k.checked_mul(8)?)?
            .checked_add(q.checked_mul(32)?)?
            .checked_add(p.checked_mul(16)?)?
            .checked_add(120)?;
        let span_events = k
            .checked_mul(3)?
            .checked_add(q.checked_mul(4)?)?
            .checked_add(p.checked_mul(2)?)?
            .checked_add(1)?;
        let t = p.checked_mul(q)?.checked_div(2)?;
        let hull_events = q
            .checked_mul(p.checked_add(q)?.checked_add(t)?)?
            .checked_add(q.checked_mul(4)?)?;
        let hull_storage = q.checked_mul(56)?.checked_add(48)?.checked_add(
            q.checked_mul(
                p.checked_mul(8)?
                    .checked_add(q.checked_mul(32)?)?
                    .checked_add(48)?,
            )?,
        )?;
        span_storage
            .checked_add(span_events)?
            .checked_add(hull_events)?
            .checked_add(hull_storage)
    })();
    charge_optional(Some(work), cost)
}

/// `a`, and the unique knots of `c` strictly inside `(a, b)`, and `b`.
fn spline_breaks(c: &BSplineCurve, a: f64, b: f64) -> Result<Vec<f64>> {
    spline_breaks_observed(c, a, b, None)
}

fn spline_breaks_observed(
    c: &BSplineCurve,
    a: f64,
    b: f64,
    work: Option<&ProofWork>,
) -> Result<Vec<f64>> {
    if let Some(work) = work {
        let cost = proof_spline_counts(c).and_then(|(k, _, _)| {
            let growth = k.checked_mul(2)?.checked_add(8)?;
            growth
                .checked_mul(48)?
                .checked_add(48)?
                .checked_add(k.checked_mul(2)?)
        });
        charge_optional(Some(work), cost)?;
    }
    let nurb = c.nurb_ref()?;
    let knt = nurb.knot_vector()?;
    let raw = knt.knots();
    let mut logical = 0;
    let mut out = if work.is_some() {
        let mut values = Vec::new();
        crate::curve::curve::p2::proof_vec_capacity(work, &mut values, &mut logical, 1, 8, OP)?;
        values.push(a);
        values
    } else {
        vec![a]
    };
    if crate::curve::length_bound::raw_knots_exact(raw) {
        let mut prev: Option<f64> = None;
        for &t in raw {
            if prev == Some(t) {
                continue;
            }
            prev = Some(t);
            if t > a && t < b {
                if work.is_some() {
                    crate::curve::curve::p2::proof_vec_capacity(
                        work,
                        &mut out,
                        &mut logical,
                        1,
                        8,
                        OP,
                    )?;
                }
                out.push(t);
            }
        }
    } else {
        let (unique, _) = c.knots(None)?;
        // Iterator order and cut values remain the existing ones.
        let inside = unique.into_iter().filter(|&t| t > a && t < b);
        if work.is_some() {
            for t in inside {
                crate::curve::curve::p2::proof_vec_capacity(
                    work,
                    &mut out,
                    &mut logical,
                    1,
                    8,
                    OP,
                )?;
                out.push(t);
            }
        } else {
            out.extend(inside);
        }
    }
    crate::curve::curve::p2::proof_vec_capacity(work, &mut out, &mut logical, 1, 8, OP)?;
    out.push(b);
    Ok(out)
}

/// The chord-to-curve part of the tube proof requires a connected spline piece.
/// At a knot of multiplicity degree + 1, the two one-sided limits are separate control
/// points. Equal homogeneous points prove the limits agree; otherwise decline the tube.
/// Check the closed interval so that a trim endpoint cannot silently use the other limit.
fn spline_piece_connected(c: &BSplineCurve, a: f64, b: f64) -> Result<bool> {
    let nurb = c.nurb_ref()?;
    let knots = nurb.knots();
    let Some((&first, &last)) = knots.first().zip(knots.last()) else {
        return Ok(false);
    };
    // Use the actual knots. Grouping nearby values by a tolerance can hide a break.
    let mut start = knots.partition_point(|&t| t < a || t == first);
    let end = knots.partition_point(|&t| t <= b && t < last);
    let Some(inside) = knots.get(start..end) else {
        return Ok(false);
    };
    for run in inside.chunk_by(|x, y| x == y) {
        if run.len() > nurb.degree() {
            let endpoints = start
                .checked_sub(1)
                .and_then(|i| nurb.cpts().get(i))
                .zip(nurb.cpts().get(start));
            if run.len() - 1 != nurb.degree() || !endpoints.is_some_and(|(p, q)| p == q) {
                return Ok(false);
            }
        }
        start += run.len();
    }
    Ok(true)
}

/// Builds a [`Tube`] from its hull control points and rounding bound.
fn tube_from_hull(pts: &[Vec3], rounding: f64) -> Option<Tube> {
    let (Some(&first), Some(&last)) = (pts.first(), pts.last()) else {
        return None;
    };
    let reach = pts
        .iter()
        .fold(0.0_f64, |m, &p| m.max(segment_distance(p, first, last)));
    let rho = reach + 2.0 * 3.0_f64.sqrt() * rounding;
    rho.is_finite().then_some(Tube {
        a: first,
        b: last,
        rho,
    })
}

/// Converts a [`Tube`] into its enclosing ball `(centre, radius)` (bit-identical to
/// [`Curve::piece_ball`]).
fn ball_from_tube(tube: Tube) -> Option<(Vec3, f64)> {
    let centre = (tube.a + tube.b) * 0.5;
    let half = 0.5 * (tube.b - tube.a).length();
    let size = tube.a.length() + tube.b.length();
    let radius = (half + tube.rho + gamma(4) * size) * (1.0 + gamma(4));
    radius.is_finite().then_some((centre, radius))
}

impl Form<'_> {
    /// The parameters to cut `[a, b]` at so that each piece lies in one knot span.
    fn breaks(&self, a: f64, b: f64) -> Result<Vec<f64>> {
        self.breaks_observed(a, b, None)
    }

    fn breaks_observed(&self, a: f64, b: f64, work: Option<&ProofWork>) -> Result<Vec<f64>> {
        match self {
            Form::Line(_) => {
                charge_optional(work, Some(42))?;
                Ok(vec![a, b])
            }
            Form::Spline(c, _) => spline_breaks_observed(c, a, b, work),
        }
    }

    /// The tube of the piece over `[a, b]` (`a <= b`); `None` where it has no certified
    /// hull (a weight not positive, a number not finite, a malformed B-spline).
    fn tube(&self, a: f64, b: f64) -> Result<Option<Tube>> {
        self.tube_observed(a, b, None)
    }

    fn tube_observed(&self, a: f64, b: f64, work: Option<&ProofWork>) -> Result<Option<Tube>> {
        charge_optional(work, Some(1))?;
        let sqrt3 = 3.0_f64.sqrt();
        match self {
            Form::Line(l) => {
                let Some([(p, ep), (q, eq)]) = l.segment_over(&Extent1d::from_min_max(a, b)) else {
                    return Ok(None);
                };
                Ok(Some(Tube {
                    a: p,
                    b: q,
                    rho: 2.0 * sqrt3 * ep.max(eq),
                }))
            }
            Form::Spline(c, seen) => {
                if work.is_none() && a < b {
                    if let Some(knots) = searchable_knots(c, seen) {
                        // the first knot past `a`: none lies inside the piece
                        let next = knots.get(knots.partition_point(|&t| t <= a));
                        if !next.is_some_and(|&t| t < b) {
                            if !spline_piece_connected(c, a, b)? {
                                return Ok(None);
                            }
                            let mid = 0.5 * (a + b);
                            let Some(span) = soft(Span::of_searchable(c, knots, mid))? else {
                                return Ok(None);
                            };
                            return Ok(span.hull_with(a, b, tube_from_hull).flatten());
                        }
                    }
                }
                if let Some(work) = work {
                    let cost = proof_spline_counts(c)
                        .and_then(|(k, _, _)| k.checked_mul(4)?.checked_add(1));
                    charge_optional(Some(work), cost)?;
                }
                if !spline_piece_connected(c, a, b)? {
                    return Ok(None);
                }
                let cuts = spline_breaks_observed(c, a, b, work)?;
                let mut points: Vec<Vec3> = Vec::new();
                let mut logical_points = 0;
                let mut rounding = 0.0_f64;
                for w in cuts.windows(2) {
                    let [x, y] = *w else { continue };
                    charge_optional(work, Some(1))?;
                    let hull = if y > x {
                        charge_span_hull(c, work)?;
                        soft(Span::of(c, 0.5 * (x + y)))?.and_then(|span| span.hull(x, y))
                    } else {
                        // a piece of no length: its point as evaluated
                        if let Some(work) = work {
                            charge_optional(Some(work), c.proof_native_point_work(work))?;
                        }
                        charge_optional(work, Some(48))?;
                        let p = c.evaluate_point(x)?;
                        let size = p.x.abs().max(p.y.abs()).max(p.z.abs());
                        let e = gamma(16 * (c.degree()? + 2)) * (1.0 + size);
                        Some((vec![p], e))
                    };
                    let Some((pts, e)) = hull else {
                        return Ok(None);
                    };
                    crate::curve::curve::p2::proof_vec_capacity(
                        work,
                        &mut points,
                        &mut logical_points,
                        pts.len(),
                        24,
                        OP,
                    )?;
                    points.extend(pts);
                    rounding = rounding.max(e);
                }
                if points.is_empty() {
                    return Ok(None);
                }
                charge_optional(work, u64::try_from(points.len()).ok())?;
                Ok(tube_from_hull(&points, rounding))
            }
        }
    }
}

/// Compact per-span load state for [`PieceBallPrep`]; loaded [`Span`] evaluators live in a
/// separate pool so unloaded spans do not reserve inline evaluator arrays.
#[derive(Clone, Copy)]
enum SpanState {
    Unloaded,
    Invalid,
    Ready(usize),
}

enum PieceBallPrepInner<'c> {
    Line {
        line: &'c crate::curve::line::Line,
        bounds: Option<(f64, f64)>,
    },
    Spline {
        curve: &'c BSplineCurve,
        intervals: Vec<(f64, f64)>,
        states: Vec<SpanState>,
        loaded: Vec<Span>,
    },
}

/// Pre-hoisted per-knot-span evaluator for repeated [`Curve::piece_ball`] queries over
/// sub-intervals of a single curve (such as `surface::normal_cone::least_crossing_sine`).
///
/// Builds each knot span's [`Span`] and runs [`spline_piece_connected`] lazily at most once
/// per span instead of re-extracting knots and control points on every bisected sub-piece,
/// while returning bit-for-bit identical `(centre, radius)` balls to [`Curve::piece_ball`].
pub(crate) struct PieceBallPrep<'c>(PieceBallPrepInner<'c>);

impl<'c> PieceBallPrep<'c> {
    /// Prepares `curve` over `[a, b]`, returning `None` wherever [`Curve::hull_breaks`] would.
    ///
    /// # Errors
    ///
    /// The kernel's cancellation.
    pub(crate) fn of(curve: &'c Curve, a: f64, b: f64) -> Result<Option<Self>> {
        if !(a.is_finite() && b.is_finite() && a <= b) {
            return Ok(None);
        }
        let Some(f) = form(curve) else {
            return Ok(None);
        };
        match f {
            Form::Line(line) => Ok(Some(Self(PieceBallPrepInner::Line {
                line,
                bounds: (a < b).then_some((a, b)),
            }))),
            Form::Spline(c, _) => {
                let Some(cuts) = soft(spline_breaks_observed(c, a, b, None))? else {
                    return Ok(None);
                };
                let mut intervals = Vec::new();
                let mut states = Vec::new();
                for w in cuts.windows(2) {
                    if let [x, y] = *w {
                        if x < y {
                            intervals.push((x, y));
                            states.push(SpanState::Unloaded);
                        }
                    }
                }
                Ok(Some(Self(PieceBallPrepInner::Spline {
                    curve: c,
                    intervals,
                    states,
                    loaded: Vec::new(),
                })))
            }
        }
    }

    /// Initial non-empty knot-span pieces `(x, y, span_idx)` in the exact order of
    /// [`Curve::hull_breaks`].
    pub(crate) fn initial_pieces(&self) -> Vec<(f64, f64, usize)> {
        match &self.0 {
            PieceBallPrepInner::Line { bounds, .. } => {
                bounds.iter().map(|&(x, y)| (x, y, 0)).collect()
            }
            PieceBallPrepInner::Spline { intervals, .. } => intervals
                .iter()
                .enumerate()
                .map(|(i, &(x, y))| (x, y, i))
                .collect(),
        }
    }

    /// Evaluates [`Curve::piece_ball`] on `[x, y]` within knot span `span_idx` (zero heap
    /// allocations for `p <= 7` once the span is loaded).
    ///
    /// # Errors
    ///
    /// The kernel's cancellation.
    pub(crate) fn piece_ball(
        &mut self,
        span_idx: usize,
        x: f64,
        y: f64,
    ) -> Result<Option<(Vec3, f64)>> {
        if !(x.is_finite() && y.is_finite() && x <= y) {
            return Ok(None);
        }
        match &mut self.0 {
            PieceBallPrepInner::Line { line, .. } => {
                let Some(tube) = soft(Form::Line(line).tube(x, y))?.flatten() else {
                    return Ok(None);
                };
                Ok(ball_from_tube(tube))
            }
            PieceBallPrepInner::Spline {
                curve,
                intervals,
                states,
                loaded,
            } => {
                if x >= y {
                    let Some(tube) =
                        soft(Form::Spline(curve, OnceCell::new()).tube(x, y))?.flatten()
                    else {
                        return Ok(None);
                    };
                    return Ok(ball_from_tube(tube));
                }
                let Some(&(span_a, span_b)) = intervals.get(span_idx) else {
                    return Ok(None);
                };
                let Some(state) = states.get_mut(span_idx) else {
                    return Ok(None);
                };
                let loaded_idx = match *state {
                    SpanState::Unloaded => {
                        if !spline_piece_connected(curve, span_a, span_b)? {
                            *state = SpanState::Invalid;
                            return Ok(None);
                        }
                        if let Some(span) = soft(Span::of(curve, 0.5 * (span_a + span_b)))? {
                            let idx = loaded.len();
                            loaded.push(span);
                            *state = SpanState::Ready(idx);
                            idx
                        } else {
                            *state = SpanState::Invalid;
                            return Ok(None);
                        }
                    }
                    SpanState::Invalid => return Ok(None),
                    SpanState::Ready(idx) => idx,
                };
                let Some(span) = loaded.get(loaded_idx) else {
                    return Ok(None);
                };
                Ok(span
                    .hull_with(x, y, tube_from_hull)
                    .flatten()
                    .and_then(ball_from_tube))
            }
        }
    }
}

/// A cone that holds every tangent direction of a curve piece, and the piece's two ends.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TangentCone {
    /// The cone's unit axis (the direction of the piece's chord).
    pub(crate) axis: Vec3,
    /// Its half angle in radians, rounding included.
    pub(crate) half_angle: f64,
    /// The piece's ends, each within `rounding` of the exact one.
    pub(crate) ends: [Vec3; 2],
    /// The rounding bound of the ends (a length).
    pub(crate) rounding: f64,
}

/// The angle between `a` and `b`, by `atan2` of the cross and the dot products.
fn angle(a: Vec3, b: Vec3) -> f64 {
    det::atan2(a.cross(b).length(), a.dot(b))
}

/// A cone of the directions in which a curve's points beside one of them are seen from it
/// ([`Curve::chord_cone`]).
#[derive(Debug, Clone, Copy)]
struct ChordCone {
    axis: Vec3,
    /// In radians, rounding included.
    half_angle: f64,
    /// The curve's point the directions are taken from.
    start: Vec3,
    /// The curve's point at the window's other end.
    end: Vec3,
    /// How far the points' rounding may move them.
    rounding: f64,
}

/// A Bezier piece of a curve: its control points and the rounding of their coordinates.
type Piece = (Vec<Vec3>, f64);

/// The control points of `form` over `[a, b]` (`a < b`), one hull for each piece within a knot
/// span, in the curve's order, each with the rounding of its points' coordinates. `None` where a
/// piece has no hull.
///
/// # Errors
///
/// The kernel's cancellation.
fn control_pieces(form: &Form<'_>, a: f64, b: f64) -> Result<Option<Vec<Piece>>> {
    let mut pieces: Vec<Piece> = Vec::new();
    match form {
        Form::Line(l) => {
            let Some([(p, ep), (q, eq)]) = l.segment_over(&Extent1d::from_min_max(a, b)) else {
                return Ok(None);
            };
            pieces.push((vec![p, q], ep.max(eq)));
        }
        Form::Spline(c, _) => {
            let Some(cuts) = soft(spline_breaks(c, a, b))? else {
                return Ok(None);
            };
            for w in cuts.windows(2) {
                let [x, y] = *w else { continue };
                if y <= x {
                    continue;
                }
                let Some(hull) = soft(Span::of(c, 0.5 * (x + y)))?.and_then(|span| span.hull(x, y))
                else {
                    return Ok(None);
                };
                pieces.push(hull);
            }
        }
    }
    Ok(Some(pieces))
}

impl Curve {
    /// Proves that two native curves have no common point. Each parameter rectangle
    /// is discarded only when outward native hull boxes separate it on a coordinate axis.
    /// Subdivision changes the enclosure, never a geometric tolerance. Unsupported
    /// definitions or exhausted work leave separation unproved.
    ///
    /// # Errors
    /// The kernel's cancellation.
    pub(crate) fn proved_disjoint(
        &self,
        k: &Kernel,
        interval: Extent1d,
        other: &Self,
        other_interval: Extent1d,
    ) -> Result<bool> {
        self.proved_apart(k, interval, other, other_interval, 0.0)
    }

    /// Not upstream (#27249): proves that no point of this curve over `interval` lies within
    /// `gap` of a point of `other` over `other_interval`, as [`Curve::proved_disjoint`]
    /// proves them disjoint (`gap` 0): a parameter rectangle is discarded only when the
    /// outward native hull boxes of its two pieces are farther apart than `gap` on a
    /// coordinate axis, the sum each side is compared with rounded up. A `gap` that is not
    /// finite and non-negative proves nothing.
    ///
    /// # Errors
    /// The kernel's cancellation.
    pub fn proved_apart(
        &self,
        k: &Kernel,
        interval: Extent1d,
        other: &Self,
        other_interval: Extent1d,
        gap: f64,
    ) -> Result<bool> {
        if !(gap.is_finite() && gap >= 0.0) {
            return Ok(false);
        }
        // `side + gap` rounded up: the boxes are apart only past it
        let past = |side: f64| {
            let sum = side + gap;
            if gap > 0.0 {
                next_up(sum)
            } else {
                sum
            }
        };
        for (curve, domain) in [(self, interval), (other, other_interval)] {
            let natural = curve.natural_interval();
            if !(domain.min().is_finite()
                && domain.max().is_finite()
                && natural.min() <= domain.min()
                && domain.min() < domain.max()
                && domain.max() <= natural.max())
            {
                return Ok(false);
            }
        }
        let mut work = vec![(interval, other_interval, 0_usize)];
        let mut visits = 0;
        while let Some((a, b, depth)) = work.pop() {
            k.check_cancelled(OP_DISJOINT)?;
            visits += 1;
            if visits > MAX_PIECES {
                return Ok(false);
            }
            let (Some(x), Some(y)) = (native_piece_box(self, &a), native_piece_box(other, &b))
            else {
                return Ok(false);
            };
            let (lo, hi, other_lo, other_hi) = (x.min(), x.max(), y.min(), y.max());
            if past(hi.x) < other_lo.x
                || past(other_hi.x) < lo.x
                || past(hi.y) < other_lo.y
                || past(other_hi.y) < lo.y
                || past(hi.z) < other_lo.z
                || past(other_hi.z) < lo.z
            {
                continue;
            }
            // Twice the one-parameter depth allows alternating splits of both curves.
            if depth >= 2 * DEPTH {
                return Ok(false);
            }
            let split_first = x.size().length_squared() >= y.size().length_squared();
            let domain = if split_first { a } else { b };
            let mid = domain.mid();
            if !(domain.min() < mid && mid < domain.max()) {
                return Ok(false);
            }
            for piece in [
                Extent1d::from_min_max(domain.min(), mid),
                Extent1d::from_min_max(mid, domain.max()),
            ] {
                work.push(if split_first {
                    (piece, b, depth + 1)
                } else {
                    (a, piece, depth + 1)
                });
            }
        }
        Ok(true)
    }

    /// A cone holding every tangent direction of this curve over `[a, b]` (`a < b`), from
    /// its control points: a line's direction; for a B-spline (and a conic by its rational
    /// B-spline) the tangent of a Bezier piece with positive weights is a combination with
    /// non-negative coefficients of the differences `P_j - P_i`, `i < j`, of its control
    /// points (Floater, "Derivatives of rational Bezier curves", CAGD 9, 1992), so the cone
    /// about the chord that holds those differences, each widened by the `asin` of its
    /// points' rounding over its length, holds the tangent. `None` for a kind without a
    /// hull, a piece of no length, a difference no longer than its rounding (its direction
    /// is not known), or a cone of a quarter turn or more.
    ///
    /// # Errors
    ///
    /// The kernel's cancellation.
    pub(crate) fn tangent_cone(&self, a: f64, b: f64) -> Result<Option<TangentCone>> {
        if !(a.is_finite() && b.is_finite() && a < b) {
            return Ok(None);
        }
        let Some(form) = form(self) else {
            return Ok(None);
        };
        let Some(pieces) = control_pieces(&form, a, b)? else {
            return Ok(None);
        };
        let (Some(first), Some(last)) = (
            pieces.first().and_then(|(p, _)| p.first().copied()),
            pieces.last().and_then(|(p, _)| p.last().copied()),
        ) else {
            return Ok(None);
        };
        let rounding = pieces.iter().fold(0.0_f64, |m, (_, e)| m.max(*e)) * 3.0_f64.sqrt();
        let chord = last - first;
        let length = chord.length();
        if length.is_nan() || length <= 2.0 * rounding {
            return Ok(None);
        }
        let axis = chord / length;
        // the chord's own direction to its rounding
        let mut half_angle = det::asin((2.0 * rounding / length).min(1.0));
        let own = half_angle;
        for (points, _) in &pieces {
            for (i, &p) in points.iter().enumerate() {
                for &q in points.iter().skip(i + 1) {
                    let d = q - p;
                    let len = d.length();
                    if len.is_nan() || len <= 2.0 * rounding {
                        return Ok(None);
                    }
                    let wide = angle(axis, d) + det::asin((2.0 * rounding / len).min(1.0)) + own;
                    half_angle = half_angle.max(wide * (1.0 + gamma(8)));
                }
            }
        }
        if half_angle.is_nan() || half_angle >= 0.5 * std::f64::consts::PI {
            return Ok(None);
        }
        Ok(Some(TangentCone {
            axis,
            half_angle,
            ends: [first, last],
            rounding,
        }))
    }

    /// The parameters to cut `[a, b]` at so that each piece has one hull (a line whole, a
    /// B-spline or a conic at its knots); `None` for a kind without a hull or a curve that
    /// cannot be read.
    ///
    /// # Errors
    ///
    /// The kernel's cancellation.
    pub(crate) fn hull_breaks(&self, a: f64, b: f64) -> Result<Option<Vec<f64>>> {
        if !(a.is_finite() && b.is_finite() && a <= b) {
            return Ok(None);
        }
        let Some(form) = form(self) else {
            return Ok(None);
        };
        soft(form.breaks(a, b))
    }

    /// A ball that holds the piece of this curve over `[a, b]`: the middle of the piece's
    /// chord, and half the chord plus the piece's hull radius about it (module docs, "A
    /// tube"), the middle's and the length's rounding included. `None` where the piece has
    /// no certified hull.
    ///
    /// # Errors
    ///
    /// The kernel's cancellation.
    pub(crate) fn piece_ball(&self, a: f64, b: f64) -> Result<Option<(Vec3, f64)>> {
        if !(a.is_finite() && b.is_finite() && a <= b) {
            return Ok(None);
        }
        let Some(form) = form(self) else {
            return Ok(None);
        };
        let Some(tube) = soft(form.tube(a, b))?.flatten() else {
            return Ok(None);
        };
        Ok(ball_from_tube(tube))
    }

    /// Not upstream (#19680): a segment and a radius that enclose the piece of this curve
    /// over `[a, b]`: every point of the piece within the radius of the segment between the
    /// two points (module docs, "A tube"), rounding included. `None` where the piece has no
    /// certified hull.
    ///
    /// # Errors
    ///
    /// The kernel's cancellation.
    pub(crate) fn piece_tube(&self, a: f64, b: f64) -> Result<Option<([Vec3; 2], f64)>> {
        if !(a.is_finite() && b.is_finite() && a <= b) {
            return Ok(None);
        }
        let Some(form) = form(self) else {
            return Ok(None);
        };
        Ok(soft(form.tube(a, b))?
            .flatten()
            .filter(|t| t.rho.is_finite())
            .map(|t| ([t.a, t.b], t.rho)))
    }
}

/// Certified lower bound on the Euclidean distance from `q` to any point on the segment
/// `[a, b]`, accounting for floating-point rounding (`0.0` when degenerate or unproved).
///
/// For any nonzero direction `w`, the affine function `y -> (q - y) . w` attains its minimum
/// over `[a, b]` at an endpoint, so `||q - y|| >= min((q - a).w, (q - b).w) / ||w||` holds
/// unconditionally even if `w` is not the exact shortest vector.
fn point_segment_lower_bound(q: Vec3, a: Vec3, b: Vec3) -> f64 {
    let along = b - a;
    let r0 = q - a;
    let len2 = along.dot(along);
    let lam = if len2 > 0.0 {
        (r0.dot(along) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let foot = a + along * lam;
    let w = q - foot;
    let w_len = w.length();
    if !(w_len.is_finite() && w_len > 0.0) {
        return 0.0;
    }
    let r1 = q - b;
    let min_dot = r0.dot(w).min(r1.dot(w));
    let scale = q.length() + a.length().max(b.length());
    let rel = r0.length().max(r1.length());
    let rounding = (gamma(2) * scale + gamma(4) * rel) * w_len;
    let gap = min_dot * (1.0 - gamma(1)) - rounding;
    if gap > 0.0 {
        (gap / w_len) * (1.0 - gamma(4))
    } else {
        0.0
    }
}

/// Proves that every point on `curve` over `[a, b]` (`a < b`) lies strictly farther than
/// `tol` from every point within `q_err` of `q`, using certified tube enclosures
/// ([`Curve::piece_tube`]) and [`point_segment_lower_bound`].
fn point_past_curve(
    k: &Kernel,
    q: Vec3,
    q_err: f64,
    curve: &Curve,
    a: f64,
    b: f64,
    tol: f64,
) -> Result<bool> {
    if !(a.is_finite() && b.is_finite() && a < b && q_err.is_finite() && q_err >= 0.0) {
        return Ok(false);
    }
    let Some(breaks) = curve.hull_breaks(a, b)? else {
        return Ok(false);
    };
    let mut work: Vec<(f64, f64, usize)> = Vec::new();
    for i in 0..breaks.len().saturating_sub(1) {
        let (Some(&x), Some(&y)) = (breaks.get(i), breaks.get(i + 1)) else {
            return Ok(false);
        };
        if y > x {
            work.push((x, y, 0));
        }
    }
    if work.is_empty() {
        return Ok(false);
    }
    let mut visits = 0usize;
    while let Some((lo, hi, depth)) = work.pop() {
        k.check_cancelled(OP)?;
        visits += 1;
        if visits > EXIT_MAX_PIECES {
            return Ok(false);
        }
        let Some(([u0, u1], rho)) = curve.piece_tube(lo, hi)? else {
            return Ok(false);
        };
        let lower = point_segment_lower_bound(q, u0, u1);
        let clear = (lower - rho - q_err) * (1.0 - gamma(2));
        if clear > tol {
            continue;
        }
        let near0 = (q - u0).length() + q_err + rho;
        let near1 = (q - u1).length() + q_err + rho;
        if near0 <= tol || near1 <= tol || depth >= EXIT_SUBDIV_DEPTH {
            return Ok(false);
        }
        let mid = 0.5 * (lo + hi);
        if !(lo < mid && mid < hi) {
            return Ok(false);
        }
        work.push((lo, mid, depth + 1));
        work.push((mid, hi, depth + 1));
    }
    Ok(true)
}

/// One side of a crossing's certified exit rectangle ([`Curve::crossing_reach_by_exit`]).
#[derive(Clone, Copy)]
struct SideExit {
    t_end: f64,
    q_c: Vec3,
    err_c: f64,
    c_open_end: bool,
    s_end: f64,
    q_e: Vec3,
    err_e: f64,
    e_open_end: bool,
}

/// Result of testing one candidate arc-length width on one side of a crossing.
enum SideProbe {
    /// Both curves stayed strictly transverse and both far ends exited the `tol`-tube.
    Exited(SideExit),
    /// Both curves stayed strictly transverse, but at least one end is still within `tol`.
    Transverse,
    /// Tangent cones overlapped (curve turned parallel to edge) or lacked a cone.
    NotTransverse,
}

impl Curve {
    /// Whether `self`'s endpoints at `dom.min()` and `dom.max()` are farther than `2 * tol`
    /// apart (so hitting a domain bound truly terminates the curve rather than reaching a
    /// periodic seam).
    fn has_open_domain(&self, k: &Kernel, dom: Extent1d, tol: f64) -> Result<bool> {
        let (Some(p0), Some(p1)) = (
            soft(self.evaluate_point(k, dom.min()))?,
            soft(self.evaluate_point(k, dom.max()))?,
        ) else {
            return Ok(false);
        };
        let d = (p1 - p0).length();
        Ok(d.is_finite() && d > 2.0 * tol)
    }

    /// How far along `edge` the crossing of this curve with it is known, enclosed: this
    /// curve at parameter `t` and `edge` at `s` meet at `p`, each known to `tolerance`
    /// across itself. Over a stretch about `p` on which every tangent of this curve makes
    /// at least the angle `theta` with every tangent of `edge`, a curve moved by
    /// `tolerance` moves the crossing by at most `tolerance / sin theta` along the edge.
    /// The stretch is a parameter window about `t` and `s`, widened until the reach
    /// `tolerance / sin theta` lies inside what both windows cover (a curve whose tangents
    /// stay in a cone of half angle `alpha` about an axis leaves its window no nearer `p`
    /// than its window's end times `cos alpha`; an end of the curve's own domain covers
    /// everything). `theta` is the angle between the two cones' axes (as lines) less both
    /// half angles ([`Curve::tangent_cone`]).
    ///
    /// When the symmetric tangent-cone window does not prove a reach (for instance a curved
    /// arc crossing a line at a shallow angle whose bite past the line exceeds `tolerance`
    /// but is near `2 * tolerance`, where a symmetric cone's worst tangent angle drops by
    /// twice the chord's angle drop), [`Curve::crossing_reach_by_exit`] proves a reach
    /// independently on each side of `(t, s)` by bracketing a strictly transverse
    /// `[t0, t1] x [s0, s1]` rectangle whose non-open boundary ends are certified strictly
    /// farther than `tolerance` from the opposite curve interval. Returns the reach; `None`
    /// where no window proves one: the curves may run along or graze each other within
    /// `tolerance`, or have no hull. How far `edge` strays from its tangent line within the
    /// reach is [`Curve::stray_from_line`].
    ///
    /// # Errors
    ///
    /// The kernel's cancellation.
    pub(crate) fn crossing_reach(
        &self,
        k: &Kernel,
        t: f64,
        edge: &Self,
        s: f64,
        p: Vec3,
        tolerance: f64,
    ) -> Result<Option<f64>> {
        self.crossing_reach_within(k, t, edge, s, p, tolerance, None)
    }

    /// [`Curve::crossing_reach`] restricted to `self_domain` on `self` when given (intersected
    /// with `self`'s natural interval): used when an intersection curve continues past a face's
    /// boundary edge only because that face's padded UV domain extends outside its trim loop.
    ///
    /// # Errors
    ///
    /// The kernel's cancellation.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn crossing_reach_within(
        &self,
        k: &Kernel,
        t: f64,
        edge: &Self,
        s: f64,
        p: Vec3,
        tolerance: f64,
        self_domain: Option<Extent1d>,
    ) -> Result<Option<f64>> {
        if !(tolerance > 0.0 && tolerance.is_finite() && t.is_finite() && s.is_finite()) {
            return Ok(None);
        }
        if form(self).is_none() || form(edge).is_none() {
            return Ok(None);
        }
        let natural_self = self.natural_interval();
        let dom_self = match self_domain {
            Some(bound) => {
                let lo = natural_self.min().max(bound.min());
                let hi = natural_self.max().min(bound.max());
                if !(lo.is_finite() && hi.is_finite() && lo < hi) {
                    return Ok(None);
                }
                Extent1d::from_min_max(lo, hi)
            }
            None => natural_self,
        };
        let domains = [dom_self, edge.natural_interval()];
        // the window's first half width on each curve: a few tolerances of length
        let deriv = |c: &Self, at: f64, dom: Extent1d| -> Result<Option<(Vec3, f64)>> {
            Ok(soft(c.evaluate(k, at, 1, at < dom.max(), false))?
                .and_then(|d| d.get(1).copied())
                .and_then(|v| {
                    let len = v.length();
                    (len.is_finite() && len > 0.0).then_some((v / len, len))
                }))
        };
        let (Some((dir_c, v_c)), Some((dir_e, v_e))) =
            (deriv(self, t, domains[0])?, deriv(edge, s, domains[1])?)
        else {
            return Ok(None);
        };
        let mut width = 4.0 * tolerance;
        'symmetric: for _ in 0..CROSSING_WINDOWS {
            k.check_cancelled(OP)?;
            let mut cones = Vec::new();
            for (c, at, v, domain) in [(self, t, v_c, domains[0]), (edge, s, v_e, domains[1])] {
                let h = width / v;
                let (lo, hi) = ((at - h).max(domain.min()), (at + h).min(domain.max()));
                let Some(cone) = c.tangent_cone(lo, hi)? else {
                    break 'symmetric;
                };
                // how far from `p` the window is sure to hold the curve
                let cos = det::cos(cone.half_angle);
                let mut covered = f64::INFINITY;
                for (end, limit, bound) in [
                    (cone.ends[0], lo, domain.min()),
                    (cone.ends[1], hi, domain.max()),
                ] {
                    if (limit - bound).abs() > 0.0 {
                        let reach = ((end - p).length() - cone.rounding) * cos * (1.0 - gamma(8));
                        covered = covered.min(reach);
                    }
                }
                cones.push((cone, covered));
            }
            let [(cone_c, covered_c), (cone_e, covered_e)] = cones.as_slice() else {
                break;
            };
            // the angle between the two axes as lines, less both cones
            let between = angle(cone_c.axis, cone_e.axis);
            let acute = between.min(std::f64::consts::PI - between);
            let theta = acute * (1.0 - gamma(8)) - cone_c.half_angle - cone_e.half_angle;
            if theta > 0.0 {
                let reach = tolerance / det::sin(theta) * (1.0 + gamma(8));
                if reach <= covered_c.min(*covered_e) {
                    return Ok(Some(reach));
                }
            }
            width *= 4.0;
        }
        self.crossing_reach_by_exit(
            k,
            t,
            edge,
            s,
            p,
            tolerance,
            domains,
            [v_c, v_e],
            [dir_c, dir_e],
        )
    }

    /// One-sided certified rectangle-exit fallback for [`Curve::crossing_reach`]: finds
    /// `[t0, t1]` about `t` and `[s0, s1]` about `s` such that each side stays strictly
    /// transverse (never reaching a parallel turn) and every non-open boundary of
    /// `[t0, t1] x [s0, s1]` is certified strictly farther than `2 * tolerance` (the combined
    /// band of two curves each known to `tolerance`, matching `xsect_tol_3d_from_zones`) from
    /// the opposing curve interval. By connectedness, the local crossing component
    /// `||self(u) - edge(v)|| <= 2 * tolerance` stays inside `[t0, t1] x [s0, s1]`, so
    /// `max_{v in [s0, s1]} ||edge(v) - p||` (enclosed by [`Curve::piece_tube`]) bounds the
    /// reach along `edge`.
    #[allow(clippy::too_many_arguments)]
    fn crossing_reach_by_exit(
        &self,
        k: &Kernel,
        t: f64,
        edge: &Self,
        s: f64,
        p: Vec3,
        tolerance: f64,
        domains: [Extent1d; 2],
        speeds: [f64; 2],
        dirs: [Vec3; 2],
    ) -> Result<Option<f64>> {
        let [dom_c, dom_e] = domains;
        let [v_c, v_e] = speeds;
        if !(dom_c.min() <= t && t <= dom_c.max() && dom_e.min() <= s && s <= dom_e.max()) {
            return Ok(None);
        }
        let exit_tol = 2.0 * tolerance;
        let c_open = self.has_open_domain(k, dom_c, tolerance)?;
        let e_open = edge.has_open_domain(k, dom_e, tolerance)?;
        let same_dir = dirs[0].dot(dirs[1]) >= 0.0;

        let probe_side = |upper: bool, edge_upper: bool, w: f64| -> Result<SideProbe> {
            let h_c = w / v_c;
            let h_e = w / v_e;
            let (t_lo, t_hi) = if upper {
                (t, (t + h_c).min(dom_c.max()))
            } else {
                ((t - h_c).max(dom_c.min()), t)
            };
            let (s_lo, s_hi) = if edge_upper {
                (s, (s + h_e).min(dom_e.max()))
            } else {
                ((s - h_e).max(dom_e.min()), s)
            };
            let c_open_end =
                c_open && ((upper && t_hi >= dom_c.max()) || (!upper && t_lo <= dom_c.min()));
            let e_open_end = e_open
                && ((edge_upper && s_hi >= dom_e.max()) || (!edge_upper && s_lo <= dom_e.min()));

            if t_lo >= t_hi {
                if !c_open_end {
                    return Ok(SideProbe::NotTransverse);
                }
                if s_lo >= s_hi {
                    if !e_open_end {
                        return Ok(SideProbe::NotTransverse);
                    }
                    return Ok(SideProbe::Exited(SideExit {
                        t_end: t,
                        q_c: p,
                        err_c: 0.0,
                        c_open_end: true,
                        s_end: s,
                        q_e: p,
                        err_e: 0.0,
                        e_open_end: true,
                    }));
                }
                let Some(cone_e) = edge.tangent_cone(s_lo, s_hi)? else {
                    return Ok(SideProbe::NotTransverse);
                };
                let (s_end, q_e) = if edge_upper {
                    (s_hi, cone_e.ends[1])
                } else {
                    (s_lo, cone_e.ends[0])
                };
                return Ok(SideProbe::Exited(SideExit {
                    t_end: t,
                    q_c: p,
                    err_c: 0.0,
                    c_open_end: true,
                    s_end,
                    q_e,
                    err_e: cone_e.rounding,
                    e_open_end,
                }));
            }
            if s_lo >= s_hi {
                if !e_open_end {
                    return Ok(SideProbe::NotTransverse);
                }
                let Some(cone_c) = self.tangent_cone(t_lo, t_hi)? else {
                    return Ok(SideProbe::NotTransverse);
                };
                let (t_end, q_c) = if upper {
                    (t_hi, cone_c.ends[1])
                } else {
                    (t_lo, cone_c.ends[0])
                };
                return Ok(SideProbe::Exited(SideExit {
                    t_end,
                    q_c,
                    err_c: cone_c.rounding,
                    c_open_end,
                    s_end: s,
                    q_e: p,
                    err_e: 0.0,
                    e_open_end: true,
                }));
            }

            let (Some(cone_c), Some(cone_e)) = (
                self.tangent_cone(t_lo, t_hi)?,
                edge.tangent_cone(s_lo, s_hi)?,
            ) else {
                return Ok(SideProbe::NotTransverse);
            };
            let between = angle(cone_c.axis, cone_e.axis);
            let acute = between.min(std::f64::consts::PI - between);
            let theta = acute * (1.0 - gamma(8)) - cone_c.half_angle - cone_e.half_angle;
            if !(theta.is_finite() && theta > 0.0) {
                return Ok(SideProbe::NotTransverse);
            }
            let (t_end, q_c) = if upper {
                (t_hi, cone_c.ends[1])
            } else {
                (t_lo, cone_c.ends[0])
            };
            let (s_end, q_e) = if edge_upper {
                (s_hi, cone_e.ends[1])
            } else {
                (s_lo, cone_e.ends[0])
            };
            let c_exited = c_open_end
                || point_past_curve(k, q_c, cone_c.rounding, edge, s_lo, s_hi, exit_tol)?;
            if !c_exited {
                return Ok(SideProbe::Transverse);
            }
            let e_exited = e_open_end
                || point_past_curve(k, q_e, cone_e.rounding, self, t_lo, t_hi, exit_tol)?;
            if !e_exited {
                return Ok(SideProbe::Transverse);
            }
            Ok(SideProbe::Exited(SideExit {
                t_end,
                q_c,
                err_c: cone_c.rounding,
                c_open_end,
                s_end,
                q_e,
                err_e: cone_e.rounding,
                e_open_end,
            }))
        };

        let find_side = |upper: bool| -> Result<Option<SideExit>> {
            let edge_upper = if same_dir { upper } else { !upper };
            let mut w = 2.0 * tolerance;
            let mut last_transverse: Option<f64> = None;
            for _ in 0..EXIT_WIDTH_STEPS {
                k.check_cancelled(OP)?;
                match probe_side(upper, edge_upper, w)? {
                    SideProbe::Exited(exit) => return Ok(Some(exit)),
                    SideProbe::Transverse => {
                        last_transverse = Some(w);
                        w *= 1.5;
                    }
                    SideProbe::NotTransverse => {
                        if let Some(mut lo_w) = last_transverse {
                            let mut hi_w = w;
                            for _ in 0..EXIT_BISECT_STEPS {
                                k.check_cancelled(OP)?;
                                let mid_w = 0.5 * (lo_w + hi_w);
                                match probe_side(upper, edge_upper, mid_w)? {
                                    SideProbe::Exited(exit) => return Ok(Some(exit)),
                                    SideProbe::Transverse => lo_w = mid_w,
                                    SideProbe::NotTransverse => hi_w = mid_w,
                                }
                            }
                        }
                        break;
                    }
                }
            }
            Ok(None)
        };

        let (Some(lo_side), Some(hi_side)) = (find_side(false)?, find_side(true)?) else {
            return Ok(None);
        };
        let (t0, t1) = (lo_side.t_end, hi_side.t_end);
        let (s0, q_s0, err_s0, s0_open, s1, q_s1, err_s1, s1_open) = if same_dir {
            (
                lo_side.s_end,
                lo_side.q_e,
                lo_side.err_e,
                lo_side.e_open_end,
                hi_side.s_end,
                hi_side.q_e,
                hi_side.err_e,
                hi_side.e_open_end,
            )
        } else {
            (
                hi_side.s_end,
                hi_side.q_e,
                hi_side.err_e,
                hi_side.e_open_end,
                lo_side.s_end,
                lo_side.q_e,
                lo_side.err_e,
                lo_side.e_open_end,
            )
        };
        if !(t0 < t1 && s0 < s1) {
            return Ok(None);
        }

        // Certify all four non-open rectangle boundaries against the full opposing intervals.
        if !lo_side.c_open_end
            && !point_past_curve(k, lo_side.q_c, lo_side.err_c, edge, s0, s1, exit_tol)?
        {
            return Ok(None);
        }
        if !hi_side.c_open_end
            && !point_past_curve(k, hi_side.q_c, hi_side.err_c, edge, s0, s1, exit_tol)?
        {
            return Ok(None);
        }
        if !s0_open && !point_past_curve(k, q_s0, err_s0, self, t0, t1, exit_tol)? {
            return Ok(None);
        }
        if !s1_open && !point_past_curve(k, q_s1, err_s1, self, t0, t1, exit_tol)? {
            return Ok(None);
        }

        // Every point of the crossing component on `edge` lies in `[s0, s1]`.
        let mut reach = 0.0_f64;
        for (a, b) in [(s0, s), (s, s1)] {
            if a < b {
                let Some(([u0, u1], rho)) = edge.piece_tube(a, b)? else {
                    return Ok(None);
                };
                let d = (u0 - p).length().max((u1 - p).length());
                let bound = (d + rho) * (1.0 + gamma(4));
                if !bound.is_finite() {
                    return Ok(None);
                }
                reach = reach.max(bound);
            }
        }
        Ok((reach > 0.0 && reach.is_finite()).then_some(reach))
    }

    /// The reach of [`Curve::crossing_reach`] where the tangents prove none, from the chords
    /// that run from the crossing to the points beside it (not upstream,
    /// tangency-labs/solidcraft#32231); the arguments are the same.
    ///
    /// Proof. Take a parameter window about the crossing on each curve, and let every chord
    /// from the crossing to a point of this curve's window make at least the angle `theta`, as
    /// a line, with every chord to a point of `edge`'s window. Let a point `e` of the one be
    /// within `tolerance` of a point `c` of the other, both in their windows. The distance
    /// from `e` to the line through the crossing and `c` is `|e - p| sin phi` for the angle
    /// `phi` between the two chords, `theta <= phi <= pi - theta`, and no more than
    /// `|e - c|`: so `|e - p| <= tolerance / sin theta`, and the same holds of `|c - p|`. Now
    /// follow the pairs `(c, e)` within `tolerance` of each other from the crossing without a
    /// jump. To leave the windows they pass a window's end, which lies farther than
    /// `tolerance / sin theta` from `p` by the check on `covered`: they never do, and that is
    /// the reach. Where the two curves' points at `t` and `s` are themselves apart by `gap`, the
    /// chords start `gap` apart, which adds to the tolerance; where they are off `p`, that
    /// adds to the reach.
    ///
    /// `tolerance` is one distance between the two curves, not one for each: what the tangents'
    /// bound proves too, where one curve moves by `tolerance` and the other stays. The caller
    /// passes the larger of the two operands' tolerances, not their sum
    /// (`proto_vertex_tolerance_of_pcs`), as the coincidence rule has it for two points
    /// (docs/booleans.md, "One point or two").
    ///
    /// The chords tell curves apart that the tangents do not: along a steady bend of radius
    /// `R` the chord over a length `w` turns by `w / 2R` and the tangent by `w / R`. A line
    /// that cuts a cap of depth `d` off a circle crosses it at about `sqrt(2 d / R)`, and
    /// `w sin(theta)` with the chord's turn taken off is at most `d`: a cap clearly deeper than
    /// the tolerance is proved, by the tangents one of over twice the tolerance. It is
    /// proved only over a short range of windows, so these double.
    ///
    /// Each side of the crossing has its own cone ([`Curve::chord_cone`]), and `theta` is the
    /// least over a side of one curve and a side of the other. A side where the curve ends at
    /// the crossing has no points. An end of the curve's own domain ends the window with
    /// nothing past it, except on a closed curve, which runs on there: that proves nothing.
    ///
    /// # Errors
    ///
    /// The kernel's cancellation.
    pub(crate) fn crossing_reach_by_chords(
        &self,
        k: &Kernel,
        t: f64,
        edge: &Self,
        s: f64,
        p: Vec3,
        tolerance: f64,
    ) -> Result<Option<f64>> {
        if !(tolerance > 0.0 && tolerance.is_finite() && t.is_finite() && s.is_finite()) {
            return Ok(None);
        }
        // the first window's half width on each curve: a few tolerances of length
        let speed = |c: &Self, at: f64| -> Result<Option<f64>> {
            Ok(soft(c.evaluate(k, at, 1, true, false))?
                .and_then(|d| d.get(1).map(|v| v.length()))
                .filter(|v| v.is_finite() && *v > 0.0))
        };
        let (Some(v_c), Some(v_e)) = (speed(self, t)?, speed(edge, s)?) else {
            return Ok(None);
        };
        let mut width = 4.0 * tolerance;
        for _ in 0..2 * CROSSING_WINDOWS {
            k.check_cancelled(OP)?;
            let mut covered = f64::INFINITY;
            let mut sides: [Vec<ChordCone>; 2] = [Vec::new(), Vec::new()];
            for (((curve, at), speed), cones) in [self, edge]
                .into_iter()
                .zip([t, s])
                .zip([v_c, v_e])
                .zip(&mut sides)
            {
                let domain = curve.natural_interval();
                let h = width / speed;
                for (to, bound) in [
                    ((at - h).max(domain.min()), domain.min()),
                    ((at + h).min(domain.max()), domain.max()),
                ] {
                    let at_end = (to - bound).abs() <= 0.0;
                    if at_end && soft(curve.is_closed(k, &domain, tolerance))? != Some(false) {
                        return Ok(None);
                    }
                    if (to - at).abs() <= 0.0 {
                        continue;
                    }
                    let Some(cone) = curve.chord_cone(at, to)? else {
                        return Ok(None);
                    };
                    if !at_end {
                        covered = covered
                            .min(((cone.end - p).length() - cone.rounding) * (1.0 - gamma(8)));
                    }
                    cones.push(cone);
                }
            }
            let [of_curve, of_edge] = &sides;
            let mut theta = f64::INFINITY;
            let (mut gap, mut off) = (0.0_f64, 0.0_f64);
            for c in of_curve {
                for e in of_edge {
                    let between = angle(c.axis, e.axis);
                    let acute = between.min(std::f64::consts::PI - between);
                    theta = theta.min(acute * (1.0 - gamma(8)) - c.half_angle - e.half_angle);
                    let rounding = c.rounding + e.rounding;
                    gap = gap.max((c.start - e.start).length() + rounding);
                    off = off.max((c.start - p).length().max((e.start - p).length()) + rounding);
                }
            }
            if theta.is_finite() && theta > 0.0 {
                let reach = ((tolerance + gap) / det::sin(theta) + off) * (1.0 + gamma(8));
                if reach < covered {
                    return Ok(Some(reach));
                }
            }
            width *= 2.0;
        }
        Ok(None)
    }

    /// A cone holding the direction from this curve's point at `from` to each of its other
    /// points as far as `to`, on either side of `from`. Every point of a Bezier piece with
    /// positive weights is a convex combination of its control points, so its direction from
    /// any point is a combination with non-negative coefficients of theirs, and lies in every
    /// cone of less than a quarter turn that holds them. The first control point is the
    /// curve's point at `from` itself and has no direction. The axis halves the angle between
    /// the directions to the nearest and the farthest control point, the two extremes of a
    /// steady bend. `None` as [`Curve::tangent_cone`].
    ///
    /// # Errors
    ///
    /// The kernel's cancellation.
    fn chord_cone(&self, from: f64, to: f64) -> Result<Option<ChordCone>> {
        let (a, b) = (from.min(to), from.max(to));
        if !(a.is_finite() && b.is_finite() && a < b) {
            return Ok(None);
        }
        let Some(form) = form(self) else {
            return Ok(None);
        };
        let Some(pieces) = control_pieces(&form, a, b)? else {
            return Ok(None);
        };
        let rounding = pieces.iter().fold(0.0_f64, |m, (_, e)| m.max(*e)) * 3.0_f64.sqrt();
        let mut points: Vec<Vec3> = pieces.into_iter().flat_map(|(points, _)| points).collect();
        if to < from {
            points.reverse();
        }
        let (Some((&start, rest)), Some(&end)) = (points.split_first(), points.last()) else {
            return Ok(None);
        };
        // each direction with the angle its points' rounding may turn it by
        let mut directions = Vec::new();
        for &q in rest {
            let d = q - start;
            let len = d.length();
            if len.is_nan() || len <= 2.0 * rounding {
                return Ok(None);
            }
            directions.push((d / len, det::asin((2.0 * rounding / len).min(1.0))));
        }
        let (Some((near, _)), Some((far, _))) = (directions.first(), directions.last()) else {
            return Ok(None);
        };
        let sum = *near + *far;
        let length = sum.length();
        // (two directions a third of a turn apart or more)
        if length.is_nan() || length <= 1.0 {
            return Ok(None);
        }
        let axis = sum / length;
        let half_angle = directions.iter().fold(0.0_f64, |m, (d, own)| {
            m.max((angle(axis, *d) + own) * (1.0 + gamma(8)) + gamma(8))
        });
        Ok(
            (half_angle < 0.5 * std::f64::consts::PI).then_some(ChordCone {
                axis,
                half_angle,
                start,
                end,
                rounding,
            }),
        )
    }

    /// How far this curve strays from the line through `p` along `along` (a tangent of the
    /// curve at parameter `s`, `p` a point near the curve there), enclosed over the curve
    /// from `s` out to `reach` from `p` either way. On each side of `s` a parameter window
    /// is widened until it is sure to hold the curve out to `reach` from `p` (its far end
    /// times the cosine of its cone, as [`Curve::crossing_reach`]) or ends at the end of
    /// the domain. Every tangent over the window lies in its cone of half angle `alpha`
    /// about the axis ([`Curve::tangent_cone`]), so every point `q` of the window lies in
    /// that cone from the curve's point `c` at `s` (the window's end there, within the
    /// cone's rounding), and `q - c` makes at most `phi`, the angle between the axis and
    /// `along` as lines plus `alpha`, with the line. A point within `reach` of `p` is
    /// within `reach + |c - p|` of `c`, so within `|c - p| + (reach + |c - p|) sin phi` of
    /// the line. `None` where a window has no cone, none holds the reach, or `phi` reaches
    /// a quarter turn: nothing is enclosed.
    ///
    /// # Errors
    ///
    /// The kernel's cancellation.
    pub(crate) fn stray_from_line(
        &self,
        k: &Kernel,
        s: f64,
        along: Vec3,
        p: Vec3,
        reach: f64,
    ) -> Result<Option<f64>> {
        let finite = [s, reach, along.x, along.y, along.z, p.x, p.y, p.z]
            .iter()
            .all(|v| v.is_finite());
        if !(finite && reach > 0.0 && along.length() > 0.0) {
            return Ok(None);
        }
        let domain = self.natural_interval();
        let Some(speed) = soft(self.evaluate(k, s, 1, true, false))?
            .and_then(|d| d.get(1).map(|v| v.length()))
            .filter(|v| v.is_finite() && *v > 0.0)
        else {
            return Ok(None);
        };
        let mut stray = 0.0_f64;
        for upper in [false, true] {
            let mut width = 1.25 * reach;
            let mut held = None;
            for _ in 0..CROSSING_WINDOWS {
                k.check_cancelled(OP)?;
                let h = width / speed;
                let (lo, hi) = if upper {
                    (s, (s + h).min(domain.max()))
                } else {
                    ((s - h).max(domain.min()), s)
                };
                if lo >= hi {
                    if (upper && s >= domain.max()) || (!upper && s <= domain.min()) {
                        // `s` is the domain's end on this side: no curve beyond it
                        held = Some(None);
                        break;
                    }
                    width *= 4.0;
                    continue;
                }
                let Some(cone) = self.tangent_cone(lo, hi)? else {
                    return Ok(None);
                };
                let (near, far, far_t, bound) = if upper {
                    (cone.ends[0], cone.ends[1], hi, domain.max())
                } else {
                    (cone.ends[1], cone.ends[0], lo, domain.min())
                };
                let covered = if (far_t - bound).abs() > 0.0 {
                    ((far - p).length() - cone.rounding)
                        * det::cos(cone.half_angle)
                        * (1.0 - gamma(8))
                } else {
                    f64::INFINITY
                };
                if covered >= reach {
                    held = Some(Some((cone, near)));
                    break;
                }
                width *= 4.0;
            }
            let Some(window) = held else {
                return Ok(None);
            };
            let Some((cone, near)) = window else {
                continue;
            };
            let between = angle(cone.axis, along);
            let acute = between.min(std::f64::consts::PI - between);
            let phi = (acute + cone.half_angle) * (1.0 + gamma(8)) + gamma(8);
            if phi.is_nan() || phi >= 0.5 * std::f64::consts::PI {
                return Ok(None);
            }
            let off = ((near - p).length() + cone.rounding) * (1.0 + gamma(4));
            let side = (off + (reach + off) * det::sin(phi)) * (1.0 + gamma(4)) + gamma(4) * reach;
            stray = stray.max(side);
        }
        Ok((!stray.is_nan()).then_some(stray))
    }

    /// Whether every point of this curve over `interval` is proved to lie within `radius`
    /// of `other` over `other_interval`, or within one of the balls `ends` (a centre and a
    /// radius each: the vertices `other` runs between, with their tolerances, which hold
    /// its ends) (module docs). `false` proves nothing: the curves may be farther apart, of
    /// a kind without a hull, or closer than the pieces tried could show.
    ///
    /// # Errors
    ///
    /// The kernel's cancellation (a failed evaluation or point drop proves nothing).
    pub fn proved_near(
        &self,
        k: &Kernel,
        interval: &Extent1d,
        other: &Self,
        other_interval: &Extent1d,
        radius: f64,
        ends: &[(Vec3, f64)],
    ) -> Result<bool> {
        let work = k.context.proof_work();
        charge_optional(work, Some(64))?;
        let (a, b) = (interval.min(), interval.max());
        let (lo, hi) = (other_interval.min(), other_interval.max());
        let finite = [a, b, lo, hi, radius].iter().all(|v| v.is_finite());
        if !(finite && a <= b && lo <= hi && radius >= 0.0) {
            return Ok(false);
        }
        let (Some(mine), Some(theirs)) = (form(self), form(other)) else {
            return Ok(false);
        };
        let reference = if work.is_some() {
            charge_optional(work, Some(128))?;
            let hint = |curve: &Curve| match curve.kind() {
                CurveKind::Ellipse(e) if e.is_circle() => {
                    Some(crate::nurbs::circle_deviation::RefCircle {
                        center: e.position().origin(),
                        x_axis: e.position().x_axis(),
                        y_axis: e.position().y_axis(),
                        radius: e.x_radius(),
                    })
                }
                _ => None,
            };
            hint(self).or_else(|| hint(other))
        } else {
            None
        };
        let Some(mut cuts) = soft(mine.breaks_observed(a, b, work))? else {
            return Ok(false);
        };
        // the other curve closed within the radius: this one is cut where its seam drops
        // (module docs, "A seam")
        let closed = soft(other.is_closed(k, other_interval, radius))?.unwrap_or(false);
        if closed {
            if let Some(seam) = soft(other.evaluate_point(k, lo))? {
                if let Some((t, _)) = foot_on(k, self, interval, seam)? {
                    charge_optional(work, u64::try_from(cuts.len()).ok())?;
                    if a < t && t < b && !cuts.contains(&t) {
                        let mut logical = cuts.len();
                        crate::curve::curve::p2::proof_vec_capacity(
                            work,
                            &mut cuts,
                            &mut logical,
                            1,
                            8,
                            OP,
                        )?;
                        cuts.push(t);
                        if let Some(work) = work {
                            if charged_order(&mut cuts, |n| work.charge(u64::try_from(n).ok()))
                                .is_none()
                            {
                                work.disable();
                                return Err(work.stopped(OP));
                            }
                        } else {
                            cuts.sort_by(f64::total_cmp);
                        }
                    }
                }
            }
        }
        let windows = cuts.windows(2).filter_map(|w| match *w {
            [x, y] => Some((x, y, DEPTH)),
            _ => None,
        });
        let mut logical_stack = 0;
        let mut stack: Vec<(f64, f64, usize)> = if work.is_some() {
            let mut values = Vec::new();
            crate::curve::curve::p2::proof_vec_capacity(
                work,
                &mut values,
                &mut logical_stack,
                cuts.len().saturating_sub(1),
                24,
                OP,
            )?;
            values.extend(windows);
            values
        } else {
            windows.collect()
        };
        // the foot of a point on the other curve: where to look, not part of the proof
        let foot = |p: Vec3| -> Result<Option<f64>> {
            Ok(foot_on(k, other, other_interval, p)?.map(|(t, _)| t))
        };
        let mut tried = 0_usize;
        while let Some((x, y, depth)) = {
            if work.is_some() && !stack.is_empty() {
                charge_optional(work, Some(25))?;
            }
            stack.pop()
        } {
            k.check_cancelled(OP)?;
            tried += 1;
            if tried > MAX_PIECES {
                return Ok(false);
            }
            let Some(piece) = soft(mine.tube_observed(x, y, work))?.flatten() else {
                return Ok(false);
            };
            // in a ball: the tube's segment is no farther from the centre than its ends
            let in_ball = |&(centre, reach): &(Vec3, f64)| {
                let far = (piece.a - centre).length().max((piece.b - centre).length());
                let far = far * (1.0 + gamma(4)) + gamma(4) * centre.length();
                (piece.rho + far) * (1.0 + gamma(1)) <= reach
            };
            charge_optional(work, u64::try_from(ends.len()).ok())?;
            if ends.iter().any(in_ball) {
                continue;
            }
            let (Some(s), Some(t)) = (foot(piece.a)?, foot(piece.b)?) else {
                return Ok(false);
            };
            // the bound against the other curve's piece over `[u, v]`
            let against = |u: f64, v: f64| -> Result<Option<f64>> {
                if let (Some(work), Some(reference), Form::Spline(a, _), Form::Spline(b, _)) =
                    (work, reference.as_ref(), &mine, &theirs)
                {
                    k.check_cancelled(OP)?;
                    if let (Some(a), Some(b)) = (a.nurb.as_ref(), b.nurb.as_ref()) {
                        let certified =
                            crate::nurbs::circle_deviation::hausdorff_about_circle_with_work(
                                a,
                                [x, y],
                                b,
                                [u, v],
                                reference,
                                work,
                            );
                        k.check_cancelled(OP)?;
                        charge_optional(Some(work), Some(0))?;
                        if let Some(Some(bound)) = soft(certified)? {
                            if bound <= radius {
                                return Ok(Some(bound));
                            }
                        }
                    }
                }
                // Ineligible, unproved or loose certificates retain the old tube proof.
                Ok(soft(theirs.tube_observed(u, v, work))?
                    .flatten()
                    .map(|facing| {
                        let reach = segment_distance(piece.a, facing.a, facing.b)
                            .max(segment_distance(piece.b, facing.a, facing.b));
                        (piece.rho + reach + facing.rho) * (1.0 + gamma(3))
                    }))
            };
            let (low, high) = (s.min(t), s.max(t));
            let Some(mut bound) = against(low, high)? else {
                return Ok(false);
            };
            if closed && bound > radius {
                // the other curve's piece round its seam (module docs, "A seam")
                for (u, v) in [(lo, low), (high, hi)] {
                    if let Some(round) = against(u, v)? {
                        bound = bound.min(round);
                    }
                }
            }
            if bound <= radius {
                continue;
            }
            let mid = 0.5 * (x + y);
            if depth == 0 || !(x < mid && mid < y) {
                return Ok(false);
            }
            crate::curve::curve::p2::proof_vec_capacity(
                work,
                &mut stack,
                &mut logical_stack,
                2,
                24,
                OP,
            )?;
            stack.push((mid, y, depth - 1));
            stack.push((x, mid, depth - 1));
        }
        Ok(true)
    }

    /// Whether the proofs here can enclose this curve at all (a line, or a B-spline form
    /// with its NURB: a B-spline, ellipse, hyperbola or parabola). Of any other kind
    /// ([`Curve::proved_near`] and [`Curve::proved_together`]) nothing is proved.
    pub(crate) fn can_be_proved(&self) -> bool {
        form(self).is_some()
    }

    /// The same finite proof on query-owned copies with one optional allowance.
    /// A proof-work stop is caught here only; actual Boolean geometry is untouched.
    pub(crate) fn proved_together_with_work(
        &self,
        k: &Kernel,
        interval: &Extent1d,
        other: (&Self, &Extent1d),
        radius: f64,
        ends: &[(Vec3, f64)],
        work: &ProofWork,
    ) -> Result<bool> {
        const OP_WORK: &str = "curve::proximity::proved_together_with_work";
        k.check_real_cancelled(OP_WORK)?;
        let result = (|| {
            let Some(query) = k.optional_proof_view(work) else {
                return Ok(false);
            };
            let Some(mine) = self.clone_for_optional_proof(work)? else {
                return Ok(false);
            };
            let Some(theirs) = other.0.clone_for_optional_proof(work)? else {
                return Ok(false);
            };
            mine.proved_together(&query, interval, &theirs, other.1, radius, ends)
        })();
        k.check_real_cancelled(OP_WORK)?;
        match result {
            Err(error @ crate::error::SolidError::Cancelled { .. }) => Err(error),
            _ if work.is_disabled() => Ok(false),
            other => other,
        }
    }

    /// Whether the two curves are proved to stay within `radius` of each other over their
    /// intervals: every point of each within `radius` of the other or in one of the balls
    /// `ends` ([`Curve::proved_near`] both ways).
    ///
    /// # Errors
    ///
    /// Those of [`Curve::proved_near`].
    pub fn proved_together(
        &self,
        k: &Kernel,
        interval: &Extent1d,
        other: &Self,
        other_interval: &Extent1d,
        radius: f64,
        ends: &[(Vec3, f64)],
    ) -> Result<bool> {
        Ok(
            self.proved_near(k, interval, other, other_interval, radius, ends)?
                && other.proved_near(k, other_interval, self, interval, radius, ends)?,
        )
    }

    /// Where this curve over `interval` and `other` over `other_interval` run together within
    /// `radius` (module docs, "The run"): each curve's two ends dropped on the other, those
    /// within `radius` bounding the run, and the run proved by [`Curve::proved_together`].
    ///
    /// # Errors
    ///
    /// [`SolidError::InvalidInput`](crate::error::SolidError::InvalidInput) for a radius not finite
    /// and positive or an interval not finite or reversed; the evaluations' errors and those
    /// of the proof (its cancellation).
    pub fn proved_overlap(
        &self,
        k: &Kernel,
        interval: &Extent1d,
        other: &Self,
        other_interval: &Extent1d,
        radius: f64,
    ) -> Result<Overlap> {
        let bounds = [
            interval.min(),
            interval.max(),
            other_interval.min(),
            other_interval.max(),
        ];
        if !(bounds.iter().all(|v| v.is_finite())
            && interval.min() <= interval.max()
            && other_interval.min() <= other_interval.max()
            && radius.is_finite()
            && radius > 0.0)
        {
            return Err(crate::error::SolidError::invalid_input(
                "curve::proximity::proved_overlap",
                "a radius not finite and positive, or an interval not finite or reversed",
            ));
        }
        // each end within the radius of the other curve: (this curve's parameter, the
        // other's, the point)
        let mut ends: Vec<(f64, f64, Vec3)> = Vec::new();
        for t in [interval.min(), interval.max()] {
            let p = self.evaluate_point(k, t)?;
            if let Some((s, d)) = foot_on(k, other, other_interval, p)? {
                if d <= radius {
                    ends.push((t, s, p));
                }
            }
        }
        for s in [other_interval.min(), other_interval.max()] {
            let q = other.evaluate_point(k, s)?;
            if let Some((t, d)) = foot_on(k, self, interval, q)? {
                if d <= radius {
                    ends.push((t, s, q));
                }
            }
        }
        let first = ends.iter().min_by(|a, b| a.0.total_cmp(&b.0));
        let last = ends.iter().max_by(|a, b| a.0.total_cmp(&b.0));
        let (Some(&(t0, s0, p0)), Some(&(t1, s1, p1))) = (first, last) else {
            return Ok(Overlap::Apart);
        };
        let (mine, theirs, same_sense) = if (p1 - p0).length() > radius {
            // the run lies between its two ends
            (
                Extent1d::from_min_max(t0, t1),
                Extent1d::from_min_max(s0.min(s1), s0.max(s1)),
                s0 <= s1,
            )
        } else {
            // its ends are one point: a point of contact, or a loop through it
            let span = |pick: fn(&(f64, f64, Vec3)) -> f64| {
                ends.iter()
                    .map(pick)
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
                        (lo.min(v), hi.max(v))
                    })
            };
            let (t_lo, t_hi) = span(|e| e.0);
            let (s_lo, s_hi) = span(|e| e.1);
            let mine = Extent1d::from_min_max(t_lo, t_hi);
            let theirs = Extent1d::from_min_max(s_lo, s_hi);
            match self.loop_along(k, &mine, other, &theirs, p0, radius)? {
                Some(same_sense) => (mine, theirs, same_sense),
                None => return Ok(Overlap::Apart),
            }
        };
        let fraction = |ivl: &Extent1d, v: f64| ivl.inversion(v).parameter;
        let (Some(a0), Some(a1), Some(b0), Some(b1)) = (
            fraction(interval, mine.min()),
            fraction(interval, mine.max()),
            fraction(other_interval, theirs.min()),
            fraction(other_interval, theirs.max()),
        ) else {
            return Ok(Overlap::Apart);
        };
        let run = Run {
            intervals: [mine, theirs],
            fractions: [[a0, a1], [b0, b1]],
            same_sense,
        };
        Ok(
            if self.proved_together(k, &mine, other, &theirs, radius, &[])? {
                Overlap::Proved(run)
            } else {
                Overlap::Unproved(run)
            },
        )
    }

    /// Whether this curve over `mine`, whose ends both lie at `at` (to `radius`), is a loop
    /// along `other` over `theirs` (module docs, "A loop"): its middle leaves the ball of
    /// radius `radius` about `at` and lies within `radius` of `other`. `Some` with whether
    /// `other` runs the loop's way there (their tangents at the middle and its foot), `None`
    /// for a point of contact, a loop away from `other` or a failed evaluation. The drop only
    /// finds where to look.
    fn loop_along(
        &self,
        k: &Kernel,
        mine: &Extent1d,
        other: &Self,
        theirs: &Extent1d,
        at: Vec3,
        radius: f64,
    ) -> Result<Option<bool>> {
        let middle = 0.5 * (mine.min() + mine.max());
        let Some(at_middle) = soft(self.evaluate(k, middle, 1, false, false))? else {
            return Ok(None);
        };
        let &[p, dp, ..] = at_middle.as_slice() else {
            return Ok(None);
        };
        if (p - at).length() <= radius {
            return Ok(None);
        }
        let Some((s, d)) = foot_on(k, other, theirs, p)? else {
            return Ok(None);
        };
        if d > radius {
            return Ok(None);
        }
        let Some(at_foot) = soft(other.evaluate(k, s, 1, false, false))? else {
            return Ok(None);
        };
        let &[_, dq, ..] = at_foot.as_slice() else {
            return Ok(None);
        };
        Ok(Some(dp.dot(dq) > 0.0))
    }
}

#[cfg(test)]
#[path = "proximity_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
