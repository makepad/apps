//! Pure 2D geometry helpers for interactive **Offset Curve** and **Bridge Splines** operations.
//!
//! Both operations work on any `SketchSpline` (open or closed, smooth or polyline, parametric or
//! freeform, horizontal or on a 3D `SketchPlane`) and produce native editable `SketchSection` /
//! `SketchSpline` results that flow straight into Fab's B-rep extrusion, wall, sweep, loft, and
//! slicing pipelines.

use crate::api::{ShapeKind, SketchPlane, SketchSection, SketchShape, SketchSpline};
use crate::tools::sketch::{curve_with_handles, vertex_handle_at, vertex_tangents, Key};

/// Interactive Offset Curve mode state (stored on `SketchDraft`).
#[derive(Clone, Debug, PartialEq)]
pub struct OffsetOp {
    pub keys: Vec<Key>,
    /// Signed offset distance in mm (`> 0` outward / right-hand side, `< 0` inward / left-hand side).
    pub distance: f64,
    /// Active drag on the viewport offset handle.
    pub dragging: bool,
    pub anchor_2d: [f64; 2],
    pub normal_2d: [f64; 2],
    pub plane: Option<SketchPlane>,
    pub z: f64,
}

/// Interactive Bridge Splines mode state (stored on `SketchDraft`).
#[derive(Clone, Debug, PartialEq)]
pub struct BridgeOp {
    /// Two open splines to bridge, or `[k, k]` when bridging a single open spline's own ends closed.
    pub keys: [Key; 2],
    /// Which endpoint pairing to connect (0..4 for 2 splines; unused for self-bridge).
    pub pair_idx: usize,
    /// Transition smoothness in `0.0..=2.0` (`0.0` = straight line, `1.0` = natural smooth C1/G2-like
    /// cubic transition, `2.0` = broad soft transition). Controlled live via the viewport gizmo.
    pub smoothness: f64,
    /// When `true`, joins the two splines + bridge into one continuous spline (deleting the second).
    /// When `false`, emits a standalone smooth connector spline between the two endpoints.
    pub join: bool,
    /// Active drag handle (`Some(0)` = midpoint smoothness knob, `Some(1)` = tangent A handle,
    /// `Some(2)` = tangent B handle).
    pub dragging_handle: Option<u8>,
    pub plane: Option<SketchPlane>,
    pub z: f64,
}

