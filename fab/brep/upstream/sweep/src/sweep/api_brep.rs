//! High-level B-rep sweeps (`SM_API`): linear, rotational, draft (taper), pipe and
//! curve sweeps of profile curves, faces or edges into solids, sweeps along a planar
//! path, and non-manifold translational and rotational sweeps of a B-rep's own faces,
//! edges and vertices.
//!
//! Upstream: `source/SM_API/src/SmApiBrep.cpp`, `source/SM_API/inc/SmApiBrep.h`.
//!
//! | Rust                                         | Upstream                                       |
//! |----------------------------------------------|------------------------------------------------|
//! | `copy_curves_for_consuming_sweep` (private)  | `SmApiCopyCurvesForConsumingSweep` (static)    |
//! | [`create_linear_sweep`]                      | `SmApiCreateLinearSweep`                       |
//! | [`create_rotational_sweep`]                  | `SmApiCreateRotationalSweep`                   |
//! | [`create_draft_sweep`]                       | `SmApiCreateDraftSweep`                        |
//! | [`create_pipe_sweep`]                        | `SmApiCreatePipeSweep`                         |
//! | [`create_sweep_along_planar_path`]           | `SmApiCreateSweepAlongPlanarPath`              |
//! | [`create_curve_sweep`], [`CurveSweep`]       | `SmApiCreateCurveSweep`                        |
//! | [`create_curve_sweep_with_placements`], [`PlacedCurveSweep`] | `SmApiCreateCurveSweep` with the SolidCraft fork's `pOptPlacements` |
//! | [`create_curve_sweep_from_faces`]            | `SmApiCreateCurveSweepFromFaces`               |
//! | [`create_curve_sweep_from_edges`]            | `SmApiCreateCurveSweepFromEdges`               |
//! | [`create_taper_extrude`]                     | `SmApiCreateTaperExtrude`                      |
//! | [`create_taper_extrude_with_corner`], [`TaperExtrude`] | `SmApiCreateTaperExtrude` (fork: `eCorner`, `pOptRefusal`, `pOptRefusedCorner`) |
//! | [`create_taper_extrude_along`]               | `SmApiCreateTaperExtrude` (not upstream: the normal given, #29562) |
//! | [`create_linear_sweep_with_repetitions`]     | `SmApiCreateLinearSweepWithRepetitions`        |
//! | [`create_rotational_sweep_with_repetitions`] | `SmApiCreateRotationalSweepWithRepetitions`    |
//! | `selection_is_owned_by` (private)            | `smApiSweepSelectionIsOwnedBy` (static template) |
//! | [`non_manifold_sweep`], [`SweepSelection`], [`RegionBrep`] | `SmApiNonManifoldSweep`          |
//! | [`non_manifold_rotational_sweep`]            | `SmApiNonManifoldRotationalSweep`              |
//!
//! Deviations:
//! - **Out-params.** The created B-rep (and, for the curve sweeps, its start, side and
//!   end faces) is the return value; on failure there is none (upstream clears
//!   `rpResult`). The optional face arrays of the curve sweeps are always returned.
//! - **Context.** `SmApiGetOrCreateContext()` is the caller's [`Kernel`], used for the
//!   curve copies.
//! - **Cached topology.** Every returned B-rep has the port's own cached fields
//!   ([`crate::topology::Edge::vertices`], `Face::shell`, ..., not maintained by topology
//!   edits) rewritten from its use links by [`Brep::refresh_cached_topology`]; nothing
//!   else changes.
//! - **Pointers.** A `NULL` curve that upstream tests for is `None`: the entries of the
//!   consumed curve arrays (copied first, `SM_ERR_INVALID_INPUT` for `NULL`), the
//!   entries of a curve-sweep profile (passed on, upstream skips them), and the path,
//!   scale-reference and scale curves of the curve and pipe sweeps. The profile and
//!   path curves of [`create_sweep_along_planar_path`], which upstream dereferences
//!   unchecked, are references. Upstream's path and scale curves are
//!   `SmBSplineCurve*`, which includes lines and ellipses; they are [`Curve`]s here.
//!   The faces and edges of the curve sweeps are ids into
//!   the caller's [`Brep`]. A `NULL` `pOptions` is `None` (the default options).
//! - **Types.** `SmBoolean` flags are `bool` (`bCornerType` of
//!   [`create_draft_sweep`]: any non-zero value is a fillet corner); the cap selectors
//!   `iCapEnds` / `iEndCaps` stay `i32`; `ULONG` repetition counts are `u64`.
//! - **Statuses.** `SM_ERR_INVALID_INPUT` is [`SolidError::InvalidInput`]; errors of
//!   the curve copies pass through unchanged (`SM_ERR` for a curve kind without
//!   `Copy`, e.g. a Hermite curve).
//! - **Non-manifold sweeps.** [`non_manifold_sweep`] and
//!   [`non_manifold_rotational_sweep`] sweep the caller's B-rep in place
//!   (`pBrepToSweep`) through a [`PrimitiveModel`] over it, into its infinite region.
//!   `pRegionBrep` is `region`: `None` is `NULL`, [`RegionBrep::Swept`] is
//!   `pBrepToSweep` itself (`&mut` and `&` borrows of one B-rep cannot coexist) and
//!   [`RegionBrep::Other`] another B-rep, which is `SM_ERR_INVALID_INPUT`
//!   (`source/SM_API/src/SmApiBrep.cpp:1822`, `:1881`). The
//!   selections are ids into it ([`SweepSelection`]); a `None` entry is a `NULL`
//!   handle, and every entry must be live topology of the B-rep. On an error after
//!   validation the B-rep keeps the sweep's partial edits, as upstream.
//! - **Attributes.** A B-rep owns its attributes ([`Brep::add_attribute`]). The
//!   non-manifold sweeps carry the swept B-rep's attributes through the sweep's
//!   copies, splits, merges and deletions as upstream's notifications do, through
//!   [`PrimitiveModel`]'s attribute store. The curve sweeps from faces and edges copy
//!   only the edges' curves, as upstream, so the result carries none of the input
//!   objects' attributes (upstream's would sit on the curves, which hold no
//!   attributes here) and the inputs keep theirs.
//! - Every entry point validates and copies its inputs as upstream, then runs the
//!   `SmPrimitiveCreation` method it wraps on a new B-rep through a
//!   [`PrimitiveModel`]. Path and scale curves become their `SmBSplineCurve` part.
//!   The faces and edges of the curve sweeps are `(&Brep, id)` pairs: upstream
//!   objects reach their own B-rep.
//! - **SolidCraft fork (tangency-labs/smlib 5d3939e, WR-523, #1450).** The fork's
//!   optional `pOptPlacements` output of `SmApiCreateCurveSweep` is the sibling
//!   [`create_curve_sweep_with_placements`], so [`create_curve_sweep`] keeps its
//!   signature and does no extra work; the fork's `bProfileAtPathStart` is
//!   [`SweepOptions::profile_at_path_start`] (WR-522), off by default.
//! - Cancellation: a sweep under a fired cancel token (#2136, #2372) returns `Cancelled`, not `Ok`.
//! - **A pipe past a bend's centre (WR-774, tangency-labs/solidcraft#13766).**
//!   [`create_pipe_sweep`] refuses, as `InvalidInput`, a radius that reaches the centre of a
//!   bend in its path. Upstream checks only that the radius is above zero, and builds that
//!   pipe with its wall folded through itself.
//! - **A face swept into its own body (tangency-labs/solidcraft#21673).**
//!   [`non_manifold_sweep`] sweeps into the B-rep's infinite region, so it refuses, as
//!   [`SweepFailure::FaceSweptIntoBody`] (`brep` unchanged), a selected planar face of a
//!   solid that the translation carries against its outward normal, into the body.
//!   Upstream sweeps it anyway and returns success with a slab inside the body whose side
//!   faces lie on the body's own faces (`TestSmNonManifoldSweep` sweeps a box's face
//!   `z = 0` along `+z`).

use crate::curve::curve::p2::CurveKind;
use crate::curve::curve::Curve;
use crate::error::sweep::SweepFailure;
use crate::error::{EntityRef, Result, SolidError};
use crate::geom::axis2_placement::Axis2Placement;
use crate::geom::tol::ZONE_TOL_3D;
use crate::geom::vector3d::{Point3, Vec3};
use crate::kernel::Kernel;
use crate::nurbs::b_spline_curve::p1::BSplineCurve;
use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
use crate::nurbs::knots::Side;
use crate::primitive::primitive_creation::model::PrimitiveModel;
use crate::primitive::primitive_creation::p1::PrimitiveCreation;
use crate::primitive::primitive_creation::p3::RepeatedSweepOptions;
use crate::primitive::primitive_creation::SweepOptions;
use crate::surface::surface::{Surface, SurfaceKind};
use crate::sweep::rotational_sweep_geometry::RotationalSweepGeometry;
use crate::sweep::topology_sweep::engine::SweepTargets;
use crate::sweep::topology_sweep::geometry::SweepGeometry;
use crate::sweep::topology_sweep::{TopologySweep, TopologySweepOptions};
use crate::sweep::trans_sweep_geometry::TranslationalSweepGeometry;
use crate::topology::brep::p1::is_live_topology_member;
use crate::topology::face::p2 as face;
use crate::topology::{Brep, EdgeId, FaceId, RegionId, VertexId};

