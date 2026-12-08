//! A coastal bush as things standing in the scene, made in code: plants grow as a shrub does, LUMPS (its mounds or
//! the parts of its crown) carrying SPRAYS (the shoot ends: a rosette of leaves or a twiggy ball 10 to 60 cm across,
//! each with its own facing and tone) carrying LEAVES. Sprays sit on a lump's outer surface with gaps where a 3D noise
//! says so, some deeper in, some jutting out past it (a ragged outline, not a ball's), a bare twig from each back into
//! the dark core every lump has, so the gaps show a dark inside and the mass reads as lumps of fine texture, its tone
//! varying spray to spray more than leaf to leaf.
//!
//! The forms of a tropical strand (`Form`): scaevola mounds (rosettes of spoon leaves), sea grape (big round flat
//! leaves, a few red), octopus bush small trees (grey-green rosettes), fine-leaved Suriana balls, low succulent mats,
//! spear-leaved strap clumps from the sand, broadleaf trees behind (a short trunk forking into limbs under a broad dome
//! of lumps), and beach morning glory runners creeping over the sand with their leaves held a few centimetres over it.
//!
//! `wall` lays them along a line as a strand's bush stands: runs of one form (clonal thickets) in a front rank, taller
//! mounds and small trees behind it, broadleaf trees behind those, and before the front low mats, strap clumps,
//! runners spilling onto the sand and dry leaves fallen from it (the bush never meets the sand along a clean line).
//! Each plant is one of a few seeds of its form, turned and sized its own way; plants far off have fewer, larger leaves
//! (the scene draws their crowns by their leaf grids past that).
use makepad_draw::*;

use super::mesh_build::{Builder, Ribbon};
use super::mesh_scene::{Instance, Prototype, Surface, SurfacePoint};
use super::noise::hash_u32;
use super::palm::{frame, frame_turn, hdir, unit, Rng, STATIONS, UP};

/// The materials a bush is marked with (`surface`); after the palm's (palm.rs).
pub const SHRUB: u8 = 24;
pub const VINE: u8 = 25;
pub const WOOD: u8 = 26;
pub const CORE: u8 = 27;
/// A dry leaf fallen on the sand.
pub const LITTER: u8 = 28;
pub const LAST: u8 = LITTER;

/// How the leaves of a spray are set: radiating from the shoot's tip, held flat round it, or all over a twiggy ball.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Rosette,
    Flat,
    Ball,
}

/// A plant form: its leaves' palette (linear albedo), how big its sprays are, how many leaves each and how long (and
/// wide as a share of that), how they droop and open, how many are red, the gaps between sprays (their threshold and
/// size), how its shoots rise, how deep its sprays sit, how many have twigs and theirs, how far sprays jut out, the
/// leaves' level of detail and fold, and the dark of its core.
struct Form {
    pal: &'static [[f32; 3]],
    spray: f32,
    leaves: f32,
    leaf: f32,
    width: f32,
    droop: f32,
    open: f32,
    mode: Mode,
    red: f32,
    gap: f32,
    gap_scale: f32,
    shoot_up: f32,
    inside: f32,
    twigs: f32,
    twig_col: [f32; 3],
    twig_r: f32,
    jut: f32,
    lod: usize,
    fold: f32,
}

const SCAEVOLA: Form = Form {
    pal: &[[0.162, 0.230, 0.074], [0.135, 0.203, 0.068], [0.189, 0.243, 0.081], [0.121, 0.162, 0.061]],
    spray: 0.26,
    leaves: 13.0,
    leaf: 0.105,
    width: 0.36,
    droop: 0.15,
    open: 48.0,
    mode: Mode::Rosette,
    red: 0.0,
    gap: -0.45,
    gap_scale: 0.8,
    shoot_up: 0.7,
    inside: 0.4,
    twigs: 0.6,
    twig_col: [0.17, 0.14, 0.11],
    twig_r: 0.006,
    jut: 0.12,
    lod: 2,
    fold: 0.35,
};
const GRAPE: Form = Form {
    pal: &[[0.112, 0.135, 0.060], [0.135, 0.150, 0.068], [0.098, 0.120, 0.053], [0.165, 0.165, 0.075]],
    spray: 0.42,
    leaves: 5.0,
    leaf: 0.19,
    width: 0.48,
    droop: 0.08,
    open: 50.0,
    mode: Mode::Flat,
    red: 0.05,
    gap: -0.3,
    gap_scale: 1.2,
    shoot_up: 0.3,
    inside: 0.35,
    twigs: 0.6,
    twig_col: [0.22, 0.16, 0.12],
    twig_r: 0.01,
    jut: 0.12,
    lod: 0,
    fold: 0.15,
};
const SILVER: Form = Form {
    pal: &[[0.213, 0.237, 0.163], [0.188, 0.213, 0.144], [0.237, 0.250, 0.188]],
    spray: 0.3,
    leaves: 15.0,
    leaf: 0.13,
    width: 0.28,
    droop: 0.3,
    open: 55.0,
    mode: Mode::Rosette,
    red: 0.0,
    gap: -0.2,
    gap_scale: 0.9,
    shoot_up: 0.5,
    inside: 0.35,
    twigs: 0.6,
    twig_col: [0.30, 0.27, 0.23],
    twig_r: 0.006,
    jut: 0.12,
    lod: 2,
    fold: 0.35,
};
const FINE: Form = Form {
    pal: &[[0.135, 0.149, 0.088], [0.162, 0.169, 0.101], [0.115, 0.128, 0.074], [0.189, 0.176, 0.108]],
    spray: 0.2,
    leaves: 26.0,
    leaf: 0.034,
    width: 0.3,
    droop: 0.1,
    open: 50.0,
    mode: Mode::Ball,
    red: 0.0,
    gap: -0.25,
    gap_scale: 0.6,
    shoot_up: 0.5,
    inside: 0.5,
    twigs: 0.8,
    twig_col: [0.24, 0.21, 0.18],
    twig_r: 0.004,
    jut: 0.12,
    lod: 2,
    fold: 0.35,
};
const SUCCULENT: Form = Form {
    pal: &[[0.200, 0.237, 0.075], [0.237, 0.250, 0.088], [0.175, 0.213, 0.062], [0.300, 0.213, 0.100]],
    spray: 0.1,
    leaves: 9.0,
    leaf: 0.045,
    width: 0.42,
    droop: 0.05,
    open: 60.0,
    mode: Mode::Rosette,
    red: 0.0,
    gap: -0.6,
    gap_scale: 0.5,
    shoot_up: 1.2,
    inside: 0.15,
    twigs: 0.0,
    twig_col: [0.17, 0.14, 0.11],
    twig_r: 0.006,
    jut: 0.12,
    lod: 2,
    fold: 0.35,
};
const TREE: Form = Form {
    pal: &[[0.096, 0.136, 0.048], [0.120, 0.152, 0.056], [0.088, 0.112, 0.048], [0.144, 0.160, 0.064]],
    spray: 0.45,
    leaves: 14.0,
    leaf: 0.16,
    width: 0.42,
    droop: 0.25,
    open: 58.0,
    mode: Mode::Rosette,
    red: 0.0,
    gap: -0.3,
    gap_scale: 1.6,
    shoot_up: 0.6,
    inside: 0.45,
    twigs: 0.6,
    twig_col: [0.2, 0.17, 0.14],
    twig_r: 0.012,
    jut: 0.22,
    lod: 2,
    fold: 0.35,
};

