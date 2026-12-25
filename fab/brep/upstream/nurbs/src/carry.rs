//! A clamped spline carried on straight past an end, to a given point.
use cad_values::Vec3;

/// The least share of a knot range a carried piece's own knot span may be: less and its end knot
/// is the old one over again, to rounding.
const LEAST_SPAN_SHARE: f64 = 1e-9;

/// The clamped spline of knots `knots` and homogeneous control points `points` carried on
/// straight from its first point to `head` and from its last to `tail`, each a point and the
/// parameter span of its piece. A piece is one more Bezier span of the curve's degree, its
/// control points evenly spaced from the old end to the point at the old end's weight, so the
/// curve before it is unchanged and keeps its parameters. Whether the piece is tangent to the
/// curve is the caller's choice of point. Returns the knots and control points; `None` where the
/// knots are not clamped for the points, no end is asked for, or a span is too short against
/// the knot range to be a knot span.
#[must_use]
pub fn carried_straight(
    knots: &[f64],
    points: &[[f64; 4]],
    head: Option<(Vec3, f64)>,
    tail: Option<(Vec3, f64)>,
) -> Option<(Vec<f64>, Vec<[f64; 4]>)> {
    let degree = knots
        .len()
        .checked_sub(points.len() + 1)
        .filter(|&p| p > 0)?;
    let (&a, &b) = (knots.first()?, knots.last()?);
    let clamped = |run: Option<&[f64]>, at: f64| run.is_some_and(|r| r.iter().all(|&k| k == at));
    if !(clamped(knots.get(..=degree), a) && clamped(knots.get(points.len()..), b) && a < b) {
        return None;
    }
    let least = LEAST_SPAN_SHARE * (b - a);
    // The new end knots, each a span of its own.
    let start = match head {
        Some((_, span)) => Some(a - span).filter(|&k| k.is_finite() && a - k > least)?,
        None => a,
    };
    let end = match tail {
        Some((_, span)) => Some(b + span).filter(|&k| k.is_finite() && k - b > least)?,
        None => b,
    };
    if head.is_none() && tail.is_none() {
        return None;
    }
    let piece = |[x, y, z, w]: [f64; 4], to: Vec3| {
        (1..=degree).map(move |k| {
            let s = k as f64 / degree as f64;
            [
                x + (to.x * w - x) * s,
                y + (to.y * w - y) * s,
                z + (to.z * w - z) * s,
                w,
            ]
        })
    };
    let mut knots = knots.to_vec();
    let mut points = points.to_vec();
    if let Some((to, _)) = tail {
        let old = *points.last()?;
        points.extend(piece(old, to));
        knots.pop();
        knots.extend(std::iter::repeat_n(end, degree + 1));
    }
    if let Some((to, _)) = head {
        let old = *points.first()?;
        let mut before: Vec<[f64; 4]> = piece(old, to).collect();
        before.reverse();
        before.append(&mut points);
        points = before;
        let mut earlier: Vec<f64> = std::iter::repeat_n(start, degree + 1).collect();
        earlier.extend(knots.into_iter().skip(1));
        knots = earlier;
    }
    Some((knots, points))
}

#[cfg(test)]
#[path = "carry_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
