//! Connected face, wire, face-use and shell traversals with caller-owned marks.
//!
//! Upstream: `source/SMLib/inc/SmTopologyTraverser.h`,
//! `source/SMLib/src/SmTopologyTraverser.cpp`.
//!
//! | Rust | Upstream |
//! |------|----------|
//! | [`collect_faces`] | `SmTopologyTraverser::CollectFaces`, `sm_CollectFaces` |
//! | [`collect_wire_edges`] | `SmTopologyTraverser::CollectWireEdges`, `sm_CollectWires` |
//! | [`closure_traversal`], [`faceuse_traversal`] | `ClosureTraversal`, `FaceuseTraversal` |
//! | [`closure_traversal_from_both_sides`] | `ClosureTraversalFromBothSides` (fork tangency-labs/smlib@69c5198, WR-584) |
//! | [`remove_shell`], [`faceuse_shell_replacement`] | `RemoveShell`, `FaceuseShellReplacement` |
//! | [`shell_traversal`], `shell_connectivity` (private) | `ShellTraversal`, `sm_ShellConnectivity` |
//! | `shell_traversal_to_vertices` (crate) | not upstream: `ShellTraversal` ended when the vertices it is asked about are marked |
//! | [`is_inner_shell`] | `IsInnerShell`, `IsOdd` |
//! | [`has_lamina_edge`] | `SmFace::HasLaminaEdge` (CO-PORTED, `topology.face_p3`; re-exported there) |
//! | [`face_edges`] | `SmFace::GetEdges` (CO-PORTED, `topology.face_p4`, default arguments) |
//!
//! Deviations: stateless constructor/destructor become free functions. Marks are
//! [`Marks`] records alongside one B-rep, one slot per arena index of each kind
//! (upstream keeps the record in the object itself), using the kernel context's counters;
//! pointers become typed ids. Null dereferences and `NoMark` on cyclic traversals
//! return errors. Wire recursion becomes explicit continuation frames, in exactly
//! the upstream order (no input-dependent call-stack growth). Outputs remain mutable
//! arrays where early returns preserve optional arrays upstream. Shell ownership
//! moves through `topology::shell` (`transfer_children`, `move_faceuse`: the
//! `Remove` / `PostInsert` statuses that `FaceuseShellReplacement` ignores cannot
//! fail on a consistent B-rep, so an inconsistent one is an error). `IsInnerShell`'s
//! face samples and ray/face intersections (`SmFace::GetPointsInFace`,
//! `SmFace::GlobalLineIntersect`) run on the caller's B-rep, which keeps the UV trim
//! curves they make, as upstream's `const` queries leave them. `IsInnerShell` keeps each target face surface's solve cache for the whole call
//! (upstream's surface keeps its cache across the rays); the port otherwise builds one
//! per intersection, and a failed build is kept too instead of being retried on every
//! ray (the build is deterministic, so a retry fails the same way). (Not upstream)
//! `IsInnerShell` abandons a ray with a counted hit that is a limit root (one crossing of a
//! leaf whose certified pass stopped at its limit, `Solution::limit_root`) and goes to the
//! next sample (its counts reach no check).
//! Existing co-ported accessors are reused.
//! `ClosureTraversalFromBothSides` is not in the pinned upstream: it is the fork's
//! (tangency-labs/smlib@69c5198), used by `SmBrep::TestClosureSplitRegion` in place of
//! `ClosureTraversal` (WR-584). Its `std::unordered_map` side table becomes a vector indexed by face-use
//! arena slot (lookups only, as the fork; no iteration).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use cad_geom::interval::Ivl;

use crate::curve::curve::CurveKind;
use crate::error::topology::TopologyFailure;
use crate::error::{Failure, Result, SolidError, SM_ERR_NULL_POINTER};
use crate::geom::axis2_placement::axes_are_orthonormal;
use crate::geom::context::{MarkLock, MarkType};
use crate::kernel::Kernel;
use crate::math::{Vec3, EFF_ZERO};
use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
use crate::nurbs::crv_deviation::norm_up;
use crate::nurbs::math::{NOW, NOZ};
use crate::query::edge::edge_faces;
use crate::surface::surface::p8::HeldSolveCache;
use crate::surface::surface::SurfaceKind;
use crate::topology::edgeuse::p1 as eu;
use crate::topology::face::p2 as face;
use crate::topology::topology::Topology;
use crate::topology::{
    shell, vertex, vertexuse, Brep, EdgeId, EdgeuseId, EdgeuseOwner, FaceId, FaceuseId, LoopuseId,
    LoopuseStart, ShellId, VertexId, VertexuseId, VertexuseOwner,
};

const OP: &str = "topology::topology_traverser";

/// A topology object carrying a traversal mark, scoped to one B-rep.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Entity {
    /// A face.
    Face(FaceId),
    /// An edge.
    Edge(EdgeId),
    /// A vertex.
    Vertex(VertexId),
    /// A face use.
    Faceuse(FaceuseId),
    /// A vertex use.
    Vertexuse(VertexuseId),
    /// A shell (`SmShell::Mark`, as `SmShell::GetMatedShells` uses it).
    Shell(ShellId),
}

/// Maximum entries kept in compact sparse storage per entity kind inside [`Marks`] before
/// promoting to arena-indexed dense storage.
const MARKS_SPARSE_LIMIT: usize = 32;

/// Per-kind mark storage inside [`Marks`]: small walks stay compact in a structure-of-arrays
/// sparse table (avoiding ~128-byte-per-slot dense resizes up to the arena high-water mark),
/// while larger walks promote once to arena-indexed dense storage for O(1) lookups.
#[derive(Debug, Clone)]
enum MarkTable {
    Sparse {
        keys: Vec<usize>,
        records: Vec<Topology>,
    },
    Dense(Vec<Option<Topology>>),
}

impl Default for MarkTable {
    fn default() -> Self {
        Self::Sparse {
            keys: Vec::new(),
            records: Vec::new(),
        }
    }
}

impl MarkTable {
    #[inline]
    fn get(&self, i: usize) -> Option<&Topology> {
        match self {
            Self::Dense(table) => table.get(i)?.as_ref(),
            Self::Sparse { keys, records } => {
                let pos = keys.iter().position(|&k| k == i)?;
                records.get(pos)
            }
        }
    }

    #[inline]
    fn get_or_insert_mut(&mut self, i: usize) -> Option<&mut Topology> {
        let sparse_pos = match self {
            Self::Dense(table) => {
                if table.len() <= i {
                    let min_len = i.checked_add(1)?;
                    let new_len = min_len.max(table.len().saturating_mul(2));
                    table.resize(new_len, None);
                }
                return Some(table.get_mut(i)?.get_or_insert_with(Topology::default));
            }
            Self::Sparse { keys, .. } => {
                let pos = keys.iter().position(|&k| k == i);
                if pos.is_none() && keys.len() >= MARKS_SPARSE_LIMIT {
                    None
                } else {
                    Some(pos)
                }
            }
        };
        match sparse_pos {
            Some(Some(pos)) => {
                if let Self::Sparse { records, .. } = self {
                    records.get_mut(pos)
                } else {
                    None
                }
            }
            Some(None) => {
                if let Self::Sparse { keys, records } = self {
                    keys.push(i);
                    records.push(Topology::default());
                    records.last_mut()
                } else {
                    None
                }
            }
            None => {
                let mut dense = Vec::new();
                if let Self::Sparse { keys, records } = self {
                    let max_idx = keys.iter().copied().fold(i, usize::max);
                    dense.resize(max_idx.checked_add(1)?, None);
                    for (idx, rec) in std::mem::take(keys)
                        .into_iter()
                        .zip(std::mem::take(records))
                    {
                        if let Some(slot) = dense.get_mut(idx) {
                            *slot = Some(rec);
                        }
                    }
                }
                *self = Self::Dense(dense);
                if let Self::Dense(table) = self {
                    Some(table.get_mut(i)?.get_or_insert_with(Topology::default))
                } else {
                    None
                }
            }
        }
    }
}

/// Topology mark records for one B-rep; retain across calls using the same context.
///
/// Small walks stay compact in a sparse table per entity kind, promoting once to an
/// arena-indexed dense vector when a walk touches more than [`MARKS_SPARSE_LIMIT`] slots.
#[derive(Debug, Clone, Default)]
pub struct Marks([MarkTable; 6]);

/// Mark access shared by face traversal and a production topology record store.
/// Implementations must retain marks across calls under the same kernel context.
pub trait FaceTraversalMarks {
    /// Query the current context's mark on an entity.
    fn is_marked(&self, k: &Kernel, entity: Entity, mark: MarkType) -> bool;
    /// Set the current context's mark on an entity.
    fn mark(&mut self, k: &Kernel, entity: Entity, mark: MarkType);
}

impl FaceTraversalMarks for Marks {
    fn is_marked(&self, k: &Kernel, entity: Entity, mark: MarkType) -> bool {
        Self::is_marked(self, k, entity, mark)
    }
    fn mark(&mut self, k: &Kernel, entity: Entity, mark: MarkType) {
        Self::mark(self, k, entity, mark);
    }
}

impl Marks {
    /// The kind table and arena index of `entity`.
    #[inline]
    fn slot(entity: Entity) -> (usize, usize) {
        match entity {
            Entity::Face(x) => (0, x.index() as usize),
            Entity::Edge(x) => (1, x.index() as usize),
            Entity::Vertex(x) => (2, x.index() as usize),
            Entity::Faceuse(x) => (3, x.index() as usize),
            Entity::Vertexuse(x) => (4, x.index() as usize),
            Entity::Shell(x) => (5, x.index() as usize),
        }
    }

    /// The record of `entity`, made default first if it has none.
    #[inline]
    fn record_mut(&mut self, entity: Entity) -> Option<&mut Topology> {
        let (kind, i) = Self::slot(entity);
        self.0.get_mut(kind)?.get_or_insert_mut(i)
    }

    /// Import the caller's persistent topology record before traversal.
    pub fn set_record(&mut self, entity: Entity, record: Topology) {
        if let Some(r) = self.record_mut(entity) {
            *r = record;
        }
    }

    /// The updated topology record, including marks written before an error.
    #[inline]
    #[must_use]
    pub fn record(&self, entity: Entity) -> Option<&Topology> {
        let (kind, i) = Self::slot(entity);
        self.0.get(kind)?.get(i)
    }

