//! Points along a polyline by length: the point a share of the way along it, and how far along
//! it the point nearest a given one lies (a drawing leader's end on an edge, #22195). Points are
//! [`Vec3`].

use cad_values::{Vec2, Vec3};

use crate::affine::distance_along;
use crate::vec_geom::{Vec2Geom, Vec3Geom};

/// The polyline's pieces, each from one point to the next.
fn pieces(line: &[Vec3]) -> impl Iterator<Item = (Vec3, Vec3)> + '_ {
    line.iter().copied().zip(line.iter().skip(1).copied())
}

/// The distance from `p` to the segment from `a` to `b`.
#[must_use]
pub fn point_segment_distance(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let ab = b - a;
    let l2 = ab.len2();
    let t = if l2 > 0.0 {
        ((p - a).dot(ab) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + ab * t)).len()
}

/// 1 when `p` is on the left of the segment from `a` to `b` or in line with it, else -1.
#[must_use]
pub fn segment_side(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    if (b - a).cross(p - a) >= 0.0 {
        1.0
    } else {
        -1.0
    }
}

/// The point `t` of the way along polyline `line` (0 its first point, 1 its last), by length; `None`
/// for a line of no length.
#[must_use]
pub fn polyline_point_at(line: &[Vec3], t: f64) -> Option<Vec3> {
    let total: f64 = pieces(line).map(|(a, b)| a.dist(b)).sum();
    if !(total > 0.0 && t.is_finite()) {
        return None;
    }
    let goal = total * t.clamp(0.0, 1.0);
    let mut acc = 0.0;
    for (a, b) in pieces(line) {
        let l = a.dist(b);
        if l > 0.0 && acc + l >= goal {
            return Some(a + (b - a) * ((goal - acc) / l));
        }
        acc += l;
    }
    line.last().copied()
}

/// Where a point `end` stops along a sampled path (`line`, with its direction `tangents` at each
/// sample), measured by length along the path: `(total, stop, reached)`. `total` is the path's
/// length; `reached` how far along it sample `i - 1` lies (0 for `i == 0`). `stop` is where `end`
/// lies when it is past sample `i - 1`'s plane (square to the path there) and short of sample
/// `i`'s, read linearly between the two; `None` otherwise. A guide rail that ends between two
/// stations says how far short of the path's end it stops (#33928).
#[must_use]
pub fn polyline_stop_between(
    line: &[Vec3],
    tangents: &[Vec3],
    i: usize,
    end: Vec3,
) -> (f64, Option<f64>, f64) {
    let mut run = Vec::with_capacity(line.len());
    let mut total = 0.0;
    for (k, p) in line.iter().enumerate() {
        if let Some(prev) = k.checked_sub(1).and_then(|j| line.get(j)) {
            total += prev.dist(*p);
        }
        run.push(total);
    }
    let reached = i
        .checked_sub(1)
        .and_then(|h| run.get(h))
        .copied()
        .unwrap_or(0.0);
    let stop = i.checked_sub(1).and_then(|h| {
        let along = |k: usize| Some((end - *line.get(k)?).dot(tangents.get(k)?.normalized()?));
        let (a, b) = (along(h)?, along(i)?);
        let (ra, rb) = (*run.get(h)?, *run.get(i)?);
        (a >= 0.0 && b < 0.0).then(|| ra + (rb - ra) * a / (a - b))
    });
    (total, stop, reached)
}

/// How far along polyline `line` its point nearest `at` lies, as a part of its length (0 to 1);
/// `None` when the polyline has no length. A drawing leader picked on an edge keeps this fraction
/// so it follows the edge when the model changes.
#[must_use]
pub fn polyline_fraction_at(line: &[Vec3], at: Vec3) -> Option<f64> {
    let total: f64 = pieces(line).map(|(a, b)| a.dist(b)).sum();
    if total.is_nan() || total <= 0.0 {
        return None;
    }
    let (mut acc, mut best) = (0.0, None::<(f64, f64)>);
    for (a, b) in pieces(line) {
        let d = b - a;
        let l = a.dist(b);
        if l > 0.0 {
            // How far along the segment the pick's foot is.
            let s = (distance_along(a.into(), d.into(), at.into()) / (l * l)).clamp(0.0, 1.0);
            let gap = (a + d * s).dist(at);
            if best.is_none_or(|(g, _)| gap < g) {
                best = Some((gap, (acc + s * l) / total));
            }
        }
        acc += l;
    }
    best.map(|(_, f)| f.clamp(0.0, 1.0))
}

/// Whether a rail that ends at `last` can level off to the end of a path after leaving it at `p`
/// (heading `t`). `ends` is the path's end point, its heading there and its heading at its start;
/// `left` is how much of the path lies past `p`, and `step` the spacing of its stations there.
/// The rail's end has to lie ahead of `p`, between the two planes through the path's end square
/// to its end and to its start (one plane on a straight path, so a rail stopping short of it is
/// refused) or short of the start's by at most a quarter of what it is short of the end's (a moved
/// copy of a path that starts leaning toward its bend, as a drawn one does by a hair), and closer to the end plane than to the path beside it; and the path left has to be
/// about as long as the rail's shortfall (`left <= 2 * short + step`), so a rail lost partway
/// along is not stretched over the rest. `None` when a heading has no direction; any NaN refuses.
pub fn rail_end_levels(
    last: Vec3,
    p: Vec3,
    t: Vec3,
    ends: (Vec3, Vec3, Vec3),
    left: f64,
    step: f64,
) -> Option<bool> {
    let (end, t_end, t_start) = ends;
    let (t_end, t_start) = (t_end.normalized()?, t_start.normalized()?);
    let d = end - last;
    let (short, back) = (d.dot(t_end), d.dot(t_start));
    let tol = 1e-9 * (1.0 + d.dot(d).sqrt() + left.abs());
    let leans = back <= 0.25 * short;
    let between = (short.min(back) <= tol || leans) && short.max(back) >= -tol;
    let beside = d.dot(d) - short * short;
    let near = 3.0 * short * short <= beside;
    let ahead = (last - p).dot(t) >= 0.0;
    let fits = left <= 2.0 * short.abs() + step;
    let finite = [short, back, beside, left, step]
        .iter()
        .all(|v| v.is_finite());
    Some(finite && ahead && between && near && fits)
}

#[cfg(test)]
#[path = "polyline_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "polyline__rail_end_tests.rs"]
mod rail_end_tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