/// A London plane as a street tree: big palmate leaves (15 to 20 cm) held flat in loose sprays, an open crown with
/// sky through it, its bark a mottled grey-olive.
const PLANE: Form = Form {
    pal: &[[0.110, 0.158, 0.052], [0.128, 0.170, 0.060], [0.094, 0.140, 0.048], [0.150, 0.178, 0.068]],
    spray: 0.5,
    leaves: 7.0,
    leaf: 0.17,
    width: 0.5,
    droop: 0.2,
    open: 55.0,
    mode: Mode::Flat,
    red: 0.0,
    gap: -0.35,
    gap_scale: 1.8,
    shoot_up: 0.4,
    inside: 0.4,
    twigs: 0.5,
    twig_col: [0.30, 0.29, 0.24],
    twig_r: 0.012,
    jut: 0.2,
    lod: 1,
    fold: 0.25,
};
/// A lime (linden) as a street tree: small heart-shaped leaves (7 to 10 cm) in dense rosettes, a fuller, darker crown,
/// its bark a dark grey-brown.
const LIME: Form = Form {
    pal: &[[0.082, 0.136, 0.046], [0.098, 0.150, 0.052], [0.072, 0.118, 0.042], [0.116, 0.156, 0.058]],
    spray: 0.38,
    leaves: 11.0,
    leaf: 0.09,
    width: 0.45,
    droop: 0.3,
    open: 60.0,
    mode: Mode::Rosette,
    red: 0.0,
    gap: -0.5,
    gap_scale: 1.4,
    shoot_up: 0.5,
    inside: 0.45,
    twigs: 0.5,
    twig_col: [0.17, 0.155, 0.14],
    twig_r: 0.01,
    jut: 0.18,
    lod: 1,
    fold: 0.3,
};

/// The forms in the order their leaves' parameters name them (`surface`).
const FORMS: [&Form; 6] = [&SCAEVOLA, &GRAPE, &SILVER, &FINE, &SUCCULENT, &TREE];
/// A strap clump's leaves and the runners' leaves take these palette slots after the forms'.
const STRAP: usize = 6;
const RUNNER: usize = 7;
/// The street trees' forms take the codes after them.
const PLANE_FI: usize = 8;
const LIME_FI: usize = 9;
/// The summit's (summit/growth.rs, the stones proof's grass7, shrub7, growth6): an alpine grass tuft's blades (green,
/// straw, grey-dead, brown), a dwarf heath cushion's sprays and a herb's rosettes.
const GRASS_FI: usize = 10;
const HEATH_FI: usize = 11;
const FORB_FI: usize = 12;

/// The form a code names: the strand's (`FORMS`) or a street tree's.
fn form(fi: usize) -> &'static Form {
    match fi {
        PLANE_FI => &PLANE,
        LIME_FI => &LIME,
        HEATH_FI => &HEATH,
        FORB_FI => &FORB,
        _ => FORMS[fi.min(5)],
    }
}

/// A smooth noise about [-1, 1] in space: seven plane waves in directions of its own.
struct Waves([(Vec3f, f32); 7]);

impl Waves {
    fn new(scale: f32, seed: u32) -> Waves {
        let mut r = Rng::new(seed);
        Waves(std::array::from_fn(|_| (unit(r.normal3(1.0)) * (std::f32::consts::TAU / scale * r.range(0.7, 1.4)), r.range(0.0, std::f32::consts::TAU))))
    }

    fn at(&self, p: Vec3f) -> f32 {
        self.0.iter().map(|(k, ph)| (p.dot(*k) + ph).cos()).sum::<f32>() / 3.5f32.sqrt()
    }
}

/// A lump: its middle and its three radii.
type Lump = (Vec3f, Vec3f);

/// Thin twigs from `a` to `b` (a three-sided prism each).
fn stick(b: &mut Builder, a: Vec3f, e: Vec3f, ra: f32, re: f32, col: [f32; 3], tone: f32) {
    let shade = (col[0] + col[1] + col[2]) / 3.0;
    let warm = if shade > 0.0 { col[0] / shade } else { 1.0 };
    b.tube(&[a, e], &[ra, re], [1.0, 1.0], 3, WOOD, &|_| [shade * tone, warm, 0.0, 0.0], false);
}

