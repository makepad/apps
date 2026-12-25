//! The flat cap that closes the loop a lump's deleted faces leave on a plane.
//!
//! Not upstream. Deleting the faces of a lump that stands on a closed loop (a pin's pointed tip
//! or its dome, standing on the circle where the pin's wall ends) leaves a gap the faces beside
//! it cannot close: the wall is a cylinder, which never meets itself. Where that loop lies on a
//! plane, the gap closes flat: the lump is cut off at the loop's plane, and the loop is capped.
//!
//! [`slab`] gives the material to take away as the half-spaces whose intersection it is: the
//! loop's plane, on the lump's side, the plane past the body's far side, and four planes square
//! to the loop's plane a little outside the loop. The caller cuts it from the body with a
//! boolean and confirms the cut took away exactly the deleted faces and made only the cap: the
//! slab is a box over the loop, so any other material in it shows as a face the cut changed.
//!
//! Every function checks its input and returns `None` for a shape that is not this one (curves
//! not on one plane, a curve that is neither a line nor a circle, a deleted face or a face kept
//! beside the loop lying on the plane, deleted faces on both sides of it or past the loop) or a
//! number that is not finite; nothing here panics on input.

use crate::eval::vec::VecExt as _;
use crate::math::Vec3;

/// A curve of the loop: a straight segment, or a circle (or an arc of it) by its centre, unit
/// normal and radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LoopCurve {
    /// The segment between two points.
    Line {
        /// One end.
        a: Vec3,
        /// The other end.
        b: Vec3,
    },
    /// A circle, or an arc of it.
    Circle {
        /// The centre.
        c: Vec3,
        /// The unit direction from the centre at parameter 0.
        x: Vec3,
        /// The unit direction a quarter turn on: the plane's normal is `x × y`.
        y: Vec3,
        /// The radius.
        r: f64,
    },
}

/// The material a flat cap takes away ([`slab`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Slab {
    /// The half-spaces `n · p <= d` whose intersection the slab is; the first is the loop's
    /// plane, whose face of the slab is the cap.
    pub sides: Vec<(Vec3, f64)>,
}

