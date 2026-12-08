//! An earthlike world's face (an "earthlike world" in the sky's bodies, bodies.rs): its ground and its clouds as
//! functions of the unit body point (x, y on its equator, z its pole), worked out at each lookup over the footprint it
//! has on the body, so a world a few texels across keeps only its continents and its cloud bands and one filling a
//! wide view keeps its coasts, its mountain belts and its cloud cells. Nothing is baked.
//!
//! **Continents** (after the space prototypes' `earth.EarthWorld`, whose noise-only continents read as blobs): the
//! crust is a tiling of plates (`worley3_f12` on a bent sphere), each continental or oceanic by its hash, the crust
//! sloping down at a continent's margin to its neighbour's level over a shelf. Coasts are where that crust and the
//! relief over it (fbm at every scale the footprint keeps) pass the sea level, the quantile that leaves `land` of the
//! sphere dry, so a continent has the long straight coasts and angular corners of its plate as well as bays,
//! peninsulas, inland seas and islands. Mountain belts run along the borders where a continent meets another plate
//! (ranges of ridges along the border, island arcs where two oceanic plates meet).
//!
//! **Ground**: temperature falls with latitude and height; moisture is wet near coasts, at the equator and in the
//! storm tracks and dry in the subtropical belts and far inland, so the deserts lie in the subtropics' interiors and
//! west coasts and the forests in the tropics and the wet middle latitudes. Each biome has its own colour (a desert
//! pale sand and red-brown rock, steppe and savanna olive-tan, forests dark green, tundra grey-brown), mottled at
//! several scales; rock and snow on the high mountains; ice caps and sea ice by temperature (`ice` moves them). The sea
//! is dark blue, lighter turquoise over the shelves of the warm seas.
//!
//! **Clouds**, organised as the weather is: a band of towering clusters along the equator, the subtropics mostly
//! clear but for low decks, the storm tracks of the middle latitudes full of cyclones (each a spiral wound tighter
//! toward its centre with a long cold front trailing from it toward the equator and west) and the polar caps grey and
//! diffuse. Their texture is cells (cumulus and the open and closed cells of the low decks) of three sizes, faded out
//! as the footprint reaches them, their edges ragged; the decks thick and white where they pile up and thin veils at
//! their edges.

use makepad_draw::*;
use super::noise::{fbm3_frac_full, hash_u32, octaves_for, warp3, worley3_f12, worley3_on_shell};
use std::sync::Mutex;

/// The plates' frequency on the unit sphere (about twenty plates round it) and how much the sphere is bent first.
const PLATE_FREQ: f32 = 1.35;
const PLATE_BEND: f32 = 0.22;
/// How far into a plate (in F2 - F1) its crust takes to fall to the shelf at its border.
const PLATE_SHELF: f32 = 0.32;
/// The relief's first wavelength (radii) and octaves at most; its weight against the crust's.
const RELIEF_WAVE: f32 = 0.5;
const RELIEF_OCTAVES: f32 = 11.0;
const RELIEF: f32 = 0.85;
/// A mountain belt's half-width (F2 - F1) and height.
const BELT_WIDTH: f32 = 0.07;
const BELT: f32 = 0.22;
/// Points the sea level is found over (a Fibonacci sphere), and the footprint they are read at.
const LEVEL_POINTS: usize = 3000;
const LEVEL_FOOTPRINT: f32 = 0.02;
/// The sea levels found lately, by the seed and the dry share they hang on: a map rebuilt while a slider drags finds
/// its world's again at once. The oldest goes past LEVELS_KEPT; the lock is held only to look up or add one.
static LEVELS: Mutex<Vec<((u32, u32), f32)>> = Mutex::new(Vec::new());
const LEVELS_KEPT: usize = 16;

/// Albedos (linear) of the ground's kinds.
const DEEP_SEA: Vec3f = vec3f(0.010, 0.018, 0.040);
const SHELF_SEA: Vec3f = vec3f(0.022, 0.060, 0.070);
const SAND: Vec3f = vec3f(0.44, 0.32, 0.19);
const DESERT_ROCK: Vec3f = vec3f(0.28, 0.19, 0.12);
const STEPPE: Vec3f = vec3f(0.19, 0.16, 0.09);
const GRASS: Vec3f = vec3f(0.075, 0.095, 0.045);
const RAINFOREST: Vec3f = vec3f(0.030, 0.055, 0.022);
const BOREAL: Vec3f = vec3f(0.040, 0.055, 0.040);
const TUNDRA: Vec3f = vec3f(0.13, 0.12, 0.10);
const ROCK: Vec3f = vec3f(0.20, 0.18, 0.16);
const SNOW: Vec3f = vec3f(0.80, 0.82, 0.86);
const SEA_ICE: Vec3f = vec3f(0.62, 0.66, 0.72);

