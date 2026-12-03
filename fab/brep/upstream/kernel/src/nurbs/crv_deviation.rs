//! A certified bound of how far apart two B-spline curves are at the same parameters, over
//! their whole domain or span by span, and of their Hausdorff distance over two parameter
//! intervals.
//!
//! Upstream: none (not upstream; solidcore-native).
//!
//! | Rust                           | Upstream |
//! |--------------------------------|----------|
//! | [`certified_distance`]         | none     |
//! | [`certified_distance_by_span`] | none     |
//! | [`certified_distance_floor`]   | none     |
//! | [`SpanDistance`]               | none     |
//! | [`certified_hausdorff`]        | none     |
//! | [`interpolation_bound`]        | none     |
//!
//! [`certified_distance_by_span`] gives one bound per common span of the two curves (the
//! union of their breakpoints), so a caller can tell where they are far apart, for one where
//! to add knots; [`certified_distance`] is the largest of those bounds. Each span's bound is
//! formed from that span's own largest control point difference, with the same rounding
//! terms: addition and multiplication by a positive number round monotonically, so the
//! largest of the spans' bounds is, to the bit, the bound formed from the largest difference.
//! [`certified_distance_floor`] is what the rounding terms come to at the least for a curve,
//! whatever it is compared with: a tolerance below it is one no refinement reaches.
//!
//! Both curves are cut into Bézier pieces over the union of their breakpoints (and, for
//! [`certified_hausdorff`], the intervals' ends; [`Curve::refine`], [`Curve::decompose_bez`]) and each piece raised to the higher of the
//! two degrees ([`Curve::elevate_degree`], on a piece with no interior knot only the Bézier
//! elevation). On a common span the difference of two pieces of one degree is the Bézier
//! piece of the differences of their control points, which lies in their convex hull
//! (Farouki and Rajan 1987; Piegl and Tiller, *The NURBS Book*, 2nd ed., §5.6): at no
//! parameter of the span are the curves farther apart than the largest difference.
//!
//! Rounding (docs/definitions-and-certificates.md §4.4): every new control point of a knot
//! insertion is one convex combination of two points, its ratio a quotient of knot
//! differences and its complement one subtraction, so each insertion adds at most
//! `γ_12 M` per coordinate, `M` the net's largest coordinate (a convex combination neither
//! grows the coordinates nor the errors it is given); `I` insertions carry `γ_(12 (I + 1))`
//! of twice `M`. Both curves are first moved into their own frame (minus the first control
//! point of the first; each moved coordinate rounds once, `γ_2` of `M`), so `M` is their size
//! there, not their distance from the origin. The elevation of a piece by `t` forms each point as a convex combination of
//! at most `p + 1` points with coefficients that are quotients of binomials: `γ_(8 q)` of
//! `M`, `q` the degree reached. The norm of each difference is rounded up by `γ_8`, and a
//! coordinate error `e` moves a point by at most `2 e` (`√3 e`).
//!
//! [`interpolation_bound`] bounds how far a curve misses points it was fitted through at
//! their parameters: each point of the curve is evaluated (the basis functions of The NURBS
//! Book's A2.3 at order 0, the general basis whatever the knots, and their sum with the
//! control points: `γ_(12 p + 4)` of `M` per coordinate,
//! the count `eval::collapse` gives de Boor's `p` levels) and its computed distance from the
//! data point rounded up by `γ_8`. Every distance is a scaled norm (the components divided by
//! the largest before squaring), so a difference near the bottom of the floating range is not
//! lost to underflow.
//!
//! Deviations: none (no upstream counterpart). Non-rational 3D curves only, of degree 1 to
//! [`MAX_DEGREE`]; their knot vectors clamped, on one domain for [`certified_distance`] and
//! [`certified_distance_by_span`].

use crate::error::query::QueryFailure;
use crate::error::{Result, SolidError};
use crate::math::Vec3;
use crate::nurbs::crv_basic::Curve;
use crate::nurbs::knots::{Side, MAX_DEGREE};
use crate::nurbs::math::{gamma, CPoint, NOW, NOZ};

const OP: &str = "nurbs::crv_deviation::certified_distance";
const OP_BY_SPAN: &str = "nurbs::crv_deviation::certified_distance_by_span";
const OP_FLOOR: &str = "nurbs::crv_deviation::certified_distance_floor";
const OP_HAUSDORFF: &str = "nurbs::crv_deviation::certified_hausdorff";
const OP_FIT: &str = "nurbs::crv_deviation::interpolation_bound";

