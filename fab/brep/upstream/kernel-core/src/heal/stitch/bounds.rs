//! Outward-rounded bounds for the geometry a stitch closure identifies.
//!
//! No upstream counterpart. The curve-pair bound is a bound on a parameter
//! correspondence, hence on both directed Hausdorff distances. B-splines are
//! enclosed on every knot span by homogeneous interval de Boor evaluation; no
//! rounded control-polygon conversion or sampled distance enters the proof.
//! Ellipses, circles, hyperbolas and parabolas are evaluated through their stored
//! rational B-spline (`Curve::evaluate_point`), so that is what is enclosed. Planar
//! conics (`Conic`) are enclosed by interval evaluation of their rational
//! parametrisation, each ellipse branch on its own; two conics of one kind and
//! rotation at the same parameters are bounded through the difference of their
//! coefficients. A Hermite curve is the cubic `P1 + t (D1 + t (C + t D))` its
//! evaluation computes from the stored coefficients; it is enclosed by the hull of
//! the Bernstein coefficients of that cubic over the parameter range, computed in
//! outward-rounded intervals. Two Hermite curves at the same parameters are bounded
//! through their coefficient differences; a Hermite curve against a Hermite curve or
//! a line under any affine correspondence through the Bernstein hull of the cubic of
//! their difference. A composite curve is enclosed by the union of its
//! segments' enclosures over the parts of the range they cover. A curve on a surface
//! and an iso curve are enclosed by evaluating the surface (a plane by its affine
//! form at the clamped parameters, a B-spline surface by its interval Taylor jet on
//! every knot span the parameter box meets, end spans extrapolated as its evaluation
//! does) over the enclosure of the parameter curve. A pair involving either is
//! bounded by a mean-value (centred) form on parameter cells, refined level by level
//! in a fixed order, from rate enclosures (chain rule through the surface partials).
//! A tangent field is enclosed by the Thales spheres of its projection (the
//! projection of `v` onto a plane through 0 lies on the sphere with diameter `v`)
//! over the hull of its two stored tangents, and by those tangents exactly inside its
//! end zones. Offset, projected and in-volume curves have no enclosure here and are
//! refused.
//!
//! Deviations: the recursion is into a composite's segments and an on-surface or
//! tangent-field curve's parameter curve, refused past `MAX_GEOMETRY_NESTING` (32)
//! levels, the construction limit. The centred pair bound encloses at most 4096
//! cells, halving a starting cell at most 24 times; a surface curve's range is halved
//! at most 6 times where a rational surface's weight is not proved positive. Other work is bounded by the
//! stored knot and segment counts and the kernel's NURBS degree limit. Curves without
//! an implemented exact enclosure, surfaces other than planes and B-splines (and the
//! power-basis B-spline form), non-positive weights, extrapolation of curves and
//! non-finite bounds are refused.

use crate::blend::fillet_section::certificate::{
    curve_derivs_over, knot_cuts, nurbs_partials_within_span_centred, partials_hull, NurbsCurve,
};
use crate::blend::fillet_section::interval::Ivl;
use crate::blend::fillet_section::series::V3;
use crate::blend::fillet_section::station::{Nurbs as SurfaceNet, Partials};
use crate::curve::composite_curve::CompositeCurve;
use crate::curve::conic::{Conic, ConicType};
use crate::curve::crv_on_surf::CrvOnSurf;
use crate::curve::curve::{Curve, CurveKind};
use crate::curve::hermite_curve::HermiteCurve;
use crate::curve::iso_curve::IsoCurve;
use crate::curve::line::Line;
use crate::curve::tangent_field::TangentFieldCurve;
use crate::geom::extent1d::Extent1d;
use crate::math::{Point3, EFF_ZERO};
use crate::nurbs::b_spline_surface::{BSplineSurfaceForm, SurfParamType};
use crate::nurbs::crv_basic::Curve as Nurbs;
use crate::nurbs::knots::MAX_DEGREE;
use crate::nurbs::math::{CPoint, NOW, NOZ};
use crate::surface::plane::Plane;
use crate::surface::surface::p2::{Surface, SurfaceKind, MAX_GEOMETRY_NESTING};
use crate::{Result, SolidError};

const OP: &str = "heal::stitch::bounds";
type Box3 = [Ivl; 3];
type Box4 = [Ivl; 4];

fn invalid(reason: &'static str) -> SolidError {
    SolidError::invalid_input(OP, reason)
}

fn unsupported() -> SolidError {
    SolidError::Unsupported {
        operation: OP,
        reason: "stitch gap enclosure is implemented for lines, positive-weight B-splines, \
                 the ellipses, circles, hyperbolas and parabolas evaluated through them, \
                 planar conics, Hermite curves, curves on and iso curves of planes and \
                 B-spline surfaces, tangent fields and composites of these only",
    }
}

fn at<T: Copy>(values: &[T], index: usize) -> Result<T> {
    values
        .get(index)
        .copied()
        .ok_or_else(|| invalid("invalid spline storage"))
}

fn finite(interval: Ivl) -> bool {
    interval.lo.is_finite() && interval.hi.is_finite() && interval.lo <= interval.hi
}

fn norm(v: Box3) -> Result<f64> {
    if !v.into_iter().all(finite) {
        return Err(invalid("gap enclosure is not finite"));
    }
    let scale = v.into_iter().map(Ivl::mag).fold(0.0_f64, f64::max);
    if scale == 0.0 {
        return Ok(0.0);
    }
    // Scale before squaring: small distances must not underflow to a zero bound.
    let mut sum = Ivl::from(0.0);
    for coordinate in v {
        // Direct endpoint division avoids overflowing 1/scale for subnormals.
        let scaled = Ivl::checked(coordinate.lo / scale, coordinate.hi / scale);
        sum = sum + scaled * scaled;
    }
    let length = sum.sqrt() * Ivl::from(scale);
    if !finite(length) {
        return Err(invalid("gap enclosure overflows"));
    }
    Ok(length.hi.max(0.0))
}

fn norm_lower(v: Box3) -> Result<f64> {
    if !v.into_iter().all(finite) {
        return Err(invalid("gap enclosure is not finite"));
    }
    let scale = v.into_iter().map(Ivl::mag).fold(0.0_f64, f64::max);
    if scale == 0.0 {
        return Ok(0.0);
    }
    let inv = Ivl::from(scale);
    let mut sum = Ivl::from(0.0);
    for coordinate in v {
        let scaled = coordinate / inv;
        let m = Ivl::from(scaled.mig());
        sum = sum + m * m;
    }
    let length = sum.sqrt() * inv;
    if !finite(length) {
        return Err(invalid("gap enclosure overflows"));
    }
    Ok(length.lo.max(0.0))
}

fn point_box(p: Point3) -> Result<Box3> {
    let coordinates = [p.x, p.y, p.z];
    if !coordinates.into_iter().all(f64::is_finite) {
        return Err(invalid("non-finite point"));
    }
    Ok(coordinates.map(Ivl::from))
}

fn difference(a: Box3, b: Box3) -> Box3 {
    core::array::from_fn(|i| {
        let x = a.get(i).copied().unwrap_or(Ivl::whole());
        let y = b.get(i).copied().unwrap_or(Ivl::whole());
        if x.lo == x.hi && x == y {
            Ivl::from(0.0)
        } else {
            x - y
        }
    })
}

/// Upper bound on the exact Euclidean distance between the stored points.
pub(crate) fn points(a: Point3, b: Point3) -> Result<f64> {
    norm(difference(point_box(a)?, point_box(b)?))
}

/// Certified lower bound on the exact Euclidean distance between the stored points.
pub(crate) fn points_lower(a: Point3, b: Point3) -> Result<f64> {
    norm_lower(difference(point_box(a)?, point_box(b)?))
}

/// Certified lower bound on the distance from `p` to `curve` evaluated at `t`.
pub(crate) fn point_at_curve_lower(p: Point3, curve: &Curve, t: f64) -> Result<f64> {
    if !t.is_finite() {
        return Err(invalid("non-finite curve parameter"));
    }
    norm_lower(difference(point_box(p)?, curve_box(curve, Ivl::from(t))?))
}

/// Upper bound on the positive increase between two stored tolerances.
pub(super) fn growth(before: f64, after: f64) -> Result<f64> {
    if ![before, after]
        .into_iter()
        .all(|v| v.is_finite() && v >= 0.0)
    {
        return Err(invalid("non-finite or negative tolerance"));
    }
    if after <= before {
        return Ok(0.0);
    }
    let increase = Ivl::from(after) - Ivl::from(before);
    if !finite(increase) {
        return Err(invalid("tolerance growth overflows"));
    }
    Ok(increase.hi)
}

fn checked_range(range: [f64; 2]) -> Result<Ivl> {
    if !range.into_iter().all(f64::is_finite) {
        return Err(invalid("non-finite curve interval"));
    }
    Ok(Ivl::new(range[0].min(range[1]), range[0].max(range[1])))
}

/// A control point's Euclidean box: its homogeneous coordinates over its weight.
fn control_point_box(c: CPoint) -> Result<Box3> {
    let h = homogeneous(c)?;
    let w = at(&h, 3)?;
    Ok(core::array::from_fn(|i| {
        h.get(i).copied().unwrap_or(Ivl::whole()) / w
    }))
}

fn homogeneous(c: CPoint) -> Result<Box4> {
    let coordinates = [
        c.x,
        c.y,
        if c.z == NOZ { 0.0 } else { c.z },
        if c.w == NOW { 1.0 } else { c.w },
    ];
    if !coordinates.into_iter().all(f64::is_finite) || coordinates.last().is_none_or(|w| *w <= 0.0)
    {
        return Err(invalid("non-finite spline data or non-positive weight"));
    }
    Ok(coordinates.map(Ivl::from))
}

fn validate(n: &Nurbs, range: Ivl) -> Result<()> {
    #[cfg(test)]
    tests::read_whole_spline();
    let p = n.degree();
    let count = n.cpts().len();
    if p > MAX_DEGREE + 1 || count <= p || count.checked_add(p + 1) != Some(n.knots().len()) {
        return Err(invalid("invalid spline degree or storage"));
    }
    if !n.knots().iter().all(|k| k.is_finite())
        || n.knots().windows(2).any(|w| matches!(w, [a, b] if a > b))
    {
        return Err(invalid("invalid knot vector"));
    }
    validate_range(n, range)?;
    let first = at(n.cpts(), 0)?;
    for &c in n.cpts() {
        if (c.w == NOW) != (first.w == NOW) || (c.z == NOZ) != (first.z == NOZ) {
            return Err(invalid("mixed homogeneous coordinate storage"));
        }
        homogeneous(c)?;
    }
    Ok(())
}

