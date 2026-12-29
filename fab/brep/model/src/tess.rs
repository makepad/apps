//! A body as a watertight triangle mesh, to a chord tolerance.
//!
//! Every edge is sampled once in 3D and each face it bounds reuses those points, so
//! neighbouring faces share their vertices exactly. A face is triangulated in its surface
//! parameters: its trim loops are the constraints of a Delaunay triangulation, points
//! inside come from a quadtree that splits where the surface leaves its chord, then
//! triangles still off the surface get their centres added. All of it scales with
//! the tolerance, so a finer view asks again with a smaller one.
//! Each corner carries its face's exact surface normal.

use crate::guard::BrepError;
use crate::ops::Body;
use makepad_csg_boolean::cdt::{Point2 as CdtPoint, CDT};
use makepad_csg_brep::curve::curve::{Curve, CurveKind};
use makepad_csg_brep::kernel::Kernel;
use makepad_csg_brep::math::{Point2, Point3, Vec3};
use makepad_csg_brep::nurbs::b_spline_surface_n_lib::p2::OrientType;
use makepad_csg_brep::surface::procedural_blend::NetScope;
use makepad_csg_brep::surface::surface::{Surface, SurfaceKind};
use makepad_csg_brep::topology::edgeuse::p1 as eu;
use makepad_csg_brep::topology::edgeuse::p3 as eu3;
use makepad_csg_brep::topology::{edge, face, EdgeId, EdgeuseId, FaceId, FaceuseId, VertexId};
use makepad_csg_mesh::mesh::TriMesh;
use makepad_csg_math::{dvec3, orient2d};
use std::collections::HashMap;

/// What a tessellation aims for.
#[derive(Clone, Copy, Debug)]
pub struct TessOptions {
    /// Largest distance between the surface and its triangles (mm).
    pub chord: f64,
    /// Above this many triangles the chord doubles and it starts again, and the result says so.
    pub max_triangles: usize,
}

impl Default for TessOptions {
    fn default() -> TessOptions {
        TessOptions { chord: 0.02, max_triangles: 4_000_000 }
    }
}

/// A tessellated body.
#[derive(Clone, Debug)]
pub struct TessMesh {
    pub mesh: TriMesh,
    /// The face each triangle came from.
    pub tri_face: Vec<u32>,
    /// The chord it reached: larger than asked when the triangle budget ran out.
    pub chord: f64,
}

/// An edge shorter than this is a point (mm).
const COLLAPSED: f64 = 1e-7;

/// The side of a face that bounds material, and whether its outward normal is Su x Sv
/// (the material-side use runs against the surface when its orientation is `Same`).
/// A face has two uses; a boolean can leave the material on either.
fn material_use(b: &Body, f: FaceId) -> Result<(FaceuseId, bool), BrepError> {
    let up = face::p2::upward_faceuse(b, f)?.ok_or_else(|| BrepError::Kernel("a face without a use".into()))?;
    let mate = b.faceuse(up)?.mate.ok_or_else(|| BrepError::Kernel("a face use without a mate".into()))?;
    let is_void = |fu: FaceuseId| -> Result<bool, BrepError> {
        let shell = eu::faceuse_region(b, fu)?.ok_or_else(|| BrepError::Kernel("a face use outside any region".into()))?;
        Ok(b.region(shell)?.is_void() != 0)
    };
    let fu = if is_void(up)? && !is_void(mate)? { mate } else { up };
    Ok((fu, matches!(b.faceuse(fu)?.orientation, OrientType::Opposite)))
}

/// One loop of a face, as points in the surface's parameters with their mesh vertices.
struct LoopPoints {
    uv: Vec<[f64; 2]>,
    vertex: Vec<u32>,
}

/// Curve edges in loop order, once per use, and the UV points contributed by curve-less poles.
struct LoopEdges {
    face: FaceId,
    edges: Vec<EdgeId>,
    pole_points: usize,
}

/// A loop needs at least three segments to enclose area in its face's parameters.
const MIN_LOOP_SEGMENTS: usize = 3;

// Ported from solidcore at 88c4e8eb9e54, crates/solidcore-tess/src/mesher/mod.rs
// (split_thin_loops, lines 1313–1350) and edges.rs (split_segments, lines 202–240).
// Fab splits parameters only, has no node cap, and returns an error if a loop
// stays deficient so that a face cannot be left out.
fn split_thin_loops(loops: &[LoopEdges], params: &mut ByEdge<Vec<f64>>) -> Result<(), BrepError> {
    for l in loops {
        let count = |params: &ByEdge<Vec<f64>>| {
            l.pole_points + l.edges.iter().map(|e| params[*e].len() - 1).sum::<usize>()
        };
        if count(params) >= MIN_LOOP_SEGMENTS {
            continue;
        }
        let mut edges = l.edges.clone();
        edges.sort_unstable();
        edges.dedup();
        for _ in 0..MIN_LOOP_SEGMENTS {
            for e in &edges {
                let samples = params.get_mut(*e).expect("curve edge collected with its parameters");
                let segs = (0..(samples.len() - 1) as u32).collect::<Vec<_>>();
                split_segments(samples, &segs);
            }
            if count(params) >= MIN_LOOP_SEGMENTS {
                break;
            }
        }
        if count(params) < MIN_LOOP_SEGMENTS {
            let ids: Vec<_> = l.edges.iter().map(|e| e.index()).collect();
            let why = match edges.first() {
                Some(e) => format!("edge {}'s parameter span cannot be halved", e.index()),
                None => "the loop has only pole points".into(),
            };
            return Err(BrepError::Kernel(format!("face {}: its loop of edges {ids:?} encloses no area: {why}", l.face.index())));
        }
    }
    Ok(())
}

/// Insert the parameter midpoint of each selected segment if it lies strictly inside the span.
fn split_segments(params: &mut Vec<f64>, segs: &[u32]) {
    let mut segs = segs.to_vec();
    segs.sort_unstable();
    segs.dedup();
    let mut split = Vec::with_capacity(params.len() + segs.len());
    let mut next = segs.into_iter().peekable();
    for (i, &t) in params.iter().enumerate() {
        split.push(t);
        if next.next_if_eq(&(i as u32)).is_some() {
            if let Some(&u) = params.get(i + 1) {
                let m = t.midpoint(u);
                if m > t.min(u) && m < t.max(u) {
                    split.push(m);
                }
            }
        }
    }
    *params = split;
}

/// A value per edge, by the edge's arena index. The kernel issues ids densely, so the table is
/// never longer than the body's own edge arena.
struct ByEdge<T>(Vec<Option<T>>);

impl<T> ByEdge<T> {
    fn get(&self, e: EdgeId) -> Option<&T> {
        self.0.get(e.index() as usize)?.as_ref()
    }

    fn get_mut(&mut self, e: EdgeId) -> Option<&mut T> {
        self.0.get_mut(e.index() as usize)?.as_mut()
    }

    fn insert(&mut self, e: EdgeId, value: T) {
        let i = e.index() as usize;
        if i >= self.0.len() {
            self.0.resize_with(i + 1, || None);
        }
        self.0[i] = Some(value);
    }
}

impl<T> Default for ByEdge<T> {
    fn default() -> Self {
        ByEdge(Vec::new())
    }
}

impl<T> std::ops::Index<EdgeId> for ByEdge<T> {
    type Output = T;
    fn index(&self, e: EdgeId) -> &T {
        self.get(e).expect("an edge with a value")
    }
}

/// No mesh vertex yet, in [`Tess::vertex_of`].
const UNSET: u32 = u32::MAX;

struct Tess<'a> {
    k: &'a Kernel,
    chord: f64,
    out: TriMesh,
    /// Each vertex's mesh vertex, by its arena index; `UNSET` or past the end: none yet.
    vertex_of: Vec<u32>,
    /// Each curve edge's parameters, fixed for the whole body before triangulation.
    edge_params: ByEdge<Vec<f64>>,
    /// An edge's samples: parameters and their mesh vertices.
    edge_samples: ByEdge<(Vec<f64>, Vec<u32>)>,
}

fn p(a: Point3) -> makepad_csg_math::Vec3d {
    dvec3(a.x, a.y, a.z)
}

/// Parameters along `curve` within `chord`, by bisection, ends included.
fn sample_params(k: &Kernel, curve: &Curve, lo: f64, hi: f64, chord: f64) -> Result<Vec<f64>, BrepError> {
    if matches!(curve.kind(), CurveKind::Line(_)) {
        return Ok(vec![lo, hi]);
    }
    const MAX_DEPTH: u32 = 14;
    fn dev(a: Point3, b: Point3, q: Point3) -> f64 {
        let ab = dvec3(b.x - a.x, b.y - a.y, b.z - a.z);
        let aq = dvec3(q.x - a.x, q.y - a.y, q.z - a.z);
        let t = (aq.x * ab.x + aq.y * ab.y + aq.z * ab.z) / (ab.x * ab.x + ab.y * ab.y + ab.z * ab.z).max(1e-30);
        let t = t.clamp(0.0, 1.0);
        let d = dvec3(aq.x - ab.x * t, aq.y - ab.y * t, aq.z - ab.z * t);
        (d.x * d.x + d.y * d.y + d.z * d.z).sqrt()
    }
    #[allow(clippy::too_many_arguments)]
    fn split(k: &Kernel, c: &Curve, t0: f64, a: Point3, t1: f64, b: Point3, mid_hint: Option<Point3>, chord: f64, depth: u32, out: &mut Vec<f64>) -> Result<(), BrepError> {
        crate::guard::check_entry(k, "tessellate")?;
        let tm = 0.5 * (t0 + t1);
        let m = match mid_hint {
            Some(p) => p,
            None => c.evaluate_point(k, tm)?,
        };
        let q1 = c.evaluate_point(k, 0.5 * (t0 + tm))?;
        let q3 = c.evaluate_point(k, 0.5 * (tm + t1))?;
        let far = dev(a, b, m).max(dev(a, b, q1)).max(dev(a, b, q3));
        // A closed edge starts and ends at one point: it must split at the top.
        if depth < MAX_DEPTH && (far > chord || (depth == 0 && dist3(a, b) < COLLAPSED)) {
            split(k, c, t0, a, tm, m, Some(q1), chord, depth + 1, out)?;
            out.push(tm);
            split(k, c, tm, m, t1, b, Some(q3), chord, depth + 1, out)?;
        }
        Ok(())
    }
    let (a, b) = (curve.evaluate_point(k, lo)?, curve.evaluate_point(k, hi)?);
    let mut out = vec![lo];
    split(k, curve, lo, a, hi, b, None, chord, 0, &mut out)?;
    out.push(hi);
    Ok(out)
}

