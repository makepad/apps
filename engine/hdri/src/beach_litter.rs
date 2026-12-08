//! What lies on a tropical beach as things in the scene, made in code: what the sea brings back and leaves along its
//! wrack lines and what falls from the palms.
//!
//! - Driftwood (`driftwood`): a bleached branch or a short trunk with the stubs of its root plate: a centreline that
//!   bends once or twice, a lumpy flattened section whose grain runs as long grooves that twist slowly, a split crack or
//!   two, broken splintered ends, branch stubs; silver-grey, darker in its grain, sand-dusted where it meets the sand,
//!   lying with its weight down, a third to half sunk. A twig is a small branch.
//! - Coconut husks (`husk`): an obovoid with three blunt keels running stalk to tip, the stalk end a flat dark scar,
//!   fibre streaks, worn patches where the pale coir shows and a coat of short coir strands standing off them (a husk's
//!   outline is hairy, not a stone's), loose fibre on the sand round it, a third sunk; a green one only under palms.
//!   A split half (`half_husk`): boat-shaped, a thick fibrous wall with a ragged rim, orange-tan matted coir inside,
//!   tilted, its low side sunk, or lying face down.
//! - Fallen fronds (`fallen_frond`): flat and limp on the sand, the rachis bowed and resting on its edge, the leaflets
//!   spread on both sides, crumpled, some broken off, a few curling up, half buried in stretches; grey-brown. A frond
//!   piece is a short one.
//! - Pumice: rounded grey to cream lumps a third sunk.
//!
//! `strand` lays them along a line as the sea leaves them: in clumps along the fresh wrack line and the older one
//! behind it, never in rows; the near ground at the viewer's feet is left to the sand.
use makepad_draw::*;

use super::mesh_build::{Builder, Ribbon};
use super::mesh_scene::{Instance, Prototype, Surface, SurfacePoint};
use super::noise::{hash_u32, value3};
use super::palm::{frame, frame_turn, interp, smooth, unit, Rng, STATIONS, UP};

/// The materials the beach's things are marked with (`surface`); after the bush's (bush.rs).
pub const DRIFT: u8 = 32;
pub const HUSK: u8 = 33;
pub const COIR: u8 = 34;
pub const FROND: u8 = 35;
pub const PUMICE: u8 = 36;
pub const LAST: u8 = PUMICE;

