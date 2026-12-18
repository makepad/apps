//! Instant procedural mesh preview for sketch extrusions while dragging bevel, chamfer,
//! height, or taper handles. Avoids B-rep worker stalls during live mouse movement; the
//! exact B-rep solid is built once on release.

use fab::api::{ShapeKind, SketchSpline};
use fab_plate::RenderMesh;

const ARC_SEGS: usize = 6;
const CIRCLE_SEGS: usize = 64;
const RECT_ARC_SEGS: usize = 8;
const TWIST_Z_SEGS: usize = 12;

fn rot_xy(v: [f64; 2], sn: f64, cs: f64) -> [f64; 2] {
    [v[0] * cs - v[1] * sn, v[0] * sn + v[1] * cs]
}

#[derive(Clone, Copy)]
struct BasePt {
    p: [f64; 2],
    sharp: bool,
}

#[derive(Clone, Copy)]
struct Slot {
    /// Original 2D vertex on the base (z0) CCW loop.
    p: [f64; 2],
    /// Miter vector pointing OUTWARD (`p - mv * d` moves inward by perpendicular distance `d`).
    mv: [f64; 2],
    /// Outward unit 2D normal of this slot's wall face (smooth bisector for smooth vertices,
    /// incoming/outgoing edge normal for sharp-corner slots).
    n_xy: [f64; 2],
    /// Index into the unique 2D loop vertices (used to emit cap polygons without duplicates).
    loop_idx: usize,
}

/// Transform an unplaced plate-frame preview mesh (`extrude_mesh` output, equivalent to
/// `TO_PRINTER * model`) through the part's actual `model_to_plate` affine matrix so moved,
/// rotated, or scaled sketch extrusions preview accurately in place. No-op when `to_plate` is
/// already the unplaced `TO_PRINTER` transform.
pub fn place_mesh(mesh: &mut RenderMesh, to_plate: &[[f64; 4]; 3]) {
    // `FROM_PRINTER` maps unplaced plate `(x, y, z)` back to model `(x, z, -y)`.
    // Composing `A = to_plate * FROM_PRINTER`:
    //   col 0 = to_plate.col0, col 1 = -to_plate.col2, col 2 = to_plate.col1, col 3 = to_plate.col3
    let a = [
        [to_plate[0][0], -to_plate[0][2], to_plate[0][1], to_plate[0][3]],
        [to_plate[1][0], -to_plate[1][2], to_plate[1][1], to_plate[1][3]],
        [to_plate[2][0], -to_plate[2][2], to_plate[2][1], to_plate[2][3]],
    ];
    let is_identity = (a[0][0] - 1.0).abs() < 1e-7
        && a[0][1].abs() < 1e-7
        && a[0][2].abs() < 1e-7
        && a[0][3].abs() < 1e-7
        && a[1][0].abs() < 1e-7
        && (a[1][1] - 1.0).abs() < 1e-7
        && a[1][2].abs() < 1e-7
        && a[1][3].abs() < 1e-7
        && a[2][0].abs() < 1e-7
        && a[2][1].abs() < 1e-7
        && (a[2][2] - 1.0).abs() < 1e-7
        && a[2][3].abs() < 1e-7;
    if is_identity {
        return;
    }
    for p in &mut mesh.positions {
        let (x, y, z) = (p[0] as f64, p[1] as f64, p[2] as f64);
        *p = [
            (a[0][0] * x + a[0][1] * y + a[0][2] * z + a[0][3]) as f32,
            (a[1][0] * x + a[1][1] * y + a[1][2] * z + a[1][3]) as f32,
            (a[2][0] * x + a[2][1] * y + a[2][2] * z + a[2][3]) as f32,
        ];
    }
    // Cofactor matrix of the 3x3 linear block `M` satisfies `C^T M = det(M) I`, so
    // `n' = normalize(sign(det) * C * n)` is the exact outward inverse-transpose normal.
    let c00 = a[1][1] * a[2][2] - a[1][2] * a[2][1];
    let c01 = -(a[1][0] * a[2][2] - a[1][2] * a[2][0]);
    let c02 = a[1][0] * a[2][1] - a[1][1] * a[2][0];
    let c10 = -(a[0][1] * a[2][2] - a[0][2] * a[2][1]);
    let c11 = a[0][0] * a[2][2] - a[0][2] * a[2][0];
    let c12 = -(a[0][0] * a[2][1] - a[0][1] * a[2][0]);
    let c20 = a[0][1] * a[1][2] - a[0][2] * a[1][1];
    let c21 = -(a[0][0] * a[1][2] - a[0][2] * a[1][0]);
    let c22 = a[0][0] * a[1][1] - a[0][1] * a[1][0];
    let det = a[0][0] * c00 + a[0][1] * c01 + a[0][2] * c02;
    let sgn = if det < 0.0 { -1.0 } else { 1.0 };
    for n in &mut mesh.normals {
        let (x, y, z) = (n[0] as f64, n[1] as f64, n[2] as f64);
        let nx = (c00 * x + c01 * y + c02 * z) * sgn;
        let ny = (c10 * x + c11 * y + c12 * z) * sgn;
        let nz = (c20 * x + c21 * y + c22 * z) * sgn;
        let l = (nx * nx + ny * ny + nz * nz).sqrt();
        if l > 1e-12 {
            *n = [(nx / l) as f32, (ny / l) as f32, (nz / l) as f32];
        }
    }
    if det < 0.0 {
        for tri in mesh.indices.chunks_exact_mut(3) {
            tri.swap(1, 2);
        }
    }
}

