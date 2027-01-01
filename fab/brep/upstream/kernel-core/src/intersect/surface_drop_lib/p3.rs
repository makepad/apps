//! `SmSurfaceDropLib`, part 3: the general curve drop `SmSurface::DropCurve`
//! ([`Surface::drop_curve_base`]): the curve start point is dropped to the surface
//! (one start per seam side and pole direction), then every span of the curve cache is
//! walked with [`DropPt::get_next_point`], tested with [`DropPt::test_span_accuracy`]
//! and subdivided until it passes, and the passing spans are collected into UV
//! B-spline curves ([`super::p2::add_to_curve`], [`super::p2::flush_curve`]).
//!
//! Upstream: `source/SMLib/src/SmSurfaceDropLib.cpp`.
//!
//! | Rust                                  | Upstream                                  |
//! |---------------------------------------|-------------------------------------------|
//! | [`Surface::drop_curve`] | `SmSurface::DropCurve` (the virtual call: plane override, else the base body) |
//! | [`Surface::drop_curve_face_tested`] | `SmSurface::DropCurve` of a face-owned surface (the start drop's `PointClassify` trim test on the caller's face) |
//! | [`Surface::drop_curve_base`], [`DropCurveOut`] | `SmSurface::DropCurve` (the base body, called non-virtually) |
//!
//! Deviations:
//! - **Outputs.** `rdMaxDropToSurf`, `rdMaxApproxDev` and `rUVCurves` are returned in a
//!   [`DropCurveOut`] (on an error upstream deletes the curves and leaves both
//!   distances at their initial `0.0`, so nothing is lost). The optional failure
//!   record `pOptDropCurveFail` is a [`DropFailRecord`] (the record with the handles
//!   of the surface and the curve), filled as upstream on every path, also before an
//!   error is returned; `pUVCurvesArg` has no handle and stays `None`. Without a
//!   record nothing is recorded (upstream fills a local one nobody reads).
//!   `bCreatingUVTrimCurve` is not used upstream and is dropped.
//! - **Virtual call.** This is the base body: the `SmPlane` override is
//!   [`crate::surface::plane::Plane::drop_curve`], which calls this one for the curves
//!   it does not handle itself. [`Surface::drop_curve`] dispatches on the surface kind.
//! - **Statuses.** Checked (`SER`) as upstream: the start evaluation, the global point
//!   solve, `DropIsoCurve`, the span evaluations, `TestSpanAccuracy`, the span stack
//!   and `sm_FlushCrv`. Ignored as upstream: both `SetProperties` calls,
//!   `sm_AddToCurve` (`SE`), `FindDegenParamForDirection` (a failure, or a solve that
//!   did not converge, only records `SM_ERR_BAD_FIND_DEGEN_PARAM`),
//!   `EditParameterization` of the pole line, `SetMinMax` of the span intervals and
//!   `SurfaceCurveMaxDistanceBetween` (its outputs are `0.0` after a failure, as
//!   upstream initialises them). `GetNextPoint` returns a status upstream keeps
//!   (see [`DropPt::get_next_point`]); a Rust error from it becomes its code
//!   ([`SolidError::Upstream`]'s code, `SM_ERR_INVALID_INPUT` for
//!   [`SolidError::InvalidInput`], else `SM_ERR`). [`SolidError::Unported`] always
//!   propagates. `IsClosed` answers `false` when it fails (upstream returns a
//!   boolean).
//! - **Undefined upstream.** `SmBSplineCurve::CreateLineSegment`'s status is ignored
//!   before the new curve is dereferenced (a degenerate natural domain makes it
//!   `NULL`), and two curve `EvaluatePoint`s (the curve's scaled zero and the end gap
//!   check) are read after an ignored failure (uninitialised points): here those
//!   errors propagate (UB-129).
//! - **`bDegenSurfV`** tests the domain's `YLength`; upstream tests its `XLength`
//!   again, so a domain degenerate only in V is not caught (WR-100).
//! - **Exact UV curve on a cylinder.** A curve lying on a cylinder (a plane section)
//!   gets its exact rational UV curve in its own parameter
//!   (`surface_drop_lib::cylinder_section`, WR-680) once the domain checks pass, before
//!   the start point is dropped, where upstream traces and fits a cubic to it; the
//!   outputs and the record are those of a successful drop of that one curve. A curve
//!   it does not apply to is traced as upstream.
//! - **A start near a pole.** Not upstream (#32208): a start point the singularity test
//!   reads as singular is on the pole only when its surface point lies within the larger
//!   of the drop's tolerance and the zone tolerance of the pole ([`start_at_a_pole`]),
//!   the zone tolerance being the one a body's pole vertex is placed within. The test
//!   also reads one by its derivatives alone, in a band that does not shrink with the
//!   tolerance, and upstream then replaced the start's parameter by the pole direction
//!   of the curve's tangent: a circle 2.5e-5 from a cone's apex did not drop at 1e-5,
//!   and dropped at 1e-4 to a generator a quarter turn off.
//! - **A start where an open surface's ends meet.** Not upstream (#26782): a start point
//!   on an end of a direction the surface is not closed in, where the opposite end is the
//!   same 3D point but the point halfway between them is not (a round whose radius law has
//!   a corner on its rim's seam; not a pole, where a whole edge is one point), starts on the
//!   end the curve runs into the domain from ([`meeting_end_entered`]), as a start on a
//!   closed seam does. Upstream keeps the end the point solve gave, and a trace from the
//!   end the curve leaves from opens with a span across the whole domain.
//! - **Temporary state.** The out-of-bounds convergence upstream enables on the surface
//!   for the call (`SmTemporaryChangeValue`) runs on an evaluation copy with the flag
//!   set. The surface cache flags (`m_bPointTestEnabled` off, `m_bProcessBoundaryCurves`
//!   on) are modelled by the start point drop keeping every solution
//!   ([`Surface::global_point_solve_point_test_off`], `SmSurfaceDropLib.cpp:4310-4316`;
//!   through the caller's context, its point-test-off variant) unless the caller's face
//!   test replaces it. The
//!   curve cache is built fresh (`make_curve_cache`); a failed build is
//!   `SM_ERR_NULL_POINTER` (`NER`), an [`IntersectFailure::CurveCacheNotBuilt`] with the
//!   build's error as its cause.
//! - **Offset surface.** `SmOffsetSurface(1.0, *this, FALSE, lSingularities)` is a
//!   [`DropOffset`]; its evaluations (unit `surface.offset_surface`) return
//!   [`SolidError::Unported`], so every drop that reaches a non-degenerate curve tangent
//!   in `SetProperties` is unported.
//! - **Curve on surface.** The final distance check builds an `SmCrvOnSurf` of each UV
//!   curve on an evaluation copy of the surface (`clone_for_evaluation`, which keeps
//!   the owner and so the face tolerance).
//! - **Subdivision endpoint state.** A pending endpoint keeps its complete drop
//!   point, but, as upstream, only its parameter and UV point and tangent are taken
//!   back when it becomes the span end. Once a split point changes the start and the
//!   new span jumps more than half a closed parameter domain, the endpoint is dropped
//!   again from that start, so its seam branch is resolved from the actual start,
//!   under the initial endpoint's pole, exit and approximation checks. A failed
//!   redrop falls back, once, to the saved endpoint and does not end the trace: a
//!   rejected point is never retried, so subdivision cannot loop on it.
//!   An unresolved closed-direction seam jump cannot use
//!   the inaccurate-short-span escape: subdivision must resolve its branch.
//! - **A span proved off the curve fails.** On an analytic sphere a span that passes the
//!   sampled test, or the short-span escape, fails when its UV image is proved farther
//!   than the tolerance from the 3D Hermite span of the curve's drop (`span_proved_off`,
//!   the certificate of `surface_intersector::sphere_span`), and is subdivided: near a
//!   pole the clamped samples missed a span 5e-4 off its circle. Upstream accepts it.
//! - **Clamped sliver at a trace end.** A first or last span whose clamped UV image
//!   is one point (its clamped Hermite polygon fits in the UV tolerance box) and whose
//!   curve piece is certified within the 3D tolerance is not added
//!   ([`super::clamped_sliver`]); the neighbouring span is stretched over its range
//!   where the stretched span is proved within the tolerance of the curve at every
//!   parameter by certified boxes, with no sampling (else the sliver is kept).
//!   Upstream adds it with the unclamped end tangents, and the span folds into an S.
//! - **Bounded subdivision.** The span stack of the subdivision loop is at most
//!   [`MAX_SPAN_DEPTH`] drop points deep (upstream fixtures reach about 15: a span
//!   passes once shorter than `1/8000` of the interval; upstream is unbounded,
//!   HANG-38); deeper is
//!   [`SolidError::NotConverged`]. The depth alone does not end the loop: a failing
//!   span whose midpoint rounds onto its start is split there, its empty half passes
//!   without moving the start, and the span comes back at the same depth. Once, that
//!   can settle a seam branch (the start dropped again lands on the other side of the
//!   seam); a span that comes back unchanged loops for ever (#21092: a span one ulp long
//!   across a closed seam). Not upstream: more spans of no length passed in a row than
//!   [`MAX_SPAN_DEPTH`] are [`SolidError::NotConverged`] too. No compared case reaches
//!   the second `GetNextPoint` of a span yet (the offset surface defers first), so the bound, the span stack and
//!   `sm_AddToCurve` are untested until `surface.offset_surface` lands.
//! - **C0 knot lines.** Not upstream: the UV curve turns its corner on a `C0` knot line
//!   of a B-spline surface across which the surface is smooth ([`KnotLines`]). A span with such a line between its ends is
//!   split where the dropped curve crosses it ([`knot_line_crossing`]), before it is
//!   tested; a span that ends on a line keeps the tangent of the side it came from; and
//!   the next span's start there is dropped again looking forward, for the tangent of
//!   the side it runs to. A crossing within `Test #15`'s pole tolerance of a span end is
//!   not split off: the piece between them would be a span the check refuses as
//!   `Bad Repeated CPts` (#29195), and the corner it turns sits that close to the span
//!   end. Upstream's spans share one tangent at every joint, so a span
//!   across a line, or ending a rounding error past one, turns the corner inside itself:
//!   a notch a fraction of the tolerance deep whose radius of curvature is far below the
//!   curve's. Where the two sides' tangents agree the joint is as upstream's.
//! - **Curve knots.** Not upstream: at a knot of the dropped curve where its first
//!   derivative jumps (the knot lines' own test, `knot_lines::derivative_jumps`), the span
//!   leaving the knot starts with the UV tangent of the derivative ahead: a copy of the
//!   start is dropped again with it, and only its tangent is taken (the point and the
//!   boundary state stay the walk's). The start keeps its tangent where the copy does not
//!   drop, and on a side of the domain, where the boundary fix-up of the flushed polygon
//!   moves the control points beside the knot onto the side. Upstream keeps the tangent the span before arrived with, made from the
//!   derivative behind. Where the curve is much faster behind the knot than ahead, the
//!   Hermite leaving it runs back inside itself (its UV derivative's Bernstein coefficients
//!   are `T0`, `3 (P1 - P0) - T0 - T1`, `T1`, with `T0` too long) at any length, and is kept
//!   once short enough to pass the distance test: a fold whose radius of curvature is far
//!   below the curve's. Where the two sides agree the joint is as upstream's.
//! - **Procedural boundary crossings.** The traced Hermite jets on a procedural
//!   definition are preserved: neither a near-boundary tangent flattening nor a
//!   polygon fix-up has a bound on that definition (#17016). Every emitted cubic's
//!   full control polygon must be finite and inside the UV domain, proving the
//!   entire polynomial stays there; otherwise the construction fails. Intermediate
//!   flushes obey the same rule. The trace's existing accuracy checks are retained.
//! - **Closed-face seam crossings.** Not upstream: through
//!   [`Surface::drop_curve_splitting_seams`] (called by
//!   `SurfaceDropCurve::interior_curves_in` for [`Surface::drop_and_trim_curve`]), when the
//!   drop domain spans the full natural range of a closed parameter direction (both seam
//!   sides lie on the domain boundary), a curve whose normal drop crosses the seam is split
//!   at the exact seam crossing ([`seam_crossing`], using Illinois false position on the
//!   unwrapped cyclic offset outside the seam tolerance band and exact 2x2 seam-orthogonality
//!   Newton refinement inside it, bounded by [`MAX_CROSSING_DROPS`] drops per crossing and
//!   [`MAX_SEAM_CROSSINGS`] crossings per curve span). The arriving piece ends on the arriving seam side and the trace continues
//!   from the opposite seam side as a new UV curve piece (`add_to_curve_with_policy` flushes
//!   on the UV jump). Leaving a non-wrappable boundary still abandons the whole trace
//!   atomically (truncating any partial seam pieces from that start point). Single-piece
//!   callers of [`Surface::drop_curve`] / [`Surface::drop_curve_base`] keep
//!   `split_at_seams = false` because they assume each returned UV curve spans the whole
//!   interval.
//! - **Not ported here.** The `SM_DEBUG_CODE` blocks, the `SM_ASSERT`s and the
//!   messages.

use crate::curve::crv_on_surf::CrvOnSurf;
use crate::curve::curve::p5::make_curve_cache;
use crate::curve::curve::Curve;
use crate::error::intersect::IntersectFailure;
use crate::error::topology::DropStop;
use crate::error::{ignore_status, ignored, Failure, Result, SolidError};
use crate::geom::extent1d::{Extent1d, ExtentPointType};
use crate::geom::extent2d::Extent2d;
use crate::geom::geom_utility::p1::line_point_distance;
use crate::geom::global_solver::{SolutionRequested, SolverOperation};
use crate::geom::point_set::PointContainment;
use crate::geom::solution_array::{SolutionArray, SolutionObject};
use crate::geom::tol::{approx_tol3d, scaled_zero_of_curve, ZONE_TOL_3D};
use crate::geom::vector2d::{Point2, Vec2};
use crate::geom::vector3d::{Point3, Vec3};
use crate::intersect::surface_intersector::sphere_span;
use crate::kernel::Kernel;
use crate::math::{max2, min2, EFF_ZERO, EFF_ZERO_PARAM, EFF_ZERO_SQ, EFF_ZERO_SQRT};
use crate::nurbs::b_spline_curve::BSplineCurve;
use crate::nurbs::b_spline_surface::SurfParamType;
use crate::nurbs::knots::Side;
use crate::surface::plane::PlaneDropCurve;
use crate::surface::surface::p1::{map_to_2d_dir, zone_tol_3d, SurfaceSolveContext};
use crate::surface::surface::p2::{
    CreateUvTrimCurvePathType, DropCurveFailArgs, DropOutcome, SurfaceKind, UNSURE,
};
use crate::surface::surface::p4::FaceTest;
use crate::surface::surface::p5::within_a_pole;
use crate::surface::surface::Surface;
use crate::surface::surface_point_solve::p2::with_out_of_bounds_enabled;
use crate::surface::surface::p4::NoObject;

use super::boundary_moves::{uneven_widening, MoveBound};
use super::clamped_sliver::{
    gap_bound, is_clamped_sliver, is_knot_line_pole_sliver, restored_pole, Span,
};
use super::knot_lines::{derivative_jumps, KnotLine, KnotLines};
use super::p1::{remove_duplicate_drop_point_solutions, DropFailRecord, DropPt, IsoDrop};
use super::p2::{
    add_span_with_policy, add_to_curve_with_policy, flush_curve_with_policy, near_pole_polygon,
    seam_uv_tols, BoundaryPolicy, DropOffset, PointOutcome, SS_NONE,
};

/// `SM_ERR_NOT_CONVERGING` (`SmMessages.h`).
pub use crate::error::SM_ERR_NOT_CONVERGING;

/// `SM_ERR_DEGENERATE_SURFACE` (`SmMessages.h`): the drop domain is degenerate.
pub use crate::error::SM_ERR_DEGENERATE_SURFACE;

/// `SM_ERR_BAD_FIND_DEGEN_PARAM` (`SmMessages.h`): `FindDegenParamForDirection` failed
/// for a start point on a pole (recorded only).
pub use crate::error::SM_ERR_BAD_FIND_DEGEN_PARAM;

/// Most drop points the span subdivision stack of [`Surface::drop_curve_base`] holds
/// (upstream: unbounded).
pub const MAX_SPAN_DEPTH: usize = 64;

/// A span shorter than `1/SHORT_SPAN_DIVISOR` of the drop interval passes the accuracy test
/// whatever its samples say (upstream), unless [`span_proved_off`] proves it off the curve.
const SHORT_SPAN_DIVISOR: f64 = 8000.0;

/// Most spans shorter than `1/SHORT_SPAN_DIVISOR` of the interval one trace adds: as many
/// as would cover the whole interval at that length (not upstream, #30139).
const MAX_SHORT_SPANS: usize = 8000;

/// The operation of a drop the boundary fix-up refused (`boundary_moves`).
const OP_REFUSED: &str = "intersect::surface_drop_lib::fix_boundary_curves_bounded";
const OP: &str = "intersect::surface_drop_lib::Surface::drop_curve_base";

/// The caller's face-aware solving service for a drop: the context that builds the
/// surface's cache (and classifies against its face) and the surface's handle in it.
pub struct DropSolveContext<'a, O: SolutionObject> {
    /// The operation-scoped cache and face service.
    pub solver: &'a mut dyn SurfaceSolveContext<O>,
    /// The handle naming the dropped-onto surface in its cache.
    pub handle: Option<O>,
}

/// What [`Surface::drop_curve_base`] made (`DropCurve`'s outputs).
#[derive(Debug, Clone)]
pub struct DropCurveOut {
    /// `rdMaxDropToSurf`: the largest distance between the curve and the surface along
    /// the dropped curves.
    pub max_drop_to_surf: f64,
    /// `rdMaxApproxDev`: the largest deviation of the curve from the surface normal
    /// lines through the dropped curves.
    pub max_approx_dev: f64,
    /// `rUVCurves`: the UV curves (usually one; two for a curve along a seam).
    pub uv_curves: Vec<BSplineCurve>,
}

/// How many drops [`knot_line_crossing`] / [`seam_crossing`] makes at most: the false
/// position step with the Illinois rule at least halves the bracket every second step, so
/// this is past what a bracket of doubles holds.
const MAX_CROSSING_DROPS: usize = 128;

/// Not upstream: the share of the drop's UV tolerances within which the drop point of a
/// curve knot counts as beside a `C0` knot line of the surface ([`knot_beside_line`]): half,
/// as far as the walk lets a span end sit off the line it folds onto.
const KNOT_FOLD_SHARE: f64 = 0.5;

/// Most seam crossings [`Surface::drop_curve_base`] follows inside one curve cache span.
const MAX_SEAM_CROSSINGS: usize = 128;

/// Which closed-surface seam axis(es) a solved span endpoint actually crossed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CrossedSeam {
    u: bool,
    v: bool,
}

impl CrossedSeam {
    const fn from_axis(axis: SurfParamType) -> Self {
        Self {
            u: matches!(axis, SurfParamType::U),
            v: matches!(axis, SurfParamType::V),
        }
    }
}

/// Which closed-surface seam directions are interior to the drop's UV domain (both sides
/// of the natural domain's seam lie on the boundary of the drop domain, so a trace exiting
/// across the seam continues from the opposite seam boundary as a new UV curve piece).
#[derive(Debug, Clone, Copy)]
struct SeamWrap {
    u: bool,
    v: bool,
    nat: Extent2d,
}

impl SeamWrap {
    fn new(closed_u: bool, closed_v: bool, uv_domain: &Extent2d, nat: &Extent2d) -> Self {
        let tol_u = EFF_ZERO_PARAM * (1.0 + nat.x_length());
        let tol_v = EFF_ZERO_PARAM * (1.0 + nat.y_length());
        // Require both natural seam edges to lie inside `uv_domain` (never inset from them)
        // so wrapping to the opposite natural seam edge never places a point outside the
        // working drop domain.
        Self {
            u: closed_u
                && uv_domain.min().x <= nat.min().x
                && (nat.min().x - uv_domain.min().x) <= tol_u
                && uv_domain.max().x >= nat.max().x
                && (uv_domain.max().x - nat.max().x) <= tol_u,
            v: closed_v
                && uv_domain.min().y <= nat.min().y
                && (nat.min().y - uv_domain.min().y) <= tol_v
                && uv_domain.max().y >= nat.max().y
                && (uv_domain.max().y - nat.max().y) <= tol_v,
            nat: *nat,
        }
    }

