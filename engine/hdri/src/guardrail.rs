//! A road's guardrail (`FloorParams::guardrail`): a galvanised steel W-beam on posts along one or both edges of the
//! road, following its bend (`RoadPath`). Our own drawing to the usual build: the beam's section 0.31 m high with
//! two crests 83 mm proud toward the road and a valley between them, its top 0.76 m over the ground; a post every
//! 4 m behind it on a foot plate bolted down at its corners, a spacer between the post and the beam, a bolt head in
//! the valley at each post and the splices' bolt heads on the crests. The crests
//! stand RAIL_OFF_EDGE off the asphalt's edge, inside the street lamps' poles.
//!
//! It is one mesh in the map's frame (metres from the camera, the ground at -eye) under `TriMesh`,
//! cast through `FloorModel::lamps_seen`, which supersamples a texel the beam is
//! thinner than. It reaches RAIL_REACH_M each way along the road (past that it is far under a texel), its posts
//! POST_REACH_M.
use makepad_draw::*;
use std::sync::{Arc, Mutex};

use super::floor::RoadPath;
use super::tri_bvh::{TriMaterial, TriMesh};
use super::mesh_build::Builder;
use super::noise::{hash_u32, value2, value3, worley3_site};
use super::params::{FloorParams, RoadBeside, RoadGuardrail};

/// The beam's top over the ground, its section's height and its crests' depth toward the road, metres.
pub const RAIL_TOP_M: f32 = 0.76;
pub const RAIL_SECTION_M: f32 = 0.31;
pub const RAIL_WAVE_M: f32 = 0.083;
/// The crests stand this far off the asphalt's edge.
pub const RAIL_OFF_EDGE: f32 = 0.35;
/// A post every this many metres, and its top over the ground.
pub const RAIL_POST_SPACING_M: f32 = 4.0;
const POST_TOP_M: f32 = 0.72;
/// How far along the road the beam and its posts are built, each way from the viewer.
const RAIL_REACH_M: f32 = 400.0;
const POST_REACH_M: f32 = 200.0;
/// The bolts and the posts' foot plates are built this far from the viewer (past it they are under a texel).
const HARDWARE_REACH_M: f32 = 60.0;
/// Beside grass, where no mower reaches: blades standing round each post's foot (their count) and in clumps under
/// the beam (one in CLUMP_EVERY_M metres at CLUMP_CHANCE, up to CLUMP_BLADES blades), built GRASS_REACH_M from the
/// viewer. Real blades: they stand before the posts and the ground behind them, and throw their shadows. A blade is
/// BLADE_TALL_M tall (most near the low end, a few near the high) and BLADE_WIDE_M wide at its root; the inner ones
/// of a tuft stand, the outer ones bend out nearly flat.
pub const GRASS_REACH_M: f32 = 45.0;
const POST_BLADES: usize = 150;
const CLUMP_EVERY_M: f32 = 0.22;
const CLUMP_CHANCE: f32 = 0.75;
const CLUMP_BLADES: usize = 34;
const BLADE_TALL_M: (f32, f32) = (0.05, 0.34);
const BLADE_WIDE_M: (f32, f32) = (0.006, 0.013);

/// The beam's section from its top edge down: (the share of the section's height down, the share of the wave's
/// depth toward the road). Two flat-topped crests, a flat valley between them (the bolts' seat), a lip at each edge.
const SECTION: [(f32, f32); 14] = [
    (0.0, 0.0),
    (0.04, 0.1),
    (0.11, 0.6),
    (0.19, 1.0),
    (0.29, 1.0),
    (0.37, 0.6),
    (0.455, 0.04),
    (0.545, 0.04),
    (0.63, 0.6),
    (0.71, 1.0),
    (0.81, 1.0),
    (0.89, 0.6),
    (0.96, 0.1),
    (1.0, 0.0),
];

/// The zinc's spangle: the size of its large crystals (drawn out along the rail's run, SPANGLE_STRETCH of it up the
/// section), the share of them broken into small ones SPANGLE_FINE times finer, how far a crystal tilts the surface's
/// normal (the tangent of the angle, each way), and the reach of a crystal's own roughness (a factor on the sheen's
/// alpha) and tone. Most crystals stay near the middle of those reaches and a few stand out (`outlier`).
pub const SPANGLE_M: f32 = 0.028;
const SPANGLE_STRETCH: f32 = 0.8;
const SPANGLE_FINE: f32 = 2.7;
const SPANGLE_BROKEN: f32 = 0.45;
const SPANGLE_TILT: f32 = 0.09;
const SPANGLE_ROUGH: (f32, f32) = (0.7, 1.4);
const SPANGLE_TONE: (f32, f32) = (0.86, 1.12);
/// The crystals' lattice is bent by a noise SPANGLE_WARP_M wide, this far (in crystals), so no two have a shape.
const SPANGLE_WARP_M: f32 = 0.16;
const SPANGLE_WARP: f32 = 0.7;
/// The weathering over it: streaks along the run (their size, metres, and how far they take the tone each way) and
/// blotches of duller and brighter zinc (their size, their tone and their roughness each way).
const STREAK_M: f32 = 0.6;
const STREAK_TONE: f32 = 0.1;
const BLOTCH_M: f32 = 0.17;
const BLOTCH_TONE: f32 = 0.08;
const BLOTCH_ROUGH: f32 = 0.4;
/// The mill's grain: fine lines along the rail's run (GRAIN_M apart up the sheet, GRAIN_RUN_M long), in tone and in
/// roughness each way.
const GRAIN_M: f32 = 0.004;
const GRAIN_RUN_M: f32 = 0.15;
const GRAIN_TONE: f32 = 0.05;
const GRAIN_ROUGH: f32 = 0.12;
const ZINC_SEED: u32 = 0x21c0_9a17;

/// Galvanised steel at a point: what its zinc does to the surface there. Generated: crystals of mixed sizes a few
/// centimetres across (a cellular noise over the point, its lattice bent), each with its own facing, roughness and
/// tone, under blotches and broad streaks of weathering.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zinc {
    /// Added to the surface's unit normal (which is then normalised again).
    pub tilt: Vec3f,
    /// A factor on the sheen's alpha (its roughness).
    pub rough: f32,
    /// A factor on the albedo and the sheen.
    pub tone: f32,
}

impl Zinc {
    /// No zinc: the surface as it is.
    pub const PLAIN: Zinc = Zinc { tilt: Vec3f { x: 0.0, y: 0.0, z: 0.0 }, rough: 1.0, tone: 1.0 };
}

/// 0..1 to -1..1 with most of it near 0 and a few far out.
fn outlier(r: f32) -> f32 {
    let t = 2.0 * r - 1.0;
    t * (0.35 + 0.65 * t * t)
}

