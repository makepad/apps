//! Project a 2D sketch spline or shape onto any 3D object (exact B-rep or irregular curved
//! SDF/mesh) and extrude a watertight conforming (or flat-capped) 3D solid directly off its
//! surface (`// Fab project:`).

use crate::merge::{
    decompose_model_place, inline_brep_operand, inline_raw_operand, wrap_place, SKETCH_HELPERS,
};
use crate::plate_edit;
use fab_model::eval::{Engine, Evaluated, PartField};
use fab_model::program::Compiled;
use fab_model::sketch::{
    curve_with_handles, has_custom_handles, vertex_handle, vertex_tangents, SketchPlane, Spline,
};
use fab_model::{script_file, Change, PlaceArg};
use fab_plate::{Bounds, Part, PartMesh};

/// Marker header identifying a projected-surface extrusion script.
pub const MARK: &str = "// Fab project:";

/// Atomic projected-extrusion plan: model changes plus the new `(instance, object)` to select.
#[derive(Clone, Debug)]
pub struct ProjectPlan {
    pub changes: Vec<Change>,
    pub instance: String,
    pub object_name: String,
    pub summary: String,
    /// Optional `(point_plate_mm, outward_normal_plate)` on the extruded cap face for automatic
    /// post-extrude cap selection.
    pub cap_plate: Option<([f64; 3], [f64; 3])>,
}

fn round_mm(v: f64) -> f64 {
    let r = (v * 1000.0).round() / 1000.0;
    if r.abs() < 1e-9 { 0.0 } else { r }
}

fn fmt_mm(v: f64) -> String {
    let v = round_mm(v);
    if v == 0.0 { "0mm".to_string() } else { format!("{v}mm") }
}

fn fmt_mm4(v: f64) -> String {
    let v = (v * 10000.0).round() / 10000.0;
    if v.abs() < 1e-12 { "0mm".to_string() } else { format!("{v}mm") }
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

/// Möller–Trumbore ray-triangle intersection collecting all positive hit distances `t` (mm).
fn raycast_mesh_all(mesh: &PartMesh, orig: [f64; 3], dir: [f64; 3]) -> Vec<f64> {
    let mut hits = Vec::new();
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
        if t > 1e-6 && t.is_finite() {
            hits.push(t);
        }
    }
    hits.sort_by(|a, b| a.total_cmp(b));
    // Collapse duplicate edge/vertex hits within 1e-3 mm.
    let mut clean: Vec<f64> = Vec::with_capacity(hits.len());
    for t in hits {
        if clean.last().is_none_or(|&prev| (t - prev).abs() > 1e-3) {
            clean.push(t);
        }
    }
    clean
}

/// Ray-AABB slab intersection returning `[t_enter, t_exit]` (mm, clamped to `>= 0`).
fn ray_aabb(orig: [f64; 3], dir: [f64; 3], bounds: &Bounds, pad: f64) -> Option<(f64, f64)> {
    let mut tmin = 0.0_f64;
    let mut tmax = f64::INFINITY;
    for k in 0..3 {
        let lo = bounds.min[k] - pad;
        let hi = bounds.max[k] + pad;
        if dir[k].abs() < 1e-12 {
            if orig[k] < lo || orig[k] > hi {
                return None;
            }
        } else {
            let inv = 1.0 / dir[k];
            let mut t0 = (lo - orig[k]) * inv;
            let mut t1 = (hi - orig[k]) * inv;
            if t0 > t1 {
                std::mem::swap(&mut t0, &mut t1);
            }
            tmin = tmin.max(t0);
            tmax = tmax.min(t1);
            if tmin > tmax {
                return None;
            }
        }
    }
    Some((tmin, tmax))
}

/// Sphere-trace a signed distance field in plate mm along `(orig, dir)` to find its front entry
/// (and optional first exit) distances `t`.
fn raycast_sdf_all<F: Fn(f64, f64, f64) -> f64>(
    sdf: &F,
    bounds: &Bounds,
    orig: [f64; 3],
    dir: [f64; 3],
) -> Vec<f64> {
    let Some((t_enter, t_exit)) = ray_aabb(orig, dir, bounds, 0.5) else {
        return Vec::new();
    };
    let span = (t_exit - t_enter).max(0.1);
    let step_min = (span / 120.0).clamp(0.15, 0.75);
    let eval_at = |t: f64| sdf(orig[0] + dir[0] * t, orig[1] + dir[1] * t, orig[2] + dir[2] * t);

    // 1. Find front entry (transition to d <= 0).
    let mut t = t_enter;
    let mut prev_t = t;
    let mut prev_d = eval_at(t);
    let mut t_front = None;
    for _ in 0..160 {
        let d = eval_at(t);
        if d <= 1e-3 {
            let hit = if prev_d > 0.0 && t > prev_t {
                let (mut a, mut b) = (prev_t, t);
                for _ in 0..12 {
                    let mid = 0.5 * (a + b);
                    if eval_at(mid) <= 0.0 { b = mid; } else { a = mid; }
                }
                0.5 * (a + b)
            } else {
                t
            };
            t_front = Some(hit);
            break;
        }
        prev_t = t;
        prev_d = d;
        t += (d * 0.85).max(step_min);
        if t > t_exit {
            break;
        }
    }
    let Some(tf) = t_front else {
        return Vec::new();
    };

    // 2. Find first exit (transition back to d > 0) for local wall-thickness measurement.
    let mut t_back = None;
    let mut t_in = tf + step_min;
    let mut p_t = tf;
    for _ in 0..160 {
        if t_in > t_exit {
            break;
        }
        let d = eval_at(t_in);
        if d > 0.0 {
            let (mut a, mut b) = (p_t, t_in);
            for _ in 0..12 {
                let mid = 0.5 * (a + b);
                if eval_at(mid) > 0.0 { b = mid; } else { a = mid; }
            }
            t_back = Some(0.5 * (a + b));
            break;
        }
        p_t = t_in;
        t_in += ((-d) * 0.85).max(step_min);
    }

    match t_back {
        Some(tb) if (tb - tf).abs() > 1e-3 => vec![tf, tb],
        _ => vec![tf],
    }
}

/// Depth range and local thickness along `outward` (`-dir`) measured by raycasting the spline's
/// perimeter + interior against `part` (triangle mesh or GPU SDF field).
struct SurfaceSpan {
    s_front_min: f64,
    s_front_max: f64,
    s_back_max: Option<f64>,
    min_thick: f64,
}