/// The sprays and leaves of one plant of `form` (form index `fi`) over its `lumps`: `density` sprays a square metre of
/// lump surface before the gaps; `near` for full leaves (far: fewer and larger); `core` the share of each lump its dark
/// core fills.
#[allow(clippy::too_many_arguments)]
fn spray_cloud(r: &mut Rng, b: &mut Builder, lumps: &[Lump], fi: usize, density: f32, near: bool, core: f32, seed: u32) {
    let form = form(fi);
    let area: f32 = lumps.iter().map(|(_, rad)| 4.0 * std::f32::consts::PI * (rad.x * rad.y * rad.z).powf(2.0 / 3.0)).sum();
    let ns = ((area * density) as usize).max(4);
    let weights: Vec<f32> = lumps.iter().map(|(_, rad)| (rad.x * rad.y * rad.z).powf(2.0 / 3.0)).collect();
    let total: f32 = weights.iter().sum();
    let gap = Waves::new(form.gap_scale, seed.wrapping_add(11));
    let gap2 = Waves::new(form.gap_scale * 0.4, seed.wrapping_add(12));
    let mut made = 0;
    let mut tries = 0;
    while made < ns && tries < ns * 3 + 8 {
        tries += 1;
        // a point on the outer surface of the union of the lumps (not inside another), few on a lump's underside
        let mut pick = r.next() * total;
        let mut li = 0;
        while li + 1 < lumps.len() && pick > weights[li] {
            pick -= weights[li];
            li += 1;
        }
        let (c, rad) = lumps[li];
        let dn = unit(r.normal3(1.0) + UP * 0.4);
        let p = c + dn * rad;
        if lumps.iter().any(|(c2, r2)| {
            let q = (p - *c2) / *r2;
            q.dot(q) < 0.96
        }) {
            continue;
        }
        if dn.y < -0.35 && r.next() < 0.7 {
            continue;
        }
        made += 1;
        // gaps: sprays thin out where the noise is low (holes of 0.3 to 1 m, the dark inside showing)
        if gap.at(p) + 0.6 * gap2.at(p) <= form.gap + r.normal(0.0, 0.25) {
            continue;
        }
        let lr = (rad.x + rad.y + rad.z) / 3.0;
        let sp = form.spray * r.range(0.7, 1.35);
        // some sprays sit deeper (a second layer), a share jut out past the lump (young shoots)
        let depth = r.next().powf(2.2) * form.inside * lr;
        let jut = if r.next() < 0.5 { r.normal(0.0, form.jut).max(0.0) } else { 0.0 };
        let a = p - dn * depth + dn * (jut * lr);
        let ax = unit(dn + UP * form.shoot_up + r.normal3(0.45));
        // the spray's light: deeper, lower and facing down is darker (the grid adds the true occlusion)
        let occl = (1.0 - 1.3 * depth / (lr * form.inside).max(1.0e-6) * 0.5).clamp(0.35, 1.0) * (0.75 + 0.25 * (dn.y * 0.5 + 0.5).clamp(0.0, 1.0));
        let slot = r.int(0, form.pal.len() as i32) as usize;
        let red = form.red > 0.0 && r.next() < form.red;
        let tone = r.range(0.72, 1.3) * occl;
        let palette = (fi * 8 + if red { 7 } else { slot }) as f32;
        let nl = ((form.leaves * r.range(0.6, 1.4) * if near { 1.0 } else { 0.6 }) as usize).max(1);
        let spray_len = r.range(0.75, 1.25);
        for _ in 0..nl {
            let t1 = unit(Vec3f::cross(ax, r.normal3(1.0)));
            let t2 = Vec3f::cross(ax, t1);
            let phi = r.range(0.0, std::f32::consts::TAU);
            let radial = t1 * phi.cos() + t2 * phi.sin();
            let (base, dir, up) = match form.mode {
                Mode::Rosette => {
                    // from the shoot's last few centimetres, radiating 25 to 75 degrees off its axis
                    let u = r.next();
                    let base = a - ax * (u * sp * 0.35) + radial * ((0.01 + 0.04 * u) * sp);
                    let open = (form.open + 25.0 * (u - 0.5) * 2.0 + r.normal(0.0, 10.0)).to_radians();
                    let d = unit(ax * open.cos() + radial * open.sin());
                    (base, d, unit(ax - d * ax.dot(d) + UP * 0.3))
                }
                Mode::Flat => {
                    // big leaves held flat on short stalks round the shoot, facing up and out
                    let u = r.next();
                    let base = a + radial * (sp * (0.15 + 0.45 * u)) - ax * (sp * 0.25 * u);
                    (base, unit(radial + ax * 0.35 + r.normal3(0.25)), unit(ax * 0.6 + UP * 0.6 + r.normal3(0.35)))
                }
                Mode::Ball => {
                    let v = unit(r.normal3(1.0) + ax * 0.6);
                    let base = a + v * (sp * 0.5 * r.next().sqrt());
                    (base, unit(v + r.normal3(0.6)), unit(v + UP * 0.4))
                }
            };
            let w = unit(Vec3f::cross(dir, up));
            let len = form.leaf * r.range(0.65, 1.3) * spray_len * if near { 1.0 } else { 1.3 };
            let leaf_tone = tone * r.range(0.85, 1.15);
            let ribbon = Ribbon { base, dir, width_axis: w, len, half_wide: len * form.width, droop: form.droop * r.range(0.5, 1.5), twist: r.normal(0.0, 0.35), fold: form.fold, wind: UP, wind_turn: 0.0 };
            b.ribbon(&ribbon, STATIONS[form.lod], SHRUB, true, [palette, leaf_tone]);
        }
        // a bare twig from the spray back into the dark core (seen in the gaps)
        if r.next() < form.twigs {
            let back = a - ax * (sp * r.range(1.0, 2.2)) - dn * (0.15 * lr);
            stick(b, back, a, form.twig_r * 1.6, form.twig_r * 0.7, form.twig_col, r.range(0.7, 1.2));
        }
    }
    // the dark core of each lump, well inside the sprays, so the gaps show a dark inside, not the sky
    if core > 0.0 {
        let prof = [(0.0, -1.0), (0.55, -0.85), (0.9, -0.4), (1.0, 0.05), (0.85, 0.5), (0.5, 0.85), (0.0, 1.0)];
        for &(c, rad) in lumps {
            let s = rad * core;
            let (first, from) = (b.positions.len(), b.indices.len());
            let tone = r.range(0.8, 1.2);
            b.lathe(&prof, 8, CORE, [fi as f32, tone, 0.0, 0.0], &frame(c, vec3f(1.0, 0.0, 0.0), UP, s), &frame_turn(vec3f(1.0, 0.0, 0.0), UP, s));
            // lumpy, its normals spread every way (a mass of leaves and stems in the dark, not a smooth egg)
            for v in first..b.positions.len() {
                let k = 1.0 + 0.2 * r.normal(0.0, 1.0);
                b.positions[v] = c + (b.positions[v] - c) * k;
            }
            b.smooth_normals(first as u32, from);
            for v in first..b.normals.len() {
                b.normals[v] = unit(b.normals[v] + r.normal3(0.9));
            }
        }
    }
}

/// The lumps of a mound shrub `w` wide and `h` tall on its own origin: overlapping rounded lumps, the middle taller,
/// the top line bumpy.
fn mound(r: &mut Rng, w: f32, h: f32) -> Vec<Lump> {
    let nl = r.int(4, 9);
    (0..nl)
        .map(|_| {
            let (cx, cz) = (r.range(-0.5, 0.5) * w, r.range(-0.5, 0.5) * w);
            let s = r.range(0.55, 1.15);
            let rad = vec3f((r.range(0.22, 0.42) * w * s).max(0.12), (r.range(0.35, 0.55) * h * s).max(0.12), (r.range(0.22, 0.42) * w * s).max(0.12));
            let mid = 1.0 - ((cx * cx + cz * cz).sqrt() / (0.6 * w)).clamp(0.0, 1.0);
            let cy = rad.y * r.range(0.25, 0.75) + mid * h * r.range(0.1, 0.4);
            (vec3f(cx, cy, cz), rad)
        })
        .collect()
}

/// A tree of `form` (index `fi`) `height` tall with a crown `crown` wide on its own origin: a short leaning trunk
/// forking into 2 to 5 limbs, a broad dome of overlapping lumps of sprays, wider than tall, its rim hanging down into
/// the shrubs round it.
fn tree(r: &mut Rng, b: &mut Builder, fi: usize, height: f32, crown: f32, density: f32, near: bool, seed: u32) {
    let form = FORMS[fi];
    let lean = hdir(r.range(0.0, 360.0)) * r.range(0.05, 0.25);
    let fork = (UP + lean) * (height * r.range(0.25, 0.4));
    let rad0 = 0.025 * height;
    stick(b, vec3f(0.0, -0.2, 0.0), fork, rad0, rad0 * 0.75, form.twig_col, 0.9);
    let hc = height * r.range(0.62, 0.72);
    let c = lean * hc + UP * hc;
    let (rh, rv) = (crown * 0.5, height * r.range(0.24, 0.34));
    for _ in 0..r.int(2, 6) {
        let az = r.range(0.0, 360.0);
        let e = c + hdir(az) * (rh * r.range(0.2, 0.55)) + UP * (rv * r.range(-0.3, 0.2));
        let mid = (fork + e) * 0.5 + hdir(az) * (0.1 * rh);
        stick(b, fork, mid, rad0 * 0.6, rad0 * 0.45, form.twig_col, 1.0);
        stick(b, mid, e, rad0 * 0.45, rad0 * 0.25, form.twig_col, 1.0);
    }
    let mut lumps: Vec<Lump> = (0..r.int(14, 24))
        .map(|_| {
            let az = r.range(0.0, std::f32::consts::TAU);
            let rr = r.next().sqrt();
            let u = r.range(-0.35, 0.75);
            let p = c + vec3f(az.cos(), 0.0, az.sin()) * (rh * rr * 0.72) + UP * (rv * u * (1.0 - 0.5 * rr * rr));
            let s = r.range(0.55, 1.0);
            (p, vec3f(rh * 0.36 * s, rv * 0.5 * s, rh * 0.36 * s))
        })
        .collect();
    // a strand tree's crown comes down into the bush round it (salt wind keeps it low and the shrubs under it grow up
    // into it): lumps round its rim hang down to a quarter of its height, so the thicket's canopy is one mass and no
    // bare trunk shows under a crown
    for _ in 0..r.int(6, 10) {
        let az = r.range(0.0, std::f32::consts::TAU);
        let y = height * r.range(0.22, 0.42);
        let s = r.range(0.7, 1.0);
        let p = lean * y + UP * y + vec3f(az.cos(), 0.0, az.sin()) * (rh * r.range(0.5, 0.85));
        lumps.push((p, vec3f(rh * 0.3 * s, height * 0.14 * s, rh * 0.3 * s)));
    }
    spray_cloud(r, b, &lumps, fi, density, near, 0.6, seed);
}