impl Tess<'_> {
    fn prepare(&mut self, b: &Body, faces: &[FaceId]) -> Result<(), BrepError> {
        let mut loops = Vec::new();
        for &f in faces {
            self.collect_loops(b, f, &mut loops).map_err(|e| face_error(f, e))?;
        }
        split_thin_loops(&loops, &mut self.edge_params)
    }

    fn collect_loops(&mut self, b: &Body, f: FaceId, loops: &mut Vec<LoopEdges>) -> Result<(), BrepError> {
        crate::guard::check_entry(self.k, "tessellate")?;
        let (fu, _) = material_use(b, f)?;
        for lu in eu::faceuse_loopuses(b, fu, false, None)? {
            let uses = eu::loopuse_edgeuses(b, lu)?;
            // A vertex loop has no edge uses and contributes no boundary in loop_points.
            if uses.is_empty() {
                continue;
            }
            let mut l = LoopEdges { face: f, edges: Vec::with_capacity(uses.len()), pole_points: 0 };
            for u in uses {
                let e = eu::edge(b, u)?.ok_or_else(|| BrepError::Kernel("an edge use without an edge".into()))?;
                let Some(curve) = edge::curve(b, e)? else {
                    l.pole_points += 2;
                    continue;
                };
                if self.edge_params.get(e).is_none() {
                    let interval = b.edge(e)?.interval;
                    self.edge_params.insert(e, sample_params(self.k, curve, interval.min(), interval.max(), self.chord)?);
                }
                l.edges.push(e);
            }
            loops.push(l);
        }
        Ok(())
    }

    fn vertex(&mut self, b: &Body, v: Option<VertexId>, at: Point3) -> Result<u32, BrepError> {
        let Some(id) = v else { return Ok(self.out.add_vertex(p(at))) };
        b.vertex(id)?;
        let i = id.index() as usize;
        if i >= self.vertex_of.len() {
            self.vertex_of.resize(i + 1, UNSET);
        }
        if self.vertex_of[i] == UNSET {
            self.vertex_of[i] = self.out.add_vertex(p(at));
        }
        Ok(self.vertex_of[i])
    }

    /// The samples of an edge in its own direction.
    fn edge(&mut self, b: &Body, e: EdgeId) -> Result<(Vec<f64>, Vec<u32>), BrepError> {
        if let Some(s) = self.edge_samples.get(e) {
            return Ok(s.clone());
        }
        let (v0, v1) = edge::start_end_vertices(b, e)?;
        let curve = edge::curve(b, e)?.ok_or_else(|| BrepError::Kernel("an edge without a curve".into()))?;
        let interval = b.edge(e)?.interval;
        let (lo, hi) = (interval.min(), interval.max());
        let mut params = self.edge_params[e].clone();
        let mut pts = Vec::with_capacity(params.len());
        for &t in &params {
            pts.push(curve.evaluate_point(self.k, t)?);
        }
        let start = pts.first().copied().unwrap_or(curve.evaluate_point(self.k, lo)?);
        let collapsed = pts.iter().all(|&q| dist3(q, start) < COLLAPSED);
        if collapsed {
            // A pole: one point in space, a line in the face's parameters.
            let id = self.vertex(b, v0.or(v1), start)?;
            params = vec![lo, 0.5 * (lo + hi), hi];
            let vertices = vec![id; 3];
            self.edge_samples.insert(e, (params.clone(), vertices.clone()));
            return Ok((params, vertices));
        }
        let mut vertices = Vec::with_capacity(pts.len());
        let last = pts.len() - 1;
        for (i, at) in pts.into_iter().enumerate() {
            let id = if i == 0 {
                self.vertex(b, v0, at)?
            } else if i == last {
                self.vertex(b, v1, at)?
            } else {
                self.out.add_vertex(p(at))
            };
            vertices.push(id);
        }
        self.edge_samples.insert(e, (params.clone(), vertices.clone()));
        Ok((params, vertices))
    }

    /// One loop's points in the face's parameters.
    fn loop_points(&mut self, b: &mut Body, uses: &[EdgeuseId]) -> Result<LoopPoints, BrepError> {
        let mut out = LoopPoints { uv: Vec::new(), vertex: Vec::new() };
        for use_id in uses {
            let use_id = *use_id;
            let e = eu::edge(b, use_id)?.ok_or_else(|| BrepError::Kernel("an edge use without an edge".into()))?;
            let same = !matches!(eu::orientation(b, use_id)?, OrientType::Opposite);
            eu3::get_or_create_uv_trim_curve(self.k, b, use_id, false, false, true)?;
            let trim = eu::uv_trim_curve(b, use_id)?.0.cloned().ok_or_else(|| BrepError::Kernel("an edge use without a trim curve".into()))?;
            if edge::curve(b, e)?.is_none() {
                // A collapsed edge (a pole): one vertex, many parameters along the trim.
                let v = eu::vertexuse(b, use_id)?;
                let vertex = match v {
                    Some(vu) => b.vertexuse(vu)?.vertex,
                    None => None,
                };
                let range = trim.natural_interval();
                let first = trim.evaluate_point(self.k, range.min())?;
                let at = {
                    let face_id = eu::face(b, use_id)?.ok_or_else(|| BrepError::Kernel("a loop edge use without a face".into()))?;
                    let surface = b.face(face_id)?.surface.as_ref().ok_or_else(|| BrepError::Kernel("a face without a surface".into()))?;
                    surface.evaluate_point(self.k, Point2::new(first.x, first.y))?
                };
                let id = self.vertex(b, vertex, at)?;
                let n = 2;
                for i in 0..n {
                    let s = if same { i as f64 / n as f64 } else { 1.0 - i as f64 / n as f64 };
                    let q = trim.evaluate_point(self.k, range.min() + (range.max() - range.min()) * s)?;
                    out.uv.push([q.x, q.y]);
                    out.vertex.push(id);
                }
                continue;
            }
            let (params, vertices) = self.edge(b, e)?;
            let range = trim.natural_interval();
            let n = params.len();
            // Every point but the last: the next use starts where this one ends.
            for i in 0..n - 1 {
                let j = if same { i } else { n - 1 - i };
                let t = range.clamp_value(params[j]);
                let q = trim.evaluate_point(self.k, t)?;
                out.uv.push([q.x, q.y]);
                out.vertex.push(vertices[j]);
            }
        }
        Ok(out)
    }

    fn face(&mut self, b: &mut Body, f: FaceId, tri_face: &mut Vec<u32>, index: u32) -> Result<(), BrepError> {
        crate::guard::check_entry(self.k, "tessellate")?;
        let (fu, same) = material_use(b, f)?;
        let mut loops = Vec::new();
        for lu in eu::faceuse_loopuses(b, fu, false, None)? {
            let uses = eu::loopuse_edgeuses(b, lu)?;
            let l = self.loop_points(b, &uses)?;
            if l.uv.len() >= 2 {
                loops.push(l);
            }
        }
        if loops.is_empty() {
            return Err(BrepError::Kernel(format!("face {} has no boundary", f.index())));
        }
        let surface = b.face(f)?.surface.as_ref().ok_or_else(|| BrepError::Kernel("a face without a surface".into()))?.clone_for_evaluation()?;
        let flip = !same;
        triangulate_face(self.k, &surface, &loops, self.chord, flip, &mut self.out, tri_face, index)
    }
}

fn eval(k: &Kernel, s: &Surface, uv: [f64; 2]) -> Result<Point3, BrepError> {
    Ok(s.evaluate_point(k, Point2::new(uv[0], uv[1]))?)
}

fn dist3(a: Point3, b: Point3) -> f64 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2) + (a.z - b.z).powi(2)).sqrt()
}

fn mid3(a: Point3, b: Point3) -> Point3 {
    Point3::new(0.5 * (a.x + b.x), 0.5 * (a.y + b.y), 0.5 * (a.z + b.z))
}

fn sub3(a: Point3, b: Point3) -> [f64; 3] {
    [a.x - b.x, a.y - b.y, a.z - b.z]
}

/// How far `a` and `b` are apart across the plane the directions `d0` and `d1` span (a cell's
/// diagonals): their whole distance when those span none.
fn across(a: Point3, b: Point3, d0: [f64; 3], d1: [f64; 3]) -> f64 {
    let n = [d0[1] * d1[2] - d0[2] * d1[1], d0[2] * d1[0] - d0[0] * d1[2], d0[0] * d1[1] - d0[1] * d1[0]];
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    let d = sub3(a, b);
    if len < 1e-12 * (1.0 + d[0].abs() + d[1].abs() + d[2].abs()) {
        return dist3(a, b);
    }
    ((d[0] * n[0] + d[1] * n[1] + d[2] * n[2]) / len).abs()
}

fn eval_cached(k: &Kernel, s: &Surface, uv: [f64; 2], positions: &mut HashMap<(u64, u64), Point3>) -> Result<Point3, BrepError> {
    let key = (uv[0].to_bits(), uv[1].to_bits());
    if let Some(&at) = positions.get(&key) {
        return Ok(at);
    }
    let at = eval(k, s, uv)?;
    positions.insert(key, at);
    Ok(at)
}