/// Build an instant watertight preview mesh (plate mm) for `SketchMake::Extrude`.
/// Returns `None` if the outline is degenerate so the caller can fall back.
#[allow(clippy::too_many_arguments)]
pub fn extrude_mesh(
    spline: &SketchSpline,
    height: f64,
    top: f64,
    bottom: f64,
    top_chamfer: bool,
    bottom_chamfer: bool,
    taper: [f64; 2],
    twist: f64,
) -> Option<RenderMesh> {
    if let Some(ref text) = spline.text {
        return extrude_text_mesh(spline, text, height, top, bottom, top_chamfer, bottom_chamfer);
    }
    if !spline.closed
        || !height.is_finite()
        || height <= 1e-4
        || !taper[0].is_finite()
        || !taper[1].is_finite()
        || taper[0] <= 1e-3
        || taper[1] <= 1e-3
        || !twist.is_finite()
    {
        return None;
    }
    let (tw_sn, tw_cs) = twist.to_radians().sin_cos();
    let twisted = twist.abs() > 1e-3;
    let mut base = extract_base_loop(spline)?;
    if signed_area(&base) < 0.0 {
        base.reverse();
    }
    let area = signed_area(&base);
    if area <= 1e-6 || base.len() < 3 {
        return None;
    }

    let c = fab::tools::sketch::centre(&spline.points);
    let z0 = spline.z;
    let z1 = z0 + height;

    let n = base.len();
    let mut edge_normals = Vec::with_capacity(n);
    for i in 0..n {
        let a = base[i].p;
        let b = base[(i + 1) % n].p;
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let len = dx.hypot(dy);
        if len <= 1e-9 {
            return None;
        }
        // CCW loop: outward normal is right-hand perpendicular (dy, -dx).
        edge_normals.push([dy / len, -dx / len]);
    }

    let mut miters = Vec::with_capacity(n);
    for i in 0..n {
        let n_in = edge_normals[(i + n - 1) % n];
        let n_out = edge_normals[i];
        let mx = n_in[0] + n_out[0];
        let my = n_in[1] + n_out[1];
        let ml = mx.hypot(my);
        let mv = if ml > 1e-9 {
            let ux = mx / ml;
            let uy = my / ml;
            let denom = (ux * n_in[0] + uy * n_in[1]).max(0.35);
            let scale = (1.0 / denom).min(2.5);
            [ux * scale, uy * scale]
        } else {
            n_out
        };
        miters.push(mv);
    }

    // Clamp bevel sizes so top and bottom never cross in Z and inset loops never flip edges.
    let (mut r_bot, mut r_top) = (bottom.max(0.0), top.max(0.0));
    let sum = r_bot + r_top;
    if sum > height * 0.96 && sum > 1e-9 {
        let f = height * 0.96 / sum;
        r_bot *= f;
        r_top *= f;
    }

    let max_bot_inset = safe_max_inset(&base, &miters, c, 1.0);
    let max_top_inset = safe_max_inset(&base, &miters, c, taper[0].min(taper[1]));

    // Build slots around the loop: sharp corners emit two co-located slots (one per face normal)
    // so flat walls keep razor-sharp creases while staying 100% watertight.
    let mut slots: Vec<Slot> = Vec::with_capacity(n * 2);
    for i in 0..n {
        let n_in = edge_normals[(i + n - 1) % n];
        let n_out = edge_normals[i];
        let dot = n_in[0] * n_out[0] + n_in[1] * n_out[1];
        let is_sharp = base[i].sharp || dot < 0.707;
        if is_sharp {
            slots.push(Slot { p: base[i].p, mv: miters[i], n_xy: n_in, loop_idx: i });
            slots.push(Slot { p: base[i].p, mv: miters[i], n_xy: n_out, loop_idx: i });
        } else {
            let nx = n_in[0] + n_out[0];
            let ny = n_in[1] + n_out[1];
            let nl = nx.hypot(ny).max(1e-9);
            slots.push(Slot {
                p: base[i].p,
                mv: miters[i],
                n_xy: [nx / nl, ny / nl],
                loop_idx: i,
            });
        }
    }

    // Per-vertex wall geometry and clamped bevel reach (shared across co-located sharp-corner
    // slots so every ring stays 100% watertight even on asymmetric tapered polygons).
    struct VertexWall {
        phi_bot: f64,
        phi_top: f64,
        d_bot: f64,
        rb: f64,
        d_top: f64,
        rt: f64,
        /// Z where the straight/tapered side wall starts above z0.
        z_wall_lo: f64,
        /// Z where the straight/tapered side wall ends below z1.
        z_wall_hi: f64,
        /// Bottom cap 2D point for this loop vertex.
        bot_cap_xy: [f64; 2],
        /// Top cap 2D point for this loop vertex.
        top_cap_xy: [f64; 2],
    }

    let mut vwalls = Vec::with_capacity(n);
    for i in 0..n {
        let p = base[i].p;
        let mv = miters[i];
        let n_in = edge_normals[(i + n - 1) % n];
        let n_out = edge_normals[i];
        let bx = n_in[0] + n_out[0];
        let by = n_in[1] + n_out[1];
        let bl = bx.hypot(by).max(1e-9);
        let bisector = [bx / bl, by / bl];
        let rel = [p[0] - c[0], p[1] - c[1]];
        let slope = (rel[0] * (taper[0] - 1.0) * bisector[0] + rel[1] * (taper[1] - 1.0) * bisector[1]) / height;
        let inv = 1.0 / (1.0 + slope * slope).sqrt();
        let nz = -slope * inv;

        let phi_bot = (-nz).clamp(-0.99, 0.99).acos();
        let phi_top = nz.clamp(-0.99, 0.99).acos();
        let tan_bot = (phi_bot * 0.5).tan().max(1e-4);
        let tan_top = (phi_top * 0.5).tan().max(1e-4);

        let (d_bot, rb, z_wall_lo) = if r_bot <= 1e-4 {
            (0.0, 0.0, z0)
        } else if bottom_chamfer {
            let d = r_bot.min(max_bot_inset).min(height * 0.48);
            (d, d, z0 + d)
        } else {
            let max_rb_z = (height * 0.48) / (1.0 - phi_bot.cos()).max(1e-4);
            let max_rb_in = max_bot_inset / tan_bot;
            let rb = r_bot.min(max_rb_z).min(max_rb_in);
            let d = rb * tan_bot;
            let dz = rb * (1.0 - phi_bot.cos());
            (d, rb, z0 + dz)
        };

        let (d_top, rt, z_wall_hi) = if r_top <= 1e-4 {
            (0.0, 0.0, z1)
        } else if top_chamfer {
            let d = r_top.min(max_top_inset).min(height * 0.48);
            (d, d, z1 - d)
        } else {
            let max_rt_z = (height * 0.48) / (1.0 - phi_top.cos()).max(1e-4);
            let max_rt_in = max_top_inset / tan_top;
            let rt = r_top.min(max_rt_z).min(max_rt_in);
            let d = rt * tan_top;
            let dz = rt * (1.0 - phi_top.cos());
            (d, rt, z1 - dz)
        };

        let bot_cap_xy = [p[0] - mv[0] * d_bot, p[1] - mv[1] * d_bot];
        let top_rel = rot_xy([rel[0] * taper[0], rel[1] * taper[1]], tw_sn, tw_cs);
        let top_corner = [c[0] + top_rel[0], c[1] + top_rel[1]];
        let top_mv = rot_xy(mv, tw_sn, tw_cs);
        let top_cap_xy = [top_corner[0] - top_mv[0] * d_top, top_corner[1] - top_mv[1] * d_top];

        vwalls.push(VertexWall {
            phi_bot,
            phi_top,
            d_bot,
            rb,
            d_top,
            rt,
            z_wall_lo,
            z_wall_hi: z_wall_hi.max(z_wall_lo),
            bot_cap_xy,
            top_cap_xy,
        });
    }

    // Per-slot wall shading normals (sharp-corner slots keep their own face normal).
    let slot_normals: Vec<(f64, f64)> = slots
        .iter()
        .map(|s| {
            let rel = [s.p[0] - c[0], s.p[1] - c[1]];
            let slope = (rel[0] * (taper[0] - 1.0) * s.n_xy[0] + rel[1] * (taper[1] - 1.0) * s.n_xy[1]) / height;
            let inv = 1.0 / (1.0 + slope * slope).sqrt();
            (inv, -slope * inv)
        })
        .collect();

    // Helper: wall position at any z in [z0, z1] for slot index `si` (linear ruled loft
    // matching `m.brep.loft` degree-1 skinning between base and scaled+rotated top).
    let wall_pos = |si: usize, z: f64| -> [f64; 3] {
        let s = &slots[si];
        let u = ((z - z0) / height).clamp(0.0, 1.0);
        let top_rel = rot_xy([(s.p[0] - c[0]) * taper[0], (s.p[1] - c[1]) * taper[1]], tw_sn, tw_cs);
        let top_p = [c[0] + top_rel[0], c[1] + top_rel[1]];
        [s.p[0] + (top_p[0] - s.p[0]) * u, s.p[1] + (top_p[1] - s.p[1]) * u, z]
    };

    // Precompute the smooth/creased strip rings. Each strip is a contiguous sequence of
    // `(positions, normals)` rings sharing vertices smoothly across adjacent rings in that strip;
    // separate strips break shading cleanly (flat caps, chamfer facets, side wall).
    type Ring = Vec<([f32; 3], [f32; 3])>;
    let mut strips: Vec<Vec<Ring>> = Vec::new();
    let sn = slots.len();

    let push_f32 = |p: [f64; 3], nrm: [f64; 3]| -> ([f32; 3], [f32; 3]) {
        let len = (nrm[0] * nrm[0] + nrm[1] * nrm[1] + nrm[2] * nrm[2]).sqrt().max(1e-12);
        (
            [p[0] as f32, p[1] as f32, p[2] as f32],
            [(nrm[0] / len) as f32, (nrm[1] / len) as f32, (nrm[2] / len) as f32],
        )
    };

    // 1. Bottom bevel strip (if any)
    if r_bot > 1e-4 {
        if bottom_chamfer {
            let mut r0 = Vec::with_capacity(sn);
            let mut r1 = Vec::with_capacity(sn);
            for si in 0..sn {
                let s = &slots[si];
                let w = &vwalls[s.loop_idx];
                let p0 = [w.bot_cap_xy[0], w.bot_cap_xy[1], z0];
                let p1 = wall_pos(si, w.z_wall_lo);
                // Outward normal of the chamfer bevel strip: perpendicular to tangent along strip
                // in the (n_xy, z) plane.
                let dz = p1[2] - p0[2];
                let dr = (p1[0] - p0[0]) * s.n_xy[0] + (p1[1] - p0[1]) * s.n_xy[1];
                let nrm = [s.n_xy[0] * dz, s.n_xy[1] * dz, -dr];
                r0.push(push_f32(p0, nrm));
                r1.push(push_f32(p1, nrm));
            }
            strips.push(vec![r0, r1]);
        } else {
            let mut rings = Vec::with_capacity(ARC_SEGS + 1);
            for k in 0..=ARC_SEGS {
                let frac = k as f64 / ARC_SEGS as f64;
                let mut ring = Vec::with_capacity(sn);
                for si in 0..sn {
                    let s = &slots[si];
                    let w = &vwalls[s.loop_idx];
                    let psi = w.phi_bot * frac;
                    let inset = w.d_bot - w.rb * psi.sin();
                    let dz = w.rb * (1.0 - psi.cos());
                    let p = if k == ARC_SEGS {
                        wall_pos(si, w.z_wall_lo)
                    } else {
                        [s.p[0] - s.mv[0] * inset, s.p[1] - s.mv[1] * inset, z0 + dz]
                    };
                    let nrm = [s.n_xy[0] * psi.sin(), s.n_xy[1] * psi.sin(), -psi.cos()];
                    ring.push(push_f32(p, nrm));
                }
                rings.push(ring);
            }
            strips.push(rings);
        }
    }

    // 2. Main side wall strip (between z_wall_lo and z_wall_hi; subdivided along Z when twisted)
    {
        let z_segs = if twisted { TWIST_Z_SEGS } else { 1 };
        let mut rings = Vec::with_capacity(z_segs + 1);
        for k in 0..=z_segs {
            let frac = k as f64 / z_segs as f64;
            let mut ring = Vec::with_capacity(sn);
            for si in 0..sn {
                let s = &slots[si];
                let w = &vwalls[s.loop_idx];
                let z = w.z_wall_lo + (w.z_wall_hi - w.z_wall_lo) * frac;
                let u = ((z - z0) / height).clamp(0.0, 1.0);
                let (n_horiz, nz) = slot_normals[si];
                let n_xy = if twisted {
                    let (sn_u, cs_u) = (twist * u).to_radians().sin_cos();
                    rot_xy(s.n_xy, sn_u, cs_u)
                } else {
                    s.n_xy
                };
                let nrm = [n_xy[0] * n_horiz, n_xy[1] * n_horiz, nz];
                ring.push(push_f32(wall_pos(si, z), nrm));
            }
            rings.push(ring);
        }
        strips.push(rings);
    }

    // 3. Top bevel strip (if any)
    if r_top > 1e-4 {
        if top_chamfer {
            let mut r0 = Vec::with_capacity(sn);
            let mut r1 = Vec::with_capacity(sn);
            for si in 0..sn {
                let s = &slots[si];
                let w = &vwalls[s.loop_idx];
                let n_top = rot_xy(s.n_xy, tw_sn, tw_cs);
                let p0 = wall_pos(si, w.z_wall_hi);
                let p1 = [w.top_cap_xy[0], w.top_cap_xy[1], z1];
                let dz = p1[2] - p0[2];
                let dr = (p1[0] - p0[0]) * n_top[0] + (p1[1] - p0[1]) * n_top[1];
                let nrm = [n_top[0] * dz, n_top[1] * dz, -dr];
                r0.push(push_f32(p0, nrm));
                r1.push(push_f32(p1, nrm));
            }
            strips.push(vec![r0, r1]);
        } else {
            let mut rings = Vec::with_capacity(ARC_SEGS + 1);
            for k in 0..=ARC_SEGS {
                let frac = k as f64 / ARC_SEGS as f64;
                let mut ring = Vec::with_capacity(sn);
                for si in 0..sn {
                    let s = &slots[si];
                    let w = &vwalls[s.loop_idx];
                    let psi = w.phi_top * (1.0 - frac);
                    let inset = w.d_top - w.rt * psi.sin();
                    let dz = w.rt * (1.0 - psi.cos());
                    let rel = [s.p[0] - c[0], s.p[1] - c[1]];
                    let top_rel = rot_xy([rel[0] * taper[0], rel[1] * taper[1]], tw_sn, tw_cs);
                    let top_corner = [c[0] + top_rel[0], c[1] + top_rel[1]];
                    let mv_top = rot_xy(s.mv, tw_sn, tw_cs);
                    let n_top = rot_xy(s.n_xy, tw_sn, tw_cs);
                    let p = if k == 0 {
                        wall_pos(si, w.z_wall_hi)
                    } else {
                        [top_corner[0] - mv_top[0] * inset, top_corner[1] - mv_top[1] * inset, z1 - dz]
                    };
                    let nrm = [n_top[0] * psi.sin(), n_top[1] * psi.sin(), psi.cos()];
                    ring.push(push_f32(p, nrm));
                }
                rings.push(ring);
            }
            strips.push(rings);
        }
    }

    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut normals: Vec<[f32; 3]> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();

    // Emit quads for each strip, skipping zero-width bridge quads between co-located sharp-corner slots.
    for strip in &strips {
        let base_idx = positions.len() as u32;
        for ring in strip {
            for &(p, nrm) in ring {
                positions.push(p);
                normals.push(nrm);
            }
        }
        let rows = strip.len();
        for r in 0..rows.saturating_sub(1) {
            let row0 = base_idx + (r * sn) as u32;
            let row1 = base_idx + ((r + 1) * sn) as u32;
            for si in 0..sn {
                let sj = (si + 1) % sn;
                if slots[si].loop_idx == slots[sj].loop_idx {
                    continue;
                }
                let a = row0 + si as u32;
                let b = row0 + sj as u32;
                let d = row1 + sj as u32;
                let e = row1 + si as u32;
                indices.extend_from_slice(&[a, b, d, a, d, e]);
            }
        }
    }

    // 4. Flat bottom cap (z = z0, normal -Z) and top cap (z = z1, normal +Z) from unique loop vertices.
    let bot_loop: Vec<[f64; 2]> = vwalls.iter().map(|w| w.bot_cap_xy).collect();
    let top_loop: Vec<[f64; 2]> = vwalls.iter().map(|w| w.top_cap_xy).collect();

    emit_cap(&bot_loop, z0, false, &mut positions, &mut normals, &mut indices);
    emit_cap(&top_loop, z1, true, &mut positions, &mut normals, &mut indices);

    if indices.is_empty() {
        return None;
    }
    if let Some(pl) = spline.plane {
        for p in &mut positions {
            let q = pl.to_plate([p[0] as f64, p[1] as f64], p[2] as f64);
            *p = [q[0] as f32, q[1] as f32, q[2] as f32];
        }
        for n in &mut normals {
            let q = [
                pl.u[0] * n[0] as f64 + pl.v[0] * n[1] as f64 + pl.normal[0] * n[2] as f64,
                pl.u[1] * n[0] as f64 + pl.v[1] * n[1] as f64 + pl.normal[1] * n[2] as f64,
                pl.u[2] * n[0] as f64 + pl.v[2] * n[1] as f64 + pl.normal[2] * n[2] as f64,
            ];
            *n = [q[0] as f32, q[1] as f32, q[2] as f32];
        }
    }
    Some(RenderMesh { positions, normals, indices })
}

