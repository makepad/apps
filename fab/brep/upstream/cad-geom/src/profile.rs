//! The geometry of planar profiles ([`Seg2`], [`Loop2`], [`Region2`]: plain data in the
//! record): evaluation, derivatives, lengths, areas, containment, polylines and triangles.
//! Sketches produce profiles; the kernel turns them into faces.

use std::cell::OnceCell;
use std::f64::consts::TAU;
#[cfg(test)]
use std::f64::consts::{FRAC_PI_2, PI};

use crate::sketch::{MIN_POSITIVE, bezier_controls as bez, casteljau};
use cad_values::{Loop2, MAX_BEZIER_CTRL, MAX_BEZIER_DEGREE, Region2, Seg2, Vec2};

use crate::Aabb2;
use crate::det;
use crate::prelude::*;
use crate::ring::Ring;

/// Highest derivative order [`Seg2Geom::derivatives`] hands out, and therefore the highest
/// continuity order a blend curve can be built for (4 = G4).
pub const MAX_DERIVATIVE_ORDER: usize = 4;

/// How a map of the plane that keeps shapes moves an arc ([`Seg2::mapped`]): it turns it by `angle`
/// after mirroring it across the x axis when `mirrored`, and scales its radius by `scale`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArcMap {
    /// The turn, in radians, after the mirror.
    pub angle: f64,
    /// Whether it mirrors across the x axis first.
    pub mirrored: bool,
    /// The factor on the radius.
    pub scale: f64,
}

impl ArcMap {
    /// A turn by `angle`, after a mirror when `mirrored`, that keeps lengths.
    pub const fn turn(angle: f64, mirrored: bool) -> ArcMap {
        ArcMap {
            angle,
            mirrored,
            scale: 1.0,
        }
    }

    /// The arc map of `f`, a map of points that keeps lengths (a turn, a mirror and a shift), as
    /// its images of the origin and the unit axes give it: the x axis's angle, and whether the
    /// axes come out reversed. Its scale is 1, never a measured length.
    pub fn rigid(f: impl Fn(Vec2) -> Vec2) -> ArcMap {
        let o = f(Vec2::ZERO);
        let (ax, ay) = (f(Vec2::new(1.0, 0.0)) - o, f(Vec2::new(0.0, 1.0)) - o);
        ArcMap::turn(det::atan2(ax.y, ax.x), ax.cross(ay) < 0.0)
    }
}

/// A similarity of the plane: a point is scaled by `scale` (above 0) about the origin, turned
/// `angle` radians counter-clockwise, then moved by `shift`. It keeps shapes and the direction
/// curves turn in, so an arc stays an arc ([`Seg2Geom::similar`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Similarity2 {
    scale: f64,
    angle: f64,
    shift: Vec2,
    /// The angle's cosine and sine times the scale, worked out once rather than per point.
    cos: f64,
    sin: f64,
}

impl Similarity2 {
    /// `None` unless `scale` is finite and above 0 and `angle` and `shift` are finite.
    pub fn new(scale: f64, angle: f64, shift: Vec2) -> Option<Similarity2> {
        if !(scale.is_finite() && scale > 0.0 && angle.is_finite() && shift.is_finite()) {
            return None;
        }
        let (sin, cos) = det::sin_cos(angle);
        Some(Similarity2 {
            scale,
            angle,
            shift,
            cos: cos * scale,
            sin: sin * scale,
        })
    }

    /// The scale about the origin.
    #[must_use]
    pub fn scale(&self) -> f64 {
        self.scale
    }

    /// The turn, in radians counter-clockwise.
    #[must_use]
    pub fn angle(&self) -> f64 {
        self.angle
    }

    /// The image of the point `p`.
    #[must_use]
    pub fn apply(&self, p: Vec2) -> Vec2 {
        Vec2::new(
            self.cos * p.x - self.sin * p.y,
            self.sin * p.x + self.cos * p.y,
        ) + self.shift
    }

    /// The point [`Self::apply`] takes to `p`: moved back, turned back and scaled back.
    pub fn unapply(&self, p: Vec2) -> Vec2 {
        crate::affine::similarity_preimage(self.cos, self.sin, self.shift, p)
    }
}

/// A Bézier segment over `pts` (2…[`MAX_BEZIER_CTRL`] points): a line, a cubic or a higher-degree
/// piece. A quadratic becomes a conic of weight 1.
pub fn bezier(pts: &[Vec2]) -> Option<Seg2> {
    Some(match *pts {
        [a, b] => Seg2::Line { a, b },
        [a, apex, b] => Seg2::Conic { a, apex, b, w: 1.0 },
        [p0, p1, p2, p3] => Seg2::Cubic { p0, p1, p2, p3 },
        _ if (2..=MAX_BEZIER_CTRL).contains(&pts.len()) => {
            let mut p = [Vec2::ZERO; MAX_BEZIER_CTRL];
            for (d, s) in p.iter_mut().zip(pts) {
                *d = *s;
            }
            Seg2::Bezier {
                n: (pts.len() - 1) as u8,
                p,
            }
        }
        _ => return None,
    })
}

/// Largest conic weight [`Seg2Geom::check`] accepts.
const MAX_WEIGHT: f64 = 1e12;

fn require(condition: bool, message: &'static str) -> Result<(), &'static str> {
    if condition { Ok(()) } else { Err(message) }
}

/// Every value finite and at most `max_abs` in size: [`Seg2Geom::check`]'s rule for coordinates, which
/// `section` applies to its planes and contacts too.
pub fn coordinates(
    values: impl IntoIterator<Item = f64>,
    max_abs: f64,
) -> Result<(), &'static str> {
    require(
        values
            .into_iter()
            .all(|v| v.is_finite() && v.abs() <= max_abs),
        "non-finite or excessive coordinate",
    )
}

fn controls(points: &[Vec2], max_abs: f64) -> Result<(), &'static str> {
    coordinates(points.iter().flat_map(|p| [p.x, p.y]), max_abs)?;
    let Some((first, rest)) = points.split_first() else {
        return Err("empty controls");
    };
    require(rest.iter().any(|p| p != first), "collapsed curve")
}

/// Binomial coefficient `C(n, k)` for the small orders the derivative rules need (0 when
/// `k > n`).
pub fn binom(n: usize, k: usize) -> f64 {
    if k > n {
        return 0.0;
    }
    (0..k.min(n - k)).fold(1.0, |v, i| v * (n - i) as f64 / (i + 1) as f64)
}

/// Derivatives 1…`order` of the Bézier over `c` (degree `c.len() - 1`) at `t`: the j-th forward
/// difference of the control polygon, scaled by `n!/(n − j)!` and evaluated by de Casteljau.
/// Exact in exact arithmetic, zero above the degree, `None` for non-finite input.
fn bezier_derivatives(c: &[Vec2], t: f64, order: usize) -> Option<Vec<Vec2>> {
    if !t.is_finite() || c.is_empty() || c.iter().any(|p| !p.is_finite()) {
        return None;
    }
    let n = c.len() - 1;
    let mut diffs = c.to_vec();
    let mut scale = 1.0;
    let mut out = Vec::with_capacity(order);
    for j in 1..=order {
        if diffs.len() < 2 {
            out.push(Vec2::ZERO);
            continue;
        }
        diffs = diffs
            .iter()
            .zip(diffs.iter().skip(1))
            .map(|(a, b)| *b - *a)
            .collect();
        scale *= (n + 1 - j) as f64;
        out.push(casteljau(&diffs, t).0 * scale);
    }
    Some(out)
}

/// Gauss–Legendre nodes and weights on [0, 1] (5 points).
const GL5: [(f64, f64); 5] = [
    (0.046_910_077_030_668, 0.118_463_442_528_095),
    (0.230_765_344_947_158, 0.239_314_335_249_683),
    (0.5, 0.284_444_444_444_444),
    (0.769_234_655_052_842, 0.239_314_335_249_683),
    (0.953_089_922_969_332, 0.118_463_442_528_095),
];

/// The largest distance from a point inside `loops` (even-odd) to their sides, by a grid search
/// over their box refined around the best point. Zero for an empty or degenerate outline.
fn max_clearance(loops: &[Ring<Vec2>]) -> f64 {
    const N: usize = 32;
    let sides: Vec<(Vec2, Vec2)> = loops
        .iter()
        .flat_map(|pl| pl.edges().map(|(a, b)| (*a, *b)))
        .filter(|(a, b)| a.dist(*b) > 0.0)
        .collect();
    let corners: Aabb2 = sides.iter().map(|s| s.0).collect();
    if corners.is_empty() {
        return 0.0;
    }
    let Aabb2 { min: lo, max: hi } = corners;
    let inside = |p: Vec2| {
        let mut odd = false;
        for (a, b) in &sides {
            if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
                odd = !odd;
            }
        }
        odd
    };
    let clearance = |p: Vec2| -> f64 {
        if !inside(p) {
            return 0.0;
        }
        sides
            .iter()
            .map(|(a, b)| {
                let ab = *b - *a;
                let t = ((p - *a).dot(ab) / ab.len2()).clamp(0.0, 1.0);
                p.dist(*a + ab * t)
            })
            .fold(f64::INFINITY, f64::min)
    };
    let size = hi - lo;
    let mut best = (0.0, (lo + hi) * 0.5);
    for i in 0..=N {
        for j in 0..=N {
            let p = Vec2::new(
                lo.x + size.x * i as f64 / N as f64,
                lo.y + size.y * j as f64 / N as f64,
            );
            let c = clearance(p);
            if c > best.0 {
                best = (c, p);
            }
        }
    }
    // Refine: try the eight neighbours, halving the step whenever none is better.
    let mut step = size.x.max(size.y) / N as f64;
    for _ in 0..60 {
        if step < size.x.max(size.y) * 1e-9 {
            break;
        }
        let around = [
            (1.0, 0.0),
            (-1.0, 0.0),
            (0.0, 1.0),
            (0.0, -1.0),
            (1.0, 1.0),
            (1.0, -1.0),
            (-1.0, 1.0),
            (-1.0, -1.0),
        ];
        match around
            .iter()
            .map(|(dx, dy)| best.1 + Vec2::new(dx * step, dy * step))
            .map(|p| (clearance(p), p))
            .max_by(|a, b| a.0.total_cmp(&b.0))
        {
            Some(n) if n.0 > best.0 => best = n,
            _ => step *= 0.5,
        }
    }
    best.0
}