const OP_COPY: &str = "sweep::api_brep::copy_curves_for_consuming_sweep";
const OP_SWEEP: &str = "sweep::api_brep";
const OP_PIPE: &str = "sweep::api_brep::create_pipe_sweep";
const OP_PLANAR_PATH: &str = "sweep::api_brep::create_sweep_along_planar_path";
const OP_CURVE_SWEEP: &str = "sweep::api_brep::create_curve_sweep";
const OP_FROM_FACES: &str = "sweep::api_brep::create_curve_sweep_from_faces";

const OP_FROM_EDGES: &str = "sweep::api_brep::create_curve_sweep_from_edges";
const OP_TAPER: &str = "sweep::api_brep::create_taper_extrude";
const OP_LINEAR_REPS: &str = "sweep::api_brep::create_linear_sweep_with_repetitions";
const OP_ROTATIONAL_REPS: &str = "sweep::api_brep::create_rotational_sweep_with_repetitions";
const OP_NON_MANIFOLD: &str = "sweep::api_brep::non_manifold_sweep";

// The solver carries the curve domains internally when no external handles are supplied.
#[derive(Clone, Copy, PartialEq)]
struct ProfileCurve;

impl crate::geom::solution_array::SolutionObject for ProfileCurve {
    fn kind(&self) -> crate::geom::solution_array::ObjectKind {
        crate::geom::solution_array::ObjectKind::Curve
    }
}

/// How the gaps between offset profile curves are filled by a draft sweep or taper
/// extrusion (`SmOffsetCornerType`).
pub use crate::curve::composite_curve::OffsetCornerType;

/// Why a draft corner was refused, and where (`SmTaperCornerRefusal`,
/// `pOptRefusedCorner`; SolidCraft change).
pub use crate::primitive::primitive_creation::p2::{CornerRefusal, TaperCornerRefusal};

/// The result of [`create_taper_extrude_with_corner`]: the solid, or the corner the
/// draft could not close (the fork's `SM_ERR_INVALID_INPUT` with `pOptRefusal` set;
/// no B-rep is returned then).
#[derive(Debug)]
#[allow(clippy::large_enum_variant)] // returned once, by value, like the `Brep` of `create_taper_extrude`
pub enum TaperExtrude {
    /// `rpResult`: the drafted solid.
    Solid(Brep),
    /// `pOptRefusal` and `pOptRefusedCorner`: the refused corner.
    Refused(CornerRefusal),
}

/// A swept solid and its faces (the outputs of the curve sweeps).
#[derive(Debug, Default)]
pub struct CurveSweep {
    /// `rpResult`: the swept solid.
    pub brep: Brep,
    /// `pOptStartFaces`: the start cap faces.
    pub start_faces: Vec<FaceId>,
    /// `pOptSideFaces`: the swept side faces.
    pub side_faces: Vec<FaceId>,
    /// `pOptEndFaces`: the end cap faces.
    pub end_faces: Vec<FaceId>,
}

/// A curve sweep and where it placed the profile (the outputs of
/// [`create_curve_sweep_with_placements`]; the SolidCraft fork's `pOptPlacements`).
#[derive(Debug)]
pub struct PlacedCurveSweep {
    /// The swept solid and its faces, as [`create_curve_sweep`] returns them.
    pub sweep: CurveSweep,
    /// `pOptPlacements`: the rigid motions carrying the profile curves as given onto
    /// the sweep's first, middle and last sections.
    pub placements: [Axis2Placement; 3],
}

/// Deep-copies the caller's profile curves for the consuming `SmPrimitiveCreation`
/// sweeps, which strip or delete the curves they are given
/// (`SmApiCopyCurvesForConsumingSweep`). The caller's curves are never changed.
///
/// # Errors
///
/// `InvalidInput` for a `None` curve; the error of the first failing copy (`SM_ERR`
/// for a curve kind without `Copy`). Curves after the first failure are not copied.
fn copy_curves_for_consuming_sweep(
    k: &Kernel,
    input_curves: &[Option<&Curve>],
) -> Result<Vec<Curve>> {
    let mut curve_copies = Vec::new();
    for input in input_curves {
        let Some(input) = input else {
            return Err(SolidError::invalid_input(OP_COPY, "NULL curve"));
        };
        curve_copies.push(input.copy(k)?);
    }
    Ok(curve_copies)
}

/// The solid swept by `curves_to_sweep` along `sweep_dir` over `sweep_dist`
/// (`SmApiCreateLinearSweep`): one repetition, capped at both ends with `cap_ends`.
/// The caller's curves are copied, never changed.
/// Internal construction does not check profile crossings; user-facing callers use
/// [`CheckedLinearSweepProfile::check`] once before sweeping.
///
/// # Errors
///
/// `InvalidInput` for a `None` curve; the error of a failing curve copy;
/// [`SolidError::Unported`] otherwise (`SmPrimitiveCreation::CreateLinearSweep`).
pub fn create_linear_sweep(
    k: &mut Kernel,
    curves_to_sweep: &[Option<&Curve>],
    sweep_dir: Vec3,
    sweep_dist: f64,
    cap_ends: bool,
) -> Result<Brep> {
    solidcore_kernel::profile_scope!(k, "sweep::linear");
    create_linear_sweep_prevalidated(k, curves_to_sweep, sweep_dir, sweep_dist, cap_ends)
}

/// A successful crossing check reusable for rigid copies of a linear sweep profile.
/// Construct this once per piecewise sweep, before building any segments.
pub struct CheckedLinearSweepProfile(());

impl CheckedLinearSweepProfile {
    /// Checks the profile before any construction.
    ///
    /// # Errors
    /// Returns the errors of [`validate_linear_sweep_profile`].
    pub fn check(k: &mut Kernel, curves: &[Option<&Curve>]) -> Result<Self> {
        validate_linear_sweep_profile(k, curves)?;
        Ok(Self(()))
    }

    /// Sweeps the checked profile or a rigid copy of it without repeating the check.
    /// The caller must supply only curves rigidly equivalent to the checked profile.
    ///
    /// # Errors
    /// Returns the copy and construction errors of [`create_linear_sweep_prevalidated`].
    pub fn sweep(
        &self,
        k: &mut Kernel,
        curves: &[Option<&Curve>],
        direction: Vec3,
        distance: f64,
        cap_ends: bool,
    ) -> Result<Brep> {
        create_linear_sweep_prevalidated(k, curves, direction, distance, cap_ends)
    }
}

/// Checks that no individual profile curve crosses itself (a closed seam is allowed).
///
/// Rigidly carrying these curves preserves this verdict, so a piecewise sweep can
/// validate once before constructing its translated or rotated sections.
///
/// # Errors
/// Returns the curve solver's error or `InvalidInput` for a crossing curve.
pub fn validate_linear_sweep_profile(
    k: &mut Kernel,
    curves_to_sweep: &[Option<&Curve>],
) -> Result<()> {
    // A profile crossing itself remains crossed at every translated section.
    // Reuse the definition-based curve solver; a closed profile's seam is allowed.
    // A line, circle or arc cannot cross itself, so only other curves pay for the solve.
    for curve in curves_to_sweep
        .iter()
        .flatten()
        .filter(|c| !matches!(c.kind(), CurveKind::Line(_) | CurveKind::Ellipse(_)))
    {
        let interval = curve.natural_interval();
        let intersections = curve.global_curve_self_intersect::<ProfileCurve>(
            k,
            &interval,
            ZONE_TOL_3D,
            None,
            None,
        )?;
        for solution in intersections.as_slice() {
            let first = solution.start.param(0)?;
            let second = solution.start.param(1)?;
            let seam = interval
                .is_value_on_boundary(first, interval.length().abs() * 1e-8)
                .0
                && interval
                    .is_value_on_boundary(second, interval.length().abs() * 1e-8)
                    .0;
            if !seam {
                return Err(SolidError::invalid_input(
                    OP_SWEEP,
                    "the profile curve crosses itself, so its linear sweep would self-intersect",
                ));
            }
        }
    }
    Ok(())
}