    const fn any(self) -> bool {
        self.u || self.v
    }

    /// If `pt` is leaving `uv_domain` strictly across a wrappable seam (not at a pole, and
    /// not simultaneously leaving a non-wrappable boundary — including transverse crossings
    /// inside `DropPt::set_properties`'s 30-degree dead band), returns `(arriving_uv,
    /// departing_uv, crossed)`: the snapped point on the arriving seam side, the matching
    /// point on the opposite seam side, and which axis(es) actually crossed at `pt.t`. On a
    /// doubly closed surface, both axes wrap together only when both axes' linear root
    /// parameters `t_u`, `t_v` coincide with `pt.t` within `t_zero` (and both coordinates lie
    /// within parameter zero of their seam); otherwise only the axis whose crossing occurs
    /// earlier along the curve wraps so `arriving_uv` and `departing_uv` always name the same
    /// 3D point and later roots stay unwrapped until their own parameter.
    #[allow(clippy::too_many_arguments)]
    fn exit_crossing(
        self,
        k: &Kernel,
        surface: &Surface,
        pt: &DropPt,
        uv_domain: &Extent2d,
        uv_tol_x: f64,
        uv_tol_y: f64,
        t_zero: f64,
    ) -> Result<Option<(Point2, Point2, CrossedSeam)>> {
        if !self.any() || truthy(pt.on_pole) {
            return Ok(None);
        }
        let uv = pt.uv_pd[0];
        let tan = pt.uv_pd[1];
        let zero_tan = EFF_ZERO * (1.0 + tan.length());
        let zone_tol = zone_tol_3d(k, surface)?;
        let tol_u = max2(
            uv_tol_x,
            map_to_2d_dir(k, zone_tol, uv, Vec2::new(1.0, 0.0), surface)?,
        );
        let tol_v = max2(
            uv_tol_y,
            map_to_2d_dir(k, zone_tol, uv, Vec2::new(0.0, 1.0), surface)?,
        );

        let u_min = uv_domain.min().x;
        let u_max = uv_domain.max().x;
        let u_hit = if uv.x <= u_min + tol_u && tan.x < -zero_tan {
            if !self.u {
                return Ok(None);
            }
            Some(((uv.x - u_min).abs(), self.nat.min().x, self.nat.max().x))
        } else if uv.x >= u_max - tol_u && tan.x > zero_tan {
            if !self.u {
                return Ok(None);
            }
            Some(((u_max - uv.x).abs(), self.nat.max().x, self.nat.min().x))
        } else {
            None
        };

        let v_min = uv_domain.min().y;
        let v_max = uv_domain.max().y;
        let v_hit = if uv.y <= v_min + tol_v && tan.y < -zero_tan {
            if !self.v {
                return Ok(None);
            }
            Some(((uv.y - v_min).abs(), self.nat.min().y, self.nat.max().y))
        } else if uv.y >= v_max - tol_v && tan.y > zero_tan {
            if !self.v {
                return Ok(None);
            }
            Some(((v_max - uv.y).abs(), self.nat.max().y, self.nat.min().y))
        } else {
            None
        };

        let (wrap_u, wrap_v) = match (u_hit, v_hit) {
            (Some((du, _, _)), Some((dv, _, _))) => {
                let eps_u = EFF_ZERO_PARAM * (1.0 + self.nat.x_length());
                let eps_v = EFF_ZERO_PARAM * (1.0 + self.nat.y_length());
                // Compare source-parameter distance to each seam root (`dt_u = du / |u'|`,
                // `dt_v = dv / |v'|`, cross-multiplied without division). Both axes cross at
                // the same curve parameter only when both roots fall within `t_zero` of `pt.t`
                // and within parameter zero of their seam edges; otherwise wrap the axis whose
                // crossing occurs earlier along the curve.
                let u_at_t = du <= eps_u && du <= tan.x.abs() * t_zero;
                let v_at_t = dv <= eps_v && dv <= tan.y.abs() * t_zero;
                if u_at_t && v_at_t {
                    (true, true)
                } else if du * tan.y.abs() <= dv * tan.x.abs() {
                    (true, false)
                } else {
                    (false, true)
                }
            }
            (Some(_), None) => (true, false),
            (None, Some(_)) => (false, true),
            (None, None) => return Ok(None),
        };

        let mut arriving = uv;
        let mut departing = uv;
        if wrap_u {
            if let Some((_, arr_u, dep_u)) = u_hit {
                arriving.x = arr_u;
                departing.x = dep_u;
            }
        }
        if wrap_v {
            if let Some((_, arr_v, dep_v)) = v_hit {
                arriving.y = arr_v;
                departing.y = dep_v;
            }
        }
        Ok(Some((
            arriving,
            departing,
            CrossedSeam {
                u: wrap_u,
                v: wrap_v,
            },
        )))
    }

    /// Classifies `pt` via [`Self::exit_crossing`] and re-evaluates [`DropPt::set_properties`]
    /// at the snapped `arriving_uv` before accepting it. Returns `Ok(None)` if the stored UV
    /// does not drop ([`PointOutcome::Success`]), lands on a pole, or violates the normal-line gate
    /// `max(1, drop_to_surf) * approx_tol_3d`.
    #[allow(clippy::too_many_arguments)]
    fn snapped_exit_crossing(
        self,
        k: &Kernel,
        surface: &Surface,
        offset: &mut DropOffset,
        singularities: u32,
        pt: &DropPt,
        uv_domain: &Extent2d,
        uv_tol_x: f64,
        uv_tol_y: f64,
        approx_tol_3d: f64,
        t_zero: f64,
    ) -> Result<Option<(DropPt, CrossedSeam)>> {
        let Some((arriving_uv, _, axes)) =
            self.exit_crossing(k, surface, pt, uv_domain, uv_tol_x, uv_tol_y, t_zero)?
        else {
            return Ok(None);
        };
        let mut snapped = *pt;
        snapped.uv_pd[0] = arriving_uv;
        snapped.crv_pd[1] = -snapped.crv_pd[1];
        let ret = match snapped.set_properties(
            k,
            surface,
            offset,
            singularities,
            approx_tol_3d,
            uv_domain,
            false,
        ) {
            Ok(code) => code,
            Err(e) if e.is_unported_or_cancelled() => return Err(e),
            Err(e) => status_of(&e),
        };
        if !ret.is_success() || truthy(snapped.on_pole) {
            return Ok(None);
        }
        snapped.crv_pd[1] = -snapped.crv_pd[1];
        snapped.uv_pd[1] = -snapped.uv_pd[1];
        if snapped.on_boundary != Some(false) {
            if snapped.leaving_domain != Some(false) {
                snapped.leaving_domain = Some(false);
                snapped.entering_domain = Some(true);
            } else if snapped.entering_domain != Some(false) {
                snapped.leaving_domain = Some(true);
                snapped.entering_domain = Some(false);
            }
        }
        let scaled_limit = max2(1.0, snapped.drop_to_surf) * approx_tol_3d;
        if !(snapped.approx_dev.is_finite()
            && scaled_limit.is_finite()
            && snapped.approx_dev < scaled_limit)
        {
            return Ok(None);
        }
        if axes.u {
            snapped.uv_pd[0].x = arriving_uv.x;
        }
        if axes.v {
            snapped.uv_pd[0].y = arriving_uv.y;
        }
        snapped.on_boundary = Some(true);
        snapped.on_seam = Some(true);
        snapped.leaving_domain = Some(true);
        snapped.entering_domain = Some(false);
        Ok(Some((snapped, axes)))
    }

    /// Maps the arriving seam point `uv` to the opposite seam side for each axis in `crossed`
    /// where the outgoing branch leaves across that seam. Uses the outgoing first-order UV
    /// tangent when nonzero across the seam; when that tangent component is zero (a
    /// higher-order tangent crossing vs. a mirror-image bounce at a curve knot), probes the
    /// outgoing curve position on `(t_start, t_max]` with [`drop_point_near_seam`] to select
    /// the actual departing seam side. Returns `None` when the outgoing branch stays on the
    /// arriving chart.
    #[allow(clippy::too_many_arguments)]
    fn wrap_for_outgoing(
        self,
        k: &Kernel,
        surface: &Surface,
        uv_domain: &Extent2d,
        curve: &Curve,
        t_start: f64,
        t_max: f64,
        uv: Point2,
        out_tan: Vec2,
        uv_tol_x: f64,
        uv_tol_y: f64,
        approx_tol_3d: f64,
        crossed: CrossedSeam,
    ) -> Result<Option<Point2>> {
        let zero_tan = EFF_ZERO * (1.0 + out_tan.length());
        let mut departing = uv;
        let mut wrapped = false;

        let probe_axis_crosses =
            |axis: SurfParamType, at_max: bool, uv_tol_across: f64| -> Result<bool> {
                if t_max <= t_start + EFF_ZERO {
                    return Ok(false);
                }
                let (min_p, max_p, mid_p, len_p) = if axis == SurfParamType::U {
                    (
                        self.nat.min().x,
                        self.nat.max().x,
                        self.nat.mid().x,
                        self.nat.x_length(),
                    )
                } else {
                    (
                        self.nat.min().y,
                        self.nat.max().y,
                        self.nat.mid().y,
                        self.nat.y_length(),
                    )
                };
                // Wait until the probed foot moves past `near_seam_band` so boundary clamping
                // on the wrong seam edge exceeds `approx_tol_3d` and cannot mask the true side.
                let band = max2(uv_tol_across, EFF_ZERO_SQRT * (1.0 + len_p));
                // Start at the second-order scale `dt^2 ~ EFF_ZERO_SQRT` and double up to
                // `t_max` for higher-order tangencies.
                let mut dt = (t_max - t_start) * EFF_ZERO_SQRT.sqrt();
                for _ in 0..16 {
                    let t_probe = min2(t_max, t_start + dt);
                    if let Some(uv_probe) = drop_point_near_seam(
                        k,
                        surface,
                        uv_domain,
                        self,
                        curve,
                        t_probe,
                        uv,
                        approx_tol_3d,
                    )? {
                        let p = if axis == SurfParamType::U {
                            uv_probe.x
                        } else {
                            uv_probe.y
                        };
                        let signed_off = if at_max {
                            if p >= mid_p {
                                p - max_p
                            } else {
                                (p + len_p) - max_p
                            }
                        } else if p <= mid_p {
                            p - min_p
                        } else {
                            (p - len_p) - min_p
                        };
                        if signed_off.is_finite() && signed_off.abs() > band {
                            return Ok(if at_max {
                                signed_off > 0.0
                            } else {
                                signed_off < 0.0
                            });
                        }
                    }
                    if t_probe >= t_max {
                        break;
                    }
                    dt *= 2.0;
                }
                Ok(false)
            };

        if crossed.u && self.u {
            let eps_u = EFF_ZERO_PARAM * (1.0 + self.nat.x_length());
            if (uv.x - self.nat.min().x).abs() <= eps_u {
                let crosses = if out_tan.x < -zero_tan {
                    true
                } else if out_tan.x > zero_tan {
                    false
                } else {
                    probe_axis_crosses(SurfParamType::U, false, uv_tol_x)?
                };
                if crosses {
                    departing.x = self.nat.max().x;
                    wrapped = true;
                }
            } else if (uv.x - self.nat.max().x).abs() <= eps_u {
                let crosses = if out_tan.x > zero_tan {
                    true
                } else if out_tan.x < -zero_tan {
                    false
                } else {
                    probe_axis_crosses(SurfParamType::U, true, uv_tol_x)?
                };
                if crosses {
                    departing.x = self.nat.min().x;
                    wrapped = true;
                }
            }
        }
        if crossed.v && self.v {
            let eps_v = EFF_ZERO_PARAM * (1.0 + self.nat.y_length());
            if (uv.y - self.nat.min().y).abs() <= eps_v {
                let crosses = if out_tan.y < -zero_tan {
                    true
                } else if out_tan.y > zero_tan {
                    false
                } else {
                    probe_axis_crosses(SurfParamType::V, false, uv_tol_y)?
                };
                if crosses {
                    departing.y = self.nat.max().y;
                    wrapped = true;
                }
            } else if (uv.y - self.nat.max().y).abs() <= eps_v {
                let crosses = if out_tan.y > zero_tan {
                    true
                } else if out_tan.y < -zero_tan {
                    false
                } else {
                    probe_axis_crosses(SurfParamType::V, true, uv_tol_y)?
                };
                if crosses {
                    departing.y = self.nat.min().y;
                    wrapped = true;
                }
            }
        }

        Ok(wrapped.then_some(departing))
    }

    /// Which wrappable seam axis (`U` or `V`) jumped by more than half the natural domain
    /// between `start_uv` (strictly inside the domain away from that seam) and `end_uv`.
    fn jumped_axis(self, start_uv: Point2, end_uv: Point2) -> Option<SurfParamType> {
        if self.u {
            let u_len = self.nat.x_length();
            let u_min = self.nat.min().x;
            let u_max = self.nat.max().x;
            let u_mid = self.nat.mid().x;
            let eps = EFF_ZERO_PARAM * (1.0 + u_len);
            if (end_uv.x - start_uv.x).abs() > u_len / 2.0
                && ((start_uv.x > u_mid && start_uv.x < u_max - eps && end_uv.x < u_mid)
                    || (start_uv.x < u_mid && start_uv.x > u_min + eps && end_uv.x > u_mid))
            {
                return Some(SurfParamType::U);
            }
        }
        if self.v {
            let v_len = self.nat.y_length();
            let v_min = self.nat.min().y;
            let v_max = self.nat.max().y;
            let v_mid = self.nat.mid().y;
            let eps = EFF_ZERO_PARAM * (1.0 + v_len);
            if (end_uv.y - start_uv.y).abs() > v_len / 2.0
                && ((start_uv.y > v_mid && start_uv.y < v_max - eps && end_uv.y < v_mid)
                    || (start_uv.y < v_mid && start_uv.y > v_min + eps && end_uv.y > v_mid))
            {
                return Some(SurfParamType::V);
            }
        }
        None
    }
}

/// Drops a single curve point at `t` onto `surface` near `uv_guess` using one branch-aware
/// `Normalize` local solve (also seeded on the opposite wrappable seam boundary when
/// `uv_guess` lies near a seam), picking the valid normal foot closest in cyclic UV distance
/// to `uv_guess` so a closed surface stays on the active trace branch. Returns `None` if no
/// valid normal-line foot is found on that branch.
#[allow(clippy::too_many_arguments)]
fn drop_point_near_seam(
    k: &Kernel,
    surface: &Surface,
    uv_domain: &Extent2d,
    seam_wrap: SeamWrap,
    curve: &Curve,
    t: f64,
    uv_guess: Point2,
    approx_tol_3d: f64,
) -> Result<Option<Point2>> {
    let pt_3d = curve.evaluate_point(k, t)?;
    let u_len = seam_wrap.nat.x_length();
    let v_len = seam_wrap.nat.y_length();

    let cyclic_uv_dist = |uv: Point2| {
        let du = (uv.x - uv_guess.x).abs();
        let du = if seam_wrap.u {
            min2(du, (u_len - du).abs())
        } else {
            du
        };
        let dv = (uv.y - uv_guess.y).abs();
        let dv = if seam_wrap.v {
            min2(dv, (v_len - dv).abs())
        } else {
            dv
        };
        du + dv
    };

    let mut seeds = [Some(uv_guess), None];
    let tol_u = EFF_ZERO_SQRT * (1.0 + u_len);
    let tol_v = EFF_ZERO_SQRT * (1.0 + v_len);
    if seam_wrap.u {
        if (uv_guess.x - seam_wrap.nat.min().x).abs() <= tol_u {
            seeds[1] = Some(Point2::new(seam_wrap.nat.max().x, uv_guess.y));
        } else if (uv_guess.x - seam_wrap.nat.max().x).abs() <= tol_u {
            seeds[1] = Some(Point2::new(seam_wrap.nat.min().x, uv_guess.y));
        }
    }
    if seeds[1].is_none() && seam_wrap.v {
        if (uv_guess.y - seam_wrap.nat.min().y).abs() <= tol_v {
            seeds[1] = Some(Point2::new(uv_guess.x, seam_wrap.nat.max().y));
        } else if (uv_guess.y - seam_wrap.nat.max().y).abs() <= tol_v {
            seeds[1] = Some(Point2::new(uv_guess.x, seam_wrap.nat.min().y));
        }
    }

    let mut best: Option<(Point2, f64)> = None;
    for seed in seeds.into_iter().flatten() {
        let r = surface.local_point_solve::<NoObject>(
            k,
            uv_domain,
            SolverOperation::Normalize,
            pt_3d,
            seed,
        )?;
        if !r.found {
            continue;
        }
        let s = &r.solution.start;
        let uv = Point2::new(
            s.parameters.first().copied().unwrap_or(0.0),
            s.parameters.get(1).copied().unwrap_or(0.0),
        );
        if !(uv.x.is_finite() && uv.y.is_finite()) {
            continue;
        }
        let p = surface.evaluate_point(k, uv)?;
        let n = surface.evaluate_normal(k, uv, Side::Left, Side::Left)?;
        // Match `DropPt::set_properties`'s normal-line tolerance (`max(1, drop_param) *
        // approx_tol_3d`, keeping the sign of `drop_param`) so every accepted bracket point
        // obeys the exact same gate as `set_properties`.
        let (dev, drop_param) = line_point_distance(p, n, pt_3d);
        let scaled_limit = max2(1.0, drop_param) * approx_tol_3d;
        let d = cyclic_uv_dist(uv);
        if !(dev.is_finite() && scaled_limit.is_finite() && d.is_finite() && dev <= scaled_limit) {
            continue;
        }
        if best.is_none_or(|(_, best_d)| d < best_d) {
            best = Some((uv, d));
        }
    }

    Ok(best.map(|(uv, _)| uv))
}