/// Instant procedural watertight mesh preview for extruded text (outer glyph loops + holes) with
/// top/bottom fillets or chamfers, supporting both positive/negative heights and 3D workplanes.
fn extrude_text_mesh(
    spline: &SketchSpline,
    text: &fab::api::SketchText,
    height: f64,
    top: f64,
    bottom: f64,
    top_chamfer: bool,
    bottom_chamfer: bool,
) -> Option<RenderMesh> {
    if !height.is_finite() || height.abs() <= 1e-4 {
        return None;
    }
    let regions = text.glyph_regions();
    if regions.is_empty() {
        return None;
    }
    let (z0, h_abs) = if height < 0.0 { (spline.z + height, -height) } else { (spline.z, height) };
    let z1 = z0 + h_abs;

    let (mut r_bot, mut r_top) = (bottom.max(0.0), top.max(0.0));
    let sum = r_bot + r_top;
    if sum > h_abs * 0.96 && sum > 1e-9 {
        let f = h_abs * 0.96 / sum;
        r_bot *= f;
        r_top *= f;
    }

    let push_f32 = |p: [f64; 3], nrm: [f64; 3]| -> ([f32; 3], [f32; 3]) {
        let len = (nrm[0] * nrm[0] + nrm[1] * nrm[1] + nrm[2] * nrm[2]).sqrt().max(1e-12);
        (
            [p[0] as f32, p[1] as f32, p[2] as f32],
            [(nrm[0] / len) as f32, (nrm[1] / len) as f32, (nrm[2] / len) as f32],
        )
    };

    let clean_loop_pts = |raw: &[[f64; 2]]| -> Vec<[f64; 2]> {
        let mut pts: Vec<[f64; 2]> = Vec::with_capacity(raw.len());
        for &p in raw {
            if pts.last().is_none_or(|prev| (prev[0] - p[0]).hypot(prev[1] - p[1]) > 1e-4) {
                pts.push(p);
            }
        }
        while pts.len() > 2 && (pts[0][0] - pts[pts.len() - 1][0]).hypot(pts[0][1] - pts[pts.len() - 1][1]) <= 1e-4 {
            pts.pop();
        }
        pts
    };

    let build_loop_geom = |pts: &[[f64; 2]]| -> Option<(Vec<[f64; 2]>, Vec<[f64; 2]>, Vec<Slot>, f64)> {
        let n = pts.len();
        if n < 3 {
            return None;
        }
        let mut edge_normals = Vec::with_capacity(n);
        for i in 0..n {
            let a = pts[i];
            let b = pts[(i + 1) % n];
            let dx = b[0] - a[0];
            let dy = b[1] - a[1];
            let len = dx.hypot(dy);
            if len <= 1e-9 {
                return None;
            }
            // Right-hand normal points outward from solid material for BOTH CCW outer and CW hole.
            edge_normals.push([dy / len, -dx / len]);
        }
        let mut miters = Vec::with_capacity(n);
        for i in 0..n {
            let n_in = edge_normals[(i + n - 1) % n];
            let n_out = edge_normals[i];
            let mx = n_in[0] + n_out[0];
            let my = n_in[1] + n_out[1];
            let ml = mx.hypot(my);
            let mv = if ml > 1e-9 {
                let ux = mx / ml;
                let uy = my / ml;
                let denom = (ux * n_in[0] + uy * n_in[1]).max(0.4);
                let scale = (1.0 / denom).min(2.2);
                [ux * scale, uy * scale]
            } else {
                n_out
            };
            miters.push(mv);
        }
        let mut max_d = f64::INFINITY;
        for i in 0..n {
            let j = (i + 1) % n;
            let ex = pts[j][0] - pts[i][0];
            let ey = pts[j][1] - pts[i][1];
            let len2 = ex * ex + ey * ey;
            let shrink = (miters[i][0] - miters[j][0]) * ex + (miters[i][1] - miters[j][1]) * ey;
            if shrink > 1e-9 {
                max_d = max_d.min(0.85 * len2 / shrink);
            }
        }
        let mut slots = Vec::with_capacity(n * 2);
        for i in 0..n {
            let n_in = edge_normals[(i + n - 1) % n];
            let n_out = edge_normals[i];
            let dot = n_in[0] * n_out[0] + n_in[1] * n_out[1];
            if dot < 0.85 {
                slots.push(Slot { p: pts[i], mv: miters[i], n_xy: n_in, loop_idx: i });
                slots.push(Slot { p: pts[i], mv: miters[i], n_xy: n_out, loop_idx: i });
            } else {
                let nx = n_in[0] + n_out[0];
                let ny = n_in[1] + n_out[1];
                let nl = nx.hypot(ny).max(1e-9);
                slots.push(Slot { p: pts[i], mv: miters[i], n_xy: [nx / nl, ny / nl], loop_idx: i });
            }
        }
        Some((edge_normals, miters, slots, max_d.max(0.0)))
    };

    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut normals: Vec<[f32; 3]> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    let half_pi = std::f64::consts::FRAC_PI_2;

    for r in &regions {
        let outer = clean_loop_pts(&r.outer);
        let Some((_, outer_miters, outer_slots, outer_max_d)) = build_loop_geom(&outer) else {
            continue;
        };
        let mut holes_geom = Vec::with_capacity(r.holes.len());
        let mut region_max_d = outer_max_d;
        for h in &r.holes {
            let hpts = clean_loop_pts(h);
            if let Some((_, hm, hs, hmd)) = build_loop_geom(&hpts) {
                region_max_d = region_max_d.min(hmd);
                holes_geom.push((hpts, hm, hs));
            }
        }
        let (lo, hi) = r.bounds();
        region_max_d = region_max_d.min(((hi[0] - lo[0]).min(hi[1] - lo[1]) * 0.45).max(0.0));
        let d_bot = r_bot.min(region_max_d).min(h_abs * 0.48);
        let d_top = r_top.min(region_max_d).min(h_abs * 0.48);
        let z_wall_lo = z0 + d_bot;
        let z_wall_hi = (z1 - d_top).max(z_wall_lo);

        let emit_wall_and_bevels = |slots: &[Slot],
                                    positions: &mut Vec<[f32; 3]>,
                                    normals: &mut Vec<[f32; 3]>,
                                    indices: &mut Vec<u32>| {
            let sn = slots.len();
            let mut strips: Vec<Vec<Vec<([f32; 3], [f32; 3])>>> = Vec::new();
            if d_bot > 1e-4 {
                if bottom_chamfer {
                    let mut r0 = Vec::with_capacity(sn);
                    let mut r1 = Vec::with_capacity(sn);
                    for s in slots {
                        let p0 = [s.p[0] - s.mv[0] * d_bot, s.p[1] - s.mv[1] * d_bot, z0];
                        let p1 = [s.p[0], s.p[1], z_wall_lo];
                        let nrm = [s.n_xy[0], s.n_xy[1], -1.0];
                        r0.push(push_f32(p0, nrm));
                        r1.push(push_f32(p1, nrm));
                    }
                    strips.push(vec![r0, r1]);
                } else {
                    let mut rings = Vec::with_capacity(ARC_SEGS + 1);
                    for k in 0..=ARC_SEGS {
                        let psi = half_pi * (k as f64 / ARC_SEGS as f64);
                        let inset = d_bot * (1.0 - psi.sin());
                        let dz = d_bot * (1.0 - psi.cos());
                        let mut ring = Vec::with_capacity(sn);
                        for s in slots {
                            let p = [s.p[0] - s.mv[0] * inset, s.p[1] - s.mv[1] * inset, z0 + dz];
                            let nrm = [s.n_xy[0] * psi.sin(), s.n_xy[1] * psi.sin(), -psi.cos()];
                            ring.push(push_f32(p, nrm));
                        }
                        rings.push(ring);
                    }
                    strips.push(rings);
                }
            }
            {
                let mut r0 = Vec::with_capacity(sn);
                let mut r1 = Vec::with_capacity(sn);
                for s in slots {
                    let nrm = [s.n_xy[0], s.n_xy[1], 0.0];
                    r0.push(push_f32([s.p[0], s.p[1], z_wall_lo], nrm));
                    r1.push(push_f32([s.p[0], s.p[1], z_wall_hi], nrm));
                }
                strips.push(vec![r0, r1]);
            }
            if d_top > 1e-4 {
                if top_chamfer {
                    let mut r0 = Vec::with_capacity(sn);
                    let mut r1 = Vec::with_capacity(sn);
                    for s in slots {
                        let p0 = [s.p[0], s.p[1], z_wall_hi];
                        let p1 = [s.p[0] - s.mv[0] * d_top, s.p[1] - s.mv[1] * d_top, z1];
                        let nrm = [s.n_xy[0], s.n_xy[1], 1.0];
                        r0.push(push_f32(p0, nrm));
                        r1.push(push_f32(p1, nrm));
                    }
                    strips.push(vec![r0, r1]);
                } else {
                    let mut rings = Vec::with_capacity(ARC_SEGS + 1);
                    for k in 0..=ARC_SEGS {
                        let psi = half_pi * (1.0 - k as f64 / ARC_SEGS as f64);
                        let inset = d_top * (1.0 - psi.sin());
                        let dz = d_top * (1.0 - psi.cos());
                        let mut ring = Vec::with_capacity(sn);
                        for s in slots {
                            let p = [s.p[0] - s.mv[0] * inset, s.p[1] - s.mv[1] * inset, z1 - dz];
                            let nrm = [s.n_xy[0] * psi.sin(), s.n_xy[1] * psi.sin(), psi.cos()];
                            ring.push(push_f32(p, nrm));
                        }
                        rings.push(ring);
                    }
                    strips.push(rings);
                }
            }
            for strip in &strips {
                let base_idx = positions.len() as u32;
                for ring in strip {
                    for &(p, nrm) in ring {
                        positions.push(p);
                        normals.push(nrm);
                    }
                }
                for row in 0..strip.len().saturating_sub(1) {
                    let row0 = base_idx + (row * sn) as u32;
                    let row1 = base_idx + ((row + 1) * sn) as u32;
                    for si in 0..sn {
                        let sj = (si + 1) % sn;
                        if slots[si].loop_idx == slots[sj].loop_idx {
                            continue;
                        }
                        let a = row0 + si as u32;
                        let b = row0 + sj as u32;
                        let d = row1 + sj as u32;
                        let e = row1 + si as u32;
                        indices.extend_from_slice(&[a, b, d, a, d, e]);
                    }
                }
            }
        };

        emit_wall_and_bevels(&outer_slots, &mut positions, &mut normals, &mut indices);
        for (_, _, hs) in &holes_geom {
            emit_wall_and_bevels(hs, &mut positions, &mut normals, &mut indices);
        }

        let inset_pts = |pts: &[[f64; 2]], miters: &[[f64; 2]], d: f64| -> Vec<[f64; 2]> {
            pts.iter().zip(miters).map(|(p, mv)| [p[0] - mv[0] * d, p[1] - mv[1] * d]).collect()
        };

        for (z, up, d) in [(z0, false, d_bot), (z1, true, d_top)] {
            let mut cap = r.clone();
            cap.outer = inset_pts(&outer, &outer_miters, d);
            cap.holes = holes_geom.iter().map(|(hpts, hm, _)| inset_pts(hpts, hm, d)).collect();
            let (pts, tris) = cap.triangulate();
            if tris.is_empty() {
                // If an aggressive bevel drag collapses the inset polygon, fall back to the
                // original cap so the preview stays solid while dragging.
                let (pts, tris) = r.triangulate();
                let base = positions.len() as u32;
                let nrm = [0.0f32, 0.0, if up { 1.0 } else { -1.0 }];
                for p in &pts {
                    positions.push([p[0] as f32, p[1] as f32, z as f32]);
                    normals.push(nrm);
                }
                for [a, b, c] in tris {
                    if up {
                        indices.extend_from_slice(&[base + a, base + b, base + c]);
                    } else {
                        indices.extend_from_slice(&[base + a, base + c, base + b]);
                    }
                }
            } else {
                let base = positions.len() as u32;
                let nrm = [0.0f32, 0.0, if up { 1.0 } else { -1.0 }];
                for p in &pts {
                    positions.push([p[0] as f32, p[1] as f32, z as f32]);
                    normals.push(nrm);
                }
                for [a, b, c] in tris {
                    if up {
                        indices.extend_from_slice(&[base + a, base + b, base + c]);
                    } else {
                        indices.extend_from_slice(&[base + a, base + c, base + b]);
                    }
                }
            }
        }
    }

    if indices.is_empty() {
        return None;
    }
    if let Some(pl) = spline.plane {
        for p in &mut positions {
            let q = pl.to_plate([p[0] as f64, p[1] as f64], p[2] as f64);
            *p = [q[0] as f32, q[1] as f32, q[2] as f32];
        }
        for n in &mut normals {
            let q = [
                pl.u[0] * n[0] as f64 + pl.v[0] * n[1] as f64 + pl.normal[0] * n[2] as f64,
                pl.u[1] * n[0] as f64 + pl.v[1] * n[1] as f64 + pl.normal[1] * n[2] as f64,
                pl.u[2] * n[0] as f64 + pl.v[2] * n[1] as f64 + pl.normal[2] * n[2] as f64,
            ];
            *n = [q[0] as f32, q[1] as f32, q[2] as f32];
        }
    }
    Some(RenderMesh { positions, normals, indices })
}

