//! Rebuild a planar loop after cancelling its reversed straight overlaps.
//!
//! A bounded, conservative certificate: every overlapping line pair shares exact
//! ends, no two overlaps of one edge touch, and what remains closes unambiguously
//! into simple cycles, curved stretches of them proved apart on their control points where
//! those can be read.
//! Several cycles are the pieces
//! the loop falls into where its overlaps pinched it to nothing (a wall of a stepped
//! box, where the ceiling under the step comes level with the wall's lower edge):
//! each becomes a face of its own, provided they stay apart and each winds round its
//! own material. Anything else leaves the face unchanged. No recursion.
//! Upstream: none (regularized inner offset boundaries).

use super::p1::OffsetExecutive;
use super::p2::OffsetNotifications;
use crate::curve::crv_on_surf::CrvOnSurf;
use crate::curve::curve::p8::CurveIntersectOptions;
use crate::curve::curve::{Curve, CurveKind};
use crate::curve::offset_curve::OffsetCurve;
use crate::curve::projected_curve::ProjectedCurve;
use crate::error::{EntityRef, Result};
use crate::geom::extent1d::Extent1d;
use crate::geom::extent2d::Extent2d;
use crate::geom::object::NotifyOperation;
use crate::geom::solution_array::SolutionType;
use crate::kernel::Kernel;
use crate::math::{Point2, Point3, Vec3, EFF_ZERO};
use crate::nurbs::b_spline_curve::ProjectionType;
use crate::nurbs::b_spline_curve_n_lib::TrimMode;
use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
use crate::nurbs::math::gamma;
use crate::surface::implicit::plane_of_net;
use crate::surface::surface::p4::NoObject;
use crate::surface::surface::{Surface, SurfaceKind};
use crate::topology::brep::p1 as bp1;
use crate::topology::brep::p5 as bp5;
use crate::topology::brep::p7::{make_face_with_curve_owners, FaceCurvesInput};
use crate::topology::edge::{self, NotificationStores, NotifyState};
use crate::topology::edgeuse::{p1 as eu, p3 as eu3};
use crate::topology::face::p2 as face;
use crate::topology::face::p3::uv_loop_orientation;
use crate::topology::topology;
use crate::topology::{Brep, EdgeId, EdgeuseId, FaceId, VertexId};

const OP: &str = "offset::offset_executive::spurs";

/// `value`, or a typed defect naming `what` is missing on face `f`.
/// Where along a span's parameter interval it is sampled.
const SAMPLES: [f64; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];

const EDGE_MISSING: &str =
    "a spur edge use has no edge, though every edge use of a loop stands on an edge";
const CURVE_MISSING: &str =
    "a spur edge has no 3D curve, though every edge of an offset face carries one";
const UV_MISSING: &str =
    "a spur edge use has no UV trim curve after one was requested, though the request builds it";

fn required<T>(value: Option<T>, what: &'static str, f: FaceId) -> Result<T> {
    value.ok_or_else(|| super::cancel::defect(what, Some(f)))
}

fn coincident(a: Point3, b: Point3, tolerance: f64) -> bool {
    let d = a - b;
    let scale = gamma(64) * (a.x.abs() + b.x.abs() + a.y.abs() + b.y.abs() + a.z.abs() + b.z.abs());
    let distance = d.length();
    scale.is_finite() && (distance > 0.0 || d == Vec3::ZERO) && distance <= scale.min(tolerance)
}

#[derive(Clone, Copy)]
struct Span {
    source: EdgeuseId,
    interval: Extent1d,
    start: Point3,
    end: Point3,
    /// The vertices it starts and ends at, `None` at an end its edge is cut at.
    vertices: [Option<VertexId>; 2],
}

fn span(k: &Kernel, b: &Brep, f: FaceId, source: EdgeuseId, lo: f64, hi: f64) -> Result<Span> {
    let e = required(eu::edge(b, source)?, EDGE_MISSING, f)?;
    let curve = required(b.edge(e)?.curve.as_ref(), CURVE_MISSING, f)?;
    let a = curve.evaluate_point(k, lo)?;
    let c = curve.evaluate_point(k, hi)?;
    let whole = b.edge(e)?.interval;
    let first = if lo == whole.min() {
        edge::start_vertex(b, e)?
    } else {
        None
    };
    let last = if hi == whole.max() {
        edge::end_vertex(b, e)?
    } else {
        None
    };
    let (start, end, vertices) = if eu::orientation(b, source)? == OrientType::Same {
        (a, c, [first, last])
    } else {
        (c, a, [last, first])
    };
    Ok(Span {
        source,
        interval: Extent1d::from_min_max(lo, hi),
        start,
        end,
        vertices,
    })
}

