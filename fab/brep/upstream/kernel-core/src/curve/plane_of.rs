//! The plane a set of curves lies in, within a tolerance, certified.
//!
//! Upstream: none (not upstream; solidcore-native).
//!
//! | Rust                 | Upstream |
//! |----------------------|----------|
//! | [`plane_of`]         | none     |
//! | [`plane_of_points`]  | none     |
//! | [`PlaneOf`]          | none     |
//!
//! Each curve lies in the convex hull of points the record gives it: a line segment of its two
//! points, a polyline and a spline of their control points, a rational spline of its Euclidean
//! control points (weights positive), a circle or an ellipse of the four corners of the
//! parallelogram `origin ± r_x x ± r_y y` round it (any arc of it lies inside that too).
//! A slab is convex, so every point of every curve is within the tolerance of a plane when
//! every one of those points is. The plane is the one `surface::implicit::plane_of_net` takes
//! for a net: through the first point, square to the two chords from there that span the most
//! (the farthest point, then the one farthest off that chord), so its normal is as well
//! conditioned as the points allow.
//!
//! Rounding (docs/definitions-and-certificates.md §4.4): a corner of a conic carries
//! `γ_3 (|o_k| + r_x |x_k| + r_y |y_k|)` on coordinate `k`, a Euclidean point of a rational spline
//! `γ_1 |q_k|` on coordinate `k`; projected onto the unit normal `n`, a per-component error `e`
//! moves `q · n` by at most `Σ_k e_k |n_k|` (so an in-plane translation adds zero error along a
//! vanishing component of `n`). The distance `|(q - c) . n| / |n|` is computed with the normal
//! made unit: the difference rounds by `γ_1` and the dot by `γ_3` of `|q - c|` per component
//! (`2 (γ_1 + γ_3) |q - c|` in all), and the unit normal's length is 1 within `γ_8`.
//!
//! Deviations: none (no upstream counterpart). A line is read as its segment from `start` to
//! `end`. No recursion.

use crate::error::query::QueryFailure;
use crate::error::{Result, SolidError};
use crate::eval::Curve;
use crate::math::{Point3, Vec3};
use crate::nurbs::math::gamma;

const OP: &str = "curve::plane_of::plane_of";

/// A plane the curves lie in: a point of it, its unit normal, and the certified bound of the
/// largest distance of any point of the curves from it (at most the tolerance asked).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaneOf {
    /// A point of the plane: the curves' first point.
    pub origin: Point3,
    /// The plane's unit normal.
    pub normal: Vec3,
    /// No point of the curves is farther from the plane than this.
    pub deviation: f64,
}

/// The plane every point of `curves` lies within `tol` of, certified (module docs), or `None`
/// when no such plane is proved: the curves are not planar within `tol`, or they span no plane
/// (all within `tol` of one point or of one line).
///
/// # Errors
///
/// `InvalidInput` for no curves, a tolerance not finite and positive, numbers not finite, or
/// a rational spline with a weight not positive; `Unsupported` for a traced intersection
/// curve; [`QueryFailure::BoundOverflows`] for curves so large their chords or normal
/// overflow.
pub fn plane_of(curves: &[Curve], tol: f64) -> Result<Option<PlaneOf>> {
    if curves.is_empty() {
        return Err(SolidError::invalid_input(OP, "no curves"));
    }
    if !(tol.is_finite() && tol > 0.0) {
        return Err(SolidError::invalid_input(
            OP,
            "a tolerance not finite and positive",
        ));
    }
    let mut points: Vec<(Point3, Vec3)> = Vec::new();
    for c in curves {
        hull(c, &mut points)?;
    }
    plane_of_points(&points, tol)
}

