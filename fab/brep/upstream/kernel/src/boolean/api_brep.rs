//! High-level boolean entry points (`SM_API`): two-B-rep booleans (union, difference,
//! intersection, merge, with or without merge options, non-manifold, with the
//! intersection edges, piecewise), planar 2D booleans, N-ary booleans over a list of
//! B-reps, booleans between lists of B-reps or surfaces, and CSG trees in postfix
//! notation.
//!
//! Upstream: `source/SM_API/src/SmApiBrep.cpp`, `source/SM_API/inc/SmApiBrep.h`.
//!
//! | Rust                                          | Upstream                                     |
//! |-----------------------------------------------|----------------------------------------------|
//! | `merge_breps_inputs_are_valid` (private)      | `SmApiMergeBrepsInputsAreValid` (static)     |
//! | `merge_breps_kernel_operation` (private)      | `SmApiMergeBrepsKernelOperation` (static)    |
//! | `validate_boolean_operands` (private)         | `SmApiValidateBooleanOperands` (static)      |
//! | `merge_boolean` (private)                     | the shared body of the two-B-rep entry points |
//! | [`boolean`], [`BooleanOutcome`]               | `SmApiBoolean`                               |
//! | [`boolean_union`]                             | `SmApiBooleanUnion`                          |
//! | [`boolean_difference`]                        | `SmApiBooleanDifference`                     |
//! | [`boolean_intersection`]                      | `SmApiBooleanIntersection`                   |
//! | [`boolean_merge`]                             | `SmApiBooleanMerge`                          |
//! | [`merge_breps`]                               | `SmApiMergeBreps`                            |
//! | [`boolean_with_options`]                      | `SmApiBooleanWithOptions`                    |
//! | [`boolean_with_curves`], [`BooleanWithCurves`] | `SmApiBooleanWithCurves`                    |
//! | [`boolean_2d`], [`Boolean2dOutcome`]          | `SmApiBoolean2d`                             |
//! | [`non_manifold_boolean`]                      | `SmApiNonManifoldBoolean`                    |
//! | [`piecewise_merge`], [`PiecewiseMergeOutcome`] | `SmApiPiecewiseMerge`                       |
//! | [`boolean_lists`], [`BooleanListsResult`]     | `SmApiBooleanLists`                          |
//! | [`boolean_trees`]                             | `SmApiBooleanTrees`                          |
//! | [`tessellate_boundaries`]                     | `SmApiTessellateBoundaries`                  |
//!
//! Deviations:
//! - **Ownership.** Upstream passes `SmBrep*` operands that the kernel modifies in
//!   place (the first becomes `rpResult`) or deletes (the second). The port takes the
//!   operands by value and returns the result; a second operand upstream keeps
//!   (`SM_BO_PARTIAL_MERGE`, `SM_BO_IMPRINT_CLASSIFY`, `bKeepOtherBrep`) is handed
//!   back in [`BooleanOutcome::other`]. A `NULL` operand, the same B-rep passed twice
//!   (`SmApiValidateBooleanOperands`) and a `NULL` or duplicate list entry
//!   (`SmApiMergeBrepsInputsAreValid`) cannot be expressed with owned values, so those
//!   checks reduce to the remaining ones. Operands rejected by a two-B-rep entry point
//!   are dropped (upstream leaves them with the caller); [`merge_breps`] takes the list
//!   `&mut` and leaves it untouched on rejection, as upstream. [`boolean_2d`] hands both
//!   operands back when upstream leaves them unassigned (an operand without faces);
//!   [`piecewise_merge`] always hands the second operand back (upstream imprints but
//!   does not delete it).
//! - **Intersection edges.** [`boolean_with_curves`] returns `SmMerge::m_vEdges` (the
//!   common edges `ManifoldBoolean` collected on the first B-rep, which
//!   `NonManifoldBoolean` also runs) as ids into the result, in that order. Upstream
//!   copies the non-null pointers without checking that the edges survived the rest of
//!   the merge; an id may likewise name an edge the result no longer has.
//! - **Out-params.** `rpResult`, `rResultBreps` / `rResultSurfaces` are return values;
//!   on failure there is none (upstream clears `rpResult`).
//! - **Context.** `SmApiGetOrCreateContext()` is the caller's [`Kernel`], taken by
//!   every entry point (the merge engine reads its tolerances).
//! - **Statuses.** `SM_ERR_INVALID_INPUT` is [`SolidError::InvalidInput`]; `SM_ERR`
//!   is a [`SolidError::Failed`] whose comparison status is [`crate::error::SM_ERR`].
//! - **2D booleans.** [`boolean_2d`] runs `SmPrimitiveCreation::Boolean2D` (static
//!   upstream) on a [`PrimitiveCreation`] without primitive B-rep, as `merge::p3` does
//!   for planar list operands, with the operands' marks and an arena-only notification
//!   store ([`CopyNotifyState`]).
//! - **Piecewise merge.** [`piecewise_merge`] builds `SmMerge(*pContext, pBrep1,
//!   pBrep2)` as a merge session of a [`PrimitiveModel`] over both operands and runs its
//!   `PiecewiseMerge(NULL, FALSE, bCreateNewBrepsForFaces, rpResult)`.
//! - **Dependencies.** List folding and tree evaluation call `merge::p3`; its
//!   construction and topology calls retain narrowly scoped dependency errors. The
//!   two-B-rep entry points build the merge (`boolean.merge_p2`, through
//!   `merge::p3`'s `DependencyMerge`, which keeps it as the `boolean.merge_p4` engine),
//!   then call `SmBrep::IsManifoldSolid` (`topology.brep_p2`) and `ManifoldBoolean`
//!   (`boolean.merge_p4`) or `NonManifoldBoolean` (`boolean.merge_p3`).
//! - **List context.** `boolean_lists` takes a mutable kernel for the connected
//!   component traversal's mark locks.
//! - **Nullable tree output.** Tree operands are `Option<Brep>` slots, preserving
//!   consumed entries on failure and defined null outputs of repeated leaves.
//! - **Attributes.** Upstream's attributes live on the operands' objects, which the merge
//!   edits in place. Here each [`Brep`] owns its attributes ([`Brep::add_attribute`]):
//!   the two-B-rep entry points move both operands' attributes into the merge's store
//!   under the merge's names of their objects, the merge's notifications propagate them
//!   with SMLib's handlers, and the attributes left on the result's (and a kept other
//!   B-rep's) objects go back to those B-reps; those of objects the merge deleted are
//!   cleared as upstream's destructors do. A reference attribute on objects of both
//!   returned B-reps becomes one attribute per B-rep. [`merge_breps`] and
//!   [`boolean_trees`] do the same for every merge they run. [`boolean_lists`] carries
//!   each list B-rep's attributes into its operand copies (`SM_NO_COPY`), through the
//!   merge and to every component B-rep it returns; a reference attribute shared by
//!   several output B-reps (or with the inputs, which keep theirs) becomes one per
//!   B-rep. `SM_BO_EXTRACT_SEPARATE`'s component B-reps are not returned by any entry
//!   point here (it is rejected), so their attributes stay in the merge's store.
//! - The debug drawing (`SM_DEBUG_CODE`) and `SM_ASSERT_VALID` checks are not ported.
//! - **`SmApiTessellateBoundaries`.** The B-rep is a reference (no `NULL` check); its
//!   out-arrays are the returned [`BoundaryTessellation`], whose `complete` flag is
//!   upstream's `SM_ERR` with partial output. An invalid angle tolerance is
//!   [`SolidError::InvalidInput`] (upstream clears the arrays).
//! - **Cached topology.** Every returned B-rep has the port's own cached fields
//!   ([`crate::topology::Edge::vertices`], `Face::shell`, ..., which topology edits
//!   inside the merge do not maintain) rewritten from its use links by
//!   [`Brep::refresh_cached_topology`]; nothing else changes.

use crate::boolean::merge::MergeOptions;
use crate::error::boolean::BooleanStage;
use crate::error::{Result, SolidError};
use crate::geom::a_object::BooleanOperation;
use crate::kernel::Kernel;
use crate::primitive::primitive_creation::model::PrimitiveModel;
use crate::primitive::primitive_creation::p1::PrimitiveCreation;
use crate::surface::surface::Surface;
use crate::topology::brep::p1::{self as brep_p1, BoundaryTessellation};
use crate::topology::brep::p2::CopyNotifyState;
use crate::topology::{Brep, EdgeId};

/// The planar 2D boolean operations of [`boolean_2d`] (`Sm2DBooleanOperationType`).
pub use crate::primitive::primitive_creation::p1::Boolean2d;