fn extract_base_loop(spline: &SketchSpline) -> Option<Vec<BasePt>> {
    if spline.text.is_some() {
        return None;
    }
    let mut pts: Vec<BasePt> = if let Some(shape) = spline.shape {
        let (sn, cs) = shape.turn.to_radians().sin_cos();
        let place = |p: [f64; 2]| [
            shape.center[0] + p[0] * cs - p[1] * sn,
            shape.center[1] + p[0] * sn + p[1] * cs,
        ];
        match shape.kind {
            ShapeKind::Circle => {
                let (rx, ry) = shape.radii();
                if rx <= 1e-6 || ry <= 1e-6 {
                    return None;
                }
                (0..CIRCLE_SEGS)
                    .map(|i| {
                        let a = std::f64::consts::TAU * i as f64 / CIRCLE_SEGS as f64;
                        BasePt { p: place([rx * a.cos(), ry * a.sin()]), sharp: false }
                    })
                    .collect()
            }
            ShapeKind::Rect => {
                let (hw, hh) = (shape.size[0].abs() * 0.5, shape.size[1].abs() * 0.5);
                if hw <= 1e-6 || hh <= 1e-6 {
                    return None;
                }
                let r = shape.corner.clamp(0.0, hw.min(hh) * 0.999);
                if r <= 1e-6 {
                    [[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]]
                        .into_iter()
                        .map(|p| BasePt { p: place(p), sharp: true })
                        .collect()
                } else {
                    let mut out = Vec::with_capacity(4 * (RECT_ARC_SEGS + 1));
                    for (cx, cy, a0) in [
                        (hw - r, -hh + r, -90.0f64),
                        (hw - r, hh - r, 0.0),
                        (-hw + r, hh - r, 90.0),
                        (-hw + r, -hh + r, 180.0),
                    ] {
                        for k in 0..=RECT_ARC_SEGS {
                            let a = (a0 + 90.0 * k as f64 / RECT_ARC_SEGS as f64).to_radians();
                            out.push(BasePt {
                                p: place([cx + r * a.cos(), cy + r * a.sin()]),
                                sharp: false,
                            });
                        }
                    }
                    out
                }
            }
            ShapeKind::Polygon | ShapeKind::Star => {
                spline.points.iter().map(|&p| BasePt { p, sharp: true }).collect()
            }
            ShapeKind::Arc | ShapeKind::Spiral => {
                return None;
            }
        }
    } else if spline.has_curves() {
        let n = spline.points.len();
        let per = 12usize;
        let mut out = Vec::with_capacity(n * per);
        let tangents: Vec<([f64; 2], [f64; 2])> = (0..n)
            .map(|i| fab_model::sketch::vertex_tangents(&spline.points, &spline.handles, spline.smooth, true, i))
            .collect();
        for i in 0..n {
            let j = (i + 1) % n;
            let (p1, p2) = (spline.points[i], spline.points[j]);
            let h1 = fab_model::sketch::vertex_handle(&spline.handles, i, spline.smooth);
            let h2 = fab_model::sketch::vertex_handle(&spline.handles, j, spline.smooth);
            let sharp_i = h1[1] < 0.999;
            if h1[0].abs() < 1e-4 && h1[1] < 1e-4 && h2[0].abs() < 1e-4 && h2[1] < 1e-4 {
                out.push(BasePt { p: p1, sharp: true });
                continue;
            }
            let m1 = tangents[i].1;
            let m2 = tangents[j].0;
            let b1 = [p1[0] + m1[0] / 3.0, p1[1] + m1[1] / 3.0];
            let b2 = [p2[0] - m2[0] / 3.0, p2[1] - m2[1] / 3.0];
            for k in 0..per {
                let t = k as f64 / per as f64;
                let u = 1.0 - t;
                let (u2, t2) = (u * u, t * t);
                let (w0, w1, w2, w3) = (u2 * u, 3.0 * u2 * t, 3.0 * u * t2, t2 * t);
                let p = [
                    w0 * p1[0] + w1 * b1[0] + w2 * b2[0] + w3 * p2[0],
                    w0 * p1[1] + w1 * b1[1] + w2 * b2[1] + w3 * p2[1],
                ];
                out.push(BasePt { p, sharp: k == 0 && sharp_i });
            }
        }
        out
    } else {
        spline.points.iter().map(|&p| BasePt { p, sharp: true }).collect()
    };

    // Deduplicate adjacent nearly-coincident points.
    let mut clean: Vec<BasePt> = Vec::with_capacity(pts.len());
    for pt in pts.drain(..) {
        if clean.last().is_none_or(|prev| (prev.p[0] - pt.p[0]).hypot(prev.p[1] - pt.p[1]) > 1e-5) {
            clean.push(pt);
        }
    }
    while clean.len() > 2 {
        let first = clean[0].p;
        let last = clean[clean.len() - 1].p;
        if (first[0] - last[0]).hypot(first[1] - last[1]) <= 1e-5 {
            clean.pop();
        } else {
            break;
        }
    }
    // Synthesized `ExtrudeRegion` loops (`shape.is_none() && !smooth`) carry curved arcs alongside
    // sharp junctions. Classify gently turning vertices (< ~23 deg, cos >= 0.92) as smooth after
    // deduplication so curved walls shade smoothly while sharp corners and arc cusps stay crisp.
    if spline.shape.is_none() && !spline.smooth && clean.len() >= 8 {
        let n = clean.len();
        let sharp_flags: Vec<bool> = (0..n)
            .map(|i| {
                let prev = clean[(i + n - 1) % n].p;
                let curr = clean[i].p;
                let next = clean[(i + 1) % n].p;
                let d0 = [curr[0] - prev[0], curr[1] - prev[1]];
                let d1 = [next[0] - curr[0], next[1] - curr[1]];
                let l0 = d0[0].hypot(d0[1]);
                let l1 = d1[0].hypot(d1[1]);
                if l0 > 1e-9 && l1 > 1e-9 {
                    (d0[0] * d1[0] + d0[1] * d1[1]) / (l0 * l1) < 0.92
                } else {
                    true
                }
            })
            .collect();
        for (pt, sharp) in clean.iter_mut().zip(sharp_flags) {
            pt.sharp = sharp;
        }
    }
    (clean.len() >= 3).then_some(clean)
}

