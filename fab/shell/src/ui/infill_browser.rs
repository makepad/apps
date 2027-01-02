//! Visual browser for Fab's 24 sparse infill patterns (`sparse_infill_pattern`).
//!
//! Renders crisp, Retina-sharp, two-layer procedural vector previews of every sparse infill
//! pattern supported by `makepad-fab-toolpath` (with a dimmer lower Z-slice layer behind the
//! primary layer for 3D and alternating patterns), showing all patterns directly in a responsive
//! visual grid with live hover/selection descriptions, keyboard navigation, and full accessibility
//! semantics.

use crate::tools::handles::DrawHandlePrim;
use makepad_widgets_core::*;
use std::collections::HashMap;
use std::f64::consts::{PI, TAU};
use std::sync::OnceLock;

/// Static metadata for one sparse infill pattern.
#[derive(Clone, Copy, Debug)]
pub struct InfillMeta {
    pub value: &'static str,
    pub label: &'static str,
    pub short_label: &'static str,
    pub note: &'static str,
}

/// Ordered metadata for all 24 sparse infill patterns (`fab_plate::settings::SPARSE`).
pub const INFILL_META: &[InfillMeta] = &[
    // ---- Most common ----
    InfillMeta {
        value: "gyroid",
        label: "Gyroid",
        short_label: "Gyroid",
        note: "Strong in every direction, the all-rounder · supports Adaptive density",
    },
    InfillMeta {
        value: "cubic",
        label: "Cubic",
        short_label: "Cubic",
        note: "Strong and quick · tilted 3D cube lattice",
    },
    InfillMeta {
        value: "grid",
        label: "Grid",
        short_label: "Grid",
        note: "Simple and fast · perpendicular 2D grid",
    },
    InfillMeta {
        value: "lightning",
        label: "Lightning",
        short_label: "Lightning",
        note: "Least plastic · branching trees that only hold up top surfaces",
    },
    InfillMeta {
        value: "adaptivecubic",
        label: "Adaptive cubic",
        short_label: "Adaptive\ncubic",
        note: "Saves plastic in big parts · denser near walls and surfaces",
    },
    InfillMeta {
        value: "zig-zag",
        label: "Rectilinear",
        short_label: "Rectilinear",
        note: "Fastest · alternating 90° layers anchored along walls",
    },
    // ---- 3D / TPMS ----
    InfillMeta {
        value: "tpmsd",
        label: "TPMS-D",
        short_label: "TPMS-D",
        note: "Schwarz diamond minimal surface · supports Adaptive density",
    },
    InfillMeta {
        value: "tpmsfk",
        label: "TPMS-FK",
        short_label: "TPMS-FK",
        note: "Fischer-Koch S minimal surface · supports Adaptive density",
    },
    InfillMeta {
        value: "supportcubic",
        label: "Support cubic",
        short_label: "Support\ncubic",
        note: "Cubic cells subdivided under top surfaces only",
    },
    InfillMeta {
        value: "3dhoneycomb",
        label: "3D honeycomb",
        short_label: "3D\nhoneycomb",
        note: "Stacked octahedral cells · strong in all directions",
    },
    InfillMeta {
        value: "crosshatch",
        label: "Crosshatch",
        short_label: "Crosshatch",
        note: "Quiet and fast · direction switches per layer block without crossings",
    },
    InfillMeta {
        value: "2dlattice",
        label: "2D lattice",
        short_label: "2D lattice",
        note: "Shifting parallel pairs forming a side-view X-lattice",
    },
    // ---- 2D ----
    InfillMeta {
        value: "honeycomb",
        label: "Honeycomb",
        short_label: "Honeycomb",
        note: "Rigid hexagonal prisms · high in-plane stiffness",
    },
    InfillMeta {
        value: "triangles",
        label: "Triangles",
        short_label: "Triangles",
        note: "Three 60° families meeting at shared triangle vertices",
    },
    InfillMeta {
        value: "tri-hexagon",
        label: "Tri-hexagon",
        short_label: "Tri-hex",
        note: "Hexagons framed by reinforcing star triangles",
    },
    InfillMeta {
        value: "alignedrectilinear",
        label: "Aligned rectilinear",
        short_label: "Aligned\nrectilinear",
        note: "Parallel lines in the same direction on every layer",
    },
    InfillMeta {
        value: "line",
        label: "Line",
        short_label: "Line",
        note: "Alternating 90° unconnected strokes",
    },
    InfillMeta {
        value: "zigzag",
        label: "Zig zag",
        short_label: "Zig zag",
        note: "Continuous serpentine zig-zag lines joined along the walls",
    },
    InfillMeta {
        value: "crosszag",
        label: "Cross zag",
        short_label: "Cross zag",
        note: "Zig-zags shifting sideways each layer so passes cross",
    },
    InfillMeta {
        value: "lockedzag",
        label: "Locked zag",
        short_label: "Locked zag",
        note: "Dense outer skin band locked into an inner skeleton",
    },
    // ---- Special & Art ----
    InfillMeta {
        value: "concentric",
        label: "Concentric",
        short_label: "Concentric",
        note: "Nested loops parallel to the outer walls · flexible prints",
    },
    InfillMeta {
        value: "hilbertcurve",
        label: "Hilbert curve",
        short_label: "Hilbert\ncurve",
        note: "Continuous space-filling Hilbert maze curve",
    },
    InfillMeta {
        value: "archimedeanchords",
        label: "Archimedean chords",
        short_label: "Archimedean",
        note: "Continuous circular spiral radiating from the center",
    },
    InfillMeta {
        value: "octagramspiral",
        label: "Octagram spiral",
        short_label: "Octagram\nspiral",
        note: "Nested eight-pointed star spiral",
    },
];

pub fn pattern_meta(value: &str) -> Option<&'static InfillMeta> {
    INFILL_META.iter().find(|m| m.value == value)
}

/// True if any infill pattern name or note matches `query` (lowercase).
pub fn any_pattern_matches(query: &str) -> bool {
    if query.is_empty() {
        return false;
    }
    INFILL_META.iter().any(|m| {
        m.label.to_lowercase().contains(query)
            || m.value.to_lowercase().contains(query)
            || m.note.to_lowercase().contains(query)
    })
}

// ===========================================================================
// Procedural 2-layer vector thumbnail generator (all 24 patterns)
// ===========================================================================

/// One normalized line segment in `[0, 1] x [0, 1]` for a pattern preview.
#[derive(Clone, Copy, Debug)]
pub struct PatternSeg {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    /// `0` = previous Z-slice depth cue (dimmer), `1` = primary active layer.
    pub layer: u8,
}

/// Cohen-Sutherland clip of segment `(x0, y0)-(x1, y1)` to `[lo, hi] x [lo, hi]`.
fn clip_seg(mut x0: f64, mut y0: f64, mut x1: f64, mut y1: f64, lo: f64, hi: f64) -> Option<(f64, f64, f64, f64)> {
    let code = |x: f64, y: f64| -> u8 {
        let mut c = 0u8;
        if x < lo { c |= 1; }
        if x > hi { c |= 2; }
        if y < lo { c |= 4; }
        if y > hi { c |= 8; }
        c
    };
    let mut c0 = code(x0, y0);
    let mut c1 = code(x1, y1);
    for _ in 0..8 {
        if (c0 | c1) == 0 {
            return Some((x0, y0, x1, y1));
        }
        if (c0 & c1) != 0 {
            return None;
        }
        let out = if c0 != 0 { c0 } else { c1 };
        let (x, y) = if (out & 8) != 0 {
            (x0 + (x1 - x0) * (hi - y0) / (y1 - y0), hi)
        } else if (out & 4) != 0 {
            (x0 + (x1 - x0) * (lo - y0) / (y1 - y0), lo)
        } else if (out & 2) != 0 {
            (hi, y0 + (y1 - y0) * (hi - x0) / (x1 - x0))
        } else {
            (lo, y0 + (y1 - y0) * (lo - x0) / (x1 - x0))
        };
        if out == c0 {
            x0 = x;
            y0 = y;
            c0 = code(x0, y0);
        } else {
            x1 = x;
            y1 = y;
            c1 = code(x1, y1);
        }
    }
    None
}

