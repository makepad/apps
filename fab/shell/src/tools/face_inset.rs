//! Interactive **Face Inset** (`I` with selected face(s)): extracts each selected face's
//! boundary loop(s) in its own 3D surface workplane, previews an inward-offset curve directly
//! on the surface as the user moves the pointer (or types an exact mm value), and commits the
//! resulting native editable `SketchSection` curve(s) onto the surface.

use crate::api::{AppState, PaneId, ShapeKind, SketchPlane, SketchSection, SketchShape};
use crate::tools::picks::on_plate_for;
use makepad_widgets_core::{DVec2, Rect};

/// One stitched closed boundary loop of a picked face, in the face's 2D workplane `(plane, z)`.
#[derive(Clone, Debug, PartialEq)]
pub struct FaceLoop {
    /// Closed 2D polygon oriented CCW (`signed_area > 0`) in workplane coordinates (mm).
    pub points: Vec<[f64; 2]>,
    /// When the loop is circular, its exact `(center, radius)` in 2D workplane coordinates (mm).
    pub circle: Option<([f64; 2], f64)>,
    /// True for inner hole loops (offset outward into the face interior instead of inward).
    pub is_hole: bool,
}

/// One picked face prepared for interactive inset.
#[derive(Clone, Debug, PartialEq)]
pub struct InsetFace {
    /// Host plate object (`instance/solid`) for `surface_hosts` registration and curved projection.
    pub object: String,
    /// Workplane of the face (`None` for horizontal +Z faces at height `z`; `Some(pl)` with `z = 0` otherwise).
    pub plane: Option<SketchPlane>,
    pub z: f64,
    /// True when all boundary points lie within `0.25 mm` of the face plane.
    pub planar: bool,
    /// Outward unit normal in plate coordinates (mm frame).
    pub normal_plate: [f64; 3],
    /// Stitched closed loops (`loops[0]` is the largest outer boundary).
    pub loops: Vec<FaceLoop>,
    /// 2D centroid of the outer boundary (mm, in workplane coordinates).
    pub center_2d: [f64; 2],
    /// Reference point on the outer boundary and its inward unit normal (mm, workplane coordinates).
    pub anchor_2d: [f64; 2],
    pub inward_2d: [f64; 2],
    /// Largest non-collapsing inset distance (mm) for this face.
    pub max_inset: f64,
}

impl InsetFace {
    pub fn point_3d(&self, p: [f64; 2]) -> [f64; 3] {
        match self.plane {
            Some(pl) => pl.to_plate(p, self.z),
            None => [p[0], p[1], self.z],
        }
    }
}

/// Pointer gesture anchor captured on the first `PointerMove` after pressing `I`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InsetDragAnchor {
    pub start_pos: DVec2,
    pub start_inset: f64,
    /// Screen-space distance (pt) from `start_pos` to projected face center when gesture began.
    pub start_radius_px: f64,
    /// Projected face center in screen coordinates.
    pub center_sc: DVec2,
    /// Screen points per millimetre at the face center.
    pub px_per_mm: f64,
}

/// Interactive Face Inset mode state (`I` with face(s) selected), stored on `SketchDraft`.
#[derive(Clone, Debug, PartialEq)]
pub struct FaceInsetOp {
    pub faces: Vec<InsetFace>,
    /// Current inset distance in mm (`> 0` inward into the face).
    pub inset: f64,
    /// Maximum inset distance across the active faces.
    pub max_inset: f64,
    /// Pointer anchor captured on first pointer move after entering Inset mode.
    pub drag_anchor: Option<InsetDragAnchor>,
    /// Optional direct numeric typing buffer (e.g. `"2.5"`).
    pub typed: String,
    /// Active plate pane where the inset was started.
    pub pane: PaneId,
}

#[inline]
fn dist2(a: [f64; 2], b: [f64; 2]) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

#[inline]
fn norm2(v: [f64; 2]) -> Option<[f64; 2]> {
    let l = v[0].hypot(v[1]);
    (l > 1e-9).then_some([v[0] / l, v[1] / l])
}

#[inline]
fn norm3(v: [f64; 3]) -> Option<[f64; 3]> {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (l > 1e-9).then_some([v[0] / l, v[1] / l, v[2] / l])
}

#[inline]
fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn signed_area(pts: &[[f64; 2]]) -> f64 {
    let n = pts.len();
    if n < 3 {
        return 0.0;
    }
    let mut a = 0.0;
    for i in 0..n {
        let p = pts[i];
        let q = pts[(i + 1) % n];
        a += p[0] * q[1] - q[0] * p[1];
    }
    a * 0.5
}

fn polygon_centroid(pts: &[[f64; 2]]) -> [f64; 2] {
    if pts.is_empty() {
        return [0.0, 0.0];
    }
    let area2 = signed_area(pts) * 2.0;
    if area2.abs() > 1e-6 && pts.len() >= 3 {
        let (mut cx, mut cy) = (0.0, 0.0);
        for i in 0..pts.len() {
            let p = pts[i];
            let q = pts[(i + 1) % pts.len()];
            let cr = p[0] * q[1] - q[0] * p[1];
            cx += (p[0] + q[0]) * cr;
            cy += (p[1] + q[1]) * cr;
        }
        return [cx / (3.0 * area2), cy / (3.0 * area2)];
    }
    let (mut sx, mut sy) = (0.0, 0.0);
    for p in pts {
        sx += p[0];
        sy += p[1];
    }
    let n = pts.len() as f64;
    [sx / n, sy / n]
}

