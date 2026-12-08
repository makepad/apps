//! The summit's materials per hit, ported from the proof (r7/v3/rock8.py `rock_material`, `rock_body`, `lichen6`,
//! `hfun`, `bump6`, `moss6`, `grain_layer`; core5.py `cracks4`; mat9.py `stone7`, `lime7`, `stone_class5`, `_grains`;
//! r7/v3/mat11.py `soil7`; core.py `bump_stone`): the bedrock and the loose stones (one geology: a neutral warm grey body
//! with a mineral grain, stains with edges at 1-10 cm, a weathered rind on the tops, lichen grown from scattered centres
//! as opaque light crusts of the real cuts' species mix, moss in damp joints, fine cracks), the wall's stone and its
//! lime, and the soil. The relief below the mesh (crystal facets, ridged grain, pits) bends the shading normal; its
//! darkening of the shade (the proof's relief factor on the indirect light) is folded into the albedo by half.
use makepad_draw::*;

use super::noise::{bits, fbm, fbm_lod, hash3, smooth, vnoise, worley};

/// One cellular mineral grain layer: (tone multipliers, glint).
fn grain_layer(p: Vec3f, inv: f32, seed: i32) -> (Vec3f, f32) {
    let (_, _, hh) = worley(p.x * inv, p.y * inv, p.z * inv, seed);
    let t = (hh & 1023) as f32 / 1023.0;
    let u = ((hh >> 10) & 1023) as f32 / 1023.0;
    if t < 0.60 {
        let m = 1.0 + 0.18 * (u - 0.5);
        return (Vec3f::all(m), 0.0);
    }
    if t < 0.80 {
        let m = 0.52 + 0.18 * u;
        return (vec3f(m, m, m * 0.97), 0.0);
    }
    if t < 0.94 {
        let m = 1.32 + 0.30 * u;
        return (vec3f(m, m * 0.995, m * 0.965), if u > 0.985 { 1.0 } else { 0.0 });
    }
    (vec3f(1.14, 0.95, 0.76), 0.0)
}

const RA_FAC1: f32 = 0.10;
const RA_R0: f32 = 0.0042;
const RA_R1: f32 = 0.0008;
const RA_B: f32 = 0.0045;
const RA_PIT: f32 = 0.0025;
/// The share of the baked body's chroma that stays once its warm light is taken out, and the bedrock's and the loose
/// stones' lifts (rock8's V3).
const RC: f32 = 0.48;
const RL: f32 = 0.95 / 1.30;
const RL1: f32 = 1.05 / 1.30;

/// The rock's relief below the mesh as one height field: (h, pit, groove).
fn hfun(p: Vec3f, foot: f32, seed: i32) -> (f32, f32, f32) {
    let (mut h, mut groove) = (0.0f32, 0.0f32);
    let fd = smooth(0.15, 0.45, vnoise(p.x * 4.0, p.y * 4.0, p.z * 4.0, seed + 33));
    // crystal facets, 0.9 cm cells
    let l = 1;
    let cell = 0.009f32;
    let k = smooth(cell * 0.6, cell * 0.2, foot) * fd;
    if k > 0.0 {
        let w = 0.35 * cell;
        let s = 0.7 / cell;
        let q = vec3f(
            p.x + w * vnoise(p.x * s, p.y * s, p.z * s, seed + 11 + l),
            p.y + w * vnoise(p.x * s + 4.1, p.y * s, p.z * s, seed + 13 + l),
            p.z + w * vnoise(p.x * s, p.y * s + 2.7, p.z * s, seed + 15 + l),
        );
        let u0 = q / cell;
        let (ix, iy, iz) = (u0.x.floor() as i32, u0.y.floor() as i32, u0.z.floor() as i32);
        let (mut f1, mut f2, mut hh, mut c) = (9.0f32, 9.0f32, 0u32, Vec3f::default());
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (ux, uy, uz) = (ix + dx, iy + dy, iz + dz);
                    let h3 = hash3(ux, uy, uz, seed + 20 + l);
                    let e = vec3f(ux as f32 + bits(h3, 0, 1023), uy as f32 + bits(h3, 10, 1023), uz as f32 + bits(h3, 20, 1023));
                    let dd = (e - u0).dot(e - u0);
                    if dd < f1 {
                        f2 = f1;
                        f1 = dd;
                        hh = h3;
                        c = e * cell;
                    } else if dd < f2 {
                        f2 = dd;
                    }
                }
            }
        }
        let (f1, f2) = (f1.sqrt(), f2.sqrt());
        let a = RA_FAC1 * (0.3 + 0.7 * bits(hh, 3, 255)) * k;
        let g = vec3f(a * (bits(hh, 11, 255) - 0.5) * 2.0, a * (bits(hh, 19, 255) - 0.5) * 2.0, a * (bits(hh, 5, 255) - 0.5) * 2.0);
        h += g.dot(q - c);
        let gm = smooth(0.1, 0.5, vnoise(p.x * 9.0, p.y * 9.0, p.z * 9.0, seed + 30 + l));
        let gr = smooth(0.06, 0.0, f2 - f1) * gm * k;
        groove = groove.max(gr);
        h -= 0.0004 * gr * 0.3;
    }
    let k1 = smooth(0.016, 0.006, foot);
    if k1 > 0.0 {
        let rough = 0.25 + 1.05 * smooth(-0.35, 0.45, fbm(p.x, p.y, p.z, 2.2, 2, seed + 34));
        let wx = p.x + 0.015 * vnoise(p.x * 14.0, p.y * 14.0, p.z * 14.0, seed + 7);
        let wz = p.z + 0.015 * vnoise(p.x * 14.0 + 3.0, p.y * 14.0, p.z * 14.0, seed + 8);
        let (mut f, mut a, mut acc) = (18.0f32, 1.0f32, 0.0f32);
        for o in 0..3 {
            let ko = smooth(1.0 / f * 0.5, 1.0 / f * 0.15, foot);
            acc += a * ko * (0.5 - vnoise(wx * f + 0.31 * o as f32, p.y * f, wz * f - 0.53 * o as f32, seed + 1 + o).abs());
            a *= 0.55;
            f *= 2.2;
        }
        h += k1 * RA_R0 * rough * acc;
    }
    let k2 = smooth(0.007, 0.0025, foot);
    if k2 > 0.0 {
        h += k2 * RA_R1 * (0.5 - vnoise(p.x * 85.0 + 1.3, p.y * 85.0, p.z * 85.0, seed + 2).abs());
    }
    let kb = smooth(0.04, 0.014, foot);
    if kb > 0.0 {
        h += kb * RA_B * vnoise(p.x * 14.0, p.y * 14.0, p.z * 14.0, seed + 5);
    }
    let mut pit = 0.0;
    let k3 = smooth(0.010, 0.003, foot);
    if k3 > 0.0 {
        let (f1, _, hh) = worley(p.x * 70.0, p.y * 70.0, p.z * 70.0, seed + 3);
        let dist = smooth(-0.05, 0.45, vnoise(p.x * 6.0 + 2.1, p.y * 6.0, p.z * 6.0, seed + 31) + 0.5 * vnoise(p.x * 19.0, p.y * 19.0, p.z * 19.0, seed + 32));
        if bits(hh, 0, 1023) < 0.3 * dist * dist {
            let rr = 0.18 + 0.25 * bits(hh, 10, 1023);
            pit = smooth(rr, rr * 0.35, f1) * k3;
            h -= RA_PIT * pit;
        }
    }
    (h, pit, groove)
}

