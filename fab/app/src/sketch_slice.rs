//! Slice 3D objects with 2D drawing objects (open splines, lines, polylines, arcs, or closed
//! shapes such as circles, rectangles, polygons, closed splines, and text), splitting each cut
//! solid into independent, movable, editable pieces (`// Fab slice:`) in one atomic undo step.

use crate::merge::{
    decompose_model_place, inline_brep_operand, inline_raw_operand, wrap_place, SKETCH_HELPERS,
};
use crate::plate_edit;
use fab::api::SliceCamera;
use fab_model::eval::{Engine, Evaluated};
use fab_model::program::Compiled;
use fab_model::sketch::{
    closed_slice_sketch, curve_with_handles, has_curves, has_custom_handles, open_slice_half_space,
    open_slice_half_space_scaled, parse_text_shape, text_slice_body_expr, vertex_handle,
    SketchPlane, Spline,
};
use fab_model::{script_file, Change, PlaceArg};
use fab_plate::{Bounds, Part, PartMesh};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// Marker header identifying a sliced-piece script.
pub const MARK: &str = "// Fab slice:";

/// Atomic slice transaction plan: model changes plus every newly created `(instance, object)` piece.
#[derive(Clone, Debug)]
pub struct SlicePlan {
    pub changes: Vec<Change>,
    pub created: Vec<(String, String)>,
    pub summary: String,
}

fn round_mm(v: f64) -> f64 {
    let r = (v * 1000.0).round() / 1000.0;
    if r.abs() < 1e-9 { 0.0 } else { r }
}

fn fmt_mm(v: f64) -> String {
    let v = round_mm(v);
    if v == 0.0 { "0mm".to_string() } else { format!("{v}mm") }
}

fn fmt_num(v: f64) -> String {
    let v = (v * 10000.0).round() / 10000.0;
    if v.abs() < 1e-9 { "0".to_string() } else { format!("{v}") }
}

