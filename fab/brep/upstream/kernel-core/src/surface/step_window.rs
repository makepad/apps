//! (not upstream) A face's STEP parameter window from its boundary: the box in the
//! surface's STEP (u, v) parameters that the face's bounding edges span on it, each
//! edge's extremes found exactly, unwound along the surface's periodic directions.
//!
//! Upstream: none (solidcore's STEP reader, #2578). The idea is SolidCraft's reader
//! (`crates/step/src/topology/swept.rs` `span`, `range`, `trimmed_range`,
//! `widest_gap`, `common_angle`, `crates/step/src/topology.rs` `Builder::extent` and
//! `face_extent`, and `crates/geom/src/brep/form.rs` `extent`, at a5b71ca2; MIT OR
//! Apache-2.0), which samples each edge; here each edge's extremes are its
//! stationary points. The computations are the kernel's own: a point's parameters
//! are [`Surface::step_inversion_unbounded`]'s, the rates [`Surface::evaluate_step`]'s
//! where they have no closed form (on a copy that evaluates outside the surface's
//! current domain, as the inversion reads it), the edges' pieces their exact NURB
//! Bezier segments
//! ([`create_bez_segments`]) or their lines and conic arcs, and the stationary points
//! without a closed form are certified roots solved by
//! [`LocalSolve1d::solve_by_bisection`].
//!
//! | Rust                 | SolidCraft                                                  |
//! |----------------------|-------------------------------------------------------------|
//! | [`face_window`]      | `form::extent`, `Builder::extent`, `face_extent`; `swept::span`, `range`, `trimmed_range`, `widest_gap`, `common_angle` (a swept surface's profile range is its window's v) |
//! | [`BoundaryEdge`]     | `form::extent`'s `(&Curve, [f64; 2], bool)` loop entries    |
//! | [`WindowMargin`]     | `swept::MARGIN` (and step-brep's 5 %): ops' choice now      |
//!
//! Deviations: not a port. Recursion: halving a piece of an edge to decide its turn
//! round a period stops at [`MAX_SPLIT_DEPTH`] levels; the root isolation is a loop
//! over an explicit stack, at most [`MAX_ISOLATION_DEPTH`] halvings deep and
//! [`MAX_ISOLATION_BRACKETS`] brackets long.

use crate::curve::curve::{Curve, CurveKind};
use crate::error::surface::SurfaceFailure;
use crate::error::{Result, SolidError};
use crate::geom::axis2_placement::Axis2Placement;
use crate::geom::extent1d::Extent1d;
use crate::geom::extent2d::Extent2d;
use crate::geom::local_solve1d::{EvalFunction, FunctionValue, LocalSolve1d};
use crate::kernel::Kernel;
use crate::math::det;
use crate::math::{Point2, Point3, Vec3, EFF_ZERO};
use crate::nurbs::b_spline_surface::p1::LocationType;
use crate::nurbs::b_spline_surface_n_lib::EvaluateFlags;
use crate::nurbs::crv_basic::Curve as NurbCurve;
use crate::nurbs::math::{CPoint, NOW};
use crate::nurbs::nurbs_crv::create_bez_segments;
use crate::surface::surface::{Surface, SurfaceKind};
use crate::surface::surface_point_solve::p2::with_out_of_bounds_enabled;

const OP: &str = "surface::step_window::face_window";

/// The STEP period of an angle, in degrees.
const PERIOD: f64 = 360.0;

/// Levels a piece of an edge is halved to decide its turn round a period (each level
/// halves the piece's parameter range; a piece is decided once it turns by at most
/// half a period).
pub const MAX_SPLIT_DEPTH: usize = 12;

/// Halvings a piece of an edge always gets before its turn is read off its ends: a
/// whole turn has equal ends, its quarters do not.
const MIN_SPLIT_DEPTH: usize = 2;

/// Halvings of a bracket in the certified root isolation ([`roots`]): past them the
/// bracket is below the rounding of the piece's parameter (`2^-60`), and its middle
/// stands for the roots in it.
pub const MAX_ISOLATION_DEPTH: usize = 60;

/// Brackets the certified root isolation of one polynomial may visit
/// ([`roots`]); more is an error (`Unsupported`), never a silent loss.
pub const MAX_ISOLATION_BRACKETS: usize = 1 << 16;

/// Regula falsi steps for a stationary point without a closed form (each step keeps
/// at most 85 % of the bracket, so 200 steps reach the parameter's rounding).
const ROOT_STEPS: u64 = 200;

/// One edge of a face's boundary loop, as the loop uses it: the edge's curve, its
/// STEP interval on that curve and the direction the loop runs along it.
///
/// A face's loops are lists of these in loop order, each edge running on from where
/// the one before it ends. The loops are oriented as they bound the face: the face
/// lies on their left about the surface's STEP normal `Su x Sv` (a file's
/// `FACE_BOUND.orientation` applied, and every loop reversed when the face's
/// `same_sense` is false).
#[derive(Debug, Clone, Copy)]
pub struct BoundaryEdge<'a> {
    /// The edge's curve (for a `CIRCLE` or an `ELLIPSE` the full conic), whose STEP
    /// parameters [`Self::interval`] is in (those of [`Curve::evaluate_step_point`]).
    pub curve: &'a Curve,
    /// The edge's STEP interval on [`Self::curve`], lower parameter first: the
    /// [`crate::curve::step_edge::StepEdgeInterval::interval`] of
    /// [`crate::curve::step_edge::edge_interval`].
    pub interval: Extent1d,
    /// The loop runs along the curve's parameter, from the interval's minimum to its
    /// maximum; when false, from the maximum down to the minimum.
    pub forward: bool,
}

/// The margin [`face_window`] adds on each side of the face's box, in the surface's
/// STEP units per direction (degrees for an angle, lengths or the profile's own
/// parameter otherwise). Ops chooses it; the default is none.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WindowMargin {
    /// Added below the box's u minimum and above its maximum.
    pub u: f64,
    /// Added below the box's v minimum and above its maximum.
    pub v: f64,
}