/// The plane every point of `points` (each with its non-negative per-component coordinate
/// rounding error) lies within `tol` of, certified as [`plane_of`], or `None` when no such
/// plane is proved: the points are not planar within `tol`, or they span no unique plane (all
/// within `tol` of one point or of one line).
///
/// # Errors
///
/// `InvalidInput` for a tolerance not finite and positive or numbers not finite;
/// [`QueryFailure::BoundOverflows`] for points so large their chords or normal overflow.
pub(crate) fn plane_of_points(points: &[(Point3, Vec3)], tol: f64) -> Result<Option<PlaneOf>> {
    if !(tol.is_finite() && tol > 0.0) {
        return Err(SolidError::invalid_input(
            OP,
            "a tolerance not finite and positive",
        ));
    }
    if !points.iter().all(|(p, e)| {
        p.x.is_finite()
            && p.y.is_finite()
            && p.z.is_finite()
            && e.x.is_finite()
            && e.y.is_finite()
            && e.z.is_finite()
            && e.x >= 0.0
            && e.y >= 0.0
            && e.z >= 0.0
    }) {
        return Err(SolidError::invalid_input(OP, "numbers not finite"));
    }
    let Some(&(c0, e0)) = points.first() else {
        return Ok(None);
    };
    let far = |a: &&(Point3, Vec3), b: &&(Point3, Vec3)| {
        (a.0 - c0).length().total_cmp(&(b.0 - c0).length())
    };
    let Some(&(along, _)) = points.iter().max_by(far) else {
        return Ok(None);
    };
    let chord = along - c0;
    let reach = chord.length();
    if reach <= tol {
        return Ok(None);
    }
    let off = |a: &&(Point3, Vec3), b: &&(Point3, Vec3)| {
        chord
            .cross(a.0 - c0)
            .length()
            .total_cmp(&chord.cross(b.0 - c0).length())
    };
    let Some(&(across, _)) = points.iter().max_by(off) else {
        return Ok(None);
    };
    let cross = chord.cross(across - c0);
    // every point within tol of the line along the chord: no plane is singled out
    if cross.length() / reach <= tol {
        return Ok(None);
    }
    let Ok(normal) = cross.unitize() else {
        return Ok(None);
    };
    // A size past the floating range (a chord or a cross product overflowing) leaves no
    // normal to bound with: refused, never read as a plane. `f64::max` would drop a NaN.
    let overflow = || SolidError::query(OP, QueryFailure::BoundOverflows);
    if !(reach.is_finite() && normal.x.is_finite() && normal.y.is_finite() && normal.z.is_finite())
    {
        return Err(overflow());
    }
    let mut deviation = 0.0_f64;
    for &(q, e) in points {
        let w = q - c0;
        let d = w.dot(normal).abs();
        // Per-component coordinate rounding projected onto the unit normal (with gamma_12
        // covering normal's gamma_8 unitization plus the dot's operations).
        let err_n = (e.x + e0.x) * normal.x.abs()
            + (e.y + e0.y) * normal.y.abs()
            + (e.z + e0.z) * normal.z.abs();
        let bound = (d * (1.0 + gamma(8))
            + 2.0 * (gamma(1) + gamma(3)) * w.length() * (1.0 + gamma(5))
            + err_n * (1.0 + gamma(12)))
            * (1.0 + gamma(2));
        if !bound.is_finite() {
            return Err(overflow());
        }
        deviation = deviation.max(bound);
    }
    Ok((deviation <= tol).then_some(PlaneOf {
        origin: c0,
        normal,
        deviation,
    }))
}

/// Pushes the points whose convex hull holds `c`, each with its per-component rounding error.
fn hull(c: &Curve, out: &mut Vec<(Point3, Vec3)>) -> Result<()> {
    let p3 = |p: &[f64; 3]| Point3::new(p[0], p[1], p[2]);
    match c {
        Curve::Line { start, end } => {
            out.push((p3(start), Vec3::ZERO));
            out.push((p3(end), Vec3::ZERO));
        }
        Curve::Polyline { points } | Curve::Spline { points, .. } => {
            out.extend(points.iter().map(|p| (p3(p), Vec3::ZERO)));
        }
        Curve::RationalSpline { homogeneous, .. } => {
            for &[x, y, z, w] in homogeneous {
                if !(w.is_finite() && w > 0.0) {
                    return Err(SolidError::invalid_input(OP, "a weight not positive"));
                }
                let q = Point3::new(x / w, y / w, z / w);
                let e = Vec3::new(
                    gamma(1) * q.x.abs(),
                    gamma(1) * q.y.abs(),
                    gamma(1) * q.z.abs(),
                );
                out.push((q, e));
            }
        }
        Curve::Circle { frame, radius } => corners(frame, *radius, *radius, out),
        Curve::Ellipse { frame, radii } => corners(frame, radii[0], radii[1], out),
        Curve::SurfaceIntersection { .. } => {
            return Err(SolidError::Unsupported {
                operation: OP,
                reason: "a traced intersection curve",
            })
        }
    }
    Ok(())
}

/// The four corners of the parallelogram `origin ± rx x ± ry y` round a conic of the frame,
/// each with the per-component rounding of computing it.
fn corners(frame: &crate::eval::Frame, rx: f64, ry: f64, out: &mut Vec<(Point3, Vec3)>) {
    let v = |p: [f64; 3]| Vec3::new(p[0], p[1], p[2]);
    let (o, x, y) = (v(frame.origin), v(frame.x_axis), v(frame.y_axis));
    let (rx, ry) = (rx.abs(), ry.abs());
    let e = Vec3::new(
        gamma(3) * (o.x.abs() + rx * x.x.abs() + ry * y.x.abs()),
        gamma(3) * (o.y.abs() + rx * x.y.abs() + ry * y.y.abs()),
        gamma(3) * (o.z.abs() + rx * x.z.abs() + ry * y.z.abs()),
    );
    for (sx, sy) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
        out.push((o + x * (sx * rx) + y * (sy * ry), e));
    }
}

#[cfg(test)]
#[path = "plane_of_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