/// A tube of wood along `path` (its points in order, on the sand at y = 0 under them), `r0` to `r1` thick: its grain's
/// grooves, split cracks, lumps and splintered ends in its radius, each vertex carrying [along, round, groove, crack].
fn log(r: &mut Rng, b: &mut Builder, path: &[Vec3f], r0: f32, r1: f32, sides: usize, grain: usize, splits: usize) {
    let n = path.len();
    let flat = r.range(0.75, 0.95);
    let rot = r.range(0.0, std::f32::consts::PI);
    let (l1, l2, l3, l4) = (r.range(4.0, 9.0), r.range(0.0, 6.0), r.range(6.0, 14.0), r.range(-1.2, 1.2));
    let grooves: Vec<(f32, f32)> = (0..grain).map(|_| (r.range(0.0, std::f32::consts::TAU), r.range(3.0, 8.0))).collect();
    let cracks: Vec<(f32, f32, f32)> = (0..splits)
        .map(|_| {
            let g = r.range(0.0, std::f32::consts::TAU);
            let (a, c) = (r.next(), r.next());
            let (a0, a1) = (a.min(c), a.max(c));
            (g, a0, a1.max(a0 + 0.25))
        })
        .collect();
    let jag_k = r.int(3, 6) as f32;
    let jag_ph = r.range(0.0, 6.0);
    let wrap = |x: f32| (x + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
    let first = b.positions.len() as u32;
    let from = b.indices.len();
    let mut tx = Builder::square_to(unit(path[1] - path[0]));
    for i in 0..n {
        let s = i as f32 / (n - 1) as f32;
        let t = unit(path[(i + 1).min(n - 1)] - path[i.saturating_sub(1)]);
        let t1 = tx - t * tx.dot(t);
        tx = if t1.length() > 1.0e-6 { t1.normalize() } else { Builder::square_to(t) };
        let ty = Vec3f::cross(t, tx);
        let rad = r0 + (r1 - r0) * s.powf(0.8);
        let twist = s * l4;
        // the broken ends taper and splinter
        let endk = 1.0 - 0.35 * (1.0 - smooth(0.0, 0.04, s)) - 0.5 * smooth(0.95, 1.0, s);
        for j in 0..=sides {
            let phi = std::f32::consts::TAU * j as f32 / sides as f32;
            let sec = ((phi - rot).cos().powi(2) + ((phi - rot).sin() * flat).powi(2)).sqrt();
            let lump = 1.0 + 0.06 * (2.0 * phi + s * l1 + l2).sin() + 0.04 * (3.0 * phi - s * l3).sin();
            let groove: f32 = grooves.iter().map(|&(g, k)| (-(wrap(phi + twist - g) / 0.09).powi(2)).exp() * (0.5 + 0.5 * (s * k + g).sin())).sum();
            let crack: f32 = cracks.iter().map(|&(g, a0, a1)| (-(wrap(phi + twist * 0.6 - g) / 0.05).powi(2)).exp() * smooth(a0, a0 + 0.08, s) * (1.0 - smooth(a1 - 0.08, a1, s))).sum();
            let jag = 1.0 + 0.25 * smooth(0.93, 1.0, s) * (phi * jag_k + jag_ph).sin().signum();
            let rr = rad * sec * lump * (1.0 - 0.05 * groove - 0.25 * crack) * endk * jag;
            let radial = tx * phi.cos() + ty * phi.sin();
            b.vertex(path[i] + radial * rr, radial, DRIFT, [s, j as f32 / sides as f32, groove.min(1.0), crack.min(1.0)], false);
        }
    }
    let row = sides as u32 + 1;
    for i in 0..n as u32 - 1 {
        for j in 0..sides as u32 {
            let (a, c) = (first + i * row + j, first + (i + 1) * row + j);
            b.triangle(a, c, c + 1);
            b.triangle(a, c + 1, a + 1);
        }
    }
    // its ends closed by fans to their middles
    for (i, flip) in [(0u32, true), (n as u32 - 1, false)] {
        let ring: Vec<Vec3f> = (0..sides).map(|j| b.positions[(first + i * row + j as u32) as usize]).collect();
        let mid = ring.iter().fold(Vec3f::default(), |m, p| m + *p) * (1.0 / sides as f32);
        let c = b.vertex(mid, Vec3f::default(), DRIFT, [i as f32 / (n - 1) as f32, 0.0, 0.3, 0.0], false);
        for j in 0..sides as u32 {
            let (a, e) = (first + i * row + j, first + i * row + j + 1);
            if flip {
                b.triangle(c, e, a);
            } else {
                b.triangle(c, a, e);
            }
        }
    }
    b.smooth_normals(first, from);
}

/// A centreline `len` long heading along +x from the origin, bending once or twice, lying on the sand: its point at
/// each of `n` stations (y set by the caller).
fn bent_line(r: &mut Rng, n: usize, len: f32) -> Vec<Vec3f> {
    let (b1, b2) = (r.range(-0.6, 0.6), r.range(-0.3, 0.3));
    let mut wander = 0.0;
    let mut p = Vec3f::default();
    let mut out = vec![p];
    let heading = |s: f32, w: f32| b1 * smooth(0.3, 0.7, s) + b2 * smooth(0.6, 1.0, s) + w;
    let mut prev = heading(0.0, 0.0);
    for i in 1..n {
        let s = i as f32 / (n - 1) as f32;
        wander += 0.04 * r.normal(0.0, 1.0) / (n as f32).sqrt();
        let h = heading(s, wander);
        let d = vec3f(0.5 * (prev.cos() + h.cos()), 0.0, -0.5 * (prev.sin() + h.sin()));
        p += d * (len / (n - 1) as f32);
        out.push(p);
        prev = h;
    }
    out
}

/// A piece of driftwood `len` long on its own origin along +x: a branch (a long thin limb with a fork stub) or, with
/// `root`, a short trunk with its root plate's stubs at its foot.
fn driftwood(r: &mut Rng, b: &mut Builder, len: f32, root: bool) {
    let n = 34;
    let mut line = bent_line(r, n, len);
    let (mut r0, mut r1) = if root { (r.range(0.12, 0.2), r.range(0.07, 0.11)) } else { (r.range(0.03, 0.065), r.range(0.012, 0.025)) };
    if len < 1.0 {
        r0 = r0 * len * 0.3 + 0.006;
        r1 = r1 * len * 0.3 + 0.003;
    }
    // its weight down: a third to half sunk, a gentle arch where it spans a hollow
    let sink = r.range(0.3, 0.55);
    let arch = r.next();
    for (i, p) in line.iter_mut().enumerate() {
        let s = i as f32 / (n - 1) as f32;
        let rad = r0 + (r1 - r0) * s.powf(0.8);
        p.y = rad * (1.0 - 2.0 * sink) + 0.03 * (std::f32::consts::PI * s).sin() * arch;
    }
    let (grain, splits) = (r.int(5, 9) as usize, r.int(0, 3) as usize);
    log(r, b, &line, r0, r1, 14, grain, splits);
    let stub = |r: &mut Rng, b: &mut Builder, from: Vec3f, dir: Vec3f, l: f32, ra: f32, rb: f32, cap: f32| {
        let pts: Vec<Vec3f> = (0..6)
            .map(|k| {
                let mut q = from + dir * (l * k as f32 / 5.0);
                q.y = q.y.clamp(-0.04, cap);
                q
            })
            .collect();
        log(r, b, &pts, ra, rb, 7, 3, 0);
    };
    if root {
        let axis = unit(line[0] - line[3]);
        for _ in 0..r.int(4, 8) {
            let mut d = unit(axis * r.range(0.2, 0.8) + unit(Vec3f::cross(axis, r.normal3(1.0))));
            d.y = d.y.clamp(-0.4, 0.25);
            let (l, ra) = (r.range(0.15, 0.55), r0 * r.range(0.3, 0.5));
            stub(r, b, line[0], unit(d), l, ra, 0.012, r0 * 1.1);
        }
    }
    for _ in 0..r.int(0, 3) + if root { 0 } else { 1 } {
        let k = r.int(6, n as i32 - 6) as usize;
        let h = unit(line[k + 1] - line[k]);
        let side = if r.next() < 0.5 { 1.0 } else { -1.0 };
        let d = unit(Vec3f::cross(h, UP) * side + h * 0.6 + UP * r.range(-0.1, 0.12));
        let rad = r0 + (r1 - r0) * (k as f32 / (n - 1) as f32).powf(0.8);
        let l = r.range(0.08, 0.4) * (len / 2.0);
        stub(r, b, line[k], d, l, rad * 0.55, rad * 0.25, rad * 1.2);
    }
}

/// The husk's profile (radius, height) along its long axis: the blunt stalk end below, the pointed tip above.
const HUSK_PROFILE: [(f32, f32); 10] = [(0.0, -0.135), (0.05, -0.13), (0.095, -0.10), (0.118, -0.05), (0.122, 0.0), (0.112, 0.05), (0.088, 0.095), (0.055, 0.13), (0.022, 0.152), (0.0, 0.16)];

/// Coir strands standing off the triangles of `b` from `first_index` on (where they lie over the sand): `n` short wiry
/// strands, clustered in worn patches.
fn shag(r: &mut Rng, b: &mut Builder, first_index: usize, n: usize, kind: f32) {
    let tris: Vec<[Vec3f; 3]> = b.indices[first_index..].chunks(3).map(|t| [b.positions[t[0] as usize], b.positions[t[1] as usize], b.positions[t[2] as usize]]).collect();
    let (k1, k2) = (unit(r.normal3(1.0)) * r.range(30.0, 60.0), unit(r.normal3(1.0)) * r.range(30.0, 60.0));
    let ph = r.range(0.0, 6.0);
    let weights: Vec<f32> = tris
        .iter()
        .map(|t| {
            let c = (t[0] + t[1] + t[2]) * (1.0 / 3.0);
            let area = 0.5 * Vec3f::cross(t[1] - t[0], t[2] - t[0]).length();
            let patch = (c.dot(k1) + ph).cos() + c.dot(k2).cos();
            if c.y > 0.01 { area * (0.2 + if patch > 0.3 { 1.0 } else { 0.0 }) } else { 0.0 }
        })
        .collect();
    let total: f32 = weights.iter().sum();
    if !(total > 0.0) {
        return;
    }
    for _ in 0..n {
        let mut pick = r.next() * total;
        let mut k = 0;
        while k + 1 < tris.len() && pick > weights[k] {
            pick -= weights[k];
            k += 1;
        }
        let t = tris[k];
        let (mut u, mut v) = (r.next(), r.next());
        if u + v > 1.0 {
            u = 1.0 - u;
            v = 1.0 - v;
        }
        let nn = unit(Vec3f::cross(t[1] - t[0], t[2] - t[0]));
        let base = t[0] + (t[1] - t[0]) * u + (t[2] - t[0]) * v - nn * 0.002;
        let dir = unit(nn * r.range(0.2, 0.9) + unit(r.normal3(1.0)) * 0.8);
        let ribbon = Ribbon { base, dir, width_axis: unit(Vec3f::cross(dir, nn + Vec3f::all(1.0e-3))), len: r.range(0.02, 0.075), half_wide: r.range(0.002, 0.004), droop: r.range(0.5, 2.5), twist: r.normal(0.0, 1.5), fold: 0.0, wind: UP, wind_turn: 0.0 };
        b.ribbon(&ribbon, STATIONS[1], COIR, false, [r.range(1.0, 1.6), kind]);
    }
}

/// Loose coir fibre on the sand round a husk at `centre`: thin wiry tan strands, curled, lying on the sand.
fn fibres(r: &mut Rng, b: &mut Builder, centre: Vec3f, n: usize, spread: f32) {
    for _ in 0..n {
        let a = r.range(0.0, std::f32::consts::TAU);
        let rr = spread * r.next().sqrt() + 0.06;
        let base = vec3f(centre.x + a.cos() * rr * 0.7, r.range(0.002, 0.03), centre.z + a.sin() * rr * 0.7);
        let dir = unit(vec3f((a + r.normal(0.0, 0.8)).cos(), r.range(-0.2, 0.25), (a + r.normal(0.0, 0.8)).sin()));
        let ribbon = Ribbon { base, dir, width_axis: unit(Vec3f::cross(dir, UP + r.normal3(0.3))), len: r.range(0.04, 0.16), half_wide: 0.0012, droop: r.range(1.0, 3.0), twist: r.normal(0.0, 2.5), fold: 0.0, wind: UP, wind_turn: 0.0 };
        b.ribbon(&ribbon, STATIONS[1], COIR, false, [r.range(0.6, 1.2), 2.0]);
    }
}

/// A fallen husk lying on its side a third sunk, its coat of coir and its loose fibre round it; `green` for a fresh
/// one (no worn patches).
fn husk(r: &mut Rng, b: &mut Builder, green: bool) {
    let sc = r.range(0.9, 1.2);
    let a = r.range(0.0, std::f32::consts::TAU);
    let ax = unit(vec3f(a.cos(), r.range(-0.12, 0.08), a.sin()));
    let roll = unit(Vec3f::cross(ax, r.normal3(1.0)));
    let c = vec3f(0.0, 0.115 * sc * 0.85 - r.range(0.03, 0.06), 0.0);
    let s = Vec3f::all(sc);
    let (first, from) = (b.positions.len(), b.indices.len());
    let kind = if green { 1.0 } else { 0.0 };
    let base = b.lathe(&HUSK_PROFILE, 18, HUSK, [0.0, 0.0, 0.0, kind], &frame(c, roll, ax, s), &frame_turn(roll, ax, s)) as usize;
    // three blunt keels, lumps, a side flattened as it dried: bent in the husk's own frame
    let tw = r.range(0.0, std::f32::consts::TAU);
    let (p1, p2) = (r.range(0.0, 6.0), r.range(0.0, 6.0));
    let to_local = |p: Vec3f| {
        let q = p - c;
        let y = unit(ax);
        let x0 = roll - y * roll.dot(y);
        let x = unit(x0);
        let z = Vec3f::cross(x, y);
        vec3f(q.dot(x), q.dot(y), q.dot(z)) * (1.0 / sc)
    };
    let place = frame(c, roll, ax, s);
    for v in base..b.positions.len() {
        let l = to_local(b.positions[v]);
        let ang = (-l.z).atan2(l.x);
        let keel = 1.0 + 0.17 * (3.0 * ang + tw + 0.8 * l.y).cos().powi(3) * (1.0 - l.y.abs() / 0.17).clamp(0.0, 1.0);
        let lump = 1.0 + 0.035 * (5.0 * ang + p1).sin() * (18.0 * l.y + p2).sin() + 0.02 * r.normal(0.0, 1.0);
        let k = keel * lump;
        let z = if l.z < 0.0 { l.z * k * 0.88 } else { l.z * k };
        let nl = vec3f(l.x * k, l.y * 1.12, z);
        b.positions[v] = place(nl);
        b.params_of(v, [ang / std::f32::consts::TAU, nl.y, keel - 1.0, kind]);
    }
    b.smooth_normals(first as u32, from);
    let strands = r.int(220, 380) as usize;
    shag(r, b, from, strands, kind);
    let loose = r.int(8, 30) as usize;
    fibres(r, b, Vec3f::default(), loose, 0.16);
}

/// A split husk half: a boat-shaped shell with a thick fibrous wall and a ragged rim, lying tilted open side up (its
/// low side sunk) or face down.
fn half_husk(r: &mut Rng, b: &mut Builder) {
    // outer side, then the rim's top and the inner side
    let prof = [(0.0, -0.125), (0.06, -0.118), (0.10, -0.085), (0.122, -0.035), (0.125, 0.0), (0.09, 0.004), (0.083, -0.03), (0.068, -0.065), (0.035, -0.083), (0.0, -0.088)];
    let sides = 48;
    let sc = r.range(0.95, 1.2);
    let up = r.next() < 0.65;
    let tilt = if up { r.range(5.0, 28.0) } else { r.range(165.0, 178.0) }.to_radians();
    let az = r.range(0.0, std::f32::consts::TAU);
    let ax = unit(vec3f(tilt.sin() * az.cos(), tilt.cos(), tilt.sin() * az.sin()));
    let xr = r.normal3(1.0);
    let s = Vec3f::all(sc);
    let (first, from) = (b.positions.len(), b.indices.len());
    b.lathe(&prof, sides, HUSK, [0.0; 4], &|p| p, &|n| n);
    let (k3, rimk, rimp) = (r.range(0.0, 6.0), r.range(5.0, 9.0), r.range(0.0, 6.0));
    let place = frame(Vec3f::default(), xr, ax, s);
    let row = sides + 1;
    for v in first..b.positions.len() {
        let ring = (v - first) / row;
        let mut p = b.positions[v];
        let ang = (-p.z).atan2(p.x);
        p.x *= 1.35;
        if ring <= 4 {
            let keel = 1.0 + 0.06 * (3.0 * ang + k3).cos().powi(3);
            p.x *= keel;
            p.z *= keel;
        }
        if ring == 4 || ring == 5 {
            p.y += 0.012 * (ang * rimk + rimp).sin() + 0.008 * r.normal(0.0, 1.0);
        }
        p += r.normal3(0.003);
        b.positions[v] = place(p);
        b.params_of(v, [ang / std::f32::consts::TAU, p.y, if ring >= 4 { 1.0 } else { 0.0 }, 3.0]);
    }
    // the low side sunk a little into the sand
    let lowest = b.positions[first..].iter().fold(f32::INFINITY, |m, p| m.min(p.y));
    let sink = lowest + r.range(0.01, 0.035);
    for p in &mut b.positions[first..] {
        p.y -= sink;
    }
    b.smooth_normals(first as u32, from);
    let loose = r.int(20, 60) as usize;
    fibres(r, b, Vec3f::default(), loose, 0.16);
}

/// A frond that fell and lies flat and limp along +x from its origin, `len` long: the rachis bowed on the sand resting
/// on its edge, its leaflets spread on the sand both sides, crumpled, some broken, a few curling up, the whole half
/// buried in stretches now and then; `fresh` an orange-browner one.
fn fallen_frond(r: &mut Rng, b: &mut Builder, len: f32, fresh: bool) {
    let n = 24;
    let bow = r.range(-0.6, 0.6);
    let mut wander = 0.0;
    let mut heads = Vec::with_capacity(n);
    for i in 0..n {
        wander += r.normal(0.0, 0.03) * 0.3;
        heads.push(bow * i as f32 / (n - 1) as f32 + wander);
    }
    let dir = |h: f32| vec3f(h.cos(), 0.0, -h.sin());
    let mut pts = vec![Vec3f::default()];
    for i in 1..n {
        let last = pts[i - 1];
        pts.push(last + (dir(heads[i - 1]) + dir(heads[i])) * (0.5 * len / (n - 1) as f32));
    }
    let (b0, b1) = {
        let b0 = r.range(0.0, 0.7);
        (b0, b0 + r.range(0.15, 0.45))
    };
    let buried = r.next() < 0.65;
    let bury = |s: f32| if buried { 0.03 * smooth(b0, b0 + 0.06, s) * (1.0 - smooth(b1 - 0.06, b1, s)) } else { 0.0 };
    let rad: Vec<f32> = (0..n).map(|i| 0.045 * (1.0 - 0.85 * (i as f32 / (n - 1) as f32).powf(0.7)) + 0.005).collect();
    for (i, p) in pts.iter_mut().enumerate() {
        p.y = rad[i] * 0.8 - bury(i as f32 / (n - 1) as f32);
    }
    let tone = if fresh { 1.0 } else { r.range(0.85, 1.15) };
    let code = if fresh { 1.0 } else { 0.0 };
    b.tube(&pts, &rad, [1.3, 0.7], 5, FROND, &|_| [0.0, 2.0, tone, code], false);
    let pf = 0.22;
    for side in [-1.0f32, 1.0] {
        let nl = r.int(110, 145);
        let mut us: Vec<f32> = (0..nl).map(|_| r.next()).collect();
        us.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        for u in us {
            if r.next() < if fresh { 0.15 } else { 0.32 } {
                continue;
            }
            let s = pf + (1.0 - pf) * u;
            let f = s * (n - 1) as f32;
            let i = (f as usize).min(n - 2);
            let base = pts[i] + (pts[i + 1] - pts[i]) * (f - i as f32);
            let h = heads[i];
            let a = (20.0 + 14.0 * (1.0 - u) + r.normal(0.0, 13.0) - 8.0 * u).to_radians();
            let mut l = 0.95 * interp(u, &[0.0, 0.4, 1.0], &[0.6, 1.0, 0.3]) * r.range(0.6, 1.1);
            if !fresh && r.next() < 0.3 {
                l *= r.range(0.2, 0.6);
            }
            // a crumpled line lying on the sand, the odd one curling up off it
            let k = 5;
            let curl = if r.next() < 0.25 { r.range(0.01, 0.06) } else { 0.0 };
            let roll = if r.next() < 0.3 { 0.7 } else { 0.0 };
            let hw = 0.026 * r.range(0.7, 1.2);
            let own = r.range(0.82, 1.12);
            let mut hd = a;
            let mut c = base;
            let first = b.positions.len() as u32;
            for j in 0..k {
                let t = j as f32 / (k - 1) as f32;
                if j > 0 {
                    hd += r.normal(0.0, 0.28);
                    let d = vec3f((h + side * hd).cos(), 0.0, -(h + side * hd).sin());
                    c += d * (l / (k - 1) as f32);
                }
                let y = 0.006 + curl * smooth(0.5, 1.0, t) + 0.004 * r.next() - bury(s);
                let p = vec3f(c.x, y.max(-0.02), c.z);
                let d = vec3f((h + side * hd).cos(), 0.0, -(h + side * hd).sin());
                let w = unit(Vec3f::cross(d, UP) + UP * roll);
                let wf = [0.4, 1.0, 0.9, 0.5, 0.0][j];
                let nrm = unit(Vec3f::cross(w, d));
                let nrm = if nrm.y < 0.0 { -nrm } else { nrm };
                b.vertex(p - w * (hw * wf), nrm, FROND, [t, -1.0, tone * own, code], false);
                b.vertex(p + w * (hw * wf), nrm, FROND, [t, 1.0, tone * own, code], false);
            }
            for q in 0..k as u32 - 1 {
                let (a0, c0) = (first + 2 * q, first + 2 * q + 2);
                b.triangle(a0, c0, c0 + 1);
                b.triangle(a0, c0 + 1, a0 + 1);
            }
        }
    }
}

/// A rounded lump of pumice 3 to 9 cm, grey to cream, a third sunk.
fn pumice(r: &mut Rng, b: &mut Builder) {
    let prof = [(0.0, -1.0), (0.6, -0.8), (0.95, -0.25), (1.0, 0.15), (0.75, 0.7), (0.0, 1.0)];
    let s = r.range(0.015, 0.045);
    let size = vec3f(s * r.range(1.0, 1.5), s * 0.7, s);
    let (first, from) = (b.positions.len(), b.indices.len());
    let tone = r.range(0.75, 1.15);
    b.lathe(&prof, 9, PUMICE, [tone, 0.0, 0.0, 0.0], &frame(vec3f(0.0, s * 0.25, 0.0), vec3f(1.0, 0.0, 0.0), UP, size), &frame_turn(vec3f(1.0, 0.0, 0.0), UP, size));
    let c = vec3f(0.0, s * 0.25, 0.0);
    for v in first..b.positions.len() {
        let k = 1.0 + 0.12 * r.normal(0.0, 1.0);
        b.positions[v] = c + (b.positions[v] - c) * k;
    }
    b.smooth_normals(first as u32, from);
}

/// The kinds of thing a strand holds.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Branch,
    Root,
    Twig,
    Husk,
    Green,
    Half,
    Frond,
    Piece,
    Pumice,
}