/// Builds a linear sweep of a profile already checked by
/// [`validate_linear_sweep_profile`], possibly carried by a rigid motion.
/// Callers must validate the profile once before using this entry point.
///
/// # Errors
/// Returns the same copy and construction errors as [`create_linear_sweep`].
pub fn create_linear_sweep_prevalidated(
    k: &mut Kernel,
    curves_to_sweep: &[Option<&Curve>],
    sweep_dir: Vec3,
    sweep_dist: f64,
    cap_ends: bool,
) -> Result<Brep> {
    // Sweep copies of the inputs: CreateLinearSweep consumes the curves.
    let curve_copies = copy_curves_for_consuming_sweep(k, curves_to_sweep)?;

    let mut curve_copies: Vec<Option<Curve>> = curve_copies.into_iter().map(Some).collect();
    build(k, |pc, model| {
        pc.create_repeated_linear_sweep(
            model,
            PrimitiveModel::MAIN,
            &mut curve_copies,
            sweep_dir,
            sweep_dist,
            repeated(1, cap_ends),
        )
    })
}

/// A linear sweep with its far cap placed independently of the start cap.
/// Both profiles describe the same loops, translated by `sweep_dir * sweep_dist`.
/// This retains the ordinary sweep's topology order without subtracting and adding
/// a distant start level to recover a nearby end level.
pub(crate) fn create_linear_sweep_to_cap(
    k: &mut Kernel,
    profiles: (Vec<Curve>, Vec<Curve>),
    sweep_dir: Vec3,
    sweep_dist: f64,
) -> Result<Brep> {
    build(k, |pc, model| {
        pc.create_linear_sweep_between_profiles(
            model,
            PrimitiveModel::MAIN,
            profiles,
            sweep_dir,
            sweep_dist,
        )
    })
}

/// The solid swept by revolving `curves_to_sweep` about the axis through `base_pt`
/// along `axis` by `angle_deg` degrees (`SmApiCreateRotationalSweep`): one
/// repetition, capped at both ends with `cap_ends`. The caller's curves are copied,
/// never changed.
///
/// # Errors
///
/// `InvalidInput` for a `None` curve; the error of a failing curve copy;
/// [`SolidError::Unported`] otherwise (`SmPrimitiveCreation::CreateRotationalSweep`).
pub fn create_rotational_sweep(
    k: &mut Kernel,
    curves_to_sweep: &[Option<&Curve>],
    base_pt: Point3,
    axis: Vec3,
    angle_deg: f64,
    cap_ends: bool,
) -> Result<Brep> {
    rotational_sweep(k, curves_to_sweep, base_pt, axis, angle_deg, cap_ends, None)
}

/// [`create_rotational_sweep`] for one arc of a closed path of lines and arcs
///. `feature_scale` is that arc's radius. A plain revolve does not call this.
///
/// # Errors
///
/// Those of [`create_rotational_sweep`].
pub(crate) fn create_rotational_sweep_at_scale(
    k: &mut Kernel,
    curves_to_sweep: &[Option<&Curve>],
    base_pt: Point3,
    axis: Vec3,
    angle_deg: f64,
    cap_ends: bool,
    feature_scale: f64,
) -> Result<Brep> {
    rotational_sweep(
        k,
        curves_to_sweep,
        base_pt,
        axis,
        angle_deg,
        cap_ends,
        Some(feature_scale),
    )
}

fn rotational_sweep(
    k: &mut Kernel,
    curves_to_sweep: &[Option<&Curve>],
    base_pt: Point3,
    axis: Vec3,
    angle_deg: f64,
    cap_ends: bool,
    feature_scale: Option<f64>,
) -> Result<Brep> {
    solidcore_kernel::profile_scope!(k, "sweep::rotational");
    // Sweep copies of the inputs: CreateRotationalSweep consumes the curves.
    let curve_copies = copy_curves_for_consuming_sweep(k, curves_to_sweep)?;

    // The primitive's full-turn dispatch precedes its partial-turn axis checks.
    // A crossing axial section otherwise becomes an annulus, silently losing its centre.
    if angle_deg.is_finite() && angle_deg.abs() >= 359.99999 {
        let axis = if angle_deg < 0.0 { -axis } else { axis };
        super::screw::refuse_overlapping_revolution(&curve_copies, base_pt, axis)?;
    }

    let mut curve_copies: Vec<Option<Curve>> = curve_copies.into_iter().map(Some).collect();
    build(k, |pc, model| match feature_scale {
        Some(scale) => pc.create_partial_rotational_sweep_at_scale(
            model,
            PrimitiveModel::MAIN,
            &mut curve_copies,
            base_pt,
            axis,
            angle_deg,
            repeated(1, cap_ends),
            scale,
        ),
        None => pc.create_partial_rotational_sweep(
            model,
            PrimitiveModel::MAIN,
            &mut curve_copies,
            base_pt,
            axis,
            angle_deg,
            repeated(1, cap_ends),
        ),
    })
}

/// The solid extruded from `curves_to_sweep` to `height` with a draft (taper)
/// angle of `angle_deg` degrees (`SmApiCreateDraftSweep`). `corner_type` selects
/// fillet corners (`true`) or linear extensions (`false`) between the offset curves;
/// `cap_ends` is `0` none, `1` at the curves, `2` at the offset, `3` both ends. The
/// curve normal is computed by the extrusion (a zero normal is passed). The caller's
/// curves are copied, never changed.
///
/// # Errors
///
/// `InvalidInput` for a `None` curve; the error of a failing curve copy;
/// [`SolidError::Unported`] otherwise (`SmBrep::SmBrep`, until the B-rep constructor is ported).
pub fn create_draft_sweep(
    k: &mut Kernel,
    curves_to_sweep: &[Option<&Curve>],
    height: f64,
    angle_deg: f64,
    corner_type: bool,
    cap_ends: i32,
) -> Result<Brep> {
    // Sweep copies of the inputs: CreateTaperExtrude consumes the curves.
    let curve_copies = copy_curves_for_consuming_sweep(k, curves_to_sweep)?;

    // Let CreateTaperExtrude compute the normal
    let crv_normal = Vec3::new(0.0, 0.0, 0.0);

    let corner = if corner_type {
        OffsetCornerType::FilletCorner
    } else {
        OffsetCornerType::LinearExtension
    };

    let mut crv_normal = crv_normal;
    build(k, |pc, model| {
        pc.create_taper_extrude(
            model,
            PrimitiveModel::MAIN,
            curve_copies,
            height,
            angle_deg,
            cap_ends,
            &mut crv_normal,
            corner,
        )
    })
}

/// The pipe of radius `pipe_radius` swept along `path_curve`
/// (`SmApiCreatePipeSweep`), capped at both ends with `cap_ends`; not
/// translational.
///
/// # Errors
///
/// `InvalidInput` for no path curve, a radius `<= 0` (a NaN radius passes, as
/// upstream), or a radius found to reach the centre of a bend in the path
/// ([`bend_found_within`]; not upstream, which builds that pipe with its wall folded
/// through itself, WR-774); [`SolidError::Unported`] otherwise
/// (`SmBrep::SmBrep`, until the B-rep constructor is ported).
pub fn create_pipe_sweep(
    k: &mut Kernel,
    pipe_radius: f64,
    path_curve: Option<&Curve>,
    cap_ends: bool,
) -> Result<Brep> {
    solidcore_kernel::profile_scope!(k, "sweep::pipe");
    let Some(path_curve) = path_curve else {
        return Err(SolidError::invalid_input(OP_PIPE, "no path curve"));
    };
    if pipe_radius <= 0.0 {
        return Err(SolidError::invalid_input(OP_PIPE, "pipe radius <= 0"));
    }

    let path = bspline_of(path_curve, OP_PIPE)?;
    // Refusal only: a bend found refuses the pipe; none found proves nothing, and the pipe
    // is built unchecked, as upstream builds it (definitions-and-certificates.md §7.6).
    if bend_found_within(&path, pipe_radius).is_some() {
        return Err(SolidError::invalid_input(
            OP_PIPE,
            "the pipe radius reaches the centre of a bend in the path, so the pipe's wall \
             would fold through itself",
        ));
    }
    let approx_tol = 0.0;
    let translational_sweep = false;
    build(k, |pc, model| {
        let (mut start, mut side, mut end) = (Vec::new(), Vec::new(), Vec::new());
        pc.create_pipe_sweep(
            model,
            PrimitiveModel::MAIN,
            pipe_radius,
            &path,
            approx_tol,
            cap_ends,
            translational_sweep,
            &mut start,
            &mut side,
            &mut end,
        )
    })
}

/// The samples per knot span, both span ends included, at which [`bend_found_within`]
/// looks for a bend tighter than a pipe. A span is one polynomial or rational piece, whose
/// curvature rises and falls only a few times, so 16 samples find a bend well inside the
/// pipe at a cost that is small beside the sweep itself. A bend tighter than the pipe that
/// lies between two samples is not found, and that pipe is built as before.
const PIPE_BEND_SAMPLES_PER_SPAN: u32 = 16;

