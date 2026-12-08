//! The joint between two mid-sheets for an application: the line two halfway planes meet in, and
//! a sheet's boundary edge moved onto it; the curve a halfway plane meets a halfway cylinder (or a
//! bore) in, an ellipse read in a sheet's frame as exact quarters, and a round sheet's end carried
//! along its axis ([`solidcore::surface::mid_joint`], at the kernel's angular and zone
//! tolerances). Ops converts the arrays; the kernel computes. [`join_on_circles`] is the
//! construction of a flat sheet's circle joints: the kernel's regions about each circle and its
//! coverage test, sequenced with the exact planar booleans.

use solidcore::prism::profile as kp;
use solidcore::surface::face_pair::OutwardPlane as KernelPlane;
use solidcore::surface::mid_joint::{
    along_axis_to_plane as kernel_along_axis, area_left, band_coverage as kernel_band_coverage,
    circle_joint_bands, circle_on_plane as kernel_circle_on_plane,
    ellipse_in_frame as kernel_ellipse_in_frame, move_edge_onto_line as kernel_move_edge,
    onto_cylinder as kernel_onto_cylinder, plane_meets_cylinder as kernel_plane_meets_cylinder,
    planes_meeting as kernel_planes_meeting, Coverage, Ellipse3, JointCircle as KernelJointCircle,
    Line3, PlaneCylinder as KernelPlaneCylinder,
};
use solidcore::surface::mid_sheet::Frame as KernelFrame;
use solidcore::Vec3;
use solidcore_convert as convert;
use solidcore_record::brep::{Brep, Curve};
use solidcore_record::{Region2, Vec2};

use crate::boolean::BooleanOp;
use crate::error::status;
use crate::face_pair::OutwardPlane;
use crate::mid_sheet::Frame;
use crate::prism::planar_regions_boolean;
use crate::session::{run, Answer};
use crate::Result;

/// An ellipse in space: its centre and two semi-axes at right angles (a circle when they are
/// equally long).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ellipse {
    /// The centre.
    pub centre: [f64; 3],
    /// The first semi-axis, the longer one.
    pub major: [f64; 3],
    /// The second semi-axis, at right angles to the first.
    pub minor: [f64; 3],
}

/// Where a plane meets a cylinder ([`plane_meets_cylinder`]).
#[derive(Clone, Debug, PartialEq)]
pub enum PlaneCylinder {
    /// The plane runs along the axis (to working precision): the lines it cuts the cylinder in
    /// (one where it touches).
    Lines(Vec<Line>),
    /// The plane crosses the axis: the exact ellipse, whatever the tilt.
    Ellipse {
        /// The curve.
        ellipse: Ellipse,
        /// Whether a circle-only joint may be made on it: the radius times the tangent of the
        /// plane's tilt from square to the axis is within the zone tolerance, so the circle of the
        /// radius square to the axis (a round sheet's end) lies within it of the plane and of the
        /// ellipse.
        square: bool,
        /// Whether the plane is tilted from square to the axis at all, to working precision (a
        /// bore so tilted opens a wall's two faces in two ellipses side by side), however small
        /// the tilt.
        tilted: bool,
    },
}

impl Answer for PlaneCylinder {}

/// A rational quadratic arc in a plane frame: from `a` to `b`, control point `apex` weighted `w`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Conic {
    /// Its start.
    pub a: [f64; 2],
    /// Its control point.
    pub apex: [f64; 2],
    /// Its end.
    pub b: [f64; 2],
    /// The control point's weight.
    pub w: f64,
}

impl Answer for [Conic; 4] {}

/// A line: a point on it and its unit direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    /// A point on the line.
    pub point: [f64; 3],
    /// The line's unit direction.
    pub direction: [f64; 3],
}

fn vec(a: [f64; 3]) -> Vec3 {
    Vec3::new(a[0], a[1], a[2])
}

fn array(v: Vec3) -> [f64; 3] {
    [v.x, v.y, v.z]
}

fn plane(p: &OutwardPlane) -> KernelPlane {
    KernelPlane {
        point: vec(p.point),
        outward: vec(p.outward),
    }
}