/// A spear-leaved clump from the sand: 18 to 40 long keeled straps arching out from one base, the outer ones bending
/// down to the sand, a few dead and straw.
fn strap_clump(r: &mut Rng, b: &mut Builder, size: f32) {
    for _ in 0..r.int(18, 40) {
        let az = r.range(0.0, 360.0);
        let el = r.range(35.0, 85.0).to_radians();
        let dir = hdir(az) * el.cos() + UP * el.sin();
        let w = unit(Vec3f::cross(dir, UP + Vec3f::all(1.0e-3)));
        let dead = r.next() < 0.12;
        let tone = r.range(0.8, 1.2);
        let ribbon = Ribbon { base: vec3f(0.0, -0.02, 0.0) + dir * 0.03, dir, width_axis: w, len: r.range(0.5, 1.3) * size, half_wide: 0.022 * size, droop: r.range(0.8, 2.5) * (1.0 - el.sin() * 0.5), twist: r.normal(0.0, 0.4), fold: 0.6, wind: UP, wind_turn: 0.0 };
        b.ribbon(&ribbon, STATIONS[1], SHRUB, true, [(STRAP * 8 + if dead { 1 } else { 0 }) as f32, tone]);
    }
}

/// A mat of beach morning glory: runners wandering out over the sand toward `toward` (degrees) as far as `reach`,
/// rooting at their nodes, at each node a round leaf on a short stalk held a few centimetres over the sand, tilted to
/// the light. On its own origin (the sand at y = 0).
fn runners(r: &mut Rng, b: &mut Builder, toward: f32, reach: f32) {
    for _ in 0..r.int(10, 22) {
        let az = toward + r.normal(0.0, 70.0);
        let len = reach * r.range(0.4, 1.0);
        let nodes = ((len / 0.14) as usize).max(2);
        let mut hd = az.to_radians();
        let mut pts = vec![vec3f(0.0, 0.008, 0.0)];
        for _ in 1..nodes {
            hd += r.normal(0.0, 0.12);
            let step = r.range(0.11, 0.17);
            let last = pts[pts.len() - 1];
            pts.push(last + vec3f(hd.sin() * step, 0.0, -hd.cos() * step));
        }
        let rad = vec![0.0028; pts.len()];
        b.tube(&pts, &rad, [1.0, 1.0], 3, WOOD, &|_| [0.113, 1.4, 0.0, 0.0], false);
        for (j, p) in pts.iter().enumerate().skip(1) {
            if r.next() < 0.15 {
                continue;
            }
            for _ in 0..r.int(1, 4) {
                let side = if r.next() < 0.5 { -1.0 } else { 1.0 };
                let a = hd + side * r.range(0.6, 1.8);
                let d = unit(vec3f(a.sin(), 0.0, -a.cos()));
                let size = r.range(0.07, 0.12) * (0.6 + 0.4 * (1.0 - j as f32 / nodes as f32));
                let dead = r.next() < 0.06;
                let ribbon = Ribbon { base: *p + UP * r.range(0.02, 0.09) + d * 0.03, dir: unit(d + UP * r.range(0.3, 1.2)), width_axis: Vec3f::cross(UP, d), len: size, half_wide: size * 0.48, droop: 0.3, twist: r.normal(0.0, 0.3), fold: 0.4, wind: UP, wind_turn: 0.0 };
                b.ribbon(&ribbon, STATIONS[0], VINE, true, [(RUNNER * 8 + if dead { 1 } else { 0 }) as f32, r.range(0.85, 1.15)]);
            }
        }
    }
}

/// Dry leaves fallen from the bush onto the sand, lying flat: `n` of them over a patch `w` along by `d` deep before
/// the plants (toward +x), fewer toward its front.
fn leaf_litter(r: &mut Rng, b: &mut Builder, n: usize, w: f32, d: f32) {
    for _ in 0..n {
        let x = -d * r.next().powf(1.6);
        let z = r.range(-0.5, 0.5) * w;
        let az = r.range(0.0, std::f32::consts::TAU);
        let dir = unit(vec3f(az.sin(), r.range(-0.05, 0.12), -az.cos()));
        let len = r.range(0.06, 0.22);
        let ribbon = Ribbon { base: vec3f(-x, 0.004, z), dir, width_axis: unit(Vec3f::cross(dir, UP)), len, half_wide: len * 0.3, droop: 0.0, twist: r.normal(0.0, 0.2), fold: 0.3, wind: UP, wind_turn: 0.0 };
        b.ribbon(&ribbon, STATIONS[2], LITTER, false, [r.int(0, 5) as f32, r.range(0.8, 1.15)]);
    }
}

/// The kinds of plant a wall is made of, each built at a size of its own (its instances stretched to theirs).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    /// A mound of a form (scaevola, grape, fine, succulent) `NOMINAL` wide and tall as its own.
    Mound(usize),
    /// A small tree of the octopus-bush form, a small broadleaf tree of the second rank, or a broadleaf tree.
    SmallTree,
    MidTree,
    BigTree,
    Strap,
    Runners,
    Litter,
}

/// A plant of `kind` from `seed`, near (full leaves) or far: its builder and its own width and height (metres).
fn plant(kind: Kind, seed: u32, near: bool) -> Builder {
    let mut r = Rng::new(seed.wrapping_mul(0x632b_e5ab).wrapping_add(31));
    let mut b = Builder::default();
    let dens = if near { 1.0 } else { 0.45 };
    match kind {
        Kind::Mound(fi) => {
            // (scaevola 14 sprays a square metre, sea grape 6, fine 16, succulent 40)
            let (w, h, sp) = match fi {
                0 => (3.5, 2.2, 14.0),
                1 => (3.5, 2.6, 6.0),
                3 => (3.0, 1.8, 16.0),
                _ => (1.2, 0.32, 40.0),
            };
            let lumps = mound(&mut r, w, h);
            spray_cloud(&mut r, &mut b, &lumps, fi, sp * dens, near, if fi == 4 { 0.0 } else { 0.62 }, seed);
        }
        Kind::SmallTree => tree(&mut r, &mut b, 2, 3.7, 3.5, 10.0 * dens, near, seed),
        Kind::MidTree => tree(&mut r, &mut b, 5, 5.0, 4.75, 5.0 * dens, near, seed),
        Kind::BigTree => tree(&mut r, &mut b, 5, 9.5, 8.0, 3.0 * dens, near, seed),
        Kind::Strap => strap_clump(&mut r, &mut b, 1.0),
        Kind::Runners => runners(&mut r, &mut b, 90.0, 4.0),
        Kind::Litter => leaf_litter(&mut r, &mut b, 260, 8.0, 3.0),
    }
    b
}

