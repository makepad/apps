//! Public closest-point, boundary, bounding-box and classification queries.
//!
//! Upstream: `source/SM_API/src/SmApiQueries.cpp`, `source/SM_API/inc/SmApiQueries.h`,
//! `source/SMLib/src/SmSolutionArray.cpp` (solution point extraction).
//!
//! | Rust | Upstream |
//! |------|----------|
//! | [`curve_closest_point`], [`curve_closest_point_all`] | `SmApiCurveClosestPoint`, `SmApiCurveClosestPointAll` |
//! | [`surface_closest_point`] | `SmApiSurfaceClosestPoint` |
//! | [`get_closest_point`], [`brep_closest_point`], [`brep_closest_point_all`] | `SmApiGetClosestPoint`, `SmApiBrepClosestPoint`, `SmApiBrepClosestPointAll` |
//! | [`brep_relationship`], [`brep_distance`] | `SmApiBrepRelationship`, `SmApiBrepDistance` |
//! | [`brep_relationship_solve`], [`brep_relationship_classify`] | the solve and the classification of `SmApiBrepRelationship` |
//! | [`get_edges`], [`get_faces`], [`find_edge`], [`find_faces`] | `SmApiGetEdges`, `SmApiGetFaces`, `SmApiFindEdge`, `SmApiFindFaces` |
//! | [`face_get_boundary_loops`] | `SmApiFaceGetBoundaryLoops` |
//! | [`brep_is_manifold_solid`], [`brep_bounding_box`] | `SmApiBrepIsManifoldSolid`, `SmApiBrepBoundingBox` |
//! | [`brep_material_census`] | `SmApiBrepMaterialCensus` |
//! | [`face_bounding_box`], [`face_internal_point`], [`face_classify_uv`], [`face_closest_point`], [`face_closest_point_in_shape`] | `SmApiFaceBoundingBox`, `SmApiFaceInternalPoint`, `SmApiFaceClassifyUV`, `SmApiFaceClosestPoint` |
//! | [`edge_bounding_box`], [`edge_closest_point`], [`edge_parameter_range`], [`edge_classify_parameter`], [`edge_tangent`] | `SmApiEdgeBoundingBox`, `SmApiEdgeClosestPoint`, `SmApiEdgeParameterRange`, `SmApiEdgeClassifyParameter`, `SmApiEdgeTangent` |
//! | [`vertex_get_point`] | `SmApiVertexGetPoint` |
//! | [`edge_plane_crossings`] | not upstream: where an edge, over its own interval, meets a plane |
//! | [`edge_crossing_on_face`] | not upstream: where a curve meets an edge, solved on one of the edge's faces |
//! | [`vertex_on_edge`] | not upstream: whether a vertex lies on an edge within the two's tolerances |
//! | [`closest_to_members`], [`edge_curve_copy`] | not upstream: `ShapeCurveSolve`/`ShapePointSolve` minimum of a curve or point against faces and edges |
//! | [`closest_between_faces`] | not upstream: selected-shape minimum on trimmed faces and their boundaries |
//! | [`point_distance`], [`vertex_distance`], [`edge_face_gap_samples`], [`edgeuse_face_frame`] | not upstream: certified distances (the last on `SmCrvSrfGapFunction`'s samples) |
//! | [`FacePointCandidates`] | not upstream: cached kernel face boxes for narrowing point queries |
//! | [`face_normal_at_point`], [`face_parameters_at_point`], [`face_normal_at_uv`], [`face_normal_at_clamped_uv`], [`face_normal_at_vertex`] | not upstream: trimmed-face membership and the normal in the chosen use's sense |
//! | [`box_max_distance_to_point`] | not upstream: [`Extent3d::max_distance_to_point`] of a box given by two corners |
//! | `count_contained_samples`, `edge_piece_points`, `point_in_solid`, `target_curve_crossings` (private) | `sm_CountContainedSamples`, `sm_PointInSolid`, its `BrepCurveSolve` |
//! | `solution_point` (private) | `SmSolution::GetPoint` |
//!
//! Deviations: typed references/ids replace nullable pointers; results replace
//! output parameters (including append-only arrays), so errors expose no partial
//! arrays. Callers supply the Kernel and topology-solver object adapter/cache (an
//! adapter holding the B-reps mutably calls the split relationship and face
//! closest-point steps, so the solve can make face caches on them);
//! handles retain the caller's identity. Missing topology queries return Unported
//! at the call site. Solution point extraction retains upstream's zero parameter
//! advance for a preceding Surface and ignores ordinary evaluation errors (the
//! output stays undefined); Unported errors still propagate. The containment tests of
//! [`brep_relationship`] (`sm_PointInSolid`, `sm_CountContainedSamples`) classify on a
//! private copy of each target ([`BrepClassifier::of_brep`], keyed by the target's
//! recorded naming scheme and proven owner keys); `sm_CountContainedSamples`'
//! `SmApiFaceInternalPoint` of each sample face runs on a copy of the sample B-rep
//! (borrowed next to the target), and its `BrepCurveSolve` of each sample edge runs
//! through the caller's objects on the edge curves of the sample's curve tree (so in
//! that tree's order, which only the counts read), while the public
//! [`face_internal_point`] works on its B-rep in place. No new recursion or allocation from
//! serialized counts.

use crate::curve::curve::p1::GlobalPointSolveOptions;
use crate::curve::curve::p2::BSPLINE_CURVE_TYPE;
use crate::curve::curve::Curve;
use crate::error::query::QueryFailure;
use crate::error::{ignored, EntityRef, Result, SolidError};
use crate::geom::attribute::ObjectKey;
use crate::geom::extent1d::Extent1d;
use crate::geom::extent2d::Extent2d;
use crate::geom::extent3d::Extent3d;
use crate::geom::geom_utility::p1::{
    circle_coplanar_circle_intersect_in_contact, segment_point_distance, CircleCircle,
};
use crate::geom::geom_utility::p2::segment_segment_intersect;
use crate::geom::global_solver::{SolutionRequested, SolverOperation};
use crate::geom::object::{BrepStore, FaceKey, ObjectRef, Shape, ShapeMember};
use crate::geom::solution_array::{
    ObjectKind, Solution, SolutionArray, SolutionObject, SolutionType,
};
use crate::geom::tol::{context_xsect_tol_3d, SmallTopoType};
use crate::geom::tools::{self, EdgePick};
use crate::heal::gap::GapFunction;
use crate::intersect::point_class::{PointClassType, PointClassification};
use crate::intersect::topology_solver::p1::{CurveRef, TopologyObjects, TopologySolver};
use crate::intersect::topology_solver::p2::TopologySolveOptions;
use crate::kernel::Kernel;
use crate::math::{Point2, Point3, Vec2, Vec3, EFF_ZERO};
use crate::nurbs::b_spline_curve::BoundingBoxRequest;
use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
use crate::nurbs::math::MODEL_TOL;
use crate::query::brep::BrepClassifier;
use crate::query::brep::{self as qbrep, BoundingBoxOptions, LazyBrep};
use crate::query::normal::{certify as certify_normal, Sense, UnitVector};
use crate::surface::surface::p1::zone_tol_3d;
use crate::surface::surface::p4::NoObject;
use crate::surface::surface::p5::DropPointOptions;
use crate::surface::surface::Surface;
use crate::topology::brep_cache::CacheObject;
use crate::topology::edgeuse::p3::{evaluate_binormal, evaluate_binormal_in, BinormalOptions};
use crate::topology::{
    edge, edgeuse::p1 as eu, face::p2 as face, Brep, BrepId, EdgeId, EdgeuseId, FaceId, FaceuseId,
    VertexId,
};

const OP: &str = "query::api_queries";

/// A closest spatial point and its upstream (unsquared) solution distance.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClosestPoint {
    /// Point on the queried entity.
    pub point: Point3,
    /// Distance supplied by the solver.
    pub distance: f64,
}

/// A closest curve point with its parameter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CurveClosestPoint {
    /// Spatial result.
    pub closest: ClosestPoint,
    /// Curve parameter.
    pub parameter: f64,
}

/// One spatial point and all returned UV representations of that point.
#[derive(Debug, Clone, PartialEq)]
pub struct SurfaceClosestPoint {
    /// Spatial result.
    pub closest: ClosestPoint,
    /// UVs in solver order, including seam representations.
    pub uvs: Vec<Point2>,
}

#[derive(Clone, Copy, PartialEq)]
struct CurveHandle(u8, Option<Extent1d>);
impl SolutionObject for CurveHandle {
    fn kind(&self) -> ObjectKind {
        ObjectKind::Curve
    }
    fn natural_interval(&self) -> Option<Extent1d> {
        self.1
    }
}

fn curve_solutions(
    k: &Kernel,
    curve: &Curve,
    point: Point3,
    requested: SolutionRequested,
) -> Result<SolutionArray<CurveHandle>> {
    curve.global_point_solve(
        k,
        &curve.natural_interval(),
        SolverOperation::Minimize,
        point,
        crate::geom::tol::ZONE_TOL_3D,
        requested,
        &GlobalPointSolveOptions {
            handle: Some(CurveHandle(0, Some(curve.natural_interval()))),
            analytic_handle: Some(CurveHandle(1, None)),
            ..GlobalPointSolveOptions::default()
        },
    )
}

fn curve_result<O: Copy>(
    k: &Kernel,
    curve: &Curve,
    solution: &Solution<O>,
) -> Result<CurveClosestPoint> {
    let parameter = solution.start.param(0)?;
    let point = curve.evaluate_point(k, parameter)?;
    Ok(CurveClosestPoint {
        closest: ClosestPoint {
            point,
            distance: solution.start.solution_value,
        },
        parameter,
    })
}

/// Closest point on the curve's natural interval (`SmApiCurveClosestPoint`).
/// Solver and evaluation errors propagate; an empty solution set returns `SM_ERR`.
pub fn curve_closest_point(k: &Kernel, curve: &Curve, point: Point3) -> Result<CurveClosestPoint> {
    let solutions = curve_solutions(k, curve, point, SolutionRequested::Single)?;
    curve_result(
        k,
        curve,
        solutions
            .as_slice()
            .first()
            .ok_or_else(|| SolidError::query(OP, QueryFailure::NoClosestPoint))?,
    )
}

/// All closest curve solutions, retaining solver order (`SmApiCurveClosestPointAll`).
/// An empty solution set or an evaluation failure returns an error.
pub fn curve_closest_point_all(
    k: &Kernel,
    curve: &Curve,
    point: Point3,
) -> Result<Vec<CurveClosestPoint>> {
    let solutions = curve_solutions(k, curve, point, SolutionRequested::All)?;
    if solutions.is_empty() {
        return Err(SolidError::query(OP, QueryFailure::NoClosestPoint));
    }
    solutions
        .as_slice()
        .iter()
        .map(|s| curve_result(k, curve, s))
        .collect()
}

/// Closest surface point and UV representations (`SmApiSurfaceClosestPoint`).
/// Strictly smaller distance replaces the selected solution; failed secondary
/// evaluations are ignored. UVs must evaluate within the surface zone tolerance.
pub fn surface_closest_point(
    k: &Kernel,
    surface: &Surface,
    point: Point3,
) -> Result<SurfaceClosestPoint> {
    let drop = surface.drop_point::<NoObject>(
        k,
        point,
        &surface.natural_uv_domain_with_nurb(k)?,
        &DropPointOptions {
            want_solutions: true,
            ..DropPointOptions::default()
        },
    )?;
    let (true, Some(mut best)) = (drop.success, drop.solutions.as_slice().first()) else {
        return Err(SolidError::query(OP, QueryFailure::NoClosestPoint));
    };
    let tolerance = zone_tol_3d(k, surface)?;
    for solution in drop.solutions.as_slice().iter().skip(1) {
        if solution.start.solution_value < best.start.solution_value {
            best = solution;
        }
    }
    let selected = Point2::new(best.start.param(0)?, best.start.param(1)?);
    let point = surface.evaluate_point(k, selected)?;
    let mut uvs = Vec::new();
    for solution in drop.solutions.as_slice() {
        let uv = Point2::new(solution.start.param(0)?, solution.start.param(1)?);
        if let Some(candidate) = ignored(surface.evaluate_point(k, uv))? {
            if candidate.closer_than(tolerance, point) {
                uvs.push(uv);
            }
        }
    }
    if uvs.is_empty() {
        return Err(SolidError::query(OP, QueryFailure::Defect { why: "the best solution's own parameters evaluate to the selected point, so at least they are within the zone tolerance of it" }));
    }
    Ok(SurfaceClosestPoint {
        closest: ClosestPoint {
            point,
            distance: best.start.solution_value,
        },
        uvs,
    })
}

fn solve_options(_k: &Kernel, requested: SolutionRequested) -> TopologySolveOptions<'static> {
    TopologySolveOptions {
        operation: SolverOperation::Minimize,
        requested,
        tolerance_3d: crate::geom::tol::ZONE_TOL_3D,
        best_answer_so_far_sq: 1.0e20 * 1.0e20,
        opt_vectors: &[],
    }
}

