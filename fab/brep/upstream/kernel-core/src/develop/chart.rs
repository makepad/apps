//! A developable surface's chart: the closed-form map that lays a plane, a right circular
//! cylinder or a right circular cone flat at a depth along its normal, keeping every length
//! (an isometry of its neutral surface).
//!
//! The three closed forms, from the source's (u, v) to the flat's (x, y):
//! - a plane is laid by its linear map `(u, v) -> u a + v b`, with `a` the length of its first
//!   axis along the flat's x and `b` the second axis in the flat's frame;
//! - a right circular cylinder of radius R is laid at depth d as `(R + d) u`, `v`: the flat is
//!   the neutral cylinder of radius `R + d` unrolled, so the angle u becomes a length;
//! - a right circular cone of half angle α is laid as a sector about the flat's origin: its
//!   neutral cone's slant distance from the apex, `rho = (r(v) + d cos α) / |sin α|`, is the
//!   radius, and the angle `-u sin α` the sector's angle (`r(v) = r0 + v tan α`).
//!
//! The flat's orientation is the source's: `det J > 0`, so the source's natural normal
//! `S_u × S_v` lies along the flat's `+z`. Every chart is an isometry of the neutral surface at
//! depth `d` along its natural normal, so the first fundamental form is kept (Theorema
//! Egregium: a developable surface's offset is developable with the same rulings).
//!
//! Exact images: on a plane and a cylinder a straight parameter segment maps to a line and a
//! `Curve2` by its (weighted) control points, since the chart is linear. On a cone a segment of
//! one u (a ruling) maps to a line through the flat's origin, a segment of one v (a parallel) to
//! a circular arc about it; any other segment on a cone has no exact image here
//! ([`DevelopFailure::NoExactImage`]).
//!
//! Refused: a sphere, a ball patch and a torus (their Gaussian curvature is not zero), any other
//! surface kind (the certified class's), and every input the closed forms cannot take: a
//! non-finite number, a radius or a neutral radius not above 0, a half angle outside `(0, π/2)`,
//! a plane whose axes span no area, a frame that is not orthonormal, a point behind the source
//! cone's apex (`BehindApex`), and a point past the neutral surface's apex or axis (`PastApex`).
//!
//! Upstream: none (not in SMLib). The closed forms are the classical developments of the
//! references below.
//!
//! References: M. P. do Carmo, *Differential Geometry of Curves and Surfaces* (1976), §4-2
//! (isometries and developable surfaces), §3-3 (the Gaussian curvature of a sphere and a
//! torus).
//!
//! | Rust                       | Upstream |
//! |----------------------------|----------|
//! | [`Chart::of`]              | (none)   |
//! | [`Chart::point`]           | (none)   |
//! | [`Chart::jacobian`]        | (none)   |
//! | [`Chart::param`]           | (none)   |
//! | [`Chart::normal`]          | (none)   |
//! | [`Chart::lift`]            | (none)   |
//! | [`Chart::segment`]         | (none)   |
//! | [`Chart::curve2`]          | (none)   |
//! | [`Chart::curve_points_bound`] | (none) |
//!
//! Deviations: no upstream counterpart. No recursion.

#![allow(clippy::neg_cmp_op_on_partial_ord)] // NaN-refusing comparisons, kept as written

use crate::develop::DevelopFailure;
use crate::eval::{Curve2, Frame, Surface};
use crate::math::{det, Point2, Point3, Vec2, Vec3, HALF_PI, TWO_PI};
use crate::nurbs::math::gamma;
use crate::prism::profile::{frame_is_orthonormal, Seg2};
use crate::{Result, SolidError};

const OP: &str = "develop::chart";

/// A developable surface's chart at a depth along its natural normal: the flat map of its
/// neutral surface (the surface offset by the depth), built in closed form. See the module
/// header for the three forms and the exact images.
#[derive(Clone, Debug, PartialEq)]
pub struct Chart {
    surface: Surface,
    depth: f64,
    form: Form,
}