/// Whether `next` goes on where `s` ends: at one vertex, whose edges' curves may end a
/// little apart, or at one point where an overlap was cut out.
fn goes_on(s: &Span, next: &Span, tolerance: f64) -> bool {
    let ([_, end], [start, _]) = (s.vertices, next.vertices);
    (end.is_some() && end == start) || coincident(s.end, next.start, tolerance)
}

/// Whether two segments touch or cross, a contact within `tolerance` of a shared
/// line included (overlapping collinear segments touch).
fn segments_touch(p1: Point3, p2: Point3, q1: Point3, q2: Point3, tolerance: f64) -> bool {
    let r = p2 - p1;
    let s = q2 - q1;
    let w = q1 - p1;
    let n = r.cross(s);
    let nn = n.dot(n);
    let rr = r.dot(r);
    if rr == 0.0 || !nn.is_finite() {
        return false;
    }
    if nn <= gamma(64) * rr * s.dot(s) {
        // Parallel: they touch only along one line, where their extents overlap.
        let off = |q: Point3| {
            let d = (q - p1).cross(r);
            d.dot(d) <= tolerance * tolerance * rr
        };
        if !(off(q1) && off(q2)) {
            return false;
        }
        let t0 = w.dot(r);
        let t1 = (q2 - p1).dot(r);
        return t0.min(t1).max(0.0) <= t0.max(t1).min(rr);
    }
    let t = w.cross(s).dot(n);
    let u = w.cross(r).dot(n);
    (0.0..=nn).contains(&t) && (0.0..=nn).contains(&u)
}

/// Whether two spans of the chains, not neighbours, touch each other: decided on the ends
/// of two straight ones, else `true` unless they are proved apart ([`proved_apart`]). Where
/// no proof can be read for one of them, [`polylines_touch`] answers.
fn spans_touch(k: &Kernel, b: &Brep, f: FaceId, a: &Span, c: &Span) -> Result<bool> {
    let curve = |s: &Span| -> Result<&Curve> {
        let e = required(eu::edge(b, s.source)?, EDGE_MISSING, f)?;
        required(b.edge(e)?.curve.as_ref(), CURVE_MISSING, f)
    };
    let (ca, cc) = (curve(a)?, curve(c)?);
    if let (CurveKind::Line(_), CurveKind::Line(_)) = (ca.kind(), cc.kind()) {
        return Ok(segments_touch(
            a.start,
            a.end,
            c.start,
            c.end,
            b.tolerance(),
        ));
    }
    let proved = proved_apart(k, (ca, a.interval), (cc, c.interval), b.tolerance())?;
    if let Some(apart) = proved {
        return Ok(!apart);
    }
    let shape = |s: &Span, curve: &Curve| -> Result<[Point3; 5]> {
        let (lo, hi) = (s.interval.min(), s.interval.max());
        let mut shape = [Vec3::ZERO; 5];
        for (point, weight) in shape.iter_mut().zip(SAMPLES) {
            *point = curve.evaluate_point(k, lo + (hi - lo) * weight)?;
        }
        if eu::orientation(b, s.source)? != OrientType::Same {
            shape.reverse();
        }
        Ok(shape)
    };
    Ok(polylines_touch(
        &shape(a, ca)?,
        &shape(c, cc)?,
        b.tolerance(),
    ))
}

/// Whether the polylines through five points of two spans touch. Not a proof that the spans
/// are apart (a curve can cross the other between its points): the answer every curved span
/// had before [`proved_apart`], kept for a curve no hull can be read for, so that a face
/// with such a side is still rebuilt.
fn polylines_touch(a: &[Point3; 5], c: &[Point3; 5], tolerance: f64) -> bool {
    a.windows(2).any(|first| {
        c.windows(2).any(|second| {
            matches!(
                (first, second),
                ([p, q], [r, s]) if segments_touch(*p, *q, *r, *s, tolerance)
            )
        })
    })
}