/// The STEP (u, v) window of a face on `surface`: the box its boundary spans, plus
/// `margin`, as [`Surface::adjust_step_uv_domain`] takes it.
///
/// `loops` are the face's edge loops ([`BoundaryEdge`]), the outer loop first;
/// `vertices` the points of its vertex loops (an apex or a pole); `tol` the distance
/// within which the boundary lies on the surface.
///
/// **Exact.** Between its stationary points an edge's u and v are monotone, so an
/// edge's extremes are at its ends or where `du/dt` or `dv/dt` vanishes. Those are
/// found in closed form for lines and conics (`ELLIPSE`, `CIRCLE`) on a plane (the
/// extremes of `(P - O) . X` and `(P - O) . Y`), on a cone or cylinder (the height)
/// and on a sphere (the latitude), and for the angle about the axis of every surface
/// of revolution (`((P - O) x P') . Z = 0`, a sine equation on a conic); a circle
/// about the axis is an iso line, a line keeps its angle, and a curve in a plane
/// through the axis keeps its angle and its profile parameter is monotone. The rest
/// (other curve kinds; a torus's tube angle, a revolution's profile parameter and an
/// extrusion's parameters off those cases) are certified: on each exact Bezier piece
/// of the edge (its NURB's segments, or its line and conic arcs) a polynomial whose
/// roots include every stationary point (the rate's numerator through the chain rule:
/// `X . P'` on a plane, `((P - O) x P') . Z` for the angle, `Z . P'` for a height or a
/// latitude; for a tube angle the square that clears its root; for a profile or an
/// extrusion parameter, where the point's meridian or cross-section coordinates are
/// stationary) has its roots isolated by Descartes' rule of signs on its Bernstein
/// coefficients, halving each bracket until it has no sign change or exactly one,
/// which [`LocalSolve1d::solve_by_bisection`] solves. Extra roots are harmless (they
/// only split a monotone piece); none is lost. Surfaces with no such polynomial
/// (B-spline surfaces and the other kinds) are refused.
///
/// **Units and parameterisations** are the kernel's STEP ones
/// ([`Surface::evaluate_step_point`], read with [`Surface::step_inversion_unbounded`],
/// whatever the surface's current domain): a plane's `O + u sx X + v sy Y`, a cone's or
/// cylinder's angle in degrees and height along the axis, a sphere's longitude and
/// latitude in degrees, a torus's angle about the axis and round the tube in degrees,
/// a surface of revolution's angle in degrees and its profile's STEP parameter, and
/// the natural parameters of the other kinds.
///
/// **Periodic directions** (the angle of every surface of revolution, a torus's tube
/// angle and the profile angle of a revolved conic) are unwound along each loop, and
/// each later loop is moved by whole periods to where the box over it and the loops
/// before it is smallest (into the period of the first). A direction that a loop goes
/// round, or that the boundary spans by a full turn, is exactly one period. A face
/// whose loops go round the angle once more one way than the other contains what lies
/// on their left: its box reaches it (a sphere's pole, a cone's apex, the end of a
/// revolution's profile on the axis; a torus's whole tube). At a point on the axis
/// the angle is undefined: the loop passes round it on the face's side, from the angle
/// it arrives along to the one it leaves along. A face without edge loops on a sphere
/// or a torus is the whole surface.
///
/// **The result's angles** are moved by whole periods to start in `[0, 360)`, and
/// then one period down if they end above 360, within the kernel's angular limits
/// `-360 <= min <= max <= 360` (as [`crate::curve::step_edge::edge_interval`] keeps an
/// arc): a band from 300 degrees over the seam to 60 is `-60..60`, a full turn from 90
/// degrees `-270..90`.
///
/// **The margin** is added on each side of every direction that is not a full turn,
/// never beyond a sphere's poles, a cone's apex or, for the other kinds, the
/// surface's maximum analytic domain ([`Surface::max_analytic_domain`]) in its
/// directions that are not periodic; an angle widened to a full turn or more is one
/// period.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for a `tol` or a margin that is negative or not
/// finite, an empty loop, an edge interval that is not finite or ends below its start,
/// an edge or vertex farther than `tol` from a plane, cone, cylinder, sphere, torus or
/// surface of revolution,
/// no edge loop on a surface that is not closed, a face whose loops wind round the
/// angle more than once more one way than the other, or that reaches a side its
/// surface does not close (a cylinder bounded by one circle).
/// [`SolidError::Unsupported`] for a loop through a point on the axis along the axis,
/// an edge without a closed form on a surface without a polynomial for its stationary
/// points (a B-spline surface, an extrusion of a profile not across its direction), an
/// edge curve without an exact NURB, and a root isolation past
/// [`MAX_ISOLATION_BRACKETS`]. Those of [`Surface::step_inversion_unbounded`],
/// [`Surface::evaluate_step`], [`Surface::max_analytic_domain`], the surface's copy
/// for evaluation and the curves' evaluations.
pub fn face_window(
    k: &Kernel,
    surface: &Surface,
    loops: &[Vec<BoundaryEdge<'_>>],
    vertices: &[Point3],
    margin: WindowMargin,
    tol: f64,
) -> Result<Extent2d> {
    if !(tol.is_finite() && tol >= 0.0) {
        return Err(SolidError::invalid_input(
            OP,
            "tolerance negative or not finite",
        ));
    }
    if !(margin.u.is_finite() && margin.u >= 0.0 && margin.v.is_finite() && margin.v >= 0.0) {
        return Err(SolidError::invalid_input(
            OP,
            "margin negative or not finite",
        ));
    }
    let map = Map::of(surface, tol)?;
    if loops.is_empty() {
        return map.whole();
    }

    let mut boxes: Vec<LoopBox> = Vec::new();
    for edges in loops {
        boxes.push(loop_box(k, &map, edges)?);
    }

    let mut window = [Range::empty(), Range::empty()];
    for (d, range) in window.iter_mut().enumerate() {
        for b in &boxes {
            let Some(r) = b.ranges.get(d).copied().flatten() else {
                continue;
            };
            *range = if map.periodic(d) && range.is_set() {
                range.union(&r.shifted_beside(range))
            } else {
                range.union(&r)
            };
        }
    }
    for &p in vertices {
        let q = map.params(k, p)?;
        for (d, range) in window.iter_mut().enumerate() {
            if let (false, Some(x)) = (map.periodic(d), q.get(d)) {
                range.add(x);
            }
        }
    }

    // a full turn round a periodic direction is one period
    let mut full = [false, false];
    for (d, f) in full.iter_mut().enumerate() {
        let wound = boxes.iter().any(|b| b.winding(d) != 0);
        let span = window.get(d).map_or(0.0, Range::length);
        *f = map.periodic(d) && (wound || span >= PERIOD);
    }

    // loops round the axis more one way than the other: the face reaches what closes
    // the surface on their left
    for d in 0..2 {
        let net: i64 = boxes.iter().map(|b| b.winding(d)).sum();
        if net == 0 {
            continue;
        }
        if net.abs() > 1 {
            return Err(SolidError::invalid_input(
                OP,
                "loops winding round the surface more than once",
            ));
        }
        // the left of a loop running up u is above it; of one running up v, below u
        let other = 1 - d;
        if map.periodic(other) {
            if let Some(f) = full.get_mut(other) {
                *f = true;
            }
            continue;
        }
        let up = d == 0 && net > 0;
        let bound = map.closing_bound(k, other, up)?;
        if let Some(r) = window.get_mut(other) {
            r.add(bound);
        }
    }

    let mut out = [Range::empty(), Range::empty()];
    for (d, o) in out.iter_mut().enumerate() {
        let r = window.get(d).copied().unwrap_or_default();
        if !r.is_set() {
            return Err(SolidError::invalid_input(OP, "a boundary without points"));
        }
        let m = if d == 0 { margin.u } else { margin.v };
        let (mut lo, mut hi) = (r.lo, r.hi);
        if full.get(d).copied().unwrap_or(false) {
            hi = lo + PERIOD;
        } else if map.periodic(d) {
            lo -= m;
            hi += m;
            if hi - lo >= PERIOD {
                hi = lo + PERIOD;
            }
        } else {
            let (min, max) = map.limits(k, d)?;
            lo = lo.min((lo - m).max(min));
            hi = hi.max((hi + m).min(max));
        }
        if map.periodic(d) {
            let turns = (lo / PERIOD).floor();
            lo -= turns * PERIOD;
            hi -= turns * PERIOD;
            if hi > PERIOD {
                lo -= PERIOD;
                hi -= PERIOD;
            }
        }
        *o = Range { lo, hi };
    }
    let [u, v] = out;
    Ok(Extent2d::from_bounds(u.lo, v.lo, u.hi, v.hi))
}

/// A closed range, empty while `lo > hi`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Range {
    lo: f64,
    hi: f64,
}

impl Default for Range {
    fn default() -> Self {
        Self::empty()
    }
}

impl Range {
    const fn empty() -> Self {
        Self {
            lo: f64::INFINITY,
            hi: f64::NEG_INFINITY,
        }
    }

    fn is_set(&self) -> bool {
        self.lo <= self.hi
    }

    fn add(&mut self, x: f64) {
        self.lo = self.lo.min(x);
        self.hi = self.hi.max(x);
    }

    fn union(&self, other: &Self) -> Self {
        Self {
            lo: self.lo.min(other.lo),
            hi: self.hi.max(other.hi),
        }
    }

    fn length(&self) -> f64 {
        if self.is_set() {
            self.hi - self.lo
        } else {
            0.0
        }
    }

    fn mid(&self) -> f64 {
        0.5 * (self.lo + self.hi)
    }

    fn shift(&self, by: f64) -> Self {
        Self {
            lo: self.lo + by,
            hi: self.hi + by,
        }
    }

    /// This range moved by the whole periods that make the box over it and `other`
    /// smallest: of the shift that brings its middle nearest `other`'s and the periods
    /// either side, the first smallest.
    fn shifted_beside(&self, other: &Self) -> Self {
        let n = ((other.mid() - self.mid()) / PERIOD).round();
        let mut best = self.shift(n * PERIOD);
        let mut best_len = best.union(other).length();
        for m in [n - 1.0, n + 1.0] {
            let cand = self.shift(m * PERIOD);
            let len = cand.union(other).length();
            if len < best_len {
                best = cand;
                best_len = len;
            }
        }
        best
    }
}