/// The line two planes meet in, or `None` when they are parallel within the kernel's angular
/// tolerance, whichever way they face.
///
/// # Errors
/// The kernel's refusal of a point or normal that is not finite, or a normal of zero length
/// ([`crate::Error::Status`]).
pub fn planes_meeting(a: &OutwardPlane, b: &OutwardPlane) -> Result<Option<Line>> {
    run("mid_joint::planes_meeting", |k| {
        Ok(
            kernel_planes_meeting(k, &plane(a), &plane(b))?.map(|l| Line {
                point: array(l.point),
                direction: array(l.direction),
            }),
        )
    })
}

/// Edge `edge` of the planar polygon `polygon` (from its corner `edge` to the next) moved onto
/// `line`, with the edges beside it met again there: the sheet grows where the line lies outside
/// the polygon and shrinks where it lies inside. `None` when the edge is not parallel to the line
/// within the angular tolerance, or a neighbouring edge is.
///
/// # Errors
/// The kernel's refusal ([`crate::Error::Status`]) of fewer than three or too many corners, a
/// corner or line that is not finite, an edge past the corners, two corners at one place, or a
/// line outside the polygon's plane.
pub fn move_edge_onto_line(
    polygon: &[[f64; 3]],
    edge: usize,
    line: &Line,
) -> Result<Option<Vec<[f64; 3]>>> {
    let corners: Vec<Vec3> = polygon.iter().copied().map(vec).collect();
    let line = Line3 {
        point: vec(line.point),
        direction: vec(line.direction),
    };
    run("mid_joint::move_edge_onto_line", |k| {
        Ok(kernel_move_edge(k, &corners, edge, &line)?
            .map(|moved| moved.into_iter().map(array).collect()))
    })
}

fn line(l: &Line3) -> Line {
    Line {
        point: array(l.point),
        direction: array(l.direction),
    }
}

/// Where `plane` meets the cylinder of `radius` about the axis through `axis_point` along `axis`
/// ([`solidcore::surface::mid_joint::plane_meets_cylinder`]): lines when the plane runs along the
/// axis, an ellipse (a circle when square) when it crosses it. `None` when it runs along the axis
/// clear of the cylinder.
///
/// # Errors
/// The kernel's refusal ([`crate::Error::Status`]) of a plane, axis or radius that is not finite,
/// a radius that is not positive, a normal or axis of zero length, or a crossing too shallow to
/// place.
pub fn plane_meets_cylinder(
    on: &OutwardPlane,
    axis_point: [f64; 3],
    axis: [f64; 3],
    radius: f64,
) -> Result<Option<PlaneCylinder>> {
    run("mid_joint::plane_meets_cylinder", |k| {
        let met = kernel_plane_meets_cylinder(k, &plane(on), vec(axis_point), vec(axis), radius)?;
        Ok(met.map(|m| match m {
            KernelPlaneCylinder::Lines(lines) => {
                PlaneCylinder::Lines(lines.iter().map(line).collect())
            }
            KernelPlaneCylinder::Ellipse {
                ellipse,
                square,
                tilted,
            } => PlaneCylinder::Ellipse {
                ellipse: Ellipse {
                    centre: array(ellipse.centre),
                    major: array(ellipse.major),
                    minor: array(ellipse.minor),
                },
                square,
                tilted,
            },
        }))
    })
}

/// `ellipse` read in frame `f` as four exact quarters running counter-clockwise
/// ([`solidcore::surface::mid_joint::ellipse_in_frame`]).
///
/// # Errors
/// The kernel's refusal ([`crate::Error::Status`]) of an ellipse or frame that is not finite, or
/// an ellipse edge-on to the frame's plane.
pub fn ellipse_in_frame(f: &Frame, ellipse: &Ellipse) -> Result<[Conic; 4]> {
    let frame = KernelFrame {
        origin: vec(f.origin),
        x: vec(f.x),
        y: vec(f.y),
    };
    let ellipse = Ellipse3 {
        centre: vec(ellipse.centre),
        major: vec(ellipse.major),
        minor: vec(ellipse.minor),
    };
    run("mid_joint::ellipse_in_frame", |_| {
        Ok(kernel_ellipse_in_frame(&frame, &ellipse)?.map(|q| Conic {
            a: q.a,
            apex: q.apex,
            b: q.b,
            w: q.w,
        }))
    })
}

