//! `SmBSplineCurve`, part 3: scale-translate-rotate copies, internal pole and segment
//! line tests, single control point access, plane containment, joining another curve
//! onto this one, subdivision at discontinuities, closing small gaps between curves
//! and the `AssertValid` checks.
//!
//! Upstream: `source/SMLib/src/SmBSplineCurve.cpp`, `source/SMLib/inc/SmBSplineCurve.h`.
//!
//! | Rust                                              | Upstream                               |
//! |---------------------------------------------------|----------------------------------------|
//! | [`BSplineCurve::create_by_scale_trans_rot`]       | `CreateByScaleTransRot`                |
//! | [`BSplineCurve::has_internal_pole`]               | `HasInternalPole`                      |
//! | [`BSplineCurve::is_segment_line`], [`SegmentLine`] | `IsSegmentLine`                       |
//! | [`BSplineCurve::control_point`]                   | `GetControlPoint`                      |
//! | [`BSplineCurve::is_on_plane`], [`OnPlane`]        | `IsOnPlane`                            |
//! | [`BSplineCurve::join_with`]                       | `JoinWith`                             |
//! | [`BSplineCurve::subdivide_at_discontinuity`]      | `SubdivideAtDiscontinuity`             |
//! | [`BSplineCurve::split_sharp_ends`] (not upstream, #22184) | none                     |
//! | [`BSplineCurve::trim_gap`], [`GapFix`]            | `TrimGap`                              |
//! | [`BSplineCurve::trim_gap_intersection`], [`GapIntersection`], [`GapCurves`] | the first half of `TrimGap` |
//! | [`BSplineCurve::assert_valid`]                    | `AssertValid`                          |
//! | [`BSplineCurve::assert_no_periodic_jump`], [`assert_no_periodic_jump_of`] | `AssertNoPeriodicJump` |
//! | `is_zero_speed_tangent_end`, `zero_speed_radius_stretch` (private; fork, WR-668; planar faces not in the fork, #26442) | `sm_IsZeroSpeedTangentEnd`, `sm_ZeroSpeedRadiusStretch` |
//! | `span_bounds`, `SpanBounds` (crate; not upstream, tangency-labs/solidcraft#11574) | none |
//! | `enclosed_bounds` (private; not upstream, #11574 for every degree) | none |
//!
//! The other members of the file belong to `nurbs.b_spline_curve_p1`, `_p2` and
//! `nurbs.b_spline_curve_n_lib`.
//!
//! Deviations:
//! - **Searches a bound settles** (not upstream, tangency-labs/solidcraft#11574).
//!   `AssertValid`'s first-derivative and radius-of-curvature searches (tests 11 to 14)
//!   are not run on a curve of degree 1 or 2 made of Bezier spans whose closed-form lower
//!   bounds (`span_bounds`: the rational Bezier hodograph for the speed, and the conic's
//!   curvature identity for the radius) clear the test's tolerance, nor on any other curve
//!   whose interval enclosures of `C'` and `C' x C''` per knot span (`enclosed_bounds`)
//!   clear it. No solution of the search
//!   could then fail the test, so the verdict is the search's. Every other curve is
//!   searched as upstream does, and every curve is with `Kernel::memoize_curve_caches`
//!   off.
//! - **Out-params, contexts.** Outputs are return values; `SmContext` arguments (and
//!   the local context of `TrimGap`) only choose where upstream allocates and are
//!   dropped. `IsSegmentLine` and `IsOnPlane` leave some outputs unset on some paths;
//!   those are `None` in [`SegmentLine`] / [`OnPlane`]. `IsSegmentLine` returns an
//!   `SmStatus` through its `SmBoolean` when an evaluation fails (`SER`); the port
//!   returns the error. Its sample count is bounded by [`MAX_SEGMENT_SAMPLES`]
//!   (`InvalidInput` above it, checked only where upstream starts sampling): upstream
//!   evaluates any count, so an absurd one spins for hours.
//! - **Join ends** (`ULONG` 0 = start, 1 = end) are `bool`s (`true` = end), the
//!   `TrimGap` mode (`int` 0, 1, 2) is [`GapFix`] (upstream treats any other value as
//!   0) and its `int` result a `bool`.
//! - **Join in place.** `JoinWith` hands `this` and the other curve to
//!   `CreateByJoining`, which may elevate or flatten them in place; the port moves both
//!   into the segment slice and back, so the other curve sees the same edits.
//! - **Ignored statuses (WR-663).** Where upstream ignores a status (the `TrimGap`
//!   evaluations, extensions, trims and control point edits,
//!   `SubdivideAtDiscontinuity`'s trims, `HasInternalPole`'s knots, `AssertValid`'s
//!   evaluations, bounding box and `GlobalPropertyAnalysis`) and reads unset values, the
//!   port answers as the fork (tangency-labs/smlib 8843967): `TrimGap` returns `false`
//!   (gap not fixed) at the first of those that fails, `SubdivideAtDiscontinuity` passes
//!   a failed trim on, `HasInternalPole` returns `false` when its knots cannot be read,
//!   and `AssertValid` fails tests 5/6 when a derivative at an interior knot of
//!   multiplicity `p` cannot be evaluated (`value` `SM_UNDEF_DOUBLE`), fails tests
//!   11/12 or 13/14 (`value` `SM_UNDEF_DOUBLE`) when the bounding box or
//!   `GlobalPropertyAnalysis` fails, and fails tests 11/12 (`value` `SM_UNDEF_DOUBLE`)
//!   when a derivative at a first-derivative solution cannot be evaluated.
//!   [`SolidError::Unported`] is always passed on.
//! - **A UV trim's corner.** Not upstream: `AssertValid` test 7 on a UV trim of a face
//!   (a curve checked on its surface) reads the turn at a knot on the trim's image, each
//!   tangent mapped by the surface's first derivatives on the side its piece lies on
//!   ([`trim_turn_on_surface`]). Where the trim crosses a knot line across which the
//!   surface is only `C0` in its parameters, the trim of a smooth curve turns a corner
//!   and its image does not; anywhere else the image turns as the trim does.
//! - **Crashes.** Where upstream dereferences a `NULL` (a curve without NURB in
//!   `GetControlPoint` / `IsSegmentLine`, an extension `TrimGap` did not make, an
//!   unclamped knot vector indexing before the control points in `HasInternalPole`)
//!   the port returns `SM_ERR` or `InvalidInput`. `GetControlPoint` of a curve of
//!   dimension 1 is `InvalidInput` (see `GetControlPointsExpert` in `p2`).
//! - **`AssertValid`.** The report list is an [`AssertArray`]; `this` is identified by
//!   the caller's [`ObjectKey`]. Only `SM_LEVEL_GIVEN` changes anything without
//!   `SM_DEBUG_CODE` (it skips the base class checks), so the level is the
//!   `level_given` flag; the walk flag and test requests are unused upstream and
//!   dropped. `MakeNurb` cannot make a NURB for a plain B-spline, so the method takes
//!   `&self`. `SM_ASSERT_SET_VALUE` / `SM_ASSERT_SET_OWNER_PARAM` after a report are
//!   applied to the new report before it is added (the same result: they only touch
//!   a report that was added, and report equality ignores those fields). `WARN`
//!   messages are not ported.
//!   Not upstream (WR-668, the fork's tangency-labs/smlib ecf1963, replayed patch for
//!   patch as 6ca3405 in tangency-labs/smlib#76; the default since its flag was
//!   retired): at a zero-speed tangent end of an edge's curve or
//!   trim, test 3 passes over the coincident first control points and tests 13/14
//!   pass over a radius below the tolerance within the end's growth stretch. The fork
//!   reads the curve's edge (`GetEdge`, `GetEdgeuse()->GetEdge()`); a Rust curve has
//!   none, so the edge checks pass an `EdgeEnds` context in
//!   ([`BSplineCurve::assert_valid_on_edge`]). The fork takes the smallest radius
//!   solution (its loop from cc4289d); the port keeps WR-382's first solution and
//!   takes the first one not passed over.
//!   Not upstream (WR-560 extended): test 13 of a UV trim measured on its surface also
//!   passes over a solution below the tolerance where the trim's image on the surface,
//!   `S(c(t))`, is proved by a rounded-interval bound on its composed coefficients to have a radius of at least
//!   the tolerance over the whole trim, its zero-speed end stretches (WR-668) to at least
//!   half the growth line they stand for at each dyadic piece's near edge, out to a sliver
//!   at each end (one polynomial piece, capped at the first knot) whose UV extent is
//!   certified to be at the trim's own rounding (`stretch_clears_on_surface`)
//!   ([`crate::nurbs::b_spline_curve::trim_image`]; at most 4096 pieces, each halved at
//!   most 64 times, per call, no recursion): the constant metric WR-560 maps the trim by is exact only on a
//!   plane, and near a pole the exact trim of a smooth curve turns sharply in (u, v).
//!   Not upstream (WR-560 extended, tangency-labs/solidcraft#23062): test 11 of a UV
//!   trim measured on its surface passes over a solution below the tolerance where the
//!   trim's image `S(c(t))` is proved by the same kind of bound
//!   ([`crate::nurbs::b_spline_curve::trim_image::speed_clears_on_surface`]) to move at
//!   least the tolerance on the surface (the mapped box over the parameter range over
//!   10000) over the whole trim. In raw (u, v) a trim along a parameter whose unit step
//!   is long on the surface reads as nearly stopped. The search, the solutions and what
//!   is reported are upstream's; the fork maps tests 13 and 15 only.
//! - **Back-edges.** `HasInternalPole` calls `IsDegenerate` (`p2`); `IsSegmentLine`,
//!   `IsOnPlane` and `JoinWith` test `IsKindOf(SmLine_TYPE)` (false for a
//!   `BSplineCurve`; a line is a [`crate::curve::line::Line`], whose `JoinWith`
//!   overrides this one) and `JoinWith` measures `SmCurve::ApproximateLength` without
//!   a gap tolerance; `SubdivideAtDiscontinuity` calls `CalculateContinuities`
//!   (`SmCurve::EvaluateContinuity`);
//!   `TrimGap` intersects with `SmCurve::GlobalCurveIntersect` (`curve.curve_p8`,
//!   whose status upstream ignores: a failure finds no intersection here, upstream
//!   keeps the solutions found before it); `AssertValid` calls
//!   `SmCurve::GlobalPropertyAnalysis` (`curve.curve_p7`); its
//!   `SmCurve::AssertValid` is [`crate::curve::curve::p4::assert_valid_base`] for a
//!   curve without owner. Those calls return
//!   [`SolidError::Unported`] until the units are ported. `SmTol::IsDegenerate(this)`
//!   (unit `geom.tol`, which does not port the object dispatch) is computed locally for
//!   a curve without edge: `IsDegenerate` at twice the system zone tolerance, so
//!   `AssertValid` takes the [`Kernel`]; `SmCurve::IsAnalytic` / `IsBounded` are the
//!   base `FALSE` / `TRUE`.

use crate::curve::curve::p2::{Curve, CurvePropertyType};
use crate::curve::curve::p7::{PropertyAnalysis, PropertyAnalysisOptions};
use crate::curve::curve::p8::CurveIntersectOptions;
use crate::error::nurbs::BSplineFailure;
use crate::error::{ignored, Result, SolidError};
use crate::geom::assert_array::{labels, AssertArray, AssertReport, ObjectKey, ReportSpec};
use crate::geom::axis2_placement::Axis2Placement;
use crate::geom::extent1d::Extent1d;
use crate::geom::extent2d::Extent2d;
use crate::geom::geom_utility::p1::{
    line_closest_point, line_point_distance, plane_point_distance, point_project_to_plane,
    segment_point_distance,
};
use crate::geom::geom_utility::p2::ContinuityType;
use crate::geom::solution_array::{ObjectKind, SolutionEnd, SolutionObject, SolutionType};
use crate::geom::tol::{
    is_zero_to_tol, tol3d, xsect_tol_3d_from_zones, zone_tol_3d, SmallTopoType, ZONE_TOL_3D,
};
use crate::geom::vector2d::{Point2, Vec2};
use crate::geom::vector3d::{Point3, Vec3};
use crate::kernel::Kernel;
use crate::math::det;
use crate::math::{max2, max3, min2, BIG_DOUBLE, EFF_ZERO, EFF_ZERO_SQRT, PI, UNDEF_DOUBLE};
use crate::nurbs::b_spline_curve::analysis::analysis_key;
use crate::nurbs::b_spline_curve::p1::BSplineCurve;
use crate::nurbs::b_spline_curve::p2::{BoundingBoxRequest, ControlPointForm};
use crate::nurbs::b_spline_curve::trim_image::{
    radius_clears_on_surface, sliver_within, speed_clears_on_surface,
};
use crate::nurbs::b_spline_curve_n_lib::TrimMode;
use crate::nurbs::geom::dist_cpt_cpt;
use crate::nurbs::nurbs_crv::to_euclid;
use crate::surface::surface::Surface;

/// `SmLine_TYPE` (`CURV_BASE_TYPE + 10`).
const LINE_TYPE: i64 = BSplineCurve::TYPE - 33 + 10;

/// Largest sample count [`BSplineCurve::is_segment_line`] accepts (a port bound,
/// far above upstream's callers; upstream evaluates any count).
pub const MAX_SEGMENT_SAMPLES: u64 = 1 << 20;

/// Cosine of `SM_CONTINUITY_ANGLE` (1 degree), as written in `AssertValid`.
pub(crate) const COSINE_TOL: f64 = 0.999_847_695_156_391_3;

const OP_SCALE: &str = "nurbs::b_spline_curve::p3::BSplineCurve::create_by_scale_trans_rot";
const OP_POLE: &str = "nurbs::b_spline_curve::p3::BSplineCurve::has_internal_pole";
const OP_SEG: &str = "nurbs::b_spline_curve::p3::BSplineCurve::is_segment_line";
const OP_CP: &str = "nurbs::b_spline_curve::p3::BSplineCurve::control_point";
const OP_JOIN: &str = "nurbs::b_spline_curve::p3::BSplineCurve::join_with";
const OP_SUBDIV: &str = "nurbs::b_spline_curve::p3::BSplineCurve::subdivide_at_discontinuity";
const OP_GAP: &str = "nurbs::b_spline_curve::p3::BSplineCurve::trim_gap";
const OP_ASSERT: &str = "nurbs::b_spline_curve::p3::BSplineCurve::assert_valid";

/// The outputs of [`BSplineCurve::is_segment_line`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SegmentLine {
    /// The `SmBoolean` result: the segment is a line.
    pub is_line: bool,
    /// The curve start point and chord (`rLinePointArg`, `rLineVectorArg`), when
    /// upstream sets them (also for a short chord whose midpoint coincides with the
    /// ends, which is not reported as a line).
    pub line: Option<(Point3, Vec3)>,
}

/// The outputs of [`BSplineCurve::is_on_plane`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OnPlane {
    /// All curve points are within the tolerance of the plane (`rbIsOnPlaneArg`).
    pub on_plane: bool,
    /// The largest distance of the end, middle and control points to the plane
    /// (`rdMaxDistToPlaneArg`); `None` when a sample point is off the plane (upstream
    /// leaves it unset).
    pub max_dist: Option<f64>,
}

/// Which end points [`BSplineCurve::trim_gap`] moves (`CrvToFix`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GapFix {
    /// `0`: both curves to the midpoint of the extended curves' intersection ends.
    Both = 0,
    /// `1`: both curves to this curve's initial end point.
    ToThis = 1,
    /// `2`: both curves to the other curve's initial end point.
    ToOther = 2,
}

// ---- back-edges -------------------------------------------------------------------

/// `SmCurve::ApproximateLength` of `curve` over `interval` with `samples` samples.
fn approximate_length(
    k: &Kernel,
    curve: &BSplineCurve,
    interval: &Extent1d,
    samples: usize,
) -> Result<f64> {
    Ok(crate::curve::curve::p2::approximate_length(k, curve, interval, samples, false)?.0)
}

/// A curve of [`global_curve_intersect`] in its solutions (`0`: the first curve, `1`:
/// the second, `2` / `3`: their analytic replacements) and the natural interval of
/// the curve (upstream's objects are the curves, whose natural intervals
/// `IdenticalSolutions` reads).
#[derive(Debug, Clone, Copy, PartialEq)]
struct GapCurve(u8, Extent1d);

impl SolutionObject for GapCurve {
    fn kind(&self) -> ObjectKind {
        ObjectKind::Curve
    }

    fn natural_interval(&self) -> Option<Extent1d> {
        Some(self.1)
    }
}

/// `SmCurve::GlobalCurveIntersect` of `curve0` over `ivl0` with `curve1` over `ivl1`
/// at tolerance `tol`: the solutions' types, start ends and end ends. The status is ignored
/// upstream: a failed intersection gives no solutions here (upstream keeps those found
/// before the failure); [`SolidError::Unported`] is passed on.
fn global_curve_intersect(
    k: &Kernel,
    curve0: &BSplineCurve,
    ivl0: &Extent1d,
    curve1: &BSplineCurve,
    ivl1: &Extent1d,
    tol: f64,
) -> Result<Vec<(SolutionType, SolutionEnd, SolutionEnd)>> {
    let c0 = Curve::from(curve0.clone());
    let c1 = Curve::from(curve1.clone());
    let opts = CurveIntersectOptions {
        skip_global_coincidence_check: false,
        handles: [
            Some(GapCurve(0, c0.natural_interval())),
            Some(GapCurve(1, c1.natural_interval())),
        ],
        analytic_handles: [
            Some(GapCurve(2, c0.natural_interval())),
            Some(GapCurve(3, c1.natural_interval())),
        ],
    };
    let found = ignored(c0.global_curve_intersect(k, ivl0, &c1, ivl1, tol, &opts))?;
    Ok(found.map_or_else(Vec::new, |sols| {
        sols.as_slice()
            .iter()
            .map(|s| (s.solution_type, s.start, s.end))
            .collect()
    }))
}

