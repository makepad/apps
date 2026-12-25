//! A loft section's runs of one drawn curve, each joined into one B-spline, and every column of
//! runs brought to one parameter and one knot vector for the skin.
//!
//! Upstream: none (not in SMLib). Replaces the forced first-section knots of SolidCraft's
//! `loft_section_curves` (`crates/kernel/src/smlib_sweeps.rs`) and the knot union of `unified`
//! (`crates/kernel/src/loft_rails.rs`), and holds the arithmetic of its `joined`, a sweep
//! profile's pieces of one curve as one B-spline ([`joined_pieces`]).
//!
//! | Rust              | Upstream |
//! |-------------------|----------|
//! | [`SectionCurve`]  | (none)   |
//! | [`WeightedCurve`] | (none)   |
//! | [`RunSection`]    | (none)   |
//! | [`SectionRun`]    | (none)   |
//! | [`loft_runs`]     | (none)   |
//! | [`unify_curves`]  | (none)   |
//! | [`joined_pieces`] | (none; SolidCraft's `joined`) |
//!
//! **Runs.** A loft's result depends on the curves as they were drawn, not on how a curve is
//! stored: the pieces of one sketch curve (the spans of a fit point spline, the knot spans of a
//! control point spline, the quarters of an ellipse) are one curve for the loft. The caller says
//! which neighbouring pieces of a section come from one drawn curve ([`RunSection::joins`]); a
//! section is cut into runs where they do not, and at corners (the tangent turns by more than the
//! kernel's angular zero, [`EFF_ZERO_RAD`](crate::math::EFF_ZERO_RAD)). Runs pair in order
//! across the sections. Open
//! sections with fewer runs have their longest run cut in half until the counts match (the rule
//! the pieces had before, now on runs).
//!
//! **One curve per run.** A run's pieces are joined into one B-spline whose span widths keep the
//! speed through each joint: `h[k+1] = h[k] |C'[k+1](0)| / |C'[k](1)|`. That is chord length for a
//! fit point spline and the original knots for a control point spline. The curve is exact: its
//! Bézier spans are the pieces' own, joined first on knots of full multiplicity, and each joint
//! knot is then removed as often as the removal is certified to move the curve by no more than
//! rounding ([`REMOVAL`]), so a fit point spline's joints become simple knots again.
//!
//! **One parameter per column.** The runs of a column are brought to `[0, 1]` and onto one knot
//! vector. Where sections nearly agree (their joint knots fall within [`super::ONE_DERIVATIVE`]
//! of each other, or so close that the control points between them would be nearer than the
//! kernel holds points apart, [`MIN_CONTROL_GAP`]), the sections share one knot, at the mean of
//! theirs: each moves its knot there by giving its two spans new widths. That leaves every curve
//! exactly as it was (its spans are Béziers of their own between knots of full multiplicity) and
//! turns the joint from C1 into G1 by the knots' tiny difference, where two knots a breath apart
//! would put control points a breath apart. Sections whose ratios agree (one outline at several
//! sizes) are the case where all knots are shared.
//!
//! **Tangent joints.** The skin is tangent across a joint between the sections only where every
//! section has the same speed ratio there and the same `w'/w(+) − ratio · w'/w(−)`. Where two or
//! more sections are tangent at a joint between runs (two separately drawn curves) but they
//! differ, each of those sections' runs either side are reparametrised exactly to one ratio and
//! their weights made stationary at the joint, a section with a corner there left as it is; where a rational run's spans meet C1 in space but its weight's
//! rate jumps (an ellipse's quarters) unlike the other sections', its weight is made stationary
//! there too. Both are one composition `D^p · C(N / D)` of each run, to twice its degree
//! ([`smooth_joints`]); a joint that cannot be certified stays creased, as before.
//!
//! Deviations: none. Sizes are bounded by [`MAX_DEGREE`] and [`MAX_SPANS`].

use crate::error::{Result, SolidError};
use crate::math::{det, Vec3};
use crate::nurbs::crv_basic::Curve as NCurve;
use crate::nurbs::math::{CPoint, NOW};

use super::{GAUSS_8, ONE_DERIVATIVE};

const OP: &str = "sweep::loft_sections::runs";

/// The highest degree a section curve may have.
pub const MAX_DEGREE: usize = 25;
/// The most Bézier spans the curves of one section may have in all.
pub const MAX_SPANS: usize = 100_000;
/// How many times the shared-knot merge of a column repeats at most ([`unify_column`]).
const SHARE_PASSES: usize = 16;
/// The kernel's least distance between two control points it holds apart (its check of a
/// surface's control net refuses closer ones): knots of two sections closer than would put their
/// control points this near share one knot.
pub const MIN_CONTROL_GAP: f64 = 1e-6;
/// How far, in units of the last place of the curve's largest coordinate, a joint knot's removal
/// may move the curve: rounding, as the compact fit spline's certificate allows
/// (`curve::fit_projection`).
pub const REMOVAL: f64 = 128.0;

/// An exact curve of a loft section: its degree, its clamped knots and its homogeneous control
/// points `[w x, w y, w z, w]` (`w` positive, 1 for a polynomial curve).
#[derive(Clone, Debug, PartialEq)]
pub struct SectionCurve {
    /// The degree (1 to [`MAX_DEGREE`]).
    pub degree: usize,
    /// The knots, clamped: `points.len() + degree + 1` of them.
    pub knots: Vec<f64>,
    /// The homogeneous control points.
    pub points: Vec<[f64; 4]>,
}

/// A curve as a sweep's profile gives it: its degree, its clamped knots and its control points
/// beside their weights, `[x, y, z, w]` (not homogeneous; `w` positive).
#[derive(Clone, Debug, PartialEq)]
pub struct WeightedCurve {
    /// The degree.
    pub degree: usize,
    /// The knots, clamped: `points.len() + degree + 1` of them.
    pub knots: Vec<f64>,
    /// The control points with their weights.
    pub points: Vec<[f64; 4]>,
}

/// A loft section as its pieces, end to end, and which of them come from one drawn curve.
#[derive(Clone, Debug)]
pub struct RunSection {
    /// The pieces in the order the loft takes them.
    pub pieces: Vec<SectionCurve>,
    /// `joins[i]`: piece `i` comes from the same drawn curve as piece `i - 1` (for a closed
    /// section, piece 0 as the last). A missing entry is `false`; `joins[0]` of an open section is
    /// not read.
    pub joins: Vec<bool>,
}

/// A run of a section as the skin takes it.
#[derive(Clone, Debug, PartialEq)]
pub struct SectionRun {
    /// The run as one curve, on `[0, 1]`; in a column with a joined run, every section's on the
    /// same degree and knots.
    pub curve: SectionCurve,
    /// The section's pieces the run covers, in order.
    pub pieces: Vec<usize>,
    /// The piece the run is, unchanged, where it is one piece left as given (not cut in half and
    /// in a column of single pieces): the caller may keep its own form of that piece.
    pub given: Option<usize>,
}

fn invalid(reason: &'static str) -> SolidError {
    SolidError::invalid_input(OP, reason)
}

/// A step that cannot fail on checked input (an internal failure, not the input's).
fn failed(reason: &'static str) -> SolidError {
    SolidError::PortInvariant {
        operation: OP,
        reason,
    }
}

type H = [f64; 4];

fn lerp(a: H, b: H, t: f64) -> H {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
        a[3] + (b[3] - a[3]) * t,
    ]
}

fn scaled(a: H, s: f64) -> H {
    [a[0] * s, a[1] * s, a[2] * s, a[3] * s]
}

fn point(h: H) -> Vec3 {
    Vec3::new(h[0] / h[3], h[1] / h[3], h[2] / h[3])
}

fn finite3(v: Vec3) -> bool {
    v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
}

/// A chain of Bézier spans of one degree, end to end, each over its width of the chain's
/// parameter: what a run is joined from.
#[derive(Clone, Debug)]
struct Chain {
    degree: usize,
    /// Each span's homogeneous control points (`degree + 1`), each starting with the last of the
    /// span before.
    spans: Vec<Vec<H>>,
    widths: Vec<f64>,
    pieces: Vec<usize>,
    given: Option<usize>,
    /// Joined from more than one piece (or a half of such a run).
    joined: bool,
}

/// Checks a section curve: degree, counts, clamped non-decreasing finite knots with a span,
/// finite points and positive finite weights.
pub(crate) fn check(c: &SectionCurve) -> Result<()> {
    let p = c.degree;
    let n = c.points.len();
    if !(1..=MAX_DEGREE).contains(&p) || n <= p || n > MAX_SPANS || c.knots.len() != n + p + 1 {
        return Err(invalid(
            "a loft section curve's degree, points and knots do not agree",
        ));
    }
    if c.knots.iter().any(|u| !u.is_finite())
        || c.knots
            .iter()
            .zip(c.knots.iter().skip(1))
            .any(|(a, b)| b < a)
    {
        return Err(invalid(
            "a loft section curve's knots are not finite and increasing",
        ));
    }
    let (Some(&a), Some(&b)) = (c.knots.get(p), c.knots.get(n)) else {
        return Err(invalid("a loft section curve's knots do not span"));
    };
    let clamped =
        c.knots.iter().take(p + 1).all(|u| *u == a) && c.knots.iter().skip(n).all(|u| *u == b);
    if !(b > a) || !clamped {
        return Err(invalid(
            "a loft section curve's knots are not clamped round a span",
        ));
    }
    if interior(p, &c.knots).iter().any(|(_, m)| *m > p) {
        return Err(invalid(
            "a loft section curve has an inner knot more often than its degree",
        ));
    }
    if c.points
        .iter()
        .any(|h| !h.iter().all(|x| x.is_finite()) || !(h[3] > 0.0))
    {
        return Err(invalid(
            "a loft section curve's points are not finite or its weights not positive",
        ));
    }
    Ok(())
}

