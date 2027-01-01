//! Not upstream (tangency-labs/solidcraft#15417): a face's own edge that runs along a
//! neighbour edge to the vertex the two share meets it there, at that vertex.
//!
//! Upstream: none.
//!
//! | Rust                               | Upstream |
//! |------------------------------------|----------|
//! | `contact_at_shared_vertex` (crate) | none     |
//!
//! In a coincident face pair each face's own edge curves are classified on both faces
//! ([`crate::topology::face::p3::face_intersect_breps_cached`]). On its own face an edge e
//! is intersected with itself, its end vertices and the face's edges that end at one of
//! them ([`crate::query::face::p2`]). Where e and such a neighbour a leave their common
//! vertex V tangent to each other (a face that ends in a cusp at V: the outline of the
//! material a round adds, running out along the round's contact arc), they stay within
//! the intersection tolerance of each other over a stretch far longer than the tolerance.
//! The curve/curve solve reports that stretch as a range of e on a that ends at V, and
//! as single points of e on a farther out, where the two are still within the tolerance
//! (the boss foot's round of 5.5: a range over the last 0.070 of e and a point 0.085
//! before V, the edges 1.3e-5 apart there at a tolerance of 2e-5). Inserted as upstream
//! inserts them, such a point P makes e meet a a second time: the pair's imprint puts a
//! vertex on e and on a there, and the tip of the cusp between P and V becomes a face of
//! its own between two edges within tolerance of each other all along, which the face
//! check refuses ("Face has Coincident Edges").
//!
//! The two edges already meet, at V. A solution whose stretches of the two edges, from
//! it to V, are proved within the tolerance of each other all along is part of one
//! connected contact, and V is in it: nowhere between the solution and V do the edges
//! part, so it is no second place where they meet. It is the contact the edges have at V,
//! and it is replaced by the single point at V, as the tangency witness replaces the
//! range of a face/face curve ([`super::witness`]). The face keeps its cusp, as its
//! operand has it.
//!
//! The proof is a bound over the whole stretch, never samples:
//! [`coincidence_bound`] of the curve from the solution to its end at V and the edge's
//! curve from the solution to its end at V (their Hausdorff distance, every rounding
//! included), within the intersection tolerance the solution was found at.
//!
//! The solution is kept unchanged (the classifier's own answer) whenever the rule does
//! not apply or cannot decide:
//! - the classification names no own edge (only
//!   [`crate::query::face::p2::curve_on_classify_mut_with_seams_and_own_edge`] sets one);
//! - the solution is not a point or a range of the curve on an edge, the edge is the own
//!   edge or a seam, or the two edges are not in one B-rep;
//! - the two edges share no end vertex, or none the classification met;
//! - the classified interval or the edge's does not end at the vertex at exactly one of
//!   its ends (a closed edge);
//! - the solution is within the vertex's tolerance of the vertex on both curves already,
//!   at either of the shared vertices the classification met;
//! - the pair of curves has no certain bound, or the bound is past the tolerance;
//! - the stretches to both of two shared vertices are proved (two edges within the
//!   tolerance of each other from end to end: a contact at one vertex does not account
//!   for the other).
//!
//! Deviations: not upstream.

use super::p1::CurveClassification;
use crate::boolean::api_brep::coincidence_bound;
use crate::curve::curve::Curve;
use crate::error::{EntityRef, Result};
use crate::geom::extent1d::Extent1d;
use crate::geom::solution_array::{Solution, SolutionEnd, SolutionType};
use crate::geom::vector3d::Point3;
use crate::intersect::curve_class::p9::BoundaryEdge;
use crate::intersect::point_class::{ClassGeometry, ClassObject};
use crate::kernel::Kernel;
use crate::math::{max2, min2};
use crate::topology::VertexId;

/// The end of `interval` at which `curve` is within `tolerance` of `point`; `None` where
/// neither end or both ends are.
fn end_at(
    k: &Kernel,
    curve: &Curve,
    interval: &Extent1d,
    point: Point3,
    tolerance: f64,
) -> Result<Option<f64>> {
    let at = |t: f64| -> Result<bool> {
        Ok((curve.evaluate_point(k, t)? - point).length() <= tolerance)
    };
    Ok(match (at(interval.min())?, at(interval.max())?) {
        (true, false) => Some(interval.min()),
        (false, true) => Some(interval.max()),
        _ => None,
    })
}