/// The shading normal from the relief (finite differences): (normal, groove, pit).
fn bump6(p: Vec3f, n: Vec3f, foot: f32, seed: i32, amp: f32) -> (Vec3f, f32, f32) {
    let e = 0.0006f32.max(foot * 0.5);
    let (h0, pit, groove) = hfun(p, foot, seed);
    if foot > 0.04 {
        return (n, groove, pit);
    }
    let hx = hfun(p + vec3f(e, 0.0, 0.0), foot, seed).0;
    let hy = hfun(p + vec3f(0.0, e, 0.0), foot, seed).0;
    let hz = hfun(p + vec3f(0.0, 0.0, e), foot, seed).0;
    let mut g = vec3f(hx - h0, hy - h0, hz - h0) * (amp / e);
    g -= n * g.dot(n);
    ((n - g).normalize(), groove, pit)
}

/// A bumped normal of lumps of a few cm and a fine grain (core.py `bump_stone`).
fn bump_stone(p: Vec3f, n: Vec3f, foot: f32, seed: i32, amp: f32) -> Vec3f {
    if foot > 0.06 {
        return n;
    }
    let e = 0.0015f32.max(foot * 0.5);
    let bh = |q: Vec3f| 0.0008 * fbm_lod(q.x, q.y, q.z, 150.0, 2, seed + 12, foot);
    let h0 = bh(p);
    let mut g = vec3f(bh(p + vec3f(e, 0.0, 0.0)) - h0, bh(p + vec3f(0.0, e, 0.0)) - h0, bh(p + vec3f(0.0, 0.0, e)) - h0) / e;
    g -= n * g.dot(n);
    (n - g * amp).normalize()
}

/// Crustose lichen grown from scattered centres (rock8.py `lichen6`): (colour, cover).
fn lichen6(u: f32, v: f32, dens: f32, foot: f32, seed: i32, c: Vec3f) -> (Vec3f, f32) {
    if dens <= 0.01 {
        return (c, 0.0);
    }
    let wu = u + 0.010 * fbm(u, 0.0, v, 40.0, 2, seed + 1) + 0.004 * vnoise(u * 160.0, 0.0, v * 160.0, seed + 2) + 0.0015 * vnoise(u * 520.0, 0.0, v * 520.0, seed + 5);
    let wv = v + 0.010 * fbm(u + 3.3, 0.0, v, 40.0, 2, seed + 3) + 0.004 * vnoise(u * 160.0 + 7.0, 0.0, v * 160.0, seed + 4) + 0.0015 * vnoise(u * 520.0 + 3.0, 0.0, v * 520.0, seed + 6);
    let (mut best, mut second) = (9.0f32, 9.0f32);
    let (mut bsp, mut be, mut brate, mut br, mut bh) = (-1i32, 0.0f32, 1.0f32, 0.0f32, 0u32);
    let spd = fbm(u + 7.7, 0.0, v - 3.1, 2.2, 2, seed + 77) - 0.18;
    let (mut sat, mut ssp) = (0.0f32, -1i32);
    let mut acov = 0.0f32;
    for l in 0..3 {
        let cc = [0.30f32, 0.11, 0.032][l as usize];
        let pl = ([0.22f32, 0.30, 0.34][l as usize] * dens).min(0.9);
        let kaa = smooth(0.10 * cc, 0.30 * cc, foot);
        if kaa >= 1.0 {
            acov = 1.0 - (1.0 - acov) * (-pl * 2.2).exp();
            continue;
        }
        let (iu, iv) = ((wu / cc).floor() as i32, (wv / cc).floor() as i32);
        for dv in -1..=1 {
            for du in -1..=1 {
                let (cu, cv) = (iu + du, iv + dv);
                let hh = hash3(cu, cv, 31 * l + 5, seed);
                if bits(hh, 0, 1023) > pl {
                    continue;
                }
                let h2 = hash3(cu, cv, 31 * l + 6, seed);
                let cx = (cu as f32 + bits(hh, 10, 1023)) * cc;
                let cz = (cv as f32 + bits(hh, 20, 1023)) * cc;
                let birth = 0.85 * bits(h2, 2, 255);
                let rm = cc * (0.35 + 0.9 * bits(h2, 10, 255));
                let rate = rm / (1.0 - birth);
                let (dx, dz) = (wu - cx, wv - cz);
                let d = (dx * dx + dz * dz).sqrt();
                if d > 1.5 * rm {
                    continue;
                }
                let (ca, sa) = (dx / (d + 1.0e-9), dz / (d + 1.0e-9));
                let lobe = 1.0 + 0.22 * vnoise(ca * 2.2 + cu as f32 * 1.7, sa * 2.2, l as f32 + cv as f32 * 1.3, seed + 41) + 0.10 * vnoise(ca * 6.5, sa * 6.5 + cu as f32 * 0.9, cv as f32 * 0.7, seed + 42);
                let de = d * lobe;
                let s = bits(h2, 26, 63);
                let mut sp = if l < 2 {
                    if s < 0.55 { 0 } else if s < 0.72 { 1 } else if s < 0.84 { 4 } else { 6 }
                } else if s < 0.46 {
                    0
                } else if s < 0.58 {
                    1
                } else if s < 0.69 {
                    2
                } else if s < 0.72 {
                    3
                } else if s < 0.82 {
                    4
                } else if s < 0.86 {
                    5
                } else {
                    6
                };
                if (sp == 2 || sp == 3 || sp == 5) && spd < 0.0 {
                    sp = if sp == 2 { 0 } else { 6 };
                }
                if de < rm {
                    let arr = birth + de / rate;
                    if arr < best {
                        second = best;
                        best = arr;
                        bsp = sp;
                        be = 1.0 - de / rm;
                        brate = rate;
                        br = rm;
                        bh = h2;
                    } else if arr < second {
                        second = arr;
                    }
                } else if de < 1.35 * rm {
                    let sv = (1.35 * rm - de) / (0.35 * rm);
                    if sv > sat {
                        sat = sv;
                        ssp = sp;
                    }
                }
            }
        }
        if kaa > 0.0 {
            acov = 1.0 - (1.0 - acov) * (1.0 - (1.0 - (-pl * 2.2).exp()) * kaa);
        }
    }
    let (mut cov, mut line) = (0.0f32, 0.0f32);
    let mut sp = bsp;
    let mut c = c;
    if bsp >= 0 {
        if second < 9.0 {
            let gap = (second - best) * brate * 0.5;
            line = smooth(0.0012 + 0.5 * foot, 0.0, gap);
        }
        cov = smooth(0.0, ((1.2 * foot).max(0.0012) / br.max(1.0e-4)).max(0.2), be);
        if foot < 0.01 {
            let hol = fbm(wu, 0.0, wv, 70.0, 3, seed + 12) + 0.45 * smooth(0.5, 0.95, be) * smooth(0.04, 0.10, br) - 0.30;
            cov *= smooth(0.10, -0.05, hol) * smooth(0.01, 0.004, foot) + (1.0 - smooth(0.01, 0.004, foot)) * 0.8;
        }
    } else if sat > 0.0 && foot < 0.004 {
        let (f1, _, hh) = worley(wu * 260.0, 0.0, wv * 260.0, seed + 9);
        if bits(hh, 0, 1023) < 0.45 * sat {
            cov = smooth(0.42, 0.22, f1) * smooth(0.004, 0.0015, foot);
            sp = ssp;
            be = 0.5;
        }
    }
    if sp >= 0 && cov > 0.0 {
        let (mut lc, mut op) = match sp {
            0 => (vec3f(0.31, 0.31, 0.29), 0.88),
            1 => (vec3f(0.235, 0.245, 0.20), 0.82),
            2 => (vec3f(0.255, 0.265, 0.085), 0.85),
            3 => (vec3f(0.28, 0.23, 0.085), 0.75),
            4 => (vec3f(0.045, 0.045, 0.042), 0.70),
            5 => (vec3f(0.33, 0.18, 0.07), 0.78),
            _ => (vec3f(0.11, 0.105, 0.095), 0.65),
        };
        let mut var = 0.90 + 0.20 * bits(bh, 4, 255);
        if foot < 0.006 {
            let kg = smooth(0.006, 0.002, foot);
            let (f1, f2, hh) = worley(wu * 520.0, 0.0, wv * 520.0, seed + 13);
            var *= 1.0 + kg * (0.22 * (bits(hh, 3, 255) - 0.5) - 0.18 * smooth(0.08, 0.0, f2 - f1));
        }
        var *= 1.0 + 0.10 * fbm_lod(wu, 0.0, wv, 90.0, 2, seed + 14, foot) + 0.14 * fbm_lod(wu, 0.0, wv, 22.0, 2, seed + 15, foot);
        if bsp >= 0 && foot < 0.004 {
            let age = 1.0 - best;
            let ring = (std::f32::consts::TAU * age / (0.07 + 0.05 * bits(bh, 12, 15))).cos();
            var *= 1.0 + 0.05 * ring * smooth(0.004, 0.0015, foot);
        }
        lc = lc * var;
        if sp == 0 || sp == 1 {
            let m = smooth(0.10, 0.0, be) * 0.10;
            lc = lc + (vec3f(0.50, 0.50, 0.47) - lc) * m;
        }
        if sp == 2 || sp == 3 {
            line = line.max(smooth(0.04, 0.0, be) * cov * 0.8);
        } else {
            line *= 0.25;
        }
        let kf = smooth(0.004, 0.02, foot);
        if kf > 0.0 {
            let hol2 = fbm(wu, 0.0, wv, 18.0, 2, seed + 16) + 0.25 * be - 0.1;
            cov *= 1.0 - kf * smooth(-0.05, 0.15, -hol2);
            op *= 1.0 - 0.4 * kf;
        }
        c = c + (lc - c) * (op * cov);
    }
    if acov > 0.0 {
        let k = acov * 0.5 * (1.0 - cov);
        c = c + (vec3f(0.26, 0.26, 0.245) - c) * k;
        cov = cov.max(acov);
    }
    if line > 0.0 {
        c = c * (1.0 - 0.6 * line);
    }
    (c, cov)
}