fn point_in_or_on_polygon(pt: [f64; 2], poly: &[[f64; 2]], tol: f64) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    // Near-boundary tolerance check first.
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let l2 = dx * dx + dy * dy;
        let t = if l2 > 1e-12 {
            (((pt[0] - a[0]) * dx + (pt[1] - a[1]) * dy) / l2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let proj = [a[0] + dx * t, a[1] + dy * t];
        if dist2(pt, proj) <= tol {
            return true;
        }
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let pi = poly[i];
        let pj = poly[j];
        if (pi[1] > pt[1]) != (pj[1] > pt[1]) {
            let x_int = pj[0] + (pt[1] - pj[1]) * (pi[0] - pj[0]) / (pi[1] - pj[1]);
            if pt[0] < x_int {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

/// Newell plane normal for a 3D closed loop.
fn newell_normal(pts: &[[f64; 3]]) -> Option<[f64; 3]> {
    let n = pts.len();
    if n < 3 {
        return None;
    }
    let mut normal = [0.0; 3];
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        normal[0] += (a[1] - b[1]) * (a[2] + b[2]);
        normal[1] += (a[2] - b[2]) * (a[0] + b[0]);
        normal[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    norm3(normal)
}

/// Stitch a set of 3D edge polylines into closed 3D loops (used for exact Newell normal refinement).
fn stitch_loops_3d(edges: &[Vec<[f64; 3]>], tol: f64) -> Vec<Vec<[f64; 3]>> {
    let d3 = |a: [f64; 3], b: [f64; 3]| {
        ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
    };
    let mut loops = Vec::new();
    let mut open: Vec<Vec<[f64; 3]>> = Vec::new();
    for e in edges {
        if e.len() < 2 {
            continue;
        }
        if e.len() >= 3 && d3(e[0], *e.last().unwrap()) <= tol {
            let mut lp = e.clone();
            if d3(lp[0], *lp.last().unwrap()) <= 1e-3 {
                lp.pop();
            }
            if lp.len() >= 3 {
                loops.push(lp);
            }
        } else {
            open.push(e.clone());
        }
    }
    while let Some(mut chain) = open.pop() {
        loop {
            let tail = *chain.last().unwrap();
            if chain.len() >= 3 && d3(chain[0], tail) <= tol {
                break;
            }
            let mut best: Option<(usize, bool, f64)> = None;
            for (i, seg) in open.iter().enumerate() {
                let df = d3(tail, seg[0]);
                let dr = d3(tail, *seg.last().unwrap());
                let (rev, dist) = if df <= dr { (false, df) } else { (true, dr) };
                if dist <= tol && best.is_none_or(|(_, _, bd)| dist < bd) {
                    best = Some((i, rev, dist));
                }
            }
            let Some((idx, rev, _)) = best else { break };
            let mut seg = open.swap_remove(idx);
            if rev {
                seg.reverse();
            }
            chain.extend_from_slice(&seg[1..]);
        }
        if chain.len() >= 3 && d3(chain[0], *chain.last().unwrap()) <= tol {
            if d3(chain[0], *chain.last().unwrap()) <= 1e-3 {
                chain.pop();
            }
            if chain.len() >= 3 {
                loops.push(chain);
            }
        }
    }
    loops
}

/// Stitch a set of 2D edge polylines into closed CCW 2D loops.
pub fn stitch_loops_2d(edges: &[Vec<[f64; 2]>], tol: f64) -> Vec<Vec<[f64; 2]>> {
    let mut loops = Vec::new();
    let mut open: Vec<Vec<[f64; 2]>> = Vec::new();
    for e in edges {
        if e.len() < 2 {
            continue;
        }
        if e.len() >= 3 && dist2(e[0], *e.last().unwrap()) <= tol {
            let mut lp = e.clone();
            if dist2(lp[0], *lp.last().unwrap()) <= 1e-3 {
                lp.pop();
            }
            if lp.len() >= 3 {
                loops.push(lp);
            }
        } else {
            open.push(e.clone());
        }
    }
    while let Some(mut chain) = open.pop() {
        loop {
            let tail = *chain.last().unwrap();
            if chain.len() >= 3 && dist2(chain[0], tail) <= tol {
                break;
            }
            let mut best: Option<(usize, bool, f64)> = None;
            for (i, seg) in open.iter().enumerate() {
                let df = dist2(tail, seg[0]);
                let dr = dist2(tail, *seg.last().unwrap());
                let (rev, dist) = if df <= dr { (false, df) } else { (true, dr) };
                if dist <= tol && best.is_none_or(|(_, _, bd)| dist < bd) {
                    best = Some((i, rev, dist));
                }
            }
            let Some((idx, rev, _)) = best else { break };
            let mut seg = open.swap_remove(idx);
            if rev {
                seg.reverse();
            }
            chain.extend_from_slice(&seg[1..]);
        }
        if chain.len() >= 3 && dist2(chain[0], *chain.last().unwrap()) <= tol {
            if dist2(chain[0], *chain.last().unwrap()) <= 1e-3 {
                chain.pop();
            }
            if chain.len() >= 3 {
                loops.push(chain);
            }
        }
    }
    let mut out = Vec::new();
    for lp in loops {
        let mut dedup: Vec<[f64; 2]> = Vec::with_capacity(lp.len());
        for p in lp {
            if dedup.last().is_none_or(|&q| dist2(p, q) > 1e-3) {
                dedup.push(p);
            }
        }
        if dedup.len() > 2 && dist2(dedup[0], *dedup.last().unwrap()) <= 1e-3 {
            dedup.pop();
        }
        if dedup.len() < 3 {
            continue;
        }
        let area = signed_area(&dedup);
        if area.abs() < 1e-3 {
            continue;
        }
        if area < 0.0 {
            dedup.reverse();
        }
        out.push(dedup);
    }
    out.sort_by(|a, b| signed_area(b).total_cmp(&signed_area(a)));
    out
}

/// Remove strictly collinear interior vertices along straight runs while preserving sharp corners
/// and dense curved arcs.
fn simplify_collinear(pts: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let n = pts.len();
    if n <= 3 {
        return pts.to_vec();
    }
    let mut cur = pts.to_vec();
    for _ in 0..4 {
        let m = cur.len();
        if m <= 3 {
            break;
        }
        let mut next = Vec::with_capacity(m);
        for i in 0..m {
            let prev = cur[(i + m - 1) % m];
            let here = cur[i];
            let after = cur[(i + 1) % m];
            let d1 = [here[0] - prev[0], here[1] - prev[1]];
            let d2 = [after[0] - here[0], after[1] - here[1]];
            let l1 = d1[0].hypot(d1[1]);
            let l2 = d2[0].hypot(d2[1]);
            if l1 > 1e-6 && l2 > 1e-6 {
                let cos = (d1[0] * d2[0] + d1[1] * d2[1]) / (l1 * l2);
                let span = dist2(prev, after).max(1e-6);
                let perp = ((here[0] - prev[0]) * (after[1] - prev[1])
                    - (here[1] - prev[1]) * (after[0] - prev[0]))
                    .abs()
                    / span;
                if cos > 0.9999 && perp < 1e-3 {
                    continue;
                }
            }
            next.push(here);
        }
        if next.len() == m || next.len() < 3 {
            break;
        }
        cur = next;
    }
    cur
}

/// Detect whether a closed CCW polyline represents an exact circle `(center, radius)`.
fn detect_circle(pts: &[[f64; 2]]) -> Option<([f64; 2], f64)> {
    if pts.len() < 12 {
        return None;
    }
    let (mut min_x, mut max_x, mut min_y, mut max_y) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for p in pts {
        min_x = min_x.min(p[0]);
        max_x = max_x.max(p[0]);
        min_y = min_y.min(p[1]);
        max_y = max_y.max(p[1]);
    }
    let c = [(min_x + max_x) * 0.5, (min_y + max_y) * 0.5];
    let rx = (max_x - min_x) * 0.5;
    let ry = (max_y - min_y) * 0.5;
    let r_est = (rx + ry) * 0.5;
    if r_est < 0.5 || (rx - ry).abs() > (0.02 * r_est).max(0.08) {
        return None;
    }
    let mut r_sum = 0.0;
    for p in pts {
        r_sum += dist2(*p, c);
    }
    let r = r_sum / pts.len() as f64;
    let max_err = (0.015 * r).max(0.08);
    let mut angles: Vec<f64> = Vec::with_capacity(pts.len());
    for p in pts {
        if (dist2(*p, c) - r).abs() > max_err {
            return None;
        }
        angles.push((p[1] - c[1]).atan2(p[0] - c[0]));
    }
    angles.sort_by(|a, b| a.total_cmp(b));
    let mut max_gap = 0.0_f64;
    for i in 0..angles.len() {
        let next = if i + 1 < angles.len() {
            angles[i + 1]
        } else {
            angles[0] + std::f64::consts::TAU
        };
        max_gap = max_gap.max(next - angles[i]);
    }
    if max_gap > std::f64::consts::FRAC_PI_4 + 0.08 {
        return None;
    }
    Some((c, r))
}

/// Remove degenerate tiny steps and local self-crossing bowties created by inward offsets.
fn clean_closed_offset(mut pts: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    let mut dedup: Vec<[f64; 2]> = Vec::with_capacity(pts.len());
    for p in pts.drain(..) {
        if dedup.last().is_none_or(|&q| dist2(p, q) > 1e-3) {
            dedup.push(p);
        }
    }
    if dedup.len() > 2 && dist2(dedup[0], *dedup.last().unwrap()) <= 1e-3 {
        dedup.pop();
    }
    if dedup.len() < 4 {
        return dedup;
    }
    let seg_intersect = |a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]| -> Option<[f64; 2]> {
        let r = [b[0] - a[0], b[1] - a[1]];
        let s = [d[0] - c[0], d[1] - c[1]];
        let denom = r[0] * s[1] - r[1] * s[0];
        if denom.abs() < 1e-10 {
            return None;
        }
        let qp = [c[0] - a[0], c[1] - a[1]];
        let t = (qp[0] * s[1] - qp[1] * s[0]) / denom;
        let u = (qp[0] * r[1] - qp[1] * r[0]) / denom;
        if t > 1e-4 && t < 1.0 - 1e-4 && u > 1e-4 && u < 1.0 - 1e-4 {
            Some([a[0] + r[0] * t, a[1] + r[1] * t])
        } else {
            None
        }
    };
    let mut cur = dedup;
    for _pass in 0..12 {
        let n = cur.len();
        if n < 4 {
            break;
        }
        let mut trimmed = false;
        'outer: for i in 0..n {
            let a = cur[i];
            let b = cur[(i + 1) % n];
            let max_span = (n / 2).max(4);
            for span in 2..=max_span {
                let j0 = (i + span) % n;
                let j1 = (j0 + 1) % n;
                if j0 == i || j1 == i || j0 == (i + 1) % n {
                    continue;
                }
                if let Some(hit) = seg_intersect(a, b, cur[j0], cur[j1]) {
                    // Build both candidate sub-loops around the intersection and keep the larger
                    // positive-area CCW loop (trims the inverted corner bowtie cleanly).
                    let mut cand_a = Vec::with_capacity(n);
                    let mut cand_b = Vec::with_capacity(n);
                    // cand_a: hit -> j1 .. i
                    cand_a.push(hit);
                    let mut k = j1;
                    while k != (i + 1) % n {
                        cand_a.push(cur[k]);
                        k = (k + 1) % n;
                    }
                    // cand_b: hit -> (i+1) .. j0
                    cand_b.push(hit);
                    let mut k = (i + 1) % n;
                    while k != j1 {
                        cand_b.push(cur[k]);
                        k = (k + 1) % n;
                    }
                    let aa = signed_area(&cand_a);
                    let ab = signed_area(&cand_b);
                    cur = if aa >= ab { cand_a } else { cand_b };
                    trimmed = true;
                    break 'outer;
                }
            }
        }
        if !trimmed {
            break;
        }
    }
    cur
}

/// Offset a CCW closed polygon by `signed_dist` (`< 0` inward, `> 0` outward).
fn offset_ccw_polygon(pts: &[[f64; 2]], signed_dist: f64) -> Option<Vec<[f64; 2]>> {
    let n = pts.len();
    if n < 3 || signed_dist.abs() < 1e-4 {
        return None;
    }
    let outward_normal = |a: [f64; 2], b: [f64; 2]| -> [f64; 2] {
        let Some(t) = norm2([b[0] - a[0], b[1] - a[1]]) else {
            return [0.0, 0.0];
        };
        // For CCW polygon, right-hand normal [t.y, -t.x] points outward.
        [t[1], -t[0]]
    };
    let mut moved = Vec::with_capacity(n);
    for i in 0..n {
        let prev = pts[(i + n - 1) % n];
        let here = pts[i];
        let next = pts[(i + 1) % n];
        let n0 = outward_normal(prev, here);
        let n1 = outward_normal(here, next);
        let bis = norm2([n0[0] + n1[0], n0[1] + n1[1]]).unwrap_or(n0);
        let denom = (bis[0] * n0[0] + bis[1] * n0[1]).max(0.28);
        let k = (signed_dist / denom).clamp(-3.5 * signed_dist.abs(), 3.5 * signed_dist.abs());
        moved.push([here[0] + bis[0] * k, here[1] + bis[1] * k]);
    }
    let cleaned = clean_closed_offset(moved);
    if cleaned.len() < 3 {
        return None;
    }
    let orig_area = signed_area(pts);
    let new_area = signed_area(&cleaned);
    if new_area <= 0.25 {
        return None;
    }
    if signed_dist < 0.0 {
        if new_area >= orig_area {
            return None;
        }
        // Every inset vertex must remain inside the original outer polygon.
        if !cleaned.iter().all(|&p| point_in_or_on_polygon(p, pts, 0.05)) {
            return None;
        }
    }
    Some(cleaned)
}

/// Evaluate inset `SketchSection`(s) for `face` at inward distance `inset` (mm, `> 0`).
pub fn face_inset_sections(face: &InsetFace, inset: f64) -> Vec<SketchSection> {
    if inset < 0.05 || face.loops.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut outer_poly: Option<Vec<[f64; 2]>> = None;
    let mut outer_circle: Option<([f64; 2], f64)> = None;
    for lp in &face.loops {
        if let Some((center, radius)) = lp.circle {
            let r = if lp.is_hole { radius + inset } else { radius - inset };
            if r < 0.25 {
                if !lp.is_hole {
                    return Vec::new();
                }
                continue;
            }
            if lp.is_hole {
                let inside = if let Some((oc, or)) = outer_circle {
                    dist2(center, oc) + r < or - 0.1
                } else if let Some(ref op) = outer_poly {
                    (0..12).all(|k| {
                        let a = std::f64::consts::TAU * k as f64 / 12.0;
                        point_in_or_on_polygon([center[0] + r * a.cos(), center[1] + r * a.sin()], op, 0.02)
                    })
                } else {
                    true
                };
                if !inside {
                    continue;
                }
            } else {
                outer_circle = Some((center, r));
            }
            let shape = SketchShape {
                kind: ShapeKind::Circle,
                center,
                size: [r, 0.0],
                turn: 0.0,
                sides: 0,
                corner: 0.0,
                height: 0.0,
            };
            let (points, smooth) = shape.outline();
            out.push(SketchSection {
                z: face.z,
                points,
                smooth,
                closed: true,
                handles: Vec::new(),
                shape: Some(shape),
                text: None,
                plane: face.plane,
            });
            continue;
        }
        let signed_dist = if lp.is_hole { inset } else { -inset };
        let Some(moved) = offset_ccw_polygon(&lp.points, signed_dist) else {
            if !lp.is_hole {
                return Vec::new();
            }
            continue;
        };
        if lp.is_hole {
            let inside = if let Some((oc, or)) = outer_circle {
                moved.iter().all(|&p| dist2(p, oc) < or - 0.1)
            } else if let Some(ref op) = outer_poly {
                moved.iter().all(|&p| point_in_or_on_polygon(p, op, 0.02))
            } else {
                true
            };
            if !inside {
                continue;
            }
        } else {
            outer_poly = Some(moved.clone());
        }
        out.push(SketchSection {
            z: face.z,
            points: moved,
            smooth: false,
            closed: true,
            handles: Vec::new(),
            shape: None,
            text: None,
            plane: face.plane,
        });
    }
    out
}

/// Build an [`InsetFace`] from plate-space 3D boundary edge polylines and an approximate outward
/// normal. Separated from `AppState` so pure geometry tests can exercise every face shape directly.
pub fn build_inset_face(
    object: String,
    edges_plate: &[Vec<[f64; 3]>],
    at_plate: Option<[f64; 3]>,
    hint_normal: [f64; 3],
) -> Option<InsetFace> {
    if edges_plate.is_empty() {
        return None;
    }
    let hint_n = norm3(hint_normal).unwrap_or([0.0, 0.0, 1.0]);
    let loops_3d = stitch_loops_3d(edges_plate, 0.25);
    let refined_n = loops_3d
        .iter()
        .filter_map(|lp| {
            let n = newell_normal(lp)?;
            let mut sum = 0.0;
            for i in 0..lp.len() {
                let a = lp[i];
                let b = lp[(i + 1) % lp.len()];
                sum += (a[0] - b[0]).hypot((a[1] - b[1]).hypot(a[2] - b[2]));
            }
            Some((sum, n))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, n)| if dot3(n, hint_n) < 0.0 { [-n[0], -n[1], -n[2]] } else { n })
        .unwrap_or(hint_n);

    // Compute boundary centroid as plane origin (or hit point when available for non-planar faces).
    let (mut sum, mut count) = ([0.0; 3], 0usize);
    for e in edges_plate {
        for p in e {
            sum[0] += p[0];
            sum[1] += p[1];
            sum[2] += p[2];
            count += 1;
        }
    }
    if count < 3 {
        return None;
    }
    let centroid_3d = [sum[0] / count as f64, sum[1] / count as f64, sum[2] / count as f64];
    let mut max_dev = 0.0_f64;
    for e in edges_plate {
        for p in e {
            let d = dot3([p[0] - centroid_3d[0], p[1] - centroid_3d[1], p[2] - centroid_3d[2]], refined_n).abs();
            max_dev = max_dev.max(d);
        }
    }
    let planar = max_dev <= 0.25;
    let origin_plate = if planar { centroid_3d } else { at_plate.unwrap_or(centroid_3d) };
    let raw_plane = SketchPlane::from_point_normal(origin_plate, refined_n);
    let (plane, z) = if raw_plane.is_horizontal_up() {
        (None, (origin_plate[2] * 1000.0).round() / 1000.0)
    } else {
        (Some(raw_plane), 0.0)
    };
    let to_2d = |p3: [f64; 3]| -> [f64; 2] {
        match plane {
            Some(pl) => pl.project_plate(p3).0,
            None => [p3[0], p3[1]],
        }
    };
    let edges_2d: Vec<Vec<[f64; 2]>> = edges_plate
        .iter()
        .map(|e| e.iter().map(|&p| to_2d(p)).collect())
        .collect();
    let stitched = stitch_loops_2d(&edges_2d, 0.25);
    if stitched.is_empty() {
        return None;
    }
    let outer_raw = &stitched[0];
    let mut loops = Vec::with_capacity(stitched.len());
    for (idx, lp) in stitched.iter().enumerate() {
        let is_hole = idx > 0 && point_in_or_on_polygon(polygon_centroid(lp), outer_raw, 0.05);
        let circle = detect_circle(lp);
        let points = if circle.is_some() {
            lp.clone()
        } else {
            simplify_collinear(lp)
        };
        if points.len() < 3 {
            continue;
        }
        loops.push(FaceLoop { points, circle, is_hole });
    }
    let outer = loops.first()?;
    let (center_2d, anchor_2d, inward_2d, upper_bound) = if let Some((c, r)) = outer.circle {
        (c, [c[0] + r, c[1]], [-1.0, 0.0], (r - 0.3).max(0.1))
    } else {
        let c = polygon_centroid(&outer.points);
        let (mut min_x, mut max_x, mut min_y, mut max_y) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
        for p in &outer.points {
            min_x = min_x.min(p[0]);
            max_x = max_x.max(p[0]);
            min_y = min_y.min(p[1]);
            max_y = max_y.max(p[1]);
        }
        // Pick the longest boundary segment's midpoint as the visual guide anchor.
        let n = outer.points.len();
        let (anchor, inward) = (0..n)
            .filter_map(|i| {
                let a = outer.points[i];
                let b = outer.points[(i + 1) % n];
                let l = dist2(a, b);
                let t = norm2([b[0] - a[0], b[1] - a[1]])?;
                // CCW polygon: inward normal is [-t.y, t.x].
                Some((l, [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5], [-t[1], t[0]]))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, m, n)| (m, n))
            .unwrap_or((outer.points[0], [-1.0, 0.0]));
        let half_min = 0.5 * (max_x - min_x).min(max_y - min_y);
        (c, anchor, inward, (half_min - 0.25).max(0.1))
    };

    let mut face = InsetFace {
        object,
        plane,
        z,
        planar,
        normal_plate: refined_n,
        loops,
        center_2d,
        anchor_2d,
        inward_2d,
        max_inset: upper_bound,
    };
    // Binary-search exact largest non-collapsing inset distance for this face.
    let (mut lo, mut hi) = (0.1_f64, upper_bound.max(0.1));
    if face_inset_sections(&face, lo).is_empty() {
        return None;
    }
    for _ in 0..16 {
        let mid = 0.5 * (lo + hi);
        if !face_inset_sections(&face, mid).is_empty() {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    face.max_inset = lo.max(0.1);
    Some(face)
}

/// Extract all selected `"face"` picks from `state.picks.list` as ready-to-inset faces.
pub fn extract_selected_faces(state: &AppState) -> Vec<InsetFace> {
    let mut out = Vec::new();
    for pick in state.picks.list.iter() {
        if pick.kind != "face" || pick.outline.is_empty() {
            continue;
        }
        let edges_plate: Vec<Vec<[f64; 3]>> = pick
            .outline
            .iter()
            .filter_map(|line| {
                let pts: Option<Vec<[f64; 3]>> = line
                    .iter()
                    .map(|&p| on_plate_for(state, &pick.object, Some(&pick.label), p))
                    .collect();
                pts.filter(|v| v.len() >= 2)
            })
            .collect();
        if edges_plate.is_empty() {
            continue;
        }
        let (at_plate, hint_normal) = if let Some((pt_m, n_m)) = pick.at {
            let p0 = on_plate_for(state, &pick.object, Some(&pick.label), pt_m);
            let p1 = on_plate_for(
                state,
                &pick.object,
                Some(&pick.label),
                [pt_m[0] + n_m[0], pt_m[1] + n_m[1], pt_m[2] + n_m[2]],
            );
            let n_plate = match (p0, p1) {
                (Some(a), Some(b)) => norm3([b[0] - a[0], b[1] - a[1], b[2] - a[2]]).unwrap_or([0.0, 0.0, 1.0]),
                _ => [0.0, 0.0, 1.0],
            };
            (p0, n_plate)
        } else {
            (None, [0.0, 0.0, 1.0])
        };
        if let Some(face) = build_inset_face(pick.object.clone(), &edges_plate, at_plate, hint_normal) {
            out.push(face);
        }
    }
    out
}

/// Pick a clean initial inset distance (mm) that is clearly visible and never collapses.
pub fn default_inset_for(max_inset: f64) -> f64 {
    let raw = (max_inset * 0.22).clamp(0.5_f64.min(max_inset * 0.5), (max_inset * 0.85).min(6.0));
    let rounded = if raw >= 1.0 {
        (raw * 2.0).round() * 0.5
    } else {
        (raw * 10.0).round() * 0.1
    };
    rounded.clamp(0.1, max_inset)
}

/// Update `op.inset` from a pointer move (zero-jump relative to the first pointer position after
/// entering Inset mode).
pub fn update_from_pointer(
    state: &AppState,
    rect: Rect,
    pane: PaneId,
    pos: DVec2,
    fine: bool,
    op: &mut FaceInsetOp,
) {
    let Some(first) = op.faces.first() else { return };
    if op.drag_anchor.is_none() {
        let c3 = first.point_3d(first.center_2d);
        let a3 = first.point_3d(first.anchor_2d);
        let Some(center_sc) = crate::tools::sketch::screen_3d(state, rect, pane, c3) else { return };
        let px_per_mm = crate::tools::sketch::screen_3d(state, rect, pane, a3)
            .and_then(|a_sc| {
                let d_mm = dist2(first.center_2d, first.anchor_2d);
                (d_mm > 1e-3).then_some((a_sc - center_sc).length() / d_mm)
            })
            .filter(|v| v.is_finite() && *v > 0.05)
            .unwrap_or_else(|| {
                let proj = crate::api::ViewProjector::new(*state.view.camera(pane), rect);
                let p_m = makepad_widgets_core::vec3(
                    c3[0] as f32 * 0.001,
                    c3[1] as f32 * 0.001,
                    c3[2] as f32 * 0.001,
                );
                (proj.points_per_meter_at(p_m) / 1000.0).max(0.5)
            });
        op.drag_anchor = Some(InsetDragAnchor {
            start_pos: pos,
            start_inset: op.inset,
            start_radius_px: (pos - center_sc).length(),
            center_sc,
            px_per_mm,
        });
        return;
    }
    let anchor = op.drag_anchor.unwrap();
    let delta_px = if anchor.start_radius_px >= 18.0 {
        anchor.start_radius_px - (pos - anchor.center_sc).length()
    } else {
        pos.x - anchor.start_pos.x
    };
    let raw = anchor.start_inset + delta_px / anchor.px_per_mm.max(0.05);
    let step = if fine {
        0.05
    } else if op.max_inset < 10.0 {
        0.1
    } else {
        0.25
    };
    let snapped = (raw / step).round() * step;
    op.inset = snapped.clamp(0.1, op.max_inset);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangular_horizontal_and_vertical_faces_inset_accurately() {
        // 40 x 20 mm horizontal top face at z = 30 mm (edges unordered & mixed directions).
        let top_edges = vec![
            vec![[0.0, 0.0, 30.0], [40.0, 0.0, 30.0]],
            vec![[40.0, 20.0, 30.0], [0.0, 20.0, 30.0]],
            vec![[40.0, 0.0, 30.0], [40.0, 20.0, 30.0]],
            vec![[0.0, 0.0, 30.0], [0.0, 20.0, 30.0]],
        ];
        let face = build_inset_face("p/box".into(), &top_edges, Some([20.0, 10.0, 30.0]), [0.0, 0.0, 1.0])
            .expect("horizontal box face builds");
        assert!(face.planar);
        assert!(face.plane.is_none(), "horizontal +Z face uses canonical plane = None");
        assert!((face.z - 30.0).abs() < 1e-6);
        assert!(face.max_inset > 9.0 && face.max_inset < 10.0, "max_inset={}", face.max_inset);

        let secs = face_inset_sections(&face, 3.0);
        assert_eq!(secs.len(), 1);
        assert_eq!(secs[0].points.len(), 4);
        assert!(secs[0].closed && !secs[0].smooth);
        let (min_x, max_x) = secs[0].points.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p[0]), b.max(p[0])));
        let (min_y, max_y) = secs[0].points.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p[1]), b.max(p[1])));
        assert!((min_x - 3.0).abs() < 1e-4 && (max_x - 37.0).abs() < 1e-4);
        assert!((min_y - 3.0).abs() < 1e-4 && (max_y - 17.0).abs() < 1e-4);

        // Exceeding half-width collapses safely (returns empty instead of inverted polygon).
        assert!(face_inset_sections(&face, 12.0).is_empty());

        // Vertical front face at y = 0 facing -Y.
        let front_edges = vec![
            vec![[0.0, 0.0, 0.0], [30.0, 0.0, 0.0]],
            vec![[30.0, 0.0, 0.0], [30.0, 0.0, 20.0]],
            vec![[30.0, 0.0, 20.0], [0.0, 0.0, 20.0]],
            vec![[0.0, 0.0, 20.0], [0.0, 0.0, 0.0]],
        ];
        let vface = build_inset_face("p/box".into(), &front_edges, Some([15.0, 0.0, 10.0]), [0.0, -1.0, 0.0])
            .expect("vertical face builds");
        assert!(vface.planar && vface.plane.is_some());
        let vsecs = face_inset_sections(&vface, 2.5);
        assert_eq!(vsecs.len(), 1);
        // Every 3D point of the inset curve lies on the exact y = 0 face plane!
        let pl = vsecs[0].plane.unwrap();
        for p2 in &vsecs[0].points {
            let p3 = pl.to_plate(*p2, vsecs[0].z);
            assert!(p3[1].abs() < 1e-4, "expected y=0, got {p3:?}");
            assert!(p3[0] >= 2.49 && p3[0] <= 27.51 && p3[2] >= 2.49 && p3[2] <= 17.51, "p3={p3:?}");
        }
    }

    #[test]
    fn circular_face_produces_exact_circle_shape_inset() {
        let mut ring = Vec::new();
        let n = 48;
        for i in 0..=n {
            let a = std::f64::consts::TAU * i as f64 / n as f64;
            ring.push([10.0 + 15.0 * a.cos(), -5.0 + 15.0 * a.sin(), 25.0]);
        }
        let face = build_inset_face("p/cyl".into(), &[ring], Some([10.0, -5.0, 25.0]), [0.0, 0.0, 1.0])
            .expect("circle face builds");
        assert!(face.loops[0].circle.is_some(), "circular face detected as exact circle");
        let secs = face_inset_sections(&face, 4.0);
        assert_eq!(secs.len(), 1);
        let sh = secs[0].shape.expect("circle inset preserves parametric SketchShape");
        assert_eq!(sh.kind, ShapeKind::Circle);
        assert!((sh.size[0] - 11.0).abs() < 0.05, "radius={}", sh.size[0]);
        assert!((sh.center[0] - 10.0).abs() < 0.05 && (sh.center[1] + 5.0).abs() < 0.05);
    }

    #[test]
    fn face_with_inner_hole_insets_outer_inward_and_hole_outward() {
        let mut edges = vec![
            vec![[0.0, 0.0, 10.0], [40.0, 0.0, 10.0]],
            vec![[40.0, 0.0, 10.0], [40.0, 40.0, 10.0]],
            vec![[40.0, 40.0, 10.0], [0.0, 40.0, 10.0]],
            vec![[0.0, 40.0, 10.0], [0.0, 0.0, 10.0]],
        ];
        // Circular hole of radius 5 centered at (20, 20).
        let mut hole = Vec::new();
        for i in 0..=32 {
            let a = std::f64::consts::TAU * i as f64 / 32.0;
            hole.push([20.0 + 5.0 * a.cos(), 20.0 + 5.0 * a.sin(), 10.0]);
        }
        edges.push(hole);
        let face = build_inset_face("p/plate".into(), &edges, Some([5.0, 5.0, 10.0]), [0.0, 0.0, 1.0])
            .expect("face with hole builds");
        assert_eq!(face.loops.len(), 2);
        assert!(!face.loops[0].is_hole && face.loops[1].is_hole);

        let secs = face_inset_sections(&face, 2.0);
        assert_eq!(secs.len(), 2);
        let hole_shape = secs[1].shape.expect("hole remains exact circle");
        assert!((hole_shape.size[0] - 7.0).abs() < 0.05, "hole expands outward by 2mm into face: {}", hole_shape.size[0]);
    }

    #[test]
    fn modal_face_inset_starts_types_and_commits_surface_curve() {
        use crate::api::{GizmoMode, PartAction, PlateMode, PlatePart, ShellAction, Tool, Workspace};
        use crate::model::ElementId;
        use crate::tools::{picks, sketch};
        use makepad_widgets_core::Cx;
        use std::sync::Arc;

        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
        state.apply_core(&ShellAction::SetTool(Tool::Select));
        state.ui.gizmo = GizmoMode::Shape;
        state.plate.parts.push(PlatePart {
            name: "box1".into(),
            script: "box1".into(),
            object: "box1/box1".into(),
            element: Some(ElementId(1)),
            model_from_printer: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
            ],
            ..Default::default()
        });
        state.picks.list = Arc::new(vec![picks::PickView {
            id: "p1".into(),
            kind: "face".into(),
            label: "box1.top".into(),
            object: "box1/box1".into(),
            at: Some(([20.0, 10.0, 20.0], [0.0, 0.0, 1.0])),
            bounds: None,
            outline: Arc::new(vec![
                vec![[0.0, 0.0, 20.0], [40.0, 0.0, 20.0]],
                vec![[40.0, 0.0, 20.0], [40.0, 20.0, 20.0]],
                vec![[40.0, 20.0, 20.0], [0.0, 20.0, 20.0]],
                vec![[0.0, 20.0, 20.0], [0.0, 0.0, 20.0]],
            ]),
            surface: None,
            tint: Vec::new(),
        }]);

        assert!(sketch::start_face_inset_op(&mut cx, &state));
        assert!(sketch::is_face_inset_active());

        // Type "3.5" directly to dial in exact inset distance.
        assert!(sketch::face_inset_push_char(&mut cx, '3'));
        assert!(sketch::face_inset_push_char(&mut cx, '.'));
        assert!(sketch::face_inset_push_char(&mut cx, '5'));

        let actions = cx.capture_actions(|cx| {
            assert!(sketch::commit_face_inset_op(cx, &state));
        });
        assert!(!sketch::is_face_inset_active());

        let added = actions
            .iter()
            .find_map(|a| match a.downcast_ref::<PartAction>() {
                Some(PartAction::SketchAdd { instance, section }) => Some((instance.clone(), section.clone())),
                _ => None,
            })
            .expect("commit_face_inset_op emits PartAction::SketchAdd");
        assert_eq!(added.0, "sketch1");
        assert!((added.1.z - 20.0).abs() < 1e-6);
        assert!(added.1.closed && !added.1.smooth && added.1.points.len() == 4);
        let min_x = added.1.points.iter().map(|p| p[0]).fold(f64::MAX, f64::min);
        let max_x = added.1.points.iter().map(|p| p[0]).fold(f64::MIN, f64::max);
        assert!((min_x - 3.5).abs() < 1e-4 && (max_x - 36.5).abs() < 1e-4, "min_x={min_x} max_x={max_x}");
        assert!(actions.iter().any(|a| matches!(a.downcast_ref::<picks::PickAction>(), Some(picks::PickAction::Clear))));
        assert!(actions.iter().any(|a| matches!(a.downcast_ref::<crate::ui::stage::StageAction>(), Some(crate::ui::stage::StageAction::Gizmo(GizmoMode::Off)))));
    }
}
