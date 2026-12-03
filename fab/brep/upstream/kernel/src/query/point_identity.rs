//! Bounded identity witnesses for ordered points that moved a small distance.
//!
//! An ordered candidate is accepted only when it remains uniquely nearer than every
//! competing candidate. Sorting both axes bounds the candidate search for sparse data;
//! dense or ambiguous data is refused when its work budget is exhausted.

use crate::math::det;
use crate::math::Vec2;
use crate::{Result, SolidError};

/// Whether every ordered candidate is nearby and clearly its old point's nearest match.
///
/// The caller establishes the point-sharing graph separately. This witnesses identity,
/// not unchanged geometry: accepted candidates must still be applied by the caller.
/// Nearness permits `within * (1 + max(|old|, |new|))` displacement. Candidate searches
/// use twice the actual displacement, keeping small edits bounded far from the origin.
/// Returns false for ambiguous matches or exhausted work. Invalid inputs return an error.
pub fn ordered_nearby_points(
    old: &[Vec2],
    new: &[Vec2],
    within: f64,
    mut work: usize,
) -> Result<bool> {
    const OP: &str = "query::point_identity::ordered_nearby_points";
    if old.len() != new.len()
        || old.len() > 20_000
        || !(within.is_finite() && within > 0.0)
        || old
            .iter()
            .chain(new)
            .any(|p| !p.x.is_finite() || !p.y.is_finite())
    {
        return Err(SolidError::invalid_input(
            OP,
            "invalid point identity inputs",
        ));
    }
    let mut xs: Vec<_> = new.iter().copied().enumerate().collect();
    let mut ys = xs.clone();
    xs.sort_by(|a, b| a.1.x.total_cmp(&b.1.x).then(a.0.cmp(&b.0)));
    ys.sort_by(|a, b| a.1.y.total_cmp(&b.1.y).then(a.0.cmp(&b.0)));
    for (i, (p, q)) in old.iter().zip(new).enumerate() {
        let distance = det::hypot(p.x - q.x, p.y - q.y);
        let scale = 1.0 + det::hypot(p.x, p.y).max(det::hypot(q.x, q.y));
        let allowance = within * scale;
        let radius = 2.0 * distance;
        let (xlo, xhi) = (p.x - radius, p.x + radius);
        let (ylo, yhi) = (p.y - radius, p.y + radius);
        if !(distance.is_finite()
            && scale.is_finite()
            && allowance.is_finite()
            && distance <= allowance
            && radius.is_finite()
            && xlo.is_finite()
            && xhi.is_finite()
            && ylo.is_finite()
            && yhi.is_finite())
        {
            return Ok(false);
        }
        let xr = xs.partition_point(|(_, q)| q.x < xlo)..xs.partition_point(|(_, q)| q.x <= xhi);
        let yr = ys.partition_point(|(_, q)| q.y < ylo)..ys.partition_point(|(_, q)| q.y <= yhi);
        let candidates = if xr.len() <= yr.len() {
            xs.get(xr)
        } else {
            ys.get(yr)
        };
        let Some(candidates) = candidates else {
            return Err(SolidError::invalid_input(OP, "invalid point search range"));
        };
        for (j, candidate) in candidates {
            let Some(remaining) = work.checked_sub(1) else {
                return Ok(false);
            };
            work = remaining;
            if i == *j {
                continue;
            }
            let other = det::hypot(p.x - candidate.x, p.y - candidate.y);
            if !other.is_finite() || distance >= 0.75 * other {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

#[cfg(test)]
#[path = "point_identity_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