/// A parameter at which `path` bends with a radius of at most `radius`, that is, with
/// curvature at least `1 / radius`, if one is found. A pipe of that radius folds its wall
/// through itself on the inside of such a bend: the circles of neighbouring sections cross
/// there, so the swept surface is singular (Maekawa, Patrikalakis, Sakkalis and Yu,
/// "Analysis and applications of pipe surfaces", CAGD 15(5), 1998).
///
/// **Refusal only.** The path's curvature is evaluated at [`PIPE_BEND_SAMPLES_PER_SPAN`]
/// samples per knot span. A `Some` is proved by the sample that found the bend, so it may
/// refuse a pipe. A `None` proves nothing: it is not a certificate that the path bends no
/// tighter than `radius` anywhere (definitions-and-certificates.md §7.6, "a check at sample
/// points proves nothing"), and no caller may accept a construction on it. A certified
/// check, a lower bound on the radius of curvature over each knot span enclosed on the
/// Bernstein form of the curvature's numerator and denominator, is open work (#15038).
/// A sample whose curvature cannot be computed (a zero-length tangent) proves nothing and
/// is skipped. A pipe that crosses itself between distant parts of its path is not looked
/// for here.
fn bend_found_within(path: &BSplineCurve, radius: f64) -> Option<f64> {
    let nurb = path.nurb.as_ref()?;
    // A clamped curve's spans run between knots[degree] and knots[n + 1].
    let span_knots = nurb.knots().get(nurb.degree()..=nurb.n() + 1)?;
    let reaches = |u: f64, side: Side| {
        nurb.eval_curvature(u, side, false)
            .is_ok_and(|c| c.kappa * radius >= 1.0)
    };
    span_knots.windows(2).find_map(|ends| {
        let &[start, end] = ends else {
            return None;
        };
        // A repeated knot spans nothing.
        if end <= start {
            return None;
        }
        (0..=PIPE_BEND_SAMPLES_PER_SPAN).find_map(|i| {
            let at = f64::from(i) / f64::from(PIPE_BEND_SAMPLES_PER_SPAN);
            // At its end knot a span is evaluated from its own side, not the next span's.
            let side = if i == PIPE_BEND_SAMPLES_PER_SPAN {
                Side::Right
            } else {
                Side::Left
            };
            let u = start + at * (end - start);
            reaches(u, side).then_some(u)
        })
    })
}

/// The solid swept by the profile boundary `profile_curves` along the ordered,
/// endpoint-connected planar path `path_curves` (`SmApiCreateSweepAlongPlanarPath`).
/// `move_profile` anchors the profile center (`true`) or its first point (`false`)
/// at the path start; `cap_ends` is `0` none, `1` profile/start, `2` far end, `3`
/// both (ignored for a closed path). The inputs are not changed.
///
/// # Errors
///
/// `InvalidInput` for no profile or path curve or `cap_ends` outside `0..=3`;
/// [`SolidError::Unported`] otherwise
/// (`SmBrep::SmBrep`, until the B-rep constructor is ported).
pub fn create_sweep_along_planar_path(
    k: &mut Kernel,
    profile_curves: &[&Curve],
    path_curves: &[&Curve],
    move_profile: bool,
    cap_ends: i32,
) -> Result<Brep> {
    if profile_curves.is_empty() || path_curves.is_empty() {
        return Err(SolidError::invalid_input(
            OP_PLANAR_PATH,
            "no profile or path curves",
        ));
    }
    if !(0..=3).contains(&cap_ends) {
        return Err(SolidError::invalid_input(
            OP_PLANAR_PATH,
            "cap selector outside 0..=3",
        ));
    }

    let tol = ZONE_TOL_3D;
    let cap_start = (cap_ends & 1) != 0;
    let cap_end = (cap_ends & 2) != 0;

    let profiles: Vec<Curve> = profile_curves.iter().map(|c| (*c).clone()).collect();
    let paths: Vec<Curve> = path_curves.iter().map(|c| (*c).clone()).collect();
    // The static entry point makes its own B-rep in the context of the model's.
    let (_, mut result) = PrimitiveModel::build_new(k, |_, model| {
        let id = PrimitiveCreation::create_sweep_along_planar_path(
            model,
            PrimitiveModel::MAIN,
            &profiles,
            &paths,
            tol,
            cap_start,
            cap_end,
            move_profile,
        )?;
        model.take_brep(id)
    })?;
    // (not upstream: the port's cached topology fields, true for the caller)
    result.refresh_cached_topology();
    Ok(result)
}

/// The solid swept by `profile_curves` along `path_curve`, scaled as
/// `scale_curve` relative to `scale_reference` when given, with `options` (`None`:
/// the defaults) (`SmApiCreateCurveSweep`). The kernel sweeps copies of the
/// profile; `None` profile entries are passed on (upstream skips them).
///
/// # Errors
///
/// `InvalidInput` for an empty profile or no path curve; [`SolidError::Unported`]
/// otherwise (`SmPrimitiveCreation::CreateCurveSweep`).
pub fn create_curve_sweep(
    k: &mut Kernel,
    profile_curves: &[Option<&Curve>],
    path_curve: Option<&Curve>,
    scale_reference: Option<&Curve>,
    scale_curve: Option<&Curve>,
    options: Option<&SweepOptions>,
) -> Result<CurveSweep> {
    solidcore_kernel::profile_scope!(k, "sweep::curve");
    let Some(path_curve) = path_curve.filter(|_| !profile_curves.is_empty()) else {
        return Err(SolidError::invalid_input(
            OP_CURVE_SWEEP,
            "no profile curves or no path curve",
        ));
    };

    let options = options.copied().unwrap_or_default();

    let approx_tol = ZONE_TOL_3D;
    let path = bspline_of(path_curve, OP_CURVE_SWEEP)?;
    let scale = scale_curve
        .map(|c| bspline_of(c, OP_CURVE_SWEEP))
        .transpose()?;
    let profiles: Vec<Option<Curve>> = profile_curves.iter().map(|c| c.cloned()).collect();
    curve_sweep(k, |pc, model, faces| {
        pc.create_curve_sweep(
            model,
            PrimitiveModel::MAIN,
            &profiles,
            &path,
            scale_reference,
            scale.as_ref(),
            approx_tol,
            options,
            true,
            &mut faces.0,
            &mut faces.1,
            &mut faces.2,
        )
    })
}

/// [`create_curve_sweep`] that also says where it placed the profile
/// (`SmApiCreateCurveSweep` with the SolidCraft fork's `pOptPlacements`,
/// tangency-labs/smlib 5d3939e, WR-523, #1450): the rigid motions carrying the profile
/// curves as given onto the first, middle and last sections the sweep placed. Each
/// placement maps the global system onto the motion's image (`transform_point` of a
/// profile point is that point on the section). The solid and faces are the same as
/// [`create_curve_sweep`]'s.
///
/// # Errors
///
/// Those of [`create_curve_sweep`]; `InvalidInput` with a scale curve (a scaled
/// sweep's sections are no rigid images of the profile).
pub fn create_curve_sweep_with_placements(
    k: &mut Kernel,
    profile_curves: &[Option<&Curve>],
    path_curve: Option<&Curve>,
    scale_reference: Option<&Curve>,
    scale_curve: Option<&Curve>,
    options: Option<&SweepOptions>,
) -> Result<PlacedCurveSweep> {
    let Some(path_curve) = path_curve.filter(|_| !profile_curves.is_empty()) else {
        return Err(SolidError::invalid_input(
            OP_CURVE_SWEEP,
            "no profile curves or no path curve",
        ));
    };

    let options = options.copied().unwrap_or_default();

    let approx_tol = ZONE_TOL_3D;
    let path = bspline_of(path_curve, OP_CURVE_SWEEP)?;
    let scale = scale_curve
        .map(|c| bspline_of(c, OP_CURVE_SWEEP))
        .transpose()?;
    let profiles: Vec<Option<Curve>> = profile_curves.iter().map(|c| c.cloned()).collect();
    let (sweep, placements) = curve_sweep_with(k, |pc, model, faces| {
        pc.create_curve_sweep_with_placements(
            model,
            PrimitiveModel::MAIN,
            &profiles,
            &path,
            scale_reference,
            scale.as_ref(),
            approx_tol,
            options,
            true,
            &mut faces.0,
            &mut faces.1,
            &mut faces.2,
        )
    })?;
    Ok(PlacedCurveSweep { sweep, placements })
}

