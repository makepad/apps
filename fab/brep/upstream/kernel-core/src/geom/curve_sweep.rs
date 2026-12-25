//! A curve in space swept along one direction, as the sheet a face is split along (not
//! upstream): the direction to sweep it along (by default the mean normal of the faces at the
//! curve), and each piece of the curve as the exact surface its sweep is: a line a plane strip,
//! an arc about an axis along the sweep a cylinder strip, any other piece (an arc about another
//! axis in rational quadratic pieces of a quarter turn at most) its rational Bézier translated
//! along the sweep, a spline of degree one across it.
//!
//! Every surface here has its normal on the curve's left as the sweep sees it: the sweep
//! direction crossed with the curve's direction of travel. The caller turns them into record
//! surfaces and splits the faces with them.

use crate::geom::vector3d::{Point3, Vec3};
use crate::math::det;
use crate::math::HALF_PI;

/// The sine of the smallest angle the sweep direction may make with a face's tangent plane at
/// the curve for the sweep to cut the face across (1°). At any angle above zero the swept sheet
/// does cross the face, but where the crossing lies is ill-conditioned: an error `e` in the
/// curve or the face, square to the face, moves the crossing by `e / sin(angle)` along the face.
/// The cutoff bounds that growth at `1 / sin 1° ≈ 57`; a shallower sweep at every sample of the
/// curve, down to exactly along the face where the sheet only touches it, is treated as running
/// along the face.
pub const ALONG_FACE: f64 = 0.017_452_406_437_283_512;

/// Why no sweep direction is found for a curve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SweepRefusal {
    /// No sample of the curve has a foot on any face, and no direction is given.
    NoFace,
    /// The given direction is zero or not finite, or the face normals at the curve cancel out.
    NoDirection,
    /// The direction lies in the face's tangent plane, or within [`ALONG_FACE`] of it, at every
    /// sample of the curve: the sheet would touch the face, or cross it where the crossing moves
    /// more than 57 times any error, for the curve's whole length.
    AlongFace,
}

/// A sample of a curve and the points of the faces nearest it, each with the face's unit normal
/// there (any length is unitized).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    /// The point of the curve.
    pub at: Point3,
    /// Each face's nearest point and its normal there.
    pub feet: Vec<(Point3, Vec3)>,
}

/// The unit direction to sweep a curve along: `given` (unitized) or, with none, the mean of the
/// face normals at the curve's samples, each at the foot on the face nearest the sample. Refused
/// when no sample has a foot and no direction is given, when there is no direction (`given` zero or not finite, the normals
/// cancel out), or when the direction lies in the face's tangent plane, within [`ALONG_FACE`], at
/// every sample: the swept sheet would touch the face, or cross it so shallowly that where it
/// crosses is not reliable (see [`ALONG_FACE`]).
pub fn sweep_direction(samples: &[Sample], given: Option<Vec3>) -> Result<Vec3, SweepRefusal> {
    let normals: Vec<Vec3> = samples
        .iter()
        .filter_map(|s| {
            s.feet
                .iter()
                .filter(|(p, n)| {
                    p.x.is_finite() && p.y.is_finite() && p.z.is_finite() && n.length().is_finite()
                })
                .min_by(|a, b| s.at.distance(a.0).total_cmp(&s.at.distance(b.0)))
                .and_then(|(_, n)| n.unitize().ok())
        })
        .collect();
    let finite = |v: Vec3| v.x.is_finite() && v.y.is_finite() && v.z.is_finite();
    if normals.is_empty() {
        // No face under the curve to measure against: a given direction stands as it is.
        return match given {
            Some(d) if finite(d) => d.unitize().map_err(|_| SweepRefusal::NoDirection),
            Some(_) => Err(SweepRefusal::NoDirection),
            None => Err(SweepRefusal::NoFace),
        };
    }
    let dir = match given {
        Some(d) if finite(d) => d.unitize().map_err(|_| SweepRefusal::NoDirection)?,
        Some(_) => return Err(SweepRefusal::NoDirection),
        None => normals
            .iter()
            .fold(Vec3::ZERO, |sum, n| sum + *n)
            .unitize()
            .map_err(|_| SweepRefusal::NoDirection)?,
    };
    if normals.iter().all(|n| dir.dot(*n).abs() < ALONG_FACE) {
        return Err(SweepRefusal::AlongFace);
    }
    Ok(dir)
}

