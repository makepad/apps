//! Proto topology, part 2: creating, finding, combining and resolving proto vertices,
//! proto edges and their definitions, the imprint of vertex and edge definitions into
//! both B-reps, and the updates of the proto topology after an imprint split an edge
//! or a face.
//!
//! Upstream: `source/SMLib/src/SmProtoTopology.cpp`, `source/SMLib/inc/SmProtoTopology.h`.
//!
//! | Rust | Upstream |
//! |------|----------|
//! | [`ProtoBrep`] | the B-rep members these functions read through `SmEdge*` / `SmFace*` / `SmVertex*` (`GetInterval`, `GetCurve`, `GetTolerance`, `GetUVDomain`, `SetUVDomain`, `GetSurface`, `GetEdgeuseOfFace`, `IsConnectedToFace`), `SmCurve::Copy`'s allocation, and the B-rep edits of `SmPointClassification::MergeIntoObject` ([`ProtoBrep::merge_point_class_into_brep`]) |
//! | [`ProtoTopologyManager::imprint_vertex_definition`] | `SmVertexDefinition::Imprint` |
//! | [`ProtoTopologyManager::imprint_edge_definition`] | `SmEdgeDefinition::Imprint` |
//! | [`ProtoTopologyManager::resolve_proto_vertex`] | `SmProtoVertex::Resolve` |
//! | [`ProtoTopologyManager::add_vertex_definition_from_pcs`] | `SmProtoVertex::AddVertexDefinition(SmPointClassification&, SmPointClassification&, ..)` |
//! | [`ProtoTopologyManager::find_matching_edge_definition`] | `SmProtoEdge::FindMatchingEdgeDefinition` |
//! | [`ProtoTopologyManager::add_edge_definition`] | `SmProtoEdge::AddEdgeDefinition(SmEdgeDefinition*)` |
//! | [`ProtoTopologyManager::add_edge_definition_from_intervals`] | `SmProtoEdge::AddEdgeDefinition(const SmCurveInterval&, const SmCurveInterval&)` |
//! | [`ProtoTopologyManager::combine_proto_edge`] | `SmProtoEdge::CombineProtoEdge` |
//! | [`ProtoTopologyManager::resolve_proto_edge`] | `SmProtoEdge::Resolve` |
//! | [`ProtoTopologyManager::create_vertex_definition`] | `SmProtoTopologyManager::CreateVertexDefinition` |
//! | [`ProtoTopologyManager::create_proto_vertex`] | `SmProtoTopologyManager::CreateProtoVertex` |
//! | [`ProtoTopologyManager::find_or_create_proto_vertex`] | `SmProtoTopologyManager::FindOrCreateProtoVertex` |
//! | [`ProtoTopologyManager::find_proto_edge`] | `SmProtoTopologyManager::FindProtoEdge` |
//! | [`ProtoTopologyManager::create_proto_edge`] | `SmProtoTopologyManager::CreateProtoEdge` |
//! | [`ProtoTopologyManager::remove_edge_definition`] | `SmProtoTopologyManager::RemoveEdgeDefinition` |
//! | [`ProtoTopologyManager::update_edges`] | `SmProtoTopologyManager::UpdateEdges` |
//! | [`ProtoTopologyManager::update_faces`] | `SmProtoTopologyManager::UpdateFaces` |
//! | [`ProtoTopologyManager::can_combine_vertex_definitions`] | `SmProtoTopologyManager::CanCombineVertexDefinitions` |
//! | [`ProtoBrep::brep_make_edge_in_face`], [`make_edge_in_face_in_context`] | `SmBrep::MakeEdgeInFace` of `SmEdgeDefinition::Imprint` on `GetWhichBrep(i)` |
//!
//! Deviations:
//! - **B-rep access.** The topology objects are the caller's handles `O`, as in
//!   [`p1`](super::p1). The stored members of edges, faces and vertices these functions
//!   read or write, the two connectivity walks of `UpdateFaces`, and the allocation of
//!   curve copies go through [`ProtoBrep`], which the owner of the B-reps implements
//!   (upstream reaches them through the pointers). `SmTol::GetZoneTol3d` of a vertex,
//!   edge or face is [`ProtoBrep::topology_tolerance`]; of any other object
//!   [`object_zone_tol_3d`].
//! - **Imprinting into a face.** `SmBrep::MakeEdgeInFace` of `SmEdgeDefinition::Imprint`
//!   is [`ProtoBrep::brep_make_edge_in_face`]: the owner runs part 5's arena entry point
//!   on the B-rep behind its handles (most through [`make_edge_in_face_in_context`]),
//!   which checks that B-rep's own `m_bEditingEnabled`. The curves it consumes are
//!   passed by value (the definition's 3D curve is cloned out of the owner's store,
//!   where its handle stays valid for the later `Copy` for B-rep 2, as upstream's
//!   pointer does); `SM_CAST_PTR(SmBSplineCurve, m_pXSectUVCurve<i>)` passes the UV
//!   curve only when it is of a B-spline kind.
//! - **Deleted curves.** Functions that delete curves (through `Destruct` or the
//!   destructors) return the handles deleted, as in [`p1`](super::p1).
//! - **Undefined behaviour upstream** is [`SolidError::InvalidInput`]: dereferencing a
//!   null or deleted object (UB-117, UB-118), and the reads of an
//!   uninitialised position, gap or tangent after an ignored failure (of
//!   `sm_FindPositionFromPCs` in `CreateVertexDefinition` and `CreateProtoVertex`, UB-115;
//!   of the mid tangents in `AddEdgeDefinition`, UB-116).
//! - **Leaks.** On the error returns of `CreateProtoEdge`, `AddEdgeDefinition` (from
//!   intervals) and `Imprint` upstream leaks the proto edge or curve copies it made; the
//!   checks are done before anything is made, so nothing is leaked.
//! - **Out-params** become return values: `AddVertexDefinition`'s definition and
//!   created flag, `FindOrCreateProtoVertex`'s created flag, `FindProtoEdge`'s
//!   identical flag, `CanCombineVertexDefinitions`' choice (its `SM_ERR_NULL_POINTER`
//!   return leaves the choice 0). `FindMatchingEdgeDefinition`'s `rbRev` is always
//!   `FALSE` upstream and dropped.
//! - **Curve intervals** are passed with the classification they belong to (upstream
//!   reaches it through the interval's back pointer; `SmCurveInterval::GetCurve` is the
//!   classification's curve).
//! - **Not upstream: no split on a vertex** (tangency-labs/solidcore#480).
//!   `SmProtoEdge::Resolve` splits a proto edge that runs from a proto vertex back to
//!   itself along an open curve longer than `2 * m_dTol` by adding a vertex definition
//!   that copies the first one's classifications. `CanCombineVertexDefinitions` has
//!   just merged definitions up to `5 * (tol1 + tol2)` apart into that proto vertex,
//!   keeping the one on a vertex. When the copied definition is on a vertex in either
//!   B-rep, both ends land on that one vertex there (moved twice, to their midpoint)
//!   while the other B-rep gets a short edge between two vertices; the merge then
//!   fails in `MakeFaceuse` (a union whose coplanar faces' rims cross 4e-5 to 2e-4 mm
//!   from a vertex, `SM_ERR`), or returns a body whose loops gap by the curve's length
//!   (a box corner inside a sphere by less than the summed tolerances). So
//!   [`ProtoTopologyManager::resolve_proto_edge`] treats such a proto edge as
//!   degenerate instead, as upstream does for one shorter than `2 * m_dTol`, when the
//!   whole curve stays within its ends' reach of the definition (a certain hull of the
//!   curve, `curve_piece_within`); a curve that leaves it is refused. The `SM_ERR` trigger
//!   is confirmed on the C++ build (WR-214); the failing body is Rust-measured.
//! - **Not upstream (WR-306, #1058).** [`ProtoTopologyManager::resolve_proto_edge`] also
//!   treats a proto edge from a proto vertex back to itself as degenerate when its curve
//!   ends find one vertex definition and every definition's curve provably lies within that
//!   definition's tolerance of its position (a certified hull, `curve_piece_within`), and
//!   marks the proto vertex as having absorbed it; the Boolean's `ImprintIntersections`
//!   then fits that vertex to its edges. The SMLib fork's fix bounded the curve's length by
//!   twice the proto vertex's containment radius instead, which is at least the capture
//!   distance (0.01 in the Boolean), so it absorbed real closed curves (a circle of radius
//!   1e-3) and replaced upstream's `2 * m_dTol` test instead of adding to it.
//! - **Not upstream (WR-579, #1517).** [`ProtoTopologyManager::resolve_proto_edge`]
//!   splits a proto edge from a proto vertex back to itself whose curve ends find two of
//!   its definitions at each other definition of that proto vertex lying on the curve,
//!   then resolves the proto vertex (the SMLib fork's tangency-labs/smlib@9eec159);
//!   upstream keeps the edge whole past that vertex.
//! - **Not upstream (WR-580, #1519; the SMLib fork's tangency-labs/smlib@81cd61a).**
//!   [`ProtoTopologyManager::imprint_edge_definition`] takes an edge Brep2's face already
//!   has between the definition's two vertices along its curve as the definition's edge
//!   there instead of making a second one; upstream makes it, and the merge leaves
//!   coincident edges. The fork finds the edge with `SmTools::FindCoincidentEdge` (30
//!   samples); here the two whole curves must be proved within tolerance on control points
//!   (`curve_runs_along`).
//! - **Not upstream ("One edge or two", docs/booleans.md; own design).**
//!   [`ProtoTopologyManager::imprint_edge_definition`] first takes an edge the face of
//!   either B-rep already has between the definition's two vertices when the two are
//!   proved one curve by enclosure, each within the two's tolerance plus the edge's own
//!   ([`ProtoBrep::face_edge_proved_along`], [`crate::curve::proximity`]); WR-580's
//!   control-point bound above is the fallback in Brep2.
//! - **Not upstream (WR-619, #1794; own design).**
//!   [`ProtoTopologyManager::imprint_edge_definition`] makes no edge for a definition whose ends
//!   are one proto vertex and one vertex in each B-rep, along a speck within that vertex's
//!   tolerance and the definition's own (an enclosure over the curve's control points, never
//!   samples), when another definition of its proto edge is
//!   imprinted between two distinct vertices in each B-rep (`collapsed_beside_sibling`);
//!   upstream makes a closed edge on that vertex.
//! - **Not upstream: exactly placed definitions combine within their tolerances.**
//!   `CanCombineVertexDefinitions` (`sdTolFactor`) and `CanCombineEdgeDefinitions` combine
//!   two connected definitions within 5 times their summed tolerances. When both
//!   definitions are exactly placed (`exactly_placed`: every source object a vertex, an edge
//!   on a line or a face on a plane, and an edge definition's curve a line) the radius is
//!   the sum itself ([`EXACT_TOL_FACTOR`]): their positions are exact to rounding, and two
//!   of them farther apart are distinct points, so the larger radius deleted a real
//!   crossing (a crossing 4.8e-5 from a vertex definition with 1e-5 tolerances, the
//!   flange-corner case; a line 7.5e-5 from another, `wr_614`). Definitions an inexact
//!   solve placed keep upstream's factor.
//!   A crossing of two edges at a corner both operands have, one of them coincident with the
//!   other's neighbour, is that corner at any distance along the edges, unless faces of the
//!   two edges are flush (#31189,
//!   `ProtoTopologyManager::crossing_at_shared_corner`).
//! - **Not upstream: ends fitted to proto vertices (WR-452, WR-453, #435, #410).**
//!   [`ProtoTopologyManager::imprint_edge_definition`] first fits each end of the definition's
//!   interval to its proto vertex where `imprint_ends`'s checks pass (the SMLib fork's
//!   thread-groove fixes, tangency-labs/smlib b43876f, and the continuation a8caccd; the
//!   flag `imprint_extends_edge_to_proto_vertex` was retired by #14246).
//! - **Not upstream: one trim interval** (WR-767, tangency-labs/solidcore#3214).
//!   [`ProtoTopologyManager::create_proto_edge`] trims the 3D curve and its uv curves to the
//!   one interval none of their trims snaps (`exact_pieces::common_trim_interval`); upstream
//!   trims them in turn with one interval, and the edge can end past its 3D curve.
//! - **Not upstream: a proto edge combined the other way keeps its ends** (#18546).
//!   [`ProtoTopologyManager::combine_proto_edge`] compares `other`'s ends with `pe`'s start
//!   with start and end with end, as upstream, unless `other` runs from `pe`'s end to its
//!   start: then no end moves. Upstream moves both ends: it unlists `other` at each, points
//!   its start at `pe`'s start and its end at `pe`'s end, which no longer list it, and
//!   lists `pe` there once more. The `RemoveProtoEdge` that follows in
//!   `SplitIntersectingProtoEdges` then fails at both ends (an overlap running the other
//!   way); upstream drops that status, passing it on (as the fork does) would make it
//!   the boolean's error. An end that is genuinely another proto vertex still moves as
//!   upstream.
//! - `UpdateEdges` trims a definition at the split point; its alternative of splitting
//!   the proto edge (`SmProtoEdge::Split`) sits behind `static constexpr SmBoolean
//!   cbiDoSplit = FALSE` and is not ported.
//! - The `SM_DEBUG_CODE` blocks (dumps, drawing) are not ported; release `SM_ASSERT`s
//!   are expression statements whose only effect is the dereference they make.
//! - **Proto faces in `UpdateFaces`.** Not sorted between the split face's children:
//!   nothing reads that sorting (see [`ProtoTopologyManager::update_faces`]), so neither
//!   its edge use binormals (`SmEdgeuse::EvaluateBinormal`) nor its classifications of
//!   coincident proto edges are made.
//! - **Recursion.** None.

use cad_geom::interval::{box3, Ivl};

use crate::curve::curve::p1::GlobalPointSolveOptions;
use crate::curve::curve::p2::BSPLINE_CURVE_TYPE;
use crate::curve::curve::p2::{Curve, CurveKind};
use crate::error::boolean::BooleanFailure;
use crate::error::topology::TopologyFailure;
use crate::error::EntityRef;
use crate::error::{Result, SolidError};
use crate::geom::extent1d::Extent1d;
use crate::geom::extent2d::Extent2d;
use crate::geom::global_solver::{SolutionRequested, SolverOperation};
use crate::geom::solution_array::{ObjectKind, SolutionObject};
use crate::geom::tol::{xsect_tol3d, zone_tol3d, ScaledZero};
use crate::intersect::curve_class::p3::curve_runs_along;
use crate::intersect::curve_class::p6::MergeContext;
use crate::intersect::curve_class::{CurveClassification, CurveInterval};
use crate::intersect::point_class::{
    object_zone_tol_3d, ClassObject, ClassObjectKind, MergeOutputs, PointClassType,
    PointClassification,
};
use crate::kernel::Kernel;
use crate::math::{max2, max3, max4, min2, Point2, Point3, Vec3, EFF_ZERO};
use crate::nurbs::b_spline_curve_n_lib::TrimMode;
use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
use crate::nurbs::math::{gamma, NOW, NOZ};
use crate::surface::surface::exact_pieces::{common_trim_interval, trim_unsnapped};
use crate::surface::surface::p2::SurfaceKind;
use crate::topology::brep::p5::{make_edge_in_face_in, EdgeInFace};
use crate::topology::VertexId;

mod imprint_ends;

use super::p1::proto::{
    are_connected, can_imprint, find_position_from_pcs, seam_curve, topo_dimension, ED_TOL_FACTOR,
};
use super::p1::{
    EdgeDefId, EdgeDefinition, ProtoEdgeId, ProtoGeometry, ProtoTopology, ProtoTopologyManager,
    ProtoVertex, ProtoVertexId, SeamStraddle, VertexDefId, VertexDefinition,
};

const OP: &str = "topology::proto_topology::p2";
const OP_IMPRINT_VD: &str =
    "topology::proto_topology::p2::ProtoTopologyManager::imprint_vertex_definition";
const OP_IMPRINT_ED: &str =
    "topology::proto_topology::p2::ProtoTopologyManager::imprint_edge_definition";
const OP_ADD_VD: &str =
    "topology::proto_topology::p2::ProtoTopologyManager::add_vertex_definition_from_pcs";
const OP_CREATE_PE: &str = "topology::proto_topology::p2::ProtoTopologyManager::create_proto_edge";
const OP_UPDATE_EDGES: &str = "topology::proto_topology::p2::ProtoTopologyManager::update_edges";
const OP_COMBINE_VD: &str =
    "topology::proto_topology::p2::ProtoTopologyManager::can_combine_vertex_definitions";
const OP_RESOLVE_PE: &str =
    "topology::proto_topology::p2::ProtoTopologyManager::resolve_proto_edge";
const OP_RESOLVE_PV: &str =
    "topology::proto_topology::p2::ProtoTopologyManager::resolve_proto_vertex";

/// A unit direction enclosed from the definition of a straight seam. A polynomial
/// degree-one span with two control points is the same segment as an analytic line.
fn straight_seam_axis(curve: &Curve) -> Option<box3::Box3> {
    let direction = match curve.kind() {
        CurveKind::Line(line) => box3::boxed(line.line_vector().to_array()),
        CurveKind::BSpline(spline) => {
            let nurb = spline.nurb_ref().ok()?;
            let [a, b] = nurb.cpts() else {
                return None;
            };
            if nurb.degree() != 1 || a.w != NOW || b.w != NOW || a.z == NOZ || b.z == NOZ {
                return None;
            }
            box3::subtract(box3::boxed([b.x, b.y, b.z]), box3::boxed([a.x, a.y, a.z]))
        }
        _ => return None,
    };
    let scale = direction
        .into_iter()
        .map(|x| x.lo.abs().max(x.hi.abs()))
        .fold(0.0, f64::max);
    if !(direction.iter().all(|x| x.is_finite()) && scale.is_finite() && scale > 0.0) {
        return None;
    }
    let scaled = direction.map(|x| x.div_ulp(Ivl::from(scale)));
    let length = box3::norm(scaled);
    (length.is_finite() && length.lo > 0.0).then(|| scaled.map(|x| x.div_ulp(length)))
}

/// Twice this bound, maximised over the hull points, bounds the projected diameter.
fn seam_projection_offset(axis: box3::Box3, centre: Point3, point: Point3, error: f64) -> f64 {
    let delta = box3::subtract(
        box3::boxed(point.to_array()),
        box3::boxed(centre.to_array()),
    );
    // The error encloses each coordinate. Widen in the vertex's frame before projecting.
    let delta = delta.map(|x| x + Ivl::new(-error, error));
    let projection = box3::dot(delta, axis);
    projection.lo.abs().max(projection.hi.abs())
}

/// `sdTolFactor` of `CanCombineVertexDefinitions`: the distance allowed between two
/// combinable vertex definitions, in units of their summed tolerances. Upstream's, kept
/// for definitions an inexact solve placed (`exactly_placed`). The curve classification reads
/// it too, to tell whether a short run's vertex would be combined with the points beside it
/// (`CurveClassification::run_vertex_is_crowded`).
pub(crate) const VD_TOL_FACTOR: f64 = 5.0;

/// Not upstream: the distance allowed between two combinable definitions (vertex or edge)
/// that are both exactly placed (`exactly_placed`), in units of their summed tolerances.
/// Their positions are closed-form intersections of linear objects, exact to rounding, so
/// two of them are one point (one curve) exactly when their tolerance balls (tubes) meet:
/// farther apart than the sum of their tolerances they are distinct by the kernel's own
/// identity radius, the intersection tolerance (`xsect_tol_3d_from_zones`), and combining
/// them deletes a real crossing (`docs/validity-and-tolerances.md` §5.1).
pub(crate) const EXACT_TOL_FACTOR: f64 = 1.0;

/// The B-rep side of the proto topology: the members of the caller's edges, faces and
/// vertices these functions read or write, and the store new curves go to.
///
/// Every method answers for a live handle of the kind it names; `None` is an unknown
/// handle or one of another kind (a dereference of a bad pointer upstream).
pub trait ProtoBrep<O>: ProtoGeometry<O> + ProtoTopology<O> {
    /// `SmEdge::GetInterval`.
    fn edge_interval(&self, edge: O) -> Option<Extent1d>;
    /// `SmEdge::GetCurve`: the handle of the edge's curve (`Some(None)` for none).
    fn edge_curve(&self, edge: O) -> Option<Option<O>>;
    /// `GetTolerance` of a vertex, edge or face (the stored zone tolerance).
    fn topology_tolerance(&self, topo: O) -> Option<f64>;
    /// `SmFace::GetUVDomain`.
    fn face_uv_domain(&self, face: O) -> Option<Extent2d>;
    /// Trim-derived UV domain with native's ignored ordinary status. Retains the
    /// initialized or partial domain on failure.
    ///
    /// # Errors
    ///
    /// Invalid or stale owning-face handles and genuine unported callees.
    fn face_trim_uv_domain(&mut self, k: &Kernel, face: O) -> Result<Extent2d>;
    /// The actual (possibly partial) UV point classification with the native
    /// `PointClassify(uv, tolerance, TRUE, TRUE, pc)` flags and ignored ordinary status.
    ///
    /// # Errors
    ///
    /// Invalid or stale owning-face handles and genuine unported callees.
    fn face_point_classify_uv(
        &mut self,
        k: &Kernel,
        face: O,
        uv: Point2,
        source_tolerance: f64,
    ) -> Result<PointClassType>;
    /// `SmFace::SetUVDomain`.
    fn set_face_uv_domain(&mut self, face: O, domain: Extent2d) -> Option<()>;
    /// `SmFace::GetSurface`: the handle of the face's surface (`Some(None)` for none).
    fn face_surface(&self, face: O) -> Option<Option<O>>;
    /// `SmEdge::GetEdgeuseOfFace`: the edge's use bounding `face`, if any.
    ///
    /// # Errors
    ///
    /// Those of the implementation's topology walk.
    fn edge_edgeuse_of_face(&self, edge: O, face: O) -> Result<Option<O>>;
    /// `SmEdge::IsConnectedToFace`.
    ///
    /// # Errors
    ///
    /// Those of the implementation's topology walk.
    fn edge_is_connected_to_face(&self, edge: O, face: O) -> Result<bool>;
    /// Stores a new curve (an `SmCurve::Copy`) and returns its handle; `None` when the
    /// store is full.
    fn insert_curve(&mut self, curve: Curve) -> Option<O>;
    /// `SmVertex::GetCommonEdges` (read by `topology.proto_topology_p3`).
    ///
    /// # Errors
    ///
    /// Those of the implementation's topology walk.
    fn vertex_common_edges(&self, v1: O, v2: O) -> Result<Vec<O>>;
    /// Not upstream (docs/booleans.md, "One edge or two"): the edge of `face` between
    /// `start` and `end` that is proved to be `curve` over `interval`: the two within
    /// `tolerance` plus the edge's of each other over their whole lengths
    /// ([`crate::geom::tools::find_edge_proved_along`]). `crossing` is the face whose
    /// surface cuts `face` in `curve`, when the curve is such an intersection: a seam of
    /// `face` is the curve only within the curve's reach ("Seams and poles"). An owner
    /// with no B-rep behind its handles (the default body) has no such edge.
    ///
    /// # Errors
    ///
    /// Those of the search.
    #[allow(clippy::too_many_arguments)] // the search's in-params
    fn face_edge_proved_along(
        &self,
        _k: &Kernel,
        _face: O,
        _start: O,
        _end: O,
        _curve: &Curve,
        _interval: Extent1d,
        _tolerance: f64,
        _crossing: Option<O>,
    ) -> Result<Option<O>> {
        Ok(None)
    }
    /// Not upstream (#16937; read by the topology intersector's `edges_coincide`):
    /// `SmTools::FindCoincidentEdge` over `face`'s edges (`SmFace::GetEdges`) for an edge
    /// between `start` and `end` whose geometry lies along `curve` over `interval` within
    /// `tolerance`. Returns the first such edge and its sampled maximum deviation.
    ///
    /// # Errors
    ///
    /// Those of the search; an owner with no B-rep behind its handles (the default body)
    /// returns [`SolidError::Unported`] under a `harness:` label.
    #[allow(clippy::too_many_arguments)] // FindCoincidentEdge's in-params
    fn face_coincident_edge(
        &self,
        _k: &Kernel,
        _face: O,
        _start: O,
        _end: O,
        _curve: &Curve,
        _interval: Extent1d,
        _tolerance: f64,
    ) -> Result<Option<(O, f64)>> {
        Err(SolidError::unported(
            "SmTools::FindCoincidentEdge (no B-rep behind the handles)",
            "harness:proto-brep-coincident-edge",
        ))
    }
    /// Not upstream (WR-580, #1519): `SmEdge::SetTolerance(dTol, bUpdateOnlyIfLarger =
    /// TRUE, bCascadeToBndries = TRUE)` on `edge`, read when an imprint takes an edge the face
    /// already has as its definition's edge: the edge's tolerance (and its vertices') rises
    /// to the bound the two curves were proved within, as the edge it replaces would have
    /// carried it.
    ///
    /// # Errors
    ///
    /// Those of the setter; an owner with no B-rep behind its handles (the default body)
    /// returns [`SolidError::Unported`] under a `harness:` label.
    fn raise_edge_tolerance(&mut self, _k: &Kernel, _edge: O, _tolerance: f64) -> Result<()> {
        Err(SolidError::unported(
            "SmEdge::SetTolerance (no B-rep behind the handles)",
            "harness:proto-brep-edge-tolerance",
        ))
    }
    /// `SmBrep::SqueezeEdge(pEdge, pSurvivingVertex)` on the B-rep `brep` (called by
    /// `topology.proto_topology_p3` on `GetWhichBrep`): the owner of a real B-rep
    /// implements it with `topology::brep::p3::squeeze_edge`.
    ///
    /// # Errors
    ///
    /// Those of the edit; an owner with no B-rep behind its handles returns
    /// [`SolidError::Unported`] under a `harness:` label.
    fn brep_squeeze_edge(&mut self, k: &mut Kernel, brep: O, edge: O, survivor: O) -> Result<()>;
    /// `SmFace::CurveOnClassify(bDoPointClassify, cc)` with upstream's other arguments at
    /// their defaults (`FALSE`), read by `topology.proto_topology_p3`: the B-rep owner
    /// implements it with `query::face::p2::curve_on_classify`. Returns
    /// `pbOptModifiedCurve`.
    ///
    /// # Errors
    ///
    /// Those of `curve_on_classify`.
    fn face_curve_on_classify(
        &self,
        k: &Kernel,
        face: O,
        do_point_classify: bool,
        cc: &mut CurveClassification<O>,
    ) -> Result<bool>;
    /// Mutable owning-query successor. Legacy providers retain their read-only behavior;
    /// actual providers can retain lazy UV/gap updates on both success and failure.
    /// # Errors
    /// The original face classification error.
    fn face_curve_on_classify_mut(
        &mut self,
        k: &Kernel,
        face: O,
        do_point_classify: bool,
        cc: &mut CurveClassification<O>,
    ) -> Result<bool> {
        self.face_curve_on_classify(k, face, do_point_classify, cc)
    }