/// Points inside the face: a cell splits along the directions in which the surface leaves
/// its chord, so a cylinder grows strips, not a grid. Corner and edge evaluations are passed
/// down and saved into `positions` for triangulation reuse.
fn interior_points(
    k: &Kernel,
    s: &Surface,
    lo: [f64; 2],
    hi: [f64; 2],
    chord: f64,
    positions: &mut HashMap<(u64, u64), Point3>,
    out: &mut Vec<[f64; 2]>,
) -> Result<(), BrepError> {
    /// Cells deeper than this are left to the triangle refinement.
    const MAX_DEPTH: u32 = 18;
    // A surface of extrusion is linear along v (`P(u, v) = C(u) + v * E`), so splitting v never
    // reduces chord error.
    let v_flat = matches!(s.kind(), SurfaceKind::SurfOfExtrusion(_)) && {
        let mu = 0.5 * (lo[0] + hi[0]);
        let mv = 0.5 * (lo[1] + hi[1]);
        let a = eval_cached(k, s, [mu, lo[1]], positions)?;
        let b = eval_cached(k, s, [mu, hi[1]], positions)?;
        let m = eval_cached(k, s, [mu, mv], positions)?;
        dist3(m, mid3(a, b)) <= chord * 1e-3
    };
    #[allow(clippy::too_many_arguments)]
    fn cell(
        k: &Kernel,
        s: &Surface,
        lo: [f64; 2],
        hi: [f64; 2],
        c00: Point3,
        c10: Point3,
        c01: Point3,
        c11: Point3,
        v_flat: bool,
        chord: f64,
        depth: u32,
        positions: &mut HashMap<(u64, u64), Point3>,
        out: &mut Vec<[f64; 2]>,
    ) -> Result<(), BrepError> {
        crate::guard::check_entry(k, "tessellate")?;
        let (mu, mv) = (0.5 * (lo[0] + hi[0]), 0.5 * (lo[1] + hi[1]));
        let e0 = eval_cached(k, s, [mu, lo[1]], positions)?;
        let e1 = eval_cached(k, s, [mu, hi[1]], positions)?;
        let along_u = dist3(e0, mid3(c00, c10)).max(dist3(e1, mid3(c01, c11)));
        let (e2, e3, along_v, twist) = if v_flat {
            (mid3(c00, c01), mid3(c10, c11), 0.0, 0.0)
        } else {
            let e2 = eval_cached(k, s, [lo[0], mv], positions)?;
            let e3 = eval_cached(k, s, [hi[0], mv], positions)?;
            let av = dist3(e2, mid3(c00, c01)).max(dist3(e3, mid3(c10, c11)));
            // The mixed term: zero on a cylinder, whatever the cell's size. Only its part across
            // the cell counts: a flat trapezoid (a tapered side's cell) has its diagonals' middles
            // apart in its own plane, which no triangle misses the surface by.
            let tw = across(mid3(c00, c11), mid3(c10, c01), sub3(c11, c00), sub3(c01, c10));
            (e2, e3, av, tw)
        };
        // The first levels always split: a full turn can look flat at its corners.
        let start = depth < 4;
        let split_u = depth < MAX_DEPTH && (start || along_u > chord || twist > chord);
        let split_v = !v_flat && depth < MAX_DEPTH && (start || along_v > chord || twist > chord);
        match (split_u, split_v) {
            (true, true) => {
                let cm = eval_cached(k, s, [mu, mv], positions)?;
                out.push([mu, mv]);
                out.push([mu, lo[1]]);
                out.push([mu, hi[1]]);
                out.push([lo[0], mv]);
                out.push([hi[0], mv]);
                cell(k, s, lo, [mu, mv], c00, e0, e2, cm, v_flat, chord, depth + 2, positions, out)?;
                cell(k, s, [mu, lo[1]], [hi[0], mv], e0, c10, cm, e3, v_flat, chord, depth + 2, positions, out)?;
                cell(k, s, [lo[0], mv], [mu, hi[1]], e2, cm, c01, e1, v_flat, chord, depth + 2, positions, out)?;
                cell(k, s, [mu, mv], hi, cm, e3, e1, c11, v_flat, chord, depth + 2, positions, out)
            }
            (true, false) => {
                out.push([mu, lo[1]]);
                out.push([mu, hi[1]]);
                cell(k, s, lo, [mu, hi[1]], c00, e0, c01, e1, v_flat, chord, depth + 1, positions, out)?;
                cell(k, s, [mu, lo[1]], hi, e0, c10, e1, c11, v_flat, chord, depth + 1, positions, out)
            }
            (false, true) => {
                out.push([lo[0], mv]);
                out.push([hi[0], mv]);
                cell(k, s, lo, [hi[0], mv], c00, c10, e2, e3, v_flat, chord, depth + 1, positions, out)?;
                cell(k, s, [lo[0], mv], hi, e2, e3, c01, c11, v_flat, chord, depth + 1, positions, out)
            }
            (false, false) => Ok(()),
        }
    }
    let c00 = eval_cached(k, s, lo, positions)?;
    let c10 = eval_cached(k, s, [hi[0], lo[1]], positions)?;
    let c01 = eval_cached(k, s, [lo[0], hi[1]], positions)?;
    let c11 = eval_cached(k, s, hi, positions)?;
    cell(k, s, lo, hi, c00, c10, c01, c11, v_flat, chord, 0, positions, out)
}

/// Fast path for a straight `SurfOfExtrusion` side wall whose single loop lies strictly on the two
/// constant-`v` rails `v = lo[1]` and `v = hi[1]` (with monotonic `u` chains and matching ends).
/// Connects the bottom and top rails directly as a watertight quad strip without interior points
/// or Constrained Delaunay Triangulation.
#[allow(clippy::too_many_arguments)]
fn try_extrusion_strip(
    k: &Kernel,
    s: &Surface,
    loops: &[LoopPoints],
    lo: [f64; 2],
    hi: [f64; 2],
    chord: f64,
    flip: bool,
    out: &mut TriMesh,
    tri_face: &mut Vec<u32>,
    index: u32,
) -> Result<bool, BrepError> {
    if !matches!(s.kind(), SurfaceKind::SurfOfExtrusion(_)) || loops.len() != 1 {
        return Ok(false);
    }
    let l = &loops[0];
    let n = l.uv.len();
    let du = hi[0] - lo[0];
    let dv = hi[1] - lo[1];
    if n < 4 || du <= 1e-12 || dv <= 1e-12 {
        return Ok(false);
    }
    let v_tol = dv * 1e-5;
    let mut is_bot = Vec::with_capacity(n);
    for q in &l.uv {
        let b = (q[1] - lo[1]).abs() <= v_tol;
        let t = (q[1] - hi[1]).abs() <= v_tol;
        if b == t {
            return Ok(false);
        }
        is_bot.push(b);
    }
    // Exactly two rail transitions around the loop: one bottom->top and one top->bottom.
    let mut bot_start = None;
    let mut top_start = None;
    let mut transitions = 0usize;
    for i in 0..n {
        let next = (i + 1) % n;
        if is_bot[i] != is_bot[next] {
            transitions += 1;
            if is_bot[next] {
                bot_start = Some(next);
            } else {
                top_start = Some(next);
            }
        }
    }
    let (Some(bs), Some(ts)) = (bot_start, top_start) else { return Ok(false) };
    if transitions != 2 {
        return Ok(false);
    }
    let mut bot: Vec<(f64, u32)> = Vec::new();
    let mut i = bs;
    while is_bot[i] {
        bot.push((l.uv[i][0], l.vertex[i]));
        i = (i + 1) % n;
        if i == bs {
            return Ok(false);
        }
    }
    let mut top: Vec<(f64, u32)> = Vec::new();
    let mut j = ts;
    while !is_bot[j] {
        top.push((l.uv[j][0], l.vertex[j]));
        j = (j + 1) % n;
        if j == ts {
            return Ok(false);
        }
    }
    if bot.len() < 2 || top.len() < 2 || bot.len() + top.len() != n {
        return Ok(false);
    }
    if bot[0].0 > bot[bot.len() - 1].0 {
        bot.reverse();
    }
    if top[0].0 > top[top.len() - 1].0 {
        top.reverse();
    }
    let u_tol = du * 1e-5;
    if (bot[0].0 - top[0].0).abs() > u_tol
        || (bot[bot.len() - 1].0 - top[top.len() - 1].0).abs() > u_tol
        || !bot.windows(2).all(|w| w[1].0 > w[0].0 + 1e-12 && w[0].1 != w[1].1)
        || !top.windows(2).all(|w| w[1].0 > w[0].0 + 1e-12 && w[0].1 != w[1].1)
    {
        return Ok(false);
    }
    // Verify the surface is indeed linear along v before emitting a single-row strip.
    let mu = 0.5 * (lo[0] + hi[0]);
    let mv = 0.5 * (lo[1] + hi[1]);
    if dist3(eval(k, s, [mu, mv])?, mid3(eval(k, s, [mu, lo[1]])?, eval(k, s, [mu, hi[1]])?)) > chord * 1e-3 {
        return Ok(false);
    }
    // On a SurfOfExtrusion the normal depends only on u; cache per distinct u.
    let mut norm_cache: HashMap<u64, Option<makepad_csg_math::Vec3d>> = HashMap::with_capacity(bot.len().max(top.len()));
    let mut normal_at = |u: f64| -> Result<Option<makepad_csg_math::Vec3d>, BrepError> {
        let key = u.to_bits();
        if let Some(&cached) = norm_cache.get(&key) {
            return Ok(cached);
        }
        let (_, du_v, dv_v) = s.evaluate_1st_derivatives(k, Point2::new(u, mv), false, false)?;
        let n = du_v.cross(dv_v);
        let len = n.length();
        let scale = du_v.length() * dv_v.length();
        let res = if len.is_finite() && scale.is_finite() && len > 0.0 && len >= 1e-12 * scale {
            let n = if flip { -n } else { n };
            Some(dvec3(n.x / len, n.y / len, n.z / len))
        } else {
            None
        };
        norm_cache.insert(key, res);
        Ok(res)
    };
    let mut emit = |c0: (f64, u32), c1: (f64, u32), c2: (f64, u32)| -> Result<(), BrepError> {
        let mut mapped = [c0.1, c1.1, c2.1];
        if mapped[0] == mapped[1] || mapped[1] == mapped[2] || mapped[2] == mapped[0] {
            return Ok(());
        }
        let corner_u = if flip {
            mapped.swap(1, 2);
            [c0.0, c2.0, c1.0]
        } else {
            [c0.0, c1.0, c2.0]
        };
        let [a, b, c] = mapped.map(|id| out.vertices[id as usize]);
        let geometric = (b - a).cross(c - a);
        let len = geometric.length();
        let geometric = (len.is_finite() && len > 0.0).then(|| geometric / len);
        let ns = [normal_at(corner_u[0])?, normal_at(corner_u[1])?, normal_at(corner_u[2])?];
        out.triangles.push(mapped);
        out.corner_normals.extend(ns.map(|n| match (n, geometric) {
            (Some(n), Some(g)) if n.dot(g) < 0.0 => g,
            (Some(n), _) => n,
            (None, Some(g)) => g,
            (None, None) => dvec3(0.0, 0.0, 1.0),
        }));
        tri_face.push(index);
        Ok(())
    };
    let (mut bi, mut ti) = (0usize, 0usize);
    let (nb, nt) = (bot.len(), top.len());
    while bi + 1 < nb || ti + 1 < nt {
        if ti + 1 == nt || (bi + 1 < nb && bot[bi + 1].0 <= top[ti + 1].0) {
            emit(bot[bi], bot[bi + 1], top[ti])?;
            bi += 1;
        } else {
            emit(bot[bi], top[ti + 1], top[ti])?;
            ti += 1;
        }
    }
    Ok(true)
}

