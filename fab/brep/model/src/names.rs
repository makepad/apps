//! Face names of exact bodies: what a selector such as `m.edge(block.top, block.front)` or
//! `round.face(m.edge(block.top, block.front))` resolves against.
//!
//! A generator names its fresh faces by role. A modifying step carries its inputs' names to the
//! faces that come from them: an output face takes the names of the input faces whose surface its
//! sample points lie on, and where several such input faces could hold it, of those whose trimmed
//! area overlaps its own (a point of either inside the other). The faces a step makes are named by
//! what they come from: a blend by the edge whose rails it runs along, a corner patch by the faces
//! round it, a shell's inner face by the outer face it is offset from. Names never ride on kernel
//! attributes and never come from ids or order.
//!
//! The engine builds a body's names on its worker only when something asks for them (a named
//! selector, the entities a tool reads): a part nobody names pays nothing.

use crate::guard::BrepError;
use crate::ops::Body;
use crate::profile::{sketch_curves, Frame};
use crate::query;
use crate::tess::{face_kind, tessellate, TessMesh, TessOptions};
use makepad_csg_brep::curve::curve::Curve;
use makepad_csg_brep::geom::extent3d::Extent3d;
use makepad_csg_brep::intersect::point_class::PointClassType;
use makepad_csg_brep::kernel::Kernel;
use makepad_csg_brep::math::Point3;
use makepad_csg_brep::query::api_queries::{curve_closest_point, face_bounding_box, face_classify_uv, face_internal_point, surface_closest_point};
use makepad_csg_brep::surface::surface::{Surface, SurfaceKind};
use makepad_csg_brep::topology::edge;
use makepad_csg_brep::topology::edgeuse::p1 as eu;
use makepad_csg_brep::topology::{brep, EdgeId, FaceId};
use makepad_csg_graph::edges::{Face, FaceName, Role};
use makepad_csg_graph::eval::plane_frame;
use makepad_csg_graph::{BrepOp, Key};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// A face's names.
pub type Names = BTreeSet<FaceName>;

/// On a surface (mm).
const ON: f64 = 1e-4;
/// On an offset surface (mm): offset surfaces may be approximations.
const ON_OFFSET: f64 = 2e-3;
/// Sample points per face beside its interior point.
const SAMPLES: usize = 6;

