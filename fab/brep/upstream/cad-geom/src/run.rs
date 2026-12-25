//! Maths on a straight run between two points, such as a weld joint's: where a piece lies along
//! it, the piece between two fractions of it, the way across it, the points beside its middle, how
//! far an inside corner's run stands off its faces, and runs joined end to end. Points are
//! `[x, y, z]`.

use crate::vector::{add, cross, dot, sub};

/// The unit vector of `v` divided by its length: `None` unless the length is finite and above
/// 1e-9.
fn normalized(v: [f64; 3]) -> Option<[f64; 3]> {
    let l = dot(v, v).sqrt();
    (l > 1e-9 && l.is_finite()).then(|| [v[0] / l, v[1] / l, v[2] / l])
}

/// `v` times `k`, component by component.
fn times(v: [f64; 3], k: f64) -> [f64; 3] {
    [v[0] * k, v[1] * k, v[2] * k]
}

/// The point at fraction `t` from `a` to `b`: `a + (b - a) t`.
fn lerp(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    add(a, times(sub(b, a), t))
}

/// Where `piece`'s ends lie along `run`, as fractions of its length from its start; None when it
/// is the whole run (within `tol`), or the run has no length.
#[must_use]
pub fn fractions(run: [[f64; 3]; 2], piece: [[f64; 3]; 2], tol: f64) -> Option<[f64; 2]> {
    let start = run[0];
    let d = sub(run[1], start);
    let len2 = dot(d, d);
    if !(len2.is_finite() && len2 > 0.0) {
        return None;
    }
    let t = |p: [f64; 3]| (dot(sub(p, start), d) / len2).clamp(0.0, 1.0);
    let (s, e) = (t(piece[0]), t(piece[1]));
    let [s, e] = if s <= e { [s, e] } else { [e, s] };
    let slack = tol / len2.sqrt();
    (s > slack || e < 1.0 - slack)
        .then_some([s, e])
        .filter(|[s, e]| s < e)
}

/// The piece of `run` from fraction `s` to fraction `e` of its length, and the gap at its two ends,
/// read straight along `gap` (the gap at the run's two ends).
#[must_use]
pub fn cut(run: [[f64; 3]; 2], gap: [f64; 2], [s, e]: [f64; 2]) -> ([[f64; 3]; 2], [f64; 2]) {
    let [a, b] = run;
    let at = |t: f64| gap[0] + t * (gap[1] - gap[0]);
    ([lerp(a, b, s), lerp(a, b, e)], [at(s), at(e)])
}

/// The points a pick on a face beside `run` is looked for at, and how far off the run they lie:
/// the run's middle, then, where there is a way [`across`] it (square to it and to `air`), the
/// points that far to either side of the middle. How far is half the size of the gap at the two
/// ends added (`gap`, the gap at the run's ends).
#[must_use]
pub fn beside(run: [[f64; 3]; 2], gap: [f64; 2], air: [f64; 3]) -> (Vec<[f64; 3]>, f64) {
    let [a, b] = run;
    let middle = lerp(a, b, 0.5);
    let off = 0.5 * (gap[0] + gap[1]).abs();
    let mut tries = vec![middle];
    if let Some(side) = across(run, air) {
        tries.extend([add(middle, times(side, off)), sub(middle, times(side, off))]);
    }
    (tries, off)
}

