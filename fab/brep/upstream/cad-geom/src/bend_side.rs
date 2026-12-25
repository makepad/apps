//! How far the metal of a bend gets ahead of the straight side it ends on ([`ahead_of_side`]):
//! folded, on the outside of the bend, and laid flat.

use crate::det::DetMath;
use std::f64::consts::{FRAC_PI_2, PI};

/// Halvings that find where a rate passes 0 on at most half a turn, to the last bit of the angle.
const HALVINGS: u32 = 60;

/// The most by which a bend turning `angle` gets ahead of its end's own line, square to its axis;
/// 0 where it never does.
///
/// A bend's end is the straight side of the panel it bends from, carried on to the sharp, where
/// the two panels' planes cross, and then the wall's: a point of the bend `a` round lies straight
/// out from the bend's axis on the panel's plane, `sharp` · tan `a` past the tangent line, and in
/// the second half on the wall's plane, as far short of its own tangent line. `sharp` is the
/// radius of the face those planes hold: the bend's outside where it turns toward the material,
/// else its inside. The metal is `outside` · sin `a` past the tangent line there, folded, and
/// `neutral` · `a`, laid flat. `outside` is the radius of the bend's outer face.
///
/// A side that runs back from a corner's bisector clears it by as much less as this is, times the
/// cosine of half the corner's angle.
#[must_use]
pub fn ahead_of_side(angle: f64, sharp: f64, neutral: f64, outside: f64) -> f64 {
    if !(angle > 0.0
        && angle < PI
        && [sharp, neutral, outside]
            .iter()
            .all(|r| *r >= 0.0 && r.is_finite()))
    {
        return 0.0;
    }
    let half = 0.5 * angle;
    // How far out on its plane a point `a` from the tangent line is, and how fast it moves there.
    let out = |a: f64| sharp * a.det_tan();
    let pace = |a: f64| sharp / (a.det_cos() * a.det_cos());
    let run = 2.0 * out(half);
    // Where a rate that only falls passes 0 between `lo` and `hi`: `hi` if it never does, `lo` if
    // it already has.
    let top = |rate: &dyn Fn(f64) -> f64, mut lo: f64, mut hi: f64| {
        for _ in 0..HALVINGS {
            let mid = 0.5 * (lo + hi);
            if rate(mid) > 0.0 { lo = mid } else { hi = mid }
        }
        hi
    };
    // On the panel's plane, folded and laid flat: sin and an even run against tan, one top each.
    let folded = top(&|a| outside * a.det_cos() - pace(a), 0.0, half);
    let flat = top(&|a| neutral - pace(a), 0.0, half);
    // On the wall's, laid flat, the lead is least somewhere between the ends, so it is most at
    // one: the sharp, taken above, or the wall. Folded, it can rise again to a second top, before
    // a quarter turn: past where its rate is highest.
    let last = angle.min(FRAC_PI_2);
    let highest = top(
        &|a| 2.0 * pace(angle - a) * (angle - a).det_tan() - outside * a.det_sin(),
        half,
        last,
    );
    let second = top(&|a| outside * a.det_cos() - pace(angle - a), highest, last);
    [
        outside * folded.det_sin() - out(folded),
        neutral * flat - out(flat),
        outside * second.det_sin() + out(angle - second) - run,
        neutral * angle - run,
    ]
    .into_iter()
    .fold(0.0, f64::max)
}

#[cfg(test)]
#[path = "bend_side_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