/// The most pairs of pieces [`proved_apart`] compares.
const MAX_PAIRS: usize = 1024;

/// Whether two curves are proved farther than `tolerance` apart over their intervals: the
/// hulls of their control points are, or those of their pieces are, the larger piece of a
/// pair halved until its hulls part. `false` for curves that meet and for those too close to
/// tell apart in [`MAX_PAIRS`] pairs; `None` where a curve or a piece of it has no hull
/// ([`hull`]), which says nothing either way.
fn proved_apart(
    k: &Kernel,
    a: (&Curve, Extent1d),
    c: (&Curve, Extent1d),
    tolerance: f64,
) -> Result<Option<bool>> {
    let mut pairs = vec![(a.1, c.1)];
    for _ in 0..MAX_PAIRS {
        let Some((ia, ic)) = pairs.pop() else {
            break;
        };
        k.check_cancelled(OP)?;
        let (Some(p), Some(q)) = (hull(k, a.0, &ia)?, hull(k, c.0, &ic)?) else {
            return Ok(None);
        };
        if hulls_apart(&p, &q, tolerance) {
            continue;
        }
        let first = size(&p) >= size(&q);
        let whole = if first { ia } else { ic };
        let (lo, hi) = (whole.min(), whole.max());
        let middle = 0.5 * (lo + hi);
        if !(lo < middle && middle < hi) {
            return Ok(Some(false));
        }
        for half in [
            Extent1d::from_min_max(lo, middle),
            Extent1d::from_min_max(middle, hi),
        ] {
            pairs.push(if first { (half, ic) } else { (ia, half) });
        }
    }
    Ok(Some(pairs.is_empty()))
}

/// Points whose convex hull holds a curve over an interval, each with the error bound of its
/// coordinates.
type Hull = Vec<(Point3, f64)>;

/// The [`Hull`] of `curve` over `interval`: that of [`Curve::piece_hull_points`], or the one
/// read from the curve it is made of for a curve on a surface, an offset and a curve
/// projected along its plane's normal. `None` for the other kinds, and where the points of
/// the curve it is made of, or of its surface, cannot be read.
fn hull(k: &Kernel, curve: &Curve, interval: &Extent1d) -> Result<Option<Hull>> {
    match curve.kind() {
        CurveKind::CrvOnSurf(c) => surface_curve_hull(k, c, interval),
        CurveKind::Offset(c) => Ok(offset_curve_hull(c, interval)),
        CurveKind::Projected(c) => Ok(projected_curve_hull(c, interval)),
        _ => Ok(curve.piece_hull_points(interval)),
    }
}

/// [`hull`] of a projected curve, `None` for a perspective and a rotated one: a parallel
/// projection is affine, so the projected points of its curve's hull.
fn projected_curve_hull(curve: &ProjectedCurve, interval: &Extent1d) -> Option<Hull> {
    if curve.proj_type() != ProjectionType::Parallel {
        return None;
    }
    let (on, normal) = (curve.proj_point(), curve.proj_vec());
    let stretch = 1.0 + normal.dot(normal);
    let points = curve.curve().piece_hull_points(interval)?.into_iter();
    let projected = points.map(|(p, error)| {
        let rounding = gamma(16) * (p.length() + on.length());
        let reach = (2.0 * error + rounding) * stretch;
        (p.project_point_to_plane(on, normal), reach)
    });
    Some(projected.collect())
}