fn analyze_surface_span(
    part: &Part,
    field: Option<&PartField>,
    sp: &Spline,
    dir: [f64; 3],
    outward: [f64; 3],
) -> Option<SurfaceSpan> {
    let bounds = part.bounds();
    if bounds.is_empty() {
        return None;
    }
    let sdf_fn = if part.mesh.triangles.is_empty() {
        field.and_then(PartField::on_plate)
    } else {
        None
    };
    if part.mesh.triangles.is_empty() && sdf_fn.is_none() {
        return None;
    }
    let diag = (bounds.max[0] - bounds.min[0])
        .hypot(bounds.max[1] - bounds.min[1])
        .hypot(bounds.max[2] - bounds.min[2]);
    let mc = bounds.center();
    let sc = sp.point_3d(sp.centre(), 0.0);
    let back = diag
        + ((sc[0] - mc[0]).powi(2) + (sc[1] - mc[1]).powi(2) + (sc[2] - mc[2]).powi(2)).sqrt()
        + 100.0;

    // Sample perimeter + centre + midpoints between centre and perimeter so curved domes peaking
    // inside the shape are measured accurately too.
    let perim = curve_with_handles(&sp.points, &sp.handles, sp.smooth, true, 6);
    let c2 = sp.centre();
    let mut sample_pts: Vec<[f64; 2]> = Vec::with_capacity(perim.len() + 17);
    let stride = (perim.len() / 48).max(1);
    for (i, &p) in perim.iter().enumerate() {
        if i % stride == 0 {
            sample_pts.push(p);
        }
    }
    sample_pts.push(c2);
    let radial_stride = (perim.len() / 12).max(1);
    for (i, &p) in perim.iter().enumerate() {
        if i % radial_stride == 0 {
            sample_pts.push([c2[0] + (p[0] - c2[0]) * 0.5, c2[1] + (p[1] - c2[1]) * 0.5]);
        }
    }

    let mut s_front_min = f64::INFINITY;
    let mut s_front_max = f64::NEG_INFINITY;
    let mut s_back_max: Option<f64> = None;
    let mut min_thick = f64::INFINITY;
    let mut hit_rays = 0usize;

    for p2 in sample_pts {
        let p3 = sp.point_3d(p2, 0.0);
        let orig = [p3[0] - dir[0] * back, p3[1] - dir[1] * back, p3[2] - dir[2] * back];
        let hits = if !part.mesh.triangles.is_empty() {
            raycast_mesh_all(&part.mesh, orig, dir)
        } else if let Some(ref f) = sdf_fn {
            raycast_sdf_all(f, &bounds, orig, dir)
        } else {
            Vec::new()
        };
        if hits.is_empty() {
            continue;
        }
        hit_rays += 1;
        let t_front = hits[0];
        let hit_front = [
            orig[0] + dir[0] * t_front,
            orig[1] + dir[1] * t_front,
            orig[2] + dir[2] * t_front,
        ];
        let sf = dot3(hit_front, outward);
        s_front_min = s_front_min.min(sf);
        s_front_max = s_front_max.max(sf);

        if hits.len() >= 2 {
            let t_back = hits[1];
            let hit_back = [
                orig[0] + dir[0] * t_back,
                orig[1] + dir[1] * t_back,
                orig[2] + dir[2] * t_back,
            ];
            let sb = dot3(hit_back, outward);
            s_back_max = Some(s_back_max.map_or(sb, |cur| cur.max(sb)));
            let thick = (sf - sb).abs();
            if thick > 1e-3 {
                min_thick = min_thick.min(thick);
            }
        }
    }
    if hit_rays == 0 || !s_front_min.is_finite() || !s_front_max.is_finite() {
        return None;
    }
    let min_thick = if min_thick.is_finite() { min_thick } else { diag.max(10.0) };
    Some(SurfaceSpan { s_front_min, s_front_max, s_back_max, min_thick })
}