/// The solid swept by the boundaries of `faces` (each with its B-rep) along
/// `path_curve` (`SmApiCreateCurveSweepFromFaces`), scaled and optioned as
/// [`create_curve_sweep`]. The faces and their curves are not changed.
///
/// Only the faces' edge curves are swept, so the result is closed into a solid only
/// with [`SweepOptions::cap_ends`] set (upstream `bCapEndsArg`, default false). With
/// `options` `None` or uncapped, as upstream, a box face swept along a straight path
/// gives the open tube of its 4 side faces (no start or end face, volume 0); capped,
/// the 6-face prism.
///
/// # Errors
///
/// `InvalidInput` for no faces or no path curve; those of
/// `SmPrimitiveCreation::CreateCurveSweepFromFaces`.
pub fn create_curve_sweep_from_faces(
    k: &mut Kernel,
    faces: &[(&Brep, FaceId)],
    path_curve: Option<&Curve>,
    scale_reference: Option<&Curve>,
    scale_curve: Option<&Curve>,
    options: Option<&SweepOptions>,
) -> Result<CurveSweep> {
    let Some(path_curve) = path_curve.filter(|_| !faces.is_empty()) else {
        return Err(SolidError::invalid_input(
            OP_FROM_FACES,
            "no faces or no path curve",
        ));
    };

    let options = options.copied().unwrap_or_default();

    let approx_tol = ZONE_TOL_3D;
    let (path, scale_reference, scale) =
        sweep_curves(path_curve, scale_reference, scale_curve, OP_FROM_FACES)?;
    curve_sweep(k, |pc, model, out| {
        let input = model.add_owner_breps(faces)?;
        pc.create_curve_sweep_from_faces(
            model,
            PrimitiveModel::MAIN,
            &input,
            &path,
            scale_reference.as_ref(),
            scale.as_ref(),
            approx_tol,
            options,
            &mut out.0,
            &mut out.1,
            &mut out.2,
        )
    })
}

/// The solid swept by the curves of `edges` (each with its B-rep) along
/// `path_curve` (`SmApiCreateCurveSweepFromEdges`), scaled and optioned as
/// [`create_curve_sweep`]. The edges and their curves are not changed.
///
/// # Errors
///
/// `InvalidInput` for no edges or no path curve; those of
/// `SmPrimitiveCreation::CreateCurveSweepFromEdges`.
pub fn create_curve_sweep_from_edges(
    k: &mut Kernel,
    edges: &[(&Brep, EdgeId)],
    path_curve: Option<&Curve>,
    scale_reference: Option<&Curve>,
    scale_curve: Option<&Curve>,
    options: Option<&SweepOptions>,
) -> Result<CurveSweep> {
    let Some(path_curve) = path_curve.filter(|_| !edges.is_empty()) else {
        return Err(SolidError::invalid_input(
            OP_FROM_EDGES,
            "no edges or no path curve",
        ));
    };

    let options = options.copied().unwrap_or_default();

    let approx_tol = ZONE_TOL_3D;
    let (path, scale_reference, scale) =
        sweep_curves(path_curve, scale_reference, scale_curve, OP_FROM_EDGES)?;
    curve_sweep(k, |pc, model, out| {
        let input = model.add_owner_breps(edges)?;
        pc.create_curve_sweep_from_edges(
            model,
            PrimitiveModel::MAIN,
            &input,
            &path,
            scale_reference.as_ref(),
            scale.as_ref(),
            approx_tol,
            options,
            &mut out.0,
            &mut out.1,
            &mut out.2,
        )
    })
}

/// The solid extruded from `curves` to `height` with a draft angle of
/// `draft_angle_deg` degrees (`SmApiCreateTaperExtrude`). `end_caps` is `0` none,
/// `1` at the curves, `2` at the offset, `3` both; `fillet_corner` selects fillet
/// corners over linear extensions. The curve normal is computed by the extrusion.
/// The caller's curves are copied, never changed.
///
/// As in the C++ code, only the sign of `draft_angle_deg` picks the side (positive
/// inner, negative outer) and the in-plane offset is `|height * tan(|draft_angle_deg|)|`,
/// so an angle over 90 does not give the outer draft the C++ header promises. The
/// curves must form one chain (`DOC-5`).
///
/// # Errors
///
/// `InvalidInput` for no curves or a `None` curve, or for a refused tangent corner
/// (WR-521; [`create_taper_extrude_with_corner`] reports why and where); the error of a failing curve copy; [`SolidError::Unported`]
/// otherwise (`SmBrep::SmBrep`, until the B-rep constructor is ported).
pub fn create_taper_extrude(
    k: &mut Kernel,
    curves: &[Option<&Curve>],
    height: f64,
    draft_angle_deg: f64,
    end_caps: i32,
    fillet_corner: bool,
) -> Result<Brep> {
    let corner = if fillet_corner {
        OffsetCornerType::FilletCorner
    } else {
        OffsetCornerType::LinearExtension
    };
    match create_taper_extrude_with_corner(k, curves, height, draft_angle_deg, end_caps, corner)? {
        TaperExtrude::Solid(brep) => Ok(brep),
        TaperExtrude::Refused(_) => {
            Err(SolidError::invalid_input(OP_TAPER, "draft corner refused"))
        }
    }
}

/// [`create_taper_extrude`] with the corner rule as an argument and a refused corner
/// as part of the result (SolidCraft change, tangency-labs/smlib 54148db: the fork's
/// `SmApiCreateTaperExtrude(..., eCorner, rpResult, pOptRefusal, pOptRefusedCorner)`).
///
/// - [`OffsetCornerType::LinearExtension`]: tangent lines across a corner's gap; a
///   profile of lines and circular arcs with a sharp corner continues its walls as their
///   tangent planes instead (two lines meet at a corner edge, WR-521) and may be refused.
/// - [`OffsetCornerType::FilletCorner`]: an arc about the corner.
/// - [`OffsetCornerType::CurveExtension`]: each wall continues as itself (a line's
///   plane, an arc's cone) to meet its neighbour along their exact seam; a profile with
///   a curve that is neither a line nor an arc is refused at a sharp corner
///   ([`TaperCornerRefusal::NotExact`]), and so is a corner whose walls do not meet or
///   a wall that cannot close before the far end (a section that shrinks to one point,
///   a pyramid's apex or a ridge's end, closes there). Without a sharp corner it is
///   `LinearExtension`.
/// - [`OffsetCornerType::LinearChamfer`]: as the C++ passes it on to the offsetter.
///
/// # Errors
///
/// As [`create_taper_extrude`], except a refusal, which is
/// [`TaperExtrude::Refused`].
pub fn create_taper_extrude_with_corner(
    k: &mut Kernel,
    curves: &[Option<&Curve>],
    height: f64,
    draft_angle_deg: f64,
    end_caps: i32,
    corner: OffsetCornerType,
) -> Result<TaperExtrude> {
    create_taper_extrude_along(
        k,
        curves,
        Vec3::ZERO,
        height,
        draft_angle_deg,
        end_caps,
        corner,
    )
}

/// [`create_taper_extrude_with_corner`] along a given unit `normal` of the profile's plane
/// (not upstream, #29562): the extrusion rises `height` along it. With the zero vector the
/// normal is worked out from the curves, as upstream does, and one within about 11.5° of
/// ±Z (a z over 0.98) is snapped to ±Z there, so a profile on a plane tilted less than
/// that rises straight up. A caller that knows the plane gives its normal, which is taken
/// as it is (the curves are reversed when they run the other way round it), except that one
/// within the kernel's angular zero of ±Z ([`crate::math::EFF_ZERO_RAD`]) is ±Z, as a
/// normal along it to rounding is.
///
/// # Errors
///
/// `InvalidInput` for a normal with a component that is not finite; else as
/// [`create_taper_extrude_with_corner`].
pub fn create_taper_extrude_along(
    k: &mut Kernel,
    curves: &[Option<&Curve>],
    normal: Vec3,
    height: f64,
    draft_angle_deg: f64,
    end_caps: i32,
    corner: OffsetCornerType,
) -> Result<TaperExtrude> {
    if curves.is_empty() {
        return Err(SolidError::invalid_input(OP_TAPER, "no curves"));
    }
    if ![normal.x, normal.y, normal.z].iter().all(|x| x.is_finite()) {
        return Err(SolidError::invalid_input(
            OP_TAPER,
            "a normal that is not finite",
        ));
    }

    // Sweep copies of the inputs: CreateTaperExtrude consumes the curves.
    let curve_copies = copy_curves_for_consuming_sweep(k, curves)?;

    // Not upstream (#30493): the taper extrusion makes a line's wall a plane and an arc's a
    // cone only for a profile square to ±Z. Off it, even 1e-6 rad (within the snap below), it
    // fits B-splines to the walls, whose seams can fail the check (a 2° draft of a rounded
    // rectangle 1e-4 rad off XY: vertex gaps of 8.4e-5 against 2e-5) or stall a shell of the
    // result. A drafted profile with any other given normal is moved rigidly to stand square to +Z on
    // z = 0, extruded there, and the solid moved back: its walls stay the planes and cones
    // they are on XY.
    // Only a draft: without one the walls are those of a straight sweep on any plane, and
    // main's results (a plain extrude on XZ, a blend's sliver and slab extrudes) stay as
    // they were, to the bit.
    let given = normal;
    let off_z = draft_angle_deg != 0.0 && (normal.x != 0.0 || normal.y != 0.0);
    let mut normal = if normal != Vec3::ZERO
        && crate::math::det::hypot(normal.x, normal.y) <= crate::math::EFF_ZERO_RAD
    {
        Vec3::new(0.0, 0.0, normal.z.signum())
    } else {
        normal
    };
    let curve_copies = if off_z {
        match square_to_z(k, curve_copies, given)? {
            Squared::Moved(curves, frame) => {
                let mut z = Vec3::new(0.0, 0.0, 1.0);
                let (brep, refusal) = PrimitiveModel::build_new(k, |pc, model| {
                    pc.create_taper_extrude_with_refusal(
                        model,
                        PrimitiveModel::MAIN,
                        curves,
                        height,
                        draft_angle_deg,
                        end_caps,
                        &mut z,
                        corner,
                    )
                })?;
                if let Some(mut refusal) = refusal {
                    refusal.corner = frame.transform_point(refusal.corner);
                    return Ok(TaperExtrude::Refused(refusal));
                }
                let mut brep = brep;
                crate::topology::brep::p5::transform(k, &mut brep, &frame, None, false)?;
                brep.refresh_cached_topology();
                return Ok(TaperExtrude::Solid(brep));
            }
            Squared::AsGiven(curves) => curves,
        }
    } else {
        curve_copies
    };
    let (mut brep, refusal) = PrimitiveModel::build_new(k, |pc, model| {
        pc.create_taper_extrude_with_refusal(
            model,
            PrimitiveModel::MAIN,
            curve_copies,
            height,
            draft_angle_deg,
            end_caps,
            &mut normal,
            corner,
        )
    })?;
    if let Some(refusal) = refusal {
        return Ok(TaperExtrude::Refused(refusal));
    }
    // (not upstream: the port's cached topology fields, true for the caller)
    brep.refresh_cached_topology();
    Ok(TaperExtrude::Solid(brep))
}