fn push_clipped(out: &mut Vec<PatternSeg>, x0: f64, y0: f64, x1: f64, y1: f64, lo: f64, hi: f64, layer: u8) {
    if let Some((ax, ay, bx, by)) = clip_seg(x0, y0, x1, y1, lo, hi) {
        if (bx - ax).hypot(by - ay) > 1e-4 {
            out.push(PatternSeg {
                x0: ax as f32,
                y0: ay as f32,
                x1: bx as f32,
                y1: by as f32,
                layer,
            });
        }
    }
}

/// Emit parallel lines at `angle` (radians) with normal `spacing` and phase `offset` inside `[lo, hi]^2`.
fn add_family(out: &mut Vec<PatternSeg>, angle: f64, spacing: f64, offset: f64, lo: f64, hi: f64, layer: u8) {
    let (s, c) = angle.sin_cos();
    let nx = -s;
    let ny = c;
    let k_max = (1.6 / spacing).ceil() as i32 + 1;
    let off = offset.rem_euclid(spacing);
    for k in -k_max..=k_max {
        let d = k as f64 * spacing + off;
        let px = 0.5 + nx * d;
        let py = 0.5 + ny * d;
        push_clipped(out, px - c * 1.5, py - s * 1.5, px + c * 1.5, py + s * 1.5, lo, hi, layer);
    }
}

/// Emit a continuous serpentine zig-zag family connected along the `[lo, hi]^2` border.
fn add_zigzag(out: &mut Vec<PatternSeg>, angle: f64, spacing: f64, offset: f64, lo: f64, hi: f64, layer: u8) {
    let (s, c) = angle.sin_cos();
    let nx = -s;
    let ny = c;
    let k_max = (1.6 / spacing).ceil() as i32 + 1;
    let off = offset.rem_euclid(spacing);
    let mut prev_end: Option<(f64, f64)> = None;
    let mut flip = false;
    for k in -k_max..=k_max {
        let d = k as f64 * spacing + off;
        let px = 0.5 + nx * d;
        let py = 0.5 + ny * d;
        if let Some((ax, ay, bx, by)) = clip_seg(px - c * 1.5, py - s * 1.5, px + c * 1.5, py + s * 1.5, lo, hi) {
            if (bx - ax).hypot(by - ay) < 0.02 {
                continue;
            }
            let (p0, p1) = if flip { ((bx, by), (ax, ay)) } else { ((ax, ay), (bx, by)) };
            if let Some((ex, ey)) = prev_end {
                // Connect along boundary with a clean corner jog if endpoints sit on different sides.
                if (p0.0 - ex).hypot(p0.1 - ey) < spacing * 2.2 {
                    push_clipped(out, ex, ey, p0.0, p0.1, lo, hi, layer);
                }
            }
            push_clipped(out, p0.0, p0.1, p1.0, p1.1, lo, hi, layer);
            prev_end = Some(p1);
            flip = !flip;
        }
    }
}

/// Marching squares zero-contour of `f(x, y)` on `n x n` cells over `[lo, hi]^2`.
fn add_marching_squares(out: &mut Vec<PatternSeg>, n: usize, lo: f64, hi: f64, layer: u8, f: impl Fn(f64, f64) -> f64) {
    let stride = n + 1;
    let mut vals = vec![0.0_f64; stride * stride];
    let span = hi - lo;
    for iy in 0..=n {
        let y = lo + span * (iy as f64 / n as f64);
        for ix in 0..=n {
            let x = lo + span * (ix as f64 / n as f64);
            vals[iy * stride + ix] = f(x, y);
        }
    }
    let lerp = |a: f64, b: f64| -> f64 {
        let d = b - a;
        if d.abs() < 1e-12 { 0.5 } else { (-a / d).clamp(0.0, 1.0) }
    };
    let cell = span / n as f64;
    for iy in 0..n {
        let y0 = lo + iy as f64 * cell;
        let y1 = y0 + cell;
        for ix in 0..n {
            let x0 = lo + ix as f64 * cell;
            let x1 = x0 + cell;
            let v00 = vals[iy * stride + ix];
            let v10 = vals[iy * stride + ix + 1];
            let v11 = vals[(iy + 1) * stride + ix + 1];
            let v01 = vals[(iy + 1) * stride + ix];
            let mask = (u8::from(v00 > 0.0))
                | (u8::from(v10 > 0.0) << 1)
                | (u8::from(v11 > 0.0) << 2)
                | (u8::from(v01 > 0.0) << 3);
            if mask == 0 || mask == 15 {
                continue;
            }
            let e = |edge: u8| -> (f64, f64) {
                match edge {
                    0 => (x0 + cell * lerp(v00, v10), y0),
                    1 => (x1, y0 + cell * lerp(v10, v11)),
                    2 => (x0 + cell * lerp(v01, v11), y1),
                    _ => (x0, y0 + cell * lerp(v00, v01)),
                }
            };
            let pairs: &[(u8, u8)] = match mask {
                1 | 14 => &[(3, 0)],
                2 | 13 => &[(0, 1)],
                3 | 12 => &[(3, 1)],
                4 | 11 => &[(1, 2)],
                5 => &[(3, 0), (1, 2)],
                6 | 9 => &[(0, 2)],
                7 | 8 => &[(3, 2)],
                10 => &[(0, 1), (2, 3)],
                _ => &[],
            };
            for &(ea, eb) in pairs {
                let (ax, ay) = e(ea);
                let (bx, by) = e(eb);
                push_clipped(out, ax, ay, bx, by, lo, hi, layer);
            }
        }
    }
}

/// Add a 3-family cubic/triangular grid clipped to `[x0, x1] x [y0, y1]`.
fn add_three_clipped_box(
    out: &mut Vec<PatternSeg>,
    spacing: f64,
    offsets: [f64; 3],
    bx0: f64,
    by0: f64,
    bx1: f64,
    by1: f64,
    layer: u8,
) {
    for (i, &off) in offsets.iter().enumerate() {
        let angle = i as f64 * TAU / 3.0;
        let (s, c) = angle.sin_cos();
        let nx = -s;
        let ny = c;
        let k_max = (1.6 / spacing).ceil() as i32 + 1;
        let off = off.rem_euclid(spacing);
        for k in -k_max..=k_max {
            let d = k as f64 * spacing + off;
            let px = 0.5 + nx * d;
            let py = 0.5 + ny * d;
            // Clip to the arbitrary rectangle `[bx0, bx1] x [by0, by1]`.
            let (mut x0, mut y0, mut x1, mut y1) = (px - c * 1.5, py - s * 1.5, px + c * 1.5, py + s * 1.5);
            let mut t0 = 0.0_f64;
            let mut t1 = 1.0_f64;
            let dx = x1 - x0;
            let dy = y1 - y0;
            let clip_edge = |p: f64, q: f64, t0: &mut f64, t1: &mut f64| -> bool {
                if p.abs() < 1e-12 {
                    q >= 0.0
                } else {
                    let r = q / p;
                    if p < 0.0 {
                        if r > *t1 { return false; }
                        if r > *t0 { *t0 = r; }
                    } else {
                        if r < *t0 { return false; }
                        if r < *t1 { *t1 = r; }
                    }
                    true
                }
            };
            if clip_edge(-dx, x0 - bx0, &mut t0, &mut t1)
                && clip_edge(dx, bx1 - x0, &mut t0, &mut t1)
                && clip_edge(-dy, y0 - by0, &mut t0, &mut t1)
                && clip_edge(dy, by1 - y0, &mut t0, &mut t1)
            {
                let ax = x0 + dx * t0;
                let ay = y0 + dy * t0;
                let bx = x0 + dx * t1;
                let by = y0 + dy * t1;
                x0 = ax;
                y0 = ay;
                x1 = bx;
                y1 = by;
                if (x1 - x0).hypot(y1 - y0) > 1e-4 {
                    out.push(PatternSeg {
                        x0: x0 as f32,
                        y0: y0 as f32,
                        x1: x1 as f32,
                        y1: y1 as f32,
                        layer,
                    });
                }
            }
        }
    }
}

