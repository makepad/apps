//! The summit's bedrock (the proof's ground5 chain: ground.py `bedrock`, ground3.py `riser`, ground4.py `jfam`,
//! `plates4`, `grain4`, `basins`, ground5.py `joints5`, `bedrock5`, colour4.py `bake_rock`), as a height function of
//! the ground point and a polar mesh of it for the mesh carrier.
//!
//! The form (sources named in the proof's NOTES.md: Montorfano's and Klippad's rounded slabs, Fouriesburg's plates,
//! Cape Hill's pillows): a broad top along a ridge at -20 degrees, the summit a little south of the viewer, falling away
//! past 42 m; two long joint families whose ledges are broken faces (a worn lip of 1-5 cm, a jagged line in plan, fresh
//! in districts); three short joint families cutting it into blocks, each block's top a tilted facet, their joints
//! open from a hairline to 8 cm, their shoulders rounding into the joint (pillows in some districts, plates in others);
//! exfoliation sheets 3-5 cm thick in cells of 0.4-1.2 m; weathering pans on level tops; lumps at four scales; V cracks
//! 6-16 mm wide; a grain near the eye. Everything fades where the mesh is too coarse to hold it (`sp`, the mesh's own
//! spacing at that radius); finer is shading grain (the material, rock.rs).
//!
//! The smooth quantities (where soil gathers in the hollows, where water runs and stains, the crests) are read off a
//! 10 cm grid of the height and its blurs, as the proof read them off its 5 cm grid.
use makepad_draw::*;

use super::noise::{fbm, h01, smooth, vnoise, vor2};

/// The ruin's outer footprint (x0, x1, z0, z1: metres east and south of the viewer; the chapel's floor is soil).
pub const RUIN: (f32, f32, f32, f32) = (-4.8, 4.8, -10.8, -0.7);
/// Round 1's snow patches (x, z, rx, rz, turn): they lie in shallow bowls pressed into the rock (`snow_dent`), and the
/// old snow of snow.rs lies in them.
pub const SNOW: [(f32, f32, f32, f32, f32); 3] = [(-6.5, 6.0, 2.6, 1.6, 0.5), (-13.0, -15.0, 4.0, 2.2, -0.3), (9.0, -16.0, 2.2, 1.4, 1.0)];
/// The mesh's rings: the azimuth count and the outer radius (metres).
pub const RINGS_AROUND: usize = 1024;
pub const OUTER_M: f32 = 62.0;
/// The grid the smooth fields are read off: its half size and spacing (metres).
const GRID_HALF: f32 = 52.0;
const GRID_RES: f32 = 0.1;

/// 0..1 across a step, foot at t = 0: C1 at both ends, steepest low, round on top.
fn riser(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let s = t * t * (3.0 - 2.0 * t);
    s.powf(0.6)
}

/// The mesh's own spacing at radius r (metres): square cells near, about a map texel radially far off.
pub fn mesh_sp(r: f32) -> f32 {
    let az = std::f32::consts::TAU / RINGS_AROUND as f32;
    if r < 30.0 {
        return (az * r).max(0.004);
    }
    let tex = 0.85 * (std::f32::consts::PI / 1024.0) * (r * r + 2.89) / 1.7;
    tex.max(0.004).min(3.0 * az * r).min(0.25).max(az * r)
}

/// One long joint family with broken faces (ground5.py `joints5`): (offset, groove, distance to the nearest joint, its
/// existence there, riser face).
#[allow(clippy::too_many_arguments)]
fn joints5(x: f32, z: f32, ang: f32, spacing: f32, jit: f32, warp: f32, stepmax: f32, seed: i32, sp: f32) -> (f32, f32, f32, f32, f32) {
    let (sa, ca) = ang.sin_cos();
    let mut s = x * ca + z * sa;
    let t = -x * sa + z * ca;
    s += warp * fbm(x, 0.0, z, 0.12, 3, seed) + 0.25 * warp * fbm(x, 0.0, z, 0.6, 2, seed + 3);
    s += 0.035 * vnoise(t * 9.0, 0.0, s * 3.0, seed + 31) + 0.015 * vnoise(t * 23.0, 0.0, s * 7.0, seed + 32);
    let (mut off, mut dmin, mut emin, mut groove, mut face) = (0.0f32, 1.0e9f32, 0.0f32, 0.0f32, 0.0f32);
    for k in -24..25 {
        let pos = k as f32 * spacing + jit * spacing * (h01(k, 0, 0, seed) - 0.5);
        let ex = smooth(-0.15, 0.25, vnoise(t / 9.0 + 13.7 * k as f32, 0.5, 0.0, seed + 1) + 0.25);
        let step = stepmax * (h01(k, 1, 0, seed) - 0.45) * 2.0 * ex;
        let d = s - pos;
        let ad = d.abs();
        let sg = if step >= 0.0 { 1.0 } else { -1.0 };
        let rw = (0.05 * step.abs() + 0.003).max(2.0 * sp);
        let rr = (step.abs() * 0.12 + 0.01).min(0.05).max(rw);
        let e = d * sg;
        if e >= rr {
            off += if sg > 0.0 { step } else { 0.0 };
        } else if e > -rw {
            let q = (e + rw) / (rw + rr);
            off += if sg > 0.0 { step.abs() * riser(q) } else { -step.abs() * (1.0 - riser(q)) };
            if step.abs() > 0.04 {
                face = face.max(ex * smooth(0.04, 0.12, step.abs()));
            }
        } else {
            off += if sg > 0.0 { 0.0 } else { step };
        }
        if ad < dmin && ex > 0.05 {
            dmin = ad;
            emin = ex;
        }
        if ad < 1.0 && ex > 0.0 {
            let gw = (0.03 + 0.03 * h01(k, 2, 0, seed)).max(1.5 * sp);
            let ef = (e + rw * if step.abs() > 0.01 { 1.0 } else { 0.0 }).abs();
            if ef < gw {
                groove = groove.max((0.03 + 0.05 * h01(k, 3, 0, seed)) * ex * (1.0 - ef / gw).powi(2));
            }
        }
    }
    (off, groove, dmin, emin, face)
}