/// [`hull`] of the offset `C + d B / |B|`, `B = C' x N`, of a curve `C`. The tangent `C'` of a
/// piece is a combination with no negative factor of the steps from each control point to
/// the next, so `B` lies in the cone of those steps turned into it. Where that cone is
/// narrow, its middle direction `m` carries the control points to `P + d m`, and they miss
/// the offset by at most `|d|` times how far a side of the cone leans from `m`; otherwise
/// the offset is within `|d|` of the points as they are.
fn offset_curve_hull(curve: &OffsetCurve, interval: &Extent1d) -> Option<Hull> {
    let whole = curve.natural_interval();
    let read = if curve.is_reversed() {
        let back = |t: f64| {
            (whole.min() + whole.max() - t)
                .max(whole.min())
                .min(whole.max())
        };
        Extent1d::from_min_max(back(interval.max()), back(interval.min()))
    } else {
        *interval
    };
    let points = curve.base_curve()?.piece_hull_points(&read)?;
    let (normal, d) = (curve.offset_normal(), curve.offset_distance());
    // the sides of the cone as unit vectors, each with how far rounding can turn it
    let sides: Vec<(Vec3, f64)> = points
        .iter()
        .zip(points.iter().skip(1))
        .map(|(&(p, e), &(q, g))| {
            let side = (q - p).cross(normal);
            let length = side.length();
            let error = 4.0 * (e + g) + gamma(16) * (p.length() + q.length());
            (side / length, 2.0 * error / length)
        })
        .collect();
    let sum = sides.iter().fold(Vec3::ZERO, |sum, &(side, _)| sum + side);
    let middle = sum / sum.length();
    // (a shorter distance than `EFF_ZERO` is evaluated as none)
    let narrow = d.abs() >= EFF_ZERO
        && sides
            .iter()
            .all(|&(side, turn)| side.dot(middle) > 0.5 && turn < 0.25);
    let (shift, lean) = if narrow {
        let lean = sides
            .iter()
            .map(|&(side, turn)| (side - middle).length() + turn);
        (middle * d, lean.fold(0.0, f64::max) + gamma(16))
    } else {
        (Vec3::ZERO, 1.0)
    };
    let carried = points.into_iter().map(|(p, error)| {
        let rounding = gamma(16) * (p.length() + d.abs());
        (p + shift, error + d.abs() * lean + rounding)
    });
    Some(carried.collect())
}

/// [`hull`] of a curve on a surface, from the hull of its UV curve: that hull's points on a
/// plane, which is affine, or the control points of the surface's piece over its box
/// ([`Surface::certified_hull`]).
fn surface_curve_hull(k: &Kernel, curve: &CrvOnSurf, interval: &Extent1d) -> Result<Option<Hull>> {
    // only a curve in space is read by its control points
    let Some(uv) = curve.uv_curve().bspline_part(k)? else {
        return Ok(None);
    };
    let mut uv = uv.into_owned();
    uv.convert_to_3d()?;
    let Some(uv) = Curve::from(uv).piece_hull_points(interval) else {
        return Ok(None);
    };
    let mut bounds = Extent2d::new();
    for &(p, error) in &uv {
        bounds.add_point(Point2::new(p.x - error, p.y - error));
        bounds.add_point(Point2::new(p.x + error, p.y + error));
    }
    let SurfaceKind::Plane(plane) = curve.surface().kind() else {
        let piece = curve.surface().certified_hull(k, &bounds)?;
        return Ok(piece.map(|(rows, error)| {
            let points = rows.into_iter().flatten();
            points.map(|p| (p, error)).collect()
        }));
    };
    let (origin, scale) = (plane.position().origin(), plane.uv_scale());
    let u = plane.position().x_axis() * scale.x;
    let v = plane.position().y_axis() * scale.y;
    let (along_u, along_v) = (u.length(), v.length());
    // a plane's points past its domain are evaluated at the domain's border, at most as far
    // away as the hull reaches past it
    let past = plane.evaluation_domain().map_or(0.0, |domain| {
        let (lo, hi) = (domain.min() - bounds.min(), bounds.max() - domain.max());
        lo.x.max(hi.x).max(0.0) * along_u + lo.y.max(hi.y).max(0.0) * along_v
    });
    let size = origin.length();
    let points = uv.into_iter().map(|(p, error)| {
        let rounding = gamma(16) * (size + p.x.abs() * along_u + p.y.abs() * along_v);
        let reach = 2.0 * (error * (along_u + along_v) + past) + rounding;
        (origin + u * p.x + v * p.y, reach)
    });
    Ok(Some(points.collect()))
}

/// How far the points of a hull reach from its first one, squared.
fn size(hull: &[(Point3, f64)]) -> f64 {
    let Some(&(from, _)) = hull.first() else {
        return 0.0;
    };
    hull.iter()
        .map(|&(p, _)| (p - from).dot(p - from))
        .fold(0.0, f64::max)
}