    /// Whether `entity` carries the kernel's current `mark` value.
    #[inline]
    #[must_use]
    pub fn is_marked(&self, k: &Kernel, entity: Entity, mark: MarkType) -> bool {
        match self.record(entity) {
            Some(r) => r.is_marked(&k.context, mark),
            None => k.context.current_mark(mark) == 0,
        }
    }

    /// Set `entity` to the kernel's current `mark` value.
    #[inline]
    pub fn mark(&mut self, k: &Kernel, entity: Entity, mark: MarkType) {
        if let Some(r) = self.record_mut(entity) {
            r.mark(Some(&k.context), mark);
        }
    }
}

// Why each link the traversals follow is the kernel's to keep: a missing one is a defect of
// the B-rep's own bookkeeping, not a fact of the geometry.
const NO_PRIMARY: &str = "the edge has no primary edge use; the kernel gives an edge its edge \
    uses when it makes the edge and keeps one of them as the primary while any remain";
const NO_START: &str = "the edge use has no vertex use; the kernel makes every edge use with the \
    vertex use at its start";
const NO_EDGEUSE_MATE: &str =
    "the edge use has no mate; the kernel makes edge uses in mated pairs and deletes them in pairs";
const NO_VERTEX: &str = "the vertex use names no vertex; the kernel makes a vertex use on its \
    vertex and deletes it when it leaves the vertex";
const NO_RADIAL: &str = "an edge use of a face's loop has no radial neighbour; the kernel links \
    the edge uses round an edge into a closed radial ring";
const NO_RADIAL_FACEUSE: &str = "the radial neighbour of an edge use in a face's loop lies on no \
    face use; the radial ring the kernel builds round an edge of faces holds only edge uses of \
    faces' loops";
const NO_FACE: &str = "the face use names no face; the kernel makes a face's two face uses with \
    the face and never unlinks one from it";
const NO_FACEUSE_MATE: &str =
    "the face use has no mate; the kernel makes a face's two face uses as a mated pair";
const NO_EDGEUSE: &str = "the vertex use is of the edge kind but names no edge use; the kernel \
    sets the kind and the edge use together when it puts a vertex use at an edge use's start";
const NO_LOOP_VERTEXUSE: &str = "a loop use of the face lists a missing vertex use; the kernel \
    makes every edge use of a loop with the vertex use at its start, and a vertex loop with its \
    one vertex use";

/// The link `value` that the traversal follows, or the reviewed defect `why` (one of the
/// reasons above) with upstream's `SM_ERR_NULL_POINTER` (`NER`) when the B-rep lacks it.
#[track_caller]
fn link<T>(value: Option<T>, why: &'static str) -> Result<T> {
    match value {
        Some(value) => Ok(value),
        None => Err(Failure::new(OP, TopologyFailure::Defect { why })
            .with_status(SM_ERR_NULL_POINTER)
            .into_error()),
    }
}

fn check_mark(mark: MarkType) -> Result<()> {
    if mark == MarkType::NoMark {
        return Err(SolidError::invalid_input(
            OP,
            "traversal requires a real mark",
        ));
    }
    Ok(())
}

/// `SmFace::GetEdges(defaults)`: append each loop's unique edges, including repeats
/// between loops ([`crate::topology::face::p4::edges`]).
///
/// # Errors
///
/// Those of [`crate::topology::face::p4::edges`].
pub fn face_edges(b: &Brep, f: FaceId) -> Result<Vec<EdgeId>> {
    crate::topology::face::p4::edges(b, f, None, false, None)
}

fn edge_vertices(b: &Brep, e: EdgeId) -> Result<(VertexId, VertexId)> {
    let primary = link(eu::primary_edgeuse(b, e)?, NO_PRIMARY)?;
    let first = link(b.edgeuse(primary)?.vertexuse, NO_START)?;
    let mate = link(eu::mate(b, primary)?, NO_EDGEUSE_MATE)?;
    let second = link(b.edgeuse(mate)?.vertexuse, NO_START)?;
    Ok((
        link(b.vertexuse(first)?.vertex, NO_VERTEX)?,
        link(b.vertexuse(second)?.vertex, NO_VERTEX)?,
    ))
}

/// Collect unmarked faces across unmarked edges, marking their edges and vertices.
/// A null or marked seed clears only `faces`; otherwise all requested outputs reset.
/// Returns errors for dangling ids, missing links, or a non-progressing `NoMark`.
pub fn collect_faces(
    k: &Kernel,
    b: &Brep,
    marks: &mut impl FaceTraversalMarks,
    start: Option<FaceId>,
    mark: MarkType,
    faces: &mut Vec<FaceId>,
    mut edges: Option<&mut Vec<EdgeId>>,
    mut vertices: Option<&mut Vec<VertexId>>,
) -> Result<()> {
    faces.clear();
    let Some(start) = start else {
        return Ok(());
    };
    b.face(start)?;
    if marks.is_marked(k, Entity::Face(start), mark) {
        return Ok(());
    }
    check_mark(mark)?;
    if let Some(out) = &mut edges {
        out.clear();
    }
    if let Some(out) = &mut vertices {
        out.clear();
    }
    let mut stack = vec![start];
    while let Some(f) = stack.pop() {
        if marks.is_marked(k, Entity::Face(f), mark) {
            continue;
        }
        faces.push(f);
        marks.mark(k, Entity::Face(f), mark);
        for e in face_edges(b, f)? {
            if marks.is_marked(k, Entity::Edge(e), mark) {
                continue;
            }
            if let Some(out) = &mut edges {
                out.push(e);
            }
            marks.mark(k, Entity::Edge(e), mark);
            let (v1, v2) = edge_vertices(b, e)?;
            for v in [v1, v2] {
                if !marks.is_marked(k, Entity::Vertex(v), mark) {
                    if let Some(out) = &mut vertices {
                        out.push(v);
                    }
                }
                marks.mark(k, Entity::Vertex(v), mark);
            }
            for neighbor in edge_faces(b, e)? {
                if !marks.is_marked(k, Entity::Face(neighbor), mark) && !stack.contains(&neighbor) {
                    stack.push(neighbor);
                }
            }
        }
    }
    Ok(())
}

/// Collect connected wire edges in upstream depth-first order. Clears `edges`;
/// appends to optional `vertices` (including when the seed is null).
/// Returns errors for dangling ids, missing links, or `NoMark`.
pub fn collect_wire_edges(
    k: &Kernel,
    b: &Brep,
    marks: &mut Marks,
    start: Option<EdgeId>,
    mark: MarkType,
    edges: &mut Vec<EdgeId>,
    mut vertices: Option<&mut Vec<VertexId>>,
) -> Result<()> {
    enum Work {
        Edge(EdgeId),
        Vertex(VertexId, EdgeId),
    }
    edges.clear();
    let Some(start) = start else {
        return Ok(());
    };
    check_mark(mark)?;
    let mut stack = vec![Work::Edge(start)];
    while let Some(work) = stack.pop() {
        match work {
            Work::Edge(e) => {
                if marks.is_marked(k, Entity::Edge(e), mark) || !vertexuse::edge_is_wire(b, e)? {
                    continue;
                }
                edges.push(e);
                marks.mark(k, Entity::Edge(e), mark);
                let (v1, v2) = edge_vertices(b, e)?;
                stack.push(Work::Vertex(v2, e));
                stack.push(Work::Vertex(v1, e));
            }
            Work::Vertex(v, e) => {
                if marks.is_marked(k, Entity::Vertex(v), mark) || !vertex::is_wire_vertex(b, v)? {
                    continue;
                }
                if let Some(out) = &mut vertices {
                    out.push(v);
                }
                marks.mark(k, Entity::Vertex(v), mark);
                for neighbor in vertex::edges(b, v, None)?.into_iter().rev() {
                    if neighbor != e {
                        stack.push(Work::Edge(neighbor));
                    }
                }
            }
        }
    }
    Ok(())
}

/// Walks the edge uses of `lu` in CCW order without allocating, stopping early when
/// `visit` returns `Ok(false)`. Mirrors `loopuse::ccw_walk`'s cycle guard and errors.
fn for_each_loopuse_edgeuse(
    b: &Brep,
    lu: LoopuseId,
    mut visit: impl FnMut(EdgeuseId) -> Result<bool>,
) -> Result<()> {
    let start = match b.loopuse(lu)?.start {
        LoopuseStart::Edgeuse(Some(eu)) => eu,
        LoopuseStart::Edgeuse(None) | LoopuseStart::Vertexuse(_) | LoopuseStart::Unknown => {
            return Ok(());
        }
    };
    let limit = b.edgeuses().len();
    let mut visited = 0usize;
    let mut eu = Some(start);
    while let Some(cur) = eu {
        if visited > limit {
            return Err(SolidError::invalid_input(
                "topology::loopuse",
                "loop use CCW chain does not close",
            ));
        }
        visited += 1;
        if !visit(cur)? {
            return Ok(());
        }
        eu = b.edgeuse(cur)?.ccw;
        if eu == Some(start) {
            break;
        }
    }
    Ok(())
}

/// Walks the vertex uses of `lu` without allocating, stopping early when `visit` returns
/// `Ok(false)`. Mirrors `loopuse::vertexuses(b, lu, None)`.
fn for_each_loopuse_vertexuse(
    b: &Brep,
    lu: LoopuseId,
    mut visit: impl FnMut(Option<VertexuseId>) -> Result<bool>,
) -> Result<()> {
    match b.loopuse(lu)?.start {
        LoopuseStart::Vertexuse(vu) => {
            let _ = visit(vu)?;
            Ok(())
        }
        LoopuseStart::Edgeuse(Some(_)) => {
            for_each_loopuse_edgeuse(b, lu, |cur| visit(b.edgeuse(cur)?.vertexuse))
        }
        LoopuseStart::Edgeuse(None) | LoopuseStart::Unknown => Ok(()),
    }
}

/// Traverse radial face-use connections. The mark is not incremented.
/// Without `faceuses`, stop before marking the first mate of the seed.
/// Returns whether the shell is closed, or a missing-link/id/`NoMark` error.
pub fn faceuse_traversal(
    k: &Kernel,
    b: &Brep,
    marks: &mut Marks,
    start: FaceuseId,
    mark: MarkType,
    mut faceuses: Option<&mut Vec<FaceuseId>>,
) -> Result<bool> {
    check_mark(mark)?;
    if let Some(out) = &mut faceuses {
        out.clear();
    }
    let mut closed = true;
    let mut stack = vec![start];
    while let Some(fu) = stack.pop() {
        if marks.is_marked(k, Entity::Faceuse(fu), mark) {
            continue;
        }
        if b.faceuse(fu)?.mate == Some(start) {
            closed = false;
            if faceuses.is_none() {
                return Ok(false);
            }
        }
        if let Some(out) = &mut faceuses {
            out.push(fu);
        }
        marks.mark(k, Entity::Faceuse(fu), mark);
        for &lu in &b.faceuse(fu)?.loopuses {
            for_each_loopuse_edgeuse(b, lu, |edgeuse| {
                let radial = link(eu::radial(b, edgeuse)?, NO_RADIAL)?;
                let neighbor = link(eu::faceuse(b, radial)?, NO_RADIAL_FACEUSE)?;
                if !marks.is_marked(k, Entity::Faceuse(neighbor), mark) {
                    stack.push(neighbor);
                }
                Ok(true)
            })?;
        }
    }
    Ok(closed)
}