/// A bound `d` with `|c(u_k) - q_k| <= d` for every point `q_k` of `points` and its
/// parameter `u_k` of `params`, every rounding of computing it included (module docs): how
/// far the curve fitted through the points misses them.
///
/// # Errors
///
/// `InvalidInput` for a rational or 2D curve, a parameter count other than the points', or a
/// number not finite;
/// [`QueryFailure::BoundOverflows`] when the bound overflows the floating range; those of the
/// evaluation (a parameter outside the knots).
pub fn interpolation_bound(c: &Curve, params: &[f64], points: &[Vec3]) -> Result<f64> {
    if c.cpts().iter().any(|p| p.w != NOW || p.z == NOZ) {
        return Err(SolidError::invalid_input(OP_FIT, "a rational or 2D curve"));
    }
    if params.len() != points.len() {
        return Err(SolidError::invalid_input(
            OP_FIT,
            "one parameter per point needed",
        ));
    }
    // a NaN distance would be dropped by `f64::max`: every number is checked first
    if !shaped(c) {
        return Err(SolidError::invalid_input(
            OP_FIT,
            "a degree of 0 or past the most, or knots that do not fit the points",
        ));
    }
    if !finite(c)
        || !params.iter().all(|u| u.is_finite())
        || !points
            .iter()
            .all(|q| q.x.is_finite() && q.y.is_finite() && q.z.is_finite())
    {
        return Err(SolidError::invalid_input(OP_FIT, "numbers not finite"));
    }
    let size = largest_coordinate(c);
    let mut largest = 0.0_f64;
    for (&u, q) in params.iter().zip(points) {
        // the general basis (derivatives of order 0): the NLib `eval` keeps upstream's
        // clamped reading of a domain's ends, wrong on a periodic curve's
        let p = c
            .derivs(u, Side::Left, 0)?
            .first()
            .copied()
            .ok_or_else(|| SolidError::query(OP_FIT, QueryFailure::Defect { why: "the curve's evaluation of order 0 returned no point, though an evaluation that succeeds returns the point it is asked for" }))?;
        let d = norm_up(p.x - q.x, p.y - q.y, p.z - q.z)
            .ok_or_else(|| SolidError::query(OP_FIT, QueryFailure::BoundOverflows))?;
        largest = largest.max(d);
    }
    let eval_err = gamma(c.degree().saturating_mul(12).saturating_add(4)) * size;
    let bound = (largest + 2.0 * eval_err) * (1.0 + gamma(2));
    if !bound.is_finite() {
        return Err(SolidError::query(OP_FIT, QueryFailure::BoundOverflows));
    }
    Ok(bound)
}

/// A bound `d` with `|a(t) - b(t)| <= d` at every parameter `t` of the curves' common
/// domain, every rounding of computing it included: the largest distance between the
/// control points of their Bézier pieces raised to one degree over common spans (module
/// docs). A curve and itself, with a knot inserted or its degree raised, are within
/// rounding.
///
/// # Errors
///
/// `InvalidInput` for a rational or 2D curve, a number not finite, knots not clamped, or two
/// curves on different domains; [`QueryFailure::BoundOverflows`] when the bound overflows the
/// floating range; those of the refinement, the extraction and the elevation.
pub fn certified_distance(a: &Curve, b: &Curve) -> Result<f64> {
    // the largest of the spans' bounds: the bound of the largest difference, to the bit
    // (module docs)
    by_span(a, b, OP)?
        .iter()
        .map(|s| s.bound)
        .reduce(f64::max)
        .ok_or_else(|| SolidError::query(OP, QueryFailure::Defect { why: "the Bézier extraction refuses a curve without a span of non-zero length, so it gives at least one piece" }))
}

/// One common span of two curves and how far apart they are over it
/// ([`certified_distance_by_span`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpanDistance {
    /// Where the span starts.
    pub from: f64,
    /// Where the span ends.
    pub to: f64,
    /// A bound of `|a(t) - b(t)|` for every `t` of the span, every rounding included.
    pub bound: f64,
}

