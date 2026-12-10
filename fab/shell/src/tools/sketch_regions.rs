//! 2D planar subdivision of overlapping sketch shapes and splines.
//!
//! When shapes or splines on the same sketch plane overlap (intersecting edges, shared edges,
//! open splines splitting closed shapes, or shapes nested inside one another), this module
//! decomposes them into:
//! - Individually selectable **line segments** (`ChainSegment`) split at intersection junctions
//!   and sharp polygon corners (keeping smooth circle/spline arcs intact between junctions).
//! - Individually selectable elementary **fill regions** (`FillRegion`), each a minimal bounded
//!   planar face with exact outer boundary and optional holes.
//!
//! Additive selection of multiple fill regions computes their exact 2D boolean union in O(E)
//! by cancelling opposite directed boundary half-edges; additive selection of multiple line
//! segments detects closure and composes the enclosed region(s) (with holes) ready for extrusion.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use crate::api::{ShapeKind, SketchSpline};
use crate::tools::sketch::{curve_with_handles, Key};
use makepad_csg_cad::region::{clean_loop, contains, signed_area2};

/// Vertex welding tolerance (plate mm).
const SNAP: f64 = 1e-3;
/// Spatial hash cell size for welding vertices.
const CELL: f64 = 2e-3;
/// Turning-angle cosine threshold below which a degree-2 vertex splits a line segment (~25°).
/// Smooth circles (64 segs: 5.6°, cos 0.995) and rounded-rect arcs (15°, cos 0.966) stay merged,
/// while sharp rectangle/polygon corners (60–120°) split into individual selectable edges.
const SHARP_COS: f64 = 0.9063;
/// Minimum face area (mm²) to count as a selectable bounded fill region.
const MIN_AREA: f64 = 1e-3;
/// Curve samples per span for smooth splines.
const SMOOTH_PER: usize = 12;
/// Circle discretization segments for accurate overlap intersections.
const CIRCLE_SEGS: usize = 64;

/// Stable identifier for an elementary bounded fill region.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RegionId(pub u64);

/// Stable identifier for a logical selectable line/arc segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SegId(pub u64);

/// One selectable line or smooth arc segment between junctions / sharp corners.
#[derive(Clone, Debug)]
pub struct ChainSegment {
    pub id: SegId,
    pub cluster: usize,
    pub z: f64,
    pub z_key: i64,
    pub instance: String,
    pub start_v: usize,
    pub end_v: usize,
    pub points: Vec<[f64; 2]>,
    pub micro_edges: Vec<usize>,
    pub closed: bool,
    pub source_splines: Vec<Key>,
}

/// One elementary bounded fill face of an overlapping cluster.
#[derive(Clone, Debug)]
pub struct FillRegion {
    pub id: RegionId,
    pub cluster: usize,
    pub z: f64,
    pub z_key: i64,
    pub instance: String,
    /// Counter-clockwise outer boundary (plate mm).
    pub outer: Vec<[f64; 2]>,
    /// Clockwise hole boundaries (plate mm).
    pub holes: Vec<Vec<[f64; 2]>>,
    /// Directed micro-edges bounding this face (`(edge_idx, forward)` where `forward` = `u -> v`).
    pub boundary: Vec<(usize, bool)>,
    pub area: f64,
    /// Guaranteed interior point for handles/labels.
    pub anchor: [f64; 2],
    pub source_splines: Vec<Key>,
}

/// A composed closed planar shape ready for display and extrusion.
#[derive(Clone, Debug, PartialEq)]
pub struct ComposedRegion {
    pub z: f64,
    pub instance: String,
    pub outer: Vec<[f64; 2]>,
    pub holes: Vec<Vec<[f64; 2]>>,
    pub area: f64,
    pub anchor: [f64; 2],
}

/// Result of composing a set of selected line segments.
#[derive(Clone, Debug, PartialEq)]
pub enum SegmentCompose {
    Empty,
    /// Selected segments still have open endpoints (odd degree vertices).
    Open { z: f64, open_ends: Vec<[f64; 2]> },
    /// Selected segments close cleanly into one or more extrudable regions.
    Closed(Vec<ComposedRegion>),
}

/// One connected overlapping cluster of splines on a single Z plane.
#[derive(Clone, Debug)]
pub struct PlaneCluster {
    pub z: f64,
    pub z_key: i64,
    pub instance: String,
    pub splines: Vec<Key>,
    pub vertices: Vec<[f64; 2]>,
    pub micro_edges: Vec<(usize, usize)>,
    pub segments: Vec<ChainSegment>,
    pub regions: Vec<FillRegion>,
}

/// Full planar arrangement of all overlapping spline clusters across all Z planes.
#[derive(Clone, Debug, Default)]
pub struct Arrangement {
    pub clusters: Vec<PlaneCluster>,
    /// Every spline belonging to an overlapping cluster (size >= 2 or self-intersecting).
    pub overlapping_splines: HashSet<Key>,
}

fn z_key(z: f64) -> i64 {
    (z * 1000.0).round() as i64
}

fn quant(v: f64) -> i64 {
    (v * 200.0).round() as i64
}

fn hash_seg(zk: i64, pts: &[[f64; 2]]) -> SegId {
    let mut h = DefaultHasher::new();
    zk.hash(&mut h);
    let a = pts.first().copied().unwrap_or([0.0; 2]);
    let b = pts.last().copied().unwrap_or([0.0; 2]);
    let m = pts[pts.len() / 2];
    let qa = (quant(a[0]), quant(a[1]));
    let qb = (quant(b[0]), quant(b[1]));
    let qm = (quant(m[0]), quant(m[1]));
    let (lo, hi) = if qa <= qb { (qa, qb) } else { (qb, qa) };
    lo.hash(&mut h);
    qm.hash(&mut h);
    hi.hash(&mut h);
    pts.len().hash(&mut h);
    SegId(h.finish())
}

fn hash_region(zk: i64, anchor: [f64; 2], area: f64, outer: &[[f64; 2]]) -> RegionId {
    let mut h = DefaultHasher::new();
    zk.hash(&mut h);
    quant(anchor[0]).hash(&mut h);
    quant(anchor[1]).hash(&mut h);
    ((area * 100.0).round() as i64).hash(&mut h);
    let (lo, hi) = bounds_2d(outer);
    quant(lo[0]).hash(&mut h);
    quant(lo[1]).hash(&mut h);
    quant(hi[0]).hash(&mut h);
    quant(hi[1]).hash(&mut h);
    RegionId(h.finish())
}

fn bounds_2d(pts: &[[f64; 2]]) -> ([f64; 2], [f64; 2]) {
    pts.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
        ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])])
    })
}

fn aabb_overlap(a: ([f64; 2], [f64; 2]), b: ([f64; 2], [f64; 2]), pad: f64) -> bool {
    a.0[0] <= b.1[0] + pad && b.0[0] <= a.1[0] + pad && a.0[1] <= b.1[1] + pad && b.0[1] <= a.1[1] + pad
}

fn dist2(a: [f64; 2], b: [f64; 2]) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    dx * dx + dy * dy
}