/// The point of `object` in `solution`, its parameters starting at `parameter` (the vertex's own
/// point, the curve's or edge's at one parameter, the surface's or face's at two): the step of
/// [`solution_point`] at its object.
fn object_point<O: SolutionObject>(
    k: &Kernel,
    objects: &dyn TopologyObjects<O>,
    object: O,
    solution: &Solution<O>,
    parameter: usize,
) -> Result<Point3> {
    let kind = object.kind();
    if kind == ObjectKind::Vertex {
        return objects.vertex_point(object);
    }
    if matches!(kind, ObjectKind::Curve | ObjectKind::Edge) {
        let curve = if kind == ObjectKind::Edge {
            objects
                .edge_curve(object)?
                .ok_or_else(|| SolidError::query(OP, QueryFailure::EdgeWithoutCurve))?
        } else {
            object
        };
        return Ok(ignored(
            objects
                .curve(curve)?
                .evaluate_point(k, solution.start.param(parameter)?),
        )?
        .unwrap_or(Point3::UNDEF));
    }
    if matches!(kind, ObjectKind::Surface | ObjectKind::Face) {
        let surface = if kind == ObjectKind::Face {
            objects.face_surface(object)?
        } else {
            object
        };
        return Ok(ignored(objects.surface(surface)?.evaluate_point(
            k,
            Point2::new(
                solution.start.param(parameter)?,
                solution.start.param(parameter + 1)?,
            ),
        ))?
        .unwrap_or(Point3::UNDEF));
    }
    Err(SolidError::query(OP, QueryFailure::UnsupportedObjectKind))
}

// SmSolution::GetPoint using the same caller-owned geometry adapter as the solver.
fn solution_point<O: SolutionObject>(
    k: &Kernel,
    objects: &dyn TopologyObjects<O>,
    solution: &Solution<O>,
    index: usize,
) -> Result<Point3> {
    let mut parameter = 0;
    for (i, object) in solution
        .objects
        .iter()
        .take(solution.num_objects)
        .enumerate()
    {
        let object =
            object.ok_or_else(|| crate::error::Failure::new(OP, QueryFailure::Defect { why: "the topology solver fills each of the first num_objects object slots of a solution it returns (a solution a caller hands brep_relationship_classify reaches here only under ignored)" }).with_status(crate::error::SM_ERR_NULL_POINTER).into_error())?;
        let kind = object.kind();
        if i == index {
            return object_point(k, objects, object, solution, parameter);
        }
        parameter += match kind {
            ObjectKind::Curve | ObjectKind::Edge => 1,
            ObjectKind::Face => 2,
            _ => 0,
        };
    }
    Err(SolidError::query(OP, QueryFailure::Defect { why: "a solution the topology solver returns names one object per B-rep, face set or probe it was solved on, and every caller asks for the index of one of them (a solution a caller hands brep_relationship_classify reaches here only under ignored)" }))
}

/// Closest point on a B-rep (`SmApiGetClosestPoint`); the adapter supplies its cache.
/// Solver errors, point-extraction failures and empty solution sets propagate.
pub fn get_closest_point<O: SolutionObject>(
    k: &Kernel,
    objects: &dyn TopologyObjects<O>,
    brep: O,
    point: Point3,
) -> Result<ClosestPoint> {
    brep_closest_point(k, objects, brep, point)
}

/// Single closest B-rep point (`SmApiBrepClosestPoint`).
/// Errors are those of `BrepPointSolve` and solution point extraction.
pub fn brep_closest_point<O: SolutionObject>(
    k: &Kernel,
    objects: &dyn TopologyObjects<O>,
    brep: O,
    point: Point3,
) -> Result<ClosestPoint> {
    let solutions = TopologySolver::brep_point_solve(
        k,
        objects,
        Some(brep),
        point,
        solve_options(k, SolutionRequested::Single),
    )?;
    let solution = solutions
        .as_slice()
        .first()
        .ok_or_else(|| SolidError::query(OP, QueryFailure::NoClosestPoint))?;
    Ok(ClosestPoint {
        point: solution_point(k, objects, solution, 0)?,
        distance: solution.start.solution_value,
    })
}

/// All closest B-rep points in solver order (`SmApiBrepClosestPointAll`).
/// An empty solution set is `SM_ERR`; extraction failures propagate.
pub fn brep_closest_point_all<O: SolutionObject>(
    k: &Kernel,
    objects: &dyn TopologyObjects<O>,
    brep: O,
    point: Point3,
) -> Result<Vec<ClosestPoint>> {
    let solutions = TopologySolver::brep_point_solve(
        k,
        objects,
        Some(brep),
        point,
        solve_options(k, SolutionRequested::All),
    )?;
    if solutions.is_empty() {
        return Err(SolidError::query(OP, QueryFailure::NoClosestPoint));
    }
    solutions
        .as_slice()
        .iter()
        .map(|s| {
            Ok(ClosestPoint {
                point: solution_point(k, objects, s, 0)?,
                distance: s.start.solution_value,
            })
        })
        .collect()
}

/// B-rep arena and its handle in the caller's topology-solver adapter.
#[derive(Clone, Copy)]
pub struct BrepRef<'a, O> {
    /// Exact topology.
    pub brep: &'a Brep,
    /// Adapter handle.
    pub handle: O,
}

/// Relationship code and boundary distance (`SmApiBrepRelationship`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BrepRelationship {
    /// 0 separate, 1 touching, 2 interpenetrating, 3 A contains B, 4 B contains A.
    pub relationship: i32,
    /// Boundary gap, or zero when within the sum of the B-rep tolerances.
    pub distance: f64,
}

/// A B-rep points are classified against (`pTarget`).
struct Target<'b>(BrepClassifier<'static, 'b>);

impl<'b> Target<'b> {
    fn new(brep: &'b Brep) -> Self {
        Self(BrepClassifier::of_brep(brep))
    }

    /// `pTarget->Point3DClassify(point, tolerance, flag, sPC)`: the point class and
    /// whether its object is a region that is not void (`pReg != NULL &&
    /// !pReg->IsVoid()`).
    fn classify(
        &mut self,
        k: &Kernel,
        point: Point3,
        tolerance: f64,
        flag: bool,
    ) -> Result<(PointClassType, bool)> {
        let pc = self.0.point_3d_classify(k, point, tolerance, flag)?;
        let material = match pc.object() {
            Some(EntityRef::Region(r)) => self.0.brep().region(r)?.is_void() == 0,
            _ => false,
        };
        Ok((pc.point_class(), material))
    }
}

/// `sm_PointInSolid`: whether `point` classifies to a material region of `target`
/// (a failing classification is `false`).
fn point_in_solid(
    k: &Kernel,
    target: &mut Target<'_>,
    point: Point3,
    tolerance: f64,
) -> Result<bool> {
    Ok(ignored(target.classify(k, point, tolerance, false))?
        .is_some_and(|(class, material)| class == PointClassType::Region && material))
}

fn brep_vertices(brep: &Brep) -> Result<Vec<VertexId>> {
    crate::topology::brep::p1::vertices(brep, None)
}

/// `SmTopologySolver::BrepCurveSolve(pTarget, curve, interval, SM_SO_INTERSECT,
/// SM_SR_ALL, tolerance, SM_BIG_DOUBLE, NULL)` through the caller's objects: every
/// solution's start parameter, and its end parameter for a range of values, in solution
/// order.
fn target_curve_crossings<O: SolutionObject>(
    k: &Kernel,
    objects: &dyn TopologyObjects<O>,
    target: O,
    curve: CurveRef<'_, O>,
    interval: &Extent1d,
    tolerance: f64,
) -> Result<Vec<f64>> {
    let solutions = TopologySolver::brep_curve_solve(
        k,
        objects,
        Some(target),
        curve,
        interval,
        TopologySolveOptions {
            operation: SolverOperation::Intersect,
            requested: SolutionRequested::All,
            tolerance_3d: tolerance,
            best_answer_so_far_sq: crate::math::BIG_DOUBLE,
            opt_vectors: &[],
        },
    )?;
    let mut params = Vec::new();
    for solution in solutions.as_slice() {
        params.push(solution.start.param(0)?);
        if solution.solution_type == SolutionType::RangeOfValues {
            params.push(solution.end.param(0)?);
        }
    }
    Ok(params)
}

/// One point on each piece of each edge of `sample` between its crossings of
/// `target`'s boundary (`sm_CountContainedSamples`' edge loop over `GetEdges`). The edges
/// come from the sample's curve tree (one object per edge curve; edges without a curve
/// are skipped, as upstream), so their order is the tree's: only the inside/outside
/// counts of the points are used.
fn edge_piece_points<O: SolutionObject>(
    k: &Kernel,
    objects: &dyn TopologyObjects<O>,
    sample: O,
    target: O,
    tolerance: f64,
) -> Result<Vec<Point3>> {
    let mut curve_objects: Vec<O> = Vec::new();
    {
        let trees = objects.brep_trees(sample)?;
        for item in trees.curves.object_list()? {
            if let Some(o) = trees.curves.list(item)?.object {
                if !curve_objects.contains(&o) {
                    curve_objects.push(o);
                }
            }
        }
    }
    let mut points = Vec::new();
    for handle in curve_objects {
        let Some(edge) = objects.curve_edge(handle)? else {
            continue;
        };
        let interval = objects.edge_interval(edge)?;
        let curve = objects.curve(handle)?;
        let mut params = vec![interval.min()];
        if let Some(crossings) = ignored(target_curve_crossings(
            k,
            objects,
            target,
            CurveRef { curve, handle },
            &interval,
            tolerance,
        ))? {
            params.extend(crossings);
        }
        params.push(interval.max());
        params.sort_by(f64::total_cmp);
        for pair in params.windows(2) {
            let &[a, b] = pair else {
                continue;
            };
            if b - a <= EFF_ZERO * (1.0 + interval.length()) {
                continue;
            }
            if let Some(mid) = ignored(curve.evaluate_point(k, 0.5 * (a + b)))? {
                points.push(mid);
            }
        }
    }
    Ok(points)
}

fn count_contained_samples<O: SolutionObject>(
    k: &Kernel,
    objects: &dyn TopologyObjects<O>,
    sample: &Brep,
    handles: [O; 2],
    target: &mut Target<'_>,
    tolerance: f64,
) -> Result<(usize, usize)> {
    let [sample_handle, target_handle] = handles;
    let mut points = Vec::new();
    for vertex in brep_vertices(sample)? {
        points.push(sample.vertex(vertex)?.point);
    }
    for face in brep_faces(sample)? {
        // SmApiFaceInternalPoint on a sample borrowed next to the classified target: on a
        // copy of the sample (module Deviations)
        if let Some(point) = ignored(face::calculate_an_internal_point_snapshot(k, sample, face))? {
            points.push(point);
        }
    }

    // One point on each piece of each edge between its crossings of the target's
    // boundary: each piece is wholly inside or outside the target.
    points.extend(edge_piece_points(
        k,
        objects,
        sample_handle,
        target_handle,
        tolerance,
    )?);

    let (mut inside, mut outside) = (0, 0);
    for point in points {
        if let Some((class, material)) = ignored(target.classify(k, point, tolerance, true))? {
            match class {
                PointClassType::Region => {
                    if material {
                        inside += 1;
                    } else {
                        outside += 1;
                    }
                }
                PointClassType::Unknown => outside += 1,
                _ => {}
            }
        }
    }
    Ok((inside, outside))
}

/// Boundary distance followed by containment/touching classification.
/// Missing point-classification/list dependencies return `Unported` rather than
/// being swallowed by upstream's ignored ordinary classification statuses.
pub fn brep_relationship<O: SolutionObject>(
    k: &Kernel,
    objects: &dyn TopologyObjects<O>,
    a: BrepRef<'_, O>,
    b: BrepRef<'_, O>,
) -> Result<BrepRelationship> {
    let solution = brep_relationship_solve(k, objects, a.handle, b.handle)?;
    brep_relationship_classify(k, objects, &solution, [a.handle, b.handle], a.brep, b.brep)
}

/// The boundary distance solve of [`brep_relationship`] (`BrepBrepSolve`, single
/// solution) on the B-reps behind `a` and `b`. A caller whose `objects` hold the
/// B-reps mutably (face caches made on demand) runs it, then
/// [`brep_relationship_classify`] on the B-reps.
///
/// # Errors
///
/// Those of the solver; `SM_ERR` without a solution.
pub fn brep_relationship_solve<O: SolutionObject>(
    k: &Kernel,
    objects: &dyn TopologyObjects<O>,
    a: O,
    b: O,
) -> Result<Solution<O>> {
    let solutions = TopologySolver::brep_brep_solve(
        k,
        objects,
        Some(a),
        Some(b),
        solve_options(k, SolutionRequested::Single),
    )?;
    solutions
        .as_slice()
        .first()
        .copied()
        .ok_or_else(|| SolidError::query(OP, QueryFailure::NoClosestPoint))
}

