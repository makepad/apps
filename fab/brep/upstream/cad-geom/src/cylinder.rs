//! Points on a cylinder's wall, and the frame it was built on, on `[x, y, z]` points.

use crate::det::DetMath;
use crate::vector::{add, cross, dot, length, length_and_unit, length_squared, scaled, sub, unit};

/// Whether a plane is transverse to the unit cylinder axis. Its two in-plane directions
/// then have no axial extent, so a profile cannot be laid out on the wall. The plane's
/// normal may have any length; a zero or non-finite normal is not transverse.
#[must_use]
pub fn plane_is_transverse(normal: [f64; 3], axis: [f64; 3]) -> bool {
    length_and_unit(normal).is_some_and(|(_, n)| dot(n, axis).abs() >= 1.0 - 1e-8)
}

/// Enclose distances from the line `origin + t axis` over an axis-aligned box.
/// Every operation rounds outward. Component dependencies may widen the enclosure,
/// especially for tilted axes; it is a bound, not a closest-point solve.
/// Invalid inputs, a zero axis, and arithmetic overflow return `None`.
#[must_use]
pub fn box_axis_distances(
    origin: [f64; 3],
    axis: [f64; 3],
    lo: [f64; 3],
    hi: [f64; 3],
) -> Option<crate::interval::Interval> {
    use crate::interval::Interval as I;
    let mut v = [I::ZERO; 3];
    for (((out, low), high), o) in v.iter_mut().zip(lo).zip(hi).zip(origin) {
        if !low.is_finite() || !high.is_finite() || low > high || !o.is_finite() {
            return None;
        }
        *out = I { lo: low, hi: high }.sub(I::point(o));
    }
    if axis.iter().any(|a| !a.is_finite()) {
        return None;
    }
    let [x, y, z] = v;
    let [a, b, c] = axis.map(I::point);
    let cross = [
        y.mul(c).sub(z.mul(b)),
        z.mul(a).sub(x.mul(c)),
        x.mul(b).sub(y.mul(a)),
    ];
    let norm = |v: [I; 3]| {
        let sum = v.into_iter().fold(I::ZERO, |sum, x| sum.add(x.square()));
        I {
            lo: sum.lo.max(0.0),
            hi: sum.hi,
        }
        .sqrt()
    };
    let denominator = norm([a, b, c]);
    if denominator.lo <= 0.0 {
        return None;
    }
    let distance = norm(cross).div(denominator);
    distance.is_finite().then_some(distance)
}

/// The range of distances from the line `origin + t axis` that a face round it keeps within.
#[derive(Clone, Copy, Debug)]
pub struct RadiusBand {
    /// A point of the line.
    pub origin: [f64; 3],
    /// The line's direction, of any length but zero.
    pub axis: [f64; 3],
    /// The distances, rounded outward.
    pub range: crate::interval::Interval,
}

impl RadiusBand {
    /// Prove that a box lies wholly inside or wholly outside the range. Only a strict separation
    /// from the outward-rounded distances proves it; an uncertain input never does.
    #[must_use]
    pub fn excludes_box(&self, lo: [f64; 3], hi: [f64; 3]) -> bool {
        box_axis_distances(self.origin, self.axis, lo, hi)
            .is_some_and(|d| d.hi < self.range.lo || d.lo > self.range.hi)
    }
}

/// A point of the generator in the unit radial direction `way`, and the normal of the plane
/// through that generator and the cylinder axis. `axis` and `way` are in the same frame.
#[must_use]
pub fn generator(origin: [f64; 3], axis: [f64; 3], radius: f64, way: [f64; 3]) -> [[f64; 3]; 2] {
    [add(origin, scaled(way, radius)), cross(axis, way)]
}

/// The point on the wall of the cylinder of `radius` round the unit `axis` through `axis_point`,
/// between `start` and `end` along the axis, square across from `p`, kept off the rims: where `p`
/// lies within 1% of the wall's length (at most 1e-3) of a rim or beyond it, the point is a tenth of
/// the wall's length (of at most 1) in from that rim. `None` when `p` is on the axis, or the wall has
/// no length or is not finite.
#[must_use]
pub fn wall_point(
    p: [f64; 3],
    axis_point: [f64; 3],
    axis: [f64; 3],
    radius: f64,
    start: f64,
    end: f64,
) -> Option<[f64; 3]> {
    let v = sub(p, axis_point);
    let along = dot(v, axis);
    let radial = sub(v, scaled(axis, along));
    let r_len = dot(radial, radial).sqrt();
    if r_len <= 1e-12 || end <= start || !(start.is_finite() && end.is_finite()) {
        return None;
    }
    let margin = ((end - start) * 0.01).min(1e-3);
    let inset = (end - start).min(1.0) * 0.1;
    let along_on = if along > start + margin && along < end - margin {
        along
    } else {
        along.clamp(start + inset, end - inset)
    };
    Some(add(
        add(axis_point, scaled(axis, along_on)),
        scaled(radial, radius / r_len),
    ))
}

