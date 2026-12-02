//! Things that stand in the scene as real geometry (near objects: poles, towers, plants, stones), as triangle meshes
//! made in code, placed many times over. A scene holds prototypes (a mesh in its own frame, each vertex with the
//! attributes its surface reads: a material id and two free parameters) and instances (a prototype set down in the
//! map's frame by a foot, a turn and a scale, with a seed of its own), under a hierarchy of two levels: one over each
//! prototype's triangles, one over the instances' boxes. Both are built by the surface area heuristic, their larger
//! parts spread over the caller's workers (`run`, as a bake spreads its rows), and a cast through them takes a far
//! limit (`hit`, `blocks`), so a look stops at the ground or at a guardrail in front.
//!
//! What a hit's surface is (its albedo, roughness, translucency, its shading normal) is worked out per hit by the
//! scene's surface function from the hit's point, normal, attributes and footprint, never stored per vertex: a mesh's
//! large faces keep their surface's detail at any size (mesh_pass.rs lights and draws the hits; floor.rs casts their
//! shadows on the ground).
//!
//! It stands beside `tri_bvh::TriBvh` rather than replacing its build: the guardrail and the studio
//! lights keep their own median-split hierarchy, so their maps keep their bits; the ray-triangle test and the slab test
//! is shared (`tri_bvh::box_entry`); the triangle test is Moller-Trumbore on the corner and edges kept per leaf.
//!
//! Memory: a triangle costs about 100 bytes (its corners in leaf order 36, its index in the input order 4, its three
//! vertex indices 12, about 0.8 nodes of 32, and its share of the vertices: position 12, normal 12, attributes 12 each);
//! an instance about 140 (its turn, foot, scale, seed, world box and its share of the top hierarchy's nodes).
use makepad_draw::*;
use std::sync::{Arc, OnceLock};

use super::tri_bvh::box_entry;

/// The attributes a vertex carries for its surface: which material (the scene's surface function reads it; a triangle
/// takes its first corner's) and four free parameters (interpolated over the triangle: a material's age, wear, a
/// leaf's place along and across its blade and its tone, whatever its surface needs).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VertexAttr {
    pub material: u8,
    pub params: [f32; 4],
}

/// One box of a hierarchy: a leaf holds `count` items of the order from `first`; an inner box (count 0) has its children
/// at `first` and `first + 1`.
#[derive(Clone, Copy, Debug, Default)]
struct Node {
    min: Vec3f,
    max: Vec3f,
    first: u32,
    count: u32,
}

/// The most items a leaf holds, and how many bins the heuristic weighs a split over.
const LEAF_MOST: usize = 4;
const BINS: usize = 16;
/// Past this depth a split takes the median (balanced), so no branch outgrows a cast's stack of 64.
const BALANCED_FROM_DEPTH: usize = 24;
/// A part of a hierarchy with fewer items than this is built on one worker.
const PART_ITEMS: usize = 4096;
/// A prototype with fewer triangles than this is built whole on one worker (its hierarchies and its leaf grid), all
/// such prototypes at once: each asking the workers for its few parts in turn kept most of them waiting.
const SERIAL_ITEMS: usize = 1 << 18;
/// How far round a thing's box a ray to the key still counts as starting at the thing (metres): more than the lift
/// off a face a ray starts at (mesh_pass.rs, 2e-4 + 1e-5 per metre of the look: 2.2e-3 at 200 m), so a ray from a
/// leaflet at its box's rim marches its own crown with its own cell skipped and is never read from its own sun map.
const SUN_MAP_MARGIN_M: f32 = 0.01;

/// A hierarchy over boxes (triangles' or instances'), and the order of the items in its leaves.
#[derive(Clone, Debug, Default)]
struct Hierarchy {
    nodes: Vec<Node>,
    order: Vec<u32>,
}

impl Hierarchy {
    /// Built over the items' boxes (`lo`, `hi`) by the surface area heuristic (binned): the part of the tree over large
    /// spans is split here, and each span still holding more than PART_ITEMS items when there are enough of them is
    /// built on its own worker through `run`, then joined in.
    /// A `cancelled` build stops where it is (asked here, between the parts; a part's worker is stopped by `run`):
    /// what it returns is then not to be used.
    fn build(lo: &[Vec3f], hi: &[Vec3f], run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &dyn Fn() -> bool) -> Hierarchy {
        let n = lo.len();
        let mut order: Vec<u32> = (0..n as u32).collect();
        if n == 0 {
            return Hierarchy { nodes: Vec::new(), order };
        }
        let centre: Vec<Vec3f> = (0..n).map(|i| (lo[i] + hi[i]) * 0.5).collect();
        let mut nodes = vec![Node::default()];
        // the top: split until every span left is small enough or there are enough spans for the workers
        let mut parts: Vec<(usize, usize, usize, usize)> = Vec::new();
        let mut stack = vec![(0usize, 0usize, n, 0usize)];
        let want = (n / PART_ITEMS).clamp(1, 64);
        while let Some((node, from, to, depth)) = stack.pop() {
            if to - from > PART_ITEMS && parts.len() + stack.len() + 1 < want {
                if let Some(mid) = split(lo, hi, &centre, &mut order[from..to], &mut nodes[node], depth) {
                    let first = nodes.len();
                    nodes[node].first = first as u32;
                    nodes[node].count = 0;
                    nodes.push(Node::default());
                    nodes.push(Node::default());
                    stack.push((first, from, from + mid, depth + 1));
                    stack.push((first + 1, from + mid, to, depth + 1));
                    continue;
                }
                // (a leaf: nothing splits it)
                nodes[node].first = from as u32;
                continue;
            }
            parts.push((node, from, to, depth));
        }
        // each part on its own: its nodes from 0, its order's span
        let built: Vec<OnceLock<(Vec<Node>, Vec<u32>)>> = (0..parts.len()).map(|_| OnceLock::new()).collect();
        {
            let order = &order;
            let centre = &centre;
            let parts = &parts;
            let built = &built;
            let one = |i: usize| {
                let (_, from, to, depth) = parts[i];
                let mut span = order[from..to].to_vec();
                let sub = subtree(lo, hi, centre, &mut span, depth);
                let _ = built[i].set((sub, span));
            };
            // (a single part is built here: asking the workers for one job costs more than it saves)
            if parts.len() == 1 {
                one(0);
            } else {
                run(parts.len(), &one);
            }
        }
        // joined in: a part's root takes its node's place, the rest go after the nodes there are, their children and
        // their leaves' items moved by as much
        for (i, &(node, from, to, depth)) in parts.iter().enumerate() {
            let (sub, span) = match built[i].get() {
                Some(done) => done.clone(),
                None if cancelled() => return Hierarchy { nodes: Vec::new(), order },
                // (a worker that skipped it: built here)
                None => {
                    let mut span = order[from..to].to_vec();
                    (subtree(lo, hi, &centre, &mut span, depth), span)
                }
            };
            order[from..to].copy_from_slice(&span);
            let base = nodes.len() as u32;
            let moved = |mut k: Node| {
                if k.count == 0 {
                    k.first = base + k.first - 1;
                } else {
                    k.first += from as u32;
                }
                k
            };
            nodes[node] = moved(sub[0]);
            nodes.extend(sub[1..].iter().map(|&k| moved(k)));
        }
        Hierarchy { nodes, order }
    }
}

/// The hierarchy over the items of `order` (indices into `lo`, `hi`, `centre`), their order rearranged into its leaves'
/// order; its root at 0 and `depth` the depth it starts at.
fn subtree(lo: &[Vec3f], hi: &[Vec3f], centre: &[Vec3f], order: &mut [u32], depth: usize) -> Vec<Node> {
    let mut nodes = Vec::with_capacity(order.len() / 2 + 1);
    nodes.push(Node::default());
    let mut stack = vec![(0usize, 0usize, order.len(), depth)];
    while let Some((node, from, to, depth)) = stack.pop() {
        if let Some(mid) = split(lo, hi, centre, &mut order[from..to], &mut nodes[node], depth) {
            let first = nodes.len();
            nodes[node].first = first as u32;
            nodes[node].count = 0;
            nodes.push(Node::default());
            nodes.push(Node::default());
            stack.push((first, from, from + mid, depth + 1));
            stack.push((first + 1, from + mid, to, depth + 1));
        } else {
            nodes[node].first = from as u32;
            nodes[node].count = (to - from) as u32;
        }
    }
    nodes
}

/// Sets `node`'s box round the items of `span` and splits them: the split point (they are rearranged so the first part
/// comes first), or None when they stay a leaf (few enough that no split is cheaper, or all at one centre). The surface
/// area heuristic over BINS bins along the widest axis of the centres; from BALANCED_FROM_DEPTH the median.
fn split(lo: &[Vec3f], hi: &[Vec3f], centre: &[Vec3f], span: &mut [u32], node: &mut Node, depth: usize) -> Option<usize> {
    let n = span.len();
    let (mut bmin, mut bmax) = (Vec3f::all(f32::INFINITY), Vec3f::all(f32::NEG_INFINITY));
    let (mut cmin, mut cmax) = (Vec3f::all(f32::INFINITY), Vec3f::all(f32::NEG_INFINITY));
    for &t in span.iter() {
        let t = t as usize;
        bmin = Vec3f::min_componentwise(bmin, lo[t]);
        bmax = Vec3f::max_componentwise(bmax, hi[t]);
        cmin = Vec3f::min_componentwise(cmin, centre[t]);
        cmax = Vec3f::max_componentwise(cmax, centre[t]);
    }
    node.min = bmin;
    node.max = bmax;
    node.first = 0;
    node.count = n as u32;
    if n <= 2 {
        return None;
    }
    let ext = cmax - cmin;
    let axis = if ext.x >= ext.y && ext.x >= ext.z { 0 } else if ext.y >= ext.z { 1 } else { 2 };
    let along = |v: Vec3f| match axis {
        0 => v.x,
        1 => v.y,
        _ => v.z,
    };
    let (c0, width) = (along(cmin), along(ext));
    if !(width > 1.0e-9) {
        if n <= LEAF_MOST {
            return None;
        }
        // (all at one centre: halved as they come, so a heap of copies still ends in small leaves)
        return Some(n / 2);
    }
    let median = |span: &mut [u32]| {
        let mid = n / 2;
        span.select_nth_unstable_by(mid, |&a, &b| along(centre[a as usize]).partial_cmp(&along(centre[b as usize])).unwrap_or(std::cmp::Ordering::Equal));
        mid
    };
    if depth >= BALANCED_FROM_DEPTH {
        return if n <= LEAF_MOST { None } else { Some(median(span)) };
    }
    let scale = BINS as f32 / width;
    let bin = |t: u32| (((along(centre[t as usize]) - c0) * scale) as usize).min(BINS - 1);
    let mut count = [0usize; BINS];
    let mut blo = [Vec3f::all(f32::INFINITY); BINS];
    let mut bhi = [Vec3f::all(f32::NEG_INFINITY); BINS];
    for &t in span.iter() {
        let b = bin(t);
        count[b] += 1;
        blo[b] = Vec3f::min_componentwise(blo[b], lo[t as usize]);
        bhi[b] = Vec3f::max_componentwise(bhi[b], hi[t as usize]);
    }
    let area = |a: Vec3f, b: Vec3f| {
        let d = b - a;
        if d.x >= 0.0 { (d.x * d.y + d.y * d.z + d.z * d.x) as f64 } else { 0.0 }
    };
    // the boxes from the right, then the cost of each split from the left
    let mut right = [0.0f64; BINS];
    let (mut r0, mut r1) = (Vec3f::all(f32::INFINITY), Vec3f::all(f32::NEG_INFINITY));
    for b in (1..BINS).rev() {
        r0 = Vec3f::min_componentwise(r0, blo[b]);
        r1 = Vec3f::max_componentwise(r1, bhi[b]);
        right[b] = area(r0, r1);
    }
    let (mut best, mut at) = (f64::INFINITY, usize::MAX);
    let (mut l0, mut l1) = (Vec3f::all(f32::INFINITY), Vec3f::all(f32::NEG_INFINITY));
    let mut left = 0;
    for b in 0..BINS - 1 {
        l0 = Vec3f::min_componentwise(l0, blo[b]);
        l1 = Vec3f::max_componentwise(l1, bhi[b]);
        left += count[b];
        if left == 0 || left == n {
            continue;
        }
        let cost = area(l0, l1) * left as f64 + right[b + 1] * (n - left) as f64;
        if cost < best {
            best = cost;
            at = b;
        }
    }
    // a small span stays a leaf when no split is cheaper than testing its items all
    if n <= LEAF_MOST && (at == usize::MAX || best >= area(bmin, bmax) * (n as f64 - 1.0)) {
        return None;
    }
    if at == usize::MAX {
        return Some(median(span));
    }
    let (mut i, mut j) = (0, n);
    while i < j {
        if bin(span[i]) <= at {
            i += 1;
        } else {
            j -= 1;
            span.swap(i, j);
        }
    }
    Some(if i == 0 || i == n { median(span) } else { i })
}

