//! The deep sky of space (plan hdri-space, `NightParams::space_nebula`): clouds of glowing gas and dark dust seen from
//! inside or nearby, and galaxies, each a function of the star-space direction, drawn in open space where the stars
//! draw. Written from the space lane's prototypes (nebula/neb.py: the whole sky, the emission cloud, the reflection
//! cloud, the pillars) and general techniques; the galaxies are new.
//!
//! **Light.** The clouds are light-years off: their own hot stars light them, never the scene's sun. Their emission
//! is four channels, as the gas shines: hydrogen (H), oxygen round a hot star (O), starlight scattered blue by dust (B)
//! and warm lit dust (L), each turned to colour by the palette (0 natural: hydrogen red-pink, oxygen teal, reflection
//! blue, lit dust yellow-orange; 1 sci-fi: blue-violet gas, magenta cores, teal patches, warm pink dust) at a level set
//! against the key: a shape of 1 is radiance SUN_IRRADIANCE x 2^(level_ev - 4.32), so at level 0 the clouds light a
//! surface 6 to 7 stops under the key.
//!
//! **Depth.** What a look meets lies in three layers, far to near (`Layers`): a back layer (a whole sky's far haze, an
//! emission cloud's gas, a pillar wall's glowing cavity, a reflection cloud), a middle one (a whole sky's gas round its
//! hot stars) and a front one (a whole sky's near dust, an emission cloud's lane, the pillars themselves). Each layer's
//! dust dims and reddens what lies behind it (EXTINCTION per channel over V, R_V 3.1): the galaxies and the farthest
//! stars behind all of it, the field's other stars between the layers (`compose`), so a star behind a lane shows dim
//! and red and one in front of it bright.
//!
//! **Band limit.** Every noise keeps the octaves the lookup's texel shows (`octaves_for`, on the scale of all of them,
//! `fbm3_frac_full`), the glitter fades out where its specks would fall between texels, and a galaxy smaller than a
//! few texels is drawn as its light's blob, so nothing sparkles from one width to the next.
//!
//! **Gas.** A whole sky's gas is a log-normal of a warped fbm heaped into torn Worley billows (bright crowns, dark
//! creases), its hot stars' light falling off as a sheet's, oxygen round them and a torn bright core; filaments are
//! ridges of a finer warp, in patches.
//!
//! **Cache.** A lookup as coarse as a preview's reads the clouds' gas and dust from cube levels kept across bakes
//! (`CloudCache`, on the giants' faces' `Cube`), so a preview rebaked while a slider drags pays a bilinear read; an
//! export works its clouds out at its own width. Embedded stars and galaxies are drawn at every lookup.
//!
//! **Galaxies** (`Galaxy`): spirals seen at every slant (a bright bulge, an exponential disc, two to four logarithmic
//! arms that wander, or many short flocculent pieces, hydrogen knots along their crests and dust lanes on their inner
//! edges; edge-on a thin bright disc split by
//! its dust lane), ellipticals (a smooth warm glow) and a few irregular ones (patchy blue clumps), from a few arc minutes
//! to a few degrees across, scattered by the seed with a few in pairs and groups, each its own. Each draws only within
//! its reach, found through a coarse table of the sphere's cells.

use makepad_draw::*;
use super::atmosphere::SUN_IRRADIANCE;
use super::noise::{fbm3_frac_full, hash01, hash_u32, octaves_for, warp3, worley3};
use super::bodies::Cube;
use super::studio::{kelvin_to_rgb, light_frame};
use super::{SpaceCloudParams, SpaceNebulaParams};
use crate::sky::luminance;
use std::f32::consts::{PI, TAU};
use std::sync::{Arc, Mutex};

/// What dust takes from light behind it per channel, over V (R_V 3.1, about 640, 550 and 450 nm).
const EXTINCTION: Vec3f = vec3f(0.78, 1.0, 1.30);
/// The palettes' H, O, B and L colours (luminance 1 once `new` scales them). Natural: hydrogen-alpha with beta
/// (red-pink), oxygen III (teal), reflection (blue), dust lit by a cool giant (yellow-orange). Sci-fi, measured from the
/// owner's map: the bulk gas blue-violet, the hot zones magenta, the scattered outskirts teal-cyan, lit dust warm pink.
const NATURAL: [Vec3f; 4] = [vec3f(1.0, 0.16, 0.30), vec3f(0.05, 0.9, 0.75), vec3f(0.25, 0.45, 1.0), vec3f(1.0, 0.62, 0.22)];
const SCIFI: [Vec3f; 4] = [vec3f(1.41, 0.67, 3.02), vec3f(2.64, 0.36, 2.48), vec3f(0.55, 0.97, 2.60), vec3f(2.2, 0.62, 1.5)];
/// A shape of 1 is SUN_IRRADIANCE x 2^(level - LEVEL_STOPS) (radiance 1 at level 0, about the owner's cores' median).
const LEVEL_STOPS: f32 = 4.32;
/// The whole sky's clouds at radius 30 are its prototype's at scale 1; its hot stars CORE_DEG degrees (and as much again
/// at most) in their light's reach at the prototype scene's scale (radius 19).
const SKY_RADIUS_UNIT: f32 = 30.0;
const CORE_DEG: f32 = 3.0;
/// The glitter: two sparse point fields on unequal grids (one grid's lattice shows as a moire), GLITTER_KEEP of their
/// cells holding a speck of a sharp core and edge; faded out as the lookup's texel nears the widest a speck may be
/// spread (its gather's reach).
const GLITTER_GRIDS: [f32; 2] = [150.0, 167.0];
const GLITTER_KEEP: f32 = 0.45;
const GLITTER_SIGMA: (f32, f32) = (0.012 * PI / 180.0, 0.03 * PI / 180.0);
/// Galaxies: their diameter GALAXY_DEG.0 x GALAXY_DEG.1^(u^1.6) degrees (most a fraction of a degree, one in ten past
/// two); the share of spirals and ellipticals (the rest irregular); the share that bring companions.
const GALAXY_DEG: (f32, f32) = (0.06, 70.0);
const SPIRAL_SHARE: f32 = 0.62;
const ELLIPTICAL_SHARE: f32 = 0.28;
const COMPANION_SHARE: f32 = 0.25;
/// A galaxy's light at the palette's unit: its disc's middle, its bulge's and its knots'.
const DISC_LIGHT: f32 = 1.5;
const BULGE_LIGHT: f32 = 6.0;
const KNOT_LIGHT: f32 = 4.0;
/// The coarse table the galaxies are found through: BINS x BINS cells on each face of a cube.
const BINS: usize = 8;
/// How far (sine², about 2.3 degrees) an embedded star's bloom is drawn.
const STAR_REACH2: f32 = 1.6e-3;
/// The clouds' cache: its levels' sides (a texel about 0.45 and 0.9 degrees at a face's middle), read by lookups at
/// least CACHE_TEXEL_MIN wide (a map up to about 1600 texels across: the previews; an export works its clouds out at
/// its own width), and how many caches no map holds are kept (about 30 MB each).
const CACHE_SIDES: [usize; 2] = [256, 128];
const CACHE_TEXEL_MIN: f32 = 0.0039;
const CACHE_KEEP: usize = 2;
/// A galaxy's knots: a grid KNOT_CELL radii wide in its disc's plane, KNOT_KEEP of its cells holding one.
const KNOT_CELL: f32 = 0.07;
const KNOT_KEEP: f32 = 0.6;

/// Which of a cloud's parts a lookup adds: its gas and dust (what the cache holds), its embedded stars (drawn sharp at
/// every lookup), or both.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Gas,
    Points,
    All,
}

/// Emission in the four channels H, O, B and L.
type Em = [f32; 4];

/// What the clouds hold along one look, far to near: each layer's emission (shape units), its dust's optical depth in
/// V and its embedded stars' light (radiance per unit level, already coloured).
#[derive(Clone, Copy, Debug, Default)]
struct Layers {
    back: Em,
    back_tau: f32,
    back_pts: Vec3f,
    mid: Em,
    mid_tau: f32,
    mid_pts: Vec3f,
    front: Em,
    front_tau: f32,
}

