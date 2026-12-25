//! Whether the first thing a pick's ray meets hides a point behind it.

use std::cell::LazyCell;

use cad_values::{Plane, Vec3};

use crate::plane_geom::PlaneGeom as _;
use crate::vec_geom::Vec3Geom as _;

/// The part of a point's slack that is left behind a flat cover: room for the rounding of an edge
/// that lies on the plane, far under the thickness of any part.
const FLAT_SHARE: f64 = 0.01;

/// The first thing a pick's ray meets, a face or a section's cut.
///
/// A display mesh lies off its surface by up to its chord tolerance, so a point counts as on the
/// cover, not hidden by it, up to a slack behind it. That slack is a share of the size of the
/// point's body, and for a long body it is deeper than a thin panel in front of it is thick. A
/// flat cover needs no such room: its mesh lies on it exactly. What is behind its plane is
/// hidden, and its own edges and corners are on that plane however steeply the ray meets it.
pub struct Cover<'a> {
    origin: Vec3,
    direction: Vec3,
    depth: f64,
    plane: LazyCell<Option<Plane>, Box<dyn FnOnce() -> Option<Plane> + 'a>>,
}

impl<'a> Cover<'a> {
    /// The cover `depth` along the ray from `origin` in the unit `direction`. `plane` gives its
    /// plane, facing either way, or `None` when it is not flat; it is asked at most once, and
    /// only when a point lies within its slack behind the cover.
    pub fn new(
        origin: Vec3,
        direction: Vec3,
        depth: f64,
        plane: impl FnOnce() -> Option<Plane> + 'a,
    ) -> Self {
        Self {
            origin,
            direction,
            depth,
            plane: LazyCell::new(Box::new(plane)),
        }
    }

    /// Whether the cover hides `point`, which counts as on it up to `slack` behind it.
    pub fn hides(&self, point: Vec3, slack: f64) -> bool {
        let behind = (point - self.origin).dot(self.direction) - self.depth;
        if behind <= 0.0 {
            return false;
        }
        if behind > slack {
            return true;
        }
        (*self.plane).is_some_and(|plane| {
            let away = plane.normal().dot(self.direction).signum();
            plane.height(point) * away > slack * FLAT_SHARE
        })
    }
}

#[cfg(test)]
#[path = "cover_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