/// A cyclone of the storm tracks, or a tropical one: its centre on the unit body, its size (radians of arc), its turn
/// (signed: counter-clockwise in the north) and whether it trails a front.
struct Cyclone {
    centre: Vec3f,
    east: Vec3f,
    north: Vec3f,
    r0: f32,
    turn: f32,
    front: bool,
}

/// A world's face: its seed, sea level, settings and cyclones.
pub(crate) struct WorldFace {
    seed: u32,
    level: f32,
    /// The share of plates that are continental.
    continental: f32,
    cover: f32,
    ice: f32,
    cyclones: Vec<Cyclone>,
}

/// The ground at a point: its albedo per channel and how much of it is open water (the sun's glint).
pub(crate) struct Ground {
    pub(crate) albedo: Vec3f,
    pub(crate) water: f32,
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How much of a detail whose first wavelength is `wave` (radii) a lookup `footprint` wide keeps: all of it from four
/// footprints a wave up, none under two (an fbm's first octave would otherwise stay drawn under the texel, its
/// lattice showing as blocks).
fn kept(wave: f32, footprint: f32) -> f32 {
    smoothstep(2.0, 4.0, wave / footprint.max(1.0e-9))
}

fn mix(a: Vec3f, b: Vec3f, t: f32) -> Vec3f {
    a + (b - a) * t
}

fn unit(h: u32) -> f32 {
    (h >> 8) as f32 * (1.0 / 16_777_216.0)
}

/// `p` turned about the unit axis `k` by `angle` (Rodrigues).
fn turn_about(p: Vec3f, k: Vec3f, angle: f32) -> Vec3f {
    let (s, c) = angle.sin_cos();
    p * c + Vec3f::cross(k, p) * s + k * (k.dot(p) * (1.0 - c))
}

impl WorldFace {
    /// The face of `seed` with `land` of it dry, its clouds covering about `clouds` of it and its ice caps reaching
    /// `ice` times Earth's. Finding the sea level reads the ground's height at LEVEL_POINTS points (a few ms), once
    /// for a seed and a dry share (`LEVELS`).
    pub(crate) fn new(seed: u32, land: f32, clouds: f32, ice: f32) -> WorldFace {
        let roll = |n: u32| unit(hash_u32(hash_u32(seed ^ 0x574f_524c) ^ n.wrapping_mul(0x9e37_79b9)));
        let mut cyclones = Vec::new();
        let mut n = 0u32;
        let mut next = || {
            n += 1;
            roll(n)
        };
        let at = |lat: f32, lon: f32| {
            let (sl, cl) = lat.sin_cos();
            let (so, co) = lon.sin_cos();
            vec3f(cl * co, cl * so, sl)
        };
        let mut add = |lat: f32, lon: f32, r0: f32, turn: f32, front: bool| {
            let centre = at(lat, lon);
            let east = vec3f(-lon.sin(), lon.cos(), 0.0);
            let north = Vec3f::cross(centre, east);
            cyclones.push(Cyclone { centre, east, north, r0, turn, front });
        };
        // the storm tracks: lows of the middle latitudes in both hemispheres, a few tropical ones
        let lows = 7 + (next() * 5.0) as usize;
        for _ in 0..lows {
            let side = if next() < 0.5 { -1.0 } else { 1.0 };
            let (lat, lon, r0) = ((35.0 + 30.0 * next()).to_radians() * side, std::f32::consts::TAU * next(), 0.07 + 0.08 * next());
            add(lat, lon, r0, side * (3.5 + 1.5 * next()), true);
        }
        for _ in 0..(next() * 3.0) as usize {
            let side = if next() < 0.5 { -1.0 } else { 1.0 };
            let (lat, lon, r0) = ((10.0 + 15.0 * next()).to_radians() * side, std::f32::consts::TAU * next(), 0.025 + 0.02 * next());
            add(lat, lon, r0, side * (6.0 + 2.0 * next()), false);
        }
        let mut face = WorldFace { seed, level: 0.0, continental: (0.15 + 1.1 * land).min(0.95), cover: clouds, ice, cyclones };
        let key = (seed, land.to_bits());
        if let Some(level) = LEVELS.lock().ok().and_then(|levels| levels.iter().find(|(k, _)| *k == key).map(|&(_, level)| level)) {
            face.level = level;
            return face;
        }
        // the sea level: the height quantile that leaves `land` of the sphere dry
        let golden = std::f32::consts::PI * (3.0 - 5.0f32.sqrt());
        let mut heights: Vec<f32> = (0..LEVEL_POINTS)
            .map(|i| {
                let z = 1.0 - 2.0 * (i as f32 + 0.5) / LEVEL_POINTS as f32;
                let r = (1.0 - z * z).max(0.0).sqrt();
                let a = golden * i as f32;
                face.height(vec3f(r * a.cos(), r * a.sin(), z), LEVEL_FOOTPRINT).0
            })
            .collect();
        heights.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let k = (((1.0 - land) * LEVEL_POINTS as f32) as usize).min(LEVEL_POINTS - 1);
        face.level = heights[k];
        if let Ok(mut levels) = LEVELS.lock() {
            if levels.len() >= LEVELS_KEPT {
                levels.remove(0);
            }
            levels.push((key, face.level));
        }
        face
    }

