//! What a curved feature keeps one distance from ([`Core`]), and the point of it nearest a point.
//!
//! The point of one feature nearest another feature's core is the one that faces that feature.
//! Two features a hair apart are far from each other's cores, so a search between a feature and
//! a core comes to rest in a round or two where one between the features themselves hardly moves.

use crate::UnitVec3;
use cad_values::Vec3;

use crate::vec_geom::Vec3Geom as _;

/// What a feature keeps one distance from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Core {
    /// A sphere's centre.
    Point(Vec3),
    /// A cylinder's axis, without ends.
    Line {
        /// A point on the line.
        origin: Vec3,
        /// Its direction.
        axis: UnitVec3,
    },
    /// The circle in the middle of a torus's tube.
    Ring {
        /// The circle's centre.
        center: Vec3,
        /// The direction square to its plane.
        axis: UnitVec3,
        /// The circle's radius.
        radius: f64,
    },
    /// A plane parallel to a plane face.
    Plane {
        /// A point on the plane.
        point: Vec3,
        /// Its normal.
        normal: UnitVec3,
    },
}

impl Core {
    /// The point of the core nearest `p`. `None` on a ring's axis, where all its points are as
    /// near.
    #[must_use]
    pub fn nearest(&self, p: Vec3) -> Option<Vec3> {
        match *self {
            Core::Point(c) => Some(c),
            Core::Line { origin, axis } => Some(origin + axis * (p - origin).dot(axis.vec())),
            Core::Ring {
                center,
                axis,
                radius,
            } => {
                let w = p - center;
                UnitVec3::new(w - axis * w.dot(axis.vec())).map(|out| center + out * radius)
            }
            Core::Plane { point, normal } => Some(p - normal * (p - point).dot(normal.vec())),
        }
    }
}

/// Whether the step from `b` to `a` goes the way `gap` does: two features met at `a` and `b` lie
/// the same way round as where they are `gap` apart. `false` where the points meet.
#[must_use]
pub fn same_way_round(a: Vec3, b: Vec3, gap: Vec3) -> bool {
    (a - b).dot(gap) > 0.0
}

/// Whether two directions point against each other, more than a right angle apart.
#[must_use]
pub fn opposed(a: Vec3, b: Vec3) -> bool {
    a.dot(b) < 0.0
}

#[cfg(test)]
#[path = "facing_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