/// How a curve lies to the faces it splits at one of its points: how far it is from them there,
/// and how far the line through it along the sweep runs to each place it meets them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Crossing {
    /// The distance from the point to the nearest point of the faces.
    pub off: f64,
    /// The cosine of the angle between the sweep and the face's normal there, whatever its sign.
    pub slant: f64,
    /// The distances to the faces ahead, along the sweep.
    pub ahead: Vec<f64>,
    /// The distances to the faces behind, against the sweep.
    pub behind: Vec<f64>,
}

/// The heights along the sweep, below and above the curve, that a sheet swept from a curve lying
/// on the faces may span to meet them along the curve alone: half way to the next place the sweep
/// meets them at any of `samples`, infinite on a side where it meets them nowhere else. `lies` is
/// how far from the faces a curve on them may be. `None` where the whole sweep is to be taken:
/// it meets the faces nowhere else, the curve is off them, the sweep runs along them within
/// [`ALONG_FACE`] at some sample, or the next place is too near the curve to be told from it.
#[must_use]
pub fn span_on_faces(samples: &[Crossing], lies: f64) -> Option<[f64; 2]> {
    let (mut behind, mut ahead, mut own) = (f64::INFINITY, f64::INFINITY, 0.0_f64);
    for s in samples {
        let on = s.off <= lies && s.slant >= ALONG_FACE;
        if !on {
            return None;
        }
        // The sweep's meeting with the face the curve is on: `off` away square to the face, so
        // `off / slant` along the sweep, twice that for the face's bend in between.
        let here = 2.0 * (s.off + 1e-3 * lies) / s.slant;
        own = own.max(here);
        let next = |hits: &[f64]| {
            hits.iter()
                .copied()
                .filter(|d| *d > here)
                .fold(f64::INFINITY, f64::min)
        };
        behind = behind.min(next(&s.behind));
        ahead = ahead.min(next(&s.ahead));
    }
    let nearest = 0.5 * behind.min(ahead);
    (nearest.is_finite() && nearest > 2.0 * own).then_some([-0.5 * behind, 0.5 * ahead])
}

/// The cosine of the angle between the sweep along `dir` and a face with the unit normal
/// `normal`, whatever its sign ([`Crossing::slant`]).
#[must_use]
pub fn slant(normal: Vec3, dir: Vec3) -> f64 {
    normal.dot(dir).abs()
}

/// The heights `span` along the sweep `dir`, told along the axis of a cylinder whose reference
/// directions are `x` and `y`: the axis runs with the sweep or against it.
#[must_use]
pub fn span_on_axis(x: Vec3, y: Vec3, dir: Vec3, span: [f64; 2]) -> [f64; 2] {
    let [low, high] = span;
    if x.cross(y).dot(dir) >= 0.0 {
        [low, high]
    } else {
        [-high, -low]
    }
}

/// Whether `p` is below or above the sheet of the curve through `points` that spans the heights
/// `span` along the unit sweep direction `dir`: its height over the point of the curve nearest it
/// as seen along the sweep. `false` for a curve with no points.
#[must_use]
pub fn past_span(points: &[Vec3], dir: Vec3, span: [f64; 2], p: Vec3) -> bool {
    let [low, high] = span;
    let seen = |q: &Vec3| {
        let d = p - *q;
        let h = d.dot(dir);
        ((d - dir * h).length(), h)
    };
    points
        .iter()
        .map(seen)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .is_some_and(|(_, h)| h < low || h > high)
}

/// A line swept along a direction: the plane through `origin` (the line's start) spanned by `u`,
/// the unit sweep direction, and `v`, square to it, the line's direction with its part along `u`
/// taken out: the line runs `length` along `v` (and on along `u`, which the strip, unbounded
/// along `u`, holds). Its normal `u × v` is the line's left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strip {
    /// The line's start.
    pub origin: Point3,
    /// The unit sweep direction.
    pub u: Vec3,
    /// The line's unit direction.
    pub v: Vec3,
    /// The line's length.
    pub length: f64,
}

/// The line from `a` to `b` swept along the unit `dir`. `None` for a line of no length, one that
/// runs along `dir` (its sweep has no area), or numbers that are not finite.
#[must_use]
pub fn line_strip(a: Point3, b: Point3, dir: Vec3) -> Option<Strip> {
    let (whole, t) = (b - a).length_and_unit()?;
    if !(whole.is_finite() && a.x.is_finite() && a.y.is_finite() && a.z.is_finite())
        || t.cross(dir).length() <= 1e-9
    {
        return None;
    }
    // Square to the sweep: SMLib's plane holds square axes only.
    let (_, v) = (t - dir * t.dot(dir)).length_and_unit()?;
    let length = (b - a).dot(v);
    (length > 0.0 && length.is_finite()).then_some(Strip {
        origin: a,
        u: dir,
        v,
        length,
    })
}