fn fmt_deg(v: f64) -> String {
    let v = (v * 1000.0).round() / 1000.0;
    if v.abs() < 1e-9 { "0°".to_string() } else { format!("{v}°") }
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit3(v: [f64; 3]) -> Option<[f64; 3]> {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (l.is_finite() && l > 1e-9).then(|| [v[0] / l, v[1] / l, v[2] / l])
}

/// Strictly orthonormal right-handed camera frame `(u = right, v = up, normal = u × v = -forward,
/// forward)`.
fn camera_basis(cam: &SliceCamera) -> Option<([f64; 3], [f64; 3], [f64; 3], [f64; 3])> {
    let fwd = unit3(cam.forward)?;
    let d_uf = dot3(cam.right, fwd);
    let u = unit3([
        cam.right[0] - fwd[0] * d_uf,
        cam.right[1] - fwd[1] * d_uf,
        cam.right[2] - fwd[2] * d_uf,
    ])?;
    let v = unit3(cross3(u, fwd))?;
    let n = [-fwd[0], -fwd[1], -fwd[2]];
    Some((u, v, n, fwd))
}

enum OpenCurve3d {
    StraightLine([f64; 3], [f64; 3]),
    Curve {
        points_3d: Vec<[f64; 3]>,
        smooth: bool,
        handles: Vec<[f64; 2]>,
    },
}

/// Extract the 3D geometry of an open cutting spline (line, polyline, smooth spline, custom-handled
/// spline, open arc, or 3D spiral) in plate millimetres.
fn extract_open_curve_3d(sp: &Spline) -> Option<OpenCurve3d> {
    if sp.closed {
        return None;
    }
    // Exact open circular arc (`arc cx cy r sweep 0 0 turn`).
    if let Some(shape) = sp.shape.as_deref() {
        let mut it = shape.split_whitespace();
        if it.next() == Some("arc") {
            if let Some(w) = it.map(|v| v.parse::<f64>().ok()).collect::<Option<Vec<_>>>() {
                if let [cx, cy, r, sweep, _, _, turn] = w[..] {
                    if r > 1e-3 && sweep.abs() >= 1.0 && sweep.abs() <= 350.0 {
                        let steps = ((sweep.abs() / 10.0).ceil() as usize).clamp(8, 36);
                        let mut pts3 = Vec::with_capacity(steps + 1);
                        for k in 0..=steps {
                            let a = (turn + sweep * (k as f64 / steps as f64)).to_radians();
                            pts3.push(sp.point_3d([cx + r * a.cos(), cy + r * a.sin()], 0.0));
                        }
                        return Some(OpenCurve3d::Curve {
                            points_3d: pts3,
                            smooth: true,
                            handles: Vec::new(),
                        });
                    }
                }
            }
        }
    }

    let has_h = sp.handles.len() == sp.points.len();
    let mut raw: Vec<[f64; 2]> = Vec::with_capacity(sp.points.len());
    let mut handles: Vec<[f64; 2]> = Vec::with_capacity(sp.handles.len());
    for (i, &p) in sp.points.iter().enumerate() {
        if raw.last().is_none_or(|prev| (p[0] - prev[0]).hypot(p[1] - prev[1]) > 1e-4) {
            raw.push(p);
            if has_h {
                handles.push(sp.handles[i]);
            }
        }
    }
    if raw.len() < 2 {
        return None;
    }

    // 3D spiral with signed height along `sp.plane_frame().normal`.
    let spiral_h = sp.spiral_height();
    if spiral_h.abs() > 1e-4 {
        let dense = curve_with_handles(&raw, &handles, sp.smooth, false, 4);
        let mut lens = Vec::with_capacity(dense.len());
        let mut total = 0.0;
        lens.push(0.0);
        for w in dense.windows(2) {
            total += (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
            lens.push(total);
        }
        let inv = if total > 1e-9 { 1.0 / total } else { 0.0 };
        let pts3 = dense
            .iter()
            .zip(&lens)
            .map(|(&p, &l)| sp.point_3d(p, spiral_h * l * inv))
            .collect();
        return Some(OpenCurve3d::Curve {
            points_3d: pts3,
            smooth: sp.smooth,
            handles: Vec::new(),
        });
    }

    // 2-point straight line.
    if raw.len() == 2 {
        return Some(OpenCurve3d::StraightLine(
            sp.point_3d(raw[0], 0.0),
            sp.point_3d(raw[1], 0.0),
        ));
    }

    // Sharp polyline (all straight segments).
    if !has_curves(raw.len(), &handles, sp.smooth) {
        let pts3 = raw.iter().map(|&p| sp.point_3d(p, 0.0)).collect();
        return Some(OpenCurve3d::Curve {
            points_3d: pts3,
            smooth: false,
            handles: Vec::new(),
        });
    }

    // Spline with custom per-vertex handles (e.g. mixed sharp corners and curved spans): sample
    // each curved span while preserving sharp corner vertices as `[0, 0]`.
    if has_custom_handles(&handles, sp.smooth) && handles.len() == raw.len() {
        let is_sharp = |idx: usize| {
            let h = vertex_handle(&handles, idx, sp.smooth);
            h[0].abs() < 1e-4 && h[1] < 1e-4
        };
        let per = 4usize;
        let mut pts2: Vec<[f64; 2]> = Vec::new();
        let mut out_h: Vec<[f64; 2]> = Vec::new();
        let sampled_all = curve_with_handles(&raw, &handles, sp.smooth, false, per);
        let mut cursor = 0usize;
        let n = raw.len();
        for i in 0..n - 1 {
            let s1 = is_sharp(i);
            let s2 = is_sharp(i + 1);
            if i == 0 {
                pts2.push(raw[0]);
                out_h.push(if s1 { [0.0, 0.0] } else { [0.0, 1.0] });
            }
            if s1 && s2 {
                cursor += 1;
                pts2.push(raw[i + 1]);
                out_h.push([0.0, 0.0]);
            } else {
                for k in 1..per {
                    if let Some(&p) = sampled_all.get(cursor + k) {
                        pts2.push(p);
                        out_h.push([0.0, 1.0]);
                    }
                }
                cursor += per;
                pts2.push(raw[i + 1]);
                out_h.push(if s2 { [0.0, 0.0] } else { [0.0, 1.0] });
            }
        }
        let pts3 = pts2.iter().map(|&p| sp.point_3d(p, 0.0)).collect();
        return Some(OpenCurve3d::Curve {
            points_3d: pts3,
            smooth: true,
            handles: out_h,
        });
    }

    // Uniform smooth Catmull-Rom spline.
    let dense = curve_with_handles(&raw, &handles, true, false, 4);
    let pts3 = dense.iter().map(|&p| sp.point_3d(p, 0.0)).collect();
    Some(OpenCurve3d::Curve {
        points_3d: pts3,
        smooth: true,
        handles: Vec::new(),
    })
}

fn source_uses_non_brep_ops(src: &str) -> bool {
    const NON_BREP: &[&str] = &[
        "m.sdf(", "m.import(", "m.blend(", "m.carve(", "m.instance(", "m.bone(", "m.twist(",
        "m.bend(", "m.taper(", "m.displace(", "m.mesh(", "m.gyroid(", "m.voronoi(", "m.text(",
    ];
    NON_BREP.iter().any(|needle| src.contains(needle))
}

fn wrap_mesh_place(expr: &str, at: [f64; 3], rotate: [f64; 3], scale: [f64; 3]) -> String {
    let has_at = at.iter().any(|v| v.abs() > 1e-4);
    let has_rot = rotate.iter().any(|v| v.abs() > 1e-4);
    let has_scale = scale.iter().any(|v| (v - 1.0).abs() > 1e-5);
    if !has_at && !has_rot && !has_scale {
        return expr.to_string();
    }
    let uniform = (scale[0] - scale[1]).abs() < 1e-5 && (scale[1] - scale[2]).abs() < 1e-5;
    if uniform {
        let mut p_opts = Vec::new();
        if has_at {
            p_opts.push(format!("at: [{}, {}, {}]", fmt_mm(at[0]), fmt_mm(at[1]), fmt_mm(at[2])));
        }
        if has_rot {
            p_opts.push(format!("rotate: [{}, {}, {}]", fmt_deg(rotate[0]), fmt_deg(rotate[1]), fmt_deg(rotate[2])));
        }
        if has_scale {
            p_opts.push(format!("scale: {}", fmt_num(scale[0])));
        }
        format!("m.instance({expr}, [Place{{{}}}])", p_opts.join(" "))
    } else {
        let mut opts = Vec::new();
        if has_at {
            opts.push(format!("at: [{}, {}, {}]", fmt_mm(at[0]), fmt_mm(at[1]), fmt_mm(at[2])));
        }
        if has_rot {
            opts.push(format!("rotate: [{}, {}, {}]", fmt_deg(rotate[0]), fmt_deg(rotate[1]), fmt_deg(rotate[2])));
        }
        opts.push(format!("scale: [{}, {}, {}]", fmt_num(scale[0]), fmt_num(scale[1]), fmt_num(scale[2])));
        format!("m.instance({expr}, [Place{{}}], {{{}}})", opts.join(" "))
    }
}

/// Ray-triangle intersection check along `dir` (testing both `+dir` and `-dir` from `orig`)
/// returning true if the infinite line `(orig, dir)` hits any triangle of `mesh`.
fn line_hits_mesh(mesh: &PartMesh, orig: [f64; 3], dir: [f64; 3]) -> Option<[f64; 3]> {
    let mut best_abs = f64::INFINITY;
    let mut best_pt = None;
    for &[ia, ib, ic] in &mesh.triangles {
        let (Some(&a), Some(&b), Some(&c)) = (
            mesh.positions.get(ia as usize),
            mesh.positions.get(ib as usize),
            mesh.positions.get(ic as usize),
        ) else {
            continue;
        };
        let e1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let e2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let h = cross3(dir, e2);
        let det = dot3(e1, h);
        if det.abs() < 1e-11 {
            continue;
        }
        let inv = 1.0 / det;
        let s = [orig[0] - a[0], orig[1] - a[1], orig[2] - a[2]];
        let u = inv * dot3(s, h);
        if !(-1e-6..=1.0 + 1e-6).contains(&u) {
            continue;
        }
        let q = cross3(s, e1);
        let v = inv * dot3(dir, q);
        if v < -1e-6 || u + v > 1.0 + 1e-6 {
            continue;
        }
        let t = inv * dot3(e2, q);
        if t.is_finite() && t.abs() < best_abs {
            best_abs = t.abs();
            best_pt = Some([orig[0] + dir[0] * t, orig[1] + dir[1] * t, orig[2] + dir[2] * t]);
        }
    }
    best_pt
}

/// Standard 2D even-odd point-in-polygon test.
fn point_in_poly_2d(p: [f64; 2], poly: &[[f64; 2]]) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = (poly[i][0], poly[i][1]);
        let (xj, yj) = (poly[j][0], poly[j][1]);
        let crosses = (yi > p[1]) != (yj > p[1]);
        if crosses {
            let x_int = xj + (p[1] - yj) * (xi - xj) / (yi - yj);
            if p[0] < x_int {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

fn dist_point_to_seg_2d(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let l2 = ab[0] * ab[0] + ab[1] * ab[1];
    if l2 < 1e-12 {
        return (p[0] - a[0]).hypot(p[1] - a[1]);
    }
    let t = (((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / l2).clamp(0.0, 1.0);
    let q = [a[0] + ab[0] * t, a[1] + ab[1] * t];
    (p[0] - q[0]).hypot(p[1] - q[1])
}

/// True when `p` lies inside closed polygon `poly` or within `tol` mm of its boundary.
fn point_in_or_near_poly_2d(p: [f64; 2], poly: &[[f64; 2]], tol: f64) -> bool {
    if point_in_poly_2d(p, poly) {
        return true;
    }
    let n = poly.len();
    for i in 0..n {
        if dist_point_to_seg_2d(p, poly[i], poly[(i + 1) % n]) <= tol {
            return true;
        }
    }
    false
}

/// Exact `[min_w, max_w]` span of `part.mesh` vertices along `pl.normal` (falling back to AABB).
fn mesh_w_span(part: &Part, pl: &SketchPlane, fallback: (f64, f64)) -> (f64, f64) {
    if part.mesh.positions.is_empty() {
        return fallback;
    }
    let (mut w0, mut w1) = (f64::INFINITY, f64::NEG_INFINITY);
    for &p in &part.mesh.positions {
        let w = to_plane_uvw(pl, p)[2];
        w0 = w0.min(w);
        w1 = w1.max(w);
    }
    if w0.is_finite() && w1.is_finite() { (w0, w1) } else { fallback }
}

/// Cross-section `(u, v)` points where `mesh` triangles intersect the plane `w = plane_w` in `pl`.
fn plane_cross_section_uv(mesh: &PartMesh, pl: &SketchPlane, plane_w: f64) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    for &[ia, ib, ic] in &mesh.triangles {
        let (Some(&pa), Some(&pb), Some(&pc)) = (
            mesh.positions.get(ia as usize),
            mesh.positions.get(ib as usize),
            mesh.positions.get(ic as usize),
        ) else {
            continue;
        };
        let uvwa = to_plane_uvw(pl, pa);
        let uvwb = to_plane_uvw(pl, pb);
        let uvwc = to_plane_uvw(pl, pc);
        let pts = [(uvwa, uvwa[2] - plane_w), (uvwb, uvwb[2] - plane_w), (uvwc, uvwc[2] - plane_w)];
        for e in 0..3 {
            let (u0, d0) = pts[e];
            let (u1, d1) = pts[(e + 1) % 3];
            if d0.abs() <= 1e-4 {
                out.push([u0[0], u0[1]]);
            }
            if (d0 > 1e-6 && d1 < -1e-6) || (d0 < -1e-6 && d1 > 1e-6) {
                let t = d0 / (d0 - d1);
                out.push([u0[0] + (u1[0] - u0[0]) * t, u0[1] + (u1[1] - u0[1]) * t]);
            }
        }
    }
    out
}

/// CCW Splash `Polygon` rectangle on a cutting plane for half-space planar slicing.
fn planar_slab_sketch(u0: f64, v0: f64, u1: f64, v1: f64) -> String {
    format!(
        "Polygon{{points: [[{}, {}] [{}, {}] [{}, {}] [{}, {}]]}}",
        fmt_mm(u0),
        fmt_mm(v0),
        fmt_mm(u1),
        fmt_mm(v0),
        fmt_mm(u1),
        fmt_mm(v1),
        fmt_mm(u0),
        fmt_mm(v1),
    )
}

/// Project a 3D plate point into `pl`'s `(u, v, w)` coordinates.
fn to_plane_uvw(pl: &SketchPlane, p: [f64; 3]) -> [f64; 3] {
    let d = [p[0] - pl.origin[0], p[1] - pl.origin[1], p[2] - pl.origin[2]];
    [dot3(d, pl.u), dot3(d, pl.v), dot3(d, pl.normal)]
}

/// Project `bounds`'s 8 corners into `pl` returning `(uv_min, uv_max, w_min, w_max)`.
fn bounds_in_plane(bounds: &Bounds, pl: &SketchPlane) -> ([f64; 2], [f64; 2], f64, f64) {
    let (mut u0, mut v0, mut w0) = (f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let (mut u1, mut v1, mut w1) = (f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for i in 0..8 {
        let c = [
            if i & 1 == 0 { bounds.min[0] } else { bounds.max[0] },
            if i & 2 == 0 { bounds.min[1] } else { bounds.max[1] },
            if i & 4 == 0 { bounds.min[2] } else { bounds.max[2] },
        ];
        let uvw = to_plane_uvw(pl, c);
        u0 = u0.min(uvw[0]);
        v0 = v0.min(uvw[1]);
        w0 = w0.min(uvw[2]);
        u1 = u1.max(uvw[0]);
        v1 = v1.max(uvw[1]);
        w1 = w1.max(uvw[2]);
    }
    ([u0, v0], [u1, v1], w0, w1)
}

/// Collect representative 3D plate sample points on `part` (mesh vertices + triangle centroids +
/// bounding corners when sparse) for fast inside/outside cut verification and piece centroids.
fn sample_part_points(part: &Part) -> Vec<[f64; 3]> {
    let mut pts = Vec::new();
    let mesh = &part.mesh;
    if !mesh.triangles.is_empty() {
        let n_pos = mesh.positions.len();
        let stride_v = (n_pos / 1500).max(1);
        for i in (0..n_pos).step_by(stride_v) {
            pts.push(mesh.positions[i]);
        }
        let n_tri = mesh.triangles.len();
        let stride_t = (n_tri / 1500).max(1);
        for i in (0..n_tri).step_by(stride_t) {
            let [a, b, c] = mesh.triangles[i];
            if let (Some(&pa), Some(&pb), Some(&pc)) = (
                mesh.positions.get(a as usize),
                mesh.positions.get(b as usize),
                mesh.positions.get(c as usize),
            ) {
                pts.push([
                    (pa[0] + pb[0] + pc[0]) / 3.0,
                    (pa[1] + pb[1] + pc[1]) / 3.0,
                    (pa[2] + pb[2] + pc[2]) / 3.0,
                ]);
            }
        }
    }
    if pts.is_empty() {
        let b = part.bounds();
        for ix in 0..=2 {
            for iy in 0..=2 {
                for iz in 0..=2 {
                    let fx = ix as f64 * 0.5;
                    let fy = iy as f64 * 0.5;
                    let fz = iz as f64 * 0.5;
                    pts.push([
                        b.min[0] + (b.max[0] - b.min[0]) * fx,
                        b.min[1] + (b.max[1] - b.min[1]) * fy,
                        b.min[2] + (b.max[2] - b.min[2]) * fz,
                    ]);
                }
            }
        }
    }
    pts
}

fn mean_point(pts: &[[f64; 3]], fallback: [f64; 3]) -> [f64; 3] {
    if pts.is_empty() {
        return fallback;
    }
    let mut sum = [0.0; 3];
    for p in pts {
        sum[0] += p[0];
        sum[1] += p[1];
        sum[2] += p[2];
    }
    let inv = 1.0 / pts.len() as f64;
    [round_mm(sum[0] * inv), round_mm(sum[1] * inv), round_mm(sum[2] * inv)]
}

/// Remap a projected spline's points into the orthogonal projection plane along `-dir` when it is
/// projected onto `target_obj`; otherwise return `(sp.clone(), sp.plane_frame())`.
fn effective_cutter_spline(sp: &Spline, target_obj: &str) -> (Spline, SketchPlane) {
    if let Some(proj) = sp.project.as_ref().filter(|p| p.target == target_obj) {
        let len = (proj.dir[0] * proj.dir[0] + proj.dir[1] * proj.dir[1] + proj.dir[2] * proj.dir[2]).sqrt();
        if len > 1e-9 && len.is_finite() {
            let outward = [-proj.dir[0] / len, -proj.dir[1] / len, -proj.dir[2] / len];
            let pl = SketchPlane::from_point_normal(sp.point_3d(sp.centre(), 0.0), outward);
            let mut remapped = sp.clone();
            remapped.points = sp
                .points
                .iter()
                .map(|&p| {
                    let q = sp.point_3d(p, 0.0);
                    let uvw = to_plane_uvw(&pl, q);
                    [uvw[0], uvw[1]]
                })
                .collect();
            remapped.plane = Some(pl);
            remapped.z = 0.0;
            remapped.shape = None;
            return (remapped, pl);
        }
    }
    (sp.clone(), sp.plane_frame())
}

/// Prepared cutter prism specification for one drawing object against one 3D target.
struct PreparedCutter {
    closed: bool,
    /// True when a positioned closed planar shape (or camera-projected straight 2-point line)
    /// slices the solid along its plane (`w = plane_w`) into `+normal` and `-normal` halves
    /// instead of cookie-cutting along `pl.normal`.
    planar_cut: bool,
    plane_w: f64,
    is_text: bool,
    sp: Spline,
    plane: SketchPlane,
    sketch_expr: String,
    /// Perspective camera-projected frustum loft `(sketch_far_at_0, sketch_near_at_h, d_ref, d_far)`.
    persp_loft: Option<(String, String, f64, f64)>,
    poly_2d: Vec<[f64; 2]>,
    w_lo: f64,
    h_total: f64,
    /// Sample hit point inside the cutter on `target` (if a small closed cutter sits inside a large face).
    inner_hit: Option<[f64; 3]>,
}

impl PreparedCutter {
    /// Emit a Splash expression constructing this cutter prism relative to `origin_plate`.
    fn body_expr(&self, origin_plate: [f64; 3], use_brep: bool) -> String {
        if self.is_text {
            if let Some(txt) = text_slice_body_expr(&self.sp, origin_plate, self.w_lo, self.h_total) {
                return txt;
            }
        }
        let shifted = SketchPlane {
            origin: [
                self.plane.origin[0] - origin_plate[0],
                self.plane.origin[1] - origin_plate[1],
                self.plane.origin[2] - origin_plate[2],
            ],
            u: self.plane.u,
            v: self.plane.v,
            normal: self.plane.normal,
        };
        let (at, rot) = shifted.to_script_at_rotate();
        let local = if let Some((ref sk_far, ref sk_near, _, _)) = self.persp_loft {
            let verb = if use_brep { "m.brep.loft" } else { "m.loft" };
            format!(
                "{verb}({{sections: [Section{{sketch: {sk_far} at: 0mm}} Section{{sketch: {sk_near} at: {}}}] plane: @xz}})",
                fmt_mm(self.h_total),
            )
        } else {
            let verb = if use_brep { "m.brep.extrude" } else { "m.extrude" };
            format!(
                "{verb}({{sketch: {} plane: @xz height: {} at: [0mm, {}, 0mm]}})",
                self.sketch_expr,
                fmt_mm(self.h_total),
                fmt_mm(self.w_lo),
            )
        };
        if use_brep {
            wrap_place(&local, at, rot, [1.0, 1.0, 1.0])
        } else {
            wrap_mesh_place(&local, at, rot, [1.0, 1.0, 1.0])
        }
    }

    fn contains_3d(&self, p: [f64; 3]) -> bool {
        let uvw = to_plane_uvw(&self.plane, p);
        if self.planar_cut {
            uvw[2] >= self.plane_w
        } else if let Some((_, _, d_ref, d_far)) = self.persp_loft {
            let d = d_far - uvw[2];
            if d <= 1e-6 {
                return false;
            }
            let k = d_ref / d;
            point_in_poly_2d([uvw[0] * k, uvw[1] * k], &self.poly_2d)
        } else {
            point_in_poly_2d([uvw[0], uvw[1]], &self.poly_2d)
        }
    }
}

/// Prepare a camera-projected open cutting line/curve (`!sp.closed`) against `part`.
///
/// - Straight 2-point lines build an exact single-plane cut containing the line and all camera
///   rays through it (`(eye, A, B)` in perspective, `(A, B, forward)` in orthographic).
/// - Multi-point polylines, smooth splines, arcs, and 3D spirals project through the camera:
///   perspective cameras loft an exact conical frustum from `d_far` to `d_near` so every point on
///   the cut surface lies on a camera ray through the drawn curve; orthographic cameras (or
///   perspective fallback when the camera is inside/behind the target) extrude along `forward`.
fn prepare_camera_open_cutter(
    sp: &Spline,
    cam: &SliceCamera,
    part: &Part,
    samples: &[[f64; 3]],
) -> Result<Option<PreparedCutter>, String> {
    let Some((u, v, n, fwd)) = camera_basis(cam) else {
        return Ok(None);
    };
    let Some(curve3) = extract_open_curve_3d(sp) else {
        return Err("The selected curve needs at least two distinct points to slice.".into());
    };
    let tb = part.bounds();

    match curve3 {
        OpenCurve3d::StraightLine(a, b) => {
            let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let ab_len = (ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2]).sqrt();
            if ab_len < 0.1 {
                return Err("The selected curve is too short to slice.".into());
            }
            let cut_n = if !cam.ortho && (cam.depth_mm(a) > 1.0 || cam.depth_mm(b) > 1.0) {
                let va = [a[0] - cam.eye_mm[0], a[1] - cam.eye_mm[1], a[2] - cam.eye_mm[2]];
                let vb = [b[0] - cam.eye_mm[0], b[1] - cam.eye_mm[1], b[2] - cam.eye_mm[2]];
                let la = (va[0] * va[0] + va[1] * va[1] + va[2] * va[2]).sqrt();
                let lb = (vb[0] * vb[0] + vb[1] * vb[1] + vb[2] * vb[2]).sqrt();
                let c = cross3(va, vb);
                let cl = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
                if la > 1e-6 && lb > 1e-6 && cl > 1e-5 * la * lb {
                    [c[0] / cl, c[1] / cl, c[2] / cl]
                } else {
                    return Err("The cutting line is edge-on to the camera — orbit slightly to define a cutting plane.".into());
                }
            } else {
                let c = cross3(ab, fwd);
                let cl = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
                if cl > 1e-5 * ab_len {
                    [c[0] / cl, c[1] / cl, c[2] / cl]
                } else {
                    return Err("The cutting line is edge-on to the camera — orbit slightly to define a cutting plane.".into());
                }
            };
            let cut_pl = SketchPlane::from_point_normal(a, cut_n);
            let (tu0, tu1, w0, w1) = bounds_in_plane(&tb, &cut_pl);
            let (mesh_w0, mesh_w1) = mesh_w_span(part, &cut_pl, (w0, w1));
            if !(mesh_w0 < -0.05 && mesh_w1 > 0.05) {
                return Ok(None);
            }
            let span_w = (w1 - w0).abs();
            let pad_w = (span_w * 0.25).clamp(5.0, 50.0);
            let span_uv = (tu1[0] - tu0[0]).hypot(tu1[1] - tu0[1]);
            let pad_uv = (span_uv * 0.5 + 15.0).max(20.0);
            let slab_sketch = planar_slab_sketch(
                tu0[0] - pad_uv,
                tu0[1] - pad_uv,
                tu1[0] + pad_uv,
                tu1[1] + pad_uv,
            );
            let slab_h = (w1 + pad_w).max(2.0);
            Ok(Some(PreparedCutter {
                closed: false,
                planar_cut: true,
                plane_w: 0.0,
                is_text: false,
                sp: sp.clone(),
                plane: cut_pl,
                sketch_expr: slab_sketch,
                persp_loft: None,
                poly_2d: Vec::new(),
                w_lo: 0.0,
                h_total: slab_h,
                inner_hit: None,
            }))
        }
        OpenCurve3d::Curve { points_3d, smooth, handles } => {
            // Compute target depth span along `fwd` from `cam.eye_mm`.
            let (mut d_min, mut d_max) = (f64::INFINITY, f64::NEG_INFINITY);
            for i in 0..8 {
                let c = [
                    if i & 1 == 0 { tb.min[0] } else { tb.max[0] },
                    if i & 2 == 0 { tb.min[1] } else { tb.max[1] },
                    if i & 4 == 0 { tb.min[2] } else { tb.max[2] },
                ];
                let d = cam.depth_mm(c);
                d_min = d_min.min(d);
                d_max = d_max.max(d);
            }
            if !part.mesh.positions.is_empty() {
                let (mut md0, mut md1) = (f64::INFINITY, f64::NEG_INFINITY);
                for &p in &part.mesh.positions {
                    let d = cam.depth_mm(p);
                    md0 = md0.min(d);
                    md1 = md1.max(d);
                }
                if md0.is_finite() && md1.is_finite() {
                    d_min = md0;
                    d_max = md1;
                }
            }
            let use_persp = !cam.ortho
                && d_min.is_finite()
                && d_min > 1.0
                && points_3d.iter().all(|&p| cam.depth_mm(p) > 1.0);

            if use_persp {
                let d_ref = 0.5 * (d_min + d_max);
                let pad_d = ((d_max - d_min) * 0.25).clamp(5.0, 50.0);
                let d_near = (d_min - pad_d).max(d_min * 0.5).max(1.0);
                let d_far = d_max + pad_d;
                let h_total = (d_far - d_near).max(2.0);
                let k_far = d_far / d_ref;
                let k_near = d_near / d_ref;
                let pl = SketchPlane {
                    origin: [
                        cam.eye_mm[0] + fwd[0] * d_far,
                        cam.eye_mm[1] + fwd[1] * d_far,
                        cam.eye_mm[2] + fwd[2] * d_far,
                    ],
                    u,
                    v,
                    normal: n,
                };
                let persp_uv = |p: [f64; 3]| -> [f64; 2] {
                    let uvw = to_plane_uvw(&pl, p);
                    let d = (d_far - uvw[2]).max(1e-6);
                    let k = d_ref / d;
                    [uvw[0] * k, uvw[1] * k]
                };
                let has_h = handles.len() == points_3d.len();
                let mut proj_pts: Vec<[f64; 2]> = Vec::with_capacity(points_3d.len());
                let mut proj_h: Vec<[f64; 2]> = Vec::with_capacity(handles.len());
                for (i, &p3) in points_3d.iter().enumerate() {
                    let uv = persp_uv(p3);
                    if proj_pts.last().is_none_or(|prev| (uv[0] - prev[0]).hypot(uv[1] - prev[1]) > 1e-4) {
                        proj_pts.push(uv);
                        if has_h {
                            proj_h.push(handles[i]);
                        }
                    }
                }
                let proj_len: f64 = proj_pts
                    .windows(2)
                    .map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]))
                    .sum();
                if proj_pts.len() < 2 || proj_len < 0.1 {
                    return Err("The cutting line is edge-on to the camera — orbit slightly to define a cutting plane.".into());
                }
                let (mut tu0, mut tv0) = (f64::INFINITY, f64::INFINITY);
                let (mut tu1, mut tv1) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
                for i in 0..8 {
                    let c = [
                        if i & 1 == 0 { tb.min[0] } else { tb.max[0] },
                        if i & 2 == 0 { tb.min[1] } else { tb.max[1] },
                        if i & 4 == 0 { tb.min[2] } else { tb.max[2] },
                    ];
                    if cam.depth_mm(c) > 1e-3 {
                        let uv = persp_uv(c);
                        tu0 = tu0.min(uv[0]);
                        tv0 = tv0.min(uv[1]);
                        tu1 = tu1.max(uv[0]);
                        tv1 = tv1.max(uv[1]);
                    }
                }
                for &p in samples {
                    let uv = persp_uv(p);
                    tu0 = tu0.min(uv[0]);
                    tv0 = tv0.min(uv[1]);
                    tu1 = tu1.max(uv[0]);
                    tv1 = tv1.max(uv[1]);
                }
                let proj_sp = Spline {
                    name: sp.name.clone(),
                    points: proj_pts,
                    z: 0.0,
                    smooth,
                    closed: false,
                    handles: proj_h,
                    shape: None,
                    plane: Some(pl),
                    project: None,
                };
                let (mut sks, poly_2d) = open_slice_half_space_scaled(&proj_sp, ([tu0, tv0], [tu1, tv1]), &[k_far, k_near])?;
                let sk_near = sks.pop().unwrap();
                let sk_far = sks.pop().unwrap();

                let mut n_in = 0usize;
                let mut n_out = 0usize;
                for &p in samples {
                    if point_in_poly_2d(persp_uv(p), &poly_2d) {
                        n_in += 1;
                    } else {
                        n_out += 1;
                    }
                }
                let mut inner_hit = None;
                if (n_in == 0 || n_out == 0) && !part.mesh.triangles.is_empty() {
                    let step = (proj_sp.points.len() / 8).max(1);
                    for i in (0..proj_sp.points.len()).step_by(step) {
                        let uv = proj_sp.points[i];
                        let raw_dir = [
                            u[0] * uv[0] + v[0] * uv[1] + fwd[0] * d_ref,
                            u[1] * uv[0] + v[1] * uv[1] + fwd[1] * d_ref,
                            u[2] * uv[0] + v[2] * uv[1] + fwd[2] * d_ref,
                        ];
                        if let Some(dir) = unit3(raw_dir) {
                            if let Some(hit) = line_hits_mesh(&part.mesh, cam.eye_mm, dir) {
                                inner_hit = Some(hit);
                                if n_in == 0 { n_in = 1; }
                                if n_out == 0 { n_out = 1; }
                                break;
                            }
                        }
                    }
                }
                if n_in == 0 || n_out == 0 {
                    return Ok(None);
                }
                Ok(Some(PreparedCutter {
                    closed: false,
                    planar_cut: false,
                    plane_w: 0.0,
                    is_text: false,
                    sp: proj_sp,
                    plane: pl,
                    sketch_expr: String::new(),
                    persp_loft: Some((sk_far, sk_near, d_ref, d_far)),
                    poly_2d,
                    w_lo: 0.0,
                    h_total,
                    inner_hit,
                }))
            } else {
                // Orthographic (or perspective fallback when eye is inside/behind target):
                // project orthogonally onto the camera plane and extrude along `normal = -fwd`.
                let origin = [
                    (tb.min[0] + tb.max[0]) * 0.5,
                    (tb.min[1] + tb.max[1]) * 0.5,
                    (tb.min[2] + tb.max[2]) * 0.5,
                ];
                let pl = SketchPlane { origin, u, v, normal: n };
                let has_h = handles.len() == points_3d.len();
                let mut proj_pts: Vec<[f64; 2]> = Vec::with_capacity(points_3d.len());
                let mut proj_h: Vec<[f64; 2]> = Vec::with_capacity(handles.len());
                for (i, &p3) in points_3d.iter().enumerate() {
                    let uvw = to_plane_uvw(&pl, p3);
                    let uv = [uvw[0], uvw[1]];
                    if proj_pts.last().is_none_or(|prev| (uv[0] - prev[0]).hypot(uv[1] - prev[1]) > 1e-4) {
                        proj_pts.push(uv);
                        if has_h {
                            proj_h.push(handles[i]);
                        }
                    }
                }
                let proj_len: f64 = proj_pts
                    .windows(2)
                    .map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]))
                    .sum();
                if proj_pts.len() < 2 || proj_len < 0.1 {
                    return Err("The cutting line is edge-on to the camera — orbit slightly to define a cutting plane.".into());
                }
                let (tu0, tu1, w0, w1) = bounds_in_plane(&tb, &pl);
                let span_w = (w1 - w0).abs();
                let pad_w = (span_w * 0.25).clamp(5.0, 50.0);
                let w_lo = w0 - pad_w;
                let h_total = (span_w + 2.0 * pad_w).max(2.0);
                let proj_sp = Spline {
                    name: sp.name.clone(),
                    points: proj_pts,
                    z: 0.0,
                    smooth,
                    closed: false,
                    handles: proj_h,
                    shape: None,
                    plane: Some(pl),
                    project: None,
                };
                let (sketch_expr, poly_2d) = open_slice_half_space(&proj_sp, (tu0, tu1))?;
                let mut n_in = 0usize;
                let mut n_out = 0usize;
                for &p in samples {
                    let uvw = to_plane_uvw(&pl, p);
                    if point_in_poly_2d([uvw[0], uvw[1]], &poly_2d) {
                        n_in += 1;
                    } else {
                        n_out += 1;
                    }
                }
                let mut inner_hit = None;
                if (n_in == 0 || n_out == 0) && !part.mesh.triangles.is_empty() {
                    let w_mid = 0.5 * (w0 + w1);
                    let step = (proj_sp.points.len() / 8).max(1);
                    for i in (0..proj_sp.points.len()).step_by(step) {
                        let orig = pl.to_plate(proj_sp.points[i], w_mid);
                        if let Some(hit) = line_hits_mesh(&part.mesh, orig, pl.normal) {
                            inner_hit = Some(hit);
                            if n_in == 0 { n_in = 1; }
                            if n_out == 0 { n_out = 1; }
                            break;
                        }
                    }
                }
                if n_in == 0 || n_out == 0 {
                    return Ok(None);
                }
                Ok(Some(PreparedCutter {
                    closed: false,
                    planar_cut: false,
                    plane_w: 0.0,
                    is_text: false,
                    sp: proj_sp,
                    plane: pl,
                    sketch_expr,
                    persp_loft: None,
                    poly_2d,
                    w_lo,
                    h_total,
                    inner_hit,
                }))
            }
        }
    }
}