/// The knots and points of `(knots, points)` of degree `p` with `u` inserted once (Boehm), for
/// `u` strictly inside the curve's range.
fn insert(p: usize, knots: &[f64], points: &[H], u: f64) -> Result<(Vec<f64>, Vec<H>)> {
    let bad = || failed("a knot cannot be inserted");
    // The span: the last k with knots[k] <= u, below the end's knots.
    let k = knots.iter().rposition(|x| *x <= u).ok_or_else(bad)?;
    if k < p || k + 1 >= knots.len() || k >= points.len() {
        return Err(bad());
    }
    let mut out: Vec<H> = Vec::new();
    for i in 0..=points.len() {
        let q = if i + p <= k {
            *points.get(i).ok_or_else(bad)?
        } else if i > k {
            *points.get(i - 1).ok_or_else(bad)?
        } else {
            let (Some(&ui), Some(&uip)) = (knots.get(i), knots.get(i + p)) else {
                return Err(bad());
            };
            let alpha = (u - ui) / (uip - ui);
            let (Some(&a), Some(&b)) = (points.get(i - 1), points.get(i)) else {
                return Err(bad());
            };
            if !alpha.is_finite() {
                return Err(bad());
            }
            lerp(a, b, alpha)
        };
        out.push(q);
    }
    let mut kn = knots.to_vec();
    kn.splice((k + 1)..=k, [u]);
    Ok((kn, out))
}

/// The distinct interior knots of a clamped knot vector of degree `p` with their multiplicities.
fn interior(p: usize, knots: &[f64]) -> Vec<(f64, usize)> {
    let n = knots.len().saturating_sub(p + 1);
    let mut out: Vec<(f64, usize)> = Vec::new();
    for &u in knots.iter().take(n).skip(p + 1) {
        match out.last_mut() {
            Some(last) if last.0 == u => last.1 += 1,
            _ => out.push((u, 1)),
        }
    }
    out
}

/// A checked section curve's Bézier spans and their widths (its knot spans).
fn beziers(c: &SectionCurve) -> Result<(Vec<Vec<H>>, Vec<f64>)> {
    check(c)?;
    let p = c.degree;
    let (mut knots, mut points) = (c.knots.clone(), c.points.clone());
    for (u, m) in interior(p, &c.knots) {
        for _ in m..p {
            (knots, points) = insert(p, &knots, &points, u)?;
        }
    }
    let mut breaks: Vec<f64> = Vec::new();
    for &u in knots.iter().skip(p).take(knots.len().saturating_sub(2 * p)) {
        if breaks.last() != Some(&u) {
            breaks.push(u);
        }
    }
    let widths: Vec<f64> = breaks
        .iter()
        .zip(breaks.iter().skip(1))
        .map(|(a, b)| b - a)
        .collect();
    let spans: Vec<Vec<H>> = (0..widths.len())
        .map(|j| {
            points
                .iter()
                .skip(j * p)
                .take(p + 1)
                .copied()
                .collect::<Vec<H>>()
        })
        .collect();
    if spans.iter().any(|s| s.len() != p + 1) || spans.len() > MAX_SPANS {
        return Err(failed("a loft section curve's spans do not decompose"));
    }
    Ok((spans, widths))
}

/// A Bézier span's control points one degree higher, the same curve.
fn elevated(span: &[H]) -> Vec<H> {
    let p = span.len().saturating_sub(1);
    let at = |i: usize| span.get(i).copied().unwrap_or([0.0; 4]);
    (0..=p + 1)
        .map(|i| {
            let a = i as f64 / (p + 1) as f64;
            let before = if i == 0 {
                [0.0; 4]
            } else {
                scaled(at(i - 1), a)
            };
            let here = if i > p {
                [0.0; 4]
            } else {
                scaled(at(i), 1.0 - a)
            };
            [
                before[0] + here[0],
                before[1] + here[1],
                before[2] + here[2],
                before[3] + here[3],
            ]
        })
        .collect()
}

/// A rational Bézier span's derivative (in space) at its start or end, on a span of width 1.
fn end_derivative(span: &[H], at_end: bool) -> Option<Vec3> {
    let p = span.len().checked_sub(1)?;
    let (a, b) = if at_end {
        (*span.get(p.checked_sub(1)?)?, *span.get(p)?)
    } else {
        (*span.first()?, *span.get(1)?)
    };
    // d (w1 / w0) (P1 - P0) at the start, d (w[d-1] / w[d]) (P[d] - P[d-1]) at the end.
    let d = if at_end {
        (point(b) - point(a)) * (a[3] / b[3])
    } else {
        (point(b) - point(a)) * (b[3] / a[3])
    };
    let d = d * p as f64;
    finite3(d).then_some(d)
}

/// Whether two derivatives meet without a corner (the kernel's, which its skin ends share).
pub(crate) use crate::sweep::skin_ends::smooth;

/// Whether the section curve `next` carries on `prev` without a corner, `prev`'s end where
/// `next` starts.
pub fn carries_on(prev: &SectionCurve, next: &SectionCurve) -> bool {
    let (Ok((a, _)), Ok((b, _))) = (beziers(prev), beziers(next)) else {
        return false;
    };
    match (
        a.last().and_then(|s| end_derivative(s, true)),
        b.first().and_then(|s| end_derivative(s, false)),
    ) {
        (Some(x), Some(y)) => smooth(x, y),
        _ => false,
    }
}

/// The pieces `run` of `section` joined into one chain: each piece's spans at its own knot
/// widths, scaled so the speed through each joint is the same on both sides, and the next
/// piece's weights scaled (the same curve) to meet the weight the one before ends with.
fn chain(section: &RunSection, run: &[usize]) -> Result<Chain> {
    let mut parts: Vec<(Vec<Vec<H>>, Vec<f64>)> = Vec::new();
    for &i in run {
        parts.push(beziers(
            section
                .pieces
                .get(i)
                .ok_or_else(|| invalid("a run's piece is missing"))?,
        )?);
    }
    let degree = parts
        .iter()
        .flat_map(|(s, _)| s.iter().map(|x| x.len().saturating_sub(1)))
        .max()
        .unwrap_or(1);
    let mut spans: Vec<Vec<H>> = Vec::new();
    let mut widths: Vec<f64> = Vec::new();
    for (k, (part, own)) in parts.into_iter().enumerate() {
        let mut part: Vec<Vec<H>> = part
            .into_iter()
            .map(|mut s| {
                while s.len() < degree + 1 {
                    s = elevated(&s);
                }
                s
            })
            .collect();
        let total: f64 = own.iter().sum();
        let mut scale = 1.0 / total;
        if k > 0 {
            let (Some(last), Some(&width)) = (
                spans.last().and_then(|s: &Vec<H>| s.last().copied()),
                widths.last(),
            ) else {
                return Err(failed("a run's joint"));
            };
            let prev = spans
                .last()
                .and_then(|s| end_derivative(s, true))
                .map(|d| d * (1.0 / width));
            let first_width = own.first().copied().unwrap_or(1.0);
            let next = part
                .first()
                .and_then(|s| end_derivative(s, false))
                .map(|d| d * (1.0 / first_width));
            // On widths `scale` times its own, the next piece leaves at `next / scale`: as the one
            // before arrives, `|prev|`.
            // A joint with no speed on a side (a cusp halved) keeps the width the span before had.
            scale = match (prev, next) {
                (Some(a), Some(b)) if a.length() > 0.0 && b.length() > 0.0 => {
                    b.length() / a.length()
                }
                _ => width / first_width,
            };
            let w = part.first().and_then(|s| s.first()).map_or(1.0, |h| h[3]);
            let ratio = last[3] / w;
            if !(ratio.is_finite() && ratio > 0.0) {
                return Err(failed("a run's joint weights"));
            }
            for s in &mut part {
                for h in s.iter_mut() {
                    *h = scaled(*h, ratio);
                }
                // The joint point once: the one the run ends with.
            }
            if let Some(h) = part.first_mut().and_then(|s| s.first_mut()) {
                *h = last;
            }
        }
        if !(scale.is_finite() && scale > 0.0) {
            return Err(failed("a run's widths"));
        }
        widths.extend(own.iter().map(|w| w * scale));
        spans.extend(part);
    }
    if spans.len() > MAX_SPANS || widths.iter().any(|w| !(w.is_finite() && *w > 0.0)) {
        return Err(invalid("a run's spans have no width or are too many"));
    }
    Ok(Chain {
        degree,
        spans,
        widths,
        pieces: run.to_vec(),
        given: None,
        joined: run.len() > 1,
    })
}