const OP_BOOLEAN: &str = "boolean::api_brep::boolean";
const OP_MERGE_BREPS: &str = "boolean::api_brep::merge_breps";
const OP_PIECEWISE: &str = "boolean::api_brep::piecewise_merge";

/// The outcome of a two-B-rep boolean ([`boolean`], [`boolean_with_options`]).
#[derive(Debug)]
pub struct BooleanOutcome {
    /// `rpResult`: the first operand, modified in place by the merge.
    pub result: Brep,
    /// The second operand when the operation keeps it (`SM_BO_PARTIAL_MERGE`,
    /// `SM_BO_IMPRINT_CLASSIFY`, or [`MergeOptions::keep_other_brep`]); `None` when
    /// upstream deletes it.
    pub other: Option<Brep>,
}

/// The outcome of [`boolean_with_curves`].
#[derive(Debug)]
pub struct BooleanWithCurves {
    /// The result and the second operand when kept, as [`boolean`]'s.
    pub outcome: BooleanOutcome,
    /// `rIntersectionEdges`: the merge's common edges on the first B-rep
    /// (`SmMerge::m_vEdges`), ids into [`BooleanOutcome::result`].
    pub intersection_edges: Vec<EdgeId>,
}

/// The outcome of a successful [`boolean_2d`].
#[derive(Debug)]
pub enum Boolean2dOutcome {
    /// `rpResult`: the first operand, modified; the second was consumed.
    Result(Brep),
    /// An operand has no faces: upstream succeeds without assigning `rpResult` or
    /// deleting the second operand, so both come back unchanged.
    Unassigned {
        /// The first operand.
        brep1: Brep,
        /// The second operand (boxed: keeps the variants of similar size).
        brep2: Box<Brep>,
    },
}

/// The outcome of [`piecewise_merge`].
#[derive(Debug)]
pub struct PiecewiseMergeOutcome {
    /// `rpResult`: the first operand, modified.
    pub result: Brep,
    /// The second operand, imprinted but not deleted.
    pub other: Brep,
}

/// The outputs of [`boolean_lists`].
pub use crate::boolean::merge::p3::BooleanListsResult;

/// Validates a public N-ary boolean input list without consuming it
/// (`SmApiMergeBrepsInputsAreValid`): at least two B-reps. Upstream also rejects a
/// `NULL` or repeated entry, which owned values cannot be.
fn merge_breps_inputs_are_valid(breps: &[Brep]) -> bool {
    breps.len() >= 2
}

/// Maps the public boolean operation to `SmMerge::merge_breps`' legacy zero-based
/// operation selector (`SmApiMergeBrepsKernelOperation`): union 0, intersection 1,
/// difference 2, merge 3; `None` for every other operation.
fn merge_breps_kernel_operation(operation: BooleanOperation) -> Option<u32> {
    match operation {
        BooleanOperation::Union => Some(0),
        BooleanOperation::Intersection => Some(1),
        BooleanOperation::Difference => Some(2),
        BooleanOperation::Merge => Some(3),
        _ => None,
    }
}

/// Validates the operands of a two-B-rep boolean before the kernel modifies or
/// deletes either of them (`SmApiValidateBooleanOperands`). `SM_BO_EXTRACT_SEPARATE`
/// has no single result (upstream's kernel deletes both inputs and leaves the pieces
/// in `SmMerge` members that nothing frees). Upstream also rejects a `NULL` operand
/// and the same B-rep twice, which owned values cannot be.
fn validate_boolean_operands(operation: BooleanOperation) -> Result<()> {
    if operation == BooleanOperation::ExtractSeparate {
        return Err(SolidError::invalid_input(
            OP_BOOLEAN,
            "SM_BO_EXTRACT_SEPARATE has no single result",
        ));
    }
    Ok(())
}

/// Which `SmMerge` method a two-B-rep entry point runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MergeMethod {
    /// `ManifoldBoolean` when both operands are manifold solids
    /// (`SmBrep::IsManifoldSolid`), else `NonManifoldBoolean`.
    ByOperands,
    /// `NonManifoldBoolean` (`SmApiNonManifoldBoolean`).
    NonManifold,
}

/// One edge of a boolean operand, as [`glue_self_touching_edges`] compares them: its
/// vertices (the lower index first), its shell, its faces, whether a face lies on both sides
/// of it, and its curve's kind (the shell, faces, crack flag and kind only for an edge that
/// shares its vertices with another).
struct TouchingEdge {
    edge: EdgeId,
    start: crate::topology::VertexId,
    ends: (u32, u32),
    shell: Option<crate::topology::ShellId>,
    faces: Vec<crate::topology::FaceId>,
    /// A face on both sides of the edge (more than two of its edge uses on one face: the
    /// kernel's crack edge, which its check refuses glued to another edge).
    crack: bool,
    kind: Option<core::mem::Discriminant<crate::curve::curve::p2::CurveKind>>,
}

impl TouchingEdge {
    /// Whether `other` may be a second copy of this edge, before its geometry is compared:
    /// the same vertices and curve kind, both on faces (not wires), and neither a crack edge
    /// (a face on both sides of it). The faces against those already glued are checked by
    /// [`copy_pairs`]. The shells may differ: the record round trip leaves a solid touching
    /// itself in two shells joined along the line, and the kernel shares one edge between
    /// shells that touch.
    fn may_copy(&self, other: &Self) -> bool {
        self.shell.is_some()
            && other.shell.is_some()
            && !self.crack
            && !other.crack
            && self.ends == other.ends
            && self.kind.is_some()
            && self.kind == other.kind
    }
}

/// The edges to glue, `(surviving, to_delete, orientation)`: in each bucket of edges that
/// share their vertices (indices into `touches`), each edge not yet glued away keeps every
/// later edge that [`TouchingEdge::may_copy`] it, shares no face with it **or with any copy
/// already glued into it**, and whose curve `coincide` proves within the tolerance. So no
/// face ever ends up on both sides of the glued edge (the crack-glued form the kernel's check
/// refuses), however many copies a bucket holds.
///
/// # Errors
///
/// Those of `coincide`.
fn copy_pairs(
    touches: &[TouchingEdge],
    crowded: &[Vec<usize>],
    mut coincide: impl FnMut(EdgeId, EdgeId) -> Result<bool>,
) -> Result<
    Vec<(
        EdgeId,
        EdgeId,
        crate::nurbs::b_spline_surface_n_lib::p2::OrientType,
    )>,
> {
    use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
    use std::collections::BTreeSet;

    let mut pairs = Vec::new();
    let mut taken: BTreeSet<EdgeId> = BTreeSet::new();
    for bucket in crowded {
        for (n, &i) in bucket.iter().enumerate() {
            let Some(first) = touches.get(i) else {
                continue;
            };
            if taken.contains(&first.edge) {
                continue;
            }
            // the faces of the glued edge so far: this edge's and every accepted copy's
            let mut faces: BTreeSet<crate::topology::FaceId> =
                first.faces.iter().copied().collect();
            for &j in bucket.iter().skip(n + 1) {
                let Some(other) = touches.get(j) else {
                    continue;
                };
                if taken.contains(&other.edge)
                    || !first.may_copy(other)
                    || other.faces.iter().any(|f| faces.contains(f))
                    || !coincide(first.edge, other.edge)?
                {
                    continue;
                }
                let orientation = if first.start == other.start {
                    OrientType::Same
                } else {
                    OrientType::Opposite
                };
                pairs.push((first.edge, other.edge, orientation));
                taken.insert(other.edge);
                faces.extend(other.faces.iter().copied());
            }
        }
    }
    Ok(pairs)
}