/// The contact at the shared vertex (see the module docs): `Some` single-value solution
/// that replaces `solution` (a point or a range of the classified curve `source`, handle
/// `source_handle`, the curve of the classification's own edge, on `edge`), `None` to keep
/// it. `tolerance` is the intersection tolerance the solution was found at.
///
/// # Errors
///
/// Those of the curves' evaluations and of the topology reads.
#[allow(clippy::too_many_arguments)]
pub(crate) fn contact_at_shared_vertex<O: ClassObject>(
    k: &Kernel,
    geometry: &dyn ClassGeometry<O>,
    cc: &CurveClassification<O>,
    source: &Curve,
    source_handle: O,
    edge: &BoundaryEdge<O>,
    solution: &Solution<O>,
    tolerance: f64,
) -> Result<Option<Solution<O>>> {
    if edge.seam.is_some() {
        return Ok(None);
    }
    let ends = match solution.solution_type {
        SolutionType::SingleValue => [solution.start, solution.start],
        SolutionType::RangeOfValues => [solution.start, solution.end],
        _ => return Ok(None),
    };
    let Some(own) = cc.own_edge else {
        return Ok(None);
    };
    if own == edge.edge {
        return Ok(None);
    }
    // which parameter is the curve's and which the edge's
    let (ci, ei) = match (solution.objects.first(), solution.objects.get(1)) {
        (Some(&Some(s)), Some(&Some(t))) if s == source_handle && t == edge.curve => (0, 1),
        (Some(&Some(t)), Some(&Some(s))) if s == source_handle && t == edge.curve => (1, 0),
        _ => return Ok(None),
    };
    let Some(target) = geometry.curve(edge.curve) else {
        return Ok(None);
    };
    if core::ptr::eq(target, source) {
        return Ok(None);
    }

    // 1. the topology: the two edges of one B-rep, and the end vertices they share
    let Some((brep, EntityRef::Edge(own_e))) = geometry.topology_entity(own) else {
        return Ok(None);
    };
    let Some((edge_brep, EntityRef::Edge(e))) = geometry.topology_entity(edge.edge) else {
        return Ok(None);
    };
    if !core::ptr::eq(brep, edge_brep) || own_e == e {
        return Ok(None);
    }
    let (own_start, own_end) = crate::topology::edge::start_end_vertices(brep, own_e)?;
    let (start, end) = crate::topology::edge::start_end_vertices(brep, e)?;
    let mut shared: Vec<VertexId> = Vec::new();
    for v in [own_start, own_end].into_iter().flatten() {
        if (start == Some(v) || end == Some(v)) && !shared.contains(&v) {
            shared.push(v);
        }
    }

    // 2. the solution's extent on the curve and on the edge
    let [first, second] = ends;
    let (c0, c1) = (first.param(ci)?, second.param(ci)?);
    let (e0, e1) = (first.param(ei)?, second.param(ei)?);
    let source_interval = cc.interval();

    // 3. the proof, for each shared vertex the classification met: from the solution to
    // the vertex, the two stretches within the tolerance of each other all along
    let mut contact: Option<SolutionEnd> = None;
    for v in shared {
        let Some(handle) = geometry.topology_handle_in(brep, EntityRef::Vertex(v)) else {
            continue;
        };
        let met = cc.intervals().iter().any(|ivl| {
            [&ivl.start, &ivl.end]
                .iter()
                .any(|p| p.vertex_object() == Some(handle))
        });
        if !met {
            continue;
        }
        let record = brep.vertex(v)?;
        let (point, tol_v) = (record.point, record.tolerance);
        let Some(c_v) = end_at(k, source, &source_interval, point, tol_v)? else {
            continue;
        };
        let Some(e_v) = end_at(k, target, &edge.interval, point, tol_v)? else {
            continue;
        };
        // a solution at the vertex already is the classifier's own contact there: it is
        // kept as it is, also where the edges share a second vertex the stretch to which
        // is proved too (the contact is at this vertex, not moved to the other)
        let mut at_vertex = true;
        for (c, e) in [(c0, e0), (c1, e1)] {
            at_vertex = at_vertex
                && (source.evaluate_point(k, c)? - point).length() <= tol_v
                && (target.evaluate_point(k, e)? - point).length() <= tol_v;
        }
        if at_vertex {
            return Ok(None);
        }
        let stretch_c = Extent1d::from_min_max(min2(min2(c0, c1), c_v), max2(max2(c0, c1), c_v));
        let stretch_e = Extent1d::from_min_max(min2(min2(e0, e1), e_v), max2(max2(e0, e1), e_v));
        let Some(bound) = coincidence_bound(source, &stretch_c, target, &stretch_e) else {
            continue;
        };
        // (a NaN bound or tolerance proves nothing)
        let proved = bound <= tolerance;
        if !proved {
            continue;
        }
        if contact.is_some() {
            // both shared vertices: the edges run together from end to end
            return Ok(None);
        }
        let mut at_v = first;
        *at_v.param_mut(ci)? = c_v;
        *at_v.param_mut(ei)? = e_v;
        at_v.solution_value =
            (source.evaluate_point(k, c_v)? - target.evaluate_point(k, e_v)?).length();
        contact = Some(at_v);
    }
    let Some(contact) = contact else {
        return Ok(None);
    };

    let mut point = *solution;
    point.solution_type = SolutionType::SingleValue;
    point.start = contact;
    point.end = contact;
    Ok(Some(point))
}


// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): S1, patch 0043.
