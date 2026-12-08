//! The old snow (the proof's r8 snow7/snow8, W2: "a real late snow patch has a thick rounded edge melting back into wet
//! dark rock, a dirty grainy surface with sun cups, blue in its own shade, and sits in hollows"): late snow lying in the
//! rock's hollows at round 1's three places. The drift's surface is the bed smoothed over 0.8 m plus a dome over the old
//! lobed outline (thicker away from the sun), plus what the hollows hold, plus hummocks; the snow lies where it stands
//! over the bed, so its outline follows the rock (fingers along joints, crests breaking through). The margin melts back
//! 10-40 cm (most where the edge faces the sun), the thickness is capped by a rounded shoulder from the edge (a bullnose,
//! not a feather), sun cups with sharp rims cover it, fading over the lip. A 2.5 cm grid, each quad split along its
//! contour. Params [thickness, distance in from the edge, cup depth 0..1, 0].
use makepad_draw::*;

use super::bedrock::{Field, SNOW};
use super::noise::{fbm, vnoise, worley};
use crate::mesh_scene::{Prototype, VertexAttr};

const RES: f32 = 0.025;

/// A chamfer distance (metres) to the nearest cell where `inside` differs, over an nx x nz grid.
fn distance(mask: &[bool], nx: usize, nz: usize, to: bool) -> Vec<f32> {
    let big = 1.0e6f32;
    let mut d: Vec<f32> = mask.iter().map(|&m| if m == to { 0.0 } else { big }).collect();
    let (a, b) = (1.0f32, std::f32::consts::SQRT_2);
    for z in 0..nz {
        for x in 0..nx {
            let k = z * nx + x;
            let mut v = d[k];
            if x > 0 { v = v.min(d[k - 1] + a); }
            if z > 0 { v = v.min(d[k - nx] + a); if x > 0 { v = v.min(d[k - nx - 1] + b); } if x + 1 < nx { v = v.min(d[k - nx + 1] + b); } }
            d[k] = v;
        }
    }
    for z in (0..nz).rev() {
        for x in (0..nx).rev() {
            let k = z * nx + x;
            let mut v = d[k];
            if x + 1 < nx { v = v.min(d[k + 1] + a); }
            if z + 1 < nz { v = v.min(d[k + nx] + a); if x + 1 < nx { v = v.min(d[k + nx + 1] + b); } if x > 0 { v = v.min(d[k + nx - 1] + b); } }
            d[k] = v;
        }
    }
    d.into_iter().map(|v| v * RES).collect()
}

fn box_blur(g: &[f32], nx: usize, nz: usize, rad: usize) -> Vec<f32> {
    let mut t = vec![0.0f32; g.len()];
    for z in 0..nz {
        for x in 0..nx {
            let (lo, hi) = (x.saturating_sub(rad), (x + rad).min(nx - 1));
            t[z * nx + x] = (lo..=hi).map(|i| g[z * nx + i]).sum::<f32>() / (hi - lo + 1) as f32;
        }
    }
    let mut o = vec![0.0f32; g.len()];
    for z in 0..nz {
        for x in 0..nx {
            let (lo, hi) = (z.saturating_sub(rad), (z + rad).min(nz - 1));
            o[z * nx + x] = (lo..=hi).map(|i| t[i * nx + x]).sum::<f32>() / (hi - lo + 1) as f32;
        }
    }
    o
}

fn smooth_blur(g: &[f32], nx: usize, nz: usize, sigma: f32) -> Vec<f32> {
    // three box passes approximate a gaussian
    let rad = ((sigma / RES) * 0.9).round().max(1.0) as usize;
    box_blur(&box_blur(&box_blur(g, nx, nz, rad), nx, nz, rad), nx, nz, rad)
}

/// Sun cups (snow7.py `cups_v`): bowls with sharp ridges between them, two cell scales.
fn cups(x: f32, z: f32) -> f32 {
    let (a1, a2, hh) = worley(x * 3.4, 0.0, z * 3.4, 90);
    let t1 = ((a2 - a1) / 0.45).min(1.0);
    let c1 = 0.035 * (1.0 - (1.0 - t1).powi(2)) * (0.6 + 0.4 * (hh & 255) as f32 / 255.0);
    let (b1, b2, h2) = worley(x * 1.8, 0.0, z * 1.8, 97);
    let t2 = ((b2 - b1) / 0.5).min(1.0);
    let c2 = 0.045 * (1.0 - (1.0 - t2).powi(2)) * (0.5 + 0.5 * (h2 & 255) as f32 / 255.0);
    c1 + c2 + 0.004 * vnoise(x * 25.0, 0.0, z * 25.0, 92)
}

