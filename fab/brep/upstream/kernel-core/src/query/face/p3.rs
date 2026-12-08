//! `SmFace` queries, part 3: the tight bounding box of a face
//! (`SmFace::CalculateTightBoundingBox`), the classification of a UV line against a face
//! (`sm_FaceClassifyUVLine`), the loop bisector `SmFace::ClassifyLoops` classifies a
//! loop with (`sms_FindAndClassifyLoopBisector`), and the sector classification of a
//! curve crossing the face boundary at an edge or vertex
//! (`SmFace::SectorClassifyCurveOn`).
//!
//! Upstream: `source/SMLib/src/SmFace.cpp`, `source/SMLib/inc/SmFace.h`,
//! `source/SMLib/inc/SmCurveClass.h` (`SmClassifyProblem`).
//!
//! | Rust                                          | Upstream                                    |
//! |-----------------------------------------------|---------------------------------------------|
//! | [`calculate_tight_bounding_box`], [`calculate_tight_bounding_box_into`] | `SmFace::CalculateTightBoundingBox` |
//! | `face_directed_max` (WR-588), `cell_directed_max`, `cell_monotone`, `cell_division` (WR-651) | `sm_FaceDirectedMax`, `sm_CellDirectedMax`, `sm_CellMonotone` (the fork tangency-labs/smlib@9d44c1b), `sm_CellDivision` (tangency-labs/smlib@326de73) |
//! | [`face_classify_uv_line`]                     | `sm_FaceClassifyUVLine` (file static)       |
//! | [`face_classify_uv_line_mut`]                 | `sm_FaceClassifyUVLine` (in place)          |
//! | [`find_and_classify_loop_bisector`], [`LoopBisector`] | `sms_FindAndClassifyLoopBisector`   |
//! | [`sector_classify_curve_on`], [`SectorEdgeuse`], [`SectorClassifyInput`], [`SectorClass`] | `SmFace::SectorClassifyCurveOn` |
//! | [`ClassifyProblem`] (re-export of [`crate::query::face::p1::ClassifyProblem`]) | `SmClassifyProblem` (`SmCurveClass.h`) |
//! | [`ClassifyCurveObjects`], [`LoopObjectCurves`] | the curves `ReSet` stores in an `SmCurveClassification` |
//! | `surface_is_planar`, `surface_bounding_box` (private) | `SmSurface::IsPlanar`, `SmSurface::CalculateBoundingBox` of the face's surface |
//! | `find_element_in_masked_array` (private)      | `SmTArray::FindElementInMaskedArray`        |
//! | [`check_face_coordinates`]                    | none (HANG-29 guard)                        |
//!
//! Deviations:
//! - **Coordinate bound (HANG-29).** [`calculate_tight_bounding_box`] and the face
//!   point and edge-curve classifications of `query::face::p1` first refuse a face whose
//!   vertices, loose edge boxes or loose surface box reach a coordinate above `1e150`
//!   ([`check_face_coordinates`]); upstream does not return on such a face.
//! - **Object model.** The face is a record of a [`Brep`]; the functions take the B-rep
//!   and the face's id. Statuses are results: `SM_SUCCESS` is `Ok`, `SER` / `NER`
//!   returns propagate as errors, `AERN_MSG(.., SM_ERR_INVALID_INPUT, ..)` is
//!   [`SolidError::InvalidInput`] (the bisector's `SM_ERR_METHOD_FAILURE_QUITING`
//!   check is unreachable: a failed drop skips the edge use first). Null pointers upstream dereferences (an edge use without
//!   edge, an edge without curve, a face without surface, a loop without loop use, a
//!   missing mate or vertex use) are [`SolidError::InvalidInput`].
//! - **Classification handles.** The curves a classification classifies are handles
//!   of the caller's choosing ([`CurveOnClassifyObjects`]); the curves these functions
//!   make (the UV line of [`face_classify_uv_line`], the curve on surface and UV trim
//!   line of [`find_and_classify_loop_bisector`]) are handed to the caller's
//!   [`ClassifyCurveObjects`], which returns their handles and resolves them (upstream:
//!   pointers the classification or the caller deletes; the `SmObjDelete` cleanups and
//!   `ReplaceObj` are the replacement of the stored curves). [`LoopObjectCurves`]
//!   borrows the B-rep and resolves the face, surface, topology, edge curve and trim
//!   curve handles `CurveOnClassify` makes against it.
//! - **B-rep snapshots.** `PointClassify` (tight box) and `SmEdge::IsSeam` (bisector)
//!   may attach missing UV trim curves to the B-rep, and `SetUVTrimCurve` then raises
//!   the edge (and vertex) tolerances, which changes later tolerance-expanded boxes.
//!   The tight box takes a [`LazyBrep`]: given `&mut Brep` the edits persist, as
//!   upstream; given `&Brep` they go to a private copy and are lost. The bisector's
//!   `IsSeam` and classifications share one snapshot of the B-rep (a
//!   `CurveOnClassifyCache`, shared by every loop of `SmFace::ClassifyLoops`): the
//!   healer copies its UV trims, tolerance growth and gap caches back to its B-rep, as
//!   upstream's stay on the face's own B-rep; the public entry points discard it.
//! - **Surface boxes of a face's surface.** `IsPlanar` and `CalculateBoundingBox` of a
//!   B-spline, plane or surface of revolution expand their boxes by the owning face's
//!   tolerance (`GetFace()->GetTolerance()`); the port's surface cannot reach its face,
//!   so `calculate_tight_bounding_box` computes the unexpanded boxes and expands them
//!   by the face's tolerance itself (the expansion is the last step upstream).
//! - **Ignored statuses.** Where upstream ignores a status (`GlobalPointSolve` and
//!   `PointClassify` in the tight box, `EuclidianStepOff`, `CurveOnClassify` in the
//!   bisector, `SetMinMax`) the port ignores the error, except
//!   [`SolidError::Unported`], which propagates. A failed `GlobalPointSolve` gives no
//!   solutions; a failed `EuclidianStepOff` leaves its start parameter, unclamped (its
//!   outputs as upstream initialises them); a failed surface evaluation in the tight
//!   box adds the partially evaluated point, as `SmSurfaceEval::Pos` returns it. The
//!   fork's `sm_CellDirectedMax` (WR-588) propagates the solve's and the classification's
//!   errors where upstream's tight box ignores them; the port's search ignores them as
//!   upstream's tight box does, so the two differ only where those calls fail outright. A failed solve
//!   in the trimmed-face search gives a cell with no solution, which counts with its loose
//!   box, so the box only grows (safer than the fork's SER, which would fail the box).
//! - **A hole's outside is the face.** `SectorClassifyCurveOn`'s loop-containment retry
//!   takes a stepped-off point that an inner loop measured clockwise
//!   ([`compute_loop_orientation`](crate::topology::face::p3::compute_loop_orientation))
//!   does not wind around for inside the face when the face's outer loop winds it
//!   counter-clockwise and none of its inner loops winds it, each loop reading the point
//!   in its own period of a closed surface (`holds_point_beside_hole`). Upstream reads
//!   every point its loop does not wind around as outside, so a curve leaving a vertex
//!   of a hole into the face, tangent to the hole's boundary there, was classified out
//!   of the face. Every other reading keeps upstream's: outside.
//! - **Same curve on two edges.** `SectorClassifyCurveOn` compares the curve pointers
//!   of two different edges; an edge owns its curve in the port, so two edges never
//!   share one (`bSingleCurveOnEdges` is always false), as in `query::edge`.
//! - **Secants within tolerance.** `SectorClassifyCurveOn` ends a single edge's sectoring
//!   once no angle between the curve's and the edge's tangents is below 2°. After the
//!   first round those tangents are secants to the stepped-off points, and the port
//!   accepts them only once the points are more than the intersection tolerance apart: a
//!   curve a hair inside a tangent edge turns its secant past 2° at a step of a tolerance
//!   while still within tolerance of the edge, and upstream reads it inside a face it only
//!   touches.
//! - **A containment reading within tolerance.** `SectorClassifyCurveOn`'s loop-containment
//!   retry trusts the side of a stepped-off point only when the point is more than the
//!   intersection tolerance off both of the sector's edges, as the secants above, and steps on
//!   otherwise; a curve that never parts from them so far keeps its farthest reading and its
//!   possible problem. Upstream passes `ContainsUVPoint` that tolerance, which ignores it and
//!   reads a point on an edge only within the edge's own: a curve that leaves the vertex along
//!   an edge to a high order, and that lies on its surfaces only to its own larger tolerance (a
//!   curvature round's end rib), was classified by the side its fit's error took (#21178).
//! - **The turn round a sliver's tip (#10564).** `SectorClassifyCurveOn` reads a sector whose
//!   bounding tangents lie under 1e-3 rad apart as too small to hold the curve. Upstream takes
//!   the unsigned angle between them, so the sector that is all the turn but a sliver (the
//!   material round the tip of a sketch's sliver notch) was read as the sliver, outside from
//!   every direction. The port keeps upstream's reading unless EU2's tangent leans decisively
//!   away from EU1's binormal (measured against the binormal's part square to EU1's tangent,
//!   past the rounding floor and half the angle's sine): collinear tangents, rounding noise and
//!   tangents that leave the plane keep it.
//! - **`SmCrvOnSurf`** preserves a face surface's concrete dispatch.
//! - **`FindElementInMaskedArray` (`WR-167`).** Each element is searched only when
//!   its own mask bit is set; indices beyond the mask width have no bit. This corrects
//!   upstream's `1<ii` comparison (`WR-167`).
//! - **Dropped** (no effect on results in the reference build, which defines neither
//!   `SM_DEBUG_CODE` nor active asserts): the debug graphics and dumps, every
//!   `SM_ASSERT*` and `SM_DBG_WARN`, `lFaceIndx` of `SectorClassifyCurveOn` (debug only),
//!   the never-read `dUVScale` of `sm_FaceClassifyUVLine` (its
//!   `ApproxDerivativeLengths` call is kept for its [`SolidError::Unported`]).
//! - **Unported callees.** Only through callees (`SmEdgeuse::EvaluateBinormal` is wired
//!   to `topology.edgeuse_p3`, whose own stubs propagate).
//! - **Loops.** The trimmed-face search (WR-588) takes its cells from an explicit
//!   stack, not recursion, bounded at `FACE_EXTREME_MAX_DEPTH` (16 halvings) and
//!   `FACE_EXTREME_MAX_CELLS` (4096 cells); a cell past either counts with its own bound.
//!   Not the fork's (#21660): on a surface open both ways the search starts from the box of
//!   the face's UV trims, not the surface's whole domain; a cell no trim box meets whose
//!   middle is outside the face is set aside; a surface without a subpatch (an offset) is
//!   bounded and tested for monotony over a cell by the enclosure of its definition; and a
//!   cell at the limits counts with a bound, never with the solver's value at a point off
//!   the face.
//!   Not the fork's (#14452): each cell of a B-spline face open both ways is solved on its
//!   exact subpatch over the cell, not on the whole surface (a solve's control-net guesses
//!   read every control point of the surface it is given), and a cell whose subpatch's
//!   control points reach no higher than the box so far is skipped unsolved. A cell whose
//!   subpatch gives no solution is divided, and at the limits counts with that bound, its
//!   control-point hull raised by the subpatch's rounding (its loose box when that has no
//!   finite bound, a typed error when neither has).
//!   Not the fork's (#13753): such a cell is set aside only on bounds (its control
//!   points' greatest; their least, with every solution classified outside; or a
//!   monotone net), a solve's value at a point in the face only raising the box so far,
//!   and at the limits it counts with its own bound; a way along which its control
//!   values are level is not halved. The fork set a cell aside on its solve's value,
//!   which the surface takes but need not be its greatest.
//!   Not the fork's (#23004): the cells of a face closed in a way are decided so as well.
//!   A closed loop's net has a subpatch over each of its cells, and a ridge inside such a
//!   face (a loft's bulge past its sections' major axis) takes no value of a solve's, so
//!   the fork set every cell aside on the box so far and left the bulge out.
//!   Not the fork's (#18809): a procedural blend cell whose net hull, raised by its
//!   extraction rounding and definition certificate, cannot enlarge the box is skipped
//!   before solving on the definition, whether the surface is open or closed.
//!   Not the fork's (#14460): a cell is divided only the ways a knot lies inside it while
//!   either way has one, halved both ways only once it lies within one span each way.
//!   The step-off loops keep upstream's bounds (20 rounds in the sector
//!   classification; its UV fallback doubles the step-off until it leaves the curve
//!   interval, and stops after [`MAX_UV_STEP_OFF_ROUNDS`] rounds when the curve
//!   derivative vanishes and the step-off never clamps). The bisector tries at most 6
//!   angles per edge use. No recursion.

use crate::math::det;
use std::collections::BTreeSet;

use crate::blend::fillet_section::interval::{round_up, Ivl};
use crate::blend::fillet_section::series::V3;
use crate::curve::crv_on_surf::CrvOnSurf;
use crate::curve::curve::p2::{euclidian_step_off, CurveKind, StepOff};
use crate::curve::curve::Curve;
use crate::curve::line::Line;
use crate::error::query::QueryFailure;
use crate::error::{ignored, EntityRef, Result, SolidError};
use crate::geom::extent1d::Extent1d;
use crate::geom::extent2d::Extent2d;
use crate::geom::extent3d::Extent3d;
use crate::geom::global_solver::{SolutionRequested, SolverOperation};
use crate::geom::point_set::PointContainment;
use crate::geom::pseudo_box::PseudoBox;
use crate::geom::solution_array::OperandObject;
use crate::geom::tol::{is_degenerate_vec3, scaled_zero2, xsect_tol_3d_from_zones, zone_tol3d};
use crate::geom::vector2d::Vec2;
use crate::heal::face_props::{ClassifyLoopIo, ContainmentType, FaceProps, LoopObject, SS_NONE};
use crate::heal::face_props::{SS_UMAX, SS_UMIN, SS_VMAX, SS_VMIN};
use crate::intersect::curve_class::p1::CurveClassification;
use crate::intersect::curve_class::p2::ResetOptions;
use crate::intersect::point_class::{
    ClassGeometry, ClassObject, PointClassType, PointClassification,
};
use crate::kernel::Kernel;
use crate::math::{max2, min3, Point2, Point3, Vec3, EFF_ZERO, EFF_ZERO_SQ, EFF_ZERO_SQRT, PI};
use crate::nurbs::b_spline_surface::BSplineSurface;
use crate::nurbs::b_spline_surface::BSplineSurfaceForm;
use crate::nurbs::b_spline_surface::BoundingBoxRequest;
use crate::nurbs::b_spline_surface::SurfParamType;
use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
use crate::nurbs::knots::Side;
use crate::nurbs::math::gamma;
use crate::query::brep::LazyBrep;
use crate::query::curve_surface_gap::NetSurface;
use crate::query::edge as qe;
use crate::query::face::p2::{
    curve_on_classify, curve_on_classify_cached, curve_on_classify_mut, face_vertices,
    point_classify, point_classify_prepared, CurveOnClassifyBrep, CurveOnClassifyCache,
    CurveOnClassifyObjects, PointClassifyOptions,
};
use crate::query::r#loop::contains_uv_point;
use crate::surface::plane::Plane;
use crate::surface::surface::p2::SurfaceEval;
use crate::surface::surface::p4::global_point_solve_starts;
use crate::surface::surface::p5::DropPointOptions;
use crate::surface::surface::p7::{approx_derivative_lengths, drop_vectors_at};
use crate::surface::surface::{Surface, SurfaceKind};
use crate::surface::surface_point_solve::p1::SurfPtGlobalSolver;
use crate::surface::volume::Volume;
use crate::topology::edgeuse::p1 as eu1;
use crate::topology::edgeuse::p2::BinormalEval;
use crate::topology::topology_traverser::face_edges;
use crate::topology::{edge as topo_edge, loopuse, vertexuse};
use crate::topology::{Brep, EdgeId, EdgeuseId, FaceId, LoopId};

const OP_TIGHT: &str = "query::face::p3::calculate_tight_bounding_box";
const OP_UV_LINE: &str = "query::face::p3::face_classify_uv_line";
const OP_BISECTOR: &str = "query::face::p3::find_and_classify_loop_bisector";
const OP_SECTOR: &str = "query::face::p3::sector_classify_curve_on";
const OP_OBJECTS: &str = "query::face::p3::LoopObjectCurves";

// `SM_ERR_INVALID_INPUT`.

/// The most step-off rounds of the sector classification (`lCount < 20`).
const MAX_STEP_OFF_ROUNDS: u32 = 20;

/// The most rounds of the UV fallback of [`sector_classify_curve_on`] when the curve's
/// derivative vanishes at its end (upstream doubles the step-off until
/// `EuclidianStepOff` clamps, which a curve that never gets that far from its start
/// point would not do). Far above what a doubling step-off of a finite curve needs.
pub const MAX_UV_STEP_OFF_ROUNDS: u32 = 2048;

/// The reason of the [`SolidError::InvalidInput`] of a handle type that cannot name
/// the curves a classification makes ([`LoopObjectCurves`]).
pub const NO_CURVE_HANDLES: &str = "the classification handle type cannot name its curves";

fn null(operation: &'static str, reason: &'static str) -> SolidError {
    SolidError::invalid_input(operation, reason)
}

/// `return(SM_ERR_INVALID_INPUT)` over the vector operation's error `cause`, which stays
/// the cause.
fn invalid_status(operation: &'static str, cause: SolidError) -> SolidError {
    crate::error::Failure::new(operation, QueryFailure::ZeroLengthVector)
        .caused_by(cause)
        .into_error()
}

/// `SER(v.Unitize())`: the unit vector, or the `SM_ERR_INVALID_INPUT` status of a zero
/// vector.
fn unitize_ser(v: Vec3, operation: &'static str) -> Result<Vec3> {
    v.unitize().map_err(|e| invalid_status(operation, e))
}

/// `SER(a.AngleBetween(b, ang))`: the angle, or the `SM_ERR_INVALID_INPUT` status of a
/// zero vector.
fn angle_ser(a: Vec3, b: Vec3, operation: &'static str) -> Result<f64> {
    a.angle_between(b).map_err(|e| invalid_status(operation, e))
}

/// The point and first derivative of an evaluation (`sPV[0]`, `sPV[1]`).
fn pv(v: &[Vec3], operation: &'static str) -> Result<[Vec3; 2]> {
    match v {
        [p, d, ..] => Ok([*p, *d]),
        _ => Err(null(operation, "short curve evaluation")),
    }
}

/// `SM_IS_BETWEEN(c, a, b)`: `c` strictly inside the open interval between `a` and
/// `b` shrunk by their scaled zero.
fn is_between(c: f64, a: f64, b: f64) -> bool {
    let z = scaled_zero2(&a, &b);
    ((a + z) < c && c < (b - z)) || ((b + z) < c && c < (a - z))
}

/// `SM_RAD2DEG`.
fn rad2deg(r: f64) -> f64 {
    r * (180.0 / PI)
}

/// `SM_DEG2RAD`.
fn deg2rad(d: f64) -> f64 {
    d * (PI / 180.0)
}

/// The face's surface, which upstream dereferences.
fn face_surface<'b>(b: &'b Brep, f: FaceId, operation: &'static str) -> Result<&'b Surface> {
    b.face(f)?
        .surface
        .as_ref()
        .ok_or_else(|| null(operation, "face without surface"))
}

/// The edge of an edge use, which upstream dereferences.
fn eu_edge(b: &Brep, eu: EdgeuseId, operation: &'static str) -> Result<EdgeId> {
    eu1::edge(b, eu)?.ok_or_else(|| null(operation, "edge use without edge"))
}

/// The curve of an edge, which upstream dereferences.
fn edge_curve<'b>(b: &'b Brep, e: EdgeId, operation: &'static str) -> Result<&'b Curve> {
    b.edge(e)?
        .curve
        .as_ref()
        .ok_or_else(|| null(operation, "edge without curve"))
}

/// `EuclidianStepOff` with its status ignored: the parameter found and whether the
/// search was clamped (on a failure, the outputs as upstream initialises them: the
/// start parameter, not clamped).
fn step_off(
    k: &Kernel,
    curve: &Curve,
    interval: &Extent1d,
    start_param: f64,
    orient: OrientType,
    distance: f64,
    tol_3d: f64,
) -> Result<StepOff> {
    Ok(ignored(euclidian_step_off(
        k,
        curve,
        interval,
        start_param,
        orient == OrientType::Same,
        distance,
        tol_3d,
    ))?
    .unwrap_or(StepOff {
        converged: false,
        clamped: false,
        end_param: start_param,
    }))
}

// ---- surface boxes of the face's surface ----------------------------------------------------

/// Whether `s` is a surface whose box `SmBSplineSurface::CalculateBoundingBox` makes
/// (expanding it by its face's tolerance).
fn has_b_spline_box(s: &Surface) -> bool {
    matches!(
        s.kind(),
        SurfaceKind::BSpline(_)
            | SurfaceKind::Plane(_)
            | SurfaceKind::SurfOfRevolution(_)
            | SurfaceKind::SurfOfExtrusion(_)
            | SurfaceKind::Cone(_)
            | SurfaceKind::Sphere(_)
            | SurfaceKind::Torus(_)
    )
}

/// The zone tolerance the B-spline box override expands by when `s` is owned by a
/// face: that face's tolerance (`GetFace()->GetTolerance()`); `None` without face
/// owner.
fn owning_face_tolerance(b: &Brep, f: FaceId, s: &Surface) -> Result<Option<f64>> {
    Ok(if has_b_spline_box(s) && s.face()?.is_some() {
        Some(b.face(f)?.tolerance)
    } else {
        None
    })
}

/// `pSurface->IsPlanar(dTol3d)` of face `f`'s surface.
pub(crate) fn surface_is_planar(
    k: &Kernel,
    b: &Brep,
    f: FaceId,
    s: &Surface,
    tol_3d: f64,
) -> Result<bool> {
    let base = match s.kind_with_nurb(k)? {
        SurfaceKind::BSpline(bs) => Some(bs),
        SurfaceKind::SurfOfRevolution(r) => Some(r.base()),
        SurfaceKind::SurfOfExtrusion(r) => Some(r.base()),
        SurfaceKind::Cone(c) => Some(c.rev().base()),
        SurfaceKind::Sphere(s) => Some(s.base().base()),
        SurfaceKind::Torus(s) => Some(s.base().base()),
        _ => None,
    };
    if let (Some(bs), Some(face_tol)) = (base, owning_face_tolerance(b, f, s)?) {
        // SmSurface::IsPlanar: the planarity of the PseudoBox of
        // CalculateBoundingBox(GetNaturalUVDomain()), expanded by the face tolerance
        let req = BoundingBoxRequest {
            normal: false,
            pseudo: true,
            polar: false,
            pseudo_guess: None,
            polar_guess: None,
            expand_by_zone_tol: false,
            expand_tolerance: None,
        };
        let pseudo =
            ignored(bs.calculate_bounding_box(k, &s.natural_uv_domain_with_nurb(k)?, &req))?
                .and_then(|r| r.pseudo)
                .map_or_else(PseudoBox::new, |mut p| {
                    p.expand_absolute(face_tol);
                    p
                });
        return Ok(pseudo.is_planar(tol_3d).is_planar);
    }
    Ok(s.is_planar(k, tol_3d)?.is_planar)
}