/// The containment and touching classification of [`brep_relationship`] after its
/// solve ([`brep_relationship_solve`]), `brep_a` and `brep_b` being the B-reps the
/// solution's objects name and `handles` their handles in `objects` (the edge-piece
/// samples solve each sample edge against the other B-rep through them).
///
/// # Errors
///
/// Those of the solution points and the point classifications.
pub fn brep_relationship_classify<O: SolutionObject>(
    k: &Kernel,
    objects: &dyn TopologyObjects<O>,
    solution: &Solution<O>,
    handles: [O; 2],
    brep_a: &Brep,
    brep_b: &Brep,
) -> Result<BrepRelationship> {
    let [ha, hb] = handles;
    let a = BrepRef {
        brep: brep_a,
        handle: (),
    };
    let b = BrepRef {
        brep: brep_b,
        handle: (),
    };
    let distance = solution.start.solution_value;
    let tolerance = crate::geom::tol::context_zone_tol_3d(k, None, SmallTopoType::NormalSize);
    let (mut target_a, mut target_b) = (Target::new(a.brep), Target::new(b.brep));
    if distance > a.brep.tolerance() + b.brep.tolerance() {
        let pa = ignored(solution_point(k, objects, solution, 0))?;
        let pb = if pa.is_some() {
            ignored(solution_point(k, objects, solution, 1))?
        } else {
            None
        };
        let relationship = if let (Some(pa), Some(pb)) = (pa, pb) {
            let bin_a = point_in_solid(k, &mut target_a, pb, tolerance)?;
            let ain_b = point_in_solid(k, &mut target_b, pa, tolerance)?;
            if bin_a {
                3
            } else if ain_b {
                4
            } else {
                0
            }
        } else {
            let (bin, bout) =
                count_contained_samples(k, objects, b.brep, [hb, ha], &mut target_a, tolerance)?;
            let (ain, aout) =
                count_contained_samples(k, objects, a.brep, [ha, hb], &mut target_b, tolerance)?;
            if bin > 0 && bout == 0 {
                3
            } else if ain > 0 && aout == 0 {
                4
            } else {
                0
            }
        };
        Ok(BrepRelationship {
            relationship,
            distance,
        })
    } else {
        let (bin, _) =
            count_contained_samples(k, objects, b.brep, [hb, ha], &mut target_a, tolerance)?;
        let (ain, _) =
            count_contained_samples(k, objects, a.brep, [ha, hb], &mut target_b, tolerance)?;
        Ok(BrepRelationship {
            relationship: if bin > 0 || ain > 0 { 2 } else { 1 },
            distance: 0.0,
        })
    }
}

/// Boundary distance through the same relationship query (`SmApiBrepDistance`).
/// Containment/classification errors propagate, even though only distance is returned.
pub fn brep_distance<O: SolutionObject>(
    k: &Kernel,
    objects: &dyn TopologyObjects<O>,
    a: BrepRef<'_, O>,
    b: BrepRef<'_, O>,
) -> Result<f64> {
    Ok(brep_relationship(k, objects, a, b)?.distance)
}

fn brep_edges(brep: &Brep) -> Result<Vec<EdgeId>> {
    crate::topology::brep::p1::edges(brep, None)
}
fn brep_faces(brep: &Brep) -> Result<Vec<FaceId>> {
    crate::topology::brep::p1::faces(brep, None)
}

/// Exact B-rep edge list (`SmApiGetEdges`). Empty lists return `SM_ERR`.
/// Missing list traversal is `Unported`.
pub fn get_edges(brep: &Brep) -> Result<Vec<EdgeId>> {
    let edges = brep_edges(brep)?;
    if edges.is_empty() {
        return Err(SolidError::query(OP, QueryFailure::BrepWithoutEdges));
    }
    Ok(edges)
}

/// Exact B-rep face list (`SmApiGetFaces`). Empty lists return `SM_ERR`.
/// Missing list traversal is `Unported`.
pub fn get_faces(brep: &Brep) -> Result<Vec<FaceId>> {
    let faces = brep_faces(brep)?;
    if faces.is_empty() {
        return Err(SolidError::query(OP, QueryFailure::BrepWithoutFaces));
    }
    Ok(faces)
}

/// Flattened edges and orientations in upward face-use loop order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundaryLoops {
    /// Number of edge uses in each loop (including zero for a vertex loop).
    pub edge_counts: Vec<usize>,
    /// Edge of each edge use, retaining repeated edges.
    pub edges: Vec<EdgeId>,
    /// Same or opposite orientation of each edge use.
    pub orientations: Vec<OrientType>,
}

/// Upward boundary loops (`SmApiFaceGetBoundaryLoops`).
/// Missing face use/loops and invalid edge/orientation return `SM_ERR`.
pub fn face_get_boundary_loops(brep: &Brep, id: FaceId) -> Result<BoundaryLoops> {
    let mut result = BoundaryLoops {
        edge_counts: Vec::new(),
        edges: Vec::new(),
        orientations: Vec::new(),
    };
    let loops = if let Some(fu) = face::upward_faceuse(brep, id)? {
        eu::faceuse_loopuses(brep, fu, false, None)?
    } else {
        Vec::new()
    };
    if loops.is_empty() {
        return Err(SolidError::query(OP, QueryFailure::FaceWithoutLoops));
    }
    for lu in loops {
        let edges = eu::loopuse_edgeuses(brep, lu)?;
        result.edge_counts.push(edges.len());
        for edgeuse in edges {
            let edgeuse = brep.edgeuse(edgeuse)?;
            let edge = edgeuse
                .edge
                .ok_or_else(|| SolidError::query(OP, QueryFailure::EdgeuseWithoutEdge))?;
            if !matches!(edgeuse.orientation, OrientType::Same | OrientType::Opposite) {
                return Err(SolidError::query(OP, QueryFailure::EdgeuseOrientationUnset));
            }
            result.edges.push(edge);
            result.orientations.push(edgeuse.orientation);
        }
    }
    Ok(result)
}

/// Finds an edge index and parameter (`SmApiFindEdge`); missing match is `SM_ERR`.
pub fn find_edge(k: &Kernel, brep: &Brep, point: Point3) -> Result<EdgePick> {
    tools::find_edge(k, brep, point)?
        .ok_or_else(|| SolidError::query(OP, QueryFailure::NoEdgeAtPoint))
}

/// Finds a face (`SmApiFindFaces`); missing match is `SM_ERR`.
pub fn find_faces(
    k: &Kernel,
    brep: &mut Brep,
    id: BrepId,
    point: Point3,
    keys: &dyn Fn(CacheObject) -> ObjectRef,
    owners: &dyn Fn(ObjectRef) -> Option<ObjectRef>,
) -> Result<FaceId> {
    tools::find_face(k, brep, id, point, keys, owners)?
        .ok_or_else(|| SolidError::query(OP, QueryFailure::NoFaceAtPoint))
}

/// Manifold solid predicate (`SmApiBrepIsManifoldSolid`: `SmBrep::IsManifoldSolid`).
pub fn brep_is_manifold_solid(brep: &Brep) -> Result<bool> {
    crate::topology::brep::p2::is_manifold_solid(brep)
}

/// (Not upstream) Whether `brep` is closed and manifold: no shell vertex and only manifold
/// edges, [`brep_is_manifold_solid`] without its test that the regions number at least two.
pub fn brep_is_closed_manifold(brep: &Brep) -> Result<bool> {
    crate::topology::brep::p2::is_closed_manifold(brep)
}

/// Whether `brep` is a closed body whose solids touch only along edges or at vertices
/// (not upstream: the result test of a boolean of solids that may touch): at least two
/// regions, no shell vertex, and every edge closed, neither a wire nor bounding a face
/// on only one side: its edge uses come four to each face round it (two faces, each used
/// on both sides), so a count that is a positive multiple of four.
///
/// # Errors
///
/// Those of the topology queries.
pub fn brep_is_closed_touching_solids(brep: &Brep) -> Result<bool> {
    crate::topology::brep::p2::is_closed_where(brep, |b, e| {
        if edge::is_wire(b, e)? {
            return Ok(false);
        }
        let n = edge::edgeuses(b, e, None, None)?.len();
        // (a multiple of four: its two lowest bits clear)
        Ok(n >= 4 && n.trailing_zeros() >= 2)
    })
}

/// Counts a B-rep's material regions and enclosed void cavities
/// (`SmApiBrepMaterialCensus`), returned as `(solids, voids)`.
///
/// One walk of `SmBrep::GetRegions`: a region whose `IsVoid()` is nonzero (`TRUE` or
/// `UNSURE`) counts as a void unless it is the infinite region; any other region counts
/// as a solid. A null B-rep (`SM_ERR_INVALID_INPUT`) has no typed equivalent.
///
/// # Errors
///
/// A dangling region on the region list.
pub fn brep_material_census(brep: &Brep) -> Result<(usize, usize)> {
    let mut solids = 0usize;
    let mut voids = 0usize;
    for id in crate::topology::brep::p1::regions(brep, None)? {
        let region = brep.region(id)?;
        if region.is_void() != 0 {
            if !region.is_infinite_region(brep, id) {
                voids += 1;
            }
        } else {
            solids += 1;
        }
    }
    Ok((solids, voids))
}

/// Loose or tight B-rep box (`SmApiBrepBoundingBox`); missing queries are `Unported`.
pub fn brep_bounding_box(k: &Kernel, brep: &Brep, tight: bool) -> Result<Extent3d> {
    if tight {
        crate::query::brep::calculate_tight_bounding_box(k, brep)
    } else {
        qbrep::calculate_bounding_box(k, brep, BoundingBoxOptions::default())
    }
}

/// Loose or tight face box (`SmApiFaceBoundingBox`); missing queries are `Unported`.
pub fn face_bounding_box(k: &Kernel, brep: &Brep, face: FaceId, tight: bool) -> Result<Extent3d> {
    if tight {
        brep.face(face)?;
        return crate::query::face::p3::calculate_tight_bounding_box(k, brep, face);
    }
    crate::query::face::p1::calculate_bounding_box(k, brep, face, false)
}

/// Interior face point (`SmApiFaceInternalPoint`). The face's line classifications run
/// on `brep` in place, so the lazy edits upstream's `const` query makes (UV trim
/// curves, gap caches, tolerance growth) stay on it. Errors from the face query
/// propagate, including explicit deferrals of its unfinished dependencies.
pub fn face_internal_point(k: &Kernel, brep: &mut Brep, face: FaceId) -> Result<Point3> {
    face::calculate_an_internal_point(k, brep, face)
}

/// Trim-aware UV classification (`SmApiFaceClassifyUV`), preserving the face
/// classifier's vertex tests, loop containment and default classification tolerance.
pub fn face_classify_uv(
    k: &Kernel,
    brep: &mut Brep,
    face: FaceId,
    uv: Point2,
) -> Result<PointClassType> {
    let source_tolerance = brep.face(face)?.tolerance;
    let tolerance = crate::geom::tol::zone_tol3d(k, crate::geom::tol::USE_DEFAULT);
    let mut classification = PointClassification::new(tolerance);
    crate::query::face::p2::point_classify(
        k,
        brep,
        face,
        uv,
        &mut classification,
        crate::query::face::p2::PointClassifyOptions {
            src_zone_tol_3d: source_tolerance,
            use_uv_classification: true,
            ..crate::query::face::p2::PointClassifyOptions::default()
        },
    )?;
    Ok(classification.point_class())
}

/// Trim-aware closest point on one face (`SmApiFaceClosestPoint`), the face's B-rep
/// held in `breps`. Shape construction and solver errors propagate.
pub fn face_closest_point<O: SolutionObject>(
    k: &mut Kernel,
    breps: &dyn BrepStore,
    objects: &dyn TopologyObjects<O>,
    face: FaceKey,
    point: Point3,
) -> Result<ClosestPoint> {
    let shape = Shape::new(k, breps, &[], &[face], &[], &[])?;
    face_closest_point_in_shape(k, &shape, objects, face, point)
}

/// [`face_closest_point`] on the face's shape already made (`SmShape` of the face):
/// the solve may then read the face's B-rep through `objects` mutably (face caches
/// and UV trim curves made on demand).
///
/// # Errors
///
/// Those of the solver and of the solution point.
pub fn face_closest_point_in_shape<O: SolutionObject>(
    k: &Kernel,
    shape: &Shape,
    objects: &dyn TopologyObjects<O>,
    face: FaceKey,
    point: Point3,
) -> Result<ClosestPoint> {
    let mut options = solve_options(k, SolutionRequested::Single);
    options.tolerance_3d =
        objects.face_tolerance(objects.shape_member_object(ShapeMember::Face(face))?)?;
    let solutions = TopologySolver::shape_point_solve(k, objects, shape, point, options)?;
    let solution = solutions
        .as_slice()
        .first()
        .ok_or_else(|| SolidError::query(OP, QueryFailure::NoClosestPoint))?;
    Ok(ClosestPoint {
        point: solution_point(k, objects, solution, 0)?,
        distance: solution.start.solution_value,
    })
}

/// A copy of edge `id`'s curve with the edge's own interval of it (not upstream): the curve to
/// measure as a [`Probe::Curve`] against faces and edges of this or another B-rep.
///
/// # Errors
///
/// [`QueryFailure::EdgeWithoutCurve`] for an edge without a curve; a dangling edge; those of the
/// copy.
pub fn edge_curve_copy(k: &Kernel, brep: &Brep, id: EdgeId) -> Result<(Curve, Extent1d)> {
    let edge = brep.edge(id)?;
    let curve = edge.curve.as_ref().ok_or_else(|| {
        crate::error::Failure::new(OP, QueryFailure::EdgeWithoutCurve)
            .with_status(crate::error::SM_ERR)
            .into_error()
    })?;
    Ok((curve.copy(k)?, edge.interval))
}

