//! How many layers of material a line runs in at once, from where it meets a body's faces.
//!
//! Not upstream. A line from outside a body goes into the material where it meets a face against
//! the face's outward normal and out of it where it meets one along the normal. A body whose
//! faces do not run through each other holds a line in no layer or one. After an edit that ran a
//! face through another (a pocket sunk past a bore), the line is in fewer than none or in two.

use crate::eval::vec::VecExt as _;
use crate::math::Vec3;

/// The least cosine between a line and a face's normal for the line to cross the face.
const CROSSES: f64 = 1e-3;
/// The least cosine between one face's normal and the other's turned round for the two to lie on
/// each other where a line meets both.
const BACK_TO_BACK: f64 = 1.0 - 1e-12;

/// A line outside a body, from which [`layers`] counts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    /// Where the line starts.
    pub start: Vec3,
    /// Its unit direction.
    pub direction: Vec3,
}

/// The line through `through` along `direction`, from `reach` before `through`. `None` for a
/// direction of no length or a number that is not finite.
#[must_use]
pub fn line(through: Vec3, direction: Vec3, reach: f64) -> Option<Line> {
    let direction = direction.normalized()?;
    let start = through - direction * reach;
    (start.is_finite() && direction.is_finite()).then_some(Line { start, direction })
}

/// The least and the most layers of material a line along the unit `direction` runs in, from the
/// distance along it and the outward normal at each place it meets a face, in any order. `None`
/// where the line does not tell: it touches a face without crossing it, meets two within `tol`
/// of each other (an edge), or is not outside again at its end. Two faces that lie on each
/// other back to back, as a pocket's floor moved onto the underside does, are no edge: what
/// one starts the other ends, so the two together change nothing.
#[must_use]
pub fn layers(direction: Vec3, met: &[(f64, Vec3)], tol: f64) -> Option<[i32; 2]> {
    let unit = |m: &(f64, Vec3)| m.0.is_finite().then_some((m.0, m.1.normalized()?));
    let mut met = met.iter().map(unit).collect::<Option<Vec<_>>>()?;
    met.sort_by(|a, b| a.0.total_cmp(&b.0));
    let apart = |a: &(f64, Vec3), b: &(f64, Vec3)| b.0 - a.0 > tol;
    let (mut now, mut least, mut most) = (0, 0, 0);
    let mut left = met.as_slice();
    while let [first, rest @ ..] = left {
        left = rest;
        let (_, normal) = first;
        let across = normal.dot(direction);
        if let Some((second, after)) = rest
            .split_first()
            .filter(|(second, _)| !apart(first, second))
        {
            let back_to_back = normal.dot(second.1) < -BACK_TO_BACK;
            let alone = after.first().is_none_or(|next| apart(second, next));
            if !(back_to_back && alone && across.abs() > CROSSES) {
                return None;
            }
            left = after;
            continue;
        }
        if across.abs() <= CROSSES {
            return None;
        }
        now += if across < 0.0 { 1 } else { -1 };
        least = least.min(now);
        most = most.max(now);
    }
    (now == 0).then_some([least, most])
}

#[cfg(test)]
#[path = "line_layers_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