/// The rock's neutral body, stains at 1-10 cm and the mineral grain (rock8.py `rock_body`): (colour, glint).
fn rock_body(p: Vec3f, c: Vec3f, foot: f32, seed: i32) -> (Vec3f, f32) {
    let lum = 0.3 * c.x + 0.55 * c.y + 0.15 * c.z;
    let mut c = (c + (vec3f(lum * 1.05, lum, lum * 0.90) - c) * 0.14) * 1.30;
    c = c * (1.0 + 0.09 * fbm_lod(p.x, p.y, p.z, 1.3, 3, seed + 2, foot));
    let st = fbm_lod(p.x, p.y, p.z, 11.0, 3, seed + 41, foot);
    let dk = smooth(0.05, 0.3, st) * 0.22;
    let pl = smooth(-0.1, -0.35, st) * 0.16;
    c = vec3f(c.x * (1.0 - dk + pl), c.y * (1.0 - dk + pl), c.z * (1.0 - dk * 0.9 + pl));
    let hue = fbm_lod(p.x + 2.0, p.y, p.z, 2.2, 3, seed + 12, foot);
    let ok = smooth(0.1, 0.45, hue) * 0.22;
    c.x *= 1.0 + 0.15 * ok;
    c.z *= 1.0 - 0.22 * ok;
    let kfar = 1.0 - smooth(0.016, 0.006, foot);
    if kfar > 0.0 {
        let fq = 1.0 / (3.0 * foot).max(0.012);
        c = c * (1.0 + 0.16 * kfar * fbm_lod(p.x, p.y, p.z, fq, 2, seed + 61, foot));
    }
    let mut glint = 0.0f32;
    for l in 0..2 {
        let cell = if l == 0 { 0.006 } else { 0.0025 };
        let kk = smooth(cell * 0.9, cell * 0.3, foot);
        if kk <= 0.0 {
            continue;
        }
        let (t, gl) = grain_layer(p, 1.0 / cell, seed + 50 + l);
        let w = if l == 0 { 0.75 } else { 0.55 } * kk;
        c = vec3f(c.x * (1.0 + (t.x - 1.0) * w), c.y * (1.0 + (t.y - 1.0) * w), c.z * (1.0 + (t.z - 1.0) * w));
        if gl > 0.0 && l == 0 {
            glint = glint.max(kk * smooth(cell * 0.6, cell * 0.2, foot));
        }
    }
    (c, glint)
}