/// `SmFace::HasLaminaEdge` (CO-PORTED from `topology.face_p3`): whether any edge of the
/// face is lamina.
///
/// Streams loop uses without allocating an intermediate edge vector and alternates from the
/// back and front of the face use's loop list so sequential gluing in either direction finds
/// an unglued lamina loop in O(1).
///
/// # Errors
///
/// Those of [`face_edges`] and the lamina test.
pub fn has_lamina_edge(b: &Brep, f: FaceId) -> Result<bool> {
    let Some(fu) = b.face(f)?.faceuse else {
        return Ok(false);
    };
    let loopuses = &b.faceuse(fu)?.loopuses;
    let mut lo = 0usize;
    let mut hi = loopuses.len();
    let mut from_back = true;
    let mut found = false;
    while lo < hi {
        let lu = if from_back {
            hi -= 1;
            loopuses.get(hi).copied()
        } else {
            let item = loopuses.get(lo).copied();
            lo += 1;
            item
        };
        from_back = !from_back;
        let Some(lu) = lu else {
            continue;
        };
        for_each_loopuse_edgeuse(b, lu, |edgeuse| {
            let e = b.edgeuse(edgeuse)?.edge.ok_or_else(|| {
                SolidError::invalid_input("topology::face::p4", "GetEdges: edge use without edge")
            })?;
            if !found && eu::edge_is_lamina(b, e)? {
                found = true;
            }
            Ok(true)
        })?;
    }
    Ok(found)
}

/// Check lamina edges before advancing the mark and traversing the face uses.
/// Returns false immediately for a lamina edge, without advancing the mark.
/// Errors propagate from topology access and the mark lock.
pub fn closure_traversal(
    k: &mut Kernel,
    b: &Brep,
    marks: &mut Marks,
    start: FaceuseId,
    lock: &MarkLock,
    mut faceuses: Option<&mut Vec<FaceuseId>>,
) -> Result<bool> {
    if let Some(out) = &mut faceuses {
        out.clear();
    }
    let f = link(b.faceuse(start)?.face, NO_FACE)?;
    if has_lamina_edge(b, f)? {
        return Ok(false);
    }
    lock.new_mark(std::slice::from_mut(&mut k.context))?;
    faceuse_traversal(k, b, marks, start, lock.mark_type(), faceuses)
}

/// `ClosureTraversalFromBothSides` (fork tangency-labs/smlib@69c5198, WR-584):
/// [`closure_traversal`]'s answer, found by two breadth-first searches through edge-use
/// radials, one from `start` and one from its mate, expanding one face use of each in
/// turn. The searches meet (the mate is reachable: not closed) or one side runs out
/// first (closed). Visits at most twice the face uses on the smaller side; marks
/// nothing and claims no mark. A face with a lamina edge is not closed. Not the fork:
/// a missing radial or radial face use on an edge use the search expands fails, as in
/// [`closure_traversal`]'s walk, where the fork skips it and could report a broken
/// shell closed. In `TestClosureSplitRegion` the search runs before anything is added.
///
/// # Errors
///
/// A missing face or mate (`NER` upstream), a missing radial or radial face use on an
/// expanded edge use, dangling ids, or those of the lamina test.
pub fn closure_traversal_from_both_sides(b: &Brep, start: FaceuseId) -> Result<bool> {
    // A face with any lamina edges is not closed (as ClosureTraversal).
    let f = link(b.faceuse(start)?.face, NO_FACE)?;
    if has_lamina_edge(b, f)? {
        return Ok(false);
    }
    let mate = link(b.faceuse(start)?.mate, NO_FACEUSE_MATE)?;

    // the side (0 = from the face use, 1 = from its mate) each visited face use was
    // reached from, by arena slot
    let mut side: Vec<Option<usize>> = Vec::new();
    let set_side = |side: &mut Vec<Option<usize>>, fu: FaceuseId, k: usize| {
        let i = fu.index() as usize;
        if side.len() <= i {
            side.resize(i + 1, None);
        }
        if let Some(slot) = side.get_mut(i) {
            *slot = Some(k);
        }
    };
    set_side(&mut side, start, 0);
    set_side(&mut side, mate, 1);

    // a breadth-first queue per side: the face uses still to expand are [head[k], len)
    let mut queue: [Vec<FaceuseId>; 2] = [vec![start], vec![mate]];
    let mut head = [0usize; 2];

    loop {
        for k in 0..2 {
            let (Some(q), Some(h)) = (queue.get(k), head.get_mut(k)) else {
                return Err(SolidError::invalid_input(OP, "closure search side"));
            };
            // this side has nothing left: its component does not hold the other start
            let Some(&fu) = q.get(*h) else {
                return Ok(true);
            };
            *h += 1;

            // for every faceuse->loopuse->edgeuse: the edgeuse's radial neighbour's faceuse
            let mut found = Vec::new();
            let mut met = false;
            for &lu in &b.faceuse(fu)?.loopuses {
                for_each_loopuse_edgeuse(b, lu, |edgeuse| {
                    // a missing link fails, as in faceuse_traversal (the fork skips it)
                    let radial = link(eu::radial(b, edgeuse)?, NO_RADIAL)?;
                    let neighbor = link(eu::faceuse(b, radial)?, NO_RADIAL_FACEUSE)?;
                    match side.get(neighbor.index() as usize).copied().flatten() {
                        None => {
                            set_side(&mut side, neighbor, k);
                            found.push(neighbor);
                        }
                        // the two searches meet: the mate is reachable, the shell is open
                        Some(other) if other != k => {
                            met = true;
                            return Ok(false);
                        }
                        Some(_) => {}
                    }
                    Ok(true)
                })?;
                if met {
                    return Ok(false);
                }
            }
            if let Some(q) = queue.get_mut(k) {
                q.extend(found);
            }
        }
    }
}

/// Transfer a shell's children to its replacement (`RemoveShell`: `SER` on
/// `SmShell::TransferChildrenTo` with no wire-edge list).
///
/// # Errors
/// Those of [`shell::transfer_children`].
pub fn remove_shell(k: &mut Kernel, b: &mut Brep, remove: ShellId, replace: ShellId) -> Result<()> {
    shell::transfer_children(k, b, remove, replace, None)
}

/// Traverse connected face uses, then move each to `new_shell` in visit order
/// (`Remove` / `PostInsert`, statuses ignored upstream; [`shell::move_faceuse`]).
pub fn faceuse_shell_replacement(
    k: &mut Kernel,
    b: &mut Brep,
    marks: &mut Marks,
    start: FaceuseId,
    new_shell: ShellId,
    replaced: &mut Vec<FaceuseId>,
    lock: &MarkLock,
) -> Result<()> {
    lock.new_mark(std::slice::from_mut(&mut k.context))?;
    faceuse_traversal(k, b, marks, start, lock.mark_type(), Some(replaced))?;
    shell::move_faceuses_to_shell(b, replaced, new_shell)?;
    Ok(())
}

/// Not upstream (#6478): which of `asked` the shell joins to the vertex use `start`, taken out
/// of `asked` and marked (with the vertex uses, vertices and faces joined to `start` that the
/// walk reached). The walk grows from `start` and from each asked vertex at once, a step of
/// each in turn, along the links [`shell_connectivity`] follows, and joins two walks
/// (union-find) where one reaches what the other holds. It ends when every asked vertex is in
/// `start`'s walk, or when `start`'s walk has nothing left to reach: the vertices left asked
/// are then the ones the shell no longer joins to `start`, as a walk from `start` alone finds.
///
/// A walk from `start` alone reaches a vertex across the shell only after everything nearer:
/// after a blend deletes a face beside a hole of a plate, the hole's wall is joined to the
/// plate's top only through its far side, so each face delete walked the plate's other holes
/// first, and a blend around many holes was quadratic in them. Growing from both sides, the
/// walks meet near the deleted face. A face's loop uses are taken one at a time, the next
/// when its walk has nothing else, so a face with many loops is crossed only as far as
/// needed.
///
/// It answers only when it can read every link it meets. At the first it cannot, it returns
/// false before it marks anything or takes anything out of `asked`, and the caller walks from
/// `start` alone, as before: that walk reports the broken link, or answers without reaching
/// it. A walk from an asked vertex stopped there would still hold what it had reached, and
/// `start`'s walk, meeting that, would only join it and not walk past it, so an asked vertex
/// joined to `start` only that way would be left out and the face delete would split the
/// shell where the walk from `start` reports the broken link. Pinned by
/// `a_broken_link_beside_an_asked_vertex_leaves_the_answer_to_the_walk_from_the_start`.
///
/// An asked vertex the body does not hold gets no walk: no link leads to it, so it stays
/// asked, as the walk from `start` leaves it.
fn shell_meeting_walk(
    k: &Kernel,
    b: &Brep,
    marks: &mut (impl FaceTraversalMarks + ?Sized),
    start: VertexuseId,
    shell: ShellId,
    mark: MarkType,
    asked: &mut BTreeSet<VertexId>,
) -> bool {
    let mut meet = Meeting::default();
    meet.add_walk();
    meet.reach_vertexuse(0, start);
    // the start's own use first, so a start asked about is answered by its first face
    if meet.step(k, b, shell, 0).is_err() {
        return false;
    }
    for &v in asked.iter() {
        if meet.vertices.contains_key(&v) || b.vertex(v).is_err() {
            continue;
        }
        let w = meet.add_walk();
        if meet.reach_vertex(b, shell, w, v).is_err() {
            return false;
        }
    }
    meet.count_asked(asked);
    k.work_counters.add_meeting_target_reads(asked.len());
    let mut turns: VecDeque<usize> = (0..meet.walks.len()).collect();
    while !meet.all_joined(asked.len()) {
        let Some(w) = turns.pop_front() else { break };
        if meet.step(k, b, shell, w).is_err() {
            return false;
        }
        if meet.walks.get(w).is_some_and(|x| !x.done()) {
            turns.push_back(w);
        } else if !turns.iter().any(|&t| meet.root(t) == meet.root(0)) {
            // `start`'s walk has reached everything joined to it
            break;
        }
    }
    let joined = meet.root(0);
    for (&vu, &w) in &meet.vertexuses {
        if meet.root(w) == joined {
            marks.mark(k, Entity::Vertexuse(vu), mark);
        }
    }
    for (&v, &w) in &meet.vertices {
        if meet.root(w) == joined {
            marks.mark(k, Entity::Vertex(v), mark);
            asked.remove(&v);
        }
    }
    for (&f, &w) in &meet.faces {
        if meet.root(w) == joined {
            marks.mark(k, Entity::Face(f), mark);
        }
    }
    true
}