/// Not upstream: a bound `d` such that every point of curve `a` over `ia` is within `d` of a
/// point of curve `b` over `ib` and every point of `b` over `ib` within `d` of a point of `a`
/// over `ia` (their Hausdorff distance), every rounding of computing it included; `None` when
/// no bound is certain for the pair, which then is not glued.
///
/// - Two lines: each edge is the segment between its curve's points at its interval's ends
///   ([`Line::segment_over`](crate::curve::line::Line::segment_over), each end with the error
///   bound of its coordinates). With the ends paired either way round, the distance between
///   `(1 - s) a0 + s a1` and `(1 - s) b0 + s b1` is at most `(1 - s)|a0 - b0| + s|a1 - b1|`
///   (the triangle inequality), so at most the larger end distance at every `s`: both
///   segments lie within it of each other. The pairing with the smaller bound is taken; each
///   end's coordinate error `e` moves it by at most `sqrt(3) e < 2 e`.
/// - Two B-splines (no other kind: their evaluation is their NURB's), each interval inside its
///   NURB's domain: [`certified_hausdorff`](crate::nurbs::crv_deviation::certified_hausdorff)
///   of the NURBs over the two intervals, which need not be equal (two edges computed apart
///   end at parameters that differ in the last bits, #11652). Rational and 2D NURBs, and
///   intervals that share no more than a point, have no bound.
/// - An ellipse and a B-spline or another ellipse (#21801): their NURBs (the ellipse's rational
///   quadratic one) over the two intervals, bounded through the circle of the (first)
///   ellipse's center, axes and X radius
///   ([`hausdorff_about_circle`](crate::nurbs::circle_deviation::hausdorff_about_circle)),
///   whatever their parameterisations: a circular arc and a curve computed along it (an
///   intersection's section curve) are parameterised apart. A pair not running along that
///   circle, or turning half of it or more, has no bound.
/// - Every other pair: no bound.
pub(crate) fn coincidence_bound(
    a: &crate::curve::curve::p2::Curve,
    ia: &crate::geom::extent1d::Extent1d,
    b: &crate::curve::curve::p2::Curve,
    ib: &crate::geom::extent1d::Extent1d,
) -> Option<f64> {
    use crate::curve::curve::p2::CurveKind;
    use crate::nurbs::crv_deviation::{certified_hausdorff, norm_up};
    use crate::nurbs::math::gamma;

    match (a.kind(), b.kind()) {
        (CurveKind::Line(la), CurveKind::Line(lb)) => {
            let [(a0, ea0), (a1, ea1)] = la.segment_over(ia)?;
            let [(b0, eb0), (b1, eb1)] = lb.segment_over(ib)?;
            let dist =
                |p: crate::Point3, q: crate::Point3| norm_up(p.x - q.x, p.y - q.y, p.z - q.z);
            let along = dist(a0, b0)?.max(dist(a1, b1)?);
            let across = dist(a0, b1)?.max(dist(a1, b0)?);
            let err = 2.0 * (ea0.max(ea1) + eb0.max(eb1));
            let bound = (along.min(across) + err) * (1.0 + gamma(2));
            bound.is_finite().then_some(bound)
        }
        (CurveKind::BSpline(ca), CurveKind::BSpline(cb)) => {
            let (na, nb) = (ca.nurb_ref().ok()?, cb.nurb_ref().ok()?);
            certified_hausdorff(na, [ia.min(), ia.max()], nb, [ib.min(), ib.max()]).ok()
        }
        (CurveKind::Ellipse(e), CurveKind::BSpline(cb)) => about_circle(e, e.base(), ia, cb, ib),
        (CurveKind::BSpline(ca), CurveKind::Ellipse(e)) => about_circle(e, ca, ia, e.base(), ib),
        (CurveKind::Ellipse(e), CurveKind::Ellipse(f)) => {
            about_circle(e, e.base(), ia, f.base(), ib)
        }
        _ => None,
    }
}

/// [`coincidence_bound`] of the NURBs `a` over `ia` and `b` over `ib` through the circle of
/// `e`'s center, axes and X radius; `None` without one.
fn about_circle(
    e: &crate::curve::ellipse::Ellipse,
    a: &crate::nurbs::b_spline_curve::BSplineCurve,
    ia: &crate::geom::extent1d::Extent1d,
    b: &crate::nurbs::b_spline_curve::BSplineCurve,
    ib: &crate::geom::extent1d::Extent1d,
) -> Option<f64> {
    use crate::nurbs::circle_deviation::{hausdorff_about_circle, RefCircle};
    let position = e.position();
    let circle = RefCircle {
        center: position.origin(),
        x_axis: position.x_axis(),
        y_axis: position.y_axis(),
        radius: e.radius_x,
    };
    let (na, nb) = (a.nurb_ref().ok()?, b.nurb_ref().ok()?);
    hausdorff_about_circle(na, [ia.min(), ia.max()], nb, [ib.min(), ib.max()], &circle)
        .ok()
        .flatten()
}

/// Not upstream (WR-754): the coincident edges along which a solid touches itself, glued back
/// into one edge each.
///
/// A solid touching itself along a line (a hole's bottom meeting two pocket walls along a
/// segment of their corner edge) is one edge of four faces in the form the merge handles. The
/// record format writes such an edge as one edge per face pair (`split_touching`), and the
/// merge of an operand in that form gives a body that is not a closed solid, or
/// fails in `topology_intersector::p1::relate` (1001). So each group of edges with the same
/// two vertices and curve kind, whose faces are all distinct and whose curves are proved
/// within the B-rep tolerance of each other over their whole intervals
/// ([`coincidence_bound`]: a bound over the whole edge, never samples; a pair with no bound,
/// or a NaN, is not glued), is glued into its first edge (`GlueEdgesGeneral`, no gap, with
/// region nesting), whether the copies lie in one shell or in two shells that touch along the
/// line (the round trip leaves a self-touching solid in two). Edges whose faces repeat (a
/// face on both sides of the line: the kernel's crack edges, which its check refuses glued)
/// are left alone, and a copy sharing a face with the edge or with a copy already glued into
/// it is not glued ([`copy_pairs`]). Returns the number of edges glued away.
///
/// The edges are bucketed by their vertex pair; only a bucket of two or more edges has its
/// pairs compared, so a body without self-touch costs one pass over its edges.
///
/// # Errors
///
/// Those of the topology walk and the coincidence checks; those of `GlueEdgesGeneral` that
/// stand for no upstream status ([`crate::error::native_failure`]: a port invariant, a stale
/// id, an unported call, cancellation).
///
/// **A gluing that fails leaves the operand as given.** The glue is all or nothing
/// ([`glue_all_or_none`]): the operand and `k.upstream_ub_passed` are saved before
/// the first pair, and any other failure of `GlueEdgesGeneral` restores them exactly, so the
/// merge then runs as main does (0 is returned). `GlueEdgesGeneral` can fail on a valid operand, both before its
/// first change to the topology (`b.remove_from_edge_list(del)`) and after it:
/// - before: the notifications (`PreEdit`, `MergeInBrep`, each face's `PreEdit`), the
///   intervals and `curve_max_distance_between` of the same-geometry test (orientation
///   `Same`, equal intervals), the vertex reads and the shared-vertex precondition;
/// - after, for each moved use pair: the radial-sector search and its `InvalidInput` errors
///   (an edge or mate without edge use, shell, radial or region), `set_uv_trim_curve`,
///   `edge_remove` of the pair, the sector's mate and loop tests, `set_orientation`,
///   `add_oriented_eu_pair`, a surviving wire's `edge_remove` and vertex-use unlinking, the
///   surviving edge's `set_tolerance` and `destroy` of the deleted edge; then `merge_shells`,
///   `test_closure_split_region_attempt` (whose status is ignored, as upstream), `is_spine`
///   and `test_closure_split_region_edge`.
///
/// A failure at an "after" site would leave the operand half glued, so a check up front
/// cannot replace the snapshot. A snapshot the B-rep cannot take (a cleared surface owner,
/// or nesting past the copy bound) means no gluing at all.
pub(crate) fn glue_self_touching_edges(k: &mut Kernel, b: &mut Brep) -> Result<usize> {
    use std::collections::BTreeMap;

    use crate::topology::brep::p7::glue_edges_general;
    use crate::topology::edge;
    use crate::topology::edgeuse::p1 as eu1;

    let tol = b.tolerance();
    // Every edge with a curve and two vertices, by vertex pair.
    let mut touches: Vec<TouchingEdge> = Vec::new();
    let mut buckets: BTreeMap<(u32, u32), Vec<usize>> = BTreeMap::new();
    for &e in b.edge_list() {
        let data = b.edge(e)?;
        if data.curve.is_none() {
            continue;
        }
        let Some(start) = edge::start_vertex(b, e)? else {
            continue;
        };
        let Some(end) = edge::other_vertex(b, e, Some(start))? else {
            continue;
        };
        if start == end {
            continue;
        }
        let (a, z) = (start.index(), end.index());
        let ends = (a.min(z), a.max(z));
        buckets.entry(ends).or_default().push(touches.len());
        touches.push(TouchingEdge {
            edge: e,
            start,
            ends,
            shell: None,
            faces: Vec::new(),
            crack: false,
            kind: None,
        });
    }
    let crowded: Vec<Vec<usize>> = buckets.into_values().filter(|v| v.len() > 1).collect();
    // The shells, faces and curve kinds of the edges that share their vertices.
    for &i in crowded.iter().flatten() {
        let Some(touch) = touches.get_mut(i) else {
            continue;
        };
        let data = b.edge(touch.edge)?;
        let Some(curve) = data.curve.as_ref() else {
            continue;
        };
        touch.kind = Some(core::mem::discriminant(curve.kind()));
        for &eu in &data.edgeuses {
            let Some(fu) = eu1::faceuse(b, eu)? else {
                continue;
            };
            if let Some(f) = b.faceuse(fu)?.face {
                touch.faces.push(f);
            }
            if touch.shell.is_none() {
                touch.shell = eu1::faceuse_shell(b, fu)?;
            }
        }
        // each face of a manifold edge holds two of its uses (an edge use and its mate)
        let uses = touch.faces.len();
        touch.faces.sort_unstable();
        touch.faces.dedup();
        touch.crack = uses > 2 * touch.faces.len();
    }
    // Whether the two edges' curves are proved within `tol` of each other.
    let coincide = |b: &Brep, x: EdgeId, y: EdgeId| -> Result<bool> {
        let (dx, dy) = (b.edge(x)?, b.edge(y)?);
        let (Some(cx), Some(cy)) = (dx.curve.as_ref(), dy.curve.as_ref()) else {
            return Ok(false);
        };
        // written so that a NaN bound or tolerance refuses
        Ok(coincidence_bound(cx, &dx.interval, cy, &dy.interval).is_some_and(|d| d <= tol))
    };
    let pairs = copy_pairs(&touches, &crowded, |x, y| coincide(b, x, y))?;
    glue_all_or_none(
        k,
        b,
        &pairs,
        |k, b, &(surviving, to_delete, orientation), env| {
            glue_edges_general(
                k,
                b,
                Some(surviving),
                orientation,
                0.0,
                true,
                Some(to_delete),
                None,
                env,
            )
        },
    )
}