/// Generate the procedural 2-layer thumbnail segments for `pattern`.
pub fn generate_pattern_segs(pattern: &str) -> Vec<PatternSeg> {
    let mut out = Vec::new();
    let (lo, hi) = (0.04, 0.96);
    match pattern {
        "gyroid" => {
            let scale = 2.0 * TAU;
            for (z, layer) in [(0.25_f64, 0u8), (1.05_f64, 1u8)] {
                let (sz, cz) = z.sin_cos();
                add_marching_squares(&mut out, 28, lo, hi, layer, |x, y| {
                    let (sx, cx) = (x * scale).sin_cos();
                    let (sy, cy) = (y * scale).sin_cos();
                    sx * cy + sy * cz + sz * cx
                });
            }
        }
        "tpmsd" => {
            let scale = 1.75 * TAU;
            for (z, layer) in [(0.35_f64, 0u8), (1.15_f64, 1u8)] {
                let (sz, cz) = z.sin_cos();
                add_marching_squares(&mut out, 28, lo, hi, layer, |x, y| {
                    let (sx, cx) = (x * scale).sin_cos();
                    let (sy, cy) = (y * scale).sin_cos();
                    sx * sy * sz + sx * cy * cz + cx * sy * cz + cx * cy * sz
                });
            }
        }
        "tpmsfk" => {
            let scale = 1.45 * TAU;
            for (z, layer) in [(0.30_f64, 0u8), (1.05_f64, 1u8)] {
                let (sz, cz) = z.sin_cos();
                let c2z = cz * cz - sz * sz;
                add_marching_squares(&mut out, 32, lo, hi, layer, |x, y| {
                    let (sx, cx) = (x * scale).sin_cos();
                    let (sy, cy) = (y * scale).sin_cos();
                    let c2x = cx * cx - sx * sx;
                    let c2y = cy * cy - sy * sy;
                    c2x * sy * cz + c2y * sz * cx + c2z * sx * cy
                });
            }
        }
        "grid" => {
            add_family(&mut out, PI * 0.25, 0.22, 0.0, lo, hi, 1);
            add_family(&mut out, -PI * 0.25, 0.22, 0.0, lo, hi, 1);
        }
        "zig-zag" => {
            add_family(&mut out, -PI * 0.25, 0.20, 0.0, lo, hi, 0);
            add_zigzag(&mut out, PI * 0.25, 0.20, 0.0, lo, hi, 1);
        }
        "alignedrectilinear" => {
            add_family(&mut out, PI * 0.25, 0.17, 0.0, lo, hi, 1);
        }
        "line" => {
            add_family(&mut out, -PI * 0.25, 0.22, 0.0, 0.09, 0.91, 0);
            add_family(&mut out, PI * 0.25, 0.22, 0.0, 0.09, 0.91, 1);
        }
        "zigzag" => {
            add_zigzag(&mut out, PI * 0.25, 0.20, 0.0, lo, hi, 1);
        }
        "crosszag" => {
            add_zigzag(&mut out, PI * 0.25, 0.22, 0.11, lo, hi, 0);
            add_zigzag(&mut out, PI * 0.25, 0.22, 0.0, lo, hi, 1);
        }
        "lockedzag" => {
            // Outer skin band (dense cross-zag) + inner skeleton (sparser zig-zag) with overlap ring.
            let inner_lo = 0.24;
            let inner_hi = 0.76;
            // Subtle lock-ring frame separating skin & skeleton.
            for &(x0, y0, x1, y1) in &[
                (inner_lo, inner_lo, inner_hi, inner_lo),
                (inner_hi, inner_lo, inner_hi, inner_hi),
                (inner_hi, inner_hi, inner_lo, inner_hi),
                (inner_lo, inner_hi, inner_lo, inner_lo),
            ] {
                push_clipped(&mut out, x0, y0, x1, y1, lo, hi, 0);
            }
            // Outer skin bands (4 border strips around the inner core).
            let strips = [
                (lo, lo, hi, inner_lo + 0.03),
                (lo, inner_hi - 0.03, hi, hi),
                (lo, inner_lo, inner_lo + 0.03, inner_hi),
                (inner_hi - 0.03, inner_lo, hi, inner_hi),
            ];
            for (sx0, sy0, sx1, sy1) in strips {
                add_three_clipped_box(&mut out, 0.11, [0.0, 0.0, 0.0], sx0, sy0, sx1, sy1, 1);
            }
            // Inner sparser skeleton.
            add_zigzag(&mut out, PI * 0.25, 0.20, 0.0, inner_lo, inner_hi, 1);
        }
        "crosshatch" => {
            // Alternating layer-block directions with characteristic slight wave/jog transitions.
            add_family(&mut out, -PI * 0.25, 0.20, 0.05, lo, hi, 0);
            add_family(&mut out, PI * 0.25, 0.20, 0.0, lo, hi, 1);
            // Subtle transition cross ticks at cell centers.
            for &cx in &[0.28, 0.72] {
                for &cy in &[0.28, 0.72] {
                    push_clipped(&mut out, cx - 0.05, cy - 0.05, cx + 0.05, cy + 0.05, lo, hi, 0);
                }
            }
        }
        "2dlattice" => {
            // Paired parallel families shifting in opposite directions with Z.
            let sp = 0.26;
            add_family(&mut out, 0.0, sp, 0.03, lo, hi, 0);
            add_family(&mut out, 0.0, sp, sp - 0.03, lo, hi, 0);
            add_family(&mut out, 0.0, sp, 0.09, lo, hi, 1);
            add_family(&mut out, 0.0, sp, sp - 0.09, lo, hi, 1);
        }
        "triangles" => {
            add_family(&mut out, 0.0, 0.26, 0.0, lo, hi, 1);
            add_family(&mut out, TAU / 3.0, 0.26, 0.0, lo, hi, 1);
            add_family(&mut out, 2.0 * TAU / 3.0, 0.26, 0.0, lo, hi, 1);
        }
        "tri-hexagon" => {
            let sp = 0.30;
            add_family(&mut out, 0.0, sp, 0.0, lo, hi, 1);
            add_family(&mut out, TAU / 3.0, sp, 0.0, lo, hi, 1);
            add_family(&mut out, 2.0 * TAU / 3.0, sp, sp * 0.5, lo, hi, 1);
        }
        "cubic" => {
            let sp = 0.32;
            for i in 0..3 {
                let a = i as f64 * TAU / 3.0;
                add_family(&mut out, a, sp, 0.06, lo, hi, 0);
                add_family(&mut out, a, sp, 0.16, lo, hi, 1);
            }
        }
        "adaptivecubic" => {
            // Coarse cubic in the center, progressively finer cells near the outer boundary.
            add_three_clipped_box(&mut out, 0.44, [0.06, 0.06, 0.06], 0.24, 0.24, 0.76, 0.76, 1);
            add_three_clipped_box(&mut out, 0.44, [0.16, 0.16, 0.16], 0.24, 0.24, 0.76, 0.76, 0);
            // Outer fine ring (4 border strips).
            for (bx0, by0, bx1, by1) in [
                (lo, lo, hi, 0.24),
                (lo, 0.76, hi, hi),
                (lo, 0.24, 0.24, 0.76),
                (0.76, 0.24, hi, 0.76),
            ] {
                add_three_clipped_box(&mut out, 0.16, [0.04, 0.04, 0.04], bx0, by0, bx1, by1, 1);
            }
        }
        "supportcubic" => {
            // Dense cubic under the top edge, medium in middle, sparse below.
            add_three_clipped_box(&mut out, 0.14, [0.03, 0.03, 0.03], lo, lo, hi, 0.32, 1);
            add_three_clipped_box(&mut out, 0.26, [0.06, 0.06, 0.06], lo, 0.32, hi, 0.64, 1);
            add_three_clipped_box(&mut out, 0.44, [0.10, 0.10, 0.10], lo, 0.64, hi, hi, 1);
            add_three_clipped_box(&mut out, 0.44, [0.22, 0.22, 0.22], lo, 0.64, hi, hi, 0);
        }
        "honeycomb" => {
            let a = 0.145;
            let h = a * 3.0_f64.sqrt() * 0.5;
            let dx = 1.5 * a;
            let dy = 2.0 * h;
            for col in -1i32..=7 {
                for row in -1i32..=5 {
                    let cx = col as f64 * dx + 0.08;
                    let cy = row as f64 * dy + if col.rem_euclid(2) != 0 { h } else { 0.0 } + 0.06;
                    let mut verts = [(0.0, 0.0); 6];
                    for k in 0..6 {
                        let ang = k as f64 * TAU / 6.0;
                        verts[k] = (cx + a * ang.cos(), cy + a * ang.sin());
                    }
                    // Draw 3 unique edges per hex to avoid double-overdraw darkening.
                    for &(e0, e1) in &[(0, 1), (1, 2), (2, 3)] {
                        push_clipped(&mut out, verts[e0].0, verts[e0].1, verts[e1].0, verts[e1].1, lo, hi, 1);
                    }
                }
            }
        }
        "3dhoneycomb" => {
            // Orthogonal alternating trapezoid waves (narrow flats on back layer, wider on front).
            let add_trap = |out: &mut Vec<PatternSeg>, horiz: bool, flat: f64, layer: u8| {
                let period = 0.34;
                let amp = 0.075;
                for row in 0..4 {
                    let base = 0.13 + row as f64 * 0.25;
                    let sign = if row % 2 == 0 { 1.0 } else { -1.0 };
                    let mut pts = Vec::new();
                    for k in -1..=4 {
                        let u0 = k as f64 * period;
                        let slope = (period * 0.5 - flat) * 0.5;
                        pts.push((u0, base - amp * sign));
                        pts.push((u0 + flat, base - amp * sign));
                        pts.push((u0 + flat + slope, base + amp * sign));
                        pts.push((u0 + flat + slope + flat, base + amp * sign));
                    }
                    for w in pts.windows(2) {
                        if horiz {
                            push_clipped(out, w[0].0, w[0].1, w[1].0, w[1].1, lo, hi, layer);
                        } else {
                            push_clipped(out, w[0].1, w[0].0, w[1].1, w[1].0, lo, hi, layer);
                        }
                    }
                }
            };
            add_trap(&mut out, false, 0.06, 0);
            add_trap(&mut out, true, 0.11, 1);
        }
        "lightning" => {
            // Organic branching lightning trees rooted at walls reaching interior support points.
            let back_branches: &[((f64, f64), (f64, f64))] = &[
                ((0.06, 0.72), (0.34, 0.62)),
                ((0.34, 0.62), (0.50, 0.48)),
                ((0.94, 0.76), (0.68, 0.66)),
                ((0.68, 0.66), (0.56, 0.52)),
                ((0.50, 0.94), (0.48, 0.74)),
            ];
            for &((ax, ay), (bx, by)) in back_branches {
                push_clipped(&mut out, ax, ay, bx, by, lo, hi, 0);
            }
            let trunks: &[&[(f64, f64)]] = &[
                &[(0.06, 0.42), (0.24, 0.36), (0.38, 0.24), (0.48, 0.10)],
                &[(0.24, 0.36), (0.36, 0.44), (0.52, 0.34), (0.62, 0.18)],
                &[(0.38, 0.24), (0.26, 0.14)],
                &[(0.94, 0.48), (0.76, 0.40), (0.64, 0.26), (0.76, 0.12)],
                &[(0.76, 0.40), (0.60, 0.48), (0.48, 0.62)],
                &[(0.64, 0.26), (0.54, 0.16)],
                &[(0.14, 0.94), (0.28, 0.78), (0.42, 0.70), (0.56, 0.78)],
                &[(0.28, 0.78), (0.22, 0.62)],
                &[(0.84, 0.94), (0.74, 0.76), (0.82, 0.62)],
            ];
            for branch in trunks {
                for w in branch.windows(2) {
                    push_clipped(&mut out, w[0].0, w[0].1, w[1].0, w[1].1, lo, hi, 1);
                }
            }
        }
        "hilbertcurve" => {
            // Exact order-3 Hilbert space-filling curve (8 x 8 = 64 points).
            fn d2xy(n: usize, mut d: usize) -> (usize, usize) {
                let (mut x, mut y) = (0usize, 0usize);
                let mut s = 1usize;
                while s < n {
                    let rx = 1 & (d / 2);
                    let ry = 1 & (d ^ rx);
                    if ry == 0 {
                        if rx == 1 {
                            x = s - 1 - x;
                            y = s - 1 - y;
                        }
                        std::mem::swap(&mut x, &mut y);
                    }
                    x += s * rx;
                    y += s * ry;
                    d /= 4;
                    s *= 2;
                }
                (x, y)
            }
            let n = 8usize;
            let pad = 0.08;
            let step = (1.0 - 2.0 * pad) / (n - 1) as f64;
            let pt = |d: usize| -> (f64, f64) {
                let (ix, iy) = d2xy(n, d);
                (pad + ix as f64 * step, pad + iy as f64 * step)
            };
            let mut prev = pt(0);
            for d in 1..(n * n) {
                let cur = pt(d);
                push_clipped(&mut out, prev.0, prev.1, cur.0, cur.1, lo, hi, 1);
                prev = cur;
            }
        }
        "archimedeanchords" => {
            let steps = 160usize;
            let max_theta = 4.6 * TAU;
            let mut prev = (0.5, 0.5);
            for i in 1..=steps {
                let theta = max_theta * (i as f64 / steps as f64);
                let r = 0.015 + 0.0155 * theta;
                let cur = (0.5 + r * theta.cos(), 0.5 + r * theta.sin());
                push_clipped(&mut out, prev.0, prev.1, cur.0, cur.1, lo, hi, 1);
                prev = cur;
            }
        }
        "octagramspiral" => {
            // Continuous 8-pointed star spiral expanding from center.
            let turns = 4usize;
            let vertices_per_turn = 16usize;
            let total = turns * vertices_per_turn;
            let mut prev = (0.5, 0.5);
            for i in 1..=total {
                let t = i as f64 / total as f64;
                let ang = i as f64 * (TAU / vertices_per_turn as f64);
                let base_r = 0.06 + 0.58 * t;
                let r = if i % 2 == 0 { base_r } else { base_r * 0.52 };
                let cur = (0.5 + r * ang.cos(), 0.5 + r * ang.sin());
                push_clipped(&mut out, prev.0, prev.1, cur.0, cur.1, lo, hi, 1);
                prev = cur;
            }
        }
        "concentric" => {
            for &r in &[0.42, 0.33, 0.24, 0.15, 0.06] {
                let (a, b) = (0.5 - r, 0.5 + r);
                push_clipped(&mut out, a, a, b, a, lo, hi, 1);
                push_clipped(&mut out, b, a, b, b, lo, hi, 1);
                push_clipped(&mut out, b, b, a, b, lo, hi, 1);
                push_clipped(&mut out, a, b, a, a, lo, hi, 1);
            }
        }
        _ => {
            add_family(&mut out, PI * 0.25, 0.22, 0.0, lo, hi, 1);
            add_family(&mut out, -PI * 0.25, 0.22, 0.0, lo, hi, 1);
        }
    }
    out
}

