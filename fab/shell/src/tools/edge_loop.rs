//! Box-modeling edge loop cut (`Ctrl+R`): hover detection, opposite-edge matching, and live
//! 3D ghost loop preview for extruded, lofted, and wall sketch structures.
//!
//! Hovering near a vertical/side edge ghosts evenly spaced horizontal cross-section loops around
//! the structure; hovering near a horizontal perimeter edge ghosts evenly spaced vertical loops
//! wrapping across opposite quad faces (or along the hovered wall on non-quad shapes). Scrolling
//! the mouse wheel adjusts the cut count live, and clicking MMB (or LMB / Enter) executes the cut
//! via [`PartAction::SketchEdgeLoopCut`].

use crate::api::{
    AppState, EdgeLoopAxis, PaneId, ShapeKind, SketchMake, SketchPlane, SketchSpline,
};
use crate::tools::sketch::{
    curve_with_handles, screen_3d, vertex_handle_at, vertex_tangents,
};
use makepad_widgets_core::{dvec2, DVec2, Rect};

/// Maximum number of evenly spaced cuts in a single edge-loop operation.
pub const MAX_CUTS: usize = 24;

/// Interactive Edge Loop mode state (`Ctrl+R`), stored on `SketchDraft`.
#[derive(Clone, Debug, PartialEq)]
pub struct EdgeLoopOp {
    /// Number of evenly spaced edge loops to cut (`1..=MAX_CUTS`).
    pub cuts: usize,
    /// Currently hovered cut target (`None` when pointer is away from eligible solids).
    pub hover: Option<EdgeLoopTarget>,
    /// Last known pointer position in viewport coordinates (used to immediately refresh hover).
    pub pointer: Option<DVec2>,
    /// Trackpad scroll accumulator so continuous two-finger scroll steps cut count smoothly.
    pub scroll_accum: f64,
}

impl Default for EdgeLoopOp {
    fn default() -> Self {
        Self {
            cuts: 1,
            hover: None,
            pointer: None,
            scroll_accum: 0.0,
        }
    }
}

/// Resolved edge-loop cut target under the pointer.
#[derive(Clone, Debug, PartialEq)]
pub struct EdgeLoopTarget {
    pub instance: String,
    pub solid: String,
    pub axis: EdgeLoopAxis,
    /// Anchor point on the hovered edge (plate 3D mm) for placing the HUD readout.
    pub anchor_3d: [f64; 3],
}

/// One ghosted 3D loop polyline to draw in the viewport overlay.
#[derive(Clone, Debug)]
pub struct GhostLoop {
    pub points_3d: Vec<[f64; 3]>,
    pub closed: bool,
    /// Corner / cut vertices along this ghosted loop (drawn as crisp dots).
    pub vertices_3d: Vec<[f64; 3]>,
}

/// Full evaluated ghost preview ready for `overlay.rs`.
#[derive(Clone, Debug)]
pub struct EdgeLoopGhost {
    pub target: EdgeLoopTarget,
    pub cuts: usize,
    pub loops: Vec<GhostLoop>,
    /// The parent edge being bisected (highlighted subtly to orient the user).
    pub hovered_edge: Option<([f64; 3], [f64; 3])>,
}

#[derive(Clone, Debug)]
struct SectionRing {
    points: Vec<[f64; 2]>,
    handles: Vec<[f64; 2]>,
    smooth: bool,
    closed: bool,
    z: f64,
    plane: Option<SketchPlane>,
    is_circle: bool,
}

impl SectionRing {
    fn from_spline(s: &SketchSpline) -> Self {
        let is_circle = s.shape.is_some_and(|sh| sh.kind == ShapeKind::Circle);
        Self {
            points: s.points.clone(),
            handles: s.handles.clone(),
            smooth: s.smooth,
            closed: s.closed,
            z: s.z,
            plane: s.plane,
            is_circle,
        }
    }

    fn point_3d(&self, p: [f64; 2]) -> [f64; 3] {
        match self.plane {
            Some(pl) => pl.to_plate(p, self.z),
            None => [p[0], p[1], self.z],
        }
    }

    fn has_curves(&self) -> bool {
        let n = self.points.len();
        n >= 3
            && (self.smooth
                || self.handles.iter().any(|h| h[1] > 1e-6 || h[0].abs() > 1e-4))
    }