/// [`certified_distance`] span by span: for each common span of the two curves (the union of
/// their breakpoints), in order from the domain's start to its end, each once and without a
/// gap, a bound `d` with `|a(t) - b(t)| <= d` at every parameter `t` of the span, every
/// rounding of computing it included. Each span's bound is formed as [`certified_distance`]'s,
/// from the largest distance between the control points of that span's two Bézier pieces
/// raised to one degree (module docs); the largest of the bounds is [`certified_distance`].
///
/// # Errors
///
/// Those of [`certified_distance`]: `InvalidInput` for a rational or 2D curve, a number not
/// finite, knots not clamped, or two curves on different domains;
/// [`QueryFailure::BoundOverflows`] when a bound overflows the floating range; those of the
/// refinement, the extraction and the elevation.
pub fn certified_distance_by_span(a: &Curve, b: &Curve) -> Result<Vec<SpanDistance>> {
    by_span(a, b, OP_BY_SPAN)
}

/// A number that no bound of [`certified_distance`] for `a` and another curve, and no span's
/// bound of [`certified_distance_by_span`], is below, `a` being the first of the two: the
/// rounding the bounds count on `a`'s own size. A caller that refines a curve towards a
/// tolerance below it can stop, since no refinement brings a span's bound within it.
///
/// A bound is `(g + e) (1 + γ_2)`: `g` the span's largest difference, not negative, and `e`
/// twice the sum of the two curves' coordinate errors. Each coordinate error is at least
/// `γ_12` of twice the size (the term of a refinement that inserts no knot) plus `γ_2` of the
/// size (the move into the curves' own frame), and the size is at least the largest
/// coordinate of `a` in its own frame, whatever the other curve. The floor is that least
/// value, formed by the operations the bounds are formed by on numbers that are never larger:
/// each of them rounds monotonically, so no bound is below it, to the bit. A curve of one
/// span against itself has it as its bound.
///
/// # Errors
///
/// `InvalidInput` for a rational or 2D curve, a number not finite, or knots not clamped, as
/// [`certified_distance`] refuses them.
pub fn certified_distance_floor(a: &Curve) -> Result<f64> {
    check(a, OP_FLOOR)?;
    let Some(&c0) = a.cpts().first() else {
        return Err(SolidError::invalid_input(
            OP_FLOOR,
            "a curve without points",
        ));
    };
    // the largest coordinate of `a` in its own frame, each formed as `in_own_frame` forms it
    let size = a.cpts().iter().fold(0.0_f64, |m, p| {
        m.max((p.x - c0.x).abs())
            .max((p.y - c0.y).abs())
            .max((p.z - c0.z).abs())
    });
    // one curve's coordinate error where its refinement inserts no knot and nothing is raised
    let least = gamma(12) * 2.0 * size + gamma(2) * size;
    Ok(2.0 * (least + least) * (1.0 + gamma(2)))
}

/// The common spans of `a` and `b` with their bounds, the refusals named by `op`: the one
/// implementation behind [`certified_distance`] and [`certified_distance_by_span`]. Every
/// difference is computed before any bound, so the refusals come in the order they always
/// came.
fn by_span(a: &Curve, b: &Curve, op: &'static str) -> Result<Vec<SpanDistance>> {
    check(a, op)?;
    check(b, op)?;
    if a.knots().first() != b.knots().first() || a.knots().last() != b.knots().last() {
        return Err(SolidError::invalid_input(
            op,
            "the curves are not on one domain",
        ));
    }
    let (a_local, b_local) = in_own_frame(a, b, op)?;
    let (a, b) = (&a_local, &b_local);
    let q = a.degree().max(b.degree());
    let size = largest_coordinate(a).max(largest_coordinate(b));
    let moved = gamma(2) * size;
    let (pa, ea) = pieces(a, b, &[], q, size, op)?;
    let (pb, eb) = pieces(b, a, &[], q, size, op)?;
    let (ea, eb) = (ea + moved, eb + moved);
    let gaps = span_gaps(&pa, &pb, op)?;
    // one rounding term and one factor for every span, each formed as the whole curves'
    let err = 2.0 * (ea + eb);
    let grow = 1.0 + gamma(2);
    let mut spans = Vec::new();
    for (piece, gap) in pa.iter().zip(gaps) {
        let (Some(&from), Some(&to)) = (piece.knots().first(), piece.knots().last()) else {
            return Err(SolidError::query(
                op,
                QueryFailure::Defect {
                    why:
                        "a curve holds at least one knot, so a Bézier piece has a first and a last",
                },
            ));
        };
        let bound = (gap + err) * grow;
        if !bound.is_finite() {
            return Err(SolidError::query(op, QueryFailure::BoundOverflows));
        }
        spans.push(SpanDistance { from, to, bound });
    }
    Ok(spans)
}