/// A mesh in its own frame, under its hierarchy: positions and normals per vertex, the attributes its surface reads,
/// three indices a triangle, and the thinnest part it has (metres in its frame: how fine a lookup's rays must be to see
/// it; 0 when unknown).
///
/// Some of its materials may be sheets (`sheets`, a bit per material id): leaves and the like, thin, seen from both
/// sides, passing some of the light. A prototype with sheets keeps a second hierarchy over its other (solid) triangles
/// and a grid of its sheets' area (`LeafGrid`): light passing through its foliage is taken through the grid (the
/// share the leaves let through on average, smooth), and only its solid parts are cast exactly.
#[derive(Debug)]
pub struct Prototype {
    normals: Vec<Vec3f>,
    attrs: Vec<VertexAttr>,
    indices: Vec<u32>,
    /// The corners in the hierarchy's leaf order: the first corner and the two edges from it.
    tris: Vec<[Vec3f; 3]>,
    hierarchy: Hierarchy,
    /// Each triangle's (in the order made) slot in the hierarchy's leaf order.
    slot_of: Vec<u32>,
    /// The solid triangles' hierarchy (its order holds the triangles' indices as made) and their corners in its leaf
    /// order, when the prototype has sheets.
    solid: Option<(Hierarchy, Vec<[Vec3f; 3]>)>,
    grid: Option<LeafGrid>,
    pub finest: f32,
    /// The thinnest solid part (the finest one where it has no sheets).
    pub solid_finest: f32,
    pub sheets: u64,
    pub min: Vec3f,
    pub max: Vec3f,
    /// Kept until the scene builds the hierarchy (`MeshScene::new`).
    positions: Vec<Vec3f>,
}

impl Prototype {
    /// A mesh as made (mesh_build.rs `Builder::into_prototype`); its hierarchy is built with the scene's. A triangle
    /// whose index runs past the vertices is dropped.
    pub fn new(positions: Vec<Vec3f>, normals: Vec<Vec3f>, attrs: Vec<VertexAttr>, mut indices: Vec<u32>, finest: f32) -> Prototype {
        let nv = positions.len() as u32;
        indices.truncate(indices.len() / 3 * 3);
        if indices.iter().any(|&i| i >= nv) {
            indices = indices.chunks(3).filter(|t| t.iter().all(|&i| i < nv)).flatten().copied().collect();
        }
        let (mut min, mut max) = (Vec3f::all(f32::INFINITY), Vec3f::all(f32::NEG_INFINITY));
        for &i in &indices {
            min = Vec3f::min_componentwise(min, positions[i as usize]);
            max = Vec3f::max_componentwise(max, positions[i as usize]);
        }
        Prototype { normals, attrs, indices, tris: Vec::new(), hierarchy: Hierarchy::default(), slot_of: Vec::new(), solid: None, grid: None, finest, solid_finest: finest, sheets: 0, min, max, positions }
    }

    /// This prototype with the materials of `sheets` (a bit per material id) as sheets, the thinnest of its solid
    /// parts `solid_finest` (metres in its frame).
    pub fn with_sheets(mut self, sheets: u64, solid_finest: f32) -> Prototype {
        self.sheets = sheets;
        self.solid_finest = solid_finest;
        self
    }

    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }

    /// What it was made from as two 64-bit hashes (its corners, normals, vertex attributes, triangles, sheets and finest
    /// parts): two prototypes with the same key build the same hierarchies and leaf grids, so one built is taken for
    /// the other (`MeshScene::build_prototypes`). Read before it is built (its corners go then).
    pub fn made_key(&self) -> (u64, u64) {
        let (mut a, mut b) = (0x243f_6a88_85a3_08d3u64, 0x1319_8a2e_0370_7344u64);
        let mut eat = |w: u32| {
            a = (a ^ w as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29);
            b = (b.rotate_left(17) ^ w as u64).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        };
        for n in [self.positions.len(), self.normals.len(), self.attrs.len(), self.indices.len()] {
            eat(n as u32);
        }
        for v in self.positions.iter().chain(&self.normals) {
            eat(v.x.to_bits());
            eat(v.y.to_bits());
            eat(v.z.to_bits());
        }
        for at in &self.attrs {
            eat(at.material as u32);
            for p in at.params {
                eat(p.to_bits());
            }
        }
        for &i in &self.indices {
            eat(i);
        }
        for w in [self.finest.to_bits(), self.solid_finest.to_bits(), self.sheets as u32, (self.sheets >> 32) as u32] {
            eat(w);
        }
        (a, b)
    }

    /// Whether triangle `t` (in the order made) is a sheet's.
    fn is_sheet(&self, t: usize) -> bool {
        let m = self.attrs[self.indices[t * 3] as usize].material;
        m < 64 && self.sheets >> m & 1 == 1
    }

    fn build(&mut self, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &dyn Fn() -> bool) {
        let nt = self.triangles();
        let corner = |t: usize, j: usize| self.positions[self.indices[t * 3 + j] as usize];
        let lo: Vec<Vec3f> = (0..nt).map(|t| Vec3f::min_componentwise(Vec3f::min_componentwise(corner(t, 0), corner(t, 1)), corner(t, 2))).collect();
        let hi: Vec<Vec3f> = (0..nt).map(|t| Vec3f::max_componentwise(Vec3f::max_componentwise(corner(t, 0), corner(t, 1)), corner(t, 2))).collect();
        self.hierarchy = Hierarchy::build(&lo, &hi, run, cancelled);
        let leaf = |order: &[u32]| -> Vec<[Vec3f; 3]> {
            order.iter().map(|&t| {
                let (p0, p1, p2) = (corner(t as usize, 0), corner(t as usize, 1), corner(t as usize, 2));
                [p0, p1 - p0, p2 - p0]
            }).collect()
        };
        self.tris = leaf(&self.hierarchy.order);
        let mut slot_of = vec![0u32; nt];
        for (slot, &t) in self.hierarchy.order.iter().enumerate() {
            slot_of[t as usize] = slot as u32;
        }
        self.slot_of = slot_of;
        if self.sheets != 0 {
            // the solid triangles' own hierarchy: built over their boxes, its order turned back to the triangles' own
            let solid: Vec<u32> = (0..nt as u32).filter(|&t| !self.is_sheet(t as usize)).collect();
            let slo: Vec<Vec3f> = solid.iter().map(|&t| lo[t as usize]).collect();
            let shi: Vec<Vec3f> = solid.iter().map(|&t| hi[t as usize]).collect();
            let mut h = Hierarchy::build(&slo, &shi, run, cancelled);
            for t in h.order.iter_mut() {
                *t = solid[*t as usize];
            }
            let corners = leaf(&h.order);
            self.solid = Some((h, corners));
            self.grid = LeafGrid::new(self, run, cancelled);
        }
        self.positions = Vec::new();
    }

    /// Each triangle's corners (the prototype's frame) and whether it is a sheet's, handed to `f` in the hierarchy's
    /// leaf order.
    pub(crate) fn each_triangle(&self, f: &mut dyn FnMut([Vec3f; 3], bool)) {
        for (slot, &[p0, e1, e2]) in self.tris.iter().enumerate() {
            f([p0, p0 + e1, p0 + e2], self.is_sheet(self.hierarchy.order[slot] as usize));
        }
    }

    /// The share of the light a sheet passes on, per channel (its leaf grid's: none without sheets).
    pub(crate) fn sheet_pass(&self) -> Vec3f {
        self.grid.as_ref().map_or(Vec3f::default(), |g| g.pass)
    }

    /// The extinction of its foliage at `p` (its frame) per unit of its frame's length, through its leaf grid's level as
    /// coarse as `wide` (its frame's length): none without sheets or outside the grid.
    pub(crate) fn leaf_sigma(&self, p: Vec3f, wide: f32) -> f32 {
        self.grid.as_ref().map_or(0.0, |g| {
            let (cell, n, sigma) = g.level(wide);
            trilinear(sigma, n, g.min, 1.0 / cell, p)
        })
    }

    /// The nearest triangle the ray from `ro` along `rd` (the prototype's frame, any length: `t` in its units) meets
    /// nearer than `tmax`: (t, its leaf slot, u, v). With `any`, the first one found.
    fn cast(&self, ro: Vec3f, rd: Vec3f, tmax: f32, any: bool) -> Option<(f32, usize, f32, f32)> {
        cast_in(&self.hierarchy.nodes, &self.tris, ro, rd, tmax, any)
    }

    /// [`Self::cast`] over the solid triangles alone (all of them without sheets); the slot is the hierarchy's.
    fn cast_solid(&self, ro: Vec3f, rd: Vec3f, tmax: f32, any: bool) -> Option<(f32, usize, f32, f32)> {
        match &self.solid {
            Some((h, corners)) => cast_in(&h.nodes, corners, ro, rd, tmax, any).map(|(t, k, u, v)| (t, self.slot_of[h.order[k] as usize] as usize, u, v)),
            None => self.cast(ro, rd, tmax, any),
        }
    }
}

/// The nearest of `tris` (a hierarchy's leaf order) the ray meets nearer than `tmax` through `nodes`: (t, its slot,
/// u, v); with `any`, the first one found.
fn cast_in(nodes: &[Node], tris: &[[Vec3f; 3]], ro: Vec3f, rd: Vec3f, tmax: f32, any: bool) -> Option<(f32, usize, f32, f32)> {
    if nodes.is_empty() {
        return None;
    }
    let inv = vec3f(1.0 / rd.x, 1.0 / rd.y, 1.0 / rd.z);
    let mut best = tmax;
    let mut found = None;
    let mut stack = [0u32; 64];
    let mut depth = 1;
    let (mut c_nodes, mut c_tris) = (0u64, 0u64);
    while depth > 0 {
        depth -= 1;
        let node = nodes[stack[depth] as usize];
        c_nodes += 1;
        if !(box_entry(node.min, node.max, ro, inv) < best) {
            continue;
        }
        if node.count == 0 {
            let (a, b) = (node.first as usize, node.first as usize + 1);
            let (ta, tb) = (box_entry(nodes[a].min, nodes[a].max, ro, inv), box_entry(nodes[b].min, nodes[b].max, ro, inv));
            // the nearer child last, so it is searched first
            let (near, far, t_near, t_far) = if ta <= tb { (a, b, ta, tb) } else { (b, a, tb, ta) };
            if t_far < best {
                stack[depth] = far as u32;
                depth += 1;
            }
            if t_near < best {
                stack[depth] = near as u32;
                depth += 1;
            }
            continue;
        }
        for k in node.first as usize..(node.first + node.count) as usize {
            let [p0, e1, e2] = tris[k];
            c_tris += 1;
            if let Some((t, u, v)) = triangle_hit(ro, rd, p0, e1, e2) {
                if t < best {
                    best = t;
                    found = Some((t, k, u, v));
                    if any {
                        super::trace_count::add(super::trace_count::BOTTOM_NODES, c_nodes);
                        super::trace_count::add(super::trace_count::TRIS, c_tris);
                        return found;
                    }
                }
            }
        }
    }
    super::trace_count::add(super::trace_count::BOTTOM_NODES, c_nodes);
    super::trace_count::add(super::trace_count::TRIS, c_tris);
    found
}

/// Some of one instance's triangles (slots of its prototype's leaf order) in a hierarchy of their own, over the
/// prototype's own corners and edges: a cast of them tests each triangle as a cast of the whole instance does (the ray
/// turned into its frame, the same stored corner and edges), so a hit among them has the same bits. The eye's pass keeps
/// the triangles of an instance round the viewer it cannot lay on its tiles here (mesh_pass.rs `Laid`).
#[derive(Debug, Default)]
pub(crate) struct SlotSubset {
    nodes: Vec<Node>,
    /// The triangles in the hierarchy's leaf order: the prototype's stored corner and edges.
    tris: Vec<[Vec3f; 3]>,
    /// Each leaf entry's slot in the prototype's leaf order.
    slots: Vec<u32>,
    /// Their box in the map's frame, grown by a hair for the rounding of the turn and of a ray's entry: a look that does
    /// not enter it nearer than its best meets none of them nearer.
    pub(crate) world: (Vec3f, Vec3f),
}

impl SlotSubset {
    /// Instance `i`'s triangles at `slots` (its prototype's leaf order), built on the calling thread (a few at most).
    pub(crate) fn new(scene: &MeshScene, i: usize, slots: Vec<u32>) -> SlotSubset {
        let proto = &scene.prototypes[scene.instances[i].prototype as usize];
        let corners = |s: u32| {
            let [p0, e1, e2] = proto.tris[s as usize];
            [p0, p0 + e1, p0 + e2]
        };
        let lo: Vec<Vec3f> = slots.iter().map(|&s| corners(s).into_iter().fold(Vec3f::all(f32::INFINITY), Vec3f::min_componentwise)).collect();
        let hi: Vec<Vec3f> = slots.iter().map(|&s| corners(s).into_iter().fold(Vec3f::all(f32::NEG_INFINITY), Vec3f::max_componentwise)).collect();
        let serial = |n: usize, f: &(dyn Fn(usize) + Sync)| (0..n).for_each(f);
        let h = Hierarchy::build(&lo, &hi, &serial, &|| false);
        let inst = &scene.instances[i];
        let (mut wlo, mut whi) = (Vec3f::all(f32::INFINITY), Vec3f::all(f32::NEG_INFINITY));
        for &s in &slots {
            for c in corners(s) {
                let p = inst.to_world(c);
                wlo = Vec3f::min_componentwise(wlo, p);
                whi = Vec3f::max_componentwise(whi, p);
            }
        }
        let far = wlo.x.abs().max(wlo.y.abs()).max(wlo.z.abs()).max(whi.x.abs()).max(whi.y.abs()).max(whi.z.abs());
        let g = Vec3f::all(if far.is_finite() { 1.0e-4 * far + 1.0e-5 } else { 0.0 });
        let tris = h.order.iter().map(|&k| proto.tris[slots[k as usize] as usize]).collect();
        let slots = h.order.iter().map(|&k| slots[k as usize]).collect();
        SlotSubset { nodes: h.nodes, tris, slots, world: (wlo - g, whi + g) }
    }