/// A loop's ranges (unwound in the periodic directions; `None` where no point of the
/// loop has the parameter) and how many times it goes round each periodic direction.
struct LoopBox {
    ranges: [Option<Range>; 2],
    windings: [i64; 2],
}

impl LoopBox {
    fn winding(&self, d: usize) -> i64 {
        self.windings.get(d).copied().unwrap_or(0)
    }
}

/// The surface's frame: origin, unit X, Y and Z (the axis of a surface of revolution).
#[derive(Debug, Clone, Copy)]
struct Frame {
    o: Point3,
    x: Vec3,
    y: Vec3,
    z: Vec3,
}

impl Frame {
    fn of(p: &Axis2Placement) -> Self {
        Self {
            o: p.origin(),
            x: p.x_axis(),
            y: p.y_axis(),
            z: p.z_axis(),
        }
    }

    /// A frame about the origin whose Z is the unit `z`.
    fn across(z: Vec3) -> Self {
        // X along the axis `z` is least along, made perpendicular
        let pick = if z.x.abs() <= z.y.abs() && z.x.abs() <= z.z.abs() {
            Vec3::X
        } else if z.y.abs() <= z.z.abs() {
            Vec3::Y
        } else {
            Vec3::Z
        };
        let x = (pick - pick.dot(z) * z).unitize().unwrap_or(Vec3::X);
        Self {
            o: Vec3::ZERO,
            x,
            y: z.cross(x),
            z,
        }
    }

    /// The angle of `w` about Z from X, in degrees.
    fn angle(&self, w: Vec3) -> f64 {
        det::atan2(w.dot(self.y), w.dot(self.x)).to_degrees()
    }

    /// `w` without its component along Z.
    fn radial(&self, w: Vec3) -> Vec3 {
        w - w.dot(self.z) * self.z
    }
}

/// A surface of revolution's v.
#[derive(Debug, Clone, Copy)]
enum Along {
    /// A cone's or cylinder's height along the axis; the radius is `radius + v tan`.
    Height { radius: f64, tan: f64 },
    /// A sphere's latitude.
    Latitude,
    /// A torus's angle round its tube, about its major circle of radius `major`.
    Tube { major: f64 },
    /// A surface of revolution's profile parameter, by the kernel's inversion;
    /// periodic for a conic profile.
    Profile { periodic: bool },
}

/// The surface's shape, as far as the stationary points of its parameters along a
/// curve depend on it.
enum Shape {
    /// A plane: u and v along its X and Y.
    Plane { frame: Frame },
    /// A surface of revolution: u the angle about Z (undefined on the axis), v by
    /// `along`.
    Revolved { frame: Frame, along: Along },
    /// A linear extrusion along the unit `dir`: u the profile's parameter (periodic
    /// for a conic profile), v along `dir`; `flat` when the profile lies in a plane
    /// across `dir`.
    Extruded {
        dir: Vec3,
        flat: bool,
        periodic: bool,
    },
    /// Any other kind: no polynomial for its parameters' stationary points.
    Other,
}

/// The surface, the tolerance of its boundary and its shape.
struct Map<'a> {
    surface: &'a Surface,
    /// A copy of the surface that evaluates outside its current domain instead of
    /// clamping to it, when the surface clamps: a boundary is read wherever it lies on
    /// the surface, as its points' parameters are.
    unclamped: Option<Surface>,
    tol: f64,
    shape: Shape,
}

impl<'a> Map<'a> {
    fn of(surface: &'a Surface, tol: f64) -> Result<Self> {
        let shape = match surface.kind() {
            SurfaceKind::Plane(s) => Shape::Plane {
                frame: Frame::of(s.position()),
            },
            SurfaceKind::Cone(s) => {
                let c = s.canonical();
                Shape::Revolved {
                    frame: Frame::of(&c.origin),
                    along: Along::Height {
                        radius: c.radius,
                        tan: det::tan(c.semi_angle_deg.to_radians()),
                    },
                }
            }
            SurfaceKind::Sphere(s) => Shape::Revolved {
                frame: Frame::of(s.base().position()),
                along: Along::Latitude,
            },
            SurfaceKind::Torus(s) => Shape::Revolved {
                frame: Frame::of(s.base().position()),
                along: Along::Tube {
                    major: s.major_radius(),
                },
            },
            SurfaceKind::SurfOfRevolution(s) => Shape::Revolved {
                frame: Frame::of(s.position()),
                along: Along::Profile {
                    periodic: matches!(s.gen_curve().map(Curve::kind), Some(CurveKind::Ellipse(_))),
                },
            },
            SurfaceKind::SurfOfExtrusion(s) => {
                match (s.gen_curve(), s.extrusion_vector().unitize()) {
                    (Some(profile), Ok(dir)) => Shape::Extruded {
                        dir,
                        flat: across(profile, dir),
                        periodic: matches!(profile.kind(), CurveKind::Ellipse(_)),
                    },
                    _ => Shape::Other,
                }
            }
            _ => Shape::Other,
        };
        Ok(Self {
            surface,
            unclamped: with_out_of_bounds_enabled(surface)?,
            tol,
            shape,
        })
    }

    const fn periodic(&self, d: usize) -> bool {
        match &self.shape {
            Shape::Revolved { along, .. } => {
                d == 0
                    || matches!(
                        along,
                        Along::Tube { .. } | Along::Profile { periodic: true }
                    )
            }
            Shape::Extruded { periodic, .. } => d == 0 && *periodic,
            Shape::Plane { .. } | Shape::Other => false,
        }
    }

    /// The window of a face without edge loops: the whole of a closed surface.
    fn whole(&self) -> Result<Extent2d> {
        match &self.shape {
            Shape::Revolved {
                along: Along::Latitude,
                ..
            } => Ok(Extent2d::from_bounds(0.0, -90.0, PERIOD, 90.0)),
            Shape::Revolved {
                along: Along::Tube { .. },
                ..
            } => Ok(Extent2d::from_bounds(0.0, 0.0, PERIOD, PERIOD)),
            _ => Err(SolidError::invalid_input(
                OP,
                "no edge loop on a surface that is not closed",
            )),
        }
    }

    /// How far a margin may move the ends of direction `d` (not periodic).
    fn limits(&self, k: &Kernel, d: usize) -> Result<(f64, f64)> {
        Ok(match &self.shape {
            Shape::Plane { .. } => (f64::NEG_INFINITY, f64::INFINITY),
            Shape::Revolved {
                along: Along::Latitude,
                ..
            } => (-90.0, 90.0),
            Shape::Revolved {
                along: Along::Height { radius, tan },
                ..
            } => {
                if *tan == 0.0 {
                    (f64::NEG_INFINITY, f64::INFINITY)
                } else if *tan > 0.0 {
                    // the side of the apex where the radius is positive
                    (-radius / tan, f64::INFINITY)
                } else {
                    (f64::NEG_INFINITY, -radius / tan)
                }
            }
            _ => {
                let m = self.surface.max_analytic_domain(k)?;
                let ivl = if d == 0 {
                    m.u_interval()
                } else {
                    m.v_interval()
                };
                (ivl.min(), ivl.max())
            }
        })
    }

    /// The end of direction `d` (not periodic) that closes the surface on the side
    /// `up` (towards larger values): a sphere's pole, a cone's apex, the end of a
    /// revolution's profile on its axis.
    fn closing_bound(&self, k: &Kernel, d: usize, up: bool) -> Result<f64> {
        let open =
            || SolidError::invalid_input(OP, "a face reaching a side its surface does not close");
        if d != 1 {
            return Err(open());
        }
        match &self.shape {
            Shape::Revolved {
                along: Along::Latitude,
                ..
            } => Ok(if up { 90.0 } else { -90.0 }),
            Shape::Revolved {
                along: Along::Height { radius, tan },
                ..
            } => {
                // the apex is above where the radius shrinks upwards
                if *tan == 0.0 || (*tan < 0.0) != up {
                    return Err(open());
                }
                Ok(-radius / tan)
            }
            Shape::Revolved {
                frame,
                along: Along::Profile { .. },
            } => {
                let m = self.surface.max_analytic_domain(k)?;
                let v = if up { m.v_max() } else { m.v_min() };
                let p = self
                    .surface
                    .evaluate_step_point(k, Point2::new(m.u_min(), v))?;
                if frame.radial(p - frame.o).length() <= self.tol {
                    Ok(v)
                } else {
                    Err(open())
                }
            }
            _ => Err(open()),
        }
    }