fn cached_pattern_segs(pattern: &str) -> &'static [PatternSeg] {
    static CACHE: OnceLock<HashMap<&'static str, Vec<PatternSeg>>> = OnceLock::new();
    let map = CACHE.get_or_init(|| {
        INFILL_META
            .iter()
            .map(|m| (m.value, generate_pattern_segs(m.value)))
            .collect()
    });
    map.get(pattern).map(Vec::as_slice).unwrap_or(&[])
}

// ===========================================================================
// Widget & Shaders
// ===========================================================================

script_mod! {
    use mod.prelude.fab.*
    use mod.widgets.*

    mod.draw.DrawInfillBox = mod.std.set_type_default() do #(DrawInfillBox::script_shader(vm)){
        ..mod.draw.DrawQuad
        fill_color: vec4(0.14, 0.15, 0.17, 1.0)
        border_color: vec4(1.0, 1.0, 1.0, 0.08)
        border_w: 1.0
        radius: 4.0
        pixel: fn() {
            let sdf = Sdf2d.viewport(self.pos * self.rect_size)
            sdf.box(0.5, 0.5, self.rect_size.x - 1.0, self.rect_size.y - 1.0, self.radius)
            sdf.fill_keep(self.fill_color)
            if self.border_w > 0.01 {
                sdf.stroke(self.border_color, self.border_w)
            }
            return sdf.result
        }
    }

    mod.widgets.FabInfillBrowserBase = #(FabInfillBrowser::register_widget(vm))
    mod.widgets.FabInfillBrowser = set_type_default() do mod.widgets.FabInfillBrowserBase{
        width: Fill
        height: Fit
        draw_box: mod.draw.DrawInfillBox{}
        draw_line: mod.draw.DrawHandlePrim{}
        draw_label: mod.draw.DrawText{
            color: fab.color_text
            text_style: theme.font_regular{ font_size: 8.8 }
        }
        draw_note: mod.draw.DrawText{
            color: fab.color_text_dim
            text_style: theme.font_regular{ font_size: fab.font_size_small }
        }
        color_card: fab.color_field
        color_card_hover: fab.color_field_hover
        color_well: fab.color_panel_sub
        color_border: fab.color_border
        color_accent: theme.color_focus
        color_choice_on: fab.color_choice_on
        color_text: fab.color_text
        color_text_dim: fab.color_text_dim
        color_text_active: fab.color_text_active
        color_ink_well: fab.color_text_well
        color_ink_well_dim: fab.color_text_well_dim
    }
}

