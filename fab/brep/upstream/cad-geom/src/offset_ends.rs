//! Where an open offset curve is cut back at its free ends when it runs nearer to its source than
//! the offset distance there (#33927). Past a fold over a bend tighter than the distance right at
//! the end of an open curve (a spline whose last control points nearly meet, say), the plain
//! offset's tail comes back over the source without crossing the rest of the offset, so no
//! self-crossing trims it: [`cut_back_free_ends`] moves each end to the last point, found by
//! bisection between samples, that is still the distance from all of the source.
//!
//! The offset is given as its parameter range `0..=span`, increasing samples on it and a
//! clearance test `nearer(u)`: whether the offset's point at `u` is nearer to the source than the
//! distance (`None` when the caller could not tell). The caller owns the curves and the test.

/// Halvings [`cut_back_free_ends`] narrows each cut down by, at most.
pub const BISECTIONS: usize = 64;

/// The ends `(lo, hi)` an open offset on `0..=span` keeps, sampled at the increasing `samples`,
/// when either free end is nearer to the source than the distance (`nearer` says so at `0` or at
/// `span`): each such end is moved to the kept side of the boundary between the sample nearest
/// that end that is still kept and its neighbour toward the end, narrowed by bisection.
///
/// Every sample between the two cuts must be kept too: an offset that runs nearer to the source
/// somewhere between its ends (the source's other end coming back near its middle, say) is not
/// mended by cutting its ends, so it is not cut at all (`None`).
///
/// A sample `nearer` cannot judge counts as nearer. `None` when neither end is nearer, when
/// `nearer` cannot judge an end or a bisection point, when no sample is kept, when a sample
/// between the cuts is nearer, or when nothing would be left (`hi <= lo`).
pub fn cut_back_free_ends(
    span: f64,
    samples: &[f64],
    nearer: impl Fn(f64) -> Option<bool>,
) -> Option<(f64, f64)> {
    if samples.len() < 2 {
        return None;
    }
    // Each sample judged once: the end search and the check between the cuts both read it.
    let judged: Vec<bool> = samples
        .iter()
        .map(|u| !nearer(*u).unwrap_or(true))
        .collect();
    let kept = |k: &usize| judged.get(*k).copied().unwrap_or(false);
    // The point between a kept parameter and a nearer one where the offset stops being kept.
    let cut = |mut kept: f64, mut nearer_at: f64| -> Option<f64> {
        for _ in 0..BISECTIONS {
            let mid = (kept + nearer_at) / 2.0;
            if mid == kept || mid == nearer_at {
                break;
            }
            if nearer(mid)? {
                nearer_at = mid;
            } else {
                kept = mid;
            }
        }
        Some(kept)
    };
    let (mut lo, mut hi) = (0.0, span);
    if nearer(span)? {
        let k = (0..samples.len()).rev().find(kept)?;
        hi = cut(
            *samples.get(k)?,
            samples.get(k + 1).copied().unwrap_or(span),
        )?;
    }
    if nearer(0.0)? {
        let k = (0..samples.len()).find(kept)?;
        lo = cut(
            *samples.get(k)?,
            samples.get(k.checked_sub(1)?).copied().unwrap_or(0.0),
        )?;
    }
    if !(hi > lo && (lo > 0.0 || hi < span)) {
        return None;
    }
    // Between the cuts the offset must be the distance from all of the source at every sample.
    let between_kept = samples
        .iter()
        .zip(&judged)
        .all(|(u, kept)| !(*u > lo && *u < hi) || *kept);
    between_kept.then_some((lo, hi))
}

#[cfg(test)]
#[path = "offset_ends_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