/// Joint k's position (in spacings) at t along it (ground4.py `jpos`).
fn jpos(k: i32, t: f32, seed: i32) -> f32 {
    k as f32 + 0.5 + 0.5 * (h01(k, 0, 0, seed) - 0.5) + 0.22 * vnoise(t / (1.6 + 2.0 * h01(k, 11, 0, seed)) + 7.7 * k as f32, 0.9, 0.0, seed + 4) + 0.06 * vnoise(t / 0.35 + 3.3 * k as f32, 0.2, 0.0, seed + 6)
}

/// The level of the interval between joints k and k + 1 (ground4.py `jlevel`).
fn jlevel(k: i32, t: f32, sn: f32, spacing: f32, amp: f32, seed: i32) -> f32 {
    let u = 2.0 * h01(k, 7, 0, seed) - 1.0;
    let tilt = 0.10 * (2.0 * h01(k, 12, 0, seed) - 1.0);
    amp * u * u.abs() * 2.0 + 0.35 * amp * vnoise(t / 4.0 + 31.1 * k as f32, 0.3, 0.0, seed + 8) + tilt * (sn - k as f32 - 1.0) * spacing
}

/// One short joint family (ground4.py `jfam`): (level offset, shoulder drop, gap drop, distance to the nearest open
/// joint, riser freshness, distance to the nearest existing joint).
#[allow(clippy::too_many_arguments)]
fn jfam(x: f32, z: f32, ang: f32, spacing: f32, amp: f32, seed: i32, sp: f32, pillow: f32) -> (f32, f32, f32, f32, f32, f32) {
    let (sa, ca) = ang.sin_cos();
    let mut s = x * ca + z * sa;
    let t = -x * sa + z * ca;
    s += 0.9 * fbm(x, 0.0, z, 0.07, 2, seed);
    s *= 1.0 + 0.3 * fbm(x, 0.0, z, 0.03, 2, seed + 5);
    let sn = s / spacing;
    let k0 = sn.floor() as i32;
    let kb = if jpos(k0, t, seed) <= sn { k0 } else { k0 - 1 };
    let (mut shoulder, mut gapd, mut dopen, mut dex, mut fresh) = (0.0f32, 0.0f32, 9.0f32, 9.0f32, 0.0f32);
    let lv_lo = jlevel(kb - 1, t, sn, spacing, amp, seed);
    let lv_c = jlevel(kb, t, sn, spacing, amp, seed);
    let lv_hi = jlevel(kb + 1, t, sn, spacing, amp, seed);
    let mut off = lv_c;
    for side in 0..2 {
        let jn = kb + side;
        let p = jpos(jn, t, seed);
        let gap_lo = (p - jpos(jn - 1, t, seed)) * spacing;
        let gap_hi = (jpos(jn + 1, t, seed) - p) * spacing;
        let gmin = gap_lo.min(gap_hi);
        let e = (sn - p) * spacing;
        let l = 2.0 + 3.0 * h01(jn, 3, 0, seed);
        let ex = smooth(-0.1, 0.4, vnoise(t / l + 17.3 * jn as f32, 0.0, 0.5, seed + 1) + 0.4 * (h01(jn, 4, 0, seed) - 0.55));
        let (lv_a, lv_b) = if side == 0 { (lv_lo, lv_c) } else { (lv_c, lv_hi) };
        let dl = lv_b - lv_a;
        let rw = (0.12 * dl.abs() + 0.008).max(2.0 * sp);
        let w = (rw + (1.0 - ex) * 0.45 * gmin).min(0.45 * gmin);
        let ss = smooth(-w, w, e);
        if side == 0 {
            off += (lv_a - lv_c) * (1.0 - ss);
        } else {
            off += (lv_b - lv_c) * ss;
        }
        if ex > 0.02 {
            let ae = e.abs();
            dex = dex.min(ae);
            if dl.abs() > 0.025 && ae < w {
                fresh = fresh.max(ex * smooth(0.025, 0.08, dl.abs()) * (1.0 - ae / w));
            }
            let wo = (0.003 + 0.085 * h01(jn, 5, 0, seed).powf(5.0)) * ex * ex * (0.45 + 0.55 * smooth(-0.4, 0.4, vnoise(t / 1.3 + 5.1 * jn as f32, 0.0, 0.2, seed + 2)));
            if wo > 0.015 && ae < dopen {
                dopen = ae;
            }
            let rp = 0.08 + 0.27 * h01(jn, 6, 0, seed);
            let rl = 0.010 + 0.03 * h01(jn, 9, 0, seed);
            let r = ((rl + (rp - rl) * pillow) * ex * (0.15 + 25.0 * wo).min(1.0)).min(0.45 * gmin);
            if r > 1.0e-4 && ae < r {
                let qq = 1.0 - ae / r;
                shoulder = shoulder.max(r * (1.0 - (1.0 - qq * qq).max(0.0).sqrt()));
            }
            let hw = 0.5 * wo;
            if hw > 0.0 && ae < hw + 1.5 * sp {
                let fade = smooth(0.4, 1.2, hw / sp.max(1.0e-5));
                let dd = ((2.0 + 2.5 * h01(jn, 10, 0, seed)) * wo + 0.02).min(0.25) * fade;
                let aa = (ae - 0.25 * hw).max(0.0) / (0.75 * hw + 1.5 * sp * (1.0 - fade) + 1.0e-6);
                if aa < 1.0 {
                    gapd = gapd.max(dd * (1.0 - aa * aa).powf(0.7));
                }
            }
        }
    }
    (off, shoulder, gapd, dopen, fresh, dex)
}