/// A profile for [`create_taper_extrude_along`], moved square to +Z or as it was given.
enum Squared {
    /// The curves moved rigidly so the normal is +Z and the first curve starts at the
    /// origin, and the placement that moves them (and what is built from them) back.
    Moved(Vec<Curve>, Axis2Placement),
    /// Curves one of which has no rigid move of its own
    /// ([`Curve::transforms_by_itself`]), as they were.
    AsGiven(Vec<Curve>),
}

/// `curves` (a profile with the non-zero `normal`) moved rigidly onto z = 0 with `normal`
/// along +Z, about the first curve's start (#30493). The frame is orthonormal and
/// right-handed, made from the normal alone (Duff et al., "Building an Orthonormal Basis,
/// Revisited", 2017: no branch but the sign of z, no transcendental), so the same normal
/// gives the same frame on every platform.
///
/// # Errors
///
/// `InvalidInput` for a normal without a usable length; those of [`Curve::ends`] and
/// [`Curve::transform`].
fn square_to_z(k: &Kernel, mut curves: Vec<Curve>, normal: Vec3) -> Result<Squared> {
    if !curves.iter().all(Curve::transforms_by_itself) {
        return Ok(Squared::AsGiven(curves));
    }
    let length = normal.length();
    if !(length.is_finite() && length > 0.0) {
        return Err(SolidError::invalid_input(
            OP_TAPER,
            "a normal without a usable length",
        ));
    }
    let n = normal / length;
    let sign = 1f64.copysign(n.z);
    let a = -1.0 / (sign + n.z);
    let b = n.x * n.y * a;
    let x = Vec3::new(1.0 + sign * n.x * n.x * a, sign * b, -sign * n.x);
    let y = Vec3::new(b, sign + n.y * n.y * a, -n.y);
    let Some(first) = curves.first() else {
        return Err(SolidError::invalid_input(OP_TAPER, "no curves"));
    };
    let o = first.ends(k)?.start;
    // Back: q ↦ o + x q.x + y q.y + (x × y) q.z, x × y being n; there: its inverse.
    let back = Axis2Placement::from_stored(o, x, y);
    let there = back.invert();
    for c in &mut curves {
        c.transform(k, &there, None)?;
    }
    Ok(Squared::Moved(curves, back))
}

/// The solid swept by `curves_to_sweep` along `sweep_dir` over `sweep_dist`,
/// repeated end to end `repetitions` times (`SmApiCreateLinearSweepWithRepetitions`).
/// The caller's curves are copied, never changed.
///
/// # Errors
///
/// `InvalidInput` for no curves or a `None` curve; the error of a failing curve
/// copy; [`SolidError::Unported`] otherwise
/// (`SmPrimitiveCreation::CreateLinearSweep`).
pub fn create_linear_sweep_with_repetitions(
    k: &mut Kernel,
    curves_to_sweep: &[Option<&Curve>],
    sweep_dir: Vec3,
    sweep_dist: f64,
    repetitions: u64,
    cap_ends: bool,
) -> Result<Brep> {
    if curves_to_sweep.is_empty() {
        return Err(SolidError::invalid_input(OP_LINEAR_REPS, "no curves"));
    }

    // Sweep copies of the inputs: CreateLinearSweep consumes the curves.
    let curve_copies = copy_curves_for_consuming_sweep(k, curves_to_sweep)?;

    let mut curve_copies: Vec<Option<Curve>> = curve_copies.into_iter().map(Some).collect();
    build(k, |pc, model| {
        pc.create_repeated_linear_sweep(
            model,
            PrimitiveModel::MAIN,
            &mut curve_copies,
            sweep_dir,
            sweep_dist,
            repeated(repetitions, cap_ends),
        )
    })
}

/// The solid swept by revolving `curves_to_sweep` about the axis through `base_pt`
/// along `axis` by `angle_deg` degrees, repeated end to end `repetitions` times
/// (`SmApiCreateRotationalSweepWithRepetitions`). The caller's curves are copied,
/// never changed.
///
/// # Errors
///
/// `InvalidInput` for no curves or a `None` curve; the error of a failing curve
/// copy; [`SolidError::Unported`] otherwise
/// (`SmPrimitiveCreation::CreateRotationalSweep`).
pub fn create_rotational_sweep_with_repetitions(
    k: &mut Kernel,
    curves_to_sweep: &[Option<&Curve>],
    base_pt: Point3,
    axis: Vec3,
    angle_deg: f64,
    repetitions: u64,
    cap_ends: bool,
) -> Result<Brep> {
    if curves_to_sweep.is_empty() {
        return Err(SolidError::invalid_input(OP_ROTATIONAL_REPS, "no curves"));
    }

    // Sweep copies of the inputs: CreateRotationalSweep consumes the curves.
    let curve_copies = copy_curves_for_consuming_sweep(k, curves_to_sweep)?;

    if angle_deg.is_finite() && angle_deg.abs() >= 359.99999 {
        let axis = if angle_deg < 0.0 { -axis } else { axis };
        super::screw::refuse_overlapping_revolution(&curve_copies, base_pt, axis)?;
    }

    let mut curve_copies: Vec<Option<Curve>> = curve_copies.into_iter().map(Some).collect();
    build(k, |pc, model| {
        pc.create_partial_rotational_sweep(
            model,
            PrimitiveModel::MAIN,
            &mut curve_copies,
            base_pt,
            axis,
            angle_deg,
            repeated(repetitions, cap_ends),
        )
    })
}

/// `nRepetitions` and `bCapEnds` with `bTestContinuity` at its default, `TRUE`.
fn repeated(repetitions: u64, cap_ends: bool) -> RepeatedSweepOptions {
    RepeatedSweepOptions {
        repetitions,
        cap_ends,
        test_continuity: true,
    }
}

/// The topology a non-manifold sweep sweeps one dimension higher (`pOptFaces`,
/// `pOptEdges`, `pOptVertices`): ids into the swept B-rep. `None` is a `NULL` array and a
/// `None` entry a `NULL` handle; with all three arrays `None` the whole B-rep is swept.
#[derive(Debug, Clone, Copy, Default)]
pub struct SweepSelection<'a> {
    /// Faces to sweep into solids.
    pub faces: Option<&'a [Option<FaceId>]>,
    /// Edges to sweep into faces.
    pub edges: Option<&'a [Option<EdgeId>]>,
    /// Vertices to sweep into edges.
    pub vertices: Option<&'a [Option<VertexId>]>,
}

/// The `pRegionBrep` argument of the non-manifold sweeps, when not `NULL`.
#[derive(Debug, Clone, Copy)]
pub enum RegionBrep<'a> {
    /// `pRegionBrep == pBrepToSweep`.
    Swept,
    /// A B-rep other than the swept one (rejected).
    Other(&'a Brep),
}

/// `if( pRegionBrep && pRegionBrep != pBrepToSweep ) return SM_ERR_INVALID_INPUT;`
fn check_region_brep(region: Option<RegionBrep<'_>>) -> Result<()> {
    match region {
        None | Some(RegionBrep::Swept) => Ok(()),
        Some(RegionBrep::Other(_)) => Err(SolidError::invalid_input(
            OP_NON_MANIFOLD,
            "region B-rep other than the swept B-rep",
        )),
    }
}

