//! Vertices a boolean leaves with a tolerance `Test #82` refuses.
//!
//! A cut whose outline grazes a slanted face leaves a vertex at one edge's end with the other
//! edges' ends up to the whole gap away; the tolerance update then grows the vertex's tolerance
//! to twice that gap, past [`LARGE_SMALL_SIZE_RATIO`] times the B-rep's, and the check refuses
//! the result. [`update_tolerances_after_boolean`] first centres such a vertex on its edges'
//! ends where that fits, then runs [`super::assert_valid::validate_and_update_tolerances`] as before.

use super::assert_valid::{CheckLevel, ToleranceGaps};
use crate::error::{Result, SolidError};
use crate::geom::tol::LARGE_SMALL_SIZE_RATIO;
use crate::kernel::Kernel;
use crate::topology::brep::p1;
use crate::topology::{edge, Brep, EdgeId, VertexId};
use crate::Point3;

/// The tolerance update a boolean's result gets (`validate_and_update_tolerances` at level 2,
/// tolerances only grown), after [`centre_wide_vertices`].
///
/// # Errors
/// Those of [`centre_wide_vertices`] and [`super::assert_valid::validate_and_update_tolerances`].
pub fn update_tolerances_after_boolean(k: &mut Kernel, b: &mut Brep) -> Result<ToleranceGaps> {
    centre_wide_vertices(k, b)?;
    // (not upstream) the faces the update found clean on a body before are skipped
    super::assert_valid::update_tolerances_remembering(k, b, CheckLevel::Level2 as u8)
}

/// Moves each vertex of `b` whose tolerance SMLib's check refuses (not under
/// [`LARGE_SMALL_SIZE_RATIO`] times the B-rep's, `Test #82`) to the centre of the box round its
/// edges' ends, where that brings the tolerances it needs inside the limit, and sets its
/// tolerance to what they need.
///
/// The boolean grows a vertex's tolerance to twice its largest gap. A cut whose outline meets a
/// face at a shallow angle places the vertex at one edge's end with the other edges' ends up to
/// the whole gap away, so twice that gap can pass the limit although the edges end well inside
/// it. The box's centre is within half its diagonal (the ends' spread) of every end; the edges'
/// tolerances are grown to the spread, and the vertex's to twice its new largest gap
/// (vertex/face gaps included), the spread and its edges' tolerances, whichever is largest.
///
/// A move is kept only when that is inside the limit and every edge's 3D curve end and every
/// edge use's UV trim end, on its face's surface, lies within the vertex's and edge's
/// tolerances, as the validator requires of the curve ends. Otherwise, or when a gap cannot be
/// computed, the vertex and the tolerances are put back as they were, and the tolerance update
/// that follows decides as it did without this pass. An error the kernel never swallows
/// (cancelled, unported, face trims unavailable) is put back the same way and, once that put-back
/// succeeds, returned; otherwise the pass fails only on a vertex or edge missing from `b`, a broken
/// result that the check would refuse anyway.
pub(crate) fn centre_wide_vertices(k: &mut Kernel, b: &mut Brep) -> Result<()> {
    if p1::vertices(b, None)?.is_empty() {
        return Ok(());
    }
    let limit = LARGE_SMALL_SIZE_RATIO * b.tolerance();
    for v in p1::vertices(b, None)? {
        // the check wants a vertex's tolerance strictly under the limit
        if b.vertex(v)?.tolerance < limit {
            continue;
        }
        let before = Tolerances::of(b, v)?;
        match centre_vertex(k, b, v, limit) {
            Ok(true) => {}
            Err(
                e @ (SolidError::Cancelled { .. }
                | SolidError::OutOfFuel { .. }
                | SolidError::Unported { .. }
                | SolidError::FaceTrimsUnavailable { .. }),
            ) => {
                before.restore(b)?;
                return Err(e);
            }
            Ok(false) | Err(_) => before.restore(b)?,
        }
    }
    Ok(())
}

/// One vertex of [`centre_wide_vertices`]: `true` when it was moved and its tolerances set,
/// `false` (or an error) when the move does not fit and the caller puts it back.
fn centre_vertex(k: &mut Kernel, b: &mut Brep, v: VertexId, limit: f64) -> Result<bool> {
    use crate::geom::tol::zone_tol3d;
    use crate::heal::gap::Gap;
    use crate::topology::{vertex, vertexuse};
    use crate::Vec3;

    // a cancelled job stops at each vertex, before it is touched and before its ends are checked
    k.check_cancelled("centre_wide_vertices")?;
    let mut ends = Vec::new();
    for vu in vertex::vertexuses(b, v)? {
        if let Some(g) = vertexuse::vertex_edge_gap(k, b, vu, true)? {
            // the gap's second end point is on the edge's curve
            ends.push(Gap::VertexEdge(g).gap_end_points(k, b)?.1);
        }
    }
    // one end gives no spread to centre on
    let Some((&first, rest)) = ends.split_first() else {
        return Ok(false);
    };
    if rest.is_empty() {
        return Ok(false);
    }
    let (mut lo, mut hi) = (first, first);
    for p in rest {
        lo = Vec3::new(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z));
        hi = Vec3::new(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z));
    }
    // the edges' ends stay where they are: their spread is the gap between the edges, which
    // the edges' tolerances must cover as well as the vertex's
    let spread = zone_tol3d(k, lo.distance(hi));
    b.vertex_mut(v)?.point = (lo + hi) / 2.0;
    let gap = largest_gap(k, b, v)?;
    let need = zone_tol3d(k, 2.0 * gap).max(spread);
    let edges = vertex::edges(b, v, None)?;
    let mut widest = b.tolerance();
    for &e in &edges {
        widest = widest.max(b.edge(e)?.tolerance);
    }
    let tolerance = need.max(widest);
    if tolerance >= limit {
        return Ok(false);
    }
    for &e in &edges {
        edge::set_tolerance(b, e, spread, true, true)?;
    }
    b.vertex_mut(v)?.tolerance = tolerance;
    k.check_cancelled("centre_wide_vertices")?;
    ends_within(k, b, v)
}