fn signed_area(pts: &[BasePt]) -> f64 {
    let n = pts.len();
    let mut sum = 0.0;
    for i in 0..n {
        let a = pts[i].p;
        let b = pts[(i + 1) % n].p;
        sum += a[0] * b[1] - b[0] * a[1];
    }
    sum * 0.5
}

/// Largest uniform inward inset `d` at scale `scale` around `c` that keeps every edge
/// pointing in the same direction (prevents inverted faces on narrow/concave outlines).
fn safe_max_inset(base: &[BasePt], miters: &[[f64; 2]], c: [f64; 2], scale: f64) -> f64 {
    let n = base.len();
    let mut max_d = f64::INFINITY;
    for i in 0..n {
        let j = (i + 1) % n;
        let a = [c[0] + (base[i].p[0] - c[0]) * scale, c[1] + (base[i].p[1] - c[1]) * scale];
        let b = [c[0] + (base[j].p[0] - c[0]) * scale, c[1] + (base[j].p[1] - c[1]) * scale];
        let ex = b[0] - a[0];
        let ey = b[1] - a[1];
        let len2 = ex * ex + ey * ey;
        // Edge shrinks by `d * ((mv_i - mv_j) · edge_unit)` along its length.
        let shrink = (miters[i][0] - miters[j][0]) * ex + (miters[i][1] - miters[j][1]) * ey;
        if shrink > 1e-9 {
            max_d = max_d.min(0.95 * len2 / shrink);
        }
    }
    // Also bound by half of the scaled bounding box's shorter span.
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for pt in base {
        let p = [c[0] + (pt.p[0] - c[0]) * scale, c[1] + (pt.p[1] - c[1]) * scale];
        lo[0] = lo[0].min(p[0]);
        lo[1] = lo[1].min(p[1]);
        hi[0] = hi[0].max(p[0]);
        hi[1] = hi[1].max(p[1]);
    }
    let half_span = ((hi[0] - lo[0]).min(hi[1] - lo[1]) * 0.48).max(0.0);
    max_d.min(half_span).max(0.0)
}

