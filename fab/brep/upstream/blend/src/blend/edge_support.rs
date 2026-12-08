//! A sharp convex edge as a rolling ball's support: the pipe of the ball's radius about the
//! edge over the fan between its two faces' normals, moved in by that radius.

use crate::curve::curve::Curve;
use crate::error::{Result, SolidError};
use crate::geom::axis2_placement::Axis2Placement;
use crate::geom::extent1d::Extent1d;
use crate::geom::extent2d::Extent2d;
use crate::geom::vector2d::Point2;
use crate::geom::vector3d::{Point3, Vec3};
use crate::kernel::Kernel;
use crate::math::det::atan2;
use crate::nurbs::knots::Side;
use crate::surface::cone::Cone;
use crate::surface::offset_surface::{OffsetSurface, SS_UNKNOWN};
use crate::surface::surface::Surface;
use crate::surface::torus::{Torus, TorusOptions};

const OP: &str = "blend::edge_support";

/// The samples that check a curve is a line.
pub(crate) const LINE_SAMPLES: u64 = 3;

/// The samples that check a curve is a circle.
const ARC_SAMPLES: u64 = 5;

/// The distance within which a curve is taken as a line or a circle.
pub(crate) const CURVE_TOL: f64 = 1.0e-8;

/// A sharp convex edge as a rolling ball's support: its curve, held as the pipe of the ball's
/// radius about it, over the fan between its two faces' normals, moved in by that radius.
pub struct EdgeSupport {
    /// `OffsetSurface(-sigma r, pipe)`: its point is the edge's point; its normal is the pipe's.
    pub surface: Surface,
    /// The offset that gives the pipe back (`sigma r`): the solver's signed offset on this side.
    pub offset: f64,
    /// The parameter of `surface` that runs over the fan between the faces' normals.
    pub fan: FanParameter,
}

/// The parameter of an edge support that runs over its fan: `U` for a line's bounded cylinder,
/// `V` for a circle's torus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FanParameter {
    /// The bounded cylinder's angle parameter.
    U,
    /// The torus's tube-angle parameter.
    V,
}

/// The spine the pipe runs about.
enum Spine {
    Circle { frame: Axis2Placement, radius: f64 },
    Line { point: Point3, dir: Vec3 },
}

impl Spine {
    /// The spine's point nearest to `q`.
    ///
    /// # Errors
    /// `q` on a circle's axis, which has no nearest point.
    fn nearest(&self, q: Point3) -> Result<Point3> {
        Ok(match self {
            Self::Circle { frame, radius } => {
                let c = frame.origin();
                let z = frame.z_axis();
                let d = q - c;
                let planar = d - z * d.dot(z);
                let n = planar.length();
                if n <= 0.0 {
                    return Err(SolidError::invalid_input(
                        OP,
                        "a point on the circle's axis has no nearest point on it",
                    ));
                }
                c + planar * (radius / n)
            }
            Self::Line { point, dir } => *point + *dir * (q - *point).dot(*dir),
        })
    }
}

/// The components `(n . rho, n . z)` of the unit normal `n` at the circle's point `p`, `rho` the
/// unit radial at `p`: the normal in the plane of the pipe's tube.
fn tube_components(frame: &Axis2Placement, p: Point3, n: Vec3) -> Result<(f64, f64)> {
    let z = frame.z_axis();
    let d = p - frame.origin();
    let rho = (d - z * d.dot(z)).unitize()?;
    Ok((n.dot(rho), n.dot(z)))
}

/// The tube angles `[lo, hi]` (degrees, `lo < hi`, `lo` in `(-180, 180]`) clipped to where the
/// pipe does not fold through the axis (`major + radius cos a = 0`): the fan's part inside the
/// fold. `None` where none is inside or the fan has two such parts.
fn clip_at_fold(major: f64, radius: f64, lo: f64, hi: f64) -> Option<(f64, f64)> {
    if radius <= major {
        return Some((lo, hi));
    }
    let fold = atan2((radius * radius - major * major).sqrt(), -major).to_degrees();
    // the angles inside the fold, as intervals of the unwrapped angle that `[lo, hi]` can reach
    let mut parts = [(-fold, fold), (360.0 - fold, 360.0 + fold)]
        .into_iter()
        .map(|(a, b)| (lo.max(a), hi.min(b)))
        .filter(|(a, b)| a <= b);
    match (parts.next(), parts.next()) {
        (Some(part), None) => Some(part),
        _ => None,
    }
}