/// Whether every entry of `selection` is live topology of `brep`
/// (`smApiSweepSelectionIsOwnedBy` of each array; a `NULL` array passes, a `NULL`
/// entry does not: `IsLiveTopologyMember(NULL)` is false).
fn selection_is_owned_by(brep: &Brep, selection: &SweepSelection<'_>) -> bool {
    fn owned<T: Copy>(brep: &Brep, list: Option<&[Option<T>]>, e: fn(T) -> EntityRef) -> bool {
        list.is_none_or(|l| l.iter().all(|x| is_live_topology_member(brep, x.map(e))))
    }
    owned(brep, selection.faces, EntityRef::Face)
        && owned(brep, selection.edges, EntityRef::Edge)
        && owned(brep, selection.vertices, EntityRef::Vertex)
}

/// The outward unit normal of face `f` of `brep` (`infinite` its infinite region), when `f`
/// is a planar face of a solid: its surface is a plane and exactly one of its face uses
/// bounds the infinite region (a sheet's face, bounded by the infinite region on both
/// sides, has no outward side). That face use's normal, the plane's normal signed by its
/// orientation, points out of the body.
fn outward_plane_normal(brep: &Brep, f: FaceId, infinite: RegionId) -> Result<Option<Vec3>> {
    let Some(SurfaceKind::Plane(plane)) = brep.face(f)?.surface.as_ref().map(Surface::kind) else {
        return Ok(None);
    };
    let (Some(up), Some(mate)) = face::faceuses(brep, f)? else {
        return Ok(None);
    };
    let outside = |fu| -> Result<bool> {
        Ok(match brep.faceuse(fu)?.shell {
            Some(shell) => brep.shell(shell)?.region == Some(infinite),
            None => false,
        })
    };
    let outer = match (outside(up)?, outside(mate)?) {
        (true, false) => up,
        (false, true) => mate,
        _ => return Ok(None),
    };
    let sign = match brep.faceuse(outer)?.orientation {
        OrientType::Same => 1.0,
        OrientType::Opposite => -1.0,
        OrientType::Unknown => return Ok(None),
    };
    Ok(Some(plane.evaluate_normal() * sign))
}

/// The first of `faces` that a translation by `sweep_vec` carries into its own body (not
/// upstream, #21673), with how far, and the tolerance it was measured against.
///
/// A face is checked when it is a planar face of a solid ([`outward_plane_normal`]: a
/// sheet's face sweeps into the infinite region either way). The translation's component
/// along its outward normal is exact up to one rounding of a dot product: a component
/// below `-tolerance` moves the whole face into the body. One within the tolerance slides
/// the face in its own plane, which this check leaves to the sweep.
fn face_swept_into_body(
    brep: &Brep,
    faces: Option<&[Option<FaceId>]>,
    sweep_vec: Vec3,
) -> Result<Option<(FaceId, f64, f64)>> {
    let Some(infinite) = brep.infinite_region() else {
        // the sweep refuses a B-rep without infinite region itself
        return Ok(None);
    };
    let tolerance = brep.tolerance();
    for f in faces.unwrap_or_default().iter().flatten().copied() {
        let Some(normal) = outward_plane_normal(brep, f, infinite)? else {
            continue;
        };
        let along = sweep_vec.dot(normal);
        if along < -tolerance {
            return Ok(Some((f, -along, tolerance)));
        }
    }
    Ok(None)
}

/// The first of `edges` that a translation by `sweep_vec` carries into its own body or
/// along one of its faces (not upstream, #22068), with the larger of the translation's
/// components along its faces' outward normals, and the tolerance it was measured against.
///
/// An edge is checked when it bounds exactly two faces and both are planar faces of a
/// solid ([`outward_plane_normal`]). Near the edge the body lies on the inner side of both
/// planes where the edge is convex, and of at least one where it is concave: a translation
/// whose components along both outward normals are at most `tolerance` stays on the inner
/// side of both, so it moves the edge into the body, or (a component within the tolerance)
/// along a face, building the swept face on it. A component above the tolerance along
/// either normal leaves the body at a convex edge; at a concave edge it may still enter
/// the body, which this check leaves to the sweep.
fn edge_swept_onto_body(
    brep: &Brep,
    edges: Option<&[Option<EdgeId>]>,
    sweep_vec: Vec3,
) -> Result<Option<(EdgeId, f64, f64)>> {
    let Some(infinite) = brep.infinite_region() else {
        // the sweep refuses a B-rep without infinite region itself
        return Ok(None);
    };
    let tolerance = brep.tolerance();
    for e in edges.unwrap_or_default().iter().flatten().copied() {
        let faces = crate::query::edge::edge_faces(brep, e)?;
        let [first, second] = faces.as_slice() else {
            continue;
        };
        let (Some(n1), Some(n2)) = (
            outward_plane_normal(brep, *first, infinite)?,
            outward_plane_normal(brep, *second, infinite)?,
        ) else {
            continue;
        };
        let outward = sweep_vec.dot(n1).max(sweep_vec.dot(n2));
        if outward <= tolerance {
            return Ok(Some((e, outward, tolerance)));
        }
    }
    Ok(None)
}

/// The first of `faces` that a rotation about the axis through `base_pt` along `axis` turns
/// in its own plane (not upstream, #22068), with a bound on how far it moves a point of the
/// face out of that plane, and the tolerance it was measured against.
///
/// A face is checked when its surface is a plane (of a solid or a sheet: either sweeps no
/// volume turned in its plane). A rotation moves a point `p` by a vector `d` perpendicular
/// to the axis `a`, of length at most twice `p`'s distance `r` from the axis, so `d`'s
/// component along the plane's unit normal `n` is at most `2 r |n x a|` in size. `r` is
/// bounded by the farthest corner of the B-rep's box from `base_pt`. Where that bound is
/// within the tolerance, the whole face stays in its plane.
fn face_turned_in_its_plane(
    k: &Kernel,
    brep: &Brep,
    faces: Option<&[Option<FaceId>]>,
    base_pt: Point3,
    axis: Vec3,
) -> Result<Option<(FaceId, f64, f64)>> {
    let faces = faces.unwrap_or_default();
    if faces.iter().flatten().next().is_none() {
        return Ok(None);
    }
    let Ok(axis) = axis.unitize() else {
        // the sweep refuses a zero axis itself
        return Ok(None);
    };
    let tolerance = brep.tolerance();
    let bbox = crate::query::brep::calculate_bounding_box(
        k,
        brep,
        crate::query::brep::BoundingBoxOptions::default(),
    )?;
    let mut reach = 0.0_f64;
    for corner in 0..8_u8 {
        let at = |bit: u8| if corner & bit == 0 { 0.0 } else { 1.0 };
        reach = reach.max(bbox.evaluate(at(1), at(2), at(4)).distance(base_pt));
    }
    if !reach.is_finite() {
        return Ok(None);
    }
    for f in faces.iter().flatten().copied() {
        let Some(SurfaceKind::Plane(plane)) = brep.face(f)?.surface.as_ref().map(Surface::kind)
        else {
            continue;
        };
        let drift = 2.0 * reach * plane.evaluate_normal().cross(axis).length();
        if drift <= tolerance {
            return Ok(Some((f, drift, tolerance)));
        }
    }
    Ok(None)
}

/// `SmTopologySweep sSweep(sSweepGeom, bDoStitching, FALSE, FALSE, bDoMerge)` and
/// `DoSweep(pBrepToSweep, pBrepToSweep->GetInfiniteRegion(), pOptFaces, pOptEdges,
/// pOptVertices, NULL, NULL, NULL)` on `brep` in place.
fn non_manifold_sweep_with(
    k: &mut Kernel,
    brep: &mut Brep,
    geometry: &SweepGeometry,
    do_stitching: bool,
    do_merge: bool,
    selection: SweepSelection<'_>,
) -> Result<()> {
    const MAIN: crate::topology::BrepId = PrimitiveModel::MAIN;
    let mut sweep = TopologySweep::new(TopologySweepOptions {
        stitching: do_stitching,
        merge: do_merge,
        ..TopologySweepOptions::default()
    });
    let region = brep.infinite_region().map(|r| (MAIN, r));
    let mut targets = SweepTargets {
        faces_higher: selection
            .faces
            .map(|l| l.iter().map(|f| f.map(|f| (MAIN, f))).collect()),
        edges_higher: selection
            .edges
            .map(|l| l.iter().map(|e| e.map(|e| (MAIN, e))).collect()),
        vertices_higher: selection
            .vertices
            .map(|l| l.iter().map(|v| v.map(|v| (MAIN, v))).collect()),
        ..SweepTargets::default()
    };
    let mut model = PrimitiveModel::new(k, core::mem::take(brep));
    let result = sweep.do_sweep(&mut model, geometry, Some(MAIN), region, &mut targets);
    // The caller gets its (swept or partly edited) B-rep back, as upstream's
    // pBrepToSweep: `PrimitiveModel::delete_brep` refuses MAIN, and the sweep merges
    // MAIN only as the destination, whose B-rep a merge keeps.
    *brep = model.into_brep()?;
    // (not upstream: the port's cached topology fields, true again for the caller)
    brep.refresh_cached_topology();
    result
}