/// Fast path for a smooth parametric ribbon (`ProceduralBlend`, `Torus`, `Cone`,
/// `SurfOfRevolution`, or `BSpline`) whose single loop lies strictly on the four sides of its UV
/// rectangle `[lo[0], hi[0]] x [lo[1], hi[1]]`. Emits a watertight structured quad grid framed by
/// four boundary-conforming zipper strips without quadtree subdivision, CDT, or iterative
/// refinement rounds.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn try_blend_strip(
    k: &Kernel,
    s: &Surface,
    loops: &[LoopPoints],
    lo: [f64; 2],
    hi: [f64; 2],
    chord: f64,
    flip: bool,
    out: &mut TriMesh,
    tri_face: &mut Vec<u32>,
    index: u32,
) -> Result<bool, BrepError> {
    if !matches!(
        s.kind(),
        SurfaceKind::ProceduralBlend(_)
            | SurfaceKind::Torus(_)
            | SurfaceKind::Cone(_)
            | SurfaceKind::SurfOfRevolution(_)
            | SurfaceKind::BSpline(_)
    ) || loops.len() != 1
    {
        return Ok(false);
    }
    let l = &loops[0];
    let n = l.uv.len();
    let du = hi[0] - lo[0];
    let dv = hi[1] - lo[1];
    if n < 4 || du <= 1e-12 || dv <= 1e-12 {
        return Ok(false);
    }
    let u_tol = du * 1e-5;
    let v_tol = dv * 1e-5;
    // Locate the four corner indices of the UV rectangle on the single loop.
    let mut c_bl = None;
    let mut c_br = None;
    let mut c_tl = None;
    let mut c_tr = None;
    for (idx, q) in l.uv.iter().enumerate() {
        let on_l = (q[0] - lo[0]).abs() <= u_tol;
        let on_r = (q[0] - hi[0]).abs() <= u_tol;
        let on_b = (q[1] - lo[1]).abs() <= v_tol;
        let on_t = (q[1] - hi[1]).abs() <= v_tol;
        if !(on_l || on_r || on_b || on_t) {
            return Ok(false);
        }
        match (on_l, on_r, on_b, on_t) {
            (true, false, true, false) => {
                if c_bl.replace(idx).is_some() {
                    return Ok(false);
                }
            }
            (false, true, true, false) => {
                if c_br.replace(idx).is_some() {
                    return Ok(false);
                }
            }
            (true, false, false, true) => {
                if c_tl.replace(idx).is_some() {
                    return Ok(false);
                }
            }
            (false, true, false, true) => {
                if c_tr.replace(idx).is_some() {
                    return Ok(false);
                }
            }
            (true, true, _, _) | (_, _, true, true) => return Ok(false),
            _ => {}
        }
    }
    let (Some(bl), Some(br), Some(tl), Some(tr)) = (c_bl, c_br, c_tl, c_tr) else {
        return Ok(false);
    };
    // Walk the loop from `bl`: depending on loop orientation it visits either
    // `bl -> br -> tr -> tl -> bl` (CCW) or `bl -> tl -> tr -> br -> bl` (CW).
    let collect_chain = |start: usize, end: usize, step: usize| -> Vec<([f64; 2], u32)> {
        let mut chain = Vec::new();
        let mut cur = start;
        loop {
            chain.push((l.uv[cur], l.vertex[cur]));
            if cur == end || chain.len() > n {
                break;
            }
            cur = (cur + step) % n;
        }
        chain
    };
    // Determine which corner follows `bl` moving forward (`+1` mod n).
    let mut cur = (bl + 1) % n;
    let first_hit = loop {
        if cur == br || cur == tl || cur == tr || cur == bl {
            break cur;
        }
        cur = (cur + 1) % n;
    };
    let (mut bot, mut right, mut top, mut left) = if first_hit == br {
        let b = collect_chain(bl, br, 1);
        let r = collect_chain(br, tr, 1);
        let mut t = collect_chain(tr, tl, 1);
        let mut lf = collect_chain(tl, bl, 1);
        t.reverse();
        lf.reverse();
        (b, r, t, lf)
    } else if first_hit == tl {
        let lf = collect_chain(bl, tl, 1);
        let t = collect_chain(tl, tr, 1);
        let mut r = collect_chain(tr, br, 1);
        let mut b = collect_chain(br, bl, 1);
        r.reverse();
        b.reverse();
        (b, r, t, lf)
    } else {
        return Ok(false);
    };
    if bot.len() < 2
        || top.len() < 2
        || left.len() < 2
        || right.len() < 2
        || (bot.len() - 1) + (right.len() - 1) + (top.len() - 1) + (left.len() - 1) != n
    {
        return Ok(false);
    }
    // Validate each chain stays on its side and runs strictly monotonically with distinct vertices.
    let valid_u = |chain: &[([f64; 2], u32)], v_ref: f64| {
        chain.iter().all(|(q, _)| (q[1] - v_ref).abs() <= v_tol)
            && chain.windows(2).all(|w| w[1].0[0] > w[0].0[0] + 1e-12 && w[0].1 != w[1].1)
    };
    let valid_v = |chain: &[([f64; 2], u32)], u_ref: f64| {
        chain.iter().all(|(q, _)| (q[0] - u_ref).abs() <= u_tol)
            && chain.windows(2).all(|w| w[1].0[1] > w[0].0[1] + 1e-12 && w[0].1 != w[1].1)
    };
    if !valid_u(&bot, lo[1]) || !valid_u(&top, hi[1]) || !valid_v(&left, lo[0]) || !valid_v(&right, hi[0]) {
        return Ok(false);
    }
    // Snap side coordinates cleanly to lo/hi for exact UV evaluations.
    for (q, _) in &mut bot { q[1] = lo[1]; }
    for (q, _) in &mut top { q[1] = hi[1]; }
    for (q, _) in &mut left { q[0] = lo[0]; }
    for (q, _) in &mut right { q[0] = hi[0]; }

    // Merge boundary samples along u and v, then refine any interval whose interior exceeds chord.
    let merge_sorted = |a: &[f64], b: &[f64], eps: f64| -> Vec<f64> {
        let mut all = Vec::with_capacity(a.len() + b.len());
        all.extend_from_slice(a);
        all.extend_from_slice(b);
        all.sort_by(f64::total_cmp);
        let mut out_v: Vec<f64> = Vec::with_capacity(all.len());
        for x in all {
            if out_v.last().is_none_or(|&prev| x - prev > eps) {
                out_v.push(x);
            }
        }
        if let Some(first) = out_v.first_mut() { *first = a[0].min(b[0]); }
        if let Some(last) = out_v.last_mut() { *last = a[a.len() - 1].max(b[b.len() - 1]); }
        out_v
    };
    let bot_u: Vec<f64> = bot.iter().map(|(q, _)| q[0]).collect();
    let top_u: Vec<f64> = top.iter().map(|(q, _)| q[0]).collect();
    let left_v: Vec<f64> = left.iter().map(|(q, _)| q[1]).collect();
    let right_v: Vec<f64> = right.iter().map(|(q, _)| q[1]).collect();
    let mut us = merge_sorted(&bot_u, &top_u, du * 1e-5);
    let mut vs = merge_sorted(&left_v, &right_v, dv * 1e-5);

    let refine_axis = |params: &mut Vec<f64>, probes: &[f64], along_u: bool| -> Result<(), BrepError> {
        for _ in 0..8 {
            let mut next = Vec::with_capacity(params.len() * 2);
            let mut split_any = false;
            for w in params.windows(2) {
                next.push(w[0]);
                let mid = 0.5 * (w[0] + w[1]);
                let mut worst = 0.0f64;
                for &p_other in probes {
                    let (qa, qm, qb) = if along_u {
                        ([w[0], p_other], [mid, p_other], [w[1], p_other])
                    } else {
                        ([p_other, w[0]], [p_other, mid], [p_other, w[1]])
                    };
                    let pa = eval(k, s, qa)?;
                    let pm = eval(k, s, qm)?;
                    let pb = eval(k, s, qb)?;
                    worst = worst.max(dist3(pm, mid3(pa, pb)));
                    if worst > chord {
                        break;
                    }
                }
                if worst > chord {
                    next.push(mid);
                    split_any = true;
                }
            }
            if let Some(&last) = params.last() {
                next.push(last);
            }
            *params = next;
            if !split_any || params.len() > 2048 {
                break;
            }
        }
        Ok(())
    };
    let u_probes = [lo[0], lo[0] + 0.25 * du, lo[0] + 0.5 * du, lo[0] + 0.75 * du, hi[0]];
    let v_probes = [lo[1], lo[1] + 0.25 * dv, lo[1] + 0.5 * dv, lo[1] + 0.75 * dv, hi[1]];
    refine_axis(&mut vs, &u_probes, false)?;
    refine_axis(&mut us, &v_probes, true)?;
    if us.len() * vs.len() > 65_536 {
        return Ok(false);
    }

    let eval_normal = |uv: [f64; 2]| -> Result<Option<makepad_csg_math::Vec3d>, BrepError> {
        let (_, du_v, dv_v) = s.evaluate_1st_derivatives(k, Point2::new(uv[0], uv[1]), false, false)?;
        let n = du_v.cross(dv_v);
        let len = n.length();
        let scale = du_v.length() * dv_v.length();
        if len.is_finite() && scale.is_finite() && len > 0.0 && len >= 1e-12 * scale {
            let n = if flip { -n } else { n };
            Ok(Some(dvec3(n.x / len, n.y / len, n.z / len)))
        } else {
            Ok(None)
        }
    };
    type Node = (f64, u32, Option<makepad_csg_math::Vec3d>);
    let to_nodes_u = |chain: &[([f64; 2], u32)]| -> Result<Vec<Node>, BrepError> {
        chain.iter().map(|&(q, id)| Ok((q[0], id, eval_normal(q)?))).collect()
    };
    let to_nodes_v = |chain: &[([f64; 2], u32)]| -> Result<Vec<Node>, BrepError> {
        chain.iter().map(|&(q, id)| Ok((q[1], id, eval_normal(q)?))).collect()
    };
    let emit_tri = |out: &mut TriMesh, tri_face: &mut Vec<u32>, c0: Node, c1: Node, c2: Node| {
        let mut mapped = [c0.1, c1.1, c2.1];
        if mapped[0] == mapped[1] || mapped[1] == mapped[2] || mapped[2] == mapped[0] {
            return;
        }
        let ns = if flip {
            mapped.swap(1, 2);
            [c0.2, c2.2, c1.2]
        } else {
            [c0.2, c1.2, c2.2]
        };
        let [a, b, c] = mapped.map(|id| out.vertices[id as usize]);
        let geometric = (b - a).cross(c - a);
        let len = geometric.length();
        let geometric = (len.is_finite() && len > 0.0).then(|| geometric / len);
        out.triangles.push(mapped);
        out.corner_normals.extend(ns.map(|n| match (n, geometric) {
            (Some(n), Some(g)) if n.dot(g) < 0.0 => g,
            (Some(n), _) => n,
            (None, Some(g)) => g,
            (None, None) => dvec3(0.0, 0.0, 1.0),
        }));
        tri_face.push(index);
    };
    let zip_u = |out: &mut TriMesh, tri_face: &mut Vec<u32>, lower: &[Node], upper: &[Node]| {
        let (mut bi, mut ti) = (0usize, 0usize);
        let (nb, nt) = (lower.len(), upper.len());
        while bi + 1 < nb || ti + 1 < nt {
            if ti + 1 == nt || (bi + 1 < nb && lower[bi + 1].0 <= upper[ti + 1].0) {
                emit_tri(out, tri_face, lower[bi], lower[bi + 1], upper[ti]);
                bi += 1;
            } else {
                emit_tri(out, tri_face, lower[bi], upper[ti + 1], upper[ti]);
                ti += 1;
            }
        }
    };
    let zip_v = |out: &mut TriMesh, tri_face: &mut Vec<u32>, left_s: &[Node], right_s: &[Node]| {
        let (mut li, mut ri) = (0usize, 0usize);
        let (nl, nr) = (left_s.len(), right_s.len());
        while li + 1 < nl || ri + 1 < nr {
            if ri + 1 == nr || (li + 1 < nl && left_s[li + 1].0 <= right_s[ri + 1].0) {
                emit_tri(out, tri_face, left_s[li], right_s[ri], left_s[li + 1]);
                li += 1;
            } else {
                emit_tri(out, tri_face, left_s[li], right_s[ri], right_s[ri + 1]);
                ri += 1;
            }
        }
    };

    let mut u_mid: Vec<f64> = us[1..us.len() - 1].to_vec();
    let mut v_mid: Vec<f64> = vs[1..vs.len() - 1].to_vec();
    // Single-row fast cases (e.g., linear chamfer ribbon with straight end edges).
    if v_mid.is_empty() && left.len() == 2 && right.len() == 2 {
        let b_nodes = to_nodes_u(&bot)?;
        let t_nodes = to_nodes_u(&top)?;
        zip_u(out, tri_face, &b_nodes, &t_nodes);
        return Ok(true);
    }
    if u_mid.is_empty() && bot.len() == 2 && top.len() == 2 {
        let l_nodes = to_nodes_v(&left)?;
        let r_nodes = to_nodes_v(&right)?;
        zip_v(out, tri_face, &l_nodes, &r_nodes);
        return Ok(true);
    }
    if u_mid.is_empty() {
        u_mid.push(lo[0] + 0.5 * du);
    }
    if v_mid.is_empty() {
        v_mid.push(lo[1] + 0.5 * dv);
    }

    let nc = u_mid.len();
    let nr = v_mid.len();
    // Allocate strictly interior vertices (row-major: row r in 0..nr, col c in 0..nc).
    let mut grid: Vec<(u32, Option<makepad_csg_math::Vec3d>)> = Vec::with_capacity(nr * nc);
    for &v in &v_mid {
        for &u in &u_mid {
            let (pt, du_v, dv_v) = s.evaluate_1st_derivatives(k, Point2::new(u, v), false, false)?;
            let id = out.add_vertex(p(pt));
            let n = du_v.cross(dv_v);
            let len = n.length();
            let scale = du_v.length() * dv_v.length();
            let norm = if len.is_finite() && scale.is_finite() && len > 0.0 && len >= 1e-12 * scale {
                let n = if flip { -n } else { n };
                Some(dvec3(n.x / len, n.y / len, n.z / len))
            } else {
                None
            };
            grid.push((id, norm));
        }
    }
    // 1. Interior quads.
    for r in 0..nr.saturating_sub(1) {
        for c in 0..nc.saturating_sub(1) {
            let g00 = grid[r * nc + c];
            let g10 = grid[r * nc + c + 1];
            let g01 = grid[(r + 1) * nc + c];
            let g11 = grid[(r + 1) * nc + c + 1];
            let n00 = (u_mid[c], g00.0, g00.1);
            let n10 = (u_mid[c + 1], g10.0, g10.1);
            let n01 = (u_mid[c], g01.0, g01.1);
            let n11 = (u_mid[c + 1], g11.0, g11.1);
            emit_tri(out, tri_face, n00, n10, n11);
            emit_tri(out, tri_face, n00, n11, n01);
        }
    }
    // 2. Four outer frame trapezoids sharing exact corner diagonals and outer boundary vertices.
    let inner_bot: Vec<Node> = (0..nc).map(|c| (u_mid[c], grid[c].0, grid[c].1)).collect();
    let inner_top: Vec<Node> = (0..nc).map(|c| (u_mid[c], grid[(nr - 1) * nc + c].0, grid[(nr - 1) * nc + c].1)).collect();
    let inner_left: Vec<Node> = (0..nr).map(|r| (v_mid[r], grid[r * nc].0, grid[r * nc].1)).collect();
    let inner_right: Vec<Node> = (0..nr).map(|r| (v_mid[r], grid[r * nc + nc - 1].0, grid[r * nc + nc - 1].1)).collect();
    let b_nodes = to_nodes_u(&bot)?;
    let t_nodes = to_nodes_u(&top)?;
    let l_nodes = to_nodes_v(&left)?;
    let r_nodes = to_nodes_v(&right)?;
    zip_u(out, tri_face, &b_nodes, &inner_bot);
    zip_u(out, tri_face, &inner_top, &t_nodes);
    zip_v(out, tri_face, &l_nodes, &inner_left);
    zip_v(out, tri_face, &inner_right, &r_nodes);
    Ok(true)
}

