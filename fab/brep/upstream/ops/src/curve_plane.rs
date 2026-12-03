//! The plane a set of free curves lies in: the kernel's certified
//! [`solidcore::curve::plane_of::plane_of`] at the model's zone tolerance, for an extrusion
//! along a profile's normal or a section's plane. Ops checks the records and converts.

use solidcore::curve::plane_of::plane_of as kernel_plane_of;
use solidcore::geom::tol::{context_zone_tol_3d, SmallTopoType};
use solidcore_record::brep::{check_curve, Budget, Curve};

use crate::session::run;
use crate::{Error, Result};

/// A plane: a point of it and its unit normal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CurvePlane {
    /// A point of the plane (the curves' first point).
    pub origin: [f64; 3],
    /// The plane's unit normal.
    pub normal: [f64; 3],
}

/// The plane every point of `curves` lies within the model's zone tolerance of, certified by
/// the kernel ([`solidcore::curve::plane_of::plane_of`]: the points whose convex hulls hold
/// the curves, each distance bounded with its rounding); `None` when the curves are not
/// proved planar to it, or span no plane (all within it of one point or one line). A line is
/// read as its segment from `start` to `end`; a circle or an ellipse as the whole conic.
///
/// # Errors
/// [`Error::Argument`] for no curves, a curve the record refuses or a traced intersection
/// curve; the kernel's status otherwise.
pub fn plane_of(curves: &[Curve]) -> Result<Option<CurvePlane>> {
    if curves.is_empty() {
        return Err(Error::Argument);
    }
    let mut kernel_curves = Vec::new();
    for c in curves {
        if matches!(c, Curve::SurfaceIntersection { .. }) {
            return Err(Error::Argument);
        }
        check_curve(c, &mut Budget::input()).map_err(|_| Error::Argument)?;
        kernel_curves.push(solidcore_convert::curve(c).map_err(|_| Error::Argument)?);
    }
    run("curve_plane::plane_of", |k| {
        let tol = context_zone_tol_3d(k, None, SmallTopoType::NormalSize);
        Ok(kernel_plane_of(&kernel_curves, tol)?.map(|p| CurvePlane {
            origin: [p.origin.x, p.origin.y, p.origin.z],
            normal: [p.normal.x, p.normal.y, p.normal.z],
        }))
    })
}

#[cfg(test)]
#[path = "curve_plane_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