    /// The ground's height at `u` for a lookup `footprint` radii wide (sea level about 0.4), and the mountain belts'
    /// share there.
    fn height(&self, u: Vec3f, footprint: f32) -> (f32, f32) {
        let w = warp3([u.x, u.y, u.z], PLATE_BEND, 3, self.seed.wrapping_add(3), 1.6);
        // (bent again at a finer scale, so a plate's border wanders and no border runs straight)
        let b = warp3(w, 0.05, 2, self.seed.wrapping_add(4), 7.0);
        let f = PLATE_FREQ;
        let (f1, f2, h1, h2) = worley3_f12(b[0] * f, b[1] * f, b[2] * f, self.seed.wrapping_add(5));
        let cont = |h: u32| if unit(hash_u32(h ^ 0x434f_4e54)) < self.continental { 1.0f32 } else { 0.0 };
        let (c1, c2) = (cont(h1), cont(h2));
        let e = f2 - f1;
        // the crust: its plate's level deep in it, the mean of the two at their border
        let crust = 0.5 * (c1 + c2) + (c1 - 0.5 * (c1 + c2)) * smoothstep(0.0, PLATE_SHELF, e);
        let octaves = octaves_for(RELIEF_WAVE, footprint, RELIEF_OCTAVES);
        let r = fbm3_frac_full(w[0] * 2.0, w[1] * 2.0, w[2] * 2.0, octaves, RELIEF_OCTAVES, self.seed.wrapping_add(7)) - 0.5;
        // mountain belts along the borders a continent takes part in; island arcs where two oceanic plates meet
        // a belt's width and its height vary along it, and it breaks off in places
        let along = fbm3_frac_full(w[0] * 4.0, w[1] * 4.0, w[2] * 4.0, octaves_for(0.25, footprint, 3.0), 3.0, self.seed.wrapping_add(6));
        let width = BELT_WIDTH * (0.5 + 1.2 * along);
        let belt = (-(e / width) * (e / width)).exp() * smoothstep(0.3, 0.55, along);
        let ridges = {
            let o = octaves_for(0.12, footprint, 6.0);
            let v = fbm3_frac_full(u.x * 9.0, u.y * 9.0, u.z * 9.0, o, 6.0, self.seed.wrapping_add(9));
            let ridge = 1.0 - (2.0 * v - 1.0).abs();
            0.4 + (ridge * ridge - 0.4) * kept(0.11, footprint)
        };
        let arcs = if c1 + c2 > 0.0 { 1.0 } else { 0.15 };
        let mountains = belt * ridges * arcs;
        (0.45 * crust + RELIEF * r * 0.5 + BELT * mountains, belt * (c1 + c2).min(1.0))
    }