/// How many seeds each kind is drawn from, and how near the viewer's feet each may lie (metres): a frond, a piece of
/// driftwood or a frond piece within a few metres reads as a model (its rachis a pale pipe, a fish-bone comb), so the
/// near ground is left to the sand and the small things.
const SEEDS: u32 = 4;

fn nearest(kind: Kind) -> f32 {
    match kind {
        Kind::Branch | Kind::Root | Kind::Frond | Kind::Piece => 5.5,
        Kind::Husk | Kind::Green | Kind::Half => 3.5,
        Kind::Twig | Kind::Pumice => 2.2,
    }
}

/// A thing of `kind` from `seed`, on its own origin (the sand at y = 0).
fn thing(kind: Kind, seed: u32) -> Builder {
    let mut r = Rng::new(seed.wrapping_mul(0x27d4_eb2d).wrapping_add(13));
    let mut b = Builder::default();
    match kind {
        Kind::Branch => {
            let len = r.range(1.0, 3.2);
            driftwood(&mut r, &mut b, len, false)
        }
        Kind::Root => {
            let len = r.range(1.0, 2.4);
            driftwood(&mut r, &mut b, len, true)
        }
        Kind::Twig => {
            let len = r.range(0.15, 0.7);
            driftwood(&mut r, &mut b, len, false)
        }
        Kind::Husk => husk(&mut r, &mut b, false),
        Kind::Green => husk(&mut r, &mut b, true),
        Kind::Half => half_husk(&mut r, &mut b),
        Kind::Frond => {
            let len = r.range(3.5, 5.5);
            let fresh = r.next() < 0.25;
            fallen_frond(&mut r, &mut b, len, fresh)
        }
        Kind::Piece => {
            let len = r.range(0.5, 1.6);
            fallen_frond(&mut r, &mut b, len, false)
        }
        Kind::Pumice => pumice(&mut r, &mut b),
    }
    b
}

