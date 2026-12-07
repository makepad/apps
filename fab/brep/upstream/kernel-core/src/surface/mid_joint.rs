//! Where two mid-planes meet, and moving a mid-sheet's boundary edge onto that line: the
//! geometry of a joint between two mid-surfaces. A mid-sheet is the part of a wall's halfway
//! plane that its two faces share; where it meets another wall's sheet, its boundary edge there
//! stands where the wall's faces end, not on the line the two halfway planes meet in. Moving
//! the edge onto that line, and meeting the edges beside it again, extends the sheet at an inside
//! corner (an L bracket) and trims it where it runs past the other wall (a T junction).
//!
//! Where a flat wall meets a round one the joint is curved: the halfway plane meets the halfway
//! cylinder in a circle (the plane square to the axis: a tube standing on a plate, a ring round a
//! tube), an ellipse (across it at a slant), or lines (along it: a rib on a tube)
//! ([`plane_meets_cylinder`]). A bore through a flat wall crosses its halfway plane in the same
//! curve, the exact edge of the hole the sheet carries. An ellipse is read in a sheet's frame as
//! four exact rational quadratic quarters ([`ellipse_in_frame`]); a round sheet's end is carried
//! along the axis to the joint ([`along_axis_to_plane`], [`onto_cylinder`]). A flat sheet ends
//! on such a circle through exact regions about it ([`circle_joint_bands`]), and reaches all the
//! way round the wall only when it covers the whole band beside it ([`band_coverage`]).
//!
//! A sheet is a polygon of straight edges in one plane, as a list of 3D corners in order.
//! Planes and lines meet within the kernel's angular tolerance ([`Tolerances::ang_tol_rad`]) and
//! lines that are meant to cross in a plane must come within its zone tolerance of one another
//! ([`Tolerances::zone_tol_3d`]).
//!
//! Not upstream: no counterpart in SMLib. Deviations: none. No recursion.
//!
//! [`Tolerances::ang_tol_rad`]: crate::kernel::Tolerances::ang_tol_rad
//! [`Tolerances::zone_tol_3d`]: crate::kernel::Tolerances::zone_tol_3d

use crate::error::{Result, SolidError};
use crate::geom::vector3d::{Point3, Vec3};
use crate::kernel::Kernel;
use crate::math::det;
use crate::math::Point2;
use crate::nurbs::math::gamma;
use crate::prism::profile::{Area, Loop2, Region2, Seg2};
use crate::surface::face_pair::OutwardPlane;
use crate::surface::mid_sheet::{in_frame, Frame};
use std::f64::consts::TAU;

const MEET: &str = "surface::mid_joint::planes_meeting";
const MOVE: &str = "surface::mid_joint::move_edge_onto_line";

/// The most corners a polygon may have.
pub const MAX_CORNERS: usize = 100_000;

/// A line: a point on it and its unit direction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Line3 {
    /// A point on the line.
    pub point: Point3,
    /// The line's unit direction.
    pub direction: Vec3,
}

fn finite(v: Vec3) -> bool {
    v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
}

/// The line two planes meet in, or `None` when they are parallel within the angular tolerance
/// (whether they face the same way or opposite ways), or so near parallel that no point of the
/// line can be placed within the zone tolerance of both at this precision.
///
/// # Errors
/// [`SolidError::InvalidInput`] for a point or normal that is not finite, or a normal of zero
/// length.
pub fn planes_meeting(
    kernel: &Kernel,
    a: &OutwardPlane,
    b: &OutwardPlane,
) -> Result<Option<Line3>> {
    if !(finite(a.point) && finite(b.point) && finite(a.outward) && finite(b.outward)) {
        return Err(SolidError::InvalidInput {
            operation: MEET,
            reason: "a plane's point and normal must be finite",
        });
    }
    let (ua, ub) = (a.outward.unitize()?, b.outward.unitize()?);
    let along = ua.cross(ub);
    let sine_squared = along.length_squared();
    let tol = det::sin(kernel.tolerances.ang_tol_rad());
    // Parallel within the angular tolerance, or to working precision (no direction to unitize).
    if sine_squared <= tol * tol || sine_squared < crate::math::EFF_ZERO_SQ {
        return Ok(None);
    }
    // The point of both planes nearest the origin: with n = ua × ub and d the planes' offsets,
    // p = (da (ub × n) + db (n × ua)) / |n|^2, for p . ua = da (ua . (ub × n) = n . n), p . ub = db
    // and p . n = 0. It is built from n alone, not from 1 - (ua . ub)^2, which loses its digits
    // to cancellation as the planes near parallel.
    let (da, db) = (a.point.dot(ua), b.point.dot(ub));
    let point = ((ub.cross(along) * da) + (along.cross(ua) * db)) * (1.0 / sine_squared);
    // Planes so near parallel (under a tiny angular tolerance) that rounding moves the point off
    // either plane by more than the zone tolerance meet in no line this precision can place; nor
    // do planes whose point overflows (a NaN residual fails the test).
    let zone = kernel.tolerances.zone_tol_3d;
    if !(point.distance_along(a.point, ua).abs() <= zone
        && point.distance_along(b.point, ub).abs() <= zone)
    {
        return Ok(None);
    }
    Ok(Some(Line3 {
        point,
        direction: along.unitize()?,
    }))
}