/// The support of the edge `curve` over `ivl` between the faces with outward unit `normals` at
/// the parameter `at`, for a ball of `radius`: the pipe about the edge over the fan from the
/// first normal to the second, moved in by its radius toward the centre. `None` where the curve
/// is neither a line nor a circle, the normals are parallel or span 180 degrees or more, or the
/// radius is not positive and finite.
pub fn edge_support(
    k: &Kernel,
    curve: &Curve,
    ivl: Extent1d,
    normals: [Vec3; 2],
    at: f64,
    radius: f64,
) -> Result<Option<EdgeSupport>> {
    if !(radius.is_finite() && radius > 0.0) {
        return Ok(None);
    }
    let p = curve.evaluate_point(k, at)?;
    if let Some((frame, major, _, _)) = curve.is_arc(k, ARC_SAMPLES, CURVE_TOL)? {
        let (r0, z0) = tube_components(&frame, p, normals[0])?;
        let (r1, z1) = tube_components(&frame, p, normals[1])?;
        // the signed angle from the first normal to the second in the tube's plane: it does not
        // wrap where the two angles straddle 180 degrees
        let sweep = atan2(r0 * z1 - z0 * r1, r0 * r1 + z0 * z1).to_degrees();
        if sweep.abs() >= 180.0 || sweep == 0.0 {
            return Ok(None);
        }
        let first = atan2(z0, r0).to_degrees();
        let start = if sweep > 0.0 { first } else { first + sweep };
        let lo = if start <= -180.0 {
            start + 360.0
        } else {
            start
        };
        let Some((lo, hi)) = clip_at_fold(major, radius, lo, lo + sweep.abs()) else {
            return Ok(None);
        };
        let domain = Extent2d::from_bounds(0.0, lo, 360.0, hi);
        let torus = Torus::create_canonical(
            k,
            &frame,
            major,
            radius,
            TorusOptions::default(),
            Some(&domain),
        )?;
        let pipe: Surface = torus.into();
        return finish(
            k,
            pipe,
            &Spine::Circle {
                frame,
                radius: major,
            },
            radius,
            FanParameter::V,
        )
        .map(Some);
    }
    if curve.is_line(k, LINE_SAMPLES, CURVE_TOL)?.is_some() {
        // the pipe runs along the edge from its start to its end, its axis the edge's direction
        let p0 = curve.evaluate_point(k, ivl.min())?;
        let p1 = curve.evaluate_point(k, ivl.max())?;
        let chord = p1 - p0;
        let height = chord.length();
        let dir = chord.unitize()?;
        let n0 = normals[0];
        let n1 = normals[1];
        let x0 = (n0 - dir * n0.dot(dir)).unitize()?;
        let n1_flat = n1 - dir * n1.dot(dir);
        let e = atan2(n1_flat.dot(dir.cross(x0)), n1_flat.dot(x0));
        if e.abs().to_degrees() >= 180.0 || e == 0.0 {
            return Ok(None);
        }
        // the sweep runs from the first normal to the second about `dir`: a negative sweep
        // starts from the second normal, so the frame's y never flips
        let x = if e > 0.0 { x0 } else { n1_flat.unitize()? };
        let y = dir.cross(x);
        let frame = Axis2Placement::new(p0, x, y);
        let cylinder = Cone::create_canonical_bounded_cylinder(
            k,
            &frame,
            radius,
            0.0,
            e.abs().to_degrees(),
            height,
        )?;
        let pipe: Surface = cylinder.into();
        return finish(
            k,
            pipe,
            &Spine::Line { point: p0, dir },
            radius,
            FanParameter::U,
        )
        .map(Some);
    }
    Ok(None)
}

/// Moves the pipe in by its radius on the side the pipe's normal faces away from the spine.
fn finish(
    k: &Kernel,
    pipe: Surface,
    spine: &Spine,
    radius: f64,
    fan: FanParameter,
) -> Result<EdgeSupport> {
    let domain = pipe.natural_uv_domain_with_nurb(k)?;
    let mid = Point2::new(
        0.5 * (domain.min().x + domain.max().x),
        0.5 * (domain.min().y + domain.max().y),
    );
    let q = pipe.evaluate_point(k, mid)?;
    let n = pipe.evaluate_normal(k, mid, Side::Left, Side::Left)?;
    let outward = q - spine.nearest(q)?;
    let sigma = if n.dot(outward) >= 0.0 { 1.0 } else { -1.0 };
    let moved = OffsetSurface::new(k, -sigma * radius, pipe, true, SS_UNKNOWN)?;
    Ok(EdgeSupport {
        surface: moved.into(),
        offset: sigma * radius,
        fan,
    })
}

#[cfg(test)]
#[path = "edge_support_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