/// An arc about an axis along the sweep, swept: the cylinder about the frame's origin (the arc's
/// centre), its axis `x × y`, of `radius`, over the angles `angles` from `x` toward `y` (the arc
/// from its start at angle 0). `left_inside` when the curve's left, as the sweep sees it, is
/// inside the cylinder (against its outward normal).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArcStrip {
    /// The arc's centre.
    pub origin: Point3,
    /// Unit, from the centre to the arc's start.
    pub x: Vec3,
    /// Unit, the axis crossed with `x`.
    pub y: Vec3,
    /// The arc's radius.
    pub radius: f64,
    /// The arc's angles, low then high.
    pub angles: [f64; 2],
    /// The curve's left is inside the cylinder.
    pub left_inside: bool,
}

/// The arc from `start` about `center`, turning `angle` (right hand) about `axis`, swept along
/// the unit `dir`, when its axis runs exactly along `dir` (their cross product is zero): a
/// cylinder strip. `None` for an axis at any angle to `dir`, however small, an arc of no radius,
/// no turn or more than a turn; the caller then sweeps the arc's rational pieces along `dir`
/// ([`arc_beziers`], [`extruded_rows`]), which is exact at any angle. A cylinder about an axis
/// off `dir` by an angle `a` would drift `t · sin a` from the sheet at sweep distance `t`, so only
/// the exactly parallel axis gets one.
#[must_use]
pub fn arc_strip(
    start: Point3,
    center: Point3,
    axis: Vec3,
    angle: f64,
    dir: Vec3,
) -> Option<ArcStrip> {
    let k = axis.unitize().ok()?;
    let (radius, x) = (start - center).length_and_unit()?;
    if !(radius.is_finite()
        && angle.is_finite()
        && angle != 0.0
        && angle.abs() <= crate::math::TWO_PI + 1e-12)
    {
        return None;
    }
    // Exactly parallel only: a cylinder about a near-parallel axis is not the swept sheet.
    if k.cross(dir) != Vec3::ZERO {
        return None;
    }
    let y = k.cross(x);
    // The direction of travel is (k × x) turned on by the angle's sign; the left, `dir × travel`,
    // is `-x · (dir · k) · sign(angle)`: inside where that is positive.
    let left_inside = dir.dot(k) * angle.signum() > 0.0;
    let angles = if angle > 0.0 {
        [0.0, angle]
    } else {
        [angle, 0.0]
    };
    Some(ArcStrip {
        origin: center,
        x,
        y,
        radius,
        angles,
        left_inside,
    })
}

/// The arc from `start` about `center`, turning `angle` (right hand) about `axis`, as rational
/// quadratic Bézier pieces of a quarter turn at most, each its homogeneous control points
/// `[x·w, y·w, z·w, w]`: the ends on the arc with weight one, the middle point where the end
/// tangents meet with weight `cos(half the piece's turn)`. `None` for no radius, no turn, more
/// than a turn, an axis of no length or numbers that are not finite.
#[must_use]
pub fn arc_beziers(
    start: Point3,
    center: Point3,
    axis: Vec3,
    angle: f64,
) -> Option<Vec<[[f64; 4]; 3]>> {
    let k = axis.unitize().ok()?;
    let (radius, x) = (start - center).length_and_unit()?;
    if !(radius.is_finite()
        && angle.is_finite()
        && angle != 0.0
        && angle.abs() <= crate::math::TWO_PI + 1e-12)
    {
        return None;
    }
    // The arc's own frame: x to the start, y a quarter turn on about k.
    let y = k.cross(x);
    let at = |t: f64, r: f64| center + (x * det::cos(t) + y * det::sin(t)) * r;
    let pieces = (angle.abs() / HALF_PI - 1e-9).ceil().max(1.0);
    let h = angle / (2.0 * pieces);
    let w = det::cos(h);
    let weighted = |p: Point3, w: f64| [p.x * w, p.y * w, p.z * w, w];
    let mut out = Vec::new();
    let mut t0 = 0.0;
    while out.len() < pieces as usize {
        out.push([
            weighted(at(t0, radius), 1.0),
            weighted(at(t0 + h, radius / w), w),
            weighted(at(t0 + 2.0 * h, radius), 1.0),
        ]);
        t0 += 2.0 * h;
    }
    Some(out)
}

