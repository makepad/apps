//! (not upstream) A closed surface's seam turned into the widest gap of its face's
//! boundary: the surface placed again about its own axis so that its angle parameter
//! starts where the face does not reach, or on the face's own seam.
//!
//! Upstream: none (solidcore's STEP reader, #2578). The idea is SolidCraft's reader
//! (`crates/step/src/topology/swept.rs` `widest_gap`, `common_angle`, `span`,
//! `crates/step/src/topology/frames.rs` `about_axis`, `quarters_turned`,
//! `turn_frames`, and `crates/geom/src/brep/form.rs` `tube_turned`, at a5b71ca2;
//! MIT OR Apache-2.0) and the frame step-brep's `seam_frame` and `face_seam_point`
//! choose for SMLib's import (left as they are for #2585). The computations are the
//! kernel's own: the face's exact parameter window
//! ([`crate::surface::step_window::face_window`]), [`Axis2Placement`] and
//! [`Surface::transform`].
//!
//! | Rust                      | SolidCraft                                                   |
//! |---------------------------|--------------------------------------------------------------|
//! | [`seam_into_widest_gap`]  | `swept::span` (a closed conic's start), `frames::turn_frames` (the turn), `form::tube_turned` |
//! | [`PlacedSeam`]            | the turned frame and `Span::Turn { start }`                  |
//! | [`ClosedSeam`]            | `swept::widest_gap`'s `(start, width)`, `common_angle`        |
//!
//! Deviations: not a port. See [`seam_into_widest_gap`] for the rules. SolidCraft and
//! step-brep take the boundary's angles from sampled points (step-brep 17 an edge, for
//! cylinders and cones only); here they are the face's window from each edge's
//! extrema, for every closed kind. SolidCraft starts a closed profile where the face
//! starts (the end of the gap); the seam here goes in the gap's middle, as SMLib's
//! import puts it, so the face keeps half the gap on either side of it.

use crate::error::{Result, SolidError};
use crate::geom::axis2_placement::Axis2Placement;
use crate::geom::extent1d::Extent1d;
use crate::kernel::Kernel;
use crate::math::det;
use crate::math::{rad_to_deg, Point2, Point3, Vec2, PI};
use crate::surface::step_window::{face_window, BoundaryEdge, WindowMargin};
use crate::surface::surface::{Surface, SurfaceKind};

const OP: &str = "surface::step_seam::seam_into_widest_gap";

/// One turn, in degrees (the STEP angles' period).
const TURN: f64 = 360.0;

/// A quarter turn, in degrees.
const QUARTER: f64 = 90.0;

/// Where the seam of one closed direction of a surface goes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClosedSeam {
    /// The seam's angle in degrees, in `[0, 360)`, in the input surface's STEP
    /// parameter of that direction; `None` when the seam stays where it is (the face
    /// covers the full turn and no seam point is given).
    pub angle: Option<f64>,
    /// The gap the face leaves in that direction, in degrees: its minimum in
    /// `[0, 360)` is where the gap starts, its length is the gap's width (its maximum
    /// may pass 360). `None` when the face covers the full turn.
    pub gap: Option<Extent1d>,
}

/// A closed surface with its seam in the widest gap of a face's boundary.
#[derive(Debug, Clone)]
pub struct PlacedSeam {
    /// The input surface turned about its own axis so that its STEP u (the angle
    /// about the axis) is 0 at [`Self::u`]'s angle: the same geometry, its point at
    /// `(u, v)` the input's at `(u + angle, v)`. The input itself (a copy) when the
    /// seam stays where it is.
    pub surface: Surface,
    /// The seam about the axis (STEP u).
    pub u: ClosedSeam,
    /// For a torus closed round its tube, the seam round the tube (STEP v): the
    /// face's v lies within `[angle - 360, angle]`. `None` for the other surfaces.
    pub v: Option<ClosedSeam>,
}