#[derive(Script, ScriptHook, Debug)]
#[repr(C)]
pub struct DrawInfillBox {
    #[deref]
    draw_super: DrawQuad,
    #[live]
    fill_color: Vec4f,
    #[live]
    border_color: Vec4f,
    #[live]
    border_w: f32,
    #[live]
    radius: f32,
}

#[derive(Clone, Debug, Default)]
pub enum InfillBrowserAction {
    Selected(String),
    #[default]
    None,
}

/// Metrics of the inline visual infill pattern browser.
const TILE_MIN_W: f64 = 74.0;
const TILE_H: f64 = 84.0;
const TILE_GAP: f64 = 5.0;
const WELL_SIZE: f64 = 44.0;
const WELL_TOP: f64 = 6.0;
const LABEL_TOP: f64 = 53.0;
const LABEL_PAD_X: f64 = 4.0;
const LABEL_PAD_BOTTOM: f64 = 5.0;
const LABEL_LINE_GAP: f64 = 1.0;
const NOTE_TOP_GAP: f64 = 6.0;
const NOTE_H: f64 = 26.0;

#[derive(Script, ScriptHook, Widget)]
pub struct FabInfillBrowser {
    #[uid]
    uid: WidgetUid,
    #[walk]
    walk: Walk,
    #[redraw]
    #[live]
    draw_box: DrawInfillBox,
    #[live]
    draw_line: DrawHandlePrim,
    #[live]
    draw_label: DrawText,
    #[live]
    draw_note: DrawText,
    #[live]
    color_card: Vec4f,
    #[live]
    color_card_hover: Vec4f,
    #[live]
    color_well: Vec4f,
    #[live]
    color_border: Vec4f,
    #[live]
    color_accent: Vec4f,
    #[live]
    color_choice_on: Vec4f,
    #[live]
    color_text: Vec4f,
    #[live]
    color_text_dim: Vec4f,
    #[live]
    color_text_active: Vec4f,
    #[live]
    color_ink_well: Vec4f,
    #[live]
    color_ink_well_dim: Vec4f,

    /// Accessible control name (e.g. `"Infill Pattern"`).
    #[rust]
    control_name: String,
    /// Allowed `(value, label)` pairs (all 24 for global/parts; restricted for a settings box if any).
    #[rust]
    allowed: Vec<(&'static str, &'static str)>,
    /// Currently selected pattern value (`""` when mixed or unknown).
    #[rust]
    selected: String,
    /// True when the setting is overridden locally (vs inherited from global/profile).
    #[rust]
    marked: bool,
    /// True when multi-selected parts disagree on the pattern.
    #[rust]
    mixed: bool,
    /// True when the control is read-only/locked.
    #[rust]
    disabled: bool,
    /// Active Slicer search query (if matching pattern names, filters across all 24).
    #[rust]
    search_query: String,
    /// Hovered pattern index into `visible_patterns()`.
    #[rust]
    hover_tile: Option<usize>,
    /// Pressed pattern index into `visible_patterns()`.
    #[rust]
    down_tile: Option<usize>,
    /// Layout cache updated on each draw (shared with hit-testing and semantics).
    #[rust]
    tile_rects: Vec<(&'static str, &'static str, Rect)>,
    #[rust]
    last_cols: usize,
    #[rust]
    last_rect: Rect,
    #[redraw]
    #[rust]
    area: Area,
}

/// Compute the ordered list of patterns visible for the given filter state.
pub fn visible_patterns_for(
    allowed: &[(&'static str, &'static str)],
    search_query: &str,
) -> Vec<&'static InfillMeta> {
    let is_allowed = |v: &str| allowed.is_empty() || allowed.iter().any(|(av, _)| *av == v);
    let q = search_query.trim().to_lowercase();
    if !q.is_empty() && any_pattern_matches(&q) {
        return INFILL_META
            .iter()
            .filter(|m| {
                is_allowed(m.value)
                    && (m.label.to_lowercase().contains(&q)
                        || m.value.to_lowercase().contains(&q)
                        || m.note.to_lowercase().contains(&q))
            })
            .collect();
    }
    INFILL_META.iter().filter(|m| is_allowed(m.value)).collect()
}