/// Discretize a `SketchSpline` into an ordered polyline (without duplicate closing vertex).
pub fn discretize_spline(s: &SketchSpline) -> Vec<[f64; 2]> {
    let mut raw: Vec<[f64; 2]> = if let Some(sh) = s.shape {
        match sh.kind {
            ShapeKind::Circle => {
                let (rx, ry) = sh.radii();
                if rx < 1e-6 || ry < 1e-6 {
                    return Vec::new();
                }
                let (sn, cs) = sh.turn.to_radians().sin_cos();
                (0..CIRCLE_SEGS)
                    .map(|i| {
                        let a = std::f64::consts::TAU * i as f64 / CIRCLE_SEGS as f64;
                        let (lx, ly) = (rx * a.cos(), ry * a.sin());
                        [sh.center[0] + lx * cs - ly * sn, sh.center[1] + lx * sn + ly * cs]
                    })
                    .collect()
            }
            ShapeKind::Arc => {
                let r = sh.size[0].abs();
                let sweep = sh.size[1];
                if r < 1e-6 || sweep.abs() < 1e-3 {
                    return Vec::new();
                }
                let segs = ((CIRCLE_SEGS as f64 * (sweep.abs() / 360.0)).ceil() as usize).clamp(8, CIRCLE_SEGS);
                let a0 = sh.turn.to_radians();
                let da = sweep.to_radians() / segs as f64;
                (0..=segs)
                    .map(|i| {
                        let a = a0 + da * i as f64;
                        [sh.center[0] + r * a.cos(), sh.center[1] + r * a.sin()]
                    })
                    .collect()
            }
            ShapeKind::Rect if sh.corner > 1e-6 => sh.outline().0,
            _ => s.points.clone(),
        }
    } else if s.has_curves() {
        let mut c = curve_with_handles(&s.points, &s.handles, s.smooth, s.closed, SMOOTH_PER);
        if s.closed && c.len() > 1 && dist2(c[0], *c.last().unwrap()) < 1e-10 {
            c.pop();
        }
        c
    } else {
        s.points.clone()
    };

    let mut pts: Vec<[f64; 2]> = Vec::with_capacity(raw.len());
    for p in raw.drain(..) {
        if pts.last().is_none_or(|&q| dist2(p, q) > 1e-10) {
            pts.push(p);
        }
    }
    if s.closed {
        while pts.len() > 2 && dist2(pts[0], *pts.last().unwrap()) <= 1e-10 {
            pts.pop();
        }
    }
    pts
}

/// Guaranteed point strictly inside `outer` and outside all `holes`.
pub fn interior_anchor(outer: &[[f64; 2]], holes: &[Vec<[f64; 2]>]) -> [f64; 2] {
    if outer.is_empty() {
        return [0.0, 0.0];
    }
    let (lo, hi) = bounds_2d(outer);
    let mid = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5];
    let inside_region = |p: [f64; 2]| contains(outer, p) && !holes.iter().any(|h| contains(h, p));
    if inside_region(mid) {
        return mid;
    }
    // Horizontal scanline sweep at fractional heights: pick the midpoint of the widest interior span.
    let mut best: Option<(f64, [f64; 2])> = None;
    for frac in [0.5, 0.35, 0.65, 0.2, 0.8, 0.12, 0.88, 0.43, 0.57] {
        let y = lo[1] + (hi[1] - lo[1]) * frac;
        let mut xs = Vec::new();
        for ring in std::iter::once(outer).chain(holes.iter().map(Vec::as_slice)) {
            let n = ring.len();
            for i in 0..n {
                let (a, b) = (ring[i], ring[(i + 1) % n]);
                if (a[1] > y) != (b[1] > y) {
                    xs.push(a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]));
                }
            }
        }
        xs.sort_by(|a, b| a.total_cmp(b));
        for pair in xs.chunks_exact(2) {
            let w = pair[1] - pair[0];
            if w > 1e-6 {
                let p = [(pair[0] + pair[1]) * 0.5, y];
                if inside_region(p) && best.is_none_or(|(bw, _)| w > bw) {
                    best = Some((w, p));
                }
            }
        }
    }
    best.map_or(mid, |(_, p)| p)
}

/// Strictly interior probe point for a closed loop (for nesting holes into outer loops).
fn loop_interior_probe(ring: &[[f64; 2]]) -> [f64; 2] {
    interior_anchor(ring, &[])
}

/// Test whether two line segments intersect or come within `tol` mm of each other.
fn segs_touch_or_cross(a0: [f64; 2], a1: [f64; 2], b0: [f64; 2], b1: [f64; 2], tol: f64) -> bool {
    let ab_a = ([a0[0].min(a1[0]), a0[1].min(a1[1])], [a0[0].max(a1[0]), a0[1].max(a1[1])]);
    let ab_b = ([b0[0].min(b1[0]), b0[1].min(b1[1])], [b0[0].max(b1[0]), b0[1].max(b1[1])]);
    if !aabb_overlap(ab_a, ab_b, tol) {
        return false;
    }
    let da = [a1[0] - a0[0], a1[1] - a0[1]];
    let db = [b1[0] - b0[0], b1[1] - b0[1]];
    let la = da[0].hypot(da[1]);
    let lb = db[0].hypot(db[1]);
    if la < 1e-9 || lb < 1e-9 {
        return false;
    }
    let det = da[0] * db[1] - da[1] * db[0];
    if det.abs() > 1e-9 * la * lb {
        let r = [b0[0] - a0[0], b0[1] - a0[1]];
        let t = (r[0] * db[1] - r[1] * db[0]) / det;
        let u = (r[0] * da[1] - r[1] * da[0]) / det;
        if t >= -1e-6 && t <= 1.0 + 1e-6 && u >= -1e-6 && u <= 1.0 + 1e-6 {
            return true;
        }
    }
    let tol2 = tol * tol;
    pt_seg_dist2(b0, a0, a1) <= tol2
        || pt_seg_dist2(b1, a0, a1) <= tol2
        || pt_seg_dist2(a0, b0, b1) <= tol2
        || pt_seg_dist2(a1, b0, b1) <= tol2
}