/// The closed form of one kind of chart, with the source's placement it needs.
#[derive(Clone, Debug, PartialEq)]
enum Form {
    /// `chart(u, v) = u a + v b`; `origin`, `u_axis`, `v_axis` the plane's S, `normal` its unit
    /// normal.
    Plane {
        origin: Point3,
        u_axis: Vec3,
        v_axis: Vec3,
        normal: Vec3,
        a: Vec2,
        b: Vec2,
    },
    /// The cylinder's frame `o, x, y, z = x × y`, its radius R and the neutral radius `R + depth`.
    Cylinder {
        o: Point3,
        x: Vec3,
        y: Vec3,
        z: Vec3,
        radius: f64,
        neutral: f64,
    },
    /// The cone's frame `o, x, y, z = x × y`, its radius `r0` at v = 0, and the sine, cosine and
    /// tangent of its signed half angle α.
    Cone {
        o: Point3,
        x: Vec3,
        y: Vec3,
        z: Vec3,
        r0: f64,
        sin: f64,
        cos: f64,
        tan: f64,
    },
}

fn fail(failure: DevelopFailure) -> SolidError {
    SolidError::develop(OP, failure)
}

fn not_developable(curvature: f64) -> SolidError {
    fail(DevelopFailure::NotDevelopable { curvature })
}

/// The point of three finite coordinates, or `NotFinite`.
fn finite3(p: [f64; 3]) -> Result<Point3> {
    if p.iter().all(|c| c.is_finite()) {
        Ok(Vec3::from_array(p))
    } else {
        Err(fail(DevelopFailure::NotFinite))
    }
}

/// A parameter pair (or a planar point) of two finite coordinates, or `NotFinite`.
fn finite2(p: [f64; 2]) -> Result<[f64; 2]> {
    let [x, y] = p;
    if x.is_finite() && y.is_finite() {
        Ok(p)
    } else {
        Err(fail(DevelopFailure::NotFinite))
    }
}

/// The origin and the orthonormal frame's `x`, `y`, `z = x × y`, or `FrameNotOrthonormal`.
fn frame_axes(frame: &Frame) -> Result<(Point3, Vec3, Vec3, Vec3)> {
    if !frame_is_orthonormal(frame) {
        return Err(fail(DevelopFailure::FrameNotOrthonormal));
    }
    let o = Vec3::from_array(frame.origin);
    let x = Vec3::from_array(frame.x_axis);
    let y = Vec3::from_array(frame.y_axis);
    Ok((o, x, y, x.cross(y)))
}

/// The chart of a plane whose first axis is `u_axis` and second `v_axis` from `origin`.
fn plane_form(origin: Point3, u_axis: Vec3, v_axis: Vec3) -> Result<Form> {
    let lu = u_axis.length();
    let w = u_axis.cross(v_axis);
    let area = w.length();
    if !(lu > 0.0 && area > 0.0) {
        return Err(fail(DevelopFailure::DegenerateAxes));
    }
    let normal = w / area;
    let e1 = u_axis / lu;
    let e2 = normal.cross(e1);
    Ok(Form::Plane {
        origin,
        u_axis,
        v_axis,
        normal,
        a: Vec2::new(lu, 0.0),
        b: Vec2::new(v_axis.dot(e1), v_axis.dot(e2)),
    })
}

/// A cone's radius at `v`, `r0 + v tan α`, refused behind its apex (`r < 0`: `BehindApex`).
fn cone_radius(r0: f64, tan: f64, v: f64) -> Result<f64> {
    let r = r0 + v * tan;
    if !(r >= 0.0) {
        return Err(fail(DevelopFailure::BehindApex { radius: r }));
    }
    Ok(r)
}

/// The flat distance from the apex `rho`, and the sine and cosine of the flat angle `-u sin α`,
/// of the neutral cone at (u, v): `rho = (r(v) + depth cos α) / |sin α|`. Refused when the
/// neutral radius is below 0 (the neutral surface reaches past its apex). A neutral radius of
/// exactly 0 is the apex, the origin of the flat.
fn cone_polar(
    r0: f64,
    sin: f64,
    cos: f64,
    tan: f64,
    depth: f64,
    u: f64,
    v: f64,
) -> Result<(f64, f64, f64)> {
    let r = cone_radius(r0, tan, v)?;
    let rd = r + depth * cos;
    if !(rd >= 0.0) {
        return Err(fail(DevelopFailure::PastApex { radius: rd }));
    }
    let (s, c) = det::sin_cos(-u * sin);
    Ok((rd / sin.abs(), s, c))
}