/// One walk of [`shell_meeting_walk`]: the vertex uses it has to take, then the loop uses
/// still to take of the faces it reached (a face use and the index of its next loop use).
#[derive(Default)]
struct Walk {
    vertexuses: VecDeque<VertexuseId>,
    loops: VecDeque<(FaceuseId, usize)>,
}

impl Walk {
    fn done(&self) -> bool {
        self.vertexuses.is_empty() && self.loops.is_empty()
    }
}

/// The walks of [`shell_meeting_walk`], which walk holds each vertex use, vertex and face it
/// reached, and the union-find of the walks that met.
#[derive(Default)]
struct Meeting {
    walks: Vec<Walk>,
    parent: Vec<usize>,
    /// For each walk that roots its set, the asked vertices held by the walks of that set
    /// (`count_asked`, then moved to the root by each `join`): whether all are joined to
    /// `start` is one read, not a scan of them on every turn.
    asked_in: Vec<usize>,
    vertexuses: BTreeMap<VertexuseId, usize>,
    vertices: BTreeMap<VertexId, usize>,
    faces: BTreeMap<FaceId, usize>,
}

impl Meeting {
    fn add_walk(&mut self) -> usize {
        let w = self.walks.len();
        self.walks.push(Walk::default());
        self.parent.push(w);
        self.asked_in.push(0);
        w
    }

    fn root(&self, mut w: usize) -> usize {
        while let Some(&p) = self.parent.get(w) {
            if p == w {
                break;
            }
            w = p;
        }
        w
    }

    fn join(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.root(a), self.root(b));
        // the lower walk stays the root, so `start`'s walk (0) roots every walk it met
        let (keep, moved) = if ra <= rb { (ra, rb) } else { (rb, ra) };
        if ra == rb {
            return;
        }
        if let Some(p) = self.parent.get_mut(moved) {
            *p = keep;
        }
        let moved_asked = self.asked_in.get_mut(moved).map_or(0, std::mem::take);
        if let Some(n) = self.asked_in.get_mut(keep) {
            *n += moved_asked;
        }
    }

    /// Counts each asked vertex against the root of the walk that holds it (each is held by
    /// one walk once the walks from them are made, and stays with it).
    fn count_asked(&mut self, asked: &BTreeSet<VertexId>) {
        for v in asked {
            if let Some(&w) = self.vertices.get(v) {
                let root = self.root(w);
                if let Some(n) = self.asked_in.get_mut(root) {
                    *n += 1;
                }
            }
        }
    }

    /// Whether the `asked` vertices counted by `count_asked` are all in `start`'s set.
    fn all_joined(&self, asked: usize) -> bool {
        self.asked_in.get(self.root(0)).is_some_and(|&n| n == asked)
    }

    fn reach_vertexuse(&mut self, w: usize, vu: VertexuseId) {
        if let Some(&held) = self.vertexuses.get(&vu) {
            self.join(held, w);
            return;
        }
        self.vertexuses.insert(vu, w);
        if let Some(walk) = self.walks.get_mut(w) {
            walk.vertexuses.push_back(vu);
        }
    }

    fn reach_vertex(&mut self, b: &Brep, shell: ShellId, w: usize, v: VertexId) -> Result<()> {
        if let Some(&held) = self.vertices.get(&v) {
            self.join(held, w);
            return Ok(());
        }
        self.vertices.insert(v, w);
        for next in vertex::vertexuses(b, v)? {
            if vertexuse::shell(b, next)? == Some(shell) {
                self.reach_vertexuse(w, next);
            }
        }
        Ok(())
    }

    fn reach_face(&mut self, k: &Kernel, w: usize, f: FaceId, fu: FaceuseId) {
        if let Some(&held) = self.faces.get(&f) {
            self.join(held, w);
            return;
        }
        self.faces.insert(f, w);
        k.work_counters.add_shell_traversal_face();
        if let Some(walk) = self.walks.get_mut(w) {
            walk.loops.push_back((fu, 0));
        }
    }

    /// One step of walk `w`: its next vertex use (its mate across its edge, its face, its
    /// vertex's other uses), or else the next loop use of a face it reached.
    fn step(&mut self, k: &Kernel, b: &Brep, shell: ShellId, w: usize) -> Result<()> {
        let Some(walk) = self.walks.get_mut(w) else {
            return Ok(());
        };
        let Some(vu) = walk.vertexuses.pop_front() else {
            let Some((fu, i)) = walk.loops.pop_front() else {
                return Ok(());
            };
            let loops = &b.faceuse(fu)?.loopuses;
            let Some(&lu) = loops.get(i) else {
                return Ok(());
            };
            if i + 1 < loops.len() {
                walk.loops.push_front((fu, i + 1));
            }
            for next in face::loopuse_vertexuses(b, lu)? {
                let next = link(next, NO_LOOP_VERTEXUSE)?;
                if vertexuse::shell(b, next)? == Some(shell) {
                    self.reach_vertexuse(w, next);
                }
            }
            return Ok(());
        };
        let fu = if vertexuse::is_edge_vertexuse(b, vu)? {
            let e = link(vertexuse::edgeuse(b, vu)?, NO_EDGEUSE)?;
            let mate = link(eu::mate(b, e)?, NO_EDGEUSE_MATE)?;
            if eu::shell(b, mate)? == Some(shell) {
                let mate_vu = link(b.edgeuse(mate)?.vertexuse, NO_START)?;
                self.reach_vertexuse(w, mate_vu);
            }
            if eu::is_loop_edgeuse(b, e)? {
                vertexuse::faceuse(b, vu)?
            } else {
                None
            }
        } else if vertexuse::is_loop_vertexuse(b, vu)? {
            vertexuse::faceuse(b, vu)?
        } else {
            None
        };
        if let Some(fu) = fu {
            let f = link(b.faceuse(fu)?.face, NO_FACE)?;
            self.reach_face(k, w, f, fu);
        }
        let v = link(b.vertexuse(vu)?.vertex, NO_VERTEX)?;
        self.reach_vertex(b, shell, w, v)
    }
}

/// `sm_ShellConnectivity`: marks, depth first, every vertex use, vertex, face use and
/// face that `shell` joins to `start`. Not upstream: each vertex of `asked` is taken
/// out as it is marked, and the walk ends when that takes out the last of them. With
/// none asked it covers everything joined to `start`.
///
/// Not upstream: with vertices asked, the walk goes breadth first, so the vertices near
/// `start` are marked before the far side of the shell. Which of `asked` the walk
/// reaches does not depend on the order, and nothing else is read from such a walk, but
/// depth first it often crossed most of a large shell to reach a vertex one face away:
/// deleting the faces inside a union of a body of 10,000 faces walked it again for each
/// face. With none asked the order is upstream's, which the lists of edge and face
/// uses it fills keep.
fn shell_connectivity<M: FaceTraversalMarks + ?Sized>(
    k: &Kernel,
    b: &Brep,
    marks: &mut M,
    start: VertexuseId,
    shell: ShellId,
    mark: MarkType,
    edgeuses: &mut Option<&mut Vec<EdgeuseId>>,
    faceuses: &mut Option<&mut Vec<FaceuseId>>,
    asked: &mut BTreeSet<VertexId>,
) -> Result<()> {
    marks.mark(k, Entity::Vertexuse(start), mark);
    let breadth_first = !asked.is_empty();
    let mut stack = VecDeque::from([start]);
    // For early-exit vertex-reachability walks (`breadth_first`), expand the current
    // vertex use's own loop immediately and defer a multi-loop face's other loops until
    // the immediate edge/vertex/own-loop frontier drains. This avoids scanning hundreds of
    // unrelated inner hole loops on a perforated face when all `asked` vertices sit on
    // the same local loop, while preserving exact reachability over the full shell.
    let mut deferred_faces: VecDeque<FaceuseId> = VecDeque::new();
    let mut expanded_loops: BTreeSet<LoopuseId> = BTreeSet::new();
    let push_loop_vertexuses =
        |lu: LoopuseId, marks: &mut M, stack: &mut VecDeque<VertexuseId>| -> Result<()> {
            for_each_loopuse_vertexuse(b, lu, |next| {
                let next = link(next, NO_LOOP_VERTEXUSE)?;
                if !marks.is_marked(k, Entity::Vertexuse(next), mark)
                    && vertexuse::shell(b, next)? == Some(shell)
                {
                    marks.mark(k, Entity::Vertexuse(next), mark);
                    stack.push_back(next);
                }
                Ok(true)
            })
        };
    loop {
        let Some(vu) = (if breadth_first {
            stack.pop_front()
        } else {
            stack.pop_back()
        }) else {
            if let Some(fu) = deferred_faces.pop_front() {
                for &lu in &b.faceuse(fu)?.loopuses {
                    if expanded_loops.insert(lu) {
                        push_loop_vertexuses(lu, marks, &mut stack)?;
                    }
                }
                continue;
            }
            break;
        };
        let mut propagate = Vec::new();
        let mut own_lu: Option<LoopuseId> = None;
        let fu = if vertexuse::is_edge_vertexuse(b, vu)? {
            let e = link(vertexuse::edgeuse(b, vu)?, NO_EDGEUSE)?;
            if let Some(out) = edgeuses {
                out.push(e);
            }
            let mate = link(eu::mate(b, e)?, NO_EDGEUSE_MATE)?;
            if eu::shell(b, mate)? == Some(shell) {
                let mate_vu = link(b.edgeuse(mate)?.vertexuse, NO_START)?;
                if !marks.is_marked(k, Entity::Vertexuse(mate_vu), mark) {
                    marks.mark(k, Entity::Vertexuse(mate_vu), mark);
                    stack.push_back(mate_vu);
                }
            }
            if let EdgeuseOwner::Loopuse(lu) = b.edgeuse(e)?.owner {
                own_lu = lu;
                vertexuse::faceuse(b, vu)?
            } else {
                None
            }
        } else if let VertexuseOwner::Loopuse(lu) = b.vertexuse(vu)?.owner {
            own_lu = lu;
            vertexuse::faceuse(b, vu)?
        } else {
            None
        };
        if let Some(fu) = fu {
            if !marks.is_marked(k, Entity::Faceuse(fu), mark) {
                marks.mark(k, Entity::Faceuse(fu), mark);
                if let Some(out) = faceuses {
                    out.push(fu);
                }
            }
            let f = link(b.faceuse(fu)?.face, NO_FACE)?;
            if !marks.is_marked(k, Entity::Face(f), mark) {
                marks.mark(k, Entity::Face(f), mark);
                k.work_counters.add_shell_traversal_face();
                propagate.push(fu);
            }
        }
        let v = link(b.vertexuse(vu)?.vertex, NO_VERTEX)?;
        if !marks.is_marked(k, Entity::Vertex(v), mark) {
            marks.mark(k, Entity::Vertex(v), mark);
            if asked.remove(&v) && asked.is_empty() {
                return Ok(());
            }
            for &next in &b.vertex(v)?.vertexuses {
                if !marks.is_marked(k, Entity::Vertexuse(next), mark)
                    && vertexuse::shell(b, next)? == Some(shell)
                {
                    marks.mark(k, Entity::Vertexuse(next), mark);
                    stack.push_back(next);
                }
            }
        }
        if breadth_first {
            if let Some(lu) = own_lu {
                if expanded_loops.insert(lu) {
                    push_loop_vertexuses(lu, marks, &mut stack)?;
                }
            }
            for fu in propagate {
                let loopuses = &b.faceuse(fu)?.loopuses;
                if loopuses.len() == 1 {
                    if let Some(&lu) = loopuses.first() {
                        if expanded_loops.insert(lu) {
                            push_loop_vertexuses(lu, marks, &mut stack)?;
                        }
                    }
                } else if !loopuses.is_empty() {
                    deferred_faces.push_back(fu);
                }
            }
        } else {
            for fu in propagate {
                for &lu in &b.faceuse(fu)?.loopuses {
                    push_loop_vertexuses(lu, marks, &mut stack)?;
                }
            }
        }
    }
    Ok(())
}