/// `w'/w` of a Bézier span at its start or end, on its own width 1.
fn weight_slope(span: &[H], at_end: bool) -> Option<f64> {
    let p = span.len().checked_sub(1)?;
    let (h, other) = if at_end {
        (*span.get(p)?, *span.get(p.checked_sub(1)?)?)
    } else {
        (*span.first()?, *span.get(1)?)
    };
    let d = if at_end {
        h[3] - other[3]
    } else {
        other[3] - h[3]
    };
    Some(p as f64 * d / h[3])
}

/// A chain's length (8-point Gauss-Legendre on each span).
fn length(c: &Chain) -> f64 {
    let mut total = 0.0;
    for s in &c.spans {
        for (x, wt) in GAUSS_8 {
            total += wt * 0.5 * speed(s, 0.5 * (x + 1.0));
        }
    }
    total
}

/// A Bézier span's speed at `t` (on its own width 1), from the legs of de Casteljau's
/// construction on the homogeneous points: the sub-span after `t` leaves its start with
/// `p (w1 / w0) (P1 - P0) / (1 - t)`, the one before arrives with `p (w[p-1] / w[p]) (P[p] -
/// P[p-1]) / t`.
fn speed(s: &[H], t: f64) -> f64 {
    let (left, right) = split(s, t);
    let p = s.len().saturating_sub(1) as f64;
    let Some(m) = right.first().copied() else {
        return 0.0;
    };
    let d = if t < 0.5 {
        let Some(b) = right.get(1).copied() else {
            return 0.0;
        };
        (point(b) - point(m)) * (b[3] / m[3] * p / (1.0 - t))
    } else {
        let Some(a) = left.iter().rev().nth(1).copied() else {
            return 0.0;
        };
        (point(m) - point(a)) * (a[3] / m[3] * p / t)
    };
    let v = d.length();
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

/// A Bézier span split at `t` by de Casteljau's construction on its homogeneous points.
fn split(s: &[H], t: f64) -> (Vec<H>, Vec<H>) {
    let mut row: Vec<H> = s.to_vec();
    let (mut left, mut right) = (Vec::new(), Vec::new());
    while let (Some(first), Some(last)) = (row.first().copied(), row.last().copied()) {
        left.push(first);
        right.push(last);
        row = row
            .iter()
            .zip(row.iter().skip(1))
            .map(|(a, b)| lerp(*a, *b, t))
            .collect();
    }
    right.reverse();
    (left, right)
}

/// A chain cut in half at the middle of its parameter.
fn halves(c: &Chain) -> Result<(Chain, Chain)> {
    let total: f64 = c.widths.iter().sum();
    let mid = 0.5 * total;
    let mut before = 0.0;
    let mut a = Chain {
        spans: Vec::new(),
        widths: Vec::new(),
        given: None,
        ..c.clone()
    };
    let mut b = a.clone();
    for (s, &w) in c.spans.iter().zip(&c.widths) {
        let after = before + w;
        if after <= mid {
            a.spans.push(s.clone());
            a.widths.push(w);
        } else if before >= mid {
            b.spans.push(s.clone());
            b.widths.push(w);
        } else {
            let t = (mid - before) / w;
            let (l, r) = split(s, t);
            a.spans.push(l);
            a.widths.push(mid - before);
            b.spans.push(r);
            b.widths.push(after - mid);
        }
        before = after;
    }
    if a.spans.is_empty() || b.spans.is_empty() {
        return Err(failed("a run cannot be cut in half"));
    }
    Ok((a, b))
}

/// The chain of a section curve on its own knots.
fn chain_of(c: &SectionCurve) -> Result<Chain> {
    let (spans, widths) = beziers(c)?;
    Ok(Chain {
        degree: c.degree,
        spans,
        widths,
        pieces: Vec::new(),
        given: None,
        joined: true,
    })
}

/// A chain's B-spline at the breaks `breaks` (its interior knots, one per joint, increasing in
/// (0, 1)): knots of full multiplicity, then each joint knot removed as often as is certified to
/// move the curve by rounding at most ([`REMOVAL`]).
fn bspline(c: &Chain, breaks: &[f64]) -> Result<SectionCurve> {
    simplified(&full(c, breaks)?, breaks)
}

/// A chain's B-spline on knots of full multiplicity at the breaks `breaks` (increasing in
/// (0, 1)), from 0 to 1: its spans' own control points.
fn full(c: &Chain, breaks: &[f64]) -> Result<SectionCurve> {
    let p = c.degree;
    if breaks.len() + 1 != c.spans.len() {
        return Err(failed("a run's breaks"));
    }
    let mut points: Vec<H> = Vec::new();
    for (j, s) in c.spans.iter().enumerate() {
        points.extend(s.iter().skip(usize::from(j > 0)).copied());
    }
    let mut knots = vec![0.0; p + 1];
    for &u in breaks {
        knots.extend(std::iter::repeat_n(u, p));
    }
    knots.extend(std::iter::repeat_n(1.0, p + 1));
    let out = SectionCurve {
        degree: p,
        knots,
        points,
    };
    check(&out)?;
    Ok(out)
}

/// Bézier pieces of one degree, each its `degree + 1` control points beside their weights
/// (`[x, y, z, w]`), each starting where the one before ends, as the one B-spline they are,
/// exactly: their control points in a row, each joint once (the point the piece before ends
/// with), on knots repeated the degree times at each joint. A rational piece's weights are scaled
/// (which leaves it the same curve) to meet the weight the piece before ends with; its points stay
/// as given. The first piece spans a width of 1, each next one the width that keeps the speed
/// through the joint the same on both sides, so the pieces of one curve meeting tangentially (an
/// ellipse's quarters, a spline's spans) join with a continuous first derivative. After a joint
/// with no speed on a side (a cusp halved) the next piece spans 1.
///
/// A sweep profile's pieces in the profile's own form; a loft's runs are joined in homogeneous
/// points, raised to one degree and freed of the knots they need not repeat ([`loft_runs`]).
///
/// # Errors
/// [`SolidError::InvalidInput`] for no pieces, a piece of degree 0 or with other than
/// `degree + 1` points, pieces of different degrees, or a joint whose weights do not meet at a
/// positive finite ratio.
pub fn joined_pieces(pieces: &[(usize, &[[f64; 4]])]) -> Result<WeightedCurve> {
    let not_one = || invalid("the pieces of one curve are not Béziers of one degree");
    let xyz = |q: &[f64; 4]| Vec3::new(q[0], q[1], q[2]);
    let mut degree = None;
    let mut points: Vec<[f64; 4]> = Vec::new();
    let mut knots = Vec::new();
    // The knot at the last joint, and the width of the span before it.
    let (mut at, mut span) = (0.0, 1.0);
    for &(d, ps) in pieces {
        if degree.is_some_and(|p| p != d) || ps.len().checked_sub(1) != Some(d) || d == 0 {
            return Err(not_one());
        }
        degree = Some(d);
        let (Some(first), Some(second)) = (ps.first(), ps.get(1)) else {
            return Err(not_one());
        };
        let (Some(last), Some(before)) = (
            points.last(),
            points.len().checked_sub(2).and_then(|i| points.get(i)),
        ) else {
            points.extend(ps.iter().copied());
            knots.extend(std::iter::repeat_n(0.0, ps.len()));
            continue;
        };
        let scale = last[3] / first[3];
        if !(scale.is_finite() && scale > 0.0) {
            return Err(not_one());
        }
        // The derivative of a rational Bézier on a span of width h at its end is
        // d (w[d-1] / w[d]) (P[d] - P[d-1]) / h, at its start d (w[1] / w[0]) (P[1] - P[0]) / h;
        // the degree, the same on both sides, is left out of their ratio.
        let ending = (xyz(last) - xyz(before)) * (before[3] / last[3]) * (1.0 / span);
        let starting = (xyz(second) - xyz(first)) * (second[3] / first[3]);
        let next = starting.length() / ending.length();
        at += span;
        span = if next.is_finite() && next > 0.0 {
            next
        } else {
            1.0
        };
        points.extend(ps.iter().skip(1).map(|q| [q[0], q[1], q[2], q[3] * scale]));
        knots.extend(std::iter::repeat_n(at, d));
    }
    let degree = degree.ok_or_else(not_one)?;
    knots.extend(std::iter::repeat_n(at + span, degree + 1));
    Ok(WeightedCurve {
        degree,
        knots,
        points,
    })
}

/// Rational Bézier pieces of any degrees, each its homogeneous control points (`[x·w, y·w, z·w,
/// w]`), end to end, as the one B-spline they are, exactly: each raised to the highest degree
/// among them (the same curve), then joined as [`joined_pieces`] joins pieces of one degree. A
/// matched piece of a loft section that runs across spans of several kinds (a line into an arc)
/// so becomes one curve.
///
/// # Errors
/// [`SolidError::InvalidInput`] for no pieces, a piece of no degree, above [`MAX_DEGREE`], with a
/// coordinate that is not finite or a weight that is not positive and finite, a joint whose
/// weights do not meet at a positive finite ratio, weights scaled at the joints past the range
/// of the numbers, or a piece whose knot span rounding closes (a width too small beside the
/// knot before it).
pub fn joined_any_degree(pieces: &[Vec<[f64; 4]>]) -> Result<WeightedCurve> {
    let bad = || invalid("the pieces of one curve are not rational Béziers");
    let top = pieces
        .iter()
        .map(|p| p.len().checked_sub(1))
        .try_fold(0, |m, d| {
            d.filter(|d| (1..=MAX_DEGREE).contains(d)).map(|d| m.max(d))
        })
        .ok_or_else(bad)?;
    let mut raised: Vec<Vec<[f64; 4]>> = Vec::new();
    for p in pieces {
        if p.iter()
            .any(|h| !(h.iter().all(|v| v.is_finite()) && h[3] > 0.0))
        {
            return Err(bad());
        }
        let mut h: Vec<H> = p.clone();
        while h.len() < top + 1 {
            h = elevated(&h);
        }
        raised.push(
            h.iter()
                .map(|q| [q[0] / q[3], q[1] / q[3], q[2] / q[3], q[3]])
                .collect(),
        );
    }
    let given: Vec<(usize, &[[f64; 4]])> = raised.iter().map(|p| (top, p.as_slice())).collect();
    let joined = joined_pieces(&given)?;
    // A weight scaled to meet the one before can leave the range of the numbers.
    if joined
        .points
        .iter()
        .any(|q| !(q.iter().all(|v| v.is_finite()) && q[3] > 0.0))
    {
        return Err(invalid(
            "the joined curve's points or weights are not finite",
        ));
    }
    // Each piece spans a width the joint before it sets, and a knot far out can leave too
    // little room for the next width to move it: every piece must still have a knot span.
    let mut breaks = joined.knots.clone();
    breaks.dedup();
    if breaks.len() != pieces.len() + 1 || !breaks.iter().all(|k| k.is_finite()) {
        return Err(invalid(
            "the joined curve's pieces do not each have a knot span of their own",
        ));
    }
    Ok(joined)
}

/// `c` with each knot of `breaks` removed as often as [`REMOVAL`] certifies.
fn simplified(c: &SectionCurve, breaks: &[f64]) -> Result<SectionCurve> {
    if breaks.is_empty() {
        return Ok(c.clone());
    }
    let polynomial = c.points.iter().all(|h| h[3] == 1.0);
    let size = c.points.iter().map(|h| point(*h)).fold(1.0_f64, |m, q| {
        m.max(q.x.abs()).max(q.y.abs()).max(q.z.abs())
    });
    let tol = REMOVAL * f64::EPSILON * size;
    let cpts: Vec<CPoint> = c
        .points
        .iter()
        .map(|h| {
            if polynomial {
                CPoint {
                    x: h[0],
                    y: h[1],
                    z: h[2],
                    w: NOW,
                }
            } else {
                CPoint {
                    x: h[0],
                    y: h[1],
                    z: h[2],
                    w: h[3],
                }
            }
        })
        .collect();
    let mut curve = NCurve::new(cpts, c.degree, c.knots.clone())?;
    for &u in breaks {
        let removal = curve.remove_knot(u, c.degree, tol)?;
        if removal.removed > 0 {
            let mut done = removal.curve;
            done.compress();
            curve = done;
        }
    }
    let (n, m) = (curve.n(), curve.m());
    let points: Vec<H> = curve
        .cpts()
        .iter()
        .take(n + 1)
        .map(|q| {
            if polynomial {
                [q.x, q.y, q.z, 1.0]
            } else {
                [q.x, q.y, q.z, q.w]
            }
        })
        .collect();
    let knots: Vec<f64> = curve.knots().iter().take(m + 1).copied().collect();
    let out = SectionCurve {
        degree: c.degree,
        knots,
        points,
    };
    check(&out)?;
    Ok(out)
}

/// The curves of one column of chains on one degree and one knot vector over `[0, 1]`, sharing
/// a knot where the sections nearly agree (see the module notes).
fn unify_column(chains: &[Chain]) -> Result<Vec<SectionCurve>> {
    let p = chains.iter().map(|c| c.degree).max().unwrap_or(1);
    let mut chains: Vec<Chain> = chains.to_vec();
    for c in &mut chains {
        for s in &mut c.spans {
            while s.len() < p + 1 {
                *s = elevated(s);
            }
        }
        c.degree = p;
    }
    // Each chain's breaks on [0, 1].
    let breaks: Vec<Vec<f64>> = chains
        .iter()
        .map(|c| {
            let total: f64 = c.widths.iter().sum();
            let mut at = 0.0;
            c.widths
                .iter()
                .take(c.widths.len().saturating_sub(1))
                .map(|w| {
                    at += w;
                    at / total
                })
                .collect()
        })
        .collect();
    // A break its chain's own curve does not need (a cut matching the sections made where nothing
    // was drawn) is removed from that curve below; it takes no part in the sharing, which would
    // move it off the point where it is removable and so keep it as a knot line (#25995).
    let mut needed: Vec<Vec<bool>> = Vec::new();
    for (c, b) in chains.iter().zip(&breaks) {
        let own = bspline(c, b)?;
        needed.push(b.iter().map(|u| own.knots.contains(u)).collect());
    }
    let shortest = chains.iter().map(length).fold(f64::INFINITY, f64::min);
    let near = if shortest.is_finite() && shortest > 0.0 {
        ONE_DERIVATIVE.max(MIN_CONTROL_GAP * p as f64 / shortest)
    } else {
        ONE_DERIVATIVE
    };
    // Every break with its chain and index, in order; runs of breaks of different sections within
    // `near` of the first of them share their mean. Merged means can come within `near` of the
    // next run's: the passes repeat until nothing moves (a fixed number at most, as two knots of
    // one section within `near` of each other are never merged).
    let mut moved = breaks.clone();
    for _ in 0..SHARE_PASSES {
        let mut all: Vec<(f64, usize, usize)> = moved
            .iter()
            .enumerate()
            .flat_map(|(s, b)| b.iter().enumerate().map(move |(i, u)| (*u, s, i)))
            .filter(|(_, s, i)| {
                needed
                    .get(*s)
                    .and_then(|n| n.get(*i))
                    .copied()
                    .unwrap_or(true)
            })
            .collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut changed = false;
        let mut k = 0;
        while k < all.len() {
            let Some(&(first, s0, i0)) = all.get(k) else {
                break;
            };
            let mut members: Vec<(usize, usize, f64)> = vec![(s0, i0, first)];
            let mut j = k + 1;
            while let Some(&(u, s, i)) = all.get(j) {
                if u - first > near || members.iter().any(|m| m.0 == s) {
                    break;
                }
                members.push((s, i, u));
                j += 1;
            }
            if members.len() > 1 {
                let mean = members.iter().map(|m| m.2).sum::<f64>() / members.len() as f64;
                for (s, i, _) in &members {
                    if let Some(x) = moved.get_mut(*s).and_then(|b| b.get_mut(*i)) {
                        changed |= *x != mean;
                        *x = mean;
                    }
                }
            }
            k = j;
        }
        if !changed {
            break;
        }
    }
    for ((m, b), n) in moved.iter_mut().zip(&breaks).zip(&needed) {
        carry_unneeded(m, b, n);
    }
    let mut curves: Vec<SectionCurve> = Vec::new();
    for (c, b) in chains.iter().zip(&moved) {
        if b.iter().any(|u| !(*u > 0.0 && *u < 1.0))
            || b.iter().zip(b.iter().skip(1)).any(|(x, y)| !(y > x))
        {
            return Err(failed("a column's shared knots do not keep their order"));
        }
        curves.push(bspline(c, b)?);
    }
    // The union of the knots (the shared ones are the same numbers), each as often as the most
    // any curve has it, inserted into every curve.
    let mut union: Vec<(f64, usize)> = Vec::new();
    for c in &curves {
        for (u, m) in interior(p, &c.knots) {
            match union.iter_mut().find(|e| e.0 == u) {
                Some(e) => e.1 = e.1.max(m),
                None => union.push((u, m)),
            }
        }
    }
    union.sort_by(|a, b| a.0.total_cmp(&b.0));
    for c in &mut curves {
        let have = interior(p, &c.knots);
        let (mut knots, mut points) = (c.knots.clone(), c.points.clone());
        for (u, m) in &union {
            let had = have.iter().find(|e| e.0 == *u).map_or(0, |e| e.1);
            for _ in had..*m {
                (knots, points) = insert(p, &knots, &points, *u)?;
            }
        }
        *c = SectionCurve {
            degree: p,
            knots,
            points,
        };
        check(c)?;
    }
    if curves
        .iter()
        .zip(curves.iter().skip(1))
        .any(|(a, b)| a.knots != b.knots)
    {
        return Err(failed("a column's curves do not share their knots"));
    }
    Ok(curves)
}

/// Moves each break of one chain its curve does not need (`needed` false) with the needed breaks
/// round it: `given` are the chain's breaks, `moved` the same after the sharing moved the needed
/// ones. Between two needed breaks (or an end, 0 or 1) the unneeded ones follow the affine map
/// that takes the two from where they were to where they are, so they keep their order, and the
/// widths of the spans between the two keep their ratios: a cut made inside one span stays exactly
/// removable.
fn carry_unneeded(moved: &mut [f64], given: &[f64], needed: &[bool]) {
    let mut from = (0.0, 0.0);
    let mut i = 0;
    while i < given.len() {
        let next = (i..given.len()).find(|&k| needed.get(k).copied().unwrap_or(true));
        let to = next
            .and_then(|k| Some((*given.get(k)?, *moved.get(k)?)))
            .unwrap_or((1.0, 1.0));
        let end = next.unwrap_or(given.len());
        for (x, u) in moved.iter_mut().zip(given).take(end).skip(i) {
            // The ratio first (it lies in [0, 1]), so the product cannot underflow for tiny spans.
            *x = from.1 + (u - from.0) / (to.0 - from.0) * (to.1 - from.1);
        }
        from = to;
        i = end + 1;
    }
}

/// Where a section curve starts and ends, in space.
fn piece_ends(c: &SectionCurve) -> Option<(Vec3, Vec3)> {
    Some((point(*c.points.first()?), point(*c.points.last()?)))
}

/// Whether piece `i` of a closed section starts a loop of its own (a region's hole after its
/// outline): it does not start where the piece before it ends.
fn starts_loop(section: &RunSection, i: usize) -> bool {
    let Some(before) = i.checked_sub(1) else {
        return true;
    };
    match (
        section.pieces.get(before).and_then(piece_ends),
        section.pieces.get(i).and_then(piece_ends),
    ) {
        (Some((_, end)), Some((start, _))) => {
            end.distance(start) > JOINT_GAP * (1.0 + start.length())
        }
        _ => true,
    }
}

/// A section's runs as chains, and the runs each of its loops covers: cut where a piece does
/// not come from the curve of the piece before it and, for an open section, where it turns a
/// corner; a closed section's first piece, and the first of each further loop, always starts a
/// run (its caller starts every section at a joint the others share).
fn section_chains(
    section: &RunSection,
    closed: bool,
) -> Result<(Vec<Chain>, Vec<std::ops::Range<usize>>)> {
    let n = section.pieces.len();
    if n == 0 {
        return Err(invalid("a loft section has no pieces"));
    }
    let mut runs: Vec<Vec<usize>> = Vec::new();
    let mut loops: Vec<usize> = Vec::new();
    for i in 0..n {
        let new_loop = closed && starts_loop(section, i);
        if new_loop {
            loops.push(runs.len());
        }
        let joins = i > 0
            && !new_loop
            && section.joins.get(i).copied().unwrap_or(false)
            && (closed
                || matches!((section.pieces.get(i - 1), section.pieces.get(i)), (Some(a), Some(b)) if carries_on(a, b)));
        match runs.last_mut() {
            Some(run) if joins => run.push(i),
            _ => runs.push(vec![i]),
        }
    }
    let chains: Vec<Chain> = runs
        .iter()
        .map(|run| {
            let mut c = chain(section, run)?;
            if let [one] = run.as_slice() {
                c.given = Some(*one);
            }
            Ok(c)
        })
        .collect::<Result<_>>()?;
    let ends: Vec<usize> = loops
        .iter()
        .skip(1)
        .copied()
        .chain(std::iter::once(chains.len()))
        .collect();
    let ranges = if closed {
        loops.iter().zip(ends).map(|(a, b)| *a..b).collect()
    } else {
        std::iter::once(0..chains.len()).collect()
    };
    Ok((chains, ranges))
}

/// The loft's sections as runs (see the module notes), every section with the same number, in
/// order: the runs of each column on one degree and one knot vector where any of them is joined
/// from several pieces, else each run as its piece was given (or its half). Open sections with
/// fewer runs have their longest run cut in half at the middle of its parameter until the counts
/// match; closed sections must have the same number already (their joints matched).
///
/// # Errors
/// [`SolidError::InvalidInput`] for an empty section, a curve that is not a valid clamped NURBS
/// curve within [`MAX_DEGREE`] and [`MAX_SPANS`], a joint of a run with no speed on one side, or
/// closed sections with different numbers of runs.
///
/// With `tangent_joints` (a caller that knows its sections' drawn curves), the joints the skin
/// would crease along are made tangent across the sections first ([`smooth_joints`]): those
/// between runs where every section is tangent but the sections' proportions differ, and those
/// inside a rational run where the weight's rate jumps unlike the other sections'. Without it,
/// every section's runs go to the skin as they are.
pub fn loft_runs(
    sections: &[RunSection],
    closed: bool,
    tangent_joints: bool,
) -> Result<Vec<Vec<SectionRun>>> {
    let parts: Vec<(Vec<Chain>, Vec<std::ops::Range<usize>>)> = sections
        .iter()
        .map(|s| section_chains(s, closed))
        .collect::<Result<_>>()?;
    // The loops' runs, the same in every section (a closed section's loops are matched).
    let loops = parts.first().map(|(_, l)| l.clone()).unwrap_or_default();
    let aligned = parts.iter().all(|(_, l)| *l == loops);
    let mut all: Vec<Vec<Chain>> = parts.into_iter().map(|(c, _)| c).collect();
    let most = all.iter().map(Vec::len).max().unwrap_or(0);
    if closed && all.iter().any(|s| s.len() != most) {
        return Err(invalid(
            "closed loft sections with different numbers of runs",
        ));
    }
    for runs in &mut all {
        while runs.len() < most {
            let Some(i) = runs
                .iter()
                .enumerate()
                .max_by(|a, b| length(a.1).total_cmp(&length(b.1)))
                .map(|(i, _)| i)
            else {
                break;
            };
            let Some(c) = runs.get(i) else { break };
            let (a, b) = halves(c)?;
            runs.splice(i..=i, [a, b]);
        }
    }
    if tangent_joints && (aligned || !closed) {
        let loops = if closed {
            loops
        } else {
            std::iter::once(0..most).collect()
        };
        smooth_joints(&mut all, &loops, closed);
    }
    let mut out: Vec<Vec<SectionRun>> = sections.iter().map(|_| Vec::new()).collect();
    for k in 0..most {
        let column: Vec<Chain> = all.iter().filter_map(|s| s.get(k).cloned()).collect();
        if column.len() != sections.len() {
            return Err(failed("a column of runs is missing a section"));
        }
        let curves: Vec<SectionCurve> = if column.iter().any(|c| c.joined) {
            unify_column(&column)?
        } else {
            column
                .iter()
                .zip(sections)
                .map(|(c, s)| {
                    if let Some(piece) = c.given.and_then(|i| s.pieces.get(i)) {
                        Ok(normalized(piece))
                    } else {
                        let mut at = 0.0;
                        let total: f64 = c.widths.iter().sum();
                        let b: Vec<f64> = c
                            .widths
                            .iter()
                            .take(c.widths.len().saturating_sub(1))
                            .map(|w| {
                                at += w;
                                at / total
                            })
                            .collect();
                        bspline(c, &b)
                    }
                })
                .collect::<Result<_>>()?
        };
        let unified = column.iter().any(|c| c.joined);
        for ((runs, c), curve) in out.iter_mut().zip(&column).zip(curves) {
            let given = if unified { None } else { c.given };
            runs.push(SectionRun {
                curve,
                pieces: c.pieces.clone(),
                given,
            });
        }
    }
    Ok(out)
}

// --- Tangent joints between runs ----------------------------------------------------------

/// The highest degree a matched run may reach: twice its own, within NLib's largest degree.
const MATCHED_MAX_DEGREE: usize = crate::nurbs::knots::MAX_DEGREE;

/// A run's end as the skin sees it: the derivative in space and the weight's relative slope
/// `w'/w`, both per unit of the run's parameter, together with the relative rounding
/// uncertainty of `|d|` from the end control points' world-space coordinates.
#[derive(Clone, Copy)]
struct RunEnd {
    d: Vec3,
    slope: f64,
    rel_err: f64,
}

/// The start (or, `at_end`, the end) of a chain as a [`RunEnd`].
fn run_end(c: &Chain, at_end: bool) -> Option<RunEnd> {
    let total: f64 = c.widths.iter().sum();
    let (span, width) = if at_end {
        (c.spans.last()?, *c.widths.last()?)
    } else {
        (c.spans.first()?, *c.widths.first()?)
    };
    let p = span.len().checked_sub(1)?;
    let (h, other) = if at_end {
        (*span.get(p)?, *span.get(p.checked_sub(1)?)?)
    } else {
        (*span.first()?, *span.get(1)?)
    };
    if !(h[3] > 0.0 && other[3] > 0.0) {
        return None;
    }
    // Rational end derivative: p * (total / width) * (w_other / w_h) * (P_other - P_h)
    // (sign flipped at the end). Subtracting Euclidean points avoids the catastrophic
    // cancellation of `(w_other P_other - w_h P_h) - P_h (w_other - w_h)` far from the origin.
    let scale = p as f64 * total / width;
    let at = point(h);
    let neighbor = point(other);
    let diff = if at_end { at - neighbor } else { neighbor - at };
    let d = diff * (scale * (other[3] / h[3]));
    let dw = if at_end {
        h[3] - other[3]
    } else {
        other[3] - h[3]
    };
    let slope = scale * dw / h[3];
    let leg = diff.length();
    let coord =
        at.x.abs()
            .max(at.y.abs())
            .max(at.z.abs())
            .max(neighbor.x.abs())
            .max(neighbor.y.abs())
            .max(neighbor.z.abs());
    let rel_err = if leg > 0.0 {
        8.0 * f64::EPSILON * coord / leg
    } else {
        0.0
    };
    (finite3(d) && slope.is_finite() && rel_err.is_finite()).then_some(RunEnd { d, slope, rel_err })
}

/// `n` choose `k`, as `f64` (exact for the degrees NLib has). From raykholo's #16850.
fn binomial(n: usize, k: usize) -> f64 {
    let Some(rest) = n.checked_sub(k) else {
        return 0.0;
    };
    let k = k.min(rest);
    let mut b = 1.0;
    for i in 0..k {
        b = b * (n - i) as f64 / (i + 1) as f64;
    }
    b
}

/// The Bernstein coefficients of the product of two polynomials in Bernstein form. From
/// raykholo's #16850.
fn bernstein_product(a: &[f64], b: &[f64]) -> Vec<f64> {
    let (Some(m), Some(n)) = (a.len().checked_sub(1), b.len().checked_sub(1)) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for k in 0..=m + n {
        let mut c = 0.0;
        for (i, ai) in a.iter().enumerate() {
            let Some(j) = k.checked_sub(i) else { break };
            if let Some(bj) = b.get(j) {
                c += binomial(m, i) * binomial(n, j) * ai * bj;
            }
        }
        out.push(c / binomial(m + n, k));
    }
    out
}

/// The homogeneous control points (degree `2p`) of `D^p · C(N / D)` for the Bézier span `C`
/// (homogeneous points `span`, degree `p`) and the quadratics `n` and `d` (Bernstein
/// coefficients): `sum_i C_i · binom(p, i) · N^i · (D − N)^(p − i)`, each product in Bernstein
/// form. With `d` all 1 it is raykholo's composition of #16850 (`C(g)` with `g = N`). Where `N / D`
/// rises from 0 to 1 it is the same curve.
fn compose(span: &[H], n: [f64; 3], d: [f64; 3]) -> Option<Vec<H>> {
    let p = span.len().checked_sub(1)?;
    let m = [d[0] - n[0], d[1] - n[1], d[2] - n[2]];
    let mut n_pow = vec![vec![1.0]];
    let mut m_pow = vec![vec![1.0]];
    for i in 0..p {
        let next_n = bernstein_product(n_pow.get(i)?, &n);
        let next_m = bernstein_product(m_pow.get(i)?, &m);
        n_pow.push(next_n);
        m_pow.push(next_m);
    }
    let mut terms = Vec::new();
    for i in 0..=p {
        let c = binomial(p, i);
        terms.push(
            bernstein_product(n_pow.get(i)?, m_pow.get(p - i)?)
                .into_iter()
                .map(|x| c * x)
                .collect::<Vec<_>>(),
        );
    }
    (0..=2 * p)
        .map(|l| {
            let mut acc = [0.0; 4];
            for (h, t) in span.iter().zip(&terms) {
                let w = *t.get(l)?;
                acc = [
                    acc[0] + w * h[0],
                    acc[1] + w * h[1],
                    acc[2] + w * h[2],
                    acc[3] + w * h[3],
                ];
            }
            Some(acc)
        })
        .collect()
}

/// The Bernstein coefficients, piece by piece, of the C1 piecewise quadratic on the breaks `x`
/// (0, one or two inner breaks, 1) that starts at `v0` with slope `s0`, ends with slope `s1` and
/// rises by `total` (its slope piecewise linear, constant between two inner breaks), its last
/// value exactly `v0 + total`.
fn c1_quadratic(x: &[f64], v0: f64, s0: f64, s1: f64, total: f64) -> Option<Vec<[f64; 3]>> {
    let w: Vec<f64> = x.iter().zip(x.iter().skip(1)).map(|(a, b)| b - a).collect();
    let slopes: Vec<f64> = match w.as_slice() {
        [w0, w1] => {
            let g = (total - s0 * w0 / 2.0 - s1 * w1 / 2.0) / ((w0 + w1) / 2.0);
            vec![s0, g, s1]
        }
        [w0, w1, w2] => {
            let g = (total - s0 * w0 / 2.0 - s1 * w2 / 2.0) / (w0 / 2.0 + w1 + w2 / 2.0);
            vec![s0, g, g, s1]
        }
        _ => return None,
    };
    let mut out = Vec::new();
    let mut v = v0;
    for (i, wi) in w.iter().enumerate() {
        let (a, b) = (*slopes.get(i)?, *slopes.get(i + 1)?);
        let next = v + (a + b) * wi / 2.0;
        out.push([v, v + a * wi / 2.0, next]);
        v = next;
    }
    if let Some(last) = out.last_mut() {
        last[2] = v0 + total;
    }
    out.iter().flatten().all(|c| c.is_finite()).then_some(out)
}

/// What one end of a span asks of its recomposition: the slope its new parameter leaves (or
/// reaches) it with, and whether its weight is made stationary there.
#[derive(Clone, Copy, Debug, PartialEq)]
struct EndAsk {
    slope: f64,
    flat: bool,
}

/// An end left as it was: slope 1, its weight as it changes.
const AS_IS: EndAsk = EndAsk {
    slope: 1.0,
    flat: false,
};

/// The Bézier span `span` recomposed ([`compose`]) so that its new parameter leaves its start as
/// `start` asks and reaches its end as `end` asks, cut at the inner breaks `knots` (fractions of
/// it, increasing). With no break, one quadratic serves one end: the other end (`None`) is free
/// (a corner, or an open end of the section), and takes the slope that leaves it. The new spans
/// and their widths as fractions of the span, or `None` where the certificate fails: a
/// coefficient of `D` not positive, or one of `N'D − ND'` not positive (then `N / D` might not
/// rise, and the curve would not be the same curve).
fn recomposed(
    span: &[H],
    knots: &[f64],
    start: Option<EndAsk>,
    end: Option<EndAsk>,
) -> Option<(Vec<Vec<H>>, Vec<f64>)> {
    let p = span.len().checked_sub(1)?;
    let (first, second) = (*span.first()?, *span.get(1)?);
    let (last, before) = (*span.get(p)?, *span.get(p.checked_sub(1)?)?);
    // w'/w at the span's ends, on its own parameter.
    let (om0, om1) = (
        p as f64 * (second[3] - first[3]) / first[3],
        p as f64 * (last[3] - before[3]) / last[3],
    );
    let stationary = |ask: EndAsk, om: f64| {
        if ask.flat {
            -ask.slope * om / p as f64
        } else {
            0.0
        }
    };
    let x: Vec<f64> = std::iter::once(0.0)
        .chain(knots.iter().copied())
        .chain(std::iter::once(1.0))
        .collect();
    // N / D leaves 0 with slope N' and reaches 1 with slope N' − D'.
    let (ns, ds) = match (start, end, knots.is_empty()) {
        (Some(a), None, true) => {
            let d0 = stationary(a, om0);
            (
                vec![[0.0, a.slope / 2.0, 1.0]],
                vec![[1.0, 1.0 + d0 / 2.0, 1.0]],
            )
        }
        (None, Some(b), true) => {
            let d1 = stationary(b, om1);
            (
                vec![[0.0, 1.0 - (b.slope + d1) / 2.0, 1.0]],
                vec![[1.0, 1.0 - d1 / 2.0, 1.0]],
            )
        }
        (a, b, false) => {
            let (a, b) = (a.unwrap_or(AS_IS), b.unwrap_or(AS_IS));
            let (d0, d1) = (stationary(a, om0), stationary(b, om1));
            let ns = c1_quadratic(&x, 0.0, a.slope, b.slope + d1, 1.0)?;
            let ds = if d0 == 0.0 && d1 == 0.0 {
                vec![[1.0; 3]; ns.len()]
            } else {
                c1_quadratic(&x, 1.0, d0, d1, 0.0)?
            };
            (ns, ds)
        }
        _ => return None,
    };
    let mut pieces = Vec::new();
    for (n, d) in ns.iter().zip(&ds) {
        let wronskian = [
            2.0 * (n[1] * d[0] - n[0] * d[1]),
            n[2] * d[0] - n[0] * d[2],
            2.0 * (n[2] * d[1] - n[1] * d[2]),
        ];
        if !(d.iter().chain(n.iter()).all(|c| c.is_finite())
            && d.iter().all(|c| *c > 0.0)
            && wronskian.iter().all(|c| *c > 0.0))
        {
            return None;
        }
        pieces.push(compose(span, *n, *d)?);
    }
    Some((
        pieces,
        x.iter().zip(x.iter().skip(1)).map(|(a, b)| b - a).collect(),
    ))
}

/// The least distance between neighbouring control points of the spans, in space.
fn least_gap(spans: &[Vec<H>]) -> f64 {
    spans
        .iter()
        .flat_map(|s| {
            s.iter()
                .zip(s.iter().skip(1))
                .map(|(a, b)| point(*b).distance(point(*a)))
        })
        .fold(f64::INFINITY, f64::min)
}

/// How far apart, against the size of their coordinates, two runs' ends may lie and still meet
/// at a joint (a closed section's loops run end to end).
const JOINT_GAP: f64 = 1e-9;

/// The joints between the runs (`(left, right)`), loop by loop: each run and the next, and for
/// closed sections the last of a loop and its first (its seam; a loop of one run meets itself).
fn joints(loops: &[std::ops::Range<usize>], closed: bool) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for l in loops {
        out.extend((l.start + 1..l.end).map(|k| (k - 1, k)));
        if closed && l.end > l.start {
            out.push((l.end - 1, l.start));
        }
    }
    out
}

