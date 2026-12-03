//! Whether two analytic surfaces, given by their parameters, are one surface within a
//! tolerance inside a box: the test an application asks of two faces anywhere on two bodies
//! (does a cut leave a face on a surface the body had before?).
//!
//! Upstream: none. [`crate::query::faces_continue`] proves two faces across an edge continue
//! one surface bit for bit; this one takes the surfaces as numbers, as an application reads
//! them from a record's labels or from a round's torus.
//!
//! | Rust             | Upstream |
//! |------------------|----------|
//! | [`same_surface`] | (none)   |
//! | [`Analytic`]     | (none)   |
//!
//! **The comparison.** A cylinder is a cone of half-angle 0, and a torus with no hole (major
//! radius within `tol` of 0) is the sphere of its minor radius, as
//! [`crate::surface::surface::Surface::same_analytic_surface`] takes them; any other two kinds are never one surface.
//! Two cones, two spheres, or two tori are compared by the definitions
//! [`crate::surface::surface::Surface::same_analytic_surface`] compares them by, the same code
//! ([`coaxial_cones_agree`], [`balls_agree`], [`tori_agree`]): coaxial within `tol`, radii
//! within `tol` at both ends of the box along the axis (both nappes of a cone are one surface),
//! centres and radii within `tol`. The axes are read where the box is: each cone's placement is
//! first moved along its own axis to the point nearest the box's middle (its radius there with
//! it), and two axes are then one line within `tol` over the box's diagonal from there; a
//! torus's axis over the farthest corner of the box from its centre, where its ring moves most
//! when the axis tilts. Its further enclosure of two cones or
//! spheres that fail that comparison but stay within `tol` over the box (two axes a little
//! apart) is not run here: an application asks this of every pair of faces of two bodies, and
//! that search reads up to 256 boxes for every pair it cannot settle. Such a pair is two
//! surfaces here.
//!
//! Identical surfaces (every number the same) are one surface at any tolerance.
//!
//! Two planes are one surface when every point of either inside the box lies within `tol` of
//! the other. The points of plane `B` inside the box lie in the hull of the box's corners
//! dropped onto `B`, and the distance to plane `A` is affine on `B`, so it is largest at one of
//! those eight points: `|(c - p)·n - ((c - q)·m)(m·n)|` for a corner `c`, `p` and `n` the point
//! and unit normal of `A`, `q` and `m` those of `B`.
//!
//! **Rounding.** The plane test counts its rounding, `gamma(27) (|c - p| + |c - q|)`, and adds it
//! before the comparison, so a pair is one surface only when every corner surely lies within
//! `tol`. The count: each normal is divided by its largest coordinate before it is squared (so
//! no finite length overflows or underflows) and made unit, within `gamma(5)` of the exact unit
//! normal; `c - p` rounds once in each coordinate, so `(c - p)·n` is within `gamma(9) |c - p|`;
//! likewise `(c - q)·m` within `gamma(9) |c - q|`, `m·n` (at most 1 in size) within
//! `gamma(13)`, their product within `gamma(23) |c - q|`, and the difference adds one rounding
//! of each, `gamma(24)` in all; the lengths and the sum in the comparison add three more. The rounding grows with the
//! distance from each plane's given point to the box: a plane given by a point far from the
//! faces (the foot of the world origin) is known there only to that. The cone, sphere and torus comparisons are the boolean's, which compare
//! their computed values with `tol` as they come; their rounding is a few units in the last
//! place of the coordinates and the box's diagonal.
//!
//! Deviations: not upstream. No recursion.

use crate::error::{Result, SolidError};
use crate::geom::axis2_placement::Axis2Placement;
use crate::geom::extent3d::Extent3d;
use crate::math::det;
use crate::nurbs::math::gamma;
use crate::surface::surface::p8::{balls_agree, coaxial_cones_agree, tori_agree};
use crate::Vec3;

const OP: &str = "query::same_surface";