fn pt_seg_dist2(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let l2 = ab[0] * ab[0] + ab[1] * ab[1];
    if l2 < 1e-18 {
        return dist2(p, a);
    }
    let t = (((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / l2).clamp(0.0, 1.0);
    dist2(p, [a[0] + ab[0] * t, a[1] + ab[1] * t])
}

fn project_param(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> (f64, f64) {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let l2 = ab[0] * ab[0] + ab[1] * ab[1];
    if l2 < 1e-18 {
        return (0.0, dist2(p, a));
    }
    let t = ((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / l2;
    let tc = t.clamp(0.0, 1.0);
    (t, dist2(p, [a[0] + ab[0] * tc, a[1] + ab[1] * tc]))
}

fn spline_edges(pts: &[[f64; 2]], closed: bool) -> Vec<([f64; 2], [f64; 2])> {
    if pts.len() < 2 {
        return Vec::new();
    }
    let n = pts.len();
    let count = if closed && n >= 3 { n } else { n - 1 };
    (0..count).map(|i| (pts[i], pts[(i + 1) % n])).collect()
}

fn splines_overlap(a_pts: &[[f64; 2]], a_closed: bool, b_pts: &[[f64; 2]], b_closed: bool) -> bool {
    if a_pts.len() < 2 || b_pts.len() < 2 {
        return false;
    }
    let ab_a = bounds_2d(a_pts);
    let ab_b = bounds_2d(b_pts);
    if !aabb_overlap(ab_a, ab_b, SNAP * 2.0) {
        return false;
    }
    let ea = spline_edges(a_pts, a_closed);
    let eb = spline_edges(b_pts, b_closed);
    for &(a0, a1) in &ea {
        for &(b0, b1) in &eb {
            if segs_touch_or_cross(a0, a1, b0, b1, SNAP * 2.0) {
                return true;
            }
        }
    }
    if a_closed && a_pts.len() >= 3 && b_pts.iter().any(|&p| contains(a_pts, p)) {
        return true;
    }
    if b_closed && b_pts.len() >= 3 && a_pts.iter().any(|&p| contains(b_pts, p)) {
        return true;
    }
    false
}

fn spline_self_intersects(pts: &[[f64; 2]], closed: bool) -> bool {
    let edges = spline_edges(pts, closed);
    let m = edges.len();
    if m < 4 {
        return false;
    }
    for i in 0..m {
        for j in (i + 2)..m {
            if closed && i == 0 && j + 1 == m {
                continue;
            }
            if segs_touch_or_cross(edges[i].0, edges[i].1, edges[j].0, edges[j].1, SNAP) {
                return true;
            }
        }
    }
    false
}

struct VertexWelder {
    verts: Vec<[f64; 2]>,
    grid: HashMap<(i64, i64), Vec<usize>>,
}

impl VertexWelder {
    fn new() -> Self {
        Self { verts: Vec::new(), grid: HashMap::new() }
    }

    fn insert(&mut self, p: [f64; 2]) -> usize {
        let gx = (p[0] / CELL).floor() as i64;
        let gy = (p[1] / CELL).floor() as i64;
        let snap2 = (SNAP * 2.0) * (SNAP * 2.0);
        let mut best: Option<(usize, f64)> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(bucket) = self.grid.get(&(gx + dx, gy + dy)) {
                    for &idx in bucket {
                        let d2 = dist2(self.verts[idx], p);
                        if d2 <= snap2 && best.is_none_or(|(_, bd)| d2 < bd) {
                            best = Some((idx, d2));
                        }
                    }
                }
            }
        }
        if let Some((idx, _)) = best {
            return idx;
        }
        let idx = self.verts.len();
        self.verts.push(p);
        self.grid.entry((gx, gy)).or_default().push(idx);
        idx
    }
}

struct RawEdge {
    a: [f64; 2],
    b: [f64; 2],
    aabb: ([f64; 2], [f64; 2]),
    spline_local: usize,
    edge_idx: usize,
    spline_len: usize,
    spline_closed: bool,
    key: Key,
}

fn circle_of(s: &SketchSpline) -> Option<([f64; 2], f64)> {
    let sh = s.shape?;
    if sh.kind == ShapeKind::Circle && sh.is_circular() {
        let r = sh.size[0].abs();
        (r > 1e-6).then_some((sh.center, r))
    } else {
        None
    }
}

/// Exact analytical intersection points of two circles `(c1, r1)` and `(c2, r2)`.
fn circle_circle_intersections(c1: [f64; 2], r1: f64, c2: [f64; 2], r2: f64) -> Vec<[f64; 2]> {
    let dx = c2[0] - c1[0];
    let dy = c2[1] - c1[1];
    let d = dx.hypot(dy);
    if d < 1e-9 || d > r1 + r2 + 1e-9 || d < (r1 - r2).abs() - 1e-9 {
        return Vec::new();
    }
    let a = (r1 * r1 - r2 * r2 + d * d) / (2.0 * d);
    let h2 = r1 * r1 - a * a;
    if h2 < -1e-6 {
        return Vec::new();
    }
    let h = h2.max(0.0).sqrt();
    let ux = dx / d;
    let uy = dy / d;
    let px = c1[0] + a * ux;
    let py = c1[1] + a * uy;
    if h < 1e-9 {
        vec![[px, py]]
    } else {
        vec![[px - h * uy, py + h * ux], [px + h * uy, py - h * ux]]
    }
}

/// Exact analytical intersection points of circle `(c, r)` with line segment `[a, b]`.
fn circle_segment_intersections(c: [f64; 2], r: f64, a: [f64; 2], b: [f64; 2]) -> Vec<[f64; 2]> {
    let d = [b[0] - a[0], b[1] - a[1]];
    let f = [a[0] - c[0], a[1] - c[1]];
    let qa = d[0] * d[0] + d[1] * d[1];
    if qa < 1e-18 {
        return Vec::new();
    }
    let qb = 2.0 * (f[0] * d[0] + f[1] * d[1]);
    let qc = f[0] * f[0] + f[1] * f[1] - r * r;
    let disc = qb * qb - 4.0 * qa * qc;
    if disc < -1e-9 * qa {
        return Vec::new();
    }
    let s = disc.max(0.0).sqrt();
    let mut out = Vec::with_capacity(2);
    for t in [(-qb - s) / (2.0 * qa), (-qb + s) / (2.0 * qa)] {
        if t >= -1e-6 && t <= 1.0 + 1e-6 {
            let tc = t.clamp(0.0, 1.0);
            let p = [a[0] + d[0] * tc, a[1] + d[1] * tc];
            if out.last().is_none_or(|&q| dist2(p, q) > 1e-10) {
                out.push(p);
            }
        }
    }
    out
}

fn ang_dist(a: f64, b: f64) -> f64 {
    let tau = std::f64::consts::TAU;
    let d = (a - b).rem_euclid(tau);
    d.min(tau - d)
}

/// Inject exact analytical circle-circle and circle-segment intersection points onto each
/// `ShapeKind::Circle` member so every arc vertex — including both intersection endpoints —
/// sits on the exact mathematical circle instead of being pulled inward by 64-gon chord sagitta.
fn refine_circle_members(members: &[(&SketchSpline, Vec<[f64; 2]>)]) -> Vec<Vec<[f64; 2]>> {
    let tau = std::f64::consts::TAU;
    // Drop uniform circle samples within ~1.4 deg of an exact intersection so no tiny sliver
    // micro-edges appear next to junctions.
    let min_sep = 0.25 * (tau / CIRCLE_SEGS as f64);
    members
        .iter()
        .enumerate()
        .map(|(i, (s, pts))| {
            let Some((c, r)) = circle_of(s) else {
                return pts.clone();
            };
            let mut exact_angles: Vec<f64> = Vec::new();
            for (j, (other_s, other_pts)) in members.iter().enumerate() {
                if i == j {
                    continue;
                }
                let hits = if let Some((c2, r2)) = circle_of(other_s) {
                    circle_circle_intersections(c, r, c2, r2)
                } else {
                    let mut h = Vec::new();
                    for (a, b) in spline_edges(other_pts, other_s.closed) {
                        h.extend(circle_segment_intersections(c, r, a, b));
                    }
                    h
                };
                for p in hits {
                    let ang = (p[1] - c[1]).atan2(p[0] - c[0]).rem_euclid(tau);
                    if !exact_angles.iter().any(|&a| ang_dist(a, ang) < 1e-6) {
                        exact_angles.push(ang);
                    }
                }
            }
            if exact_angles.is_empty() {
                return pts.clone();
            }
            let mut angles = exact_angles.clone();
            for k in 0..CIRCLE_SEGS {
                let a = tau * k as f64 / CIRCLE_SEGS as f64;
                if exact_angles.iter().all(|&ex| ang_dist(a, ex) > min_sep) {
                    angles.push(a);
                }
            }
            angles.sort_by(|a, b| a.total_cmp(b));
            angles
                .into_iter()
                .map(|a| [c[0] + r * a.cos(), c[1] + r * a.sin()])
                .collect()
        })
        .collect()
}

fn build_cluster(cluster_idx: usize, z: f64, zk: i64, members: &[(&SketchSpline, Vec<[f64; 2]>)]) -> PlaneCluster {
    let instance = members.first().map(|(s, _)| s.instance.clone()).unwrap_or_default();
    let splines: Vec<Key> = members.iter().map(|(s, _)| (s.instance.clone(), s.name.clone())).collect();
    let refined = refine_circle_members(members);

    // 1. Collect all atomic segments.
    let mut raw: Vec<RawEdge> = Vec::new();
    for (si, ((s, _), pts)) in members.iter().zip(&refined).enumerate() {
        let key = (s.instance.clone(), s.name.clone());
        let edges = spline_edges(pts, s.closed);
        let m = edges.len();
        for (ei, (a, b)) in edges.into_iter().enumerate() {
            if dist2(a, b) < 1e-10 {
                continue;
            }
            let aabb = ([a[0].min(b[0]), a[1].min(b[1])], [a[0].max(b[0]), a[1].max(b[1])]);
            raw.push(RawEdge { a, b, aabb, spline_local: si, edge_idx: ei, spline_len: m, spline_closed: s.closed, key: key.clone() });
        }
    }

    // 2. Pairwise intersections + near-endpoint T-junction splitting.
    let n_raw = raw.len();
    let mut splits: Vec<Vec<f64>> = vec![Vec::new(); n_raw];
    let tol_snap = SNAP * 2.0;
    let tol_snap2 = tol_snap * tol_snap;

    for i in 0..n_raw {
        for j in (i + 1)..n_raw {
            if !aabb_overlap(raw[i].aabb, raw[j].aabb, tol_snap) {
                continue;
            }
            // Skip consecutive edges of the same spline unless overlapping backwards.
            let same_adj = raw[i].spline_local == raw[j].spline_local
                && (raw[i].edge_idx + 1 == raw[j].edge_idx
                    || (raw[i].spline_closed && raw[i].edge_idx == 0 && raw[j].edge_idx + 1 == raw[i].spline_len));

            let (a0, a1) = (raw[i].a, raw[i].b);
            let (b0, b1) = (raw[j].a, raw[j].b);
            let da = [a1[0] - a0[0], a1[1] - a0[1]];
            let db = [b1[0] - b0[0], b1[1] - b0[1]];
            let la = da[0].hypot(da[1]);
            let lb = db[0].hypot(db[1]);
            let det = da[0] * db[1] - da[1] * db[0];

            if !same_adj && det.abs() > 1e-9 * la * lb {
                let r = [b0[0] - a0[0], b0[1] - a0[1]];
                let t = (r[0] * db[1] - r[1] * db[0]) / det;
                let u = (r[0] * da[1] - r[1] * da[0]) / det;
                if t >= -1e-6 && t <= 1.0 + 1e-6 && u >= -1e-6 && u <= 1.0 + 1e-6 {
                    let tc = t.clamp(0.0, 1.0);
                    let uc = u.clamp(0.0, 1.0);
                    if tc > 1e-6 && tc < 1.0 - 1e-6 {
                        splits[i].push(tc);
                    }
                    if uc > 1e-6 && uc < 1.0 - 1e-6 {
                        splits[j].push(uc);
                    }
                }
            }
            if !same_adj {
                // Parallel / collinear overlap and T-junction endpoint snapping.
                for p in [b0, b1] {
                    let (t, d2) = project_param(p, a0, a1);
                    if t > 1e-6 && t < 1.0 - 1e-6 && d2 <= tol_snap2 {
                        splits[i].push(t);
                    }
                }
                for p in [a0, a1] {
                    let (u, d2) = project_param(p, b0, b1);
                    if u > 1e-6 && u < 1.0 - 1e-6 && d2 <= tol_snap2 {
                        splits[j].push(u);
                    }
                }
            }
        }
    }

    // 3. Emit split sub-segments, weld vertices, and deduplicate undirected micro-edges.
    let mut welder = VertexWelder::new();
    let mut micro_edges: Vec<(usize, usize)> = Vec::new();
    let mut edge_map: HashMap<(usize, usize), usize> = HashMap::new();
    let mut edge_splines: Vec<Vec<Key>> = Vec::new();

    for (i, re) in raw.iter().enumerate() {
        let mut ts = std::mem::take(&mut splits[i]);
        ts.push(0.0);
        ts.push(1.0);
        ts.sort_by(|a, b| a.total_cmp(b));
        let mut uniq: Vec<f64> = Vec::with_capacity(ts.len());
        for t in ts {
            if uniq.last().is_none_or(|&prev| (t - prev).abs() > 1e-6) {
                uniq.push(t);
            }
        }
        let lerp = |t: f64| [re.a[0] + (re.b[0] - re.a[0]) * t, re.a[1] + (re.b[1] - re.a[1]) * t];
        for w in uniq.windows(2) {
            let u = welder.insert(lerp(w[0]));
            let v = welder.insert(lerp(w[1]));
            if u == v {
                continue;
            }
            let canon = if u < v { (u, v) } else { (v, u) };
            let ei = match edge_map.get(&canon) {
                Some(&ei) => ei,
                None => {
                    let ei = micro_edges.len();
                    micro_edges.push(canon);
                    edge_map.insert(canon, ei);
                    edge_splines.push(Vec::new());
                    ei
                }
            };
            if !edge_splines[ei].contains(&re.key) {
                edge_splines[ei].push(re.key.clone());
            }
        }
    }

    let vertices = welder.verts;

    // 4. Extract logical selectable line/arc segments (`ChainSegment`).
    let segments = extract_chain_segments(cluster_idx, z, zk, &instance, &vertices, &micro_edges, &edge_splines);

    // 5. Extract minimal bounded faces (`FillRegion`).
    let regions = extract_fill_regions(cluster_idx, z, zk, &instance, &vertices, &micro_edges, &edge_splines);

    PlaneCluster { z, z_key: zk, instance, splines, vertices, micro_edges, segments, regions }
}

fn extract_chain_segments(
    cluster_idx: usize,
    z: f64,
    zk: i64,
    instance: &str,
    vertices: &[[f64; 2]],
    micro_edges: &[(usize, usize)],
    edge_splines: &[Vec<Key>],
) -> Vec<ChainSegment> {
    let nv = vertices.len();
    let ne = micro_edges.len();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); nv];
    for (ei, &(u, v)) in micro_edges.iter().enumerate() {
        adj[u].push(ei);
        adj[v].push(ei);
    }

    let other = |ei: usize, v: usize| -> usize {
        let (a, b) = micro_edges[ei];
        if a == v { b } else { a }
    };

    // Split at degree != 2 junctions OR sharp corners (> ~25° turn).
    let mut is_split = vec![false; nv];
    for v in 0..nv {
        if adj[v].len() != 2 {
            is_split[v] = true;
        } else {
            let p = vertices[v];
            let p0 = vertices[other(adj[v][0], v)];
            let p1 = vertices[other(adj[v][1], v)];
            let d0 = [p[0] - p0[0], p[1] - p0[1]];
            let d1 = [p1[0] - p[0], p1[1] - p[1]];
            let l0 = d0[0].hypot(d0[1]);
            let l1 = d1[0].hypot(d1[1]);
            if l0 > 1e-9 && l1 > 1e-9 {
                let cos = (d0[0] * d1[0] + d0[1] * d1[1]) / (l0 * l1);
                if cos < SHARP_COS {
                    is_split[v] = true;
                }
            }
        }
    }

    let mut visited = vec![false; ne];
    let mut out = Vec::new();

    let build_chain = |start_v: usize, first_e: usize, visited: &mut [bool]| -> ChainSegment {
        let mut pts = vec![vertices[start_v]];
        let mut chain_edges = Vec::new();
        let mut sources: Vec<Key> = Vec::new();
        let mut cur_v = start_v;
        let mut cur_e = first_e;
        loop {
            visited[cur_e] = true;
            chain_edges.push(cur_e);
            for k in &edge_splines[cur_e] {
                if !sources.contains(k) {
                    sources.push(k.clone());
                }
            }
            let next_v = other(cur_e, cur_v);
            pts.push(vertices[next_v]);
            if is_split[next_v] || next_v == start_v {
                let seg_inst = sources.first().map(|k| k.0.clone()).unwrap_or_else(|| instance.to_string());
                let id = hash_seg(zk, &pts);
                return ChainSegment {
                    id,
                    cluster: cluster_idx,
                    z,
                    z_key: zk,
                    instance: seg_inst,
                    start_v,
                    end_v: next_v,
                    points: pts,
                    micro_edges: chain_edges,
                    closed: start_v == next_v,
                    source_splines: sources,
                };
            }
            let next_e = adj[next_v].iter().copied().find(|&e| e != cur_e && !visited[e]);
            match next_e {
                Some(e) => {
                    cur_v = next_v;
                    cur_e = e;
                }
                None => {
                    let seg_inst = sources.first().map(|k| k.0.clone()).unwrap_or_else(|| instance.to_string());
                    let id = hash_seg(zk, &pts);
                    return ChainSegment {
                        id,
                        cluster: cluster_idx,
                        z,
                        z_key: zk,
                        instance: seg_inst,
                        start_v,
                        end_v: next_v,
                        points: pts,
                        micro_edges: chain_edges,
                        closed: start_v == next_v,
                        source_splines: sources,
                    };
                }
            }
        }
    };

    // First trace all chains starting at split vertices.
    for v in 0..nv {
        if !is_split[v] {
            continue;
        }
        for &ei in &adj[v] {
            if !visited[ei] {
                out.push(build_chain(v, ei, &mut visited));
            }
        }
    }
    // Then trace any remaining pure smooth closed loops (0 junctions, 0 sharp corners).
    for ei in 0..ne {
        if !visited[ei] {
            let start_v = micro_edges[ei].0;
            out.push(build_chain(start_v, ei, &mut visited));
        }
    }
    out
}

/// Strip consecutive `(e, fwd)` + `(e, !fwd)` backtrack pairs (bridges / dangling spikes).
fn strip_pinches(mut cycle: Vec<(usize, bool)>) -> Vec<(usize, bool)> {
    loop {
        let mut changed = false;
        let mut i = 0;
        while cycle.len() >= 2 && i < cycle.len() {
            let j = (i + 1) % cycle.len();
            if cycle[i].0 == cycle[j].0 && cycle[i].1 != cycle[j].1 {
                if j > i {
                    cycle.remove(j);
                    cycle.remove(i);
                } else {
                    cycle.remove(i);
                    cycle.remove(j);
                }
                changed = true;
                break;
            }
            i += 1;
        }
        if !changed {
            break;
        }
    }
    cycle
}

fn cycle_points(cycle: &[(usize, bool)], vertices: &[[f64; 2]], micro_edges: &[(usize, usize)]) -> Vec<[f64; 2]> {
    cycle
        .iter()
        .map(|&(ei, fwd)| {
            let (u, v) = micro_edges[ei];
            vertices[if fwd { u } else { v }]
        })
        .collect()
}

fn extract_fill_regions(
    cluster_idx: usize,
    z: f64,
    zk: i64,
    instance: &str,
    vertices: &[[f64; 2]],
    micro_edges: &[(usize, usize)],
    edge_splines: &[Vec<Key>],
) -> Vec<FillRegion> {
    let nv = vertices.len();
    let ne = micro_edges.len();
    if ne < 3 {
        return Vec::new();
    }

    // Iteratively peel degree-1 vertices (open tails cannot enclose area).
    let mut active = vec![true; ne];
    let mut deg = vec![0usize; nv];
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); nv];
    for (ei, &(u, v)) in micro_edges.iter().enumerate() {
        adj[u].push(ei);
        adj[v].push(ei);
        deg[u] += 1;
        deg[v] += 1;
    }
    let mut stack: Vec<usize> = (0..nv).filter(|&v| deg[v] == 1).collect();
    while let Some(v) = stack.pop() {
        if deg[v] != 1 {
            continue;
        }
        if let Some(&ei) = adj[v].iter().find(|&&e| active[e]) {
            active[ei] = false;
            let (a, b) = micro_edges[ei];
            deg[a] = deg[a].saturating_sub(1);
            deg[b] = deg[b].saturating_sub(1);
            let other = if a == v { b } else { a };
            if deg[other] == 1 {
                stack.push(other);
            }
        }
    }

    // Build outgoing half-edge lists sorted CCW by angle at each vertex.
    // Half-edge id `h = 2 * ei + (if fwd { 0 } else { 1 })`:
    //   fwd (0): u -> v
    //   rev (1): v -> u
    let he_from = |h: usize| -> usize {
        let (u, v) = micro_edges[h / 2];
        if h % 2 == 0 { u } else { v }
    };
    let he_to = |h: usize| -> usize {
        let (u, v) = micro_edges[h / 2];
        if h % 2 == 0 { v } else { u }
    };
    let mut out_he: Vec<Vec<(usize, f64)>> = vec![Vec::new(); nv];
    for ei in 0..ne {
        if !active[ei] {
            continue;
        }
        let (u, v) = micro_edges[ei];
        let a_uv = (vertices[v][1] - vertices[u][1]).atan2(vertices[v][0] - vertices[u][0]);
        let a_vu = (vertices[u][1] - vertices[v][1]).atan2(vertices[u][0] - vertices[v][0]);
        out_he[u].push((2 * ei, a_uv));
        out_he[v].push((2 * ei + 1, a_vu));
    }
    for list in &mut out_he {
        list.sort_by(|a, b| a.1.total_cmp(&b.1));
    }

    // Precompute next half-edge around left face: at v = to(h), find twin(h), step CW by 1.
    let n_he = ne * 2;
    let mut next_he = vec![usize::MAX; n_he];
    for v in 0..nv {
        let list = &out_he[v];
        let d = list.len();
        if d == 0 {
            continue;
        }
        for i in 0..d {
            let twin_h = list[i].0; // outgoing v -> u
            let in_h = twin_h ^ 1; // incoming u -> v
            let cw_next = list[(i + d - 1) % d].0;
            next_he[in_h] = cw_next;
        }
    }

    let mut visited = vec![false; n_he];
    struct RawCycle {
        boundary: Vec<(usize, bool)>,
        pts: Vec<[f64; 2]>,
        area: f64,
    }
    let mut outers: Vec<RawCycle> = Vec::new();
    let mut holes: Vec<RawCycle> = Vec::new();

    for start in 0..n_he {
        if !active[start / 2] || visited[start] || next_he[start] == usize::MAX {
            continue;
        }
        let mut cyc = Vec::new();
        let mut h = start;
        let mut guard = 0usize;
        while !visited[h] && guard <= n_he {
            visited[h] = true;
            cyc.push((h / 2, h % 2 == 0));
            h = next_he[h];
            guard += 1;
            if h == start || h == usize::MAX {
                break;
            }
        }
        let _ = he_from(start);
        let _ = he_to(start);
        let cyc = strip_pinches(cyc);
        if cyc.len() < 3 {
            continue;
        }
        let pts = cycle_points(&cyc, vertices, micro_edges);
        let sa = signed_area2(&pts) * 0.5;
        if sa > MIN_AREA {
            outers.push(RawCycle { boundary: cyc, pts, area: sa });
        } else if sa < -MIN_AREA {
            holes.push(RawCycle { boundary: cyc, pts, area: -sa });
        }
    }

    // Attach each CW hole cycle to the smallest-area CCW outer cycle strictly containing it.
    let mut attached: Vec<Vec<usize>> = vec![Vec::new(); outers.len()];
    for (hi, hole) in holes.iter().enumerate() {
        let probe = loop_interior_probe(&hole.pts);
        let mut best: Option<(usize, f64)> = None;
        for (oi, outer) in outers.iter().enumerate() {
            if outer.area > hole.area + 1e-4 && contains(&outer.pts, probe) {
                if best.is_none_or(|(_, ba)| outer.area < ba) {
                    best = Some((oi, outer.area));
                }
            }
        }
        if let Some((oi, _)) = best {
            attached[oi].push(hi);
        }
    }

    let mut regions = Vec::with_capacity(outers.len());
    for (oi, outer) in outers.iter().enumerate() {
        let mut hole_loops = Vec::new();
        let mut boundary = outer.boundary.clone();
        let mut hole_area = 0.0;
        for &hi in &attached[oi] {
            hole_loops.push(holes[hi].pts.clone());
            boundary.extend_from_slice(&holes[hi].boundary);
            hole_area += holes[hi].area;
        }
        let net_area = (outer.area - hole_area).max(0.0);
        if net_area <= MIN_AREA {
            continue;
        }
        let mut sources: Vec<Key> = Vec::new();
        for &(ei, _) in &boundary {
            for k in &edge_splines[ei] {
                if !sources.contains(k) {
                    sources.push(k.clone());
                }
            }
        }
        let reg_inst = sources.first().map(|k| k.0.clone()).unwrap_or_else(|| instance.to_string());
        let anchor = interior_anchor(&outer.pts, &hole_loops);
        let id = hash_region(zk, anchor, net_area, &outer.pts);
        regions.push(FillRegion {
            id,
            cluster: cluster_idx,
            z,
            z_key: zk,
            instance: reg_inst,
            outer: outer.pts.clone(),
            holes: hole_loops,
            boundary,
            area: net_area,
            anchor,
            source_splines: sources,
        });
    }
    regions
}

