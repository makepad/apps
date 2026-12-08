//! The frame a profile wraps onto a cylindrical wall in, from a plane tangent to the wall.
//!
//! The wall's own normal points away from its axis outside (a convex wall) and towards it in a
//! bore. The wrapped profile's x then runs so that x, then the axis, turn about that normal: the
//! same handedness of a loop on either wall.

use crate::math::det;

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// A unit vector along `a`, or `None` where it is zero or not finite.
fn unit(a: [f64; 3]) -> Option<[f64; 3]> {
    let n = dot(a, a).sqrt();
    (n.is_finite() && n > 0.0).then(|| scale(a, 1.0 / n))
}

/// The directions at the line where a plane touches a cylindrical wall.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WallFrame {
    /// From the axis to the line of contact.
    pub radial: [f64; 3],
    /// The direction a profile's x runs in on the wall: the axis crossed with `radial` outside,
    /// `radial` crossed with the axis in a bore.
    pub tangent: [f64; 3],
}

/// The frame of the plane with unit `normal`, through the point `w` from a point of the axis
/// (unit direction `axis`), on the wall of radius `radius`: `None` unless the plane is parallel
/// to the axis and `tol` (times ten) from touching the wall. An exterior wall needs the normal
/// pointing away from the axis; a bore takes either side.
#[must_use]
pub fn wall_frame(
    normal: [f64; 3],
    w: [f64; 3],
    axis: [f64; 3],
    radius: f64,
    convex: bool,
    tol: f64,
) -> Option<WallFrame> {
    if dot(normal, axis).abs() > 1e-8 {
        return None;
    }
    let s = dot(w, normal);
    let radial = if convex {
        if (s - radius).abs() > tol * 10.0 {
            return None;
        }
        normal
    } else {
        if (s.abs() - radius).abs() > tol * 10.0 {
            return None;
        }
        scale(normal, if s < 0.0 { -1.0 } else { 1.0 })
    };
    let radial = unit(radial)?;
    let tangent = if convex {
        cross(axis, radial)
    } else {
        cross(radial, axis)
    };
    Some(WallFrame { radial, tangent })
}

fn length(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

/// The height of `p` above the point `o` along the unit direction `axis`.
#[must_use]
pub fn height_along(p: [f64; 3], o: [f64; 3], axis: [f64; 3]) -> f64 {
    dot(sub(p, o), axis)
}

/// The angle of `p` about the axis through `o` (unit direction `axis`), from `radial` towards
/// `tangent`, in (-pi, pi].
#[must_use]
pub fn angle_about(
    p: [f64; 3],
    o: [f64; 3],
    axis: [f64; 3],
    radial: [f64; 3],
    tangent: [f64; 3],
) -> f64 {
    let w = sub(p, o);
    let w = sub(w, scale(axis, dot(w, axis)));
    det::atan2(dot(w, tangent), dot(w, radial))
}

/// Whether the line from `a` to `b` runs along the direction `axis`, to `tol` (and a relative
/// 1e-7 of its length). An `axis` that is zero or not finite is no direction and is refused.
///
/// # Errors
/// When `axis` is zero or not finite.
pub fn line_along_axis(
    a: [f64; 3],
    b: [f64; 3],
    axis: [f64; 3],
    tol: f64,
) -> Result<bool, &'static str> {
    let axis = unit(axis).ok_or("the axis is not a direction")?;
    let d = sub(b, a);
    Ok(length(cross(d, axis)) <= 1e-7 * (1.0 + length(d)) + tol)
}

/// Whether the circle of `radius` with the frame `origin`, `x_axis`, `y_axis` is the circle of
/// the wall of radius `r` round the axis through `o` (direction `axis`): the same radius, its
/// plane square to the axis and its centre on it.
#[must_use]
pub fn circle_round_axis(
    origin: [f64; 3],
    x_axis: [f64; 3],
    y_axis: [f64; 3],
    radius: f64,
    o: [f64; 3],
    axis: [f64; 3],
    r: f64,
) -> bool {
    let (Some(axis), Some(z)) = (unit(axis), unit(cross(x_axis, y_axis))) else {
        return false;
    };
    let c = sub(origin, o);
    let off = sub(c, scale(axis, dot(c, axis)));
    r.is_finite()
        && r > 0.0
        && (radius - r).abs() <= 1e-7 * (1.0 + r)
        && dot(z, axis).abs() >= 1.0 - 1e-9
        && length(off) <= 1e-7 * (1.0 + r)
}