/// An analytic surface by its parameters. Directions need not be unit; they must be finite
/// and not zero.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Analytic {
    /// The plane through `point` with normal `normal` (either way round).
    Plane {
        /// A point of the plane.
        point: Vec3,
        /// Its normal.
        normal: Vec3,
    },
    /// The cylinder of radius `radius` about the line through `origin` along `axis`.
    Cylinder {
        /// A point of the axis.
        origin: Vec3,
        /// The axis's direction (either way round).
        axis: Vec3,
        /// The radius.
        radius: f64,
    },
    /// The cone with apex `apex`, axis `axis` pointing into the cone, and half-angle
    /// `half_angle` (radians, below a right angle in size).
    Cone {
        /// The apex.
        apex: Vec3,
        /// The axis, pointing into the cone.
        axis: Vec3,
        /// The half-angle, in radians.
        half_angle: f64,
    },
    /// The sphere of radius `radius` about `centre`.
    Sphere {
        /// The centre.
        centre: Vec3,
        /// The radius.
        radius: f64,
    },
    /// The torus about the line through `centre` along `axis`: its ring (major) and tube
    /// (minor) radii.
    Torus {
        /// The centre of the ring.
        centre: Vec3,
        /// The axis (either way round).
        axis: Vec3,
        /// The ring's radius.
        major: f64,
        /// The tube's radius.
        minor: f64,
    },
}

/// What [`same_surface`] compares a surface as (module notes).
enum Kind {
    Plane {
        point: Vec3,
        normal: Vec3,
    },
    /// A cone's axis placement, its radius at the placement's origin and its slope.
    Cone(Axis2Placement, f64, f64),
    /// A sphere's centre and radius.
    Ball(Vec3, f64),
    /// A torus's placement and its major and minor radii.
    Torus(Axis2Placement, f64, f64),
}

/// Whether `a` and `b` are one surface within `tol` inside `region` (module notes): cones,
/// spheres and tori by the definitions [`crate::surface::surface::Surface::same_analytic_surface`] compares, planes when
/// every point of either inside the box surely lies within `tol` of the other.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for a `tol` that is negative or not finite, a box that is
/// empty, not finite or of no extent, a number of either surface that is not finite, a
/// direction of zero length, or a cone's half-angle of a right angle or more in size.
pub fn same_surface(a: &Analytic, b: &Analytic, tol: f64, region: &Extent3d) -> Result<bool> {
    if !(tol.is_finite() && tol >= 0.0) {
        return Err(SolidError::invalid_input(
            OP,
            "a tolerance that is negative or not finite",
        ));
    }
    let (lo, hi) = (region.min(), region.max());
    let finite = |v: Vec3| v.x.is_finite() && v.y.is_finite() && v.z.is_finite();
    let reach = region.size().length();
    if !(finite(lo) && finite(hi) && lo.x <= hi.x && lo.y <= hi.y && lo.z <= hi.z)
        || !(reach.is_finite() && reach > 0.0)
    {
        return Err(SolidError::invalid_input(
            OP,
            "a box that is empty, not finite or of no extent",
        ));
    }
    let (ka, kb) = (kind(a, tol)?, kind(b, tol)?);
    if a == b {
        return Ok(true);
    }
    // the point of an axis through `origin` along `z` nearest the box's middle, and how far
    // along `z` it lies from `origin`
    let middle = region.mid();
    let near_middle = |p: &Axis2Placement| {
        let along = (middle - p.origin()).dot(p.z_axis());
        (
            Axis2Placement::from_stored(p.origin() + p.z_axis() * along, p.x_axis(), p.y_axis()),
            along,
        )
    };
    // the farthest corner of the box from `centre`
    let farthest = |centre: Vec3| {
        region
            .corners()
            .iter()
            .map(|&c| (c - centre).length())
            .fold(0.0, f64::max)
    };
    Ok(match (ka, kb) {
        (
            Kind::Plane {
                point: p,
                normal: n,
            },
            Kind::Plane {
                point: q,
                normal: m,
            },
        ) => planes_agree((p, n), (q, m), tol, region),
        (Kind::Cone(pa, ra, sa), Kind::Cone(pb, rb, sb)) => {
            let ((pa, ta), (pb, tb)) = (near_middle(&pa), near_middle(&pb));
            let (ra, rb) = (ra + sa * ta, rb + sb * tb);
            coaxial_cones_agree((&pa, ra, sa), (&pb, rb, sb), tol, region) == Some(true)
        }
        (Kind::Ball(c, r), Kind::Ball(d, s)) => balls_agree((c, r), (d, s), tol),
        (Kind::Torus(pa, ra, ta), Kind::Torus(pb, rb, tb)) => {
            let reach = farthest(pa.origin()).max(farthest(pb.origin()));
            tori_agree((&pa, ra, ta), (&pb, rb, tb), tol, reach)
        }
        _ => false,
    })
}