/// Outcome of bidirectional connectivity check between two vertices in a shell after
/// removing a wire edge between them (not upstream; indexed-mark deletion path only).
pub(crate) enum WireSplitCheck {
    /// `v1` and `v2` remain connected in `shell`.
    Connected,
    /// `v1` and `v2` are disconnected in `shell`.
    Split {
        /// Whether `v1`'s component was completely traversed (as opposed to `v2`'s finishing first).
        v1_exhausted: bool,
        /// Whether `v1`'s explored portion visited any face use.
        v1_has_faceuse: bool,
        /// First edge use encountered on `v1`'s side, if any.
        v1_first_edgeuse: Option<EdgeuseId>,
    },
    /// Either `v1` or `v2` has no vertex use in `shell`; caller runs the standard walk.
    Fallback,
}

/// Bidirectional BFS connectivity test for [`crate::topology::brep::p4::delete_edge`]'s
/// wire branch (not upstream). Alternates steps from `v1` and `v2` inside `shell`, stopping
/// immediately when the two frontiers meet (`Connected`) or when either side exhausts its
/// connected component (`Split`), avoiding whole-shell traversals on large shells.
///
/// # Errors
/// Those of [`shell_traversal`].
pub(crate) fn shell_wire_split_check(
    k: &mut Kernel,
    b: &Brep,
    v1: VertexId,
    v2: VertexId,
    shell: ShellId,
    lock: &MarkLock,
) -> Result<WireSplitCheck> {
    lock.new_mark(std::slice::from_mut(&mut k.context))?;
    check_mark(lock.mark_type())?;

    let mut start1 = None;
    for &vu in &b.vertex(v1)?.vertexuses {
        if vertexuse::shell(b, vu)? == Some(shell) {
            start1 = Some(vu);
            break;
        }
    }
    let mut start2 = None;
    for &vu in &b.vertex(v2)?.vertexuses {
        if vertexuse::shell(b, vu)? == Some(shell) {
            start2 = Some(vu);
            break;
        }
    }
    let (Some(start1), Some(start2)) = (start1, start2) else {
        return Ok(WireSplitCheck::Fallback);
    };
    if start1 == start2 {
        return Ok(WireSplitCheck::Connected);
    }

    let mut queues = [VecDeque::from([start1]), VecDeque::from([start2])];
    let mut seen_vu = [BTreeSet::from([start1]), BTreeSet::from([start2])];
    let mut seen_v: [BTreeSet<VertexId>; 2] = [BTreeSet::new(), BTreeSet::new()];
    let mut seen_f: [BTreeSet<FaceId>; 2] = [BTreeSet::new(), BTreeSet::new()];
    let mut v1_has_faceuse = false;
    let mut v1_first_edgeuse: Option<EdgeuseId> = None;

    let mut side = 0usize;
    loop {
        let Some(vu) = queues.get_mut(side).and_then(VecDeque::pop_front) else {
            return Ok(WireSplitCheck::Split {
                v1_exhausted: side == 0,
                v1_has_faceuse,
                v1_first_edgeuse,
            });
        };
        let other = 1 - side;
        let mut propagate = Vec::new();
        let fu = if vertexuse::is_edge_vertexuse(b, vu)? {
            let e = link(vertexuse::edgeuse(b, vu)?, NO_EDGEUSE)?;
            if side == 0 && v1_first_edgeuse.is_none() {
                v1_first_edgeuse = Some(e);
            }
            let mate = link(eu::mate(b, e)?, NO_EDGEUSE_MATE)?;
            if eu::shell(b, mate)? == Some(shell) {
                let mate_vu = link(b.edgeuse(mate)?.vertexuse, NO_START)?;
                if seen_vu.get(other).is_some_and(|s| s.contains(&mate_vu)) {
                    return Ok(WireSplitCheck::Connected);
                }
                if seen_vu.get_mut(side).is_some_and(|s| s.insert(mate_vu)) {
                    if let Some(q) = queues.get_mut(side) {
                        q.push_back(mate_vu);
                    }
                }
            }
            if eu::is_loop_edgeuse(b, e)? {
                vertexuse::faceuse(b, vu)?
            } else {
                None
            }
        } else if vertexuse::is_loop_vertexuse(b, vu)? {
            vertexuse::faceuse(b, vu)?
        } else {
            None
        };
        if let Some(fu) = fu {
            if side == 0 {
                v1_has_faceuse = true;
            }
            let f = link(b.faceuse(fu)?.face, NO_FACE)?;
            if seen_f.get_mut(side).is_some_and(|s| s.insert(f)) {
                k.work_counters.add_shell_traversal_face();
                propagate.push(fu);
            }
        }
        let v = link(b.vertexuse(vu)?.vertex, NO_VERTEX)?;
        if seen_v.get(other).is_some_and(|s| s.contains(&v)) {
            return Ok(WireSplitCheck::Connected);
        }
        if seen_v.get_mut(side).is_some_and(|s| s.insert(v)) {
            for &next in &b.vertex(v)?.vertexuses {
                if seen_vu.get(other).is_some_and(|s| s.contains(&next)) {
                    return Ok(WireSplitCheck::Connected);
                }
                if !seen_vu.get(side).is_some_and(|s| s.contains(&next))
                    && vertexuse::shell(b, next)? == Some(shell)
                {
                    if let Some(s) = seen_vu.get_mut(side) {
                        s.insert(next);
                    }
                    if let Some(q) = queues.get_mut(side) {
                        q.push_back(next);
                    }
                }
            }
        }
        for fu in propagate {
            let mut connected = false;
            for &lu in &b.faceuse(fu)?.loopuses {
                for_each_loopuse_vertexuse(b, lu, |next| {
                    let next = link(next, NO_LOOP_VERTEXUSE)?;
                    if seen_vu.get(other).is_some_and(|s| s.contains(&next)) {
                        connected = true;
                        return Ok(false);
                    }
                    if !seen_vu.get(side).is_some_and(|s| s.contains(&next))
                        && vertexuse::shell(b, next)? == Some(shell)
                    {
                        if let Some(s) = seen_vu.get_mut(side) {
                            s.insert(next);
                        }
                        if let Some(q) = queues.get_mut(side) {
                            q.push_back(next);
                        }
                    }
                    Ok(true)
                })?;
                if connected {
                    return Ok(WireSplitCheck::Connected);
                }
            }
        }
        side = other;
    }
}

/// Advance the mark and traverse shell connectivity through the first vertex use
/// attached to `shell`. Clears optional outputs even when no seed use matches.
/// Errors propagate from topology access or the mark lock.
pub fn shell_traversal(
    k: &mut Kernel,
    b: &Brep,
    marks: &mut Marks,
    start: VertexId,
    shell: ShellId,
    edgeuses: Option<&mut Vec<EdgeuseId>>,
    faceuses: Option<&mut Vec<FaceuseId>>,
    lock: &MarkLock,
) -> Result<()> {
    shell_traversal_with_marks(k, b, marks, start, shell, edgeuses, faceuses, lock)
}

/// Traverse shell connectivity through borrowed retained topology marks.
///
/// # Errors
/// Those of [`shell_traversal`]; successful mark writes remain on failure.
#[allow(clippy::too_many_arguments)]
pub fn shell_traversal_with_marks(
    k: &mut Kernel,
    b: &Brep,
    marks: &mut (impl FaceTraversalMarks + ?Sized),
    start: VertexId,
    shell: ShellId,
    edgeuses: Option<&mut Vec<EdgeuseId>>,
    faceuses: Option<&mut Vec<FaceuseId>>,
    lock: &MarkLock,
) -> Result<()> {
    let mut all = BTreeSet::new();
    shell_walk(
        k, b, marks, start, shell, edgeuses, faceuses, lock, &mut all,
    )
}

