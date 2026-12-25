//! The circles and rulings of a cylinder that a gap in its face closes over.

use std::f64::consts::TAU;

use crate::geom::geom_utility::p1::line_coplanar_circle_intersect;
use crate::geom::geom_utility::p2::{intersect_two_planes, PlanesIntersection};
use crate::math::{det, Vec3};

/// A cylinder: a point of its axis, its unit axis and its radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cylinder {
    /// A point of the axis.
    pub origin: Vec3,
    /// The unit axis.
    pub axis: Vec3,
    /// The radius.
    pub radius: f64,
}

impl Cylinder {
    /// How far `p` lies along the axis from [`Cylinder::origin`].
    #[must_use]
    pub fn height(&self, p: Vec3) -> f64 {
        (p - self.origin).dot(self.axis)
    }

    /// The point of the axis level with `p`.
    #[must_use]
    pub fn centre_at(&self, p: Vec3) -> Vec3 {
        self.origin + self.axis * self.height(p)
    }

    /// The circle frame at `p`: `x_axis` radial to `p`, `y_axis` the axis crossed with it.
    #[must_use]
    pub fn frame_at(&self, p: Vec3) -> (Vec3, Vec3) {
        let radial = p - self.centre_at(p);
        let x_axis = radial * (1.0 / radial.length());
        (x_axis, self.axis.cross(x_axis))
    }

    /// Whether `p` lies within `tol` of the cylinder's circle at `height`.
    #[must_use]
    pub fn on_circle(&self, p: Vec3, height: f64, tol: f64) -> bool {
        (self.height(p) - height).abs() <= tol
            && ((p - self.centre_at(p)).length() - self.radius).abs() <= tol
    }

    /// Whether the circle of centre `origin`, frame `x_axis` and `y_axis` and `radius` is this
    /// cylinder's circle at `height` within `tol` (a tilt `s` moves its rim `radius * s`).
    #[must_use]
    pub fn is_circle_at(
        &self,
        origin: Vec3,
        x_axis: Vec3,
        y_axis: Vec3,
        radius: f64,
        height: f64,
        tol: f64,
    ) -> bool {
        x_axis.cross(y_axis).cross(self.axis).length() <= tol / radius.max(1.0)
            && (origin - self.centre_at(origin)).length() <= tol
            && (self.height(origin) - height).abs() <= tol
            && (radius - self.radius).abs() <= tol
    }

    /// Whether `p` and `q` lie on one circle of the cylinder's: the same height within `tol`.
    #[must_use]
    pub fn same_circle(&self, p: Vec3, q: Vec3, tol: f64) -> bool {
        (self.height(p) - self.height(q)).abs() <= tol
    }

    /// Whether the line from `start` to `end` runs along the axis within `tol`, as a ruling does.
    #[must_use]
    pub fn is_ruling(&self, start: Vec3, end: Vec3, tol: f64) -> bool {
        (end - start).cross(self.axis).length() <= tol
    }

    /// The centre of the circle where the plane `normal · x = d`, square to the axis, cuts the
    /// cylinder, when `a` and `b` both lie on that circle within `tol`.
    #[must_use]
    pub fn plane_circle(&self, normal: Vec3, d: f64, a: Vec3, b: Vec3, tol: f64) -> Option<Vec3> {
        let across = normal.dot(self.axis);
        if normal.cross(self.axis).length() * self.radius > tol || across == 0.0 {
            return None;
        }
        let c = self.origin + self.axis * ((d - normal.dot(self.origin)) / across);
        let on = |p: Vec3| {
            (p.distance(c) - self.radius).abs() <= tol && (normal.dot(p) - d).abs() <= tol
        };
        (on(a) && on(b)).then_some(c)
    }
    /// Whether `other` is this cylinder: the same radius and axis within `tol`, a tilt counted at
    /// the rim (`|a × b| · radius <= tol`).
    #[must_use]
    pub fn same_cylinder(&self, other: &Cylinder, tol: f64) -> bool {
        let across = other.origin - self.origin;
        (self.radius - other.radius).abs() <= tol
            && self.axis.cross(other.axis).length() * self.radius <= tol
            && (across - self.axis * across.dot(self.axis)).length() <= tol
    }

    /// Whether `p` lies within `tol` of the cylinder's wall: its distance from the axis is the radius.
    #[must_use]
    pub fn on_wall(&self, p: Vec3, tol: f64) -> bool {
        ((p - self.centre_at(p)).length() - self.radius).abs() <= tol
    }

    /// Whether the line from `a` to `b` is a ruling: `|(b − a) × axis| <= tol`.
    #[must_use]
    pub fn runs_along_axis(&self, a: Vec3, b: Vec3, tol: f64) -> bool {
        (b - a).cross(self.axis).length() <= tol
    }

    /// Where the line `p0 + u·t` (`u` unit) meets the cylinder; empty when it misses or runs along
    /// it (`tol` is a length: `|u × axis| · radius <= tol`).
    #[must_use]
    pub fn line_hits(&self, p0: Vec3, u: Vec3, tol: f64) -> Vec<Vec3> {
        if (u - self.axis * u.dot(self.axis)).length() * self.radius <= tol {
            return Vec::new();
        }
        // The line and the cylinder's circle, both seen along the axis.
        let mut ts =
            line_coplanar_circle_intersect(p0, u, self.origin, self.axis, self.radius, tol)
                .unwrap_or_default();
        ts.sort_by(f64::total_cmp);
        ts.into_iter().map(|t| p0 + u * t).collect()
    }