/// Most boundary segment pairs [`regions_apart`] compares before it gives up (and says no).
const APART_BUDGET: usize = 50_000_000;

/// One region's outline for [`regions_apart`]: its loops as polylines, their box and a point inside.
struct Outline {
    loops: Vec<Ring<Vec2>>,
    bounds: Aabb2,
    inside: Vec2,
}

/// Whether no two of the regions meet or come within `gap` of each other (their boundaries
/// are farther apart than `gap` and none lies inside another; one inside another's hole is
/// apart). Tools made from them alike (extruded over one interval) are then apart too, and
/// can be cut as one. False when unsure (a degenerate region, too much to compare).
pub fn regions_apart(regions: &[Region2], gap: f64) -> bool {
    if !(gap.is_finite() && gap > 0.0) || regions.len() > 10_000 {
        return false;
    }
    // The polylines lie within `tol` of the curves: boundaries this much farther than the gap
    // apart are apart.
    let tol = gap / 4.0;
    let reach = gap + 2.0 * tol;
    let mut outlines = Vec::with_capacity(regions.len());
    for r in regions {
        let loops: Vec<Ring<Vec2>> = r.loops().map(|l| l.polyline(tol)).collect();
        let Some(outer) = loops.first().filter(|l| l.len() >= 2) else {
            return false;
        };
        if outer.iter().any(|p| !p.is_finite()) {
            return false;
        }
        let bounds = outer.bounds();
        let Some(inside) = outer.first().copied() else {
            return false;
        };
        outlines.push(Outline {
            loops,
            bounds,
            inside,
        });
    }
    let mut order: Vec<usize> = (0..outlines.len()).collect();
    order.sort_by(|&i, &j| {
        let x = |k: usize| outlines.get(k).map_or(0.0, |o| o.bounds.min.x);
        x(i).total_cmp(&x(j))
    });
    let mut work = 0usize;
    for (k, &i) in order.iter().enumerate() {
        let Some(a) = outlines.get(i) else {
            return false;
        };
        for &j in order.iter().skip(k + 1) {
            let Some(b) = outlines.get(j) else {
                return false;
            };
            let (a_box, b_box) = (a.bounds, b.bounds);
            if b_box.min.x > a_box.max.x + reach {
                break;
            }
            if b_box.min.y > a_box.max.y + reach || a_box.min.y > b_box.max.y + reach {
                continue;
            }
            // A boundary point of one inside the other: one holds the other (boundaries that do
            // not come near each other do not cross).
            let (Some(ra), Some(rb)) = (regions.get(i), regions.get(j)) else {
                return false;
            };
            if ra.contains(b.inside) || rb.contains(a.inside) {
                return false;
            }
            for la in &a.loops {
                for lb in &b.loops {
                    work = work.saturating_add(la.len().saturating_mul(lb.len()));
                    if work > APART_BUDGET {
                        return false;
                    }
                    // (Each loop closed: its last point back to its first.)
                    for (p, q) in la.iter().zip(la.iter().skip(1).chain(la.first())) {
                        for (r, s) in lb.iter().zip(lb.iter().skip(1).chain(lb.first())) {
                            if segment_distance(*p, *q, *r, *s) <= reach {
                                return false;
                            }
                        }
                    }
                }
            }
        }
    }
    true
}