    pub(crate) fn len(&self) -> usize {
        self.slots.len()
    }

    /// The nearest of them the ray from `ro` along `rd` (the map's frame) meets nearer than `tmax`, as instance `i`'s hit
    /// (what `MeshScene::hit_among` gives for it, over these triangles alone), and whether another of them met it within
    /// `tie` (a share of its distance) of that hit: two of them met at about one distance, which a cast down the whole
    /// instance may take in another order than this hierarchy does (its boxes are passed a share `tie` past the best, so
    /// such a rival is always tested).
    pub(crate) fn cast(&self, scene: &MeshScene, i: usize, ro: Vec3f, rd: Vec3f, tmax: f32, tie: f32) -> (Option<MeshHit>, bool) {
        if self.slots.is_empty() || self.nodes.is_empty() {
            return (None, false);
        }
        super::trace_count::add(super::trace_count::ENTERED, 1);
        let inst = &scene.instances[i];
        let proto = &scene.prototypes[inst.prototype as usize];
        let (ro, rd) = (inst.to_local(ro), inst.dir_to_local(rd));
        let inv = vec3f(1.0 / rd.x, 1.0 / rd.y, 1.0 / rd.z);
        let reach = |best: f32| if best > 0.0 && best.is_finite() { best + tie * best } else { best };
        let (mut best, mut found, mut rival) = (tmax, None, false);
        let mut stack = [0u32; 64];
        let mut depth = 1;
        let (mut c_nodes, mut c_tris) = (0u64, 0u64);
        while depth > 0 {
            depth -= 1;
            let node = self.nodes[stack[depth] as usize];
            c_nodes += 1;
            let far = reach(best);
            if !(box_entry(node.min, node.max, ro, inv) < far) {
                continue;
            }
            if node.count == 0 {
                let (a, b) = (node.first as usize, node.first as usize + 1);
                let (ta, tb) = (box_entry(self.nodes[a].min, self.nodes[a].max, ro, inv), box_entry(self.nodes[b].min, self.nodes[b].max, ro, inv));
                // the nearer child last, so it is searched first
                let (near, farther, t_near, t_far) = if ta <= tb { (a, b, ta, tb) } else { (b, a, tb, ta) };
                if t_far < far {
                    stack[depth] = farther as u32;
                    depth += 1;
                }
                if t_near < far {
                    stack[depth] = near as u32;
                    depth += 1;
                }
                continue;
            }
            for k in node.first as usize..(node.first + node.count) as usize {
                let [p0, e1, e2] = self.tris[k];
                c_tris += 1;
                if let Some((t, u, v)) = triangle_hit(ro, rd, p0, e1, e2) {
                    if t < best {
                        // (the one it replaces was met a hair farther: a rival)
                        rival = rival || (found.is_some() && best - t <= tie * best);
                        best = t;
                        found = Some((t, k, u, v));
                    } else if found.is_some() && t - best <= tie * best {
                        rival = true;
                    }
                }
            }
        }
        super::trace_count::add(super::trace_count::BOTTOM_NODES, c_nodes);
        super::trace_count::add(super::trace_count::TRIS, c_tris);
        let hit = found.map(|(t, k, u, v)| {
            let slot = self.slots[k];
            MeshHit { t, instance: i as u32, triangle: proto.hierarchy.order[slot as usize], slot, u, v }
        });
        (hit, rival)
    }
}

/// How many cells a leaf grid has along its prototype's longest side (`LeafGrid`): a crown of 10 m in cells of about
/// 10 cm, about the sun's penumbra under a crown 8 m up, so its shade keeps the gaps between its leaves' clumps and sprays
/// (at 20 cm the shade was bands without them).
const GRID_CELLS: f32 = 96.0;
/// A leaf grid's cells are never finer than this (metres in the prototype's frame): a shrub a few metres across takes
/// cells as fine as its shade can show (the sun's penumbra under it is a centimetre or two, its leaves' clumps a
/// decimetre), not 96 of them along its side, which would cost as much memory as a tree's.
const GRID_CELL_LEAST: f32 = 0.08;
/// The share of a sheet's area that stands across a ray, on average over the ways its leaves face (the projection
/// of leaves turned every way: one half).
const LEAF_PROJECTION: f32 = 0.5;
/// The looks each cell of a leaf grid takes at the sky over it (its sky visibility).
const GRID_SKY_LOOKS: usize = 8;
/// The looks a leaf grid's density is made to cover what the leaves cover by (`LeafGrid::new`).
const CALIBRATION_LOOKS: usize = 512;

/// A prototype's foliage as a coarse volume: its sheets' area per cell (the leaf area density), the light a ray keeps
/// through it, and what a crown is from afar. Built once per prototype from its sheet triangles (each splatted over
/// the cells round it by points spread over its area), in its own frame.
#[derive(Debug)]
struct LeafGrid {
    min: Vec3f,
    cell: f32,
    n: [usize; 3],
    /// The extinction per unit of the frame's length: the sheets' area per volume, LEAF_PROJECTION of it across.
    sigma: Vec<f32>,
    /// The same at coarser cells, each level's twice the one before (cell, cells along each side, extinction): light
    /// that spreads as it goes (the key's disc, a bounce ray's lobe) is taken through the level as coarse as its
    /// spread over the distance it has come, a crown far along a ray a few cells.
    coarse: Vec<(f32, [usize; 3], Vec<f32>)>,
    /// The share of the sky (cosine-weighted, round the frame's up) a point in the cell sees past the foliage.
    sky: Vec<f32>,
    /// The sheets' parameters there, by their area, and the sheet material with the most area in the prototype.
    params: Vec<[f32; 4]>,
    material: u8,
    /// The share of the light falling on a sheet that it passes on through it, per channel (its surface's
    /// translucency on average, set by the scene: `MeshScene::new`).
    pass: Vec3f,
}

impl LeafGrid {
    /// The grid of `proto`'s sheets (None without any): cells GRID_CELLS along its sheets' longest side, none finer than
    /// GRID_CELL_LEAST.
    fn new(proto: &Prototype, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &dyn Fn() -> bool) -> Option<LeafGrid> {
        let nt = proto.triangles();
        let corner = |t: usize, j: usize| proto.positions[proto.indices[t * 3 + j] as usize];
        let (mut lo, mut hi) = (Vec3f::all(f32::INFINITY), Vec3f::all(f32::NEG_INFINITY));
        let mut any = false;
        for t in (0..nt).filter(|&t| proto.is_sheet(t)) {
            for j in 0..3 {
                lo = Vec3f::min_componentwise(lo, corner(t, j));
                hi = Vec3f::max_componentwise(hi, corner(t, j));
            }
            any = true;
        }
        if !any {
            return None;
        }
        let ext = hi - lo;
        let cell = (ext.x.max(ext.y).max(ext.z) / GRID_CELLS).max(GRID_CELL_LEAST);
        // (a cell of margin all round, so the splat's spread stays inside)
        let min = lo - Vec3f::all(cell);
        let n = [ext.x, ext.y, ext.z].map(|e| (e / cell).ceil() as usize + 2);
        let count = n[0] * n[1] * n[2];
        let mut area = vec![0.0f32; count];
        let mut params = vec![[0.0f32; 4]; count];
        let mut by_material = [0.0f32; 64];
        for t in (0..nt).filter(|&t| proto.is_sheet(t)) {
            let (p0, p1, p2) = (corner(t, 0), corner(t, 1), corner(t, 2));
            let a = 0.5 * Vec3f::cross(p1 - p0, p2 - p0).length();
            if !(a > 0.0) {
                continue;
            }
            let attr = [0, 1, 2].map(|j| proto.attrs[proto.indices[t * 3 + j] as usize]);
            by_material[attr[0].material as usize % 64] += a;
            // points over the triangle, a few a cell's area, each splatted over the eight cells round it
            let k = ((a / (cell * cell) * 4.0).ceil() as usize).clamp(1, 64);
            let share = a / k as f32;
            for s in 0..k {
                let (mut u, mut v) = (((s as f32 + 0.5) * 0.754_877_7).fract(), ((s as f32 + 0.5) * 0.569_840_3).fract());
                if u + v > 1.0 {
                    (u, v) = (1.0 - u, 1.0 - v);
                }
                let p = p0 + (p1 - p0) * u + (p2 - p0) * v;
                let w = 1.0 - u - v;
                let pr = [0, 1, 2, 3].map(|c| attr[0].params[c] * w + attr[1].params[c] * u + attr[2].params[c] * v);
                let f = (p - min) * (1.0 / cell) - Vec3f::all(0.5);
                let (ix, iy, iz) = (f.x.floor(), f.y.floor(), f.z.floor());
                let (fx, fy, fz) = (f.x - ix, f.y - iy, f.z - iz);
                for c in 0..8 {
                    let (dx, dy, dz) = (c & 1, c >> 1 & 1, c >> 2 & 1);
                    let (x, y, z) = (ix as i64 + dx as i64, iy as i64 + dy as i64, iz as i64 + dz as i64);
                    if x < 0 || y < 0 || z < 0 || x >= n[0] as i64 || y >= n[1] as i64 || z >= n[2] as i64 {
                        continue;
                    }
                    let wt = (if dx == 1 { fx } else { 1.0 - fx }) * (if dy == 1 { fy } else { 1.0 - fy }) * (if dz == 1 { fz } else { 1.0 - fz }) * share;
                    let i = (z as usize * n[1] + y as usize) * n[0] + x as usize;
                    area[i] += wt;
                    for q in 0..4 {
                        params[i][q] += wt * pr[q];
                    }
                }
            }
        }
        let volume = cell * cell * cell;
        let sigma: Vec<f32> = area.iter().map(|&a| LEAF_PROJECTION * a / volume).collect();
        for (p, &a) in params.iter_mut().zip(&area) {
            if a > 0.0 {
                *p = p.map(|q| q / a);
            }
        }
        let material = (0..64).max_by(|&a, &b| by_material[a].total_cmp(&by_material[b])).unwrap_or(0) as u8;
        let mut grid = LeafGrid { min, cell, n, sigma, coarse: Vec::new(), sky: Vec::new(), params, material, pass: Vec3f::default() };
        // the density made to cover what the leaves cover: leaves grow in clumps and in the planes of their sprays, so
        // the share of a look they take is not what the same area spread evenly would take (a spray seen square on
        // covers all its leaflets' area). Looks through the box every way, at points spread over it: the share the
        // sheets meet (past the solid parts in the way: they are cast exactly, never through the grid), and the scale
        // of the density whose mean cover over the same looks is that share
        let (lo, hi) = (min, grid.max());
        let reach = (hi - lo).length();
        let meets_sheet = |o: Vec3f, d: Vec3f| {
            let mut from = 0.0f32;
            while let Some((t, slot, _, _)) = proto.cast(o + d * from, d, f32::INFINITY, false) {
                if proto.is_sheet(proto.hierarchy.order[slot] as usize) {
                    return true;
                }
                from += t + 1.0e-4 * reach;
            }
            false
        };
        let mut met = 0usize;
        let mut depths = Vec::with_capacity(CALIBRATION_LOOKS);
        for i in 0..CALIBRATION_LOOKS {
            let q = i as f32 + 0.5;
            let z = 1.0 - 2.0 * q / CALIBRATION_LOOKS as f32;
            let r = (1.0 - z * z).max(0.0).sqrt();
            let a = q * 2.399_963;
            let d = vec3f(r * a.cos(), z, r * a.sin());
            let aim = lo + vec3f((q * 0.754_877_7).fract() * (hi.x - lo.x), (q * 0.569_840_3).fract() * (hi.y - lo.y), (q * 0.438_579_6).fract() * (hi.z - lo.z));
            let o = aim - d * reach;
            if meets_sheet(o, d) {
                met += 1;
            }
            depths.push(grid.depth(o, d, 0.0, f32::INFINITY, 0.0));
        }
        let share = met as f32 / CALIBRATION_LOOKS as f32;
        let cover = |k: f32| depths.iter().map(|&t| 1.0 - (-k * t).exp()).sum::<f32>() / CALIBRATION_LOOKS as f32;
        if share > 0.0 && cover(1.0) > 0.0 {
            let (mut a, mut b) = (1.0e-2f32, 1.0e2f32);
            for _ in 0..40 {
                let m = (a * b).sqrt();
                if cover(m) < share {
                    a = m;
                } else {
                    b = m;
                }
            }
            let k = (a * b).sqrt();
            for s in grid.sigma.iter_mut() {
                *s *= k;
            }
        }
        // the coarser levels: each cell the mean of the eight below it, while each side keeps four cells or more
        let (mut c, mut nn, mut below) = (cell, n, grid.sigma.clone());
        while nn.iter().all(|&k| k >= 8) {
            let up = nn.map(|k| k.div_ceil(2));
            let mut level = vec![0.0f32; up[0] * up[1] * up[2]];
            for z in 0..nn[2] {
                for y in 0..nn[1] {
                    for x in 0..nn[0] {
                        level[(z / 2 * up[1] + y / 2) * up[0] + x / 2] += 0.125 * below[(z * nn[1] + y) * nn[0] + x];
                    }
                }
            }
            c *= 2.0;
            nn = up;
            grid.coarse.push((c, nn, level.clone()));
            below = level;
        }
        // each cell's sky: cosine-spread looks up through the foliage, from a little past its own leaves
        let looks: Vec<Vec3f> = (0..GRID_SKY_LOOKS)
            .map(|i| {
                let r = ((i as f32 + 0.5) / GRID_SKY_LOOKS as f32).sqrt();
                let a = i as f32 * 2.399_963;
                vec3f(r * a.cos(), (1.0 - r * r).max(0.0).sqrt(), r * a.sin())
            })
            .collect();
        // (a slice of cells a worker; only cells with leaves within a cell of them, the only ones a leaf reads; marched a
        // cell a step through the nearest cells: the sky is the mean of several looks)
        let at = |x: i64, y: i64, z: i64| -> f32 {
            if x < 0 || y < 0 || z < 0 || x >= n[0] as i64 || y >= n[1] as i64 || z >= n[2] as i64 {
                return 0.0;
            }
            grid.sigma[(z as usize * n[1] + y as usize) * n[0] + x as usize]
        };
        let slice = |z: usize| -> Vec<f32> {
            let mut out = Vec::with_capacity(n[0] * n[1]);
            for y in 0..n[1] {
                for x in 0..n[0] {
                    let (xi, yi, zi) = (x as i64, y as i64, z as i64);
                    let near = (-1..=1).any(|dz| (-1..=1).any(|dy| (-1..=1).any(|dx| at(xi + dx, yi + dy, zi + dz) > 0.0)));
                    if !near {
                        out.push(1.0);
                        continue;
                    }
                    let mut open = 0.0f32;
                    for d in &looks {
                        let mut tau = 0.0f32;
                        let mut k = 1.0f32;
                        loop {
                            let q = vec3f(x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5) + *d * k;
                            let (qx, qy, qz) = (q.x.floor() as i64, q.y.floor() as i64, q.z.floor() as i64);
                            if qx < 0 || qy < 0 || qz < 0 || qx >= n[0] as i64 || qy >= n[1] as i64 || qz >= n[2] as i64 {
                                break;
                            }
                            tau += at(qx, qy, qz) * cell;
                            k += 1.0;
                        }
                        open += (-tau).exp();
                    }
                    out.push(open / GRID_SKY_LOOKS as f32);
                }
            }
            out
        };
        let slices: Vec<OnceLock<Vec<f32>>> = (0..n[2]).map(|_| OnceLock::new()).collect();
        run(n[2], &|z| {
            let _ = slices[z].set(slice(z));
        });
        // (a slice a worker skipped is made here, unless the build was called off: then the scene is not kept)
        let mut sky = Vec::with_capacity(count);
        for (z, done) in slices.iter().enumerate() {
            match done.get() {
                Some(row) => sky.extend_from_slice(row),
                None if cancelled() => return None,
                None => sky.extend(slice(z)),
            }
        }
        grid.sky = sky;
        Some(grid)
    }