/// [`shell_traversal_with_marks`] for a caller that asks only which of the vertices
/// `asked` the shell still joins to `start` (not upstream). The mark advances once and
/// the walk marks in the same order, but it ends as it marks the last vertex of `asked`.
/// Each of them is taken out of `asked` as it is marked: those left were not reached,
/// and the walk then covered everything joined to `start`, as it does with none asked.
/// The marks of a walk cut short answer for `asked` and nothing else.
///
/// # Errors
/// Those of [`shell_traversal`], as far as the walk goes.
pub(crate) fn shell_traversal_to_vertices(
    k: &mut Kernel,
    b: &Brep,
    marks: &mut (impl FaceTraversalMarks + ?Sized),
    start: VertexId,
    shell: ShellId,
    asked: &mut BTreeSet<VertexId>,
    lock: &MarkLock,
) -> Result<()> {
    shell_walk(k, b, marks, start, shell, None, None, lock, asked)
}

/// `ShellTraversal`, ending early for `asked` as [`shell_connectivity`] does.
fn shell_walk(
    k: &mut Kernel,
    b: &Brep,
    marks: &mut (impl FaceTraversalMarks + ?Sized),
    start: VertexId,
    shell: ShellId,
    mut edgeuses: Option<&mut Vec<EdgeuseId>>,
    mut faceuses: Option<&mut Vec<FaceuseId>>,
    lock: &MarkLock,
    asked: &mut BTreeSet<VertexId>,
) -> Result<()> {
    if let Some(out) = &mut edgeuses {
        out.clear();
    }
    if let Some(out) = &mut faceuses {
        out.clear();
    }
    lock.new_mark(std::slice::from_mut(&mut k.context))?;
    check_mark(lock.mark_type())?;
    for &vu in &b.vertex(start)?.vertexuses {
        if vertexuse::shell(b, vu)? == Some(shell) {
            // the meeting walk when it can read every link it meets; else, and with nothing
            // asked, the walk from `start` alone, as before
            if asked.is_empty()
                || !shell_meeting_walk(k, b, marks, vu, shell, lock.mark_type(), asked)
            {
                shell_connectivity(
                    k,
                    b,
                    marks,
                    vu,
                    shell,
                    lock.mark_type(),
                    &mut edgeuses,
                    &mut faceuses,
                    asked,
                )?;
            }
            break;
        }
    }
    Ok(())
}

/// The surface of a ray's target face as the solutions' object (upstream's surface
/// pointer), answering its natural domain.
#[derive(Debug, Clone, Copy, PartialEq)]
struct RaySurface(crate::geom::extent2d::Extent2d);

impl crate::geom::solution_array::SolutionObject for RaySurface {
    fn kind(&self) -> crate::geom::solution_array::ObjectKind {
        crate::geom::solution_array::ObjectKind::Surface
    }
    fn natural_uv_domain(&self) -> Option<crate::geom::extent2d::Extent2d> {
        Some(self.0)
    }
}

/// `pTargetFace->GlobalLineIntersect(GetUVDomain(), origin, direction, NULL, FALSE,
/// GetTolerance(), sols)`: the line parameter of each solution, with whether it is a limit
/// root (not upstream: [`crate::geom::solution_array::Solution::limit_root`]).
/// `held` is the face surface's cache, kept across the rays as upstream keeps it on the
/// surface.
fn line_parameters(
    k: &Kernel,
    b: &mut Brep,
    f: FaceId,
    held: &mut HeldSolveCache<RaySurface>,
    origin: Vec3,
    direction: Vec3,
) -> Result<Vec<(f64, bool)>> {
    let face = b.face(f)?;
    let (uv_domain, tol) = (face.uv_domain, face.tolerance);
    let surface = RaySurface(
        face.surface
            .as_ref()
            .ok_or_else(|| SolidError::invalid_input(OP, "ray target face without surface"))?
            .natural_uv_domain_with_nurb(k)?,
    );
    let solutions = crate::topology::face::p4::global_line_intersect_held(
        k, b, f, surface, held, &uv_domain, origin, direction, None, false, tol,
    )?;
    Ok(solutions
        .as_slice()
        .iter()
        .map(|s| (s.start.parameters[0], s.limit_root))
        .collect())
}

/// Edge-pairing state inside [`certified_planar_is_inner_shell`].
enum PlanarEdgePairing {
    One {
        fu_idx: usize,
        start: VertexId,
        end: VertexId,
        orient: OrientType,
    },
    Two,
}

#[inline]
fn ivl_vec_exact(v: Vec3) -> [Ivl; 3] {
    [Ivl::from(v.x), Ivl::from(v.y), Ivl::from(v.z)]
}

