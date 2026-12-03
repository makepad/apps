//! Simplification of a sampled polyline in model space.

use crate::geom::geom_utility::p1::segment_point_distance;
use crate::Vec3;

/// Simplify a polyline (Douglas and Peucker), then merge retained neighbors closer than
/// `min_step` where the resulting segment stays within `tol` of the original points.
/// Each pass keeps both endpoints, the farthest point of a closed loop, and points whose
/// distance cannot be determined.
#[must_use]
pub fn simplify(points: &[Vec3], tol: f64, min_step: f64) -> Vec<Vec3> {
    if points.len() <= 2 {
        return points.to_vec();
    }
    let turn = loop_turn(points);
    let mut vertices = simplify_indices(points, tol, turn)
        .into_iter()
        .filter_map(|i| points.get(i).map(|&point| (i, point)))
        .peekable();
    let Some((mut previous_index, mut previous)) = vertices.next() else {
        return Vec::new();
    };
    let mut simplified = vec![previous];
    while let Some((index, point)) = vertices.next() {
        let can_merge = Some(index) != turn
            && min_step > 0.0
            && point.distance(previous) < min_step
            && vertices.peek().is_some_and(|&(next_index, next)| {
                points
                    .iter()
                    .take(next_index)
                    .skip(previous_index + 1)
                    .all(|&point| segment_point_distance(previous, next, point).0 <= tol)
            });
        if !can_merge {
            simplified.push(point);
            (previous_index, previous) = (index, point);
        }
    }
    simplified
}

fn loop_turn(points: &[Vec3]) -> Option<usize> {
    let start = points
        .first()
        .filter(|start| Some(*start) == points.last())?;
    points
        .iter()
        .enumerate()
        .take(points.len() - 1)
        .skip(1)
        .max_by(|(_, a), (_, b)| a.distance(*start).total_cmp(&b.distance(*start)))
        .map(|(index, _)| index)
}

fn simplify_indices(points: &[Vec3], tol: f64, turn: Option<usize>) -> Vec<usize> {
    let n = points.len();
    if n <= 2 || tol <= 0.0 || tol.is_nan() {
        return (0..n).collect();
    }
    let mut keep = vec![false; n];
    // A closed loop's ends coincide. Start with the two spans to its farthest point.
    let mut stack = vec![(0, n - 1)];
    if let Some((index, flag)) =
        turn.and_then(|index| keep.get_mut(index).map(|flag| (index, flag)))
    {
        *flag = true;
        stack = vec![(0, index), (index, n - 1)];
    }
    while let Some((a, b)) = stack.pop() {
        if b <= a + 1 {
            continue;
        }
        let Some((&pa, &pb)) = points.get(a).zip(points.get(b)) else {
            continue;
        };
        let mut far = (a + 1, -1.0);
        for (i, p) in points.iter().enumerate().take(b).skip(a + 1) {
            let (d, _) = segment_point_distance(pa, pb, *p);
            // A distance that is not a number keeps its point.
            let d = if d.is_nan() { f64::INFINITY } else { d };
            if d > far.1 {
                far = (i, d);
            }
        }
        if let Some(flag) = keep.get_mut(far.0).filter(|_| far.1 > tol) {
            *flag = true;
            stack.push((a, far.0));
            stack.push((far.0, b));
        }
    }
    keep.into_iter()
        .enumerate()
        .filter_map(|(index, keep)| (keep || index == 0 || index == n - 1).then_some(index))
        .collect()
}

#[cfg(test)]
#[path = "polyline_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