/// What [`closest_to_members`] measures from: a curve over an interval (an edge's curve over the
/// edge's own interval, taken from any B-rep), or a point.
#[derive(Debug, Clone, Copy)]
pub enum Probe<'c> {
    /// A curve over `interval`; the minimum is sought over that interval only, its ends included.
    Curve {
        /// The curve.
        curve: &'c Curve,
        /// The stretch of it measured.
        interval: Extent1d,
    },
    /// A point.
    Point(Point3),
}

/// The closest points of selected exact geometry ([`closest_to_members`],
/// [`closest_between_faces`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MembersClosest {
    /// The distance the solver reached between the two points.
    pub distance: f64,
    /// The point of the probe, or the first set of trimmed faces.
    pub on_probe: Point3,
    /// The point of the faces (as they are trimmed) and edges (over their intervals).
    pub on_members: Point3,
}

/// The closest points of `probe` and the faces `faces` (as they are trimmed, their edges and
/// vertices included) and edges `edges` (over their own intervals, their vertices included) of
/// B-rep `brep`, known as `id` (not upstream): the kernel's own minimum-distance solve on the
/// exact geometry (`ShapeCurveSolve` or `ShapePointSolve` of the members' shape), never on a
/// tessellation. A curve's minimum against an edge is the curve/curve global solve over both
/// intervals, so the closest point of an arc lies inside the arc, or at one of its ends when the
/// curves come nearest past it. The probe's point is the probe curve's at the solution's
/// parameter; the members' point is the solution's point on the member it names.
///
/// # Errors
///
/// [`QueryFailure::NoClosestPoint`] when the solve finds no closest points,
/// [`QueryFailure::ClosestPointNotEvaluated`] when a point does not evaluate; those of the
/// shape, the solver and the solution point.
pub fn closest_to_members(
    k: &mut Kernel,
    brep: &mut Brep,
    id: BrepId,
    faces: &[FaceId],
    edges: &[EdgeId],
    probe: Probe<'_>,
) -> Result<MembersClosest> {
    let face_keys: Vec<FaceKey> = faces.iter().map(|f| (id, *f)).collect();
    let edge_keys: Vec<_> = edges.iter().map(|e| (id, *e)).collect();
    let shape = Shape::new(k, &(id, &*brep), &[], &face_keys, &edge_keys, &[])?;
    let query = qbrep::BrepQuery::of_brep(brep);
    let identity = query.effective_identity();
    let objects = qbrep::LiveBrepObjects::new(brep, &identity, None)?;
    let k = &*k;
    let options = solve_options(k, SolutionRequested::Single);
    let (solutions, member) = match probe {
        Probe::Curve { curve, interval } => {
            // The probe curve belongs to no B-rep the objects hold: a handle of its own kind.
            let handle = CacheObject::Other(ObjectRef {
                type_code: BSPLINE_CURVE_TYPE,
                key: ObjectKey(0),
            });
            let solutions = TopologySolver::shape_curve_solve(
                k,
                &objects,
                &shape,
                CurveRef { curve, handle },
                &interval,
                options,
            )?;
            (solutions, 1)
        }
        Probe::Point(point) => (
            TopologySolver::shape_point_solve(k, &objects, &shape, point, options)?,
            0,
        ),
    };
    let solution = solutions
        .as_slice()
        .first()
        .ok_or_else(|| SolidError::query(OP, QueryFailure::NoClosestPoint))?;
    let on_probe = match probe {
        Probe::Curve { curve, .. } => curve.evaluate_point(k, solution.start.param(0)?)?,
        Probe::Point(point) => point,
    };
    // The members' point: the solution's object after the probe, whose parameters follow the
    // probe curve's one (a point probe has none). The probe curve's handle is of no kind the
    // solution's own point extraction counts, so the offset is given here.
    let object = solution
        .objects
        .get(member)
        .copied()
        .flatten()
        .ok_or_else(|| SolidError::query(OP, QueryFailure::Defect { why: "a solution of the probe-against-shape solve names the probe's object (a curve probe's) and then the member's, so the member's slot is filled" }))?;
    let first_parameter = member; // the probe curve's one parameter comes first
    let on_members = object_point(k, &objects, object, solution, first_parameter)?;
    let evaluated =
        |p: Point3| !p.is_undef() && p.x.is_finite() && p.y.is_finite() && p.z.is_finite();
    if !(evaluated(on_probe) && evaluated(on_members)) {
        return Err(SolidError::query(
            OP,
            QueryFailure::ClosestPointNotEvaluated,
        ));
    }
    Ok(MembersClosest {
        distance: solution.start.solution_value,
        on_probe,
        on_members,
    })
}

/// The minimum distance between two sets of trimmed faces of one B-rep, including their
/// boundary edges and vertices. Both witnesses are evaluated on the exact geometry named by
/// the topology solver's solution; no tessellation supplies a point or limits the search.
///
/// # Errors
/// Those of shape construction and the topology solver; [`QueryFailure::NoClosestPoint`] when
/// there is no solution, [`QueryFailure::ClosestPointNotEvaluated`] when either witness does not
/// evaluate to a finite point.
pub fn closest_between_faces(
    k: &mut Kernel,
    brep: &mut Brep,
    id: BrepId,
    first: &[FaceId],
    second: &[FaceId],
) -> Result<MembersClosest> {
    let first: Vec<FaceKey> = first.iter().map(|f| (id, *f)).collect();
    let second: Vec<FaceKey> = second.iter().map(|f| (id, *f)).collect();
    let first = Shape::new(k, &(id, &*brep), &[], &first, &[], &[])?;
    let second = Shape::new(k, &(id, &*brep), &[], &second, &[], &[])?;
    let query = qbrep::BrepQuery::of_brep(brep);
    let identity = query.effective_identity();
    let objects = qbrep::LiveBrepObjects::new(brep, &identity, None)?;
    let solutions = TopologySolver::shape_shape_solve(
        k,
        &objects,
        &first,
        &second,
        solve_options(k, SolutionRequested::Single),
    )?;
    let solution = solutions
        .as_slice()
        .first()
        .ok_or_else(|| SolidError::query(OP, QueryFailure::NoClosestPoint))?;
    let on_probe = solution_point(k, &objects, solution, 0)?;
    let on_members = solution_point(k, &objects, solution, 1)?;
    let distance = solution.start.solution_value;
    let evaluated =
        |p: Point3| !p.is_undef() && p.x.is_finite() && p.y.is_finite() && p.z.is_finite();
    if !(distance.is_finite() && distance >= 0.0 && evaluated(on_probe) && evaluated(on_members)) {
        return Err(SolidError::query(
            OP,
            QueryFailure::ClosestPointNotEvaluated,
        ));
    }
    Ok(MembersClosest {
        distance,
        on_probe,
        on_members,
    })
}

/// A forced failure of one step of [`faces_closest_distances_within`], for its own tests: the
/// status paths are not reachable from any geometry the tests can build, so a test asks for the
/// step to fail and checks what the pass answers. Compiled only for tests, so the pass itself
/// carries nothing of it in a release build.
#[cfg(test)]
#[path = "api_queries__forced.rs"]
pub(crate) mod forced;

/// A pair's answer in [`faces_closest_distances_within`]: `Some` on success, `None` where the
/// kernel answers with a status ([`SolidError::is_status_answer`]), which stands for no answer
/// about that pair and is no failure of the pass. A cancellation, an unported stage, and every
/// error carrying one in its cause chain, fail the call instead of passing for a missing
/// distance. This is the rule `solidcore_ops::Body::face_distances` applies per pair, so the
/// batch answers as it does.
fn status_is_no_answer<T>(r: Result<T>) -> Result<Option<T>> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.is_status_answer() => Ok(None),
        Err(e) => Err(e),
    }
}

/// The distance from each of `points` to each of `faces` as it is trimmed, face by face in the
/// given order: row `f` holds one entry per point, `None` where the face's shape or the solve
/// answers with a status ([`SolidError::is_status_answer`]: no answer for that pair, which is no
/// failure of the pass), and `None` where no point of face `f` comes within `reach` of that
/// point. A cancellation, an unported stage and every other error fail the whole call.
///
/// Not upstream. A face lies inside its own box ([`face_bounding_box`]), so a point that box does
/// not hold within `reach` is further than `reach` from the face, and the face is not solved on.
/// A caller that keeps only distances within `reach` therefore reads what
/// [`face_closest_point_in_shape`] gives face by face, including the nearest face to each point
/// whenever that distance is within `reach`. The box is the kernel's own, never an approximation
/// of the face.
///
/// The faces' shapes are made while the B-rep can be read, then the solver's objects once for the
/// whole pass, where a caller looping [`face_closest_point`] makes both again for every face.
///
/// # Errors
///
/// [`QueryFailure::InvalidReach`] for a `reach` that is not finite and at least zero; those of the
/// boxes, the shapes, the solver and the solution point.
pub fn faces_closest_distances_within(
    k: &mut Kernel,
    brep: &mut Brep,
    id: BrepId,
    faces: &[FaceId],
    points: &[Point3],
    reach: f64,
) -> Result<Vec<Vec<Option<f64>>>> {
    if !reach.is_finite() || reach < 0.0 {
        return Err(SolidError::query(OP, QueryFailure::InvalidReach));
    }
    // The points each face can reach, and that face's shape, while the B-rep is still readable:
    // the solver's objects below hold it for the rest of the pass.
    let mut work = Vec::new();
    for (fi, face) in faces.iter().enumerate() {
        let box3 = face_bounding_box(&*k, brep, *face, false)?;
        let near: Vec<usize> = points
            .iter()
            .enumerate()
            .filter(|(_, p)| box3.contains_point(**p, reach))
            .map(|(j, _)| j)
            .collect();
        let shape = if near.is_empty() {
            None
        } else {
            let made = Shape::new(k, &(id, &*brep), &[], &[(id, *face)], &[], &[]);
            #[cfg(test)]
            let made = forced::on_shape(fi, made);
            status_is_no_answer(made)?
        };
        work.push((fi, *face, near, shape));
    }
    let query = qbrep::BrepQuery::of_brep(brep);
    let identity = query.effective_identity();
    let objects = qbrep::LiveBrepObjects::new(brep, &identity, None)?;
    let mut out = Vec::new();
    for (fi, face, near, shape) in work {
        // the index only names the pair for a forced failure in this module's tests
        #[cfg(not(test))]
        let _ = fi;
        let mut row = vec![None; points.len()];
        if let Some(shape) = shape {
            for j in near {
                let Some(p) = points.get(j) else { continue };
                let solved = face_closest_point_in_shape(&*k, &shape, &objects, (id, face), *p);
                #[cfg(test)]
                let solved = forced::on_solve(fi, j, solved);
                let c = status_is_no_answer(solved)?;
                if let Some(slot) = row.get_mut(j) {
                    *slot = c.map(|c| c.distance);
                }
            }
        }
        out.push(row);
    }
    Ok(out)
}

/// Axis-aligned edge box (`SmApiEdgeBoundingBox`), preserving the distinction
/// between the direct tight-box call and loose-box calculation.
pub fn edge_bounding_box(k: &Kernel, brep: &Brep, edge: EdgeId, tight: bool) -> Result<Extent3d> {
    if tight {
        return Ok(
            crate::query::edge::calculate_tight_bounding_box(k, brep, edge)?.unwrap_or_default(),
        );
    }
    crate::query::edge::calculate_bounding_box(
        k,
        brep,
        edge,
        BoundingBoxRequest {
            normal: true,
            pseudo: false,
            polar: false,
        },
        false,
    )?
    .normal
    .ok_or_else(|| SolidError::query(OP, QueryFailure::Defect { why: "the edge's bounding box was asked for with its normal box, which the box of every curve kind computes when asked" }))
}

/// Closest point within an edge interval (`SmApiEdgeClosestPoint`).
/// A failed drop returns `SM_ERR` ([`QueryFailure::NoClosestPoint`]); an absent curve and
/// evaluation errors propagate.
pub fn edge_closest_point(
    k: &Kernel,
    brep: &Brep,
    id: EdgeId,
    point: Point3,
) -> Result<CurveClosestPoint> {
    let result = crate::query::edge::closest_point(k, brep, id, point)?
        .ok_or_else(|| SolidError::query(OP, QueryFailure::NoClosestPoint))?;
    let curve = brep
        .edge(id)?
        .curve
        .as_ref()
        .ok_or_else(|| SolidError::query(OP, QueryFailure::Defect { why: "edge::closest_point reads the edge's curve before it finds the foot, so an edge it found one on has a curve" }))?;
    Ok(CurveClosestPoint {
        closest: ClosestPoint {
            point: curve.evaluate_point(k, result.parameter)?,
            distance: result.distance,
        },
        parameter: result.parameter,
    })
}