/// The part of [`validate`] that depends on `range`: the spline has a parameter
/// interval and `range` lies in it. Of a spline whose storage [`validate`] accepted,
/// this is all [`validate`] still decides.
fn validate_range(n: &Nurbs, range: Ivl) -> Result<()> {
    let p = n.degree();
    let count = n.cpts().len();
    if at(n.knots(), p)? >= at(n.knots(), count)?
        || range.lo < at(n.knots(), p)?
        || range.hi > at(n.knots(), count)?
    {
        return Err(invalid("curve gap enclosure does not extrapolate"));
    }
    Ok(())
}

/// The knot spans `span` whose `[knots[span], knots[span + 1]]` can meet `range`: every
/// other span ends before it or starts after it. All spans when an end of `range` is
/// not a number. `knots` is nondecreasing ([`validate`]), so the spans before `range`
/// and after it are found by bisection, not by reading every knot.
fn spans_meeting(knots: &[f64], range: Ivl) -> core::ops::Range<usize> {
    if range.lo.is_nan() || range.hi.is_nan() {
        return 0..knots.len().saturating_sub(1);
    }
    // A span whose upper knot is below `range` ends before it; one whose lower knot is
    // above it starts after it.
    let first = knots.partition_point(|&k| k < range.lo).saturating_sub(1);
    let last = knots.partition_point(|&k| k <= range.hi);
    first..last.min(knots.len().saturating_sub(1))
}

/// How many knots equal `k`, in a nondecreasing knot vector, by bisection.
fn multiplicity(knots: &[f64], k: f64) -> usize {
    knots
        .partition_point(|&x| x <= k)
        .saturating_sub(knots.partition_point(|&x| x < k))
}

/// Exact rational B-spline polynomial on one nonempty knot span `[a, b]`, evaluated in intervals
/// over `t` after subtracting an `anchor` (either `shift` when supplied, or the first active
/// control point when `shift` is `None`) via Boehm/de Boor blossoming (`t.lo` then `t.hi`
/// inserted `p` times) so origin-distance rounding never bloats small spans.
fn piece_blossom(n: &Nurbs, span: usize, t: Ivl, shift: Option<Point3>) -> Result<Box3> {
    let p = n.degree();
    let first = span
        .checked_sub(p)
        .ok_or_else(|| invalid("invalid spline span"))?;
    let mut raw = Vec::new();
    for j in 0..=p {
        raw.push(homogeneous(at(n.cpts(), first + j)?)?);
    }
    let anchor = if let Some(origin) = shift {
        origin
    } else {
        let h0 = at(&raw, 0)?;
        let w0 = at(&h0, 3)?.lo;
        Point3::new(
            at(&h0, 0)?.lo / w0,
            at(&h0, 1)?.lo / w0,
            at(&h0, 2)?.lo / w0,
        )
    };
    let anchor_box = point_box(anchor)?;
    let mut d = Vec::new();
    let mut min_weight = f64::INFINITY;
    for h in raw {
        let w = at(&h, 3)?;
        min_weight = min_weight.min(w.lo);
        let shifted = [
            at(&h, 0)? - at(&anchor_box, 0)? * w,
            at(&h, 1)? - at(&anchor_box, 1)? * w,
            at(&h, 2)? - at(&anchor_box, 2)? * w,
            w,
        ];
        d.push(shifted);
    }
    if p == 0 {
        let h = at(&d, 0)?;
        let w = at(&h, 3)?;
        let local = [at(&h, 0)? / w, at(&h, 1)? / w, at(&h, 2)? / w];
        let out = if shift.is_some() {
            local
        } else {
            core::array::from_fn(|i| axis(anchor_box, i) + axis(local, i))
        };
        if !out.into_iter().all(finite) {
            return Err(invalid("curve enclosure overflows"));
        }
        return Ok(out);
    }
    let u = Ivl::from(t.lo);
    let v = Ivl::from(t.hi);
    // 1. Insert `t.lo` `p` times into the span to get B-spline CPs `q` on `[t.lo, k_{span+1}]`.
    let mut q = vec![[Ivl::from(0.0); 4]; p + 1];
    if let (Some(slot), Some(&val)) = (q.get_mut(p), d.get(p)) {
        *slot = val;
    }
    for r in 1..=p {
        for j in (r..=p).rev() {
            let i = first + j;
            let denominator =
                Ivl::from(at(n.knots(), i + p + 1 - r)?) - Ivl::from(at(n.knots(), i)?);
            if denominator.lo <= 0.0 {
                return Err(invalid("unproved knot denominator"));
            }
            let alpha = (u - Ivl::from(at(n.knots(), i)?)) / denominator;
            // On the selected span, the exact alpha is in [0, 1]. Intersecting
            // with that proved range removes rounding spill, not geometric error.
            let alpha = Ivl::new(alpha.lo.max(0.0), alpha.hi.min(1.0));
            if !finite(alpha) {
                return Err(invalid("invalid spline parameter enclosure"));
            }
            let left = at(&d, j - 1)?;
            let right = at(&d, j)?;
            let value = core::array::from_fn(|axis| {
                let a = left.get(axis).copied().unwrap_or(Ivl::whole());
                let b = right.get(axis).copied().unwrap_or(Ivl::whole());
                (Ivl::from(1.0) - alpha) * a + alpha * b
            });
            *d.get_mut(j)
                .ok_or_else(|| invalid("invalid spline workspace"))? = value;
        }
        if let (Some(slot), Some(&val)) = (q.get_mut(p - r), d.get(p)) {
            *slot = val;
        }
    }
    // 2. Insert `t.hi` `p` times to read off the Bézier CPs of `[t.lo, t.hi]`.
    let mut bezier = Vec::new();
    bezier.push(at(&q, 0)?);
    if t.lo < t.hi {
        for r in 1..=p {
            for j in (r..=p).rev() {
                let k_right = at(n.knots(), span + j - r + 1)?;
                let denominator = Ivl::from(k_right) - u;
                let alpha = if denominator.lo <= 0.0 {
                    Ivl::new(0.0, 1.0)
                } else {
                    let a = (v - u) / denominator;
                    Ivl::new(a.lo.max(0.0), a.hi.min(1.0))
                };
                if !finite(alpha) {
                    return Err(invalid("invalid spline parameter enclosure"));
                }
                let left = at(&q, j - 1)?;
                let right = at(&q, j)?;
                let value = core::array::from_fn(|axis| {
                    let a = left.get(axis).copied().unwrap_or(Ivl::whole());
                    let b = right.get(axis).copied().unwrap_or(Ivl::whole());
                    let lo = Ivl::from(alpha.lo);
                    let hi = Ivl::from(alpha.hi);
                    let at_lo = (Ivl::from(1.0) - lo) * a + lo * b;
                    let at_hi = (Ivl::from(1.0) - hi) * a + hi * b;
                    Ivl::new(at_lo.lo.min(at_hi.lo), at_lo.hi.max(at_hi.hi))
                });
                *q.get_mut(j)
                    .ok_or_else(|| invalid("invalid spline workspace"))? = value;
            }
            bezier.push(at(&q, r)?);
        }
    }
    let mut hull: Option<Box3> = None;
    for b in bezier {
        let w = at(&b, 3)?;
        let w = Ivl::new(w.lo.max(min_weight), w.hi);
        if !finite(w) || w.lo <= 0.0 {
            return Err(invalid("unproved spline denominator"));
        }
        let pt = [at(&b, 0)? / w, at(&b, 1)? / w, at(&b, 2)? / w];
        hull = Some(match hull {
            None => pt,
            Some(old) => hull3(old, pt),
        });
    }
    let local = hull.ok_or_else(|| invalid("invalid spline span"))?;
    let result = if shift.is_some() {
        local
    } else {
        core::array::from_fn(|i| axis(anchor_box, i) + axis(local, i))
    };
    if !result.into_iter().all(finite) {
        return Err(invalid("curve enclosure overflows"));
    }
    Ok(result)
}

/// The exact rational polynomial on one nonempty knot span, evaluated in intervals.
fn piece(n: &Nurbs, span: usize, t: Ivl) -> Result<Box3> {
    piece_blossom(n, span, t, None)
}

fn spline_box(n: &Nurbs, range: Ivl) -> Result<Box3> {
    validate(n, range)?;
    spline_box_valid(n, range)
}

/// [`spline_box`] of a spline [`validate`] accepted over `range`.
fn spline_box_valid(n: &Nurbs, range: Ivl) -> Result<Box3> {
    let mut result: Option<Box3> = None;
    // A B-spline curve evaluation's end shortcut returns the end control point on a
    // natural end: the end piece's value there only on a clamped end (equal to it
    // otherwise), so it is hulled in.
    let count = n.cpts().len();
    for (end, index) in [
        (at(n.knots(), n.degree())?, 0),
        (at(n.knots(), count)?, count - 1),
    ] {
        if range.lo <= end && end <= range.hi {
            let point = control_point_box(at(n.cpts(), index)?)?;
            result = Some(result.map_or(point, |old| hull3(old, point)));
        }
    }
    for span in spans_meeting(n.knots(), range) {
        let (a, b) = (at(n.knots(), span)?, at(n.knots(), span + 1)?);
        if span < n.degree() || span >= n.cpts().len() || a >= b || b < range.lo || a > range.hi {
            continue;
        }
        let t = Ivl::new(range.lo.max(a), range.hi.min(b));
        let part = piece(n, span, t)?;
        result = Some(match result {
            None => part,
            Some(old) => core::array::from_fn(|i| {
                old.get(i)
                    .copied()
                    .unwrap_or(Ivl::whole())
                    .hull(part.get(i).copied().unwrap_or(Ivl::whole()))
            }),
        });
    }
    result.ok_or_else(|| invalid("no knot span covers the curve interval"))
}

fn line_box(line: &Line, t: Ivl) -> Result<Box3> {
    let natural = line.natural_interval();
    let step = line.step_interval();
    if !finite(t)
        || !finite(checked_range([natural.min(), natural.max()])?)
        || !finite(checked_range([step.min(), step.max()])?)
    {
        return Err(invalid("non-finite line parameterization"));
    }
    if t.lo < natural.min() || t.hi > natural.max() {
        return Err(invalid("curve gap enclosure does not extrapolate"));
    }
    let u = if line.is_bounded() {
        let length = Ivl::from(natural.max()) - Ivl::from(natural.min());
        if length.lo <= 0.0 || crate::geom::tol::is_zero(natural.length()) {
            return Err(invalid("degenerate line parameterization"));
        }
        let (start, direction) = if line.inside_out() {
            (natural.max(), -1.0)
        } else {
            (natural.min(), 1.0)
        };
        Ivl::from(step.min())
            + (t - Ivl::from(start)) / length
                * Ivl::from(direction)
                * (Ivl::from(step.max()) - Ivl::from(step.min()))
    } else if line.inside_out() {
        Ivl::from(0.0) - t
    } else {
        t
    };
    let p = point_box(line.line_point())?;
    let v = point_box(line.line_vector())?;
    if !line.line_scale().is_finite() {
        return Err(invalid("non-finite line scale"));
    }
    let result = core::array::from_fn(|i| {
        p.get(i).copied().unwrap_or(Ivl::whole())
            + u * v.get(i).copied().unwrap_or(Ivl::whole()) * Ivl::from(line.line_scale())
    });
    if !result.into_iter().all(finite) {
        return Err(invalid("line enclosure overflows"));
    }
    Ok(result)
}