    /// The ground at `u` for a lookup `footprint` radii wide.
    pub(crate) fn ground(&self, u: Vec3f, footprint: f32) -> Ground {
        let (h, belt) = self.height(u, footprint);
        let lat = u.z.clamp(-1.0, 1.0).asin();
        let alat = lat.abs();
        // the coast over a footprint (in height: the relief's slope is about 1 a radius)
        let soft = (0.6 * footprint).max(0.002);
        let land = smoothstep(self.level - soft, self.level + soft, h);
        let above = (h - self.level).max(0.0);
        let elev = (above * 2.0 + belt * 0.25 * smoothstep(0.0, 0.05, above)).min(1.5);
        let moist = fbm3_frac_full(u.x * 3.0, u.y * 3.0, u.z * 3.0, octaves_for(0.33, footprint, 6.0), 6.0, self.seed.wrapping_add(11));
        let ice_shift = 0.22 * (self.ice - 1.0);
        let temp = 1.15 * lat.cos() - 0.15 - 1.1 * elev + 0.15 * (moist - 0.5) + ice_shift;
        let coast = 1.0 - smoothstep(0.0, 0.1, above);
        let wet = 0.55 * moist + 0.3 * coast + 0.35 * (-(lat / 0.17) * (lat / 0.17)).exp()
            - 0.5 * (-((alat - 0.42) / 0.13) * ((alat - 0.42) / 0.13)).exp()
            + 0.15 * (-((alat - 0.9) / 0.25) * ((alat - 0.9) / 0.25)).exp()
            - 0.25 * smoothstep(0.08, 0.3, above);
        // the biomes
        let rocky = fbm3_frac_full(u.x * 11.0, u.y * 11.0, u.z * 11.0, octaves_for(0.09, footprint, 5.0), 5.0, self.seed.wrapping_add(13));
        let desert = mix(SAND, DESERT_ROCK, 0.35 + (smoothstep(0.4, 0.65, rocky) - 0.35) * kept(0.09, footprint));
        let mut c = mix(desert, STEPPE, smoothstep(0.17, 0.3, wet));
        c = mix(c, GRASS, smoothstep(0.3, 0.44, wet));
        let forest = mix(BOREAL, RAINFOREST, smoothstep(0.6, 0.85, temp));
        c = mix(c, forest, smoothstep(0.44, 0.6, wet) * smoothstep(0.25, 0.45, temp));
        c = mix(c, TUNDRA, smoothstep(0.35, 0.18, temp));
        c = mix(c, ROCK, smoothstep(0.25, 0.6, elev));
        // mottled at several scales (fields, lava, dunes, the ground's own patchiness)
        let m1 = fbm3_frac_full(u.x * 24.0, u.y * 24.0, u.z * 24.0, octaves_for(0.04, footprint, 6.0), 6.0, self.seed.wrapping_add(15)) - 0.5;
        let m2 = fbm3_frac_full(u.x * 90.0, u.y * 90.0, u.z * 90.0, octaves_for(0.011, footprint, 8.0), 8.0, self.seed.wrapping_add(17)) - 0.5;
        let (m1, m2) = (m1 * kept(0.04, footprint), m2 * kept(0.011, footprint));
        c *= 1.0 + 0.55 * m1 + 0.3 * m2;
        // snow on the cold heights and the ice caps
        let snow = smoothstep(0.02, -0.12, temp + 0.08 * m1);
        c = mix(c, SNOW, snow);
        // the sea: dark, its shelves lighter in the warm seas; sea ice past the caps
        let shelf = smoothstep(self.level - 0.05, self.level, h) * smoothstep(0.3, 0.75, temp);
        let mut sea = mix(DEEP_SEA, SHELF_SEA, shelf);
        let frozen = smoothstep(0.0, -0.12, temp + 0.1 * (moist - 0.5));
        sea = mix(sea, SEA_ICE, frozen);
        Ground { albedo: mix(sea, c, land), water: (1.0 - land) * (1.0 - frozen) }
    }