/// The patches as one mesh in the summit's frame (each vertex marked `material`).
pub fn patches(field: &Field, sun_az_deg: f32, material: u8) -> Prototype {
    let (shx, shz) = (sun_az_deg.to_radians().sin(), -sun_az_deg.to_radians().cos());
    let (mut pts, mut attrs, mut idx) = (Vec::new(), Vec::new(), Vec::new());
    for (i, &(cx, cz, rx, rz, a)) in SNOW.iter().enumerate() {
        let rr = rx.max(rz) * 1.8 + 0.6;
        let n = (2.0 * rr / RES) as usize;
        let (x0, z0) = (cx - rr, cz - rr);
        let at = |k: usize| (x0 + (k % n) as f32 * RES, z0 + (k / n) as f32 * RES);
        let bed: Vec<f32> = (0..n * n).map(|k| { let (x, z) = at(k); field.ground(x, z) }).collect();
        let bm = smooth_blur(&bed, n, n, 0.08);
        let bs = smooth_blur(&bed, n, n, 0.8);
        let (sa, ca) = a.sin_cos();
        let t: Vec<f32> = (0..n * n)
            .map(|k| {
                let (x, z) = at(k);
                let u = ((x - cx) * ca + (z - cz) * sa) / rx;
                let v = (-(x - cx) * sa + (z - cz) * ca) / rz;
                let q = ((u * u + v * v).sqrt() + 0.35 * fbm(x, 0.0, z, 0.9, 3, 601 + i as i32)).clamp(0.0, 3.0);
                let sh = (-((x - cx) * shx + (z - cz) * shz) / rx.max(rz)).clamp(-1.0, 1.0);
                let tc = if q < 1.0 { 0.30 * (1.0 - q.powi(3)) } else { -0.35 * (q - 1.0) } + 0.10 * sh + 1.2 * (bs[k] - bm[k]).clamp(-0.1, 0.25);
                let hum = 0.035 * fbm(x, 0.0, z, 1.2, 3, 701 + i as i32) + 0.015 * fbm(x, 0.0, z, 3.0, 2, 711 + i as i32);
                bs[k] + tc + hum - bm[k]
            })
            .collect();
        let m0: Vec<bool> = t.iter().map(|&v| v > 0.0).collect();
        let d0 = distance(&m0, n, n, false);
        // melt-back: most where the edge faces the sun
        let m1: Vec<bool> = (0..n * n)
            .map(|k| {
                if !m0[k] {
                    return false;
                }
                let (x, z) = at(k);
                let (xi, zi) = (k % n, k / n);
                let gx = d0[zi * n + (xi + 1).min(n - 1)] - d0[zi * n + xi.saturating_sub(1)];
                let gz = d0[(zi + 1).min(n - 1) * n + xi] - d0[zi.saturating_sub(1) * n + xi];
                let gl = (gx * gx + gz * gz).sqrt() + 1.0e-6;
                let cs = -(gx * shx + gz * shz) / gl;
                let mb = 0.10 + 0.30 * cs.clamp(0.0, 1.0) + 0.06 * fbm(x, 0.0, z, 2.0, 2, 721 + i as i32);
                d0[k] > mb.max(0.02)
            })
            .collect();
        let din = distance(&m1, n, n, false);
        let dout = distance(&m1, n, n, true);
        let y: Vec<f32> = (0..n * n)
            .map(|k| {
                let (x, z) = at(k);
                if !m1[k] {
                    return bm[k] - 0.025;
                }
                let w = 0.18 + 0.16 * (0.5 + 0.5 * fbm(x, 0.0, z, 2.2, 2, 731 + i as i32));
                let tt = (din[k] / w).clamp(0.0, 1.0);
                let hn = 0.28 * (1.0 + 0.6 * fbm(x, 0.0, z, 1.4, 2, 741 + i as i32));
                let hs = hn * (1.0 - (1.0 - tt).powi(3));
                let th = t[k].max(0.0).min(hs);
                let cup = cups(x, z) * (din[k] / 0.25).clamp(0.0, 1.0) * (th / 0.10).clamp(0.0, 1.0);
                (bm[k] + th - cup).max(bed[k] + 0.012 * (din[k] / 0.03).clamp(0.0, 1.0))
            })
            .collect();
        let y = {
            // the lip smoothed by a cell (the proof's 2.4 cm)
            let b = box_blur(&y, n, n, 1);
            (0..n * n).map(|k| if m1[k] { b[k].max(bed[k] + 0.004) } else { y[k] }).collect::<Vec<f32>>()
        };
        let on: Vec<bool> = (0..n * n).map(|k| m1[k] || dout[k] < 0.03).collect();
        let base = pts.len() as u32;
        let mut map = vec![u32::MAX; n * n];
        for k in 0..n * n {
            let (xi, zi) = (k % n, k / n);
            let near = (zi.saturating_sub(1)..=(zi + 1).min(n - 1)).any(|a| (xi.saturating_sub(1)..=(xi + 1).min(n - 1)).any(|b| on[a * n + b]));
            if !near {
                continue;
            }
            let (x, z) = at(k);
            map[k] = base + (pts.len() as u32 - base);
            pts.push(vec3f(x, y[k], z));
            let d = if m1[k] { din[k] } else { -dout[k] };
            let cup = cups(x, z) / 0.10;
            attrs.push(VertexAttr { material, params: [(y[k] - bm[k]).max(0.0), d.clamp(-1.0, 3.0), cup.clamp(0.0, 1.0), 0.0] });
        }
        for zi in 0..n - 1 {
            for xi in 0..n - 1 {
                let (a0, b0, c0, d0_) = (zi * n + xi, zi * n + xi + 1, (zi + 1) * n + xi, (zi + 1) * n + xi + 1);
                if !(on[a0] || on[b0] || on[c0] || on[d0_]) {
                    continue;
                }
                let (va, vb, vc, vd) = (map[a0], map[b0], map[c0], map[d0_]);
                if va == u32::MAX || vb == u32::MAX || vc == u32::MAX || vd == u32::MAX {
                    continue;
                }
                // split along the contour
                if (y[a0] - y[d0_]).abs() <= (y[b0] - y[c0]).abs() {
                    idx.extend_from_slice(&[va, vc, vd, va, vd, vb]);
                } else {
                    idx.extend_from_slice(&[va, vc, vb, vb, vc, vd]);
                }
            }
        }
    }
    for t in idx.chunks_mut(3) {
        let (a, b, c) = (pts[t[0] as usize], pts[t[1] as usize], pts[t[2] as usize]);
        if Vec3f::cross(b - a, c - a).y < 0.0 {
            t.swap(1, 2);
        }
    }
    let normals = super::vertex_normals(&pts, &idx);
    Prototype::new(pts, normals, attrs, idx, 0.02)
}