    /// `pCurveClassification->SetPointClassParameters(bSetMids)` of
    /// `ResolveOverlappingProtoEdges`. Upstream's point solve of a face's surface makes
    /// the face's trimmed surface cache (`smsurf_GetSurfaceCache`), so an owner that can
    /// lend its faces' B-reps overrides this with
    /// [`CurveClassification::set_point_class_parameters_mut`]; the default is the
    /// read-only [`CurveClassification::set_point_class_parameters`].
    ///
    /// # Errors
    ///
    /// Those of [`CurveClassification::set_point_class_parameters`].
    fn set_point_class_parameters_mut(
        &mut self,
        k: &Kernel,
        cc: &mut CurveClassification<O>,
        set_mids: bool,
    ) -> Result<()>
    where
        Self: Sized,
        O: ClassObject,
    {
        cc.set_point_class_parameters(k, &*self, set_mids)
    }

    /// `SmBrep::Point3DClassify(point, tolerance, bDoBoundaryIntersections, sPC)` of the
    /// B-rep `brep` names, read by `topology.proto_topology_p3`: the B-rep owner
    /// implements it with `query::brep::BrepQuery::point_3d_classify` on its B-rep and
    /// maps the classification's objects to its handles.
    ///
    /// # Errors
    ///
    /// Those of `point_3d_classify`; [`SolidError::InvalidInput`] for a handle that
    /// names no B-rep or an object without a handle.
    fn brep_point_3d_classify(
        &mut self,
        k: &Kernel,
        brep: O,
        point: Point3,
        tolerance: f64,
        boundary_intersections: bool,
    ) -> Result<PointClassification<O>>;
    /// Not upstream (#34101, #33496): `point` classified on the face or edge `topo` alone:
    /// the face, one of its edges or vertices, or the edge or one of its ends. Read by
    /// [`ProtoTopologyManager::edge_definition_split`] when the whole B-rep's
    /// classification found `found`, an object `topo` is not connected to. `other_class`
    /// is the other operand's whole-B-rep classification at `point`, used on same-shell
    /// back-to-back slits to avoid punching an interior vertex loop onto a slit face when
    /// the other operand only grazes `point` along an edge or vertex. `None` unless
    /// `found` lies on another shell of the B-rep than `topo` (two solids touching
    /// there) or across a back-to-back slit on the same shell, or when the point is not
    /// on `topo` within `tolerance`; the default (an owner with no B-rep behind its
    /// handles) has no such classification.
    ///
    /// # Errors
    ///
    /// Those of the face classification; [`SolidError::InvalidInput`] for a handle
    /// that names no face or edge.
    fn source_point_3d_classify(
        &mut self,
        _k: &Kernel,
        _topo: O,
        _found: Option<O>,
        _other_class: PointClassType,
        _point: Point3,
        _tolerance: f64,
    ) -> Result<Option<PointClassification<O>>> {
        Ok(None)
    }
    /// `pBrep->MakeEdgeInFace(pFace, pStartVtx, pEndVtx, pCurve, pTempUV, ivl, eOrient,
    /// dTol, rpNewEdge, rpNewLoop, rpNewFace)` of `SmEdgeDefinition::Imprint` on the
    /// B-rep `brep` (`GetWhichBrep`): the owner of real B-reps runs
    /// [`make_edge_in_face_in`] on the B-rep behind the handles, whose own
    /// `m_bEditingEnabled` it checks (most owners through
    /// [`make_edge_in_face_in_context`]). `curve` and `uv_curve` are consumed. Returns
    /// the new edge, loop and face, each `None` when not made.
    ///
    /// # Errors
    ///
    /// Those of the edit; [`SolidError::InvalidInput`] for a face or vertex that is not
    /// in `brep`; an owner with no B-rep behind its handles returns
    /// [`SolidError::Unported`] under a `harness:` label.
    fn brep_make_edge_in_face(
        &mut self,
        k: &Kernel,
        brep: O,
        face: O,
        start: O,
        end: O,
        curve: Curve,
        uv_curve: Option<Curve>,
        interval: Extent1d,
        orientation: OrientType,
        tolerance: f64,
    ) -> Result<(Option<O>, Option<O>, Option<O>)>;
    /// Optional metadata only, after a complete successful fresh Face/Edge
    /// imprint. The actual owner maps these handles into its notification domain.
    /// The default does nothing and does not change the edit's result.
    fn report_constructed_edge_dependency(&mut self, _target: O, _opposite: O) {}
    /// `SmEdgeuse::EvaluateBinormal(dParam, FALSE, rPt, rBinormal)` of the edge use
    /// `edgeuse` (read by `UpdateFaces`): the owner of real B-reps runs
    /// [`evaluate_binormal`](crate::topology::edgeuse::p3::evaluate_binormal) on the
    /// B-rep behind the handle (which may build the edge use's UV trim curve, as
    /// upstream) and returns the binormal.
    ///
    /// # Errors
    ///
    /// Those of `evaluate_binormal`; [`SolidError::InvalidInput`] for a handle that
    /// names no edge use; an owner with no B-rep behind its handles returns
    /// [`SolidError::Unported`] under a `harness:` label.
    fn edgeuse_evaluate_binormal(&mut self, k: &Kernel, edgeuse: O, param: f64) -> Result<Vec3>;
    /// `rPC.MergeIntoObject(srcPoint, &newEdges, &newVertices)` of
    /// `SmVertexDefinition::Imprint`: the classification's point merged into the B-rep
    /// behind its object, which upstream edits through the object's pointer (a new
    /// shell vertex, vertex loop or edge split, or the existing vertex moved by
    /// `SmVertex::SetPoint`). The owner of mutable B-reps implements it with
    /// [`merge_into_object_mut`](crate::intersect::curve_class::p6::merge_into_object_mut);
    /// the default has no mutable owning context and returns
    /// [`PointClassification::merge_into_object`]'s result.
    ///
    /// # Errors
    ///
    /// Those of the merge.
    fn merge_point_class_into_brep(
        &mut self,
        k: &mut Kernel,
        pc: &mut PointClassification<O>,
        src_point: Point3,
    ) -> Result<MergeOutputs<O>>
    where
        O: ClassObject,
    {
        pc.merge_into_object(k, src_point)
    }
}

/// The handle the curve point solves name (only the solution count and values are
/// used).
#[derive(Debug, Clone, Copy, PartialEq)]
struct CurveHandle(Extent1d);

impl SolutionObject for CurveHandle {
    fn kind(&self) -> ObjectKind {
        ObjectKind::Curve
    }

    fn natural_interval(&self) -> Option<Extent1d> {
        Some(self.0)
    }
}

/// A dereference of a null pointer or a deleted object upstream, or a read of an
/// uninitialised value (undefined behaviour).
const fn dangling(reason: &'static str) -> SolidError {
    SolidError::InvalidInput {
        operation: OP,
        reason,
    }
}

/// A status upstream ignores, except the errors that cannot be ignored here: unported
/// callees and undefined behaviour upstream.
fn ignore_soft<T>(r: Result<T>) -> Result<Option<T>> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(
            e @ (SolidError::Unported { .. }
            | SolidError::Cancelled { .. }
            | SolidError::OutOfFuel { .. }
            | SolidError::InvalidInput { .. }
            | SolidError::PortInvariant { .. }),
        ) => Err(e),
        Err(_) => Ok(None),
    }
}

/// Whether every coordinate of `p` is finite.
fn finite_point(p: Point3) -> bool {
    p.x.is_finite() && p.y.is_finite() && p.z.is_finite()
}