/// How many seeds each kind of plant is drawn from.
const SEEDS: u32 = 3;
/// Plants nearer than this (metres) have their full leaves.
const NEAR_M: f32 = 50.0;

/// A bush wall: the prototypes it needs (numbered from the first it was given) and its instances.
pub struct Wall {
    pub prototypes: Vec<Prototype>,
    pub instances: Vec<Instance>,
}

/// A coastal bush along a line `length` metres long through `centre` (the map's frame) at the heading `yaw` (radians,
/// as `Instance::standing` turns: 0 runs along z), its front facing the side the heading turns right to (+x for a line
/// along z), each plant standing on `ground(x, z)`; the prototypes made over `run`'s workers (None once `cancelled`).
#[allow(clippy::too_many_arguments)]
pub fn wall(seed: u32, length: f32, centre: Vec3f, yaw: f32, ground: &dyn Fn(f32, f32) -> f32, first_prototype: u32, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync)), cancelled: &dyn Fn() -> bool) -> Option<Wall> {
    let mut r = Rng::new(seed.wrapping_mul(0x9e37_79b9).wrapping_add(71));
    let along = vec3f(yaw.sin(), 0.0, yaw.cos());
    let front = vec3f(yaw.cos(), 0.0, -yaw.sin());
    let length = length.max(2.0);
    let mut wanted: Vec<(Kind, u32, bool)> = Vec::new();
    // (kind, where along, how far back of the line, its width and height, its turn)
    let mut placed: Vec<(usize, Vec3f, Vec3f, f32)> = Vec::new();
    let mut put = |r: &mut Rng, kind: Kind, a: f32, back: f32, size: Vec3f, turn: Option<f32>| {
        let at = centre + along * a - front * back;
        let near = vec3f(at.x, 0.0, at.z).length() < NEAR_M;
        let s = r.int(0, SEEDS as i32) as u32;
        let key = (kind, s, near);
        let k = wanted.iter().position(|w| *w == key).unwrap_or_else(|| {
            wanted.push(key);
            wanted.len() - 1
        });
        let turn = turn.unwrap_or_else(|| r.range(0.0, std::f32::consts::TAU));
        placed.push((k, vec3f(at.x, ground(at.x, at.z), at.z), size, turn));
    };
    // the front rank and the one behind it: runs of one form, the plants overlapping
    let names = [Kind::Mound(0), Kind::Mound(1), Kind::Mound(3), Kind::SmallTree];
    let probs = [0.42, 0.22, 0.24, 0.12];
    let (mut run_kind, mut run_left) = (Kind::Mound(0), 0);
    let mut a = -0.5 * length - 2.0;
    while a < 0.5 * length + 2.0 {
        if run_left <= 0 {
            let mut u = r.next();
            run_kind = names[3];
            for (k, p) in probs.iter().enumerate() {
                if u < *p {
                    run_kind = names[k];
                    break;
                }
                u -= p;
            }
            run_left = r.int(1, 4);
        }
        run_left -= 1;
        let w = r.range(2.0, 5.5);
        let back = r.range(-0.3, 2.0);
        match run_kind {
            Kind::SmallTree => {
                let s = r.range(2.6, 4.8) / 3.7;
                put(&mut r, Kind::SmallTree, a, back, vec3f(s, s, s), None);
            }
            Kind::Mound(fi) => {
                let h = match fi {
                    0 => r.range(1.4, 3.0) / 2.2,
                    1 => r.range(1.8, 3.4) / 2.6,
                    _ => r.range(1.2, 2.4) / 1.8,
                };
                let wn = w / if fi == 3 { 3.0 } else { 3.5 };
                put(&mut r, run_kind, a, back, vec3f(wn, h, wn), None);
            }
            _ => {}
        }
        // the second rank: taller mounds and small trees 3 to 6 m in
        let a2 = a + r.range(-2.0, 2.0);
        let back2 = back + r.range(3.0, 6.0);
        let u = r.next();
        if u < 0.35 {
            // (a tree of its own size and leafiness, not a broadleaf tree shrunk: that kept a tall tree's sparser
            // crown and squat build)
            let (h, c) = (r.range(3.5, 6.5) / 5.0, r.range(3.5, 6.0) / 4.75);
            put(&mut r, Kind::MidTree, a2, back2, vec3f(c, h, c), None);
        } else {
            let fi = if u < 0.65 { 0 } else if u < 0.85 { 1 } else { 3 };
            let hn = r.range(3.2, 5.5) / [2.2, 2.6, 0.0, 1.8][fi];
            let wn = w * 1.4 / if fi == 3 { 3.0 } else { 3.5 };
            put(&mut r, Kind::Mound(fi), a2, back2, vec3f(wn, hn, wn), None);
        }
        a += w * r.range(0.38, 0.6);
    }
    // before the front: low succulent mats and strap clumps in patches, runners spilling onto the sand in a few places,
    // dry leaves fallen along it
    let patches = Waves::new(9.0, seed.wrapping_add(41));
    for _ in 0..(length * 1.1) as usize {
        let a = r.range(-0.5, 0.5) * length;
        if patches.at(along * a) < -0.2 {
            continue;
        }
        let back = -r.range(0.3, 1.8);
        if r.next() < 0.55 {
            let wn = r.range(0.6, 1.8) / 1.2;
            let hn = r.range(0.2, 0.45) / 0.32;
            put(&mut r, Kind::Mound(4), a, back, vec3f(wn, hn, wn), None);
        } else {
            let s = r.range(0.7, 1.2);
            put(&mut r, Kind::Strap, a, back, vec3f(s, s, s), None);
        }
    }
    let toward = (-front.z).atan2(front.x);
    for _ in 0..((length / 12.0) as usize).max(1) {
        let a = r.range(-0.5, 0.5) * length;
        let s = r.range(0.6, 1.25);
        let turn = toward + r.normal(0.0, 0.35);
        put(&mut r, Kind::Runners, a, -0.5, vec3f(s, 1.0, s), Some(turn));
    }
    let mut a = -0.5 * length + 4.0;
    while a < 0.5 * length {
        put(&mut r, Kind::Litter, a, -0.2, vec3f(1.0, 1.0, 1.0), Some(toward));
        a += r.range(5.0, 8.0);
    }
    // broadleaf trees behind
    let mut a = -0.5 * length + r.range(0.0, 7.0);
    while a < 0.5 * length {
        let s = r.range(7.0, 12.0) / 9.5;
        let back = r.range(6.0, 16.0);
        put(&mut r, Kind::BigTree, a, back, vec3f(s, s, s), None);
        a += r.range(5.0, 10.0);
    }
    // the prototypes, a worker each
    let slots: Vec<std::sync::Mutex<Option<Prototype>>> = wanted.iter().map(|_| std::sync::Mutex::new(None)).collect();
    let make = |i: usize| {
        let (kind, s, near) = wanted[i];
        let made = plant(kind, hash_u32(seed ^ (s + 1).wrapping_mul(0x85eb_ca6b)), near).into_prototype();
        if let Ok(mut slot) = slots[i].lock() {
            *slot = Some(made);
        }
    };
    run(wanted.len(), &make);
    // (one a worker skipped is made here, unless the build was called off)
    let prototypes = slots
        .iter()
        .enumerate()
        .map(|(i, slot)| match slot.lock().ok().and_then(|mut s| s.take()) {
            Some(p) => Some(p),
            None if cancelled() => None,
            None => {
                let (kind, s, near) = wanted[i];
                Some(plant(kind, hash_u32(seed ^ (s + 1).wrapping_mul(0x85eb_ca6b)), near).into_prototype())
            }
        })
        .collect::<Option<Vec<_>>>()?;
    let instances = placed
        .into_iter()
        .enumerate()
        .map(|(i, (k, foot, size, turn))| Instance::standing(first_prototype + k as u32, foot, turn, 0.0, 0.0, 1.0, hash_u32(seed.wrapping_add(i as u32 * 7919))).stretched(size))
        .collect();
    Some(Wall { prototypes, instances })
}