/// Build the full 2D planar arrangement for all overlapping spline clusters.
pub fn compute_arrangement(splines: &[SketchSpline]) -> Arrangement {
    let mut by_z: HashMap<i64, Vec<usize>> = HashMap::new();
    for (i, s) in splines.iter().enumerate() {
        if s.points.len() >= 2 && s.plane.is_none() && s.project.is_none() && s.text.is_none() && !s.is_3d_spiral() {
            by_z.entry(z_key(s.z)).or_default().push(i);
        }
    }

    let mut arr = Arrangement::default();
    let mut z_keys: Vec<i64> = by_z.keys().copied().collect();
    z_keys.sort_unstable();

    for zk in z_keys {
        let indices = &by_z[&zk];
        let m = indices.len();
        let disc: Vec<Vec<[f64; 2]>> = indices.iter().map(|&i| discretize_spline(&splines[i])).collect();

        // Union-find overlap components on this Z plane.
        let mut parent: Vec<usize> = (0..m).collect();
        fn find_uf(p: &mut [usize], mut x: usize) -> usize {
            while p[x] != x {
                p[x] = p[p[x]];
                x = p[x];
            }
            x
        }
        for i in 0..m {
            for j in (i + 1)..m {
                if splines_overlap(&disc[i], splines[indices[i]].closed, &disc[j], splines[indices[j]].closed) {
                    let ri = find_uf(&mut parent, i);
                    let rj = find_uf(&mut parent, j);
                    if ri != rj {
                        parent[rj] = ri;
                    }
                }
            }
        }
        let mut comps: HashMap<usize, Vec<usize>> = HashMap::new();
        for i in 0..m {
            let r = find_uf(&mut parent, i);
            comps.entry(r).or_default().push(i);
        }
        let mut roots: Vec<usize> = comps.keys().copied().collect();
        roots.sort_unstable();
        for r in roots {
            let comp = &comps[&r];
            let overlaps = comp.len() >= 2
                || (comp.len() == 1 && spline_self_intersects(&disc[comp[0]], splines[indices[comp[0]]].closed));
            if !overlaps {
                continue;
            }
            let z = splines[indices[comp[0]]].z;
            let members: Vec<(&SketchSpline, Vec<[f64; 2]>)> = comp
                .iter()
                .map(|&local| (&splines[indices[local]], disc[local].clone()))
                .collect();
            for (s, _) in &members {
                arr.overlapping_splines.insert((s.instance.clone(), s.name.clone()));
            }
            let cidx = arr.clusters.len();
            let cluster = build_cluster(cidx, z, zk, &members);
            arr.clusters.push(cluster);
        }
    }
    arr
}