/// What a joint between two runs is across the sections.
#[derive(Clone, Debug, PartialEq)]
enum Joint {
    /// No joint for the skin to keep: a corner in some section, an end without speed, or the
    /// runs not meeting.
    Free,
    /// Tangent in every section, and already a joint the skin is tangent across: left as it is.
    Kept,
    /// Tangent in two or more sections with their proportions differing: the slopes each of
    /// those sections' runs take at it, `(end of the left run, start of the right)`; `None` for a
    /// section with a corner there, left as it is.
    Matched(Vec<Option<(f64, f64)>>),
}

/// Whether a run is straight (degree 1) in every section `among` takes: its slopes are left at 1
/// where a joint can be matched from its other side alone.
fn straight(all: &[Vec<Chain>], run: usize, among: &[bool]) -> bool {
    all.iter()
        .zip(among)
        .filter(|(_, t)| **t)
        .all(|(s, _)| s.get(run).is_some_and(|c| c.degree == 1))
}

/// What the joint `(left, right)` is ([`Joint`]), over the sections where it is tangent: a
/// joint with a corner in some sections is matched among the others (two or more), the cornered
/// ones left as they are; tangent in one section or none, it is free. A tangent joint is kept
/// where those sections already agree (every section's speed ratio within [`ONE_DERIVATIVE`] of the others', and the
/// same `w'/w(+) − ratio · w'/w(−)`). A joint whose tangent has one direction in every section (a
/// rounded rectangle's, with parallel sides) is matched too where the proportions differ, so the
/// result follows the input continuously: left as it is, the surface would jump when a section
/// turns past the angular zero. Otherwise the sections are
/// brought to one ratio: the largest of theirs where the right run is straight in every section
/// (it then keeps its slopes), the least where the left one is, else their geometric mean; with
/// `q_k = target / rho_k` the right run leaves the joint with slope `min(1, q_k)` and the left
/// run reaches it with slope `min(1, 1 / q_k)`.
fn joint_kind(all: &[Vec<Chain>], (left, right): (usize, usize)) -> Joint {
    let ends: Option<Vec<(RunEnd, RunEnd)>> = all
        .iter()
        .map(|s| {
            let (l, r) = (s.get(left)?, s.get(right)?);
            // The runs meet: the left one ends where the right one starts.
            let (a, b) = (
                point(*l.spans.last()?.last()?),
                point(*r.spans.first()?.first()?),
            );
            if a.distance(b) > JOINT_GAP * (1.0 + a.length()) {
                return None;
            }
            Some((run_end(l, true)?, run_end(r, false)?))
        })
        .collect();
    let Some(ends) = ends else { return Joint::Free };
    // The sections tangent at the joint: only they are matched.
    let tangent: Vec<bool> = ends.iter().map(|(l, r)| smooth(l.d, r.d)).collect();
    if tangent.iter().filter(|t| **t).count() < 2 {
        return Joint::Free;
    }
    let ends: Vec<(RunEnd, RunEnd)> = ends
        .into_iter()
        .zip(&tangent)
        .filter(|(_, t)| **t)
        .map(|(e, _)| e)
        .collect();
    let rho: Vec<f64> = ends
        .iter()
        .map(|(l, r)| r.d.length() / l.d.length())
        .collect();
    if rho.iter().any(|x| !(x.is_finite() && *x > 0.0)) {
        return Joint::Free;
    }
    let intervals_agree = |items: &[(f64, f64)]| -> bool {
        let mut lo = f64::NEG_INFINITY;
        let mut hi = f64::INFINITY;
        for &(a, b) in items {
            if !(a.is_finite() && b.is_finite()) {
                return false;
            }
            lo = lo.max(a);
            hi = hi.min(b);
        }
        lo <= hi
    };
    let rho_intervals: Vec<(f64, f64)> = ends
        .iter()
        .zip(&rho)
        .map(|((l, r), &x)| {
            let e = ONE_DERIVATIVE.max(l.rel_err + r.rel_err);
            (x * (1.0 - e).max(0.0), x * (1.0 + e))
        })
        .collect();
    let mean = det::exp(rho.iter().map(|x| det::ln(*x)).sum::<f64>() / rho.len() as f64);
    let kappa_intervals: Vec<(f64, f64)> = ends
        .iter()
        .zip(&rho)
        .map(|((l, r), &k)| {
            let v = r.slope - k * l.slope;
            let e = ONE_DERIVATIVE.max((l.rel_err + r.rel_err) * k * l.slope.abs());
            (v - e, v + e)
        })
        .collect();
    if intervals_agree(&rho_intervals) && intervals_agree(&kappa_intervals) {
        return Joint::Kept;
    }
    let target = if straight(all, right, &tangent) {
        rho.iter().copied().fold(f64::NEG_INFINITY, f64::max)
    } else if straight(all, left, &tangent) {
        rho.iter().copied().fold(f64::INFINITY, f64::min)
    } else {
        mean
    };
    let mut slopes = rho
        .iter()
        .map(|x| target / x)
        .map(|q| (q.recip().min(1.0), q.min(1.0)));
    Joint::Matched(
        tangent
            .iter()
            .map(|t| if *t { slopes.next() } else { None })
            .collect(),
    )
}

