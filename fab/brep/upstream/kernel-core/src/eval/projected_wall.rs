//! Geometry swept by projecting an edge normally onto a plane.

use std::f64::consts::{PI, TAU};

use super::vec::VecExt;
use super::{Curve, CurveEval, Frame, Surface, SurfaceEval};
use crate::math::{det, Vec3};

/// A point and its signed distance above a plane with unit normal.
#[must_use]
pub fn project(point: Vec3, origin: Vec3, normal: Vec3) -> (Vec3, f64) {
    let height = (point - origin).dot(normal);
    (point.project_point_to_plane(origin, normal), height)
}

/// Minimum and maximum signed heights, each as `[parameter, height]`, over the whole edge.
pub fn height_extrema(
    curve: &Curve,
    interval: [f64; 2],
    origin: Vec3,
    normal: Vec3,
) -> Option<[[f64; 2]; 2]> {
    let eval = CurveEval::new(curve).ok()?;
    extrema(curve, &eval, interval, origin, normal)
}

fn extrema(
    curve: &Curve,
    eval: &CurveEval,
    interval: [f64; 2],
    origin: Vec3,
    axis: Vec3,
) -> Option<[[f64; 2]; 2]> {
    let sample = |t| {
        let height = (eval.point(t)? - origin).dot(axis);
        height.is_finite().then_some([t, height])
    };
    let [mut min, mut max] = [sample(interval[0])?, sample(interval[1])?];
    if min[1] > max[1] {
        std::mem::swap(&mut min, &mut max);
    }
    for t in turns(curve, interval, axis)?.into_iter().flatten() {
        let point = sample(t)?;
        if point[1] < min[1] {
            min = point;
        }
        if point[1] > max[1] {
            max = point;
        }
    }
    Some([min, max])
}

/// A line has no interior extrema. For a conic they are where the derivative of
/// `x cos(t) + y sin(t)` vanishes. Very small differences at an endpoint are rounding.
fn turns(curve: &Curve, [lo, hi]: [f64; 2], axis: Vec3) -> Option<[Option<f64>; 2]> {
    if !(lo.is_finite() && hi.is_finite() && hi >= lo) {
        return None;
    }
    let (frame, [rx, ry]) = match curve {
        Curve::Line { .. } => return Some([None; 2]),
        Curve::Circle { frame, radius } => (frame, [*radius; 2]),
        Curve::Ellipse { frame, radii } => (frame, *radii),
        _ => return None,
    };
    let slack = 32.0 * f64::EPSILON * (1.0 + lo.abs().max(hi.abs()));
    if hi - lo > TAU + slack {
        return None;
    }
    let x = Vec3::from_array(frame.x_axis).dot(axis) * rx;
    let y = Vec3::from_array(frame.y_axis).dot(axis) * ry;
    if x == 0.0 && y == 0.0 {
        return Some([None; 2]);
    }
    let t = det::atan2(y, x);
    Some([t, t + PI].map(|t| {
        let t = t + TAU * ((lo - t) / TAU).ceil();
        (t > lo + slack && t < hi - slack).then_some(t)
    }))
}

/// A planar or cylindrical wall and the projected conic, if its projection is curved.
pub struct ProjectedWall {
    /// The support containing the original edge and its projection.
    pub surface: Surface,
    /// The translated circle, or `None` for the segment joining the projected vertices.
    pub projected: Option<Curve>,
    /// The outward direction is the surface's natural normal when the edge runs forward.
    pub natural_forward: bool,
    at: Vec3,
    normal: Vec3,
}

impl ProjectedWall {
    /// Whether the wall stands at least `cosine.acos()` away from the support at the
    /// furthest point on the original edge, with that edge within `reach` of the support.
    pub fn stands_across(&self, support: &Surface, reach: f64, cosine: f64) -> Option<bool> {
        let eval = SurfaceEval::new(support).ok()?;
        let uv = eval.project(self.at, None, reach)?;
        let (_, su, sv) = eval.derivs(uv[0], uv[1])?;
        Some(su.cross(sv).normalized()?.dot(self.normal).abs() <= cosine)
    }
}

/// A wall for a line or circle whose projection onto a plane closes a simple boundary.
/// `heights` are the signed extrema from [`height_extrema`] for the same input.
pub fn wall(
    curve: &Curve,
    interval: [f64; 2],
    origin: Vec3,
    normal: Vec3,
    heights: [[f64; 2]; 2],
    reach: f64,
) -> Option<ProjectedWall> {
    let [[lo_t, lo], [hi_t, hi]] = heights;
    if !reach.is_finite() || reach < 0.0 || lo < -reach && hi > reach {
        return None;
    }
    let (t, height) = if lo.abs() > hi.abs() {
        (lo_t, lo)
    } else {
        (hi_t, hi)
    };
    let eval = CurveEval::new(curve).ok()?;
    let (at, tangent) = eval.derivs(t)?;
    let outward = tangent.cross(normal * -height.signum()).normalized()?;
    if let Curve::Circle { frame, radius } = curve {
        let x = Vec3::from_array(frame.x_axis);
        let y = Vec3::from_array(frame.y_axis);
        let axis = x.cross(y).normalized()?;
        let centre = Vec3::from_array(frame.origin);
        let (moved, offset) = project(centre, origin, normal);
        if axis.cross(normal).len() * radius.max(offset.abs()) <= reach {
            let radial = (at - centre) - axis * (at - centre).dot(axis);
            let copied = Frame {
                origin: moved.to_array(),
                ..frame.clone()
            };
            return Some(ProjectedWall {
                surface: Surface::Cylinder {
                    frame: frame.clone(),
                    radius: *radius,
                },
                projected: Some(Curve::Circle {
                    frame: copied,
                    radius: *radius,
                }),
                natural_forward: outward.dot(radial) > 0.0,
                at,
                normal: radial.normalized()?,
            });
        }
    }
    if !matches!(curve, Curve::Line { .. } | Curve::Circle { .. }) {
        return None;
    }
    let [lo, hi] = interval;
    let start = project(eval.point(lo)?, origin, normal).0;
    let end = project(eval.point(hi)?, origin, normal).0;
    let chord = end - start;
    let length = chord.len();
    if !length.is_finite() || length <= 10.0 * reach {
        return None;
    }
    let x = chord.normalized()?;
    // A turn in the projection would make the moved line omit part of the edge.
    if turns(curve, interval, x)?.into_iter().any(|t| t.is_some()) {
        return None;
    }
    let z = x.cross(normal).normalized()?;
    let [[_, a], [_, b]] = extrema(curve, &eval, interval, start, z)?;
    if a.abs().max(b.abs()) > reach {
        return None;
    }
    Some(ProjectedWall {
        surface: Surface::Plane {
            origin: start.to_array(),
            u_axis: x.to_array(),
            v_axis: z.cross(x).to_array(),
        },
        projected: None,
        natural_forward: outward.dot(z) > 0.0,
        at,
        normal: z,
    })
}

#[cfg(test)]
#[path = "projected_wall_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