/// `surface` placed so that its seam lies in the widest gap of the face bounded by
/// `loops` and `vertices`, or through `seam_point` where the face covers the full
/// turn; `tol` is the distance within which the boundary lies on the surface.
///
/// `loops` and `vertices` are the face's edge loops, oriented as
/// [`BoundaryEdge`] says, and the points of its vertex loops (an apex, a pole), as
/// [`face_window`] takes them.
///
/// **Closed surfaces.** A cone or cylinder, sphere, torus or surface of revolution
/// whose STEP u domain is a full turn: u is the angle in degrees about the Z axis of
/// the surface's position, from its X axis, or for a surface of revolution from its
/// profile (which the kernel keeps on the position's X/Z plane, on either side of the
/// axis; a profile off such a plane is not taken). A torus whose STEP v domain is a
/// full turn is closed round its tube too: v is the tube angle in degrees from the
/// outer equator.
///
/// **The gap.** A face is connected, so the angles it covers in a closed direction
/// are one arc: its window there ([`face_window`] without margin: each edge's
/// extremes found exactly, unwound along the loops). The gap is the rest of the turn,
/// from the window's end to its start one period on; a window of a full period (a
/// loop that goes round, or a boundary that spans the turn) leaves none.
///
/// **The seam** goes in the middle of the gap. The surface is turned about its own
/// axis by that angle ([`Surface::transform`] with the rigid motion that takes its
/// position onto the turned one, so every kind keeps its own data): the new X axis is
/// `cos a X + sin a Y`, with the sine and cosine taken in degrees after an exact
/// reduction to the octant, so a seam on a quarter line gets exact axes. Where the
/// face covers the full turn, the seam stays where it is, unless `seam_point` is
/// given: then the new X axis is exactly the unit radial direction of `seam_point`
/// (normally a vertex of the face's seam edge). A seam point is not used where the
/// face leaves a gap.
///
/// **Round a torus's tube.** STEP measures the tube angle from the outer equator,
/// and the kernel's torus keeps that (its evaluation has no tube start), so the seam
/// in v is no placement: [`PlacedSeam::v`] gives its angle, and the face's v lies
/// within `[angle - 360, angle]` (for
/// [`crate::surface::torus::Torus::adjust_step_uv_domain`]). A sphere's v (latitude)
/// and the v of the other surfaces are not closed.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for a `tol` that is negative or not finite, a
/// `seam_point` that is not finite or (where it is used) within `tol` of the axis or
/// of the centre circle of a torus's tube, an edge interval that is not finite, a
/// surface that is not one of the closed kinds or is not closed about its axis, or a
/// surface of revolution whose profile's middle point is within `tol` of the axis.
/// [`SolidError::Unsupported`] for a surface of revolution whose profile is not on a
/// plane through its axis. Those of [`face_window`], [`Surface::evaluate_step_point`]
/// and [`Surface::transform`].
pub fn seam_into_widest_gap(
    k: &Kernel,
    surface: &Surface,
    loops: &[Vec<BoundaryEdge<'_>>],
    vertices: &[Point3],
    seam_point: Option<Point3>,
    tol: f64,
) -> Result<PlacedSeam> {
    if !(tol.is_finite() && tol >= 0.0) {
        return Err(SolidError::invalid_input(
            OP,
            "tolerance negative or not finite",
        ));
    }
    if seam_point.is_some_and(|p| !(p.x.is_finite() && p.y.is_finite() && p.z.is_finite())) {
        return Err(SolidError::invalid_input(OP, "seam point not finite"));
    }
    if loops
        .iter()
        .flatten()
        .any(|e| !(e.interval.min().is_finite() && e.interval.max().is_finite()))
    {
        return Err(SolidError::invalid_input(OP, "edge interval not finite"));
    }
    let closed = closed(k, surface, tol)?;
    let frame = &closed.frame;
    let window = face_window(k, surface, loops, vertices, WindowMargin::default(), tol)?;

    // About the axis, with the seam point's radial direction where it is used.
    let (u, through) = match gap(window.u_interval()) {
        Some(gap) => (gap_seam(gap), None),
        None => match seam_point {
            None => (
                ClosedSeam {
                    angle: None,
                    gap: None,
                },
                None,
            ),
            Some(p) => {
                let q = in_plane(frame, p);
                if q.length() <= tol {
                    return Err(SolidError::invalid_input(OP, "seam point on the axis"));
                }
                let radial = (frame.x_axis() * q.x + frame.y_axis() * q.y).unitize()?;
                (
                    ClosedSeam {
                        angle: Some(angle_of(q)),
                        gap: None,
                    },
                    Some(radial * closed.side),
                )
            }
        },
    };

    let v = match closed.tube {
        None => None,
        Some(major) => Some(match gap(window.v_interval()) {
            Some(gap) => gap_seam(gap),
            None => ClosedSeam {
                angle: match seam_point {
                    None => None,
                    Some(p) => {
                        let g = in_tube(frame, major, p);
                        if g.length() <= tol {
                            return Err(SolidError::invalid_input(
                                OP,
                                "seam point on the centre circle of the torus's tube",
                            ));
                        }
                        Some(angle_of(g))
                    }
                },
                gap: None,
            },
        }),
    };

    let mut placed = surface.clone();
    if let Some(angle) = u.angle {
        // The position turned by the seam's angle about its own axis.
        let x = through.unwrap_or_else(|| {
            let (sin, cos) = sin_cos_deg(angle);
            (frame.x_axis() * cos + frame.y_axis() * sin) * closed.side
        });
        let position = &closed.position;
        let turned = Axis2Placement::new(position.origin(), x, position.z_axis().cross(x));
        placed.transform(k, &Axis2Placement::from_to(position, &turned), None)?;
    }
    Ok(PlacedSeam {
        surface: placed,
        u,
        v,
    })
}

/// A closed surface's position, the frame its STEP u is measured in (the position's
/// origin and Z axis, u = 0 along its X axis, or for a surface of revolution whose
/// profile lies on the other side of the axis, along -X: `side` -1), and for a torus
/// closed round its tube, its major radius.
struct Closed {
    position: Axis2Placement,
    frame: Axis2Placement,
    side: f64,
    tube: Option<f64>,
}

fn closed(k: &Kernel, surface: &Surface, tol: f64) -> Result<Closed> {
    let (rev, major) = match surface.kind() {
        SurfaceKind::Cone(c) => (c.rev(), None),
        SurfaceKind::Sphere(s) => (s.base(), None),
        SurfaceKind::Torus(t) => (t.base(), Some(t.major_radius())),
        SurfaceKind::SurfOfRevolution(r) => (r.as_ref(), None),
        _ => {
            return Err(SolidError::invalid_input(
                OP,
                "not a cone, cylinder, sphere, torus or surface of revolution",
            ))
        }
    };
    let domain = rev.anal_uv_domain;
    if domain.u_interval().length() < TURN {
        return Err(SolidError::invalid_input(
            OP,
            "the surface is not closed about its axis",
        ));
    }
    let position = rev.position;
    let side = if let SurfaceKind::SurfOfRevolution(r) = surface.kind() {
        // u = 0 is the profile, which lies on the position's X/Z plane, on one side.
        if !r.planar_generator() {
            return Err(SolidError::Unsupported {
                operation: OP,
                reason: "a surface of revolution whose profile is not on a plane through its axis",
            });
        }
        let middle = surface.evaluate_step_point(k, Point2::new(0.0, domain.v_interval().mid()))?;
        let x = (middle - position.origin()).dot(position.x_axis());
        if x.abs() <= tol {
            return Err(SolidError::invalid_input(
                OP,
                "the profile's middle point is on the axis",
            ));
        }
        x.signum()
    } else {
        1.0
    };
    let frame = Axis2Placement::new(
        position.origin(),
        position.x_axis() * side,
        position.y_axis() * side,
    );
    Ok(Closed {
        position,
        frame,
        side,
        tube: major.filter(|_| domain.v_interval().length() >= TURN),
    })
}

/// The gap a face's window `covered` leaves in a closed direction: from its end to
/// its start one period on, or `None` for a full period.
fn gap(covered: Extent1d) -> Option<Extent1d> {
    let width = TURN - covered.length();
    if width <= 0.0 {
        return None;
    }
    let start = wrap(covered.max());
    Some(Extent1d::from_min_max(start, start + width))
}

/// The seam in the middle of `gap`.
fn gap_seam(gap: Extent1d) -> ClosedSeam {
    ClosedSeam {
        angle: Some(wrap(gap.min() + 0.5 * gap.length())),
        gap: Some(gap),
    }
}

/// A point's coordinates on the X and Y axes of `frame`, from its origin.
fn in_plane(frame: &Axis2Placement, p: Point3) -> Vec2 {
    let d = p - frame.origin();
    Vec2::new(d.dot(frame.x_axis()), d.dot(frame.y_axis()))
}

/// A point's place in its torus's tube: its distance from the axis less the major
/// radius, and its height (the tube angle is its angle).
fn in_tube(frame: &Axis2Placement, major: f64, p: Point3) -> Vec2 {
    let d = p - frame.origin();
    Vec2::new(in_plane(frame, p).length() - major, d.dot(frame.z_axis()))
}

/// `a` in `[0, 360)`.
fn wrap(a: f64) -> f64 {
    let r = a.rem_euclid(TURN);
    if r >= TURN {
        0.0
    } else {
        r
    }
}

/// The angle of `q` (not zero) in degrees in `[0, 360)`: the arc tangent of the
/// smaller coordinate over the larger, placed in its octant, so the angle of a point
/// on an axis is an exact multiple of 90.
fn angle_of(q: Vec2) -> f64 {
    let (ax, ay) = (q.x.abs(), q.y.abs());
    let a = if ay <= ax {
        rad_to_deg(det::atan(ay / ax))
    } else {
        QUARTER - rad_to_deg(det::atan(ax / ay))
    };
    wrap(if q.x >= 0.0 {
        if q.y >= 0.0 {
            a
        } else {
            TURN - a
        }
    } else if q.y >= 0.0 {
        0.5 * TURN - a
    } else {
        0.5 * TURN + a
    })
}

/// `(sin a, cos a)` of `a` in degrees: `a` reduced exactly to within 45 degrees of a
/// quarter line, so a quarter line gets exact values.
fn sin_cos_deg(a: f64) -> (f64, f64) {
    let a = wrap(a);
    let quarter = (a / QUARTER).round();
    // (exact: below 45 degrees nothing is taken off, and above it a and the quarter
    // line are within a factor of two)
    let r = a - QUARTER * quarter;
    let (s, c) = det::sin_cos(r * (PI / 180.0));
    if quarter == 1.0 {
        (c, -s)
    } else if quarter == 2.0 {
        (-s, -c)
    } else if quarter == 3.0 {
        (-c, s)
    } else {
        (s, c)
    }
}

#[cfg(test)]
#[path = "step_seam_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