/// The level of the exfoliation sheet a cell belongs to (ground3.py `sheet_level`).
fn sheet_level(pu: f32, pv: f32, hid: u32, q: f32, amp: f32, seed: i32) -> f32 {
    let v = amp * fbm(pu * 0.55, 0.0, pv * 0.55, 1.0, 3, seed) + 0.25 * q * (((hid >> 3) & 1023) as f32 / 1023.0 - 0.5);
    let mut lv = (v / q).floor() * q;
    let r = ((hid >> 13) & 1023) as f32 / 1023.0;
    if r < 0.07 {
        lv -= q * (1.0 + ((hid >> 23) & 255) as f32 / 255.0);
    }
    lv
}

/// The exfoliation sheets (ground4.py `plates4`): (height, scar, edge).
fn plates4(x: f32, z: f32, sp: f32, seed: i32, amt: f32) -> (f32, f32, f32) {
    if amt <= 0.0 {
        return (0.0, 0.0, 0.0);
    }
    let ang = 0.42 + 0.3 * fbm(x, 0.0, z, 0.05, 2, seed + 9);
    let (sa, ca) = ang.sin_cos();
    let wx = x + 0.12 * fbm(x, 0.0, z, 0.9, 2, seed + 1) + 0.05 * fbm(x, 0.0, z, 3.5, 2, seed + 2) + 0.015 * vnoise(x * 14.0, 0.0, z * 14.0, seed + 11);
    let wz = z + 0.12 * fbm(x + 3.3, 0.0, z, 0.9, 2, seed + 3) + 0.05 * fbm(x, 0.0, z + 2.1, 3.5, 2, seed + 4) + 0.015 * vnoise(x * 14.0 + 7.7, 0.0, z * 14.0, seed + 12);
    let a = wx * ca + wz * sa;
    let b = -wx * sa + wz * ca;
    let sc = 0.45 + 0.35 * (0.5 + 0.5 * fbm(x, 0.0, z, 0.15, 2, seed + 5));
    let v = vor2(a / (sc * 1.4), b / sc, seed + 6);
    let e = v.edge * sc * 1.15;
    let q = 0.035 + 0.02 * (0.5 + 0.5 * fbm(x, 0.0, z, 0.2, 2, seed + 13));
    let o1 = sheet_level(v.p1.0 * sc * 1.4, v.p1.1 * sc, v.id1, q, 0.10, seed + 10) * amt;
    let o2 = sheet_level(v.p2.0 * sc * 1.4, v.p2.1 * sc, v.id2, q, 0.10, seed + 10) * amt;
    let mut h = o1;
    let mut edge = 0.0;
    if o1 > o2 + 1.0e-5 {
        let w = (0.006 + 0.35 * (o1 - o2)).max(2.5 * sp);
        if e < w {
            let tt = e / w;
            h = o2 + (o1 - o2) * riser(tt);
            edge = 1.0 - tt;
        }
    }
    let r = ((v.id1 >> 13) & 1023) as f32 / 1023.0;
    let scar = if r < 0.07 { amt } else { 0.0 };
    if scar > 0.0 {
        h += 0.006 * fbm(x, 0.0, z, 7.0, 3, seed + 8) * smooth(0.0, 0.03, e);
    }
    (h, scar, edge * amt)
}

/// The grain as form near the eye (ground4.py `grain4`).
fn grain4(x: f32, z: f32, sp: f32, seed: i32) -> f32 {
    let f = smooth(3.0, 5.0, (1.0 / 17.0) / sp.max(1.0e-5));
    if f <= 0.0 {
        return 0.0;
    }
    let wx = x + 0.03 * vnoise(x * 6.0, 0.0, z * 6.0, seed + 5);
    let wz = z + 0.03 * vnoise(x * 6.0 + 3.0, 0.0, z * 6.0, seed + 6);
    let rough = smooth(-0.2, 0.4, fbm(x, 0.0, z, 1.6, 2, seed + 7));
    let g1 = vnoise(wx * 17.0, 0.0, wz * 17.0, seed);
    let f2 = smooth(3.0, 5.0, (1.0 / 40.0) / sp.max(1.0e-5));
    let g2 = vnoise(wx * 41.0, 0.0, wz * 41.0, seed + 1);
    f * (0.0008 + 0.0020 * rough) * g1 + f2 * (0.0004 + 0.0014 * rough) * g2
}

/// Rare weathering pans on level tops (ground4.py `basins`): (height, wetness).
fn basins(x: f32, z: f32, sp: f32, seed: i32, flat: f32) -> (f32, f32) {
    if flat <= 0.0 {
        return (0.0, 0.0);
    }
    let v = vor2(x * 0.9, z * 0.9, seed);
    let i1 = v.id1;
    let r = (i1 & 0xFFFF) as f32 / 65535.0;
    if r > 0.13 {
        return (0.0, 0.0);
    }
    let rad = (0.13 + 0.32 * (((i1 >> 16) & 255) as f32 / 255.0)) * 0.9;
    let dep = 0.03 + 0.07 * (((i1 >> 24) & 255) as f32 / 255.0);
    let rr = v.f1 + 0.10 * fbm(x, 0.0, z, 3.0, 2, seed + 1) + 0.03 * vnoise(x * 16.0, 0.0, z * 16.0, seed + 2);
    let w = (0.12 * rad).max(1.5 * sp * 0.9);
    let k = smooth(rad, rad - w, rr) * flat;
    (-dep * k, k)
}

/// The bare bedrock at a ground point and mesh spacing (ground5.py `bedrock5`).
#[derive(Clone, Copy, Debug, Default)]
pub struct Rock {
    pub h: f32,
    /// Distance to the nearest joint (m).
    pub jd: f32,
    pub tone: f32,
    pub fresh: f32,
    pub basin: f32,
    pub pillow: f32,
    pub shoulder: f32,
    /// Distance to the nearest existing short joint (m).
    pub dex: f32,
}