/// Finds the exact drop point where the dropped curve crosses a closed seam (`axis`, `U` or
/// `V`) between `start` and `(end_t, end_uv)`.
///
/// The crossing regime is chosen from the bracket geometry before any solve:
/// - While either bracket end lies outside `near_seam_band = max(uv_tol_across,
///   EFF_ZERO_SQRT * (1 + len_p))` (the parameter width of `approx_tol_3d` from
///   [`seam_uv_tols`] and `local_point_solve`'s `EFF_ZERO_SQRT` boundary floor), Illinois
///   false position narrows the bracket with [`drop_point_near_seam`] alone (returning `None`
///   if any probe has no valid normal foot within `approx_tol_3d`).
/// - Once a bracket or probe enters `near_seam_band`, exact 2x2 Newton solves the normal-foot
///   seam-orthogonality system `(C(t) - S(seam, q)) . S_along = 0`,
///   `(C(t) - S(seam, q)) . S_across = 0` inside the verified `[before.0, after.0]` bracket to
///   full parameter precision, avoiding the quadratic `dist^2` precision loss of boundary-clamped
///   distance minimization.
///
/// Returns `(crossing, crossed_seam)` where `crossing` is a `DropPt` lying on the arriving
/// seam side with its arriving tangent (pointing forward along the curve, `leaving_domain =
/// Some(true)`), and `crossed_seam` records which seam axis(es) actually crossed at `t_cross`
/// (both axes on a doubly closed surface only when the crossing hits the seam corner within
/// parameter zero), or `None` if no valid crossing is found.
#[allow(clippy::too_many_arguments)]
fn seam_crossing(
    k: &Kernel,
    surface: &Surface,
    offset: &mut DropOffset,
    singularities: u32,
    uv_domain: &Extent2d,
    seam_wrap: SeamWrap,
    axis: SurfParamType,
    curve: &Curve,
    approx_tol_3d: f64,
    keep_all_drop_curves: bool,
    start: &DropPt,
    end_t: f64,
    end_uv: Point2,
) -> Result<Option<(DropPt, CrossedSeam)>> {
    let (min_p, max_p, mid_p, len_p) = if axis == SurfParamType::U {
        (
            seam_wrap.nat.min().x,
            seam_wrap.nat.max().x,
            seam_wrap.nat.mid().x,
            seam_wrap.nat.x_length(),
        )
    } else {
        (
            seam_wrap.nat.min().y,
            seam_wrap.nat.max().y,
            seam_wrap.nat.mid().y,
            seam_wrap.nat.y_length(),
        )
    };
    let coord = |uv: Point2| if axis == SurfParamType::U { uv.x } else { uv.y };
    let other_coord = |uv: Point2| if axis == SurfParamType::U { uv.y } else { uv.x };
    let make_uv = |p: f64, q: f64| {
        if axis == SurfParamType::U {
            Point2::new(p, q)
        } else {
            Point2::new(q, p)
        }
    };

    let start_p = coord(start.uv_pd[0]);
    let crossing_high = start_p >= mid_p;
    let arriving_p = if crossing_high { max_p } else { min_p };
    let signed_offset = |p: f64| -> f64 {
        if crossing_high {
            if p >= mid_p {
                p - max_p
            } else {
                (p + len_p) - max_p
            }
        } else if p <= mid_p {
            p - min_p
        } else {
            (p - len_p) - min_p
        }
    };

    let off0 = signed_offset(start_p);
    let off1 = signed_offset(coord(end_uv));
    if !off0.is_finite() || !off1.is_finite() || off0 == 0.0 || off1 == 0.0 {
        return Ok(None);
    }
    if (off0 < 0.0) == (off1 < 0.0) {
        return Ok(None);
    }

    let mut before = (start.t, off0, other_coord(start.uv_pd[0]));
    let mut after = (end_t, off1, other_coord(end_uv));
    let mut moved_before: Option<bool> = None;
    let t_zero = EFF_ZERO_PARAM * (1.0 + start.t.abs() + end_t.abs());

    let (other_min, other_max) = if axis == SurfParamType::U {
        (uv_domain.min().y, uv_domain.max().y)
    } else {
        (uv_domain.min().x, uv_domain.max().x)
    };
    let other_len = other_max - other_min;
    let other_zero = EFF_ZERO_PARAM * (1.0 + other_len);
    let from_left_u = if axis == SurfParamType::U {
        !crossing_high
    } else {
        true
    };
    let from_left_v = if axis == SurfParamType::V {
        !crossing_high
    } else {
        true
    };

    // Parameter width around the seam where `approx_tol_3d` (`seam_uv_tols`) or
    // `local_point_solve`'s `EFF_ZERO_SQRT` floor limits boundary-clamped distance drops.
    let (uv_tol_u, uv_tol_v) = seam_uv_tols(k, surface, &seam_wrap.nat, approx_tol_3d)?;
    let uv_tol_across = if axis == SurfParamType::U {
        uv_tol_u
    } else {
        uv_tol_v
    };
    let near_seam_band = max2(uv_tol_across, EFF_ZERO_SQRT * (1.0 + len_p));

    let secant_seed = |b: (f64, f64, f64), a: (f64, f64, f64)| -> (f64, f64) {
        let mut t = (b.0 * a.1 - a.0 * b.1) / (a.1 - b.1);
        if !(b.0 < t && t < a.0) {
            t = 0.5 * (b.0 + a.0);
        }
        let span = a.0 - b.0;
        let alpha = if span > 0.0 { (t - b.0) / span } else { 0.5 };
        let q = min2(max2(b.2 + alpha * (a.2 - b.2), other_min), other_max);
        (t, q)
    };

    // Choose construction from the bracket geometry before attempting any surface solve.
    let seed = if before.1.abs() <= near_seam_band && after.1.abs() <= near_seam_band {
        Some(secant_seed(before, after))
    } else {
        let mut localized = None;
        for _ in 0..MAX_CROSSING_DROPS {
            let mut t = (before.0 * after.1 - after.0 * before.1) / (after.1 - before.1);
            if !(before.0 < t && t < after.0) {
                t = 0.5 * (before.0 + after.0);
            }
            if !(before.0 < t && t < after.0) {
                localized = Some((0.5 * (before.0 + after.0), 0.5 * (before.2 + after.2)));
                break;
            }
            let alpha = (t - before.0) / (after.0 - before.0);
            let off_guess = before.1 + alpha * (after.1 - before.1);
            let other_guess = before.2 + alpha * (after.2 - before.2);
            let mut p_guess = arriving_p + off_guess;
            if p_guess < min_p {
                p_guess += len_p;
            } else if p_guess > max_p {
                p_guess -= len_p;
            }
            let uv_guess = uv_domain.clamp_point(make_uv(p_guess, other_guess));

            let Some(uv) = drop_point_near_seam(
                k,
                surface,
                uv_domain,
                seam_wrap,
                curve,
                t,
                uv_guess,
                approx_tol_3d,
            )?
            else {
                return Ok(None);
            };
            let off = signed_offset(coord(uv));
            let other = other_coord(uv);
            if !off.is_finite() || !other.is_finite() {
                return Ok(None);
            }
            if off.abs() <= near_seam_band || (after.0 - before.0) <= t_zero {
                localized = Some((t, other));
                break;
            }

            let on_starts_side = (off < 0.0) == (before.1 < 0.0);
            if on_starts_side {
                before = (t, off, other);
                if moved_before == Some(true) {
                    after.1 *= 0.5;
                }
            } else {
                after = (t, off, other);
                if moved_before == Some(false) {
                    before.1 *= 0.5;
                }
            }
            moved_before = Some(on_starts_side);
        }
        localized
    };

    let Some((mut t_cross, mut cross_other)) = seed else {
        return Ok(None);
    };
    cross_other = min2(max2(cross_other, other_min), other_max);

    // Exact 2x2 Newton refinement of the seam normal-foot equations inside `[before.0, after.0]`:
    //   F1(t, q) = (C(t) - S(seam, q)) . S_along(seam, q) = 0
    //   F2(t, q) = (C(t) - S(seam, q)) . S_across(seam, q) = 0
    // Both vanish iff `C(t) - S(seam, q)` lies on the surface normal line at `(arriving_p, q)`.
    for _ in 0..8 {
        let crv = curve.evaluate(k, t_cross, 1, false, true)?;
        let (Some(&c_pt), Some(&c_vel)) = (crv.first(), crv.get(1)) else {
            break;
        };
        let seam_uv = uv_domain.clamp_point(make_uv(arriving_p, cross_other));
        let [p_seam, su, sv, suv, suu, svv] =
            surface.evaluate_2nd_derivatives(k, seam_uv, from_left_u, from_left_v)?;
        let (across, along, along_2) = if axis == SurfParamType::U {
            (su, sv, svv)
        } else {
            (sv, su, suu)
        };
        let r = c_pt - p_seam;
        let f2 = r.dot(across);
        let j21 = c_vel.dot(across);

        let (dt, dq) = if other_len <= EFF_ZERO_PARAM {
            if !j21.is_finite() || j21.abs() <= EFF_ZERO_SQ {
                break;
            }
            (-f2 / j21, 0.0)
        } else {
            let f1 = r.dot(along);
            let j11 = c_vel.dot(along);
            let j12 = -along.length_squared() + r.dot(along_2);
            let j22 = -along.dot(across) + r.dot(suv);
            let det = j11 * j22 - j12 * j21;
            // Unit-invariant relative singularity test: `j11*j22` and `j12*j21` share units
            // `[L^4 / (T * Q)]` with `det`.
            let det_scale = (j11 * j22).abs() + (j12 * j21).abs();
            if !det.is_finite() || det.abs() <= max2(EFF_ZERO * det_scale, EFF_ZERO_SQ) {
                break;
            }
            ((j12 * f2 - j22 * f1) / det, (j21 * f1 - j11 * f2) / det)
        };

        if !(dt.is_finite() && dq.is_finite()) {
            break;
        }
        let t_next = min2(max2(t_cross + dt, before.0), after.0);
        let q_next = min2(max2(cross_other + dq, other_min), other_max);
        let converged =
            (t_next - t_cross).abs() <= t_zero && (q_next - cross_other).abs() <= other_zero;
        t_cross = t_next;
        cross_other = q_next;
        if converged {
            break;
        }
    }

    if !(start.t + EFF_ZERO < t_cross && t_cross < end_t - EFF_ZERO) {
        return Ok(None);
    }

    let mut crossing = DropPt::new(t_cross, start.degen_curve);
    let crv = curve.evaluate(k, t_cross, 2, false, true)?;
    for (dst, src) in crossing.crv_pd.iter_mut().zip(crv.iter()) {
        *dst = *src;
    }
    crossing.uv_pd[0] = uv_domain.clamp_point(make_uv(arriving_p, cross_other));

    // Evaluate arriving properties with tangent reversed (as `DropPt::get_next_point` does).
    crossing.crv_pd[1] = -crossing.crv_pd[1];
    let ret = match crossing.set_properties(
        k,
        surface,
        offset,
        singularities,
        approx_tol_3d,
        uv_domain,
        false,
    ) {
        Ok(code) => code,
        Err(e) if e.is_unported_or_cancelled() => return Err(e),
        Err(e) => status_of(&e),
    };
    if ret == PointOutcome::Failed {
        return Ok(None);
    }
    crossing.crv_pd[1] = -crossing.crv_pd[1];
    crossing.uv_pd[1] = -crossing.uv_pd[1];
    if crossing.on_boundary != Some(false) {
        if crossing.leaving_domain != Some(false) {
            crossing.leaving_domain = Some(false);
            crossing.entering_domain = Some(true);
        } else if crossing.entering_domain != Some(false) {
            crossing.leaving_domain = Some(true);
            crossing.entering_domain = Some(false);
        }
    }

    let ok = ret.is_success()
        || (keep_all_drop_curves && ret.is_approximate() && crossing.approx_dev < approx_tol_3d);
    if !ok || truthy(crossing.on_pole) {
        return Ok(None);
    }
    if !ret.is_success() {
        crossing.good_drop = Some(true);
    }
    // Pin exact arriving seam coordinate and mark the transverse crossing as leaving so
    // shallow crossings (< 30 deg, inside `set_properties`'s dead band) still wrap cleanly.
    // On a doubly closed surface, mark the other closed axis crossed only when its own linear
    // root parameter coincides with `t_cross` within `t_zero` (`|other - edge| <= |other'| *
    // t_zero` and within `other_zero`), never by coordinate proximity alone.
    let mut crossed = CrossedSeam::from_axis(axis);
    if axis == SurfParamType::U {
        crossing.uv_pd[0].x = arriving_p;
        if seam_wrap.v {
            let dv_dt = crossing.uv_pd[1].y;
            let d_min = (crossing.uv_pd[0].y - seam_wrap.nat.min().y).abs();
            let d_max = (seam_wrap.nat.max().y - crossing.uv_pd[0].y).abs();
            if dv_dt < 0.0 && d_min <= other_zero && d_min <= dv_dt.abs() * t_zero {
                crossing.uv_pd[0].y = seam_wrap.nat.min().y;
                crossed.v = true;
            } else if dv_dt > 0.0 && d_max <= other_zero && d_max <= dv_dt.abs() * t_zero {
                crossing.uv_pd[0].y = seam_wrap.nat.max().y;
                crossed.v = true;
            }
        }
    } else {
        crossing.uv_pd[0].y = arriving_p;
        if seam_wrap.u {
            let du_dt = crossing.uv_pd[1].x;
            let d_min = (crossing.uv_pd[0].x - seam_wrap.nat.min().x).abs();
            let d_max = (seam_wrap.nat.max().x - crossing.uv_pd[0].x).abs();
            if du_dt < 0.0 && d_min <= other_zero && d_min <= du_dt.abs() * t_zero {
                crossing.uv_pd[0].x = seam_wrap.nat.min().x;
                crossed.u = true;
            } else if du_dt > 0.0 && d_max <= other_zero && d_max <= du_dt.abs() * t_zero {
                crossing.uv_pd[0].x = seam_wrap.nat.max().x;
                crossed.u = true;
            }
        }
    }
    let across = if axis == SurfParamType::U {
        crossing.uv_pd[1].x
    } else {
        crossing.uv_pd[1].y
    };
    if (crossing_high && across > 0.0) || (!crossing_high && across < 0.0) {
        crossing.on_boundary = Some(true);
        crossing.on_seam = Some(true);
        crossing.leaving_domain = Some(true);
        crossing.entering_domain = Some(false);
    }
    Ok(Some((crossing, crossed)))
}

/// Not upstream: the drop point, dropped from `start`, where the dropped curve crosses the
/// surface's `C0` knot line `line` between `start` and `end`, which are on its two sides:
/// the root of the drop's offset from the line ([`KnotLine::offset`]) over the curve
/// parameter, bracketed by the two ends and found by false position with the Illinois
/// rule. The root is a drop point on the line ([`KnotLines::settle`], through
/// [`DropPt::set_properties`]), its UV tangent that of the side `start` is on.
///
/// `None` when the surface is creased where the curve crosses the line (the drop point
/// there is not put on it), when the bracket closes without a drop point on the line
/// (the drop jumps across it), or when the point on the line does not drop
/// ([`PointOutcome::Success`]) as a split point has to: the span is then left to the accuracy test,
/// as upstream.
#[allow(clippy::too_many_arguments)] // `GetNextPoint`'s, the span and the line
fn knot_line_crossing(
    k: &Kernel,
    surface: &Surface,
    offset: &mut DropOffset,
    singularities: u32,
    pole_points: &[Point3],
    uv_domain: &Extent2d,
    srf_closure: SurfParamType,
    curve: &Curve,
    approx_tol_3d: f64,
    start: &DropPt,
    end: &DropPt,
    line: KnotLine,
) -> Result<Option<DropPt>> {
    let mut before = (start.t, line.offset(start.uv_pd[0]));
    let mut after = (end.t, line.offset(end.uv_pd[0]));
    let mut moved_before: Option<bool> = None;
    for _ in 0..MAX_CROSSING_DROPS {
        let mut t = (before.0 * after.1 - after.0 * before.1) / (after.1 - before.1);
        if !(before.0 < t && t < after.0) {
            t = 0.5 * (before.0 + after.0);
        }
        if !(before.0 < t && t < after.0) {
            return Ok(None);
        }
        let mut point = *end;
        let status = match start.get_next_point(
            k,
            surface,
            offset,
            singularities,
            Some(pole_points),
            uv_domain,
            srf_closure,
            curve,
            approx_tol_3d,
            t,
            &mut point,
        ) {
            Ok(code) => code,
            Err(e) if e.is_unported_or_cancelled() => return Err(e),
            Err(_) => return Ok(None),
        };
        let off = line.offset(point.uv_pd[0]);
        let [on_u_line, on_v_line] = point.on_knot_line;
        let on_line = if line.direction == SurfParamType::U {
            on_u_line
        } else {
            on_v_line
        };
        if on_line {
            return Ok(status.is_success().then_some(point));
        }
        // (an end that was not dropped has no UV point; one within the parameter zero
        // of the line that was not put on it is on a crease of the surface)
        if status == PointOutcome::BadSurfacePoint
            || !off.is_finite()
            || offset.knot_lines().is_within_zero(line, point.uv_pd[0])
        {
            return Ok(None);
        }
        // the Illinois rule: an end kept twice running has its offset halved
        let on_starts_side = (off < 0.0) == (before.1 < 0.0);
        if on_starts_side {
            before = (t, off);
            if moved_before == Some(true) {
                after.1 *= 0.5;
            }
        } else {
            after = (t, off);
            if moved_before == Some(false) {
                before.1 *= 0.5;
            }
        }
        moved_before = Some(on_starts_side);
    }
    Ok(None)
}

/// Not upstream (#29195): whether the piece of the dropped curve a knot-line crossing at
/// `crossing` would split off at a span end is no longer than the pole tolerance of
/// `SmBSplineCurve::Test #15` (`ZONE_TOL_3D / 10`): a span of that length, flushed as a
/// cubic Hermite, has its four control points within the tolerance of one another and is
/// refused as `Bad Repeated CPts`. The piece is measured in the surface's (u, v): the
/// space of the 2D trim whose control points the check compares, so a surface whose
/// parameter runs slower than its 3D size is measured by what the check sees. A restored
/// end's `crv_pd` is not taken back from the span stack, and a sliver's control points
/// lie in its chord's hull, so a chord within the tolerance keeps the whole polygon
/// there.
fn crossing_leaves_a_sliver(start: &DropPt, end: &DropPt, crossing: &DropPt) -> bool {
    let pole_tol = ZONE_TOL_3D / 10.0;
    let at_crossing = crossing.uv_pd[0];
    [start, end]
        .iter()
        .any(|pt| at_crossing.distance(pt.uv_pd[0]) <= pole_tol)
}

/// Not upstream: whether the span from `start` to `end`, the drop points of two knots of the
/// dropped curve, is so short that the two knots are one but for rounding: a tenth of the pole
/// tolerance of `SmBSplineCurve::Test #15`, which refuses it as `Bad Repeated CPts` as it does
/// the pieces of [`crossing_leaves_a_sliver`]. A round's contact line has such knots, 2e-9 to
/// 7e-9 apart, where the net it is made on has them.
///
/// Two knots about the pole tolerance apart stay (solidcraft#39078): on the rim of a plate cut
/// by an ellipse and chamfered all round, two lie 0.99999e-6 apart, and with a span over both
/// the chamfer is refused as not a closed solid, where it builds with them kept.
fn knots_leave_a_sliver(start: &DropPt, end: &DropPt) -> bool {
    end.uv_pd[0].distance(start.uv_pd[0]) <= ZONE_TOL_3D / 100.0
}

/// Not upstream: whether `end`, the drop point of a curve knot reached from `start`, lies
/// beside a `C0` knot line of the surface, within `reach` of it (in u for a `u = knot` line,
/// in v for a `v = knot` line) but not on it (farther than the parameter zero): past the
/// line the span from `start` crosses first, or before the line its UV tangent heads for
/// ([`KnotLines::ahead_within`]). The span walk ends a span on every line it crosses
/// ([`knot_line_crossing`]) and every curve knot, so such a knot leaves a sliver span between
/// it and the line, its control points closer together than a coincident-point test allows
/// and its tangents those of a corner a fraction of the tolerance away (T-5017).
///
/// Not where `start` is within `reach` of that line too: the span then crosses it right
/// where it starts (a trace starting beside the line), and the sliver between the start and
/// the line is not the knot's to fold.
fn knot_beside_line(lines: &KnotLines, start: &DropPt, end: &DropPt, reach: [f64; 2]) -> bool {
    let uv = end.uv_pd[0];
    let within = |line: KnotLine, at: Point2| {
        let reach = if line.direction == SurfParamType::U {
            reach[0]
        } else {
            reach[1]
        };
        line.offset(at).abs() <= reach
    };
    let beside = |line: KnotLine| {
        within(line, uv) && !lines.is_within_zero(line, uv) && !within(line, start.uv_pd[0])
    };
    lines.crossed(start.uv_pd[0], uv).is_some_and(beside)
        || lines
            .ahead_within(uv, end.uv_pd[1], reach)
            .is_some_and(beside)
}

/// The outcome upstream stores for a failed `GetNextPoint` (see the module notes).
fn status_of(e: &SolidError) -> PointOutcome {
    if let Some(code) = e.upstream_status() {
        return PointOutcome::from_status(code);
    }
    match e {
        SolidError::InvalidInput { .. } | SolidError::PortInvariant { .. } => {
            PointOutcome::InvalidInput
        }
        SolidError::NotConverged { .. } => PointOutcome::NotConverging,
        _ => PointOutcome::Failed,
    }
}

/// An `SmBoolean` member read as a truth value (`UNSURE` is true).
const fn truthy(b: Option<bool>) -> bool {
    !matches!(b, Some(false))
}

/// A successful drop may still leave the surface or hit a pole in the
/// curve's interior. Initial and restored endpoints obey the same rule.
fn checked_endpoint_status(
    status: PointOutcome,
    end: &DropPt,
    interval: &Extent1d,
) -> PointOutcome {
    if (truthy(end.on_pole) || truthy(end.leaving_domain))
        && !interval.is_value_on_boundary(end.t, EFF_ZERO).0
    {
        PointOutcome::OutsideOfDomain
    } else {
        status
    }
}

/// Apply the same geometric rejection and approximation recovery to both an
/// initial endpoint and one restored after subdivision. A numerical normal-line
/// solve failure may be kept only under the caller's existing approximation
/// policy; an interior pole or domain exit is never recovered this way.
fn accepted_endpoint_status(
    status: PointOutcome,
    end: &mut DropPt,
    interval: &Extent1d,
    keep_all_drop_curves: bool,
    approx_tol_3d: f64,
) -> PointOutcome {
    let status = checked_endpoint_status(status, end, interval);
    if status.is_approximate() && keep_all_drop_curves && end.approx_dev < approx_tol_3d {
        end.good_drop = Some(true);
        PointOutcome::Success
    } else {
        status
    }
}