/// The layers' gas and dust as the cache keeps them: each layer's four emissions and its dust.
fn pack(l: &Layers) -> [f32; 15] {
    let mut c = [0.0; 15];
    c[0..4].copy_from_slice(&l.back);
    c[4] = l.back_tau;
    c[5..9].copy_from_slice(&l.mid);
    c[9] = l.mid_tau;
    c[10..14].copy_from_slice(&l.front);
    c[14] = l.front_tau;
    c
}

fn unpack(c: &[f32; 15]) -> Layers {
    let em = |i: usize| [c[i], c[i + 1], c[i + 2], c[i + 3]];
    Layers { back: em(0), back_tau: c[4], mid: em(5), mid_tau: c[9], front: em(10), front_tau: c[14], ..Layers::default() }
}

/// The clouds' gas and dust baked into cube levels for the coarse lookups (a preview's), as the giants' faces and the
/// night's nebula sprites are: each level's rows made on their first read on the bake's own workers and kept, so a
/// preview rebaked while a slider drags reads them back instead of working every noise out again. Each texel is the
/// clouds at its middle with the octaves its own width shows.
pub(super) struct CloudCache {
    levels: Vec<Cube<15>>,
}

impl std::fmt::Debug for CloudCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CloudCache").field("sides", &CACHE_SIDES).finish()
    }
}

/// What a cache is for: the clouds' settings and where the star sphere stood (its rows' bits).
type CacheKey = (Vec<SpaceCloudParams>, [u32; 9]);

/// The caches the maps share (the giants' faces' precedent): kept while a map holds them, and CACHE_KEEP more.
static CACHES: Mutex<Vec<(CacheKey, Arc<CloudCache>)>> = Mutex::new(Vec::new());

/// The cache for `key`, shared by every map that draws those clouds. Making one only allocates its empty rows; room is
/// made by dropping the oldest no map holds (never refusing a new one).
fn cache_for(key: CacheKey) -> Arc<CloudCache> {
    let mut kept = CACHES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, cache)) = kept.iter().find(|(k, _)| *k == key) {
        return cache.clone();
    }
    while kept.iter().filter(|(_, c)| Arc::strong_count(c) == 1).count() > CACHE_KEEP {
        if let Some(i) = kept.iter().position(|(_, c)| Arc::strong_count(c) == 1) {
            kept.remove(i);
        }
    }
    let cache = Arc::new(CloudCache { levels: CACHE_SIDES.iter().map(|&side| Cube::new(side)).collect() });
    kept.push((key, cache.clone()));
    cache
}

/// A cloud's frame in star space: its middle `c`, `e1` across and `e2` up (its roll turned in), its radius `r`
/// (radians) and its noise's offset.
#[derive(Clone, Copy, Debug)]
struct Frame {
    e1: Vec3f,
    e2: Vec3f,
    c: Vec3f,
    r: f32,
    off: Vec3f,
}

impl Frame {
    /// The azimuthal-equidistant (u, v) of `d` in radii (good to the antipode).
    fn local(&self, d: Vec3f) -> (f32, f32) {
        let (x, y, z) = (d.dot(self.e1), d.dot(self.e2), d.dot(self.c));
        let s = (x * x + y * y).sqrt();
        let k = s.atan2(z) / s.max(1.0e-7) / self.r;
        (x * k, y * k)
    }

    /// The direction at local (u, v).
    fn dir_of(&self, u: f32, v: f32) -> Vec3f {
        let th = (u * u + v * v).sqrt() * self.r;
        let a = v.atan2(u);
        (self.c * th.cos() + (self.e1 * a.cos() + self.e2 * a.sin()) * th.sin()).normalize()
    }

    /// The noise point of `d` at `freq` features a radius (the same at every size) and the texel in its units, read in
    /// the cloud's own frame: a cloud stands where its azimuth and elevation put it, so as the star sphere turns with the
    /// clock its insides stay its own instead of rolling with the stars behind it.
    fn noise(&self, d: Vec3f, freq: f32, texel: f32) -> (Vec3f, f32) {
        (vec3f(d.dot(self.e1), d.dot(self.e2), d.dot(self.c)) * (freq / self.r) + self.off, texel * freq / self.r)
    }
}

/// fbm3 of `oct` octaves at p, those finer than two of `tp` (the texel in p's units) left at their mean.
fn fbm(p: Vec3f, oct: f32, tp: f32, seed: u32) -> f32 {
    fbm3_frac_full(p.x, p.y, p.z, octaves_for(1.0, tp, oct), oct, seed)
}

/// noise.rs's warp3 on a Vec3f.
fn warp(p: Vec3f, amount: f32, oct: u32, seed: u32) -> Vec3f {
    let q = warp3([p.x, p.y, p.z], amount, oct, seed, 1.0);
    vec3f(q[0], q[1], q[2])
}

/// Thin bright lines along a field's middle: (1 - |2n - 1|)^sharp.
fn ridge(n: f32, sharp: f32) -> f32 {
    (1.0 - (2.0 * n - 1.0).abs()).max(0.0).powf(sharp)
}

/// A star's light on a sheet z0 in front of or behind it, at squared distance `dist2` on the sheet.
fn star_light(dist2: f32, z0: f32) -> f32 {
    z0 * z0 / (dist2 + z0 * z0)
}

/// A star's point and bloom as radiance per unit flux at squared angle `a2` (sin²) for a lookup `texel` wide: a Gaussian
/// of `sigma` and a Moffat halo of width `bloom` (beta 2.5: long soft wings, no disc edge once the core clips, no rays),
/// each widened by half the texel, its light kept, `share` in the halo.
fn soft_star(a2: f32, sigma: f32, bloom: f32, share: f32, texel: f32) -> f32 {
    const BETA: f32 = 2.5;
    let t2 = 0.25 * texel * texel;
    let s1 = sigma * sigma + t2;
    let al2 = bloom * bloom + t2;
    (1.0 - share) * (-0.5 * a2 / s1).exp() / (TAU * s1) + share * (BETA - 1.0) / (PI * al2) * (1.0 + a2 / al2).powf(-BETA)
}

/// The cube face of `u` and its two face coordinates in [-1, 1].
fn cube_face(u: Vec3f) -> (usize, f32, f32) {
    let (ax, ay, az) = (u.x.abs(), u.y.abs(), u.z.abs());
    if ax >= ay && ax >= az {
        (if u.x >= 0.0 { 0 } else { 1 }, u.y / ax, u.z / ax)
    } else if ay >= az {
        (if u.y >= 0.0 { 2 } else { 3 }, u.z / ay, u.x / ay)
    } else {
        (if u.z >= 0.0 { 4 } else { 5 }, u.x / az, u.y / az)
    }
}

/// The direction of face `f` at face coordinates (s, t): `cube_face`'s inverse.
fn face_dir(f: usize, s: f32, t: f32) -> Vec3f {
    let sign = if f % 2 == 0 { 1.0 } else { -1.0 };
    match f / 2 {
        0 => vec3f(sign, s, t),
        1 => vec3f(t, sign, s),
        _ => vec3f(s, t, sign),
    }
    .normalize()
}

/// The coarse table's cell of `u`.
fn bin_of(u: Vec3f) -> usize {
    let (f, s, t) = cube_face(u);
    let cell = |x: f32| (((x + 1.0) * 0.5 * BINS as f32) as usize).min(BINS - 1);
    (f * BINS + cell(s)) * BINS + cell(t)
}

/// A whole sky (the prototype's SkyNebula): far haze, gas lit by hot stars inside it, near dust.
#[derive(Clone, Debug)]
struct WholeSky {
    seed: u32,
    scale: f32,
    cover: f32,
    dust: f32,
    swirl: f32,
    glitter: f32,
    /// Its hot stars: direction, weight, the reach of their light (radians), the swirl round them (radians, signed).
    cores: Vec<(Vec3f, f32, f32, f32)>,
    core_flux: f32,
}

/// An emission cloud lit by its own hot star, with a dust lane in front (the prototype's EmissionCloud).
#[derive(Clone, Copy, Debug)]
struct Emission {
    f: Frame,
    seed: u32,
    star: (f32, f32),
    star_dir: Vec3f,
    star_flux: f32,
    lane: f32,
    lane_n: (f32, f32),
    lane_o: f32,
}