/// What the intersection step of [`BSplineCurve::trim_gap`]
/// ([`BSplineCurve::trim_gap_intersection`]) found.
#[derive(Debug)]
pub enum GapIntersection {
    /// The closest ends are farther apart than `d_min` (`trim_gap` returns `false`).
    TooLarge,
    /// The closest ends are within `SM_EFF_ZERO` squared: no gap (`trim_gap` returns
    /// `true`).
    NoGap,
    /// An evaluation or extension failed (`trim_gap` returns `false`).
    Failed,
    /// The extended curves and their intersection.
    Intersected(Box<GapCurves>),
}

/// The extended curves of [`BSplineCurve::trim_gap`] and their intersection.
#[derive(Debug)]
pub struct GapCurves {
    /// This curve and the other, each extended past its end at the gap.
    pub curves: [BSplineCurve; 2],
    /// The intersection tolerance: five times the squared gap, as upstream.
    pub tolerance: f64,
    /// The solutions of the intersection: type, start and end (a range's end; a point
    /// solution's end is unset).
    pub solutions: Vec<(SolutionType, SolutionEnd, SolutionEnd)>,
    /// Per curve, whether the gap is at its start, and whether at its end.
    pub ends: [[bool; 2]; 2],
    /// Per curve, its start and end points before the extension.
    pub end_points: [[Point3; 2]; 2],
}

/// The property `SmCurve::GlobalPropertyAnalysis` minimizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CurveProperty {
    /// `SM_CP_MINIMIZE_FIRST_DERIVATIVE`.
    MinimizeFirstDerivative,
    /// `SM_CP_MINIMIZE_RADIUS_OF_CURVATURE`.
    MinimizeRadiusOfCurvature,
}

const BOUNDED_CURVE_TOL_DIVISOR: f64 = 10_000.0;

/// The speed tolerance and solution spacing for a bounded curve with bounding-box
/// diagonal `size_xyz` and parameter span `size_t`. The speed tolerance is a
/// ten-thousandth of its average speed. The spacing is its size over at least 20.
pub(crate) fn bounded_scale(size_xyz: f64, size_t: f64) -> (f64, f64) {
    (
        (size_xyz / size_t) / BOUNDED_CURVE_TOL_DIVISOR,
        size_xyz / max2(20., size_t),
    )
}

/// Size a curvature radius by the box diagonal over at most one parameter unit.
/// The entire box gives the length scale when the curve's span is shorter.
fn bounded_radius_tol(size_xyz: f64, size_t: f64) -> f64 {
    (size_xyz / size_t.max(1.0)) / BOUNDED_CURVE_TOL_DIVISOR
}

/// Where [`BSplineCurve::split_sharp_ends`] finds a radius below its splitting threshold.
#[derive(Debug, Clone, Copy, PartialEq)]
enum SmallRadius {
    /// Nowhere: the test passes.
    Nowhere,
    /// At the start (`0`) or the end (`1`) of the natural interval.
    End(usize),
    /// Inside the curve, or the curve cannot be sized or searched.
    Elsewhere,
}

/// The most cuts [`BSplineCurve::split_sharp_ends`] makes at the ends of one curve: a bound
/// on its work (as many as a double's interval halves towards its end), past which the
/// curve is used as given.
const SHARP_END_CUTS: usize = 53;

/// The analysed curve in the solutions of [`global_property_analysis`] (unread).
#[derive(Debug, Clone, Copy, PartialEq)]
struct SelfCurve;

impl SolutionObject for SelfCurve {
    fn kind(&self) -> ObjectKind {
        ObjectKind::Curve
    }
}

/// `SmCurve::GlobalPropertyAnalysis` of `curve` over `domain` (no extra arguments) with
/// minimum separation `min_sep`: whether the call returned `SM_SUCCESS` and the
/// solutions' start ends (including any partial solutions found before a failure, as
/// upstream's `rSolutionArray`); [`SolidError::Unported`] and
/// [`SolidError::Cancelled`] are passed on.
///
/// Not upstream (#2568): with `Kernel::memoize_curve_caches`, the result is kept in the
/// kernel's [`AnalysisMemo`](crate::nurbs::b_spline_curve::analysis::AnalysisMemo) by the
/// exact content of its inputs (the curve, the interval, the property, the separation,
/// the kernel's tolerances and fixes), and a curve analysed before gets its result again.
fn global_property_analysis(
    k: &Kernel,
    curve: &BSplineCurve,
    domain: &Extent1d,
    property: CurveProperty,
    min_sep: f64,
) -> Result<(bool, Vec<SolutionEnd>)> {
    let key = if k.memoize_curve_caches {
        analysis_key(
            curve,
            domain.min(),
            domain.max(),
            property as u64,
            min_sep,
            &analysis_settings(k),
        )
    } else {
        None
    };
    if let Some(key) = &key {
        if let Some(hit) = k
            .caches
            .curve_analysis
            .lock()
            .ok()
            .and_then(|memo| memo.get(key))
        {
            return Ok((*hit).clone());
        }
    }
    let result = global_property_analysis_run(k, curve, domain, property, min_sep)?;
    if let (Some(key), Ok(mut memo)) = (key, k.caches.curve_analysis.lock()) {
        memo.insert(key, result.clone());
    }
    Ok(result)
}

/// The kernel settings an analysis depends on, for [`analysis_key`]: every field of
/// [`crate::kernel::Tolerances`] bit for bit (destructuring exhaustively so new fields
/// cannot be missed) plus [`crate::kernel::UpstreamFixes`] packed as a bitmask.
fn analysis_settings(k: &Kernel) -> Vec<u64> {
    let crate::kernel::Tolerances {
        zone_tol_3d,
        xsect_tol_3d,
        approx_tol_3d,
        ang_tol_deg,
        tol_gap_gain,
        model_size_estimate,
        large_small_size_ratio,
    } = k.tolerances;
    let mut settings = Vec::new();
    let _ = settings.try_reserve(9);
    settings.extend_from_slice(&[
        zone_tol_3d.to_bits(),
        xsect_tol_3d.to_bits(),
        approx_tol_3d.to_bits(),
        ang_tol_deg.to_bits(),
        tol_gap_gain.to_bits(),
        model_size_estimate.to_bits(),
        large_small_size_ratio.to_bits(),
    ]);
    let mut word = 0u64;
    let mut bit = 0u32;
    for (_, on) in k.fixes.flags() {
        if on {
            word |= 1u64 << bit;
        }
        bit += 1;
        if bit == 64 {
            settings.push(word);
            word = 0;
            bit = 0;
        }
    }
    if bit > 0 {
        settings.push(word);
    }
    settings
}

/// Exact minimum first-derivative speed over a clamped, non-rational, strictly increasing
/// degree-1 B-spline curve over its full natural domain `domain` (not upstream).
///
/// On every span `[u_i, u_{i+1}]` of such a curve, `C'(t) = (P_i - P_{i-1}) / (u_{i+1} - u_i)`
/// is constant and `C''(t) == 0 == C'''(t)`. Returns `Some(min_speed)` only when every span
/// has finite positive parameter length `> EFF_ZERO`, finite non-zero speed `>= EFF_ZERO`,
/// finite positive `speed^3`, and finite `speed^2 < BIG_DOUBLE` so `GlobalPropertyAnalysis`
/// cannot fail and `MinimizeRadiusOfCurvature` yields no solutions.
#[allow(clippy::float_cmp)] // exact bit equality of clamped knots and equal weights
fn linear_bspline_min_speed(curve: &BSplineCurve, domain: &Extent1d) -> Option<f64> {
    let cur = curve.nurb.as_ref()?;
    if cur.degree() != 1 {
        return None;
    }
    let cpts = cur.cpts();
    let knots = cur.knots();
    let n_cpts = cpts.len();
    if n_cpts < 2 || knots.len() != n_cpts + 2 {
        return None;
    }
    let u0 = *knots.first()?;
    let u1 = *knots.get(1)?;
    let un = *knots.get(n_cpts)?;
    let un1 = *knots.get(n_cpts + 1)?;
    if !u0.is_finite()
        || !un.is_finite()
        || u0 != u1
        || un != un1
        || u0 != domain.min()
        || un != domain.max()
    {
        return None;
    }
    let w0 = cpts.first()?.w;
    if !w0.is_finite() || w0 <= 0.0 {
        return None;
    }
    for c in cpts {
        if c.w != w0 || !c.x.is_finite() || !c.y.is_finite() || !c.z.is_finite() {
            return None;
        }
    }
    let mut min_speed = f64::INFINITY;
    for i in 0..(n_cpts - 1) {
        let ta = *knots.get(i + 1)?;
        let tb = *knots.get(i + 2)?;
        if !ta.is_finite() || !tb.is_finite() || tb <= ta {
            return None;
        }
        let dt = tb - ta;
        if !dt.is_finite() || dt <= EFF_ZERO {
            return None;
        }
        let p0 = to_euclid(*cpts.get(i)?);
        let p1 = to_euclid(*cpts.get(i + 1)?);
        let d = (p1 - p0) / dt;
        let speed_sq = d.dot(d);
        let speed = speed_sq.sqrt();
        let speed3 = speed * speed * speed;
        if !speed.is_finite()
            || !speed_sq.is_finite()
            || !speed3.is_finite()
            || speed < EFF_ZERO
            || speed3 <= 0.0
            || speed_sq >= BIG_DOUBLE
        {
            return None;
        }
        min_speed = min_speed.min(speed);
    }
    min_speed.is_finite().then_some(min_speed)
}

/// [`global_property_analysis`] without the memo.
fn global_property_analysis_run(
    k: &Kernel,
    curve: &BSplineCurve,
    domain: &Extent1d,
    property: CurveProperty,
    min_sep: f64,
) -> Result<(bool, Vec<SolutionEnd>)> {
    crate::profile::profile_scope!(k, "nurbs::b_spline_curve::property_analysis");
    let property = match property {
        CurveProperty::MinimizeFirstDerivative => CurvePropertyType::MinimizeFirstDerivative,
        CurveProperty::MinimizeRadiusOfCurvature => CurvePropertyType::MinimizeRadiusOfCurvature,
    };
    let crv = Curve::from(curve.clone());
    let opts: PropertyAnalysisOptions<'_, SelfCurve> = PropertyAnalysisOptions::default();
    let mut out = PropertyAnalysis {
        solutions: crate::geom::solution_array::SolutionArray::new(),
        comb_points: Vec::new(),
        comb_vecs: Vec::new(),
    };
    let ok =
        ignored(crv.global_property_analysis_into(k, domain, property, min_sep, &opts, &mut out))?
            .is_some();
    let sols = out.solutions.as_slice().iter().map(|s| s.start).collect();
    Ok((ok, sols))
}

/// `SmCurve::AssertValid(pAList, eTestLevel, SM_NO_WALK, pTestRequests)` of `curve`
/// (reporting for `key`); a B-spline here has no owner.
fn curve_assert_valid(
    curve: &BSplineCurve,
    list: Option<&mut AssertArray>,
    key: ObjectKey,
) -> Result<bool> {
    crate::curve::curve::p4::assert_valid_base(
        None,
        curve.dim(),
        "SmBSplineCurve",
        list,
        false,
        key,
    )
}

/// `SmTol::IsDegenerate(const SmObject*)` of `curve` (its `SmCurve_TYPE` branch,
/// computed here): `IsDegenerate` at the intersection tolerance of two zone
/// tolerances of the curve, where a curve without edge (a B-spline here has no owner)
/// has the system zone tolerance (`SmTol::GetZoneTol3d(const SmObject*)`).
fn tol_is_degenerate(k: &Kernel, is_degenerate: &dyn Fn(f64) -> Result<bool>) -> Result<bool> {
    let zone = zone_tol_3d(k, SmallTopoType::NormalSize);
    let xsect = xsect_tol_3d_from_zones(k, zone, zone);
    is_degenerate(xsect)
}

/// The virtual methods of a class derived from `SmBSplineCurve` that
/// `SmBSplineCurve::AssertValid` calls on `this`.
pub(crate) struct DerivedOverrides<'a> {
    /// `GetDegree` (`None`: the NURB's degree, the base method).
    pub degree: Option<usize>,
    /// `IsAnalytic`.
    pub analytic: bool,
    /// `IsBounded`.
    pub bounded: bool,
    /// `IsDegenerate(tol)` over the natural interval.
    pub is_degenerate: &'a dyn Fn(f64) -> Result<bool>,
    /// Not upstream: the surface of the face whose UV trim this curve is
    /// (`GetEdgeuse()->GetFace()->GetSurface()`), WR-560; `None` for any other curve.
    pub trim_surface: Option<&'a Surface>,
    /// Not upstream: the edge this curve is the 3D curve or a UV trim of
    /// (`GetEdge()`, `GetEdgeuse()->GetEdge()`), read for WR-668's zero-speed tangent
    /// ends; `None` for a curve on no edge.
    pub edge_ends: Option<&'a EdgeEnds>,
}

/// Not upstream (fork tangency-labs/smlib ecf1963, WR-668, opt-in): what the fork's
/// `sm_IsZeroSpeedTangentEnd` reads from a curve's edge, which a Rust curve does not
/// point back to. The edge check and edge-use check build it from the edge before
/// checking its curve or a UV trim of it ([`DerivedOverrides::edge_ends`]).
#[derive(Debug, Clone)]
pub(crate) struct EdgeEnds {
    /// The edge's interval (`pEdge->GetInterval()`).
    pub interval: Extent1d,
    /// At the edge's start (`[0]`) and end (`[1]`) parameter: whether at least two
    /// faces of the edge's uses have their normals, at their UV trims' points there,
    /// parallel to the first one's within `SM_CONTINUITY_ANGLE` (`false` where an
    /// evaluation fails, as the fork; an [`SolidError::Unported`] is kept and passed on
    /// only when the end is consulted).
    pub faces_tangent: [Result<bool>; 2],
    /// Not in the fork (tangency-labs/solidcraft#26442): whether a face of the edge's
    /// uses lies on a plane, excluding edges supported entirely by multiple planes
    /// (whose intersection is a line; coplanar faces use `faces_tangent`).
    pub bounds_plane: bool,
}

/// Whether end `end` (0: the start, 1: the end) of `curve` is a zero-speed tangent
/// end (the fork's `sm_IsZeroSpeedTangentEnd`, WR-668): its two end control points
/// coincide to `scaled_zero` and its second derivative there does not vanish, and
/// the end is a vertex of its edge at which the edge's faces are tangent.
///
/// Not in the fork (tangency-labs/solidcraft#26442): at a vertex of an edge that bounds
/// a planar outline ([`EdgeEnds::bounds_plane`]), except at an intersection of
/// planes, whatever the angle between its faces. A
/// planar outline drawn with cubics whose handle on a shared point is collapsed (as
/// fonts draw letters) has that point for a zero-speed end, and no polynomial or
/// rational curve traces the same points with a non-zero speed there: near the end the
/// curve is `P + 3 u^2 a + u^3 b` (`u` the parameter's distance from the end), its
/// tangent `a` (the second derivative's direction, which must not vanish) and its
/// radius of curvature growing as `u`, so as the square root of the arc length, where
/// a regular curve's radius tends to a positive limit. The exact outline is the
/// planar face's boundary; the radius test still reads it past the stretch that growth
/// puts below the tolerance ([`zero_speed_radius_stretch`]), and a curve whose second
/// derivative vanishes there as well (coincident points that stop the curve) stays a
/// fault.
///
/// # Errors
///
/// A [`SolidError::Unported`] of the edge's face evaluations.
pub(crate) fn is_zero_speed_tangent_end(
    curve: &BSplineCurve,
    end: usize,
    scaled_zero: f64,
    edge_ends: Option<&EdgeEnds>,
) -> Result<bool> {
    let Some(cur) = curve.nurb.as_ref() else {
        return Ok(false);
    };
    if cur.n() < 2 {
        return Ok(false);
    }
    let n = cur.n();
    let (i_end, i_next) = if end == 0 { (0, 1) } else { (n, n - 1) };
    let pw = cur.cpts();
    let (Some(&p_end), Some(&p_next)) = (pw.get(i_end), pw.get(i_next)) else {
        return Ok(false);
    };
    let cpt_dist = dist_cpt_cpt(p_end, p_next);
    if !is_zero_to_tol(cpt_dist, scaled_zero) {
        return Ok(false);
    }

    // the second derivative there (`sPV[2].Length() <= dScaledZero` refuses the end, so
    // a NaN length does not)
    let ivl = curve.natural_interval();
    let param = if end == 0 { ivl.min() } else { ivl.max() };
    match curve.evaluate(param, 2, end == 0, false) {
        Ok(pv) => match pv.get(2).map(|d2| d2.length().partial_cmp(&scaled_zero)) {
            Some(Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal)) | None => {
                return Ok(false);
            }
            Some(_) => {}
        },
        Err(e) if e.is_unported_or_cancelled() => return Err(e),
        Err(_) => return Ok(false),
    }

    // the end is a vertex of the curve's edge
    let Some(edge) = edge_ends else {
        return Ok(false);
    };
    let edge_end = if end == 0 {
        edge.interval.min()
    } else {
        edge.interval.max()
    };
    if (edge_end - param).abs() > EFF_ZERO * (1.0 + ivl.length()) {
        return Ok(false);
    }

    // A planar boundary permits zero speed; UV radius exemptions still require a surface certificate.
    if edge.bounds_plane {
        return Ok(true);
    }

    // the edge's faces tangent there
    match edge.faces_tangent.get(end) {
        Some(Ok(t)) => Ok(*t),
        Some(Err(e)) => Err(e.clone()),
        None => Ok(false),
    }
}