/// Evaluated live preview geometry of a Bridge Splines transition, ready for rendering & gizmo hit-test.
#[derive(Clone, Debug)]
pub struct BridgePreview {
    /// Start endpoint on spline 1 (in spline 1's plane coordinates, mm).
    pub a: [f64; 2],
    /// End endpoint on spline 2 (in spline 1's plane coordinates, mm).
    pub b: [f64; 2],
    /// Cubic Bezier control point off `a`.
    pub c1: [f64; 2],
    /// Cubic Bezier control point off `b`.
    pub c2: [f64; 2],
    /// Midpoint `B(0.5)` on the bridge curve.
    pub mid: [f64; 2],
    /// Unit normal standing off `mid` for the Smoothness gizmo track.
    pub normal: [f64; 2],
    /// Dense sampled bridge polyline (mm) for crisp viewport preview.
    pub curve: Vec<[f64; 2]>,
    /// Interior control points inserted between `a` and `b` when committing.
    pub interior_points: Vec<[f64; 2]>,
    pub end1_is_last: bool,
    pub end2_is_last: bool,
    pub same_spline: bool,
    pub plane: Option<SketchPlane>,
    pub z: f64,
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

fn resample_polyline(pts: &[[f64; 2]], closed: bool, target_count: usize) -> Vec<[f64; 2]> {
    if pts.len() < 2 || target_count < 2 {
        return pts.to_vec();
    }
    let seg_count = if closed { pts.len() } else { pts.len() - 1 };
    let mut lens = Vec::with_capacity(seg_count);
    let mut total = 0.0;
    for i in 0..seg_count {
        let l = dist2(pts[i], pts[(i + 1) % pts.len()]);
        lens.push(l);
        total += l;
    }
    if total <= 1e-9 {
        return pts.to_vec();
    }
    let mut out = Vec::with_capacity(target_count);
    let denom = if closed { target_count as f64 } else { (target_count - 1) as f64 };
    let mut seg = 0usize;
    let mut acc = 0.0;
    for k in 0..target_count {
        let want = total * k as f64 / denom;
        while seg + 1 < seg_count && acc + lens[seg] < want {
            acc += lens[seg];
            seg += 1;
        }
        let a = pts[seg];
        let b = pts[(seg + 1) % pts.len()];
        let t = if lens[seg] > 1e-12 { ((want - acc) / lens[seg]).clamp(0.0, 1.0) } else { 0.0 };
        out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
    }
    out
}

/// Remove degenerate tiny steps and local self-crossing bowties created by large inward offsets.
fn clean_offset_loop(mut pts: Vec<[f64; 2]>, closed: bool) -> Vec<[f64; 2]> {
    // 1. Deduplicate near-coincident consecutive vertices.
    let mut dedup: Vec<[f64; 2]> = Vec::with_capacity(pts.len());
    for p in pts.drain(..) {
        if dedup.last().is_none_or(|&q| dist2(p, q) > 1e-3) {
            dedup.push(p);
        }
    }
    if closed && dedup.len() > 2 && dist2(dedup[0], *dedup.last().unwrap()) <= 1e-3 {
        dedup.pop();
    }
    if dedup.len() < 4 {
        return dedup;
    }
    // 2. Local self-intersection trim for open or closed offset curves.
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
    for _pass in 0..8 {
        let n = cur.len();
        if n < 4 {
            break;
        }
        let segs = if closed { n } else { n - 1 };
        let mut trimmed = false;
        'outer: for i in 0..segs {
            let a = cur[i];
            let b = cur[(i + 1) % n];
            let max_span = (n / 3).max(4);
            for span in 2..=max_span {
                let j = i + span;
                if !closed && j >= segs {
                    break;
                }
                let j0 = j % n;
                let j1 = (j + 1) % n;
                if j0 == i || j1 == i || j0 == (i + 1) % n {
                    continue;
                }
                if let Some(hit) = seg_intersect(a, b, cur[j0], cur[j1]) {
                    let mut next = Vec::with_capacity(n);
                    if !closed {
                        next.extend_from_slice(&cur[..=i]);
                        next.push(hit);
                        next.extend_from_slice(&cur[j1..]);
                    } else if i < j0 {
                        next.extend_from_slice(&cur[..=i]);
                        next.push(hit);
                        next.extend_from_slice(&cur[j1..]);
                    } else {
                        next.push(hit);
                        next.extend_from_slice(&cur[j1..=i]);
                    }
                    cur = next;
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

/// Anchor point & outward unit normal on `s` for placing the interactive Offset drag gizmo.
pub fn offset_gizmo_anchor(s: &SketchSpline) -> Option<([f64; 2], [f64; 2])> {
    if s.points.len() < 2 {
        return None;
    }
    let poly = curve_with_handles(&s.points, &s.handles, s.smooth, s.closed, 10);
    if poly.len() < 2 {
        return None;
    }
    let mid_idx = poly.len() / 2;
    let prev = poly[mid_idx.saturating_sub(1)];
    let curr = poly[mid_idx];
    let next = poly[(mid_idx + 1).min(poly.len() - 1)];
    let tang = norm2([next[0] - prev[0], next[1] - prev[1]])
        .or_else(|| norm2([curr[0] - prev[0], curr[1] - prev[1]]))?;
    let mut normal = [tang[1], -tang[0]];
    if s.closed {
        let mut ring = poly.clone();
        if ring.len() > 2 && dist2(ring[0], *ring.last().unwrap()) < 1e-6 {
            ring.pop();
        }
        if signed_area(&ring) < 0.0 {
            normal = [-normal[0], -normal[1]];
        }
    }
    Some((curr, normal))
}

/// Compute an offset copy of `s` at signed distance `dist` (mm).
/// Preserves exact parametric `SketchShape` when offsetting circles, rectangles, arcs, polygons,
/// and spirals; produces clean editable curves/polylines for freeform splines.
pub fn offset_spline(s: &SketchSpline, dist: f64) -> Option<SketchSection> {
    if s.text.is_some() || s.points.len() < 2 || dist.abs() < 1e-4 {
        return None;
    }
    // 1. Exact parametric shape offsets (Star falls through to general polygon offset).
    if let Some(sh) = s.shape.filter(|sh| sh.kind != ShapeKind::Star) {
        let next_shape = match sh.kind {
            ShapeKind::Circle if sh.is_circular() => {
                let r = sh.size[0] + dist;
                (r >= 0.25).then_some(SketchShape { size: [r, 0.0], ..sh })
            }
            ShapeKind::Circle => None,
            ShapeKind::Arc => {
                let r = sh.size[0] + dist;
                (r >= 0.25).then_some(SketchShape { size: [r, sh.size[1]], ..sh })
            }
            ShapeKind::Rect => {
                let w = sh.size[0] + 2.0 * dist;
                let h = sh.size[1] + 2.0 * dist;
                if w >= 0.5 && h >= 0.5 {
                    let corner = if sh.corner > 1e-6 {
                        (sh.corner + dist).clamp(0.0, 0.5 * w.min(h))
                    } else {
                        0.0
                    };
                    Some(SketchShape { size: [w, h], corner, ..sh })
                } else {
                    None
                }
            }
            ShapeKind::Polygon if sh.is_circular() => {
                let n = sh.sides.max(3) as f64;
                let cos_half = (std::f64::consts::PI / n).cos().max(0.2);
                let r = sh.size[0] + dist / cos_half;
                (r >= 0.25).then_some(SketchShape { size: [r, 0.0], ..sh })
            }
            ShapeKind::Polygon => None,
            ShapeKind::Spiral => {
                let outer = sh.size[0] + dist;
                let inner = (sh.size[1] + dist).max(0.0);
                let ok = if sh.height.abs() > 1e-3 {
                    outer >= 0.5
                } else {
                    outer >= 0.5 && outer > inner + 0.25
                };
                ok.then_some(SketchShape { size: [outer, inner], ..sh })
            }
            ShapeKind::Star => unreachable!(),
        };
        let ns = next_shape?;
        let (points, smooth) = ns.outline();
        return Some(SketchSection {
            z: s.z,
            points,
            smooth,
            closed: ns.is_closed(),
            handles: Vec::new(),
            shape: Some(ns),
            text: None,
            plane: s.plane,
        });
    }

    // 2. General freeform closed or open spline/polyline offset.
    let curved = s.points.len() >= 3
        && (s.smooth || s.handles.iter().any(|h| h[1] > 1e-6 || h[0].abs() > 1e-4));
    let mut base = if curved {
        curve_with_handles(&s.points, &s.handles, s.smooth, s.closed, 12)
    } else {
        s.points.clone()
    };
    if s.closed && base.len() > 2 && dist2(base[0], *base.last().unwrap()) < 1e-6 {
        base.pop();
    }
    let n = base.len();
    if n < 2 || (s.closed && n < 3) {
        return None;
    }

    let out_sign = if s.closed {
        if signed_area(&base) >= 0.0 { 1.0 } else { -1.0 }
    } else {
        1.0
    };
    let seg_normal = |a: [f64; 2], b: [f64; 2]| -> [f64; 2] {
        let Some(t) = norm2([b[0] - a[0], b[1] - a[1]]) else {
            return [0.0, 0.0];
        };
        [t[1] * out_sign, -t[0] * out_sign]
    };

    let mut moved: Vec<[f64; 2]> = Vec::with_capacity(n);
    if s.closed {
        for i in 0..n {
            let prev = base[(i + n - 1) % n];
            let here = base[i];
            let next = base[(i + 1) % n];
            let n0 = seg_normal(prev, here);
            let n1 = seg_normal(here, next);
            let bis = norm2([n0[0] + n1[0], n0[1] + n1[1]]).unwrap_or(n0);
            let denom = (bis[0] * n0[0] + bis[1] * n0[1]).max(0.28);
            let k = (dist / denom).clamp(-3.5 * dist.abs(), 3.5 * dist.abs());
            moved.push([here[0] + bis[0] * k, here[1] + bis[1] * k]);
        }
    } else {
        for i in 0..n {
            let here = base[i];
            let (dir, k) = if i == 0 {
                (seg_normal(base[0], base[1]), dist)
            } else if i + 1 == n {
                (seg_normal(base[n - 2], base[n - 1]), dist)
            } else {
                let n0 = seg_normal(base[i - 1], here);
                let n1 = seg_normal(here, base[i + 1]);
                let bis = norm2([n0[0] + n1[0], n0[1] + n1[1]]).unwrap_or(n0);
                let denom = (bis[0] * n0[0] + bis[1] * n0[1]).max(0.32);
                (bis, (dist / denom).clamp(-3.0 * dist.abs(), 3.0 * dist.abs()))
            };
            moved.push([here[0] + dir[0] * k, here[1] + dir[1] * k]);
        }
    }

    let cleaned = clean_offset_loop(moved, s.closed);
    if cleaned.len() < 2 || (s.closed && cleaned.len() < 3) {
        return None;
    }
    // Reject inverted/collapsed closed loops when shrinking past the medial axis.
    if s.closed {
        let orig_area = signed_area(&base);
        let new_area = signed_area(&cleaned);
        if orig_area.abs() > 1e-6 && new_area * orig_area <= 1e-4 {
            return None;
        }
        if dist < 0.0 && new_area.abs() >= orig_area.abs() {
            return None;
        }
    }

    let final_pts = if curved {
        let target = if s.closed {
            (s.points.len() * 2).clamp(16, 64)
        } else {
            (s.points.len() * 2).clamp(8, 48)
        };
        resample_polyline(&cleaned, s.closed, target)
    } else {
        cleaned
    };

    Some(SketchSection {
        z: s.z,
        points: final_pts,
        smooth: curved,
        closed: s.closed,
        handles: Vec::new(),
        shape: None,
        text: None,
        plane: s.plane,
    })
}

/// Outward unit tangent leaving endpoint `is_last` of an open spline `s` (continuing along the
/// curve's direction past its tip so a bridge meets `s` with C1 tangency).
fn open_endpoint_outward_tangent(s: &SketchSpline, is_last: bool) -> [f64; 2] {
    let n = s.points.len();
    if n < 2 {
        return [1.0, 0.0];
    }
    let idx = if is_last { n - 1 } else { 0 };
    let curved = n >= 3 && (s.smooth || s.handles.iter().any(|h| h[1] > 1e-6 || h[0].abs() > 1e-4));
    if curved {
        let (m_in, m_out) = vertex_tangents(&s.points, &s.handles, s.smooth, false, idx);
        let v = if is_last { m_in } else { [-m_out[0], -m_out[1]] };
        if let Some(u) = norm2(v) {
            return u;
        }
    }
    let raw = if is_last {
        [s.points[n - 1][0] - s.points[n - 2][0], s.points[n - 1][1] - s.points[n - 2][1]]
    } else {
        [s.points[0][0] - s.points[1][0], s.points[0][1] - s.points[1][1]]
    };
    norm2(raw).unwrap_or([1.0, 0.0])
}

/// Project a point from `(src_plane, src_z)` onto `(dst_plane, dst_z)` if coplanar within 0.5 mm.
fn project_between_planes(
    dst_plane: Option<SketchPlane>,
    dst_z: f64,
    src_plane: Option<SketchPlane>,
    src_z: f64,
    p: [f64; 2],
) -> Option<[f64; 2]> {
    match (dst_plane, src_plane) {
        (None, None) => ((src_z - dst_z).abs() <= 0.5).then_some(p),
        (Some(a), Some(b)) if a == b => ((src_z - dst_z).abs() <= 0.5).then_some(p),
        _ => {
            let p3 = match src_plane {
                Some(pl) => pl.to_plate(p, src_z),
                None => [p[0], p[1], src_z],
            };
            match dst_plane {
                None => ((p3[2] - dst_z).abs() <= 0.5).then_some([p3[0], p3[1]]),
                Some(pl) => {
                    let o3 = [
                        pl.origin[0] + pl.normal[0] * dst_z,
                        pl.origin[1] + pl.normal[1] * dst_z,
                        pl.origin[2] + pl.normal[2] * dst_z,
                    ];
                    let d = [p3[0] - o3[0], p3[1] - o3[1], p3[2] - o3[2]];
                    let dn = (d[0] * pl.normal[0] + d[1] * pl.normal[1] + d[2] * pl.normal[2]).abs();
                    (dn <= 0.5).then_some([
                        d[0] * pl.u[0] + d[1] * pl.u[1] + d[2] * pl.u[2],
                        d[0] * pl.v[0] + d[1] * pl.v[1] + d[2] * pl.v[2],
                    ])
                }
            }
        }
    }
}

/// Project `s2` into `s1`'s workplane frame if coplanar.
fn spline_in_plane(s1: &SketchSpline, s2: &SketchSpline) -> Option<SketchSpline> {
    if s1.plane == s2.plane && (s1.z - s2.z).abs() <= 0.5 {
        return Some(s2.clone());
    }
    let mut pts = Vec::with_capacity(s2.points.len());
    for &p in &s2.points {
        pts.push(project_between_planes(s1.plane, s1.z, s2.plane, s2.z, p)?);
    }
    Some(SketchSpline {
        points: pts,
        plane: s1.plane,
        z: s1.z,
        shape: None,
        ..s2.clone()
    })
}

const ENDPOINT_PAIRS: [(bool, bool); 4] = [
    (true, false),
    (true, true),
    (false, false),
    (false, true),
];

/// Choose the closest endpoint pairing `0..4` between two open splines.
pub fn best_bridge_pair(s1: &SketchSpline, s2: &SketchSpline) -> Option<usize> {
    let s2p = spline_in_plane(s1, s2)?;
    if s1.points.len() < 2 || s2p.points.len() < 2 {
        return None;
    }
    let ep = |s: &SketchSpline, last: bool| if last { *s.points.last().unwrap() } else { s.points[0] };
    let mut best = (0usize, f64::MAX);
    for (idx, &(l1, l2)) in ENDPOINT_PAIRS.iter().enumerate() {
        let d = dist2(ep(s1, l1), ep(&s2p, l2));
        if d < best.1 {
            best = (idx, d);
        }
    }
    Some(best.0)
}

/// Evaluate the cubic Bezier bridge preview between `s1` and `s2` (or `s1` to itself).
pub fn evaluate_bridge(s1: &SketchSpline, s2: &SketchSpline, op: &BridgeOp) -> Option<BridgePreview> {
    if s1.closed || s2.closed || s1.text.is_some() || s2.text.is_some() || s1.points.len() < 2 || s2.points.len() < 2 {
        return None;
    }
    let same = op.keys[0] == op.keys[1];
    let s2p = if same { s1.clone() } else { spline_in_plane(s1, s2)? };
    let (end1_is_last, end2_is_last) = if same {
        (true, false)
    } else {
        ENDPOINT_PAIRS[op.pair_idx % ENDPOINT_PAIRS.len()]
    };
    let a = if end1_is_last { *s1.points.last()? } else { s1.points[0] };
    let b = if end2_is_last { *s2p.points.last()? } else { s2p.points[0] };
    let chord = dist2(a, b);
    if chord < 1e-4 {
        return None;
    }
    let ta = open_endpoint_outward_tangent(s1, end1_is_last);
    let tb = open_endpoint_outward_tangent(&s2p, end2_is_last);
    let smooth = op.smoothness.clamp(0.0, 2.0);
    let arm = smooth * chord * 0.42;
    let c1 = [a[0] + ta[0] * arm, a[1] + ta[1] * arm];
    let c2 = [b[0] + tb[0] * arm, b[1] + tb[1] * arm];

    let eval = |u: f64| -> [f64; 2] {
        let t = 1.0 - u;
        let (t2, u2) = (t * t, u * u);
        let (w0, w1, w2, w3) = (t2 * t, 3.0 * t2 * u, 3.0 * t * u2, u2 * u);
        [
            w0 * a[0] + w1 * c1[0] + w2 * c2[0] + w3 * b[0],
            w0 * a[1] + w1 * c1[1] + w2 * c2[1] + w3 * b[1],
        ]
    };
    let eval_deriv = |u: f64| -> [f64; 2] {
        let t = 1.0 - u;
        [
            3.0 * t * t * (c1[0] - a[0]) + 6.0 * t * u * (c2[0] - c1[0]) + 3.0 * u * u * (b[0] - c2[0]),
            3.0 * t * t * (c1[1] - a[1]) + 6.0 * t * u * (c2[1] - c1[1]) + 3.0 * u * u * (b[1] - c2[1]),
        ]
    };

    let steps = 28usize;
    let curve: Vec<[f64; 2]> = (0..=steps).map(|k| eval(k as f64 / steps as f64)).collect();
    let mid = eval(0.5);
    let mid_tang = norm2(eval_deriv(0.5))
        .or_else(|| norm2([b[0] - a[0], b[1] - a[1]]))
        .unwrap_or([1.0, 0.0]);
    let mut normal = [-mid_tang[1], mid_tang[0]];
    // Point the smoothness gizmo outward toward the side the curve bows toward.
    let chord_mid = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
    let bow = [mid[0] - chord_mid[0], mid[1] - chord_mid[1]];
    if bow[0] * normal[0] + bow[1] * normal[1] < -1e-4 {
        normal = [-normal[0], -normal[1]];
    }

    let interior_points = if smooth < 0.02 {
        Vec::new()
    } else {
        vec![eval(0.25), mid, eval(0.75)]
    };

    Some(BridgePreview {
        a,
        b,
        c1,
        c2,
        mid,
        normal,
        curve,
        interior_points,
        end1_is_last,
        end2_is_last,
        same_spline: same,
        plane: s1.plane,
        z: s1.z,
    })
}

/// Build the committed joined spline (or standalone bridge section) from a `BridgeOp`.
pub enum BridgeCommit {
    /// Update `primary` in place and optionally delete `remove` (when joining 2 splines).
    Join {
        primary: SketchSpline,
        remove: Option<(String, String)>,
    },
    /// Add a standalone smooth bridge curve between the two endpoints.
    Standalone {
        instance: String,
        section: SketchSection,
    },
}

fn oriented_points_and_handles(s: &SketchSpline, reverse: bool) -> (Vec<[f64; 2]>, Vec<[f64; 2]>) {
    let mut pts = s.points.clone();
    let mut handles: Vec<[f64; 2]> = (0..pts.len())
        .map(|i| vertex_handle_at(&s.handles, s.smooth, i))
        .collect();
    if reverse {
        pts.reverse();
        handles.reverse();
        for h in &mut handles {
            h[0] = -h[0];
        }
    }
    (pts, handles)
}

pub fn build_bridge_commit(s1: &SketchSpline, s2: &SketchSpline, op: &BridgeOp) -> Option<BridgeCommit> {
    let pv = evaluate_bridge(s1, s2, op)?;
    let smooth_bridge = op.smoothness >= 0.02;

    if !op.join && !pv.same_spline {
        let mut pts = Vec::with_capacity(2 + pv.interior_points.len());
        pts.push(pv.a);
        pts.extend_from_slice(&pv.interior_points);
        pts.push(pv.b);
        return Some(BridgeCommit::Standalone {
            instance: s1.instance.clone(),
            section: SketchSection {
                z: s1.z,
                points: pts,
                smooth: smooth_bridge,
                closed: false,
                handles: Vec::new(),
                shape: None,
                text: None,
                plane: s1.plane,
            },
        });
    }

    if pv.same_spline {
        let (mut pts, mut handles) = oriented_points_and_handles(s1, false);
        let bridge_h = if smooth_bridge { [0.0, 1.0] } else { [0.0, 0.0] };
        if !smooth_bridge {
            if let Some(first) = handles.first_mut() { *first = [0.0, 0.0]; }
            if let Some(last) = handles.last_mut() { *last = [0.0, 0.0]; }
        } else {
            if let Some(first) = handles.first_mut() { first[1] = first[1].max(1.0); }
            if let Some(last) = handles.last_mut() { last[1] = last[1].max(1.0); }
        }
        for &p in &pv.interior_points {
            pts.push(p);
            handles.push(bridge_h);
        }
        let primary = SketchSpline {
            points: pts,
            smooth: s1.smooth || smooth_bridge,
            closed: true,
            handles,
            shape: None,
            ..s1.clone()
        };
        return Some(BridgeCommit::Join { primary, remove: None });
    }

    let s2p = spline_in_plane(s1, s2)?;
    // Orient S1 so `a` is its LAST point, and S2 so `b` is its FIRST point.
    let (mut pts1, mut h1) = oriented_points_and_handles(s1, !pv.end1_is_last);
    let (pts2, mut h2) = oriented_points_and_handles(&s2p, pv.end2_is_last);
    let bridge_h = if smooth_bridge { [0.0, 1.0] } else { [0.0, 0.0] };
    if smooth_bridge {
        if let Some(last) = h1.last_mut() { last[1] = last[1].max(1.0); }
        if let Some(first) = h2.first_mut() { first[1] = first[1].max(1.0); }
    } else {
        if let Some(last) = h1.last_mut() { *last = [0.0, 0.0]; }
        if let Some(first) = h2.first_mut() { *first = [0.0, 0.0]; }
    }
    for &p in &pv.interior_points {
        pts1.push(p);
        h1.push(bridge_h);
    }
    pts1.extend_from_slice(&pts2);
    h1.extend_from_slice(&h2);
    let primary = SketchSpline {
        points: pts1,
        smooth: s1.smooth || s2.smooth || smooth_bridge,
        closed: false,
        handles: h1,
        shape: None,
        ..s1.clone()
    };
    Some(BridgeCommit::Join {
        primary,
        remove: Some((s2.instance.clone(), s2.name.clone())),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spline(name: &str, pts: Vec<[f64; 2]>, smooth: bool, closed: bool) -> SketchSpline {
        SketchSpline {
            instance: "sk1".into(),
            name: name.into(),
            z: 0.0,
            points: pts,
            smooth,
            closed,
            handles: Vec::new(),
            shape: None,
            text: None,
            plane: None,
            project: None,
        }
    }

    #[test]
    fn offset_parametric_circle_and_rect_are_exact() {
        let circ_shape = SketchShape { kind: ShapeKind::Circle, center: [10.0, 20.0], size: [15.0, 0.0], corner: 0.0, sides: 0, turn: 0.0, height: 0.0 };
        let (pts, smooth) = circ_shape.outline();
        let mut s = spline("c1", pts, smooth, true);
        s.shape = Some(circ_shape);
        let out = offset_spline(&s, 5.0).expect("outward circle offset");
        assert_eq!(out.shape.unwrap().size[0], 20.0);
        let inward = offset_spline(&s, -5.0).expect("inward circle offset");
        assert_eq!(inward.shape.unwrap().size[0], 10.0);
        assert!(offset_spline(&s, -20.0).is_none(), "shrinking past radius fails cleanly");
    }

    #[test]
    fn offset_open_polyline_shifts_perpendicularly() {
        let s = spline("l1", vec![[0.0, 0.0], [20.0, 0.0]], false, false);
        let out = offset_spline(&s, 4.0).expect("open segment offset");
        assert!(!out.closed);
        assert!((out.points[0][1].abs() - 4.0).abs() < 1e-6);
        assert!((out.points[1][1].abs() - 4.0).abs() < 1e-6);
    }

    #[test]
    fn bridge_splines_smoothness_and_join() {
        let s1 = spline("a", vec![[0.0, 0.0], [10.0, 0.0], [20.0, 5.0]], true, false);
        let s2 = spline("b", vec![[40.0, 5.0], [50.0, 0.0], [60.0, 0.0]], true, false);
        let pair = best_bridge_pair(&s1, &s2).unwrap();
        assert_eq!(pair, 0, "closest endpoints are s1.last and s2.first");

        let mut op = BridgeOp {
            keys: [("sk1".into(), "a".into()), ("sk1".into(), "b".into())],
            pair_idx: pair,
            smoothness: 1.0,
            join: true,
            dragging_handle: None,
            plane: None,
            z: 0.0,
        };
        let pv1 = evaluate_bridge(&s1, &s2, &op).expect("smooth bridge preview");
        assert_eq!(pv1.interior_points.len(), 3);
        assert!(pv1.mid[1] > 5.0, "smooth bridge bows gracefully following upward tangents");

        op.smoothness = 0.0;
        let pv0 = evaluate_bridge(&s1, &s2, &op).expect("straight bridge preview");
        assert!(pv0.interior_points.is_empty());
        assert!((pv0.mid[1] - 5.0).abs() < 1e-6, "0.0 smoothness produces a straight segment");

        op.smoothness = 1.2;
        let commit = build_bridge_commit(&s1, &s2, &op).expect("join commit");
        match commit {
            BridgeCommit::Join { primary, remove } => {
                assert_eq!(primary.points.len(), 3 + 3 + 3);
                assert_eq!(remove, Some(("sk1".into(), "b".into())));
            }
            _ => panic!("expected Join"),
        }
    }
}