/// Blue dust round a few hot stars, striated along the frame's e1 (the prototype's ReflectionCloud).
#[derive(Clone, Debug)]
struct Reflection {
    f: Frame,
    seed: u32,
    stars: Vec<((f32, f32), f32, Vec3f)>,
    flux: f32,
    cloud_off: (f32, f32),
}

/// A dust wall eroded into pillars pointing at a hot star above it (the prototype's PillarWall).
#[derive(Clone, Debug)]
struct Pillars {
    f: Frame,
    seed: u32,
    star: (f32, f32),
    /// Each pillar: base (x, y), unit axis toward the star, height, width, bend.
    pillars: Vec<(f32, f32, f32, f32, f32, f32, f32)>,
}

#[derive(Clone, Debug)]
enum Cloud {
    Sky(WholeSky),
    Emission(Emission),
    Reflection(Reflection),
    Pillars(Pillars),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum GalaxyKind {
    Spiral,
    Elliptical,
    Irregular,
}

/// One galaxy in star space: its middle, its major and minor axes on the sky, its outer radius (radians), how its
/// disc is turned toward us (cos of the inclination), its arms and its light.
#[derive(Clone, Copy, Debug)]
struct Galaxy {
    kind: GalaxyKind,
    c: Vec3f,
    e1: Vec3f,
    e2: Vec3f,
    r: f32,
    cos_reach: f32,
    cos_i: f32,
    arms: f32,
    tan_pitch: f32,
    phase: f32,
    bulge_r: f32,
    bulge: f32,
    axis: f32,
    seed: u32,
    gain: f32,
    /// How far its arms wander (radians), how sharp they are, how far its disc's colour leans to the palette's blue.
    wobble: f32,
    arm_power: f32,
    tint: f32,
}

/// The space nebula of one map: its clouds in star space, its palette at its level, its galaxies and their table.
#[derive(Clone, Debug)]
pub(super) struct SpaceNebula {
    /// Each cloud and its brightness (its emission's gain; its embedded stars carry it already).
    clouds: Vec<(Cloud, f32)>,
    /// H, O, B and L at the level (radiance per unit shape).
    palette: [Vec3f; 4],
    /// The embedded stars' scale (the level).
    unit: f32,
    galaxies: Vec<Galaxy>,
    bins: Vec<Vec<u16>>,
    /// The clouds' cache for the coarse lookups; None without clouds.
    cache: Option<Arc<CloudCache>>,
    /// A galaxy's bulge, disc and knots, coloured at the palette.
    galaxy_colors: [Vec3f; 5],
}

impl SpaceNebula {
    /// The nebula of block `p` (as clamp() holds it), its clouds placed through `to_star` (the map's world to star
    /// space). Cheap: it lists the clouds' stars and the galaxies; nothing is baked.
    pub(super) fn new(p: &SpaceNebulaParams, to_star: &dyn Fn(Vec3f) -> Vec3f) -> SpaceNebula {
        let palette_mix = p.palette.clamp(0.0, 1.0);
        let unit = SUN_IRRADIANCE * 2.0f32.powf(p.level_ev - LEVEL_STOPS);
        let palette: [Vec3f; 4] = std::array::from_fn(|i| {
            let (n, s) = (NATURAL[i] / luminance(NATURAL[i]), SCIFI[i] / luminance(SCIFI[i]));
            (n + (s - n) * palette_mix) * unit
        });
        let clouds = p.clouds.iter().map(|c| (Cloud::new(c, to_star), c.brightness)).collect();
        // a galaxy's colours: natural, a warm bulge, a blue-white disc, pink-red knots, a warm elliptical; sci-fi, the
        // owner's: magenta-white cores, blue-violet arms, magenta knots
        let mix = |a: Vec3f, b: Vec3f| {
            let (a, b) = (a / luminance(a), b / luminance(b));
            a + (b - a) * palette_mix
        };
        let white = Vec3f::all(1.0);
        let galaxy_colors = [
            mix(kelvin_to_rgb(4800.0), white + (SCIFI[1] / luminance(SCIFI[1]) - white) * 0.45),
            mix(kelvin_to_rgb(8500.0) * 0.6 + NATURAL[2] / luminance(NATURAL[2]) * 0.4, SCIFI[0]),
            mix(NATURAL[0], SCIFI[1]),
            mix(kelvin_to_rgb(4300.0), white + (SCIFI[3] / luminance(SCIFI[3]) - white) * 0.3),
            mix(NATURAL[2], SCIFI[2]),
        ];
        let galaxies = galaxies(p.galaxies.round().max(0.0) as usize, p.seed);
        let mut bins = vec![Vec::new(); 6 * BINS * BINS];
        for (gi, g) in galaxies.iter().enumerate() {
            let reach = g.cos_reach.clamp(-1.0, 1.0).acos();
            for (bi, bin) in bins.iter_mut().enumerate() {
                let (f, cs, ct) = (bi / (BINS * BINS), (bi / BINS) % BINS, bi % BINS);
                let at = |x: usize| -1.0 + 2.0 * x as f32 / BINS as f32;
                let centre = face_dir(f, at(cs) + 1.0 / BINS as f32, at(ct) + 1.0 / BINS as f32);
                let spread = [(0, 0), (1, 0), (0, 1), (1, 1)]
                    .iter()
                    .map(|&(a, b)| face_dir(f, at(cs + a), at(ct + b)).dot(centre).clamp(-1.0, 1.0).acos())
                    .fold(0.0f32, f32::max);
                if g.c.dot(centre).clamp(-1.0, 1.0).acos() <= reach + spread + 1.0e-3 {
                    bin.push(gi as u16);
                }
            }
        }
        let rows = [to_star(vec3f(1.0, 0.0, 0.0)), to_star(vec3f(0.0, 1.0, 0.0)), to_star(vec3f(0.0, 0.0, 1.0))];
        let bits = std::array::from_fn(|i| [rows[i / 3].x, rows[i / 3].y, rows[i / 3].z][i % 3].to_bits());
        let cache = (!p.clouds.is_empty()).then(|| cache_for((p.clouds.clone(), bits)));
        SpaceNebula { clouds, palette, unit, galaxies, bins, galaxy_colors, cache }
    }

    /// The deep sky along star-space `s` for a lookup `texel` wide: the field's stars `groups`, far to near (the first
    /// behind every cloud, then between the back and middle layers, between the middle and front, and in front), the
    /// galaxies behind all, dimmed by `through` as the farthest stars are (the band's rifts, the night's dusts), each
    /// layer's light over what lies behind it, dimmed by its dust per channel.
    pub(super) fn compose(&self, s: Vec3f, texel: f32, groups: [Vec3f; 4], through_far: Vec3f) -> Vec3f {
        let l = self.layers(s, texel);
        let rgb = |e: &Em| self.palette[0] * e[0] + self.palette[1] * e[1] + self.palette[2] * e[2] + self.palette[3] * e[3];
        let through = |tau: f32| {
            if tau > 0.0 {
                vec3f((-tau * EXTINCTION.x).exp(), (-tau * EXTINCTION.y).exp(), (-tau * EXTINCTION.z).exp())
            } else {
                Vec3f::all(1.0)
            }
        };
        let mut c = groups[0] + self.galaxies_at(s, texel) * through_far;
        c = c * through(l.back_tau) + rgb(&l.back) + l.back_pts * self.unit;
        c += groups[1];
        c = c * through(l.mid_tau) + rgb(&l.mid) + l.mid_pts * self.unit;
        c += groups[2];
        c = c * through(l.front_tau) + rgb(&l.front);
        c + groups[3]
    }

    /// Every cloud's layers along `s` for a lookup `texel` wide, summed into the three (a cloud's dust over another's
    /// in the same layer adds): a lookup as coarse as the cache's levels reads its gas and dust from them (`CloudCache`)
    /// and draws the embedded stars itself; a finer one works everything out.
    fn layers(&self, s: Vec3f, texel: f32) -> Layers {
        let cached = match &self.cache {
            Some(cache) if texel >= CACHE_TEXEL_MIN => {
                let level = if texel >= 2.0 / CACHE_SIDES[1] as f32 { 1 } else { 0 };
                let arc = 2.0 / CACHE_SIDES[level] as f32;
                let c = cache.levels[level].sample(s, &|f, x, y| {
                    let cube = &cache.levels[level];
                    pack(&self.sum(cube.texel_dir(f, x as f32, y as f32), arc, Part::Gas))
                });
                Some(unpack(&c))
            }
            _ => None,
        };
        match cached {
            Some(mut l) => {
                let pts = self.sum(s, texel, Part::Points);
                l.back_pts = pts.back_pts;
                l.mid_pts = pts.mid_pts;
                l
            }
            None => self.sum(s, texel, Part::All),
        }
    }