/// Prepare one drawing object against `target_obj`/`part`. Returns `Ok(None)` when the drawing
/// object cleanly misses `part` (or completely swallows it without splitting).
fn prepare_cutter(
    sp: &Spline,
    target_obj: &str,
    part: &Part,
    samples: &[[f64; 3]],
    camera: Option<SliceCamera>,
) -> Result<Option<PreparedCutter>, String> {
    // Open cutting lines/curves without an explicit surface projection onto `target_obj` project
    // through `target_obj` using the active viewport camera (except when an orthographic camera is
    // already looking straight down the spline's own plane, where the native plane preserves exact
    // arcs/handles losslessly).
    if !sp.closed && sp.project.as_ref().is_none_or(|p| p.target != target_obj) {
        if let Some(cam) = camera {
            let ortho_aligned = cam.ortho
                && sp.spiral_height().abs() <= 1e-4
                && camera_basis(&cam)
                    .is_some_and(|(_, _, n, _)| dot3(n, sp.plane_frame().normal).abs() > 0.9999);
            if !ortho_aligned {
                return prepare_camera_open_cutter(sp, &cam, part, samples);
            }
        }
    }

    let (eff_sp, pl) = effective_cutter_spline(sp, target_obj);
    let (tu0, tu1, w0, w1) = bounds_in_plane(&part.bounds(), &pl);
    let (mesh_w0, mesh_w1) = mesh_w_span(part, &pl, (w0, w1));
    let plane_w = eff_sp.z;
    let span_w = (w1 - w0).abs();
    let pad_w = (span_w * 0.25).clamp(5.0, 50.0);
    let w_lo = w0 - pad_w;
    let h_total = (span_w + 2.0 * pad_w).max(2.0);
    let is_text = eff_sp.shape.as_deref().is_some_and(|s| parse_text_shape(s).is_some());

    let (sketch_expr, poly_2d) = if eff_sp.closed {
        closed_slice_sketch(&eff_sp)?
    } else {
        open_slice_half_space(&eff_sp, (tu0, tu1))?
    };

    // A positioned closed planar shape (e.g. a Rectangle, Circle, or Polygon raised or tilted in
    // 3D space) whose plane slices through the solid and covers the solid's cross-section on that
    // plane acts as a cutting plane, splitting the solid into its +normal and -normal halves.
    if eff_sp.closed && !is_text && sp.project.is_none() {
        let plane_cuts_solid = mesh_w0 < plane_w - 0.05 && mesh_w1 > plane_w + 0.05;
        if plane_cuts_solid {
            let cross_uv = plane_cross_section_uv(&part.mesh, &pl, plane_w);
            let covers_cross = !cross_uv.is_empty()
                && cross_uv.iter().all(|&uv| point_in_or_near_poly_2d(uv, &poly_2d, 0.15));
            let surrounds_all = !samples.is_empty()
                && samples.iter().all(|&p| {
                    let uvw = to_plane_uvw(&pl, p);
                    point_in_or_near_poly_2d([uvw[0], uvw[1]], &poly_2d, 0.15)
                });
            if covers_cross || surrounds_all {
                let span_uv = (tu1[0] - tu0[0]).hypot(tu1[1] - tu0[1]);
                let pad_uv = (span_uv * 0.5 + 15.0).max(20.0);
                let slab_sketch = planar_slab_sketch(
                    tu0[0] - pad_uv,
                    tu0[1] - pad_uv,
                    tu1[0] + pad_uv,
                    tu1[1] + pad_uv,
                );
                let slab_h = ((w1 - plane_w) + pad_w).max(2.0);
                return Ok(Some(PreparedCutter {
                    closed: true,
                    planar_cut: true,
                    plane_w,
                    is_text: false,
                    sp: eff_sp,
                    plane: pl,
                    sketch_expr: slab_sketch,
                    persp_loft: None,
                    poly_2d,
                    w_lo: plane_w,
                    h_total: slab_h,
                    inner_hit: None,
                }));
            }
        }
    }

    let mut n_in = 0usize;
    let mut n_out = 0usize;
    for &p in samples {
        let uvw = to_plane_uvw(&pl, p);
        if point_in_poly_2d([uvw[0], uvw[1]], &poly_2d) {
            n_in += 1;
        } else {
            n_out += 1;
        }
    }

    // A small closed shape (or curved open notch) inside a coarse flat face (e.g. an 8-vertex box)
    // may contain zero mesh vertices even though it cuts right through the face. Probe the mesh
    // along `pl.normal` at interior / curve points to catch that case cleanly.
    let mut inner_hit = None;
    if (n_in == 0 || n_out == 0) && !part.mesh.triangles.is_empty() {
        let mesh = &part.mesh;
        let w_mid = 0.5 * (w0 + w1);
        let probe_2d = |uv: [f64; 2]| -> Option<[f64; 3]> {
            let orig = pl.to_plate(uv, w_mid);
            line_hits_mesh(mesh, orig, pl.normal)
        };
        if eff_sp.closed && n_in == 0 && n_out > 0 {
            let c = eff_sp.centre();
            let mut candidates = vec![c];
            let step = (poly_2d.len() / 8).max(1);
            for i in (0..poly_2d.len()).step_by(step) {
                candidates.push(poly_2d[i]);
                candidates.push([(poly_2d[i][0] + c[0]) * 0.5, (poly_2d[i][1] + c[1]) * 0.5]);
            }
            for uv in candidates {
                if let Some(hit) = probe_2d(uv) {
                    inner_hit = Some(hit);
                    n_in = 1;
                    break;
                }
            }
        } else if !eff_sp.closed {
            // Check points slightly on both sides of the open curve when target mesh is sparse.
            let step = (eff_sp.points.len() / 8).max(1);
            for i in (0..eff_sp.points.len()).step_by(step) {
                let p = eff_sp.points[i];
                if let Some(hit) = probe_2d(p) {
                    inner_hit = Some(hit);
                    if n_in == 0 { n_in = 1; }
                    if n_out == 0 { n_out = 1; }
                    break;
                }
            }
        }
    }

    if n_in == 0 || n_out == 0 {
        return Ok(None);
    }

    Ok(Some(PreparedCutter {
        closed: eff_sp.closed,
        planar_cut: false,
        plane_w,
        is_text,
        sp: eff_sp,
        plane: pl,
        sketch_expr,
        persp_loft: None,
        poly_2d,
        w_lo,
        h_total,
        inner_hit,
    }))
}

