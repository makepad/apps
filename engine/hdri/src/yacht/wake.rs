//! A moving ship's wake on open water (the yacht scenes' sea, `FloorParams::open_sea`), ported from the prototype's
//! ship_wake.osl (our own): the Kelvin waves of a monohull as two pressure patches (positive under the bow, negative
//! under the stern), each a point source's far field by stationary phase (through every point inside the 19.47 degree
//! wedge pass a transverse and a diverging wave, k = g / (V cos th)^2, each grown toward the cusp line); the transom's
//! near field (corner waves converging over a hollow into the rooster tail, a diverging pair behind it); and the foam:
//! one band of nearly constant width behind the transom, bright stripes behind its corners with a dark lane inside
//! each, a puffy rim, near-solid white water over the first tens of metres, breaking quarter waves, a crumpled lace of
//! warped cell borders through it, thinning from 60 m and gone by 220 m. Everything finer than the footprint fades to
//! its mean (the waves to nothing, the lace to its expected cover).
//!
//! The ship's frame: `d` metres behind the stern along its track, `x` metres to the side.
use super::super::noise::{hash01, perlin3};
use std::f32::consts::{FRAC_PI_4, PI, TAU};

/// A wake as a floor's open sea draws it (`FloorParams::open_sea`'s `wake`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wake {
    /// The stern's transom on the water (map frame x, z, metres from under the eye).
    pub stern: [f32; 2],
    /// The way the wake runs from the stern (unit, x, z: opposite the ship's heading).
    pub back: [f32; 2],
    /// The ship's speed, m/s; its beam at the stern and its length (the bow's source that far ahead), metres.
    pub speed: f32,
    pub beam: f32,
    pub hull: f32,
}

const WAVE_AMP: f32 = 0.22;
const STERN_WAVE: f32 = 0.55;
const SOURCE_R: f32 = 2.5;
/// How far behind the stern the wake is drawn at all (its waves are faint there and its foam long gone), metres.
pub const WAKE_REACH_M: f32 = 600.0;

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn sq(a: f32) -> f32 {
    a * a
}

fn fbm(x: f32, y: f32, z: f32, oct: u32) -> f32 {
    let (mut s, mut a, mut f) = (0.0, 0.5, 1.0);
    for i in 0..oct {
        s += a * perlin3(x * f, y * f, z * f, 91 + i);
        a *= 0.5;
        f *= 2.03;
    }
    s
}

fn kwave(ph: f32) -> f32 {
    ph.cos() + 0.25 * (2.0 * ph).cos()
}

/// A finite source's spectrum (a Gaussian pressure patch of radius r): 1 at k = 1.414 / r.
fn kspec(k: f32, r: f32) -> f32 {
    let a = k * r;
    a * 0.70711 * (0.5 - 0.25 * a * a).exp()
}

/// One point source's Kelvin waves `d` behind it and `x` aside, for the wavenumber k0 = g / V^2, band-limited to the
/// footprint `fw`; `wd` the diverging waves' share.
fn kelvin(d: f32, x: f32, k0: f32, fw: f32, wd: f32) -> f32 {
    if d < 0.05 {
        return 0.0;
    }
    let ax = x.abs();
    let r = (d * d + x * x).sqrt();
    let tc = 0.353_553;
    let t = (ax / d).min(tc * 0.995);
    let q = (1.0 - 8.0 * t * t).max(0.0).sqrt();
    let cusp = (q + 0.04).powf(-0.25).min(2.2);
    let fade = 1.0 - smooth(tc, tc * 1.15, ax / d);
    let env = cusp * fade / (1.0 + r / 10.0).sqrt() * (-r / 300.0).exp();
    let tt = 2.0 * t / (1.0 + q);
    let kt = k0 * (1.0 + tt * tt);
    let pt = k0 * (1.0 + tt * tt).sqrt() * (d - ax * tt);
    let mut h = kspec(kt, SOURCE_R) * smooth(2.0 * fw, 4.0 * fw, TAU / kt) * kwave(pt + FRAC_PI_4);
    if t > 1.0e-4 {
        let td = (1.0 + q) / (4.0 * t);
        let kd = k0 * (1.0 + td * td);
        let pd = k0 * (1.0 + td * td).sqrt() * (d - ax * td);
        h += wd * kspec(kd, SOURCE_R) * smooth(2.0 * fw, 4.0 * fw, TAU / kd) * kwave(pd - FRAC_PI_4);
    }
    env * h
}