/// A dwarf heath cushion of the summit (the proof's shrub7: cape_hill's olive cushions, fine leaves in dense sprays,
/// brightness to the real cushions' olive, b/g under 0.34).
const HEATH: Form = Form {
    pal: &[[0.118, 0.132, 0.042], [0.104, 0.120, 0.040], [0.135, 0.146, 0.048], [0.094, 0.104, 0.036]],
    spray: 0.09,
    leaves: 22.0,
    leaf: 0.012,
    width: 0.32,
    droop: 0.1,
    open: 45.0,
    mode: Mode::Ball,
    red: 0.0,
    gap: -0.35,
    gap_scale: 0.25,
    shoot_up: 0.6,
    inside: 0.4,
    twigs: 0.6,
    twig_col: [0.16, 0.13, 0.10],
    twig_r: 0.002,
    jut: 0.1,
    lod: 2,
    fold: 0.3,
};
/// A green herb of the ruin's floor (growth6 `forb6`: roofless_ruins d30's weeds): rosettes of broad soft leaves.
const FORB: Form = Form {
    pal: &[[0.095, 0.150, 0.040], [0.115, 0.165, 0.048], [0.085, 0.130, 0.036], [0.130, 0.160, 0.052]],
    spray: 0.06,
    leaves: 9.0,
    leaf: 0.05,
    width: 0.38,
    droop: 0.35,
    open: 62.0,
    mode: Mode::Rosette,
    red: 0.0,
    gap: -0.8,
    gap_scale: 0.3,
    shoot_up: 1.0,
    inside: 0.1,
    twigs: 0.0,
    twig_col: [0.14, 0.13, 0.08],
    twig_r: 0.002,
    jut: 0.1,
    lod: 2,
    fold: 0.4,
};

/// The summit's plants (summit/growth.rs): an alpine grass tussock, a few shoots, a dwarf heath cushion, a herb, a
/// creeping mat. Each made at a size of its own; its instances stretched to theirs.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Alpine {
    /// A tussock 0.36 m tall (`dry` 0 to 4: fewer green blades; the proof's growth5 `tussock`).
    Tussock { dry: u8 },
    /// 2 to 4 short curved blades from one point.
    Shoots,
    /// A dwarf heath cushion 0.5 m across.
    Heath,
    /// A herb 0.2 m across.
    Forb,
    /// A creeping mat 0.3 m across, its leaves held over the ground.
    Creeper,
    /// A patch of sward on soil 0.36 m across (`dense` 0 to 3: a few blades on bare soil to a closed sward).
    Sward { dense: u8 },
}

/// A patch of the summit's sward on its own origin (the proof's r6/u3 soil_u3 `blades` and `litter`; his stage-2 point
/// 3: the soil "rough, with gravel, small stones and litter in it", no smooth plane): single blades 1.2-12 cm pushing
/// through the soil, thicker toward the patch's middle so neighbouring patches blend; small clumps of 30-140 blades
/// from a 1-4 cm base leaning out, their skirts grey-dead; dead leaves 0.5-1.5 cm and twigs 2-8 cm lying flat. Green,
/// straw, grey-dead and brown blades; the greener the denser. `dense` 0 to 3.
fn sward(r: &mut Rng, b: &mut Builder, dense: u8, near: bool) {
    let d = dense.min(3) as usize;
    let turf = d as f32 / 3.0;
    let radius = 0.18;
    let thin = if near { 1.0 } else { 0.4 };
    let station = STATIONS[2];
    let slot_of = |r: &mut Rng, green: f32| -> usize {
        let u = r.next();
        if u < green {
            4
        } else if u < green + (1.0 - green) * 0.45 {
            0
        } else if u < green + (1.0 - green) * 0.9 {
            2
        } else {
            3
        }
    };
    let green = 0.12 + 0.3 * turf;
    // single blades
    let singles = ([6.0f32, 30.0, 90.0, 170.0][d] * thin) as usize;
    for _ in 0..singles {
        let a = r.range(0.0, std::f32::consts::TAU);
        let rr = radius * r.next().powf(0.75);
        let az = r.range(0.0, std::f32::consts::TAU);
        let lean = r.normal(0.0, 0.45).abs().min(1.1);
        let h = ((0.04f32.ln() + r.normal(0.0, 0.45)).exp() * (0.6 + 0.6 * turf)).clamp(0.012, 0.12);
        let dir = unit(UP * lean.cos() + vec3f(az.cos(), 0.0, az.sin()) * lean.sin());
        let slot = slot_of(r, green);
        let ribbon = Ribbon { base: vec3f(rr * a.sin(), -0.004, rr * a.cos()), dir, width_axis: unit(Vec3f::cross(dir, UP) + Vec3f::all(1.0e-4)), len: h, half_wide: r.range(0.0008, 0.0016), droop: r.range(0.3, 1.2), twist: 0.0, fold: 0.3, wind: UP, wind_turn: 0.0 };
        b.ribbon(&ribbon, station, SHRUB, true, [(GRASS_FI * 8 + slot) as f32, r.range(0.6, 1.15)]);
    }
    // small clumps
    for _ in 0..[0, 1, 2, 3][d] {
        let a = r.range(0.0, std::f32::consts::TAU);
        let rr = 0.6 * radius * r.next().sqrt();
        let c = vec3f(rr * a.sin(), 0.0, rr * a.cos());
        let base_r = r.range(0.01, 0.04);
        let ht = (0.09f32.ln() + r.normal(0.0, 0.35)).exp();
        let nb = (r.range(30.0, 140.0) * thin) as usize;
        for _ in 0..nb {
            let t = r.range(0.0, std::f32::consts::TAU);
            let q = base_r * r.next().sqrt();
            let lean = (0.25 + 0.9 * q / base_r + r.normal(0.0, 0.2)).clamp(0.0, 1.2);
            let az = t + r.normal(0.0, 0.5);
            let dir = unit(UP * lean.cos() + vec3f(az.sin(), 0.0, az.cos()) * lean.sin());
            let dead = q / base_r > 0.6 && r.next() < 0.5;
            let slot = if dead { 2 } else { slot_of(r, 0.3) };
            let ribbon = Ribbon { base: c + vec3f(q * t.sin(), -0.006, q * t.cos()), dir, width_axis: unit(Vec3f::cross(dir, UP) + Vec3f::all(1.0e-4)), len: ht * r.range(0.45, 1.15), half_wide: r.range(0.0009, 0.0017), droop: r.range(0.4, 1.4), twist: 0.0, fold: 0.3, wind: UP, wind_turn: 0.0 };
            b.ribbon(&ribbon, station, SHRUB, true, [(GRASS_FI * 8 + slot) as f32, r.range(0.6, 1.1)]);
        }
    }
    // litter lying flat: dead leaves and a few twigs
    let litter = [2, 4, 6, 8][d] + r.int(0, 3) as usize;
    for _ in 0..litter {
        let a = r.range(0.0, std::f32::consts::TAU);
        let rr = radius * r.next().sqrt();
        let az = r.range(0.0, std::f32::consts::TAU);
        let dir = unit(vec3f(az.cos(), r.range(-0.08, 0.08), az.sin()));
        let twig = r.next() < 0.18;
        let len = if twig { r.range(0.02, 0.08) } else { r.range(0.005, 0.015) };
        let half_wide = if twig { r.range(0.0008, 0.0015) } else { len * r.range(0.22, 0.4) };
        let slot = if twig || r.next() < 0.55 { 3 } else { 2 };
        let ribbon = Ribbon { base: vec3f(rr * a.sin(), 0.0015, rr * a.cos()) - dir * (0.5 * len), dir, width_axis: unit(Vec3f::cross(dir, UP) + Vec3f::all(1.0e-4)), len, half_wide, droop: 0.0, twist: 0.0, fold: 0.1, wind: UP, wind_turn: 0.0 };
        b.ribbon(&ribbon, station, SHRUB, true, [(GRASS_FI * 8 + slot) as f32, r.range(0.55, 1.0)]);
    }
}