impl Chart {
    /// The chart of `surface` at `depth` along its natural normal. Refuses a surface that does
    /// not lie flat (a sphere, a ball patch, a torus), one outside the exact class, and every
    /// input the closed form cannot take (see the module header).
    ///
    /// # Errors
    ///
    /// [`DevelopFailure`] through [`SolidError::develop_failure`]: `NotFinite` for a depth or a
    /// number not finite; `NotDevelopable` for a sphere, a ball patch or a torus; `NotExactClass`
    /// for any other kind; `DegenerateAxes` for a plane with no area; `FrameNotOrthonormal`;
    /// `Radius` and `NeutralRadius` for a cylinder; `HalfAngle` for a cone.
    pub fn of(surface: &Surface, depth: f64) -> Result<Chart> {
        if !depth.is_finite() {
            return Err(fail(DevelopFailure::NotFinite));
        }
        let form = match surface {
            Surface::Plane {
                origin,
                u_axis,
                v_axis,
            } => plane_form(finite3(*origin)?, finite3(*u_axis)?, finite3(*v_axis)?)?,
            Surface::PlaneThrough {
                origin,
                u_point,
                v_point,
            } => {
                let o = finite3(*origin)?;
                let p = finite3(*u_point)?;
                let q = finite3(*v_point)?;
                plane_form(o, p - o, q - o)?
            }
            Surface::Cylinder { frame, radius } => {
                let (o, x, y, z) = frame_axes(frame)?;
                if !radius.is_finite() {
                    return Err(fail(DevelopFailure::NotFinite));
                }
                let radius = *radius;
                if !(radius > 0.0) {
                    return Err(fail(DevelopFailure::Radius { radius }));
                }
                let neutral = radius + depth;
                if !(neutral > 0.0) {
                    return Err(fail(DevelopFailure::NeutralRadius { radius: neutral }));
                }
                Form::Cylinder {
                    o,
                    x,
                    y,
                    z,
                    radius,
                    neutral,
                }
            }
            Surface::Cone {
                frame,
                radius_at_origin,
                half_angle,
            } => {
                let (o, x, y, z) = frame_axes(frame)?;
                if !(radius_at_origin.is_finite() && half_angle.is_finite()) {
                    return Err(fail(DevelopFailure::NotFinite));
                }
                let alpha = *half_angle;
                if !(alpha.abs() > 0.0 && alpha.abs() < HALF_PI) {
                    return Err(fail(DevelopFailure::HalfAngle { half_angle: alpha }));
                }
                let (sin, cos) = det::sin_cos(alpha);
                Form::Cone {
                    o,
                    x,
                    y,
                    z,
                    r0: *radius_at_origin,
                    sin,
                    cos,
                    tan: det::tan(alpha),
                }
            }
            // Gauss's curvature of a sphere of radius R is 1/R² (do Carmo §3-3); a torus's is
            // cos w / (r (R + r cos w)), at its outer equator (w = 0): 1/(r (R + r)).
            Surface::Sphere { radius, .. } | Surface::BallPatch { radius, .. } => {
                return Err(not_developable(1.0 / (*radius * *radius)));
            }
            Surface::Torus {
                major_radius,
                minor_radius,
                ..
            } => {
                return Err(not_developable(
                    1.0 / (*minor_radius * (*major_radius + *minor_radius)),
                ));
            }
            // No closed-form chart: the certified class's.
            Surface::Spline { .. }
            | Surface::RationalSpline { .. }
            | Surface::PlacedRevolution { .. } => {
                return Err(fail(DevelopFailure::NotExactClass));
            }
        };
        Ok(Chart {
            surface: surface.clone(),
            depth,
            form,
        })
    }

    /// The source surface this chart lays flat.
    #[must_use]
    pub fn surface(&self) -> &Surface {
        &self.surface
    }