    /// The grid's far corner.
    fn max(&self) -> Vec3f {
        self.min + vec3f(self.n[0] as f32, self.n[1] as f32, self.n[2] as f32) * self.cell
    }

    /// The cells' corner weights round `p` (trilinear, from the cells' middles): (index, weight) of the eight, none
    /// outside.
    fn corners(&self, p: Vec3f) -> impl Iterator<Item = (usize, f32)> + '_ {
        let f = (p - self.min) * (1.0 / self.cell) - Vec3f::all(0.5);
        let (ix, iy, iz) = (f.x.floor(), f.y.floor(), f.z.floor());
        let (fx, fy, fz) = (f.x - ix, f.y - iy, f.z - iz);
        let n = self.n;
        (0..8).filter_map(move |c| {
            let (dx, dy, dz) = (c & 1, c >> 1 & 1, c >> 2 & 1);
            let (x, y, z) = (ix as i64 + dx, iy as i64 + dy, iz as i64 + dz);
            if x < 0 || y < 0 || z < 0 || x >= n[0] as i64 || y >= n[1] as i64 || z >= n[2] as i64 {
                return None;
            }
            let w = (if dx == 1 { fx } else { 1.0 - fx }) * (if dy == 1 { fy } else { 1.0 - fy }) * (if dz == 1 { fz } else { 1.0 - fz });
            Some(((z as usize * n[1] + y as usize) * n[0] + x as usize, w))
        })
    }

    fn sigma_at(&self, p: Vec3f) -> f32 {
        trilinear(&self.sigma, self.n, self.min, 1.0 / self.cell, p)
    }

    fn sky_at(&self, p: Vec3f) -> f32 {
        let (mut s, mut wsum) = (0.0f32, 0.0f32);
        for (i, w) in self.corners(p) {
            s += self.sky[i] * w;
            wsum += w;
        }
        if wsum > 0.0 { s + (1.0 - wsum) } else { 1.0 }
    }

    /// The parameters there: the cells' by their leaves' area.
    fn params_at(&self, p: Vec3f) -> [f32; 4] {
        let (mut s, mut wsum) = ([0.0f32; 4], 0.0f32);
        for (i, w) in self.corners(p) {
            let w = w * self.sigma[i];
            for q in 0..4 {
                s[q] += self.params[i][q] * w;
            }
            wsum += w;
        }
        if wsum > 0.0 { s.map(|q| q / wsum) } else { s }
    }

    /// The way out of the foliage at `p`: down the leaf density's slope (unit; `fallback` where it is flat).
    fn outward(&self, p: Vec3f, fallback: Vec3f) -> Vec3f {
        let c = self.cell;
        let g = vec3f(
            self.sigma_at(p + vec3f(c, 0.0, 0.0)) - self.sigma_at(p - vec3f(c, 0.0, 0.0)),
            self.sigma_at(p + vec3f(0.0, c, 0.0)) - self.sigma_at(p - vec3f(0.0, c, 0.0)),
            self.sigma_at(p + vec3f(0.0, 0.0, c)) - self.sigma_at(p - vec3f(0.0, 0.0, c)),
        );
        if g.length() > 1.0e-6 { -g.normalize() } else { fallback }
    }

    /// Where the ray from `o` along `d` (the frame's units, any length: `t` in the caller's) is inside the grid's
    /// box: (from, to), clipped to `t0`..`t1`; None where it misses.
    fn span(&self, o: Vec3f, d: Vec3f, t0: f32, t1: f32) -> Option<(f32, f32)> {
        let (lo, hi) = (self.min, self.max());
        let (mut a, mut b) = (t0, t1);
        for (o, d, lo, hi) in [(o.x, d.x, lo.x, hi.x), (o.y, d.y, lo.y, hi.y), (o.z, d.z, lo.z, hi.z)] {
            if d.abs() < 1.0e-12 {
                if o < lo || o > hi {
                    return None;
                }
                continue;
            }
            let (ta, tb) = ((lo - o) / d, (hi - o) / d);
            a = a.max(ta.min(tb));
            b = b.min(ta.max(tb));
        }
        if a < b { Some((a, b)) } else { None }
    }

    /// The optical depth of the foliage along the ray from `o` along `d` (the frame's units, any length: `t` in the
    /// caller's) from its start on (`skip` of the frame's length past it: a leaf's own cell) to `t1`, for light
    /// spreading `spread` radians (its cone's width: the key's disc, a bounce ray's lobe): through the level whose
    /// cells are as wide as that spread over the distance to the grid, in steps of half a cell, the density read at
    /// each step's middle.
    fn depth(&self, o: Vec3f, d: Vec3f, skip: f32, t1: f32, spread: f32) -> f32 {
        let len = d.length();
        if !(len > 0.0) {
            return 0.0;
        }
        let Some((a, b)) = self.span(o, d, skip / len, t1) else { return 0.0 };
        let (cell, n, sigma) = self.level(a.max(0.0) * len * spread);
        let step = 0.5 * cell / len;
        let steps = ((b - a) / step).ceil().max(1.0) as usize;
        let dt = (b - a) / steps as f32;
        let inv = 1.0 / cell;
        let mut tau = 0.0f32;
        for s in 0..steps {
            tau += trilinear(sigma, n, self.min, inv, o + d * (a + (s as f32 + 0.5) * dt));
        }
        tau * dt * len
    }

    /// The coarsest level whose cells are no wider than `wide` (the frame's length; the finest where none is): its
    /// cell, its cells along each side and its extinction.
    fn level(&self, wide: f32) -> (f32, [usize; 3], &[f32]) {
        let (mut cell, mut n, mut sigma) = (self.cell, self.n, self.sigma.as_slice());
        for (c, nn, level) in &self.coarse {
            if *c > wide {
                break;
            }
            (cell, n, sigma) = (*c, *nn, level.as_slice());
        }
        (cell, n, sigma)
    }

    /// The light kept through optical depth `tau`, per channel: each leaf passes `pass` of it on.
    fn keep(&self, tau: f32) -> Vec3f {
        vec3f((-tau * (1.0 - self.pass.x)).exp(), (-tau * (1.0 - self.pass.y)).exp(), (-tau * (1.0 - self.pass.z)).exp())
    }
}

/// The trilinear value of `cells` (`n` along each side, cells `1 / inv` wide from `min`, read at their middles) at `p`;
/// none past the outer cells' middles (a grid's outer cells are empty).
#[inline]
fn trilinear(cells: &[f32], n: [usize; 3], min: Vec3f, inv: f32, p: Vec3f) -> f32 {
    let (fx, fy, fz) = ((p.x - min.x) * inv - 0.5, (p.y - min.y) * inv - 0.5, (p.z - min.z) * inv - 0.5);
    if !(fx >= 0.0 && fy >= 0.0 && fz >= 0.0) {
        return 0.0;
    }
    let (ix, iy, iz) = (fx as usize, fy as usize, fz as usize);
    if ix + 1 >= n[0] || iy + 1 >= n[1] || iz + 1 >= n[2] {
        return 0.0;
    }
    let (ax, ay, az) = (fx - ix as f32, fy - iy as f32, fz - iz as f32);
    let (sy, sz) = (n[0], n[0] * n[1]);
    let i = iz * sz + iy * sy + ix;
    let lx = |j: usize| cells[j] + (cells[j + 1] - cells[j]) * ax;
    let (c00, c10, c01, c11) = (lx(i), lx(i + sy), lx(i + sz), lx(i + sy + sz));
    let c0 = c00 + (c10 - c00) * ay;
    let c1 = c01 + (c11 - c01) * ay;
    c0 + (c1 - c0) * az
}