fn emit_cap(
    loop_xy: &[[f64; 2]],
    z: f64,
    up: bool,
    positions: &mut Vec<[f32; 3]>,
    normals: &mut Vec<[f32; 3]>,
    indices: &mut Vec<u32>,
) {
    let n = loop_xy.len();
    if n < 3 {
        return;
    }
    let base = positions.len() as u32;
    let nrm = [0.0f32, 0.0, if up { 1.0 } else { -1.0 }];
    for &p in loop_xy {
        positions.push([p[0] as f32, p[1] as f32, z as f32]);
        normals.push(nrm);
    }
    let tris = ear_clip(loop_xy);
    for [a, b, c] in tris {
        if up {
            indices.extend_from_slice(&[base + a as u32, base + b as u32, base + c as u32]);
        } else {
            indices.extend_from_slice(&[base + a as u32, base + c as u32, base + b as u32]);
        }
    }
}

/// 2D ear-clipping triangulation of a simple CCW polygon.
fn ear_clip(pts: &[[f64; 2]]) -> Vec<[usize; 3]> {
    let n = pts.len();
    if n < 3 {
        return Vec::new();
    }
    let mut rem: Vec<usize> = (0..n).collect();
    let mut out = Vec::with_capacity(n - 2);

    let cross = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| -> f64 {
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    };
    let in_tri = |p: [f64; 2], a: [f64; 2], b: [f64; 2], c: [f64; 2]| -> bool {
        let c1 = cross(a, b, p);
        let c2 = cross(b, c, p);
        let c3 = cross(c, a, p);
        c1 >= -1e-9 && c2 >= -1e-9 && c3 >= -1e-9
    };

    let mut guard = n * n + 4;
    while rem.len() > 3 && guard > 0 {
        guard -= 1;
        let m = rem.len();
        let mut clipped = false;
        for i in 0..m {
            let ia = rem[(i + m - 1) % m];
            let ib = rem[i];
            let ic = rem[(i + 1) % m];
            let (a, b, c) = (pts[ia], pts[ib], pts[ic]);
            if cross(a, b, c) <= 1e-10 {
                continue;
            }
            let mut contains_other = false;
            for &id in &rem {
                if id == ia || id == ib || id == ic {
                    continue;
                }
                if in_tri(pts[id], a, b, c) {
                    contains_other = true;
                    break;
                }
            }
            if !contains_other {
                out.push([ia, ib, ic]);
                rem.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            // Fallback fan for nearly-collinear/degenerate remainders.
            for i in 1..rem.len() - 1 {
                out.push([rem[0], rem[i], rem[i + 1]]);
            }
            return out;
        }
    }
    if rem.len() == 3 {
        out.push([rem[0], rem[1], rem[2]]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use fab::api::{SketchPlane, SketchShape, SketchText};

    fn rect_spline(corner: f64) -> SketchSpline {
        let shape = SketchShape {
            kind: ShapeKind::Rect,
            center: [100.0, 80.0],
            size: [40.0, 28.0],
            corner,
            sides: 4,
            turn: 0.0,
            height: 0.0,
        };
        let (points, smooth) = shape.outline();
        SketchSpline {
            instance: "sketch1".into(),
            name: "s1".into(),
            points,
            z: 0.0,
            smooth,
            closed: true,
            handles: Vec::new(),
            shape: Some(shape),
            text: None,
            plane: None,
            project: None,
        }
    }

    fn spline_blob() -> SketchSpline {
        let n = 8;
        let mut pts = Vec::with_capacity(n);
        for i in 0..n {
            let a = std::f64::consts::TAU * i as f64 / n as f64;
            let r = 20.0 * (1.0 + 0.25 * (2.0 * a).cos() + 0.15 * (3.0 * a).sin());
            pts.push([100.0 + r * a.cos(), 80.0 + r * a.sin()]);
        }
        SketchSpline {
            instance: "sketch1".into(),
            name: "blob".into(),
            points: pts,
            z: 2.0,
            smooth: true,
            closed: true,
            handles: Vec::new(),
            shape: None,
            text: None,
            plane: None,
            project: None,
        }
    }

    fn check_mesh(m: &RenderMesh, z0: f32, z1: f32) {
        assert!(!m.positions.is_empty());
        assert_eq!(m.positions.len(), m.normals.len());
        assert_eq!(m.indices.len() % 3, 0);
        assert!(m.indices.len() >= 12);
        let mut min_z = f32::MAX;
        let mut max_z = f32::MIN;
        for (&p, &n) in m.positions.iter().zip(&m.normals) {
            assert!(p.iter().all(|v| v.is_finite()));
            assert!(n.iter().all(|v| v.is_finite()));
            let nl = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            assert!((nl - 1.0).abs() < 1e-3, "normal length {nl}");
            min_z = min_z.min(p[2]);
            max_z = max_z.max(p[2]);
        }
        assert!((min_z - z0).abs() < 1e-3, "min_z={min_z} expected {z0}");
        assert!((max_z - z1).abs() < 1e-3, "max_z={max_z} expected {z1}");
        for &idx in &m.indices {
            assert!((idx as usize) < m.positions.len());
        }
    }

    #[test]
    fn extrude_preview_covers_fillet_chamfer_taper_and_splines() {
        for corner in [0.0, 5.0] {
            let sp = rect_spline(corner);
            for taper in [[1.0, 1.0], [0.75, 0.75], [1.25, 1.25], [0.6, 1.3]] {
                for (top_chamfer, bottom_chamfer) in [(false, false), (true, true), (false, true), (true, false)] {
                    let m = extrude_mesh(&sp, 20.0, 2.5, 2.0, top_chamfer, bottom_chamfer, taper, 0.0).unwrap();
                    check_mesh(&m, 0.0, 20.0);
                }
            }
        }
        let blob = spline_blob();
        for (top_chamfer, bottom_chamfer) in [(false, false), (true, true), (false, true), (true, false)] {
            let m = extrude_mesh(&blob, 15.0, 2.0, 1.5, top_chamfer, bottom_chamfer, [0.8, 0.8], 25.0).unwrap();
            check_mesh(&m, 2.0, 17.0);
        }
        // Spline with mixed pointy (0.0), rotated (+30 deg), and extra-soft (1.7) vertex handles.
        let shaped = SketchSpline {
            instance: "sketch1".into(),
            name: "teardrop".into(),
            points: vec![[60.0, 60.0], [130.0, 85.0], [60.0, 115.0]],
            z: 0.0,
            smooth: true,
            closed: true,
            handles: vec![[0.0, 1.7], [0.0, 0.0], [30.0, 1.0]],
            shape: None,
            text: None,
            plane: None,
            project: None,
        };
        for (top_chamfer, bottom_chamfer) in [(false, false), (true, true), (false, true), (true, false)] {
            let m = extrude_mesh(&shaped, 15.0, 1.5, 1.0, top_chamfer, bottom_chamfer, [0.85, 0.85], 15.0).unwrap();
            check_mesh(&m, 0.0, 15.0);
        }
    }

    #[test]
    fn extrude_preview_covers_all_basic_shapes() {
        let shapes = [
            SketchShape { kind: ShapeKind::Circle, center: [100.0, 80.0], size: [18.0, 0.0], corner: 0.0, sides: 0, turn: 15.0, height: 0.0 },
            SketchShape { kind: ShapeKind::Rect, center: [100.0, 80.0], size: [36.0, 22.0], corner: 0.0, sides: 4, turn: 25.0, height: 0.0 },
            SketchShape { kind: ShapeKind::Rect, center: [100.0, 80.0], size: [36.0, 22.0], corner: 5.0, sides: 4, turn: 25.0, height: 0.0 },
            SketchShape { kind: ShapeKind::Polygon, center: [100.0, 80.0], size: [20.0, 0.0], corner: 0.0, sides: 3, turn: 0.0, height: 0.0 },
            SketchShape { kind: ShapeKind::Polygon, center: [100.0, 80.0], size: [20.0, 0.0], corner: 0.0, sides: 6, turn: 0.0, height: 0.0 },
            SketchShape { kind: ShapeKind::Star, center: [100.0, 80.0], size: [22.0, 10.0], corner: 0.0, sides: 5, turn: 0.0, height: 0.0 },
        ];
        for sh in shapes {
            let (points, smooth) = sh.outline();
            let sp = SketchSpline {
                instance: "sketch1".into(),
                name: "s1".into(),
                points,
                z: 0.0,
                smooth,
                closed: true,
                handles: Vec::new(),
                shape: Some(sh),
                text: None,
                plane: None,
                project: None,
            };
            for taper in [[1.0, 1.0], [0.7, 0.7], [1.25, 1.25], [0.6, 1.25]] {
                for twist in [0.0, 30.0, -45.0] {
                    for (top_chamfer, bottom_chamfer) in [(false, false), (true, true), (false, true), (true, false)] {
                        let m = extrude_mesh(&sp, 20.0, 2.5, 2.0, top_chamfer, bottom_chamfer, taper, twist)
                            .unwrap_or_else(|| panic!("preview mesh failed for {:?} taper={taper:?} twist={twist} top_ch={top_chamfer} bot_ch={bottom_chamfer}", sh.kind));
                        check_mesh(&m, 0.0, 20.0);
                    }
                }
            }
        }
        // Negative Z elevation (Design view below Z = 0) produces an identical valid mesh at [z, z + h].
        let mut neg = rect_spline(4.0);
        neg.z = -20.0;
        let m = extrude_mesh(&neg, 15.0, 2.0, 1.5, false, true, [0.85, 0.85], 20.0).expect("negative Z preview");
        check_mesh(&m, -20.0, -5.0);

        // Elliptical Circle shape (`size: [rx, ry]` with rx != ry) must extrude with distinct X and Y radii.
        let ell_shape = SketchShape { kind: ShapeKind::Circle, center: [0.0, 0.0], size: [30.0, 12.0], corner: 0.0, sides: 0, turn: 0.0, height: 0.0 };
        let (ell_pts, ell_smooth) = ell_shape.outline();
        let ell = SketchSpline {
            instance: "sketch1".into(),
            name: "e1".into(),
            points: ell_pts,
            z: 0.0,
            smooth: ell_smooth,
            closed: true,
            handles: Vec::new(),
            shape: Some(ell_shape),
            text: None,
            plane: None,
            project: None,
        };
        let me = extrude_mesh(&ell, 15.0, 0.0, 0.0, false, false, [1.0, 1.0], 0.0).expect("ellipse extrude preview");
        check_mesh(&me, 0.0, 15.0);
        let max_x = me.positions.iter().map(|p| p[0].abs()).fold(0.0f32, f32::max);
        let max_y = me.positions.iter().map(|p| p[1].abs()).fold(0.0f32, f32::max);
        assert!((max_x - 30.0).abs() < 0.2, "ellipse preview X half-extent must match rx=30mm, got {max_x}");
        assert!((max_y - 12.0).abs() < 0.2, "ellipse preview Y half-extent must match ry=12mm, got {max_y}");

        // `place_mesh` preserves translated + rotated + scaled extrusions cleanly.
        let mut moved = extrude_mesh(&ell, 15.0, 2.0, 0.0, true, false, [1.0, 1.0], 0.0).expect("ellipse chamfer preview");
        // Rotate 90 deg about plate Z and translate by [50, -30, 10]: model (x, y, z) -> plate (z + 50, x - 30, y + 10)
        // Wait: TO_PRINTER maps (x, y, z) -> (x, -z, y); rotating 90 deg CCW in plate XY gives (-(-z), x, y) = (z, x, y).
        let to_plate = [
            [0.0, 0.0, 1.0, 50.0],
            [1.0, 0.0, 0.0, -30.0],
            [0.0, 1.0, 0.0, 10.0],
        ];
        place_mesh(&mut moved, &to_plate);
        check_mesh(&moved, 10.0, 25.0);
        let cx = 0.5 * (moved.positions.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min) + moved.positions.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max));
        let cy = 0.5 * (moved.positions.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min) + moved.positions.iter().map(|p| p[1]).fold(f32::NEG_INFINITY, f32::max));
        assert!((cx - 50.0).abs() < 0.2 && (cy + 30.0).abs() < 0.2, "placed center mismatch: ({cx}, {cy})");
    }

    #[test]
    fn extrude_preview_covers_beveled_and_chamfered_text() {
        let txt = SketchText { text: "FAB".into(), size: 14.0, center: [90.0, 80.0], turn: 15.0, ..Default::default() };
        let sp = SketchSpline {
            instance: "sketch1".into(),
            name: "t1".into(),
            points: txt.bounding_box_points(),
            z: 2.0,
            smooth: false,
            closed: true,
            handles: Vec::new(),
            shape: None,
            text: Some(txt.clone()),
            plane: None,
            project: None,
        };
        for (height, z0, z1) in [(6.0, 2.0f32, 8.0f32), (-5.0, -3.0f32, 2.0f32)] {
            for (top, bottom, tch, bch) in [
                (0.0, 0.0, false, false),
                (0.35, 0.0, false, false),
                (0.35, 0.25, false, true),
                (0.35, 0.25, true, false),
            ] {
                let m = extrude_mesh(&sp, height, top, bottom, tch, bch, [1.0, 1.0], 0.0)
                    .unwrap_or_else(|| panic!("text preview failed for h={height} top={top} bot={bottom}"));
                check_mesh(&m, z0, z1);
            }
        }
        // 3D tilted SketchPlane text preview produces finite normals and spans all 3 axes.
        let mut tilted = sp;
        tilted.z = 0.0;
        tilted.plane = Some(SketchPlane {
            origin: [110.0, 120.0, 30.0],
            u: [1.0, 0.0, 0.0],
            v: [0.0, 0.0, 1.0],
            normal: [0.0, -1.0, 0.0],
        });
        let mt = extrude_mesh(&tilted, 4.0, 0.25, 0.25, true, false, [1.0, 1.0], 0.0).expect("tilted text preview");
        assert!(!mt.positions.is_empty() && mt.indices.len() >= 12);
        let min_y = mt.positions.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
        let max_y = mt.positions.iter().map(|p| p[1]).fold(f32::NEG_INFINITY, f32::max);
        assert!((min_y - 116.0).abs() < 1e-2 && (max_y - 120.0).abs() < 1e-2, "tilted text preview extrudes along -Y: [{min_y}, {max_y}]");
    }
}