    /// The depth along the natural normal at which the chart lays the surface flat.
    #[must_use]
    pub fn depth(&self) -> f64 {
        self.depth
    }

    /// The cone this chart lays flat, as (its radius at v = 0, its signed half angle); `None` for
    /// a plane or a cylinder, whose charts are linear.
    #[must_use]
    pub fn cone(&self) -> Option<(f64, f64)> {
        match self.surface {
            Surface::Cone {
                radius_at_origin,
                half_angle,
                ..
            } => Some((radius_at_origin, half_angle)),
            _ => None,
        }
    }

    /// The flat point of the source's (u, v), `chart(u, v)`.
    ///
    /// # Errors
    ///
    /// `NotFinite` for a non-finite (u, v); `BehindApex` for a cone point behind the source's apex
    /// (its radius is below 0); `PastApex` for one whose neutral radius is below 0. A neutral
    /// radius of exactly 0 is the apex, the origin; a computed radius a rounding away from 0 falls
    /// on whichever side it lands, with no slack.
    pub fn point(&self, uv: [f64; 2]) -> Result<Point2> {
        let [u, v] = finite2(uv)?;
        match &self.form {
            Form::Plane { a, b, .. } => Ok(*a * u + *b * v),
            Form::Cylinder { neutral, .. } => Ok(Vec2::new(*neutral * u, v)),
            Form::Cone {
                r0, sin, cos, tan, ..
            } => {
                let (rho, s, c) = cone_polar(*r0, *sin, *cos, *tan, self.depth, u, v)?;
                Ok(Vec2::new(rho * c, rho * s))
            }
        }
    }

    /// The partial derivatives of the chart at (u, v): `[∂chart/∂u, ∂chart/∂v]`. At a cone's
    /// apex (neutral radius exactly 0) the u derivative is zero: every angle meets there.
    ///
    /// # Errors
    ///
    /// The same refusals as [`Chart::point`].
    pub fn jacobian(&self, uv: [f64; 2]) -> Result<[Vec2; 2]> {
        let [u, v] = finite2(uv)?;
        match &self.form {
            Form::Plane { a, b, .. } => Ok([*a, *b]),
            Form::Cylinder { neutral, .. } => Ok([Vec2::new(*neutral, 0.0), Vec2::new(0.0, 1.0)]),
            Form::Cone {
                r0, sin, cos, tan, ..
            } => {
                let (rho, s, c) = cone_polar(*r0, *sin, *cos, *tan, self.depth, u, v)?;
                let du = Vec2::new(-s, c) * (-*sin * rho);
                let dv = Vec2::new(c, s) * (*tan / sin.abs());
                Ok([du, dv])
            }
        }
    }

    /// The source's (u, v) of the flat point `p`: the inverse of [`Chart::point`]. On a cone the
    /// angle is taken in the turn nearest `near_u` (the flat angle repeats every full turn of
    /// the source's angle); a plane and a cylinder ignore it.
    ///
    /// # Errors
    ///
    /// `NotFinite` for a non-finite `p` or `near_u`; `AtApex` for the cone's apex, which has no
    /// angle; `BehindApex` for a point whose source cone radius is below 0.
    pub fn param(&self, p: Point2, near_u: f64) -> Result<[f64; 2]> {
        if !(p.x.is_finite() && p.y.is_finite() && near_u.is_finite()) {
            return Err(fail(DevelopFailure::NotFinite));
        }
        match &self.form {
            Form::Plane { a, b, .. } => {
                let v = p.y / b.y;
                let u = (p.x - v * b.x) / a.x;
                Ok([u, v])
            }
            Form::Cylinder { neutral, .. } => Ok([p.x / *neutral, p.y]),
            Form::Cone {
                r0, sin, cos, tan, ..
            } => {
                let rho = det::hypot(p.x, p.y);
                if !(rho > 0.0) {
                    return Err(fail(DevelopFailure::AtApex));
                }
                let phi0 = det::atan2(p.y, p.x);
                let phi_ref = -near_u * *sin;
                let turns = ((phi_ref - phi0) / TWO_PI).round();
                let phi = phi0 + turns * TWO_PI;
                let u = -phi / *sin;
                let r = rho * sin.abs() - self.depth * *cos;
                if !(r >= 0.0) {
                    return Err(fail(DevelopFailure::BehindApex { radius: r }));
                }
                let v = (r - *r0) / *tan;
                Ok([u, v])
            }
        }
    }

