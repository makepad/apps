//! The stone the chapel shed (the proof's fall5/fall6, REFERENCES.md section 4 "Fallen stone"; his "stones dont stack
//! like that. and especially not after 100 years"): whole and half face stones nearest the walls, lying flat and half
//! sunk on both sides, more where more was lost and fewer and smaller in the breach; fractured pieces graded many small
//! to few large spreading 1 to 4 m out (the rubble scan's grading: per square metre a handful of 10-20 cm, dozens of
//! 2-10 cm, the grit left to the soil's grain); the room's floor a patchy layer of it; each piece seated on one of its
//! stable faces on the local plane and sunk 35-65 %.
use makepad_draw::*;

use super::bedrock::Field;
use super::chapel::{Chapel, T_WALL};
use super::noise::{fbm, smooth, vnoise, Rng};
use super::stones::{self, Library};
use crate::mesh_scene::Instance;

/// Whether (x, z) lies in an old snow patch's bowl (grown by r).
pub fn in_snow(x: f32, z: f32, r: f32) -> bool {
    super::bedrock::SNOW.iter().any(|&(cx, cz, rx, rz, a)| {
        let (sa, ca) = a.sin_cos();
        let u = ((x - cx) * ca + (z - cz) * sa) / (rx + r);
        let v = (-(x - cx) * sa + (z - cz) * ca) / (rz + r);
        u * u + v * v < 1.0
    })
}

#[allow(clippy::too_many_arguments)]
pub fn fall(field: &Field, ch: &Chapel, libs: &[Library], firsts: &[u32; 4], lift: Vec3f, seed: u32, out: &mut Vec<Instance>, occupied: &mut Vec<(f32, f32, f32)>) {
    let mut r = Rng::new(seed as u64 * 5381 + 29);
    let ground = |x: f32, z: f32| super::apron::top(field, x, z);
    let put = |r: &mut Rng, cls: usize, size: f32, x: f32, z: f32, sink: f32, out: &mut Vec<Instance>| {
        let lib = &libs[cls];
        let k = r.int(0, lib.stones.len() as i32) as usize;
        let (foot, m) = stones::place(lib, k, size, x, z, r.range(0.0, 6.3), r.range(0.0, 0.12), sink, &ground, r);
        out.push(stones::instance(firsts[cls] + k as u32, foot + lift, &m, Vec3f::all(size), r.next_u32()));
    };
    let half_t = T_WALL * 0.5;
    for w in &ch.walls {
        let (a, b) = w.span();
        let mut u = a;
        while u < b {
            for side in [1.0f32, -1.0] {
                let lost = ch.lost(w, u, side);
                let stand = w.profile(u, side);
                let breach = ((0.45 - stand) / 0.25).clamp(0.0, 1.0);
                let n_frag = (lost * 6.0 * (1.0 - 0.55 * breach) + r.f()) as usize;
                for _ in 0..n_frag {
                    let d = half_t + 0.05 + r.f().max(1.0e-6).ln().abs() * (0.5 + 0.4 * lost.min(2.5));
                    let p = w.world(u + r.range(-0.15, 0.15), 0.0, side * d, 0.0, 1.0);
                    if (p.x * p.x + p.z * p.z) < 0.5 || ch.in_standing(p.x, p.z, 0.02) || in_snow(p.x, p.z, 0.1) {
                        continue;
                    }
                    // fall6: about one fragment of 4.5-12 cm to three bits of grit of 1.2-3.5 cm (half-axes)
                    let size = if r.f() < 0.24 { r.range(0.045f32.ln(), 0.12f32.ln()).exp() } else { r.range(0.012f32.ln(), 0.035f32.ln()).exp() };
                    let size = size * (1.0 - 0.4 * breach);
                    let cls = class_of(2.0 * size);
                    let sink = r.range(0.35, 0.65);
                    put(&mut r, cls, size, p.x, p.z, sink, out);
                }
                // a whole or half face stone now and then, nearest the wall, flat and half sunk
                if r.f() < 0.095 * lost * (1.0 - 0.8 * breach) {
                    let d = half_t + r.range(0.1, 0.9);
                    let p = w.world(u, 0.0, side * d, 0.0, 1.0);
                    if !ch.in_walls(p.x, p.z, 0.05) && (p.x * p.x + p.z * p.z) > 1.0 && !in_snow(p.x, p.z, 0.2) {
                        // fall6 `_block`: a face stone as fractured stone with worn arrises, lying on a broad face
                        // and half sunk (stage 3: the wall's rounded rubble bodies, then its dressed blocks, lay here
                        // as brown loaves)
                        let size = r.range(0.14, 0.3);
                        let sink = r.range(0.45, 0.68);
                        put(&mut r, 0, size, p.x, p.z, sink, out);
                        occupied.push((p.x, p.z, size));
                    }
                }
            }
            u += 0.2;
        }
    }
    // the floor and the heap: the rubble scan's grading in drifts (fall6.py `gravel_layer6`; his stage-2 point 5: "mix
    // sizes and half-sink them in the rough soil"): per square metre 900 pieces of 1.2-2 cm, 320 of 2-5 cm, 40 of 5-10
    // cm and 8 of 10-20 cm where the drift is full, thinned by `floor_density` (thick at the wall feet, in hollows, on
    // the heap and over the room, nothing on the trodden path, a sprinkle 1-3 m out), the big ones first and apart
    gravel_layer(field, ch, libs, firsts, lift, seed, out, occupied);
    // the heap's own top soil (soil_u3.py `pebbles`): angular pebbles 1.2-7.5 cm in drifts, fewer under turf
    heap_pebbles(field, libs, firsts, lift, seed, out, occupied);
}

