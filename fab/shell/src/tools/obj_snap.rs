//! Geometric object snapping for sketching and 3D primitive placement.
//!
//! Extracts and caches exact geometric features directly from `Scene` meshes (in millimetres,
//! Z-up), transformed live by each part's current pose (`state.pose_in(pane, id)`):
//! - **Planar face centers** (`FaceCenter`): area-weighted centroids of coplanar triangle clusters
//!   (exact geometric center of cube faces, prism faces, cylinder caps, bosses, etc.).
//! - **Circle / arc centers** (`CircleCenter`): centers fitted to coplanar circular sharp-edge
//!   loops and arcs (holes, cylinder rims, circular cutouts).
//! - **Sharp corner vertices** (`Vertex`): corner endpoints of sharp crease/boundary edges.
//! - **Edge midpoints** (`EdgeMidpoint`) & **Object edges** (`Edge`): collinearly merged sharp
//!   crease segments.

use crate::api::{AppState, ElementId, PaneId, SketchPlane};
use crate::model::batch::VERTEX_STRIDE;
use crate::model::scene::Scene;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

/// Max triangles per element for full topological crease/face clustering.
/// Above this cap (e.g. dense clay sculpts) we fall back cleanly to AABB face centers & corners.
const MAX_CLUSTER_TRIS: usize = 60_000;

/// Quantization grid for welding split-normal vertices (0.005 mm).
const WELD_SCALE: f64 = 200.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjSnapKind {
    FaceCenter,
    CircleCenter,
    Vertex,
    EdgeMidpoint,
}