/// The joints inside a column of runs where the weight's rate jumps (`(span after it, at)`, per
/// section: a rational run's span joints, which are C1 in space but not in their homogeneous
/// form, which the skin blends) and that the skin would crease along: those where not every
/// section has a joint at that parameter (within [`ONE_DERIVATIVE`]) with the same jump.
fn weight_kinks(column: &[&Chain]) -> Vec<Vec<usize>> {
    let kinks: Vec<Vec<(usize, f64, f64)>> = column
        .iter()
        .map(|c| {
            let total: f64 = c.widths.iter().sum();
            let mut at = 0.0;
            let mut out = Vec::new();
            for (j, ((left, right), (&wl, &wr))) in c
                .spans
                .iter()
                .zip(c.spans.iter().skip(1))
                .zip(c.widths.iter().zip(c.widths.iter().skip(1)))
                .enumerate()
            {
                at += wl;
                let rational = left.iter().chain(right).any(|h| h[3] != 1.0);
                let (Some(ol), Some(or)) = (weight_slope(left, true), weight_slope(right, false))
                else {
                    continue;
                };
                // Per unit of the run's parameter.
                let (ol, or) = (ol * total / wl, or * total / wr);
                if rational && (or - ol).abs() > ONE_DERIVATIVE * ol.abs().max(or.abs()).max(1.0) {
                    out.push((j + 1, at / total, or - ol));
                }
            }
            out
        })
        .collect();
    kinks
        .iter()
        .map(|own| {
            own.iter()
                .filter(|(_, u, jump)| {
                    !kinks.iter().all(|other| {
                        other.iter().any(|(_, v, k)| {
                            (v - u).abs() <= ONE_DERIVATIVE
                                && (k - jump).abs() <= ONE_DERIVATIVE * jump.abs().max(1.0)
                        })
                    })
                })
                .map(|(j, _, _)| *j)
                .collect()
        })
        .collect()
}