/// The endpoint a redrop from the actual start gives, when the redrop is accepted: the same
/// rule as the initial endpoint's, so a redrop that lands on an interior pole or leaves the
/// domain is a failed redrop (the caller keeps the saved point), however its solve ended.
fn accepted_redrop(
    status: PointOutcome,
    mut redrop: DropPt,
    interval: &Extent1d,
    keep_all_drop_curves: bool,
    approx_tol_3d: f64,
) -> Option<DropPt> {
    let status = accepted_endpoint_status(
        status,
        &mut redrop,
        interval,
        keep_all_drop_curves,
        approx_tol_3d,
    );
    status.is_success().then_some(redrop)
}

/// An `SmBoolean` argument of `SmDropCurveFail::Set`.
fn sm_bool(b: bool) -> i32 {
    i32::from(b)
}

/// A solution index past the drop's solutions: its loops run over the solutions found, after
/// the check that there is one (`SM_ERR`).
fn no_such_solution() -> SolidError {
    SolidError::intersect(
        OP,
        IntersectFailure::Defect {
            why: "the drop read a solution past those it found, though its loops run over \
                  the solutions found",
        },
    )
}

/// Not upstream (#32208): whether the surface point at `uv` lies within `tol_3d` of the
/// pole of one of the singular sides `singularities`, whose points are `poles`
/// ([`within_a_pole`]). A drop point the singularity test reads as singular by its
/// derivatives alone, farther than the tolerance from the pole, keeps its solved
/// parameters: given the pole direction of the curve's tangent instead, a circle 2.5e-5
/// from a cone's apex did not drop at 1e-5, and dropped at 1e-4 to a generator a quarter
/// turn off it.
///
/// A point that cannot be evaluated keeps the singularity test's answer, and so does one
/// the test calls singular in no direction (its derivatives could not be evaluated).
///
/// # Errors
///
/// Those of the surface evaluation: [`SolidError::Unported`] and cancellation.
fn start_at_a_pole(
    k: &Kernel,
    surface: &Surface,
    uv: Point2,
    singularities: u32,
    poles: &[Point3; 4],
    tol_3d: f64,
) -> Result<bool> {
    let Some(point) = ignored(surface.evaluate_point(k, uv))? else {
        return Ok(true);
    };
    Ok(within_a_pole(
        point,
        u64::from(singularities),
        poles,
        tol_3d,
    ))
}

/// Not upstream (#26782): where `start`'s drop point is on an end of a direction
/// `surface` is not closed in (`closed` as the drop found it for u and v) and the opposite
/// end of `nat`, the natural domain, is the same 3D point within `tol_3d` and in the drop
/// domain `uv_domain`, the point halfway between them is not (the ends meet at the start,
/// not along an edge collapsed to a pole), and the curve tangent leaves the domain across `start`'s end
/// ([`DropPt::is_moving_along_boundary`]), the direction (0 for u, 1 for v) and the
/// opposite end's parameter: the start the trace runs into the domain from. Otherwise
/// `None`.
///
/// # Errors
///
/// Those of the surface evaluations: [`SolidError::Unported`] and cancellation; a point
/// that cannot be evaluated answers `None`.
#[allow(clippy::too_many_arguments)] // the drop's start, its domains, closures and tolerances
fn meeting_end_entered(
    k: &Kernel,
    surface: &Surface,
    start: &DropPt,
    nat: &Extent2d,
    uv_domain: &Extent2d,
    closed: (bool, bool),
    (uv_tol_x, uv_tol_y): (f64, f64),
    tol_3d: f64,
) -> Result<Option<(usize, f64)>> {
    let uv = start.uv_pd[0];
    let (u_type, v_type) = nat.classify_point(uv, uv_tol_x, Some(uv_tol_y));
    for (axis, kind, is_closed, test) in [
        (0, u_type, closed.0, SurfParamType::U),
        (1, v_type, closed.1, SurfParamType::V),
    ] {
        let (lo, hi) = if axis == 0 {
            (nat.min().x, nat.max().x)
        } else {
            (nat.min().y, nat.max().y)
        };
        let other = match kind {
            _ if is_closed => continue,
            ExtentPointType::Start => hi,
            ExtentPointType::End => lo,
            _ => continue,
        };
        let opposite = if axis == 0 {
            Point2::new(other, uv.y)
        } else {
            Point2::new(uv.x, other)
        };
        if !uv_domain.contains_point(opposite, if axis == 0 { uv_tol_x } else { uv_tol_y }) {
            continue;
        }
        let (Some(here), Some(there)) = (
            ignored(surface.evaluate_point(k, uv))?,
            ignored(surface.evaluate_point(k, opposite))?,
        ) else {
            continue;
        };
        if here.distance(there) > tol_3d {
            continue;
        }
        // the ends meet at the start, not along a collapsed edge (a pole), where every
        // point of the edge is the start and the end the solve gave is as good as the other
        let halfway = if axis == 0 {
            Point2::new(0.5 * (lo + hi), uv.y)
        } else {
            Point2::new(uv.x, 0.5 * (lo + hi))
        };
        match ignored(surface.evaluate_point(k, halfway))? {
            Some(mid) if here.distance(mid) > tol_3d => {}
            _ => continue,
        }
        let leaves = start.is_moving_along_boundary(k, surface, nat, uv_tol_x, uv_tol_y, 5.0, test);
        if ignored(leaves)? == Some(PointContainment::Outside) {
            return Ok(Some((axis, other)));
        }
    }
    Ok(None)
}

/// The locals the `SM_SET*_DROP_CURVE_FAIL` macros record.
struct FailState<'a> {
    uv_domain: Extent2d,
    interval: Extent1d,
    approx_tol_3d: f64,
    keep_all: i32,
    degen_curve: i32,
    degen_surf_u: i32,
    degen_surf_v: i32,
    contained: i32,
    closed_u: i32,
    closed_v: i32,
    closure: SurfParamType,
    pole_points: Option<&'a [Point3]>,
    pole_normals: Option<&'a [Vec3]>,
    singularities: u64,
    approx_singularities: u64,
}

/// The output values the macros record at the time of the call.
struct FailOut<'a> {
    rd_max_drop: f64,
    rd_max_dev: f64,
    max_drop: f64,
    /// Whether the start solutions are recorded.
    solutions: bool,
    ctrl_poly: Option<&'a [Point3]>,
    knots: Option<&'a [f64]>,
    uv_curves: Option<&'a [BSplineCurve]>,
}

/// The part of a drop that names its caller's objects: the start point's solutions and the
/// failure record. [`Surface::drop_curve_base_of`] reaches both only through this, so the
/// trace is compiled once and not again for every handle type.
trait DropCaller {
    /// Drops the start point `point` onto `this` over `domain` (`SM_SO_MINIMIZE`, all
    /// solutions).
    fn solve_start(
        &mut self,
        k: &Kernel,
        this: &Surface,
        domain: &Extent2d,
        point: Point3,
        distance_tolerance: f64,
    ) -> Result<()>;
    /// The number of start solutions.
    fn len(&self) -> usize;
    /// The start UV of solution `i` (`sSolutions[i].m_vStart[0..2]`).
    fn start_uv(&self, i: usize) -> Result<Point2>;
    /// Sets parameter `p` of solution `i`'s start.
    fn set_start_param(&mut self, i: usize, p: usize, value: f64) -> Result<()>;
    /// `sSolutions.Add(sSolutions[i])`: the index of the copy.
    fn add_copy(&mut self, i: usize) -> Result<usize>;
    /// [`remove_duplicate_drop_point_solutions`] of the start solutions.
    fn remove_duplicates(&mut self, uv_tol_x: f64, uv_tol_y: f64);
    /// Clears the record.
    fn un_init(&mut self);
    /// The current path type of the record (`pDropCurveFail->m_eCreatePathType`).
    fn path(&self) -> CreateUvTrimCurvePathType;
    /// Sets the record's path type when it is still unknown.
    fn default_path(&mut self, path: CreateUvTrimCurvePathType);
    /// `SM_SET<level>_DROP_CURVE_FAIL(status, path)`: level 1 records the inputs and the
    /// degeneracy checks, level 2 adds the surface closure and poles, levels 3 and 4 add
    /// the solutions and UV curves (level 3 also the growing polygon and knots).
    fn set(
        &mut self,
        state: &FailState<'_>,
        level: u8,
        outcome: DropOutcome,
        path: CreateUvTrimCurvePathType,
        out: &FailOut<'_>,
    );
}

/// [`DropCaller`] over the handles `O`.
struct DropCall<'r, 'f, 'c, O: SolutionObject> {
    record: Option<DropFailRecord<'r, O>>,
    face_test: Option<FaceTest<'f>>,
    context: Option<DropSolveContext<'c, O>>,
    solutions: SolutionArray<O>,
}

impl<O: SolutionObject> DropCaller for DropCall<'_, '_, '_, O> {
    fn solve_start(
        &mut self,
        k: &Kernel,
        this: &Surface,
        domain: &Extent2d,
        point: Point3,
        distance_tolerance: f64,
    ) -> Result<()> {
        // `this`'s handle when the caller gave a record (minimize ignores it)
        let surface = self.record.as_ref().and_then(|r| r.surface);
        if let Some(ctx) = self.context.take() {
            return this.global_point_solve_into_with_context_point_test_off(
                k,
                ctx.handle,
                None,
                ctx.solver,
                domain,
                SolverOperation::Minimize,
                point,
                distance_tolerance,
                None,
                SolutionRequested::All,
                &mut self.solutions,
            );
        }
        self.solutions = if let Some(classify) = self.face_test.take() {
            this.global_point_solve_face_tested(
                k,
                surface,
                domain,
                SolverOperation::Minimize,
                point,
                distance_tolerance,
                None,
                SolutionRequested::All,
                classify,
            )?
        } else {
            // the cache's point testing is off for the whole call (`sChange1`,
            // SmSurfaceDropLib.cpp:4315): GlobalPointSolve keeps every solution
            this.global_point_solve_point_test_off(
                k,
                surface,
                domain,
                SolverOperation::Minimize,
                point,
                distance_tolerance,
                None,
                SolutionRequested::All,
            )?
        };
        Ok(())
    }

    fn len(&self) -> usize {
        self.solutions.len()
    }

    fn start_uv(&self, i: usize) -> Result<Point2> {
        self.solutions
            .get(i)
            .map(|s| Point2::new(s.start.parameters[0], s.start.parameters[1]))
            .ok_or_else(no_such_solution)
    }

    fn set_start_param(&mut self, i: usize, p: usize, value: f64) -> Result<()> {
        let s = self.solutions.get_mut(i).ok_or_else(no_such_solution)?;
        let slot = s.start.parameters.get_mut(p).ok_or_else(|| {
            SolidError::intersect(
                OP,
                IntersectFailure::Defect {
                    why: "a drop solution has no u or v start parameter, though a surface \
                          solution's start holds both",
                },
            )
        })?;
        *slot = value;
        Ok(())
    }

    fn add_copy(&mut self, i: usize) -> Result<usize> {
        let s = self.solutions.get_at(i)?;
        self.solutions.add(&s);
        Ok(self.solutions.len() - 1)
    }

    fn remove_duplicates(&mut self, uv_tol_x: f64, uv_tol_y: f64) {
        remove_duplicate_drop_point_solutions(&mut self.solutions, uv_tol_x, uv_tol_y);
    }

    fn un_init(&mut self) {
        if let Some(r) = self.record.as_mut() {
            r.fail.un_init();
        }
    }

    fn path(&self) -> CreateUvTrimCurvePathType {
        self.record
            .as_ref()
            .map_or(CreateUvTrimCurvePathType::Unknown, |r| {
                r.fail.create_path_type
            })
    }

    fn default_path(&mut self, path: CreateUvTrimCurvePathType) {
        if let Some(r) = self.record.as_mut() {
            if r.fail.create_path_type == CreateUvTrimCurvePathType::Unknown {
                r.fail.create_path_type = path;
            }
        }
    }

    fn set(
        &mut self,
        state: &FailState<'_>,
        level: u8,
        outcome: DropOutcome,
        path: CreateUvTrimCurvePathType,
        out: &FailOut<'_>,
    ) {
        let Some(r) = self.record.as_mut() else {
            return;
        };
        let mut args = DropCurveFailArgs {
            outcome,
            from_call: 1,
            create_path_type: path,
            has_context: true,
            uv_domain: state.uv_domain,
            surface: r.surface,
            curve: r.curve,
            interval: state.interval,
            approx_tol_3d: state.approx_tol_3d,
            max_drop_to_surf_arg: out.rd_max_drop,
            max_approx_dev: out.rd_max_dev,
            uv_curves_arg: None,
            keep_all_drop_curves: state.keep_all,
            degen_curve: state.degen_curve,
            degen_surf_u: state.degen_surf_u,
            degen_surf_v: state.degen_surf_v,
            drop_domain_is_contained: state.contained,
            max_drop_to_surf: out.max_drop,
            ..DropCurveFailArgs::default()
        };
        if level >= 2 {
            args.closed_u = state.closed_u;
            args.closed_v = state.closed_v;
            args.srf_closure = state.closure;
            args.srf_pole_points = state.pole_points;
            args.srf_pole_normals = state.pole_normals;
            args.singularities = state.singularities;
            args.approx_singularities = state.approx_singularities;
        }
        if level >= 3 {
            args.solutions = out.solutions.then_some(&self.solutions);
            args.uv_curves = out.uv_curves;
        }
        if level == 3 {
            args.ctrl_poly = out.ctrl_poly;
            args.knots = out.knots;
        }
        r.fail.set(&args);
    }
}

/// `SmCrvOnSurf(*pBSC, *this, NULL, 0).SurfaceCurveMaxDistanceBetween(ivl, curve,
/// ivl.min, ivl.max, 20, tol, NULL, ..)` (status ignored: `0.0, 0.0` after a failure).
fn uv_curve_gap(
    k: &Kernel,
    surface: &Surface,
    uv_curve: &BSplineCurve,
    curve: &Curve,
    approx_tol_3d: f64,
) -> Result<(f64, f64)> {
    let ivl = uv_curve.natural_interval();
    let crv_on_surf = CrvOnSurf::new(
        k,
        Curve::from(uv_curve.clone()),
        surface.clone_for_evaluation()?,
        None,
        0,
    )?;
    let gap = ignored(crv_on_surf.surface_curve_max_distance_between(
        k,
        &ivl,
        curve,
        ivl.min(),
        ivl.max(),
        20,
        approx_tol_3d,
        None,
    ))?;
    Ok(gap.map_or((0.0, 0.0), |g| (g.max_dist, g.max_dev)))
}

/// Prove a proposed near-pole edit using the exact input curve, including the
/// ends. The control hull must lie in the domain for the gap enclosure to apply.
fn pole_span_gap(
    k: &Kernel,
    surface: &Surface,
    curve: &Curve,
    domain: &Extent2d,
    polygon: [Point2; 4],
    (from, to): (f64, f64),
    tol: f64,
) -> Result<Option<f64>> {
    if !polygon.iter().all(|&p| domain.contains_point(p, 0.0)) {
        return Ok(None);
    }
    gap_bound(k, surface, curve, domain, polygon, from, to, tol)
}

/// Whether a straightened pole `polygon` for the span from `start` to `end` can be emitted
/// as it is: the straightening moves its pole end along the side in UV, so a moved end may
/// only be an end of the curve. A moved start must begin a new curve (`starts_curve`), and a
/// moved end must be the interval's end (`ends_interval`). Elsewhere the next or previous
/// span would meet it off that point and split the drop into pieces that don't span the
/// interval.
fn pole_polygon_fits(
    polygon: &[Point2; 4],
    start: &DropPt,
    end: &DropPt,
    starts_curve: bool,
    ends_interval: bool,
) -> bool {
    (polygon[0] == start.uv_pd[0] || starts_curve) && (polygon[3] == end.uv_pd[0] || ends_interval)
}

/// The proved gap of a straightened pole span whose last knot runs on from its own end to
/// `to`, the curve's end at `curve_end`: its end as emitted, `S(polygon[3])`, within `tol`
/// of `curve_end`, and its polygon re-proved over `(from, to)` (the proof compares the
/// surface image and the curve at the same parameter, so a longer range re-parameterizes
/// the span). `None` where either fails.
#[allow(clippy::too_many_arguments)] // the geometry, the polygon, the range and the end
fn pole_tail_gap(
    k: &Kernel,
    surface: &Surface,
    curve: &Curve,
    domain: &Extent2d,
    polygon: [Point2; 4],
    range: (f64, f64),
    curve_end: Point3,
    tol: f64,
) -> Result<Option<f64>> {
    if surface.evaluate_point(k, polygon[3])?.distance(curve_end) >= tol {
        return Ok(None);
    }
    pole_span_gap(k, surface, curve, domain, polygon, range, tol)
}

/// Not upstream: whether, on an analytic sphere, the surface image of the UV Hermite span
/// [`DropPt::test_span_accuracy`] builds from `start` to `end` is proved farther than
/// `approx_tol_3d` from the 3D Hermite span of the curve's drop at some parameter
/// ([`sphere_span::sphere_span_image`] refuses with [`sphere_span::Refusal::Off`]): the
/// Hermite runs between the surface points of the span's two UV ends with the derivatives
/// of the radial drop there (`curve`'s tangents projected into the surface's tangent planes
/// and scaled by `R / |C - c|`), so a curve that lies off the surface, within the drop's own
/// tests or by an offset, is compared with its drop, not with itself (at a span shrunk to a
/// point the two ends agree and nothing is proved off).
/// `false` on any other surface kind, and where the distance is not proved over the
/// tolerance (certified, or not decided).
///
/// The span test samples three interior points, clamped into the domain, and a span shorter
/// than 1/8000 of the interval passes whatever its samples say. Near a sphere's pole the UV
/// span turns through much of the domain within a short stretch of the curve: a circle 3e-5
/// from a unit sphere's pole had a first span 1/8192 of the circle long whose UV cubic reached
/// u = 1.42 of a `[0, 1]` domain and whose image missed the circle by 5e-4 against a 1e-5
/// tolerance; the trim curve made from it jumped across the seam and its face failed the
/// check. Such a span is subdivided, as the samples would have it subdivided had they seen
/// the miss.
///
/// # Errors
///
/// Those of the curve evaluations.
fn span_proved_off(
    k: &Kernel,
    surface: &Surface,
    curve: &Curve,
    start: &DropPt,
    end: &DropPt,
    approx_tol_3d: f64,
) -> Result<bool> {
    let SurfaceKind::Sphere(sphere) = surface.kind() else {
        return Ok(false);
    };
    let centre = sphere.base().position().origin();
    let radius = sphere.radius();
    let delta_t = end.t - start.t;
    // the drop of the curve at `t`: the surface point at `uv` and the derivative of the
    // radial drop `c + R (C - c) / |C - c|`, the curve's tangent in the surface's tangent
    // plane there times `R / |C - c|`, scaled to the span (a curve off the sphere moves its
    // drop slower or faster than itself; unscaled, every span of an offset circle was
    // proved off down to the shortest)
    let at = |t: f64, uv: Point2| -> Result<Option<(Vec3, Vec3)>> {
        let pd = curve.evaluate(k, t, 1, true, true)?;
        let (Some(&c), Some(&d)) = (pd.first(), pd.get(1)) else {
            return Err(SolidError::intersect(
                OP,
                IntersectFailure::Defect {
                    why: "the curve's evaluation at a parameter of its own span, asked for the                           point and the first derivative, returned fewer than two vectors;                           the evaluator builds both for every parameter of the curve",
                },
            ));
        };
        let dist = (c - centre).length();
        if !(dist.is_finite() && dist > EFF_ZERO) {
            return Ok(None);
        }
        let p = surface.evaluate_point(k, uv)?;
        let n = surface.evaluate_normal(k, uv, Side::Left, Side::Left)?;
        Ok(Some((p, d.project_to_plane(n) * (radius / dist * delta_t))))
    };
    // a curve point at the centre has no drop: nothing is proved
    let (Some((p0, d0)), Some((p1, d1))) = (at(start.t, start.uv_pd[0])?, at(end.t, end.uv_pd[0])?)
    else {
        return Ok(false);
    };
    let lift = |p: Point2| Vec3::new(p.x, p.y, 0.0);
    let uv = [
        lift(start.uv_pd[0]),
        lift(start.uv_pd[1]) * delta_t,
        lift(end.uv_pd[0]),
        lift(end.uv_pd[1]) * delta_t,
    ];
    Ok(matches!(
        sphere_span::sphere_span_image_kept(k, surface, uv, [p0, d0, p1, d1], approx_tol_3d),
        sphere_span::SpanImage::NotCertified(sphere_span::Refusal::Off)
    ))
}