impl Prototype {
    /// [`MeshScene::within_cone`] in the prototype's frame: the cone from `o` round unit `u`, its half-angle's sine and
    /// tangent.
    fn within_cone(&self, o: Vec3f, u: Vec3f, sin_half: f32, tan_half: f32) -> bool {
        let nodes = &self.hierarchy.nodes;
        if nodes.is_empty() {
            return false;
        }
        // the cone's own frame: its axis and two directions square to it
        let a = if u.x.abs() > 0.9 { vec3f(0.0, 1.0, 0.0) } else { vec3f(1.0, 0.0, 0.0) };
        let e1 = Vec3f::cross(a, u).normalize();
        let e2 = Vec3f::cross(u, e1);
        let mut stack = [0u32; 64];
        let mut depth = 1;
        while depth > 0 {
            depth -= 1;
            let node = nodes[stack[depth] as usize];
            if !sphere_in_cone(node.min, node.max, o, u, sin_half) {
                continue;
            }
            if node.count == 0 {
                stack[depth] = node.first;
                stack[depth + 1] = node.first + 1;
                depth += 2;
                continue;
            }
            for k in node.first as usize..(node.first + node.count) as usize {
                let [p0, ed1, ed2] = self.tris[k];
                let corners = [p0 - o, p0 + ed1 - o, p0 + ed2 - o];
                let ahead = corners.map(|c| c.dot(u));
                if ahead.iter().all(|&z| z <= 0.0) {
                    continue;
                }
                if ahead.iter().any(|&z| z <= 1.0e-6) {
                    // (a triangle reaching behind the cone's apex: taken)
                    return true;
                }
                // through the cone's projection onto the plane a metre along its axis: the cone is a circle there
                // and the triangle a triangle; they meet if the circle's middle is inside it or an edge comes nearer
                // to it than the circle's radius
                let p = [0, 1, 2].map(|j| (corners[j].dot(e1) / ahead[j], corners[j].dot(e2) / ahead[j]));
                let mut inside = 0i32;
                let mut near = false;
                for j in 0..3 {
                    let (x0, y0) = p[j];
                    let (x1, y1) = p[(j + 1) % 3];
                    let cross = x0 * y1 - y0 * x1;
                    inside += if cross > 0.0 { 1 } else if cross < 0.0 { -1 } else { 0 };
                    let (dx, dy) = (x1 - x0, y1 - y0);
                    let l2 = dx * dx + dy * dy;
                    let t = if l2 > 0.0 { (-(x0 * dx + y0 * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
                    let (cx, cy) = (x0 + dx * t, y0 + dy * t);
                    if cx * cx + cy * cy <= tan_half * tan_half {
                        near = true;
                    }
                }
                if near || inside.abs() == 3 {
                    return true;
                }
            }
        }
        false
    }
}

/// Whether the sphere round the box `min`..`max` comes within the cone from `o` round unit `u` (its half-angle's sine
/// `sin_half`): the angle off the axis to its middle against the half-angle and the angle the sphere spans.
fn sphere_in_cone(min: Vec3f, max: Vec3f, o: Vec3f, u: Vec3f, sin_half: f32) -> bool {
    let c = (min + max) * 0.5 - o;
    let r = (max - min).length() * 0.5;
    let l = c.length();
    if l <= r {
        return true;
    }
    let reach = sin_half.asin() + (r / l).asin();
    reach >= std::f32::consts::FRAC_PI_2 || c.dot(u) >= l * reach.cos()
}

/// A prototype set down in the map's frame (metres from the camera, y up, the ground at -eye): a point of the
/// prototype's frame at `l` stands at `foot + axes[0] l.x scale.x + axes[1] l.y scale.y + axes[2] l.z scale.z`. The axes
/// are unit and square to each other (a turn, a lean); the scale may differ along each (a stretched stone, a squat
/// bush).
#[derive(Clone, Copy, Debug)]
pub struct Instance {
    pub prototype: u32,
    pub foot: Vec3f,
    pub axes: [Vec3f; 3],
    pub scale: Vec3f,
    pub seed: u32,
}

impl Instance {
    /// Standing at `foot`, turned `yaw` radians about the vertical (from +x toward -z: counter-clockwise seen from
    /// above), then leaning `lean` radians toward the level direction `toward` radians round from +x, at `scale`.
    pub fn standing(prototype: u32, foot: Vec3f, yaw: f32, lean: f32, toward: f32, scale: f32, seed: u32) -> Instance {
        let (s, c) = yaw.sin_cos();
        let turned = [vec3f(c, 0.0, -s), vec3f(0.0, 1.0, 0.0), vec3f(s, 0.0, c)];
        // the lean: a turn by `lean` about the level axis square to `toward`, which carries up toward it
        let dir = vec3f(toward.cos(), 0.0, -toward.sin());
        let axis = Vec3f::cross(vec3f(0.0, 1.0, 0.0), dir);
        let (ls, lc) = lean.sin_cos();
        let rotate = |v: Vec3f| v * lc + Vec3f::cross(axis, v) * ls + axis * (axis.dot(v) * (1.0 - lc));
        Instance { prototype, foot, axes: turned.map(rotate), scale: Vec3f::all(if scale > 0.0 { scale } else { 1.0 }), seed }
    }

    /// This instance stretched by `by` along its prototype's own axes (x, y, z; each over 0).
    pub fn stretched(mut self, by: Vec3f) -> Instance {
        let k = |s: f32, b: f32| if b > 0.0 { s * b } else { s };
        self.scale = vec3f(k(self.scale.x, by.x), k(self.scale.y, by.y), k(self.scale.z, by.z));
        self
    }

    /// Its size on the whole: the mean of its scales (the geometric one).
    pub fn size(&self) -> f32 {
        (self.scale.x * self.scale.y * self.scale.z).cbrt()
    }

    /// The least and the most of its scales.
    pub fn least_scale(&self) -> f32 {
        self.scale.x.min(self.scale.y).min(self.scale.z)
    }

    pub fn most_scale(&self) -> f32 {
        self.scale.x.max(self.scale.y).max(self.scale.z)
    }

    /// A world point in the prototype's frame.
    pub fn to_local(&self, p: Vec3f) -> Vec3f {
        self.dir_to_local(p - self.foot)
    }

    /// A world direction in the prototype's frame, scaled with it (so a cast's `t` stays the world's).
    fn dir_to_local(&self, d: Vec3f) -> Vec3f {
        vec3f(self.axes[0].dot(d) / self.scale.x, self.axes[1].dot(d) / self.scale.y, self.axes[2].dot(d) / self.scale.z)
    }

    /// A direction of the prototype's frame in the world (the turn alone).
    pub fn dir_to_world(&self, v: Vec3f) -> Vec3f {
        self.axes[0] * v.x + self.axes[1] * v.y + self.axes[2] * v.z
    }

    /// A normal of the prototype's frame in the world (the turn and the scale's inverse: square to the stretched
    /// faces; not unit).
    pub fn normal_to_world(&self, n: Vec3f) -> Vec3f {
        self.axes[0] * (n.x / self.scale.x) + self.axes[1] * (n.y / self.scale.y) + self.axes[2] * (n.z / self.scale.z)
    }

    pub fn to_world(&self, l: Vec3f) -> Vec3f {
        self.foot + self.axes[0] * (l.x * self.scale.x) + self.axes[1] * (l.y * self.scale.y) + self.axes[2] * (l.z * self.scale.z)
    }
}

/// Where a cast met a scene: how far along the ray (its units), which instance, which triangle of its prototype (its
/// index as made), and the barycentric u and v there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeshHit {
    pub t: f32,
    pub instance: u32,
    pub triangle: u32,
    /// Where the triangle sits in its prototype's leaf order.
    slot: u32,
    pub u: f32,
    pub v: f32,
}

/// What a surface function is handed at a hit: the point (map frame) and the same point in its prototype's frame, the
/// shading normal (interpolated, unit, toward the ray), the face's own normal (toward the ray), the attributes there
/// (the first corner's material; the parameters interpolated), the instance's seed, and the footprint (how wide the
/// lookup's sample is at that distance, in the prototype's own units as `local` is: detail finer than it is to be left
/// out, not aliased), and the prototype's x, y and z axes in the map frame (the instance's turn: a bump laid out along
/// the prototype's axes bends the map frame's normal along these).
#[derive(Clone, Copy, Debug)]
pub struct SurfacePoint {
    pub p: Vec3f,
    pub local: Vec3f,
    pub n: Vec3f,
    pub face: Vec3f,
    pub material: u8,
    pub params: [f32; 4],
    pub seed: u32,
    pub footprint: f32,
    pub axes: [Vec3f; 3],
}

/// The axes of a frame that is the map's own ([`SurfacePoint::axes`] where the prototype is not turned).
pub const UNTURNED: [Vec3f; 3] = [Vec3f { x: 1.0, y: 0.0, z: 0.0 }, Vec3f { x: 0.0, y: 1.0, z: 0.0 }, Vec3f { x: 0.0, y: 0.0, z: 1.0 }];

/// A surface at a hit: its albedo (linear RGB), its shading normal (the hit's, or bumped: unit, on the ray's side), its
/// roughness (GGX alpha) and specular reflectance at normal incidence, and how much of the light on its back it passes
/// on to its front, per channel (a leaf's translucency, tinted by what it passes: none for an opaque body). A sheet's
/// translucency is also the share of the light its leaves let through to what lies behind (`Prototype::with_sheets`).
#[derive(Clone, Copy, Debug)]
pub struct Surface {
    pub albedo: Vec3f,
    pub normal: Vec3f,
    pub rough: f32,
    pub specular: f32,
    pub translucent: Vec3f,
}

/// A look met by a crown seen as its leaf grid rather than its leaves (`MeshScene::stand_in`): the share of the look
/// its foliage takes (by luminance), how far along the look the half of that is reached, the instance, and the
/// point there in its prototype's frame.
#[derive(Clone, Copy, Debug)]
pub struct VolumeHit {
    pub alpha: f32,
    pub t: f32,
    pub instance: u32,
    local: Vec3f,
}

/// A thin straight piece seen by its true area rather than through its triangles (a wire, a far tower's member: parts
/// far under a texel, which a lookup's rays would meet only by chance): from `a` to `b` in the map's frame, `wide`
/// metres across, round in section. A wire's sag is a run of these sharing one `id`; the surface function gives it
/// its surface from its `material`, `params` and `seed` as it does a hit's (mesh_pass.rs draws them by their area and
/// lights them as a round bar: the mean of its lit and its shaded side).
#[derive(Clone, Copy, Debug)]
pub struct ThinLine {
    pub a: Vec3f,
    pub b: Vec3f,
    pub wide: f32,
    pub material: u8,
    pub params: [f32; 2],
    pub seed: u32,
    /// The pieces of one line (a wire's run) share it: where two of them meet a texel, it takes the nearer, not both.
    pub id: u32,
}

/// The function a scene's hits are given their surface by.
pub type SurfaceFn = dyn Fn(&SurfacePoint) -> Surface + Send + Sync;

/// Prototypes, their instances, the hierarchy over the instances and the surface function: a scene, built once per
/// change of its objects (on a worker) and shared by every bake of it.
pub struct MeshScene {
    /// Built (`build_prototypes`), and shared with the other scenes built of them.
    prototypes: Vec<Arc<Prototype>>,
    instances: Vec<Instance>,
    /// Each instance's world box.
    boxes: Vec<(Vec3f, Vec3f)>,
    top: Hierarchy,
    surface: Arc<SurfaceFn>,
    lines: Vec<ThinLine>,
    /// Where the ground it stands on lies under (x, z): its height in the map's frame (`with_ground`).
    ground: Option<Arc<GroundFn>>,
    /// What it leaves of the key's light on the ground, made for the key last asked for (`sun_maps`: a map's bakes all
    /// ask for the same), and of the sky's (`ground_sky`, the same for every key).
    sun_maps: std::sync::Mutex<Option<Arc<super::mesh_light::SunMaps>>>,
    ground_sky: std::sync::Mutex<Option<Arc<super::mesh_light::GroundSky>>>,
    /// Its triangles laid on the tiles of the maps of the last LAID_KEPT sizes and turns a pass drew it over, newest
    /// first (`mesh_pass::Laid`: a held drag's steps, a released bake, its antialiasing pass and an export of one size
    /// draw the same scene; an older size is laid again when it comes back).
    laid: std::sync::Mutex<Vec<Arc<super::mesh_pass::Laid>>>,
    /// The looks the last keeping pass over it cast (`mesh_pass::MeshCover`): a pass under another light with the same
    /// map size, turn, quality and `MeshLight::looks_key` shades them again instead of casting them (`kept_cover`).
    cover: std::sync::Mutex<Option<Arc<super::mesh_pass::MeshCover>>>,
}

/// How many maps' sizes and turns a scene keeps its laid triangles for (`MeshScene::kept_laid`): the held drag's and
/// the released bake's.
const LAID_KEPT: usize = 2;

/// The height of the ground a scene stands on at (x, z), in the map's frame.
pub type GroundFn = dyn Fn(f32, f32) -> f32 + Send + Sync;

impl std::fmt::Debug for MeshScene {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MeshScene").field("prototypes", &self.prototypes.len()).field("instances", &self.instances.len()).field("triangles", &self.triangles()).field("lines", &self.lines.len()).finish()
    }
}

impl MeshScene {
    /// The scene of `prototypes` set down as `instances` (an instance of a prototype that is not there is dropped), lit
    /// by `surface`. The hierarchies and the leaf grids are built here: the prototypes up to SERIAL_ITEMS triangles
    /// each whole on a worker of `run`, all at once, a larger one's parts spread over them, then the one over the
    /// instances. None once `cancelled` (asked between the steps; `run`
    /// stops its own workers): a worker that skipped a part is not made up for here then.
    pub fn new(prototypes: Vec<Prototype>, instances: Vec<Instance>, surface: Arc<SurfaceFn>, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &dyn Fn() -> bool) -> Option<MeshScene> {
        let prototypes = Self::build_prototypes(prototypes, &*surface, run, cancelled)?;
        Self::of_built(prototypes, instances, surface, run, cancelled)
    }

