//! How surfaces given by value stand to a sweep along a direction (an extrusion): whether the
//! sweep runs along a surface everywhere, so it never meets it and the surface cannot end it.
//!
//! Not upstream: the tests SolidCraft made on its own copies of the planes' normals and the
//! cylinders' axes when it chose the face an extrusion To an edge ends on, moved into the
//! kernel so that the application computes no geometry (docs/layers.md §1); whether faces at
//! the edge meet smoothly is the kernel's exact tangency test (`query::tangent_edge`). The
//! tolerance is theirs: [`ANGLE_TOLERANCE`], on the sine of the angle between unit directions.

use super::geometry::{Frame, Surface};
use super::vec::{v3, VecExt};
use crate::math::Vec3;

/// The angle (radians) within which faces at an edge an extrusion is picked to meet smoothly, so
/// are one surface and not two that could each end it: half a degree, SolidCraft's smooth-edge
/// angle.
pub const SMOOTH_ANGLE: f64 = 0.5 * std::f64::consts::PI / 180.0;

/// Two unit directions are square (or parallel) when the cosine (or the sine) of the angle
/// between them is below this.
pub const ANGLE_TOLERANCE: f64 = 1e-6;

/// The unit normal of a plane given by value; `None` for any other surface or a plane whose
/// axes are parallel or not finite.
fn plane_normal(surface: &Surface) -> Option<Vec3> {
    match surface {
        Surface::Plane { u_axis, v_axis, .. } => v3(*u_axis).cross(v3(*v_axis)).normalized(),
        Surface::PlaneThrough {
            origin,
            u_point,
            v_point,
        } => {
            let o = v3(*origin);
            (v3(*u_point) - o).cross(v3(*v_point) - o).normalized()
        }
        _ => None,
    }
}

/// The unit axis of a frame: its x axis crossed with its y.
fn frame_axis(frame: &Frame) -> Option<Vec3> {
    v3(frame.x_axis).cross(v3(frame.y_axis)).normalized()
}

/// Whether a sweep along `direction` runs along `surface` everywhere: a plane whose normal is
/// square to `direction`, or a cylinder whose axis is parallel to it (the side of a prism or of
/// a cylinder along the sweep). Any other surface, or a plane or cylinder whose axes have no
/// direction, is not one the sweep runs along. `None` for a direction of no length or not
/// finite.
#[must_use]
pub fn runs_along(surface: &Surface, direction: [f64; 3]) -> Option<bool> {
    let d = v3(direction).normalized()?;
    Some(match surface {
        Surface::Plane { .. } | Surface::PlaneThrough { .. } => {
            plane_normal(surface).is_some_and(|n| n.dot(d).abs() < ANGLE_TOLERANCE)
        }
        Surface::Cylinder { frame, .. } => {
            frame_axis(frame).is_some_and(|a| a.cross(d).len() < ANGLE_TOLERANCE)
        }
        _ => false,
    })
}

#[cfg(test)]
#[path = "sweep_along_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