/// The point of the circle of `radius` round `axis` (any length) about `centre` that lies
/// farthest along `along` (any length): the centre moved by `radius` along `along`'s part square
/// to the axis. A drawing's dimension to the outermost point of a round edge ends there. `None`
/// when `along` runs along the axis, so every point of the circle is as far along it, or when a
/// direction has no length, the radius isn't over 0 or a number isn't finite.
#[must_use]
pub fn circle_extreme(
    centre: [f64; 3],
    axis: [f64; 3],
    radius: f64,
    along: [f64; 3],
) -> Option<[f64; 3]> {
    let finite = centre.iter().all(|c| c.is_finite()) && radius.is_finite();
    let (_, axis) = length_and_unit(axis)?;
    let (_, along) = length_and_unit(along)?;
    if !(finite && radius > 0.0) {
        return None;
    }
    let square = sub(along, scaled(axis, dot(along, axis)));
    let way = unit(square)?;
    Some(add(centre, scaled(way, radius)))
}

/// How far apart the ends of two unit axes may be for circles round them to be one circle.
const SAME_CIRCLE_AXIS: f64 = 1e-5;

/// Whether two circles, each its centre, its unit axis and its radius, are one: centres and radii
/// within `tol`, and one axis, whichever way each runs. The pieces of a round edge a body splits
/// lie on one circle so. `false` where a number isn't finite.
#[must_use]
pub fn circles_coincide(
    (centre_a, axis_a, radius_a): ([f64; 3], [f64; 3], f64),
    (centre_b, axis_b, radius_b): ([f64; 3], [f64; 3], f64),
    tol: f64,
) -> bool {
    length(sub(centre_a, centre_b)) <= tol
        && (radius_a - radius_b).abs() <= tol
        && (length(sub(axis_a, axis_b)) <= SAME_CIRCLE_AXIS
            || length(add(axis_a, axis_b)) <= SAME_CIRCLE_AXIS)
}

/// The vector from `point` square towards the line through `origin` along unit `axis`.
#[must_use]
pub fn towards_axis(point: [f64; 3], origin: [f64; 3], axis: [f64; 3]) -> [f64; 3] {
    let v = sub(origin, point);
    sub(v, scaled(axis, dot(v, axis)))
}

/// Whether an outward normal at a cylinder wall point faces into its unit axis.
#[must_use]
pub fn inward_normal(point: [f64; 3], origin: [f64; 3], axis: [f64; 3], normal: [f64; 3]) -> bool {
    let v = sub(point, origin);
    let radial = sub(v, scaled(axis, dot(v, axis)));
    dot(radial, normal) < 0.0
}

/// The y axis of the frame that, turned by the angle `u` about its normal, gives the unit frame
/// `x`, `y`: `sin u x + cos u y`. A frame turned from the axes `a`, `b` is
/// `x = cos u a + sin u b`, `y = -sin u a + cos u b`; turned back with the same `sin u` and
/// `cos u`, the terms that cancel are the same floating-point products, so a frame turned from
/// world axes comes back to them exactly across them (`sin u cos u - cos u sin u` is 0), and
/// within a rounding of unit length along them. A record cylinder built on a plane is framed so
/// (`solidcore_record::brep::Surface::Cylinder`), turned by the angle its seam starts at.
#[must_use]
pub fn y_turned_back(x: [f64; 3], y: [f64; 3], u: f64) -> [f64; 3] {
    let (s, c) = crate::det::sin_cos(u);
    add(scaled(x, s), scaled(y, c))
}

/// Whether the cylinder built on the unit frame `origin`, `x`, `y` (its axis `x × y`) lies on the
/// line through `point` along the unit `axis`, and which way its own axis points along that line:
/// `Some(false)` along `axis`, `Some(true)` against it. `None` when its axis is turned off the
/// line's (by more than about 4.5e-5 rad), or its origin lies further than `off` from the line.
#[must_use]
pub fn frame_on_axis(
    origin: [f64; 3],
    x: [f64; 3],
    y: [f64; 3],
    point: [f64; 3],
    axis: [f64; 3],
    off: f64,
) -> Option<bool> {
    let along = dot(cross(x, y), axis);
    let o = sub(origin, point);
    let across = sub(o, scaled(axis, dot(o, axis)));
    // Not finite: not on it.
    let on = along.abs() >= 1.0 - 1e-9 && length_squared(across) <= off * off;
    on.then_some(along < 0.0)
}

/// How far `p` lies along the unit `axis` from `axis_point`.
#[must_use]
pub fn station(p: [f64; 3], axis_point: [f64; 3], axis: [f64; 3]) -> f64 {
    dot(sub(p, axis_point), axis)
}