    fn eval_seg(&self, seg: usize, t: f64) -> [f64; 2] {
        let n = self.points.len();
        let i1 = (seg + 1) % n;
        let p1 = self.points[seg];
        let p2 = self.points[i1];
        if !self.has_curves() {
            return [p1[0] + (p2[0] - p1[0]) * t, p1[1] + (p2[1] - p1[1]) * t];
        }
        let h1 = vertex_handle_at(&self.handles, self.smooth, seg);
        let h2 = vertex_handle_at(&self.handles, self.smooth, i1);
        if h1[0].abs() < 1e-4 && h1[1] < 1e-4 && h2[0].abs() < 1e-4 && h2[1] < 1e-4 {
            return [p1[0] + (p2[0] - p1[0]) * t, p1[1] + (p2[1] - p1[1]) * t];
        }
        let m1 = vertex_tangents(&self.points, &self.handles, self.smooth, self.closed, seg).1;
        let m2 = vertex_tangents(&self.points, &self.handles, self.smooth, self.closed, i1).0;
        let b1 = [p1[0] + m1[0] / 3.0, p1[1] + m1[1] / 3.0];
        let b2 = [p2[0] - m2[0] / 3.0, p2[1] - m2[1] / 3.0];
        let u = 1.0 - t;
        let (u2, t2) = (u * u, t * t);
        let (w0, w1, w2, w3) = (u2 * u, 3.0 * u2 * t, 3.0 * u * t2, t2 * t);
        [
            w0 * p1[0] + w1 * b1[0] + w2 * b2[0] + w3 * p2[0],
            w0 * p1[1] + w1 * b1[1] + w2 * b2[1] + w3 * p2[1],
        ]
    }
}

#[derive(Clone, Debug)]
struct SolidCage {
    instance: String,
    solid: String,
    sections: Vec<SectionRing>,
    /// When backed by a single-profile `Extrude` / `ExtrudeRegion` / `Wall`, exact `(taper, twist, height, centre)`
    /// so horizontal ghost cuts match `apply_edge_loop_cut`'s twisted cross-sections identically.
    extrude: Option<([f64; 2], f64, f64, [f64; 2])>,
    /// Whether vertical perimeter cuts are supported on this cage.
    allow_vertical: bool,
}

fn centre_2d(pts: &[[f64; 2]]) -> [f64; 2] {
    let (lo, hi) = pts.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
        ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])])
    });
    [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5]
}

fn transform_xy(pts: &[[f64; 2]], c: [f64; 2], taper: [f64; 2], twist_deg: f64) -> Vec<[f64; 2]> {
    let (sn, cs) = twist_deg.to_radians().sin_cos();
    pts.iter()
        .map(|p| {
            let dx = (p[0] - c[0]) * taper[0];
            let dy = (p[1] - c[1]) * taper[1];
            [c[0] + dx * cs - dy * sn, c[1] + dx * sn + dy * cs]
        })
        .collect()
}

fn align_ring_to_ref(ref_3d: &[[f64; 3]], sec: &SectionRing) -> SectionRing {
    let n = ref_3d.len();
    if n < 2 || sec.points.len() != n || !sec.closed {
        return sec.clone();
    }
    let cur_3d: Vec<[f64; 3]> = sec.points.iter().map(|&p| sec.point_3d(p)).collect();
    let d2 = |a: [f64; 3], b: [f64; 3]| (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2);
    let mut best = (0usize, false, f64::MAX);
    for rev in [false, true] {
        for shift in 0..n {
            let cost: f64 = (0..n)
                .map(|i| {
                    let j = if rev { (shift + n - i) % n } else { (shift + i) % n };
                    d2(ref_3d[i], cur_3d[j])
                })
                .sum();
            if cost < best.2 {
                best = (shift, rev, cost);
            }
        }
    }
    let (shift, rev, _) = best;
    if shift == 0 && !rev {
        return sec.clone();
    }
    let points: Vec<[f64; 2]> = (0..n)
        .map(|i| {
            let j = if rev { (shift + n - i) % n } else { (shift + i) % n };
            sec.points[j]
        })
        .collect();
    let handles: Vec<[f64; 2]> = if sec.handles.len() == n {
        (0..n)
            .map(|i| {
                let j = if rev { (shift + n - i) % n } else { (shift + i) % n };
                sec.handles[j]
            })
            .collect()
    } else {
        Vec::new()
    };
    SectionRing { points, handles, ..sec.clone() }
}

fn is_solid_visible(state: &AppState, inst: &str, solid: &str) -> bool {
    let obj = format!("{inst}/{solid}");
    if let Some(p) = state.plate.parts.iter().find(|p| p.object == obj) {
        if let Some(el) = p.element {
            if state.scene_state.hidden.contains(&el) {
                return false;
            }
            if let Some(iso) = &state.scene_state.isolated {
                return iso.contains(&el);
            }
        }
    }
    true
}

fn find_spline<'a>(state: &'a AppState, inst: &str, name: &str) -> Option<&'a SketchSpline> {
    state.plate.sketches.iter().find(|s| s.instance == inst && s.name == name)
}