/// The rock's network of fine cracks (core5.py `cracks4`): (dark cover, gradient x, z of the groove).
fn cracks4(px: f32, pz: f32, foot: f32, seed: i32) -> (f32, f32, f32) {
    let (mut cov, mut gx, mut gz) = (0.0f32, 0.0f32, 0.0f32);
    for sc in 0..3 {
        let f = [0.9f32, 2.3, 5.5][sc as usize];
        let wmax = [0.0045f32, 0.0035, 0.002][sc as usize];
        let sd = seed + 100 * sc;
        let mk = smooth(-0.05, 0.2, fbm(px, 0.0, pz, f * 1.1, 2, sd + 5) + if sc == 0 { 0.05 } else { 0.0 });
        if mk <= 0.0 {
            continue;
        }
        let wx = px + 0.2 / f * fbm(px, 0.0, pz, f * 1.2, 2, sd + 1) + 0.05 / f * vnoise(px * f * 9.0, 0.0, pz * f * 9.0, sd + 7) + 0.018 / f * vnoise(px * f * 31.0, 0.0, pz * f * 31.0, sd + 9);
        let wz = pz + 0.2 / f * fbm(px + 7.0, 0.0, pz, f * 1.2, 2, sd + 2) + 0.05 / f * vnoise(px * f * 9.0 + 3.0, 0.0, pz * f * 9.0, sd + 8) + 0.018 / f * vnoise(px * f * 31.0 + 5.0, 0.0, pz * f * 31.0, sd + 10);
        let e = 0.05 / f;
        let q = vnoise(wx * f, 0.0, wz * f, sd + 3);
        let qx = (vnoise((wx + e) * f, 0.0, wz * f, sd + 3) - q) / e;
        let qz = (vnoise(wx * f, 0.0, (wz + e) * f, sd + 3) - q) / e;
        let gl = (qx * qx + qz * qz).sqrt() + 1.0e-6;
        let d = q.abs() / gl;
        let w = wmax * (0.4 + 0.6 * mk) * (0.6 + 0.4 * vnoise(px * 6.0, 0.0, pz * 6.0, sd + 4));
        if d < w + 2.0 * foot {
            let c = smooth(w + 0.7 * foot, (w - 0.7 * foot).max(0.0), d) * (2.0 * w / foot.max(1.0e-6)).min(1.0);
            if c > cov {
                cov = c;
                let sg = if q > 0.0 { 1.0 } else { -1.0 };
                gx = sg * qx / gl * c;
                gz = sg * qz / gl * c;
            }
        }
    }
    (cov, gx, gz)
}

/// A moss cushion (rock8.py `moss6`): (colour, shade factor).
fn moss6(p: Vec3f, foot: f32, c: Vec3f, mo: f32) -> (Vec3f, f32) {
    let mut mt = 1.0;
    if foot < 0.006 {
        let (f1, _, hh) = worley(p.x * 330.0, p.y * 330.0, p.z * 330.0, 411);
        let sh = smooth(0.15, 0.55, f1);
        mt = (0.65 + 0.8 * bits(hh, 3, 255)) * (1.0 - 0.55 * sh * smooth(0.006, 0.002, foot));
    }
    let m = vec3f(0.062, 0.080, 0.024) * mt;
    (c + (m - c) * mo, 1.0 - 0.35 * mo)
}

/// The surface's own plane coordinates (the axis its normal leans to most is dropped).
fn plane_uv(p: Vec3f, n: Vec3f) -> (f32, f32) {
    let (ax, ay, az) = (n.x.abs(), n.y.abs(), n.z.abs());
    if ay >= ax && ay >= az {
        (p.x, p.z)
    } else if ax >= az {
        (p.z, p.y)
    } else {
        (p.x, p.y)
    }
}

/// The body's warm light taken back out and lifted (rock8's V3).
fn neutral(c: Vec3f, lift: f32) -> Vec3f {
    let lb = 0.3 * c.x + 0.55 * c.y + 0.15 * c.z;
    let ngr = 1.0 - (1.0 - c.y / (c.x + 1.0e-6)) * RC;
    let nbg = 1.0 - (1.0 - c.z / (c.y + 1.0e-6)) * RC;
    let r = lb / (0.3 + 0.55 * ngr + 0.15 * ngr * nbg) * lift;
    vec3f(r, r * ngr, r * ngr * nbg)
}

/// What a rock hit gives: albedo, shading normal, the relief's darkening of the shade.
pub struct Shade {
    pub albedo: Vec3f,
    pub normal: Vec3f,
    pub rel: f32,
}

/// The bedrock at a hit (mat 0): its baked body `body` (bedrock.rs `body_colour`), the cavity, joint distance and
/// lichen potential there.
pub fn bedrock(p: Vec3f, n: Vec3f, body: Vec3f, cav: f32, jd: f32, pot: f32, foot: f32, seed: i32) -> Shade {
    let up = smooth(-0.1, 0.8, n.y);
    let north = smooth(0.0, 0.7, -n.z) * smooth(0.6, 0.0, n.y.abs());
    let (pu, pv) = plane_uv(p, n);
    let (mut c, _glint) = rock_body(p, neutral(body, RL), foot, seed);
    // the weathered rind on the exposed tops, fresher warm rock on the joint walls and where it spalled
    let mut rz = smooth(0.35, 0.9, n.y) * smooth(-0.15, 0.35, fbm_lod(p.x, p.y, p.z, 1.1, 3, seed + 701, foot));
    let spall = smooth(0.18, 0.32, fbm_lod(p.x + 4.0, p.y, p.z, 3.2, 3, seed + 702, foot)) * smooth(0.3, 0.9, n.y);
    rz *= 1.0 - spall;
    let lm = 0.3 * c.x + 0.55 * c.y + 0.15 * c.z;
    c = c + (vec3f(lm * 0.80, lm * 0.79, lm * 0.74) - c) * (0.38 * rz);
    let fr = smooth(0.6, 0.2, n.y).max(spall) * 0.12;
    c = vec3f(c.x * (1.0 + fr), c.y * (1.0 + 0.7 * fr), c.z * (1.0 + 0.3 * fr));
    let (crk, cgx, cgz) = cracks4(p.x, p.z, foot, seed + 600);
    let dist = smooth(-0.35, 0.35, fbm(p.x, p.y, p.z, 0.7, 2, seed + 433));
    let mut dens = (0.25 + 0.75 * dist) * (0.35 + 0.65 * up) * (1.0 - smooth(0.15, 0.55, cav));
    dens *= smooth(0.015, 0.08, jd);
    dens = (dens + 0.5 * pot).min(1.0);
    let (lc, lcov) = lichen6(pu, pv, dens, foot, seed + 900, c);
    c = lc;
    if crk > 0.0 {
        c = c * (1.0 - 0.6 * crk);
    }
    let mo = (smooth(0.08, 0.0, jd) * smooth(0.1, 0.5, cav) + 0.5 * north * smooth(0.2, 0.6, cav)) * smooth(0.05, 0.45, fbm_lod(p.x, p.y, p.z, 3.0, 3, 410, foot)) * 0.8;
    let mut ms = 1.0;
    if mo > 0.0 {
        let (mc, s) = moss6(p, foot, c, mo);
        c = mc;
        ms = s;
    }
    let amp = 1.0 - 0.55 * lcov;
    let (mut sn, groove, pit) = bump6(p, n, foot, seed, amp);
    if crk > 0.0 {
        sn = vec3f(sn.x - 0.5 * cgx, sn.y, sn.z - 0.5 * cgz).normalize();
    }
    c = c * (1.0 - 0.18 * pit);
    let rel = (1.0 - 0.15 * groove * (1.0 - lcov) - 0.3 * pit - 0.45 * crk) * ms * ((1.0 + sn.y) / (1.0 + n.y)).clamp(0.7, 1.25);
    Shade { albedo: c, normal: sn, rel }
}

