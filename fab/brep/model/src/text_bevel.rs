//! Fast, manifold planar-faceted B-rep builder for beveled/chamfered extruded text.
//!
//! Global rolling-ball `BrepFillet`/`BrepChamfer` on raw TTF/OTF Bezier glyph outlines fails on
//! tight serifs and inner notches even at 0.1 mm and takes seconds per glyph. This module builds a
//! closed manifold B-rep solid directly from flattened glyph [`Region`]s using progressive
//! edge-collapsing 2D inward offsets so every glyph in any system font bevels cleanly and fast.

use crate::guard::BrepError;
use crate::ops::Body;
use crate::profile::Frame;
use makepad_csg_brep::curve::curve::Curve;
use makepad_csg_brep::geom::tol::USE_DEFAULT;
use makepad_csg_brep::kernel::Kernel;
use makepad_csg_brep::math::Point3;
use makepad_csg_brep::primitive::api_curves;
use makepad_csg_brep::topology::brep::{p2, p3, p5, p8};
use makepad_csg_brep::topology::Brep;
use makepad_csg_cad::region::signed_area2;
use makepad_csg_cad::{Region, Tolerance};

const ROUND_ARC_SEGS: usize = 3;
const MAX_MITER: f64 = 2.4;
const COLLAPSE_EPS: f64 = 2e-3;
const POINT_EPS: f64 = 1e-3;

fn p3d(p: [f64; 3]) -> Point3 {
    Point3::new(p[0], p[1], p[2])
}

fn to_world(frame: &Frame, dir: [f64; 3], xy: [f64; 2], z: f64) -> [f64; 3] {
    [
        frame.origin[0] + frame.u[0] * xy[0] + frame.v[0] * xy[1] + dir[0] * z,
        frame.origin[1] + frame.u[1] * xy[0] + frame.v[1] * xy[1] + dir[1] * z,
        frame.origin[2] + frame.u[2] * xy[0] + frame.v[2] * xy[1] + dir[2] * z,
    ]
}

fn dist2(a: [f64; 2], b: [f64; 2]) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