/// Whether a plane parts the convex hulls of `p` and `q`, each point with the error bound of
/// its coordinates, by more than `tolerance`: one across or along the chord of either, or
/// across the line between the chords' middles. Every bound includes its rounding; a number
/// that is not finite parts nothing.
fn hulls_apart(p: &[(Point3, f64)], q: &[(Point3, f64)], tolerance: f64) -> bool {
    let (Some(&(p0, _)), Some(&(p1, _)), Some(&(q0, _)), Some(&(q1, _))) =
        (p.first(), p.last(), q.first(), q.last())
    else {
        return false;
    };
    // the farthest the hull of `points` reaches from `p0` along `n`
    let reach = |points: &[(Point3, f64)], n: Vec3| {
        points
            .iter()
            .map(|&(x, error)| {
                let rounding = gamma(8)
                    * (n.x.abs() * (x.x.abs() + p0.x.abs())
                        + n.y.abs() * (x.y.abs() + p0.y.abs())
                        + n.z.abs() * (x.z.abs() + p0.z.abs()));
                n.dot(x - p0) + 2.0 * error * (n.x.abs() + n.y.abs() + n.z.abs()) + rounding
            })
            .fold(f64::NEG_INFINITY, |most, x| {
                if x > most || x.is_nan() {
                    x
                } else {
                    most
                }
            })
    };
    let between = ((q0 - p0) + (q1 - p1)) * 0.5;
    let across = |chord: Vec3| between * chord.dot(chord) - chord * between.dot(chord);
    let (along_p, along_q) = (p1 - p0, q1 - q0);
    [
        across(along_p),
        across(along_q),
        between,
        along_p,
        along_q,
        -along_p,
        -along_q,
    ]
    .into_iter()
    // scaled so that its length does not underflow (one that is zero parts nothing)
    .map(|n| n / n.x.abs().max(n.y.abs()).max(n.z.abs()))
    // the hull of `p` ends below `reach(p, n)` along `n`, that of `q` begins above
    // `-reach(q, -n)`
    .any(|n| -reach(q, -n) - reach(p, n) > tolerance * n.length())
}