/// Power-basis coefficients of a curve of degree at most three in its own parameter:
/// `P(t) = c[0] + c[1] t + c[2] t^2 + c[3] t^3`, each an enclosure of the exact
/// coefficient.
type Cubic = [Box3; 4];

fn axis(b: Box3, i: usize) -> Ivl {
    b.get(i).copied().unwrap_or(Ivl::whole())
}

fn coefficient(c: &Cubic, k: usize) -> Box3 {
    c.get(k).copied().unwrap_or([Ivl::whole(); 3])
}

/// The stored cubic of a Hermite curve, `P1 + t (D1 + t (C + t D))`: the polynomial
/// `HermiteCurve::evaluate_point` evaluates, with the stored power-basis `C` and `D`
/// (not recomputed from the end data), on its natural interval `[0, 1]`.
fn hermite_cubic(h: &HermiteCurve, t: Ivl) -> Result<Cubic> {
    let natural = h.natural_interval();
    if !finite(t) || t.lo < natural.min() || t.hi > natural.max() {
        return Err(invalid("curve gap enclosure does not extrapolate"));
    }
    let (c, d) = h.power_basis();
    let p1 = point_box(h.start_point())?;
    let d1 = point_box(h.start_derivative())?;
    Ok([p1, d1, point_box(c)?, point_box(d)?])
}

/// The coefficients in `s` of `P(t0 + (t1 - t0) s)`, the Taylor shift of `c` to `t0`
/// scaled by `h = t1 - t0`:
/// `e0 = P(t0)`, `e1 = h P'(t0)`, `e2 = h^2 P''(t0) / 2`, `e3 = h^3 P'''(t0) / 6`.
/// Every operation is an outward-rounded interval operation ([`Ivl`]: each end moved
/// past its rounding error), so each `e_k` holds the exact coefficient.
fn reparameterize(c: &Cubic, t0: f64, t1: f64) -> Cubic {
    let t = Ivl::from(t0);
    let h = Ivl::from(t1) - Ivl::from(t0);
    let (two, three) = (Ivl::from(2.0), Ivl::from(3.0));
    let [a0, a1, a2, a3] = [0, 1, 2, 3].map(|k| coefficient(c, k));
    let at = |b: Box3, i: usize| axis(b, i);
    [
        core::array::from_fn(|i| at(a0, i) + t * (at(a1, i) + t * (at(a2, i) + t * at(a3, i)))),
        core::array::from_fn(|i| h * (at(a1, i) + t * (two * at(a2, i) + three * t * at(a3, i)))),
        core::array::from_fn(|i| h * h * (at(a2, i) + three * t * at(a3, i))),
        core::array::from_fn(|i| h * h * h * at(a3, i)),
    ]
}

/// A box holding the cubic `e0 + e1 s + e2 s^2 + e3 s^3` for every `s` in `[0, 1]`:
/// the hull of its Bernstein coefficients `e0`, `e0 + e1/3`, `e0 + (2 e1 + e2)/3` and
/// `e0 + e1 + e2 + e3`. On `[0, 1]` the cubic is their convex combination (the
/// Bernstein basis is non-negative and sums to one), so it lies in their hull; each is
/// computed in outward-rounded intervals and holds the exact coefficient.
fn bernstein_hull(e: &Cubic) -> Result<Box3> {
    let three = Ivl::from(3.0);
    let two = Ivl::from(2.0);
    let [e0, e1, e2, e3] = [0, 1, 2, 3].map(|k| coefficient(e, k));
    let result: Box3 = core::array::from_fn(|i| {
        let (a, b, c, d) = (axis(e0, i), axis(e1, i), axis(e2, i), axis(e3, i));
        a.hull(a + b / three)
            .hull(a + (two * b + c) / three)
            .hull(a + b + c + d)
    });
    if !result.into_iter().all(finite) {
        return Err(invalid("cubic enclosure overflows"));
    }
    Ok(result)
}

fn hermite_box(h: &HermiteCurve, t: Ivl) -> Result<Box3> {
    bernstein_hull(&reparameterize(&hermite_cubic(h, t)?, t.lo, t.hi))
}

/// Bounds `|P(t) - Q(t)|` over `t` for two Hermite curves at the same parameters: their
/// difference is the cubic with the coefficient differences, enclosed like one curve.
/// Equal stored coefficients give exactly zero.
fn hermite_difference(first: &HermiteCurve, second: &HermiteCurve, t: Ivl) -> Result<f64> {
    let p = hermite_cubic(first, t)?;
    let q = hermite_cubic(second, t)?;
    let delta: Cubic = core::array::from_fn(|k| difference(coefficient(&p, k), coefficient(&q, k)));
    if delta.iter().flatten().all(|d| *d == Ivl::from(0.0)) {
        return Ok(0.0);
    }
    norm(bernstein_hull(&reparameterize(&delta, t.lo, t.hi))?)
}

/// The coefficients in `s` of a Hermite curve or a line over the affine parameter map
/// `t = range[0] + (range[1] - range[0]) s`, `s` in `[0, 1]`: the cubic of
/// [`hermite_cubic`] or the affine `p + u(t) v scale` of [`line_box`]; `None` for the
/// other kinds.
fn polynomial(curve: &Curve, range: [f64; 2]) -> Result<Option<Cubic>> {
    let [r0, r1] = range;
    let t = checked_range(range)?;
    match curve.kind() {
        CurveKind::Hermite(h) => Ok(Some(reparameterize(&hermite_cubic(h, t)?, r0, r1))),
        CurveKind::Line(line) => {
            // The same parameterization checks as the enclosure.
            line_box(line, t)?;
            let natural = line.natural_interval();
            let step = line.step_interval();
            let ds = Ivl::from(r1) - Ivl::from(r0);
            // u = u0 + slope s
            let (u0, slope) = if line.is_bounded() {
                let length = Ivl::from(natural.max()) - Ivl::from(natural.min());
                let (start, direction) = if line.inside_out() {
                    (natural.max(), -1.0)
                } else {
                    (natural.min(), 1.0)
                };
                let rate = Ivl::from(direction) * (Ivl::from(step.max()) - Ivl::from(step.min()));
                (
                    Ivl::from(step.min()) + (Ivl::from(r0) - Ivl::from(start)) / length * rate,
                    ds / length * rate,
                )
            } else if line.inside_out() {
                (Ivl::from(0.0) - Ivl::from(r0), Ivl::from(0.0) - ds)
            } else {
                (Ivl::from(r0), ds)
            };
            let p = point_box(line.line_point())?;
            let v = point_box(line.line_vector())?;
            let scale = Ivl::from(line.line_scale());
            let zero = [Ivl::from(0.0); 3];
            Ok(Some([
                core::array::from_fn(|i| axis(p, i) + u0 * axis(v, i) * scale),
                core::array::from_fn(|i| slope * axis(v, i) * scale),
                zero,
                zero,
            ]))
        }
        _ => Ok(None),
    }
}

/// Encloses a composite over `t`: the hull of its segments' enclosures over the parts of
/// `t` they cover. The segments lie end to end from the first segment's natural minimum,
/// each over its natural interval's length; a segment's parameter is its start plus
/// (`same_sense`) or its end minus the offset into its span, as
/// `CompositeCurve::calculate_bounding_box` maps them. The span ends are accumulated in
/// outward-rounded intervals, so every segment that may meet `t` is included over a range
/// that holds its exact part, clipped to its natural interval. `depth` counts the
/// composites above this one and is refused at [`MAX_GEOMETRY_NESTING`].
fn composite_box(c: &CompositeCurve, t: Ivl, depth: usize) -> Result<Box3> {
    if depth >= MAX_GEOMETRY_NESTING {
        return Err(invalid("composite curves nest too deeply"));
    }
    let natural = c.natural_interval();
    if c.segments().is_empty()
        || !finite(t)
        || !finite(checked_range([natural.min(), natural.max()])?)
        || natural.has_negative_length()
        || t.lo < natural.min()
        || t.hi > natural.max()
    {
        return Err(invalid("curve gap enclosure does not extrapolate"));
    }
    let mut result: Option<Box3> = None;
    let mut start: Option<Ivl> = None;
    for s in c.segments() {
        let seg = s.curve.natural_interval();
        // A segment with an empty interval has no span and does not advance the next
        // one's start (`fixed_segment_target_interval`).
        if seg.has_negative_length() {
            continue;
        }
        if !seg.min().is_finite() || !seg.max().is_finite() {
            return Err(invalid("invalid composite segment interval"));
        }
        let length = Ivl::from(seg.max()) - Ivl::from(seg.min());
        let span_start = start.unwrap_or_else(|| Ivl::from(seg.min()));
        let span_end = span_start + length;
        start = Some(span_end);
        if span_start.lo > t.hi || span_end.hi < t.lo {
            continue;
        }
        // The offset into the span: in [0, length] and in t - span_start.
        let offset = Ivl::new(t.lo, t.hi) - span_start;
        let offset = Ivl::new(offset.lo.max(0.0), offset.hi.min(length.hi));
        if offset.lo > offset.hi || offset.lo.is_nan() || offset.hi.is_nan() {
            continue;
        }
        let local = if s.same_sense {
            Ivl::from(seg.min()) + offset
        } else {
            Ivl::from(seg.max()) - offset
        };
        // The exact segment parameter is in the segment's natural interval.
        let local = Ivl::new(local.lo.max(seg.min()), local.hi.min(seg.max()));
        if local.lo > local.hi || local.lo.is_nan() || local.hi.is_nan() {
            continue;
        }
        let part = curve_box_at(&s.curve, local, depth + 1)?;
        result = Some(match result {
            None => part,
            Some(old) => core::array::from_fn(|i| axis(old, i).hull(axis(part, i))),
        });
    }
    result.ok_or_else(|| invalid("no composite segment covers the curve interval"))
}