/// The distance between segments `ab` and `cd` (0 where they cross).
pub(crate) fn segment_distance(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> f64 {
    let side = |p: Vec2, q: Vec2, r: Vec2| (q - p).cross(r - p);
    let (d1, d2, d3, d4) = (side(c, d, a), side(c, d, b), side(a, b, c), side(a, b, d));
    if ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
    {
        return 0.0;
    }
    let to = |p: Vec2, s: Vec2, e: Vec2| {
        let v = e - s;
        let len2 = v.dot(v);
        let t = if len2 > 0.0 {
            ((p - s).dot(v) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        p.dist(s + v * t)
    };
    to(a, c, d)
        .min(to(b, c, d))
        .min(to(c, a, b))
        .min(to(d, a, b))
}

/// The geometry of a profile segment ([`Seg2`]): evaluation, derivatives, lengths, splits and
/// closest points.
pub trait Seg2Geom {
    /// Checks a segment read from outside before anything evaluates it: every stored coordinate
    /// finite and at most `max_abs` in size (a Bézier's unused slots too, as they are serialized),
    /// a radius in 1e-12..=`max_abs`, an arc's start within ±1e6 radians and its absolute sweep
    /// 1e-12 to one turn (with 1e-12 radians of allowance), a conic weight in 1e-12..=1e12, a
    /// Bézier degree of 4 to [`MAX_BEZIER_DEGREE`], controls not all at one point, and finite
    /// ends. The limits keep evaluation finite; they promise no accuracy. The caller wraps the
    /// message in its own error.
    fn check(&self, max_abs: f64) -> Result<(), &'static str>;
    /// Derivative with respect to the parameter at `t` (Béziers and conics; lines and arcs too).
    fn derivative(&self, t: f64) -> Vec2;
    /// Derivatives 1…`order` with respect to the segment's own parameter at `t`, exactly: a line
    /// and an arc from their analytic form (an arc's are the circular-motion recurrence, zero
    /// curvature terms included), a cubic and a higher-degree piece from the forward differences
    /// of their controls, a conic through the quotient rule of its rational form. A blend curve
    /// reads a reference curve's derivatives here to build a Hermite interpolation, so this is
    /// exact at both ends (`t` = 0 and 1) and `None` — never a wrong number — when `order` is
    /// above [`MAX_DERIVATIVE_ORDER`], `t` is not finite or a value is not finite, as with a
    /// degenerate rational piece.
    fn derivatives(&self, t: f64, order: usize) -> Option<Vec<Vec2>>;
    /// The point it starts at.
    fn start(&self) -> Vec2;
    /// The point it ends at.
    fn end(&self) -> Vec2;
    /// The point at parameter `t` (0 at the start, 1 at the end).
    fn point_at(&self, t: f64) -> Vec2;
    /// The point at parameter one half.
    fn mid(&self) -> Vec2;
    /// Unit tangent at the start (direction of travel).
    fn start_tangent(&self) -> Vec2;
    /// Unit tangent at the end (direction of travel).
    fn end_tangent(&self) -> Vec2;
    /// The same segment run from its end to its start.
    fn reversed(&self) -> Seg2;
    /// The segment with each control point mapped by `f`: exact for any affine map of lines,
    /// Béziers and conics. An arc is returned as it is, so callers go through [`Seg2Geom::mapped`];
    /// only a segment that holds no arc, such as a glyph's outline, takes a map that doesn't keep
    /// shapes.
    fn map_controls(&self, f: impl Fn(Vec2) -> Vec2) -> Seg2;
    /// The segment moved by the similarity `m`, exactly ([`Seg2Geom::mapped`]).
    fn similar(&self, m: &Similarity2) -> Seg2;
    /// The segment under a map of the plane that keeps shapes: `f` moves its points (an arc's centre
    /// and every control point), and `arc` says how it turns an arc (start `angle - start` and the
    /// sweep reversed when mirrored, `angle + start` otherwise; the radius scaled). Points go
    /// through `f` itself, so a map exact on points stays exact.
    fn mapped(&self, f: impl Fn(Vec2) -> Vec2, arc: ArcMap) -> Seg2;
    /// The smallest box round the piece, from its own points, not a polyline's (which falls short
    /// by up to its chord error, #34336): a line's ends; an arc's ends and the quarter points it
    /// passes; a cubic's and a conic's ends and the points where x or y turns, the roots of their
    /// derivatives (a quadratic in t for both, a conic's being the numerator of its quotient rule),
    /// exact to round-off. A higher-degree Bézier's is never smaller than it and larger by at most
    /// a billionth of its largest coordinate: the union of its parts' control boxes, halved until
    /// each lies within the box of the points reached on the curve grown by that much.
    fn bounds(&self) -> Aabb2;
    /// Its length along the curve.
    fn length(&self) -> f64;
    /// The nearest to either end, in parameter, that [`Seg2Geom::split_at`] splits a segment.
    const MIN_SPLIT: f64;
    /// The segment split at parameter `t` in (0, 1), at least [`Seg2Geom::MIN_SPLIT`] from either
    /// end (same kind, exact; conic halves are re-normalised so their end weights stay 1).
    fn split_at(&self, t: f64) -> (Seg2, Seg2);
    /// The part of the segment from parameter `t0` to `t1` (0 <= t0 < t1 <= 1), the same kind: it
    /// starts at `point_at(t0)` and ends at `point_at(t1)`, exactly as [`Seg2Geom::split_at`] there
    /// puts them. A conic's tail after the first split is re-normalised, which moves its parameter:
    /// `t1` is carried into it (its end weights scaled to 1 by the factor `c`, a point at `u` of the
    /// tail is at `u / (u + c (1 - u))`).
    fn part(&self, t0: f64, t1: f64) -> Seg2;
    /// Parameter of the closest point: exact for lines and arcs. The remaining curves are sampled and
    /// refined from every dip in the sampled distance, since the lowest sample can sit on the wrong
    /// part of the curve; the ends count, so a closed segment is searched from both.
    fn closest_param(&self, p: Vec2) -> f64;
    /// How far `p` is from the segment as drawn, not from the rest of its line or circle: the
    /// distance to its closest point ([`Seg2Geom::closest_param`]).
    fn distance_to(&self, p: Vec2) -> f64 {
        self.point_at(self.closest_param(p)).dist(p)
    }
    /// The pieces of the segment that none of `covers` runs along, in order along it, each longer
    /// than `tol`. A cover runs along the segment when its start, middle and end are all within
    /// `tol` of the segment as drawn ([`Seg2Geom::distance_to`]): one that only crosses it, or
    /// touches it, covers nothing. It covers the span between the closest parameters of its two
    /// ends. A segment nothing covers comes back whole, as the one piece. Each piece is a
    /// [`Seg2Geom::part`], so its ends are where [`Seg2Geom::split_at`] puts them.
    fn uncovered_by(&self, covers: &[Seg2], tol: f64) -> Vec<Seg2> {
        let mut covered: Vec<(f64, f64)> = covers
            .iter()
            .filter(|c| {
                [c.start(), c.mid(), c.end()]
                    .iter()
                    .all(|p| self.distance_to(*p) <= tol)
            })
            .map(|c| {
                let (a, b) = (self.closest_param(c.start()), self.closest_param(c.end()));
                (a.min(b), a.max(b))
            })
            .collect();
        covered.sort_by(|a, b| a.0.total_cmp(&b.0));
        // The end of the segment closes the last gap.
        covered.push((1.0, 1.0));
        let mut pieces = Vec::new();
        let mut at = 0.0_f64;
        for (from, to) in covered {
            if from > at {
                let piece = self.part(at, from);
                if piece.length() > tol {
                    pieces.push(piece);
                }
            }
            at = at.max(to);
        }
        pieces
    }
    /// The two halves of the segment (same kind, exact).
    fn split_half(&self) -> (Seg2, Seg2);
    /// Contribution to the loop's signed area (shoelace integral ½∮(x dy − y dx)).
    fn area_term(&self) -> f64;
    /// How many equal steps of `t` keep every chord within `tol` (above 0) of the segment, unrounded
    /// and with no floor or cap: an arc by its chord's bulge, the others by the largest second
    /// difference of their controls (Wang's bound).
    fn chords(&self, tol: f64) -> f64;
    /// Polyline approximation (including both end points) with at most `tol` chord error
    /// ([`Seg2Geom::chords`]) in 2 to 4096 pieces, an arc's tolerance at least a millionth of its radius.
    fn polyline(&self, tol: f64) -> Vec<Vec2>;
}

impl Seg2Geom for Seg2 {
    fn check(&self, max_abs: f64) -> Result<(), &'static str> {
        match *self {
            Seg2::Line { a, b } => controls(&[a, b], max_abs)?,
            Seg2::Arc {
                center,
                radius,
                start,
                sweep,
            } => {
                return crate::sketch::check_arc(center, radius, start, sweep, max_abs);
            }
            Seg2::Cubic { p0, p1, p2, p3 } => controls(&[p0, p1, p2, p3], max_abs)?,
            Seg2::Conic { a, apex, b, w } => {
                controls(&[a, apex, b], max_abs)?;
                require(
                    w.is_finite() && (MIN_POSITIVE..=MAX_WEIGHT).contains(&w),
                    "conic weight",
                )?;
            }
            Seg2::Bezier { n, ref p } => {
                require(
                    (4..=MAX_BEZIER_DEGREE).contains(&usize::from(n)),
                    "Bezier degree",
                )?;
                // The unused slots are serialized too: reject hidden non-finite/excessive values.
                coordinates(p.iter().flat_map(|q| [q.x, q.y]), max_abs)?;
                controls(p.get(..=usize::from(n)).ok_or("Bezier degree")?, max_abs)?;
            }
        }
        require(
            self.start().is_finite() && self.end().is_finite(),
            "non-finite curve endpoint",
        )
    }
    fn derivative(&self, t: f64) -> Vec2 {
        match *self {
            Seg2::Line { a, b } => b - a,
            Seg2::Arc {
                radius,
                start,
                sweep,
                ..
            } => Vec2::from_angle(start + sweep * t).perp() * (radius * sweep),
            Seg2::Cubic { p0, p1, p2, p3 } => {
                let u = 1.0 - t;
                (p1 - p0) * (3.0 * u * u) + (p2 - p1) * (6.0 * u * t) + (p3 - p2) * (3.0 * t * t)
            }
            Seg2::Conic { a, apex, b, w } => {
                let u = 1.0 - t;
                let (n, d) = (
                    a * (u * u) + apex * (2.0 * w * u * t) + b * (t * t),
                    u * u + 2.0 * w * u * t + t * t,
                );
                let (dn, dd) = (
                    a * (-2.0 * u) + apex * (2.0 * w * (1.0 - 2.0 * t)) + b * (2.0 * t),
                    -2.0 * u + 2.0 * w * (1.0 - 2.0 * t) + 2.0 * t,
                );
                (dn * d - n * dd) / (d * d).max(1e-300)
            }
            Seg2::Bezier { n, ref p } => {
                let c = bez(n, p);
                let diffs: Vec<Vec2> = c
                    .iter()
                    .zip(c.iter().skip(1))
                    .map(|(a, b)| (*b - *a) * (c.len() - 1) as f64)
                    .collect();
                casteljau(&diffs, t).0
            }
        }
    }
    fn derivatives(&self, t: f64, order: usize) -> Option<Vec<Vec2>> {
        if !t.is_finite() || order > MAX_DERIVATIVE_ORDER {
            return None;
        }
        let mut d = match *self {
            Seg2::Line { a, b } => {
                if !a.is_finite() || !b.is_finite() {
                    return None;
                }
                let mut d = vec![b - a];
                d.resize(MAX_DERIVATIVE_ORDER, Vec2::ZERO);
                d
            }
            Seg2::Arc {
                center,
                radius,
                start,
                sweep,
            } => {
                if !center.is_finite()
                    || !radius.is_finite()
                    || !start.is_finite()
                    || !sweep.is_finite()
                {
                    return None;
                }
                // Differentiating the radial direction twice returns its negative, so the
                // directions of the successive derivatives are tangential, radial, tangential…
                // with alternating signs, each order picking up one more factor of the sweep.
                let mut v = Vec2::from_angle(start + sweep * t).perp();
                let mut d = Vec::with_capacity(MAX_DERIVATIVE_ORDER);
                for j in 1..=MAX_DERIVATIVE_ORDER {
                    d.push(v * (radius * det::powi(sweep, j as i32)));
                    v = v.perp();
                }
                d
            }
            Seg2::Cubic { p0, p1, p2, p3 } => {
                bezier_derivatives(&[p0, p1, p2, p3], t, MAX_DERIVATIVE_ORDER)?
            }
            Seg2::Bezier { n, ref p } => bezier_derivatives(bez(n, p), t, MAX_DERIVATIVE_ORDER)?,
            Seg2::Conic { a, apex, b, w } => {
                if !a.is_finite() || !apex.is_finite() || !b.is_finite() || !w.is_finite() {
                    return None;
                }
                // The conic is `N(t) / d(t)` with `N` the quadratic through `a`, `w·apex`, `b` and
                // `d` its weight polynomial; both are evaluated here in the power basis (at the
                // ends `d` = 1, so a join is never singular). The quotient rule in its
                // derivative-of-a-product form gives the higher derivatives: the numerator of
                // `x⁽ʲ⁾` is `N⁽ʲ⁾` minus the terms that already use `d` and a lower `x`.
                let (n0, n1, n2) = (a, apex * (2.0 * w) - a * 2.0, a - apex * (2.0 * w) + b);
                let (e1, e2) = (2.0 * (w - 1.0), 2.0 * (1.0 - w));
                let quotient = |j: usize| match j {
                    0 => n0 + n1 * t + n2 * (t * t),
                    1 => n1 + n2 * (2.0 * t),
                    2 => n2 * 2.0,
                    _ => Vec2::ZERO,
                };
                let weight = |j: usize| match j {
                    0 => 1.0 + e1 * t + e2 * (t * t),
                    1 => e1 + e2 * (2.0 * t),
                    2 => e2 * 2.0,
                    _ => 0.0,
                };
                let den = weight(0);
                if den.abs().partial_cmp(&1e-300) != Some(std::cmp::Ordering::Greater) {
                    return None;
                }
                let mut x = vec![quotient(0) / den];
                for j in 1..=MAX_DERIVATIVE_ORDER {
                    let mut v = quotient(j);
                    // x holds j values here: x[j - i] for i = 1..=j is x read backwards.
                    for (i, xv) in (1..=j).zip(x.iter().rev()) {
                        v -= *xv * (weight(i) * binom(j, i));
                    }
                    x.push(v / den);
                }
                x.remove(0);
                x
            }
        };
        d.truncate(order);
        d.iter().all(|q| q.is_finite()).then_some(d)
    }
    fn start(&self) -> Vec2 {
        crate::sketch::seg_start(self)
    }
    fn end(&self) -> Vec2 {
        crate::sketch::seg_end(self)
    }
    fn point_at(&self, t: f64) -> Vec2 {
        crate::sketch::seg_point_at(self, t)
    }
    fn mid(&self) -> Vec2 {
        self.point_at(0.5)
    }
    fn start_tangent(&self) -> Vec2 {
        crate::sketch::seg_start_tangent(self)
    }
    fn end_tangent(&self) -> Vec2 {
        crate::sketch::seg_end_tangent(self)
    }
    fn reversed(&self) -> Seg2 {
        crate::sketch::seg_reversed(self)
    }
    fn map_controls(&self, f: impl Fn(Vec2) -> Vec2) -> Seg2 {
        match *self {
            Seg2::Line { a, b } => Seg2::Line { a: f(a), b: f(b) },
            Seg2::Cubic { p0, p1, p2, p3 } => Seg2::Cubic {
                p0: f(p0),
                p1: f(p1),
                p2: f(p2),
                p3: f(p3),
            },
            Seg2::Conic { a, apex, b, w } => Seg2::Conic {
                a: f(a),
                apex: f(apex),
                b: f(b),
                w,
            },
            Seg2::Bezier { n, mut p } => {
                p.iter_mut()
                    .take(usize::from(n) + 1)
                    .for_each(|q| *q = f(*q));
                Seg2::Bezier { n, p }
            }
            arc @ Seg2::Arc { .. } => arc,
        }
    }
    fn similar(&self, m: &Similarity2) -> Seg2 {
        self.mapped(
            |p| m.apply(p),
            ArcMap {
                angle: m.angle(),
                mirrored: false,
                scale: m.scale(),
            },
        )
    }
    fn mapped(&self, f: impl Fn(Vec2) -> Vec2, arc: ArcMap) -> Seg2 {
        let ArcMap {
            angle,
            mirrored,
            scale,
        } = arc;
        match *self {
            Seg2::Arc {
                center,
                radius,
                start,
                sweep,
            } => {
                let (start, sweep) = if mirrored {
                    (angle - start, -sweep)
                } else {
                    (angle + start, sweep)
                };
                Seg2::Arc {
                    center: f(center),
                    radius: radius * scale,
                    start,
                    sweep,
                }
            }
            _ => self.map_controls(f),
        }
    }
    fn bounds(&self) -> Aabb2 {
        match *self {
            Seg2::Line { a, b } => [a, b].into_iter().collect(),
            Seg2::Arc {
                center,
                radius,
                start,
                sweep,
            } => crate::sketch::arc_bounds(center, radius, start, sweep),
            Seg2::Cubic { p0, p1, p2, p3 } => {
                // A third of the derivative: d0 (1 - t)² + 2 d1 (1 - t) t + d2 t².
                let (d0, d1, d2) = (p1 - p0, p2 - p1, p3 - p2);
                turning_box(self, d0 - d1 * 2.0 + d2, (d1 - d0) * 2.0, d0)
            }
            Seg2::Conic { a, apex, b, w } => {
                // The conic is N(t) / d(t) in the power basis ([`Seg2Geom::derivatives`]); the
                // numerator of its derivative, N' d - N d', loses its cubic terms.
                let (n0, n1, n2) = (a, apex * (2.0 * w) - a * 2.0, a - apex * (2.0 * w) + b);
                let (e1, e2) = (2.0 * (w - 1.0), 2.0 * (1.0 - w));
                turning_box(self, n2 * e1 - n1 * e2, (n2 - n0 * e2) * 2.0, n1 - n0 * e1)
            }
            Seg2::Bezier { n, ref p } => halved_box(bez(n, p)),
        }
    }
    fn length(&self) -> f64 {
        match *self {
            Seg2::Line { a, b } => a.dist(b),
            Seg2::Arc { radius, sweep, .. } => (radius * sweep).abs(),
            Seg2::Cubic { .. } | Seg2::Conic { .. } | Seg2::Bezier { .. } => {
                integrate(self, |s, t| s.derivative(t).len())
            }
        }
    }
    const MIN_SPLIT: f64 = 1e-9;
    fn split_at(&self, t: f64) -> (Seg2, Seg2) {
        let t = t.clamp(Self::MIN_SPLIT, 1.0 - Self::MIN_SPLIT);
        match *self {
            Seg2::Line { a, b } => {
                let m = a.lerp(b, t);
                (Seg2::Line { a, b: m }, Seg2::Line { a: m, b })
            }
            Seg2::Arc {
                center,
                radius,
                start,
                sweep,
            } => (
                Seg2::Arc {
                    center,
                    radius,
                    start,
                    sweep: sweep * t,
                },
                Seg2::Arc {
                    center,
                    radius,
                    start: start + sweep * t,
                    sweep: sweep * (1.0 - t),
                },
            ),
            Seg2::Cubic { p0, p1, p2, p3 } => {
                let (a, b, c) = (p0.lerp(p1, t), p1.lerp(p2, t), p2.lerp(p3, t));
                let (d, e) = (a.lerp(b, t), b.lerp(c, t));
                let m = d.lerp(e, t);
                (
                    Seg2::Cubic {
                        p0,
                        p1: a,
                        p2: d,
                        p3: m,
                    },
                    Seg2::Cubic {
                        p0: m,
                        p1: e,
                        p2: c,
                        p3,
                    },
                )
            }
            Seg2::Conic { a, apex, b, w } => {
                // Homogeneous de Casteljau: (a, 1), (w·apex, w), (b, 1).
                let h = |p: Vec2, wt: f64| (p * wt, wt);
                let lerp = |x: (Vec2, f64), y: (Vec2, f64)| {
                    (x.0 * (1.0 - t) + y.0 * t, x.1 * (1.0 - t) + y.1 * t)
                };
                let (p0, p1, p2) = (h(a, 1.0), h(apex, w), h(b, 1.0));
                let (q0, q1) = (lerp(p0, p1), lerp(p1, p2));
                let r = lerp(q0, q1);
                let pt = |x: (Vec2, f64)| x.0 / x.1.max(1e-300);
                let m = pt(r);
                (
                    Seg2::Conic {
                        a,
                        apex: pt(q0),
                        b: m,
                        w: q0.1 / r.1.max(1e-300).sqrt(),
                    },
                    Seg2::Conic {
                        a: m,
                        apex: pt(q1),
                        b,
                        w: q1.1 / r.1.max(1e-300).sqrt(),
                    },
                )
            }
            Seg2::Bezier { n, ref p } => {
                let (_, l, r) = casteljau(bez(n, p), t);
                let mk = |c: &[Vec2]| bezier(c).unwrap_or(*self);
                (mk(&l), mk(&r))
            }
        }
    }
    fn part(&self, t0: f64, t1: f64) -> Seg2 {
        let tail = if t0 > 0.0 { self.split_at(t0).1 } else { *self };
        if t1 >= 1.0 {
            return tail;
        }
        let u = (t1 - t0) / (1.0 - t0);
        let s = match *self {
            Seg2::Conic { w, .. } if t0 > 0.0 => {
                let c = ((1.0 - t0) * (1.0 - t0) + 2.0 * w * t0 * (1.0 - t0) + t0 * t0).sqrt();
                u / (u + c * (1.0 - u))
            }
            _ => u,
        };
        tail.split_at(s).0
    }
    fn closest_param(&self, p: Vec2) -> f64 {
        const N: usize = 64;
        let finite = |p: Vec2| p.x.is_finite() && p.y.is_finite();
        match *self {
            Seg2::Line { a, b } if finite(a) && finite(b) && finite(p) => {
                let d = b - a;
                if a == b {
                    return 0.0;
                }
                let denominator = d.len2();
                let t = (p - a).dot(d) / denominator;
                if denominator > 0.0 && denominator.is_finite() && t.is_finite() {
                    return t.clamp(0.0, 1.0);
                }
            }
            Seg2::Arc {
                center,
                radius,
                start,
                sweep,
            } if radius > 0.0 && sweep != 0.0 => {
                let angle = (p - center).angle();
                let along = if sweep > 0.0 {
                    (angle - start).rem_euclid(TAU)
                } else {
                    (start - angle).rem_euclid(TAU)
                };
                if along <= sweep.abs() {
                    return along / sweep.abs();
                }
                return if self.start().dist(p) <= self.end().dist(p) {
                    0.0
                } else {
                    1.0
                };
            }
            _ => {}
        }
        let at = |i: usize| i as f64 / N as f64;
        let dist: [f64; N + 1] = std::array::from_fn(|i| self.point_at(at(i)).dist(p));
        // Refined from sample `i`, within its neighbours.
        let refine = |i: usize| {
            let t = newton_closest(self, p, at(i), at(i.saturating_sub(1)), at((i + 1).min(N)));
            (t, self.point_at(t).dist(p))
        };
        let lowest = dist
            .iter()
            .enumerate()
            .min_by(|a, b| a.1.total_cmp(b.1))
            .map_or(0, |(i, _)| i);
        let (mut t, mut near) = refine(lowest);
        let below = |i: usize, j: usize| dist.get(i).zip(dist.get(j)).is_some_and(|(a, b)| a < b);
        let not_above =
            |i: usize, j: usize| dist.get(i).zip(dist.get(j)).is_some_and(|(a, b)| a <= b);
        for i in (0..=N).filter(|&i| {
            i != lowest && (i == 0 || below(i, i - 1)) && (i == N || not_above(i, i + 1))
        }) {
            let (other, d) = refine(i);
            // Clearly nearer only: two parts of a curve the same distance away keep the first answer.
            if d + 1e-12 * (1.0 + d) < near {
                (t, near) = (other, d);
            }
        }
        t
    }
    fn split_half(&self) -> (Seg2, Seg2) {
        match *self {
            Seg2::Line { a, b } => {
                let m = a.lerp(b, 0.5);
                (Seg2::Line { a, b: m }, Seg2::Line { a: m, b })
            }
            Seg2::Arc {
                center,
                radius,
                start,
                sweep,
            } => (
                Seg2::Arc {
                    center,
                    radius,
                    start,
                    sweep: sweep / 2.0,
                },
                Seg2::Arc {
                    center,
                    radius,
                    start: start + sweep / 2.0,
                    sweep: sweep / 2.0,
                },
            ),
            Seg2::Cubic { p0, p1, p2, p3 } => {
                let (a, b, c) = (p0.lerp(p1, 0.5), p1.lerp(p2, 0.5), p2.lerp(p3, 0.5));
                let (d, e) = (a.lerp(b, 0.5), b.lerp(c, 0.5));
                let m = d.lerp(e, 0.5);
                (
                    Seg2::Cubic {
                        p0,
                        p1: a,
                        p2: d,
                        p3: m,
                    },
                    Seg2::Cubic {
                        p0: m,
                        p1: e,
                        p2: c,
                        p3,
                    },
                )
            }
            Seg2::Conic { a, apex, b, w } => {
                // Rational de Casteljau at the middle, weights normalised to 1 at the ends.
                let m = self.point_at(0.5);
                let w2 = ((1.0 + w) / 2.0).max(0.0).sqrt();
                let (l, r) = ((a + apex * w) / (1.0 + w), (apex * w + b) / (1.0 + w));
                (
                    Seg2::Conic {
                        a,
                        apex: l,
                        b: m,
                        w: w2,
                    },
                    Seg2::Conic {
                        a: m,
                        apex: r,
                        b,
                        w: w2,
                    },
                )
            }
            Seg2::Bezier { .. } => self.split_at(0.5),
        }
    }
    fn area_term(&self) -> f64 {
        match *self {
            Seg2::Line { a, b } => 0.5 * a.cross(b),
            Seg2::Arc { radius, sweep, .. } => {
                let (a, b) = (self.start(), self.end());
                // Chord term plus the circular segment between chord and arc.
                0.5 * a.cross(b) + 0.5 * radius * radius * (sweep - det::sin(sweep))
            }
            Seg2::Cubic { .. } | Seg2::Conic { .. } | Seg2::Bezier { .. } => {
                integrate(self, |s, t| 0.5 * s.point_at(t).cross(s.derivative(t)))
            }
        }
    }
    fn chords(&self, tol: f64) -> f64 {
        crate::sketch::seg_chords(self, tol)
    }
    fn polyline(&self, tol: f64) -> Vec<Vec2> {
        crate::sketch::seg_polyline(self, tol)
    }
}

/// The geometry of a profile loop ([`Loop2`]): area, orientation, containment and polylines.
pub trait Loop2Geom {
    /// The radius of the largest circle inside the loop, to about `tol` ([`Region2Geom::inradius`]).
    fn inradius(&self, tol: f64) -> f64;
    /// Signed area: positive when counter-clockwise.
    fn signed_area(&self) -> f64;
    /// The same loop run the other way round.
    fn reversed(&self) -> Loop2;
    /// Whether the loop runs counter-clockwise ([`Loop2::ccw`] keeps it as it is).
    fn is_ccw(&self) -> bool;
    /// Counter-clockwise copy.
    fn ccw(&self) -> Loop2;
    /// Each segment with the next and the last with the first: the loop's joints, where one
    /// segment should end on the start of the next.
    fn joints(&self) -> impl Iterator<Item = (&Seg2, &Seg2)> + Clone;
    /// The loop as a polyline within `tol`: each segment's points but its last, which the next
    /// segment starts on.
    fn polyline(&self, tol: f64) -> Ring<Vec2>;
    /// Even-odd point containment against the polyline approximation.
    fn contains(&self, p: Vec2) -> bool;
    /// Area-weighted centroid (of the polyline approximation).
    fn centroid(&self) -> Vec2;
    /// Closed within `tol`?
    fn is_closed(&self, tol: f64) -> bool;
}

impl Loop2Geom for Loop2 {
    fn inradius(&self, tol: f64) -> f64 {
        max_clearance(&[self.polyline(tol)])
    }
    fn signed_area(&self) -> f64 {
        // Summed about the loop's first point, not the origin: far from the origin each term
        // about the origin is the distance squared, and its rounding swamps a small loop's area.
        let Some(o) = self.segs.first().map(Seg2::start) else {
            return 0.0;
        };
        self.segs
            .iter()
            .map(|s| s.mapped(|p| p - o, ArcMap::turn(0.0, false)).area_term())
            .sum()
    }
    fn reversed(&self) -> Loop2 {
        Loop2 {
            segs: self.segs.iter().rev().map(Seg2::reversed).collect(),
        }
    }
    fn is_ccw(&self) -> bool {
        self.signed_area() >= 0.0
    }
    fn ccw(&self) -> Loop2 {
        if self.is_ccw() {
            self.clone()
        } else {
            self.reversed()
        }
    }
    fn joints(&self) -> impl Iterator<Item = (&Seg2, &Seg2)> + Clone {
        crate::ring::around(&self.segs)
    }
    fn polyline(&self, tol: f64) -> Ring<Vec2> {
        self.segs
            .iter()
            .flat_map(|s| {
                let p = s.polyline(tol);
                let n = p.len().saturating_sub(1);
                p.into_iter().take(n)
            })
            .collect()
    }
    fn contains(&self, p: Vec2) -> bool {
        self.polyline(CONTAINS_TOL).contains(p)
    }
    fn centroid(&self) -> Vec2 {
        let poly = self.polyline(1e-3);
        let n = poly.len();
        // Measured from the first point, as the area is.
        let o = poly.first().copied().unwrap_or_default();
        let (mut a2, mut c) = (0.0, Vec2::ZERO);
        for i in 0..n {
            let (Some(p), Some(q)) = (poly.get(i), poly.get((i + 1) % n)) else {
                continue;
            };
            let (p, q) = (*p - o, *q - o);
            let k = p.cross(q);
            a2 += k;
            c += (p + q) * k;
        }
        if a2.abs() < 1e-15 {
            o
        } else {
            o + c / (3.0 * a2)
        }
    }
    fn is_closed(&self, tol: f64) -> bool {
        let n = self.segs.len();
        n > 0
            && (0..n).all(|i| match (self.segs.get(i), self.segs.get((i + 1) % n)) {
                (Some(a), Some(b)) => a.end().dist(b.start()) <= tol,
                _ => false,
            })
    }
}

/// The geometry of a profile region ([`Region2`]): area, containment, inradius and triangles.
pub trait Region2Geom {
    /// The area inside the outer loop less the holes'.
    fn area(&self) -> f64;
    /// A point strictly inside the region (for picking and labels).
    fn interior_point(&self) -> Vec2;
    /// Whether `p` lies inside the region.
    fn contains(&self, p: Vec2) -> bool;
    /// The region ready to test many points: [`Region2Geom::contains`] makes its loops' polylines
    /// again for each.
    fn prepared(&self) -> PreparedRegion2<'_>;
    /// The radius of the largest circle inside the region: how far its sides can move inwards
    /// before they meet (a taper going in closes it there). Found by a grid search refined
    /// around the best point, to about `tol`.
    fn inradius(&self, tol: f64) -> f64;
    /// Triangles covering the region (for filled display), by slabs between the vertex
    /// heights: inside each slab the boundary edges don't cross, so consecutive crossings pair
    /// up into trapezoids.
    fn triangulate(&self, tol: f64) -> Vec<[Vec2; 3]>;
    /// The region's centre of area.
    fn centroid(&self) -> Vec2;
    /// The smallest box round the region: its pieces' boxes ([`Seg2Geom::bounds`]) together, so
    /// it follows a curve, not its control points (holes included, though they lie inside). Empty
    /// for a region with no pieces.
    fn bounds(&self) -> Aabb2;
}

/// The chord error of the polylines a point is tested against.
const CONTAINS_TOL: f64 = 1e-3;

/// A region ready to test many points ([`Region2Geom::prepared`]): each loop's polyline is made
/// once, a hole's when a point inside the outer loop first needs it.
#[derive(Clone, Debug)]
pub struct PreparedRegion2<'a> {
    outer: Ring<Vec2>,
    holes: Vec<(&'a Loop2, OnceCell<Ring<Vec2>>)>,
}

impl PreparedRegion2<'_> {
    /// Whether `p` lies inside the region.
    pub fn contains(&self, p: Vec2) -> bool {
        self.outer.contains(p)
            && !self
                .holes
                .iter()
                .any(|(h, poly)| poly.get_or_init(|| h.polyline(CONTAINS_TOL)).contains(p))
    }
}

impl Region2Geom for Region2 {
    fn area(&self) -> f64 {
        self.outer.signed_area().abs()
            - self
                .holes
                .iter()
                .map(|h| h.signed_area().abs())
                .sum::<f64>()
    }
    fn interior_point(&self) -> Vec2 {
        let c = self.centroid();
        if self.contains(c) {
            return c;
        }
        // Scan a few horizontal lines for the midpoint of the widest inside span.
        let poly = self.outer.polyline(1e-2);
        let (mut y0, mut y1) = (f64::INFINITY, f64::NEG_INFINITY);
        for p in &poly {
            y0 = y0.min(p.y);
            y1 = y1.max(p.y);
        }
        for k in 1..16 {
            let y = y0 + (y1 - y0) * f64::from(k) / 16.0;
            let mut xs: Vec<f64> = Vec::new();
            for l in self.loops() {
                let pl = l.polyline(1e-2);
                let n = pl.len();
                for i in 0..n {
                    let (Some(a), Some(b)) = (pl.get(i), pl.get((i + 1) % n)) else {
                        continue;
                    };
                    if (a.y > y) != (b.y > y) {
                        xs.push(a.x + (y - a.y) / (b.y - a.y) * (b.x - a.x));
                    }
                }
            }
            xs.sort_by(f64::total_cmp);
            for w in xs.chunks(2) {
                if let [a, b] = w {
                    let p = Vec2::new((a + b) * 0.5, y);
                    if self.contains(p) {
                        return p;
                    }
                }
            }
        }
        c
    }
    fn contains(&self, p: Vec2) -> bool {
        self.prepared().contains(p)
    }
    fn prepared(&self) -> PreparedRegion2<'_> {
        PreparedRegion2 {
            outer: self.outer.polyline(CONTAINS_TOL),
            holes: self.holes.iter().map(|h| (h, OnceCell::new())).collect(),
        }
    }
    fn inradius(&self, tol: f64) -> f64 {
        let loops: Vec<Ring<Vec2>> = self.loops().map(|l| l.polyline(tol)).collect();
        max_clearance(&loops)
    }
    fn triangulate(&self, tol: f64) -> Vec<[Vec2; 3]> {
        let mut edges: Vec<(Vec2, Vec2)> = Vec::new();
        for l in self.loops() {
            let pl = l.polyline(tol);
            let n = pl.len();
            for i in 0..n {
                let (Some(a), Some(b)) = (pl.get(i), pl.get((i + 1) % n)) else {
                    continue;
                };
                if (a.y - b.y).abs() > 1e-12 {
                    edges.push(if a.y < b.y { (*a, *b) } else { (*b, *a) });
                }
            }
        }
        if edges.len() > 20_000 {
            return Vec::new();
        }
        let mut ys: Vec<f64> = edges.iter().flat_map(|(a, b)| [a.y, b.y]).collect();
        ys.sort_by(f64::total_cmp);
        ys.dedup_by(|a, b| (*a - *b).abs() < 1e-12);
        let x_at =
            |e: &(Vec2, Vec2), y: f64| e.0.x + (y - e.0.y) / (e.1.y - e.0.y) * (e.1.x - e.0.x);
        // Sweep upward: an edge joins the slabs once its lower end is passed and leaves after
        // its upper end, so each slab sorts only the edges crossing it (a finely sampled ring
        // has hundreds of slabs and edges, but four edges in each slab).
        edges.sort_by(|a, b| a.0.y.total_cmp(&b.0.y));
        let mut next = 0;
        let mut span: Vec<&(Vec2, Vec2)> = Vec::new();
        let mut out = Vec::new();
        for (&y0, &y1) in ys.iter().zip(ys.iter().skip(1)) {
            let ym = (y0 + y1) * 0.5;
            while let Some(e) = edges.get(next)
                && e.0.y <= ym
            {
                span.push(e);
                next += 1;
            }
            span.retain(|e| e.1.y >= ym);
            span.sort_by(|a, b| x_at(a, ym).total_cmp(&x_at(b, ym)));
            for pair in span.chunks(2) {
                let [l, r] = pair else { continue };
                let (a, b) = (Vec2::new(x_at(l, y0), y0), Vec2::new(x_at(r, y0), y0));
                let (c, d) = (Vec2::new(x_at(r, y1), y1), Vec2::new(x_at(l, y1), y1));
                out.push([a, b, c]);
                out.push([a, c, d]);
            }
        }
        out
    }
    fn centroid(&self) -> Vec2 {
        // Moments about the outer loop's first point, so that they keep their digits far from
        // the origin.
        let o = self.outer.segs.first().map(Seg2::start).unwrap_or_default();
        let ao = self.outer.signed_area().abs();
        let mut c = (self.outer.centroid() - o) * ao;
        let mut a = ao;
        for h in &self.holes {
            let ah = h.signed_area().abs();
            c -= (h.centroid() - o) * ah;
            a -= ah;
        }
        if a.abs() < 1e-15 {
            self.outer.centroid()
        } else {
            o + c / a
        }
    }
    fn bounds(&self) -> Aabb2 {
        self.loops()
            .flat_map(|l| &l.segs)
            .fold(Aabb2::EMPTY, |b, s| b.union(&s.bounds()))
    }
}