fn fingerprint(splines: &[SketchSpline]) -> u64 {
    let mut h = DefaultHasher::new();
    splines.len().hash(&mut h);
    for s in splines {
        s.instance.hash(&mut h);
        s.name.hash(&mut h);
        s.z.to_bits().hash(&mut h);
        s.smooth.hash(&mut h);
        s.closed.hash(&mut h);
        s.points.len().hash(&mut h);
        for p in &s.points {
            p[0].to_bits().hash(&mut h);
            p[1].to_bits().hash(&mut h);
        }
        s.handles.len().hash(&mut h);
        for hd in &s.handles {
            hd[0].to_bits().hash(&mut h);
            hd[1].to_bits().hash(&mut h);
        }
        if let Some(sh) = s.shape {
            (sh.kind as u8).hash(&mut h);
            sh.center[0].to_bits().hash(&mut h);
            sh.center[1].to_bits().hash(&mut h);
            sh.size[0].to_bits().hash(&mut h);
            sh.size[1].to_bits().hash(&mut h);
            sh.corner.to_bits().hash(&mut h);
            sh.sides.hash(&mut h);
            sh.turn.to_bits().hash(&mut h);
            sh.height.to_bits().hash(&mut h);
        }
        s.text.is_some().hash(&mut h);
        if let Some(t) = &s.text {
            t.text.hash(&mut h);
            t.size.to_bits().hash(&mut h);
            t.mono.hash(&mut h);
            t.center[0].to_bits().hash(&mut h);
            t.center[1].to_bits().hash(&mut h);
            t.turn.to_bits().hash(&mut h);
        }
        s.plane.is_some().hash(&mut h);
        if let Some(pl) = s.plane {
            for v in pl.origin.iter().chain(&pl.u).chain(&pl.v).chain(&pl.normal) {
                v.to_bits().hash(&mut h);
            }
        }
        s.project.is_some().hash(&mut h);
        if let Some(pr) = &s.project {
            pr.target.hash(&mut h);
            for v in &pr.dir {
                v.to_bits().hash(&mut h);
            }
        }
    }
    h.finish()
}