/// A conic's position in its natural frame, as coefficients over functions of `t`:
/// `x = cx g_x(t) + x0(t)`, `y = cy g_y(t)` (`Conic::evaluate_point` before its
/// rotation and translation). `x0` is the line's `t`, the same for two lines at the
/// same parameter, so a difference of two conics of one kind is
/// `(cx - cx') g_x, (cy - cy') g_y` exactly.
struct ConicTerms {
    cx: f64,
    gx: Ivl,
    x0: Ivl,
    cy: f64,
    gy: Ivl,
}

fn square(t: Ivl) -> Ivl {
    let p = t * t;
    // The exact square is non-negative; only rounding spill is clipped.
    Ivl::new(p.lo.max(0.0), p.hi)
}

/// `g_x`, `g_y` and `x0` of one conic kind over a parameter range that does not
/// cross an ellipse's branch point `t = 1`.
fn conic_branch(conic: &Conic, t: Ivl, sign: f64) -> Result<ConicTerms> {
    let one = Ivl::from(1.0);
    let two = Ivl::from(2.0);
    let zero = Ivl::from(0.0);
    let (cx, gx, x0, cy, gy) = match conic.conic_type() {
        ConicType::Ellipse => {
            let t2 = square(t);
            let denominator = one + t2;
            (
                conic.a(),
                Ivl::from(sign) * ((one - t2) / denominator),
                zero,
                conic.b(),
                Ivl::from(sign) * ((two * t) / denominator),
            )
        }
        ConicType::Hyperbola => {
            let t2 = square(t);
            let denominator = one - t2;
            if denominator.lo <= 0.0 {
                return Err(invalid("hyperbola parameter at or past its asymptote"));
            }
            (
                conic.a(),
                (one + t2) / denominator,
                zero,
                conic.b(),
                (two * t) / denominator,
            )
        }
        ConicType::Parabola => (conic.a(), square(t), zero, conic.a(), two * t),
        ConicType::Line => (0.0, zero, t, conic.a(), one),
        ConicType::Unknown => return Err(unsupported()),
    };
    Ok(ConicTerms { cx, gx, x0, cy, gy })
}

/// [`ConicTerms`] over `t`, the ellipse's two branches (`t <= 1`, and `t > 1` as
/// `t - 2` with the sign flipped) each enclosed and hulled.
fn conic_terms(conic: &Conic, t: Ivl) -> Result<ConicTerms> {
    let natural = conic.natural_interval();
    if !finite(t) || t.lo < natural.min() || t.hi > natural.max() {
        return Err(invalid("curve gap enclosure does not extrapolate"));
    }
    if !(conic.a().is_finite() && conic.b().is_finite()) {
        return Err(invalid("non-finite conic"));
    }
    if conic.conic_type() != ConicType::Ellipse || t.hi <= 1.0 {
        return conic_branch(conic, t, 1.0);
    }
    let right = conic_branch(conic, Ivl::new(t.lo.max(1.0), t.hi) - Ivl::from(2.0), -1.0)?;
    if t.lo > 1.0 {
        return Ok(right);
    }
    let left = conic_branch(conic, Ivl::new(t.lo, 1.0), 1.0)?;
    Ok(ConicTerms {
        gx: left.gx.hull(right.gx),
        gy: left.gy.hull(right.gy),
        x0: left.x0.hull(right.x0),
        ..left
    })
}

/// Rotates a natural-frame vector as `Conic::evaluate_point` does (its stored
/// sine and cosine, only when the angle is not zero).
fn conic_rotate(conic: &Conic, x: Ivl, y: Ivl) -> [Ivl; 2] {
    if conic.theta_rad() == 0.0 {
        return [x, y];
    }
    let (sin, cos) = conic.sin_cos_theta();
    let (sin, cos) = (Ivl::from(sin), Ivl::from(cos));
    [x * cos + y * sin, y * cos - x * sin]
}

/// Encloses a planar conic (`Conic::evaluate_point`, `z = 0`) over `t`.
fn conic_box(conic: &Conic, t: Ivl) -> Result<Box3> {
    let terms = conic_terms(conic, t)?;
    let x = Ivl::from(terms.cx) * terms.gx + terms.x0;
    let y = Ivl::from(terms.cy) * terms.gy;
    let [x, y] = conic_rotate(conic, x, y);
    let origin = conic.origin();
    if !(origin.x.is_finite() && origin.y.is_finite()) {
        return Err(invalid("non-finite conic"));
    }
    let result = [
        x + Ivl::from(origin.x),
        y + Ivl::from(origin.y),
        Ivl::from(0.0),
    ];
    if !result.into_iter().all(finite) {
        return Err(invalid("conic enclosure overflows"));
    }
    Ok(result)
}

/// Two conics of one kind and one rotation at the same parameters differ by
/// `R ((cx - cx') g_x, (cy - cy') g_y) + (o - o')` exactly, so the bound follows
/// the difference of their coefficients rather than the two curves' widths.
/// `None` when the two are not of that form.
fn conic_difference(first: &Conic, second: &Conic, t: Ivl) -> Result<Option<f64>> {
    if first.conic_type() != second.conic_type()
        || first.theta_rad() != second.theta_rad()
        || first.sin_cos_theta() != second.sin_cos_theta()
    {
        return Ok(None);
    }
    let p = conic_terms(first, t)?;
    let q = conic_terms(second, t)?;
    let coefficient = |a: f64, b: f64| {
        if a == b {
            Ivl::from(0.0)
        } else {
            Ivl::from(a) - Ivl::from(b)
        }
    };
    // The same kind at the same parameter: the same g and x0, so only the
    // coefficients differ.
    let (o, r) = (first.origin(), second.origin());
    if ![o.x, o.y, r.x, r.y].into_iter().all(f64::is_finite) {
        return Err(invalid("non-finite conic"));
    }
    if p.cx == q.cx && p.cy == q.cy && o == r {
        // The same numbers: the same point at every parameter.
        return Ok(Some(0.0));
    }
    let [x, y] = conic_rotate(
        first,
        coefficient(p.cx, q.cx) * p.gx,
        coefficient(p.cy, q.cy) * p.gy,
    );
    norm([
        x + coefficient(o.x, r.x),
        y + coefficient(o.y, r.y),
        Ivl::from(0.0),
    ])
    .map(Some)
}

/// The stored rational B-spline a curve is evaluated through: the B-spline itself,
/// and the conics derived from `SmBSplineCurve` (ellipse or circle, hyperbola,
/// parabola), whose evaluation is their base's (`Curve::evaluate_point`). Their
/// analytic placement and radii are not read: the base is what the edge is.
fn rational_base(curve: &Curve) -> Result<Option<&Nurbs>> {
    let base = match curve.kind() {
        CurveKind::BSpline(b) => b,
        CurveKind::Ellipse(e) => e.base(),
        CurveKind::Hyperbola(h) => h.base(),
        CurveKind::Parabola(p) => p.base(),
        _ => return Ok(None),
    };
    base.gw_nurb()
        .map(Some)
        .ok_or_else(|| invalid("missing spline data"))
}

/// A surface's point and first partials over a uv box: `value` holds `S(u, v)` for
/// every `(u, v)` of the box. Where the partials were asked for, `su` and `sv` hold
/// `dE/du` and `dE/dv` of a continuously differentiable extension `E` of the
/// evaluation over the box, and `slack` bounds `|S - E|` there: a B-spline surface is
/// its own extension (slack 0); a plane that clamps its parameters extends to its
/// unclamped affine map.
struct SurfaceJet {
    value: Box3,
    su: Box3,
    sv: Box3,
    slack: f64,
}

fn v3_box(v: V3<Ivl>) -> Box3 {
    [v.x, v.y, v.z]
}

fn hull3(a: Box3, b: Box3) -> Box3 {
    core::array::from_fn(|i| axis(a, i).hull(axis(b, i)))
}

/// The span `KnotVector::find_span` evaluates at and past one end of the knots: the last
/// (`end`) or first span at least `1e-12` wide, its `knot_tol`.
fn end_span(knots: &[f64], p: usize, n: usize, end: bool) -> Result<usize> {
    const KNOT_TOL: f64 = 1.0e-12;
    let last = n
        .checked_sub(1)
        .filter(|&l| l >= p)
        .ok_or_else(|| invalid("invalid surface knots"))?;
    let narrow = |i: usize| -> Result<bool> { Ok(at(knots, i + 1)? < at(knots, i)? + KNOT_TOL) };
    let mut i = if end { last } else { p };
    if end {
        while narrow(i)? && i > p {
            i -= 1;
        }
    } else {
        while narrow(i)? && i < last {
            i += 1;
        }
    }
    Ok(i)
}

/// The parts of `t` with the polynomial piece the B-spline surface evaluation takes on
/// each: past either end of the knots (and on it) the end span `find_span` picks, so
/// the evaluation's extrapolation is enclosed; inside, every piece whose closed span
/// meets `t` ([`knot_cuts`], both pieces at a knot). A knot line where the surface is
/// discontinuous is refused inside `t`; at `t`'s upper end the piece right of it, which
/// the evaluation takes there, is added. On an end knot itself the evaluation takes the end control row
/// (`KnotVector::basis_eval_into`), which is that piece's value only when the end is
/// clamped and its span is the one `find_span` picks; otherwise a box reaching the end
/// is refused.
fn surface_parts(knots: &[f64], p: usize, n: usize, t: Ivl) -> Result<Vec<(f64, f64, usize)>> {
    let first = at(knots, p)?;
    let last = at(knots, n)?;
    if first.partial_cmp(&last) != Some(core::cmp::Ordering::Less) || !finite(t) {
        return Err(invalid("invalid surface knots or parameter enclosure"));
    }
    let multiplicity = |k: f64| knots.iter().filter(|&&x| x == k).count();
    let mut parts = Vec::new();
    if t.lo <= first {
        let span = end_span(knots, p, n, false)?;
        if span != p || multiplicity(first) <= p {
            return Err(unsupported());
        }
        parts.push((t.lo, t.hi.min(first), span));
    }
    if t.hi >= last {
        let span = end_span(knots, p, n, true)?;
        if span + 1 != n || multiplicity(last) <= p {
            return Err(unsupported());
        }
        parts.push((t.lo.max(last), t.hi, span));
    }
    // The piece right of a jump at the box's upper end (on a point, `knot_cuts` already
    // returns both pieces).
    if first < t.hi && t.hi < last && t.lo < t.hi && multiplicity(t.hi) > p {
        parts.extend(knot_cuts(knots, p, n, t.hi, t.hi, 0)?);
    }
    let (lo, hi) = (t.lo.max(first), t.hi.min(last));
    if lo <= hi {
        parts.extend(knot_cuts(knots, p, n, lo, hi, 0)?);
    }
    Ok(parts)
}

