//! Where the moved segments of a planar profile loop meet again at a corner (#32786): an arc
//! meeting a line, or two arcs of different circles, no longer meet at their old ends once each is
//! moved square to itself, so the corner goes to where their moved carriers cross, nearest the
//! old corner, and each arc is cut there.

use cad_values::{Seg2, Vec2};

use crate::det::DetMath;
use crate::prelude::*;

/// The carrier a segment is moved onto: the circle of its moved arc, or its line moved `d` to its
/// right (its moved end nearest the corner, and its unit direction).
enum Carrier {
    Circle(Vec2, f64),
    Line(Vec2, Vec2),
}

/// `s`'s carrier once moved: `moved`'s circle where it is an arc, else `s`'s line moved `d` to
/// its right; `None` for a free curve, or a line of no length. A line is held at its end nearest
/// `corner`: the crossing is worked out from that point, and an end far away would lose it to
/// cancellation (a line from (-1e9, -1e9) to a circle of radius 0.0011 was 1.7e-7 off).
fn carrier(s: &Seg2, moved: Option<&Seg2>, d: f64, corner: Vec2) -> Option<Carrier> {
    match (s, moved) {
        (_, Some(Seg2::Arc { center, radius, .. })) => Some(Carrier::Circle(*center, *radius)),
        (Seg2::Line { a, b }, None) => {
            let len = a.dist(*b);
            (len > 0.0).then(|| {
                let t = (*b - *a) * (1.0 / len);
                let end = if a.dist(corner) <= b.dist(corner) {
                    *a
                } else {
                    *b
                };
                Carrier::Line(end + Vec2::new(t.y, -t.x) * d, t)
            })
        }
        _ => None,
    }
}

/// Where the moved carriers of two segments meeting at `corner` cross, nearest `corner`: each is
/// the circle of its moved arc (`prev_moved`, `next_moved`), or its line moved `d` to its right.
/// `None` for a free curve, two lines (their corner is a line crossing, found elsewhere), or
/// carriers that don't cross.
#[must_use]
pub fn moved_corner(
    prev: &Seg2,
    prev_moved: Option<&Seg2>,
    next: &Seg2,
    next_moved: Option<&Seg2>,
    corner: Vec2,
    d: f64,
) -> Option<Vec2> {
    // How far the carriers may sit off where they should, from rounding alone: every point here
    // is made of the corner, the centres, the radii and the move `d` by a few operations, each off
    // by at most an ulp of the largest of them, so a gap below 16 ulps of their sum is a touch
    // (a line moved 99.99 onto a circle of radius 0.01 about a corner 100 away lands 1e-14 off,
    // while its distance to the circle is 1e-15).
    let size = |v: Vec2| v.x.abs() + v.y.abs();
    let reach =
        |c: Vec2, r: f64| 16.0 * f64::EPSILON * (size(corner) + size(c) + r.abs() + d.abs());
    let nearest = |p: Vec2, q: Vec2| {
        if p.dist(corner) <= q.dist(corner) {
            p
        } else {
            q
        }
    };
    match (
        carrier(prev, prev_moved, d, corner)?,
        carrier(next, next_moved, d, corner)?,
    ) {
        (Carrier::Circle(c, r), Carrier::Line(p, t))
        | (Carrier::Line(p, t), Carrier::Circle(c, r)) => {
            // In the circle's own frame: `h` runs from the centre square to the line (t a unit
            // vector), and the crossings lie `sqrt(r^2 - |h|^2)` either side of its foot. Not
            // `b^2 - (|w|^2 - r^2)`, which loses the crossing to cancellation when the line's
            // point `p` lies far from a small circle.
            let w = p - c;
            let h = w - t * w.dot(t);
            let foot = c + h;
            let disc = r * r - h.dot(h);
            // a line touching the circle may land outside it by rounding (`reach`)
            (h.dot(h).sqrt() <= r + reach(c, r)).then(|| {
                let root = if disc > 0.0 { disc.sqrt() } else { 0.0 };
                nearest(foot - t * root, foot + t * root)
            })
        }
        (Carrier::Circle(c0, r0), Carrier::Circle(c1, r1)) => {
            // circles touching may land apart by rounding (`reach`)
            circles_cross(c0, r0, c1, r1, reach(c0, r0) + reach(c1, r1), corner)
        }
        (Carrier::Line(..), Carrier::Line(..)) => None,
    }
}