/// The prototypes of `wanted` (a kind and its seed each), a worker each; None once `cancelled`.
fn made(seed: u32, wanted: &[(Kind, u32)], run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &dyn Fn() -> bool) -> Option<Vec<Prototype>> {
    let of = |i: usize| {
        let (kind, s) = wanted[i];
        thing(kind, hash_u32(seed ^ (s + 1).wrapping_mul(0x9e37_79b9) ^ kind as u32)).into_prototype()
    };
    let slots: Vec<std::sync::Mutex<Option<Prototype>>> = wanted.iter().map(|_| std::sync::Mutex::new(None)).collect();
    let make = |i: usize| {
        let p = of(i);
        if let Ok(mut slot) = slots[i].lock() {
            *slot = Some(p);
        }
    };
    run(wanted.len(), &make);
    // (one a worker skipped is made here, unless the build was called off)
    slots
        .iter()
        .enumerate()
        .map(|(i, slot)| match slot.lock().ok().and_then(|mut s| s.take()) {
            Some(p) => Some(p),
            None if cancelled() => None,
            None => Some(of(i)),
        })
        .collect()
}

/// The slope of `ground` at `at`: how far it leans (radians) and toward which level direction (radians round from +x,
/// as `Instance::standing` takes it).
fn slope_at(ground: &dyn Fn(f32, f32) -> f32, at: Vec3f) -> (f32, f32) {
    let gx = (ground(at.x + 0.25, at.z) - ground(at.x - 0.25, at.z)) / 0.5;
    let gz = (ground(at.x, at.z + 0.25) - ground(at.x, at.z - 0.25)) / 0.5;
    ((gx * gx + gz * gz).sqrt().atan(), gz.atan2(-gx))
}