fn is_flat(s: &Surface) -> bool {
    matches!(s.kind(), SurfaceKind::Plane(_))
}

/// The trim loops as segments in triangulation space, binned so that "is this inside" and
/// "is this next to the boundary" stay cheap for faces with thousands of boundary points.
struct Boundary {
    segs: Vec<([f64; 2], [f64; 2])>,
    origin: [f64; 2],
    cell: [f64; 2],
    n: usize,
    /// For each row: the segments crossing it.
    rows: Vec<Vec<u32>>,
    /// For each grid cell: the segments near it.
    grid: Vec<Vec<u32>>,
    /// How close to a segment a point may come: half its length, up to `reach`. Closer, the
    /// point would take the segment out of the Delaunay triangulation, and enforcing it costs.
    reach: f64,
    floor: f64,
}

impl Boundary {
    fn new(segs: Vec<([f64; 2], [f64; 2])>, size: [f64; 2], floor: f64, reach: f64) -> Boundary {
        let n = ((segs.len() as f64).sqrt() as usize).clamp(4, 512);
        let cell = [size[0].max(1e-12) / n as f64, size[1].max(1e-12) / n as f64];
        let origin = [0.0, 0.0];
        let mut b = Boundary { segs: Vec::new(), origin, cell, n, rows: vec![Vec::new(); n], grid: vec![Vec::new(); n * n], reach, floor };
        for (i, (s, e)) in segs.iter().enumerate() {
            let (r0, r1) = (b.row(s[1].min(e[1])), b.row(s[1].max(e[1])));
            for r in r0..=r1 {
                b.rows[r].push(i as u32);
            }
            let near = b.near_of(*s, *e);
            let (c0, c1) = (b.col(s[0].min(e[0]) - near), b.col(s[0].max(e[0]) + near));
            let (g0, g1) = (b.row(s[1].min(e[1]) - near), b.row(s[1].max(e[1]) + near));
            for r in g0..=g1 {
                for c in c0..=c1 {
                    b.grid[r * n + c].push(i as u32);
                }
            }
        }
        b.segs = segs;
        b
    }
    fn near_of(&self, a: [f64; 2], b: [f64; 2]) -> f64 {
        (0.5 * (a[0] - b[0]).hypot(a[1] - b[1])).min(self.reach).max(self.floor)
    }
    fn row(&self, y: f64) -> usize {
        (((y - self.origin[1]) / self.cell[1]).floor().max(0.0) as usize).min(self.n - 1)
    }
    fn col(&self, x: f64) -> usize {
        (((x - self.origin[0]) / self.cell[0]).floor().max(0.0) as usize).min(self.n - 1)
    }
    /// Even-odd over the loops.
    fn inside(&self, q: [f64; 2]) -> bool {
        let mut odd = false;
        for i in &self.rows[self.row(q[1])] {
            let (a, c) = self.segs[*i as usize];
            if (a[1] > q[1]) != (c[1] > q[1]) && q[0] < a[0] + (q[1] - a[1]) / (c[1] - a[1]) * (c[0] - a[0]) {
                odd = !odd;
            }
        }
        odd
    }
    fn is_near(&self, q: [f64; 2]) -> bool {
        self.grid[self.row(q[1]) * self.n + self.col(q[0])].iter().any(|i| {
            let (b, c) = self.segs[*i as usize];
            let (dx, dy) = (c[0] - b[0], c[1] - b[1]);
            let t = (((q[0] - b[0]) * dx + (q[1] - b[1]) * dy) / (dx * dx + dy * dy).max(1e-30)).clamp(0.0, 1.0);
            (q[0] - b[0] - dx * t).hypot(q[1] - b[1] - dy * t) < self.near_of(b, c)
        })
    }
}