    /// The centre and outward side of an edge from `a` to `b` round the cylinder, its samples `pts`
    /// and `b` on the circle at `a`'s height within `tol`; the side is the middle sample's.
    #[must_use]
    pub fn round_side(&self, pts: &[Vec3], a: Vec3, b: Vec3, tol: f64) -> Option<(Vec3, Vec3)> {
        let h = self.height(a);
        let on = |p: Vec3| (self.height(p) - h).abs() <= tol && self.on_wall(p, tol);
        let mid = *pts.get(pts.len() / 2)?;
        (pts.iter().all(|p| on(*p)) && (self.height(b) - h).abs() <= tol)
            .then(|| (self.centre_at(a), mid - (a + b) * 0.5))
    }

    /// The section of the cylinder by the plane through `a` and `b` with normal `n`, from `a`
    /// to `b` (both on the cylinder and the plane), exactly: an elliptic arc as a rational
    /// quadratic (t from 0 to 1). `None` for a ruling, a circle's half or more, or a plane along
    /// the axis.
    #[must_use]
    pub fn plane_section(
        &self,
        n: Vec3,
        a: Vec3,
        b: Vec3,
        tol: f64,
    ) -> Option<super::cone_gap::ConicArc> {
        if self.runs_along_axis(a, b, tol) {
            return None;
        }
        let off = |p: Vec3| {
            let w = p - self.origin;
            w - self.axis * w.dot(self.axis)
        };
        super::cone_gap::conic_arc(
            |p| off(p).dot(off(p)) - self.radius * self.radius,
            |p| off(p) * 2.0,
            |p, t| self.on_wall(p, t),
            n,
            a,
            b,
            tol,
        )
    }
}

/// The line where planes `n1·x = d1` and `n2·x = d2` (unit normals) meet: a point and its unit
/// direction; `None` when `|n1 × n2| <= parallel_sine`, a sine, not a length.
#[must_use]
pub fn plane_pair_line(
    n1: Vec3,
    d1: f64,
    n2: Vec3,
    d2: f64,
    parallel_sine: f64,
) -> Option<(Vec3, Vec3)> {
    if n1.cross(n2).length() <= parallel_sine {
        return None;
    }
    match intersect_two_planes(n1 * d1, n1, n2 * d2, n2).ok()? {
        PlanesIntersection::Line { point, direction } => Some((point, direction)),
        PlanesIntersection::Parallel { .. } => None,
    }
}

/// An arc about a centre: from its start along `x_axis`, through `sweep` radians towards
/// `y_axis`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arc {
    /// From the centre towards the start, unit.
    pub x_axis: Vec3,
    /// A quarter turn on from `x_axis`, unit.
    pub y_axis: Vec3,
    /// The radius.
    pub radius: f64,
    /// The angle swept, in (0, 2π].
    pub sweep: f64,
}

/// The arc from `a` to `b` about `centre` in the plane normal to the unit `axis`, the way round
/// whose middle lies on the side `out` points to from the chord `a`–`b`. `None` for a radius of
/// `tol` or less, or when neither way's middle lies more than `tol` to that side. An end less
/// than `tol` along the circle from the start makes a full turn.
#[must_use]
pub fn arc_toward(a: Vec3, b: Vec3, centre: Vec3, axis: Vec3, out: Vec3, tol: f64) -> Option<Arc> {
    let radius = a.distance(centre);
    if radius.is_nan() || radius <= tol {
        return None;
    }
    let x_axis = (a - centre) * (1.0 / radius);
    let chord = (a + b) * 0.5;
    let side = out * (1.0 / out.length());
    let way = |n: Vec3| {
        let y_axis = n.cross(x_axis);
        let mut sweep = det::atan2((b - centre).dot(y_axis), (b - centre).dot(x_axis));
        // An arc length, not an angle, against the length tolerance.
        if sweep * radius <= tol {
            sweep += TAU;
        }
        let half = sweep / 2.0;
        let mid = centre + (x_axis * det::cos(half) + y_axis * det::sin(half)) * radius;
        (
            Arc {
                x_axis,
                y_axis,
                radius,
                sweep,
            },
            (mid - chord).dot(side),
        )
    };
    let (one, s1) = way(axis);
    let (other, s2) = way(axis * -1.0);
    (s1.max(s2) > tol).then_some(if s1 >= s2 { one } else { other })
}

/// The arc from `a` to `b` about `centre` whose middle lies on `mid`'s side ([`arc_toward`]).
#[must_use]
pub fn circle_arc_through(
    a: Vec3,
    mid: Vec3,
    b: Vec3,
    centre: Vec3,
    axis: Vec3,
    tol: f64,
) -> Option<Arc> {
    arc_toward(a, b, centre, axis, mid - (a + b) * 0.5, tol)
}

#[cfg(test)]
#[path = "cylinder_circle_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