/// The place of `kind` with seed `s` among `wanted`, added when it is not there yet.
fn want(wanted: &mut Vec<(Kind, u32)>, kind: Kind, s: u32) -> usize {
    let key = (kind, s);
    wanted.iter().position(|w| *w == key).unwrap_or_else(|| {
        wanted.push(key);
        wanted.len() - 1
    })
}

/// What falls from palms whose crowns stand over `tops` (the map's frame; their feet `feet`): one to five husks round
/// under each crown (a green one now and then: only under a palm), now and then a fallen frond between its foot and its
/// crown, none nearer the viewer than they may lie; the prototypes made over `run`'s workers (None once `cancelled`).
#[allow(clippy::too_many_arguments)]
pub fn under_palms(seed: u32, feet: &[Vec3f], tops: &[Vec3f], ground: &dyn Fn(f32, f32) -> f32, first_prototype: u32, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &dyn Fn() -> bool) -> Option<Strand> {
    let mut r = Rng::new(seed.wrapping_mul(0x7feb_352d).wrapping_add(5));
    let mut wanted: Vec<(Kind, u32)> = Vec::new();
    let mut instances = Vec::new();
    let mut put = |r: &mut Rng, wanted: &mut Vec<(Kind, u32)>, kind: Kind, x: f32, z: f32| {
        if vec3f(x, 0.0, z).length() < nearest(kind) {
            return;
        }
        let s = r.int(0, SEEDS as i32) as u32;
        let k = want(wanted, kind, s);
        let foot = vec3f(x, ground(x, z), z);
        let (lean, toward) = slope_at(ground, foot);
        let turn = r.range(0.0, std::f32::consts::TAU);
        let own = hash_u32(seed ^ 0x51 ^ instances.len() as u32);
        instances.push(Instance::standing(first_prototype + k as u32, foot, turn, lean, toward, 1.0, own));
    };
    for (foot, top) in feet.iter().zip(tops) {
        if vec3f(top.x, 0.0, top.z).length() > 60.0 {
            continue;
        }
        for _ in 0..r.int(1, 6) {
            let u = r.next();
            let kind = if u < 0.45 { Kind::Husk } else if u < 0.7 { Kind::Half } else { Kind::Green };
            let (x, z) = (top.x + r.normal(0.0, 1.6), top.z + r.normal(0.0, 1.6));
            put(&mut r, &mut wanted, kind, x, z);
        }
        for _ in 0..r.int(0, 3) {
            let (x, z) = ((foot.x + top.x) * 0.5 + r.normal(0.0, 2.0), (foot.z + top.z) * 0.5 + r.normal(0.0, 2.0));
            put(&mut r, &mut wanted, Kind::Frond, x, z);
        }
    }
    Some(Strand { prototypes: made(seed ^ 0x3c, &wanted, run, cancelled)?, instances })
}