/// How far `point` lies from `plane` along `axis`, signed
/// ([`solidcore::surface::mid_joint::along_axis_to_plane`]); `None` when the axis runs along the
/// plane.
///
/// # Errors
/// The kernel's refusal ([`crate::Error::Status`]) of input that is not finite, or a normal or
/// axis of zero length.
pub fn along_axis_to_plane(
    on: &OutwardPlane,
    point: [f64; 3],
    axis: [f64; 3],
) -> Result<Option<f64>> {
    run("mid_joint::along_axis_to_plane", |k| {
        kernel_along_axis(k, &plane(on), vec(point), vec(axis))
    })
}

/// Whether some open edge of `sheet` (an edge with one use: its rim, not a seam) is a circle lying
/// whole within `tol` of `on`: the kernel's exact bound of the circle's distance from the plane
/// ([`solidcore::surface::mid_joint::circle_on_plane`]), no points sampled. An edge that is not a
/// circle answers no (an arc is bounded by its whole circle).
///
/// # Errors
/// The kernel's refusal ([`crate::Error::Status`]) of a plane or circle that is not finite, a
/// normal of zero length, a circle frame with no normal, or a tolerance that is not finite or is
/// negative.
pub fn rim_on_plane(sheet: &Brep, on: &OutwardPlane, tol: f64) -> Result<bool> {
    run("mid_joint::rim_on_plane", |_| {
        for edge in sheet.edges.iter().filter(|e| e.uses.len() == 1) {
            let Curve::Circle { frame, radius } = &edge.curve else {
                continue;
            };
            let (centre, x, y) = (vec(frame.origin), vec(frame.x_axis), vec(frame.y_axis));
            if kernel_circle_on_plane(&plane(on), centre, x, y, *radius, tol)? {
                return Ok(true);
            }
        }
        Ok(false)
    })
}

/// `point` moved straight out from (or in toward) the axis onto the cylinder of `radius`
/// ([`solidcore::surface::mid_joint::onto_cylinder`]).
///
/// # Errors
/// The kernel's refusal ([`crate::Error::Status`]) of input that is not finite, a radius that is
/// not positive, an axis of zero length, or a point on the axis.
pub fn onto_cylinder(
    axis_point: [f64; 3],
    axis: [f64; 3],
    radius: f64,
    point: [f64; 3],
) -> Result<[f64; 3]> {
    run("mid_joint::onto_cylinder", |_| {
        Ok(array(kernel_onto_cylinder(
            vec(axis_point),
            vec(axis),
            radius,
            vec(point),
        )?))
    })
}

/// A circle a flat sheet is to be joined to a round wall on, in the flat sheet's frame: its
/// centre (on the wall's axis), the joint's radius (the wall's halfway radius) and the round
/// wall's inner and outer radii.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JointCircle {
    /// The centre, on the round wall's axis.
    pub centre: Vec2,
    /// The joint's radius: the round wall's halfway radius.
    pub radius: f64,
    /// The round wall's inner radius.
    pub inner: f64,
    /// The round wall's outer radius.
    pub outer: f64,
}

/// A flat sheet with its circle joints made ([`join_on_circles`]).
#[derive(Clone, Debug, PartialEq)]
pub struct CircleJoints {
    /// What the sheet covers, ended on each circle joined.
    pub shared: Vec<Region2>,
    /// What of it is still filled over openings (mm²).
    pub filled_over: f64,
    /// The circles it was joined on (indices into those given).
    pub joined: Vec<usize>,
    /// The circles it was not joined on because the flat wall does not reach all the way round
    /// the round wall (indices into those given).
    pub partial: Vec<usize>,
}

/// The tolerance the joints' region booleans close their loops to (mm).
const JOIN_TOLERANCE: f64 = 1e-7;

/// How much of `band` the sheet `shared` covers: the kernel's `band_coverage` of the two
/// intersected.
fn covers(shared: &[Region2], band: &kp::Region2, tol: f64) -> Result<Coverage> {
    let touched = planar_regions_boolean(
        shared,
        &[convert::record_region2(band)],
        BooleanOp::Intersect,
        JOIN_TOLERANCE,
    )?;
    let touched: Vec<kp::Region2> = touched.iter().map(convert::region2).collect();
    kernel_band_coverage(&touched, band, tol).map_err(status)
}