/// One pair to glue: `(surviving, to_delete, orientation)`.
type GluePair = (
    EdgeId,
    EdgeId,
    crate::nurbs::b_spline_surface_n_lib::p2::OrientType,
);

/// Runs `glue` on every pair, all or nothing ([`glue_self_touching_edges`]'s errors): the
/// operand and `k.upstream_ub_passed` are saved first, and when a pair fails they
/// are put back exactly, so the merge then runs as on main. An ordinary failure
/// ([`crate::error::native_failure`]) returns 0; a port defect or a cancellation is returned.
/// No snapshot ([`Brep::snapshot`]) means nothing is glued. Returns the number of pairs
/// glued.
///
/// # Errors
///
/// The failures of `glue` that stand for no upstream status; those of restoring the
/// operand's attributes after a gluing that succeeded.
fn glue_all_or_none(
    k: &mut Kernel,
    b: &mut Brep,
    pairs: &[GluePair],
    mut glue: impl FnMut(
        &mut Kernel,
        &mut Brep,
        &GluePair,
        &mut crate::topology::edge::NotifyEnv<'_>,
    ) -> Result<()>,
) -> Result<usize> {
    use crate::topology::brep::p2::ArenaNotifyState;

    if pairs.is_empty() {
        return Ok(0);
    }
    let Ok(saved) = b.snapshot() else {
        return Ok(0);
    };
    let ub = k.upstream_ub_passed.clone();
    let mut state = ArenaNotifyState::with_attributes_of(b);
    let mut failure = None;
    for pair in pairs {
        if let Err(e) = glue(k, b, pair, &mut state.env(None)) {
            failure = Some(e);
            break;
        }
    }
    if let Some(e) = failure {
        // the snapshot holds the attributes too: the store moved out is dropped
        drop(state);
        b.restore(saved);
        k.upstream_ub_passed = ub;
        // a port defect or a cancellation goes on; an ordinary failure merges as given
        crate::error::native_failure::<()>(Err(e))?;
        return Ok(0);
    }
    state.restore_attributes(b)?;
    b.refresh_cached_topology();
    Ok(pairs.len())
}

/// The body shared by the two-B-rep entry points after validation: build the merge
/// (`SmMerge sMerge(*pContext, pBrep1, pBrep2)`, or with `0, 0, &sOptions` when
/// `options` is given), then run `ManifoldBoolean` when both operands are manifold
/// solids (`SmBrep::IsManifoldSolid`) and `NonManifoldBoolean` otherwise.
fn merge_boolean(
    k: &mut Kernel,
    brep1: Brep,
    brep2: Brep,
    operation: BooleanOperation,
    options: Option<MergeOptions>,
) -> Result<BooleanOutcome> {
    merge_boolean_by(k, brep1, brep2, operation, options, MergeMethod::ByOperands)
        .map(|(outcome, _)| outcome)
}

/// [`merge_boolean`] running `method`, with the merge's common edges on the first
/// B-rep (`SmMerge::m_vEdges`) as it left them.
fn merge_boolean_by(
    k: &mut Kernel,
    brep1: Brep,
    brep2: Brep,
    operation: BooleanOperation,
    options: Option<MergeOptions>,
    method: MergeMethod,
) -> Result<(BooleanOutcome, Vec<EdgeId>)> {
    merge_boolean_with_driver(
        k,
        brep1,
        brep2,
        operation,
        options,
        method,
        crate::boolean::merge::p3::DependencyMerge::carrying_attributes(),
    )
}

fn merge_boolean_with_driver(
    k: &mut Kernel,
    mut brep1: Brep,
    mut brep2: Brep,
    operation: BooleanOperation,
    options: Option<MergeOptions>,
    method: MergeMethod,
    mut driver: crate::boolean::merge::p3::DependencyMerge,
) -> Result<(BooleanOutcome, Vec<EdgeId>)> {
    // SmMerge sMerge(*pContext, pBrep1, pBrep2) (or 0, 0, &sOptions): tolerance and
    // angle 0, both computed by the constructor.
    use crate::boolean::merge::p3::BooleanDriver;
    // (not upstream) counted, for tests of how many booleans an operation runs
    k.work_counters.add_boolean();
    // (not upstream: WR-754) the operands' self-touch edge copies glued first
    glue_self_touching_edges(k, &mut brep1)?;
    glue_self_touching_edges(k, &mut brep2)?;
    let mut primary = Some(brep1);
    let mut other = Some(brep2);
    driver.construct(k, &mut primary, &mut other, 0.0, 0.0, options.as_ref())?;
    let manifold_solids = match (&primary, &other) {
        (Some(_), Some(_)) if method == MergeMethod::NonManifold => false,
        (Some(a), Some(b)) => is_manifold_solid(a)? && is_manifold_solid(b)?,
        _ => return Err(SolidError::invalid_input(OP_BOOLEAN, "null operand")),
    };
    // m_bManifoldBoolean and m_vTI's lamina-edge control of the constructed merge
    let mut manifold = true;
    let mut lamina_edges = 0;
    let result = if manifold_solids {
        driver.manifold_boolean(
            k,
            &mut primary,
            &mut other,
            &mut manifold,
            &mut lamina_edges,
            operation,
            None,
        )?
    } else {
        crate::boolean::merge::p3::non_manifold_boolean(
            k,
            &mut driver,
            &mut primary,
            &mut other,
            &mut manifold,
            &mut lamina_edges,
            operation,
        )?
    };
    let mut result = result.ok_or_else(|| {
        SolidError::boolean_null_defect(
            OP_BOOLEAN,
            BooleanStage::Merge,
            "the Boolean returned no result B-rep, though it leaves the result unset only \
             for an extraction, which the operand checks refused before it ran",
        )
    })?;
    // (not upstream: the port's cached topology fields, true again for the caller)
    result.refresh_cached_topology();
    if let Some(o) = other.as_mut() {
        o.refresh_cached_topology();
    }
    let edges = driver
        .engine()
        .map(|engine| engine.state.edges.clone())
        .unwrap_or_default();
    Ok((BooleanOutcome { result, other }, edges))
}

fn is_manifold_solid(brep: &Brep) -> Result<bool> {
    crate::topology::brep::p2::is_manifold_solid(brep)
}

/// Booleans two B-reps (`SmApiBoolean`): `brep1` is modified into the result; `brep2`
/// is consumed (returned in [`BooleanOutcome::other`] for the operations upstream keeps
/// it for).
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for `SM_BO_EXTRACT_SEPARATE`; otherwise the merge's
/// error ([`SolidError::Unported`] until `SmMerge` is ported).
pub fn boolean(
    k: &mut Kernel,
    brep1: Brep,
    brep2: Brep,
    operation: BooleanOperation,
) -> Result<BooleanOutcome> {
    validate_boolean_operands(operation)?;
    merge_boolean(k, brep1, brep2, operation, None)
}

