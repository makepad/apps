//! A ruled strip along a chain of edges, for an application's law extension (Surface › Extend,
//! law mode): the kernel's checks of its angle, folding and closeness
//! ([`solidcore::surface::ruled_strip`]), and the sequence that finds how long a strip up to a
//! target is ([`up_to_target`]). Ops converts the arrays and runs the attempts the application
//! builds; the kernel computes.

use solidcore::surface::ruled_strip as kernel;
use solidcore::Vec3;

pub use solidcore::surface::ruled_strip::{ANGLE_LIMIT, MAX_HALVINGS};

fn vec(a: [f64; 3]) -> Vec3 {
    Vec3::new(a[0], a[1], a[2])
}

/// The angle from the surface's normal a ruled surface takes for a law extension at `angle` to
/// the surface (0: tangent), `None` past `±`[`ANGLE_LIMIT`] or not finite
/// ([`kernel::ruling_angle`]).
#[must_use]
pub fn ruling_angle(angle: f64) -> Option<f64> {
    kernel::ruling_angle(angle)
}

/// How near its rulings' ends the far edge of a law strip `length` long, on a body of `size`,
/// must pass ([`kernel::far_tolerance`]).
#[must_use]
pub fn far_tolerance(size: f64, length: f64) -> f64 {
    kernel::far_tolerance(size, length)
}

/// Whether a strip folds anywhere along it, `at(f)` giving its edge's and its far edge's
/// tangents at the parameter `f` from 0 to 1 ([`kernel::strip_folds`]). `None` where `at`
/// cannot evaluate one.
pub fn strip_folds(mut at: impl FnMut(f64) -> Option<([f64; 3], [f64; 3])>) -> Option<bool> {
    kernel::strip_folds(|f| at(f).map(|(a, b)| (vec(a), vec(b))))
}

/// Whether a far edge strays more than `tol` from its rulings' ends, `at(f)` giving the far
/// edge's point and the ruling's end at the parameter `f` from 0 to 1 ([`kernel::strays`]).
/// `None` where `at` cannot evaluate one. Measured at sample parameters only, not bounded
/// between them: what is guaranteed is in [`kernel::strays`].
pub fn strays(tol: f64, mut at: impl FnMut(f64) -> Option<([f64; 3], [f64; 3])>) -> Option<bool> {
    kernel::strays(tol, |f| at(f).map(|(a, b)| (vec(a), vec(b))))
}

/// Whether a straight strip's corners leave no more than `eps` of it along its edge's direction
/// ([`kernel::cut_away`]).
#[must_use]
pub fn cut_away(step: [f64; 3], direction: [f64; 3], eps: f64) -> bool {
    kernel::cut_away(vec(step), vec(direction), eps)
}

/// How many times a strip up to a target is halved while it folds ([`up_to_target`]).
pub const FOLD_HALVINGS: usize = 60;
/// How many times the length between the last strip that folded and the first that did not is
/// halved ([`up_to_target`]).
pub const FOLD_BISECTIONS: usize = 24;

/// What [`up_to_target`] found.
#[derive(Debug, Clone, PartialEq)]
pub enum Reach<T> {
    /// The strip cut at the target.
    Cut(T),
    /// No strip that does not fold reaches the target, and none folds: the target is missed.
    Missed,
    /// The strip folds before it reaches the target (or so near the fold it can't be built).
    Folded,
}

/// How [`up_to_target`] reads an attempt's failure.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Refused {
    /// The strip or extension is too long (it folds, runs past a pole, a turn or its surface):
    /// a shorter one may build. `largest`: the longest the kernel names as building, if it
    /// names one.
    TooLong {
        /// The longest length the kernel names as building.
        largest: Option<f64>,
    },
    /// Not a matter of length: the search ends with the failure.
    Other,
}

/// The strip up to a target, found by building strips of several lengths: `attempt(length)`
/// builds the strip `length` long and cuts it at the target, `Ok(Some(cut))` where the target
/// cuts it, `Ok(None)` where the target misses it (wholly or in part), `Err(e)` where it fails,
/// `classify(&e)` telling a strip too long ([`Refused::TooLong`]) from any other failure.
///
/// The first strip is `first` long (the least length that can reach the target, with room: the
/// caller's measure), held under `longest` (the longest the caller builds). A strip the target
/// misses, short of any that was too long, is doubled, up to `longest`: the target missed at
/// `longest` is missed. A strip too long is shortened: to the length the kernel names, once,
/// when that lies between the longest strip missed and it; else halved (at most
/// [`FOLD_HALVINGS`] times) until one builds. One that the target misses short of a strip too
/// long is lengthened again by bisection between the two (at most [`FOLD_BISECTIONS`] times; a
/// strip that fails to build there, or at the length the kernel names, is nearly too long, and
/// is taken as too long). The length the kernel names is one it builds at, not always the
/// longest (found by halving, say): one the target misses is bisected from like any other. So
/// only a target the strip reaches before it is too long is accepted, and a first length past
/// the target costs nothing but the cut, one short of it a doubling or two. A `longest` that is
/// not a positive finite length builds nothing: the target is missed.
///
/// With `first` at `longest` this is the search from the longest strip down.
///
/// # Errors
/// The first error of `attempt` that is not too long, before any bisection or the length the
/// kernel names.
pub fn up_to_target<T, E>(
    first: f64,
    longest: f64,
    mut attempt: impl FnMut(f64) -> Result<Option<T>, E>,
    classify: impl Fn(&E) -> Refused,
) -> Result<Reach<T>, E> {
    if !(longest.is_finite() && longest > 0.0) {
        return Ok(Reach::Missed);
    }
    let mut length = if first.is_finite() && first > 0.0 && first < longest {
        first
    } else {
        longest
    };
    // the longest strip the target missed, and the shortest one too long
    let mut missed: Option<f64> = None;
    let mut too_long: Option<f64> = None;
    let mut named = false;
    let mut halvings = 0;
    loop {
        match attempt(length) {
            Ok(Some(cut)) => return Ok(Reach::Cut(cut)),
            Ok(None) => {
                missed = Some(length);
                if too_long.is_some() {
                    break;
                }
                if length >= longest {
                    return Ok(Reach::Missed);
                }
                length = kernel::doubled_length(length).min(longest);
            }
            Err(e) => {
                let largest = match classify(&e) {
                    Refused::TooLong { largest } => largest,
                    // a strip that fails at the length the kernel names is nearly too long
                    Refused::Other if named => None,
                    Refused::Other => return Err(e),
                };
                too_long = Some(length);
                let floor = missed.unwrap_or(0.0);
                match largest {
                    Some(l) if !named && l.is_finite() && l > floor && l < length => {
                        named = true;
                        length = l;
                    }
                    _ if missed.is_some() => break,
                    _ => {
                        named = false;
                        halvings += 1;
                        if halvings > FOLD_HALVINGS {
                            return Ok(Reach::Folded);
                        }
                        length = kernel::halved_length(length);
                    }
                }
            }
        }
    }
    let (Some(mut lo), Some(mut hi)) = (missed, too_long) else {
        return Ok(Reach::Folded);
    };
    for _ in 0..FOLD_BISECTIONS {
        let mid = kernel::length_between(lo, hi);
        match attempt(mid) {
            Ok(Some(cut)) => return Ok(Reach::Cut(cut)),
            Ok(None) => lo = mid,
            Err(_) => hi = mid,
        }
    }
    Ok(Reach::Folded)
}

#[cfg(test)]
#[path = "ruled_strip_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
