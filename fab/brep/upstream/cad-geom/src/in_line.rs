//! Straight lines in line with a ray on a drawing's paper: what an extension line or a leader from
//! a point would be drawn over (ASME Y14.5: an extension line is never drawn over an object line).
//! A drawing's ordinate leaders go on past them, and its linear dimensions' extension lines start
//! past the outer end of the visible edge they would run along (#32542).

use cad_values::{Seg2, Vec2};

use crate::vec_geom::Vec2Geom;

/// How near the line of a ray a straight segment's ends lie when it runs along that line, in paper
/// millimetres: drawn over it.
pub const ALONG_MM: f64 = 0.01;

/// The most passes [`in_line_reach`] makes over its lines: each pass takes in the segments that
/// meet the span found so far, so a chain of more links than this, which no drawing draws, keeps
/// the span its passes found.
const MOST_PASSES: usize = 64;

/// Where `seg` lies along the line through `p` in the unit direction `u`: its two ends' distances
/// from `p` along `u`, in its own order, when it is straight, runs parallel to `u` and both its
/// ends lie within [`ALONG_MM`] of that line. None otherwise (a curve, a segment off the line or
/// across it, or one with no length).
pub fn along_line(p: Vec2, u: Vec2, seg: &Seg2) -> Option<(f64, f64)> {
    let Seg2::Line { a, b } = *seg else {
        return None;
    };
    let side = u.perp();
    // The ends first: most segments of a view lie off the line, and this costs no square root.
    let on = side.dot(a - p).abs() <= ALONG_MM && side.dot(b - p).abs() <= ALONG_MM;
    let parallel = || {
        (b - a)
            .normalized()
            .is_some_and(|v| v.perp().dot(u).abs() <= 1e-9)
    };
    (on && parallel()).then(|| (u.dot(a - p), u.dot(b - p)))
}

/// The span of the line through `p` along the unit `u` that the straight segments of `lines`
/// lying along it ([`along_line`]) cover from `p`: those that hold `p` (within [`ALONG_MM`]), and
/// those that meet them end to end, within [`ALONG_MM`], chained on both ways, so an edge drawn
/// in pieces counts as one. Its two ends, on that line, the one behind `p` (against `u`) first.
/// None when no segment holds `p`.
///
/// It reads `lines` in place, a clone of the borrowed iterator for each pass: one pass for each
/// link of the chain (two for a lone segment). It keeps nothing: no allocation.
pub fn in_line_reach<'a, I>(p: Vec2, u: Vec2, lines: &I) -> Option<(Vec2, Vec2)>
where
    I: IntoIterator<Item = &'a Seg2> + Clone,
{
    let (mut behind, mut ahead, mut held) = (0.0_f64, 0.0_f64, false);
    for _ in 0..MOST_PASSES {
        let mut grew = false;
        for (t0, t1) in lines
            .clone()
            .into_iter()
            .filter_map(|seg| along_line(p, u, seg))
        {
            let (from, to) = (t0.min(t1), t0.max(t1));
            if from <= ahead + ALONG_MM && to >= behind - ALONG_MM {
                held = true;
                grew |= from < behind || to > ahead;
                behind = behind.min(from);
                ahead = ahead.max(to);
            }
        }
        if !grew {
            break;
        }
    }
    held.then(|| (p + u * behind, p + u * ahead))
}

#[cfg(test)]
#[path = "in_line_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
