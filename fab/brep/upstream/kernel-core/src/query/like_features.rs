//! Like features: the whole round holes and bosses of a body, grouped by size, so an application
//! can write one size for every feature it applies to (a drawing's `4X Ø6`, an AP242 pattern of
//! features).
//!
//! Upstream: none (not in SMLib).
//!
//! | Rust              | Upstream |
//! |-------------------|----------|
//! | [`like_features`] | (none)   |
//! | [`Wall`], [`Rim`], [`RoundFeature`] | (none) |
//!
//! **A round feature** is a set of cylinder faces (walls) that join along edges and lie on one
//! cylinder, closed round its axis between two circles square to it: a hole or a boss of one
//! diameter and one length. Two walls that share an edge are one cylinder when
//! - they face the same way (both into the axis, a hole, or both away from it, a boss),
//! - their radii are within `tol`,
//! - their unit axes are parallel within a sine of [`PARALLEL_SINE`], and
//! - the second wall's axis point is within `tol` of the first wall's axis.
//!
//! The joined walls are a round feature when every edge used once by them (its boundary; a seam
//! is used twice by one wall and an edge between two of the walls once by each) is a circle
//! - whose radius is within `tol` of the first wall's,
//! - whose centre is within `tol` of the first wall's axis,
//! - whose plane is square to that axis within `tol` at its rim (radius × the sine of the angle
//!   between its normal and the axis at most `tol`),
//!
//! and those circles sit at exactly two levels along the axis, levels within `tol` of each other
//! being one. A piece of a cylinder bounded only by circles square to its axis at two levels is a
//! whole band between them, so the feature closes round its axis. Its length is the distance
//! between the two levels. Walls that are no round feature (a slot's ends, a hole cut by a
//! slanted face, a window in a wall) are not in the answer.
//!
//! **Like features** are round features that face the same way and whose radii and lengths are
//! within `tol` of each other. Taken in order, a feature joins the first group whose first
//! feature it is like, or starts a new group; so every feature of a group is within `tol` of that
//! group's first, and the groups do not depend on anything but the order the walls are given in.
//! Where the axes point and where the features sit does not matter: like holes need not be
//! parallel.

use crate::error::{Result, SolidError};
use crate::Vec3;

const OP: &str = "query::like_features";

/// The sine within which two walls' axes are parallel: a cylinder split into faces keeps one
/// axis, so its faces agree to rounding.
pub const PARALLEL_SINE: f64 = 1e-9;

/// A cylinder face of a body.
#[derive(Clone, Debug, PartialEq)]
pub struct Wall {
    /// The face's index in its body, given back in [`RoundFeature::faces`].
    pub face: usize,
    /// A point on the axis.
    pub origin: Vec3,
    /// The frame's x axis; the cylinder's axis is `x` × `y`.
    pub x: Vec3,
    /// The frame's y axis.
    pub y: Vec3,
    /// The radius.
    pub radius: f64,
    /// The face's outward normal (out of the material) points to the axis: a hole's wall.
    pub inward: bool,
    /// The edges the face's loops use, one entry per use (a seam twice), as indices into the
    /// rims given beside.
    pub edges: Vec<usize>,
}

/// An edge's curve, as far as [`like_features`] needs it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rim {
    /// A circle (or an arc of one).
    Circle {
        /// The centre.
        centre: Vec3,
        /// The frame's x axis; the normal of its plane is `x` × `y`.
        x: Vec3,
        /// The frame's y axis.
        y: Vec3,
        /// The radius.
        radius: f64,
    },
    /// Any other curve.
    Other,
}

/// A whole round hole or boss.
#[derive(Clone, Debug, PartialEq)]
pub struct RoundFeature {
    /// Its faces, ascending.
    pub faces: Vec<usize>,
    /// Its rims: the edges its walls use once (the circles at its two levels, as many pieces as
    /// they are split into), as indices into the rims given, ascending. A seam, used twice by one
    /// wall, and an edge between two of its walls, used once by each, are not rims.
    pub rims: Vec<usize>,
    /// The axis point at its lower level (along `axis`).
    pub origin: Vec3,
    /// The unit axis.
    pub axis: Vec3,
    /// The radius (its first wall's).
    pub radius: f64,
    /// The distance between its two levels.
    pub length: f64,
    /// A hole (its walls face the axis) rather than a boss.
    pub inward: bool,
}