fn build_cage(state: &AppState, inst: &str, solid: &str, make: &SketchMake) -> Option<SolidCage> {
    if !is_solid_visible(state, inst, solid) {
        return None;
    }
    match make {
        SketchMake::Extrude { of, height, taper, twist, .. } => {
            let base = find_spline(state, inst, of)?;
            if base.text.is_some() || base.points.len() < 3 || height.abs() < 0.05 {
                return None;
            }
            let c = centre_2d(&base.points);
            let s0 = SectionRing::from_spline(base);
            let top_pts = transform_xy(&base.points, c, *taper, *twist);
            let s1 = SectionRing {
                points: top_pts,
                z: base.z + *height,
                ..s0.clone()
            };
            let is_rounded_rect = base
                .shape
                .is_some_and(|sh| sh.kind == ShapeKind::Rect && sh.corner > 1e-6);
            let allow_vertical = !s0.is_circle && !is_rounded_rect;
            Some(SolidCage {
                instance: inst.to_string(),
                solid: solid.to_string(),
                sections: vec![s0, s1],
                extrude: Some((*taper, *twist, *height, c)),
                allow_vertical,
            })
        }
        SketchMake::ExtrudeRegion { z, outer, holes, height, taper, twist, .. } => {
            if !holes.is_empty() || outer.len() < 3 || height.abs() < 0.05 {
                return None;
            }
            let c = centre_2d(outer);
            let s0 = SectionRing {
                points: outer.clone(),
                handles: Vec::new(),
                smooth: false,
                closed: true,
                z: *z,
                plane: None,
                is_circle: false,
            };
            let s1 = SectionRing {
                points: transform_xy(outer, c, *taper, *twist),
                z: *z + *height,
                ..s0.clone()
            };
            Some(SolidCage {
                instance: inst.to_string(),
                solid: solid.to_string(),
                sections: vec![s0, s1],
                extrude: Some((*taper, *twist, *height, c)),
                allow_vertical: outer.len() <= 24,
            })
        }
        SketchMake::Wall { of, height, taper, .. } => {
            let base = find_spline(state, inst, of)?;
            if base.text.is_some() || base.points.len() < 2 || height.abs() < 0.05 {
                return None;
            }
            let c = centre_2d(&base.points);
            let s0 = SectionRing::from_spline(base);
            let s1 = SectionRing {
                points: transform_xy(&base.points, c, *taper, 0.0),
                z: base.z + *height,
                ..s0.clone()
            };
            Some(SolidCage {
                instance: inst.to_string(),
                solid: solid.to_string(),
                sections: vec![s0, s1],
                extrude: Some((*taper, 0.0, *height, c)),
                allow_vertical: !base.shape.is_some_and(|sh| sh.kind == ShapeKind::Circle),
            })
        }
        SketchMake::Loft { of, .. } => {
            if of.len() < 2 {
                return None;
            }
            let raw: Vec<SectionRing> = of
                .iter()
                .map(|nm| find_spline(state, inst, nm).map(SectionRing::from_spline))
                .collect::<Option<Vec<_>>>()?;
            if raw.iter().any(|s| s.points.len() < 2) {
                return None;
            }
            let n0 = raw[0].points.len();
            let same_len = raw.iter().all(|s| s.points.len() == n0);
            let ref_3d: Vec<[f64; 3]> = raw[0].points.iter().map(|&p| raw[0].point_3d(p)).collect();
            let sections: Vec<SectionRing> = raw
                .into_iter()
                .enumerate()
                .map(|(i, s)| if i == 0 || !same_len { s } else { align_ring_to_ref(&ref_3d, &s) })
                .collect();
            let allow_vertical = same_len && !sections[0].is_circle;
            Some(SolidCage {
                instance: inst.to_string(),
                solid: solid.to_string(),
                sections,
                extrude: None,
                allow_vertical,
            })
        }
        _ => None,
    }
}

/// Find the geometrically opposite anti-parallel edge of `edge` across a closed polygon/quad ring
/// (works on 4-sided boxes AND repeatedly subdivided boxes).
pub fn find_opposite_edge(sec_pts: &[[f64; 2]], closed: bool, edge: usize) -> Option<usize> {
    let n = sec_pts.len();
    if !closed || n < 4 || edge >= n {
        return None;
    }
    let area2: f64 = (0..n)
        .map(|i| {
            let a = sec_pts[i];
            let b = sec_pts[(i + 1) % n];
            a[0] * b[1] - b[0] * a[1]
        })
        .sum();
    let ccw = if area2 >= 0.0 { 1.0 } else { -1.0 };

    let a = sec_pts[edge];
    let b = sec_pts[(edge + 1) % n];
    let e_vec = [b[0] - a[0], b[1] - a[1]];
    let e_len = e_vec[0].hypot(e_vec[1]);
    if e_len < 1e-6 {
        return None;
    }
    let dir = [e_vec[0] / e_len, e_vec[1] / e_len];
    // Inward unit normal: left of edge for CCW, right of edge for CW.
    let n_in = [-dir[1] * ccw, dir[0] * ccw];
    let mid = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];

    let mut best: Option<(usize, f64)> = None;
    for j in 0..n {
        if j == edge {
            continue;
        }
        let c = sec_pts[j];
        let d = sec_pts[(j + 1) % n];
        let v2 = [d[0] - c[0], d[1] - c[1]];
        let l2 = v2[0].hypot(v2[1]);
        if l2 < 1e-6 {
            continue;
        }
        let dir2 = [v2[0] / l2, v2[1] / l2];
        // Require opposite orientation (parallel opposite wall of a box/quad).
        if dir[0] * dir2[0] + dir[1] * dir2[1] > -0.92 {
            continue;
        }
        // Ray-segment intersection: mid + t * n_in = c + u * v2
        let denom = n_in[0] * (-v2[1]) - n_in[1] * (-v2[0]);
        if denom.abs() < 1e-9 {
            continue;
        }
        let rhs = [c[0] - mid[0], c[1] - mid[1]];
        let t = (rhs[0] * (-v2[1]) - rhs[1] * (-v2[0])) / denom;
        let u = (n_in[0] * rhs[1] - n_in[1] * rhs[0]) / denom;
        if t > 1e-4 && u > 0.02 && u < 0.98 && best.is_none_or(|b| t < b.1) {
            best = Some((j, t));
        }
    }
    best.map(|(j, _)| j)
}