    /// `prototypes` built as `new` builds them (their hierarchies and leaf grids, each grid passing what its sheets'
    /// `surface` passes), to be shared by the scenes set down from them (`of_built`); None once `cancelled`.
    pub fn build_prototypes(mut prototypes: Vec<Prototype>, surface: &SurfaceFn, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &dyn Fn() -> bool) -> Option<Vec<Arc<Prototype>>> {
        // the small prototypes, a worker each (each slot is taken and put back by the one worker that builds it: its
        // lock is never contended)
        let small: Vec<usize> = (0..prototypes.len()).filter(|&i| prototypes[i].triangles() <= SERIAL_ITEMS).collect();
        let slots: Vec<std::sync::Mutex<Option<Prototype>>> = small.iter().map(|&i| std::sync::Mutex::new(Some(std::mem::replace(&mut prototypes[i], Prototype::new(Vec::new(), Vec::new(), Vec::new(), Vec::new(), 0.0))))).collect();
        let serial = |n: usize, f: &(dyn Fn(usize) + Sync)| (0..n).for_each(f);
        let build_one = |k: usize| {
            if let Ok(mut slot) = slots[k].lock() {
                if let Some(p) = slot.as_mut().filter(|p| p.tris.is_empty() && p.triangles() > 0) {
                    p.build(&serial, &|| false);
                }
            }
        };
        run(small.len(), &build_one);
        if cancelled() {
            return None;
        }
        for (k, &i) in small.iter().enumerate() {
            // (one a worker skipped is built here)
            build_one(k);
            if let Some(p) = slots[k].lock().ok().and_then(|mut slot| slot.take()) {
                prototypes[i] = p;
            }
        }
        for p in prototypes.iter_mut().filter(|p| p.triangles() > SERIAL_ITEMS) {
            p.build(run, cancelled);
            if cancelled() {
                return None;
            }
        }
        // each leaf grid passes on what its sheets' surfaces pass, on average over a spread of its sheet triangles
        for p in prototypes.iter_mut().filter(|p| p.grid.is_some()) {
            let sheets: Vec<usize> = (0..p.triangles()).filter(|&t| p.is_sheet(t)).collect();
            let take = sheets.len().min(64);
            let (mut sum, mut count) = (Vec3f::default(), 0.0f32);
            for k in 0..take {
                let t = sheets[k * sheets.len() / take];
                let [p0, e1, e2] = p.tris[p.slot_of[t] as usize];
                let attr = p.attrs[p.indices[t * 3] as usize];
                let n = Vec3f::cross(e1, e2).normalize();
                let at = SurfacePoint { p: p0, local: p0, n, face: n, material: attr.material, params: attr.params, seed: k as u32, footprint: 0.0, axes: UNTURNED };
                sum += surface(&at).translucent;
                count += 1.0;
            }
            if let Some(g) = p.grid.as_mut() {
                g.pass = if count > 0.0 { sum * (1.0 / count) } else { Vec3f::default() };
            }
        }
        Some(prototypes.into_iter().map(Arc::new).collect())
    }

    /// The scene of built `prototypes` (`build_prototypes`; another scene may hold them too) set down as `instances`
    /// (an instance of a prototype that is not there is dropped), lit by `surface`: only the hierarchy over the instances
    /// is built here. None once `cancelled`.
    pub fn of_built(prototypes: Vec<Arc<Prototype>>, instances: Vec<Instance>, surface: Arc<SurfaceFn>, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &dyn Fn() -> bool) -> Option<MeshScene> {
        let instances: Vec<Instance> = instances.into_iter().filter(|i| (i.prototype as usize) < prototypes.len() && prototypes[i.prototype as usize].triangles() > 0).collect();
        let boxes: Vec<(Vec3f, Vec3f)> = instances
            .iter()
            .map(|i| {
                let p = &prototypes[i.prototype as usize];
                let (mut lo, mut hi) = (Vec3f::all(f32::INFINITY), Vec3f::all(f32::NEG_INFINITY));
                for k in 0..8 {
                    let c = vec3f(if k & 1 == 0 { p.min.x } else { p.max.x }, if k & 2 == 0 { p.min.y } else { p.max.y }, if k & 4 == 0 { p.min.z } else { p.max.z });
                    let w = i.to_world(c);
                    lo = Vec3f::min_componentwise(lo, w);
                    hi = Vec3f::max_componentwise(hi, w);
                }
                (lo, hi)
            })
            .collect();
        let lo: Vec<Vec3f> = boxes.iter().map(|b| b.0).collect();
        let hi: Vec<Vec3f> = boxes.iter().map(|b| b.1).collect();
        let top = Hierarchy::build(&lo, &hi, run, cancelled);
        if cancelled() {
            return None;
        }
        Some(MeshScene { prototypes, instances, boxes, top, surface, lines: Vec::new(), ground: None, sun_maps: std::sync::Mutex::new(None), ground_sky: std::sync::Mutex::new(None), laid: std::sync::Mutex::new(Vec::new()), cover: std::sync::Mutex::new(None) })
    }

    /// This scene with `lines` standing in it too (the map's frame): drawn by their area, never met by a cast.
    pub fn with_lines(mut self, lines: Vec<ThinLine>) -> MeshScene {
        self.lines = lines;
        self
    }

    /// This scene standing on the ground `ground` gives the height of (the floor's, where the CPU knows it): its
    /// shadows and the sky it hides are found on it (`sun_maps`, `ground_sky`). Without it the ground is the level plane
    /// under the lowest instance.
    pub fn with_ground(mut self, ground: Arc<GroundFn>) -> MeshScene {
        self.ground = Some(ground);
        self
    }

    /// The ground's height at (x, z) (`with_ground`).
    pub fn ground_y(&self, x: f32, z: f32) -> f32 {
        match &self.ground {
            Some(ground) => ground(x, z),
            None => self.boxes.iter().fold(f32::INFINITY, |least, b| least.min(b.0.y)).min(0.0),
        }
    }

    pub fn instances(&self) -> &[Instance] {
        &self.instances
    }

    pub fn lines(&self) -> &[ThinLine] {
        &self.lines
    }

    /// Whether nothing stands in it (no instance, no line).
    pub fn is_empty(&self) -> bool {
        self.instances.is_empty() && self.lines.is_empty()
    }

    pub fn prototypes(&self) -> &[Arc<Prototype>] {
        &self.prototypes
    }

    /// How many triangles instance `i`'s prototype has (its slots in the leaf order).
    pub(crate) fn slots(&self, i: usize) -> usize {
        self.prototypes[self.instances[i].prototype as usize].tris.len()
    }

    /// Instance `i`'s triangle at `slot` of its prototype's leaf order, its corners in the map's frame, and whether it
    /// is a sheet's.
    pub(crate) fn world_triangle(&self, i: usize, slot: usize) -> ([Vec3f; 3], bool) {
        let inst = &self.instances[i];
        let proto = &self.prototypes[inst.prototype as usize];
        let [p0, e1, e2] = proto.tris[slot];
        ([inst.to_world(p0), inst.to_world(p0 + e1), inst.to_world(p0 + e2)], proto.is_sheet(proto.hierarchy.order[slot] as usize))
    }

    /// Instance `i`'s triangle at `slot` of its prototype's leaf order as a cast tests it: the prototype's stored first
    /// corner and two edges (its frame).
    pub(crate) fn frame_triangle(&self, i: usize, slot: usize) -> [Vec3f; 3] {
        self.prototypes[self.instances[i].prototype as usize].tris[slot]
    }

    /// The ray from `ro` along `rd` (the map's frame) in instance `i`'s frame, as a cast of it turns it (`t` stays the
    /// map's).
    pub(crate) fn ray_to_local(&self, i: usize, ro: Vec3f, rd: Vec3f) -> (Vec3f, Vec3f) {
        let inst = &self.instances[i];
        (inst.to_local(ro), inst.dir_to_local(rd))
    }

    /// A look's hit on instance `i`'s triangle at `slot`: `t` along it (the map's frame) and the barycentric u and v.
    pub(crate) fn hit_on(&self, i: usize, slot: usize, t: f32, u: f32, v: f32) -> MeshHit {
        let proto = &self.prototypes[self.instances[i].prototype as usize];
        MeshHit { t, instance: i as u32, triangle: proto.hierarchy.order[slot], slot: slot as u32, u, v }
    }

    /// An instance's world box.
    pub fn instance_box(&self, i: usize) -> (Vec3f, Vec3f) {
        self.boxes[i]
    }

    /// The triangles of every prototype (each counted once, however often it is placed).
    pub fn triangles(&self) -> usize {
        self.prototypes.iter().map(|p| p.triangles()).sum()
    }

    /// The thinnest part an instance has in the world, metres (0 when its prototype does not say).
    pub fn finest(&self, i: usize) -> f32 {
        let inst = &self.instances[i];
        self.prototypes[inst.prototype as usize].finest * inst.least_scale()
    }

    /// The thinnest solid part an instance has in the world (its sheets left out), metres.
    pub fn solid_finest(&self, i: usize) -> f32 {
        let inst = &self.instances[i];
        self.prototypes[inst.prototype as usize].solid_finest * inst.least_scale()
    }

    /// Whether an instance's prototype has sheets (foliage).
    pub fn has_sheets(&self, i: usize) -> bool {
        self.prototypes[self.instances[i].prototype as usize].grid.is_some()
    }

    /// How wide an instance's leaf grid's cells are in the world, metres (None without sheets).
    pub fn leaf_cell(&self, i: usize) -> Option<f32> {
        let inst = &self.instances[i];
        self.prototypes[inst.prototype as usize].grid.as_ref().map(|g| g.cell * inst.most_scale())
    }

    /// Whether an instance is drawn by its leaf grid rather than its triangles for lookups `texel` radians wide (a
    /// crown far off): where its grid's cells come under two thirds of a lookup's width at its nearest. Its leaves
    /// are then far under a texel and seen only as their share of it, which the grid gives smooth, and a look
    /// marches a few dozen cells instead of thousands of leaves.
    pub fn stand_in(&self, i: usize, texel: f32) -> bool {
        let Some(cell) = self.leaf_cell(i) else { return false };
        let (lo, hi) = self.boxes[i];
        let nearest = vec3f(0.0f32.clamp(lo.x, hi.x), 0.0f32.clamp(lo.y, hi.y), 0.0f32.clamp(lo.z, hi.z)).length();
        cell < 0.67 * texel * nearest
    }

    /// The top-level hierarchy's shape for the harnesses (`--features trace-counters`): its nodes, leaves, depths, the
    /// items a leaf holds, and how many instance boxes hold a point, at `points` points drawn evenly in the box
    /// `lo`..`hi` (the mean, and the share of points held by none). Not built without the feature.
    #[cfg(feature = "trace-counters")]
    pub fn top_stats(&self, lo: Vec3f, hi: Vec3f, points: usize) -> String {
        let nodes = &self.top.nodes;
        let (mut leaves, mut items, mut deepest, mut depth_sum) = (0usize, 0usize, 0usize, 0usize);
        let mut stack = vec![(0u32, 0usize)];
        while let Some((n, d)) = stack.pop() {
            let node = nodes[n as usize];
            if node.count == 0 {
                stack.push((node.first, d + 1));
                stack.push((node.first + 1, d + 1));
            } else {
                leaves += 1;
                items += node.count as usize;
                deepest = deepest.max(d);
                depth_sum += d;
            }
        }
        // (points by a Halton sequence in the box; per point the boxes holding it, found down the hierarchy)
        let halton = |mut i: usize, b: usize| {
            let (mut f, mut r) = (1.0f32, 0.0f32);
            while i > 0 {
                f /= b as f32;
                r += f * (i % b) as f32;
                i /= b;
            }
            r
        };
        let (mut held, mut empty, mut most) = (0usize, 0usize, 0usize);
        for k in 1..=points {
            let p = vec3f(lo.x + (hi.x - lo.x) * halton(k, 2), lo.y + (hi.y - lo.y) * halton(k, 3), lo.z + (hi.z - lo.z) * halton(k, 5));
            let inside = |a: Vec3f, b: Vec3f| p.x >= a.x && p.y >= a.y && p.z >= a.z && p.x <= b.x && p.y <= b.y && p.z <= b.z;
            let mut n = 0usize;
            let mut stack = vec![0u32];
            while let Some(i) = stack.pop() {
                let node = nodes[i as usize];
                if !inside(node.min, node.max) {
                    continue;
                }
                if node.count == 0 {
                    stack.push(node.first);
                    stack.push(node.first + 1);
                } else {
                    for j in node.first as usize..(node.first + node.count) as usize {
                        let (a, b) = self.boxes[self.top.order[j] as usize];
                        if inside(a, b) {
                            n += 1;
                        }
                    }
                }
            }
            held += n;
            most = most.max(n);
            if n == 0 {
                empty += 1;
            }
        }
        format!(
            "top: {} nodes, {} leaves, {} items, {:.2} items a leaf, depth mean {:.1} most {}; points in {:?}..{:?}: {:.2} boxes hold a point on average, {} at most, {:.1}% held by none",
            nodes.len(),
            leaves,
            items,
            items as f64 / leaves.max(1) as f64,
            depth_sum as f64 / leaves.max(1) as f64,
            deepest,
            lo,
            hi,
            held as f64 / points as f64,
            most,
            100.0 * empty as f64 / points as f64
        )
    }

    /// The nearest hit along the ray from `ro` along `rd` (map frame, any length: `t` in its units) nearer than `tmax`.
    pub fn hit(&self, ro: Vec3f, rd: Vec3f, tmax: f32) -> Option<MeshHit> {
        self.cast(ro, rd, tmax, false)
    }

    /// Whether the ray meets anything nearer than `tmax` (a shadow's question: the first face found answers it).
    pub fn blocks(&self, ro: Vec3f, rd: Vec3f, tmax: f32) -> bool {
        self.cast(ro, rd, tmax, true).is_some()
    }

    /// [`Self::hit`] among the instances `among` alone (those a lookup's window holds: a look that meets any of the
    /// scene meets one of them).
    pub fn hit_among(&self, ro: Vec3f, rd: Vec3f, tmax: f32, among: &[u32]) -> Option<MeshHit> {
        self.among(ro, rd, tmax, among, false)
    }

    /// [`Self::hit_among`] over their solid triangles alone (a crown drawn by its leaf grid keeps its trunk).
    pub fn hit_solid_among(&self, ro: Vec3f, rd: Vec3f, tmax: f32, among: &[u32]) -> Option<MeshHit> {
        self.among(ro, rd, tmax, among, true)
    }