/// Fit a single line of text within `max_w` logical pixels, truncating with an ellipsis only
/// when necessary so tile labels never overflow their borders.
fn fit_line(cx: &mut Cx2d, draw: &DrawText, text: &str, max_w: f64) -> String {
    let width = |cx: &mut Cx2d, s: &str| draw.prepare_single_line_run(cx, s).map(|r| r.width_in_lpxs as f64).unwrap_or(0.0);
    if width(cx, text) <= max_w {
        return text.to_string();
    }
    if width(cx, "…") > max_w {
        return String::new();
    }
    let mut out = text.to_string();
    while !out.is_empty() && width(cx, &format!("{out}…")) > max_w {
        out.pop();
    }
    out.push('…');
    out
}

impl FabInfillBrowser {
    /// Update the browser's displayed state from `FabSlicerRows`.
    pub fn sync_state(
        &mut self,
        cx: &mut Cx,
        control_name: &str,
        allowed: Vec<(&'static str, &'static str)>,
        selected: &str,
        marked: bool,
        mixed: bool,
        disabled: bool,
        search_query: &str,
    ) {
        let changed = self.control_name != control_name
            || self.allowed != allowed
            || self.selected != selected
            || self.marked != marked
            || self.mixed != mixed
            || self.disabled != disabled
            || self.search_query != search_query;
        if !changed {
            return;
        }
        self.control_name = control_name.to_string();
        self.allowed = allowed;
        self.selected = selected.to_string();
        self.marked = marked;
        self.mixed = mixed;
        self.disabled = disabled;
        self.search_query = search_query.to_string();
        self.redraw(cx);
    }

    pub fn selected_action(&self, actions: &Actions) -> Option<String> {
        if let InfillBrowserAction::Selected(v) = actions.find_widget_action(self.widget_uid()).cast() {
            Some(v)
        } else {
            None
        }
    }

    /// Ordered patterns currently displayed in the grid.
    pub fn visible_patterns(&self) -> Vec<&'static InfillMeta> {
        visible_patterns_for(&self.allowed, &self.search_query)
    }

    fn tile_part_key(value: &str) -> u64 {
        let mut h = 0x494e_4650_0000_0000_u64;
        for b in value.bytes() {
            h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
        }
        h
    }

    fn emit_select(&mut self, cx: &mut Cx, value: &str) {
        if self.disabled {
            return;
        }
        self.selected = value.to_string();
        self.mixed = false;
        cx.widget_action(self.widget_uid(), InfillBrowserAction::Selected(value.to_string()));
        self.redraw(cx);
    }

    fn compute_layout(&self, origin: Vec2d, width: f64, items: &[&'static InfillMeta]) -> (Vec<(&'static str, &'static str, Rect)>, usize, f64) {
        let width = width.max(160.0);
        let cols = (((width + TILE_GAP) / (TILE_MIN_W + TILE_GAP)).floor() as usize).clamp(2, 5);
        let tile_w = (width - TILE_GAP * (cols - 1) as f64) / cols as f64;
        let mut tiles = Vec::with_capacity(items.len());
        for (i, m) in items.iter().enumerate() {
            let col = i % cols;
            let row = i / cols;
            let x = origin.x + col as f64 * (tile_w + TILE_GAP);
            let y = origin.y + row as f64 * (TILE_H + TILE_GAP);
            tiles.push((m.value, m.label, Rect { pos: dvec2(x, y), size: dvec2(tile_w, TILE_H) }));
        }
        let rows = items.len().div_ceil(cols).max(1);
        let grid_h = rows as f64 * TILE_H + rows.saturating_sub(1) as f64 * TILE_GAP;
        let total_h = grid_h + NOTE_TOP_GAP + NOTE_H;
        (tiles, cols, total_h)
    }

    fn draw_pattern_preview(&mut self, cx: &mut Cx2d, well: Rect, pattern: &str, selected: bool, hovered: bool) {
        let segs = cached_pattern_segs(pattern);
        if segs.is_empty() {
            return;
        }
        let pad = 3.0;
        let x0 = well.pos.x + pad;
        let y0 = well.pos.y + pad;
        let w = (well.size.x - 2.0 * pad).max(4.0);
        let h = (well.size.y - 2.0 * pad).max(4.0);

        // Two-layer colors: subtle translucent lower Z-slice + crisp foreground active slice.
        let fg_base = if selected {
            self.color_text_active
        } else if hovered {
            vec4(
                (self.color_ink_well.x + self.color_text_active.x) * 0.5,
                (self.color_ink_well.y + self.color_text_active.y) * 0.5,
                (self.color_ink_well.z + self.color_text_active.z) * 0.5,
                0.96,
            )
        } else {
            vec4(self.color_ink_well.x, self.color_ink_well.y, self.color_ink_well.z, 0.88)
        };
        let bg_layer = if selected {
            vec4(self.color_accent.x, self.color_accent.y, self.color_accent.z, 0.42)
        } else {
            vec4(self.color_ink_well_dim.x, self.color_ink_well_dim.y, self.color_ink_well_dim.z, 0.34)
        };
        let alpha_mul = if self.disabled { 0.45 } else { 1.0 };
        let bg_col = vec4(bg_layer.x, bg_layer.y, bg_layer.z, bg_layer.w * alpha_mul);
        let fg_col = vec4(fg_base.x, fg_base.y, fg_base.z, fg_base.w * alpha_mul);

        for pass in 0..=1u8 {
            let (col, width) = if pass == 0 { (bg_col, 1.0) } else { (fg_col, if selected { 1.35 } else { 1.15 }) };
            for seg in segs {
                if seg.layer != pass {
                    continue;
                }
                let a = dvec2(x0 + seg.x0 as f64 * w, y0 + seg.y0 as f64 * h);
                let b = dvec2(x0 + seg.x1 as f64 * w, y0 + seg.y1 as f64 * h);
                self.draw_line.set_segment(cx, a, b, width, col);
            }
        }
    }
}

impl Widget for FabInfillBrowser {
    fn semantics(&self, _cx: &Cx, node: &mut a11y_tree::Node) {
        node.role = a11y_tree::Role::RadioGroup;
        let name = if self.control_name.is_empty() { "Infill Pattern" } else { self.control_name.as_str() };
        makepad_platform::a11y::set_string(&mut node.name, name);
        let val = if self.mixed {
            "Mixed"
        } else {
            pattern_meta(&self.selected).map(|m| m.label).unwrap_or(self.selected.as_str())
        };
        makepad_platform::a11y::set_string(&mut node.value, val);
        node.states.set(a11y_tree::States::DISABLED, self.disabled);
    }

    fn semantics_parts(&self, _cx: &Cx, out: &mut Vec<(u64, Option<u64>, a11y_tree::Node)>) {
        let total = self.tile_rects.len() as u32;
        for (i, &(val, label, rect)) in self.tile_rects.iter().enumerate() {
            let mut node = a11y_tree::Node {
                role: a11y_tree::Role::Radio,
                bounds: makepad_platform::a11y::semantic_rect(rect),
                pos_in_set: i as u32 + 1,
                set_size: total,
                actions: a11y_tree::Actions::PRESS | a11y_tree::Actions::SELECT,
                ..Default::default()
            };
            let sel = !self.mixed && self.selected == val;
            node.states.set(a11y_tree::States::SELECTED, sel);
            node.states.set(a11y_tree::States::DISABLED, self.disabled);
            let cname = if self.control_name.is_empty() { "Infill Pattern" } else { self.control_name.as_str() };
            makepad_platform::a11y::set_string(&mut node.name, &format!("{cname} {label}"));
            out.push((Self::tile_part_key(val), None, node));
        }
    }