/// The joints the skin would crease along made tangent across the sections (the third part of
/// #17014), in one recomposition of each run from its own degree to twice that:
/// - between runs ([`joint_kind`]): where two or more sections are tangent but their speed ratios
///   (or their weights' rates) differ, each of those sections' runs either side reparametrised,
///   exactly, to one ratio, their weights made stationary at the joint (a loop's seam is such a
///   joint too); a section with a corner there is left as it is;
/// - inside a run ([`weight_kinks`]): where its spans meet with C1 in space but the weight's rate
///   jumps (an ellipse's quarters, a circle's arcs) and not every section has that same jump
///   there, the spans either side recomposed with the weight stationary at the joint, slope 1.
///
/// A run's first (last) span is cut at a break the column shares, half its shortest first (last)
/// span in any section, unless the run is one span whose other end is free (a corner, or an open
/// end), where one quadratic serves; a span recomposed only for a weight joint inside it is cut
/// at its middle. Each composition is `D^p · C(N / D)` with `N` and `D` C1 piecewise quadratics
/// ([`recomposed`]): the same curve, at twice the degree. A joint whose certificate fails in any
/// section, whose new spans put control points closer than [`MIN_CONTROL_GAP`], or whose runs
/// cannot take twice their degree (NLib's largest is [`MATCHED_MAX_DEGREE`]) is left as it is,
/// creased as before: nothing is refused. A column with nothing to match is not touched.
fn smooth_joints(all: &mut [Vec<Chain>], loops: &[std::ops::Range<usize>], closed: bool) {
    let n = all.first().map_or(0, Vec::len);
    if all.len() < 2 || all.iter().any(|s| s.len() != n) {
        return;
    }
    let mut kinds: Vec<((usize, usize), Joint)> = joints(loops, closed)
        .into_iter()
        .map(|j| (j, joint_kind(all, j)))
        .collect();
    let mut kinks: Vec<Vec<Vec<usize>>> = (0..n)
        .map(|k| weight_kinks(&all.iter().filter_map(|s| s.get(k)).collect::<Vec<_>>()))
        .collect();
    // Each failure leaves out what was asked of the run it failed in; at most once a run.
    for _ in 0..=n {
        match rebuilt(all, &kinds, &kinks, closed) {
            Ok(new) => {
                for (s, chains) in all.iter_mut().zip(new) {
                    *s = chains;
                }
                return;
            }
            Err(run) => {
                for (j, kind) in &mut kinds {
                    if (j.0 == run || j.1 == run) && matches!(kind, Joint::Matched(_)) {
                        *kind = Joint::Kept;
                    }
                }
                if let Some(k) = kinks.get_mut(run) {
                    k.iter_mut().for_each(Vec::clear);
                }
            }
        }
    }
}