    /// The unit natural normal of the source at (u, v), `S_u × S_v / |S_u × S_v|`.
    ///
    /// # Errors
    ///
    /// `NotFinite` for a non-finite (u, v).
    pub fn normal(&self, uv: [f64; 2]) -> Result<Vec3> {
        let [u, _] = finite2(uv)?;
        let (s, c) = det::sin_cos(u);
        match &self.form {
            Form::Plane { normal, .. } => Ok(*normal),
            Form::Cylinder { x, y, .. } => Ok(*x * c + *y * s),
            Form::Cone {
                x, y, z, sin, cos, ..
            } => Ok((*x * c + *y * s) * *cos - *z * *sin),
        }
    }

    /// The point of space at the source's (u, v), `depth` along its natural normal from the
    /// source (not from the neutral surface).
    ///
    /// # Errors
    ///
    /// `NotFinite` for a non-finite (u, v) or depth; `BehindApex` for a cone point whose radius
    /// is below 0; `PastApex` for one whose neutral radius is not above 0.
    pub fn lift(&self, uv: [f64; 2], depth: f64) -> Result<Point3> {
        let [u, v] = finite2(uv)?;
        if !depth.is_finite() {
            return Err(fail(DevelopFailure::NotFinite));
        }
        let (s, c) = det::sin_cos(u);
        match &self.form {
            Form::Plane {
                origin,
                u_axis,
                v_axis,
                normal,
                ..
            } => Ok(*origin + *u_axis * u + *v_axis * v + *normal * depth),
            Form::Cylinder {
                o, x, y, z, radius, ..
            } => Ok(*o + *z * v + (*x * c + *y * s) * (*radius + depth)),
            Form::Cone {
                o,
                x,
                y,
                z,
                r0,
                sin,
                cos,
                tan,
            } => {
                let r = cone_radius(*r0, *tan, v)?;
                // The lifted point's distance from the axis; below 0 it is past the apex.
                let radial = r + depth * *cos;
                if !(radial >= 0.0) {
                    return Err(fail(DevelopFailure::PastApex { radius: radial }));
                }
                let normal = (*x * c + *y * s) * *cos - *z * *sin;
                Ok(*o + *z * v + (*x * c + *y * s) * r + normal * depth)
            }
        }
    }

    /// The flat image of the straight parameter segment from `a` to `b`, exact where the chart
    /// keeps it (see the module header): a line on a plane and a cylinder, a line on a cone's
    /// ruling (one u), an arc about the flat's origin on a cone's parallel (one v). Beside it, the
    /// proved bound of each end's distance from the exact image, `[start, end]`.
    ///
    /// # Errors
    ///
    /// `NoExactImage` for a segment on a cone that is neither a ruling nor a parallel; `NotFinite`
    /// and the refusals of [`Chart::point`] for the end points.
    pub fn segment(&self, a: [f64; 2], b: [f64; 2]) -> Result<(Seg2, [f64; 2])> {
        match &self.form {
            Form::Plane { .. } | Form::Cylinder { .. } => {
                let line = self.line_between(a, b)?;
                Ok((line, [self.point_bound(a)?, self.point_bound(b)?]))
            }
            Form::Cone { sin, .. } => {
                let [au, av] = finite2(a)?;
                let [bu, bv] = finite2(b)?;
                if au == bu {
                    let line = self.line_between(a, b)?;
                    return Ok((line, [self.point_bound(a)?, self.point_bound(b)?]));
                }
                if av == bv {
                    // Every point of one v lies at one radius, so the end's checks hold at both.
                    let rho = self.point(a)?.length();
                    self.point(b)?;
                    let start = -au * *sin;
                    let sweep = -(bu - au) * *sin;
                    // The end's radius is the length of point(a): `gamma(3)` for its rounding and
                    // `gamma(2)` for the libm unit vector; the sum is the start's radius and angle
                    // error (point(a) holds the same angle, so its own bound is kept).
                    let unit = (gamma(3) + gamma(2)) * rho;
                    let start_bound = self.point_bound(a)? + unit;
                    // The end angle is `start + sweep`, whose error is at most `gamma(3)` of the
                    // magnitudes of its two summands.
                    let end_bound = start_bound + gamma(3) * rho * (start.abs() + sweep.abs());
                    let arc = Seg2::Arc {
                        center: Vec2::ZERO,
                        radius: rho,
                        start,
                        sweep,
                    };
                    return Ok((arc, [start_bound, end_bound]));
                }
                Err(fail(DevelopFailure::NoExactImage))
            }
        }
    }