/// Where two lines in one plane cross, or `None` when they are parallel within the angular
/// tolerance.
fn crossing(
    kernel: &Kernel,
    (p, d): (Point3, Vec3),
    (q, e): (Point3, Vec3),
) -> Result<Option<Point3>> {
    let n = d.cross(e);
    let n2 = n.length_squared();
    let sine = det::sin(kernel.tolerances.ang_tol_rad());
    if n2 <= sine * sine {
        return Ok(None);
    }
    let r = q - p;
    let (t, s) = (r.cross(e).dot(n) / n2, r.cross(d).dot(n) / n2);
    let (on_first, on_second) = (p + (d * t), q + (e * s));
    // Lines meant to cross in a plane do; skew ones are not this polygon's plane.
    if (on_first - on_second).length() > kernel.tolerances.zone_tol_3d {
        return Err(SolidError::InvalidInput {
            operation: MOVE,
            reason: "the line is not in the polygon's plane",
        });
    }
    Ok(Some(on_first))
}

/// The index after `i` among `n`, going round.
fn next(i: usize, n: usize) -> usize {
    if i + 1 >= n {
        0
    } else {
        i + 1
    }
}

/// The index before `i` among `n`, going round.
fn before(i: usize, n: usize) -> usize {
    if i == 0 {
        n.saturating_sub(1)
    } else {
        i - 1
    }
}

/// Moves edge `edge` of `polygon` (from corner `edge` to the corner after it) onto `line`, and
/// meets the edges beside it again there: the two corners of the edge slide along their
/// neighbouring edges to the line. The sheet grows where the line lies outside the polygon and
/// shrinks where it lies inside. `None` when the edge is not parallel to the line within the
/// angular tolerance, or a neighbouring edge is.
///
/// # Errors
/// [`SolidError::InvalidInput`] for fewer than three or more than [`MAX_CORNERS`] corners, a
/// corner or line that is not finite, an edge index past the corners, two corners at one place
/// where an edge's direction is needed, or a line that is not in the polygon's plane (it does
/// not meet a neighbouring edge within the zone tolerance).
pub fn move_edge_onto_line(
    kernel: &Kernel,
    polygon: &[Point3],
    edge: usize,
    line: &Line3,
) -> Result<Option<Vec<Point3>>> {
    let bad = |reason| SolidError::InvalidInput {
        operation: MOVE,
        reason,
    };
    let n = polygon.len();
    if !(3..=MAX_CORNERS).contains(&n) {
        return Err(bad("a polygon has three or more corners, and not too many"));
    }
    if !polygon.iter().all(|p| finite(*p)) || !finite(line.point) || !finite(line.direction) {
        return Err(bad("corners and the line must be finite"));
    }
    // Before `next(edge, n)`, whose `edge + 1` would overflow at `usize::MAX`.
    if edge >= n {
        return Err(bad("an edge past the corners"));
    }
    let corner = |i: usize| {
        polygon
            .get(i)
            .copied()
            .ok_or_else(|| bad("an edge past the corners"))
    };
    let (k, k1) = (edge, next(edge, n));
    let (a, b) = (corner(k)?, corner(k1)?);
    let along = line.direction.unitize()?;
    let sine = det::sin(kernel.tolerances.ang_tol_rad());
    if (b - a).unitize()?.cross(along).length() > sine {
        return Ok(None);
    }
    let (p, q) = (corner(before(k, n))?, corner(next(k1, n))?);
    let line_of =
        |from: Point3, to: Point3| -> Result<(Point3, Vec3)> { Ok((from, (to - from).unitize()?)) };
    let target = (line.point, along);
    let Some(new_a) = crossing(kernel, line_of(p, a)?, target)? else {
        return Ok(None);
    };
    let Some(new_b) = crossing(kernel, line_of(b, q)?, target)? else {
        return Ok(None);
    };
    let moved = polygon
        .iter()
        .enumerate()
        .map(|(i, c)| {
            if i == k {
                new_a
            } else if i == k1 {
                new_b
            } else {
                *c
            }
        })
        .collect();
    Ok(Some(moved))
}