fn sub2(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn dot2(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn cross2(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

/// Remove consecutive duplicate and near-collinear vertices from a closed 2D loop.
fn clean_loop(raw: &[[f64; 2]], want_ccw: bool) -> Vec<[f64; 2]> {
    let mut pts: Vec<[f64; 2]> = Vec::with_capacity(raw.len());
    for &p in raw {
        if pts.last().is_none_or(|prev| dist2(*prev, p) > COLLAPSE_EPS) {
            pts.push(p);
        }
    }
    while pts.len() > 2 && dist2(pts[0], pts[pts.len() - 1]) <= COLLAPSE_EPS {
        pts.pop();
    }
    if pts.len() < 3 {
        return Vec::new();
    }
    // Iteratively drop near-collinear vertices that add zero geometric turn.
    let mut changed = true;
    while changed && pts.len() > 3 {
        changed = false;
        let mut next = Vec::with_capacity(pts.len());
        let n = pts.len();
        for i in 0..n {
            let a = pts[(i + n - 1) % n];
            let b = pts[i];
            let c = pts[(i + 1) % n];
            let u = sub2(b, a);
            let v = sub2(c, b);
            let lu = u[0].hypot(u[1]);
            let lv = v[0].hypot(v[1]);
            if lu <= COLLAPSE_EPS || lv <= COLLAPSE_EPS {
                changed = true;
                continue;
            }
            let sin = cross2(u, v).abs() / (lu * lv);
            let cos = dot2(u, v) / (lu * lv);
            if sin < 2e-3 && cos > 0.0 {
                changed = true;
                continue;
            }
            next.push(b);
        }
        if next.len() >= 3 {
            pts = next;
        } else {
            break;
        }
    }
    if pts.len() < 3 {
        return Vec::new();
    }
    let area = signed_area2(&pts);
    if (want_ccw && area < 0.0) || (!want_ccw && area > 0.0) {
        pts.reverse();
    }
    pts
}

/// Remove exact duplicate consecutive vertices already snapped together by `sweep_loop_step`.
/// Never moves surviving vertices, so adjacent rings remain bit-for-bit watertight.
fn prune_collapsed(pts: &mut Vec<[f64; 2]>, eps: f64) {
    let mut i = 0;
    while pts.len() > 3 && i < pts.len() {
        let j = (i + 1) % pts.len();
        if dist2(pts[i], pts[j]) <= eps {
            pts.remove(j);
            if j < i {
                i = i.saturating_sub(1);
            }
        } else {
            i += 1;
        }
    }
}

/// Union-find snap vertices of collapsed edges to one exact centroid per connected chain.
fn snap_collapsed_chains(next_pts: &[[f64; 2]], eps: f64) -> (Vec<[f64; 2]>, Vec<bool>) {
    let n = next_pts.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    let mut collapsed = vec![false; n];
    for i in 0..n {
        let j = (i + 1) % n;
        if dist2(next_pts[i], next_pts[j]) <= eps {
            collapsed[i] = true;
            let ri = find(&mut parent, i);
            let rj = find(&mut parent, j);
            if ri != rj {
                parent[rj] = ri;
            }
        }
    }
    let mut sum = vec![[0.0f64; 2]; n];
    let mut cnt = vec![0usize; n];
    for i in 0..n {
        let r = find(&mut parent, i);
        sum[r][0] += next_pts[i][0];
        sum[r][1] += next_pts[i][1];
        cnt[r] += 1;
    }
    let snapped: Vec<[f64; 2]> = (0..n)
        .map(|i| {
            let r = find(&mut parent, i);
            let c = cnt[r] as f64;
            [sum[r][0] / c, sum[r][1] / c]
        })
        .collect();
    (snapped, collapsed)
}

/// Inward unit normal (pointing toward the bevel offset side: into solid for CCW outer, into
/// hole for CW hole) and miter velocity for every vertex of `pts`.
fn loop_normals_and_vels(pts: &[[f64; 2]]) -> Option<(Vec<[f64; 2]>, Vec<[f64; 2]>, Vec<bool>)> {
    let n = pts.len();
    if n < 3 {
        return None;
    }
    let mut normals = Vec::with_capacity(n);
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let len = dx.hypot(dy);
        if len <= 1e-9 {
            return None;
        }
        normals.push([-dy / len, dx / len]);
    }
    let mut vels = Vec::with_capacity(n);
    let mut clamped = Vec::with_capacity(n);
    for i in 0..n {
        let n1 = normals[(i + n - 1) % n];
        let n2 = normals[i];
        let c = dot2(n1, n2);
        let det = cross2(n1, n2);
        if c > 0.9999 {
            vels.push(n2);
            clamped.push(false);
        } else if det.abs() > 1e-6 {
            let vx = (n2[1] - n1[1]) / det;
            let vy = (n1[0] - n2[0]) / det;
            let vl = vx.hypot(vy);
            if vl > MAX_MITER {
                let s = MAX_MITER / vl;
                vels.push([vx * s, vy * s]);
                clamped.push(true);
            } else {
                vels.push([vx, vy]);
                clamped.push(false);
            }
        } else {
            let mx = n1[0] + n2[0];
            let my = n1[1] + n2[1];
            let ml = mx.hypot(my);
            if ml > 1e-9 {
                vels.push([mx / ml, my / ml]);
            } else {
                vels.push(n2);
            }
            clamped.push(true);
        }
    }
    Some((normals, vels, clamped))
}

type FacePoly = Vec<[f64; 3]>;

/// Advance `loop_pts` from `(d_cur, z_cur)` to `(d_target, z_target)` using exact edge-collapse
/// substeps, appending planar quads/triangles for the swept bevel skin to `faces`.
fn sweep_loop_step(
    pts: &mut Vec<[f64; 2]>,
    d_cur: f64,
    z_cur: f64,
    d_target: f64,
    z_target: f64,
    frame: &Frame,
    dir: [f64; 3],
    faces: &mut Vec<FacePoly>,
) -> bool {
    let total_d = d_target - d_cur;
    if total_d.abs() <= 1e-9 {
        // Pure vertical wall segment (z_cur -> z_target, zero inset).
        let n = pts.len();
        for i in 0..n {
            let j = (i + 1) % n;
            let a = to_world(frame, dir, pts[i], z_cur);
            let b = to_world(frame, dir, pts[j], z_cur);
            let c = to_world(frame, dir, pts[j], z_target);
            let d = to_world(frame, dir, pts[i], z_target);
            faces.push(vec![a, b, c, d]);
        }
        return true;
    }

    let mut rem_d = total_d;
    let mut cur_z = z_cur;
    let slope_z = (z_target - z_cur) / total_d;
    let max_iters = (pts.len() * 2).max(512);
    for _ in 0..max_iters {
        if rem_d <= 1e-7 {
            break;
        }
        if pts.len() < 3 {
            return false;
        }
        let Some((_, vels, clamped)) = loop_normals_and_vels(pts) else {
            return false;
        };
        let n = pts.len();
        let mut t_min = rem_d;
        for i in 0..n {
            let j = (i + 1) % n;
            let ex = pts[j][0] - pts[i][0];
            let ey = pts[j][1] - pts[i][1];
            let el = ex.hypot(ey);
            if el <= 1e-9 {
                continue;
            }
            let ux = ex / el;
            let uy = ey / el;
            let shrink = (vels[i][0] - vels[j][0]) * ux + (vels[i][1] - vels[j][1]) * uy;
            if shrink > 1e-9 {
                let t = el / shrink;
                if t > 1e-7 && t < t_min {
                    t_min = t;
                }
            }
        }
        let step = t_min.min(rem_d);
        let next_z = if (rem_d - step).abs() <= 1e-7 { z_target } else { cur_z + slope_z * step };
        let next_pts: Vec<[f64; 2]> = pts
            .iter()
            .zip(&vels)
            .map(|(p, v)| [p[0] + v[0] * step, p[1] + v[1] * step])
            .collect();

        let (snapped, collapsed) = snap_collapsed_chains(&next_pts, COLLAPSE_EPS);

        for i in 0..n {
            let j = (i + 1) % n;
            let a = to_world(frame, dir, pts[i], cur_z);
            let b = to_world(frame, dir, pts[j], cur_z);
            let c = to_world(frame, dir, snapped[j], next_z);
            let d = to_world(frame, dir, snapped[i], next_z);
            if collapsed[i] {
                faces.push(vec![a, b, c]);
            } else if clamped[i] || clamped[j] {
                faces.push(vec![a, b, c]);
                faces.push(vec![a, c, d]);
            } else {
                faces.push(vec![a, b, c, d]);
            }
        }

        *pts = snapped;
        prune_collapsed(pts, COLLAPSE_EPS * 0.5);
        cur_z = next_z;
        rem_d -= step;
    }
    rem_d <= 1e-5
}

/// Minimum Euclidean distance between two non-adjacent segments of different loops.
fn point_seg_dist(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let ab = sub2(b, a);
    let len2 = dot2(ab, ab);
    if len2 <= 1e-18 {
        return dist2(p, a);
    }
    let t = (dot2(sub2(p, a), ab) / len2).clamp(0.0, 1.0);
    dist2(p, [a[0] + ab[0] * t, a[1] + ab[1] * t])
}

fn seg_seg_dist(a0: [f64; 2], a1: [f64; 2], b0: [f64; 2], b1: [f64; 2]) -> f64 {
    let d = point_seg_dist(a0, b0, b1)
        .min(point_seg_dist(a1, b0, b1))
        .min(point_seg_dist(b0, a0, a1))
        .min(point_seg_dist(b1, a0, a1));
    d
}

fn min_loop_gap(loops: &[Vec<[f64; 2]>]) -> f64 {
    let mut best = f64::INFINITY;
    for li in 0..loops.len() {
        for lj in (li + 1)..loops.len() {
            let la = &loops[li];
            let lb = &loops[lj];
            for i in 0..la.len() {
                let a0 = la[i];
                let a1 = la[(i + 1) % la.len()];
                for j in 0..lb.len() {
                    let b0 = lb[j];
                    let b1 = lb[(j + 1) % lb.len()];
                    best = best.min(seg_seg_dist(a0, a1, b0, b1));
                }
            }
        }
    }
    best
}

/// Segment-segment proper intersection test (strict interior crossing).
fn segs_cross(a0: [f64; 2], a1: [f64; 2], b0: [f64; 2], b1: [f64; 2]) -> bool {
    let r = sub2(a1, a0);
    let s = sub2(b1, b0);
    let denom = cross2(r, s);
    if denom.abs() < 1e-12 {
        return false;
    }
    let qp = sub2(b0, a0);
    let t = cross2(qp, s) / denom;
    let u = cross2(qp, r) / denom;
    t > 1e-5 && t < 1.0 - 1e-5 && u > 1e-5 && u < 1.0 - 1e-5
}

fn loop_has_self_intersection(pts: &[[f64; 2]]) -> bool {
    let n = pts.len();
    if n < 4 {
        return false;
    }
    for i in 0..n {
        for j in (i + 2)..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            if segs_cross(pts[i], pts[(i + 1) % n], pts[j], pts[(j + 1) % n]) {
                return true;
            }
        }
    }
    false
}

/// Simulate collapsing offset of `raw` to `d` and verify the resulting loop stays non-empty,
/// properly wound, and non-self-intersecting.
fn dry_run_loop_offset(raw: &[[f64; 2]], d: f64, want_ccw: bool) -> Option<Vec<[f64; 2]>> {
    let orig_area = signed_area2(raw).abs();
    if orig_area < 1e-6 {
        return None;
    }
    let mut pts = raw.to_vec();
    let mut rem = d;
    let max_iters = (pts.len() * 2).max(512);
    for _iter in 0..max_iters {
        if rem <= 1e-7 {
            break;
        }
        if pts.len() < 3 {
            return None;
        }
        let (_, vels, _) = loop_normals_and_vels(&pts)?;
        let n = pts.len();
        let mut t_min = rem;
        for i in 0..n {
            let j = (i + 1) % n;
            let ex = pts[j][0] - pts[i][0];
            let ey = pts[j][1] - pts[i][1];
            let el = ex.hypot(ey);
            if el <= 1e-9 {
                continue;
            }
            let shrink = (vels[i][0] - vels[j][0]) * (ex / el) + (vels[i][1] - vels[j][1]) * (ey / el);
            if shrink > 1e-9 {
                let t = el / shrink;
                if t > 1e-7 && t < t_min {
                    t_min = t;
                }
            }
        }
        let step = t_min.min(rem);
        let next_pts: Vec<[f64; 2]> = pts
            .iter()
            .zip(&vels)
            .map(|(p, v)| [p[0] + v[0] * step, p[1] + v[1] * step])
            .collect();
        let (snapped, _) = snap_collapsed_chains(&next_pts, COLLAPSE_EPS);
        pts = snapped;
        prune_collapsed(&mut pts, COLLAPSE_EPS * 0.5);
        rem -= step;
    }
    if pts.len() < 3 || rem > 1e-5 {
        return None;
    }
    let area = signed_area2(&pts);
    if (want_ccw && area <= orig_area * 0.02) || (!want_ccw && area >= -orig_area * 0.02) {
        return None;
    }
    if loop_has_self_intersection(&pts) {
        return None;
    }
    Some(pts)
}

/// Find the largest safe bevel distance `<= asked` for a single glyph region.
fn safe_region_bevel(outer: &[[f64; 2]], holes: &[Vec<[f64; 2]>], asked: f64, span_cap: f64) -> f64 {
    if asked <= 1e-4 {
        return 0.0;
    }
    let mut hi = asked.min(span_cap);
    if !holes.is_empty() {
        let mut all = Vec::with_capacity(1 + holes.len());
        all.push(outer.to_vec());
        all.extend(holes.iter().cloned());
        let gap = min_loop_gap(&all);
        if gap.is_finite() {
            hi = hi.min((gap * 0.42).max(0.0));
        }
    }
    if hi <= 1e-4 {
        return 0.0;
    }
    let valid = |d: f64| -> bool {
        if dry_run_loop_offset(outer, d, true).is_none() {
            return false;
        }
        for h in holes {
            if dry_run_loop_offset(h, d, false).is_none() {
                return false;
            }
        }
        true
    };
    if valid(hi) {
        return hi;
    }
    let mut lo = 0.0;
    for _ in 0..8 {
        let mid = 0.5 * (lo + hi);
        if valid(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

fn poly_valid_3d(pts: &[[f64; 3]]) -> bool {
    if pts.len() < 3 {
        return false;
    }
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        let d = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt();
        if d <= POINT_EPS * 0.25 {
            return false;
        }
    }
    // Reject degenerate zero-area faces.
    let p0 = pts[0];
    let mut area2 = 0.0;
    for i in 1..(pts.len() - 1) {
        let u = [pts[i][0] - p0[0], pts[i][1] - p0[1], pts[i][2] - p0[2]];
        let v = [pts[i + 1][0] - p0[0], pts[i + 1][1] - p0[1], pts[i + 1][2] - p0[2]];
        let cx = u[1] * v[2] - u[2] * v[1];
        let cy = u[2] * v[0] - u[0] * v[2];
        let cz = u[0] * v[1] - u[1] * v[0];
        area2 += (cx * cx + cy * cy + cz * cz).sqrt();
    }
    area2 > 1e-6
}

/// Build a flat cap face (triangulated into planar triangles) for a glyph region at `z`.
fn emit_cap_tris(
    outer: &[[f64; 2]],
    holes: &[Vec<[f64; 2]>],
    z: f64,
    up: bool,
    frame: &Frame,
    dir: [f64; 3],
    faces: &mut Vec<FacePoly>,
) {
    let reg = Region { outer: outer.to_vec(), holes: holes.to_vec() };
    let (pts, tris) = reg.triangulate();
    for [a, b, c] in tris {
        let tri = if up { [a, b, c] } else { [a, c, b] };
        let poly = vec![
            to_world(frame, dir, pts[tri[0] as usize], z),
            to_world(frame, dir, pts[tri[1] as usize], z),
            to_world(frame, dir, pts[tri[2] as usize], z),
        ];
        if poly_valid_3d(&poly) {
            faces.push(poly);
        }
    }
}

/// Build a closed, manifold B-rep solid for beveled/chamfered extruded text.
/// Remove consecutive duplicate 3D vertices from a polygon face.
fn dedup_poly_3d(pts: &[[f64; 3]]) -> Vec<[f64; 3]> {
    let mut out: Vec<[f64; 3]> = Vec::with_capacity(pts.len());
    for &p in pts {
        let same = out.last().is_some_and(|prev| {
            ((p[0] - prev[0]).powi(2) + (p[1] - prev[1]).powi(2) + (p[2] - prev[2]).powi(2)).sqrt() <= POINT_EPS * 0.25
        });
        if !same {
            out.push(p);
        }
    }
    while out.len() > 2 {
        let a = out[0];
        let b = out[out.len() - 1];
        let d = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt();
        if d <= POINT_EPS * 0.25 {
            out.pop();
        } else {
            break;
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
pub fn beveled_text(
    k: &mut Kernel,
    text: &str,
    size: f64,
    depth: f64,
    spacing: f64,
    line_height: f64,
    align: makepad_csg_graph::Align,
    valign: Option<f64>,
    font: &makepad_csg_graph::Font,
    kerning: bool,
    uppercase: bool,
    frame: &Frame,
    dir: [f64; 3],
    top: f64,
    top_chamfer: bool,
    bottom: f64,
    bottom_chamfer: bool,
) -> Result<Body, BrepError> {
    crate::guard::check_entry(k, "beveled_text")?;
    if depth <= 0.0 {
        return Err(BrepError::Input("an extrude needs a positive height".into()));
    }
    let tol = Tolerance { chord: (size * 0.0025).clamp(0.025, 0.08), min_segments: 12, max_segments: 72 };
    let regions = crate::profile::text_regions_for(
        text, size, spacing, line_height, align, valign, font, kerning, uppercase, &tol,
    )?;

    let (mut r_top, mut r_bot) = (top.max(0.0), bottom.max(0.0));
    let sum = r_top + r_bot;
    if sum > depth * 0.96 && sum > 1e-9 {
        let s = depth * 0.96 / sum;
        r_top *= s;
        r_bot *= s;
    }

    let half_pi = std::f64::consts::FRAC_PI_2;
    let mut faces: Vec<FacePoly> = Vec::new();
    let mut caps: Vec<(Vec<[f64; 2]>, Vec<Vec<[f64; 2]>>, f64, bool)> = Vec::new();
    let mut any_glyph = false;

    for r in &regions {
        let outer = clean_loop(&r.outer, true);
        if outer.len() < 3 {
            continue;
        }
        let holes: Vec<Vec<[f64; 2]>> = r
            .holes
            .iter()
            .filter_map(|h| {
                let c = clean_loop(h, false);
                (c.len() >= 3).then_some(c)
            })
            .collect();
        let (lo, hi) = r.bounds();
        let span_cap = ((hi[0] - lo[0]).min(hi[1] - lo[1]) * 0.44).max(0.0);
        let d_bot = safe_region_bevel(&outer, &holes, r_bot, span_cap).min(depth * 0.48);
        let d_top = safe_region_bevel(&outer, &holes, r_top, span_cap).min(depth * 0.48);
        let z_wall_lo = d_bot;
        let z_wall_hi = (depth - d_top).max(z_wall_lo);

        let mut bot_outer = outer.clone();
        let mut bot_holes = holes.clone();
        let mut top_outer = outer.clone();
        let mut top_holes = holes.clone();
        let mut ok_glyph = true;

        let sweep_one = |base: &[[f64; 2]], _want_ccw: bool, faces: &mut Vec<FacePoly>| -> Option<(Vec<[f64; 2]>, Vec<[f64; 2]>)> {
            let mut bot_loop = base.to_vec();
            let mut cur = base.to_vec();
            if d_bot > 1e-4 {
                let mut down = base.to_vec();
                let mut d_prev = 0.0;
                let mut z_prev = z_wall_lo;
                if bottom_chamfer {
                    if !sweep_loop_step(&mut down, 0.0, z_wall_lo, d_bot, 0.0, frame, dir, faces) {
                        return None;
                    }
                    bot_loop = down;
                } else {
                    for s in 1..=ROUND_ARC_SEGS {
                        let psi = half_pi * (1.0 - s as f64 / ROUND_ARC_SEGS as f64);
                        let d_next = d_bot * (1.0 - psi.sin());
                        let z_next = d_bot * (1.0 - psi.cos());
                        if !sweep_loop_step(&mut down, d_prev, z_prev, d_next, z_next, frame, dir, faces) {
                            return None;
                        }
                        d_prev = d_next;
                        z_prev = z_next;
                    }
                    bot_loop = down;
                }
            }
            if z_wall_hi - z_wall_lo > 1e-5 {
                sweep_loop_step(&mut cur, 0.0, z_wall_lo, 0.0, z_wall_hi, frame, dir, faces);
            }
            let mut top_loop = cur.clone();
            if d_top > 1e-4 {
                let mut up = cur;
                if top_chamfer {
                    if !sweep_loop_step(&mut up, 0.0, z_wall_hi, d_top, depth, frame, dir, faces) {
                        return None;
                    }
                } else {
                    let mut d_prev = 0.0;
                    let mut z_prev = z_wall_hi;
                    for s in 1..=ROUND_ARC_SEGS {
                        let psi = half_pi * (1.0 - s as f64 / ROUND_ARC_SEGS as f64);
                        let d_next = d_top * (1.0 - psi.sin());
                        let z_next = depth - d_top * (1.0 - psi.cos());
                        if !sweep_loop_step(&mut up, d_prev, z_prev, d_next, z_next, frame, dir, faces) {
                            return None;
                        }
                        d_prev = d_next;
                        z_prev = z_next;
                    }
                }
                top_loop = up;
            }
            Some((bot_loop, top_loop))
        };

        let saved_len = faces.len();
        if let Some((bo, to)) = sweep_one(&outer, true, &mut faces) {
            bot_outer = bo;
            top_outer = to;
            bot_holes.clear();
            top_holes.clear();
            for h in &holes {
                if let Some((bh, th)) = sweep_one(h, false, &mut faces) {
                    bot_holes.push(bh);
                    top_holes.push(th);
                } else {
                    ok_glyph = false;
                    break;
                }
            }
        } else {
            ok_glyph = false;
        }
        if !ok_glyph {
            faces.truncate(saved_len);
            sweep_loop_step(&mut bot_outer, 0.0, 0.0, 0.0, depth, frame, dir, &mut faces);
            for h in &holes {
                let mut hc = h.clone();
                sweep_loop_step(&mut hc, 0.0, 0.0, 0.0, depth, frame, dir, &mut faces);
            }
            bot_outer = outer.clone();
            top_outer = outer.clone();
            bot_holes = holes.clone();
            top_holes = holes.clone();
        }
        // Emit one single planar cap face (with holes) per cap for clean Top/Bottom selection
        // and fast stitching; fall back to triangulated cap if the loop fails planarity/winding.
        caps.push((bot_outer, bot_holes, 0.0, false));
        caps.push((top_outer, top_holes, depth, true));
        any_glyph = true;
    }

    if !any_glyph || faces.is_empty() {
        return Err(BrepError::Kernel("beveled text produced no faces".into()));
    }

    let mut brep = p3::new_brep(k, USE_DEFAULT, USE_DEFAULT)?;
    brep.set_editing_enabled(true);
    let region = brep.infinite_region();
    let tol_3d = brep.tolerance();

    let mut build_res = Ok(());
    {
        let mut state = p2::ArenaNotifyState::new(&Brep::new());
        let mut env = state.env(None);
        let mut marks = makepad_csg_brep::topology::topology_traverser::Marks::default();
        let this_face = |f: makepad_csg_brep::topology::FaceId| {
            makepad_csg_brep::topology::loopuse::notify_ref(makepad_csg_brep::EntityRef::Face(f))
        };
        let mut fenv = p8::FaceBuildEnv { env: &mut env, marks: &mut marks, this_face: &this_face };
        for poly in &faces {
            let poly = dedup_poly_3d(poly);
            if !poly_valid_3d(&poly) {
                continue;
            }
            let mut curves = Vec::with_capacity(poly.len());
            let mut ok = true;
            for i in 0..poly.len() {
                let a = p3d(poly[i]);
                let b = p3d(poly[(i + 1) % poly.len()]);
                match api_curves::create_line_segment(a, b) {
                    Ok(line) => curves.push(Curve::from(line)),
                    Err(_) => {
                        ok = false;
                        break;
                    }
                }
            }
            if !ok {
                continue;
            }
            if let Err(e) = p8::create_planar_face_with_3d_curves(k, &mut brep, region, &curves, tol_3d, &mut fenv) {
                if e.root_cause().is_cancelled() {
                    build_res = Err(e);
                    break;
                }
                // If a nearly-skew quad fails planarity check, split it into two triangles.
                if poly.len() == 4 {
                    for tri in [[poly[0], poly[1], poly[2]], [poly[0], poly[2], poly[3]]] {
                        if !poly_valid_3d(&tri) {
                            continue;
                        }
                        let mut tc = Vec::with_capacity(3);
                        let mut tok = true;
                        for i in 0..3 {
                            match api_curves::create_line_segment(p3d(tri[i]), p3d(tri[(i + 1) % 3])) {
                                Ok(line) => tc.push(Curve::from(line)),
                                Err(_) => {
                                    tok = false;
                                    break;
                                }
                            }
                        }
                        if tok {
                            let _ = p8::create_planar_face_with_3d_curves(k, &mut brep, region, &tc, tol_3d, &mut fenv);
                        }
                    }
                }
            }
        }
        if build_res.is_ok() {
            for (outer, holes, z, up) in &caps {
                let mut cap_curves = Vec::new();
                let mut push_loop = |pts: &[[f64; 2]]| {
                    let n = pts.len();
                    for i in 0..n {
                        let a = to_world(frame, dir, pts[i], *z);
                        let b = to_world(frame, dir, pts[(i + 1) % n], *z);
                        if ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt() > POINT_EPS * 0.25 {
                            if let Ok(line) = api_curves::create_line_segment(p3d(a), p3d(b)) {
                                cap_curves.push(Curve::from(line));
                            }
                        }
                    }
                };
                push_loop(outer);
                for h in holes {
                    push_loop(h);
                }
                let ok_single = !cap_curves.is_empty()
                    && p8::create_planar_faces_with_3d_curves(k, &mut brep, region, &cap_curves, tol_3d, &mut fenv)
                        .is_ok_and(|made| !made.is_empty());
                if !ok_single {
                    let mut tri_faces = Vec::new();
                    emit_cap_tris(outer, holes, *z, *up, frame, dir, &mut tri_faces);
                    for poly in &tri_faces {
                        let poly = dedup_poly_3d(poly);
                        if !poly_valid_3d(&poly) {
                            continue;
                        }
                        let mut tc = Vec::with_capacity(poly.len());
                        let mut tok = true;
                        for i in 0..poly.len() {
                            match api_curves::create_line_segment(p3d(poly[i]), p3d(poly[(i + 1) % poly.len()])) {
                                Ok(line) => tc.push(Curve::from(line)),
                                Err(_) => {
                                    tok = false;
                                    break;
                                }
                            }
                        }
                        if tok {
                            let _ = p8::create_planar_face_with_3d_curves(k, &mut brep, region, &tc, tol_3d, &mut fenv);
                        }
                    }
                }
            }
        }
    }
    brep.set_editing_enabled(false);
    build_res?;

    p5::stitch_and_orient(k, &mut brep, &p5::StitchAndOrientOptions::default())?;
    brep.refresh_cached_topology();
    crate::ops::check_solid(&brep, "beveled text")?;
    Ok(brep)
}