/// Rounds a face refines before it settles for what it has.
const REFINE_ROUNDS: usize = 8;

#[allow(clippy::too_many_arguments)]
fn triangulate_face(
    k: &Kernel,
    s: &Surface,
    loops: &[LoopPoints],
    chord: f64,
    flip: bool,
    out: &mut TriMesh,
    tri_face: &mut Vec<u32>,
    index: u32,
) -> Result<(), BrepError> {
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for q in loops.iter().flat_map(|l| l.uv.iter()) {
        for i in 0..2 {
            lo[i] = lo[i].min(q[i]);
            hi[i] = hi[i].max(q[i]);
        }
    }
    if try_extrusion_strip(k, s, loops, lo, hi, chord, flip, out, tri_face, index)?
        || try_blend_strip(k, s, loops, lo, hi, chord, flip, out, tri_face, index)?
    {
        return Ok(());
    }
    let span = [(hi[0] - lo[0]).max(1e-12), (hi[1] - lo[1]).max(1e-12)];
    // Delaunay in about the surface's own metric: parameters may be radians against millimetres.
    let mid = [0.5 * (lo[0] + hi[0]), 0.5 * (lo[1] + hi[1])];
    let scale = {
        let c = eval(k, s, mid)?;
        let (du, dv) = (eval(k, s, [mid[0] + span[0] * 0.25, mid[1]])?, eval(k, s, [mid[0], mid[1] + span[1] * 0.25])?);
        [(dist3(c, du) / (span[0] * 0.25)).max(1e-6), (dist3(c, dv) / (span[1] * 0.25)).max(1e-6)]
    };
    let to_cdt = |q: [f64; 2]| [(q[0] - lo[0]) * scale[0], (q[1] - lo[1]) * scale[1]];
    let size = [span[0] * scale[0], span[1] * scale[1]];
    let mut segs = Vec::new();
    for l in loops {
        let n = l.uv.len();
        segs.extend((0..n).map(|i| (to_cdt(l.uv[i]), to_cdt(l.uv[(i + 1) % n]))));
    }
    let boundary = Boundary::new(segs, size, 1e-6 * (size[0] + size[1]), chord * 3.0);
    // Parameters are cached across interior subdivision and refinement rounds.
    let mut positions: HashMap<(u64, u64), Point3> = HashMap::new();
    let mut extra: Vec<[f64; 2]> = Vec::new();
    if !is_flat(s) {
        interior_points(k, s, lo, hi, chord, &mut positions, &mut extra)?;
    }
    extra.retain(|q| {
        let a = to_cdt(*q);
        boundary.inside(a) && !boundary.is_near(a)
    });
    let mut seen: std::collections::HashSet<(u64, u64)> = std::collections::HashSet::with_capacity(extra.len());
    extra.retain(|q| seen.insert((q[0].to_bits(), q[1].to_bits())));
    let mut passed: std::collections::HashSet<[u32; 3]> = std::collections::HashSet::new();
    let mut round = 0;
    loop {
        crate::guard::check_entry(k, "tessellate")?;
        let mut cdt = CDT::new(CdtPoint { x: 0.0, y: 0.0 }, CdtPoint { x: size[0], y: size[1] });
        let mut uv: Vec<[f64; 2]> = Vec::new();
        let mut vertex: Vec<Option<u32>> = Vec::new();
        // One triangulation point per distinct parameter: two uses can meet at one.
        let mut point_of: HashMap<(u64, u64), (u32, u32)> = HashMap::new();
        let mut boundary_edges: Vec<(u32, u32)> = Vec::new();
        for l in loops {
            let mut ids = Vec::with_capacity(l.uv.len());
            for (q, v) in l.uv.iter().zip(&l.vertex) {
                let key = (q[0].to_bits(), q[1].to_bits());
                // (the triangulation's own id, the index its triangles use)
                let id = *point_of.entry(key).or_insert_with(|| {
                    let a = to_cdt(*q);
                    let id = cdt.insert_point(a[0], a[1]);
                    uv.push(*q);
                    vertex.push(Some(*v));
                    (id, uv.len() as u32 - 1)
                });
                ids.push(id);
            }
            let n = ids.len();
            for i in 0..n {
                let (a, b) = (ids[i], ids[(i + 1) % n]);
                if a != b {
                    cdt.add_constraint(a.0, b.0);
                    boundary_edges.push((a.1, b.1));
                }
            }
        }
        for q in &extra {
            let a = to_cdt(*q);
            cdt.insert_point(a[0], a[1]);
            uv.push(*q);
            vertex.push(None);
        }
        cdt.finalize();
        let mut on_surface: Vec<Point3> = Vec::with_capacity(uv.len());
        for q in &uv {
            let key = (q[0].to_bits(), q[1].to_bits());
            on_surface.push(match positions.get(&key) {
                Some(at) => *at,
                None => {
                    let at = eval(k, s, *q)?;
                    positions.insert(key, at);
                    at
                }
            });
        }
        let mut keep: Vec<[u32; 3]> = Vec::new();
        let mut grow: Vec<[f64; 2]> = Vec::new();
        for t in cdt.get_triangles() {
            let (ia, ib, ic) = (t[0] as usize, t[1] as usize, t[2] as usize);
            let (a, b, c) = (uv[ia], uv[ib], uv[ic]);
            let centre = [(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0];
            let (ca, cb, cc) = (to_cdt(a), to_cdt(b), to_cdt(c));
            if !boundary.inside([(ca[0] + cb[0] + cc[0]) / 3.0, (ca[1] + cb[1] + cc[1]) / 3.0]) {
                continue;
            }
            let cross = orient2d(ca[0], ca[1], cb[0], cb[1], cc[0], cc[1]);
            if cross == 0.0 {
                continue;
            }
            keep.push(if cross > 0.0 { t } else { [t[0], t[2], t[1]] });
            let mut sorted = t;
            sorted.sort_unstable();
            if !is_flat(s) && round < REFINE_ROUNDS && !passed.contains(&sorted) {
                let (pa, pb, pc) = (on_surface[ia], on_surface[ib], on_surface[ic]);
                let flat = Point3::new((pa.x + pb.x + pc.x) / 3.0, (pa.y + pb.y + pc.y) / 3.0, (pa.z + pb.z + pc.z) / 3.0);
                let mut worst = (dist3(eval_cached(k, s, centre, &mut positions)?, flat), centre);
                for (qa, qb, ma, mb) in [(a, b, pa, pb), (b, c, pb, pc), (c, a, pc, pa)] {
                    let m = [0.5 * (qa[0] + qb[0]), 0.5 * (qa[1] + qb[1])];
                    let d = dist3(eval_cached(k, s, m, &mut positions)?, mid3(ma, mb));
                    if d > worst.0 {
                        worst = (d, m);
                    }
                }
                let at = to_cdt(worst.1);
                if worst.0 <= chord {
                    passed.insert(sorted);
                } else if boundary.inside(at) && !boundary.is_near(at) && seen.insert((worst.1[0].to_bits(), worst.1[1].to_bits())) {
                    grow.push(worst.1);
                } else {
                    passed.insert(sorted);
                }
            }
        }
        if !grow.is_empty() && round < REFINE_ROUNDS {
            extra.extend(grow);
            round += 1;
            continue;
        }
        // Every boundary edge must have survived, or the neighbour's side stays open.
        let mut present: std::collections::HashSet<(u32, u32)> = std::collections::HashSet::with_capacity(keep.len() * 3);
        for t in &keep {
            for (x, y) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                present.insert((x.min(y), x.max(y)));
            }
        }
        let missing = boundary_edges.iter().filter(|(x, y)| !present.contains(&((*x).min(*y), (*x).max(*y)))).count();
        if missing > 0 {
            return Err(BrepError::Kernel(format!("{missing} of {} boundary edges did not survive triangulation", boundary_edges.len())));
        }
        // One surface normal per triangulation point (constant across a plane).
        let normals = if is_flat(s) && !uv.is_empty() {
            let q = uv[0];
            let (_, du, dv) = s.evaluate_1st_derivatives(k, Point2::new(q[0], q[1]), false, false)?;
            let n = du.cross(dv);
            let len = n.length();
            let scale = du.length() * dv.length();
            let flat_n = if len.is_finite() && scale.is_finite() && len > 0.0 && len >= 1e-12 * scale {
                let n = if flip { -n } else { n };
                Some(dvec3(n.x / len, n.y / len, n.z / len))
            } else {
                None
            };
            vec![flat_n; uv.len()]
        } else {
            let mut normals = Vec::with_capacity(uv.len());
            for q in &uv {
                let (_, du, dv) = s.evaluate_1st_derivatives(k, Point2::new(q[0], q[1]), false, false)?;
                let n = du.cross(dv);
                let len = n.length();
                let scale = du.length() * dv.length();
                normals.push(if len.is_finite() && scale.is_finite() && len > 0.0 && len >= 1e-12 * scale {
                    let n = if flip { -n } else { n };
                    Some(dvec3(n.x / len, n.y / len, n.z / len))
                } else {
                    None
                });
            }
            normals
        };
        let mut ids = vec![u32::MAX; uv.len()];
        for t in &keep {
            let corners = if flip { [t[0], t[2], t[1]] } else { *t };
            let mut mapped = [0u32; 3];
            for (j, c) in t.iter().enumerate() {
                let i = *c as usize;
                mapped[j] = match vertex[i] {
                    Some(v) => v,
                    None => {
                        if ids[i] == u32::MAX {
                            ids[i] = out.add_vertex(p(on_surface[i]));
                        }
                        ids[i]
                    }
                };
            }
            // A pole collapses a triangle to a line.
            if mapped[0] == mapped[1] || mapped[1] == mapped[2] || mapped[2] == mapped[0] {
                continue;
            }
            if flip {
                mapped.swap(1, 2);
            }
            let [a, b, c] = mapped.map(|i| out.vertices[i as usize]);
            let geometric = (b - a).cross(c - a);
            let len = geometric.length();
            // A sliver with no area of its own takes its corners' surface normals as they are.
            let geometric = (len.is_finite() && len > 0.0).then(|| geometric / len);
            // Triangles and their exact normals are appended together.
            out.triangles.push(mapped);
            out.corner_normals.extend(corners.map(|c| match (normals[c as usize], geometric) {
                (Some(n), Some(g)) if n.dot(g) < 0.0 => g,
                (Some(n), _) => n,
                (None, Some(g)) => g,
                (None, None) => dvec3(0.0, 0.0, 1.0),
            }));
            tri_face.push(index);
        }
        return Ok(());
    }
}