/// The stretch from a zero-speed end `end` (0: the start, 1: the end) of `curve`
/// within which its radius of curvature is below `radius_tol` by its growth there,
/// `r = rate |t - t_end|`, `rate = 2 |C''|^3 / |C'' x C'''|` (the fork's
/// `sm_ZeroSpeedRadiusStretch`, WR-668): `radius_tol / rate`. `None` when the radius
/// does not grow so: `C'' x C'''` vanishes at the end, the stretch is not shorter
/// than the curve, or at the stretch's far end the radius is off `radius_tol` by more
/// than half of it.
///
/// Not upstream (#17744): the curve is read with the end's control point subtracted from
/// every control point (the same curve, moved). At the stretch's far end `C' x C''` is
/// about `|C'' x C'''| t² / 2`; read at the curve's own coordinates, `C'` carries their
/// rounding times the basis' derivatives, which swamps it where the stretch is short (a
/// G3 round's end rib 40 mm from the origin, stretch 1.9e-6: about 7e-13 against 1e-12).
///
/// # Errors
///
/// A [`SolidError::Unported`] of the evaluations (none for a B-spline).
fn zero_speed_radius_stretch(
    curve: &BSplineCurve,
    end: usize,
    radius_tol: f64,
) -> Result<Option<f64>> {
    let mut local = curve.clone();
    if let Some(cur) = local.nurb.as_mut() {
        let i = if end == 0 { 0 } else { cur.n() };
        if let Some(o) = cur.cpts().get(i).map(|p| p.to_euclid()) {
            for pw in cur.cpts_mut() {
                *pw = pw.translate(-o);
            }
        }
    }
    let curve = &local;
    let ivl = curve.natural_interval();
    let param = if end == 0 { ivl.min() } else { ivl.max() };
    let pv = match curve.evaluate(param, 3, end == 0, false) {
        Ok(pv) => pv,
        Err(e) if e.is_unported_or_cancelled() => return Err(e),
        Err(_) => return Ok(None),
    };
    let (Some(&d2), Some(&d3)) = (pv.get(2), pv.get(3)) else {
        return Ok(None);
    };
    let cross = d2.cross(d3).length();
    let d2_len = d2.length();
    if cross <= EFF_ZERO * d2_len * d2_len {
        return Ok(None);
    }
    let stretch = radius_tol * cross / (2.0 * d2_len * d2_len * d2_len);
    // (`!(stretch < length)`: a NaN stretch is no stretch)
    if stretch.partial_cmp(&ivl.length()) != Some(std::cmp::Ordering::Less) {
        return Ok(None);
    }
    let at_param = if end == 0 {
        param + stretch
    } else {
        param - stretch
    };
    let at = match curve.evaluate(at_param, 2, true, false) {
        Ok(at) => at,
        Err(e) if e.is_unported_or_cancelled() => return Err(e),
        Err(_) => return Ok(None),
    };
    let (Some(&a1), Some(&a2)) = (at.get(1), at.get(2)) else {
        return Ok(None);
    };
    let speed = a1.length();
    let at_cross = a1.cross(a2).length();
    if at_cross.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
        return Ok(None);
    }
    if (speed * speed * speed / at_cross - radius_tol).abs() > 0.5 * radius_tol {
        return Ok(None);
    }
    Ok(Some(stretch))
}

/// The most dyadic pieces [`stretch_clears_on_surface`] certifies a zero-speed stretch in:
/// out to `2^-52` of the stretch from its end.
const STRETCH_PIECES: i32 = 52;

/// The UV extent, in units of `ε` times the trim's largest control point, that the sliver
/// [`stretch_clears_on_surface`] leaves to a certified extent bound instead of the radius
/// bound may have: the radius enclosure's coefficients carry absolute widths of a few
/// `ε |P|` (the trim's own rounding), and a piece whose image shrinks to that cannot clear.
const STRETCH_SLIVER_ULPS: f64 = 1024.0;

/// Not upstream: whether the image on `surface` of the trim `trim` has, over the
/// zero-speed stretch of length `stretch` at its end `end` (0: the start, 1: the end of
/// `domain`), a radius of curvature of at least half the growth line WR-668 reads there,
/// `r >= (radius_tol / stretch) |t - t_end| / 2`, at each piece's near edge (below),
/// except within a sliver at the end whose extent is certified at the trim's rounding.
///
/// **The sliver.** It runs from the end out to `cut`, the largest of
/// - `ulp(t_end)` and `stretch 2^-52`: nearer the end, the pieces would round onto the
///   end itself;
/// - the parameter length over which the trim `c` covers a UV length of `L / 4`,
///   `L = STRETCH_SLIVER_ULPS ε |P|_max`, to second order (`|c'| t + |c''| t² / 2 = L / 4`
///   at the end). The radius enclosure's coefficients carry absolute widths of a few
///   `ε |P|`, so a piece whose image is that short cannot clear (MEASURED: on the cubic of
///   `a_genuine_zero_speed_end_clears_its_stretch`, pieces from about 1e-7 of the end
///   inward do not clear even an eighth of the line);
///
/// capped at the first knot from the end, so that the sliver is one polynomial piece (the
/// cap lets a stretch whose first knot lies inside the uncapped cut be certified at all:
/// `a_zero_speed_end_with_a_knot_inside_its_sliver_clears`). Its extent is then
/// certified: [`sliver_within`] bounds its UV diameter from all of its power coefficients
/// in rounded intervals, at most `L`, at the trim's own coordinate rounding; its 3D
/// diameter is bounded by that times an enclosure of the surface's Jacobian over the
/// sliver's UV box (so at most the image of the trim's coordinate rounding). Otherwise (for instance where `ulp(t_end)` binds and the trim moves farther
/// than `L` within it) the stretch is not certified. Within the sliver the radius vanishes
/// with the speed, and no positive tolerance can clear it; that an image at the image of
/// the trim's own rounding holds no corner the trim could represent is ARGUED.
///
/// **The pieces.** From `cut` out, the stretch is cut into the dyadic pieces at
/// `stretch 2^-(j+1)` to `stretch 2^-j` from the end, the last one's near edge at `cut`
/// (at most [`STRETCH_PIECES`] of them). On each, [`radius_clears_on_surface`] must clear
/// half the growth line's value at the piece's near edge (`radius_tol 2^-(j+2)` on a whole
/// dyadic piece; a quarter of the line's value at its far edge). This is a proposed
/// DEFINITION of the defect inside a zero-speed stretch (the maintainer's decision): a
/// radius below that is reported (`a_radius_below_half_the_growth_line_is_reported`: 0.4
/// times the line). A genuine zero-speed end has its radius on the line to first order, so the full line would leave
/// it no margin at the near edges. It is looser than WR-668's own check, which accepts the
/// radius at the stretch's far end within half the tolerance of the line (at least
/// `radius_tol / 2` there), where the outermost piece asks for `radius_tol / 4`.
///
/// `false` at the first piece that does not clear, for a sliver that is not certified,
/// and for a stretch that is not finite and positive or an end that is not finite.
///
/// # Errors
///
/// Those of [`radius_clears_on_surface`] and [`sliver_within`].
fn stretch_clears_on_surface(
    k: &Kernel,
    trim: &BSplineCurve,
    surface: &Surface,
    domain: &Extent1d,
    end: usize,
    stretch: f64,
    radius_tol: f64,
) -> Result<bool> {
    stretch_clears(k, trim, Some(surface), domain, end, stretch, radius_tol)
}

fn stretch_clears(
    k: &Kernel,
    trim: &BSplineCurve,
    surface: Option<&Surface>,
    domain: &Extent1d,
    end: usize,
    stretch: f64,
    radius_tol: f64,
) -> Result<bool> {
    let t_end = if end == 0 { domain.min() } else { domain.max() };
    // the spacing of doubles above |t_end| (`next_up` is past the MSRV)
    let mag = t_end.abs();
    let ulp = f64::from_bits(mag.to_bits().saturating_add(1)) - mag;
    let Ok((points, _)) = trim.control_polygon() else {
        return Ok(false);
    };
    let p_max = points.iter().fold(0.0_f64, |m, p| m.max(p.length()));
    let (speed, accel) = match trim.evaluate(t_end, 2, end == 0, false) {
        Ok(d) => (
            d.get(1).map_or(f64::NAN, |a| a.length()),
            d.get(2).map_or(f64::NAN, |a| a.length()),
        ),
        Err(e) if e.is_unported_or_cancelled() => return Err(e),
        Err(_) => return Ok(false),
    };
    let Ok((knots, _)) = trim.knots(None) else {
        return Ok(false);
    };
    // the first knot from the end, inside the domain (the domain's other end if none)
    let knot = if end == 0 {
        knots
            .iter()
            .copied()
            .find(|&x| x > t_end && x < domain.max())
            .unwrap_or_else(|| domain.max())
    } else {
        knots
            .iter()
            .rev()
            .copied()
            .find(|&x| x < t_end && x > domain.min())
            .unwrap_or_else(|| domain.min())
    };
    let cap = (knot - t_end).abs();
    // the positive root of `|c''| t² / 2 + |c'| t = L / 4`, in the form that does not cancel
    let length = STRETCH_SLIVER_ULPS * f64::EPSILON * p_max;
    let quarter = 0.25 * length;
    let sliver = 2.0 * quarter / (speed + det::sqrt(speed * speed + 2.0 * accel * quarter));
    let wanted = max3(ulp, stretch * det::powi(2f64, -STRETCH_PIECES), sliver);
    // (written to accept: a NaN or infinite stretch, end, sliver or knot certifies nothing)
    let finite = stretch > 0.0
        && stretch.is_finite()
        && ulp.is_finite()
        && sliver.is_finite()
        && wanted.is_finite()
        && cap > 0.0
        && cap.is_finite();
    if !finite {
        return Ok(false);
    }
    let capped = wanted >= cap;
    let cut = if capped { cap } else { wanted };
    // the sliver's inner edge: the knot itself where the cap binds
    let edge = match (capped, end) {
        (true, _) => knot,
        (false, 0) => t_end + cut,
        (false, _) => t_end - cut,
    };
    let (slo, shi) = if end == 0 {
        (t_end, edge)
    } else {
        (edge, t_end)
    };
    if !match surface {
        Some(surface) => sliver_within(k, trim, surface, slo, shi, length)?,
        None => super::trim_image::sliver_within_space(k, trim, slo, shi, length)?,
    } {
        return Ok(false);
    }
    for j in 0..STRETCH_PIECES {
        let far = stretch * det::powi(2f64, -j);
        if far <= cut {
            break;
        }
        let dyadic = stretch * det::powi(2f64, -(j + 1));
        let last = dyadic <= cut;
        let near = if last { cut } else { dyadic };
        let (near_t, far_t) = match (last, end) {
            (true, 0) => (edge, t_end + far),
            (true, _) => (edge, t_end - far),
            (false, 0) => (t_end + near, t_end + far),
            (false, _) => (t_end - near, t_end - far),
        };
        let (lo, hi) = if end == 0 {
            (near_t, far_t)
        } else {
            (far_t, near_t)
        };
        let tol = radius_tol * (near / stretch) * 0.5;
        if !match surface {
            Some(surface) => radius_clears_on_surface(k, trim, surface, lo, hi, tol)?,
            None => super::trim_image::radius_clears_in_space(k, trim, lo, hi, tol)?,
        } {
            return Ok(false);
        }
        if last {
            break;
        }
    }
    Ok(true)
}

/// The first fundamental form `[E, F, G]` of `surface` at `uv`, its derivatives taken
/// on the given sides (the fork's `sm_FirstFundamentalForm`, as
/// `topology::brep::validation::pointers` has it for WR-406); `None` where the surface
/// cannot be evaluated.
fn first_fundamental_form(
    k: &Kernel,
    surface: &Surface,
    uv: Point2,
    u_from_left: bool,
    v_from_left: bool,
) -> Result<Option<[f64; 3]>> {
    match surface.evaluate_1st_derivatives(k, uv, u_from_left, v_from_left) {
        Ok((_, du, dv)) => Ok(Some([du.dot(du), du.dot(dv), dv.dot(dv)])),
        Err(e) if e.is_unported_or_cancelled() => Err(e),
        Err(_) => Ok(None),
    }
}

/// Whether a first fundamental form is positive definite: no direction of zero length
/// (not a singular point of its surface) (the fork's `sm_IsPositiveDefinite`).
fn is_positive_definite(efg: [f64; 3]) -> bool {
    efg[0] > 0.0 && efg[0] * efg[2] - efg[1] * efg[1] > 0.0
}

/// The map `(u, v) -> (a u + b v, c v)` that measures a UV trim's steps as lengths on
/// its face's surface (the fork's `sm_TrimMetric`, WR-560): `[a, b, c]`, the Cholesky
/// factor `L` of the surface's first fundamental form (`|L d|^2 = d.G.d`) at the
/// trim's middle, or at the centre of the surface's natural domain where the middle is
/// a singular point. `None` for a curve that is no UV trim of a face (`surface` `None`,
/// a dimension other than 2), an unbounded one, or one whose surface has no metric at
/// either point.
fn trim_metric(
    k: &Kernel,
    trim: &BSplineCurve,
    bounded: bool,
    surface: Option<&Surface>,
    domain: &Extent1d,
) -> Result<Option<[f64; 3]>> {
    let Some(surface) = surface.filter(|_| trim.dim == 2) else {
        return Ok(None);
    };
    if !bounded {
        return Ok(None);
    }
    let form_at = |uv: Point2| -> Result<Option<[f64; 3]>> {
        Ok(first_fundamental_form(k, surface, uv, true, true)?
            .filter(|efg| is_positive_definite(*efg)))
    };
    let mut form = match trim.evaluate_point(domain.evaluate(0.5)) {
        Ok(mid) => form_at(Point2::new(mid.x, mid.y))?,
        Err(e) if e.is_unported_or_cancelled() => return Err(e),
        Err(_) => None,
    };
    if form.is_none() {
        let centre = match surface.natural_uv_domain_with_nurb(k) {
            Ok(d) => Some(d.evaluate(0.5, 0.5)),
            Err(e) if e.is_unported_or_cancelled() => return Err(e),
            Err(_) => None,
        };
        if let Some(centre) = centre {
            form = form_at(centre)?;
        }
    }
    let Some(efg) = form else {
        return Ok(None);
    };
    let a = efg[0].sqrt();
    let b = efg[1] / a;
    let c = (efg[0] * efg[2] - efg[1] * efg[1]).sqrt() / a;
    Ok(Some([a, b, c]))
}

/// Not upstream: the cosine of the angle the image on `surface` of the UV trim `trim`
/// turns through at its parameter `param` ([`turn_on_surface`]). `None` where the trim cannot be
/// evaluated too.
///
/// # Errors
///
/// [`SolidError::Unported`] and cancellation.
fn trim_turn_on_surface(
    k: &Kernel,
    surface: &Surface,
    trim: &BSplineCurve,
    param: f64,
) -> Result<Option<f64>> {
    let side = |leaving: bool| -> Result<Option<[Vec3; 2]>> {
        let eval = ignored(trim.evaluate(param, 1, leaving, false))?;
        Ok(eval.and_then(|e| Some([*e.first()?, *e.get(1)?])))
    };
    let (Some(arriving), Some(leaving)) = (side(false)?, side(true)?) else {
        return Ok(None);
    };
    let uv = |v: Vec3| Vec2::new(v.x, v.y);
    turn_on_surface(
        k,
        surface,
        Point2::new(arriving[0].x, arriving[0].y),
        [uv(arriving[1]), uv(leaving[1])],
    )
}

/// Not upstream: the cosine of the angle between the images on `surface` of the UV tangents
/// `[arriving, leaving]` of a trim at `point`: each mapped by the surface's first derivatives
/// there, taken on the side its piece of the trim lies on (the arriving piece behind its tangent,
/// the leaving piece ahead of it). The sides differ only at a knot of the surface, where its
/// parameterisation may be only `C0`. `None` where the surface cannot be evaluated, an image
/// tangent vanishes or the image is not finite (the caller keeps the trim's own turn).
///
/// # Errors
///
/// [`SolidError::Unported`] and cancellation.
pub(crate) fn turn_on_surface(
    k: &Kernel,
    surface: &Surface,
    point: Point2,
    [arriving, leaving]: [Vec2; 2],
) -> Result<Option<f64>> {
    let image = |tangent: Vec2, ahead: bool| -> Result<Option<Vec3>> {
        // the span starting at the knot is ahead of a rising parameter
        let rising = |rate: f64| if ahead { rate >= 0.0 } else { rate < 0.0 };
        let derivatives =
            surface.evaluate_1st_derivatives(k, point, rising(tangent.x), rising(tangent.y));
        Ok(ignored(derivatives)?
            .and_then(|(_, du, dv)| (du * tangent.x + dv * tangent.y).unitize().ok()))
    };
    let (Some(arriving), Some(leaving)) = (image(arriving, false)?, image(leaving, true)?) else {
        return Ok(None);
    };
    // a non-finite image (a surface with a non-finite pole) decides nothing: the caller
    // keeps the turn it read in the parameters
    let turn = arriving.dot(leaving);
    Ok(turn.is_finite().then_some(turn))
}