/// `pSurface->CalculateBoundingBox(crUVDomain, &sBox)` (axis-aligned box only, expanded
/// by the zone tolerance) of face `f`'s surface.
pub(crate) fn surface_bounding_box(
    k: &Kernel,
    b: &Brep,
    f: FaceId,
    s: &Surface,
    uv_domain: &Extent2d,
) -> Result<Extent3d> {
    let face_tol = owning_face_tolerance(b, f, s)?;
    let boxes = s.calculate_bounding_box(k, uv_domain, [true, false, false], face_tol.is_none())?;
    let mut normal = boxes.normal_box.unwrap_or_default();
    if let Some(t) = face_tol {
        normal.expand_absolute(t);
    }
    Ok(normal)
}

// ---- coordinate bound (HANG-29) ---------------------------------------------------------------

/// The loose axis-aligned edge box [`check_face_coordinates`] reads.
const EDGE_NORMAL_BOX: crate::nurbs::b_spline_curve::BoundingBoxRequest =
    crate::nurbs::b_spline_curve::BoundingBoxRequest {
        normal: true,
        pseudo: false,
        polar: false,
    };

/// Refuses a face whose geometry reaches a coordinate beyond
/// [`crate::limits::MAX_COORDINATE_MAGNITUDE`] (`1e150`): its vertex points, the loose
/// boxes of its edges and the loose box of its surface over the face's UV domain. The
/// face queries that classify points on the face run it first
/// ([`calculate_tight_bounding_box`], [`crate::query::face::p1::point_3d_classify`],
/// [`crate::query::face::p1::edge_curve_on_classify`]): upstream creates the face's UV
/// trim curves there, and with such a coordinate `GlobalCoincidenceChecker` under
/// `CreateUVTrimCurve` does not return (HANG-29; nightly fuzz `query.face_p1`
/// `fuzz00201`, a B-spline face with a control point of `1e300`). A lookup that fails
/// here is left to the query itself, which reports it in upstream's order.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] (`operation`) for such a face.
pub fn check_face_coordinates(
    k: &Kernel,
    b: &Brep,
    f: FaceId,
    operation: &'static str,
) -> Result<()> {
    use crate::limits::exceeds_coordinate_bound as beyond;
    let point_beyond = |p: Point3| beyond(p.x) || beyond(p.y) || beyond(p.z);
    let box_beyond = |e: &Extent3d| {
        (0..3).any(|i| {
            let (lo, hi) = (e.min_at(i), e.max_at(i));
            lo <= hi && (beyond(lo) || beyond(hi))
        })
    };
    let refuse = || {
        Err(SolidError::invalid_input(
            operation,
            "face geometry coordinate above 1e150 (HANG-29)",
        ))
    };
    let Ok(face) = b.face(f) else {
        return Ok(());
    };
    for v in face_vertices(b, f, false, None).unwrap_or_default() {
        if b.vertex(v).is_ok_and(|v| point_beyond(v.point)) {
            return refuse();
        }
    }
    for e in face_edges(b, f).unwrap_or_default() {
        if let Ok(boxes) = qe::calculate_bounding_box(k, b, e, EDGE_NORMAL_BOX, false) {
            if boxes.normal.as_ref().is_some_and(box_beyond) {
                return refuse();
            }
        }
    }
    if let Some(s) = face.surface.as_ref() {
        let uv_domain = face.uv_domain;
        if surface_bounding_box(k, b, f, s, &uv_domain).is_ok_and(|e| box_beyond(&e)) {
            return refuse();
        }
    }
    Ok(())
}

pub(crate) fn box_exceeds_coordinate_bound(e: &Extent3d) -> bool {
    use crate::limits::exceeds_coordinate_bound as beyond;
    (0..3).any(|i| {
        let (lo, hi) = (e.min_at(i), e.max_at(i));
        lo <= hi && (beyond(lo) || beyond(hi))
    })
}

pub(crate) fn check_face_coordinates_checked(
    k: &Kernel,
    b: &Brep,
    f: FaceId,
    verts_and_edges_checked: bool,
    operation: &'static str,
) -> Result<()> {
    if !verts_and_edges_checked {
        return check_face_coordinates(k, b, f, operation);
    }
    let Ok(face) = b.face(f) else {
        return Ok(());
    };
    if let Some(s) = face.surface.as_ref() {
        let uv_domain = face.uv_domain;
        if surface_bounding_box(k, b, f, s, &uv_domain)
            .is_ok_and(|e| box_exceeds_coordinate_bound(&e))
        {
            return Err(SolidError::invalid_input(
                operation,
                "face geometry coordinate above 1e150 (HANG-29)",
            ));
        }
    }
    Ok(())
}

// ---- SmFace::CalculateTightBoundingBox --------------------------------------------------------

/// `SmFace::CalculateTightBoundingBox`: the box of the face's vertices, grown by the
/// tight box of every face edge; unless the surface is planar (`SM_EFF_ZERO`) or its
/// loose box over the face's UV domain already lies inside, grown by the surface points
/// that maximise the signed distance along `±x`, `±y`, `±z` inside the face's trim
/// (`face_directed_max`; not upstream, WR-588, #1799: upstream takes the surface's global
/// solve over the face's domain and keeps the solutions that classify on the face, not
/// `SM_PC_UNKNOWN`, so a face whose surface peaks outside the trim was boxed too small).
///
/// # Errors
///
/// `SM_ERR_NULL_POINTER`-like [`SolidError::InvalidInput`] for a face without surface;
/// [`SolidError::InvalidInput`] for a face with a coordinate above `1e150` (HANG-29,
/// [`check_face_coordinates`]); those of [`face_vertices`], the edge boxes ([`qe::calculate_tight_bounding_box`]),
/// the planarity test and the surface's loose box; [`SolidError::Unported`] from the
/// cells' solves and point classifications.
pub fn calculate_tight_bounding_box<'a>(
    k: &Kernel,
    b: impl Into<LazyBrep<'a>>,
    f: FaceId,
) -> Result<Extent3d> {
    let mut lb = b.into();
    let prepared_only = matches!(lb, LazyBrep::Prepared(_));
    let salt = super::bounds_memo::salt(k, lb.get());
    if !prepared_only {
        if let Some(d) = salt.and_then(|s| super::bounds_memo::face_digest(lb.get(), f, s)) {
            if let Some(super::bounds_memo::FaceBox::Exact(exact)) =
                super::bounds_memo::lookup(k, d)
            {
                return Ok(exact);
            }
        }
    }
    let mut face_bbox = Extent3d::new();
    calculate_tight_bounding_box_into(k, &mut lb, f, &mut face_bbox)?;
    if let Some(after) = salt.and_then(|s| super::bounds_memo::face_digest(lb.get(), f, s)) {
        super::bounds_memo::insert(k, after, super::bounds_memo::FaceBox::Exact(face_bbox));
    }
    Ok(face_bbox)
}

