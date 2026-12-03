//! The slit a tear bend relief cuts in the flat: a cut of no width along the end of a bend's
//! zone, where the panel that runs on past the bend's end parts from the bend.
//!
//! Not upstream (SolidCraft's sheet metal, moved into the kernel so that the application computes
//! no geometry, docs/layers.md §1).
//!
//! | Rust          | SolidCraft (`crates/doc`)              |
//! |---------------|----------------------------------------|
//! | [`tear_slit`] | `sheet_surface_convert::tear_slits`    |
//!
//! Deviations: none (no upstream counterpart). No recursion.

use super::plane::Planar;
use super::{Anchor, Rigid2};
use crate::math::Vec2;
use crate::prism::profile::{Loop2, Seg2};

/// A corner of a panel's outline this close (mm) to the line square to its anchor at the bend's
/// end lies on that line.
const ON_END: f64 = 1e-9;

/// A slit reaches out past its start by more than this (mm), or there is none.
const MIN_REACH: f64 = 1e-9;

/// Where the flat is cut at one end of a bend's zone that a tear bend relief parts: along the
/// zone's end, from `from` (where the tangent line of the panel that runs on past the end meets
/// it) toward `to` (where the other panel's tangent line meets it: the panel that ends there).
/// The cut starts `depth` back from `from`, inside the panel that runs on (as deep as a slot
/// relief would reach), and runs out to the farthest corner, along that way, of the ending
/// panel's outline `outline` on the line square to its anchor `ends` at `at` along it, the panel
/// laid in the flat by `place`. The cut has no width: the tear takes no metal.
///
/// `None` when `from` and `to` are one point (the zone's end has no way), or no corner of the
/// outline on that line reaches out past `from`.
#[must_use]
pub fn tear_slit(
    from: Vec2,
    to: Vec2,
    depth: f64,
    ends: &Anchor,
    at: f64,
    outline: &Loop2,
    place: &Rigid2,
) -> Option<[Vec2; 2]> {
    let n = (to - from).normalized()?;
    let corner = ends.origin + ends.dir * at;
    let reach = outline
        .segs
        .iter()
        .map(Seg2::start)
        .filter(|v| (*v - corner).dot(ends.dir).abs() <= ON_END)
        .map(|v| place.point(v).dot(n))
        .reduce(f64::max)?;
    let along = from.dot(n);
    (reach > along + MIN_REACH).then(|| [from - n * depth, from + n * (reach - along)])
}

#[cfg(test)]
#[path = "slit_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