/// A flat sheet `shared` (with `filled`, where it is filled over openings, `filled_over` mm² of
/// them) ended on each of `circles`, on the side the flat wall lies: a plate a tube stands on (or
/// a ring round a tube) reaches in to the circle from outside (`(shared ∪ disc(outer)) −
/// disc(radius)`), the floor of a bore (a cup's bottom) out to it from inside (`(shared −
/// (disc(outer) − disc(inner))) ∪ (disc(radius) − disc(inner))`: only the wall's foot is taken
/// away, so the sheet's other parts are kept, and only the ring from the floor's rim at the bore
/// out to the circle is added, so holes in the floor stay open). What the faces left open of the
/// round wall's foot is the joint's, not an opening filled over. The regions are the kernel's
/// ([`circle_joint_bands`](solidcore::surface::mid_joint::circle_joint_bands)), combined by exact
/// planar booleans ([`planar_regions_boolean`]); `tol` (a length) is how small an area counts as
/// none.
///
/// Only a flat wall that reaches all the way round the round wall is joined to it: the sheet
/// covers the whole band a wall thickness wide beside the wall (outside it for a plate, inside
/// the bore for a floor; [`band_coverage`](solidcore::surface::mid_joint::band_coverage)). A
/// plate the tube stands at the edge of would otherwise gain the tube's foot past its own
/// outline; such a circle is `partial`, and the sheet keeps its own edge there. A circle whose
/// bands the sheet does not touch is neither joined nor partial. Once the sheet is empty the
/// circles left are neither.
///
/// # Errors
/// The kernel's refusal ([`crate::Error::Status`]) of a circle that is not finite or whose radii
/// are not ordered, or of a malformed region; those of [`planar_regions_boolean`].
pub fn join_on_circles(
    shared: &[Region2],
    filled: &[Region2],
    filled_over: f64,
    circles: &[JointCircle],
    tol: f64,
) -> Result<CircleJoints> {
    let regions = |x: &[Region2], y: &kp::Region2, op: BooleanOp| {
        planar_regions_boolean(x, &[convert::record_region2(y)], op, JOIN_TOLERANCE)
    };
    let mut out = shared.to_vec();
    let mut left = filled.to_vec();
    let mut joined = Vec::new();
    let mut partial = Vec::new();
    for (i, c) in circles.iter().enumerate() {
        if out.is_empty() {
            break;
        }
        let bands = circle_joint_bands(&KernelJointCircle {
            centre: convert::vec2(c.centre),
            radius: c.radius,
            inner: c.inner,
            outer: c.outer,
        })
        .map_err(status)?;
        let outside = covers(&out, &bands.outside, tol)?;
        let inside = if outside == Coverage::Clear {
            covers(&out, &bands.inside, tol)?
        } else {
            Coverage::Clear
        };
        if outside == Coverage::Part || inside == Coverage::Part {
            partial.push(i);
            continue;
        }
        if outside == Coverage::Whole {
            let closed = regions(&out, &bands.outer_disc, BooleanOp::Union)?;
            out = regions(&closed, &bands.joint_disc, BooleanOp::Subtract)?;
            if !left.is_empty() {
                left = regions(&left, &bands.outer_disc, BooleanOp::Subtract)?;
            }
        } else if inside == Coverage::Whole {
            // Only the wall's foot is taken away: the floor keeps what lies inside the bore, and
            // the sheet's other parts (clear of the band outside the wall, so not this floor) are
            // kept for the circles after.
            let kept = regions(&out, &bands.foot, BooleanOp::Subtract)?;
            // The ring between the floor's rim (the bore) and the circle: the floor's own holes
            // are left as they are.
            out = regions(&kept, &bands.rim, BooleanOp::Union)?;
            if !left.is_empty() {
                left = regions(&left, &bands.foot, BooleanOp::Subtract)?;
            }
        } else {
            continue;
        }
        joined.push(i);
    }
    let filled_over = if joined.is_empty() || filled.is_empty() {
        filled_over
    } else {
        let left: Vec<kp::Region2> = left.iter().map(convert::region2).collect();
        area_left(&left, tol).map_err(status)?
    };
    Ok(CircleJoints {
        shared: out,
        filled_over,
        joined,
        partial,
    })
}

#[cfg(test)]
#[path = "mid_joint_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