/// Fast path for an analytic planar face (`SurfaceKind::Plane`) with at least one edge carrying a
/// curve: its vertices and edges are already in the B-rep's tight box, so it adds nothing beyond
/// them while still enforcing the HANG-29 coordinate bound on its surface.
pub(crate) fn analytic_plane_adds_nothing(
    k: &Kernel,
    b: &Brep,
    f: FaceId,
    verts_and_edges_checked: bool,
) -> Result<bool> {
    let Ok(face) = b.face(f) else {
        return Ok(false);
    };
    let Some(surface) = face.surface.as_ref() else {
        return Ok(false);
    };
    if !matches!(surface.kind(), SurfaceKind::Plane(_)) {
        return Ok(false);
    }
    check_face_coordinates_checked(k, b, f, verts_and_edges_checked, OP_TIGHT)?;
    for e in face_edges(b, f)? {
        if b.edge(e)?.curve.is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether [`calculate_tight_bounding_box_into`] of `f` could add nothing to its B-rep's
/// tight box once that holds every vertex and every edge's tight box (or the edge's loose
/// box lay inside it): so for a planar face with an edge that has a curve, whose own box
/// is its vertices and those edge boxes alone. A face without such an edge is bounded by
/// its surface over its domain, and a curved face by its surface too: both are `false`.
/// It makes the same coordinate and surface checks first, so those refusals stay.
///
/// # Errors
///
/// Those of the checks, the face's edges and the planarity test.
pub(crate) fn adds_nothing_to_brep_box(
    k: &Kernel,
    b: &Brep,
    f: FaceId,
    verts_and_edges_checked: bool,
) -> Result<bool> {
    check_face_coordinates_checked(k, b, f, verts_and_edges_checked, OP_TIGHT)?;
    let surface = face_surface(b, f, OP_TIGHT)?.clone_for_evaluation()?;
    let mut has_curve = false;
    for e in face_edges(b, f)? {
        if b.edge(e)?.curve.is_some() {
            has_curve = true;
            break;
        }
    }
    Ok(has_curve && surface_is_planar(k, b, f, &surface, EFF_ZERO)?)
}

/// The loose box of an edge's curve, as the B-rep's edge pass asks for it.
const EDGE_LOOSE_BOX: crate::nurbs::b_spline_curve::BoundingBoxRequest =
    crate::nurbs::b_spline_curve::BoundingBoxRequest {
        normal: true,
        pseudo: false,
        polar: false,
    };

/// Grows `brep_bbox` by what the tight box of the cone or cylinder face `f` holds outside
/// it, without solving the tight boxes of the face's edges: `true` when done, `false` (and
/// `brep_bbox` as it was) when `f` is not a cone face whose edges all have curves, or when
/// the cone's check falls back, so that the caller solves the face (#23166's holes).
///
/// `brep_bbox` must hold every vertex of the B-rep and, for each edge, its tight box or a
/// loose box of its curve, as the vertex and edge passes of
/// [`crate::query::brep::calculate_tight_bounding_box`] leave it. For such a face,
/// [`calculate_tight_bounding_box_into`] is its vertices and its edges' tight boxes, which
/// `brep_bbox` holds already (an edge's tight box lies in its curve's loose box, with its
/// vertices), and the candidate points of [`cone_tight_box_complete`] that classify inside
/// the face (#22664: a linear coordinate on a ruling is affine, so its extremes over the
/// face lie on the face's edges, its UV domain's ends or the apex). Those candidates are
/// tested here against `brep_bbox`: a point inside it adds nothing to it, and a point
/// outside it is classified as the face's own box would classify it. The face's axial
/// levels are read from its vertices and its edges' loose boxes, not their tight boxes;
/// for a rim square to the cone's axis that is the same level, as its control points lie
/// in its plane. Each candidate is a point of the surface, added only when it classifies
/// inside the face, so the box holds no point the face does not reach.
///
/// # Errors
///
/// Those of [`check_face_coordinates`], the face's edges and vertices, the edges' loose
/// boxes, and [`cone_tight_box_complete`]'s conversions and point classifications.
/// Outcome of an analytic cone/sphere shortcut in [`crate::query::brep::calculate_tight_bounding_box`].
#[derive(Clone, Copy, Debug)]
pub(crate) enum AnalyticFaceBox {
    /// Not applicable or fell back; caller should solve the face normally.
    NotHandled,
    /// Face handled and merged into `brep_bbox`; not memoized as a contained upper bound.
    Handled,
    /// Face handled and merged into `brep_bbox`, with certified upper bound `upper` (`face_tight_box ⊆ upper`)
    /// suitable for [`super::bounds_memo::FaceBox::Contained`].
    Contained(Extent3d),
}

pub(crate) fn cone_face_into_brep_box(
    k: &Kernel,
    lb: &mut LazyBrep<'_>,
    f: FaceId,
    verts_and_edges_checked: bool,
    edge_boxes: &std::collections::HashMap<EdgeId, Extent3d>,
    brep_bbox: &mut Extent3d,
) -> Result<AnalyticFaceBox> {
    let b = lb.get();
    if !matches!(face_surface(b, f, OP_TIGHT)?.kind(), SurfaceKind::Cone(_)) {
        return Ok(AnalyticFaceBox::NotHandled);
    }
    check_face_coordinates_checked(k, b, f, verts_and_edges_checked, OP_TIGHT)?;
    let edges = face_edges(b, f)?;
    if edges.is_empty() {
        return Ok(AnalyticFaceBox::NotHandled);
    }
    let mut levels = Extent3d::new();
    for v in face_vertices(b, f, false, None)? {
        levels.add_point(b.vertex(v)?.point);
    }
    for e in edges {
        if b.edge(e)?.curve.is_none() {
            return Ok(AnalyticFaceBox::NotHandled);
        }
        if let Some(&cached) = edge_boxes.get(&e) {
            levels = levels.union(&cached);
        } else if let Some(loose) =
            qe::calculate_bounding_box(k, b, e, EDGE_LOOSE_BOX, false)?.normal
        {
            levels = levels.union(&loose);
        }
    }
    // (a copy that keeps the owning face: the point classifications may edit the B-rep)
    let surface = face_surface(b, f, OP_TIGHT)?.clone_for_evaluation()?;
    let SurfaceKind::Cone(cone) = surface.kind() else {
        return Ok(AnalyticFaceBox::NotHandled);
    };
    let face_zone_tol_3d = zone_tol3d(k, b.face(f)?.tolerance);
    let uv_domain = b.face(f)?.uv_domain;
    if levels.is_contained_by(brep_bbox, 0.0) {
        let mut own = levels;
        if !cone_tight_box_complete(
            k,
            lb,
            f,
            cone,
            &uv_domain,
            face_zone_tol_3d,
            &levels,
            &mut own,
        )? {
            return Ok(AnalyticFaceBox::NotHandled);
        }
        *brep_bbox = brep_bbox.union(&own);
        return Ok(AnalyticFaceBox::Contained(own));
    }
    let mut grown = *brep_bbox;
    if !cone_tight_box_complete(
        k,
        lb,
        f,
        cone,
        &uv_domain,
        face_zone_tol_3d,
        &levels,
        &mut grown,
    )? {
        return Ok(AnalyticFaceBox::NotHandled);
    }
    *brep_bbox = grown;
    Ok(AnalyticFaceBox::Handled)
}

/// Grows `brep_bbox` by what the tight box of the sphere face `f` holds outside it, without
/// solving the tight boxes of the face's edges: `true` when done, `false` (and `brep_bbox`
/// as it was) when `f` is not a sphere face whose edges all have curves, or when the
/// sphere's check falls back, so that the caller solves the face (#24861).
///
/// `brep_bbox` must hold every vertex of the B-rep and, for each edge, its tight box or a
/// loose box of its curve, as the vertex and edge passes of
/// [`crate::query::brep::calculate_tight_bounding_box`] leave it. Every interior extremum
/// of a linear coordinate on a sphere is one of the six cardinal points `O ± r e_i`, and
/// any other extremum lies on the face's boundary edges (already in `brep_bbox`) or its
/// untrimmed UV domain boundary ([`sphere_tight_box_complete`]). Each candidate is added
/// only when it classifies inside the face, so the box holds no point the face does not
/// reach.
///
/// # Errors
///
/// Those of [`check_face_coordinates`], the face's edges, and [`sphere_tight_box_complete`].
pub(crate) fn sphere_face_into_brep_box(
    k: &Kernel,
    lb: &mut LazyBrep<'_>,
    f: FaceId,
    verts_and_edges_checked: bool,
    edge_boxes: &std::collections::HashMap<EdgeId, Extent3d>,
    brep_bbox: &mut Extent3d,
) -> Result<AnalyticFaceBox> {
    let b = lb.get();
    if !matches!(face_surface(b, f, OP_TIGHT)?.kind(), SurfaceKind::Sphere(_)) {
        return Ok(AnalyticFaceBox::NotHandled);
    }
    check_face_coordinates_checked(k, b, f, verts_and_edges_checked, OP_TIGHT)?;
    let edges = face_edges(b, f)?;
    if edges.is_empty() {
        return Ok(AnalyticFaceBox::NotHandled);
    }
    let mut levels = Extent3d::new();
    for v in face_vertices(b, f, false, None)? {
        levels.add_point(b.vertex(v)?.point);
    }
    for e in edges {
        if b.edge(e)?.curve.is_none() {
            return Ok(AnalyticFaceBox::NotHandled);
        }
        if let Some(&cached) = edge_boxes.get(&e) {
            levels = levels.union(&cached);
        } else if let Some(loose) =
            qe::calculate_bounding_box(k, b, e, EDGE_LOOSE_BOX, false)?.normal
        {
            levels = levels.union(&loose);
        }
    }
    let surface = face_surface(b, f, OP_TIGHT)?.clone_for_evaluation()?;
    let SurfaceKind::Sphere(sphere) = surface.kind() else {
        return Ok(AnalyticFaceBox::NotHandled);
    };
    let face_zone_tol_3d = zone_tol3d(k, b.face(f)?.tolerance);
    let uv_domain = b.face(f)?.uv_domain;
    if levels.is_contained_by(brep_bbox, 0.0) {
        let mut own = levels;
        if !sphere_tight_box_complete(k, lb, f, sphere, &uv_domain, face_zone_tol_3d, &mut own)? {
            return Ok(AnalyticFaceBox::NotHandled);
        }
        *brep_bbox = brep_bbox.union(&own);
        return Ok(AnalyticFaceBox::Contained(own));
    }
    let mut grown = *brep_bbox;
    if !sphere_tight_box_complete(k, lb, f, sphere, &uv_domain, face_zone_tol_3d, &mut grown)? {
        return Ok(AnalyticFaceBox::NotHandled);
    }
    *brep_bbox = grown;
    Ok(AnalyticFaceBox::Handled)
}

/// [`calculate_tight_bounding_box`] into the caller's `face_bbox` (`rFaceBBox`), for
/// callers that ignore the status: as upstream, the box of the vertices and edges is
/// written before the surface's part is computed, so a failure there leaves that box;
/// a failure before it (vertices, edge boxes) leaves `face_bbox` as it was.
///
/// # Errors
///
/// Those of [`calculate_tight_bounding_box`].
pub fn calculate_tight_bounding_box_into(
    k: &Kernel,
    lb: &mut LazyBrep<'_>,
    f: FaceId,
    out: &mut Extent3d,
) -> Result<()> {
    let b = lb.get();
    // HANG-29: refuse coordinates the point classifications below cannot handle
    check_face_coordinates(k, b, f, OP_TIGHT)?;
    let mut face_bbox = Extent3d::new();

    // (a copy that keeps the owning face: the point classifications below may edit
    // the B-rep)
    let surface = &face_surface(b, f, OP_TIGHT)?.clone_for_evaluation()?;
    let face_zone_tol_3d = zone_tol3d(k, b.face(f)?.tolerance);

    // Method: get the bounding box of the Vertices.
    // Then get the tight box of each Edge and union it in.
    // Then get our surface's loose BBox (cheap).
    // If it's not entirely contained in the box so far,
    // calculate its tight box and union it in.

    // Vertices:
    for v in face_vertices(b, f, false, None)? {
        face_bbox.add_point(b.vertex(v)?.point);
    } // end loop on Vertices

    // Edges:
    // (not upstream: whether an edge gave a box; an edge without curve gives none, as
    // upstream's `CalculateTightBoundingBox` returns without setting it)
    let mut has_edge_boxes = false;
    let mut all_edges_boxed = true;
    for e in face_edges(b, f)? {
        // Get this Edge's tight box
        if let Some(e_bbox) = qe::calculate_tight_bounding_box(k, b, e)? {
            has_edge_boxes = true;
            face_bbox = face_bbox.union(&e_bbox);
        } else {
            all_edges_boxed = false;
        }
    } // end loop on Edges

    // Not upstream: a face with no edge box (no edge: its trim was smaller than the
    // tolerance, or a loop of a lone vertex; or edges without curves) has a box so far of
    // its vertices at most. The search below stands on that box: it passes over a cell
    // that is monotone, or wholly outside the face, because the edges already hold the
    // extreme. Without edge boxes that premise fails: an empty box's inverted bounds would
    // come back as points (+-1e20 on every axis), and a vertex's point would cut the face
    // short. A plane's early return below would leave the box empty too. The face's points
    // are the surface's over the face's domain, so each side is that domain's own bound as
    // the search bounds a cell it leaves unsolved (`unsolved_cell_top`): the control-point
    // hull of the surface's subpatch over the domain plus its rounding, else the surface's
    // loose box over it. A plane evaluates analytically, not through that subpatch's base,
    // so its analytic box ([`plane_evaluation_box`]) is unioned in. The vertices are
    // unioned in. Over the whole domain the hull can be loose (a sphere or torus face
    // bounded only by lone vertices); it holds the face, which is what the box must do.
    if !has_edge_boxes {
        let uv_domain = b.face(f)?.uv_domain;
        let patch = cell_patch(k, surface, &uv_domain)?;
        let top = |dir: Vec3| -> Result<f64> {
            let hull = patch.as_ref().and_then(|p| patch_hull_max(p, dir));
            unsolved_cell_top(k, lb, f, surface, &uv_domain, hull, dir)
        };
        let max = Point3::new(
            top(Vec3::new(1.0, 0.0, 0.0))?,
            top(Vec3::new(0.0, 1.0, 0.0))?,
            top(Vec3::new(0.0, 0.0, 1.0))?,
        );
        let min = Point3::new(
            -top(Vec3::new(-1.0, 0.0, 0.0))?,
            -top(Vec3::new(0.0, -1.0, 0.0))?,
            -top(Vec3::new(0.0, 0.0, -1.0))?,
        );
        let mut hull_box = Extent3d::from_points(min, max);
        if let SurfaceKind::Plane(plane) = surface.kind() {
            let analytic = plane_evaluation_box(plane, &uv_domain).ok_or_else(|| {
                SolidError::invalid_input(
                    OP_TIGHT,
                    "a planar face without edges has no finite box over its domain",
                )
            })?;
            hull_box = hull_box.union(&analytic);
        }
        *out = if is_empty_box(&face_bbox) {
            hull_box
        } else {
            face_bbox.union(&hull_box)
        };
        return Ok(());
    }

    // Set output to what we have so far.
    *out = face_bbox;

    // Now the surface.
    // If it's a plane, then we're done.
    if surface_is_planar(k, b, f, surface, EFF_ZERO)? {
        return Ok(());
    }

    // #22664 / #24861: a cone, cylinder or sphere face has an exact closed-form finite set
    // of interior and UV-boundary extrema. When every edge already contributed its tight
    // box and those candidates are accounted for, no `face_directed_max` global surface
    // solve is needed.
    let uv_domain = b.face(f)?.uv_domain;
    if all_edges_boxed {
        let levels = face_bbox;
        let mut grown = face_bbox;
        let done = match surface.kind() {
            SurfaceKind::Cone(cone) => cone_tight_box_complete(
                k,
                lb,
                f,
                cone,
                &uv_domain,
                face_zone_tol_3d,
                &levels,
                &mut grown,
            )?,
            SurfaceKind::Sphere(sphere) => sphere_tight_box_complete(
                k,
                lb,
                f,
                sphere,
                &uv_domain,
                face_zone_tol_3d,
                &mut grown,
            )?,
            _ => false,
        };
        if done {
            face_bbox = grown;
            *out = face_bbox;
            return Ok(());
        }
    }

    // First check the approximate box.
    let srf_bbox = surface_bounding_box(k, lb.get(), f, surface, &uv_domain)?;
    if srf_bbox.is_contained_by(&face_bbox, 0.0) {
        return Ok(());
    }

    // WR-588 (#1799; tangency-labs/smlib@9d44c1b): the face's own extremes inside
    // its trim (`sm_FaceDirectedMax`), not the surface's global ones alone. The starting
    // values are the box of the vertices and edges, as the fork's.
    let (lo, hi) = (face_bbox.min(), face_bbox.max());
    let x_max = face_directed_max(
        k,
        lb,
        f,
        surface,
        &uv_domain,
        face_zone_tol_3d,
        Vec3::new(1.0, 0.0, 0.0),
        hi.x,
    )?;
    let x_min = -face_directed_max(
        k,
        lb,
        f,
        surface,
        &uv_domain,
        face_zone_tol_3d,
        Vec3::new(-1.0, 0.0, 0.0),
        -lo.x,
    )?;
    let y_max = face_directed_max(
        k,
        lb,
        f,
        surface,
        &uv_domain,
        face_zone_tol_3d,
        Vec3::new(0.0, 1.0, 0.0),
        hi.y,
    )?;
    let y_min = -face_directed_max(
        k,
        lb,
        f,
        surface,
        &uv_domain,
        face_zone_tol_3d,
        Vec3::new(0.0, -1.0, 0.0),
        -lo.y,
    )?;
    let z_max = face_directed_max(
        k,
        lb,
        f,
        surface,
        &uv_domain,
        face_zone_tol_3d,
        Vec3::new(0.0, 0.0, 1.0),
        hi.z,
    )?;
    let z_min = -face_directed_max(
        k,
        lb,
        f,
        surface,
        &uv_domain,
        face_zone_tol_3d,
        Vec3::new(0.0, 0.0, -1.0),
        -lo.z,
    )?;
    face_bbox.add_point(Point3::new(x_min, y_min, z_min));
    face_bbox.add_point(Point3::new(x_max, y_max, z_max));
    *out = face_bbox;
    Ok(())
}

/// Whether `e` holds no point: still the inside-out extent of [`Extent3d::new`] on some
/// axis (written so that a NaN bound counts as empty).
fn is_empty_box(e: &Extent3d) -> bool {
    let (lo, hi) = (e.min(), e.max());
    !(lo.x <= hi.x && lo.y <= hi.y && lo.z <= hi.z)
}

/// For a [`Cone`] (or cylinder) face whose edges all have tight boxes, every ruling is a
/// straight line segment `v -> O + R(v)(cos u X + sin u Y) + v Z` with `R(v)` affine in `v`,
/// so any linear height `S(u, v) . dir` attains its extrema on the face's boundary edges, on
/// the face's UV domain boundary (for faces whose complement reaches an untrimmed end circle
/// or seam), or at the cone's apex (#22664).
///
/// Checks only the finite set of analytic candidate points on the UV domain ends (and the
/// apex) that would enlarge `face_bbox`, classifying each against the face's trim. The
/// face's own axial levels are read from `levels`, a box of the face's vertices and edges
/// (the face's box so far, or with the edges' loose boxes in
/// [`cone_face_into_brep_box`]). Returns `Ok(true)` when `face_bbox` is complete, or
/// `Ok(false)` to fall back to [`face_directed_max`] when a required conversion or
/// classification fails.
#[allow(clippy::too_many_arguments)] // the face, its cone and domain, and the two boxes
fn cone_tight_box_complete(
    k: &Kernel,
    lb: &mut LazyBrep<'_>,
    f: FaceId,
    cone: &crate::surface::cone::Cone,
    uv_domain: &Extent2d,
    face_zone_tol_3d: f64,
    levels: &Extent3d,
    face_bbox: &mut Extent3d,
) -> Result<bool> {
    let step_a = match ignored(cone.convert_uv_from_nurbs_to_step(k, uv_domain.min()))? {
        Some(uv) if uv.x.is_finite() && uv.y.is_finite() => uv,
        _ => return Ok(false),
    };
    let step_b = match ignored(cone.convert_uv_from_nurbs_to_step(k, uv_domain.max()))? {
        Some(uv) if uv.x.is_finite() && uv.y.is_finite() => uv,
        _ => return Ok(false),
    };
    let v_lo = step_a.y.min(step_b.y);
    let v_hi = step_a.y.max(step_b.y);
    let (u_lo, u_hi) = if (step_b.x - step_a.x).abs() <= 1e-6 {
        let dom_u = cone.rev.anal_uv_domain.u_interval();
        (dom_u.min(), dom_u.max())
    } else {
        (step_a.x.min(step_b.x), step_a.x.max(step_b.x))
    };
    if !(u_lo.is_finite() && u_hi.is_finite() && v_lo.is_finite() && v_hi.is_finite()) {
        return Ok(false);
    }

    let classify_and_add = |lb: &mut LazyBrep<'_>,
                            step_uv: Point2,
                            pt: Point3,
                            face_bbox: &mut Extent3d|
     -> Result<bool> {
        if !(pt.x.is_finite() && pt.y.is_finite() && pt.z.is_finite()) {
            return Ok(false);
        }
        if face_bbox.contains_point(pt, EFF_ZERO_SQRT) {
            return Ok(true);
        }
        let Some(nurb_uv) = ignored(cone.convert_uv_from_step_to_nurbs(k, step_uv))? else {
            return Ok(false);
        };
        let mut pt_class = PointClassification::new(face_zone_tol_3d);
        let options = PointClassifyOptions {
            src_zone_tol_3d: face_zone_tol_3d,
            do_boundary_intersections: false,
            use_uv_classification: true,
            ..PointClassifyOptions::default()
        };
        let classified = ignored(match lb {
            LazyBrep::Prepared(b) => {
                point_classify_prepared(k, b, f, nurb_uv, &mut pt_class, options).map_err(|e| {
                    match e {
                        SolidError::Unported { .. } => SolidError::PreparationRequired {
                            operation: OP_TIGHT,
                        },
                        e => e,
                    }
                })
            }
            _ => point_classify(k, lb.get_mut()?, f, nurb_uv, &mut pt_class, options),
        })?
        .is_some();
        if !classified {
            return Ok(false);
        }
        // Inside the face only (`SM_PC_FACE`), matching `cell_directed_max`:
        // boundary extrema already come from the vertices and edges, and a
        // tolerance-only `Edge`/`Vertex` hit outside the trim must not enlarge the box.
        if pt_class.point_class() == PointClassType::Face {
            face_bbox.add_point(pt);
        }
        Ok(true)
    };

    // Candidate extrema on the two end circles (v = v_lo, v_hi): the U-domain endpoints plus
    // the stationary angles atan2(Y . dir, X . dir) and +180 deg for each coordinate axis.
    let rx = cone.rev.position.x_axis();
    let ry = cone.rev.position.y_axis();
    let axes = [Vec3::X, Vec3::Y, Vec3::Z];
    let mut angles = Vec::new();
    angles.push(u_lo);
    angles.push(u_hi);
    for dir in axes {
        let a = rx.dot(dir);
        let b = ry.dot(dir);
        if a * a + b * b > 0.0 {
            let base = det::atan2(b, a).to_degrees();
            for shift in [0.0, 180.0] {
                let mut deg = base + shift;
                // Normalize into [u_lo, u_lo + 360).
                deg = u_lo + (deg - u_lo).rem_euclid(360.0);
                if deg >= u_lo - 1e-9 && deg <= u_hi + 1e-9 {
                    angles.push(deg.max(u_lo).min(u_hi));
                }
            }
        }
    }

    // Candidate v-levels: the UV domain ends plus the face's own axial extent from
    // `levels` (covers seam-straddling loops whose UV closing segment lies at the
    // loop's v-bounds strictly inside [v_lo, v_hi]).
    let origin = cone.rev.position.origin();
    let z_axis = cone.rev.position.z_axis();
    let (bmin, bmax) = (levels.min(), levels.max());
    let mut v_box_lo = f64::INFINITY;
    let mut v_box_hi = f64::NEG_INFINITY;
    for &x in &[bmin.x, bmax.x] {
        for &y in &[bmin.y, bmax.y] {
            for &z in &[bmin.z, bmax.z] {
                let v = (Point3::new(x, y, z) - origin).dot(z_axis);
                v_box_lo = v_box_lo.min(v);
                v_box_hi = v_box_hi.max(v);
            }
        }
    }
    let mut v_levels = vec![v_lo, v_hi];
    if v_box_lo.is_finite() && v_box_hi.is_finite() {
        let clo = v_box_lo.max(v_lo).min(v_hi);
        let chi = v_box_hi.max(v_lo).min(v_hi);
        v_levels.push(clo);
        v_levels.push(chi);
        v_levels.push(0.5 * (clo + chi));
    }

    for v in v_levels {
        for &u in &angles {
            let step_uv = Point2::new(u, v);
            let Some(pt) = ignored(cone.evaluate_step_point(step_uv))? else {
                return Ok(false);
            };
            if !classify_and_add(lb, step_uv, pt, face_bbox)? {
                return Ok(false);
            }
        }
    }

    if !cone.is_cylinder() {
        let Some(apex) = ignored(cone.apex(k))? else {
            return Ok(false);
        };
        if !apex.is_cylinder {
            let v_apex =
                -cone.base_radius / det::tan(cone.semi_angle_deg * std::f64::consts::PI / 180.0);
            if !v_apex.is_finite() {
                return Ok(false);
            }
            if v_apex >= v_lo - face_zone_tol_3d && v_apex <= v_hi + face_zone_tol_3d {
                let u_mid = 0.5 * (u_lo + u_hi);
                if !classify_and_add(lb, Point2::new(u_mid, v_apex), apex.point, face_bbox)? {
                    return Ok(false);
                }
            }
        }
    }

    Ok(true)
}

/// For a [`crate::surface::sphere::Sphere`] face whose edges all have tight boxes, any linear height `S(u, v) . dir`
/// on the sphere `O + r n(u, v)` has unique interior critical points where the surface normal
/// aligns with `±dir` — i.e., the six cardinal points `O ± r e_i` for the coordinate axes —
/// so every extremum over the face lies either at one of those six cardinal points, on the
/// face's boundary edges (already held by `face_bbox`), or on the face's untrimmed UV domain
/// boundary (constant-latitude arcs, constant-longitude meridian arcs, and poles) (#24861).
///
/// Checks only that finite set of analytic candidates against `face_bbox`, classifying each
/// point outside it against the face's trim and adding it only when it lies inside the face
/// (`PointClassType::Face`). Returns `Ok(true)` when `face_bbox` is complete, or `Ok(false)`
/// to fall back to [`face_directed_max`] when a required conversion or classification fails.
fn sphere_tight_box_complete(
    k: &Kernel,
    lb: &mut LazyBrep<'_>,
    f: FaceId,
    sphere: &crate::surface::sphere::Sphere,
    uv_domain: &Extent2d,
    face_zone_tol_3d: f64,
    face_bbox: &mut Extent3d,
) -> Result<bool> {
    let step_a = match ignored(sphere.convert_uv_from_nurbs_to_step(k, uv_domain.min()))? {
        Some(uv) if uv.x.is_finite() && uv.y.is_finite() => uv,
        _ => return Ok(false),
    };
    let step_b = match ignored(sphere.convert_uv_from_nurbs_to_step(k, uv_domain.max()))? {
        Some(uv) if uv.x.is_finite() && uv.y.is_finite() => uv,
        _ => return Ok(false),
    };
    let v_lo = step_a.y.min(step_b.y);
    let v_hi = step_a.y.max(step_b.y);
    let sweep_len = if sphere.base.swap_uv {
        uv_domain.y_length()
    } else {
        uv_domain.x_length()
    };
    let (u_lo, u_hi) = if (step_b.x - step_a.x).abs() <= 1e-6 && sweep_len > EFF_ZERO_SQRT {
        let dom_u = sphere.base.anal_uv_domain.u_interval();
        (dom_u.min(), dom_u.max())
    } else {
        (step_a.x.min(step_b.x), step_a.x.max(step_b.x))
    };
    if !(u_lo.is_finite() && u_hi.is_finite() && v_lo.is_finite() && v_hi.is_finite()) {
        return Ok(false);
    }

    let rx = sphere.base.position.x_axis();
    let ry = sphere.base.position.y_axis();
    let rz = sphere.base.position.z_axis();
    let r = sphere.radius();
    if !(r.is_finite() && r > 0.0) {
        return Ok(false);
    }

    let classify_and_add = |lb: &mut LazyBrep<'_>,
                            step_uv: Point2,
                            pt: Point3,
                            face_bbox: &mut Extent3d|
     -> Result<bool> {
        if !(pt.x.is_finite() && pt.y.is_finite() && pt.z.is_finite()) {
            return Ok(false);
        }
        if face_bbox.contains_point(pt, EFF_ZERO) {
            return Ok(true);
        }
        let Some(nurb_uv) = ignored(sphere.convert_uv_from_step_to_nurbs(k, step_uv))? else {
            return Ok(false);
        };
        let mut pt_class = PointClassification::new(face_zone_tol_3d);
        let options = PointClassifyOptions {
            src_zone_tol_3d: face_zone_tol_3d,
            do_boundary_intersections: false,
            use_uv_classification: true,
            ..PointClassifyOptions::default()
        };
        let classified = ignored(match lb {
            LazyBrep::Prepared(b) => {
                point_classify_prepared(k, b, f, nurb_uv, &mut pt_class, options).map_err(|e| {
                    match e {
                        SolidError::Unported { .. } => SolidError::PreparationRequired {
                            operation: OP_TIGHT,
                        },
                        e => e,
                    }
                })
            }
            _ => point_classify(k, lb.get_mut()?, f, nurb_uv, &mut pt_class, options),
        })?
        .is_some();
        if !classified {
            return Ok(false);
        }
        if pt_class.point_class() == PointClassType::Face {
            face_bbox.add_point(pt);
        }
        Ok(true)
    };

    let wrap_u = |raw: f64| -> Option<f64> {
        let mut deg = u_lo + (raw - u_lo).rem_euclid(360.0);
        if deg >= u_lo + 360.0 - 1e-9 {
            deg -= 360.0;
        }
        (deg >= u_lo - 1e-9 && deg <= u_hi + 1e-9).then(|| deg.max(u_lo).min(u_hi))
    };

    // 1. Interior critical points: the six cardinal points O ± r e_i where the outward radial
    // unit vector aligns with ±x, ±y, ±z.
    let u_mid = 0.5 * (u_lo + u_hi);
    for dir in [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z] {
        let dx = rx.dot(dir);
        let dy = ry.dot(dir);
        let dz = rz.dot(dir);
        let v_deg = det::asin(dz.clamp(-1.0, 1.0)).to_degrees();
        if v_deg < v_lo - 1e-9 || v_deg > v_hi + 1e-9 {
            continue;
        }
        let Some(u_deg) = (if dx * dx + dy * dy > EFF_ZERO_SQ {
            wrap_u(det::atan2(dy, dx).to_degrees())
        } else {
            Some(u_mid)
        }) else {
            continue;
        };
        let step_uv = Point2::new(u_deg, v_deg.max(v_lo).min(v_hi));
        let Some(pt) = ignored(sphere.evaluate_step_point(step_uv))? else {
            return Ok(false);
        };
        if !classify_and_add(lb, step_uv, pt, face_bbox)? {
            return Ok(false);
        }
    }

    // 2. Untrimmed UV domain boundary candidates: constant-latitude arcs at v_lo, v_hi (when
    // not collapsed to a pole), constant-longitude meridian arcs at u_lo, u_hi (when open in
    // U), and the poles when inside [v_lo, v_hi].
    let axes = [Vec3::X, Vec3::Y, Vec3::Z];
    let mut lat_u = Vec::new();
    lat_u.push(u_lo);
    lat_u.push(u_hi);
    for dir in axes {
        let a = rx.dot(dir);
        let b = ry.dot(dir);
        if a * a + b * b > 0.0 {
            let base = det::atan2(b, a).to_degrees();
            for shift in [0.0, 180.0] {
                if let Some(deg) = wrap_u(base + shift) {
                    lat_u.push(deg);
                }
            }
        }
    }
    for v in [v_lo, v_hi] {
        if v.abs() >= 90.0 - 1e-9 {
            let step_uv = Point2::new(u_mid, v.max(v_lo).min(v_hi));
            let Some(pt) = ignored(sphere.evaluate_step_point(step_uv))? else {
                return Ok(false);
            };
            if !classify_and_add(lb, step_uv, pt, face_bbox)? {
                return Ok(false);
            }
        } else {
            for &u in &lat_u {
                let step_uv = Point2::new(u, v);
                let Some(pt) = ignored(sphere.evaluate_step_point(step_uv))? else {
                    return Ok(false);
                };
                if !classify_and_add(lb, step_uv, pt, face_bbox)? {
                    return Ok(false);
                }
            }
        }
    }

    if u_hi - u_lo < 360.0 - 1e-6 {
        for u in [u_lo, u_hi] {
            let u_rad = u * (PI / 180.0);
            let eu = det::cos(u_rad) * rx + det::sin(u_rad) * ry;
            let mut mer_v = Vec::new();
            mer_v.push(v_lo);
            mer_v.push(v_hi);
            for dir in axes {
                let a = eu.dot(dir);
                let b = rz.dot(dir);
                if a * a + b * b > 0.0 {
                    let base = det::atan2(b, a).to_degrees();
                    for shift in [0.0, 180.0] {
                        let deg = (base + shift + 180.0).rem_euclid(360.0) - 180.0;
                        if deg >= v_lo - 1e-9 && deg <= v_hi + 1e-9 {
                            mer_v.push(deg.max(v_lo).min(v_hi));
                        }
                    }
                }
            }
            for v in mer_v {
                let step_uv = Point2::new(u, v);
                let Some(pt) = ignored(sphere.evaluate_step_point(step_uv))? else {
                    return Ok(false);
                };
                if !classify_and_add(lb, step_uv, pt, face_bbox)? {
                    return Ok(false);
                }
            }
        }
    }

    Ok(true)
}

/// `SmSurfaceEval::Pos()`: the position, also when the evaluation failed (then what
/// the failed evaluation wrote).
fn eval_pos(eval: &mut SurfaceEval<'_>) -> Result<Point3> {
    match eval.pos() {
        Ok(p) => Ok(p),
        Err(e) if e.is_unported_or_cancelled() => Err(e),
        Err(_) => Ok(eval
            .values()
            .first()
            .and_then(|r| r.first())
            .copied()
            .unwrap_or(Vec3::UNDEF)),
    }
}

// ---- WR-588 (#1799): the trimmed face's own extremes (`sm_FaceDirectedMax`) -------------------

/// The most cells [`face_directed_max`] divides a face's domain into
/// (`sm_lFaceExtremeMaxCells`). A cell left undecided past it counts with its own greatest
/// value, so the box is never smaller than the face.
const FACE_EXTREME_MAX_CELLS: usize = 4096;

/// How deep [`face_directed_max`] divides a cell (`sm_lFaceExtremeMaxDepth`), each way. A
/// cell left undecided at this depth counts with its own greatest value.
const FACE_EXTREME_MAX_DEPTH: u32 = 16;

/// How near a cell's side a knot may lie and still divide it
/// (`sm_dFaceExtremeKnotSnap`): `CopySubPatch` snaps a requested side onto a knot within
/// this distance, so a part nearer than that is no cell of its own.
const FACE_EXTREME_KNOT_SNAP: f64 = 1.0e-08;

/// The knot strictly inside `[lo, hi]` (by more than [`FACE_EXTREME_KNOT_SNAP`]) nearest
/// its middle, the first such in `knots` on a tie (`sm_CellDivision`, WR-651,
/// tangency-labs/smlib@326de73); `None` when the cell lies within one knot span that way.
/// Divided at knots, a cell comes to lie within one knot span, as [`cell_monotone`] asks of
/// a rational patch; halved at middles alone, a cell over a knot off the dyadic points of
/// the domain (a screw surface's at every eighth of a turn) never does.
fn cell_division_knot(knots: &[f64], lo: f64, hi: f64) -> Option<f64> {
    let mid = 0.5 * (lo + hi);
    let mut at: Option<(f64, f64)> = None;
    for &knot in knots {
        if knot > lo + FACE_EXTREME_KNOT_SNAP
            && knot < hi - FACE_EXTREME_KNOT_SNAP
            && at.is_none_or(|(_, off)| (knot - mid).abs() < off)
        {
            at = Some((knot, (knot - mid).abs()));
        }
    }
    at.map(|(knot, _)| knot)
}

/// Where [`face_directed_max`] divides an undecided cell: each way at the knot inside it
/// nearest its middle ([`cell_division_knot`]). A way the cell lies within one knot span
/// is left whole while the other way still has a knot inside the cell, and both ways are
/// halved at their middles once neither has (not the fork's, which halves a way with no
/// knot inside at once: #14460). Until a cell lies within one span each way the
/// monotone test of a rational patch cannot decide it, so halving the way it already
/// lies within one span only multiplies the cells along a trim: a thread's screw wall,
/// a knot every eighth of a turn along u and one span across v, came to as many cells as
/// it has spans along u, each solved twice. Returns the u and v of the division, `None`
/// for a way left whole.
fn cell_division(knots_u: &[f64], knots_v: &[f64], cell: &Extent2d) -> (Option<f64>, Option<f64>) {
    let (u0, v0, u1, v1) = (cell.min().x, cell.min().y, cell.max().x, cell.max().y);
    match (
        cell_division_knot(knots_u, u0, u1),
        cell_division_knot(knots_v, v0, v1),
    ) {
        (None, None) => (Some(0.5 * (u0 + u1)), Some(0.5 * (v0 + v1))),
        at => at,
    }
}

/// Whether `x` is above zero, false for NaN (the negation of `x > 0`, without the lint).
fn is_positive(x: f64) -> bool {
    x > 0.0
}

/// The greatest `S . dir` over `cell` of the face's surface, and whether a point taking
/// it lies in the face (`sm_CellDirectedMax`).
struct CellDirectedMax {
    /// The greatest value (`-BIG_DOUBLE` without a solution).
    top: f64,
    /// Whether the point taking it is inside the face.
    in_face: bool,
    /// Whether the solver gave a solution.
    found: bool,
    /// The greatest value at a point inside the face (`-BIG_DOUBLE` without one): a value
    /// the face takes (#13753).
    face_top: f64,
    /// Whether every solution was classified, and outside the face (`SM_PC_UNKNOWN`):
    /// none on its boundary, none left unclassified (#13753).
    outside: bool,
}

/// `sm_CellDirectedMax`: `GlobalPointSolve(SM_SO_3D_SIGNED_DIRECTED_MAXIMIZE)` over `cell`
/// (the solver's solutions within its tolerance of the greatest, each classified; only
/// points inside the face, `SM_PC_FACE`, count, as the fork's tangency-labs/smlib@95bf434). Status handling as upstream's tight box: a failed solve gives no solutions and a
/// failed classification keeps the point as classified.
fn cell_directed_max(
    k: &Kernel,
    lb: &mut LazyBrep<'_>,
    f: FaceId,
    surface: &Surface,
    solve_on: &Surface,
    face_zone_tol_3d: f64,
    cell: &Extent2d,
    dir: Vec3,
) -> Result<CellDirectedMax> {
    // A blend's net is a seed, never its definition. Restrict only that seed to
    // the cell: repeatedly reading a whole closed blend's net also repeatedly
    // starts exact solves beside the trim instead of in the current cell (#18809).
    let seed = if matches!(solve_on.kind(), SurfaceKind::ProceduralBlend(_)) {
        cell_patch(k, solve_on, cell)?
    } else {
        None
    };
    let net = seed.as_ref().map_or_else(
        || {
            solve_on
                .number_control_points(k, SurfParamType::U)
                .saturating_mul(solve_on.number_control_points(k, SurfParamType::V))
        },
        |net| {
            net.number_control_points(SurfParamType::U)
                .saturating_mul(net.number_control_points(SurfParamType::V))
        },
    );
    k.work_counters
        .add_face_extreme_control_points(u64::try_from(net).unwrap_or(u64::MAX));
    let starts = || {
        if let Some(seed) = &seed {
            let solutions = SurfPtGlobalSolver::new(
                k,
                solve_on,
                cell,
                SolverOperation::Signed3dDirectedMaximize,
                dir,
                EFF_ZERO_SQRT,
                None,
                SolutionRequested::All,
            )?
            .with_seed_net(seed)
            .solve(
                k,
                Some(OperandObject::Surface(0, solve_on.stand_in_key_domain(k)?)),
            )?;
            Ok(solutions.as_slice().iter().map(|s| s.start).collect())
        } else {
            global_point_solve_starts(
                k,
                solve_on,
                cell,
                SolverOperation::Signed3dDirectedMaximize,
                dir,
                EFF_ZERO_SQRT,
                SolutionRequested::All,
            )
        }
    };
    let solutions = ignored(starts())?.unwrap_or_default();
    let mut out = CellDirectedMax {
        top: -crate::math::BIG_DOUBLE,
        in_face: false,
        found: !solutions.is_empty(),
        face_top: -crate::math::BIG_DOUBLE,
        outside: !solutions.is_empty(),
    };
    let mut in_face_top = -crate::math::BIG_DOUBLE;
    let mut pt_class = PointClassification::new(face_zone_tol_3d);
    for sol in &solutions {
        let uv = Point2::new(
            sol.parameters.first().copied().unwrap_or(0.0),
            sol.parameters.get(1).copied().unwrap_or(0.0),
        );
        let mut eval = SurfaceEval::with_uv(k, Some(surface), uv.x, uv.y);
        let pos = eval_pos(&mut eval)?;
        let value = pos.x * dir.x + pos.y * dir.y + pos.z * dir.z;
        out.top = out.top.max(value);
        let options = PointClassifyOptions {
            src_zone_tol_3d: face_zone_tol_3d,
            do_boundary_intersections: false,
            use_uv_classification: true,
            ..PointClassifyOptions::default()
        };
        let classified = ignored(match lb {
            // read only: a classification that would make a UV trim curve or build a
            // trim cache's tree asks for the B-rep to be prepared
            LazyBrep::Prepared(b) => point_classify_prepared(k, b, f, uv, &mut pt_class, options)
                .map_err(|e| match e {
                    SolidError::Unported { .. } => SolidError::PreparationRequired {
                        operation: OP_TIGHT,
                    },
                    e => e,
                }),
            _ => point_classify(k, lb.get_mut()?, f, uv, &mut pt_class, options),
        })?
        .is_some();
        out.outside =
            out.outside && classified && pt_class.point_class() == PointClassType::Unknown;
        // Inside the face only (`SM_PC_FACE`, tangency-labs/smlib@95bf434). A point on an
        // edge or a vertex lies within the face's zone tolerance of its boundary, inside or
        // out: where the surface runs on past the boundary it is up to that tolerance
        // outside the face (a box's rounded corner octant boxed to 1.0000243 where it ends
        // at 1). The boundary's own extremes come from the edges' tight boxes.
        if pt_class.point_class() == PointClassType::Face {
            in_face_top = in_face_top.max(value);
        }
    }
    // Every solution takes the greatest value to the solver's tolerance.
    out.in_face = out.found && in_face_top >= out.top - EFF_ZERO_SQRT;
    if out.in_face {
        out.top = out.top.max(in_face_top);
    }
    out.face_top = in_face_top;
    Ok(out)
}

/// `C(n, k)` as upstream's loop computes it (`k <= n`).
fn binomial(n: usize, k: usize) -> f64 {
    let mut c = 1.0;
    for t in 1..=k {
        c = c * (n - k + t) as f64 / t as f64;
    }
    c
}

/// The control net of a patch, as `sm_CellMonotone` reads it: `S . dir` of each control
/// point and its weight (`i` along u, `j` along v, at `i * nv + j`).
struct MonotoneNet<'a> {
    nu: usize,
    nv: usize,
    points: &'a [Point3],
    weights: &'a [f64],
    rational: bool,
    dir: Vec3,
}

impl MonotoneNet<'_> {
    fn value(&self, i: usize, j: usize) -> Option<f64> {
        self.points
            .get(i * self.nv + j)
            .map(|p| p.x * self.dir.x + p.y * self.dir.y + p.z * self.dir.z)
    }

    fn weight(&self, i: usize, j: usize) -> Option<f64> {
        if self.rational {
            self.weights.get(i * self.nv + j).copied()
        } else {
            Some(1.0)
        }
    }
}