/// The crumpled lace: borders of cells `cell` across on a plane warped at their scale and finer (so they curl like
/// crinkled paper), each cell its own fill; its mean (0.5) once a cell is under two footprints.
fn crumple(x: f32, y: f32, cell: f32, fw: f32, seed: u32) -> f32 {
    if fw > 0.5 * cell {
        return 0.5;
    }
    let (px, py, s) = (x / cell, y / cell, seed as f32);
    let wx = 0.55 * perlin3(px * 0.9, py * 0.9, s, 101) + 0.22 * perlin3(px * 2.7 + 3.0, py * 2.7 + 9.0, s, 102);
    let wy = 0.55 * perlin3(px * 0.9 + 17.0, py * 0.9 + 5.0, s, 101) + 0.22 * perlin3(px * 2.7 + 11.0, py * 2.7 + 2.0, s, 102);
    let (qx, qy) = (px + wx, py + wy);
    let (ix, iy) = (qx.floor() as i32, qy.floor() as i32);
    let (mut f1, mut f2, mut fill) = (1.0e9f32, 1.0e9f32, 0.0f32);
    for j in -1..=1 {
        for i in -1..=1 {
            let (cx, cy) = (ix + i, iy + j);
            let rx = hash01(cx, cy, 0, seed);
            let ry = hash01(cx, cy, 1, seed);
            let rz = hash01(cx, cy, 2, seed);
            let dd = sq(cx as f32 + rx - qx) + sq(cy as f32 + ry - qy);
            if dd < f1 {
                f2 = f1;
                f1 = dd;
                fill = rz;
            } else if dd < f2 {
                f2 = dd;
            }
        }
    }
    let width = 0.1 + 0.16 * (perlin3(px * 1.3 + 5.0, py * 1.3 + 5.0, s, 103) + 0.5);
    let border = 1.0 - smooth(0.0, width, f2.sqrt() - f1.sqrt());
    let l = border.max(0.92 * fill * fill) * 0.85 + 0.15 * border;
    0.5 + (l - 0.5) * (1.0 - smooth(0.25 * cell, 0.5 * cell, fw))
}

impl Wake {
    /// A ground point (x, z) in the ship's frame: metres behind the stern and aside.
    pub fn local(&self, x: f32, z: f32) -> (f32, f32) {
        let (rx, rz) = (x - self.stern[0], z - self.stern[1]);
        (rx * self.back[0] + rz * self.back[1], rx * self.back[1] - rz * self.back[0])
    }

    /// Whether (d, x) lies where the wake may stand at all (behind the stern, inside its wedge and its band).
    pub fn reaches(&self, d: f32, x: f32) -> bool {
        d > -1.0 && d < WAKE_REACH_M && x.abs() < 0.42 * (d + self.hull) + self.beam + 4.0
    }

    /// The water's height (metres, the waves only) at (d, x) for a footprint `fw`.
    pub fn height(&self, d: f32, x: f32, fw: f32) -> f32 {
        if d < -1.0 {
            return 0.0;
        }
        let d = d.max(0.0);
        let ax = x.abs();
        let k0 = 9.81 / (self.speed * self.speed);
        let mut h = WAVE_AMP * kelvin(d + self.hull, x, k0, fw, 1.0) - 0.6 * WAVE_AMP * kelvin(d, x, k0, fw, 1.0) * smooth(0.0, 4.0, d);
        // the transom's near field
        let d_r = 0.35 * TAU / k0;
        let hb = 0.5 * self.beam;
        let u = (d / d_r).clamp(0.0, 1.0);
        let x_c = hb * (1.0 - u);
        let ridge = if d < d_r { (-sq((ax - x_c) / (0.45 + 0.04 * d))).exp() * (0.35 + 0.65 * u) } else { 0.0 };
        let hollow = if d < d_r { -(1.0 - smooth(0.0, x_c.max(0.3), ax)) * (PI * u).sin() } else { 0.0 };
        let tail = (-sq((d - d_r) / (0.22 * d_r)) - sq(ax / (0.55 + 0.03 * d))).exp();
        let x_dv = 0.42 * (d - d_r).max(0.0);
        let dv = if d > d_r { (-sq((ax - x_dv) / (0.6 + 0.05 * (d - d_r)))).exp() * (-(d - d_r) / 70.0).exp() * smooth(d_r, d_r + 4.0, d) } else { 0.0 };
        // (the near field's shapes are metres wide: kept to a footprint of a few metres)
        let keep = 1.0 - smooth(1.0, 4.0, fw);
        h += keep * STERN_WAVE * (0.45 * ridge + 0.55 * hollow + tail + 0.6 * dv);
        // the churned surface inside the band: short choppy bumps
        let wb = hb * 1.4 + 0.035 * d;
        let inside = 1.0 - smooth(0.85 * wb, 1.15 * wb, ax);
        if inside > 0.0 && fw < 0.3 {
            h += (1.0 - smooth(0.1, 0.3, fw)) * fbm(x * 4.0, d * 1.5, 11.0, 4) * 0.05 * inside * (-d / 120.0).exp();
        }
        h
    }