/// The sections' chains with every run that `kinds` (matched joints) or `kinks` (weight joints
/// inside the run, per section) ask anything of recomposed, or the run whose recomposition failed.
fn rebuilt(
    all: &[Vec<Chain>],
    kinds: &[((usize, usize), Joint)],
    kinks: &[Vec<Vec<usize>>],
    closed: bool,
) -> std::result::Result<Vec<Vec<Chain>>, usize> {
    let mut out: Vec<Vec<Chain>> = all.to_vec();
    let n = all.first().map_or(0, Vec::len);
    for run in 0..n {
        let matched = |side: fn(&(usize, usize)) -> usize| {
            kinds.iter().find_map(|(j, kind)| match kind {
                Joint::Matched(s) if side(j) == run => Some(s.clone()),
                _ => None,
            })
        };
        // The slopes per section at the run's start (as a right run) and end (as a left one); a
        // polynomial run (its weights stationary already) asked for slope 1 everywhere keeps its
        // end as it is.
        let polynomial = all
            .iter()
            .filter_map(|s| s.get(run))
            .all(|c| c.spans.iter().flatten().all(|h| h[3] == 1.0));
        // A section with a corner at the joint (`None`) is not asked anything there.
        let asked = |v: Vec<Option<f64>>| {
            (!(polynomial && v.iter().all(|x| x.is_none_or(|x| x == 1.0)))).then_some(v)
        };
        let start = matched(|j| j.1)
            .map(|s| s.iter().map(|x| x.map(|x| x.1)).collect::<Vec<_>>())
            .and_then(asked);
        let end = matched(|j| j.0)
            .map(|s| s.iter().map(|x| x.map(|x| x.0)).collect::<Vec<_>>())
            .and_then(asked);
        let inner = kinks.get(run).cloned().unwrap_or_default();
        if start.is_none() && end.is_none() && inner.iter().all(Vec::is_empty) {
            continue;
        }
        // Whether an end of the run is free: an open end of the section, or no joint to keep.
        let free = |at_end: bool| {
            let joint = kinds
                .iter()
                .find(|(j, _)| if at_end { j.0 == run } else { j.1 == run });
            match joint {
                None => !closed,
                Some((_, kind)) => *kind == Joint::Free,
            }
        };
        let fraction = |c: &Chain, last: bool| {
            let total: f64 = c.widths.iter().sum();
            (if last {
                c.widths.last()
            } else {
                c.widths.first()
            })
            .map_or(1.0, |w| w / total)
        };
        let column: Vec<&Chain> = all.iter().filter_map(|s| s.get(run)).collect();
        let ms = 0.5
            * column
                .iter()
                .map(|c| fraction(c, false))
                .fold(f64::INFINITY, f64::min);
        let me = 1.0
            - 0.5
                * column
                    .iter()
                    .map(|c| fraction(c, true))
                    .fold(f64::INFINITY, f64::min);
        for (k, c) in column.iter().enumerate() {
            let p = c.degree;
            if 2 * p > MATCHED_MAX_DEGREE {
                return Err(run);
            }
            let flats = inner.get(k).map_or(&[][..], Vec::as_slice);
            let total: f64 = c.widths.iter().sum();
            let count = c.spans.len();
            let (mut spans, mut widths) = (Vec::new(), Vec::new());
            let mut lo = 0.0;
            for (i, (span, &w)) in c.spans.iter().zip(&c.widths).enumerate() {
                let (from, to) = (lo / total, (lo + w) / total);
                lo += w;
                let first = i == 0;
                let last = i + 1 == count;
                // What each end of this span asks.
                let mut a = if flats.contains(&i) {
                    Some(EndAsk {
                        slope: 1.0,
                        flat: true,
                    })
                } else {
                    None
                };
                let mut b = if flats.contains(&(i + 1)) {
                    Some(EndAsk {
                        slope: 1.0,
                        flat: true,
                    })
                } else {
                    None
                };
                let mut knots = Vec::new();
                if let Some(s) = start
                    .as_ref()
                    .and_then(|v| v.get(k).copied().flatten())
                    .filter(|_| first)
                {
                    a = Some(EndAsk {
                        slope: s,
                        flat: true,
                    });
                    knots.push((ms - from) / (to - from));
                }
                if let Some(s) = end
                    .as_ref()
                    .and_then(|v| v.get(k).copied().flatten())
                    .filter(|_| last)
                {
                    b = Some(EndAsk {
                        slope: s,
                        flat: true,
                    });
                    let x = (me - from) / (to - from);
                    if knots.last().is_none_or(|y| *y != x) {
                        knots.push(x);
                    }
                }
                if a.is_none() && b.is_none() {
                    let mut s = span.clone();
                    while s.len() < 2 * p + 1 {
                        s = elevated(&s);
                    }
                    spans.push(s);
                    widths.push(w);
                    continue;
                }
                // One span asked at one end with the other end free: one quadratic serves.
                let one_end = count == 1
                    && ((a.is_some() && b.is_none() && free(true))
                        || (b.is_some() && a.is_none() && free(false)));
                if one_end {
                    knots.clear();
                } else if knots.is_empty() {
                    knots.push(0.5);
                }
                if knots.iter().any(|x| !(*x > 0.0 && *x < 1.0))
                    || knots
                        .iter()
                        .zip(knots.iter().skip(1))
                        .any(|(x, y)| !(y > x))
                {
                    return Err(run);
                }
                let (a, b) = if one_end {
                    (a, b)
                } else {
                    (Some(a.unwrap_or(AS_IS)), Some(b.unwrap_or(AS_IS)))
                };
                let (pieces, fractions) = recomposed(span, &knots, a, b).ok_or(run)?;
                if least_gap(&pieces) < MIN_CONTROL_GAP {
                    return Err(run);
                }
                spans.extend(pieces);
                widths.extend(fractions.iter().map(|f| f * w));
            }
            let chain = Chain {
                degree: 2 * p,
                spans,
                widths,
                pieces: c.pieces.clone(),
                given: None,
                joined: true,
            };
            if let Some(slot) = out.get_mut(k).and_then(|s| s.get_mut(run)) {
                *slot = chain;
            }
        }
    }
    Ok(out)
}