/// Where the circles about `c0` (radius `r0`) and `c1` (radius `r1`) cross, nearest `near`;
/// circles whose centres are up to `slack` farther apart than an outer touch, or closer than an
/// inner one, touch (at the point between them). `None` for concentric circles, circles farther
/// apart, or a non-finite answer.
///
/// Worked out from the smaller circle's centre, with `l^2 - r^2` of the larger one taken as
/// `(l - r)(l + r)`: the plain `(l^2 + r0^2 - r1^2) / 2l` loses the small circle to cancellation
/// when the other is far larger (radii 1e6 and 0.002 gave a point 0.001 off the small circle).
#[must_use]
pub fn circles_cross(c0: Vec2, r0: f64, c1: Vec2, r1: f64, slack: f64, near: Vec2) -> Option<Vec2> {
    let (cs, rs, cl, rl) = if r0.abs() <= r1.abs() {
        (c0, r0, c1, r1)
    } else {
        (c1, r1, c0, r0)
    };
    let l = cs.dist(cl);
    // (also a NaN distance)
    if l.is_nan() || l <= 1e-12 {
        return None;
    }
    // the allowance is on the centres' distance, as the circles' own test: apart by more than
    // the radii's sum, or less than their difference, they miss
    let (big, small) = (rl.abs(), rs.abs());
    if l > big + small + slack || l < big - small - slack {
        return None;
    }
    let u = (cl - cs) * (1.0 / l);
    let x = ((l - rl) * (l + rl) + rs * rs) / (2.0 * l);
    let h2 = rs * rs - x * x;
    let half = if h2 > 0.0 { h2.sqrt() } else { 0.0 };
    let (m, n) = (cs + u * x, Vec2::new(-u.y, u.x) * half);
    let (p, q) = (m + n, m - n);
    let pick = if p.dist(near) <= q.dist(near) { p } else { q };
    (pick.x.is_finite() && pick.y.is_finite()).then_some(pick)
}

/// `arc` cut to run from `a` to `b` on its circle, turning the same way; `None` for a segment that
/// is not an arc, or a cut that keeps no arc or turns it round (no section of its loop).
#[must_use]
pub fn arc_between(arc: &Seg2, a: Vec2, b: Vec2) -> Option<Seg2> {
    let Seg2::Arc {
        center,
        radius,
        start,
        sweep,
    } = *arc
    else {
        return None;
    };
    let turn = std::f64::consts::TAU;
    if !(center.x.is_finite()
        && center.y.is_finite()
        && start.is_finite()
        && sweep.is_finite()
        && sweep != 0.0
        && sweep.abs() < turn
        && a.x.is_finite()
        && a.y.is_finite()
        && b.x.is_finite()
        && b.y.is_finite()
        && a != center
        && b != center)
    {
        return None;
    }
    let s0 = (a.y - center.y).det_atan2(a.x - center.x);
    let s1 = (b.y - center.y).det_atan2(b.x - center.x);
    // Unwrap each endpoint relative to the original arc [0, orig] along `sign`: points on
    // the arc keep their position in [0, orig]; points in the exterior gap represent a
    // backward extension of `start` (`turn - u0 < PI`) or a forward extension of `end`
    // (`u1 - orig < PI`). Reversed trims on the arc give `p1 < p0`, over-extensions across
    // the gap give `p1 - p0 >= turn`, and extensions that shift the gap past its original
    // midpoint stay valid as long as `p1 - p0 < turn - 1e-9`.
    let sign = sweep.signum();
    let orig = sweep.abs();
    let half = std::f64::consts::PI;
    let u0 = ((s0 - start) * sign).rem_euclid(turn);
    let u1 = ((s1 - start) * sign).rem_euclid(turn);
    let p0 = if u0 <= orig {
        u0
    } else if turn - u0 < half {
        u0 - turn
    } else {
        return None;
    };
    let p1 = if u1 <= orig || u1 - orig < half {
        u1
    } else {
        return None;
    };
    let span = p1 - p0;
    (span > 1e-9 && span < turn - 1e-9).then_some(Seg2::Arc {
        center,
        radius,
        start: s0,
        sweep: sign * span,
    })
}

/// A corner a tapered loop's walls open out at, closed as the draft's corner mode builds it
/// (#32786): the incoming segment's end and the outgoing one's start, each moved `d` to its right,
/// and the pieces that join them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpenCorner {
    /// The incoming segment's end, moved.
    pub end: Vec2,
    /// The outgoing segment's start, moved.
    pub start: Vec2,
    /// From `end` to `start`, in order: one arc (round), or the two runs along the end tangents
    /// to where they cross (tangent; one line where the tangents are parallel).
    pub pieces: [Option<Seg2>; 2],
}

/// Closes the corner between an incoming segment ending at `p` with unit tangent `tin` and an
/// outgoing one starting at `q` with unit tangent `tout`, both moved `d` to their right, at a
/// corner the walls open out at (`tin x tout` has the sign of `d`). `round`: an arc of radius
/// `|d|` about `q`, as a cone about the corner gives at one height; otherwise each moved segment
/// runs on along its end tangent until the two meet, as flat faces do.
#[must_use]
pub fn opening_corner(p: Vec2, tin: Vec2, q: Vec2, tout: Vec2, d: f64, round: bool) -> OpenCorner {
    let right = |t: Vec2| Vec2::new(t.y, -t.x);
    let (end, start) = (p + right(tin) * d, q + right(tout) * d);
    let turn = tin.cross(tout);
    let pieces = if round {
        let from = end - q;
        [
            Some(Seg2::Arc {
                center: q,
                radius: d.abs(),
                start: from.y.det_atan2(from.x),
                sweep: turn.det_atan2(tin.dot(tout)),
            }),
            None,
        ]
    } else if turn.abs() < 1e-12 {
        [Some(Seg2::Line { a: end, b: start }), None]
    } else {
        // end + t tin = start - u tout: t = ((start - end) x tout) / (tin x tout).
        let m = end + tin * ((start - end).cross(tout) / turn);
        [
            Some(Seg2::Line { a: end, b: m }),
            Some(Seg2::Line { a: m, b: start }),
        ]
    };
    OpenCorner { end, start, pieces }
}

#[cfg(test)]
#[path = "loop_corner_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
