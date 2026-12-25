//! The plug that runs a chamfer's cone on to its apex once the face it ran into is deleted.
//!
//! Not upstream. A chamfer on a hole's rim is a cone between the top and the hole's wall. When
//! the wall is deleted, nothing is left for the cone to stop at, so the cone runs on, narrowing,
//! to its apex: the hole becomes a conical countersink to a point, or a conical through hole
//! where the apex lies past the face the wall ended on. The region that changes from air to
//! material is the plug: the part of the hole's cylinder outside the cone, from the circle where
//! the cone met the wall down to the plane the wall ended on. [`plug`] gives it as a profile
//! turned about the cone's axis; the caller adds it to the body with a boolean, which trims it
//! against every other face of the part.
//!
//! A chamfer on a pin's top edge is a cone between the wall and the top. When the top is deleted
//! the cone runs on the other way, narrowing to its apex over the pin: the plug is then the cone
//! from the chamfer's narrow rim to the apex, air that becomes material, and the pin gets a
//! pointed tip.
//!
//! Every function checks its input and returns `None` for a shape that is not this one (a wall
//! not on the cone's axis or not of the cone's radius where they meet, an end plane not square to
//! the axis, a wall running away from the apex) or a number that is not finite; nothing here
//! panics on input.

use crate::eval::vec::VecExt as _;
use crate::math::det::tan;
use crate::math::Vec3;

/// A cone: its apex, its unit axis (into the cone, away from the apex), its half-angle, and
/// whether its face bulges outward (a chamfer on a pin) rather than in (a chamfer on a hole).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cone {
    /// The apex.
    pub v: Vec3,
    /// The unit axis, away from the apex.
    pub a: Vec3,
    /// The half-angle, in radians.
    pub half: f64,
    /// Whether the face is convex: its outward normal points away from the axis.
    pub convex: bool,
}

/// A cylinder: a point on its axis, the axis's unit direction and its radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cylinder {
    /// A point on the axis.
    pub o: Vec3,
    /// The axis's unit direction.
    pub a: Vec3,
    /// The radius.
    pub r: f64,
}

/// A plane `n · p = d` of a face beside the deleted ones, or of a deleted face, and whether that
/// face stays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EndPlane {
    /// The unit normal.
    pub n: Vec3,
    /// The offset along `n`.
    pub d: f64,
    /// Whether the face on this plane stays (the underside a through hole's wall ends on) rather
    /// than being deleted with the wall (a blind hole's floor).
    pub kept: bool,
}

/// The plug of a cone run on to its apex ([`plug`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Plug {
    /// The profile, a closed polygon of `(radius, height)` counter-clockwise, turned about the
    /// axis through [`Plug::origin`] along [`Plug::axis`]: the point `(ρ, h)` is
    /// `origin + x · ρ + axis · h`.
    pub profile: Vec<[f64; 2]>,
    /// The profile's origin: the cone's apex.
    pub origin: Vec3,
    /// The unit direction the profile's radius runs along, square to the axis.
    pub x: Vec3,
    /// The cone's unit axis, along which the profile's height runs.
    pub axis: Vec3,
    /// A point inside the plug, off its faces: the caller confirms the body holds it as air,
    /// since the plug is added.
    pub inside: Vec3,
    /// A point on the deleted faces (the hole's wall, or the pin's top): the caller confirms it
    /// lies on the body's boundary.
    pub middle: Vec3,
    /// Points just past the end plane, at the inner and outer edge of the footprint the plug's
    /// end closes: the caller confirms the body holds each as air past a kept underside, or as
    /// material past a deleted floor ([`Plug::beyond_air`]). A hole that steps down to a
    /// narrower bore there (a counterbore) holds one as air and one as material, and is no
    /// plain hole: the plug's end would close the bore. None for a pin's top.
    pub beyond: Vec<Vec3>,
    /// Whether the points [`Plug::beyond`] are air (a kept underside), not material.
    pub beyond_air: bool,
    /// The cone past a deleted floor its apex lies beyond, from the floor to the apex, as a
    /// profile like [`Plug::profile`]: material the caller takes away once the plug is added, so
    /// that the cone stops at whatever other faces of the body it meets. `None` where the cone
    /// needs nothing past the end plane.
    pub cut: Option<Vec<[f64; 2]>>,
}