/// Distance to the nearest wall face of the chapel (inside or out), and whether (x, z) lies inside its room
/// (floor4.py `wall_dist`).
pub fn wall_dist(x: f32, z: f32) -> (f32, bool) {
    let (xi, zw, ze, t) = (4.0f32, -10.0f32, -1.5f32, T_WALL);
    if x > -xi && x < xi && z > zw && z < ze {
        return ((x + xi).min(xi - x).min(z - zw).min(ze - z), true);
    }
    let dx = (-xi - t - x).max(x - (xi + t)).max(0.0);
    let dz = (zw - t - z).max(z - (ze + t)).max(0.0);
    ((dx * dx + dz * dz).sqrt(), false)
}

/// The trodden way from the breach in the east wall to the west door: a wandering band 0.5-0.8 m wide (floor4.py
/// `path_k`).
pub fn path_k(x: f32, z: f32) -> f32 {
    if !(-10.2..=1.8).contains(&z) {
        return 0.0;
    }
    let xc = 0.2 + 0.35 * (z * 0.55 + 0.7).sin() + 0.12 * vnoise(z * 0.9, 0.0, 0.3, 991);
    let w = 0.3 + 0.1 * vnoise(z * 1.3, 0.0, 0.7, 992);
    smooth(w + 0.25, w - 0.05, (x - xc).abs() + 0.06 * vnoise(x * 6.0, 0.0, z * 6.0, 993))
}

/// Where small stone lies thick, 0..1 (floor4.py `drift_k`): against the wall feet, in hollows, on the heap, over the
/// room; ragged patches of very different sizes; nothing on the path.
fn drift_k(x: f32, z: f32, cav: f32, apron: f32) -> f32 {
    let (d, ins) = wall_dist(x, z);
    let foot = (-d / 0.45).exp();
    let base = 0.55 * foot + 0.45 * (cav * 1.5).min(1.0) + 0.5 * (apron / 0.1).min(1.0) + if ins { 0.24 } else { 0.0 };
    let n = fbm(x, 0.0, z, 0.8, 3, 1701) + 0.55 * fbm(x, 0.0, z, 2.6, 2, 1702) + 0.25 * vnoise(x * 9.0, 0.0, z * 9.0, 1703);
    smooth(0.42, 0.78, base + 0.5 * n) * (1.0 - path_k(x, z))
}

/// How thick the small stone lies, 0..1 (fall5.py `floor_density`): the drifts, a base cover inside the walls, fading to
/// a sprinkle 1-3 m outside.
fn floor_density(field: &Field, x: f32, z: f32) -> f32 {
    let ap = field.apron(x, z).clamp(0.0, 0.3);
    let dk = drift_k(x, z, field.cavity(x, z), ap);
    let (d, ins) = wall_dist(x, z);
    let base = if ins { 0.22 + 0.78 * dk } else { (0.02 + 0.7 * dk) * (-d / 0.8).exp().max((ap / 0.06).clamp(0.0, 1.0)) };
    (base * (1.0 - 0.9 * path_k(x, z))).clamp(0.0, 1.0)
}

/// How much (x, z) lies in a breach, 0..1 (fall6.py `breach_field`): a wall down to under 0.45 m, fading over 1.5 m.
fn breach_k(ch: &Chapel, x: f32, z: f32) -> f32 {
    let mut best = 0.0f32;
    for w in &ch.walls {
        let (u, n) = w.local(x, z);
        let (a, b) = w.span();
        if u < a - 1.0 || u > b + 1.0 {
            continue;
        }
        let uc = u.clamp(a, b);
        let low = ((0.45 - w.profile(uc, 1.0).min(w.profile(uc, -1.0))) / 0.25).clamp(0.0, 1.0);
        best = best.max(low * (-(n.abs() - T_WALL / 2.0).max(0.0) / 1.5).exp());
    }
    best
}