/// A strand's litter: the prototypes it needs (numbered from the first it was given) and its instances.
pub struct Strand {
    pub prototypes: Vec<Prototype>,
    pub instances: Vec<Instance>,
}

/// About `count` things along a line `length` metres long through `centre` (the map's frame) at the heading `yaw`
/// (radians, as `Instance::standing` turns: 0 runs along z): the fresh wrack line on it and the older one 3 to 4 m
/// behind it (away from its front, the side the heading turns right to), driftwood, fronds, husks and their halves,
/// twigs, frond pieces and pumice in clumps along both; each lying on `ground(x, z)` tilted to its slope; the
/// prototypes made over `run`'s workers (None once `cancelled`).
#[allow(clippy::too_many_arguments)]
pub fn strand(seed: u32, count: usize, length: f32, centre: Vec3f, yaw: f32, ground: &dyn Fn(f32, f32) -> f32, first_prototype: u32, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &dyn Fn() -> bool) -> Option<Strand> {
    let mut r = Rng::new(seed.wrapping_mul(0x165_667b1).wrapping_add(91));
    let along = vec3f(yaw.sin(), 0.0, yaw.cos());
    let front = vec3f(yaw.cos(), 0.0, -yaw.sin());
    let length = length.max(2.0);
    let count = count.max(1);
    let mut wanted: Vec<(Kind, u32)> = Vec::new();
    let mut placed: Vec<(usize, Vec3f, f32, f32, f32, u32)> = Vec::new();
    let mut tries = 0;
    while placed.len() < count && tries < count * 20 {
        tries += 1;
        // a clump's middle on one of the two lines, then a few things round it
        let a = r.range(-0.5, 0.5) * length;
        let old = r.next() < 0.5;
        let back = if old { r.range(3.0, 4.2) + r.normal(0.0, 0.6) } else { r.normal(0.0, 0.3) };
        for _ in 0..r.int(1, 6) {
            let u = r.next();
            let kind = if u < 0.12 {
                if r.next() < 0.25 { Kind::Root } else { Kind::Branch }
            } else if u < 0.25 {
                Kind::Frond
            } else if u < 0.45 {
                Kind::Twig
            } else if u < 0.57 {
                Kind::Piece
            } else if u < 0.72 {
                Kind::Pumice
            } else if u < 0.9 {
                Kind::Husk
            } else {
                Kind::Half
            };
            let at = centre + along * (a + r.normal(0.0, 0.8)) - front * (back + r.normal(0.0, 0.25));
            if vec3f(at.x, 0.0, at.z).length() < nearest(kind) {
                continue;
            }
            let s = r.int(0, SEEDS as i32) as u32;
            let k = want(&mut wanted, kind, s);
            // lying on the sand's slope there
            let foot = vec3f(at.x, ground(at.x, at.z), at.z);
            let (lean, toward) = slope_at(ground, foot);
            placed.push((k, foot, r.range(0.0, std::f32::consts::TAU), lean, toward, hash_u32(seed ^ placed.len() as u32)));
            if placed.len() >= count {
                break;
            }
        }
    }
    let prototypes = made(seed, &wanted, run, cancelled)?;
    let instances = placed.into_iter().map(|(k, foot, turn, lean, toward, own)| Instance::standing(first_prototype + k as u32, foot, turn, lean, toward, 1.0, own)).collect();
    Some(Strand { prototypes, instances })
}