    /// The line from `point(a)` to `point(b)`.
    fn line_between(&self, a: [f64; 2], b: [f64; 2]) -> Result<Seg2> {
        Ok(Seg2::Line {
            a: self.point(a)?,
            b: self.point(b)?,
        })
    }

    /// The bound on the rounding of [`Chart::point`] at `uv`: the distance from the point the
    /// computation stands for, derived from the operations of its closed form.
    ///
    /// # Errors
    ///
    /// The refusals of [`Chart::point`].
    pub fn point_bound(&self, uv: [f64; 2]) -> Result<f64> {
        self.point(uv)?;
        match &self.form {
            Form::Cone {
                r0, sin, tan, cos, ..
            } => {
                let [u, v] = finite2(uv)?;
                // r = r0 + v tan, rd = r + depth cos, rho = rd / |sin|, then rho cos, rho sin:
                // six roundings of the magnitude `radial`, and the angle `-u sin` with the libm
                // unit vector (`gamma(2)`) and its product (`gamma(1)`) on rho.
                let radial = r0.abs() + (v * tan).abs() + (self.depth * cos).abs();
                let rho_max = radial / sin.abs();
                Ok(rho_max * (gamma(6) + gamma(2) + gamma(1) * (u * sin).abs()))
            }
            Form::Plane { .. } | Form::Cylinder { .. } => {
                Ok(linear_bound(self.linear_map()?, finite2(uv)?))
            }
        }
    }

    /// The proved bound of each end of [`Chart::curve2`] for `c`, `[start, end]`: the linear map's
    /// rounding at the end's control point, and for a rational curve the division by its weight.
    ///
    /// # Errors
    ///
    /// `NoExactImage` on a cone, or for a curve with no end or a weight at an end that is zero;
    /// `NotFinite` for a non-finite control point.
    pub fn curve_end_bounds(&self, c: &Curve2) -> Result<[f64; 2]> {
        let m = self.linear_map()?;
        let no_image = || fail(DevelopFailure::NoExactImage);
        match c {
            Curve2::Spline { points, .. } => match (points.first(), points.last()) {
                (Some(&p), Some(&q)) => {
                    Ok([linear_bound(m, finite2(p)?), linear_bound(m, finite2(q)?)])
                }
                _ => Err(no_image()),
            },
            Curve2::RationalSpline { homogeneous, .. } => {
                match (homogeneous.first(), homogeneous.last()) {
                    (Some(&p), Some(&q)) => Ok([rational_bound(m, p)?, rational_bound(m, q)?]),
                    _ => Err(no_image()),
                }
            }
        }
    }

    /// The largest proved rounding bound over every control point of [`Chart::curve2`] for `c`:
    /// the linear map's rounding at the point, and for a rational curve the division by its weight.
    ///
    /// # Errors
    ///
    /// `NoExactImage` on a cone, for a curve with no control point or a zero weight;
    /// `NotFinite` for a non-finite control point.
    pub fn curve_points_bound(&self, c: &Curve2) -> Result<f64> {
        let m = self.linear_map()?;
        let bounds = match c {
            Curve2::Spline { points, .. } => points
                .iter()
                .map(|p| Ok(linear_bound(m, finite2(*p)?)))
                .collect::<Result<Vec<_>>>()?,
            Curve2::RationalSpline { homogeneous, .. } => homogeneous
                .iter()
                .map(|h| rational_bound(m, *h))
                .collect::<Result<Vec<_>>>()?,
        };
        if bounds.is_empty() {
            return Err(fail(DevelopFailure::NoExactImage));
        }
        Ok(bounds.into_iter().fold(0.0, f64::max))
    }