    fn among(&self, ro: Vec3f, rd: Vec3f, tmax: f32, among: &[u32], solid: bool) -> Option<MeshHit> {
        let inv = vec3f(1.0 / rd.x, 1.0 / rd.y, 1.0 / rd.z);
        let mut best = tmax;
        let mut found = None;
        super::trace_count::add(super::trace_count::LIST_BOXES, among.len() as u64);
        for &i in among {
            let (lo, hi) = self.boxes[i as usize];
            if !(box_entry(lo, hi, ro, inv) < best) {
                continue;
            }
            if let Some(h) = self.cast_instance(i as usize, ro, rd, best, false, solid) {
                best = h.t;
                found = Some(h);
            }
        }
        found
    }

    /// The nearest of instance `i`'s triangles (its solid ones with `solid`) the ray meets nearer than `tmax`.
    fn cast_instance(&self, i: usize, ro: Vec3f, rd: Vec3f, tmax: f32, any: bool, solid: bool) -> Option<MeshHit> {
        super::trace_count::add(super::trace_count::ENTERED, 1);
        let inst = &self.instances[i];
        let proto = &self.prototypes[inst.prototype as usize];
        let (lo, ld) = (inst.to_local(ro), inst.dir_to_local(rd));
        let found = if solid { proto.cast_solid(lo, ld, tmax, any) } else { proto.cast(lo, ld, tmax, any) };
        found.map(|(t, slot, u, v)| MeshHit { t, instance: i as u32, triangle: proto.hierarchy.order[slot], slot: slot as u32, u, v })
    }

    fn cast(&self, ro: Vec3f, rd: Vec3f, tmax: f32, any: bool) -> Option<MeshHit> {
        let mut best = tmax;
        let mut found = None;
        self.visit(ro, rd, &mut best, &mut |i, best, _| {
            let h = self.cast_instance(i, ro, rd, *best, any, false)?;
            *best = h.t;
            found = Some(h);
            Some(any)
        });
        found
    }

    /// The instances whose boxes the ray from `ro` along `rd` enters nearer than `best`, nearer boxes first, each handed
    /// to `f` (which may lower `best`; Some(true) stops the walk) with the farthest entry of the boxes on its leaf's path
    /// from the root: a walk with a `best` that stays at some `reach` hands the item on exactly when that is nearer.
    fn visit(&self, ro: Vec3f, rd: Vec3f, best: &mut f32, f: &mut dyn FnMut(usize, &mut f32, f32) -> Option<bool>) {
        let nodes = &self.top.nodes;
        if nodes.is_empty() {
            return;
        }
        let inv = vec3f(1.0 / rd.x, 1.0 / rd.y, 1.0 / rd.z);
        let mut stack = [0u32; 64];
        // (the farthest entry on each stacked node's path above it)
        let mut above = [f32::NEG_INFINITY; 64];
        let mut depth = 1;
        let (mut c_nodes, mut c_items) = (0u64, 0u64);
        while depth > 0 {
            depth -= 1;
            let node = nodes[stack[depth] as usize];
            c_nodes += 1;
            let entry = box_entry(node.min, node.max, ro, inv);
            if !(entry < *best) {
                continue;
            }
            let path = above[depth].max(entry);
            if node.count == 0 {
                let (a, b) = (node.first as usize, node.first as usize + 1);
                let (ta, tb) = (box_entry(nodes[a].min, nodes[a].max, ro, inv), box_entry(nodes[b].min, nodes[b].max, ro, inv));
                let (near, far, t_near, t_far) = if ta <= tb { (a, b, ta, tb) } else { (b, a, tb, ta) };
                if t_far < *best {
                    stack[depth] = far as u32;
                    above[depth] = path;
                    depth += 1;
                }
                if t_near < *best {
                    stack[depth] = near as u32;
                    above[depth] = path;
                    depth += 1;
                }
                continue;
            }
            for k in node.first as usize..(node.first + node.count) as usize {
                c_items += 1;
                if f(self.top.order[k] as usize, best, path) == Some(true) {
                    super::trace_count::add(super::trace_count::TOP_NODES, c_nodes);
                    super::trace_count::add(super::trace_count::TOP_ITEMS, c_items);
                    super::trace_count::add(super::trace_count::HITS, 1);
                    return;
                }
            }
        }
        super::trace_count::add(super::trace_count::TOP_NODES, c_nodes);
        super::trace_count::add(super::trace_count::TOP_ITEMS, c_items);
    }

    /// The nearest solid triangle the ray meets nearer than `tmax` (sheets left out: a bounce look's question, the
    /// foliage it passes taken by [`Self::transmit`]).
    pub fn hit_solid(&self, ro: Vec3f, rd: Vec3f, tmax: f32) -> Option<MeshHit> {
        let mut best = tmax;
        let mut found = None;
        self.visit(ro, rd, &mut best, &mut |i, best, _| {
            let h = self.cast_instance(i, ro, rd, *best, false, true)?;
            *best = h.t;
            found = Some(h);
            Some(false)
        });
        found
    }

    /// [`Self::hit_solid`] up to `tmax`, then [`Self::transmit_leaves`] up to a hair short of what it met (`t * 0.999`,
    /// else `tmax`) with `spread`, in one walk of the top level: the same hit and the same light, bit for bit. The walk
    /// to the nearest solid hands on every instance a walk up to that reach would (the same tree, nearer boxes first, its
    /// boxes passed by a reach nearer than the walk's own best: those whose path's boxes all enter nearer than the reach),
    /// in the same order; their leaf grids are kept as it meets them and marched once the reach is known, in that order,
    /// with the same early stop.
    pub fn hit_solid_and_leaves(&self, ro: Vec3f, rd: Vec3f, tmax: f32, spread: f32) -> (Option<MeshHit>, Vec3f) {
        thread_local! {
            // (the leaf grids a bounce look's walk met: kept for the thread, so no look allocates)
            static GRIDS: std::cell::RefCell<Vec<(u32, f32)>> = const { std::cell::RefCell::new(Vec::new()) };
        }
        GRIDS.with(|grids| {
            let mut grids = grids.borrow_mut();
            grids.clear();
            let mut best = tmax;
            let mut found = None;
            self.visit(ro, rd, &mut best, &mut |i, best, path| {
                if self.prototypes[self.instances[i].prototype as usize].grid.is_some() {
                    grids.push((i as u32, path));
                }
                let h = self.cast_instance(i, ro, rd, *best, false, true)?;
                *best = h.t;
                found = Some(h);
                Some(false)
            });
            let reach = found.map_or(tmax, |hb: MeshHit| hb.t * 0.999);
            let mut keep = Vec3f::all(1.0);
            for &(i, path) in grids.iter() {
                if !(path < reach) {
                    continue;
                }
                let i = i as usize;
                let inst = &self.instances[i];
                let Some(grid) = &self.prototypes[inst.prototype as usize].grid else { continue };
                super::trace_count::add(super::trace_count::GRID_MARCHES, 1);
                let k = grid.keep(grid.depth(inst.to_local(ro), inst.dir_to_local(rd), 0.0, reach, spread));
                if k.x.min(k.y).min(k.z) < 1.0 {
                    super::trace_count::mark(i);
                }
                keep = vec3f(keep.x * k.x, keep.y * k.y, keep.z * k.z);
                if keep.x.max(keep.y).max(keep.z) < 1.0e-3 {
                    keep = Vec3f::default();
                    break;
                }
            }
            (found, keep)
        })
    }

    /// The share of light that gets through along the ray from `ro` along `rd` (unit) up to `tmax`, per channel: none
    /// where a solid triangle stands in the way; through foliage, what its leaf grids keep (each leaf passing its
    /// translucency's share on, so the shade under a crown is flecked by its gaps and tinted, never black). `own`
    /// (an instance and a length) starts that instance's grid that far along the ray: a leaf's own cell is not its
    /// shade. `spread` is how wide the light's cone is (radians): a crown far along the ray is taken that coarse.
    /// Leaves are never cast one by one here, but for a ray to the key (within its disc) with the scene's sun maps
    /// `sun`: a thing whose box (grown by SUN_MAP_MARGIN_M) does not hold `ro` stands wholly before it or not at all,
    /// and what it leaves is read from its own map (its leaves and solid parts as the ground's shade takes them, by
    /// luminance), not cast.
    pub fn transmit(&self, ro: Vec3f, rd: Vec3f, tmax: f32, own: Option<(usize, f32)>, spread: f32, sun: Option<&super::mesh_light::SunMaps>) -> Vec3f {
        self.passed(ro, rd, tmax, own, spread, sun, true)
    }

    /// [`Self::transmit`] through the leaf grids alone, for a ray the caller knows meets no solid triangle nearer than
    /// `tmax` (a bounce look's, cut short of the nearest solid it met by [`Self::hit_solid`]): the same light, without
    /// casting the solid parts of each thing it passes again.
    pub fn transmit_leaves(&self, ro: Vec3f, rd: Vec3f, tmax: f32, spread: f32) -> Vec3f {
        self.passed(ro, rd, tmax, None, spread, None, false)
    }

    #[allow(clippy::too_many_arguments)]
    fn passed(&self, ro: Vec3f, rd: Vec3f, tmax: f32, own: Option<(usize, f32)>, spread: f32, sun: Option<&super::mesh_light::SunMaps>, solids: bool) -> Vec3f {
        let mut keep = Vec3f::all(1.0);
        let mut best = tmax;
        self.visit(ro, rd, &mut best, &mut |i, best, _| {
            if let Some(sun) = sun {
                // (the box grown by more than a ray's lift off the face it starts on: a ray from a thing's own face at
                // the rim of its box is the thing's own, marched with its own cell skipped, never read from its map)
                let (lo, hi) = self.boxes[i];
                let (lo, hi) = (lo - Vec3f::all(SUN_MAP_MARGIN_M), hi + Vec3f::all(SUN_MAP_MARGIN_M));
                if !(ro.x >= lo.x && ro.y >= lo.y && ro.z >= lo.z && ro.x <= hi.x && ro.y <= hi.y && ro.z <= hi.z) {
                    super::trace_count::add(super::trace_count::SUN_READS, 1);
                    let kept = sun.kept_along(i, (lo + hi) * 0.5, ro, rd);
                    if kept < 1.0 {
                        super::trace_count::mark(i);
                    }
                    keep = keep * kept;
                    if keep.x.max(keep.y).max(keep.z) < 1.0e-3 {
                        keep = Vec3f::default();
                        return Some(true);
                    }
                    return Some(false);
                }
            }
            if solids && self.cast_instance(i, ro, rd, *best, true, true).is_some() {
                super::trace_count::mark(i);
                keep = Vec3f::default();
                return Some(true);
            }
            let inst = &self.instances[i];
            if let Some(grid) = &self.prototypes[inst.prototype as usize].grid {
                let skip = match own {
                    Some((o, len)) if o == i => len / inst.most_scale(),
                    _ => 0.0,
                };
                super::trace_count::add(super::trace_count::GRID_MARCHES, 1);
                let k = grid.keep(grid.depth(inst.to_local(ro), inst.dir_to_local(rd), skip, *best, spread));
                if k.x.min(k.y).min(k.z) < 1.0 {
                    super::trace_count::mark(i);
                }
                keep = vec3f(keep.x * k.x, keep.y * k.y, keep.z * k.z);
                if keep.x.max(keep.y).max(keep.z) < 1.0e-3 {
                    keep = Vec3f::default();
                    return Some(true);
                }
            }
            Some(false)
        });
        keep
    }

    /// What the scene leaves of the key's light along `key` (unit, the map's frame) on its ground (`SunMaps`; coarse
    /// for a `held` bake, a drag's step), its instances over `run`'s workers: the one made last when it was for the same
    /// key (a held bake takes a released one's too). None with the key under the horizon, without instances and once
    /// `cancelled`.
    pub fn sun_maps(&self, key: Vec3f, held: bool, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &dyn Fn() -> bool) -> Option<Arc<super::mesh_light::SunMaps>> {
        if self.instances.is_empty() || !(key.y > 0.0) {
            return None;
        }
        if let Some(kept) = self.sun_maps.lock().ok().and_then(|kept| kept.clone()).filter(|kept| kept.key() == key && (held || !kept.held())) {
            return Some(kept);
        }
        let maps = Arc::new(super::mesh_light::SunMaps::new(self, key, held, run, cancelled)?);
        if let Ok(mut kept) = self.sun_maps.lock() {
            *kept = Some(maps.clone());
        }
        Some(maps)
    }

    /// What the scene leaves of the sky's light on its ground (`GroundSky`; coarse for a `held` bake, a drag's step
    /// that moved a thing and so made the scene again), over `run`'s workers: made once (a held bake takes a released
    /// one's too). None without instances and once `cancelled`.
    pub fn ground_sky(&self, held: bool, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &dyn Fn() -> bool) -> Option<Arc<super::mesh_light::GroundSky>> {
        if self.instances.is_empty() {
            return None;
        }
        if let Some(kept) = self.ground_sky.lock().ok().and_then(|kept| kept.clone()).filter(|kept| held || !kept.held()) {
            return Some(kept);
        }
        let sky = Arc::new(super::mesh_light::GroundSky::new(self, held, run, cancelled)?);
        if let Ok(mut kept) = self.ground_sky.lock() {
            *kept = Some(sky.clone());
        }
        Some(sky)
    }