/// A loose stone of the summit's own rock (mat 1): `sseed` picks its family.
/// `lichen` scales the crusts' density: none on the floor's gravel and the heap's pebbles (soil_u3: plain pieces of
/// the wall's, the rock's and the soil's colours; stage 3: crusts at the millimetre scale made every pebble read white).
#[allow(clippy::too_many_arguments)]
pub fn loose_stone(p: Vec3f, n: Vec3f, cav: f32, sseed: i32, foot: f32, seed: i32, lichen: f32) -> Shade {
    let up = smooth(-0.1, 0.8, n.y);
    let (pu, pv) = plane_uv(p, n);
    let hs = hash3(sseed, 5, 3, 97);
    let u = bits(hs, 0, 1023);
    let k = 0.80 + 0.4 * bits(hs, 10, 1023);
    let base = if u < 0.5 {
        vec3f(0.23, 0.198, 0.158)
    } else if u < 0.75 {
        vec3f(0.21, 0.203, 0.188)
    } else if u < 0.9 {
        vec3f(0.172, 0.146, 0.116)
    } else {
        vec3f(0.28, 0.25, 0.20)
    } * k;
    let sd = seed + sseed * 7;
    let (mut c, _) = rock_body(p, neutral(base, RL1), foot, sd);
    let dd = smooth(0.1, 0.7, cav);
    c = c + (vec3f(0.06, 0.05, 0.04) - c) * (dd * 0.35);
    let dist = smooth(-0.35, 0.35, fbm(p.x, p.y, p.z, 0.7, 2, seed + 433));
    let dens = (0.25 + 0.75 * dist) * (0.35 + 0.65 * up) * (1.0 - smooth(0.15, 0.55, cav)) * lichen;
    let (lc, lcov) = lichen6(pu, pv, dens, foot, seed + 900, c);
    c = lc;
    let (sn, groove, pit) = bump6(p, n, foot, sd, 1.0 - 0.55 * lcov);
    let pit = pit * 0.4;
    c = c * (1.0 - 0.18 * pit);
    let rel = (1.0 - 0.15 * groove * (1.0 - lcov) - 0.3 * pit) * ((1.0 + sn.y) / (1.0 + n.y)).clamp(0.7, 1.25);
    Shade { albedo: c, normal: sn, rel }
}

/// The wall stone as one geology with variation (mat9.py `stone_class5`).
fn stone_class5(sseed: i32, tone: f32) -> Vec3f {
    let hs = hash3(sseed, 11, 7, 93);
    let u = bits(hs, 0, 1023);
    let c = if u < 0.58 {
        vec3f(0.238, 0.192, 0.140)
    } else if u < 0.66 {
        vec3f(0.196, 0.180, 0.158)
    } else if u < 0.82 {
        vec3f(0.255, 0.198, 0.130)
    } else if u < 0.90 {
        vec3f(0.222, 0.155, 0.110)
    } else if u < 0.97 {
        vec3f(0.300, 0.268, 0.218)
    } else {
        vec3f(0.135, 0.118, 0.100)
    };
    let k = (0.86 + 0.28 * bits(hs, 10, 1023)) * tone;
    let lum = 0.3 * c.x + 0.55 * c.y + 0.15 * c.z;
    (c + (Vec3f::all(lum) - c) * 0.08) * k
}