const CYLINDER: &str = "surface::mid_joint::plane_meets_cylinder";
const CONICS: &str = "surface::mid_joint::ellipse_in_frame";
const ALONG: &str = "surface::mid_joint::along_axis_to_plane";
const ONTO: &str = "surface::mid_joint::onto_cylinder";
const RIM: &str = "surface::mid_joint::circle_off_plane";
const BANDS: &str = "surface::mid_joint::circle_joint_bands";
const COVER: &str = "surface::mid_joint::band_coverage";

/// An ellipse in space: its centre and two semi-axes at right angles (a circle when they are
/// equally long).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ellipse3 {
    /// The centre.
    pub centre: Point3,
    /// The first semi-axis: from the centre to the ellipse, the longer one.
    pub major: Vec3,
    /// The second semi-axis, at right angles to the first.
    pub minor: Vec3,
}

/// Where a plane meets a cylinder: what the halfway plane of a flat wall and the halfway
/// cylinder of a round wall have in common (the curve their joint lies on), or where a bore
/// crosses a flat wall's halfway plane (the edge of the hole the sheet carries).
#[derive(Debug, Clone, PartialEq)]
pub enum PlaneCylinder {
    /// The plane runs along the axis (the normal at right angles to it to working precision,
    /// [`EFF_ZERO`](crate::math::EFF_ZERO): a line tilted by any more leaves the cylinder): the
    /// lines it cuts the cylinder in, two, or one where it touches the cylinder (within the zone
    /// tolerance).
    Lines(Vec<Line3>),
    /// The plane crosses the axis: the exact ellipse, whose minor semi-axis is the radius and
    /// whose major one is the radius over the cosine of the angle `θ` between the plane's normal
    /// and the axis. `square`: `r·tan θ` is no more than the zone tolerance, so the circle of the
    /// radius about the centre square to the axis (a round sheet's end carried to the centre)
    /// lies within the zone tolerance of the plane along the axis everywhere (it leaves the plane
    /// by `r·tan θ·cos φ` at the angle `φ` from the major axis), and of the ellipse (the semi-axes
    /// differ by `r·(1 − cos θ) / cos θ`, no more than `r·tan θ`); a circle-only joint may be made
    /// on it. `tilted`: the plane's normal and the axis are not parallel to working precision
    /// (`sin θ` of [`EFF_ZERO`](crate::math::EFF_ZERO) or more), however small the tilt: a bore
    /// so tilted opens the two faces of a wall in two ellipses side by side, a bore not tilted in
    /// one circle.
    Ellipse {
        /// The curve.
        ellipse: Ellipse3,
        /// Whether a circle-only joint may be made on the curve: `r·tan θ` within the zone
        /// tolerance.
        square: bool,
        /// Whether the plane is tilted from square to the axis at all (to working precision).
        tilted: bool,
    },
}