/// Whether vertex `v` lies on edge `e`: its point within the vertex's and the edge's
/// tolerances together of the edge's curve, over the edge's interval (the exact distance of
/// [`edge_closest_point`]). A point that does not drop onto the edge is not on it.
///
/// # Errors
///
/// Those of the vertex's and the edge's point and tolerance, and the evaluation errors of
/// [`edge_closest_point`].
pub fn vertex_on_edge(k: &Kernel, brep: &Brep, v: VertexId, e: EdgeId) -> Result<bool> {
    let point = crate::topology::vertex::point(brep, v)?;
    let Some(near) = crate::query::edge::closest_point(k, brep, e, point)? else {
        return Ok(false);
    };
    let reach = crate::topology::vertex::tolerance(brep, v)? + edge::tolerance(brep, e)?;
    Ok(near.distance <= reach)
}

/// One end of a [`PlaneCrossing`]: where it is on the edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrossingEnd {
    /// The edge curve's parameter.
    pub parameter: f64,
    /// The edge curve's point there.
    pub point: Point3,
    /// The edge's vertex, when the crossing is at one of its ends.
    pub vertex: Option<VertexId>,
}

/// Where an edge meets a plane ([`edge_plane_crossings`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlaneCrossing {
    /// The edge crosses or touches the plane at one point.
    Point(CrossingEnd),
    /// The edge lies in the plane, within its tolerance, from `start` to `end`.
    Along {
        /// The stretch's first end along the edge.
        start: CrossingEnd,
        /// The stretch's last end along the edge.
        end: CrossingEnd,
    },
}

/// Where edge `id`, over its own interval, meets the plane through `point` with normal
/// `normal` (not upstream), in order along the edge. No crossing is an empty list.
///
/// The edge's curve is solved against the plane by the kernel's own curve/plane solve,
/// over the edge's interval and within the edge's tolerance (the tube that holds the exact
/// edge), so a stretch within that tube of the plane is [`PlaneCrossing::Along`]. The
/// points are the curve's at the solve's parameters. A crossing within the edge's
/// tolerance of one of its vertices names that vertex and takes the interval's end as its
/// parameter, so two edges meeting at a vertex on the plane name the same vertex.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for a point or normal that isn't finite, a normal of no
/// direction (the plane's axes are undefined for it) or an edge without a curve;
/// [`SolidError::NotFound`] for a dangling edge; the solve's own errors, including
/// [`SolidError::Unported`] for a curve type it doesn't solve.
pub fn edge_plane_crossings(
    k: &Kernel,
    brep: &Brep,
    id: EdgeId,
    point: Point3,
    normal: Vec3,
) -> Result<Vec<PlaneCrossing>> {
    if point.is_undef() || normal.is_undef() {
        return Err(SolidError::invalid_input(
            OP,
            "the plane's point and normal must be finite",
        ));
    }
    // The plane's axes come from this step; it fails for a normal of no direction.
    if normal.make_unit_ortho_vectors(None).is_err() {
        return Err(SolidError::invalid_input(
            OP,
            "the plane's normal has no direction",
        ));
    }
    let edge = brep.edge(id)?;
    // The edge's evaluation copy carries the edge's tolerance: the solve builds its curve tree
    // to half of it (`SmTol::GetApproxTol3d` through the curve's edge), where the record's own
    // curve gives the system's. The tube a touch is found in is `tol`, passed to the solve.
    let curve = edge::evaluation_curve(brep, id)?
        .ok_or(SolidError::invalid_input(OP, "the edge has no curve"))?;
    let curve = &curve;
    // An edge made without a tolerance is solved to the kernel's zero.
    let tol = edge.tolerance.max(EFF_ZERO);
    // The ends come from the edge uses: a closed edge's two ends are one vertex after the
    // glue that closes it (`SmEdge::GetVertices`).
    let (first_vertex, last_vertex) = edge::start_end_vertices(brep, id)?;
    let ends = [
        (edge.interval.min(), first_vertex),
        (edge.interval.max(), last_vertex),
    ];
    let end = |parameter: f64| -> Result<CrossingEnd> {
        let at = curve.evaluate_point(k, parameter)?;
        // The end nearest along the edge whose vertex holds the point: a closed edge's two
        // ends are one vertex, and a stretch from one to the other keeps both.
        let mut snapped: Option<(f64, VertexId)> = None;
        for (end_parameter, vertex) in ends {
            let Some(vertex) = vertex else { continue };
            let nearer = snapped
                .is_none_or(|(p, _)| (end_parameter - parameter).abs() < (p - parameter).abs());
            if nearer && brep.vertex(vertex)?.point.distance(at) <= tol {
                snapped = Some((end_parameter, vertex));
            }
        }
        Ok(match snapped {
            Some((end_parameter, vertex)) => CrossingEnd {
                parameter: end_parameter,
                point: curve.evaluate_point(k, end_parameter)?,
                vertex: Some(vertex),
            },
            None => CrossingEnd {
                parameter,
                point: at,
                vertex: None,
            },
        })
    };
    let plane = crate::surface::plane::p1::Plane::from_normal(point, normal);
    let solutions = crate::curve::curve::p4::plane_global_curve_intersect(
        k,
        &plane,
        curve,
        &edge.interval,
        tol,
    )?;
    let mut crossings = Vec::new();
    for (solution_type, start, finish) in solutions {
        let first = start.parameters.first().copied().unwrap_or(0.0);
        match solution_type {
            SolutionType::SingleValue => crossings.push(PlaneCrossing::Point(end(first)?)),
            SolutionType::RangeOfValues => {
                let last = finish.parameters.first().copied().unwrap_or(first);
                let (start, end) = (end(first.min(last))?, end(first.max(last))?);
                crossings.push(if start.parameter == end.parameter {
                    PlaneCrossing::Point(start)
                } else {
                    PlaneCrossing::Along { start, end }
                });
            }
            // The plane solve reports points and ranges only; anything else is not a crossing.
            _ => {}
        }
    }
    crossings.sort_by(|a, b| first_parameter(a).total_cmp(&first_parameter(b)));
    // A closed edge's two ends are one vertex: a crossing there can come from both.
    crossings.dedup();
    Ok(crossings)
}

/// Where a crossing starts along its edge.
fn first_parameter(crossing: &PlaneCrossing) -> f64 {
    match crossing {
        PlaneCrossing::Point(p) => p.parameter,
        PlaneCrossing::Along { start, .. } => start.parameter,
    }
}

/// Where `curve`, over `interval`, meets the surface of face `face` near the curve's parameter
/// `near`, as a point of edge `edge` (not upstream): the curve's parameter there. The face is one
/// of the edge's faces. Its surface holds the exact edge, where the edge's curve holds it only to
/// the edge's tolerance (a traced intersection's curve is an approximation of it). So a curve
/// that lies on the edge's other face, as a contour lies on a sphere or a silhouette on a cone,
/// meets the exact edge where it meets this surface.
///
/// The solve is the kernel's local curve/surface intersection (`Surface::local_curve_intersect`):
/// Newton on the gap from `near` and the face's point nearest the curve's point there, at most
/// [`LOCAL_CURVE_INTERSECT_STEPS`](crate::surface::surface::p6::LOCAL_CURVE_INTERSECT_STEPS)
/// steps, to `EFF_ZERO / 10`, or a closest-point solve where the curve lies within 5 degrees of
/// the surface's tangent plane. The edge's tolerance only accepts the answer: the curve's point
/// and the surface's must be within it of each other, and the point within it of the edge's curve
/// (the tube that holds the exact edge). It moves no answer.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for a `near` that isn't finite; [`SolidError::NotFound`] for a
/// dangling edge or face; a query failure for a face without a surface, and for a point the solve
/// finds farther than the edge's tolerance from the edge (another crossing, not this edge's);
/// [`SolidError::NotConverged`] when the solve finds no point within the edge's tolerance of the
/// surface; those of the drop onto the surface and of the solves.
pub fn edge_crossing_on_face(
    k: &Kernel,
    brep: &Brep,
    edge: EdgeId,
    face: FaceId,
    curve: &Curve,
    interval: &Extent1d,
    near: f64,
) -> Result<f64> {
    const OP_CROSSING: &str = "query::api_queries::edge_crossing_on_face";
    if !near.is_finite() {
        return Err(SolidError::invalid_input(
            OP_CROSSING,
            "the curve's parameter must be finite",
        ));
    }
    // An edge made without a tolerance is held to the kernel's zero, as in the plane crossing.
    let tol = brep.edge(edge)?.tolerance.max(EFF_ZERO);
    let surface = face::surface(brep, face)?
        .ok_or_else(|| SolidError::query(OP_CROSSING, QueryFailure::FaceWithoutSurface))?
        .clone_for_evaluation()?;
    let domain = face::uv_domain(brep, face)?;
    // The solve's start on the surface: the point nearest the curve's point at `near`, in the
    // face's own parameters (a seam's point has two; the one its domain moves least).
    let nearest = surface_closest_point(k, &surface, curve.evaluate_point(k, near)?)?;
    let mut start: Option<(f64, Point2)> = None;
    for &uv in &nearest.uvs {
        let inside = domain.clamp_point(uv);
        let moved = uv.distance(inside);
        if start.is_none_or(|(least, _)| moved < least) {
            start = Some((moved, inside));
        }
    }
    let (_, uv) = start.ok_or_else(|| {
        SolidError::query(OP_CROSSING, QueryFailure::Defect { why: "surface_closest_point returns at least the best solution's parameters or fails, so there is a start to choose from" })
    })?;
    let hit = surface
        .local_curve_intersect(k, &domain, curve, interval, tol, uv, near)?
        .ok_or(SolidError::NotConverged {
            operation: OP_CROSSING,
            iterations: crate::surface::surface::p6::LOCAL_CURVE_INTERSECT_STEPS,
        })?;
    // The tube that holds the exact edge: a point outside it is another crossing, not this edge's.
    // Written to accept, so a distance that isn't a number refuses.
    let on_edge = edge_closest_point(k, brep, edge, curve.evaluate_point(k, hit.t)?)?;
    if on_edge.closest.distance <= tol {
        Ok(hit.t)
    } else {
        Err(SolidError::query(
            OP_CROSSING,
            QueryFailure::CrossingOffEdge,
        ))
    }
}

/// Parameter interval (`SmApiEdgeParameterRange`); dangling ids are errors.
pub fn edge_parameter_range(brep: &Brep, id: EdgeId) -> Result<Extent1d> {
    Ok(brep.edge(id)?.interval)
}

/// Classifies a parameter (`SmApiEdgeClassifyParameter`). Vertices are tested
/// first with strict distance comparisons, including parameters outside the edge
/// interval. An ordinary evaluation failure falls through to interval containment.
pub fn edge_classify_parameter(
    k: &Kernel,
    brep: &Brep,
    id: EdgeId,
    parameter: f64,
) -> Result<PointClassType> {
    let e = brep.edge(id)?;
    let curve = e.curve.as_ref().ok_or_else(|| {
        crate::error::Failure::new(OP, QueryFailure::EdgeWithoutCurve)
            .with_status(crate::error::SM_ERR)
            .into_error()
    })?;
    if let Some(point) = ignored(curve.evaluate_point(k, parameter))? {
        for v in [edge::start_vertex(brep, id)?, edge::end_vertex(brep, id)?]
            .into_iter()
            .flatten()
        {
            let tolerance = crate::topology::vertex::tolerance(brep, v)?;
            if point.distance(brep.vertex(v)?.point) < tolerance {
                return Ok(PointClassType::Vertex);
            }
        }
    }
    Ok(if e.interval.contains_value(parameter, 0.0) {
        PointClassType::Edge
    } else {
        PointClassType::Unknown
    })
}

/// Unit tangent (`SmApiEdgeTangent`), evaluating from the left as upstream.
/// A missing curve, evaluation failure or zero derivative returns an error.
pub fn edge_tangent(k: &Kernel, brep: &Brep, id: EdgeId, parameter: f64) -> Result<Vec3> {
    let curve = brep.edge(id)?.curve.as_ref().ok_or_else(|| {
        crate::error::Failure::new(OP, QueryFailure::EdgeWithoutCurve)
            .with_status(crate::error::SM_ERR)
            .into_error()
    })?;
    let values = curve.evaluate(k, parameter, 1, true, true)?;
    values
        .get(1)
        .copied()
        .ok_or_else(|| SolidError::query(OP, QueryFailure::Defect { why: "the curve evaluation, asked for the first derivative, returned fewer, though an evaluation that succeeds returns every order it is asked for" }))?
        .unitize()
}

/// Vertex position (`SmApiVertexGetPoint`); dangling ids are errors.
pub fn vertex_get_point(brep: &Brep, id: VertexId) -> Result<Point3> {
    Ok(brep.vertex(id)?.point)
}

/// A distance with a proved bound on its rounding: the exact distance between the
/// stated points is in `[value - bound, value + bound]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Distance {
    /// The distance as rounded, bit for bit `Vec3::distance` of the same points.
    pub value: f64,
    /// A proved bound on `|value - exact|`, finite and not negative.
    pub bound: f64,
}

/// Whether the endless line through `origin` along `dir` meets the box with corners `min` and
/// `max` (in any order), each side counting `share` of the box's size beyond it
/// ([`Extent3d::meets_line`]). Never for a zero `dir`.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for a coordinate, or a `share`, that is not finite.
pub fn line_meets_box(
    min: Point3,
    max: Point3,
    origin: Point3,
    dir: Vec3,
    share: f64,
) -> Result<bool> {
    let finite = |p: Point3| p.x.is_finite() && p.y.is_finite() && p.z.is_finite();
    if ![min, max, origin, dir].into_iter().all(finite) || !share.is_finite() {
        return Err(SolidError::invalid_input(OP, "non-finite line or box"));
    }
    Ok(Extent3d::from_points(min, max).meets_line(origin, dir, share))
}