    /// The clouds' `part` along `s`, summed into the three layers.
    fn sum(&self, s: Vec3f, texel: f32, part: Part) -> Layers {
        let mut l = Layers::default();
        for (cloud, gain) in &self.clouds {
            let mut one = Layers::default();
            match cloud {
                Cloud::Sky(c) => c.add(s, texel, &mut one, part),
                Cloud::Emission(c) => c.add(s, texel, &mut one, part),
                Cloud::Reflection(c) => c.add(s, texel, &mut one, part),
                Cloud::Pillars(c) => c.add(s, texel, &mut one, part),
            }
            for i in 0..4 {
                l.back[i] += one.back[i] * gain;
                l.mid[i] += one.mid[i] * gain;
                l.front[i] += one.front[i] * gain;
            }
            l.back_tau += one.back_tau;
            l.mid_tau += one.mid_tau;
            l.front_tau += one.front_tau;
            l.back_pts += one.back_pts;
            l.mid_pts += one.mid_pts;
        }
        l
    }

    /// The galaxies' light along `s` (radiance), those whose reach holds it.
    fn galaxies_at(&self, s: Vec3f, texel: f32) -> Vec3f {
        let mut sum = Vec3f::default();
        for &gi in &self.bins[bin_of(s)] {
            let g = &self.galaxies[gi as usize];
            if s.dot(g.c) > g.cos_reach {
                sum += g.light(s, texel, &self.galaxy_colors) * self.unit;
            }
        }
        sum
    }
}

impl Cloud {
    fn new(c: &SpaceCloudParams, to_star: &dyn Fn(Vec3f) -> Vec3f) -> Cloud {
        let lf = light_frame(c.azimuth_deg, c.elevation_deg, c.roll_deg);
        let seed = c.seed;
        let off = vec3f(hash01(seed as i32, 0, 0, 0x6e65_62), hash01(seed as i32, 1, 0, 0x6e65_62), hash01(seed as i32, 2, 0, 0x6e65_62)) * 97.0;
        let f = Frame { e1: to_star(lf.right), e2: to_star(lf.up), c: to_star(lf.center), r: c.radius_deg.to_radians(), off };
        let b = c.brightness;
        let h = |k: i32, salt: u32| hash01(seed as i32, k, salt as i32, 0x5350_4e42);
        match c.kind.as_str() {
            "emission" => {
                let star = (0.35 * (2.0 * h(0, 1) - 1.0), 0.35 * (2.0 * h(1, 1) - 1.0));
                let a = PI * h(2, 1);
                Cloud::Emission(Emission {
                    f,
                    seed: hash_u32(seed.wrapping_mul(7919)),
                    star,
                    star_dir: f.dir_of(star.0, star.1),
                    star_flux: 0.02 * (c.radius_deg / 35.0).powi(2) * b,
                    lane: c.dust,
                    lane_n: (a.cos(), a.sin()),
                    lane_o: 0.25 * (2.0 * h(3, 1) - 1.0),
                })
            }
            "reflection" => {
                let n = c.stars.round().clamp(1.0, 8.0) as usize;
                let stars = (0..n)
                    .map(|k| {
                        let (uv, w) = if k == 0 {
                            ((0.0, 0.0), 1.0)
                        } else {
                            let (a, rr) = (TAU * h(3 * k as i32, 2), 0.45 * h(3 * k as i32 + 1, 2).sqrt());
                            ((rr * a.cos(), rr * a.sin()), 0.15 + 0.35 * h(3 * k as i32 + 2, 2))
                        };
                        (uv, w, f.dir_of(uv.0, uv.1))
                    })
                    .collect();
                Cloud::Reflection(Reflection {
                    f,
                    seed: hash_u32(seed.wrapping_mul(7919).wrapping_add(17)),
                    stars,
                    flux: 0.004 * (c.radius_deg / 14.0).powi(2) * b,
                    cloud_off: (0.2 * (2.0 * h(40, 2) - 1.0), 0.2 * (2.0 * h(41, 2) - 1.0)),
                })
            }
            "pillars" => {
                let n = c.stars.round().clamp(1.0, 6.0) as usize;
                let star = (0.1, 1.5);
                let base = -0.25;
                let pillars = (0..n)
                    .map(|k| {
                        let k4 = 4 * k as i32;
                        let uk = -0.7 + 1.4 * (k as f32 + 0.2 + 0.6 * h(k4, 3)) / n as f32;
                        let height = 0.35 + 0.55 * h(k4 + 1, 3);
                        let w = 0.05 + 0.07 * h(k4 + 2, 3);
                        let (bx, by) = (uk, base - 0.05);
                        let (ax, ay) = (star.0 - bx, star.1 - by);
                        let len = (ax * ax + ay * ay).sqrt();
                        (bx, by, ax / len, ay / len, height, w, 0.25 * (h(k4 + 3, 3) - 0.5) * height)
                    })
                    .collect();
                Cloud::Pillars(Pillars { f, seed: hash_u32(seed.wrapping_mul(7919).wrapping_add(33)), star, pillars })
            }
            _ => {
                let n = c.stars.round().max(0.0) as usize;
                let scale = SKY_RADIUS_UNIT / c.radius_deg;
                let core_deg = CORE_DEG * c.radius_deg / 19.0;
                let hs = |k: usize, a: i32| hash01(seed as i32, k as i32, a, 0x636f);
                let turn = TAU * hs(0, 9);
                let cores = (0..n)
                    .map(|k| {
                        // a Fibonacci sphere turned by the seed, each core jittered off its place so they are not evenly
                        // spread
                        let z = 1.0 - (2.0 * k as f32 + 1.0) / n as f32;
                        let a = k as f32 * 2.399_963 + turn;
                        let rr = (1.0 - z * z).max(0.0).sqrt();
                        let fib = vec3f(rr * a.cos(), z, rr * a.sin());
                        let dir = (fib + vec3f(hs(k, 0) - 0.5, hs(k, 1) - 0.5, hs(k, 2) - 0.5) * 0.9).normalize();
                        let w = 0.3 + 0.7 * hs(k, 4) * hs(k, 4);
                        let z0 = (core_deg * (1.0 + hs(k, 5))).to_radians();
                        // each its own curl, none for 40 % of them: not every knot is a swirl
                        let sign = if hs(k, 6) < 0.5 { -1.0 } else { 1.0 };
                        let amount = ((hs(k, 7) - 0.4) / 0.6).max(0.0);
                        (dir, w, z0, sign * c.swirl * amount)
                    })
                    .collect();
                Cloud::Sky(WholeSky {
                    seed: hash_u32(seed.wrapping_mul(7919).wrapping_add(91)),
                    scale,
                    cover: c.cover,
                    dust: c.dust,
                    swirl: c.swirl,
                    glitter: c.glitter,
                    cores,
                    core_flux: 0.002 * b,
                })
            }
        }
    }
}

impl WholeSky {
    fn add(&self, s: Vec3f, texel: f32, l: &mut Layers, part: Part) {
        let seed = self.seed;
        let sd = |k: u32| seed.wrapping_add(k);
        // (a core's bloom past STAR_REACH2 is under a thousandth of its peak's: left out)
        let star = |a2: f32| if a2 < STAR_REACH2 { kelvin_to_rgb(20000.0) * (self.core_flux * soft_star(a2, 0.025f32.to_radians(), 0.25f32.to_radians(), 0.35, texel)) } else { Vec3f::default() };
        if part == Part::Points {
            for &(dir, w, _, _) in &self.cores {
                l.mid_pts += star((2.0 * (1.0 - s.dot(dir))).max(0.0)) * w;
            }
            return;
        }
        // the swirl: round each core the direction turns about the core's axis, wound more inside than out
        let mut d = s;
        if self.swirl > 0.0 {
            for &(dir, _, z0, curl) in &self.cores {
                if curl == 0.0 {
                    continue;
                }
                let c = d.dot(dir);
                let a = (2.0 * (1.0 - c)).max(0.0).sqrt();
                let reach = 3.0 * z0;
                if a >= reach {
                    continue;
                }
                let th = curl * (1.0 - a / reach).powi(2);
                let (st, ct) = th.sin_cos();
                d = d * ct + Vec3f::cross(dir, d) * st + dir * (c * (1.0 - ct));
            }
        }
        let t = texel;
        let p = d + Vec3f::all(3.7);
        // far haze
        let qf = warp(p * 1.2, 0.35, 3, sd(0));
        let hz = fbm(qf, 7.0, t * 1.2, sd(1));
        let hz2 = fbm(qf * 1.7, 3.0, t * 2.0, sd(2));
        let haze = 0.25 * (6.0 * (hz - 0.58)).exp();
        l.back[2] += 0.020 * haze * (0.5 + hz2);
        l.back[1] += 0.012 * haze * smoothstep(0.45, 0.7, hz2);
        l.back[0] += 0.006 * haze * smoothstep(0.55, 0.75, fbm(p * 1.6, 3.0, t * 1.6, sd(3)));
        // the middle gas: where the regional field passes the cover's threshold, lit by the cores
        let k = self.scale;
        let region = fbm(warp(p * (1.4 * k), 0.3, 2, sd(4)), 4.0, t * 1.4 * k, sd(5));
        let thr = 0.62 - 0.24 * self.cover;
        let zone = smoothstep(thr - 0.06, thr + 0.1, region);
        let tzone_region = smoothstep(thr - 0.2, thr, region);
        let (mut light, mut oxy, mut core) = (0.0f32, 0.0f32, 0.0f32);
        for &(dir, w, z0, _) in &self.cores {
            let a2 = (2.0 * (1.0 - s.dot(dir))).max(0.0);
            let lk = w * star_light(a2, z0);
            light += lk;
            oxy += lk * (-a2 / (0.35 * z0).powi(2)).exp();
            core += w * (-a2 / (0.25 * z0).powi(2)).exp();
            if part == Part::All {
                l.mid_pts += star(a2) * w;
            }
        }
        let oxy = (oxy / light.max(1.0e-6)).clamp(0.0, 1.0);
        if zone > 0.0 || tzone_region > 0.0 {
            let q = warp(p * (3.0 * k), 0.35, 3, sd(6));
            let q2 = warp(q * 2.3, 0.22, 2, sd(7));
            let tq = t * 3.0 * k;
            let body = fbm(q, 8.0, tq, sd(8));
            let fine = fbm(q2 * 3.0, 8.0, tq * 6.9, sd(9));
            // billows: the gas heaped in torn cells (bright crowns, dark creases between), two scales of Worley cells
            // read on the warped point, faded out as a cell nears two texels
            let billow = {
                let one = |f: f32, seed: u32| {
                    let shown = smoothstep(2.0, 4.0, 1.0 / (tq * f).max(1.0e-6));
                    1.0 - shown * worley3(q.x * f, q.y * f, q.z * f, seed)
                };
                let b = 0.65 * one(5.0, sd(20)) + 0.35 * one(11.0, sd(21));
                0.25 + 1.6 * b * b
            };
            let mut mid = [0.0f32; 4];
            if zone > 0.0 {
                let gas = (14.0 * (body - 0.62) + 5.0 * (fine - 0.5)).exp() * zone * billow;
                let fil = ridge(fbm(q2, 8.0, tq * 2.3, sd(10)), 8.0 + 30.0 * fbm(p * 4.0, 2.0, t * 4.0, sd(11)))
                    * zone
                    * smoothstep(0.5, 0.7, fbm(p * 2.5, 3.0, t * 2.5, sd(12)))
                    * (0.2 + 1.6 * fbm(q * 4.0, 3.0, tq * 4.0, sd(13)).powi(2));
                let lit_gas = (0.08 + light) * (gas + 0.8 * fil);
                mid[0] = 0.3 * lit_gas * (1.0 - 0.6 * oxy);
                mid[1] = 0.3 * lit_gas * 0.9 * oxy + 3.0 * core * (10.0 * (body - 0.55) + 5.0 * (fine - 0.5)).exp() * zone * billow;
                l.mid_tau += 1.2 * smoothstep(0.6, 0.8, fbm(q * 1.7, 7.0, tq * 1.7, sd(14))) * zone;
            }
            // the scattered light, in dusty patches of their own (teal in the sci-fi look, blue in the natural one)
            let tzone = smoothstep(0.55, 0.7, fbm(warp(p * (2.0 * k), 0.3, 2, sd(18)), 4.0, t * 2.0 * k, sd(19))) * tzone_region;
            mid[2] = (0.015 * zone + 0.25 * tzone) * (6.0 * (body - 0.5) + 2.0 * (fine - 0.5)).exp() * (0.3 + light) * billow;
            // the glitter: the glow gathered into specks, its light kept on the mean
            if self.glitter > 0.0 {
                let g = glitter(s, texel, seed);
                let (amount, specks) = (self.glitter * g.1, g.0);
                for m in mid.iter_mut() {
                    *m *= 1.0 - amount + amount * specks;
                }
            }
            for i in 0..4 {
                l.mid[i] += mid[i];
            }
        }
        // the near dust, its thin edges lit from behind by the gas
        let dregion = smoothstep(0.45, 0.65, fbm(p * 1.1, 3.0, t * 1.1, sd(17)) + 0.25 * (self.dust - 0.5));
        if dregion > 0.0 && self.dust > 0.0 {
            let qd = warp(p * 2.2, 0.4, 3, sd(15));
            let dn = fbm(qd, 8.0, t * 2.2, sd(16));
            let tau = self.dust * 6.0 * (8.0 * (dn - 0.6)).exp() * dregion;
            let tau = tau * smoothstep(0.03, 0.3, tau);
            l.front_tau += tau;
            l.front[3] += 0.08 * (0.08 + light) * tau * (-tau).exp() * dregion;
        }
    }
}

/// The glitter's specks along `s` for a lookup `texel` wide, on the mean 1, and how much of the glitter the texel
/// shows (1 while a speck stays within a texel's reach, fading to 0 as the texel passes twice the widest spread).
fn glitter(s: Vec3f, texel: f32, seed: u32) -> (f32, f32) {
    let mut sum = 0.0;
    let mut shown = 1.0f32;
    for (k, &grid) in GLITTER_GRIDS.iter().enumerate() {
        let most = 0.5 / (3.0 * grid);
        shown = shown.min(1.0 - smoothstep(1.0, 2.0, texel / (2.0 * most)));
        let spread = 0.25 * texel * texel;
        let widen = |sigma: f32| (sigma * sigma + spread).sqrt().min(most);
        let (core, edge) = (widen(GLITTER_SIGMA.0), widen(GLITTER_SIGMA.1));
        let reach2 = 9.0 * edge * edge;
        let gauss = |d2: f32, sigma: f32| {
            let x = d2 / (2.0 * sigma * sigma);
            if x >= 4.5 { 0.0 } else { ((-x).exp() - 0.011_108_997) / (TAU * sigma * sigma * 0.938_900_5) }
        };
        let gseed = hash_u32(seed ^ (0x474c_0000 + k as u32));
        let base = [(s.x * grid).floor() as i32, (s.y * grid).floor() as i32, (s.z * grid).floor() as i32];
        let mut field = 0.0;
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let c = [base[0] + dx, base[1] + dy, base[2] + dz];
                    let hash = |stream: i32| hash01(c[0], c[1], c[2], gseed.wrapping_add(stream as u32));
                    if hash(0) >= GLITTER_KEEP {
                        continue;
                    }
                    let q = vec3f(c[0] as f32 + hash(1), c[1] as f32 + hash(2), c[2] as f32 + hash(3));
                    let r = q.length();
                    if !((r - grid).abs() <= 0.5) {
                        continue;
                    }
                    let d2 = Vec3f::cross(s, q / r).length_squared();
                    if d2 < reach2 {
                        // (each speck its own light, h^-0.7 of the faintest, on the mean 1)
                        field += (0.9 * gauss(d2, core) + 0.1 * gauss(d2, edge)) * 0.3 * hash(4).max(0.01).powf(-0.7);
                    }
                }
            }
        }
        sum += field / (GLITTER_KEEP * grid * grid);
    }
    (0.5 * sum, shown.max(0.0))
}

