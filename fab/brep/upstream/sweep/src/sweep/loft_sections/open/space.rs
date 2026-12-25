//! Open loft sections in space matched as planar ones are ([`super::match_open_loft_sections`]):
//! a section drawn as 3D curves, or picked from a body's edges, whose pieces are spans in space
//! ([`PathSpan`]) on no one plane. The match is the planar one, operation for operation: each
//! section turned to run the way the one before it does, cut at the connectors, and given the
//! same number of runs in every strip between them. Only the pieces differ: here they are cut,
//! halved, measured and turned in space.
//!
//! Upstream: none (not in SMLib). New: the planar open match ([`super`]) given 3D pieces.
//!
//! | Rust                                    | Upstream |
//! |-----------------------------------------|----------|
//! | [`match_open_space_loft_sections`]      | (none)   |
//! | [`space_section_point_nearest`]         | (none)   |
//! | [`space_paired_points`]                 | (none)   |
//!
//! **A piece's parameter.** A [`SectionPoint`]'s fraction is of the piece's own parameter: a
//! line's and an arc's in proportion to length (an arc's to its angle), a rational Bézier
//! span's its Bézier parameter. A sketch curve on its plane ([`PathSpan::Curve`]) is taken as
//! the same curve in space on the same parameter: a sketch line or arc as a line or an arc, a
//! cubic, Bézier or conic as its rational Bézier span ([`PathSpan::space_bezier`]); the matched
//! pieces are given so.
//!
//! **Cuts.** A piece is cut where a connector lands (or halved) at its parameter: a line's point
//! moved along it, an arc's turned by that share of its angle, a Bézier span's by de Casteljau
//! on its homogeneous control points (NURBS Book §1.4), so each piece is exactly part of the
//! curve it was cut from and its parameter is that curve's moved linearly.
//!
//! Deviations: none (new code). Work is bounded by the pieces and `max_segments`, as the planar
//! match's is.

use cad_geom::bezier::{split, HPoint, SpaceBezier};
use cad_geom::path::PathSpan;
use cad_geom::space_section::span_beziers;
use cad_values::Seg2 as SketchSeg;

use super::super::points::{eval_at, nearest_on_curve, run_curve, same_pass, spans_curve};
use super::super::{runs, SectionPoint, ShownConnector, MIN_EDGE, OP};
use super::{matched_open, OpenSection, OpenSeg};
use crate::error::{Result, SolidError};
use crate::math::Vec3;
use crate::nurbs::crv_basic::Curve as NCurve;

/// An open loft section in space: its pieces, end to end.
#[derive(Clone, Debug, PartialEq)]
pub struct SpaceSection {
    /// The pieces, end to end.
    pub spans: Vec<PathSpan>,
}

/// A 3D section as the walls are built through it ([`match_open_space_loft_sections`]): its
/// pieces, the given pieces each is part of, and whether each goes on the run of one curve of
/// the piece before it.
#[derive(Clone, Debug, PartialEq)]
pub struct SpaceMatchedSection {
    /// The pieces, in space, each exactly part of the given piece it comes from.
    pub spans: Vec<PathSpan>,
    /// For each piece, the given piece it is part of (one).
    pub from: Vec<Vec<usize>>,
    /// For each piece, whether it goes on the run of one curve of the piece before it; never
    /// at 0.
    pub joins: Vec<bool>,
}

/// 3D sections as [`match_open_space_loft_sections`] matches them, and the connectors it shows.
#[derive(Clone, Debug, PartialEq)]
pub struct SpaceLoftMatch {
    /// The matched sections, in loft order.
    pub sections: Vec<SpaceMatchedSection>,
    /// The connectors, in the order of their vertices (as the planar match shows them).
    pub shown: Vec<ShownConnector>,
}

fn v3(p: cad_values::Vec3) -> Vec3 {
    Vec3::new(p.x, p.y, p.z)
}

/// `span` as the match holds it: a sketch line or arc as a line or an arc in space, any other
/// sketch curve as its rational Bézier span on the same parameter. `None` for a sketch curve that
/// does not evaluate.
fn plain(span: &PathSpan) -> Option<PathSpan> {
    match *span {
        PathSpan::Curve {
            plane,
            seg: seg @ (SketchSeg::Line { .. } | SketchSeg::Arc { .. }),
        } => Some(PathSpan::of_sketch(&plane, &seg)),
        PathSpan::Curve { .. } => span.space_bezier().map(PathSpan::Bezier),
        _ => Some(*span),
    }
}

