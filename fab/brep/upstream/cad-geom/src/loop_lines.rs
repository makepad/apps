//! The straight runs of a closed loop and the corners where two of them meet, a loop that is one
//! whole circle, where two parallel lines face each other, and the stretches straight edges share:
//! the plain 2D maths a flat pattern's own lines and points are named and measured by (a drawing
//! dimension on a flat pattern view, SolidCraft #19754).
//!
//! | Function | What it gives |
//! |---|---|
//! | [`straight_runs`] | a loop's straight runs (its lines, collinear ones joined), each with the way away from the material, and its corners |
//! | [`loop_circle`] | a loop's circle when the loop is one whole circle |
//! | [`same_way`] | whether two unit directions point the same way |
//! | [`parallel`] | whether two lines run the same way or opposite ways |
//! | [`foot`] | the foot of a point on a line |
//! | [`facing`] | a point on one of two parallel lines where they overlap, and its foot on the other |
//! | [`circle_marks`] | a whole circle's start, middle and end |
//! | [`band_beside`] | the rectangle between a stretch of a line and the same stretch moved to one side |
//! | [`shared_sides`] | the stretches of one set of straight edges that another shares across a direction |
//! | [`join_stretches`] | stretches on one line that overlap or meet, made one |

use cad_values::{Loop2, Region2, Seg2, Vec2};

use crate::profile::{Loop2Geom, Seg2Geom};
use crate::vec_geom::Vec2Geom;

/// The cosine two unit directions are above when they point the same way: one within about
/// 4.5e-5 rad of the other.
pub const SAME_WAY: f64 = 1.0 - 1e-9;

/// How far apart, in its units, the end of one piece of a loop and the start of the next may be and
/// still be one point: a loop's pieces meet exactly, so this only absorbs rounding.
pub const MEET: f64 = 1e-6;

/// A straight run of a loop: from `a` to `b` in the loop's own order, its consecutive lines along
/// one line joined into one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StraightRun {
    /// Where the run starts.
    pub a: Vec2,
    /// Where the run ends.
    pub b: Vec2,
    /// Its unit normal, pointing away from the material.
    pub away: Vec2,
}

/// Where two straight runs of a loop meet at an angle: the point, and each run's `away` normal, the
/// run into the point first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoopCorner {
    /// The point the two runs meet at.
    pub at: Vec2,
    /// Each run's normal away from the material, the run into the point first.
    pub away: [Vec2; 2],
}

/// The straight runs of `lp` and the corners where two of them meet, in the loop's order. The
/// material is inside the loop when `material_inside` (a region's outer loop), else outside it (a
/// hole). A run's lines are joined while each starts where the last ended (within [`MEET`]) and runs
/// the same way ([`SAME_WAY`]), across the loop's start too; a curved piece (an arc, a Bézier)
/// parts two runs, and has no corner with either. A line shorter than [`EPS`](crate::vec_geom::EPS) is left out.
#[must_use]
pub fn straight_runs(lp: &Loop2, material_inside: bool) -> (Vec<StraightRun>, Vec<LoopCorner>) {
    // The material is on the left of the way the loop runs when the loop runs anticlockwise round
    // it: an anticlockwise outer loop, or a clockwise hole.
    let material_left = lp.is_ccw() == material_inside;
    let away = |dir: Vec2| {
        if material_left {
            -dir.perp()
        } else {
            dir.perp()
        }
    };
    // Each piece in order: a straight run (its ends and way) or a curve (None).
    let mut pieces: Vec<Option<(Vec2, Vec2, Vec2)>> = Vec::new();
    for seg in &lp.segs {
        let Seg2::Line { a, b } = *seg else {
            pieces.push(None);
            continue;
        };
        let Some(dir) = (b - a).normalized() else {
            continue;
        };
        match pieces.last_mut() {
            Some(Some((_, end, way))) if end.dist(a) <= MEET && way.dot(dir) > SAME_WAY => *end = b,
            _ => pieces.push(Some((a, b, dir))),
        }
    }
    // The last run goes on into the first across the loop's start.
    if pieces.len() > 1
        && let (Some(Some((first_a, _, first_way))), Some(Some((last_a, last_b, last_way)))) =
            (pieces.first().copied(), pieces.last().copied())
        && last_b.dist(first_a) <= MEET
        && last_way.dot(first_way) > SAME_WAY
    {
        pieces.pop();
        if let Some(Some((a, _, _))) = pieces.first_mut() {
            *a = last_a;
        }
    }
    let runs: Vec<StraightRun> = pieces
        .iter()
        .flatten()
        .map(|&(a, b, way)| StraightRun {
            a,
            b,
            away: away(way),
        })
        .collect();
    let mut corners = Vec::new();
    let n = pieces.len();
    if n > 1 {
        for i in 0..n {
            let (Some(Some((_, end, into))), Some(Some((start, _, out)))) =
                (pieces.get(i), pieces.get((i + 1) % n))
            else {
                continue;
            };
            if end.dist(*start) <= MEET && into.dot(*out) <= SAME_WAY {
                corners.push(LoopCorner {
                    at: *start,
                    away: [away(*into), away(*out)],
                });
            }
        }
    }
    (runs, corners)
}