/// The rational Bézier over the homogeneous control points `ctrl` (`[x·w, y·w, z·w, w]`, weights
/// positive) translated along the unit `dir` across the box `box_min`..`box_max`: the control
/// rows of the surface of degree one across the sweep, the curve moved to the lowest and to the
/// highest height along `dir` at which some control point passes a corner of the box, so the
/// sheet passes the box every way. `None` for fewer than two control points, a weight that is
/// not positive, numbers that are not finite, or a curve that is a straight line along `dir`
/// (its sweep has no area).
#[must_use]
pub fn extruded_rows(
    ctrl: &[[f64; 4]],
    dir: Vec3,
    box_min: Point3,
    box_max: Point3,
) -> Option<[Vec<[f64; 4]>; 2]> {
    let all = [f64::NEG_INFINITY, f64::INFINITY];
    extruded_rows_within(ctrl, dir, box_min, box_max, all)
}

/// [`extruded_rows`] no lower and no higher than the two heights `span` from the curve along the
/// sweep, where the box reaches further. `None` too for a span that leaves no height.
#[must_use]
pub fn extruded_rows_within(
    ctrl: &[[f64; 4]],
    dir: Vec3,
    box_min: Point3,
    box_max: Point3,
    span: [f64; 2],
) -> Option<[Vec<[f64; 4]>; 2]> {
    if ctrl.len() < 2
        || ctrl
            .iter()
            .any(|q| q.iter().any(|x| !x.is_finite()) || q[3] <= 0.0)
    {
        return None;
    }
    let points: Vec<Point3> = ctrl
        .iter()
        .map(|q| Vec3::new(q[0] / q[3], q[1] / q[3], q[2] / q[3]))
        .collect();
    let first = *points.first()?;
    let size = points.iter().fold(0.0_f64, |m, p| m.max(p.distance(first)));
    if points
        .iter()
        .all(|p| (*p - first).cross(dir).length() <= 1e-9 * (1.0 + size))
    {
        return None;
    }
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for k in 0..8_u8 {
        let pick = |bit: u8, a: f64, b: f64| if k & bit == 0 { a } else { b };
        let corner = Vec3::new(
            pick(1, box_min.x, box_max.x),
            pick(2, box_min.y, box_max.y),
            pick(4, box_min.z, box_max.z),
        );
        for p in &points {
            let h = (corner - *p).dot(dir);
            (lo, hi) = (lo.min(h), hi.max(h));
        }
    }
    let [low, high] = span;
    (lo, hi) = (lo.max(low), hi.min(high));
    if !(lo.is_finite() && hi.is_finite() && lo < hi) {
        return None;
    }
    let row = |h: f64| -> Vec<[f64; 4]> {
        ctrl.iter()
            .zip(&points)
            .map(|(q, p)| {
                let m = *p + dir * h;
                [m.x * q[3], m.y * q[3], m.z * q[3], q[3]]
            })
            .collect()
    };
    Some([row(lo), row(hi)])
}

/// How far an open curve's end at `from` must run on in a straight line to pass the box
/// `box_min`..`box_max` from wherever it starts: the box's diagonal and the distance from `from`
/// to its centre.
#[must_use]
pub fn reach_past(box_min: Point3, box_max: Point3, from: Point3) -> f64 {
    (box_max - box_min).length() + from.distance((box_min + box_max) * 0.5)
}

/// The point `far` on from `at` along the unit direction `along` (backward for a negative
/// `far`): where an open curve's end, continued along its tangent, has passed the box.
#[must_use]
pub fn run_on(at: Point3, along: Vec3, far: f64) -> Option<Point3> {
    let t = along.unitize().ok()?;
    let p = at + t * far;
    (p.x.is_finite() && p.y.is_finite() && p.z.is_finite()).then_some(p)
}

/// The point on from `at` along the direction `along` (backward for a negative `far`) that has
/// run `far` square to the sweep `dir`: where an open curve's end, continued along its tangent,
/// has passed the box in the swept sheet (which holds only the run across the sweep). A tangent
/// square to the sweep runs on `far` itself; a steeper one runs on `far / sin(angle to dir)`.
/// `None` for a tangent along `dir` (the sine within 1e-9), a zero vector or numbers that are not
/// finite.
#[must_use]
pub fn run_on_across(at: Point3, along: Vec3, dir: Vec3, far: f64) -> Option<Point3> {
    let t = along.unitize().ok()?;
    let across = t.cross(dir.unitize().ok()?).length();
    if across.is_nan() || across <= 1e-9 {
        return None;
    }
    run_on(at, t, far / across)
}

/// Whether a curve from `start` to `end` closes on itself: its ends within a billionth of its
/// size from the origin, as a sketch chain's.
#[must_use]
pub fn closes(start: Point3, end: Point3) -> bool {
    start.distance(end) <= 1e-9 * (1.0 + start.length())
}