/// The retained cycles, `None` without an overlap and for every ambiguous arrangement.
#[allow(clippy::too_many_lines)] // one bounded overlap and incidence certificate
fn plan(k: &Kernel, b: &Brep, f: FaceId) -> Result<Option<Vec<Vec<Span>>>> {
    let planar = match b.face(f)?.surface.as_ref().map(Surface::kind) {
        Some(SurfaceKind::Plane(_)) => true,
        // A plane whose trims reach past its own domain, by rounding too, was extended
        // before this as a net on the same plane.
        Some(SurfaceKind::BSpline(net)) => plane_of_net(net)?.is_some(),
        _ => false,
    };
    if !planar {
        return Ok(None);
    }
    let Some(mut fu) = face::upward_faceuse(b, f)? else {
        return Ok(None);
    };
    if eu::faceuse_orientation(b, fu)? != OrientType::Same {
        fu = required(
            eu::faceuse_mate(b, fu)?,
            "a face use of a spur face has no mate, though face uses come in pairs",
            f,
        )?;
    }
    let loops = eu::faceuse_loopuses(b, fu, false, None)?;
    let [lu] = loops.as_slice() else {
        return Ok(None);
    };
    let uses = eu::loopuse_edgeuses(b, *lu)?;
    let mut cuts: Vec<(EdgeuseId, f64, f64)> = Vec::new();
    for (i, &a) in uses.iter().enumerate() {
        k.check_cancelled(OP)?;
        let ea = required(eu::edge(b, a)?, EDGE_MISSING, f)?;
        let ca = required(b.edge(ea)?.curve.as_ref(), CURVE_MISSING, f)?;
        let CurveKind::Line(la) = ca.kind() else {
            continue;
        };
        for &c in uses.iter().skip(i + 1) {
            let ec = required(eu::edge(b, c)?, EDGE_MISSING, f)?;
            let cc = required(b.edge(ec)?.curve.as_ref(), CURVE_MISSING, f)?;
            let CurveKind::Line(lc) = cc.kind() else {
                continue;
            };
            if la.line_vector().cross(lc.line_vector()) != Vec3::ZERO {
                continue;
            }
            let sign_a = if eu::orientation(b, a)? == OrientType::Same {
                1.0
            } else {
                -1.0
            };
            let sign_c = if eu::orientation(b, c)? == OrientType::Same {
                1.0
            } else {
                -1.0
            };
            if la.line_vector().dot(lc.line_vector()) * sign_a * sign_c >= 0.0 {
                continue;
            }
            let solutions = ca.global_curve_intersect(
                k,
                &b.edge(ea)?.interval,
                cc,
                &b.edge(ec)?.interval,
                b.tolerance(),
                &CurveIntersectOptions::<NoObject>::default(),
            )?;
            for solution in solutions.as_slice() {
                if solution.solution_type != SolutionType::RangeOfValues {
                    continue;
                }
                let a0 = solution.start.param(0)?;
                let a1 = solution.end.param(0)?;
                let c0 = solution.start.param(1)?;
                let c1 = solution.end.param(1)?;
                if !(a0.is_finite() && a1.is_finite() && c0.is_finite() && c1.is_finite())
                    || a0 == a1
                    || c0 == c1
                {
                    continue;
                }
                // A solver's zone coincidence alone is insufficient: the paired
                // overlap ends must coincide to arithmetic error as well.
                if !coincident(
                    ca.evaluate_point(k, a0)?,
                    cc.evaluate_point(k, c0)?,
                    b.tolerance(),
                ) || !coincident(
                    ca.evaluate_point(k, a1)?,
                    cc.evaluate_point(k, c1)?,
                    b.tolerance(),
                ) {
                    continue;
                }
                cuts.push((a, a0.min(a1), a0.max(a1)));
                cuts.push((c, c0.min(c1), c0.max(c1)));
            }
        }
    }
    if cuts.is_empty() {
        return Ok(None);
    }
    cuts.sort_by(|x, y| x.1.total_cmp(&y.1));
    let mut spans = Vec::new();
    for &source in &uses {
        let e = required(eu::edge(b, source)?, EDGE_MISSING, f)?;
        let domain = b.edge(e)?.interval;
        let mut from = domain.min();
        for (n, &(_, lo, hi)) in cuts.iter().filter(|cut| cut.0 == source).enumerate() {
            // Overlaps that touch or share a stretch leave it unclear what cancels what.
            if lo < from || hi > domain.max() || (n > 0 && lo == from) {
                return Ok(None);
            }
            if lo > from {
                spans.push(span(k, b, f, source, from, lo)?);
            }
            from = hi;
        }
        if from < domain.max() {
            spans.push(span(k, b, f, source, from, domain.max())?);
        }
    }
    let Some(chains) = cycles(spans, b.tolerance()) else {
        return Ok(None);
    };
    // The endpoint walk shows closed chains, not simple ones that stay apart: a retained
    // span that touches another beyond its neighbours leaves an ambiguous boundary.
    let placed: Vec<(usize, usize, usize, &Span)> = chains
        .iter()
        .enumerate()
        .flat_map(|(c, chain)| {
            let count = chain.len();
            chain.iter().enumerate().map(move |(i, s)| (c, i, count, s))
        })
        .collect();
    for (n, &(c, i, count, a)) in placed.iter().enumerate() {
        k.check_cancelled(OP)?;
        for &(d, j, _, other) in placed.iter().skip(n.saturating_add(1)) {
            let neighbours =
                c == d && (j == i.saturating_add(1) || (i == 0 && j.saturating_add(1) == count));
            if !neighbours && spans_touch(k, b, f, a, other)? {
                return Ok(None);
            }
        }
    }
    Ok(Some(chains))
}

/// The closed chains `spans` join into end to start, each span in one of them; `None` where
/// a span's end meets no start or more than one, or a span closes on itself.
fn cycles(mut spans: Vec<Span>, tolerance: f64) -> Option<Vec<Vec<Span>>> {
    let mut chains = Vec::new();
    while let Some(first) = spans.pop() {
        let mut chain = vec![first];
        let mut tail = first;
        while !goes_on(&tail, &first, tolerance) {
            let (following, rest): (Vec<Span>, Vec<Span>) = spans
                .into_iter()
                .partition(|s| goes_on(&tail, s, tolerance));
            let [next] = following.as_slice() else {
                return None;
            };
            tail = *next;
            chain.push(tail);
            spans = rest;
        }
        if chain.len() < 2 {
            return None;
        }
        chains.push(chain);
    }
    (!chains.is_empty()).then_some(chains)
}