    /// Its triangles as a pass laid them on the tiles of a map `width` x `height` at `turn` degrees, when kept.
    pub(crate) fn kept_laid(&self, width: usize, height: usize, turn: f32) -> Option<Arc<super::mesh_pass::Laid>> {
        let kept = self.laid.lock().ok()?;
        kept.iter().find(|l| l.width == width && l.height == height && l.turn.to_bits() == turn.to_bits()).cloned()
    }

    /// Keeps `laid` as the newest (`LAID_KEPT` at most: the oldest goes, and is laid again when its size comes back).
    pub(crate) fn keep_laid(&self, laid: Arc<super::mesh_pass::Laid>) {
        if let Ok(mut kept) = self.laid.lock() {
            kept.retain(|l| !(l.width == laid.width && l.height == laid.height && l.turn.to_bits() == laid.turn.to_bits()));
            kept.insert(0, laid);
            kept.truncate(LAID_KEPT);
        }
    }

    /// The looks the last keeping pass over it cast, when kept (the pass checks what they were cast for).
    pub(crate) fn kept_cover(&self) -> Option<Arc<super::mesh_pass::MeshCover>> {
        self.cover.lock().ok()?.clone()
    }

    /// Keeps `cover` in place of the one kept before (that one is let go outside the lock).
    pub(crate) fn keep_cover(&self, cover: Arc<super::mesh_pass::MeshCover>) {
        let gone = self.cover.lock().ok().and_then(|mut kept| kept.replace(cover));
        drop(gone);
    }

    /// The looks the last keeping pass cast, taken out (for the caller to let go outside its own lock): a scene that is
    /// no longer the one the bakes ask for holds none (`props::scene_for`).
    pub(crate) fn forget_cover(&self) -> Option<Arc<super::mesh_pass::MeshCover>> {
        self.cover.lock().ok().and_then(|mut kept| kept.take())
    }

    /// [`Self::transmit`] through the instances `among` alone, by luminance.
    pub fn transmit_among(&self, ro: Vec3f, rd: Vec3f, among: &[u32]) -> f32 {
        let mut keep = Vec3f::all(1.0);
        let inv = vec3f(1.0 / rd.x, 1.0 / rd.y, 1.0 / rd.z);
        for &i in among {
            let i = i as usize;
            let (lo, hi) = self.boxes[i];
            if !(box_entry(lo, hi, ro, inv) < f32::INFINITY) {
                continue;
            }
            if self.cast_instance(i, ro, rd, f32::INFINITY, true, true).is_some() {
                return 0.0;
            }
            let inst = &self.instances[i];
            if let Some(grid) = &self.prototypes[inst.prototype as usize].grid {
                let k = grid.keep(grid.depth(inst.to_local(ro), inst.dir_to_local(rd), 0.0, f32::INFINITY, 0.0));
                keep = vec3f(keep.x * k.x, keep.y * k.y, keep.z * k.z);
            }
        }
        0.2126 * keep.x + 0.7152 * keep.y + 0.0722 * keep.z
    }

    /// The share of the sky a point in instance `i`'s foliage sees past its leaves (cosine-weighted round the
    /// prototype's up, from its leaf grid; 1 without one or outside it).
    pub fn sky_open(&self, i: usize, p: Vec3f) -> f32 {
        let inst = &self.instances[i];
        self.prototypes[inst.prototype as usize].grid.as_ref().map_or(1.0, |g| g.sky_at(inst.to_local(p)))
    }

    /// A look along `rd` from `ro` through instance `i`'s leaf grid up to `tmax` (its stand-in, `stand_in`): the share of
    /// the look its foliage takes and the point where half of that is reached, through the grid's level as coarse as
    /// the look's `spread` (radians: a texel's width) over its distance. None where it takes none.
    pub fn volume(&self, i: usize, ro: Vec3f, rd: Vec3f, tmax: f32, spread: f32) -> Option<VolumeHit> {
        let inst = &self.instances[i];
        let grid = self.prototypes[inst.prototype as usize].grid.as_ref()?;
        super::trace_count::add(super::trace_count::GRID_MARCHES, 1);
        let (lo, ld) = (inst.to_local(ro), inst.dir_to_local(rd));
        let len = ld.length();
        let (a, b) = grid.span(lo, ld, 0.0, tmax)?;
        // one march at the level as coarse as the look's width there, its steps kept to find the half after
        let (cell, n, sigma) = grid.level(a.max(0.0) * len * spread);
        let step = 0.5 * cell / len;
        let steps = ((b - a) / step).ceil().max(1.0) as usize;
        let dt = (b - a) / steps as f32;
        let inv = 1.0 / cell;
        let parts: Vec<f32> = (0..steps).map(|k| trilinear(sigma, n, grid.min, inv, lo + ld * (a + (k as f32 + 0.5) * dt)) * dt * len).collect();
        let tau: f32 = parts.iter().sum();
        // (the share the leaves cover, as the grid was made to: the light they pass from behind is their translucency's,
        // shaded as a mesh leaf's is, not also seen through)
        let alpha = 1.0 - (-tau).exp();
        if !(alpha > 1.0e-3) {
            return None;
        }
        // the point where the depth passed reaches the half of the share taken (the middle of where looks meet a leaf)
        let half = -(1.0 - 0.5 * alpha).ln();
        let mut sum = 0.0f32;
        let mut t = b;
        for (k, &d) in parts.iter().enumerate() {
            if sum + d >= half {
                t = a + k as f32 * dt + dt * ((half - sum) / d.max(1.0e-9)).clamp(0.0, 1.0);
                break;
            }
            sum += d;
        }
        Some(VolumeHit { alpha, t, instance: i as u32, local: lo + ld * t })
    }

    /// Whether any triangle of the scene comes within the cone from the camera (the map's origin) round `d` (unit) of
    /// half-angle `half` radians: a lookup's first question, so a texel whose cone meets nothing (most of a lattice's
    /// window is sky through it) casts none of its grid's looks. Never false where a look inside the cone could meet a
    /// triangle: a box is taken by its bounding sphere, a triangle exactly (seen through the cone's own projection, it
    /// meets the cone's circle).
    pub fn within_cone(&self, d: Vec3f, half: f32) -> bool {
        let nodes = &self.top.nodes;
        if nodes.is_empty() {
            return false;
        }
        let sin_half = half.sin();
        let mut stack = [0u32; 64];
        let mut depth = 1;
        while depth > 0 {
            depth -= 1;
            let node = nodes[stack[depth] as usize];
            if !sphere_in_cone(node.min, node.max, Vec3f::default(), d, sin_half) {
                continue;
            }
            if node.count == 0 {
                stack[depth] = node.first;
                stack[depth + 1] = node.first + 1;
                depth += 2;
                continue;
            }
            for k in node.first as usize..(node.first + node.count) as usize {
                if self.instance_within_cone(self.top.order[k] as usize, d, half, false) {
                    return true;
                }
            }
        }
        false
    }

    /// [`Self::within_cone`] among the instances `among` alone; a stand-in (`by_box` says so) taken by its box.
    pub fn within_cone_among(&self, d: Vec3f, half: f32, among: &[u32], by_box: &dyn Fn(u32) -> bool) -> bool {
        among.iter().any(|&i| self.instance_within_cone(i as usize, d, half, by_box(i)))
    }

    fn instance_within_cone(&self, i: usize, d: Vec3f, half: f32, by_box: bool) -> bool {
        super::trace_count::add(super::trace_count::CONE_TESTS, 1);
        let (lo, hi) = self.boxes[i];
        if !sphere_in_cone(lo, hi, Vec3f::default(), d, half.sin()) {
            return false;
        }
        if by_box {
            return true;
        }
        let inst = &self.instances[i];
        let proto = &self.prototypes[inst.prototype as usize];
        // (a stretch narrows or widens the cone in the prototype's frame by at most the ratio of its scales: the cone
        // is taken that much wider there)
        let tan_half = half.tan() * inst.most_scale() / inst.least_scale();
        let sin_half = tan_half.atan().sin();
        proto.within_cone(inst.to_local(Vec3f::default()), inst.dir_to_local(d).normalize(), sin_half, tan_half)
    }

    /// What the surface function is handed at `hit` of the ray from `ro` along unit `rd`, for a lookup `footprint`
    /// metres wide at a metre (the sample's angle: its footprint there is `t` times it).
    pub fn point_at(&self, ro: Vec3f, rd: Vec3f, hit: &MeshHit, footprint: f32) -> SurfacePoint {
        let inst = &self.instances[hit.instance as usize];
        let proto = &self.prototypes[inst.prototype as usize];
        let t = hit.triangle as usize;
        let [a, b, c] = [0, 1, 2].map(|j| proto.indices[t * 3 + j] as usize);
        let w = 1.0 - hit.u - hit.v;
        let p = ro + rd * hit.t;
        let local = inst.to_local(p);
        // the face's normal from its leaf copy's edges (in the order its corners were made)
        let [_, e1, e2] = proto.tris[hit.slot as usize];
        let mut face = inst.normal_to_world(Vec3f::cross(e1, e2)).normalize();
        if face.dot(rd) > 0.0 {
            face = -face;
        }
        let mut n = inst.normal_to_world(proto.normals[a] * w + proto.normals[b] * hit.u + proto.normals[c] * hit.v);
        n = if n.length() > 1.0e-6 { n.normalize() } else { face };
        if n.dot(face) < 0.0 {
            n = -n;
        }
        let (aa, ab, ac) = (proto.attrs[a], proto.attrs[b], proto.attrs[c]);
        let params = [0, 1, 2, 3].map(|k| aa.params[k] * w + ab.params[k] * hit.u + ac.params[k] * hit.v);
        SurfacePoint { p, local, n, face, material: aa.material, params, seed: inst.seed, footprint: footprint * hit.t / inst.least_scale().max(1.0e-6), axes: inst.axes }
    }

    /// Whether `hit` is on a sheet (a leaf).
    pub fn on_sheet(&self, hit: &MeshHit) -> bool {
        let proto = &self.prototypes[self.instances[hit.instance as usize].prototype as usize];
        proto.is_sheet(hit.triangle as usize)
    }

    /// What the surface function is handed at a stand-in's look (`volume`) along unit `rd` from `ro`: the point, its
    /// foliage's parameters there and its material, and as its normal the way out of the foliage (the leaves round
    /// the crown's outside face out on average), turned toward the look.
    pub fn volume_point(&self, ro: Vec3f, rd: Vec3f, hit: &VolumeHit, footprint: f32) -> SurfacePoint {
        let inst = &self.instances[hit.instance as usize];
        let grid = self.prototypes[inst.prototype as usize].grid.as_ref().expect("a stand-in has a leaf grid");
        let p = ro + rd * hit.t;
        let out = grid.outward(hit.local, inst.dir_to_local(-rd).normalize());
        let mut n = inst.normal_to_world(out).normalize();
        if n.dot(rd) > 0.0 {
            n = (n - rd * (1.2 * n.dot(rd))).normalize();
        }
        SurfacePoint { p, local: hit.local, n, face: n, material: grid.material, params: grid.params_at(hit.local), seed: inst.seed, footprint: footprint * hit.t / inst.least_scale().max(1.0e-6), axes: inst.axes }
    }

    /// The surface at a point (the scene's surface function).
    pub fn surface(&self, at: &SurfacePoint) -> Surface {
        (self.surface)(at)
    }

    /// The instances whose world boxes `keep` takes (a box at a time, through the hierarchy over them: a box that
    /// holds theirs is asked first, and what it does not take is not looked into), each handed to `f`.
    pub fn instances_where(&self, keep: &dyn Fn(Vec3f, Vec3f) -> bool, f: &mut dyn FnMut(usize)) {
        let nodes = &self.top.nodes;
        if nodes.is_empty() {
            return;
        }
        let mut stack = [0u32; 64];
        let mut depth = 1;
        while depth > 0 {
            depth -= 1;
            let node = nodes[stack[depth] as usize];
            if !keep(node.min, node.max) {
                continue;
            }
            if node.count == 0 {
                stack[depth] = node.first;
                stack[depth + 1] = node.first + 1;
                depth += 2;
                continue;
            }
            for k in node.first as usize..(node.first + node.count) as usize {
                let i = self.top.order[k] as usize;
                let (lo, hi) = self.boxes[i];
                if keep(lo, hi) {
                    f(i);
                }
            }
        }
    }
}

/// Moller-Trumbore on a triangle kept as its first corner `p0` and its edges `e1`, `e2`: how far along the ray it is met
/// and the barycentric u and v there (toward its second and third corners). Both sides.
#[inline(always)]
pub(crate) fn triangle_hit(ro: Vec3f, rd: Vec3f, p0: Vec3f, e1: Vec3f, e2: Vec3f) -> Option<(f32, f32, f32)> {
    let p = Vec3f::cross(rd, e2);
    let det = e1.dot(p);
    if det.abs() < 1.0e-14 {
        return None;
    }
    let inv = 1.0 / det;
    let s = ro - p0;
    let u = s.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = Vec3f::cross(s, e1);
    let v = rd.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = e2.dot(q) * inv;
    if t > 1.0e-6 { Some((t, u, v)) } else { None }
}