#[derive(Clone, Copy, Debug)]
pub struct FaceCenter3D {
    pub pos: [f64; 3],
    pub normal: [f64; 3],
    pub area: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct CircleCenter3D {
    pub pos: [f64; 3],
    pub normal: [f64; 3],
    pub radius: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct EdgeSeg3D {
    pub a: [f64; 3],
    pub b: [f64; 3],
}

#[derive(Clone, Debug, Default)]
pub struct ElementSnapFeatures {
    pub face_centers: Vec<FaceCenter3D>,
    pub circle_centers: Vec<CircleCenter3D>,
    pub vertices: Vec<[f64; 3]>,
    pub edge_midpoints: Vec<[f64; 3]>,
    pub edges: Vec<EdgeSeg3D>,
}

#[derive(Clone, Copy, Debug)]
pub struct ObjSnapPoint2D {
    pub pos: [f64; 2],
    pub kind: ObjSnapKind,
    pub on_focus_part: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ObjPlaneSnaps {
    pub points: Vec<ObjSnapPoint2D>,
    pub edges: Vec<([f64; 2], [f64; 2])>,
}

#[derive(Default)]
struct SnapCache {
    generation: u64,
    elements: HashMap<ElementId, Arc<ElementSnapFeatures>>,
}

thread_local! {
    static SNAP_CACHE: RefCell<SnapCache> = RefCell::new(SnapCache::default());
}

#[inline]
fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
fn add3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

#[inline]
fn scale3(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

#[inline]
fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
fn len3(a: [f64; 3]) -> f64 {
    dot3(a, a).sqrt()
}

#[inline]
fn norm3(a: [f64; 3]) -> Option<[f64; 3]> {
    let l = len3(a);
    (l > 1e-12).then_some([a[0] / l, a[1] / l, a[2] / l])
}

#[inline]
fn dist3(a: [f64; 3], b: [f64; 3]) -> f64 {
    len3(sub3(a, b))
}

/// Apply an element's rigid pose (metres) to a point in mm.
#[inline]
pub(crate) fn pose_point_mm(pose: Option<[[f32; 4]; 3]>, p: [f64; 3]) -> [f64; 3] {
    let Some(m) = pose else { return p };
    let x = p[0] * 0.001;
    let y = p[1] * 0.001;
    let z = p[2] * 0.001;
    [
        (m[0][0] as f64 * x + m[0][1] as f64 * y + m[0][2] as f64 * z + m[0][3] as f64) * 1000.0,
        (m[1][0] as f64 * x + m[1][1] as f64 * y + m[1][2] as f64 * z + m[1][3] as f64) * 1000.0,
        (m[2][0] as f64 * x + m[2][1] as f64 * y + m[2][2] as f64 * z + m[2][3] as f64) * 1000.0,
    ]
}

/// Apply an element's rigid rotation to a unit normal vector.
#[inline]
pub(crate) fn pose_dir(pose: Option<[[f32; 4]; 3]>, n: [f64; 3]) -> [f64; 3] {
    let Some(m) = pose else { return n };
    let r = [
        m[0][0] as f64 * n[0] + m[0][1] as f64 * n[1] + m[0][2] as f64 * n[2],
        m[1][0] as f64 * n[0] + m[1][1] as f64 * n[1] + m[1][2] as f64 * n[2],
        m[2][0] as f64 * n[0] + m[2][1] as f64 * n[1] + m[2][2] as f64 * n[2],
    ];
    norm3(r).unwrap_or(n)
}

fn push_unique_pt(out: &mut Vec<[f64; 3]>, p: [f64; 3], tol: f64) {
    let tol2 = tol * tol;
    if !out.iter().any(|&q| {
        let d = sub3(p, q);
        dot3(d, d) <= tol2
    }) {
        out.push(p);
    }
}

fn push_unique_circle(out: &mut Vec<CircleCenter3D>, c: CircleCenter3D) {
    if !out.iter().any(|existing| {
        dist3(existing.pos, c.pos) < 0.12
            && dot3(existing.normal, c.normal).abs() > 0.98
            && (existing.radius - c.radius).abs() < 0.25
    }) {
        out.push(c);
    }
}

/// Attempt to fit a 3D circle to a polyline/loop of sharp edge points.
fn try_fit_circle_3d(pts: &[[f64; 3]]) -> Option<CircleCenter3D> {
    if pts.len() < 4 {
        return None;
    }
    let n = pts.len();
    let p0 = pts[0];
    let p1 = pts[n / 3];
    let p2 = pts[(2 * n) / 3];
    let a = sub3(p1, p0);
    let b = sub3(p2, p0);
    let axb = cross3(a, b);
    let denom = 2.0 * dot3(axb, axb);
    if denom < 1e-8 {
        return None;
    }
    let normal = norm3(axb)?;
    let a2 = dot3(a, a);
    let b2 = dot3(b, b);
    let num = add3(
        scale3(cross3(axb, a), b2),
        scale3(cross3(b, axb), a2),
    );
    let offset = scale3(num, 1.0 / denom);
    let center = add3(p0, offset);
    let r = len3(offset);
    if !(0.25..=5000.0).contains(&r) {
        return None;
    }
    let tol = (r * 0.02).max(0.06);
    let mut sum_r = 0.0;
    for &p in pts {
        let d = sub3(p, center);
        if dot3(d, normal).abs() > 0.08 {
            return None;
        }
        let pr = len3(d);
        if (pr - r).abs() > tol {
            return None;
        }
        sum_r += pr;
    }
    // Reject straight-ish tiny-curvature chords: require at least ~35° total sweep.
    let mut sweep = 0.0;
    for i in 0..n - 1 {
        let u = norm3(sub3(pts[i], center))?;
        let v = norm3(sub3(pts[i + 1], center))?;
        sweep += dot3(u, v).clamp(-1.0, 1.0).acos();
    }
    if sweep < 0.60 {
        return None;
    }
    Some(CircleCenter3D {
        pos: center,
        normal,
        radius: sum_r / n as f64,
    })
}

/// Extract geometric snap features for a single scene element (in rest coordinates, mm).
pub fn extract_element_features(scene: &Scene, element_id: ElementId) -> ElementSnapFeatures {
    let Some(el) = scene.elements.get(element_id.index()) else {
        return ElementSnapFeatures::default();
    };
    if el.triangle_count == 0 {
        return ElementSnapFeatures::default();
    }
    if el.triangle_count as usize > MAX_CLUSTER_TRIS {
        return extract_aabb_fallback(el.bounds);
    }

    let mut weld_map: HashMap<(i64, i64, i64), u32> = HashMap::new();
    let mut verts: Vec<[f64; 3]> = Vec::new();
    let mut tris: Vec<[u32; 3]> = Vec::with_capacity(el.triangle_count as usize);
    let mut tri_normals: Vec<[f64; 3]> = Vec::with_capacity(el.triangle_count as usize);
    let mut tri_areas: Vec<f64> = Vec::with_capacity(el.triangle_count as usize);
    let mut tri_centroids: Vec<[f64; 3]> = Vec::with_capacity(el.triangle_count as usize);

    let mut intern = |p: [f64; 3]| -> u32 {
        let key = (
            (p[0] * WELD_SCALE).round() as i64,
            (p[1] * WELD_SCALE).round() as i64,
            (p[2] * WELD_SCALE).round() as i64,
        );
        if let Some(&idx) = weld_map.get(&key) {
            return idx;
        }
        let idx = verts.len() as u32;
        verts.push(p);
        weld_map.insert(key, idx);
        idx
    };

    for &(batch_idx, first_index, index_count) in &el.ranges {
        let Some(batch) = scene.batches.get(batch_idx as usize) else { continue };
        let start = first_index as usize;
        let end = (start + index_count as usize).min(batch.indices.len());
        if end < start + 3 {
            continue;
        }
        for tri in batch.indices[start..end].chunks_exact(3) {
            let mut p = [[0.0; 3]; 3];
            let mut ok = true;
            for k in 0..3 {
                let base = tri[k] as usize * VERTEX_STRIDE;
                if base + 2 >= batch.vertices.len() {
                    ok = false;
                    break;
                }
                p[k] = [
                    batch.vertices[base] as f64 * 1000.0,
                    batch.vertices[base + 1] as f64 * 1000.0,
                    batch.vertices[base + 2] as f64 * 1000.0,
                ];
            }
            if !ok {
                continue;
            }
            let c = cross3(sub3(p[1], p[0]), sub3(p[2], p[0]));
            let area2 = len3(c);
            if area2 < 2e-8 {
                continue;
            }
            let v0 = intern(p[0]);
            let v1 = intern(p[1]);
            let v2 = intern(p[2]);
            if v0 == v1 || v1 == v2 || v2 == v0 {
                continue;
            }
            tris.push([v0, v1, v2]);
            tri_normals.push([c[0] / area2, c[1] / area2, c[2] / area2]);
            tri_areas.push(area2 * 0.5);
            tri_centroids.push([
                (p[0][0] + p[1][0] + p[2][0]) / 3.0,
                (p[0][1] + p[1][1] + p[2][1]) / 3.0,
                (p[0][2] + p[1][2] + p[2][2]) / 3.0,
            ]);
        }
    }

    if tris.is_empty() {
        return ElementSnapFeatures::default();
    }

    // Build undirected edge -> incident triangle indices.
    let mut edge_tris: HashMap<(u32, u32), Vec<usize>> = HashMap::with_capacity(tris.len() * 3 / 2);
    for (ti, &[v0, v1, v2]) in tris.iter().enumerate() {
        for (a, b) in [(v0, v1), (v1, v2), (v2, v0)] {
            let e = if a < b { (a, b) } else { (b, a) };
            edge_tris.entry(e).or_default().push(ti);
        }
    }

    let mut out = ElementSnapFeatures::default();

    // 1. Planar face clustering via BFS across coplanar shared edges.
    let mut visited = vec![false; tris.len()];
    let mut queue = VecDeque::new();
    for seed in 0..tris.len() {
        if visited[seed] {
            continue;
        }
        visited[seed] = true;
        queue.push_back(seed);
        let seed_n = tri_normals[seed];
        let seed_p = tri_centroids[seed];
        let mut area_sum = 0.0;
        let mut centroid_sum = [0.0; 3];
        let mut normal_sum = [0.0; 3];

        while let Some(ti) = queue.pop_front() {
            let a = tri_areas[ti];
            let c = tri_centroids[ti];
            let n = tri_normals[ti];
            area_sum += a;
            centroid_sum[0] += c[0] * a;
            centroid_sum[1] += c[1] * a;
            centroid_sum[2] += c[2] * a;
            normal_sum[0] += n[0] * a;
            normal_sum[1] += n[1] * a;
            normal_sum[2] += n[2] * a;

            let [v0, v1, v2] = tris[ti];
            for (u, v) in [(v0, v1), (v1, v2), (v2, v0)] {
                let e = if u < v { (u, v) } else { (v, u) };
                if let Some(adj) = edge_tris.get(&e) {
                    for &nj in adj {
                        if visited[nj] {
                            continue;
                        }
                        if dot3(tri_normals[nj], seed_n) > 0.9985
                            && dot3(sub3(tri_centroids[nj], seed_p), seed_n).abs() < 0.05
                        {
                            visited[nj] = true;
                            queue.push_back(nj);
                        }
                    }
                }
            }
        }

        if area_sum >= 0.25 {
            if let Some(avg_n) = norm3(normal_sum) {
                out.face_centers.push(FaceCenter3D {
                    pos: [
                        centroid_sum[0] / area_sum,
                        centroid_sum[1] / area_sum,
                        centroid_sum[2] / area_sum,
                    ],
                    normal: avg_n,
                    area: area_sum,
                });
            }
        }
    }

    // 2. Sharp feature edges (boundary or dihedral angle > ~20°).
    let mut sharp_edges: Vec<(u32, u32)> = Vec::new();
    for (&(u, v), inc) in &edge_tris {
        let is_sharp = if inc.len() == 1 {
            true
        } else {
            let n0 = tri_normals[inc[0]];
            inc[1..].iter().any(|&ti| dot3(n0, tri_normals[ti]) < 0.94)
        };
        if is_sharp && dist3(verts[u as usize], verts[v as usize]) > 1e-4 {
            sharp_edges.push((u, v));
        }
    }

    // Build sharp-edge adjacency to chain collinear straight edges & detect circles/corners.
    let mut v_adj: HashMap<u32, Vec<usize>> = HashMap::new();
    for (ei, &(u, v)) in sharp_edges.iter().enumerate() {
        v_adj.entry(u).or_default().push(ei);
        v_adj.entry(v).or_default().push(ei);
    }

    let is_corner = |v: u32| -> bool {
        let Some(inc) = v_adj.get(&v) else { return false };
        if inc.len() != 2 {
            return true;
        }
        let other = |ei: usize| {
            let (a, b) = sharp_edges[ei];
            if a == v { b } else { a }
        };
        let d0 = norm3(sub3(verts[other(inc[0]) as usize], verts[v as usize]));
        let d1 = norm3(sub3(verts[other(inc[1]) as usize], verts[v as usize]));
        match (d0, d1) {
            (Some(a), Some(b)) => dot3(a, b) > -0.996, // not collinear (turn > ~5°)
            _ => true,
        }
    };

    let is_hard_corner = |v: u32| -> bool {
        let Some(inc) = v_adj.get(&v) else { return false };
        if inc.len() != 2 {
            return true;
        }
        let other = |ei: usize| {
            let (a, b) = sharp_edges[ei];
            if a == v { b } else { a }
        };
        let d0 = norm3(sub3(verts[other(inc[0]) as usize], verts[v as usize]));
        let d1 = norm3(sub3(verts[other(inc[1]) as usize], verts[v as usize]));
        match (d0, d1) {
            (Some(a), Some(b)) => dot3(a, b) > -0.85, // sharp turn > ~32° (excludes smooth circle vertices)
            _ => true,
        }
    };

    // Emit true corner vertices (junctions and sharp angle corners).
    for &v in v_adj.keys() {
        if is_hard_corner(v) {
            push_unique_pt(&mut out.vertices, verts[v as usize], 0.05);
        }
    }

    // Walk sharp edges into collinear straight segments AND curved chains (for circles/arcs).
    let mut edge_used = vec![false; sharp_edges.len()];

    // First: merge maximal straight collinear chains (degree-2 smooth straight vertices merged away).
    let mut emit_chain = |chain: &[u32], closed: bool| {
        if chain.len() < 2 {
            return;
        }
        // Check if this chain forms a circular arc or closed circle.
        let pts: Vec<[f64; 3]> = chain.iter().map(|&v| verts[v as usize]).collect();
        if pts.len() >= 4 {
            if let Some(circ) = try_fit_circle_3d(&pts) {
                push_unique_circle(&mut out.circle_centers, circ);
            }
        }
        // Break chain into maximal straight runs (collinear dot > 0.998).
        let mut run_start = 0usize;
        let last = chain.len() - 1;
        while run_start < last {
            let mut run_end = run_start + 1;
            if let Some(dir0) = norm3(sub3(pts[run_end], pts[run_start])) {
                while run_end < last {
                    if let Some(dir_next) = norm3(sub3(pts[run_end + 1], pts[run_end])) {
                        if dot3(dir0, dir_next) > 0.998 {
                            run_end += 1;
                            continue;
                        }
                    }
                    break;
                }
            }
            let a = pts[run_start];
            let b = pts[run_end];
            let seg_len = dist3(a, b);
            if seg_len > 1e-3 {
                out.edges.push(EdgeSeg3D { a, b });
                // Only emit edge midpoints for genuinely straight segments (not tiny polygon chords of a circle).
                let is_straight_feature = run_end > run_start + 1
                    || (!closed && chain.len() == 2)
                    || (is_hard_corner(chain[run_start]) && is_hard_corner(chain[run_end]));
                if is_straight_feature && seg_len >= 0.5 {
                    let mid = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5, (a[2] + b[2]) * 0.5];
                    push_unique_pt(&mut out.edge_midpoints, mid, 0.05);
                }
            }
            run_start = run_end;
        }
    };

    // Walk open chains starting from hard corners first.
    let mut starts: Vec<u32> = v_adj.keys().copied().filter(|&v| is_hard_corner(v)).collect();
    starts.sort_unstable();
    for start_v in starts {
        let Some(inc) = v_adj.get(&start_v) else { continue };
        for &first_ei in inc {
            if edge_used[first_ei] {
                continue;
            }
            let mut chain = vec![start_v];
            let mut cur_ei = first_ei;
            let mut cur_v = start_v;
            loop {
                edge_used[cur_ei] = true;
                let (a, b) = sharp_edges[cur_ei];
                let next_v = if a == cur_v { b } else { a };
                chain.push(next_v);
                cur_v = next_v;
                if is_hard_corner(cur_v) {
                    break;
                }
                let Some(ninc) = v_adj.get(&cur_v) else { break };
                let Some(&next_ei) = ninc.iter().find(|&&ei| !edge_used[ei]) else { break };
                cur_ei = next_ei;
            }
            emit_chain(&chain, false);
        }
    }

    // Walk remaining closed smooth loops (e.g. cylinder rims, circular holes, fillets).
    for first_ei in 0..sharp_edges.len() {
        if edge_used[first_ei] {
            continue;
        }
        let (start_v, _) = sharp_edges[first_ei];
        let mut chain = vec![start_v];
        let mut cur_ei = first_ei;
        let mut cur_v = start_v;
        loop {
            edge_used[cur_ei] = true;
            let (a, b) = sharp_edges[cur_ei];
            let next_v = if a == cur_v { b } else { a };
            chain.push(next_v);
            cur_v = next_v;
            if cur_v == start_v {
                break;
            }
            let Some(ninc) = v_adj.get(&cur_v) else { break };
            let Some(&next_ei) = ninc.iter().find(|&&ei| !edge_used[ei]) else { break };
            cur_ei = next_ei;
        }
        let closed = chain.len() >= 3 && chain.first() == chain.last();
        // If a smooth closed loop also had non-collinear corners (like a 4-vertex square), keep vertices.
        if closed && chain.len() <= 9 {
            for &v in &chain[..chain.len() - 1] {
                if is_corner(v) {
                    push_unique_pt(&mut out.vertices, verts[v as usize], 0.05);
                }
            }
        }
        emit_chain(&chain, closed);
    }

    out
}

fn extract_aabb_fallback(bounds: makepad_math::Aabb) -> ElementSnapFeatures {
    let mut out = ElementSnapFeatures::default();
    let min = [bounds.min.x as f64 * 1000.0, bounds.min.y as f64 * 1000.0, bounds.min.z as f64 * 1000.0];
    let max = [bounds.max.x as f64 * 1000.0, bounds.max.y as f64 * 1000.0, bounds.max.z as f64 * 1000.0];
    if max[0] <= min[0] || max[1] <= min[1] || max[2] <= min[2] {
        return out;
    }
    let mid = [(min[0] + max[0]) * 0.5, (min[1] + max[1]) * 0.5, (min[2] + max[2]) * 0.5];
    let sx = max[0] - min[0];
    let sy = max[1] - min[1];
    let sz = max[2] - min[2];
    out.face_centers.extend_from_slice(&[
        FaceCenter3D { pos: [mid[0], mid[1], max[2]], normal: [0.0, 0.0, 1.0], area: sx * sy },
        FaceCenter3D { pos: [mid[0], mid[1], min[2]], normal: [0.0, 0.0, -1.0], area: sx * sy },
        FaceCenter3D { pos: [max[0], mid[1], mid[2]], normal: [1.0, 0.0, 0.0], area: sy * sz },
        FaceCenter3D { pos: [min[0], mid[1], mid[2]], normal: [-1.0, 0.0, 0.0], area: sy * sz },
        FaceCenter3D { pos: [mid[0], max[1], mid[2]], normal: [0.0, 1.0, 0.0], area: sx * sz },
        FaceCenter3D { pos: [mid[0], min[1], mid[2]], normal: [0.0, -1.0, 0.0], area: sx * sz },
    ]);
    for ix in [min[0], max[0]] {
        for iy in [min[1], max[1]] {
            for iz in [min[2], max[2]] {
                out.vertices.push([ix, iy, iz]);
            }
        }
    }
    out
}

/// Cached rest-space features for `element_id` in `scene`.
pub fn cached_features(scene: &Scene, element_id: ElementId) -> Arc<ElementSnapFeatures> {
    SNAP_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if cache.generation != scene.generation {
            cache.generation = scene.generation;
            cache.elements.clear();
        }
        cache
            .elements
            .entry(element_id)
            .or_insert_with(|| Arc::new(extract_element_features(scene, element_id)))
            .clone()
    })
}

/// Project a 3D point (mm) into `(plane, z)` if within `tol_mm` of the plane.
#[inline]
fn project_3d_to_plane(plane: Option<SketchPlane>, z: f64, p3: [f64; 3], tol_mm: f64) -> Option<[f64; 2]> {
    match plane {
        None => ((p3[2] - z).abs() <= tol_mm).then_some([p3[0], p3[1]]),
        Some(pl) => {
            let o3 = [
                pl.origin[0] + pl.normal[0] * z,
                pl.origin[1] + pl.normal[1] * z,
                pl.origin[2] + pl.normal[2] * z,
            ];
            let d = sub3(p3, o3);
            let dn = dot3(d, pl.normal).abs();
            (dn <= tol_mm).then_some([dot3(d, pl.u), dot3(d, pl.v)])
        }
    }
}

#[inline]
fn plane_normal(plane: Option<SketchPlane>) -> [f64; 3] {
    plane.map_or([0.0, 0.0, 1.0], |pl| pl.normal)
}

/// Collect all 3D object snap targets lying on (within 0.5 mm of) the active workplane `(plane, z)`.
/// `focus_elem` prioritizes features on the currently hovered/targeted 3D part face.
pub fn collect_plane_snaps(
    state: &AppState,
    pane: PaneId,
    plane: Option<SketchPlane>,
    z: f64,
    focus_elem: Option<ElementId>,
) -> ObjPlaneSnaps {
    let mut out = ObjPlaneSnaps::default();
    if state.plate.parts.is_empty() || state.scene.elements.is_empty() {
        return out;
    }
    let pn = plane_normal(plane);
    let poses = state.pane_poses(pane);

    for part in &state.plate.parts {
        let Some(id) = part.element else { continue };
        if !state.is_visible(id)
            || state.plate.is_context(id)
            || state.case_hidden_in(pane, id)
            || (state.is_ghost_under(poses, id) && !state.is_pickable_sheet(id))
        {
            continue;
        }
        let pose = state.pose_in(pane, id);
        let feats = cached_features(&state.scene, id);
        let on_focus = focus_elem == Some(id);

        for fc in &feats.face_centers {
            let fn_world = pose_dir(pose, fc.normal);
            if dot3(fn_world, pn).abs() < 0.98 {
                continue;
            }
            let p_world = pose_point_mm(pose, fc.pos);
            if let Some(q) = project_3d_to_plane(plane, z, p_world, 0.35) {
                out.points.push(ObjSnapPoint2D {
                    pos: q,
                    kind: ObjSnapKind::FaceCenter,
                    on_focus_part: on_focus,
                });
            }
        }

        for cc in &feats.circle_centers {
            let cn_world = pose_dir(pose, cc.normal);
            if dot3(cn_world, pn).abs() < 0.95 {
                continue;
            }
            let p_world = pose_point_mm(pose, cc.pos);
            if let Some(q) = project_3d_to_plane(plane, z, p_world, 0.5) {
                out.points.push(ObjSnapPoint2D {
                    pos: q,
                    kind: ObjSnapKind::CircleCenter,
                    on_focus_part: on_focus,
                });
            }
        }

        for &v in &feats.vertices {
            let p_world = pose_point_mm(pose, v);
            if let Some(q) = project_3d_to_plane(plane, z, p_world, 0.5) {
                out.points.push(ObjSnapPoint2D {
                    pos: q,
                    kind: ObjSnapKind::Vertex,
                    on_focus_part: on_focus,
                });
            }
        }

        for &m in &feats.edge_midpoints {
            let p_world = pose_point_mm(pose, m);
            if let Some(q) = project_3d_to_plane(plane, z, p_world, 0.5) {
                out.points.push(ObjSnapPoint2D {
                    pos: q,
                    kind: ObjSnapKind::EdgeMidpoint,
                    on_focus_part: on_focus,
                });
            }
        }

        for seg in &feats.edges {
            let a_world = pose_point_mm(pose, seg.a);
            let b_world = pose_point_mm(pose, seg.b);
            if let (Some(a2), Some(b2)) = (
                project_3d_to_plane(plane, z, a_world, 0.5),
                project_3d_to_plane(plane, z, b_world, 0.5),
            ) {
                out.edges.push((a2, b2));
            }
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::batch::{RenderBatch, Vertex};
    use crate::model::ids::MaterialId;
    use crate::model::scene::Element;
    use makepad_math::{Aabb, Vec3f};

    fn make_box_scene(min_mm: [f64; 3], max_mm: [f64; 3]) -> Scene {
        let mut batch = RenderBatch::default();
        let mut add_quad = |p0: [f64; 3], p1: [f64; 3], p2: [f64; 3], p3: [f64; 3], n: [f32; 3]| {
            let base = batch.vertex_count() as u32;
            for p in [p0, p1, p2, p3] {
                batch.push_vertex(&Vertex {
                    position: [(p[0] * 0.001) as f32, (p[1] * 0.001) as f32, (p[2] * 0.001) as f32],
                    element: 0.0,
                    normal: n,
                    _pad: 0.0,
                    uv: [0.0, 0.0],
                    _pad2: [0.0, 0.0],
                });
            }
            batch.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        };
        let [x0, y0, z0] = min_mm;
        let [x1, y1, z1] = max_mm;
        // +Z top, -Z bottom, +X right, -X left, +Y back, -Y front
        add_quad([x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1], [0.0, 0.0, 1.0]);
        add_quad([x0, y1, z0], [x1, y1, z0], [x1, y0, z0], [x0, y0, z0], [0.0, 0.0, -1.0]);
        add_quad([x1, y0, z0], [x1, y1, z0], [x1, y1, z1], [x1, y0, z1], [1.0, 0.0, 0.0]);
        add_quad([x0, y1, z0], [x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [-1.0, 0.0, 0.0]);
        add_quad([x1, y1, z0], [x0, y1, z0], [x0, y1, z1], [x1, y1, z1], [0.0, 1.0, 0.0]);
        add_quad([x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1], [0.0, -1.0, 0.0]);

        let mut scene = Scene::empty();
        scene.elements.push(Element {
            id: ElementId(0),
            name: "cube".into(),
            bounds: Aabb {
                min: Vec3f { x: (x0 * 0.001) as f32, y: (y0 * 0.001) as f32, z: (z0 * 0.001) as f32 },
                max: Vec3f { x: (x1 * 0.001) as f32, y: (y1 * 0.001) as f32, z: (z1 * 0.001) as f32 },
            },
            ranges: vec![(0, 0, batch.indices.len() as u32)],
            triangle_count: 12,
        });
        batch.material = MaterialId(0);
        scene.batches.push(batch);
        scene
    }

    #[test]
    fn cube_extracts_exact_six_face_centers_eight_vertices_twelve_midpoints() {
        // Off-center box: X in [10, 50], Y in [20, 40], Z in [0, 30]
        // Center is (30, 30, 15).
        let scene = make_box_scene([10.0, 20.0, 0.0], [50.0, 40.0, 30.0]);
        let f = extract_element_features(&scene, ElementId(0));

        assert_eq!(f.face_centers.len(), 6, "box must have 6 planar face centers");
        assert_eq!(f.vertices.len(), 8, "box must have 8 corner vertices");
        assert_eq!(f.edge_midpoints.len(), 12, "box must have 12 edge midpoints");
        assert_eq!(f.edges.len(), 12, "box must have 12 sharp edges");

        let has_fc = |target: [f64; 3]| {
            f.face_centers.iter().any(|fc| dist3(fc.pos, target) < 1e-3)
        };
        assert!(has_fc([30.0, 30.0, 30.0]), "top face center");
        assert!(has_fc([30.0, 30.0, 0.0]), "bottom face center");
        assert!(has_fc([50.0, 30.0, 15.0]), "+X face center");
        assert!(has_fc([10.0, 30.0, 15.0]), "-X face center");
        assert!(has_fc([30.0, 40.0, 15.0]), "+Y face center");
        assert!(has_fc([30.0, 20.0, 15.0]), "-Y face center");
    }

    #[test]
    fn cylinder_extracts_exact_cap_and_circle_centers() {
        let mut batch = RenderBatch::default();
        let segs = 32usize;
        let cx = 25.0_f64;
        let cy = -10.0_f64;
        let r = 12.0_f64;
        let z0 = 0.0_f64;
        let z1 = 20.0_f64;
        let push_v = |batch: &mut RenderBatch, p: [f64; 3], n: [f32; 3]| -> u32 {
            let idx = batch.vertex_count() as u32;
            batch.push_vertex(&Vertex {
                position: [(p[0] * 0.001) as f32, (p[1] * 0.001) as f32, (p[2] * 0.001) as f32],
                element: 0.0,
                normal: n,
                _pad: 0.0,
                uv: [0.0, 0.0],
                _pad2: [0.0, 0.0],
            });
            idx
        };
        let top_c = push_v(&mut batch, [cx, cy, z1], [0.0, 0.0, 1.0]);
        let bot_c = push_v(&mut batch, [cx, cy, z0], [0.0, 0.0, -1.0]);
        let mut top_ring = Vec::new();
        let mut bot_ring = Vec::new();
        for i in 0..segs {
            let a = std::f64::consts::TAU * i as f64 / segs as f64;
            let (ca, sa) = (a.cos(), a.sin());
            top_ring.push(push_v(&mut batch, [cx + r * ca, cy + r * sa, z1], [0.0, 0.0, 1.0]));
            bot_ring.push(push_v(&mut batch, [cx + r * ca, cy + r * sa, z0], [0.0, 0.0, -1.0]));
        }
        for i in 0..segs {
            let j = (i + 1) % segs;
            batch.indices.extend_from_slice(&[top_c, top_ring[i], top_ring[j]]);
            batch.indices.extend_from_slice(&[bot_c, bot_ring[j], bot_ring[i]]);
            // Side quad
            let a0 = std::f64::consts::TAU * i as f64 / segs as f64;
            let a1 = std::f64::consts::TAU * j as f64 / segs as f64;
            let s0 = push_v(&mut batch, [cx + r * a0.cos(), cy + r * a0.sin(), z0], [a0.cos() as f32, a0.sin() as f32, 0.0]);
            let s1 = push_v(&mut batch, [cx + r * a1.cos(), cy + r * a1.sin(), z0], [a1.cos() as f32, a1.sin() as f32, 0.0]);
            let s2 = push_v(&mut batch, [cx + r * a1.cos(), cy + r * a1.sin(), z1], [a1.cos() as f32, a1.sin() as f32, 0.0]);
            let s3 = push_v(&mut batch, [cx + r * a0.cos(), cy + r * a0.sin(), z1], [a0.cos() as f32, a0.sin() as f32, 0.0]);
            batch.indices.extend_from_slice(&[s0, s1, s2, s0, s2, s3]);
        }
        let mut scene = Scene::empty();
        scene.elements.push(Element {
            id: ElementId(0),
            name: "cyl".into(),
            bounds: Aabb {
                min: Vec3f { x: ((cx - r) * 0.001) as f32, y: ((cy - r) * 0.001) as f32, z: 0.0 },
                max: Vec3f { x: ((cx + r) * 0.001) as f32, y: ((cy + r) * 0.001) as f32, z: (z1 * 0.001) as f32 },
            },
            ranges: vec![(0, 0, batch.indices.len() as u32)],
            triangle_count: (batch.indices.len() / 3) as u32,
        });
        scene.batches.push(batch);

        let f = extract_element_features(&scene, ElementId(0));
        assert!(
            f.face_centers.iter().any(|fc| dist3(fc.pos, [cx, cy, z1]) < 0.05),
            "top cylinder cap face center should match exact center"
        );
        assert!(
            f.circle_centers.iter().any(|cc| dist3(cc.pos, [cx, cy, z1]) < 0.05 && (cc.radius - r).abs() < 0.1),
            "top rim circle center should be fitted accurately"
        );
        assert!(
            f.vertices.is_empty(),
            "smooth cylinder rim should not emit spurious polygon corner vertices"
        );
    }
}