/// Whether the control values of `net` rise (`sign` 1) or fall (`sign` -1) from each index
/// along the patch to the next, at every index across it (`sm_CellMonotone`'s `rises`):
/// along v when `along_v`, else along u. A rational net's coefficients are the Bezier of
/// the sign of the isocurve's difference, computed exactly from `B_i B_k`. `None` when a
/// control value is missing.
fn rises(net: &MonotoneNet<'_>, along_v: bool, sign: f64) -> Option<bool> {
    let (along, across) = if along_v {
        (net.nv, net.nu)
    } else {
        (net.nu, net.nv)
    };
    // The control value and weight at (index across, index along).
    let c = |a: usize, t: usize| {
        if along_v {
            net.value(a, t)
        } else {
            net.value(t, a)
        }
    };
    let w = |a: usize, t: usize| {
        if along_v {
            net.weight(a, t)
        } else {
            net.weight(t, a)
        }
    };
    for t in 0..along.saturating_sub(1) {
        if !net.rational {
            for a in 0..across {
                let d = sign * (c(a, t + 1)? - c(a, t)?);
                if !is_positive(d) {
                    return Some(false);
                }
            }
            continue;
        }
        let p = across.saturating_sub(1);
        for m in 0..=2 * p {
            let mut coefficient = 0.0;
            for i in m.saturating_sub(p)..=m.min(p) {
                let k = m - i;
                coefficient += binomial(p, i)
                    * binomial(p, k)
                    * w(i, t + 1)?
                    * w(k, t)?
                    * (c(i, t + 1)? - c(k, t)?);
            }
            if !is_positive(sign * coefficient) {
                return Some(false);
            }
        }
    }
    Some(true)
}

/// Whether `S . dir` is monotone along u, or along v, over all of `cell` of the surface's
/// B-spline base, so that no point inside the cell is a local extreme of it
/// (`sm_CellMonotone`), from the exact subpatch over the cell. The base is what
/// `SmBSplineSurface` `IsKindOf` names: the B-spline itself, or the B-spline part of a plane,
/// surface of revolution or extrusion, cone, sphere or torus (as [`surface_is_planar`]
/// picks it). A polynomial patch: its control values rise row to row entry by entry, and
/// a B-spline whose control values rise rises. A rational patch of one Bezier span (several
/// spans are not decided here): the isocurve's control values rise, the sign of their
/// differences being a Bezier in the other parameter. `false` when it cannot be told (a
/// surface kind with no B-spline base, a subpatch short of the cell, a weight not positive).
fn cell_monotone(k: &Kernel, surface: &Surface, cell: &Extent2d, dir: Vec3) -> Result<bool> {
    match cell_patch(k, surface, cell)? {
        Some(patch) => Ok(patch_monotone(&patch, dir)),
        None => Ok(false),
    }
}

/// The exact subpatch of the surface's B-spline base over `cell` (`CopySubPatch`), as
/// [`cell_monotone`] reads it: `None` for a surface kind with no B-spline base, or a
/// subpatch short of the cell (`CopySubPatch` snaps to knots).
fn cell_patch(k: &Kernel, surface: &Surface, cell: &Extent2d) -> Result<Option<BSplineSurface>> {
    let Some(base) = patch_base(k, surface)? else {
        return Ok(None);
    };
    // A B-spline surface's evaluation (`Evaluate`) clamps a parameter past its natural
    // domain onto it, unless the surface is in power-basis form or evaluates out of bounds
    // (`b_spline_surface_n_lib`'s `evaluate_impl`). When it clamps, the surface has no point
    // past its domain: the face's points in `cell` are the surface's over `cell`
    // intersected with that domain. That rectangle is what CopySubPatch extracts (it
    // takes the same intersection), so it is the cell the patch must cover. It is exact
    // (min/max, no tolerance). A face's domain can overhang its surface's: WR-660's swept
    // cap has a face domain from u -2.6100000000000123 on a surface whose domain starts at
    // -2.610000000000012, and comparing the patch with the raw cell refused every cell on
    // that side. Any other surface (an extrapolating B-spline, or a kind evaluated other
    // than through its base) keeps the raw cell, which a patch short of it does not decide.
    // A cell disjoint from the domain has no subpatch (as before: CopySubPatch fails).
    let clamps = matches!(surface.kind(), SurfaceKind::BSpline(_))
        && base.form() != BSplineSurfaceForm::Polynomial
        && !base.is_out_of_bounds_enabled();
    let cell = if clamps {
        let Ok(inside) = base.natural_uv_domain().intersect(cell) else {
            return Ok(None);
        };
        inside
    } else {
        *cell
    };
    let cell = &cell;
    // CopySubPatch snaps to knots: a patch short of the cell says nothing about the rest.
    let Ok(patch) = base.copy_sub_patch(cell) else {
        return Ok(None);
    };
    let patch_domain = patch.natural_uv_domain();
    if patch_domain.min().x > cell.min().x
        || patch_domain.min().y > cell.min().y
        || patch_domain.max().x < cell.max().x
        || patch_domain.max().y < cell.max().y
    {
        return Ok(None);
    }
    Ok(Some(patch))
}

/// The B-spline base whose subpatches [`cell_patch`] takes (what `SmBSplineSurface`
/// `IsKindOf` names), `None` for a surface kind with none.
fn patch_base<'s>(k: &Kernel, surface: &'s Surface) -> Result<Option<&'s BSplineSurface>> {
    Ok(Some(match surface.kind_with_nurb(k)? {
        SurfaceKind::BSpline(bs) => bs,
        SurfaceKind::Plane(p) => p.base(),
        SurfaceKind::SurfOfRevolution(r) => r.base(),
        SurfaceKind::SurfOfExtrusion(r) => r.base(),
        SurfaceKind::Cone(c) => c.rev().base(),
        SurfaceKind::Sphere(s) => s.base().base(),
        SurfaceKind::Torus(s) => s.base().base(),
        // (IsKindOf(SmBSplineSurface_TYPE): the fork's SmProceduralBlend, its net's patch)
        SurfaceKind::ProceduralBlend(pb) => pb.net(),
        // (the fork's SmBallPatch is an SmBSplineSurface too: its net)
        SurfaceKind::BallPatch(pb) => pb.net(),
        _ => return Ok(None),
    }))
}

/// How far, along a unit direction, a control point of a subpatch [`cell_patch`] takes
/// of `base` may lie from the exact subpatch's, so that [`patch_hull_max`] plus it bounds
/// the base surface over the cell although the subpatch was computed in floating point.
/// `M` is the largest coordinate of the base's Euclidean control points, `W` and `w` its
/// largest and smallest weights, `u` the unit roundoff, in Higham's standard model.
/// - Each point of the subpatch comes from at most `n = 2 (p + q)` knot insertions (`p` at
///   each end of the cell along u, `q` along v: `N_SrfExtractPatch`). Each insertion is
///   `alf P1 + (1 - alf) P0` of homogeneous points no larger than `W M` (a convex
///   combination does not grow them), with `alf = (t - a) / (b - a)`: `alf` carries
///   `gamma(3)` (two differences, one division), `1 - alf` that plus one rounding, and the
///   two products and the sum two more, so one insertion adds at most
///   `(3 alf + 3 alf + (1 - alf) + 2) u W M <= 9 u W M`; `n` of them `gamma(9n) W M`. The
///   weight likewise, at most `W` and at least `w`.
/// - Dividing back to the Euclidean point:
///   `|ΔP| <= (gamma(9n) W M + M gamma(9n) W) / (w (1 - gamma(9n))) + u M`.
/// - The dot product with a unit `dir` (3 products, 2 sums) adds `gamma(5) M`; for the unit
///   axis directions the tight box passes it is exact.
///
/// `3 gamma(9n + 5) M W / w` holds all three. `None` when it is not finite (no net, a weight
/// not positive, a NaN, an overflow).
fn sub_patch_rounding(base: &BSplineSurface) -> Option<f64> {
    let net = base.control_point_net().ok()?;
    let mut largest = 0.0_f64;
    for p in &net.points {
        for c in [p.x, p.y, p.z] {
            if c.is_nan() {
                return None;
            }
            largest = largest.max(c.abs());
        }
    }
    let ratio = if net.weights.is_empty() {
        1.0
    } else {
        let (mut least, mut most) = (f64::INFINITY, 0.0_f64);
        for &w in &net.weights {
            if !is_positive(w) {
                return None;
            }
            least = least.min(w);
            most = most.max(w);
        }
        most / least
    };
    let insertions = 2 * (base.degree(SurfParamType::U) + base.degree(SurfParamType::V));
    let rounding = 3.0 * gamma(insertions.saturating_mul(9).saturating_add(5)) * largest * ratio;
    rounding.is_finite().then_some(rounding)
}

/// [`cell_monotone`] of the subpatch over the cell ([`cell_patch`]).
fn patch_monotone(patch: &BSplineSurface, dir: Vec3) -> bool {
    let Ok(control) = patch.control_point_net() else {
        return false;
    };
    let (nu, nv) = (control.u_count, control.v_count);
    if nu < 2 || nv < 2 || control.points.len() != nu * nv {
        return false;
    }
    let mut rational = false;
    if !control.weights.is_empty() {
        if control.weights.len() != control.points.len() {
            return false;
        }
        let Some(&w0) = control.weights.first() else {
            return false;
        };
        for &w in &control.weights {
            if w.is_nan() || w <= 0.0 {
                return false;
            }
            rational = rational || w != w0;
        }
    }
    if rational
        && (nu != patch.degree(SurfParamType::U) + 1 || nv != patch.degree(SurfParamType::V) + 1)
    {
        return false;
    }
    let net = MonotoneNet {
        nu,
        nv,
        points: &control.points,
        weights: &control.weights,
        rational,
        dir,
    };
    [(true, 1.0), (true, -1.0), (false, 1.0), (false, -1.0)]
        .into_iter()
        .any(|(along_v, sign)| rises(&net, along_v, sign).unwrap_or(false))
}

/// The greatest `P . dir` of the control points of `patch`, which bounds `S . dir` over
/// all of it (each point of a B-spline with positive weights is a convex combination of
/// its control points); `None` when it cannot be told (no net, a weight not positive).
fn patch_hull_max(patch: &BSplineSurface, dir: Vec3) -> Option<f64> {
    let control = patch.control_point_net().ok()?;
    if !control.weights.is_empty()
        && (control.weights.len() != control.points.len()
            || control.weights.iter().any(|w| !is_positive(*w)))
    {
        return None;
    }
    let mut hull: Option<f64> = None;
    for p in &control.points {
        let value = p.x * dir.x + p.y * dir.y + p.z * dir.z;
        if value.is_nan() {
            return None;
        }
        hull = Some(hull.map_or(value, |h| h.max(value)));
    }
    hull
}

/// Whether the control values `P . dir` of `patch` are level along v (`along_v`) or along
/// u, to [`EFF_ZERO_SQRT`], at every index across (#13753): then `S . dir` is level that
/// way too (with positive weights each isocurve's value is a convex combination of level
/// values), and halving the patch that way leaves each half's hull where it was. `false`
/// when it cannot be told (no net, a NaN).
fn patch_level_along(patch: &BSplineSurface, dir: Vec3, along_v: bool) -> bool {
    let Ok(control) = patch.control_point_net() else {
        return false;
    };
    let (nu, nv) = (control.u_count, control.v_count);
    if nu == 0 || nv == 0 || control.points.len() != nu * nv {
        return false;
    }
    let value = |p: &Point3| p.x * dir.x + p.y * dir.y + p.z * dir.z;
    let (across, along) = if along_v { (nu, nv) } else { (nv, nu) };
    (0..across).all(|a| {
        let mut values = (0..along).filter_map(|t| {
            let (i, j) = if along_v { (a, t) } else { (t, a) };
            control.points.get(i * nv + j).map(value)
        });
        let Some(first) = values.next() else {
            return false;
        };
        let (mut lo, mut hi) = (first, first);
        for v in values {
            if v.is_nan() {
                return false;
            }
            lo = lo.min(v);
            hi = hi.max(v);
        }
        hi - lo <= EFF_ZERO_SQRT
    })
}

/// The face's B-spline surface over `cell` alone: its exact subpatch there
/// ([`cell_patch`]), owned by the same face with the same zone tolerance, so a solve over
/// the cell starts from the cell's own control net (the control-net guesses of the
/// global solve read every control point of the surface it is given, the whole net for
/// a cell of a few spans) and takes the same tolerances.
fn cell_sub_surface(surface: &Surface, patch: BSplineSurface) -> Surface {
    let mut sub = Surface::from(patch);
    sub.set_owner(surface.owner());
    sub.set_owner_zone_tol_3d(surface.owner_zone_tol_3d());
    sub
}

/// A box holding the plane's points over `domain`, both as [`Plane::evaluate_point`]
/// computes them and as they are exactly: `O + u su X + v sv Y` at the parameter clamped to
/// the analytic domain (unless out-of-bounds evaluation is on). The clamp is monotone in
/// each parameter, so the clamped domain is the rectangle of the clamped corners, and the
/// plane is affine, so its exact extremes lie at those four corners. Per coordinate `c`,
/// with `m = |O_c| + U |su| |X_c| + V |sv| |Y_c|` (`U`, `V` the largest clamped
/// `|u|`, `|v|`), the evaluation (two products and two sums per coordinate) is within
/// `gamma(4) m` of the exact point (Higham's standard model), so every computed corner is
/// within `E = gamma(6) m` (which also absorbs the rounding of `m` itself) of the exact
/// one, and every computed point within `E` of an exact point: the corners' values widened
/// by `2E` hold both, and a third `E` holds the rounding of the widening sums. `None` when
/// a bound is not finite.
fn plane_evaluation_box(plane: &Plane, domain: &Extent2d) -> Option<Extent3d> {
    let analytic = plane.step_uv_domain();
    let clamp = |uv: Point2| {
        if !plane.is_out_of_bounds_enabled() && !analytic.contains_point(uv, 0.0) {
            analytic.clamp_point(uv)
        } else {
            uv
        }
    };
    let (lo, hi) = (clamp(domain.min()), clamp(domain.max()));
    let corners = [lo, Point2::new(hi.x, lo.y), Point2::new(lo.x, hi.y), hi];
    let position = plane.position();
    let (o, x, y) = (position.origin(), position.x_axis(), position.y_axis());
    let scale = plane.uv_scale();
    let su = lo.x.abs().max(hi.x.abs()) * scale.x.abs();
    let sv = lo.y.abs().max(hi.y.abs()) * scale.y.abs();
    let widen =
        |oc: f64, xc: f64, yc: f64| 3.0 * gamma(6) * (oc.abs() + su * xc.abs() + sv * yc.abs());
    let reach = Vec3::new(
        widen(o.x, x.x, y.x),
        widen(o.y, x.y, y.y),
        widen(o.z, x.z, y.z),
    );
    let mut min = plane.evaluate_point(lo);
    let mut max = min;
    for uv in corners {
        let p = plane.evaluate_point(uv);
        min = Point3::new(min.x.min(p.x), min.y.min(p.y), min.z.min(p.z));
        max = Point3::new(max.x.max(p.x), max.y.max(p.y), max.z.max(p.z));
    }
    let (min, max) = (min - reach, max + reach);
    let finite = [min.x, min.y, min.z, max.x, max.y, max.z]
        .iter()
        .all(|c| c.is_finite());
    finite.then(|| Extent3d::from_points(min, max))
}

/// The greatest `S . dir` the surface's loose box over `cell` allows.
fn loose_top(
    k: &Kernel,
    lb: &LazyBrep<'_>,
    f: FaceId,
    surface: &Surface,
    cell: &Extent2d,
    dir: Vec3,
) -> Result<f64> {
    let loose = surface_bounding_box(k, lb.get(), f, surface, cell)?;
    let (lo, hi) = (loose.min(), loose.max());
    Ok((lo.x * dir.x).max(hi.x * dir.x)
        + (lo.y * dir.y).max(hi.y * dir.y)
        + (lo.z * dir.z).max(hi.z * dir.z))
}

/// A bound on `S . dir` over a cell [`face_directed_max`] leaves at its limits (#13753; any
/// cell there, #21660):
/// its subpatch's control-point hull (`hull`, from [`patch_hull_max`]) raised by the
/// subpatch's rounding ([`sub_patch_rounding`]) and, for a procedural blend, by its net's
/// certified distance from its definition; without a subpatch, or when that rounding
/// has no finite bound (a weight not positive, a NaN or an overflow anywhere in the base's
/// net), the surface's loose box over the cell ([`loose_top`]), the bound the search
/// already takes for an unsolved cell without a subpatch.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] when the loose box is not finite either, or the base's net
/// holds a NaN or an infinite point or weight: then no bound on the cell exists to name,
/// and a box that may not hold the face is refused rather than returned. The net test is
/// of the whole net, so it refuses even when the bad point has no support on the face's
/// domain (a multi-span patch with the face on another span): such a net is invalid
/// anyway. Those of [`loose_top`].
fn unsolved_cell_top(
    k: &Kernel,
    lb: &LazyBrep<'_>,
    f: FaceId,
    surface: &Surface,
    cell: &Extent2d,
    hull: Option<f64>,
    dir: Vec3,
) -> Result<f64> {
    // A procedural blend's base is its net, which lies within the definition's certified
    // bound of the surface (`|B - S| <= bound`); its evaluation answers from the
    // definition where the net does not, so the net's hull bounds S raised by that bound.
    let net_gap = match surface.kind() {
        SurfaceKind::ProceduralBlend(pb) => pb.def.bound,
        _ => 0.0,
    };
    let rounded = match hull {
        Some(hull) => patch_base(k, surface)?
            .and_then(sub_patch_rounding)
            .map(|rounding| hull + rounding + net_gap)
            .filter(|top| top.is_finite()),
        None => None,
    };
    if let Some(top) = rounded {
        return Ok(top);
    }
    // A NaN in the base's net is no point anywhere: the surface is NaN wherever its basis
    // function is not zero, which the loose box's min and max pass over, so a finite
    // loose box would be a box of the other control points, not of the surface.
    // An infinite weight is no point either (`w x / w` is NaN or zero), and an infinite
    // point has no finite bound.
    let bad_net = patch_base(k, surface)?
        .and_then(|base| base.control_point_net().ok())
        .is_some_and(|net| {
            net.points
                .iter()
                .any(|p| !(p.x.is_finite() && p.y.is_finite() && p.z.is_finite()))
                || net.weights.iter().any(|w| !w.is_finite())
        });
    let loose = loose_top(k, lb, f, surface, cell, dir)?;
    if loose.is_finite() && !bad_net {
        Ok(loose)
    } else {
        Err(SolidError::invalid_input(
            OP_TIGHT,
            "a face cell the tight box cannot solve (one left at the search's limits, or a face without edge boxes) has no finite bound",
        ))
    }
}