/// How far along the unit `air` an inside corner's run is moved to lie at least `reach` off both
/// its faces, where a part closing the corner would be found. `base` spans the plane of the face
/// the run lies over (two directions in it), `gap` is the run's distance off it at its two ends
/// (negative into it); the run lies on the other face, whose plane `rising` spans where it is flat.
/// A point `d` along `air` is `d` × |`air` · n| farther off a plane of normal n, so off the base
/// `d` = (`reach` + the deepest overlap) / |`air` · n|, off the rising face `reach` / |`air` · n|,
/// and the larger is taken: `air` need not halve the corner (a tapered run's does not). `reach` ×
/// √2 at a square corner touching. None for a corner too narrow to look into, or a plane or `air`
/// that is no direction.
#[must_use]
pub fn corner_standoff(
    air: [f64; 3],
    base: [[f64; 3]; 2],
    rising: Option<[[f64; 3]; 2]>,
    gap: [f64; 2],
    reach: f64,
) -> Option<f64> {
    let off = |[x, y]: [[f64; 3]; 2], by: f64| {
        let normal = normalized(cross(x, y))?;
        let sine = dot(air, normal).abs();
        let d = by / sine;
        (sine > 1e-9 && d.is_finite()).then_some(d)
    };
    let overlap = (-gap[0].min(gap[1])).max(0.0);
    let off_base = off(base, reach + overlap)?;
    match rising {
        Some(plane) => off(plane, reach).map(|d| d.max(off_base)),
        None => Some(off_base),
    }
}

/// An inside corner's `run` moved `by` along the unit `air` into the corner's open space
/// ([`corner_standoff`]); with `back`, a run so moved put back on the corner.
#[must_use]
pub fn off_corner(run: [[f64; 3]; 2], air: [f64; 3], by: f64, back: bool) -> [[f64; 3]; 2] {
    let by = times(air, if back { -by } else { by });
    run.map(|p| add(p, by))
}

/// The unit direction across `run`, square to it and to `air`; None when the run has no
/// length or runs along `air`.
#[must_use]
pub fn across(run: [[f64; 3]; 2], air: [f64; 3]) -> Option<[f64; 3]> {
    normalized(cross(sub(run[1], run[0]), air))
}

/// `runs` (each its two ends) joined end to end where one ends within `tol` of where another
/// starts or ends: each chain as `(run, reversed)` in order along it, `reversed` when the run is
/// walked from its second end to its first. Every run is in exactly one chain, the chains in the
/// order of their first run's index; a run that meets none is a chain of its own. A chain that
/// closes on itself (a tube's end all round) starts at its lowest run. Where three runs meet at
/// one point, the first found goes on.
#[must_use]
pub fn joined(runs: &[[[f64; 3]; 2]], tol: f64) -> Vec<Vec<(usize, bool)>> {
    let near = |a: [f64; 3], b: [f64; 3]| {
        let d = sub(a, b);
        dot(d, d) <= tol * tol
    };
    // A run's first and last point as walked.
    let ends = |(i, reversed): (usize, bool)| {
        runs.get(i)
            .map(|&[a, b]| if reversed { [b, a] } else { [a, b] })
    };
    let mut left: Vec<usize> = (0..runs.len()).collect();
    let mut out = Vec::new();
    while let Some(&first) = left.first() {
        left.retain(|&i| i != first);
        let mut chain = std::collections::VecDeque::from([(first, false)]);
        // On from the chain's end: a run starting there, or one ending there walked backwards.
        while let Some([_, at]) = chain.back().and_then(|&p| ends(p)) {
            let next = left.iter().find_map(|&i| {
                let [a, b] = *runs.get(i)?;
                if near(a, at) {
                    Some((i, false))
                } else {
                    near(b, at).then_some((i, true))
                }
            });
            let Some(next) = next else { break };
            left.retain(|&i| i != next.0);
            chain.push_back(next);
        }
        // Back from its start: a run ending there, or one starting there walked backwards.
        while let Some([at, _]) = chain.front().and_then(|&p| ends(p)) {
            let before = left.iter().find_map(|&i| {
                let [a, b] = *runs.get(i)?;
                if near(b, at) {
                    Some((i, false))
                } else {
                    near(a, at).then_some((i, true))
                }
            });
            let Some(before) = before else { break };
            left.retain(|&i| i != before.0);
            chain.push_front(before);
        }
        out.push(chain.into_iter().collect());
    }
    out
}

#[cfg(test)]
#[path = "run_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