/// The arc from `a` turned by `angle` about `axis` round `center`, ending where it ends.
fn arc_end(
    a: cad_values::Vec3,
    center: cad_values::Vec3,
    axis: cad_values::Vec3,
    angle: f64,
) -> cad_values::Vec3 {
    PathSpan::Arc {
        a,
        center,
        axis,
        angle,
    }
    .end()
}

/// A Bézier span's control points split at `t`: each half's, or `None` for one with no span.
fn bezier_halves(ctrl: &[HPoint], t: f64) -> Option<(SpaceBezier, SpaceBezier)> {
    let (l, r) = split(ctrl, t);
    Some((SpaceBezier::new(&l)?, SpaceBezier::new(&r)?))
}

impl OpenSeg for PathSpan {
    type At = cad_values::Vec3;
    fn start(&self) -> Self::At {
        PathSpan::start(self)
    }
    fn end(&self) -> Self::At {
        PathSpan::end(self)
    }
    fn point_at(&self, t: f64) -> Self::At {
        match *self {
            PathSpan::Line { a, b } => a + (b - a) * t,
            PathSpan::Arc {
                a,
                center,
                axis,
                angle,
            } => arc_end(a, center, axis, angle * t),
            PathSpan::Bezier(b) => b.point(t).unwrap_or_else(|| b.start()),
            // (the match holds no sketch curves: [`plain`])
            PathSpan::Curve { .. } => plain(self)
                .filter(|p| !matches!(p, PathSpan::Curve { .. }))
                .map_or_else(|| PathSpan::start(self), |p| p.point_at(t)),
        }
    }
    fn apart(a: Self::At, b: Self::At) -> f64 {
        v3(a).distance(v3(b))
    }
    fn length(&self) -> f64 {
        PathSpan::length(self).unwrap_or(0.0)
    }
    fn halves(&self, t: f64) -> Option<(Self, Self)> {
        match *self {
            PathSpan::Line { a, b } => {
                let m = a + (b - a) * t;
                Some((PathSpan::Line { a, b: m }, PathSpan::Line { a: m, b }))
            }
            PathSpan::Arc {
                a,
                center,
                axis,
                angle,
            } => Some((
                PathSpan::Arc {
                    a,
                    center,
                    axis,
                    angle: angle * t,
                },
                PathSpan::Arc {
                    a: arc_end(a, center, axis, angle * t),
                    center,
                    axis,
                    angle: angle * (1.0 - t),
                },
            )),
            PathSpan::Bezier(b) => {
                let (l, r) = bezier_halves(b.ctrl(), t)?;
                Some((PathSpan::Bezier(l), PathSpan::Bezier(r)))
            }
            PathSpan::Curve { .. } => plain(self)
                .filter(|p| !matches!(p, PathSpan::Curve { .. }))?
                .halves(t),
        }
    }
    fn cut(&self, ts: &[f64]) -> Option<Vec<Self>> {
        let mut out = Vec::new();
        let (mut rest, mut done) = (*self, 0.0);
        for &t in ts {
            if !(t > done && t < 1.0) {
                return None;
            }
            // The rest runs from `done` to 1 of the piece, on its parameter moved linearly.
            let (piece, after) = rest.halves((t - done) / (1.0 - done))?;
            out.push(piece);
            rest = after;
            done = t;
        }
        out.push(rest);
        Some(out)
    }
    fn reversed(&self) -> Self {
        PathSpan::reversed(self)
    }
    /// Each end's own direction, as a planar piece's is found: the derivative there, else (a
    /// Bézier whose end derivative vanishes) towards the first control point apart from that
    /// end, else along the chord.
    fn direction(&self, end: bool) -> Vec3 {
        let unit = |q: Vec3| {
            let l = q.length();
            (l > 0.0 && l.is_finite()).then(|| q * (1.0 / l))
        };
        let own = match *self {
            PathSpan::Bezier(b) => b
                .derivative(if end { 1.0 } else { 0.0 })
                .and_then(|d| unit(v3(d)))
                .or_else(|| {
                    let c: Vec<Vec3> = b
                        .ctrl()
                        .iter()
                        .filter_map(|h| h.project())
                        .map(v3)
                        .collect();
                    if end {
                        let last = *c.last()?;
                        c.iter().rev().skip(1).find_map(|q| unit(last - *q))
                    } else {
                        let first = *c.first()?;
                        c.iter().skip(1).find_map(|q| unit(*q - first))
                    }
                }),
            _ => self.tangents().map(|(s, e)| v3(if end { e } else { s })),
        };
        own.or_else(|| unit(v3(PathSpan::end(self)) - v3(PathSpan::start(self))))
            .unwrap_or_else(|| Vec3::new(0.0, 0.0, 0.0))
    }
    fn nearest(&self, p: Self::At) -> (f64, f64) {
        const SAMPLES: usize = 64;
        let d = |t: f64| Self::apart(self.point_at(t), p);
        let t = if let PathSpan::Line { a, b } = *self {
            let (ab, ap) = (v3(b) - v3(a), v3(p) - v3(a));
            let l2 = ab.length_squared();
            if l2 > 0.0 {
                (ap.dot(ab) / l2).clamp(0.0, 1.0)
            } else {
                0.0
            }
        } else {
            // The nearest of evenly spaced parameters, then a golden-section search in the spans
            // either side of it, as a planar free-form piece's nearest point is found.
            let k = (0..=SAMPLES)
                .min_by(|a, b| {
                    d(*a as f64 / SAMPLES as f64).total_cmp(&d(*b as f64 / SAMPLES as f64))
                })
                .unwrap_or(0);
            let step = 1.0 / SAMPLES as f64;
            let (mut lo, mut hi) = (
                (k as f64 * step - step).max(0.0),
                (k as f64 * step + step).min(1.0),
            );
            let g = 0.5 * (5f64.sqrt() - 1.0);
            for _ in 0..80 {
                let (x, y) = (hi - g * (hi - lo), lo + g * (hi - lo));
                if d(x) < d(y) {
                    hi = y;
                } else {
                    lo = x;
                }
            }
            0.5 * (lo + hi)
        };
        (t, d(t))
    }
    fn finite(&self) -> bool {
        let finite = |q: cad_values::Vec3| q.x.is_finite() && q.y.is_finite() && q.z.is_finite();
        finite(PathSpan::start(self))
            && finite(PathSpan::end(self))
            && PathSpan::length(self).is_some()
    }
}

