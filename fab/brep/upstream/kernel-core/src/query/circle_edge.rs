//! A circular edge: the circle its curve lies on, and which way along the circle's axis is out
//! of the body the edge bounds. What a pick of a hole's or a boss's rim stands for.
//!
//! Upstream: none (not in SMLib).
//!
//! | Rust                     | Upstream |
//! |--------------------------|----------|
//! | [`edge_circle`]          | (none)   |
//! | [`axis_out_of_material`] | (none)   |
//!
//! Deviations: no upstream counterpart.

use crate::curve::curve::CurveKind;
use crate::curve::ellipse::Ellipse;
use crate::error::{Result, SolidError};
use crate::kernel::Kernel;
use crate::math::{Point3, Vec3};
use crate::nurbs::math::MODEL_TOL;
use crate::topology::{edge, Brep, EdgeId};

const OP: &str = "query::circle_edge";

/// The circle an edge's curve lies on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdgeCircle {
    /// The circle's centre.
    pub center: Point3,
    /// The unit normal of the circle's plane (its axis), in the curve's own sense.
    pub axis: Vec3,
    /// The circle's radius.
    pub radius: f64,
}

/// The circle edge `e`'s curve lies on, read from the exact curve: a circle, or a rational
/// quadratic spline that is one ([`Ellipse::is_nurb_curve_circle`]). `None` for any other curve
/// and for an edge without a curve.
///
/// # Errors
///
/// A dangling edge; those of [`Ellipse::is_nurb_curve_circle`].
pub fn edge_circle(k: &Kernel, b: &Brep, e: EdgeId) -> Result<Option<EdgeCircle>> {
    let Some(curve) = edge::curve(b, e)? else {
        return Ok(None);
    };
    let circle = match curve.kind() {
        CurveKind::Ellipse(c) if c.is_circle_class() => Some(c.copy(k)?),
        CurveKind::BSpline(_) => Ellipse::is_nurb_curve_circle(k, curve, None)?,
        _ => None,
    };
    Ok(circle.map(|c| {
        let c = c.canonical();
        EdgeCircle {
            center: c.position.origin(),
            axis: c.position.z_axis(),
            radius: c.radius_x,
        }
    }))
}

/// A circle's `axis` signed to point out of the material the circle bounds, from the outward
/// unit normals of the faces along its edge, each with its proved bound: the way their sum leans
/// along the axis. A cap across the axis leans along it fully, a wall around it not at all, so a
/// hole's or a boss's rim points out of its cap. `None` when the sum leans neither way by more
/// than the bounds and the model tolerance (a rim between two walls).
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for an axis of no length or a value that is not finite.
pub fn axis_out_of_material(axis: Vec3, normals: &[(Vec3, f64)]) -> Result<Option<Vec3>> {
    let axis = axis.unitize()?;
    let (mut lean, mut bound) = (0.0, MODEL_TOL);
    for &(n, b) in normals {
        lean += n.dot(axis);
        bound += b;
    }
    if !(lean.is_finite() && bound.is_finite()) {
        return Err(SolidError::invalid_input(
            OP,
            "a normal or its bound is not finite",
        ));
    }
    Ok(if lean > bound {
        Some(axis)
    } else if lean < -bound {
        Some(-axis)
    } else {
        None
    })
}

#[cfg(test)]
#[path = "circle_edge_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
