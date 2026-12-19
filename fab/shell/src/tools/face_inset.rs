//! Interactive **Face Inset** (`I` with selected face(s)): extracts each selected face's
//! boundary loop(s) in its own 3D surface workplane, previews an inward-offset curve directly
//! on the surface as the user moves the pointer (or types an exact mm value), and commits the
//! resulting native editable `SketchSection` curve(s) onto the surface.

use crate::api::{AppState, PaneId, ShapeKind, SketchPlane, SketchSection, SketchShape, SketchSpline};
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

/// Exact coaxial curved-wall inset data for a cylindrical or conical frustum face.
/// Produces two parallel circular `SketchSection` rings sliding symmetrically inward along `axis`
/// directly on the surface (no planar projection distortion).
#[derive(Clone, Debug, PartialEq)]
pub struct CylinderInset {
    pub c_front: [f64; 3],
    pub c_back: [f64; 3],
    /// Unit vector pointing from `c_front` toward `c_back`.
    pub axis: [f64; 3],
    pub r_front: f64,
    pub r_back: f64,
    pub length: f64,
    /// Visual/drag anchor on the front rim closest to the click point (plate mm).
    pub anchor_plate: [f64; 3],
}

/// One picked face prepared for interactive inset.
#[derive(Clone, Debug, PartialEq)]
pub struct InsetFace {
    /// Host plate object (`instance/solid`) for `surface_hosts` registration and curved projection.
    pub object: String,
    /// Workplane of the face (`None` for horizontal +Z faces at height `z`; `Some(pl)` with `z = 0` otherwise).
    pub plane: Option<SketchPlane>,
    pub z: f64,
    /// True when all boundary points lie within `0.25 mm` of the face plane (or exact coaxial wall).
    pub planar: bool,
    /// Outward unit normal in plate coordinates (mm frame).
    pub normal_plate: [f64; 3],
    /// Stitched closed loops (`loops[0]` is the largest outer boundary).
    pub loops: Vec<FaceLoop>,
    /// Present for cylindrical walls and conical frustum bands.
    pub cylinder: Option<CylinderInset>,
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

/// One open 3D edge polyline (or stitched partial chain) prepared for interactive inset along a
/// solid's face plane.
#[derive(Clone, Debug, PartialEq)]
pub struct InsetOpenEdge {
    /// Host plate object (`instance/solid`) for `surface_hosts` registration and curved projection.
    pub object: String,
    pub plane: Option<SketchPlane>,
    pub z: f64,
    pub planar: bool,
    pub normal_plate: [f64; 3],
    /// Stitched open polyline in workplane 2D coordinates (mm).
    pub points: Vec<[f64; 2]>,
    pub anchor_2d: [f64; 2],
    /// Unit vector in workplane 2D pointing onto the adjacent face interior.
    pub inward_2d: [f64; 2],
    pub max_inset: f64,
}

impl InsetOpenEdge {
    pub fn point_3d(&self, p: [f64; 2]) -> [f64; 3] {
        match self.plane {
            Some(pl) => pl.to_plate(p, self.z),
            None => [p[0], p[1], self.z],
        }
    }
}

/// One selected native sketch curve/shape prepared for interactive inset (`I`).
#[derive(Clone, Debug, PartialEq)]
pub struct InsetCurve {
    pub spline: crate::api::SketchSpline,
    /// True for closed curves (always inset inward); false for open curves (offset perpendicularly).
    pub is_closed: bool,
    /// Center used for inward pointer-distance dragging on closed curves.
    pub center_2d: [f64; 2],
    pub anchor_2d: [f64; 2],
    /// Unit direction in workplane 2D for positive `inset`.
    pub inward_2d: [f64; 2],
    /// Sign multiplier (`+1.0` or `-1.0`) mapping `op.inset` to `curve_ops::offset_spline`.
    pub offset_sign: f64,
    pub max_inset: f64,
}

impl InsetCurve {
    pub fn point_3d(&self, p: [f64; 2]) -> [f64; 3] {
        match self.spline.plane {
            Some(pl) => pl.to_plate(p, self.spline.z),
            None => [p[0], p[1], self.spline.z],
        }
    }
}

/// Pointer gesture anchor captured on the first `PointerMove` after pressing `I`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InsetDragAnchor {
    pub start_pos: DVec2,
    pub start_inset: f64,
    /// Screen-space distance (pt) from `start_pos` to projected center when gesture began.
    pub start_radius_px: f64,
    /// Projected center in screen coordinates (for closed targets).
    pub center_sc: DVec2,
    /// Unit screen-space direction corresponding to `+inward_2d` (for open targets).
    pub inward_dir_sc: DVec2,
    /// True when dragging an open edge/curve linearly along `inward_dir_sc`.
    pub linear: bool,
    /// Screen points per millimetre at the target center/anchor.
    pub px_per_mm: f64,
}

/// Interactive Inset mode state (`I` with face(s), edge(s)/chain(s), or curve(s) selected),
/// stored on `SketchDraft`.
#[derive(Clone, Debug, PartialEq)]
pub struct FaceInsetOp {
    pub faces: Vec<InsetFace>,
    pub open_edges: Vec<InsetOpenEdge>,
    pub curves: Vec<InsetCurve>,
    /// Current inset distance in mm (`> 0` inward; signed for open-only targets).
    pub inset: f64,
    /// Maximum inset distance magnitude across the active targets.
    pub max_inset: f64,
    /// True when all active targets are open edges/curves and allow signed offsets.
    pub allow_signed: bool,
    /// Pointer anchor captured on first pointer move after entering Inset mode.
    pub drag_anchor: Option<InsetDragAnchor>,
    /// Optional direct numeric typing buffer (e.g. `"2.5"` or `"-2.5"`).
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

/// Stitch a set of 3D edge polylines into `(closed_loops, open_chains)`.
fn stitch_chains_3d(edges: &[Vec<[f64; 3]>], tol: f64) -> (Vec<Vec<[f64; 3]>>, Vec<Vec<[f64; 3]>>) {
    let d3 = |a: [f64; 3], b: [f64; 3]| {
        ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
    };
    let mut loops = Vec::new();
    let mut open_out = Vec::new();
    let mut pool: Vec<Vec<[f64; 3]>> = Vec::new();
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
            pool.push(e.clone());
        }
    }
    while let Some(mut chain) = pool.pop() {
        // Extend forward from the tail.
        loop {
            let tail = *chain.last().unwrap();
            if chain.len() >= 3 && d3(chain[0], tail) <= tol {
                break;
            }
            let mut best: Option<(usize, bool, f64)> = None;
            for (i, seg) in pool.iter().enumerate() {
                let df = d3(tail, seg[0]);
                let dr = d3(tail, *seg.last().unwrap());
                let (rev, dist) = if df <= dr { (false, df) } else { (true, dr) };
                if dist <= tol && best.is_none_or(|(_, _, bd)| dist < bd) {
                    best = Some((i, rev, dist));
                }
            }
            let Some((idx, rev, _)) = best else { break };
            let mut seg = pool.swap_remove(idx);
            if rev {
                seg.reverse();
            }
            chain.extend_from_slice(&seg[1..]);
        }
        // Extend backward from the head (so unordered open chains stitch into one polyline).
        loop {
            let head = chain[0];
            if chain.len() >= 3 && d3(head, *chain.last().unwrap()) <= tol {
                break;
            }
            let mut best: Option<(usize, bool, f64)> = None;
            for (i, seg) in pool.iter().enumerate() {
                let df = d3(head, *seg.last().unwrap());
                let dr = d3(head, seg[0]);
                let (rev, dist) = if df <= dr { (false, df) } else { (true, dr) };
                if dist <= tol && best.is_none_or(|(_, _, bd)| dist < bd) {
                    best = Some((i, rev, dist));
                }
            }
            let Some((idx, rev, _)) = best else { break };
            let mut seg = pool.swap_remove(idx);
            if rev {
                seg.reverse();
            }
            seg.pop();
            seg.extend_from_slice(&chain);
            chain = seg;
        }
        if chain.len() >= 3 && d3(chain[0], *chain.last().unwrap()) <= tol {
            if d3(chain[0], *chain.last().unwrap()) <= 1e-3 {
                chain.pop();
            }
            if chain.len() >= 3 {
                loops.push(chain);
            }
        } else if chain.len() >= 2 {
            open_out.push(chain);
        }
    }
    (loops, open_out)
}