pub fn bedrock5(x: f32, z: f32, sp: f32) -> Rock {
    let (sa, ca) = 0.35f32.sin_cos();
    let u = x * ca + z * sa;
    let v = -x * sa + z * ca;
    let rr = ((u * 0.75).powi(2) + (v + 1.0).powi(2)).sqrt();
    let mut h = -0.0042 * rr * rr;
    if rr > 42.0 {
        h -= 0.35 * (rr - 42.0).powf(1.35);
    }
    h += 0.55 * fbm(x, 0.0, z, 0.08, 3, 303);
    h += 0.20 * (1.0 - fbm(x, 0.0, z, 0.35, 3, 304).abs()) - 0.1;
    let (oa, la, da, ea, fa) = joints5(x, z, 0.42 + 0.12 * fbm(x, 0.0, z, 0.03, 2, 111), 3.8, 0.9, 0.6, 0.38, 101, sp);
    let (ob, lb, db, eb, fb) = joints5(x, z, 1.80 + 0.12 * fbm(x, 0.0, z, 0.03, 2, 212), 5.2, 0.9, 0.7, 0.26, 202, sp);
    h += oa + ob - la.max(lb) - 0.35 * la.min(lb);
    let pillow = smooth(0.12, 0.38, fbm(x + 40.0, 0.0, z, 0.06, 2, 520));
    let (o1, s1, g1, d1, f1, e1) = jfam(x, z, 0.42 + 0.10 * fbm(x, 0.0, z, 0.04, 2, 531), 1.25, 0.10, 541, sp, pillow);
    let (o2, s2, g2, d2, f2, e2) = jfam(x, z, 1.82 + 0.10 * fbm(x, 0.0, z, 0.04, 2, 532), 1.9, 0.08, 542, sp, pillow);
    let (o3, s3, g3, d3, f3, e3) = jfam(x, z, 1.10 + 0.15 * fbm(x, 0.0, z, 0.04, 2, 533), 3.4, 0.06, 543, sp, pillow);
    h += o1 + o2 + o3;
    let sh_max = s1.max(s2).max(s3);
    let sh = sh_max + 0.5 * (s1 + s2 + s3 - sh_max);
    h -= sh;
    h -= g1.max(g2).max(g3);
    let mut fresh = f1.max(f2).max(f3);
    let dist = smooth(-0.05, 0.25, fbm(x, 0.0, z, 0.35, 2, 590));
    fresh = fresh.max(0.85 * fa.max(fb) * dist);
    h += (0.03 + 0.05 * pillow) * (1.0 - fbm(x, 0.0, z, 0.9, 2, 550).abs()) - 0.03;
    let (ph, scar, pedge) = plates4(x, z, sp, 900, smooth(0.6, 0.1, pillow) * smooth(-0.25, 0.15, fbm(x, 0.0, z, 0.1, 2, 560)));
    h += ph;
    fresh = fresh.max(scar).max(0.7 * pedge);
    let flat = smooth(0.12, 0.35, d1.min(d2).min(d3)) * (1.0 - pillow * 0.5);
    let (bh, bw) = basins(x, z, sp, 570, flat);
    h += bh;
    h += grain4(x, z, sp, 970);
    // the V cracks, 6-16 mm wide and 2-5 cm deep, along warped isolines, broken by a mask, faded where the mesh is too
    // coarse to hold them
    let wx = x + 0.2 * vnoise(x * 1.5, 0.0, z * 1.5, 81);
    let wz = z + 0.2 * vnoise(x * 1.5 + 5.0, 0.0, z * 1.5, 82);
    let q = fbm(wx, 0.0, wz, 0.45, 3, 83);
    let dq = q.abs() / 0.9;
    let msk = smooth(0.15, 0.45, fbm(x, 0.0, z, 0.5, 2, 84));
    let hw = 0.003 + 0.005 * (0.5 + 0.5 * vnoise(x * 4.0, 0.0, z * 4.0, 85));
    let fade = smooth(4.0, 2.0, sp / hw);
    if msk > 0.0 && fade > 0.0 && dq < 3.0 * hw {
        let dep = (0.02 + 0.03 * (0.5 + 0.5 * vnoise(x * 2.0, 0.0, z * 2.0, 87))) * msk * fade;
        if dq < hw {
            h -= dep * (1.0 - (dq / hw).powi(2));
        }
        h -= 0.003 * msk * fade * (1.0 - dq / (3.0 * hw));
    }
    let jd = d1.min(d2).min(d3).min(if ea > 0.3 { da } else { 9.0 }).min(if eb > 0.3 { db } else { 9.0 });
    let tone = 0.5 * fbm(x, 0.0, z, 0.25, 2, 309);
    let dex = e1.min(e2).min(e3);
    Rock { h, jd, tone, fresh, basin: bw, pillow, shoulder: sh, dex }
}