/// The box `[u0, u1, v0, v1]` of the trim curves' boxes (`trims`, from
/// [`crate::query::contact::trim_boxes`]) within `uv_domain`: on a surface open both ways the
/// face is the region its loops enclose, which lies within their box. `uv_domain` when there
/// is no trim box, one not finite, or no overlap with the domain.
fn trims_domain(trims: &[[f64; 4]], uv_domain: &Extent2d) -> Extent2d {
    if !trims.iter().flatten().all(|x| x.is_finite()) {
        return *uv_domain;
    }
    let Some((first, rest)) = trims.split_first() else {
        return *uv_domain;
    };
    let b = rest.iter().fold(*first, |b, t| {
        [
            b[0].min(t[0]),
            b[1].max(t[1]),
            b[2].min(t[2]),
            b[3].max(t[3]),
        ]
    });
    uv_domain
        .intersect(&Extent2d::from_bounds(b[0], b[2], b[1], b[3]))
        .unwrap_or(*uv_domain)
}

/// Whether `cell` lies wholly outside the face: no trim curve's box (`trims`) meets it, so no
/// trim curve crosses it and the face holds all of the cell or none of it, and its middle
/// classifies outside the face (as [`crate::query::contact`] proves a piece off its face).
/// A classification that fails decides nothing.
fn cell_outside_face(
    k: &Kernel,
    lb: &mut LazyBrep<'_>,
    f: FaceId,
    trims: &[[f64; 4]],
    cell: &Extent2d,
    face_zone_tol_3d: f64,
) -> Result<bool> {
    let (u0, v0, u1, v1) = (cell.min().x, cell.min().y, cell.max().x, cell.max().y);
    // (written to prove clearance: a NaN meets the cell, and no trim box proves nothing)
    let clear = |t: &[f64; 4]| t[1] < u0 || t[0] > u1 || t[3] < v0 || t[2] > v1;
    let finite = trims.iter().flatten().all(|x| x.is_finite());
    if trims.is_empty() || !finite || !trims.iter().all(clear) {
        return Ok(false);
    }
    let middle = Point2::new(0.5 * (u0 + u1), 0.5 * (v0 + v1));
    let mut pt_class = PointClassification::new(face_zone_tol_3d);
    let options = PointClassifyOptions {
        src_zone_tol_3d: face_zone_tol_3d,
        do_boundary_intersections: false,
        use_uv_classification: true,
        ..PointClassifyOptions::default()
    };
    let classified = ignored(match lb {
        LazyBrep::Prepared(b) => point_classify_prepared(k, b, f, middle, &mut pt_class, options)
            .map_err(|e| match e {
                SolidError::Unported { .. } => SolidError::PreparationRequired {
                    operation: OP_TIGHT,
                },
                e => e,
            }),
        _ => point_classify(k, lb.get_mut()?, f, middle, &mut pt_class, options),
    })?
    .is_some();
    Ok(classified && pt_class.point_class() == PointClassType::Unknown)
}

/// What the enclosure of a surface's definition ([`NetSurface::partials`]) proves of
/// `S . dir` over a cell.
#[derive(Debug, Clone, Copy)]
struct NetCell {
    /// No point of the cell exceeds it.
    top: f64,
    /// `S . dir` is monotone over the cell along u or along v: its partial that way keeps
    /// one sign.
    monotone: bool,
}

/// [`NetCell`] of `cell` from `net`, the enclosure of a surface without a subpatch (an
/// offset's: its base's net, its point and first partials enclosed over the cell); `None`
/// where the enclosure refuses the cell (a pole of the base, a box past its net) or its bound
/// is not finite.
fn net_cell(net: &NetSurface, cell: &Extent2d, dir: Vec3) -> Result<Option<NetCell>> {
    let w = V3 {
        x: Ivl::new(cell.min().x, cell.max().x),
        y: Ivl::new(cell.min().y, cell.max().y),
        z: Ivl::from(0.0),
    };
    let (partials, slack) = match net.partials(&[w], 1, 0) {
        Ok(p) => p,
        Err(e) if e.is_unported_or_cancelled() => return Err(e),
        Err(_) => return Ok(None),
    };
    let along =
        |q: V3<Ivl>| Ivl::from(dir.x) * q.x + Ivl::from(dir.y) * q.y + Ivl::from(dir.z) * q.z;
    // (the slack bounds how far the continued net, past its end by rounding, is from the
    // surface: a bound on the point, none on the partials)
    let top = round_up(along(partials.at(0, 0)).hi + slack);
    let one_sign = |i: Ivl| i.lo > 0.0 || i.hi < 0.0;
    let monotone =
        slack == 0.0 && (one_sign(along(partials.at(1, 0))) || one_sign(along(partials.at(0, 1))));
    Ok(top.is_finite().then_some(NetCell { top, monotone }))
}

/// The greatest `S . dir` over the trimmed region of the face's surface, raised to `best`,
/// which comes in as the greatest over the face's vertices and edges (`sm_FaceDirectedMax`,
/// WR-588). One solve over the whole domain gives the surface's greatest point there, which
/// may lie outside the trim while the face's own greatest lies inside it, so the domain is
/// divided into cells, each decided by:
/// 1. its greatest value is no more than `best`: nothing in it is higher;
/// 2. a point taking its greatest value lies in the face: that value is the face's there;
/// 3. its least value exceeds `best`: the cell lies in one region above `best`, which no
///    point of the face's boundary reaches, so the region is wholly outside the face (the
///    point of 2 says outside);
/// 4. `S . dir` is monotone over it ([`cell_monotone`]): the face's highest point in it is
///    on the face's boundary or on the cell's own sides, which `best` and the neighbouring
///    cells hold;
///
/// otherwise the cell is divided ([`cell_division`]: at the knots inside it, a way within
/// one span left whole while the other has a knot inside, else at its middles; WR-651).
/// A cell left at [`FACE_EXTREME_MAX_DEPTH`] or past [`FACE_EXTREME_MAX_CELLS`] counts
/// with its own bound (its enclosure's, else [`unsolved_cell_top`]). The cells are an explicit stack (no recursion), taken last
/// first, as the fork's.
///
/// Not the fork's (#13753): a solve's greatest is a value the surface takes, a lower
/// bound on the cell's greatest, so the fork's 1.–3. on it can set aside a cell with a
/// higher point the solve missed. A cell of a B-spline face, open both ways or closed in one
/// (#23004), (its subpatch, [`cell_patch`]) is decided on its control points instead: 1. on their greatest; 2. a
/// solve's value at a point in the face only raises `best`; 3. on their least, less the
/// subpatch's rounding, above `best` and the zone tolerance, with every solution
/// classified outside; at the limits it counts with its own bound; and a way along which
/// its control values are level is not halved. A procedural blend's cell is also skipped
/// before solving when its net hull, extraction rounding and certificate bound it below
/// `best` (#18809). Retained blend cells and other faces keep the fork's rules.
///
/// Not the fork's (#21660): on a surface open both ways the cells start from the box of
/// the face's trims ([`trims_domain`]), and a cell those trims do not meet whose middle is
/// outside the face is set aside ([`cell_outside_face`]). A surface without a subpatch (an
/// offset) is bounded over a cell by the enclosure of its definition ([`net_cell`]): 1. on
/// that bound before solving, 4. on its first partials, a cell without a solution divided
/// as a subpatch's, and the bound counted at the limits. Its solved cells keep the fork's
/// rules: the enclosure is first order in the cell's size (over the whole trim box of a
/// quarter cylinder of radius 1.5 it allows x up to 2.84), so cells decided on it alone
/// would be divided to the limits around every greatest value inside the face.
fn face_directed_max(
    k: &Kernel,
    lb: &mut LazyBrep<'_>,
    f: FaceId,
    surface: &Surface,
    uv_domain: &Extent2d,
    face_zone_tol_3d: f64,
    dir: Vec3,
    best: f64,
) -> Result<f64> {
    face_directed_max_with(
        k,
        lb,
        f,
        surface,
        uv_domain,
        face_zone_tol_3d,
        dir,
        best,
        SearchLimits {
            max_depth: FACE_EXTREME_MAX_DEPTH,
            max_cells: FACE_EXTREME_MAX_CELLS,
        },
        &mut |lb, solve_on, cell, dir| {
            cell_directed_max(k, lb, f, surface, solve_on, face_zone_tol_3d, cell, dir)
        },
    )
}

/// How far [`face_directed_max_with`] divides: [`FACE_EXTREME_MAX_DEPTH`] and
/// [`FACE_EXTREME_MAX_CELLS`] in [`face_directed_max`].
#[derive(Debug, Clone, Copy)]
struct SearchLimits {
    max_depth: u32,
    max_cells: usize,
}

/// Solves a cell for [`face_directed_max_with`]: the surface to solve on (the cell's
/// subpatch, or the face's surface), the cell and the direction; [`cell_directed_max`] in
/// [`face_directed_max`].
type CellSolve<'a, 'b> =
    dyn FnMut(&mut LazyBrep<'b>, &Surface, &Extent2d, Vec3) -> Result<CellDirectedMax> + 'a;

/// [`face_directed_max`] within `limits`, each cell solved by `solve`; `zone_tol` is the
/// face's zone tolerance, how far its trim may lie from its edges.
#[allow(clippy::too_many_arguments)]
fn face_directed_max_with<'b>(
    k: &Kernel,
    lb: &mut LazyBrep<'b>,
    f: FaceId,
    surface: &Surface,
    uv_domain: &Extent2d,
    zone_tol: f64,
    dir: Vec3,
    mut best: f64,
    limits: SearchLimits,
    solve: &mut CellSolve<'_, 'b>,
) -> Result<f64> {
    // (`IsKindOf(SmBSplineSurface_TYPE)`: `GetKnots` through `GetOrCreateGwNurbPointer`.)
    // The knots of the base whose subpatches decide the cells ([`patch_base`]: a
    // procedural blend's or a ball patch's net too, as the fork's are kinds of
    // SmBSplineSurface), not only of the surfaces with a B-spline box
    // ([`has_b_spline_box`]): a rational subpatch is read monotone only within one span
    // ([`patch_monotone`]), and a cell over a knot of the net halved at its middles alone
    // never comes to lie within one span (WR-651). Along a trim the surface runs past,
    // a blend's cells on its net's knot lines then stayed undecided to the depth and cell
    // limits, an exact solve each, and counted with the solver's greatest outside the
    // face (`a_round_trimmed_by_a_plane_it_runs_past_is_boxed_to_the_plane`).
    let (knots_u, knots_v) = if patch_base(k, surface)?.is_some() {
        (
            surface.knots_with_nurb(k, SurfParamType::U, None)?.0,
            surface.knots_with_nurb(k, SurfParamType::V, None)?.0,
        )
    } else {
        (Vec::new(), Vec::new())
    };
    // A B-spline face is decided cell by cell on its exact subpatch over the cell
    // ([`cell_patch`]); any other face on its own surface. A face closed in a way has
    // subpatches over its cells as well: a closed loop's net is one over its period, and a
    // cell within it is one patch. Decided on a solve instead, such a cell had only the
    // solve's value to bound it, and a ridge inside the face took no value of the solve's:
    // the loft's side face bulges to 40.1244 at the end of its sections' major axis, 2.1 mm
    // past its greatest edge, and the whole-domain solve found 38 there (#23004).
    let by_patch = matches!(surface.kind(), SurfaceKind::BSpline(_));
    // #21660: on a surface open both ways over its natural domain (no loop of it can be
    // stored a period away, [`holds_point_beside_hole`]), the face lies within its trims'
    // boxes. The search starts from their box ([`trims_domain`]), not from the surface's
    // whole domain, whose points past the trim are not the face's, and a cell they do not
    // meet whose middle is outside is set aside ([`cell_outside_face`]). A face with a trim
    // curve or a box missing, or a box not finite, keeps the whole domain.
    let natural = surface.natural_uv_domain_with_nurb(k)?;
    let open = !surface
        .is_closed(k, &natural, SurfParamType::U, None, false)?
        .0
        && !surface
            .is_closed(k, &natural, SurfParamType::V, None, false)?
            .0;
    let trims = if open {
        ignored(crate::query::contact::trim_boxes(k, lb.get(), f))?
            .flatten()
            .filter(|t| !t.is_empty() && t.iter().flatten().all(|x| x.is_finite()))
    } else {
        None
    };
    // A surface without a subpatch (an offset) is bounded over a cell by the enclosure of its
    // definition ([`net_cell`]), as a B-spline's subpatch bounds it by its control points.
    let net = if patch_base(k, surface)?.is_none() {
        let probe = Point2::new(
            0.5 * (uv_domain.min().x + uv_domain.max().x),
            0.5 * (uv_domain.min().y + uv_domain.max().y),
        );
        ignored(NetSurface::of_exact(k, surface, &[probe]))?.flatten()
    } else {
        None
    };
    // How far a subpatch's control points may lie from their exact values (3. below).
    let rounding = if by_patch {
        patch_base(k, surface)?.and_then(sub_patch_rounding)
    } else {
        None
    };
    let blend_margin = match surface.kind() {
        SurfaceKind::ProceduralBlend(pb) if pb.bound().is_finite() && pb.bound() >= 0.0 => {
            sub_patch_rounding(pb.net())
                .map(|rounding| round_up(rounding + pb.bound()))
                .filter(|margin| margin.is_finite())
        }
        _ => None,
    };
    let start = trims
        .as_deref()
        .map_or(*uv_domain, |t| trims_domain(t, uv_domain));
    let mut cells: Vec<(Extent2d, u32)> = vec![(start, 0)];
    let mut divided = 0usize;
    while let Some((cell, depth)) = cells.pop() {
        k.check_cancelled(OP_TIGHT)?;
        // For a unit-axis direction, S . dir <= hull(B) + extraction rounding +
        // |S - B|. Both sums are rounded upward. The certificate and the covering
        // subpatch prove this even for a closed blend; no solve or classification
        // is needed when the entire cell cannot enlarge the box (#18809).
        if let Some(margin) = blend_margin {
            let hull = cell_patch(k, surface, &cell)?.and_then(|patch| patch_hull_max(&patch, dir));
            if hull.is_some_and(|hull| round_up(hull + margin) <= best) {
                continue;
            }
        }
        // The cell's subpatch and the greatest `P . dir` of its control points, which no
        // point of the cell exceeds (each is a convex combination of them).
        let patch = if by_patch {
            cell_patch(k, surface, &cell)?
                .and_then(|patch| patch_hull_max(&patch, dir).map(|hull| (patch, hull)))
        } else {
            None
        };
        // 1., from the control points: nothing in the cell is higher than `best`.
        if patch
            .as_ref()
            .is_some_and(|(_, hull)| *hull <= best + EFF_ZERO_SQRT)
        {
            continue;
        }
        // ... and from the definition's enclosure, for a surface without a subpatch.
        let enclosed = match &net {
            Some(net) => net_cell(net, &cell, dir)?,
            None => None,
        };
        if enclosed.is_some_and(|c| c.top <= best + EFF_ZERO_SQRT) {
            continue;
        }
        // (after the bounds, which need no classification)
        if let Some(trims) = trims.as_deref() {
            if cell_outside_face(k, lb, f, trims, &cell, zone_tol)? {
                continue;
            }
        }
        let sub = patch
            .as_ref()
            .map(|(patch, _)| cell_sub_surface(surface, patch.clone()));
        let solve_on = sub.as_ref().unwrap_or(surface);
        let top = solve(lb, solve_on, &cell, dir)?;
        if let Some((patch, hull)) = &patch {
            // (#13753) A solved value is one the surface takes, no bound on the cell's
            // greatest: the solve over a whole Mixed chamfer face found its edges' value
            // and missed a dip of 7.2e-4 inside it. With the control points to bound the
            // cell, a value at a point in the face only raises `best` (2.), and 1. is asked
            // again of the hull. 3. takes the least control point, less the subpatch's
            // rounding, above `best` and the zone tolerance (the trim lies within it of the
            // edges `best` holds), so no trim curve crosses the cell, and every solution
            // classified outside: the whole cell is.
            best = best.max(top.face_top);
            if *hull <= best + EFF_ZERO_SQRT {
                continue;
            }
            if top.outside
                && patch_hull_max(patch, -dir)
                    .zip(rounding)
                    .is_some_and(|(least, rounding)| -least - rounding > best + zone_tol)
            {
                continue;
            }
        } else if top.found {
            if top.top <= best + EFF_ZERO_SQRT {
                continue;
            }
            if top.in_face {
                best = top.top;
                continue;
            }
            let least = solve(lb, solve_on, &cell, -dir)?;
            if least.found && -least.top > best {
                continue;
            }
        } else if patch.is_none() && enclosed.is_none() {
            // No solution to decide by: the surface's loose box over the cell holds it.
            best = best.max(loose_top(k, lb, f, surface, &cell, dir)?);
            continue;
        }
        // (a cell whose subpatch or enclosure gives no solution, its greatest value on its
        // sides, is left to the tests below and its parts, as one whose greatest is outside
        // the face)
        let monotone = match &patch {
            Some((patch, _)) => patch_monotone(patch, dir),
            None => enclosed.is_some_and(|c| c.monotone) || cell_monotone(k, surface, &cell, dir)?,
        };
        if monotone {
            continue;
        }
        let exhausted = depth >= limits.max_depth || {
            divided += 1;
            divided > limits.max_cells
        };
        if exhausted {
            // The cell's own bound, never below `best`: no point of the cell lies above it
            // (#16249: its `-BIG_DOUBLE` threw away the box so far). Not the solver's
            // greatest (#21660): its point is outside the face here (one inside decided the
            // cell above), and a solve's value bounds nothing (#13753). The bound is the
            // definition's enclosure where there is one, else the control points of the
            // cell's subpatch (the face's own, or its base's) with their rounding, else the
            // surface's loose box over the cell ([`unsolved_cell_top`]).
            let bound = match (enclosed, &patch) {
                (Some(c), _) => c.top,
                (None, Some((_, hull))) => {
                    unsolved_cell_top(k, lb, f, surface, &cell, Some(*hull), dir)?
                }
                (None, None) => {
                    let hull = cell_patch(k, surface, &cell)?.and_then(|p| patch_hull_max(&p, dir));
                    unsolved_cell_top(k, lb, f, surface, &cell, hull, dir)?
                }
            };
            best = best.max(bound);
            continue;
        }
        let (u0, v0, u1, v1) = (cell.min().x, cell.min().y, cell.max().x, cell.max().y);
        // WR-651 (tangency-labs/smlib@326de73): divided at a knot inside the cell, a way
        // within one span left whole while the other has one, else at the middles.
        let (at_u, at_v) = match (cell_division(&knots_u, &knots_v, &cell), &patch) {
            // (#13753) a way along which the control values are level is not halved: its
            // halves have the same hull, so a greatest value along a line inside the face
            // (a cylinder's) would double its cells at every depth to the cell limit
            ((Some(u), Some(v)), Some((patch, _))) => {
                if patch_level_along(patch, dir, true) {
                    (Some(u), None)
                } else if patch_level_along(patch, dir, false) {
                    (None, Some(v))
                } else {
                    (Some(u), Some(v))
                }
            }
            (at, _) => at,
        };
        let us = match at_u {
            Some(u) => [(u0, u), (u, u1)].to_vec(),
            None => [(u0, u1)].to_vec(),
        };
        let vs = match at_v {
            Some(v) => [(v0, v), (v, v1)].to_vec(),
            None => [(v0, v1)].to_vec(),
        };
        let child_depth = depth + 1;
        for &(lo_v, hi_v) in &vs {
            for &(lo_u, hi_u) in &us {
                cells.push((Extent2d::from_bounds(lo_u, lo_v, hi_u, hi_v), child_depth));
            }
        }
    }
    Ok(best)
}

// ---- classification curves ----------------------------------------------------------------

/// What the classifications of this module need of the caller's classification
/// handles: besides naming and resolving them ([`CurveOnClassifyObjects`]), taking the
/// curves a classification makes.
pub trait ClassifyCurveObjects<O: ClassObject>: CurveOnClassifyObjects<O> {
    /// Takes `curve` (the classification curve, `m_cpCurve`) and `uv_curve` (its UV
    /// curve, `m_cpUVCurve1`, when it is a different curve), replacing curves stored by
    /// an earlier call, and returns their handles.
    ///
    /// # Errors
    ///
    /// When the handle type cannot name them.
    fn set_classify_curves(
        &mut self,
        curve: Curve,
        uv_curve: Option<Curve>,
    ) -> Result<(O, Option<O>)>;
}

/// [`ClassifyCurveObjects`] over [`LoopObject`] handles of the B-rep `b`: the face, its
/// surface, the B-rep topology, edge curves and UV trim curves are the handles
/// [`LoopObject::from_face`], [`LoopObject::from_face_surface`],
/// [`LoopObject::from_topology`], [`LoopObject::from_edge_curve`] and
/// [`LoopObject::from_trim_curve`] name, the two classification curves those of
/// [`LoopObject::from_classify_curve`], the target loops [`LoopObject::as_loop`].
/// Handles resolve to the geometry and stored tolerances of `b`, as the B-rep objects
/// upstream's pointers name.
#[derive(Debug)]
pub struct LoopObjectCurves<'b, O> {
    b: &'b Brep,
    f: FaceId,
    face: O,
    surface: Option<O>,
    curve_handles: (O, O),
    curve: Option<(O, Curve)>,
    uv_curve: Option<(O, Curve)>,
}