/// The largest vertex/edge or vertex/face gap of `v`'s uses, recomputed (their caches refreshed
/// for where the vertex is now); 0 without gaps.
fn largest_gap(k: &mut Kernel, b: &mut Brep, v: VertexId) -> Result<f64> {
    use crate::topology::{vertex, vertexuse};

    let mut most = 0.0_f64;
    for vu in vertex::vertexuses(b, v)? {
        if let Some(g) = vertexuse::vertex_edge_gap(k, b, vu, true)? {
            most = most.max(g.gap_3d);
        }
        if let Some(g) = vertexuse::vertex_face_gap(k, b, vu, true)? {
            most = most.max(g.gap_3d);
        }
    }
    Ok(most)
}

/// Whether every end at `v` of its edges' 3D curves, and of their uses' UV trim curves on their
/// faces' surfaces, is within the vertex's tolerance plus the edge's. A trim runs with its edge
/// (its domain's start at the edge's start), as the validator compares them.
pub(crate) fn ends_within(k: &Kernel, b: &Brep, v: VertexId) -> Result<bool> {
    use crate::topology::{edgeuse, vertex};
    use crate::Point2;

    let at = b.vertex(v)?.point;
    let reach = b.vertex(v)?.tolerance;
    for e in vertex::edges(b, v, None)? {
        let (start, end) = edge::start_end_vertices(b, e)?;
        let ivl = edge::interval(b, e)?;
        let reach = reach + b.edge(e)?.tolerance;
        let Some(curve) = edge::curve(b, e)? else {
            continue;
        };
        for (here, t) in [(start, ivl.min()), (end, ivl.max())] {
            if here == Some(v) && curve.evaluate_point(k, t)?.distance(at) > reach {
                return Ok(false);
            }
        }
        for &eu in &b.edge(e)?.edgeuses {
            let Some(trim) = b.edgeuse(eu)?.uv_trim_curve.as_ref() else {
                continue;
            };
            let Some(f) = edgeuse::p1::face(b, eu)? else {
                continue;
            };
            let Some(surface) = b.face(f)?.surface.as_ref() else {
                continue;
            };
            let domain = trim.natural_interval();
            for (here, t) in [(start, domain.min()), (end, domain.max())] {
                if here != Some(v) {
                    continue;
                }
                let uv = trim.evaluate_point(k, t)?;
                if surface
                    .evaluate_point(k, Point2::new(uv.x, uv.y))?
                    .distance(at)
                    > reach
                {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

/// A vertex's point and tolerance, its edges' tolerances and their other vertices' (which
/// growing an edge's raises), to put back when [`centre_vertex`] does not keep its move. The
/// vertex's cached gaps are cleared on the way back, so they are computed again where it is.
struct Tolerances {
    vertex: VertexId,
    point: Point3,
    vertices: Vec<(VertexId, f64)>,
    edges: Vec<(EdgeId, f64)>,
}

impl Tolerances {
    fn of(b: &Brep, v: VertexId) -> Result<Self> {
        use crate::topology::vertex;

        let mut vertices = vec![(v, b.vertex(v)?.tolerance)];
        let mut edges = Vec::new();
        for e in vertex::edges(b, v, None)? {
            edges.push((e, b.edge(e)?.tolerance));
            if let Some(o) = edge::other_vertex(b, e, Some(v))? {
                vertices.push((o, b.vertex(o)?.tolerance));
            }
        }
        Ok(Self {
            vertex: v,
            point: b.vertex(v)?.point,
            vertices,
            edges,
        })
    }

    fn restore(&self, b: &mut Brep) -> Result<()> {
        use crate::topology::vertex;

        b.vertex_mut(self.vertex)?.point = self.point;
        for &(e, t) in &self.edges {
            b.edge_mut(e)?.tolerance = t;
        }
        for &(v, t) in &self.vertices {
            b.vertex_mut(v)?.tolerance = t;
        }
        for vu in vertex::vertexuses(b, self.vertex)? {
            let u = b.vertexuse_mut(vu)?;
            u.vertex_edge_gap.reset();
            u.vertex_face_gap.reset();
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "wide_vertices_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