impl OpenSection for SpaceSection {
    type Seg = PathSpan;
    fn segs(&self) -> &[PathSpan] {
        &self.spans
    }
    fn world(&self, p: cad_values::Vec3) -> Vec3 {
        v3(p)
    }
    fn framed(&self) -> bool {
        true
    }
}

/// The sections with every sketch curve as the match holds it ([`plain`]); `None` for one that
/// does not evaluate.
fn plain_sections(sections: &[SpaceSection]) -> Option<Vec<SpaceSection>> {
    sections
        .iter()
        .map(|s| {
            Some(SpaceSection {
                spans: s.spans.iter().map(plain).collect::<Option<_>>()?,
            })
        })
        .collect()
}

fn not_evaluated() -> SolidError {
    SolidError::InvalidInput {
        operation: OP,
        reason: "an open loft section has a piece that does not evaluate",
    }
}

/// The loft's open sections in space, given in loft order, matched as planar ones are
/// ([`super::match_open_loft_sections`], whose notes say how): each turned to run the way the
/// one before it does, cut at the connectors and given the same number of runs in every strip
/// between them. `joins[s][i]` says piece `i` of section `s` comes from the drawn curve of the
/// piece before it (empty: none does). A connector's point on a section is a piece and the
/// fraction of that piece's own parameter (the module notes say which).
///
/// # Errors
/// As the planar match's: `InvalidInput` for no sections, a section with no pieces or a piece
/// that does not evaluate; [`crate::error::sweep::SweepFailure::LoftMatchTooLarge`] for a
/// section past `max_segments`; the connector refusals (off a section, coinciding, crossing).
pub fn match_open_space_loft_sections(
    sections: &[SpaceSection],
    joins: &[Vec<bool>],
    connectors: &[Vec<SectionPoint>],
    max_segments: usize,
) -> Result<SpaceLoftMatch> {
    let given = plain_sections(sections).ok_or_else(not_evaluated)?;
    let (matched, shown) = matched_open(&given, joins, connectors, max_segments)?;
    Ok(SpaceLoftMatch {
        sections: matched
            .into_iter()
            .map(|(spans, from, joins)| SpaceMatchedSection { spans, from, joins })
            .collect(),
        shown,
    })
}

/// A matched piece as the exact curve the skin takes it as.
fn piece_curve(span: &PathSpan) -> Option<runs::SectionCurve> {
    let spans: Vec<Vec<[f64; 4]>> = span_beziers(span)?
        .iter()
        .map(|b| b.ctrl().iter().map(|h| [h.x, h.y, h.z, h.w]).collect())
        .collect();
    spans_curve(&spans)
}