fn face_error(f: FaceId, e: BrepError) -> BrepError {
    match e {
        BrepError::Kernel(m) => BrepError::Kernel(format!("tessellating face {}: {m}", f.index())),
        other => other,
    }
}

fn once(k: &Kernel, b: &mut Body, chord: f64) -> Result<TessMesh, BrepError> {
    // Any certified blend net within 10% of the requested chord answers directly instead of
    // running the exact rolling-ball Newton definition on every tessellation evaluation.
    let _net = NetScope::within(k, 0.1 * chord);
    let mut t = Tess { k, chord, out: TriMesh::new(), vertex_of: Vec::new(), edge_params: ByEdge::default(), edge_samples: ByEdge::default() };
    let mut tri_face = Vec::new();
    let faces = makepad_csg_brep::topology::brep::p1::faces(b, None)?;
    t.prepare(b, &faces)?;
    for f in faces {
        t.face(b, f, &mut tri_face, f.index() as u32).map_err(|e| face_error(f, e))?;
    }
    Ok(TessMesh { mesh: t.out, tri_face, chord })
}

/// The body's mesh. Over the triangle budget the chord doubles: coarser, never a failure.
pub fn tessellate(k: &Kernel, b: &mut Body, options: &TessOptions) -> Result<TessMesh, BrepError> {
    crate::guard::check_entry(k, "tessellate")?;
    let mut chord = options.chord.max(1e-5);
    loop {
        let m = once(k, b, chord)?;
        if m.mesh.triangle_count() <= options.max_triangles {
            return Ok(m);
        }
        chord *= 2.0;
    }
}

/// The outward normal of a face at parameters.
pub(crate) fn oriented_normal(k: &Kernel, b: &Body, f: FaceId, uv: Point2) -> Result<Vec3, BrepError> {
    let surface = b.face(f)?.surface.as_ref().ok_or_else(|| BrepError::Kernel("a face without a surface".into()))?;
    let (_, du, dv) = surface.evaluate_1st_derivatives(k, uv, false, false)?;
    let n = du.cross(dv);
    Ok(if material_use(b, f)?.1 { n } else { -n })
}

/// How tightly a face rounds outward at the middle of its domain: the radius of the round it
/// is there (a fillet, a sphere's patch, the outside of a torus) and that point, or `None` for a
/// face flat there or curving inward (a hole's wall, a cove). Read from the normal's turn over a
/// small step along each parameter: two surface evaluations more than the point's own.
pub fn convex_radius(k: &Kernel, b: &Body, f: FaceId) -> Result<Option<(f64, [f64; 3])>, BrepError> {
    crate::guard::check_entry(k, "convex_radius")?;
    let surface = b.face(f)?.surface.as_ref().ok_or_else(|| BrepError::Kernel("a face without a surface".into()))?;
    if matches!(surface.kind(), SurfaceKind::Plane(_)) {
        return Ok(None);
    }
    let outward = material_use(b, f)?.1;
    let at = |uv: Point2| -> Result<(Vec3, Vec3), BrepError> {
        let (p, du, dv) = surface.evaluate_1st_derivatives(k, uv, false, false)?;
        let n = du.cross(dv);
        let n = if outward { n } else { -n };
        Ok((p, n * (1.0 / n.length().max(1e-30))))
    };
    let domain = b.face(f)?.uv_domain;
    let (mid, span) = (domain.mid(), domain.max() - domain.min());
    let (p0, n0) = at(mid)?;
    let mut tightest: Option<f64> = None;
    for (su, sv) in [(1e-4, 0.0), (0.0, 1e-4)] {
        let (p1, n1) = at(Point2::new(mid.x + su * span.x, mid.y + sv * span.y))?;
        let (dp, dn) = (p1 - p0, n1 - n0);
        let step = dp.dot(dp);
        if step < 1e-24 {
            continue;
        }
        // the normal turns with the step on a round (outward), against it in a cove
        let curvature = dn.dot(dp) / step;
        if curvature > 1e-9 {
            tightest = Some(tightest.map_or(1.0 / curvature, |r: f64| r.min(1.0 / curvature)));
        }
    }
    Ok(tightest.map(|r| (r, [p0.x, p0.y, p0.z])))
}

/// Whether the solid's angle across an edge is under 180 degrees, and whether it is smooth.
pub fn edge_is_convex(k: &Kernel, b: &mut Body, e: EdgeId) -> Result<(bool, bool), BrepError> {
    let (convex, smooth, _) = edge_convexity_and_cos(k, b, e)?;
    Ok((convex, smooth))
}

/// Whether `f`'s surface normal `du × dv` points outward from the solid (`true`) or inward (`false`).
pub(crate) fn face_outward(b: &Body, f: FaceId) -> Result<bool, BrepError> {
    Ok(material_use(b, f)?.1)
}

/// Whether an edge is convex, smooth, and the cosine of the angle between its two outward face
/// normals at the edge midpoint (`cos_n >= 0` for 90°/obtuse edges, `cos_n < 0` for acute edges).
pub(crate) fn edge_convexity_and_cos(k: &Kernel, b: &mut Body, e: EdgeId) -> Result<(bool, bool, f64), BrepError> {
    crate::guard::check_entry(k, "edge_is_convex")?;
    let uses = edge::edgeuses(b, e, None, None)?;
    // Each face holds an edge through two uses (its two sides): only the outward side's.
    let mut loop_uses: Vec<EdgeuseId> = Vec::new();
    for u in uses {
        if !eu::is_loop_edgeuse(b, u)? {
            continue;
        }
        let Some(f) = eu::face(b, u)? else { continue };
        if eu::faceuse(b, u)? == Some(material_use(b, f)?.0) {
            loop_uses.push(u);
        }
    }
    let interval = b.edge(e)?.interval;
    let t = interval.mid();
    let curve = edge::curve(b, e)?.ok_or_else(|| BrepError::Kernel("an edge without a curve".into()))?.clone();
    let tangent = curve.evaluate(k, t, 1, false, true)?;
    let tangent = tangent.get(1).copied().ok_or_else(|| BrepError::Kernel("an edge without a tangent".into()))?;
    let mut seen: Vec<(Vec3, bool)> = Vec::new();
    for u in loop_uses {
        let Some(f) = eu::face(b, u)? else { continue };
        if seen.len() == 2 {
            break;
        }
        eu3::get_or_create_uv_trim_curve(k, b, u, false, false, true)?;
        let Some(trim) = eu::uv_trim_curve(b, u)?.0.cloned() else { continue };
        let q = trim.evaluate_point(k, trim.natural_interval().clamp_value(t))?;
        let n = oriented_normal(k, b, f, Point2::new(q.x, q.y))?;
        seen.push((n, !matches!(eu::orientation(b, u)?, OrientType::Opposite)));
    }
    let [(n1, same1), (n2, _)] = seen[..] else { return Ok((true, false, 0.0)) };
    let (l1, l2) = (n1.length().max(1e-30), n2.length().max(1e-30));
    let cos = (n1.dot(n2) / (l1 * l2)).clamp(-1.0, 1.0);
    // Match the blend kernel's tangency threshold (`CREASE_ANGLE = 89.5°`: faces within 0.5° are
    // smooth/tangent and refused by `blend_edgeuse_or_why`).
    let smooth = cos > 0.5_f64.to_radians().cos();
    let dir = if same1 { tangent } else { -tangent };
    // The material-side use keeps its face on the right of n x t, so into the face is
    // t x n. On a convex edge going that way dips under the other face.
    Ok((dir.cross(n1).dot(n2) < 0.0, smooth, cos))
}