/// Where `plane` meets the cylinder of `radius` about the axis through `axis_point` along
/// `axis`. `None` when the plane runs along the axis farther from it than the radius (and the
/// zone tolerance).
///
/// Along the axis (the normal `n` and the unit axis `a` at right angles to working precision),
/// the plane lies `d` from the axis and cuts the cylinder in the lines along `a` through its foot
/// on the plane moved `±r·√((1 − d/r)(1 + d/r))` along `a × n` (`√(r² − d²)`, without squaring
/// `r`). Across it, the axis meets the plane at the centre; the minor semi-axis `r` runs along
/// `a × n` (any direction in the plane when the two are parallel to working precision) and the
/// major one `r / |a · n|` along `n × (a × n)`: a point `x·m + y·M` from the centre lies
/// `√(x² + (a · n)² y²)` from the axis, `r` on the ellipse. A plane tilted within the angular
/// tolerance still gets its exact ellipse: the tolerance does not turn a section into another.
///
/// # Errors
/// [`SolidError::InvalidInput`] for a plane, axis or radius that is not finite, a radius that is
/// not positive, a normal or axis of zero length, lines or an ellipse that cannot be placed in
/// finite numbers (a crossing so shallow that the ellipse overflows), an ellipse whose centre, as
/// placed, lies farther from the plane than the zone tolerance (an axis point so far from the
/// plane that the travel to it rounds the plane's offset away).
pub fn plane_meets_cylinder(
    kernel: &Kernel,
    plane: &OutwardPlane,
    axis_point: Point3,
    axis: Vec3,
    radius: f64,
) -> Result<Option<PlaneCylinder>> {
    let bad = |reason| SolidError::InvalidInput {
        operation: CYLINDER,
        reason,
    };
    if !(finite(plane.point)
        && finite(plane.outward)
        && finite(axis_point)
        && finite(axis)
        && radius.is_finite())
    {
        return Err(bad("the plane, the axis and the radius must be finite"));
    }
    if radius <= 0.0 {
        return Err(bad("the radius must be positive"));
    }
    let (n, a) = (plane.outward.unitize()?, axis.unitize()?);
    let cosine = a.dot(n);
    let zone = kernel.tolerances.zone_tol_3d;
    if cosine.abs() <= crate::math::EFF_ZERO {
        // Along the axis: the axis's direction in the plane, and the way across it there.
        let along = (a - (n * cosine)).unitize()?;
        let across = along.cross(n).unitize()?;
        let d = axis_point.distance_along(plane.point, n);
        if d.abs() > radius + zone {
            return Ok(None);
        }
        let foot = axis_point - (n * d);
        let lines: Vec<Line3> = if d.abs() >= radius - zone {
            vec![Line3 {
                point: foot,
                direction: along,
            }]
        } else {
            // √(r² − d²) as r·√((1 − q)(1 + q)), q = d / r in (−1, 1): no square of r to
            // overflow.
            let q = d / radius;
            let half = radius * ((1.0 - q) * (1.0 + q)).sqrt();
            [half, -half]
                .into_iter()
                .map(|s| Line3 {
                    point: foot + (across * s),
                    direction: along,
                })
                .collect()
        };
        if !lines.iter().all(|l| finite(l.point)) {
            return Err(bad(
                "the lines the plane cuts the cylinder in cannot be placed in finite numbers",
            ));
        }
        return Ok(Some(PlaneCylinder::Lines(lines)));
    }
    // The axis meets the plane at the centre.
    let t = plane.point.distance_along(axis_point, n) / cosine;
    let centre = axis_point + (a * t);
    // The exact ellipse whatever the tilt: the minor semi-axis along a × n, the major across it.
    // Only when a × n has no direction to working precision (the plane square to the axis), any
    // direction in the plane will do, and the ellipse is the circle.
    let across = a.cross(n);
    let (minor, major, tilted) = if let Ok(m) = across.unitize() {
        (m * radius, n.cross(m) * (radius / cosine.abs()), true)
    } else {
        let other = if n.x.abs() < 0.9 {
            Vec3::new(1.0, 0.0, 0.0)
        } else {
            Vec3::new(0.0, 1.0, 0.0)
        };
        let m = n.cross(other).unitize()?;
        (m * radius, n.cross(m) * radius, false)
    };
    if !(finite(centre) && finite(major)) {
        return Err(bad(
            "the plane crosses the cylinder too shallowly to place the ellipse",
        ));
    }
    // The centre as placed must lie on the plane: an axis given far from where it meets the plane
    // (the plane z = 1, the axis's point at z = −1e16) carries a travel that rounds away the
    // plane's own offset, and its centre would miss the plane (z = 0) while every number stays
    // finite.
    if centre.distance_along(plane.point, n).abs() > zone {
        return Err(bad(
            "the axis's point lies too far from the plane to place the centre on it in floating point",
        ));
    }
    // r·tan θ = r·(sin θ / cos θ), sin θ = |a × n| of the unit vectors: no square of the radius
    // to overflow (a square cut of any finite radius gives 0). Not tilted: 0 exactly.
    let spread = if tilted {
        radius * (across.length() / cosine.abs())
    } else {
        0.0
    };
    let square = spread <= zone;
    Ok(Some(PlaneCylinder::Ellipse {
        ellipse: Ellipse3 {
            centre,
            major,
            minor,
        },
        square,
        tilted,
    }))
}

/// A rational quadratic arc in a plane frame's coordinates: from `a` to `b` with the control
/// point `apex` weighted `w` (the ends weighted 1). A quarter of an ellipse is one exactly.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Conic2 {
    /// Its start.
    pub a: [f64; 2],
    /// Its control point.
    pub apex: [f64; 2],
    /// Its end.
    pub b: [f64; 2],
    /// The control point's weight.
    pub w: f64,
}