/// Unites two B-reps (`SmApiBooleanUnion`); `brep2` is consumed.
///
/// # Errors
///
/// The merge's error ([`SolidError::Unported`] until `SmMerge` is ported).
pub fn boolean_union(k: &mut Kernel, brep1: Brep, brep2: Brep) -> Result<Brep> {
    validate_boolean_operands(BooleanOperation::Union)?;
    merge_boolean(k, brep1, brep2, BooleanOperation::Union, None).map(|o| o.result)
}

/// Unions two B-reps while constraining unmated faces of `brep2` to regions bordered by
/// every mated edge on the union's kept void side (recovery for grazing radial-sector
/// misclassifications in `make_faceuse`).
///
/// # Errors
///
/// The merge's error.
pub fn boolean_union_constrained(k: &mut Kernel, brep1: Brep, brep2: Brep) -> Result<Brep> {
    validate_boolean_operands(BooleanOperation::Union)?;
    merge_boolean_with_driver(
        k,
        brep1,
        brep2,
        BooleanOperation::Union,
        None,
        MergeMethod::ByOperands,
        crate::boolean::merge::p3::DependencyMerge::carrying_attributes()
            .with_constrain_mated_regions(true),
    )
    .map(|(o, _)| o.result)
}

/// Combines non-empty mutually disjoint closed manifold solids sharing the same B-rep tolerance
/// into one B-rep in linear time via `SmBrep::MergeBrep`, preserving every operand's attributes
/// and running [`crate::boolean::apart`]'s merge tail and post-boolean tolerance update once on
/// the combined result.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for an empty list; otherwise those of tolerance matching,
/// [`crate::topology::brep::p3::merge_brep`], or the union tail.
pub fn combine_disjoint_breps(k: &mut Kernel, breps: Vec<Brep>) -> Result<Brep> {
    use crate::topology::brep::p2::{
        brep_ref, copy_source_ref, seed_brep_attributes, ArenaNotifyState,
    };
    use crate::topology::brep::p3::{merge_brep, reseed_records, KeyScheme};
    use crate::topology::loopuse::{entity_of_notify_key, notify_ref};
    use crate::topology::topology::NotifyRecords;

    let mut it = breps.into_iter();
    let Some(mut target) = it.next() else {
        return Err(SolidError::invalid_input(
            "boolean::api_brep::combine_disjoint_breps",
            "combine_disjoint_breps requires at least one B-rep",
        ));
    };
    if it.as_slice().is_empty() {
        return Ok(target);
    }
    let mut state = ArenaNotifyState {
        records: NotifyRecords::new(),
        attributes: target.take_attributes(),
    };
    for mut source in it {
        k.check_cancelled("boolean::api_brep::combine_disjoint_breps")?;
        crate::boolean::operand_tolerances::matched_tolerances(k, &mut target, &mut source)?;
        if !state.records.is_empty() {
            let scheme = KeyScheme {
                key_of: &notify_ref,
                entity_of: &entity_of_notify_key,
                brep_key: brep_ref(&target).key,
                serial: k.context.issued_brep_serial(target.notify_identity()),
            };
            reseed_records(&mut state.records, &mut target, &scheme);
        }
        let src_store = source.take_attributes();
        let src_keys: Vec<crate::geom::attribute::ObjectKey> = src_store
            .attributed_objects()
            .into_iter()
            .filter_map(entity_of_notify_key)
            .map(|e| copy_source_ref(e).key)
            .collect();
        if let Err(err) = seed_brep_attributes(&mut state.attributes, src_store, &copy_source_ref) {
            let _ = state.restore_attributes(&mut target);
            return Err(err);
        }
        let merged = merge_brep(
            k,
            &mut state.env(None),
            &mut target,
            &source,
            &copy_source_ref,
            None,
            None,
            false,
        );
        for key in src_keys {
            let handles = state.attributes.attributes(key);
            for h in handles {
                let _ = state.attributes.remove_attribute(key, h, false);
            }
        }
        if let Err(err) = merged {
            let _ = state.restore_attributes(&mut target);
            return Err(err);
        }
        k.work_counters.add_apart_union();
    }
    state.restore_attributes(&mut target)?;
    crate::boolean::apart::finish_side_by_side_tail(k, &mut target)?;
    let _ = crate::topology::brep::validation::update_tolerances_after_boolean(k, &mut target)?;
    Ok(target)
}

/// Unites `breps` into a single B-rep using certified AABB connected-component decomposition
/// ([`crate::boolean::apart`]), linear-time disjoint merges ([`combine_disjoint_breps`]),
/// hub-and-spoke spoke batching, and 3D Morton spatial ordering for overlapping pairs.
///
/// Each pairwise or batched result gets
/// [`crate::topology::brep::validation::update_tolerances_after_boolean`] before participating in
/// the next level.
///
/// # Errors
///
/// Those of certified bounding-box queries, tolerance matching, disjoint merges, or pairwise
/// unions.
pub fn union_all_breps(k: &mut Kernel, breps: Vec<Brep>) -> Result<Option<Brep>> {
    union_all_breps_with(k, breps, |kernel, pairs| {
        let mut out = Vec::new();
        for (a, b) in pairs {
            out.push(union_two_breps_serial(kernel, a, b)?);
        }
        Ok(out)
    })
}

/// Like [`union_all_breps`], but delegates each level's overlapping pairwise unions to
/// `run_pairs` (e.g. `solidcore-ops` runs independent pairs on worker threads while `solidcore`
/// itself stays serial).
///
/// Each pair `(a, b)` returned by `run_pairs` must already have had tolerance matching and
/// [`crate::topology::brep::validation::update_tolerances_after_boolean`] applied, and the
/// output vector must match the length and order of `pairs`.
///
/// # Errors
///
/// Those of certified bounding-box queries, disjoint merges, or `run_pairs`.
pub fn union_all_breps_with<F>(
    k: &mut Kernel,
    breps: Vec<Brep>,
    mut run_pairs: F,
) -> Result<Option<Brep>>
where
    F: FnMut(&mut Kernel, Vec<(Brep, Brep)>) -> Result<Vec<Brep>>,
{
    if breps.len() <= 1 {
        return Ok(breps.into_iter().next());
    }
    let mut items = Vec::new();
    for (index, mut brep) in breps.into_iter().enumerate() {
        let bbox = crate::boolean::apart::certified_union_box(k, &mut brep)?;
        items.push(UnionItem { index, brep, bbox });
    }
    let Some(merged) = reduce_union_items(k, items, &mut run_pairs)? else {
        return Ok(None);
    };
    Ok(Some(merged.brep))
}

struct UnionItem {
    index: usize,
    brep: Brep,
    bbox: Option<crate::geom::extent3d::Extent3d>,
}

fn union_two_breps_serial(k: &mut Kernel, mut a: Brep, mut b: Brep) -> Result<Brep> {
    use crate::boolean::apart::{union_if_apart, Apart};
    crate::boolean::operand_tolerances::matched_tolerances(k, &mut a, &mut b)?;
    let mut brep = match union_if_apart(k, a, b)? {
        Apart::United(r) => *r,
        Apart::NotProved(ba, bb) => boolean(k, *ba, *bb, BooleanOperation::Union)?.result,
    };
    let _ = crate::topology::brep::validation::update_tolerances_after_boolean(k, &mut brep)?;
    Ok(brep)
}

fn boxes_disjoint_same_tol(a: &UnionItem, b: &UnionItem) -> bool {
    a.brep.tolerance().partial_cmp(&b.brep.tolerance()) == Some(core::cmp::Ordering::Equal)
        && matches!((a.bbox, b.bbox), (Some(ba), Some(bb)) if ba.are_disjoint(&bb, 0.0))
}

fn dsu_find(parent: &mut [usize], mut x: usize) -> usize {
    while let Some(&p) = parent.get(x) {
        if p == x {
            break;
        }
        if let Some(&gp) = parent.get(p) {
            if let Some(slot) = parent.get_mut(x) {
                *slot = gp;
            }
        }
        x = p;
    }
    x
}

fn dsu_union(parent: &mut [usize], u: usize, v: usize) {
    let ru = dsu_find(parent, u);
    let rv = dsu_find(parent, v);
    if ru != rv {
        let (lo, hi) = (ru.min(rv), ru.max(rv));
        if let Some(slot) = parent.get_mut(hi) {
            *slot = lo;
        }
    }
}