impl Emission {
    fn add(&self, s: Vec3f, texel: f32, l: &mut Layers, part: Part) {
        let (u, v) = self.f.local(s);
        let r = (u * u + v * v).sqrt();
        let seed = self.seed;
        let sd = |k: u32| seed.wrapping_add(k);
        if r < 1.25 && part != Part::Points {
            let (p, t) = self.f.noise(s, 1.6, texel);
            let q = warp(p, 0.35, 3, sd(0));
            let q2 = warp(q * 2.3, 0.22, 2, sd(1));
            let rag = fbm(p * 0.6, 2.0, t * 0.6, sd(3));
            let m = 1.0 - smoothstep(0.3, 1.0, (u * u * 0.6 + v * v).sqrt() * (0.7 + 0.6 * rag));
            let body = fbm(q, 6.0, t, sd(2));
            let fine = fbm(q2 * 3.0, 4.0, t * 6.9, sd(12));
            let gas = (14.0 * (body - 0.62) + 4.0 * (fine - 0.5) + 4.0 * (m - 1.0)).exp() * smoothstep(0.0, 0.15, m);
            let region = smoothstep(0.45, 0.7, fbm(p * 0.8, 3.0, t * 0.8, sd(8)));
            let fil = if region > 0.0 {
                ridge(fbm(q2, 7.0, t * 2.3, sd(4)), 8.0 + 30.0 * fbm(p * 1.5, 2.0, t * 1.5, sd(11)))
                    * region
                    * smoothstep(0.05, 0.5, m)
                    * (0.2 + 1.6 * fbm(q * 4.0, 3.0, t * 4.0, sd(9)).powi(2))
            } else {
                0.0
            };
            let (su, sv) = self.star;
            let dist2 = (u - su).powi(2) + (v - sv).powi(2);
            let light = star_light(dist2, 0.3);
            let oxy = (-dist2 / 0.06).exp();
            let h = light * (gas + 1.2 * fil);
            let haze = (3.0 * (body - 0.5)).exp() * m * m * 0.12 * (1.0 - light);
            l.back[0] += h * (1.0 - 0.6 * oxy);
            l.back[1] += h * 1.2 * oxy;
            l.back[2] += haze;
            l.back_tau += 1.5 * smoothstep(0.58, 0.75, fbm(q * 1.7, 5.0, t * 1.7, sd(7))) * m;
            // the lane in front: a curved band across the cloud, its edges ragged by a fine warped field
            if self.lane > 0.0 {
                let (ln, lo) = (self.lane_n, self.lane_o);
                let tt = (u * ln.0 + v * ln.1 - lo) + 0.35 * (fbm(p * 0.9, 3.0, t * 0.9, sd(5)) - 0.5);
                let prof = (-(tt / 0.25).powi(2)).exp();
                if prof > 1.0e-3 {
                    let det = fbm(warp(q * 1.3, 0.15, 2, sd(10)), 6.0, t * 1.3, sd(6));
                    let ends = 1.0 - smoothstep(0.7, 1.2, r);
                    let tau = self.lane * 10.0 * prof * prof * (9.0 * (det - 0.5)).exp() * ends;
                    let tau = tau * smoothstep(0.03, 0.3, tau);
                    l.front_tau += tau;
                    let smooth = light * (4.0 * (m - 1.0)).exp();
                    l.front[3] += 0.25 * smooth * tau * (-tau).exp();
                }
            }
        }
        // the hot star itself, in the cloud (behind the lane)
        let a2 = (2.0 * (1.0 - s.dot(self.star_dir))).max(0.0);
        if a2 < STAR_REACH2 && part != Part::Gas {
            l.back_pts += kelvin_to_rgb(25000.0) * (self.star_flux * soft_star(a2, 0.03f32.to_radians(), 0.25f32.to_radians(), 0.25, texel));
        }
    }
}