/// The cosine `[zc, p, q]` (`y = zc + p cos φ + q sin φ`, φ the angle round the wall) that the
/// ellipse with the frame `origin`, `x_axis`, `y_axis` and `radii` on a wall of radius `r`
/// unrolls to. Such an ellipse projects along the axis to the wall's circle, so its parameter is
/// `cos t = (a xr cos φ + a xt sin φ) / r`, `sin t = (b yr cos φ + b yt sin φ) / r` (x, y the
/// frame's axes in the wall's `radial`, `tangent` directions) and its height
/// `zc + a xz cos t + b yz sin t` follows. `None` if the ellipse is not centred on the axis or
/// does not project to that circle.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn ellipse_on_wall(
    origin: [f64; 3],
    x_axis: [f64; 3],
    y_axis: [f64; 3],
    radii: [f64; 2],
    o: [f64; 3],
    axis: [f64; 3],
    radial: [f64; 3],
    tangent: [f64; 3],
    r: f64,
) -> Option<[f64; 3]> {
    if !(r.is_finite() && r > 0.0) {
        return None;
    }
    let c = sub(origin, o);
    let [a, b] = radii;
    let zc = dot(c, axis);
    if length(sub(c, scale(axis, zc))) > 1e-7 * (1.0 + r) || !a.is_finite() || !b.is_finite() {
        return None;
    }
    let parts = |v: [f64; 3]| (dot(v, radial), dot(v, tangent), dot(v, axis));
    let ((xr, xt, xz), (yr, yt, yz)) = (parts(x_axis), parts(y_axis));
    // The map (cos t, sin t) -> wall point must be r times a rotation or reflection.
    let (n00, n01, n10, n11) = (a * xr, b * yr, a * xt, b * yt);
    let r2 = r * r;
    let off = (n00 * n00 + n01 * n01 - r2)
        .abs()
        .max((n10 * n10 + n11 * n11 - r2).abs())
        .max((n00 * n10 + n01 * n11).abs());
    if off > 1e-6 * r2 {
        return None;
    }
    Some([
        zc,
        (a * a * xz * xr + b * b * yz * yr) / r,
        (a * a * xz * xt + b * b * yz * yt) / r,
    ])
}

/// The box `[x_low, x_high, y_low, y_high]` round the cosine `y = zc + p cos(x / r) + q sin(x / r)`
/// between `xa` and `xb` (either order), exact: its extremes are where its derivative is zero.
#[must_use]
pub fn wave_bounds(xa: f64, xb: f64, r: f64, zc: f64, p: f64, q: f64) -> [f64; 4] {
    let height = |x: f64| zc + p * det::cos(x / r) + q * det::sin(x / r);
    let (lo, hi) = (xa.min(xb), xa.max(xb));
    if !(r.is_finite() && r > 0.0) {
        // No unrolling: the box that holds the cosine at any phase.
        let amp = det::hypot(p, q);
        return [lo, hi, zc - amp, zc + amp];
    }
    let (ya, yb) = (height(lo), height(hi));
    let (mut zl, mut zh) = (ya.min(yb), ya.max(yb));
    let (amp, peak) = (det::hypot(p, q), det::atan2(q, p));
    let pi = std::f64::consts::PI;
    let mut k = ((lo / r - peak) / pi).ceil();
    let mut seen = 0;
    while peak + k * pi <= hi / r && seen < 8 {
        let z = zc + if k.rem_euclid(2.0) < 0.5 { amp } else { -amp };
        zl = zl.min(z);
        zh = zh.max(z);
        k += 1.0;
        seen += 1;
    }
    [lo, hi, zl, zh]
}

#[cfg(test)]
#[path = "cylinder_wall__angle_tests.rs"]
mod angle_tests;

#[cfg(test)]
#[path = "cylinder_wall__emboss_wall_tests.rs"]
mod emboss_wall_tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