/// `ellipse` read in `frame` (dropped onto the frame's plane along its normal, when it lies in
/// another, which keeps an ellipse an ellipse) as its four quarters, exact rational quadratic
/// arcs, running counter-clockwise in the frame's coordinates: from the end of one semi-axis to
/// the next, the control point at the corner of the box the two span, weighted `cos 45°`. Two
/// semi-axes `U` and `V` that are conjugate (a circle's two radii at right angles, mapped by any
/// affine map) give the ellipse `c + U cos t + V sin t`, which those quarters are.
///
/// # Errors
/// [`SolidError::InvalidInput`] for an ellipse or frame that is not finite, an ellipse that is a
/// segment or a point in the frame (its plane at right angles to the frame's), or one so small
/// for its distance from the frame's origin that its quarters' points, placed in the frame's
/// coordinates, no longer span it (the area they span off its own by more than a millionth).
pub fn ellipse_in_frame(frame: &Frame, ellipse: &Ellipse3) -> Result<[Conic2; 4]> {
    if !(finite(ellipse.centre) && finite(ellipse.major) && finite(ellipse.minor)) {
        return Err(SolidError::InvalidInput {
            operation: CONICS,
            reason: "the ellipse must be finite",
        });
    }
    // Checks the frame, too.
    let c = in_frame(frame, ellipse.centre)?;
    // A vector's coordinates: its components along the frame's axes, read directly (adding it to
    // a distant origin first would round a short vector away).
    let read = |v: Vec3| [v.dot(frame.x), v.dot(frame.y)];
    let (u, mut v) = (read(ellipse.major), read(ellipse.minor));
    let turn = u[0] * v[1] - u[1] * v[0];
    let size = (u[0].abs() + u[1].abs()).max(v[0].abs() + v[1].abs());
    if !turn.is_finite() || turn.abs() <= size * size * 1e-12 {
        return Err(SolidError::InvalidInput {
            operation: CONICS,
            reason: "the ellipse is edge-on to the frame's plane",
        });
    }
    // Counter-clockwise: the second semi-axis a quarter turn on from the first.
    if turn < 0.0 {
        v = [-v[0], -v[1]];
    }
    let at = |s: f64, t: f64, d: [f64; 2], e: [f64; 2]| {
        [c[0] + s * d[0] + t * e[0], c[1] + s * d[1] + t * e[1]]
    };
    let (e0, e1, e2, e3) = (
        at(1.0, 0.0, u, v),
        at(0.0, 1.0, u, v),
        at(-1.0, 0.0, u, v),
        at(0.0, -1.0, u, v),
    );
    // The points as placed: the semi-axes they span (half the way between opposite ends) must
    // still be the ellipse's. Far from the frame's origin, adding a short semi-axis to the centre
    // rounds it away (a unit circle about (2^54, 0): every end at x = 2^54), and the quarters
    // would be a point or a segment.
    let half = |p: [f64; 2], q: [f64; 2]| [0.5 * (p[0] - q[0]), 0.5 * (p[1] - q[1])];
    let (pu, pv) = (half(e0, e2), half(e1, e3));
    let placed = pu[0] * pv[1] - pu[1] * pv[0];
    if !(placed.is_finite() && (placed - turn.abs()).abs() <= turn.abs() * 1e-6) {
        return Err(SolidError::InvalidInput {
            operation: CONICS,
            reason: "the ellipse is too small for its distance from the frame's origin",
        });
    }
    let w = std::f64::consts::FRAC_1_SQRT_2;
    let quarter = |a: [f64; 2], apex: [f64; 2], b: [f64; 2]| Conic2 { a, apex, b, w };
    Ok([
        quarter(e0, at(1.0, 1.0, u, v), e1),
        quarter(e1, at(-1.0, 1.0, u, v), e2),
        quarter(e2, at(-1.0, -1.0, u, v), e3),
        quarter(e3, at(1.0, -1.0, u, v), e0),
    ])
}