impl Reflection {
    fn add(&self, s: Vec3f, texel: f32, l: &mut Layers, part: Part) {
        let (u, v) = self.f.local(s);
        let r = (u * u + v * v).sqrt();
        let seed = self.seed;
        let sd = |k: u32| seed.wrapping_add(k);
        if r < 1.3 && part != Part::Points {
            let (p, t) = self.f.noise(s, 1.8, texel);
            // striations: the noise stretched four times along e1, curved by a warp before and after the stretch
            let a = self.f.e1;
            let ps = p - a * (0.75 * p.dot(a));
            let q = warp(warp(p, 0.3, 2, sd(5)) - p + ps, 0.12, 3, sd(0));
            let body = fbm(q, 6.0, t, sd(2));
            let fine = fbm(q * 4.0, 4.0, t * 4.0, sd(3));
            let region = fbm(p * 0.9, 3.0, t * 0.9, sd(6));
            let (cu, cv) = (u - self.cloud_off.0, v - self.cloud_off.1);
            let rag = fbm(p * 0.7, 2.0, t * 0.7, sd(4));
            let m = 1.0 - smoothstep(0.1, 1.0, (cu * cu + cv * cv).sqrt() * (0.6 + 0.8 * rag));
            let rho = (12.0 * (body - 0.55) + 3.5 * (fine - 0.5) + 6.0 * (region - 0.5) + 3.0 * (m - 1.0)).exp() * smoothstep(0.0, 0.2, m);
            let light: f32 = self.stars.iter().map(|&((su, sv), w, _)| w * star_light((u - su).powi(2) + (v - sv).powi(2), 0.12)).sum();
            let tau = 0.8 * rho;
            let scat = light * (1.0 - (-tau).exp());
            let pale = 1.0 - (-0.7 * tau).exp();
            l.back[2] += 0.3 * scat * (1.0 - 0.6 * pale);
            l.back[3] += 0.08 * scat * pale;
            l.back_tau += tau;
        }
        for &(_, w, dir) in &self.stars {
            let a2 = (2.0 * (1.0 - s.dot(dir))).max(0.0);
            if a2 < STAR_REACH2 && part != Part::Gas {
                l.back_pts += kelvin_to_rgb(14000.0) * (self.flux * w * soft_star(a2, 0.025f32.to_radians(), 0.2f32.to_radians(), 0.3, texel));
            }
        }
    }
}

/// A smooth maximum (polynomial) over a blend `k` wide.
fn smax(a: f32, b: f32, k: f32) -> f32 {
    let h = (0.5 + 0.5 * (b - a) / k).clamp(0.0, 1.0);
    a + (b - a) * h + k * h * (1.0 - h)
}

impl Pillars {
    /// The signed width of dust at local (u, v) (radii, > 0 inside): the wall's lumpy top and the pillars (each bent,
    /// its width swelling along it, a lumpy head), joined smoothly and eroded at a pillar's width and finer.
    fn field(&self, u: f32, v: f32, d: Vec3f, texel: f32) -> f32 {
        let sd = |k: u32| self.seed.wrapping_add(k);
        let (p, t) = self.f.noise(d, 2.0, texel);
        let q = warp(p, 0.35, 3, sd(0));
        let n = fbm(q, 6.0, t, sd(2)) - 0.5;
        let fine = fbm(q * 5.0, 4.0, t * 5.0, sd(3)) - 0.5;
        let low = fbm(p * 0.6, 3.0, t * 0.6, sd(4)) - 0.5;
        let mut f = -0.25 + 0.2 * u + low + 0.6 * n - v;
        for (k, &(bx, by, ax, ay, height, w, bend_k)) in self.pillars.iter().enumerate() {
            let (x, y) = (u - bx, v - by);
            let along = x * ax + y * ay;
            let tt = (along / height).clamp(0.0, 1.0);
            let bend = bend_k * tt * tt;
            let side = (x * ay - y * ax - bend).abs();
            let swell = fbm3_frac_full(along * 8.0 / height, 13.0 * k as f32, 0.0, 3.0, 3.0, sd(20 + k as u32));
            let width = w * (1.15 - 0.55 * tt) * (0.6 + 0.8 * swell);
            let col = if (0.0..=height).contains(&along) { width - side } else { -((along - 0.5 * height).abs() - 0.5 * height).max(0.0) - side };
            let (hx, hy) = (x - ax * height - bend * ay, y - ay * height + bend * ax);
            let head = 0.8 * w - (hx * hx + hy * hy).sqrt();
            f = smax(f, smax(col, head, 0.04), 0.08);
        }
        f + 0.07 * n + 0.025 * fine
    }