/// The unit direction `span` goes in at the fraction `t` of its parameter, `None` where it has
/// none.
fn direction_at(span: &PathSpan, t: f64) -> Option<Vec3> {
    let d = if t <= 0.0 {
        span.direction(false)
    } else if t >= 1.0 {
        span.direction(true)
    } else {
        span.halves(t)?.0.direction(true)
    };
    d.unitize().ok()
}

/// The domain of a run's curve.
fn domain(c: &NCurve) -> Option<(f64, f64)> {
    c.knots().first().copied().zip(c.knots().last().copied())
}

/// The unit direction of a run's curve at `t`, by the points a little either side of it.
fn run_direction(c: &NCurve, t: f64) -> Option<Vec3> {
    let (from, to) = domain(c)?;
    let h = (to - from) * 1e-6;
    (eval_at(c, (t + h).min(to))? - eval_at(c, (t - h).max(from))?)
        .unitize()
        .ok()
}

/// The place `found` of `p` on a run's curve, on the pass that goes along `along`
/// ([`same_pass`]).
fn on_pass(c: &NCurve, found: (f64, f64), p: Vec3, along: Option<Vec3>, within: f64) -> (f64, f64) {
    let Some(ends) = domain(c) else { return found };
    let mut breaks = c.knots().to_vec();
    breaks.dedup();
    let spans = breaks.len().saturating_sub(1);
    same_pass(found, ends, spans, p, along, within, |t| eval_at(c, t))
}

/// The points a loft through open sections in space pairs with `point` on section `section`: one
/// on every section, in loft order (`point` itself on its own). As for planar sections
/// ([`super::super::points::paired_points`]), the sections are matched as
/// [`match_open_space_loft_sections`] matches them with `connectors`, and their matched pieces
/// made into runs as the skin takes them ([`runs::loft_runs`]): a spline is one run of several
/// pieces, so the sections need not have as many pieces. The point is found on the run it lies on,
/// and each other section's is its run of the same column at the same parameter, on a given piece
/// that run is made of. Where a section crosses itself, the point's own pass is taken, told by its
/// direction there, and so is the other section's ([`same_pass`]). `None` for a section or a piece that is not there, or runs refused (that
/// cannot be brought to one count).
///
/// # Errors
/// Those of the match, and `InvalidInput` for a fraction not in [0, 1].
pub fn space_paired_points(
    sections: &[SpaceSection],
    joins: &[Vec<bool>],
    connectors: &[Vec<SectionPoint>],
    section: usize,
    point: SectionPoint,
    max_segments: usize,
) -> Result<Option<Vec<SectionPoint>>> {
    if !(0.0..=1.0).contains(&point.fraction) {
        return Err(SolidError::InvalidInput {
            operation: OP,
            reason: "a loft section point is not at a fraction from 0 to 1",
        });
    }
    let given = plain_sections(sections).ok_or_else(not_evaluated)?;
    let Some(own) = given.get(section).and_then(|s| s.spans.get(point.piece)) else {
        return Ok(None);
    };
    let at = v3(own.point_at(point.fraction));
    let within = MIN_EDGE * at.length().max(1.0);
    let along = direction_at(own, point.fraction);
    let (matched, _) = matched_open(&given, joins, connectors, max_segments)?;
    let run_sections: Option<Vec<runs::RunSection>> = matched
        .iter()
        .map(|(spans, _, joins)| {
            Some(runs::RunSection {
                pieces: spans.iter().map(piece_curve).collect::<Option<_>>()?,
                joins: joins.clone(),
            })
        })
        .collect();
    let Some(Ok(columns)) = run_sections.map(|s| runs::loft_runs(&s, false, true)) else {
        return Ok(None);
    };
    // The given pieces of section `k` that `run` is made of.
    let pieces_of = |k: usize, run: &runs::SectionRun| -> Vec<usize> {
        let from = matched.get(k).map_or(&[][..], |(_, from, _)| from);
        let pieces = run.pieces.iter().filter_map(|i| from.get(*i));
        pieces.flatten().copied().collect()
    };
    // The run the point is on, of those made of its own piece, and its place there.
    let mut best: Option<(usize, f64, f64, f64)> = None;
    for (r, run) in columns.get(section).into_iter().flatten().enumerate() {
        if !pieces_of(section, run).contains(&point.piece) {
            continue;
        }
        let Some(c) = run_curve(&run.curve) else {
            continue;
        };
        let near = nearest_on_curve(&c, at).map(|found| on_pass(&c, found, at, along, within));
        // (of two runs that cross at the point, the one that goes its way)
        let turned = |t: f64| {
            run_direction(&c, t)
                .zip(along)
                .map_or(0.0, |(d, a)| d.dot(a).abs())
        };
        let Some((t, gap)) = near else { continue };
        let way = turned(t);
        if best.is_none_or(|b| {
            if gap <= within && b.2 <= within && (way - b.3).abs() > 1e-6 {
                way > b.3
            } else {
                gap < b.2
            }
        }) {
            best = Some((r, t, gap, way));
        }
    }
    let Some((r, t, _, _)) = best.filter(|b| b.2 <= within) else {
        return Ok(None);
    };
    Ok(given
        .iter()
        .zip(&columns)
        .enumerate()
        .map(|(k, (sec, runs))| {
            if k == section {
                return Some(point);
            }
            let run = runs.get(r)?;
            let c = run_curve(&run.curve)?;
            let there = eval_at(&c, t)?;
            let along = run_direction(&c, t);
            let q = cad_values::Vec3::new(there.x, there.y, there.z);
            let mut near: Option<(SectionPoint, f64)> = None;
            for piece in pieces_of(k, run) {
                let span = sec.spans.get(piece)?;
                let mut found = span.nearest(q);
                if !matches!(span, PathSpan::Line { .. }) {
                    let within = MIN_EDGE * there.length().max(1.0);
                    let on = |t: f64| Some(v3(span.point_at(t)));
                    found = same_pass(found, (0.0, 1.0), 2, there, along, within, on);
                }
                let (fraction, gap) = found;
                if near.is_none_or(|n| gap < n.1) {
                    near = Some((SectionPoint { piece, fraction }, gap));
                }
            }
            near.map(|n| n.0)
        })
        .collect())
}