fn p3(p: Point3) -> [f64; 3] {
    [p.x, p.y, p.z]
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn faces_of(b: &Body) -> Result<Vec<FaceId>, BrepError> {
    Ok(brep::p1::faces(b, None)?)
}

/// The faces an edge bounds (a seam bounds one face twice: once here).
pub fn edge_faces(b: &Body, e: EdgeId) -> Result<Vec<FaceId>, BrepError> {
    let mut out = Vec::new();
    for u in edge::edgeuses(b, e, None, None)? {
        if !eu::is_loop_edgeuse(b, u)? {
            continue;
        }
        if let Some(f) = eu::face(b, u)? {
            if !out.contains(&f) {
                out.push(f);
            }
        }
    }
    Ok(out)
}

/// The names of a generator step's fresh body (`key` its step), face by face in the body's order.
pub fn classify(k: &Kernel, b: &mut Body, key: Key, op: &BrepOp) -> Result<Vec<Names>, BrepError> {
    crate::guard::check_entry(k, "classify")?;
    let faces = faces_of(b)?;
    // An extrude's or revolve's sketch curves, in the frame its sides were made in.
    let sides = match op {
        BrepOp::Extrude { sketch, plane, height, both } => {
            let (u, v, w) = plane_frame(*plane);
            let start = if *both { -height * 0.5 } else { 0.0 };
            let frame = Frame { origin: [w.x * start, w.y * start, w.z * start], u: [u.x, u.y, u.z], v: [v.x, v.y, v.z] };
            Some((sketch_curves(k, sketch, &frame)?.into_iter().flatten().collect::<Vec<_>>(), frame.origin, [w.x, w.y, w.z]))
        }
        BrepOp::Text { text, size, spacing, line_height, align, valign, font, kerning, uppercase, plane, .. } => {
            let sketch = crate::profile::text_sketch_for(text, *size, *spacing, *line_height, *align, *valign, font, *kerning, *uppercase)?;
            let (u, v, w) = plane_frame(*plane);
            let frame = Frame { origin: [0.0; 3], u: [u.x, u.y, u.z], v: [v.x, v.y, v.z] };
            Some((sketch_curves(k, &sketch, &frame)?.into_iter().flatten().collect::<Vec<_>>(), frame.origin, [w.x, w.y, w.z]))
        }
        BrepOp::Revolve { sketch, .. } => {
            let frame = Frame { origin: [0.0; 3], u: [1.0, 0.0, 0.0], v: [0.0, 1.0, 0.0] };
            Some((sketch_curves(k, sketch, &frame)?.into_iter().flatten().collect::<Vec<_>>(), [0.0; 3], [0.0, 0.0, 1.0]))
        }
        _ => None,
    };
    let loft_info = match op {
        BrepOp::Loft { sections, plane } => {
            let (u, v, w) = plane_frame(*plane);
            let w_arr = [w.x, w.y, w.z];
            let has_explicit = sections.iter().any(|s| s.frame.is_some());
            let mut sec_curves: Vec<(f64, [f64; 3], [f64; 3], Vec<Curve>)> = Vec::with_capacity(sections.len());
            for (idx, s) in sections.iter().enumerate() {
                let (frame, normal, order) = match &s.frame {
                    Some(fr) => {
                        let cx = fr.u[1] * fr.v[2] - fr.u[2] * fr.v[1];
                        let cy = fr.u[2] * fr.v[0] - fr.u[0] * fr.v[2];
                        let cz = fr.u[0] * fr.v[1] - fr.u[1] * fr.v[0];
                        let cl = (cx * cx + cy * cy + cz * cz).sqrt().max(1e-12);
                        (Frame { origin: fr.origin, u: fr.u, v: fr.v }, [cx / cl, cy / cl, cz / cl], idx as f64)
                    }
                    None => (
                        Frame {
                            origin: [w.x * s.at, w.y * s.at, w.z * s.at],
                            u: [u.x, u.y, u.z],
                            v: [v.x, v.y, v.z],
                        },
                        w_arr,
                        s.at,
                    ),
                };
                sec_curves.push((order, frame.origin, normal, sketch_curves(k, &s.sketch, &frame)?.into_iter().flatten().collect()));
            }
            if !has_explicit {
                sec_curves.sort_by(|a, b| a.0.total_cmp(&b.0));
            }
            let curves_per_sec = sec_curves.first().map_or(0, |(_, _, _, c)| c.len());
            let face_edge_pts: BTreeMap<FaceId, Vec<[f64; 3]>> = if curves_per_sec > 1 {
                let mut map: BTreeMap<FaceId, Vec<[f64; 3]>> = BTreeMap::new();
                for info in query::edges(k, b)? {
                    if info.points.is_empty() {
                        continue;
                    }
                    let mid = info.points[info.points.len() / 2];
                    for ef in edge_faces(b, info.id)? {
                        map.entry(ef).or_default().push(mid);
                    }
                }
                map
            } else {
                BTreeMap::new()
            };
            Some((w_arr, has_explicit, sec_curves, curves_per_sec, face_edge_pts))
        }
        _ => None,
    };
    let sweep_roles: Option<BTreeMap<FaceId, Role>> = match op {
        BrepOp::Sweep { path, .. } => {
            let closed = path.len() >= 4 && {
                let d = sub(path[0], path[path.len() - 1]);
                dot(d, d) <= 1e-8
            };
            let tangents = crate::ops::sweep_end_tangents(path);
            let mut roles: BTreeMap<FaceId, Role> = BTreeMap::new();
            let mut start_cap: Option<FaceId> = None;
            let mut side_faces: Vec<FaceId> = Vec::new();
            for &f in &faces {
                let (_, normal) = face_kind(k, b, f)?;
                let cap = match (normal, tangents) {
                    (Some(n), Some((t0, t1))) if !closed && path.len() >= 2 => {
                        let p = p3(face_internal_point(k, b, f)?);
                        let d_start = dot(sub(p, path[0]), t0).abs();
                        let d_end = dot(sub(p, path[path.len() - 1]), t1).abs();
                        if dot(n, t0) < -0.99 && d_start < 1e-2 {
                            start_cap = Some(f);
                            Some(Role::Named(Face::Start))
                        } else if dot(n, t1) > 0.99 && d_end < 1e-2 {
                            Some(Role::Named(Face::End))
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                if let Some(r) = cap {
                    roles.insert(f, r);
                } else {
                    side_faces.push(f);
                }
            }
            if side_faces.len() == 1 {
                roles.insert(side_faces[0], Role::Side(0));
            } else if side_faces.len() > 1 {
                // Assign deterministic geometric Side(i) indices ordered around the start plane.
                let origin = path.first().copied().unwrap_or([0.0; 3]);
                let axis = tangents.map(|(t0, _)| t0).unwrap_or([0.0, 1.0, 0.0]);
                let ref_up = if axis[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] };
                let cross = |a: [f64; 3], c: [f64; 3]| [a[1] * c[2] - a[2] * c[1], a[2] * c[0] - a[0] * c[2], a[0] * c[1] - a[1] * c[0]];
                let u_raw = cross(ref_up, axis);
                let u_len = dot(u_raw, u_raw).sqrt().max(1e-12);
                let u_ax = [u_raw[0] / u_len, u_raw[1] / u_len, u_raw[2] / u_len];
                let v_ax = cross(axis, u_ax);
                // Prefer midpoint of each side's edge on the start cap so straight and curved
                // sweeps order their side faces identically at the start profile.
                let mut start_edge_mid: BTreeMap<FaceId, [f64; 3]> = BTreeMap::new();
                if let Some(sc) = start_cap {
                    for info in query::edges(k, b)? {
                        if info.points.is_empty() {
                            continue;
                        }
                        let efs = edge_faces(b, info.id)?;
                        if efs.contains(&sc) {
                            let mid = info.points[info.points.len() / 2];
                            for ef in efs {
                                if ef != sc {
                                    start_edge_mid.entry(ef).or_insert(mid);
                                }
                            }
                        }
                    }
                }
                let mut keyed: Vec<(FaceId, f64, f64)> = Vec::with_capacity(side_faces.len());
                for f in side_faces {
                    let pt = match start_edge_mid.get(&f) {
                        Some(&m) => m,
                        None => p3(face_internal_point(k, b, f)?),
                    };
                    let rel = sub(pt, origin);
                    let du = dot(rel, u_ax);
                    let dv = dot(rel, v_ax);
                    keyed.push((f, dv.atan2(du), du.hypot(dv)));
                }
                keyed.sort_by(|a, c| {
                    let da = (a.1 - c.1).abs();
                    if da > 1e-4 {
                        a.1.total_cmp(&c.1)
                    } else {
                        a.2.total_cmp(&c.2)
                    }
                });
                for (i, (f, _, _)) in keyed.into_iter().enumerate() {
                    roles.insert(f, Role::Side(i as u32));
                }
            }
            Some(roles)
        }
        _ => None,
    };
    let mut out = Vec::with_capacity(faces.len());
    for f in faces {
        let (_, normal) = face_kind(k, b, f)?;
        let role = match op {
            BrepOp::Box { .. } => normal.map(|n| {
                let axis = (0..3).max_by(|a, b| n[*a].abs().total_cmp(&n[*b].abs())).unwrap_or(1);
                [Face::Left, Face::Right, Face::Bottom, Face::Top, Face::Back, Face::Front][axis * 2 + (n[axis] > 0.0) as usize]
            }).map(Role::Named),
            BrepOp::Cylinder { .. } => Some(Role::Named(match normal {
                Some(n) if n[1] > 0.99 => Face::Top,
                Some(n) if n[1] < -0.99 => Face::Bottom,
                _ => Face::Wall,
            })),
            BrepOp::Sphere { .. } | BrepOp::Torus { .. } => Some(Role::Named(Face::Wall)),
            BrepOp::Extrude { .. } | BrepOp::Text { .. } => {
                let Some((curves, origin, w)) = sides.as_ref() else { continue };
                match normal {
                    Some(n) if dot(n, *w) > 0.999 => Some(Role::Named(Face::Top)),
                    Some(n) if dot(n, *w) < -0.999 => Some(Role::Named(Face::Bottom)),
                    _ => {
                        let p = p3(face_internal_point(k, b, f)?);
                        let h = dot(sub(p, *origin), *w);
                        let q = [p[0] - w[0] * h, p[1] - w[1] * h, p[2] - w[2] * h];
                        nearest_curve(k, curves, q)?.map(|(i, _)| Role::Side(i as u32))
                    }
                }
            }
            BrepOp::Revolve { .. } => {
                let Some((curves, _, _)) = sides.as_ref() else { continue };
                let p = p3(face_internal_point(k, b, f)?);
                let q = [(p[0] * p[0] + p[2] * p[2]).sqrt(), p[1], 0.0];
                match nearest_curve(k, curves, q)? {
                    Some((i, d)) if d < 1e-3 => Some(Role::Side(i as u32)),
                    _ if p[2].abs() < 1e-6 && p[0] > 0.0 => Some(Role::Named(Face::Start)),
                    _ => Some(Role::Named(Face::End)),
                }
            }
            BrepOp::Sweep { .. } => sweep_roles.as_ref().and_then(|m| m.get(&f).cloned()),
            BrepOp::Loft { .. } => {
                let Some((w, has_explicit, sec_curves, curves_per_sec, face_edge_pts)) = loft_info.as_ref() else { continue };
                let cap_role = if *has_explicit {
                    if let (Some((_, o0, n0, _)), Some((_, o1, n1, _)), Some(n)) = (sec_curves.first(), sec_curves.last(), normal) {
                        let p = p3(face_internal_point(k, b, f)?);
                        let start_plane_d = dot(sub(p, *o0), *n0).abs();
                        let end_plane_d = dot(sub(p, *o1), *n1).abs();
                        if dot(n, *n0) < -0.995 && start_plane_d < 1e-2 {
                            Some(Role::Named(Face::Start))
                        } else if dot(n, *n1) > 0.995 && end_plane_d < 1e-2 {
                            Some(Role::Named(Face::End))
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                } else {
                    match normal {
                        Some(n) if dot(n, *w) < -0.999 => Some(Role::Named(Face::Start)),
                        Some(n) if dot(n, *w) > 0.999 => Some(Role::Named(Face::End)),
                        _ => None,
                    }
                };
                if let Some(cap) = cap_role {
                    Some(cap)
                } else if *curves_per_sec > 0 {
                    let span = if !*has_explicit {
                        let bb = face_bounding_box(k, b, f, false)?;
                        let (lo, hi) = (p3(bb.min()), p3(bb.max()));
                        let mut w_lo = f64::MAX;
                        let mut w_hi = f64::MIN;
                        for c in 0..8 {
                            let pt = [
                                if c & 1 == 0 { lo[0] } else { hi[0] },
                                if c & 2 == 0 { lo[1] } else { hi[1] },
                                if c & 4 == 0 { lo[2] } else { hi[2] },
                            ];
                            let hw = dot(pt, *w);
                            w_lo = w_lo.min(hw);
                            w_hi = w_hi.max(hw);
                        }
                        if sec_curves.len() > 2 {
                            let mid_w = 0.5 * (w_lo + w_hi);
                            let total_h = (sec_curves.last().unwrap().0 - sec_curves[0].0).abs();
                            let face_h = (w_hi - w_lo).abs();
                            if face_h > total_h * 0.85 {
                                0
                            } else {
                                (0..sec_curves.len() - 1)
                                    .min_by(|&a, &c| {
                                        let ma = 0.5 * (sec_curves[a].0 + sec_curves[a + 1].0);
                                        let mc = 0.5 * (sec_curves[c].0 + sec_curves[c + 1].0);
                                        (mid_w - ma).abs().total_cmp(&(mid_w - mc).abs())
                                    })
                                    .unwrap_or(0)
                            }
                        } else {
                            0
                        }
                    } else {
                        0
                    };
                    let curve_idx = if *curves_per_sec == 1 {
                        Some(0usize)
                    } else {
                        let (at0, o0, n0, curves0) = &sec_curves[span];
                        let edge_mid = face_edge_pts
                            .get(&f)
                            .and_then(|pts| {
                                if *has_explicit {
                                    pts.iter().copied().min_by(|a, c| dot(sub(*a, *o0), *n0).abs().total_cmp(&dot(sub(*c, *o0), *n0).abs()))
                                } else {
                                    pts.iter().copied().min_by(|a, c| (dot(*a, *w) - at0).abs().total_cmp(&(dot(*c, *w) - at0).abs()))
                                }
                            });
                        if let Some(q) = edge_mid {
                            nearest_curve(k, curves0, q)?.map(|(i, _)| i)
                        } else {
                            let p = p3(face_internal_point(k, b, f)?);
                            let q = if *has_explicit {
                                let d = dot(sub(p, *o0), *n0);
                                [p[0] - n0[0] * d, p[1] - n0[1] * d, p[2] - n0[2] * d]
                            } else {
                                let h = dot(p, *w);
                                [p[0] + w[0] * (*at0 - h), p[1] + w[1] * (*at0 - h), p[2] + w[2] * (*at0 - h)]
                            };
                            nearest_curve(k, curves0, q)?.map(|(i, _)| i)
                        }
                    };
                    curve_idx.map(|i| Role::Side((span * *curves_per_sec + i) as u32))
                } else {
                    None
                }
            }
            _ => return Err(BrepError::Input("names: not a generator".into())),
        };
        out.push(role.map(|role| Names::from([FaceName { origin: key, role }])).unwrap_or_default());
    }
    Ok(out)
}

/// The curve nearest `q` and how far it is.
fn nearest_curve(k: &Kernel, curves: &[Curve], q: [f64; 3]) -> Result<Option<(usize, f64)>, BrepError> {
    let mut best: Option<(usize, f64)> = None;
    for (i, c) in curves.iter().enumerate() {
        let d = curve_closest_point(k, c, Point3::new(q[0], q[1], q[2]))?.closest.distance;
        if best.is_none_or(|(_, b)| d < b) {
            best = Some((i, d));
        }
    }
    Ok(best)
}

/// How far `p` is from the triangles of one face of a mesh.
fn mesh_distance(m: &TessMesh, face: u32, p: [f64; 3]) -> f64 {
    let v = |i: u32| {
        let q = m.mesh.vertices[i as usize];
        [q.x, q.y, q.z]
    };
    let cross = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let mut best = f64::MAX;
    for (t, tri) in m.mesh.triangles.iter().enumerate() {
        if m.tri_face[t] != face {
            continue;
        }
        let (a, b, c) = (v(tri[0]), v(tri[1]), v(tri[2]));
        let n = cross(sub(b, a), sub(c, a));
        let nn = dot(n, n);
        if nn < 1e-30 {
            continue;
        }
        let inside = |u: [f64; 3], w: [f64; 3]| dot(cross(sub(w, u), sub(p, u)), n) >= 0.0;
        let d = if inside(a, b) && inside(b, c) && inside(c, a) {
            (dot(sub(p, a), n) / nn.sqrt()).abs()
        } else {
            [(a, b), (b, c), (c, a)]
                .iter()
                .map(|&(u, w)| {
                    let e = sub(w, u);
                    let s = (dot(sub(p, u), e) / dot(e, e).max(1e-30)).clamp(0.0, 1.0);
                    let q = [u[0] + e[0] * s, u[1] + e[1] * s, u[2] + e[2] * s];
                    dot(sub(p, q), sub(p, q)).sqrt()
                })
                .fold(f64::MAX, f64::min)
        };
        best = best.min(d);
    }
    best
}

/// How `p` lies on face `g` (at `offset` from its surface, within `tol`): None off its surface;
/// Some(true) inside its trimmed area; Some(false) on its surface but outside or on its boundary.
#[allow(clippy::too_many_arguments)]
fn lies_on(
    k: &Kernel,
    body: &mut Body,
    g: FaceId,
    bbox: ([f64; 3], [f64; 3]),
    mesh_cache: &mut Option<TessMesh>,
    p: [f64; 3],
    offset: f64,
    tol: f64,
) -> Result<Option<bool>, BrepError> {
    let mut plane_on = false;
    let found = {
        let Some(surface) = body.face(g)?.surface.as_ref() else { return Ok(None) };
        if let SurfaceKind::Plane(plane) = surface.kind() {
            let n = plane.evaluate_normal();
            let o = plane.position().origin();
            let d = ((p[0] - o.x) * n.x + (p[1] - o.y) * n.y + (p[2] - o.z) * n.z).abs();
            if (d - offset).abs() > tol {
                return Ok(None);
            }
            plane_on = true;
            let (lo, hi) = bbox;
            let reach = offset + tol + 1e-6;
            if (0..3).any(|i| p[i] < lo[i] - reach || p[i] > hi[i] + reach) {
                return Ok(Some(false));
            }
        }
        match surface_closest_point(k, surface, Point3::new(p[0], p[1], p[2])) {
            Ok(cp) => Some(cp),
            Err(e) if e.root_cause().is_cancelled() => return Err(e.into()),
            Err(_) => None,
        }
    };
    let Some(cp) = found else { return Ok(plane_on.then_some(false)) };
    if (cp.closest.distance - offset).abs() > tol {
        return Ok(plane_on.then_some(false));
    }
    let (lo, hi) = bbox;
    let reach = offset + tol + 1e-6;
    if (0..3).any(|i| p[i] < lo[i] - reach || p[i] > hi[i] + reach) {
        return Ok(Some(false));
    }
    for uv in &cp.uvs {
        let c = match face_classify_uv(k, body, g, *uv) {
            Ok(c) => c,
            // The classifier is not ported for every surface: the face's own triangles then.
            // Retry coarser chords if a tight triangulation fails on degenerate poles (e.g. cone apex).
            Err(e) if e.root_cause().is_cancelled() => return Err(e.into()),
            Err(_) => {
                if mesh_cache.is_none() {
                    let mut last_err = None;
                    for chord in [0.005, 0.02, 0.05, 0.1] {
                        match tessellate(k, body, &TessOptions { chord, ..TessOptions::default() }) {
                            Ok(m) => {
                                *mesh_cache = Some(m);
                                last_err = None;
                                break;
                            }
                            Err(BrepError::Cancelled) => return Err(BrepError::Cancelled),
                            Err(err) => last_err = Some(err),
                        }
                    }
                    if let Some(err) = last_err {
                        return Err(err);
                    }
                }
                let mesh = mesh_cache.as_ref().unwrap();
                let dist_tol = (2.0 * mesh.chord).max(0.02);
                if mesh_distance(mesh, g.index() as u32, p) < dist_tol { PointClassType::Face } else { PointClassType::Nothing }
            }
        };
        if c == PointClassType::Face {
            return Ok(Some(true));
        }
    }
    Ok(Some(false))
}

fn face_boxes(k: &Kernel, body: &mut Body, faces: &[FaceId]) -> Result<Vec<([f64; 3], [f64; 3])>, BrepError> {
    let mut out = Vec::with_capacity(faces.len());
    for &f in faces {
        let bb = face_bounding_box(k, body, f, false)?;
        out.push((p3(bb.min()), p3(bb.max())));
    }
    Ok(out)
}

fn boxes_overlap(a: ([f64; 3], [f64; 3]), b: ([f64; 3], [f64; 3]), pad: f64) -> bool {
    (0..3).all(|i| a.0[i] <= b.1[i] + pad && a.1[i] + pad >= b.0[i])
}

fn boxes_equal(a: ([f64; 3], [f64; 3]), b: ([f64; 3], [f64; 3]), tol: f64) -> bool {
    (0..3).all(|i| (a.0[i] - b.0[i]).abs() <= tol && (a.1[i] - b.1[i]).abs() <= tol)
}

fn point_in_box(p: [f64; 3], b: ([f64; 3], [f64; 3]), pad: f64) -> bool {
    (0..3).all(|i| p[i] >= b.0[i] - pad && p[i] <= b.1[i] + pad)
}

fn box_union_extent(a: ([f64; 3], [f64; 3]), b: ([f64; 3], [f64; 3])) -> Extent3d {
    let lo = Point3::new(a.0[0].min(b.0[0]), a.0[1].min(b.0[1]), a.0[2].min(b.0[2]));
    let hi = Point3::new(a.1[0].max(b.1[0]), a.1[1].max(b.1[1]), a.1[2].max(b.1[2]));
    Extent3d::from_points(lo, hi)
}

/// Fast geometric equality test for two surfaces at `offset == 0.0` (no iterative closest-point solve).
fn surfaces_same(
    k: &Kernel,
    a: &Surface,
    b: &Surface,
    box_a: ([f64; 3], [f64; 3]),
    box_b: ([f64; 3], [f64; 3]),
    tol: f64,
) -> bool {
    if std::ptr::eq(a, b) {
        return true;
    }
    match (a.kind(), b.kind()) {
        (SurfaceKind::Plane(pa), SurfaceKind::Plane(pb)) => {
            let na = pa.evaluate_normal();
            let nb = pb.evaluate_normal();
            let cos = na.dot(nb).abs();
            if cos < 1.0 - 1e-6 {
                return false;
            }
            let c = [
                0.5 * (box_a.0[0] + box_a.1[0]),
                0.5 * (box_a.0[1] + box_a.1[1]),
                0.5 * (box_a.0[2] + box_a.1[2]),
            ];
            let oa = pa.position().origin();
            let proj = (c[0] - oa.x) * na.x + (c[1] - oa.y) * na.y + (c[2] - oa.z) * na.z;
            let pt_on_a = [c[0] - proj * na.x, c[1] - proj * na.y, c[2] - proj * na.z];
            let ob = pb.position().origin();
            let d = ((pt_on_a[0] - ob.x) * nb.x + (pt_on_a[1] - ob.y) * nb.y + (pt_on_a[2] - ob.z) * nb.z).abs();
            let sin = (1.0 - cos * cos).max(0.0).sqrt();
            let diag = ((box_a.1[0] - box_a.0[0]).powi(2)
                + (box_a.1[1] - box_a.0[1]).powi(2)
                + (box_a.1[2] - box_a.0[2]).powi(2))
            .sqrt();
            d + 0.5 * sin * diag <= tol
        }
        (SurfaceKind::ProceduralBlend(pa), SurfaceKind::ProceduralBlend(pb)) => pa.net().approx_eq(pb.net()),
        (SurfaceKind::BallPatch(pa), SurfaceKind::BallPatch(pb)) => pa.approx_eq(pb),
        (SurfaceKind::BSpline(pa), SurfaceKind::BSpline(pb)) => pa.approx_eq(pb),
        (SurfaceKind::Cone(_), SurfaceKind::Cone(_))
        | (SurfaceKind::Sphere(_), SurfaceKind::Sphere(_))
        | (SurfaceKind::Torus(_), SurfaceKind::Torus(_))
        | (SurfaceKind::Sphere(_), SurfaceKind::Torus(_))
        | (SurfaceKind::Torus(_), SurfaceKind::Sphere(_)) => {
            let region = box_union_extent(box_a, box_b);
            a.same_analytic_surface(b, tol, &region) == Some(true)
        }
        (SurfaceKind::SurfOfRevolution(pa), SurfaceKind::SurfOfRevolution(pb)) => pa.approx_eq(k, pb).unwrap_or(false),
        (SurfaceKind::SurfOfExtrusion(pa), SurfaceKind::SurfOfExtrusion(pb)) => pa.approx_eq(k, pb).unwrap_or(false),
        _ => false,
    }
}

/// Fast negative filter at `offset == 0.0`: returns `true` only when `a` and `b` cannot be the
/// same surface within `tol`, avoiding expensive `surface_closest_point` calls on distant or
/// incompatible neighboring surfaces (especially `ProceduralBlend` fillets).
fn surfaces_disjoint_zero(
    k: &Kernel,
    a: &Surface,
    b: &Surface,
    pt_a: [f64; 3],
    box_a: ([f64; 3], [f64; 3]),
    box_b: ([f64; 3], [f64; 3]),
    tol: f64,
) -> bool {
    if a.is_other_analytic_kind(b) {
        return true;
    }
    match (a.kind(), b.kind()) {
        (SurfaceKind::Plane(pa), SurfaceKind::Plane(pb)) => {
            let na = pa.evaluate_normal();
            let nb = pb.evaluate_normal();
            let cos = na.dot(nb).abs();
            if cos < 0.999 {
                return true;
            }
            let ob = pb.position().origin();
            let d = ((pt_a[0] - ob.x) * nb.x + (pt_a[1] - ob.y) * nb.y + (pt_a[2] - ob.z) * nb.z).abs();
            let sin = (1.0 - cos * cos).max(0.0).sqrt();
            let diag = ((box_a.1[0] - box_a.0[0]).powi(2)
                + (box_a.1[1] - box_a.0[1]).powi(2)
                + (box_a.1[2] - box_a.0[2]).powi(2))
            .sqrt();
            d > tol + sin * diag
        }
        (SurfaceKind::Plane(_), SurfaceKind::BallPatch(_))
        | (SurfaceKind::BallPatch(_), SurfaceKind::Plane(_))
        | (SurfaceKind::Cone(_), SurfaceKind::BallPatch(_))
        | (SurfaceKind::BallPatch(_), SurfaceKind::Cone(_)) => true,
        (SurfaceKind::Plane(pa), SurfaceKind::ProceduralBlend(pb)) => {
            // A rolling-ball fillet's surface midpoint lies well off any adjacent plane.
            let dom = pb.net().natural_uv_domain();
            if let Ok(q) = b.evaluate_point(k, dom.mid()) {
                let na = pa.evaluate_normal();
                let oa = pa.position().origin();
                let d = ((q.x - oa.x) * na.x + (q.y - oa.y) * na.y + (q.z - oa.z) * na.z).abs();
                if d > tol * 10.0 {
                    return true;
                }
            }
            false
        }
        (_, SurfaceKind::Plane(pb)) => {
            let nb = pb.evaluate_normal();
            let ob = pb.position().origin();
            let d = ((pt_a[0] - ob.x) * nb.x + (pt_a[1] - ob.y) * nb.y + (pt_a[2] - ob.z) * nb.z).abs();
            d > tol
        }
        (SurfaceKind::Cone(_), SurfaceKind::Cone(_))
        | (SurfaceKind::Sphere(_), SurfaceKind::Sphere(_))
        | (SurfaceKind::Torus(_), SurfaceKind::Torus(_))
        | (SurfaceKind::Sphere(_), SurfaceKind::Torus(_))
        | (SurfaceKind::Torus(_), SurfaceKind::Sphere(_)) => {
            let region = box_union_extent(box_a, box_b);
            a.same_analytic_surface(b, tol * 4.0, &region) == Some(false)
        }
        _ => false,
    }
}

/// Sample points of each face: its interior point and the centres of a few of its triangles, put
/// back on its surface. Only called lazily when a face has ambiguous multi-surface overlap.
fn samples(k: &Kernel, b: &mut Body) -> Result<Vec<Vec<[f64; 3]>>, BrepError> {
    let faces = faces_of(b)?;
    let mesh = tessellate(k, b, &TessOptions { chord: 0.05, ..TessOptions::default() })?;
    let mut by_face: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for (t, f) in mesh.tri_face.iter().enumerate() {
        by_face.entry(*f).or_default().push(t);
    }
    let mut out = Vec::with_capacity(faces.len());
    for f in faces {
        let mut pts = vec![p3(face_internal_point(k, b, f)?)];
        let tris = by_face.get(&(f.index() as u32)).map(Vec::as_slice).unwrap_or_default();
        let pick = SAMPLES.min(tris.len());
        let is_plane = b.face(f)?.surface.as_ref().is_some_and(|s| matches!(s.kind(), SurfaceKind::Plane(_)));
        for j in 0..pick {
            let t = mesh.mesh.triangles[tris[j * tris.len() / pick]];
            let v = |i: u32| {
                let q = mesh.mesh.vertices[i as usize];
                [q.x, q.y, q.z]
            };
            let (a, bb, c) = (v(t[0]), v(t[1]), v(t[2]));
            let centre = [(a[0] + bb[0] + c[0]) / 3.0, (a[1] + bb[1] + c[1]) / 3.0, (a[2] + bb[2] + c[2]) / 3.0];
            if is_plane {
                pts.push(centre);
                continue;
            }
            let Some(surface) = b.face(f)?.surface.as_ref() else { continue };
            match surface_closest_point(k, surface, Point3::new(centre[0], centre[1], centre[2])) {
                Ok(cp) => pts.push(p3(cp.closest.point)),
                Err(e) if e.root_cause().is_cancelled() => return Err(e.into()),
                Err(_) => {}
            }
        }
        out.push(pts);
    }
    Ok(out)
}

fn ensure_in_pt0(
    k: &Kernel,
    body: &mut Body,
    in_faces: &[FaceId],
    cache: &mut Vec<Option<[f64; 3]>>,
    q: usize,
) -> Result<[f64; 3], BrepError> {
    if let Some(pt) = cache[q] {
        return Ok(pt);
    }
    let pt = p3(face_internal_point(k, body, in_faces[q])?);
    cache[q] = Some(pt);
    Ok(pt)
}

/// The input faces an output face comes from: those its sample points lie on the surface of;
/// where there are several such same-surface candidates, only those holding one of its points in
/// their trimmed area, or one of whose points it holds in its own.
#[allow(clippy::too_many_arguments)]
fn carriers(
    k: &Kernel,
    out: &mut Body,
    face_idx: usize,
    face: FaceId,
    out_box: ([f64; 3], [f64; 3]),
    out_mesh: &mut Option<TessMesh>,
    out_pt0: &mut Option<[f64; 3]>,
    out_pts: &mut Option<Vec<Vec<[f64; 3]>>>,
    inputs: &mut [Body],
    in_faces: &[Vec<FaceId>],
    in_boxes: &[Vec<([f64; 3], [f64; 3])>],
    in_meshes: &mut [Option<TessMesh>],
    in_pt0: &mut [Vec<Option<[f64; 3]>>],
    in_pts: &mut [Option<Vec<Vec<[f64; 3]>>>],
    offset: f64,
    tol: f64,
) -> Result<Vec<(usize, usize)>, BrepError> {
    let mut candidates: Vec<((usize, usize), bool)> = Vec::new();
    let pad = offset + tol + 1e-3;
    let zero_offset = offset == 0.0;
    let get_out_pt0 = |out: &mut Body, slot: &mut Option<[f64; 3]>| -> Result<[f64; 3], BrepError> {
        if let Some(pt) = *slot {
            return Ok(pt);
        }
        let pt = p3(face_internal_point(k, out, face)?);
        *slot = Some(pt);
        Ok(pt)
    };
    for (j, body) in inputs.iter_mut().enumerate() {
        // Fast path for unmodified survivors (the vast majority of faces in blends and booleans):
        // an input face with identical bounding box and surface is an exact match, skipping
        // `face_internal_point`, `surface_closest_point`, and non-coincident neighboring faces
        // in the same input body.
        let mut exact_match: Option<usize> = None;
        if zero_offset {
            if let Some(out_surf) = out.face(face)?.surface.as_ref() {
                for (q, &g) in in_faces[j].iter().enumerate() {
                    let ib = in_boxes[j][q];
                    if !boxes_equal(out_box, ib, 1e-4) {
                        continue;
                    }
                    if let Some(in_surf) = body.face(g)?.surface.as_ref() {
                        if surfaces_same(k, out_surf, in_surf, out_box, ib, tol) {
                            exact_match = Some(q);
                            break;
                        }
                    }
                }
            }
        }
        if let Some(eq) = exact_match {
            candidates.push(((j, eq), true));
            let mut extra_same = Vec::new();
            if let Some(out_surf) = out.face(face)?.surface.as_ref() {
                for (q, &g) in in_faces[j].iter().enumerate() {
                    if q == eq {
                        continue;
                    }
                    let ib = in_boxes[j][q];
                    if !boxes_overlap(out_box, ib, pad) {
                        continue;
                    }
                    if let Some(in_surf) = body.face(g)?.surface.as_ref() {
                        if surfaces_same(k, out_surf, in_surf, out_box, ib, tol) {
                            extra_same.push((q, g, ib));
                        }
                    }
                }
            }
            for (q, g, ib) in extra_same {
                let pt0 = get_out_pt0(out, out_pt0)?;
                let on = lies_on(k, body, g, ib, &mut in_meshes[j], pt0, 0.0, tol)?.unwrap_or(false);
                candidates.push(((j, q), on));
            }
            continue;
        }
        for (q, &g) in in_faces[j].iter().enumerate() {
            let ib = in_boxes[j][q];
            if !boxes_overlap(out_box, ib, pad) {
                continue;
            }
            let pt0 = get_out_pt0(out, out_pt0)?;
            let mut same = false;
            let mut is_non_analytic = false;
            if zero_offset {
                if let (Some(out_surf), Some(in_surf)) = (out.face(face)?.surface.as_ref(), body.face(g)?.surface.as_ref()) {
                    if surfaces_disjoint_zero(k, out_surf, in_surf, pt0, out_box, ib, tol) {
                        continue;
                    }
                    same = surfaces_same(k, out_surf, in_surf, out_box, ib, tol);
                    is_non_analytic = !matches!(
                        in_surf.kind(),
                        SurfaceKind::Plane(_) | SurfaceKind::Cone(_) | SurfaceKind::Sphere(_) | SurfaceKind::Torus(_)
                    );
                }
            }
            let mut on = lies_on(k, body, g, ib, &mut in_meshes[j], pt0, offset, tol)?;
            if on.is_none() && same {
                // Coplanar/coaxial face whose bounded NURB UV domain did not contain `pt0`.
                on = Some(false);
            } else if on.is_none() && zero_offset && is_non_analytic {
                // Merged face where `pt0` landed outside a finite NURB/BSpline input face's UV
                // domain (even inside its axis-aligned bbox when rotated): check `g`'s own
                // interior point against `out` if it falls inside `out_box`.
                let q_pt0 = ensure_in_pt0(k, body, &in_faces[j], &mut in_pt0[j], q)?;
                if point_in_box(q_pt0, out_box, pad)
                    && lies_on(k, out, face, out_box, out_mesh, q_pt0, 0.0, tol)? == Some(true)
                {
                    on = Some(true);
                }
            }
            if let Some(inside) = on {
                candidates.push(((j, q), inside));
            }
        }
    }
    // For offset / shell inner faces, fall back to extra sample points if the single interior point
    // missed an approximated offset surface.
    if candidates.is_empty() && !zero_offset {
        if out_pts.is_none() {
            *out_pts = Some(samples(k, out)?);
        }
        let extra = out_pts.as_ref().map(|s| s[face_idx].as_slice()).unwrap_or_default();
        if extra.len() > 1 {
            for (j, body) in inputs.iter_mut().enumerate() {
                for (q, &g) in in_faces[j].iter().enumerate() {
                    let ib = in_boxes[j][q];
                    if !boxes_overlap(out_box, ib, pad) {
                        continue;
                    }
                    let mut on = None;
                    for &p in &extra[1..] {
                        match lies_on(k, body, g, ib, &mut in_meshes[j], p, offset, tol)? {
                            Some(true) => {
                                on = Some(true);
                                break;
                            }
                            Some(false) => on = Some(false),
                            None => {}
                        }
                    }
                    if let Some(inside) = on {
                        candidates.push(((j, q), inside));
                    }
                }
            }
        }
    }
    if candidates.len() <= 1 {
        return Ok(candidates.into_iter().map(|(c, _)| c).collect());
    }
    let mut kept = Vec::new();
    for ((j, q), inside) in candidates {
        let mut keep = inside;
        if !keep {
            let q_pt0 = ensure_in_pt0(k, &mut inputs[j], &in_faces[j], &mut in_pt0[j], q)?;
            if point_in_box(q_pt0, out_box, pad)
                && lies_on(k, out, face, out_box, out_mesh, q_pt0, offset, tol)? == Some(true)
            {
                keep = true;
            }
        }
        if !keep {
            // Partial overlap where neither single interior point fell inside the other face:
            // lazily sample triangle centers on both faces.
            if out_pts.is_none() {
                *out_pts = Some(samples(k, out)?);
            }
            let ib = in_boxes[j][q];
            if let Some(extra) = out_pts.as_ref().map(|s| s[face_idx].clone()) {
                for p in extra.into_iter().skip(1) {
                    if point_in_box(p, ib, pad)
                        && lies_on(k, &mut inputs[j], in_faces[j][q], ib, &mut in_meshes[j], p, offset, tol)? == Some(true)
                    {
                        keep = true;
                        break;
                    }
                }
            }
            if !keep {
                if in_pts[j].is_none() {
                    in_pts[j] = Some(samples(k, &mut inputs[j])?);
                }
                for p in in_pts[j].as_ref().map(|s| s[q].clone()).unwrap_or_default().into_iter().skip(1) {
                    if point_in_box(p, out_box, pad)
                        && lies_on(k, out, face, out_box, out_mesh, p, offset, tol)? == Some(true)
                    {
                        keep = true;
                        break;
                    }
                }
            }
        }
        if keep {
            kept.push((j, q));
        }
    }
    Ok(kept)
}

/// The names of a pull's prism (`normal` and `on` the pulled face's, moved `by`), face by face:
/// its far cap, where the moved face lies, takes the pulled face's names `pulled`; the rest none.
pub fn pull_caps(k: &Kernel, prism: &mut Body, normal: [f64; 3], on: [f64; 3], by: f64, pulled: &Names) -> Result<Vec<Names>, BrepError> {
    crate::guard::check_entry(k, "pull_caps")?;
    let faces = faces_of(prism)?;
    let mut out = Vec::with_capacity(faces.len());
    for f in faces {
        let (_, n) = face_kind(k, prism, f)?;
        let cap = match n {
            Some(n) if dot(n, normal).abs() > 0.999 => (dot(sub(p3(face_internal_point(k, prism, f)?), on), normal) - by).abs() < ON * 10.0,
            _ => false,
        };
        out.push(if cap { pulled.clone() } else { Names::new() });
    }
    Ok(out)
}

/// The names of a radial cylindrical/conical pull band: the curved wall lying at the target
/// radius (`r0_target`..`r1_target` along `[c0, c0 + axis * length]`) carries `pulled`; the rest none.
pub fn pull_radial_caps(
    k: &Kernel,
    band: &mut Body,
    c0: [f64; 3],
    axis: [f64; 3],
    length: f64,
    r0_target: f64,
    r1_target: f64,
    pulled: &Names,
) -> Result<Vec<Names>, BrepError> {
    crate::guard::check_entry(k, "pull_radial_caps")?;
    let faces = faces_of(band)?;
    let mut out = Vec::with_capacity(faces.len());
    for f in faces {
        let (_, n) = face_kind(k, band, f)?;
        let wall = if n.is_none() {
            let pt = p3(face_internal_point(k, band, f)?);
            let rel = sub(pt, c0);
            let t = dot(rel, axis);
            let on_axis = [c0[0] + axis[0] * t, c0[1] + axis[1] * t, c0[2] + axis[2] * t];
            let rad_vec = sub(pt, on_axis);
            let r = dot(rad_vec, rad_vec).sqrt();
            let frac = (t / length.max(1e-9)).clamp(-0.5, 1.5);
            let r_exp = r0_target + (r1_target - r0_target) * frac;
            (r - r_exp).abs() < (ON * 10.0).max(0.05)
        } else {
            false
        };
        out.push(if wall { pulled.clone() } else { Names::new() });
    }
    Ok(out)
}

/// Only the narrow cylinder carries names into the drilled body. Its far cap faces along
/// the drill direction, and supplies the floor of a blind hole.
pub fn hole_faces(k: &Kernel, shaft: &mut Body, key: Key, dir: [f64; 3], blind: bool) -> Result<Vec<Names>, BrepError> {
    crate::guard::check_entry(k, "hole_faces")?;
    let mut out = Vec::new();
    for f in faces_of(shaft)? {
        let (_, normal) = face_kind(k, shaft, f)?;
        let face = match normal {
            None => Some(Face::Wall),
            Some(n) if blind && dot(n, dir) > 0.0 => Some(Face::Floor),
            _ => None,
        };
        out.push(face.map(|f| Names::from([FaceName { origin: key, role: Role::Named(f) }])).unwrap_or_default());
    }
    Ok(out)
}

/// An edge a fillet or chamfer took: its points, and the names of its two faces.
#[derive(Clone, Debug)]
pub struct Picked {
    pub points: Vec<[f64; 3]>,
    pub sides: [Names; 2],
}

/// A corner vertex a vertex bevel took: its position, and the names of the faces meeting at it.
#[derive(Clone, Debug)]
pub struct PickedVertex {
    pub at: [f64; 3],
    pub faces: Vec<Names>,
}

/// The edges `ids` of a body with names `names`, as a blend step records them.
pub fn picked(k: &Kernel, b: &mut Body, names: &[Names], ids: &[EdgeId]) -> Result<Vec<Picked>, BrepError> {
    crate::guard::check_entry(k, "picked")?;
    let infos = query::edges(k, b)?;
    let faces = faces_of(b)?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let Some(info) = infos.iter().find(|e| e.id == *id) else { continue };
        let fs = edge_faces(b, *id)?;
        if fs.len() != 2 {
            continue;
        }
        let side = |f: FaceId| faces.iter().position(|g| *g == f).map(|i| names[i].clone()).unwrap_or_default();
        out.push(Picked { points: info.points.clone(), sides: [side(fs[0]), side(fs[1])] });
    }
    Ok(out)
}

/// What a modifying step's names need beyond its bodies.
pub struct Step<'a> {
    pub key: Key,
    /// An offset's distance (its faces lie that far from their carriers).
    pub offset: f64,
    /// A shell's wall: an inner face lies that far inside its outer one.
    pub shell: f64,
    /// A fillet's or chamfer's edges and size; `fillet` tells which.
    pub blend: Option<(&'a [Picked], f64, bool)>,
    /// A vertex bevel's picked corners, so every fresh corner face gets `Role::Corner(...)`.
    pub vertex_bevel: Option<&'a [PickedVertex]>,
    /// Multi-operand boolean step: tag each output face with `Role::Operand(j)` for every
    /// contributing input operand `j` so intersection seam edges are exact.
    pub boolean: bool,
}

/// How far `p` is from a polyline.
pub(crate) fn polyline_distance(points: &[[f64; 3]], p: [f64; 3]) -> f64 {
    points
        .windows(2)
        .map(|w| {
            let (a, b) = (w[0], w[1]);
            let ab = sub(b, a);
            let t = (dot(sub(p, a), ab) / dot(ab, ab).max(1e-30)).clamp(0.0, 1.0);
            let q = [a[0] + ab[0] * t, a[1] + ab[1] * t, a[2] + ab[2] * t];
            dot(sub(p, q), sub(p, q)).sqrt()
        })
        .fold(f64::MAX, f64::min)
}

/// The names of a modifying step's output body (`inputs` as the step took them, `in_names`
/// theirs), face by face in the body's order.
pub fn carry(k: &Kernel, out: &mut Body, inputs: &mut [Body], in_names: &[Vec<Names>], step: &Step) -> Result<Vec<Names>, BrepError> {
    crate::guard::check_entry(k, "carry")?;
    let faces = faces_of(out)?;
    let out_boxes = face_boxes(k, out, &faces)?;
    let mut out_pt0: Vec<Option<[f64; 3]>> = vec![None; faces.len()];
    let mut out_pts: Option<Vec<Vec<[f64; 3]>>> = None;
    let mut out_mesh: Option<TessMesh> = None;
    let mut in_faces = Vec::with_capacity(inputs.len());
    let mut in_boxes = Vec::with_capacity(inputs.len());
    let mut in_pt0: Vec<Vec<Option<[f64; 3]>>> = Vec::with_capacity(inputs.len());
    for body in inputs.iter_mut() {
        let fs = faces_of(body)?;
        let bs = face_boxes(k, body, &fs)?;
        in_pt0.push(vec![None; fs.len()]);
        in_faces.push(fs);
        in_boxes.push(bs);
    }
    let mut in_meshes: Vec<Option<TessMesh>> = (0..inputs.len()).map(|_| None).collect();
    let mut names: Vec<Names> = vec![Names::new(); faces.len()];
    let mut new_face = vec![false; faces.len()];
    let mut in_pts: Vec<Option<Vec<Vec<[f64; 3]>>>> = vec![None; inputs.len()];
    let tol = if step.offset != 0.0 { ON_OFFSET } else { ON };
    for (i, f) in faces.iter().enumerate() {
        let mut from = carriers(
            k,
            out,
            i,
            *f,
            out_boxes[i],
            &mut out_mesh,
            &mut out_pt0[i],
            &mut out_pts,
            inputs,
            &in_faces,
            &in_boxes,
            &mut in_meshes,
            &mut in_pt0,
            &mut in_pts,
            step.offset.abs(),
            tol,
        )?;
        let mut inner = false;
        if from.is_empty() && step.shell > 0.0 {
            from = carriers(
                k,
                out,
                i,
                *f,
                out_boxes[i],
                &mut out_mesh,
                &mut out_pt0[i],
                &mut out_pts,
                inputs,
                &in_faces,
                &in_boxes,
                &mut in_meshes,
                &mut in_pt0,
                &mut in_pts,
                step.shell,
                ON_OFFSET,
            )?;
            inner = !from.is_empty();
        }
        for (j, q) in &from {
            for n in &in_names[*j][*q] {
                names[i].insert(if inner { FaceName { origin: step.key, role: Role::Inner(Some(Box::new(n.clone()))) } } else { n.clone() });
            }
            if step.boolean {
                names[i].insert(FaceName { origin: step.key, role: Role::Operand(*j as u32) });
            }
        }
        if inner {
            names[i].insert(FaceName { origin: step.key, role: Role::Inner(None) });
        }
        new_face[i] = from.is_empty();
    }
    if let Some(verts) = step.vertex_bevel {
        for i in 0..faces.len() {
            if !new_face[i] {
                continue;
            }
            let sample = match out_pt0[i] {
                Some(p) => p,
                None => p3(face_internal_point(k, out, faces[i])?),
            };
            if let Some(pv) = verts.iter().min_by(|a, b| {
                let da = dot(sub(sample, a.at), sub(sample, a.at));
                let db = dot(sub(sample, b.at), sub(sample, b.at));
                da.total_cmp(&db)
            }) {
                let mut round: BTreeSet<FaceName> = BTreeSet::new();
                for fnames in &pv.faces {
                    for n in fnames {
                        if !matches!(n.role, Role::Operand(_)) {
                            round.insert(n.clone());
                        }
                    }
                }
                if !round.is_empty() {
                    names[i].insert(FaceName { origin: step.key, role: Role::Corner(round.into_iter().collect()) });
                }
            }
        }
        return Ok(names);
    }
    let Some((edges, size, fillet)) = step.blend else { return Ok(names) };
    // The result's adjacency, with the edges each pair of faces shares.
    let at = |f: FaceId| faces.iter().position(|g| *g == f);
    let mut adj: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); faces.len()];
    let mut shared: BTreeMap<(usize, usize), Vec<EdgeId>> = BTreeMap::new();
    for e in brep::p1::edges(out, None)? {
        let fs: Vec<usize> = edge_faces(out, e)?.into_iter().filter_map(at).collect();
        for x in &fs {
            for y in &fs {
                if x != y {
                    adj[*x].insert(*y);
                    shared.entry((*x, *y)).or_default().push(e);
                }
            }
        }
    }
    let infos = query::edges(k, out)?;
    let info_by_id: HashMap<EdgeId, &query::EdgeInfo> = infos.iter().map(|x| (x.id, x)).collect();
    let info = |e: EdgeId| info_by_id.get(&e).copied();
    // A rail: a fillet is tangent to its supports across the shared edge; a chamfer meets them
    // along an edge that keeps its distance from the input edge.
    let along = |e: &query::EdgeInfo, p: &Picked| {
        let (lo, hi) = e.points.iter().map(|x| polyline_distance(&p.points, *x)).fold((f64::MAX, f64::MIN), |(a, b), d| (a.min(d), b.max(d)));
        lo > 0.1 * size && hi - lo < 0.15 * size
    };
    let rail = |i: usize, j: usize, p: &Picked| shared.get(&(i, j)).is_some_and(|es| es.iter().any(|e| info(*e).is_some_and(|x| if fillet { x.smooth } else { along(x, p) })));
    // A blend face runs along the picked edge whose two faces are its rails; every piece of a
    // split edge takes that edge's one name.
    let mut corner = Vec::new();
    let mut along_of: Vec<Vec<usize>> = vec![Vec::new(); faces.len()];
    for i in 0..faces.len() {
        if !new_face[i] {
            continue;
        }
        let fits: Vec<usize> = (0..edges.len())
            .filter(|e| {
                let p = &edges[*e];
                let rails: Names = adj[i].iter().filter(|j| !new_face[**j] && rail(i, **j, p)).flat_map(|j| names[*j].iter().cloned()).collect();
                p.sides.iter().all(|side| side.iter().any(|n| rails.contains(n)))
            })
            .collect();
        if fits.is_empty() {
            corner.push(i);
            continue;
        }
        for e in &fits {
            for a in edges[*e].sides[0].iter().filter(|n| !matches!(n.role, Role::Operand(_))) {
                for b in edges[*e].sides[1].iter().filter(|n| !matches!(n.role, Role::Operand(_))) {
                    let (a, b) = if a <= b { (a, b) } else { (b, a) };
                    names[i].insert(FaceName { origin: step.key, role: Role::Blend(Box::new(a.clone()), Box::new(b.clone())) });
                }
            }
            // Carry common boolean-operand membership onto same-operand blends so downstream
            // `{seam: true}` selectors still include seam edges bordering this blend face.
            for n in edges[*e].sides[0].iter().filter(|n| matches!(n.role, Role::Operand(_))) {
                if edges[*e].sides[1].contains(n) {
                    names[i].insert(n.clone());
                }
            }
        }
        along_of[i] = fits;
    }
    // A corner patch: the input faces of the edges whose blends meet at it.
    for i in corner {
        let mut round: BTreeSet<FaceName> = BTreeSet::new();
        let mut common_ops: Option<BTreeSet<FaceName>> = None;
        for j in &adj[i] {
            for e in &along_of[*j] {
                for side in &edges[*e].sides {
                    round.extend(side.iter().filter(|n| !matches!(n.role, Role::Operand(_))).cloned());
                }
            }
            if !along_of[*j].is_empty() {
                let ops: BTreeSet<FaceName> = names[*j].iter().filter(|n| matches!(n.role, Role::Operand(_))).cloned().collect();
                common_ops = Some(match common_ops {
                    None => ops,
                    Some(prev) => prev.intersection(&ops).cloned().collect(),
                });
            }
        }
        if !round.is_empty() {
            names[i].insert(FaceName { origin: step.key, role: Role::Corner(round.into_iter().collect()) });
        }
        if let Some(ops) = common_ops {
            names[i].extend(ops);
        }
    }
    Ok(names)
}

/// The faces of a body (`names` its names) that carry `name`, by position in the body's order.
pub fn faces_named(names: &[Names], name: &FaceName) -> Vec<usize> {
    (0..names.len()).filter(|i| names[*i].iter().any(|n| matches(n, name))).collect()
}

/// A face's name answers a selector's: the same, or a corner that holds every face the selector's
/// corner names.
fn matches(have: &FaceName, want: &FaceName) -> bool {
    match (&have.role, &want.role) {
        (Role::Corner(h), Role::Corner(w)) => have.origin == want.origin && w.iter().all(|x| h.contains(x)),
        _ => have == want,
    }
}

/// The edges of a body between a face named `a` and one named `b`: every piece.
pub fn edges_named(b: &Body, names: &[Names], a: &FaceName, b_name: &FaceName) -> Result<Vec<EdgeId>, BrepError> {
    let faces = faces_of(b)?;
    let (sa, sb) = (faces_named(names, a), faces_named(names, b_name));
    let mut out = Vec::new();
    for e in brep::p1::edges(b, None)? {
        let fs: Vec<usize> = edge_faces(b, e)?.into_iter().filter_map(|f| faces.iter().position(|g| *g == f)).collect();
        if fs.len() == 2 && ((sa.contains(&fs[0]) && sb.contains(&fs[1])) || (sa.contains(&fs[1]) && sb.contains(&fs[0]))) {
            out.push(e);
        }
    }
    Ok(out)
}

/// The edges of a body between faces from distinct operands of its outermost boolean step
/// (exact intersection seam edges between merged objects). When `preferred_origin` is provided
/// and present on the body's faces, it is used directly instead of guessing by face count
/// (which can mis-pick an earlier nested boolean in multi-stage merges).
pub fn seam_edges(b: &Body, names: &[Names], preferred_origin: Option<Key>) -> Result<Vec<EdgeId>, BrepError> {
    let mut origin_counts: BTreeMap<Key, usize> = BTreeMap::new();
    for face_names in names {
        let mut seen = BTreeSet::new();
        for n in face_names {
            if matches!(n.role, Role::Operand(_)) && seen.insert(n.origin) {
                *origin_counts.entry(n.origin).or_default() += 1;
            }
        }
    }
    let seam_origin = match preferred_origin {
        Some(pref) if origin_counts.contains_key(&pref) => pref,
        _ => match origin_counts.iter().max_by_key(|(_, &c)| c) {
            Some((&origin, _)) => origin,
            None => return Ok(Vec::new()),
        },
    };
    let ops_of = |fi: usize| -> Vec<u32> {
        names[fi]
            .iter()
            .filter_map(|n| match n.role {
                Role::Operand(j) if n.origin == seam_origin => Some(j),
                _ => None,
            })
            .collect()
    };
    let faces = faces_of(b)?;
    let mut out = Vec::new();
    for e in brep::p1::edges(b, None)? {
        let fs: Vec<usize> = edge_faces(b, e)?.into_iter().filter_map(|f| faces.iter().position(|g| *g == f)).collect();
        if fs.len() == 2 {
            let a = ops_of(fs[0]);
            let c = ops_of(fs[1]);
            if !a.is_empty() && !c.is_empty() && a.iter().all(|x| !c.contains(x)) {
                out.push(e);
            }
        }
    }
    Ok(out)
}

/// A name as a script writes it, without the part it belongs to: `top`, `side(2)`,
/// `face(m.edge(top, front))`, `inner()`.
pub fn describe(n: &FaceName) -> String {
    match &n.role {
        Role::Named(f) => f.name().to_string(),
        Role::Side(i) => format!("side({i})"),
        Role::Inner(None) => "inner()".into(),
        Role::Inner(Some(of)) => format!("inner({})", describe(of)),
        Role::Blend(a, b) => format!("face(m.edge({}, {}))", describe(a), describe(b)),
        Role::Corner(round) => format!("corner({})", round.iter().map(describe).collect::<Vec<_>>().join(", ")),
        Role::Operand(j) => format!("operand({j})"),
    }
}

/// True when `miter`'s two faces are both `Role::Blend` faces from the same bevel step `origin`
/// whose rail edges share a common third face `C` while their other two faces `{A, B}` match
/// `base`'s two faces `(base.0, base.1)` — e.g. a top/bottom chamfer miter edge continuing a
/// vertical corner edge across a beveled cap.
fn is_bevel_miter_continuation(
    base: (&[&FaceName], &[&FaceName]),
    miter: (&[&FaceName], &[&FaceName]),
) -> bool {
    for &m0 in miter.0 {
        let Role::Blend(a0, b0) = &m0.role else { continue };
        for &m1 in miter.1 {
            if m1.origin != m0.origin {
                continue;
            }
            let Role::Blend(a1, b1) = &m1.role else { continue };
            let pairs = [
                (a0.as_ref(), b0.as_ref(), a1.as_ref(), b1.as_ref()),
                (a0.as_ref(), b0.as_ref(), b1.as_ref(), a1.as_ref()),
                (b0.as_ref(), a0.as_ref(), a1.as_ref(), b1.as_ref()),
                (b0.as_ref(), a0.as_ref(), b1.as_ref(), a1.as_ref()),
            ];
            for (c0, u, c1, v) in pairs {
                if c0 != c1 || u == v {
                    continue;
                }
                let direct = base.0.iter().any(|&x| x == u) && base.1.iter().any(|&x| x == v);
                let swapped = base.0.iter().any(|&x| x == v) && base.1.iter().any(|&x| x == u);
                if direct || swapped {
                    return true;
                }
            }
        }
    }
    false
}

/// `start` and the edges continuing it tangent at shared vertices (`all`: every edge with its
/// samples, ends included).
pub fn chain<I: Copy + PartialEq>(all: &[(I, &[[f64; 3]])], start: &[I]) -> Vec<I> {
    let empty: Vec<(I, &[[f64; 3]], Vec<Vec<&FaceName>>)> =
        all.iter().map(|&(id, pts)| (id, pts, Vec::new())).collect();
    bevel_chain(&empty, start)
}

/// `start` and every sharp edge continuing it across shared vertices — either tangent-continuous
/// (e.g. a straight edge flowing smoothly into a filleted corner arc) or a same-bevel miter
/// continuation (e.g. a corner edge continuing across a top or bottom chamfer).
pub fn bevel_chain<I: Copy + PartialEq>(
    all: &[(I, &[[f64; 3]], Vec<Vec<&FaceName>>)],
    start: &[I],
) -> Vec<I> {
    // Each end of an edge: its point and the edge's tangent leaving through it, from the quadratic
    // through its first three samples (a chord alone turns half a sample's angle off an arc's
    // tangent).
    let ends = |p: &[[f64; 3]]| -> Vec<([f64; 3], [f64; 3])> {
        let n = p.len();
        if n < 2 {
            return Vec::new();
        }
        let out = |a: [f64; 3], b: [f64; 3], c: Option<[f64; 3]>| {
            let d = match c {
                Some(c) => [0, 1, 2].map(|i| 3.0 * a[i] - 4.0 * b[i] + c[i]),
                None => sub(a, b),
            };
            let l = dot(d, d).sqrt().max(1e-30);
            [d[0] / l, d[1] / l, d[2] / l]
        };
        let third = |i: usize| (n >= 3).then(|| p[i]);
        vec![(p[0], out(p[0], p[1], third(2))), (p[n - 1], out(p[n - 1], p[n - 2], third(n.saturating_sub(3))))]
    };
    let straight = (3.0f64).to_radians().cos();
    let mut out: Vec<I> = start.to_vec();
    let mut at = 0;
    while at < out.len() {
        let Some(e) = all.iter().find(|x| x.0 == out[at]) else {
            at += 1;
            continue;
        };
        for (p, t) in ends(e.1) {
            for f in all {
                if out.contains(&f.0) {
                    continue;
                }
                let mut shared_vertex = false;
                let mut tangent = false;
                for (q, u) in ends(f.1) {
                    if dot(sub(p, q), sub(p, q)) < 1e-6 {
                        shared_vertex = true;
                        if dot(t, u) < -straight {
                            tangent = true;
                            break;
                        }
                    }
                }
                let miter = shared_vertex
                    && !tangent
                    && e.2.len() == 2
                    && f.2.len() == 2
                    && (is_bevel_miter_continuation((&e.2[0], &e.2[1]), (&f.2[0], &f.2[1]))
                        || is_bevel_miter_continuation((&f.2[0], &f.2[1]), (&e.2[0], &e.2[1])));
                if tangent || miter {
                    out.push(f.0);
                }
            }
        }
        at += 1;
    }
    out
}