/// A face's surface kind, and its outward normal when it is flat.
pub fn face_kind(k: &Kernel, b: &mut Body, f: FaceId) -> Result<(&'static str, Option<[f64; 3]>), BrepError> {
    crate::guard::check_entry(k, "face_kind")?;
    let surface = b.face(f)?.surface.as_ref().ok_or_else(|| BrepError::Kernel("a face without a surface".into()))?;
    let kind = match surface.kind() {
        SurfaceKind::Plane(_) => "plane",
        SurfaceKind::Cone(_) => "cone",
        SurfaceKind::Sphere(_) => "sphere",
        SurfaceKind::Torus(_) => "torus",
        SurfaceKind::SurfOfRevolution(_) => "revolution",
        SurfaceKind::SurfOfExtrusion(_) => "extrusion",
        SurfaceKind::OffsetSurface(_) => "offset",
        _ => "nurbs",
    };
    if kind != "plane" {
        return Ok((kind, None));
    }
    let domain = b.face(f)?.uv_domain;
    let n = oriented_normal(k, b, f, domain.mid())?;
    let l = n.length().max(1e-30);
    Ok((kind, Some([n.x / l, n.y / l, n.z / l])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thin_loops_are_split_until_they_enclose_area() {
        let edge = EdgeId::from_index;
        let boundary = |face, edges: &[u32], pole_points| LoopEdges {
            face: FaceId::from_index(face), edges: edges.iter().copied().map(edge).collect(), pole_points,
        };
        let three = vec![0.0, 1.0, 2.0, 3.0];
        let table = |values: &[(u32, Vec<f64>)]| {
            let mut params = ByEdge::default();
            for (e, v) in values {
                params.insert(edge(*e), v.clone());
            }
            params
        };
        let mut params = table(&[
            (0, vec![0.0, 1.0]), (1, vec![2.0, 3.0]),
            (2, three.clone()), (3, vec![4.0, 6.0]),
            (4, vec![0.0, 1.0, 2.0]), (5, vec![0.0, 1.0]),
        ]);
        let loops = [
            boundary(0, &[0, 1], 0), boundary(1, &[2], 0),
            boundary(2, &[3, 2], 0), boundary(3, &[3, 3], 0),
            boundary(4, &[4], 0), boundary(5, &[5], 2),
        ];
        split_thin_loops(&loops, &mut params).unwrap();
        assert_eq!((&params[edge(0)][..], &params[edge(1)][..]), (&[0.0, 0.5, 1.0][..], &[2.0, 2.5, 3.0][..]),
            "both sides of a two-edge lens split in one round");
        assert_eq!(params[edge(2)], three, "three segments already enclose area");
        assert_eq!(params[edge(3)], [4.0, 5.0, 6.0], "the repeated edge splits once and its four-segment neighbour shares the split");
        assert_eq!(params[edge(4)], [0.0, 0.5, 1.0, 1.5, 2.0], "both segments of a small closed rim split");
        assert_eq!(params[edge(5)], [0.0, 1.0], "two pole points complete a loop with one curve segment");

        let adjacent = vec![1.0, f64::from_bits(1.0_f64.to_bits() + 1)];
        let mut params = table(&[(6, adjacent.clone()), (7, adjacent)]);
        let err = split_thin_loops(&[boundary(23, &[6, 7], 0)], &mut params).unwrap_err();
        assert_eq!(err, BrepError::Kernel("face 23: its loop of edges [6, 7] encloses no area: edge 6's parameter span cannot be halved".into()),
            "an unrepresentable midpoint reports the face, loop and edge");
    }

    #[test]
    fn extruded_freeform_splines_tessellate_watertight_with_outward_normals() {
        use crate::ops::{self, new_kernel, Modelling};
        use crate::profile::Frame;
        use makepad_csg_cad::{Seg, Shape, Sketch};
        let frame = Frame { origin: [0.0, 0.0, 0.0], u: [1.0, 0.0, 0.0], v: [0.0, 0.0, -1.0] };
        let star: Vec<[f64; 2]> = (0..8)
            .map(|i| {
                let a = i as f64 * std::f64::consts::TAU / 8.0;
                let r = 40.0 + 15.0 * (3.0 * a).sin();
                [r * a.cos(), r * a.sin()]
            })
            .collect();
        for (name, pts) in [
            ("3pt", vec![[0.0, -30.0], [35.0, 20.0], [-25.0, 30.0]]),
            ("8pt", star),
        ] {
            let mut seg_pts = pts[1..].to_vec();
            seg_pts.push(pts[0]);
            let sketch = Sketch::new(vec![Shape::Path { start: pts[0], segs: vec![Seg::Spline(seg_pts)] }]);
            let mut k = new_kernel(Modelling::Fast);
            let mut body = ops::extrude(&mut k, &sketch, &frame, [0.0, 1.0, 0.0], 20.0).unwrap();
            let tm = tessellate(&k, &mut body, &TessOptions { chord: 0.02, ..TessOptions::default() }).unwrap();
            let mut edges: HashMap<(u32, u32), i32> = HashMap::new();
            let mut volume = 0.0f64;
            for (ti, &[a, b, c]) in tm.mesh.triangles.iter().enumerate() {
                *edges.entry((a, b)).or_insert(0) += 1;
                *edges.entry((b, c)).or_insert(0) += 1;
                *edges.entry((c, a)).or_insert(0) += 1;
                let (va, vb, vc) = (tm.mesh.vertices[a as usize], tm.mesh.vertices[b as usize], tm.mesh.vertices[c as usize]);
                volume += va.dot(vb.cross(vc)) / 6.0;
                let g = (vb - va).cross(vc - va);
                if g.length() > 1e-12 {
                    for corner in 0..3 {
                        let n = tm.mesh.corner_normals[ti * 3 + corner];
                        assert!(n.dot(g) >= 0.0, "{name}: inverted corner normal on triangle {ti}");
                    }
                }
            }
            let unmatched = edges.iter().filter(|&(&(a, b), &cnt)| edges.get(&(b, a)).copied().unwrap_or(0) != cnt).count();
            assert_eq!(unmatched, 0, "{name}: mesh not watertight ({unmatched} open directed edges)");
            assert!(volume > 1000.0, "{name}: unexpected signed volume {volume}");
        }
    }

    #[test]
    fn bevelled_freeform_spline_fast_matches_exact_and_tessellates_watertight() {
        use crate::ops::{self, new_kernel, Modelling};
        use crate::profile::Frame;
        use crate::query;
        use makepad_csg_brep::topology::brep::p1 as brep_p1;
        use makepad_csg_cad::{Seg, Shape, Sketch};
        let frame = Frame { origin: [0.0, 0.0, 0.0], u: [1.0, 0.0, 0.0], v: [0.0, 0.0, -1.0] };
        let pts = vec![[0.0, -30.0], [35.0, 20.0], [-25.0, 30.0]];
        let mut seg_pts = pts[1..].to_vec();
        seg_pts.push(pts[0]);
        let sketch = Sketch::new(vec![Shape::Path { start: pts[0], segs: vec![Seg::Spline(seg_pts)] }]);
        let build = |mode: Modelling, is_chamfer: bool| {
            let mut k = new_kernel(mode);
            let mut body = ops::extrude(&mut k, &sketch, &frame, [0.0, 1.0, 0.0], 20.0).unwrap();
            let top_edges: Vec<_> = brep_p1::edges(&body, None)
                .unwrap()
                .into_iter()
                .filter(|&e| {
                    query::sampled(&k, &body, e, 4)
                        .ok()
                        .flatten()
                        .is_some_and(|ps| ps.iter().all(|p| (p[1] - 20.0).abs() < 0.1))
                })
                .collect();
            if is_chamfer {
                ops::chamfer(&mut k, &mut body, &top_edges, 1.5).unwrap();
            } else {
                ops::fillet(&mut k, &mut body, &top_edges, 1.5).unwrap();
            }
            ops::check_valid(&mut k, &body, if is_chamfer { "chamfer" } else { "fillet" }).unwrap();
            let tm = tessellate(&k, &mut body, &TessOptions { chord: 0.02, ..TessOptions::default() }).unwrap();
            let (vol, area) = query::volume_area(&k, &mut body, 1e-4).unwrap();
            (tm, vol, area)
        };
        for (kind, is_chamfer) in [("fillet", false), ("chamfer", true)] {
            let (tm_fast, vol_fast, area_fast) = build(Modelling::Fast, is_chamfer);
            let (_, vol_exact, area_exact) = build(Modelling::Exact, is_chamfer);
            assert!((vol_fast - vol_exact).abs() <= 1e-3 * vol_exact.abs(), "{kind}: Fast volume {vol_fast} != Exact {vol_exact}");
            assert!((area_fast - area_exact).abs() <= 1e-3 * area_exact.abs(), "{kind}: Fast area {area_fast} != Exact {area_exact}");
            let mut edges: HashMap<(u32, u32), i32> = HashMap::new();
            let mut mesh_vol = 0.0f64;
            for (ti, &[a, b, c]) in tm_fast.mesh.triangles.iter().enumerate() {
                *edges.entry((a, b)).or_insert(0) += 1;
                *edges.entry((b, c)).or_insert(0) += 1;
                *edges.entry((c, a)).or_insert(0) += 1;
                let (va, vb, vc) = (tm_fast.mesh.vertices[a as usize], tm_fast.mesh.vertices[b as usize], tm_fast.mesh.vertices[c as usize]);
                mesh_vol += va.dot(vb.cross(vc)) / 6.0;
                let g = (vb - va).cross(vc - va);
                if g.length() > 1e-12 {
                    for corner in 0..3 {
                        let n = tm_fast.mesh.corner_normals[ti * 3 + corner];
                        assert!(n.dot(g) >= 0.0, "{kind}: inverted corner normal on triangle {ti}");
                    }
                }
            }
            let unmatched = edges.iter().filter(|&(&(a, b), &cnt)| edges.get(&(b, a)).copied().unwrap_or(0) != cnt).count();
            assert_eq!(unmatched, 0, "{kind}: mesh not watertight ({unmatched} unmatched directed edges)");
            assert!((mesh_vol - vol_exact).abs() <= 2e-2 * vol_exact.abs(), "{kind}: mesh volume {mesh_vol} diverges from Exact {vol_exact}");
        }
    }
}