/// The centre and radius of the one circle `lp` is, when it is a whole circle: arcs of one centre
/// and radius (within 1e-9), all turning one way, a whole turn in all (within 1e-9 rad).
#[must_use]
pub fn loop_circle(lp: &Loop2) -> Option<(Vec2, f64)> {
    let Some(Seg2::Arc {
        center,
        radius,
        sweep,
        ..
    }) = lp.segs.first()
    else {
        return None;
    };
    let total: f64 = lp
        .segs
        .iter()
        .filter_map(|s| {
            if let Seg2::Arc { sweep, .. } = s {
                Some(*sweep)
            } else {
                None
            }
        })
        .sum();
    let circular = lp.segs.iter().all(
        |s| matches!(s, Seg2::Arc { center: c, radius: r, sweep: a, .. } if c.dist(*center) < 1e-9 && (*r - *radius).abs() < 1e-9 && a.signum() == sweep.signum()),
    );
    (circular && (total.abs() - std::f64::consts::TAU).abs() < 1e-9).then_some((*center, *radius))
}

/// Whether unit directions `a` and `b` point the same way ([`SAME_WAY`]).
#[must_use]
pub fn same_way(a: Vec2, b: Vec2) -> bool {
    a.dot(b) > SAME_WAY
}

/// Whether the line from `a[0]` to `a[1]` and the one from `b[0]` to `b[1]` run the same way or
/// opposite ways ([`SAME_WAY`]); false when either has no length ([`EPS`](crate::vec_geom::EPS)).
#[must_use]
pub fn parallel(a: [Vec2; 2], b: [Vec2; 2]) -> bool {
    match ((a[1] - a[0]).normalized(), (b[1] - b[0]).normalized()) {
        (Some(da), Some(db)) => da.dot(db).abs() > SAME_WAY,
        _ => false,
    }
}

/// The foot of `p` on the line through `line[0]` and `line[1]`: the point of the line nearest `p`.
/// `None` when the line has no length ([`EPS`](crate::vec_geom::EPS)).
#[must_use]
pub fn foot(p: Vec2, line: [Vec2; 2]) -> Option<Vec2> {
    let along = (line[1] - line[0]).normalized()?;
    Some(line[0] + along * (p - line[0]).dot(along))
}