fn seg_dist_2d(p: DVec2, a: DVec2, b: DVec2) -> (f64, f64) {
    let ab = b - a;
    let l2 = ab.x * ab.x + ab.y * ab.y;
    let t = if l2 < 1e-9 {
        0.0
    } else {
        (((p.x - a.x) * ab.x + (p.y - a.y) * ab.y) / l2).clamp(0.0, 1.0)
    };
    let q = dvec2(a.x + ab.x * t, a.y + ab.y * t);
    ((p - q).length(), t)
}

fn point_in_quad_2d(p: DVec2, q: [DVec2; 4]) -> bool {
    let mut pos_s = false;
    let mut neg_s = false;
    for i in 0..4 {
        let a = q[i];
        let b = q[(i + 1) % 4];
        let cross = (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
        if cross > 1e-5 {
            pos_s = true;
        } else if cross < -1e-5 {
            neg_s = true;
        }
        if pos_s && neg_s {
            return false;
        }
    }
    true
}

fn lerp3(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// Find the closest eligible edge-loop cut target under screen point `pos`.
///
/// Hovering near a vertical side edge selects a **Horizontal** ring cut across that span;
/// hovering near a horizontal perimeter edge selects a **Vertical** longitudinal cut (including
/// its opposite quad edge when one exists). Inside a wide side face, whichever edge orientation is
/// closer to the cursor wins — matching classic box-modeling loop-cut feel.
pub fn hit_test(
    state: &AppState,
    rect: Rect,
    pane: PaneId,
    pos: DVec2,
    hit_object: Option<&str>,
) -> Option<EdgeLoopTarget> {
    const EDGE_REACH: f64 = 26.0;
    let mut best: Option<(EdgeLoopTarget, f64, bool)> = None;

    for (inst, solid, make) in &state.plate.sketch_solids {
        let Some(cage) = build_cage(state, inst, solid, make) else { continue };
        let matches_hit = hit_object.is_some_and(|h| h == format!("{inst}/{solid}"));

        // Pre-project each section's vertices.
        let m = cage.sections.len();
        let proj: Vec<Vec<Option<DVec2>>> = cage
            .sections
            .iter()
            .map(|sec| {
                sec.points
                    .iter()
                    .map(|&p| screen_3d(state, rect, pane, sec.point_3d(p)))
                    .collect()
            })
            .collect();

        let mut consider = |axis: EdgeLoopAxis, dist: f64, anchor_3d: [f64; 3]| {
            let better = match &best {
                None => true,
                Some((_, bd, b_hit)) => {
                    // Prefer the solid directly under the 3D hit ray when both are within reach.
                    if matches_hit && !*b_hit {
                        true
                    } else if !matches_hit && *b_hit {
                        false
                    } else {
                        dist < *bd
                    }
                }
            };
            if better {
                best = Some((
                    EdgeLoopTarget {
                        instance: cage.instance.clone(),
                        solid: cage.solid.clone(),
                        axis,
                        anchor_3d,
                    },
                    dist,
                    matches_hit,
                ));
            }
        };

        // 1. Test vertical/side edges between consecutive sections -> Horizontal loop cut in `span`.
        for span in 0..(m - 1) {
            let sa = &cage.sections[span];
            let sb = &cage.sections[span + 1];
            let n_verts = sa.points.len().min(sb.points.len());
            if sa.points.len() == sb.points.len() && n_verts >= 2 {
                // For dense circles/splines, test all generator edges (or every 1..2 step) cleanly.
                let step = if sa.is_circle && n_verts > 12 { (n_verts / 8).max(1) } else { 1 };
                for j in (0..n_verts).step_by(step) {
                    let (Some(a_sc), Some(b_sc)) = (proj[span][j], proj[span + 1][j]) else { continue };
                    let (d, t) = seg_dist_2d(pos, a_sc, b_sc);
                    if d <= EDGE_REACH {
                        let pa = sa.point_3d(sa.points[j]);
                        let pb = sb.point_3d(sb.points[j]);
                        consider(EdgeLoopAxis::Horizontal { span }, d, lerp3(pa, pb, t));
                    }
                }
                // Inside any quad side wall, let proximity to vertical vs horizontal edges pick
                // cleanly even when hovering the interior of a large face.
                let seg_count = if sa.closed { n_verts } else { n_verts - 1 };
                for j in 0..seg_count {
                    let j1 = (j + 1) % n_verts;
                    let (Some(a0), Some(b0), Some(b1), Some(a1)) =
                        (proj[span][j], proj[span][j1], proj[span + 1][j1], proj[span + 1][j])
                    else {
                        continue;
                    };
                    if point_in_quad_2d(pos, [a0, b0, b1, a1]) {
                        let (dv0, tv0) = seg_dist_2d(pos, a0, a1);
                        let (dv1, tv1) = seg_dist_2d(pos, b0, b1);
                        let (dv, v_anchor) = if dv0 <= dv1 {
                            (dv0, lerp3(sa.point_3d(sa.points[j]), sb.point_3d(sb.points[j]), tv0))
                        } else {
                            (dv1, lerp3(sa.point_3d(sa.points[j1]), sb.point_3d(sb.points[j1]), tv1))
                        };
                        let (dh0, th0) = seg_dist_2d(pos, a0, b0);
                        let (dh1, th1) = seg_dist_2d(pos, a1, b1);
                        let (dh, h_anchor) = if dh0 <= dh1 {
                            (dh0, sa.point_3d(sa.eval_seg(j, th0)))
                        } else {
                            (dh1, sb.point_3d(sb.eval_seg(j, th1)))
                        };
                        if !cage.allow_vertical || dv <= dh {
                            consider(EdgeLoopAxis::Horizontal { span }, dv * 0.9, v_anchor);
                        } else {
                            let opp = find_opposite_edge(&cage.sections[0].points, cage.sections[0].closed, j);
                            consider(EdgeLoopAxis::Vertical { edge: j, opp_edge: opp }, dh * 0.9, h_anchor);
                        }
                    }
                }
            } else {
                // Differing vertex counts across loft sections: sample 8 cardinal pairs for horizontal cut.
                let ca = curve_with_handles(&sa.points, &sa.handles, sa.smooth, sa.closed, 4);
                let cb = curve_with_handles(&sb.points, &sb.handles, sb.smooth, sb.closed, 4);
                if ca.len() >= 2 && cb.len() >= 2 {
                    for s_i in 0..8 {
                        let ia = s_i * (ca.len() - 1) / 7;
                        let ib = s_i * (cb.len() - 1) / 7;
                        let pa = sa.point_3d(ca[ia]);
                        let pb = sb.point_3d(cb[ib]);
                        let (Some(a_sc), Some(b_sc)) = (screen_3d(state, rect, pane, pa), screen_3d(state, rect, pane, pb)) else {
                            continue;
                        };
                        let (d, t) = seg_dist_2d(pos, a_sc, b_sc);
                        if d <= EDGE_REACH {
                            consider(EdgeLoopAxis::Horizontal { span }, d, lerp3(pa, pb, t));
                        }
                    }
                }
            }
        }

        // 2. Test horizontal perimeter edges on every section -> Vertical loop cut.
        if cage.allow_vertical {
            let n0 = cage.sections[0].points.len();
            let seg_count = if cage.sections[0].closed { n0 } else { n0.saturating_sub(1) };
            for (si, sec) in cage.sections.iter().enumerate() {
                for j in 0..seg_count {
                    let j1 = (j + 1) % n0;
                    if sec.has_curves() {
                        let mut min_d = f64::MAX;
                        let mut best_t = 0.5;
                        const STEPS: usize = 6;
                        for k in 0..STEPS {
                            let t0 = k as f64 / STEPS as f64;
                            let t1 = (k + 1) as f64 / STEPS as f64;
                            let Some(p0) = screen_3d(state, rect, pane, sec.point_3d(sec.eval_seg(j, t0))) else { continue };
                            let Some(p1) = screen_3d(state, rect, pane, sec.point_3d(sec.eval_seg(j, t1))) else { continue };
                            let (d, st) = seg_dist_2d(pos, p0, p1);
                            if d < min_d {
                                min_d = d;
                                best_t = t0 + (t1 - t0) * st;
                            }
                        }
                        if min_d <= EDGE_REACH {
                            let opp = find_opposite_edge(&cage.sections[0].points, cage.sections[0].closed, j);
                            let anchor = sec.point_3d(sec.eval_seg(j, best_t));
                            consider(EdgeLoopAxis::Vertical { edge: j, opp_edge: opp }, min_d, anchor);
                        }
                    } else {
                        let (Some(a_sc), Some(b_sc)) = (proj[si][j], proj[si][j1]) else { continue };
                        let (d, t) = seg_dist_2d(pos, a_sc, b_sc);
                        if d <= EDGE_REACH {
                            let opp = find_opposite_edge(&cage.sections[0].points, cage.sections[0].closed, j);
                            let anchor = sec.point_3d(sec.eval_seg(j, t));
                            consider(EdgeLoopAxis::Vertical { edge: j, opp_edge: opp }, d, anchor);
                        }
                    }
                }
            }
        }
    }

    best.map(|(t, _, _)| t)
}

/// Evaluate exact 3D ghost loop polylines for the currently hovered `EdgeLoopOp`.
pub fn ghost_preview(state: &AppState, op: &EdgeLoopOp) -> Option<EdgeLoopGhost> {
    let target = op.hover.as_ref()?;
    let (_, _, make) = state
        .plate
        .sketch_solids
        .iter()
        .find(|(i, n, _)| *i == target.instance && *n == target.solid)?;
    let cage = build_cage(state, &target.instance, &target.solid, make)?;
    let cuts = op.cuts.clamp(1, MAX_CUTS);

    match target.axis {
        EdgeLoopAxis::Horizontal { span } => {
            if span + 1 >= cage.sections.len() {
                return None;
            }
            let sa = &cage.sections[span];
            let sb = &cage.sections[span + 1];
            let mut loops = Vec::with_capacity(cuts);

            for k in 1..=cuts {
                let t = k as f64 / (cuts + 1) as f64;
                if let Some((taper, twist, height, c)) = cage.extrude {
                    let tp = [1.0 + (taper[0] - 1.0) * t, 1.0 + (taper[1] - 1.0) * t];
                    let pts_2d = transform_xy(&sa.points, c, tp, twist * t);
                    let ring = SectionRing {
                        points: pts_2d,
                        z: sa.z + height * t,
                        ..sa.clone()
                    };
                    let sampled = curve_with_handles(&ring.points, &ring.handles, ring.smooth, ring.closed, 12);
                    let points_3d: Vec<[f64; 3]> = sampled.iter().map(|&p| ring.point_3d(p)).collect();
                    let vertices_3d: Vec<[f64; 3]> = if ring.is_circle {
                        Vec::new()
                    } else {
                        ring.points.iter().map(|&p| ring.point_3d(p)).collect()
                    };
                    loops.push(GhostLoop { points_3d, closed: ring.closed, vertices_3d });
                } else if sa.points.len() == sb.points.len() && sa.plane == sb.plane {
                    let pts_2d: Vec<[f64; 2]> = sa
                        .points
                        .iter()
                        .zip(&sb.points)
                        .map(|(a, b)| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t])
                        .collect();
                    let handles: Vec<[f64; 2]> = if !sa.handles.is_empty() || !sb.handles.is_empty() {
                        (0..pts_2d.len())
                            .map(|i| {
                                let ha = vertex_handle_at(&sa.handles, sa.smooth, i);
                                let hb = vertex_handle_at(&sb.handles, sb.smooth, i);
                                [ha[0] + (hb[0] - ha[0]) * t, ha[1] + (hb[1] - ha[1]) * t]
                            })
                            .collect()
                    } else {
                        Vec::new()
                    };
                    let ring = SectionRing {
                        points: pts_2d,
                        handles,
                        smooth: sa.smooth || sb.smooth,
                        closed: sa.closed && sb.closed,
                        z: sa.z + (sb.z - sa.z) * t,
                        plane: sa.plane,
                        is_circle: sa.is_circle && sb.is_circle,
                    };
                    let sampled = curve_with_handles(&ring.points, &ring.handles, ring.smooth, ring.closed, 12);
                    let points_3d: Vec<[f64; 3]> = sampled.iter().map(|&p| ring.point_3d(p)).collect();
                    let vertices_3d: Vec<[f64; 3]> = if ring.is_circle {
                        Vec::new()
                    } else {
                        ring.points.iter().map(|&p| ring.point_3d(p)).collect()
                    };
                    loops.push(GhostLoop { points_3d, closed: ring.closed, vertices_3d });
                } else {
                    let ca = curve_with_handles(&sa.points, &sa.handles, sa.smooth, sa.closed, 8);
                    let cb = curve_with_handles(&sb.points, &sb.handles, sb.smooth, sb.closed, 8);
                    let steps = ca.len().max(cb.len()).max(2);
                    let mut points_3d = Vec::with_capacity(steps);
                    for i in 0..steps {
                        let ia = i * (ca.len() - 1) / (steps - 1);
                        let ib = i * (cb.len() - 1) / (steps - 1);
                        points_3d.push(lerp3(sa.point_3d(ca[ia]), sb.point_3d(cb[ib]), t));
                    }
                    loops.push(GhostLoop { points_3d, closed: sa.closed && sb.closed, vertices_3d: Vec::new() });
                }
            }

            // Pick the side edge nearest to `anchor_3d` to highlight gently.
            let hovered_edge = if sa.points.len() == sb.points.len() && !sa.points.is_empty() {
                let d2 = |a: [f64; 3], b: [f64; 3]| (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2);
                (0..sa.points.len())
                    .map(|j| (sa.point_3d(sa.points[j]), sb.point_3d(sb.points[j])))
                    .min_by(|(a0, b0), (a1, b1)| {
                        let m0 = lerp3(*a0, *b0, 0.5);
                        let m1 = lerp3(*a1, *b1, 0.5);
                        d2(m0, target.anchor_3d).total_cmp(&d2(m1, target.anchor_3d))
                    })
            } else {
                None
            };

            Some(EdgeLoopGhost {
                target: target.clone(),
                cuts,
                loops,
                hovered_edge,
            })
        }
        EdgeLoopAxis::Vertical { edge, opp_edge } => {
            let n = cage.sections[0].points.len();
            let max_seg = if cage.sections[0].closed { n } else { n.saturating_sub(1) };
            if edge >= max_seg {
                return None;
            }
            let m = cage.sections.len();
            let mut loops = Vec::with_capacity(cuts);

            for k in 1..=cuts {
                let t = k as f64 / (cuts + 1) as f64;
                let mut front: Vec<[f64; 3]> = Vec::with_capacity(m);
                for sec in &cage.sections {
                    front.push(sec.point_3d(sec.eval_seg(edge, t)));
                }
                if let Some(j2) = opp_edge.filter(|&j| j < max_seg && j != edge) {
                    // Full closed box-modeling loop: up front wall -> across top cap -> down back wall -> across bottom cap.
                    let mut back: Vec<[f64; 3]> = Vec::with_capacity(m);
                    for sec in &cage.sections {
                        back.push(sec.point_3d(sec.eval_seg(j2, 1.0 - t)));
                    }
                    let mut points_3d = Vec::with_capacity(m * 2 + 1);
                    let mut vertices_3d = Vec::with_capacity(m * 2);
                    for &p in &front {
                        points_3d.push(p);
                        vertices_3d.push(p);
                    }
                    for &p in back.iter().rev() {
                        points_3d.push(p);
                        vertices_3d.push(p);
                    }
                    if let Some(&first) = front.first() {
                        points_3d.push(first);
                    }
                    loops.push(GhostLoop { points_3d, closed: true, vertices_3d });
                } else {
                    let vertices_3d = front.clone();
                    loops.push(GhostLoop { points_3d: front, closed: false, vertices_3d });
                }
            }

            let s0 = &cage.sections[0];
            let j1 = (edge + 1) % n;
            let hovered_edge = Some((s0.point_3d(s0.points[edge]), s0.point_3d(s0.points[j1])));

            Some(EdgeLoopGhost {
                target: target.clone(),
                cuts,
                loops,
                hovered_edge,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{SketchShape, Workspace};

    fn tapered_box_state() -> (AppState, Rect, PaneId) {
        let mut state = AppState::default();
        let pane = PaneId::PLATE_ZERO;
        let rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(1000.0, 700.0) };
        state.ui.enter(Workspace::Design);
        let shape = SketchShape {
            kind: ShapeKind::Rect,
            center: [100.0, 95.0],
            size: [40.0, 30.0],
            corner: 0.0,
            sides: 0,
            turn: 0.0,
            height: 0.0,
        };
        state.plate.sketches.push(SketchSpline {
            instance: "sketch1".into(),
            name: "s1".into(),
            points: vec![[80.0, 80.0], [120.0, 80.0], [120.0, 110.0], [80.0, 110.0]],
            z: 0.0,
            smooth: false,
            closed: true,
            handles: Vec::new(),
            shape: Some(shape),
            text: None,
            plane: None,
            project: None,
        });
        state.plate.sketch_solids.push((
            "sketch1".into(),
            "ex1".into(),
            SketchMake::Extrude {
                of: "s1".into(),
                height: 24.0,
                top: 0.0,
                bottom: 0.0,
                top_chamfer: false,
                bottom_chamfer: false,
                taper: [0.7, 0.7],
                twist: 0.0,
            },
        ));
        (state, rect, pane)
    }

    #[test]
    fn opposite_edge_matches_quad_and_subdivided_box_but_not_triangle() {
        let rect = [[0.0, 0.0], [40.0, 0.0], [40.0, 30.0], [0.0, 30.0]];
        assert_eq!(find_opposite_edge(&rect, true, 0), Some(2));
        assert_eq!(find_opposite_edge(&rect, true, 1), Some(3));
        assert_eq!(find_opposite_edge(&rect, true, 2), Some(0));
        assert_eq!(find_opposite_edge(&rect, true, 3), Some(1));

        // After cutting edges 0 & 2 into halves: 6 vertices -> left (5) still matches right (2),
        // and front halves (0, 1) match back halves (4, 3).
        let sub = [[0.0, 0.0], [20.0, 0.0], [40.0, 0.0], [40.0, 30.0], [20.0, 30.0], [0.0, 30.0]];
        assert_eq!(find_opposite_edge(&sub, true, 2), Some(5));
        assert_eq!(find_opposite_edge(&sub, true, 0), Some(4));
        assert_eq!(find_opposite_edge(&sub, true, 1), Some(3));

        let tri = [[0.0, 0.0], [30.0, 0.0], [15.0, 25.0]];
        assert_eq!(find_opposite_edge(&tri, true, 0), None);
    }

    #[test]
    fn hover_and_ghost_preview_horizontal_and_vertical_evenly_spaced_cuts() {
        let (state, rect, pane) = tapered_box_state();
        // Vertical corner edge midpoint (corner 0: [80, 80, 0] -> tapered [86, 84.5, 24]).
        let vert_mid_3d = [83.0, 82.25, 12.0];
        let vert_sc = screen_3d(&state, rect, pane, vert_mid_3d).expect("projected vertical edge");
        let t_h = hit_test(&state, rect, pane, vert_sc, None).expect("horizontal edge loop target");
        assert_eq!(t_h.axis, EdgeLoopAxis::Horizontal { span: 0 });

        let op_h = EdgeLoopOp { cuts: 3, hover: Some(t_h), pointer: Some(vert_sc), scroll_accum: 0.0 };
        let ghost_h = ghost_preview(&state, &op_h).expect("horizontal ghost preview");
        assert_eq!(ghost_h.loops.len(), 3, "3 evenly spaced horizontal ghost loops");
        let zs: Vec<f64> = ghost_h.loops.iter().map(|l| l.points_3d[0][2]).collect();
        assert!((zs[0] - 6.0).abs() < 1e-3 && (zs[1] - 12.0).abs() < 1e-3 && (zs[2] - 18.0).abs() < 1e-3, "zs={zs:?}");

        // Front bottom horizontal edge midpoint ([100, 80, 0]).
        let horiz_sc = screen_3d(&state, rect, pane, [100.0, 80.0, 0.0]).expect("projected horizontal edge");
        let t_v = hit_test(&state, rect, pane, horiz_sc, None).expect("vertical edge loop target");
        assert_eq!(t_v.axis, EdgeLoopAxis::Vertical { edge: 0, opp_edge: Some(2) });

        let op_v = EdgeLoopOp { cuts: 2, hover: Some(t_v), pointer: Some(horiz_sc), scroll_accum: 0.0 };
        let ghost_v = ghost_preview(&state, &op_v).expect("vertical ghost preview");
        assert_eq!(ghost_v.loops.len(), 2, "2 evenly spaced closed vertical ghost loops");
        assert!(ghost_v.loops.iter().all(|l| l.closed && l.vertices_3d.len() == 4), "each vertical box loop wraps all 4 sides");
    }

    #[test]
    fn scroll_adjusts_cuts_and_mmb_click_commits_cut_without_zooming_camera() {
        use crate::api::{PartAction, PointerButton, ViewportInput, ViewportInputKind};
        use crate::tools::sketch;
        use makepad_widgets_core::{Cx, KeyModifiers};

        let (mut state, rect, pane) = tapered_box_state();
        let mut cx = Cx::new(Box::new(|_, _| {}));
        assert!(sketch::start_edge_loop_op(&mut cx, &state), "Ctrl+R activates edge loop mode");
        assert!(sketch::is_edge_loop_active());
        assert!(sketch::owns_scroll(&state), "edge loop mode claims scroll wheel so camera does not zoom");

        // Hover vertical edge to ghost a horizontal cut.
        let vert_sc = screen_3d(&state, rect, pane, [83.0, 82.25, 12.0]).expect("projected vertical edge");
        let mv = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerMove {
                pos: vert_sc,
                delta: dvec2(0.0, 0.0),
                mods: KeyModifiers::default(),
                buttons: 0,
            },
            hit: None,
        };
        assert!(sketch::handle(&mut cx, &mv, &mut state, pane).is_some_and(|r| r.consumed));

        // Scroll up twice -> 3 evenly spaced cuts.
        for _ in 0..2 {
            let sc = ViewportInput {
                rect,
                kind: ViewportInputKind::Scroll {
                    delta: dvec2(0.0, -120.0),
                    pos: vert_sc,
                    mods: KeyModifiers::default(),
                    trackpad: false,
                    began: false,
                    momentum: false,
                },
                hit: None,
            };
            assert!(sketch::handle(&mut cx, &sc, &mut state, pane).is_some_and(|r| r.consumed));
        }

        // MMB press over hovered edge is claimed by sketch (not navigator orbit) and commits the cut.
        let mmb_on_solid = ViewportInput {
            rect,
            kind: ViewportInputKind::PointerDown {
                button: PointerButton::Middle,
                pos: vert_sc,
                mods: KeyModifiers::default(),
                tap_count: 1,
            },
            hit: None,
        };
        assert!(sketch::owns_input(&state, &mmb_on_solid, pane), "MMB click over ghosted loop is claimed by edge loop mode");

        let actions = cx.capture_actions(|cx| {
            let resp = sketch::handle(cx, &mmb_on_solid, &mut state, pane).expect("handled MMB commit");
            assert!(resp.consumed);
        });
        assert!(!sketch::is_edge_loop_active(), "committing exits edge loop mode");
        assert!(!sketch::owns_scroll(&state), "scroll returns to camera after commit");

        let cut = actions.iter().find_map(|a| a.downcast_ref::<PartAction>()).expect("emitted PartAction");
        assert_eq!(
            cut,
            &PartAction::SketchEdgeLoopCut {
                instance: "sketch1".into(),
                name: "ex1".into(),
                axis: EdgeLoopAxis::Horizontal { span: 0 },
                cuts: 3,
            }
        );
    }
}