// Helpers of Seg2Geom.
/// The box round a curve's ends and the points where its x or its y turns: the roots inside
/// (0, 1) of `a t² + b t + c`, taken per coordinate, which has the sign of the curve's derivative.
fn turning_box(seg: &Seg2, a: Vec2, b: Vec2, c: Vec2) -> Aabb2 {
    let mut bounds: Aabb2 = [seg.start(), seg.end()].into_iter().collect();
    for t in roots_inside(a.x, b.x, c.x)
        .into_iter()
        .chain(roots_inside(a.y, b.y, c.y))
        .flatten()
    {
        bounds.add(seg.point_at(t));
    }
    bounds
}

/// The roots of `a t² + b t + c` strictly inside (0, 1), by the form that loses no digits to
/// cancellation (`q = -(b + sign(b) √disc) / 2`, roots `q / a` and `c / q`); a linear or a
/// constant one has its root, or none, as `q / a` or `c / q` is not finite.
fn roots_inside(a: f64, b: f64, c: f64) -> [Option<f64>; 2] {
    let disc = b * b - 4.0 * a * c;
    if disc.is_nan() || disc < 0.0 {
        return [None, None];
    }
    let q = -0.5 * (b + det::sqrt(disc).copysign(b));
    let inside = |t: f64| (t > 0.0 && t < 1.0).then_some(t);
    [inside(q / a), inside(c / q)]
}