/// The wall's, the core's and the fallen stone (mat9.py `stone7`): `sseed` the stone's own, `cav` its hollowness,
/// `fill` the runs of dirt down it, `jd` its distance from the ground (damp and moss low down), `tone` its brightness.
#[allow(clippy::too_many_arguments)]
pub fn wall_stone(p: Vec3f, n: Vec3f, sseed: i32, tone: f32, cav: f32, fill: f32, jd: f32, foot: f32, seed: i32) -> Shade {
    let up = smooth(-0.1, 0.8, n.y);
    let north = smooth(0.0, 0.7, -n.z) * smooth(0.6, 0.0, n.y.abs());
    let (pu, pv) = plane_uv(p, n);
    let weather = smooth(0.0, 0.8, -n.x) * smooth(0.7, 0.0, n.y.abs());
    let sd = seed;
    let mut c = stone_class5(sseed, 0.55 + 0.45 * tone.clamp(0.6, 1.5));
    c = c * (1.0 + 0.10 * fbm_lod(p.x, p.y, p.z, 1.3, 3, sd + 2, foot));
    for l in 0..2 {
        let cell = if l == 0 { 0.006 } else { 0.0025 };
        let kk = smooth(cell * 0.9, cell * 0.3, foot);
        if kk > 0.0 {
            let (t, _) = grain_layer(p, 1.0 / cell, sd + 50 + l);
            let w = if l == 0 { 0.30 } else { 0.22 } * kk;
            c = vec3f(c.x * (1.0 + (t.x - 1.0) * w), c.y * (1.0 + (t.y - 1.0) * w), c.z * (1.0 + (t.z - 1.0) * w));
        }
    }
    let rind = smooth(-0.1, 0.35, fbm_lod(p.x + 11.0, p.y, p.z, 0.8, 3, sd + 9, foot));
    c = vec3f(c.x * (1.0 - 0.22 * rind), c.y * (1.0 - 0.24 * rind), c.z * (1.0 - 0.24 * rind));
    let dd = smooth(0.1, 0.7, cav);
    c = c + (vec3f(0.06, 0.05, 0.04) - c) * (dd * 0.35);
    let m2 = 1.0 + 0.16 * fbm_lod(p.x, p.y, p.z, 11.0, 2, sd + 31, foot);
    c = vec3f(c.x * m2, c.y * m2, c.z * m2 * 0.99);
    let st = fbm_lod(p.x, p.y, p.z, 11.0, 3, sd + 41 + sseed.rem_euclid(13), foot);
    let dk = smooth(0.0, 0.3, st) * 0.3;
    let pl = smooth(-0.1, -0.4, st) * 0.15;
    c = vec3f(c.x * (1.0 - dk + pl), c.y * (1.0 - dk + pl), c.z * (1.0 - dk * 0.9 + pl));
    let pat = smooth(-0.25, 0.35, fbm_lod(p.x, p.y * 1.3, p.z, 0.55, 3, 437, foot)) * 0.2;
    let lum2 = 0.3 * c.x + 0.55 * c.y + 0.15 * c.z;
    c = c + (vec3f(lum2 * 0.78, lum2 * 0.76, lum2 * 0.70) - c) * pat;
    let run = fill * (0.5 + 0.5 * smooth(-0.3, 0.3, fbm_lod(p.x, p.y * 0.6, p.z, 1.8, 3, 88, foot)));
    c = vec3f(c.x * (1.0 - 0.5 * run), c.y * (1.0 - 0.48 * run), c.z * (1.0 - 0.45 * run));
    c = vec3f(c.x * (1.0 - 0.12 * weather), c.y * (1.0 - 0.10 * weather), c.z * (1.0 - 0.06 * weather));
    let dens = (0.1 + 0.6 * up + 0.4 * weather) * (1.0 - smooth(0.2, 0.6, cav)) * smooth(-0.15, 0.25, fbm(p.x, p.y, p.z, 0.35, 2, 433) + 0.05) * smooth(0.1, 0.6, jd) * 1.1;
    let (lc, lcov) = lichen6(pu, pv, dens, foot, seed + 920, c);
    c = lc;
    let mo = (smooth(0.75, 0.98, n.y) * 0.5 + north * smooth(1.2, 0.2, jd) * 0.6 + smooth(0.5, 0.0, jd) * 0.4) * smooth(0.15, 0.6, fbm_lod(p.x, p.y, p.z, 3.5, 3, seed + 55, foot)) * 0.6;
    let mut ms = 1.0;
    if mo > 0.0 {
        let (mc, s) = moss6(p, foot, c, mo);
        c = mc;
        ms = s;
    }
    let dmp = smooth(0.6, 0.0, jd) * 0.3;
    c = vec3f(c.x * (1.0 - dmp), c.y * (1.0 - dmp), c.z * (1.0 - dmp * 0.9));
    let (sn, groove, pit) = bump6(p, n, foot, sd, 0.8 * (1.0 - 0.5 * lcov));
    let pit = pit * 0.4;
    c = c * (1.0 - 0.1 * pit);
    let rel = (1.0 - 0.3 * groove - 0.2 * pit) * ms * ((1.0 + sn.y) / (1.0 + n.y)).clamp(0.7, 1.25);
    Shade { albedo: c, normal: sn, rel }
}

/// One sand-grain layer: a tone multiplier faded by the footprint (mat9.py `_grains`).
fn grains(p: Vec3f, inv: f32, seed: i32, foot: f32, cell: f32) -> Vec3f {
    let kk = smooth(cell * 0.9, cell * 0.3, foot);
    if kk <= 0.0 {
        return Vec3f::all(1.0);
    }
    let (f1, f2, hh) = worley(p.x * inv, p.y * inv, p.z * inv, seed);
    let t = bits(hh, 0, 1023);
    let u = bits(hh, 10, 1023);
    let edge = smooth(0.02, 0.10, f2 - f1);
    if t < 0.5 {
        return Vec3f::all(1.0 + 0.10 * (u - 0.5) * kk);
    }
    if t < 0.72 {
        let a = (0.25 + 0.25 * u) * kk * edge;
        return vec3f(1.0 + a, 1.0 + a, 1.0 + a * 0.97);
    }
    if t < 0.9 {
        let a = (-0.4 + 0.2 * u) * kk * edge;
        return Vec3f::all(1.0 + a);
    }
    let a = kk * edge;
    vec3f(1.0 + 0.12 * a, 1.0 - 0.02 * a, 1.0 - 0.18 * a)
}

/// The wall's old lime (mat9.py `lime7`): `base` the lime's own colour, `cav` its depth, `fill` the runs of dirt, `jd`
/// its height over the ground.
pub fn lime(p: Vec3f, n: Vec3f, base: Vec3f, cav: f32, fill: f32, jd: f32, foot: f32, seed: i32) -> Shade {
    let mut c = vec3f(base.x * 1.2, base.y * 1.2, base.z * 1.18);
    c = c * (1.0 + 0.14 * fbm_lod(p.x, p.y, p.z, 3.0, 4, seed + 60, foot));
    let blot = smooth(-0.05, 0.45, fbm_lod(p.x, p.y, p.z, 8.0, 3, seed + 63, foot));
    c = vec3f(c.x * (1.0 - 0.22 * blot), c.y * (1.0 - 0.21 * blot), c.z * (1.0 - 0.18 * blot));
    let dirt = smooth(0.0, 0.5, fbm_lod(p.x + 7.1, p.y, p.z, 4.0, 3, seed + 65, foot));
    c = vec3f(c.x * (1.0 - 0.17 * dirt), c.y * (1.0 - 0.16 * dirt), c.z * (1.0 - 0.13 * dirt));
    let dr = smooth(0.0, 0.5, fbm_lod(p.x + 3.3, p.y, p.z, 1.6, 3, seed + 64, foot));
    c.x *= 1.0 - 0.10 * dr;
    c.z *= 1.0 - 0.14 * dr;
    for l in 0..2 {
        let cell = if l == 0 { 0.0016 } else { 0.0042 };
        let t = grains(p, 1.0 / cell, seed + 66 + l, foot, cell);
        c = vec3f(c.x * t.x, c.y * t.y, c.z * t.z);
    }
    let mut pit = 0.0;
    if foot < 0.006 {
        let (f1, _, hh) = worley(p.x * 160.0, p.y * 160.0, p.z * 160.0, seed + 70);
        if ((hh >> 4) & 15) < 3 + (6.0 * cav) as u32 {
            pit = smooth(0.32, 0.12, f1) * smooth(0.006, 0.002, foot);
        }
    }
    c = vec3f(c.x * (1.0 - 0.3 * pit), c.y * (1.0 - 0.3 * pit), c.z * (1.0 - 0.28 * pit));
    let w = smooth(0.05, 0.6, cav);
    c = vec3f(c.x * (1.0 - 0.18 * w), c.y * (1.0 - 0.17 * w), c.z * (1.0 - 0.15 * w));
    let run = fill * (0.5 + 0.5 * smooth(-0.3, 0.3, fbm_lod(p.x, p.y * 0.6, p.z, 1.8, 3, 88, foot)));
    c = vec3f(c.x * (1.0 - 0.25 * run), c.y * (1.0 - 0.24 * run), c.z * (1.0 - 0.22 * run));
    let dmp = smooth(0.3, 0.0, jd) * smooth(0.0, 0.4, fbm_lod(p.x, p.y, p.z, 2.5, 3, seed + 72, foot));
    c = vec3f(c.x * (1.0 - 0.35 * dmp), c.y * (1.0 - 0.25 * dmp), c.z * (1.0 - 0.4 * dmp));
    let sn = bump_stone(p, n, foot, seed + 62, 0.8 + 1.2 * w);
    let rel = (1.0 - 0.35 * pit) * ((1.0 + sn.y) / (1.0 + n.y)).clamp(0.7, 1.25);
    Shade { albedo: c, normal: sn, rel }
}