/// Where parallel lines `a` and `b` face each other: a point on `a`, in the middle of the stretch of
/// `a` that `b` overlaps (`b`'s ends taken square onto `a`), else `a`'s end nearer that of `b`'s; and
/// its foot on `b`'s line. `None` unless both have length and they are [`parallel`].
#[must_use]
pub fn facing(a: [Vec2; 2], b: [Vec2; 2]) -> Option<[Vec2; 2]> {
    if !parallel(a, b) {
        return None;
    }
    let along = (a[1] - a[0]).normalized()?;
    let length = (a[1] - a[0]).dot(along);
    let [t0, t1] = [(b[0] - a[0]).dot(along), (b[1] - a[0]).dot(along)];
    let (low, high) = (t0.min(t1).max(0.0), t0.max(t1).min(length));
    let t = if low <= high {
        f64::midpoint(low, high)
    } else if t0.max(t1) < 0.0 {
        0.0
    } else {
        length
    };
    let on_a = a[0] + along * t;
    Some([on_a, foot(on_a, b)?])
}

/// A whole circle's start, middle and end, as an arc from angle 0 round once anticlockwise has
/// them: the point on its +x side, the one on its −x side, and the first again.
#[must_use]
pub fn circle_marks(center: Vec2, radius: f64) -> [Vec2; 3] {
    let arc = Seg2::Arc {
        center,
        radius,
        start: 0.0,
        sweep: std::f64::consts::TAU,
    };
    [arc.start(), arc.mid(), arc.end()]
}

/// The rectangle between the stretch `along` (from, to) of the line that starts at `start` and runs
/// the unit direction `way`, and the same stretch moved by `aside`: its outer loop anticlockwise.
#[must_use]
pub fn band_beside(start: Vec2, way: Vec2, along: (f64, f64), aside: Vec2) -> Region2 {
    let (from, to) = (start + way * along.0, start + way * along.1);
    Region2 {
        outer: Loop2::polygon(&[from, to, to + aside, from + aside]).ccw(),
        holes: Vec::new(),
    }
}

/// The stretches of the edges `mine` that the edges `others` share, of those of `mine` that run
/// across the unit direction `e` (the cosine between them under `square`), each as its two ends.
/// Two edges share what of them lies on one line, within `on_line`, when that is longer than
/// `on_line`.
#[must_use]
pub fn shared_sides(
    mine: &[(Vec2, Vec2)],
    others: &[(Vec2, Vec2)],
    e: Vec2,
    on_line: f64,
    square: f64,
) -> Vec<[Vec2; 2]> {
    let mut out = Vec::new();
    for &(p, q) in mine {
        let Some(d) = (q - p).normalized() else {
            continue;
        };
        if d.dot(e).abs() >= square {
            continue;
        }
        for &(u, v) in others {
            if d.cross(u - p).abs() > on_line || d.cross(v - p).abs() > on_line {
                continue;
            }
            let (s, t) = ((u - p).dot(d), (v - p).dot(d));
            let (from, to) = (s.min(t).max(0.0), s.max(t).min(p.dist(q)));
            if to - from > on_line {
                out.push([p + d * from, p + d * to]);
            }
        }
    }
    out
}

/// `stretches` with those that lie on one line (within `on_line`) and overlap or meet end to end
/// made one.
#[must_use]
pub fn join_stretches(mut stretches: Vec<[Vec2; 2]>, on_line: f64) -> Vec<[Vec2; 2]> {
    let join = |[p, q]: [Vec2; 2], [u, v]: [Vec2; 2]| -> Option<[Vec2; 2]> {
        let d = (q - p).normalized()?;
        if d.cross(u - p).abs() > on_line || d.cross(v - p).abs() > on_line {
            return None;
        }
        let (len, s, t) = (p.dist(q), (u - p).dot(d), (v - p).dot(d));
        if s.max(t) < -on_line || s.min(t) > len + on_line {
            return None;
        }
        Some([p + d * s.min(t).min(0.0), p + d * s.max(t).max(len)])
    };
    let mut out = Vec::new();
    while let Some(mut stretch) = stretches.pop() {
        loop {
            let before = stretches.len();
            stretches.retain(|&other| match join(stretch, other) {
                Some(longer) => {
                    stretch = longer;
                    false
                }
                None => true,
            });
            if stretches.len() == before {
                break;
            }
        }
        out.push(stretch);
    }
    out
}

#[cfg(test)]
#[path = "loop_lines_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