    fn handle_action(&mut self, cx: &mut Cx, request: &a11y_tree::ActionRequest, _scope: &mut Scope) -> a11y_tree::ActionResult {
        use a11y_tree::{ActionResult, Actions};
        if !matches!(request.action, Actions::PRESS | Actions::SELECT | Actions::TOGGLE) {
            return ActionResult::Unhandled;
        }
        let Some(key) = cx.a11y.action_part_key(request.node) else {
            return ActionResult::Unsupported;
        };
        if self.disabled {
            return ActionResult::Unsupported;
        }
        if let Some(&(val, _, _)) = self.tile_rects.iter().find(|&&(v, _, _)| Self::tile_part_key(v) == key) {
            self.emit_select(cx, val);
            return ActionResult::Handled;
        }
        ActionResult::Unsupported
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        match event.hits(cx, self.area) {
            Hit::FingerHoverIn(fe) | Hit::FingerHoverOver(fe) => {
                let new_tile = self.tile_rects.iter().position(|(_, _, r)| r.contains(fe.abs));
                let hand = !self.disabled && new_tile.is_some();
                cx.set_cursor(if hand { MouseCursor::Hand } else { MouseCursor::Default });
                if new_tile != self.hover_tile {
                    self.hover_tile = new_tile;
                    self.redraw(cx);
                }
            }
            Hit::FingerHoverOut(_) => {
                if self.hover_tile.is_some() {
                    self.hover_tile = None;
                    self.redraw(cx);
                }
            }
            Hit::FingerDown(fe) => {
                if fe.is_primary_hit() && !self.disabled {
                    if let Some(idx) = self.tile_rects.iter().position(|(_, _, r)| r.contains(fe.abs)) {
                        self.down_tile = Some(idx);
                        cx.set_key_focus(self.area);
                        self.redraw(cx);
                    }
                }
            }
            Hit::FingerUp(fe) => {
                let pressed = self.down_tile.take();
                if let Some(idx) = pressed {
                    if !self.disabled && fe.is_over {
                        if let Some(&(val, _, rect)) = self.tile_rects.get(idx) {
                            if rect.contains(fe.abs) {
                                self.emit_select(cx, val);
                                return;
                            }
                        }
                    }
                    self.redraw(cx);
                }
            }
            Hit::KeyDown(ke) if !self.disabled => {
                if self.tile_rects.is_empty() {
                    return;
                }
                let cur = self.tile_rects.iter().position(|&(v, _, _)| v == self.selected);
                let cols = self.last_cols.max(1);
                let len = self.tile_rects.len();
                let next = match ke.key_code {
                    KeyCode::ArrowRight => Some(cur.map_or(0, |i| (i + 1).min(len - 1))),
                    KeyCode::ArrowLeft => Some(cur.map_or(0, |i| i.saturating_sub(1))),
                    KeyCode::ArrowDown => Some(cur.map_or(0, |i| (i + cols).min(len - 1))),
                    KeyCode::ArrowUp => Some(cur.map_or(0, |i| i.saturating_sub(cols))),
                    _ => None,
                };
                if let Some(idx) = next {
                    if let Some(&(val, _, _)) = self.tile_rects.get(idx) {
                        if val != self.selected {
                            self.emit_select(cx, val);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let items = self.visible_patterns();
        cx.begin_turtle(
            Walk { width: walk.width, height: Size::fit(), margin: walk.margin, ..walk },
            Layout::flow_down(),
        );
        let inner = cx.turtle().inner_rect();
        let avail_w = inner.size.x.max(160.0);
        let (tiles, cols, total_h) = self.compute_layout(inner.pos, avail_w, &items);
        let rect = cx.walk_turtle(Walk::fixed(avail_w, total_h));
        let (tiles, cols, _) = if (rect.pos - inner.pos).length() > 0.1 || (rect.size.x - avail_w).abs() > 0.1 {
            self.compute_layout(rect.pos, rect.size.x.max(160.0), &items)
        } else {
            (tiles, cols, total_h)
        };
        self.tile_rects = tiles;
        self.last_cols = cols;
        self.last_rect = rect;

        // 1. Draw pattern cards + procedural vector thumbnails.
        let tile_rects = self.tile_rects.clone();
        for (idx, (val, _label, r)) in tile_rects.into_iter().enumerate() {
            let selected = !self.mixed && self.selected == val;
            let hovered = !self.disabled && self.hover_tile == Some(idx);
            let down = !self.disabled && self.down_tile == Some(idx);
            let meta = items[idx];

            // Outer card frame.
            self.draw_box.radius = 5.0;
            if selected {
                let wash_a = if self.marked { 0.18 } else { 0.12 };
                self.draw_box.fill_color = vec4(
                    self.color_card.x * (1.0 - wash_a) + self.color_accent.x * wash_a,
                    self.color_card.y * (1.0 - wash_a) + self.color_accent.y * wash_a,
                    self.color_card.z * (1.0 - wash_a) + self.color_accent.z * wash_a,
                    1.0,
                );
                let border_a = if self.marked { 0.95 } else { 0.62 };
                self.draw_box.border_color = vec4(self.color_accent.x, self.color_accent.y, self.color_accent.z, border_a);
                self.draw_box.border_w = if self.marked { 1.5 } else { 1.15 };
            } else if down {
                self.draw_box.fill_color = self.color_choice_on;
                self.draw_box.border_color = vec4(self.color_accent.x, self.color_accent.y, self.color_accent.z, 0.5);
                self.draw_box.border_w = 1.0;
            } else if hovered {
                self.draw_box.fill_color = self.color_card_hover;
                self.draw_box.border_color = vec4(self.color_border.x, self.color_border.y, self.color_border.z, 0.65);
                self.draw_box.border_w = 1.0;
            } else {
                self.draw_box.fill_color = self.color_card;
                self.draw_box.border_color = vec4(self.color_border.x, self.color_border.y, self.color_border.z, 0.30);
                self.draw_box.border_w = 0.75;
            }
            self.draw_box.draw_abs(cx, r);

            // Inner dark preview square.
            let well_s = WELL_SIZE.min(r.size.x - 10.0).max(24.0);
            let well = Rect {
                pos: dvec2(r.pos.x + (r.size.x - well_s) * 0.5, r.pos.y + WELL_TOP),
                size: dvec2(well_s, well_s),
            };
            self.draw_box.radius = 3.5;
            self.draw_box.fill_color = self.color_well;
            self.draw_box.border_color = if selected {
                vec4(self.color_accent.x, self.color_accent.y, self.color_accent.z, 0.40)
            } else {
                vec4(self.color_border.x, self.color_border.y, self.color_border.z, 0.28)
            };
            self.draw_box.border_w = 0.75;
            self.draw_box.draw_abs(cx, well);

            // Procedural 2-layer pattern lines inside `well`.
            self.draw_pattern_preview(cx, well, val, selected, hovered);

            // Centered pattern label beneath the well: measure and lay out each line explicitly
            // so 1-line and 2-line names sit comfortably inside the card without overflowing.
            self.draw_label.color = if self.disabled {
                vec4(self.color_text_dim.x, self.color_text_dim.y, self.color_text_dim.z, 0.5)
            } else if selected {
                self.color_text_active
            } else if hovered {
                self.color_text
            } else if !self.marked {
                self.color_text_dim
            } else {
                self.color_text
            };
            let max_w = (r.size.x - 2.0 * LABEL_PAD_X).max(8.0);
            let label_box_h = (r.size.y - LABEL_TOP - LABEL_PAD_BOTTOM).max(10.0);
            let measured: Vec<(String, f64, f64)> = meta
                .short_label
                .split('\n')
                .map(|raw| {
                    let text = fit_line(cx, &self.draw_label, raw, max_w);
                    let sz = self.draw_label.layout(cx, 0.0, 0.0, None, false, Align::default(), &text).size_in_lpxs;
                    (text, sz.width as f64, sz.height as f64)
                })
                .collect();
            let total_text_h: f64 = measured.iter().map(|(_, _, h)| *h).sum::<f64>()
                + LABEL_LINE_GAP * measured.len().saturating_sub(1) as f64;
            let mut ly = r.pos.y + LABEL_TOP + ((label_box_h - total_text_h) * 0.5).max(0.0);
            for (text, tw, th) in measured {
                let lx = r.pos.x + LABEL_PAD_X + ((max_w - tw) * 0.5).max(0.0);
                self.draw_label.draw_abs(cx, dvec2(lx, ly), &text);
                ly += th + LABEL_LINE_GAP;
            }
        }

        // 2. Live info caption strip beneath the grid (hovered pattern or currently selected).
        let note_y = rect.pos.y + rect.size.y - NOTE_H;
        let note_rect = Rect {
            pos: dvec2(rect.pos.x, note_y),
            size: dvec2(rect.size.x, NOTE_H),
        };
        let shown_meta = self
            .hover_tile
            .and_then(|i| items.get(i).copied())
            .or_else(|| (!self.mixed).then(|| pattern_meta(&self.selected)).flatten());
        let caption = match shown_meta {
            Some(m) => format!("{} — {}", m.label, m.note),
            None if self.mixed => "Mixed — selected objects use different infill patterns".to_string(),
            None => "Pick an infill pattern".to_string(),
        };
        self.draw_note.color = if self.hover_tile.is_some() { self.color_text } else { self.color_text_dim };
        self.draw_note.draw_walk(
            cx,
            Walk::abs_rect(Rect {
                pos: dvec2(note_rect.pos.x + 2.0, note_rect.pos.y + 1.0),
                size: dvec2((note_rect.size.x - 4.0).max(8.0), (note_rect.size.y - 2.0).max(10.0)),
            }),
            Align { x: 0.0, y: 0.0 },
            &caption,
        );

        cx.end_turtle_with_area(&mut self.area);
        DrawStep::done()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fab_plate::{print_setting, SettingKind};

    #[test]
    fn every_sparse_infill_pattern_has_metadata_and_valid_procedural_preview() {
        let setting = print_setting("sparse_infill_pattern").expect("sparse_infill_pattern setting");
        let SettingKind::Choice(choices) = setting.kind else {
            panic!("expected choice setting");
        };
        assert_eq!(INFILL_META.len(), choices.len(), "visual browser covers all {} sparse patterns", choices.len());
        for &(value, label) in choices {
            let meta = pattern_meta(value).unwrap_or_else(|| panic!("missing metadata for {value}"));
            assert_eq!(meta.label, label, "label matches PRINT_SETTINGS for {value}");
            assert!(!meta.note.is_empty(), "note present for {value}");
            let segs = generate_pattern_segs(value);
            assert!(
                segs.len() >= 4,
                "pattern {value} generated non-trivial preview ({} segments)",
                segs.len()
            );
            for s in &segs {
                assert!(
                    s.x0.is_finite() && s.y0.is_finite() && s.x1.is_finite() && s.y1.is_finite(),
                    "finite coords for {value}"
                );
                assert!(
                    s.x0 >= 0.0 && s.x0 <= 1.0 && s.y0 >= 0.0 && s.y0 <= 1.0
                        && s.x1 >= 0.0 && s.x1 <= 1.0 && s.y1 >= 0.0 && s.y1 <= 1.0,
                    "clipped to [0, 1]^2 for {value}: {s:?}"
                );
            }
        }
    }

    #[test]
    fn browser_shows_all_24_patterns_and_filters_by_search() {
        assert_eq!(visible_patterns_for(&[], "").len(), 24);
        let found: Vec<&str> = visible_patterns_for(&[], "tpms")
            .into_iter()
            .map(|m| m.value)
            .collect();
        assert_eq!(found, vec!["tpmsd", "tpmsfk"]);
    }

    #[test]
    fn slicer_infill_browser_renders_all_patterns_without_tabs_and_emits_setting() {
        use crate::api::PartAction;
        use crate::ui::shell::tests::PartTest;
        let mut test = PartTest::new(|vm| {
            crate::script_mod(vm);
            let value = vm.eval(script! { mod.widgets.FabSlicerPanel{} });
            WidgetRef::script_from_value(vm, value)
        });
        test.state.borrow_mut().ui.screen = 1 << crate::ui::editors::Editor::Slicer as u64;
        test.draw_sized(dvec2(380.0, 1100.0));

        // 1. Visual browser renders all 24 patterns directly with no category tabs.
        let gyroid_node = test.named("Infill Pattern Gyroid");
        assert!(gyroid_node.bounds.w > 40.0 && gyroid_node.bounds.h >= TILE_H as f32 - 0.5, "Gyroid card laid out: {:?}", gyroid_node.bounds);
        let hex = test.named("Infill Pattern Honeycomb");
        assert!(hex.bounds.w > 40.0 && hex.bounds.h >= TILE_H as f32 - 0.5, "Honeycomb card immediately visible: {:?}", hex.bounds);
        let octagram = test.named("Infill Pattern Octagram spiral");
        assert!(octagram.bounds.w > 40.0 && octagram.bounds.h >= TILE_H as f32 - 0.5, "Octagram spiral card immediately visible: {:?}", octagram.bounds);

        // 2. Clicking the Honeycomb card directly commits `sparse_infill_pattern = "honeycomb"`.
        let hex_pos = dvec2(hex.bounds.x as f64 + hex.bounds.w as f64 * 0.5, hex.bounds.y as f64 + hex.bounds.h as f64 * 0.5);
        let mut pick_acts = Vec::new();
        for (i, ev) in [
            Event::MouseDown(MouseDownEvent { abs: hex_pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: KeyModifiers::default(), handled: Default::default(), time: 1.0 }),
            Event::MouseUp(MouseUpEvent { abs: hex_pos, button: MouseButton::PRIMARY, window_id: WindowId(1, 1), modifiers: KeyModifiers::default(), time: 1.01 }),
        ].into_iter().enumerate() {
            let _ = i;
            let actions = test.cx.capture_actions(|cx| {
                test.root.handle_event(cx, &ev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
            });
            for a in &actions {
                if let Some(pa) = a.downcast_ref::<PartAction>() {
                    pick_acts.push(pa.clone());
                }
            }
            if !actions.is_empty() {
                let follow = test.cx.capture_actions(|cx| {
                    let aev = Event::Actions(actions);
                    test.root.handle_event(cx, &aev, &mut Scope::with_data(&mut *test.state.borrow_mut()));
                });
                for a in &follow {
                    if let Some(pa) = a.downcast_ref::<PartAction>() {
                        pick_acts.push(pa.clone());
                    }
                }
            }
        }
        assert!(
            pick_acts.iter().any(|a| matches!(
                a,
                PartAction::SetPlateSetting { key, value }
                    if key == "sparse_infill_pattern" && value.as_deref() == Some("honeycomb")
            )),
            "clicking Honeycomb tile emits SetPlateSetting(honeycomb): {pick_acts:?}"
        );
    }
}