/// Most halvings [`halved_box`] makes: past them, the parts left keep their control boxes, which
/// still hold them.
const MAX_BOX_HALVINGS: usize = 1024;

/// The box round a Bézier piece of controls `c`, never smaller than it: the piece is halved until
/// each part's control box (which holds the part) lies within the box of the points reached on
/// the curve, its ends and every halving point, grown by a billionth of its largest coordinate;
/// the answer is the union of those parts' boxes, so it exceeds the curve's own by at most that.
fn halved_box(c: &[Vec2]) -> Aabb2 {
    let hull = |c: &[Vec2]| c.iter().copied().collect::<Aabb2>();
    let eps = 1e-9
        * c.iter()
            .fold(1.0_f64, |m, p| m.max(p.x.abs()).max(p.y.abs()));
    let mut reached: Aabb2 = [c.first(), c.last()]
        .into_iter()
        .flatten()
        .copied()
        .collect();
    let mut bounds = reached;
    let mut parts = vec![c.to_vec()];
    let mut halvings = 0;
    while let Some(part) = parts.pop() {
        let b = hull(&part);
        let settled = b.min.x >= reached.min.x - eps
            && b.min.y >= reached.min.y - eps
            && b.max.x <= reached.max.x + eps
            && b.max.y <= reached.max.y + eps;
        if settled || halvings >= MAX_BOX_HALVINGS {
            bounds = bounds.union(&b);
            continue;
        }
        halvings += 1;
        let (mid, left, right) = casteljau(&part, 0.5);
        reached.add(mid);
        parts.push(left);
        parts.push(right);
    }
    bounds
}