/// The zinc at `p` (metres, the map's frame), seen so that a texel covers `foot` metres of it: each layer fades to
/// its mean as a texel grows past it (the small crystals first, the streaks last).
pub fn zinc(p: Vec3f, foot: f32) -> Zinc {
    let keep = |size: f32| 1.0 - ((foot / size - 0.35) / (1.5 - 0.35)).clamp(0.0, 1.0);
    let mut z = Zinc::PLAIN;
    let streaks = keep(STREAK_M);
    if streaks > 0.0 {
        // (long along the rail's run and short down its section: stretched over the horizontal)
        let s = value3(p.x / STREAK_M, p.y / (0.25 * STREAK_M), p.z / STREAK_M, ZINC_SEED ^ 0x5a5a);
        z.tone *= 1.0 + STREAK_TONE * streaks * (2.0 * s - 1.0);
    }
    let grain = keep(GRAIN_M);
    if grain > 0.0 {
        let (tone, rough) = (value3(p.x / GRAIN_RUN_M, p.y / GRAIN_M, p.z / GRAIN_RUN_M, ZINC_SEED ^ 0x6a1), value3(p.x / GRAIN_RUN_M + 3.7, p.y / GRAIN_M + 9.1, p.z / GRAIN_RUN_M, ZINC_SEED ^ 0x6a2));
        z.tone *= 1.0 + GRAIN_TONE * grain * (2.0 * tone - 1.0);
        z.rough *= 1.0 + GRAIN_ROUGH * grain * (2.0 * rough - 1.0);
    }
    let blotches = keep(BLOTCH_M);
    if blotches > 0.0 {
        let q = p * (1.0 / BLOTCH_M);
        let (tone, rough) = (value3(q.x, q.y * 1.6, q.z, ZINC_SEED ^ 0x0b10), value3(q.x * 1.3 + 7.1, q.y * 2.1, q.z * 1.3 + 3.3, ZINC_SEED ^ 0x0b11));
        z.tone *= 1.0 + BLOTCH_TONE * blotches * (2.0 * tone - 1.0);
        z.rough *= 1.0 + BLOTCH_ROUGH * blotches * (2.0 * rough - 1.0);
    }
    let crystals = keep(SPANGLE_M * SPANGLE_STRETCH);
    if crystals > 0.0 {
        // the lattice: stretched along the run, bent by a noise
        let w = p * (1.0 / SPANGLE_WARP_M);
        let bend = |k: u32| SPANGLE_WARP * (2.0 * value3(w.x, w.y, w.z, ZINC_SEED ^ k) - 1.0);
        let q = vec3f(p.x / SPANGLE_M + bend(0xa1), p.y / (SPANGLE_M * SPANGLE_STRETCH) + bend(0xa2), p.z / SPANGLE_M + bend(0xa3));
        let (_, mut site) = worley3_site(q.x, q.y, q.z, ZINC_SEED);
        let mut share = crystals;
        // some of the large crystals are broken into small ones
        if hash_u32(site ^ 0x6a09_e667) as f32 / (u32::MAX as f32) < SPANGLE_BROKEN {
            let fine = keep(SPANGLE_M * SPANGLE_STRETCH / SPANGLE_FINE);
            if fine > 0.0 {
                let f = q * SPANGLE_FINE + vec3f(13.1, 5.7, 9.3);
                site = worley3_site(f.x, f.y, f.z, ZINC_SEED ^ 0xf1e) .1;
            }
            // (a texel over many small crystals reads their mean)
            share *= fine;
        }
        let r = |k: u32| hash_u32(site ^ k) as f32 / u32::MAX as f32;
        z.tilt = vec3f(outlier(r(0x1f83_d9ab)), outlier(r(0x5be0_cd19)), outlier(r(0x3c6e_f372))) * (SPANGLE_TILT * share);
        let mid = |(lo, hi): (f32, f32), r: f32| 0.5 * (lo + hi) + 0.5 * (hi - lo) * outlier(r);
        z.rough *= 1.0 + share * (mid(SPANGLE_ROUGH, r(0xa54f_f53a)) - 1.0);
        z.tone *= 1.0 + share * (mid(SPANGLE_TONE, r(0x510e_527f)) - 1.0);
    }
    z
}

/// The dirt over the zinc: road grime (a dark matt film, its albedo) and rust. How much of the film lies
/// everywhere, and how much more in the valley between the crests, along the lower lip, on the top
/// edge and at the posts' feet (where the road's spray lands, within SPLASH_M of the ground); the film's patches
/// (broad, then blotches); rain's runs down the faces (their width, how much film a dark run adds and a washed run
/// takes); and how much of the film's full cover hides the steel.
const GRIME: [f32; 3] = [0.085, 0.075, 0.06];
const GRIME_FILM: f32 = 0.07;
const GRIME_VALLEY: f32 = 0.24;
const GRIME_LIP: f32 = 0.16;
const GRIME_TOP: f32 = 0.06;
const GRIME_SPLASH: f32 = 0.38;
const SPLASH_M: f32 = 0.32;
const GRIME_BROAD_M: f32 = 1.3;
const GRIME_BLOTCH_M: f32 = 0.11;
const GRIME_SPECK_M: f32 = 0.011;
const RUN_M: f32 = 0.03;
const RUN_LENGTH: f32 = 16.0;
const RUN_DARK: f32 = 0.12;
const RUN_WASHED: f32 = 0.35;
const GRIME_COVER: f32 = 0.9;
/// Rust: its albedo, how readily it seats anywhere on the steel and how much more along the beam's cut edges (the
/// lower lip, the top edge), on the posts and at their feet; its patches' sizes; and the stain it runs down the
/// face under it (its colour and how much of it shows).
const RUST: [f32; 3] = [0.16, 0.07, 0.03];
const RUST_ANYWHERE: f32 = 0.0;
const RUST_LIP: f32 = 0.1;
const RUST_TOP: f32 = 0.04;
const RUST_POST: f32 = 0.04;
const RUST_FOOT: f32 = 0.24;
const RUST_PATCH_M: f32 = 0.21;
const RUST_SPOT_M: f32 = 0.04;
const RUST_GRAIN_M: f32 = 0.008;
const RUST_STAIN: [f32; 3] = [0.88, 0.66, 0.46];
const RUST_STAIN_SHOWS: f32 = 0.4;
const DIRT_SEED: u32 = 0x0d17_7e55;

/// What the dirt does to the steel at a point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dirt {
    /// The dirt's own matt albedo there, by how much of it lies.
    pub albedo: Vec3f,
    /// The share of the steel it hides.
    pub cover: f32,
    /// A tint on the steel that still shows (rust's stain run down it).
    pub stain: Vec3f,
    /// A factor on the steel's roughness (a film dulls what shows through it).
    pub rough: f32,
    /// The share of the point under the film, and under rust.
    pub grime: f32,
    pub rust: f32,
}