/// A checked curve with its knots mapped onto `[0, 1]` (the same curve).
fn normalized(c: &SectionCurve) -> SectionCurve {
    let p = c.degree;
    let (a, b) = (
        c.knots.get(p).copied().unwrap_or(0.0),
        c.knots.get(c.points.len()).copied().unwrap_or(1.0),
    );
    let knots = c
        .knots
        .iter()
        .map(|u| {
            if *u <= a {
                0.0
            } else if *u >= b {
                1.0
            } else {
                (u - a) / (b - a)
            }
        })
        .collect();
    SectionCurve {
        degree: p,
        knots,
        points: c.points.clone(),
    }
}

/// Every column of curves (`columns[k][s]`: section `s`'s curve `k`) on one degree and one knot
/// vector over `[0, 1]`, the curves unchanged (the shared-knot rule of the module notes applies
/// to knots that nearly agree). A column whose curves already share their degree and knots is
/// given back as it is.
///
/// # Errors
/// [`SolidError::InvalidInput`] for a curve that is not a valid clamped NURBS curve within
/// [`MAX_DEGREE`] and [`MAX_SPANS`].
pub fn unify_curves(columns: &[Vec<SectionCurve>]) -> Result<Vec<Vec<SectionCurve>>> {
    columns
        .iter()
        .map(|col| {
            for c in col {
                check(c)?;
            }
            let normal: Vec<SectionCurve> = col.iter().map(normalized).collect();
            if normal
                .iter()
                .zip(normal.iter().skip(1))
                .all(|(a, b)| a.degree == b.degree && a.knots == b.knots)
            {
                return Ok(normal);
            }
            let chains: Vec<Chain> = col.iter().map(chain_of).collect::<Result<_>>()?;
            unify_column(&chains)
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
#[path = "runs_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