/// Not upstream (#16637): whether `x` lies within `tol` of the segment from `a` to `b`,
/// up to the rounding of placing a point on that segment and of this test.
///
/// The test computes the closest point `a + t·(b - a)` (`t` clamped to `[0, 1]`) and
/// accepts a distance `d` to it of at most `tol + γ_32·S`, with
/// `S = |x| + |a| + |b|`. The `γ_32·S` term is what makes every point the kernel places
/// on the segment pass for any `tol >= 0` (`find_position_from_pcs`: `a`, `b`, or
/// `(1 - f)·a + f·b` with `f` the first gap's share of the two, in `[0, 1]` when
/// neither gap is negative):
/// - That point is within `γ_3·(|a| + |b|)` of the segment: per coordinate, the
///   rounding of `1 - f`, two products and a sum is at most `γ_3·max(|a_i|, |b_i|)`.
/// - The computed `t` is off the exact projection's by at most `γ_13·|x - a| / |b - a|`
///   (the subtractions, the two dot products and the division), and clamping only
///   shrinks that. The computed closest point is within `γ_3·(2|a| + |b|)` of the
///   segment point at the computed `t`, and the distance has a relative error of
///   `γ_4`.
/// - So the computed `d` is at most `(1 + γ_4)·(γ_3 + γ_13 + 2γ_3)·S <= γ_26·S`, and
///   `γ_32` covers the rounding of `S`, of the product and of the sum with `tol`.
///
/// Underflow is not counted: it adds at most about 1.5e-154 (a segment whose squared
/// length underflows is measured from `a`). Accepting a little more than `tol` never
/// breaks a bound: the caller covers each accepted point by its own measured distance.
/// A non-finite distance or bound (an overflow) refuses.
fn within_tolerance_of_segment(x: Point3, a: Point3, b: Point3, tol: f64) -> bool {
    let ab = b - a;
    let len2 = ab.dot(ab);
    let t = if len2 > 0.0 {
        ((x - a).dot(ab) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let d = x.distance(a + t * ab);
    let bound = tol + gamma(32) * (x.length() + a.length() + b.length());
    bound.is_finite() && d <= bound
}

/// Not upstream (WR-306, #18312): whether a ball of radius `old_tol` at `before`, grown to
/// radius `grown` at `centre`, reaches a vertex at `at` with tolerance `tol` that the ball
/// before kept clear of: the two balls are certainly apart before (`old_tol + tol < D`,
/// `D` the exact distance from `before`) and may touch after (`D' <= grown + tol`, `D'`
/// from `centre`). A ball that does not grow reaches nothing new; nor does one that was
/// within a rounding of the vertex before (that overlap is not the growth's, and is left
/// as upstream leaves it).
///
/// A computed distance `d` is within `γ_4·D` of the exact one (the inputs are stored
/// points). A computed sum `s` is at least `(1 - u)` times the exact one, and the rounded
/// product `s·(1 + γ_8)` (the factor's own rounding included) is then at least `(1 + γ_4)`
/// times the exact sum. So `old·(1 + γ_8) < d` gives `old_exact < D`, and
/// `D' <= reach_exact` gives `d' <= reach·(1 + γ_8)`: the test may refuse a growth that
/// misses by a rounding, and of balls it finds apart before it never passes one that
/// reaches. A distance that overflows to infinity stands for what it proves, an exact
/// distance of at least `√MAX·(1 - γ_4)` (the squares' sum overflowed, or a difference
/// did): clear of a smaller reach, possibly reached by a larger one. A NaN distance or
/// bound reaches nothing.
fn grown_into(
    before: Point3,
    old_tol: f64,
    centre: Point3,
    grown: f64,
    at: Point3,
    tol: f64,
) -> bool {
    let margin = 1.0 + gamma(8);
    let overflowed = f64::MAX.sqrt() * (1.0 - gamma(4));
    let at_least = |d: f64| if d == f64::INFINITY { overflowed } else { d };
    let reach = (grown + tol) * margin;
    let after = centre.distance(at);
    grown.partial_cmp(&old_tol) == Some(core::cmp::Ordering::Greater)
        && (old_tol + tol) * margin < at_least(before.distance(at))
        && (after <= reach || (after == f64::INFINITY && overflowed <= reach))
}

/// `SM_CAST_PTR(SmTopology, obj)`.
fn as_topology<O: ClassObject>(o: Option<O>) -> Option<O> {
    o.filter(|o| {
        matches!(
            o.class_kind(),
            ClassObjectKind::Vertex
                | ClassObjectKind::Edge
                | ClassObjectKind::Face
                | ClassObjectKind::Loop
                | ClassObjectKind::Region
                | ClassObjectKind::Vertexuse
                | ClassObjectKind::Edgeuse
                | ClassObjectKind::Faceuse
                | ClassObjectKind::Loopuse
        )
    })
}

/// `SM_CAST_PTR(<kind>, obj)` for a topology kind.
fn as_kind<O: ClassObject>(o: Option<O>, kind: ClassObjectKind) -> Option<O> {
    o.filter(|o| o.class_kind() == kind)
}

/// `SmTol::GetZoneTol3d(const SmObject*)`: a vertex's, edge's or face's own tolerance,
/// otherwise [`object_zone_tol_3d`].
fn zone_tol_of<O: ClassObject>(
    k: &Kernel,
    brep: &impl ProtoBrep<O>,
    object: Option<O>,
) -> Result<f64> {
    match object {
        Some(o)
            if matches!(
                o.class_kind(),
                ClassObjectKind::Vertex | ClassObjectKind::Edge | ClassObjectKind::Face
            ) =>
        {
            brep.topology_tolerance(o)
                .ok_or(dangling("topology handle is unknown"))
        }
        _ => object_zone_tol_3d(k, brep, object),
    }
}

/// `SmTol::GetXSectTol3d(const SmObject*, const SmObject*)`: the sum of the two zone
/// tolerances.
fn xsect_tol_of<O: ClassObject>(
    k: &Kernel,
    brep: &impl ProtoBrep<O>,
    obj1: Option<O>,
    obj2: Option<O>,
) -> Result<f64> {
    let t1 = zone_tol_of(k, brep, obj1)?;
    let t2 = zone_tol_of(k, brep, obj2)?;
    Ok(xsect_tol3d(k, t1 + t2))
}

/// Not upstream (WR-619, condition 3 of `collapsed_beside_sibling`): when the whole of
/// `curve` over `interval` lies within `tol` of `vertex` (the curve is a speck on that
/// vertex; a real closed curve on it leaves it), returns a certified upper bound of its
/// distance from `vertex` together with the curve's start and end points.
///
/// Decided on an enclosure, never on samples: the curve over `interval` lies in the convex
/// hull of the points `Curve::piece_hull_points` gives (a line's ends, the trimmed piece's
/// control points of a B-spline or conic), and the distance from `vertex` is convex,
/// so its largest value over those points is its largest value over the curve. Every hull
/// point must be within `tol` (the tolerance comparison itself, like every capture of an end
/// by its vertex, is on the computed distance: the ends of a speck between two corners
/// `tol` apart sit on that bound). The returned gap widens each point's distance by its
/// coordinates' error `e` (at most `2 e` farther) and by the rounding of the difference
/// (`γ_1`) and the norm (`γ_3`), so it bounds the whole curve; `ImprintIntersections` grows
/// the vertex's tolerance to cover twice it. A curve of another kind proves nothing: `None`,
/// and the definition is imprinted.
///
/// # Errors
///
/// Those of the end evaluations.
pub(super) fn speck_on_vertex(
    k: &Kernel,
    curve: &Curve,
    interval: Extent1d,
    vertex: Point3,
    tol: f64,
) -> Result<Option<(f64, Point3, Point3)>> {
    let Some(hull) = curve.piece_hull_points(&interval) else {
        return Ok(None);
    };
    let mut max_gap = 0.0_f64;
    for (q, e) in hull {
        let dist = q.distance(vertex);
        // a NaN distance is refused too
        if dist.is_nan() || dist > tol {
            return Ok(None);
        }
        max_gap = max2(max_gap, (dist + 2.0 * e) * (1.0 + gamma(6)));
    }
    let start_pt = curve.evaluate_point(k, interval.min())?;
    let end_pt = curve.evaluate_point(k, interval.max())?;
    Ok(Some((max_gap, start_pt, end_pt)))
}

/// The curve behind `o` (a `NULL` dereference upstream for none).
fn curve_of<O: Copy>(brep: &impl ProtoBrep<O>, o: Option<O>) -> Result<&Curve> {
    o.and_then(|o| brep.curve(o))
        .ok_or(dangling("curve handle is null or unknown"))
}

/// Not upstream: whether two parameter points of one face lie more than half the face's
/// parameter span apart in u or in v. Two points of one proto vertex (one point) so far
/// apart in the parameters of the face they are on are near each other only across the
/// face's seam, where the parameters jump a whole period. A NaN is not across.
#[must_use]
pub fn params_across_seam(a: Point2, b: Point2, domain: &Extent2d) -> bool {
    (a.x - b.x).abs() * 2.0 > domain.u_max() - domain.u_min()
        || (a.y - b.y).abs() * 2.0 > domain.v_max() - domain.v_min()
}

/// Not upstream: whether every point a definition takes from the topology object `o` is a
/// closed-form intersection of linear objects, exact to rounding: `o` is a vertex, an edge
/// on a line or a face on a plane.
pub(crate) fn exactly_placed<O: ClassObject>(brep: &impl ProtoBrep<O>, o: Option<O>) -> bool {
    let Some(o) = o else {
        return false;
    };
    match o.class_kind() {
        ClassObjectKind::Vertex => true,
        ClassObjectKind::Edge => brep
            .edge_curve(o)
            .flatten()
            .and_then(|c| brep.curve(c))
            .is_some_and(|c| matches!(c.kind(), CurveKind::Line(_))),
        ClassObjectKind::Face => brep
            .face_surface(o)
            .flatten()
            .and_then(|s| brep.surface(s))
            .is_some_and(|s| matches!(s.kind(), SurfaceKind::Plane(_))),
        _ => false,
    }
}

/// `pEdge->GetCurve()` dereferenced.
fn edge_curve_of<O: Copy>(brep: &impl ProtoBrep<O>, edge: O) -> Result<O> {
    brep.edge_curve(edge)
        .ok_or(dangling("edge handle is unknown"))?
        .ok_or(dangling("edge has no curve"))
}

/// `SmCurve::Trim(rDomain)` (`domain` may be snapped); its status, which upstream
/// ignores, is passed on as the fork does (bcc6f01).
fn trim_curve<O: Copy>(
    k: &Kernel,
    brep: &mut impl ProtoBrep<O>,
    curve: Option<O>,
    domain: &mut Extent1d,
) -> Result<()> {
    if let Some(c) = curve {
        let crv = brep
            .curve_mut(c)
            .ok_or(dangling("curve handle is unknown"))?;
        // fork bcc6f01 (`UpdateEdges`, `SER(..->Trim(sDomain))`): passed on
        crv.trim(k, domain, TrimMode::Notify)?;
    }
    Ok(())
}

/// `SmTol::GetZoneTol3d_ForXSectResult(cpObj1, cpObj2)`: the larger zone tolerance.
fn zone_tol_for_xsect_result<O: ClassObject>(
    k: &Kernel,
    brep: &impl ProtoBrep<O>,
    obj1: O,
    obj2: O,
) -> Result<f64> {
    Ok(max2(
        zone_tol_of(k, brep, Some(obj1))?,
        zone_tol_of(k, brep, Some(obj2))?,
    ))
}

/// `GlobalPointSolve(crIvl, SM_SO_INTERSECT, crPt, dTol, &dTol, NULL, SM_SR_SINGLE,
/// rSols)` of the curve `curve`: the solution values, or `None` when the solve
/// failed.
fn edge_point_solve<O: ClassObject>(
    k: &Kernel,
    brep: &impl ProtoBrep<O>,
    curve: O,
    interval: &Extent1d,
    point: Point3,
    tol: f64,
) -> Result<Option<Vec<f64>>> {
    let crv = curve_of(brep, Some(curve))?;
    let opts = GlobalPointSolveOptions {
        target_distance: Some(tol),
        handle: Some(CurveHandle(crv.natural_interval())),
        ..GlobalPointSolveOptions::default()
    };
    let sols = ignore_soft(crv.global_point_solve(
        k,
        interval,
        SolverOperation::Intersect,
        point,
        tol,
        SolutionRequested::Single,
        &opts,
    ))?;
    Ok(sols.map(|s| {
        (0..s.len())
            .filter_map(|i| s.get(i).map(|x| x.start.solution_value))
            .collect()
    }))
}

// ---- callees in units not ported yet -------------------------------------------------------

/// `SM_CAST_PTR(SmBSplineCurve, pUVCurve)` of a definition's UV curve: a copy of the
/// curve when it is of a B-spline kind, `None` for none or another kind.
fn bspline_uv_curve<O: Copy>(brep: &impl ProtoBrep<O>, uv: Option<O>) -> Result<Option<Curve>> {
    match uv {
        None => Ok(None),
        Some(o) => {
            let c = brep
                .curve(o)
                .ok_or(dangling("UV curve handle is unknown"))?;
            Ok(c.is_kind_of(BSPLINE_CURVE_TYPE).then(|| c.clone()))
        }
    }
}

/// [`ProtoBrep::brep_make_edge_in_face`] for an owner that reaches its B-reps through a
/// [`MergeContext`] (`MergeIntervalBrep::merge_context` of the face handle): runs
/// [`make_edge_in_face_in`] on the context's B-rep, which checks that B-rep's own
/// `m_bEditingEnabled`, notifying through the context and naming the new edge's curve
/// with its `curve_ref`. `start` and `end` are the vertices in that B-rep.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for a context whose target is not a face; those of
/// [`make_edge_in_face_in`].
pub fn make_edge_in_face_in_context<O>(
    k: &Kernel,
    ctx: MergeContext<'_, O>,
    start: VertexId,
    end: VertexId,
    curve: Curve,
    uv_curve: Option<Curve>,
    interval: Extent1d,
    orientation: OrientType,
    tolerance: f64,
) -> Result<(Option<O>, Option<O>, Option<O>)> {
    let mut ctx = ctx;
    let EntityRef::Face(face) = ctx.target else {
        return Err(SolidError::invalid_input(
            OP,
            "MakeEdgeInFace target is not a face",
        ));
    };
    let mut out = EdgeInFace::default();
    make_edge_in_face_in(
        k,
        ctx.brep,
        Some(face),
        Some(start),
        Some(end),
        curve,
        uv_curve,
        interval,
        orientation,
        tolerance,
        &mut out,
        &mut ctx.notifications,
        ctx.curve_ref,
    )?;
    Ok((
        out.edge.map(|e| (ctx.handle)(EntityRef::Edge(e))),
        out.loop_.map(|l| (ctx.handle)(EntityRef::Loop(l))),
        out.face.map(|f| (ctx.handle)(EntityRef::Face(f))),
    ))
}

/// `sm_ClassifyParamOnFaces`: first matching face interior, or zero.
fn classify_param_on_faces<O: ClassObject>(
    k: &Kernel,
    brep: &mut impl ProtoBrep<O>,
    uv: Point2,
    zone_tol_3d: f64,
    face1: O,
    domain1: &Extent2d,
    face2: O,
    domain2: &Extent2d,
) -> Result<i32> {
    let in_face1 = domain1.contains_point(uv, EFF_ZERO);
    let in_face2 = domain2.contains_point(uv, EFF_ZERO);
    if in_face1 && !in_face2 {
        return Ok(1);
    }
    if !in_face1 && in_face2 {
        return Ok(2);
    }
    let tolerance = if zone_tol_3d > EFF_ZERO {
        zone_tol_3d
    } else {
        zone_tol_for_xsect_result(k, brep, face1, face2)?
    };
    k.work_counters.add_split_face_classification();
    if brep.face_point_classify_uv(k, face1, uv, tolerance)? == PointClassType::Face {
        return Ok(1);
    }
    if brep.face_point_classify_uv(k, face2, uv, tolerance)? == PointClassType::Face {
        return Ok(2);
    }
    Ok(0)
}

/// `SmSurface::DropPoint(pt, GetNaturalUVDomain(), NULL, .., SM_SO_NORMALIZE)`: the
/// drop point when it succeeded.
fn surface_drop_point<O: Copy>(
    k: &Kernel,
    brep: &impl ProtoBrep<O>,
    surface: Option<O>,
    point: Point3,
) -> Result<Option<Point2>> {
    let srf = surface
        .and_then(|o| brep.surface(o))
        .ok_or(dangling("surface handle is null or unknown"))?;
    let domain = srf.natural_uv_domain_with_nurb(k)?;
    let opts = crate::surface::surface::p5::DropPointOptions {
        operation: SolverOperation::Normalize, // Don't want off-boundary drops.
        ..crate::surface::surface::p5::DropPointOptions::default()
    };
    let r = srf.drop_point::<crate::surface::surface::p4::NoObject>(k, point, &domain, &opts)?;
    Ok(r.success.then_some(r.result_uv))
}

impl<O: ClassObject> ProtoTopologyManager<O> {
    fn vd_ref(&self, vd: VertexDefId) -> Result<&VertexDefinition<O>> {
        self.vertex_def(vd)
            .ok_or(dangling("vertex definition is deleted"))
    }

    fn vd_mut(&mut self, vd: VertexDefId) -> Result<&mut VertexDefinition<O>> {
        self.vd_meta_mut(vd)
            .ok_or(dangling("vertex definition is deleted"))
    }

    fn ed_ref(&self, ed: EdgeDefId) -> Result<&EdgeDefinition<O>> {
        self.edge_def(ed)
            .ok_or(dangling("edge definition is deleted"))
    }

    fn ed_mut(&mut self, ed: EdgeDefId) -> Result<&mut EdgeDefinition<O>> {
        self.ed_meta_mut(ed)
            .ok_or(dangling("edge definition is deleted"))
    }

    fn pv_live(&self, pv: Option<ProtoVertexId>) -> Result<ProtoVertexId> {
        pv.filter(|&pv| self.proto_vertex(pv).is_some())
            .ok_or(dangling("proto vertex is null or deleted"))
    }

    fn pe_live(&self, pe: Option<ProtoEdgeId>) -> Result<ProtoEdgeId> {
        pe.filter(|&pe| self.proto_edge(pe).is_some())
            .ok_or(dangling("proto edge is null or deleted"))
    }

    /// Deletes the edge definition `ed` after `Destruct` (`pED->Destruct(); delete
    /// pED;`): the curves deleted.
    fn destruct_and_delete(&mut self, ed: EdgeDefId) -> Vec<O> {
        let mut deleted = self
            .ed_meta_mut(ed)
            .map(EdgeDefinition::destruct)
            .unwrap_or_default();
        deleted.extend(self.delete_edge_definition(ed));
        deleted
    }

    // ---- SmVertexDefinition ----------------------------------------------------------

    /// Imprints the vertex definition `vd` into both B-reps (`Imprint`): each
    /// classification merges the position into its object (creating or reusing a
    /// vertex, which becomes the definition's final vertex), then the proto topology is
    /// updated for an edge that was split. The classification's object is restored
    /// afterwards (for B-rep 2 only when the update succeeded, as upstream).
    ///
    /// Not upstream: a definition whose resolution put its position on a seam edge of one
    /// B-rep (`resolve_vertex_definition`) keeps the vertex an edge split makes in the other
    /// B-rep at that position too, when that B-rep is on no seam of its own there
    /// (`VertexDefinition::kept_on_seam_in`, `PointClassification::set_src_on_seam`). The
    /// merge there would put the vertex between the position and the split point, beside
    /// the seam, and the two B-reps' vertices become one vertex of the result. Where the
    /// split point is the position but for rounding, the vertex stays on the edge. A definition
    /// that was not resolved, or with a seam on both sides, is imprinted as upstream.
    ///
    /// # Errors
    ///
    /// Those of [`ProtoBrep::merge_point_class_into_brep`]; `SM_ERR` when a merge
    /// made no single vertex and the classification is not on a vertex; those of
    /// [`ProtoTopologyManager::update_edges`]; [`SolidError::InvalidInput`] for a
    /// definition without a proto vertex (upstream reaches the manager through it).
    pub fn imprint_vertex_definition(
        &mut self,
        k: &mut Kernel,
        brep: &mut impl ProtoBrep<O>,
        vd: VertexDefId,
    ) -> Result<()> {
        // Not upstream: the B-rep whose merge keeps its vertex at the position, which the
        // definition's resolution put on a seam edge of the other B-rep
        // (`VertexDefinition::kept_on_seam_in`, `PointClassification::set_src_on_seam`).
        let kept_in = self.vd_ref(vd)?.kept_on_seam_in();
        for which in [1, 2] {
            // If we're on an Edge, save that Edge for checking splits, after merge.
            let v = self.vd_ref(vd)?;
            let this_edge = v.brep_point_classif(which).edge_object();

            // MergeIntoObject() resets the PointClass' Object to the newly-created Vertex
            // (if it creates one). Save the original topology and restore it after.
            let pc_type = v.brep_point_classif(which).point_class();
            let pc_object = v.brep_point_classif(which).object();
            let position = v.position();

            let v = self.vd_mut(vd)?;
            let held = kept_in == Some(which);
            v.brep_point_classif_mut(which).set_src_on_seam(held);
            let merged =
                brep.merge_point_class_into_brep(k, v.brep_point_classif_mut(which), position);
            v.brep_point_classif_mut(which).set_src_on_seam(false);
            let outputs = match merged {
                Ok(outputs) => outputs,
                Err(err) => {
                    self.mark_vd_index_dirty();
                    return Err(err);
                }
            };

            if outputs.new_vertices.len() == 1 {
                v.set_final_vertex(which, outputs.new_vertices.first().copied());
            } else if v.src_topo_type(which) == PointClassType::Vertex {
                let vertex = v.brep_point_classif(which).vertex_object();
                v.set_final_vertex(which, vertex);
            } else {
                self.mark_vd_index_dirty();
                return Err(SolidError::topology(
                    OP_IMPRINT_VD,
                    TopologyFailure::MergeGaveNoVertex {
                        new_vertices: outputs.new_vertices.len(),
                    },
                ));
            }

            if which == 1 {
                // Restore the PointClass' original object.
                v.brep_point_classif_mut(which)
                    .set_class_object(pc_type, pc_object);
            }

            // the manager is reached through the proto vertex
            if let Err(err) = self.pv_live(self.vd_ref(vd)?.proto_vertex()) {
                if which == 2 {
                    self.mark_vd_index_dirty();
                }
                return Err(err);
            }

            // imprint Vertex into the Brep - commonly splits edge
            if let Err(err) =
                self.update_edges(k, brep, which, this_edge, &outputs.new_edges, Some(vd))
            {
                if which == 2 {
                    self.mark_vd_index_dirty();
                }
                return Err(err);
            }

            if which == 2 {
                // Restore the PointClass' original object and re-index `vd` in case
                // `update_edges` synced `vd_pending` or compacted `old_edge`'s bucket while
                // `vd.src_topo(2)` temporarily held the merged Vertex.
                self.set_vertex_def_src_topo(vd, which, pc_type, pc_object, &*brep)?;
            }
        }
        Ok(())
    }

    /// Not upstream (#21801): combines the vertex definition `vd` with an imprinted
    /// definition of its proto vertex, as [`ProtoTopologyManager::resolve_proto_vertex`]
    /// combines a proto vertex's definitions before they are imprinted. A definition added
    /// while vertex definitions were being imprinted (the split point of an edge definition,
    /// [`ProtoTopologyManager::edge_definition_split`]) joins its proto vertex after that
    /// combining, so it is never weighed against the definitions there: when one of them is
    /// the same point (the two would be combined there, with the same distance allowance),
    /// is already imprinted, and its final vertices lie on the topology `vd` is on, imprinting `vd` as well would put a second vertex
    /// beside that one's. `vd` instead takes that definition's final vertices in both B-reps
    /// (the nearest such definition when several qualify) and its classifications stay as
    /// they are; upstream would keep one of the two by the dimension of their topology, and
    /// here the imprinted one is kept. The edges ending there are fitted to the proto
    /// vertex's position, not to `vd`'s, so no tolerance is grown for the gap between
    /// them. Answers whether `vd` was combined (and so needs no imprint).
    ///
    /// # Errors
    ///
    /// Those of [`ProtoTopologyManager::can_combine_vertex_definitions`];
    /// [`SolidError::InvalidInput`] for a deleted definition or proto vertex.
    pub fn combine_with_imprinted(
        &mut self,
        k: &Kernel,
        brep: &impl ProtoBrep<O>,
        vd: VertexDefId,
    ) -> Result<bool> {
        let v = self.vd_ref(vd)?;
        if v.final_vertex(1).is_some() || v.final_vertex(2).is_some() {
            return Ok(false);
        }
        let position = v.position();
        let on = [v.src_topo(1), v.src_topo(2)];
        let pv = self.pv_live(v.proto_vertex())?;
        let siblings = self
            .proto_vertex(pv)
            .map(|p| p.vertex_definitions().to_vec())
            .unwrap_or_default();
        let mut nearest: Option<(f64, [O; 2])> = None;
        for other in siblings {
            if other == vd {
                continue;
            }
            let o = self.vd_ref(other)?;
            let (Some(v1), Some(v2)) = (o.final_vertex(1), o.final_vertex(2)) else {
                continue;
            };
            // `v1` and `v2` are live, unmerged vertices: `imprint_body` calls this only in
            // its vertex definition passes, after `other` was imprinted in the same pass or
            // an earlier one, and nothing in between removes or glues a vertex. Those passes
            // edit the B-reps only through `imprint_vertex_definition`, whose merge
            // (`merge_into_brep_with_curve_identity`) makes a shell vertex, a vertex loop or
            // an edge split, or reuses the vertex classified, and whose `update_edges` edits
            // only proto topology; this function edits neither B-rep. Vertices are glued or
            // squeezed away (`glue_coincident_brep_vertices`) only after every definition
            // is imprinted.
            let dist = position.distance(o.position());
            if nearest.is_some_and(|(d, _)| dist >= d) {
                continue;
            }
            let factor = self.vertex_combine_factor(brep, vd, other)?;
            let pair_tol = factor * (v.tolerance(k) + o.tolerance(k));
            if dist > pair_tol
                && crate::geom::tol::vertex_tol_covering_gap(dist, o.position())
                    >= self.wide_vertex_limit()
            {
                continue;
            }
            let [on1, on2] = on;
            // Not upstream (#30355): `other` is already imprinted at `(v1, v2)`, so its
            // original `src_topo` may be the pre-split edge half while `vd` (created by
            // `edge_definition_split` at `v1`/`v2`) classified onto `v1`/`v2` itself or the
            // sibling split edge half meeting `other`'s edge at `v1`/`v2`. `are_connected`
            // does not connect two distinct edges sharing a vertex, and `can_combine`'s
            // dimension order rejects `(Face, Vertex)` against pre-imprint `(Edge, Edge)`
            // even though `other`'s imprinted vertex `v1`/`v2` already lies on `vd`'s
            // topology in both B-reps.
            let side_related = |a: Option<O>, b: Option<O>, v: O| -> Result<bool> {
                if are_connected(brep, a, b)? {
                    return Ok(true);
                }
                let both_edges = a.is_some_and(|x| x.class_kind() == ClassObjectKind::Edge)
                    && b.is_some_and(|x| x.class_kind() == ClassObjectKind::Edge);
                Ok(both_edges
                    && are_connected(brep, a, Some(v))?
                    && are_connected(brep, b, Some(v))?)
            };
            let split_sibling_match = dist <= pair_tol
                && (on1 == Some(v1)
                    || on2 == Some(v2)
                    || (on1.is_some_and(|x| x.class_kind() == ClassObjectKind::Edge)
                        && o.src_topo(1)
                            .is_some_and(|x| x.class_kind() == ClassObjectKind::Edge))
                    || (on2.is_some_and(|x| x.class_kind() == ClassObjectKind::Edge)
                        && o.src_topo(2)
                            .is_some_and(|x| x.class_kind() == ClassObjectKind::Edge)))
                && side_related(on1, o.src_topo(1), v1)?
                && side_related(on2, o.src_topo(2), v2)?;
            if !split_sibling_match
                && self.can_combine_vertex_definitions_within(k, brep, vd, other, factor)? == 0
            {
                continue;
            }
            // the edge definitions split at `vd` find their end vertex among the proto
            // vertex's final vertices by its connection to their own topology
            // (`proto_vertex_final_vertex`), so the vertices taken over must lie on the
            // topology `vd` is on; otherwise `vd` is imprinted
            if are_connected(brep, on1, Some(v1))? && are_connected(brep, on2, Some(v2))? {
                nearest = Some((dist, [v1, v2]));
            }
        }
        let Some((_, [v1, v2])) = nearest else {
            return Ok(false);
        };
        let v = self.vd_mut(vd)?;
        v.set_final_vertex(1, Some(v1));
        v.set_final_vertex(2, Some(v2));
        Ok(true)
    }

    // ---- SmEdgeDefinition ------------------------------------------------------------

    /// Imprints the edge definition `ed` into both B-reps (`Imprint`; the vertex
    /// definitions at both proto vertices must have been imprinted): on a face source a
    /// new edge is made in the face (splitting it, after which the proto topology on it
    /// is updated), on an edge source that edge is the final edge.
    ///
    /// # Errors
    ///
    /// `SM_ERR_NULL_POINTER` when a proto vertex has no final vertex for the
    /// definition; those of [`ProtoTopologyManager::proto_vertex_final_vertex`];
    /// those of [`ProtoBrep::brep_make_edge_in_face`] for a face source;
    /// [`SolidError::InvalidInput`] for a definition without a proto edge, or a proto
    /// edge without both proto vertices.
    pub fn imprint_edge_definition(
        &mut self,
        k: &Kernel,
        brep: &mut impl ProtoBrep<O>,
        ed: EdgeDefId,
    ) -> Result<()> {
        self.imprint_edge_definition_reporting_edits(k, brep, ed).0
    }

    /// [`ProtoTopologyManager::imprint_edge_definition`], also answering whether the
    /// failure may have left a B-rep half edited (UB-242). A failure without an edit (no
    /// final vertex, or a check before the first `MakeEdgeInFace`) leaves both B-reps as
    /// they were. So does a `MakeEdgeInFace` that stops at its `FindVertexSector` checks
    /// ([`crate::topology::brep::p5::is_no_vertex_sector`]): they precede every edit of
    /// its B-rep, and an edge the first `MakeEdgeInFace` already made in Brep1 is whole,
    /// so upstream's continuation is defined and the port goes on with it.
    pub fn imprint_edge_definition_reporting_edits(
        &mut self,
        k: &Kernel,
        brep: &mut impl ProtoBrep<O>,
        ed: EdgeDefId,
    ) -> (Result<()>, bool) {
        let mut edited = false;
        let result = self.imprint_edge_definition_inner(k, brep, ed, &mut edited);
        (result, edited)
    }

    /// Not upstream (WR-619): when the
    /// definition `ed`, with proto vertices `pvs` and final vertices `vertices` (start, end in
    /// B-reps 1 and 2), is a collapsed speck, returns a bound of each B-rep vertex's maximum
    /// distance to the speck and the speck's start and end points. All must hold, else `None`:
    /// its ends are one proto vertex; they are one vertex in each B-rep; its curve is a speck
    /// on those vertices ([`speck_on_vertex`] in each B-rep, within both that vertex's
    /// tolerance and the definition's own, the tolerance its edge would have); and another
    /// definition of its proto edge is imprinted between two distinct final vertices in each
    /// B-rep (the proto edge is not lost; the speck carries no geometry its vertex does not
    /// have).
    ///
    /// # Errors
    ///
    /// Those of the curve evaluations and of
    /// [`ProtoTopologyManager::proto_vertex_final_vertex`].
    fn collapsed_beside_sibling(
        &self,
        k: &Kernel,
        brep: &impl ProtoBrep<O>,
        ed: EdgeDefId,
        pvs: (ProtoVertexId, ProtoVertexId),
        vertices: [(O, O); 2],
    ) -> Result<Option<([f64; 2], Point3, Point3)>> {
        let [(start1, end1), (start2, end2)] = vertices;
        if pvs.0 != pvs.1 || start1 != end1 || start2 != end2 {
            return Ok(None);
        }
        let def = self.ed_ref(ed)?;
        let curve = curve_of(brep, def.xsect_curve_3d())?;
        let interval = def.xsect_interval();
        let mut gaps = [0.0_f64; 2];
        let mut ends = (Point3::ZERO, Point3::ZERO);
        for (slot, v) in gaps.iter_mut().zip([start1, start2]) {
            let (Some(point), Some(tol)) = (
                brep.classification_vertex_point(v),
                brep.topology_tolerance(v),
            ) else {
                return Ok(None);
            };
            let Some((gap, p0, p1)) =
                speck_on_vertex(k, curve, interval, point, min2(tol, def.raw_tolerance()))?
            else {
                return Ok(None);
            };
            *slot = gap;
            ends = (p0, p1);
        }
        let Some(pe) = def.proto_edge() else {
            return Ok(None);
        };
        let siblings = self
            .proto_edge(pe)
            .ok_or(dangling("proto edge is deleted"))?
            .edge_definitions()
            .to_vec();
        for other in siblings.into_iter().filter(|&o| o != ed) {
            let start_pv = self.pv_live(self.edge_def_start_proto_vertex(other)?)?;
            let end_pv = self.pv_live(self.edge_def_end_proto_vertex(other)?)?;
            let mut distinct = true;
            for which in [1, 2] {
                let s = self.proto_vertex_final_vertex(k, brep, start_pv, which, other, true)?;
                let e = self.proto_vertex_final_vertex(k, brep, end_pv, which, other, false)?;
                distinct &= matches!((s, e), (Some(s), Some(e)) if s != e);
            }
            if distinct {
                return Ok(Some((gaps, ends.0, ends.1)));
            }
        }
        Ok(None)
    }

    /// Not upstream (docs/booleans.md, "One edge or two"): the edge that the face of B-rep
    /// `which` the definition `ed` lies in already has between `start` and `end`, the
    /// definition's two vertices there, and that is proved to be the definition's curve:
    /// each within the two's tolerance (the larger of the face's and the definition's, plus
    /// the edge's) of the other over its whole length, or in a vertex's tolerance of it
    /// ([`ProtoBrep::face_edge_proved_along`]). `None` for a definition on no face there,
    /// one between a vertex and itself, and where no edge is proved.
    ///
    /// # Errors
    ///
    /// Those of the search; [`SolidError::InvalidInput`] for an unknown face handle.
    fn face_edge_proved_to_be(
        &self,
        k: &Kernel,
        brep: &impl ProtoBrep<O>,
        ed: EdgeDefId,
        which: i32,
        start: O,
        end: O,
    ) -> Result<Option<O>> {
        let d = self.ed_ref(ed)?;
        if d.src_topo_type(which) != PointClassType::Face || start == end {
            return Ok(None);
        }
        let (Some(curve), Some(face)) = (
            d.xsect_curve_3d(),
            as_kind(d.src_topo(which), ClassObjectKind::Face),
        ) else {
            return Ok(None);
        };
        let face_tol = brep
            .topology_tolerance(face)
            .ok_or(dangling("face handle is unknown"))?;
        // the face whose surface cuts this one in the curve, when the other side is a face
        let other = 3 - which;
        let crossing = (d.src_topo_type(other) == PointClassType::Face)
            .then(|| as_kind(d.src_topo(other), ClassObjectKind::Face))
            .flatten();
        brep.face_edge_proved_along(
            k,
            face,
            start,
            end,
            curve_of(brep, Some(curve))?,
            d.xsect_interval(),
            max2(face_tol, d.raw_tolerance()),
            crossing,
        )
    }

    /// Not upstream (#16640): whether the definition `ed` is an edge-to-edge one whose ends
    /// are one vertex in each B-rep (`vertices`: start and end in B-rep 1, then B-rep 2)
    /// although its curve ends farther apart than a valid closed edge's can ([`ends_are_a_stretch`]).
    ///
    /// # Errors
    ///
    /// Those of the curve evaluations; [`SolidError::InvalidInput`] for a non-finite
    /// tolerance.
    fn is_unbounded_edge_stretch(
        &self,
        k: &Kernel,
        brep: &impl ProtoBrep<O>,
        ed: EdgeDefId,
        vertices: [(O, O); 2],
    ) -> Result<bool> {
        let [(start1, end1), (start2, end2)] = vertices;
        if start1 != end1 || start2 != end2 {
            return Ok(false);
        }
        let d = self.ed_ref(ed)?;
        if d.src_topo_type(1) != PointClassType::Edge || d.src_topo_type(2) != PointClassType::Edge
        {
            return Ok(false);
        }
        let (Some(tol1), Some(tol2)) = (
            brep.topology_tolerance(start1),
            brep.topology_tolerance(start2),
        ) else {
            return Ok(false);
        };
        let gap = d
            .end_position(k, brep, true)?
            .distance(d.end_position(k, brep, false)?);
        ends_are_a_stretch(gap, d.raw_tolerance(), [tol1, tol2])
    }

    /// Not upstream (WR-580, #1519): the edge Brep2's face of definition `ed` already has
    /// between `start` and `end` (the definition's vertices in Brep2) along the definition's
    /// curve, which is then the definition's edge in Brep2, with the bound the two curves
    /// were proved within; `None` when the face has none.
    ///
    /// An edge qualifies when it is an edge of the face joining the two vertices
    /// (`SmVertex::GetCommonEdges`, `SmEdge::IsConnectedToFace`) and its curve over its
    /// interval and the definition's curve over its interval are proved within the larger of
    /// the face's and the definition's tolerance of each other as wholes
    /// ([`curve_runs_along`]: a bound on control points, never samples; for two coplanar
    /// circle arcs, within that tolerance plus the coordinates' resolution, `√3 ulp` of their
    /// magnitude, #18065). The first such edge is taken.
    ///
    /// # Errors
    ///
    /// Those of the topology walks and of the bound's evaluations; a dangling handle.
    fn along_face_edge(
        &self,
        k: &Kernel,
        brep: &impl ProtoBrep<O>,
        ed: EdgeDefId,
        start: O,
        end: O,
    ) -> Result<Option<(O, f64)>> {
        let d = self.ed_ref(ed)?;
        let Some(curve) = d.xsect_curve_3d() else {
            return Ok(None);
        };
        let curve = curve_of(brep, Some(curve))?;
        let interval = d.xsect_interval();
        let face = as_kind(d.src_topo(2), ClassObjectKind::Face)
            .ok_or(dangling("the definition's second source is not a face"))?;
        let face_tol = brep
            .topology_tolerance(face)
            .ok_or(dangling("face handle is unknown"))?;
        let tol = max2(face_tol, d.raw_tolerance());
        for edge in brep.vertex_common_edges(start, end)? {
            if !brep.edge_is_connected_to_face(edge, face)? {
                continue;
            }
            let edge_curve = curve_of(brep, Some(edge_curve_of(brep, edge)?))?;
            let edge_interval = brep
                .edge_interval(edge)
                .ok_or(dangling("edge handle is unknown"))?;
            if curve_runs_along(k, curve, &interval, edge_curve, &edge_interval, tol)? {
                return Ok(Some((edge, tol)));
            }
        }
        Ok(None)
    }

    /// Not upstream (#17098): the edge of B-rep `which` that the face-sourced definition `ed`
    /// stands for already, when there is one. One intersection curve can be found twice: as
    /// an edge of B-rep `which` against a face of the other B-rep, and as this definition, the
    /// face `face` of B-rep `which` against an edge of the other. Imprinted again, the face
    /// had two edges between the same vertices along one curve, and the other B-rep's edge,
    /// related to the first by the other definition, was then asked for the second as well:
    /// "another entity is already related to the other one".
    ///
    /// So when another definition of a proto edge between this definition's two proto
    /// vertices is that mirror pair, sourced in B-rep `which` on an edge that runs between
    /// this definition's two final vertices there (`start` and `end`, distinct) and bounds
    /// `face`, and in the other B-rep on a face that this definition's edge there bounds, and
    /// the edge is proved within `along_tol` plus its own tolerance of this definition's curve
    /// over the whole of both ([`Curve::proved_within`], a certified bound, never samples),
    /// that edge is this definition's edge. Only that pair is one curve found twice: beside
    /// a definition sourced on an edge in both B-reps, this one is a curve of its own, even
    /// within tolerance of it (the two rims of a sheet shelled to `2 * tolerance` keep both
    /// their edges). `along_tol` is the tolerance the edge would be made with (the face's or
    /// the definition's, the larger), as WR-580 takes it in Brep2.
    ///
    /// # Errors
    ///
    /// Those of the topology walks and of the bound; [`SolidError::InvalidInput`] for a
    /// deleted definition, proto edge or proto vertex, or a missing curve.
    #[allow(clippy::too_many_arguments)] // the definition, its side, face, vertices and tolerance
    fn sibling_edge_in_face(
        &self,
        k: &Kernel,
        brep: &impl ProtoBrep<O>,
        ed: EdgeDefId,
        which: i32,
        face: O,
        (start, end): (O, O),
        along_tol: f64,
    ) -> Result<Option<O>> {
        if start == end {
            return Ok(None);
        }
        let ends = (
            self.pv_live(self.edge_def_start_proto_vertex(ed)?)?,
            self.pv_live(self.edge_def_end_proto_vertex(ed)?)?,
        );
        let d = self.ed_ref(ed)?;
        // this definition's source in the other B-rep, which must be an edge
        let across = 3 - which;
        if d.src_topo_type(across) != PointClassType::Edge {
            return Ok(None);
        }
        let Some(own_edge) = as_kind(d.src_topo(across), ClassObjectKind::Edge) else {
            return Ok(None);
        };
        let curve = curve_of(brep, d.xsect_curve_3d())?;
        let interval = d.xsect_interval();
        let proto_edges = self
            .proto_vertex(ends.0)
            .ok_or(dangling("proto vertex is deleted"))?
            .proto_edges()
            .to_vec();
        for pe in proto_edges {
            let siblings = self
                .proto_edge(pe)
                .ok_or(dangling("proto edge is deleted"))?
                .edge_definitions()
                .to_vec();
            for other in siblings.into_iter().filter(|&o| o != ed) {
                let o = self.ed_ref(other)?;
                if o.src_topo_type(which) != PointClassType::Edge
                    || o.src_topo_type(across) != PointClassType::Face
                {
                    continue;
                }
                let Some(other_face) = as_kind(o.src_topo(across), ClassObjectKind::Face) else {
                    continue;
                };
                let Some(edge) = as_kind(o.src_topo(which), ClassObjectKind::Edge) else {
                    continue;
                };
                let other_ends = (
                    self.pv_live(self.edge_def_start_proto_vertex(other)?)?,
                    self.pv_live(self.edge_def_end_proto_vertex(other)?)?,
                );
                if other_ends != ends && other_ends != (ends.1, ends.0) {
                    continue;
                }
                let s = brep.edge_start_vertex(edge)?;
                let e = brep.edge_other_vertex(edge, s)?;
                let between =
                    (s, e) == (Some(start), Some(end)) || (s, e) == (Some(end), Some(start));
                if !between
                    || !brep.edge_is_connected_to_face(edge, face)?
                    || !brep.edge_is_connected_to_face(own_edge, other_face)?
                {
                    continue;
                }
                let edge_curve = brep
                    .edge_curve(edge)
                    .ok_or(dangling("edge handle is unknown"))?;
                let edge_curve = curve_of(brep, edge_curve)?;
                let edge_interval = brep
                    .edge_interval(edge)
                    .ok_or(dangling("edge handle is unknown"))?;
                let edge_tol = brep
                    .topology_tolerance(edge)
                    .ok_or(dangling("edge handle is unknown"))?;
                if curve.proved_within(
                    k,
                    &interval,
                    edge_curve,
                    &edge_interval,
                    along_tol + edge_tol,
                )? {
                    return Ok(Some(edge));
                }
            }
        }
        Ok(None)
    }

    /// The existing edge of B-rep `which`'s face for a face-sourced definition `ed` between
    /// `start` and `end`, before checking mirror-pair agreement (`face_edge_proved_to_be`,
    /// WR-580's `along_face_edge` on B-rep 2, and `#17098`'s `sibling_edge_in_face`), with
    /// any tolerance bound that WR-580 proved.
    fn existing_edge_for_face_def(
        &self,
        k: &Kernel,
        brep: &impl ProtoBrep<O>,
        ed: EdgeDefId,
        which: i32,
        (start, end): (O, O),
    ) -> Result<Option<(O, Option<f64>)>> {
        let mut found = self
            .face_edge_proved_to_be(k, brep, ed, which, start, end)?
            .map(|edge| (edge, None));
        let d = self.ed_ref(ed)?;
        let src_type = d.src_topo_type(which);
        if found.is_none() && which == 2 && src_type == PointClassType::Face && start != end {
            found = self
                .along_face_edge(k, brep, ed, start, end)?
                .map(|(edge, bound)| (edge, Some(bound)));
        }
        if found.is_none() && src_type == PointClassType::Face {
            let d = self.ed_ref(ed)?;
            if let Some(face) = as_kind(d.src_topo(which), ClassObjectKind::Face) {
                let face_tol = brep
                    .topology_tolerance(face)
                    .ok_or(dangling("face handle is unknown"))?;
                let along_tol = max2(face_tol, d.raw_tolerance());
                found = self
                    .sibling_edge_in_face(k, brep, ed, which, face, (start, end), along_tol)?
                    .map(|edge| (edge, None));
            }
        }
        Ok(found)
    }

    /// Not upstream (tangency-labs/solidcraft#35263): keeps a mirror pair of edge-vs-face
    /// definitions between the same two proto vertices on one consistent "one edge or two"
    /// decision across both operands.
    ///
    /// When `ed` is sourced on `(Face(face), Edge(own_edge))` and a sibling definition `other`
    /// between the same proto vertices is its mirror `(Edge(edge), Face(other_face))` (with
    /// `edge` bounding `face` between `start` and `end`, and `own_edge` bounding `other_face`),
    /// the two must either both reuse each other (one edge: `(edge, own_edge)`) or both
    /// imprint new edges (two edges: `(new_e, own_edge)` and `(edge, new_other)`). Reusing on
    /// only one side while imprinting on the other relates one edge to two distinct edges in
    /// the other B-rep (`relate` conflict: "another entity is already related to the other
    /// one") or leaves coincident duplicate edges on one face (`SmFace` tests 33 and 34).
    ///
    /// Symmetric AND rule: `ed` reuses `edge` only if every such mirror `other` either already
    /// reused `own_edge` or (when not yet imprinted) also proves `own_edge` on `other_face`.
    /// Never invents a reuse when `ed` itself found no existing edge (`candidate` is `None`).
    fn reconcile_mirror_edge(
        &self,
        k: &Kernel,
        brep: &impl ProtoBrep<O>,
        ed: EdgeDefId,
        which: i32,
        (start, end): (O, O),
        candidate: Option<(O, Option<f64>)>,
    ) -> Result<Option<(O, Option<f64>)>> {
        let Some((cand_edge, _)) = candidate else {
            return Ok(None);
        };
        if start == end {
            return Ok(candidate);
        }
        let across = 3 - which;
        let d = self.ed_ref(ed)?;
        if d.src_topo_type(which) != PointClassType::Face
            || d.src_topo_type(across) != PointClassType::Edge
        {
            return Ok(candidate);
        }
        let (Some(face), Some(own_edge)) = (
            as_kind(d.src_topo(which), ClassObjectKind::Face),
            as_kind(d.src_topo(across), ClassObjectKind::Edge),
        ) else {
            return Ok(candidate);
        };
        let ends = (
            self.pv_live(self.edge_def_start_proto_vertex(ed)?)?,
            self.pv_live(self.edge_def_end_proto_vertex(ed)?)?,
        );
        let proto_edges = self
            .proto_vertex(ends.0)
            .ok_or(dangling("proto vertex is deleted"))?
            .proto_edges()
            .to_vec();
        for pe in proto_edges {
            k.check_cancelled(OP_IMPRINT_ED)?;
            let siblings = self
                .proto_edge(pe)
                .ok_or(dangling("proto edge is deleted"))?
                .edge_definitions()
                .to_vec();
            for other in siblings.into_iter().filter(|&o| o != ed) {
                k.check_cancelled(OP_IMPRINT_ED)?;
                let o = self.ed_ref(other)?;
                if o.src_topo_type(which) != PointClassType::Edge
                    || o.src_topo_type(across) != PointClassType::Face
                {
                    continue;
                }
                let (Some(other_edge), Some(other_face)) = (
                    as_kind(o.src_topo(which), ClassObjectKind::Edge),
                    as_kind(o.src_topo(across), ClassObjectKind::Face),
                ) else {
                    continue;
                };
                if cand_edge != other_edge {
                    continue;
                }
                let other_start_pv = self.pv_live(self.edge_def_start_proto_vertex(other)?)?;
                let other_end_pv = self.pv_live(self.edge_def_end_proto_vertex(other)?)?;
                let other_ends = (other_start_pv, other_end_pv);
                if other_ends != ends && other_ends != (ends.1, ends.0) {
                    continue;
                }
                // Already-imprinted mirror: if `other` already committed `cand_edge` on `which`
                // paired with a different edge on `across` (for example, it imprinted a new edge
                // on `other_face` and may have split `other_face` away from `own_edge`), drop
                // `cand_edge` here so both sides imprint instead of conflicting in `relate`.
                match o.final_edge(across) {
                    Some(final_across) if final_across != own_edge => return Ok(None),
                    Some(_) => continue,
                    None => {}
                }
                let s = brep.edge_start_vertex(other_edge)?;
                let e = brep.edge_other_vertex(other_edge, s)?;
                let between =
                    (s, e) == (Some(start), Some(end)) || (s, e) == (Some(end), Some(start));
                if !between
                    || !brep.edge_is_connected_to_face(other_edge, face)?
                    || !brep.edge_is_connected_to_face(own_edge, other_face)?
                {
                    continue;
                }
                let (Some(other_s), Some(other_e)) = (
                    self.proto_vertex_final_vertex(k, brep, other_start_pv, across, other, true)?,
                    self.proto_vertex_final_vertex(k, brep, other_end_pv, across, other, false)?,
                ) else {
                    return Ok(None);
                };
                let mirror_found =
                    self.existing_edge_for_face_def(k, brep, other, across, (other_s, other_e))?;
                if mirror_found.map(|(edge, _)| edge) != Some(own_edge) {
                    return Ok(None);
                }
            }
        }
        Ok(candidate)
    }

    /// The body of [`ProtoTopologyManager::imprint_edge_definition`]; `edited` is set
    /// before the first B-rep edit.
    fn imprint_edge_definition_inner(
        &mut self,
        k: &Kernel,
        brep: &mut impl ProtoBrep<O>,
        ed: EdgeDefId,
        edited: &mut bool,
    ) -> Result<()> {
        // Make sure both SmVertices are in place before proceeding.
        let start_pv = self.edge_def_start_proto_vertex(ed)?;
        let end_pv = self.edge_def_end_proto_vertex(ed)?;
        let start_pv = self.pv_live(start_pv)?;
        let end_pv = self.pv_live(end_pv)?;

        let null = || SolidError::topology(OP_IMPRINT_ED, TopologyFailure::NoFinalVertexAtEnd);
        let start_vtx1 = self
            .proto_vertex_final_vertex(k, brep, start_pv, 1, ed, true)?
            .ok_or_else(null)?;
        let end_vtx1 = self
            .proto_vertex_final_vertex(k, brep, end_pv, 1, ed, false)?
            .ok_or_else(null)?;
        let start_vtx2 = self
            .proto_vertex_final_vertex(k, brep, start_pv, 2, ed, true)?
            .ok_or_else(null)?;
        let end_vtx2 = self
            .proto_vertex_final_vertex(k, brep, end_pv, 2, ed, false)?
            .ok_or_else(null)?;
        let brep1 = self.which_brep(1);
        let brep2 = self.which_brep(2);

        // Not upstream (WR-619, #1794; own design): a definition that would be a closed
        // edge on one vertex in each B-rep along a speck within that vertex's tolerance and its
        // own, beside a sibling definition imprinted between distinct vertices, makes no edge;
        // each vertex's tolerance covers the skipped speck's span in `ImprintIntersections`.
        if let Some(([gap1, gap2], p0, p1)) = self.collapsed_beside_sibling(
            k,
            &*brep,
            ed,
            (start_pv, end_pv),
            [(start_vtx1, end_vtx1), (start_vtx2, end_vtx2)],
        )? {
            self.note_skipped_speck_vertex(start_vtx1, gap1, p0, p1);
            self.note_skipped_speck_vertex(start_vtx2, gap2, p0, p1);
            return Ok(());
        }

        // Not upstream (#16640): an edge-to-edge definition whose curve runs from one point
        // to another farther apart than every tolerance involved, yet whose two ends are one
        // vertex in each B-rep, is a stretch of coincidence that no vertex bounds at its far
        // end. Two edges that cross at a shallow angle (a tangent arc that grazes a line)
        // stay within tolerance of each other on both sides of the crossing; the crossing is
        // split, but the stretch past it ends in the middle of both edges, which would
        // otherwise be related whole to each other and to the edges the crossing already
        // related. Such a definition is not imprinted: its edges keep the mates their own
        // definitions give them, so one relation holds per entity.
        if self.is_unbounded_edge_stretch(
            k,
            &*brep,
            ed,
            [(start_vtx1, end_vtx1), (start_vtx2, end_vtx2)],
        )? {
            return Ok(());
        }

        // not upstream (WR-452, WR-453, #435, #410): fit the ends to the proto vertices
        self.fit_edge_def_ends_to_proto_vertices(
            k,
            brep,
            ed,
            start_pv,
            end_pv,
            [(start_vtx1, start_vtx2), (end_vtx1, end_vtx2)],
        )?;

        let d = self.ed_ref(ed)?;
        let type1 = d.src_topo_type(1);
        let type2 = d.src_topo_type(2);

        // First do Brep 1.
        let mut new_e1 = None;
        let mut new_f1 = None;
        let mut old_f1 = None;
        let mut constructed_target = None;

        // Not upstream (docs/booleans.md, "One edge or two"; #17098; #35263): an edge Brep1's
        // face already has between the two vertices that is proved to be the curve is this edge
        // there, reconciled with any mirror edge-vs-face definition so both sides agree on one
        // edge or two.
        let along_edge1 = self
            .existing_edge_for_face_def(k, &*brep, ed, 1, (start_vtx1, end_vtx1))?
            .map(|(edge, _)| (edge, None));
        let along_edge1 = self
            .reconcile_mirror_edge(k, &*brep, ed, 1, (start_vtx1, end_vtx1), along_edge1)?
            .map(|(edge, _)| edge);
        let d = self.ed_ref(ed)?;

        if let Some(edge) = along_edge1 {
            self.ed_mut(ed)?.set_final_edge(1, Some(edge));
        } else if type1 == PointClassType::Face {
            old_f1 = as_kind(d.src_topo(1), ClassObjectKind::Face);
            let face = old_f1.ok_or_else(null)?;
            let face_tol = brep
                .topology_tolerance(face)
                .ok_or(dangling("face handle is unknown"))?;
            let this_tol = max2(face_tol, d.raw_tolerance());
            let temp_uv = bspline_uv_curve(brep, d.xsect_uv_curve(1))?;
            let curve = curve_of(brep, d.xsect_curve_3d())?.clone();
            let interval = d.xsect_interval();

            // Note, input curves are consumed:
            *edited = true;
            match brep.brep_make_edge_in_face(
                k,
                brep1,
                face,
                start_vtx1,
                end_vtx1,
                curve,
                temp_uv,
                interval,
                OrientType::Same,
                this_tol,
            ) {
                Ok((e, _l, f)) => {
                    new_e1 = e;
                    new_f1 = f;
                }
                Err(e) => {
                    if crate::topology::brep::p5::is_no_vertex_sector(&e) {
                        // MakeEdgeInFace stopped before its first edit
                        *edited = false;
                    }
                    if !e.is_unported_or_cancelled() {
                        // Get rid of our curves, which were not consumed.
                        let _ = self.ed_mut(ed)?.destruct();
                    }
                    return Err(e);
                }
            }
            self.ed_mut(ed)?.set_final_edge(1, new_e1);
            if type2 == PointClassType::Edge {
                if let Some(target) = new_e1 {
                    constructed_target = Some((1, target));
                }
            }
        } else if type1 == PointClassType::Edge {
            let e = as_kind(d.src_topo(1), ClassObjectKind::Edge);
            self.ed_mut(ed)?.set_final_edge(1, e);
        }

        // Not upstream (WR-580, #1519; the fork's tangency-labs/smlib@81cd61a): in Brep2 the
        // face may already have an edge between this edge's two vertices that lies along the
        // curve within tolerance (the curve runs along the face's own boundary there). That
        // edge is this edge in Brep2: imprinted again, the face had two coincident edges, and
        // the merge put a copy of the boundary edge beside this one in Brep1 (`SmFace` tests
        // 33 and 34). The fork takes it on `SmTools::FindCoincidentEdge`'s 30 samples; here
        // only an enclosure of the two whole curves takes it.
        //
        // Not upstream (docs/booleans.md, "One edge or two"; WR-580; #17098; #35263): first an
        // edge proved to be the curve within the two's tolerance plus the edge's own (each of
        // the other over its whole length, `face_edge_proved_to_be`), which keeps its tolerance;
        // else WR-580's control-point bound (`along_face_edge`), whose edge then carries the
        // bound it proved, as the edge it stands for would have (`this_tol` below); else a
        // sibling edge (`sibling_edge_in_face`); reconciled with any mirror edge-vs-face
        // definition so both sides agree on one edge or two.
        let along_edge2 =
            self.existing_edge_for_face_def(k, &*brep, ed, 2, (start_vtx2, end_vtx2))?;
        let along_edge2 =
            self.reconcile_mirror_edge(k, &*brep, ed, 2, (start_vtx2, end_vtx2), along_edge2)?;

        // Now do Brep 2.
        let d = self.ed_ref(ed)?;
        if let Some((edge, bound)) = along_edge2 {
            if let Some(bound) = bound {
                *edited = true;
                brep.raise_edge_tolerance(k, edge, bound)?;
            }
            self.ed_mut(ed)?.set_final_edge(2, Some(edge));
        } else if type2 == PointClassType::Face {
            // m_pXSectCurve3d went into Brep1. Make a copy for the other Brep (status
            // ignored).
            let copy = ignore_soft(curve_of(brep, d.xsect_curve_3d())?.copy(k))?;

            let old_f2 = as_kind(d.src_topo(2), ClassObjectKind::Face).ok_or_else(null)?;
            let face_tol = brep
                .topology_tolerance(old_f2)
                .ok_or(dangling("face handle is unknown"))?;
            let this_tol = max2(face_tol, d.raw_tolerance());

            let temp_uv = bspline_uv_curve(brep, d.xsect_uv_curve(2))?;
            let interval = d.xsect_interval();
            // a failed copy is a null curve, dereferenced in MakeEdgeInFace
            let copy = copy.ok_or(dangling("copy of the 3D curve failed"))?;
            *edited = true;
            let made = brep.brep_make_edge_in_face(
                k,
                brep2,
                old_f2,
                start_vtx2,
                end_vtx2,
                copy,
                temp_uv,
                interval,
                OrientType::Same,
                this_tol,
            );
            let (new_e2, new_f2) = match made {
                Ok((e, _l, f)) => (e, f),
                Err(e) => {
                    if crate::topology::brep::p5::is_no_vertex_sector(&e) {
                        // MakeEdgeInFace stopped before its first edit of Brep2, and
                        // Brep1's new edge is whole
                        *edited = false;
                    }
                    if !e.is_unported_or_cancelled() {
                        // Brep1 keeps the curves it consumed; the copy is dropped.
                        let d = self.ed_mut(ed)?;
                        d.set_xsect_curve_3d(None);
                        d.set_xsect_curve_uv(1, None);
                    }
                    return Err(e);
                }
            };
            self.ed_mut(ed)?.set_final_edge(2, new_e2);
            if type1 == PointClassType::Edge {
                if let Some(target) = new_e2 {
                    constructed_target = Some((2, target));
                }
            }

            // If a Face was split, move the proto topology now on the new Face.
            if let Some(new_f2) = new_f2 {
                let other_edge = as_kind(self.ed_ref(ed)?.src_topo(1), ClassObjectKind::Edge);
                self.update_faces(k, brep, 2, old_f2, new_f2, new_e2, other_edge, Some(ed))?;
            }
        } else if type2 == PointClassType::Edge {
            let e = as_kind(d.src_topo(2), ClassObjectKind::Edge);
            self.ed_mut(ed)?.set_final_edge(2, e);
        }

        // Deferred:
        if let (Some(new_f1), Some(old_f1)) = (new_f1, old_f1) {
            let other_edge = as_kind(self.ed_ref(ed)?.src_topo(2), ClassObjectKind::Edge);
            self.update_faces(k, brep, 1, old_f1, new_f1, new_e1, other_edge, Some(ed))?;
        }
        // Only actual allocation branches set constructed_target. Along/sibling
        // reuse and Face/Face never do. No evidence escapes a failed update_faces.
        if let Some((which, target)) = constructed_target {
            let opposite_side = 3 - which;
            // Metadata cannot turn an otherwise successful edit into an error.
            if let Ok(d) = self.ed_ref(ed) {
                if d.final_edge(which) == Some(target)
                    && d.src_topo_type(opposite_side) == PointClassType::Edge
                {
                    if let Some(opposite) =
                        as_kind(d.final_edge(opposite_side), ClassObjectKind::Edge)
                    {
                        if d.src_topo(opposite_side) == Some(opposite) {
                            brep.report_constructed_edge_dependency(target, opposite);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    // ---- SmProtoVertex ---------------------------------------------------------------

    /// Resolves the proto vertex `pv` (`Resolve`): resolves each vertex definition,
    /// then deletes, of every pair that can be combined, the redundant one
    /// ([`ProtoTopologyManager::can_combine_vertex_definitions`]). Not upstream (WR-306):
    /// before the delete, the one that stays takes over the hull points of the self-loops
    /// the deleted one absorbed and grows to cover them
    /// ([`VertexDefinition::take_over_hull`]). Not upstream (#18312): a definition's move,
    /// a hull's hand-over or the proto vertex's placement that would grow a tolerance into
    /// another vertex definition is refused ([`Self::refuse_growth_overlap`]).
    ///
    /// # Errors
    ///
    /// [`SolidError::InvalidInput`] for deleted objects; [`SolidError::Unported`] from
    /// the definitions' resolution and comparisons; [`SolidError::Failed`] when a hull
    /// point lies at no finite distance from the definition taking it over; the refusal
    /// of a growth into another vertex definition.
    pub fn resolve_proto_vertex(
        &mut self,
        k: &Kernel,
        brep: &impl ProtoBrep<O>,
        pv: ProtoVertexId,
    ) -> Result<()> {
        let pv = self.pv_live(Some(pv))?;
        let mut vds: Vec<Option<VertexDefId>> = self
            .proto_vertex(pv)
            .map(|v| v.vertex_definitions().iter().copied().map(Some).collect())
            .unwrap_or_default();

        // `SER( pVD1->Resolve(..) )` and `SER( CanCombineVertexDefinitions(..) )` (fork
        // bcc6f01; upstream ignores both statuses); the definitions deleted so far are
        // unlisted before the error is returned.
        for ii in 0..vds.len() {
            let Some(vd1) = vds.get(ii).copied().flatten() else {
                continue;
            };
            let ret = match self.resolve_vertex_definition(k, brep, vd1) {
                Ok(r) => r,
                Err(e) => {
                    vds.retain(Option::is_some);
                    self.write_vertex_definitions(pv, &vds)?;
                    return Err(e);
                }
            };
            let Some(slot) = vds.get_mut(ii) else {
                continue;
            };
            if ret == 1 {
                // Don't use RemoveVertexDefinition(), that removes it from the array.
                self.delete_vertex_definition(vd1);
                *slot = None;
            }
        }
        vds.retain(Option::is_some);
        self.write_vertex_definitions(pv, &vds)?;
        let num_vds = vds.len();

        // No further checks for a single VertexDef.
        if num_vds < 2 {
            return Ok(());
        }

        // Pairwise:
        // Not upstream (#16637): the computed points of the definitions combined away, and
        // whether every one of them could be computed (gathered before each delete, never
        // an error: a point that cannot be computed only stops the move below).
        let mut absorbed: Vec<Point3> = Vec::new();
        // each absorbed definition's tolerance and its range in `absorbed`
        let mut absorbed_defs: Vec<(f64, core::ops::Range<usize>)> = Vec::new();
        let mut absorbed_any = false;
        let mut absorbed_bounded = true;
        for ii in 0..num_vds - 1 {
            let Some(vd1) = vds.get(ii).copied().flatten() else {
                continue;
            };
            let mut jj = ii + 1;
            while jj < num_vds {
                let Some(vd2) = vds.get(jj).copied().flatten() else {
                    jj += 1;
                    continue;
                };
                let mut recentered_old: Option<(f64, Vec<Point3>)> = None;
                let combined = self
                    .vertex_combine_factor(brep, vd1, vd2)
                    .and_then(|factor| {
                        let which = self
                            .can_combine_vertex_definitions_within(k, brep, vd1, vd2, factor)?;
                        if which == 0 {
                            return Ok(0);
                        }
                        let (p1, t1) = {
                            let d1 = self.vd_ref(vd1)?;
                            (d1.position(), d1.tolerance(k))
                        };
                        let (p2, t2) = {
                            let d2 = self.vd_ref(vd2)?;
                            (d2.position(), d2.tolerance(k))
                        };
                        let dist = p1.distance(p2);
                        // (a shared corner is a vertex of each B-rep: its points are fixed,
                        // there is nothing to centre)
                        if dist > factor * (t1 + t2)
                            && !self.crossing_at_shared_corner(k, brep, vd1, vd2)?
                        {
                            let (keep, drop) = if which == 1 { (vd2, vd1) } else { (vd1, vd2) };
                            let (old_pts, _) = self.absorbed_points_of(k, brep, keep);
                            let old_tol = self.vd_ref(keep).map_or(f64::NAN, |d| d.tolerance(k));
                            if !self.recenter_same_contact_definition(k, brep, keep, drop, dist)? {
                                return Ok(0);
                            }
                            recentered_old = Some((old_tol, old_pts));
                        }
                        Ok(which)
                    })
                    // Not upstream (WR-306): the definition that stays takes over the hull
                    // of a self-loop the deleted one absorbed, and covers it
                    .and_then(|which| {
                        match which {
                            1 => self.hand_over_hull(k, vd1, vd2)?,
                            2 => self.hand_over_hull(k, vd2, vd1)?,
                            _ => {}
                        }
                        Ok(which)
                    });
                let delete_which = match combined {
                    Ok(w) => w,
                    Err(e) => {
                        // the definitions left are listed at `pv`, whatever the statuses: a
                        // hull hand-over's refusal (#18312) comes here with them ignored too
                        vds.retain(Option::is_some);
                        let listed = self.write_vertex_definitions(pv, &vds);
                        // Not upstream (#16637): on every error path, the points of those
                        // combined away so far stay covered where `pv` is
                        if absorbed_any {
                            let (ends, _, ends_bounded) =
                                self.attached_curve_ends(k, brep, pv, &absorbed, &absorbed_defs);
                            absorbed.extend(ends);
                            self.cover_in_place(
                                k,
                                pv,
                                &absorbed,
                                absorbed_bounded && ends_bounded,
                            )?;
                        }
                        listed?;
                        return Err(e);
                    }
                };
                if let Some((old_tol, old_pts)) = recentered_old {
                    absorbed_defs.push((old_tol, absorbed.len()..absorbed.len() + old_pts.len()));
                    absorbed.extend(old_pts);
                }
                if delete_which == 1 {
                    let (points, bounded) = self.absorbed_points_of(k, brep, vd1);
                    let tol = self.vd_ref(vd1).map_or(f64::NAN, |d| d.tolerance(k));
                    absorbed_defs.push((tol, absorbed.len()..absorbed.len() + points.len()));
                    absorbed.extend(points);
                    absorbed_any = true;
                    absorbed_bounded = absorbed_bounded && bounded;
                    self.delete_vertex_definition(vd1);
                    if let Some(s) = vds.get_mut(ii) {
                        *s = None;
                    }
                    // We're done with PV[ii].
                    jj = num_vds + 1;
                } else if delete_which == 2 {
                    let (points, bounded) = self.absorbed_points_of(k, brep, vd2);
                    let tol = self.vd_ref(vd2).map_or(f64::NAN, |d| d.tolerance(k));
                    absorbed_defs.push((tol, absorbed.len()..absorbed.len() + points.len()));
                    absorbed.extend(points);
                    absorbed_any = true;
                    absorbed_bounded = absorbed_bounded && bounded;
                    self.delete_vertex_definition(vd2);
                    if let Some(s) = vds.get_mut(jj) {
                        *s = None;
                    }
                }
                jj += 1;
            }
        }

        vds.retain(Option::is_some);
        self.write_vertex_definitions(pv, &vds)?;
        if absorbed_any {
            let (ends, survivor_ends, ends_bounded) =
                self.attached_curve_ends(k, brep, pv, &absorbed, &absorbed_defs);
            absorbed.extend(ends);
            self.place_at_survivors(
                k,
                brep,
                pv,
                &absorbed,
                &survivor_ends,
                absorbed_bounded && ends_bounded,
            )?;
        }
        Ok(())
    }

    /// Not upstream (#16637): the points a vertex definition (one about to be combined
    /// away, or one that remains when the proto vertex moves) holds, computed now: its
    /// position and, for each classification to an object that has points (all but
    /// unknown, nothing and region, whose point is the position itself), the object point
    /// at its parameters (`FindObjPoint3d`). Returns them and whether every one was
    /// computed, is finite and is consistent with the definition. The classifications'
    /// stored gaps (`m_dGap3d`) are not used: several writers set them to something other
    /// than the distance at the stored parameters.
    ///
    /// Only finite points are returned. The object points are returned only when they are
    /// consistent with the definition's position, the way the kernel places a definition
    /// (`find_position_from_pcs`):
    /// - With one object point, the position is that point, so the point must lie within
    ///   the definition's tolerance of it (the distance rounded up by `γ_4`, as
    ///   `attached_curve_ends` attributes ends).
    /// - With two, the position is the first, the second or a weighted point between
    ///   them, however far apart they are (that deviation goes into the gap, not the
    ///   tolerance). So the position must lie within the definition's tolerance of the
    ///   segment between them ([`within_tolerance_of_segment`]).
    ///
    /// Object points that fail this are not points the definition stands for, so covering
    /// them would only widen the tolerance by that inconsistency. The two writers that
    /// place a position from its object points, `find_position_from_pcs` and
    /// `resolve_vertex_definition` (`pt1 + frac * vec` with `frac` clamped into `[0, 1]`,
    /// on the segment within the same `γ_3` rounding), never build such a definition
    /// (argued). The self-loop split in `resolve_proto_edge` sets a position to a
    /// curve end and then re-projects the parameters from it, so its distance to the
    /// segment is bounded only by the smaller gap; there the claim rests only on the
    /// measured goldens count (4 rejections), not on an argument. Inconsistent object
    /// points, and an object point that cannot be computed (parameters not set, an
    /// evaluation error of any kind, a non-finite result), make the result unbounded
    /// instead of an error, so the vertex does not move and a resolution that
    /// combines definitions never fails here. That includes [`SolidError::Unported`]
    /// (an adapter that cannot resolve a topology handle): these evaluations are
    /// measurements upstream does not make, so they must not fail a resolution upstream
    /// completes; without them the vertex stays where upstream puts it. Point
    /// evaluation never polls the cancel token, so [`SolidError::Cancelled`] does not
    /// arise here; the resolution's callers poll it.
    fn absorbed_points_of(
        &self,
        k: &Kernel,
        brep: &impl ProtoBrep<O>,
        vd: VertexDefId,
    ) -> (Vec<Point3>, bool) {
        let Ok(d) = self.vd_ref(vd) else {
            return (Vec::new(), false);
        };
        let position = d.position();
        let tol = d.tolerance(k);
        let mut bounded = finite_point(position);
        // only finite points are recorded: a non-finite one has no distance to cover
        let mut points = Vec::new();
        if bounded {
            points.push(position);
        }
        let mut objs = Vec::new();
        for which in [1, 2] {
            let pc = d.brep_point_classif(which);
            if matches!(
                pc.point_class(),
                PointClassType::Unknown | PointClassType::Nothing | PointClassType::Region
            ) {
                continue;
            }
            match pc.find_obj_point_3d(k, brep) {
                Ok(p) if finite_point(p) => objs.push(p),
                _ => bounded = false,
            }
        }
        let consistent = match objs.as_slice() {
            [] => true,
            [p] => p.distance(position) * (1.0 + gamma(4)) <= tol,
            [a, b] => within_tolerance_of_segment(position, *a, *b, tol),
            _ => false,
        };
        if consistent {
            points.extend(objs);
        } else {
            bounded = false;
        }
        (points, bounded)
    }

    /// Not upstream (#16637): the ends at `pv` of the intersection curves on the proto
    /// edges that start or end at `pv` that trace to a definition combined away here. A
    /// definition stores the position it computed and its object points, not the point it
    /// classified (a curve end), so that end can lie a little off them (3.6e-13 in the
    /// #16637 cases).
    ///
    /// Each end is evaluated now and attributed by measured distance only:
    /// - It traces to an absorbed definition when it lies within that definition's
    ///   tolerance of one of its computed points (`absorbed`, ranges in `absorbed_defs`,
    ///   distances rounded up by `γ_4`). Such an end is returned, to be covered.
    /// - Otherwise it traces to a definition that remains at `pv` when it lies within that
    ///   definition's tolerance of one of its computed points. It stays that definition's
    ///   end, as upstream has it. It is returned second, to be covered only if the vertex
    ///   moves off upstream's position ([`Self::place_at_survivors`]): a move can take the
    ///   vertex farther from it than the tolerance reaches.
    /// - An end that traces to neither, or that cannot be evaluated, makes the result
    ///   unbounded (the vertex then does not move). This is never an error, for the
    ///   reasons [`Self::absorbed_points_of`] gives.
    fn attached_curve_ends(
        &self,
        k: &Kernel,
        brep: &impl ProtoBrep<O>,
        pv: ProtoVertexId,
        absorbed: &[Point3],
        absorbed_defs: &[(f64, core::ops::Range<usize>)],
    ) -> (Vec<Point3>, Vec<Point3>, bool) {
        let Some(v) = self.proto_vertex(pv) else {
            return (Vec::new(), Vec::new(), false);
        };
        let within = |end: Point3, points: &[Point3], tol: f64| {
            points
                .iter()
                .any(|&h| h.distance(end) * (1.0 + gamma(4)) <= tol)
        };
        let mut survivors = Vec::new();
        for &vd in v.vertex_definitions() {
            let tol = self.vd_ref(vd).map_or(f64::NAN, |d| d.tolerance(k));
            survivors.push((tol, self.absorbed_points_of(k, brep, vd).0));
        }
        // a closed proto edge is listed twice
        let mut pes = v.proto_edges().to_vec();
        pes.sort_unstable();
        pes.dedup();
        let mut points = Vec::new();
        let mut survivor_ends = Vec::new();
        let mut bounded = true;
        for pe in pes {
            let Some(e) = self.proto_edge(pe) else {
                bounded = false;
                continue;
            };
            let at_start = e.start_proto_vertex() == Some(pv);
            let at_end = e.end_proto_vertex() == Some(pv);
            for &ed in e.edge_definitions() {
                let Ok(d) = self.ed_ref(ed) else {
                    bounded = false;
                    continue;
                };
                let Ok(curve) = curve_of(brep, d.xsect_curve_3d()) else {
                    bounded = false;
                    continue;
                };
                let ivl = d.xsect_interval();
                for (attached, t) in [(at_start, ivl.min()), (at_end, ivl.max())] {
                    if !attached {
                        continue;
                    }
                    let end = match curve.evaluate_point(k, t) {
                        Ok(p) if finite_point(p) => p,
                        _ => {
                            bounded = false;
                            continue;
                        }
                    };
                    if absorbed_defs.iter().any(|(tol, r)| {
                        absorbed
                            .get(r.clone())
                            .is_some_and(|h| within(end, h, *tol))
                    }) {
                        points.push(end);
                    } else if survivors.iter().any(|(tol, h)| within(end, h, *tol)) {
                        survivor_ends.push(end);
                    } else {
                        bounded = false;
                    }
                }
            }
        }
        (points, survivor_ends, bounded)
    }

    /// Not upstream (#16637): records `absorbed` (the computed points of definitions combined
    /// away, `absorbed_points_of`) at `pv` and covers every point it has absorbed where it
    /// is, without moving it ([`ProtoVertex::cover_absorbed`]), unless that grows it into
    /// another vertex definition (#18312, [`Self::set_grown_proto_vertex`]).
    fn cover_in_place(
        &mut self,
        k: &Kernel,
        pv: ProtoVertexId,
        absorbed: &[Point3],
        bounded: bool,
    ) -> Result<()> {
        let mut grown = self
            .proto_vertex(pv)
            .ok_or(dangling("proto vertex is deleted"))?
            .clone();
        grown.absorb(absorbed, bounded);
        grown.cover_absorbed();
        self.set_grown_proto_vertex(k, pv, grown)
    }

    /// Not upstream (#18312): writes `grown`, the proto vertex `pv` placed or covering what
    /// it absorbed (#16637), unless its grown tolerance reaches, from where `grown` is, a
    /// vertex definition of another proto vertex that `pv`'s tolerance kept clear of from
    /// where `pv` was ([`Self::growth_reaches_another`]; the placement is ours, not
    /// upstream's, so "clear before" is judged before it; `pv`'s own definitions are what it
    /// stands for).
    ///
    /// # Errors
    ///
    /// [`SolidError::InvalidInput`] when `pv` is deleted; the refusal
    /// ([`Self::refuse_growth_overlap`]) of a growth into another definition, with `pv`
    /// unchanged.
    fn set_grown_proto_vertex(
        &mut self,
        k: &Kernel,
        pv: ProtoVertexId,
        grown: ProtoVertex,
    ) -> Result<()> {
        let v = self
            .proto_vertex(pv)
            .ok_or(dangling("proto vertex is deleted"))?;
        if self.growth_reaches_another(
            k,
            v.position(),
            v.tolerance(k),
            grown.position(),
            grown.tolerance(k),
            None,
            v.vertex_definitions(),
        )? {
            return Err(self.refuse_growth_overlap(grown.tolerance(k)));
        }
        *self
            .pv_meta_mut(pv)
            .ok_or(dangling("proto vertex is deleted"))? = grown;
        self.pv_spatial_update(pv);
        Ok(())
    }

    /// Not upstream (#16637): after `resolve_proto_vertex` combined definitions, records
    /// `absorbed` at `pv` and places `pv` at the average of the definitions that remain.
    /// Upstream leaves the proto vertex at the average of all its definitions, absorbed
    /// ones included: a point no remaining definition is at, which an edge end was then
    /// continued to (out of its face's domain at a pole).
    ///
    /// The move takes `pv` off the point upstream's tolerance was set around, so it also
    /// records the computed points of every remaining definition (`absorbed_points_of`:
    /// its position and object points) and `survivor_ends`, the attached curve ends that
    /// trace to a remaining definition (`attached_curve_ends`). The write then widens the
    /// tolerance to reach every point recorded, in this or an earlier resolution
    /// ([`ProtoVertex::set_position`]).
    ///
    /// The move needs every one of those points. If one could not be computed (`bounded`
    /// false, now or in an earlier resolution, or a remaining definition's point), or if
    /// the average is not finite, `pv` stays at upstream's position. It then covers only
    /// the absorbed points there.
    ///
    /// Not upstream (#18312): the placed vertex is written only when its grown tolerance
    /// reaches no vertex definition of another proto vertex that its tolerance before kept
    /// clear of ([`Self::set_grown_proto_vertex`]); refused otherwise, with `pv` unchanged.
    fn place_at_survivors(
        &mut self,
        k: &Kernel,
        brep: &impl ProtoBrep<O>,
        pv: ProtoVertexId,
        absorbed: &[Point3],
        survivor_ends: &[Point3],
        bounded: bool,
    ) -> Result<()> {
        let mut v = self
            .proto_vertex(pv)
            .ok_or(dangling("proto vertex is deleted"))?
            .clone();
        v.absorb(absorbed, bounded);
        let unbounded = v.absorbed_unbounded();
        let live = v.vertex_definitions().to_vec();
        let mut position = None;
        let mut held = survivor_ends.to_vec();
        if !unbounded && !live.is_empty() {
            let mut sum = Point3::new(0.0, 0.0, 0.0);
            let mut all_bounded = true;
            for &vd in &live {
                sum += self.vd_ref(vd)?.position();
                let (points, bounded) = self.absorbed_points_of(k, brep, vd);
                held.extend(points);
                all_bounded = all_bounded && bounded;
            }
            let average = sum / live.len() as f64;
            position = (all_bounded && finite_point(average)).then_some(average);
        }
        // a move: the remaining definitions' points are covered from the new position. With
        // no move the position is the one upstream's tolerance was set around, which then
        // stands for them (as when the vertex does not move at all).
        if position.is_some_and(|p| p != v.position()) {
            v.absorb(&held, true);
        }
        match position {
            Some(p) => v.set_position(p),
            None => v.cover_absorbed(),
        }
        self.set_grown_proto_vertex(k, pv, v)
    }

    /// Not upstream (#27975): when two grazing-crossing definitions on the same `(Face, Edge)`
    /// or `(Face, Face)` topology are combined across a distance past `factor * (t1 + t2)`,
    /// re-projects the surviving definition `keep` onto the midpoint between `keep` and `drop`
    /// and verifies that every attached proto-edge curve end at `pv` either already lies within
    /// half of `Test #82`'s ratio limit (`LARGE_SMALL_SIZE_RATIO * min_brep_tol`) or can be
    /// extended/trimmed onto the centered point by `imprint_ends`. Returning `false` leaves the
    /// two definitions uncombined so a refusal never turns into an invalid body.
    fn recenter_same_contact_definition(
        &mut self,
        k: &Kernel,
        brep: &impl ProtoBrep<O>,
        keep: VertexDefId,
        drop: VertexDefId,
        dist: f64,
    ) -> Result<bool> {
        let limit = self.wide_vertex_limit();
        let ceiling = crate::topology::brep::validation::GROWTH_PAST_RATIO * limit;
        let (keep_pos, keep_tol, keep_pv, mut pc1, mut pc2) = {
            let d = self.vd_ref(keep)?;
            (
                d.position(),
                d.tolerance(k),
                d.proto_vertex(),
                *d.brep_point_classif(1),
                *d.brep_point_classif(2),
            )
        };
        let Some(pv) = keep_pv else {
            return Ok(false);
        };
        let drop_pos = self.vd_ref(drop)?.position();
        let mid = keep_pos + (drop_pos - keep_pos) * 0.5;
        let project = |pc: &mut PointClassification<O>| -> Result<bool> {
            match pc.compute_point_parameters(k, brep, mid) {
                Ok(()) => Ok(pc.are_parameters_set()),
                Err(e) if e.is_unported_or_cancelled() => Err(e),
                Err(_) => Ok(false),
            }
        };
        let projected_pv_pos = |candidate: Point3| -> Option<Point3> {
            let p = self.proto_vertex(pv)?;
            if p.absorbed_unbounded() {
                return Some(p.position());
            }
            let mut sum = Point3::new(0.0, 0.0, 0.0);
            let mut count = 0usize;
            for &vd in p.vertex_definitions() {
                if vd == drop {
                    continue;
                }
                let pt = if vd == keep {
                    candidate
                } else if let Some(d) = self.vertex_def(vd) {
                    d.position()
                } else {
                    continue;
                };
                sum += pt;
                count += 1;
            }
            if count == 0 {
                return Some(p.position());
            }
            let avg = sum / count as f64;
            finite_point(avg).then_some(avg)
        };
        if project(&mut pc1)? && project(&mut pc2)? {
            let found = match find_position_from_pcs(k, brep, &mut pc1, &mut pc2) {
                Ok(f) => Some(f),
                Err(e) if e.is_unported_or_cancelled() => return Err(e),
                Err(_) => None,
            };
            if let Some(found) = found {
                let reach = found
                    .position
                    .distance(keep_pos)
                    .max(found.position.distance(drop_pos));
                let pv_after = projected_pv_pos(found.position).unwrap_or(found.position);
                let ok_pos = finite_point(found.position)
                    && reach.is_finite()
                    && crate::geom::tol::vertex_tol_covering_gap(reach, found.position) < ceiling
                    && self.attached_ends_fit_within_limit(k, brep, pv, pv_after, limit)?;
                if ok_pos
                    && !self.growth_reaches_another(
                        k,
                        keep_pos,
                        keep_tol,
                        found.position,
                        reach.max(keep_tol),
                        keep_pv,
                        &[keep, drop],
                    )?
                {
                    let d = self
                        .vertex_def_mut(keep)
                        .ok_or(dangling("vertex definition is deleted"))?;
                    *d.brep_point_classif_mut(1) = pc1;
                    *d.brep_point_classif_mut(2) = pc2;
                    d.set_position(k, found.position)?;
                    return Ok(true);
                }
            }
        }
        let pv_after = projected_pv_pos(keep_pos).unwrap_or(keep_pos);
        Ok(
            crate::geom::tol::vertex_tol_covering_gap(dist, keep_pos) < ceiling
                && self.attached_ends_fit_within_limit(k, brep, pv, pv_after, limit)?,
        )
    }

    /// Not upstream (WR-306): the hull points the definition `from`, about to be combined
    /// away, recorded for the self-loops it absorbed go to `to`, which grows to cover them
    /// where it is ([`VertexDefinition::take_over_hull`]). Nothing changes when `from` holds
    /// none. Not upstream (#18312): nor when the growth would reach another vertex
    /// definition `to`'s tolerance kept clear of ([`Self::growth_reaches_another`]); the
    /// combine is refused then.
    ///
    /// # Errors
    ///
    /// [`SolidError::InvalidInput`] for a deleted definition; [`SolidError::Failed`] when
    /// a point lies at no finite distance from `to`, and the refusal
    /// ([`Self::refuse_growth_overlap`]) of a growth into another definition (`to` is
    /// unchanged in both).
    fn hand_over_hull(&mut self, k: &Kernel, from: VertexDefId, to: VertexDefId) -> Result<()> {
        let hull = self.vd_ref(from)?.absorbed_hull().to_vec();
        if hull.is_empty() {
            return Ok(());
        }
        let current = self.vd_ref(to)?;
        let mut grown = current.clone();
        grown.take_over_hull(k, &hull)?;
        if self.growth_reaches_another(
            k,
            current.position(),
            current.tolerance(k),
            grown.position(),
            grown.tolerance(k),
            current.proto_vertex(),
            &[to, from],
        )? {
            return Err(self.refuse_growth_overlap(grown.tolerance(k)));
        }
        *self
            .vertex_def_mut(to)
            .ok_or(dangling("vertex definition is deleted"))? = grown;
        Ok(())
    }

    /// Sets the vertex definitions listed at `pv`.
    fn write_vertex_definitions(
        &mut self,
        pv: ProtoVertexId,
        vds: &[Option<VertexDefId>],
    ) -> Result<()> {
        let keep = vds.iter().flatten().copied().collect();
        self.pv_set_vertex_defs(pv, keep)
    }

    /// Not upstream: the combine radius of two vertex definitions in units of their summed
    /// tolerances: [`EXACT_TOL_FACTOR`] when both are exactly placed (each source object a
    /// vertex, an edge on a line or a face on a plane), upstream's `VD_TOL_FACTOR`
    /// otherwise.
    fn vertex_combine_factor(
        &self,
        brep: &impl ProtoBrep<O>,
        vd1: VertexDefId,
        vd2: VertexDefId,
    ) -> Result<f64> {
        let exact = |vd: VertexDefId| -> Result<bool> {
            let d = self.vd_ref(vd)?;
            Ok(exactly_placed(brep, d.src_topo(1)) && exactly_placed(brep, d.src_topo(2)))
        };
        Ok(if exact(vd1)? && exact(vd2)? {
            EXACT_TOL_FACTOR
        } else {
            VD_TOL_FACTOR
        })
    }

    /// Not upstream: the combine radius of two edge definitions of one proto edge in units
    /// of their summed tolerances: [`EXACT_TOL_FACTOR`] when both are exactly placed (each
    /// source object a vertex, an edge on a line or a face on a plane, and the 3D curve a
    /// line), upstream's factor 5 otherwise.
    fn edge_combine_factor(
        &self,
        brep: &impl ProtoBrep<O>,
        ed1: EdgeDefId,
        ed2: EdgeDefId,
    ) -> Result<f64> {
        let exact = |ed: EdgeDefId| -> Result<bool> {
            let d = self.ed_ref(ed)?;
            Ok(exactly_placed(brep, d.src_topo(1))
                && exactly_placed(brep, d.src_topo(2))
                && matches!(
                    curve_of(brep, d.xsect_curve_3d())?.kind(),
                    CurveKind::Line(_)
                ))
        };
        Ok(if exact(ed1)? && exact(ed2)? {
            EXACT_TOL_FACTOR
        } else {
            ED_TOL_FACTOR
        })
    }

    /// Not upstream: notes ([`ProtoTopologyManager::note_seam_straddle`]) the point of
    /// `pc1`, `pc2`, which the proto vertex `pv` takes in as its definition `vd` on the
    /// same objects, when on one B-rep both are on one face and their parameters lie
    /// across the face's seam from each other ([`params_across_seam`]): `vd` then stands
    /// for two points on either side of the seam, so for a point on it.
    ///
    /// # Errors
    ///
    /// [`SolidError::InvalidInput`] for a deleted definition; those of
    /// [`find_position_from_pcs`].
    fn note_if_across_seam(
        &mut self,
        k: &Kernel,
        brep: &impl ProtoBrep<O>,
        pv: ProtoVertexId,
        vd: VertexDefId,
        pc1: &mut PointClassification<O>,
        pc2: &mut PointClassification<O>,
    ) -> Result<()> {
        for side in [1, 2] {
            let new = if side == 1 { &*pc1 } else { &*pc2 };
            let old = self.vd_ref(vd)?.brep_point_classif(side);
            let on_one_face = new.point_class() == PointClassType::Face
                && old.point_class() == PointClassType::Face
                && new.object() == old.object()
                && new.are_parameters_set()
                && old.are_parameters_set();
            let Some(face) = new.object().filter(|_| on_one_face) else {
                continue;
            };
            let Some(domain) = brep.face_uv_domain(face) else {
                continue;
            };
            if params_across_seam(new.uv_param(), old.uv_param(), &domain) {
                let point = find_position_from_pcs(k, brep, pc1, pc2)?.position;
                self.note_seam_straddle(SeamStraddle {
                    pv,
                    vd,
                    side,
                    point,
                });
                return Ok(());
            }
        }
        Ok(())
    }

    /// Finds or creates a vertex definition of the classifications `pc1`, `pc2` at
    /// the proto vertex `pv` (`AddVertexDefinition(rPC1, rPC2, ..)`): an existing
    /// definition on the same two topology objects, or a new one
    /// ([`ProtoTopologyManager::create_vertex_definition`], which may compute the
    /// classifications' parameters) listed at `pv`, whose position becomes the average
    /// of its definitions' and whose tolerance grows to the objects' zone tolerances.
    /// Returns the definition and whether it was created.
    ///
    /// # Errors
    ///
    /// `SM_ERR_NULL_POINTER` when either classification is not on a topology object;
    /// those of [`ProtoTopologyManager::create_vertex_definition`].
    pub fn add_vertex_definition_from_pcs(
        &mut self,
        k: &Kernel,
        brep: &impl ProtoBrep<O>,
        pv: ProtoVertexId,
        pc1: &mut PointClassification<O>,
        pc2: &mut PointClassification<O>,
    ) -> Result<(VertexDefId, bool)> {
        let off = || SolidError::topology(OP_ADD_VD, TopologyFailure::ClassificationOffTopology);
        let topo1 = as_topology(pc1.object()).ok_or_else(off)?;
        let topo2 = as_topology(pc2.object()).ok_or_else(off)?;

        // Reuse an existing VertexDefinition on the same source topology only when keeping
        // the proto vertex at that definition's position can still cover the incoming point
        // within `Test #82`'s ratio limit (`LARGE_SMALL_SIZE_RATIO * max(tol1, tol2)`), or
        // when they lie within the vertex-definition combine tolerance, or either side is a
        // fixed Vertex, or both points belong to one proved edge-face band crossing (#17595).
        // Otherwise a distinct grazing crossing captured into this proto vertex via
        // overlapping uncertainty regions gets its own definition so `resolve_proto_vertex`
        // can recenter/merge them cleanly (#27975) or leave both vertices separate (#33617).
        // A point with no position (neither classification has its parameters, or the object
        // cannot be evaluated there) measures no distance to tell two crossings apart by: the
        // first matching definition stands for it, as before #33617.
        let matching = self.matching_vertex_definitions(pv, Some(topo1), Some(topo2))?;
        if !matching.is_empty() {
            let is_vertex = |t: O| t.class_kind() == ClassObjectKind::Vertex;
            let new_pos = if is_vertex(topo1) || is_vertex(topo2) {
                None
            } else {
                let mut pc1_probe = *pc1;
                let mut pc2_probe = *pc2;
                match find_position_from_pcs(k, brep, &mut pc1_probe, &mut pc2_probe) {
                    Ok(found) => Some(found.position),
                    Err(e) if e.is_unported_or_cancelled() => return Err(e),
                    Err(_) => None,
                }
            };
            let reuse = if let Some(new_pos) = new_pos {
                let new_tol = max3(pc1.tolerance(), pc2.tolerance(), self.raw_tolerance());
                let factor =
                    if exactly_placed(brep, Some(topo1)) && exactly_placed(brep, Some(topo2)) {
                        EXACT_TOL_FACTOR
                    } else {
                        VD_TOL_FACTOR
                    };
                let limit = self.result_wide_vertex_limit();
                let mut closest: Option<(f64, VertexDefId)> = None;
                for &vd in &matching {
                    let v = self.vd_ref(vd)?;
                    let dist = new_pos.distance(v.position());
                    let within_combine = dist <= factor * (v.tolerance(k) + new_tol);
                    let within_limit =
                        crate::geom::tol::vertex_tol_covering_gap(dist, v.position()) < limit;
                    if (within_combine || within_limit)
                        && closest.is_none_or(|(best, _)| dist < best)
                    {
                        closest = Some((dist, vd));
                    }
                }
                if closest.is_none() && self.is_same_edge_face_crossing(k, brep, pv, pc1, pc2)? {
                    matching.first().copied()
                } else {
                    closest.map(|(_, vd)| vd)
                }
            } else {
                matching.first().copied()
            };
            if let Some(vd) = reuse {
                // Not upstream: the point may be the existing definition's across a seam
                self.note_if_across_seam(k, brep, pv, vd, pc1, pc2)?;
                return Ok((vd, false));
            }
        }

        // create Vertex definition for input PointClassifications
        let vd = self.create_vertex_definition(k, brep, pc1, pc2)?;

        // add VertexDef to ProtoVertex list
        self.pv_attach_vertex_def(pv, vd)?;

        // ProtoVertex position = Avg(VertexDef positions)
        let vds = self
            .proto_vertex(pv)
            .ok_or(dangling("proto vertex is deleted"))?
            .vertex_definitions()
            .to_vec();
        let mut avg = Point3::new(0.0, 0.0, 0.0);
        for &x in &vds {
            avg += self.vd_ref(x)?.position();
        }
        let position = avg / vds.len() as f64;

        // ProtoVertex ZoneTol3d
        let tol1 = zone_tol_of(k, brep, pc1.object())?;
        let tol2 = zone_tol_of(k, brep, pc2.object())?;
        let this = self
            .pv_meta_mut(pv)
            .ok_or(dangling("proto vertex is deleted"))?;
        // (also covers the points of definitions combined away here earlier, #16637)
        this.set_position(position);
        let tol = max3(this.raw_tolerance(), tol1, tol2);
        this.set_raw_tolerance(tol);
        self.pv_spatial_update(pv);
        Ok((vd, true))
    }

    // ---- SmProtoEdge -----------------------------------------------------------------

    /// The definition of the proto edge `pe` identical to the proposed one of the
    /// interval pair `ci1`, `ci2` (`FindMatchingEdgeDefinition`): the same shape
    /// between the proto edge's ends and the same source objects as the intervals'
    /// midpoints. `cc1` is the classification `ci1` belongs to (its curve is the
    /// intersection curve).
    ///
    /// # Errors
    ///
    /// Those of [`ProtoTopologyManager::is_same_edge_definition`];
    /// [`SolidError::InvalidInput`] for a deleted proto edge.
    pub fn find_matching_edge_definition(
        &self,
        k: &Kernel,
        brep: &impl ProtoBrep<O>,
        pe: ProtoEdgeId,
        cc1: &CurveClassification<O>,
        ci1: &CurveInterval<O>,
        ci2: &CurveInterval<O>,
    ) -> Result<Option<EdgeDefId>> {
        let e = self
            .proto_edge(pe)
            .ok_or(dangling("proto edge is deleted"))?;
        let xsect_crv = cc1.curve();
        let ivl = ci1.interval;
        let (start, end) = (e.start_proto_vertex(), e.end_proto_vertex());

        for &this_ed in e.edge_definitions() {
            let (same, identical) = self.is_same_edge_definition(
                k, brep, this_ed, start, end, &ci1.mid, &ci2.mid, xsect_crv, &ivl,
            )?;
            if same && identical {
                return Ok(Some(this_ed));
            }
        }
        Ok(None)
    }

    /// Lists the edge definition `ed` at the proto edge `pe` (`AddEdgeDefinition`):
    /// the first definition sets the proto edge's interval; a later one is
    /// reparameterised to it (reversed when its mid tangent opposes the proto edge's)
    /// when needed. A definition owned by another proto edge is unlisted there.
    ///
    /// # Errors
    ///
    /// [`SolidError::InvalidInput`] for deleted objects or a failing mid evaluation
    /// (upstream then reads an uninitialised tangent); [`SolidError::Unported`] from
    /// the evaluations and the reparameterisation.
    pub fn add_edge_definition(
        &mut self,
        k: &Kernel,
        brep: &mut impl ProtoBrep<O>,
        pe: ProtoEdgeId,
        ed: EdgeDefId,
    ) -> Result<()> {
        let pe = self.pe_live(Some(pe))?;
        let d = self.ed_ref(ed)?;
        let ivl = d.xsect_interval();
        let owning_pe = d.proto_edge();
        let e = self
            .proto_edge(pe)
            .ok_or(dangling("proto edge is deleted"))?;

        if e.num_edge_definitions() == 0 {
            // set ProtoEdge->Interval = EdgeDefinition->Interval
            self.pe_meta_mut(pe)
                .ok_or(dangling("proto edge is deleted"))?
                .set_xsect_interval(ivl);
        } else {
            let pe_ivl = e.xsect_interval();
            let uninit = || dangling("mid tangent is uninitialised (evaluation failed)");
            // statuses passed on as the fork does (bcc6f01)
            let pe_tan = self
                .proto_edge_evaluate_mid(k, brep, pe, false, true)?
                .1
                .ok_or_else(uninit)?;
            let ed_tan = self
                .ed_ref(ed)?
                .evaluate_mid(k, brep, false, true)?
                .1
                .ok_or_else(uninit)?;

            // remember when ProtoEdge->Tan is opposite to EdgeDef->Tan
            let reverse = pe_tan.dot(ed_tan) < 0.0;

            // when EdgeDef parameter opposes ProtoEdges or Ivls don't match - reparameterize
            if reverse || !ivl.are_same(&pe_ivl) {
                self.ed_mut(ed)?.reparameterize(k, brep, &pe_ivl, reverse)?;
            }
        }

        // EdgeDef->Owner is not ProtoEdge - remove EdgeDef from its owner.
        if let Some(owner) = owning_pe {
            if owner != pe {
                let o = self
                    .pe_meta_mut(owner)
                    .ok_or(dangling("owning proto edge is deleted"))?;
                o.remove_edge_definition(ed)?;
            }
        }

        // add EdgeDef to this ProtoEdge
        self.pe_attach_edge_def(pe, ed)?;
        Ok(())
    }

    /// Adds the definition of the interval pair `ci1`, `ci2` to the proto edge `pe`
    /// unless an identical one exists (`AddEdgeDefinition(crCI1, crCI2)`): a trimmed
    /// copy of the intersection curve over `ci1`'s interval, on the intervals' midpoint
    /// objects, with the larger of the classifications' source tolerances. `cc1`,
    /// `cc2` are the classifications the intervals belong to.
    ///
    /// # Errors
    ///
    /// Those of [`ProtoTopologyManager::find_matching_edge_definition`] and of the
    /// curve copy (`SM_ERR_NULL_POINTER` without a copy);
    /// [`SolidError::InvalidInput`] for a midpoint object that is not topology (its
    /// type is read) or a missing curve.
    pub fn add_edge_definition_from_intervals(
        &mut self,
        k: &Kernel,
        brep: &mut impl ProtoBrep<O>,
        pe: ProtoEdgeId,
        cc1: &CurveClassification<O>,
        ci1: &CurveInterval<O>,
        cc2: &CurveClassification<O>,
        ci2: &CurveInterval<O>,
    ) -> Result<()> {
        // no work - identical EdgeDefinition already exists
        if self
            .find_matching_edge_definition(k, brep, pe, cc1, ci1, ci2)?
            .is_some()
        {
            return Ok(());
        }

        let mut ivl = ci1.interval;
        let topo1 = as_topology(ci1.mid.object());
        let topo2 = as_topology(ci2.mid.object());
        let tol = max2(cc1.src_zone_tol_3d(), cc2.src_zone_tol_3d());

        // copy and trim the XSectCurve3d to place in new EdgeDefinition
        let mut copy = curve_of(brep, cc1.curve())?.copy(k)?;
        // statuses passed on as the fork does (bcc6f01)
        copy.trim(k, &mut ivl, TrimMode::Notify)?;

        // the new definition reads both objects' types
        let topo1 = topo1.ok_or(dangling("source object is not topology"))?;
        let topo2 = topo2.ok_or(dangling("source object is not topology"))?;
        let c3 = brep
            .insert_curve(copy)
            .ok_or(dangling("curve store is full"))?;
        let new_ed = self.insert_edge_definition(
            EdgeDefinition::new(Some(c3), ivl, topo1, topo2, tol, None, None, Some(pe))
                .cut_from(cc1.curve(), ci1.interval),
        )?;
        // status ignored upstream; passed on as the fork does (bcc6f01)
        self.add_edge_definition(k, brep, pe, new_ed)?;
        Ok(())
    }

    /// Merges the proto edge `other` into `pe` (`CombineProtoEdge`): the larger
    /// tolerance, `other`'s overlapping proto edges, `other`'s ends moved to `pe`'s
    /// (listing `pe` at `pe`'s ends), `other`'s edge definitions added to `pe` (all
    /// of them, from a copy of the list), and `other`'s coincident proto faces moved
    /// to `pe`. An `other` from `pe`'s end to its start, the other way between the same
    /// two proto vertices, already ends at `pe`'s proto vertices: no end moves (not
    /// upstream, which compares start with start; see the file's deviations).
    ///
    /// # Errors
    ///
    /// [`SolidError::InvalidInput`] for deleted or null objects that are dereferenced;
    /// those of [`ProtoTopologyManager::add_edge_definition`] that cannot be ignored.
    pub fn combine_proto_edge(
        &mut self,
        k: &Kernel,
        brep: &mut impl ProtoBrep<O>,
        pe: ProtoEdgeId,
        other: ProtoEdgeId,
    ) -> Result<()> {
        // If they're the same, do nothing.
        if other == pe {
            return Ok(());
        }
        // fork bcc6f01 (`CombineProtoEdge` returns the status of its edits)
        let pe = self.pe_live(Some(pe))?;
        let other = self.pe_live(Some(other))?;
        let o = self
            .proto_edge(other)
            .ok_or(dangling("proto edge is deleted"))?
            .clone();
        let this = self
            .pe_meta_mut(pe)
            .ok_or(dangling("proto edge is deleted"))?;
        this.set_raw_tolerance(max2(this.raw_tolerance(), o.raw_tolerance()));
        this.append_overlapping_pes(o.overlapping_pes());

        let (this_start, this_end) = (this.start_proto_vertex(), this.end_proto_vertex());
        let (other_start, other_end) = (o.start_proto_vertex(), o.end_proto_vertex());
        // not upstream: running the other way between `pe`'s two proto vertices, `other`
        // keeps its ends, where it is listed, and `pe` is not listed there again
        let backwards = other_start.is_some()
            && other_end.is_some()
            && other_start == this_end
            && other_end == this_start;
        if other_start != this_start && !backwards {
            self.pe_set_start_pv(other, this_start)?;
            let os = self.pv_live(other_start)?;
            let removed = self
                .pv_meta_mut(os)
                .ok_or(dangling("proto vertex is deleted"))?
                .remove_proto_edge(other);
            removed?;
            let ts = self.pv_live(this_start)?;
            self.pv_meta_mut(ts)
                .ok_or(dangling("proto vertex is deleted"))?
                .add_proto_edge(pe);
        }

        if other_end != this_end && !backwards {
            self.pe_set_end_pv(other, this_end)?;
            let oe = self.pv_live(other_end)?;
            let removed = self
                .pv_meta_mut(oe)
                .ok_or(dangling("proto vertex is deleted"))?
                .remove_proto_edge(other);
            removed?;
            let te = self.pv_live(this_end)?;
            self.pv_meta_mut(te)
                .ok_or(dangling("proto vertex is deleted"))?
                .add_proto_edge(pe);
        }

        // Add in other PE's EdgeDefinitions, and remove them from pOtherPE.
        // AddEdgeDefinition already removes the definition from its previous owner, so
        // walk a copy of the list.
        let other_eds = self
            .proto_edge(other)
            .ok_or(dangling("proto edge is deleted"))?
            .edge_definitions()
            .to_vec();
        for ed in other_eds {
            self.add_edge_definition(k, brep, pe, ed)?;
            let _ = self.pe_remove_edge_def(other, ed);
        }

        // Take over pOtherPE's coincident ProtoFaces. The caller deletes pOtherPE right
        // after this call, and RemoveProtoEdge does not update ProtoFaces, so a
        // ProtoFace would otherwise keep pOtherPE in its coincident proto edges.
        let other_pfs = self
            .proto_edge(other)
            .ok_or(dangling("proto edge is deleted"))?
            .coinc_proto_faces()
            .to_vec();
        for pf in other_pfs {
            let pf_edges = self
                .proto_face_mut(pf)
                .ok_or(dangling("proto face is deleted"))?
                .coinc_proto_edges_mut();
            if let Some(idx) = pf_edges.iter().position(|&x| x == other) {
                pf_edges.remove(idx);
            }
            self.relate_coincident_pf(pe, pf)?;
        }
        self.pe_meta_mut(other)
            .ok_or(dangling("proto edge is deleted"))?
            .coinc_proto_faces_mut()
            .clear();
        Ok(())
    }

    /// Not upstream (WR-306, #1058): whether the proto edge from `start` back to itself,
    /// with first curve `int_curve` and definitions `eds`, is a speck its vertex holds.
    /// That needs both of `int_curve`'s ends to find one vertex definition of `start`,
    /// and every definition's curve, over its own interval, to lie within that
    /// definition's tolerance of its position, decided on a certified hull of the curve
    /// ([`curve_piece_within`]). That is what is proven; the vertex made from that
    /// definition standing for the whole curve is argued: `ImprintIntersections` then fits
    /// it to its edges and grows its tolerance to cover them. A curve with no certain
    /// hull, or one reaching past the tolerance, is not absorbed: the capture distance,
    /// which only says how far apart definitions are merged, never decides it. Returns that
    /// definition with the hull points of every definition's curve, which it records
    /// ([`VertexDefinition::absorb_hull`]) so that a later move keeps them covered.
    fn curve_inside_one_vertex(
        &self,
        k: &Kernel,
        brep: &impl ProtoBrep<O>,
        start: Option<ProtoVertexId>,
        int_curve: &Curve,
        eds: &[EdgeDefId],
    ) -> Result<Option<AbsorbedCurve>> {
        // A null or deleted proto vertex holds nothing: upstream's short branch raises
        // no error for it, so neither does this test.
        let Some(start) = start.filter(|&pv| self.proto_vertex(pv).is_some()) else {
            return Ok(None);
        };
        let ends = int_curve.ends(k)?;
        let Some(vd0) = self.closest_vertex_definition(start, ends.start)? else {
            return Ok(None);
        };
        if self.closest_vertex_definition(start, ends.end)? != Some(vd0) {
            return Ok(None);
        }
        let v0 = self.vd_ref(vd0)?;
        let (centre, reach) = (v0.position(), v0.tolerance(k));
        let mut hull = Vec::new();
        for &ed in eds {
            let d = self.ed_ref(ed)?;
            let ivl = d.xsect_interval();
            let curve = curve_of(brep, d.xsect_curve_3d())?;
            if !curve_piece_within(curve, &ivl, centre, reach) {
                return Ok(None);
            }
            // (`curve_piece_within` holds only with a certain hull)
            hull.extend(curve.piece_hull_points(&ivl).into_iter().flatten());
        }
        Ok(Some((vd0, hull)))
    }

    /// Not upstream (#29332): whether a self-loop proto edge `pe` at `pv` that would otherwise
    /// split `vd0` (`add_vtx_def`) into two definitions at `pt0` and `pt1` is a grazing-contact
    /// stretch that must be absorbed into `vd0` to avoid a dangling degree-1 spur on a face
    /// or a spurious closed loop on a seam (tangency-labs/solidcore#3651).
    ///
    /// Absorbs only when:
    /// - `vd0` lies on a face and at most one other proto edge meets `pv` (at least one end
    ///   would have no other edge on the face), or a trim meets a straight seam at `vd0`,
    ///   the whole analytic stretch lies in the trim's tolerance tube, and the stretch
    ///   projects to one point on the seam within tolerance,
    /// - `pt0` and `pt1` are not proved apart by `pv`'s grazing uncertainty regions
    ///   ([`Self::points_not_proved_apart_at`]),
    /// - every edge definition's certified convex hull stays within the grazing span around
    ///   `vd0`'s position and within the wide-vertex ceiling, and
    /// - covering that hull does not grow `vd0` into another vertex definition (`#18312`).
    #[allow(clippy::too_many_arguments)]
    fn grazing_self_loop_absorbable(
        &self,
        k: &Kernel,
        brep: &impl ProtoBrep<O>,
        pv: ProtoVertexId,
        pe: ProtoEdgeId,
        vd0: VertexDefId,
        eds: &[EdgeDefId],
        pt0: Point3,
        pt1: Point3,
        pe_tol: f64,
    ) -> Result<Option<Vec<(Point3, f64)>>> {
        let v0 = self.vd_ref(vd0)?;
        let on_face = v0.src_topo_type(1) == PointClassType::Face
            || v0.src_topo_type(2) == PointClassType::Face;
        let centre = v0.position();
        let vd_tol = v0.tolerance(k);
        let seam = if on_face {
            let mut other_pes: Vec<ProtoEdgeId> = self
                .proto_vertex(pv)
                .ok_or(dangling("proto vertex is deleted"))?
                .proto_edges()
                .iter()
                .copied()
                .filter(|&other| other != pe)
                .collect();
            other_pes.sort_unstable();
            other_pes.dedup();
            if other_pes.len() > 1 {
                return Ok(None);
            }
            None
        } else {
            // Both copies would inherit the seam classification. If they split the
            // seam at one place, the imprint closes a loop on the periodic face
            // while the other operand gets two vertices on its trim.
            if v0.src_topo_type(1) != PointClassType::Edge
                || v0.src_topo_type(2) != PointClassType::Edge
                || min2(centre.distance(pt0), centre.distance(pt1)) > vd_tol
            {
                return Ok(None);
            }
            let a = seam_curve(brep, v0.brep_point_classif(1))?;
            let b = seam_curve(brep, v0.brep_point_classif(2))?;
            let Some(axis) = a.xor(b).and_then(straight_seam_axis) else {
                return Ok(None);
            };
            let trim_side = if a.is_some() { 2 } else { 1 };
            let Some(trim) = v0.src_topo(trim_side) else {
                return Ok(None);
            };
            let (Some(trim_interval), Some(Some(trim_curve))) =
                (brep.edge_interval(trim), brep.edge_curve(trim))
            else {
                return Ok(None);
            };
            let Some(trim_curve) = brep.curve(trim_curve) else {
                return Ok(None);
            };
            Some((axis, trim_curve, trim_interval))
        };
        if !self.points_not_proved_apart_at(k, pv, pt0, vd_tol, pt1, vd_tol)? {
            return Ok(None);
        }
        let end_dist = pt0.distance(pt1);
        let span_bound = max2(centre.distance(pt0), centre.distance(pt1)) + vd_tol + pe_tol;
        let chord_bound = end_dist + vd_tol + pe_tol;
        let mut hull = Vec::new();
        let mut max_cover = vd_tol;
        for &ed in eds {
            k.check_cancelled(OP_RESOLVE_PE)?;
            let d = self.ed_ref(ed)?;
            let ivl = d.xsect_interval();
            let curve = curve_of(brep, d.xsect_curve_3d())?;
            let Some(pts) = curve.piece_hull_points(&ivl) else {
                return Ok(None);
            };
            for (hp, err) in pts {
                k.check_cancelled(OP_RESOLVE_PE)?;
                let r = centre.distance(hp) + err;
                let from_ends = max2(pt0.distance(hp), pt1.distance(hp)) + err;
                let needed = hp.distance(centre) * (1.0 + gamma(8)) + 2.0 * err;
                if !r.is_finite()
                    || !from_ends.is_finite()
                    || !needed.is_finite()
                    || r > span_bound
                    || from_ends > chord_bound
                {
                    return Ok(None);
                }
                if let Some((axis, _, _)) = seam {
                    let offset = seam_projection_offset(axis, centre, hp, err);
                    if !(offset.is_finite() && 2.0 * offset <= min2(vd_tol, pe_tol)) {
                        return Ok(None);
                    }
                }
                max_cover = max2(max_cover, needed);
                hull.push((hp, err));
            }
            if let Some((_, trim, trim_interval)) = seam {
                // A collapsed projection alone does not distinguish an arc across
                // the trim from a second representation of the trim at the contact.
                // The hull of a traced spline would only prove where its fit lies.
                let analytic = matches!(
                    curve.kind(),
                    CurveKind::Line(_)
                        | CurveKind::Ellipse(_)
                        | CurveKind::Hyperbola(_)
                        | CurveKind::Parabola(_)
                );
                if !analytic
                    || !curve.proved_near(
                        k,
                        &ivl,
                        trim,
                        &trim_interval,
                        min2(vd_tol, pe_tol),
                        &[],
                    )?
                {
                    return Ok(None);
                }
            }
        }
        if hull.is_empty() {
            return Ok(None);
        }
        let limit = self.wide_vertex_limit();
        let ceiling = crate::topology::brep::validation::GROWTH_PAST_RATIO * limit;
        if !(max_cover.is_finite() && max_cover < ceiling) {
            return Ok(None);
        }
        if self.growth_reaches_another(k, centre, vd_tol, centre, max_cover, Some(pv), &[vd0])? {
            return Ok(None);
        }
        Ok(Some(hull))
    }

    /// Not upstream (WR-306): the refusal of a split that would move a definition holding
    /// an absorbed curve where its tolerance cannot cover that curve without reaching
    /// another vertex definition, of its own proto vertex or of any other listed one (or
    /// to no finite distance from it: `needed` is `None`), kept
    /// for the Boolean to return as the other self-loop refusals are.
    fn refuse_moving_absorbed(&mut self, needed: Option<f64>) -> SolidError {
        let refusal = SolidError::boolean(
            OP_RESOLVE_PE,
            BooleanFailure::SelfLoopSplitReachesVertex { needed },
        );
        self.note_self_loop_refusal(refusal.clone());
        refusal
    }

    /// Not upstream (#18312): the refusal of a resolution that would grow a vertex
    /// definition or a proto vertex, to cover what it absorbed, to tolerance `needed` and
    /// into another vertex definition its tolerance kept clear of
    /// ([`Self::growth_reaches_another`]), kept for the Boolean to return as the self-loop
    /// refusals are.
    pub(crate) fn refuse_growth_overlap(&mut self, needed: f64) -> SolidError {
        let refusal = SolidError::boolean(
            OP_RESOLVE_PV,
            BooleanFailure::AbsorbedCoverReachesVertex { needed },
        );
        self.note_self_loop_refusal(refusal.clone());
        refusal
    }

    /// Not upstream (WR-306, #18312): whether a tolerance ball of radius `old_tol` at
    /// `before`, grown to radius `grown` at `centre`, reaches a vertex definition that the
    /// ball before kept clear of ([`grown_into`]): one of the proto vertex `own`, or of any
    /// other listed one, other than `skip` (the definitions the ball stands for) and deleted
    /// ones. An overlap the growth does not cause is left as upstream leaves it.
    ///
    /// # Errors
    ///
    /// [`SolidError::InvalidInput`] when `own` is deleted.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn growth_reaches_another(
        &self,
        k: &Kernel,
        before: Point3,
        old_tol: f64,
        centre: Point3,
        grown: f64,
        own: Option<ProtoVertexId>,
        skip: &[VertexDefId],
    ) -> Result<bool> {
        let mut pvs = Vec::new();
        if let Some(own) = own {
            self.proto_vertex(own)
                .ok_or(dangling("proto vertex is deleted"))?;
            pvs.push(own);
        }
        pvs.extend(self.proto_vertices().iter().filter(|&&pv| Some(pv) != own));
        for pv in pvs {
            // (a deleted proto vertex or definition holds no vertex)
            let Some(v) = self.proto_vertex(pv) else {
                continue;
            };
            for &x in v.vertex_definitions() {
                if skip.contains(&x) {
                    continue;
                }
                if let Some(d) = self.vertex_def(x) {
                    if grown_into(before, old_tol, centre, grown, d.position(), d.tolerance(k)) {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }

    /// Resolves the proto edge `pe` (`Resolve`). A proto edge from a proto vertex to
    /// itself loses its definitions when its first curve is shorter than twice its
    /// tolerance; when it is longer with ends farther apart than that, the start proto
    /// vertex gets a second vertex definition at the curve's end (unless the ends are
    /// already closest to different definitions). Not upstream: when the
    /// definition to split is on a vertex in either B-rep, the proto edge loses its
    /// definitions instead (tangency-labs/solidcore#480; see the module notes). Then, of every pair
    /// of definitions that can be combined, the redundant one is deleted. Returns the
    /// curves deleted.
    ///
    /// # Errors
    ///
    /// [`SolidError::InvalidInput`] for deleted or null objects that are dereferenced;
    /// those of [`ProtoTopologyManager::create_vertex_definition`] and of the curve
    /// length and ends; [`SolidError::Unported`] from the comparisons.
    pub fn resolve_proto_edge(
        &mut self,
        k: &Kernel,
        brep: &mut impl ProtoBrep<O>,
        pe: ProtoEdgeId,
    ) -> Result<Vec<O>> {
        let pe = self.pe_live(Some(pe))?;
        let mut deleted = Vec::new();
        let e = self
            .proto_edge(pe)
            .ok_or(dangling("proto edge is deleted"))?;
        let eds = e.edge_definitions().to_vec();
        if eds.is_empty() {
            return Ok(deleted);
        }

        // Check for degenerate ProtoEdge: Start and End on same ProtoVertex, and very
        // short.
        let (start, end) = (e.start_proto_vertex(), e.end_proto_vertex());
        let pe_ivl = e.xsect_interval();
        let pe_tol = e.raw_tolerance();
        if start == end {
            let first = *eds.first().ok_or(dangling("no edge definition"))?;
            let int_curve = curve_of(brep, self.ed_ref(first)?.xsect_curve_3d())?;
            let (len, _) = int_curve.approximate_length(k, &pe_ivl, 5, false)?;

            // Not upstream (WR-306, #1058): a curve whose ends find one vertex definition
            // and that provably lies within that definition's tolerance is that vertex,
            // not a closed edge on it, whether or not it is also shorter than upstream's
            // test (twice our own tolerance), which stays as it is. Only a curve inside
            // the vertex's tolerance marks the vertex for ImprintIntersections' fit; a
            // short curve outside it is dropped as upstream drops it, unmarked.
            let short = len < 2.0 * pe_tol;
            let inside = self.curve_inside_one_vertex(k, &*brep, start, int_curve, &eds)?;

            if short || inside.is_some() {
                if let Some((vd0, hull)) = inside {
                    // The edges that end on our proto vertex end on our curve, up to its
                    // length away from the vertex: ImprintIntersections fits the vertex
                    // to them. The definition keeps the curve's hull covered if a later
                    // split moves it.
                    self.vd_mut(vd0)?.absorb_hull(hull);
                    let start = self.pv_live(start)?;
                    self.pv_meta_mut(start)
                        .ok_or(dangling("proto vertex is deleted"))?
                        .set_absorbed_proto_edge();
                }
                // remove all of our EdgeDefinitions
                self.pe_clear_edge_defs(pe)?;
                for &ed in &eds {
                    deleted.extend(self.destruct_and_delete(ed));
                }
            } else {
                // Our IntCurve is longer than tolerance. Check start & end points.
                let ends = int_curve.ends(k)?;
                let (pt0, pt1) = (ends.start, ends.end);

                // Not upstream (WR-579, #1517; the fork's tangency-labs/smlib@9eec159):
                // a curve joining two of the proto vertex's definitions is split at each
                // other definition of it that lies on the curve.
                let joins_two = {
                    let start = self.pv_live(start)?;
                    let vd0 = self.closest_vertex_definition(start, pt0)?;
                    let vd1 = self.closest_vertex_definition(start, pt1)?;
                    (vd0 != vd1).then_some((start, vd0, vd1))
                };
                let dist = pt0.distance(pt1);
                if let Some((start, vd0, vd1)) = joins_two {
                    self.split_at_captured_vertex_definitions(
                        k,
                        brep,
                        pe,
                        start,
                        (pt0, pt1),
                        [vd0, vd1],
                    )?;
                } else if dist > 2.0 * pe_tol {
                    // Check whether there are two VertexDefs, one for each end.
                    let start = self.pv_live(start)?;
                    let mut add_vtx_def = false;
                    let vd0 = self.closest_vertex_definition(start, pt0)?;
                    let num_vds = self
                        .proto_vertex(start)
                        .map_or(0, ProtoVertex::num_vertex_definitions);
                    if num_vds < 2 {
                        add_vtx_def = true;
                    } else {
                        let vd1 = self.closest_vertex_definition(start, pt1)?;
                        if vd0 == vd1 {
                            add_vtx_def = true;
                        }
                    }

                    // Not upstream (tangency-labs/solidcore#480): the new definition
                    // copies vd0's classifications, so when vd0 is on a vertex in
                    // either B-rep both ends land on that one vertex there while the
                    // other B-rep gets an edge between two vertices. Treat the proto
                    // edge as degenerate instead, as the short-curve branch above does,
                    // when the whole curve stays within its ends' reach of vd0 (its
                    // ends are already one place there); a curve that leaves that
                    // reach is a real intersection that neither the split nor the drop
                    // keeps, so the Boolean is refused.
                    let on_vertex = match vd0 {
                        Some(vd0) => {
                            let v0 = self.vd_ref(vd0)?;
                            v0.src_topo_type(1) == PointClassType::Vertex
                                || v0.src_topo_type(2) == PointClassType::Vertex
                        }
                        None => false,
                    };
                    if add_vtx_def && on_vertex {
                        let vd0 = vd0.ok_or(dangling("proto vertex has no vertex definition"))?;
                        let v0 = self.vd_ref(vd0)?;
                        let centre = v0.position();
                        let vd_tol = v0.tolerance(k);
                        // Every definition's curve, over its own interval, from its own
                        // ends: the proto edge may hold different curves.
                        let mut left = None;
                        for &ed in &eds {
                            let d = self.ed_ref(ed)?;
                            let ivl = d.xsect_interval();
                            let curve = curve_of(brep, d.xsect_curve_3d())?;
                            let ends = [
                                curve.evaluate_point(k, ivl.min())?,
                                curve.evaluate_point(k, ivl.max())?,
                            ];
                            let reach = max2(centre.distance(ends[0]), centre.distance(ends[1]))
                                + vd_tol
                                + pe_tol;
                            if !curve_piece_within(curve, &ivl, centre, reach) {
                                left = Some(reach);
                                break;
                            }
                        }
                        if let Some(reach) = left {
                            let refusal = SolidError::boolean(
                                OP_RESOLVE_PE,
                                BooleanFailure::SelfLoopLeavesReach { reach },
                            );
                            // The Boolean's resolution only warns on a proto edge's error:
                            // the manager keeps the refusal for the Boolean to return.
                            self.note_self_loop_refusal(refusal.clone());
                            return Err(refusal);
                        }
                        self.pe_clear_edge_defs(pe)?;
                        for &ed in &eds {
                            deleted.extend(self.destruct_and_delete(ed));
                        }
                    } else if add_vtx_def {
                        let vd0 = vd0.ok_or(dangling("proto vertex has no vertex definition"))?;
                        if let Some(hull) = self.grazing_self_loop_absorbable(
                            k, &*brep, start, pe, vd0, &eds, pt0, pt1, pe_tol,
                        )? {
                            let v0 = self.vd_mut(vd0)?;
                            v0.absorb_hull(hull);
                            let pos = v0.position();
                            v0.set_position(k, pos)?;
                            self.pv_meta_mut(start)
                                .ok_or(dangling("proto vertex is deleted"))?
                                .set_absorbed_proto_edge();
                            self.pe_clear_edge_defs(pe)?;
                            for &ed in &eds {
                                deleted.extend(self.destruct_and_delete(ed));
                            }
                        } else {
                            // Create a new VtxDef, and set pVD0 to sPt0, and NewVD to sPt1.
                            // Not upstream (WR-306): vd0 may hold a curve it absorbed earlier,
                            // which the move must keep within its tolerance (`set_position`
                            // grows it). A move at no finite distance from that curve is
                            // refused before anything changes.
                            let Some(cover) = self.vd_ref(vd0)?.covering_tolerance(k, pt0) else {
                                return Err(self.refuse_moving_absorbed(None));
                            };
                            let v0 = self.vd_ref(vd0)?;
                            let mut pc1 = *v0.brep_point_classif(1);
                            let mut pc2 = *v0.brep_point_classif(2);
                            let created =
                                self.create_vertex_definition(k, brep, &mut pc1, &mut pc2);
                            // the classifications are vd0's own (passed by reference)
                            let v0 = self
                                .vertex_def_mut(vd0)
                                .ok_or(dangling("vertex definition is deleted"))?;
                            *v0.brep_point_classif_mut(1) = pc1;
                            *v0.brep_point_classif_mut(2) = pc2;
                            let new_vd = created?;

                            // Not upstream (WR-306): vd0's growth may not make it reach another
                            // vertex definition, of this proto vertex or of any other listed
                            // one, the new one at pt1 included, that its tolerance before the
                            // move kept clear of, or the two would make overlapping vertices;
                            // refused then, with the new definition deleted. An overlap the
                            // growth does not cause (or a NaN distance) is left as upstream
                            // leaves it.
                            let old_tol = self.vd_ref(vd0)?.tolerance(k);
                            let new_tol = self.vd_ref(new_vd)?.tolerance(k);
                            if grown_into(pt0, old_tol, pt0, cover, pt1, new_tol)
                                || self.growth_reaches_another(
                                    k,
                                    pt0,
                                    old_tol,
                                    pt0,
                                    cover,
                                    Some(start),
                                    &[vd0],
                                )?
                            {
                                self.delete_vertex_definition(new_vd);
                                return Err(self.refuse_moving_absorbed(Some(cover)));
                            }

                            let v0 = self.vd_mut(vd0)?;
                            v0.set_position(k, pt0)?;
                            v0.set_point_parameters(k, brep)?;
                            let nv = self.vd_mut(new_vd)?;
                            nv.set_position(k, pt1)?;
                            nv.set_point_parameters(k, brep)?;

                            // status ignored upstream (passed on as the fork does, bcc6f01)
                            self.add_vertex_definition(start, new_vd)?;
                        }
                    }
                }
            }
        }

        // Now check EdgeDefs.
        let num = self
            .proto_edge(pe)
            .ok_or(dangling("proto edge is deleted"))?
            .num_edge_definitions();
        if num < 2 {
            return Ok(deleted);
        }

        // Pairwise (upstream steps the unsigned indices back after a removal; the
        // first index wraps around and back to 0):
        let mut ii: usize = 0;
        loop {
            let size = self.pe_eds_len(pe)?;
            if ii >= size.wrapping_sub(1) {
                break;
            }
            let Some(ed1) = self.pe_ed_at(pe, ii)? else {
                ii = ii.wrapping_add(1);
                continue;
            };
            let mut jj = ii + 1;
            while jj < self.pe_eds_len(pe)? {
                let Some(ed2) = self.pe_ed_at(pe, jj)? else {
                    jj += 1;
                    continue;
                };
                // statuses passed on as the fork does
                // (bcc6f01)
                let factor = self.edge_combine_factor(&*brep, ed1, ed2)?;
                let delete_which =
                    self.can_combine_edge_definitions_within(k, brep, ed1, ed2, factor)?;
                if delete_which == 1 {
                    self.pe_remove_edge_def(pe, ed1)?;
                    deleted.extend(self.destruct_and_delete(ed1));
                    ii = ii.wrapping_sub(1);
                    break;
                } else if delete_which == 2 {
                    self.pe_remove_edge_def(pe, ed2)?;
                    deleted.extend(self.destruct_and_delete(ed2));
                    jj -= 1;
                }
                jj += 1;
            }
            ii = ii.wrapping_add(1);
        }
        Ok(deleted)
    }

    /// Not upstream (WR-579, #1517; the fork's tangency-labs/smlib@9eec159): the proto
    /// edge `pe` from `start` back to itself, whose curve ends `ends` find the two
    /// definitions `joined`, is split at each other definition of `start` that lies on
    /// its curve, then `start` is resolved. The capture ball holds the curve's ends and a
    /// third definition as one place, the definitions stay three vertices: kept whole,
    /// the edge ran past the third one, a vertex of its own face (two tubes a hair apart
    /// end to end).
    ///
    /// A definition counts when it is farther than twice `on_tol` from both ends and
    /// `DropPoint` (no guess, `on_tol` = the larger of the proto edge's raw tolerance
    /// and the definition's) finds it on the curve within `on_tol`, inside the
    /// interval. Splits run from the far end back, so `pe` stays the piece from the
    /// start.
    ///
    /// # Errors
    ///
    /// Those of the drops (propagated, as the fork's `SER`), of
    /// [`ProtoTopologyManager::proto_edge_split`] and of
    /// [`ProtoTopologyManager::resolve_proto_vertex`].
    fn split_at_captured_vertex_definitions(
        &mut self,
        k: &Kernel,
        brep: &mut impl ProtoBrep<O>,
        pe: ProtoEdgeId,
        start: ProtoVertexId,
        ends: (Point3, Point3),
        joined: [Option<VertexDefId>; 2],
    ) -> Result<()> {
        let e = self
            .proto_edge(pe)
            .ok_or(dangling("proto edge is deleted"))?;
        let ivl = e.xsect_interval();
        let pe_tol = e.raw_tolerance();
        let first = *e
            .edge_definitions()
            .first()
            .ok_or(dangling("no edge definition"))?;
        let curve = self.ed_ref(first)?.xsect_curve_3d();
        let vds = self
            .proto_vertex(start)
            .ok_or(dangling("proto vertex is deleted"))?
            .vertex_definitions()
            .to_vec();

        let mut splits = Vec::new();
        let int_curve = curve_of(brep, curve)?;
        for vd in vds {
            if joined.contains(&Some(vd)) {
                continue;
            }
            let v = self.vd_ref(vd)?;
            let pos = v.position();
            let on_tol = max2(pe_tol, v.tolerance(k));
            if pos.distance(ends.0) <= 2.0 * on_tol || pos.distance(ends.1) <= 2.0 * on_tol {
                continue;
            }
            let dropped = int_curve.drop_point(
                k,
                &ivl,
                pos,
                None,
                on_tol,
                None,
                SolverOperation::Minimize,
            )?;
            if dropped.success
                && dropped.distance <= on_tol
                && ivl.contains_value(dropped.parameter, -EFF_ZERO)
            {
                splits.push(dropped.parameter);
            }
        }

        // Split from the far end back, so that this proto edge stays the piece from the
        // start.
        splits.sort_by(f64::total_cmp);
        for &t in splits.iter().rev() {
            self.proto_edge_split(k, brep, pe, t)?;
        }
        // Each split left a definition of its own at the vertex's point: combined with
        // the vertex's there.
        if !splits.is_empty() {
            self.resolve_proto_vertex(k, &*brep, start)?;
        }
        Ok(())
    }

    fn pe_eds_len(&self, pe: ProtoEdgeId) -> Result<usize> {
        Ok(self
            .proto_edge(pe)
            .ok_or(dangling("proto edge is deleted"))?
            .num_edge_definitions())
    }

    fn pe_ed_at(&self, pe: ProtoEdgeId, i: usize) -> Result<Option<EdgeDefId>> {
        Ok(self
            .proto_edge(pe)
            .ok_or(dangling("proto edge is deleted"))?
            .edge_definitions()
            .get(i)
            .copied())
    }

    // ---- SmProtoTopologyManager ------------------------------------------------------

    /// Makes a vertex definition of the classifications `pc1`, `pc2`, neither listed
    /// nor owned (`CreateVertexDefinition`): at the position they agree on
    /// ([`find_position_from_pcs`], which may compute their parameters), with the
    /// largest of their tolerances and the manager's, and a gap of at least the
    /// classifications' and their deviation.
    ///
    /// # Errors
    ///
    /// [`SolidError::InvalidInput`] when the position cannot be found (upstream then
    /// reads an uninitialised position or gap); those of [`VertexDefinition::new`] and
    /// [`PointClassification::gap_3d`].
    pub fn create_vertex_definition(
        &mut self,
        k: &Kernel,
        brep: &impl ProtoBrep<O>,
        pc1: &mut PointClassification<O>,
        pc2: &mut PointClassification<O>,
    ) -> Result<VertexDefId> {
        // status ignored upstream; passed on as the fork does (bcc6f01)
        let found = find_position_from_pcs(k, brep, pc1, pc2)?;
        let pt = found.position;
        let mut gap = found.deviation;

        let mut tol = max2(pc1.tolerance(), pc2.tolerance());
        tol = max2(tol, self.raw_tolerance());

        gap = max2(gap, pc1.gap_3d(k, brep, None)?);
        gap = max2(gap, pc2.gap_3d(k, brep, None)?);

        let vd = VertexDefinition::new(k, brep, pc1, pc2, pt, tol, gap, None)?;
        self.insert_vertex_definition(vd)
    }

    /// Makes and lists a proto vertex of the classifications `pc1`, `pc2` when both
    /// can be imprinted (`CreateProtoVertex`; `None` otherwise): at the position they
    /// agree on, with a tolerance of at least their deviation, the manager's
    /// tolerance and both objects' zone tolerances.
    ///
    /// # Errors
    ///
    /// [`SolidError::InvalidInput`] when the position cannot be found (upstream then
    /// reads an uninitialised position or deviation); those of the zone tolerances
    /// and of [`ProtoTopologyManager::new_proto_vertex_with_pcs`].
    pub fn create_proto_vertex(
        &mut self,
        k: &Kernel,
        brep: &impl ProtoBrep<O>,
        pc1: &mut PointClassification<O>,
        pc2: &mut PointClassification<O>,
    ) -> Result<Option<ProtoVertexId>> {
        // Check inputs
        if !can_imprint(pc1.point_class()) || !can_imprint(pc2.point_class()) {
            return Ok(None);
        }

        // status ignored upstream; passed on as the fork does (bcc6f01)
        let found = find_position_from_pcs(k, brep, pc1, pc2)?;

        let tol = self.proto_vertex_tolerance_of_pcs(k, brep, found.deviation, pc1, pc2)?;

        let pv = self.new_proto_vertex_with_pcs(k, brep, pc1, pc2, found.position, tol)?;
        self.add_proto_vertex(pv);
        Ok(Some(pv))
    }

    /// The raw tolerance [`ProtoTopologyManager::create_proto_vertex`] gives a proto vertex
    /// of the classifications `pc1`, `pc2` whose position deviates by `deviation`: the
    /// largest of that deviation, the manager's tolerance and both objects' zone
    /// tolerances.
    ///
    /// # Errors
    ///
    /// Those of the zone tolerances.
    pub(crate) fn proto_vertex_tolerance_of_pcs(
        &self,
        k: &Kernel,
        brep: &impl ProtoBrep<O>,
        deviation: f64,
        pc1: &PointClassification<O>,
        pc2: &PointClassification<O>,
    ) -> Result<f64> {
        let tol1 = zone_tol_of(k, brep, pc1.object())?;
        let tol2 = zone_tol_of(k, brep, pc2.object())?;
        Ok(max4(deviation, self.raw_tolerance(), tol1, tol2))
    }

    /// The listed proto vertex containing `position`, or a new listed one there with
    /// the manager's tolerance (`FindOrCreateProtoVertex`); and whether it was
    /// created. Not upstream: a proto vertex is found only within the combined tolerance
    /// of the two points ([`ProtoTopologyManager::find_proto_vertex_within`], the point's
    /// being the manager's tolerance it would be created with).
    ///
    /// # Errors
    ///
    /// Those of [`ProtoTopologyManager::find_proto_vertex_within`].
    pub fn find_or_create_proto_vertex(
        &mut self,
        k: &Kernel,
        position: Point3,
    ) -> Result<(ProtoVertexId, bool)> {
        let found =
            self.find_proto_vertex_within(k, position, zone_tol3d(k, self.raw_tolerance()), None)?;
        if let Some(pv) = found {
            return Ok((pv, false));
        }
        let pv = self.new_proto_vertex(position, self.raw_tolerance())?;
        self.add_proto_vertex(pv);
        Ok((pv, true))
    }

    /// The first proto edge between `start` and `end` with a definition of the shape
    /// of the intersection interval `tgt_curve` over `tgt_domain` (`FindProtoEdge`),
    /// and whether that definition also has the midpoints' source objects. The
    /// candidates are `end`'s proto edges that `start` also lists, in `end`'s order.
    ///
    /// # Errors
    ///
    /// Those of [`ProtoTopologyManager::is_same_proto_edge`];
    /// [`SolidError::InvalidInput`] for deleted proto vertices.
    pub fn find_proto_edge(
        &self,
        k: &Kernel,
        brep: &impl ProtoBrep<O>,
        start: Option<ProtoVertexId>,
        end: Option<ProtoVertexId>,
        mid_pc1: &PointClassification<O>,
        mid_pc2: &PointClassification<O>,
        tgt_curve: Option<O>,
        tgt_domain: &Extent1d,
    ) -> Result<(Option<ProtoEdgeId>, bool)> {
        // no work - missing a start or end ProtoVertex
        let (Some(s), Some(e)) = (start, end) else {
            return Ok((None, false));
        };
        let pv1_edges = self
            .proto_vertex(s)
            .ok_or(dangling("proto vertex is deleted"))?
            .proto_edges();
        let pv2_edges = self
            .proto_vertex(e)
            .ok_or(dangling("proto vertex is deleted"))?
            .proto_edges();

        // find all existing PEs between the start and end PVs.
        let common: Vec<ProtoEdgeId> = pv2_edges
            .iter()
            .copied()
            .filter(|x| pv1_edges.contains(x))
            .collect();

        let mut identical = false;
        for pe in common {
            let (same, ident) = self.is_same_proto_edge(
                k, brep, pe, start, end, mid_pc1, mid_pc2, tgt_curve, tgt_domain,
            )?;
            identical = ident;
            if same {
                return Ok((Some(pe), identical));
            }
        }
        Ok((None, identical))
    }

    /// Makes and lists a proto edge from `start` to `end` with one definition of the
    /// interval pair `ci1`, `ci2` (`CreateProtoEdge`): copies of the intersection curve
    /// and of both classifications' first UV curves trimmed to `ci1`'s interval, on the
    /// intervals' midpoint objects, with the manager's tolerance. The proto edge is
    /// listed at both ends. `cc1`, `cc2` are the classifications the intervals belong
    /// to.
    ///
    /// # Errors
    ///
    /// Those of the curve copy and trim (`SM_ERR_NULL_POINTER` without a copy);
    /// `SM_ERR_NULL_POINTER` for a midpoint object that is not topology;
    /// [`SolidError::InvalidInput`] for a missing curve or end proto vertex.
    pub fn create_proto_edge(
        &mut self,
        k: &Kernel,
        brep: &mut impl ProtoBrep<O>,
        start: Option<ProtoVertexId>,
        end: Option<ProtoVertexId>,
        cc1: &CurveClassification<O>,
        ci1: &CurveInterval<O>,
        cc2: &CurveClassification<O>,
        ci2: &CurveInterval<O>,
    ) -> Result<ProtoEdgeId> {
        // Collect data for a new ProtoEdge.
        let p3d_curve = cc1.curve();
        let _ = cc2.curve() == p3d_curve;

        // Create a copy of the input curve and of its uv curves (copy statuses ignored), and
        // trim them to this CurveInterval.
        let mut copy = curve_of(brep, p3d_curve)?.copy(k)?;
        let mut uv1 = None;
        if let Some(c) = cc1.uv_curve1() {
            uv1 = ignore_soft(curve_of(brep, Some(c))?.copy(k))?;
        }
        let mut uv2 = None;
        if let Some(c) = cc2.uv_curve1() {
            uv2 = ignore_soft(curve_of(brep, Some(c))?.copy(k))?;
        }

        // The uv curves' trim statuses are ignored upstream, and passed on as the fork does
        // (bcc6f01): a uv curve whose trim refuses the interval refuses the edge. Not
        // upstream (WR-767): the 3D curve and the uv curves are trimmed to the one interval
        // none of their trims snaps ([`common_trim_interval`]). Upstream trims them in turn
        // with one interval, each trim snapping it onto a knot of its own curve, and the
        // edge takes the interval the last trim left: a uv curve's knot a few ulps from the
        // 3D curve's trim parameter leaves the edge's interval outside its 3D curve's
        // (`SmEdge` test 2).
        for u in [&uv1, &uv2].into_iter().flatten() {
            let mut probe = ci1.interval;
            u.copy(k)?.trim(k, &mut probe, TrimMode::IntervalOnly)?;
        }
        let joined: Vec<&Curve> = std::iter::once(&copy)
            .chain([&uv1, &uv2].into_iter().flatten())
            .collect();
        let domain = common_trim_interval(k, &joined, ci1.interval, OP_CREATE_PE)?;
        // Not upstream: a joined curve the common interval cannot hold refuses the edge. Its own
        // trim snaps an end further than 100 scaled zeros from `domain`, or it would have to be
        // reparametrised onto `domain` and is no B-spline (`trim_unsnapped`'s port invariant).
        // The curves then end at no one parameter, where upstream builds an edge that runs
        // past its 3D curve: the refusal replaces an invalid result, as in the offset's
        // `mate_edges`.
        trim_unsnapped(k, &mut copy, domain, OP_CREATE_PE)?;
        for u in [&mut uv1, &mut uv2].into_iter().flatten() {
            trim_unsnapped(k, u, domain, OP_CREATE_PE)?;
        }

        // Make an EdgeDefinition for the new ProtoEdge.
        let off = || SolidError::topology(OP_CREATE_PE, TopologyFailure::ClassificationOffTopology);
        let topo1 = as_topology(ci1.mid.object()).ok_or_else(off)?;
        let topo2 = as_topology(ci2.mid.object()).ok_or_else(off)?;
        let start_pv = self.pv_live(start)?;
        let end_pv = self.pv_live(end)?;

        let full = || dangling("curve store is full");
        let c3 = brep.insert_curve(copy).ok_or_else(full)?;
        let u1 = match uv1 {
            Some(c) => Some(brep.insert_curve(c).ok_or_else(full)?),
            None => None,
        };
        let u2 = match uv2 {
            Some(c) => Some(brep.insert_curve(c).ok_or_else(full)?),
            None => None,
        };

        // Create it.
        let new_pe = self.new_proto_edge(k, start, end, domain)?;
        let tol = self.raw_tolerance();
        let new_ed = self.insert_edge_definition(
            EdgeDefinition::new(Some(c3), domain, topo1, topo2, tol, u1, u2, Some(new_pe))
                .cut_from(p3d_curve, ci1.interval),
        )?;

        // Hook up pointers (status ignored upstream, passed on as the fork does).
        self.add_edge_definition(k, brep, new_pe, new_ed)?;
        self.add_proto_edge(new_pe);
        for pv in [start_pv, end_pv] {
            self.pv_meta_mut(pv)
                .ok_or(dangling("proto vertex is deleted"))?
                .add_proto_edge(new_pe);
        }
        Ok(new_pe)
    }

    /// Unlists the edge definition `ed` from its proto edge (not deleted), and with
    /// `remove_owner_if_empty` unlists and deletes that proto edge when it has no
    /// definitions left (`RemoveEdgeDefinition`).
    ///
    /// # Errors
    ///
    /// [`SolidError::InvalidInput`] for deleted objects or no proto edge; the removals'
    /// `SM_ERR` (passed on as the fork does, bcc6f01).
    pub fn remove_edge_definition(
        &mut self,
        ed: EdgeDefId,
        remove_owner_if_empty: bool,
    ) -> Result<()> {
        let owner = self.pe_live(self.ed_ref(ed)?.proto_edge())?;

        // status ignored upstream (passed on as the fork does)
        self.pe_remove_edge_def(owner, ed)?;

        let is_empty = self
            .proto_edge(owner)
            .is_some_and(|o| o.num_edge_definitions() < 1);
        if remove_owner_if_empty && is_empty {
            self.remove_proto_edge(owner)?;
            // SolidCraft fix 93efd6d (UB-239): drop the references to it first
            self.forget_proto_edge(owner);
            let _ = self.delete_proto_edge_object(owner);
        }
        Ok(())
    }

    /// Updates the proto topology after the edge `old_edge` of B-rep `which` was split
    /// into `new_edges` (`UpdateEdges`; nothing without an old edge or unless there are
    /// two new edges, one of them `old_edge`). Vertex definitions on the old edge whose
    /// parameter is only on the new edge move to it; edge definitions starting or
    /// ending at the proto vertex of `calling_vd` (the definition being imprinted) that
    /// contain the split point are trimmed there; and edge definitions on the old edge
    /// move to the new edge when their midpoint drops onto the new edge only, or closer
    /// to it.
    ///
    /// # Errors
    ///
    /// `SM_ERR_NULL_POINTER` when neither new edge is `old_edge`;
    /// [`SolidError::InvalidInput`] for deleted or null objects that are dereferenced
    /// (`calling_vd` is, when the edge was split); [`SolidError::Unported`] from the
    /// point solves and drops.
    pub fn update_edges(
        &mut self,
        k: &Kernel,
        brep: &mut impl ProtoBrep<O>,
        which: i32,
        old_edge: Option<O>,
        new_edges: &[O],
        calling_vd: Option<VertexDefId>,
    ) -> Result<()> {
        // no work - no split edge
        let Some(old_edge) = old_edge else {
            return Ok(());
        };

        // no work - not 2 NewEdges
        let &[e0, e1] = new_edges else {
            return Ok(());
        };
        let new_edge = if e0 == old_edge {
            e1
        } else if e1 == old_edge {
            e0
        } else {
            return Err(SolidError::topology(
                OP_UPDATE_EDGES,
                TopologyFailure::OldEdgeNotAmongSplit,
            ));
        };
        let unknown = || dangling("edge handle is unknown");
        let old_ivl = brep.edge_interval(old_edge).ok_or_else(unknown)?;
        let new_ivl = brep.edge_interval(new_edge).ok_or_else(unknown)?;

        // move VertexDefinitions between split Child1 (pOldEdge) and Child2 (pNewEdge)
        let vds = self.vertex_defs_on_src_topo(&*brep, which, old_edge)?;
        let mut moved_any_vd = false;
        for vd in vds {
            // no work - VD is CallingVD
            if Some(vd) == calling_vd {
                continue;
            }
            let v = self.vd_ref(vd)?;

            // no Work pVD SrcTopo is not an Edge
            if v.src_topo_type(which) != PointClassType::Edge {
                continue;
            }
            let edge = as_kind(v.src_topo(which), ClassObjectKind::Edge);

            // no work - pVD->Edge is not Tgt SplitEdge
            if edge != Some(old_edge) {
                continue;
            }

            let t = v.brep_t_param(which);
            let on_old_edge = old_ivl.contains_value(t, old_ivl.scaled_zero());
            let on_new_edge = new_ivl.contains_value(t, new_ivl.scaled_zero());

            // when pVD is only on the new Edge - change its srcTopo to the new Edge
            if on_new_edge && !on_old_edge {
                // passed on as the fork does (bcc6f01)
                self.set_vertex_def_src_topo(
                    vd,
                    which,
                    PointClassType::Edge,
                    Some(new_edge),
                    &*brep,
                )?;
                moved_any_vd = true;
            }
        }
        if moved_any_vd {
            self.compact_vd_side_bucket(which, old_edge, &*brep);
        }

        // next: move EdgeDefinitions between split Child1 (pOldEdge) and Child2 (pNewEdge)
        // Get the split point: It's one end of pOldEdge.
        let end_param = if old_ivl.mid() < new_ivl.mid() {
            old_ivl.max()
        } else {
            old_ivl.min()
        };
        let old_curve = edge_curve_of(brep, old_edge)?;
        let split_pt = curve_of(brep, Some(old_curve))?.evaluate_point(k, end_param)?;

        let calling_vd = calling_vd.ok_or(dangling("calling vertex definition is null"))?;
        let calling_pv = self.vd_ref(calling_vd)?.proto_vertex();
        let eds = self.edge_defs_for_update_edges(&*brep, which, old_edge, calling_pv)?;
        let tol = self.raw_tolerance();

        // (with WR-533 the upper parts of definitions split below are classified in their
        // turn, appended to the list)
        let mut eds = eds;
        let mut moved_any_ed = false;
        let mut next = 0;
        while let Some(&ed) = eds.get(next) {
            next += 1;
            let d = self.ed_ref(ed)?;
            let this_pe = self.pe_live(d.proto_edge())?;
            let pe = self
                .proto_edge(this_pe)
                .ok_or(dangling("proto edge is deleted"))?;
            let (pe_start, pe_end) = (pe.start_proto_vertex(), pe.end_proto_vertex());

            for at_start in [true, false] {
                // CallingPV is EdgeDef Start (End)
                let end_pv = if at_start { pe_start } else { pe_end };
                if end_pv != calling_pv {
                    continue;
                }
                let split_vtx = self.vd_ref(calling_vd)?.final_vertex(which);
                let tol_3d = xsect_tol_of(k, brep, Some(old_edge), split_vtx)?;

                // Split pt is inside the pED - trim pED
                let d = self.ed_ref(ed)?;
                let (mut do_trim, split_param) =
                    d.is_interior_point(k, brep, split_pt, tol_3d, at_start)?;
                if !do_trim {
                    continue;
                }
                // if we start and end on the same ProtoVertex, make sure we're
                // interior w.r.t. the other end as well.
                if pe_start == pe_end {
                    do_trim = d.is_interior_point(k, brep, split_pt, tol_3d, !at_start)?.0;
                }
                if !do_trim {
                    continue;
                }

                // trim instead of split
                let domain = d.xsect_interval();
                let (min, max) = if at_start {
                    (split_param, domain.max())
                } else {
                    (domain.min(), split_param)
                };
                self.ed_mut(ed)?
                    .set_xsect_interval_min_max(k, brep, min, max)?;

                // Also have to trim the curves: we want these to be in sync.
                let d = self.ed_ref(ed)?;
                let mut domain = d.xsect_interval();
                let (c3, u1, u2) = (d.xsect_curve_3d(), d.xsect_uv_curve(1), d.xsect_uv_curve(2));
                curve_of(brep, c3)?;
                trim_curve(k, brep, c3, &mut domain)?;
                trim_curve(k, brep, u1, &mut domain)?;
                trim_curve(k, brep, u2, &mut domain)?;
            }

            // Now check whether this EdgeDefintion is defined on the split SmEdge.
            let d = self.ed_ref(ed)?;
            if d.src_topo_type(which) != PointClassType::Edge {
                continue;
            }
            let edge = as_kind(d.src_topo(which), ClassObjectKind::Edge);
            if edge != Some(old_edge) {
                continue;
            }

            // Not upstream (WR-533, the fork's tangency-labs/smlib@f11d0ac): a coincident
            // EdgeDefinition that runs across the split point (an edge along the whole of
            // an arc that another edge's ends split twice in its middle) is split there
            // too, with its ProtoEdge (which finds the calling ProtoVertex at that point),
            // so each part lies on one of the two pieces of the edge. Upstream re-points
            // it whole to the piece under its midpoint, whose vertices are not its ends,
            // and Imprint finds no vertex for them (`SM_ERR_NULL_POINTER`). The upper
            // part, a new EdgeDefinition still on the old edge, is classified in its turn.
            let split_vtx = self.vd_ref(calling_vd)?.final_vertex(which);
            let tol_3d = xsect_tol_of(k, brep, Some(old_edge), split_vtx)?;
            let ed_ivl = d.xsect_interval();
            let ed_start = d.end_position(k, &*brep, true)?;
            let ed_end = d.end_position(k, &*brep, false)?;
            if split_pt.distance(ed_start) > tol_3d && split_pt.distance(ed_end) > tol_3d {
                let dropped = curve_of(brep, d.xsect_curve_3d())?.drop_point(
                    k,
                    &ed_ivl,
                    split_pt,
                    None,
                    tol_3d,
                    Some(ed_ivl.mid()),
                    SolverOperation::Minimize,
                );
                let at = match dropped {
                    Ok(drop)
                        if drop.success
                            && drop.distance <= tol_3d
                            && ed_ivl.contains_value(drop.parameter, -EFF_ZERO) =>
                    {
                        Some(drop.parameter)
                    }
                    Err(e) if e.is_unported_or_cancelled() => return Err(e),
                    _ => None,
                };
                if let Some(at) = at {
                    let pre_split_after: Vec<EdgeDefId> = self
                        .proto_edge(this_pe)
                        .map(|pe_rec| {
                            let defs = pe_rec.edge_definitions();
                            defs.iter()
                                .position(|&x| x == ed)
                                .map(|pos| defs.iter().skip(pos + 1).copied().collect())
                                .unwrap_or_default()
                        })
                        .unwrap_or_default();
                    let (_, new_pe) = self.proto_edge_split(k, brep, this_pe, at)?;
                    if let Some(new_pe) = new_pe {
                        // If splitting made the lower child (`this_pe`) incident to
                        // `calling_pv`, any not-yet-visited sibling definition that stayed
                        // on `this_pe` after `ed` (omitted by the initial lookup because it
                        // had neither matching source nor initial `calling_pv` incidence)
                        // must still reach the interior-point trim check in original order.
                        let lower_incident = self.proto_edge(this_pe).is_some_and(|pe_rec| {
                            pe_rec.start_proto_vertex() == calling_pv
                                || pe_rec.end_proto_vertex() == calling_pv
                        });
                        if lower_incident && !pre_split_after.is_empty() {
                            let lower_defs: Vec<EdgeDefId> = self
                                .proto_edge(this_pe)
                                .map(|pe_rec| pe_rec.edge_definitions().to_vec())
                                .unwrap_or_default();
                            let to_insert: Vec<EdgeDefId> = pre_split_after
                                .into_iter()
                                .filter(|sib| {
                                    lower_defs.contains(sib)
                                        && !eds.iter().take(next).any(|&seen| seen == *sib)
                                })
                                .collect();
                            if to_insert.iter().any(|sib| !eds.contains(sib)) {
                                let mut rebuilt = Vec::new();
                                rebuilt.extend(eds.iter().take(next).copied());
                                rebuilt.extend(to_insert.iter().copied());
                                rebuilt.extend(
                                    eds.iter()
                                        .skip(next)
                                        .copied()
                                        .filter(|d| !to_insert.contains(d)),
                                );
                                eds = rebuilt;
                            }
                        }
                        let upper = self
                            .proto_edge(new_pe)
                            .ok_or(dangling("proto edge is deleted"))?
                            .edge_definitions()
                            .to_vec();
                        for part in upper {
                            if !eds.contains(&part) {
                                eds.push(part);
                            }
                        }
                    }
                }
            }
            let d = self.ed_ref(ed)?;

            // Found a ProtoEdge on the edge that was split: drop the midpoint of the
            // definition to both edges' curves.
            // (status ignored upstream; passed on as the fork does, bcc6f01)
            let mid_pt = d
                .evaluate_mid(k, brep, true, false)?
                .0
                .unwrap_or(Vec3::UNDEF);

            let old_tol = brep.topology_tolerance(old_edge).ok_or_else(unknown)?;
            let this_tol = max2(10.0 * tol, 4.0 * old_tol);
            let sols_old = edge_point_solve(k, brep, old_curve, &old_ivl, mid_pt, this_tol)?;

            let new_tol = brep.topology_tolerance(new_edge).ok_or_else(unknown)?;
            let this_tol = max2(10.0 * tol, 4.0 * new_tol);
            let new_curve = edge_curve_of(brep, new_edge)?;
            let sols_new = edge_point_solve(k, brep, new_curve, &new_ivl, mid_pt, this_tol)?;

            let old_value = sols_old.as_ref().and_then(|s| s.first().copied());
            let new_value = sols_new.as_ref().and_then(|s| s.first().copied());
            if old_value.is_some() || new_value.is_some() {
                match (old_value, new_value) {
                    // Drop to Old failed (and to New succeeded).
                    (None, _) => {
                        self.set_edge_def_src_topo(
                            ed,
                            which,
                            PointClassType::Edge,
                            new_edge,
                            &*brep,
                        )?;
                        moved_any_ed = true;
                    }
                    // Drop to New failed (and to Old succeeded).
                    (_, None) => {}
                    // both drops worked: pick the closer one.
                    (Some(o), Some(n)) => {
                        if n < o {
                            self.set_edge_def_src_topo(
                                ed,
                                which,
                                PointClassType::Edge,
                                new_edge,
                                &*brep,
                            )?;
                            moved_any_ed = true;
                        }
                    }
                }
            }
        }
        if moved_any_ed {
            self.compact_ed_side_bucket(which, old_edge, &*brep);
        }
        Ok(())
    }

    /// Updates the proto topology after the face `old_face` of B-rep `which` was split
    /// by `splitting_edge` into itself and `new_face` (`UpdateFaces`): the faces' UV
    /// domains shrink to their trim curves; vertex and edge definitions on the old face
    /// move to the new face when their UV point is in the new face only. Not upstream:
    /// the proto faces on the old face are left as they are (upstream sorts them between
    /// the two children, work nothing reads; see the comment at the end). `splitting_edge`
    /// and `other_edge`, the splitting edge's counterpart in the other B-rep, were that
    /// sorting's inputs.
    ///
    /// # Errors
    ///
    /// Those of the owning-face domain and classification callbacks;
    /// [`SolidError::InvalidInput`] for deleted objects or unknown handles.
    pub fn update_faces(
        &mut self,
        k: &Kernel,
        brep: &mut impl ProtoBrep<O>,
        which: i32,
        old_face: O,
        new_face: O,
        splitting_edge: Option<O>,
        other_edge: Option<O>,
        calling_ed: Option<EdgeDefId>,
    ) -> Result<()> {
        let unknown = || dangling("face handle is unknown");

        // Face UVDomains = Min(current FaceUVDomain, UVTrimCurve domain) (statuses
        // ignored)
        let old_domain = brep.face_trim_uv_domain(k, old_face)?;
        let new_domain = brep.face_trim_uv_domain(k, new_face)?;

        if !brep
            .face_uv_domain(old_face)
            .ok_or_else(unknown)?
            .is_contained_by(&old_domain, 0.0)
        {
            brep.set_face_uv_domain(old_face, old_domain)
                .ok_or_else(unknown)?;
        }
        if !brep
            .face_uv_domain(new_face)
            .ok_or_else(unknown)?
            .is_contained_by(&new_domain, 0.0)
        {
            brep.set_face_uv_domain(new_face, new_domain)
                .ok_or_else(unknown)?;
        }

        // Not upstream (tangency-labs/solidcraft#35333): only the definitions this split can
        // move, not every one of the Boolean (module docs of `face_definitions`).
        let (vds, eds) = self.definitions_a_split_can_move(
            k,
            &*brep,
            which,
            old_face,
            &old_domain,
            &new_domain,
        )?;

        // move VertexDefinitions between split Child1 (pOldFace) and Child2 (pNewFace)
        let mut moved_any_vd = false;
        for vd in vds {
            k.work_counters.add_split_face_definition();
            let v = self.vd_ref(vd)?;
            if v.src_topo_type(which) != PointClassType::Face {
                continue;
            }
            let face = as_kind(v.src_topo(which), ClassObjectKind::Face);
            if face != Some(old_face) {
                continue;
            }

            let uv = v.brep_uv_param(which);
            let zone_tol = zone_tol_for_xsect_result(k, brep, old_face, new_face)?;
            let mut which_face = classify_param_on_faces(
                k,
                brep,
                uv,
                zone_tol,
                old_face,
                &old_domain,
                new_face,
                &new_domain,
            )?;
            // Not upstream (tangency-labs/solidcore#3700): on no child's interior, the child
            // its imprinted vertex is on (`final_vertices_child`).
            if which_face == 0 {
                which_face =
                    self.final_vertices_child(brep, which, &[&[vd]], old_face, new_face)?;
            }
            if which_face == 2 {
                // move the VertexDefinition (passed on as the
                // fork does, bcc6f01)
                self.set_vertex_def_src_topo(
                    vd,
                    which,
                    PointClassType::Face,
                    Some(new_face),
                    &*brep,
                )?;
                moved_any_vd = true;
            }
        }
        if moved_any_vd {
            self.compact_vd_side_bucket(which, old_face, &*brep);
        }

        // move EdgeDefinitions between split Child1 (pOldFace) and Child2 (pNewFace)
        let mut moved_any_ed = false;
        for ed in eds {
            if Some(ed) == calling_ed {
                continue;
            }
            k.work_counters.add_split_face_definition();
            let d = self.ed_ref(ed)?;
            let in_face = as_kind(d.src_topo(which), ClassObjectKind::Face);
            if in_face != Some(old_face) {
                continue;
            }

            let Some(face_uv) = self.edge_def_face_uv(k, &*brep, which, old_face, ed)? else {
                continue;
            };

            let zone_tol = zone_tol_for_xsect_result(k, brep, old_face, new_face)?;
            let mut which_face = classify_param_on_faces(
                k,
                brep,
                face_uv,
                zone_tol,
                old_face,
                &old_domain,
                new_face,
                &new_domain,
            )?;
            // Not upstream (tangency-labs/solidcore#3700): on no child's interior, the child
            // the imprinted vertices at its ends are on (`final_vertices_child`).
            if which_face == 0 && self.ed_ref(ed)?.proto_edge().is_some() {
                let ends = [
                    self.edge_def_start_proto_vertex(ed)?,
                    self.edge_def_end_proto_vertex(ed)?,
                ];
                if let [Some(start), Some(end)] =
                    ends.map(|pv| pv.and_then(|pv| self.proto_vertex(pv)))
                {
                    let ends = [start.vertex_definitions(), end.vertex_definitions()];
                    which_face =
                        self.final_vertices_child(brep, which, &ends, old_face, new_face)?;
                }
            }
            if which_face == 2 && in_face == Some(old_face) {
                self.set_edge_def_src_topo(ed, which, PointClassType::Face, new_face, &*brep)?;
                moved_any_ed = true;
            }
        }
        if moved_any_ed {
            self.compact_ed_side_bucket(which, old_face, &*brep);
        }

        // Not upstream: the proto faces on the split face are not re-sorted. Upstream
        // assigns each to the child face coincident with its other face (by binormals
        // across the splitting edge, else by classifying its coincident proto edges'
        // midpoints) and moves the proto edges on the other child to a new proto face.
        // Nothing reads a proto face's faces but that sorting itself, and the one reader of
        // the coincident proto edges past this point, `glue_coincident_brep_vertices`, takes
        // each of them once whatever proto face lists it. The sorting classified every
        // coincident proto edge of every proto face on the face at every split of it: a
        // union of two halves of a woven panel of 32 strips made 2,191,773 classifications
        // there, 2,154,634 of them on no face's interior, and they grew about 65 times for
        // each doubling of the strips.
        let _ = (splitting_edge, other_edge);
        Ok(())
    }

    /// The UV point on `face` of B-rep `which` by which [`ProtoTopologyManager::update_faces`]
    /// places the edge definition `ed`: its UV curve at the middle of its interval, else its
    /// middle point dropped on the face's surface. `None` when neither gives one.
    ///
    /// # Errors
    ///
    /// Those of the evaluations that [`ignore_soft`] passes on; [`SolidError::InvalidInput`]
    /// for a deleted definition or an unknown handle.
    pub(super) fn edge_def_face_uv(
        &self,
        k: &Kernel,
        brep: &impl ProtoBrep<O>,
        which: i32,
        face: O,
        ed: EdgeDefId,
    ) -> Result<Option<Point2>> {
        let d = self.ed_ref(ed)?;
        let uv_curve = d.xsect_uv_curve(which);
        let mid_param = d.xsect_interval().mid();
        if uv_curve.is_some() {
            if let Some(p) = ignore_soft(curve_of(brep, uv_curve)?.evaluate_point(k, mid_param))? {
                return Ok(Some(Point2::new(p.x, p.y)));
            }
        }
        // drop a 3d MidPoint to the surface.
        let surface = brep
            .face_surface(face)
            .ok_or(dangling("face handle is unknown"))?;
        // (status ignored upstream; passed on as the fork does, bcc6f01)
        let mid_pt = d
            .evaluate_mid(k, brep, true, false)?
            .0
            .unwrap_or(Vec3::UNDEF);
        Ok(ignore_soft(surface_drop_point(k, brep, surface, mid_pt))?.flatten())
    }

    /// Not upstream (tangency-labs/solidcore#3700): which child of a split face the B-rep
    /// `which` vertices already imprinted for a definition are on, for a definition that
    /// `classify_param_on_faces` finds on neither child's interior. `ends` holds the vertex
    /// definitions at each of its ends (one end for a vertex definition, two for an edge
    /// definition). 2 when every end has an imprinted vertex on `new_face`, one of them is on
    /// `new_face` only and none is on `old_face` only; else 0 (it stays on `old_face`, as
    /// upstream). A definition within the tolerance of the splitting edge is on neither
    /// interior, but the vertex imprinted for it, or at its ends, was put on one child by
    /// the split itself; the definition has to follow it, because its edge is later looked
    /// up by the vertices connected to its face (`proto_vertex_final_vertex`). A cut on a
    /// faceted body's facet made a 7e-7 crossing from a vertex imprinted inside the face to
    /// one 7e-7 away on the edge that split the face: the vertex went to the new child, the
    /// crossing stayed on the old one, and its imprint found no vertex connected to it.
    fn final_vertices_child(
        &self,
        brep: &impl ProtoBrep<O>,
        which: i32,
        ends: &[&[VertexDefId]],
        old_face: O,
        new_face: O,
    ) -> Result<i32> {
        let (mut old_only, mut new_only) = (false, false);
        for &vds in ends {
            let mut end_on_new = false;
            for &vd in vds {
                let Some(vtx) = self.vd_ref(vd)?.final_vertex(which) else {
                    continue;
                };
                let faces = brep.vertex_use_faces(vtx)?;
                let (old, new) = (
                    faces.contains(&Some(old_face)),
                    faces.contains(&Some(new_face)),
                );
                old_only |= old && !new;
                new_only |= new && !old;
                end_on_new |= new;
            }
            if !end_on_new {
                return Ok(0);
            }
        }
        Ok(if new_only && !old_only { 2 } else { 0 })
    }

    /// Not upstream (#31189): whether one of two exactly placed definitions of one proto
    /// vertex is a corner both operands have (a vertex `v1` of B-rep 1 on a vertex `v2` of
    /// B-rep 2) and the other the crossing of two line edges `e1`, `e2` that end there,
    /// which can only be that corner.
    ///
    /// The proof is on B-rep 2's own lines. Let `e1` be coincident with another edge `e3` of
    /// B-rep 2 that also ends at `v2` ([`ProtoTopologyManager::set_coincident_edges`]: end
    /// for end within their intersection tolerance, so everywhere). `e2` and `e3` are two
    /// lines through `v2`, and two lines meet once. The result has one edge for `e1` and
    /// `e3`, so `e2` meets that edge at `v2` and nowhere else. The computed crossing of `e2`
    /// with `e1` lies off the corner only because `e1` lies a gap `g` within the tolerance
    /// off `e3`: at `g / sin θ` along it, for edges at the angle `θ`, which passes the summed
    /// tolerances for a shallow `θ` (2.2e-5 for 3.5e-6 at 9 degrees). Kept as a second place
    /// it splits `e1` and `e2` beside the corner and not `e3`, which leaves `e3` two mates.
    /// The same holds with the B-reps' roles swapped.
    ///
    /// Without such an `e3` the crossing is kept: two edges that leave a corner at a shallow
    /// angle and cross beyond it are one edge up to the crossing and two past it. So is a
    /// crossing too far off for a vertex to cover within the check's limit.
    ///
    /// It is kept too where a face of `e1` and a face of `e2` are flush ([`flush_faces`]:
    /// one plane, facing one way), as the caps of two bodies of one height are: there the
    /// merge can refuse, with the crossing gone, what it builds with the crossing kept.
    ///
    /// # Errors
    ///
    /// Those of [`are_connected`] and [`flush_faces`]; [`SolidError::InvalidInput`] for
    /// deleted definitions.
    fn crossing_at_shared_corner(
        &self,
        k: &Kernel,
        topology: &impl ProtoTopology<O>,
        vd1: VertexDefId,
        vd2: VertexDefId,
    ) -> Result<bool> {
        let (d1, d2) = (self.vd_ref(vd1)?, self.vd_ref(vd2)?);
        if d1.proto_vertex().is_none() || d1.proto_vertex() != d2.proto_vertex() {
            return Ok(false);
        }
        let on = |d: &VertexDefinition<O>, kind: ClassObjectKind| {
            let (a, b) = (d.src_topo(1)?, d.src_topo(2)?);
            (a.class_kind() == kind && b.class_kind() == kind).then_some((a, b))
        };
        let corner_and_crossing = |c: &VertexDefinition<O>, x: &VertexDefinition<O>| {
            Some((
                on(c, ClassObjectKind::Vertex)?,
                on(x, ClassObjectKind::Edge)?,
            ))
        };
        let Some((corner, ((v1, v2), (e1, e2)))) = corner_and_crossing(d1, d2)
            .map(|found| (d1, found))
            .or_else(|| corner_and_crossing(d2, d1).map(|found| (d2, found)))
        else {
            return Ok(false);
        };
        let gap = d1.position().distance(d2.position());
        // the corner stays, so the cover is measured there, whichever definition came first
        let cover = crate::geom::tol::vertex_tol_covering_gap(gap, corner.position());
        let coverable = cover < self.wide_vertex_limit();
        if !coverable
            || !are_connected(topology, Some(v1), Some(e1))?
            || !are_connected(topology, Some(v2), Some(e2))?
        {
            return Ok(false);
        }
        // one place: within the two definitions' tolerances, as for two points
        let reach = d1.tolerance(k) + d2.tolerance(k);
        if flush_faces(k, topology, e1, e2, reach)? {
            return Ok(false);
        }
        for &(a, b) in self.coincident_edge_pairs() {
            if (a == e1 && b != e2 && are_connected(topology, Some(v2), Some(b))?)
                || (b == e2 && a != e1 && are_connected(topology, Some(v1), Some(a))?)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether two vertex definitions can be combined, and which to delete
    /// (`CanCombineVertexDefinitions`; 0 neither, 1 the first, 2 the second): for
    /// connected source pairs within five times their tolerances of each other, the
    /// one on higher-dimensional topology; otherwise, when both are on the same
    /// vertex in either B-rep or on the same objects in both, the one with the larger
    /// gap.
    ///
    /// # Errors
    ///
    /// `SM_ERR_NULL_POINTER` for a definition without a topology source object; those
    /// of the `topology` walks of [`are_connected`]; [`SolidError::InvalidInput`] for
    /// deleted definitions.
    pub fn can_combine_vertex_definitions(
        &self,
        k: &Kernel,
        topology: &impl ProtoTopology<O>,
        vd1: VertexDefId,
        vd2: VertexDefId,
    ) -> Result<u64> {
        self.can_combine_vertex_definitions_within(k, topology, vd1, vd2, VD_TOL_FACTOR)
    }

    /// [`ProtoTopologyManager::can_combine_vertex_definitions`] with the distance allowed
    /// between the two definitions `factor` times their summed tolerances (upstream's 5,
    /// or [`EXACT_TOL_FACTOR`] for exactly placed definitions).
    fn can_combine_vertex_definitions_within(
        &self,
        k: &Kernel,
        topology: &impl ProtoTopology<O>,
        vd1: VertexDefId,
        vd2: VertexDefId,
        factor: f64,
    ) -> Result<u64> {
        let v1 = self.vd_ref(vd1)?;
        let v2 = self.vd_ref(vd2)?;
        let null = || {
            SolidError::topology(
                OP_COMBINE_VD,
                TopologyFailure::DefinitionWithoutSourceTopology,
            )
        };
        let t11 = v1.src_topo(1).ok_or_else(null)?;
        let t12 = v1.src_topo(2).ok_or_else(null)?;
        let t21 = v2.src_topo(1).ok_or_else(null)?;
        let t22 = v2.src_topo(2).ok_or_else(null)?;

        // If both VDs are on the same Vertex in either Brep, then definitely combine.
        let mut force_combine = false;
        let is_vertex = |t: O| t.class_kind() == ClassObjectKind::Vertex;
        if is_vertex(t11) && t11 == t21 {
            force_combine = true;
        }
        if is_vertex(t12) && t12 == t22 {
            force_combine = true;
        }

        // Now, if they're sitting on the same topology in both Breps, combine.
        if t11 == t21 && t12 == t22 {
            force_combine = true;
        }

        // If either pair is not connected in their Brep, can't combine.
        if !are_connected(topology, Some(t11), Some(t21))? {
            return Ok(0);
        }
        if !are_connected(topology, Some(t12), Some(t22))? {
            return Ok(0);
        }

        // Check distance: if they're too far apart, we can't combine them — unless both
        // definitions sit on the exact same topology in both B-reps with at least one on a
        // face, belong to one proto vertex with no self-loop proto edge connecting them,
        // and that proto vertex's uncertainty regions (or a declared contact) did not prove
        // them apart (docs/booleans.md, "One point or two"). On `(Edge, Edge)` pairs the
        // existing operand edges (and any self-loop proto edges split by `resolve_proto_edge`)
        // already connect distinct crossings along the edge; on a face without a self-loop,
        // leaving both definitions uncombined imprints two isolated vertices in the face
        // interior so attached edges dangle as unsplit spurs.
        // Not upstream (#31189): nor can two definitions be two places when one is a corner
        // both operands have and the other a crossing of two edges that end there, one of
        // them coincident with the other's neighbour (`crossing_at_shared_corner`).
        let dist = v1.position().distance(v2.position());
        let mut tol = v1.tolerance(k) + v2.tolerance(k);
        tol *= factor;
        if dist > tol
            && !(factor <= EXACT_TOL_FACTOR
                && self.crossing_at_shared_corner(k, topology, vd1, vd2)?)
        {
            let on_face = t11.class_kind() == ClassObjectKind::Face
                || t12.class_kind() == ClassObjectKind::Face;
            let same_contact = if on_face && t11 == t21 && t12 == t22 {
                match (v1.proto_vertex(), v2.proto_vertex()) {
                    (Some(pv1), Some(pv2))
                        if pv1 == pv2 && !self.proto_vertex_has_self_loop(pv1) =>
                    {
                        self.points_not_proved_apart_at(
                            k,
                            pv1,
                            v1.position(),
                            v1.tolerance(k),
                            v2.position(),
                            v2.tolerance(k),
                        )?
                    }
                    _ => false,
                }
            } else {
                false
            };
            if !same_contact {
                return Ok(0);
            }
        }

        // get rid of the ones on the higher-dimensional Brep objects.
        let dim11 = topo_dimension(t11);
        let dim12 = topo_dimension(t12);
        let dim21 = topo_dimension(t21);
        let dim22 = topo_dimension(t22);

        let mut can_delete = 0;
        if dim11 < dim21 && dim12 <= dim22 {
            can_delete = 2;
        }
        if dim21 < dim11 && dim22 <= dim12 {
            can_delete = 1;
        }
        if dim12 < dim22 && dim11 <= dim21 {
            can_delete = 2;
        }
        if dim22 < dim12 && dim21 <= dim11 {
            can_delete = 1;
        }

        // Keep the one with the tighter gap.
        if force_combine && can_delete == 0 {
            can_delete = if v1.gap() > v2.gap() { 1 } else { 2 };
        }
        Ok(can_delete)
    }
}

/// Not upstream (WR-214): whether `curve` over `interval` lies within `reach` of `centre`,
/// decided on points whose convex hull holds that piece of the curve
/// ([`Curve::piece_hull_points`], each with the error bound of its coordinates): every
/// point's distance grown by its own rounding, plus twice its coordinates' error bound
/// (the bound is per coordinate, so the Euclidean error is at most `sqrt(3)` of it), must be
/// at most `reach`. `false` when the curve has no such certain hull, or for non-finite
/// data, so an unbounded curve is never taken as near.
fn curve_piece_within(curve: &Curve, interval: &Extent1d, centre: Point3, reach: f64) -> bool {
    let Some(points) = curve.piece_hull_points(interval) else {
        return false;
    };
    !points.is_empty()
        && points.iter().all(|&(p, err)| {
            let d = p.distance(centre) * (1.0 + gamma(8)) + 2.0 * err;
            d.is_finite() && d <= reach
        })
}

/// Not upstream (WR-306): the vertex definition that absorbs a self-loop and the certain
/// hull points (each with the error bound of its coordinates) of its curves.
type AbsorbedCurve = (VertexDefId, Vec<(Point3, f64)>);

/// Not upstream (#16640): whether a definition's two curve ends, `gap` apart, both mapped to
/// one vertex of each B-rep (tolerances `vertex_tols`), are a stretch no vertex bounds rather than the
/// ends of a closed edge. The validity contract (`validity-and-tolerances.md`, Edge 16 and
/// 17) lets an edge end up to `edge_tol + vertex_tol` from its vertex, so a closed edge's
/// ends may lie twice that far apart; only a gap beyond it is a stretch.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for a non-finite or negative tolerance, or a NaN gap.
fn ends_are_a_stretch(gap: f64, edge_tol: f64, vertex_tols: [f64; 2]) -> Result<bool> {
    let usable = |t: f64| t.is_finite() && t >= 0.0;
    if !gap.is_finite() || !usable(edge_tol) || !vertex_tols.into_iter().all(usable) {
        return Err(SolidError::invalid_input(
            OP_IMPRINT_ED,
            "a definition's end gap and tolerances must be finite and not negative",
        ));
    }
    let vertex_tol = vertex_tols[0].max(vertex_tols[1]);
    Ok(gap > 2.0 * (edge_tol + vertex_tol))
}

/// Whether a face of `e1` and a face of `e2` are flush: planar, facing the same way, and no
/// farther apart than `reach`.
///
/// # Errors
///
/// Those of the `topology` queries.
fn flush_faces<O: Copy>(
    k: &Kernel,
    topology: &impl ProtoTopology<O>,
    e1: O,
    e2: O,
    reach: f64,
) -> Result<bool> {
    for f1 in topology.edge_faces(e1)? {
        let Some((p1, n1)) = topology.face_outward_plane(k, f1)? else {
            continue;
        };
        for f2 in topology.edge_faces(e2)? {
            let Some((p2, n2)) = topology.face_outward_plane(k, f2)? else {
                continue;
            };
            if n1.dot(n2) > 0.0
                && n1.cross(n2).length() <= EFF_ZERO
                && (p2 - p1).dot(n1).abs() <= reach
            {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

#[cfg(test)]
#[path = "p2_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