/// The slab that cuts off the lump whose deleted faces stand on the closed loop of `curves`:
/// `faces` holds points of each deleted face (its corners and a point inside it), `beside`
/// those of each face kept beside the loop, `extent` points the body lies within (the corners
/// of its box), `tol` the distance under which a point lies on a plane. `None` when the curves
/// do not lie on one plane, a deleted face or a face beside the loop lies on it (the cap would
/// be the face deleted, or run on into a kept face), the deleted faces are not all on one side
/// of it, or one reaches past the loop.
#[must_use]
pub fn slab(
    curves: &[LoopCurve],
    faces: &[Vec<Vec3>],
    beside: &[Vec<Vec3>],
    extent: &[Vec3],
    tol: f64,
) -> Option<Slab> {
    if !tol.is_finite() || tol <= 0.0 || faces.is_empty() {
        return None;
    }
    let (o, n) = plane(curves, tol)?;
    let height = |p: Vec3| (p - o).dot(n);
    if beside
        .iter()
        .any(|points| points.iter().all(|p| height(*p).abs() <= tol))
    {
        return None;
    }
    // The deleted faces on one side, each with a point off the plane: none lies on it.
    let mut side = 0.0;
    for points in faces {
        let mut off = false;
        for p in points {
            let h = height(*p);
            if !h.is_finite() {
                return None;
            }
            if h.abs() > tol {
                if side * h < 0.0 {
                    return None;
                }
                side = h.signum();
                off = true;
            }
        }
        if !off {
            return None;
        }
    }
    // The normal into the lump, and two directions along the plane.
    let up = n * side;
    let world = [
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(0.0, 0.0, 1.0),
    ];
    let least = world
        .into_iter()
        .min_by(|p, q| p.dot(up).abs().total_cmp(&q.dot(up).abs()))?;
    let u = up.cross(least).normalized()?;
    let w = up.cross(u).normalized()?;
    // The loop's extent along the plane: a circle's along any direction in its plane is its
    // centre's plus or minus its radius.
    let mut box_ = [
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    ];
    let mut grow = |p: Vec3, r: f64| {
        let (pu, pw) = (p.dot(u), p.dot(w));
        box_ = [
            box_[0].min(pu - r),
            box_[1].max(pu + r),
            box_[2].min(pw - r),
            box_[3].max(pw + r),
        ];
    };
    for c in curves {
        match *c {
            LoopCurve::Line { a, b } => {
                grow(a, 0.0);
                grow(b, 0.0);
            }
            LoopCurve::Circle { c, r, .. } => grow(c, r),
        }
    }
    let [u0, u1, w0, w1] = box_;
    let span = (u1 - u0).max(w1 - w0);
    if !span.is_finite() || span <= tol {
        return None;
    }
    let margin = span * 0.01 + tol * 10.0;
    // Every deleted face within the loop's extent: a lump that reaches past its loop (an
    // overhang) is not cut off by a box over the loop.
    for p in faces.iter().flatten() {
        let (pu, pw) = (p.dot(u), p.dot(w));
        if pu < u0 - margin || pu > u1 + margin || pw < w0 - margin || pw > w1 + margin {
            return None;
        }
    }
    // Past the body's far side.
    let far = extent
        .iter()
        .chain(faces.iter().flatten())
        .map(|p| (*p - o).dot(up))
        .fold(f64::NEG_INFINITY, f64::max);
    if !far.is_finite() || far <= tol {
        return None;
    }
    let d = o.dot(up);
    Some(Slab {
        sides: vec![
            (-up, -d),
            (up, d + far + margin),
            (u, u1 + margin),
            (-u, -(u0 - margin)),
            (w, w1 + margin),
            (-w, -(w0 - margin)),
        ],
    })
}

/// The plane every curve lies on, as a point and a unit normal: a circle's own, or the plane
/// through the lines' ends.
fn plane(curves: &[LoopCurve], tol: f64) -> Option<(Vec3, Vec3)> {
    let mut found: Option<(Vec3, Vec3)> = None;
    for c in curves {
        if let LoopCurve::Circle { c, x, y, r } = *c {
            let n = x.cross(y);
            if !c.is_finite() || !r.is_finite() || r <= tol {
                return None;
            }
            found = Some((c, n.normalized()?));
            break;
        }
    }
    if found.is_none() {
        let ends: Vec<Vec3> = curves
            .iter()
            .flat_map(|c| match *c {
                LoopCurve::Line { a, b } => vec![a, b],
                LoopCurve::Circle { .. } => Vec::new(),
            })
            .collect();
        let first = *ends.first()?;
        let far = ends
            .iter()
            .copied()
            .max_by(|p, q| (*p - first).len().total_cmp(&(*q - first).len()))?;
        let along = (far - first).normalized()?;
        let third = ends.iter().copied().max_by(|p, q| {
            (*p - first)
                .cross(along)
                .len()
                .total_cmp(&(*q - first).cross(along).len())
        })?;
        if (third - first).cross(along).len() <= tol {
            return None;
        }
        found = Some((first, along.cross(third - first).normalized()?));
    }
    let (o, n) = found?;
    if !o.is_finite() || !n.is_finite() {
        return None;
    }
    let on = |p: Vec3| p.is_finite() && (p - o).dot(n).abs() <= tol;
    for c in curves {
        let fits = match *c {
            LoopCurve::Line { a, b } => on(a) && on(b),
            LoopCurve::Circle { c, x, y, r } => {
                let cn = x.cross(y);
                on(c)
                    && r.is_finite()
                    && cn
                        .normalized()
                        .is_some_and(|cn| cn.cross(n).len() * r <= tol)
            }
        };
        if !fits {
            return None;
        }
    }
    Some((o, n))
}

#[cfg(test)]
#[path = "flat_cap_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