thread_local! {
    static CACHE: RefCell<Option<(u64, Arc<Arrangement>)>> = const { RefCell::new(None) };
}

/// Cached arrangement for `splines` — O(1) hit across frames and pointer moves while unchanged.
pub fn cached_arrangement(splines: &[SketchSpline]) -> Arc<Arrangement> {
    let fp = fingerprint(splines);
    CACHE.with(|cell| {
        if let Some((cached_fp, arr)) = cell.borrow().as_ref() {
            if *cached_fp == fp {
                return Arc::clone(arr);
            }
        }
        let arr = Arc::new(compute_arrangement(splines));
        *cell.borrow_mut() = Some((fp, Arc::clone(&arr)));
        arr
    })
}

impl Arrangement {
    pub fn region(&self, id: RegionId) -> Option<&FillRegion> {
        self.clusters.iter().flat_map(|c| c.regions.iter()).find(|r| r.id == id)
    }

    pub fn segment(&self, id: SegId) -> Option<&ChainSegment> {
        self.clusters.iter().flat_map(|c| c.segments.iter()).find(|s| s.id == id)
    }

    /// Exact boolean union of any subset of selected elementary `FillRegion`s.
    /// Opposite shared boundary half-edges cancel, leaving exact outer loops and holes.
    pub fn compose_regions(&self, selected: &[RegionId]) -> Vec<ComposedRegion> {
        let mut by_cluster: HashMap<usize, Vec<&FillRegion>> = HashMap::new();
        for &id in selected {
            if let Some(r) = self.region(id) {
                by_cluster.entry(r.cluster).or_default().push(r);
            }
        }
        let mut cidxs: Vec<usize> = by_cluster.keys().copied().collect();
        cidxs.sort_unstable();
        let mut result = Vec::new();
        for ci in cidxs {
            let cl = &self.clusters[ci];
            let regs = &by_cluster[&ci];
            let instance = regs.first().map(|r| r.instance.clone()).unwrap_or_else(|| cl.instance.clone());
            // Cancel opposite directed boundary half-edges.
            let mut active_he: HashSet<(usize, bool)> = HashSet::new();
            for r in regs {
                for &(ei, fwd) in &r.boundary {
                    if !active_he.remove(&(ei, !fwd)) {
                        active_he.insert((ei, fwd));
                    }
                }
            }
            if active_he.is_empty() {
                continue;
            }
            let composed = trace_directed_boundary(cl, &instance, &active_he);
            result.extend(composed);
        }
        result
    }