/// How a closed polyline `points` turns about the unit `dir`: its area as seen along `dir`,
/// positive counter-clockwise (right hand about `dir`), where the left of the curve as the sweep
/// sees it is inside.
#[must_use]
pub fn turn_about(points: &[Point3], dir: Vec3) -> f64 {
    let Some(first) = points.first() else {
        return 0.0;
    };
    points
        .windows(2)
        .map(|w| match w {
            [a, b] => (*a - *first).cross(*b - *first).dot(dir),
            _ => 0.0,
        })
        .sum::<f64>()
        * 0.5
}

/// Most points of a closed polyline [`loop_turn`] checks for crossings (pairs of its edges).
const MAX_LOOP_POINTS: usize = 8192;

/// An edge of [`loop_turn`]'s view along the sweep: its two ends and its length.
type Edge = ([f64; 2], [f64; 2], f64);

/// Which way a closed polyline `points` (its last point on its first) turns about the unit `dir`,
/// as seen along `dir`: `Some(true)` counter-clockwise (the left of the curve as the sweep sees
/// it is inside), `Some(false)` clockwise. `None` where that cannot be told: the view crosses
/// itself (its lobes turn opposite ways, so no one side is inside for all of them), it encloses
/// no area (within a billionth of its size squared), it has more than [`MAX_LOOP_POINTS`]
/// points, or its numbers are not finite.
#[must_use]
pub fn loop_turn(points: &[Point3], dir: Vec3) -> Option<bool> {
    let k = dir.unitize().ok()?;
    if points.len() < 4 || points.len() > MAX_LOOP_POINTS {
        return None;
    }
    // Two axes square to the sweep: the view along it.
    let pick = if k.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
    let (_, u) = (pick - k * pick.dot(k)).length_and_unit()?;
    let v = k.cross(u);
    let first = *points.first()?;
    let flat: Vec<[f64; 2]> = points
        .iter()
        .map(|p| [(*p - first).dot(u), (*p - first).dot(v)])
        .collect();
    if flat.iter().flatten().any(|x| !x.is_finite()) {
        return None;
    }
    let size = flat
        .iter()
        .fold(0.0_f64, |m, [x, y]| m.max(x.abs()).max(y.abs()));
    let area = turn_about(points, k);
    if !(area.is_finite() && area.abs() > 1e-9 * size * size) {
        return None;
    }
    // A crossing: two edges that are not neighbours, each with the other's ends strictly on its
    // two sides, or one with an end on the other (within a billionth of the size): where the
    // view passes through a vertex of itself. Neighbours share an end and the first edge meets
    // the last, so those pairs are skipped; a point repeated within a billionth of the size is
    // taken once, so the edge of no length it would make does not make its neighbours' shared
    // end a touch.
    let eps = 1e-9 * size * size;
    let tol = 1e-9 * size;
    let side = |a: [f64; 2], b: [f64; 2], p: [f64; 2]| {
        (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
    };
    let apart = |s: f64, t: f64| (s > eps && t < -eps) || (s < -eps && t > eps);
    // `p` within `tol` of the edge from `a` to `b` of length `l`: of its line, and between its
    // ends.
    let on = |(a, b, l): Edge, p: [f64; 2]| {
        let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
        let t = (p[0] - a[0]) * ex + (p[1] - a[1]) * ey;
        side(a, b, p).abs() <= tol * l && t >= -tol * l && t <= l * l + tol * l
    };
    let mut kept: Vec<[f64; 2]> = Vec::new();
    let near = |p: [f64; 2], q: [f64; 2]| {
        let (dx, dy) = (p[0] - q[0], p[1] - q[1]);
        dx * dx + dy * dy <= tol * tol
    };
    for p in &flat {
        match kept.last() {
            Some(q) if near(*p, *q) => {}
            _ => kept.push(*p),
        }
    }
    // Each edge with its length, found once rather than for every pair.
    let edges: Vec<Edge> = kept
        .windows(2)
        .filter_map(|w| match w {
            [a, b] => {
                let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
                Some((*a, *b, (ex * ex + ey * ey).sqrt()))
            }
            _ => None,
        })
        .collect();
    let last = edges.len().saturating_sub(1);
    for (i, &e @ (a, b, _)) in edges.iter().enumerate() {
        for (j, &f @ (c, d, _)) in edges.iter().enumerate().skip(i + 2) {
            if i == 0 && j == last {
                continue;
            }
            let through =
                apart(side(a, b, c), side(a, b, d)) && apart(side(c, d, a), side(c, d, b));
            let touch = on(e, c) || on(e, d) || on(f, a) || on(f, b);
            if through || touch {
                return None;
            }
        }
    }
    Some(area > 0.0)
}

#[cfg(test)]
#[path = "curve_sweep_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