    /// The STEP parameters of `p`, the kernel's inversion without the surface's domain
    /// ([`Surface::step_inversion_unbounded`]); u `None` at a pole of a surface of
    /// revolution.
    fn params(&self, k: &Kernel, p: Point3) -> Result<Params> {
        match self.surface.step_inversion_unbounded(k, p, self.tol) {
            Ok((uv, location)) => {
                let pole =
                    matches!(self.shape, Shape::Revolved { .. }) && location == LocationType::Pole;
                Ok(Params {
                    u: (!pole).then_some(uv.x),
                    v: uv.y,
                })
            }
            Err(e) if is_off_surface(&e) => Err(SolidError::invalid_input(
                OP,
                "a boundary point off its surface",
            )),
            Err(e) => Err(e),
        }
    }

    /// The rates of u and v along the tangent `dp` at `p` (whose parameters are `q`),
    /// each up to a positive factor.
    fn rates(&self, k: &Kernel, p: Point3, dp: Vec3, q: &Params) -> Result<[f64; 2]> {
        match &self.shape {
            Shape::Revolved { frame, along } => {
                let w = p - frame.o;
                let rad = frame.radial(w);
                let rho2 = rad.length_squared();
                let du = w.cross(dp).dot(frame.z) / rho2;
                let dv = match *along {
                    Along::Height { .. } | Along::Latitude => dp.dot(frame.z),
                    Along::Tube { major } => {
                        let rho = rho2.sqrt();
                        let drho = rad.dot(dp) / rho;
                        (rho - major) * dp.dot(frame.z) - w.dot(frame.z) * drho
                    }
                    Along::Profile { .. } => self.chain(k, dp, q)?[1],
                };
                Ok([du, dv])
            }
            Shape::Plane { .. } | Shape::Extruded { .. } | Shape::Other => self.chain(k, dp, q),
        }
    }

    /// The rates of the kernel's STEP parameters along `dp`: the least-squares
    /// `(Su, Sv) . r = dp` with the STEP derivatives at `q`, wherever `q` lies (on
    /// the surface's unclamped copy).
    fn chain(&self, k: &Kernel, dp: Vec3, q: &Params) -> Result<[f64; 2]> {
        let none = || SolidError::invalid_input(OP, "no surface derivative");
        let uv = Point2::new(q.u.unwrap_or(0.0), q.v);
        let d = self
            .unclamped
            .as_ref()
            .unwrap_or(self.surface)
            .evaluate_step(k, uv, 1, 1, EvaluateFlags::default())?;
        let su = d.get(1).and_then(|r| r.first()).copied().ok_or_else(none)?;
        let sv = d.first().and_then(|r| r.get(1)).copied().ok_or_else(none)?;
        let (a, b, c) = (su.dot(su), su.dot(sv), sv.dot(sv));
        let (r1, r2) = (su.dot(dp), sv.dot(dp));
        let det = a * c - b * b;
        if det == 0.0 {
            return Ok([0.0, 0.0]);
        }
        Ok([(c * r1 - b * r2) / det, (a * r2 - b * r1) / det])
    }
}

/// Whether the curve `profile` lies in a plane across the unit `dir`: its NURB's
/// control points, which bound it, at one height along `dir` (false without a NURB).
fn across(profile: &Curve, dir: Vec3) -> bool {
    let natural = profile.natural_interval();
    let Ok(pieces) = Bezier::pieces(profile, natural.min(), natural.max(), false) else {
        return false;
    };
    let points: Vec<Vec3> = pieces.iter().flat_map(Bezier::points).collect();
    let (lo, hi) = points
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| {
            (a.min(p.dot(dir)), b.max(p.dot(dir)))
        });
    let size = points.iter().fold(0.0_f64, |m, p| m.max(p.length()));
    !points.is_empty() && hi - lo <= EFF_ZERO * (1.0 + size)
}

/// A point's STEP parameters.
#[derive(Debug, Clone, Copy)]
struct Params {
    u: Option<f64>,
    v: f64,
}

impl Params {
    fn get(&self, d: usize) -> Option<f64> {
        if d == 0 {
            self.u
        } else {
            Some(self.v)
        }
    }
}

/// An edge's curve in the parameter its stationary points are found in (the STEP
/// parameter of a line or a conic, else the natural one), and where the loop enters
/// and leaves it.
struct EdgeCurve<'a> {
    curve: &'a Curve,
    from: f64,
    to: f64,
}

impl<'a> EdgeCurve<'a> {
    fn new(k: &Kernel, e: &BoundaryEdge<'a>) -> Result<Self> {
        let (lo, hi) = (e.interval.min(), e.interval.max());
        if !(lo.is_finite() && hi.is_finite() && lo <= hi) {
            return Err(SolidError::invalid_input(
                OP,
                "an edge interval not finite or ending below its start",
            ));
        }
        let (a, b) = if e.forward { (lo, hi) } else { (hi, lo) };
        let (from, to) = if matches!(e.curve.kind(), CurveKind::Line(_) | CurveKind::Ellipse(_)) {
            (a, b)
        } else {
            (
                e.curve.convert_t_from_step_to_nurbs(k, a)?,
                e.curve.convert_t_from_step_to_nurbs(k, b)?,
            )
        };
        Ok(Self {
            curve: e.curve,
            from,
            to,
        })
    }

    /// The point and the tangent along the parameter at `t` (from the left when
    /// `left`).
    fn at(&self, k: &Kernel, t: f64, left: bool) -> Result<(Point3, Vec3)> {
        let d = match self.curve.kind() {
            CurveKind::Line(l) => l.evaluate_step(t, 1),
            CurveKind::Ellipse(e) => e.evaluate_step(t, 1)?,
            _ => self.curve.evaluate(k, t, 1, left, false)?,
        };
        match (d.first(), d.get(1)) {
            (Some(&p), Some(&dp)) => Ok((p, dp)),
            _ => Err(SolidError::invalid_input(OP, "no curve derivative")),
        }
    }

    /// The tangent at `t` pointing into the piece towards `other`: where the piece's
    /// points lie seen from `t`.
    fn toward(&self, k: &Kernel, t: f64, other: f64) -> Result<Vec3> {
        let left = other < t;
        let (_, dp) = self.at(k, t, left)?;
        Ok(if left { -dp } else { dp })
    }

    /// The parameters strictly between `from` and `to` where u or v is stationary (or
    /// the curve meets the axis), and the edge's middle, in loop order.
    fn stationary(&self, map: &Map<'_>) -> Result<Vec<f64>> {
        let (lo, hi) = (self.from.min(self.to), self.from.max(self.to));
        let mut ts = Vec::new();
        for d in 0..2 {
            match closed_form(self.curve, map, d) {
                Some(Roots::Monotone) => {}
                Some(Roots::Every { base, step }) => push_every(&mut ts, base, step, lo, hi),
                Some(Roots::Turns(roots)) => {
                    for r in roots.into_iter().flatten() {
                        push_every(&mut ts, r, PERIOD, lo, hi);
                    }
                }
                Some(Roots::Once(t)) => {
                    if t > lo && t < hi {
                        ts.push(t);
                    }
                }
                None => ts.extend(self.certified(map, d, lo, hi)?),
            }
        }
        // the edge's middle too: an edge from pole to pole has an angle there only
        if lo < hi {
            ts.push(0.5 * (lo + hi));
        }
        ts.sort_by(f64::total_cmp);
        ts.dedup();
        if self.to < self.from {
            ts.reverse();
        }
        Ok(ts)
    }