fn ramp(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The dirt at `p` (metres, the map's frame), `height` metres over the ground, seen so that a texel covers `foot`
/// metres of it: each pattern fades to its mean as a texel grows past it.
pub fn dirt(p: Vec3f, height: f32, foot: f32) -> Dirt {
    let keep = |size: f32| 1.0 - ((foot / size - 0.35) / (1.5 - 0.35)).clamp(0.0, 1.0);
    // a noise about its mean 0.5, faded to it
    let about = |q: Vec3f, size: f32, k: u32| 0.5 + (value3(q.x, q.y, q.z, DIRT_SEED ^ k) - 0.5) * keep(size);
    let down = (RAIL_TOP_M - height) / RAIL_SECTION_M;
    let at = |middle: f32, width: f32| {
        let x = (down - middle) / width;
        (-x * x).exp()
    };
    let splash = (1.0 - height / SPLASH_M).clamp(0.0, 1.0);
    // the film: where it gathers, in patches
    let lay = GRIME_FILM + GRIME_VALLEY * at(0.5, 0.085) + GRIME_LIP * at(0.97, 0.07) + GRIME_TOP * at(0.0, 0.05) + GRIME_SPLASH * splash * splash.sqrt();
    let broad = about(vec3f(p.x, p.y * 0.3, p.z) * (1.0 / GRIME_BROAD_M), GRIME_BROAD_M, 0x11);
    let blotch = about(p * (1.0 / GRIME_BLOTCH_M), GRIME_BLOTCH_M, 0x12);
    let speck = about(p * (1.0 / GRIME_SPECK_M), GRIME_SPECK_M, 0x13);
    let mut grime = lay * (0.35 + 1.3 * broad) * (0.5 + blotch) + 0.25 * ramp(0.74, 0.9, speck) * (0.15 + lay);
    // rain's runs: narrow across the face, long down it
    // (two widths of them, so no two runs are as wide)
    let run = 0.6 * about(vec3f(p.x / RUN_M, p.y / (RUN_M * RUN_LENGTH), p.z / RUN_M), RUN_M, 0x14)
        + 0.4 * about(vec3f(p.x / (0.37 * RUN_M), p.y / (RUN_M * 0.6 * RUN_LENGTH), p.z / (0.37 * RUN_M)), 0.37 * RUN_M, 0x16);
    let runs = about(vec3f(p.x, 0.0, p.z) * (1.0 / 0.4), 0.4, 0x15);
    grime += RUN_DARK * ramp(0.52, 0.78, run) * (0.4 + 1.2 * runs);
    grime *= 1.0 - RUN_WASHED * ramp(0.46, 0.26, run);
    let grime = grime.clamp(0.0, 1.0);
    // rust: seated on the edges and the posts, in ragged patches, staining the face under it
    let post = ramp(1.05, 1.2, down);
    let seat = RUST_ANYWHERE + RUST_LIP * at(1.0, 0.045) + RUST_TOP * at(0.0, 0.035) + RUST_POST * post + RUST_FOOT * (1.0 - height / 0.14).clamp(0.0, 1.0);
    let patch = about(p * (1.0 / RUST_PATCH_M), RUST_PATCH_M, 0x21);
    let spot = about(p * (1.0 / RUST_SPOT_M), RUST_SPOT_M, 0x22);
    let grain = about(p * (1.0 / RUST_GRAIN_M), RUST_GRAIN_M, 0x23);
    let ragged = 0.5 * patch + 0.32 * spot + 0.18 * grain;
    let edge = 0.8 - 0.5 * seat;
    let rust = ramp(edge, edge + 0.07, ragged);
    let stain = about(vec3f(p.x / (0.6 * RUST_SPOT_M), p.y / (RUST_SPOT_M * 9.0), p.z / (0.6 * RUST_SPOT_M)), RUST_SPOT_M, 0x24);
    let stained = RUST_STAIN_SHOWS * ramp(edge - 0.1, edge + 0.02, 0.6 * patch + 0.4 * stain) * (1.0 - rust);
    let colour = |c: [f32; 3]| vec3f(c[0], c[1], c[2]);
    let film = GRIME_COVER * grime * (1.0 - rust);
    Dirt {
        albedo: colour(GRIME) * film + colour(RUST) * ((0.55 + 0.9 * grain) * rust),
        cover: film + rust,
        stain: Vec3f::all(1.0) + (colour(RUST_STAIN) - Vec3f::all(1.0)) * stained,
        rough: 1.0 + 1.2 * grime + 0.4 * stained,
        grime,
        rust,
    }
}

/// How the rail strays from its drawing: the beam's line wanders sideways and up and down over long and short
/// stretches (metres each way: the long wave, the short one), its sheet is uneven by RAIL_JITTER_M at every vertex,
/// here and there it has taken a knock (one in DENT_EVERY_M metres on average, up to DENT_DEPTH_M deep and
/// DENT_WIDTH_M wide, pushing the crests in), and its posts lean (the tangent of the angle, each way).
const STRAY_SIDE_M: (f32, f32) = (0.022, 0.009);
const STRAY_UP_M: (f32, f32) = (0.016, 0.006);
const RAIL_JITTER_M: f32 = 0.0018;
const DENT_EVERY_M: f32 = 22.0;
const DENT_DEPTH_M: f32 = 0.045;
const DENT_WIDTH_M: f32 = 0.55;
const POST_LEAN: f32 = 0.04;
const RAIL_SEED: u32 = 0x7a11_0be5;

/// The beam's line at `u` metres along the road: how far it stands (sideways out, up) off its drawing.
fn strays(u: f32, seed: u32) -> (f32, f32) {
    let n = |x: f32, k: u32| 2.0 * value2(x, 0.5, seed ^ k) - 1.0;
    (STRAY_SIDE_M.0 * n(u / 9.0, 1) + STRAY_SIDE_M.1 * n(u / 2.3, 2), STRAY_UP_M.0 * n(u / 11.0, 3) + STRAY_UP_M.1 * n(u / 2.7, 4))
}

/// How far the beam's crests are knocked in at `u` metres along the road.
fn dent(u: f32, seed: u32) -> f32 {
    let cell = (u / DENT_EVERY_M).floor();
    let mut depth = 0.0;
    for c in [cell - 1.0, cell, cell + 1.0] {
        let h = hash_u32(seed ^ (c as i32 as u32).wrapping_mul(0x9e37_79b9));
        let r = |k: u32| hash_u32(h ^ k) as f32 / u32::MAX as f32;
        let at = (c + r(1)) * DENT_EVERY_M;
        let x = (u - at) / (DENT_WIDTH_M * (0.6 + 0.8 * r(3)));
        depth += DENT_DEPTH_M * r(2) * r(2) * (-x * x).exp();
    }
    depth
}

/// A road's guardrail as built for one map: its steel's mesh, the mesh of the grass that stands round it (beside
/// grass; its own, so that a ray is cast through the blades only where blades can be), and where it lies for a
/// lookup's cull.
pub struct Guardrail {
    pub mesh: TriMesh,
    pub grass: Option<TriMesh>,
    /// The nearest and the farthest its parts lie from the camera on the ground, metres.
    nearest: f32,
    farthest: f32,
    /// Its top and the ground from the camera, metres up (both negative under a camera over the beam).
    top: f32,
    ground: f32,
    /// Where each beam runs: its middle across the road (`RoadFrame::v`, metres, + left of the way ahead).
    pub lines: Vec<f32>,
}

impl std::fmt::Debug for Guardrail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Guardrail").field("triangles", &self.mesh.triangles()).field("nearest", &self.nearest).field("farthest", &self.farthest).finish()
    }
}