/// Encloses a surface's point (and with `partials` its first partials) over the uv box
/// `u` x `v`, where `Surface::evaluate_point` evaluates it: a B-spline surface (not in
/// the power-basis form) by its rational pieces ([`nurbs_partials_within_span_centred`], exact
/// point derivatives at the part's middle and their Taylor enclosure, the weights proved
/// positive), the extrapolated end pieces included, or `None` where a piece's weight is
/// not proved positive over the box; a plane by its affine map, on the analytic domain
/// it clamps to. Other surface kinds are refused.
fn surface_jet(surface: &Surface, u: Ivl, v: Ivl, partials: bool) -> Result<Option<SurfaceJet>> {
    if !finite(u) || !finite(v) {
        return Err(invalid("non-finite surface parameter enclosure"));
    }
    let lk = usize::from(partials);
    match surface.kind() {
        SurfaceKind::BSpline(s) => {
            if s.form() == BSplineSurfaceForm::Polynomial {
                return Err(unsupported());
            }
            // The evaluation takes the net's rationality from its first point and a
            // surface's points are 3D: refuse other storage outright.
            let (_, _, cps) = s.control_points()?;
            let rational = cps.first().is_some_and(|c| c.w != NOW);
            if cps.iter().any(|c| (c.w != NOW) != rational || c.z == NOZ) {
                return Err(invalid("mixed homogeneous coordinate storage"));
            }
            let net = SurfaceNet::of(s).map_err(|_| invalid("invalid surface data"))?;
            let us = surface_parts(&net.u, net.p, net.nu, u)?;
            let vs = surface_parts(&net.v, net.q, net.nv, v)?;
            let mut out: Option<Partials<Ivl>> = None;
            for &(a0, a1, ku) in &us {
                for &(b0, b1, kv) in &vs {
                    // A weight not proved positive over this box: a smaller box may prove it.
                    let Ok(p) =
                        nurbs_partials_within_span_centred(&net, ku, kv, a0, a1, b0, b1, lk)
                    else {
                        return Ok(None);
                    };
                    out = Some(match out {
                        None => p,
                        Some(h) => partials_hull(h, &p, lk),
                    });
                }
            }
            let jet = out.ok_or_else(|| invalid("no surface piece covers the parameters"))?;
            let result = SurfaceJet {
                value: v3_box(jet.at(0, 0)),
                su: v3_box(jet.at(1, 0)),
                sv: v3_box(jet.at(0, 1)),
                slack: 0.0,
            };
            let used = [result.value].into_iter().chain(
                partials
                    .then_some([result.su, result.sv])
                    .into_iter()
                    .flatten(),
            );
            if !used.flatten().all(finite) {
                return Err(invalid("surface enclosure overflows"));
            }
            Ok(Some(result))
        }
        SurfaceKind::Plane(plane) => plane_jet(plane, u, v).map(Some),
        _ => Err(unsupported()),
    }
}

/// A plane's point and partials over `u` x `v`: `origin + u su X + v sv Y` at the
/// parameters clamped to the analytic domain (`Plane::evaluate_point`, unless its
/// out-of-bounds evaluation is enabled). Clamping is monotone, so the clamped box's ends
/// are the clamped ends. The partials are those of the unclamped affine map `E`, and
/// `|S - E| = |su X (c(u) - u) + sv Y (c(v) - v)|`, where `|c(u) - u|` is `u`'s distance
/// from the domain, at most the box's overshoot past it: that bounds the slack.
fn plane_jet(plane: &Plane, u: Ivl, v: Ivl) -> Result<SurfaceJet> {
    let position = plane.position();
    let scale = plane.uv_scale();
    let o = point_box(position.origin())?;
    let x = point_box(position.x_axis())?;
    let y = point_box(position.y_axis())?;
    if !scale.x.is_finite() || !scale.y.is_finite() {
        return Err(invalid("non-finite plane scale"));
    }
    let (mut cu, mut cv) = (u, v);
    let (mut over_u, mut over_v) = (0.0_f64, 0.0_f64);
    if !plane.is_out_of_bounds_enabled() {
        let d = plane.step_uv_domain();
        let (u0, u1, v0, v1) = (d.u_min(), d.u_max(), d.v_min(), d.v_max());
        if !(u0 <= u1 && v0 <= v1) {
            return Err(invalid("invalid plane domain"));
        }
        let clamp = |t: Ivl, lo: f64, hi: f64| Ivl::new(t.lo.max(lo).min(hi), t.hi.max(lo).min(hi));
        let over = |t: Ivl, lo: f64, hi: f64| {
            (Ivl::from(lo) - Ivl::from(t.lo))
                .hi
                .max((Ivl::from(t.hi) - Ivl::from(hi)).hi)
                .max(0.0)
        };
        over_u = over(u, u0, u1);
        over_v = over(v, v0, v1);
        cu = clamp(u, u0, u1);
        cv = clamp(v, v0, v1);
    }
    let (sx, sy) = (Ivl::from(scale.x), Ivl::from(scale.y));
    let partial =
        |axis_box: Box3, s: Ivl| -> Box3 { core::array::from_fn(|i| s * axis(axis_box, i)) };
    let value: Box3 =
        core::array::from_fn(|i| axis(o, i) + cu * sx * axis(x, i) + cv * sy * axis(y, i));
    let (su, sv) = (partial(x, sx), partial(y, sy));
    let slack =
        (Ivl::from(norm(su)?) * Ivl::from(over_u) + Ivl::from(norm(sv)?) * Ivl::from(over_v)).hi;
    if !slack.is_finite() {
        return Err(invalid("plane enclosure overflows"));
    }
    let result = SurfaceJet {
        value,
        su,
        sv,
        slack,
    };
    if ![result.value, result.su, result.sv]
        .into_iter()
        .flatten()
        .all(finite)
    {
        return Err(invalid("plane enclosure overflows"));
    }
    Ok(result)
}

/// The uv box of a curve on a surface over `t`: its parameter curve's enclosure.
fn uv_box(c: &CrvOnSurf, t: Ivl, depth: usize) -> Result<[Ivl; 2]> {
    if depth >= MAX_GEOMETRY_NESTING {
        return Err(invalid("curve nesting exceeds the geometry limit"));
    }
    let uv = curve_box_at(c.uv_curve(), t, depth + 1)?;
    Ok([axis(uv, 0), axis(uv, 1)])
}

/// Encloses a curve on a surface over `t`: the surface over the box of its parameter
/// curve there (`CrvOnSurf::evaluate_point`).
fn on_surface_box(c: &CrvOnSurf, t: Ivl, depth: usize) -> Result<Box3> {
    split_surface_box(t, depth, |t| {
        let [u, v] = uv_box(c, t, depth)?;
        Ok(surface_jet(c.surface(), u, v, false)?.map(|j| j.value))
    })
}

/// The most halvings of a parameter range [`split_surface_box`] makes.
const SURFACE_SPLITS: usize = 6;

/// The hull of `enclose` over `t`, or over halves of `t` where a box is not enclosed
/// (a rational surface's weight not proved positive over it), at most
/// [`SURFACE_SPLITS`] halvings deep, from an explicit stack in a fixed order. Only an
/// outermost curve (`depth` 0) is split, so nested surface curves cannot multiply the
/// work: the calls stay at most `2^(SURFACE_SPLITS+1)` times the nesting depth.
fn split_surface_box(
    t: Ivl,
    depth: usize,
    enclose: impl Fn(Ivl) -> Result<Option<Box3>>,
) -> Result<Box3> {
    let limit = if depth == 0 { SURFACE_SPLITS } else { 0 };
    let mut stack = vec![(t, 0_usize)];
    let mut out: Option<Box3> = None;
    while let Some((t, level)) = stack.pop() {
        if let Some(b) = enclose(t)? {
            out = Some(out.map_or(b, |h| hull3(h, b)));
            continue;
        }
        let m = 0.5 * (t.lo + t.hi);
        if level >= limit || !(t.lo < m && m < t.hi) {
            return Err(invalid("surface weights not proved positive"));
        }
        stack.push((Ivl::new(m, t.hi), level + 1));
        stack.push((Ivl::new(t.lo, m), level + 1));
    }
    out.ok_or_else(|| invalid("no surface box encloses the curve"))
}

/// The uv box of an iso curve over `t`: `(iso, t)` for constant `u`, else `(t, iso)`.
fn iso_uv(c: &IsoCurve, t: Ivl) -> Result<[Ivl; 2]> {
    let iso = c.iso_parameter();
    if !iso.is_finite() || !finite(t) {
        return Err(invalid("non-finite iso parameter"));
    }
    Ok(if c.surf_param() == SurfParamType::U {
        [Ivl::from(iso), t]
    } else {
        [t, Ivl::from(iso)]
    })
}

/// Encloses an iso curve over `t`: its surface over the iso line's uv box
/// (`IsoCurve::evaluate_point`).
fn iso_box(c: &IsoCurve, t: Ivl, depth: usize) -> Result<Box3> {
    split_surface_box(t, depth, |t| {
        let [u, v] = iso_uv(c, t)?;
        Ok(surface_jet(c.surface(), u, v, false)?.map(|j| j.value))
    })
}

/// Encloses a tangent field over `t` (`field_point`): the start tangent below its
/// natural interval's start plus `1e-8 + EFF_ZERO`, the end tangent above its end less
/// that, and between them the projection `v - (v.n) n` of `v = s dt + e (1 - dt)`,
/// `dt` in `[0, 1]`, onto the plane of a unit normal `n`. That projection `p` is
/// orthogonal to `v - p`, so it lies on the sphere with diameter `v` (Thales): within
/// `|v|/2` of `v/2`, whatever the normal. As `v` lies on the segment from `s` to `e`,
/// each coordinate is within `max(|s|, |e|)/2` of the segment's half, a box that holds
/// the field for every surface and parameter curve. It is widened by `1e-12` of that
/// radius, past a normal of norm `1 +- 4e-13` and the evaluation's rounding.
fn tangent_field_box(c: &TangentFieldCurve, t: Ivl) -> Result<Box3> {
    const PARAM_TOL: f64 = 1.0e-8;
    let m = c.members();
    let s = point_box(m.start_tangent)?;
    let e = point_box(m.end_tangent)?;
    let natural = c.base().uv_curve().natural_interval();
    if !finite(t) || !natural.min().is_finite() || !natural.max().is_finite() {
        return Err(invalid("non-finite tangent field interval"));
    }
    // The comparisons `field_point` makes, in the same floating-point operations.
    let below = natural.min() + PARAM_TOL + EFF_ZERO;
    let above = natural.max() - PARAM_TOL - EFF_ZERO;
    // `field_point` takes `s` for t < below, else `e` for t > above, else the projection.
    let starts = t.lo < below;
    let ends = t.hi >= below && t.hi > above;
    let between = t.lo.max(below) <= t.hi.min(above);
    let mut out: Option<Box3> = None;
    for (taken, b) in [(starts, s), (ends, e)] {
        if taken {
            out = Some(out.map_or(b, |o| hull3(o, b)));
        }
    }
    if between {
        out = Some(match out {
            Some(o) => hull3(o, projection_box(c, s, e)?),
            None => projection_box(c, s, e)?,
        });
    }
    let out = out.ok_or_else(|| invalid("empty tangent field parameter enclosure"))?;
    if !out.into_iter().all(finite) {
        return Err(invalid("tangent field enclosure overflows"));
    }
    Ok(out)
}