    /// Check whether a set of selected `ChainSegment`s closes into one or more bounded regions,
    /// and if so compose those regions (including any interior holes via even-odd parity).
    pub fn compose_segments(&self, selected: &[SegId]) -> SegmentCompose {
        if selected.is_empty() {
            return SegmentCompose::Empty;
        }
        let mut by_cluster: HashMap<usize, Vec<&ChainSegment>> = HashMap::new();
        for &id in selected {
            if let Some(s) = self.segment(id) {
                by_cluster.entry(s.cluster).or_default().push(s);
            }
        }
        if by_cluster.is_empty() {
            return SegmentCompose::Empty;
        }

        let mut open_ends: Vec<[f64; 2]> = Vec::new();
        let mut open_z = 0.0;
        let mut enclosed_ids: Vec<RegionId> = Vec::new();

        let mut cidxs: Vec<usize> = by_cluster.keys().copied().collect();
        cidxs.sort_unstable();
        for ci in cidxs {
            let cl = &self.clusters[ci];
            let segs = &by_cluster[&ci];
            let mut sel_edges: HashSet<usize> = HashSet::new();
            for s in segs {
                sel_edges.extend(s.micro_edges.iter().copied());
            }
            let mut deg: HashMap<usize, usize> = HashMap::new();
            for &ei in &sel_edges {
                let (u, v) = cl.micro_edges[ei];
                *deg.entry(u).or_default() += 1;
                *deg.entry(v).or_default() += 1;
            }
            for (&v, &d) in &deg {
                if d % 2 != 0 {
                    open_z = cl.z;
                    open_ends.push(cl.vertices[v]);
                }
            }
            if !open_ends.is_empty() {
                continue;
            }
            // All vertices have even degree: even-odd horizontal ray parity from each elementary
            // face's interior anchor against `sel_edges` determines exact enclosed faces.
            let edge_coords: Vec<([f64; 2], [f64; 2])> = sel_edges
                .iter()
                .map(|&ei| {
                    let (u, v) = cl.micro_edges[ei];
                    (cl.vertices[u], cl.vertices[v])
                })
                .collect();
            for r in &cl.regions {
                let p = r.anchor;
                let mut inside = false;
                for &(a, b) in &edge_coords {
                    if (a[1] > p[1]) != (b[1] > p[1]) {
                        let x = (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0];
                        if p[0] < x {
                            inside = !inside;
                        }
                    }
                }
                if inside {
                    enclosed_ids.push(r.id);
                }
            }
        }

        if !open_ends.is_empty() {
            return SegmentCompose::Open { z: open_z, open_ends };
        }
        let regions = self.compose_regions(&enclosed_ids);
        if regions.is_empty() {
            SegmentCompose::Empty
        } else {
            SegmentCompose::Closed(regions)
        }
    }
}