impl<'b, O: LoopObject> LoopObjectCurves<'b, O> {
    /// The handles of face `f` of `b`.
    ///
    /// # Errors
    ///
    /// [`SolidError::InvalidInput`] ([`NO_CURVE_HANDLES`]) when `O` cannot name the face,
    /// the two classification curves, the B-rep topology, edge curves or trim curves (a
    /// limitation of the handle type, which callers must not mistake for an upstream
    /// status).
    pub fn new(b: &'b Brep, f: FaceId) -> Result<Self> {
        let no = || null(OP_OBJECTS, NO_CURVE_HANDLES);
        // a handle type names every entity of a kind or none (LoopObject), so the
        // first ids answer for all
        let v0 = crate::topology::VertexId::from_index(0);
        let e0 = EdgeId::from_index(0);
        let eu0 = EdgeuseId::from_index(0);
        let vu0 = crate::topology::VertexuseId::from_index(0);
        let names_topology = O::from_topology(EntityRef::Vertex(v0)).is_some()
            && O::from_topology(EntityRef::Edge(e0)).is_some()
            && O::from_topology(EntityRef::Vertexuse(vu0)).is_some()
            && O::from_topology(EntityRef::Edgeuse(eu0)).is_some()
            && O::from_edge_curve(e0).is_some()
            && O::from_trim_curve(eu0).is_some();
        if !names_topology {
            return Err(no());
        }
        let surface = if b.face(f)?.surface.is_some() {
            O::from_face_surface(f)
        } else {
            None
        };
        Ok(Self {
            b,
            f,
            face: O::from_face(f).ok_or_else(no)?,
            surface,
            curve_handles: (
                O::from_classify_curve(false).ok_or_else(no)?,
                O::from_classify_curve(true).ok_or_else(no)?,
            ),
            curve: None,
            uv_curve: None,
        })
    }

    /// The stored classification curve.
    #[must_use]
    pub fn classify_curve(&self) -> Option<&Curve> {
        self.curve.as_ref().map(|(_, c)| c)
    }

    /// The stored UV curve of the classification curve.
    #[must_use]
    pub fn classify_uv_curve(&self) -> Option<&Curve> {
        self.uv_curve.as_ref().map(|(_, c)| c)
    }

    /// The same handles and classification curves resolved against `b`, a copy of the
    /// B-rep these were made for (same ids) that holds what the classification's lazy
    /// queries left on it: the UV trim curves and tolerances upstream's later queries
    /// read from the one B-rep.
    #[must_use]
    pub(crate) fn rebind(self, b: &Brep) -> LoopObjectCurves<'_, O> {
        LoopObjectCurves {
            b,
            f: self.f,
            face: self.face,
            surface: self.surface,
            curve_handles: self.curve_handles,
            curve: self.curve,
            uv_curve: self.uv_curve,
        }
    }

    /// The handle of `t`; [`Self::new`] checked that `O` names topology, so the face
    /// handle fallback is never taken.
    fn topology(&self, t: EntityRef) -> O {
        O::from_topology(t).unwrap_or(self.face)
    }
}

impl<O: LoopObject + PartialEq> ClassGeometry<O> for LoopObjectCurves<'_, O> {
    fn curve(&self, o: O) -> Option<&Curve> {
        if let Some((_, c)) = [&self.curve, &self.uv_curve]
            .into_iter()
            .flatten()
            .find(|(h, _)| *h == o)
        {
            return Some(c);
        }
        if let Some(e) = o.as_edge_curve() {
            return self.b.edge(e).ok()?.curve.as_ref();
        }
        if let Some(eu) = o.as_trim_curve() {
            return eu1::uv_trim_curve(self.b, eu).ok()?.0;
        }
        None
    }

    fn surface(&self, o: O) -> Option<&Surface> {
        if self.surface == Some(o) {
            return self.b.face(self.f).ok()?.surface.as_ref();
        }
        None
    }

    fn volume(&self, _o: O) -> Option<&Volume> {
        None
    }

    fn point(&self, _o: O) -> Option<Point3> {
        None
    }

    fn classification_vertex_point(&self, vertex: O) -> Option<Point3> {
        match vertex.as_topology()? {
            EntityRef::Vertex(v) => self.b.vertex(v).ok().map(|v| v.point),
            _ => None,
        }
    }

    fn topology_zone_tol_3d(&self, object: O) -> Option<f64> {
        if object == self.face {
            return self.b.face(self.f).ok().map(|f| f.tolerance);
        }
        match object.as_topology()? {
            EntityRef::Vertex(v) => self.b.vertex(v).ok().map(|v| v.tolerance),
            EntityRef::Edge(e) => self.b.edge(e).ok().map(|e| e.tolerance),
            EntityRef::Face(f) => self.b.face(f).ok().map(|f| f.tolerance),
            _ => None,
        }
    }

    /// The face handle and the topology handles ([`LoopObject::as_topology`]) name
    /// entities of `b`, so the classification reaches their members (`SmEdge::GetCurve`,
    /// `SmEdge::GetVertex`, ...) as upstream's pointers do.
    fn topology_entity(&self, object: O) -> Option<(&Brep, EntityRef)> {
        if object == self.face {
            return Some((self.b, EntityRef::Face(self.f)));
        }
        object.as_topology().map(|t| (self.b, t))
    }

    fn topology_handle(&self, entity: EntityRef) -> Option<O> {
        match entity {
            EntityRef::Face(f) if f == self.f => Some(self.face),
            _ => O::from_topology(entity),
        }
    }
}

impl<O: LoopObject + PartialEq> CurveOnClassifyObjects<O> for LoopObjectCurves<'_, O> {
    fn face(&self, _f: FaceId) -> O {
        self.face
    }

    fn vertex(&self, v: crate::topology::VertexId) -> O {
        self.topology(EntityRef::Vertex(v))
    }

    fn edge(&self, e: EdgeId) -> O {
        self.topology(EntityRef::Edge(e))
    }

    fn vertexuse(&self, vu: crate::topology::VertexuseId) -> O {
        self.topology(EntityRef::Vertexuse(vu))
    }

    fn edgeuse(&self, eu: EdgeuseId) -> O {
        self.topology(EntityRef::Edgeuse(eu))
    }

    fn edge_curve(&self, e: EdgeId) -> O {
        O::from_edge_curve(e).unwrap_or(self.face)
    }

    fn trim_curve(&self, eu: EdgeuseId) -> O {
        O::from_trim_curve(eu).unwrap_or(self.face)
    }

    fn face_surface(&self, _f: FaceId) -> Option<O> {
        self.surface
    }

    fn loop_id(&self, tgt_loop: O) -> Option<LoopId> {
        tgt_loop.as_loop()
    }
}

impl<O: LoopObject + PartialEq> ClassifyCurveObjects<O> for LoopObjectCurves<'_, O> {
    fn set_classify_curves(
        &mut self,
        curve: Curve,
        uv_curve: Option<Curve>,
    ) -> Result<(O, Option<O>)> {
        let (h, hu) = self.curve_handles;
        self.curve = Some((h, curve));
        self.uv_curve = None;
        let Some(uv) = uv_curve else {
            return Ok((h, None));
        };
        self.uv_curve = Some((hu, uv));
        Ok((h, Some(hu)))
    }
}

// ---- sm_FaceClassifyUVLine --------------------------------------------------------------------

/// `sm_FaceClassifyUVLine`: classifies the UV line from `uv_start` to `uv_end` (a new
/// 2D line, handed to `objects`) against face `f` into `cc` (reset, then the line with
/// its natural interval, zone tolerance `src_zone_tol_3d` and the face's surface as
/// surface 1, then [`curve_on_classify`] with point classification).
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for coinciding end points (upstream's `NER` of the
/// missing line) and a face without surface; those of the classification reset,
/// `objects` and [`curve_on_classify`] (whose status is returned, `SER`).
pub fn face_classify_uv_line<O: ClassObject>(
    k: &Kernel,
    b: &Brep,
    f: FaceId,
    objects: &mut impl ClassifyCurveObjects<O>,
    uv_start: Point2,
    uv_end: Point2,
    src_zone_tol_3d: f64,
    cc: &mut CurveClassification<O>,
) -> Result<()> {
    let line = uv_line(k, uv_start, uv_end, cc)?;

    // Figure a tolerance for the CurveClassification (never read upstream)
    let surface = face_surface(b, f, OP_UV_LINE)?;
    approx_derivative_lengths(k, surface, &b.face(f)?.uv_domain)?;

    load_uv_line(k, f, objects, line, src_zone_tol_3d, cc)?;

    // ask the face to classify the curve
    curve_on_classify(k, b, f, objects, true, cc, false, false, true)?;
    Ok(())
}

/// [`face_classify_uv_line`] on the face's own B-rep in place (`objects`'
/// [`crate::query::face::p2::FaceBrep::brep`], [`curve_on_classify_mut`]): what the classification makes on the
/// B-rep stays there, as upstream's `const` `CurveOnClassify` leaves it.
///
/// # Errors
///
/// As [`face_classify_uv_line`].
pub fn face_classify_uv_line_mut<O: ClassObject>(
    k: &Kernel,
    f: FaceId,
    objects: &mut (impl ClassifyCurveObjects<O> + CurveOnClassifyBrep<O>),
    uv_start: Point2,
    uv_end: Point2,
    src_zone_tol_3d: f64,
    cc: &mut CurveClassification<O>,
) -> Result<()> {
    let line = uv_line(k, uv_start, uv_end, cc)?;

    // Figure a tolerance for the CurveClassification (never read upstream)
    let b = objects.brep();
    let surface = face_surface(b, f, OP_UV_LINE)?;
    approx_derivative_lengths(k, surface, &b.face(f)?.uv_domain)?;

    load_uv_line(k, f, objects, line, src_zone_tol_3d, cc)?;

    // ask the face to classify the curve
    curve_on_classify_mut(k, f, objects, true, cc, false, false, true)?;
    Ok(())
}

/// `sm_FaceClassifyUVLine` up to the tolerance: resets `cc` and builds the UV line.
fn uv_line<O: ClassObject>(
    k: &Kernel,
    uv_start: Point2,
    uv_end: Point2,
    cc: &mut CurveClassification<O>,
) -> Result<Line> {
    // init output
    cc.reset(k, &ResetOptions::default())?;

    // build UVLine
    let start = Point3::new(uv_start.x, uv_start.y, 0.0);
    let end = Point3::new(uv_end.x, uv_end.y, 0.0);
    Line::create_line_segment(2, start, end, None).map_err(|e| {
        crate::error::Failure::new(OP_UV_LINE, QueryFailure::UvLineNotMade)
            .caused_by(e)
            .into_error()
    })
}

/// `sm_FaceClassifyUVLine` after the tolerance: loads `line` into `cc`.
fn load_uv_line<O: ClassObject>(
    k: &Kernel,
    f: FaceId,
    objects: &mut impl ClassifyCurveObjects<O>,
    line: Line,
    src_zone_tol_3d: f64,
    cc: &mut CurveClassification<O>,
) -> Result<()> {
    // Load the new curve into the CurveClassification so that curve gets deleted by
    // rCurveClassification. Also need to pass Domain and Tolerance. [B327]
    let domain = line.natural_interval();

    // Note: ReSet() tells the CC that pNewUVLine is owned, so it will be deleted.
    let (h, _) = objects.set_classify_curves(Curve::from(line), None)?;
    cc.reset(
        k,
        &ResetOptions {
            curve: Some(h),
            interval: Some(domain),
            uv_curve: Some(h),
            zone_tol_3d: src_zone_tol_3d,
            is_curve_owned: true,
            is_curve_current: true,
            surface1: objects.face_surface(f),
            ..ResetOptions::default()
        },
    )
}

// ---- sms_FindAndClassifyLoopBisector -------------------------------------------------------

/// The outputs of [`find_and_classify_loop_bisector`] besides the classification and
/// the curves left in the caller's [`ClassifyCurveObjects`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoopBisector {
    /// `rbClassifyCrv_StartOnSeam`.
    pub start_on_seam: bool,
    /// `rbClassifyCrv_StopOnSeam`.
    pub stop_on_seam: bool,
    /// `rebCLassifyCrv_Closed3d`: `None` (`SM_TS_UNINIT`) when no classification curve
    /// was built, else whether its end points coincide (`SmTol::IsDegenerate`).
    pub closed_3d: Option<bool>,
    /// Whether a classification curve was built (`rpCrvOnSurf != NULL`).
    pub has_curve: bool,
}

/// Searches points whose corresponding mask bit is set; indices >= 64 have no bit.
fn find_element_in_masked_array(arr: &[Point3], p: Point3, mask: u64) -> bool {
    arr.iter().enumerate().any(|(ii, &e)| {
        let bit = u32::try_from(ii)
            .ok()
            .and_then(|s| 1u64.checked_shl(s))
            .unwrap_or(0);
        (mask & bit) != 0 && p.approx_eq(e)
    })
}

/// `sms_FindAndClassifyLoopBisector`: for `SmFace::ClassifyLoops`, classifies a UV
/// line through the boundary of target loop `loops[target]` of face `f` into `cc`
/// against the loops not yet classified (not in `marked`) and the outer, top and bottom
/// loops. Edge uses of the loop are tried in CCW order (skipping struts, cracks, seams,
/// edges on a pole and short edges unless none is left: then the longest one); each
/// mid point drops to the surface, and lines through it at up to 6 angles (2 iso lines
/// on a doubly periodic surface, angles spanning the domain for a missing seam) are
/// classified until one meets no edge coincidentally and no vertex (or one vertex on a
/// pole). The last line tried stays in `cc` and `objects`.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for a face domain not inside the surface's natural
/// domain, an edge use without edge or an edge without curve (upstream's
/// `AERN_MSG(.., SM_ERR_INVALID_INPUT, ..)`), an edge interval not inside its curve's
/// interval (`SM_EFF_ZERO * 1000`), a target index out of range, a missing loop use and
/// a face without surface; those of the surface drop,
/// the classification reset and `objects`; [`SolidError::Unported`] from the callees.
#[allow(clippy::too_many_arguments)]
pub fn find_and_classify_loop_bisector<O: LoopObject + PartialEq>(
    k: &Kernel,
    b: &Brep,
    f: FaceId,
    target: usize,
    loops: &[LoopId],
    ios: &[ClassifyLoopIo],
    marked: &BTreeSet<LoopId>,
    props: &FaceProps<O>,
    objects: &mut impl ClassifyCurveObjects<O>,
    cc: &mut CurveClassification<O>,
) -> Result<LoopBisector> {
    let mut out = LoopBisector {
        start_on_seam: false,
        stop_on_seam: false,
        closed_3d: None,
        has_curve: false,
    };
    find_and_classify_loop_bisector_into(
        k, b, f, target, loops, ios, marked, props, objects, cc, &mut out,
    )?;
    Ok(out)
}

/// [`find_and_classify_loop_bisector`] with upstream's out-parameters: `out` is
/// initialised (no seam, `closed_3d` `None`, no curve) after the face domain check and
/// keeps what the bisector set when it fails later (`SmFace::ClassifyLoops` ignores the
/// status and reads the seam flags), as upstream's references do; `has_curve` is set
/// only on success (`rpCrvOnSurf` is assigned at the end).
///
/// # Errors
///
/// As [`find_and_classify_loop_bisector`].
#[allow(clippy::too_many_arguments)]
pub fn find_and_classify_loop_bisector_into<O: LoopObject + PartialEq>(
    k: &Kernel,
    b: &Brep,
    f: FaceId,
    target: usize,
    loops: &[LoopId],
    ios: &[ClassifyLoopIo],
    marked: &BTreeSet<LoopId>,
    props: &FaceProps<O>,
    objects: &mut impl ClassifyCurveObjects<O>,
    cc: &mut CurveClassification<O>,
    out: &mut LoopBisector,
) -> Result<()> {
    find_and_classify_loop_bisector_cached(
        k,
        b,
        f,
        target,
        loops,
        ios,
        marked,
        props,
        objects,
        cc,
        out,
        &mut CurveOnClassifyCache::default(),
    )
}