/// A size from the rubble scan's grading, N(> s) ~ s^-alpha (floor4.py `graded_size`).
fn graded(r: &mut Rng, smin: f32, smax: f32, alpha: f32) -> f32 {
    let (a, b) = (smin.powf(-alpha), smax.powf(-alpha));
    (a + r.f() * (b - a)).powf(-1.0 / alpha)
}

/// The library a piece of full length `len` comes from: boulders, cobbles, pebbles, gravel (fall6.py `piece_lib6`).
fn class_of(len: f32) -> usize {
    if len > 0.1 {
        0
    } else if len > 0.045 {
        1
    } else if len > 0.02 {
        2
    } else {
        3
    }
}

/// A coarse occupancy grid over the ruin's box (5 cm): what the big pieces and the face stones cover.
struct Occ {
    x0: f32,
    z0: f32,
    nx: usize,
    nz: usize,
    cells: Vec<bool>,
}

impl Occ {
    const RES: f32 = 0.05;
    fn new() -> Occ {
        let (x0, x1, z0, z1) = super::bedrock::RUIN;
        let pad = super::apron::PAD + 0.5;
        let nx = ((x1 - x0 + 2.0 * pad) / Self::RES) as usize + 1;
        let nz = ((z1 - z0 + 2.0 * pad) / Self::RES) as usize + 1;
        Occ { x0: x0 - pad, z0: z0 - pad, nx, nz, cells: vec![false; nx * nz] }
    }
    fn cell(&self, x: f32, z: f32) -> Option<(i32, i32)> {
        let (fj, fi) = ((x - self.x0) / Self::RES, (z - self.z0) / Self::RES);
        if fj < 0.0 || fi < 0.0 || fj as usize >= self.nx || fi as usize >= self.nz {
            None
        } else {
            Some((fi as i32, fj as i32))
        }
    }
    fn mark(&mut self, x: f32, z: f32, r: f32) {
        let k = (r / Self::RES).ceil() as i32;
        if let Some((i, j)) = self.cell(x, z) {
            for di in -k..=k {
                for dj in -k..=k {
                    let (ii, jj) = (i + di, j + dj);
                    let inside = ii >= 0 && jj >= 0 && (ii as usize) < self.nz && (jj as usize) < self.nx;
                    if inside && ((di * di + dj * dj) as f32) * Self::RES * Self::RES <= r * r {
                        self.cells[ii as usize * self.nx + jj as usize] = true;
                    }
                }
            }
        }
    }
    fn taken(&self, x: f32, z: f32) -> bool {
        self.cell(x, z).is_some_and(|(i, j)| self.cells[i as usize * self.nx + j as usize])
    }
}

#[allow(clippy::too_many_arguments)]
fn gravel_layer(field: &Field, ch: &Chapel, libs: &[Library], firsts: &[u32; 4], lift: Vec3f, seed: u32, out: &mut Vec<Instance>, occupied: &mut Vec<(f32, f32, f32)>) {
    const CLASSES: [(f32, f32, f32); 4] = [(0.1, 0.2, 8.0), (0.05, 0.1, 40.0), (0.02, 0.05, 320.0), (0.012, 0.02, 900.0)];
    let mut r = Rng::new(seed as u64 * 6151 + 41);
    let ground = |x: f32, z: f32| super::apron::top(field, x, z);
    let (x0, x1, z0, z1) = super::bedrock::RUIN;
    let pad = super::apron::PAD;
    let (ax0, ax1, az0, az1) = (x0 - pad, x1 + pad, z0 - pad, z1 + pad);
    let area = (ax1 - ax0) * (az1 - az0);
    let mut occ = Occ::new();
    // what already lies there: the face stones and the fallen blocks
    for &(x, z, s) in occupied.iter() {
        occ.mark(x, z, 0.7 * s);
    }
    let mut counts = [0usize; 4];
    for (ci, &(smin, smax, per_m2)) in CLASSES.iter().enumerate() {
        let big = smin >= 0.05;
        let k = (per_m2 * area) as usize;
        for _ in 0..k {
            let (x, z) = (r.range(ax0, ax1), r.range(az0, az1));
            if x * x + z * z < 0.5625 {
                continue;
            }
            let d = floor_density(field, x, z);
            if d <= 0.0 {
                continue;
            }
            let b = breach_k(ch, x, z);
            let keep = d * if smin >= 0.02 { 1.0 - 0.58 * b } else { 1.0 + 0.3 * b };
            if r.f() >= keep {
                continue;
            }
            // the scan's lengths are full lengths; a library stone's size is its longest half-axis
            let len = graded(&mut r, smin, smax, if big { 2.2 } else { 1.5 }) * (1.0 - 0.35 * b);
            let size = 0.5 * len;
            if ch.in_standing(x, z, 0.02 + 0.3 * len) || in_snow(x, z, size) || occ.taken(x, z) {
                continue;
            }
            if big {
                occ.mark(x, z, 0.6 * len);
                occupied.push((x, z, size));
            }
            let cls = class_of(len);
            let lib = &libs[cls];
            let kk = r.int(0, lib.stones.len() as i32) as usize;
            // a small piece rests on the exact top at its middle with the field's slope round it (the exact top at
            // every contact cost the scene 30 s)
            let (t0, g0) = if size < 0.03 { (super::apron::top(field, x, z), field.ground(x, z)) } else { (0.0, 0.0) };
            let near = |xx: f32, zz: f32| t0 + field.ground(xx, zz) - g0;
            let at: &dyn Fn(f32, f32) -> f32 = if size < 0.03 { &near } else { &ground };
            let (foot, m) = stones::place(lib, kk, size, x, z, r.range(0.0, 6.3), r.range(0.0, 0.1), r.range(0.35, 0.6), at, &mut r);
            out.push(stones::instance(firsts[cls] + kk as u32, foot + lift, &m, Vec3f::all(size), r.next_u32()));
            counts[ci] += 1;
        }
    }
    log!("hdri summit: the floor's gravel layer: {} of 10-20 cm, {} of 5-10, {} of 2-5, {} of 1.2-2 over {:.0} m2", counts[0], counts[1], counts[2], counts[3], area);
}