/// Sweeps the selected faces, edges and vertices of `brep` (the whole B-rep when
/// nothing is selected) along `sweep_dir` over `sweep_dist`, in place, into its
/// infinite region (`SmApiNonManifoldSweep`; `region` is `pRegionBrep`): only
/// `sweep_dir`'s direction is used. `do_stitching` stitches after the sweep; `do_merge`
/// merges the swept topology (catching self-intersections).
///
/// # Errors
///
/// [`SolidError::InvalidInput`] (`brep` unchanged) for a [`RegionBrep::Other`] region,
/// a selection entry that is `None` or not live topology of `brep`, and for a
/// zero-length `sweep_dir`; [`SweepFailure::FaceSweptIntoBody`] (`brep` unchanged) for a
/// selected planar face of a solid the sweep carries into the body rather than into its
/// infinite region (not upstream, #21673); those of the sweep.
#[allow(clippy::too_many_arguments)] // upstream's arguments
pub fn non_manifold_sweep(
    k: &mut Kernel,
    brep: &mut Brep,
    region: Option<RegionBrep<'_>>,
    sweep_dir: Vec3,
    sweep_dist: f64,
    do_stitching: bool,
    do_merge: bool,
    selection: SweepSelection<'_>,
) -> Result<()> {
    // Only pBrepToSweep is stitched, validated and returned: another region B-rep
    // is rejected.
    check_region_brep(region)?;
    // A null, foreign or stale handle crashes or silently corrupts the B-rep below.
    if !selection_is_owned_by(brep, &selection) {
        return Err(SolidError::invalid_input(
            OP_NON_MANIFOLD,
            "selection entry not live topology of the B-rep",
        ));
    }
    let sweep_vec = sweep_dir
        .unitize()
        .map_err(|_| SolidError::invalid_input(OP_NON_MANIFOLD, "zero sweep direction"))?
        * sweep_dist;
    // (not upstream, #21673) the destination is the infinite region: a face of a solid
    // swept into the body would build a slab inside it on the body's own faces
    if let Some((face, depth, tolerance)) = face_swept_into_body(brep, selection.faces, sweep_vec)?
    {
        return Err(SolidError::sweep(
            OP_NON_MANIFOLD,
            SweepFailure::FaceSweptIntoBody {
                face,
                depth,
                tolerance,
            },
        ));
    }
    // (not upstream, #22068) an edge swept into the body or along its face builds its
    // face there, not in the infinite region
    if let Some((edge, outward, tolerance)) =
        edge_swept_onto_body(brep, selection.edges, sweep_vec)?
    {
        return Err(SolidError::sweep(
            OP_NON_MANIFOLD,
            SweepFailure::EdgeSweptOntoBody {
                edge,
                outward,
                tolerance,
            },
        ));
    }
    let translation = TranslationalSweepGeometry::new(sweep_vec);
    let geometry = SweepGeometry::Translation(translation);
    non_manifold_sweep_with(k, brep, &geometry, do_stitching, do_merge, selection)
}

/// Sweeps the selected faces, edges and vertices of `brep` (the whole B-rep when
/// nothing is selected) by `angle_deg` degrees about the axis through `base_pt` along
/// `axis`, in place (`SmApiNonManifoldRotationalSweep`, tolerance `SM_ZONE_TOL_3D`).
/// `region`, `do_stitching` and `do_merge` are those of [`non_manifold_sweep`].
///
/// # Errors
///
/// [`SolidError::InvalidInput`] (`brep` unchanged) for a [`RegionBrep::Other`] region
/// or a selection entry that is `None` or not live topology of `brep`; those of the
/// sweep.
#[allow(clippy::too_many_arguments)] // upstream's arguments
pub fn non_manifold_rotational_sweep(
    k: &mut Kernel,
    brep: &mut Brep,
    region: Option<RegionBrep<'_>>,
    base_pt: Point3,
    axis: Vec3,
    angle_deg: f64,
    do_stitching: bool,
    do_merge: bool,
    selection: SweepSelection<'_>,
) -> Result<()> {
    check_region_brep(region)?;
    if !selection_is_owned_by(brep, &selection) {
        return Err(SolidError::invalid_input(
            OP_NON_MANIFOLD,
            "selection entry not live topology of the B-rep",
        ));
    }
    // (not upstream, #22068) a face turned in its own plane sweeps no volume
    if let Some((face, drift, tolerance)) =
        face_turned_in_its_plane(k, brep, selection.faces, base_pt, axis)?
    {
        return Err(SolidError::sweep(
            OP_NON_MANIFOLD,
            SweepFailure::FaceTurnedInItsPlane {
                face,
                drift,
                tolerance,
            },
        ));
    }
    // The geometry builder requires a positive angle. Reversing the axis preserves
    // the requested motion while keeping its arc and surface orientation consistent.
    // A zero axis falls back to +Z first, so the fallback turn is the requested one.
    let axis = axis.unitize_or_z();
    let (axis, angle_deg) = if angle_deg < 0.0 {
        (-axis, -angle_deg)
    } else {
        (axis, angle_deg)
    };
    let rotation = RotationalSweepGeometry::new(base_pt, axis, angle_deg, ZONE_TOL_3D);
    let geometry = SweepGeometry::Rotation(rotation);
    non_manifold_sweep_with(k, brep, &geometry, do_stitching, do_merge, selection)
}

/// A new B-rep filled by `body` (`new SmBrep()`, `SmPrimitiveCreation`, the call).
fn build(
    k: &mut Kernel,
    body: impl FnOnce(&mut PrimitiveCreation, &mut PrimitiveModel<'_>) -> Result<()>,
) -> Result<Brep> {
    let brep = PrimitiveModel::build_new(k, body).map(|(mut brep, ())| {
        // (not upstream: the port's cached topology fields, true for the caller)
        brep.refresh_cached_topology();
        brep
    })?;
    // (not upstream, #2136 / #2372: a cancel a status-ignoring helper absorbed still
    // ends the sweep as `Cancelled`, never `Ok`)
    k.check_cancelled(OP_SWEEP)?;
    Ok(brep)
}

/// The start, side and end faces of a curve sweep.
type SweepFaces = (Vec<FaceId>, Vec<FaceId>, Vec<FaceId>);

/// A curve sweep into a new B-rep with its face lists.
fn curve_sweep(
    k: &mut Kernel,
    body: impl FnOnce(&mut PrimitiveCreation, &mut PrimitiveModel<'_>, &mut SweepFaces) -> Result<()>,
) -> Result<CurveSweep> {
    curve_sweep_with(k, body).map(|(sweep, ())| sweep)
}

/// [`curve_sweep`] whose `body` also returns a value.
fn curve_sweep_with<R>(
    k: &mut Kernel,
    body: impl FnOnce(&mut PrimitiveCreation, &mut PrimitiveModel<'_>, &mut SweepFaces) -> Result<R>,
) -> Result<(CurveSweep, R)> {
    let (mut brep, ((start_faces, side_faces, end_faces), extra)) =
        PrimitiveModel::build_new(k, |pc, model| {
            let mut faces = SweepFaces::default();
            let extra = body(pc, model, &mut faces)?;
            Ok((faces, extra))
        })?;
    // (not upstream: the port's cached topology fields, true for the caller)
    brep.refresh_cached_topology();
    // (not upstream, #2136 / #2372: as in `build`)
    k.check_cancelled(OP_SWEEP)?;
    Ok((
        CurveSweep {
            brep,
            start_faces,
            side_faces,
            end_faces,
        },
        extra,
    ))
}

/// The `SmBSplineCurve` a path or scale curve is (upstream's parameter type): a
/// B-spline, or the B-spline part of a line or conic derived from it.
fn bspline_of(curve: &Curve, op: &'static str) -> Result<BSplineCurve> {
    match curve.clone().into_kind() {
        CurveKind::BSpline(b) => Ok(b),
        CurveKind::Line(l) => Ok(l.base_with_nurb()?.into_owned()),
        CurveKind::Ellipse(e) => Ok(e.base().clone()),
        CurveKind::Hyperbola(h) => Ok(h.base().clone()),
        CurveKind::Parabola(p) => Ok(p.base().clone()),
        _ => Err(SolidError::invalid_input(
            op,
            "curve is not an SmBSplineCurve",
        )),
    }
}

/// The path, scale-reference and scale curves of a face or edge curve sweep as
/// `SmBSplineCurve`s.
fn sweep_curves(
    path: &Curve,
    scale_reference: Option<&Curve>,
    scale: Option<&Curve>,
    op: &'static str,
) -> Result<(BSplineCurve, Option<BSplineCurve>, Option<BSplineCurve>)> {
    Ok((
        bspline_of(path, op)?,
        scale_reference.map(|c| bspline_of(c, op)).transpose()?,
        scale.map(|c| bspline_of(c, op)).transpose()?,
    ))
}

#[cfg(test)]
#[path = "api_brep_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): patch 0018, T1.