    /// The parameters strictly between `lo` and `hi` where direction `d` may be
    /// stationary (every one where it is), without a closed form: the certified roots
    /// ([`roots`]) of [`candidates`] on each exact Bezier piece of the curve, and the
    /// pieces' ends.
    fn certified(&self, map: &Map<'_>, d: usize, lo: f64, hi: f64) -> Result<Vec<f64>> {
        let step = matches!(
            self.curve.kind(),
            CurveKind::Line(_) | CurveKind::Ellipse(_)
        );
        let mut ts = Vec::new();
        for piece in Bezier::pieces(self.curve, lo, hi, step)? {
            let c = candidates(map, &piece, d).ok_or(SolidError::Unsupported {
                operation: OP,
                reason: "stationary points on this kind of surface (no polynomial for them)",
            })?;
            // the piece's ends too: a root on a knot is no piece's interior root
            for s in [0.0, 1.0].into_iter().chain(roots(&c)?) {
                let t = piece.param(s);
                if t > lo && t < hi {
                    ts.push(t);
                }
            }
        }
        Ok(ts)
    }
}

/// A Bezier piece of an edge's curve, exact: its homogeneous control points
/// (`w P`, `w`) over `s` in `[0, 1]`, and how `s` maps to the edge's parameter.
struct Bezier {
    cp: Vec<[f64; 4]>,
    param: PieceParam,
}

/// How a Bezier piece's `s` maps to the edge's parameter.
#[derive(Debug, Clone, Copy)]
enum PieceParam {
    /// `t0 + s (t1 - t0)`: a line's STEP parameter, a spline's own.
    Linear { t0: f64, t1: f64 },
    /// A conic arc of at most a quarter turn about the angle `mid` (degrees), `half`
    /// either side: the angle where `tan((t - mid) / 2) = (2 s - 1) tan(half / 2)`.
    Arc { mid: f64, half: f64 },
}

impl Bezier {
    /// The exact Bezier pieces of `curve` between its parameters `lo` and `hi`: in the
    /// STEP parameter (`step`) a line's one segment and a conic's arcs of at most a
    /// quarter turn, else the Bezier segments of the curve's NURB in its natural
    /// parameter, cut to `lo..hi`.
    fn pieces(curve: &Curve, lo: f64, hi: f64, step: bool) -> Result<Vec<Self>> {
        if lo.partial_cmp(&hi) != Some(core::cmp::Ordering::Less) {
            return Ok(Vec::new());
        }
        match (step, curve.kind()) {
            (true, CurveKind::Line(l)) => {
                let c = l.canonical();
                let at = |t: f64| c.point + t * c.vector;
                Ok(vec![Self {
                    cp: vec![homogeneous(at(lo), 1.0), homogeneous(at(hi), 1.0)],
                    param: PieceParam::Linear { t0: lo, t1: hi },
                }])
            }
            (true, CurveKind::Ellipse(e)) => {
                let c = e.canonical();
                let (o, x, y) = (
                    c.position.origin(),
                    c.position.x_axis(),
                    c.position.y_axis(),
                );
                let at = |deg: f64| {
                    let r = deg.to_radians();
                    o + c.radius_x * det::cos(r) * x + c.radius_y * det::sin(r) * y
                };
                // quarter turns at most (a conic's interval spans at most two turns)
                let n = ((hi - lo) / (PERIOD / 4.0)).ceil().clamp(1.0, 8.0);
                let step = (hi - lo) / n;
                let mut out = Vec::new();
                for i in 0..n as usize {
                    let a = lo + step * i as f64;
                    let half = 0.5 * step;
                    let mid = a + half;
                    let w = det::cos(half.to_radians());
                    let corner = o
                        + (c.radius_x * det::cos(mid.to_radians()) * x
                            + c.radius_y * det::sin(mid.to_radians()) * y)
                            / w;
                    out.push(Self {
                        cp: vec![
                            homogeneous(at(a), 1.0),
                            homogeneous(corner, w),
                            homogeneous(at(a + step), 1.0),
                        ],
                        param: PieceParam::Arc { mid, half },
                    });
                }
                Ok(out)
            }
            _ => {
                let nurb = curve_nurb(curve)?;
                let mut out = Vec::new();
                for seg in create_bez_segments(&nurb).map_err(SolidError::nurbs_routine(OP))? {
                    let (Some(&k0), Some(&k1)) = (seg.knots().first(), seg.knots().last()) else {
                        continue;
                    };
                    let (a, b) = (lo.max(k0), hi.min(k1));
                    if !(a < b && k0 < k1) {
                        continue;
                    }
                    let cp: Vec<[f64; 4]> = seg.cpts().iter().map(|p| control(*p)).collect();
                    let cp = cut(&cp, (a - k0) / (k1 - k0), (b - k0) / (k1 - k0));
                    out.push(Self {
                        cp,
                        param: PieceParam::Linear { t0: a, t1: b },
                    });
                }
                Ok(out)
            }
        }
    }

    /// The piece's Euclidean control points (they bound it: its weights are positive).
    fn points(&self) -> impl Iterator<Item = Vec3> + '_ {
        self.cp
            .iter()
            .map(|c| Vec3::new(c[0] / c[3], c[1] / c[3], c[2] / c[3]))
    }

    /// The edge's parameter at the piece's `s`.
    fn param(&self, s: f64) -> f64 {
        match self.param {
            PieceParam::Linear { t0, t1 } => t0 + s * (t1 - t0),
            PieceParam::Arc { mid, half } => {
                let q = (2.0 * s - 1.0) * det::tan(0.5 * half.to_radians());
                mid + 2.0 * det::atan(q).to_degrees()
            }
        }
    }

    /// The Bernstein polynomials, over `s`, of the piece's homogeneous coordinates in
    /// `frame` (`w (P - O)` along X, Y and Z) and of the numerator `w Q' - w' Q` of
    /// its tangent (`P' = D / w^2`, the same direction) along X, Y and Z.
    fn coordinates(&self, frame: &Frame) -> Coordinates {
        let w: Vec<f64> = self.cp.iter().map(|c| c[3]).collect();
        let along = |axis: Vec3| -> Vec<f64> {
            self.cp
                .iter()
                .map(|c| (Vec3::new(c[0], c[1], c[2]) - c[3] * frame.o).dot(axis))
                .collect()
        };
        let q = [along(frame.x), along(frame.y), along(frame.z)];
        // the tangent's numerator is independent of the origin: Q - w O has it too
        let dw = derivative(&w);
        let d = q
            .clone()
            .map(|qi| sub(&product(&w, &derivative(&qi)), &product(&dw, &qi)));
        Coordinates { w, q, d }
    }
}

/// [`Bezier::coordinates`]: `w`, `q = w (P - O)` and the tangent numerator `d`, each
/// along the frame's X, Y and Z, as Bernstein coefficients.
struct Coordinates {
    w: Vec<f64>,
    q: [Vec<f64>; 3],
    d: [Vec<f64>; 3],
}

fn homogeneous(p: Point3, w: f64) -> [f64; 4] {
    [w * p.x, w * p.y, w * p.z, w]
}

/// A NURB control point as `[w x, w y, w z, w]` (weight 1 where it has none).
fn control(c: CPoint) -> [f64; 4] {
    if c.w == NOW {
        [c.x, c.y, c.z, 1.0]
    } else {
        [c.x, c.y, c.z, c.w]
    }
}

/// The NURB of a curve that has one exactly.
fn curve_nurb(curve: &Curve) -> Result<NurbCurve> {
    let none = || SolidError::Unsupported {
        operation: OP,
        reason: "an edge curve without an exact NURB",
    };
    exact_nurb(curve)?.ok_or_else(none)
}

/// The NURB of `curve` where it has one exactly, `None` where it has none.
fn exact_nurb(curve: &Curve) -> Result<Option<NurbCurve>> {
    Ok(match curve.kind() {
        CurveKind::BSpline(b) => b.gw_nurb().cloned(),
        CurveKind::Ellipse(e) => e.base().gw_nurb().cloned(),
        CurveKind::Parabola(p) => p.base().gw_nurb().cloned(),
        CurveKind::Hyperbola(h) => h.base().gw_nurb().cloned(),
        CurveKind::Line(l) => l.base_with_nurb()?.gw_nurb().cloned(),
        _ => None,
    })
}