/// Partition `items` into connected components under AABB overlap without materializing an edge
/// list. Items with unknown (`None`) bounding boxes are conservatively connected to all other
/// items in O(n) unions.
fn partition_overlap_components(items: Vec<UnionItem>) -> Vec<Vec<UnionItem>> {
    let n = items.len();
    if n <= 1 {
        return if n == 0 { Vec::new() } else { vec![items] };
    }
    if items.iter().any(|it| it.bbox.is_none()) {
        // Any unboxed item conservatively overlaps every other item, collapsing all items into
        // one component without scanning boxed pairs.
        return vec![items];
    }
    let mut boxed: Vec<(usize, crate::geom::extent3d::Extent3d)> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        if let Some(b) = item.bbox {
            boxed.push((i, b));
        }
    }
    boxed.sort_by(|(_, a), (_, b)| a.min().x.total_cmp(&b.min().x));
    let mut parent: Vec<usize> = (0..n).collect();
    for (pos, &(i, ba)) in boxed.iter().enumerate() {
        for &(j, bb) in boxed.iter().skip(pos + 1) {
            if bb.min().x > ba.max().x {
                break;
            }
            if dsu_find(&mut parent, i) != dsu_find(&mut parent, j) && !ba.are_disjoint(&bb, 0.0) {
                dsu_union(&mut parent, i, j);
            }
        }
    }
    let mut groups: std::collections::BTreeMap<usize, Vec<UnionItem>> =
        std::collections::BTreeMap::new();
    for (i, item) in items.into_iter().enumerate() {
        let root = dsu_find(&mut parent, i);
        groups.entry(root).or_default().push(item);
    }
    let mut components: Vec<Vec<UnionItem>> = groups.into_values().collect();
    components.sort_by_key(|c| c.iter().map(|it| it.index).min().unwrap_or(usize::MAX));
    components
}

/// Compute each item's AABB-overlap degree saturated at `cap`, using a streaming x-sweep without
/// retaining an edge list.
fn saturated_overlap_degrees(items: &[UnionItem], cap: usize) -> Vec<usize> {
    let n = items.len();
    let mut boxed: Vec<(usize, crate::geom::extent3d::Extent3d)> = Vec::new();
    let mut unboxed_count = 0_usize;
    for (i, item) in items.iter().enumerate() {
        match item.bbox {
            Some(b) => boxed.push((i, b)),
            None => unboxed_count += 1,
        }
    }
    let mut degree = vec![unboxed_count.min(cap); n];
    if unboxed_count > 0 {
        let unboxed_deg = n.saturating_sub(1).min(cap);
        for (i, item) in items.iter().enumerate() {
            if item.bbox.is_none() {
                if let Some(slot) = degree.get_mut(i) {
                    *slot = unboxed_deg;
                }
            }
        }
    }
    boxed.sort_by(|(_, a), (_, b)| a.min().x.total_cmp(&b.min().x));
    for (pos, &(i, ba)) in boxed.iter().enumerate() {
        for &(j, bb) in boxed.iter().skip(pos + 1) {
            if bb.min().x > ba.max().x {
                break;
            }
            let di = degree.get(i).copied().unwrap_or(cap);
            let dj = degree.get(j).copied().unwrap_or(cap);
            if di >= cap && dj >= cap {
                continue;
            }
            if !ba.are_disjoint(&bb, 0.0) {
                if let Some(slot) = degree.get_mut(i) {
                    *slot = slot.saturating_add(1).min(cap);
                }
                if let Some(slot) = degree.get_mut(j) {
                    *slot = slot.saturating_add(1).min(cap);
                }
            }
        }
    }
    degree
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::manual_clamp
)]
fn morton_key(p: crate::math::Point3, overall: crate::geom::extent3d::Extent3d) -> u64 {
    fn spread(v: u64) -> u64 {
        let mut x = v & 0x1f_ffff;
        x = (x | (x << 32)) & 0x001f_0000_0000_ffff;
        x = (x | (x << 16)) & 0x001f_0000_ff00_00ff;
        x = (x | (x << 8)) & 0x100f_00f0_0f00_f00f;
        x = (x | (x << 4)) & 0x10c3_0c30_c30c_30c3;
        x = (x | (x << 2)) & 0x1249_2492_4924_9249;
        x
    }
    const SCALE: f64 = ((1_u32 << 21) - 1) as f64;
    let quant = |val: f64, lo: f64, hi: f64| -> u64 {
        let span = hi - lo;
        if !(span > 0.0 && span.is_finite()) {
            return 0;
        }
        let norm = ((val - lo) / span).max(0.0).min(1.0);
        if norm.is_nan() {
            return 0;
        }
        (norm * SCALE) as u64
    };
    let min = overall.min();
    let max = overall.max();
    let qx = quant(p.x, min.x, max.x);
    let qy = quant(p.y, min.y, max.y);
    let qz = quant(p.z, min.z, max.z);
    spread(qx) | (spread(qy) << 1) | (spread(qz) << 2)
}

fn sort_morton(items: &mut [UnionItem]) {
    let mut overall = crate::geom::extent3d::Extent3d::new();
    for it in &*items {
        if let Some(b) = it.bbox {
            overall = overall.union(&b);
        }
    }
    if overall.has_negative_volume() {
        items.sort_by_key(|it| it.index);
        return;
    }
    items.sort_by_key(|it| match it.bbox {
        Some(b) => (0_u8, morton_key(b.mid(), overall), it.index),
        None => (1_u8, 0_u64, it.index),
    });
}

fn union_two_items<F>(
    k: &mut Kernel,
    a: UnionItem,
    b: UnionItem,
    run_pairs: &mut F,
) -> Result<UnionItem>
where
    F: FnMut(&mut Kernel, Vec<(Brep, Brep)>) -> Result<Vec<Brep>>,
{
    let index = a.index.min(b.index);
    if boxes_disjoint_same_tol(&a, &b) {
        let mut brep = combine_disjoint_breps(k, vec![a.brep, b.brep])?;
        let bbox = crate::boolean::apart::certified_union_box(k, &mut brep)?;
        return Ok(UnionItem { index, brep, bbox });
    }
    let mut results = run_pairs(k, vec![(a.brep, b.brep)])?;
    let mut brep = results.pop().ok_or_else(|| {
        SolidError::invalid_input(
            "boolean::api_brep::union_two_items",
            "missing pairwise union result",
        )
    })?;
    let bbox = crate::boolean::apart::certified_union_box(k, &mut brep)?;
    Ok(UnionItem { index, brep, bbox })
}

fn reduce_union_items<F>(
    k: &mut Kernel,
    items: Vec<UnionItem>,
    run_pairs: &mut F,
) -> Result<Option<UnionItem>>
where
    F: FnMut(&mut Kernel, Vec<(Brep, Brep)>) -> Result<Vec<Brep>>,
{
    if items.len() <= 1 {
        return Ok(items.into_iter().next());
    }
    let components = partition_overlap_components(items);
    if components.len() == 1 {
        let Some(comp) = components.into_iter().next() else {
            return Ok(None);
        };
        return Ok(Some(reduce_union_component(k, comp, 0, run_pairs)?));
    }
    let mut disjoint: Vec<UnionItem> = Vec::new();
    for comp in components {
        disjoint.push(reduce_union_component(k, comp, 0, run_pairs)?);
    }
    combine_disjoint_union_items(k, disjoint, run_pairs).map(Some)
}

fn combine_disjoint_union_items<F>(
    k: &mut Kernel,
    items: Vec<UnionItem>,
    run_pairs: &mut F,
) -> Result<UnionItem>
where
    F: FnMut(&mut Kernel, Vec<(Brep, Brep)>) -> Result<Vec<Brep>>,
{
    let mut by_tol: std::collections::BTreeMap<u64, Vec<UnionItem>> =
        std::collections::BTreeMap::new();
    let mut fallback = Vec::new();
    for item in items {
        let tol = item.brep.tolerance();
        if item.bbox.is_some() && tol.is_finite() && tol > 0.0 {
            by_tol.entry(tol.to_bits()).or_default().push(item);
        } else {
            fallback.push(item);
        }
    }
    let mut merged_groups: Vec<UnionItem> = Vec::new();
    for group in by_tol.into_values() {
        if group.len() >= 2 {
            let index = group.iter().map(|x| x.index).min().unwrap_or(0);
            let breps: Vec<Brep> = group.into_iter().map(|item| item.brep).collect();
            let mut brep = combine_disjoint_breps(k, breps)?;
            let bbox = crate::boolean::apart::certified_union_box(k, &mut brep)?;
            merged_groups.push(UnionItem { index, brep, bbox });
        } else if let Some(single) = group.into_iter().next() {
            merged_groups.push(single);
        }
    }
    merged_groups.sort_by_key(|x| x.index);
    let mut acc: Option<UnionItem> = None;
    for item in merged_groups.into_iter().chain(fallback) {
        acc = Some(match acc {
            Some(prev) => union_two_items(k, prev, item, run_pairs)?,
            None => item,
        });
    }
    acc.ok_or_else(|| {
        SolidError::invalid_input(
            "boolean::api_brep::combine_disjoint_union_items",
            "empty component list",
        )
    })
}