/// The point of a 3D `section` nearest the point `point`: the piece, the fraction of that
/// piece's own parameter (as [`match_open_space_loft_sections`] takes it), and the distance.
/// The first of pieces as near. `None` for a section with no pieces.
///
/// # Errors
/// `InvalidInput` for a point that is not finite or a piece that does not evaluate.
pub fn space_section_point_nearest(
    section: &SpaceSection,
    point: cad_values::Vec3,
) -> Result<Option<(SectionPoint, f64)>> {
    if !(point.x.is_finite() && point.y.is_finite() && point.z.is_finite()) {
        return Err(SolidError::InvalidInput {
            operation: OP,
            reason: "a loft section point is not finite",
        });
    }
    let mut best: Option<(usize, f64, f64)> = None;
    for (i, s) in section.spans.iter().enumerate() {
        let s = plain(s).filter(OpenSeg::finite).ok_or_else(not_evaluated)?;
        let (t, gap) = s.nearest(point);
        if best.is_none_or(|b| gap < b.2) {
            best = Some((i, t, gap));
        }
    }
    Ok(best.map(|(piece, fraction, gap)| (SectionPoint { piece, fraction }, gap)))
}

/// The fraction (0 to 1) of a curve drawn as the spans `spans`, end to end, nearest the point
/// `point`, and how far the curve is from it there: the inverse of [`space_curve_point`], each
/// span the same part of the fraction, so the point at fraction `t` of span `i` of `n` is at
/// `(i + t) / n`. The first of spans as near. `None` for no spans.
///
/// # Errors
/// `InvalidInput` for a point that is not finite or a span that does not evaluate.
pub fn space_curve_fraction(
    spans: &[PathSpan],
    point: cad_values::Vec3,
) -> Result<Option<(f64, f64)>> {
    let section = SpaceSection {
        spans: spans.to_vec(),
    };
    let n = spans.len() as f64;
    Ok(space_section_point_nearest(&section, point)?
        .map(|(p, gap)| (((p.piece as f64 + p.fraction) / n).clamp(0.0, 1.0), gap)))
}

/// The point at `fraction` (0 to 1) of a curve drawn as the spans `spans`, end to end: each span
/// takes the same part of the fraction, at its own parameter (as a connector's point on a planar
/// sketch curve of several pieces is placed). `None` for no spans, a fraction that is not a
/// number, or a span that does not evaluate.
#[must_use]
pub fn space_curve_point(spans: &[PathSpan], fraction: f64) -> Option<cad_values::Vec3> {
    if spans.is_empty() || !fraction.is_finite() {
        return None;
    }
    let (piece, t) = super::super::points::share(spans.len(), fraction);
    let span = plain(spans.get(piece)?)?;
    let q = span.point_at(t);
    (q.x.is_finite() && q.y.is_finite() && q.z.is_finite()).then_some(q)
}

#[cfg(test)]
#[path = "space_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