/// An alpine grass tussock on its own origin (the proof's growth5 `tussock`: rocky_ridge 330/-45, cape_hill: long
/// arching dry grass 25-60 cm whose blades rise and arch over, the tips bending down to the rock): 90-220 blades near
/// the eye (40-70 far) from a base 3-8 cm across, each rising up and out (out from the base, leaning the tuft's one
/// way) and arching over; bleached straw, pale and grey-dead, a few brown, green ones near the base (fewer as `dry`
/// grows); a dead skirt of short bent blades at the foot. 0.36 m tall at scale 1.
fn tussock(r: &mut Rng, b: &mut Builder, dry: f32, near: bool) {
    let nb = if near { r.int(90, 220) } else { r.int(40, 70) } as usize;
    let h_t = 0.36 * r.range(0.8, 1.2);
    let base_r = r.range(0.03, 0.08);
    let lean = r.range(0.0, std::f32::consts::TAU);
    let ld = vec3f(lean.sin(), 0.0, lean.cos());
    for _ in 0..nb {
        let a = r.range(0.0, std::f32::consts::TAU);
        let r0 = base_r * r.next().sqrt();
        let out = vec3f(a.sin(), 0.0, a.cos()) * 0.7 + ld * 0.3;
        let skirt = r.next() < 0.15;
        let rise = if skirt { r.range(0.15, 0.35) } else { r.range(0.55, 1.0) };
        let h = h_t * if skirt { r.range(0.25, 0.5) } else { r.range(0.5, 1.2) };
        let arch = r.range(0.6, 1.6);
        let dir = unit(out * (0.25 + arch * 0.55) + UP * (rise * 1.6));
        let k = r.next();
        let green = (0.12 * (1.0 - dry)).max(0.02);
        let slot = if skirt { if r.next() < 0.6 { 2 } else { 3 } } else if k < green { 4 } else if k < 0.42 { 0 } else if k < 0.67 { 1 } else if k < 0.92 { 2 } else { 3 };
        let width_axis = unit(Vec3f::cross(dir, UP) + Vec3f::all(1.0e-4));
        let ribbon = Ribbon { base: vec3f(r0 * a.sin(), -0.01, r0 * a.cos()), dir, width_axis, len: h * (1.0 + 0.4 * arch), half_wide: r.range(0.0006, 0.0014), droop: arch * 2.2, twist: r.normal(0.0, 0.3), fold: 0.3, wind: UP, wind_turn: 0.0 };
        b.ribbon(&ribbon, STATIONS[if near { 0 } else { 2 }], SHRUB, true, [(GRASS_FI * 8 + slot) as f32, r.range(0.85, 1.12)]);
    }
}

/// An alpine plant of `kind` from `seed` on its own origin, as a prototype; `near` for its full leaves.
pub fn alpine(kind: Alpine, seed: u32, near: bool) -> Prototype {
    let mut r = Rng::new(seed.wrapping_mul(0x7feb_352d).wrapping_add(53));
    let mut b = Builder::default();
    match kind {
        Alpine::Tussock { dry } => tussock(&mut r, &mut b, dry as f32 / 4.0, near),
        Alpine::Shoots => {
            for _ in 0..r.int(2, 5) {
                let az = r.range(0.0, std::f32::consts::TAU);
                let a = r.range(0.15, 0.8);
                let hz = vec3f(az.cos(), 0.0, az.sin());
                let d = UP * a.cos() + hz * a.sin();
                let slot = if r.next() < 0.5 { 0 } else if r.next() < 0.6 { 1 } else { 2 };
                let ribbon = Ribbon { base: Vec3f::default(), dir: d, width_axis: unit(Vec3f::cross(d, UP) + Vec3f::all(1.0e-4)), len: 0.042 * r.range(0.6, 1.1), half_wide: r.range(0.0008, 0.0015), droop: r.range(0.4, 1.6), twist: 0.0, fold: 0.3, wind: UP, wind_turn: 0.0 };
                b.ribbon(&ribbon, STATIONS[2], SHRUB, true, [(GRASS_FI * 8 + slot) as f32, r.range(0.75, 1.1)]);
            }
        }
        Alpine::Heath => {
            let lumps = mound(&mut r, 0.5, 0.22);
            spray_cloud(&mut r, &mut b, &lumps, HEATH_FI, if near { 260.0 } else { 120.0 }, near, 0.55, seed);
        }
        Alpine::Forb => {
            let lumps: Vec<Lump> = (0..r.int(1, 3)).map(|_| (vec3f(r.range(-0.04, 0.04), 0.03, r.range(-0.04, 0.04)), vec3f(0.06, 0.04, 0.06))).collect();
            spray_cloud(&mut r, &mut b, &lumps, FORB_FI, 300.0, near, 0.0, seed);
        }
        Alpine::Creeper => {
            let lumps: Vec<Lump> = (0..r.int(3, 6)).map(|_| (vec3f(r.range(-0.1, 0.1), 0.01, r.range(-0.1, 0.1)), vec3f(0.08, 0.025, 0.08))).collect();
            spray_cloud(&mut r, &mut b, &lumps, HEATH_FI, 400.0, near, 0.3, seed);
        }
        Alpine::Sward { dense } => sward(&mut r, &mut b, dense, near),
    }
    b.into_prototype()
}