const MAX_HUB_SPLIT_DEPTH: usize = 16;

fn reduce_union_component<F>(
    k: &mut Kernel,
    mut comp: Vec<UnionItem>,
    depth: usize,
    run_pairs: &mut F,
) -> Result<UnionItem>
where
    F: FnMut(&mut Kernel, Vec<(Brep, Brep)>) -> Result<Vec<Brep>>,
{
    if comp.len() == 1 {
        if let Some(only) = comp.pop() {
            return Ok(only);
        }
    }
    if depth < MAX_HUB_SPLIT_DEPTH && comp.len() >= 5 {
        let hub_threshold = (comp.len() >> 1).max(4);
        let degree = saturated_overlap_degrees(&comp, hub_threshold);
        let has_hub = degree.iter().any(|&d| d >= hub_threshold);
        let has_spoke = degree.iter().any(|&d| d < hub_threshold);
        if has_hub && has_spoke {
            let mut hubs = Vec::new();
            let mut spokes = Vec::new();
            for (item, deg) in comp.into_iter().zip(degree) {
                if deg >= hub_threshold {
                    hubs.push(item);
                } else {
                    spokes.push(item);
                }
            }
            let spoke_components = partition_overlap_components(spokes);
            if spoke_components.len() > 1 {
                let mut reduced_spokes = Vec::new();
                for sc in spoke_components {
                    reduced_spokes.push(reduce_union_component(k, sc, depth + 1, run_pairs)?);
                }
                let combined_spokes = combine_disjoint_union_items(k, reduced_spokes, run_pairs)?;
                let mut all = hubs;
                all.push(combined_spokes);
                return reduce_pairwise_morton(k, all, run_pairs);
            }
            let mut restored = hubs;
            for sc in spoke_components {
                restored.extend(sc);
            }
            comp = restored;
        }
    }
    reduce_pairwise_morton(k, comp, run_pairs)
}

fn reduce_pairwise_morton<F>(
    k: &mut Kernel,
    mut level: Vec<UnionItem>,
    run_pairs: &mut F,
) -> Result<UnionItem>
where
    F: FnMut(&mut Kernel, Vec<(Brep, Brep)>) -> Result<Vec<Brep>>,
{
    if level.len() >= 5 {
        sort_morton(&mut level);
    }
    while level.len() > 1 {
        let mut next: Vec<UnionItem> = Vec::new();
        let mut bool_indices: Vec<usize> = Vec::new();
        let mut bool_pairs: Vec<(Brep, Brep)> = Vec::new();
        let mut it = level.into_iter();
        while let Some(a) = it.next() {
            match it.next() {
                Some(b) => {
                    if boxes_disjoint_same_tol(&a, &b) {
                        let index = a.index.min(b.index);
                        let mut brep = combine_disjoint_breps(k, vec![a.brep, b.brep])?;
                        let bbox = crate::boolean::apart::certified_union_box(k, &mut brep)?;
                        next.push(UnionItem { index, brep, bbox });
                    } else {
                        bool_indices.push(a.index.min(b.index));
                        bool_pairs.push((a.brep, b.brep));
                    }
                }
                None => next.push(a),
            }
        }
        if !bool_pairs.is_empty() {
            let results = run_pairs(k, bool_pairs)?;
            if results.len() != bool_indices.len() {
                return Err(SolidError::invalid_input(
                    "boolean::api_brep::reduce_pairwise_morton",
                    "pairwise union runner returned mismatched count",
                ));
            }
            for (index, mut brep) in bool_indices.into_iter().zip(results) {
                let bbox = crate::boolean::apart::certified_union_box(k, &mut brep)?;
                next.push(UnionItem { index, brep, bbox });
            }
        }
        next.sort_by_key(|it| it.index);
        level = next;
    }
    level.pop().ok_or_else(|| {
        SolidError::invalid_input(
            "boolean::api_brep::reduce_pairwise_morton",
            "empty union level",
        )
    })
}

/// Subtracts `brep2` from `brep1` (`SmApiBooleanDifference`); `brep2` is consumed.
///
/// # Errors
///
/// The merge's error ([`SolidError::Unported`] until `SmMerge` is ported).
pub fn boolean_difference(k: &mut Kernel, brep1: Brep, brep2: Brep) -> Result<Brep> {
    validate_boolean_operands(BooleanOperation::Difference)?;
    merge_boolean(k, brep1, brep2, BooleanOperation::Difference, None).map(|o| o.result)
}

/// Intersects two B-reps (`SmApiBooleanIntersection`); `brep2` is consumed.
///
/// # Errors
///
/// The merge's error ([`SolidError::Unported`] until `SmMerge` is ported).
pub fn boolean_intersection(k: &mut Kernel, brep1: Brep, brep2: Brep) -> Result<Brep> {
    validate_boolean_operands(BooleanOperation::Intersection)?;
    merge_boolean(k, brep1, brep2, BooleanOperation::Intersection, None).map(|o| o.result)
}

/// Merges `brep2` into `brep1` (`SmApiBooleanMerge`); `brep2` is consumed.
///
/// # Errors
///
/// The merge's error ([`SolidError::Unported`] until `SmMerge` is ported).
pub fn boolean_merge(k: &mut Kernel, brep1: Brep, brep2: Brep) -> Result<Brep> {
    validate_boolean_operands(BooleanOperation::Merge)?;
    merge_boolean(k, brep1, brep2, BooleanOperation::Merge, None).map(|o| o.result)
}

/// Applies one boolean operation across a list of at least two B-reps
/// (`SmApiMergeBreps`). The list is validated first and left untouched on rejection;
/// once validation passes the B-reps are consumed (the list is drained), as upstream.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for fewer than two B-reps or an operation other than
/// union, intersection, difference or merge; otherwise the merge's error
/// (including [`SolidError::Unported`] for missing merge-engine dependencies).
#[allow(clippy::ptr_arg)] // the list is drained on success, as upstream consumes it
pub fn merge_breps(
    k: &mut Kernel,
    breps: &mut Vec<Brep>,
    operation: BooleanOperation,
) -> Result<Brep> {
    // The output is valid only on success. Reject every unsafe list shape before the
    // kernel has a chance to consume it.
    let kernel_operation = match merge_breps_kernel_operation(operation) {
        Some(op) if merge_breps_inputs_are_valid(breps) => op,
        _ => {
            return Err(SolidError::invalid_input(
                OP_MERGE_BREPS,
                "fewer than two B-reps or an operation other than union, intersection, difference or merge",
            ))
        }
    };
    // `SmMerge::merge_breps(rBreps, lKernelOperation, rpResult)`, then `SM_ERR` when it
    // succeeds without a result.
    let mut result = crate::boolean::merge::p3::merge_breps(
        k,
        breps,
        kernel_operation,
        None,
        &mut crate::boolean::merge::p3::DependencyMerge::carrying_attributes(),
    )?;
    // (not upstream: the port's cached topology fields, true again for the caller)
    result.refresh_cached_topology();
    Ok(result)
}

/// Booleans two B-reps with full merge-option control (`SmApiBooleanWithOptions`):
/// cookie cutter, imprinting, post-processing, imprint-and-classify and keeping the
/// second operand.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for `SM_BO_EXTRACT_SEPARATE`; otherwise the merge's
/// error ([`SolidError::Unported`] until `SmMerge` is ported).
pub fn boolean_with_options(
    k: &mut Kernel,
    brep1: Brep,
    brep2: Brep,
    operation: BooleanOperation,
    options: MergeOptions,
) -> Result<BooleanOutcome> {
    validate_boolean_operands(operation)?;
    merge_boolean(k, brep1, brep2, operation, Some(options))
}

/// Booleans two B-reps and returns the intersection edges on the result
/// (`SmApiBooleanWithCurves`): as [`boolean`], plus `SmMerge::m_vEdges`, the common
/// edges the merge found on the first B-rep, in its order.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for `SM_BO_EXTRACT_SEPARATE`; otherwise the merge's
/// error.
pub fn boolean_with_curves(
    k: &mut Kernel,
    brep1: Brep,
    brep2: Brep,
    operation: BooleanOperation,
) -> Result<BooleanWithCurves> {
    validate_boolean_operands(operation)?;
    let (outcome, edges) =
        merge_boolean_by(k, brep1, brep2, operation, None, MergeMethod::ByOperands)?;
    Ok(BooleanWithCurves {
        outcome,
        intersection_edges: edges,
    })
}