    /// The height's slopes (d/dx, d/dz in the map frame) at ground point (x, z) for a footprint `fw` (central
    /// differences over a step of the footprint's size).
    pub fn slopes(&self, x: f32, z: f32, fw: f32) -> (f32, f32) {
        let e = fw.clamp(0.02, 2.0);
        let h = |x: f32, z: f32| {
            let (d, s) = self.local(x, z);
            self.height(d, s, fw)
        };
        ((h(x + e, z) - h(x - e, z)) / (2.0 * e), (h(x, z + e) - h(x, z - e)) / (2.0 * e))
    }

    /// The foam's cover at (d, x) for a footprint `fw` (0..1), and how aerated the water under it is (0..1: the
    /// band's density, the bubbles the screws and the breaking waves drove down, which turn the water turquoise
    /// between the foam).
    pub fn foam(&self, d: f32, x: f32, fw: f32) -> (f32, f32) {
        if d < -1.0 || d > 240.0 {
            return (0.0, 0.0);
        }
        let dd = d;
        let d = d.max(0.0);
        let ax = x.abs();
        let hb = 0.5 * self.beam;
        let k0 = 9.81 / (self.speed * self.speed);
        let d_r = 0.35 * TAU / k0;
        let h = self.height(dd, x, fw.max(0.05));
        let wander = fbm(0.0, d * 0.05, 51.0, 3);
        let wb = (hb * (1.05 + 0.5 * (1.0 - (-d / 20.0).exp())) + 0.035 * d) * (1.0 + 0.25 * wander);
        let clump = smooth(0.06, 0.25, h) * (1.0 - (-d / 3.0).exp());
        let fray = fbm(x * 0.8, d * 0.4, 53.0, 3);
        let edge_w = wb * (1.0 + 0.4 * clump + 0.2 * fray);
        let inside = 1.0 - smooth(0.85 * edge_w, 1.15 * edge_w, ax);
        let sw = 0.07 * wb * fbm(if x > 0.0 { 3.0 } else { 7.0 }, d * 0.09, 57.0, 3);
        let stripe = (-sq((ax - 0.6 * wb - sw) / (0.17 * wb))).exp();
        let lane = (-sq((ax - 0.27 * wb - 0.5 * sw) / (0.06 * wb))).exp();
        let centre = (-sq(ax / (0.15 * wb))).exp();
        let puff = (-sq((ax - 0.86 * wb) / (0.13 * wb))).exp() * (0.6 + 0.4 * clump);
        let mut dens = inside * (0.42 + 0.16 * stripe - 0.2 * lane + 0.2 * centre * (-d / 150.0).exp() + 0.1 * puff);
        dens += 0.3 * (-d / 22.0).exp() * (1.0 - smooth(0.8 * edge_w, 1.1 * edge_w, ax)) * (1.0 - 0.6 * lane);
        dens *= 1.0 + (0.72 - 1.0) * (1.0 - (-d / 250.0).exp());
        let (l1, l2) = (crumple(x, dd, 0.38, fw, 61), crumple(x, dd, 0.13, fw, 67));
        let l = 0.6 * l1 + 0.4 * l2;
        let coarse = fbm(x * 0.35, d * 0.12, 71.0, 3);
        let fade_l = smooth(0.03, 0.19, fw);
        let mixed = |a: f32, b: f32| a + (b - a) * fade_l;
        let mut cover = mixed(smooth(0.42, 0.6, dens + 0.6 * (l - 0.5) + 0.22 * coarse), smooth(0.2, 0.82, dens + 0.22 * coarse));
        // breaking quarter waves from the rooster tail, and whitecaps where the waves stand high
        let x_dv = 0.42 * (d - d_r).max(0.0);
        let wq = 1.2 + 0.12 * (d - d_r).max(0.0);
        let qbrk = if d > d_r * 0.6 { (-sq((ax - x_dv - 0.5 * hb) / wq)).exp() * (-(d - d_r) / 140.0).exp() * smooth(d_r * 0.6, d_r * 1.2, d) * (0.85 + 0.3 * fray) } else { 0.0 };
        cover = cover.max(mixed(smooth(0.42, 0.6, 0.75 * qbrk + 0.6 * (l - 0.5) + 0.22 * coarse), smooth(0.2, 0.82, 0.75 * qbrk + 0.22 * coarse)));
        let brk = smooth(0.16, 0.34, h) * (-d / 140.0).exp();
        cover = cover.max(mixed(smooth(0.42, 0.6, 0.55 * brk + 0.6 * (l - 0.5) + 0.15 * coarse), smooth(0.2, 0.82, 0.55 * brk + 0.15 * coarse)));
        let age = smooth(-1.0, 0.0, dd) * (1.0 - smooth(60.0, 220.0, d));
        cover *= age;
        let aerated = (dens.max(0.75 * qbrk) * age * (-d / 120.0).exp()).clamp(0.0, 1.0);
        (cover.clamp(0.0, 1.0), aerated)
    }
}