/// The summit's and the ruin floor's soil (r7/v3/mat11.py `soil7`): `cav` its hollowness (damp), `turf` the sward's
/// share over it (the apron and the stumps' heaps; 0 on the ground's pockets).
pub fn soil(p: Vec3f, n: Vec3f, cav: f32, turf: f32, foot: f32, seed: i32) -> Shade {
    let north = smooth(0.0, 0.7, -n.z) * smooth(0.6, 0.0, n.y.abs());
    let m = 1.0 + 0.14 * fbm_lod(p.x, p.y, p.z, 3.0, 4, seed + 70, foot);
    let damp = (smooth(0.25, 0.75, cav) + 0.3 * north + 0.35 * smooth(0.1, 0.5, fbm_lod(p.x, p.y, p.z, 0.8, 3, seed + 77, foot))).min(1.0);
    let dust = smooth(-0.1, 0.4, fbm_lod(p.x + 5.0, p.y, p.z, 0.45, 3, seed + 78, foot));
    let mut c = vec3f(0.172, 0.147, 0.116) * m;
    c = c + (vec3f(0.10, 0.082, 0.062) - c) * (damp * 0.7);
    c = c + (vec3f(0.215, 0.197, 0.167) - c) * (dust * 0.25 * (1.0 - damp));
    c = c * (1.0 + 0.22 * fbm_lod(p.x, p.y, p.z, 14.0, 3, seed + 71, foot));
    for l in 0..2 {
        let cell = if l == 0 { 0.0022 } else { 0.006 };
        let t = grains(p, 1.0 / cell, seed + 80 + l, foot, cell);
        c = vec3f(c.x * t.x, c.y * t.y, c.z * t.z);
    }
    let kc = smooth(0.012, 0.004, foot);
    let drift = smooth(-0.15, 0.45, fbm_lod(p.x + 2.3, p.y, p.z, 1.6, 3, seed + 83, foot) + 0.6 * vnoise(p.x * 11.0, p.y * 11.0, p.z * 11.0, seed + 84));
    if kc > 0.0 {
        let (f1, _, hh) = worley(p.x * 110.0, p.y * 110.0, p.z * 110.0, seed + 85);
        if bits(hh, 3, 1023) < 0.10 + 0.45 * drift {
            let rr = 0.28 + 0.2 * bits(hh, 13, 255);
            let chip = smooth(rr, rr * 0.55, f1) * kc;
            let t = bits(hh, 21, 255);
            let lift = 1.3 + 0.4 * t;
            let mut cc = vec3f(c.x * lift, c.y * lift, c.z * lift * 1.03);
            if ((hh >> 5) & 15) == 0 {
                cc = vec3f(0.30, 0.29, 0.26);
            }
            c = c + (cc - c) * chip;
        }
    }
    let kf = 1.0 - kc;
    if kf > 0.0 {
        let s2 = vnoise(p.x * 45.0, p.y * 45.0, p.z * 45.0, seed + 87) + 0.5 * vnoise(p.x * 110.0, p.y * 110.0, p.z * 110.0, seed + 88);
        let pale = smooth(0.25, 0.75, s2) * 0.50 * kf * (0.45 + 0.55 * drift);
        let dark = smooth(-0.3, -0.8, s2) * 0.33 * kf;
        c = c + (vec3f(c.x * 1.7, c.y * 1.7, c.z * 1.75) - c) * pale;
        c = c * (1.0 - dark);
    }
    if foot < 0.008 {
        let kk = smooth(0.008, 0.003, foot);
        let s1 = vnoise(p.x * 260.0, p.y * 260.0, p.z * 260.0, 76);
        c = c * (1.0 - smooth(0.62, 0.85, s1) * 0.15 * kk);
    }
    let mut tk = 0.0;
    if turf > 0.0 {
        let tz = turf + 0.32 * fbm_lod(p.x, p.y, p.z, 7.0, 3, seed + 90, foot) + 0.12 * vnoise(p.x * 38.0, p.y * 38.0, p.z * 38.0, seed + 91);
        tk = 0.30 * smooth(0.3, 0.85, tz);
        if tk > 0.0 {
            let straw = smooth(-0.15, 0.45, fbm_lod(p.x, p.y, p.z, 1.7, 3, seed + 92, foot));
            let mut t = vec3f(0.07 + 0.085 * straw, 0.074 + 0.058 * straw, 0.032 + 0.04 * straw);
            t = t * (1.0 + 0.25 * fbm_lod(p.x, p.y, p.z, 18.0, 3, seed + 94, foot));
            let kc2 = smooth(0.02, 0.006, foot);
            if kc2 > 0.0 {
                let (c1, c2, ch) = worley(p.x * 95.0, p.y * 95.0, p.z * 95.0, seed + 96);
                let tt = bits(ch, 5, 255);
                let m = if tt < 0.35 {
                    vec3f(1.35, 1.25, 1.15)
                } else if tt < 0.6 {
                    vec3f(0.92, 1.07, 0.85)
                } else if tt < 0.8 {
                    vec3f(1.1, 1.08, 1.12)
                } else {
                    Vec3f::all(0.7)
                };
                let edge = smooth(0.05, 0.35, c2 - c1);
                let gp = (1.0 - edge) * 0.3;
                t = vec3f(t.x * (1.0 + (m.x - 1.0) * kc2 * edge), t.y * (1.0 + (m.y - 1.0) * kc2 * edge), t.z * (1.0 + (m.z - 1.0) * kc2 * edge)) * (1.0 - gp * kc2);
            }
            c = c + (t - c) * tk;
        }
    }
    let sn = bump_stone(p, n, foot, seed + 73, 2.6 + 3.0 * tk);
    let rel = ((1.0 + sn.y) / (1.0 + n.y)).clamp(0.7, 1.25) * (1.0 - 0.22 * tk);
    Shade { albedo: c, normal: sn, rel }
}

