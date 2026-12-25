//! Parallel lines that take over from one another along their length: where walls beside a flat
//! mid-surface sheet meet its plane, a wall thicker over part of its length gives a line that
//! steps aside there. The stretch each wall runs, how far its line stands from another, where one
//! gives way to the next, and the strips that cut the sheet at those places.

use cad_values::{Loop2, Region2, Vec2};

use crate::vector::{add, cross, distance_along, length_squared, scaled, sub};

/// Whether two unit directions lie along one line, either way round.
#[must_use]
pub fn same_direction(a: [f64; 3], b: [f64; 3]) -> bool {
    length_squared(cross(a, b)) <= 1e-18
}

/// The point one `direction` on from `point`.
#[must_use]
pub fn ahead(point: [f64; 3], direction: [f64; 3]) -> [f64; 3] {
    add(point, direction)
}

/// The stretch `points` cover along the line through `origin` in the unit direction `along`,
/// as distances from `origin`; `None` for no points.
#[must_use]
pub fn span_on_line(points: &[[f64; 3]], origin: [f64; 3], along: [f64; 3]) -> Option<[f64; 2]> {
    points
        .iter()
        .map(|p| distance_along(*p, origin, along))
        .fold(None, |span, t| {
            let [lo, hi] = span.unwrap_or([t, t]);
            Some([lo.min(t), hi.max(t)])
        })
}

/// The part of `point - origin` square to the unit direction `along`: how far, and which way,
/// the line through `point` in that direction stands from the one through `origin`.
#[must_use]
pub fn offset_from_line(point: [f64; 3], origin: [f64; 3], along: [f64; 3]) -> [f64; 3] {
    let v = sub(point, origin);
    sub(v, scaled(along, distance_along(point, origin, along)))
}

/// The point of the line through `origin` in the unit direction `along` nearest `point`.
#[must_use]
pub fn nearest_on_line(point: [f64; 3], origin: [f64; 3], along: [f64; 3]) -> [f64; 3] {
    add(origin, scaled(along, distance_along(point, origin, along)))
}

/// Whether a point moved along a line from `from` to `to` starts on one of `cuts` or passes one,
/// each within `tolerance`. Ending on a cut is not passing it, and a point that moves no more
/// than `tolerance` passes none.
#[must_use]
pub fn cut_in_the_way(from: f64, to: f64, cuts: &[f64], tolerance: f64) -> bool {
    let length = (to - from).abs();
    length > tolerance
        && cuts.iter().any(|cut| {
            let gone = if to > from { cut - from } else { from - cut };
            gone >= -tolerance && gone < length - tolerance
        })
}

/// Whether two stretches share more than `tolerance` of their length.
#[must_use]
pub fn spans_overlap(a: [f64; 2], b: [f64; 2], tolerance: f64) -> bool {
    a[1].min(b[1]) - a[0].max(b[0]) > tolerance
}

/// A stretch of one of several parallel lines.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretch {
    /// Where it starts and ends along the lines.
    pub span: [f64; 2],
    /// Where its line stands, square to them ([`offset_from_line`]).
    pub offset: [f64; 3],
}

/// Where, along the lines, one line gives way to another: halfway between the end of the stretch
/// reaching farthest so far and the start of the next one on another line (more than
/// `tolerance` off), the stretches taken in the order they start. Empty when all are on one
/// line. `None` when a stretch on another line starts more than `tolerance` before that end:
/// the two run side by side, and neither gives way.
#[must_use]
pub fn line_changes(stretches: &[Stretch], tolerance: f64) -> Option<Vec<f64>> {
    let mut sorted = stretches.to_vec();
    sorted.sort_by(|a, b| {
        a.span[0]
            .total_cmp(&b.span[0])
            .then(a.span[1].total_cmp(&b.span[1]))
    });
    let mut changes = Vec::new();
    // The stretch reaching farthest so far.
    let mut last: Option<Stretch> = None;
    for next in sorted {
        if let Some(held) = last
            && length_squared(sub(next.offset, held.offset)) > tolerance * tolerance
        {
            if next.span[0] < held.span[1] - tolerance {
                return None;
            }
            changes.push((held.span[1] + next.span[0]) * 0.5);
        }
        if last.is_none_or(|held| next.span[1] > held.span[1]) {
            last = Some(next);
        }
    }
    Some(changes)
}

/// Strips of a plane between the `cuts`, which are distances from `origin` toward `toward` (one
/// unit from it): each runs `far` to either side of that line, and the first and last reach `far`
/// past the outer cuts. None for no cuts.
#[must_use]
pub fn cut_strips(origin: Vec2, toward: Vec2, cuts: &[f64], far: f64) -> Vec<Region2> {
    let (Some(first), Some(last)) = (cuts.first(), cuts.last()) else {
        return Vec::new();
    };
    let (u, v) = (toward.x - origin.x, toward.y - origin.y);
    let at = |t: f64, s: f64| Vec2::new(origin.x + u * t - v * s, origin.y + v * t + u * s);
    let mut marks = vec![first - far];
    marks.extend_from_slice(cuts);
    marks.push(last + far);
    marks
        .iter()
        .zip(marks.iter().skip(1))
        .map(|(a, b)| Region2 {
            outer: Loop2::polygon(&[at(*a, -far), at(*b, -far), at(*b, far), at(*a, far)]),
            holes: Vec::new(),
        })
        .collect()
}

#[cfg(test)]
#[path = "stepped_lines_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