/// Trace a closed set of remaining directed boundary half-edges into non-self-intersecting
/// `ComposedRegion`s (CCW outer loops with attached CW holes).
fn trace_directed_boundary(
    cl: &PlaneCluster,
    instance: &str,
    active_he: &HashSet<(usize, bool)>,
) -> Vec<ComposedRegion> {
    let dir_from = |(ei, fwd): (usize, bool)| -> usize {
        let (u, v) = cl.micro_edges[ei];
        if fwd { u } else { v }
    };
    let dir_to = |(ei, fwd): (usize, bool)| -> usize {
        let (u, v) = cl.micro_edges[ei];
        if fwd { v } else { u }
    };

    // Group outgoing remaining half-edges by vertex, sorted CCW by angle.
    let mut out_by_v: HashMap<usize, Vec<((usize, bool), f64)>> = HashMap::new();
    for &he in active_he {
        let u = dir_from(he);
        let v = dir_to(he);
        let ang = (cl.vertices[v][1] - cl.vertices[u][1]).atan2(cl.vertices[v][0] - cl.vertices[u][0]);
        out_by_v.entry(u).or_default().push((he, ang));
    }
    for list in out_by_v.values_mut() {
        list.sort_by(|a, b| a.1.total_cmp(&b.1));
    }

    let mut remaining: HashSet<(usize, bool)> = active_he.clone();
    let mut sorted_starts: Vec<(usize, bool)> = remaining.iter().copied().collect();
    sorted_starts.sort_unstable();

    let mut ccw_loops: Vec<(Vec<[f64; 2]>, f64)> = Vec::new();
    let mut cw_loops: Vec<(Vec<[f64; 2]>, f64)> = Vec::new();

    for start in sorted_starts {
        if !remaining.contains(&start) {
            continue;
        }
        let mut pts = Vec::new();
        let mut cur = start;
        let max_steps = remaining.len() + 2;
        for _ in 0..max_steps {
            if !remaining.remove(&cur) {
                break;
            }
            let u = dir_from(cur);
            let v = dir_to(cur);
            pts.push(cl.vertices[u]);
            if v == dir_from(start) && !remaining.iter().any(|&e| dir_from(e) == v && false) {
                // Check if we closed back onto start (or prefer tightest left turn when pinch vertex!).
            }
            // Pick the unvisited outgoing half-edge at `v` that is CW-nearest to the reverse
            // incoming angle `v -> u` (tightest left turn keeping filled interior on the left!).
            let rev_ang = (cl.vertices[u][1] - cl.vertices[v][1]).atan2(cl.vertices[u][0] - cl.vertices[v][0]);
            let next = out_by_v.get(&v).and_then(|list| {
                list.iter()
                    .filter(|(he, _)| remaining.contains(he))
                    .min_by(|(_, a), (_, b)| {
                        let cw_dist = |ang: f64| {
                            let mut d = rev_ang - ang;
                            while d <= 1e-12 {
                                d += std::f64::consts::TAU;
                            }
                            d
                        };
                        cw_dist(*a).total_cmp(&cw_dist(*b))
                    })
                    .map(|(he, _)| *he)
            });
            match next {
                Some(n) => cur = n,
                None => break,
            }
        }
        let cleaned = clean_loop(pts);
        if cleaned.len() < 3 {
            continue;
        }
        let sa = signed_area2(&cleaned) * 0.5;
        if sa > MIN_AREA {
            ccw_loops.push((cleaned, sa));
        } else if sa < -MIN_AREA {
            cw_loops.push((cleaned, -sa));
        }
    }

    // Nest CW hole loops into smallest-area containing CCW outer loop.
    let mut holes_for: Vec<Vec<Vec<[f64; 2]>>> = vec![Vec::new(); ccw_loops.len()];
    for (hole, h_area) in cw_loops {
        let probe = loop_interior_probe(&hole);
        let mut best: Option<(usize, f64)> = None;
        for (oi, (outer, o_area)) in ccw_loops.iter().enumerate() {
            if *o_area > h_area + 1e-4 && contains(outer, probe) {
                if best.is_none_or(|(_, ba)| *o_area < ba) {
                    best = Some((oi, *o_area));
                }
            }
        }
        if let Some((oi, _)) = best {
            holes_for[oi].push(hole);
        }
    }

    ccw_loops
        .into_iter()
        .zip(holes_for)
        .filter_map(|((outer, o_area), holes)| {
            let h_area: f64 = holes.iter().map(|h| signed_area2(h).abs() * 0.5).sum();
            let area = (o_area - h_area).max(0.0);
            if area <= MIN_AREA {
                return None;
            }
            let anchor = interior_anchor(&outer, &holes);
            Some(ComposedRegion {
                z: cl.z,
                instance: instance.to_string(),
                outer,
                holes,
                area,
                anchor,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::SketchShape;

    fn circle(name: &str, cx: f64, cy: f64, r: f64, z: f64) -> SketchSpline {
        let sh = SketchShape { kind: ShapeKind::Circle, center: [cx, cy], size: [r, r], corner: 0.0, sides: 6, turn: 0.0, height: 0.0 };
        let (points, smooth) = sh.outline();
        SketchSpline { instance: "sketch1".into(), name: name.into(), points, z, smooth, closed: true, handles: Vec::new(), shape: Some(sh), text: None, plane: None, project: None }
    }

    fn rect(name: &str, cx: f64, cy: f64, w: f64, h: f64, z: f64) -> SketchSpline {
        let sh = SketchShape { kind: ShapeKind::Rect, center: [cx, cy], size: [w, h], corner: 0.0, sides: 4, turn: 0.0, height: 0.0 };
        let (points, smooth) = sh.outline();
        SketchSpline { instance: "sketch1".into(), name: name.into(), points, z, smooth, closed: true, handles: Vec::new(), shape: Some(sh), text: None, plane: None, project: None }
    }

    #[test]
    fn two_overlapping_circles_split_into_3_fills_and_4_arc_segments() {
        let s1 = circle("s1", 100.0, 100.0, 20.0, 0.0);
        let s2 = circle("s2", 120.0, 100.0, 20.0, 0.0);
        let arr = compute_arrangement(&[s1, s2]);
        assert_eq!(arr.clusters.len(), 1);
        let cl = &arr.clusters[0];
        assert_eq!(cl.regions.len(), 3, "left crescent, center lens, right crescent");
        assert_eq!(cl.segments.len(), 4, "4 arc segments between the 2 intersection vertices");

        // Additive union of all 3 fills equals union of two circles (single loop, no holes).
        let all_ids: Vec<RegionId> = cl.regions.iter().map(|r| r.id).collect();
        let union = arr.compose_regions(&all_ids);
        assert_eq!(union.len(), 1);
        assert!(union[0].holes.is_empty());
        let expected_area: f64 = cl.regions.iter().map(|r| r.area).sum();
        assert!((union[0].area - expected_area).abs() < 0.5);

        // Selecting just the 2 outer arcs closes cleanly into the same union shape!
        let mut by_len = cl.segments.clone();
        by_len.sort_by(|a, b| b.points.len().cmp(&a.points.len()));
        let outer_two = [by_len[0].id, by_len[1].id];
        match arr.compose_segments(&outer_two) {
            SegmentCompose::Closed(composed) => {
                assert_eq!(composed.len(), 1);
                assert!((composed[0].area - expected_area).abs() < 0.5);
            }
            other => panic!("expected Closed union from 2 outer arcs, got {other:?}"),
        }

        // Selecting a single arc is Open with 2 open endpoints.
        match arr.compose_segments(&[outer_two[0]]) {
            SegmentCompose::Open { open_ends, .. } => assert_eq!(open_ends.len(), 2),
            other => panic!("expected Open for single arc, got {other:?}"),
        }
    }

    #[test]
    fn circle_inside_rectangle_produces_holed_frame_and_inner_disc() {
        let r = rect("r1", 100.0, 100.0, 60.0, 40.0, 0.0);
        let c = circle("c1", 100.0, 100.0, 10.0, 0.0);
        let arr = compute_arrangement(&[r, c]);
        assert_eq!(arr.clusters.len(), 1);
        let cl = &arr.clusters[0];
        assert_eq!(cl.regions.len(), 2, "outer frame with hole + inner circle");
        assert_eq!(cl.segments.len(), 5, "4 straight rect sides + 1 closed inner circle");

        let frame = cl.regions.iter().find(|r| !r.holes.is_empty()).expect("holed frame");
        let disc = cl.regions.iter().find(|r| r.holes.is_empty()).expect("inner disc");
        assert_eq!(frame.holes.len(), 1);
        assert!(contains(&frame.outer, frame.anchor) && !contains(&frame.holes[0], frame.anchor), "frame anchor stays outside hole");
        assert!((frame.area + disc.area - 2400.0).abs() < 1.0);

        // Selecting BOTH frame + disc additively cancels the hole -> solid 60x40 rectangle!
        let merged = arr.compose_regions(&[frame.id, disc.id]);
        assert_eq!(merged.len(), 1);
        assert!(merged[0].holes.is_empty(), "hole vanishes when inner disc is also selected");
        assert!((merged[0].area - 2400.0).abs() < 1.0);

        // Selecting all 5 segments (4 rect sides + inner circle) encloses the holed frame!
        let all_segs: Vec<SegId> = cl.segments.iter().map(|s| s.id).collect();
        match arr.compose_segments(&all_segs) {
            SegmentCompose::Closed(composed) => {
                assert_eq!(composed.len(), 1);
                assert_eq!(composed[0].holes.len(), 1);
                assert!((composed[0].area - frame.area).abs() < 1.0);
            }
            other => panic!("expected Closed holed frame, got {other:?}"),
        }
    }

    #[test]
    fn two_crossing_rectangles_form_5_regions_and_support_additive_plus_and_ring() {
        let h_bar = rect("r1", 100.0, 100.0, 60.0, 20.0, 0.0);
        let v_bar = rect("r2", 100.0, 100.0, 20.0, 60.0, 0.0);
        let arr = compute_arrangement(&[h_bar, v_bar]);
        assert_eq!(arr.clusters.len(), 1);
        let cl = &arr.clusters[0];
        assert_eq!(cl.regions.len(), 5, "center + 4 arms");
        let total: f64 = cl.regions.iter().map(|r| r.area).sum();
        assert!((total - 2000.0).abs() < 1e-3, "60*20 + 20*60 - 20*20 = 2000");

        // Additive union of all 5 cells = single `+` polygon of area 2000.
        let ids: Vec<RegionId> = cl.regions.iter().map(|r| r.id).collect();
        let plus = arr.compose_regions(&ids);
        assert_eq!(plus.len(), 1);
        assert!(plus[0].holes.is_empty());
        assert!((plus[0].area - 2000.0).abs() < 1e-3);

        // Selecting only the center + top + right arm = L-shape of area 1200.
        let center = cl.regions.iter().find(|r| (r.anchor[0] - 100.0).abs() < 1.0 && (r.anchor[1] - 100.0).abs() < 1.0).unwrap();
        let right = cl.regions.iter().find(|r| r.anchor[0] > 115.0).unwrap();
        let top = cl.regions.iter().find(|r| r.anchor[1] > 115.0).unwrap();
        let l_shape = arr.compose_regions(&[center.id, right.id, top.id]);
        assert_eq!(l_shape.len(), 1);
        assert!((l_shape[0].area - 1200.0).abs() < 1e-3);
    }

    #[test]
    fn open_line_splits_rectangle_into_two_independent_fills() {
        let r = rect("r1", 100.0, 100.0, 40.0, 20.0, 0.0);
        let divider = SketchSpline {
            instance: "sketch1".into(),
            name: "line1".into(),
            points: vec![[100.0, 80.0], [100.0, 120.0]],
            z: 0.0,
            smooth: false,
            closed: false,
            handles: Vec::new(),
            shape: None,
            text: None,
            plane: None,
            project: None,
        };
        let arr = compute_arrangement(&[r, divider]);
        assert_eq!(arr.clusters.len(), 1);
        let cl = &arr.clusters[0];
        assert_eq!(cl.regions.len(), 2, "left half and right half");
        for reg in &cl.regions {
            assert!((reg.area - 400.0).abs() < 1e-3);
        }
    }

    #[test]
    fn non_overlapping_shapes_stay_isolated() {
        let s1 = circle("s1", 50.0, 50.0, 10.0, 0.0);
        let s2 = circle("s2", 150.0, 50.0, 10.0, 0.0);
        let arr = compute_arrangement(&[s1, s2]);
        assert!(arr.clusters.is_empty());
        assert!(arr.overlapping_splines.is_empty());
    }

    #[test]
    fn overlapping_circle_regions_keep_exact_analytical_circle_intersections() {
        let c1 = circle("c1", 100.0, 100.0, 30.0, 0.0);
        let c2 = circle("c2", 130.0, 100.0, 30.0, 0.0);
        let arr = compute_arrangement(&[c1, c2]);
        assert_eq!(arr.clusters.len(), 1);
        let cl = &arr.clusters[0];
        assert_eq!(cl.regions.len(), 3, "left crescent, middle lens, right crescent");
        // Every vertex of every region must lie on exact circle 1 or exact circle 2 to < 1e-6 mm!
        for reg in &cl.regions {
            for &p in &reg.outer {
                let d1 = ((p[0] - 100.0).hypot(p[1] - 100.0) - 30.0).abs();
                let d2 = ((p[0] - 130.0).hypot(p[1] - 100.0) - 30.0).abs();
                assert!(d1.min(d2) < 1e-6, "vertex {p:?} drifted from exact circles (d1={d1}, d2={d2})");
            }
        }
        // Check that both true intersection cusps (115, 100 ± 15*sqrt(3)) are exact vertices!
        let dy = 15.0 * 3.0_f64.sqrt();
        for want in [[115.0, 100.0 + dy], [115.0, 100.0 - dy]] {
            assert!(
                cl.vertices.iter().any(|&v| (v[0] - want[0]).hypot(v[1] - want[1]) < 1e-6),
                "missing exact intersection cusp {want:?}"
            );
        }
    }
}