/// How far `point` lies from `plane` measured along `axis` (in the axis's units of length, signed:
/// positive where the plane lies ahead along the axis). `None` when the axis runs along the plane
/// within the angular tolerance.
///
/// # Errors
/// [`SolidError::InvalidInput`] for a point, plane or axis that is not finite, a normal or
/// axis of zero length, or a distance too large to represent.
pub fn along_axis_to_plane(
    kernel: &Kernel,
    plane: &OutwardPlane,
    point: Point3,
    axis: Vec3,
) -> Result<Option<f64>> {
    if !(finite(plane.point) && finite(plane.outward) && finite(point) && finite(axis)) {
        return Err(SolidError::InvalidInput {
            operation: ALONG,
            reason: "the plane, the point and the axis must be finite",
        });
    }
    let (n, a) = (plane.outward.unitize()?, axis.unitize()?);
    let cosine = a.dot(n);
    if cosine.abs() <= det::sin(kernel.tolerances.ang_tol_rad()) {
        return Ok(None);
    }
    let distance = plane.point.distance_along(point, n) / cosine;
    if !distance.is_finite() {
        return Err(SolidError::InvalidInput {
            operation: ALONG,
            reason: "the distance along the axis to the plane is too large to represent",
        });
    }
    Ok(Some(distance))
}

/// The farthest the whole circle `centre + radius·(cos t·x + sin t·y)` (`x` and `y` its frame's
/// unit axes, at right angles) lies from `plane`, exactly and with no sampling: with `n` the plane's
/// unit normal and `m` the circle's (`x × y`, unitized), a point of the circle lies
/// `n · (centre − p) + radius·(cos t (n · x̂) + sin t (n · ŷ))` from it, whose largest size over `t`
/// is `|n · (centre − p)| + radius·√(1 − (n · m)²)`. The root is taken as `|n × m|` (the sine of
/// the angle between the two planes), which is the same number without the cancellation of
/// `1 − (n · m)²` at a small tilt.
///
/// # Errors
/// [`SolidError::InvalidInput`] for a plane, centre, axis or radius that is not finite, a
/// negative radius, a normal of zero length, axes with no normal (parallel or of zero length), or
/// a distance too large to represent.
pub fn circle_off_plane(
    plane: &OutwardPlane,
    centre: Point3,
    x: Vec3,
    y: Vec3,
    radius: f64,
) -> Result<f64> {
    let bad = |reason| SolidError::InvalidInput {
        operation: RIM,
        reason,
    };
    if !(finite(plane.point)
        && finite(plane.outward)
        && finite(centre)
        && finite(x)
        && finite(y)
        && radius.is_finite())
    {
        return Err(bad("the plane, the circle and its radius must be finite"));
    }
    if radius < 0.0 {
        return Err(bad("the radius must not be negative"));
    }
    let n = plane.outward.unitize()?;
    let m = x
        .cross(y)
        .unitize()
        .map_err(|_| bad("the circle's axes must span a plane"))?;
    let off = centre.distance_along(plane.point, n).abs() + radius * n.cross(m).length();
    if !off.is_finite() {
        return Err(bad(
            "the circle's distance from the plane is too large to represent",
        ));
    }
    Ok(off)
}

/// Whether the whole circle of [`circle_off_plane`] lies within `tol` of `plane`.
///
/// # Errors
/// Those of [`circle_off_plane`], and a tolerance that is not finite or is negative.
pub fn circle_on_plane(
    plane: &OutwardPlane,
    centre: Point3,
    x: Vec3,
    y: Vec3,
    radius: f64,
    tol: f64,
) -> Result<bool> {
    if !(tol.is_finite() && tol >= 0.0) {
        return Err(SolidError::InvalidInput {
            operation: RIM,
            reason: "the tolerance must be finite and not negative",
        });
    }
    Ok(circle_off_plane(plane, centre, x, y, radius)? <= tol)
}

/// `point` moved straight out from (or in toward) the axis through `axis_point` along `axis`
/// onto the cylinder of `radius` about it: the same place along the axis and the same angle
/// round it. The point moves only across the axis, by its radial offset `p − a ((p − o) · a)`
/// read from the point itself: no foot on the axis is rebuilt, so a reference point far along the
/// axis does not round the point's own place along it away.
///
/// # Errors
/// [`SolidError::InvalidInput`] for a point, axis or radius that is not finite, a radius that is
/// not positive, an axis of zero length, a point on the axis (no way out from it), or a result
/// that cannot be placed in finite numbers.
pub fn onto_cylinder(axis_point: Point3, axis: Vec3, radius: f64, point: Point3) -> Result<Point3> {
    let bad = |reason| SolidError::InvalidInput {
        operation: ONTO,
        reason,
    };
    if !(finite(axis_point) && finite(axis) && finite(point) && radius.is_finite()) {
        return Err(bad("the point, the axis and the radius must be finite"));
    }
    if radius <= 0.0 {
        return Err(bad("the radius must be positive"));
    }
    let a = axis.unitize()?;
    let rel = point - axis_point;
    let radial = rel - (a * rel.dot(a));
    let out = radial
        .unitize()
        .map_err(|_| bad("the point lies on the axis"))?;
    let moved = point + (out * (radius - radial.length()));
    if !finite(moved) {
        return Err(bad("the point moved onto the cylinder is not finite"));
    }
    Ok(moved)
}