/// The beach's things' surfaces at a hit, from their material and what their vertices carry; `local.y` is the height
/// over the sand they lie on (dusted near it).
pub fn surface(at: &SurfacePoint) -> Surface {
    let fade = |scale: f32| 1.0 - ((at.footprint / scale) - 0.5).clamp(0.0, 1.0);
    let q = at.params;
    let p = at.local;
    let h = |k: u32| (hash_u32(at.seed.wrapping_mul(0x9e37_79b9) ^ k) >> 8) as f32 / 16_777_216.0;
    let dust = |c: Vec3f, reach: f32, most: f32, sand: Vec3f| {
        let d = (1.0 - p.y / reach).clamp(0.0, 1.0) * most;
        c * (1.0 - d) + sand * d
    };
    match at.material {
        DRIFT => {
            // weathered grey-tan, a piece more silver or more tan, never whiter than the dry sand it lies on: the
            // grain darker, the cracks dark, the fibres in bundles a few centimetres wide that still show where the
            // fine grain is under a texel, and patches greyed or browned by the weather; [along, round, groove,
            // crack]
            let (s, round, groove, crack) = (q[0], q[1], q[2], q[3]);
            let base = vec3f(0.34, 0.30, 0.24) * (1.0 - h(1)) + vec3f(0.42, 0.40, 0.35) * h(1);
            let ang = round * std::f32::consts::TAU;
            let streak = 0.85 + 0.15 * (ang * (9.0 + 6.0 * h(2)).floor() + 2.0 * (s * 30.0).sin()).sin() * fade(0.01);
            let bundles = 1.0 + 0.16 * (ang * (4.0 + 3.0 * h(5)).floor() + 1.5 * (s * 7.0 + 6.0 * h(6)).sin()).sin() * fade(0.04);
            let warm = 0.5 + 0.5 * (s * (2.0 + 3.0 * h(3)) + ang + 6.0 * h(4)).sin();
            let mut c = base * (streak * bundles * (1.0 - 0.35 * groove) * (1.0 - 0.7 * crack.clamp(0.0, 1.0)));
            c = c * (1.0 - 0.2 * warm) + vec3f(0.33, 0.26, 0.18) * (0.2 * warm);
            c = c * (1.0 + 0.1 * (value3(p.x * 40.0, p.y * 40.0, p.z * 40.0, at.seed) - 0.5) * fade(0.02));
            c = c * (0.8 + 0.3 * value3(p.x * 6.0, p.y * 6.0, p.z * 6.0, at.seed + 1));
            Surface { albedo: dust(c, 0.04, 0.7, vec3f(0.62, 0.55, 0.43)), normal: at.n, rough: 0.85, specular: 0.02, translucent: Vec3f::default() }
        }
        HUSK => {
            // [round, height along, keel, kind]: 0 weathered, 1 green, 3 a half (height < 0 the inside when 2: rim)
            let (round, y, keel, kind) = (q[0], q[1], q[2], q[3]);
            let ang = round * std::f32::consts::TAU;
            let streak = 0.5 + 0.8 * (ang * (9.0 + 5.0 * h(5)) + 3.0 * (ang * 3.0 + y * 20.0).sin()).sin().abs().powf(0.7);
            let streak = streak * (0.8 + 0.4 * (ang * (23.0 + 8.0 * h(6)) + y * (5.0 + 7.0 * h(7))).sin().abs());
            let streak = 1.0 + (streak - 1.0) * fade(0.01);
            let c = if kind > 2.5 {
                // a half: dark grey-brown streaked outside, matted orange-tan coir inside
                let w = h(8);
                if keel > 0.5 {
                    vec3f(0.30, 0.19, 0.10) * (0.8 + 0.3 * h(9)) * (0.6 + 0.8 * value3(p.x * 300.0, p.y * 300.0, p.z * 300.0, at.seed).powf(1.5) * fade(0.004) + 0.4 * (1.0 - fade(0.004)))
                } else {
                    (vec3f(0.24, 0.15, 0.08) * (1.0 - w) + vec3f(0.34, 0.22, 0.11) * w) * (0.75 + 0.35 * ((ang * (10.0 + 6.0 * h(10)) + 4.0 * (y * 30.0).sin()).sin().abs().powf(0.6)))
                }
            } else {
                let base = if kind > 0.5 {
                    if h(11) < 0.5 { vec3f(0.16, 0.15, 0.06) } else { vec3f(0.24, 0.16, 0.07) }
                } else {
                    let w = h(12);
                    vec3f(0.31, 0.21, 0.12) * (1.0 - w) + vec3f(0.36, 0.31, 0.25) * w
                };
                let mut c = base * (streak * (0.9 + 2.0 * keel));
                // worn patches where the skin is gone and the pale coir shows, the dark scar at the stalk end
                if kind < 0.5 && (ang * 2.0 + 6.0 * h(13)).sin() * (y * 17.0 + 6.0 * h(14)).sin() > 0.35 {
                    c = vec3f(0.42, 0.29, 0.15) * streak;
                }
                c * (1.0 - 0.55 * ((-0.11 - y) / 0.03).clamp(0.0, 1.0))
            };
            Surface { albedo: dust(Vec3f::min_componentwise(c, Vec3f::all(1.0)), 0.06, 0.6, vec3f(0.55, 0.48, 0.37)), normal: at.n, rough: 0.85, specular: 0.02, translucent: Vec3f::default() }
        }
        COIR => {
            // [along, side, tone, kind]: the coat takes its husk's colour lighter, the loose fibre tan
            let c = match q[3] as i32 {
                1 => vec3f(0.19, 0.15, 0.07),
                2 => vec3f(0.42, 0.31, 0.18),
                _ => vec3f(0.36, 0.25, 0.14),
            };
            Surface { albedo: Vec3f::min_componentwise(c * q[2], Vec3f::all(1.0)), normal: at.n, rough: 0.8, specular: 0.02, translucent: Vec3f::default() }
        }
        FROND => {
            // [along, side (2: the rachis), tone, fresh]: bleached grey-brown, a fresher one orange-brown; the rachis
            // a darker grey-brown
            let fresh = q[3] > 0.5;
            let c = if q[1] > 1.5 {
                if fresh { vec3f(0.24, 0.17, 0.09) } else { vec3f(0.25, 0.22, 0.17) }
            } else {
                let base = if fresh { vec3f(0.36, 0.25, 0.13) } else { vec3f(0.34, 0.29, 0.21) };
                let j = h(15 + (q[2] * 1000.0) as u32);
                base * q[2] * vec3f(1.0 + 0.1 * (j - 0.5), 1.0 + 0.06 * (j - 0.5), 1.0 + 0.03 * (j - 0.5))
            };
            Surface { albedo: dust(c, 0.02, 0.5, vec3f(0.6, 0.53, 0.41)), normal: at.n, rough: 0.8, specular: 0.02, translucent: Vec3f::default() }
        }
        _ => {
            let c = vec3f(0.55, 0.53, 0.48) * q[0] * (1.0 + 0.2 * (value3(p.x * 200.0, p.y * 200.0, p.z * 200.0, at.seed) - 0.5) * fade(0.005));
            Surface { albedo: c, normal: at.n, rough: 0.9, specular: 0.02, translucent: Vec3f::default() }
        }
    }
}