/// Stitch a set of 3D edge polylines into closed 3D loops (used for exact Newell normal refinement).
fn stitch_loops_3d(edges: &[Vec<[f64; 3]>], tol: f64) -> Vec<Vec<[f64; 3]>> {
    stitch_chains_3d(edges, tol).0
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

/// Offset an open 2D polyline by signed `dist` along `inward_hint` (positive moves in the
/// direction matching `inward_hint` at the polyline midpoint).
fn offset_open_polyline_2d(pts: &[[f64; 2]], dist: f64, inward_hint: [f64; 2]) -> Option<Vec<[f64; 2]>> {
    let n = pts.len();
    if n < 2 || dist.abs() < 1e-4 {
        return None;
    }
    let mid = n / 2;
    let t_mid = norm2([
        pts[mid.min(n - 1)][0] - pts[mid.saturating_sub(1)][0],
        pts[mid.min(n - 1)][1] - pts[mid.saturating_sub(1)][1],
    ])
    .or_else(|| norm2([pts[1][0] - pts[0][0], pts[1][1] - pts[0][1]]))?;
    let left_mid = [-t_mid[1], t_mid[0]];
    let side_sign = if left_mid[0] * inward_hint[0] + left_mid[1] * inward_hint[1] < 0.0 {
        -1.0
    } else {
        1.0
    };
    let seg_normal = |a: [f64; 2], b: [f64; 2]| -> [f64; 2] {
        let Some(t) = norm2([b[0] - a[0], b[1] - a[1]]) else {
            return [0.0, 0.0];
        };
        [-t[1] * side_sign, t[0] * side_sign]
    };
    let mut moved = Vec::with_capacity(n);
    for i in 0..n {
        let here = pts[i];
        let (dir, k) = if i == 0 {
            (seg_normal(pts[0], pts[1]), dist)
        } else if i + 1 == n {
            (seg_normal(pts[n - 2], pts[n - 1]), dist)
        } else {
            let n0 = seg_normal(pts[i - 1], here);
            let n1 = seg_normal(here, pts[i + 1]);
            let bis = norm2([n0[0] + n1[0], n0[1] + n1[1]]).unwrap_or(n0);
            let denom = (bis[0] * n0[0] + bis[1] * n0[1]).max(0.32);
            (bis, (dist / denom).clamp(-3.0 * dist.abs(), 3.0 * dist.abs()))
        };
        moved.push([here[0] + dir[0] * k, here[1] + dir[1] * k]);
    }
    let mut dedup: Vec<[f64; 2]> = Vec::with_capacity(moved.len());
    for p in moved {
        if dedup.last().is_none_or(|&q| dist2(p, q) > 1e-3) {
            dedup.push(p);
        }
    }
    (dedup.len() >= 2).then_some(dedup)
}

/// Evaluate the inset `SketchSection` for an open 3D edge chain at distance `inset` (mm).
pub fn open_edge_inset_section(edge: &InsetOpenEdge, inset: f64) -> Option<SketchSection> {
    let points = offset_open_polyline_2d(&edge.points, inset, edge.inward_2d)?;
    Some(SketchSection {
        z: edge.z,
        points,
        smooth: false,
        closed: false,
        handles: Vec::new(),
        shape: None,
        text: None,
        plane: edge.plane,
    })
}

/// Evaluate the inset `SketchSection` for a native sketch curve/shape at distance `inset` (mm).
pub fn curve_inset_section(curve: &InsetCurve, inset: f64) -> Option<SketchSection> {
    crate::tools::curve_ops::offset_spline(&curve.spline, inset * curve.offset_sign)
}

/// Detect a cylindrical wall or conical frustum face from its 3D boundary edges (2 coaxial
/// circular rims separated axially by `length >= 0.5 mm`, ignoring any axial seam edges).
pub fn detect_cylinder_inset(edges_plate: &[Vec<[f64; 3]>], at_plate: Option<[f64; 3]>) -> Option<CylinderInset> {
    let d3 = |a: [f64; 3], b: [f64; 3]| {
        ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
    };
    let fit_circle_3d = |pts: &[[f64; 3]]| -> Option<([f64; 3], [f64; 3], f64, Vec<[f64; 3]>)> {
        if pts.len() < 8 {
            return None;
        }
        let n = newell_normal(pts)?;
        let mut mean = [0.0; 3];
        for p in pts {
            mean[0] += p[0];
            mean[1] += p[1];
            mean[2] += p[2];
        }
        let inv = 1.0 / pts.len() as f64;
        mean = [mean[0] * inv, mean[1] * inv, mean[2] * inv];
        let max_dev = pts
            .iter()
            .map(|p| dot3([p[0] - mean[0], p[1] - mean[1], p[2] - mean[2]], n).abs())
            .fold(0.0_f64, f64::max);
        if max_dev > 0.35 {
            return None;
        }
        let pl = SketchPlane::from_point_normal(mean, n);
        let pts_2d: Vec<[f64; 2]> = pts.iter().map(|&p| pl.project_plate(p).0).collect();
        let (c2, r) = detect_circle(&pts_2d)?;
        if r < 0.25 {
            return None;
        }
        let c3 = pl.to_plate(c2, 0.0);
        Some((c3, n, r, pts.to_vec()))
    };

    // Group closed planar edges directly; also stitch planar arc groups separately so axial seam
    // lines spanning between the two rims never break loop detection.
    let mut candidate_loops = stitch_loops_3d(edges_plate, 0.25);
    if candidate_loops.len() < 2 {
        let mut plane_groups: Vec<([f64; 3], [f64; 3], Vec<Vec<[f64; 3]>>)> = Vec::new();
        for e in edges_plate {
            if e.len() < 3 {
                continue;
            }
            let p0 = e[0];
            let p1 = e[e.len() / 2];
            let p2 = *e.last().unwrap();
            let a = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
            let b = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
            let cr = [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ];
            let Some(en) = norm3(cr) else { continue };
            let flat = e.iter().all(|p| dot3([p[0] - p0[0], p[1] - p0[1], p[2] - p0[2]], en).abs() <= 0.35);
            if !flat {
                continue;
            }
            if let Some((_, _, list)) = plane_groups.iter_mut().find(|(gp, gn, _)| {
                dot3(*gn, en).abs() > 0.98 && dot3([p0[0] - gp[0], p0[1] - gp[1], p0[2] - gp[2]], *gn).abs() <= 0.35
            }) {
                list.push(e.clone());
            } else {
                plane_groups.push((p0, en, vec![e.clone()]));
            }
        }
        candidate_loops.clear();
        for (_, _, group) in plane_groups {
            candidate_loops.extend(stitch_loops_3d(&group, 0.25));
        }
    }

    let circles: Vec<_> = candidate_loops.iter().filter_map(|lp| fit_circle_3d(lp)).collect();
    if circles.len() != 2 {
        return None;
    }
    let (mut c0, n0, mut r0, mut pts0) = circles[0].clone();
    let (mut c1, n1, mut r1, mut pts1) = circles[1].clone();
    if dot3(n0, n1).abs() < 0.98 {
        return None;
    }
    let diff = [c1[0] - c0[0], c1[1] - c0[1], c1[2] - c0[2]];
    let length = (diff[0] * diff[0] + diff[1] * diff[1] + diff[2] * diff[2]).sqrt();
    if length < 0.5 {
        return None;
    }
    let mut axis = norm3(diff)?;
    if dot3(axis, n0).abs() < 0.96 {
        return None;
    }
    // Snap equal radii within tolerance so cylindrical walls stay exact cylinders.
    if (r0 - r1).abs() <= (0.03 * r0.max(r1)).max(0.35) {
        let r = 0.5 * (r0 + r1);
        r0 = r;
        r1 = r;
    }
    // Choose the rim closer to the click point as front rim.
    if let Some(at) = at_plate {
        if d3(at, c1) < d3(at, c0) {
            std::mem::swap(&mut c0, &mut c1);
            std::mem::swap(&mut r0, &mut r1);
            std::mem::swap(&mut pts0, &mut pts1);
            axis = [-axis[0], -axis[1], -axis[2]];
        }
    }
    let anchor_plate = match at_plate {
        Some(at) => pts0
            .iter()
            .copied()
            .min_by(|a, b| d3(*a, at).total_cmp(&d3(*b, at)))
            .unwrap_or(pts0[0]),
        None => pts0[0],
    };
    Some(CylinderInset {
        c_front: c0,
        c_back: c1,
        axis,
        r_front: r0,
        r_back: r1,
        length,
        anchor_plate,
    })
}

/// Evaluate inset `SketchSection`(s) for `face` at inward distance `inset` (mm, `> 0`).
pub fn face_inset_sections(face: &InsetFace, inset: f64) -> Vec<SketchSection> {
    if let Some(cyl) = &face.cylinder {
        if inset < 0.05 || inset >= cyl.length * 0.5 - 0.05 {
            return Vec::new();
        }
        let t = (inset / cyl.length).clamp(0.0, 0.5);
        let r0 = cyl.r_front + (cyl.r_back - cyl.r_front) * t;
        let r1 = cyl.r_back - (cyl.r_back - cyl.r_front) * t;
        let make_ring = |center_3d: [f64; 3], r: f64| -> Option<SketchSection> {
            if r < 0.25 {
                return None;
            }
            let raw_pl = SketchPlane::from_point_normal(center_3d, cyl.axis);
            let (plane, z, center) = if raw_pl.is_horizontal_up() {
                (None, (center_3d[2] * 1000.0).round() / 1000.0, [center_3d[0], center_3d[1]])
            } else {
                (Some(raw_pl), 0.0, [0.0, 0.0])
            };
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
            Some(SketchSection {
                z,
                points,
                smooth,
                closed: true,
                handles: Vec::new(),
                shape: Some(shape),
                text: None,
                plane,
            })
        };
        let c0 = [
            cyl.c_front[0] + cyl.axis[0] * inset,
            cyl.c_front[1] + cyl.axis[1] * inset,
            cyl.c_front[2] + cyl.axis[2] * inset,
        ];
        let c1 = [
            cyl.c_back[0] - cyl.axis[0] * inset,
            cyl.c_back[1] - cyl.axis[1] * inset,
            cyl.c_back[2] - cyl.axis[2] * inset,
        ];
        let mut out = Vec::with_capacity(2);
        if let Some(s) = make_ring(c0, r0) {
            out.push(s);
        }
        if let Some(s) = make_ring(c1, r1) {
            out.push(s);
        }
        return out;
    }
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
    if let Some(cyl) = detect_cylinder_inset(edges_plate, at_plate) {
        let max_inset = (cyl.length * 0.5 - 0.25).max(0.1);
        return Some(InsetFace {
            object,
            plane: None,
            z: cyl.c_front[2],
            planar: true,
            normal_plate: hint_n,
            loops: Vec::new(),
            cylinder: Some(cyl),
            center_2d: [0.0, 0.0],
            anchor_2d: [0.0, 0.0],
            inward_2d: [1.0, 0.0],
            max_inset,
        });
    }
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
        cylinder: None,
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

/// Extract all selected `"face"` / `"feature"` picks from `state.picks.list` as ready-to-inset faces.
pub fn extract_selected_faces(state: &AppState) -> Vec<InsetFace> {
    let mut out = Vec::new();
    for pick in state.picks.list.iter() {
        if !matches!(pick.kind.as_str(), "face" | "feature") || pick.outline.is_empty() {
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

/// Build an [`InsetOpenEdge`] from an open 3D chain lying on a face with normal `hint_normal`.
/// `face_hit_probe` optionally tests whether a plate-space point lies on the host part's face
/// (used to choose the inward perpendicular side and estimate a sensible default inset).
pub fn build_inset_open_edge<F>(
    object: String,
    chain_3d: &[ [f64; 3] ],
    at_plate: Option<[f64; 3]>,
    hint_normal: [f64; 3],
    face_hit_probe: F,
) -> Option<InsetOpenEdge>
where
    F: Fn([f64; 3], [f64; 3]) -> bool,
{
    if chain_3d.len() < 2 {
        return None;
    }
    let hint_n = norm3(hint_normal).unwrap_or([0.0, 0.0, 1.0]);
    // For multi-segment non-collinear open chains (arcs, L-corners), compute best-fit plane normal.
    let mut best_cross = [0.0_f64; 3];
    let mut best_mag = 0.0_f64;
    let p0 = chain_3d[0];
    for i in 1..chain_3d.len() {
        let a = [chain_3d[i][0] - p0[0], chain_3d[i][1] - p0[1], chain_3d[i][2] - p0[2]];
        for j in (i + 1)..chain_3d.len() {
            let b = [chain_3d[j][0] - p0[0], chain_3d[j][1] - p0[1], chain_3d[j][2] - p0[2]];
            let cr = [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ];
            let m = (cr[0] * cr[0] + cr[1] * cr[1] + cr[2] * cr[2]).sqrt();
            if m > best_mag {
                best_mag = m;
                best_cross = cr;
            }
        }
    }
    let plane_n = if best_mag > 0.5 {
        let n = norm3(best_cross).unwrap_or(hint_n);
        if dot3(n, hint_n) < 0.0 { [-n[0], -n[1], -n[2]] } else { n }
    } else {
        hint_n
    };
    let origin_plate = at_plate.unwrap_or_else(|| {
        let mut s = [0.0; 3];
        for p in chain_3d {
            s[0] += p[0];
            s[1] += p[1];
            s[2] += p[2];
        }
        let inv = 1.0 / chain_3d.len() as f64;
        [s[0] * inv, s[1] * inv, s[2] * inv]
    });
    let mut max_dev = 0.0_f64;
    for p in chain_3d {
        let d = dot3([p[0] - origin_plate[0], p[1] - origin_plate[1], p[2] - origin_plate[2]], plane_n).abs();
        max_dev = max_dev.max(d);
    }
    let planar = max_dev <= 0.25;
    let raw_plane = SketchPlane::from_point_normal(origin_plate, plane_n);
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
    let to_3d = |p2: [f64; 2]| -> [f64; 3] {
        match plane {
            Some(pl) => pl.to_plate(p2, z),
            None => [p2[0], p2[1], z],
        }
    };
    let mut pts_2d: Vec<[f64; 2]> = Vec::with_capacity(chain_3d.len());
    for &p in chain_3d {
        let q = to_2d(p);
        if pts_2d.last().is_none_or(|&prev| dist2(prev, q) > 1e-4) {
            pts_2d.push(q);
        }
    }
    if pts_2d.len() < 2 {
        return None;
    }
    let mid_i = (pts_2d.len() / 2).min(pts_2d.len() - 1);
    let prev_i = mid_i.saturating_sub(1);
    let (a, b) = (pts_2d[prev_i], pts_2d[mid_i]);
    let anchor_2d = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
    let t = norm2([b[0] - a[0], b[1] - a[1]])
        .or_else(|| norm2([pts_2d[1][0] - pts_2d[0][0], pts_2d[1][1] - pts_2d[0][1]]))?;
    let n_pos = [-t[1], t[0]];
    let n_neg = [t[1], -t[0]];
    let hit_dir = |dir_2d: [f64; 2], d: f64| -> bool {
        let p = to_3d([anchor_2d[0] + dir_2d[0] * d, anchor_2d[1] + dir_2d[1] * d]);
        face_hit_probe(p, plane_n)
    };
    let pos_hits = hit_dir(n_pos, 0.5) || hit_dir(n_pos, 1.5);
    let neg_hits = hit_dir(n_neg, 0.5) || hit_dir(n_neg, 1.5);
    let inward_2d = if neg_hits && !pos_hits {
        n_neg
    } else {
        n_pos
    };
    // Estimate face span along inward_2d for a natural default inset distance.
    let max_inset = if pos_hits || neg_hits {
        let mut furthest = 0.0_f64;
        for d in [2.0, 5.0, 10.0, 20.0, 40.0, 80.0, 160.0] {
            if hit_dir(inward_2d, d) {
                furthest = d;
            } else {
                break;
            }
        }
        if furthest > 0.0 {
            (furthest * 1.25).clamp(1.0, 200.0)
        } else {
            200.0
        }
    } else {
        200.0
    };
    Some(InsetOpenEdge {
        object,
        plane,
        z,
        planar,
        normal_plate: plane_n,
        points: pts_2d,
        anchor_2d,
        inward_2d,
        max_inset,
    })
}

/// Extract all selected `"edge"` / `"chain"` picks from `state.picks.list`, stitching edges on
/// the same solid so closed edge loops produce `InsetFace`s and open edges/chains produce
/// `InsetOpenEdge`s.
pub fn extract_selected_edges(state: &AppState) -> (Vec<InsetFace>, Vec<InsetOpenEdge>) {
    let mut by_obj: Vec<(String, Vec<Vec<[f64; 3]>>, Option<[f64; 3]>, [f64; 3])> = Vec::new();
    for pick in state.picks.list.iter() {
        if !matches!(pick.kind.as_str(), "edge" | "chain") || pick.outline.is_empty() {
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
        if let Some((_, list, at_slot, n_slot)) = by_obj.iter_mut().find(|(o, ..)| o == &pick.object) {
            list.extend(edges_plate);
            if at_slot.is_none() {
                *at_slot = at_plate;
                *n_slot = hint_normal;
            }
        } else {
            by_obj.push((pick.object.clone(), edges_plate, at_plate, hint_normal));
        }
    }
    let mut faces = Vec::new();
    let mut open_edges = Vec::new();
    for (object, edges_plate, at_plate, hint_normal) in by_obj {
        let (closed_loops, open_chains) = stitch_chains_3d(&edges_plate, 0.25);
        for lp in closed_loops {
            let mut ring_edges = Vec::with_capacity(lp.len());
            for i in 0..lp.len() {
                ring_edges.push(vec![lp[i], lp[(i + 1) % lp.len()]]);
            }
            if let Some(face) = build_inset_face(object.clone(), &ring_edges, at_plate, hint_normal) {
                faces.push(face);
            }
        }
        let target_el = state
            .plate
            .parts
            .iter()
            .find(|p| p.object == object)
            .and_then(|p| p.element);
        let probe = |pt_mm: [f64; 3], n_plate: [f64; 3]| -> bool {
            let Some(el) = target_el else { return false };
            if state.scene.batches.is_empty() {
                return false;
            }
            let orig = makepad_widgets_core::vec3(
                ((pt_mm[0] + n_plate[0] * 0.5) * 0.001) as f32,
                ((pt_mm[1] + n_plate[1] * 0.5) * 0.001) as f32,
                ((pt_mm[2] + n_plate[2] * 0.5) * 0.001) as f32,
            );
            let dir = makepad_widgets_core::vec3(-n_plate[0] as f32, -n_plate[1] as f32, -n_plate[2] as f32);
            let ray = crate::model::query::Ray::new(orig, dir);
            if let Some(hit) = state.scene.bvh.raycast(&state.scene.batches, &ray, &|id| id == el) {
                let dn = hit.normal.x as f64 * n_plate[0] + hit.normal.y as f64 * n_plate[1] + hit.normal.z as f64 * n_plate[2];
                return hit.t <= 0.0025 && dn > 0.65;
            }
            false
        };
        for chain in open_chains {
            if let Some(oe) = build_inset_open_edge(object.clone(), &chain, at_plate, hint_normal, probe) {
                open_edges.push(oe);
            }
        }
    }
    (faces, open_edges)
}

/// Build a planar [`InsetFace`] directly from 2D boundary loops (outer first, optional holes
/// following) on `(plane, z)` — used for selected planar sketch regions and concentric coplanar
/// inset curves (e.g. an annular inset band ready for a follow-up inset).
fn build_planar_inset_face(
    object: String,
    plane: Option<SketchPlane>,
    z: f64,
    mut loops_2d: Vec<Vec<[f64; 2]>>,
) -> Option<InsetFace> {
    if loops_2d.is_empty() {
        return None;
    }
    // Ensure CCW outer + CW/CCW holes sorted largest-area first.
    for lp in &mut loops_2d {
        if lp.len() >= 2 && dist2(lp[0], *lp.last().unwrap()) <= 1e-4 {
            lp.pop();
        }
        if signed_area(lp) < 0.0 {
            lp.reverse();
        }
    }
    loops_2d.retain(|lp| lp.len() >= 3 && signed_area(lp).abs() > 1e-3);
    if loops_2d.is_empty() {
        return None;
    }
    loops_2d.sort_by(|a, b| signed_area(b).abs().total_cmp(&signed_area(a).abs()));
    let outer_raw = loops_2d[0].clone();
    let mut loops = Vec::with_capacity(loops_2d.len());
    for (idx, lp) in loops_2d.iter().enumerate() {
        let is_hole = idx > 0 && point_in_or_on_polygon(polygon_centroid(lp), &outer_raw, 0.05);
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
        let n = outer.points.len();
        let (anchor, inward) = (0..n)
            .filter_map(|i| {
                let a = outer.points[i];
                let b = outer.points[(i + 1) % n];
                let l = dist2(a, b);
                let t = norm2([b[0] - a[0], b[1] - a[1]])?;
                Some((l, [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5], [-t[1], t[0]]))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, m, n)| (m, n))
            .unwrap_or((outer.points[0], [-1.0, 0.0]));
        let half_min = 0.5 * (max_x - min_x).min(max_y - min_y);
        (c, anchor, inward, (half_min - 0.25).max(0.1))
    };
    let normal_plate = plane.map_or([0.0, 0.0, 1.0], |pl| pl.normal);
    let mut face = InsetFace {
        object,
        plane,
        z,
        planar: true,
        normal_plate,
        loops,
        cylinder: None,
        center_2d,
        anchor_2d,
        inward_2d,
        max_inset: upper_bound,
    };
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

/// Convert `splines` into ready-to-inset [`InsetCurve`]s.
fn extract_curves_from_splines(splines: &[SketchSpline]) -> Vec<InsetCurve> {
    let mut out = Vec::new();
    for s in splines {
        if s.text.is_some() || s.points.len() < 2 {
            continue;
        }
        let Some((anchor_2d, out_n)) = crate::tools::curve_ops::offset_gizmo_anchor(s) else {
            continue;
        };
        if s.closed {
            if crate::tools::curve_ops::offset_spline(s, -0.1).is_none() {
                continue;
            }
            let (mut min_x, mut max_x, mut min_y, mut max_y) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
            for p in &s.points {
                min_x = min_x.min(p[0]);
                max_x = max_x.max(p[0]);
                min_y = min_y.min(p[1]);
                max_y = max_y.max(p[1]);
            }
            let upper = (0.5 * (max_x - min_x).min(max_y - min_y)).max(0.5);
            let (mut lo, mut hi) = (0.1_f64, upper);
            for _ in 0..16 {
                let mid = 0.5 * (lo + hi);
                if crate::tools::curve_ops::offset_spline(s, -mid).is_some() {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            let center_2d = polygon_centroid(&s.points);
            out.push(InsetCurve {
                spline: s.clone(),
                is_closed: true,
                center_2d,
                anchor_2d,
                inward_2d: [-out_n[0], -out_n[1]],
                offset_sign: -1.0,
                max_inset: lo.max(0.1),
            });
        } else {
            out.push(InsetCurve {
                spline: s.clone(),
                is_closed: false,
                center_2d: anchor_2d,
                anchor_2d,
                inward_2d: out_n,
                offset_sign: 1.0,
                max_inset: 200.0,
            });
        }
    }
    out
}

/// Extract selected native sketch curves/shapes into ready-to-inset [`InsetCurve`]s.
pub fn extract_selected_curves(state: &AppState) -> Vec<InsetCurve> {
    let splines: Vec<SketchSpline> = crate::tools::sketch::selected(state).into_iter().cloned().collect();
    extract_curves_from_splines(&splines)
}

/// Extract selected sketch fill regions and/or sketch curves into ready-to-inset [`InsetFace`]s
/// and [`InsetCurve`]s:
/// - Selected overlapping fill regions (`d.selected_regions`) become planar [`InsetFace`]s
///   preserving outer boundaries and holes.
/// - Two selected coaxial parallel circular rings (e.g. from a cylinder/cone wall inset) become
///   a [`CylinderInset`] [`InsetFace`] so a follow-up inset slides both rings axially inward.
/// - Concentric coplanar closed curves (e.g. an annular inset's outer + inner curves) become a
///   planar [`InsetFace`] so a follow-up inset shrinks the outer boundary inward and expands the
///   inner hole outward.
/// - All remaining individual closed or open curves become [`InsetCurve`]s.
pub fn extract_selected_regions_and_curves(
    state: &AppState,
    splines: &[SketchSpline],
) -> (Vec<InsetFace>, Vec<InsetCurve>) {
    let mut faces = Vec::new();
    let d = crate::tools::sketch::draft();
    if !d.selected_regions.is_empty() {
        let arr = crate::tools::sketch::arrangement(state);
        for &rid in &d.selected_regions {
            let Some(reg) = arr.region(rid) else { continue };
            let mut loops = Vec::with_capacity(1 + reg.holes.len());
            loops.push(reg.outer.clone());
            for h in &reg.holes {
                loops.push(h.clone());
            }
            let host_obj = reg
                .source_splines
                .iter()
                .find_map(|k| d.surface_hosts.get(k).cloned())
                .unwrap_or_default();
            if let Some(f) = build_planar_inset_face(host_obj, None, reg.z, loops) {
                faces.push(f);
            }
        }
    }

    let valid: Vec<&SketchSpline> = splines
        .iter()
        .filter(|s| s.text.is_none() && s.points.len() >= 2)
        .collect();
    if valid.is_empty() {
        return (faces, Vec::new());
    }

    let mut consumed = vec![false; valid.len()];

    // 1. Coaxial parallel circular rings (e.g. immediately following a cylinder/cone wall inset).
    if valid.len() == 2 && valid[0].closed && valid[1].closed {
        let r0 = crate::tools::sketch::spline_curve_3d(valid[0], 12);
        let r1 = crate::tools::sketch::spline_curve_3d(valid[1], 12);
        if let Some(cyl) = detect_cylinder_inset(&[r0, r1], None) {
            let host_obj = d
                .surface_hosts
                .get(&(valid[0].instance.clone(), valid[0].name.clone()))
                .cloned()
                .unwrap_or_default();
            let max_inset = (cyl.length * 0.5 - 0.1).max(0.1);
            faces.push(InsetFace {
                object: host_obj,
                plane: None,
                z: 0.0,
                planar: true,
                normal_plate: cyl.axis,
                loops: Vec::new(),
                cylinder: Some(cyl),
                center_2d: [0.0, 0.0],
                anchor_2d: [0.0, 0.0],
                inward_2d: [1.0, 0.0],
                max_inset,
            });
            consumed[0] = true;
            consumed[1] = true;
        }
    }

    // 2. Coplanar concentric closed curves (outer boundary + strictly contained inner hole(s)).
    let closed_idx: Vec<usize> = (0..valid.len())
        .filter(|&i| !consumed[i] && valid[i].closed && valid[i].points.len() >= 3)
        .collect();
    if closed_idx.len() >= 2 {
        let same_plane = |a: &SketchSpline, b: &SketchSpline| -> bool {
            let na = a.plane.map_or([0.0, 0.0, 1.0], |pl| pl.normal);
            let nb = b.plane.map_or([0.0, 0.0, 1.0], |pl| pl.normal);
            if dot3(na, nb).abs() < 0.995 {
                return false;
            }
            let pa = a.plane.map_or([0.0, 0.0, a.z], |pl| pl.to_plate([0.0, 0.0], a.z));
            let pb = b.plane.map_or([0.0, 0.0, b.z], |pl| pl.to_plate([0.0, 0.0], b.z));
            dot3([pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]], na).abs() <= 0.25
        };
        let to_ref_2d = |ref_s: &SketchSpline, s: &SketchSpline| -> Vec<[f64; 2]> {
            let pts_3d = crate::tools::sketch::spline_curve_3d(s, 12);
            let mut out: Vec<[f64; 2]> = pts_3d
                .into_iter()
                .map(|p| match ref_s.plane {
                    Some(pl) => pl.project_plate(p).0,
                    None => [p[0], p[1]],
                })
                .collect();
            if out.len() >= 2 && dist2(out[0], *out.last().unwrap()) <= 1e-4 {
                out.pop();
            }
            out
        };
        let mut by_area: Vec<(usize, f64)> = closed_idx
            .iter()
            .map(|&i| {
                let pts = to_ref_2d(valid[i], valid[i]);
                (i, signed_area(&pts).abs())
            })
            .collect();
        by_area.sort_by(|a, b| b.1.total_cmp(&a.1));
        for &(oi, o_area) in &by_area {
            if consumed[oi] || o_area <= 1e-3 {
                continue;
            }
            let outer_s = valid[oi];
            let outer_pts = to_ref_2d(outer_s, outer_s);
            let mut hole_indices = Vec::new();
            let mut hole_loops = Vec::new();
            for &(hi, h_area) in &by_area {
                if hi == oi || consumed[hi] || h_area >= o_area - 1e-3 {
                    continue;
                }
                if !same_plane(outer_s, valid[hi]) {
                    continue;
                }
                let h_pts = to_ref_2d(outer_s, valid[hi]);
                if h_pts.len() >= 3 && point_in_or_on_polygon(polygon_centroid(&h_pts), &outer_pts, -0.05) {
                    hole_indices.push(hi);
                    hole_loops.push(h_pts);
                }
            }
            if !hole_loops.is_empty() {
                let mut loops = Vec::with_capacity(1 + hole_loops.len());
                loops.push(outer_pts);
                loops.extend(hole_loops);
                let host_obj = d
                    .surface_hosts
                    .get(&(outer_s.instance.clone(), outer_s.name.clone()))
                    .cloned()
                    .unwrap_or_default();
                if let Some(f) = build_planar_inset_face(host_obj, outer_s.plane, outer_s.z, loops) {
                    faces.push(f);
                    consumed[oi] = true;
                    for hi in hole_indices {
                        consumed[hi] = true;
                    }
                }
            }
        }
    }

    let remaining: Vec<SketchSpline> = valid
        .iter()
        .enumerate()
        .filter(|(i, _)| !consumed[*i])
        .map(|(_, &s)| s.clone())
        .collect();
    let curves = extract_curves_from_splines(&remaining);
    (faces, curves)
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
    let (c3, a3, tip_sample_3d, d_mm, linear) = if let Some(first) = op.faces.first() {
        if let Some(cyl) = &first.cylinder {
            let a = cyl.anchor_plate;
            let tip = [a[0] + cyl.axis[0], a[1] + cyl.axis[1], a[2] + cyl.axis[2]];
            (a, a, tip, 1.0, true)
        } else {
            (
                first.point_3d(first.center_2d),
                first.point_3d(first.anchor_2d),
                first.point_3d([
                    first.anchor_2d[0] + first.inward_2d[0],
                    first.anchor_2d[1] + first.inward_2d[1],
                ]),
                dist2(first.center_2d, first.anchor_2d),
                false,
            )
        }
    } else if let Some(first) = op.curves.first() {
        (
            first.point_3d(first.center_2d),
            first.point_3d(first.anchor_2d),
            first.point_3d([
                first.anchor_2d[0] + first.inward_2d[0],
                first.anchor_2d[1] + first.inward_2d[1],
            ]),
            dist2(first.center_2d, first.anchor_2d),
            !first.is_closed,
        )
    } else if let Some(first) = op.open_edges.first() {
        let a = first.point_3d(first.anchor_2d);
        let tip = first.point_3d([
            first.anchor_2d[0] + first.inward_2d[0],
            first.anchor_2d[1] + first.inward_2d[1],
        ]);
        (a, a, tip, 1.0, true)
    } else {
        return;
    };
    if op.drag_anchor.is_none() {
        let Some(center_sc) = crate::tools::sketch::screen_3d(state, rect, pane, c3) else { return };
        let anchor_sc = crate::tools::sketch::screen_3d(state, rect, pane, a3).unwrap_or(center_sc);
        let tip_sc = crate::tools::sketch::screen_3d(state, rect, pane, tip_sample_3d);
        let inward_dir_sc = tip_sc
            .and_then(|t| {
                let d = t - anchor_sc;
                let l = d.length();
                (l > 1e-4).then_some(d * (1.0 / l))
            })
            .unwrap_or_else(|| makepad_widgets_core::dvec2(1.0, 0.0));
        let px_per_mm = if linear {
            tip_sc
                .map(|t| (t - anchor_sc).length())
                .filter(|v| v.is_finite() && *v > 0.05)
        } else {
            crate::tools::sketch::screen_3d(state, rect, pane, a3)
                .and_then(|a_sc| (d_mm > 1e-3).then_some((a_sc - center_sc).length() / d_mm))
                .filter(|v| v.is_finite() && *v > 0.05)
        }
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
            inward_dir_sc,
            linear,
            px_per_mm,
        });
        return;
    }
    let anchor = op.drag_anchor.unwrap();
    let delta_px = if anchor.linear {
        let d = pos - anchor.start_pos;
        d.x * anchor.inward_dir_sc.x + d.y * anchor.inward_dir_sc.y
    } else if anchor.start_radius_px >= 18.0 {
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
    if op.allow_signed {
        let clamped = snapped.clamp(-op.max_inset, op.max_inset);
        op.inset = if clamped.abs() < 0.1 {
            if raw < 0.0 { -0.1 } else { 0.1 }
        } else {
            clamped
        };
    } else {
        op.inset = snapped.clamp(0.1, op.max_inset);
    }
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

    #[test]
    fn inset_works_for_closed_edge_loops_open_edges_and_curves() {
        use crate::api::{GizmoMode, PlateMode, ShellAction, SketchSpline, Tool, Workspace};
        use crate::tools::{picks, sketch};
        use std::sync::Arc;
        let mut cx = makepad_widgets_core::Cx::new(Box::new(|_, _| {}));
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
        state.apply_core(&ShellAction::SetTool(Tool::Select));
        state.ui.gizmo = GizmoMode::Shape;
        state.plate.parts.push(crate::api::PlatePart {
            object: "box1/box1".into(),
            script: "box1".into(),
            name: "box1".into(),
            model_from_printer: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
            ],
            ..Default::default()
        });

        // 1. Four separate edge picks forming a closed top loop stitch into a single closed inset rectangle.
        state.picks.list = Arc::new(vec![
            picks::PickView {
                id: "e1".into(), kind: "edge".into(), label: "top,front".into(), object: "box1/box1".into(),
                at: Some(([20.0, 0.0, 20.0], [0.0, 0.0, 1.0])), bounds: None,
                outline: Arc::new(vec![vec![[0.0, 0.0, 20.0], [40.0, 0.0, 20.0]]]),
                surface: None, tint: Vec::new(),
            },
            picks::PickView {
                id: "e2".into(), kind: "edge".into(), label: "top,right".into(), object: "box1/box1".into(),
                at: Some(([40.0, 10.0, 20.0], [0.0, 0.0, 1.0])), bounds: None,
                outline: Arc::new(vec![vec![[40.0, 0.0, 20.0], [40.0, 20.0, 20.0]]]),
                surface: None, tint: Vec::new(),
            },
            picks::PickView {
                id: "e3".into(), kind: "edge".into(), label: "top,back".into(), object: "box1/box1".into(),
                at: Some(([20.0, 20.0, 20.0], [0.0, 0.0, 1.0])), bounds: None,
                outline: Arc::new(vec![vec![[40.0, 20.0, 20.0], [0.0, 20.0, 20.0]]]),
                surface: None, tint: Vec::new(),
            },
            picks::PickView {
                id: "e4".into(), kind: "edge".into(), label: "top,left".into(), object: "box1/box1".into(),
                at: Some(([0.0, 10.0, 20.0], [0.0, 0.0, 1.0])), bounds: None,
                outline: Arc::new(vec![vec![[0.0, 20.0, 20.0], [0.0, 0.0, 20.0]]]),
                surface: None, tint: Vec::new(),
            },
        ]);
        assert!(sketch::start_face_inset_op(&mut cx, &state));
        assert!(sketch::face_inset_push_char(&mut cx, '2'));
        let acts = cx.capture_actions(|cx| { assert!(sketch::commit_face_inset_op(cx, &state)); });
        let sec = acts.iter().find_map(|a| match a.downcast_ref::<crate::api::PartAction>() {
            Some(crate::api::PartAction::SketchAdd { section, .. }) => Some(section.clone()),
            _ => None,
        }).expect("closed edge loop emits SketchAdd");
        assert!(sec.closed && sec.points.len() == 4);
        let min_x = sec.points.iter().map(|p| p[0]).fold(f64::MAX, f64::min);
        let max_x = sec.points.iter().map(|p| p[0]).fold(f64::MIN, f64::max);
        assert!((min_x - 2.0).abs() < 1e-4 && (max_x - 38.0).abs() < 1e-4);

        // 2. Single open edge creates an open offset polyline on the adjacent face plane.
        state.picks.list = Arc::new(vec![picks::PickView {
            id: "e1".into(), kind: "edge".into(), label: "top,front".into(), object: "box1/box1".into(),
            at: Some(([20.0, 0.0, 20.0], [0.0, 0.0, 1.0])), bounds: None,
            outline: Arc::new(vec![vec![[0.0, 0.0, 20.0], [40.0, 0.0, 20.0]]]),
            surface: None, tint: Vec::new(),
        }]);
        assert!(sketch::start_face_inset_op(&mut cx, &state));
        assert!(sketch::face_inset_push_char(&mut cx, '3'));
        let acts = cx.capture_actions(|cx| { assert!(sketch::commit_face_inset_op(cx, &state)); });
        let sec = acts.iter().find_map(|a| match a.downcast_ref::<crate::api::PartAction>() {
            Some(crate::api::PartAction::SketchAdd { section, .. }) => Some(section.clone()),
            _ => None,
        }).expect("open edge emits SketchAdd");
        assert!(!sec.closed && sec.points.len() == 2 && (sec.z - 20.0).abs() < 1e-6);
        assert!((sec.points[0][1].abs() - 3.0).abs() < 1e-4, "edge offset by 3 mm: {:?}", sec.points);

        // 3. Closed parametric curve (circle) insets inward keeping exact SketchShape.
        state.picks.list = Arc::new(Vec::new());
        let circ_shape = SketchShape {
            kind: ShapeKind::Circle,
            center: [10.0, 5.0],
            size: [15.0, 0.0],
            turn: 0.0,
            sides: 0,
            corner: 0.0,
            height: 0.0,
        };
        let (pts, sm) = circ_shape.outline();
        state.plate.sketches = vec![SketchSpline {
            instance: "sketch1".into(),
            name: "c1".into(),
            points: pts,
            z: 0.0,
            smooth: sm,
            closed: true,
            handles: Vec::new(),
            shape: Some(circ_shape),
            text: None,
            plane: None,
            project: None,
        }];
        crate::tools::session::with(|s| {
            s.sketch.sketch = Some("sketch1".into());
            s.sketch.selected = vec![("sketch1".into(), "c1".into())];
        });
        assert!(sketch::start_face_inset_op(&mut cx, &state));
        assert!(sketch::face_inset_push_char(&mut cx, '4'));
        let acts = cx.capture_actions(|cx| { assert!(sketch::commit_face_inset_op(cx, &state)); });
        let sec = acts.iter().find_map(|a| match a.downcast_ref::<crate::api::PartAction>() {
            Some(crate::api::PartAction::SketchAdd { section, .. }) => Some(section.clone()),
            _ => None,
        }).expect("closed curve emits SketchAdd");
        assert!(sec.closed && sec.shape.is_some());
        assert!((sec.shape.unwrap().size[0] - 11.0).abs() < 1e-4, "circle r 15 - 4 = 11");

        // 4. Open curve supports signed offset (e.g. typing "-2.5").
        state.plate.sketches = vec![SketchSpline {
            instance: "sketch1".into(),
            name: "l1".into(),
            points: vec![[0.0, 0.0], [20.0, 0.0]],
            z: 5.0,
            smooth: false,
            closed: false,
            handles: Vec::new(),
            shape: None,
            text: None,
            plane: None,
            project: None,
        }];
        crate::tools::session::with(|s| {
            s.sketch.sketch = Some("sketch1".into());
            s.sketch.selected = vec![("sketch1".into(), "l1".into())];
        });
        assert!(sketch::start_face_inset_op(&mut cx, &state));
        assert!(sketch::face_inset_allows_signed());
        assert!(sketch::face_inset_push_char(&mut cx, '-'));
        assert!(sketch::face_inset_push_char(&mut cx, '2'));
        assert!(sketch::face_inset_push_char(&mut cx, '.'));
        assert!(sketch::face_inset_push_char(&mut cx, '5'));
        let acts = cx.capture_actions(|cx| { assert!(sketch::commit_face_inset_op(cx, &state)); });
        let sec = acts.iter().find_map(|a| match a.downcast_ref::<crate::api::PartAction>() {
            Some(crate::api::PartAction::SketchAdd { section, .. }) => Some(section.clone()),
            _ => None,
        }).expect("open curve emits SketchAdd");
        assert!(!sec.closed && (sec.z - 5.0).abs() < 1e-6);
        assert!((sec.points[0][1] - 2.5).abs() < 1e-4, "line offset by -2.5 along normal [0,-1] -> y=+2.5: {:?}", sec.points);

        // 5. Annular face with inner hole commits BOTH circles atomically via a single SketchAddMany.
        let mut ring_outer = Vec::new();
        let mut ring_inner = Vec::new();
        for k in 0..32 {
            let a = std::f64::consts::TAU * k as f64 / 32.0;
            let b = std::f64::consts::TAU * (k + 1) as f64 / 32.0;
            ring_outer.push(vec![[40.0 * a.cos(), 40.0 * a.sin(), 20.0], [40.0 * b.cos(), 40.0 * b.sin(), 20.0]]);
            ring_inner.push(vec![[20.0 * a.cos(), 20.0 * a.sin(), 20.0], [20.0 * b.cos(), 20.0 * b.sin(), 20.0]]);
        }
        ring_outer.extend(ring_inner);
        state.picks.list = Arc::new(vec![picks::PickView {
            id: "f_ring".into(),
            kind: "face".into(),
            label: "ring.top".into(),
            object: "box1/box1".into(),
            at: Some(([30.0, 0.0, 20.0], [0.0, 0.0, 1.0])),
            bounds: None,
            outline: Arc::new(ring_outer),
            surface: None,
            tint: Vec::new(),
        }]);
        assert!(sketch::start_face_inset_op(&mut cx, &state));
        assert!(sketch::face_inset_push_char(&mut cx, '3'));
        let acts = cx.capture_actions(|cx| { assert!(sketch::commit_face_inset_op(cx, &state)); });
        let single_adds = acts.iter().filter(|a| matches!(a.downcast_ref::<crate::api::PartAction>(), Some(crate::api::PartAction::SketchAdd { .. }))).count();
        assert_eq!(single_adds, 0, "multi-loop face inset must not emit separate SketchAdd actions");
        let many = acts.iter().find_map(|a| match a.downcast_ref::<crate::api::PartAction>() {
            Some(crate::api::PartAction::SketchAddMany { sections, .. }) => Some(sections.clone()),
            _ => None,
        }).expect("annular face inset emits atomic SketchAddMany");
        assert_eq!(many.len(), 2, "both outer and inner circles commit together");
        let r0 = many[0].shape.expect("outer circle shape").size[0];
        let r1 = many[1].shape.expect("inner circle shape").size[0];
        assert!((r0 - 37.0).abs() < 0.2 && (r1 - 23.0).abs() < 0.2, "r0={r0}, r1={r1}");
    }

    #[test]
    fn cylindrical_wall_and_cone_band_inset_along_axis_with_two_exact_rings() {
        // Horizontal outer cylinder wall along X axis from x=0 to x=60, radius=40 (with an axial seam edge).
        let mut cyl_edges = Vec::new();
        let (mut rim0, mut rim1) = (Vec::new(), Vec::new());
        for k in 0..=32 {
            let a = std::f64::consts::TAU * k as f64 / 32.0;
            rim0.push([0.0, 40.0 * a.cos(), 40.0 * a.sin()]);
            rim1.push([60.0, 40.0 * a.cos(), 40.0 * a.sin()]);
        }
        cyl_edges.push(rim0);
        cyl_edges.push(rim1);
        cyl_edges.push(vec![[0.0, 40.0, 0.0], [60.0, 40.0, 0.0]]); // seam line

        let face = build_inset_face("cyl/wall".into(), &cyl_edges, Some([2.0, 40.0, 0.0]), [0.0, 1.0, 0.0])
            .expect("cylinder wall detected");
        assert!(face.cylinder.is_some(), "must detect CylinderInset");
        assert!(face.planar, "exact axial rings require no mesh projection");
        let secs = face_inset_sections(&face, 10.0);
        assert_eq!(secs.len(), 2, "cylinder wall inset emits two rings");
        let c0 = secs[0].plane.unwrap().to_plate([0.0, 0.0], secs[0].z);
        let c1 = secs[1].plane.unwrap().to_plate([0.0, 0.0], secs[1].z);
        assert!((c0[0] - 10.0).abs() < 0.1 && (c1[0] - 50.0).abs() < 0.1, "c0={c0:?}, c1={c1:?}");
        assert!((secs[0].shape.unwrap().size[0] - 40.0).abs() < 0.2);
        assert!((secs[1].shape.unwrap().size[0] - 40.0).abs() < 0.2);
        assert!(face_inset_sections(&face, 30.0).is_empty(), "inset >= L/2 collapses");

        // Conical frustum (chamfer band): r=40 at z=0, r=30 at z=20.
        let mut cone_edges = Vec::new();
        let (mut cr0, mut cr1) = (Vec::new(), Vec::new());
        for k in 0..=32 {
            let a = std::f64::consts::TAU * k as f64 / 32.0;
            cr0.push([40.0 * a.cos(), 40.0 * a.sin(), 0.0]);
            cr1.push([30.0 * a.cos(), 30.0 * a.sin(), 20.0]);
        }
        cone_edges.push(cr0);
        cone_edges.push(cr1);
        let cface = build_inset_face("cone/band".into(), &cone_edges, Some([40.0, 0.0, 1.0]), [0.7, 0.0, 0.7])
            .expect("cone band detected");
        let csecs = face_inset_sections(&cface, 5.0);
        assert_eq!(csecs.len(), 2);
        assert!((csecs[0].z - 5.0).abs() < 0.1 && (csecs[1].z - 15.0).abs() < 0.1);
        assert!((csecs[0].shape.unwrap().size[0] - 37.5).abs() < 0.2);
        assert!((csecs[1].shape.unwrap().size[0] - 32.5).abs() < 0.2);
    }

    #[test]
    fn inset_commit_focuses_new_area_for_immediate_followup_insets() {
        use crate::api::{
            GizmoMode, PartAction, PlateMode, PlatePart, PointerButton, ShellAction, SketchSpline,
            Tool, ViewportInput, ViewportInputKind, Workspace,
        };
        use crate::model::ElementId;
        use crate::tools::{picks, sketch};
        use makepad_widgets_core::{dvec2, Cx, Rect};
        use std::sync::Arc;

        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
        state.apply_core(&ShellAction::SetTool(Tool::Select));
        state.ui.gizmo = GizmoMode::Shape;
        state.scene_state.select_only(ElementId(1));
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

        // Helper simulating App::dispatch applying all ShellActions + PickAction::Clear + StageAction::Gizmo.
        let dispatch_actions = |cx: &mut Cx, state: &mut AppState, actions: &makepad_widgets_core::Actions| {
            for a in actions {
                if let Some(sa) = a.downcast_ref::<ShellAction>() {
                    state.apply_core(sa);
                    crate::tools::apply(cx, state, sa);
                } else if let Some(picks::PickAction::Clear) = a.downcast_ref::<picks::PickAction>() {
                    state.picks.list = Default::default();
                } else if let Some(crate::ui::stage::StageAction::Gizmo(g)) =
                    a.downcast_ref::<crate::ui::stage::StageAction>()
                {
                    state.ui.gizmo = *g;
                }
            }
        };

        // 1. Planar face inset committed via LMB click: keeps newly created inset area focused
        //    after dispatching ShellActions, swallows the commit click until PointerUp, and lets
        //    an immediate follow-up `I` inset the newly created area even before async rebuild!
        assert!(sketch::start_face_inset_op(&mut cx, &state));
        assert!(sketch::face_inset_push_char(&mut cx, '3'));
        let click_input = ViewportInput {
            rect: Rect { pos: dvec2(0.0, 0.0), size: dvec2(800.0, 600.0) },
            kind: ViewportInputKind::PointerDown {
                button: PointerButton::Primary,
                pos: dvec2(400.0, 300.0),
                mods: Default::default(),
                tap_count: 1,
            },
            hit: None,
        };
        let actions1 = cx.capture_actions(|cx| {
            let resp = sketch::handle(cx, &click_input, &state, crate::api::PaneId::PLATE_ZERO);
            assert!(resp.is_some_and(|r| r.consumed));
        });
        assert!(sketch::handle_busy(), "commit click must stay busy until PointerUp so handles do not re-pick");
        let up_input = ViewportInput {
            kind: ViewportInputKind::PointerUp {
                button: PointerButton::Primary,
                pos: dvec2(400.0, 300.0),
                mods: Default::default(),
            },
            ..click_input
        };
        let _ = sketch::handle(&mut cx, &up_input, &state, crate::api::PaneId::PLATE_ZERO);
        assert!(!sketch::handle_busy(), "PointerUp releases modal click swallow");

        assert!(
            actions1.iter().any(|a| matches!(a.downcast_ref::<ShellAction>(), Some(ShellAction::SelectSet(v)) if v.is_empty())),
            "commit must emit SelectSet([]) instead of ClearSelection so sketch focus survives"
        );
        assert!(
            !actions1.iter().any(|a| matches!(a.downcast_ref::<ShellAction>(), Some(ShellAction::ClearSelection))),
            "commit must not emit ClearSelection which clears sketch selection"
        );
        dispatch_actions(&mut cx, &mut state, &actions1);
        assert!(state.scene_state.selection.is_empty(), "3D part selection cleared");
        assert!(state.picks.list.is_empty(), "3D face pick cleared");
        assert_eq!(sketch::draft().selected, vec![("sketch1".into(), "spline1".into())]);
        assert_eq!(sketch::draft().fills, vec![("sketch1".into(), "spline1".into())]);
        assert!(sketch::can_inset_selection(&state), "newly created inset area is immediately insettable before rebuild");

        // Trigger immediate follow-up inset (by 2 mm) BEFORE `state.plate.sketches` even receives spline1.
        assert!(sketch::start_face_inset_op(&mut cx, &state));
        assert!(sketch::face_inset_push_char(&mut cx, '2'));
        let actions2 = cx.capture_actions(|cx| {
            assert!(sketch::commit_face_inset_op(cx, &state));
        });
        dispatch_actions(&mut cx, &mut state, &actions2);
        let sec2 = actions2
            .iter()
            .find_map(|a| match a.downcast_ref::<PartAction>() {
                Some(PartAction::SketchAdd { section, .. }) => Some(section.clone()),
                _ => None,
            })
            .expect("follow-up inset emits SketchAdd");
        let min_x2 = sec2.points.iter().map(|p| p[0]).fold(f64::MAX, f64::min);
        let max_x2 = sec2.points.iter().map(|p| p[0]).fold(f64::MIN, f64::max);
        assert!(
            (min_x2 - 5.0).abs() < 1e-3 && (max_x2 - 35.0).abs() < 1e-3,
            "follow-up inset must step inward from 3 mm to 5 mm (got min_x={min_x2}, max_x={max_x2})"
        );
        assert_eq!(sketch::draft().selected, vec![("sketch1".into(), "spline2".into())]);

        // 2. Annular planar face inset (outer r=40, inner r=20 -> inset 3 -> r=37 & r=23):
        //    immediate follow-up inset by 2 mm must shrink outer to 35 AND expand inner to 25!
        sketch::clear_selection(&mut cx);
        state.ui.gizmo = GizmoMode::Shape;
        let mut ring_edges = Vec::new();
        for k in 0..32 {
            let a = std::f64::consts::TAU * k as f64 / 32.0;
            let b = std::f64::consts::TAU * (k + 1) as f64 / 32.0;
            ring_edges.push(vec![[40.0 * a.cos(), 40.0 * a.sin(), 20.0], [40.0 * b.cos(), 40.0 * b.sin(), 20.0]]);
            ring_edges.push(vec![[20.0 * a.cos(), 20.0 * a.sin(), 20.0], [20.0 * b.cos(), 20.0 * b.sin(), 20.0]]);
        }
        state.picks.list = Arc::new(vec![picks::PickView {
            id: "f_ring".into(),
            kind: "face".into(),
            label: "ring.top".into(),
            object: "box1/box1".into(),
            at: Some(([30.0, 0.0, 20.0], [0.0, 0.0, 1.0])),
            bounds: None,
            outline: Arc::new(ring_edges),
            surface: None,
            tint: Vec::new(),
        }]);
        assert!(sketch::start_face_inset_op(&mut cx, &state));
        assert!(sketch::face_inset_push_char(&mut cx, '3'));
        let r_acts1 = cx.capture_actions(|cx| {
            assert!(sketch::commit_face_inset_op(cx, &state));
        });
        dispatch_actions(&mut cx, &mut state, &r_acts1);
        // Simulate worker rebuild populating the 2 annular curves into `state.plate.sketches`.
        let many1 = r_acts1
            .iter()
            .find_map(|a| match a.downcast_ref::<PartAction>() {
                Some(PartAction::SketchAddMany { instance, sections }) => Some((instance.clone(), sections.clone())),
                _ => None,
            })
            .expect("first annular inset emits SketchAddMany");
        state.plate.sketches = many1
            .1
            .into_iter()
            .zip(sketch::draft().selected.iter())
            .map(|(sec, (inst, name))| SketchSpline {
                instance: inst.clone(),
                name: name.clone(),
                points: sec.points,
                z: sec.z,
                smooth: sec.smooth,
                closed: sec.closed,
                handles: sec.handles,
                shape: sec.shape,
                text: sec.text,
                plane: sec.plane,
                project: None,
            })
            .collect();
        assert!(sketch::start_face_inset_op(&mut cx, &state));
        assert!(sketch::face_inset_push_char(&mut cx, '2'));
        let r_acts2 = cx.capture_actions(|cx| {
            assert!(sketch::commit_face_inset_op(cx, &state));
        });
        let many2 = r_acts2
            .iter()
            .find_map(|a| match a.downcast_ref::<PartAction>() {
                Some(PartAction::SketchAddMany { sections, .. }) => Some(sections.clone()),
                _ => None,
            })
            .expect("follow-up annular inset emits SketchAddMany");
        assert_eq!(many2.len(), 2);
        let r_out = many2[0].shape.expect("outer circle").size[0];
        let r_in = many2[1].shape.expect("inner circle").size[0];
        assert!(
            (r_out - 35.0).abs() < 0.25 && (r_in - 25.0).abs() < 0.25,
            "annular follow-up inset must narrow the band (outer=35, inner=25), got outer={r_out}, inner={r_in}"
        );

        // 3. Cylindrical wall inset (x in [0, 60], r=40 -> inset 10 -> x=10 & x=50):
        //    immediate follow-up inset by 5 mm must slide rings axially inward to x=15 & x=45!
        sketch::clear_selection(&mut cx);
        state.plate.sketches.clear();
        state.ui.gizmo = GizmoMode::Shape;
        let (mut rim0, mut rim1) = (Vec::new(), Vec::new());
        for k in 0..=32 {
            let a = std::f64::consts::TAU * k as f64 / 32.0;
            rim0.push([0.0, 40.0 * a.cos(), 40.0 * a.sin()]);
            rim1.push([60.0, 40.0 * a.cos(), 40.0 * a.sin()]);
        }
        state.picks.list = Arc::new(vec![picks::PickView {
            id: "f_cyl".into(),
            kind: "face".into(),
            label: "cyl.wall".into(),
            object: "box1/box1".into(),
            at: Some(([5.0, 40.0, 0.0], [0.0, 1.0, 0.0])),
            bounds: None,
            outline: Arc::new(vec![rim0, rim1]),
            surface: None,
            tint: Vec::new(),
        }]);
        assert!(sketch::start_face_inset_op(&mut cx, &state));
        assert!(sketch::face_inset_push_char(&mut cx, '1'));
        assert!(sketch::face_inset_push_char(&mut cx, '0'));
        let c_acts1 = cx.capture_actions(|cx| {
            assert!(sketch::commit_face_inset_op(cx, &state));
        });
        dispatch_actions(&mut cx, &mut state, &c_acts1);
        assert!(sketch::start_face_inset_op(&mut cx, &state));
        assert!(sketch::face_inset_push_char(&mut cx, '5'));
        let c_acts2 = cx.capture_actions(|cx| {
            assert!(sketch::commit_face_inset_op(cx, &state));
        });
        let cyl2 = c_acts2
            .iter()
            .find_map(|a| match a.downcast_ref::<PartAction>() {
                Some(PartAction::SketchAddMany { sections, .. }) => Some(sections.clone()),
                _ => None,
            })
            .expect("follow-up cylinder band inset emits two coaxial rings");
        assert_eq!(cyl2.len(), 2);
        let x0 = cyl2[0].plane.unwrap().to_plate([0.0, 0.0], cyl2[0].z)[0];
        let x1 = cyl2[1].plane.unwrap().to_plate([0.0, 0.0], cyl2[1].z)[0];
        let (x_lo, x_hi) = (x0.min(x1), x0.max(x1));
        assert!(
            (x_lo - 15.0).abs() < 0.25 && (x_hi - 45.0).abs() < 0.25,
            "cylinder wall follow-up inset must step inward to x=15..45, got {x_lo}..{x_hi}"
        );
        assert!((cyl2[0].shape.unwrap().size[0] - 40.0).abs() < 0.25, "cylinder ring radius preserved");
        sketch::clear_selection(&mut cx);
    }

    #[test]
    fn inset_commit_shows_extrusion_gizmo_immediately_for_rapid_extrude_loop() {
        use crate::api::{
            GizmoHandles, GizmoMode, PartAction, PlateMode, PlatePart, PointerButton, ShellAction,
            SketchSpline, Tool, ViewportInput, ViewportInputKind, Workspace,
        };
        use crate::model::ElementId;
        use crate::tools::{picks, sketch};
        use makepad_widgets_core::{dvec2, vec3, Cx, Rect};
        use std::sync::Arc;

        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut state = AppState::default();
        state.ui.enter(Workspace::Design);
        state.apply_core(&ShellAction::SetPlateMode(PlateMode::Design));
        state.apply_core(&ShellAction::SetTool(Tool::Select));
        state.ui.gizmo = GizmoMode::Shape;
        state.ui.gizmo_handles = GizmoHandles::default(); // default: Move ON, Extrude OFF
        let pane = crate::api::PaneId::PLATE_ZERO;
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(900.0, 640.0) };
        let cam = state.view.camera_mut(pane);
        cam.target = vec3(0.02, 0.01, 0.02);
        cam.eye = vec3(0.11, -0.09, 0.11);
        cam.up = vec3(0.0, 0.0, 1.0);

        let box_el = ElementId(7);
        state.plate.parts.push(PlatePart {
            object: "box1/box1".into(),
            script: "box1".into(),
            name: "box1".into(),
            element: Some(box_el),
            min_mm: [0.0, 0.0, 0.0],
            max_mm: [40.0, 20.0, 20.0],
            model_from_printer: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
            ],
            ..Default::default()
        });
        state.scene_state.select_only(box_el);
        state.picks.list = Arc::new(vec![picks::PickView {
            id: "f_top".into(),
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

        let dispatch = |cx: &mut Cx, state: &mut AppState, actions: &makepad_widgets_core::Actions| {
            for a in actions {
                if let Some(sa) = a.downcast_ref::<ShellAction>() {
                    state.apply_core(sa);
                    crate::tools::apply(cx, state, sa);
                } else if let Some(picks::PickAction::Clear) = a.downcast_ref::<picks::PickAction>() {
                    state.picks.list = Default::default();
                } else if let Some(crate::ui::stage::StageAction::Gizmo(g)) =
                    a.downcast_ref::<crate::ui::stage::StageAction>()
                {
                    state.ui.gizmo = *g;
                }
            }
        };

        // 1. Commit a 3 mm inset on the box top face.
        assert!(sketch::start_face_inset_op(&mut cx, &state));
        assert!(sketch::face_inset_push_char(&mut cx, '3'));
        let acts = cx.capture_actions(|cx| {
            assert!(sketch::commit_face_inset_op(cx, &state));
        });
        dispatch(&mut cx, &mut state, &acts);

        // 2. Extrusion gizmo MUST be immediately visible even BEFORE async rebuild populates
        //    `state.plate.sketches` and while default `gizmo_handles.extrude == false`!
        let d_pre = sketch::draft();
        assert!(d_pre.inset_extrude_focus, "inset commit arms automatic extrusion gizmo focus");
        assert!(!state.ui.gizmo_handles.extrude, "default gizmo handles still keep extrude off");
        assert!(
            sketch::lift_arrow_shown(&state, rect, pane, &d_pre).is_some(),
            "extrusion gizmo arrow must show immediately on newly created inset surface before rebuild"
        );

        // 3. Simulate async rebuild landing `spline1` into `state.plate.sketches` + SceneUpdated.
        let added = acts
            .iter()
            .find_map(|a| match a.downcast_ref::<PartAction>() {
                Some(PartAction::SketchAdd { instance, section }) => Some((instance.clone(), section.clone())),
                _ => None,
            })
            .expect("SketchAdd emitted");
        state.plate.sketches.push(SketchSpline {
            instance: added.0,
            name: "spline1".into(),
            points: added.1.points,
            z: added.1.z,
            smooth: added.1.smooth,
            closed: added.1.closed,
            handles: added.1.handles,
            shape: added.1.shape,
            text: added.1.text,
            plane: added.1.plane,
            project: None,
        });
        crate::tools::apply(
            &mut cx,
            &mut state,
            &ShellAction::SceneUpdated {
                scene: Arc::new(crate::model::Scene::empty()),
                frame: false,
            },
        );
        let d_post = sketch::draft();
        assert!(d_post.pending_inset_splines.is_empty(), "SceneUpdated prunes landed pending inset spline");
        let (foot, tip, _) = sketch::lift_arrow_shown(&state, rect, pane, &d_post)
            .expect("extrusion gizmo stays visible after rebuild");
        let shaft_mid = foot + (tip - foot) * 0.65;
        assert!(
            matches!(sketch::hover_at(&state, rect, pane, shaft_mid, &d_post), Some(sketch::HoverWidget::Height { fresh: true, .. })),
            "hovering extrusion arrow shaft recognizes fresh extrude handle"
        );

        // 4. Dragging the extrusion arrow upward emits `PartAction::SketchSurfaceExtrude` on box1/box1.
        let up_dir = (tip - foot) / (tip - foot).length().max(1e-6);
        let drag_to = tip + up_dir * 60.0;
        let down = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerDown { button: PointerButton::Primary, pos: tip, mods: Default::default(), tap_count: 1 },
            hit: None,
        };
        let mv = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerMove { pos: drag_to, delta: drag_to - tip, buttons: 1, mods: Default::default() },
            hit: None,
        };
        let up = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerUp { button: PointerButton::Primary, pos: drag_to, mods: Default::default() },
            hit: None,
        };
        let drag_acts = cx.capture_actions(|cx| {
            assert!(sketch::handle(cx, &down, &state, pane).is_some());
            assert!(sketch::handle(cx, &mv, &state, pane).is_some());
            assert!(sketch::handle(cx, &up, &state, pane).is_some());
        });
        assert!(
            drag_acts.iter().any(|a| matches!(
                a.downcast_ref::<PartAction>(),
                Some(PartAction::SketchSurfaceExtrude { target, height, .. }) if target == "box1/box1" && *height > 1.0
            )),
            "dragging inset extrusion arrow must emit SketchSurfaceExtrude on host box: {drag_acts:?}"
        );
        assert!(!sketch::draft().inset_extrude_focus, "committing extrusion clears inset extrude focus");
        sketch::clear_selection(&mut cx);
    }
}