/// [`find_and_classify_loop_bisector_into`] on the query state `cache`: `IsSeam` and the
/// classifications run on its snapshot of `b`, where the UV trim curves, tolerance growth
/// and gap caches they make stay for the caller to keep
/// ([`CurveOnClassifyCache::apply_uv_trim_updates`]), as upstream's on the face's own
/// B-rep.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub(crate) fn find_and_classify_loop_bisector_cached<O: LoopObject + PartialEq>(
    k: &Kernel,
    b: &Brep,
    f: FaceId,
    target: usize,
    loops: &[LoopId],
    ios: &[ClassifyLoopIo],
    marked: &BTreeSet<LoopId>,
    props: &FaceProps<O>,
    objects: &mut impl ClassifyCurveObjects<O>,
    cc: &mut CurveClassification<O>,
    out: &mut LoopBisector,
    cache: &mut CurveOnClassifyCache,
) -> Result<()> {
    let surface = face_surface(b, f, OP_BISECTOR)?;

    // check state - FaceDomain within SurfaceDomain
    let face_uv_domain = b.face(f)?.uv_domain;
    let surf_uv_domain = surface.natural_uv_domain_with_nurb(k)?;
    if !face_uv_domain.is_contained_by(&surf_uv_domain, 0.0) {
        return Err(null(
            OP_BISECTOR,
            "FaceUVDomain Not contained by SurfaceUVDomain",
        ));
    }

    // init output
    *out = LoopBisector {
        start_on_seam: false,
        stop_on_seam: false,
        closed_3d: None,
        has_curve: false,
    };
    cc.reset(k, &ResetOptions::default())?;
    let mut has_curve = false;

    // locals
    let tgt_loop = *loops
        .get(target)
        .ok_or_else(|| null(OP_BISECTOR, "target loop index out of range"))?;
    let mut sample_cnt: usize = 6; // number of angles checked for UVCurve (even SampleCounts work best)
    let mut found = false;
    let mut trim_interval = Extent1d::new();
    let mut longest_eu: Option<EdgeuseId> = None;
    let mut longest_is_seam = false;
    let mut max_edge_length = 0.0;
    let doubly_periodic = !props.closed_u.is_false() && !props.closed_v.is_false();
    let zone_tol_3d_face = zone_tol3d(k, b.face(f)?.tolerance);
    // (sPN, sEdgeEnds and sUV keep their values when an ignored evaluation fails)
    let mut sp = [Vec3::UNDEF; 2];
    let mut ends = [Vec3::UNDEF; 2];
    let mut uv1 = Vec2::UNDEF;
    let mut start_uv = Vec2::UNDEF;
    let mut end_uv = Vec2::UNDEF;

    // get pLoop->Edgeuses for the Target Loop (guarantees UVTrimLine XSects the TgtLoop)
    let tgt_lu = b
        .loop_(tgt_loop)?
        .loopuse
        .ok_or_else(|| null(OP_BISECTOR, "loop without loop use"))?;
    let edgeuses = loopuse::edgeuses(b, tgt_lu, None, None)?;
    let n_eu = edgeuses.len();

    // For pLoop EveryEdgeuse - evaluate a MidPoint and Try and find A UVTrimCurve
    // orientation that satisfies the above constraints
    for (ii, &eu_ii) in edgeuses.iter().enumerate() {
        let mut eu = eu_ii;
        let is_last = ii + 1 >= n_eu;
        let e = eu1::edge(b, eu)?
            .ok_or_else(|| null(OP_BISECTOR, "Given Loop->Edgeuse is not attached to Edge"))?;
        let curve = b
            .edge(e)?
            .curve
            .as_ref()
            .ok_or_else(|| null(OP_BISECTOR, "Given Loop->Edge is not attached to Curve"))?;
        let edge_ivl = b.edge(e)?.interval;
        let curve_ivl = curve.natural_interval();
        if !edge_ivl.is_contained_by(&curve_ivl, EFF_ZERO * 1000.0) {
            return Err(null(
                OP_BISECTOR,
                "TargetEdgeuse->Edge->Ivl is not contained in TargetEdgeuse->Edge->Curve->Ivl",
            ));
        }

        // Edge midpoint (status ignored)
        if let Some(v) = ignored(curve.evaluate(k, edge_ivl.mid(), 1, true, true))? {
            sp = pv(&v, OP_BISECTOR)?;
        }

        // Get Edge length - save longest edge in case we have to use it later
        if let Some(p) = ignored(curve.evaluate_point(k, edge_ivl.min()))? {
            ends[0] = p;
        }
        if let Some(p) = ignored(curve.evaluate_point(k, edge_ivl.max()))? {
            ends[1] = p;
        }
        let half0 = ends[0].distance(sp[0]);
        let half1 = ends[1].distance(sp[0]);
        let this_length = max2(half0, half1);
        // (IsSeam may attach missing UV trim curves: on the classifications' snapshot)
        let edge_is_seam = topo_edge::is_seam(k, cache.snapshot(b), e)?;
        if longest_eu.is_none()
            || (this_length > max_edge_length && (!longest_is_seam || edge_is_seam))
        {
            max_edge_length = this_length;
            longest_eu = Some(eu);
            longest_is_seam = edge_is_seam;
        }

        // skip strut, crack, and seam edges - count the edgeuses on this Edge in this
        // loop, if even - its a crack, strut, or seam edge
        let in_loop = topo_edge::edgeuses(b, e, None, Some(EntityRef::Loopuse(tgt_lu)))?;
        if in_loop.len() % 2 == 0 {
            // when more edges remain to be tested - skip this strut, crack, or seam edge
            if !is_last {
                continue;
            } else if let Some(l) = longest_eu {
                // all edges fail culling tests - use the longest one seen
                eu = l;
            } else {
                continue;
            }
        } // end pEdge is a Struct, Crack or Seam check

        // skip edge evaluations on singularities
        if props.poles != SS_NONE
            && find_element_in_masked_array(&props.pole_points, sp[0], props.poles)
        {
            // when more edges remain to be tested - skip this edge on Singularity
            if !is_last {
                continue;
            } else if let Some(l) = longest_eu {
                eu = l;
            } else {
                continue;
            }
        } // end EdgeSmpPt is on the SurfSingularity check

        // skip short edges - if all edges are short use the longest edge
        let edge_zone_tol = zone_tol3d(k, b.edge(e)?.tolerance);
        if half0 < edge_zone_tol * 10.0 || half1 < edge_zone_tol * 10.0 {
            // when more edges remain to be tested - skip this short edge
            if !is_last {
                continue;
            } else if let Some(l) = longest_eu {
                eu = l;
            } else {
                continue;
            }
        } // end skip small edge check

        // arrive here when we have a likely Edgeuse and EdgeuseSmpPt from which to run
        // the classification

        // when UVTrimCurve is available - use UVTrimCurve to get pUVGuess
        // (note: the edge interval and sample point stay those of edge use ii)
        let uv_guess = match eu1::uv_trim_curve(b, eu)?.0 {
            Some(uv_trim) => {
                let g = ignored(uv_trim.evaluate_point(k, edge_ivl.mid()))?.unwrap_or(Vec3::UNDEF);
                Some(Point2::new(g.x, g.y))
            }
            None => None,
        };

        // Drop Edge->MidPoint to Surface to UVPoint ThroughPoint for upcoming UVTrimCurve.
        let drop = surface.drop_point::<crate::surface::surface::p4::NoObject>(
            k,
            sp[0],
            &surf_uv_domain,
            &DropPointOptions {
                guess_uv: uv_guess,
                ..DropPointOptions::default()
            },
        )?;
        // skip this edgeuse if something goes wrong
        if !drop.success {
            continue;
        }
        let uv0 = drop.result_uv;

        // Drop EdgeTan to Surface (status ignored)
        if let Some(v) = ignored(drop_vectors_at(
            k,
            surface,
            uv0,
            Side::Left,
            Side::Left,
            &[sp[1]],
        ))?
        .and_then(|v| v.first().copied())
        {
            uv1 = v;
        }

        // Surface normal at Drop Point (status ignored; only drawn upstream)
        ignored(surface.evaluate_normal(k, uv0, Side::Left, Side::Left))?;

        // Rotation Range to search for 'good' classify curve
        let drop_tan_deg = rad2deg(det::atan2(uv1.y, uv1.x)); // Rtn: [-Pi to Pi] => [-180 to 180]
        let mut ang_range_deg = Extent1d::from_raw(drop_tan_deg - 90.0, drop_tan_deg + 90.0);
        let mut missing_seam_sampling = false;

        // Adjust sAngRangeDeg as needed
        if doubly_periodic {
            // doubly periodic surface -> ClassifyCrv must run SeamToSeam and be Closed3d
            let _ = ang_range_deg.set_min_max(0.0, 90.0);
            sample_cnt = 2;
            out.start_on_seam = true;
            out.stop_on_seam = true;
        } else if matches!(
            props.bad_missing_seam_dir,
            SurfParamType::U | SurfParamType::V | SurfParamType::Both
        ) {
            // remember we went through this branch - later we pick the sampling order
            // based on this value
            missing_seam_sampling = true;

            // get the angle to every corner from the DropPoint
            let mut corner_ang_deg = [0.0_f64; 4];
            for (jj, ang) in corner_ang_deg.iter_mut().enumerate() {
                let corner = match jj {
                    0 => Point2::new(face_uv_domain.u_min(), face_uv_domain.v_min()),
                    1 => Point2::new(face_uv_domain.u_max(), face_uv_domain.v_min()),
                    2 => Point2::new(face_uv_domain.u_max(), face_uv_domain.v_max()),
                    _ => Point2::new(face_uv_domain.u_min(), face_uv_domain.v_max()),
                };
                let dir = corner - uv0;
                *ang = rad2deg(det::atan2(dir.y, dir.x)); // Rtn: -Pi to Pi => -180, 180

                // place all angles in range 0 to 360 picking 0.0 for case 2 and 360.0
                // for case 1 when angle is 0.0
                // (case 0: range 180 to 270; case 1: range 270 to 360)
                if (jj == 0 && *ang < (180.0 - EFF_ZERO)) || (jj == 1 && *ang < (270.0 - EFF_ZERO))
                {
                    *ang += 360.0;
                }

                if *ang < 0.0 {
                    *ang += 360.0;
                }
            }

            // adjust the UVCurve angle range so only UVCurves that span the UVDomain in
            // the proper direction are considered
            let [mut c0, c1, mut c2, mut c3] = corner_ang_deg;
            let (d_min, d_max) = if props.bad_missing_seam_dir == SurfParamType::U {
                c0 -= 180.0;
                let c1 = c1 - 180.0;
                (max2(c0, c2), crate::math::min2(c1, c3))
            } else {
                c0 += 180.0;
                c2 += 360.0;
                c3 += 180.0;
                (max2(c1, c3), crate::math::min2(c0, c2))
            };
            // (status ignored upstream: an empty range leaves the interval unchanged)
            let _ = ang_range_deg.set_min_max(d_min, d_max);

            // shorten the rotation angle to back off the corners (avoids vertex
            // intersections
            ang_range_deg.expand_relative(-0.05);
        } // end MissingSeam need to adjust the rotation angle range check

        // for every trial angle
        for jj in 0..sample_cnt {
            // Make next CrvOnSurf to classify from DropPoint:[UVPoint, UVVec]
            let smp_inc = if missing_seam_sampling {
                sample_cnt / 2
            } else {
                0
            };
            let tgt_indx = (jj + smp_inc) % sample_cnt;
            #[allow(clippy::cast_precision_loss)] // small sample indices
            let t = if tgt_indx == 0 {
                0.0
            } else if tgt_indx == sample_cnt - 1 {
                1.0
            } else {
                tgt_indx as f64 / (sample_cnt - 1) as f64
            };
            let mut angle_deg = ang_range_deg.evaluate(t);

            // avoid ClassifyCurves nearly tangent to EdgeCurve at DropPoint
            if (angle_deg - drop_tan_deg).abs() < 5.0 {
                angle_deg += 5.0;
            }

            // for doubly periodic surfaces - only build isolines
            if doubly_periodic {
                angle_deg = if jj == 0 { 0.0 } else { 90.0 };
            }

            // Map dAngleDeg to a dir vector
            let uv_dir = Vec2::new(det::cos(deg2rad(angle_deg)), det::sin(deg2rad(angle_deg)));

            // build UVLine to use as the UVClassificationCurve
            if let Some(ivl) = surf_uv_domain.intersect_with_infinite_line(uv0, uv_dir, None, None)
            {
                trim_interval = ivl;
            }
            start_uv = surf_uv_domain.clamp_point(uv0 + uv_dir * trim_interval.min());
            end_uv = surf_uv_domain.clamp_point(uv0 + uv_dir * trim_interval.max());

            let uv_trim_line = Line::from_points(
                Point3::new(start_uv.x, start_uv.y, 0.0),
                Point3::new(end_uv.x, end_uv.y, 0.0),
                2,
            );

            // Map UVClassificationCurve to 3d through the Face->Surface
            let uv_curve = Curve::from(uv_trim_line);
            let crv_on_surf = CrvOnSurf::new(
                k,
                uv_curve.clone_for_evaluation()?,
                surface.clone_for_evaluation()?,
                Some(surf_uv_domain),
                0,
            )?;
            let crv_ivl = crv_on_surf.natural_interval();
            let (start_pt, end_pt) = (
                crv_on_surf.evaluate_point(k, crv_ivl.min()),
                crv_on_surf.evaluate_point(k, crv_ivl.max()),
            );
            let (h_curve, h_uv) =
                objects.set_classify_curves(Curve::from(crv_on_surf), Some(uv_curve))?;
            has_curve = true;

            // set CrvClassification object with current ClassifyCrv
            cc.reset(
                k,
                &ResetOptions {
                    curve: Some(h_curve),
                    interval: Some(crv_ivl),
                    uv_curve: h_uv,
                    zone_tol_3d: props.zone_tol_3d,
                    ..ResetOptions::default()
                },
            )?;

            // set Classify to Target TgtLoops only
            cc.set_tgt_loops_only(true);

            // build the TgtLoop list (all unmarked loops and the outer loop if it exists
            // and is known)
            for (kk, &l) in loops.iter().enumerate() {
                // skip marked loops (except an identified outer loop or potential outer
                // loop)
                if marked.contains(&l) {
                    let containment = ios
                        .get(kk)
                        .ok_or_else(|| {
                            null(OP_BISECTOR, "classify loop record index out of range")
                        })?
                        .containment;
                    if !matches!(
                        containment,
                        ContainmentType::OuterLoop
                            | ContainmentType::TopLoop
                            | ContainmentType::BotLoop
                    ) {
                        continue;
                    }
                }

                // add Unmarked or Outer Loop to CrvClassification Tgt list
                cc.add_tgt_loop(O::from_loop(l));
            } // end iter kk every Loop building current TgtLoop list

            // Classify the sCrvOnSurf against this Loop and all unmarked loops only
            // (status ignored)
            ignored(curve_on_classify_cached(
                k, b, f, objects, true, cc, true, true, false, cache,
            ))?;

            // get the classification curve vertex intersections
            let vertices = cc.find_vertex_objects(&*objects, None)?;
            let coin_edges = cc.find_edge_objects(&*objects, None, 1)?; // 1 = get CoincidentEdges only

            let zone_tol_3d_sq = zone_tol_3d_face * zone_tol_3d_face;

            // When the pCrvClassification is far from any tolerance problems - use it to
            // classify the loop
            if coin_edges.is_empty() {
                let verts = &vertices.vertices;
                let clean = if verts.is_empty() {
                    true
                } else if props.poles != SS_NONE && verts.len() == 1 {
                    let v0 = verts
                        .first()
                        .and_then(LoopObject::as_vertex)
                        .ok_or_else(|| null(OP_BISECTOR, "vertex classification without vertex"))?;
                    let vp = b.vertex(v0)?.point;
                    let pole = |i: usize| -> Result<Point3> {
                        props
                            .pole_points
                            .get(i)
                            .copied()
                            .ok_or_else(|| null(OP_BISECTOR, "pole point index out of range"))
                    };
                    ((props.poles & SS_UMIN) != 0
                        && zone_tol_3d_sq > (pole(0)? - vp).length_squared())
                        || ((props.poles & SS_VMIN) != 0
                            && zone_tol_3d_sq > (pole(1)? - vp).length_squared())
                        || ((props.poles & SS_UMAX) != 0
                            && zone_tol_3d_sq > (pole(2)? - vp).length_squared())
                        || ((props.poles & SS_VMAX) != 0
                            && zone_tol_3d_sq > (pole(3)? - vp).length_squared())
                } else {
                    false
                };
                if clean {
                    found = true;
                }
            }

            // other output - rebCLassifyCrv_Closed3d (computed after the loop upstream,
            // on the last curve built)
            // (statuses ignored upstream)
            let start_pt = ignored(start_pt)?.unwrap_or(Vec3::UNDEF);
            let end_pt = ignored(end_pt)?.unwrap_or(Vec3::UNDEF);
            out.closed_3d = Some(is_degenerate_vec3(k, end_pt - start_pt, None));

            if found {
                break;
            }
        } // end iter jj, trial ClassifyCurves

        // arrive here when bFound == FALSE - did not find a good ClassifyCurve (need to
        // use an okay one); bFound == TRUE - found a tolerance free clean classification
        if found {
            // use this classification in the next section
            break;
        }
    } // end iter ii, every Loop->edge looking for a good UVTrimCurve Loop bisector

    // Classify the actual endpoints, including circumferential samples on a singly
    // periodic surface. Surface periodicity alone does not identify them.
    out.start_on_seam = surface.is_on_seam(k, start_uv, None)?.on_seam;
    out.stop_on_seam = surface.is_on_seam(k, end_uv, None)?.on_seam;

    // set remaining output
    out.has_curve = has_curve;

    // all done
    Ok(())
}

// ---- SmFace::SectorClassifyCurveOn ----------------------------------------------------------

pub use crate::query::face::p1::ClassifyProblem;

/// One edge use bounding the sector of [`sector_classify_curve_on`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SectorEdgeuse {
    /// `cpEU1` / `cpEU2`: the face edge use crossed by the curve.
    pub edgeuse: EdgeuseId,
    /// `dEU1Param`: the edge parameter of the curve/edge intersection.
    pub param: f64,
    /// `sEdge1ZoneTol3d`: the zone tolerance of the edge.
    pub zone_tol_3d: f64,
    /// `eEU1Orientation`: [`OrientType::Same`] for a sector bounded by the edge moving
    /// forward, [`OrientType::Opposite`] backward.
    pub orientation: OrientType,
}

/// The arguments of [`sector_classify_curve_on`].
#[derive(Debug, Clone, Copy)]
pub struct SectorClassifyInput<'c> {
    /// The first edge use (`cpEU1`, `dEU1Param`, `sEdge1ZoneTol3d`, `eEU1Orientation`).
    pub eu1: SectorEdgeuse,
    /// The second edge use (the same as the first, with the opposite orientation, for
    /// a crossing in an edge's interior).
    pub eu2: SectorEdgeuse,
    /// `crCurve`: a 2D or 3D curve on the face.
    pub curve: &'c Curve,
    /// `crCurveInterval`: the interval with an end at the crossing.
    pub curve_interval: Extent1d,
    /// `eCurveOrientation`: [`OrientType::Same`] classifies the curve at the interval's
    /// minimum moving forward, [`OrientType::Opposite`] at its maximum moving backward.
    pub curve_orientation: OrientType,
    /// `sCurveZoneTol3d`: the zone tolerance of the curve's source.
    pub curve_zone_tol_3d: f64,
    /// `bIsOnSingularityPoint`: the crossing is a surface singularity.
    pub on_singularity: bool,
    /// `sUVofSingularity`.
    pub singularity_uv: Point2,
    /// `bUVSpaceOkay` (upstream default `TRUE`): the UV loop containment may resolve a
    /// doubtful classification.
    pub uv_space_okay: bool,
}

/// The result of [`sector_classify_curve_on`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SectorClass {
    /// `rbIsInsideThisFaceSector`.
    pub inside: bool,
    /// `rbPossibleProblem`.
    pub possible_problem: bool,
    /// `reClassifyProblem`.
    pub problem: ClassifyProblem,
}

/// `SmEdgeuse::EvaluateBinormal(t, bUse3DOnly, rPnt, rBin, &rTan)`: no parameter
/// direction asked (`pOptUVVector` defaults to null).
fn evaluate_binormal(
    k: &Kernel,
    b: &mut Brep,
    eu: EdgeuseId,
    parameter: f64,
    use_3d_only: bool,
) -> Result<BinormalEval> {
    crate::topology::edgeuse::p3::evaluate_binormal(
        k,
        b,
        eu,
        parameter,
        use_3d_only,
        &crate::topology::edgeuse::p3::BinormalOptions::default(),
    )
}

/// `(p * v) * p`: `v` projected onto the plane with normal `p` (and rotated a quarter
/// turn), the upstream cross products.
fn project(p: Vec3, v: Vec3) -> Vec3 {
    p.cross(v).cross(p)
}

/// Not upstream (tangency-labs/solidcraft#22578): the UV points of the face use's other
/// sectors at the vertex of vertex use `vu`, one per other vertex use of the vertex in that
/// face use ([`sector_classify_curve_on`]'s retry, whose loop tells no two apart); `None`
/// when one has no UV point.
///
/// # Errors
///
/// Those of the vertex use's links and of [`vertexuse::compute_uv_point`].
fn other_sector_uvs(
    k: &Kernel,
    b: &mut Brep,
    vu: crate::topology::VertexuseId,
) -> Result<Option<Vec<Point2>>> {
    let vertex =
        vertexuse::vertex(b, vu)?.ok_or_else(|| null(OP_SECTOR, "vertex use without vertex"))?;
    let faceuse = vertexuse::faceuse(b, vu)?;
    let mut uvs = Vec::new();
    for other in crate::topology::vertex::vertexuses(b, vertex)? {
        if other != vu && vertexuse::faceuse(b, other)? == faceuse {
            match vertexuse::compute_uv_point(k, b, other, true) {
                Ok(uv) => uvs.push(uv),
                Err(e) if e.is_unported_or_cancelled() => return Err(e),
                Err(_) => return Ok(None),
            }
        }
    }
    Ok(Some(uvs))
}