/// A circle a flat sheet is joined to a round wall on, read in the flat sheet's frame: its
/// centre (on the wall's axis), the joint's radius (the wall's halfway radius), and the round
/// wall's inner and outer radii.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JointCircle {
    /// The centre, on the round wall's axis.
    pub centre: Point2,
    /// The joint's radius: the round wall's halfway radius.
    pub radius: f64,
    /// The round wall's inner radius.
    pub inner: f64,
    /// The round wall's outer radius.
    pub outer: f64,
}

/// The regions a circle joint is made with ([`circle_joint_bands`]), each about the circle's
/// centre, in the flat sheet's frame.
#[derive(Debug, Clone, PartialEq)]
pub struct JointBands {
    /// The disc of the round wall's outer radius: a plate the wall stands on closes its sheet
    /// over it (the wall's foot is the joint's).
    pub outer_disc: Region2,
    /// The disc of the joint's radius: what that plate's sheet leaves open.
    pub joint_disc: Region2,
    /// The disc of the wall's inner radius: what the floor of a bore keeps of its sheet.
    pub inner_disc: Region2,
    /// The ring from the inner radius out to the joint's: what the floor's sheet gains (its own
    /// holes stay open).
    pub rim: Region2,
    /// The ring from the inner radius to the outer (the wall's foot): what the floor of a bore
    /// takes away from its sheet before it gains the rim, so the sheet's other parts are kept.
    pub foot: Region2,
    /// The ring just outside the wall, as wide as the wall is thick: a plate reaches all the way
    /// round the wall when its sheet covers all of it.
    pub outside: Region2,
    /// The band just inside the bore, as wide as the wall is thick (the whole disc of the inner
    /// radius when the bore is narrower): a floor reaches all the way round when its sheet covers
    /// all of it.
    pub inside: Region2,
}

/// How much of a band a sheet covers ([`band_coverage`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Coverage {
    /// None of it.
    Clear,
    /// Some of it, not all.
    Part,
    /// All of it.
    Whole,
}

/// The full circle of `r` about `c`, one counter-clockwise arc from angle 0.
fn circle_loop(c: Point2, r: f64) -> Loop2 {
    Loop2 {
        segs: vec![Seg2::Arc {
            center: c,
            radius: r,
            start: 0.0,
            sweep: TAU,
        }],
    }
}

/// The regions circle joint `c` is made with: the discs of the wall's outer radius, of the
/// joint's and of the wall's inner radius, the rings from the inner radius to the joint's and to
/// the outer radius, the ring a wall thickness wide just outside the wall and the band a wall thickness wide just inside
/// the bore. Circles are exact full arcs; holes run clockwise.
///
/// # Errors
/// [`SolidError::InvalidInput`] for a circle that is not finite, radii not ordered `0 < inner ≤
/// radius ≤ outer` with `inner < outer`, or a band too wide to represent.
pub fn circle_joint_bands(c: &JointCircle) -> Result<JointBands> {
    let bad = |reason| SolidError::InvalidInput {
        operation: BANDS,
        reason,
    };
    if !(c.centre.x.is_finite()
        && c.centre.y.is_finite()
        && c.radius.is_finite()
        && c.inner.is_finite()
        && c.outer.is_finite())
    {
        return Err(bad("the circle must be finite"));
    }
    if c.inner <= 0.0 || c.radius < c.inner || c.outer < c.radius || c.outer <= c.inner {
        return Err(bad(
            "the radii must run 0 < inner <= radius <= outer, inner < outer",
        ));
    }
    let width = c.outer - c.inner;
    let beyond = c.outer + width;
    if !beyond.is_finite() {
        return Err(bad("the band outside the wall is too wide to represent"));
    }
    let disc = |r: f64| Region2 {
        outer: circle_loop(c.centre, r),
        holes: Vec::new(),
    };
    let ring = |from: f64, to: f64| Region2 {
        outer: circle_loop(c.centre, to),
        holes: vec![circle_loop(c.centre, from).reversed()],
    };
    Ok(JointBands {
        outer_disc: disc(c.outer),
        joint_disc: disc(c.radius),
        inner_disc: disc(c.inner),
        rim: ring(c.inner, c.radius),
        foot: ring(c.inner, c.outer),
        outside: ring(c.outer, beyond),
        inside: if c.inner > width {
            ring(c.inner - width, c.inner)
        } else {
            disc(c.inner)
        },
    })
}