/// The last guardrail built, by what it was built from: a map's bakes ask for the same one again and again.
static LAST: Mutex<Option<([u32; 7], Arc<Guardrail>)>> = Mutex::new(None);

/// (the guardrail's own parts: its grass and its bolts' heads; `mesh_build::Builder` holds the rest)
impl Builder {
    /// A blade of grass: a tapered ribbon from `root`, `tall` high, bending `reach` out along `lean` (level, unit)
    /// and `wide` at its root. Four rows up to its tip.
    fn grass_blade(&mut self, root: Vec3f, lean: Vec3f, tall: f32, reach: f32, wide: f32) {
        let up = vec3f(0.0, 1.0, 0.0);
        let across = Vec3f::cross(lean, up).normalize();
        let first = self.positions.len() as u32;
        for row in 0..5 {
            let s = row as f32 / 4.0;
            // (it rises steeply and bends over toward its tip)
            let at = root + up * (tall * (1.5 * s - 0.5 * s * s)) + lean * (reach * s * s);
            let rise = up * (tall * (1.5 - s)) + lean * (reach * 2.0 * s);
            let normal = Vec3f::cross(across, rise).normalize();
            if row == 4 {
                self.positions.push(at);
                self.normals.push(normal);
            } else {
                let half = 0.5 * wide * (1.0 - 0.8 * s);
                self.positions.extend([at - across * half, at + across * half]);
                self.normals.extend([normal; 2]);
            }
        }
        for row in 0..3u32 {
            let a = first + 2 * row;
            self.triangle(a, a + 1, a + 3);
            self.triangle(a, a + 3, a + 2);
        }
        self.triangle(first + 6, first + 7, first + 8);
    }

    /// A tuft of `count` blades round `centre` (on the ground), their roots between `ring.0` and `ring.1` from it:
    /// the inner ones tall and standing, the outer ones shorter and bent out; `scale` on their height.
    fn tuft(&mut self, centre: Vec3f, ring: (f32, f32), count: usize, scale: f32, seed: u32) {
        for i in 0..count {
            let h = hash_u32(seed ^ (i as u32).wrapping_mul(0x9e37_79b9));
            let r = |k: u32| hash_u32(h ^ k) as f32 / u32::MAX as f32;
            let (turn, out) = (r(1) * std::f32::consts::TAU, r(2));
            let round = vec3f(turn.cos(), 0.0, turn.sin());
            // most blades short, a few tall; shorter and flatter toward the tuft's rim
            let tall = (BLADE_TALL_M.0 + (BLADE_TALL_M.1 - BLADE_TALL_M.0) * r(3).powi(3)) * scale * (1.0 - 0.45 * out);
            let sway = r(4) * std::f32::consts::TAU;
            let lean = (round * (0.4 + out) + vec3f(sway.cos(), 0.0, sway.sin()) * 0.6).normalize();
            let reach = tall * (0.12 + 0.75 * out * r(5) + 0.25 * r(6));
            let wide = BLADE_WIDE_M.0 + (BLADE_WIDE_M.1 - BLADE_WIDE_M.0) * r(7);
            self.grass_blade(centre + round * (ring.0 + (ring.1 - ring.0) * out), lean, tall, reach, wide);
        }
    }

    /// A bolt's round head on a face: a low dome `radius` wide and `proud` high at `centre`, standing out along
    /// `axis` (unit). Eight sides, two rings; its rim sits a little into the face, so a strayed sheet never shows
    /// a gap under it.
    fn button(&mut self, centre: Vec3f, axis: Vec3f, radius: f32, proud: f32) {
        let a = if axis.y.abs() < 0.9 { Vec3f::cross(axis, vec3f(0.0, 1.0, 0.0)).normalize() } else { vec3f(1.0, 0.0, 0.0) };
        let c = Vec3f::cross(axis, a);
        let first = self.positions.len() as u32;
        self.positions.push(centre + axis * proud);
        self.normals.push(axis);
        for (ring, (r, h, tilt)) in [(0.62, 0.8 * proud, 1.6), (1.0, -0.004, 0.35)].into_iter().enumerate() {
            for i in 0..8 {
                let t = (i as f32 + 0.5 * ring as f32) * std::f32::consts::FRAC_PI_4;
                let round = a * t.cos() + c * t.sin();
                self.positions.push(centre + round * (radius * r) + axis * h);
                self.normals.push((round + axis * tilt).normalize());
            }
        }
        for i in 0..8u32 {
            let (inner, next, outer, after) = (first + 1 + i, first + 1 + (i + 1) % 8, first + 9 + i, first + 9 + (i + 1) % 8);
            self.triangle(first, inner, next);
            self.triangle(inner, outer, next);
            self.triangle(outer, after, next);
        }
    }
}

impl Guardrail {
    /// The guardrail `floor` asks for along `road` (a road `half` wide to each side, the camera `eye` over it); None
    /// when it asks for none.
    pub fn along(floor: &FloorParams, road: &RoadPath, half: f32, eye: f32) -> Option<Arc<Guardrail>> {
        let which = floor.guardrail();
        let sides: &[f32] = match which {
            RoadGuardrail::None => return None,
            RoadGuardrail::Left => &[1.0],
            RoadGuardrail::Right => &[-1.0],
            RoadGuardrail::Both => &[1.0, -1.0],
        };
        let grass = floor.beside() == RoadBeside::Grass;
        let key = [floor.heading_deg.to_bits(), floor.signed_curve_radius().to_bits(), floor.curve_start().to_bits(), road.eye_across().to_bits(), half.to_bits(), eye.to_bits(), which as u32 | (grass as u32) << 8];
        let mut last = LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((built, rail)) = last.as_ref() {
            if *built == key {
                return Some(rail.clone());
            }
        }
        let rail = Arc::new(Guardrail::build(road, half, eye, sides, grass));
        *last = Some((key, rail.clone()));
        Some(rail)
    }