/// A bound `d` such that every point of `a` over `ia` is within `d` of a point of `b` over
/// `ib` and every point of `b` over `ib` within `d` of a point of `a` over `ia` (their
/// Hausdorff distance), every rounding of computing it included. The intervals need not be
/// equal, nor the curves' domains: two edges whose ends differ in the last bits are bounded.
///
/// Over the parameters both intervals hold, `[c0, c1]`, the bound is [`certified_distance`]'s,
/// taken on the Bézier pieces of that common interval only (each curve is also cut at both
/// intervals' ends). A piece of one interval past the common one (`[ia_0, c0]`, say) lies in
/// the convex hull of its control points, so each of its points is within the largest
/// distance `s` of those from the curve's point at `c0`, which is within the common bound of
/// the other curve's point at `c0`, a point of the other edge: the bound is the common one
/// plus the largest such `s`. Each of the two points of an `s` carries the curve's coordinate
/// error (`4 e` more), and the four additions, three deep, and the product round (`γ_5`).
/// Without such a piece (equal intervals) the bound is the common one alone, as
/// [`certified_distance`] forms it: on the curves' whole common domain, the same number.
///
/// # Errors
///
/// Those of [`certified_distance`] but for the domains; `InvalidInput` for an interval with a
/// number not finite, reversed, or not inside its curve's domain, and for intervals that share
/// no more than a point.
pub fn certified_hausdorff(a: &Curve, ia: [f64; 2], b: &Curve, ib: [f64; 2]) -> Result<f64> {
    check(a, OP_HAUSDORFF)?;
    check(b, OP_HAUSDORFF)?;
    let inside = |c: &Curve, [lo, hi]: [f64; 2]| {
        lo.is_finite()
            && hi.is_finite()
            && lo <= hi
            && c.knots().first().is_some_and(|&k| k <= lo)
            && c.knots().last().is_some_and(|&k| hi <= k)
    };
    if !(inside(a, ia) && inside(b, ib)) {
        return Err(SolidError::invalid_input(
            OP_HAUSDORFF,
            "an interval not inside its curve's domain",
        ));
    }
    let (c0, c1) = (ia[0].max(ib[0]), ia[1].min(ib[1]));
    if c0 >= c1 {
        return Err(SolidError::invalid_input(
            OP_HAUSDORFF,
            "the intervals do not overlap",
        ));
    }
    let (a_local, b_local) = in_own_frame(a, b, OP_HAUSDORFF)?;
    let (a, b) = (&a_local, &b_local);
    let q = a.degree().max(b.degree());
    let size = largest_coordinate(a).max(largest_coordinate(b));
    let moved = gamma(2) * size;
    let ends = [ia[0], ia[1], ib[0], ib[1]];
    let (pa, ea) = pieces(a, b, &ends, q, size, OP_HAUSDORFF)?;
    let (pb, eb) = pieces(b, a, &ends, q, size, OP_HAUSDORFF)?;
    let (ea, eb) = (ea + moved, eb + moved);
    // the pieces over [lo, hi]; every interval end is a breakpoint of both curves' pieces
    let over = |p: &[Curve], lo: f64, hi: f64| -> Vec<Curve> {
        p.iter()
            .filter(|x| {
                x.knots().first().is_some_and(|&k| lo <= k)
                    && x.knots().last().is_some_and(|&k| k <= hi)
            })
            .cloned()
            .collect()
    };
    let (ca, cb) = (over(&pa, c0, c1), over(&pb, c0, c1));
    if ca.is_empty() {
        return Err(SolidError::query(OP_HAUSDORFF, QueryFailure::Defect { why: "every interval end is a breakpoint of both curves' pieces and the intervals overlap past a point, so a piece lies in their common interval" }));
    }
    let largest = largest_gap(&ca, &cb, OP_HAUSDORFF)?;
    // the largest distance of a piece past the common interval from the curve's point there,
    // `None` without such a piece
    let beyond = |p: &[Curve], common: &[Curve], [lo, hi]: [f64; 2]| -> Result<Option<f64>> {
        let first = common.first().and_then(|x| x.cpts().first());
        let last = common.last().and_then(|x| x.cpts().last());
        let (Some(&at_c0), Some(&at_c1)) = (first, last) else {
            return Err(SolidError::query(OP_HAUSDORFF, QueryFailure::Defect { why: "the common pieces were checked to pair up, and a Bézier piece of degree 1 or more has at least two control points" }));
        };
        let mut s = None;
        for (lo, hi, end) in [(lo, c0, at_c0), (c1, hi, at_c1)] {
            if lo >= hi {
                continue;
            }
            for r in over(p, lo, hi).iter().flat_map(Curve::cpts) {
                let d = norm_up(r.x - end.x, r.y - end.y, r.z - end.z)
                    .ok_or_else(|| SolidError::query(OP_HAUSDORFF, QueryFailure::BoundOverflows))?;
                s = Some(s.map_or(d, |m: f64| m.max(d)));
            }
        }
        Ok(s)
    };
    let bound = match (beyond(&pa, &ca, ia)?, beyond(&pb, &cb, ib)?) {
        (None, None) => (largest + 2.0 * (ea + eb)) * (1.0 + gamma(2)),
        (sa, sb) => {
            let sliver = sa.unwrap_or(0.0).max(sb.unwrap_or(0.0));
            let err = 2.0 * (ea + eb) + 4.0 * ea.max(eb);
            (largest + sliver + err) * (1.0 + gamma(5))
        }
    };
    if !bound.is_finite() {
        return Err(SolidError::query(
            OP_HAUSDORFF,
            QueryFailure::BoundOverflows,
        ));
    }
    Ok(bound)
}

