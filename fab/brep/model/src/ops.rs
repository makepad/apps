//! Bodies: primitives, sweeps from sketches, booleans, blends, shells, placement.
//!
//! Frames match the solid graph: primitives are centred on the origin and stand along Y;
//! extrusions leave their sketch plane along its normal; a revolve turns about Y with
//! sketch u the radius and v the height.

use crate::guard::BrepError;
use crate::profile::{sketch_curves, Frame};
use makepad_csg_brep::blend::chain_seams::seams_back;
use makepad_csg_brep::blend::blend_corner::{
    crossing_ends::{plan as crossing_end_plan, CrossingEndPlan},
    rollover::{chain_off_seams, concave_chain_ends, has_end_arc, is_concave_chain},
    separate_ends::{plan as separate_end_plan, SectionKind, SeparateEndPlan},
    BlendChamferCorner, BlendCornerEvent, BlendTurn, TurnChoice,
};
use makepad_csg_brep::blend::fillet_executive::p3::{FitSize, NoRoomReason};
use makepad_csg_brep::blend::fillet_executive::session::FilletSession;
use makepad_csg_brep::blend::fillet_geom::p1::FilletErrorType;
use makepad_csg_brep::blend::fillet_solver::p1::FilletSurfaceGeneratorType;
use makepad_csg_brep::geom::attribute::{ids as attr_ids, Attribute, AttributeHandle, AttributeHandlers, Behavior};
use makepad_csg_brep::surface::procedural_blend::chamfer::ChamferSize;
use makepad_csg_brep::EntityRef;
use makepad_csg_brep_ops::blend::without_splits_at_picks;
use makepad_csg_brep::boolean::api_brep::{boolean_difference, boolean_intersection, boolean_union};
use makepad_csg_brep::curve::curve::Curve;
use makepad_csg_brep::geom::attribute::ObjectKey;
use makepad_csg_brep::geom::axis2_placement::Axis2Placement;
use makepad_csg_brep::geom::object::ObjectRef;
use makepad_csg_brep::kernel::{Kernel, KernelOptions};
use makepad_csg_brep::makepad_fast::{set_shortcuts, Shortcuts};
use makepad_csg_brep::math::{Point3, Vec3};
use makepad_csg_brep::nurbs::b_spline_curve::BSplineCurve;
use makepad_csg_brep::nurbs::crv_fit::p1::ParamMethod;
use makepad_csg_brep::offset::offset_executive::p2::{offset_brep_simple, shell_brep_simple, OffsetOptions, ShellOptions};
use makepad_csg_brep::primitive::api_curves;
use makepad_csg_brep::primitive::api_primitives as prim;
use makepad_csg_brep::primitive::primitive_creation::SweepOptions;
use makepad_csg_brep::query::api_queries::{brep_bounding_box, brep_is_manifold_solid};
use makepad_csg_brep::sweep::api_brep::{create_curve_sweep, create_linear_sweep, create_rotational_sweep};
use makepad_csg_brep::sweep::api_surfaces::create_skin_primitive;
use makepad_csg_brep::topology::brep::{mirror, p2, p3, p5};
use makepad_csg_brep::topology::{Brep, EdgeId, FaceId};
use makepad_csg_cad::Sketch;
use makepad_csg_graph::{FilletMode, HoleKind};

/// An exact solid. Geometry lives in its arenas; a [`Kernel`] carries the tolerances.
pub type Body = Brep;

/// Which boolean.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoolMode {
    Union,
    Difference,
    Intersection,
}

/// The proof policy for a modelling step and its reads.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Modelling {
    Fast,
    Exact,
}

impl Modelling {
    fn shortcuts(self) -> Shortcuts {
        match self {
            Self::Fast => Shortcuts::FAST,
            Self::Exact => Shortcuts::EXACT,
        }
    }
}

/// A kernel configured with the fixes Fab uses at its pinned revision.
pub fn new_kernel(m: Modelling) -> Kernel {
    crate::stack::probe();
    let mut k = Kernel::new(&KernelOptions::default());
    set_shortcuts(&mut k, m.shortcuts());
    k.cancel = crate::guard::current_token();
    k.fixes.closed_smooth_pole_tangent_limit = true;
    k.fixes.fillet_chamfer_cone_on_arc = true;
    k.fixes.fillet_exact_round_classes = true;
    k.fixes.fillet_knife_edge_rounds = true;
    k.fixes.fillet_patch_keeps_fillet_edges = true;
    k.fixes.fillet_trace_reaches_rails = true;
    k.fixes.keep_exact_pcurves = true;
    k.fixes.linear_sweep_arc_is_cylinder = true;
    k.fixes.shell_tangent_open_face_bridge = true;
    k
}

/// Starts a private kernel for a step or a read: the same tolerances, memo setting and fixes,
/// the current guarded call's token, its draws from `seed`. A body carries no marks, so the
/// fresh context's mark counters need not go on from `previous`'s.
pub(crate) fn renewed(previous: &Kernel, seed: u64, m: Modelling) -> Kernel {
    crate::stack::probe();
    let mut k = Kernel::new(&KernelOptions { tolerances: previous.tolerances, seed });
    set_shortcuts(&mut k, m.shortcuts());
    k.cancel = crate::guard::current_token();
    k.memoize_curve_caches = previous.memoize_curve_caches;
    k.fixes = previous.fixes;
    k
}

fn p3d(p: [f64; 3]) -> Point3 {
    Point3::new(p[0], p[1], p[2])
}

fn v3d(p: [f64; 3]) -> Vec3 {
    Vec3::new(p[0], p[1], p[2])
}

fn input(m: impl Into<String>) -> BrepError {
    BrepError::Input(m.into())
}

/// A copy that fillets and booleans as the original does (a plain `Clone` loses the
/// owners of its geometry).
pub fn copy_body(k: &mut Kernel, b: &Body, serial: u64) -> Result<Body, BrepError> {
    crate::guard::check_entry(k, "copy_body")?;
    let named = |entity, domain: u64| {
        let r = p3::topology_ref(0, entity);
        ObjectRef { type_code: r.type_code, key: ObjectKey(domain + r.type_code as u64 * 1_000_000 + (r.key.0 & 0xffff_ffff)) }
    };
    let target_key = |entity| named(entity, serial * 100_000_000);
    let mut state = p2::ArenaNotifyState::new(&Brep::new());
    let mut env = state.env(None);
    env.key_of = &target_key;
    Ok(p3::api_brep_copy(k, &mut env, Some(b), &|entity| named(entity, 0))?)
}

/// Moves a body: rotation in degrees about X, then Y, then Z, then a translation.
pub fn place(k: &mut Kernel, b: &mut Body, at: [f64; 3], rotate: [f64; 3]) -> Result<(), BrepError> {
    crate::guard::check_entry(k, "place")?;
    let (sx, cx) = rotate[0].to_radians().sin_cos();
    let (sy, cy) = rotate[1].to_radians().sin_cos();
    let (sz, cz) = rotate[2].to_radians().sin_cos();
    // Columns of Rz Ry Rx.
    let x = [cz * cy, sz * cy, -sy];
    let y = [cz * sy * sx - sz * cx, sz * sy * sx + cz * cx, cy * sx];
    let placement = Axis2Placement::new(p3d(at), v3d(x), v3d(y));
    p5::transform(k, b, &placement, None, false)?;
    Ok(())
}

/// Moves a body by a frame: X to `x`, Y to `y`, Z to their cross product (`x`, `y` unit and
/// square), then to `at`.
pub fn place_frame(k: &mut Kernel, b: &mut Body, at: [f64; 3], x: [f64; 3], y: [f64; 3]) -> Result<(), BrepError> {
    crate::guard::check_entry(k, "place_frame")?;
    p5::transform(k, b, &Axis2Placement::new(p3d(at), v3d(x), v3d(y)), None, false)?;
    Ok(())
}

/// Scales a body about the origin by (x, y, z), uniform or not.
pub fn scale(k: &mut Kernel, b: &mut Body, factor: [f64; 3]) -> Result<(), BrepError> {
    crate::guard::check_entry(k, "scale")?;
    p5::transform(k, b, &Axis2Placement::IDENTITY, Some(v3d(factor)), true)?;
    Ok(())
}