/// The distance between `a` and `b` with a proved bound on its rounding (not
/// upstream). The value is `a.distance(b)` bit for bit; the bound comes from the same
/// sum of squares in rounded interval arithmetic
/// ([`crate::blend::fillet_section::interval`]), so it holds below the normal range
/// too, where a squared difference underflows.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for a non-finite coordinate, or a distance that
/// overflows.
pub fn point_distance(a: Point3, b: Point3) -> Result<Distance> {
    use crate::blend::fillet_section::interval::{cmax, round_up, Ivl};
    let finite = |p: Point3| p.x.is_finite() && p.y.is_finite() && p.z.is_finite();
    if !finite(a) || !finite(b) {
        return Err(SolidError::invalid_input(OP, "non-finite point"));
    }
    let value = a.distance(b);
    let square = |x: f64, y: f64| {
        let d = Ivl::from(x) - Ivl::from(y);
        d * d
    };
    let exact = (square(a.x, b.x) + square(a.y, b.y) + square(a.z, b.z)).sqrt();
    // each difference rounded up: the bound is at least each end's distance from value
    let bound = cmax(round_up(exact.hi - value), round_up(value - exact.lo));
    if !value.is_finite() || !bound.is_finite() {
        return Err(SolidError::invalid_input(OP, "distance overflows"));
    }
    Ok(Distance {
        value,
        bound: cmax(bound, 0.0),
    })
}

/// The vector from point `from` to point `to`.
///
/// # Errors
/// [`SolidError::InvalidInput`] for a non-finite input or a displacement that overflows.
pub fn point_displacement(from: Point2, to: Point2) -> Result<Vec2> {
    if !from.x.is_finite() || !from.y.is_finite() || !to.x.is_finite() || !to.y.is_finite() {
        return Err(SolidError::invalid_input(OP, "non-finite point"));
    }
    let displacement = to - from;
    if !displacement.x.is_finite() || !displacement.y.is_finite() {
        return Err(SolidError::invalid_input(
            OP,
            "point displacement overflows",
        ));
    }
    Ok(displacement)
}

/// Point and unit tangent sampled along a curve at a requested arc length
/// ([`curve_point_at_arc_length`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CurveArcSample {
    /// Kernel parameter of the sampled point.
    pub parameter: f64,
    /// Point on the curve at `parameter`.
    pub point: Point3,
    /// Unit tangent at `parameter`, when the derivative is non-zero and finite.
    pub tangent: Option<Vec3>,
    /// `true` when the requested arc length reached past the end of the interval.
    pub past_end: bool,
}

/// Exact arc length of `curve` over `interval` using [`Curve::length`].
///
/// # Errors
/// [`SolidError::InvalidInput`] for non-finite or decreasing interval endpoints, or those of
/// [`Curve::length`].
pub fn curve_arc_length(k: &Kernel, curve: &Curve, interval: &Extent1d) -> Result<f64> {
    let (lo, hi) = (interval.min(), interval.max());
    if !(lo.is_finite() && hi.is_finite() && lo <= hi) {
        return Err(SolidError::invalid_input(OP, "invalid curve interval"));
    }
    curve.length(k, interval, 1e-9)
}

/// Sample `curve` over `interval` at `distance` arc length from its start (or from its end when
/// `from_end` is `true`), using [`Curve::find_parameter_at_arc_length`] and [`Curve::evaluate`].
///
/// # Errors
/// [`SolidError::InvalidInput`] for non-finite inputs or negative `distance`, or those of
/// [`Curve::find_parameter_at_arc_length`] and [`Curve::evaluate`].
pub fn curve_point_at_arc_length(
    k: &Kernel,
    curve: &Curve,
    interval: &Extent1d,
    from_end: bool,
    distance: f64,
) -> Result<CurveArcSample> {
    let (lo, hi) = (interval.min(), interval.max());
    if !(lo.is_finite() && hi.is_finite() && lo <= hi && distance.is_finite() && distance >= 0.0) {
        return Err(SolidError::invalid_input(
            OP,
            "invalid arc-length sample input",
        ));
    }
    let start_param = if from_end { hi } else { lo };
    let (param, past_end) = if distance == 0.0 || (hi - lo).abs() <= EFF_ZERO {
        (start_param, distance > 0.0)
    } else {
        let signed = if from_end { -distance } else { distance };
        let res = curve.find_parameter_at_arc_length(k, start_param, signed)?;
        let clamped = res.end_param.max(lo).min(hi);
        let past = res.past_end || res.end_param < lo - EFF_ZERO || res.end_param > hi + EFF_ZERO;
        (clamped, past)
    };
    let derivs = curve.evaluate(k, param, 1, from_end, false)?;
    let pt = derivs
        .first()
        .copied()
        .ok_or_else(|| SolidError::invalid_input(OP, "curve evaluation returned no point"))?;
    let tangent = derivs.get(1).copied().and_then(|d| {
        let len = d.length();
        (len > EFF_ZERO && len.is_finite()).then_some(d * (1.0 / len))
    });
    Ok(CurveArcSample {
        parameter: param,
        point: pt,
        tangent,
        past_end,
    })
}

/// Measure `curve`'s total arc length over `interval` and sample it at each fraction in
/// `fractions` (clamped to `[0, 1]`).
///
/// # Errors
/// [`SolidError::InvalidInput`] for invalid interval endpoints or non-finite fractions, or those
/// of [`curve_arc_length`] and [`curve_point_at_arc_length`].
pub fn curve_samples_at_fractions(
    k: &Kernel,
    curve: &Curve,
    interval: &Extent1d,
    fractions: &[f64],
) -> Result<(f64, Vec<CurveArcSample>)> {
    if fractions.iter().any(|f| !f.is_finite()) {
        return Err(SolidError::invalid_input(OP, "non-finite sample fraction"));
    }
    let total = curve_arc_length(k, curve, interval)?;
    let mut out = Vec::new();
    for &f in fractions {
        let dist = total * f.clamp(0.0, 1.0);
        out.push(curve_point_at_arc_length(k, curve, interval, false, dist)?);
    }
    Ok((total, out))
}

fn finite_point2(p: Point2) -> bool {
    p.x.is_finite() && p.y.is_finite()
}

fn lift_2d(p: Point2) -> Point3 {
    Point3::new(p.x, p.y, 0.0)
}

fn extent_of_polyline_2d(points: &[Point2]) -> Result<Option<Extent2d>> {
    for &p in points {
        if !finite_point2(p) {
            return Err(SolidError::invalid_input(OP, "non-finite polyline point"));
        }
    }
    if points.is_empty() {
        return Ok(None);
    }
    let mut ext = Extent2d::new();
    for &p in points {
        ext.add_point(p);
    }
    Ok(Some(ext))
}

/// Axis-aligned bounding box `(min, max)` of a 2D polyline via [`Extent2d`].
///
/// # Errors
/// [`SolidError::InvalidInput`] for a non-finite coordinate.
pub fn polyline_2d_bounds(points: &[Point2]) -> Result<Option<(Point2, Point2)>> {
    Ok(extent_of_polyline_2d(points)?.map(|ext| (ext.min(), ext.max())))
}

/// Distance and closest point from `point` to a 2D polyline via [`segment_point_distance`].
///
/// # Errors
/// [`SolidError::InvalidInput`] for non-finite inputs.
pub fn polyline_2d_closest_point(
    point: Point2,
    points: &[Point2],
) -> Result<Option<(f64, Point2)>> {
    if !finite_point2(point) {
        return Err(SolidError::invalid_input(OP, "non-finite query point"));
    }
    for &p in points {
        if !finite_point2(p) {
            return Err(SolidError::invalid_input(OP, "non-finite polyline point"));
        }
    }
    let p3 = lift_2d(point);
    let mut best: Option<(f64, Point2)> = None;
    for (&seg_a, &seg_b) in points.iter().zip(points.iter().skip(1)) {
        let (d, t) = segment_point_distance(lift_2d(seg_a), lift_2d(seg_b), p3);
        let proj = seg_a + (seg_b - seg_a) * t;
        if best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, proj));
        }
    }
    Ok(best.or_else(|| points.first().map(|&q| (point.distance(q), q))))
}

/// Intersection point of two 2D line segments via [`segment_segment_intersect`].
///
/// # Errors
/// [`SolidError::InvalidInput`] for non-finite inputs or negative tolerance, or those of
/// [`segment_segment_intersect`].
pub fn segment_2d_intersection(
    a1: Point2,
    a2: Point2,
    b1: Point2,
    b2: Point2,
    tol: f64,
) -> Result<Option<Point2>> {
    if !(finite_point2(a1)
        && finite_point2(a2)
        && finite_point2(b1)
        && finite_point2(b2)
        && tol.is_finite()
        && tol >= 0.0)
    {
        return Err(SolidError::invalid_input(
            OP,
            "invalid segment intersection input",
        ));
    }
    let hits = segment_segment_intersect(lift_2d(a1), lift_2d(a2), lift_2d(b1), lift_2d(b2), tol)?;
    Ok(hits.first().map(|p| Point2::new(p.x, p.y)))
}

/// All segment-segment intersections between two 2D polylines via [`Extent2d`] culling and
/// [`segment_segment_intersect`].
///
/// # Errors
/// [`SolidError::InvalidInput`] for non-finite inputs or negative tolerance, or those of
/// [`segment_segment_intersect`].
pub fn polyline_2d_crossings(a: &[Point2], b: &[Point2], tol: f64) -> Result<Vec<Point2>> {
    if !(tol.is_finite() && tol >= 0.0) {
        return Err(SolidError::invalid_input(
            OP,
            "invalid polyline crossing tolerance",
        ));
    }
    let Some(ext_a) = extent_of_polyline_2d(a)? else {
        return Ok(Vec::new());
    };
    let Some(ext_b) = extent_of_polyline_2d(b)? else {
        return Ok(Vec::new());
    };
    if a.len() < 2 || b.len() < 2 || ext_a.are_disjoint(&ext_b, tol) {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for (&a0, &a1) in a.iter().zip(a.iter().skip(1)) {
        let seg_ext = Extent2d::from_points(a0, a1);
        if seg_ext.are_disjoint(&ext_b, tol) {
            continue;
        }
        for (&b0, &b1) in b.iter().zip(b.iter().skip(1)) {
            let other_ext = Extent2d::from_points(b0, b1);
            if seg_ext.are_disjoint(&other_ext, tol) {
                continue;
            }
            let hits =
                segment_segment_intersect(lift_2d(a0), lift_2d(a1), lift_2d(b0), lift_2d(b1), tol)?;
            if let Some(p) = hits.first() {
                out.push(Point2::new(p.x, p.y));
            }
        }
    }
    Ok(out)
}

/// Analytic 2D tangent contact point between segment `[a, b]` and circle `(center, radius)` via
/// [`segment_point_distance`].
///
/// # Errors
/// [`SolidError::InvalidInput`] for non-finite inputs or negative radius/tolerance.
pub fn tangent_contact_line_circle_2d(
    a: Point2,
    b: Point2,
    center: Point2,
    radius: f64,
    tol: f64,
) -> Result<Option<Point2>> {
    if !(finite_point2(a)
        && finite_point2(b)
        && finite_point2(center)
        && radius.is_finite()
        && radius >= 0.0
        && tol.is_finite()
        && tol >= 0.0)
    {
        return Err(SolidError::invalid_input(
            OP,
            "invalid line-circle tangent input",
        ));
    }
    let (d, t) = segment_point_distance(lift_2d(a), lift_2d(b), lift_2d(center));
    Ok(((d - radius).abs() <= tol).then(|| a + (b - a) * t))
}

/// Analytic 2D tangent contact point between two circles `(c1, r1)` and `(c2, r2)` via
/// [`circle_coplanar_circle_intersect_in_contact`].
///
/// # Errors
/// [`SolidError::InvalidInput`] for non-finite inputs or negative radii/tolerance, or those of
/// [`circle_coplanar_circle_intersect_in_contact`].
pub fn tangent_contact_circle_circle_2d(
    c1: Point2,
    r1: f64,
    c2: Point2,
    r2: f64,
    tol: f64,
) -> Result<Option<Point2>> {
    if !(finite_point2(c1)
        && finite_point2(c2)
        && r1.is_finite()
        && r1 >= 0.0
        && r2.is_finite()
        && r2 >= 0.0
        && tol.is_finite()
        && tol >= 0.0)
    {
        return Err(SolidError::invalid_input(
            OP,
            "invalid circle-circle tangent input",
        ));
    }
    match circle_coplanar_circle_intersect_in_contact(
        Vec3::Z,
        lift_2d(c1),
        r1,
        lift_2d(c2),
        r2,
        tol,
        tol,
    )? {
        CircleCircle::Tangent(p) => Ok(Some(Point2::new(p.x, p.y))),
        CircleCircle::None | CircleCircle::Crossing(..) | CircleCircle::Coincident => Ok(None),
    }
}

/// The largest distance from `point` to a point of the box with opposite corners `a`
/// and `b`: to its farthest corner ([`Extent3d::max_distance_to_point`]; not upstream).
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for a non-finite coordinate.
pub fn box_max_distance_to_point(a: Point3, b: Point3, point: Point3) -> Result<f64> {
    let finite = |p: Point3| p.x.is_finite() && p.y.is_finite() && p.z.is_finite();
    if !finite(a) || !finite(b) || !finite(point) {
        return Err(SolidError::invalid_input(OP, "non-finite point"));
    }
    Ok(Extent3d::from_points(a, b).max_distance_to_point(point))
}

/// The distance from vertex `id`'s point to `point`, as [`point_distance`] (not
/// upstream; the point picks' vertex distance).
///
/// # Errors
///
/// Those of [`point_distance`]; [`SolidError::NotFound`] for a dangling id.
pub fn vertex_distance(brep: &Brep, id: VertexId, point: Point3) -> Result<Distance> {
    point_distance(brep.vertex(id)?.point, point)
}

/// [`edgeuse_face_frame`]'s result.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EdgeuseFaceFrame {
    /// The surface parameters of the edge use's point (its UV trim curve's), where
    /// the normal is taken.
    pub uv: Point2,
    /// The face's unit normal there, turned by the faceuse's sense, with its proved
    /// bound ([`crate::query::normal`]).
    pub normal: UnitVector,
}