/// Newton's method for the parameter of the point nearest `p`, from `t`, within `[lo, hi]`: the
/// range closes in on the minimum, and a step that leaves it bisects.
fn newton_closest(seg: &Seg2, p: Vec2, mut t: f64, mut lo: f64, mut hi: f64) -> f64 {
    for _ in 0..30 {
        let (q, d) = (seg.point_at(t), seg.derivative(t));
        let (d2, h) = (
            (seg.derivative((t + 1e-6).min(1.0)) - seg.derivative((t - 1e-6).max(0.0))) / 2e-6,
            q - p,
        );
        let f = h.dot(d);
        let df = d.dot(d) + h.dot(d2);
        if f < 0.0 {
            lo = t;
        } else if f > 0.0 {
            hi = t;
        } else {
            break;
        }
        let step = t - f / df;
        // Arrived, even where the step rounds to the end of the range it has just closed.
        if (step - t).abs() < 1e-14 {
            break;
        }
        t = if step > lo && step < hi {
            step
        } else {
            0.5 * (lo + hi)
        };
    }
    t
}
/// ∫₀¹ f(t) dt by composite Gauss–Legendre (16 pieces of 5 points).
fn integrate(seg: &Seg2, f: impl Fn(&Seg2, f64) -> f64) -> f64 {
    let n = 16;
    let mut sum = 0.0;
    for k in 0..n {
        let (t0, h) = (f64::from(k) / f64::from(n), 1.0 / f64::from(n));
        for (x, w) in GL5 {
            sum += w * h * f(seg, t0 + x * h);
        }
    }
    sum
}

// The distance-to-segment neighborhood is convex. De Casteljau control hulls
// therefore certify a bound on the whole curve, not just sampled positions.
// Projection along the chord is continuous from one end to the other, so the
// same bound holds in both directions between the curve and the replacement.
fn cubic_near_chord(points: [Vec2; 4], a: Vec2, b: Vec2, tolerance: f64, depth: u8) -> bool {
    let chord = b - a;
    let length = chord.len();
    if length <= 1e-12 || tolerance <= 0.0 {
        return false;
    }
    let near = |p: Vec2| {
        let along = (p - a).dot(chord) / length;
        let across = (p - a).cross(chord).abs() / length;
        // L1 bounds Euclidean distance, including beyond either end.
        across + (-along).max(0.0) + (along - length).max(0.0) <= tolerance
    };
    if points.iter().all(|p| near(*p)) {
        return true;
    }
    if depth == 0 {
        return false;
    }
    let [p0, p1, p2, p3] = points;
    let q0 = (p0 + p1) * 0.5;
    let q1 = (p1 + p2) * 0.5;
    let q2 = (p2 + p3) * 0.5;
    let r0 = (q0 + q1) * 0.5;
    let r1 = (q1 + q2) * 0.5;
    let mid = (r0 + r1) * 0.5;
    cubic_near_chord([p0, q0, r0, mid], a, b, tolerance, depth - 1)
        && cubic_near_chord([mid, r1, q2, p3], a, b, tolerance, depth - 1)
}