    fn add(&self, s: Vec3f, texel: f32, l: &mut Layers, part: Part) {
        let (u, v) = self.f.local(s);
        let r = (u * u + v * v).sqrt();
        if !(r < 1.3) || part == Part::Points {
            return;
        }
        let sd = |k: u32| self.seed.wrapping_add(k);
        let f = self.field(u, v, s, texel);
        let (su, sv) = self.star;
        let (dx, dy) = (su - u, sv - v);
        let dist = (dx * dx + dy * dy).sqrt();
        let (tx, ty) = (dx / dist.max(1.0e-4), dy / dist.max(1.0e-4));
        // steps toward the star: the first decides the lit edge, the farther ones the shadow
        let at = |step: f32| {
            let st = step.min(dist);
            let (uu, vv) = (u + tx * st, v + ty * st);
            self.field(uu, vv, self.f.dir_of(uu, vv), texel)
        };
        let f1 = at(0.025);
        let shadow = [0.08, 0.18, 0.35].iter().fold(0.0f32, |m, &st| m.max(smoothstep(-0.005, 0.02, at(st))));
        let lit = 1.0 - shadow;
        let light = star_light(dist * dist, 0.6);
        let (p, t) = self.f.noise(s, 2.0, texel);
        let g = fbm(warp(p * 1.5, 0.3, 2, sd(7)), 6.0, t * 1.5, sd(8));
        let fine = fbm(p * 9.0, 4.0, t * 9.0, sd(9));
        // the cavity's glow: brightest just off the dust's surface, patchy, darker in the shadows, on behind the wall
        let near_surface = (-(-f).max(0.0) / 0.05).exp();
        let glow = light * (0.3 + 0.5 * near_surface) * (4.0 * (g - 0.5) + 2.0 * (fine - 0.5)).exp() * (0.3 + 0.7 * lit) * (1.0 - smoothstep(0.9, 1.3, r));
        let oxy = smoothstep(0.5, 1.4, v) * (-dist * dist / 0.8).exp();
        l.back[0] += 0.35 * glow * (1.0 - 0.7 * oxy);
        l.back[1] += 0.45 * glow * oxy;
        // the dust: its depth varies, a crisp edge
        let thick = (4.0 * (fbm(p * 3.0, 4.0, t * 3.0, sd(10)) - 0.5)).exp();
        let dens = smoothstep(-0.015, 0.012, f) * (0.4 + 3.0 * smoothstep(0.0, 0.15, f) * thick);
        l.front_tau += 2.0 * dens * (1.0 - smoothstep(0.95, 1.3, r));
        // the rim: the dust's skin, only where the surface squarely faces the star and is lit, broken along it
        let faces = smoothstep(0.004, 0.03, f - f1);
        let w_rim = 0.002 + 0.004 * (fine + 0.5);
        let skin = if f > 0.0 { (-f / w_rim).exp() } else { (f.max(-1.0) / (0.3 * w_rim)).exp() };
        l.front[0] += skin * faces * lit * light * (2.0 * fine).exp();
        // the lit face's warm skin, and the near side's faint glow from the cavity's light round it
        l.front[3] += 0.1 * light * lit * smoothstep(0.0, 0.02, f) * (-f / 0.04).exp() * (3.0 * fine).exp()
            + 0.012 * light * smoothstep(0.0, 0.05, f) * (1.5 * (g - 0.5)).exp();
    }
}

/// `n` galaxies of `seed`: uniform on the sphere, a quarter of them bringing one to three companions within a few of
/// their radii; each its kind, size, slant, turn, arms and light from its hashes.
fn galaxies(n: usize, seed: u32) -> Vec<Galaxy> {
    let mut out: Vec<Galaxy> = Vec::with_capacity(n);
    let mut i = 0i32;
    while out.len() < n {
        let h = |k: i32| hash01(i, k, 0, seed ^ 0x4741_4c58);
        let companion = !out.is_empty() && h(0) < COMPANION_SHARE;
        let c = if companion {
            // near the last lone galaxy: within six of its radii, at least two off
            let host = out[out.len() - 1];
            let (a, dist) = (TAU * h(1), host.r * (2.0 + 4.0 * h(2)));
            (host.c + (host.e1 * a.cos() + host.e2 * a.sin()) * dist).normalize()
        } else {
            let z = 2.0 * h(1) - 1.0;
            let a = TAU * h(2);
            let rr = (1.0 - z * z).max(0.0).sqrt();
            vec3f(rr * a.cos(), z, rr * a.sin())
        };
        let u = h(3);
        let size = if companion { 0.6 * GALAXY_DEG.0 * GALAXY_DEG.1.powf(u.powf(2.2)) } else { GALAXY_DEG.0 * GALAXY_DEG.1.powf(u.powf(1.6)) };
        let r = (0.5 * size).to_radians();
        let k = h(4);
        // the large ones are mostly spirals
        let spiral = SPIRAL_SHARE + 0.3 * u * u;
        let kind = if k < spiral { GalaxyKind::Spiral } else if k < spiral + ELLIPTICAL_SHARE * (1.0 - u * u) { GalaxyKind::Elliptical } else { GalaxyKind::Irregular };
        // the major axis turned by the seed about the middle
        let any = if c.y.abs() < 0.9 { vec3f(0.0, 1.0, 0.0) } else { vec3f(1.0, 0.0, 0.0) };
        let x0 = Vec3f::cross(any, c).normalize();
        let y0 = Vec3f::cross(c, x0);
        let turn = TAU * h(5);
        let e1 = x0 * turn.cos() + y0 * turn.sin();
        let e2 = Vec3f::cross(c, e1);
        out.push(Galaxy {
            kind,
            c,
            e1,
            e2,
            r,
            cos_reach: (1.6 * r).min(PI).cos(),
            // random orientations: the cosine of the slant uniform
            cos_i: h(6),
            // grand-design spirals of two to four arms, and flocculent ones: many short wandering arm pieces
            arms: if h(7) < 0.45 { 2.0 } else if h(7) < 0.65 { 3.0 } else if h(7) < 0.75 { 4.0 } else { 7.0 },
            wobble: if h(7) < 0.75 { 1.0 + 1.5 * h(14) } else { 4.0 },
            arm_power: 2.0 + 3.0 * h(15),
            tint: h(16),
            tan_pitch: (10.0 + 20.0 * h(8)).to_radians().tan(),
            phase: TAU * h(9),
            bulge_r: 0.05 + 0.07 * h(10),
            bulge: 0.3 + 1.2 * h(11) * h(11),
            axis: 0.45 + 0.55 * h(12),
            seed: hash_u32(seed ^ (i as u32).wrapping_mul(0x9e37_79b9)),
            gain: 0.6 + 0.8 * h(13),
        });
        i += 1;
    }
    out
}

impl Galaxy {
    /// Its light along `s` (shape units, coloured by `colors`: bulge, disc, knots, elliptical) for a lookup `texel`
    /// wide: its detailed face where it spans several texels, its light's blob where it spans fewer, blended between.
    fn light(&self, s: Vec3f, texel: f32, colors: &[Vec3f; 5]) -> Vec3f {
        // on the sky in its radii: a along the major axis, b along the minor
        let (a, b) = (s.dot(self.e1) / self.r, s.dot(self.e2) / self.r);
        let tr = texel / self.r;
        let detail = smoothstep(2.0, 6.0, 1.0 / tr.max(1.0e-6));
        let mut c = Vec3f::default();
        if detail > 0.0 {
            c += self.face(a, b, tr, colors) * detail;
        }
        if detail < 1.0 {
            // the blob: its light gathered into a Gaussian as wide as the galaxy's light and the texel together
            let (flux, color, w) = self.blob(colors);
            let sx = w * w + 0.25 * tr * tr;
            let q = match self.kind {
                GalaxyKind::Elliptical => self.axis,
                _ => self.cos_i.max(0.15),
            };
            let sy = w * w * q * q + 0.25 * tr * tr;
            c += color * (flux / (TAU * (sx * sy).sqrt()) * (-0.5 * (a * a / sx + b * b / sy)).exp() * (1.0 - detail));
        }
        // (faded out before its reach, so its faint outskirts never end on an edge)
        c * (self.gain * (1.0 - smoothstep(1.1, 1.55, (a * a + b * b).sqrt())))
    }