/// The Thales box of a tangent field's projections (see [`tangent_field_box`]), for a
/// surface whose `evaluate_normal` is proved at most `1 + 4e-13` long: a B-spline
/// surface's (`base_evaluate_normal` divides every candidate by its length, or returns
/// zero) or a plane's stored axis, checked here. Other kinds are refused.
fn projection_box(c: &TangentFieldCurve, s: Box3, e: Box3) -> Result<Box3> {
    match c.base().surface().kind() {
        SurfaceKind::Plane(plane) => {
            if norm(point_box(plane.evaluate_normal())?)? > 1.0 + 4.0e-13 {
                return Err(invalid("plane normal not of unit length"));
            }
        }
        SurfaceKind::BSpline(_) => {}
        _ => return Err(unsupported()),
    }
    let radius = Ivl::from(norm(s)?.max(norm(e)?));
    let reach = radius / Ivl::from(2.0) + radius * Ivl::from(1.0e-12);
    let half = Ivl::from(0.5);
    Ok(core::array::from_fn(|i| {
        let (a, b) = (axis(s, i) * half, axis(e, i) * half);
        let lo = a.hull(b) - reach;
        let hi = a.hull(b) + reach;
        Ivl::new(lo.lo, hi.hi)
    }))
}

/// The rate `dP/dt` of a line over `t` (the slope of [`line_box`]'s map), after its
/// checks.
fn line_rate(line: &Line, t: Ivl) -> Result<Box3> {
    line_box(line, t)?;
    let natural = line.natural_interval();
    let step = line.step_interval();
    let slope = if line.is_bounded() {
        let length = Ivl::from(natural.max()) - Ivl::from(natural.min());
        let direction = if line.inside_out() { -1.0 } else { 1.0 };
        Ivl::from(direction) * (Ivl::from(step.max()) - Ivl::from(step.min())) / length
    } else if line.inside_out() {
        Ivl::from(-1.0)
    } else {
        Ivl::from(1.0)
    };
    let v = point_box(line.line_vector())?;
    let scale = Ivl::from(line.line_scale());
    Ok(core::array::from_fn(|i| slope * axis(v, i) * scale))
}

/// The rate of a Hermite curve over `t`: its derivative cubic `D1 + 2 C t + 3 D t^2`,
/// enclosed by its Bernstein hull.
fn hermite_rate(h: &HermiteCurve, t: Ivl) -> Result<Box3> {
    let c = hermite_cubic(h, t)?;
    let (two, three) = (Ivl::from(2.0), Ivl::from(3.0));
    let derivative: Cubic = [
        coefficient(&c, 1),
        coefficient(&c, 2).map(|x| two * x),
        coefficient(&c, 3).map(|x| three * x),
        [Ivl::from(0.0); 3],
    ];
    bernstein_hull(&reparameterize(&derivative, t.lo, t.hi))
}

/// The rate of a positive-weight B-spline over `t` inside its knots, where it is
/// continuous over `t` (no knot strictly inside of multiplicity above the degree):
/// each piece's homogeneous derivatives at the part's middle, their Taylor enclosure
/// and the quotient rule ([`curve_derivs_over`]); `None` across a discontinuity.
fn spline_rate(n: &Nurbs, t: Ivl) -> Result<Option<Box3>> {
    validate(n, t)?;
    spline_rate_valid(n, &spline_data(n)?, t)
}

/// A spline's data as [`curve_derivs_over`] reads it: its homogeneous control points.
fn spline_data(n: &Nurbs) -> Result<NurbsCurve> {
    #[cfg(test)]
    tests::read_whole_spline();
    let mut pw = Vec::new();
    for &c in n.cpts() {
        let h = homogeneous(c)?;
        pw.extend(h.iter().map(|x| x.lo));
    }
    Ok(NurbsCurve {
        p: n.degree(),
        n: n.cpts().len(),
        u: n.knots().to_vec(),
        pw,
    })
}

/// [`spline_rate`] of a spline [`validate`] accepted over `t`, whose data is `cn`
/// ([`spline_data`]).
fn spline_rate_valid(n: &Nurbs, cn: &NurbsCurve, t: Ivl) -> Result<Option<Box3>> {
    let p = n.degree();
    let knots = n.knots();
    let (first, last) = (at(knots, p)?, at(knots, n.cpts().len())?);
    // The knots strictly above `t.lo` and up to `t.hi`, found by bisection (the knots are
    // nondecreasing); none when an end of `t` is not a number, which no knot exceeds or
    // reaches.
    let inside = if t.lo.is_nan() || t.hi.is_nan() {
        &[][..]
    } else {
        let from = knots.partition_point(|&k| k <= t.lo);
        let to = knots.partition_point(|&k| k <= t.hi);
        knots.get(from..to).unwrap_or(&[])
    };
    // Discontinuous where a knot inside the range, or at its upper end (the evaluation
    // takes the next piece there), has multiplicity above the degree; and on an
    // unclamped natural end, where the evaluation fails or is the end control point.
    if inside
        .iter()
        .any(|&k| k < last && multiplicity(knots, k) > p)
        || (t.lo <= first && multiplicity(knots, first) <= p)
        || (t.hi >= last && multiplicity(knots, last) <= p)
    {
        return Ok(None);
    }
    let d = curve_derivs_over(cn, t, 1, None).map_err(|_| invalid("unproved spline rate"))?;
    let rate = v3_box(
        d.get(1)
            .copied()
            .ok_or_else(|| invalid("missing spline rate"))?,
    );
    if !rate.into_iter().all(finite) {
        return Err(invalid("spline rate overflows"));
    }
    Ok(Some(rate))
}

/// For a curve `P` that is continuous over `t`, a continuous, piecewise differentiable
/// extension `E` of it there given by an enclosure of `dE/dt` over every parameter of
/// `t` where `E` is differentiable, and a bound on `|P - E|` over `t`. Lines, Hermite
/// curves and positive-weight B-splines (and the conics evaluated through them) are
/// their own extension (bound 0). A curve on a surface takes the chain rule
/// `Eu u' + Ev v'` over the parameter curve's boxes (that curve its own extension) and an
/// iso curve `Ev` for constant `u`, else `Eu`, with the surface's slack
/// ([`SurfaceJet`]). `None` for other kinds, or where the curve may be discontinuous over
/// `t`.
fn curve_rate(curve: &Curve, t: Ivl, depth: usize) -> Result<Option<(Box3, f64)>> {
    match curve.kind() {
        CurveKind::Line(l) => return line_rate(l, t).map(|r| Some((r, 0.0))),
        CurveKind::Hermite(h) => return hermite_rate(h, t).map(|r| Some((r, 0.0))),
        CurveKind::CrvOnSurf(c) => {
            let [u, v] = uv_box(c, t, depth)?;
            let Some((r, 0.0)) = curve_rate(c.uv_curve(), t, depth + 1)? else {
                return Ok(None);
            };
            let Some(jet) = surface_jet(c.surface(), u, v, true)? else {
                return Ok(None);
            };
            let (du, dv) = (axis(r, 0), axis(r, 1));
            let rate = core::array::from_fn(|i| axis(jet.su, i) * du + axis(jet.sv, i) * dv);
            return Ok(Some((rate, jet.slack)));
        }
        CurveKind::Iso(c) => {
            let [u, v] = iso_uv(c, t)?;
            let Some(jet) = surface_jet(c.surface(), u, v, true)? else {
                return Ok(None);
            };
            let rate = if c.surf_param() == SurfParamType::U {
                jet.sv
            } else {
                jet.su
            };
            return Ok(Some((rate, jet.slack)));
        }
        _ => {}
    }
    match rational_base(curve)? {
        Some(n) => Ok(spline_rate(n, t)?.map(|r| (r, 0.0))),
        None => Ok(None),
    }
}

fn curve_box(curve: &Curve, range: Ivl) -> Result<Box3> {
    curve_box_at(curve, range, 0)
}

/// [`curve_box`] for a curve nested `depth` composites deep.
fn curve_box_at(curve: &Curve, range: Ivl, depth: usize) -> Result<Box3> {
    match curve.kind() {
        CurveKind::Line(l) => return line_box(l, range),
        CurveKind::Conic(c) => return conic_box(c, range),
        CurveKind::Hermite(h) => return hermite_box(h, range),
        CurveKind::Composite(c) => return composite_box(c, range, depth),
        CurveKind::CrvOnSurf(c) => return on_surface_box(c, range, depth),
        CurveKind::Iso(c) => return iso_box(c, range, depth),
        CurveKind::TangentField(c) => return tangent_field_box(c, range),
        _ => {}
    }
    match rational_base(curve)? {
        Some(n) => spline_box(n, range),
        None => Err(unsupported()),
    }
}