/// The round features among `walls`, grouped into like features, by the rules in the module
/// documentation, `tol` the tolerance of every length compared. Groups are in the order of their
/// first feature, features in the order of their first wall; a group of one is a feature no other
/// is like.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for a `tol` that is negative or not finite, a wall or circle
/// number that is not finite, a frame whose axes are parallel (an axis or normal of zero length),
/// and an edge index past `rims`.
pub fn like_features(walls: &[Wall], rims: &[Rim], tol: f64) -> Result<Vec<Vec<RoundFeature>>> {
    if !(tol.is_finite() && tol >= 0.0) {
        return Err(SolidError::invalid_input(
            OP,
            "a tolerance that is negative or not finite",
        ));
    }
    let unit = |v: Vec3| -> Result<Vec3> {
        v.length_and_unit()
            .filter(|(l, u)| l.is_finite() && *l > 0.0 && finite(*u))
            .map(|(_, u)| u)
            .ok_or_else(|| {
                SolidError::invalid_input(OP, "a direction of zero length or not finite")
            })
    };
    let mut axes = Vec::new();
    for w in walls {
        if !(finite(w.origin) && w.radius.is_finite() && w.radius > 0.0) {
            return Err(SolidError::invalid_input(
                OP,
                "a wall number that is not finite",
            ));
        }
        axes.push(unit(w.x.cross(w.y))?);
        if w.edges.iter().any(|e| *e >= rims.len()) {
            return Err(SolidError::invalid_input(OP, "an edge past the rims given"));
        }
    }
    for rim in rims {
        if let Rim::Circle {
            centre,
            x,
            y,
            radius,
        } = *rim
        {
            if !(finite(centre) && radius.is_finite()) {
                return Err(SolidError::invalid_input(
                    OP,
                    "a circle number that is not finite",
                ));
            }
            unit(x.cross(y))?;
        }
    }

    // Walls on one cylinder that share an edge are one feature (union-find, smallest root).
    let mut root: Vec<usize> = (0..walls.len()).collect();
    let mut users: Vec<Vec<usize>> = vec![Vec::new(); rims.len()];
    for (i, w) in walls.iter().enumerate() {
        for &e in &w.edges {
            if let Some(u) = users.get_mut(e) {
                if !u.contains(&i) {
                    u.push(i);
                }
            }
        }
    }
    for u in &users {
        for (k, &a) in u.iter().enumerate() {
            for &b in u.iter().skip(k + 1) {
                let (Some(wa), Some(wb), Some(&ua), Some(&ub)) =
                    (walls.get(a), walls.get(b), axes.get(a), axes.get(b))
                else {
                    continue;
                };
                if one_cylinder(wa, ua, wb, ub, tol) {
                    let (ra, rb) = (find(&root, a), find(&root, b));
                    let (lo, hi) = (ra.min(rb), ra.max(rb));
                    if let Some(r) = root.get_mut(hi) {
                        *r = lo;
                    }
                }
            }
        }
    }
    let mut members: Vec<Vec<usize>> = vec![Vec::new(); walls.len()];
    for i in 0..walls.len() {
        let r = find(&root, i);
        if let Some(m) = members.get_mut(r) {
            m.push(i);
        }
    }

    let mut features = Vec::new();
    for set in members.iter().filter(|m| !m.is_empty()) {
        let Some(&first) = set.first() else {
            continue;
        };
        let (Some(w), Some(&axis)) = (walls.get(first), axes.get(first)) else {
            continue;
        };
        if let Some(f) = round_feature(set, walls, w, axis, rims, tol) {
            features.push(f);
        }
    }

    let mut groups: Vec<Vec<RoundFeature>> = Vec::new();
    for f in features {
        match groups
            .iter_mut()
            .find(|g| g.first().is_some_and(|h| alike(h, &f, tol)))
        {
            Some(g) => g.push(f),
            None => groups.push(vec![f]),
        }
    }
    Ok(groups)
}

/// The root of `i` in the union-find `root`.
fn find(root: &[usize], mut i: usize) -> usize {
    while let Some(&p) = root.get(i) {
        if p == i {
            break;
        }
        i = p;
    }
    i
}

/// Walls `a` and `b` (unit axes `ua`, `ub`) lie on one cylinder.
fn one_cylinder(a: &Wall, ua: Vec3, b: &Wall, ub: Vec3, tol: f64) -> bool {
    a.inward == b.inward
        && (a.radius - b.radius).abs() <= tol
        && ua.cross(ub).length() <= PARALLEL_SINE
        && off_axis(b.origin, a.origin, ua) <= tol
}

/// How far `p` is from the line through `origin` along the unit `axis`.
fn off_axis(p: Vec3, origin: Vec3, axis: Vec3) -> f64 {
    let d = p - origin;
    (d - axis * d.dot(axis)).length()
}

/// The walls `set` (indices into `walls`, `w` the first and `axis` its unit axis) as a round
/// feature, or `None` when their boundary is not two levels of circles square to the axis.
fn round_feature(
    set: &[usize],
    walls: &[Wall],
    w: &Wall,
    axis: Vec3,
    rims: &[Rim],
    tol: f64,
) -> Option<RoundFeature> {
    let mut uses: std::collections::BTreeMap<usize, usize> = std::collections::BTreeMap::new();
    for &i in set {
        for &e in &walls.get(i)?.edges {
            *uses.entry(e).or_default() += 1;
        }
    }
    let mut levels: Vec<f64> = Vec::new();
    let mut boundary: Vec<usize> = Vec::new();
    for (&e, _) in uses.iter().filter(|(_, n)| **n == 1) {
        let Rim::Circle {
            centre,
            x,
            y,
            radius,
        } = *rims.get(e)?
        else {
            return None;
        };
        let n = x.cross(y).length_and_unit()?.1;
        let square = radius.abs() * n.cross(axis).length() <= tol;
        if !(square && (radius - w.radius).abs() <= tol && off_axis(centre, w.origin, axis) <= tol)
        {
            return None;
        }
        let t = (centre - w.origin).dot(axis);
        if !levels.iter().any(|l| (l - t).abs() <= tol) {
            levels.push(t);
        }
        boundary.push(e);
    }
    let [a, b] = levels.as_slice() else {
        return None;
    };
    let (lo, hi) = (a.min(*b), a.max(*b));
    let mut faces: Vec<usize> = set
        .iter()
        .filter_map(|i| walls.get(*i).map(|w| w.face))
        .collect();
    faces.sort_unstable();
    faces.dedup();
    Some(RoundFeature {
        faces,
        rims: boundary,
        origin: w.origin + axis * lo,
        axis,
        radius: w.radius,
        length: hi - lo,
        inward: w.inward,
    })
}

/// `a` and `b` are like features.
fn alike(a: &RoundFeature, b: &RoundFeature, tol: f64) -> bool {
    a.inward == b.inward && (a.radius - b.radius).abs() <= tol && (a.length - b.length).abs() <= tol
}

fn finite(v: Vec3) -> bool {
    v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
}

#[cfg(test)]
#[path = "like_features_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