impl Surface {
    /// `SmSurface::DropCurve(context, uv_domain, curve, interval, approx_tol_3d,
    /// rdMaxDropToSurf, rdMaxApproxDev, rUVCurves, bKeepAllDropCurves,
    /// pOptDropCurveFail, bCreatingUVTrimCurve)`, the virtual call dispatched on this
    /// surface's kind: `SmPlane` overrides it ([`crate::surface::plane::Plane::drop_curve`],
    /// run with this surface's [`Surface::owner`]; it ignores `record`, passing `NULL` on
    /// to the general body), every other kind runs the base body
    /// ([`Surface::drop_curve_base`]; `creating_uv_trim_curve` is unused there, as
    /// upstream). The declaration's defaults are `keep_all_drop_curves = true`,
    /// `record = None` and `creating_uv_trim_curve = true`.
    ///
    /// The UV curves are returned as [`Curve`]s: a plane's drop can give an `SmLine`
    /// (upstream keeps the `SmLine` behind the `SmBSplineCurve*`), the base body's are
    /// B-splines.
    ///
    /// # Errors
    ///
    /// Those of [`crate::surface::plane::Plane::drop_curve`] and
    /// [`Surface::drop_curve_base`].
    pub fn drop_curve<O: SolutionObject>(
        &self,
        k: &Kernel,
        uv_domain: &Extent2d,
        curve: &Curve,
        interval: &Extent1d,
        approx_tol_3d: f64,
        keep_all_drop_curves: bool,
        record: Option<DropFailRecord<'_, O>>,
        creating_uv_trim_curve: bool,
    ) -> Result<PlaneDropCurve> {
        if let SurfaceKind::Plane(p) = self.kind() {
            return p.drop_curve_owned_by(
                k,
                uv_domain,
                curve,
                interval,
                approx_tol_3d,
                keep_all_drop_curves,
                creating_uv_trim_curve,
                self,
            );
        }
        let d = self.drop_curve_base::<O>(
            k,
            uv_domain,
            curve,
            interval,
            approx_tol_3d,
            keep_all_drop_curves,
            record,
        )?;
        Ok(PlaneDropCurve {
            max_drop_to_surf: d.max_drop_to_surf,
            max_approx_dev: d.max_approx_dev,
            uv_curves: d.uv_curves.into_iter().map(Curve::from).collect(),
        })
    }

    /// Drops `curve` over `interval` onto this surface within `uv_domain`
    /// (`SmSurface::DropCurve`, the base body): UV B-spline curves with about the
    /// curve's parameterisation, one per start point the curve start drops to (two for
    /// a curve along a seam), and the largest drop distance and normal-line deviation
    /// seen. Curves that wander off the surface give no curve; with
    /// `keep_all_drop_curves` false and more than one curve, only those within
    /// `approx_tol_3d` are kept. `record` receives the failure (or success) data.
    ///
    /// # Errors
    ///
    /// `SM_ERR` for a degenerate surface domain, a domain outside the natural domain
    /// or a start point that drops nowhere; those of the checked callees (see the
    /// module notes); [`SolidError::NotConverged`] past [`MAX_SPAN_DEPTH`];
    /// [`SolidError::Unported`] (the offset surface, a face-owned surface).
    pub fn drop_curve_base<O: SolutionObject>(
        &self,
        k: &Kernel,
        uv_domain: &Extent2d,
        curve: &Curve,
        interval: &Extent1d,
        approx_tol_3d: f64,
        keep_all_drop_curves: bool,
        record: Option<DropFailRecord<'_, O>>,
    ) -> Result<DropCurveOut> {
        self.drop_curve_base_in(
            k,
            uv_domain,
            curve,
            interval,
            approx_tol_3d,
            keep_all_drop_curves,
            record,
            None,
            None,
            false,
        )
    }