/// Certify a short or reversing cubic's replacement by its chord, with clearance
/// from other contours. Control hull boxes enclose lines and polynomial Beziers;
/// unsupported segments conservatively prevent cleanup.
pub fn cubic_cleanup_chord(points: [Vec2; 4], tolerance: f64, others: &[Vec<Seg2>]) -> bool {
    if !tolerance.is_finite() || !points.iter().all(|p| p.x.is_finite() && p.y.is_finite()) {
        return false;
    }
    let [a, c1, c2, b] = points;
    let chord = b - a;
    let start = c1 - a;
    let end = b - c2;
    let middle = c2 - c1;
    let suspect = start.dot(chord) < 0.0
        || end.dot(chord) < 0.0
        || start.dot(middle) < 0.0
        || end.dot(middle) < 0.0
        || (start.len() > 0.0 && start.len() < tolerance)
        || (end.len() > 0.0 && end.len() < tolerance);
    if !suspect || !cubic_near_chord(points, a, b, tolerance, 10) {
        return false;
    }
    others.iter().flatten().all(|seg| {
        let controls = match seg {
            Seg2::Line { a, b } => vec![*a, *b],
            Seg2::Cubic { p0, p1, p2, p3 } => vec![*p0, *p1, *p2, *p3],
            Seg2::Conic { a, apex, b, w } if *w > 0.0 => vec![*a, *apex, *b],
            _ => return false,
        };
        if !controls.iter().all(|p| p.x.is_finite() && p.y.is_finite()) {
            return false;
        }
        // Disjoint expanded boxes prove Euclidean clearance greater than the
        // cleanup bound. Failure to prove clearance retains the original curve.
        let min_x = controls.iter().fold(f64::INFINITY, |v, p| v.min(p.x));
        let max_x = controls.iter().fold(f64::NEG_INFINITY, |v, p| v.max(p.x));
        let min_y = controls.iter().fold(f64::INFINITY, |v, p| v.min(p.y));
        let max_y = controls.iter().fold(f64::NEG_INFINITY, |v, p| v.max(p.y));
        max_x < a.x.min(b.x) - tolerance
            || min_x > a.x.max(b.x) + tolerance
            || max_y < a.y.min(b.y) - tolerance
            || min_y > a.y.max(b.y) + tolerance
    })
}

// A pair of outward-rounded coordinates. Every subdivision below encloses the
// exact restriction of the input cubic, including de Casteljau rounding.
#[derive(Clone, Copy)]
struct TextHullPoint(crate::interval::Interval, crate::interval::Interval);

impl TextHullPoint {
    fn point(p: Vec2) -> Self {
        Self(
            crate::interval::Interval::point(p.x),
            crate::interval::Interval::point(p.y),
        )
    }
    fn add(self, b: Self) -> Self {
        Self(self.0.add(b.0), self.1.add(b.1))
    }
    fn sub(self, b: Self) -> Self {
        Self(self.0.sub(b.0), self.1.sub(b.1))
    }
    fn scale(self, s: crate::interval::Interval) -> Self {
        Self(self.0.mul(s), self.1.mul(s))
    }
    fn cross(self, b: Self) -> crate::interval::Interval {
        self.0.mul(b.1).sub(self.1.mul(b.0))
    }
    fn norm2(self) -> crate::interval::Interval {
        self.0.square().add(self.1.square())
    }
    fn mid(self) -> Vec2 {
        Vec2::new(
            self.0.lo * 0.5 + self.0.hi * 0.5,
            self.1.lo * 0.5 + self.1.hi * 0.5,
        )
    }
}

fn text_hull_split(
    p: [TextHullPoint; 4],
    t: crate::interval::Interval,
) -> ([TextHullPoint; 4], [TextHullPoint; 4]) {
    let [a, b, c, d] = p;
    let mix = |a: TextHullPoint, b: TextHullPoint| {
        a.scale(crate::interval::Interval::point(1.0).sub(t))
            .add(b.scale(t))
    };
    let (ab, bc, cd) = (mix(a, b), mix(b, c), mix(c, d));
    let (abc, bcd) = (mix(ab, bc), mix(bc, cd));
    let m = mix(abc, bcd);
    ([a, ab, abc, m], [m, bcd, cd, d])
}

fn text_hull_box(p: [TextHullPoint; 4]) -> TextHullPoint {
    let [a, b, c, d] = p;
    TextHullPoint(
        a.0.hull(b.0).hull(c.0).hull(d.0),
        a.1.hull(b.1).hull(c.1).hull(d.1),
    )
}

// Enclose the true bounding-box diagonal, rather than sizing the radius by text
// height or by a display polyline. Endpoints bound the box from inside; control
// hulls bound it from outside. Eight dyadic subdivisions tighten both bounds.
fn text_radius_threshold(p: [TextHullPoint; 4]) -> crate::interval::Interval {
    use crate::interval::Interval as I;
    let mut stack = vec![(p, 0_u8)];
    let mut outer = text_hull_box(p);
    let mut inner = text_hull_box(p);
    let mut first = true;
    while let Some((q, depth)) = stack.pop() {
        if depth < 8 {
            let (l, r) = text_hull_split(q, I::point(0.5));
            stack.push((r, depth + 1));
            stack.push((l, depth + 1));
        } else {
            let [a, _, _, b] = q;
            let h = text_hull_box(q);
            // Store minima of upper endpoint bounds and maxima of lower bounds
            // in an ordinary interval-shaped pair (it need not itself be ordered).
            let ends = TextHullPoint(
                I {
                    lo: a.0.hi.min(b.0.hi),
                    hi: a.0.lo.max(b.0.lo),
                },
                I {
                    lo: a.1.hi.min(b.1.hi),
                    hi: a.1.lo.max(b.1.lo),
                },
            );
            if first {
                outer = h;
                inner = ends;
                first = false;
            } else {
                outer = TextHullPoint(outer.0.hull(h.0), outer.1.hull(h.1));
                inner = TextHullPoint(
                    I {
                        lo: inner.0.lo.min(ends.0.lo),
                        hi: inner.0.hi.max(ends.0.hi),
                    },
                    I {
                        lo: inner.1.lo.min(ends.1.lo),
                        hi: inner.1.hi.max(ends.1.hi),
                    },
                );
            }
        }
    }
    let width = |o: I, i: I| I {
        lo: I::point(i.hi).sub(I::point(i.lo)).lo.max(0.0),
        hi: I::point(o.hi).sub(I::point(o.lo)).hi,
    };
    let x = width(outer.0, inner.0);
    let y = width(outer.1, inner.1);
    x.square().add(y.square()).sqrt().div(I::point(10_000.0))
}

fn text_radius_terms(
    p: [TextHullPoint; 4],
    t: crate::interval::Interval,
) -> (crate::interval::Interval, crate::interval::Interval) {
    use crate::interval::Interval as I;
    let [a, b, c, d] = p;
    let (v0, v1, v2) = (
        b.sub(a).scale(I::point(3.0)),
        c.sub(b).scale(I::point(3.0)),
        d.sub(c).scale(I::point(3.0)),
    );
    let u = I::point(1.0).sub(t);
    let v = v0
        .scale(u.square())
        .add(v1.scale(u.mul(t).scale(2.0)))
        .add(v2.scale(t.square()));
    let (w0, w1) = (
        v1.sub(v0).scale(I::point(2.0)),
        v2.sub(v1).scale(I::point(2.0)),
    );
    let w = w0.scale(u).add(w1.scale(t));
    let n = v.norm2();
    (n.mul(n).mul(n), v.cross(w).square())
}

fn text_hull_restrict(p: [TextHullPoint; 4], lo: f64, hi: f64) -> [TextHullPoint; 4] {
    use crate::interval::Interval as I;
    let (left, _) = text_hull_split(p, I::point(hi));
    if lo == 0.0 {
        left
    } else {
        text_hull_split(left, I::point(lo).div(I::point(hi))).1
    }
}

fn text_retained_cubic(
    p: [TextHullPoint; 4],
    start: Vec2,
    end: Vec2,
    tolerance: f64,
) -> Option<Seg2> {
    use crate::interval::Interval as I;
    let [a, b, c, d] = p;
    let (p1, p2) = (b.mid(), c.mid());
    // Matching Bernstein coefficients bound the pointwise rounding error of
    // the retained restriction by the largest control-point error.
    let limit = I::point(tolerance).square();
    if [(a, start), (b, p1), (c, p2), (d, end)]
        .into_iter()
        .any(|(exact, rounded)| {
            let error = exact.sub(TextHullPoint::point(rounded)).norm2();
            !error.is_finite() || error.hi > limit.lo
        })
    {
        return None;
    }
    Some(Seg2::Cubic {
        p0: start,
        p1,
        p2,
        p3: end,
    })
}

/// How [`cubic_cleanup_corners`] replaces a stretch that is too tight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextCorner {
    /// The two tangents at its ends carried on to where they meet.
    Pointed,
    /// Its chord. A curve that hooks back at its end can pass the segment after it, and tangents
    /// carried on pass it too; the chord stays on the near side.
    Flat,
}