/// The area `regions` cover: each region's outer loop's area less its holes', summed (loops
/// read whichever way they run).
///
/// # Errors
/// [`SolidError::InvalidInput`] for a malformed segment.
pub fn regions_area(regions: &[Region2]) -> Result<f64> {
    Ok(regions_area_bounded(regions)?.value)
}

/// [`regions_area`] with a proved bound on its rounding: each loop's own bound, and the sum's,
/// `gamma(k + 1)` times the sum of the loops' sizes for `k` loops (Higham §3.1).
fn regions_area_bounded(regions: &[Region2]) -> Result<Area> {
    let mut value = 0.0;
    let mut bound = 0.0;
    let mut size = 0.0;
    let mut terms = 0;
    for r in regions {
        for (i, lp) in r.loops().enumerate() {
            let a = lp.signed_area()?;
            let v = a.value.abs();
            value += if i == 0 { v } else { -v };
            bound += a.bound;
            size += v;
            terms += 1;
        }
    }
    Ok(Area {
        value,
        bound: bound + gamma(terms + 1) * size,
    })
}

/// A length a segment does not exceed: a line's and an arc's own (`|r · sweep|`), a Bézier's or
/// a conic's control polygon (the curve lies in the polygon's convex hull, so is no longer).
fn length_at_most(s: &Seg2) -> f64 {
    match s {
        Seg2::Line { a, b } => a.distance(*b),
        Seg2::Arc { radius, sweep, .. } => (radius * sweep).abs(),
        Seg2::Cubic { p0, p1, p2, p3 } => p0.distance(*p1) + p1.distance(*p2) + p2.distance(*p3),
        Seg2::Conic { a, apex, b, .. } => a.distance(*apex) + apex.distance(*b),
        Seg2::Bezier { n, p } => {
            let used = usize::from(*n) + 1;
            p.iter()
                .take(used)
                .zip(p.iter().skip(1).take(used.saturating_sub(1)))
                .map(|(x, y)| x.distance(*y))
                .sum()
        }
    }
}

/// How much of `band` a sheet covers, from `touched`, what of the sheet lies in the band (the
/// two intersected): [`Coverage::Clear`] for an area of at most `tol²` (`tol` a length),
/// [`Coverage::Whole`] when it falls short of the band's area by at most `tol` times the band's
/// perimeter (outer loop and holes) plus the two areas' proved rounding bounds, else
/// [`Coverage::Part`]. The allowance is the most a sheet whose edges lie within `tol` of the
/// band's edges can leave uncovered: a strip `tol` wide along every edge of the band.
///
/// # Errors
/// [`SolidError::InvalidInput`] for a `tol` that is not finite or is negative, a malformed
/// segment, or a band whose allowance is not finite.
pub fn band_coverage(touched: &[Region2], band: &Region2, tol: f64) -> Result<Coverage> {
    let bad = |reason| SolidError::InvalidInput {
        operation: COVER,
        reason,
    };
    if !tol.is_finite() || tol < 0.0 {
        return Err(bad("the tolerance must be finite and not negative"));
    }
    let touched = regions_area_bounded(touched)?;
    if touched.value <= tol * tol {
        return Ok(Coverage::Clear);
    }
    let whole = regions_area_bounded(std::slice::from_ref(band))?;
    let perimeter: f64 = band.loops().flat_map(|l| &l.segs).map(length_at_most).sum();
    let allowance = tol * perimeter + whole.bound + touched.bound;
    if !allowance.is_finite() {
        return Err(bad("the band's edge is too long to represent"));
    }
    Ok(if whole.value - touched.value <= allowance {
        Coverage::Whole
    } else {
        Coverage::Part
    })
}

/// The area `regions` cover when more than `tol²` (`tol` a length), else 0: what of a sheet is
/// still filled over openings once its joints are made.
///
/// # Errors
/// [`SolidError::InvalidInput`] for a `tol` that is not finite or is negative, or a malformed
/// segment.
pub fn area_left(regions: &[Region2], tol: f64) -> Result<f64> {
    if !tol.is_finite() || tol < 0.0 {
        return Err(SolidError::InvalidInput {
            operation: COVER,
            reason: "the tolerance must be finite and not negative",
        });
    }
    let left = regions_area(regions)?;
    Ok(if left > tol * tol { left } else { 0.0 })
}

#[cfg(test)]
#[path = "mid_joint_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