    /// The point `u` carried back by the cyclones' turns (their arms come out as spirals wound tighter toward the
    /// centre), and how much front lies there for a lookup `footprint` wide: each storm-track low trails a cold front from its centre toward the
    /// equator and the west, a band bent like a comma's tail.
    fn wind(&self, u: Vec3f, footprint: f32) -> (Vec3f, f32) {
        let (mut q, mut front) = (u, 0.0f32);
        for c in &self.cyclones {
            let d = u - c.centre;
            let d2 = d.dot(d) / (c.r0 * c.r0);
            if d2 < 16.0 {
                // (a spiral whose arms the footprint cannot hold is let go, its turn would only scatter the deck)
                let angle = c.turn * (-d2.sqrt() * 1.1).exp() * smoothstep(4.0, 8.0, c.r0 / footprint.max(1.0e-9));
                q = turn_about(q, c.centre, angle).normalize();
            }
            if c.front && d2 < 64.0 {
                // in the low's own frame, x east and y toward the pole (counted in r0); the front runs from the centre
                // equatorward, curving west as it goes
                let pole = if c.centre.z < 0.0 { -1.0 } else { 1.0 };
                let (x, y) = (d.dot(c.east) / c.r0, d.dot(c.north) / c.r0 * pole);
                if y < 0.5 && y > -6.0 {
                    let along = -y;
                    let path = 0.6 * along - 0.06 * along * along;
                    // (a front narrower than the footprint is spread over it, its cloud kept)
                    let width = 0.35 + 0.08 * along;
                    let spread = width.max(2.0 * footprint / c.r0);
                    let across = (x - path) / spread;
                    front = front.max((-across * across).exp() * (width / spread) * smoothstep(-0.5, 0.5, along) * (1.0 - smoothstep(3.5, 6.0, along)));
                }
            }
        }
        (q, front)
    }

    /// The clouds' density (0..1) at `u` for a lookup `footprint` radii wide; `coarse` keeps only their large forms
    /// (the shadows near the terminator).
    pub(crate) fn clouds(&self, u: Vec3f, footprint: f32, coarse: bool) -> f32 {
        if !(self.cover > 0.0) {
            return 0.0;
        }
        let lat = u.z.clamp(-1.0, 1.0).asin();
        let alat = lat.abs();
        let (q, front) = self.wind(u, footprint);
        // the bands of the weather: the equator's towers, the dry subtropics, the storm tracks, the polar caps
        let band = |c: f32, w: f32| (-((alat - c) / w) * ((alat - c) / w)).exp();
        let cover = self.cover - 0.15 + 0.22 * (-((lat - 0.06) / 0.08) * ((lat - 0.06) / 0.08)).exp() - 0.3 * band(0.4, 0.11)
            + 0.2 * band(0.95, 0.2)
            + 0.08 * band(1.35, 0.2);
        // the decks' large forms: fronts and the lows' spirals over a slow field stretched along the latitude in the
        // storm tracks (their bands run east-west)
        let stretch = 1.0 + 1.2 * band(0.85, 0.25);
        let w = warp3([q.x, q.y, q.z * stretch], 0.2, 3, self.seed.wrapping_add(71), 2.5);
        let o = octaves_for(0.4, footprint, if coarse { 4.0 } else { 9.0 });
        let large = fbm3_frac_full(w[0] * 2.5, w[1] * 2.5, w[2] * 2.5, o, 9.0, self.seed.wrapping_add(72));
        // (at cover c a share of about c lies over the deck's threshold, 0.5)
        let mut x = large + cover - 0.5 + 0.45 * front;
        if !coarse {
            // the cells: cumulus fields and the low decks' open and closed cells at three sizes, faded out as the
            // footprint reaches each
            let mut cells = 0.0f32;
            let mut weight = 0.0f32;
            for (k, (freq, gain)) in [(14.0f32, 0.5f32), (40.0, 0.3), (110.0, 0.2)].into_iter().enumerate() {
                let keep = kept(1.0 / freq, footprint);
                if keep > 0.0 {
                    let (f1, _) = worley3_on_shell(w[0] * freq, w[1] * freq, w[2] * freq, self.seed.wrapping_add(80 + k as u32), 1.0, 0.0);
                    cells += gain * keep * (0.55 - f1);
                }
                weight += gain;
            }
            x += 0.55 * cells / weight;
            let fine = fbm3_frac_full(w[0] * 30.0, w[1] * 30.0, w[2] * 30.0, octaves_for(0.033, footprint, 6.0), 6.0, self.seed.wrapping_add(74)) - 0.5;
            x += 0.12 * fine * kept(0.033, footprint);
        }
        // the deck's edge: sharp where the footprint allows, the body thicker where it piles up, thin veils past it
        let edge = 0.04 + 2.0 * footprint;
        let body = smoothstep(0.5, 0.5 + edge, x) * (0.7 + 0.3 * smoothstep(0.55, 0.8, x));
        let veil = 0.12 * smoothstep(0.46, 0.5, x);
        body.max(veil).clamp(0.0, 1.0)
    }
}