/// Emit one standalone Splash script computing `target` combined with `cutters` via `(cutter_idx,
/// keep_inside)` (`true` = `intersect`, `false` = `subtract`), centered at `origin_plate`.
#[allow(clippy::too_many_arguments)]
fn build_piece_script(
    target_obj: &str,
    label: &str,
    inlined: &crate::merge::InlinedOperand,
    frame: &[[f64; 4]; 3],
    origin_plate: [f64; 3],
    cutters: &[PreparedCutter],
    ops: &[(usize, bool)],
    use_brep: bool,
) -> String {
    let mut src = String::from(fab_model::program::EMPTY);
    src.push_str(&format!("{MARK} {target_obj} {label}\n"));
    if inlined.uses_sketch_helpers {
        src.push_str(SKETCH_HELPERS);
    }
    for hfn in &inlined.hoisted_fns {
        src.push_str(hfn);
    }
    src.push_str(&inlined.fn_code);

    let (at_t, rot_t, scale_t) = decompose_model_place(frame, origin_plate);
    let call = format!("{}()", inlined.fn_name);
    let t_placed = if use_brep {
        wrap_place(&call, at_t, rot_t, scale_t)
    } else {
        wrap_mesh_place(&call, at_t, rot_t, scale_t)
    };
    src.push_str(&format!("let base = {t_placed}\n"));

    let mut cur = "base".to_string();
    let intersect_verb = if use_brep { "m.brep.intersect" } else { "m.intersect" };
    let subtract_verb = if use_brep { "m.brep.subtract" } else { "m.subtract" };
    for (step_idx, &(cutter_idx, keep_inside)) in ops.iter().enumerate() {
        let cname = format!("cutter_{}", step_idx + 1);
        let cexpr = cutters[cutter_idx].body_expr(origin_plate, use_brep);
        src.push_str(&format!("let {cname} = {cexpr}\n"));
        let next = if step_idx + 1 == ops.len() {
            "slice".to_string()
        } else {
            format!("step_{}", step_idx + 1)
        };
        let verb = if keep_inside { intersect_verb } else { subtract_verb };
        src.push_str(&format!("let {next} = {verb}({cur}, {cname})\n"));
        cur = next;
    }
    src.push_str(&format!("object({cur}, name: \"slice\")\n"));
    src
}