/// The unit normal, at the edge parameter `parameter`, of the face edge use `eu`
/// bounds, in the sense of `faceuse` (one of that face's two uses): the surface normal
/// at the edge use's point on the surface ([`evaluate_binormal`]'s (u, v)), unitised,
/// negated where `faceuse` is opposite to the surface, and certified against the exact
/// normal there in `faceuse`'s sense ([`crate::query::normal::certify`] with
/// [`Sense::Reversed`] for a use opposite to the surface: the sense is the use's
/// orientation, proved, never taken from the value). Not upstream (the point picks' and
/// chamfer sides' face normal at an edge). The binormal is not returned: it is not yet
/// certified.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for an edge use bounding no face, a `faceuse` of another
/// face, a face without a surface, or a zero normal; [`SolidError::Unsupported`] for a
/// `faceuse` whose orientation is `Unknown` (no sense to prove); those of [`evaluate_binormal`],
/// the surface normal and [`crate::query::normal::certify`].
pub fn edgeuse_face_frame(
    k: &Kernel,
    brep: &mut Brep,
    eu: EdgeuseId,
    parameter: f64,
    faceuse: FaceuseId,
) -> Result<EdgeuseFaceFrame> {
    edgeuse_face_frame_in(k, &mut brep.into(), eu, parameter, faceuse)
}

fn edgeuse_face_frame_in(
    k: &Kernel,
    brep: &mut LazyBrep<'_>,
    eu: EdgeuseId,
    parameter: f64,
    faceuse: FaceuseId,
) -> Result<EdgeuseFaceFrame> {
    let f = eu::face(brep.get(), eu)?
        .ok_or_else(|| SolidError::invalid_input(OP, "edge use bounds no face"))?;
    let at = evaluate_binormal_in(k, brep, eu, parameter, false, BinormalOptions::default())?;
    let uv = at.eval.uv;
    Ok(EdgeuseFaceFrame {
        uv,
        normal: face_normal_at_uv(k, brep.get(), f, uv, faceuse)?,
    })
}

/// A face's unit normal at its surface parameters, in the chosen face use's sense.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for a use of another face, a missing surface or a zero
/// normal; [`SolidError::Unsupported`] for an unknown face-use orientation; those of
/// surface evaluation and [`crate::query::normal::certify`].
pub fn face_normal_at_uv(
    k: &Kernel,
    brep: &Brep,
    f: FaceId,
    uv: Point2,
    faceuse: FaceuseId,
) -> Result<UnitVector> {
    let use_ = brep.faceuse(faceuse)?;
    if use_.face != Some(f) {
        return Err(SolidError::invalid_input(OP, "a faceuse of another face"));
    }
    let (sign, sense) = match use_.orientation {
        OrientType::Same => (1.0, Sense::Surface),
        OrientType::Opposite => (-1.0, Sense::Reversed),
        OrientType::Unknown => {
            return Err(SolidError::Unsupported {
                operation: OP,
                reason: "a faceuse whose orientation is unknown has no proved sense",
            });
        }
    };
    let surface = brep
        .face(f)?
        .surface
        .as_ref()
        .ok_or_else(|| SolidError::invalid_input(OP, "face without a surface"))?;
    let n = qbrep::evaluate_surface_normal(k, Some(surface), uv)?;
    let len = n.length();
    if !(len > 0.0 && len.is_finite()) {
        return Err(SolidError::invalid_input(OP, "zero normal"));
    }
    certify_normal(k, surface, uv, n * (sign / len), sense)
}

/// [`face_normal_at_uv`] after clamping a finite solver parameter `uv` to the face
/// surface's natural UV domain (classification drops may accept a parameter up to UV
/// tolerance past a domain boundary).
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for an uninitialised or non-finite `uv`, or a missing
/// surface; those of [`face_normal_at_uv`] and the surface's natural UV domain.
pub fn face_normal_at_clamped_uv(
    k: &Kernel,
    brep: &Brep,
    f: FaceId,
    uv: Point2,
    faceuse: FaceuseId,
) -> Result<UnitVector> {
    if !uv.is_initialized() || !uv.x.is_finite() || !uv.y.is_finite() {
        return Err(SolidError::invalid_input(OP, "parameter is not finite"));
    }
    let surface = brep
        .face(f)?
        .surface
        .as_ref()
        .ok_or_else(|| SolidError::invalid_input(OP, "face without a surface"))?;
    let domain = surface.natural_uv_domain_with_nurb(k)?;
    let uv = domain.clamp_point(uv);
    face_normal_at_uv(k, brep, f, uv, faceuse)
}

/// Cached kernel face boxes for narrowing point queries in the supplied face order.
/// A box hit is only a candidate: callers still test the face's exact trimmed area.
/// The cache is valid while the faces' geometry and topology stay unchanged.
#[derive(Debug, Default)]
pub struct FacePointCandidates {
    bounds: Vec<(usize, FaceId, Extent3d)>,
}

impl FacePointCandidates {
    /// Build each face's kernel box once, or just `selected`'s box when given.
    /// Indices refer to the supplied `faces` order, including when it differs from
    /// the B-rep's native face order. The default cache contains no faces.
    ///
    /// # Errors
    ///
    /// [`SolidError::InvalidInput`] for a selected index past `faces`; those of
    /// [`face_bounding_box`].
    pub fn new(k: &Kernel, brep: &Brep, faces: &[FaceId], selected: Option<usize>) -> Result<Self> {
        if selected.is_some_and(|i| i >= faces.len()) {
            return Err(SolidError::invalid_input(
                OP,
                "selected face index is out of range",
            ));
        }
        let mut bounds = Vec::new();
        for (index, &face) in faces.iter().enumerate() {
            if selected.is_some_and(|i| i != index) {
                continue;
            }
            bounds.push((index, face, face_bounding_box(k, brep, face, false)?));
        }
        Ok(Self { bounds })
    }

    /// Faces whose boxes contain `point` within `tolerance`, in supplied face order.
    /// `selected` restricts the result to that cached index; an uncached index gives
    /// no candidates. No face boxes or B-rep snapshots are rebuilt per point.
    ///
    /// # Errors
    ///
    /// [`SolidError::InvalidInput`] for a non-finite point or a tolerance that is
    /// not finite and non-negative.
    pub fn at_point(
        &self,
        point: Point3,
        tolerance: f64,
        selected: Option<usize>,
    ) -> Result<impl Iterator<Item = (usize, FaceId)> + '_> {
        if point.is_undef() || !(tolerance.is_finite() && tolerance >= 0.0) {
            return Err(SolidError::invalid_input(
                OP,
                "point and non-negative tolerance must be finite",
            ));
        }
        Ok(self
            .bounds
            .iter()
            .filter(move |(index, _, bounds)| {
                selected.is_none_or(|i| i == *index) && bounds.contains_point(point, tolerance)
            })
            .map(|(index, face, _)| (*index, *face)))
    }
}

/// The unit normal at `point` on the trimmed face `f`, within `tolerance`,
/// in the sense of `faceuse`; `None` when the point is off that face. The existing
/// point/face classifier supplies the surface parameters, including at edges.
///
/// # Errors
///
/// Those of [`crate::query::face::p1::point_3d_classify_at`] and
/// [`edgeuse_face_frame`] (a singular normal or an unproved face-use sense).
pub fn face_normal_at_point(
    k: &Kernel,
    brep: &mut Brep,
    f: FaceId,
    point: Point3,
    tolerance: f64,
    faceuse: FaceuseId,
) -> Result<Option<UnitVector>> {
    let Some(uv) = face_parameters_at_point(k, brep, f, point, tolerance)? else {
        return Ok(None);
    };
    face_normal_at_uv(k, brep, f, uv, faceuse).map(Some)
}

/// Surface parameters of `point` on trimmed face `f` within `tolerance`, or `None`
/// off the face. Shares [`face_normal_at_point`]'s membership test so a caller can
/// establish membership before choosing a material-side face use.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for a non-finite point or a tolerance that is not
/// finite and positive; those of [`crate::query::face::p1::point_3d_classify_at`]
/// and surface evaluation.
pub fn face_parameters_at_point(
    k: &Kernel,
    brep: &mut Brep,
    f: FaceId,
    point: Point3,
    tolerance: f64,
) -> Result<Option<Point2>> {
    if point.is_undef() || !(tolerance.is_finite() && tolerance > 0.0) {
        return Err(SolidError::invalid_input(
            OP,
            "point and positive tolerance must be finite",
        ));
    }
    let mut pc = PointClassification::new(tolerance);
    let Some(uv) = crate::query::face::p1::point_3d_classify_at(
        k,
        brep,
        f,
        point,
        tolerance,
        true,
        &mut pc,
        crate::query::face::p1::Point3dClassifyOptions::default(),
    )?
    else {
        return Ok(None);
    };
    if !matches!(
        pc.point_class(),
        PointClassType::Face | PointClassType::Edge | PointClassType::Vertex
    ) {
        return Ok(None);
    }
    let surface = face::surface(brep, f)?
        .ok_or_else(|| SolidError::invalid_input(OP, "face without a surface"))?;
    if point.distance(surface.evaluate_point(k, uv)?) > tolerance {
        return Ok(None);
    }
    Ok(Some(uv))
}

/// [`edgeuse_face_frame`] of face `f`'s use of edge `e`, at the middle of the edge's
/// interval, in the sense of `faceuse` (not upstream: the parameter an application's
/// face normal at an edge is taken at).
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for an edge that does not bound `f` or an edge interval
/// that is not finite; those of [`edgeuse_face_frame`].
pub fn face_normal_at_edge(
    k: &Kernel,
    brep: &mut Brep,
    e: EdgeId,
    f: FaceId,
    faceuse: FaceuseId,
) -> Result<EdgeuseFaceFrame> {
    face_normal_at_edge_in(k, &mut brep.into(), e, f, faceuse)
}

/// [`face_normal_at_edge`] with deferred B-rep edits.
///
/// # Errors
/// Those of [`face_normal_at_edge`], or [`SolidError::PreparationRequired`] if the
/// query needs to build a trim or face cache on a [`LazyBrep::Prepared`] body.
pub fn face_normal_at_edge_in(
    k: &Kernel,
    brep: &mut LazyBrep<'_>,
    e: EdgeId,
    f: FaceId,
    faceuse: FaceuseId,
) -> Result<EdgeuseFaceFrame> {
    let eu = edge::edgeuse_of_face(brep.get(), e, Some(f))?
        .ok_or_else(|| SolidError::invalid_input(OP, "the edge does not bound the face"))?;
    let ivl = brep.get().edge(e)?.interval;
    let t = 0.5 * (ivl.min() + ivl.max());
    if !t.is_finite() {
        return Err(SolidError::invalid_input(OP, "edge interval not finite"));
    }
    edgeuse_face_frame_in(k, brep, eu, t, faceuse)
}

/// The unit normal of face `f` at vertex `v` (one of `f`'s boundary or loop vertices),
/// in the sense of `faceuse`, evaluated at [`crate::topology::vertexuse::compute_uv_point`]'s
/// parameter point clamped to the surface's natural UV domain.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for a vertex that does not bound `f`; those of
/// [`crate::topology::vertex::vertexuse_of_face`],
/// [`crate::topology::vertexuse::compute_uv_point`] and [`face_normal_at_clamped_uv`].
pub fn face_normal_at_vertex(
    k: &Kernel,
    brep: &mut Brep,
    v: VertexId,
    f: FaceId,
    faceuse: FaceuseId,
) -> Result<UnitVector> {
    let vu = crate::topology::vertex::vertexuse_of_face(brep, v, Some(f))?
        .ok_or_else(|| SolidError::invalid_input(OP, "the vertex does not bound the face"))?;
    let uv = crate::topology::vertexuse::compute_uv_point(k, brep, vu, true)?;
    face_normal_at_clamped_uv(k, brep, f, uv, faceuse)
}