    fn build(road: &RoadPath, half: f32, eye: f32, sides: &[f32], grass: bool) -> Guardrail {
        let mut b = Builder::default();
        // the beam's back (its valley and its edges) off the road's middle: the crests stand RAIL_OFF_EDGE off the edge
        let back = half + RAIL_OFF_EDGE + RAIL_WAVE_M;
        // the stations along the road: every half metre near, every metre to 120 m, every two beyond
        let mut ahead = vec![0.0f32];
        while *ahead.last().unwrap() < RAIL_REACH_M {
            let u = *ahead.last().unwrap();
            ahead.push(u + if u < 40.0 { 0.5 } else if u < 120.0 { 1.0 } else { 2.0 });
        }
        let stations: Vec<f32> = ahead.iter().skip(1).rev().map(|u| -u).chain(ahead.iter().copied()).collect();
        let rows = SECTION.len() as u32;
        for &side in sides {
            let seed = RAIL_SEED ^ if side > 0.0 { 0x0000_1e57 } else { 0x0000_2167 };
            let first = b.positions.len() as u32;
            for (i, &u) in stations.iter().enumerate() {
                let (p, t) = road.point(u);
                let n = RoadPath::left_of(t);
                let out = vec3f(n[0] * side, 0.0, n[1] * side);
                // the beam strays from its drawing: its line wanders, a knock pushes its crests in, its sheet is uneven
                let ((stray_side, stray_up), knock) = (strays(u, seed), dent(u, seed));
                for (k, &(down, proud)) in SECTION.iter().enumerate() {
                    let uneven = RAIL_JITTER_M * (2.0 * (hash_u32(seed ^ (i as u32).wrapping_mul(0x85eb_ca6b) ^ (k as u32).wrapping_mul(0xc2b2_ae35)) as f32 / u32::MAX as f32) - 1.0);
                    b.positions.push(vec3f(p[0], -eye + RAIL_TOP_M + stray_up - RAIL_SECTION_M * down, p[1]) + out * (back + stray_side + uneven - (RAIL_WAVE_M - knock) * proud));
                    // the section's normal on the road's side: across its tangent (going down the section)
                    let (above, below) = (SECTION[k.saturating_sub(1)], SECTION[(k + 1).min(SECTION.len() - 1)]);
                    let (dl, dy) = (-RAIL_WAVE_M * (below.1 - above.1), -RAIL_SECTION_M * (below.0 - above.0));
                    let len = (dl * dl + dy * dy).sqrt().max(1.0e-9);
                    b.normals.push(out * (dy / len) + vec3f(0.0, -dl / len, 0.0));
                }
            }
            // the strayed sheet's normals: across its own grid, on the side its drawing faces
            let grid: Vec<Vec3f> = b.positions[first as usize..].to_vec();
            let at = |i: usize, k: usize| grid[i * SECTION.len() + k];
            for i in 0..stations.len() {
                for k in 0..SECTION.len() {
                    let along = at((i + 1).min(stations.len() - 1), k) - at(i.saturating_sub(1), k);
                    let down = at(i, (k + 1).min(SECTION.len() - 1)) - at(i, k.saturating_sub(1));
                    let n = Vec3f::cross(along, down).normalize();
                    let drawn = &mut b.normals[first as usize + i * SECTION.len() + k];
                    *drawn = if n.dot(*drawn) < 0.0 { -n } else { n };
                }
            }
            for i in 0..stations.len() as u32 - 1 {
                for k in 0..rows - 1 {
                    let (a, c) = (first + i * rows + k, first + (i + 1) * rows + k);
                    b.triangle(a, c, c + 1);
                    b.triangle(a, c + 1, a + 1);
                }
            }
            // the posts, half a spacing from the viewer and on: the post, the spacer between it and the beam's back, and
            // the bolt's head in the valley
            let middle = RAIL_TOP_M - 0.5 * RAIL_SECTION_M;
            let mut u = 0.5 * RAIL_POST_SPACING_M;
            while u < POST_REACH_M {
                for at in [u, -u] {
                    let (p, t) = road.point(at);
                    let n = RoadPath::left_of(t);
                    let (out, along) = (vec3f(n[0] * side, 0.0, n[1] * side), vec3f(t[0], 0.0, t[1]));
                    let base = vec3f(p[0], -eye, p[1]);
                    // the post holds the beam where the beam strays to, and leans about that hold; its top is driven
                    // a little deeper or less deep than its neighbours'
                    let (stray_side, stray_up) = strays(at, seed);
                    let h = hash_u32(seed ^ at.to_bits());
                    let r = |k: u32| 2.0 * (hash_u32(h ^ k) as f32 / u32::MAX as f32) - 1.0;
                    let (back, middle) = (back + stray_side, middle + stray_up);
                    b.block(base, out, along, [back + 0.10, back + 0.20], 0.05, [0.0, POST_TOP_M + stray_up + 0.012 * r(3)], (POST_LEAN * r(1), POST_LEAN * r(2)), middle);
                    b.block(base, out, along, [back, back + 0.10], 0.05, [middle - 0.10, middle + 0.10], (0.0, 0.0), middle);
                    if at.abs() > HARDWARE_REACH_M {
                        continue;
                    }
                    // near the viewer, the hardware: the post's foot plate bolted down at its corners; the post's bolt
                    // in the valley; the splice's bolts on the crests, here and half a spacing on
                    b.block(base, out, along, [back + 0.03, back + 0.27], 0.12, [0.0, 0.012], (0.0, 0.0), 0.0);
                    for (l, a) in [(0.065, -0.085), (0.065, 0.085), (0.235, -0.085), (0.235, 0.085)] {
                        let at_corner = base + along * a;
                        b.block(at_corner, out, along, [back + l - 0.017, back + l + 0.017], 0.017, [0.012, 0.036], (0.0, 0.0), 0.0);
                        b.block(at_corner, out, along, [back + l - 0.009, back + l + 0.009], 0.009, [0.036, 0.052], (0.0, 0.0), 0.0);
                    }
                    b.button(base + out * (back - 0.04 * RAIL_WAVE_M) + vec3f(0.0, middle, 0.0), -out, 0.017, 0.011);
                    for from_post in [0.0, 0.5 * RAIL_POST_SPACING_M] {
                        let u = at + from_post;
                        let (p, t) = road.point(u);
                        let n = RoadPath::left_of(t);
                        let (out, along) = (vec3f(n[0] * side, 0.0, n[1] * side), vec3f(t[0], 0.0, t[1]));
                        let ((stray_side, stray_up), knock) = (strays(u, seed), dent(u, seed));
                        for down in [0.24, 0.76] {
                            for a in [-0.055, 0.055] {
                                let on_crest = vec3f(p[0], -eye + RAIL_TOP_M + stray_up - RAIL_SECTION_M * down, p[1]) + out * (half + RAIL_OFF_EDGE + RAIL_WAVE_M + stray_side - (RAIL_WAVE_M - knock)) + along * a;
                                b.button(on_crest, -out, 0.014, 0.009);
                            }
                        }
                    }
                }
                u += RAIL_POST_SPACING_M;
            }
        }
        // the steel ends here; the grass is a mesh of its own
        let (mut nearest, mut farthest, mut top) = (f32::INFINITY, 0.0f32, f32::NEG_INFINITY);
        for p in &b.positions {
            let r = (p.x * p.x + p.z * p.z).sqrt();
            nearest = nearest.min(r);
            farthest = farthest.max(r);
            top = top.max(p.y);
        }
        let triangles = b.indices.len() / 3;
        let mesh = TriMesh::from_triangles(&b.positions, b.normals, b.indices, vec![TriMaterial::Rail; triangles]);
        let mut b = Builder::default();
        if grass {
            for &side in sides {
                let seed = RAIL_SEED ^ if side > 0.0 { 0x0000_6a55 } else { 0x0000_6b77 };
                let on_ground = |u: f32, off: f32| {
                    let (p, t) = road.point(u);
                    let n = RoadPath::left_of(t);
                    vec3f(p[0] + n[0] * side * off, -eye, p[1] + n[1] * side * off)
                };
                // round each post's foot (and its plate): a ring of blades, the tallest by the post
                let mut u = 0.5 * RAIL_POST_SPACING_M;
                while u < GRASS_REACH_M {
                    for at in [u, -u] {
                        let h = hash_u32(seed ^ at.to_bits());
                        let scale = 0.7 + 0.6 * (hash_u32(h ^ 9) as f32 / u32::MAX as f32);
                        b.tuft(on_ground(at, back + 0.15 + strays(at, seed).0), (0.05, 0.36), POST_BLADES, scale, h);
                    }
                    u += RAIL_POST_SPACING_M;
                }
                // under the beam: clumps here and there, lower
                let mut i = 0;
                loop {
                    let h = hash_u32(seed ^ 0x51ed ^ (i as u32).wrapping_mul(0x85eb_ca6b));
                    let r = |k: u32| hash_u32(h ^ k) as f32 / u32::MAX as f32;
                    let u = -GRASS_REACH_M + (i as f32 + r(1)) * CLUMP_EVERY_M;
                    if u > GRASS_REACH_M {
                        break;
                    }
                    if r(2) < CLUMP_CHANCE {
                        let count = 8 + (r(3) * (CLUMP_BLADES - 8) as f32) as usize;
                        b.tuft(on_ground(u, back - 0.04 + 0.26 * r(4)), (0.0, 0.06 + 0.1 * r(5)), count, 0.5 + 0.5 * r(6) * r(6), h);
                    }
                    i += 1;
                }
            }
        }
        let blades = b.indices.len() / 3;
        let grass = (blades > 0).then(|| TriMesh::from_triangles(&b.positions, b.normals, b.indices, vec![TriMaterial::Grass; blades]));
        let lines = sides.iter().map(|side| side * (half + RAIL_OFF_EDGE + 0.5 * RAIL_WAVE_M)).collect();
        Guardrail { mesh, grass, nearest, farthest, top, ground: -eye, lines }
    }