#[allow(clippy::too_many_arguments)]
fn heap_pebbles(field: &Field, libs: &[Library], firsts: &[u32; 4], lift: Vec3f, seed: u32, out: &mut Vec<Instance>, occupied: &[(f32, f32, f32)]) {
    const CLASSES: [(f32, f32, f32); 3] = [(0.012, 0.025, 260.0), (0.025, 0.05, 30.0), (0.05, 0.075, 2.5)];
    let mut r = Rng::new(seed as u64 * 7919 + 61);
    let ground = |x: f32, z: f32| super::apron::top(field, x, z);
    let (x0, x1, z0, z1) = super::bedrock::RUIN;
    let pad = super::apron::PAD;
    let (ax0, ax1, az0, az1) = (x0 - pad, x1 + pad, z0 - pad, z1 + pad);
    let area = (ax1 - ax0) * (az1 - az0);
    let mut occ = Occ::new();
    for &(x, z, s) in occupied.iter() {
        occ.mark(x, z, 0.7 * s);
    }
    let mut n = 0usize;
    for &(s0, s1, dens) in CLASSES.iter() {
        // drawn at twice the density and kept by drift x open (the drift reaches 2)
        let k = (dens * 2.0 * area) as usize;
        for _ in 0..k {
            let (x, z) = (r.range(ax0, ax1), r.range(az0, az1));
            let ah = field.apron(x, z);
            if ah < 0.004 || occ.taken(x, z) || in_snow(x, z, 0.05) {
                continue;
            }
            let drift = (0.9 + 0.9 * fbm(x, 0.0, z, 0.9, 3, 301) + 0.4 * fbm(x, 0.0, z, 3.5, 2, 302)).clamp(0.1, 2.0);
            let open = (1.0 - 0.9 * super::apron::turf(x, z, ah)).clamp(0.08, 1.0);
            if r.f() * 2.0 >= drift * open {
                continue;
            }
            let len = r.range(s0.ln(), s1.ln()).exp();
            let size = 0.5 * len;
            let cls = class_of(len);
            let lib = &libs[cls];
            let kk = r.int(0, lib.stones.len() as i32) as usize;
            // a small piece rests on the exact top at its middle with the field's slope round it (the exact top at
            // every contact cost the scene 30 s)
            let (t0, g0) = if size < 0.03 { (super::apron::top(field, x, z), field.ground(x, z)) } else { (0.0, 0.0) };
            let near = |xx: f32, zz: f32| t0 + field.ground(xx, zz) - g0;
            let at: &dyn Fn(f32, f32) -> f32 = if size < 0.03 { &near } else { &ground };
            let (foot, m) = stones::place(lib, kk, size, x, z, r.range(0.0, 6.3), r.range(0.0, 0.15), r.range(0.35, 0.65), at, &mut r);
            out.push(stones::instance(firsts[cls] + kk as u32, foot + lift, &m, Vec3f::all(size), r.next_u32()));
            n += 1;
        }
    }
    log!("hdri summit: the heap's pebbles: {}", n);
}