    /// [`Surface::drop_curve_base`] whose start point drop's trim test is `classify`.
    ///
    /// # Errors
    ///
    /// As [`Surface::drop_curve_base`], and those of `classify`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn drop_curve_base_face_tested<O: SolutionObject>(
        &self,
        k: &Kernel,
        uv_domain: &Extent2d,
        curve: &Curve,
        interval: &Extent1d,
        approx_tol_3d: f64,
        keep_all_drop_curves: bool,
        record: Option<DropFailRecord<'_, O>>,
        classify: FaceTest<'_>,
    ) -> Result<DropCurveOut> {
        self.drop_curve_base_in(
            k,
            uv_domain,
            curve,
            interval,
            approx_tol_3d,
            keep_all_drop_curves,
            record,
            Some(classify),
            None,
            false,
        )
    }

    /// [`Surface::drop_curve_base`] under the caller's face context: the start point
    /// drop's cache lookup (`smsurf_GetSurfaceCache` of a face-owned surface) is built
    /// by `context`, so the face's trim boundary test is available.
    ///
    /// # Errors
    ///
    /// As [`Surface::drop_curve_base`], and those of the context.
    #[allow(clippy::too_many_arguments)]
    pub fn drop_curve_base_with_context<O: SolutionObject>(
        &self,
        k: &Kernel,
        uv_domain: &Extent2d,
        curve: &Curve,
        interval: &Extent1d,
        approx_tol_3d: f64,
        keep_all_drop_curves: bool,
        record: Option<DropFailRecord<'_, O>>,
        context: DropSolveContext<'_, O>,
    ) -> Result<DropCurveOut> {
        self.drop_curve_base_in(
            k,
            uv_domain,
            curve,
            interval,
            approx_tol_3d,
            keep_all_drop_curves,
            record,
            None,
            Some(context),
            false,
        )
    }

    /// Multi-piece drop for [`Surface::drop_and_trim_curve`] (`SurfaceDropCurve::interior_curves_in`):
    /// when a closed face's seam is interior to `uv_domain`, splits the traced curve at each
    /// seam crossing and continues on the opposite seam side. Single-piece callers of
    /// [`Surface::drop_curve`] / [`Surface::drop_curve_base`] keep `split_at_seams = false`
    /// because they assume every returned UV curve spans the whole `interval`.
    ///
    /// # Errors
    ///
    /// As [`Surface::drop_curve`], and those of `context`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn drop_curve_splitting_seams<O: SolutionObject>(
        &self,
        k: &Kernel,
        uv_domain: &Extent2d,
        curve: &Curve,
        interval: &Extent1d,
        approx_tol_3d: f64,
        keep_all_drop_curves: bool,
        context: Option<DropSolveContext<'_, O>>,
    ) -> Result<PlaneDropCurve> {
        if let SurfaceKind::Plane(p) = self.kind() {
            return match context {
                Some(ctx) => p.drop_curve_owned_by_with_context(
                    k,
                    uv_domain,
                    curve,
                    interval,
                    approx_tol_3d,
                    keep_all_drop_curves,
                    false,
                    self,
                    Some(ctx),
                ),
                None => p.drop_curve_owned_by_face_tested(
                    k,
                    uv_domain,
                    curve,
                    interval,
                    approx_tol_3d,
                    keep_all_drop_curves,
                    false,
                    self,
                    None,
                ),
            };
        }
        let d = self.drop_curve_base_in::<O>(
            k,
            uv_domain,
            curve,
            interval,
            approx_tol_3d,
            keep_all_drop_curves,
            None,
            None,
            context,
            true,
        )?;
        Ok(PlaneDropCurve {
            max_drop_to_surf: d.max_drop_to_surf,
            max_approx_dev: d.max_approx_dev,
            uv_curves: d.uv_curves.into_iter().map(Curve::from).collect(),
        })
    }

    /// [`Surface::drop_curve`] under the caller's face context (see
    /// [`Surface::drop_curve_base_with_context`]); the plane override runs with the
    /// same context for its general fallback.
    ///
    /// # Errors
    ///
    /// As [`Surface::drop_curve`], and those of the context.
    #[allow(clippy::too_many_arguments)]
    pub fn drop_curve_with_context<O: SolutionObject>(
        &self,
        k: &Kernel,
        uv_domain: &Extent2d,
        curve: &Curve,
        interval: &Extent1d,
        approx_tol_3d: f64,
        keep_all_drop_curves: bool,
        record: Option<DropFailRecord<'_, O>>,
        creating_uv_trim_curve: bool,
        context: DropSolveContext<'_, O>,
    ) -> Result<PlaneDropCurve> {
        if let SurfaceKind::Plane(p) = self.kind() {
            return p.drop_curve_owned_by_with_context(
                k,
                uv_domain,
                curve,
                interval,
                approx_tol_3d,
                keep_all_drop_curves,
                creating_uv_trim_curve,
                self,
                Some(context),
            );
        }
        let d = self.drop_curve_base_with_context::<O>(
            k,
            uv_domain,
            curve,
            interval,
            approx_tol_3d,
            keep_all_drop_curves,
            record,
            context,
        )?;
        Ok(PlaneDropCurve {
            max_drop_to_surf: d.max_drop_to_surf,
            max_approx_dev: d.max_approx_dev,
            uv_curves: d.uv_curves.into_iter().map(Curve::from).collect(),
        })
    }

    /// [`Surface::drop_curve`] of a face's surface by a caller that holds the face: the
    /// start point drop's trim boundary test (`pFace->PointClassify` in
    /// `GlobalPointSolve`'s fast drop) is `classify`, as in
    /// [`Surface::global_point_solve_face_tested`].
    ///
    /// # Errors
    ///
    /// As [`Surface::drop_curve`], and those of `classify`.
    #[allow(clippy::too_many_arguments)]
    pub fn drop_curve_face_tested<O: SolutionObject>(
        &self,
        k: &Kernel,
        uv_domain: &Extent2d,
        curve: &Curve,
        interval: &Extent1d,
        approx_tol_3d: f64,
        keep_all_drop_curves: bool,
        record: Option<DropFailRecord<'_, O>>,
        creating_uv_trim_curve: bool,
        classify: FaceTest<'_>,
    ) -> Result<PlaneDropCurve> {
        if let SurfaceKind::Plane(p) = self.kind() {
            return p.drop_curve_owned_by_face_tested(
                k,
                uv_domain,
                curve,
                interval,
                approx_tol_3d,
                keep_all_drop_curves,
                creating_uv_trim_curve,
                self,
                classify,
            );
        }
        let d = self.drop_curve_base_in::<O>(
            k,
            uv_domain,
            curve,
            interval,
            approx_tol_3d,
            keep_all_drop_curves,
            record,
            Some(classify),
            None,
            false,
        )?;
        Ok(PlaneDropCurve {
            max_drop_to_surf: d.max_drop_to_surf,
            max_approx_dev: d.max_approx_dev,
            uv_curves: d.uv_curves.into_iter().map(Curve::from).collect(),
        })
    }

    /// [`Surface::drop_curve_base`] whose start point drop's trim test is `face_test`
    /// (`None`: the surface's own, as [`Surface::global_point_solve`]).
    #[allow(clippy::too_many_arguments)]
    fn drop_curve_base_in<O: SolutionObject>(
        &self,
        k: &Kernel,
        uv_domain: &Extent2d,
        curve: &Curve,
        interval: &Extent1d,
        approx_tol_3d: f64,
        keep_all_drop_curves: bool,
        record: Option<DropFailRecord<'_, O>>,
        face_test: Option<FaceTest<'_>>,
        context: Option<DropSolveContext<'_, O>>,
        split_at_seams: bool,
    ) -> Result<DropCurveOut> {
        self.drop_curve_base_of(
            k,
            uv_domain,
            curve,
            interval,
            approx_tol_3d,
            keep_all_drop_curves,
            &mut DropCall {
                record,
                face_test,
                context,
                solutions: SolutionArray::new(),
            },
            split_at_seams,
        )
    }

    /// The trace of [`Surface::drop_curve_base_in`], for any caller.
    #[allow(clippy::too_many_arguments)]
    fn drop_curve_base_of(
        &self,
        k: &Kernel,
        uv_domain: &Extent2d,
        curve: &Curve,
        interval: &Extent1d,
        approx_tol_3d: f64,
        keep_all_drop_curves: bool,
        call: &mut dyn DropCaller,
        split_at_seams: bool,
    ) -> Result<DropCurveOut> {
        // `SmApproxTol3d sApproxTol3d`: the constructor maps SM_USE_DEFAULT to zone/2
        // and stores fabs (SmTol.cpp:109, SmTol.h:167-168), so upstream runs with |tol|.
        let approx_tol_3d = approx_tol3d(k, approx_tol_3d);

        // init output
        let mut out = DropCurveOut {
            max_drop_to_surf: 0.0,
            max_approx_dev: 0.0,
            uv_curves: Vec::new(),
        };
        call.un_init();

        // locals
        let s_interval = *interval;
        let curve_scaled_zero = scaled_zero_of_curve(k, curve)?;
        let degen_curve = curve.is_degenerate(k, curve_scaled_zero, Some(interval))?;
        let mut start = DropPt::new(s_interval.min(), Some(degen_curve));
        let mut end = DropPt::new(s_interval.max(), Some(degen_curve));
        let mut max_drop_to_surf = 0.0;
        let mut max_approx_dev = 0.0;

        // watch out for degenerate UVDomains
        let s_uv_domain = if uv_domain.x_length() >= EFF_ZERO && uv_domain.y_length() >= EFF_ZERO {
            *uv_domain
        } else {
            self.natural_uv_domain_with_nurb(k)?
        };
        let degen_surf_u = s_uv_domain.x_length() < EFF_ZERO;
        // Not upstream (WR-100): upstream tests `XLength` again here.
        let degen_surf_v = s_uv_domain.y_length() < EFF_ZERO;
        let contained =
            s_uv_domain.is_contained_by(&self.natural_uv_domain_with_nurb(k)?, EFF_ZERO);

        let mut fs = FailState {
            uv_domain: *uv_domain,
            interval: *interval,
            approx_tol_3d,
            keep_all: sm_bool(keep_all_drop_curves),
            degen_curve: sm_bool(degen_curve),
            degen_surf_u: sm_bool(degen_surf_u),
            degen_surf_v: sm_bool(degen_surf_v),
            contained: sm_bool(contained),
            closed_u: UNSURE,
            closed_v: UNSURE,
            closure: SurfParamType::Unknown,
            pole_points: None,
            pole_normals: None,
            singularities: 0,
            approx_singularities: 0,
        };
        let early = FailOut {
            rd_max_drop: 0.0,
            rd_max_dev: 0.0,
            max_drop: 0.0,
            solutions: false,
            ctrl_poly: None,
            knots: None,
            uv_curves: None,
        };

        // no work - degen surf domain
        if degen_surf_u || degen_surf_v {
            call.set(
                &fs,
                1,
                DropOutcome::Stopped(DropStop::DegenerateSurface),
                CreateUvTrimCurvePathType::DegenSurfaceFail,
                &early,
            );
            return Err(SolidError::intersect(
                OP,
                IntersectFailure::DegenerateDomain,
            ));
        }

        // check state - given UVDomain must fit within the Surface's Natural UVDomain
        if !contained {
            call.set(
                &fs,
                1,
                DropOutcome::Stopped(DropStop::OutsideDomain),
                CreateUvTrimCurvePathType::DropDomainUncontainedFail,
                &early,
            );
            // the caller's domain (rule 9)
            return Err(SolidError::intersect(
                OP,
                IntersectFailure::DomainOutsideSurface,
            ));
        }

        // UV Tolerances - proportional to surface 3d/UV mapping size
        let srf_nat_domain = self.natural_uv_domain_with_nurb(k)?;
        let (uv_tol_x, uv_tol_y) = seam_uv_tols(k, self, &srf_nat_domain, approx_tol_3d)?;

        // temporarily enable slight out-of-bounds convergence (on an evaluation copy)
        let oob = with_out_of_bounds_enabled(self)?;
        let this = oob.as_ref().unwrap_or(self);
        // not upstream: a B-spline surface's net bounds the boundary fix-up's moves
        // (`boundary_moves`); its budget is set before each use
        let mut move_bound = MoveBound::of(k, this, approx_tol_3d);
        // A net cannot bound a move on a surface evaluated from its definition.
        // Keep its traced Hermite jets instead of flattening a merely nearby,
        // oblique boundary crossing into a tiny-radius UV bend (#17016).
        let preserve_uv = this.procedural_definition().is_some()
            || matches!(this.kind(), SurfaceKind::OffsetSurface(o)
                if o.base_surface().procedural_definition().is_some());

        // surface singularities and their pole points
        let sings = this.get_singularities(k, true, true)?;
        let singularities = sings.singular;
        let pole_points: [Point3; 4] = sings.pole_points.unwrap_or([Point3::UNDEF; 4]);
        let pole_normals: [Vec3; 4] = sings.pole_normals.unwrap_or([Vec3::UNDEF; 4]);

        // to reduce tolerances - define an offset surface
        let mut offset = DropOffset::new(1.0, singularities);
        // not upstream: the surface's C0 knot lines, which the spans below end on
        offset.set_knot_lines(KnotLines::of(this, &s_uv_domain)?);

        // Characterize Surface seams and singularities
        let mut singular_direction = SurfParamType::Neither;
        let closed_u = ignored(this.is_closed(
            k,
            &srf_nat_domain,
            SurfParamType::U,
            Some(approx_tol_3d),
            false,
        ))?
        .is_some_and(|r| r.0);
        let closed_v = ignored(this.is_closed(
            k,
            &srf_nat_domain,
            SurfParamType::V,
            Some(approx_tol_3d),
            false,
        ))?
        .is_some_and(|r| r.0);
        let srf_closure = if closed_u && closed_v {
            SurfParamType::Both
        } else if closed_u {
            SurfParamType::U
        } else if closed_v {
            SurfParamType::V
        } else {
            SurfParamType::Neither
        };
        // Only wrap across seams where the surface itself is geometrically closed
        // (`opt_tol = None`, within `scaled_zero`), not merely within a coarse caller
        // `approx_tol_3d` (e.g. `SmApiDropCurveToSrf`'s `10.0`, which can exceed the whole
        // extent of a small open patch).
        let seam_closed_u = split_at_seams
            && closed_u
            && ignored(this.is_closed(k, &srf_nat_domain, SurfParamType::U, None, false))?
                .is_some_and(|r| r.0);
        let seam_closed_v = split_at_seams
            && closed_v
            && ignored(this.is_closed(k, &srf_nat_domain, SurfParamType::V, None, false))?
                .is_some_and(|r| r.0);
        let seam_wrap = SeamWrap::new(seam_closed_u, seam_closed_v, &s_uv_domain, &srf_nat_domain);
        fs.closed_u = sm_bool(closed_u);
        fs.closed_v = sm_bool(closed_v);
        fs.closure = srf_closure;
        fs.pole_points = Some(&pole_points);
        fs.pole_normals = Some(&pole_normals);
        fs.singularities = u64::from(singularities);
        fs.approx_singularities = u64::from(sings.approx_singular);

        // WR-680: a curve lying on a cylinder (a plane section) gets its exact rational
        // UV curve in its own parameter instead of the traced fit; one that does not
        // check out is traced below as upstream.
        if let Some(uv_curve) =
            super::cylinder_section::exact_uv_curve(k, this, &s_uv_domain, curve, &s_interval)?
        {
            let (drop_to_surf, approx_dev) =
                uv_curve_gap(k, this, &uv_curve, curve, approx_tol_3d)?;
            out.max_drop_to_surf = drop_to_surf;
            out.max_approx_dev = approx_dev;
            out.uv_curves.push(uv_curve);
            let path = call.path();
            call.set(
                &fs,
                4,
                DropOutcome::Dropped,
                path,
                &FailOut {
                    rd_max_drop: out.max_drop_to_surf,
                    rd_max_dev: out.max_approx_dev,
                    max_drop: out.max_drop_to_surf,
                    solutions: false,
                    ctrl_poly: None,
                    knots: None,
                    uv_curves: Some(&out.uv_curves),
                },
            );
            call.default_path(CreateUvTrimCurvePathType::DropCurveOkay);
            return Ok(out);
        }

        // set sStart's Curve Start Point, 1stDeriv, and 2nd Deriv
        let pd = curve.evaluate(k, start.t, 2, true, true)?;
        for (dst, src) in start.crv_pd.iter_mut().zip(pd.iter()) {
            *dst = *src;
        }

        // Drop curve StartPoint to surface (SM_SO_MINIMIZE, all solutions; the cache's
        // point testing is off for the whole call, `sChange1`, SmSurfaceDropLib.cpp:4315:
        // the face's cache comes from the context, its trims are not tested)
        call.solve_start(
            k,
            this,
            &s_uv_domain,
            start.crv_pd[0],
            max2(approx_tol_3d / 100.0, EFF_ZERO),
        )?;

        // there should always be at least one solution (none found: rule 7)
        if call.len() == 0 {
            return Err(SolidError::intersect(OP, IntersectFailure::NoFoot));
        }

        // Classify the 1st start DropSolution point (status ignored upstream)
        start.uv_pd[0] = call.start_uv(0)?;
        ignore_status(start.set_properties(
            k,
            this,
            &mut offset,
            singularities,
            approx_tol_3d,
            &s_uv_domain,
            true,
        ))?;

        // the first drop point is not over the surface
        if start.good_drop == Some(false) {
            call.set(
                &fs,
                2,
                DropOutcome::Stopped(DropStop::OutsideDomain),
                CreateUvTrimCurvePathType::FirstDropUncontainedFail,
                &early,
            );
            return Ok(out);
        }

        // remove duplicate solutions
        call.remove_duplicates(uv_tol_x, uv_tol_y);

        // load 1st solution into sStart
        start.uv_pd[0] = call.start_uv(0)?;

        // Characterize DropPoint loc: bOnPole (not upstream, #32208: only a start within
        // the larger of the drop's and the zone tolerance of a pole, `start_at_a_pole`; a
        // drop tighter than the zone tolerance still takes a start the zone tolerance
        // from an apex vertex for the apex)
        let on_pole = singularities != SS_NONE && {
            let s = this.is_singularity_with_poles(
                k,
                start.uv_pd[0],
                u64::from(singularities),
                Some(&pole_points),
                approx_tol_3d,
                false,
            )?;
            singular_direction = s.direction;
            s.singular
                && (s.direction == SurfParamType::Neither
                    || start_at_a_pole(
                        k,
                        this,
                        start.uv_pd[0],
                        singularities,
                        &pole_points,
                        max2(approx_tol_3d, ZONE_TOL_3D),
                    )?)
        };

        // For DropToPolePts, finish setting sSolutions[ii].m_vStart UV values
        if on_pole {
            if degen_curve {
                // Drop DegenCurve to Pole: the UV line along the singular boundary
                let uv_min = srf_nat_domain.min();
                let uv_mid = srf_nat_domain.mid();
                let uv_max = srf_nat_domain.max();
                let (uv_start, uv_end) = if singular_direction == SurfParamType::U
                    || singular_direction == SurfParamType::Both
                {
                    if start.uv_pd[0].y < uv_mid.y {
                        (
                            Point3::new(uv_min.x, uv_min.y, 0.0),
                            Point3::new(uv_max.x, uv_min.y, 0.0),
                        )
                    } else {
                        (
                            Point3::new(uv_max.x, uv_max.y, 0.0),
                            Point3::new(uv_min.x, uv_max.y, 0.0),
                        )
                    }
                } else if start.uv_pd[0].x > uv_mid.x {
                    (
                        Point3::new(uv_max.x, uv_min.y, 0.0),
                        Point3::new(uv_max.x, uv_max.y, 0.0),
                    )
                } else {
                    (
                        Point3::new(uv_min.x, uv_max.y, 0.0),
                        Point3::new(uv_min.x, uv_min.y, 0.0),
                    )
                };

                // (upstream ignores this status and dereferences the curve)
                let mut uv_trim_curve = BSplineCurve::create_line_segment(2, uv_start, uv_end)?;
                ignore_status(uv_trim_curve.edit_parameterization(interval))?;

                // set output (no record: upstream returns before the success record)
                out.uv_curves.push(uv_trim_curve);
                out.max_drop_to_surf = start.drop_to_surf;
                out.max_approx_dev = start.approx_dev;
                return Ok(out);
            }

            // Drop NonDegen Curve to Pole
            for ii in 0..call.len() {
                start.uv_pd[0] = call.start_uv(ii)?;

                // find degenParam value at a singularity that matches the dropCurve UV
                // direction
                let found = match this.find_degen_param_for_direction(
                    k,
                    start.uv_pd[0],
                    start.crv_pd[1],
                    true,
                    singular_direction,
                    0.0001,
                ) {
                    Ok(d) => {
                        start.uv_pd[0] = d.uv;
                        d.converged
                    }
                    Err(e) if e.is_unported_or_cancelled() => return Err(e),
                    Err(_) => false,
                };

                if found {
                    if singular_direction == SurfParamType::U {
                        call.set_start_param(ii, 0, start.uv_pd[0].x)?;
                    }
                    if singular_direction == SurfParamType::V {
                        call.set_start_param(ii, 1, start.uv_pd[0].y)?;
                    }
                } else {
                    call.set(
                        &fs,
                        4,
                        DropOutcome::Stopped(DropStop::NoDegenerateParameter),
                        CreateUvTrimCurvePathType::BadFindDegenParamWarning,
                        &FailOut {
                            solutions: true,
                            uv_curves: Some(&out.uv_curves),
                            ..early
                        },
                    );
                }
            }

            // remove duplicate solutions
            call.remove_duplicates(uv_tol_x, uv_tol_y);

            // load 1st solution into sStart
            start.uv_pd[0] = call.start_uv(0)?;
        }

        // Characterize DropPoint loc: eOnSeam
        let (mut u_type, mut v_type) =
            srf_nat_domain.classify_point(start.uv_pd[0], uv_tol_x, Some(uv_tol_y));
        let on_end = |t: ExtentPointType| t == ExtentPointType::Start || t == ExtentPointType::End;
        let on_seam = if on_end(u_type) && closed_u && on_end(v_type) && closed_v {
            SurfParamType::Both
        } else if on_end(u_type) && closed_u {
            SurfParamType::U
        } else if on_end(v_type) && closed_v {
            SurfParamType::V
        } else {
            SurfParamType::Neither
        };

        // For DropToSeamPts, copy the solution across the seam when the curve runs
        // along it
        if on_seam != SurfParamType::Neither {
            let n_orig_sols = call.len();
            for ii in 0..n_orig_sols {
                start.uv_pd[0] = call.start_uv(ii)?;
                (u_type, v_type) =
                    s_uv_domain.classify_point(start.uv_pd[0], uv_tol_x, Some(uv_tol_y));
                let mut poc_u = if on_seam == SurfParamType::U || on_seam == SurfParamType::Both {
                    start.is_moving_along_boundary(
                        k,
                        this,
                        &srf_nat_domain,
                        uv_tol_x,
                        uv_tol_y,
                        5.0,
                        SurfParamType::U,
                    )?
                } else {
                    PointContainment::Unknown
                };
                let mut poc_v = if on_seam == SurfParamType::V || on_seam == SurfParamType::Both {
                    start.is_moving_along_boundary(
                        k,
                        this,
                        &srf_nat_domain,
                        uv_tol_x,
                        uv_tol_y,
                        5.0,
                        SurfParamType::V,
                    )?
                } else {
                    PointContainment::Unknown
                };

                // leaving across the seam: start on the other side
                if poc_u == PointContainment::Outside {
                    let u = if u_type == ExtentPointType::Start {
                        srf_nat_domain.max().x
                    } else {
                        srf_nat_domain.min().x
                    };
                    call.set_start_param(ii, 0, u)?;
                }
                if poc_v == PointContainment::Outside {
                    let v = if v_type == ExtentPointType::Start {
                        srf_nat_domain.max().y
                    } else {
                        srf_nat_domain.min().y
                    };
                    call.set_start_param(ii, 1, v)?;
                }

                // unclassified: treat as moving along the seam
                if poc_u == PointContainment::Unknown
                    && (on_seam == SurfParamType::U || on_seam == SurfParamType::Both)
                {
                    poc_u = PointContainment::OnBoundary;
                }
                if poc_v == PointContainment::Unknown
                    && (on_seam == SurfParamType::V || on_seam == SurfParamType::Both)
                {
                    poc_v = PointContainment::OnBoundary;
                }

                // moving along the seam: one start on each side
                if poc_u == PointContainment::OnBoundary {
                    let jj = call.add_copy(ii)?;
                    call.set_start_param(ii, 0, srf_nat_domain.min().x)?;
                    call.set_start_param(jj, 0, srf_nat_domain.max().x)?;
                }
                if poc_v == PointContainment::OnBoundary {
                    let jj = call.add_copy(ii)?;
                    call.set_start_param(ii, 1, srf_nat_domain.min().y)?;
                    call.set_start_param(jj, 1, srf_nat_domain.max().y)?;
                }
            }

            // remove duplicate solutions
            call.remove_duplicates(uv_tol_x, uv_tol_y);
            start.uv_pd[0] = call.start_uv(0)?;
        }

        // Not upstream (#26782): a start on an end of a direction the surface is not closed
        // in, where the opposite end meets it in 3D (a round whose radius law has its corner
        // on the seam of the rim it follows: its ends meet along the rim, not across the
        // round), is on both ends, and the solve hands back either. The trace runs into the
        // domain from one of them only: where the curve leaves the domain across this end,
        // it starts on the opposite one, as a start on a closed seam does above. The other
        // way the trace's first span ran from one end to the other, a polygon the boundary
        // fix-up refuses, and the drop at a larger tolerance kept a trim that jumps across
        // the domain.
        if on_seam == SurfParamType::Neither {
            for ii in 0..call.len() {
                start.uv_pd[0] = call.start_uv(ii)?;
                if let Some((axis, other)) = meeting_end_entered(
                    k,
                    this,
                    &start,
                    &srf_nat_domain,
                    &s_uv_domain,
                    (closed_u, closed_v),
                    (uv_tol_x, uv_tol_y),
                    max2(approx_tol_3d / 100.0, EFF_ZERO),
                )? {
                    call.set_start_param(ii, axis, other)?;
                }
            }
            // a start moved onto another start (both ends of a surface closed over part of
            // the drop domain were solutions) would trace the same UV curve twice
            call.remove_duplicates(uv_tol_x, uv_tol_y);
            start.uv_pd[0] = call.start_uv(0)?;
        }

        // Trace a UVTrimCurve for every start drop point
        let num_drop_points = call.len();
        let mut curve_cache = None;
        for ii in 0..num_drop_points {
            // a trace from this start point that is abandoned must not leave its drop
            // distances or partial seam pieces in the reported outputs
            let max_drop_to_surf_before_trace = max_drop_to_surf;
            let max_approx_dev_before_trace = max_approx_dev;
            let uv_curves_before_trace = out.uv_curves.len();

            // set Start
            start.t = s_interval.min();
            start.uv_pd[0] = call.start_uv(ii)?;

            // skip start points outside the drop domain
            let uv_tol = EFF_ZERO_PARAM
                * (1.0
                    + min2(
                        s_uv_domain.u_interval().length(),
                        s_uv_domain.v_interval().length(),
                    ));
            if !s_uv_domain.contains_point(start.uv_pd[0], uv_tol) {
                continue;
            }

            // try the iso curve shortcut. Not upstream: a curve it cannot judge is no iso curve
            // (one that starts along the surface's normal has no direction in the surface to
            // compare, "zero-length vector"), and the trace below drops it like any other.
            let iso = match this.drop_iso_curve(
                k,
                &s_uv_domain,
                curve,
                &s_interval,
                start.uv_pd[0],
                approx_tol_3d,
            ) {
                Ok(iso) => iso,
                Err(e) if e.is_unported_or_cancelled() => return Err(e),
                Err(_) => IsoDrop::none(),
            };
            start.drop_to_surf = iso.max_drop_to_surf;
            start.approx_dev = iso.max_approx_dev;
            if iso.successful {
                if let Some(c) = iso.iso_uv_curve {
                    out.uv_curves.push(c);
                }
                if max_drop_to_surf < start.drop_to_surf {
                    max_drop_to_surf = start.drop_to_surf;
                }
                if max_approx_dev < start.approx_dev {
                    max_approx_dev = start.approx_dev;
                }
                continue;
            }

            // the UV curve being built
            let mut ctrl_poly: Vec<Point3> = Vec::new();
            let mut knots: Vec<f64> = Vec::new();
            // (not upstream: a first span left out as a clamped sliver, which the next
            // span added stretches back over or, where the stretched span is not proved
            // within the tolerance, adds back first; and the last span added, which a last span left out
            // stretches; see `clamped_sliver`)
            let mut lead: Option<(DropPt, DropPt)> = None;
            let mut last_span: Option<Span> = None;
            // not upstream: the last curve cache span the walk ran through to fold a curve
            // knot beside a knot line of the surface (`knot_beside_line`)
            let mut folded_through: Option<usize> = None;
            let mut have_start_uv_tan = false;
            let mut fix_bc_change = false;
            let seam_t_zero =
                EFF_ZERO_PARAM * (1.0 + s_interval.min().abs() + s_interval.max().abs());

            // the curve cache (made once; the build's error stays the cause, rule 6)
            let cache = match &mut curve_cache {
                Some(c) => &*c,
                slot => &*slot.insert(match make_curve_cache::<()>(k, curve, None) {
                    Ok(c) => c,
                    Err(e) if e.is_unported_or_cancelled() => return Err(e),
                    Err(e) => {
                        return Err(Failure::new(OP, IntersectFailure::CurveCacheNotBuilt)
                            .caused_by(e)
                            .into_error())
                    }
                }),
            };
            let span_count = cache.span_count();
            // spans added shorter than the floor of the accuracy test (`MAX_SHORT_SPANS`)
            let mut short_spans = 0usize;

            // drop every curve cache span
            for jj in 0..span_count {
                // (not upstream: a span the walk already ran through, folding the knot
                // before it)
                if folded_through.is_some_and(|f| jj <= f) {
                    continue;
                }
                let mut ivl = *cache.span(jj)?.interval();

                // skip spans before the start
                if ivl.max() <= start.t {
                    continue;
                }

                // start the span at the start (bNULLIvl stays FALSE: `&=`)
                let null_ivl = false;
                if ivl.min() > start.t {
                    ignore_status(ivl.set_min_max(start.t, ivl.max()))?;
                }

                // skip spans outside the interval
                if null_ivl || s_interval.are_disjoint(&ivl, 0.0) {
                    continue;
                }

                // trim spans to the interval
                if !ivl.is_contained_by(&s_interval, EFF_ZERO) {
                    let Ok(tmp_ivl) = ivl.intersect(&s_interval) else {
                        continue;
                    };

                    // skip tiny pieces
                    if curve.approximate_length(k, &tmp_ivl, 5, false)?.0 < approx_tol_3d {
                        continue;
                    }
                    ivl = tmp_ivl;
                }

                // span ends
                start.t = ivl.min();
                let mut span_max_t = ivl.max();
                let mut last_jj = jj;
                let mut abort_trace = false;
                let mut seam_crossings = 0usize;

                while start.t < span_max_t - EFF_ZERO {
                    end.t = span_max_t;

                    // span start curve point and derivatives
                    let pd = curve.evaluate(k, start.t, 2, true, true)?;
                    for (dst, src) in start.crv_pd.iter_mut().zip(pd.iter()) {
                        *dst = *src;
                    }

                    // drop the span start (status ignored upstream)
                    if !have_start_uv_tan {
                        ignore_status(start.set_properties(
                            k,
                            this,
                            &mut offset,
                            singularities,
                            approx_tol_3d,
                            &s_uv_domain,
                            true,
                        ))?;
                        if start.drop_to_surf.abs() > max_drop_to_surf {
                            max_drop_to_surf = start.drop_to_surf.abs();
                        }
                        if start.approx_dev > max_approx_dev {
                            max_approx_dev = start.approx_dev;
                        }
                    }
                    if have_start_uv_tan {
                        // not upstream: the start kept the UV tangent the span before arrived
                        // with, made from the curve's derivative behind this knot. Where the
                        // curve's first derivative jumps here, the span from here runs with
                        // the derivative ahead: a copy of the start is dropped again with it,
                        // and its UV tangent taken. Only the tangent: the rest of the start
                        // (its point, its boundary state) is the walk's. A copy that does not
                        // drop has no tangent to give, and the start keeps the one it has. So
                        // does a start on a side of the domain: there the fix-up of the flushed
                        // polygon moves the control points beside the knot onto the side, so
                        // the tangent is not the one the trim keeps, and a long span that the
                        // right tangent lets pass would be moved by it, past the tolerance
                        let behind = curve.evaluate(k, start.t, 1, false, true)?;
                        if let (Some(&behind), Some(&ahead)) = (behind.get(1), pd.get(1)) {
                            if derivative_jumps(behind, ahead) {
                                let mut again = start;
                                match again.set_properties(
                                    k,
                                    this,
                                    &mut offset,
                                    singularities,
                                    approx_tol_3d,
                                    &s_uv_domain,
                                    false,
                                ) {
                                    Ok(_) if again.on_boundary == Some(true) => {}
                                    Ok(_) => start.uv_pd[1] = again.uv_pd[1],
                                    Err(e) if e.is_unported_or_cancelled() => return Err(e),
                                    Err(_) => {}
                                }
                            }
                        }
                    }

                    // drop the span end
                    let raw_status = match start.get_next_point(
                        k,
                        this,
                        &mut offset,
                        singularities,
                        Some(&pole_points),
                        &s_uv_domain,
                        srf_closure,
                        curve,
                        approx_tol_3d,
                        end.t,
                        &mut end,
                    ) {
                        Ok(c) => c,
                        Err(e) if e.is_unported_or_cancelled() => return Err(e),
                        Err(e) => status_of(&e),
                    };

                    // not upstream: a curve knot whose drop point lies beside a C0 knot line
                    // of the surface (`knot_beside_line`; T-5017's edge curve has knots 1e-8..2e-6
                    // in v off the lines of the face it was made on) would leave a sliver span
                    // between the knot and the line. Where the curve is smooth at the knot the
                    // walk runs on to the next knot: the span then ends where the curve crosses
                    // the line (`knot_line_crossing`, with the arriving side's UV tangent) and
                    // the next span leaves it with the other side's, so the sliver folds into it.
                    // Only on a strongly uneven surface (`uneven_widening`, as the boundary
                    // fix-ups' cusp guard; T-5017's faces are 24 times faster in u than in v),
                    // not across a seam, at a boundary or at the end of the trace; a knot whose
                    // next one does not drop stays.
                    let mut raw_status = raw_status;
                    let uneven = uneven_widening(uv_tol_x, uv_tol_y)
                        .or_else(|| uneven_widening(uv_tol_y, uv_tol_x))
                        .is_some();
                    // Two knots of the curve all but on one another leave a sliver between
                    // themselves, on any surface (`knots_leave_a_sliver`): the walk runs on
                    // past the second the same way. Not at the start of the trace, whose
                    // slivers `clamped_sliver` leaves out.
                    let inside = !knots.is_empty();
                    if (uneven || inside) && !seam_wrap.any() {
                        let reach = [KNOT_FOLD_SHARE * uv_tol_x, KNOT_FOLD_SHARE * uv_tol_y];
                        while raw_status == PointOutcome::Success
                            && last_jj + 1 < span_count
                            && span_max_t < s_interval.max()
                            && end.on_boundary != Some(true)
                            && ((uneven
                                && knot_beside_line(offset.knot_lines(), &start, &end, reach))
                                || (inside && knots_leave_a_sliver(&start, &end)))
                        {
                            let behind = curve.evaluate(k, span_max_t, 1, false, true)?;
                            let ahead = curve.evaluate(k, span_max_t, 1, true, true)?;
                            match (behind.get(1), ahead.get(1)) {
                                (Some(&b), Some(&a)) if !derivative_jumps(b, a) => {}
                                _ => break,
                            }
                            let next_max = cache
                                .span(last_jj + 1)?
                                .interval()
                                .max()
                                .min(s_interval.max());
                            if next_max <= span_max_t {
                                break;
                            }
                            let mut far = end;
                            let status = match start.get_next_point(
                                k,
                                this,
                                &mut offset,
                                singularities,
                                Some(&pole_points),
                                &s_uv_domain,
                                srf_closure,
                                curve,
                                approx_tol_3d,
                                next_max,
                                &mut far,
                            ) {
                                Ok(c) => c,
                                Err(e) if e.is_unported_or_cancelled() => return Err(e),
                                Err(_) => break,
                            };
                            if status != PointOutcome::Success {
                                break;
                            }
                            end = far;
                            raw_status = status;
                            span_max_t = next_max;
                            last_jj += 1;
                            folded_through = Some(last_jj);
                        }
                    }
                    let mut ret_status = raw_status;
                    if ret_status == PointOutcome::Success {
                        if end.drop_to_surf.abs() > max_drop_to_surf {
                            max_drop_to_surf = end.drop_to_surf.abs();
                        }
                        if end.approx_dev > max_approx_dev {
                            max_approx_dev = end.approx_dev;
                        }
                    }

                    // leaving the domain or hitting a pole in the middle of the curve
                    ret_status = accepted_endpoint_status(
                        ret_status,
                        &mut end,
                        interval,
                        keep_all_drop_curves,
                        approx_tol_3d,
                    );

                    // Not upstream (#20836): when a closed face's seam is interior to the
                    // drop domain, either `end` landed directly on that seam leaving across
                    // it (e.g. a curve knot on the seam), or `end` jumped across the seam
                    // inside this span. In the first case keep `end` on the arriving seam
                    // side; in the second find the exact seam crossing `t_cross` and finish
                    // the piece ending there so the next pass of the loop continues from the
                    // opposite seam side.
                    let mut end_crossed_seam: Option<CrossedSeam> = None;
                    if seam_wrap.any() {
                        if raw_status == PointOutcome::Success
                            && (ret_status == PointOutcome::OutsideOfDomain
                                || (ret_status == PointOutcome::Success
                                    && end.on_boundary == Some(true)
                                    && !s_interval.is_value_on_boundary(end.t, EFF_ZERO).0))
                        {
                            if let Some((snapped_end, axes)) = seam_wrap.snapped_exit_crossing(
                                k,
                                this,
                                &mut offset,
                                singularities,
                                &end,
                                &s_uv_domain,
                                uv_tol_x,
                                uv_tol_y,
                                approx_tol_3d,
                                seam_t_zero,
                            )? {
                                end = snapped_end;
                                end_crossed_seam = Some(axes);
                                if end.drop_to_surf.abs() > max_drop_to_surf {
                                    max_drop_to_surf = end.drop_to_surf.abs();
                                }
                                if end.approx_dev > max_approx_dev {
                                    max_approx_dev = end.approx_dev;
                                }
                                ret_status = PointOutcome::Success;
                            }
                        } else if ret_status == PointOutcome::OutsideOfDomain {
                            if let Some(axis) = seam_wrap.jumped_axis(start.uv_pd[0], end.uv_pd[0])
                            {
                                if let Some((crossing, axes)) = seam_crossing(
                                    k,
                                    this,
                                    &mut offset,
                                    singularities,
                                    &s_uv_domain,
                                    seam_wrap,
                                    axis,
                                    curve,
                                    approx_tol_3d,
                                    keep_all_drop_curves,
                                    &start,
                                    end.t,
                                    end.uv_pd[0],
                                )? {
                                    end = crossing;
                                    end_crossed_seam = Some(axes);
                                    if end.drop_to_surf.abs() > max_drop_to_surf {
                                        max_drop_to_surf = end.drop_to_surf.abs();
                                    }
                                    if end.approx_dev > max_approx_dev {
                                        max_approx_dev = end.approx_dev;
                                    }
                                    ret_status = PointOutcome::Success;
                                }
                            }
                        }
                    }

                    if ret_status != PointOutcome::Success {
                        // (not upstream: a first span left out is added back before the end
                        // point's status is acted on, so the curve is the one the trace built
                        // without the left-out span: the end shortcut below extends its last
                        // knot and a failure records it, as with every span kept)
                        if let Some((sliver_start, sliver_end)) = lead.take() {
                            let lead_policy =
                                move_bound.as_ref().map_or(BoundaryPolicy::Unbounded, |b| {
                                    BoundaryPolicy::Bounded(k, b)
                                });
                            ignore_status(add_to_curve_with_policy(
                                k,
                                this,
                                &s_uv_domain,
                                &sliver_start,
                                &sliver_end,
                                &mut ctrl_poly,
                                &mut knots,
                                approx_tol_3d,
                                uv_tol_x,
                                uv_tol_y,
                                &mut out.uv_curves,
                                &mut fix_bc_change,
                                lead_policy,
                            ))?;
                            last_span = Some(Span::new(sliver_start, sliver_end));
                        }

                        // walked off the edge of the surface close to the curve end
                        if ret_status == PointOutcome::OutsideOfDomain
                            && start.on_boundary == Some(true)
                            && start.leaving_domain == Some(true)
                            && knots.len() > 1
                        {
                            let end_ivl = Extent1d::from_min_max(start.t, s_interval.max());
                            let approx_length = curve.approximate_length(k, &end_ivl, 5, false)?.0;
                            if approx_length < approx_tol_3d {
                                let curve_end = curve.evaluate_point(k, s_interval.max())?;
                                let end_gap_length = start.pd_3d[0].distance(curve_end);
                                // (not upstream: a stretched last span runs on to the end only
                                // where its stretch is proved over the longer range, else it
                                // ends where it was proved; see `clamped_sliver`)
                                // (a straightened pole span was proved over its own range at
                                // the same parameter, so running its knot on to the end
                                // re-parameterizes it: it is proved again over the longer
                                // range, from the end it emits, and the gap counted)
                                let pole_tail = match last_span {
                                    Some(s)
                                        if knots.last() == Some(&s.end.t)
                                            && s.end.t < s_interval.max() =>
                                    {
                                        s.pole_polygon.map(|p| (s.start.t, p))
                                    }
                                    _ => None,
                                };
                                let proved = if let Some((from, polygon)) = pole_tail {
                                    let gap = pole_tail_gap(
                                        k,
                                        this,
                                        curve,
                                        &s_uv_domain,
                                        polygon,
                                        (from, s_interval.max()),
                                        curve_end,
                                        approx_tol_3d,
                                    )?;
                                    if let Some(gap) = gap {
                                        max_approx_dev = max_approx_dev.max(gap);
                                    }
                                    gap.is_some()
                                } else {
                                    end_gap_length < approx_tol_3d
                                        && match last_span {
                                            Some(s)
                                                if s.stretched
                                                    && knots.last() == Some(&s.end.t)
                                                    && s.end.t < s_interval.max() =>
                                            {
                                                s.stretch(
                                                    k,
                                                    this,
                                                    curve,
                                                    &s_uv_domain,
                                                    s.start.t,
                                                    s_interval.max(),
                                                    (uv_tol_x, uv_tol_y),
                                                    approx_tol_3d,
                                                )?
                                                .is_some()
                                            }
                                            _ => true,
                                        }
                                };
                                if proved {
                                    if let Some(last) = knots.last_mut() {
                                        *last = s_interval.max();
                                    }
                                } else if out.uv_curves.len() > uv_curves_before_trace {
                                    ctrl_poly.clear();
                                    knots.clear();
                                    lead = None;
                                    out.uv_curves.truncate(uv_curves_before_trace);
                                    max_drop_to_surf = max_drop_to_surf_before_trace;
                                    max_approx_dev = max_approx_dev_before_trace;
                                }
                                abort_trace = true;
                                break;
                            }
                        }

                        // a drop point not quite on the surface normal line
                        if ret_status.is_approximate() {
                            call.set(
                                &fs,
                                3,
                                DropOutcome::Stopped(DropStop::NotWithinTolerance),
                                CreateUvTrimCurvePathType::KeptBeyondTolDrop,
                                &FailOut {
                                    rd_max_drop: out.max_drop_to_surf,
                                    rd_max_dev: out.max_approx_dev,
                                    max_drop: max_drop_to_surf,
                                    solutions: true,
                                    ctrl_poly: Some(&ctrl_poly),
                                    knots: Some(&knots),
                                    uv_curves: Some(&out.uv_curves),
                                },
                            );
                        }

                        // still failing: give up on this start point
                        if ret_status != PointOutcome::Success {
                            let path = call.path();
                            call.set(
                                &fs,
                                3,
                                DropOutcome::from_status(ret_status.status()),
                                path,
                                &FailOut {
                                    rd_max_drop: out.max_drop_to_surf,
                                    rd_max_dev: out.max_approx_dev,
                                    max_drop: max_drop_to_surf,
                                    solutions: true,
                                    ctrl_poly: Some(&ctrl_poly),
                                    knots: Some(&knots),
                                    uv_curves: Some(&out.uv_curves),
                                },
                            );
                            call.default_path(
                                CreateUvTrimCurvePathType::DropStartPointFail,
                            );
                            ctrl_poly.clear();
                            knots.clear();
                            lead = None;
                            out.uv_curves.truncate(uv_curves_before_trace);
                            max_drop_to_surf = max_drop_to_surf_before_trace;
                            max_approx_dev = max_approx_dev_before_trace;
                            abort_trace = true;
                            break;
                        }
                    }

                    // subdivide the span until every piece passes the accuracy test
                    let mut stack = vec![(start.t, end, end_crossed_seam)];
                    let mut stop_spans = false;
                    let mut span_failure_path = CreateUvTrimCurvePathType::DropStartPointFail;
                    // not upstream: spans passed in a row without moving the start on (#21092)
                    let mut stalled = 0usize;
                    while let Some(&(queued_start_t, saved_end, mut saved_crossed_seam)) =
                        stack.last()
                    {
                        // not upstream: a curve that lies farther off the surface than the
                        // tolerance fails the accuracy test at every halving, down to an
                        // eight-thousandth of the curve, so the walk is stopped by the caller's
                        // token (a work limit, or a cancelled job)
                        k.check_cancelled(OP)?;
                        // A pending endpoint was dropped relative to an earlier start. Its
                        // parameter and UV point and tangent are taken from the stack, as
                        // upstream. Only when the new span makes a closed-surface seam
                        // branch ambiguous is the endpoint dropped again from the actual
                        // start; a failed redrop falls back, once, to the saved point
                        // (the path of the initial endpoint), and never ends the trace.
                        end.t = saved_end.t;
                        end.uv_pd = saved_end.uv_pd;
                        // (not upstream: with the knot lines and seam-exit state of its UV point)
                        end.on_knot_line = saved_end.on_knot_line;
                        if seam_wrap.any() {
                            end.on_boundary = saved_end.on_boundary;
                            end.on_seam = saved_end.on_seam;
                            end.leaving_domain = saved_end.leaving_domain;
                            end.entering_domain = saved_end.entering_domain;
                        }
                        let ambiguous_seam = ((srf_closure == SurfParamType::U
                            || srf_closure == SurfParamType::Both)
                            && (end.uv_pd[0].x - start.uv_pd[0].x).abs()
                                > srf_nat_domain.u_interval().length() / 2.0)
                            || ((srf_closure == SurfParamType::V
                                || srf_closure == SurfParamType::Both)
                                && (end.uv_pd[0].y - start.uv_pd[0].y).abs()
                                    > srf_nat_domain.v_interval().length() / 2.0);
                        if queued_start_t != start.t && ambiguous_seam {
                            let mut redrop = saved_end;
                            let status = match start.get_next_point(
                                k,
                                this,
                                &mut offset,
                                singularities,
                                Some(&pole_points),
                                &s_uv_domain,
                                srf_closure,
                                curve,
                                approx_tol_3d,
                                saved_end.t,
                                &mut redrop,
                            ) {
                                Ok(code) => code,
                                Err(e) if e.is_unported_or_cancelled() => return Err(e),
                                Err(e) => status_of(&e),
                            };
                            if let Some(accepted) = accepted_redrop(
                                status,
                                redrop,
                                interval,
                                keep_all_drop_curves,
                                approx_tol_3d,
                            ) {
                                end = accepted;
                                saved_crossed_seam = None;
                                if seam_wrap.any()
                                    && status == PointOutcome::Success
                                    && end.on_boundary == Some(true)
                                    && !s_interval.is_value_on_boundary(end.t, EFF_ZERO).0
                                {
                                    if let Some((snapped_end, axes)) = seam_wrap
                                        .snapped_exit_crossing(
                                            k,
                                            this,
                                            &mut offset,
                                            singularities,
                                            &end,
                                            &s_uv_domain,
                                            uv_tol_x,
                                            uv_tol_y,
                                            approx_tol_3d,
                                            seam_t_zero,
                                        )?
                                    {
                                        end = snapped_end;
                                        saved_crossed_seam = Some(axes);
                                    }
                                }
                            } else if status == PointOutcome::Success && seam_wrap.any() {
                                if let Some((snapped_end, axes)) = seam_wrap.snapped_exit_crossing(
                                    k,
                                    this,
                                    &mut offset,
                                    singularities,
                                    &redrop,
                                    &s_uv_domain,
                                    uv_tol_x,
                                    uv_tol_y,
                                    approx_tol_3d,
                                    seam_t_zero,
                                )? {
                                    end = snapped_end;
                                    saved_crossed_seam = Some(axes);
                                }
                            }
                        }
                        ignore_status(ivl.set_min_max(start.t, end.t))?;

                        // not upstream: a span with a C0 knot line of the surface between its
                        // ends ends on the line (`knot_lines`): the point where the dropped
                        // curve crosses it becomes the pending end, as a split point does
                        if let Some(line) =
                            offset.knot_lines().crossed(start.uv_pd[0], end.uv_pd[0])
                        {
                            let crossing = knot_line_crossing(
                                k,
                                this,
                                &mut offset,
                                singularities,
                                &pole_points,
                                &s_uv_domain,
                                srf_closure,
                                curve,
                                approx_tol_3d,
                                &start,
                                &end,
                                line,
                            )?;
                            // not upstream (#29195): a crossing within the check's pole
                            // tolerance of a span end would leave the piece between them as
                            // a span whose four cubic control points lie within
                            // `SmBSplineCurve::Test #15`'s tolerance: the split is skipped,
                            // the span keeps its whole range
                            let crossing =
                                crossing.filter(|c| !crossing_leaves_a_sliver(&start, &end, c));
                            if let Some(crossing) = crossing {
                                if stack.len() >= MAX_SPAN_DEPTH {
                                    return Err(SolidError::NotConverged {
                                        operation: OP,
                                        iterations: MAX_SPAN_DEPTH as u32,
                                    });
                                }
                                end = crossing;
                                if max_drop_to_surf < end.drop_to_surf {
                                    max_drop_to_surf = end.drop_to_surf;
                                }
                                if max_approx_dev < end.approx_dev {
                                    max_approx_dev = end.approx_dev;
                                }
                                stack.push((start.t, end, None));
                                continue;
                            }
                        }

                        // fix boundary tangents (not upstream: with the traced jets kept, only
                        // a tangent at an end on the boundary, or within the UV tolerance of
                        // it, that would take the span out of the domain, before the span is
                        // tested, #22816)
                        if preserve_uv {
                            let _fix_bt_change = start.keep_boundary_tangents_inside(
                                &s_uv_domain,
                                &mut end,
                                uv_tol_x,
                                uv_tol_y,
                            );
                        } else {
                            let _fix_bt_change = start.fix_boundary_tangents(
                                &s_uv_domain,
                                &mut end,
                                uv_tol_x,
                                uv_tol_y,
                                approx_tol_3d,
                            );
                        }

                        // Test the polynomial that will be emitted. On a nearly collapsed
                        // side the original Hermite jet can send a control far out of the
                        // domain. Use the straightened polygon only with a whole-span
                        // proof, and leave the remainder of the tolerance for the flush.
                        let pole_polygon = if !preserve_uv
                            && move_bound.is_some()
                            && matches!(this.kind(), SurfaceKind::BSpline(_))
                        {
                            // The straightened end moves along the side in UV, so it may
                            // only be an end of the curve: a moved start must begin a new
                            // curve, a moved end must be the interval's end. Elsewhere the
                            // next span would start off it and split the drop into pieces
                            // that don't span the interval.
                            near_pole_polygon(k, this, &s_uv_domain, &start, &end, approx_tol_3d)?
                                .filter(|p| {
                                    pole_polygon_fits(
                                        p,
                                        &start,
                                        &end,
                                        knots.is_empty() && lead.is_none(),
                                        end.t >= s_interval.max(),
                                    )
                                })
                        } else {
                            None
                        };
                        let (span_passes, drop_to_surf, approx_dev) =
                            if let Some(polygon) = pole_polygon {
                                match pole_span_gap(
                                    k,
                                    this,
                                    curve,
                                    &s_uv_domain,
                                    polygon,
                                    (start.t, end.t),
                                    approx_tol_3d,
                                )? {
                                    Some(gap) => (true, gap, gap),
                                    None => (false, 0.0, 0.0),
                                }
                            } else {
                                // test the span
                                let acc = start.test_span_accuracy(
                                    k,
                                    this,
                                    &s_uv_domain,
                                    curve,
                                    &end,
                                    approx_tol_3d,
                                    uv_tol_x,
                                    uv_tol_y,
                                    true,
                                )?;
                                let mut span_passes = acc.passes;
                                let drop_to_surf = acc.max_drop_to_surf;
                                let approx_dev = acc.max_approx_dev;

                                // accept very short spans
                                let crosses_closed_seam = ((srf_closure == SurfParamType::U
                                    || srf_closure == SurfParamType::Both)
                                    && (end.uv_pd[0].x - start.uv_pd[0].x).abs()
                                        > srf_nat_domain.u_interval().length() / 2.0)
                                    || ((srf_closure == SurfParamType::V
                                        || srf_closure == SurfParamType::Both)
                                        && (end.uv_pd[0].y - start.uv_pd[0].y).abs()
                                            > srf_nat_domain.v_interval().length() / 2.0);
                                if !span_passes
                                    && !crosses_closed_seam
                                    && (end.t - start.t).abs()
                                        < s_interval.length() / SHORT_SPAN_DIVISOR
                                {
                                    span_passes = true;
                                }
                                // (not upstream: a span whose image is proved off the curve fails,
                                // however short, see `span_proved_off`)
                                if span_passes
                                    && span_proved_off(k, this, curve, &start, &end, approx_tol_3d)?
                                {
                                    span_passes = false;
                                }
                                (span_passes, drop_to_surf, approx_dev)
                            };

                        if span_passes {
                            if max_drop_to_surf < drop_to_surf {
                                max_drop_to_surf = drop_to_surf;
                            }
                            if max_approx_dev < approx_dev {
                                max_approx_dev = approx_dev;
                            }

                            // (not upstream: a first or last span that clamping into the
                            // domain collapses to one point is left out, and its neighbour
                            // stretched over its range where its polygon lies in the domain and
                            // it is proved within the tolerance of the curve; see
                            // `clamped_sliver`)
                            let at_trace_end = end.t >= s_interval.max();
                            // the end's pole flag is the saved point's where the end was
                            // restored from the stack: the restore takes its parameter and UV
                            // point but leaves the flag of the last point dropped
                            // (`restored_pole`)
                            let mut gate_end = end;
                            gate_end.on_pole = restored_pole(&end, &saved_end);
                            let at_curve_end = knots.is_empty() != at_trace_end;
                            let clamped_sliver = !preserve_uv
                                && move_bound.is_none()
                                && at_curve_end
                                && is_clamped_sliver(
                                    k,
                                    curve,
                                    &s_uv_domain,
                                    &start,
                                    &gate_end,
                                    uv_tol_x,
                                    uv_tol_y,
                                    approx_tol_3d,
                                )?;
                            let knot_pole_sliver = !preserve_uv
                                && !clamped_sliver
                                && at_curve_end
                                && is_knot_line_pole_sliver(
                                    k,
                                    curve,
                                    &s_uv_domain,
                                    &start,
                                    &gate_end,
                                    knots.is_empty(),
                                    uv_tol_x,
                                    uv_tol_y,
                                    approx_tol_3d,
                                )?;
                            let sliver = clamped_sliver || knot_pole_sliver;
                            let skip_lead = sliver && knots.is_empty() && lead.is_none();
                            // a last span left out: the last span added, still the end of the
                            // curve being built, stretched to the sliver's end
                            let tail = match last_span {
                                Some(last)
                                    if sliver
                                        && last.end.t == start.t
                                        && knots.len() >= 2
                                        && knots.last() == Some(&last.end.t)
                                        && knots
                                            .len()
                                            .checked_sub(2)
                                            .and_then(|i| knots.get(i))
                                            == Some(&last.start.t) =>
                                {
                                    last.stretch(
                                        k,
                                        this,
                                        curve,
                                        &s_uv_domain,
                                        last.start.t,
                                        end.t,
                                        (uv_tol_x, uv_tol_y),
                                        approx_tol_3d,
                                    )?
                                }
                                _ => None,
                            };
                            if skip_lead {
                                lead = Some((start, end));
                            } else if let Some(s2) = tail {
                                // the last span is built again over the sliver's range: the
                                // curve is put back as it was before that span was added
                                // (that span was the latest appended to `knots`/`ctrl_poly`
                                // without flushing)
                                if knots.len() == 2 {
                                    knots.clear();
                                    ctrl_poly.clear();
                                } else {
                                    knots.pop();
                                    ctrl_poly.truncate(ctrl_poly.len().saturating_sub(3));
                                }
                                if let Some(b) = move_bound.as_mut() {
                                    b.budget = approx_tol_3d - max_approx_dev;
                                }
                                let tail_policy =
                                    move_bound.as_ref().map_or(BoundaryPolicy::Unbounded, |b| {
                                        BoundaryPolicy::Bounded(k, b)
                                    });
                                let added = add_span_with_policy(
                                    k,
                                    this,
                                    &s_uv_domain,
                                    &s2.start,
                                    &s2.end,
                                    s2.tangent_scale,
                                    s2.pole_polygon,
                                    &mut ctrl_poly,
                                    &mut knots,
                                    approx_tol_3d,
                                    uv_tol_x,
                                    uv_tol_y,
                                    &mut out.uv_curves,
                                    &mut fix_bc_change,
                                    tail_policy,
                                );
                                let refusal = added.as_ref().err().cloned();
                                ignore_status(added)?;
                                if let Some(b) = move_bound.as_ref() {
                                    if b.refused() {
                                        let stop = Failure::new(
                                            OP_REFUSED,
                                            IntersectFailure::BoundaryFixRefused,
                                        );
                                        return Err(match refusal {
                                            Some(cause) => stop.caused_by(cause),
                                            None => stop,
                                        }
                                        .into_error());
                                    }
                                    max_approx_dev += b.spent();
                                }
                                last_span = Some(s2);
                            } else {
                                // a first span left out before this one: this span is
                                // stretched back over it where it is proved within the
                                // tolerance of the curve, else the first span is added back
                                // ahead of it
                                let mut this_span = Span::new(start, end);
                                this_span.pole_polygon = pole_polygon;
                                let spans = match lead.take() {
                                    Some((from, to)) => {
                                        let stretch = if to.t == start.t && end.t > start.t {
                                            this_span.stretch(
                                                k,
                                                this,
                                                curve,
                                                &s_uv_domain,
                                                from.t,
                                                end.t,
                                                (uv_tol_x, uv_tol_y),
                                                approx_tol_3d,
                                            )?
                                        } else {
                                            None
                                        };
                                        match stretch {
                                            Some(s2) => vec![s2],
                                            None => vec![Span::new(from, to), this_span],
                                        }
                                    }
                                    None => vec![this_span],
                                };
                                for span in spans {
                                    // add the span to the curve (status ignored, SE)
                                    // (not upstream: on a B-spline surface or an offset of one, the
                                    // boundary fix-up of a curve it flushes keeps the curve in the
                                    // domain and moves each span by a proved bound within the
                                    // tolerance the trace left, or refuses the curve; the bound is
                                    // added to the deviation, see `boundary_moves`)
                                    if let Some(b) = move_bound.as_mut() {
                                        b.budget = approx_tol_3d - max_approx_dev;
                                    }
                                    let policy = if preserve_uv {
                                        BoundaryPolicy::Preserve
                                    } else {
                                        move_bound.as_ref().map_or(BoundaryPolicy::Unbounded, |b| {
                                            BoundaryPolicy::Bounded(k, b)
                                        })
                                    };
                                    let added = add_span_with_policy(
                                        k,
                                        this,
                                        &s_uv_domain,
                                        &span.start,
                                        &span.end,
                                        span.tangent_scale,
                                        span.pole_polygon,
                                        &mut ctrl_poly,
                                        &mut knots,
                                        approx_tol_3d,
                                        uv_tol_x,
                                        uv_tol_y,
                                        &mut out.uv_curves,
                                        &mut fix_bc_change,
                                        policy,
                                    );
                                    let refusal = if preserve_uv {
                                        // A failed whole-span domain proof fails the construction;
                                        // it must not leave a partial UV curve behind as success.
                                        added?;
                                        None
                                    } else {
                                        // the fix-up's refusal, kept as the cause of the drop's stop (rule 6)
                                        let refusal = added.as_ref().err().cloned();
                                        ignore_status(added)?;
                                        refusal
                                    };
                                    if let Some(b) = move_bound.as_ref() {
                                        if b.refused() {
                                            let stop = Failure::new(
                                                OP_REFUSED,
                                                IntersectFailure::BoundaryFixRefused,
                                            );
                                            return Err(match refusal {
                                                Some(cause) => stop.caused_by(cause),
                                                None => stop,
                                            }
                                            .into_error());
                                        }
                                        max_approx_dev += b.spent();
                                    }
                                    last_span = Some(span);
                                }
                            }

                            // not upstream: a span of no length moves the trace nowhere. More of
                            // them in a row than the stack is deep can only be a span coming back
                            // unchanged, so the trace does not converge (#21092)
                            stalled = if (end.t - start.t).abs() > 0.0 {
                                0
                            } else {
                                stalled + 1
                            };
                            if stalled > MAX_SPAN_DEPTH {
                                return Err(SolidError::NotConverged {
                                    operation: OP,
                                    iterations: u32::try_from(stalled).unwrap_or(u32::MAX),
                                });
                            }

                            // not upstream (#30139): a curve that `span_proved_off` keeps
                            // failing below the floor is walked in spans far shorter than it,
                            // each only passing once too short to prove anything: a grazing
                            // sphere's drop moved 4e-9 of its interval a span, hours of spans.
                            // More spans under the floor than the floor's own count in one trace
                            // cannot cover the interval in reasonable time, so the trace stops,
                            // with an error no fallback may skip (`is_drop_work_limit`)
                            if (end.t - start.t).abs() < s_interval.length() / SHORT_SPAN_DIVISOR {
                                short_spans += 1;
                                if short_spans > MAX_SHORT_SPANS {
                                    return Err(SolidError::NotConverged {
                                        operation: crate::error::OP_DROP_SHORT_SPANS,
                                        iterations: u32::try_from(short_spans).unwrap_or(u32::MAX),
                                    });
                                }
                            }

                            // next span starts at this end
                            start = end;
                            start.from_left_u = Some(!truthy(end.from_left_u));
                            start.from_left_v = Some(!truthy(end.from_left_v));
                            have_start_uv_tan = true;

                            // not upstream (#20836): when an interior span ends on a closed
                            // seam leaving across it, classify the outgoing right-hand tangent
                            // before wrapping: a curve knot that touches the seam and turns
                            // back into the same chart stays on the arriving side; only axes
                            // that both crossed at `end` and still leave across the seam wrap
                            // to the opposite seam side so `add_to_curve_with_policy` flushes
                            // the arriving piece and starts the continuing piece cleanly.
                            let checked_outgoing_on_seam = if let Some(crossed) = saved_crossed_seam
                                .filter(|_| {
                                    seam_wrap.any()
                                        && !s_interval.is_value_on_boundary(start.t, EFF_ZERO).0
                                }) {
                                let mut outgoing = start;
                                let pd = curve.evaluate(k, start.t, 2, true, true)?;
                                for (dst, src) in outgoing.crv_pd.iter_mut().zip(pd.iter()) {
                                    *dst = *src;
                                }
                                ignore_status(outgoing.set_properties(
                                    k,
                                    this,
                                    &mut offset,
                                    singularities,
                                    approx_tol_3d,
                                    &s_uv_domain,
                                    false,
                                ))?;
                                // Never let a held lead sliver span across a seam wrap or
                                // touch-and-turn flush: restore it onto the arriving piece first.
                                if let Some((sliver_start, sliver_end)) = lead.take() {
                                    let lead_policy = move_bound
                                        .as_ref()
                                        .map_or(BoundaryPolicy::Unbounded, |b| {
                                            BoundaryPolicy::Bounded(k, b)
                                        });
                                    ignore_status(add_to_curve_with_policy(
                                        k,
                                        this,
                                        &s_uv_domain,
                                        &sliver_start,
                                        &sliver_end,
                                        &mut ctrl_poly,
                                        &mut knots,
                                        approx_tol_3d,
                                        uv_tol_x,
                                        uv_tol_y,
                                        &mut out.uv_curves,
                                        &mut fix_bc_change,
                                        lead_policy,
                                    ))?;
                                }
                                last_span = None;
                                if let Some(departing_uv) = seam_wrap.wrap_for_outgoing(
                                    k,
                                    this,
                                    &s_uv_domain,
                                    curve,
                                    start.t,
                                    s_interval.max(),
                                    start.uv_pd[0],
                                    outgoing.uv_pd[1],
                                    uv_tol_x,
                                    uv_tol_y,
                                    approx_tol_3d,
                                    crossed,
                                )? {
                                    start.uv_pd[0] = departing_uv;
                                    start.crv_pd = outgoing.crv_pd;
                                    ignore_status(start.set_properties(
                                        k,
                                        this,
                                        &mut offset,
                                        singularities,
                                        approx_tol_3d,
                                        &s_uv_domain,
                                        false,
                                    ))?;
                                } else {
                                    // Touch-and-turn on the seam at a curve knot: flush the
                                    // arriving piece here so the corner knot sits at piece
                                    // ends rather than as an interior knot on `u0`/`u1` (where
                                    // `fix_boundary_curves` would flatten both transverse
                                    // tangents onto the seam), and continue on the arriving
                                    // chart with the outgoing right-hand tangent.
                                    if let Some(b) = move_bound.as_mut() {
                                        b.budget = approx_tol_3d - max_approx_dev;
                                    }
                                    let flush_policy = if preserve_uv {
                                        BoundaryPolicy::Preserve
                                    } else {
                                        move_bound.as_ref().map_or(BoundaryPolicy::Unbounded, |b| {
                                            BoundaryPolicy::Bounded(k, b)
                                        })
                                    };
                                    let flushed = flush_curve_with_policy(
                                        &s_uv_domain,
                                        &mut ctrl_poly,
                                        &mut knots,
                                        uv_tol_x,
                                        uv_tol_y,
                                        &mut out.uv_curves,
                                        &mut fix_bc_change,
                                        flush_policy,
                                    );
                                    let flush_refusal = if preserve_uv {
                                        flushed?;
                                        None
                                    } else {
                                        let refusal = flushed.as_ref().err().cloned();
                                        ignore_status(flushed)?;
                                        refusal
                                    };
                                    if let Some(b) = move_bound.as_ref() {
                                        if b.refused() {
                                            let stop = Failure::new(
                                                OP_REFUSED,
                                                IntersectFailure::BoundaryFixRefused,
                                            );
                                            return Err(match flush_refusal {
                                                Some(cause) => stop.caused_by(cause),
                                                None => stop,
                                            }
                                            .into_error());
                                        }
                                        max_approx_dev += b.spent();
                                    }
                                    start = outgoing;
                                }
                                true
                            } else {
                                false
                            };

                            // not upstream: on a C0 knot line of the surface the UV tangent
                            // the span arrived with is that of the side it came from. The
                            // next span leaves on the side the curve runs to, so its start
                            // is dropped again looking forward (status ignored, as the span
                            // start's)
                            if !checked_outgoing_on_seam && start.on_knot_line.contains(&true) {
                                let pd = curve.evaluate(k, start.t, 2, true, true)?;
                                for (dst, src) in start.crv_pd.iter_mut().zip(pd.iter()) {
                                    *dst = *src;
                                }
                                ignore_status(start.set_properties(
                                    k,
                                    this,
                                    &mut offset,
                                    singularities,
                                    approx_tol_3d,
                                    &s_uv_domain,
                                    false,
                                ))?;
                            }
                            let _ = stack.pop();
                            continue;
                        }

                        // the span fails: find a split point that drops
                        let mut found_good_one = false;
                        let mut split_crossed_seam: Option<CrossedSeam> = None;
                        for _kk in 0..6 {
                            end.t = (start.t + end.t) / 2.0;
                            ret_status = match start.get_next_point(
                                k,
                                this,
                                &mut offset,
                                singularities,
                                Some(&pole_points),
                                &s_uv_domain,
                                srf_closure,
                                curve,
                                approx_tol_3d,
                                end.t,
                                &mut end,
                            ) {
                                Ok(c) => c,
                                Err(e) if e.is_unported_or_cancelled() => return Err(e),
                                Err(e) => status_of(&e),
                            };
                            if ret_status == PointOutcome::Success {
                                if seam_wrap.any()
                                    && end.on_boundary == Some(true)
                                    && !s_interval.is_value_on_boundary(end.t, EFF_ZERO).0
                                {
                                    if let Some((snapped_end, axes)) = seam_wrap
                                        .snapped_exit_crossing(
                                            k,
                                            this,
                                            &mut offset,
                                            singularities,
                                            &end,
                                            &s_uv_domain,
                                            uv_tol_x,
                                            uv_tol_y,
                                            approx_tol_3d,
                                            seam_t_zero,
                                        )?
                                    {
                                        end = snapped_end;
                                        split_crossed_seam = Some(axes);
                                    }
                                }
                                found_good_one = true;
                                break;
                            }
                            if ret_status == PointOutcome::OutsideOfDomain && seam_wrap.any() {
                                if let Some(axis) =
                                    seam_wrap.jumped_axis(start.uv_pd[0], end.uv_pd[0])
                                {
                                    if let Some((crossing, axes)) = seam_crossing(
                                        k,
                                        this,
                                        &mut offset,
                                        singularities,
                                        &s_uv_domain,
                                        seam_wrap,
                                        axis,
                                        curve,
                                        approx_tol_3d,
                                        keep_all_drop_curves,
                                        &start,
                                        end.t,
                                        end.uv_pd[0],
                                    )? {
                                        end = crossing;
                                        split_crossed_seam = Some(axes);
                                        ret_status = PointOutcome::Success;
                                        found_good_one = true;
                                        break;
                                    }
                                }
                            }
                        }

                        // no split point drops: give up on this start point
                        if !found_good_one {
                            span_failure_path = CreateUvTrimCurvePathType::SplitDropStepFail;
                            stop_spans = true;
                            break;
                        }

                        if max_drop_to_surf < end.drop_to_surf {
                            max_drop_to_surf = end.drop_to_surf;
                        }
                        if max_approx_dev < end.approx_dev {
                            max_approx_dev = end.approx_dev;
                        }

                        // the split point becomes the new span end
                        if stack.len() >= MAX_SPAN_DEPTH {
                            return Err(SolidError::NotConverged {
                                operation: OP,
                                iterations: MAX_SPAN_DEPTH as u32,
                            });
                        }
                        stack.push((start.t, end, split_crossed_seam));
                    }
                    if stop_spans {
                        // (not upstream: a first span left out is added back, so the failure
                        // records the curve the trace built, as above)
                        if let Some((sliver_start, sliver_end)) = lead.take() {
                            let lead_policy =
                                move_bound.as_ref().map_or(BoundaryPolicy::Unbounded, |b| {
                                    BoundaryPolicy::Bounded(k, b)
                                });
                            ignore_status(add_to_curve_with_policy(
                                k,
                                this,
                                &s_uv_domain,
                                &sliver_start,
                                &sliver_end,
                                &mut ctrl_poly,
                                &mut knots,
                                approx_tol_3d,
                                uv_tol_x,
                                uv_tol_y,
                                &mut out.uv_curves,
                                &mut fix_bc_change,
                                lead_policy,
                            ))?;
                        }
                        call.set(
                            &fs,
                            3,
                            DropOutcome::from_status(ret_status.status()),
                            span_failure_path,
                            &FailOut {
                                rd_max_drop: out.max_drop_to_surf,
                                rd_max_dev: out.max_approx_dev,
                                max_drop: max_drop_to_surf,
                                solutions: true,
                                ctrl_poly: Some(&ctrl_poly),
                                knots: Some(&knots),
                                uv_curves: Some(&out.uv_curves),
                            },
                        );
                        ctrl_poly.clear();
                        knots.clear();
                        lead = None;
                        out.uv_curves.truncate(uv_curves_before_trace);
                        max_drop_to_surf = max_drop_to_surf_before_trace;
                        max_approx_dev = max_approx_dev_before_trace;
                        abort_trace = true;
                        break;
                    }
                    if start.t < span_max_t - EFF_ZERO {
                        seam_crossings += 1;
                        if seam_crossings >= MAX_SEAM_CROSSINGS {
                            return Err(SolidError::NotConverged {
                                operation: OP,
                                iterations: MAX_SEAM_CROSSINGS as u32,
                            });
                        }
                    }
                }
                if abort_trace {
                    break;
                }
            }

            // (not upstream: a first span left out that no span followed is added back,
            // so the curve keeps it, see `clamped_sliver`)
            if let Some((sliver_start, sliver_end)) = lead.take() {
                let lead_policy = move_bound
                    .as_ref()
                    .map_or(BoundaryPolicy::Unbounded, |b| BoundaryPolicy::Bounded(k, b));
                ignore_status(add_to_curve_with_policy(
                    k,
                    this,
                    &s_uv_domain,
                    &sliver_start,
                    &sliver_end,
                    &mut ctrl_poly,
                    &mut knots,
                    approx_tol_3d,
                    uv_tol_x,
                    uv_tol_y,
                    &mut out.uv_curves,
                    &mut fix_bc_change,
                    lead_policy,
                ))?;
            }

            // output the curve built for this start point (not upstream: the bounded
            // boundary fix-up, as above; a refusal fails the drop)
            if let Some(b) = move_bound.as_mut() {
                b.budget = approx_tol_3d - max_approx_dev;
            }
            let policy = if preserve_uv {
                BoundaryPolicy::Preserve
            } else {
                move_bound
                    .as_ref()
                    .map_or(BoundaryPolicy::Unbounded, |b| BoundaryPolicy::Bounded(k, b))
            };
            flush_curve_with_policy(
                &s_uv_domain,
                &mut ctrl_poly,
                &mut knots,
                uv_tol_x,
                uv_tol_y,
                &mut out.uv_curves,
                &mut fix_bc_change,
                policy,
            )?;
            if let Some(b) = move_bound.as_ref() {
                max_approx_dev += b.spent();
            }
        }

        // no curves (no record, as upstream)
        if out.uv_curves.is_empty() {
            return Ok(out);
        }

        // set output
        out.max_drop_to_surf = max_drop_to_surf;
        out.max_approx_dev = max_approx_dev;

        // measure every curve against the 3D curve
        let mut distances: Vec<f64> = Vec::new();
        let mut deviations: Vec<f64> = Vec::new();
        for uv_curve in &out.uv_curves {
            let (drop_to_surf, approx_dev) = uv_curve_gap(k, this, uv_curve, curve, approx_tol_3d)?;
            if drop_to_surf > out.max_drop_to_surf {
                out.max_drop_to_surf = drop_to_surf;
            }
            if approx_dev > out.max_approx_dev {
                out.max_approx_dev = approx_dev;
            }
            distances.push(drop_to_surf);
            deviations.push(approx_dev);
        }

        // keep only the curves within tolerance
        if !keep_all_drop_curves
            && (out.max_drop_to_surf > approx_tol_3d || out.max_approx_dev > approx_tol_3d)
            && out.uv_curves.len() > 1
        {
            let mut better = Vec::new();
            let mut drop_to_surf = 0.0;
            let mut approx_dev = 0.0;
            for ((c, &dist), &dev) in out.uv_curves.drain(..).zip(&distances).zip(&deviations) {
                if dist < approx_tol_3d {
                    better.push(c);
                    if drop_to_surf < dist {
                        drop_to_surf = dist;
                    }
                    if approx_dev < dev {
                        approx_dev = dev;
                    }
                }
            }
            out.max_drop_to_surf = drop_to_surf;
            out.max_approx_dev = approx_dev;
            out.uv_curves = better;
        }

        // capture the output for debug and heal purposes
        let path = call.path();
        call.set(
            &fs,
            4,
            DropOutcome::Dropped,
            path,
            &FailOut {
                rd_max_drop: out.max_drop_to_surf,
                rd_max_dev: out.max_approx_dev,
                max_drop: max_drop_to_surf,
                solutions: true,
                ctrl_poly: None,
                knots: None,
                uv_curves: Some(&out.uv_curves),
            },
        );
        call.default_path(CreateUvTrimCurvePathType::DropCurveOkay);
        Ok(out)
    }
}

#[cfg(test)]
#[path = "p3_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): patch 0036, patch 0044, T1.