/// Not upstream (#15247): whether face `f` holds `uv`, a point that its inner loop `hole`,
/// measured clockwise, does not wind around ([`sector_classify_curve_on`]'s retry). The
/// face holds it when its outer loop winds it counter-clockwise and none of its inner
/// loops, `hole` included, winds it. Each loop reads `uv` moved by whole periods of a
/// closed surface towards the middle of that loop's UV box
/// ([`into_loop_period`]), so a hole whose trims run past the seam is read in its own
/// period. Any other reading (a boundary point, an unknown winding, an outer loop that
/// winds nothing) is not held.
///
/// # Errors
///
/// Those of the loop list, the surface's closure test, the trim boxes and
/// [`contains_uv_point`].
fn holds_point_beside_hole(
    k: &Kernel,
    b: &mut Brep,
    f: FaceId,
    hole: LoopId,
    uv: Point2,
    tol: f64,
) -> Result<bool> {
    let surface = face_surface(b, f, OP_SECTOR)?.clone_for_evaluation()?;
    let domain = surface.natural_uv_domain_with_nurb(k)?;
    let closed_u = surface
        .is_closed(k, &domain, SurfParamType::U, None, false)?
        .0;
    let closed_v = surface
        .is_closed(k, &domain, SurfParamType::V, None, false)?
        .0;
    let periods = (
        closed_u.then(|| domain.x_length()),
        closed_v.then(|| domain.y_length()),
    );
    let loops = crate::topology::face::p2::loops(b, f, false, None)?;
    if !loops.contains(&hole) {
        return Ok(false);
    }
    for l in loops {
        let at = into_loop_period(k, b, l, uv, periods)?;
        let c = contains_uv_point(k, b, l, None, at, tol)?;
        let held = if loopuse::is_outer_loop(b, l)? {
            c.containment == PointContainment::Inside && c.orientation == OrientType::Same
        } else {
            c.containment == PointContainment::Outside
        };
        if !held {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Not upstream (#15247): `uv` moved by the whole `periods` (`(u, v)`, `None` where the
/// surface is open) that bring it nearest the middle of loop `l`'s UV box (the union of
/// its UV trim curves' boxes); `uv` itself on an open surface or for a loop without trim
/// curves.
///
/// # Errors
///
/// Those of the loop's edge uses and the trim boxes.
fn into_loop_period(
    k: &Kernel,
    b: &Brep,
    l: LoopId,
    uv: Point2,
    periods: (Option<f64>, Option<f64>),
) -> Result<Point2> {
    if periods.0.is_none() && periods.1.is_none() {
        return Ok(uv);
    }
    let mut lo = Point2::new(f64::INFINITY, f64::INFINITY);
    let mut hi = Point2::new(f64::NEG_INFINITY, f64::NEG_INFINITY);
    for eu in loopuse::loop_edgeuses(b, l)? {
        let Some(trim) = eu1::uv_trim_curve(b, eu)?.0 else {
            continue;
        };
        let req = crate::nurbs::b_spline_curve::BoundingBoxRequest {
            normal: true,
            ..Default::default()
        };
        let boxes = trim.calculate_bounding_box(k, &trim.natural_interval(), req, false)?;
        if let Some(bx) = boxes.normal {
            lo = Point2::new(lo.x.min(bx.min().x), lo.y.min(bx.min().y));
            hi = Point2::new(hi.x.max(bx.max().x), hi.y.max(bx.max().y));
        }
    }
    let shift = |value: f64, low: f64, high: f64, period: Option<f64>| match period {
        Some(p) if p > 0.0 && low <= high => value + ((0.5 * (low + high) - value) / p).round() * p,
        _ => value,
    };
    Ok(Point2::new(
        shift(uv.x, lo.x, hi.x, periods.0),
        shift(uv.y, lo.y, hi.y, periods.1),
    ))
}

/// Whether `point` lies within `tol` of `curve` over `interval`. A failing drop is no drop.
fn lies_on(
    k: &Kernel,
    curve: &Curve,
    interval: &Extent1d,
    point: Point3,
    tol: f64,
) -> Result<bool> {
    let drop = curve.drop_point(
        k,
        interval,
        point,
        None,
        tol,
        None,
        SolverOperation::Intersect,
    );
    Ok(ignored(drop)?.is_some_and(|d| d.success))
}

/// `SmFace::SectorClassifyCurveOn`: classifies the interval of a curve on face `f`
/// that crosses the face boundary at an edge (both edge uses the same) or a vertex
/// (two neighbouring edge uses of a loop) as inside or outside the face sector the
/// edge uses bound, from the edge use binormals and the curve and edge tangents at the
/// crossing and at growing step-off distances (projected onto the averaged normal at a
/// surface singularity). A doubtful classification is marked a possible problem; with
/// `uv_space_okay` it is then retried by loop containment of UV points stepped along
/// the curve.
///
/// `b` is mutable because the edge use binormals may build missing UV trim curves.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] where upstream dereferences null (an edge use without
/// edge or loop use, an edge without curve, a face without surface, a missing vertex use
/// or mate); `SM_ERR_INVALID_INPUT`
/// ([`QueryFailure::ZeroLengthVector`]) for a zero vector the
/// projection or step-off tangents unitize or measure angles with (`SER`); those of the
/// curve and edge evaluations and of `EvaluateNormalAtSingularity`;
/// [`SolidError::Unported`]: those of `SmEdgeuse::EvaluateBinormal` and a 2D curve on a
/// face whose surface is no B-spline (`curve.crv_on_surf`).
#[allow(clippy::too_many_lines)]
pub fn sector_classify_curve_on(
    k: &Kernel,
    b: &mut Brep,
    f: FaceId,
    input: &SectorClassifyInput<'_>,
) -> Result<SectorClass> {
    let eu1_in = input.eu1;
    let eu2_in = input.eu2;
    let cp_eu1 = eu1_in.edgeuse;
    let cp_eu2 = eu2_in.edgeuse;
    let curve_interval = input.curve_interval;
    let curve_orientation = input.curve_orientation;
    let curve_zone_tol_3d = input.curve_zone_tol_3d;

    // init return values
    let mut res = SectorClass::default();

    // local curve params
    let curve_param = if curve_orientation == OrientType::Same {
        curve_interval.min()
    } else {
        curve_interval.max()
    };

    // work in 3d: when crCurve's domain_dim == 2, use it as an SmCrvOnSurf object to
    // make a 3D curve
    let surf_curve;
    let cp_curve: &Curve = if input.curve.dim() == 2 {
        let surface = face_surface(b, f, OP_SECTOR)?;
        surf_curve = Curve::from(CrvOnSurf::new(
            k,
            input.curve.clone_for_evaluation()?,
            surface.clone_for_evaluation()?,
            None,
            0,
        )?);
        &surf_curve
    } else {
        input.curve
    };

    // set 1st and 2nd Edgeuse orientation
    let eu1_curve_orient = if eu1_in.orientation == eu1::orientation(b, cp_eu1)? {
        OrientType::Same
    } else {
        OrientType::Opposite
    };
    let eu2_curve_orient = if eu2_in.orientation == eu1::orientation(b, cp_eu2)? {
        OrientType::Same
    } else {
        OrientType::Opposite
    };

    // tolerance = sum of edgeuse and curve tolerances
    let xsect_tol = xsect_tol_3d_from_zones(
        k,
        max2(eu1_in.zone_tol_3d, eu2_in.zone_tol_3d),
        curve_zone_tol_3d,
    );

    // init edgeuse params at curve/edge intersection
    let mut new_eu1_param = eu1_in.param;
    let mut new_eu2_param = eu2_in.param;
    let mut new_curve_param = curve_param;
    let edge1 = eu_edge(b, cp_eu1, OP_SECTOR)?;
    let edge2 = eu_edge(b, cp_eu2, OP_SECTOR)?;
    let eu1_curve = edge_curve(b, edge1, OP_SECTOR)?.clone();
    let eu2_curve = edge_curve(b, edge2, OP_SECTOR)?.clone();
    let ivl_eu1 = b.edge(edge1)?.interval;
    let ivl_eu2 = b.edge(edge2)?.interval;

    // detect special case: all curves are lines
    let is_line = |c: &Curve| matches!(c.kind(), CurveKind::Line(_));
    let mut all_lines = is_line(input.curve) && is_line(&eu1_curve) && is_line(&eu2_curve);

    // note if 2 different edges are using the same curve (an edge owns its curve here)
    let single_curve_on_edges = false;

    // singularity points: project onto an averaged normal plane
    let mut projection_plane = Vec3::new(0.0, 0.0, 0.0);
    let mut do_projection = false;

    // when the crossing point is known to mark a surface Singularity
    if input.on_singularity {
        // Trivial case where only one edge comes into singularity
        // all results must be inside
        if eu1::radial(b, cp_eu1)? == Some(cp_eu2) {
            res.inside = true;
            return Ok(res);
        }

        // compute an average surface normal about this point and use that as the
        // reference point to project the binormals and tangents.
        do_projection = true;
        projection_plane = face_surface(b, f, OP_SECTOR)?.evaluate_normal_at_singularity(
            k,
            input.singularity_uv,
            curve_zone_tol_3d,
        )?;

        // Step off each curve by the tolerance/2.0
        new_eu1_param = step_off(
            k,
            &eu1_curve,
            &ivl_eu1,
            eu1_in.param,
            eu1_curve_orient,
            xsect_tol / 2.0,
            xsect_tol / 1000.0,
        )?
        .end_param;
        new_eu2_param = step_off(
            k,
            &eu2_curve,
            &ivl_eu2,
            eu2_in.param,
            eu2_curve_orient,
            xsect_tol / 2.0,
            xsect_tol / 1000.0,
        )?
        .end_param;
        new_curve_param = step_off(
            k,
            cp_curve,
            &curve_interval,
            curve_param,
            curve_orientation,
            xsect_tol / 2.0,
            xsect_tol / 1000.0,
        )?
        .end_param;
    } // end crossing point is a surface singularity point check

    // Locals for stepping
    let mut done = false;
    let mut inside = false;
    let mut count: u32 = 0;
    let mut step_off_distance = 0.0;
    let mut min_dist = crate::math::BIG_DOUBLE;
    let mut first_max_dist = crate::math::BIG_DOUBLE;
    let mut inside_last = false;
    let mut first_pnt1 = Vec3::UNDEF;

    // until the classification is complete
    while !done {
        // assume upcoming classification is good
        done = true;

        // get pEU1 pos, tang, and binorm
        let use_3d_only = !input.uv_space_okay; // was FALSE [B462]
        let bin1_eval = match evaluate_binormal(k, b, cp_eu1, new_eu1_param, use_3d_only) {
            Ok(v) => v,
            Err(e) if e.is_unported_or_cancelled() => return Err(e),
            Err(_) => {
                res.possible_problem = true;
                res.problem = ClassifyProblem::UnresolvedClassification;
                return Ok(res); // Note, SER would cause failure of an entire MergeCurveOnSurface().
            }
        };
        let pnt1 = bin1_eval.point;
        let mut bin1 = bin1_eval.binormal;
        let mut tan1 = bin1_eval.tangent;

        if count == 0 {
            first_pnt1 = pnt1;
        }
        // Note: use the passed-in EU orientation here, because EvaluateBinormal() has
        // already flipped tangent according to the EU's own orientation.
        if eu1_in.orientation == OrientType::Opposite {
            tan1 = -tan1;
        }
        let save_tan1 = tan1;

        // get pEU2 position and tangent
        let mut eu2_pv = pv(
            &eu2_curve.evaluate(k, new_eu2_param, 1, true, true)?,
            OP_SECTOR,
        )?;
        // Note: use the composite orientation here.
        if eu2_curve_orient == OrientType::Opposite {
            eu2_pv[1] = -eu2_pv[1];
        }
        let save_tan2 = eu2_pv[1];

        // get curve position and tangent
        let mut curve_pv = pv(
            &cp_curve.evaluate(k, new_curve_param, 1, true, true)?,
            OP_SECTOR,
        )?;
        if curve_orientation == OrientType::Opposite {
            curve_pv[1] = -curve_pv[1];
        }

        // Low work: if both binormals generally line up with each other, and they're
        // generally the same or opposite to the curve tangent, we can call it good.
        // [230227_crease]
        match evaluate_binormal(k, b, cp_eu2, new_eu2_param, use_3d_only) {
            Ok(bin2_eval) => {
                if curve_pv[1].unitize().is_ok() {
                    let dot1 = bin1.dot(curve_pv[1]);
                    let dot2 = bin2_eval.binormal.dot(curve_pv[1]);
                    if dot1 > 0.1 && dot2 > 0.1 {
                        res.inside = true;
                        return Ok(res);
                    }
                    if dot1 < -0.1 && dot2 < -0.1 {
                        res.inside = false;
                        return Ok(res);
                    }
                }
            }
            Err(e) if e.is_unported_or_cancelled() => return Err(e),
            Err(_) => {}
        }

        // Only use bAllLines optimization when all EndPoints are close together.
        if count == 0 {
            // let dFirstMaxDist = max distance between edgeuse and curve endPoints
            first_max_dist = max2(pnt1.distance(eu2_pv[0]), pnt1.distance(curve_pv[0]));

            // turn off optimization when endPoint tolerances are large
            if all_lines && first_max_dist > curve_zone_tol_3d / 1000.0 {
                all_lines = false;
            }
        } // end large endPoint tolerance check

        // when asked - project binormal and all tangents vectors onto single projection
        // plane
        if do_projection {
            tan1 = project(projection_plane, tan1);
            bin1 = project(projection_plane, bin1);
            eu2_pv[1] = project(projection_plane, eu2_pv[1]);
            curve_pv[1] = project(projection_plane, curve_pv[1]);

            tan1 = unitize_ser(tan1, OP_SECTOR)?;
            bin1 = unitize_ser(bin1, OP_SECTOR)?;
            eu2_pv[1] = unitize_ser(eu2_pv[1], OP_SECTOR)?;
            curve_pv[1] = unitize_ser(curve_pv[1], OP_SECTOR)?;
        } // end DoProjection check

        // after the first iteration - compute tangents with position differences.
        if count > 0 {
            // get EU1 tangent   = sPnt1      - sFirstPnt1
            // get EU2 tangent   = sPnt2      - sFirstPnt1
            // get Curve tangent = CurvePoint - sFirstPnt1
            tan1 = pnt1 - first_pnt1;
            eu2_pv[1] = eu2_pv[0] - first_pnt1;

            // let CurveTangent = ( sCurvePV[0] - sFirstPnt1 ) unless that vector opposes
            // the computed CurveTangent direction.
            let tmp_v = curve_pv[0] - first_pnt1;
            if tmp_v.dot(curve_pv[1]) > 0.0 {
                curve_pv[1] = tmp_v;
            }

            // Skip this case if any of the tangent vectors are zero length after
            // increasing the stepOffDistance
            if tan1.length_squared() < EFF_ZERO_SQ
                || eu2_pv[1].length_squared() < EFF_ZERO_SQ
                || curve_pv[1].length_squared() < EFF_ZERO_SQ
            {
                done = count >= MAX_STEP_OFF_ROUNDS;
                count += 1;
                step_off_distance = if count == 1 {
                    xsect_tol
                } else if count == 2 {
                    xsect_tol * 2.0
                } else {
                    4.0 * step_off_distance
                };
                continue;
            }

            // unitize the tangents
            tan1 = unitize_ser(tan1, OP_SECTOR)?;
            eu2_pv[1] = unitize_ser(eu2_pv[1], OP_SECTOR)?;
            curve_pv[1] = unitize_ser(curve_pv[1], OP_SECTOR)?;

            // when requested, project tangents to ProjectionPlane
            if do_projection {
                tan1 = project(projection_plane, tan1);
                eu2_pv[1] = project(projection_plane, eu2_pv[1]);
                curve_pv[1] = project(projection_plane, curve_pv[1]);

                tan1 = unitize_ser(tan1, OP_SECTOR)?;
                eu2_pv[1] = unitize_ser(eu2_pv[1], OP_SECTOR)?;
                curve_pv[1] = unitize_ser(curve_pv[1], OP_SECTOR)?;
            }

            // save min distance between EU1, EU2, and Curve sample points
            let diff1 = pnt1.distance(eu2_pv[0]);
            let diff2 = pnt1.distance(curve_pv[0]);
            let diff3 = eu2_pv[0].distance(curve_pv[0]);
            min_dist = min3(diff1, diff2, diff3);
        } // end after first iteration check

        // classify curve's tangent as in (or on) sector defined by EU1 and EU2 tangents
        inside = curve_pv[1].is_inside_sector(tan1, bin1, eu2_pv[1]);

        // when forced to high iteration classifications and they toggle - note a
        // possible problem
        if count > 0 && inside != inside_last {
            res.possible_problem = true;
            res.problem = if res.problem == ClassifyProblem::None {
                ClassifyProblem::ToggledClassification
            } else {
                ClassifyProblem::SeesawClassification
            };
        }
        inside_last = inside;

        // compute angles between tangent vectors
        //  when any tangent vectors are zero length - set all angles to zero
        let (ang_eu1_eu2, ang_eu1_curve, ang_eu2_curve) = if curve_pv[1].length_squared()
            > EFF_ZERO_SQ
            && eu2_pv[1].length_squared() > EFF_ZERO_SQ
            && tan1.length_squared() > EFF_ZERO_SQ
        {
            (
                angle_ser(tan1, eu2_pv[1], OP_SECTOR)?,
                angle_ser(tan1, curve_pv[1], OP_SECTOR)?,
                angle_ser(eu2_pv[1], curve_pv[1], OP_SECTOR)?,
            )
        } else {
            (0.0, 0.0, 0.0)
        };

        // If the sector is too small then we can't classify it as inside. Not upstream
        // (#10564): the sector runs from EU1's tangent towards its binormal up to EU2's, so two
        // tangents a hair apart bound either a sliver (EU2 leaning to the binormal's side) or
        // all the turn but one (leaning away: the material round the tip of a sketch's sliver
        // notch), which upstream's unsigned angle took for a sliver and read as outside from
        // every direction. Only a decisive lean away is the turn: against the binormal's part
        // square to EU1's tangent (after the first round the tangent is a secant, no longer
        // square to the binormal), the lean must pass the rounding floor and half the angle's
        // sine (for tangents in one plane it is the whole sine); collinear tangents, rounding
        // and tangents out of that plane keep upstream's reading.
        let reflex = match (tan1.unitize(), eu2_pv[1].unitize()) {
            (Ok(t1), Ok(t2)) => (bin1 - t1 * bin1.dot(t1)).unitize().is_ok_and(|square| {
                let lean = square.dot(t2);
                lean < -EFF_ZERO && lean < -0.5 * det::sin(ang_eu1_eu2)
            }),
            _ => false,
        };
        if ang_eu1_eu2 < EFF_ZERO_SQRT * 1000.0 && !reflex {
            inside = false;
        }

        // were mostly done - unless on the first pass, or if any of the angles between
        // tangents are less than 10 degrees, or if the dMinDist is less than tolerance
        let tol_factor = 20.0; // 2.0 is too small [B606 x-hatch] (But 50 is too big: prog_test)
        let ten_deg = 10.0 * PI / 180.0;
        let two_deg = 2.0 * PI / 180.0;
        if count == 0
            || ang_eu1_eu2 < ten_deg
            || ang_eu1_curve < ten_deg
            || ang_eu2_curve < ten_deg
            || min_dist < xsect_tol * tol_factor
        {
            // end criteria: after 2nd iteration, Sample Distances are large compared to
            // tolerance
            if min_dist > xsect_tol * tol_factor && count > 2 {
                break;
            }

            // end criteria: Sectoring a single edge with no small angles between edge
            // and curve or a large sector. Not upstream (#16877): after the first round the
            // tangents are secants from the crossing to the stepped-off points, and they
            // say which side the curve takes only once those points are more than the
            // intersection tolerance apart. Closer than that, a curve that runs a hair
            // inside a tangent edge (a line δ inside a circle it touches, δ below the
            // tolerance) turns its secant δ/s off the edge's, past 2° at a step of a
            // tolerance, and reads inside a face it only touches. The steps go on until the
            // samples part, as the sector test near tangency does (docs/booleans.md §4.2).
            if (cp_eu1 == cp_eu2
                || (count == 0
                    && first_max_dist < curve_zone_tol_3d / 1000.0
                    && is_between(ang_eu1_eu2, 178.0 * PI / 180.0, 182.0 * PI / 180.0)))
                && (count == 0 || min_dist > xsect_tol)
                && ang_eu1_eu2 > two_deg
                && ang_eu1_curve > two_deg
                && ang_eu2_curve > two_deg
            {
                // Edge Sectoring - use the latest values
                inside = curve_pv[1].is_inside_sector(tan1, bin1, eu2_pv[1]);
                break;
            }

            // end criteria: All Lines - always done
            if all_lines {
                break;
            }

            // prepare for another iteration
            count += 1;
            if count < MAX_STEP_OFF_ROUNDS {
                done = false;
            } else if !res.possible_problem {
                res.possible_problem = true;
                res.problem = ClassifyProblem::UnresolvedClassification;
            }

            // increase StepOffDistance
            step_off_distance = if count == 1 {
                xsect_tol
            } else if count == 2 {
                xsect_tol * 2.0
            } else {
                4.0 * step_off_distance
            };

            // compute dNewEU1Param for point StepOffDistance from EU1 end
            let s1 = step_off(
                k,
                &eu1_curve,
                &ivl_eu1,
                eu1_in.param,
                eu1_curve_orient,
                step_off_distance,
                xsect_tol / 1000.0,
            )?;
            new_eu1_param = s1.end_param;

            // if we run out of Edgeuse1 and angles are small
            if s1.clamped && (ang_eu1_eu2 < ten_deg || ang_eu1_curve < ten_deg) {
                // flag a possible problem - and quit using current classification
                res.possible_problem = true;
                res.problem = ClassifyProblem::ShortSectorEdgeuse1;
                done = true;
            }

            // compute dNewEU2Param for point StepOffDistance from EU2 end
            let s2 = step_off(
                k,
                &eu2_curve,
                &ivl_eu2,
                eu2_in.param,
                eu2_curve_orient,
                step_off_distance,
                xsect_tol / 1000.0,
            )?;
            new_eu2_param = s2.end_param;

            // if we run out of Edgeuse2 and angles are small
            if s2.clamped && (ang_eu1_eu2 < ten_deg || ang_eu2_curve < ten_deg) {
                res.possible_problem = true;
                res.problem = ClassifyProblem::ShortSectorEdgeuse2;
                done = true;
            }

            // compute dNewCurveParam for point StepOffDistance from Curve end
            let sc = step_off(
                k,
                cp_curve,
                &curve_interval,
                curve_param,
                curve_orientation,
                step_off_distance,
                xsect_tol / 1000.0,
            )?;
            new_curve_param = sc.end_param;

            // if we run out of Curve
            if sc.clamped {
                res.possible_problem = true;
                res.problem = ClassifyProblem::ShortInterval;
                done = true;
            }
        } // end first case, small tangent angle, or small sample point distance check

        // This should catch the case where we have a discontinuous curve with a large
        // angle between the segments.
        if single_curve_on_edges
            && save_tan1.length_squared() > EFF_ZERO_SQ
            && save_tan2.length_squared() > EFF_ZERO_SQ
        {
            let tan_ang = angle_ser(save_tan1, save_tan2, OP_SECTOR)?;
            if tan_ang < deg2rad(120.0) {
                inside = curve_pv[1].dot(bin1) > 0.0;
                break;
            }
        }
    } // end while !bDone

    // set output
    res.inside = inside;

    // under normal operation - all done
    if !res.possible_problem || !input.uv_space_okay {
        // SmLoop::ContainsUVPoint() requires uv trim curves.
        return Ok(res);
    }

    //====================================
    // PART 2: When there might be a problem: get a uv point slightly into the curve
    // (start at 2*tol and move along), then use SmLoop::ContainsUVPoint().

    // Do not use this next classification approach when either edge is connected
    // multiply to the face
    if topo_edge::number_face_occurances(b, edge1, Some(f))? != 1
        || topo_edge::number_face_occurances(b, edge2, Some(f))? != 1
    {
        // live with the current classification - don't classify against the loop
        return Ok(res);
    }

    // Get a point on the curve close to the vertex, and classify its uv surface
    // parameter against the Loop. Start very near the vertex and move away, until a
    // good classification is found.
    let curve_pv = pv(
        &cp_curve.evaluate(k, curve_param, 1, true, true)?,
        OP_SECTOR,
    )?;
    let deriv_len = curve_pv[1].length();

    let mut step_off_dist = 2.0 * xsect_tol;
    let mut curve_step_off_param;

    // Get the uv of the vertexuse, to use as a guess for dropping to the curve-offset
    // point.
    let vtxuse = if eu1_in.orientation == OrientType::Same {
        eu1::vertexuse(b, cp_eu1)?
    } else if eu2_in.orientation == OrientType::Same {
        eu1::vertexuse(b, cp_eu2)?
    } else {
        let mate = eu1::mate(b, cp_eu1)?.ok_or_else(|| null(OP_SECTOR, "edge use without mate"))?;
        eu1::vertexuse(b, mate)?
    }
    .ok_or_else(|| null(OP_SECTOR, "edge use without vertex use"))?;

    let mut guess_uv = match vertexuse::compute_uv_point(k, b, vtxuse, true) {
        Ok(uv) => uv,
        Err(e) if e.is_unported_or_cancelled() => return Err(e),
        Err(_) => return Ok(res), // just revert to old behavior.
    };

    // Not upstream (tangency-labs/solidcraft#22578): the loop says whether a point lies in
    // the face, not in which of its sectors at the vertex. Where the face meets the vertex in
    // more than one sector at different UV points (the vertex where its seam ends on its
    // boundary, a period apart), a point the loop holds is in this sector only when it lies
    // nearer this vertex use's UV point than every other's; nearer another's, it is in that
    // sector. Read by the loop alone, the first sector tried took any curve into the face: a
    // curve leaving a cone's seam vertex along its rim was put into the cusp between the rim
    // and the curve leaving the other way, and the face piece the two curves cut off took the
    // rim with it. With two sectors at one UV point the loop cannot tell them apart, and the
    // sector's own reading stands.
    let sector_uv = guess_uv;
    let others = if cp_eu1 == cp_eu2 {
        Vec::new()
    } else {
        match other_sector_uvs(k, b, vtxuse)? {
            Some(uvs) => uvs,
            None => return Ok(res),
        }
    };
    let own_reading = res;

    // Some surface info:
    let srf_domain = face_surface(b, f, OP_SECTOR)?.natural_uv_domain_with_nurb(k)?;
    let lu1 = eu1::loopuse(b, cp_eu1)?.ok_or_else(|| null(OP_SECTOR, "edge use not in a loop"))?;
    let loop1 = b
        .loopuse(lu1)?
        .loop_
        .ok_or_else(|| null(OP_SECTOR, "loop use without loop"))?;

    // Loop, moving out from the curve start point.
    done = false;
    let mut rounds: u32 = 0;
    let mut crv_pt = Vec3::UNDEF;
    while !done {
        rounds += 1;
        if rounds > MAX_UV_STEP_OFF_ROUNDS {
            return Err(null(
                OP_SECTOR,
                "UV step-off did not leave the curve interval",
            ));
        }

        // Step along the curve.
        if deriv_len > EFF_ZERO {
            let mut delta_t = step_off_dist / deriv_len;
            if curve_orientation == OrientType::Opposite {
                delta_t *= -1.0;
            }
            curve_step_off_param = curve_param + delta_t;

            if !curve_interval.contains_value(curve_step_off_param, 0.0) {
                done = true;
                curve_step_off_param = curve_interval.clamp_value(curve_step_off_param);
            }
        } else {
            // in case curve is singular at end.
            let s = step_off(
                k,
                cp_curve,
                &curve_interval,
                curve_param,
                curve_orientation,
                step_off_dist,
                xsect_tol / 1000.0,
            )?;
            curve_step_off_param = s.end_param;
            if s.clamped {
                done = true;
            }
        }

        // (status ignored upstream: the point keeps its last value)
        if let Some(p) = ignored(cp_curve.evaluate_point(k, curve_step_off_param))? {
            crv_pt = p;
        }

        // Get surface uv for the stepped-off curve point.
        let drop = match face_surface(b, f, OP_SECTOR)?
            .drop_point::<crate::surface::surface::p4::NoObject>(
                k,
                crv_pt,
                &srf_domain,
                &DropPointOptions {
                    guess_uv: Some(guess_uv),
                    ..DropPointOptions::default()
                },
            ) {
            Ok(d) => d,
            Err(e) if e.is_unported_or_cancelled() => return Err(e),
            Err(_) => return Ok(res), // just revert to old behavior.
        };
        let step_uv = drop.result_uv;

        // (Move the guess for the next step.)
        guess_uv = step_uv;

        // See if we can get a good reading from this uv position.
        let c = contains_uv_point(k, b, loop1, None, step_uv, xsect_tol)?;
        let mut cont = c.containment;

        // If it's inside, but the loop is backwards, that's really the outside.
        if cont == PointContainment::Inside && c.orientation == OrientType::Opposite {
            cont = PointContainment::Outside;
        }

        let mut reading = None;
        if cont == PointContainment::Inside && c.orientation == OrientType::Same {
            let own = step_uv.distance(sector_uv);
            let nearest_other = others
                .iter()
                .map(|uv| step_uv.distance(*uv))
                .fold(f64::INFINITY, f64::min);
            if nearest_other == own {
                return Ok(own_reading);
            }
            reading = Some(own < nearest_other);
        } else if cont == PointContainment::Outside {
            // The face lies on the left of its loops, so a point that a hole (an inner
            // loop measured clockwise) does not wind around is in the face, provided
            // the outer loop winds it and no other hole does
            // ([`holds_point_beside_hole`]). `ContainsUVPoint` gives such a point no
            // orientation, and upstream takes it for outside the face, so a curve
            // leaving a vertex of a hole into the face was classified out of it. Every
            // other reading keeps upstream's: outside. (`compute_loop_orientation` runs
            // once per such reading.)
            // (A loop whose place in the face cannot be read is taken for the outer.)
            let mut held = false;
            let inner = matches!(loopuse::is_outer_loop(b, loop1), Ok(false));
            if c.orientation != OrientType::Opposite && inner {
                let loop_orientation = match crate::topology::face::p3::compute_loop_orientation(
                    k, b, f, loop1, None, false,
                ) {
                    Ok(o) => o,
                    Err(e) if e.is_unported_or_cancelled() => return Err(e),
                    Err(_) => OrientType::Unknown,
                };
                held = loop_orientation == OrientType::Opposite
                    && match holds_point_beside_hole(k, b, f, loop1, step_uv, xsect_tol) {
                        Ok(h) => h,
                        Err(e) if e.is_unported_or_cancelled() => return Err(e),
                        Err(_) => false,
                    };
            }
            reading = Some(held);
        }

        // Not upstream (#21178): `ContainsUVPoint` resolves an edge only to its own tolerance,
        // so a side read within the curve's intersection tolerance of an edge proves nothing.
        if let Some(inside) = reading {
            res.inside = inside;
            if !lies_on(k, &eu1_curve, &ivl_eu1, crv_pt, xsect_tol)?
                && !lies_on(k, &eu2_curve, &ivl_eu2, crv_pt, xsect_tol)?
            {
                res.possible_problem = false;
                res.problem = ClassifyProblem::None;
                return Ok(res);
            }
        }

        // Otherwise, try again with a bigger stepoff.
        step_off_dist *= 2.0;
    } // end while stepping along curve.

    Ok(res)
}

#[cfg(test)]
#[path = "p3_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