/// Replace certified enclosures of sub-minimum-radius portions of a text cubic
/// by sharp corners. `tolerance` is the caller's text height / 500, in model units.
/// Points within `join` of each other are one point to the caller: every piece made here has its
/// ends farther apart than that, a stretch being widened until it has, or the cubic is kept.
/// The radius minimum remains the kernel's true box diagonal / 10000 (unit span).
/// The segments in `others` (other contours, and the rest of this one that does not meet the
/// cubic) must have disjoint control boxes at every changed stretch.
/// No change, including subdivision, is returned without a proved bad interval.
/// Unresolved arithmetic, exhausted subdivision or an unproved deviation retains
/// the original cubic. Work is bounded by 8192 nodes, depth 24 and 256 expansion steps per range.
pub fn cubic_cleanup_corners(
    points: [Vec2; 4],
    tolerance: f64,
    join: f64,
    others: &[Vec<Seg2>],
    corner: TextCorner,
) -> Option<Vec<Seg2>> {
    use crate::interval::Interval as I;
    if !tolerance.is_finite()
        || tolerance <= 0.0
        || !join.is_finite()
        || join < 0.0
        || !points.iter().all(|p| p.x.is_finite() && p.y.is_finite())
    {
        return None;
    }
    let [first_point, _, _, last_point] = points;
    let original = points.map(TextHullPoint::point);
    let threshold = text_radius_threshold(original).square();
    if !threshold.is_finite() || threshold.lo <= 0.0 {
        return None;
    }
    let mut stack = vec![(0.0, 1.0, 0_u8)];
    let mut ranges: Vec<(f64, f64, bool)> = Vec::new();
    let mut visits = 0;
    while let Some((lo, hi, depth)) = stack.pop() {
        visits += 1;
        if visits > 8192 {
            return None;
        }
        let (speed6, cross2) = text_radius_terms(original, I { lo, hi });
        let limit = threshold.mul(cross2);
        // Compare R² without division: zero curvature has infinite radius,
        // whereas a stationary point remains unresolved and is subdivided.
        if speed6.is_finite() && limit.is_finite() && speed6.lo > limit.hi {
            continue;
        }
        let bad = speed6.is_finite() && limit.is_finite() && speed6.hi < limit.lo;
        if bad || depth == 24 {
            if let Some(last) = ranges.last_mut()
                && last.1 == lo
            {
                last.1 = hi;
                last.2 |= bad;
            } else {
                ranges.push((lo, hi, bad));
            }
        } else {
            let mid = lo * 0.5 + hi * 0.5;
            stack.push((mid, hi, depth + 1));
            stack.push((lo, mid, depth + 1));
        }
    }
    if ranges.is_empty() || ranges.iter().any(|r| !r.2) {
        return None;
    }
    let join2 = I::point(join).square().hi;
    let apart = |a: TextHullPoint, b: TextHullPoint| a.sub(b).norm2().lo > join2;
    // A certified bad interval can be much narrower than the modelling scale:
    // its two shoulders would then collapse into one profile vertex. Enclose
    // it in a stretch whose endpoint separation is at least the radius minimum
    // and more than the joining distance.
    // The deviation and contour-clearance certificates below still apply to
    // the entire expanded stretch, not just to its bad-radius subset.
    let mut expanded: Vec<(f64, f64)> = Vec::new();
    for (mut lo, mut hi, _) in ranges {
        let mut separated = false;
        for _ in 0..256 {
            let [a, _, _, d] = text_hull_restrict(original, lo, hi);
            if d.sub(a).norm2().lo >= threshold.hi && apart(a, d) {
                separated = true;
                break;
            }
            let padding = (hi - lo) / 16.0;
            lo = (lo - padding).max(0.0);
            hi = (hi + padding).min(1.0);
        }
        if !separated {
            return None;
        }
        // What would be left of the cubic beside the stretch goes with it when its own ends
        // would join.
        let [a, _, _, d] = text_hull_restrict(original, lo, hi);
        if !apart(TextHullPoint::point(first_point), a) {
            lo = 0.0;
        }
        if !apart(d, TextHullPoint::point(last_point)) {
            hi = 1.0;
        }
        if let Some(last) = expanded.last_mut()
            && (lo <= last.1 || {
                let [_, _, _, before] = text_hull_restrict(original, last.0, last.1);
                !apart(before, a)
            })
        {
            last.1 = last.1.max(hi);
        } else {
            expanded.push((lo, hi));
        }
    }
    let mut out = Vec::new();
    let mut cursor = 0.0;
    let mut end = points.into_iter().next()?;
    for (lo, hi) in expanded {
        let [a, b, c, d] = text_hull_restrict(original, lo, hi);
        let (v, w) = (b.sub(a), d.sub(c));
        let determinant = v.cross(w);
        let start = if lo == cursor { end } else { a.mid() };
        // The cubic's own end stays exactly where it is: the midpoint of its enclosure can be
        // the next double, and the next segment starts at the original.
        let finish = if hi >= 1.0 { last_point } else { d.mid() };
        // Widened stretches that ran into each other can come round to where they began.
        let from = TextHullPoint::point(start);
        let to = TextHullPoint::point(finish);
        if !apart(from, to) {
            return None;
        }
        // Parallel tangents never meet, and a corner that would join one of its shoulders is
        // none: both leave the chord.
        let pointed = (corner == TextCorner::Pointed && !determinant.contains_zero())
            .then(|| a.add(v.scale(d.sub(a).cross(w).div(determinant))).mid())
            .filter(|c| {
                let c = TextHullPoint::point(*c);
                apart(from, c) && apart(c, to)
            });
        let corner_point = pointed.unwrap_or(finish);
        if ![start, corner_point, finish]
            .iter()
            .all(|p| p.x.is_finite() && p.y.is_finite())
        {
            return None;
        }
        // All points of the original stretch lie in its Bezier control box.
        // Both replacement segments lie in the convex hull of their three
        // vertices. If the union box's diagonal <= tolerance, any point of
        // either set is within tolerance of every point of the other set.
        // This proves the Hausdorff bound in BOTH directions, and includes
        // interval subdivision error and rounding of the emitted vertices.
        let hull = text_hull_box([a, b, c, d]);
        let vertices = text_hull_box([
            TextHullPoint::point(start),
            TextHullPoint::point(corner_point),
            TextHullPoint::point(finish),
            TextHullPoint::point(finish),
        ]);
        let x = hull.0.hull(vertices.0);
        let y = hull.1.hull(vertices.1);
        let diagonal2 = I::point(x.hi)
            .sub(I::point(x.lo))
            .square()
            .add(I::point(y.hi).sub(I::point(y.lo)).square());
        if !diagonal2.is_finite() || diagonal2.hi > I::point(tolerance).square().lo {
            return None;
        }
        // Match hook cleanup's contour-clearance rule: no other contour's
        // control hull may meet the box enclosing the old and new stretch.
        for segment in others.iter().flatten() {
            let controls = match segment {
                Seg2::Line { a, b } => vec![*a, *b],
                Seg2::Cubic { p0, p1, p2, p3 } => vec![*p0, *p1, *p2, *p3],
                Seg2::Conic { a, apex, b, w } if *w > 0.0 => vec![*a, *apex, *b],
                _ => return None,
            };
            if !controls.iter().all(|p| p.x.is_finite() && p.y.is_finite()) {
                return None;
            }
            let min_x = controls.iter().fold(f64::INFINITY, |v, p| v.min(p.x));
            let max_x = controls.iter().fold(f64::NEG_INFINITY, |v, p| v.max(p.x));
            let min_y = controls.iter().fold(f64::INFINITY, |v, p| v.min(p.y));
            let max_y = controls.iter().fold(f64::NEG_INFINITY, |v, p| v.max(p.y));
            if !(max_x < x.lo || min_x > x.hi || max_y < y.lo || min_y > y.hi) {
                return None;
            }
        }
        if lo > cursor {
            out.push(text_retained_cubic(
                text_hull_restrict(original, cursor, lo),
                end,
                start,
                tolerance,
            )?);
        }
        out.push(Seg2::Line {
            a: start,
            b: corner_point,
        });
        if pointed.is_some() {
            out.push(Seg2::Line {
                a: corner_point,
                b: finish,
            });
        }
        cursor = hi;
        end = finish;
    }
    if cursor < 1.0 {
        let [_, _, _, p3] = points;
        out.push(text_retained_cubic(
            text_hull_restrict(original, cursor, 1.0),
            end,
            p3,
            tolerance,
        )?);
    }
    Some(out)
}

/// An oriented planar boundary curve, independent of a kernel's topology.
pub enum BoundaryCurve {
    /// A straight edge, in traversal order.
    Line(cad_values::Vec3, cad_values::Vec3),
    /// A circular edge with its analytic frame and oriented angular interval.
    Circle {
        /// The circle's centre.
        centre: cad_values::Vec3,
        /// Unit vector at angle 0 in the circle's plane.
        x: cad_values::Vec3,
        /// Unit vector a quarter turn on from `x` in the circle's plane.
        y: cad_values::Vec3,
        /// The circle's radius.
        radius: f64,
        /// Start and end angle, in traversal order.
        interval: [f64; 2],
    },
}

/// Exact enclosed area and probes just inside a planar loop and above its plane.
/// Circular sectors contribute their analytic area, rather than a chord polygon's.
pub fn boundary_area_and_probes(
    curves: &[BoundaryCurve],
    plane: &cad_values::Plane,
    eps: f64,
) -> (f64, Vec<cad_values::Vec3>) {
    use cad_values::Vec3;
    let mut area = 0.0;
    let mut mids = Vec::new();
    for curve in curves {
        let (a, b, mid, tangent, sector) = match curve {
            BoundaryCurve::Line(a, b) => (*a, *b, (*a + *b) * 0.5, *b - *a, 0.0),
            BoundaryCurve::Circle {
                centre,
                x,
                y,
                radius,
                interval: [start, end],
            } => {
                let point = |t| *centre + (*x * det::cos(t) + *y * det::sin(t)) * *radius;
                let t = (start + end) * 0.5;
                let sweep = end - start;
                (
                    point(*start),
                    point(*end),
                    point(t),
                    (*y * det::cos(t) - *x * det::sin(t)) * sweep,
                    radius * radius * (sweep - det::sin(sweep)) * x.cross(*y).dot(plane.normal()),
                )
            }
        };
        area += plane.to_local(a).cross(plane.to_local(b)) + sector;
        mids.push((mid, tangent));
    }
    let sign = if area < 0.0 { -1.0 } else { 1.0 };
    let probes = mids
        .into_iter()
        .filter_map(|(mid, tangent)| {
            let inward: Vec3 = plane.normal().cross(tangent.normalized()?) * sign;
            Some(mid + inward * eps + plane.normal() * eps)
        })
        .take(3)
        .collect();
    (area.abs() * 0.5, probes)
}

#[cfg(test)]
#[path = "profile_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