/// Four vectors of length `radius` square across from the unit `axis`, a quarter turn apart.
#[must_use]
pub fn quarter_radials(axis: [f64; 3], radius: f64) -> [[f64; 3]; 4] {
    let [x, ..] = axis;
    let other = if x.abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let u = cross(axis, other);
    let u = scaled(u, radius / dot(u, u).sqrt());
    let v = cross(axis, u);
    [u, v, scaled(u, -1.0), scaled(v, -1.0)]
}

/// How far a region reaches from its `centre` across a wall's tangent plane, at the widest: the
/// larger of its two distances from the centre to the bounds `lo` and `hi` (corners, `[x, y]` on
/// the sketch), measured along the sketch's y where `along_axis` (the text runs along the axis)
/// and along x otherwise.
#[must_use]
pub fn region_half_width(
    [cx, cy]: [f64; 2],
    [lox, loy]: [f64; 2],
    [hix, hiy]: [f64; 2],
    along_axis: bool,
) -> f64 {
    if along_axis {
        (cy - loy).max(hiy - cy)
    } else {
        (cx - lox).max(hix - cx)
    }
}

/// Whether profiles laid on a cylinder's wall would lose how far apart they are: the sketch plane
/// is square to the axis (`rise`, the parts of its unit x and y along the axis, both zero), so no
/// direction of it moves a point along the wall, and two of the profiles' `centres` (`[x, y]` on
/// the sketch) differ by more than `tol` square to `round`, the parts of x and y that move a
/// point round it. Such profiles would all be laid at one height.
#[must_use]
pub fn stacks_at_one_height(
    rise: [f64; 2],
    [tx, ty]: [f64; 2],
    centres: &[[f64; 2]],
    tol: f64,
) -> bool {
    let lost = |[x, y]: [f64; 2]| y * tx - x * ty;
    rise.iter().all(|k| k.abs() <= 1e-8)
        && centres
            .first()
            .is_some_and(|&first| centres.iter().any(|&c| (lost(c) - lost(first)).abs() > tol))
}

/// How deep a prism through a wall's ring (outer radius `r`, inner radius `r_in`) reaches each side
/// of the region's tangent plane, so it covers the ring under a region `w` wide at its widest (see
/// [`region_half_width`]), for an emboss `reach` deep (its depth and overlap) and overlapping the
/// wall by `overlap`: past the ring's inside, which falls `sag` away from the tangent plane at
/// `w`, and short of the ring's far side.
#[must_use]
pub fn ring_pad(r: f64, r_in: f64, w: f64, reach: f64, overlap: f64) -> f64 {
    let sag = r - (r_in * r_in - w * w).max(0.0).sqrt();
    let far = (r + (r_in * r_in - w * w).max(0.0).sqrt() - overlap).max(r);
    (reach * 2.5 + 2.0 + sag).min(far)
}

/// The box `[angle_low, angle_high, height_low, height_high]` round every curve that lies in the
/// convex hull of `points` (a Bézier curve's control points with positive weights, a polyline's
/// points), seen from the unit `axis` through `axis_point`: angles from `radial` towards
/// `tangent` (unit, square to the axis and each other), on the turn about the angle `near`,
/// heights along the axis from `axis_point`. Exact: the hull lies in the wedge between the
/// points' least and greatest angles once that wedge is narrower than a half turn (a wedge that
/// narrow is convex), and between their heights. `None` when the wedge is a half turn or wider,
/// a point is on the axis (it has no angle), or a number is not finite.
#[must_use]
pub fn hull_round_axis(
    points: &[[f64; 3]],
    axis_point: [f64; 3],
    axis: [f64; 3],
    radial: [f64; 3],
    tangent: [f64; 3],
    near: f64,
) -> Option<[f64; 4]> {
    if points.is_empty() || !near.is_finite() {
        return None;
    }
    let mut b = [
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    ];
    for &p in points {
        let v = sub(p, axis_point);
        let h = dot(v, axis);
        let off = sub(v, scaled(axis, h));
        let len = dot(off, off).sqrt();
        if !(len > 0.0 && len.is_finite() && h.is_finite()) {
            return None;
        }
        let a = angle_near(off, radial, tangent, near);
        b = [b[0].min(a), b[1].max(a), b[2].min(h), b[3].max(h)];
    }
    (b[1] - b[0] < std::f64::consts::PI && b.iter().all(|v| v.is_finite())).then_some(b)
}

/// The angle of `off` (square to the axis) from the unit `radial` towards the unit `tangent`, on
/// the turn about the angle `near`: within a half turn of it.
fn angle_near(off: [f64; 3], radial: [f64; 3], tangent: [f64; 3], near: f64) -> f64 {
    on_turn_about(dot(off, tangent).det_atan2(dot(off, radial)), near)
}

/// The angle `a` on the turn about the angle `near`: whole turns added, within a half turn of it.
pub(crate) fn on_turn_about(a: f64, near: f64) -> f64 {
    let tau = std::f64::consts::TAU;
    let a = a - near;
    near + (a - tau * (a / tau).round())
}

#[cfg(test)]
#[path = "cylinder_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