/// Booleans two B-reps with `NonManifoldBoolean` whatever their kind
/// (`SmApiNonManifoldBoolean`): `brep1` is modified into the result; `brep2` is
/// consumed (returned in [`BooleanOutcome::other`] for the operations upstream keeps it
/// for).
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for `SM_BO_EXTRACT_SEPARATE`; otherwise the merge's
/// error.
pub fn non_manifold_boolean(
    k: &mut Kernel,
    brep1: Brep,
    brep2: Brep,
    operation: BooleanOperation,
) -> Result<BooleanOutcome> {
    validate_boolean_operands(operation)?;
    merge_boolean_by(k, brep1, brep2, operation, None, MergeMethod::NonManifold)
        .map(|(outcome, _)| outcome)
}

/// Merges each face of `brep2` into `brep1` in turn (`SmApiPiecewiseMerge`,
/// `SmMerge::PiecewiseMerge(NULL, FALSE, bCreateNewBrepsForFaces, rpResult)`), each
/// through a stand-alone sheet B-rep when `create_new_breps_for_faces`. `brep2` is
/// imprinted, not deleted.
///
/// # Errors
///
/// The merge's error; `SM_ERR` if the merge's result were not `brep1` (upstream's
/// `PiecewiseMerge` always returns its first operand, so this does not happen).
pub fn piecewise_merge(
    k: &mut Kernel,
    brep1: Brep,
    brep2: Brep,
    create_new_breps_for_faces: bool,
) -> Result<PiecewiseMergeOutcome> {
    use crate::sweep::topology_sweep::access::SweepAccess;
    validate_boolean_operands(BooleanOperation::PartialMerge)?;
    let mut model = PrimitiveModel::new(k, brep1);
    let other_id = model.add_brep(brep2)?;
    // SmMerge sMerge(*pContext, pBrep1, pBrep2): tolerance and angle 0, both computed
    let merge = model.new_merge(
        PrimitiveModel::MAIN,
        PrimitiveModel::MAIN,
        other_id,
        0.0,
        0.0,
    )?;
    let merged = model.piecewise_merge(merge, false, create_new_breps_for_faces);
    model.delete_merge(merge);
    let result_id = merged?;
    if result_id != PrimitiveModel::MAIN {
        // PiecewiseMerge's result is its first operand
        return Err(SolidError::boolean_defect(
            OP_PIECEWISE,
            BooleanStage::Tree,
            "the piecewise merge returned another B-rep than its first operand, though it \
             always merges into its first operand and returns it",
        ));
    }
    let mut other = model.take_brep(other_id)?;
    let mut result = model.into_brep()?;
    // (not upstream: the port's cached topology fields, true again for the caller)
    result.refresh_cached_topology();
    other.refresh_cached_topology();
    Ok(PiecewiseMergeOutcome { result, other })
}

/// The planar 2D boolean of two B-reps whose faces all lie on one plane
/// (`SmApiBoolean2d`, `SmPrimitiveCreation::Boolean2D`): union, intersection, A minus
/// B, exclusive or or merge of their regions. On success with faces on both sides the
/// first operand is modified into the result and the second consumed; an operand
/// without faces leaves both unchanged ([`Boolean2dOutcome::Unassigned`]). Both
/// operands' edge attributes ([`Brep::add_attribute`]) carry through to the
/// corresponding result edges. If coincident edges carry attributes with the same
/// identifier, only one attribute with that identifier is propagated to the
/// result edge; which operand's attribute is retained is unspecified. Use distinct
/// identifiers when both attributes must be retained. When input edges are merged,
/// attributes apply to the resulting edge and do not identify source subintervals.
///
/// # Errors
///
/// [`SolidError::InvalidInput`] for surfaces that are not coincident planes; those of
/// the boolean.
pub fn boolean_2d(
    k: &mut Kernel,
    brep1: Brep,
    brep2: Brep,
    operation: Boolean2d,
) -> Result<Boolean2dOutcome> {
    boolean_2d_observed(k, brep1, brep2, operation, None)
}

/// The same planar boolean with complete input-edge source sets carried through
/// its existing split, copy, coincidence, merge and cleanup notifications.
/// Unknown or incompletely observed history stays unknown.
///
/// # Errors
/// Those of the geometric boolean.
pub fn boolean_2d_with_edge_history(
    k: &mut Kernel,
    brep1: Brep,
    brep2: Brep,
    operation: Boolean2d,
    first: &super::edge_history::EdgeSources,
    second: &super::edge_history::EdgeSources,
    history: &mut super::edge_history::BoundaryHistory,
) -> Result<(Boolean2dOutcome, super::edge_history::EdgeSources)> {
    super::edge_history::run(k, brep1, brep2, operation, first, second, history)
}

pub(super) fn boolean_2d_observed(
    k: &mut Kernel,
    brep1: Brep,
    brep2: Brep,
    operation: Boolean2d,
    context: Option<&mut crate::geom::context::Context>,
) -> Result<Boolean2dOutcome> {
    use crate::topology::topology_traverser::Marks;
    let mut primary = brep1;
    let mut other = brep2;
    let mut primary_marks = Marks::default();
    let mut other_marks = Marks::default();
    let mut result = None;
    {
        // Both operands carry attributes under distinct notification identities.
        let mut state = CopyNotifyState::with_attributes_of(&mut other, &mut primary)?;
        let r = PrimitiveCreation::boolean_2d_keyed(
            k,
            &mut primary,
            &mut other,
            operation,
            &mut result,
            (&mut primary_marks, &mut other_marks),
            &mut state.env(context),
            Some(&crate::topology::brep::p2::copy_source_ref),
        );
        let restored =
            state.restore_attributes(&mut other, result.as_mut().unwrap_or(&mut primary));
        r?;
        restored?;
    }
    Ok(match result {
        Some(mut result) => {
            // (not upstream: the port's cached topology fields, true again for the caller)
            result.refresh_cached_topology();
            Boolean2dOutcome::Result(result)
        }
        None => Boolean2dOutcome::Unassigned {
            brep1: primary,
            brep2: Box::new(other),
        },
    })
}

/// Booleans two lists of B-reps or surfaces (`SmApiBooleanLists`, wrapping
/// `SmMerge::BooleanLists`). `operation` is `0` intersect, `1` union, `2` exclusive
/// or, `3` A minus B, `4` B minus A. The inputs are not modified.
///
/// # Errors
///
/// The first dependency error reached by `merge::p3::boolean_lists`.
pub fn boolean_lists(
    k: &mut Kernel,
    breps1: &[Brep],
    surfaces1: &[Surface],
    breps2: &[Brep],
    surfaces2: &[Surface],
    operation: i32,
) -> Result<BooleanListsResult> {
    let mut out = crate::boolean::merge::p3::boolean_lists(
        k, breps1, surfaces1, breps2, surfaces2, operation, None,
    )?;
    // (not upstream: the port's cached topology fields, true again for the caller)
    for b in &mut out.breps {
        b.refresh_cached_topology();
    }
    Ok(out)
}

/// Combines B-reps by CSG trees in postfix notation (`SmApiBooleanTrees`, wrapping
/// `SmMerge::BooleanTrees`): a node `>= 0` is an index into `breps`, `-1` to `-6` are
/// union, intersection, difference, merge, exclusive or and slice. On success
/// `breps` holds one result per tree followed by the unused B-reps.
///
/// # Errors
///
/// Dependency errors, or `InvalidInput` for an out-of-range executed leaf or
/// a binary operation that would dereference a null operand upstream.
pub fn boolean_trees(
    k: &mut Kernel,
    breps: &mut Vec<Option<Brep>>,
    post_fix_trees: &[i64],
) -> Result<()> {
    crate::boolean::merge::p3::boolean_trees(
        k,
        breps,
        post_fix_trees,
        None,
        &mut crate::boolean::merge::p3::DependencyMerge::carrying_attributes(),
    )?;
    // (not upstream: the port's cached topology fields, true again for the caller)
    for b in breps.iter_mut().flatten() {
        b.refresh_cached_topology();
    }
    Ok(())
}

/// `SmApiTessellateBoundaries`: the edges of `b` as polylines within
/// `angle_tol_deg` ([`brep_p1::tessellate_boundaries`], `SmBrep::TessellateBoundaries`).
///
/// # Errors
///
/// Those of [`brep_p1::tessellate_boundaries`].
pub fn tessellate_boundaries(
    k: &Kernel,
    b: &Brep,
    angle_tol_deg: f64,
) -> Result<BoundaryTessellation> {
    brep_p1::tessellate_boundaries(k, b, angle_tol_deg)
}

#[cfg(test)]
#[path = "api_brep_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
