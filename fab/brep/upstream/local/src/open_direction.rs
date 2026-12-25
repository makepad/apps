//! Whether a lump of a part, short of some of its faces, still closes round.
//!
//! Not upstream. Delete Face takes a whole boss or pocket away where what is left of it cannot
//! stand as a solid. The test is a direction: the lump is open when some direction leaves it
//! without crossing any face it still has. Each face rules directions out: a plane those that
//! point out through it, a cylinder all but its axis, and any other face every direction (it is
//! treated as closing, so a lump is never called open on its account).
//!
//! The directions left are a polyhedral cone. When it holds a direction it holds one on an edge
//! of it: the negated normal of one plane, or the line where two (or one and a coordinate axis's
//! perpendicular plane) cross. [`open_direction`] tries those. The answer does not depend on which
//! way the normals point as long as they all point the same way (out of the material or out of
//! the air), since flipping every normal flips the cone.

use crate::eval::vec::VecExt as _;
use crate::math::Vec3;

/// How one face of the lump bounds it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bound {
    /// A plane, with its outward normal.
    Plane {
        /// The outward normal.
        n: Vec3,
    },
    /// A cylinder (or any face that lets only its axis through), with the axis's direction.
    Axis {
        /// The axis's direction.
        a: Vec3,
    },
    /// A face that closes every direction.
    Closed,
}

/// A unit direction leaving a lump bounded by `bounds` without crossing any of them, or `None`
/// where the lump closes round. `tol` bounds the sine of an angle: a direction within it of a
/// plane runs along the plane, which does not close it. No bounds at all are open. Planes with
/// the same normal (within `tol`) count once.
pub fn open_direction(bounds: &[Bound], tol: f64) -> Option<Vec3> {
    let mut normals: Vec<Vec3> = Vec::new();
    let mut axes = Vec::new();
    for b in bounds {
        match *b {
            Bound::Plane { n } => {
                let n = n.normalized()?;
                if !normals.iter().any(|m| (n - *m).len() <= tol) {
                    normals.push(n);
                }
            }
            Bound::Axis { a } => axes.push(a.normalized()?),
            Bound::Closed => return None,
        }
    }
    let fits = |d: Vec3| {
        normals.iter().all(|n| n.dot(d) <= tol) && axes.iter().all(|a| a.cross(d).len() <= tol)
    };
    let mut tries: Vec<Vec3> = Vec::new();
    if let Some(a) = axes.first() {
        tries.extend([*a, -*a]);
    } else if normals.is_empty() {
        return Some(Vec3::new(0.0, 0.0, 1.0));
    } else {
        let world = [
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ];
        for (i, n) in normals.iter().enumerate() {
            tries.push(-*n);
            let across = normals.iter().skip(i + 1).chain(&world);
            tries.extend(
                across
                    .filter_map(|m| n.cross(*m).normalized())
                    .flat_map(|d| [d, -d]),
            );
        }
    }
    tries.into_iter().find(|d| fits(*d))
}

#[cfg(test)]
#[path = "open_direction_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
