//! Where the lines along a plane's normal meet a surface carried on without end (a plane, or a
//! cylinder, cone, sphere or torus along its own surface): how far an extrusion over a
//! profile's points must run to reach the To face it ends on, even where that surface lies
//! farther along than the face's own body does.

use crate::geom::vector3d::{Point3, Vec3};
use crate::math::det;

/// A surface carried on without end, as a face's analytic surface gives it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Carried {
    /// A plane: a point on it and its normal (unit).
    Plane {
        /// A point on the plane.
        point: Point3,
        /// The plane's normal (unit).
        normal: Vec3,
    },
    /// A cylinder: a point on its axis, the axis (unit) and the radius.
    Cylinder {
        /// A point on the axis.
        origin: Point3,
        /// The axis direction (unit).
        axis: Vec3,
        /// The radius.
        radius: f64,
    },
    /// A cone: its apex, the axis (unit) and the half angle (radians).
    Cone {
        /// The apex.
        apex: Point3,
        /// The axis direction (unit).
        axis: Vec3,
        /// The angle between the axis and each line of the cone (radians).
        half_angle: f64,
    },
    /// A sphere.
    Sphere {
        /// The centre.
        center: Point3,
        /// The radius.
        radius: f64,
    },
    /// A torus: the centre and the radii.
    Torus {
        /// The centre.
        center: Point3,
        /// The distance from the centre to the middle of the tube.
        major: f64,
        /// The tube's radius.
        minor: f64,
    },
}

/// The roots `t` of `a t^2 + 2 b t + c`, pushed on `out`. `a` is a product of unit directions, so
/// it is a pure number and is judged against rounding alone; `b` and `c` carry lengths and are
/// never compared with it. A vanishing `a` leaves a line.
fn roots(a: f64, b: f64, c: f64, out: &mut Vec<f64>) {
    if a.abs() <= 16.0 * f64::EPSILON {
        if b != 0.0 {
            out.push(-c / (2.0 * b));
        }
        return;
    }
    let disc = b * b - a * c;
    if disc >= 0.0 {
        // The root of larger size first, the other from the product `c / a` of the two, so
        // neither is lost to cancellation.
        let q = -(b + b.signum() * disc.sqrt());
        if q == 0.0 {
            out.push(0.0);
        } else {
            out.extend([q / a, c / q]);
        }
    }
}

/// The levels `t` along the unit normal of the plane through `plane_origin` spanned by `plane_x`
/// and `plane_y` where the line through each of `points` (in that plane) along the normal meets
/// `surface` carried on without end, at most (a torus: the span of its bounding sphere, which
/// holds every meeting): where an extrusion over those points must run to reach it. `None`
/// for axes that do not span a plane.
#[must_use]
pub fn extended_levels(
    surface: &Carried,
    plane_origin: Point3,
    plane_x: Vec3,
    plane_y: Vec3,
    points: &[Point3],
) -> Option<Vec<f64>> {
    let n = plane_x.cross(plane_y).unitize().ok()?;
    let mut out = Vec::new();
    match *surface {
        Carried::Plane { point, normal } => {
            let across = n.dot(normal);
            if across != 0.0 {
                for q in points {
                    out.push((point - *q).dot(normal) / across);
                }
            }
        }
        Carried::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let u = n - axis * n.dot(axis);
            for q in points {
                let w = *q - origin;
                let v = w - axis * w.dot(axis);
                roots(u.dot(u), u.dot(v), v.dot(v) - radius * radius, &mut out);
            }
        }
        Carried::Cone {
            apex,
            axis,
            half_angle,
        } => {
            let c2 = det::powi(det::cos(half_angle), 2);
            for q in points {
                let w = *q - apex;
                roots(
                    det::powi(n.dot(axis), 2) - c2,
                    w.dot(axis) * n.dot(axis) - c2 * w.dot(n),
                    det::powi(w.dot(axis), 2) - c2 * w.dot(w),
                    &mut out,
                );
            }
        }
        Carried::Sphere { center, radius } => {
            for q in points {
                let w = *q - center;
                roots(1.0, w.dot(n), w.dot(w) - radius * radius, &mut out);
            }
        }
        Carried::Torus {
            center,
            major,
            minor,
        } => {
            let h = (center - plane_origin).dot(n);
            out.extend([h - major - minor, h + major + minor]);
        }
    }
    out.retain(|t| t.is_finite());
    Some(out)
}

#[cfg(test)]
#[path = "extended_levels_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