/// Whether `curve` has an exact NURB: the boundary curves the window reads
/// ([`crate::surface::step_seam::seam_into_widest_gap`]'s), any other refused.
///
/// # Errors
/// Those of making a line's NURB.
pub fn has_exact_nurb(curve: &Curve) -> Result<bool> {
    Ok(exact_nurb(curve)?.is_some())
}

/// The de Casteljau split of Bernstein (or homogeneous) coefficients at `s`.
fn split<T: Copy + Lerp>(c: &[T], s: f64) -> (Vec<T>, Vec<T>) {
    let mut work = c.to_vec();
    let n = work.len();
    let mut left = Vec::with_capacity(n);
    let mut right = Vec::with_capacity(n);
    for level in 0..n {
        if let Some(&f) = work.first() {
            left.push(f);
        }
        if let Some(&l) = work.get(n - 1 - level) {
            right.push(l);
        }
        for i in 0..n - 1 - level {
            if let (Some(&a), Some(&b)) = (work.get(i), work.get(i + 1)) {
                if let Some(slot) = work.get_mut(i) {
                    *slot = a.lerp(b, s);
                }
            }
        }
    }
    right.reverse();
    (left, right)
}

/// The coefficients of the part `s0..s1` of `c`.
fn cut(c: &[[f64; 4]], s0: f64, s1: f64) -> Vec<[f64; 4]> {
    let (_, right) = split(c, s0);
    if s0 >= 1.0 {
        return right;
    }
    let (left, _) = split(&right, (s1 - s0) / (1.0 - s0));
    left
}

/// Linear interpolation, for [`split`].
trait Lerp {
    fn lerp(self, other: Self, s: f64) -> Self;
}

impl Lerp for f64 {
    fn lerp(self, other: Self, s: f64) -> Self {
        (1.0 - s) * self + s * other
    }
}

impl Lerp for [f64; 4] {
    fn lerp(self, other: Self, s: f64) -> Self {
        let mut out = self;
        for (o, (a, b)) in out.iter_mut().zip(self.iter().zip(other.iter())) {
            *o = (1.0 - s) * a + s * b;
        }
        out
    }
}

/// The Bernstein coefficients of the derivative (degree one lower; a constant's is
/// the zero constant).
fn derivative(c: &[f64]) -> Vec<f64> {
    let n = c.len().saturating_sub(1);
    if n == 0 {
        return vec![0.0];
    }
    c.windows(2)
        .map(|w| match w {
            [a, b] => n as f64 * (b - a),
            _ => 0.0,
        })
        .collect()
}

fn binomial(n: usize, r: usize) -> f64 {
    (0..r).fold(1.0, |acc, i| acc * (n - i) as f64 / (i + 1) as f64)
}

/// The Bernstein coefficients of a product.
fn product(a: &[f64], b: &[f64]) -> Vec<f64> {
    let (m, n) = (a.len().saturating_sub(1), b.len().saturating_sub(1));
    (0..=m + n)
        .map(|k| {
            let lo = k.saturating_sub(n);
            let hi = k.min(m);
            (lo..=hi)
                .map(|i| {
                    let (x, y) = (
                        a.get(i).copied().unwrap_or(0.0),
                        b.get(k - i).copied().unwrap_or(0.0),
                    );
                    binomial(m, i) * binomial(n, k - i) * x * y
                })
                .sum::<f64>()
                / binomial(m + n, k)
        })
        .collect()
}

/// The Bernstein coefficients raised to degree `n` (at least theirs).
fn elevate(c: &[f64], n: usize) -> Vec<f64> {
    let m = c.len().saturating_sub(1);
    if n <= m {
        return c.to_vec();
    }
    product(c, &vec![1.0; n - m + 1])
}

fn combine(a: &[f64], b: &[f64], f: impl Fn(f64, f64) -> f64) -> Vec<f64> {
    let n = a.len().max(b.len()).saturating_sub(1);
    let (a, b) = (elevate(a, n), elevate(b, n));
    a.iter().zip(b.iter()).map(|(x, y)| f(*x, *y)).collect()
}

fn sub(a: &[f64], b: &[f64]) -> Vec<f64> {
    combine(a, b, |x, y| x - y)
}

fn add(a: &[f64], b: &[f64]) -> Vec<f64> {
    combine(a, b, |x, y| x + y)
}

fn scaled(a: &[f64], s: f64) -> Vec<f64> {
    a.iter().map(|x| s * x).collect()
}

/// The largest coefficient's size.
fn size(c: &[f64]) -> f64 {
    c.iter().fold(0.0_f64, |m, x| m.max(x.abs()))
}

/// Whether the polynomial is zero to the rounding of its coefficients.
fn vanishes(c: &[f64], scale: f64) -> bool {
    size(c) <= EFF_ZERO * scale
}

/// The polynomial at `s` (de Casteljau).
fn value(c: &[f64], s: f64) -> f64 {
    let (left, _) = split(c, s);
    left.last().copied().unwrap_or(0.0)
}

/// The sign changes of the coefficients, those within `zero` of zero left out.
fn variations(c: &[f64], zero: f64) -> usize {
    let mut last: Option<bool> = None;
    let mut n = 0;
    for &x in c {
        if x.abs() <= zero {
            continue;
        }
        let pos = x > 0.0;
        if last.is_some_and(|l| l != pos) {
            n += 1;
        }
        last = Some(pos);
    }
    n
}

/// The roots in `(0, 1)` of the Bernstein polynomial `c`, certified: each bracket's
/// coefficients bound the polynomial on it, and their sign changes bound the number of
/// its roots there (Descartes' rule of signs in the Bernstein basis). A bracket
/// without a change has no root; one with exactly one change has exactly one, solved
/// by [`LocalSolve1d::solve_by_bisection`]; one with more is halved (de Casteljau).
/// A bracket whose coefficients are zero to rounding, or that is halved
/// [`MAX_ISOLATION_DEPTH`] times (below the parameter's rounding), gives its middle,
/// which stands for its roots. More than [`MAX_ISOLATION_BRACKETS`] brackets is an
/// error. A polynomial zero to rounding everywhere has no roots (it is constant).
fn roots(c: &[f64]) -> Result<Vec<f64>> {
    let scale = size(c);
    if !scale.is_finite() {
        return Err(SolidError::invalid_input(OP, "a rate not finite"));
    }
    let zero = EFF_ZERO * scale;
    if scale == 0.0 || vanishes(c, scale) {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    let mut stack = vec![(c.to_vec(), 0.0_f64, 1.0_f64, 0_usize)];
    let mut brackets = 0_usize;
    while let Some((b, s0, s1, depth)) = stack.pop() {
        brackets += 1;
        if brackets > MAX_ISOLATION_BRACKETS {
            return Err(SolidError::Unsupported {
                operation: OP,
                reason: "the stationary points of an edge did not separate",
            });
        }
        let mid = 0.5 * (s0 + s1);
        if size(&b) <= zero {
            out.push(mid);
            continue;
        }
        let changes = variations(&b, zero);
        if changes == 0 {
            continue;
        }
        let (first, last) = (
            b.first().copied().unwrap_or(0.0),
            b.last().copied().unwrap_or(0.0),
        );
        if changes == 1 && first.abs() > zero && last.abs() > zero {
            let mut f = PolyValue {
                c,
                sign: if first < 0.0 { 1.0 } else { -1.0 },
            };
            let (fl, fu) = (f.sign * first, f.sign * last);
            let (s, _) =
                LocalSolve1d::new().solve_by_bisection(&mut f, ROOT_STEPS, s0, s1, fl, fu)?;
            out.push(s);
            continue;
        }
        if depth >= MAX_ISOLATION_DEPTH {
            out.push(mid);
            continue;
        }
        let (left, right) = split(&b, 0.5);
        stack.push((right, mid, s1, depth + 1));
        stack.push((left, s0, mid, depth + 1));
    }
    out.sort_by(f64::total_cmp);
    Ok(out)
}

/// A Bernstein polynomial (times `sign`) for [`LocalSolve1d`].
struct PolyValue<'a> {
    c: &'a [f64],
    sign: f64,
}