/// A gaussian blur of an n x n grid by `sigma` cells (separable, clamped at the borders).
fn blur(g: &[f32], n: usize, sigma: f32, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Vec<f32> {
    if sigma <= 0.0 {
        return g.to_vec();
    }
    let r = (3.0 * sigma).ceil() as isize;
    let w: Vec<f32> = (-r..=r).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
    let ws: f32 = w.iter().sum();
    let w: Vec<f32> = w.iter().map(|v| v / ws).collect();
    let pass = |src: &[f32], horizontal: bool| -> Vec<f32> {
        let rows: Vec<std::sync::Mutex<Vec<f32>>> = (0..n).map(|_| std::sync::Mutex::new(Vec::new())).collect();
        run(n, &|i| {
            let mut out = vec![0.0f32; n];
            for (j, o) in out.iter_mut().enumerate() {
                let mut s = 0.0;
                for (k, wk) in w.iter().enumerate() {
                    let jj = (j as isize + k as isize - r).clamp(0, n as isize - 1) as usize;
                    s += wk * if horizontal { src[i * n + jj] } else { src[jj * n + i] };
                }
                *o = s;
            }
            if let Ok(mut row) = rows[i].lock() {
                *row = out;
            }
        });
        let mut out = vec![0.0f32; n * n];
        for (i, row) in rows.into_iter().enumerate() {
            let row = row.into_inner().unwrap_or_default();
            for (j, v) in row.into_iter().enumerate() {
                if horizontal {
                    out[i * n + j] = v;
                } else {
                    out[j * n + i] = v;
                }
            }
        }
        out
    };
    let h = pass(g, true);
    pass(&h, false)
}

/// The D8 flow accumulation of an n x n height grid (each cell sends what it holds to its steepest lower neighbour).
fn flow_acc(h: &[f32], n: usize) -> Vec<f32> {
    let mut order: Vec<u32> = (0..(n * n) as u32).collect();
    order.sort_unstable_by(|a, b| h[*b as usize].partial_cmp(&h[*a as usize]).unwrap_or(std::cmp::Ordering::Equal));
    let mut acc = vec![1.0f32; n * n];
    for &c in &order {
        let c = c as usize;
        let (i, j) = ((c / n) as isize, (c % n) as isize);
        let (mut best, mut to) = (0.0f32, usize::MAX);
        for di in -1..=1isize {
            for dj in -1..=1isize {
                if di == 0 && dj == 0 {
                    continue;
                }
                let (ii, jj) = (i + di, j + dj);
                if ii < 0 || jj < 0 || ii >= n as isize || jj >= n as isize {
                    continue;
                }
                let o = ii as usize * n + jj as usize;
                let d = (h[c] - h[o]) / if di != 0 && dj != 0 { 1.4142 } else { 1.0 };
                if d > best {
                    best = d;
                    to = o;
                }
            }
        }
        if to != usize::MAX {
            acc[to] += acc[c];
        }
    }
    acc
}

/// The bedrock's smooth fields on the grid, and the ground heights things stand on.
pub struct Field {
    /// How far the summit's frame is lifted into the map's (the eye over the rock at its feet): set by `summit::build`.
    pub lift: f32,
    n: usize,
    /// The bedrock's height (with the snow bowls), its 0.25 m blur, its 0.7 m blur.
    h: Vec<f32>,
    b1: Vec<f32>,
    b07: Vec<f32>,
    /// Where soil gathers (the hollow under the blurs, but off the risers' feet), where water runs, the crests.
    hollow: Vec<f32>,
    wet: Vec<f32>,
    crest: Vec<f32>,
    /// The ground with its soil, its ruin floor and its snow bowls: what a thing set on the summit stands on.
    support: Vec<f32>,
    /// The soil's depth there.
    fill: Vec<f32>,
    /// The settled heap along the chapel's walls (apron.rs), once laid: its height over the ground there.
    apron: Vec<f32>,
}

impl Field {
    pub fn build(run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> Field {
        let n = (2.0 * GRID_HALF / GRID_RES).round() as usize + 1;
        let rows: Vec<std::sync::Mutex<Vec<f32>>> = (0..n).map(|_| std::sync::Mutex::new(Vec::new())).collect();
        run(n, &|i| {
            let z = -GRID_HALF + i as f32 * GRID_RES;
            let row: Vec<f32> = (0..n)
                .map(|j| {
                    let x = -GRID_HALF + j as f32 * GRID_RES;
                    let sp = mesh_sp((x * x + z * z).sqrt()).max(GRID_RES);
                    bedrock5(x, z, sp).h
                })
                .collect();
            if let Ok(mut r) = rows[i].lock() {
                *r = row;
            }
        });
        let mut h = Vec::with_capacity(n * n);
        for r in rows {
            h.extend(r.into_inner().unwrap_or_default());
        }
        let res = GRID_RES;
        let b1 = blur(&h, n, 0.25 / res, run);
        let b2 = blur(&h, n, 0.8 / res, run);
        let b07 = blur(&h, n, 0.7 / res, run);
        let b03 = blur(&h, n, 0.3 / res, run);
        let b015 = blur(&h, n, 0.15 / res, run);
        let mut hollow: Vec<f32> = (0..n * n).map(|k| (b1[k] - h[k]).max(0.0) + 0.5 * (b2[k] - h[k]).max(0.0)).collect();
        // the risers' feet: no soil fillet along them (ground5.py `riser_foot`)
        let mut steep = vec![false; n * n];
        for i in 1..n - 1 {
            for j in 1..n - 1 {
                let gx = (h[i * n + j + 1] - h[i * n + j - 1]) / (2.0 * res);
                let gz = (h[(i + 1) * n + j] - h[(i - 1) * n + j]) / (2.0 * res);
                steep[i * n + j] = (gx * gx + gz * gz).sqrt() > 1.1;
            }
        }
        let reach = (0.3 / res) as isize;
        let mut band = vec![0.0f32; n * n];
        for i in 0..n {
            for j in 0..n {
                let k = i * n + j;
                if steep[k] || !(h[k] < b015[k] - 0.002) {
                    continue;
                }
                let mut near = false;
                'search: for di in -reach..=reach {
                    for dj in -reach..=reach {
                        let (ii, jj) = (i as isize + di, j as isize + dj);
                        if ii >= 0 && jj >= 0 && (ii as usize) < n && (jj as usize) < n && steep[ii as usize * n + jj as usize] {
                            near = true;
                            break 'search;
                        }
                    }
                }
                if near {
                    band[k] = 1.0;
                }
            }
        }
        let band = blur(&band, n, 0.75, run);
        for k in 0..n * n {
            hollow[k] *= 1.0 - 0.85 * (band[k] * 1.5).clamp(0.0, 1.0);
        }
        // where water runs off the rock after rain and melt (D8 flow accumulation over the 1 m blur, counted in the
        // proof's 5 cm cells)
        let b10 = blur(&h, n, 1.0 / res, run);
        let acc = flow_acc(&b10, n);
        let cell = (res / 0.05) * (res / 0.05);
        let wet: Vec<f32> = acc.iter().map(|a| (((a * cell).ln_1p() - 3.0) / 3.5).clamp(0.0, 1.0)).collect();
        let wet: Vec<f32> = blur(&wet, n, 0.6, run).into_iter().map(|w| (w * 1.4).clamp(0.0, 1.0)).collect();
        let crest: Vec<f32> = (0..n * n).map(|k| ((h[k] - b03[k]) / 0.05).clamp(0.0, 1.0)).collect();
        let mut f = Field { lift: 0.0, n, h, b1, b07, hollow, wet, crest, support: Vec::new(), fill: Vec::new(), apron: Vec::new() };
        // the ground things stand on, on the same grid
        let mut support = vec![0.0f32; n * n];
        let mut fill = vec![0.0f32; n * n];
        for i in 0..n {
            for j in 0..n {
                let (x, z) = (-GRID_HALF + j as f32 * res, -GRID_HALF + i as f32 * res);
                let k = i * n + j;
                let (y, fl) = f.soiled(x, z, f.h[k]);
                support[k] = y - snow_dent(x, z);
                fill[k] = fl;
            }
        }
        f.support = support;
        f.fill = fill;
        f
    }

    fn sample(&self, g: &[f32], x: f32, z: f32) -> f32 {
        let n = self.n;
        let fi = (z + GRID_HALF) / GRID_RES;
        let fj = (x + GRID_HALF) / GRID_RES;
        if !(fi >= 0.0 && fj >= 0.0 && fi <= (n - 1) as f32 && fj <= (n - 1) as f32) {
            return 0.0;
        }
        let i0 = (fi.floor() as usize).min(n - 2);
        let j0 = (fj.floor() as usize).min(n - 2);
        let (a, b) = ((fi - i0 as f32).clamp(0.0, 1.0), (fj - j0 as f32).clamp(0.0, 1.0));
        let k = i0 * n + j0;
        g[k] * (1.0 - a) * (1.0 - b) + g[k + 1] * (1.0 - a) * b + g[k + n] * a * (1.0 - b) + g[k + n + 1] * a * b
    }

    fn inside(&self, x: f32, z: f32) -> bool {
        x.abs() < GRID_HALF - GRID_RES && z.abs() < GRID_HALF - GRID_RES
    }

    /// The bedrock height `h` at (x, z) with its soil fill and the ruin's floor (ground3.py `ground_full3`, ground5.py
    /// `ruin_floor_v5`): (height, soil depth).
    pub fn soiled(&self, x: f32, z: f32, h: f32) -> (f32, f32) {
        if !self.inside(x, z) {
            return (h, 0.0);
        }
        let hollow = self.sample(&self.hollow, x, z);
        let b1 = self.sample(&self.b1, x, z);
        let patch = smooth(-0.3, 0.3, fbm(x, 0.0, z, 0.3, 3, 501));
        let mut fill = (hollow - 0.02).clamp(0.0, 0.25) * patch;
        fill = (fill * 0.8).min((b1 - h - 0.005).max(0.0)) / 0.8;
        let hs = h + fill * 0.8;
        let (x0, x1, z0, z1) = RUIN;
        let d = (x - (x0 + 0.5)).min((x1 - 0.5) - x).min(z - (z0 + 0.5)).min((z1 - 0.5) - z);
        let inside = (d / 0.5).clamp(0.0, 1.0);
        if inside > 0.0 {
            let b = self.sample(&self.b07, x, z);
            let lvl = b + 0.04 + 0.035 * fbm(x, 0.0, z, 0.6, 3, 401) + 0.015 * fbm(x, 0.0, z, 3.0, 2, 402);
            let f = (lvl - hs).clamp(0.0, 0.35) * inside;
            return (hs + f, fill + f);
        }
        (hs, fill)
    }

    /// What a thing set on the summit stands on at (x, z): the rock, its soil, the ruin's floor and the snow bowls
    /// (metres, the summit's own frame: 0 near the viewer's feet).
    pub fn ground(&self, x: f32, z: f32) -> f32 {
        if self.inside(x, z) {
            self.sample(&self.support, x, z)
        } else {
            bedrock5(x, z, mesh_sp((x * x + z * z).sqrt()).max(0.25)).h - snow_dent(x, z)
        }
    }

    /// Lays the heap along the chapel's walls over the ground things stand on (fall6.py `build_fall`: the support's
    /// top raised by the heap), `ah(x, z)` its height, over the ruin's box grown by `pad` metres.
    pub fn lay_apron(&mut self, ah: &(dyn Fn(f32, f32) -> f32 + Sync), pad: f32) {
        let n = self.n;
        let (x0, x1, z0, z1) = RUIN;
        let mut apron = vec![0.0f32; n * n];
        let j0 = (((x0 - pad + GRID_HALF) / GRID_RES).floor().max(0.0)) as usize;
        let j1 = ((((x1 + pad + GRID_HALF) / GRID_RES).ceil()) as usize).min(n - 1);
        let i0 = (((z0 - pad + GRID_HALF) / GRID_RES).floor().max(0.0)) as usize;
        let i1 = ((((z1 + pad + GRID_HALF) / GRID_RES).ceil()) as usize).min(n - 1);
        for i in i0..=i1 {
            for j in j0..=j1 {
                let (x, z) = (-GRID_HALF + j as f32 * GRID_RES, -GRID_HALF + i as f32 * GRID_RES);
                let a = ah(x, z);
                if a > 0.004 {
                    let k = i * n + j;
                    apron[k] = a;
                    self.support[k] += a;
                }
            }
        }
        self.apron = apron;
    }

    /// The heap's height over the ground at (x, z) (0 before it is laid and away from the walls).
    pub fn apron(&self, x: f32, z: f32) -> f32 {
        if self.apron.is_empty() || !self.inside(x, z) { 0.0 } else { self.sample(&self.apron, x, z) }
    }

    pub fn soil(&self, x: f32, z: f32) -> f32 {
        if self.inside(x, z) { self.sample(&self.fill, x, z) } else { 0.0 }
    }

    pub fn cavity(&self, x: f32, z: f32) -> f32 {
        (self.sample(&self.hollow, x, z) / 0.08).clamp(0.0, 1.0)
    }

    pub fn wetness(&self, x: f32, z: f32) -> f32 {
        self.sample(&self.wet, x, z)
    }

    pub fn crest(&self, x: f32, z: f32) -> f32 {
        self.sample(&self.crest, x, z)
    }

    /// The bare bedrock (no soil) on the grid.
    pub fn rock(&self, x: f32, z: f32) -> f32 {
        if self.inside(x, z) { self.sample(&self.h, x, z) - snow_dent(x, z) } else { self.ground(x, z) }
    }
}

/// The shallow bowls the old snow lies in (ground.py `snow_mask_dent`).
pub fn snow_dent(x: f32, z: f32) -> f32 {
    let mut dent = 0.0;
    for &(cx, cz, rx, rz, a) in &SNOW {
        let (sa, ca) = a.sin_cos();
        let u = ((x - cx) * ca + (z - cz) * sa) / (rx * 1.6);
        let v = (-(x - cx) * sa + (z - cz) * ca) / (rz * 1.6);
        dent += 0.45 * (1.0 - (u * u + v * v)).clamp(0.0, 1.0).powi(2);
    }
    dent
}

/// The colour zones (colour4.py `_zones`).
fn zones(x: f32, y: f32, z: f32) -> [f32; 6] {
    [
        fbm(x, 0.0, z, 0.22, 3, 701),
        fbm(x + 9.0, 0.0, z, 0.45, 3, 702),
        fbm(x, 0.0, z - 4.0, 0.12, 3, 703),
        fbm(x, y * 2.0, z, 1.6, 3, 704),
        fbm(x, 0.0, z, 0.9, 3, 705),
        fbm(x - 3.0, 0.0, z, 0.10, 2, 706),
    ]
}

/// The bedrock's weathering colour and its lichen potential at a vertex (colour4.py `bake_rock`), from its point, its
/// normal and the fields there.
#[allow(clippy::too_many_arguments)]
pub fn body_colour(p: Vec3f, n: Vec3f, rock: &Rock, crest: f32, cav: f32, wet: f32, fill: f32) -> (Vec3f, f32) {
    const RIND: Vec3f = Vec3f { x: 0.200, y: 0.122, z: 0.072 };
    const RIND_DK: Vec3f = Vec3f { x: 0.105, y: 0.082, z: 0.064 };
    const ORANGE: Vec3f = Vec3f { x: 0.280, y: 0.140, z: 0.055 };
    const FRESH: Vec3f = Vec3f { x: 0.400, y: 0.320, z: 0.215 };
    const GREY: Vec3f = Vec3f { x: 0.215, y: 0.208, z: 0.192 };
    const GREY_DK: Vec3f = Vec3f { x: 0.120, y: 0.118, z: 0.112 };
    const STAIN: Vec3f = Vec3f { x: 0.032, y: 0.030, z: 0.027 };
    const HOLLOW: Vec3f = Vec3f { x: 0.060, y: 0.050, z: 0.040 };
    let zn = zones(p.x, p.y, p.z);
    let up = ((n.y - 0.55) / 0.4).clamp(0.0, 1.0);
    let steep = ((0.88 - n.y) / 0.35).clamp(0.0, 1.0);
    let toward = |c: Vec3f, to: Vec3f, k: f32| c + (to - c) * k;
    let pillow = rock.pillow;
    let dk = (((zn[2] + 0.35) / 0.8).clamp(0.0, 1.0).powf(1.5) * 0.8 + 0.25 * pillow).clamp(0.0, 1.0);
    let mut c = toward(RIND, RIND_DK, dk);
    let org = ((zn[1] + 0.25) / 0.75).clamp(0.0, 1.0).powi(2) * (1.0 - 0.6 * dk);
    c = toward(c, ORANGE, 0.6 * org);
    let gz = zn[0] + 0.25 * crest + 0.18 * up - 0.5 * cav - 0.6 * wet + 0.12 * zn[4] + 0.15 * pillow - 0.22;
    let grey = ((gz + 0.05) / 0.35).clamp(0.0, 1.0);
    let gcol = GREY_DK + (GREY - GREY_DK) * (0.75 - 0.5 * pillow);
    c = toward(c, gcol, 0.5 * grey);
    let fd = ((zn[4] - 0.05) / 0.3).clamp(0.0, 1.0) * ((zn[1] + 0.1) / 0.4).clamp(0.0, 1.0);
    let fr = rock.fresh.clamp(0.0, 1.0) * (1.0 - 0.6 * wet) * fd;
    c = toward(c, FRESH, 0.6 * fr);
    let mut st = steep * (0.25 + 1.2 * wet).clamp(0.0, 1.0) * ((zn[3] + 0.15) / 0.3).clamp(0.0, 1.0);
    st = (st + 0.6 * wet * ((zn[3] + 0.3) / 0.3).clamp(0.0, 1.0)).clamp(0.0, 1.0);
    c = toward(c, STAIN, 0.75 * st);
    let mut hol = (cav * 0.8).max((1.0 - rock.jd / 0.05).clamp(0.0, 1.0) * 0.7).clamp(0.0, 1.0);
    hol = hol.max(0.85 * rock.basin);
    c = toward(c, HOLLOW, 0.75 * hol);
    let soil = (fill / 0.025).clamp(0.0, 1.0);
    let sc = vec3f(0.075, 0.058, 0.042) + vec3f(0.09, 0.075, 0.06) * (((zn[4] + 0.2) / 0.5).clamp(0.0, 1.0) * (1.0 - (wet * 2.0).clamp(0.0, 1.0)));
    c = toward(c, sc, 0.85 * soil);
    // meltwater below the old snow: darker and wetter round each patch, drawn out downhill
    let mut wetm = 0.0f32;
    let hz = (n.x * n.x + n.z * n.z).sqrt() + 1.0e-6;
    for &(cx, cz, rx, rz, a) in &SNOW {
        let (sa, ca) = a.sin_cos();
        let (du, dv) = (p.x - cx, p.z - cz);
        let u = (du * ca + dv * sa) / rx;
        let v = (-du * sa + dv * ca) / rz;
        let q = (u * u + v * v).sqrt();
        let dl = (du * du + dv * dv).sqrt() + 1.0e-6;
        let down = ((du * n.x + dv * n.z) / (dl * hz)).clamp(0.0, 1.0) * (hz / 0.15).clamp(0.0, 1.0);
        let qe = q - 1.6 * down * ((2.6 - q) / 1.0).clamp(0.0, 1.0) + 0.35 * zn[4];
        wetm = wetm.max(((2.0 - qe) / 0.7).clamp(0.0, 1.0));
    }
    c = c * (1.0 - 0.6 * wetm);
    c.z *= 1.0 - 0.06 * wetm;
    c = c * (1.0 + 0.15 * rock.tone);
    let lip = (1.0 - (rock.dex - 0.08).abs() / 0.10).clamp(0.0, 1.0);
    let seedp = crest.max(0.8 * lip) * ((zn[5] + 0.20) / 0.30).clamp(0.0, 1.0);
    let pot = seedp.max(0.30 * grey) * (0.3 + up).clamp(0.0, 1.0) * (1.0 - (cav * 2.0).clamp(0.0, 1.0)) * (1.0 - (wet * 2.0).clamp(0.0, 1.0));
    (c, pot)
}

/// The ring radii of the polar mesh (ground3.py `ring_radii3` at RINGS_AROUND).
fn ring_radii(r0: f32, r1: f32) -> Vec<f32> {
    let mut rs = vec![r0];
    while *rs.last().unwrap_or(&r1) < r1 {
        let r = *rs.last().unwrap_or(&r1);
        let az = std::f32::consts::TAU / RINGS_AROUND as f32;
        let dr = if r < 30.0 { (az * r).max(0.004) } else { mesh_sp(r) };
        rs.push(r + dr);
    }
    rs
}

/// The polar mesh of the ground out to OUTER_M: its vertices' points and fields, and its triangles (counter-clockwise
/// seen from above). Built over `run`'s workers, a ring each.
pub fn ground_mesh(field: &Field, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> (Vec<Vec3f>, Vec<(Rock, f32, f32)>, Vec<u32>) {
    let rs = ring_radii(0.25, OUTER_M);
    let nth = RINGS_AROUND;
    let nr = rs.len();
    let rows: Vec<std::sync::Mutex<Vec<(Vec3f, Rock, f32, f32)>>> = (0..nr).map(|_| std::sync::Mutex::new(Vec::new())).collect();
    run(nr, &|i| {
        let r = rs[i];
        let sp = mesh_sp(r);
        let row: Vec<(Vec3f, Rock, f32, f32)> = (0..nth)
            .map(|j| {
                let th = (j as f32 + if i % 2 == 1 { 0.5 } else { 0.0 }) * std::f32::consts::TAU / nth as f32;
                let (x, z) = (r * th.sin(), -r * th.cos());
                let rock = bedrock5(x, z, sp);
                let (h, fill) = field.soiled(x, z, rock.h);
                (vec3f(x, h - snow_dent(x, z), z), rock, fill, field.cavity(x, z))
            })
            .collect();
        if let Ok(mut row_out) = rows[i].lock() {
            *row_out = row;
        }
    });
    let mut points = Vec::with_capacity(nr * nth + 1);
    let mut rocks = Vec::with_capacity(nr * nth + 1);
    for row in rows {
        for (p, rock, fill, cav) in row.into_inner().unwrap_or_default() {
            points.push(p);
            rocks.push((rock, fill, cav));
        }
    }
    // the centre: the first ring's mean
    let c: f32 = points[..nth].iter().map(|p| p.y).sum::<f32>() / nth as f32;
    points.push(vec3f(0.0, c, 0.0));
    rocks.push(rocks[0]);
    let mut idx = Vec::with_capacity((nr - 1) * nth * 6 + nth * 3);
    for i in 0..nr - 1 {
        for j in 0..nth {
            let a = (i * nth + j) as u32;
            let b = (i * nth + (j + 1) % nth) as u32;
            let cc = ((i + 1) * nth + j) as u32;
            let d = ((i + 1) * nth + (j + 1) % nth) as u32;
            idx.extend_from_slice(&[a, cc, b, b, cc, d]);
        }
    }
    let centre = (nr * nth) as u32;
    for j in 0..nth {
        idx.extend_from_slice(&[centre, j as u32, ((j + 1) % nth) as u32]);
    }
    // each triangle facing up
    for t in idx.chunks_mut(3) {
        let (a, b, c) = (points[t[0] as usize], points[t[1] as usize], points[t[2] as usize]);
        if Vec3f::cross(b - a, c - a).y < 0.0 {
            t.swap(1, 2);
        }
    }
    (points, rocks, idx)
}