/// Build one atomic undoable [`SlicePlan`] slicing `targets` with `splines`, replacing each
/// sliced target with its separate independent pieces (`slice1`, `slice2`, ...) positioned in place.
/// When `camera` is `Some`, open cutting lines/curves project through targets using that camera.
pub fn slice_plan(
    c: &Compiled,
    ev: &Evaluated,
    splines: &[(String, String)],
    targets: &[String],
    camera: Option<SliceCamera>,
) -> Result<SlicePlan, String> {
    let mut unique_splines: Vec<(String, String)> = Vec::new();
    for pair in splines {
        if !unique_splines.contains(pair) {
            unique_splines.push(pair.clone());
        }
    }
    if unique_splines.is_empty() {
        return Err("Select a spline or drawing shape to slice with.".into());
    }
    if unique_splines.len() > 6 {
        return Err("Select up to 6 cutting shapes at once to slice.".into());
    }
    let mut unique_targets: Vec<String> = Vec::new();
    for t in targets {
        if !unique_targets.contains(t) {
            unique_targets.push(t.clone());
        }
    }
    if unique_targets.is_empty() {
        return Err("Select or click a 3D object to slice.".into());
    }

    // Resolve all cutting splines from the compiled model.
    let mut cutter_splines: Vec<((String, String), Spline)> = Vec::with_capacity(unique_splines.len());
    for (inst, name) in &unique_splines {
        let Some((_, sk, _)) = plate_edit::sketch_of(c, inst) else {
            return Err(format!("Sketch '{inst}' is no longer in the model."));
        };
        let Some(sp) = sk.spline(name).cloned() else {
            return Err(format!("Drawing object '{name}' is no longer in sketch '{inst}'."));
        };
        cutter_splines.push(((inst.clone(), name.clone()), sp));
    }
    let protected_splines: HashSet<(String, String)> = unique_splines.iter().cloned().collect();

    // Reserve free `sliceN` instance names across all pieces created in this transaction.
    let mut used_names: HashSet<String> = c.instances.iter().map(|i| i.name.clone()).collect();
    let mut used_files: HashSet<String> = c.instances.iter().map(|i| i.script.file.clone()).collect();
    for p in ev.plate.placed_parts() {
        used_names.insert(p.name.clone());
    }
    let mut alloc_slice_name = || -> (String, String) {
        let n = (1..)
            .map(|i| format!("slice{i}"))
            .find(|n| !used_names.contains(n) && !used_files.contains(&script_file(n)))
            .unwrap();
        let f = script_file(&n);
        used_names.insert(n.clone());
        used_files.insert(f.clone());
        (n, f)
    };

    let mut sketch_solids_to_drop: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut regular_to_drop: Vec<String> = Vec::new();
    let mut add_changes: Vec<Change> = Vec::new();
    let mut created: Vec<(String, String)> = Vec::new();
    let mut sliced_targets = 0usize;

    for target_obj in &unique_targets {
        let Some((target_inst, emitted)) = c.object(target_obj) else {
            return Err(format!("Selected object '{target_obj}' is no longer in the model."));
        };
        let Some(solid) = target_inst.script.program.solids.get(emitted.solid) else {
            return Err(format!("Selected object '{target_obj}' has no buildable solid."));
        };
        let Some(idx) = ev.plate.placed_parts().position(|p| p.object == *target_obj) else {
            return Err(format!("Selected object '{target_obj}' is not placed on the plate."));
        };
        let Some(frame) = ev.placed_frame(idx).copied() else {
            return Err(format!("Selected object '{target_obj}' has no transform frame."));
        };
        let Some(part) = ev.plate.placed_part(idx) else {
            return Err(format!("Selected object '{target_obj}' has no geometry."));
        };
        let color = target_inst
            .placed
            .iter()
            .find(|p| p.object == emitted.name)
            .and_then(|p| p.color.clone());
        let tb = part.bounds();
        let target_center = [
            round_mm((tb.min[0] + tb.max[0]) * 0.5),
            round_mm((tb.min[1] + tb.max[1]) * 0.5),
            round_mm((tb.min[2] + tb.max[2]) * 0.5),
        ];
        let samples = sample_part_points(part);

        let mut cutters = Vec::new();
        for (_, sp) in &cutter_splines {
            if let Some(prepared) = prepare_cutter(sp, target_obj, part, &samples, camera)? {
                cutters.push(prepared);
            }
        }
        if cutters.is_empty() {
            continue;
        }

        let any_text_cutter = cutters.iter().any(|ct| ct.is_text);
        let use_brep = !any_text_cutter
            && ev.engine(idx) == Engine::Exact
            && !source_uses_non_brep_ops(target_inst.script.source());
        let inlined = if use_brep {
            inline_brep_operand(target_inst, &solid.id, 1)?
        } else {
            inline_raw_operand(target_inst, &solid.id, 1)?
        };

        // Plan pieces as `(label, origin_plate, ops: Vec<(cutter_idx, keep_inside)>)`.
        let mut piece_specs: Vec<(String, [f64; 3], Vec<(usize, bool)>)> = Vec::new();
        if cutters.len() == 1 {
            let mut in_pts = Vec::new();
            let mut out_pts = Vec::new();
            for &p in &samples {
                if cutters[0].contains_3d(p) {
                    in_pts.push(p);
                } else {
                    out_pts.push(p);
                }
            }
            if in_pts.is_empty() {
                if let Some(hit) = cutters[0].inner_hit {
                    in_pts.push(hit);
                }
            }
            piece_specs.push(("a".into(), mean_point(&in_pts, target_center), vec![(0, true)]));
            piece_specs.push(("b".into(), mean_point(&out_pts, target_center), vec![(0, false)]));
        } else if cutters.iter().all(|ct| ct.closed && !ct.planar_cut) {
            // Multiple closed cookie-cutters: each inner cutout is a separate piece plus one outer body.
            let mut out_all = Vec::new();
            for (ci, ct) in cutters.iter().enumerate() {
                let mut in_pts: Vec<[f64; 3]> = samples.iter().copied().filter(|&p| ct.contains_3d(p)).collect();
                if in_pts.is_empty() {
                    if let Some(hit) = ct.inner_hit {
                        in_pts.push(hit);
                    }
                }
                piece_specs.push((format!("cut_{}", ci + 1), mean_point(&in_pts, target_center), vec![(ci, true)]));
            }
            for &p in &samples {
                if cutters.iter().all(|ct| !ct.contains_3d(p)) {
                    out_all.push(p);
                }
            }
            if !out_all.is_empty() {
                let ops: Vec<(usize, bool)> = (0..cutters.len()).map(|ci| (ci, false)).collect();
                piece_specs.push(("outer".into(), mean_point(&out_all, target_center), ops));
            }
        } else {
            // Multiple open (or mixed) cutters: emit only occupied sign-combination cells.
            let mut buckets: BTreeMap<u32, Vec<[f64; 3]>> = BTreeMap::new();
            for &p in &samples {
                let mut mask = 0u32;
                for (ci, ct) in cutters.iter().enumerate() {
                    if ct.contains_3d(p) {
                        mask |= 1u32 << ci;
                    }
                }
                buckets.entry(mask).or_default().push(p);
            }
            if buckets.len() < 2 {
                continue;
            }
            for (piece_idx, (mask, pts)) in buckets.into_iter().enumerate() {
                let ops: Vec<(usize, bool)> = (0..cutters.len())
                    .map(|ci| (ci, (mask & (1u32 << ci)) != 0))
                    .collect();
                piece_specs.push((format!("p{}", piece_idx + 1), mean_point(&pts, target_center), ops));
            }
        }

        if piece_specs.len() < 2 {
            continue;
        }
        sliced_targets += 1;

        // Mark original target for atomic removal.
        if plate_edit::sketch_of(c, &target_inst.name).is_some() {
            sketch_solids_to_drop
                .entry(target_inst.name.clone())
                .or_default()
                .insert(emitted.name.clone());
        } else {
            regular_to_drop.push(target_obj.clone());
        }

        for (label, origin_plate, ops) in piece_specs {
            let (inst_name, file_name) = alloc_slice_name();
            let src = build_piece_script(
                target_obj,
                &label,
                &inlined,
                &frame,
                origin_plate,
                &cutters,
                &ops,
                use_brep,
            );
            add_changes.push(Change::AddInstance {
                file: file_name,
                source: Some(src),
                name: Some(inst_name.clone()),
                at: Some([origin_plate[0], origin_plate[1]]),
            });
            let place = |arg| Change::Place {
                instance: inst_name.clone(),
                object: "slice".to_string(),
                arg,
            };
            add_changes.extend([
                place(PlaceArg::Drop(false)),
                place(PlaceArg::At(Some([origin_plate[0], origin_plate[1]]))),
                place(PlaceArg::Z(origin_plate[2])),
                place(PlaceArg::Rotate([0.0; 3])),
                place(PlaceArg::Scale([1.0; 3])),
            ]);
            if let Some(col) = color.clone() {
                add_changes.push(place(PlaceArg::Color(Some(col))));
            }
            created.push((inst_name, "slice".to_string()));
        }
    }

    if sliced_targets == 0 || created.is_empty() {
        return Err("The selected drawing object does not cross the 3D object — position it across the object to slice.".into());
    }

    // Remove replaced targets first, preserving all cutting splines cleanly.
    let mut changes = Vec::new();
    if !regular_to_drop.is_empty() {
        changes.extend(plate_edit::delete_edits(c, &regular_to_drop, false)?);
    }
    for (inst_name, drop_solids) in sketch_solids_to_drop {
        if let Some((file, mut sk, renew)) = plate_edit::sketch_of(c, &inst_name) {
            let old_sk = sk.clone();
            let mut dropped_splines: HashSet<String> = HashSet::new();
            for solid in &sk.solids {
                if drop_solids.contains(&solid.name) {
                    for sp in solid.make.splines() {
                        dropped_splines.insert(sp.to_string());
                    }
                }
            }
            sk.solids.retain(|s| !drop_solids.contains(&s.name));
            sk.tail = sk.filtered_tail(&sk.solids);
            let kept_splines: HashSet<String> = sk
                .solids
                .iter()
                .flat_map(|s| s.make.splines().into_iter().map(str::to_string))
                .collect();
            sk.splines.retain(|sp| {
                !dropped_splines.contains(&sp.name)
                    || kept_splines.contains(&sp.name)
                    || protected_splines.contains(&(inst_name.clone(), sp.name.clone()))
            });
            if sk.splines.is_empty() && sk.solids.is_empty() {
                changes.push(Change::RemoveInstance { instance: inst_name });
            } else {
                changes.extend(fab_model::sketch::changes_preserving_paint(
                    &c.strokes,
                    &inst_name,
                    &file,
                    false,
                    renew,
                    Some(&old_sk),
                    &sk,
                ));
                if let Some(inst) = c.instance(&inst_name) {
                    for (param_name, _) in &inst.params {
                        if drop_solids.iter().any(|solid| {
                            param_name == solid
                                || param_name
                                    .strip_prefix(solid.as_str())
                                    .is_some_and(|rest| rest.starts_with('_'))
                        }) {
                            changes.push(Change::Param {
                                instance: inst_name.clone(),
                                name: param_name.clone(),
                                value: None,
                            });
                        }
                    }
                }
            }
        }
    }
    changes.extend(add_changes);

    let summary = if sliced_targets == 1 {
        format!("Sliced into {} pieces", created.len())
    } else {
        format!("Sliced {sliced_targets} objects into {} pieces", created.len())
    };
    Ok(SlicePlan {
        changes,
        created,
        summary,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use fab::api::{ShapeKind, SketchShape};
    use fab_model::eval::Evaluator;
    use fab_model::sketch::{self, Make, Sketch, Solid};
    use fab_model::{FabModel, HistoryAction, Modelling};
    use fab_plate::machine::Machine;

    fn empty_model(mode: Modelling) -> (FabModel, Evaluator) {
        let model = FabModel::with_script(
            "seed",
            "seed.cad.splash",
            &format!("{}let s = m.box({{size: [10mm 10mm 10mm]}})\nobject(s)\n", fab_model::program::EMPTY),
        );
        let mut eval = Evaluator::new(Machine::dual_nozzle_350(), mode);
        let (_, _) = model.evaluate(&mut eval, None).unwrap();
        let mut m = model;
        let _ = m
            .apply(
                &mut eval,
                "clear",
                m.head(),
                &[Change::RemoveInstance { instance: "seed".into() }],
                None,
            )
            .unwrap();
        (m, eval)
    }

    fn apply(model: &mut FabModel, eval: &mut Evaluator, label: &str, changes: &[Change]) -> (Compiled, Evaluated) {
        let (_, update) = model
            .apply(eval, label, model.head(), changes, None)
            .unwrap_or_else(|e| panic!("{label} failed: {e}"));
        update.expect("apply publishes update")
    }

    fn mesh_volume_mm3(mesh: &PartMesh) -> f64 {
        let mut v = 0.0;
        for &[a, b, c] in &mesh.triangles {
            let pa = mesh.positions[a as usize];
            let pb = mesh.positions[b as usize];
            let pc = mesh.positions[c as usize];
            v += dot3(pa, cross3(pb, pc)) / 6.0;
        }
        v.abs()
    }

    #[test]
    fn slice_beveled_rounded_rect_with_open_spline_and_reslice_watertight_with_undo() {
        for mode in [Modelling::Exact, Modelling::Fast] {
            let (mut model, mut eval) = empty_model(mode);
            // Exact screenshot constellation: extruded & beveled rounded rectangle + open smooth
            // S-curve spline crossing right across it in the same sketch (`sketch1`).
            let rect_sh = SketchShape {
                kind: ShapeKind::Rect,
                center: [120.0, 120.0],
                size: [40.0, 60.0],
                corner: 6.0,
                sides: 0,
                turn: 0.0,
                height: 0.0,
            };
            let (rect_pts, rect_smooth) = rect_sh.outline();
            let mut sk = Sketch::default();
            sk.splines.push(Spline {
                name: "spline1".into(),
                points: rect_pts,
                z: 0.0,
                smooth: rect_smooth,
                closed: true,
                handles: Vec::new(),
                shape: Some(rect_sh.to_text()),
                plane: None,
                project: None,
            });
            sk.solids.push(Solid {
                name: "extrude1".into(),
                make: Make::Extrude {
                    of: "spline1".into(),
                    height: 20.0,
                    taper: [1.0, 1.0],
                    twist: 0.0,
                    top: 3.0,
                    bottom: 0.0,
                    top_chamfer: false,
                    bottom_chamfer: false,
                },
            });
            sk.splines.push(Spline {
                name: "spline2".into(),
                points: vec![[80.0, 120.0], [115.0, 126.0], [130.0, 108.0], [160.0, 110.0]],
                z: 0.0,
                smooth: true,
                closed: false,
                handles: Vec::new(),
                shape: None,
                plane: None,
                project: None,
            });
            let (c, ev) = apply(
                &mut model,
                &mut eval,
                "setup",
                &sketch::changes("sketch1", "sketch1.cad.splash", true, false, &sk),
            );
            let orig_obj = ev
                .plate
                .placed_parts()
                .find(|p| p.object.starts_with("sketch1/extrude1"))
                .expect("extrude1")
                .object
                .clone();
            let orig = ev.plate.placed_parts().find(|p| p.object == orig_obj).expect("extrude1");
            let orig_vol = mesh_volume_mm3(&orig.mesh);
            let orig_bb = orig.bounds();
            assert!(orig_vol > 30_000.0, "{mode:?}: original volume sane: {orig_vol}");

            // Slice extrude1 with open spline2.
            let plan = slice_plan(
                &c,
                &ev,
                &[("sketch1".into(), "spline2".into())],
                &[orig_obj.clone()],
                None,
            )
            .expect("open spline slice_plan succeeds");
            assert_eq!(plan.created.len(), 2, "{mode:?}: creates 2 separate pieces");

            let (c2, ev2) = apply(&mut model, &mut eval, "slice", &plan.changes);
            assert!(
                ev2.plate.placed_parts().all(|p| p.object != orig_obj),
                "{mode:?}: original extrude1 replaced"
            );
            // Cutting spline2 is preserved in sketch1.
            let (_, sk_after, _) = plate_edit::sketch_of(&c2, "sketch1").expect("sketch1 kept");
            assert!(sk_after.spline("spline2").is_some(), "{mode:?}: cutting spline2 preserved");

            let mut sum_vol = 0.0;
            let mut min_all = [f64::INFINITY; 3];
            let mut max_all = [f64::NEG_INFINITY; 3];
            for (inst, obj) in &plan.created {
                let id = format!("{inst}/{obj}");
                let p = ev2.plate.placed_parts().find(|p| p.object == id).expect("sliced piece");
                assert_eq!(p.mesh.open_edges(), 0, "{mode:?}: {id} must be watertight");
                let vol = mesh_volume_mm3(&p.mesh);
                assert!(vol > 5_000.0, "{mode:?}: {id} has substantial volume: {vol}");
                sum_vol += vol;
                let bb = p.bounds();
                for k in 0..3 {
                    min_all[k] = min_all[k].min(bb.min[k]);
                    max_all[k] = max_all[k].max(bb.max[k]);
                }
            }
            assert!(
                ((sum_vol - orig_vol) / orig_vol).abs() < 0.01,
                "{mode:?}: volumes conserved (orig={orig_vol:.1}, sum={sum_vol:.1})"
            );
            for k in 0..3 {
                assert!(
                    (min_all[k] - orig_bb.min[k]).abs() < 0.25 && (max_all[k] - orig_bb.max[k]).abs() < 0.25,
                    "{mode:?}: axis {k} bounds preserved: orig=({:?},{:?}) sliced=({:?},{:?})",
                    orig_bb.min, orig_bb.max, min_all, max_all
                );
            }

            // Recursive slice: slice piece 1 again with a vertical straight 2-point line!
            let mut sk2 = sk_after.clone();
            sk2.splines.push(Spline {
                name: "line3".into(),
                points: vec![[120.0, 80.0], [120.0, 160.0]],
                z: 0.0,
                smooth: false,
                closed: false,
                handles: Vec::new(),
                shape: None,
                plane: None,
                project: None,
            });
            let (c3, ev3) = apply(
                &mut model,
                &mut eval,
                "add-line",
                &sketch::changes("sketch1", "sketch1.cad.splash", false, false, &sk2),
            );
            let first_piece = format!("{}/{}", plan.created[0].0, plan.created[0].1);
            let plan2 = slice_plan(
                &c3,
                &ev3,
                &[("sketch1".into(), "line3".into())],
                &[first_piece.clone()],
                None,
            )
            .expect("re-slicing a sliced piece succeeds");
            assert_eq!(plan2.created.len(), 2);
            let (_, ev4) = apply(&mut model, &mut eval, "reslice", &plan2.changes);
            assert_eq!(ev4.plate.placed_parts().count(), 3, "{mode:?}: now 3 independent pieces on plate");
            for p in ev4.plate.placed_parts() {
                assert_eq!(p.mesh.open_edges(), 0, "{mode:?}: {} watertight after reslice", p.object);
            }

            // Undo reslice -> undo add-line -> undo slice -> restores original extrude1 cleanly!
            for _ in 0..3 {
                let h = model.head();
                model.history(&mut eval, h, HistoryAction::Undo, None).unwrap();
            }
            let (_, ev_undo) = model.evaluate(&mut eval, None).unwrap();
            assert!(
                ev_undo.plate.placed_parts().any(|p| p.object == orig_obj),
                "{mode:?}: undo restores original extrude1"
            );
            assert_eq!(ev_undo.plate.placed_parts().count(), 1, "{mode:?}: undo removes sliced pieces");
        }
    }

    #[test]
    fn slice_supports_line_arc_closed_circle_vertical_plane_and_multi_spline_cutters() {
        let (mut model, mut eval) = empty_model(Modelling::Exact);
        let box_src = format!(
            "{}let blk = m.brep.box({{size: [40mm, 20mm, 40mm] at: [0mm, 10mm, 0mm]}})\nobject(blk)\n",
            fab_model::program::EMPTY
        );
        let add_box = |name: &str, at: [f64; 2]| Change::AddInstance {
            file: format!("{name}.cad.splash"),
            source: Some(box_src.clone()),
            name: Some(name.into()),
            at: Some(at),
        };
        let circle_sh = SketchShape {
            kind: ShapeKind::Circle,
            center: [180.0, 100.0],
            size: [10.0, 0.0],
            corner: 0.0,
            sides: 0,
            turn: 0.0,
            height: 0.0,
        };
        let (c_pts, c_smooth) = circle_sh.outline();
        let arc_sh = SketchShape {
            kind: ShapeKind::Arc,
            center: [100.0, 175.0],
            size: [28.0, 120.0],
            corner: 0.0,
            sides: 0,
            turn: 30.0,
            height: 0.0,
        };
        let (a_pts, a_smooth) = arc_sh.outline();
        let front_plane = SketchPlane {
            origin: [180.0, 180.0, 0.0],
            u: [1.0, 0.0, 0.0],
            v: [0.0, 0.0, 1.0],
            normal: [0.0, -1.0, 0.0],
        };
        let mut sk = Sketch::default();
        // 1. Two crossing straight lines over b_multi at (100, 100).
        sk.splines.push(Spline {
            name: "cut_x".into(),
            points: vec![[70.0, 100.0], [130.0, 100.0]],
            z: 0.0, smooth: false, closed: false, handles: Vec::new(), shape: None, plane: None, project: None,
        });
        sk.splines.push(Spline {
            name: "cut_y".into(),
            points: vec![[100.0, 70.0], [100.0, 130.0]],
            z: 0.0, smooth: false, closed: false, handles: Vec::new(), shape: None, plane: None, project: None,
        });
        // 2. Closed circle centered inside b_circle at (180, 100).
        sk.splines.push(Spline {
            name: "cut_circle".into(),
            points: c_pts,
            z: 0.0, smooth: c_smooth, closed: true, handles: Vec::new(), shape: Some(circle_sh.to_text()), plane: None, project: None,
        });
        // 3. Open circular arc crossing b_arc at (100, 180).
        sk.splines.push(Spline {
            name: "cut_arc".into(),
            points: a_pts,
            z: 0.0, smooth: a_smooth, closed: false, handles: Vec::new(), shape: Some(arc_sh.to_text()), plane: None, project: None,
        });
        // 4. Open curved spline on vertical Front plane slicing b_vert at (180, 180) horizontally at Z ~ 10mm.
        sk.splines.push(Spline {
            name: "cut_front".into(),
            points: vec![[-30.0, 8.0], [0.0, 12.0], [30.0, 8.0]],
            z: 0.0, smooth: true, closed: false, handles: Vec::new(), shape: None, plane: Some(front_plane), project: None,
        });
        // 5. Miss spline far away.
        sk.splines.push(Spline {
            name: "cut_miss".into(),
            points: vec![[10.0, 10.0], [20.0, 10.0]],
            z: 0.0, smooth: false, closed: false, handles: Vec::new(), shape: None, plane: None, project: None,
        });

        let mut init_changes = vec![
            add_box("b_multi", [100.0, 100.0]),
            add_box("b_circle", [180.0, 100.0]),
            add_box("b_arc", [100.0, 180.0]),
            add_box("b_vert", [180.0, 180.0]),
        ];
        init_changes.extend(sketch::changes("sketch1", "sketch1.cad.splash", true, false, &sk));
        let (c, ev) = apply(&mut model, &mut eval, "setup", &init_changes);

        let expected_box_vol = 40.0 * 40.0 * 20.0;

        // A. Miss spline returns clean error.
        let err = slice_plan(&c, &ev, &[("sketch1".into(), "cut_miss".into())], &["b_multi/blk".into()], None)
            .expect_err("miss spline should refuse cleanly");
        assert!(err.contains("does not cross"), "helpful error: {err}");

        // B. 2 crossing lines dice b_multi into 4 watertight quarters conserving volume.
        let p_multi = slice_plan(
            &c,
            &ev,
            &[("sketch1".into(), "cut_x".into()), ("sketch1".into(), "cut_y".into())],
            &["b_multi/blk".into()],
            None,
        )
        .expect("2 crossing lines slice plan");
        assert_eq!(p_multi.created.len(), 4, "2 crossing lines produce 4 quarters");
        let (c, ev) = apply(&mut model, &mut eval, "slice-multi", &p_multi.changes);
        let vol_multi: f64 = p_multi.created.iter().map(|(i, o)| {
            let p = ev.plate.placed_parts().find(|p| p.object == format!("{i}/{o}")).unwrap();
            assert_eq!(p.mesh.open_edges(), 0, "quarter watertight");
            mesh_volume_mm3(&p.mesh)
        }).sum();
        assert!(((vol_multi - expected_box_vol) / expected_box_vol).abs() < 0.01, "4 quarters conserve volume: {vol_multi}");

        // C. Closed circle cookie-cuts b_circle into cylindrical core + outer body with through-hole.
        let p_circ = slice_plan(&c, &ev, &[("sketch1".into(), "cut_circle".into())], &["b_circle/blk".into()], None)
            .expect("closed circle slice plan");
        assert_eq!(p_circ.created.len(), 2);
        let (c, ev) = apply(&mut model, &mut eval, "slice-circle", &p_circ.changes);
        let vols_circ: Vec<f64> = p_circ.created.iter().map(|(i, o)| {
            let p = ev.plate.placed_parts().find(|p| p.object == format!("{i}/{o}")).unwrap();
            assert_eq!(p.mesh.open_edges(), 0, "circle piece watertight");
            mesh_volume_mm3(&p.mesh)
        }).collect();
        let expected_core = std::f64::consts::PI * 100.0 * 20.0;
        assert!((vols_circ[0] - expected_core).abs() / expected_core < 0.02, "core volume matches cylinder: {}", vols_circ[0]);
        assert!(((vols_circ[0] + vols_circ[1]) - expected_box_vol).abs() / expected_box_vol < 0.01, "circle cut conserves total volume");

        // D. Open circular arc slices b_arc into 2 watertight curved-interface pieces.
        let p_arc = slice_plan(&c, &ev, &[("sketch1".into(), "cut_arc".into())], &["b_arc/blk".into()], None)
            .expect("arc slice plan");
        assert_eq!(p_arc.created.len(), 2);
        let (c, ev) = apply(&mut model, &mut eval, "slice-arc", &p_arc.changes);
        let vol_arc: f64 = p_arc.created.iter().map(|(i, o)| {
            let p = ev.plate.placed_parts().find(|p| p.object == format!("{i}/{o}")).unwrap();
            assert_eq!(p.mesh.open_edges(), 0, "arc piece watertight");
            mesh_volume_mm3(&p.mesh)
        }).sum();
        assert!(((vol_arc - expected_box_vol) / expected_box_vol).abs() < 0.01, "arc cut conserves volume: {vol_arc}");

        // E. Vertical Front-plane spline slices b_vert horizontally into upper + lower watertight pieces.
        let p_vert = slice_plan(&c, &ev, &[("sketch1".into(), "cut_front".into())], &["b_vert/blk".into()], None)
            .expect("front-plane slice plan");
        assert_eq!(p_vert.created.len(), 2);
        let (_, ev) = apply(&mut model, &mut eval, "slice-vert", &p_vert.changes);
        let vol_vert: f64 = p_vert.created.iter().map(|(i, o)| {
            let p = ev.plate.placed_parts().find(|p| p.object == format!("{i}/{o}")).unwrap();
            assert_eq!(p.mesh.open_edges(), 0, "front-plane piece watertight");
            mesh_volume_mm3(&p.mesh)
        }).sum();
        assert!(((vol_vert - expected_box_vol) / expected_box_vol).abs() < 0.01, "front-plane cut conserves volume: {vol_vert}");
    }

    #[test]
    fn slice_with_positioned_horizontal_tilted_and_multi_cutting_planes() {
        let (mut model, mut eval) = empty_model(Modelling::Exact);
        // 40 x 40 x 30 mm box (X/Y: ±20 mm, Z: 0..30 mm).
        let box_src = format!(
            "{}let blk = m.brep.box({{size: [40mm, 30mm, 40mm] at: [0mm, 15mm, 0mm]}})\nobject(blk)\n",
            fab_model::program::EMPTY
        );
        let add_box = |name: &str, at: [f64; 2]| Change::AddInstance {
            file: format!("{name}.cad.splash"),
            source: Some(box_src.clone()),
            name: Some(name.into()),
            at: Some(at),
        };
        let mk_rect = |name: &str, cx: f64, cy: f64, w: f64, h: f64, z: f64, plane: Option<SketchPlane>| {
            let sh = SketchShape {
                kind: ShapeKind::Rect,
                center: [cx, cy],
                size: [w, h],
                corner: 0.0,
                sides: 4,
                turn: 0.0,
                height: 0.0,
            };
            let (pts, smooth) = sh.outline();
            Spline {
                name: name.into(),
                points: pts,
                z,
                smooth,
                closed: true,
                handles: Vec::new(),
                shape: Some(sh.to_text()),
                plane,
                project: None,
            }
        };

        let mut sk = Sketch::default();
        // 1. Oversized horizontal rectangle lifted to Z = 12 mm (splits b_horiz into 12mm + 18mm halves).
        sk.splines.push(mk_rect("cut_horiz", 100.0, 100.0, 80.0, 80.0, 12.0, None));
        // 2. Oversized rectangle tilted 45° around X centered at [180, 100, 15] AND shifted +2 mm along normal (z = 2.0).
        let s2 = std::f64::consts::FRAC_1_SQRT_2;
        let tilt_45 = SketchPlane {
            origin: [180.0, 100.0, 15.0],
            u: [1.0, 0.0, 0.0],
            v: [0.0, s2, s2],
            normal: [0.0, -s2, s2],
        };
        sk.splines.push(mk_rect("cut_tilt", 0.0, 0.0, 90.0, 90.0, 2.0, Some(tilt_45)));
        // 3. Smaller 40x40 rectangle tilted 45° across the top-front corner of b_corner at [100, 180].
        let corner_pl = SketchPlane {
            origin: [100.0, 190.0, 20.0],
            u: [1.0, 0.0, 0.0],
            v: [0.0, s2, -s2],
            normal: [0.0, s2, s2],
        };
        sk.splines.push(mk_rect("cut_corner", 0.0, 0.0, 50.0, 40.0, 0.0, Some(corner_pl)));
        // 4. Two crossing cutting planes (horizontal Z=15 + vertical YZ at X=180) dicing b_multi into 4 quarters.
        sk.splines.push(mk_rect("cut_m_horiz", 180.0, 180.0, 80.0, 80.0, 15.0, None));
        let vert_yz = SketchPlane {
            origin: [180.0, 180.0, 15.0],
            u: [0.0, 1.0, 0.0],
            v: [0.0, 0.0, 1.0],
            normal: [1.0, 0.0, 0.0],
        };
        sk.splines.push(mk_rect("cut_m_vert", 0.0, 0.0, 80.0, 80.0, 0.0, Some(vert_yz)));
        // 5. Oversized horizontal rectangle hovering above the solid at Z = 50 mm (must refuse cleanly).
        sk.splines.push(mk_rect("cut_above", 100.0, 100.0, 80.0, 80.0, 50.0, None));

        let mut init_changes = vec![
            add_box("b_horiz", [100.0, 100.0]),
            add_box("b_tilt", [180.0, 100.0]),
            add_box("b_corner", [100.0, 180.0]),
            add_box("b_multi", [180.0, 180.0]),
        ];
        init_changes.extend(sketch::changes("sketch1", "sketch1.cad.splash", true, false, &sk));
        let (c, ev) = apply(&mut model, &mut eval, "setup-planes", &init_changes);

        let expected_vol = 40.0 * 40.0 * 30.0;

        // A. Hovering plane above the solid refuses cleanly.
        let err = slice_plan(&c, &ev, &[("sketch1".into(), "cut_above".into())], &["b_horiz/blk".into()], None)
            .expect_err("plane above solid should refuse cleanly");
        assert!(err.contains("does not cross"), "helpful error: {err}");

        // B. Horizontal cutting plane at Z = 12 mm splits b_horiz into exact 12 mm + 18 mm slabs.
        let p_h = slice_plan(&c, &ev, &[("sketch1".into(), "cut_horiz".into())], &["b_horiz/blk".into()], None)
            .expect("horizontal cutting plane slice");
        assert_eq!(p_h.created.len(), 2);
        let (c, ev) = apply(&mut model, &mut eval, "slice-horiz", &p_h.changes);
        let mut heights: Vec<f64> = Vec::new();
        let mut vol_h = 0.0;
        for (i, o) in &p_h.created {
            let p = ev.plate.placed_parts().find(|p| p.object == format!("{i}/{o}")).unwrap();
            assert_eq!(p.mesh.open_edges(), 0, "horizontal slab watertight");
            let bb = p.bounds();
            heights.push(bb.max[2] - bb.min[2]);
            vol_h += mesh_volume_mm3(&p.mesh);
        }
        heights.sort_by(|a, b| a.total_cmp(b));
        assert!((heights[0] - 12.0).abs() < 0.1 && (heights[1] - 18.0).abs() < 0.1, "slab heights 12 & 18 mm: {heights:?}");
        assert!(((vol_h - expected_vol) / expected_vol).abs() < 0.01, "horizontal plane conserves volume: {vol_h}");

        // C. Tilted 45° plane shifted +2 mm along normal splits b_tilt into 2 watertight angled wedges.
        let p_t = slice_plan(&c, &ev, &[("sketch1".into(), "cut_tilt".into())], &["b_tilt/blk".into()], None)
            .expect("tilted cutting plane slice");
        assert_eq!(p_t.created.len(), 2);
        let (c, ev) = apply(&mut model, &mut eval, "slice-tilt", &p_t.changes);
        let vols_t: Vec<f64> = p_t.created.iter().map(|(i, o)| {
            let p = ev.plate.placed_parts().find(|p| p.object == format!("{i}/{o}")).unwrap();
            assert_eq!(p.mesh.open_edges(), 0, "tilted wedge watertight");
            mesh_volume_mm3(&p.mesh)
        }).collect();
        // Because plane was shifted +2mm along normal, one wedge is strictly smaller than the other.
        assert!((vols_t[0] - vols_t[1]).abs() > 1_000.0, "normal offset shifts cut plane asymmetrically: {vols_t:?}");
        assert!(((vols_t[0] + vols_t[1] - expected_vol) / expected_vol).abs() < 0.01, "tilted plane conserves volume: {vols_t:?}");

        // D. Corner cutting plane slices off a 45° corner wedge cleanly.
        let p_c = slice_plan(&c, &ev, &[("sketch1".into(), "cut_corner".into())], &["b_corner/blk".into()], None)
            .expect("corner cutting plane slice");
        assert_eq!(p_c.created.len(), 2);
        let (c, ev) = apply(&mut model, &mut eval, "slice-corner", &p_c.changes);
        let vols_c: Vec<f64> = p_c.created.iter().map(|(i, o)| {
            let p = ev.plate.placed_parts().find(|p| p.object == format!("{i}/{o}")).unwrap();
            assert_eq!(p.mesh.open_edges(), 0, "corner piece watertight");
            mesh_volume_mm3(&p.mesh)
        }).collect();
        let small = vols_c[0].min(vols_c[1]);
        // Corner triangle: plane y + z = 210 across corner (200, 30) gives legs 20 x 20 mm along Y/Z,
        // length 40 mm along X => 0.5 * 20 * 20 * 40 = 8000 mm³.
        assert!((small - 8000.0).abs() < 50.0, "corner wedge matches exact ~8000 mm³ volume: {vols_c:?}");
        assert!(((vols_c[0] + vols_c[1] - expected_vol) / expected_vol).abs() < 0.01, "corner cut conserves volume: {vols_c:?}");

        // E. Two orthogonal cutting planes dice b_multi into 4 watertight quarters.
        let p_m = slice_plan(
            &c,
            &ev,
            &[("sketch1".into(), "cut_m_horiz".into()), ("sketch1".into(), "cut_m_vert".into())],
            &["b_multi/blk".into()],
            None,
        )
        .expect("multi-plane slice");
        assert_eq!(p_m.created.len(), 4, "2 orthogonal cutting planes produce 4 quarters");
        let (_, ev) = apply(&mut model, &mut eval, "slice-multi-planes", &p_m.changes);
        let vol_m: f64 = p_m.created.iter().map(|(i, o)| {
            let p = ev.plate.placed_parts().find(|p| p.object == format!("{i}/{o}")).unwrap();
            assert_eq!(p.mesh.open_edges(), 0, "multi-plane quarter watertight");
            mesh_volume_mm3(&p.mesh)
        }).sum();
        assert!(((vol_m - expected_vol) / expected_vol).abs() < 0.01, "multi-plane cut conserves volume: {vol_m}");
    }

    fn make_cam(eye_mm: [f64; 3], target_mm: [f64; 3], ortho: bool) -> SliceCamera {
        let fwd = unit3([
            target_mm[0] - eye_mm[0],
            target_mm[1] - eye_mm[1],
            target_mm[2] - eye_mm[2],
        ])
        .unwrap();
        let world_up = if fwd[2].abs() > 0.99 { [0.0, 1.0, 0.0] } else { [0.0, 0.0, 1.0] };
        let right = unit3(cross3(fwd, world_up)).unwrap();
        let up = unit3(cross3(right, fwd)).unwrap();
        SliceCamera { eye_mm, right, up, forward: fwd, ortho }
    }

    #[test]
    fn slice_open_lines_and_curves_use_camera_projection_ortho_and_perspective() {
        let (mut model, mut eval) = empty_model(Modelling::Exact);
        // 40 x 40 x 40 mm cubes (X/Y: ±20 mm, Z: 0..40 mm).
        let box_src = format!(
            "{}let blk = m.brep.box({{size: [40mm, 40mm, 40mm] at: [0mm, 20mm, 0mm]}})\nobject(blk)\n",
            fab_model::program::EMPTY
        );
        let add_box = |name: &str, at: [f64; 2]| Change::AddInstance {
            file: format!("{name}.cad.splash"),
            source: Some(box_src.clone()),
            name: Some(name.into()),
            at: Some(at),
        };
        let circle_sh = SketchShape {
            kind: ShapeKind::Circle,
            center: [260.0, 180.0],
            size: [10.0, 0.0],
            corner: 0.0,
            sides: 0,
            turn: 0.0,
            height: 0.0,
        };
        let (c_pts, c_smooth) = circle_sh.outline();

        let mut sk = Sketch::default();
        // 1. Horizontal straight line floating in front of b_persp_line (at Y = 60, Z = 40; box is Y in 80..120).
        // Under floor-normal projection (vertical Z), this line misses the box completely!
        // Under perspective camera from eye = [100, -100, 120], ray passes through [100, 60, 40] -> slope dz/dy = -0.5,
        // slicing the box obliquely from (y=80, z=30) to (y=120, z=10) into exact equal 32,000 mm³ halves!
        sk.splines.push(Spline {
            name: "line_front".into(),
            points: vec![[60.0, 60.0], [140.0, 60.0]],
            z: 40.0,
            smooth: false,
            closed: false,
            handles: Vec::new(),
            shape: None,
            plane: None,
            project: None,
        });
        // 2. Straight line for oblique orthographic cut across b_ortho_line at [180, 100].
        sk.splines.push(Spline {
            name: "line_ortho".into(),
            points: vec![[140.0, 60.0], [220.0, 60.0]],
            z: 40.0,
            smooth: false,
            closed: false,
            handles: Vec::new(),
            shape: None,
            plane: None,
            project: None,
        });
        // 3. Sharp V-shaped polyline on Front plane (Y = 60, in front of b_persp_poly at [100, 180]).
        // Perspective rays from eye = [100, 0, 20] through Y = 60 (d = 60) fan out 3x at Y = 180 (d = 180)!
        let front_poly = SketchPlane {
            origin: [100.0, 120.0, 20.0],
            u: [1.0, 0.0, 0.0],
            v: [0.0, 0.0, 1.0],
            normal: [0.0, -1.0, 0.0],
        };
        sk.splines.push(Spline {
            name: "poly_v".into(),
            points: vec![[-15.0, -5.0], [0.0, 4.0], [15.0, -5.0]],
            z: 0.0,
            smooth: false,
            closed: false,
            handles: Vec::new(),
            shape: None,
            plane: Some(front_poly),
            project: None,
        });
        // 4. Smooth open S-curve spline in front of b_persp_spline at [180, 180] (on vertical plane Y = 120).
        let front_sp = SketchPlane {
            origin: [180.0, 120.0, 20.0],
            u: [1.0, 0.0, 0.0],
            v: [0.0, 0.0, 1.0],
            normal: [0.0, -1.0, 0.0],
        };
        sk.splines.push(Spline {
            name: "spline_s".into(),
            points: vec![[-16.0, -4.0], [-5.0, 5.0], [5.0, -5.0], [16.0, 4.0]],
            z: 0.0,
            smooth: true,
            closed: false,
            handles: Vec::new(),
            shape: None,
            plane: Some(front_sp),
            project: None,
        });
        // 5. Edge-on straight line running along Y from [260, 60, 20] to [260, 140, 20].
        sk.splines.push(Spline {
            name: "line_edge_on".into(),
            points: vec![[260.0, 60.0], [260.0, 140.0]],
            z: 20.0,
            smooth: false,
            closed: false,
            handles: Vec::new(),
            shape: None,
            plane: None,
            project: None,
        });
        // 6. Closed circle on floor beneath b_closed at [260, 180] — must stay vertical even under oblique camera!
        sk.splines.push(Spline {
            name: "closed_circle".into(),
            points: c_pts,
            z: 0.0,
            smooth: c_smooth,
            closed: true,
            handles: Vec::new(),
            shape: Some(circle_sh.to_text()),
            plane: None,
            project: None,
        });

        let mut init_changes = vec![
            add_box("b_persp_line", [100.0, 100.0]),
            add_box("b_ortho_line", [180.0, 100.0]),
            add_box("b_persp_poly", [100.0, 180.0]),
            add_box("b_persp_spline", [180.0, 180.0]),
            add_box("b_edge_on", [260.0, 100.0]),
            add_box("b_closed", [260.0, 180.0]),
        ];
        init_changes.extend(sketch::changes("sketch1", "sketch1.cad.splash", true, false, &sk));
        let (c, ev) = apply(&mut model, &mut eval, "setup-cam", &init_changes);

        let expected_vol = 40.0 * 40.0 * 40.0;

        // A. Perspective straight line: cuts obliquely through [100, 100, 20] along plane z = 40 - 0.5*(y - 60)
        //    (whereas without camera it completely misses the box!).
        assert!(
            slice_plan(&c, &ev, &[("sketch1".into(), "line_front".into())], &["b_persp_line/blk".into()], None).is_err(),
            "without camera, floor-normal projection of line_front misses b_persp_line"
        );
        let cam_persp = make_cam([100.0, -100.0, 120.0], [100.0, 100.0, 20.0], false);
        let p_pl = slice_plan(
            &c,
            &ev,
            &[("sketch1".into(), "line_front".into())],
            &["b_persp_line/blk".into()],
            Some(cam_persp),
        )
        .expect("perspective camera projection cuts b_persp_line");
        assert_eq!(p_pl.created.len(), 2);
        let (c, ev) = apply(&mut model, &mut eval, "slice-persp-line", &p_pl.changes);
        let mut vols_pl = Vec::new();
        for (i, o) in &p_pl.created {
            let p = ev.plate.placed_parts().find(|p| p.object == format!("{i}/{o}")).unwrap();
            assert_eq!(p.mesh.open_edges(), 0, "perspective line piece watertight");
            vols_pl.push(mesh_volume_mm3(&p.mesh));
            // Verify cut geometry reaches exact diagonal endpoints (y=80, z=30) and (y=120, z=10):
            let has_front_cut = p.mesh.positions.iter().any(|q| (q[1] - 80.0).abs() < 0.2 && (q[2] - 30.0).abs() < 0.2);
            let has_back_cut = p.mesh.positions.iter().any(|q| (q[1] - 120.0).abs() < 0.2 && (q[2] - 10.0).abs() < 0.2);
            assert!(has_front_cut && has_back_cut, "cut plane matches exact perspective plane z=40-0.5*(y-60)");
        }
        assert!((vols_pl[0] - 32_000.0).abs() < 150.0 && (vols_pl[1] - 32_000.0).abs() < 150.0, "exact half volumes: {vols_pl:?}");

        // B. Orthographic oblique straight line: camera forward = normalize([0, 200, -100]) -> slope -0.5,
        //    identical diagonal cut on b_ortho_line.
        let cam_ortho = make_cam([180.0, -100.0, 120.0], [180.0, 100.0, 20.0], true);
        let p_ol = slice_plan(
            &c,
            &ev,
            &[("sketch1".into(), "line_ortho".into())],
            &["b_ortho_line/blk".into()],
            Some(cam_ortho),
        )
        .expect("orthographic camera projection cuts b_ortho_line");
        assert_eq!(p_ol.created.len(), 2);
        let (c, ev) = apply(&mut model, &mut eval, "slice-ortho-line", &p_ol.changes);
        let vol_ol: f64 = p_ol.created.iter().map(|(i, o)| {
            let p = ev.plate.placed_parts().find(|p| p.object == format!("{i}/{o}")).unwrap();
            assert_eq!(p.mesh.open_edges(), 0, "ortho line piece watertight");
            mesh_volume_mm3(&p.mesh)
        }).sum();
        assert!(((vol_ol - expected_vol) / expected_vol).abs() < 0.01, "ortho cut conserves volume: {vol_ol}");

        // C. Perspective V-polyline: camera at [100, 0, 20] looking along +Y through front_poly (Y=120, d=120)
        //    at b_persp_poly (Y=160..200, d=160..200). Peak of V is at Z = 24 at Y = 120 (dz/dy = +4/120 = 1/30),
        //    so at front face Y=160 it must cut at Z = 20 + 4*(160/120) = 25.33 mm and at back face Y=200
        //    at Z = 20 + 4*(200/120) = 26.67 mm (true perspective divergence, NOT flat Z=24!).
        let cam_poly = make_cam([100.0, 0.0, 20.0], [100.0, 180.0, 20.0], false);
        let p_poly = slice_plan(
            &c,
            &ev,
            &[("sketch1".into(), "poly_v".into())],
            &["b_persp_poly/blk".into()],
            Some(cam_poly),
        )
        .expect("perspective V-polyline loft cut succeeds");
        assert_eq!(p_poly.created.len(), 2);
        let (c, ev) = apply(&mut model, &mut eval, "slice-persp-poly", &p_poly.changes);
        let mut vol_poly = 0.0;
        for (i, o) in &p_poly.created {
            let p = ev.plate.placed_parts().find(|p| p.object == format!("{i}/{o}")).unwrap();
            assert_eq!(p.mesh.open_edges(), 0, "perspective V-polyline piece watertight");
            vol_poly += mesh_volume_mm3(&p.mesh);
            let front_peak = p.mesh.positions.iter().any(|q| (q[0] - 100.0).abs() < 0.3 && (q[1] - 160.0).abs() < 0.3 && (q[2] - 25.333).abs() < 0.3);
            let back_peak = p.mesh.positions.iter().any(|q| (q[0] - 100.0).abs() < 0.3 && (q[1] - 200.0).abs() < 0.3 && (q[2] - 26.667).abs() < 0.3);
            assert!(front_peak && back_peak, "V-polyline cut diverges accurately with perspective rays");
        }
        assert!(((vol_poly - expected_vol) / expected_vol).abs() < 0.01, "V-polyline conserves volume: {vol_poly}");

        // D. Perspective smooth S-curve spline: lofts smooth conical frustum cleanly watertight.
        let cam_sp = make_cam([180.0, 0.0, 20.0], [180.0, 180.0, 20.0], false);
        let p_sp = slice_plan(
            &c,
            &ev,
            &[("sketch1".into(), "spline_s".into())],
            &["b_persp_spline/blk".into()],
            Some(cam_sp),
        )
        .expect("perspective smooth spline loft cut succeeds");
        assert_eq!(p_sp.created.len(), 2);
        let (c, ev) = apply(&mut model, &mut eval, "slice-persp-spline", &p_sp.changes);
        let vol_sp: f64 = p_sp.created.iter().map(|(i, o)| {
            let p = ev.plate.placed_parts().find(|p| p.object == format!("{i}/{o}")).unwrap();
            assert_eq!(p.mesh.open_edges(), 0, "perspective smooth spline piece watertight");
            mesh_volume_mm3(&p.mesh)
        }).sum();
        assert!(((vol_sp - expected_vol) / expected_vol).abs() < 0.01, "smooth spline conserves volume: {vol_sp}");

        // E. Edge-on line (camera looking straight along the line) returns a clear error.
        let cam_edge_on = make_cam([260.0, -40.0, 20.0], [260.0, 100.0, 20.0], false);
        let err_edge = slice_plan(
            &c,
            &ev,
            &[("sketch1".into(), "line_edge_on".into())],
            &["b_edge_on/blk".into()],
            Some(cam_edge_on),
        )
        .expect_err("edge-on cutting line refuses cleanly");
        assert!(err_edge.contains("edge-on"), "helpful edge-on error: {err_edge}");

        // F. Closed circle on floor still cuts straight vertically even when given an oblique camera!
        let cam_oblique = make_cam([260.0, 20.0, 140.0], [260.0, 180.0, 20.0], false);
        let p_cl = slice_plan(
            &c,
            &ev,
            &[("sketch1".into(), "closed_circle".into())],
            &["b_closed/blk".into()],
            Some(cam_oblique),
        )
        .expect("closed circle cut succeeds under oblique camera");
        assert_eq!(p_cl.created.len(), 2);
        let (_, ev) = apply(&mut model, &mut eval, "slice-closed-oblique", &p_cl.changes);
        let core = ev.plate.placed_parts().find(|p| p.object == format!("{}/{}", p_cl.created[0].0, p_cl.created[0].1)).unwrap();
        assert_eq!(core.mesh.open_edges(), 0);
        let expected_cyl = std::f64::consts::PI * 100.0 * 40.0;
        let core_vol = mesh_volume_mm3(&core.mesh);
        assert!(
            (core_vol - expected_cyl).abs() / expected_cyl < 0.02,
            "closed circle stays vertical cylinder ({expected_cyl:.1}), got {core_vol:.1}"
        );
    }
}