    /// The image of a pcurve on the source, exact on a plane and a cylinder: the chart is linear
    /// there, so a B-spline maps by its control points and a rational one by its weighted
    /// control points (knots kept).
    ///
    /// # Errors
    ///
    /// `NoExactImage` on a cone (its chart is not linear); `NotFinite` for a control point not
    /// finite.
    pub fn curve2(&self, c: &Curve2) -> Result<Curve2> {
        let m = self.linear_map()?;
        match c {
            Curve2::Spline { knots, points } => {
                let points = points
                    .iter()
                    .map(|p| finite2(*p).map(|p| apply(m, p)))
                    .collect::<Result<Vec<_>>>()?;
                Ok(Curve2::Spline {
                    knots: knots.clone(),
                    points,
                })
            }
            Curve2::RationalSpline { knots, homogeneous } => {
                let homogeneous = homogeneous
                    .iter()
                    .map(|h| -> Result<[f64; 3]> {
                        let [x, y, w] = *h;
                        let [mx, my] = apply(m, finite2([x, y])?);
                        if !w.is_finite() {
                            return Err(fail(DevelopFailure::NotFinite));
                        }
                        Ok([mx, my, w])
                    })
                    .collect::<Result<Vec<_>>>()?;
                Ok(Curve2::RationalSpline {
                    knots: knots.clone(),
                    homogeneous,
                })
            }
        }
    }

    /// The chart as a linear map `(u, v) -> (x, y)` as a row-major 2 × 2 matrix, where the
    /// chart is linear (a plane and a cylinder); a cone's is not.
    fn linear_map(&self) -> Result<[[f64; 2]; 2]> {
        match &self.form {
            Form::Plane { a, b, .. } => Ok([[a.x, b.x], [a.y, b.y]]),
            Form::Cylinder { neutral, .. } => Ok([[*neutral, 0.0], [0.0, 1.0]]),
            Form::Cone { .. } => Err(fail(DevelopFailure::NoExactImage)),
        }
    }
}

/// The planar map `m` applied to the point `p`.
fn apply(m: [[f64; 2]; 2], p: [f64; 2]) -> [f64; 2] {
    let [[m00, m01], [m10, m11]] = m;
    let [x, y] = p;
    [m00 * x + m01 * y, m10 * x + m11 * y]
}

/// The bound on the rounding of `apply(m, p)`: each component is a dot product of two terms,
/// `gamma(2)` of the magnitudes, and the sum of the two components' bounds bounds the norm.
fn linear_bound(m: [[f64; 2]; 2], p: [f64; 2]) -> f64 {
    let [[m00, m01], [m10, m11]] = m;
    let [x, y] = p;
    let ex = gamma(2) * (m00.abs() * x.abs() + m01.abs() * y.abs());
    let ey = gamma(2) * (m10.abs() * x.abs() + m11.abs() * y.abs());
    ex + ey
}

/// The bound on the flat end `apply(m, (x, y)) / w` of a rational control point `[x, y, w]`: the
/// linear rounding over `|w|`, and the division's `gamma(1)` of the end's magnitude.
///
/// # Errors
///
/// `NotFinite` for a non-finite coordinate; `NoExactImage` for a zero weight.
fn rational_bound(m: [[f64; 2]; 2], [x, y, w]: [f64; 3]) -> Result<f64> {
    let p = finite2([x, y])?;
    if w == 0.0 || !w.is_finite() {
        return Err(fail(DevelopFailure::NoExactImage));
    }
    let [ex, ey] = apply(m, p);
    let end = gamma(1) * (ex.abs() + ey.abs()) / w.abs();
    Ok(linear_bound(m, p) / w.abs() + end)
}

#[cfg(test)]
#[path = "chart_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