    /// Whether a look along `d` (unit, from the camera), `texel` radians wide, can meet the guardrail at all: it
    /// passes between the ground and the beam's top somewhere between the nearest and the farthest the rail stands.
    /// Always, for a camera under the beam's top.
    pub fn within(&self, d: Vec3f, texel: f32) -> bool {
        if self.top >= 0.0 {
            return true;
        }
        let hr = (d.x * d.x + d.z * d.z).sqrt();
        let (low, high) = (d.y - texel, d.y + texel);
        if !(low < 0.0) {
            return false;
        }
        // under the beam's top from here out (the texel's lower edge), over the ground to there (its upper edge)
        let from = hr * self.top / low;
        let to = if high < 0.0 { hr * self.ground / high } else { f32::INFINITY };
        from <= self.farthest && to >= self.nearest
    }

    /// The angle a quarter of the beam's section takes where the look along `d` meets its height (a lookup's
    /// supersampling follows it), no finer than a quarter of the texel: eight rays a side at most for a beam far off.
    pub fn finest(&self, d: Vec3f, texel: f32) -> f32 {
        let middle = self.top - 0.5 * RAIL_SECTION_M;
        let reach = if d.y < -1.0e-4 && middle < 0.0 { (middle / d.y).clamp(self.nearest.max(1.0), self.farthest) } else { self.farthest };
        (0.25 * RAIL_SECTION_M / reach).max(0.25 * texel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn road(guardrail: &str) -> FloorParams {
        FloorParams { kind: "road".to_string(), guardrail: Some(guardrail.to_string()), ..FloorParams::default() }
    }

    #[test]
    fn the_zinc_is_crystals_near_and_plain_far() {
        // near (a texel far under a crystal): the crystals differ in facing, roughness and tone, within their reaches
        // (the blotches' and the streaks' on top)
        let mut seen: Vec<Zinc> = Vec::new();
        for i in 0..400 {
            let p = vec3f(3.85 + 0.01 * (i % 7) as f32, -0.9 + 0.013 * (i % 11) as f32, -2.0 - 0.37 * i as f32);
            let z = zinc(p, 0.002);
            assert_eq!(z, zinc(p, 0.002));
            assert!(z.tilt.length() <= SPANGLE_TILT * 1.7321, "{z:?}");
            assert!(z.rough >= SPANGLE_ROUGH.0 * (1.0 - BLOTCH_ROUGH) - 1.0e-4 && z.rough <= SPANGLE_ROUGH.1 * (1.0 + BLOTCH_ROUGH) + 1.0e-4, "{z:?}");
            let (lo, hi) = (SPANGLE_TONE.0 * (1.0 - STREAK_TONE) * (1.0 - BLOTCH_TONE), SPANGLE_TONE.1 * (1.0 + STREAK_TONE) * (1.0 + BLOTCH_TONE));
            assert!(z.tone > lo - 1.0e-4 && z.tone < hi + 1.0e-4, "{z:?}");
            seen.push(z);
        }
        let (lo, hi) = seen.iter().fold((f32::MAX, f32::MIN), |(lo, hi), z| (lo.min(z.rough), hi.max(z.rough)));
        assert!(lo < 0.75 && hi > 1.3, "the crystals' roughness spreads: {lo} to {hi}");
        let turned = seen.iter().filter(|z| z.tilt.length() > 0.03).count();
        assert!(turned > 200, "most crystals are turned: {turned} of 400");
        // points a millimetre apart mostly share a crystal; the crystals are of two sizes, so the run of one crystal
        // along the rail is long in places and short in others
        let same = (0..200).filter(|&i| {
            let p = vec3f(3.85, -0.9, -2.0 - 0.37 * i as f32);
            zinc(p, 0.002).tilt == zinc(p + vec3f(0.0, 0.0005, 0.0005), 0.002).tilt
        }).count();
        assert!(same > 165, "a crystal is centimetres across: {same} of 200 pairs a millimetre apart share one");
        let mut runs: Vec<u32> = Vec::new();
        let (mut last, mut run) = (zinc(vec3f(3.85, -0.9, -2.0), 0.002).tilt, 0u32);
        for i in 1..6000 {
            let tilt = zinc(vec3f(3.85, -0.9, -2.0 - 0.002 * i as f32), 0.002).tilt;
            if tilt == last {
                run += 1;
            } else {
                runs.push(run + 1);
                (last, run) = (tilt, 0);
            }
        }
        let (short, long) = (runs.iter().filter(|&&r| r <= 4).count(), runs.iter().filter(|&&r| r >= 10).count());
        assert!(short > runs.len() / 5 && long > runs.len() / 12, "mixed sizes: {short} short and {long} long of {} crystals", runs.len());
        // far (a texel over many crystals, blotches and streaks): the plain surface
        assert_eq!(zinc(vec3f(3.85, -0.9, -300.0), 1.5), Zinc::PLAIN);
        // between: the crystals and the blotches gone, the streaks still there
        let mid = zinc(vec3f(3.85, -0.9, -40.0), 0.3);
        assert!(mid.tilt == Vec3f::default() && mid.rough == 1.0 && mid.tone != 1.0, "{mid:?}");
    }

    #[test]
    fn the_dirt_gathers_in_the_valley_and_at_the_feet_and_rust_sits_on_the_edges() {
        // the mean film and the share rusted at a height over the ground, along 300 m of rail seen close
        let mean = |height: f32| {
            let (mut grime, mut rust) = (0.0, 0.0);
            for i in 0..3000 {
                let p = vec3f(3.85, height - 1.5, -2.0 - 0.1 * i as f32);
                let d = dirt(p, height, 0.002);
                assert_eq!(d, dirt(p, height, 0.002));
                assert!(d.grime >= 0.0 && d.grime <= 1.0 && d.rust >= 0.0 && d.rust <= 1.0 && d.cover >= 0.0 && d.cover <= 1.0 && d.rough >= 1.0, "{d:?}");
                assert!(d.albedo.x < 0.25 && d.albedo.y <= d.albedo.x + 1.0e-6 && d.albedo.z <= d.albedo.y + 1.0e-6, "dirt is dark and warm: {d:?}");
                assert!(d.stain.x <= 1.0 && d.stain.y <= d.stain.x && d.stain.z <= d.stain.y, "{d:?}");
                grime += d.grime / 3000.0;
                rust += d.rust / 3000.0;
            }
            (grime, rust)
        };
        let section = |down: f32| RAIL_TOP_M - down * RAIL_SECTION_M;
        let (crest, valley, lip, foot, post) = (mean(section(0.24)), mean(section(0.5)), mean(section(0.99)), mean(0.03), mean(0.3));
        assert!(crest.0 > 0.03 && crest.0 < 0.2, "the crest is all but clean: {crest:?}");
        assert!(valley.0 > crest.0 + 0.08, "more film in the valley: {valley:?} against {crest:?}");
        assert!(foot.0 > post.0 + 0.08 && foot.0 > crest.0 + 0.1, "the road's spray at the posts' feet: {foot:?}, {post:?}");
        assert!(crest.1 < 0.02, "a rare spot of rust on the open face: {crest:?}");
        assert!(lip.1 > 2.0 * crest.1 && foot.1 > lip.1, "some rust on the lower lip and more at the feet: {lip:?}, {foot:?}");
        // rain's runs: on a crest (where the film lies evenly) it changes faster along the rail than down it
        let step = |along: f32, down: f32| {
            (0..2000).map(|i| {
                let p = vec3f(3.85, -0.81, -2.0 - 0.13 * i as f32);
                (dirt(p, 0.69, 0.002).grime - dirt(p + vec3f(0.0, -down, -along), 0.69 - down, 0.002).grime).abs()
            }).sum::<f32>()
        };
        assert!(step(0.02, 0.0) > 1.5 * step(0.0, 0.02), "{} along, {} down", step(0.02, 0.0), step(0.0, 0.02));
        // far (a texel over every pattern): the film where it gathers, no pattern left
        let far = |z: f32| dirt(vec3f(3.85, -0.9, z), 0.6, 2.5);
        assert_eq!(far(-300.0), far(-301.7));
        assert!(far(-300.0).grime > 0.03 && far(-300.0).cover > 0.02, "{:?}", far(-300.0));
    }

    #[test]
    fn beside_grass_blades_stand_round_the_posts_and_none_beside_the_rest() {
        let (half, eye) = (3.5, 1.5);
        let straight = RoadPath::new(0.0, 0.0, 0.0);
        let bare = Guardrail::build(&straight, half, eye, &[-1.0], false);
        assert!(bare.grass.is_none());
        let grown = Guardrail::build(&straight, half, eye, &[-1.0], true);
        let blades = grown.grass.as_ref().expect("the blades");
        // the steel is the same with or without them
        assert_eq!(bare.mesh.triangles(), grown.mesh.triangles());
        assert!(blades.triangles() > 5000, "{}", blades.triangles());
        // looks at the ground round the first post's foot (2 m ahead, east of the road): a good share of them meet
        // a blade, low and within the tuft
        let post = vec3f(half + RAIL_OFF_EDGE + RAIL_WAVE_M + 0.15, -eye, -2.0);
        let (mut met, mut looks) = (0, 0);
        for i in 0..15 {
            for j in 0..15 {
                let at = post + vec3f(-0.3 + 0.04 * i as f32, 0.02, -0.3 + 0.04 * j as f32);
                looks += 1;
                if let Some(hit) = blades.hit(Vec3f::default(), at.normalize()) {
                    let p = at.normalize() * hit.t;
                    assert_eq!(hit.material, TriMaterial::Grass);
                    assert!(p.y + eye > -0.001 && p.y + eye < BLADE_TALL_M.1 * 1.4, "a blade's height: {}", p.y + eye);
                    assert!(((p.x - post.x).powi(2) + (p.z - post.z).powi(2)).sqrt() < 0.9, "by the post: {p:?}");
                    met += 1;
                }
            }
        }
        assert!(met * 10 > looks && met * 10 < looks * 9, "a tuft, not a hedge: {met} of {looks}");
        // none in the middle of the road
        assert!(blades.hit(Vec3f::default(), vec3f(0.4, -eye, -4.0).normalize()).is_none());
        // the same blades again
        let again = Guardrail::build(&straight, half, eye, &[-1.0], true);
        assert_eq!(again.grass.as_ref().unwrap().triangles(), blades.triangles());
    }

    #[test]
    fn the_beam_strays_from_its_drawing_and_its_posts_hold_it() {
        // the line wanders within its reach, differently on the two sides, and never jumps between stations
        let (mut widest, mut highest) = (0.0f32, 0.0f32);
        let mut last = strays(-200.0, 1);
        for i in 1..=4000 {
            let u = -200.0 + 0.1 * i as f32;
            let s = strays(u, 1);
            assert!(s.0.abs() <= STRAY_SIDE_M.0 + STRAY_SIDE_M.1 + 1.0e-5 && s.1.abs() <= STRAY_UP_M.0 + STRAY_UP_M.1 + 1.0e-5, "{s:?}");
            assert!((s.0 - last.0).abs() < 0.004 && (s.1 - last.1).abs() < 0.003, "a smooth line: {last:?} to {s:?} at {u}");
            widest = widest.max(s.0.abs());
            highest = highest.max(s.1.abs());
            last = s;
        }
        assert!(widest > 0.012 && highest > 0.008, "it does wander: {widest} sideways, {highest} up");
        assert_ne!(strays(17.0, 1), strays(17.0, 2));
        // a few knocks over 400 m, none deeper than DENT_DEPTH_M
        let knocks: Vec<f32> = (0..4000).map(|i| dent(0.1 * i as f32, 1)).collect();
        let deepest = knocks.iter().cloned().fold(0.0f32, f32::max);
        assert!(deepest > 0.012 && deepest <= DENT_DEPTH_M * 1.2, "{deepest}");
        assert!(knocks.iter().filter(|&&d| d < 0.002).count() > 2800, "most of the beam is whole");
        // built: the beam's crest strays from its drawing by centimetres, not more, and the mesh is the same again
        let (half, eye) = (3.5, 1.5);
        let straight = RoadPath::new(0.0, 0.0, 0.0);
        let rail = Guardrail::build(&straight, half, eye, &[-1.0], false);
        let crest = RAIL_TOP_M - 0.24 * RAIL_SECTION_M - eye;
        let mut off = Vec::new();
        for i in 0..60 {
            let d = vec3f(half + RAIL_OFF_EDGE, crest, -1.0 - 0.7 * i as f32).normalize();
            let hit = rail.mesh.hit(Vec3f::default(), d).expect("the beam");
            off.push((d * hit.t).x - (half + RAIL_OFF_EDGE));
            assert!(hit.n.x < -0.3, "the crest (or a bolt's head on it) faces the road: {:?}", hit.n);
        }
        let (lo, hi) = off.iter().fold((f32::MAX, f32::MIN), |(lo, hi), &o| (lo.min(o), hi.max(o)));
        assert!(lo > -0.09 && hi < 0.09 && hi - lo > 0.01, "the crest's line: {lo} to {hi}");
        assert!(rail.top > RAIL_TOP_M - eye - 0.03 && rail.top < RAIL_TOP_M - eye + 0.03);
    }

    #[test]
    fn the_guardrail_stands_along_the_road_on_the_sides_asked_and_follows_its_bend() {
        let (half, eye) = (3.5, 1.5);
        let straight = RoadPath::new(0.0, 0.0, 0.0);
        assert!(Guardrail::along(&road("none"), &straight, half, eye).is_none());
        assert!(Guardrail::along(&FloorParams { kind: "road".to_string(), ..FloorParams::default() }, &straight, half, eye).is_none(), "none unless asked");
        // heading north: the left is west, the right east. A look at the beam's upper crest (0.76 - 0.24 x 0.31 m
        // up) on the east side meets it RAIL_OFF_EDGE off the asphalt, facing the road
        let crest = RAIL_TOP_M - 0.24 * RAIL_SECTION_M - eye;
        let east = vec3f(half + RAIL_OFF_EDGE, crest, 0.3).normalize();
        let west = vec3f(-(half + RAIL_OFF_EDGE), crest, 0.3).normalize();
        let both = Guardrail::along(&road("both"), &straight, half, eye).unwrap();
        for (d, toward) in [(east, -1.0f32), (west, 1.0)] {
            assert!(both.within(d, 0.003));
            let hit = both.mesh.hit(Vec3f::default(), d).expect("the beam");
            assert_eq!(hit.material, TriMaterial::Rail);
            let p = d * hit.t;
            assert!((p.x.abs() - (half + RAIL_OFF_EDGE)).abs() < 0.09 && (p.y - crest).abs() < 0.01, "{p:?}");
            assert!(hit.n.x * toward > 0.6, "its face toward the road: {:?}", hit.n);
        }
        let right = Guardrail::along(&road("right"), &straight, half, eye).unwrap();
        assert!(right.mesh.hit(Vec3f::default(), east).is_some() && right.mesh.hit(Vec3f::default(), west).is_none());
        let left = Guardrail::along(&road("left"), &straight, half, eye).unwrap();
        assert!(left.mesh.hit(Vec3f::default(), east).is_none() && left.mesh.hit(Vec3f::default(), west).is_some());
        // a post stands behind the beam 2 m ahead: a look under the beam at it meets it 0.1 m behind the beam's back
        let post = vec3f(half + RAIL_OFF_EDGE + RAIL_WAVE_M + 0.10, 0.2 - eye, -2.0).normalize();
        let hit = both.mesh.hit(Vec3f::default(), post).expect("the post");
        assert!(((post * hit.t).x - (half + RAIL_OFF_EDGE + RAIL_WAVE_M + 0.10)).abs() < 0.08, "{:?}", post * hit.t);
        // a look steeply down meets the ground before the rail, and one over the horizon passes over it
        assert!(!both.within(vec3f(0.3, -0.9, 0.0).normalize(), 0.003) && !both.within(vec3f(1.0, 0.05, 0.0).normalize(), 0.003));
        assert!(both.mesh.hit(Vec3f::default(), vec3f(1.0, 0.05, 0.0).normalize()).is_none());
        // far off the beam is supersampled, eight rays a side at most; near it takes two
        let far = both.finest(vec3f(0.02, -0.004, -1.0).normalize(), 0.003);
        assert!((far - 0.25 * 0.003).abs() < 1.0e-6 && both.finest(east, 0.003) > 0.003, "{far}");
        // on a bend to the right (150 m, from 30 m on) the beam 100 m along stands beside the bent road
        let bent = RoadPath::new(0.0, 150.0, 30.0);
        let rail = Guardrail::along(&FloorParams { curve: Some("right".to_string()), curve_radius_m: Some(150.0), curve_start_m: Some(30.0), ..road("right") }, &bent, half, eye).unwrap();
        let (p, t) = bent.point(100.0);
        let n = RoadPath::left_of(t);
        assert!(p[0] > 10.0, "the road has turned east by then: {p:?}");
        let at = vec3f(p[0] - n[0] * (half + RAIL_OFF_EDGE), crest, p[1] - n[1] * (half + RAIL_OFF_EDGE));
        let hit = rail.mesh.hit(Vec3f::default(), at.normalize()).expect("the beam on the bend");
        assert!((hit.t - at.length()).abs() < 0.5, "{} against {}", hit.t, at.length());
        // the same road asks for the same rail again: built once (the one rail kept is shared with the tests running
        // beside this one, so two asks in a row are tried a few times)
        let ask = || Guardrail::along(&FloorParams { curve: Some("right".to_string()), curve_radius_m: Some(150.0), curve_start_m: Some(30.0), ..road("right") }, &bent, half, eye).unwrap();
        assert!((0..16).any(|_| Arc::ptr_eq(&ask(), &ask())));
    }
}