/// Whether each UV trim of the chain puts a parameter of its span where the 3D edge
/// does: equal intervals are necessary, and the two curves must also name the same
/// point of the face's surface at sampled parameters (a UV trim reparameterized
/// against its edge would be cut at a different place).
fn parameters_agree(k: &Kernel, b: &Brep, f: FaceId, chain: &[Span]) -> Result<bool> {
    let surface = required(
        b.face(f)?.surface.as_ref(),
        "a spur face has no surface, though every offset face carries one",
        f,
    )?;
    for s in chain {
        let e = required(eu::edge(b, s.source)?, EDGE_MISSING, f)?;
        let curve = required(b.edge(e)?.curve.as_ref(), CURVE_MISSING, f)?;
        let uv = required(eu::uv_trim_curve(b, s.source)?.0, UV_MISSING, f)?;
        if !uv.natural_interval().are_equal(&b.edge(e)?.interval, 0.0) {
            return Ok(false);
        }
        let (lo, hi) = (s.interval.min(), s.interval.max());
        for weight in SAMPLES {
            let t = lo + (hi - lo) * weight;
            let at = uv.evaluate_point(k, t)?;
            let on_surface = surface.evaluate_point(k, Point2::new(at.x, at.y))?;
            if !coincident(curve.evaluate_point(k, t)?, on_surface, b.tolerance()) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// The edge a curve of a rebuilt face comes from, and its start and end vertex where the
/// curve still reaches them.
type Source = (EdgeId, [Option<VertexId>; 2]);

/// The curves of one rebuilt face and where each comes from.
type Piece = (FaceCurvesInput, Vec<Source>);

/// The curves of the face `chain` bounds, trimmed to its spans, on the side
/// `orientation` of face `f`, with the edge each comes from and the vertices it keeps of
/// it, in the edge's direction; and the orientation the chain winds in UV.
fn face_of(
    k: &Kernel,
    b: &mut Brep,
    f: FaceId,
    chain: &[Span],
    orientation: OrientType,
) -> Result<(FaceCurvesInput, Vec<Source>, OrientType)> {
    let mut input = FaceCurvesInput {
        loops: vec![chain.len()],
        ..FaceCurvesInput::default()
    };
    let mut curves = Vec::new();
    let mut uvs = Vec::new();
    let mut sources = Vec::new();
    let mut senses = Vec::new();
    for s in chain {
        let e = required(eu::edge(b, s.source)?, EDGE_MISSING, f)?;
        let mut curve = required(b.edge(e)?.curve.as_ref(), CURVE_MISSING, f)?.copy(k)?;
        let mut interval = s.interval;
        curve.trim(k, &mut interval, TrimMode::Notify)?;
        curves.push(Some(curve));
        eu3::get_or_create_uv_trim_curve(k, b, s.source, false, false, true)?.status?;
        let mut uv = required(eu::uv_trim_curve(b, s.source)?.0, UV_MISSING, f)?.copy(k)?;
        let mut interval = s.interval;
        uv.trim(k, &mut interval, TrimMode::Notify)?;
        uvs.push(uv);
        let sense = eu::orientation(b, s.source)?;
        senses.push(sense == OrientType::Same);
        input.orientations.push(sense);
        let [first, last] = s.vertices;
        sources.push(if sense == OrientType::Same {
            (e, [first, last])
        } else {
            (e, [last, first])
        });
    }
    let winding = uv_loop_orientation(k, &uvs, &senses, None)?;
    if orientation == OrientType::Opposite {
        curves.reverse();
        uvs.reverse();
        sources.reverse();
        input.orientations.reverse();
        for orientation in &mut input.orientations {
            *orientation = if *orientation == OrientType::Same {
                OrientType::Opposite
            } else {
                OrientType::Same
            };
        }
    }
    input.curves_3d = Some(curves);
    input.uv_curves = Some(uvs);
    Ok((input, sources, winding))
}

/// The curves of the faces `chains` bound ([`face_of`]), `None` where they are not certain
/// to bound faces of their own. Makes the missing UV trims of the chains' edge uses.
fn pieces_of(
    k: &Kernel,
    b: &mut Brep,
    f: FaceId,
    chains: &[Vec<Span>],
    orientation: OrientType,
) -> Result<Option<Vec<Piece>>> {
    // Span parameters belong to the 3D edges. Independently parameterized
    // UV trims cannot be shortened at those parameters without a mapping.
    for s in chains.iter().flatten() {
        eu3::get_or_create_uv_trim_curve(k, b, s.source, false, false, true)?.status?;
    }
    for chain in chains {
        if !parameters_agree(k, b, f, chain)? {
            return Ok(None);
        }
    }
    let mut pieces = Vec::new();
    for chain in chains {
        let (input, sources, winding) = face_of(k, b, f, chain, orientation)?;
        // Cycles side by side are faces of their own; one wound the other way bounds a
        // hole of another or a piece turned inside out, and is left as it was.
        if chains.len() > 1 && winding != OrientType::Same {
            return Ok(None);
        }
        pieces.push((input, sources));
    }
    Ok(Some(pieces))
}

/// [`pieces_of`], the body put back as it was where they are not certain: no trim made and
/// no edge tolerance raised for a face that stays.
fn certain_pieces(
    k: &Kernel,
    b: &mut Brep,
    f: FaceId,
    chains: &[Vec<Span>],
    orientation: OrientType,
) -> Result<Option<Vec<Piece>>> {
    b.with_rollback(
        |b| pieces_of(k, b, f, chains, orientation),
        |pieces| matches!(pieces, Ok(Some(_))),
    )
}

pub(super) fn repair(
    exec: &mut OffsetExecutive,
    k: &mut Kernel,
    b: &mut Brep,
    n: &mut OffsetNotifications<'_>,
) -> Result<()> {
    for f in bp1::faces(b, None)? {
        let Some(chains) = plan(k, b, f)? else {
            continue;
        };
        let Some(signed_use) = super::cancel::signed_sheet_faceuse(b, f)? else {
            continue;
        };
        let original_orientation = b.faceuse(signed_use)?.orientation;
        let Some(pieces) = certain_pieces(k, b, f, &chains, original_orientation)? else {
            continue;
        };
        let surface = required(
            b.face(f)?.surface.as_ref(),
            "a spur face has no surface, though every offset face carries one",
            f,
        )?
        .copy(k)?;
        let domain = b.face(f)?.uv_domain;
        let region = b.infinite_region();
        let mut stores = NotificationStores {
            records: &mut *n.records,
            attributes: &mut *n.attributes,
            key_of: n.result_key_of,
        };
        NotifyState::from_kernel_stores(&mut stores).with_kernel_env(k, |k, env| {
            let key_of = env.key_of;
            let mut made_faces = Vec::new();
            let mut pairs = Vec::new();
            for (input, sources) in pieces {
                let mut owners: Vec<Option<EdgeId>> = Vec::new();
                let made = make_face_with_curve_owners(
                    k,
                    b,
                    region,
                    input,
                    surface.copy(k)?,
                    &domain,
                    original_orientation,
                    None,
                    &|id| key_of(EntityRef::Face(id)),
                    &mut owners,
                    env,
                )?;
                let new = required(
                    made.face,
                    "rebuilding a spur face made no face, though its loop of curves is closed",
                    f,
                )?;
                made_faces.push(new);
                pairs.push((EntityRef::Face(f), EntityRef::Face(new)));
                for ((old, kept), new) in sources.into_iter().zip(owners) {
                    let Some(new) = new else { continue };
                    pairs.push((EntityRef::Edge(old), EntityRef::Edge(new)));
                    let ends = [edge::start_vertex(b, new)?, edge::end_vertex(b, new)?];
                    for (old, new) in kept.into_iter().zip(ends) {
                        if let (Some(old), Some(new)) = (old, new) {
                            pairs.push((EntityRef::Vertex(old), EntityRef::Vertex(new)));
                        }
                    }
                }
            }
            exec.replace_face_relations(f, &made_faces)?;
            pairs.sort_unstable();
            pairs.dedup();
            for (source, target) in pairs {
                topology::notify(
                    env.records,
                    env.attributes,
                    env.context.as_deref_mut(),
                    NotifyOperation::Copy,
                    (env.key_of)(source),
                    Some((env.key_of)(target)),
                    None,
                    None,
                )?;
            }
            let editing = b.editing_enabled();
            bp5::remove_faces_notified(k, b, editing, &[f], env)
        })?;
    }
    b.refresh_cached_topology();
    Ok(())
}

#[cfg(test)]
#[path = "spurs_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