/// `a` and `b` in their own frame: both moved by minus `a`'s first control point, so the
/// rounding counted on them follows their size, not their distance from the origin. The
/// difference of the two is the same in either frame; each moved coordinate rounds once.
fn in_own_frame(a: &Curve, b: &Curve, op: &'static str) -> Result<(Curve, Curve)> {
    let Some(&c0) = a.cpts().first() else {
        return Err(SolidError::invalid_input(op, "a curve without points"));
    };
    let local = |c: &Curve| -> Result<Curve> {
        let pw = c
            .cpts()
            .iter()
            .map(|p| CPoint::new(p.x - c0.x, p.y - c0.y, p.z - c0.z, NOW))
            .collect();
        Curve::new(pw, c.degree(), c.knots().to_vec())
    };
    Ok((local(a)?, local(b)?))
}

/// The largest distance between the control points of two lists of Bézier pieces of one
/// degree on the same spans (computed, each rounded up by `γ_8`): the largest of
/// `span_gaps`. Every distance is finite and not negative, so the largest of the spans'
/// largest is the largest of all, to the bit.
fn largest_gap(pa: &[Curve], pb: &[Curve], op: &'static str) -> Result<f64> {
    Ok(span_gaps(pa, pb, op)?.into_iter().fold(0.0_f64, f64::max))
}

/// For each pair of Bézier pieces of one degree on the same span, in order, the largest
/// distance between their control points (computed, each rounded up by `γ_8`).
fn span_gaps(pa: &[Curve], pb: &[Curve], op: &'static str) -> Result<Vec<f64>> {
    if pa.len() != pb.len() {
        return Err(SolidError::query(op, QueryFailure::Defect { why: "both curves are cut into Bézier pieces at the union of their breakpoints, so their pieces pair up span by span" }));
    }
    let mut gaps = Vec::new();
    for (x, y) in pa.iter().zip(pb) {
        if x.knots().first() != y.knots().first() || x.knots().last() != y.knots().last() {
            return Err(SolidError::query(op, QueryFailure::Defect { why: "both curves are cut into Bézier pieces at the union of their breakpoints, so their pieces pair up span by span" }));
        }
        if x.cpts().len() != y.cpts().len() {
            return Err(SolidError::query(op, QueryFailure::Defect { why: "both curves' pieces are raised to the higher of the two degrees, so paired pieces have as many control points" }));
        }
        let mut largest = 0.0_f64;
        for (p, r) in x.cpts().iter().zip(y.cpts()) {
            let d = norm_up(p.x - r.x, p.y - r.y, p.z - r.z)
                .ok_or_else(|| SolidError::query(op, QueryFailure::BoundOverflows))?;
            largest = largest.max(d);
        }
        gaps.push(largest);
    }
    Ok(gaps)
}

/// An upper bound of the length of the difference `(dx, dy, dz)` (each one subtraction),
/// every rounding included and nothing lost to underflow: the components are divided by the
/// largest before they are squared (each quotient rounds by `γ_1`, the squares, sums and
/// root by `γ_5`, the product by `γ_1`, the subtractions by `γ_1`: `γ_8` in all), and the
/// smallest subnormals a product with a subnormal largest can lose are added back. `None`
/// for a difference that overflows.
pub(crate) fn norm_up(dx: f64, dy: f64, dz: f64) -> Option<f64> {
    let s = dx.abs().max(dy.abs()).max(dz.abs());
    if !s.is_finite() {
        return None;
    }
    if s == 0.0 {
        return Some(0.0);
    }
    let (x, y, z) = (dx / s, dy / s, dz / s);
    let bound = s * (x * x + y * y + z * z).sqrt() * (1.0 + gamma(8)) + 4.0 * f64::from_bits(1);
    bound.is_finite().then_some(bound)
}