/// A copy of `trim` with its control points mapped by [`trim_metric`]'s `l` (the
/// fork's `sm_MappedTrim`): linear, so it maps homogeneous control points as it maps
/// cartesian ones. `None` when the copy has no NURB.
fn mapped_trim(trim: &BSplineCurve, l: [f64; 3]) -> Option<BSplineCurve> {
    let mut copy = trim.clone();
    let nurb = copy.nurb.as_mut()?;
    for pw in nurb.cpts_mut() {
        let (x, y) = (pw.x, pw.y);
        pw.x = l[0] * x + l[1] * y;
        pw.y = l[2] * y;
    }
    Some(copy)
}

/// `SmCurve::IsAnalytic` of a B-spline: the base `FALSE` (`SmBSplineCurve` does not
/// override it; see [`crate::curve::curve::Curve::is_analytic`]).
const fn curve_is_analytic(_curve: &BSplineCurve) -> bool {
    false
}

/// `SmCurve::IsBounded` of a B-spline: the base `TRUE` (`SmBSplineCurve` does not
/// override it; see [`crate::curve::curve::Curve::is_bounded`]).
const fn curve_is_bounded(_curve: &BSplineCurve) -> bool {
    true
}

/// Lower bounds, over a whole curve, of its speed (in its own parameter) and of its radius
/// of curvature ([`span_bounds`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SpanBounds {
    /// No point of the curve moves slower than this.
    pub speed: f64,
    /// No point of the curve has a smaller radius of curvature (infinite for a polygon).
    pub radius: f64,
}

/// Not upstream (tangency-labs/solidcraft#11574): closed-form lower bounds of the speed
/// and of the radius of curvature of a B-spline of degree 1 or 2 whose interior knots all
/// have multiplicity equal to the degree, so that each span is a rational Bezier segment
/// of that degree: a straight segment, or a conic arc (a circle drawn as a NURB is one).
/// `None` for any other curve, or a weight not above 0.
///
/// On a straight segment from `P0` to `P1` with weights `w0, w1`, the derivative is
/// `w0 w1 (P1 - P0) / W(s)^2`, so the speed is at least `w0 w1 |P1 - P0| / (w_max^2 L)` on
/// a span of length `L`, and the radius of curvature is infinite (a corner at a knot is the
/// kink test's).
///
/// On a quadratic segment with points `P0, P1, P2`, weights `w0, w1, w2` and weight function
/// `W(s) = sum w_i B_i(s)`, the derivative is `N(s) / W(s)^2`, `N` the quadratic with
/// Bernstein coefficients `2 w0 w1 (P1 - P0)`, `w0 w2 (P2 - P0)`, `2 w1 w2 (P2 - P1)`
/// (the hodograph of a rational Bezier curve), so `|N|` is at least the distance `h` from
/// the origin to their convex hull, and `W` lies between the smallest and largest weight.
/// The cross product of the first two derivatives is `4 w0 w1 w2 (P1 - P0) x (P2 - P1) /
/// W^3`. So the speed is at least `h / (w_max^2 L)` on a span of length `L`, and the radius
/// of curvature `|C'|^3 / |C' x C''|` at least `(h / w_max^2)^3 w_min^3 / (4 w0 w1 w2
/// |(P1 - P0) x (P2 - P1)|)`, which is infinite on a straight segment. Both are computed
/// with each segment's weights divided by its largest, which changes neither.
pub(crate) fn span_bounds(cur: &crate::nurbs::crv_basic::Curve) -> Option<SpanBounds> {
    let degree = cur.degree();
    if !(degree == 1 || degree == 2) {
        return None;
    }
    let knots = cur.knots();
    let cpts = cur.cpts();
    // the distinct knot values, each with its count: both ends `degree + 1`, every interior
    // one `degree`
    let mut values: Vec<(f64, usize)> = Vec::new();
    for &u in knots {
        match values.last_mut() {
            Some((v, count)) if *v == u => *count += 1,
            _ => values.push((u, 1)),
        }
    }
    let last = values.len().checked_sub(1)?;
    let shaped = values.len() >= 2
        && values.iter().enumerate().all(|(i, &(u, count))| {
            u.is_finite()
                && count
                    == if i == 0 || i == last {
                        degree + 1
                    } else {
                        degree
                    }
        });
    if !shaped || cpts.len() != degree * last + 1 {
        return None;
    }
    let point = |i: usize| -> Option<(Vec3, f64)> {
        let (p, w) = cpts.get(i)?.to_euclid_and_w();
        let w = if w == crate::nurbs::math::NOW { 1.0 } else { w };
        (w.is_finite() && w > 0.0 && p.x.is_finite() && p.y.is_finite() && p.z.is_finite())
            .then_some((p, w))
    };
    let mut bounds = SpanBounds {
        speed: f64::INFINITY,
        radius: f64::INFINITY,
    };
    for (s, span) in values.windows(2).enumerate() {
        let &[(a, _), (b, _)] = span else {
            return None;
        };
        let length = b - a;
        if length.is_nan() || length <= 0.0 {
            return None;
        }
        // A segment's weights are divided by their largest, which leaves the curve as it
        // is (a rational curve is the same for weights all scaled by one factor) and keeps
        // their products from underflowing; a term that is still not finite gives `None`,
        // so the curve is searched as before.
        let (speed, radius) = if degree == 1 {
            let (Some((p0, w0)), Some((p1, w1))) = (point(s), point(s + 1)) else {
                return None;
            };
            let w_max = w0.max(w1);
            let (w0, w1) = (w0 / w_max, w1 / w_max);
            (w0 * w1 * (p1 - p0).length() / length, f64::INFINITY)
        } else {
            let (Some((p0, w0)), Some((p1, w1)), Some((p2, w2))) =
                (point(2 * s), point(2 * s + 1), point(2 * s + 2))
            else {
                return None;
            };
            let w_max = w0.max(w1).max(w2);
            let (w0, w1, w2) = (w0 / w_max, w1 / w_max, w2 / w_max);
            let h = origin_distance_to_triangle(
                (p1 - p0) * (2.0 * w0 * w1),
                (p2 - p0) * (w0 * w2),
                (p2 - p1) * (2.0 * w1 * w2),
            );
            let w_min = w0.min(w1).min(w2);
            let turn = (p1 - p0).cross(p2 - p1).length();
            let radius = if turn > 0.0 {
                det::powi(h, 3) * det::powi(w_min, 3) / (4.0 * w0 * w1 * w2 * turn)
            } else {
                f64::INFINITY
            };
            (h / length, radius)
        };
        if !(speed.is_finite() && speed >= 0.0 && radius >= 0.0) || radius.is_nan() {
            return None;
        }
        bounds.speed = bounds.speed.min(speed);
        bounds.radius = bounds.radius.min(radius);
    }
    Some(bounds)
}

/// Whether a lower bound of a curve property clears the tolerance a test reads: by a
/// relative margin of `1e-9`, far above the rounding of the few dozen operations of
/// [`span_bounds`] and far below any tolerance a test compares with.
fn bound_clears(bound: f64, tol: f64) -> bool {
    bound >= tol * (1.0 + 1e-9)
}

/// The most pieces [`enclosed_bounds`] cuts one knot span into (halving it while its
/// enclosure does not clear the goal).
const ENCLOSED_PIECES: usize = 8;

/// Not upstream (tangency-labs/solidcraft#11574, for every degree): lower bounds of the speed
/// and of the radius of curvature of `curve` over `domain`, proved in rounded interval
/// arithmetic, for a curve [`span_bounds`] does not cover (degree 3 and up, or knots under
/// the degree's multiplicity). On each knot span the curve is a rational polynomial, whose
/// first two derivatives over a piece of it are enclosed in boxes
/// ([`curve_derivs_over_centred`](crate::nurbs::curve_enclosure::curve_derivs_over_centred)):
/// the speed is at least the box of `C'`'s distance from the origin, and the radius of
/// curvature `|C'|^3 / |C' x C''|` at least that distance cubed over the largest length of
/// the box of `C' x C''`. A piece whose bounds do not clear `speed_goal` and `radius_goal` is
/// halved, up to [`ENCLOSED_PIECES`] pieces a span. `None` when the curve has no NURBS data,
/// a degree the searches cannot take, an enclosure fails, or a piece's speed is not proved
/// positive: the searches then run.
fn enclosed_bounds(
    curve: &BSplineCurve,
    domain: &Extent1d,
    speed_goal: f64,
    radius_goal: f64,
) -> Option<SpanBounds> {
    use crate::blend::fillet_section::interval::Ivl;
    use crate::nurbs::curve_enclosure::{curve_derivs_over_centred, NurbsCurve};
    let cn = NurbsCurve::of(curve).ok()?;
    // a degree the searches cannot take (their Bezier segments, `sm_CreateBezSegments`) fails
    // the tests as the fork does (issue_2009): the searches run and fail
    if cn.p >= crate::nurbs::nurbs_crv::MAX_DEGREE {
        return None;
    }
    let (lo, hi) = (domain.min(), domain.max());
    if !(lo.is_finite() && hi.is_finite() && lo < hi) {
        return None;
    }
    // a piece's bounds: the speed's and the radius's, both proved
    let piece = |k: usize, a: f64, b: f64| -> Option<(f64, f64)> {
        let d = curve_derivs_over_centred(&cn, Ivl::new(a, b), 2, Some(k)).ok()?;
        let (d1, d2) = (d.get(1)?, d.get(2)?);
        let sq = |x: Ivl| x * x;
        let mig = |x: Ivl| Ivl::from(x.mig());
        let speed = (sq(mig(d1.x)) + sq(mig(d1.y)) + sq(mig(d1.z))).sqrt().lo;
        if !(speed.is_finite() && speed > 0.0) {
            return None;
        }
        let cross = [
            d1.y * d2.z - d1.z * d2.y,
            d1.z * d2.x - d1.x * d2.z,
            d1.x * d2.y - d1.y * d2.x,
        ];
        let turn = (sq(Ivl::from(cross[0].mag()))
            + sq(Ivl::from(cross[1].mag()))
            + sq(Ivl::from(cross[2].mag())))
        .sqrt()
        .hi;
        let radius = if turn == 0.0 {
            f64::INFINITY
        } else if turn.is_finite() {
            let s = Ivl::from(speed);
            (s * s * s / Ivl::from(turn)).lo
        } else {
            0.0
        };
        Some((
            speed,
            if radius.is_nan() {
                0.0
            } else {
                radius.max(0.0)
            },
        ))
    };
    let mut bounds = SpanBounds {
        speed: f64::INFINITY,
        radius: f64::INFINITY,
    };
    let mut any = false;
    for k in cn.p..cn.n {
        let (Some(&u0), Some(&u1)) = (cn.u.get(k), cn.u.get(k + 1)) else {
            return None;
        };
        // a repeated knot has no span; a span outside the domain is not the test's
        if u0.is_nan() || u1.is_nan() || u0 >= u1 || u1 <= lo || u0 >= hi {
            continue;
        }
        let (a, b) = (u0.max(lo), u1.min(hi));
        let mut parts = 1usize;
        let (speed, radius) = loop {
            let mut got = Some((f64::INFINITY, f64::INFINITY));
            for i in 0..parts {
                let pa = if i == 0 {
                    a
                } else {
                    a + (b - a) * i as f64 / parts as f64
                };
                let pb = if i + 1 == parts {
                    b
                } else {
                    a + (b - a) * (i + 1) as f64 / parts as f64
                };
                got = match (got, piece(k, pa, pb)) {
                    (Some((s0, r0)), Some((s1, r1))) => Some((s0.min(s1), r0.min(r1))),
                    _ => None,
                };
                if got.is_none() {
                    break;
                }
            }
            let clears = got
                .is_some_and(|(s, r)| bound_clears(s, speed_goal) && bound_clears(r, radius_goal));
            if clears || parts >= ENCLOSED_PIECES {
                break got?;
            }
            parts *= 2;
        };
        bounds.speed = bounds.speed.min(speed);
        bounds.radius = bounds.radius.min(radius);
        any = true;
    }
    any.then_some(bounds)
}

/// The most pieces [`curve_box_diagonal`] halves on one curve.
const BOX_HALVINGS: usize = 256;

/// How far, relative to the control box's diagonal, a piece's enclosure may pass the box
/// known to be reached by the curve before [`curve_box_diagonal`] halves the piece.
const BOX_SLACK: f64 = 1e-6;

/// Not upstream (tangency-labs/solidcraft#29630): the diagonal of the box of `curve` itself
/// over `domain`, where `control_diagonal` is that of its control points' box. The control
/// points' box depends on how the curve is written: raising the degree or inserting a knot
/// changes it and leaves the curve as it is, so a length read from it gives one shape two
/// answers. A parabola `x = L (2 t - 1)^2` has `x` in `[0, L]`, but written with degree 4 its
/// control points run from `-L / 3` to `L`.
///
/// The result is never below the true diagonal: every piece of the curve is enclosed in
/// rounded intervals
/// ([`curve_derivs_over_centred`](crate::nurbs::curve_enclosure::curve_derivs_over_centred)),
/// and the box holds every enclosure. A piece is halved while its enclosure passes the box
/// the curve is proved to reach (the enclosures of its points at the pieces' ends and middles)
/// by more than [`BOX_SLACK`], up to [`BOX_HALVINGS`] halvings. It is never above
/// `control_diagonal`, which is returned where the curve cannot be enclosed.
fn curve_box_diagonal(curve: &BSplineCurve, domain: &Extent1d, control_diagonal: f64) -> f64 {
    enclosed_box_diagonal(curve, domain, control_diagonal * BOX_SLACK)
        .filter(|d| d.is_finite())
        .map_or(control_diagonal, |d| d.min(control_diagonal))
}

/// [`curve_box_diagonal`]'s enclosure; `None` when the curve has no NURBS data, a degree the
/// searches cannot take, or an enclosure fails.
fn enclosed_box_diagonal(curve: &BSplineCurve, domain: &Extent1d, slack: f64) -> Option<f64> {
    use crate::blend::fillet_section::interval::Ivl;
    use crate::nurbs::curve_enclosure::{curve_derivs_over_centred, NurbsCurve};
    let mut cn = NurbsCurve::of(curve).ok()?;
    // `of` merges knots within the knot tolerance; the radius search reads them as stored, and
    // the box has to be that curve's
    let stored = curve.nurb_ref().ok()?.knots();
    if stored.len() != cn.u.len() {
        return None;
    }
    cn.u = stored.to_vec();
    if cn.p >= crate::nurbs::nurbs_crv::MAX_DEGREE {
        return None;
    }
    let (lo, hi) = (domain.min(), domain.max());
    // the curve's coordinates over a piece of the knot span `k`
    let over = |k: usize, a: f64, b: f64| -> Option<[Ivl; 3]> {
        let d = curve_derivs_over_centred(&cn, Ivl::new(a, b), 0, Some(k)).ok()?;
        let p = d.first()?;
        let c = [p.x, p.y, p.z];
        c.iter()
            .all(|i| i.lo.is_finite() && i.hi.is_finite())
            .then_some(c)
    };
    // per axis: values the curve is proved to go down to and up to
    let mut reached = [(f64::INFINITY, f64::NEG_INFINITY); 3];
    let reach = |reached: &mut [(f64, f64); 3], point: [Ivl; 3]| {
        for (r, c) in reached.iter_mut().zip(point) {
            *r = (r.0.min(c.hi), r.1.max(c.lo));
        }
    };
    let mut pieces = std::collections::VecDeque::new();
    for k in cn.p..cn.n {
        let (&u0, &u1) = (cn.u.get(k)?, cn.u.get(k + 1)?);
        // a repeated knot has no span; a span outside the domain is not the curve's
        if u0.is_nan() || u1.is_nan() || u0 >= u1 || u1 <= lo || u0 >= hi {
            continue;
        }
        let (a, b) = (u0.max(lo), u1.min(hi));
        reach(&mut reached, over(k, a, a)?);
        reach(&mut reached, over(k, b, b)?);
        pieces.push_back((k, a, b));
    }
    if pieces.is_empty() {
        return None;
    }
    let mut held = [(f64::INFINITY, f64::NEG_INFINITY); 3];
    let mut halvings = 0usize;
    while let Some((k, a, b)) = pieces.pop_front() {
        let piece = over(k, a, b)?;
        let passes = piece
            .iter()
            .zip(&reached)
            .any(|(c, r)| c.lo < r.0 - slack || c.hi > r.1 + slack);
        let m = 0.5 * (a + b);
        if passes && halvings < BOX_HALVINGS && a < m && m < b {
            halvings += 1;
            reach(&mut reached, over(k, m, m)?);
            pieces.push_back((k, a, m));
            pieces.push_back((k, m, b));
            continue;
        }
        for (h, c) in held.iter_mut().zip(piece) {
            *h = (h.0.min(c.lo), h.1.max(c.hi));
        }
    }
    let [x, y, z] = held.map(|(lo, hi)| hi - lo);
    Some(Vec3::new(x, y, z).length())
}

