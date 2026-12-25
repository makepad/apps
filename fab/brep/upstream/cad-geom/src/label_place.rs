//! The plain 2D maths of placing a label (a dimension's value) among other drawn things: whether
//! two segments meet, whether a segment runs into a box, how long a polyline is, whether two
//! labels stand in a row, and a point given in a frame of an origin and a direction. Applications
//! choose where a label goes (their candidates and costs); these are the measurements those
//! choices are made from, on plain numbers in any 2D space (screen points or sketch units).

use cad_values::Vec2;

use crate::vec_geom::Vec2Geom as _;

/// How far `r` lies to the left of the line from `p` through `q` (twice the signed area of the
/// triangle `p`, `q`, `r`): positive on the left, negative on the right, zero on the line.
fn side(p: Vec2, q: Vec2, r: Vec2) -> f64 {
    (q - p).cross(r - p)
}

/// Whether `r` lies within the box spanned by `p` and `q` (bounds included).
fn within(p: Vec2, q: Vec2, r: Vec2) -> bool {
    r.x >= p.x.min(q.x) && r.x <= p.x.max(q.x) && r.y >= p.y.min(q.y) && r.y <= p.y.max(q.y)
}

/// Whether the segments `a`–`b` and `c`–`d` cross or touch: each segment's ends on opposite sides
/// of the other's line, or an end lying on the other segment.
#[must_use]
pub fn segments_meet(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let (d1, d2) = (side(c, d, a), side(c, d, b));
    let (d3, d4) = (side(a, b, c), side(a, b, d));
    if ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
    {
        return true;
    }
    (d1 == 0.0 && within(c, d, a))
        || (d2 == 0.0 && within(c, d, b))
        || (d3 == 0.0 && within(a, b, c))
        || (d4 == 0.0 && within(a, b, d))
}

/// Whether the segment `a`–`b` runs into the box from `min` to `max` (an end inside it, bounds
/// included, or the segment meeting one of its sides): [`segment_meets_box_xy`] on the
/// coordinates.
#[must_use]
pub fn segment_meets_box(a: Vec2, b: Vec2, min: Vec2, max: Vec2) -> bool {
    segment_meets_box_xy([a.x, a.y], [b.x, b.y], [min.x, min.y], [max.x, max.y])
}

/// Whether the segment `a`–`b` meets the closed box `lo`–`hi` (Liang–Barsky clipping: the
/// segment's parameter range inside each slab, narrowed until it is empty or the box is
/// reached). The one implementation of this test, shared with the mesher's cut grid
/// (`solidcore-tess`), which works on coordinate pairs.
#[must_use]
pub fn segment_meets_box_xy(a: [f64; 2], b: [f64; 2], lo: [f64; 2], hi: [f64; 2]) -> bool {
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (((ad, bd), lod), hid) in a.into_iter().zip(b).zip(lo).zip(hi) {
        let delta = bd - ad;
        for (p, q) in [(-delta, ad - lod), (delta, hid - ad)] {
            if p == 0.0 {
                if q < 0.0 {
                    return false;
                }
            } else {
                let r = q / p;
                if p < 0.0 {
                    t0 = t0.max(r);
                } else {
                    t1 = t1.min(r);
                }
                if t0 > t1 {
                    return false;
                }
            }
        }
    }
    true
}

/// The length of the polyline through `points` (0 for fewer than two).
#[must_use]
pub fn polyline_length(points: &[Vec2]) -> f64 {
    points
        .iter()
        .zip(points.iter().skip(1))
        .map(|(p, q)| (*q - *p).length())
        .sum()
}

/// Whether the labels centred at `a` and `b` stand in a row or a column: their centres within
/// `tol` of each other across or along.
#[must_use]
pub fn in_row(a: Vec2, b: Vec2, tol: f64) -> bool {
    (a.y - b.y).abs() < tol || (a.x - b.x).abs() < tol
}

/// How far `p1` lies from `p0` along the unit direction `dir` (unsigned).
#[must_use]
pub fn span_along(p0: Vec2, p1: Vec2, dir: Vec2) -> f64 {
    (p1 - p0).dot(dir).abs()
}

/// The point at `local` in the frame whose origin is `origin` and whose first axis is the unit
/// direction `dir` (the second is `dir` turned a quarter counter-clockwise).
#[must_use]
pub fn from_frame(origin: Vec2, dir: Vec2, local: Vec2) -> Vec2 {
    origin + dir * local.x + dir.perp() * local.y
}

/// Whether `spot` (from an angle's vertex) lies in the middle of the angle that opens at
/// direction `start` and turns counter-clockwise by `sweep` (radians): between a tenth and nine
/// tenths of it, so a value put there reads as that angle's, not as a neighbour's or the reflex
/// one's. No for a spot at the vertex or not finite.
#[must_use]
pub fn in_sector_middle(start: Vec2, sweep: f64, spot: Vec2) -> bool {
    let off = (spot.angle() - start.angle()).rem_euclid(core::f64::consts::TAU);
    spot.len() > 1e-12 && spot.is_finite() && off >= 0.1 * sweep && off <= 0.9 * sweep
}

/// The two sides of an arrowhead whose tip is `tip` and whose shaft runs back to `back`: each
/// from the tip to a point `length` back along the shaft and `half_width` to one side, so a value
/// placed later keeps clear of the head too. Both collapse onto the tip when `back` is the tip.
#[must_use]
pub fn arrowhead_sides(tip: Vec2, back: Vec2, length: f64, half_width: f64) -> [[Vec2; 2]; 2] {
    let along = (back - tip).normalized().unwrap_or(Vec2::ZERO);
    let (shaft, across) = (along * length, along.perp() * half_width);
    [[tip, tip + shaft + across], [tip, tip + shaft - across]]
}

/// Whether `spot`, taken from a circle's centre, lies strictly inside the circle of `radius`:
/// a value inside an arc length's arc is in its fallback tier.
#[must_use]
pub fn within_radius(spot: Vec2, radius: f64) -> bool {
    spot.dot(spot) < radius * radius
}

/// Whether `a` and `b`, in a linear dimension's frame (its line along x through the origin),
/// lie on the same side of the line: a point on the line counts as above it.
#[must_use]
pub fn same_side_of_line(a: Vec2, b: Vec2) -> bool {
    (a.y < 0.0) == (b.y < 0.0)
}

/// Whether `at` lies on `end`'s side of `centre`: ahead of the line through `centre` square to
/// the direction from `centre` to `end` (as a half-axis's value sits by the end it measures to).
#[must_use]
pub fn on_end_side(centre: Vec2, end: Vec2, at: Vec2) -> bool {
    (at - centre).dot(end - centre) > 0.0
}

/// The point `distance` from a centre or vertex in the direction `angle` (radians,
/// counter-clockwise from +x), relative to it: where a value is tried round a circle or in an
/// angle.
#[must_use]
pub fn polar(angle: f64, distance: f64) -> Vec2 {
    Vec2::from_angle(angle) * distance
}

/// The direction of `v` in radians, counter-clockwise from +x: the angle a value's spot is
/// turned from, as [`polar`] takes it.
#[must_use]
pub fn direction(v: Vec2) -> f64 {
    v.angle()
}

#[cfg(test)]
#[path = "label_place_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