/// Outward-rounded boxes that together hold every point of `curve` over the parameters
/// between `a` and `b`: lines, positive-weight B-splines (and the conics evaluated through
/// them), planar conics, Hermite curves and composites; an error for the other kinds, as [`curve_to_point`]'s.
///
/// A B-spline is covered on each knot span that meets the range, in `parts` equal pieces of
/// the span's part of it: each piece's interval evaluation, cut down to the box of the span's
/// control points (with positive weights the span lies in their convex hull; an interval
/// evaluation of a rational span can be far wider than the curve). A line, planar conic,
/// Hermite curve or composite is covered by its enclosure over `parts` equal pieces of the
/// range.
pub fn curve_cover(curve: &Curve, a: f64, b: f64, parts: u32) -> Result<Vec<Box3>> {
    let range = checked_range([a, b])?;
    let parts = parts.max(1);
    let cut = |t: Ivl, i: u32| {
        let at = |j: u32| {
            if j == parts {
                t.hi
            } else {
                t.lo + (t.hi - t.lo) * f64::from(j) / f64::from(parts)
            }
        };
        Ivl::new(at(i), at(i + 1))
    };
    let base = match curve.kind() {
        CurveKind::Line(_)
        | CurveKind::Conic(_)
        | CurveKind::Hermite(_)
        | CurveKind::Composite(_)
        | CurveKind::CrvOnSurf(_)
        | CurveKind::Iso(_)
        | CurveKind::TangentField(_) => None,
        _ => Some(rational_base(curve)?.ok_or_else(unsupported)?),
    };
    let mut out = Vec::new();
    let Some(n) = base else {
        for i in 0..parts {
            out.push(curve_box(curve, cut(range, i))?);
        }
        return Ok(out);
    };
    validate(n, range)?;
    let p = n.degree();
    for (span, pair) in n.knots().windows(2).enumerate() {
        let [ka, kb] = pair else {
            continue;
        };
        if span < p || span >= n.cpts().len() || ka >= kb || *kb < range.lo || *ka > range.hi {
            continue;
        }
        let first = span
            .checked_sub(p)
            .ok_or_else(|| invalid("invalid spline span"))?;
        let mut hull: Option<Box3> = None;
        for j in 0..=p {
            let h = homogeneous(at(n.cpts(), first + j)?)?;
            let w = at(&h, 3)?;
            let point = [at(&h, 0)? / w, at(&h, 1)? / w, at(&h, 2)? / w];
            hull = Some(match hull {
                None => point,
                Some(old) => core::array::from_fn(|i| {
                    let (o, q) = (old.get(i).copied(), point.get(i).copied());
                    o.unwrap_or(Ivl::whole()).hull(q.unwrap_or(Ivl::whole()))
                }),
            });
        }
        let hull = hull.ok_or_else(|| invalid("invalid spline span"))?;
        let t = Ivl::new(range.lo.max(*ka), range.hi.min(*kb));
        for i in 0..parts {
            let eval = piece(n, span, cut(t, i))?;
            let both: Box3 = core::array::from_fn(|axis| {
                let h = hull.get(axis).copied().unwrap_or(Ivl::whole());
                let e = eval.get(axis).copied().unwrap_or(Ivl::whole());
                Ivl::new(h.lo.max(e.lo), h.hi.min(e.hi))
            });
            // both hold the curve, so they meet; if rounding says otherwise, the hull alone
            out.push(if both.iter().all(|x| x.lo <= x.hi) {
                both
            } else {
                hull
            });
        }
    }
    if out.is_empty() {
        return Err(invalid("no knot span covers the curve interval"));
    }
    Ok(out)
}

/// An upper bound for point-to-curve distance using an exact point of the curve.
pub(crate) fn point_at_curve(point: Point3, curve: &Curve, parameter: f64) -> Result<f64> {
    norm(difference(
        point_box(point)?,
        curve_box(curve, checked_range([parameter, parameter])?)?,
    ))
}

/// Bounds the whole curve's distance from a point (the geometry a squeeze removes): the
/// farthest of [`curve_cover`]'s boxes over the interval and of the curve's boxes at the
/// interval's two ends. A B-spline span's box is cut to the box of its control points, so the
/// bound follows the curve's own size: the interval evaluation of a span alone widens with the
/// distance of its points from the origin (`(1 - a) p + a q` with `a` in `[0, 1]` spans
/// `[0, |p| + |q|]` even where `p = q`). The end boxes hold what the evaluation returns at a
/// natural end, the end control point ([`spline_box`]), which no span holds on an unclamped end.
pub(crate) fn curve_to_point(curve: &Curve, interval: &Extent1d, point: Point3) -> Result<f64> {
    if !matches!(
        curve.kind(),
        CurveKind::Line(_)
            | CurveKind::Conic(_)
            | CurveKind::Hermite(_)
            | CurveKind::Composite(_)
            | CurveKind::CrvOnSurf(_)
            | CurveKind::Iso(_)
            | CurveKind::TangentField(_)
    ) {
        if let Some(n) = rational_base(curve)? {
            let range = checked_range([interval.min(), interval.max()])?;
            validate(n, range)?;
            let p = point_box(point)?;
            let mut far = 0.0_f64;
            let count = n.cpts().len();
            for (end, index) in [
                (at(n.knots(), n.degree())?, 0),
                (at(n.knots(), count)?, count - 1),
            ] {
                if range.lo <= end && end <= range.hi {
                    let pt = control_point_box(at(n.cpts(), index)?)?;
                    far = far.max(norm(difference(pt, p))?);
                }
            }
            let mut covered = false;
            for (span, pair) in n.knots().windows(2).enumerate() {
                let [ka, kb] = pair else {
                    continue;
                };
                if span < n.degree()
                    || span >= count
                    || ka >= kb
                    || *kb < range.lo
                    || *ka > range.hi
                {
                    continue;
                }
                covered = true;
                let t = Ivl::new(range.lo.max(*ka), range.hi.min(*kb));
                let delta = piece_blossom(n, span, t, Some(point))?;
                far = far.max(norm(delta)?);
            }
            if !covered {
                return Err(invalid("no knot span covers the curve interval"));
            }
            if !far.is_finite() {
                return Err(invalid("non-finite curve-to-point bound"));
            }
            return Ok(far);
        }
    }
    let p = point_box(point)?;
    let ends = [interval.min(), interval.max()]
        .into_iter()
        .map(|t| curve_box(curve, checked_range([t, t])?));
    let mut far = 0.0_f64;
    for piece in curve_cover(curve, interval.min(), interval.max(), 1)?
        .into_iter()
        .map(Ok)
        .chain(ends)
    {
        let piece = piece?;
        let d = norm(difference(piece, p))?;
        if !d.is_finite() {
            return Err(invalid("non-finite curve-to-point bound"));
        }
        far = far.max(d);
    }
    Ok(far)
}

/// Cells the mean-value pair bound starts from, the most it encloses, and its most
/// halvings of a starting cell.
const CENTRED_CELLS: u32 = 32;
const CENTRED_BUDGET: usize = 4096;
const CENTRED_DEPTH: u32 = 24;

/// Whether [`centred`] stops halving a cell whose derivative term is within the rounding
/// of the difference at its middle. The bound always does ([`curves`]); the tests also
/// halve such cells on, as the bound did before, to compare the two.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Halving {
    StopsAtRounding,
    #[cfg(test)]
    PastRounding,
}