/// A street tree's species (the building kit's tree pits, buildings/life.rs).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StreetTree {
    Plane,
    Lime,
}

/// The size a street tree is built at (m): its height, its crown's width and the clear stem under it (pruned for the
/// traffic and the pavement); an instance is stretched to its own.
pub const STREET_TREE_H: f32 = 9.5;
pub const STREET_TREE_CROWN: f32 = 7.0;
pub const STREET_TREE_CLEAR: f32 = 3.0;

/// A street tree of `kind` from `seed` on its own origin, as a prototype; `near` for its full leaves (far: fewer and
/// larger). A straight clear stem forking at STREET_TREE_CLEAR into three to five scaffold limbs that rise and spread
/// into an ovoid crown of overlapping lumps of sprays (a plane's open and broad, a lime's fuller), no rim hanging down:
/// a street tree is crown-lifted over the pavement and the kerb.
pub fn street_tree(kind: StreetTree, seed: u32, near: bool) -> Prototype {
    let fi = match kind {
        StreetTree::Plane => PLANE_FI,
        StreetTree::Lime => LIME_FI,
    };
    let mut r = Rng::new(seed.wrapping_mul(0x2c1b_3c6d).wrapping_add(fi as u32));
    let mut b = Builder::default();
    let f = form(fi);
    let (height, crown, clear) = (STREET_TREE_H, STREET_TREE_CROWN, STREET_TREE_CLEAR);
    // (a plane's crown spreads wider and lies flatter than a lime's)
    let (wide, tall) = match kind {
        StreetTree::Plane => (r.range(0.95, 1.1), r.range(0.85, 0.95)),
        StreetTree::Lime => (r.range(0.8, 0.92), r.range(0.95, 1.0)),
    };
    let lean = hdir(r.range(0.0, 360.0)) * r.range(0.0, 0.06);
    let fork = (UP + lean) * clear;
    let rad0 = 0.016 * height;
    stick(&mut b, vec3f(0.0, -0.2, 0.0), fork, rad0, rad0 * 0.85, f.twig_col, 1.0);
    let (rh, rv) = (0.5 * crown * wide, 0.5 * (height - clear) * tall);
    let c = fork + lean * rv + UP * rv;
    for _ in 0..r.int(3, 6) {
        let az = r.range(0.0, 360.0);
        let e = c + hdir(az) * (rh * r.range(0.35, 0.65)) + UP * (rv * r.range(-0.1, 0.45));
        let mid = fork + (e - fork) * 0.5 + UP * (0.15 * rv);
        stick(&mut b, fork, mid, rad0 * 0.62, rad0 * 0.45, f.twig_col, 1.0);
        stick(&mut b, mid, e, rad0 * 0.45, rad0 * 0.2, f.twig_col, 1.0);
    }
    let lumps: Vec<Lump> = (0..r.int(16, 26))
        .map(|_| {
            let dir = unit(r.normal3(1.0));
            let reach = r.next().powf(0.35) * 0.62;
            let s = r.range(0.55, 1.0);
            let rad = vec3f(rh * 0.42 * s, rv * 0.48 * s, rh * 0.42 * s);
            let mut p = c + vec3f(dir.x * rh, dir.y * rv, dir.z * rh) * reach;
            // (none hangs under the clear stem's top)
            p.y = p.y.max(clear + 0.55 * rad.y);
            (p, rad)
        })
        .collect();
    let density = match kind {
        StreetTree::Plane => 5.0,
        StreetTree::Lime => 6.0,
    } * if near { 1.0 } else { 0.45 };
    spray_cloud(&mut r, &mut b, &lumps, fi, density, near, 0.55, seed);
    b.into_prototype()
}

/// The leaves' palettes: the forms' (each its slots, a red one in slot 7), the strap clump's (green, straw), the
/// runners' (green, yellowed).
fn palette(code: f32) -> Vec3f {
    let code = code.max(0.0) as usize;
    let (fi, slot) = (code / 8, code % 8);
    let c = match fi {
        STRAP => [[0.075, 0.11, 0.04], [0.30, 0.25, 0.14]][slot.min(1)],
        // (grass7.py: GREEN, STRAW, GREY, BROWN; the skirt's grey a little darker)
        GRASS_FI => [[0.36, 0.30, 0.18], [0.40, 0.37, 0.30], [0.25, 0.235, 0.205], [0.24, 0.17, 0.10], [0.12, 0.14, 0.065]][slot.min(4)],
        RUNNER => [[0.075, 0.13, 0.035], [0.30, 0.25, 0.07]][slot.min(1)],
        _ if slot == 7 => [0.22, 0.07, 0.035],
        _ => {
            let pal = form(fi).pal;
            pal[slot.min(pal.len() - 1)]
        }
    };
    vec3f(c[0], c[1], c[2])
}

/// A bush's surface at a hit, from its material and what its vertices carry.
pub fn surface(at: &SurfacePoint) -> Surface {
    let q = at.params;
    match at.material {
        SHRUB | VINE => {
            // a leaf: [along, side, palette, tone]; each channel a little its own (hashed from its tone), the tip a
            // little darker
            let h = hash_u32((q[3] * 65536.0) as u32 ^ at.seed);
            let jit = |k: u32| 1.0 + 0.06 * (((h >> (k * 8)) & 0xff) as f32 / 127.5 - 1.0);
            let c = palette(q[2] + 0.01) * q[3];
            let c = vec3f(c.x * jit(0), c.y * jit(1), c.z * jit(2)) * (1.0 - 0.08 * q[0]);
            let (share, specular) = if at.material == VINE { (0.3, 0.07) } else { (0.5, 0.06) };
            let t = |a: f32, k: f32| (a * k).clamp(0.0, 1.0).powf(0.8) * share;
            Surface { albedo: c, normal: at.n, rough: if at.material == VINE { 0.3 } else { 0.35 }, specular, translucent: vec3f(t(c.x, 1.35), t(c.y, 1.25), t(c.z, 0.45)) }
        }
        LITTER => {
            // almond leaves red-brown, naupaka leaves tan, bits of frond
            let pal = [[0.38, 0.22, 0.10], [0.36, 0.30, 0.20], [0.30, 0.20, 0.12], [0.40, 0.34, 0.22], [0.26, 0.24, 0.17]];
            let c = pal[(q[2] + 0.01).max(0.0) as usize % 5];
            Surface { albedo: vec3f(c[0], c[1], c[2]) * q[3], normal: at.n, rough: 0.7, specular: 0.02, translucent: Vec3f::default() }
        }
        WOOD => {
            // twigs and limbs: [their grey, warmth]
            let (g, warm) = (q[0], q[1]);
            Surface { albedo: vec3f(g * warm, g, g * (2.0 - warm).max(0.5)), normal: at.n, rough: 0.85, specular: 0.02, translucent: Vec3f::default() }
        }
        _ => Surface { albedo: vec3f(0.03, 0.04, 0.018) * q[1], normal: at.n, rough: 0.95, specular: 0.0, translucent: Vec3f::default() },
    }
}