/// The unit direction into face `f` from the middle of its edge `e`'s interval: in the face's
/// tangent plane there, square to the edge, pointing into the face (not upstream: the side a
/// face lies on from its edge, read from its loop). It is the binormal of the face's use of the
/// edge ([`evaluate_binormal`]: the face use's normal crossed with the edge use's tangent), so the
/// side comes from the loop's orientation and the normal, not from where the face's points lie.
/// The vector is rounded, not certified.
///
/// A seam (an edge a use of `f` runs along twice, such as a cylinder's) has the face on both of
/// its sides, so it has no one direction into the face; it is refused.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for an edge that does not bound `f`, a seam of `f`, or an edge
/// interval that is not finite; those of [`evaluate_binormal`].
pub fn edge_inward(k: &Kernel, brep: &mut Brep, e: EdgeId, f: FaceId) -> Result<Vec3> {
    let eu = edge::edgeuse_of_face(brep, e, Some(f))?
        .ok_or_else(|| SolidError::invalid_input(OP, "the edge does not bound the face"))?;
    let mut uses: Vec<Option<FaceuseId>> = Vec::new();
    for u in edge::edgeuses(brep, e, None, None)? {
        if eu::face(brep, u)? == Some(f) {
            let fu = eu::faceuse(brep, u)?;
            if uses.contains(&fu) {
                return Err(SolidError::invalid_input(
                    OP,
                    "a seam: the face lies on both sides",
                ));
            }
            uses.push(fu);
        }
    }
    let ivl = brep.edge(e)?.interval;
    // halves first: no overflow for a huge finite interval (brett19 on #22066)
    let t = 0.5 * ivl.min() + 0.5 * ivl.max();
    if !t.is_finite() {
        return Err(SolidError::invalid_input(OP, "edge interval not finite"));
    }
    Ok(evaluate_binormal(k, brep, eu, t, true, &BinormalOptions::default())?.binormal)
}

/// Where a planar face lies along `direction` when it is square to it: the signed distance from
/// `origin` to the face's plane along the unit `direction`, measured at `on_face`, a point of the
/// face (its centroid). `normal` is the face's unit normal with its proved `normal_bound`.
/// `None` when the normal is not parallel to `direction`: its cross with the unit direction is
/// longer than `normal_bound` plus the kernel's model tolerance ([`MODEL_TOL`], `NL_MTOL`), the
/// tilt below which the kernel takes two directions for the same.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for a `direction` of no length or a value that is not finite.
pub fn face_square_level(
    normal: Vec3,
    normal_bound: f64,
    on_face: Point3,
    direction: Vec3,
    origin: Point3,
) -> Result<Option<f64>> {
    let d = direction.unitize()?;
    let tilt = normal.cross(d).length();
    if !tilt.is_finite() || !normal_bound.is_finite() {
        return Err(SolidError::invalid_input(
            OP,
            "the normal or its bound is not finite",
        ));
    }
    if tilt > normal_bound + MODEL_TOL {
        return Ok(None);
    }
    Ok(Some(Vec3::between(origin, on_face).dot(d)))
}

#[cfg(test)]
#[path = "api_queries__face_square_level_tests.rs"]
mod face_square_level_tests;

/// How far from unit length a unit direction may be.
const UNIT_AXIS_TOL: f64 = 1e-9;

/// Whether `v` is a unit direction: finite, its squared length within [`UNIT_AXIS_TOL`] of 1.
fn is_unit_direction(v: Vec3) -> bool {
    [v.x, v.y, v.z].iter().all(|c| c.is_finite())
        && (v.length_squared() - 1.0).abs() <= UNIT_AXIS_TOL
}

/// The unit direction along `v`, of any length (not upstream: an application's direction, as a
/// sketch plane's normal carries it).
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for a `v` that is not finite or has no length.
pub fn unit_direction(v: Vec3) -> Result<Vec3> {
    let refused =
        || SolidError::invalid_input(OP, "a direction that is not finite or has no length");
    if ![v.x, v.y, v.z].iter().all(|c| c.is_finite()) {
        return Err(refused());
    }
    let unit = v.unitize().map_err(|_| refused())?;
    if is_unit_direction(unit) {
        Ok(unit)
    } else {
        Err(refused())
    }
}

/// The distance within which a point given by an application matches a vertex of a body:
/// ten times the larger of the body's largest tolerance (`largest_tolerance`, its own or an
/// edge's) and 1e-9 of its `size` (not upstream: the matching of a surface extrude's start
/// corners to the vertices of its walls).
pub fn vertex_match_tolerance(largest_tolerance: f64, size: f64) -> f64 {
    largest_tolerance.max(size * 1e-9) * 10.0
}

/// The part of edge use `eu`'s binormal (pointing into its face) that leads away from `foot`, at
/// the fraction `fraction` of its edge's interval: along the unit direction from `foot` to the
/// edge's point there ([`evaluate_binormal`], 3D only). `None` where that point is `foot`, so
/// nothing leads away from it. Not upstream (whether a face runs on away from a point across one
/// of its edges).
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for a `fraction` or `foot` that is not finite, or a binormal that
/// is not; those of [`evaluate_binormal`].
pub fn edgeuse_binormal_away_from(
    k: &Kernel,
    brep: &mut Brep,
    eu: EdgeuseId,
    fraction: f64,
    foot: Point3,
) -> Result<Option<f64>> {
    if !(fraction.is_finite() && [foot.x, foot.y, foot.z].iter().all(|c| c.is_finite())) {
        return Err(SolidError::invalid_input(
            OP,
            "a fraction or point that is not finite",
        ));
    }
    let e = brep
        .edgeuse(eu)?
        .edge
        .ok_or_else(|| SolidError::invalid_input(OP, "edge use without an edge"))?;
    let t = brep.edge(e)?.interval.evaluate(fraction);
    let at = evaluate_binormal(k, brep, eu, t, true, &BinormalOptions::default())?;
    let Ok(away) = unit_direction(at.point - foot) else {
        return Ok(None);
    };
    let part = at.binormal.dot(away);
    if !part.is_finite() {
        return Err(SolidError::invalid_input(OP, "binormal not finite"));
    }
    Ok(Some(part))
}

#[cfg(test)]
#[path = "api_queries__unit_direction_tests.rs"]
mod unit_direction_tests;

/// One sample of [`edge_face_gap_samples`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EdgeFaceGapSample {
    /// The edge curve's parameter.
    pub edge_parameter: f64,
    /// The curve's point there, as evaluated.
    pub edge_point: Point3,
    /// The surface's (u, v) the drop found.
    pub face_uv: Point2,
    /// The surface's point there, as evaluated (rounded: not a proved point of S).
    pub face_point: Point3,
    /// The distance between the two evaluated points, with its proved rounding bound.
    pub distance: Distance,
    /// A proved upper bound on the distance from `edge_point` to the surface S
    /// ([`crate::query::normal`]): the largest distance from `edge_point` to the
    /// enclosure of the exact S(`face_uv`). `None` where S(`face_uv`) is not enclosed: a
    /// kind [`crate::query::normal::surface_point`] refuses, or a point where it does not
    /// prove the net's weight positive (its `Degenerate`); the sample is then a sample
    /// only, and the other samples keep their bounds.
    pub surface_bound: Option<f64>,
}

/// The samples of SMLib's edge/face gap function (`SmCrvSrfGapFunction` with 20
/// samples over the edge interval, as `SmEdgeuse::CalcMaxEdgeFaceGap` builds it) for
/// edge `e`'s curve and face `f`'s surface, over that surface's own domain; the edge
/// and face need not be adjacent (not upstream as a query).
///
/// What is proved, per sample: `distance` is the distance between the two evaluated
/// points within its bound; `surface_bound`, where present, is an upper bound on the
/// distance from `edge_point` to the surface, from the enclosure of the exact
/// S(`face_uv`) (the evaluated `face_point` is rounded, so `distance` alone bounds
/// nothing about S). What is not proved: that the drop found the nearest surface point
/// (the sample may overestimate the gap), that `edge_point` is the curve's exact point,
/// or that the largest sample is the largest gap along the edge (the curve is sampled,
/// not bounded between the samples).
///
/// # Errors
///
/// [`SolidError::NotFound`] for a dangling id; [`SolidError::InvalidInput`] for an
/// edge without a curve, a face without a surface, or an empty interval; those of
/// [`GapFunction::build_sample_set`], [`point_distance`] and
/// [`crate::query::normal::surface_point`] other than its refusal of a kind or of a point
/// (those make a sample's `surface_bound` `None`).
pub fn edge_face_gap_samples(
    k: &Kernel,
    brep: &Brep,
    e: EdgeId,
    f: FaceId,
) -> Result<Vec<EdgeFaceGapSample>> {
    let interval = brep.edge(e)?.interval;
    let curve = brep
        .edge(e)?
        .curve
        .as_ref()
        .ok_or_else(|| SolidError::invalid_input(OP, "edge without a curve"))?;
    let surface = brep
        .face(f)?
        .surface
        .as_ref()
        .ok_or_else(|| SolidError::invalid_input(OP, "face without a surface"))?;
    if interval.max().partial_cmp(&interval.min()) != Some(core::cmp::Ordering::Greater) {
        return Err(SolidError::invalid_input(OP, "empty edge interval"));
    }
    // The tolerance only classifies the samples (in or out of tolerance); it changes no
    // distance.
    let tol = context_xsect_tol_3d(k, None, SmallTopoType::NormalSize);
    let mut gaps = GapFunction::crv_srf(tol, curve, &interval, surface, 20);
    gaps.build_sample_set(k, false)?;
    gaps.samples()
        .iter()
        .map(|s| {
            Ok(EdgeFaceGapSample {
                edge_parameter: s.this_param().x,
                edge_point: s.this_pos(),
                face_uv: s.other_param(),
                face_point: s.other_pos(),
                distance: point_distance(s.this_pos(), s.other_pos())?,
                surface_bound: surface_bound(k, surface, s.this_pos(), s.other_param())?,
            })
        })
        .collect()
}

/// A proved bound on how far the trims of edge `e` stand from it (not upstream as a
/// query): for every use of the edge that stores a trim, and every parameter of the edge's
/// interval, the use's face at the trim is within the returned distance of the edge's curve
/// ([`crate::blend::blend_corner::proved_trim::proved_trim_gap`]: enclosed, rounding
/// counted, a round kept as its definition read on its net with the net's bound added).
/// `None` where a trim is not proved within `within`; 0 for an edge none of whose uses
/// stores a trim.
///
/// # Errors
///
/// [`SolidError::NotFound`] for a dangling id; [`SolidError::InvalidInput`] for an edge
/// without a curve, a use with a trim on a face without a surface, or an empty interval;
/// those of the enclosure.
pub fn edge_trim_gap_bound(k: &Kernel, brep: &Brep, e: EdgeId, within: f64) -> Result<Option<f64>> {
    let interval = brep.edge(e)?.interval;
    let curve = brep
        .edge(e)?
        .curve
        .as_ref()
        .ok_or_else(|| SolidError::invalid_input(OP, "edge without a curve"))?;
    if interval.max().partial_cmp(&interval.min()) != Some(core::cmp::Ordering::Greater) {
        return Err(SolidError::invalid_input(OP, "empty edge interval"));
    }
    let mut largest = 0.0_f64;
    for &used in &brep.edge(e)?.edgeuses {
        let Some(trim) = brep.edgeuse(used)?.uv_trim_curve.as_ref() else {
            continue;
        };
        let surface = eu::face(brep, used)?
            .map(|f| brep.face(f))
            .transpose()?
            .and_then(|f| f.surface.as_ref())
            .ok_or_else(|| SolidError::invalid_input(OP, "a trim on a face without a surface"))?;
        let Some(gap) = crate::blend::blend_corner::proved_trim::proved_trim_gap(
            k, surface, trim, curve, interval, within,
        )?
        else {
            return Ok(None);
        };
        largest = largest.max(gap);
    }
    Ok(Some(largest))
}

/// The largest distance from `p` to the enclosure of S(`uv`), rounded up; `None` where
/// S(`uv`) is not enclosed ([`crate::query::normal::surface_point`]'s `Unsupported` and
/// `Degenerate`: that sample has no bound, the query goes on).
fn surface_bound(k: &Kernel, surface: &Surface, p: Point3, uv: Point2) -> Result<Option<f64>> {
    use crate::blend::fillet_section::interval::{cmax, round_up, Ivl};
    let s = match crate::query::normal::surface_point(k, surface, uv) {
        Ok(s) => s,
        Err(SolidError::Unsupported { .. } | SolidError::Degenerate { .. }) => return Ok(None),
        Err(e) => return Err(e),
    };
    let far = |x: f64, c: Ivl| {
        let m = cmax(
            (Ivl::from(x) - Ivl::from(c.lo)).mag(),
            (Ivl::from(x) - Ivl::from(c.hi)).mag(),
        );
        let m = Ivl::from(round_up(m));
        m * m
    };
    let b = round_up((far(p.x, s[0]) + far(p.y, s[1]) + far(p.z, s[2])).sqrt().hi);
    Ok(b.is_finite().then_some(b))
}

#[cfg(test)]
#[path = "api_queries_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