/// The distance from the origin to the triangle `a, b, c` (any of them may coincide): to
/// its plane where the origin projects inside it, else to the nearest of its sides (the
/// triangle's Voronoi regions; Ericson, *Real-Time Collision Detection*, 5.1.5).
fn origin_distance_to_triangle(a: Vec3, b: Vec3, c: Vec3) -> f64 {
    let segment = |p: Vec3, q: Vec3| {
        let d = q - p;
        let len2 = d.dot(d);
        let t = if len2 > 0.0 {
            (-p.dot(d) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (p + d * t).length()
    };
    let sides = || segment(a, b).min(segment(b, c)).min(segment(c, a));
    let (ab, ac) = (b - a, c - a);
    let normal = ab.cross(ac);
    let n2 = normal.dot(normal);
    if n2.is_nan() || n2 <= 0.0 {
        return sides();
    }
    // the origin's projection onto the plane, in barycentric coordinates
    let ap = -a;
    let (v, w) = (ap.cross(ac).dot(normal) / n2, ab.cross(ap).dot(normal) / n2);
    if v >= 0.0 && w >= 0.0 && v + w <= 1.0 {
        let d = a.dot(normal).abs() / n2.sqrt();
        if d.is_finite() {
            return d;
        }
    }
    sides()
}

// ---- helpers ----------------------------------------------------------------------

fn invalid(operation: &'static str, reason: &'static str) -> SolidError {
    SolidError::InvalidInput { operation, reason }
}

/// The `SM_ASSERT_*_REPORT` macros of `AssertValid` (`SM_LEVEL_0` tests, so the
/// predicate always runs): `true` when `passed`; otherwise, with a list, a report for
/// test `test_index` (tolerance `tol`, value `val`, then `set` applied) is added
/// unless an equal one is there.
fn report(
    list: &mut Option<&mut AssertArray>,
    key: ObjectKey,
    test_index: u64,
    passed: bool,
    tol: f64,
    val: f64,
    set: impl FnOnce(&mut AssertReport),
) -> Result<bool> {
    if passed {
        if let Some(l) = list.as_deref_mut() {
            l.set_last_add(false);
        }
        return Ok(true);
    }
    if let Some(l) = list.as_deref_mut() {
        let mut r = AssertReport::new(ReportSpec {
            reporter: Some(key),
            test_index,
            test_class: labels::B_SPLINE_CURVE_TYPE,
            owner: Some(key),
            owner_type: labels::B_SPLINE_CURVE_TYPE,
            owner_type_string: Some("SmBSplineCurve"),
            other: None,
            other_type: 0,
            other_type_string: Some("NULL"),
            tol3d: tol3d(tol),
            value: val,
            list_index: 0,
            message: None,
        })?;
        set(&mut r);
        l.add_unique_delete_duplicate(r);
    }
    Ok(false)
}

/// `SM_ASSERT_BOOLEAN_REPORT`: [`report`] without tolerance and value.
fn bool_report(
    list: &mut Option<&mut AssertArray>,
    key: ObjectKey,
    test_index: u64,
    passed: bool,
) -> Result<bool> {
    report(
        list,
        key,
        test_index,
        passed,
        UNDEF_DOUBLE,
        UNDEF_DOUBLE,
        |_| {},
    )
}

impl BSplineCurve {
    /// A copy whose control points are moved along a blend of `start_vec` and
    /// `end_vec` (by their projection on the chord: `start_vec` at the start point,
    /// `end_vec` at the end point) and rotated by `rotation_deg` about the moved chord
    /// (`CreateByScaleTransRot`).
    ///
    /// # Errors
    ///
    /// `SM_ERR` for a closed curve (end points within `SM_EFF_ZERO`) or without a NURB;
    /// `InvalidInput` (`SM_ERR_INVALID_INPUT`) when the moved end points coincide.
    pub fn create_by_scale_trans_rot(
        &self,
        start_vec: Vec3,
        end_vec: Vec3,
        rotation_deg: f64,
    ) -> Result<Self> {
        let ivl = self.natural_interval();
        let start = self.evaluate_point(ivl.min())?;
        let end = self.evaluate_point(ivl.max())?;

        if start.closer_than(EFF_ZERO, end) {
            return Err(SolidError::b_spline(OP_SCALE, BSplineFailure::EndsCoincide));
        }
        let mut res = self.clone();

        let start2 = start + start_vec;
        let end2 = end + end_vec;
        let rot_vec = (end2 - start2).unitize()?;

        let mut rot = Axis2Placement::default();
        rot.rotate_about_axis_at_point(rotation_deg * PI / 180.0, start2, rot_vec);

        let form = if res.is_rational()? {
            ControlPointForm::EuclideanRational
        } else {
            ControlPointForm::NonRational
        };

        // Now Let's go through and project each control point down onto
        // the line and use that to compute a transformation.
        let line_vec = end - start;
        for i in 0..res.number_control_points()? {
            let (pnt, weight) = res.control_point(form, i)?;
            // Parameter contains relative stength of start v.s. end.
            let param = line_closest_point(start, line_vec, pnt);
            // dParam may be outside [0, 1]: the effect of the vectors continues.
            let trans_vec = start_vec + param * (end_vec - start_vec);
            let pnt = pnt + trans_vec; // Move point
            let pnt = rot.transform_point(pnt); // Rotate point

            // Now put point back into curve
            res.set_control_point(form, i, pnt, weight)?;
        }
        Ok(res)
    }

    /// Whether some span has `degree + 1` coincident control points (within `tol`,
    /// `SM_ZONE_TOL_3D` when `tol <= 0`), mapping the whole span to one point
    /// (`HasInternalPole`). `false` without a NURB and for a degenerate curve.
    ///
    /// # Errors
    ///
    /// Those of the degeneracy test; `InvalidInput` for an unclamped knot vector
    /// (upstream reads outside the control points).
    pub fn has_internal_pole(&self, k: &Kernel, tol: f64) -> Result<bool> {
        let mut rtn = false;

        // no work - no BSplineCurve representation
        let Some(cur) = self.nurb.as_ref() else {
            return Ok(false);
        };

        // no work - degenerate curve
        if self.is_degenerate(k, tol, None)? {
            return Ok(false);
        }

        let degree = cur.degree();
        // knots that cannot be read show no pole (the fork, tangency-labs/smlib 8843967)
        let Some((unique_knots, mults)) = ignored(self.knots(None))? else {
            return Ok(false);
        };
        let mut knot_count = 0usize;

        // pick tolerance
        let tolerance = if tol > 0.0 { tol } else { ZONE_TOL_3D };
        let pw = cur.cpts();
        let cpt = |i: usize| {
            pw.get(i)
                .map(|&p| to_euclid(p))
                .ok_or_else(|| invalid(OP_POLE, "control point index out of range"))
        };

        // for every knot span - seek sets of coincident control points
        let mut ii = 0usize;
        while ii + 1 < unique_knots.len() && !rtn {
            if ii % 1024 == 0 {
                k.check_cancelled(OP_POLE)?;
            }
            knot_count += mults
                .get(ii)
                .copied()
                .ok_or_else(|| invalid(OP_POLE, "missing multiplicity"))?;

            // the 1st control point whose basis function is nonzero on the span
            let cp_index = knot_count
                .checked_sub(1 + degree)
                .ok_or_else(|| invalid(OP_POLE, "knot vector not clamped"))?;
            let pt = cpt(cp_index)?;

            let mut test = true;
            // for the next Degree number of neighbor control points
            let mut jj = 1usize;
            while jj <= degree && test {
                let pt_u = cpt(cp_index + jj)?;
                test &= pt.closer_than(tolerance, pt_u);
                jj += 1;
            }

            // remember when ivl is degenerate
            rtn |= test;
            ii += 1;
        }
        Ok(rtn)
    }

    /// The first-fundamental-form Cholesky factor `[a, b, c]` used to map a 2D UV trim's
    /// control points into lengths on `trim_surface` (`trim_metric`), or `None` when not a
    /// 2D trim on a surface with a valid metric.
    pub(crate) fn trim_metric_matrix(
        &self,
        k: &Kernel,
        trim_surface: Option<&Surface>,
    ) -> Result<Option<[f64; 3]>> {
        let interval = self.natural_interval();
        trim_metric(k, self, true, trim_surface, &interval)
    }

    /// Whether a 2D UV trim has `degree + 1` coincident control points within `tol` when
    /// mapped onto `trim_surface` via its first fundamental form (the same test as
    /// `SmBSplineCurve::Test #15` for trims).
    pub(crate) fn trim_has_internal_pole(
        &self,
        k: &Kernel,
        trim_surface: Option<&Surface>,
        tol: f64,
    ) -> Result<bool> {
        let pole_curve = self
            .trim_metric_matrix(k, trim_surface)?
            .and_then(|l| mapped_trim(self, l));
        pole_curve
            .as_ref()
            .unwrap_or(self)
            .has_internal_pole(k, tol)
    }

    /// Whether the curve over `interval` is a line, from `sample_count` (at least 3)
    /// samples and the tolerance `tol` (`IsSegmentLine`): every interior sample within
    /// `tol` of the chord, and its derivative's sideways drift over a sample step
    /// within `tol`. A chord shorter than `tol` only checks the middle sample, and is
    /// never a line (the outputs are set when the middle coincides with the ends).
    ///
    /// # Errors
    ///
    /// `SM_ERR` without a NURB or when an evaluation fails; `InvalidInput` for more
    /// than [`MAX_SEGMENT_SAMPLES`] samples.
    pub fn is_segment_line(
        &self,
        interval: &Extent1d,
        sample_count: u64,
        tol: f64,
    ) -> Result<SegmentLine> {
        if self.nurb.is_none() {
            return Err(SolidError::b_spline(OP_SEG, BSplineFailure::NoNurbsForm));
        }
        let mut sample_count = sample_count;

        // curve end points
        let start_pt = self.evaluate_point(interval.min())?;
        let end_pt = self.evaluate_point(interval.max())?;

        // Used only if the chord length is substantial
        let chord = end_pt - start_pt;
        let mut unit_chord = Vec3::default(); // set if chord sane

        // If the chord is short wrt the tolerance, use only 3 points
        let chord_length = (start_pt - end_pt).length();
        let mut chord_short = false;

        // for endpoints close together (short lines and closed curves)
        if chord_length < tol {
            sample_count = 3;
            chord_short = true;
        } else {
            // unitize the chord (the status only feeds an assert)
            unit_chord = chord.unitize_or_z();
        }

        // When this curve is of type SmLine
        if self.is_kind_of(LINE_TYPE)? {
            // (SE(SM_ERR) only reports for a short chord)
            return Ok(SegmentLine {
                is_line: true,
                line: Some((start_pt, chord)),
            });
        }

        // Use no less than 3 points
        if sample_count < 3 {
            sample_count = 3;
        }
        // (port bound: upstream samples any count, spinning for absurd ones)
        if sample_count > MAX_SEGMENT_SAMPLES {
            return Err(SolidError::invalid_input(
                OP_SEG,
                "sample count above MAX_SEGMENT_SAMPLES",
            ));
        }

        // Evaluating the curve and its derivative in all internal points
        let mut i = 1u64;
        while i + 1 < sample_count {
            let param = interval.evaluate(i as f64 / (sample_count as f64 - 1.0));
            let pt_dir = self.evaluate(param, 1, true, false)?;
            let p0 = pt_dir.first().copied().unwrap_or(Vec3::UNDEF);
            let p1 = pt_dir.get(1).copied().unwrap_or(Vec3::UNDEF);

            // If the segment is short, check if the midpoint coincided with
            // the start/end points, and decide upon the result
            if chord_short {
                let di = (p0 - start_pt).length();
                if di > tol {
                    return Ok(SegmentLine {
                        is_line: false,
                        line: None,
                    });
                }
                // DANGER: line, degenerating to a single point (SE(SM_ERR) only
                // reports)
                return Ok(SegmentLine {
                    is_line: false,
                    line: Some((start_pt, chord)),
                });
            }

            // the chord is long now: check the distance between the curve point
            // and the assumed line
            let (dist, _) = line_point_distance(start_pt, chord, p0);
            if dist > tol {
                return Ok(SegmentLine {
                    is_line: false,
                    line: None,
                });
            }

            let deriv_len = p1.length();

            // we have no other clue wrt the world's resolution than the eps given to us
            if deriv_len > tol {
                let sin_angle = p1.cross(unit_chord).length() / deriv_len;
                let discr = sin_angle.abs() * chord_length / sample_count as f64;
                // the derivative should not cause a large departure from the line
                if discr > tol {
                    return Ok(SegmentLine {
                        is_line: false,
                        line: None,
                    });
                }
            }
            i += 1;
        }

        // If we are here, it should be a line
        Ok(SegmentLine {
            is_line: true,
            line: Some((start_pt, chord)),
        })
    }

    /// Control point `index` in `form` and its weight (`GetControlPoint`): through
    /// [`BSplineCurve::control_points_expert`] with a stride of 4 into `[_, _, 1, 1]`;
    /// a 2D curve gets `z = 0` and the weight from the third slot.
    ///
    /// # Errors
    ///
    /// `InvalidInput` for an index above `n` or a dimension below 2; `SM_ERR` without
    /// a NURB.
    pub fn control_point(&self, form: ControlPointForm, index: usize) -> Result<(Point3, f64)> {
        // Default for non-rational, 2d or 3d.
        let mut tmp = [0.0, 0.0, 1.0, 1.0];
        let vals = self.control_points_expert(form, index, index, 4)?;
        // the slots GetControlPointsExpert writes (the others keep their defaults)
        let written =
            2 + usize::from(self.dim > 2) + usize::from(form != ControlPointForm::NonRational);
        for (slot, v) in tmp.iter_mut().zip(&vals).take(written) {
            *slot = *v;
        }
        let [x, y, z, w] = tmp;
        let mut control_point = Vec3::new(x, y, z);
        let mut weight = w;
        if self.dim == 2 {
            control_point.z = 0.0;
            weight = z;
        }
        if vals.len() < written {
            return Err(invalid(OP_CP, "control point values missing"));
        }
        Ok((control_point, weight))
    }

    /// Whether the curve over `interval` (the natural interval for `None`) lies within
    /// `tol` of the plane through `plane_point` with normal `plane_normal`
    /// (`IsOnPlane`): its start, middle and end points, then (unless it is a line)
    /// the control points of the spans covering the interval.
    ///
    /// # Errors
    ///
    /// `SM_ERR` without a NURB, when an evaluation fails or for a non-unit normal
    /// (`smgu_PlanePointDistance`); `GetPolygon`'s errors.
    pub fn is_on_plane(
        &self,
        plane_point: Point3,
        plane_normal: Vec3,
        tol: f64,
        interval: Option<&Extent1d>,
    ) -> Result<OnPlane> {
        let iv = match interval {
            Some(i) => *i,
            None => self.natural_interval(),
        };

        // get Curve start, mid, end points
        let start_pt = self.evaluate_point(iv.min())?;
        let end_pt = self.evaluate_point(iv.max())?;
        let mid_pt = self.evaluate_point(iv.evaluate(0.5))?;

        // project points to plane
        let proj_start_pt = point_project_to_plane(start_pt, plane_point, plane_normal);
        let proj_end_pt = point_project_to_plane(end_pt, plane_point, plane_normal);
        let proj_mid_pt = point_project_to_plane(mid_pt, plane_point, plane_normal);

        // get start, mid, end point distances to plane
        let st_discr = (start_pt - proj_start_pt).length();
        let end_discr = (end_pt - proj_end_pt).length();
        let mid_discr = (mid_pt - proj_mid_pt).length();

        // low work - points not on plane
        if st_discr > tol || end_discr > tol || mid_discr > tol {
            return Ok(OnPlane {
                on_plane: false,
                max_dist: None,
            });
        }

        // get max of 3 sample point distances - good enough for lines
        let mut max_dist = max3(st_discr, mid_discr, end_discr);

        // for nonLine curves - get max distance to controlPoint
        if !self.is_kind_of(LINE_TYPE)? {
            for pnt in self.polygon(&iv)? {
                let dist = plane_point_distance(plane_point, plane_normal, pnt)?;
                if dist > max_dist {
                    max_dist = dist;
                }
            }
        }

        Ok(OnPlane {
            on_plane: max_dist < tol,
            max_dist: Some(max_dist),
        })
    }

    /// Joins `other` onto this curve (`JoinWith`): this curve's end (`this_at_end`) to
    /// the other's end (`other_at_end`), which must be within `gap_tolerance` (by
    /// default `1000 * SM_EFF_ZERO_SQRT` times the approximate lengths). Two lines that
    /// continue each other become one line segment; otherwise the curves are joined
    /// with [`BSplineCurve::create_by_joining`] (which may change `other` in place).
    ///
    /// # Errors
    ///
    /// `SM_ERR` for ends too far apart or when the join fails or without a NURB;
    /// [`SolidError::Unported`] from `IsLine`'s back-edges.
    pub fn join_with(
        &mut self,
        k: &Kernel,
        this_at_end: bool,
        other: &mut Self,
        other_at_end: bool,
        gap_tolerance: Option<f64>,
    ) -> Result<()> {
        let ivl1 = self.natural_interval();
        let ivl2 = other.natural_interval();
        let end_this = f64::from(u8::from(this_at_end));
        let end_other = f64::from(u8::from(other_at_end));

        // Get a tolerance to use.
        let tol = if let Some(t) = gap_tolerance {
            t
        } else {
            let length =
                approximate_length(k, self, &ivl1, 10)? + approximate_length(k, other, &ivl2, 10)?;
            length * EFF_ZERO_SQRT * 1000.0
        };

        // Make sure that the points of join ends are close enough
        let pnt1 = self.evaluate_point(ivl1.evaluate(end_this))?;
        let pnt2 = other.evaluate_point(ivl2.evaluate(end_other))?;
        if pnt1.distance(pnt2) > tol {
            return Err(SolidError::b_spline(
                OP_JOIN,
                BSplineFailure::EndsApart {
                    distance: pnt1.distance(pnt2),
                    tolerance: tol,
                },
            ));
        }

        // First let's handle the simple case of two lines with the same vector.
        if self.is_line(5, tol)?.is_some() && other.is_line(5, tol)?.is_some() {
            // Create a line from the non-joining ends and test the other points.
            let pnt1b = self.evaluate_point(ivl1.evaluate(1.0 - end_this))?;
            let pnt2b = other.evaluate_point(ivl2.evaluate(1.0 - end_other))?;
            let mut can_join_lines = false;
            let (dist, _) = segment_point_distance(pnt2b, pnt1b, pnt1);
            if dist < tol {
                // Only can join continuous lines.
                let (dist, _) = segment_point_distance(pnt2b, pnt1b, pnt2);
                if dist < tol {
                    can_join_lines = true;
                }
            }
            if can_join_lines {
                // (upstream's `SM_CAST_NONNULL_PTR(SmLine, this)` branch extends an
                // `SmLine`'s STEP interval; a `BSplineCurve` is never a line here, lines
                // join through `crate::curve::line::Line::join_with`)
                let new_line = if this_at_end {
                    Self::create_line_segment(self.dim, pnt1b, pnt2b)?
                } else {
                    Self::create_line_segment(self.dim, pnt2b, pnt1b)?
                };
                return self.set_from_gw_nurb(new_line.gw_nurb());
            }
        }

        // Try using nurb-join: the segments in join order and their senses
        let this_curve = std::mem::replace(self, Self::new(self.dim));
        let other_curve = std::mem::replace(other, Self::new(other.dim));
        let (mut curves, orients, this_first) = if this_at_end {
            ([this_curve, other_curve], [true, !other_at_end], true)
        } else {
            ([other_curve, this_curve], [other_at_end, true], false)
        };
        let composite = Self::create_by_joining(&mut curves, Some(&orients));
        let [a, b] = curves;
        let (this_back, other_back) = if this_first { (a, b) } else { (b, a) };
        *self = this_back;
        *other = other_back;
        let composite = match composite {
            Ok(c) => c,
            Err(
                e @ (SolidError::Unported { .. }
                | SolidError::Cancelled { .. }
                | SolidError::OutOfFuel { .. }),
            ) => return Err(e),
            Err(e) => {
                return Err(crate::error::Failure::new(
                    OP_JOIN,
                    crate::error::nurbs::NurbsFailure::BSpline(BSplineFailure::JoinNotBuilt),
                )
                .caused_by(e)
                .into_error());
            }
        };
        self.set_from_gw_nurb(composite.gw_nurb())
    }

    /// Copies of the curve split at every interior knot whose continuity is at most
    /// `continuity_to_split` (with the angle tolerance `continuity_angle_tol`), each
    /// trimmed to its piece (`SubdivideAtDiscontinuity`); a single copy when nothing
    /// splits it.
    ///
    /// # Errors
    ///
    /// `SM_ERR` without a NURB; those of `SmCurve::EvaluateContinuity`.
    pub fn subdivide_at_discontinuity(
        &self,
        k: &Kernel,
        continuity_to_split: ContinuityType,
        continuity_angle_tol: f64,
    ) -> Result<Vec<Self>> {
        let mut resulting_curves = Vec::new();

        let (knots, _) = self.knots(None)?; // Unique knot vector
        let (_, continuities) = self.calculate_continuities(k, continuity_angle_tol)?;

        // (upstream's check that the two lengths agree is not ported: `calculate_continuities`
        // returns one continuity per unique knot of this same curve)

        // init iter params
        let mut start = *knots
            .first()
            .ok_or_else(|| invalid(OP_SUBDIV, "no knots"))?;

        // for every unique interval (every unique knot but the first)
        for (ii, (&current, &cont)) in knots.iter().zip(&continuities).enumerate().skip(1) {
            // for internal discontinuites or the last segment
            if ii == knots.len() - 1 || (cont as i32) <= (continuity_to_split as i32) {
                // copy the curve
                let mut copy = self.clone();

                // trim it to the interval between discontinuities (may be the whole
                // curve; may snap the interval to existing knots)
                let mut trim = Extent1d::from_min_max(start, current);
                // (status ignored upstream; passed on as the fork, tangency-labs/smlib
                // 8843967)
                copy.trim(k, &mut trim, TrimMode::Notify)?;

                resulting_curves.push(copy);

                // update iter param
                start = current;
            }
        }
        Ok(resulting_curves)
    }

    /// Not upstream (#22184): this 3D curve cut where its radius of curvature falls below
    /// the splitter's threshold at an end, or beside one (#15301), so that every piece
    /// clears its own threshold. Returns `None` when the curve clears the threshold, or when
    /// no cuts make every piece pass.
    /// The pieces are copies trimmed to consecutive intervals of the natural one
    /// ([`BSplineCurve::trim`]: knot insertion, the parameters kept), in order.
    ///
    /// The splitter reads the radius against a ten-thousandth of the curve's average speed
    /// ([`bounded_scale`]). A piece cut off at an end keeps the radius there, while its
    /// tolerance tends to a ten-thousandth of the speed at that end as the piece shrinks.
    /// A turn sharp only against the whole curve's speed passes once cut off. The
    /// longest such piece is cut off ([`BSplineCurve::cut_sharp_end`]), and the rest read
    /// again: cut again where it still fails at an end, at most [`SHARP_END_CUTS`] times.
    ///
    /// A cubic with a short last leg `l` turns tightest not at its end but just inside it (of
    /// the order of `l^2` in the parameter), so a smallest radius inside the curve is cut off
    /// with the nearer end. The piece must hold the bend: one that passes only because the
    /// bend is left in the rest gains nothing, and the curve is then used as given.
    ///
    /// # Errors
    ///
    /// [`SolidError::Unported`] and [`SolidError::Cancelled`] of the analyses and trims
    /// (any other failure of them leaves the curve as given).
    pub fn split_sharp_ends(&self, k: &Kernel) -> Result<Option<Vec<Self>>> {
        if self.dim() != 3 {
            return Ok(None);
        }
        let mut rest = self.clone();
        // the pieces cut off the start, and off the end (the last cut the innermost)
        let (mut head, mut tail): (Vec<Self>, Vec<Self>) = (Vec::new(), Vec::new());
        for _ in 0..=SHARP_END_CUTS {
            let (small, bend) = rest.read_small_radius(k)?;
            let end = match (small, bend) {
                (SmallRadius::Nowhere, _) if head.is_empty() && tail.is_empty() => return Ok(None),
                (SmallRadius::Nowhere, _) => {
                    tail.reverse();
                    return Ok(Some(head.into_iter().chain([rest]).chain(tail).collect()));
                }
                (SmallRadius::End(end), _) => end,
                (SmallRadius::Elsewhere, Some(t)) => {
                    usize::from(t >= rest.natural_interval().evaluate(0.5))
                }
                (SmallRadius::Elsewhere, None) => return Ok(None),
            };
            let Some((piece, left)) = rest.cut_sharp_end(k, end, bend)? else {
                return Ok(None);
            };
            if end == 0 {
                head.push(piece);
            } else {
                tail.push(piece);
            }
            rest = left;
        }
        Ok(None)
    }

    /// Search for the minimum radius over the natural interval with the splitter's
    /// threshold and spacing ([`bounded_scale`]). The derivative check's end criterion
    /// also identifies whether the minimum is at an end (within `EFF_ZERO` scaled
    /// by the interval).
    fn small_radius(&self, k: &Kernel) -> Result<SmallRadius> {
        Ok(self.read_small_radius(k)?.0)
    }

    /// [`BSplineCurve::small_radius`], and with [`SmallRadius::Elsewhere`] the parameter of
    /// the small radius inside the curve (`None`: the curve cannot be sized or searched).
    /// Inside the curve a radius is small only below the threshold test 14 of `AssertValid`
    /// reads too ([`bounded_radius_tol`]): a curve that test takes is not cut for it.
    fn read_small_radius(&self, k: &Kernel) -> Result<(SmallRadius, Option<f64>)> {
        let domain = self.natural_interval();
        let request = BoundingBoxRequest {
            normal: true,
            pseudo: false,
            polar: false,
        };
        let Some(bbox) =
            ignored(self.calculate_bounding_box(&domain, request))?.and_then(|b| b.normal)
        else {
            return Ok((SmallRadius::Elsewhere, None));
        };
        let size = bbox.size().length();
        let (tol, sep) = bounded_scale(size, domain.length());
        let (ok, solutions) = global_property_analysis(
            k,
            self,
            &domain,
            CurveProperty::MinimizeRadiusOfCurvature,
            sep,
        )?;
        if !ok {
            return Ok((SmallRadius::Elsewhere, None));
        }
        let Some(first) = solutions.first() else {
            return Ok((SmallRadius::Nowhere, None));
        };
        // (a radius that is not a number passes, as in the test)
        if first.solution_value.partial_cmp(&tol) != Some(std::cmp::Ordering::Less) {
            return Ok((SmallRadius::Nowhere, None));
        }
        let t = first.param(0)?;
        let (on_end, other) = domain.is_value_on_boundary(t, EFF_ZERO * (1.0 + domain.length()));
        Ok(match on_end {
            false if first.solution_value >= bounded_radius_tol(size, domain.length()) => {
                (SmallRadius::Nowhere, None)
            }
            false => (SmallRadius::Elsewhere, Some(t)),
            true if other == domain.max() => (SmallRadius::End(0), None),
            true => (SmallRadius::End(1), None),
        })
    }

    /// This curve cut in two where the longest piece at end `end` (0: the start, 1: the
    /// end) that passes test 14 ends: the cut moved towards `end` by halving that piece's
    /// interval, from half the curve, until the piece passes; `(piece, rest)`, or `None`
    /// once the piece's bounding box is smaller than the zone tolerance (an edge that short
    /// is degenerate), the interval halves no more, or the piece no longer holds `bend`, the
    /// parameter of the small radius where it is inside the curve.
    fn cut_sharp_end(
        &self,
        k: &Kernel,
        end: usize,
        bend: Option<f64>,
    ) -> Result<Option<(Self, Self)>> {
        let domain = self.natural_interval();
        let (lo, hi) = (domain.min(), domain.max());
        let zone = zone_tol_3d(k, SmallTopoType::NormalSize);
        let request = BoundingBoxRequest {
            normal: true,
            pseudo: false,
            polar: false,
        };
        let mut len = domain.length();
        loop {
            len *= 0.5;
            let s = if end == 0 { lo + len } else { hi - len };
            if !(s > lo && s < hi) {
                return Ok(None);
            }
            if bend.is_some_and(|t| if end == 0 { t >= s } else { t <= s }) {
                return Ok(None);
            }
            let cut = if end == 0 { [lo, s] } else { [s, hi] };
            let Some(piece) = self.trimmed(k, cut[0], cut[1])? else {
                return Ok(None);
            };
            let size = ignored(piece.calculate_bounding_box(&piece.natural_interval(), request))?
                .and_then(|b| b.normal)
                .map(|b| b.size().length());
            if !size.is_some_and(|size| size >= zone) {
                return Ok(None);
            }
            if piece.small_radius(k)? != SmallRadius::Nowhere {
                continue;
            }
            let rest_ivl = if end == 0 { [s, hi] } else { [lo, s] };
            let Some(rest) = self.trimmed(k, rest_ivl[0], rest_ivl[1])? else {
                return Ok(None);
            };
            // the trims may snap the cut to a knot or drop a short end span: the pieces
            // must still meet at one parameter and span the curve
            let (p, r) = (piece.natural_interval(), rest.natural_interval());
            let (first, second) = if end == 0 { (p, r) } else { (r, p) };
            if first.min() != lo || first.max() != second.min() || second.max() != hi {
                continue;
            }
            return Ok(Some((piece, rest)));
        }
    }

    /// A copy trimmed to `[lo, hi]` ([`BSplineCurve::trim`]), or `None` where the trim
    /// fails.
    pub(crate) fn trimmed(&self, k: &Kernel, lo: f64, hi: f64) -> Result<Option<Self>> {
        let mut copy = self.clone();
        let mut interval = Extent1d::from_min_max(lo, hi);
        Ok(ignored(copy.trim(k, &mut interval, TrimMode::Notify))?.map(|()| copy))
    }

    /// The intersection step of [`BSplineCurve::trim_gap`], which `trim_gap` runs before
    /// it moves any end: the closest ends of this curve and `other`, both curves extended
    /// (G1, by 3% of their domain) past them, and the extensions intersected at a tolerance of
    /// five times the squared gap (as upstream). Not upstream as a function (the first half of `TrimGap`); made public so
    /// that a check of the contacts `trim_gap` uses runs this very step.
    ///
    /// # Errors
    ///
    /// As [`BSplineCurve::trim_gap`].
    pub fn trim_gap_intersection(
        &self,
        k: &Kernel,
        other: &Self,
        d_min: f64,
    ) -> Result<GapIntersection> {
        // only close gap if less than dMin
        let d_min_sq = d_min * d_min;

        // each failed step leaves the gap unfixed (returns 0), as the fork has it
        // (tangency-labs/smlib 8843967); upstream goes on with unset values
        macro_rules! or_unfixed {
            ($r:expr) => {
                match ignored($r)? {
                    Some(v) => v,
                    None => return Ok(GapIntersection::Failed),
                }
            };
        }

        // curve 0 start and end points
        let extent0 = self.natural_interval();
        let t0size = extent0.max() - extent0.min();
        let s0 = or_unfixed!(self.evaluate_point(extent0.min()));
        let e0 = or_unfixed!(self.evaluate_point(extent0.max()));

        // curve 1 start and end points
        let extent1 = other.natural_interval();
        let t1size = extent1.max() - extent1.min();
        let s1 = or_unfixed!(other.evaluate_point(extent1.min()));
        let e1 = or_unfixed!(other.evaluate_point(extent1.max()));

        // Extend curves based on closest endpoints by domain * 0.3
        let d_s0s1 = (s0 - s1).length_squared();
        let d_s0e1 = (s0 - e1).length_squared();
        let d_e0s1 = (e0 - s1).length_squared();
        let d_e0e1 = (e0 - e1).length_squared();
        let dmin = min2(min2(d_s0s1, d_s0e1), min2(d_e0s1, d_e0e1));

        // Test if Gap is greater than dMin
        if dmin > d_min_sq {
            return Ok(GapIntersection::TooLarge); // gap is too large to fix
        }
        if dmin < EFF_ZERO {
            return Ok(GapIntersection::NoGap); // curves have no gap
        }

        // figure out which end points to move
        let ext_case = if dmin >= d_s0s1 {
            1
        } else if dmin >= d_s0e1 {
            2
        } else if dmin >= d_e0s1 {
            3
        } else if dmin >= d_e0e1 {
            4
        } else {
            0
        };
        let start0 = ext_case == 1 || ext_case == 2;
        let end0 = ext_case == 3 || ext_case == 4;
        let start1 = ext_case == 1 || ext_case == 3;
        let end1 = ext_case == 2 || ext_case == 4;

        // extend the input curves past the ends with the smallest gaps
        let extend = |c: &Self, t: f64| c.create_extended_curve(t, ContinuityType::G1, true);
        let mut curve0e = None;
        let mut curve1e = None;
        if start0 {
            curve0e = or_unfixed!(extend(self, extent0.min() - 0.03 * t0size));
        }
        if end0 {
            curve0e = or_unfixed!(extend(self, extent0.max() + 0.03 * t0size));
        }
        if start1 {
            curve1e = or_unfixed!(extend(other, extent1.min() - 0.03 * t1size));
        }
        if end1 {
            curve1e = or_unfixed!(extend(other, extent1.max() + 0.03 * t1size));
        }
        let (Some(curve0e), Some(curve1e)) = (curve0e, curve1e) else {
            return Err(invalid(OP_GAP, "curve extension missing"));
        };

        // intersect the extended curves
        let tolerance = dmin * 5.0;
        let solutions = global_curve_intersect(
            k,
            &curve0e,
            &curve0e.natural_interval(),
            &curve1e,
            &curve1e.natural_interval(),
            tolerance,
        )?;
        Ok(GapIntersection::Intersected(Box::new(GapCurves {
            curves: [curve0e, curve1e],
            tolerance,
            solutions,
            ends: [[start0, end0], [start1, end1]],
            end_points: [[s0, e0], [s1, e1]],
        })))
    }

    /// Closes a gap below `d_min` between the closest ends of this curve and `other`
    /// (`TrimGap`): both curves are extended (G1, by 3% of their domain) past those
    /// ends and intersected ([`BSplineCurve::trim_gap_intersection`]), and the end control
    /// points are moved per `fix` (to the intersection, or to one curve's end). `false`
    /// when the gap is too large or the extensions do not intersect; `true` when there
    /// was no gap or it was closed.
    ///
    /// # Errors
    ///
    /// [`SolidError::Unported`] when the intersection of the extended curves reaches
    /// an unported unit; `InvalidInput` when an
    /// end point cannot be compared (NaN) or an extension is missing (upstream crashes).
    pub fn trim_gap(
        &mut self,
        k: &Kernel,
        other: &mut Self,
        fix: GapFix,
        d_min: f64,
    ) -> Result<bool> {
        // each failed step leaves the gap unfixed (returns 0), as the fork has it
        // (tangency-labs/smlib 8843967); upstream goes on with unset values
        macro_rules! or_unfixed {
            ($r:expr) => {
                match ignored($r)? {
                    Some(v) => v,
                    None => return Ok(false),
                }
            };
        }

        let GapCurves {
            curves: [mut curve0e, mut curve1e],
            solutions,
            ends: [[start0, end0], [start1, end1]],
            end_points: [[s0, e0], [s1, e1]],
            ..
        } = match self.trim_gap_intersection(k, other, d_min)? {
            GapIntersection::TooLarge | GapIntersection::Failed => return Ok(false),
            GapIntersection::NoGap => return Ok(true),
            GapIntersection::Intersected(g) => *g,
        };
        // failure - the extended curves don't intersect
        if solutions.is_empty() {
            return Ok(false);
        }

        // for every intersection
        for (solution_type, start, _) in &solutions {
            if *solution_type == SolutionType::SingleValue {
                let t0 = start.param(0)?; // 1st curve intersection param
                let t1 = start.param(1)?; // 2nd curve intersection param
                let extent0 = curve0e.natural_interval();
                let extent1 = curve1e.natural_interval();

                // Trim the domain of the two curves to the intersection
                let tmin0 = if start0 { t0 } else { extent0.min() };
                let tmax0 = if end0 { t0 } else { extent0.max() };
                let tmin1 = if start1 { t1 } else { extent1.min() };
                let tmax1 = if end1 { t1 } else { extent1.max() };

                let mut ext0 = Extent1d::from_min_max(tmin0, tmax0);
                let mut ext1 = Extent1d::from_min_max(tmin1, tmax1);
                or_unfixed!(curve0e.trim(k, &mut ext0, TrimMode::Notify));
                or_unfixed!(curve1e.trim(k, &mut ext1, TrimMode::Notify));

                // only do this once
                break;
            }
        }

        // Now lets average the two trimmed endpoints
        let extent0 = curve0e.natural_interval(); // after trimming
        let extent1 = curve1e.natural_interval();

        let mut p0 = Vec3::UNDEF;
        let mut p1 = Vec3::UNDEF;
        if start0 {
            p0 = or_unfixed!(curve0e.evaluate_point(extent0.min()));
        }
        if end0 {
            p0 = or_unfixed!(curve0e.evaluate_point(extent0.max()));
        }
        if start1 {
            p1 = or_unfixed!(curve1e.evaluate_point(extent1.min()));
        }
        if end1 {
            p1 = or_unfixed!(curve1e.evaluate_point(extent1.max()));
        }

        // the new common end point
        let mid = match fix {
            GapFix::ToThis => {
                if start0 {
                    s0
                } else {
                    e0
                }
            }
            GapFix::ToOther => {
                if start1 {
                    s1
                } else {
                    e1
                }
            }
            GapFix::Both => 0.5 * (p0 + p1),
        };

        // replace the endpoint of the original curves
        let form = ControlPointForm::NonRational;
        if start0 {
            or_unfixed!(self.set_control_point(form, 0, mid, 1.0));
        }
        if end0 {
            let last = self.number_control_points()?.wrapping_sub(1);
            or_unfixed!(self.set_control_point(form, last, mid, 1.0));
        }
        if start1 {
            or_unfixed!(other.set_control_point(form, 0, mid, 1.0));
        }
        if end1 {
            let last = other.number_control_points()?.wrapping_sub(1);
            or_unfixed!(other.set_control_point(form, last, mid, 1.0));
        }

        Ok(true) // success...we have modified the curves
    }

    /// The validity checks of the curve (`AssertValid`), reporting failures for `key`
    /// into `list`: the base curve checks (unless `level_given`), a NURB (test 0), end
    /// knot multiplicities `p + 1` (1), interior ones at most `p` (2), consistent knot
    /// and control point counts (16), coincident end control points (3, 4), and for a
    /// curve neither degenerate nor analytic: zero derivatives (5, 6) and kinks (7, 8)
    /// at interior knots of multiplicity `p`, vanishing first derivatives (11, 12),
    /// tiny radii of curvature (13, 14); then coincident interior control points (15).
    /// `true` when every check passes.
    ///
    /// # Errors
    ///
    /// Past the knot checks those of `SmCurve::GlobalPropertyAnalysis`. `k` gives the system zone tolerance of
    /// `SmTol::IsDegenerate(this)`.
    pub fn assert_valid(
        &self,
        k: &Kernel,
        list: Option<&mut AssertArray>,
        level_given: bool,
        key: ObjectKey,
    ) -> Result<bool> {
        let is_degenerate = |tol: f64| self.is_degenerate(k, tol, None);
        self.assert_valid_with(
            k,
            list,
            level_given,
            key,
            &DerivedOverrides {
                degree: None,
                analytic: curve_is_analytic(self),
                bounded: curve_is_bounded(self),
                is_degenerate: &is_degenerate,
                trim_surface: None,
                edge_ends: None,
            },
        )
    }

    /// [`BSplineCurve::assert_valid`] of a UV trim on `trim_surface`, its face's
    /// surface: the first derivative (11), radius of curvature (13) and coincident
    /// control point (15) tests measure the trim on that surface (WR-560; test 11,
    /// tangency-labs/solidcraft#23062).
    ///
    /// # Errors
    ///
    /// As [`BSplineCurve::assert_valid`], and those of the surface's evaluations
    /// ([`SolidError::Unported`] only; a failed evaluation leaves the trim unmapped).
    pub fn assert_valid_on(
        &self,
        k: &Kernel,
        list: Option<&mut AssertArray>,
        level_given: bool,
        key: ObjectKey,
        trim_surface: Option<&Surface>,
    ) -> Result<bool> {
        self.assert_valid_on_edge(k, list, level_given, key, trim_surface, None)
    }

    /// [`BSplineCurve::assert_valid_on`] of the 3D curve or a UV trim of an edge whose
    /// ends are `edge_ends` (read for WR-668's zero-speed tangent ends; `None` for a
    /// curve on no edge).
    ///
    /// # Errors
    ///
    /// As [`BSplineCurve::assert_valid_on`].
    pub(crate) fn assert_valid_on_edge(
        &self,
        k: &Kernel,
        list: Option<&mut AssertArray>,
        level_given: bool,
        key: ObjectKey,
        trim_surface: Option<&Surface>,
        edge_ends: Option<&EdgeEnds>,
    ) -> Result<bool> {
        let is_degenerate = |tol: f64| self.is_degenerate(k, tol, None);
        self.assert_valid_with(
            k,
            list,
            level_given,
            key,
            &DerivedOverrides {
                degree: None,
                analytic: curve_is_analytic(self),
                bounded: curve_is_bounded(self),
                is_degenerate: &is_degenerate,
                trim_surface,
                edge_ends,
            },
        )
    }

    /// [`BSplineCurve::assert_valid`] run for a class derived from `SmBSplineCurve`
    /// (an ellipse, ...): the virtual methods `AssertValid` calls come from `ovr`.
    /// The caller makes a missing NURB first (`MakeNurb` is virtual).
    ///
    /// # Errors
    ///
    /// As [`BSplineCurve::assert_valid`].
    pub(crate) fn assert_valid_with(
        &self,
        k: &Kernel,
        list: Option<&mut AssertArray>,
        level_given: bool,
        key: ObjectKey,
        ovr: &DerivedOverrides<'_>,
    ) -> Result<bool> {
        let mut list = list;
        let mut rtn = true;

        // call the base class AssertValid
        rtn &= if level_given {
            true
        } else {
            curve_assert_valid(self, list.as_deref_mut(), key)?
        };

        // (MakeNurb cannot build a missing NURB for a plain B-spline)

        /*  0 */
        // check for nonNULL m_pNurb pointer
        rtn &= bool_report(&mut list, key, 0, self.nurb.is_some())?;
        let Some(cur) = self.nurb.as_ref() else {
            return Ok(rtn);
        };

        // Check knot vector
        let (knots, mults) = self.knots(None)?;
        let num_knots = knots.len();
        let mult = |i: usize| {
            mults
                .get(i)
                .copied()
                .ok_or_else(|| invalid(OP_ASSERT, "missing multiplicity"))
        };

        /*  1 */
        // check end knots for expected multiplicity count == Degree + 1
        let deg = match ovr.degree {
            Some(d) => d,
            None => self.degree()?,
        };
        let ends_ok = mult(0)? == deg + 1 && mult(num_knots.wrapping_sub(1))? == deg + 1;
        rtn &= bool_report(&mut list, key, 1, ends_ok)?;
        if !rtn {
            return Ok(rtn);
        }

        /*  2 */
        // check internal knots for multiplicty count limit <= Degree
        for idx in 1..num_knots.saturating_sub(1) {
            let ok = mult(idx)? <= deg;
            rtn &= bool_report(&mut list, key, 2, ok)?;
        }
        if !rtn {
            return Ok(rtn);
        }

        /* 16 */
        // check number of knots consistent with number of ControlPoints and degree
        let counts_ok = cur.m() + 1 == cur.n() + 1 + cur.degree() + 1;
        rtn &= bool_report(&mut list, key, 16, counts_ok)?;
        if !rtn {
            return Ok(rtn);
        }

        // check for coincident end control points when the curve is not degenerate
        let degenerate = tol_is_degenerate(k, ovr.is_degenerate)?;
        let pw = cur.cpts();
        let cpt = |i: usize| {
            pw.get(i)
                .copied()
                .ok_or_else(|| invalid(OP_ASSERT, "control point index out of range"))
        };
        if !degenerate {
            // for now - allow endPair ControlPoint coincidence, but output a warning

            // check for start ControlPoint coincidence
            let euclid = cpt(0)?.to_euclid();
            let start_scaled_zero = EFF_ZERO * (1.0 + euclid.max_dimension());
            let start_cpt_dist = dist_cpt_cpt(cpt(0)?, cpt(1)?);

            // not upstream (WR-668): not at a zero-speed tangent end, whose first two
            // control points coincide by construction (the fork's ecf1963)
            if is_zero_to_tol(start_cpt_dist, start_scaled_zero)
                && !is_zero_speed_tangent_end(self, 0, start_scaled_zero, ovr.edge_ends)?
            {
                /*  3 */
                let ok = !is_zero_to_tol(start_cpt_dist, start_scaled_zero);
                rtn &= report(
                    &mut list,
                    key,
                    3,
                    ok,
                    start_scaled_zero,
                    start_cpt_dist,
                    |_| {},
                )?;
            }

            // check for end ControlPoint coincidence
            let i_n = cur.n();
            let euclid = cpt(i_n)?.to_euclid();
            let end_scaled_zero = EFF_ZERO * (1.0 + euclid.max_dimension());
            let end_cpt_dist = dist_cpt_cpt(cpt(i_n.wrapping_sub(1))?, cpt(i_n)?);
            // not upstream (SCX catalogue 139): the end pair is tested and reported as the
            // start pair is, with the same zero-speed tangent end exemption. Upstream tested
            // and reported the start pair's values here, so coincident last control points
            // passed whenever the first two did not coincide.
            if is_zero_to_tol(end_cpt_dist, end_scaled_zero)
                && !is_zero_speed_tangent_end(self, 1, end_scaled_zero, ovr.edge_ends)?
            {
                /*  4 */
                let ok = !is_zero_to_tol(end_cpt_dist, end_scaled_zero);
                rtn &= report(&mut list, key, 4, ok, end_scaled_zero, end_cpt_dist, |_| {})?;
            }
        }

        // Check for kinks at internal knot multiplicities; skip kink and zero
        // internal 1st derivative checks for degenerate and analytic curves.
        let analytic = ovr.analytic;

        // for debug - data at failing tests
        let dim = self.dim;
        // closed-form lower bounds of this curve's speed and radius (#11574): a shortcut
        // that never changes a result, taken only with `Kernel::memoize_curve_caches`
        // (off, every search runs in full, to check that)
        let bounds = if k.memoize_curve_caches {
            span_bounds(cur)
        } else {
            None
        };
        // (#11574 for every degree) the enclosed bounds, asked only where the closed form
        // does not cover the curve and a search would otherwise run
        let enclosed = |c: &BSplineCurve, domain: &Extent1d, speed: f64, radius: f64| {
            if k.memoize_curve_caches {
                enclosed_bounds(c, domain, speed, radius)
            } else {
                None
            }
        };
        if !degenerate && !analytic {
            // for non degenerate curves
            let mut idx = 1usize;
            while idx < num_knots.saturating_sub(1) && rtn {
                let i = idx;
                idx += 1;

                // skip knots with low mults that guarantee C1 or better continuity
                if mult(i)? < deg {
                    continue;
                }

                // Lower interval evaluation (status ignored upstream; a failure fails
                // test 5/6, as the fork, tangency-labs/smlib 8843967)
                let param = knots.get(i).copied().unwrap_or(UNDEF_DOUBLE);
                let eval1 = ignored(self.evaluate(param, 1, false, false))?;
                let (v1_len, unit1) = match eval1 {
                    Some(v) => {
                        let dir = v.get(1).copied().unwrap_or(Vec3::UNDEF);
                        (dir.length(), dir.unitize().ok())
                    }
                    None => (UNDEF_DOUBLE, None),
                };
                let Some(u1) = unit1 else {
                    let test = if dim == 2 {
                        Some(5)
                    } else if dim == 3 {
                        Some(6)
                    } else {
                        None
                    };
                    if let Some(t) = test {
                        rtn &= report(&mut list, key, t, false, EFF_ZERO, UNDEF_DOUBLE, |r| {
                            r.set_owner_param(Point2::new(param, 0.0));
                            r.set_value(v1_len);
                        })?;
                    }
                    // skip further checks - only need to report the 1st problem
                    continue;
                };

                // upper interval eval
                let eval2 = ignored(self.evaluate(param, 1, true, false))?;
                let (v2_len, unit2) = match eval2 {
                    Some(v) => {
                        let dir = v.get(1).copied().unwrap_or(Vec3::UNDEF);
                        (dir.length(), dir.unitize().ok())
                    }
                    None => (UNDEF_DOUBLE, None),
                };
                let Some(u2) = unit2 else {
                    let test = if dim == 2 {
                        Some(5)
                    } else if dim == 3 {
                        Some(6)
                    } else {
                        None
                    };
                    if let Some(t) = test {
                        report(&mut list, key, t, false, EFF_ZERO, UNDEF_DOUBLE, |r| {
                            r.set_owner_param(Point2::new(param, 0.0));
                            r.set_value(v2_len);
                        })?;
                    }
                    rtn = false;
                    // skip further checks - only need to report the 1st problem
                    continue;
                };

                // Check the angle between the unitized 1st derivatives
                let mut dot = u1.dot(u2);

                // Not upstream: a UV trim turns a corner where it crosses a knot line
                // across which its face's surface is only C0 in its parameters, and its
                // image on the surface is smooth there. A trim's turn is a kink only
                // where its image turns: each tangent mapped by the surface's first
                // derivatives on the side its piece lies on (off such a line the two
                // sides are one, and the image turns as the trim does).
                if dot < COSINE_TOL && dim == 2 {
                    if let Some(surface) = ovr.trim_surface {
                        if let Some(on_surface) = trim_turn_on_surface(k, surface, self, param)? {
                            dot = on_surface;
                        }
                    }
                }

                // when angle between lower and upper ivl 1st Derivs is too big - not G1
                if dot < COSINE_TOL {
                    let max_sin_ang_rad_param = param;
                    let test = if dim == 2 {
                        Some(7)
                    } else if dim == 3 {
                        Some(8)
                    } else {
                        None
                    };
                    if let Some(t) = test {
                        let ok = dot > COSINE_TOL;
                        report(&mut list, key, t, ok, COSINE_TOL, dot, |r| {
                            r.set_owner_param(Point2::new(max_sin_ang_rad_param, 0.0));
                            r.set_value(dot);
                        })?;
                    }
                    rtn = false;
                    // (upstream continues: only the 1st problem is reported)
                }
            }

            // Check for nonregular curve: vanishing first derivative. Allow zero 1st
            // derivatives at the NaturalParameter ends of the curve.

            // Get a representive size (status ignored upstream; an unsized curve fails
            // test 11/12 and skips the derivative and radius analyses, as the fork,
            // tangency-labs/smlib 8843967)
            let domain = self.natural_interval();
            let bbox_opt = ignored(self.calculate_bounding_box(
                &domain,
                BoundingBoxRequest {
                    normal: true,
                    pseudo: false,
                    polar: false,
                },
            ))?
            .and_then(|b| b.normal);
            let sized = bbox_opt.is_some();
            rtn &= report(
                &mut list,
                key,
                if dim == 2 { 11 } else { 12 },
                sized,
                UNDEF_DOUBLE,
                UNDEF_DOUBLE,
                |_| {},
            )?;
            let size_xyz = bbox_opt.map_or(0.0, |b| b.size().length());
            let size_t = domain.length();

            // finite curves: proportional to the average curve speed; else absolute
            let bounded = ovr.bounded;
            let (tol, min_sep) = if bounded {
                bounded_scale(size_xyz, size_t)
            } else {
                (1e-03, 5.0)
            };

            // Not upstream (fork tangency-labs/smlib b4f8c57, WR-560): a UV trim's lengths
            // are those of its face's surface. The trim is mapped by the surface's first
            // fundamental form at its middle: test 13 runs on the mapped trim, and test 11
            // takes its tolerance on the surface from the mapped box (#23062). A mapped trim
            // that cannot be sized fails test 13 (reported there) and is not analysed.
            let mut has_metric = false;
            let mut mapped: Option<BSplineCurve> = None;
            let mut mapped_size: Option<f64> = None;
            if sized {
                if let Some(l) = trim_metric(k, self, bounded, ovr.trim_surface, &domain)? {
                    has_metric = true;
                    mapped = mapped_trim(self, l);
                    let mapped_box = match mapped.as_ref() {
                        Some(m) => ignored(m.calculate_bounding_box(
                            &domain,
                            BoundingBoxRequest {
                                normal: true,
                                pseudo: false,
                                polar: false,
                            },
                        ))?
                        .and_then(|b| b.normal),
                        None => None,
                    };
                    mapped_size = mapped_box.map(|b| b.size().length());
                }
            }
            // the search reports its own status (as the fork, tangency-labs/smlib
            // 8843967), so it always runs on a sized curve; a regular clamped degree-1
            // non-rational B-spline has constant speed >= tol on every span, so the
            // global search succeeds with no below-tolerance solution.
            let solutions = if sized {
                // Not upstream (#11574): a curve proved to move faster than `tol` everywhere
                // has no solution the test below could fail, so the search is not run
                let (first_derivs_ok, sols) = if bounds.is_some_and(|b| bound_clears(b.speed, tol))
                    || (bounds.is_none()
                        && enclosed(self, &domain, tol, 0.0)
                            .is_some_and(|b| bound_clears(b.speed, tol)))
                    || (k.memoize_curve_caches
                        && linear_bspline_min_speed(self, &domain)
                            .is_some_and(|s| bound_clears(s, tol)))
                {
                    (true, Vec::new())
                } else {
                    global_property_analysis(
                        k,
                        self,
                        &domain,
                        CurveProperty::MinimizeFirstDerivative,
                        min_sep,
                    )?
                };
                rtn &= report(
                    &mut list,
                    key,
                    if dim == 2 { 11 } else { 12 },
                    first_derivs_ok,
                    tol,
                    UNDEF_DOUBLE,
                    |_| {},
                )?;
                sols
            } else {
                Vec::new()
            };

            // Not upstream (#23062): a UV trim measured on its surface moves slowly only
            // where its image on the surface does. On a face whose parameters have very
            // different lengths on the surface, a trim running along the long one reads as
            // nearly stopped in (u, v) and is not. A solution below `tol` is passed over
            // only where the image's speed |d/dt S(c(t))| is proved by a rounded-interval
            // bound on its composed coefficients to be at least the tolerance on the
            // surface (the mapped box's, as test 13's) over the whole trim
            // ([`speed_clears_on_surface`]). The mapping only sizes that tolerance: whether
            // the trim is slow is decided on its image, never by the constant metric (exact
            // on a plane only). Anything the bound does not prove is reported as before.
            let surface_speed_tol = match (ovr.trim_surface, mapped_size) {
                (Some(surface), Some(size)) if dim == 2 => {
                    Some((surface, bounded_scale(size, size_t).0))
                }
                _ => None,
            };
            // the whole trim, certified once
            let mut speed_whole_clears: Option<bool> = None;

            // The solution value is not necessarily the length of the first
            // derivative, so evaluate it at the solution parameter.
            for (n, start) in solutions.iter().enumerate() {
                if n % 1024 == 0 {
                    k.check_cancelled(OP_ASSERT)?;
                }
                // solution parameter value
                let param = start.param(0)?;

                // skip solutions on the natural boundary ends - they are not a problem
                if domain
                    .is_value_on_boundary(param, EFF_ZERO * (1.0 + domain.length()))
                    .0
                {
                    continue;
                }

                // 1stDeriv magnitude
                let eval = ignored(self.evaluate(param, 1, false, false))?;
                let (evaluated, deriv_length) = match eval {
                    Some(pt_der) => (true, pt_der.get(1).copied().unwrap_or(Vec3::UNDEF).length()),
                    None => (false, UNDEF_DOUBLE),
                };

                // (above) a UV trim proved to move fast enough on its surface
                if evaluated && deriv_length < tol {
                    if let Some((surface, surface_tol)) = surface_speed_tol {
                        let clears = if let Some(c) = speed_whole_clears {
                            c
                        } else {
                            let c = speed_clears_on_surface(
                                k,
                                self,
                                surface,
                                domain.min(),
                                domain.max(),
                                surface_tol,
                            )?;
                            speed_whole_clears = Some(c);
                            c
                        };
                        if clears {
                            continue;
                        }
                    }
                }

                // check 1stDeriv > tolerance; a derivative that cannot be evaluated fails
                // too (the fork, tangency-labs/smlib 8843967)
                if !evaluated || deriv_length < tol {
                    let min_1st_deriv_param = param;
                    let test = if dim == 2 {
                        Some(11)
                    } else if dim == 3 {
                        Some(12)
                    } else {
                        None
                    };
                    if let Some(t) = test {
                        let ok = evaluated && deriv_length >= tol;
                        rtn &= report(&mut list, key, t, ok, tol, deriv_length, |r| {
                            r.set_owner_param(Point2::new(min_1st_deriv_param, 0.0));
                            r.set_value(deriv_length);
                        })?;
                    }
                    // only need to report one problem
                    break;
                }
            }

            // A radius is a length, so a short parameter span cannot raise its
            // threshold as it raises the speed threshold. For a UV trim, the
            // mapped box gives that length in model units (WR-560).
            let mut radius_tol = if bounded {
                bounded_radius_tol(size_xyz, size_t)
            } else {
                tol
            };
            let (mut radius_sized, mut radius_sep) = (sized, min_sep);
            if has_metric {
                radius_sized = mapped_size.is_some();
                rtn &= bool_report(&mut list, key, 13, radius_sized)?;
                if let Some(size) = mapped_size {
                    radius_tol = bounded_radius_tol(size, size_t);
                    radius_sep = bounded_scale(size, size_t).1;
                }
            }
            let copy_curve = mapped.as_ref().unwrap_or(self);

            // Another type of kink check: vanishing radius of curvature.
            let mut radii = false;
            // (the search reports its own status, as the fork, tangency-labs/smlib 8843967)
            let solutions = if radius_sized {
                // Not upstream (#11574): a curve proved to have no radius of curvature below
                // `radius_tol` has no solution the test below could fail
                let clears = k.memoize_curve_caches
                    && (copy_curve
                        .nurb
                        .as_ref()
                        .and_then(span_bounds)
                        .is_some_and(|b| bound_clears(b.radius, radius_tol))
                        || linear_bspline_min_speed(copy_curve, &domain).is_some()
                        || (copy_curve.nurb.as_ref().and_then(span_bounds).is_none()
                            && enclosed(copy_curve, &domain, 0.0, radius_tol)
                                .is_some_and(|b| bound_clears(b.radius, radius_tol))));
                let (radii_ok, sols) = if clears {
                    (true, Vec::new())
                } else {
                    global_property_analysis(
                        k,
                        copy_curve,
                        &domain,
                        CurveProperty::MinimizeRadiusOfCurvature,
                        radius_sep,
                    )?
                };
                // Not upstream (#29630): the control points' box is at least the curve's, so
                // a radius that clears its tolerance clears the curve's own. One that does
                // not is held to the curve's own size, which is the same however the curve
                // is written ([`curve_box_diagonal`]).
                if bounded && sols.iter().any(|s| s.solution_value < radius_tol) {
                    let control = if has_metric {
                        mapped_size.unwrap_or(size_xyz)
                    } else {
                        size_xyz
                    };
                    let size = curve_box_diagonal(copy_curve, &domain, control);
                    radius_tol = bounded_radius_tol(size, size_t);
                }
                radii = radii_ok;
                rtn &= report(
                    &mut list,
                    key,
                    if dim == 2 { 13 } else { 14 },
                    radii,
                    radius_tol,
                    UNDEF_DOUBLE,
                    |_| {},
                )?;
                if radii {
                    sols
                } else {
                    Vec::new()
                }
            } else {
                Vec::new()
            };

            // (upstream compares before setting the minimum radius, so the test never
            // fires; here it is read first: WR-382, tangency-labs/solidcore#475)
            //
            // Not upstream (fork tangency-labs/smlib ecf1963, WR-668): at a
            // zero-speed tangent end the radius vanishes as |t - t_end|. A solution below
            // the tolerance within the stretch where that growth puts it below is that
            // growth and is passed over; the first other solution is read instead.
            let mut stretch = [-1.0, -1.0];
            if radii {
                for (end, slot) in stretch.iter_mut().enumerate() {
                    let i = if end == 0 { 0 } else { cur.n() };
                    let end_cpt = cpt(i)?.to_euclid();
                    let scaled_zero = EFF_ZERO * (1.0 + end_cpt.max_dimension());
                    if is_zero_speed_tangent_end(self, end, scaled_zero, ovr.edge_ends)? {
                        if let Some(s) = zero_speed_radius_stretch(copy_curve, end, radius_tol)? {
                            // Preserve WR-668 for tangent supports: their endpoint
                            // stretch is the existing contract, including singular UV
                            // trims of tangent end ribs. Only the new planar-outline
                            // exemption needs the additional whole-stretch certificate.
                            let tangent = ovr
                                .edge_ends
                                .and_then(|edge| edge.faces_tangent.get(end))
                                .is_some_and(|t| matches!(t, Ok(true)));
                            let certified = tangent
                                || match ovr.trim_surface {
                                    Some(surface) => stretch_clears_on_surface(
                                        k, self, surface, &domain, end, s, radius_tol,
                                    )?,
                                    None => stretch_clears(
                                        k, copy_curve, None, &domain, end, s, radius_tol,
                                    )?,
                                };
                            if certified {
                                *slot = s;
                            }
                        }
                    }
                }
            }
            // Not upstream: a UV trim measured on its surface (WR-560) has a small
            // radius only where its image on the surface has one. The constant metric
            // of `trim_metric` is exact on a plane only: near a singular point of the
            // surface (a sphere's pole) it overstates the steps along the collapsing
            // direction, and the exact trim of a smooth curve passing near the pole
            // turns there through up to half a period over a few times the pole's
            // distance. A solution below the tolerance is passed over only where the
            // image on the surface is proved to have a radius of at least the tolerance
            // over the whole trim, its zero-speed end stretches to at least half the
            // growth line they stand for ([`radius_clears_on_surface`],
            // [`stretch_clears_on_surface`]). The bound covers the whole trim, not only
            // the solution's neighbourhood: the analysis finds solutions on the mapped
            // trim, and a corner that is sharp on the surface can read above the
            // tolerance mapped (where a step in u is shorter on the surface than at the
            // trim's middle) and be no solution at all.
            let on_surface = match (mapped.as_ref(), ovr.trim_surface) {
                (Some(_), Some(surface)) => Some(surface),
                _ => None,
            };
            let mut first = solutions.first();
            if stretch.iter().any(|&s| s >= 0.0) || on_surface.is_some() {
                first = None;
                let mut params = Vec::new();
                for s in &solutions {
                    params.push(s.param(0)?);
                }
                // the whole trim, certified once
                let mut whole_clears: Option<bool> = None;
                for (n, (s, &p)) in solutions.iter().zip(&params).enumerate() {
                    if n % 1024 == 0 {
                        k.check_cancelled(OP_ASSERT)?;
                    }
                    let growth = (p - domain.min()).abs() <= stretch[0]
                        || (p - domain.max()).abs() <= stretch[1];
                    let smooth_on_surface = match on_surface {
                        Some(surface) if s.solution_value < radius_tol && !growth => {
                            if let Some(c) = whole_clears {
                                c
                            } else {
                                let lo = domain.min() + max2(stretch[0], 0.0);
                                let hi = domain.max() - max2(stretch[1], 0.0);
                                let mut c =
                                    radius_clears_on_surface(k, self, surface, lo, hi, radius_tol)?;
                                // the zero-speed stretches: on the surface, at least half
                                // the growth line they stand for
                                for (end, &len) in stretch.iter().enumerate() {
                                    if c && len >= 0.0 {
                                        c = stretch_clears_on_surface(
                                            k, self, surface, &domain, end, len, radius_tol,
                                        )?;
                                    }
                                }
                                whole_clears = Some(c);
                                c
                            }
                        }
                        _ => false,
                    };
                    if !(s.solution_value < radius_tol && (growth || smooth_on_surface)) {
                        first = Some(s);
                        break;
                    }
                }
            }
            let first_radius = first.map_or(BIG_DOUBLE, |s| s.solution_value);
            let min_radius = first_radius;
            if min_radius < radius_tol {
                let min_radius_param = match first {
                    Some(s) => s.param(0)?,
                    None => 0.0,
                };
                let test = if dim == 2 {
                    Some(13)
                } else if dim == 3 {
                    Some(14)
                } else {
                    None
                };
                if let Some(t) = test {
                    let ok = min_radius >= radius_tol;
                    report(&mut list, key, t, ok, radius_tol, min_radius, |r| {
                        r.set_owner_param(Point2::new(min_radius_param, 0.0));
                    })?;
                }
                rtn = false;
            }
        }

        /* 15 */
        // Are Curve Internal ControlPoints Coincident
        let pole_tol = ZONE_TOL_3D / 10.0;
        // Not upstream (fork tangency-labs/smlib 54ca3e0, WR-560): the tolerance is
        // a length, and a UV trim's control points are measured as lengths on its face's
        // surface, as the radius test above.
        let mut pole_curve: Option<BSplineCurve> = None;
        let interval = self.natural_interval();
        if let Some(l) = trim_metric(k, self, ovr.bounded, ovr.trim_surface, &interval)? {
            pole_curve = mapped_trim(self, l);
        }
        let has_internal_pole = pole_curve
            .as_ref()
            .unwrap_or(self)
            .has_internal_pole(k, pole_tol)?;
        rtn &= report(
            &mut list,
            key,
            15,
            !has_internal_pole,
            pole_tol,
            UNDEF_DOUBLE,
            |_| {},
        )?;

        Ok(rtn)
    }

    /// Whether the control polygon of this 2D (UV trim) curve stays clear of a jump
    /// across a periodic boundary of the surface domain `surface_uv_domain`
    /// (`AssertNoPeriodicJump`): `false` when two consecutive control points differ by
    /// at least nine tenths of the domain length in a direction the surface is closed
    /// in (`surface_closed_u` / `surface_closed_v`). A curve that is not 2D, a surface
    /// closed in neither direction and a two-point polygon are `true`.
    ///
    /// # Errors
    ///
    /// `SM_ERR` without a NURB (upstream makes one or dereferences `NULL`; a plain
    /// B-spline cannot make one); those of [`BSplineCurve::polygon`].
    pub fn assert_no_periodic_jump(
        &self,
        surface_closed_u: bool,
        surface_closed_v: bool,
        surface_uv_domain: &Extent2d,
    ) -> Result<bool> {
        // return value
        let mut rtn = true;

        // no work - not 2d, not periodic
        if self.dim() != 2 || (!surface_closed_u && !surface_closed_v) {
            return Ok(true);
        }

        // get curve control points in 2d euclidean space (the NURB is made by the
        // caller, `assert_no_periodic_jump_of`, for the kinds that can make one)
        let ivl = self.natural_interval();
        let polygon = self.polygon(&ivl)?;

        // no work - single pair control point curves are assumed to not jump boundaries
        if polygon.len() == 2 {
            return Ok(true);
        }

        // get slightly shortened surface periods
        let period_u = 0.9 * surface_uv_domain.x_length();
        let period_v = 0.9 * surface_uv_domain.y_length();

        // for every pair of control Points
        for pair in polygon.windows(2) {
            let (Some(a), Some(b)) = (pair.first(), pair.get(1)) else {
                continue;
            };
            let jump_u = (b.x - a.x).abs();
            let jump_v = (b.y - a.y).abs();

            // look for a potential bad U Jump
            if surface_closed_u && jump_u >= period_u {
                rtn = false;
            }
            if surface_closed_v && jump_v >= period_v {
                rtn = false;
            }
        }

        // all done
        Ok(rtn)
    }
}

/// `pUVTrimCurve->AssertNoPeriodicJump(bClosedU, bClosedV, rSurfaceUVDomain)` for a
/// curve of any B-spline kind: [`BSplineCurve::assert_no_periodic_jump`] of its
/// `SmBSplineCurve` part, a line's NURB made on a copy first (`GetPolygon`'s
/// `GetOrCreateGwNurbPointer`; upstream makes it on the curve itself).
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for a curve that is not an `SmBSplineCurve` (upstream's
/// UV trim curves always are); those of [`BSplineCurve::assert_no_periodic_jump`].
pub fn assert_no_periodic_jump_of(
    curve: &Curve,
    surface_closed_u: bool,
    surface_closed_v: bool,
    surface_uv_domain: &Extent2d,
) -> Result<bool> {
    use crate::curve::curve::p2::CurveKind;
    let base = match curve.kind() {
        CurveKind::BSpline(c) => std::borrow::Cow::Borrowed(c),
        CurveKind::Line(c) => c.base_with_nurb()?,
        CurveKind::Ellipse(c) => std::borrow::Cow::Borrowed(c.base()),
        CurveKind::Parabola(c) => std::borrow::Cow::Borrowed(c.base()),
        CurveKind::Hyperbola(c) => std::borrow::Cow::Borrowed(c.base()),
        _ => {
            return Err(SolidError::invalid_input(
                "nurbs::b_spline_curve::p3::assert_no_periodic_jump",
                "the curve is not an SmBSplineCurve",
            ));
        }
    };
    base.assert_no_periodic_jump(surface_closed_u, surface_closed_v, surface_uv_domain)
}

#[cfg(test)]
#[path = "p3_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): S4, T1.