/// The soil with its clods (r6/u3 soil_u3.py `relief`, mat11.py's clod tones; his stage-2 point 3: "no smooth plane
/// may show"): the clods finer than the mesh as the shading normal (the 4 cm ones always, the 11 cm ones too when
/// `coarse`: the ground mesh's soil, which has none of its own), each clod its own tone, darker in its cracks.
/// `crack` the mesh's own crack share (the heap's 11 cm clods), `turf` the sward's share over it.
#[allow(clippy::too_many_arguments)]
pub fn soil_clods(p: Vec3f, n: Vec3f, cav: f32, crack: f32, turf: f32, foot: f32, seed: i32, coarse: bool) -> Shade {
    let k4 = smooth(0.03, 0.008, foot);
    let k11 = if coarse { smooth(0.08, 0.02, foot) } else { 0.0 };
    let mut nn = n;
    let mut crk = crack;
    if k4 > 0.0 || k11 > 0.0 {
        let lower = 1.0 - 0.45 * turf;
        let h = |x: f32, z: f32| {
            let (mut s, mut c) = (0.0f32, 0.0f32);
            if k4 > 0.0 {
                let (a, cc) = super::apron::clod_layer(x, z, 0.04, 0.009, 11);
                s += a * k4;
                c = c.max(cc * k4);
            }
            if k11 > 0.0 {
                let (a, cc) = super::apron::clod_layer(x, z, 0.11, 0.018, 12);
                s += a * k11;
                c = c.max(cc * k11);
            }
            (s * lower, c)
        };
        let e = (0.5 * foot).clamp(0.0015, 0.01);
        let (h0, c0) = h(p.x, p.z);
        let (hx, _) = h(p.x + e, p.z);
        let (hz, _) = h(p.x, p.z + e);
        let g = vec3f(-(hx - h0) / e, 0.0, -(hz - h0) / e);
        nn = (n + g * n.y.max(0.0)).normalize();
        crk = crk.max(c0);
    }
    let cav2 = cav.max(0.45 * crk);
    let mut s = soil(p, nn, cav2, turf, foot, seed);
    let kq = smooth(0.03, 0.008, foot);
    let mut c = s.albedo;
    if kq > 0.0 {
        let (_, _, qh) = worley(p.x * 28.0, p.y * 28.0, p.z * 28.0, seed + 140);
        let qt = bits(qh, 6, 1023);
        let mq = 1.0 + 0.26 * (qt - 0.5) * kq;
        c = vec3f(c.x * mq, c.y * mq, c.z * mq * (1.0 + 0.04 * (qt - 0.5)));
    }
    let ck = smooth(0.08, 0.4, cav2);
    s.albedo = vec3f(c.x * (1.0 - 0.28 * ck), c.y * (1.0 - 0.28 * ck), c.z * (1.0 - 0.26 * ck));
    s
}

/// The old snow (r8/w2b/snow8.py `snow5`): clean firn under a broad dust veil, grit in clouds, dust on the cups' ridges,
/// a dirty margin; grit specks at two sizes; the firn's coarse grain; the lip's steep face grey and icy with dust layers.
/// `d` the distance in from the edge (m), `cup` the cup's depth 0..1.
pub fn snow(p: Vec3f, n: Vec3f, d: f32, cup: f32, foot: f32, seed: i32) -> Shade {
    let base = 0.56 + 0.04 * fbm(p.x, p.y, p.z, 1.1, 2, seed + 90);
    let mut c = vec3f(base * 0.975, base * 0.985, base);
    let fl = smooth(0.45, 1.0, cup);
    c.x *= 1.0 - 0.04 * fl;
    c.z *= 1.0 + 0.04 * fl;
    let veil = 0.18 + 0.24 * smooth(-0.3, 0.6, fbm(p.x, p.y, p.z, 0.5, 3, seed + 91));
    let mut cl = smooth(0.08, 0.45, fbm_lod(p.x, p.y, p.z, 2.5, 5, seed + 96, foot));
    cl *= 0.55 + 0.45 * smooth(-0.35, 0.35, fbm_lod(p.x, p.y, p.z, 24.0, 2, seed + 95, foot));
    let ridge = smooth(0.45, 0.05, cup);
    let edge = smooth(0.55, 0.0, d) * (0.6 + 0.4 * smooth(-0.2, 0.3, fbm(p.x, p.y, p.z, 3.0, 2, seed + 97)));
    let mut dirt = veil + 0.40 * cl + 0.32 * ridge * (0.6 + cl) + 0.40 * edge;
    let dens = 0.10 + 0.45 * cl + 0.25 * ridge + 0.3 * edge;
    let (f1, _, hh) = worley(p.x * 22.0, p.y * 22.0, p.z * 22.0, seed + 89);
    if bits(hh, 0, 1023) < (cl - 0.25) * 0.9 + 0.5 * edge * cl {
        let rad = 0.12 + 0.35 * bits(hh, 10, 255);
        dirt += (0.25 + 0.4 * bits(hh, 18, 255)) * smooth(rad, rad * 0.4, f1) * smooth(0.06, 0.02, foot);
    }
    if foot < 0.012 {
        let (f1, _, hh) = worley(p.x * 65.0, p.y * 65.0, p.z * 65.0, seed + 92);
        if bits(hh, 0, 1023) < dens {
            dirt += 0.9 * smooth(0.42, 0.18, f1) * smooth(0.012, 0.004, foot);
        }
    }
    if foot < 0.004 {
        let (f1, _, hh) = worley(p.x * 190.0, p.y * 190.0, p.z * 190.0, seed + 93);
        if bits(hh, 0, 1023) < dens {
            dirt += 0.7 * smooth(0.40, 0.15, f1) * smooth(0.004, 0.0015, foot);
        }
    }
    dirt += 0.12 * dens * smooth(0.004, 0.012, foot);
    dirt += 0.10 * fbm_lod(p.x, p.y, p.z, 14.0, 3, seed + 88, foot);
    let dirt = dirt.clamp(0.0, 0.92);
    c = c + (vec3f(0.160, 0.146, 0.126) - c) * dirt;
    let wall = smooth(0.80, 0.35, n.y) * smooth(0.45, 0.02, d);
    if wall > 0.0 {
        let lay = smooth(0.55, 0.9, (p.y * 70.0 + 2.5 * fbm(p.x, p.y, p.z, 4.0, 2, seed + 98)).sin() * 0.5 + 0.5) * (0.5 + 0.5 * smooth(-0.1, 0.3, fbm(p.x, p.y, p.z, 5.0, 2, seed + 99)));
        let w = vec3f(0.40 - 0.16 * lay, 0.41 - 0.15 * lay, 0.44 - 0.14 * lay);
        c = c + (w - c) * (wall * 0.8);
    }
    let sn = bump_stone(p, n, foot, seed + 94, 0.6);
    Shade { albedo: c, normal: sn, rel: 1.0 }
}
