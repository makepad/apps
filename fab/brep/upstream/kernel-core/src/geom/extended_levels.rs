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
    /// A torus with its axis: the levels are where each line truly meets it (up to four), not the
    /// span of its bounding sphere that [`Carried::Torus`] gives.
    TorusAbout {
        /// The centre.
        center: Point3,
        /// The axis direction (unit).
        axis: Vec3,
        /// The distance from the centre to the middle of the tube.
        major: f64,
        /// The tube's radius.
        minor: f64,
    },
}

/// The value of the polynomial with coefficients `c` (lowest degree first) at `t`, and the sum of
/// the sizes of its terms there (what its rounding error is measured against).
fn evaluate(c: &[f64], t: f64) -> (f64, f64) {
    c.iter()
        .rev()
        .fold((0.0, 0.0), |(v, m), k| (v * t + k, m * t.abs() + k.abs()))
}

/// The real roots of the polynomial with coefficients `c` (lowest degree first), sorted, a double
/// root once: between two roots of the derivative lies at most one root, so each is bracketed and
/// bisected; a derivative root where the polynomial is zero to its rounding is a double root.
fn real_roots(c: &[f64]) -> Vec<f64> {
    let top = c.iter().fold(0.0_f64, |m, k| m.max(k.abs()));
    let degree = c.iter().rposition(|k| k.abs() > 1e-14 * top);
    let Some(degree) = degree.filter(|_| top > 0.0) else {
        return Vec::new();
    };
    let Some(c) = c.get(..=degree) else {
        return Vec::new();
    };
    match c {
        [_] => return Vec::new(),
        [c0, c1] => return vec![-c0 / c1],
        [c0, c1, c2] => {
            let disc = c1 * c1 - 4.0 * c2 * c0;
            if disc < -1e-14 * c1 * c1 {
                return Vec::new();
            }
            let root = disc.max(0.0).sqrt();
            let q = -0.5 * (c1 + c1.signum() * root);
            let mut out = if q == 0.0 {
                vec![0.0]
            } else {
                vec![q / c2, c0 / q]
            };
            out.sort_by(f64::total_cmp);
            out.dedup_by(|p, q| (*p - *q).abs() <= 1e-12 * (1.0 + p.abs()));
            return out;
        }
        _ => {}
    }
    let derivative: Vec<f64> = c
        .iter()
        .enumerate()
        .skip(1)
        .map(|(i, k)| k * i as f64)
        .collect();
    let critical = real_roots(&derivative);
    let Some((lead, rest)) = c.split_last() else {
        return Vec::new();
    };
    let bound = 1.0 + rest.iter().fold(0.0_f64, |m, k| m.max((k / lead).abs()));
    let mut edges = vec![-bound];
    edges.extend(critical.iter().copied().filter(|x| x.abs() < bound));
    edges.push(bound);
    let mut out = Vec::new();
    for x in critical.iter().copied() {
        let (v, size) = evaluate(c, x);
        if v.abs() <= 1e-12 * size {
            out.push(x);
        }
    }
    for pair in edges.windows(2) {
        let &[mut lo, mut hi] = pair else { continue };
        let (flo, fhi) = (evaluate(c, lo).0, evaluate(c, hi).0);
        if flo == 0.0 || fhi == 0.0 || (flo < 0.0) == (fhi < 0.0) {
            continue;
        }
        for _ in 0..200 {
            let mid = 0.5 * (lo + hi);
            if mid == lo || mid == hi {
                break;
            }
            if (evaluate(c, mid).0 < 0.0) == (flo < 0.0) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        out.push(0.5 * (lo + hi));
    }
    out.sort_by(f64::total_cmp);
    out.dedup_by(|p, q| (*p - *q).abs() <= 1e-9 * (1.0 + p.abs()));
    out
}

/// The levels along the unit `n` where the line from `w` (relative to the torus's centre) meets the
/// torus about the unit `axis` with the radii `major` and `minor`: the roots of
/// `(|P|^2 + R^2 - r^2)^2 = 4 R^2 (|P|^2 - (P . axis)^2)` for `P = w + t n`.
fn torus_roots(w: Vec3, n: Vec3, axis: Vec3, major: f64, minor: f64, out: &mut Vec<f64>) {
    let (s, p, m) = (w.dot(n), w.dot(axis), n.dot(axis));
    let a0 = w.dot(w) + major * major - minor * minor;
    let r4 = 4.0 * major * major;
    let c = [
        a0 * a0 - r4 * (w.dot(w) - p * p),
        4.0 * s * a0 - 2.0 * r4 * (s - p * m),
        4.0 * s * s + 2.0 * a0 - r4 * (1.0 - m * m),
        4.0 * s,
        1.0,
    ];
    out.extend(real_roots(&c));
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
/// `surface` carried on without end, at most (a [`Carried::Torus`]: the span of its bounding sphere,
/// which holds every meeting; a [`Carried::TorusAbout`]: the meetings themselves): where an extrusion over those points must run to reach it. `None`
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
            // A lemon's ring radius is negative; its bounding sphere is no wider than its size's.
            let major = major.abs();
            let h = (center - plane_origin).dot(n);
            out.extend([h - major - minor, h + major + minor]);
        }
        Carried::TorusAbout {
            center,
            axis,
            major,
            minor,
        } => {
            for q in points {
                torus_roots(*q - center, n, axis, major, minor, &mut out);
            }
        }
    }
    out.retain(|t| t.is_finite());
    Some(out)
}

#[cfg(test)]
#[path = "extended_levels_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