/// The plug that runs the cone `cones` lie on (one surface: the faces beside the rim) on to its
/// apex where the deleted faces were: the cylinders `walls` (one surface, on the cone's axis, of
/// the cone's radius at the points `rims` where they met it) running toward the apex to the
/// planes `ends` (one plane, square to the axis; the faces on it all kept, or all deleted), whose
/// faces' other edges pass through the points `reach`. `tol` is the distance under which two
/// points are one.
///
/// The plug is the region inside the walls and outside the cone, from the rim down to the end
/// plane. With the apex short of the end plane it is the cylinder with a conical dent; with the
/// apex past the end plane it is a ring whose inside is the cone: past a kept underside the hole
/// goes through, and past a deleted floor the cone runs on into the material under it, which is
/// [`Plug::cut`]. The walls are a hole's: the cone is concave.
///
/// With no walls, the deleted faces are a pin's top: `ends` are deleted planes at the rim,
/// square to the axis and facing the apex, closing a convex cone's narrow end. The plug is the
/// cone from the rim to its apex.
///
/// `None` when the faces are not one of those shapes.
#[must_use]
pub fn plug(
    cones: &[Cone],
    rims: &[Vec3],
    walls: &[Cylinder],
    ends: &[EndPlane],
    reach: &[Vec3],
    tol: f64,
) -> Option<Plug> {
    let cone = *cones.first()?;
    if !tol.is_finite() || tol <= 0.0 {
        return None;
    }
    let Cone { v, half, .. } = cone;
    let a = cone.a.normalized()?;
    if !v.is_finite()
        || !half.is_finite()
        || half <= 1e-6
        || half >= std::f64::consts::FRAC_PI_2 - 1e-6
    {
        return None;
    }
    // Every face beside the rim lies on that one cone.
    for c in cones {
        let ca = c.a.normalized()?;
        if c.convex != cone.convex
            || !c.v.is_finite()
            || (c.v - v).len() > tol
            || ca.dot(a) <= 0.0
            || ca.cross(a).len() > 1e-9
            || !c.half.is_finite()
            || (c.half - half).abs() > 1e-9
        {
            return None;
        }
    }
    let slope = tan(half);
    // The rim: where the cone met the walls, every point at one height along the axis.
    let height = |p: Vec3| (p - v).dot(a);
    let off_axis = |p: Vec3| (p - v).cross(a).len();
    let h_rim = height(*rims.first()?);
    let r = h_rim * slope;
    if !r.is_finite() || r <= tol {
        return None;
    }
    for p in rims {
        if !p.is_finite() || (height(*p) - h_rim).abs() > tol || (off_axis(*p) - r).abs() > tol {
            return None;
        }
    }
    // A direction square to the axis, from the world axis least along it.
    let world = [
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(0.0, 0.0, 1.0),
    ];
    let least = world
        .into_iter()
        .min_by(|p, q| p.dot(a).abs().total_cmp(&q.dot(a).abs()))?;
    let x = a.cross(least).normalized()?;
    let point = |[rho, h]: [f64; 2]| v + x * rho + a * h;
    let finish = |profile: Vec<[f64; 2]>, middle: [f64; 2], beyond: Vec<[f64; 2]>, air: bool| {
        let n = profile.len() as f64;
        let centre = profile
            .iter()
            .fold([0.0, 0.0], |s, p| [s[0] + p[0] / n, s[1] + p[1] / n]);
        Plug {
            inside: point(centre),
            middle: point(middle),
            beyond: beyond.into_iter().map(point).collect(),
            beyond_air: air,
            cut: None,
            profile,
            origin: v,
            x,
            axis: a,
        }
    };
    // The end: the planes square to the axis, at one height along it.
    let (end, others) = ends.split_first()?;
    let at = |e: &EndPlane| {
        let n = e.n.normalized()?;
        let along = n.dot(a);
        if n.cross(a).len() > 1e-9 || along.abs() < 0.5 || !e.d.is_finite() {
            return None;
        }
        Some((e.d - n.dot(v)) / along)
    };
    let h_end = at(end)?;
    for e in others {
        if e.kept != end.kept || (at(e)? - h_end).abs() > tol {
            return None;
        }
    }
    if walls.is_empty() {
        // A pin's top: deleted flat faces closing the cone's narrow end at the rim, facing the
        // apex. The plug is the cone from the rim to its apex.
        let faces_apex = ends
            .iter()
            .all(|e| e.n.normalized().is_some_and(|n| n.dot(a) < 0.0));
        if !cone.convex || end.kept || (h_end - h_rim).abs() > tol || !faces_apex {
            return None;
        }
        return Some(finish(
            vec![[0.0, 0.0], [r, h_rim], [0.0, h_rim]],
            [r * 0.5, h_rim],
            Vec::new(),
            true,
        ));
    }
    if cone.convex {
        return None;
    }
    // The walls: on the cone's axis, of its radius at the rim.
    for w in walls {
        let wa = w.a.normalized()?;
        if !w.o.is_finite()
            || !w.r.is_finite()
            || wa.cross(a).len() > 1e-9
            || off_axis(w.o) > tol
            || (w.r - r).abs() > tol
        {
            return None;
        }
    }
    // The end on the apex's side of the rim.
    if h_end >= h_rim - tol {
        return None;
    }
    // The end faces reach nowhere inside the wall: their only edge there is the wall's own, so
    // the plug's end closes nothing but the hole (not a narrower bore under a counterbore).
    if reach
        .iter()
        .any(|p| !p.is_finite() || off_axis(*p) < r - tol)
    {
        return None;
    }
    let (profile, cut) = if h_end < -tol {
        // the apex inside the wall's run: the cylinder with a conical dent
        (vec![[0.0, h_end], [r, h_end], [r, h_rim], [0.0, 0.0]], None)
    } else if h_end > tol {
        // the apex past the end: a ring whose inside is the cone, which runs on past a floor
        let inner = h_end * slope;
        let cut = (!end.kept).then(|| vec![[0.0, 0.0], [inner, h_end], [0.0, h_end]]);
        (vec![[inner, h_end], [r, h_end], [r, h_rim]], cut)
    } else {
        return None;
    };
    let middle = [r, (h_rim + h_end) * 0.5];
    // Just past the end plane, across the footprint: from the axis (or just outside the cone
    // where it goes through) to just inside the wall.
    let inner = if h_end < -tol { 0.0 } else { h_end * slope };
    let step = (r - inner) * 0.05;
    let past = h_end - r * 0.02;
    let beyond = vec![[inner + step, past], [r - step, past]];
    Some(Plug {
        cut,
        ..finish(profile, middle, beyond, end.kept)
    })
}

#[cfg(test)]
#[path = "cone_plug_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