/// One curve of [`centred`]'s pair, ready to be enclosed on each of its cells. A spline
/// (a curve [`curve_box`] and [`curve_rate`] enclose through [`spline_box`] and
/// [`spline_rate`]) is checked by [`validate`] and has its data taken once, not again in
/// every cell: both read every control point, where a cell's enclosure reads the `p + 1`
/// of each span it meets. Any other curve, and a spline [`validate`] refuses, is enclosed
/// on each cell by [`curve_box`] and [`curve_rate`] themselves.
enum Celled<'a> {
    Spline(&'a Nurbs, NurbsCurve),
    Other(&'a Curve),
}

impl<'a> Celled<'a> {
    fn of(curve: &'a Curve) -> Self {
        if let Ok(Some(n)) = rational_base(curve) {
            // At the start of the spline's interval [`validate`] decides on its storage
            // alone: accepted there, it decides on any other range as [`validate_range`]
            // does.
            if let Ok(start) = at(n.knots(), n.degree()) {
                if validate(n, Ivl::from(start)).is_ok() {
                    if let Ok(cn) = spline_data(n) {
                        return Celled::Spline(n, cn);
                    }
                }
            }
        }
        Celled::Other(curve)
    }

    /// [`curve_box`] of the curve over `range`.
    fn enclosure(&self, range: Ivl) -> Result<Box3> {
        match self {
            Celled::Spline(n, _) => {
                validate_range(n, range)?;
                spline_box_valid(n, range)
            }
            Celled::Other(curve) => curve_box(curve, range),
        }
    }

    /// [`curve_rate`] of the curve over `t`, `None` where it fails.
    fn rate(&self, t: Ivl) -> Option<(Box3, f64)> {
        match self {
            Celled::Spline(n, cn) => {
                validate_range(n, t).ok()?;
                spline_rate_valid(n, cn, t).ok().flatten().map(|r| (r, 0.0))
            }
            Celled::Other(curve) => curve_rate(curve, t, 0).ok().flatten(),
        }
    }
}

/// Bounds `|P(x(s)) - Q(y(s))|` over `s` in `[0, 1]`, `x` and `y` the affine maps from
/// `a` and `b`, by a mean-value (centred) form on parameter cells: on a cell `S` with
/// middle `m`, every coordinate of `g = P(x) - Q(y)` is `g(m) + g'(xi) (s - m)` for
/// some `xi` in `S` (`g` is continuous and piecewise differentiable there, so it is the
/// integral of its derivative), and `g' = P' (a1 - a0) - Q' (b1 - b0)` is enclosed from
/// the curves' rate enclosures ([`curve_rate`]); a curve enclosed through an extension
/// `E` within `e` of it adds `2 e` (at `s` and at `m`). Each cell's bound is the smaller of that
/// and the plain difference of the cell's boxes, so it is never worse than the cell
/// enclosure. Cells are refined level by level, in a fixed order (the result is
/// deterministic and the loop bounded): a cell whose derivative term is not small
/// against its bound, nor within the rounding of the difference at its middle (halving
/// shrinks the derivative term but leaves that rounding, so where the curves agree to
/// rounding no halving lowers the bound by more than the derivative term), and whose
/// bound exceeds every accepted one is halved, while the
/// cells enclosed stay within [`CENTRED_BUDGET`] and the halvings within
/// [`CENTRED_DEPTH`]; every cell's bound is valid whether or not it is halved, so the
/// largest bound of the cells kept is the result, returned with the number of cells
/// enclosed. A cell where either rate is not
/// enclosed (a curve without one, or one discontinuous there) takes the plain bound and
/// is halved like any other. A cell whose bound is at most `enough` is not halved: a result
/// of at most `enough` is a bound that halving might lower, one past `enough` is the same as
/// without it, as long as the budget lasts.
fn centred(
    first: &Curve,
    a: [f64; 2],
    ar: Ivl,
    second: &Curve,
    b: [f64; 2],
    br: Ivl,
    (halving, enough): (Halving, f64),
) -> Result<(f64, usize)> {
    let mapped = |range: [f64; 2], s: Ivl, clip: Ivl| {
        let x = Ivl::from(range[0]) * (Ivl::from(1.0) - s) + Ivl::from(range[1]) * s;
        // Clip only the rounding spill of the affine parameter map.
        Ivl::new(x.lo.max(clip.lo), x.hi.min(clip.hi))
    };
    let da = Ivl::from(a[1]) - Ivl::from(a[0]);
    let db = Ivl::from(b[1]) - Ivl::from(b[0]);
    let (p_curve, q_curve) = (Celled::of(first), Celled::of(second));
    let cell = |s0: f64, s1: f64| -> Result<(f64, bool)> {
        let s = Ivl::new(s0, s1);
        let (x, y) = (mapped(a, s, ar), mapped(b, s, br));
        let plain = norm(difference(p_curve.enclosure(x)?, q_curve.enclosure(y)?))?;
        let at_m = Ivl::from(0.5 * (s0 + s1));
        let rates = (p_curve.rate(x), q_curve.rate(y));
        let (Some((p, sp)), Some((q, sq))) = rates else {
            return Ok((plain, false));
        };
        let gm = difference(
            p_curve.enclosure(mapped(a, at_m, ar))?,
            q_curve.enclosure(mapped(b, at_m, br))?,
        );
        let ds = s - at_m;
        let slope: Box3 = core::array::from_fn(|i| (axis(p, i) * da - axis(q, i) * db) * ds);
        // P - Q = (E - F) + (P - E) - (Q - F) at s and at m: twice each slack.
        let w = ((Ivl::from(sp) + Ivl::from(sq)) * Ivl::from(2.0)).hi;
        let centred: Box3 =
            core::array::from_fn(|i| axis(gm, i) + axis(slope, i) + Ivl::new(-w, w));
        // The rounding of the difference at the middle: a point's enclosure, as wide on
        // every half as on the cell, so halving cannot take it out of the bound.
        let rounding = (0..3)
            .map(|i| 0.5 * (axis(gm, i).hi - axis(gm, i).lo))
            .fold(0.0_f64, f64::max);
        Ok(match (norm(slope), norm(centred)) {
            (Ok(spread), Ok(centred)) => {
                let bound = plain.min(centred);
                let settled = halving == Halving::StopsAtRounding
                    && rounding.is_finite()
                    && spread <= rounding;
                (bound, spread <= 1.0e-3 * bound || settled)
            }
            _ => (plain, false),
        })
    };
    let mut cells: Vec<(f64, f64)> = (0..CENTRED_CELLS)
        .map(|i| {
            (
                f64::from(i) / f64::from(CENTRED_CELLS),
                f64::from(i + 1) / f64::from(CENTRED_CELLS),
            )
        })
        .collect();
    let mut upper = 0.0_f64;
    let mut used = 0_usize;
    for level in 0..=CENTRED_DEPTH {
        // Level by level, so the budget refines the whole range evenly.
        let mut split = Vec::new();
        for (s0, s1) in cells {
            used += 1;
            let (bound, small) = cell(s0, s1)?;
            let m = 0.5 * (s0 + s1);
            if small || bound <= enough || level == CENTRED_DEPTH || !(s0 < m && m < s1) {
                upper = upper.max(bound);
            } else {
                split.push((s0, m, s1, bound));
            }
        }
        // A cell no larger than an accepted bound cannot raise the maximum.
        split.retain(|&(_, _, _, bound)| bound > upper);
        if used + 2 * split.len() > CENTRED_BUDGET {
            for &(_, _, _, bound) in &split {
                upper = upper.max(bound);
            }
            break;
        }
        cells = split
            .iter()
            .flat_map(|&(s0, m, s1, _)| [(s0, m), (m, s1)])
            .collect();
        if cells.is_empty() {
            break;
        }
    }
    Ok((upper, used))
}

/// Cells [`proved_apart`] encloses for one point before it gives the point up.
const APART_BUDGET: usize = 256;

/// Whether `first` over `a` is proved to leave `second` over `b` by more than `tol`: one of three
/// points of `first` lies farther than `tol` from every point of `second`. `true` is a proof
/// (every distance is a lower bound over a box of `second`), so every pairing of the two curves'
/// points has a pair farther apart than `tol`, and no bound of [`curves`] over all of both, under
/// any correspondence, is `tol` or less. `false` says nothing.
///
/// The cells of `second` that may come within `tol` of the point are halved, level by level. A
/// cell wholly within `tol` of it ends the search for that point at once, so two curves that do
/// lie together cost a few boxes, where the largest gap of two that do not is found by
/// [`curves`] with thousands.
pub(crate) fn proved_apart(
    first: &Curve,
    a: [f64; 2],
    second: &Curve,
    b: [f64; 2],
    tol: f64,
) -> Result<bool> {
    let ar = checked_range(a)?;
    let br = checked_range(b)?;
    let (p_curve, q_curve) = (Celled::of(first), Celled::of(second));
    'point: for s in [0.5, 0.25, 0.75] {
        let along = |r: [f64; 2], clip: Ivl| (r[0] + (r[1] - r[0]) * s).max(clip.lo).min(clip.hi);
        let p = p_curve.enclosure(Ivl::from(along(a, ar)))?;
        // The point of `second` at the same share of its range is within `tol`: no proof here.
        let paired = q_curve.enclosure(Ivl::from(along(b, br)))?;
        if norm(difference(p, paired))? <= tol {
            continue;
        }
        let mut used = 0_usize;
        let mut cells = vec![(br.lo, br.hi)];
        while !cells.is_empty() {
            used += cells.len();
            if used > APART_BUDGET {
                continue 'point;
            }
            let mut near = Vec::new();
            for (lo, hi) in cells {
                let gap = difference(p, q_curve.enclosure(Ivl::new(lo, hi))?);
                if norm_lower(gap)? > tol {
                    continue;
                }
                let m = 0.5 * (lo + hi);
                if norm(gap)? <= tol || !(lo < m && m < hi) {
                    continue 'point;
                }
                near.extend([(lo, m), (m, hi)]);
            }
            cells = near;
        }
        return Ok(true);
    }
    Ok(false)
}

/// Bounds both directed curve gaps under the stated endpoint correspondence.
pub(crate) fn curves(first: &Curve, a: [f64; 2], second: &Curve, b: [f64; 2]) -> Result<f64> {
    curves_within(first, a, second, b, f64::NEG_INFINITY)
}

/// [`curves`] for a caller that takes any bound of at most `enough` as readily as the
/// tightest one: the mean-value form ([`centred`]) does not refine a cell already within it.
pub(crate) fn curves_within(
    first: &Curve,
    a: [f64; 2],
    second: &Curve,
    b: [f64; 2],
    enough: f64,
) -> Result<f64> {
    let ar = checked_range(a)?;
    let br = checked_range(b)?;
    // With a common positive rational basis the difference is a convex combination
    // of the dehomogenized control-point differences. This also proves identity
    // exactly, without subtracting independently widened position boxes.
    if a == b {
        if let (CurveKind::Conic(x), CurveKind::Conic(y)) = (first.kind(), second.kind()) {
            if let Some(bound) = conic_difference(x, y, ar)? {
                return Ok(bound);
            }
        }
        if let (CurveKind::Hermite(x), CurveKind::Hermite(y)) = (first.kind(), second.kind()) {
            return hermite_difference(x, y, ar);
        }
        let x = rational_base(first)?;
        let y = if x.is_some() {
            rational_base(second)?
        } else {
            None
        };
        if let (Some(x), Some(y)) = (x, y) {
            validate(x, ar)?;
            validate(y, br)?;
            if x.degree() == y.degree()
                && x.knots() == y.knots()
                && x.cpts().iter().zip(y.cpts()).all(|(p, q)| p.w == q.w)
            {
                let mut upper = 0.0_f64;
                for (&p, &q) in x.cpts().iter().zip(y.cpts()) {
                    let p = homogeneous(p)?;
                    let q = homogeneous(q)?;
                    let delta = difference(
                        [at(&p, 0)?, at(&p, 1)?, at(&p, 2)?],
                        [at(&q, 0)?, at(&q, 1)?, at(&q, 2)?],
                    );
                    let w = at(&p, 3)?;
                    upper = upper.max(norm(delta.map(|d| {
                        if d == Ivl::from(0.0) {
                            d
                        } else {
                            d / w
                        }
                    }))?);
                }
                return Ok(upper);
            }
        }
    }
    // A Hermite curve against a Hermite curve or a line: under the affine
    // correspondence their difference is one cubic in the shared parameter, enclosed
    // by the hull of its Bernstein coefficients.
    if matches!(first.kind(), CurveKind::Hermite(_))
        || matches!(second.kind(), CurveKind::Hermite(_))
    {
        if let (Some(p), Some(q)) = (polynomial(first, a)?, polynomial(second, b)?) {
            let delta: Cubic =
                core::array::from_fn(|k| difference(coefficient(&p, k), coefficient(&q, k)));
            return norm(bernstein_hull(&delta)?);
        }
    }
    // Curves without an affine parameter difference: the mean-value form on bisected cells
    // cancels far-from-origin coordinates and rational weight dependency.
    let conic = [first, second]
        .iter()
        .any(|c| matches!(c.kind(), CurveKind::Conic(_)));
    if !conic
        && [first, second].iter().any(|c| {
            matches!(
                c.kind(),
                CurveKind::CrvOnSurf(_) | CurveKind::Iso(_) | CurveKind::BSpline(_)
            )
        })
    {
        let stop = (Halving::StopsAtRounding, enough);
        return centred(first, a, ar, second, b, br, stop).map(|(u, _)| u);
    }
    // Affine curves attain the maximum norm of their difference at an endpoint.
    // Otherwise enclose every parameter cell, never only its sample stations.
    let cells = if matches!(
        (first.kind(), second.kind()),
        (CurveKind::Line(_), CurveKind::Line(_))
    ) {
        1_u32
    } else {
        64_u32
    };
    let mut upper = 0.0_f64;
    for i in 0..cells {
        let s = Ivl::new(
            f64::from(i) / f64::from(cells),
            f64::from(i + 1) / f64::from(cells),
        );
        let mapped =
            |range: [f64; 2]| Ivl::from(range[0]) * (Ivl::from(1.0) - s) + Ivl::from(range[1]) * s;
        if cells == 1 {
            for j in [0, 1] {
                let t = at(&a, j)?;
                let u = at(&b, j)?;
                upper = upper.max(norm(difference(
                    curve_box(first, Ivl::from(t))?,
                    curve_box(second, Ivl::from(u))?,
                ))?);
            }
        } else {
            // Clip only the rounding spill of the affine parameter map.
            let x = mapped(a);
            let y = mapped(b);
            upper = upper.max(norm(difference(
                curve_box(first, Ivl::new(x.lo.max(ar.lo), x.hi.min(ar.hi)))?,
                curve_box(second, Ivl::new(y.lo.max(br.lo), y.hi.min(br.hi)))?,
            ))?);
        }
    }
    Ok(upper)
}

#[cfg(test)]
#[path = "bounds_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