/// Whether `c`'s degree is one NLib takes (1 to [`MAX_DEGREE`]) and its knots fit its control
/// points (their count plus the degree plus one), checked before any arithmetic on the
/// degree.
fn shaped(c: &Curve) -> bool {
    let p = c.degree();
    (1..=MAX_DEGREE).contains(&p) && c.knots().len() == c.cpts().len() + p + 1
}

/// Whether every control point coordinate and knot of `c` is finite.
fn finite(c: &Curve) -> bool {
    c.cpts()
        .iter()
        .all(|p| p.x.is_finite() && p.y.is_finite() && p.z.is_finite())
        && c.knots().iter().all(|k| k.is_finite())
}

/// Refuses a curve the bound does not take: rational, 2D, with a number not finite, or with
/// knots not clamped.
fn check(c: &Curve, op: &'static str) -> Result<()> {
    if !finite(c) {
        return Err(SolidError::invalid_input(op, "numbers not finite"));
    }
    if !shaped(c) {
        return Err(SolidError::invalid_input(
            op,
            "a degree of 0 or past the most, or knots that do not fit the points",
        ));
    }
    if c.cpts().iter().any(|p| p.w != NOW) {
        return Err(SolidError::invalid_input(op, "a rational curve"));
    }
    if c.cpts().iter().any(|p| p.z == NOZ) {
        return Err(SolidError::invalid_input(op, "a 2D curve"));
    }
    let p = c.degree();
    let knots = c.knots();
    let flat =
        |run: Option<&[f64]>| run.is_some_and(|r| r.windows(2).all(|w| w.first() == w.get(1)));
    let last = knots.len().checked_sub(p + 1);
    if p == 0 || !flat(knots.get(..=p)) || !flat(last.and_then(|s| knots.get(s..))) {
        return Err(SolidError::invalid_input(op, "knots not clamped"));
    }
    Ok(())
}

/// The largest absolute coordinate of `c`'s control points.
fn largest_coordinate(c: &Curve) -> f64 {
    c.cpts().iter().fold(0.0_f64, |m, p| {
        m.max(p.x.abs()).max(p.y.abs()).max(p.z.abs())
    })
}

/// The Bézier pieces of `c` over the union of its breakpoints, `other`'s and `ends`, each
/// raised to degree `q`, and the error each of their coordinates may carry (module docs),
/// `size` the largest coordinate of both nets.
fn pieces(
    c: &Curve,
    other: &Curve,
    ends: &[f64],
    q: usize,
    size: f64,
    op: &'static str,
) -> Result<(Vec<Curve>, f64)> {
    let (Some(&lo), Some(&hi)) = (c.knots().first(), c.knots().last()) else {
        return Err(SolidError::invalid_input(op, "a curve without knots"));
    };
    // the breakpoints of `other` and the `ends` that `c` lacks, once each, in order
    let mut missing: Vec<f64> = other
        .knots()
        .iter()
        .chain(ends)
        .copied()
        .filter(|&u| u > lo && u < hi && !c.knots().contains(&u))
        .collect();
    missing.sort_by(f64::total_cmp);
    missing.dedup();
    let refined = if missing.is_empty() {
        c.clone()
    } else {
        c.refine(&missing)?
    };
    let p = c.degree();
    let pieces = refined.decompose_bez()?;
    // knots inserted: those of the pieces' joined knot vector, 2 (p + 1) + (s - 1) p, past c's
    let joined = pieces
        .len()
        .saturating_sub(1)
        .saturating_mul(p)
        .saturating_add(2 * (p + 1));
    let inserted = joined.saturating_sub(c.knots().len());
    let mut err = gamma(inserted.saturating_add(1).saturating_mul(12)) * 2.0 * size;
    let raise = q.saturating_sub(p);
    if raise == 0 {
        return Ok((pieces, err));
    }
    err += gamma(q.saturating_mul(8)) * (size + err);
    let raised = pieces
        .iter()
        .map(|piece| piece.elevate_degree(raise))
        .collect::<Result<Vec<_>>>()?;
    Ok((raised, err))
}

#[cfg(test)]
#[path = "crv_deviation_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