impl EvalFunction for PolyValue<'_> {
    fn evaluate(&mut self, t: f64, out: &mut FunctionValue, _signal_errors: bool) -> Result<()> {
        out.f = self.sign * value(self.c, t);
        out.f_prime = 0.0;
        out.found_answer = false;
        Ok(())
    }
}

/// A polynomial over a Bezier piece whose roots include every parameter where
/// direction `d` is stationary along it, or `None` where the surface has none.
fn candidates(map: &Map<'_>, piece: &Bezier, d: usize) -> Option<Vec<f64>> {
    let frame = match &map.shape {
        Shape::Plane { frame } | Shape::Revolved { frame, .. } => *frame,
        Shape::Extruded { dir, .. } => Frame::across(*dir),
        Shape::Other => return None,
    };
    let Coordinates { w, q, d: t } = piece.coordinates(&frame);
    let [qx, qy, qz] = &q;
    let [tx, ty, tz] = &t;
    // a component that vanishes on the piece is the next one's to give
    let first_of = |a: Vec<f64>, b: Vec<f64>| {
        let s = size(&a).max(size(&b));
        if vanishes(&a, s) {
            b
        } else {
            a
        }
    };
    Some(match (&map.shape, d) {
        // u and v along X and Y
        (Shape::Plane { .. }, 0) => tx.clone(),
        (Shape::Plane { .. }, _) => ty.clone(),
        // the angle about Z: ((P - O) x P') . Z, times w^3
        (Shape::Revolved { .. }, 0) => sub(&product(qx, ty), &product(qy, tx)),
        (Shape::Revolved { along, .. }, _) => match along {
            // the height, and the latitude (monotone in it): Z . P'
            Along::Height { .. } | Along::Latitude => tz.clone(),
            // the tube angle atan2(h, rho - R): its rate times w^4 is E - R w rho h'
            // (E = rho^2 h' - h (rad . P'), all times w's powers); its roots are among
            // those of E^2 - R^2 w^2 rho^2 h'^2
            Along::Tube { major } => {
                let rho2 = add(&product(qx, qx), &product(qy, qy));
                let e = sub(
                    &product(&rho2, tz),
                    &product(qz, &add(&product(qx, tx), &product(qy, ty))),
                );
                let f = product(&product(&product(&w, &w), &rho2), &product(tz, tz));
                sub(&product(&e, &e), &scaled(&f, major * major))
            }
            // the profile parameter: where it is stationary the point's meridian
            // coordinates (rho, h) are, so h' or else rho rho' vanishes
            Along::Profile { .. } => first_of(tz.clone(), add(&product(qx, tx), &product(qy, ty))),
        },
        // the profile parameter: stationary where the point's projection across the
        // extrusion is, so its X component (else its Y) vanishes
        (Shape::Extruded { .. }, 0) => first_of(tx.clone(), ty.clone()),
        // along the extrusion: P' . dir, when the profile lies across it
        (Shape::Extruded { flat: true, .. }, _) => tz.clone(),
        (Shape::Extruded { flat: false, .. } | Shape::Other, _) => return None,
    })
}

/// A direction's stationary parameters along a curve, in closed form.
enum Roots {
    /// None: the parameter is monotone (or constant) along the curve.
    Monotone,
    /// `base + i * step` for every whole `i`.
    Every { base: f64, step: f64 },
    /// Up to two roots, each repeating every turn.
    Turns([Option<f64>; 2]),
    /// One root (where a line meets the axis).
    Once(f64),
}

/// Pushes `base + i * step` strictly inside `lo..hi`.
fn push_every(ts: &mut Vec<f64>, base: f64, step: f64, lo: f64, hi: f64) {
    if !(step > 0.0 && base.is_finite()) {
        return;
    }
    let first = ((lo - base) / step).floor();
    // a conic's interval spans at most two turns: a handful of candidates
    let count = ((hi - lo) / step).ceil().clamp(0.0, 8.0) as usize + 1;
    for i in 0..=count {
        let t = base + (first + i as f64) * step;
        if t > lo && t < hi {
            ts.push(t);
        }
    }
}

/// The stationary parameters of direction `d` of `map` along `curve` in closed form,
/// or `None` where there is none.
fn closed_form(curve: &Curve, map: &Map<'_>, d: usize) -> Option<Roots> {
    match curve.kind() {
        CurveKind::Line(l) => {
            let c = l.canonical();
            let (p, v) = (c.point, c.vector);
            match &map.shape {
                // linear in the parameter
                Shape::Plane { .. } => Some(Roots::Monotone),
                Shape::Revolved { frame, along } => {
                    let w = p - frame.o;
                    // ((P - O) x V) . Z is constant along the line: zero when it lies in
                    // a plane through the axis
                    let through = w.cross(v).dot(frame.z).abs()
                        <= EFF_ZERO * w.length().max(1.0) * v.length();
                    if d == 0 {
                        if !through {
                            return Some(Roots::Monotone);
                        }
                        // in a plane through the axis its angle is constant, but where it
                        // meets the axis
                        let (rw, rv) = (frame.radial(w), frame.radial(v));
                        let rv2 = rv.length_squared();
                        if rv2 == 0.0 {
                            return Some(Roots::Monotone);
                        }
                        return Some(Roots::Once(-rw.dot(rv) / rv2));
                    }
                    match along {
                        // linear in the parameter
                        Along::Height { .. } => Some(Roots::Monotone),
                        // a line in a plane through the axis is the profile's
                        Along::Profile { .. } if through => Some(Roots::Monotone),
                        _ => None,
                    }
                }
                Shape::Extruded { .. } | Shape::Other => None,
            }
        }
        CurveKind::Ellipse(e) => {
            let c = e.canonical();
            let (cx, xa, ya) = (
                c.position.origin(),
                c.position.x_axis(),
                c.position.y_axis(),
            );
            let (a, b) = (c.radius_x, c.radius_y);
            let size = a.max(b);
            // the extremes of (P - O) . w: -a sin t (X . w) + b cos t (Y . w) = 0
            let linear = |w: Vec3| -> Roots {
                let (s, t) = (a * xa.dot(w), b * ya.dot(w));
                if det::hypot(s, t) <= EFF_ZERO * size {
                    Roots::Monotone
                } else {
                    Roots::Every {
                        base: det::atan2(t, s).to_degrees(),
                        step: PERIOD / 2.0,
                    }
                }
            };
            match &map.shape {
                Shape::Plane { frame } => Some(linear(if d == 0 { frame.x } else { frame.y })),
                Shape::Revolved { frame, along } => {
                    let w = cx - frame.o;
                    let n = xa.cross(ya);
                    // ((P - O) x P') . Z = al cos t + be sin t + ga (per radian)
                    let al = b * w.cross(ya).dot(frame.z);
                    let be = -a * w.cross(xa).dot(frame.z);
                    let ga = a * b * n.dot(frame.z);
                    let scale = size * (w.length() + size);
                    let through =
                        det::hypot(al, be) <= EFF_ZERO * scale && ga.abs() <= EFF_ZERO * scale;
                    let about = frame.radial(w).length() <= EFF_ZERO * (w.length() + size)
                        && frame.radial(n).length() <= EFF_ZERO;
                    if d == 0 {
                        if through {
                            // in a plane through the axis its angle is constant, but where
                            // it meets the axis: (P - O) . m = 0 across the plane
                            let m = frame.z.cross(n).unitize().ok()?;
                            return Some(sine_roots(a * xa.dot(m), b * ya.dot(m), w.dot(m)));
                        }
                        return Some(sine_roots(al, be, ga));
                    }
                    match along {
                        Along::Height { .. } | Along::Latitude => Some(linear(frame.z)),
                        // an iso circle, or the profile (the tube) itself
                        Along::Tube { .. } | Along::Profile { .. } if about || through => {
                            Some(Roots::Monotone)
                        }
                        _ => None,
                    }
                }
                Shape::Extruded { .. } | Shape::Other => None,
            }
        }
        _ => None,
    }
}