    /// Its knots round disc point (x, y) (radii) for a lookup `tp` radii wide in the plane: the 3x3 cells of a grid
    /// KNOT_CELL wide round it, each holding a knot with KNOT_KEEP jittered over its cell, a Gaussian of its own width
    /// widened by half the lookup (its light kept), as bright as `weight` at its middle says (the arms' crests).
    fn knots(&self, x: f32, y: f32, tp: f32, weight: &dyn Fn(f32, f32) -> f32) -> f32 {
        let (cx, cy) = ((x / KNOT_CELL).floor() as i32, (y / KNOT_CELL).floor() as i32);
        let mut sum = 0.0;
        for dy in -1..=1 {
            for dx in -1..=1 {
                let (ix, iy) = (cx + dx, cy + dy);
                let h = |k: i32| hash01(ix, iy, k, self.seed ^ 0x4b4e);
                if h(0) >= KNOT_KEEP {
                    continue;
                }
                let (kx, ky) = ((ix as f32 + h(1)) * KNOT_CELL, (iy as f32 + h(2)) * KNOT_CELL);
                let sigma0 = KNOT_CELL * (0.12 + 0.2 * h(3));
                let s2 = sigma0 * sigma0 + 0.25 * tp * tp;
                let d2 = (x - kx).powi(2) + (y - ky).powi(2);
                if d2 < 9.0 * s2 {
                    sum += KNOT_LIGHT * (0.3 + 1.4 * h(4) * h(4)) * weight(kx, ky) * sigma0 * sigma0 / s2 * (-0.5 * d2 / s2).exp();
                }
            }
        }
        sum
    }

    /// Its whole light (in its radius² units), its colour and its light's width (radii): the integrals of `face`'s
    /// terms over the sky, so a galaxy keeps its light as it shrinks into a blob. An elliptical's profile
    /// exp(-2.2 sqrt(rho / 0.12)) holds 4 pi 0.12² 3! / 2.2^4 of its peak over its axes; a disc's exp(-rho / 0.22) seen
    /// at a slant holds 2 pi 0.22² of it times the slant (cos i) and its path through the disc (1 / cos i, at most 2.5),
    /// and the bulge 2 pi bulge_r² times its squash (0.6 + 0.4 cos i).
    fn blob(&self, colors: &[Vec3f; 5]) -> (f32, Vec3f, f32) {
        match self.kind {
            GalaxyKind::Elliptical => (BULGE_LIGHT * 0.6 * 2.0 * TAU * 0.12 * 0.12 * 6.0 / 2.2f32.powi(4) * self.axis, colors[3], 0.18),
            _ => {
                let ci = self.cos_i.max(0.12);
                let disc = DISC_LIGHT * TAU * 0.22 * 0.22 * (2.5 * ci).min(1.0);
                let bulge = BULGE_LIGHT * self.bulge * TAU * self.bulge_r * self.bulge_r * (0.6 + 0.4 * self.cos_i);
                ((disc + bulge), (colors[1] * disc + colors[0] * bulge) / (disc + bulge), 0.25)
            }
        }
    }

    /// Its detailed face at (a, b) radii for a lookup `tr` radii wide.
    fn face(&self, a: f32, b: f32, tr: f32, colors: &[Vec3f; 5]) -> Vec3f {
        let soft2 = 0.25 * tr * tr;
        match self.kind {
            GalaxyKind::Elliptical => {
                let rho = ((a * a + (b / self.axis).powi(2)) + soft2).sqrt();
                colors[3] * (BULGE_LIGHT * 0.6 * (-(rho / 0.12).sqrt() * 2.2).exp())
            }
            GalaxyKind::Spiral | GalaxyKind::Irregular => {
                let ci = self.cos_i.max(0.12);
                // the disc's plane: the minor axis stretched back by the slant
                let (x, y) = (a, b / ci);
                let rho2 = x * x + y * y;
                let rho = (rho2 + soft2 / (ci * ci)).sqrt();
                let path = (1.0 / ci).min(4.0);
                let sd = |k: u32| self.seed.wrapping_add(k);
                // the lookup's width in the plane, for the noises
                let tp = tr / ci;
                let clumps = fbm(vec3f(x * 5.0, y * 5.0, 1.7), 5.0, tp * 5.0, sd(1));
                let disc = DISC_LIGHT * (-rho / 0.22).exp() * path.min(2.5);
                let mut light = disc;
                let (knots, lane) = if self.kind == GalaxyKind::Spiral {
                    // logarithmic arms, their course wandered by a slow noise; shown while two arms keep two texels apart
                    let phase = |x: f32, y: f32| {
                        let rho = (x * x + y * y).sqrt().max(1.0e-3);
                        let wobble = self.wobble * (fbm(vec3f(x * 2.5, y * 2.5, 9.3), 3.0, tp * 2.5, sd(3)) - 0.5);
                        self.arms * (y.atan2(x) - rho.ln() / self.tan_pitch) + self.phase + wobble
                    };
                    let phi = phase(x, y);
                    let arm = (0.5 + 0.5 * phi.cos()).powf(self.arm_power);
                    let shown = 1.0 - smoothstep(0.15, 0.4, tp * self.arms);
                    let inner = smoothstep(0.06, 0.22, rho);
                    let armed = 1.0 + shown * inner * (2.2 * arm * (0.5 + clumps) - 0.75);
                    light *= armed.max(0.05);
                    let knots = shown * self.knots(x, y, tp, &|kx, ky| {
                        let kr = (kx * kx + ky * ky).sqrt();
                        (0.5 + 0.5 * phase(kx, ky).cos()).powf(2.0 * self.arm_power) * smoothstep(0.08, 0.25, kr) * (-kr / 0.5).exp()
                    }) * path.min(2.0);
                    // the dust on the arms' inner edges, and across a slanted disc's near half the bulge behind it
                    let dust_arm = (0.5 + 0.5 * (phi - 0.9).cos()).powf(6.0);
                    (knots, shown * 1.6 * dust_arm * smoothstep(0.05, 0.18, rho) * (-rho / 0.4).exp() * (0.6 + 0.8 * clumps) * path)
                } else {
                    // irregular: patchy clumps and blue knots, no arms
                    light *= (0.3 + 1.6 * clumps * clumps) * (1.0 - smoothstep(0.5, 1.0, rho));
                    (self.knots(x, y, tp, &|kx, ky| (-(kx * kx + ky * ky).sqrt() / 0.35).exp()), 0.0)
                };
                // edge on: a dust lane along the major axis on the near side, splitting the bulge
                let edge = (1.0 - self.cos_i).powi(3);
                let half_width = 0.02 + 0.03 * self.cos_i + 0.5 * tr;
                let along = 1.0 - smoothstep(0.3, 0.95, a.abs());
                let edge_lane = 3.0 * edge * along * (-((b - 0.012) / half_width).powi(2)).exp() * (0.7 + 0.6 * clumps);
                let thin = (-(lane + edge_lane)).exp();
                let rb = ((a * a + (b / (0.6 + 0.4 * self.cos_i)).powi(2)) + soft2).sqrt();
                let bulge = BULGE_LIGHT * self.bulge * (-rb / self.bulge_r).exp();
                // (only the near half of the bulge lies behind the disc's dust)
                let near = smoothstep(-0.01, 0.01, b) * (1.0 - self.cos_i);
                let bulge_seen = bulge * (1.0 - near * (1.0 - (-(lane + edge_lane)).exp()));
                let disc_color = colors[1] + (colors[4] - colors[1]) * self.tint;
                disc_color * (light * thin) + colors[2] * (knots * thin) + colors[0] * bulge_seen
            }
        }
    }
}