#[inline]
fn ivl_vec_sub(a: [Ivl; 3], b: [Ivl; 3]) -> [Ivl; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
fn ivl_vec_widen(v: [Ivl; 3], radius: f64) -> [Ivl; 3] {
    let band = Ivl::new(-radius, radius);
    [v[0] + band, v[1] + band, v[2] + band]
}

#[inline]
fn ivl_vec_dot(a: [Ivl; 3], b: [Ivl; 3]) -> Ivl {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn ivl_vec_cross(a: [Ivl; 3], b: [Ivl; 3]) -> [Ivl; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
fn vec3_finite(v: Vec3) -> bool {
    v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
}

fn dsu_find(parent: &mut [usize], mut x: usize) -> Option<usize> {
    let mut root = x;
    for _ in 0..parent.len() {
        let p = *parent.get(root)?;
        if p == root {
            break;
        }
        root = p;
    }
    for _ in 0..parent.len() {
        let slot = parent.get_mut(x)?;
        if *slot == root {
            break;
        }
        let next = *slot;
        *slot = root;
        x = next;
    }
    Some(root)
}

/// Certified polyhedral signed-volume shortcut for [`is_inner_shell`].
///
/// Admits only a single connected, closed 2-manifold shell of distinct planar faces bounded
/// solely by straight-line or clamped non-rational degree-1 B-spline edges whose vertices and
/// control points lie within `face.tol + edge.tol + vertex.tol` of each face plane and whose
/// oriented loops enclose strictly positive area about each face-use normal.
///
/// Computes `6 * V_outward = sum_f ((v0_f - c) . n_f) * (2 * Area_f)` in outward-rounded
/// interval arithmetic ([`Ivl`]), widening vertex coordinates and plane offsets by
/// `face.tol + edge.tol + vertex.tol`. Returns `Some(true)` (inward normals) when `vol.hi < 0`,
/// `Some(false)` (outward normals) when `vol.lo > 0`, and `None` otherwise so [`is_inner_shell`]
/// falls back to ray casting.
#[allow(clippy::too_many_lines)]
fn certified_planar_is_inner_shell(
    k: &Kernel,
    b: &Brep,
    faceuses: &[FaceuseId],
) -> Result<Option<bool>> {
    let n_fus = faceuses.len();
    if n_fus < 4 {
        return Ok(None);
    }

    let mut seen_fus: HashSet<FaceuseId> = HashSet::new();
    let mut seen_faces: HashSet<FaceId> = HashSet::new();
    let mut edge_uses: HashMap<EdgeId, PlanarEdgePairing> = HashMap::new();
    let mut parent: Vec<usize> = (0..n_fus).collect();
    let mut merges: usize = 0;

    let max_eu_steps = b.edgeuses().len();
    let mut shift_origin: Option<Vec3> = None;
    let mut vol_6x = Ivl::from(0.0);

    for (fu_idx, &fu_id) in faceuses.iter().enumerate() {
        k.check_cancelled(OP)?;
        if !seen_fus.insert(fu_id) {
            return Ok(None);
        }
        let Ok(fu) = b.faceuse(fu_id) else {
            return Ok(None);
        };
        let fu_sign = match fu.orientation {
            OrientType::Same => 1.0,
            OrientType::Opposite => -1.0,
            OrientType::Unknown => return Ok(None),
        };
        let Some(face_id) = fu.face else {
            return Ok(None);
        };
        if !seen_faces.insert(face_id) {
            return Ok(None);
        }
        let Ok(face) = b.face(face_id) else {
            return Ok(None);
        };
        let face_tol = face.tolerance;
        if !face_tol.is_finite() || face_tol < 0.0 {
            return Ok(None);
        }
        let u_len = face.uv_domain.u_interval().length();
        let v_len = face.uv_domain.v_interval().length();
        if !(u_len.is_finite() && v_len.is_finite() && u_len > EFF_ZERO && v_len > EFF_ZERO) {
            return Ok(None);
        }
        let Some(surf) = face.surface.as_ref() else {
            return Ok(None);
        };
        if surf.owner().is_none() {
            return Ok(None);
        }
        let SurfaceKind::Plane(plane) = surf.kind() else {
            return Ok(None);
        };
        let scale = plane.uv_scale();
        if !(scale.x.is_finite()
            && scale.y.is_finite()
            && scale.x.abs() > EFF_ZERO
            && scale.y.abs() > EFF_ZERO)
        {
            return Ok(None);
        }
        let pos = plane.position();
        let plane_origin = pos.origin();
        let x_axis = pos.x_axis();
        let y_axis = pos.y_axis();
        if !vec3_finite(plane_origin) || !axes_are_orthonormal(x_axis, y_axis) {
            return Ok(None);
        }
        let z_raw = ivl_vec_cross(ivl_vec_exact(x_axis), ivl_vec_exact(y_axis));
        let z_len = ivl_vec_dot(z_raw, z_raw).sqrt();
        if !z_len.is_finite() || z_len.lo <= 0.5 {
            return Ok(None);
        }
        let n_ivl = [
            (z_raw[0] / z_len).mul_f64(fu_sign),
            (z_raw[1] / z_len).mul_f64(fu_sign),
            (z_raw[2] / z_len).mul_f64(fu_sign),
        ];
        if !(n_ivl[0].is_finite() && n_ivl[1].is_finite() && n_ivl[2].is_finite()) {
            return Ok(None);
        }
        let plane_origin_ivl = ivl_vec_exact(plane_origin);

        if fu.loopuses.is_empty() {
            return Ok(None);
        }

        let mut face_origin: Option<Vec3> = None;
        let mut face_origin_dev = Ivl::from(0.0);
        let mut max_face_tol = face_tol;
        let mut area_2x = Ivl::from(0.0);

        for &lu_id in &fu.loopuses {
            let Ok(lu) = b.loopuse(lu_id) else {
                return Ok(None);
            };
            let LoopuseStart::Edgeuse(Some(start_eu)) = lu.start else {
                return Ok(None);
            };
            let mut cur_eu = start_eu;
            let mut steps = 0usize;
            loop {
                k.check_cancelled(OP)?;
                steps += 1;
                if steps > max_eu_steps {
                    return Ok(None);
                }
                let Ok(eu_rec) = b.edgeuse(cur_eu) else {
                    return Ok(None);
                };
                let Some(next_eu) = eu_rec.ccw else {
                    return Ok(None);
                };
                let Some(edge_id) = eu_rec.edge else {
                    return Ok(None);
                };
                let eu_orient = eu_rec.orientation;
                if eu_orient == OrientType::Unknown {
                    return Ok(None);
                }
                let Some(start_vu) = eu_rec.vertexuse else {
                    return Ok(None);
                };
                let Some(start_v_id) = b.vertexuse(start_vu).ok().and_then(|r| r.vertex) else {
                    return Ok(None);
                };
                let Some(end_vu) = b.edgeuse(next_eu).ok().and_then(|r| r.vertexuse) else {
                    return Ok(None);
                };
                let Some(end_v_id) = b.vertexuse(end_vu).ok().and_then(|r| r.vertex) else {
                    return Ok(None);
                };

                let (Ok(v_start), Ok(v_end)) = (b.vertex(start_v_id), b.vertex(end_v_id)) else {
                    return Ok(None);
                };
                let (p_start, t_start) = (v_start.point, v_start.tolerance);
                let (p_end, t_end) = (v_end.point, v_end.tolerance);
                if !vec3_finite(p_start)
                    || !vec3_finite(p_end)
                    || !t_start.is_finite()
                    || t_start < 0.0
                    || !t_end.is_finite()
                    || t_end < 0.0
                {
                    return Ok(None);
                }

                let Ok(edge_rec) = b.edge(edge_id) else {
                    return Ok(None);
                };
                let edge_tol = edge_rec.tolerance;
                if !edge_tol.is_finite() || edge_tol < 0.0 {
                    return Ok(None);
                }
                let ivl_min = edge_rec.interval.min();
                let ivl_max = edge_rec.interval.max();
                if !ivl_min.is_finite() || !ivl_max.is_finite() || ivl_min > ivl_max {
                    return Ok(None);
                }

                let r_start = face_tol + edge_tol + t_start;
                let r_end = face_tol + edge_tol + t_end;
                let r_edge = face_tol + edge_tol;
                if !r_start.is_finite() || !r_end.is_finite() {
                    return Ok(None);
                }
                max_face_tol = max_face_tol.max(r_start).max(r_end);

                // Verify both endpoints lie within `face.tol + edge.tol + vertex.tol` of the plane.
                let dev_start =
                    ivl_vec_dot(ivl_vec_sub(ivl_vec_exact(p_start), plane_origin_ivl), n_ivl);
                let dev_end =
                    ivl_vec_dot(ivl_vec_sub(ivl_vec_exact(p_end), plane_origin_ivl), n_ivl);
                if !dev_start.is_finite()
                    || !dev_end.is_finite()
                    || dev_start.mag() > r_start
                    || dev_end.mag() > r_end
                {
                    return Ok(None);
                }

                if shift_origin.is_none() {
                    shift_origin = Some(p_start);
                }
                let v0 = if let Some(v0) = face_origin {
                    v0
                } else {
                    face_origin = Some(p_start);
                    face_origin_dev = dev_start;
                    p_start
                };
                let v0_ivl = ivl_vec_exact(v0);

                // Record 2-manifold edge pairing and face-use connectivity.
                match edge_uses.get_mut(&edge_id) {
                    None => {
                        edge_uses.insert(
                            edge_id,
                            PlanarEdgePairing::One {
                                fu_idx,
                                start: start_v_id,
                                end: end_v_id,
                                orient: eu_orient,
                            },
                        );
                    }
                    Some(slot) => {
                        let PlanarEdgePairing::One {
                            fu_idx: prev_fu,
                            start: prev_start,
                            end: prev_end,
                            orient: prev_orient,
                        } = *slot
                        else {
                            return Ok(None);
                        };
                        if prev_fu == fu_idx
                            || prev_start != end_v_id
                            || prev_end != start_v_id
                            || prev_orient == eu_orient
                        {
                            return Ok(None);
                        }
                        *slot = PlanarEdgePairing::Two;
                        let Some(ra) = dsu_find(&mut parent, prev_fu) else {
                            return Ok(None);
                        };
                        let Some(rb) = dsu_find(&mut parent, fu_idx) else {
                            return Ok(None);
                        };
                        if ra != rb {
                            let Some(slot_rb) = parent.get_mut(rb) else {
                                return Ok(None);
                            };
                            *slot_rb = ra;
                            merges += 1;
                        }
                    }
                }

                // Helper closure for one straight segment `a -> b` widened by `(r_a, r_b)`.
                let mut add_segment = |a: Vec3, r_a: f64, b_pt: Vec3, r_b: f64| -> Option<()> {
                    let da = ivl_vec_widen(ivl_vec_sub(ivl_vec_exact(a), v0_ivl), r_a);
                    let db = ivl_vec_widen(ivl_vec_sub(ivl_vec_exact(b_pt), v0_ivl), r_b);
                    let contrib = ivl_vec_dot(ivl_vec_cross(da, db), n_ivl);
                    if !contrib.is_finite() {
                        return None;
                    }
                    area_2x = area_2x + contrib;
                    Some(())
                };

                let Some(curve) = edge_rec.curve.as_ref() else {
                    return Ok(None);
                };
                match curve.kind() {
                    CurveKind::Line(line) => {
                        let p_min = line.evaluate_point(ivl_min);
                        let p_max = line.evaluate_point(ivl_max);
                        if !vec3_finite(p_min) || !vec3_finite(p_max) {
                            return Ok(None);
                        }
                        let (c_start, c_end) = match eu_orient {
                            OrientType::Same => (p_min, p_max),
                            OrientType::Opposite => (p_max, p_min),
                            OrientType::Unknown => return Ok(None),
                        };
                        let (Some(ds), Some(de)) = (
                            norm_up(
                                c_start.x - p_start.x,
                                c_start.y - p_start.y,
                                c_start.z - p_start.z,
                            ),
                            norm_up(c_end.x - p_end.x, c_end.y - p_end.y, c_end.z - p_end.z),
                        ) else {
                            return Ok(None);
                        };
                        if ds > t_start + edge_tol || de > t_end + edge_tol {
                            return Ok(None);
                        }
                        if add_segment(p_start, r_start, p_end, r_end).is_none() {
                            return Ok(None);
                        }
                    }
                    CurveKind::BSpline(bs) => {
                        let Some(nurb) = bs.gw_nurb() else {
                            return Ok(None);
                        };
                        if nurb.degree() != 1
                            || bs.dim() != 3
                            || bs.is_rational().ok() != Some(false)
                        {
                            return Ok(None);
                        }
                        let cpts = nurb.cpts();
                        let knots = nurb.knots();
                        if cpts.len() < 2 || knots.len() != cpts.len() + 2 {
                            return Ok(None);
                        }
                        let (u0, um) = nurb.param_bounds();
                        if !u0.is_finite()
                            || !um.is_finite()
                            || knots.first() != knots.get(1)
                            || knots.last() != knots.get(knots.len() - 2)
                            || !knots.iter().all(|k| k.is_finite())
                            || !knots.windows(2).all(|w| w.first() <= w.get(1))
                        {
                            return Ok(None);
                        }
                        if cpts.len() == 2 {
                            if ivl_min < u0 || ivl_max > um {
                                return Ok(None);
                            }
                            let (Ok(p_min), Ok(p_max)) =
                                (bs.evaluate_point(ivl_min), bs.evaluate_point(ivl_max))
                            else {
                                return Ok(None);
                            };
                            if !vec3_finite(p_min) || !vec3_finite(p_max) {
                                return Ok(None);
                            }
                            let (c_start, c_end) = match eu_orient {
                                OrientType::Same => (p_min, p_max),
                                OrientType::Opposite => (p_max, p_min),
                                OrientType::Unknown => return Ok(None),
                            };
                            let (Some(ds), Some(de)) = (
                                norm_up(
                                    c_start.x - p_start.x,
                                    c_start.y - p_start.y,
                                    c_start.z - p_start.z,
                                ),
                                norm_up(c_end.x - p_end.x, c_end.y - p_end.y, c_end.z - p_end.z),
                            ) else {
                                return Ok(None);
                            };
                            if ds > t_start + edge_tol || de > t_end + edge_tol {
                                return Ok(None);
                            }
                            if add_segment(p_start, r_start, p_end, r_end).is_none() {
                                return Ok(None);
                            }
                        } else {
                            // Multi-segment degree-1 polyline: require full unclamped span and
                            // sum every control-polygon segment (never collapse to endpoints).
                            if ivl_min != u0 || ivl_max != um {
                                return Ok(None);
                            }
                            let cp_pt = |idx: usize| -> Option<Vec3> {
                                let cp = cpts.get(idx)?;
                                if (cp.w != NOW && cp.w != 1.0) || cp.z == NOZ {
                                    return None;
                                }
                                let p = Vec3::new(cp.x, cp.y, cp.z);
                                vec3_finite(p).then_some(p)
                            };
                            let n_cpts = cpts.len();
                            let idx_at = |step: usize| -> usize {
                                if eu_orient == OrientType::Same {
                                    step
                                } else {
                                    n_cpts - 1 - step
                                }
                            };
                            let (Some(first_cp), Some(last_cp)) =
                                (cp_pt(idx_at(0)), cp_pt(idx_at(n_cpts - 1)))
                            else {
                                return Ok(None);
                            };
                            let (Some(ds), Some(de)) = (
                                norm_up(
                                    first_cp.x - p_start.x,
                                    first_cp.y - p_start.y,
                                    first_cp.z - p_start.z,
                                ),
                                norm_up(
                                    last_cp.x - p_end.x,
                                    last_cp.y - p_end.y,
                                    last_cp.z - p_end.z,
                                ),
                            ) else {
                                return Ok(None);
                            };
                            if ds > t_start + edge_tol || de > t_end + edge_tol {
                                return Ok(None);
                            }
                            let mut prev_pt = p_start;
                            let mut prev_r = r_start;
                            for step in 1..n_cpts {
                                let (next_pt, next_r) = if step + 1 == n_cpts {
                                    (p_end, r_end)
                                } else {
                                    let Some(p) = cp_pt(idx_at(step)) else {
                                        return Ok(None);
                                    };
                                    let dev = ivl_vec_dot(
                                        ivl_vec_sub(ivl_vec_exact(p), plane_origin_ivl),
                                        n_ivl,
                                    );
                                    if !dev.is_finite() || dev.mag() > r_edge {
                                        return Ok(None);
                                    }
                                    (p, r_edge)
                                };
                                if add_segment(prev_pt, prev_r, next_pt, next_r).is_none() {
                                    return Ok(None);
                                }
                                prev_pt = next_pt;
                                prev_r = next_r;
                            }
                        }
                    }
                    _ => return Ok(None),
                }

                if next_eu == start_eu {
                    break;
                }
                cur_eu = next_eu;
            }
        }

        // Every planar face use in a properly oriented shell must enclose strictly positive area
        // about its face-use normal; an inverted or degenerate loop falls back to ray casting.
        if !area_2x.is_finite() || area_2x.lo <= 0.0 {
            return Ok(None);
        }
        let (Some(v0), Some(c)) = (face_origin, shift_origin) else {
            return Ok(None);
        };
        let h_raw =
            ivl_vec_dot(ivl_vec_sub(ivl_vec_exact(v0), ivl_vec_exact(c)), n_ivl) - face_origin_dev;
        let h_ivl = h_raw + Ivl::new(-max_face_tol, max_face_tol);
        if !h_ivl.is_finite() {
            return Ok(None);
        }
        vol_6x = vol_6x + h_ivl * area_2x;
        if !vol_6x.is_finite() {
            return Ok(None);
        }
    }

    // Require every edge to be shared by exactly two face uses with opposite directions and
    // require all face uses to form one single connected component.
    if edge_uses.is_empty()
        || !edge_uses
            .values()
            .all(|pairing| matches!(pairing, PlanarEdgePairing::Two))
        || merges + 1 != n_fus
    {
        return Ok(None);
    }

    if vol_6x.hi < 0.0 {
        Ok(Some(true))
    } else if vol_6x.lo > 0.0 {
        Ok(Some(false))
    } else {
        Ok(None)
    }
}

/// Classify a closed shell by parity of forward and backward ray intersections.
/// Errors propagate from face sampling and the ray/face intersections (whose other
/// failures skip the face, as upstream).
/// An empty or inconclusive set returns the upstream `SM_ERR`.
///
/// (Not upstream) For a single connected, closed 2-manifold shell of planar faces with straight
/// (or degree-1 B-spline) edges, the signed volume is certified first via Gauss's divergence
/// theorem in outward-rounded interval arithmetic ([`certified_planar_is_inner_shell`]); any
/// curved, open, non-manifold, disconnected or near-zero-volume shell falls back to ray casting.
///
/// (Not upstream) A ray with a counted hit that is a limit root
/// ([`crate::geom::solution_array::Solution::limit_root`]: a crossing of a leaf whose
/// certified pass stopped at its limit, whose partner may be unreported, which would turn
/// the ray's parity) is abandoned: its counts decide nothing, and the next sample's ray is
/// fired. The abandoned ray's hits are still solved, so the B-rep's trims are made as
/// before. Every other hit is counted as before, whatever its contact.
///
/// (Not upstream, SolidCraft#36481) A face with both sides in `faceuses` (one that lies inside
/// the shell) adds two for each hit, so it never changes a count's parity, which is all that
/// decides a ray. Each ray is fired at the other faces first, and at the doubled ones only
/// where those counts decide it: there a limit root of a doubled face still abandons it. The
/// answer is the one of firing at them all, but for the counts an undecided shell's error
/// names, which leave the doubled faces out. A shell a Boolean's merge had closed wrongly, 220
/// of its 224 faces with both sides in it, took a minute to come out undecided.
///
/// The rays and face samples run on `b` itself, so the UV trim curves their face
/// classifications create stay on the B-rep, as upstream's `const` queries leave them.
/// The samples' dithers come from one generator the call makes from the kernel's seed
/// ([`Kernel::seeded_rng`]), drawn in the order of `faceuses`, so the answer is a function
/// of the B-rep, the face uses and the seed.
pub fn is_inner_shell(k: &mut Kernel, b: &mut Brep, faceuses: &[FaceuseId]) -> Result<bool> {
    if faceuses.is_empty() {
        return Err(SolidError::topology(OP, TopologyFailure::NoFaceUses));
    }
    if let Some(inner) = certified_planar_is_inner_shell(k, b, faceuses)? {
        return Ok(inner);
    }
    is_inner_shell_rays(k, b, faceuses)
}

fn is_inner_shell_rays(k: &mut Kernel, b: &mut Brep, faceuses: &[FaceuseId]) -> Result<bool> {
    let mut samples = 3;
    if faceuses.len() < 6 {
        samples *= 2;
    }
    if faceuses.len() < 3 {
        samples *= 2;
    }
    let mut rays = ShellRays::default();
    // each target face surface's cache, built on its first ray (upstream's
    // smsurf_GetSurfaceCache keeps one per surface; the rays do not change surfaces)
    let mut caches: BTreeMap<FaceId, HeldSolveCache<RaySurface>> = BTreeMap::new();
    // this call's own draws, from the start of the seed's sequence: each face use's sample
    // dithers take the next draws, in the order of `faceuses`
    let mut rng = k.seeded_rng();
    let (single, doubled) = ray_targets(b, faceuses)?;
    for &source in faceuses {
        let source = b.faceuse(source)?;
        let (f, orientation) = (link(source.face, NO_FACE)?, source.orientation);
        let mut points = face::points_in_face_drawing(k, b, f, samples, &mut rng)?.pv;
        if orientation == OrientType::Opposite {
            for pair in points.chunks_exact_mut(2) {
                if let Some(normal) = pair.get_mut(1) {
                    *normal *= -1.0;
                }
            }
        }
        for pair in points.chunks_exact(2) {
            let (Some(&origin), Some(&direction)) = (pair.first(), pair.get(1)) else {
                continue;
            };
            let mut count = ray_count(&ray_hits(k, b, &single, &mut caches, origin, direction)?);
            if count.decides().is_some() && !doubled.is_empty() {
                let twice = ray_hits(k, b, &doubled, &mut caches, origin, direction)?;
                if ray_count(&twice) == RayCount::Abandoned {
                    count = RayCount::Abandoned;
                }
            }
            if let Some(inner) = rays.ray(count) {
                return Ok(inner);
            }
        }
    }
    rays.after_samples()
}

/// A target face's tolerance and the hits on it of a ray of [`is_inner_shell`]: each its line
/// parameter and whether it is a limit root.
type FaceHits = (f64, Vec<(f64, bool)>);

/// The faces of `faceuses` a ray of [`is_inner_shell`] is fired at, in the order of their first
/// use: those listed an odd number of times, and the others, whose hits count an even number of
/// times.
fn ray_targets(b: &Brep, faceuses: &[FaceuseId]) -> Result<(Vec<FaceId>, Vec<FaceId>)> {
    let mut odd: BTreeMap<FaceId, bool> = BTreeMap::new();
    let mut order = Vec::new();
    for &faceuse in faceuses {
        let f = link(b.faceuse(faceuse)?.face, NO_FACE)?;
        if let Some(odd) = odd.get_mut(&f) {
            *odd = !*odd;
        } else {
            odd.insert(f, true);
            order.push(f);
        }
    }
    Ok(order
        .into_iter()
        .partition(|f| odd.get(f).copied().unwrap_or(false)))
}

/// Each face's tolerance and the hits on it of the line through `origin` along `direction`
/// ([`line_parameters`]); a face whose intersection fails is skipped, as upstream.
fn ray_hits(
    k: &Kernel,
    b: &mut Brep,
    targets: &[FaceId],
    caches: &mut BTreeMap<FaceId, HeldSolveCache<RaySurface>>,
    origin: Vec3,
    direction: Vec3,
) -> Result<Vec<FaceHits>> {
    let mut faces = Vec::new();
    for &f in targets {
        let tol = b.face(f)?.tolerance;
        let held = caches.entry(f).or_default();
        k.work_counters.add_inner_shell_ray_solve();
        match line_parameters(k, b, f, held, origin, direction) {
            Ok(parameters) => faces.push((tol, parameters)),
            Err(e) if e.is_unported_or_cancelled() => return Err(e),
            Err(_) => (),
        }
    }
    Ok(faces)
}

/// What one ray of [`is_inner_shell`] counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RayCount {
    /// The hits beyond each face's tolerance ahead of the ray's start and behind it.
    Counts { forward: u64, backward: u64 },
    /// (Not upstream) A counted hit is a limit root: the ray decides nothing.
    Abandoned,
}

impl RayCount {
    /// Whether the shell is inner, when this ray decides it: an odd count on one side and an
    /// even one on the other.
    const fn decides(self) -> Option<bool> {
        match self {
            Self::Counts { forward, backward } => match (forward % 2, backward % 2) {
                (1, 0) => Some(true),
                (0, 1) => Some(false),
                _ => None,
            },
            Self::Abandoned => None,
        }
    }
}

/// The count of one ray of [`is_inner_shell`] from each target face's `(tolerance, hits)`
/// (each hit its line parameter and whether it is a limit root): a hit within its face's
/// tolerance of the start is not counted, and a counted limit root abandons the ray.
fn ray_count(faces: &[FaceHits]) -> RayCount {
    let (mut forward, mut backward) = (0_u64, 0_u64);
    let mut limit = false;
    for (tol, hits) in faces {
        for &(t, limit_root) in hits {
            if t < -tol {
                backward += 1;
            } else if t > *tol {
                forward += 1;
            } else {
                continue;
            }
            limit |= limit_root;
        }
    }
    if limit {
        RayCount::Abandoned
    } else {
        RayCount::Counts { forward, backward }
    }
}

/// The rays of [`is_inner_shell`] in the order fired: the counts of the last one.
#[derive(Debug, Default)]
struct ShellRays {
    forward: u64,
    backward: u64,
}

impl ShellRays {
    /// Takes the next ray: whether the shell is inner when the ray decides it. An
    /// abandoned ray leaves no counts (no partial count reaches [`Self::after_samples`]).
    fn ray(&mut self, count: RayCount) -> Option<bool> {
        let (forward, backward) = match count {
            RayCount::Counts { forward, backward } => (forward, backward),
            RayCount::Abandoned => (0, 0),
        };
        self.forward = forward;
        self.backward = backward;
        count.decides()
    }

    /// The answer when no ray decided, from the last ray's counts (upstream's checks after
    /// the samples); the error when they do not decide either.
    fn after_samples(&self) -> Result<bool> {
        let (forward, backward) = (self.forward, self.backward);
        if forward > backward && backward == 0 && forward % 2 != 0 {
            return Ok(true);
        }
        if backward > forward && forward == 0 && backward % 2 != 0 {
            return Ok(false);
        }
        Err(SolidError::topology(
            OP,
            TopologyFailure::ShellSideUndecided { forward, backward },
        ))
    }
}

#[cfg(test)]
#[path = "topology_traverser_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