/// The roots in degrees of `p cos t + q sin t + r = 0` (none where it holds for every
/// or no `t`).
fn sine_roots(p: f64, q: f64, r: f64) -> Roots {
    let amp = det::hypot(p, q);
    if amp == 0.0 {
        return Roots::Monotone;
    }
    let c = -r / amp;
    if c.abs() > 1.0 {
        return Roots::Monotone;
    }
    let phi = det::atan2(q, p).to_degrees();
    let delta = det::acos(c).to_degrees();
    Roots::Turns([Some(phi + delta), (delta != 0.0).then_some(phi - delta)])
}

/// A point of a loop: the edge it is on (an index into the loop), its parameter
/// there, and its STEP parameters.
struct Node {
    edge: usize,
    t: f64,
    params: Params,
}

/// The ranges and windings of one loop.
fn loop_box(k: &Kernel, map: &Map<'_>, edges: &[BoundaryEdge<'_>]) -> Result<LoopBox> {
    if edges.is_empty() {
        return Err(SolidError::invalid_input(OP, "an empty loop"));
    }
    let mut curves = Vec::new();
    let mut nodes: Vec<Node> = Vec::new();
    for (i, e) in edges.iter().enumerate() {
        let c = EdgeCurve::new(k, e)?;
        let mut ts = vec![c.from];
        ts.extend(c.stationary(map)?);
        ts.push(c.to);
        for t in ts {
            let (p, _) = c.at(k, t, false)?;
            nodes.push(Node {
                edge: i,
                t,
                params: map.params(k, p)?,
            });
        }
        curves.push(c);
    }

    let mut ranges = [None, None];
    let mut windings = [0, 0];
    for (d, (range, winding)) in ranges.iter_mut().zip(windings.iter_mut()).enumerate() {
        let (r, turns) = if map.periodic(d) {
            unwind(k, map, &curves, &nodes, d)?
        } else {
            let mut r = Range::empty();
            for x in nodes.iter().filter_map(|n| n.params.get(d)) {
                r.add(x);
            }
            (r, 0)
        };
        *range = r.is_set().then_some(r);
        *winding = turns;
    }
    Ok(LoopBox { ranges, windings })
}

/// The values of periodic direction `d` along a loop, unwound, and how many periods
/// the loop goes round.
fn unwind(
    k: &Kernel,
    map: &Map<'_>,
    curves: &[EdgeCurve<'_>],
    nodes: &[Node],
    d: usize,
) -> Result<(Range, i64)> {
    let n = nodes.len();
    let Some(start) = nodes.iter().position(|x| x.params.get(d).is_some()) else {
        return Ok((Range::empty(), 0));
    };
    let mut c = nodes
        .get(start)
        .and_then(|x| x.params.get(d))
        .unwrap_or(0.0);
    let origin = c;
    let mut range = Range::empty();
    range.add(c);
    // the value the loop arrived at an axis point with, and whether the point is at
    // the top of v
    let mut pole: Option<(f64, bool)> = None;
    for step in 0..n {
        let (ia, ib) = ((start + step) % n, (start + step + 1) % n);
        let (Some(a), Some(b)) = (nodes.get(ia), nodes.get(ib)) else {
            continue;
        };
        // a piece along one edge (the next node on it), or the join of two edges (also
        // the end of a loop's only edge back to its start)
        let edge = curves
            .get(a.edge)
            .filter(|_| ib == ia + 1 && a.edge == b.edge && a.t != b.t);
        match (a.params.get(d), b.params.get(d), edge) {
            (Some(x), Some(y), Some(e)) => {
                c += turn(k, map, e, (a.t, x), (b.t, y), d, 0)?;
                range.add(c);
            }
            (Some(x), Some(y), None) => {
                c += nearest(y - x);
                range.add(c);
            }
            (Some(x), None, e) => {
                // onto the axis, along the angle it arrives from
                if let Some(e) = e {
                    let arrival = limit(map, e.toward(k, b.t, a.t)?)?;
                    c += turn(k, map, e, (a.t, x), (b.t, arrival), d, 0)?;
                    range.add(c);
                }
                pole = Some((c, b.params.v > a.params.v));
            }
            (None, _, None) => {}
            (None, y, Some(e)) => {
                let departure = limit(map, e.toward(k, a.t, b.t)?)?;
                if let Some((arrived, top)) = pole.take() {
                    // round the axis point on the face's side, the loop's left: down the
                    // angle at the top of v, up it at the bottom
                    c = arrived
                        + if top {
                            -(arrived - departure).rem_euclid(PERIOD)
                        } else {
                            (departure - arrived).rem_euclid(PERIOD)
                        };
                    range.add(c);
                }
                if let Some(y) = y {
                    c += turn(k, map, e, (a.t, departure), (b.t, y), d, 0)?;
                    range.add(c);
                } else {
                    // from the axis back to it
                    let arrival = limit(map, e.toward(k, b.t, a.t)?)?;
                    c += turn(k, map, e, (a.t, departure), (b.t, arrival), d, 0)?;
                    range.add(c);
                    pole = Some((c, b.params.v > a.params.v));
                }
            }
        }
    }
    let turns = ((c - origin) / PERIOD).round() as i64;
    Ok((range, turns))
}

/// `x` moved by whole periods into `(-180, 180]`.
fn nearest(x: f64) -> f64 {
    let r = x.rem_euclid(PERIOD);
    if r > PERIOD / 2.0 {
        r - PERIOD
    } else {
        r
    }
}

/// The angle about the axis of the direction `w` (a loop's tangent at a point on the
/// axis, pointing into the piece).
fn limit(map: &Map<'_>, w: Vec3) -> Result<f64> {
    let Shape::Revolved { frame, .. } = &map.shape else {
        return Err(SolidError::invalid_input(
            OP,
            "an axis point on a surface without axis",
        ));
    };
    let r = frame.radial(w);
    if r.length() <= EFF_ZERO * w.length() {
        return Err(SolidError::Unsupported {
            operation: OP,
            reason: "a loop through a point on the axis along the axis",
        });
    }
    Ok(frame.angle(r))
}

/// How far periodic direction `d` turns along `e` from `(ta, xa)` to `(tb, xb)`, a piece
/// on which it is monotone: the difference of the values taken round the period the
/// way the rate at the middle runs, over the piece's quarters ([`MIN_SPLIT_DEPTH`]
/// halvings), each halved further until it turns by at most half a period (past
/// [`MAX_SPLIT_DEPTH`] halvings, the nearest way).
fn turn(
    k: &Kernel,
    map: &Map<'_>,
    e: &EdgeCurve<'_>,
    (ta, xa): (f64, f64),
    (tb, xb): (f64, f64),
    d: usize,
    depth: usize,
) -> Result<f64> {
    let tm = 0.5 * (ta + tb);
    let (p, dp) = e.at(k, tm, false)?;
    let q = map.params(k, p)?;
    let rate = map.rates(k, p, dp, &q)?.get(d).copied().unwrap_or(0.0) * (tb - ta).signum();
    if rate == 0.0 || !rate.is_finite() {
        return Ok(nearest(xb - xa));
    }
    let s = rate.signum();
    let along = (s * (xb - xa)).rem_euclid(PERIOD);
    // a piece of a whole turn has equal ends: it is never taken whole
    if along <= PERIOD / 2.0 && depth >= MIN_SPLIT_DEPTH {
        return Ok(s * along);
    }
    let (Some(xm), true) = (q.get(d), depth < MAX_SPLIT_DEPTH) else {
        return Ok(nearest(xb - xa));
    };
    Ok(turn(k, map, e, (ta, xa), (tm, xm), d, depth + 1)?
        + turn(k, map, e, (tm, xm), (tb, xb), d, depth + 1)?)
}

/// Whether the inversion answered that the point is off its surface: its cause,
/// [`SurfaceFailure::PointOffSurface`] (or the phrase form [`SurfaceFailure::OffSurface`]).
/// A point off a surface the B-spline inversion solves is no such answer: that miss
/// passes on as the error it is.
fn is_off_surface(error: &SolidError) -> bool {
    matches!(
        error.surface_failure(),
        Some(SurfaceFailure::PointOffSurface | SurfaceFailure::OffSurface(_))
    )
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
#[path = "step_window_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