fn fmt_pts(points: &[[f64; 2]]) -> String {
    points
        .iter()
        .map(|p| format!("[{}, {}]", fmt_mm(p[0]), fmt_mm(p[1])))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Emit exact Splash 2D sketch geometry (`Circle`, filleted `Polygon`, `Path{CubicTo/LineTo}`,
/// `Path{SplineTo}`, or `Polygon`) for `sp` projected into prism frame `p_frame`.
fn spline_in_prism_frame(sp: &Spline, p_frame: SketchPlane) -> (String, SketchPlane) {
    let sp_pl = sp.plane_frame();
    let d_norm = dot3(sp_pl.normal, p_frame.normal);

    // 1. Exact analytical Circle / rounded Rect whenever the projection axis is perpendicular to
    //    the spline's plane (preserving true analytical cylinders and arcs with zero faceting!).
    if d_norm.abs() > 0.999 {
        let aligned_frame = if d_norm > 0.0 {
            sp_pl
        } else {
            SketchPlane {
                origin: sp_pl.origin,
                u: sp_pl.u,
                v: [-sp_pl.v[0], -sp_pl.v[1], -sp_pl.v[2]],
                normal: [-sp_pl.normal[0], -sp_pl.normal[1], -sp_pl.normal[2]],
            }
        };
        let flip_y = d_norm < 0.0;
        let map_pt = |p: [f64; 2]| if flip_y { [p[0], -p[1]] } else { p };

        if let Some(shape_text) = sp.shape.as_deref() {
            let mut words = shape_text.split_whitespace();
            if let Some(kind) = words.next() {
                let nums: Vec<f64> = words.filter_map(|w| w.parse().ok()).collect();
                if let [cx, cy, sx, sy, corner, _sides, turn] = nums[..] {
                    let at = map_pt([cx, cy]);
                    let circular = sy <= 1e-6 || (sx.abs() - sy.abs()).abs() <= 1e-4 * sx.abs().max(sy.abs()).max(1.0);
                    if kind == "circle" && sx.abs() > 1e-6 && circular {
                        return (
                            format!("Circle{{radius: {} at: [{}, {}]}}", fmt_mm(sx.abs()), fmt_mm(at[0]), fmt_mm(at[1])),
                            aligned_frame,
                        );
                    }
                    if kind == "rect" && corner > 1e-6 && sx.abs() > 1e-6 && sy.abs() > 1e-6 {
                        let (hw, hh) = (sx.abs() * 0.5, sy.abs() * 0.5);
                        let r = corner.min(hw).min(hh).min(hw.min(hh) * 0.999);
                        let eff_turn = if flip_y { -turn } else { turn };
                        let (sn, cs) = eff_turn.to_radians().sin_cos();
                        let corners = [[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]]
                            .map(|p| [at[0] + p[0] * cs - p[1] * sn, at[1] + p[0] * sn + p[1] * cs]);
                        return (
                            format!("Polygon{{points: [{}] fillet: {}}}", fmt_pts(&corners), fmt_mm(r)),
                            aligned_frame,
                        );
                    }
                }
            }
        }

        let pts_2d: Vec<[f64; 2]> = sp.points.iter().copied().map(map_pt).collect();
        let handles: Vec<[f64; 2]> = if flip_y {
            sp.handles.iter().map(|h| [-h[0], h[1]]).collect()
        } else {
            sp.handles.clone()
        };
        return (outline_from_pts(&pts_2d, &handles, sp.smooth), aligned_frame);
    }

    // 2. General oblique angle: orthogonally project spline vertices into `p_frame`.
    let pts_2d: Vec<[f64; 2]> = sp
        .points
        .iter()
        .map(|&p| p_frame.project_plate(sp.point_3d(p, 0.0)).0)
        .collect();
    (outline_from_pts(&pts_2d, &sp.handles, sp.smooth), p_frame)
}

fn outline_from_pts(points: &[[f64; 2]], handles: &[[f64; 2]], smooth: bool) -> String {
    let n = points.len();
    if n < 3 {
        return format!("Polygon{{points: [{}]}}", fmt_pts(points));
    }
    if has_custom_handles(handles, smooth) {
        let any_curve = (0..n).any(|i| {
            let h = vertex_handle(handles, i, smooth);
            h[1] > 1e-6 || h[0].abs() > 1e-4
        });
        if !any_curve {
            return format!("Polygon{{points: [{}]}}", fmt_pts(points));
        }
        let start_idx = (0..n).find(|&i| vertex_handle(handles, i, smooth)[1] < 0.999).unwrap_or(0);
        let tangents: Vec<([f64; 2], [f64; 2])> =
            (0..n).map(|i| vertex_tangents(points, handles, smooth, true, i)).collect();
        let mut segs = Vec::with_capacity(n);
        for step in 0..n {
            let i0 = (start_idx + step) % n;
            let i1 = (start_idx + step + 1) % n;
            let (p1, p2) = (points[i0], points[i1]);
            let h1 = vertex_handle(handles, i0, smooth);
            let h2 = vertex_handle(handles, i1, smooth);
            if h1[0].abs() < 1e-4 && h1[1] < 1e-4 && h2[0].abs() < 1e-4 && h2[1] < 1e-4 {
                segs.push(format!("LineTo{{to: [{}, {}]}}", fmt_mm(p2[0]), fmt_mm(p2[1])));
            } else {
                let m1 = tangents[i0].1;
                let m2 = tangents[i1].0;
                let c1 = [p1[0] + m1[0] / 3.0, p1[1] + m1[1] / 3.0];
                let c2 = [p2[0] - m2[0] / 3.0, p2[1] - m2[1] / 3.0];
                segs.push(format!(
                    "CubicTo{{c1: [{}, {}] c2: [{}, {}] to: [{}, {}]}}",
                    fmt_mm4(c1[0]), fmt_mm4(c1[1]), fmt_mm4(c2[0]), fmt_mm4(c2[1]), fmt_mm(p2[0]), fmt_mm(p2[1])
                ));
            }
        }
        return format!("Path{{from: {} segs: [{}]}}", fmt_pts(&[points[start_idx]]), segs.join(" "));
    }
    if smooth {
        let through: Vec<[f64; 2]> = points[1..].iter().copied().chain(std::iter::once(points[0])).collect();
        format!("Path{{from: {} segs: [SplineTo{{points: [{}]}}]}}", fmt_pts(&points[..1]), fmt_pts(&through))
    } else {
        format!("Polygon{{points: [{}]}}", fmt_pts(points))
    }
}

/// Format a Splash translation `[dx, dy, dz]` proportional to `proj_height * frac` along script-space
/// unit vector `sdir`.
fn fmt_shift_expr(sdir: [f64; 3], frac: f64) -> String {
    let comp = |c: f64| -> String {
        let k = c * frac;
        if k.abs() < 1e-6 {
            "0mm".to_string()
        } else if (k - 1.0).abs() < 1e-6 {
            "proj_height".to_string()
        } else if (k + 1.0).abs() < 1e-6 {
            "0mm - proj_height".to_string()
        } else {
            let r = (k * 1_000_000.0).round() / 1_000_000.0;
            format!("proj_height * {r}")
        }
    };
    format!("[{}, {}, {}]", comp(sdir[0]), comp(sdir[1]), comp(sdir[2]))
}

fn source_uses_non_brep_ops(src: &str) -> bool {
    const NON_BREP: &[&str] = &[
        "m.sdf(", "m.import(", "m.blend(", "m.carve(", "m.instance(", "m.bone(", "m.twist(",
        "m.bend(", "m.taper(", "m.displace(", "m.mesh(", "m.gyroid(", "m.voronoi(",
    ];
    NON_BREP.iter().any(|needle| src.contains(needle))
}

/// Build an atomic undoable [`ProjectPlan`] that extrudes a projected 2D spline (`instance`/`spline_name`)
/// off the curved or irregular surface of `target_obj` by `height` mm (`conformal: true` = uniform
/// surface-following emboss; `conformal: false` = flat planar top cap starting flush on the surface).
#[allow(clippy::too_many_arguments)]
pub fn project_extrude_plan(
    c: &Compiled,
    ev: &Evaluated,
    instance: &str,
    spline_name: &str,
    target_obj: &str,
    dir: [f64; 3],
    height: f64,
    conformal: bool,
) -> Result<ProjectPlan, String> {
    if !height.is_finite() || height.abs() < 0.1 {
        return Err("Projected extrusion height must be at least 0.1 mm.".into());
    }
    let is_cut = height < 0.0;
    let depth = height.abs();
    let dlen = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
    if !dlen.is_finite() || dlen < 1e-9 {
        return Err("Invalid projection direction.".into());
    }
    let dir = [dir[0] / dlen, dir[1] / dlen, dir[2] / dlen];
    let outward = [-dir[0], -dir[1], -dir[2]];

    let Some((_, sketch, _)) = plate_edit::sketch_of(c, instance) else {
        return Err(format!("Sketch '{instance}' is no longer in the model."));
    };
    let Some(sp) = sketch.spline(spline_name) else {
        return Err(format!("Spline '{spline_name}' is no longer in sketch '{instance}'."));
    };
    if !sp.closed || sp.points.len() < 3 {
        return Err("Projected extrusion requires a closed shape or spline.".into());
    }

    let Some((target_inst, emitted)) = c.object(target_obj) else {
        return Err(format!("Target object '{target_obj}' is no longer in the model."));
    };
    let Some(solid) = target_inst.script.program.solids.get(emitted.solid) else {
        return Err(format!("Target object '{target_obj}' has no buildable solid."));
    };
    let Some(idx) = ev.plate.placed_parts().position(|p| p.object == target_obj) else {
        return Err(format!("Target object '{target_obj}' is not placed on the plate."));
    };
    let Some(frame) = ev.placed_frame(idx).copied() else {
        return Err(format!("Target object '{target_obj}' has no transform frame."));
    };
    let Some(part) = ev.plate.placed_part(idx) else {
        return Err(format!("Target object '{target_obj}' has no geometry."));
    };

    let field = ev.fields.get(idx).and_then(Option::as_ref);
    let span = analyze_surface_span(part, field, sp, dir, outward)
        .ok_or_else(|| format!("Projected shape '{spline_name}' does not hit '{target_obj}'."))?;

    // Compute safe prism start depth `s_lo` inside the target without poking out the back wall.
    let sink = (span.min_thick * 0.35).clamp(0.5, 4.0);
    let mut s_lo = if is_cut {
        span.s_front_min - depth - if conformal { 5.0 } else { 0.0 }
    } else {
        span.s_front_min - sink
    };
    if !is_cut {
        if let Some(sb_max) = span.s_back_max {
            if sb_max < span.s_front_min - 0.15 {
                s_lo = s_lo.max(sb_max + 0.15);
            }
        }
    }
    let base_depth = (span.s_front_max - s_lo).max(0.5);

    let init_frame = SketchPlane::from_point_normal(sp.point_3d(sp.centre(), 0.0), outward);
    let (sketch_expr, p_frame) = spline_in_prism_frame(sp, init_frame);
    let origin_s = dot3(p_frame.origin, outward);
    let s_lo_rel = s_lo - origin_s;

    let use_brep = ev.engine(idx) == Engine::Exact && !source_uses_non_brep_ops(target_inst.script.source());
    let inlined = if use_brep {
        inline_brep_operand(target_inst, &solid.id, 1)?
    } else {
        inline_raw_operand(target_inst, &solid.id, 1)?
    };
    let (at_t, rot_t, scale_t) = decompose_model_place(&frame, [0.0, 0.0, 0.0]);
    let (at_p, rot_p) = p_frame.to_script_at_rotate();

    // Script-space outward unit direction: plate (ox, oy, oz) -> script (ox, oz, -oy).
    let sdir = [outward[0], outward[2], -outward[1]];
    let sdir_in = [-sdir[0], -sdir[1], -sdir[2]];
    let n_steps = if conformal && span.min_thick > 0.2 && depth > span.min_thick * 0.65 {
        let step = (span.min_thick * 0.6).max(0.5);
        (depth / step).ceil().clamp(2.0, 8.0) as usize
    } else {
        1
    };

    let taken = |n: &str| {
        c.instance(n).is_some()
            || c.instances.iter().any(|i| i.script.file == script_file(n))
            || ev.plate.placed_parts().any(|p| p.name == n)
    };
    let new_inst = (1..).map(|i| format!("proj{i}")).find(|n| !taken(n)).unwrap();
    let new_file = script_file(&new_inst);
    let obj_name = "projected".to_string();

    let mut src = String::from(fab_model::program::EMPTY);
    let mode_tag = if is_cut {
        if conformal { "cut-conformal" } else { "cut-flat" }
    } else if conformal {
        "conformal"
    } else {
        "flat"
    };
    src.push_str(&format!("{MARK} {mode_tag} {target_obj}\n"));
    if inlined.uses_sketch_helpers {
        src.push_str(SKETCH_HELPERS);
    }
    for hfn in &inlined.hoisted_fns {
        src.push_str(hfn);
    }
    src.push_str(&inlined.fn_code);
    src.push_str(&format!(
        "let proj_height = param({}, min: 0.2mm, max: 200mm, label: \"{}\", group: \"projected\")\n",
        fmt_mm(depth),
        if is_cut { "Depth" } else { "Height" }
    ));

    let fn_call = format!("{}()", inlined.fn_name);
    if use_brep {
        let t_placed = wrap_place(&fn_call, at_t, rot_t, scale_t);
        src.push_str(&format!("let t_base = {t_placed}\n"));
        if is_cut {
            let cut_h_expr = if conformal {
                format!("{} + proj_height", fmt_mm((span.s_front_max - span.s_front_min).max(0.5) + 10.0))
            } else {
                format!("{} + proj_height", fmt_mm(5.0))
            };
            let cut_lo_expr = if conformal {
                format!("{} - proj_height", fmt_mm(span.s_front_min - origin_s - 5.0))
            } else {
                format!("{} - proj_height", fmt_mm(span.s_front_max - origin_s))
            };
            src.push_str(&format!(
                "let p_local = m.brep.extrude({{sketch: {sketch_expr} plane: @xz height: {cut_h_expr} at: [0mm, {cut_lo_expr}, 0mm]}})\n"
            ));
            src.push_str(&format!(
                "let prism = {}\n",
                wrap_place("p_local", at_p, rot_p, [1.0, 1.0, 1.0])
            ));
            if conformal {
                if n_steps == 1 {
                    let shift = fmt_shift_expr(sdir_in, 1.0);
                    src.push_str(&format!("let t_in = m.brep.place(t_base, {{at: {shift}}})\n"));
                    src.push_str("let cutter = m.brep.subtract(prism, t_in)\n");
                } else {
                    for k in 1..=n_steps {
                        let frac = k as f64 / n_steps as f64;
                        let shift = fmt_shift_expr(sdir_in, frac);
                        src.push_str(&format!("let t_step_{k} = m.brep.place(t_base, {{at: {shift}}})\n"));
                    }
                    let mut acc = "t_step_1".to_string();
                    for k in 2..=n_steps {
                        src.push_str(&format!("let t_swept_{k} = m.brep.union({acc}, t_step_{k})\n"));
                        acc = format!("t_swept_{k}");
                    }
                    src.push_str(&format!("let cutter = m.brep.subtract(prism, {acc})\n"));
                }
                src.push_str(&format!("let {obj_name} = m.brep.subtract(t_base, cutter)\n"));
            } else {
                src.push_str(&format!("let {obj_name} = m.brep.subtract(t_base, prism)\n"));
            }
        } else {
            let p_h_expr = if conformal {
                format!("{} + proj_height", fmt_mm(base_depth + 5.0))
            } else {
                format!("{} + proj_height", fmt_mm(base_depth))
            };
            src.push_str(&format!(
                "let p_local = m.brep.extrude({{sketch: {sketch_expr} plane: @xz height: {p_h_expr} at: [0mm, {}, 0mm]}})\n",
                fmt_mm(s_lo_rel)
            ));
            src.push_str(&format!(
                "let prism = {}\n",
                wrap_place("p_local", at_p, rot_p, [1.0, 1.0, 1.0])
            ));
            if conformal {
                if n_steps == 1 {
                    let shift = fmt_shift_expr(sdir, 1.0);
                    src.push_str(&format!("let t_out = m.brep.place(t_base, {{at: {shift}}})\n"));
                    src.push_str("let clipped = m.brep.intersect(prism, t_out)\n");
                } else {
                    for k in 1..=n_steps {
                        let frac = k as f64 / n_steps as f64;
                        let shift = fmt_shift_expr(sdir, frac);
                        src.push_str(&format!("let t_step_{k} = m.brep.place(t_base, {{at: {shift}}})\n"));
                    }
                    let mut acc = "t_step_1".to_string();
                    for k in 2..=n_steps {
                        src.push_str(&format!("let t_swept_{k} = m.brep.union({acc}, t_step_{k})\n"));
                        acc = format!("t_swept_{k}");
                    }
                    src.push_str(&format!("let clipped = m.brep.intersect(prism, {acc})\n"));
                }
                src.push_str(&format!("let {obj_name} = m.brep.subtract(clipped, t_base)\n"));
            } else {
                src.push_str(&format!("let {obj_name} = m.brep.subtract(prism, t_base)\n"));
            }
        }
    } else {
        let t_placed = wrap_mesh_place(&fn_call, at_t, rot_t, scale_t);
        src.push_str(&format!("let t_base = {t_placed}\n"));
        if is_cut {
            let cut_h_expr = if conformal {
                format!("{} + proj_height", fmt_mm((span.s_front_max - span.s_front_min).max(0.5) + 10.0))
            } else {
                format!("{} + proj_height", fmt_mm(5.0))
            };
            let cut_lo_expr = if conformal {
                format!("{} - proj_height", fmt_mm(span.s_front_min - origin_s - 5.0))
            } else {
                format!("{} - proj_height", fmt_mm(span.s_front_max - origin_s))
            };
            src.push_str(&format!(
                "let p_local = m.extrude({{sketch: {sketch_expr} plane: @xz height: {cut_h_expr} at: [0mm, {cut_lo_expr}, 0mm]}})\n"
            ));
            src.push_str(&format!(
                "let prism = {}\n",
                wrap_mesh_place("p_local", at_p, rot_p, [1.0, 1.0, 1.0])
            ));
            if conformal {
                let shift = fmt_shift_expr(sdir_in, 1.0);
                src.push_str(&format!("let t_in = m.instance(t_base, [Place{{at: {shift}}}])\n"));
                src.push_str("let cutter = m.subtract(prism, t_in)\n");
                src.push_str(&format!("let {obj_name} = m.subtract(t_base, cutter)\n"));
            } else {
                src.push_str(&format!("let {obj_name} = m.subtract(t_base, prism)\n"));
            }
        } else {
            let p_h_expr = if conformal {
                format!("{} + proj_height", fmt_mm(base_depth + 5.0))
            } else {
                format!("{} + proj_height", fmt_mm(base_depth))
            };
            src.push_str(&format!(
                "let p_local = m.extrude({{sketch: {sketch_expr} plane: @xz height: {p_h_expr} at: [0mm, {}, 0mm]}})\n",
                fmt_mm(s_lo_rel)
            ));
            src.push_str(&format!(
                "let prism = {}\n",
                wrap_mesh_place("p_local", at_p, rot_p, [1.0, 1.0, 1.0])
            ));
            if conformal {
                if n_steps == 1 {
                    let shift = fmt_shift_expr(sdir, 1.0);
                    src.push_str(&format!("let t_out = m.instance(t_base, [Place{{at: {shift}}}])\n"));
                    src.push_str("let clipped = m.intersect(prism, t_out)\n");
                } else {
                    for k in 1..=n_steps {
                        let frac = k as f64 / n_steps as f64;
                        let shift = fmt_shift_expr(sdir, frac);
                        src.push_str(&format!("let t_step_{k} = m.instance(t_base, [Place{{at: {shift}}}])\n"));
                    }
                    let mut acc = "t_step_1".to_string();
                    for k in 2..=n_steps {
                        src.push_str(&format!("let t_swept_{k} = m.union({acc}, t_step_{k})\n"));
                        acc = format!("t_swept_{k}");
                    }
                    src.push_str(&format!("let clipped = m.intersect(prism, {acc})\n"));
                }
                src.push_str(&format!("let {obj_name} = m.subtract(clipped, t_base)\n"));
            } else {
                src.push_str(&format!("let {obj_name} = m.subtract(prism, t_base)\n"));
            }
        }
    }
    src.push_str(&format!("object({obj_name})\n"));

    let color = target_inst
        .placed
        .iter()
        .find(|p| p.object == emitted.name)
        .and_then(|p| p.color.clone());

    let mut changes = Vec::new();
    if is_cut {
        changes.extend(plate_edit::delete_edits(c, &[target_obj.to_string()], false)?);
    }
    changes.extend([
        Change::AddInstance {
            file: new_file,
            source: Some(src),
            name: Some(new_inst.clone()),
            at: Some([0.0, 0.0]),
        },
        Change::Place {
            instance: new_inst.clone(),
            object: obj_name.clone(),
            arg: PlaceArg::Drop(false),
        },
        Change::Place {
            instance: new_inst.clone(),
            object: obj_name.clone(),
            arg: PlaceArg::At(Some([0.0, 0.0])),
        },
        Change::Place {
            instance: new_inst.clone(),
            object: obj_name.clone(),
            arg: PlaceArg::Rotate([0.0; 3]),
        },
        Change::Place {
            instance: new_inst.clone(),
            object: obj_name.clone(),
            arg: PlaceArg::Scale([1.0; 3]),
        },
    ]);
    if let Some(col) = color {
        changes.push(Change::Place {
            instance: new_inst.clone(),
            object: obj_name.clone(),
            arg: PlaceArg::Color(Some(col)),
        });
    }

    let summary = if is_cut {
        format!(
            "Subtracted {} into {} ({}, {:.1} mm)",
            spline_name,
            part.name,
            if conformal { "conformal" } else { "flat" },
            depth
        )
    } else {
        format!(
            "Projected {} onto {} ({}, {:.1} mm)",
            spline_name,
            part.name,
            if conformal { "conformal" } else { "flat cap" },
            depth
        )
    };
    let cap_s = if conformal {
        0.5 * (span.s_front_min + span.s_front_max) + height
    } else {
        span.s_front_max + height
    };
    let cap_delta = cap_s - origin_s;
    let cap_pt = [
        p_frame.origin[0] + outward[0] * cap_delta,
        p_frame.origin[1] + outward[1] * cap_delta,
        p_frame.origin[2] + outward[2] * cap_delta,
    ];
    Ok(ProjectPlan {
        changes,
        instance: new_inst,
        object_name: obj_name,
        summary,
        cap_plate: Some((cap_pt, outward)),
    })
}

/// Sample a projected 2D sketch spline (`sp.project == Some(...)`) onto its target 3D object's
/// surface (`ev`) as plate-space `[x, y, z]` mm points suitable for `Make::Sweep`.
/// When `sp.closed` is true and the loop hits all the way around, repeats the first hit point at
/// the end so the B-rep sweep kernel produces a seamless closed periodic loop.
pub fn sample_projected_path_3d(ev: &Evaluated, sp: &Spline) -> Result<Vec<[f64; 3]>, String> {
    let Some(proj) = sp.project.as_ref() else {
        return Ok(Vec::new());
    };
    let dlen = (proj.dir[0] * proj.dir[0] + proj.dir[1] * proj.dir[1] + proj.dir[2] * proj.dir[2]).sqrt();
    if !dlen.is_finite() || dlen < 1e-9 {
        return Err("Projected rail has an invalid projection direction.".into());
    }
    let dir = [proj.dir[0] / dlen, proj.dir[1] / dlen, proj.dir[2] / dlen];
    let Some(idx) = ev.plate.placed_parts().position(|p| p.object == proj.target) else {
        return Err(format!("Projection target '{}' is no longer on the plate.", proj.target));
    };
    let Some(part) = ev.plate.placed_part(idx) else {
        return Err(format!("Projection target '{}' has no geometry.", proj.target));
    };
    let bounds = part.bounds();
    if bounds.is_empty() {
        return Err(format!("Projection target '{}' is empty.", proj.target));
    }

    // Straight 2-point line projection onto a triangle mesh: intersect the target solid with the
    // full plane spanned by the line and projection direction (e.g. a horizontal line projected onto
    // a cylinder creates a closed circle around the cylinder for sweeping).
    if !part.mesh.triangles.is_empty()
        && fab::tools::sketch::is_straight_line_projection(
            sp.closed,
            sp.shape.is_some(),
            false,
            &sp.points,
            &sp.handles,
            sp.smooth,
        )
    {
        let a = sp.point_3d(sp.points[0], 0.0);
        let b = sp.point_3d(sp.points[1], 0.0);
        if let Some((plane_orig, plane_nrm)) = fab::tools::sketch::line_projection_plane(a, b, dir) {
            let mut segs = Vec::new();
            for &[ia, ib, ic] in &part.mesh.triangles {
                let (Some(&va), Some(&vb), Some(&vc)) = (
                    part.mesh.positions.get(ia as usize),
                    part.mesh.positions.get(ib as usize),
                    part.mesh.positions.get(ic as usize),
                ) else {
                    continue;
                };
                if let Some(seg) = fab::tools::sketch::triangle_plane_segment(va, vb, vc, plane_orig, plane_nrm) {
                    segs.push(seg);
                }
            }
            let (loops, _) = fab::tools::sketch::plane_segments_to_loops(&segs);
            if let Some(loop_pts) = loops.into_iter().next() {
                if loop_pts.len() >= 2 {
                    let first = loop_pts[0];
                    let last = *loop_pts.last().unwrap();
                    let closed_loop = loop_pts.len() >= 3
                        && ((last[0] - first[0]).powi(2) + (last[1] - first[1]).powi(2) + (last[2] - first[2]).powi(2)).sqrt() < 0.15;
                    let mut out: Vec<[f64; 3]> = Vec::with_capacity(loop_pts.len());
                    for p in loop_pts {
                        let dup = out.last().is_some_and(|prev| {
                            ((p[0] - prev[0]).powi(2) + (p[1] - prev[1]).powi(2) + (p[2] - prev[2]).powi(2)).sqrt() < 0.15
                        });
                        if !dup {
                            out.push(p);
                        }
                    }
                    if closed_loop && out.len() >= 3 {
                        let l = *out.last().unwrap();
                        if ((l[0] - first[0]).powi(2) + (l[1] - first[1]).powi(2) + (l[2] - first[2]).powi(2)).sqrt() < 0.15 {
                            out.pop();
                        }
                        out.push(first);
                    }
                    if out.len() >= 2 {
                        return Ok(out);
                    }
                }
            }
        }
    }
    let field = ev.fields.get(idx).and_then(Option::as_ref);
    let sdf_fn = if part.mesh.triangles.is_empty() {
        field.and_then(PartField::on_plate)
    } else {
        None
    };
    if part.mesh.triangles.is_empty() && sdf_fn.is_none() {
        return Err(format!("Projection target '{}' has no raycastable surface.", proj.target));
    }
    let diag = (bounds.max[0] - bounds.min[0])
        .hypot(bounds.max[1] - bounds.min[1])
        .hypot(bounds.max[2] - bounds.min[2]);
    let mc = bounds.center();
    let sc = sp.point_3d(sp.centre(), 0.0);
    let back = diag
        + ((sc[0] - mc[0]).powi(2) + (sc[1] - mc[1]).powi(2) + (sc[2] - mc[2]).powi(2)).sqrt()
        + 100.0;

    let mut samples: Vec<[f64; 2]> = if sp.smooth || has_custom_handles(&sp.handles, sp.smooth) {
        let n = sp.points.len().max(1);
        let sub = if n >= 24 { 1 } else { (48 / n).clamp(4, 12) };
        let mut pts = curve_with_handles(&sp.points, &sp.handles, sp.smooth, sp.closed, sub);
        if sp.closed && pts.len() > 2 {
            pts.pop();
        }
        pts
    } else {
        let mut pts = sp.edges();
        if sp.closed && pts.len() > 2 {
            pts.pop();
        }
        pts
    };
    if samples.len() < 2 {
        return Err("Projected rail needs at least two points.".into());
    }

    let mut hit_pts: Vec<[f64; 3]> = Vec::with_capacity(samples.len() + 1);
    let mut all_hit = true;
    for p2 in samples.drain(..) {
        let p3 = sp.point_3d(p2, 0.0);
        let orig = [p3[0] - dir[0] * back, p3[1] - dir[1] * back, p3[2] - dir[2] * back];
        let hits = if !part.mesh.triangles.is_empty() {
            raycast_mesh_all(&part.mesh, orig, dir)
        } else if let Some(ref f) = sdf_fn {
            raycast_sdf_all(f, &bounds, orig, dir)
        } else {
            Vec::new()
        };
        if let Some(&t_front) = hits.first() {
            let hp = [
                orig[0] + dir[0] * t_front,
                orig[1] + dir[1] * t_front,
                orig[2] + dir[2] * t_front,
            ];
            let dup = hit_pts.last().is_some_and(|prev| {
                ((hp[0] - prev[0]).powi(2) + (hp[1] - prev[1]).powi(2) + (hp[2] - prev[2]).powi(2)).sqrt() < 0.15
            });
            if !dup {
                hit_pts.push(hp);
            }
        } else {
            all_hit = false;
        }
    }
    if hit_pts.len() < 2 {
        return Err(format!("Projected rail '{}' does not hit '{}'.", sp.name, part.name));
    }
    if sp.closed && all_hit && hit_pts.len() >= 3 {
        let first = hit_pts[0];
        if let Some(&last) = hit_pts.last() {
            let gap = ((last[0] - first[0]).powi(2) + (last[1] - first[1]).powi(2) + (last[2] - first[2]).powi(2)).sqrt();
            if gap < 0.15 && hit_pts.len() > 3 {
                hit_pts.pop();
            }
        }
        hit_pts.push(first);
    }
    Ok(hit_pts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fab::api::{ShapeKind, SketchShape};
    use fab_model::eval::Evaluator;
    use fab_model::sketch::{self, Sketch, SketchProject};
    use fab_model::{FabModel, HistoryAction, Modelling};
    use fab_plate::machine::Machine;

    fn empty_model() -> (FabModel, Evaluator) {
        let model = FabModel::with_script(
            "seed",
            "seed.cad.splash",
            &format!("{}let s = m.box({{size: [10mm 10mm 10mm]}})\nobject(s)\n", fab_model::program::EMPTY),
        );
        let mut eval = Evaluator::new(Machine::dual_nozzle_350(), Modelling::Exact);
        let (_, _) = model.evaluate(&mut eval, None).unwrap();
        let mut m = model;
        let _ = m.apply(
            &mut eval,
            "clear",
            m.head(),
            &[Change::RemoveInstance { instance: "seed".into() }],
            None,
        ).unwrap();
        (m, eval)
    }

    fn apply(model: &mut FabModel, eval: &mut Evaluator, label: &str, changes: &[Change]) -> (Compiled, Evaluated) {
        let (_, update) = model
            .apply(eval, label, model.head(), changes, None)
            .unwrap_or_else(|e| panic!("{label} failed: {e}"));
        update.expect("apply publishes update")
    }

    fn circle_spline(name: &str, cx: f64, cy: f64, r: f64, z: f64, plane: Option<SketchPlane>) -> Spline {
        let sh = SketchShape { kind: ShapeKind::Circle, center: [cx, cy], size: [r, 0.0], corner: 0.0, sides: 0, turn: 0.0, height: 0.0 };
        let (points, smooth) = sh.outline();
        Spline {
            name: name.into(),
            points,
            z,
            smooth,
            closed: true,
            handles: Vec::new(),
            shape: Some(sh.to_text()),
            plane,
            project: None,
        }
    }

    fn star_spline(name: &str, cx: f64, cy: f64, r_out: f64, r_in: f64, z: f64, plane: Option<SketchPlane>) -> Spline {
        let sh = SketchShape { kind: ShapeKind::Star, center: [cx, cy], size: [r_out, r_in], corner: 0.0, sides: 5, turn: 0.0, height: 0.0 };
        let (points, smooth) = sh.outline();
        Spline {
            name: name.into(),
            points,
            z,
            smooth,
            closed: true,
            handles: Vec::new(),
            shape: Some(sh.to_text()),
            plane,
            project: None,
        }
    }

    #[test]
    fn project_circle_and_star_onto_curved_brep_sphere_conformal_and_flat_cap() {
        let (mut model, mut eval) = empty_model();
        // Sphere of radius 25mm centered at plate (100, 100, 25): spans Z = 0..50mm.
        let sphere_src = format!(
            "{}let ball = m.brep.sphere({{radius: 25mm at: [0mm, 25mm, 0mm]}})\nobject(ball)\n",
            fab_model::program::EMPTY
        );
        let (_, _) = apply(
            &mut model,
            &mut eval,
            "add-sphere",
            &[Change::AddInstance {
                file: "sphere1.cad.splash".into(),
                source: Some(sphere_src),
                name: Some("sphere1".into()),
                at: Some([100.0, 100.0]),
            }],
        );
        let mut circ = circle_spline("spline1", 100.0, 100.0, 10.0, 60.0, None);
        circ.project = Some(SketchProject { target: "sphere1/ball".into(), dir: [0.0, 0.0, -1.0] });
        let mut star = star_spline("spline2", 0.0, 0.0, 10.0, 5.0, 0.0, Some(SketchPlane::from_point_normal([135.0, 100.0, 25.0], [1.0, 0.0, 0.0])));
        star.project = Some(SketchProject { target: "sphere1/ball".into(), dir: [-1.0, 0.0, 0.0] });
        let sk = Sketch { splines: vec![circ, star], solids: Vec::new(), tail: Vec::new() };
        let (c, ev) = apply(
            &mut model,
            &mut eval,
            "add-sketch",
            &sketch::changes("sketch1", "sketch1.cad.splash", true, false, &sk),
        );

        // 1. Conformal emboss (+5 mm) of circle on top dome of sphere: top reaches ~55mm, bottom hugs sphere at r=10 (~47.9mm).
        let plan_conf = project_extrude_plan(&c, &ev, "sketch1", "spline1", "sphere1/ball", [0.0, 0.0, -1.0], 5.0, true)
            .expect("conformal sphere plan");
        let head_before = model.head();
        let (c1, ev1) = apply(&mut model, &mut eval, "proj-conformal", &plan_conf.changes);
        assert!(ev1.warnings.is_empty(), "conformal B-rep projection must have zero warnings: {:?}", ev1.warnings);
        let p_conf = ev1.plate.placed_parts().find(|p| p.object == format!("{}/{}", plan_conf.instance, plan_conf.object_name)).unwrap();
        let b_conf = p_conf.bounds();
        assert!((b_conf.max[2] - 55.0).abs() < 0.25, "conformal top at sphere apex + 5mm = 55mm, got {:?}", b_conf);
        let expected_rim_z = 25.0 + (25.0_f64.powi(2) - 10.0_f64.powi(2)).sqrt(); // ~47.91 mm
        assert!((b_conf.min[2] - expected_rim_z).abs() < 0.4, "conformal bottom hugs sphere dome (~{expected_rim_z:.2}), got {:?}", b_conf);
        assert_eq!(p_conf.mesh.open_edges(), 0, "conformal sphere projection is watertight");
        assert!(p_conf.mesh.triangles.len() >= 40);

        // 2. Flat-cap extrusion (+6 mm) of star onto the +X curved side of the sphere!
        let plan_flat = project_extrude_plan(&c1, &ev1, "sketch1", "spline2", "sphere1/ball", [-1.0, 0.0, 0.0], 6.0, false)
            .expect("flat side sphere plan");
        let (_, ev2) = apply(&mut model, &mut eval, "proj-flat", &plan_flat.changes);
        assert!(ev2.warnings.is_empty(), "flat side B-rep projection must have zero warnings: {:?}", ev2.warnings);
        let p_flat = ev2.plate.placed_parts().find(|p| p.object == format!("{}/{}", plan_flat.instance, plan_flat.object_name)).unwrap();
        let b_flat = p_flat.bounds();
        assert!((b_flat.max[0] - 131.0).abs() < 0.35, "flat cap reaches sphere +X (125) + 6mm = 131mm, got {:?}", b_flat);
        assert!(b_flat.min[0] > 120.0 && b_flat.min[0] < 125.0, "flat cap bottom conforms flush onto +X sphere side: {:?}", b_flat);
        assert_eq!(p_flat.mesh.open_edges(), 0, "flat-cap sphere projection is watertight");

        // 3. Undo removes projected extrusions cleanly.
        model.history(&mut eval, model.head(), HistoryAction::Undo, None).unwrap();
        model.history(&mut eval, model.head(), HistoryAction::Undo, None).unwrap();
        assert_eq!(model.head().content, head_before.content);
    }

    #[test]
    fn project_conformal_multi_step_onto_thin_curved_shell_bridges_cleanly() {
        let (mut model, mut eval) = empty_model();
        // Thin-walled hollow B-rep cylinder (outer R=25mm, inner R=22mm, wall=3mm, height=40mm) at (100, 100).
        let tube_src = format!(
            "{}let outer = m.brep.cylinder({{radius: 25mm height: 40mm at: [0mm, 20mm, 0mm]}})\n\
            let bore = m.brep.cylinder({{radius: 22mm height: 46mm at: [0mm, 20mm, 0mm]}})\n\
            let tube = m.brep.subtract(outer, bore)\n\
            object(tube)\n",
            fab_model::program::EMPTY
        );
        let (_, _) = apply(
            &mut model,
            &mut eval,
            "add-tube",
            &[Change::AddInstance {
                file: "tube1.cad.splash".into(),
                source: Some(tube_src),
                name: Some("tube1".into()),
                at: Some([100.0, 100.0]),
            }],
        );
        // Project a circle R=8mm onto the +X curved outer wall and extrude conformally by 7mm (> 3mm wall!).
        let side_plane = SketchPlane::from_point_normal([135.0, 100.0, 20.0], [1.0, 0.0, 0.0]);
        let mut circ = circle_spline("spline1", 0.0, 0.0, 8.0, 0.0, Some(side_plane));
        circ.project = Some(SketchProject { target: "tube1/tube".into(), dir: [-1.0, 0.0, 0.0] });
        let sk = Sketch { splines: vec![circ], solids: Vec::new(), tail: Vec::new() };
        let (c, ev) = apply(
            &mut model,
            &mut eval,
            "add-sketch",
            &sketch::changes("sketch1", "sketch1.cad.splash", true, false, &sk),
        );

        let plan = project_extrude_plan(&c, &ev, "sketch1", "spline1", "tube1/tube", [-1.0, 0.0, 0.0], 7.0, true)
            .expect("multi-step thin-shell conformal plan");
        let (_, ev1) = apply(&mut model, &mut eval, "proj-thin", &plan.changes);
        assert!(ev1.warnings.is_empty(), "multi-step thin-shell projection must have zero warnings: {:?}", ev1.warnings);
        let emboss = ev1.plate.placed_parts().find(|p| p.object == format!("{}/{}", plan.instance, plan.object_name)).unwrap();
        let b = emboss.bounds();
        assert_eq!(emboss.mesh.open_edges(), 0, "multi-step thin-shell conformal emboss is watertight");
        assert!((b.max[0] - 132.0).abs() < 0.25, "conformal emboss reaches R=25 + 7 = 132mm, got {b:?}");
        // At y = ±8mm on R=25 cylinder, outer wall sits at x = 100 + sqrt(625 - 64) = 123.69mm (never pokes into inner bore R=22).
        assert!(b.min[0] > 122.5 && b.min[0] < 124.2, "conformal emboss hugs curved outer wall without poking into bore: {b:?}");
    }

    #[test]
    fn project_shape_onto_irregular_sdf_blob_produces_watertight_conformal_solid() {
        let (mut model, mut eval) = empty_model();
        // Irregular rippled organic SDF blob centered around plate (100, 100, 20), R ≈ 20mm.
        let sdf_src = format!(
            "{}let blob = m.sdf({{\n\
                field: fn(p) {{\n\
                    let r = length(vec3(p.x, p.y - 20mm, p.z))\n\
                    return (r - 20mm - 2mm * sin(p.x / 4mm) * cos(p.z / 4mm)) * 0.65\n\
                }}\n\
                bounds: [[-26mm, -4mm, -26mm], [26mm, 46mm, 26mm]]\n\
                cell: 1.5mm\n\
            }})\n\
            object(blob)\n",
            fab_model::program::EMPTY
        );
        let (_, _) = apply(
            &mut model,
            &mut eval,
            "add-sdf",
            &[Change::AddInstance {
                file: "blob1.cad.splash".into(),
                source: Some(sdf_src),
                name: Some("blob1".into()),
                at: Some([100.0, 100.0]),
            }],
        );
        let circ = circle_spline("spline1", 100.0, 100.0, 8.0, 60.0, None);
        let sk = Sketch { splines: vec![circ], solids: Vec::new(), tail: Vec::new() };
        let (c, ev) = apply(
            &mut model,
            &mut eval,
            "add-sketch",
            &sketch::changes("sketch1", "sketch1.cad.splash", true, false, &sk),
        );
        let blob_part = ev.plate.placed_parts().find(|p| p.object == "blob1/blob").unwrap();
        let blob_top = blob_part.bounds().max[2];

        let plan = project_extrude_plan(&c, &ev, "sketch1", "spline1", "blob1/blob", [0.0, 0.0, -1.0], 4.5, true)
            .expect("sdf conformal plan");
        let (_, ev1) = apply(&mut model, &mut eval, "proj-sdf", &plan.changes);
        assert!(ev1.warnings.is_empty(), "SDF projection must have zero warnings: {:?}", ev1.warnings);
        let emboss = ev1.plate.placed_parts().find(|p| p.object == format!("{}/{}", plan.instance, plan.object_name)).unwrap();
        let bb = emboss.bounds();
        assert!(!emboss.mesh.triangles.is_empty(), "projected SDF emboss has triangles");
        assert!(
            (bb.max[2] - (blob_top + 4.5)).abs() < 1.2,
            "conformal emboss top (~{:.1}) follows irregular SDF top ({blob_top:.1}) + 4.5mm",
            bb.max[2]
        );
        assert!(bb.min[2] > blob_top - 6.0 && bb.min[2] < blob_top, "emboss bottom rests cleanly on irregular SDF surface: {bb:?}");
    }

    #[test]
    fn sweep_circle_along_projected_closed_circle_on_cone_builds_watertight_ring() {
        let (mut model, mut eval) = empty_model();
        // Truncated cone (bottom R=40mm, top R=22mm, height=50mm) placed at (120, 100).
        let cone_src = format!(
            "{}let cone = m.brep.cylinder({{radius: 40mm top_radius: 22mm height: 50mm}})\nobject(cone)\n",
            fab_model::program::EMPTY
        );
        let (_, _) = apply(
            &mut model,
            &mut eval,
            "add-cone",
            &[Change::AddInstance {
                file: "cone1.cad.splash".into(),
                source: Some(cone_src),
                name: Some("cone1".into()),
                at: Some([120.0, 100.0]),
            }],
        );
        // Small circle profile on the left on the floor (radius 2.5mm at x=40, y=100, z=0).
        let prof = circle_spline("circle1", 40.0, 100.0, 2.5, 0.0, None);
        // Second circle sitting off the +X side of the cone, projected onto cone1/cone along -X.
        let side_plane = SketchPlane {
            origin: [180.0, 100.0, 25.0],
            u: [0.0, 1.0, 0.0],
            v: [0.0, 0.0, 1.0],
            normal: [1.0, 0.0, 0.0],
        };
        let mut rail = circle_spline("circle2", 0.0, 0.0, 11.0, 0.0, Some(side_plane));
        rail.project = Some(SketchProject {
            target: "cone1/cone".into(),
            dir: [-1.0, 0.0, 0.0],
        });
        let sk1 = Sketch { splines: vec![prof], solids: Vec::new(), tail: Vec::new() };
        let sk2 = Sketch { splines: vec![rail], solids: Vec::new(), tail: Vec::new() };
        let (_, _) = apply(
            &mut model,
            &mut eval,
            "add-sk1",
            &sketch::changes("sketch1", "sketch1.cad.splash", true, false, &sk1),
        );
        let (c, ev) = apply(
            &mut model,
            &mut eval,
            "add-sk2",
            &sketch::changes("sketch2", "sketch2.cad.splash", true, false, &sk2),
        );

        let action = fab::api::PartAction::SketchSweep {
            profile: ("sketch1".into(), "circle1".into()),
            path: ("sketch2".into(), "circle2".into()),
        };
        let changes = plate_edit::edits(&c, &ev, &action).expect("projected closed circle sweep edits");
        let (_, ev1) = apply(&mut model, &mut eval, "do-sweep", &changes);
        assert!(ev1.warnings.is_empty(), "projected closed sweep must build with zero warnings: {:?}", ev1.warnings);
        let ring = ev1
            .plate
            .placed_parts()
            .find(|p| p.object.starts_with("sketch1/sweep"))
            .expect("swept ring placed on plate");
        let b = ring.bounds();
        assert_eq!(ring.mesh.open_edges(), 0, "projected closed swept ring is watertight");
        // Cone wall at z=25mm is around x = 120 + 31 = 151mm; ring spans roughly y=100±13.5, z=25±13.5.
        assert!((b.max[1] - b.min[1] - 27.0).abs() < 1.5, "ring Y span matches projected circle + tube: {b:?}");
        assert!((b.max[2] - b.min[2] - 27.0).abs() < 1.5, "ring Z span matches projected circle + tube: {b:?}");
        assert!(b.min[0] > 138.0 && b.max[0] < 165.0, "ring hugs the cone's +X surface (not the unprojected x=180 plane): {b:?}");
    }

    #[test]
    fn projecting_horizontal_line_onto_cylinder_creates_closed_circle_loop() {
        let (mut model, mut eval) = empty_model();
        let cyl_src = format!(
            "{}let cyl = m.brep.cylinder({{radius: 25mm height: 50mm}})\nobject(cyl)\n",
            fab_model::program::EMPTY
        );
        let (_, _) = apply(
            &mut model,
            &mut eval,
            "add-cyl",
            &[Change::AddInstance {
                file: "cyl1.cad.splash".into(),
                source: Some(cyl_src),
                name: Some("cyl1".into()),
                at: Some([120.0, 100.0]),
            }],
        );
        let side_plane = SketchPlane {
            origin: [165.0, 100.0, 25.0],
            u: [0.0, 1.0, 0.0],
            v: [0.0, 0.0, 1.0],
            normal: [1.0, 0.0, 0.0],
        };
        let line = Spline {
            name: "line1".into(),
            points: vec![[-10.0, 0.0], [10.0, 0.0]],
            z: 0.0,
            smooth: false,
            closed: false,
            handles: Vec::new(),
            shape: None,
            plane: Some(side_plane),
            project: Some(SketchProject {
                target: "cyl1/cyl".into(),
                dir: [-1.0, 0.0, 0.0],
            }),
        };
        let (_, ev) = apply(
            &mut model,
            &mut eval,
            "add-line",
            &sketch::changes(
                "sketch1",
                "sketch1.cad.splash",
                true,
                false,
                &Sketch { splines: vec![line.clone()], solids: Vec::new(), tail: Vec::new() },
            ),
        );
        let loop_pts = sample_projected_path_3d(&ev, &line).expect("line projects to circle on cylinder");
        assert!(loop_pts.len() >= 16, "expected dense closed circle loop, got {} pts", loop_pts.len());
        let first = loop_pts[0];
        let last = *loop_pts.last().unwrap();
        let gap = ((last[0] - first[0]).powi(2) + (last[1] - first[1]).powi(2) + (last[2] - first[2]).powi(2)).sqrt();
        assert!(gap < 1e-4, "projected circle loop must close seamlessly, gap={gap}");
        for p in &loop_pts {
            let r = (p[0] - 120.0).hypot(p[1] - 100.0);
            assert!((r - 25.0).abs() < 0.25, "point lies on R=25 cylinder surface: {p:?} (r={r:.3})");
            assert!((p[2] - 25.0).abs() < 0.1, "point lies at line height z=25: {p:?}");
        }
    }
}