/// Mirrors a body in the plane through `center` with this normal.
pub fn mirrored(k: &mut Kernel, b: &mut Body, center: [f64; 3], normal: [f64; 3]) -> Result<(), BrepError> {
    crate::guard::check_entry(k, "mirrored")?;
    let n = normal;
    let helper = if n[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let x = [helper[1] * n[2] - helper[2] * n[1], helper[2] * n[0] - helper[0] * n[2], helper[0] * n[1] - helper[1] * n[0]];
    let y = [n[1] * x[2] - n[2] * x[1], n[2] * x[0] - n[0] * x[2], n[0] * x[1] - n[1] * x[0]];
    let plane = Axis2Placement::new(p3d(center), v3d(x), v3d(y));
    mirror::mirror(k, b, &plane)?;
    Ok(())
}

/// A box centred on the origin.
pub fn make_box(k: &mut Kernel, size: [f64; 3]) -> Result<Body, BrepError> {
    crate::guard::check_entry(k, "make_box")?;
    if size.iter().any(|s| *s <= 0.0) {
        return Err(input("a box needs a positive size"));
    }
    Ok(prim::create_box(k, p3d([-size[0] * 0.5, -size[1] * 0.5, -size[2] * 0.5]), size[0], size[1], size[2])?)
}

pub fn make_sphere(k: &mut Kernel, radius: f64) -> Result<Body, BrepError> {
    crate::guard::check_entry(k, "make_sphere")?;
    if radius <= 0.0 {
        return Err(input("a sphere needs a positive radius"));
    }
    Ok(prim::create_sphere(k, p3d([0.0; 3]), radius)?)
}

/// Along Y, centred.
pub fn make_cylinder(k: &mut Kernel, radius: f64, height: f64) -> Result<Body, BrepError> {
    crate::guard::check_entry(k, "make_cylinder")?;
    if radius <= 0.0 || height <= 0.0 {
        return Err(input("a cylinder needs a positive radius and height"));
    }
    // The kernel's stands on the origin along +Z; X -> X, Z -> Y.
    let mut b = prim::create_cylinder(k, p3d([0.0, 0.0, -height * 0.5]), radius, height)?;
    place(k, &mut b, [0.0; 3], [-90.0, 0.0, 0.0])?;
    Ok(b)
}

/// Along Y, centred; `top` is the radius at +Y.
pub fn make_cone(k: &mut Kernel, radius: f64, top: f64, height: f64) -> Result<Body, BrepError> {
    crate::guard::check_entry(k, "make_cone")?;
    if radius < 0.0 || top < 0.0 || (radius == 0.0 && top == 0.0) || height <= 0.0 {
        return Err(input("a cone needs a positive height and a positive radius at one end"));
    }
    let mut b = prim::create_cone(k, p3d([0.0, 0.0, -height * 0.5]), radius, top, height)?;
    place(k, &mut b, [0.0; 3], [-90.0, 0.0, 0.0])?;
    Ok(b)
}

/// In the XZ plane.
pub fn make_torus(k: &mut Kernel, radius: f64, tube: f64) -> Result<Body, BrepError> {
    crate::guard::check_entry(k, "make_torus")?;
    if tube <= 0.0 || radius <= tube {
        return Err(input("a torus needs radius > tube > 0"));
    }
    let mut b = prim::create_torus(k, p3d([0.0; 3]), radius, tube)?;
    place(k, &mut b, [0.0; 3], [-90.0, 0.0, 0.0])?;
    Ok(b)
}

fn refs(curves: &[Curve]) -> Vec<Option<&Curve>> {
    curves.iter().map(Some).collect()
}

fn flat(chains: Vec<Vec<Curve>>) -> Vec<Curve> {
    chains.into_iter().flatten().collect()
}

/// Extrudes a sketch placed on `frame` along `dir` (unit) by `height`.
pub fn extrude(k: &mut Kernel, sketch: &Sketch, frame: &Frame, dir: [f64; 3], height: f64) -> Result<Body, BrepError> {
    crate::guard::check_entry(k, "extrude")?;
    if height <= 0.0 {
        return Err(input("an extrude needs a positive height"));
    }
    let curves = flat(sketch_curves(k, sketch, frame)?);
    Ok(create_linear_sweep(k, &refs(&curves), v3d(dir), height, true)?)
}

/// Geometry tag for each solid generated by [`pull_prisms`] so face names propagate onto the
/// moved cap (flat pull) or target wall (radial cylindrical/conical pull).
#[derive(Clone, Copy, Debug)]
pub enum PullShape {
    Flat { normal: [f64; 3], on: [f64; 3] },
    Radial {
        c0: [f64; 3],
        c1: [f64; 3],
        axis: [f64; 3],
        length: f64,
        r0_orig: f64,
        r1_orig: f64,
        r0_target: f64,
        r1_target: f64,
        imprint_caps: bool,
    },
}

#[derive(Clone, Copy, Debug)]
struct CylBand {
    c0: [f64; 3],
    c1: [f64; 3],
    axis: [f64; 3],
    r0: f64,
    r1: f64,
    length: f64,
    radial_sign: f64,
}

fn fit_circle_kasa_3d(pts: &[[f64; 3]]) -> Option<([f64; 3], [f64; 3], f64)> {
    let mut ring: Vec<[f64; 3]> = pts.to_vec();
    if ring.len() >= 2 {
        let a = ring[0];
        let b = *ring.last().unwrap();
        if dot3(sub3(a, b), sub3(a, b)).sqrt() <= 1e-3 {
            ring.pop();
        }
    }
    if ring.len() < 6 {
        return None;
    }
    let mut nn = [0.0; 3];
    for i in 0..ring.len() {
        let a = ring[i];
        let b = ring[(i + 1) % ring.len()];
        nn[0] += (a[1] - b[1]) * (a[2] + b[2]);
        nn[1] += (a[2] - b[2]) * (a[0] + b[0]);
        nn[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    let n = unit3(nn)?;
    let mut mean = [0.0; 3];
    for p in &ring {
        mean = [mean[0] + p[0], mean[1] + p[1], mean[2] + p[2]];
    }
    let inv = 1.0 / ring.len() as f64;
    mean = [mean[0] * inv, mean[1] * inv, mean[2] * inv];
    let max_dev = ring.iter().map(|p| dot3(sub3(*p, mean), n).abs()).fold(0.0_f64, f64::max);
    if max_dev > 0.25 {
        return None;
    }
    let helper = if n[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let u = unit3(cross3(helper, n))?;
    let v = cross3(n, u);
    // Kåsa algebraic circle fit in local (u, v) plane: x^2 + y^2 = a*x + b*y + c
    let (mut sxx, mut syy, mut sxy) = (0.0, 0.0, 0.0);
    let (mut sx, mut sy, mut sz) = (0.0, 0.0, 0.0);
    let (mut sxz, mut syz) = (0.0, 0.0);
    let mut uv = Vec::with_capacity(ring.len());
    for &p in &ring {
        let rel = sub3(p, mean);
        let x = dot3(rel, u);
        let y = dot3(rel, v);
        let z = x * x + y * y;
        uv.push([x, y]);
        sxx += x * x;
        syy += y * y;
        sxy += x * y;
        sx += x;
        sy += y;
        sz += z;
        sxz += x * z;
        syz += y * z;
    }
    let m = ring.len() as f64;
    let mat = [
        [sxx, sxy, sx],
        [sxy, syy, sy],
        [sx, sy, m],
    ];
    let rhs = [sxz, syz, sz];
    let det3_local = |a: [[f64; 3]; 3]| -> f64 {
        a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
            - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
            + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0])
    };
    let det = det3_local(mat);
    if det.abs() < 1e-12 {
        return None;
    }
    let mut cols = mat;
    cols[0][0] = rhs[0]; cols[1][0] = rhs[1]; cols[2][0] = rhs[2];
    let a = det3_local(cols) / det;
    let mut cols = mat;
    cols[0][1] = rhs[0]; cols[1][1] = rhs[1]; cols[2][1] = rhs[2];
    let b = det3_local(cols) / det;
    let mut cols = mat;
    cols[0][2] = rhs[0]; cols[1][2] = rhs[1]; cols[2][2] = rhs[2];
    let c = det3_local(cols) / det;
    let cx = 0.5 * a;
    let cy = 0.5 * b;
    let r2 = c + cx * cx + cy * cy;
    if r2 <= 0.0625 {
        return None;
    }
    let r = r2.sqrt();
    let max_err = uv.iter().map(|&[x, y]| ((x - cx).hypot(y - cy) - r).abs()).fold(0.0_f64, f64::max);
    if max_err > (0.02 * r).max(0.15) {
        return None;
    }
    let center = [
        mean[0] + u[0] * cx + v[0] * cy,
        mean[1] + u[1] * cx + v[1] * cy,
        mean[2] + u[2] * cx + v[2] * cy,
    ];
    Some((center, n, r))
}

fn stitch_loops_3d_ops(edges: &[Vec<[f64; 3]>], tol: f64) -> Vec<Vec<[f64; 3]>> {
    let dist = |a: [f64; 3], b: [f64; 3]| dot3(sub3(a, b), sub3(a, b)).sqrt();
    let mut used = vec![false; edges.len()];
    let mut loops = Vec::new();
    for i in 0..edges.len() {
        if used[i] || edges[i].len() < 2 {
            continue;
        }
        used[i] = true;
        let mut chain = edges[i].clone();
        while dist(*chain.first().unwrap(), *chain.last().unwrap()) > tol {
            let tail = *chain.last().unwrap();
            let mut best: Option<(usize, bool, f64)> = None;
            for (j, e) in edges.iter().enumerate() {
                if used[j] || e.len() < 2 {
                    continue;
                }
                let d0 = dist(tail, e[0]);
                let d1 = dist(tail, *e.last().unwrap());
                if d0 <= tol && best.is_none_or(|b| d0 < b.2) {
                    best = Some((j, false, d0));
                }
                if d1 <= tol && best.is_none_or(|b| d1 < b.2) {
                    best = Some((j, true, d1));
                }
            }
            let Some((j, rev, _)) = best else { break };
            used[j] = true;
            if rev {
                chain.extend(edges[j].iter().rev().skip(1).copied());
            } else {
                chain.extend(edges[j].iter().skip(1).copied());
            }
        }
        if chain.len() >= 4 && dist(*chain.first().unwrap(), *chain.last().unwrap()) <= tol {
            loops.push(chain);
        }
    }
    loops
}

fn detect_cylindrical_band(k: &Kernel, b: &mut Body, f: FaceId) -> Result<Option<CylBand>, BrepError> {
    use makepad_csg_brep::topology::{edge, face};
    let mut sampled: Vec<Vec<[f64; 3]>> = Vec::new();
    for e in face::p4::edges(b, f, None, false, None)? {
        let Some(curve) = edge::curve(b, e)? else { continue };
        let interval = edge::interval(b, e)?;
        let (t0, t1) = (interval.min(), interval.max());
        if (t1 - t0).abs() < 1e-12 {
            continue;
        }
        let steps = 24usize;
        let mut pts = Vec::with_capacity(steps + 1);
        for s in 0..=steps {
            let t = t0 + (t1 - t0) * (s as f64 / steps as f64);
            let pt = curve.evaluate_point(k, t)?;
            pts.push([pt.x, pt.y, pt.z]);
        }
        sampled.push(pts);
    }
    let mut loops = stitch_loops_3d_ops(&sampled, 0.25);
    if loops.len() < 2 {
        let mut plane_groups: Vec<([f64; 3], [f64; 3], Vec<Vec<[f64; 3]>>)> = Vec::new();
        for e in &sampled {
            if e.len() < 4 {
                continue;
            }
            let p0 = e[0];
            let p1 = e[e.len() / 3];
            let p2 = e[(e.len() * 2) / 3];
            let Some(en) = unit3(cross3(sub3(p1, p0), sub3(p2, p0))) else { continue };
            let flat = e.iter().all(|p| dot3(sub3(*p, p0), en).abs() <= 0.25);
            if !flat {
                continue;
            }
            if let Some((_, _, list)) = plane_groups.iter_mut().find(|(gp, gn, _)| {
                dot3(*gn, en).abs() > 0.98 && dot3(sub3(p0, *gp), *gn).abs() <= 0.25
            }) {
                list.push(e.clone());
            } else {
                plane_groups.push((p0, en, vec![e.clone()]));
            }
        }
        loops.clear();
        for (_, _, group) in plane_groups {
            loops.extend(stitch_loops_3d_ops(&group, 0.25));
        }
    }
    let circles: Vec<_> = loops.iter().filter_map(|lp| fit_circle_kasa_3d(lp)).collect();
    if circles.len() != 2 {
        return Ok(None);
    }
    let (c0, n0, mut r0) = circles[0];
    let (c1, n1, mut r1) = circles[1];
    if dot3(n0, n1).abs() < 0.98 {
        return Ok(None);
    }
    let diff = sub3(c1, c0);
    let length = dot3(diff, diff).sqrt();
    if length < 0.1 {
        return Ok(None);
    }
    let Some(axis) = unit3(diff) else { return Ok(None) };
    if dot3(axis, n0).abs() < 0.96 {
        return Ok(None);
    }
    if (r0 - r1).abs() <= (0.02 * r0.max(r1)).max(0.15) {
        let r = 0.5 * (r0 + r1);
        r0 = r;
        r1 = r;
    }
    let uv = b.face(f)?.uv_domain.mid();
    let mid_pt = b
        .face(f)?
        .surface
        .as_ref()
        .ok_or_else(|| BrepError::Kernel("a face without a surface".into()))?
        .evaluate_point(k, uv)?;
    let n_out = crate::tess::oriented_normal(k, b, f, uv)?;
    let p_mid = [mid_pt.x, mid_pt.y, mid_pt.z];
    let t = dot3(sub3(p_mid, c0), axis);
    let on_axis = [c0[0] + axis[0] * t, c0[1] + axis[1] * t, c0[2] + axis[2] * t];
    let r_vec = sub3(p_mid, on_axis);
    let radial_sign = if dot3([n_out.x, n_out.y, n_out.z], r_vec) >= 0.0 { 1.0 } else { -1.0 };
    Ok(Some(CylBand { c0, c1, axis, r0, r1, length, radial_sign }))
}

fn make_placed_frustum(k: &mut Kernel, c_mid: [f64; 3], axis: [f64; 3], r0: f64, r1: f64, height: f64) -> Result<Body, BrepError> {
    let mut body = if (r0 - r1).abs() <= 1e-6 {
        make_cylinder(k, r0, height)?
    } else {
        make_cone(k, r0, r1, height)?
    };
    let helper = if axis[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let x = unit3(cross3(helper, axis)).unwrap_or([1.0, 0.0, 0.0]);
    place_frame(k, &mut body, c_mid, x, axis)?;
    Ok(body)
}

fn build_radial_band(k: &mut Kernel, band: CylBand, by: f64) -> Result<(Body, PullShape), BrepError> {
    let dr = band.radial_sign * by;
    let r0_target = band.r0 + dr;
    let r1_target = band.r1 + dr;
    if r0_target <= 0.05 || r1_target <= 0.05 {
        return Err(input("cannot pull cylindrical wall past its axis"));
    }
    let r_min = band.r0.min(band.r1).min(r0_target).min(r1_target);
    let overlap = 0.01_f64.min(by.abs() * 0.1).min(r_min * 0.01);
    let add_material = by > 0.0;
    let cap_ext = if add_material { 0.0 } else { overlap };
    let (r_in_0, r_in_1, r_out_0, r_out_1) = if add_material {
        if band.radial_sign > 0.0 {
            (band.r0 - overlap, band.r1 - overlap, r0_target, r1_target)
        } else {
            (r0_target, r1_target, band.r0 + overlap, band.r1 + overlap)
        }
    } else if band.radial_sign > 0.0 {
        (r0_target, r1_target, band.r0 + overlap, band.r1 + overlap)
    } else {
        (band.r0 - overlap, band.r1 - overlap, r0_target, r1_target)
    };
    let c_mid = [
        0.5 * (band.c0[0] + band.c1[0]),
        0.5 * (band.c0[1] + band.c1[1]),
        0.5 * (band.c0[2] + band.c1[2]),
    ];
    let slope_out = (r_out_1 - r_out_0) / band.length;
    let slope_in = (r_in_1 - r_in_0) / band.length;
    let h_outer = band.length + 2.0 * cap_ext;
    let ro0 = (r_out_0 - slope_out * cap_ext).max(0.01);
    let ro1 = (r_out_1 + slope_out * cap_ext).max(0.01);
    let outer = make_placed_frustum(k, c_mid, band.axis, ro0, ro1, h_outer)?;

    let inner_ext = 0.1_f64.max(band.length * 0.05);
    let h_inner = h_outer + 2.0 * inner_ext;
    let ri0 = r_in_0 - slope_in * (cap_ext + inner_ext);
    let ri1 = r_in_1 + slope_in * (cap_ext + inner_ext);
    let body = if ri0 > 0.01 && ri1 > 0.01 {
        let inner = make_placed_frustum(k, c_mid, band.axis, ri0, ri1, h_inner)?;
        boolean(k, BoolMode::Difference, outer, inner)?
    } else {
        outer
    };
    Ok((
        body,
        PullShape::Radial {
            c0: band.c0,
            c1: band.c1,
            axis: band.axis,
            length: band.length,
            r0_orig: band.r0,
            r1_orig: band.r1,
            r0_target,
            r1_target,
            imprint_caps: add_material,
        },
    ))
}

/// The prisms/bands of a pull of faces `faces` of `b` by `by` (into the body below 0):
/// - Flat faces: each face's outline swept linearly along its outward normal.
/// - Cylindrical/conical band faces: an exact coaxial hollow band expanding/contracting radially.
pub fn pull_prisms(k: &mut Kernel, b: &mut Body, faces: &[FaceId], by: f64) -> Result<Vec<(Body, PullShape)>, BrepError> {
    crate::guard::check_entry(k, "pull_prisms")?;
    use makepad_csg_brep::nurbs::b_spline_curve_n_lib::TrimMode;
    use makepad_csg_brep::topology::{edge, face};
    if by == 0.0 || !by.is_finite() {
        return Err(input("a pull needs a distance other than 0"));
    }
    let mut out = Vec::with_capacity(faces.len());
    for &f in faces {
        let (kind, normal) = crate::tess::face_kind(k, b, f)?;
        let Some(n) = normal else {
            if let Some(band) = detect_cylindrical_band(k, b, f)? {
                out.push(build_radial_band(k, band, by)?);
                continue;
            }
            return Err(input(format!("only a flat or cylindrical face pulls: this face is a {kind}")));
        };
        let mut curves = Vec::new();
        for e in face::p4::edges(b, f, None, false, None)? {
            let curve = edge::curve(b, e)?.ok_or_else(|| BrepError::Kernel("a face's edge has no curve".into()))?;
            let mut copy = curve.copy(k)?;
            let mut interval = edge::interval(b, e)?;
            // (the kernel's own status of a trim to the edge is ignored, as its sweeps do)
            if let Err(e) = copy.trim(k, &mut interval, TrimMode::Silent) {
                if e.root_cause().is_cancelled() || e.is_unported() {
                    return Err(e.into());
                }
            }
            curves.push(copy);
        }
        let on = makepad_csg_brep::query::api_queries::face_internal_point(k, b, f)?;
        let prism = create_linear_sweep(k, &refs(&curves), v3d(n), by, true)?;
        out.push((prism, PullShape::Flat { normal: n, on: [on.x, on.y, on.z] }));
    }
    Ok(out)
}

/// Imprint the original rim circles `(c0, r0)` and `(c1, r1)` onto both end caps of `body`
/// after an outward radial pull so the inner disc and outer ring stay separately selectable
/// and extrudable faces. Best-effort: leaves `body` untouched if an imprint fails.
#[allow(clippy::too_many_arguments)]
fn imprint_radial_cap_circles(
    k: &mut Kernel,
    mut body: Body,
    c0: [f64; 3],
    c1: [f64; 3],
    axis: [f64; 3],
    length: f64,
    r0: f64,
    r1: f64,
) -> Result<Body, BrepError> {
    use makepad_csg_brep::boolean::api_brep::boolean_with_options;
    use makepad_csg_brep::boolean::merge::p1::MergeOptions;
    use makepad_csg_brep::geom::a_object::BooleanOperation;
    let cap_h = 0.04_f64.min(length * 0.2).max(0.01);
    for (c, r) in [(c0, r0), (c1, r1)] {
        if r <= 0.05 {
            continue;
        }
        let backup = copy_body(k, &body, 77_002)?;
        let cap_cyl = match make_placed_frustum(k, c, axis, r, r, cap_h) {
            Ok(cyl) => cyl,
            Err(_) => {
                body = backup;
                continue;
            }
        };
        let opts = MergeOptions::new(false, true, false, false, false);
        match boolean_with_options(k, body, cap_cyl, BooleanOperation::Imprint, opts) {
            Ok(outcome) if brep_is_manifold_solid(&outcome.result).unwrap_or(false) => {
                body = outcome.result;
            }
            _ => {
                body = backup;
            }
        }
    }
    Ok(body)
}

/// Pulls faces `faces` of `b` by `by` (into the body below 0): flat faces sweep linearly along
/// their normal; cylindrical/conical band faces extrude concentrically radially.
pub fn pull(k: &mut Kernel, mut b: Body, faces: &[FaceId], by: f64) -> Result<Body, BrepError> {
    crate::guard::check_entry(k, "pull")?;
    let prisms = pull_prisms(k, &mut b, faces, by)?;
    let mode = if by > 0.0 { BoolMode::Union } else { BoolMode::Difference };
    let mut out = b;
    for (prism, shape) in prisms {
        out = boolean(k, mode, out, prism)?;
        if let PullShape::Radial { c0, c1, axis, length, r0_orig, r1_orig, imprint_caps: true, .. } = shape {
            out = imprint_radial_cap_circles(k, out, c0, c1, axis, length, r0_orig, r1_orig)?;
        }
    }
    Ok(out)
}

/// Collect adjacent planar walls bounding `faces` (stepping across immediate tangent blend faces
/// when present so scaling/shearing a filleted cap still finds its bounding walls).
fn adjacent_planar_walls(
    k: &Kernel,
    b: &mut Body,
    faces: &[FaceId],
    cap_normal: [f64; 3],
) -> Result<Vec<(FaceId, [f64; 3], [f64; 3])>, BrepError> {
    use makepad_csg_brep::query::api_queries::face_internal_point;
    use makepad_csg_brep::topology::face;
    let mut visited: Vec<FaceId> = faces.to_vec();
    let mut walls: Vec<(FaceId, [f64; 3], [f64; 3])> = Vec::new();
    let mut blends: Vec<FaceId> = Vec::new();
    for &f in faces {
        for e in face::p4::edges(b, f, None, false, None)? {
            for nb in crate::names::edge_faces(b, e)? {
                if visited.contains(&nb) {
                    continue;
                }
                visited.push(nb);
                let (_, normal) = crate::tess::face_kind(k, b, nb)?;
                if let Some(n) = normal {
                    if dot3(n, cap_normal).abs() < 0.985 {
                        let pt = face_internal_point(k, b, nb)?;
                        walls.push((nb, [pt.x, pt.y, pt.z], n));
                    }
                } else {
                    blends.push(nb);
                }
            }
        }
    }
    for bf in blends {
        for e in face::p4::edges(b, bf, None, false, None)? {
            for nb in crate::names::edge_faces(b, e)? {
                if visited.contains(&nb) {
                    continue;
                }
                visited.push(nb);
                let (_, normal) = crate::tess::face_kind(k, b, nb)?;
                if let Some(n) = normal {
                    if dot3(n, cap_normal).abs() < 0.985 {
                        let pt = face_internal_point(k, b, nb)?;
                        walls.push((nb, [pt.x, pt.y, pt.z], n));
                    }
                }
            }
        }
    }
    Ok(walls)
}

/// Build replacement tilted plane surfaces for adjacent planar walls so flat face(s) `faces`
/// undergo an in-plane scale `(su, sv)` around `origin` along `(u, v)` and/or an in-plane shear
/// translation `shear_uv` while the opposite base edges of the walls stay fixed.
#[allow(clippy::too_many_arguments)]
fn planar_wall_hinge_surfaces(
    k: &Kernel,
    b: &mut Body,
    faces: &[FaceId],
    origin: [f64; 3],
    cap_normal: [f64; 3],
    u: [f64; 3],
    v: [f64; 3],
    scale: [f64; 2],
    shear_uv: [f64; 3],
) -> Result<Vec<(FaceId, makepad_csg_brep::surface::surface::Surface)>, BrepError> {
    use makepad_csg_brep::topology::brep::local_operation::{transformed_face_surface, FaceMotion};
    use makepad_csg_brep::topology::{edge, face};

    let walls = adjacent_planar_walls(k, b, faces, cap_normal)?;
    if walls.is_empty() {
        return Err(input("this face has no adjacent planar walls to reshape"));
    }
    let z_top = dot3(origin, cap_normal);
    let non_uniform = (scale[0] - scale[1]).abs() > 1e-4;
    let mut out = Vec::new();
    for (w, p_w, n_w) in walls {
        let Some(d) = unit3(cross3(cap_normal, n_w)) else { continue };
        if non_uniform {
            // Scaling a diagonal wall non-uniformly twists its top edge relative to its bottom hinge.
            let du = dot3(d, u);
            let dv = dot3(d, v);
            let d_sc = [
                u[0] * (du * scale[0]) + v[0] * (dv * scale[1]),
                u[1] * (du * scale[0]) + v[1] * (dv * scale[1]),
                u[2] * (du * scale[0]) + v[2] * (dv * scale[1]),
            ];
            let l_sc = dot3(d_sc, d_sc).sqrt();
            if l_sc > 1e-9 && dot3(cross3(d, d_sc), cross3(d, d_sc)).sqrt() > 1e-3 * l_sc {
                return Err(input("non-uniform face scale needs axis-aligned side walls or a loft/sketch cap"));
            }
        }
        let Some(perp) = unit3(cross3(d, cap_normal)) else { continue };
        let denom = dot3(perp, n_w);
        if denom.abs() < 1e-6 {
            continue;
        }
        // Find the farthest (base) extent of wall `w` below `z_top` along `cap_normal`.
        let mut z_far = z_top;
        for e in face::p4::edges(b, w, None, false, None)? {
            let Some(curve) = edge::curve(b, e)? else { continue };
            let interval = edge::interval(b, e)?;
            for t in [interval.min(), interval.max()] {
                if let Ok(pt) = curve.evaluate_point(k, t) {
                    let z = dot3([pt.x, pt.y, pt.z], cap_normal);
                    if z < z_far {
                        z_far = z;
                    }
                }
            }
        }
        let h = z_top - z_far;
        if h <= 1e-3 {
            continue;
        }
        let c_w = dot3(p_w, n_w);
        let s_top = (c_w - dot3(origin, n_w)) / denom;
        let t0 = [
            origin[0] + perp[0] * s_top,
            origin[1] + perp[1] * s_top,
            origin[2] + perp[2] * s_top,
        ];
        let o_bot = [
            origin[0] - cap_normal[0] * h,
            origin[1] - cap_normal[1] * h,
            origin[2] - cap_normal[2] * h,
        ];
        let s_bot = (c_w - dot3(o_bot, n_w)) / denom;
        let b0 = [
            o_bot[0] + perp[0] * s_bot,
            o_bot[1] + perp[1] * s_bot,
            o_bot[2] + perp[2] * s_bot,
        ];
        let rel = sub3(t0, origin);
        let du = dot3(rel, u) * scale[0];
        let dv = dot3(rel, v) * scale[1];
        let t1 = [
            origin[0] + u[0] * du + v[0] * dv + shear_uv[0],
            origin[1] + u[1] * du + v[1] * dv + shear_uv[1],
            origin[2] + u[2] * du + v[2] * dv + shear_uv[2],
        ];
        let a0 = sub3(t0, b0);
        let a1 = sub3(t1, b0);
        let ang0 = dot3(a0, perp).atan2(dot3(a0, cap_normal));
        let ang1 = dot3(a1, perp).atan2(dot3(a1, cap_normal));
        let theta = ang1 - ang0;
        if theta.abs() < 1e-6 {
            continue;
        }
        if theta.abs() >= 1.4 {
            return Err(input("face transform angle exceeds planar wall limit"));
        }
        let motion = FaceMotion::new(Vec3::ZERO, v3d(b0), v3d(d), theta)
            .map_err(|e| BrepError::Kernel(e.to_string()))?;
        if let Some(surface) = transformed_face_surface(k, b, w, &motion)? {
            out.push((w, surface));
        }
    }
    Ok(out)
}

/// Apply replacement surfaces to `b` via `OffsetFacesExecutive::move_onto` (so tangent blends
/// follow automatically), falling back to `local_operation_simple` if blend-following refuses.
fn apply_move_onto(
    k: &mut Kernel,
    b: &mut Body,
    targets: &[FaceId],
    surfaces: Vec<makepad_csg_brep::surface::surface::Surface>,
) -> Result<(), BrepError> {
    use makepad_csg_brep::offset::offset_faces::OffsetFacesExecutive;
    use makepad_csg_brep::topology::brep::local_operation::local_operation_simple;
    if targets.is_empty() {
        return Ok(());
    }
    let backup = copy_body(k, b, 77_001)?;
    let mut backup_surfaces = Vec::with_capacity(surfaces.len());
    for s in &surfaces {
        backup_surfaces.push(s.copy(k)?);
    }
    let mut exec = OffsetFacesExecutive::new();
    match exec.move_onto(k, b, targets, surfaces) {
        Ok(()) if brep_is_manifold_solid(b).unwrap_or(false) => Ok(()),
        Ok(()) | Err(_) => {
            *b = backup;
            local_operation_simple(k, b, targets, backup_surfaces)?;
            if !brep_is_manifold_solid(b)? {
                return Err(input("face transform produced a non-manifold or inverted solid"));
            }
            Ok(())
        }
    }
}

/// Compute the replacement surfaces (for name propagation in `engine::names_of`) of a
/// `BrepOp::TransformFace` step without mutating `b`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn transform_face_surfaces(
    k: &mut Kernel,
    b: &mut Body,
    faces: &[FaceId],
    translate: [f64; 3],
    origin: [f64; 3],
    axis: [f64; 3],
    angle_deg: f64,
    scale: [f64; 2],
    u: [f64; 3],
    v: [f64; 3],
) -> Result<Vec<(FaceId, makepad_csg_brep::surface::surface::Surface)>, BrepError> {
    use makepad_csg_brep::topology::brep::local_operation::{transformed_face_surface, FaceMotion};
    let mut out = Vec::new();
    let cap_normal = faces
        .first()
        .and_then(|&f| crate::tess::face_kind(k, b, f).ok().and_then(|(_, n)| n));
    let has_rot = angle_deg.abs() > 1e-6;
    let has_scale = (scale[0] - 1.0).abs() > 1e-5 || (scale[1] - 1.0).abs() > 1e-5;

    let mut rigid_trans = translate;
    let mut shear_uv = [0.0; 3];
    if let Some(n) = cap_normal {
        let tn = dot3(translate, n);
        let t_plane = [translate[0] - n[0] * tn, translate[1] - n[1] * tn, translate[2] - n[2] * tn];
        if dot3(t_plane, t_plane).sqrt() > 1e-5 && !has_rot {
            rigid_trans = [n[0] * tn, n[1] * tn, n[2] * tn];
            shear_uv = t_plane;
        }
    }

    if has_rot || dot3(rigid_trans, rigid_trans).sqrt() > 1e-6 {
        let ax = unit3(axis).unwrap_or([0.0, 1.0, 0.0]);
        let motion = FaceMotion::new(v3d(rigid_trans), v3d(origin), v3d(ax), angle_deg.to_radians())
            .map_err(|e| BrepError::Kernel(e.to_string()))?;
        for &f in faces {
            if let Some(surf) = transformed_face_surface(k, b, f, &motion)? {
                out.push((f, surf));
            }
        }
    }
    if (has_scale || dot3(shear_uv, shear_uv).sqrt() > 1e-5) && !has_rot {
        if let Some(n) = cap_normal {
            let shifted_origin = [
                origin[0] + rigid_trans[0],
                origin[1] + rigid_trans[1],
                origin[2] + rigid_trans[2],
            ];
            let wall_surfs = planar_wall_hinge_surfaces(k, b, faces, shifted_origin, n, u, v, scale, shear_uv)?;
            out.extend(wall_surfs);
        }
    }
    Ok(out)
}

/// Directly translates, rotates/tilts, or scales `faces` on exact solid `b` while adjacent faces
/// and tangent blends extend or trim to meet the result.
#[allow(clippy::too_many_arguments)]
pub fn transform_face(
    k: &mut Kernel,
    mut b: Body,
    faces: &[FaceId],
    translate: [f64; 3],
    origin: [f64; 3],
    axis: [f64; 3],
    angle_deg: f64,
    scale: [f64; 2],
    u: [f64; 3],
    v: [f64; 3],
) -> Result<Body, BrepError> {
    use makepad_csg_brep::topology::brep::local_operation::{transformed_face_surface, FaceMotion};
    crate::guard::check_entry(k, "transform_face")?;
    if faces.is_empty() {
        return Err(input("transform_face needs at least one face"));
    }
    if !(scale[0].is_finite() && scale[1].is_finite() && scale[0] > 0.05 && scale[1] > 0.05) {
        return Err(input("face scale must be finite and greater than 5%"));
    }
    let cap_normal = faces
        .first()
        .and_then(|&f| crate::tess::face_kind(k, &mut b, f).ok().and_then(|(_, n)| n));
    let has_rot = angle_deg.abs() > 1e-6;
    let has_scale = (scale[0] - 1.0).abs() > 1e-5 || (scale[1] - 1.0).abs() > 1e-5;

    let mut rigid_trans = translate;
    let mut shear_uv = [0.0; 3];
    if let Some(n) = cap_normal {
        let tn = dot3(translate, n);
        let t_plane = [translate[0] - n[0] * tn, translate[1] - n[1] * tn, translate[2] - n[2] * tn];
        if dot3(t_plane, t_plane).sqrt() > 1e-5 && !has_rot {
            rigid_trans = [n[0] * tn, n[1] * tn, n[2] * tn];
            shear_uv = t_plane;
        }
    }

    let mut changed = false;
    if has_rot || dot3(rigid_trans, rigid_trans).sqrt() > 1e-6 {
        let ax = unit3(axis).unwrap_or([0.0, 1.0, 0.0]);
        let motion = FaceMotion::new(v3d(rigid_trans), v3d(origin), v3d(ax), angle_deg.to_radians())
            .map_err(|e| BrepError::Kernel(e.to_string()))?;
        let mut target_faces = Vec::new();
        let mut surfaces = Vec::new();
        for &f in faces {
            if let Some(surf) = transformed_face_surface(k, &b, f, &motion)? {
                target_faces.push(f);
                surfaces.push(surf);
            }
        }
        if !target_faces.is_empty() {
            apply_move_onto(k, &mut b, &target_faces, surfaces)?;
            changed = true;
        }
    }

    if has_scale || dot3(shear_uv, shear_uv).sqrt() > 1e-5 {
        let Some(n) = cap_normal else {
            return Err(input("scaling or shearing a face requires a flat face"));
        };
        let shifted_origin = [
            origin[0] + rigid_trans[0],
            origin[1] + rigid_trans[1],
            origin[2] + rigid_trans[2],
        ];
        // Re-locate face ids on `b` if a normal move ran first: `faces` are unchanged for pure
        // scale/shear, and for combined move+shear `apply_move_onto` preserves face handles or
        // matches the shifted plane.
        let active_faces: Vec<FaceId> = if changed {
            let mut matched = Vec::new();
            for f in crate::names::faces_of(&b)? {
                if let (_, Some(fnm)) = crate::tess::face_kind(k, &mut b, f)? {
                    if dot3(fnm, n) > 0.995 {
                        let p = makepad_csg_brep::query::api_queries::face_internal_point(k, &mut b, f)?;
                        if (dot3([p.x, p.y, p.z], n) - dot3(shifted_origin, n)).abs() < 1e-2 {
                            matched.push(f);
                        }
                    }
                }
            }
            if matched.is_empty() { faces.to_vec() } else { matched }
        } else {
            faces.to_vec()
        };
        let wall_surfs = planar_wall_hinge_surfaces(k, &mut b, &active_faces, shifted_origin, n, u, v, scale, shear_uv)?;
        if !wall_surfs.is_empty() {
            let (wf, ws): (Vec<_>, Vec<_>) = wall_surfs.into_iter().unzip();
            apply_move_onto(k, &mut b, &wf, ws)?;
            changed = true;
        }
    }

    if !changed {
        return Err(input("that transform leaves this face unchanged"));
    }
    Ok(b)
}

pub(super) fn drill_direction(dir: [f64; 3]) -> Result<Vec3, BrepError> {
    let v = v3d(dir);
    if !dir.iter().all(|c| c.is_finite()) || v.max_dimension() == 0.0 {
        return Err(input("a hole needs a finite, nonzero direction into the material"));
    }
    Ok((v / v.max_dimension()).unitize()?)
}

/// One cutter in the local drill frame (+Z into the material, Z = 0 at the surface).
fn drill_tool(k: &mut Kernel, kind: HoleKind, diameter: f64, depth: f64) -> Result<Body, BrepError> {
    if !diameter.is_finite() || diameter <= 0.0 || !depth.is_finite() || depth <= 0.0 {
        return Err(input("a hole needs a finite positive diameter and depth"));
    }
    let radius = diameter * 0.5;
    let above = Point3::new(0.0, 0.0, -1.0);
    let mouth = match kind {
        HoleKind::Simple => None,
        HoleKind::Counterbore { bore_diameter, bore_depth } => {
            if !bore_diameter.is_finite() || bore_diameter <= diameter || !(bore_depth > 0.0 && bore_depth < depth) {
                return Err(input("a counterbore needs a finite bore_diameter > diameter and 0 < bore_depth < depth"));
            }
            Some(prim::create_cylinder(k, above, bore_diameter * 0.5, bore_depth + 1.0)?)
        }
        HoleKind::Countersink { sink_diameter, angle } => {
            if !sink_diameter.is_finite() || sink_diameter <= diameter || !(angle > 30.0 && angle < 150.0) {
                return Err(input("a countersink needs a finite sink_diameter > diameter and an angle between 30 and 150 degrees"));
            }
            let wide = sink_diameter * 0.5;
            let sink_depth = (wide - radius) / (angle.to_radians() * 0.5).tan();
            if sink_depth >= depth {
                return Err(input("the countersink is deeper than the hole"));
            }
            let cone = prim::create_cone(k, Point3::ZERO, wide, radius, sink_depth)?;
            let collar = prim::create_cylinder(k, above, wide, 1.0)?;
            Some(boolean(k, BoolMode::Union, cone, collar)?)
        }
        HoleKind::Tapped { .. } => return Err(input("a tapped hole on an exact part is not made yet: drill the tap size as a simple hole, or use m.hole on a field part")),
    };
    let shaft = prim::create_cylinder(k, above, radius, depth + 1.0)?;
    match mouth {
        Some(mouth) => boolean(k, BoolMode::Union, shaft, mouth),
        None => Ok(shaft),
    }
}

/// Build the tool once, then place one copy at each drill point. Naming uses the simple tool
/// for every kind because only the narrow shaft and its blind far cap supply names.
pub(super) fn hole_cutters(k: &mut Kernel, b: &Body, kind: HoleKind, diameter: f64, depth: Option<f64>, at: &[[f64; 3]], dir: [f64; 3]) -> Result<Vec<Body>, BrepError> {
    crate::guard::check_entry(k, "hole_cutters")?;
    let (last, rest) = at.split_last().ok_or_else(|| input("a hole needs at least one point in 'at'"))?;
    if !at.iter().flatten().all(|x| x.is_finite()) {
        return Err(input("a hole needs finite coordinates in 'at'"));
    }
    let [_, x, y] = drill_direction(dir)?.make_unit_ortho_vectors(None)?;
    let depth = match depth {
        Some(d) => d,
        None => {
            let bounds = brep_bounding_box(k, b, true)?;
            bounds.max().distance(bounds.min()) + 2.0
        }
    };
    let mut tool = drill_tool(k, kind, diameter, depth)?;
    let mut cutters = Vec::with_capacity(at.len());
    for (i, point) in rest.iter().enumerate() {
        // Domains 1 and 2 belong to the result and its input during name carry.
        let mut copy = copy_body(k, &tool, 3 + i as u64)?;
        place_frame(k, &mut copy, *point, x.to_array(), y.to_array())?;
        cutters.push(copy);
    }
    place_frame(k, &mut tool, *last, x.to_array(), y.to_array())?;
    cutters.push(tool);
    Ok(cutters)
}

/// Drill all points with a single difference against the union of their cutters.
pub fn hole(k: &mut Kernel, b: Body, kind: HoleKind, diameter: f64, depth: Option<f64>, at: &[[f64; 3]], dir: [f64; 3]) -> Result<Body, BrepError> {
    crate::guard::check_entry(k, "hole")?;
    let mut cutters = hole_cutters(k, &b, kind, diameter, depth, at, dir)?.into_iter();
    let first = cutters.next().ok_or_else(|| input("a hole needs at least one point in 'at'"))?;
    let tool = cutters.try_fold(first, |a, b| boolean(k, BoolMode::Union, a, b))?;
    boolean(k, BoolMode::Difference, b, tool)
}

/// Revolves a sketch (u the radius, v the height, in the XY plane) about Y by `angle` degrees.
pub fn revolve(k: &mut Kernel, sketch: &Sketch, angle: f64) -> Result<Body, BrepError> {
    crate::guard::check_entry(k, "revolve")?;
    let frame = Frame { origin: [0.0; 3], u: [1.0, 0.0, 0.0], v: [0.0, 1.0, 0.0] };
    let curves = flat(sketch_curves(k, sketch, &frame)?);
    Ok(create_rotational_sweep(k, &refs(&curves), p3d([0.0; 3]), v3d([0.0, 1.0, 0.0]), angle, true)?)
}

/// Sweeps a sketch along a smooth path through `path` (at least 2 points), `scale[i]` times its
/// size at `path[i]` (empty: its own size all the way). The path is centripetal: cubic through
/// four or more points, a parabola through three, a line through two.
pub fn sweep(k: &mut Kernel, sketch: &Sketch, path: &[[f64; 3]], scale: &[f64]) -> Result<Body, BrepError> {
    crate::guard::check_entry(k, "sweep")?;
    if path.len() < 2 {
        return Err(input("a sweep's path needs two points"));
    }
    if !scale.is_empty() && scale.len() != path.len() {
        return Err(input(format!("a sweep's scale has one size per path point: {} for {} points", scale.len(), path.len())));
    }
    if scale.iter().any(|s| !(s.is_finite() && *s > 0.0)) {
        return Err(input("a sweep's scales must be above zero"));
    }
    let mut points: Vec<Point3> = path.iter().map(|p| p3d(*p)).collect();
    let closed = points.len() >= 4 && points[0].distance(*points.last().unwrap()) <= 1e-4;
    if closed {
        let first = points[0];
        if let Some(last) = points.last_mut() {
            *last = first;
        }
    }
    // Centripetal parameters: by the square root of each step, so a short step never loops.
    let mut params = vec![0.0];
    for w in points.windows(2) {
        let step = w[0].distance(w[1]);
        if !(step > 1e-9) {
            return Err(input("two of a sweep's path points are in the same place"));
        }
        params.push(params[params.len() - 1] + step.sqrt());
    }
    let total = params[params.len() - 1];
    params.iter_mut().for_each(|t| *t /= total);
    let path_curve = Curve::from(through(&points, &params, closed)?);
    // The kernel sizes the section by how far a rail runs from a reference curve, relative to
    // the rail's start: here the scales as heights over a line, at the path's parameters.
    let rail = match scale.first() {
        Some(first) if scale.iter().any(|s| s != first) => {
            let heights: Vec<Point3> = scale.iter().map(|s| Point3::new(0.0, *s, 0.0)).collect();
            let reference = Curve::from(api_curves::create_line_segment(Point3::new(-1.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0))?);
            Some((reference, Curve::from(through(&heights, &params, false)?)))
        }
        _ => None,
    };
    let sketch = scale.first().map_or_else(|| sketch.clone(), |s| sketch.scaled(*s));
    let frame = Frame { origin: [0.0; 3], u: [1.0, 0.0, 0.0], v: [0.0, 1.0, 0.0] };
    let curves = flat(sketch_curves(k, &sketch, &frame)?);
    let options = SweepOptions {
        cap_ends: true,
        move_profile_center_to_path: true,
        orient_profile_perpendicular_to_path: true,
        ..SweepOptions::default()
    };
    let (reference, rail) = match &rail {
        Some((reference, rail)) => (Some(reference), Some(rail)),
        None => (None, None),
    };
    Ok(create_curve_sweep(k, &refs(&curves), Some(&path_curve), reference, rail, Some(&options))?.brep)
}

/// The unit start and end tangents of a sweep path (matching `sweep`'s exact centripetal curve).
pub(crate) fn sweep_end_tangents(path: &[[f64; 3]]) -> Option<([f64; 3], [f64; 3])> {
    if path.len() < 2 {
        return None;
    }
    let mut points: Vec<Point3> = path.iter().map(|p| p3d(*p)).collect();
    let closed = points.len() >= 4 && points[0].distance(*points.last().unwrap()) <= 1e-4;
    if closed {
        let first = points[0];
        if let Some(last) = points.last_mut() {
            *last = first;
        }
    }
    let mut params = vec![0.0];
    for w in points.windows(2) {
        let step = w[0].distance(w[1]);
        if !(step > 1e-9) {
            return None;
        }
        params.push(params[params.len() - 1] + step.sqrt());
    }
    let total = params[params.len() - 1];
    params.iter_mut().for_each(|t| *t /= total);
    let curve = through(&points, &params, closed).ok()?;
    let iv = curve.natural_interval();
    let mut d0 = [Vec3::ZERO; 2];
    let mut d1 = [Vec3::ZERO; 2];
    curve.evaluate_into(iv.min(), false, false, &mut d0).ok()?;
    curve.evaluate_into(iv.max(), true, false, &mut d1).ok()?;
    let u0 = d0[1].unitize().ok()?;
    let u1 = d1[1].unitize().ok()?;
    Some(([u0.x, u0.y, u0.z], [u1.x, u1.y, u1.z]))
}

/// The smooth curve through `points` at `params`: cubic from four points, else of one degree
/// less than the points. When `closed` is true (`points.first() == points.last()`), uses periodic
/// end derivatives so start and end tangents match cleanly across the loop closure.
fn through(points: &[Point3], params: &[f64], closed: bool) -> Result<BSplineCurve, BrepError> {
    if points.len() == 2 {
        return Ok(BSplineCurve::create_line_segment(3, points[0], points[1])?);
    }
    if closed {
        return Ok(BSplineCurve::interpolate_points(points, None, 3.min(points.len() - 1), None, None, true, ParamMethod::Centripetal)?);
    }
    Ok(BSplineCurve::interpolate_points(points, Some(params), 3.min(points.len() - 1), None, None, false, ParamMethod::Centripetal)?)
}

/// A solid through sketches each at its own frame, of `degree` along the loft.
pub fn loft(k: &mut Kernel, sections: &[(Sketch, Frame)], degree: usize) -> Result<Body, BrepError> {
    crate::guard::check_entry(k, "loft")?;
    if sections.len() < 2 {
        return Err(input("a loft needs two sections"));
    }
    let mut counts = Vec::with_capacity(sections.len());
    let mut all = Vec::new();
    for (i, (s, f)) in sections.iter().enumerate() {
        let curves = flat(sketch_curves(k, s, f).map_err(|e| e.input_context(format_args!("section {i}")))?);
        counts.push(curves.len());
        all.extend(curves);
    }
    if counts.iter().any(|c| *c != counts[0]) {
        return Err(input(format!("a loft's sections need the same number of curves; they have {counts:?}")));
    }
    Ok(create_skin_primitive(k, &counts, &refs(&all), degree, true)?.brep)
}

/// A boolean. Both inputs are taken.
pub fn boolean(k: &mut Kernel, mode: BoolMode, a: Body, b: Body) -> Result<Body, BrepError> {
    crate::guard::check_entry(k, "boolean")?;
    let out = match mode {
        BoolMode::Union => boolean_union(k, a, b)?,
        BoolMode::Difference => boolean_difference(k, a, b)?,
        BoolMode::Intersection => boolean_intersection(k, a, b)?,
    };
    check_solid(&out, "boolean")?;
    Ok(out)
}

/// A result must be a closed solid: the kernel can report success on a broken body.
pub fn check_solid(b: &Body, op: &str) -> Result<(), BrepError> {
    if makepad_csg_brep::topology::brep::p1::faces(b, None)?.is_empty() {
        return Err(BrepError::Kernel(format!("{op}: the result is empty")));
    }
    if !brep_is_manifold_solid(b)? {
        return Err(BrepError::Kernel(format!("{op}: the result is not a closed solid")));
    }
    Ok(())
}

/// Run the kernel's full validity check on a native copy, preserving the modelled body.
pub fn check_valid(k: &mut Kernel, body: &Body, op: &'static str) -> Result<(), BrepError> {
    use makepad_csg_brep::topology::brep::validation::{check_brep, CheckLevel};
    crate::guard::check_entry(k, op)?;
    let mut copy = p3::brep_copy(k, body)?;
    let failures = check_brep(k, &mut copy, CheckLevel::Level2)?.lines();
    if let Some(first) = failures.first() {
        return Err(BrepError::Kernel(format!("Fast built an invalid body: {first} ({} failures)", failures.len())));
    }
    Ok(())
}

/// Tag carrying each picked edge's index across a two-pass overflow-first blend.
const OVERFLOW_PICK_ATTR: u64 = attr_ids::USER_1 - 1;

#[derive(Debug, Clone, PartialEq)]
struct OverflowPick(usize);

impl AttributeHandlers for OverflowPick {}

fn overflow_pick_on(b: &Body, e: EdgeId) -> Option<(AttributeHandle, usize)> {
    let (h, a) = b
        .entity_attributes(EntityRef::Edge(e))
        .into_iter()
        .find(|(_, a)| a.attribute_id() == OVERFLOW_PICK_ATTR)?;
    a.application_value::<OverflowPick>().map(|p| (h, p.0))
}

fn untag_overflow_picks(b: &mut Body) -> Result<(), BrepError> {
    for e in b.edge_list().to_vec() {
        if let Some((h, _)) = overflow_pick_on(b, e) {
            b.remove_attribute(EntityRef::Edge(e), h)?;
        }
    }
    Ok(())
}

fn map_edges_by_index(from: &Body, to: &Body, edges: &[EdgeId]) -> Vec<EdgeId> {
    let src = from.edge_list();
    let dst = to.edge_list();
    edges
        .iter()
        .filter_map(|e| src.iter().position(|x| x == e).and_then(|i| dst.get(i).copied()))
        .collect()
}

/// Map user-facing bevel tension (`0.05..=0.95`, `0.50` = equal-area circular equivalent on 90°
/// edges) onto a valid constant `GnSectionFsg` thumbweight (`w < 1.0`).
/// Lower tension flattens the section toward a chamfer; higher tension pulls it tighter
/// toward the sharp corner. Using an explicit constant thumbweight keeps certification ~10x faster
/// than the per-station varying-thumbweight solver while staying strictly smooth across [0.05, 0.95].
pub fn tension_to_thumbweight(order: u32, tension: Option<f64>) -> f64 {
    // Exact equal-area thumbweights for a 90° wedge (from `GnSectionFsg::equal_area_thumbweight`).
    let w_mid = match order {
        3 => -0.5809492873021958,
        4 => -0.6239788633761916,
        _ => -0.5252124045875581,
    };
    let t = tension.unwrap_or(0.50).clamp(0.05, 0.95);
    let scale = 1.0 - w_mid;
    // At t = 0.50 this equals `w_mid` exactly; midpoint projection toward the corner scales with
    // `1 / (1 - w/2) = 2t / (t + scale*(1-t))`, giving linear perceptual response across [0.05, 0.95]
    // while remaining strictly < 1.0.
    (1.0 - scale * ((1.0 - t) / t)).min(0.95)
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum BlendPassMode {
    Round(TurnChoice),
    Chordal(TurnChoice),
    Curvature { order: u32, thumbweight: f64 },
    ChamferEqual,
    ChamferLinear,
}

impl BlendPassMode {
    fn is_chamfer(self) -> bool {
        matches!(self, Self::ChamferEqual | Self::ChamferLinear)
    }
}

struct PassFail {
    error: BrepError,
    no_room: Option<NoRoomReason>,
    had_swept_turn: bool,
    overflow_edges: Option<Vec<EdgeId>>,
    mitred_edges: Vec<EdgeId>,
}

fn run_blend_pass(
    k: &mut Kernel,
    b: &mut Body,
    edges: &[EdgeId],
    size: f64,
    mode: BlendPassMode,
    earlier_faces: &[FaceId],
    overflow_first: bool,
    classify_only: bool,
    roll_over_ends: Option<Vec<makepad_csg_brep::topology::VertexId>>,
) -> Result<Vec<FaceId>, PassFail> {
    let before: std::collections::HashSet<FaceId> = b.face_list().iter().copied().collect();
    let bevel = mode.is_chamfer();
    let op = if bevel { "chamfer" } else { "fillet" };
    let mut had_swept_turn = false;
    {
        let mut session = FilletSession::new(k, b).map_err(|e| PassFail {
            error: e.into(),
            no_room: None,
            had_swept_turn: false,
            overflow_edges: None,
            mitred_edges: Vec::new(),
        })?;
        for &face in earlier_faces {
            session.add_earlier_pass_face(face);
        }
        if overflow_first {
            session.set_overflow_first(true);
            if classify_only {
                session.set_classify_only(true);
            }
        }
        if let Some(ends) = roll_over_ends {
            session.set_roll_over_pass(ends);
        }
        let prep = match mode {
            BlendPassMode::Round(turn) => {
                session.set_turns(turn);
                session.prepare_per_edge_constant_radius(
                    k,
                    edges,
                    &vec![size; edges.len()],
                    &vec![FilletSurfaceGeneratorType::Circular; edges.len()],
                    1,
                    1.0,
                )
            }
            BlendPassMode::Chordal(turn) => {
                session.set_turns(turn);
                session.prepare_per_edge_constant_distance(
                    k,
                    edges,
                    &vec![size; edges.len()],
                    &vec![FilletSurfaceGeneratorType::Circular; edges.len()],
                    1,
                    1.0,
                )
            }
            BlendPassMode::Curvature { order, thumbweight } => {
                session.set_turns(TurnChoice::Mitre);
                session.prepare_per_edge_constant_radius(
                    k,
                    edges,
                    &vec![size; edges.len()],
                    &vec![FilletSurfaceGeneratorType::BlendCurve; edges.len()],
                    order,
                    thumbweight,
                )
            }
            BlendPassMode::ChamferEqual => {
                session.set_turns(TurnChoice::Mitre);
                session.set_chamfer_corner(BlendChamferCorner::Mitre);
                session.prepare_chamfers(k, edges, &vec![ChamferSize::Distances([size, size]); edges.len()])
            }
            BlendPassMode::ChamferLinear => session.prepare_per_edge_constant_radius(
                k,
                edges,
                &vec![size; edges.len()],
                &vec![FilletSurfaceGeneratorType::Linear; edges.len()],
                1,
                1.0,
            ),
        };
        if let Err(e) = prep {
            let no_room = session.executive().error.no_room_reason();
            let fit = session.fit_size();
            return Err(PassFail {
                error: blend_failure(e, &session.executive().error, fit, size, bevel),
                no_room,
                had_swept_turn: false,
                overflow_edges: None,
                mitred_edges: Vec::new(),
            });
        }
        let done = if bevel {
            session.create_corners(k, None).and_then(|()| {
                for corner in session.fillet_corners()? {
                    session.set_corner_bevel(corner, true)?;
                }
                session.do_filleting(k, None)
            })
        } else {
            session.create_corners(k, None).and_then(|()| {
                if matches!(mode, BlendPassMode::Round(TurnChoice::Auto) | BlendPassMode::Chordal(TurnChoice::Auto)) {
                    for corner_id in session.fillet_corners()? {
                        if let Ok(c) = session.corner(corner_id) {
                            if c.blend.is_some_and(|bc| bc.event == BlendCornerEvent::Turn && bc.turn == BlendTurn::Swept) {
                                had_swept_turn = true;
                                break;
                            }
                        }
                    }
                }
                session.do_filleting(k, None)
            })
        };
        if let Err(e) = done {
            let info_code = session.executive().error.code;
            let no_room = session.executive().error.no_room_reason();
            let fit = session.fit_size();
            let overflow_edges = (info_code == FilletErrorType::OverflowFirst as i32)
                .then(|| session.overflow_edges());
            let mitred_edges = if overflow_edges.is_some() {
                session.mitred_edges()
            } else {
                Vec::new()
            };
            return Err(PassFail {
                error: blend_failure(e, &session.executive().error, fit, size, bevel),
                no_room,
                had_swept_turn,
                overflow_edges,
                mitred_edges,
            });
        }
    }
    p5::stitch_and_orient(k, b, &p5::StitchAndOrientOptions::default()).map_err(|e| PassFail {
        error: e.into(),
        no_room: None,
        had_swept_turn,
        overflow_edges: None,
        mitred_edges: Vec::new(),
    })?;
    b.refresh_cached_topology();
    check_solid(b, op).map_err(|error| PassFail {
        error,
        no_room: None,
        had_swept_turn,
        overflow_edges: None,
        mitred_edges: Vec::new(),
    })?;
    let made: Vec<FaceId> = b.face_list().iter().copied().filter(|f| !before.contains(f)).collect();
    repair_blend_face_orientations(k, b, &made);
    Ok(made)
}

/// Repair newly created blend end-cap faces whose surface normal was built opposite to the solid's
/// outer-shell loop winding (`SmTrimmingTools`: "Face Loop has bad orientation"). Swapping `(u, v)`
/// and restoring faceuse orientation flips only the surface normal and UV trim winding while
/// preserving shell membership, keeping tessellation watertight without touching healthy faces.
fn repair_blend_face_orientations(k: &Kernel, b: &mut Body, made: &[FaceId]) {
    use makepad_csg_brep::geom::assert_array::AssertArray;
    use makepad_csg_brep::topology::{face::p1 as face1, trimming_tools};
    for &f in made {
        let tol = b.face(f).map(|fc| fc.tolerance).unwrap_or(k.tolerances.zone_tol_3d);
        let mut alist = AssertArray::new();
        // `check_face` populates `alist` and may return `Err` when reporting a defect; inspect `alist` regardless.
        let _ = trimming_tools::check_face(k, b, f, tol, Some(&mut alist), true);
        let bad_orient = alist
            .reports()
            .iter()
            .any(|r| r.message.as_deref() == Some("Face Loop has bad orientation"));
        if !bad_orient {
            continue;
        }
        if face1::swap_uv(k, b, f).is_ok() {
            let _ = face1::flip_face_orientation(b, f);
            let _ = trimming_tools::clear_uv_trim_curves(b, f);
            let _ = trimming_tools::create_uv_trim_curves(k, b, f);
        }
    }
}

/// Two-pass overflow-first fillet: edges whose blends overflow across cliffs (and edges mitred to
/// them) go first, then the remaining tagged edges blend onto what the first pass left.
#[allow(clippy::too_many_arguments)]
fn blend_overflow_first(
    k: &mut Kernel,
    classify_body: &mut Body,
    mut fresh: Body,
    edges: &[EdgeId],
    size: f64,
    turn: TurnChoice,
    overflowing: &[EdgeId],
    mitred: &[EdgeId],
) -> Result<Body, BrepError> {
    let again = map_edges_by_index(classify_body, &fresh, edges);
    if again.len() != edges.len() {
        return Err(BrepError::Kernel("overflow-first: edge mapping mismatch".into()));
    }
    let mut goes_first = vec![false; edges.len()];
    for (i, (&e, &to)) in edges.iter().zip(&again).enumerate() {
        let mut probe = p3::brep_copy(k, classify_body)?;
        let probe_edges = map_edges_by_index(classify_body, &probe, &[e]);
        if let Some(&pe) = probe_edges.first() {
            match run_blend_pass(k, &mut probe, &[pe], size, BlendPassMode::Round(turn), &[], true, true, None) {
                Err(PassFail { overflow_edges: Some(over), .. }) => {
                    goes_first[i] = !over.is_empty() && overflowing.contains(&e);
                }
                Err(PassFail { error: BrepError::Cancelled, .. }) => return Err(BrepError::Cancelled),
                _ => {}
            }
        }
        fresh.add_attribute(EntityRef::Edge(to), Attribute::application(OVERFLOW_PICK_ATTR, Behavior::Copy, OverflowPick(i)))?;
    }
    // Any edge mitred to one that goes first joins the first pass transitively.
    let place = |e: &EdgeId| edges.iter().position(|p| p == e);
    let pairs: Vec<(usize, usize)> = mitred
        .chunks_exact(2)
        .filter_map(|c| Some((place(&c[0])?, place(&c[1])?)))
        .collect();
    let mut grew = true;
    while grew {
        grew = false;
        for &(a, c) in &pairs {
            if goes_first[a] != goes_first[c] {
                goes_first[a] = true;
                goes_first[c] = true;
                grew = true;
            }
        }
    }
    let lead: Vec<EdgeId> = again.iter().zip(&goes_first).filter(|(_, &f)| f).map(|(&e, _)| e).collect();
    let rest: Vec<usize> = (0..edges.len()).filter(|&i| !goes_first[i]).collect();
    if lead.is_empty() || rest.is_empty() {
        run_blend_pass(k, &mut fresh, &again, size, BlendPassMode::Round(turn), &[], false, false, None)
            .map_err(|f| f.error)?;
        untag_overflow_picks(&mut fresh)?;
        return Ok(fresh);
    }
    let first_faces = run_blend_pass(k, &mut fresh, &lead, size, BlendPassMode::Round(turn), &[], false, false, None)
        .map_err(|f| f.error)?;
    let mut rest_edges = Vec::new();
    for i in rest {
        for e in fresh.edge_list().to_vec() {
            if overflow_pick_on(&fresh, e).is_some_and(|(_, p)| p == i) && !rest_edges.contains(&e) {
                rest_edges.push(e);
            }
        }
    }
    if !rest_edges.is_empty() {
        run_blend_pass(k, &mut fresh, &rest_edges, size, BlendPassMode::Round(turn), &first_faces, false, false, None)
            .map_err(|f| f.error)?;
    }
    untag_overflow_picks(&mut fresh)?;
    Ok(fresh)
}

/// Concave-chain roll-over fallback: when a concave seam meets an earlier rounded edge's cliff,
/// rotate interfering cylinder seams out of the way, run the roll-over pass, and restore seams.
fn try_roll_over_chain(
    k: &mut Kernel,
    input: &Body,
    edges: &[EdgeId],
    size: f64,
    turn: TurnChoice,
) -> Result<Option<Body>, BrepError> {
    let mut copy = p3::brep_copy(k, input)?;
    let mapped = map_edges_by_index(input, &copy, edges);
    if mapped.len() != edges.len() {
        return Ok(None);
    }
    let is_chain = match is_concave_chain(k, &mut copy, &mapped) {
        Ok(yes) => yes,
        Err(e) if e.root_cause().is_cancelled() => return Err(e.into()),
        Err(_) => return Ok(None),
    };
    if !is_chain {
        return Ok(None);
    }
    let sizes = vec![size; mapped.len()];
    let (chain, ends, turned) = match chain_off_seams(k, &mut copy, &mapped, &sizes) {
        Ok(Some(off)) => {
            let ends = match concave_chain_ends(k, &mut copy, &off.edges) {
                Ok(e) => e,
                Err(e) if e.root_cause().is_cancelled() => return Err(e.into()),
                Err(_) => return Ok(None),
            };
            (off.edges, ends, off.turned)
        }
        Ok(None) => {
            let ends = match concave_chain_ends(k, &mut copy, &mapped) {
                Ok(e) => e,
                Err(e) if e.root_cause().is_cancelled() => return Err(e.into()),
                Err(_) => return Ok(None),
            };
            (mapped, ends, Vec::new())
        }
        Err(e) if e.root_cause().is_cancelled() => return Err(e.into()),
        Err(_) => return Ok(None),
    };
    if ends.is_empty() {
        return Ok(None);
    }
    match run_blend_pass(k, &mut copy, &chain, size, BlendPassMode::Round(turn), &[], false, false, Some(ends)) {
        Ok(_) => {
            if !turned.is_empty() {
                if let Err(e) = seams_back(k, &mut copy, &turned) {
                    if e.root_cause().is_cancelled() {
                        return Err(e.into());
                    }
                    return Ok(None);
                }
            }
            if check_solid(&copy, "fillet").is_ok() {
                Ok(Some(copy))
            } else {
                Ok(None)
            }
        }
        Err(PassFail { error: BrepError::Cancelled, .. }) => Err(BrepError::Cancelled),
        Err(_) => Ok(None),
    }
}

fn blend(
    k: &mut Kernel,
    b: &mut Body,
    edges: &[EdgeId],
    size: f64,
    fillet_mode: Option<(FilletMode, Option<f64>)>,
) -> Result<(), BrepError> {
    let bevel = fillet_mode.is_none();
    if edges.is_empty() {
        return Err(input("no edges selected"));
    }
    if !matches!(fillet_mode, Some((FilletMode::Chordal, _))) {
        if let Some(fit) = convex_support_radius_limit(k, b, edges, size, bevel)? {
            let what = if bevel { "chamfer" } else { "fillet" };
            let fit_hint = format_fit_hint(fit, size);
            return Err(BrepError::Kernel(format!(
                "the {size} mm {what} does not fit{fit_hint}: a face it runs onto is narrower than that (a smaller size, or more material beside the edge)"
            )));
        }
    }
    let sizes = vec![size; edges.len()];
    // Strip spurious boolean split edges on faces beside picked seam edges so the blend runs
    // through without hitting artificial vertices.
    let (mut work, work_edges, merged_splits) = match without_splits_at_picks(k, b, edges, &sizes) {
        Ok(Some((clean, picks, _))) if !picks.is_empty() => (clean, picks, true),
        Ok(_) => (p3::brep_copy(k, b)?, Vec::new(), false),
        Err(e) if e.root_cause().is_cancelled() => return Err(e.into()),
        Err(_) => (p3::brep_copy(k, b)?, Vec::new(), false),
    };
    let work_edges = if merged_splits {
        work_edges
    } else {
        map_edges_by_index(b, &work, edges)
    };
    let work_sizes = vec![size; work_edges.len()];

    // Multi-edge separate-ends plan (two concave blends separated at a vertex by an opening).
    if work_edges.len() > 1 && matches!(fillet_mode, None | Some((FilletMode::Round, _))) {
        let kind = if bevel { SectionKind::Chamfer } else { SectionKind::Round };
        match separate_end_plan(k, &mut work, &work_edges, &work_sizes, kind) {
            Ok(SeparateEndPlan::Limited { size: fit, .. }) => {
                let what = if bevel { "chamfer" } else { "fillet" };
                let fit_hint = format_fit_hint(fit, size);
                return Err(BrepError::Kernel(format!(
                    "the {size} mm {what} does not fit{fit_hint}: a face it runs onto is narrower than that (a smaller size, or more material beside the edge)"
                )));
            }
            Ok(SeparateEndPlan::Ends(groups)) => {
                let mut sep_body = p3::brep_copy(k, &work)?;
                let sep_mode = if bevel { BlendPassMode::ChamferEqual } else { BlendPassMode::Round(TurnChoice::Mitre) };
                let res = groups.build(k, &mut sep_body, |k, body, es, szs| {
                    let s = szs.first().copied().unwrap_or(size);
                    match run_blend_pass(k, body, es, s, sep_mode, &[], false, false, None) {
                        Ok(_) => Ok(Ok(())),
                        Err(PassFail { error: BrepError::Cancelled, .. }) => Err(makepad_csg_brep::SolidError::cancelled("blend")),
                        Err(f) => Ok(Err(f.error)),
                    }
                });
                match res {
                    Ok(Ok(())) => {
                        *b = sep_body;
                        return Ok(());
                    }
                    Err(e) if e.root_cause().is_cancelled() => return Err(e.into()),
                    _ => {}
                }
            }
            Err(e) if e.root_cause().is_cancelled() => return Err(e.into()),
            _ => {}
        }
    }

    if bevel {
        // On convex edges where two non-planar faces meet (e.g., two cylindrical fillet faces
        // along a beveled corner arc), `ChamferEqual`'s rolling-ball radius `d * tan(theta / 2)`
        // diverges near tangent ends and burns >1s failing before `ChamferLinear` succeeds in tens
        // of ms. Concave union seams keep `ChamferEqual` first.
        if has_convex_two_curved_faces_edge(k, &mut work, &work_edges) {
            match run_blend_pass(k, &mut work, &work_edges, size, BlendPassMode::ChamferLinear, &[], false, false, None) {
                Ok(_) => {
                    *b = work;
                    return Ok(());
                }
                Err(PassFail { error: BrepError::Cancelled, .. }) => return Err(BrepError::Cancelled),
                Err(fail) => return Err(fail.error),
            }
        }
        // Multi-edge chamfers whose Ends meet across an unblended edge: two-pass plan.
        if work_edges.len() > 1 {
            match crossing_end_plan(k, &mut work, &work_edges, &work_sizes, false) {
                Ok(CrossingEndPlan::Passes(passes)) => {
                    let mut cross_body = p3::brep_copy(k, &work)?;
                    let res = passes.build(k, &mut cross_body, |k, body, es, szs| {
                        let s = szs.first().copied().unwrap_or(size);
                        match run_blend_pass(k, body, es, s, BlendPassMode::ChamferEqual, &[], false, false, None) {
                            Ok(_) => Ok(Ok(())),
                            Err(PassFail { error: BrepError::Cancelled, .. }) => Err(makepad_csg_brep::SolidError::cancelled("chamfer")),
                            Err(f) => Ok(Err(f.error)),
                        }
                    });
                    match res {
                        Ok(Ok(())) => {
                            *b = cross_body;
                            return Ok(());
                        }
                        Err(e) if e.root_cause().is_cancelled() => return Err(e.into()),
                        _ => {}
                    }
                }
                Err(e) if e.root_cause().is_cancelled() => return Err(e.into()),
                _ => {}
            }
        }
        // True equal-distance chamfer first; if a tangent-continuous or acute curved union seam
        // fails (e.g. `JoinOffsetsDiffer` across plane+fillet joins or acute offset explosion on
        // curved intersections), fall back cleanly to uniform-offset linear bevel. Skip the
        // fallback when every picked edge is a straight orthogonal plane-plane edge, where both
        // chamfer definitions are geometrically identical.
        let mut attempt = p3::brep_copy(k, &work)?;
        let attempt_edges = map_edges_by_index(&work, &attempt, &work_edges);
        match run_blend_pass(k, &mut attempt, &attempt_edges, size, BlendPassMode::ChamferEqual, &[], false, false, None) {
            Ok(_) => {
                *b = attempt;
                return Ok(());
            }
            Err(PassFail { error: BrepError::Cancelled, .. }) => return Err(BrepError::Cancelled),
            Err(fail) => {
                // Skip redundant `ChamferLinear` fallback when `ChamferEqual` already proved a
                // curvature / width `NoRoom` limit on an orthogonal edge (where both definitions
                // have the exact same offset distance).
                let orthogonal_no_room = matches!(
                    fail.no_room,
                    Some(NoRoomReason::BallDoesNotFit | NoRoomReason::OffsetFolds)
                ) && edges.iter().all(|&e| {
                    crate::tess::edge_convexity_and_cos(k, b, e)
                        .map_or(false, |(_, _, cos_n)| cos_n.abs() < 0.05)
                });
                let worth_linear_fallback = !orthogonal_no_room
                    && (fail.no_room == Some(NoRoomReason::JoinOffsetsDiffer)
                        || has_curved_or_non_orthogonal_edge(k, b, edges));
                if worth_linear_fallback {
                    let mut fallback = p3::brep_copy(k, b)?;
                    let fb_edges = map_edges_by_index(b, &fallback, edges);
                    match run_blend_pass(k, &mut fallback, &fb_edges, size, BlendPassMode::ChamferLinear, &[], false, false, None) {
                        Ok(_) => {
                            *b = fallback;
                            return Ok(());
                        }
                        Err(PassFail { error: BrepError::Cancelled, .. }) => return Err(BrepError::Cancelled),
                        Err(_) => {}
                    }
                }
                return Err(fail.error);
            }
        }
    }

    if let Some((mode, tension)) = fillet_mode {
        match mode {
            FilletMode::Chordal => {
                let mut attempt = p3::brep_copy(k, &work)?;
                let attempt_edges = map_edges_by_index(&work, &attempt, &work_edges);
                let first_err = match run_blend_pass(
                    k,
                    &mut attempt,
                    &attempt_edges,
                    size,
                    BlendPassMode::Chordal(TurnChoice::Auto),
                    &[],
                    false,
                    false,
                    None,
                ) {
                    Ok(_) => {
                        *b = attempt;
                        return Ok(());
                    }
                    Err(PassFail { error: BrepError::Cancelled, .. }) => return Err(BrepError::Cancelled),
                    Err(fail) => fail,
                };
                if first_err.had_swept_turn {
                    let mut mitre_body = p3::brep_copy(k, &work)?;
                    let mitre_edges = map_edges_by_index(&work, &mitre_body, &work_edges);
                    match run_blend_pass(
                        k,
                        &mut mitre_body,
                        &mitre_edges,
                        size,
                        BlendPassMode::Chordal(TurnChoice::Mitre),
                        &[],
                        false,
                        false,
                        None,
                    ) {
                        Ok(_) => {
                            *b = mitre_body;
                            return Ok(());
                        }
                        Err(PassFail { error: BrepError::Cancelled, .. }) => return Err(BrepError::Cancelled),
                        Err(f) => return Err(f.error),
                    }
                }
                return Err(first_err.error);
            }
            FilletMode::G2 | FilletMode::G3 => {
                let order = if mode == FilletMode::G2 { 2 } else { 3 };
                let thumbweight = tension_to_thumbweight(order, tension);
                let mut attempt = p3::brep_copy(k, &work)?;
                let attempt_edges = map_edges_by_index(&work, &attempt, &work_edges);
                return match run_blend_pass(
                    k,
                    &mut attempt,
                    &attempt_edges,
                    size,
                    BlendPassMode::Curvature { order, thumbweight },
                    &[],
                    false,
                    false,
                    None,
                ) {
                    Ok(_) => {
                        *b = attempt;
                        Ok(())
                    }
                    Err(PassFail { error: BrepError::Cancelled, .. }) => Err(BrepError::Cancelled),
                    Err(fail) => Err(fail.error),
                };
            }
            FilletMode::Round => {}
        }
    }

    // Round fillet: try `TurnChoice::Auto` (swept torus turns where valid, mitre elsewhere), with
    // overflow-first 2-pass, mitre fallback when Auto attempted a swept turn, and concave-chain
    // roll-over fallback when a union seam meets an earlier fillet's cliff.
    let may_overflow_first = !merged_splits && work_edges.len() > 1;
    let mut attempt = p3::brep_copy(k, &work)?;
    let attempt_edges = map_edges_by_index(&work, &attempt, &work_edges);
    let first_err = match run_blend_pass(
        k,
        &mut attempt,
        &attempt_edges,
        size,
        BlendPassMode::Round(TurnChoice::Auto),
        &[],
        may_overflow_first,
        false,
        None,
    ) {
        Ok(_) => {
            *b = attempt;
            return Ok(());
        }
        Err(PassFail { error: BrepError::Cancelled, .. }) => return Err(BrepError::Cancelled),
        Err(fail) => {
            if let Some(ref overflowing) = fail.overflow_edges {
                let fresh = p3::brep_copy(k, &work)?;
                match blend_overflow_first(k, &mut attempt, fresh, &attempt_edges, size, TurnChoice::Auto, overflowing, &fail.mitred_edges) {
                    Ok(made) => {
                        *b = made;
                        return Ok(());
                    }
                    Err(BrepError::Cancelled) => return Err(BrepError::Cancelled),
                    Err(_) => {}
                }
            }
            fail
        }
    };

    // If `TurnChoice::Auto` attempted any swept turn and failed, retry with pure `TurnChoice::Mitre`
    // so Auto never refuses a fillet that Mitre builds.
    let mut best_err = first_err.error;
    if first_err.had_swept_turn {
        let mut mitre_body = p3::brep_copy(k, &work)?;
        let mitre_edges = map_edges_by_index(&work, &mitre_body, &work_edges);
        match run_blend_pass(k, &mut mitre_body, &mitre_edges, size, BlendPassMode::Round(TurnChoice::Mitre), &[], false, false, None) {
            Ok(_) => {
                *b = mitre_body;
                return Ok(());
            }
            Err(PassFail { error: BrepError::Cancelled, .. }) => return Err(BrepError::Cancelled),
            Err(f) => best_err = f.error,
        }
    }

    // Concave-chain roll-over fallback (e.g., cylinder/boss union seam meeting an earlier rounded edge).
    if has_end_arc(k, &mut work, &work_edges).unwrap_or(false) {
        if let Some(rolled) = try_roll_over_chain(k, &work, &work_edges, size, TurnChoice::Mitre)? {
            *b = rolled;
            return Ok(());
        }
    }

    Err(best_err)
}

fn format_fit_hint(fit: f64, asked: f64) -> String {
    if !(fit.is_finite() && fit > 0.0 && fit < asked) {
        return String::new();
    }
    let text = if fit < 0.2 {
        format!("{:.2}", (fit * 100.0).floor() / 100.0)
    } else {
        format!("{:.1}", (fit * 10.0).floor() / 10.0)
    };
    format!(" (fits up to {text} mm)")
}

/// True when any picked convex sharp edge lies between two non-planar faces (e.g., two cylindrical
/// fillet faces meeting along a beveled corner arc), where `ChamferEqual`'s rolling-ball radius
/// diverges near tangent ends and `ChamferLinear` should be used directly.
fn has_convex_two_curved_faces_edge(k: &Kernel, b: &mut Body, edges: &[EdgeId]) -> bool {
    use makepad_csg_brep::surface::surface::SurfaceKind;
    use makepad_csg_brep::topology::face::p2 as face2;
    for &e in edges {
        let Ok(faces) = crate::names::edge_faces(b, e) else { continue };
        if faces.len() == 2
            && faces.iter().all(|&f| {
                face2::surface(b, f)
                    .ok()
                    .flatten()
                    .is_some_and(|s| !matches!(s.kind(), SurfaceKind::Plane(_)))
            })
            && matches!(crate::tess::edge_is_convex(k, b, e), Ok((true, false)))
        {
            return true;
        }
    }
    false
}

/// Fast analytic pre-check before launching the blend solver: on any convex sharp edge bordering a
/// curved face (cylinder, sphere, torus, procedural round, or revolved arc) whose inward offset by
/// the blend's rolling ball collapses onto its spine, return the largest fitting size instead of
/// letting `ball_regular` run thousands of surface solves to prove `BallDoesNotFit`.
fn convex_support_radius_limit(
    k: &Kernel,
    b: &mut Body,
    edges: &[EdgeId],
    size: f64,
    bevel: bool,
) -> Result<Option<f64>, BrepError> {
    use makepad_csg_brep::surface::surface::SurfaceKind;
    use makepad_csg_brep::topology::face::p2 as face2;

    let mut limit: Option<f64> = None;
    for &e in edges {
        let Ok(faces) = crate::names::edge_faces(b, e) else { continue };
        if faces.len() != 2 {
            continue;
        }
        let non_planar = [0, 1].map(|i| {
            face2::surface(b, faces[i])
                .ok()
                .flatten()
                .is_some_and(|s| !matches!(s.kind(), SurfaceKind::Plane(_)))
        });
        if !non_planar[0] && !non_planar[1] {
            continue;
        }
        let both_curved = non_planar[0] && non_planar[1];
        let Ok((convex, smooth, cos_n)) = crate::tess::edge_convexity_and_cos(k, b, e) else { continue };
        if !convex || smooth {
            continue;
        }
        // `Round` and `ChamferLinear` (used directly on curved-curved edges) roll a ball of radius
        // `size`. `ChamferEqual` rolls a ball of radius `size * tan(theta / 2)`, which is smaller
        // than `size` only on acute edges (`cos_n < 0`).
        let (eff_size, scale_back) = if bevel && !both_curved && cos_n < -1e-3 {
            let tan_half = ((1.0 + cos_n) / (1.0 - cos_n).max(1e-12)).max(0.0).sqrt();
            (size * tan_half, 1.0 / tan_half.max(1e-6))
        } else {
            (size, 1.0)
        };
        // On a curved-curved intersection edge (e.g., two cylindrical fillet faces meeting along a
        // beveled corner arc), even `size == R` collapses both offsets to intersecting axes; on a
        // plane-curved edge (e.g., a cornered block's top rim), exact `size == R` can still build a
        // sphere corner, so refuse only strictly overflowing sizes (`eff_size > R + 2e-3`).
        let test_r = if both_curved {
            eff_size + 1e-4
        } else {
            (eff_size - 2e-3).max(0.0)
        };
        if test_r <= 0.0 {
            continue;
        }
        for i in 0..2 {
            if !non_planar[i] {
                continue;
            }
            let f = faces[i];
            let Ok(outward) = crate::tess::face_outward(b, f) else { continue };
            let Some(surface) = face2::surface(b, f).ok().flatten() else { continue };
            let inward = if outward { -1.0 } else { 1.0 };
            if matches!(
                surface.kind(),
                SurfaceKind::BSpline(_) | SurfaceKind::SurfOfExtrusion(_)
            ) {
                if let Ok(Some(r_min)) =
                    makepad_csg_brep::blend::fillet_section::wall_plane::wall_inward_min_radius(
                        k,
                        &surface,
                        inward,
                    )
                {
                    if test_r >= r_min {
                        let fit_r = if both_curved { (r_min - 1e-3).max(0.0) } else { r_min };
                        let fit = (fit_r * scale_back).min(size);
                        limit = Some(limit.map_or(fit, |prev| prev.min(fit)));
                    }
                    continue;
                }
            }
            if !surface.offset_collapses(k, inward * test_r, 0.0).unwrap_or(false) {
                continue;
            }
            let (mut lo, mut hi) = (0.0_f64, test_r);
            for _ in 0..18 {
                let mid = 0.5 * (lo + hi);
                if surface.offset_collapses(k, inward * mid, 0.0).unwrap_or(false) {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            let fit_r = if both_curved { (lo - 1e-3).max(0.0) } else { lo };
            let fit = (fit_r * scale_back).min(size);
            limit = Some(limit.map_or(fit, |prev| prev.min(fit)));
        }
    }
    Ok(limit)
}

/// True when any picked edge is non-planar or meets at a non-90° angle (where equal-distance
/// chamfer setbacks differ from uniform-offset linear bevels).
fn has_curved_or_non_orthogonal_edge(_k: &Kernel, b: &Body, edges: &[EdgeId]) -> bool {
    use makepad_csg_brep::surface::surface::SurfaceKind;
    use makepad_csg_brep::topology::face::p2 as face2;
    for &e in edges {
        let Ok(faces) = crate::names::edge_faces(b, e) else { return true };
        if faces.len() != 2 {
            return true;
        }
        let mut normals = Vec::with_capacity(2);
        for f in faces {
            match face2::surface(b, f).ok().flatten().map(|s| s.kind()) {
                Some(SurfaceKind::Plane(p)) => normals.push(p.evaluate_normal()),
                _ => return true,
            }
        }
        let dot = normals[0].dot(normals[1]).abs();
        if dot > 0.05 {
            return true;
        }
    }
    false
}

/// True when a formatted blend error is a clean geometric refusal from `blend_failure` (used by
/// `engine` to skip redundant Exact-mode retries when inputs are verified and zero Fast shortcuts fired).
pub(crate) fn is_blend_geometric_refusal(msg: &str) -> bool {
    (msg.contains("does not fit") && msg.contains("a face it runs onto is narrower than that"))
        || msg.contains("runs into a neighbouring face it cannot trim against")
        || msg.contains("cannot close a corner where the selected edges meet")
        || msg.contains("cannot be built along a selected edge")
        || msg.contains("reaches the end of an edge at the corner")
        || msg.contains("meet on the shared edge")
        || msg.contains("only convex corners can be beveled")
        || msg.contains("edges lie in one plane: there is no corner to cut")
}

#[cfg(test)]
pub(crate) fn is_blend_no_room_msg(msg: &str) -> bool {
    msg.contains("does not fit") && msg.contains("a face it runs onto is narrower than that")
}

/// A failed fillet or chamfer, in the words of the executive's error record when it has one
/// (the kernel's own status alone is a bare "upstream status 1001").
fn blend_failure<O, E>(
    e: makepad_csg_brep::SolidError,
    info: &makepad_csg_brep::blend::fillet_executive::p3::ErrorInfo<O>,
    fit: Option<FitSize<E>>,
    size: f64,
    bevel: bool,
) -> BrepError {
    use makepad_csg_brep::blend::fillet_geom::p1::FilletErrorType as T;
    if e.root_cause().is_cancelled() || e.is_unported() {
        return e.into();
    }
    let what = if bevel { "chamfer" } else { "fillet" };
    let fit_hint = fit.map(|f| format_fit_hint(f.size, size)).unwrap_or_default();
    let why = match info.code {
        c if c == T::NoRoom as i32 => format!("the {size} mm {what} does not fit{fit_hint}: a face it runs onto is narrower than that (a smaller size, or more material beside the edge)"),
        c if c == T::BadMerge as i32 || c == T::BadTrim as i32 || c == T::BadInt as i32 => format!("the {size} mm {what} runs into a neighbouring face it cannot trim against{fit_hint} (often too large for the material beside the edge: try a smaller size)"),
        c if c == T::VertexProblem as i32 || c == T::CornerUnsupported as i32 => format!("the {size} mm {what} cannot close a corner where the selected edges meet"),
        c if c == T::EdgeProblem as i32 => format!("the {size} mm {what} cannot be built along a selected edge"),
        _ => return e.into(),
    };
    let note = info.comment.trim();
    if info.code == T::NoRoom as i32 || note.is_empty() || note == "<no comment>" {
        BrepError::Kernel(why)
    } else {
        BrepError::Kernel(format!("{why} ({note})"))
    }
}

/// Rounds these edges with the requested profile mode (`Round`, `Chordal`, `G2`, `G3`) and
/// optional `tension` (`0.05..=0.95` for `G2`/`G3`; `None` or `0.50` = equal-area circular).
pub fn fillet_with_mode(
    k: &mut Kernel,
    b: &mut Body,
    edges: &[EdgeId],
    radius: f64,
    mode: FilletMode,
    tension: Option<f64>,
) -> Result<(), BrepError> {
    crate::guard::check_entry(k, "fillet")?;
    if radius <= 0.0 {
        return Err(input("a fillet needs a positive radius"));
    }
    blend(k, b, edges, radius, Some((mode, tension)))
}

/// Rounds these edges (standard circular G1 fillet).
pub fn fillet(k: &mut Kernel, b: &mut Body, edges: &[EdgeId], radius: f64) -> Result<(), BrepError> {
    fillet_with_mode(k, b, edges, radius, FilletMode::Round, None)
}

/// Bevels these edges by `size` on each side.
pub fn chamfer(k: &mut Kernel, b: &mut Body, edges: &[EdgeId], size: f64) -> Result<(), BrepError> {
    crate::guard::check_entry(k, "chamfer")?;
    if size <= 0.0 {
        return Err(input("a chamfer needs a positive size"));
    }
    blend(k, b, edges, size, None)
}

/// One sharp edge incident to a corner vertex, oriented outward from the corner.
#[derive(Clone, Debug)]
pub struct CornerIncidentEdge {
    pub id: EdgeId,
    pub length: f64,
    pub is_line: bool,
    pub convex: bool,
    /// Unit tangent leaving the corner along this edge.
    pub dir: [f64; 3],
    /// Polyline samples ordered starting at the corner vertex.
    pub points: Vec<[f64; 3]>,
}

/// A corner vertex of a B-rep body where three or more sharp edges meet.
#[derive(Clone, Debug)]
pub struct CornerVertex {
    pub index: usize,
    pub at: [f64; 3],
    pub edges: Vec<CornerIncidentEdge>,
    /// Indices into `names::faces_of(b)` for the faces meeting at this corner.
    pub face_indices: Vec<usize>,
    pub all_convex: bool,
}

fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale3(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn len3(a: [f64; 3]) -> f64 {
    dot3(a, a).sqrt()
}

fn unit3(a: [f64; 3]) -> Option<[f64; 3]> {
    let l = len3(a);
    (l > 1e-12 && l.is_finite()).then(|| [a[0] / l, a[1] / l, a[2] / l])
}

/// Point and outgoing unit tangent at arc-length `dist` along an edge polyline starting at `pts[0]`.
fn point_and_tangent_at(pts: &[[f64; 3]], is_line: bool, dist: f64) -> Option<([f64; 3], [f64; 3])> {
    if pts.len() < 2 {
        return None;
    }
    if is_line {
        let u = unit3(sub3(pts[pts.len() - 1], pts[0]))?;
        return Some((add3(pts[0], scale3(u, dist)), u));
    }
    let mut acc = 0.0;
    for w in pts.windows(2) {
        let seg = sub3(w[1], w[0]);
        let seg_len = len3(seg);
        if seg_len < 1e-12 {
            continue;
        }
        if acc + seg_len >= dist - 1e-9 {
            let t = ((dist - acc) / seg_len).clamp(0.0, 1.0);
            let p = add3(w[0], scale3(seg, t));
            let u = scale3(seg, 1.0 / seg_len);
            return Some((p, u));
        }
        acc += seg_len;
    }
    None
}

/// Exact circumcenter and circumradius of three non-collinear 3D points.
fn circumcircle3(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> Option<([f64; 3], f64)> {
    let u = sub3(b, a);
    let v = sub3(c, a);
    let w = cross3(u, v);
    let ww = dot3(w, w);
    if ww < 1e-18 {
        return None;
    }
    let uu = dot3(u, u);
    let vv = dot3(v, v);
    let num = add3(scale3(cross3(v, w), uu), scale3(cross3(w, u), vv));
    let o = add3(a, scale3(num, 1.0 / (2.0 * ww)));
    Some((o, len3(sub3(o, a))))
}

/// Orthonormal basis `(u, v)` in the plane perpendicular to unit normal `n` with `u x v = n`.
fn plane_basis(n: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let helper = if n[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let u = unit3(cross3(helper, n)).unwrap_or([1.0, 0.0, 0.0]);
    let v = unit3(cross3(n, u)).unwrap_or([0.0, 1.0, 0.0]);
    (u, v)
}

/// 2D convex hull (CCW, Andrew's monotone chain).
fn convex_hull_2d(pts: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let mut p = pts.to_vec();
    p.sort_by(|a, b| a[0].total_cmp(&b[0]).then_with(|| a[1].total_cmp(&b[1])));
    p.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9);
    if p.len() <= 2 {
        return p;
    }
    let cross2 = |o: [f64; 2], a: [f64; 2], b: [f64; 2]| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
    let mut lower: Vec<[f64; 2]> = Vec::new();
    for &q in &p {
        while lower.len() >= 2 && cross2(lower[lower.len() - 2], lower[lower.len() - 1], q) <= 1e-12 {
            lower.pop();
        }
        lower.push(q);
    }
    let mut upper: Vec<[f64; 2]> = Vec::new();
    for &q in p.iter().rev() {
        while upper.len() >= 2 && cross2(upper[upper.len() - 2], upper[upper.len() - 1], q) <= 1e-12 {
            upper.pop();
        }
        upper.push(q);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// Extract all corner vertices of `b` where 3 or more sharp edges meet.
pub fn body_corners(k: &Kernel, b: &mut Body) -> Result<Vec<CornerVertex>, BrepError> {
    crate::guard::check_entry(k, "body_corners")?;
    let edge_infos = crate::query::edges(k, b)?;
    let faces = crate::names::faces_of(b)?;
    let face_pos = |fid: FaceId| faces.iter().position(|f| *f == fid);

    const CLUSTER_TOL: f64 = 1e-3;
    let mut clusters: Vec<([f64; 3], Vec<(usize, bool)>)> = Vec::new();
    for (ei, e) in edge_infos.iter().enumerate() {
        if e.smooth || e.length < 1e-6 || e.points.len() < 2 {
            continue;
        }
        // Skip closed loops whose endpoints coincide.
        if len3(sub3(e.start, e.end)) < CLUSTER_TOL {
            continue;
        }
        for (at_end, pt) in [(false, e.start), (true, e.end)] {
            if let Some(c) = clusters.iter_mut().find(|(pos, _)| len3(sub3(*pos, pt)) <= CLUSTER_TOL) {
                c.1.push((ei, at_end));
            } else {
                clusters.push((pt, vec![(ei, at_end)]));
            }
        }
    }

    let mut out = Vec::new();
    for (pos, refs) in clusters {
        if refs.len() < 3 {
            continue;
        }
        let mut inc_edges = Vec::with_capacity(refs.len());
        let mut face_indices: Vec<usize> = Vec::new();
        let mut all_convex = true;
        for (ei, at_end) in refs {
            let e = &edge_infos[ei];
            if !e.convex {
                all_convex = false;
            }
            let mut pts = e.points.clone();
            if at_end {
                pts.reverse();
            }
            let dir = if e.shape == crate::query::EdgeShape::Line || pts.len() < 3 {
                unit3(sub3(pts[1], pts[0]))
            } else {
                // Quadratic tangent leaving pts[0] along the curve.
                let t = [0, 1, 2].map(|i| -3.0 * pts[0][i] + 4.0 * pts[1][i] - pts[2][i]);
                unit3(t).or_else(|| unit3(sub3(pts[1], pts[0])))
            };
            let Some(dir) = dir else { continue };
            for fid in crate::names::edge_faces(b, e.id)? {
                if let Some(fi) = face_pos(fid) {
                    if !face_indices.contains(&fi) {
                        face_indices.push(fi);
                    }
                }
            }
            inc_edges.push(CornerIncidentEdge {
                id: e.id,
                length: e.length,
                is_line: e.shape == crate::query::EdgeShape::Line,
                convex: e.convex,
                dir,
                points: pts,
            });
        }
        if inc_edges.len() < 3 {
            continue;
        }
        face_indices.sort_unstable();
        out.push(CornerVertex {
            index: out.len(),
            at: pos,
            edges: inc_edges,
            face_indices,
            all_convex,
        });
    }
    Ok(out)
}

/// Bevels the given corner vertices of `b` by setback `size` mm along each incident edge:
/// planar corner chamfer (`round == false`) or smooth spherical corner dome (`round == true`).
pub fn bevel_vertices(
    k: &mut Kernel,
    mut b: Body,
    corners: &[CornerVertex],
    size: f64,
    round: bool,
) -> Result<Body, BrepError> {
    crate::guard::check_entry(k, "bevel_vertices")?;
    let what = if round { "fillet" } else { "chamfer" };
    if !size.is_finite() || size <= 0.0 {
        return Err(input(format!("a corner {what} needs a positive size")));
    }
    if corners.is_empty() {
        return Err(input("no corner vertices selected"));
    }

    // Validate edge lengths, convexity, and shared-edge overlap across all picked corners up front.
    for c in corners {
        if !c.all_convex {
            return Err(input("this corner is concave: only convex corners can be beveled"));
        }
        for e in &c.edges {
            if size >= e.length - 1e-4 {
                let fit_hint = format_fit_hint((e.length - 0.05).max(0.0), size);
                return Err(input(format!(
                    "the {size} mm corner {what} does not fit{fit_hint}: the distance {size} reaches the end of an edge at the corner ({:.2} mm long)",
                    e.length
                )));
            }
        }
    }
    for i in 0..corners.len() {
        for j in (i + 1)..corners.len() {
            for ei in &corners[i].edges {
                if corners[j].edges.iter().any(|ej| ej.id == ei.id) {
                    if 2.0 * size >= ei.length - 1e-4 {
                        let fit_hint = format_fit_hint((0.5 * ei.length - 0.05).max(0.0), size);
                        return Err(input(format!(
                            "the {size} mm corner {what} does not fit{fit_hint}: the cuts at two corners meet on the shared edge ({:.2} mm long)",
                            ei.length
                        )));
                    }
                }
            }
        }
    }

    // For 3-straight-edge corners, cross-check with Solidcore's exact vertex_chamfer planner.
    let all_three_straight = corners.iter().all(|c| c.edges.len() == 3 && c.edges.iter().all(|e| e.is_line));
    let planned_cuts = if all_three_straight {
        let mut edge_ids: Vec<EdgeId> = Vec::new();
        let mut edge_idx = |id: EdgeId| -> usize {
            if let Some(p) = edge_ids.iter().position(|&x| x == id) {
                p
            } else {
                edge_ids.push(id);
                edge_ids.len() - 1
            }
        };
        let specs: Vec<makepad_csg_brep_ops::vertex_chamfer::Corner> = corners
            .iter()
            .map(|c| makepad_csg_brep_ops::vertex_chamfer::Corner {
                vertex: c.index,
                pick: c.at,
                at: c.at,
                edges: c
                    .edges
                    .iter()
                    .map(|e| makepad_csg_brep_ops::vertex_chamfer::CornerEdge {
                        edge: edge_idx(e.id),
                        far: Some(*e.points.last().unwrap_or(&c.at)),
                    })
                    .collect(),
                distances: [size; 3],
            })
            .collect();
        Some(
            makepad_csg_brep_ops::vertex_chamfer::plan(&specs, 1e-3)
                .map_err(|r| input(r.to_string()))?,
        )
    } else {
        None
    };

    for (ci, c) in corners.iter().enumerate() {
        let v = c.at;
        let mut pts = Vec::with_capacity(c.edges.len());
        let mut tangents = Vec::with_capacity(c.edges.len());
        for e in &c.edges {
            let (p, u) = point_and_tangent_at(&e.points, e.is_line, size)
                .ok_or_else(|| input(format!("the distance {size} reaches the end of an edge at the corner ({:.2} mm long)", e.length)))?;
            pts.push(p);
            tangents.push(u);
        }

        // Cutting plane P: n · p = plane_d, with n pointing outward toward V.
        let (n, plane_d) = if let Some(cuts) = &planned_cuts {
            cuts[ci].plane
        } else if pts.len() == 3 {
            let raw = cross3(sub3(pts[1], pts[0]), sub3(pts[2], pts[0]));
            let mut n = unit3(raw)
                .ok_or_else(|| input("the corner's edges lie in one plane: there is no corner to cut"))?;
            if dot3(n, sub3(v, pts[0])) < 0.0 {
                n = scale3(n, -1.0);
            }
            (n, dot3(n, pts[0]))
        } else {
            let sum_u = c.edges.iter().fold([0.0; 3], |acc, e| add3(acc, e.dir));
            let n = unit3(scale3(sum_u, -1.0))
                .ok_or_else(|| input("the corner's edges lie in one plane: there is no corner to cut"))?;
            let mean_d = pts.iter().map(|p| dot3(n, *p)).sum::<f64>() / (pts.len() as f64);
            (n, mean_d)
        };

        let h_v = dot3(n, v) - plane_d;
        if !(h_v > 1e-4) {
            return Err(input("the corner's edges lie in one plane: there is no corner to cut"));
        }
        if c.edges.iter().any(|e| dot3(n, e.dir) >= -1e-4) {
            return Err(input("this corner is concave: only convex corners can be beveled"));
        }

        let (eu, ev) = plane_basis(n);
        let o_p = sub3(v, scale3(n, h_v));

        if !round {
            // Planar corner chamfer: local prism with exact base on cutting plane P, extruded along +n past V.
            let proj2: Vec<[f64; 2]> = pts
                .iter()
                .map(|p| {
                    let rel = sub3(*p, o_p);
                    [dot3(rel, eu), dot3(rel, ev)]
                })
                .collect();
            let hull = convex_hull_2d(&proj2);
            if hull.len() < 3 {
                return Err(input("the corner's edges lie in one plane: there is no corner to cut"));
            }
            let c2 = [
                hull.iter().map(|q| q[0]).sum::<f64>() / (hull.len() as f64),
                hull.iter().map(|q| q[1]).sum::<f64>() / (hull.len() as f64),
            ];
            let pad = (0.30 * size).clamp(0.35, 1.5);
            let poly3: Vec<Point3> = hull
                .iter()
                .map(|q| {
                    let dx = q[0] - c2[0];
                    let dy = q[1] - c2[1];
                    let r = dx.hypot(dy).max(1e-9);
                    let target_r = (r * 1.35).max(r + pad);
                    let u = c2[0] + dx * (target_r / r);
                    let w = c2[1] + dy * (target_r / r);
                    p3d(add3(o_p, add3(scale3(eu, u), scale3(ev, w))))
                })
                .collect();
            let mut curves = Vec::with_capacity(poly3.len());
            for idx in 0..poly3.len() {
                let a = poly3[idx];
                let z = poly3[(idx + 1) % poly3.len()];
                curves.push(Curve::from(api_curves::create_line_segment(a, z)?));
            }
            let height = h_v + (0.5 * size).max(0.5);
            let prism = create_linear_sweep(k, &refs(&curves), v3d(n), height, true)?;
            b = boolean(k, BoolMode::Difference, b, prism)?;
        } else {
            // Spherical corner round: sphere S(C, R) passing through p_i, cleanly crossing every
            // incident edge with a non-zero angle so a shifted local cylinder minus sphere cuts
            // ONLY the smooth spherical dome off the corner.
            let (o_tri, r_tri) = if pts.len() == 3 {
                circumcircle3(pts[0], pts[1], pts[2])
                    .ok_or_else(|| input("the corner's edges lie in one plane: there is no corner to cut"))?
            } else {
                let proj_pts: Vec<[f64; 3]> = pts
                    .iter()
                    .map(|p| sub3(*p, scale3(n, dot3(n, *p) - plane_d)))
                    .collect();
                let mut o = [0.0; 3];
                for p in &proj_pts {
                    o = add3(o, *p);
                }
                o = scale3(o, 1.0 / (proj_pts.len() as f64));
                let r = proj_pts.iter().map(|p| len3(sub3(*p, o))).fold(0.0_f64, f64::max);
                (o, r)
            };

            let mut s_tan = 0.5 * r_tri;
            for (p, u) in pts.iter().zip(&tangents) {
                let denom = dot3(n, *u);
                if denom < -1e-4 {
                    let si = -dot3(sub3(*p, o_tri), *u) / denom;
                    if si.is_finite() && si > s_tan {
                        s_tan = si;
                    }
                }
            }

            // Use 1.35x the edge-tangency setback so every incident edge enters the sphere cleanly
            // past p_i (zero tangent cusps, zero plane-edge coincidence).
            let mut factor = 1.35;
            let (sphere_c, sphere_r, s_used) = loop {
                let s = factor * s_tan;
                let sc = sub3(o_tri, scale3(n, s));
                let sr = pts.iter().map(|p| len3(sub3(*p, sc))).fold(0.0_f64, f64::max);
                if len3(sub3(v, sc)) > sr + 1e-4 {
                    break (sc, sr, s);
                }
                if factor <= 1.06 {
                    return Err(input("this corner is too flat to round smoothly at this size"));
                }
                factor = (factor - 0.12).max(1.05);
            };

            let mut min_depth_exit = f64::MAX;
            for (p, u) in pts.iter().zip(&tangents) {
                let t_exit = -2.0 * dot3(sub3(*p, sphere_c), *u);
                let dn = -dot3(n, *u);
                if t_exit > 0.0 && dn > 1e-4 {
                    min_depth_exit = min_depth_exit.min(t_exit * dn);
                } else {
                    min_depth_exit = 0.0;
                }
            }
            let has_curved = c.edges.iter().any(|e| !e.is_line);
            let frac = if has_curved { 0.15 } else { 0.25 };
            let shift = if min_depth_exit.is_finite() && min_depth_exit > 1e-4 {
                (frac * min_depth_exit).min(0.12 * size).min(0.5 * s_used)
            } else {
                0.0
            };

            let d_base = (s_used - shift).max(0.0);
            let r_base = (sphere_r * sphere_r - d_base * d_base).max(0.0).sqrt();
            let v_off = len3(sub3(o_p, o_tri));
            let r_prism = r_base.max(v_off + 0.15 * size) + (0.18 * size).clamp(0.2, 0.75);
            let height = shift + h_v + (0.5 * size).max(0.5);
            let base_origin = sub3(o_tri, scale3(n, shift));

            let mut cyl = prim::create_cylinder(k, Point3::ZERO, r_prism, height)?;
            place_frame(k, &mut cyl, base_origin, eu, ev)?;
            let sph = prim::create_sphere(k, p3d(sphere_c), sphere_r)?;
            let cap_tool = boolean(k, BoolMode::Difference, cyl, sph)?;
            b = boolean(k, BoolMode::Difference, b, cap_tool)?;
        }
    }

    check_solid(&b, what)?;
    Ok(b)
}

/// Hollows a body, walls `thickness` inward, leaving these faces open (none: a closed cavity).
/// A wall the part has no room for is refused, with where: the kernel trims inner faces that ran
/// past each other into a closed solid of the wrong shape ([`crossed`]), and never builds one
/// thicker than that. Nor does a shell that kept the part solid inside get out ([`shell_wrong`]):
/// it is refused too, in the same words, and so is one the checks cannot read.
///
/// Cost of the checks, on the B-rep worker: one exact volume and area of the shell, and
/// [`crossed`]'s tessellation and nearest-face searches.
pub fn shell(k: &mut Kernel, b: &Body, thickness: f64, open: &[FaceId]) -> Result<Body, BrepError> {
    crate::guard::check_entry(k, "shell")?;
    if thickness <= 0.0 {
        return Err(input("a shell needs a positive thickness"));
    }
    // Convex edges extended, as upstream's `SmApiShellBrepFull` offsets (its ops' shell): without
    // that the kernel builds a non-manifold body for a vase open at its top
    // (`a_lofted_vase_shells_open_at_its_top_as_upstream_does`).
    let options = ShellOptions { offset: OffsetOptions { distance: -thickness, extend_convex_edges: true, merge_results: true }, ..ShellOptions::default() };
    let mut out = match shell_brep_simple(k, b, options, open) {
        Ok(out) => out,
        Err(e) if e.root_cause().is_cancelled() || e.is_unported() => return Err(e.into()),
        Err(e) => {
            // a wall past half the part's thinnest extent is too thick wherever it is; any other
            // failure is the offset's own
            let bb = brep_bounding_box(k, b, true)?;
            let (lo, hi) = (bb.min(), bb.max());
            let thinnest = (hi.x - lo.x).min(hi.y - lo.y).min(hi.z - lo.z);
            if 2.0 * thickness >= thinnest {
                return Err(input(format!("a wall of {} is thicker than the part allows: it is {} across at its thinnest", mm(thickness), mm(thinnest))));
            }
            return Err(shell_refused(k, b, open, thickness, ShellWrong::Failed(e.to_string()))?);
        }
    };
    check_solid(&out, "shell")?;
    let wrong = match shell_wrong(k, b, open, &mut out, thickness) {
        Ok(None) => return Ok(out),
        Ok(Some(wrong)) => wrong,
        // a shell the checks cannot read (a face the merge left without area) is no shell either
        Err(BrepError::Kernel(e)) => ShellWrong::Unreadable(e),
        Err(e) => return Err(e),
    };
    Err(shell_refused(k, b, open, thickness, wrong)?)
}

/// How far over a round's radius a wall is "just over" it. The round's inward offset collapses,
/// and the offsets of the faces beside it meet just inside their own edges, leaving slivers as
/// wide as the wall is over the round; the merge can keep those for the walls, fail, or cross.
/// Measured on rounded housings 60-140 mm with 1 and 4 mm top rounds: walls 0.05-0.3 mm over
/// the round fail at some size each, walls 0.5 mm over and walls equal to it build at all.
const JUST_OVER_ROUND: f64 = 0.5;

/// The accuracy of [`shell_wrong`]'s volume and area.
const SHELL_CHECK_ACCURACY: f64 = 1e-3;

/// What is wrong with a shell the kernel built, or that it failed.
enum ShellWrong {
    /// The kernel failed: its words.
    Failed(String),
    /// The built shell could not be measured: the kernel's words.
    Unreadable(String),
    /// More volume than its wall can hold: the part stayed solid inside.
    Solid,
    /// Inner faces nearer than the wall to the part's at this point, by this face of the part.
    Crossed([f64; 3], Option<FaceId>),
}

/// What is wrong with `out`, `b` shelled `t` inward with `open` left open; `None`: nothing.
///
/// A shell's volume is the integral, over the wall, of the area of the surfaces between its
/// outer and inner faces: about the wall times the mean of their areas, so about half the wall
/// times its whole area (open rims included), for flat, convex and concave walls alike (at most
/// that mean where the area changes evenly, as it does on planes, cylinders and spheres). One
/// over the wall times its whole area kept the part solid inside: the merge kept slivers of its
/// inner walls in place of the walls (a housing 80-120 mm across shelled 1.2 mm on a 1 mm top
/// round came out 10 times too heavy, its open face uncut).
///
/// The bound has a factor of two to spare, so the volume and area are integrated coarsely
/// ([`SHELL_CHECK_ACCURACY`]).
fn shell_wrong(k: &mut Kernel, b: &Body, open: &[FaceId], out: &mut Body, t: f64) -> Result<Option<ShellWrong>, BrepError> {
    let (volume, area) = crate::query::volume_area(k, out, SHELL_CHECK_ACCURACY)?;
    if volume > t * area {
        return Ok(Some(ShellWrong::Solid));
    }
    Ok(crossing(k, b, open, out, t)?.map(|(at, face)| ShellWrong::Crossed(at, face)))
}

/// The refusal of `b` shelled `t` inward, in words a person can act on. A round the wall is just
/// over ([`JUST_OVER_ROUND`]) is the reason when the shell failed, stayed solid or crossed at it;
/// a round thinner still is named when the shell failed or stayed solid; otherwise the crossing,
/// or the kernel's own words.
fn shell_refused(k: &Kernel, b: &Body, open: &[FaceId], t: f64, wrong: ShellWrong) -> Result<BrepError, BrepError> {
    let just_over = |r: f64| t >= r - 1e-6 && t < r + JUST_OVER_ROUND;
    let just_over_words = |r: f64, at: [f64; 3]| {
        format!("a wall of {} is just over the {} round at {}: a shell cannot be built that close to a round's radius; a wall of {} or less, or {} or more, can", mm(t), mm(r), point(at), mm(r), mm(r + JUST_OVER_ROUND))
    };
    // the rounds a wall would hollow (an open face's own rounding is no wall): the one the wall
    // is just over, else the tightest
    let (mut over, mut tightest): (Option<(f64, [f64; 3])>, Option<(f64, [f64; 3])>) = (None, None);
    for f in makepad_csg_brep::topology::brep::p1::faces(b, None)? {
        if open.contains(&f) {
            continue;
        }
        if let Some((r, at)) = crate::tess::convex_radius(k, b, f)? {
            if just_over(r) && over.is_none_or(|(near, _)| r > near) {
                over = Some((r, at));
            }
            if tightest.is_none_or(|(least, _)| r < least) {
                tightest = Some((r, at));
            }
        }
    }
    let words = match wrong {
        ShellWrong::Crossed(at, face) => match face.map(|f| crate::tess::convex_radius(k, b, f)).transpose()?.flatten() {
            Some((r, _)) if just_over(r) => just_over_words(r, at),
            _ => format!("a wall of {} is thicker than the part allows at {}: its inside faces would cross there", mm(t), point(at)),
        },
        wrong => match (over, tightest) {
            (Some((r, at)), _) => just_over_words(r, at),
            (None, Some((r, at))) if r <= t + 1e-6 => format!("a wall of {} is thicker than the {} round at {} allows: its inside would turn inside out there", mm(t), mm(r), point(at)),
            _ => match wrong {
                ShellWrong::Failed(e) => format!("a wall of {} could not be made in this part (the kernel's inward offset failed: {e})", mm(t)),
                ShellWrong::Unreadable(e) => format!("a wall of {} could not be made in this part (the kernel's shell could not be measured: {e})", mm(t)),
                _ => format!("a wall of {} could not be made in this part: the kernel's shell stayed solid inside", mm(t)),
            },
        },
    };
    Ok(input(words))
}

/// The body offset by `distance` (negative shrinks). An offset whose faces would run past each
/// other is refused, with where ([`crossed`]).
pub fn offset(k: &mut Kernel, b: &mut Body, distance: f64) -> Result<Body, BrepError> {
    crate::guard::check_entry(k, "offset")?;
    let options = OffsetOptions { distance, extend_convex_edges: false, merge_results: true };
    let mut out = offset_brep_simple(k, b, options)?;
    check_solid(&out, "offset")?;
    if let Some(at) = crossed(k, b, &[], &mut out, distance.abs())? {
        return Err(input(format!("an offset of {} is more than the part allows at {}: its faces would cross there", mm(distance), point(at))));
    }
    Ok(out)
}

/// Millimetres in words: `15.6 mm`.
fn mm(v: f64) -> String {
    let s = format!("{v:.3}");
    format!("{} mm", s.trim_end_matches('0').trim_end_matches('.'))
}

/// A point in words: `[4.4 7.8 5.6]`.
fn point(p: [f64; 3]) -> String {
    format!("[{:.1} {:.1} {:.1}]", p[0] + 0.0, p[1] + 0.0, p[2] + 0.0)
}

/// Where `out`, made from `b` by moving its faces `t` (a shell's walls, an offset), comes nearer
/// than `t` to `b`'s faces: faces moved past each other there (a wall thicker than the part, an
/// inward offset deeper than it), and the kernel trimmed them into a closed solid of another shape,
/// one that passes [`check_solid`]. `None`: every moved face stays `t` from `b`.
///
/// Sampled at `out`'s vertices and a point inside each of its faces, against `b`'s triangles
/// within a chord of a tenth of `t`, give or take two chords. A sample on `b`'s surface is a face
/// that did not move (an outer face, a shell's rim on an open face); `open` faces are no walls,
/// so nothing is measured from them.
///
/// One thinning is the shape's own, not a crossing: where a wall runs tangent onto a flat open
/// face (a round at the rim), the outside curls into the rim and the wall tapers to it. A sample
/// whose nearest wall point is on that rim, straight under it (against the open face's normal),
/// is that taper and passes. Anything else nearer than `t`, the rim's neighbourhood included,
/// is a crossing.
///
/// Cost: one tessellation of `b`, and two nearest-triangle searches per sample (O(triangles)
/// each, most rejected by their box); with open faces, the rim's edges sampled once and one
/// distance to them per sample nearer than `t`.
pub fn crossed(k: &mut Kernel, b: &Body, open: &[FaceId], out: &mut Body, t: f64) -> Result<Option<[f64; 3]>, BrepError> {
    crate::guard::check_entry(k, "crossed")?;
    Ok(crossing(k, b, open, out, t)?.map(|(at, _)| at))
}

/// [`crossed`], with the face of `b` nearest the crossing (none if the mesh named no face of it).
fn crossing(k: &mut Kernel, b: &Body, open: &[FaceId], out: &mut Body, t: f64) -> Result<Option<([f64; 3], Option<FaceId>)>, BrepError> {
    use makepad_csg_brep::query::api_queries::{face_internal_point, vertex_get_point};
    use makepad_csg_brep::topology::brep::p1;
    let chord = (t / 10.0).clamp(0.01, 0.2);
    let slack = 2.0 * chord + 1e-6;
    let mut copy = b.clone_standing_for_self()?;
    let mesh = crate::tess::tessellate(k, &mut copy, &crate::tess::TessOptions { chord, ..crate::tess::TessOptions::default() })?;
    let open: Vec<u32> = open.iter().map(|f| f.index() as u32).collect();
    let mut samples = Vec::new();
    for v in p1::vertices(out, None)? {
        let p = vertex_get_point(out, v)?;
        samples.push([p.x, p.y, p.z]);
    }
    for f in p1::faces(out, None)? {
        let p = face_internal_point(k, out, f)?;
        samples.push([p.x, p.y, p.z]);
    }
    // the rims: each flat open face's edges with a wall, as segments, with its outward normal
    let mut rims: Vec<([f64; 3], [f64; 3], [f64; 3])> = Vec::new();
    if !open.is_empty() {
        let mut copy = b.clone_standing_for_self()?;
        let mut flat = Vec::new();
        // The first matching face supplies an edge's normal, so keep body face order.
        for id in p1::faces(&copy, None)? {
            let index = id.index() as u32;
            if !open.contains(&index) {
                continue;
            }
            if let (_, Some(normal)) = crate::tess::face_kind(k, &mut copy, id)? {
                flat.push((index, normal));
            }
        }
        for e in p1::edges(b, None)? {
            let faces: Vec<u32> = crate::names::edge_faces(b, e)?.into_iter().map(|f| f.index() as u32).collect();
            let Some(&(_, n)) = flat.iter().find(|(f, _)| faces.contains(f)) else { continue };
            if faces.iter().all(|f| open.contains(f)) {
                continue;
            }
            let Some(points) = crate::query::sampled(k, b, e, 64)? else { continue };
            rims.extend(points.windows(2).map(|w| (w[0], w[1], n)));
        }
    }
    let taper = |p: [f64; 3], wall: f64| {
        rims.iter().any(|&(a, c, n)| {
            let r = crate::query::on_segment(p, a, c);
            let v = [p[0] - r[0], p[1] - r[1], p[2] - r[2]];
            let d = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            (d - wall).abs() <= slack && d > 0.0 && -(v[0] * n[0] + v[1] * n[1] + v[2] * n[2]) / d >= 0.95
        })
    };
    for p in samples {
        let Some((face, d)) = crate::query::nearest_face(&mesh.mesh, &mesh.tri_face, p) else { continue };
        if d <= slack {
            continue;
        }
        let (by, wall) = if open.contains(&face) {
            crate::query::nearest_where(&mesh.mesh, &mesh.tri_face, p, |f| !open.contains(&f)).map_or((None, f64::INFINITY), |(f, d)| (Some(f), d))
        } else {
            (Some(face), d)
        };
        if wall < t - slack && !taper(p, wall) {
            let by = match by {
                Some(by) => p1::faces(b, None)?.into_iter().find(|f| f.index() as u32 == by),
                None => None,
            };
            return Ok(Some((p, by)));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod seam_blend_tests {
    use super::*;
    use crate::names;
    use crate::query;

    fn make_union_with_seams(k: &mut Kernel, a: Body, b: Body) -> (Body, Vec<EdgeId>) {
        let a_copy = p3::brep_copy(k, &a).unwrap();
        let b_copy = p3::brep_copy(k, &b).unwrap();
        let na = vec![names::Names::new(); names::faces_of(&a).unwrap().len()];
        let nb = vec![names::Names::new(); names::faces_of(&b).unwrap().len()];
        let mut u = boolean(k, BoolMode::Union, a, b).unwrap();
        let step = names::Step { key: [7u8; 32], offset: 0.0, shell: 0.0, blend: None, vertex_bevel: None, boolean: true };
        let mut inputs = vec![a_copy, b_copy];
        let in_names = vec![na, nb];
        let unames = names::carry(k, &mut u, &mut inputs, &in_names, &step).unwrap();
        let seams = names::seam_edges(&u, &unames, None).unwrap();
        let edges_info = query::edges(k, &mut u).unwrap();
        let sharp_seams: Vec<EdgeId> = seams
            .into_iter()
            .filter(|id| edges_info.iter().find(|e| e.id == *id).is_some_and(|e| !e.smooth))
            .collect();
        (u, sharp_seams)
    }

    fn blend_copy(k: &mut Kernel, u: &Body, seams: &[EdgeId], size: f64, is_chamfer: bool) -> Result<(), BrepError> {
        let mut b = p3::brep_copy(k, u)?;
        let mapped = map_edges_by_index(u, &b, seams);
        if is_chamfer {
            chamfer(k, &mut b, &mapped, size)
        } else {
            fillet(k, &mut b, &mapped, size)
        }
    }

    #[test]
    fn union_seam_blends_equal_chamfer_fallback_fit_hint_and_cone_names() {
        std::thread::Builder::new()
            .stack_size(crate::guard::stack_size())
            .spawn(|| {
                let mut k = new_kernel(Modelling::Fast);
                let mk_rbox = |k: &mut Kernel, at: [f64; 3]| {
                    let mut b = make_box(k, [20.0, 20.0, 20.0]).unwrap();
                    let all: Vec<EdgeId> = makepad_csg_brep::topology::brep::p1::edges(&b, None).unwrap();
                    fillet(k, &mut b, &all, 1.0).unwrap();
                    place(k, &mut b, at, [0.0; 3]).unwrap();
                    b
                };

                // 1. Rounded box + cylinder on bed: equal-distance chamfer succeeds all the way to 3.5 mm.
                let a1 = mk_rbox(&mut k, [0.0; 3]);
                let mut cyl = make_cylinder(&mut k, 10.0, 20.0).unwrap();
                place(&mut k, &mut cyl, [12.0, 0.0, -4.0], [0.0; 3]).unwrap();
                let (u_bc, seams_bc) = make_union_with_seams(&mut k, a1, cyl);
                assert!(!seams_bc.is_empty());
                blend_copy(&mut k, &u_bc, &seams_bc, 1.0, false).expect("rbox+cyl fillet 1mm");
                blend_copy(&mut k, &u_bc, &seams_bc, 3.5, true).expect("rbox+cyl equal-distance chamfer 3.5mm");

                // 2. Rounded box + rounded box on bed: chamfer falls back cleanly across tangent plane+fillet join,
                //    and overflowing fillet reports exact fit_size hint.
                let a2 = mk_rbox(&mut k, [0.0; 3]);
                let b2 = mk_rbox(&mut k, [12.0, 0.0, -8.0]);
                let (u_bb, seams_bb) = make_union_with_seams(&mut k, a2, b2);
                assert!(!seams_bb.is_empty());
                blend_copy(&mut k, &u_bb, &seams_bb, 2.0, false).expect("rbox+rbox fillet 2mm");
                blend_copy(&mut k, &u_bb, &seams_bb, 3.5, true).expect("rbox+rbox chamfer 3.5mm");
                let err = blend_copy(&mut k, &u_bb, &seams_bb, 3.5, false).unwrap_err();
                let msg = err.to_string();
                assert!(is_blend_no_room_msg(&msg), "expected clean NoRoom message: {msg}");
                assert!(msg.contains("fits up to 2.3 mm"), "expected fit_size hint in message: {msg}");

                // 3. Rounded box + cylinder on top: reports exact 2.9 mm fit hint on 3.5 mm overflow.
                let a3 = mk_rbox(&mut k, [0.0; 3]);
                let mut top_cyl = make_cylinder(&mut k, 6.0, 20.0).unwrap();
                place(&mut k, &mut top_cyl, [0.0, 14.0, 0.0], [0.0; 3]).unwrap();
                let (u_top, seams_top) = make_union_with_seams(&mut k, a3, top_cyl);
                blend_copy(&mut k, &u_top, &seams_top, 2.5, false).expect("rbox+cyl_top fillet 2.5mm");
                blend_copy(&mut k, &u_top, &seams_top, 2.5, true).expect("rbox+cyl_top chamfer 2.5mm");
                let err_top = blend_copy(&mut k, &u_top, &seams_top, 3.5, true).unwrap_err().to_string();
                assert!(err_top.contains("fits up to 2.9 mm"), "expected 2.9 mm fit hint: {err_top}");

                // 4. Rounded box + sphere on bed: both fillet and chamfer succeed at 2.0 mm.
                let a4 = mk_rbox(&mut k, [0.0; 3]);
                let mut sph = make_sphere(&mut k, 10.0).unwrap();
                place(&mut k, &mut sph, [12.0, 0.0, 0.0], [0.0; 3]).unwrap();
                let (u_bs, seams_bs) = make_union_with_seams(&mut k, a4, sph);
                blend_copy(&mut k, &u_bs, &seams_bs, 2.0, false).expect("rbox+sph_bed fillet 2mm");
                blend_copy(&mut k, &u_bs, &seams_bs, 2.0, true).expect("rbox+sph_bed chamfer 2mm");

                // 5. Perpendicular crossing cylinders: curved saddle seam fillet, chamfer, and fit hint.
                let c1 = make_cylinder(&mut k, 10.0, 20.0).unwrap();
                let mut c2 = make_cylinder(&mut k, 7.0, 28.0).unwrap();
                place(&mut k, &mut c2, [0.0; 3], [90.0, 0.0, 0.0]).unwrap();
                let (u_cc, seams_cc) = make_union_with_seams(&mut k, c1, c2);
                assert!(!seams_cc.is_empty());
                blend_copy(&mut k, &u_cc, &seams_cc, 2.0, false).expect("cyl+cyl_cross fillet 2mm");
                blend_copy(&mut k, &u_cc, &seams_cc, 2.0, true).expect("cyl+cyl_cross chamfer 2mm");
                let err_cc = blend_copy(&mut k, &u_cc, &seams_cc, 3.5, false).unwrap_err().to_string();
                assert!(err_cc.contains("fits up to 2.9 mm"), "expected 2.9 mm fit hint on cyl+cyl: {err_cc}");
                blend_copy(&mut k, &u_cc, &seams_cc, 2.9, false).expect("the hinted size builds on cyl+cyl");

                // 6. 3D offset boxes: multi-plane L-shaped union seam fillet and equal-distance chamfer.
                let sb1 = make_box(&mut k, [20.0, 20.0, 20.0]).unwrap();
                let mut sb2 = make_box(&mut k, [20.0, 20.0, 20.0]).unwrap();
                place(&mut k, &mut sb2, [12.0, 8.0, -8.0], [0.0; 3]).unwrap();
                let (u_sb, seams_sb) = make_union_with_seams(&mut k, sb1, sb2);
                blend_copy(&mut k, &u_sb, &seams_sb, 3.5, false).expect("sbox+sbox_3d fillet 3.5mm");
                blend_copy(&mut k, &u_sb, &seams_sb, 3.5, true).expect("sbox+sbox_3d chamfer 3.5mm");
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn lens_crescent_and_rect_region_seams_fillet_and_chamfer_watertight() {
        use makepad_csg_cad::{Seg, Shape, Sketch};
        let measure_watertight = |k: &Kernel, b: &mut Body| -> (f64, usize) {
            let mesh = crate::tess::tessellate(k, b, &crate::tess::TessOptions::default()).unwrap();
            let mut vol = 0.0;
            let mut directed = std::collections::HashMap::<(u32, u32), i32>::new();
            for tri in &mesh.mesh.triangles {
                let (a, p, c) = (
                    mesh.mesh.vertices[tri[0] as usize],
                    mesh.mesh.vertices[tri[1] as usize],
                    mesh.mesh.vertices[tri[2] as usize],
                );
                vol += (a.x * (p.y * c.z - p.z * c.y) + a.y * (p.z * c.x - p.x * c.z) + a.z * (p.x * c.y - p.y * c.x)) / 6.0;
                for (u0, v0) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
                    if u0 < v0 {
                        *directed.entry((u0, v0)).or_default() += 1;
                    } else {
                        *directed.entry((v0, u0)).or_default() -= 1;
                    }
                }
            }
            let open = directed.values().filter(|&&n| n != 0).count();
            (vol, open)
        };
        std::thread::Builder::new()
            .stack_size(crate::guard::stack_size())
            .spawn(move || {
                let mut k = new_kernel(Modelling::Exact);
                let frame = Frame { origin: [0.0, 0.0, 0.0], u: [1.0, 0.0, 0.0], v: [0.0, 0.0, -1.0] };

                // 1. Overlapping-circle lens (35 mm) + left crescent (12 mm) regions merged into one solid.
                let lens_sk = Sketch::new(vec![Shape::Path {
                    start: [96.0, 109.209],
                    segs: vec![
                        Seg::ArcThrough { to: [96.0, 70.791], through: [87.0, 90.0] },
                        Seg::ArcThrough { to: [96.0, 109.209], through: [105.0, 90.0] },
                    ],
                }]);
                let cresc_sk = Sketch::new(vec![Shape::Path {
                    start: [96.0, 109.209],
                    segs: vec![
                        Seg::ArcThrough { to: [55.0, 90.0], through: [69.393, 112.638] },
                        Seg::ArcThrough { to: [96.0, 70.791], through: [69.393, 67.362] },
                        Seg::ArcThrough { to: [96.0, 109.209], through: [87.0, 90.0] },
                    ],
                }]);
                let op1 = extrude(&mut k, &lens_sk, &frame, [0.0, 1.0, 0.0], 35.0).unwrap();
                let op2 = extrude(&mut k, &cresc_sk, &frame, [0.0, 1.0, 0.0], 12.0).unwrap();
                let (mut u, seams) = make_union_with_seams(&mut k, op1, op2);
                assert_eq!(seams.len(), 1, "merged lens+crescent exposes its concave arc seam");
                let (sharp_vol, sharp_open) = measure_watertight(&k, &mut u);
                assert_eq!(sharp_open, 0);

                let mut prev_f = sharp_vol;
                let mut prev_c = sharp_vol;
                for size in [1.0_f64, 2.0, 4.0, 8.0] {
                    let mut bf = p3::brep_copy(&mut k, &u).unwrap();
                    let mf = map_edges_by_index(&u, &bf, &seams);
                    fillet(&mut k, &mut bf, &mf, size).unwrap_or_else(|e| panic!("lens+crescent fillet {size}mm failed: {e}"));
                    // Verify no face has inverted loop orientation and the tessellated solid is 100% watertight.
                    for f in bf.face_list().to_vec() {
                        let mut alist = makepad_csg_brep::geom::assert_array::AssertArray::new();
                        let ftol = bf.face(f).map(|fc| fc.tolerance).unwrap_or(k.tolerances.zone_tol_3d);
                        let _ = makepad_csg_brep::topology::trimming_tools::check_face(&k, &mut bf, f, ftol, Some(&mut alist), true);
                        assert!(
                            !alist.reports().iter().any(|r| r.message.as_deref() == Some("Face Loop has bad orientation")),
                            "lens+crescent fillet {size}mm must not leave inverted loop orientations on {f:?}"
                        );
                    }
                    let (vf, of) = measure_watertight(&k, &mut bf);
                    assert_eq!(of, 0, "lens+crescent fillet {size}mm must be watertight");
                    assert!(vf > prev_f + 5.0, "concave fillet {size}mm must add material: prev={prev_f:.2} now={vf:.2}");
                    prev_f = vf;

                    let mut bc = p3::brep_copy(&mut k, &u).unwrap();
                    let mc = map_edges_by_index(&u, &bc, &seams);
                    chamfer(&mut k, &mut bc, &mc, size).unwrap_or_else(|e| panic!("lens+crescent chamfer {size}mm failed: {e}"));
                    let (vc, oc) = measure_watertight(&k, &mut bc);
                    assert_eq!(oc, 0, "lens+crescent chamfer {size}mm must be watertight");
                    assert!(vc > prev_c + 10.0, "concave chamfer {size}mm must add material: prev={prev_c:.2} now={vc:.2}");
                    prev_c = vc;
                }

                // 2. Overlapping rectangle regions (shared corner & step): L-shaped seam fillet & chamfer.
                let r1 = Sketch::new(vec![Shape::Polygon {
                    points: vec![[0.0, 0.0], [30.0, 0.0], [30.0, 20.0], [0.0, 20.0]],
                    fillet: 0.0,
                }]);
                let r2 = Sketch::new(vec![Shape::Polygon {
                    points: vec![[30.0, 0.0], [50.0, 0.0], [50.0, 30.0], [20.0, 30.0], [20.0, 20.0], [30.0, 20.0]],
                    fillet: 0.0,
                }]);
                let ro1 = extrude(&mut k, &r1, &frame, [0.0, 1.0, 0.0], 25.0).unwrap();
                let ro2 = extrude(&mut k, &r2, &frame, [0.0, 1.0, 0.0], 10.0).unwrap();
                let (mut ru, rseams) = make_union_with_seams(&mut k, ro1, ro2);
                assert!(!rseams.is_empty(), "stepped rect regions expose concave seam");
                let (rsharp_vol, rsharp_open) = measure_watertight(&k, &mut ru);
                assert_eq!(rsharp_open, 0);
                for (is_ch, kind) in [(false, "fillet"), (true, "chamfer")] {
                    for size in [1.0_f64, 3.0] {
                        let mut rb = p3::brep_copy(&mut k, &ru).unwrap();
                        let rm = map_edges_by_index(&ru, &rb, &rseams);
                        let res = if is_ch { chamfer(&mut k, &mut rb, &rm, size) } else { fillet(&mut k, &mut rb, &rm, size) };
                        res.unwrap_or_else(|e| panic!("rect region {kind} {size}mm failed: {e}"));
                        let (rv, ro) = measure_watertight(&k, &mut rb);
                        assert_eq!(ro, 0, "rect region {kind} {size}mm must be watertight");
                        assert!(rv > rsharp_vol + 2.0, "rect region concave {kind} {size}mm adds material");
                    }
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn large_unequal_circle_region_seam_skips_smooth_tangent_edges_and_reaches_full_step_height() {
        use makepad_csg_cad::{Seg, Shape, Sketch};
        use makepad_csg_graph::edges::{EdgeFilter, EdgeSel};
        std::thread::Builder::new()
            .stack_size(crate::guard::stack_size())
            .spawn(move || {
                let mut k = new_kernel(Modelling::Exact);
                let frame = Frame { origin: [0.0, 0.0, 0.0], u: [1.0, 0.0, 0.0], v: [0.0, 0.0, -1.0] };
                // Unequal overlapping circles (r1=119.436, r2=112.721), heights 94.6 mm & 44.6 mm (step 50 mm).
                let lens = Sketch::new(vec![Shape::Path {
                    start: [700.409, 76.27],
                    segs: vec![
                        Seg::ArcThrough { to: [700.409, -68.27], through: [675.893, 4.0] },
                        Seg::ArcThrough { to: [700.409, 76.27], through: [726.685, 4.0] },
                    ],
                }]);
                let cresc = Sketch::new(vec![Shape::Path {
                    start: [700.409, 76.27],
                    segs: vec![
                        Seg::ArcThrough { to: [700.409, -68.27], through: [726.685, 4.0] },
                        Seg::ArcThrough { to: [914.765, 4.0], through: [833.538, -109.106] },
                        Seg::ArcThrough { to: [700.409, 76.27], through: [833.538, 117.106] },
                    ],
                }]);
                let op1 = extrude(&mut k, &lens, &frame, [0.0, 1.0, 0.0], 94.6).unwrap();
                let op2 = extrude(&mut k, &cresc, &frame, [0.0, 1.0, 0.0], 44.6).unwrap();
                let a_copy = p3::brep_copy(&mut k, &op1).unwrap();
                let b_copy = p3::brep_copy(&mut k, &op2).unwrap();
                let na = vec![names::Names::new(); names::faces_of(&op1).unwrap().len()];
                let nb = vec![names::Names::new(); names::faces_of(&op2).unwrap().len()];
                let mut u = boolean(&mut k, BoolMode::Union, op1, op2).unwrap();
                let step = names::Step { key: [3u8; 32], offset: 0.0, shell: 0.0, blend: None, vertex_bevel: None, boolean: true };
                let mut inputs = vec![a_copy, b_copy];
                let in_names = vec![na, nb];
                let unames = names::carry(&mut k, &mut u, &mut inputs, &in_names, &step).unwrap();

                // `select_edges` with `{seam: true}` must skip the 2 near-tangent vertical co-cylindrical edges
                // and pick only the 1 sharp concave horizontal arc edge.
                let sel = EdgeSel {
                    any: vec![EdgeFilter { seam: true, ..EdgeFilter::default() }],
                    named: Vec::new(),
                };
                let mut taken = Vec::new();
                let picked = crate::engine::select_edges(&k, &mut u, &sel, Some(&unames), None, &mut taken).unwrap();
                assert_eq!(picked.len(), 1, "only the 1 sharp concave seam arc should be selected, not smooth co-cylindrical walls");

                let (v0, _) = crate::query::volume_area(&k, &mut u, 1e-4).unwrap();
                for (is_ch, kind) in [(false, "fillet"), (true, "chamfer")] {
                    let mut prev = v0;
                    for size in [10.0_f64, 25.0, 45.0] {
                        let mut b = p3::brep_copy(&mut k, &u).unwrap();
                        let mapped = map_edges_by_index(&u, &b, &picked);
                        let res = if is_ch { chamfer(&mut k, &mut b, &mapped, size) } else { fillet(&mut k, &mut b, &mapped, size) };
                        res.unwrap_or_else(|e| panic!("large {kind} {size}mm failed: {e}"));
                        let (vol, _) = crate::query::volume_area(&k, &mut b, 1e-4).unwrap();
                        assert!(vol > prev + 1000.0, "large {kind} {size}mm must substantially increase concave volume: prev={prev:.0} now={vol:.0}");
                        let tm = crate::tess::tessellate(&k, &mut b, &crate::tess::TessOptions::default()).unwrap();
                        let mut directed = std::collections::HashMap::<(u32, u32), i32>::new();
                        for tri in &tm.mesh.triangles {
                            for (a, c) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
                                if a < c { *directed.entry((a, c)).or_default() += 1; } else { *directed.entry((c, a)).or_default() -= 1; }
                            }
                        }
                        assert_eq!(directed.values().filter(|&&n| n != 0).count(), 0, "large {kind} {size}mm must be watertight");
                        prev = vol;
                    }
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn complex_overlapping_and_shoulder_crossing_holes_bevel_and_refuse_fast() {
        use makepad_csg_cad::{Seg, Shape, Sketch};
        use makepad_csg_graph::edges::{EdgeFilter, EdgeSel};
        std::thread::Builder::new()
            .stack_size(crate::guard::stack_size())
            .spawn(move || {
                let frame0 = Frame { origin: [0.0, 0.0, 0.0], u: [1.0, 0.0, 0.0], v: [0.0, 0.0, -1.0] };
                let frame1 = Frame { origin: [0.0, 40.0, 0.0], u: [1.0, 0.0, 0.0], v: [0.0, 0.0, -1.0] };
                let f_cut = Frame { origin: [0.0, 25.0, 0.0], u: [1.0, 0.0, 0.0], v: [0.0, 0.0, -1.0] };
                let f_cut_deep = Frame { origin: [0.0, 20.0, 0.0], u: [1.0, 0.0, 0.0], v: [0.0, 0.0, -1.0] };
                let make_saucer = |k: &mut Kernel| -> Body {
                    let s0 = Sketch::new(vec![Shape::Circle { center: [0.0, 0.0], r: 90.0 }]);
                    let s1 = Sketch::new(vec![Shape::Circle { center: [0.0, 0.0], r: 75.0 }]);
                    let mut b = loft(k, &[(s0, frame0), (s1, frame1)], 1).unwrap();
                    let top_e: Vec<_> = query::edges(k, &mut b).unwrap().into_iter().filter(|e| !e.smooth && e.points.iter().all(|p| p[1] > 35.0)).map(|e| e.id).collect();
                    fillet(k, &mut b, &top_e, 10.0).unwrap();
                    let bot_e: Vec<_> = query::edges(k, &mut b).unwrap().into_iter().filter(|e| !e.smooth && e.points.iter().all(|p| p[1] < 5.0)).map(|e| e.id).collect();
                    fillet(k, &mut b, &bot_e, 10.0).unwrap();
                    b
                };
                let cut_and_select = |k: &mut Kernel, a: Body, cutter: Body, key_b: u8| -> (Body, Vec<EdgeId>) {
                    let a_copy = p3::brep_copy(k, &a).unwrap();
                    let b_copy = p3::brep_copy(k, &cutter).unwrap();
                    let na = vec![names::Names::new(); names::faces_of(&a).unwrap().len()];
                    let nb = vec![names::Names::new(); names::faces_of(&cutter).unwrap().len()];
                    let mut u = boolean(k, BoolMode::Difference, a, cutter).unwrap();
                    let step = names::Step { key: [key_b; 32], offset: 0.0, shell: 0.0, blend: None, vertex_bevel: None, boolean: true };
                    let mut inputs = vec![a_copy, b_copy];
                    let in_names = vec![na, nb];
                    let unames = names::carry(k, &mut u, &mut inputs, &in_names, &step).unwrap();
                    let sel = EdgeSel { any: vec![EdgeFilter { seam: true, ..EdgeFilter::default() }], named: Vec::new() };
                    let mut taken = Vec::new();
                    let picked = crate::engine::select_edges(k, &mut u, &sel, Some(&unames), Some(step.key), &mut taken).unwrap();
                    (u, picked)
                };

                let mut k = new_kernel(Modelling::Fast);

                // 1. Second hole crossing BOTH a first 3.8 mm filleted hole AND the saucer's outer curved top fillet.
                let s1 = make_saucer(&mut k);
                let c1 = Sketch::new(vec![Shape::Circle { center: [35.0, 0.0], r: 18.0 }]);
                let cyl1 = extrude(&mut k, &c1, &f_cut, [0.0, 1.0, 0.0], 25.0).unwrap();
                let (mut m1, m1_seams) = cut_and_select(&mut k, s1, cyl1, 41);
                fillet(&mut k, &mut m1, &m1_seams, 3.8).unwrap();
                let c2 = Sketch::new(vec![Shape::Circle { center: [54.0, 10.0], r: 18.0 }]);
                let cyl2 = extrude(&mut k, &c2, &f_cut_deep, [0.0, 1.0, 0.0], 30.0).unwrap();
                let (m2, m2_seams) = cut_and_select(&mut k, m1, cyl2, 42);
                assert!(!m2_seams.is_empty(), "nested merge2 must select outermost boolean seam edges");
                for (is_ch, kind) in [(false, "fillet"), (true, "chamfer")] {
                    let mut b = p3::brep_copy(&mut k, &m2).unwrap();
                    let mapped = map_edges_by_index(&m2, &b, &m2_seams);
                    let res = if is_ch { chamfer(&mut k, &mut b, &mapped, 1.0) } else { fillet(&mut k, &mut b, &mapped, 1.0) };
                    res.unwrap_or_else(|e| panic!("nested overlapping shoulder-crossing hole {kind} 1mm failed: {e}"));
                    let tm = crate::tess::tessellate(&k, &mut b, &crate::tess::TessOptions::default()).unwrap();
                    let mut directed = std::collections::HashMap::<(u32, u32), i32>::new();
                    for tri in &tm.mesh.triangles {
                        for (a, c) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
                            if a < c { *directed.entry((a, c)).or_default() += 1; } else { *directed.entry((c, a)).or_default() -= 1; }
                        }
                    }
                    assert_eq!(directed.values().filter(|&&n| n != 0).count(), 0, "nested overlapping hole {kind} 1mm must be watertight");
                }
                // Oversized 3.8 mm on the same complex seam must fail cleanly with a geometric refusal.
                let mut b_big = p3::brep_copy(&mut k, &m2).unwrap();
                let m_big = map_edges_by_index(&m2, &b_big, &m2_seams);
                let err = fillet(&mut k, &mut b_big, &m_big, 3.8).expect_err("3.8mm exceeds complex seam room");
                assert!(is_blend_geometric_refusal(&err.to_string()), "expected geometric blend refusal, got: {err}");

                // 2. Cornered freeform spline hole crossing the saucer's outer curved top fillet.
                let s2 = make_saucer(&mut k);
                let corner_pts = vec![
                    [52.0, 0.0], [62.0, -14.0], [74.0, -4.0], [70.0, 14.0], [56.0, 16.0], [42.0, 8.0],
                ];
                let sp_corner = Sketch::new(vec![Shape::Path {
                    start: corner_pts[0],
                    segs: vec![Seg::Spline(corner_pts[1..].to_vec()), Seg::Line(corner_pts[0])],
                }]);
                let cut_sc = extrude(&mut k, &sp_corner, &f_cut, [0.0, 1.0, 0.0], 25.0).unwrap();
                let (b6, seams6) = cut_and_select(&mut k, s2, cut_sc, 61);
                let mut b_sp = p3::brep_copy(&mut k, &b6).unwrap();
                let m_sp = map_edges_by_index(&b6, &b_sp, &seams6);
                fillet(&mut k, &mut b_sp, &m_sp, 1.0).expect("cornered spline hole 1mm fillet succeeds");
                let err_sp = {
                    let mut b_sp_big = p3::brep_copy(&mut k, &b6).unwrap();
                    let m_sp_big = map_edges_by_index(&b6, &b_sp_big, &seams6);
                    fillet(&mut k, &mut b_sp_big, &m_sp_big, 3.8).expect_err("3.8mm exceeds cornered spline corner room")
                };
                assert!(is_blend_geometric_refusal(&err_sp.to_string()), "expected geometric blend refusal, got: {err_sp}");
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn fillet_modes_and_tension_build_valid_distinct_solids() {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let mut k = new_kernel(Modelling::Fast);
                let run = |k: &mut Kernel, mode: FilletMode, tension: Option<f64>| -> f64 {
                    let t0 = std::time::Instant::now();
                    let mut b = make_box(k, [20.0, 20.0, 20.0]).unwrap();
                    let top_edge = b.edge_list()[0];
                    fillet_with_mode(k, &mut b, &[top_edge], 3.0, mode, tension)
                        .unwrap_or_else(|e| panic!("fillet mode {mode:?} tension {tension:?} failed: {e}"));
                    assert!(brep_is_manifold_solid(&b).unwrap(), "result for {mode:?} must be manifold solid");
                    let vol = crate::query::measure(k, &mut b).unwrap().volume;
                    let ord = if mode == FilletMode::G3 { 3 } else { 2 };
                    eprintln!("mode={mode:?} tension={tension:?} w={} vol={vol:.3} in {:?}", tension_to_thumbweight(ord, tension), t0.elapsed());
                    vol
                };
                let vol_round = run(&mut k, FilletMode::Round, None);
                let vol_chordal = run(&mut k, FilletMode::Chordal, None);
                let vol_g2_flat = run(&mut k, FilletMode::G2, Some(0.20));
                let vol_g2_mid = run(&mut k, FilletMode::G2, Some(0.50));
                let vol_g2_tight = run(&mut k, FilletMode::G2, Some(0.85));
                let vol_g3_mid = run(&mut k, FilletMode::G3, None);
                let vol_g3_tight = run(&mut k, FilletMode::G3, Some(0.85));

                // Chordal width 3mm on a 90° corner corresponds to radius ~3/sqrt(2) ≈ 2.12mm,
                // so it removes strictly less volume than an R=3mm circular fillet.
                assert!(vol_chordal > vol_round + 5.0, "chordal volume {vol_chordal} should exceed round {vol_round}");
                // Equal-area G2 matches circular volume closely!
                assert!((vol_g2_mid - vol_round).abs() < 1.0, "G2 default volume {vol_g2_mid} should match round {vol_round}");
                // Higher tension pulls the bevel toward the original corner (removing less volume);
                // lower tension flattens toward the chord (removing more volume).
                assert!(vol_g2_flat < vol_g2_mid - 1.0, "low tension G2 {vol_g2_flat} should be flatter than mid {vol_g2_mid}");
                assert!(vol_g2_tight > vol_g2_mid + 1.0, "high tension G2 {vol_g2_tight} should be fuller than mid {vol_g2_mid}");
                assert!(vol_g3_tight > vol_g3_mid + 1.0, "high tension G3 {vol_g3_tight} should be fuller than mid {vol_g3_mid}");
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn sweep_caps_fillet_chamfer_and_g2_watertight() {
        use makepad_csg_brep::surface::surface::SurfaceKind;
        use makepad_csg_cad::{Seg, Shape, Sketch};
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let mut k = new_kernel(Modelling::Fast);
                let circle_sk = Sketch::new(vec![Shape::Circle { center: [0.0, 0.0], r: 3.0 }]);
                let ellipse_sk = {
                    let pts: Vec<[f64; 2]> = (0..12)
                        .map(|i| {
                            let a = i as f64 / 12.0 * std::f64::consts::TAU;
                            [7.0 * a.cos(), 4.0 * a.sin()]
                        })
                        .collect();
                    let mut through_pts = pts[1..].to_vec();
                    through_pts.push(pts[0]);
                    Sketch::new(vec![Shape::Path {
                        start: pts[0],
                        segs: vec![Seg::Spline(through_pts)],
                    }])
                };
                let rect_sk = Sketch::new(vec![Shape::Rect {
                    center: [0.0, 0.0],
                    size: [8.0, 6.0],
                    corner: 0.0,
                    chamfer: 0.0,
                }]);
                let rrect_sk = Sketch::new(vec![Shape::Rect {
                    center: [0.0, 0.0],
                    size: [8.0, 6.0],
                    corner: 1.5,
                    chamfer: 0.0,
                }]);
                let hex_sk = {
                    let pts: Vec<[f64; 2]> = (0..6)
                        .map(|i| {
                            let a = i as f64 / 6.0 * std::f64::consts::TAU;
                            [5.0 * a.cos(), 5.0 * a.sin()]
                        })
                        .collect();
                    Sketch::new(vec![Shape::Polygon { points: pts, fillet: 0.0 }])
                };

                let spline_origin: Vec<[f64; 3]> = vec![
                    [0.0, 0.0, 0.0],
                    [20.0, 0.0, -30.0],
                    [50.0, 0.0, -15.0],
                    [70.0, 0.0, -40.0],
                ];
                let straight: Vec<[f64; 3]> = vec![[0.0, 0.0, 0.0], [0.0, 30.0, 0.0]];
                let spiral: Vec<[f64; 3]> = (0..32)
                    .map(|i| {
                        let t = i as f64 / 31.0;
                        let a = t * 2.0 * std::f64::consts::TAU;
                        let r = 20.0 + 10.0 * t;
                        [r * a.cos(), 40.0 * t, r * a.sin()]
                    })
                    .collect();

                // Verify the rational swept wall has C1-continuous normals across the closed
                // profile seam right next to both caps (regression guard for sweep cross-tangents).
                {
                    let base = sweep(&mut k, &circle_sk, &spline_origin, &[]).unwrap();
                    let mut checked_wall = false;
                    for &f in base.face_list() {
                        let Some(srf) = base.face(f).ok().and_then(|ff| ff.surface.as_ref()) else { continue };
                        if matches!(srf.kind(), SurfaceKind::BSpline(_)) {
                            let dom = srf.natural_uv_domain_with_nurb(&k).unwrap();
                            let u0 = dom.min.x;
                            let u1 = dom.max.x;
                            let v0 = dom.min.y;
                            let v1 = dom.max.y;
                            for frac in [0.005, 0.02, 0.5, 0.98, 0.995] {
                                let u = u0 + (u1 - u0) * frac;
                                let n0 = srf
                                    .evaluate_normal(
                                        &k,
                                        makepad_csg_brep::math::Point2::new(u, v0),
                                        makepad_csg_brep::nurbs::knots::Side::Right,
                                        makepad_csg_brep::nurbs::knots::Side::Right,
                                    )
                                    .unwrap();
                                let n1 = srf
                                    .evaluate_normal(
                                        &k,
                                        makepad_csg_brep::math::Point2::new(u, v1),
                                        makepad_csg_brep::nurbs::knots::Side::Right,
                                        makepad_csg_brep::nurbs::knots::Side::Left,
                                    )
                                    .unwrap();
                                let gap = (n0 - n1).length();
                                assert!(
                                    gap < 1e-11,
                                    "swept wall seam normal kink at u_frac={frac}: {gap:.3e}"
                                );
                            }
                            checked_wall = true;
                        }
                    }
                    assert!(checked_wall, "expected a B-spline wall face on curved circular sweep");
                }

                let cases: Vec<(&str, &Sketch, &[[f64; 3]], &[(&str, FilletMode, bool)])> = vec![
                    (
                        "circle_origin_spline",
                        &circle_sk,
                        &spline_origin,
                        &[
                            ("round", FilletMode::Round, false),
                            ("chamfer", FilletMode::Round, true),
                            ("chordal", FilletMode::Chordal, false),
                            ("g2", FilletMode::G2, false),
                        ],
                    ),
                    (
                        "circle_spiral",
                        &circle_sk,
                        &spiral,
                        &[
                            ("round", FilletMode::Round, false),
                            ("chamfer", FilletMode::Round, true),
                        ],
                    ),
                    (
                        "ellipse_origin_spline",
                        &ellipse_sk,
                        &spline_origin,
                        &[
                            ("round", FilletMode::Round, false),
                            ("chamfer", FilletMode::Round, true),
                            ("g2", FilletMode::G2, false),
                        ],
                    ),
                    (
                        "rrect_spline",
                        &rrect_sk,
                        &spline_origin,
                        &[
                            ("round", FilletMode::Round, false),
                            ("chamfer", FilletMode::Round, true),
                            ("g2", FilletMode::G2, false),
                        ],
                    ),
                    (
                        "rect_straight",
                        &rect_sk,
                        &straight,
                        &[
                            ("round", FilletMode::Round, false),
                            ("chamfer", FilletMode::Round, true),
                        ],
                    ),
                    (
                        "rect_spline",
                        &rect_sk,
                        &spline_origin,
                        &[
                            ("round", FilletMode::Round, false),
                            ("chamfer", FilletMode::Round, true),
                        ],
                    ),
                    (
                        "hex_spline",
                        &hex_sk,
                        &spline_origin,
                        &[
                            ("round", FilletMode::Round, false),
                            ("chamfer", FilletMode::Round, true),
                        ],
                    ),
                ];

                let dot3 = |a: [f64; 3], c: [f64; 3]| a[0] * c[0] + a[1] * c[1] + a[2] * c[2];
                let sub3 = |a: [f64; 3], c: [f64; 3]| [a[0] - c[0], a[1] - c[1], a[2] - c[2]];

                for (name, sk, path, ops) in cases {
                    let mut base = sweep(&mut k, sk, path, &[])
                        .unwrap_or_else(|e| panic!("{name} sweep failed: {e}"));
                    let (t0, t1) = sweep_end_tangents(path).unwrap();
                    let mut cap_faces = Vec::new();
                    for f in base.face_list().to_vec() {
                        let (_, normal) = crate::tess::face_kind(&k, &mut base, f).unwrap();
                        let Some(n) = normal else { continue };
                        let p = makepad_csg_brep::query::api_queries::face_internal_point(&k, &mut base, f).unwrap();
                        let pp = [p.x, p.y, p.z];
                        let is_start = dot3(n, t0) < -0.99 && dot3(sub3(pp, path[0]), t0).abs() < 1e-2;
                        let is_end = dot3(n, t1) > 0.99 && dot3(sub3(pp, path[path.len() - 1]), t1).abs() < 1e-2;
                        if is_start || is_end {
                            cap_faces.push(f);
                        }
                    }
                    assert_eq!(cap_faces.len(), 2, "{name}: expected 2 cap faces");

                    for (cap_idx, &cap_face) in cap_faces.iter().enumerate() {
                        let cap_edges: Vec<_> = base
                            .edge_list()
                            .iter()
                            .copied()
                            .filter(|&e| crate::names::edge_faces(&base, e).unwrap_or_default().contains(&cap_face))
                            .collect();
                        assert!(!cap_edges.is_empty(), "{name}/cap{cap_idx}: expected cap edges");

                        for &(op_name, mode, is_ch) in ops {
                            let mut b = makepad_csg_brep::topology::brep::p3::brep_copy(&mut k, &base).unwrap();
                            let mapped = map_edges_by_index(&base, &b, &cap_edges);
                            if is_ch {
                                chamfer(&mut k, &mut b, &mapped, 0.8)
                                    .unwrap_or_else(|e| panic!("{name}/cap{cap_idx} {op_name} failed: {e}"));
                            } else {
                                fillet_with_mode(&mut k, &mut b, &mapped, 0.8, mode, None)
                                    .unwrap_or_else(|e| panic!("{name}/cap{cap_idx} {op_name} failed: {e}"));
                            }
                            // A blend round a closed rim closes on one point, not within a tolerance.
                            if name.starts_with("circle") || name.starts_with("ellipse") {
                                let mut closed = 0;
                                for &f in b.face_list() {
                                    let Some(s) = b.face(f).ok().and_then(|ff| ff.surface.as_ref()) else { continue };
                                    let SurfaceKind::ProceduralBlend(pb) = s.kind() else { continue };
                                    let (leader, span) = (pb.leader(), pb.leader().natural_interval());
                                    let ends = [span.min(), span.max()].map(|u| leader.evaluate_point(u).unwrap());
                                    assert_eq!(ends[0], ends[1], "{name}/cap{cap_idx} {op_name}: the blend's leader stays open");
                                    closed += 1;
                                }
                                // (a chordal blend is a plain spline, without a leader)
                                assert_eq!(closed > 0, mode != FilletMode::Chordal, "{name}/cap{cap_idx} {op_name}: procedural blends");
                            }
                            let tm = crate::tess::tessellate(&k, &mut b, &crate::tess::TessOptions::default())
                                .unwrap_or_else(|e| panic!("{name}/cap{cap_idx} {op_name} tess failed: {e}"));
                            let mut dir = std::collections::HashMap::<(u32, u32), i32>::new();
                            for tri in &tm.mesh.triangles {
                                for (a, c) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
                                    if a < c {
                                        *dir.entry((a, c)).or_default() += 1;
                                    } else {
                                        *dir.entry((c, a)).or_default() -= 1;
                                    }
                                }
                            }
                            let open = dir.values().filter(|&&v| v != 0).count();
                            assert_eq!(open, 0, "{name}/cap{cap_idx} {op_name}: expected watertight mesh, got {open} open edges");
                        }
                    }
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn ellipse_and_circle_extrude_top_bevel_fast_and_watertight() {
        use makepad_csg_cad::{Seg, Shape, Sketch};
        std::thread::Builder::new()
            .stack_size(crate::guard::stack_size())
            .spawn(|| {
                let frame = Frame { origin: [0.0, 0.0, 0.0], u: [1.0, 0.0, 0.0], v: [0.0, 0.0, -1.0] };
                let (rx, ry) = (98.45, 50.0);
                let tau = std::f64::consts::TAU;
                let pts12: Vec<[f64; 2]> = (0..12)
                    .map(|i| {
                        let a = i as f64 / 12.0 * tau;
                        [rx * a.cos(), ry * a.sin()]
                    })
                    .collect();
                let mut seg_pts = pts12[1..].to_vec();
                seg_pts.push(pts12[0]);
                let sk_ellipse12 = Sketch::new(vec![Shape::Path {
                    start: pts12[0],
                    segs: vec![Seg::Spline(seg_pts)],
                }]);
                let sk_circle = Sketch::new(vec![Shape::Circle { center: [0.0, 0.0], r: 70.0 }]);

                let assert_watertight = |label: &str, tm: &crate::tess::TessMesh| {
                    let mut dir = std::collections::HashMap::<(u32, u32), i32>::new();
                    for tri in &tm.mesh.triangles {
                        for (a, c) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
                            if a < c {
                                *dir.entry((a, c)).or_default() += 1;
                            } else {
                                *dir.entry((c, a)).or_default() -= 1;
                            }
                        }
                    }
                    let open = dir.values().filter(|&&v| v != 0).count();
                    assert_eq!(open, 0, "{label}: expected watertight mesh, got {open} open edges");
                };

                for (name, sk) in [("ellipse_12pt_spline", &sk_ellipse12), ("exact_circle", &sk_circle)] {
                    for mode in [Modelling::Fast, Modelling::Exact] {
                        let mut k = new_kernel(mode);
                        let mut base = extrude(&mut k, sk, &frame, [0.0, 1.0, 0.0], 100.0).unwrap();
                        let (base_vol, _) = crate::query::volume_area(&k, &mut base, 1e-4).unwrap();
                        let top_edges: Vec<_> = query::edges(&k, &mut base)
                            .unwrap()
                            .into_iter()
                            .filter(|e| !e.smooth && e.points.iter().all(|p| p[1] > 95.0))
                            .map(|e| e.id)
                            .collect();
                        assert_eq!(top_edges.len(), 1, "{name} {mode:?}: expected 1 closed top rim edge");

                        for (is_ch, sz) in [(false, 5.0), (true, 5.0), (false, 15.0), (true, 15.0)] {
                            let label = format!("{name} {mode:?} {} {sz}mm", if is_ch { "chamfer" } else { "fillet" });
                            let mut b = p3::brep_copy(&mut k, &base).unwrap();
                            let mapped = map_edges_by_index(&base, &b, &top_edges);
                            k.work_counters.reset();
                            if is_ch {
                                chamfer(&mut k, &mut b, &mapped, sz).unwrap_or_else(|e| panic!("{label} failed: {e}"));
                            } else {
                                fillet(&mut k, &mut b, &mapped, sz).unwrap_or_else(|e| panic!("{label} failed: {e}"));
                            }
                            check_solid(&b, &label).unwrap_or_else(|e| panic!("{label} invalid solid: {e}"));
                            let (vol, _) = crate::query::volume_area(&k, &mut b, 1e-4).unwrap();
                            assert!(vol < base_vol - 100.0, "{label}: expected volume trim, base={base_vol} now={vol}");
                            let tm = crate::tess::tessellate(&k, &mut b, &crate::tess::TessOptions::default())
                                .unwrap_or_else(|e| panic!("{label} tess failed: {e}"));
                            assert_watertight(&label, &tm);

                            // Verify closed-form wall-plane net compactness and Exact-mode recertification on ellipse chamfers & fillets.
                            if name == "ellipse_12pt_spline" {
                                // The wall's curvature settles whether the ball fits: no scan of
                                // the rim and dip pass (148 sections).
                                let sections = k.work_counters.ball_sections();
                                assert!(sections < 64, "{label}: the ball was scanned along the rim, {sections} sections");
                                let exact_k = new_kernel(Modelling::Exact);
                                let mut found_pb = false;
                                for &f in b.face_list() {
                                    if let Ok(Some(s)) = makepad_csg_brep::topology::face::p2::surface(&b, f) {
                                        if let makepad_csg_brep::surface::surface::SurfaceKind::ProceduralBlend(pb) = s.kind() {
                                            found_pb = true;
                                            // Built without a trace, on the profile's own parameter
                                            // (one unit per spline segment); a traced blend runs on arc length.
                                            let span = pb.leader().natural_interval();
                                            assert!(
                                                span.min().abs() < 1e-9 && (span.max() - 12.0).abs() < 1e-9,
                                                "{label}: the blend was traced, on [{}, {}]", span.min(), span.max()
                                            );
                                            let c = pb.net().canonical().unwrap();
                                            assert!(
                                                c.control_points.len() < 600,
                                                "{label}: expected compact closed-form wall-plane net (<600 cps), got {}",
                                                c.control_points.len()
                                            );
                                            pb.recertify(&exact_k)
                                                .unwrap_or_else(|e| panic!("{label}: recertify failed: {e}"));
                                        }
                                    }
                                }
                                assert!(found_pb, "{label}: expected ProceduralBlend face");
                            }
                        }
                    }
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn ellipse_near_curvature_limit_builds_compact_and_overflow_refuses_instantly() {
        use makepad_csg_cad::{Seg, Shape, Sketch};
        std::thread::Builder::new()
            .stack_size(crate::guard::stack_size())
            .spawn(|| {
                let frame = Frame { origin: [0.0, 0.0, 0.0], u: [1.0, 0.0, 0.0], v: [0.0, 0.0, -1.0] };
                let (rx, ry) = (98.45, 43.6);
                let tau = std::f64::consts::TAU;
                let pts12: Vec<[f64; 2]> = (0..12)
                    .map(|i| {
                        let a = i as f64 / 12.0 * tau;
                        [rx * a.cos(), ry * a.sin()]
                    })
                    .collect();
                let mut seg_pts = pts12[1..].to_vec();
                seg_pts.push(pts12[0]);
                let sk = Sketch::new(vec![Shape::Path {
                    start: pts12[0],
                    segs: vec![Seg::Spline(seg_pts)],
                }]);
                for mode in [Modelling::Fast, Modelling::Exact] {
                    let mut k = new_kernel(mode);
                    let mut base = extrude(&mut k, &sk, &frame, [0.0, 1.0, 0.0], 120.0).unwrap();
                    let top_edges: Vec<_> = query::edges(&k, &mut base)
                        .unwrap()
                        .into_iter()
                        .filter(|e| !e.smooth && e.points.iter().all(|p| p[1] > 115.0))
                        .map(|e| e.id)
                        .collect();
                    assert_eq!(top_edges.len(), 1);

                    // 15.0 mm is within 6% of R_min (15.88 mm): must take the compact closed-form
                    // wall-plane path and pass Exact recertification without falling back to the
                    // slow traced solver.
                    for is_ch in [false, true] {
                        let label = format!("{mode:?} {} 15mm", if is_ch { "chamfer" } else { "fillet" });
                        let mut b = p3::brep_copy(&mut k, &base).unwrap();
                        let mapped = map_edges_by_index(&base, &b, &top_edges);
                        if is_ch {
                            chamfer(&mut k, &mut b, &mapped, 15.0).unwrap_or_else(|e| panic!("{label} failed: {e}"));
                        } else {
                            fillet(&mut k, &mut b, &mapped, 15.0).unwrap_or_else(|e| panic!("{label} failed: {e}"));
                        }
                        check_solid(&b, &label).unwrap_or_else(|e| panic!("{label} invalid: {e}"));
                        let exact_k = new_kernel(Modelling::Exact);
                        for &f in b.face_list() {
                            if let Ok(Some(s)) = makepad_csg_brep::topology::face::p2::surface(&b, f) {
                                if let makepad_csg_brep::surface::surface::SurfaceKind::ProceduralBlend(pb) = s.kind() {
                                    let c = pb.net().canonical().unwrap();
                                    assert!(c.control_points.len() < 600, "{label}: compact net expected, got {}", c.control_points.len());
                                    pb.recertify(&exact_k).unwrap_or_else(|e| panic!("{label}: recertify failed: {e}"));
                                }
                            }
                        }
                    }

                    // Overflowing sizes (18 mm, 30 mm > R_min = 15.88 mm) must refuse via the
                    // analytic BSpline/SurfOfExtrusion curvature pre-check with the exact fit hint.
                    for (is_ch, sz) in [(false, 18.0), (false, 30.0), (true, 20.0), (true, 30.0)] {
                        let mut b = p3::brep_copy(&mut k, &base).unwrap();
                        let mapped = map_edges_by_index(&base, &b, &top_edges);
                        let err = if is_ch {
                            chamfer(&mut k, &mut b, &mapped, sz).expect_err("expected overflow refusal")
                        } else {
                            fillet(&mut k, &mut b, &mapped, sz).expect_err("expected overflow refusal")
                        };
                        let msg = err.to_string();
                        assert!(
                            msg.contains("fits up to 15.8 mm"),
                            "{mode:?} {} {sz}mm: expected 15.8 mm fit hint, got: {msg}",
                            if is_ch { "chamfer" } else { "fillet" }
                        );
                    }
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