/// Whether every point of either plane inside `region` surely lies within `tol` of the other
/// (module notes).
fn planes_agree(a: (Vec3, Vec3), b: (Vec3, Vec3), tol: f64, region: &Extent3d) -> bool {
    // the farthest the points of `on` inside the box lie from `from`, with its rounding
    let within = |from: (Vec3, Vec3), on: (Vec3, Vec3)| {
        let ((p, n), (q, m)) = (from, on);
        region.corners().iter().all(|&c| {
            let (to_p, to_q) = (c - p, c - q);
            let gap = (to_p.dot(n) - to_q.dot(m) * m.dot(n)).abs();
            gap + gamma(27) * (to_p.length() + to_q.length()) <= tol
        })
    };
    within(a, b) && within(b, a)
}

/// What `s` is compared as, its numbers checked and its directions made unit.
fn kind(s: &Analytic, tol: f64) -> Result<Kind> {
    let finite = |v: Vec3| v.x.is_finite() && v.y.is_finite() && v.z.is_finite();
    let bad = || SolidError::invalid_input(OP, "a surface number that is not finite");
    let at = |v: Vec3| if finite(v) { Ok(v) } else { Err(bad()) };
    let num = |x: f64| if x.is_finite() { Ok(x) } else { Err(bad()) };
    // scaled before squaring, so a direction of any finite length is made unit
    let dir = |v: Vec3| match at(v)?.length_and_unit() {
        Some((_, unit)) => Ok(unit),
        None => Err(SolidError::invalid_input(OP, "a direction of zero length")),
    };
    // the placement whose Z axis is the line through `origin` along `axis`
    let line = |origin: Vec3, axis: Vec3| -> Result<Axis2Placement> {
        let [_, y, z] = dir(axis)?.make_unit_ortho_vectors(None)?;
        Ok(Axis2Placement::from_stored(at(origin)?, y, z))
    };
    Ok(match *s {
        Analytic::Plane { point, normal } => Kind::Plane {
            point: at(point)?,
            normal: dir(normal)?,
        },
        Analytic::Cylinder {
            origin,
            axis,
            radius,
        } => Kind::Cone(line(origin, axis)?, num(radius)?, 0.0),
        Analytic::Cone {
            apex,
            axis,
            half_angle,
        } => {
            if num(half_angle)?.abs() >= core::f64::consts::FRAC_PI_2 {
                return Err(SolidError::invalid_input(
                    OP,
                    "a cone's half-angle of a right angle or more",
                ));
            }
            Kind::Cone(line(apex, axis)?, 0.0, det::tan(half_angle))
        }
        Analytic::Sphere { centre, radius } => Kind::Ball(at(centre)?, num(radius)?),
        Analytic::Torus {
            centre,
            axis,
            major,
            minor,
        } => {
            let (major, minor) = (num(major)?, num(minor)?);
            let placement = line(centre, axis)?;
            if major.abs() <= tol {
                Kind::Ball(placement.origin(), minor)
            } else {
                Kind::Torus(placement, major, minor)
            }
        }
    })
}

#[cfg(test)]
#[path = "same_surface_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
