//! The floor (plan hdri-8): the map's lower hemisphere in Sky mode as a ground of one kind (`FloorParams`), seen
//! from `eye_m` over a level ground in the map's own frame.
//!
//! This file holds the floor's far model (§2, §3): what each kind looks like beyond its near relief, the whole floor
//! when no relief is rendered. It gives, along a direction below the horizon, the ground's albedo (the kind's mean
//! material times a large-scale "distant map" variation, every octave band-limited to the lookup's texel), its water
//! and ice (the Lake), the water's ripple normal, and how much of its blend into the horizon haze a far valley keeps.
//! The map lights it with its own light exactly as it lit its flat ground (`Env::sky_layers`, `Env::base_layer`):
//! a floor of one plain albedo is the old ground of that colour.
//!
//! The kinds' material constants are one table, [`FloorModel::recipe`], which the app copies into the GPU's ask, so
//! the near relief and the far model read the same colours (§4.9).

use makepad_draw::*;

use makepad_render_material::ibl;

use super::noise::hash01;
use super::params::{BeachSand, FloorKind, FloorParams, FloorPattern, PlazaJoints, RoadBeside, FLOOR_FAR_SHORE_RANGE};
use super::runway::{LightsSeen, Runway, RunwayLights};
pub use super::pitch::PitchTurf;
use super::pitch::{luma, Pitch};
use super::tri_bvh::{TriHit, TriMaterial};
use super::rain_water::RainOnWater;
use super::weather::SNOW_ALBEDO;
use std::sync::Arc;

/// One kind's material constants (linear albedo, 0..1), the one table the GPU's near relief and the far model read
/// (plan hdri-8 §4.9). What each colour is depends on the kind:
///
/// | Kind | `albedo` | `alt` | `under` |
/// |---|---|---|---|
/// | Grass | healthy blades | golden blades (Dryness 1) | bare soil |
/// | Sand | sand | crests | troughs |
/// | Snow | snow | drift crests | old snow in the hollows |
/// | Rock | stone | gravel | the soil in the cracks |
/// | Road | asphalt | paint | the verge (gravel and short grass) |
/// | Plaza | tiles | the dirt in the joints (a model's own: the joints' fill, `PLAZA_SAND`, `PLAZA_MORTAR`) | moss |
/// | Mountain | the summit's rock | the valley's dry grass and scrub | the valley's rock |
/// | Lake | the shore's pebbles and sand | the deep water's body (what its depths send back up, dark) | the far bank's soil (half of it; Grass the rest) |
/// | Moon | the regolith | the hills' paler highland soil | the rocks |
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FloorRecipe {
    pub albedo: [f32; 3],
    pub alt: [f32; 3],
    pub under: [f32; 3],
    /// The main surface's roughness, 0..1.
    pub roughness: f32,
}

/// A road lane's width, metres (§3.5).
pub const LANE_WIDTH_M: f32 = 3.5;
/// The Plaza's joints filled with sand (`PlazaJoints::Sand`): warm and brown, darker than the tiles (the jointing sand
/// of the survey's running-bond paving, r/g 1.3, b/g 0.7), nearly flush.
pub const PLAZA_SAND: [f32; 3] = [0.19, 0.145, 0.10];
/// The Plaza's joints filled with mortar (`PlazaJoints::Mortar`): a light warm grey, half as light again as the tiles
/// (the fan setts' mortar, 1.8 times their red setts' luminance, r/g 1.1 to 1.2, b/g 0.85), nearly flush.
pub const PLAZA_MORTAR: [f32; 3] = [0.40, 0.37, 0.32];
/// The verge's width either side of a road, metres; a Grass field beyond it.
pub const VERGE_M: f32 = 3.0;
/// How tall the field's grass beside a road stands, metres (a Grass field's default length).
const FIELD_GRASS_M: f32 = 0.15;
/// The Lake's "in front": the map azimuth (degrees, a light's azimuth) the water lies toward; the shore is behind,
/// about azimuth 180 (§3.8). The map's Rotation turns it with everything else.
pub const LAKE_FRONT_AZ_DEG: f32 = 0.0;
/// The Lake's beach behind the viewer, metres; its far bank beyond.
pub const LAKE_BEACH_M: f32 = 20.0;
/// Ice's reflectance head-on (Schlick's F0, §3.8).
pub const ICE_F0: f32 = 0.018;
/// Ice's own albedo under its mirror: clear ice over dark water, a dark teal body with its crack sheets and bubbles
/// (the near ice's mean, `makepad-floor`'s Lake shader, so the near ice and the far model meet).
pub const ICE_ALBEDO: [f32; 3] = [0.09, 0.18, 0.21];
/// The share of a frozen lake snow lies on in patches (the far model's mean of the near ice's mask).
pub const ICE_SNOW_SHARE: f32 = 0.1;
/// Ice's roughness: the share of its mirror blurred into the sky's mean.
pub const ICE_ROUGHNESS: f32 = 0.3;
/// The slush in a snowed road's wheel tracks (Q5).
pub const SLUSH_ALBEDO: [f32; 3] = [0.30, 0.30, 0.31];
/// A Mountain's summit radius runs from this to twice it, metres, by the seed (§3.7).
pub const SUMMIT_MIN_M: f32 = 10.0;
/// The distance over which a Mountain's valley fades into the horizon haze (its aerial perspective), metres.
pub const MOUNTAIN_HAZE_M: f32 = 25_000.0;
/// The farthest a planes' texel's distance says, metres: the planes keep it as a half float and the GPU's march holds
/// it to 65 km (`makepad-floor`), so a texel at about this shows ground at least that far (`FloorHere::dist`).
const PLANES_DIST_MAX_M: f32 = 64_000.0;

/// How far under the flat ground Snow's drifts may lie, metres (makepad-floor snow.rs: its `top` less its `mean_h`'s
/// terms, 0.5 + 0.08 + 0.19 + 0.03): its feet stand 0.3 m over it (`ground_y_at`).
const SNOW_RELIEF_M: f32 = 0.5 + 0.08 + 0.19 + 0.03;

/// The beach a floor lays on its own side of the skyline's sea (plan hdri-8 §3.10, D2), metres of ground inward from
/// its shoreline, at the floor's own eye (matched to the strip by angle, Q1).
pub const SEA_BEACH_M: f32 = 4.0;
/// The ripples of the skyline's sea where a floor carries it on (its kind not a Lake, whose own Ripples it takes): the
/// Lake's default.
pub const SEA_RIPPLES: f32 = 0.3;
/// The Beach's island (the tropical island, 2026-11-15): a disc this many metres round whose shore is the viewer's
/// beach (`BeachShore`), so the beach curves away inland both ways and the sea opens past it.
pub const BEACH_ISLAND_M: f32 = 300.0;
/// The reef's edge, metres out from the Beach's waterline: the lagoon's body inside it, the ocean's beyond.
pub const BEACH_REEF_M: f32 = 345.0;
/// The island proof's colours under the Beach's water were taken under its own light, less warm than the app's sun and
/// sky: they are kept in the ratio the dry sand's albedo took to render at the measured colour here (the recipe's 0.80,
/// 0.70, 0.58 over the proof's 0.80, 0.68, 0.50), so the bed and the water's body keep their hue to the sand beside
/// them (the shader's `lc`).
const BEACH_UNDERWATER: [f32; 3] = [1.0, 0.70 / 0.68, 0.58 / 0.50];
/// Yellow quartz beach sand's dry albedo (linear RGB; `BeachSand::YellowQuartz`, the per-scene parameters lane): a
/// mainland beach's golden sand. Its luminous reflectance is 0.45, at the top of the 0.35-0.45 dry quartz sand takes
/// in the literature (Oke, Boundary Layer Climates, 1987, table 1.1: dry sand 0.35-0.45). Its hue is set from Poly
/// Haven's umhlanga_sunrise (golden quartz sand, CC0) beside the coral sand's mondello: under the app's sun the dry sand
/// renders at umhlanga's r/g 1.45 and b/g 0.70 (an albedo with the soil charts' Munsell 10YR 7/4, b/g 0.52, rendered
/// b/g 0.57: orange beside the photograph). r/g 1.40, b/g 0.71 (the coral sand's 1.14, 0.83).
const BEACH_YELLOW_QUARTZ: [f32; 3] = [0.59, 0.42, 0.30];
/// The Beach's sea: its wind waves are a fetch-limited JONSWAP spectrum (Hasselmann et al. 1973) over the lagoon's
/// BEACH_FETCH_M for the wind (`FloorParams::beach_wind_ms`), summed as BEACH_WIND_WAVES waves log-spaced in wavelength
/// from BEACH_WAVE_MIN_M to four times the peak's, each turned off the wind by the cos^2s spread (s 10 at the peak,
/// falling as (w / wp)^-2.5 above it, Mitsuyasu): Tessendorf's sum of waves evaluated per sample, so nothing tiles.
/// The GPU's caustics and whitecaps build the same waves from the same hash (`BeachShore::sea_wave`; the shader's loop
/// over the 40 waves in the bed's block of its fragment). Under them BEACH_SWELLS low swells that cross the reef.
const BEACH_WIND_WAVES: usize = 40;
const BEACH_SWELLS: usize = 6;
const BEACH_WAVE_MIN_M: f32 = 0.06;
const BEACH_FETCH_M: f32 = 400.0;
/// The table of where the open sea shows past a yacht's deck (`FloorModel::sea_seen_from`): its azimuths, its step
/// out along the ground and how far out it looks (past it the pools under the hull are gone).
const SEA_SEEN_AZIMUTHS: usize = 720;
const SEA_SEEN_STEP_M: f32 = 0.5;
const SEA_SEEN_MAX_M: f32 = 120.0;

/// The open sea's fetch (`BeachShore::open_sea`): a wind sea grown over 60 km, its peak some 30 to 60 m long.
const OPEN_SEA_FETCH_M: f32 = 60_000.0;
/// How far out past a beach's waterline the open sea's ocean is read (`BeachShore::sea_normal`'s u): past the reef.
const OPEN_SEA_OUT_M: f32 = 1.0e4;
/// The open sea's deep water body (what its depths send back up: a deep ocean blue).
const OPEN_SEA_BODY: Vec3f = Vec3f { x: 0.004, y: 0.018, z: 0.028 };
/// The body of water a wake's bubbles fill (they scatter the light back up before the depths take it: turquoise).
const OPEN_SEA_AERATED: Vec3f = Vec3f { x: 0.03, y: 0.13, z: 0.12 };
/// The choppy displacement's strength (Tessendorf's lambda; the owner's Blender ocean takes 1.6) and the Jacobian
/// under which the surface folds into a whitecap, soft over BEACH_FOAM_SOFT.
const BEACH_CHOP: f32 = 1.6;
const BEACH_FOAM_J: f32 = 0.2;
const BEACH_FOAM_SOFT: f32 = 0.15;
/// The waves whose compression folds into whitecaps: those up to BEACH_FOAM_KP times the peak's wavenumber (fading over
/// the step before it). The short ones carry most of the Jacobian's variance (the 6-30 cm waves at the trade wind), but
/// a whitecap is a breaking crest of the waves about the peak: with them the lagoon foamed more than the open ocean.
const BEACH_FOAM_KP: f32 = 5.0;
/// The Gaussian over the Jacobian's variance (`whitecap` at 1) gives about twice the share the resolved field folds
/// (the waves' sum is not that Gaussian in its tail): a held bake's lagoon takes this of it, so near and far agree.
const BEACH_FAR_CAPS: f32 = 0.5;
/// The slopes finer than the waves (the capillaries): Cox and Munk's clean sea holds 0.003 + 0.00512 U in all, half
/// per axis; the lagoon's short fetch keeps this share of it (its waves' own slopes in), never less than a fifth of it
/// as capillaries, and the ocean past the reef the whole of it and a little more.
const BEACH_LAGOON_SLOPES: f32 = 0.85;
/// The swell arriving at the reef from the open ocean, its significant height (m), under the ocean's own wind sea.
const BEACH_SWELL_M: f32 = 1.0;
/// A wind sea's crests run about this many of their own wavelengths across their way before they break off (short
/// crested waves): how long the texel means' wander is across the look (`BeachShore::sea_normal`), by the wavelengths
/// of the waves the texel leaves unresolved, weighted by what each leaves.
const BEACH_CREST_WAVES: f32 = 1.2;
/// The reef's white water seen from the beach is a heap of puffs (`BeachShore::surf`): big ones in cells of the first
/// (m along the reef's ring), small ones and plumes on their outline in cells of the second.
const BEACH_PUFF_M: [f32; 2] = [2.2, 0.7];
/// Each row of puffs is whole while the texel is under the first of these along the reef (m), gone into its mean outline
/// and light over the second: a puff 1-3 m across seen as a point sample per texel 1.2 m wide (a 2048 map's at the reef)
/// drew the reef's white as dashes.
const BEACH_PUFF_SEEN: [(f32, f32); 2] = [(0.5, 1.5), (0.2, 0.6)];
/// The light on the reef's white water (`BeachShore::reef_face`): the share of it that comes from the sky and from the
/// white water and the bright sea round it (the faces turned down take most of it too), the wrap of the sun's cosine
/// (foam scatters light through itself: its faces turned from the sun are lit, Ningaloo's shaded heaps a light grey at
/// about 0.55 of their sunlit tops), and the mean of what the puffs' faces take relative to level ground, where the
/// texel does not resolve them.
const BEACH_SURF_SKY: f32 = 0.45;
const BEACH_SURF_WRAP: f32 = 1.0;
const BEACH_SURF_LIT_MEAN: f32 = 0.85;

/// The skyline's sea as the floor carries it on below the strip (plan hdri-8 §3.10, the owner's D2), in the map's own
/// frame: `n` columns round the turn, column i at equirect u = (i + 0.5) / n, each the span of depressions (rad) the
/// strip's sea covers there, [far, near] (makepad_skyline's `sea_spans`, the strip's turn applied by the app): its near
/// edge the shore, its far edge 0 over open sea; [0, 0] where there is none. Read between columns linearly, wrapping:
/// the far model and the GPU's planes read it alike (`SeaEdge::texels`), so the floor's water is the strip's sea,
/// matched by angle (Q1).
#[derive(Clone, Debug, PartialEq)]
pub struct SeaEdge {
    spans: Vec<[f32; 2]>,
}

impl SeaEdge {
    /// The edge from its columns, made safe: a NaN is 0, and every edge is held to 0..pi/2.
    pub fn new(mut spans: Vec<[f32; 2]>) -> SeaEdge {
        for s in spans.iter_mut() {
            for e in s.iter_mut() {
                *e = if e.is_nan() { 0.0 } else { e.clamp(0.0, std::f32::consts::FRAC_PI_2) };
            }
        }
        SeaEdge { spans }
    }

    /// Its columns.
    pub fn columns(&self) -> usize {
        self.spans.len()
    }

    /// The span [far, near] at equirect u (0..1), linear between the two nearest columns, wrapping.
    pub fn at(&self, u: f32) -> [f32; 2] {
        let n = self.spans.len();
        if n == 0 {
            return [0.0; 2];
        }
        let x = u.rem_euclid(1.0) * n as f32 - 0.5;
        let x0 = x.floor();
        let t = x - x0;
        let (a, b) = (self.spans[(x0 as i64).rem_euclid(n as i64) as usize], self.spans[(x0 as i64 + 1).rem_euclid(n as i64) as usize]);
        [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
    }

    /// The columns as the GPU's ask takes them (`makepad_floor::FloorAsk::sea_edge`): far and near of each, in order.
    pub fn texels(&self) -> Vec<f32> {
        self.spans.iter().flatten().copied().collect()
    }
}

/// The distant map (§3.9): the large-scale colour variation over the ground, three octaves of value noise. Their
/// wavelengths (metres; x VALLEY_SCALE over a Mountain's valley), their brightness amplitudes, and the share of the
/// kind's alternate colour the largest drifts the hue by at most.
const DISTANT_WAVELENGTHS_M: [f32; 3] = [80.0, 40.0, 20.0];
const DISTANT_AMPLITUDES: [f32; 3] = [0.10, 0.06, 0.04];
const DISTANT_HUE: f32 = 0.1;
const VALLEY_SCALE: f32 = 25.0;
/// Band limit: an octave of wavelength l is whole from BAND_FULL ground footprints up and gone at BAND_GONE (the
/// plan's floor is two; the noise's quintic cells carry harmonics well above their wavelength).
const BAND_GONE: f32 = 4.0;
const BAND_FULL: f32 = 16.0;
/// The Lake's ripples: wind waves from a 3 m swell down to 6 cm wavelets, seeded around one wind direction (the
/// shorter the wider their spread), each wave's crests bent by a slow warp along them (Day at the Lake's domain-warped
/// waves, our own form). Their wavelengths (metres), each wave's slope at Ripples 1 (a wind spectrum's slope is about
/// even per octave), how far a crest is bent (radians of phase) and how fast along it (a share of its wavenumber).
const RIPPLE_WAVELENGTHS_M: [f32; RIPPLE_WAVES] = [3.0, 2.0, 1.3, 0.85, 0.55, 0.36, 0.24, 0.16, 0.105, 0.07];
const RIPPLE_WAVES: usize = 10;
const RIPPLE_SLOPE: f32 = 0.12;
const RIPPLE_BEND: f32 = 1.8;
const RIPPLE_BEND_RATE: f32 = 0.45;
/// A ripple (a pure wave, no harmonics but its bend's) is whole from RIPPLE_FULL footprints up and gone at
/// RIPPLE_GONE: laxer than the noise octaves' BAND_FULL and BAND_GONE.
const RIPPLE_GONE: f32 = 2.5;
const RIPPLE_FULL: f32 = 7.0;
/// The Lake's gusts (§3.8; the dunes lane, 2026-11-09): wind over water is never even. Its gusts raise the ripples in
/// lanes drawn out along it between calmer ones, and in the lee of a shore it blows off, the water lies glassy for
/// its first tens of metres (Physical Open Waters' capillary mask, written our own way). One factor on the ripples'
/// slopes at each ground point (`FloorModel::gust`) sets both how strong the ripples the mirror shows are and how
/// rough the mirror is: the slopes the texel leaves unresolved, which the mirror turns by (`visible_tilt`). The sun's
/// glitter keeps the lake's mean ripples, so its light holds across bake widths. The lanes' noise cells along the wind and across it (two octaves, the second at 0.4 of the
/// first with 0.3 of its weight), each whole from GUST_FULL of its cells a footprint and gone at GUST_GONE; the
/// factor 0.35..1.45 times GUST_SCALE, which makes its mean square 1 over open water (the lake's mean sheen and
/// glitter hold); the lee: GUST_LEE of the gusts' factor within GUST_LEE_M.0 of the shore up-wind, all of it from
/// GUST_LEE_M.1 (a low bank's lee: no trees or walls stand on our shores).
const GUST_CELLS_M: [f32; 2] = [160.0, 50.0];
const GUST_GONE: f32 = 1.5;
const GUST_FULL: f32 = 4.0;
const GUST_SCALE: f32 = 1.0327;
const GUST_LEE: f32 = 0.15;
const GUST_LEE_M: (f32, f32) = (5.0, 60.0);
/// How far outside the shore's sector edge a point inside it is taken to lie for its lee (`lee`), metres: on the water
/// side, so the edge's own crossing tells which way the wind blows across it.
const LEE_EDGE_OUT_M: f32 = 1.0e-3;
/// The facets one texel of rippled water mirrors by (`mirror_lobe`): the visible slopes along the look's plane from
/// where they turn their backs to the eye up to MIRROR_LOBE_U deviations, in steps of MIRROR_LOBE_DU deviations up to
/// MIRROR_LOBE_DU_MOST as the table they are read from is coarser (at most 2 MIRROR_LOBE_U / MIRROR_LOBE_DU of them;
/// past 4 deviations a Gaussian's weight is under 1e-3 of its peak).
const MIRROR_LOBE_U: f32 = 4.0;
const MIRROR_LOBE_DU: f32 = 0.25;
const MIRROR_LOBE_DU_MOST: f32 = 1.0;
const MIRROR_LOBE_NODES: usize = 32;

/// What the far model gives along one direction below the horizon.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FloorFar {
    /// The ground's albedo there (tint and the weather's snow in): under water the lake bed, under ice the ice and
    /// its snow.
    pub albedo: Vec3f,
    /// The share of the texel that is open water, 0..1.
    pub water: f32,
    /// The share that is ice (a frozen lake), 0..1.
    pub ice: f32,
    /// The water's normal (its ripples), unit, facing up; straight up where it is flat. On the Lake the mean of the
    /// facets the eye sees (`visible_tilt`), which the mirror's one exact lookup takes.
    pub normal: Vec3f,
    /// How much of the atmosphere's blend into the horizon haze the ground keeps (`Atmosphere::sky_on_ground`): 1,
    /// less over a far valley.
    pub keep: f32,
    /// The distant map's brightness factor there (1 + its octaves; 1 without it): what the near relief's albedo is
    /// multiplied by too, so the variation runs on across the planes' edge (plan hdri-8 T2).
    pub shade: f32,
    /// The ripples' normal as the texel resolves them, also where `normal` is left level (a held bake): the sun's
    /// glitter is centred on its slope (`glitter`, `Env::floor_waters`), so it sparkles with the ripples the texel shows.
    pub glint: Vec3f,
    /// The variance (per axis) of the ripple slopes `glint` leaves out (0 on flat water and off the water): the waves
    /// too fine for the texel and the kept ones' turn within it. The glitter's lobe spreads by it, so it never sparkles
    /// from texel to texel and its light holds across the bake's widths (§3.8).
    pub slopes: f32,
    /// The variance (per axis) of all the ripples' slopes (0 on flat water and off the water): the glitter's masking.
    pub slopes_all: f32,
    /// The variance (per axis) of the slopes the mirror leaves unresolved, as the Lake's gusts scale them: the facets
    /// the texel's water mirrors the sky by spread round `normal`, their visible mean (`mirror_lobe`). 0 where the
    /// mirror is one direction: flat water, the skyline's sea, off the water.
    pub rough: f32,
    /// How far the ground it shows lies along the direction, metres: the eye over the sine of the depression, the
    /// Mountain's valley its drop and the eye below (f32::MAX at or above level). The air between is what a viewer
    /// height's sky sees it through (`Atmosphere::sky_over_at`).
    pub dist: f32,
    /// A Grass pitch's variation of the ground's albedo there (pitch.rs: its turf, stripes, wear and paint): an albedo
    /// a becomes a times the first, plus the second, plus the third times a's luminance (`pitched`), already in
    /// `albedo` and what the near relief's takes too (`near_albedo`). None off a pitch.
    pub pitch: Option<[Vec3f; 3]>,
    /// The same for the near relief's texels where the GPU's mown turf draws the wear itself (its short, dead and
    /// missing blades, `FloorModel::turf`): the wear's straw and soil left out by the planes' near share there. None
    /// where it leaves none out (`pitch` then holds for them too).
    pub pitch_near: Option<[Vec3f; 3]>,
}

impl FloorFar {
    /// The near relief's albedo `a` (a plane's texel) as the far model varies the ground here: the distant map's
    /// shade, then a pitch's turf, stripes, wear and paint.
    pub fn near_albedo(&self, a: Vec3f) -> Vec3f {
        self.pitched_near(a * self.shade)
    }

    /// Albedo `a` of the near relief under a pitch's turf, stripes, wear and paint here (`pitch_near` where the planes
    /// draw the wear, else `pitched`).
    pub fn pitched_near(&self, a: Vec3f) -> Vec3f {
        match self.pitch_near {
            Some([tone, add, by]) => a * tone + add + by * luma(a),
            None => self.pitched(a),
        }
    }

    /// Albedo `a` under a pitch's turf, stripes, wear and paint here (`a` itself off a pitch).
    pub fn pitched(&self, a: Vec3f) -> Vec3f {
        match self.pitch {
            Some([tone, add, by]) => a * tone + add + by * luma(a),
            None => a,
        }
    }

    /// The share of `near_albedo(a)` that is the planes' own blades under the pitch's turf and stripes, without the
    /// paint and the wear's straw and soil the far model lays over them here: what a sward's own shade falls on (all of
    /// it off a pitch). Where the planes draw the wear themselves their missing blades' soil is in `a`, so in it.
    pub fn near_blades(&self, a: Vec3f) -> Vec3f {
        let a = a * self.shade;
        match self.pitch_near.or(self.pitch) {
            Some([tone, _, _]) => a * tone,
            None => a,
        }
    }
}

/// The floor's far model of one map (§2's far zone; the whole floor when no relief is attached).
#[derive(Clone, Debug)]
pub struct FloorModel {
    kind: FloorKind,
    seed: u32,
    eye: f32,
    reach: f32,
    numbers: [f32; 8],
    recipe: FloorRecipe,
    /// The weather's snow covers the floor (`effects(weather).snow`); a Lake is then frozen.
    snow: bool,
    /// The distant map's variation is drawn (off only in the flat floor's test).
    vary: bool,
    /// The kind's main ground's mean albedo, tint and snow in (a Grass field's looking straight down; `main_at`).
    main: Vec3f,
    /// How the main ground's albedo grows with the sine of the depression (a Grass field's soil between the blades,
    /// seen looking down; 0 for the other kinds): `main_at(s)` is `main + main_slope x s`.
    main_slope: Vec3f,
    /// The hue the distant map drifts toward.
    drift: Vec3f,
    /// Road: the verge and the field beyond it; Lake: the beach and the far bank; Mountain: the valley (`second`).
    second: Vec3f,
    third: Vec3f,
    /// Road: its centre line on the ground (straight or bent) and its half width, metres.
    road: RoadPath,
    half: f32,
    /// Road: the guardrail along its edges (guardrail.rs); None without one.
    rail: Option<std::sync::Arc<super::guardrail::Guardrail>>,
    /// Things that stand on the ground as meshes (mesh_scene.rs, `with_meshes`): they cast their shadows on it and hide
    /// its sky; None without.
    meshes: Option<std::sync::Arc<super::mesh_scene::MeshScene>>,
    /// The share of the sky's light on level ground that comes from round the key (within AUREOLE_DEG of it, its drawn
    /// disc and glow left out: the bright aureole), set once the map's sky is made (`with_aureole`): a crown that casts its shade
    /// hides that part of the sky from it too, so the shade is lit by the bluer rest.
    aureole: f32,
    /// What the mesh scene leaves of the key's and the sky's light on the ground (`with_mesh_light`).
    sun_maps: Option<Arc<super::mesh_light::SunMaps>>,
    ground_sky: Option<Arc<super::mesh_light::GroundSky>>,
    /// The scene's own light where it hides the sky from the ground, as a share of the sky it hides, per channel and per
    /// band of the sky the ground hides (`mesh_light::SunMaps::glow`): what the ground in its shade takes back of the sky
    /// its things hide.
    mesh_glow: [Vec3f; super::mesh_light::GLOW_BANDS],
    /// How lit night lights on the floor (a yacht's deck/hull lights, and a runway's fallback) are (0 by day, 1 at full
    /// night: `with_lamps_lit`).
    lamps_lit: f32,
    /// How lit a runway's lights are, when `Env` sets it apart (`with_runway_lit`): their switching on alone, since they
    /// stand against the sky by their own frame (`with_night_frame`); None follows `lamps_lit`.
    runway_lit: Option<f32>,
    haze: f32,
    /// Road: the verge's width beyond its edge, metres (`FloorParams::verge_m`: VERGE_M beside grass, 0 beside the rest).
    verge: f32,
    /// Mountain: the summit's radius, metres.
    summit: f32,
    /// The Grass field beside a road and on a lake's far bank, without the weather's snow (`field_albedo`): beside a
    /// road Grass at the floor's Dryness under its Field tint; on a lake's far bank at its default dryness, under this
    /// floor's tint.
    field: Vec3f,
    /// Lake, and the skyline's sea on any kind: the ripples' waves, each its direction on the ground (x, z), its
    /// wavenumber (radians a metre), its phase and its bend's phase, seeded once.
    waves: [[f32; 5]; RIPPLE_WAVES],
    /// The skyline is drawn over this floor (plan hdri-8 §3.10): a Lake's water runs on under the strip to the horizon
    /// (Far shore applies only without the skyline, Q3).
    skyline: bool,
    /// The skyline's sea the floor carries on below the strip (D2): None without a skyline, a sea or for a Mountain,
    /// whose valley takes everything below the horizon (Q4).
    sea: Option<Arc<SeaEdge>>,
    /// Lake: the frame its gusts are worked out in (`gust`, `lee`), once.
    gusts: Option<GustFrame>,
    /// The rain falling on its water (rain_water.rs; the weather lane, 2026-11-09): the Lake's and the skyline's sea's
    /// mirror takes the rain's rings and sheen (`with_rain`). None without rain or under snow.
    rain: Option<RainOnWater>,
    /// The damp film's slopes (variance per axis) on the main, second and third grounds (`damp_films`), which
    /// `damp_slopes_at` lays as the albedo's shares are laid.
    films: [f32; 3],
    /// A Road laid as a runway (runway.rs): where its pavement ends, its paint's and its rubber's share; with its
    /// paint's colour (the recipe's `alt`, tinted). None for a road and every other kind.
    runway: Option<(Runway, Vec3f)>,
    /// A runway's lights (runway.rs), lit as the street lamps are (`lamps_lit`); None without them.
    runway_lights: Option<RunwayLights>,
    /// Road: the share of its paint a weathered surface leaves (`weathered_paint`; 1 unweathered).
    paint_kept: f32,
    /// Beach: its shore (the GPU shader's CPU twin), None for the other kinds.
    beach: Option<BeachShore>,
    /// Lake as the open sea (`FloorParams::open_sea`): the Beach's ocean for its wind (`BeachShore::open_sea`), its
    /// water's body, and the wake of the ship under the viewer (yacht/wake.rs). None for a lake and the other kinds.
    open_sea: Option<(BeachShore, Vec3f, Option<super::yacht::wake::Wake>)>,
    /// A yacht's deck standing on it (props "yacht aft deck"): where it stands, for its own lights (yacht/lights.rs),
    /// lit as the street lamps are (`lamps_lit`).
    deck: Option<super::mesh_scene::Instance>,
    /// Whether that deck is a yacht's foredeck (props "yacht foredeck": its own lights, yacht/lights.rs `fore_lamps`).
    deck_fore: bool,
    /// The deck's own lights switched on (`FloorParams::yacht_lights`; they light only after dusk, `lamps_lit`), and
    /// the foredeck's roof lamps with them (`FloorParams::yacht_roof_lamps`).
    deck_lights: bool,
    roof_lamps: bool,
    /// From the eye, per azimuth (SEA_SEEN_AZIMUTHS round from north), the nearest the open sea shows past the deck's
    /// mesh, metres along the ground (`sea_seen_from`): made the first time the lights under the hull are asked for.
    sea_seen: Arc<std::sync::OnceLock<Vec<f32>>>,
    /// Whether the summit with the ruin stands on it (props "summit ruin", summit/mod.rs): its ground is a mesh whose
    /// plateau falls past the flat ground, so the meshes' looks run on under it (`relief_below_m`).
    summit_ruin: bool,
    /// Grass: a football pitch on it (pitch.rs); None for every other floor and under snow weather.
    pitch: Option<Pitch>,
    /// The near reach the attached planes were drawn with (`with_planes_reach`), where a pitch's mown turf draws its
    /// share of the wear (`FloorFar::pitch_near`): a held ask's is half the full reach. Without planes, the full one.
    planes_reach: f32,
}

/// The Lake's gusts' frame (`FloorModel::gusts`): the ripples' seeded wind, the direction it blows toward (x, z, as
/// `ripple_waves` turns them), and the shore's sector's two edges (None at Shore 0), each its direction out from the
/// eye's foot and its normal into the land (x, z, x, z).
#[derive(Clone, Copy, Debug)]
struct GustFrame {
    wind: [f32; 2],
    edges: Option<[[f32; 4]; 2]>,
}

impl GustFrame {
    /// The frame of seed `seed` and Shore `shore` (0..1: the sector Shore x 90 degrees either side of straight behind).
    fn new(seed: u32, shore: f32) -> GustFrame {
        let wind = std::f32::consts::TAU * hash01(seed as i32, 0, 0, 0x7199);
        let sector = shore * std::f32::consts::FRAC_PI_2;
        let behind = LAKE_FRONT_AZ_DEG.to_radians() + std::f32::consts::PI;
        // (an edge at azimuth e runs out along (sin e, -cos e); the land lies toward the rising azimuth from the first,
        // the falling one from the second)
        let edge = |e: f32, side: f32| [e.sin(), -e.cos(), side * e.cos(), side * e.sin()];
        GustFrame { wind: [wind.cos(), wind.sin()], edges: (sector > 0.0).then(|| [edge(behind - sector, 1.0), edge(behind + sector, -1.0)]) }
    }
}

/// The mirror's normal over rippled water at ground point (x, z) seen along a look of depression sine `s`: the resolved
/// ripples' `normal` turned toward the eye by the mean slope of the facets the eye sees among the slopes the texel
/// leaves unresolved (variance `left` per axis). At a grazing look rough water hides its facets turned away, so what it
/// mirrors lies higher in the sky, and glassy water mirrors the horizon: Smith's visible-normal mean for Gaussian
/// slopes of deviation sigma, sigma Phi(t) / (t Phi(t) + phi(t)) with t the look's slope over sigma (1.25 sigma at
/// the horizon, nothing looking down). `normal` itself where nothing is unresolved.
pub(crate) fn visible_tilt(normal: Vec3f, left: f32, x: f32, z: f32, s: f32) -> Vec3f {
    let r = (x * x + z * z).sqrt();
    if !(left > 0.0) || !(r > 0.0) || !(normal.y > 0.0) {
        return normal;
    }
    let sigma = left.sqrt();
    let t = s / (1.0 - s * s).max(1.0e-12).sqrt() / sigma;
    let tilt = sigma * visible_mean(t);
    // (toward the eye: the ground point's direction from it, reversed)
    vec3f(normal.x / normal.y - tilt * x / r, 1.0, normal.z / normal.y - tilt * z / r).normalize()
}

/// The mean slope toward the eye of the facets it sees, in deviations of Gaussian slopes, for a look whose slope is
/// `t` deviations: Phi(t) / (t Phi(t) + phi(t)) (`visible_tilt`; 1.25 at the horizon).
fn visible_mean(t: f32) -> f32 {
    let (cdf, pdf) = normal_cdf_pdf(t);
    cdf / (t * cdf + pdf)
}

/// The standard normal distribution's CDF (by its tanh form, within 3e-4) and density at `t`.
fn normal_cdf_pdf(t: f32) -> (f32, f32) {
    (0.5 * (1.0 + (0.797_884_6 * (t + 0.044_715 * t * t * t)).tanh()), (-0.5 * t * t).exp() * 0.398_942_3)
}

/// How far the facets `mirror_lobe` spreads the mirror by turn its elevation, along the look `d` (unit, below the
/// horizon) over water leaving `rough` per axis unresolved: the standard deviation, radians, of twice their visible
/// slopes along the look (of the density (t + u) phi(u) from u = -t: its mean Phi / Z, its mean square
/// (t Phi + 2 phi) / Z, Z = t Phi + phi). 0 without unresolved slopes.
pub(crate) fn mirror_spread(d: Vec3f, rough: f32) -> f32 {
    let s = (-d.y).min(1.0);
    if !(rough > 0.0) || !(s > 0.0) {
        return 0.0;
    }
    let sigma = rough.sqrt();
    let t = s / (1.0 - s * s).max(1.0e-12).sqrt() / sigma;
    let (cdf, pdf) = normal_cdf_pdf(t);
    let z = t * cdf + pdf;
    let mean = cdf / z;
    2.0 * sigma * ((t * cdf + 2.0 * pdf) / z - mean * mean).max(0.0).sqrt()
}

/// What water of normal `n` mirrors along the look `d` (unit): `d` reflected about it, held above the horizon (a facet
/// that would mirror the ground mirrors the horizon's sky instead).
pub(crate) fn mirror_of(d: Vec3f, n: Vec3f) -> Vec3f {
    let m = d - n * (2.0 * d.dot(n));
    if m.y > 0.0 { m } else { vec3f(m.x, 1.0e-4, m.z).normalize() }
}

/// The facets one texel of rippled water mirrors the sky by (plan hdri-8 §3.8; the dunes lane's fixes, 2026-11-09):
/// `node(m, c, w)` for each, its mirror direction m (`mirror_of`), the cosine c of the look against it (its Fresnel's)
/// and its weight w (the weights sum to 1). The texel's water mirrors the sky through every facet it sees among the
/// slopes it leaves unresolved, `rough` per axis round their visible mean `normal` (`visible_tilt`, along the look
/// `d`, unit, below the horizon): Smith's visible slopes along the look's plane, density (t + u) phi(u) from u = -t
/// (the facets turned away from the eye) in deviations, t the look's slope over sigma, on a grid of MIRROR_LOBE_DU
/// deviations, or of half the mirror's elevation `step` (radians) where that is coarser (the spacing of the table the
/// caller reads the facets' sky from: a finer grid finds nothing more in it), at most MIRROR_LOBE_DU_MOST.
/// Across the look's plane a facet turns the mirror by its slope times twice the look's own, which at the grazing
/// looks rough water spreads its mirror at is too little to spread. Where the mirror's lookup is one direction (no
/// unresolved slopes, a level look) one node: `normal` itself, weight 1.
/// At the default Ripples the far water's facets mirror the sky from the horizon to some 20 degrees up, about 9 on
/// average: a lookup along their mean alone loses the low sky's light (a skyline's city, the haze band, a sunset's
/// glow), which these spread back over the water.
pub(crate) fn mirror_lobe(d: Vec3f, normal: Vec3f, rough: f32, step: f32, node: &mut dyn FnMut(Vec3f, f32, f32)) {
    let s = (-d.y).min(1.0);
    let h = (d.x * d.x + d.z * d.z).sqrt();
    if !(rough > 0.0) || !(h > 0.0) || !(s > 0.0) || !(normal.y > 0.0) {
        node(mirror_of(d, normal), (-d.dot(normal)).clamp(0.0, 1.0), 1.0);
        return;
    }
    let sigma = rough.sqrt();
    let t = s / (1.0 - s * s).max(1.0e-12).sqrt() / sigma;
    let mean = visible_mean(t);
    // the grid's midpoints from where the facets turn their backs to the eye, and their weights (a facet's slope u
    // deviations turns the mirror's elevation by about 2 sigma u)
    let du = (0.5 * step / sigma).clamp(MIRROR_LOBE_DU, MIRROR_LOBE_DU_MOST);
    let from = (-t).max(-MIRROR_LOBE_U);
    let count = (((MIRROR_LOBE_U - from) / du).ceil() as usize).clamp(1, MIRROR_LOBE_NODES);
    let mut weights = [0.0f32; MIRROR_LOBE_NODES];
    let mut total = 0.0f32;
    for (i, w) in weights.iter_mut().enumerate().take(count) {
        let u = from + (i as f32 + 0.5) * du;
        *w = (t + u).max(0.0) * (-0.5 * u * u).exp();
        total += *w;
    }
    if !(total > 0.0) {
        node(mirror_of(d, normal), (-d.dot(normal)).clamp(0.0, 1.0), 1.0);
        return;
    }
    // each facet's slope: the mean's, turned along the look by its own visible slope less the mean (away from the eye
    // is along the look's horizontal direction)
    let (hx, hz) = (d.x / h, d.z / h);
    let (px, pz) = (normal.x / normal.y, normal.z / normal.y);
    for (i, &w) in weights.iter().enumerate().take(count) {
        let u = from + (i as f32 + 0.5) * du;
        let k = sigma * (mean - u);
        let n = vec3f(px + k * hx, 1.0, pz + k * hz).normalize();
        node(mirror_of(d, n), (-d.dot(n)).clamp(0.0, 1.0), w / total);
    }
}

/// The ripples' waves of seed `seed` (`FloorModel::waves`): around one seeded wind, the shorter the wider their spread.
fn ripple_waves(seed: u32) -> [[f32; 5]; RIPPLE_WAVES] {
    let wind = std::f32::consts::TAU * hash01(seed as i32, 0, 0, 0x7199);
    std::array::from_fn(|k| {
        let spread = 0.7 + 0.8 * k as f32 / (RIPPLE_WAVES - 1) as f32;
        let angle = wind + spread * (2.0 * hash01(seed as i32, k as i32, 1, 0x7199) - 1.0);
        let phase = std::f32::consts::TAU * hash01(seed as i32, k as i32, 2, 0x7199);
        let bend = std::f32::consts::TAU * hash01(seed as i32, k as i32, 3, 0x7199);
        [angle.cos(), angle.sin(), std::f32::consts::TAU / RIPPLE_WAVELENGTHS_M[k], phase, bend]
    })
}

/// How far from the viewer the lamps' and the guardrail's shadows are drawn on the ground, metres.
const SHADOW_REACH_M: f32 = 250.0;
/// The key light's disc as a shadow's edge sees it, radians in radius: the sun's (or the moon's) 0.27 degrees and
/// the bright air close round it.
pub(crate) const KEY_DISC: f32 = 0.0075;
/// A key lower than this (its sine) casts no shadow from a mesh scene: they run out of sight.
pub(crate) const KEY_LOWEST: f32 = 0.035;
/// A texel whose footprint on the ground is finer than this (metres) is finer than a shadow's sharpest edge (a
/// caster half a metre off blurs it over KEY_DISC of that each way).
const FINE_FOOTPRINT_M: f32 = 0.006;
/// How far round the key its aureole is taken (degrees): the part of the sky a crown that shades the ground hides
/// from it with the key (`FloorModel::aureole`).
pub const AUREOLE_DEG: f32 = 25.0;

/// The share of a room's light a guardrail keeps off the ground under its beam, and how far that dark reaches toward
/// the road, metres (`FloorModel::rail_contact`).
const RAIL_CONTACT: f32 = 0.4;
const RAIL_CONTACT_M: f32 = 0.3;
/// The looks a ground point takes at the sky to find how much of it the guardrail hides: eight round the turn at 30
/// and 60 degrees up and one straight up, each with its share of a level face's sky light (the cosine's).
const SKY_LOOKS: [(f32, f32, f32, f32); 9] = [
    (0.8660, 0.5, 0.0, 0.0732),
    (-0.8660, 0.5, 0.0, 0.0732),
    (0.0, 0.5, 0.8660, 0.0732),
    (0.0, 0.5, -0.8660, 0.0732),
    (0.3536, 0.8660, 0.3536, 0.1268),
    (-0.3536, 0.8660, 0.3536, 0.1268),
    (0.3536, 0.8660, -0.3536, 0.1268),
    (-0.3536, 0.8660, -0.3536, 0.1268),
    (0.0, 1.0, 0.0, 0.2),
];

use crate::patterns::smooth;

/// The mean share of a weathered Road's paint left at Weathering `z` (makepad_floor's `mod.draw.FloorWeathered`,
/// `wz_kept`): a film 0.18 thick at 1 (`rw_film`: 1 - 0.82 z), on a `runway` whole at 0 and a faint ghost 0.035 thick
/// at 1 (`wz_film`: 0.035 + 0.965 (1 - z)^2), gone in stretches (the share a threshold at 0.6 (z - 1) keeps of its noise
/// with every octave faded: half at 1), and broken off where the surface under it ravels, at about the density z on the
/// whole, whose mean share is `wz_mean`'s threshold on its noise with every octave faded. 1 at 0.
pub fn weathered_paint(z: f32, runway: bool) -> f32 {
    if !(z > 0.0) {
        return 1.0;
    }
    let t = 0.36 * (1.0 - z.clamp(0.0, 1.6));
    let tg = 0.6 * (z - 1.0);
    let film = if runway { 0.035 + 0.965 * (1.0 - z) * (1.0 - z) } else { 1.0 - 0.82 * z };
    film * smooth(tg - 0.6724, tg + 0.6724, 0.0) * (1.0 - smooth(t - 0.325, t + 0.325, 0.0))
}

/// An edge at `x` = 0 softened over `width` (a footprint): 0 well below, 1 well above; a hard step at width 0.
fn soft_step(x: f32, width: f32) -> f32 {
    if width > 0.0 {
        smooth(-0.5 * width, 0.5 * width, x)
    } else if x > 0.0 {
        1.0
    } else if x < 0.0 {
        0.0
    } else {
        0.5
    }
}

/// How much of an octave a wavelength `ratio` ground footprints long keeps (§3.9): smooth(BAND_GONE, BAND_FULL, ratio).
fn band_ratio(ratio: f32) -> f32 {
    let t = ((ratio - BAND_GONE) * (1.0 / (BAND_FULL - BAND_GONE))).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Value noise in 0..1 on a unit lattice (mean 0.5), one integer hash a corner and a cubic fade: the distant map's
/// octaves, cheap enough for every texel of a 4K bake's lower half.
pub(crate) fn cell_noise(x: f32, z: f32, seed: u32) -> f32 {
    cell_noise_on(x, z, x.floor(), z.floor(), seed)
}

/// `cell_noise` with its lattice corner (fx, fz) = (floor x, floor z) given, for a caller that floors without the
/// library call (pitch.rs): the same values.
#[inline(always)]
pub(crate) fn cell_noise_on(x: f32, z: f32, fx: f32, fz: f32, seed: u32) -> f32 {
    let (tx, tz) = (x - fx, z - fz);
    let (ix, iz) = (fx as i32 as u32, fz as i32 as u32);
    let corner = |i: u32, j: u32| {
        let mut h = i.wrapping_mul(0x8da6_b343) ^ j.wrapping_mul(0xd816_3841) ^ seed;
        h ^= h >> 15;
        h = h.wrapping_mul(0x2c1b_3c6d);
        h ^= h >> 12;
        h = h.wrapping_mul(0x297a_2d39);
        h ^= h >> 15;
        (h >> 8) as f32 * (1.0 / 16_777_216.0)
    };
    let (sx, sz) = (tx * tx * (3.0 - 2.0 * tx), tz * tz * (3.0 - 2.0 * tz));
    let a = corner(ix, iz) + (corner(ix.wrapping_add(1), iz) - corner(ix, iz)) * sx;
    let b = corner(ix, iz.wrapping_add(1)) + (corner(ix.wrapping_add(1), iz.wrapping_add(1)) - corner(ix, iz.wrapping_add(1))) * sx;
    a + (b - a) * sz
}

fn v3(a: [f32; 3]) -> Vec3f {
    vec3f(a[0], a[1], a[2])
}

fn arr3(v: Vec3f) -> [f32; 3] {
    [v.x, v.y, v.z]
}

impl FloorModel {
    /// The kinds' material constants (the table in [`FloorRecipe`]'s notes).
    pub fn recipe(kind: FloorKind) -> FloorRecipe {
        let r = |albedo, alt, under, roughness| FloorRecipe { albedo, alt, under, roughness };
        match kind {
            FloorKind::Grass => r([0.11, 0.19, 0.05], [0.35, 0.28, 0.12], [0.20, 0.15, 0.10], 0.8),
            FloorKind::Sand => r([0.55, 0.35, 0.16], [0.60, 0.39, 0.185], [0.49, 0.305, 0.135], 0.9),
            FloorKind::Snow => r([0.85, 0.85, 0.85], [0.88, 0.88, 0.90], [0.76, 0.77, 0.80], 0.7),
            FloorKind::Rock => r([0.23, 0.205, 0.17], [0.30, 0.27, 0.215], [0.15, 0.12, 0.09], 0.85),
            FloorKind::Road => r([0.105, 0.099, 0.092], [0.65, 0.65, 0.62], [0.18, 0.205, 0.113], 0.75),
            FloorKind::Plaza => r([0.25, 0.235, 0.215], [0.11, 0.10, 0.085], [0.06, 0.08, 0.03], 0.7),
            FloorKind::Mountain => r([0.24, 0.185, 0.14], [0.12, 0.095, 0.055], [0.22, 0.17, 0.13], 0.85),
            FloorKind::Lake => r([0.30, 0.27, 0.22], [0.014, 0.020, 0.020], [0.20, 0.15, 0.10], 0.8),
            // the regolith (the Moon's normal albedo), the hills' paler highland soil, the rocks: the neutral greys of the
            // Apollo surface photographs, whose film the sun balanced (R/G 1.00, B/G 0.99 over their soil; the scene's
            // star at the Sun's temperature lights white, so a warmer grey here tints the whole ground)
            FloorKind::Moon => r([0.12, 0.1187, 0.1163], [0.1643, 0.1627, 0.1594], [0.157, 0.1555, 0.1523], 1.0),
            // pale coral sand (the island proof's, a little under its base for the bits of grey and pink in it); the
            // lagoon's water body over its sand 2-4 m down, as the host shows a water's bed (x 1/0.35); the sand behind
            // the vegetation line, 0.775 of it humus (the near relief's mean share)
            FloorKind::Beach => r([0.80, 0.70, 0.58], [0.10, 0.50, 0.52], [0.312, 0.262, 0.20], 0.85),
        }
    }

    /// The Beach's recipe for its sand (`FloorParams::beach_sand`): white coral sand is the Beach's own (`recipe`), as
    /// it has always been drawn. Another sand takes its albedo; the island behind the vegetation line keeps its humus
    /// (`under` is the sand with 0.775 of it humus, so the sand's share moves with the sand), and the lagoon's mean
    /// water (`alt`) takes the sand's ratio to the coral sand, as its bed does (`BeachShore`'s `lc`, the shader's
    /// `lc` from the albedo). The wet band follows on its own (the GPU's `alw0` is the sand's mean, saturated).
    pub fn beach_recipe(sand: BeachSand) -> FloorRecipe {
        let white = FloorModel::recipe(FloorKind::Beach);
        let albedo = match sand {
            BeachSand::WhiteCoral => return white,
            BeachSand::YellowQuartz => BEACH_YELLOW_QUARTZ,
        };
        let under = [0, 1, 2].map(|i| white.under[i] + 0.225 * (albedo[i] - white.albedo[i]));
        let alt = [0, 1, 2].map(|i| white.alt[i] * albedo[i] / white.albedo[i]);
        FloorRecipe { albedo, alt, under, roughness: white.roughness }
    }

    /// The far model of `floor` (read as clamp() holds it) under a weather that snows (`snow`): its kind's mean
    /// material, the distant map's seed, and each zone's albedo, worked out once.
    pub fn new(floor: &FloorParams, snow: bool) -> FloorModel {
        FloorModel::new_par(floor, snow, &super::caster::serial_rows)
    }

    /// [`Self::new`] with a pitch's grids made a row at a time through `run` (`Pitch::new_par`), as the Env's other
    /// per-bake tables are; the same model.
    pub fn new_par(floor: &FloorParams, snow: bool, run: &dyn Fn(usize, &(dyn Fn(usize) + Sync))) -> FloorModel {
        let floor = floor.clamped();
        let kind = floor.kind();
        // (the open sea never freezes and holds no snow: snow weather falls into the water, as on the skyline's sea)
        let snow = snow && !(kind == FloorKind::Lake && floor.open_sea.is_some());
        let recipe = if kind == FloorKind::Beach { FloorModel::beach_recipe(floor.beach_sand_kind()) } else { FloorModel::recipe(kind) };
        let tint = v3(floor.tint);
        let numbers = floor.kind_numbers();
        let snowed = |c: Vec3f, cover: f32| if snow { c.mix(v3(SNOW_ALBEDO), cover) } else { c };
        let (albedo, alt, under) = (v3(recipe.albedo) * tint, v3(recipe.alt) * tint, v3(recipe.under) * tint);
        // the field beside a road and a lake's far bank: Grass at its own default dryness, under this floor's tint
        let field = grass_mean(&FloorModel::recipe(FloorKind::Grass), 0.2, 0.5) * tint;
        let mut model = FloorModel {
            kind,
            seed: floor.seed,
            eye: floor.eye_m,
            reach: floor.detail_m,
            numbers,
            recipe,
            snow,
            vary: true,
            main: albedo,
            main_slope: Vec3f::default(),
            drift: (alt - albedo) * DISTANT_HUE,
            second: Vec3f::default(),
            third: Vec3f::default(),
            road: RoadPath::new(0.0, 0.0, 0.0),
            half: 0.0,
            rail: None,
            meshes: None,
            aureole: 0.0,
            sun_maps: None,
            ground_sky: None,
            mesh_glow: [Vec3f::default(); super::mesh_light::GLOW_BANDS],
            lamps_lit: 0.0,
            runway_lit: None,
            haze: 1.0,
            verge: VERGE_M,
            summit: SUMMIT_MIN_M,
            field,
            waves: [[0.0; 5]; RIPPLE_WAVES],
            skyline: false,
            sea: None,
            gusts: None,
            rain: None,
            films: damp_films(&floor),
            runway: None,
            runway_lights: None,
            paint_kept: 1.0,
            beach: None,
            open_sea: None,
            deck: None,
            deck_fore: false,
            deck_lights: true,
            roof_lamps: false,
            sea_seen: Arc::default(),
            summit_ruin: false,
            pitch: None,
            planes_reach: floor.detail_m,
        };
        match kind {
            // (a field's mean depends on the look's depression: `main_at`)
            FloorKind::Grass => {
                // linear in s: worked out at 0 and 1
                let cover = grass_snow(floor.grass_length_m);
                let at0 = snowed(grass_mean(&recipe, floor.dryness, 0.0) * tint, cover);
                let at1 = snowed(grass_mean(&recipe, floor.dryness, 1.0) * tint, cover);
                model.main = at0;
                model.main_slope = at1 - at0;
                // (under snow weather the pitch is buried with the rest; its bare soil is the kind's, untinted: the
                // tint sets the turf's olive, not the soil under it)
                if !snow {
                    model.pitch = Pitch::new_par(&floor, v3(recipe.under), run);
                }
            }
            FloorKind::Sand => model.main = snowed(albedo, 0.9),
            // fresh powder over snow is snow
            FloorKind::Snow => {}
            FloorKind::Rock => model.main = snowed(albedo.mix(alt, 0.15 + 0.6 * floor.gravel), 0.85),
            FloorKind::Road => {
                let (lanes, lane) = floor.paved();
                let width = lanes as f32 * lane;
                // a dashed centre line (12 cm, a third of its length) and two 15 cm edge lines; a runway's paint lies
                // where it is painted (`sample_with`), the band's own mean the asphalt's
                // (a weathered road's paint thin and broken: `weathered_paint`)
                model.paint_kept = weathered_paint(floor.weathering(), floor.runway());
                let paint = if floor.markings && !floor.runway() { (0.12 / 3.0 + 2.0 * 0.15) / width * model.paint_kept } else { 0.0 };
                model.runway = Runway::of(&floor, 0.5 * width).map(|r| (r, alt));
                // under snow the road is white but for two slush tracks a lane (Q5): 2 x 0.5 m of each lane
                model.main = if snow { v3(SNOW_ALBEDO).mix(v3(SLUSH_ALBEDO), 1.0 / lane) } else { albedo.mix(alt, paint) };
                // what lies beside the road: the field, or a material of its own meeting the asphalt's edge. With a
                // Field tint of its own the field is the Grass at the floor's own Dryness under that tint (the Tint is
                // then the road's alone); without one, as before, the Grass at its default dryness under the Tint
                let grass = match floor.field_tint {
                    Some(t) => grass_mean(&FloorModel::recipe(FloorKind::Grass), floor.dryness, 0.5) * v3(t),
                    None => field,
                };
                let beside = road_beside(&floor, tint).unwrap_or(grass);
                // the verge's mean: the shoulder's gravel and the field's grass in patches (the near relief's `gravel`);
                // a weathered road's gravel is its own under the Tint, half the verge's mean, else as before the gravel
                // keeps the verge's mean the recipe's
                let gravel_own = floor.weathering() > 0.0 && road_beside(&floor, tint).is_none();
                model.second = snowed(if gravel_own { under.mix(grass, 0.5) } else { under }, 1.0);
                // (a runway's 1.2 m strip: the asphalt's crumbs and soil, a warmer grey of its own, half under the lawn's
                // loose clumps: the GPU's `rwy_gravel`)
                if floor.runway() && road_beside(&floor, tint).is_none() {
                    model.second = snowed((albedo * v3([1.15, 1.05, 0.88])).mix(grass, 0.5), 1.0);
                }
                model.field = beside;
                model.third = snowed(beside, 1.0);
                model.verge = floor.verge_m();
                model.road = RoadPath::new(floor.heading_deg, floor.signed_curve_radius(), floor.curve_start()).across(floor.road_across());
                model.half = 0.5 * width;
                model.runway_lights = model.runway.as_ref().and_then(|(runway, _)| RunwayLights::new(runway, &floor, model.road.point(0.0).1, model.half, model.eye));
                model.rail = super::guardrail::Guardrail::along(&floor, &model.road, model.half, model.eye);
                model.drift = (grass - under) * DISTANT_HUE;
            }
            FloorKind::Plaza => {
                let joint = match floor.pattern() {
                    FloorPattern::Square => 2.0 * 0.01 / floor.tile_m,
                    FloorPattern::Herringbone => 3.0 * 0.01 / floor.tile_m,
                    FloorPattern::Cobbles | FloorPattern::Fan => 2.0 * 0.015 / floor.tile_m,
                    // saw cuts 4 mm wide
                    FloorPattern::Concrete => 2.0 * 0.004 / floor.tile_m,
                }
                .min(0.5);
                // the joints' fill (the GPU's ask takes it as the recipe's `alt`, `kinds_recipe`) and the share of the
                // joints' moss it keeps: open joints moss over, sand less, mortar little
                let (fill, keeps) = match floor.joints() {
                    PlazaJoints::Open => (recipe.alt, 1.0),
                    PlazaJoints::Sand => (PLAZA_SAND, 0.6),
                    PlazaJoints::Mortar => (PLAZA_MORTAR, 0.3),
                };
                model.recipe.alt = fill;
                let moss = keeps * 0.3 * hash01(floor.seed as i32, 7, 3, 0x91a2);
                model.main = snowed(albedo.mix((v3(fill) * tint).mix(under, moss), joint), 1.0);
            }
            FloorKind::Mountain => {
                model.main = snowed(albedo, 0.85);
                model.summit = SUMMIT_MIN_M * (1.0 + hash01(floor.seed as i32, 11, 5, 0x5a17));
                // the far valley is its flat floor: its crops in their shares (the GPU's `crop` and `crops`): green (the
                // Grass field's mean), dark (0.55 of it), ripening (half green, half ripe), ripe (the valley's dry grass at
                // 2.4 times its albedo) and fallow (0.8 of the valley's rock); under the snow line's share on the flat
                // floor, at 0 of Height with its noise under the footprint (the GPU's `fsn`: smoothstep(line - 0.04,
                // line + 0.04, 0), half at Snow line 0, none from 0.04)
                let ripe = alt * 2.4;
                let crops = field * 0.3 + field * (0.55 * 0.12) + field.mix(ripe, 0.5) * 0.16 + ripe * 0.2 + under * (0.8 * 0.22);
                let t = ((0.04 - floor.snow_line) / 0.08).clamp(0.0, 1.0);
                model.second = snowed(crops.mix(v3(SNOW_ALBEDO), t * t * (3.0 - 2.0 * t)), 0.85);
                // (the far parcels' hue drifts between green and ripe)
                model.drift = (ripe - field) * DISTANT_HUE;
            }
            FloorKind::Lake => {
                model.main = if snow { v3(ICE_ALBEDO).mix(v3(SNOW_ALBEDO), ICE_SNOW_SHARE) } else { alt };
                model.second = snowed(albedo, 1.0);
                model.third = snowed(under.mix(field, 0.5), 1.0);
                model.drift = (field - under) * DISTANT_HUE;
                model.waves = ripple_waves(floor.seed);
                model.gusts = Some(GustFrame::new(floor.seed, numbers[2]));
                if let Some(sea) = floor.open_sea.as_ref() {
                    let wake = sea.wake.as_ref().map(|w| {
                        let h = w.heading_deg.to_radians();
                        let back = [-h.sin(), h.cos()];
                        super::yacht::wake::Wake { stern: [back[0] * w.stern_m, back[1] * w.stern_m], back, speed: w.speed_ms, beam: w.beam_m, hull: w.length_m }
                    });
                    model.open_sea = Some((BeachShore::open_sea(&floor, sea.wind_ms, sea.wind_from_deg), OPEN_SEA_BODY, wake));
                }
            }
            // the regolith (the planes run on to the horizon and over it: the far model is what a bare lookup reads)
            FloorKind::Moon => model.main = snowed(albedo, 0.85),
            FloorKind::Beach => {
                // (the sand, the island behind the vegetation line, and their mean with the water for the light the
                // ground throws up: half the turn is sea, whose diffuse light is its bed's as the host's water shows it,
                // at 0.35: the recipe's lifted bed in raw threw a bright green-cyan up on the low sky and the clouds)
                model.second = snowed(albedo, 1.0);
                model.third = snowed(under, 1.0);
                model.main = model.second.mix(v3(recipe.alt) * 0.35, 0.5);
                model.drift = (under - albedo) * DISTANT_HUE;
                model.beach = Some(BeachShore::new(&floor));
            }
        }
        model.overgrow(&floor, snow);
        let deck = floor.props.as_ref().and_then(|props| props.items.iter().find(|item| item.shape == "yacht aft deck" || item.shape == "yacht foredeck"));
        model.deck_fore = deck.is_some_and(|item| item.shape == "yacht foredeck");
        model.deck_lights = floor.yacht_lights();
        model.roof_lamps = model.deck_fore && floor.yacht_roof_lamps();
        model.summit_ruin = floor.props.as_ref().is_some_and(|props| props.items.iter().any(|item| item.shape == "summit ruin"));
        model.deck = deck.map(|item| {
            let foot = vec3f(item.east_m, ground_y_at(&floor, item.east_m, -item.north_m), -item.north_m);
            super::mesh_scene::Instance::standing(0, foot, item.turn_deg.unwrap_or(0.0).to_radians(), 0.0, 0.0, 1.0, 0)
        });
        model
    }

    /// Overgrowth (`FloorParams::overgrowth`) in the far model: the moss and fine grass along the cracks and joints
    /// (the GPU's `mod.draw.FloorMoss`: its band's mean share in `OVERGROWTH_MOSS`) and the plants' mean cover where
    /// the planes hand over (twice the near reach down; the GPU's `og_mean`, `overgrowth_cover`) in their mean colour
    /// (`overgrowth_plants`) over each zone, and on a road the verge's grass creeping over the asphalt's edge as a
    /// fringe. Under snow weather the cover buries them, but for the edge's creep (the GPU's moves it under snow too);
    /// at 0 nothing changes.
    fn overgrow(&mut self, floor: &FloorParams, snow: bool) {
        let og = floor.overgrowth();
        if !(og > 0.0) {
            return;
        }
        // the verge creeping over the asphalt's edges (the GPU's `og_creep`), as the near relief: not a room's floor;
        // beside grass the shoulder taken over in patches and its ragged fringe of tongues (half of the band) by the
        // crept edge, three quarters of it at Overgrowth 1; beside the rest the shoulder's ground
        if self.kind == FloorKind::Road && floor.beside() != RoadBeside::Room {
            let creep = (og * OVERGROWTH_CREEP_M * 2.0 / (2.0 * self.half)).min(1.0);
            let over = if floor.beside() == RoadBeside::Grass { self.second.mix(self.field, 0.75 * og) } else { self.second };
            self.main = self.main.mix(over, creep);
        }
        if snow {
            return;
        }
        let s = (self.eye / (2.0 * self.reach)).atan().sin();
        let tint = v3(floor.tint);
        // the growth's reach out from a course (the GPU's `mo_reach`, its mean), its band's width (full within the
        // reach, soft to 1.3 of it: `og_band` at k 1) times its cushions' mean (`MOSS_CUSHIONS`), and the share of the
        // courses it has taken by Overgrowth (`mo_take`'s sh before a kind's say, `moss_patch`)
        let reach = 0.006 + 0.02 * og;
        let width_m = 2.3 * reach * MOSS_CUSHIONS;
        let sh = (1.15 * og).min(1.0);
        // (each kind's cells, largest plant, share of rosettes, uprightness, mean say and dryness, as its GPU shader's
        // `og_cell`, `og_size`, `og_rshare`, `og_upright`, `og_dens` and `og_dry`)
        let cover = |cell: f32, size: [f32; 2], rshare: f32, upright: f32, say: f32| overgrowth_cover(cell, size, rshare, upright, say, og, s);
        let moss = |dry: f32| v3(OVERGROWTH_MOSS[0]).mix(v3(OVERGROWTH_MOSS[1]), dry * dry) * tint * OVERGROWTH_MOSS_SHADE;
        match self.kind {
            FloorKind::Road => {
                let wr = floor.wear;
                let width = 2.0 * self.half;
                let lane = floor.paved().1;
                // the band along the cracks (their length a square metre grows with Wear, `ROAD_CRACKS_M`), along the
                // fatigue mesh's lines in the wheel paths (`road_fatigue`) and the edge seams' (5.5 cm and 0.75 reach
                // each, its mean kept as the footprint widens it: `og_mask`), lining a share of them that is the whole
                // of sh by the edges and 0.75 of it from 2.5 m in (`ek`: the half width's mean of that ramp)
                let hw = self.half;
                let ek = (hw.min(0.5) + 0.5 * (hw - 0.5).clamp(0.0, 2.0)) / hw.max(0.01);
                let lined = moss_patch(sh * (0.75 + 0.25 * ek));
                let (fat, fat_m) = road_fatigue(wr, lane);
                let band = (ROAD_CRACKS_M * wr * wr + fat_m) * width_m * lined
                    + 2.0 * (0.055 + 0.75 * reach) * MOSS_CUSHIONS * moss_patch(sh) / width;
                self.main = self.main.mix(moss(0.2), band.min(1.0));
                // the plants in the cracks (their hearts within 0.61 of the largest radius of a course, `og_dens`: a band
                // 1.4 of it wide; by the edges 0.055 and 0.75 of it, 0.8 of the say) and the fatigue mesh's share of
                // the wheel paths (0.6 of it)
                let rp = 0.61 * 0.075 * (0.6 + 0.4 * og);
                let say = (0.5 + 0.5 * wr) * (ROAD_CRACKS_M * wr * wr * 1.4 * rp * 0.75 + 0.6 * fat + 0.8 * 2.0 * (0.055 + 0.75 * rp) / width);
                self.main = self.main.mix(overgrowth_plants(0.7, 0.0, 0.2) * tint, cover(0.25, [0.075, 0.3], 0.7, 0.0, say));
                if floor.beside() == RoadBeside::Grass {
                    // the shoulder taken over by the grass in patches (half of it at Overgrowth 1)
                    self.second = self.second.mix(self.field, 0.5 * og);
                }
            }
            FloorKind::Plaza => {
                // the joints filled and their edges spilled over by the reach either side (the band's share as the
                // units draw it, `plaza_band`), most in open joints
                let joint = self.plaza_joint(floor);
                let fill = match floor.joints() {
                    PlazaJoints::Open => 1.0,
                    PlazaJoints::Sand => 0.7,
                    PlazaJoints::Mortar => 0.35,
                };
                self.main = self.main.mix(moss(0.2), plaza_band(floor.pattern(), floor.tile_m, joint, reach) * MOSS_CUSHIONS * moss_patch(sh * fill));
                // (the joints' half width about a quarter of their share of a tile)
                let jh = (0.25 * joint * floor.tile_m).max(0.0005);
                let cell = (0.5 * floor.tile_m).clamp(0.12, 0.3);
                let size = [0.07f32.min(0.45 * cell), 0.2];
                // (the joint and the band of hearts either side of it, 0.55 of the mean radius each: `og_dens`)
                let say = fill * (joint * (1.0 + 0.55 * 0.675 * size[0] * (0.6 + 0.4 * og) / jh)).min(1.0);
                self.main = self.main.mix(overgrowth_plants(0.75, 0.0, 0.2) * tint, cover(cell, size, 0.75, 0.0, say));
            }
            FloorKind::Rock => {
                // the crevices on the slab's share (their length a square metre 1.25 / stone size, the band their width
                // and 0.7 of the reach either side: `og_crev`), between the stones (`rk_wsm`, their mean share 0.12)
                let st = floor.stone_m.max(0.05);
                let crev = ROCK_SLAB_SHARE * (1.25 / st * 2.0 * (0.8 * st * 0.037 + 0.7 * reach)).min(1.0);
                self.main = self.main.mix(moss(0.25), (crev * (1.0 - 0.12) * MOSS_CUSHIONS * moss_patch(sh)).min(1.0));
                self.main = self.main.mix(overgrowth_plants(0.6, 0.0, 0.25) * tint, cover(0.35, [0.075, 0.28], 0.6, 0.0, 0.05 + 0.2 * ROCK_SLAB_SHARE + 0.1 * (1.0 - ROCK_SLAB_SHARE)));
            }
            // dune grass in stands, bare sand between (every cell of a stand may hold one, about a third of the dune in
            // stands: the GPU's `og_dens`)
            FloorKind::Sand => self.main = self.main.mix(overgrowth_plants(0.0, 1.0, 0.45) * tint, cover(0.45, [0.2, 0.5], 0.0, 1.0, 0.37)),
            _ => {}
        }
    }

    /// The Plaza's joints' share of its ground (its pattern's joints over its tile size).
    fn plaza_joint(&self, floor: &FloorParams) -> f32 {
        match floor.pattern() {
            FloorPattern::Square => 2.0 * 0.01 / floor.tile_m,
            FloorPattern::Herringbone => 3.0 * 0.01 / floor.tile_m,
            FloorPattern::Cobbles | FloorPattern::Fan => 2.0 * 0.015 / floor.tile_m,
            FloorPattern::Concrete => 2.0 * 0.004 / floor.tile_m,
        }
        .min(0.5)
    }

    /// This floor under the skyline (plan hdri-8 §3.10): `skyline` whether the strip is drawn over it (Sky mode, its
    /// block on), and the strip's sea as the app hands it (`ImageSet::skyline_sea`), which the floor carries on below
    /// the strip (D2): water between its edges, a beach SEA_BEACH_M wide on the floor's own side of the shore. A Lake's
    /// water then runs on to the horizon (Q3); a Mountain takes no sea (its valley takes everything below the horizon,
    /// Q4). Without the skyline the floor is as it was, whatever sea is handed.
    pub fn with_skyline(mut self, skyline: bool, sea: Option<Arc<SeaEdge>>) -> FloorModel {
        self.skyline = skyline;
        // (a Beach draws its own sea)
        self.sea = sea.filter(|edge| skyline && !matches!(self.kind, FloorKind::Mountain | FloorKind::Beach) && edge.columns() > 0);
        if self.sea.is_some() && self.kind != FloorKind::Lake {
            self.waves = ripple_waves(self.seed);
        }
        self
    }

    /// Whether the skyline is drawn over this floor (`with_skyline`).
    pub fn under_skyline(&self) -> bool {
        self.skyline
    }

    /// The skyline's sea this floor carries on (`with_skyline`), None without one.
    pub fn sea(&self) -> Option<&Arc<SeaEdge>> {
        self.sea.as_ref()
    }

    /// The skyline's sea's bed and its beach as the GPU's ask takes them (`makepad_floor::FloorAsk::sea_ground`): the
    /// Lake's deep water body and its sand, untinted (`sea_over`'s), and the beach's width SEA_BEACH_M.
    pub fn sea_ground() -> [[f32; 4]; 2] {
        let r = FloorModel::recipe(FloorKind::Lake);
        [[r.alt[0], r.alt[1], r.alt[2], 0.0], [r.albedo[0], r.albedo[1], r.albedo[2], SEA_BEACH_M]]
    }

    /// This floor's water under the rain `rain` (`weather::rain_on_water`; the weather lane, 2026-11-09): the Lake's and
    /// the skyline's sea's mirror takes the rain's slopes, its young rings near the eye and the sheen of all of it
    /// (`sample_with`). None leaves the floor as it was, bit for bit.
    /// A Beach's water takes the sun's way down through it at the sun's elevation sine `sun_y` (as the GPU's planes
    /// take their key's); nothing for the other kinds.
    pub(crate) fn with_sun(mut self, sun: Vec3f) -> FloorModel {
        if let Some(beach) = &mut self.beach {
            beach.set_sun(sun);
        }
        self
    }

    /// A Beach's water and its reef's white water lit by the floor's key light as the GPU's planes are (`Env::floor_light`'s
    /// `key_dir`: the sun's disc by day, the moon after dusk, None between, when the planes take a key straight up for
    /// the water's way down and none for the white water's faces); nothing for the other kinds.
    pub(crate) fn set_key(&mut self, key: Option<Vec3f>) {
        if let Some(beach) = &mut self.beach {
            match key {
                Some(key) => {
                    beach.set_sun(key);
                    beach.sun_lit = true;
                }
                None => {
                    beach.set_sun(vec3f(0.0, 1.0, 0.0));
                    beach.sun_lit = false;
                }
            }
        }
    }

    pub(crate) fn with_rain(mut self, rain: Option<RainOnWater>) -> FloorModel {
        self.rain = rain;
        self
    }

    /// The floor's night lights lit `lit` (0 by day, 1 at full night: `Env` sets it from the sun's elevation, their
    /// switching on over civil dusk times the night's adaptation then over its full night's, `night::adaptation_at`).
    pub fn with_lamps_lit(mut self, lit: f32) -> FloorModel {
        self.lamps_lit = lit.clamp(0.0, 1.0);
        self
    }

    /// A runway's lights lit `lit` (0 by day, 1 after dusk), apart from `with_lamps_lit`: a runway's lights are left out
    /// of the night's unit (night.rs) and stand against a twilight sky by their frame (`with_night_frame`), so they take
    /// the switching on alone. Without it they follow `lamps_lit`.
    pub fn with_runway_lit(mut self, lit: f32) -> FloorModel {
        self.runway_lit = Some(lit.clamp(0.0, 1.0));
        self
    }

    /// How lit the runway's lights are as laid (`with_runway_lit`, else `lamps_lit`).
    fn runway_lit(&self) -> f32 {
        self.runway_lit.unwrap_or(self.lamps_lit)
    }

    /// A runway's lights against a sky lifted by `frame` of the night's full adaptation (1 at night; `Env` sets it from
    /// the sun's elevation, `RunwayLights::set_frame`). Nothing without them.
    pub fn with_night_frame(mut self, frame: f32) -> FloorModel {
        if let Some(lights) = self.runway_lights.as_mut() {
            lights.set_frame(frame);
        }
        self
    }

    /// The air's haze (the sky's atmosphere haze, weathered: 1 a clear day's, more in hazy weather), which the lights'
    /// glow scales with (`lamp_halo`).
    pub fn with_haze(mut self, haze: f32) -> FloorModel {
        self.haze = haze.clamp(0.0, 10.0);
        self
    }

    /// How much of the ground's light reaches the viewer along `d` (unit, below the horizon) by night: the air's
    /// transmittance over the distance to the ground point, exp(-r / V) with V the visibility, NIGHT_VISIBILITY_M in a
    /// clear sky's haze and less in step with the haze; the rest of the look is the night air's own light
    /// (`Env::floor_ground`). By day the atmosphere blends the ground into its bright haze over the lowest degrees
    /// (`Atmosphere::sky_over`); by night that air is dark, and a road lit by the moon runs on to the
    /// horizon rather than fading to black a few degrees down (the owner's "why does the road stop").
    pub fn night_keep(&self, d: Vec3f) -> f32 {
        if !(d.y < 0.0) {
            return 0.0;
        }
        let r = self.eye_m() * (d.x * d.x + d.z * d.z).sqrt() / -d.y;
        (-r * self.haze / NIGHT_VISIBILITY_M).exp()
    }

    /// The air's haze (1 a clear day's; `with_haze`).
    pub fn haze(&self) -> f32 {
        self.haze
    }

    /// The level of a lit light's glow in the night air round it, as a share of the light's radiance: LAMP_HALO in
    /// a clear sky's haze, in step with the haze (the aerosols the light scatters off).
    pub fn lamp_halo(&self) -> f32 {
        LAMP_HALO * self.haze
    }

    /// How lit a runway's lights are (0 without them, or by day).
    pub fn runway_lights_lit(&self) -> f32 {
        if self.runway_lights.is_some() { self.runway_lit() } else { 0.0 }
    }

    /// Whether a runway's lights stand along the road.
    pub fn has_runway_lights(&self) -> bool {
        self.runway_lights.is_some()
    }

    /// A runway's lights along `d` (unit, from the viewer) for a lookup `texel` radians wide (`RunwayLights::seen`): their
    /// lenses lit after dusk, their glow in the night air at `lamp_halo` and faded over their distance by the night air's
    /// visibility (`night_keep`'s), their fittings lit by `fitting`; the far ones (the town's, the terminal's) keeping
    /// `behind(distance)` of their light. Nothing without them.
    pub fn runway_lights_seen(&self, d: Vec3f, texel: f32, fitting: &dyn Fn(Vec3f) -> Vec3f, behind: &dyn Fn(f32) -> f32) -> LightsSeen {
        match &self.runway_lights {
            Some(lights) => lights.seen(d, texel, self.runway_lit(), self.lamp_halo(), NIGHT_VISIBILITY_M / self.haze.max(1.0e-3), fitting, behind),
            None => LightsSeen::default(),
        }
    }

    /// A runway's edge lights' light on the ground point along `d` (unit, below the horizon) of normal `n` for a lookup
    /// `texel` radians wide (`RunwayLights::pools`, over the texel's footprint on the ground), as lit as they are.
    /// Nothing without them, by day or above the horizon.
    pub fn runway_pools(&self, d: Vec3f, n: Vec3f, texel: f32) -> Vec3f {
        let (Some(lights), lit) = (&self.runway_lights, self.runway_lit()) else { return Vec3f::default() };
        let s = (-d.y).min(1.0);
        if !(lit > 0.0) || !(s > 0.0) {
            return Vec3f::default();
        }
        let to_ground = self.eye / s;
        let hr = (d.x * d.x + d.z * d.z).sqrt().max(1.0e-6);
        let foot = self.eye * texel / (s * s).max(1.0e-30);
        lights.pools(d * to_ground, n, [d.x / hr, d.z / hr], foot, hr * to_ground * texel) * lit
    }

    /// A runway's lights mirrored by wet ground along `d` (unit, below the horizon; `RunwayLights::mirrored`) toward the
    /// eye, through water's facets of slope variance `s2` per axis by Fresnel at `f0`, for a lookup `texel` radians
    /// wide, as lit as they are; the far ones keeping `behind(distance)` of their light. Nothing without them, by day
    /// or above the horizon.
    pub fn runway_mirrored(&self, d: Vec3f, s2: f32, texel: f32, f0: f32, behind: &dyn Fn(f32) -> f32) -> Vec3f {
        let (Some(lights), lit) = (&self.runway_lights, self.runway_lit()) else { return Vec3f::default() };
        let s = (-d.y).min(1.0);
        if !(lit > 0.0) || !(s > 0.0) {
            return Vec3f::default();
        }
        lights.mirrored(d * (self.eye / s), s2, texel, f0, lit, NIGHT_VISIBILITY_M / self.haze.max(1.0e-3), behind)
    }

    /// A runway's lights mirrored by its dry paint along `d` (unit, below the horizon) toward the eye, for a lookup
    /// `texel` radians wide, as lit as they are: at a grazing look a dry film mirrors too (Fresnel turns toward 1
    /// there), so from the eye's height the threshold's bars, the numbers and the touchdown zone's blocks catch the
    /// lights standing ahead of them where the asphalt round them stays dark (RUNWAY_SHEEN_*). Its radiance over the
    /// paint's share of the texel, the night air over the light's way to the paint and on to the eye in it; nothing off
    /// the paint, without lights, by day or above the horizon.
    pub fn runway_sheen(&self, d: Vec3f, texel: f32, behind: &dyn Fn(f32) -> f32) -> Vec3f {
        let (Some(lights), lit, Some((runway, _))) = (&self.runway_lights, self.runway_lit(), &self.runway) else { return Vec3f::default() };
        let s = (-d.y).min(1.0);
        if !(lit > 0.0) || !(s > 0.0) {
            return Vec3f::default();
        }
        let to_ground = self.eye / s;
        let (x, z) = (d.x * to_ground, d.z * to_ground);
        let r = (d.x * d.x + d.z * d.z).sqrt() * to_ground;
        let foot = if texel > 0.0 { self.eye * texel / (s * s).max(1.0e-30) } else { 0.0 };
        let frame = self.road.frame(x, z);
        let lateral = frame.v.abs();
        let ahead = (x * frame.t[0] + z * frame.t[1]).abs();
        let (wx, wa) = if r > 0.0 { ((foot * lateral + r * texel * ahead) / r, (foot * ahead + r * texel * lateral) / r) } else { (0.0, 0.0) };
        let road = 1.0 - soft_step(lateral - self.half, wx);
        let road = road * (1.0 - soft_step(runway.end(frame.u), wa));
        if !(road > 0.0) {
            return Vec3f::default();
        }
        let paint = if runway.painted && !self.snow { runway.marks(frame.v, frame.u, wx, wa) * self.paint_kept } else { 0.0 };
        if !(paint > 0.0) {
            return Vec3f::default();
        }
        lights.mirrored(d * to_ground, RUNWAY_SHEEN_SLOPES, texel, RUNWAY_SHEEN_F0, lit, NIGHT_VISIBILITY_M / self.haze.max(1.0e-3), behind) * (road * paint * RUNWAY_SHEEN_SHARE)
    }

    /// What still water at the ground point along `d` (unit, below the horizon) mirrors of the panels and the hill
    /// standing round a runway at night (`RunwayLights::panels_mirrored`): their cover of the mirrored look, their
    /// faces lit by `fitting` and their own light, the far ones keeping `behind(distance)`. Nothing without them, by
    /// day or above the horizon.
    pub fn runway_panels_mirrored(&self, d: Vec3f, texel: f32, fitting: &dyn Fn(Vec3f) -> Vec3f, behind: &dyn Fn(f32) -> f32) -> LightsSeen {
        match &self.runway_lights {
            Some(lights) => lights.panels_mirrored(d, texel, self.runway_lit(), NIGHT_VISIBILITY_M / self.haze.max(1.0e-3), fitting, behind),
            None => LightsSeen::default(),
        }
    }

    /// Whether a guardrail stands along the road.
    pub fn has_rail(&self) -> bool {
        self.rail.is_some()
    }

    /// Whether the guardrail (its steel, or the grass round it) or a mesh standing on the ground stands
    /// between the point `p` (metres from the viewer) and a light along `to` (unit).
    pub fn blocked(&self, p: Vec3f, to: Vec3f) -> bool {
        self.blocked_by(p, to, true) || self.meshes.as_deref().is_some_and(|scene| scene.blocks(p, to, f32::INFINITY))
    }

    /// [`Self::blocked`] by the guardrail alone (a mesh scene asks its own hierarchy itself).
    pub fn casters_block(&self, p: Vec3f, to: Vec3f) -> bool {
        self.blocked_by(p, to, true)
    }

    /// Whether the guardrail (its steel or its grass) stands nearer than `t` metres along the look `d`
    /// (unit, from the viewer): what stands in front of a mesh there.
    pub fn caster_before(&self, d: Vec3f, t: f32) -> bool {
        if let Some(rail) = self.rail.as_deref() {
            if rail.mesh.hit(Vec3f::default(), d).is_some_and(|h| h.t < t) || rail.grass.as_ref().is_some_and(|blades| blades.hit(Vec3f::default(), d).is_some_and(|h| h.t < t)) {
                return true;
            }
        }
        false
    }

    /// This model with `scene` standing on its ground: on the kinds whose ground the CPU knows as the plane at -eye
    /// (`takes_mesh_shadows`) it casts its shadows on it and hides its sky there (`cast_on_ground`), and shades the
    /// guardrail and its grass (`blocked`).
    pub fn with_meshes(mut self, scene: Option<std::sync::Arc<super::mesh_scene::MeshScene>>) -> FloorModel {
        self.meshes = scene;
        // (what an earlier scene left of the key's and the sky's light, and its own light, are not this one's: made
        // again for it, `Env::light_foliage`)
        self.sun_maps = None;
        self.ground_sky = None;
        self.mesh_glow = [Vec3f::default(); super::mesh_light::GLOW_BANDS];
        // (and where the sea shows past an earlier scene's deck: found again through this one, `sea_seen_from`)
        self.sea_seen = Arc::default();
        self
    }

    /// This floor with `share` of the sky's light on level ground coming from round the key (its aureole, 0 to 1).
    pub fn with_aureole(mut self, share: f32) -> FloorModel {
        self.aureole = share.clamp(0.0, 1.0);
        self
    }

    /// This floor with what its mesh scene leaves of the key's light (`MeshScene::sun_maps`) and the sky's
    /// (`MeshScene::ground_sky`) on its ground, which the ground's shade under it is read from, and the scene's own light
    /// there as a share of the sky it hides (`glow`, per channel and per band of the sky the ground hides:
    /// `mesh_light::SunMaps::glow`).
    pub fn with_mesh_light(mut self, sun: Option<Arc<super::mesh_light::SunMaps>>, sky: Option<Arc<super::mesh_light::GroundSky>>, glow: [Vec3f; super::mesh_light::GLOW_BANDS]) -> FloorModel {
        self.sun_maps = sun;
        self.ground_sky = sky;
        self.mesh_glow = glow;
        self
    }

    /// What its mesh scene leaves of the key's light, as made for its ground (`with_mesh_light`), if made.
    pub fn sun_maps(&self) -> Option<&super::mesh_light::SunMaps> {
        self.sun_maps.as_deref()
    }

    /// What `with_mesh_light` was given of the key's and the sky's light, shared.
    pub fn mesh_light(&self) -> (Option<Arc<super::mesh_light::SunMaps>>, Option<Arc<super::mesh_light::GroundSky>>) {
        (self.sun_maps.clone(), self.ground_sky.clone())
    }

    /// The mesh scene standing on the ground, if any.
    pub fn meshes(&self) -> Option<&std::sync::Arc<super::mesh_scene::MeshScene>> {
        self.meshes.as_ref()
    }

    /// Whether a mesh scene's shadows fall on this kind's ground: every kind but the Lake, whose water mirrors the sky
    /// (a shadow there is no darker diffuse ground), and the Mountain, whose ground the CPU does not know (a thing on it
    /// stands on the plane at -eye, in the air over the valley, and its shadow would fall on that plane). Where the
    /// planes reach, the shadow falls on their relief (a dune's slope, a grass field's blades: `cast_on_ground_at`),
    /// beyond them on the flat ground at -eye.
    pub fn takes_mesh_shadows(&self) -> bool {
        !matches!(self.kind, FloorKind::Lake | FloorKind::Mountain)
    }

    /// How far under the flat ground (-eye) the planes' relief may lie, metres: the kinds whose relief makepad-floor
    /// raises under an eye lifted over its top (`ground_y_at`): Sand's dunes, Rock's stones, Snow's drifts; 0 for the rest.
    pub fn relief_below_m(&self) -> f32 {
        match self.kind {
            FloorKind::Sand => 40.0 * self.numbers[1].clamp(0.0, 1.0).powi(2),
            FloorKind::Rock => 0.62 * self.numbers[0].clamp(0.05, 2.0),
            FloorKind::Snow => SNOW_RELIEF_M,
            // (a Beach's sand falls from the viewer's to the still water, `stand` under it: a thing lies no lower)
            FloorKind::Beach => self.beach.as_ref().map_or(0.0, |shore| shore.stand.max(0.0)),
            _ if self.summit_ruin => super::summit::RELIEF_BELOW_M,
            _ => 0.0,
        }
    }

    /// How far over the flat ground (-eye) the planes' relief may rise, metres: a Beach's land is held 0.3 m under the
    /// eye (`BeachShore`'s `rise`), so its foredune may stand up to the eye; `most` (the other kinds' bound) for the rest.
    pub fn relief_over_m(&self, most: f32) -> f32 {
        if self.kind == FloorKind::Beach { most.max(self.eye) } else { most }
    }

    /// How tall the plants stand over the flat ground at (x, z) (metres east and south of the viewer), metres: a Grass
    /// field's blades (its Grass length) and the field beside a road past its verge (FIELD_GRASS_M), each tuft its own
    /// height (half to 1.3 times it, by a value noise of 0.3 m and 8 cm cells), 0 where nothing grows. Past the near
    /// relief the planes draw the field as a flat texture; what stands in it is still hidden to the tufts' height
    /// (`Env::mesh_layer`).
    pub fn canopy_at(&self, x: f32, z: f32) -> f32 {
        let tall = match self.kind {
            FloorKind::Grass => self.numbers[0],
            FloorKind::Road if self.verge > 0.0 && self.road.frame(x, z).v.abs() > self.half + self.verge => FIELD_GRASS_M,
            _ => 0.0,
        };
        if !(tall > 0.0) {
            return 0.0;
        }
        let tuft = 0.6 * super::noise::value2(x / 0.3, z / 0.3, self.seed ^ 0x5a17) + 0.4 * super::noise::value2(x / 0.08, z / 0.08, self.seed ^ 0x5a18);
        tall * (0.5 + 0.8 * tuft)
    }

    /// [`Self::blocked`], through the guardrail's grass only when `grass` says so (a ground point far from the rail
    /// is never in a blade's shadow, and the blades are many).
    fn blocked_by(&self, p: Vec3f, to: Vec3f, grass: bool) -> bool {
        self.rail.as_deref().is_some_and(|rail| rail.mesh.blocks(p, to) || (grass && rail.grass.as_ref().is_some_and(|blades| blades.blocks(p, to))))
    }

    /// Whether the look along `d` (unit, from the viewer), `texel` radians wide, can meet what stands along the
    /// guardrail's lines: it passes within `wide` metres of a beam's line (across the road) while it is under `top`
    /// metres over the ground and nearer than `reach`. The cull before a lookup's rays: without it every texel of the
    /// rail's band of elevations casts its rays. True from an eye under `top` (any look may meet it).
    fn passes_rail(&self, rail: &super::guardrail::Guardrail, d: Vec3f, texel: f32, top: f32, wide: f32, near: f32, reach: f32) -> bool {
        if self.eye <= top + 0.05 {
            return true;
        }
        let low = d.y - texel;
        if !(low < -1.0e-6) {
            return false;
        }
        let hr = (d.x * d.x + d.z * d.z).sqrt().max(1.0e-6);
        // the stretch of ground under the look while it is under `top` (the texel's lower edge reaches it first)
        // (none of it nearer than `near` along the look, less a little for the texel's spread)
        let (from, to) = ((hr * (self.eye - top) / -low).max(hr * near - 0.25), (hr * self.eye / -d.y.min(-1.0e-6)).min(reach));
        if from > reach {
            return false;
        }
        let to = to.max(from);
        let wide = wide + 2.0 * texel * to / hr.max(0.05);
        let steps = (((to - from) / 4.0).ceil() as usize).clamp(2, 32);
        let mut last: Option<f32> = None;
        for i in 0..=steps {
            let s = (from + (to - from) * i as f32 / steps as f32) / hr;
            let v = self.road.frame(d.x * s, d.z * s).v;
            for line in &rail.lines {
                if (v - line).abs() < wide || last.is_some_and(|last| (last - line) * (v - line) < 0.0) {
                    return true;
                }
            }
            last = Some(v);
        }
        false
    }

    /// The soft dark a guardrail leaves on a Road's ground along `d` (unit, from the viewer) under a room's light, which
    /// falls on it from every side above (a tunnel's rows, the bounce off its walls): RAIL_CONTACT under the beam,
    /// fading over RAIL_CONTACT_M toward the road and twice that behind it, where the beam's shade falls, averaged over
    /// the lookup's footprint across the road (`texel` radians; a far texel's wider footprint spreads the band and
    /// lowers it by as much). 0 without a rail, above the horizon and past SHADOW_REACH_M.
    pub fn rail_contact(&self, d: Vec3f, texel: f32) -> f32 {
        let Some(rail) = self.rail.as_deref() else { return 0.0 };
        if self.kind != FloorKind::Road || !(d.y < -1.0e-3) {
            return 0.0;
        }
        let to_ground = self.eye / -d.y;
        if to_ground > SHADOW_REACH_M {
            return 0.0;
        }
        let g = d * to_ground;
        // the footprint across the road (as `road_share` takes it): along the look by the share the look runs across
        // the road, and the texel's width by the share it runs along it
        let r = (g.x * g.x + g.z * g.z).sqrt();
        let foot = to_ground * texel / -d.y;
        let frame = self.road.frame(g.x, g.z);
        let ahead = (g.x * frame.t[0] + g.z * frame.t[1]).abs();
        let across = if r > 0.0 { (foot * frame.v.abs() + r * texel * ahead) / r } else { 0.0 };
        rail.lines.iter().fold(0.0f32, |most, line| {
            // across the beam's middle line, + away from the road
            let s = (frame.v - line) * line.signum();
            let band = if s > 0.0 { 2.0 * RAIL_CONTACT_M } else { RAIL_CONTACT_M };
            let wide = band + across;
            most.max(RAIL_CONTACT * (band / wide) * (1.0 - smooth(0.0, wide, s.abs())))
        })
    }

    /// What the guardrail casts on a Road's ground along `d` (unit, from the viewer) for a lookup `texel` radians wide:
    /// the share of it in its shadow from a light along `key` (unit; none under the horizon), and the share of the sky
    /// the guardrail hides from it (the dark under the beam and at the posts' feet). Rays from the ground over the
    /// texel, within SHADOW_REACH_M of the viewer; a shadow thinner than the texel's footprint fades out. The key is a
    /// disc KEY_DISC radians in radius, so a shadow's edge is as soft as its caster is far. A mesh scene standing on the
    /// ground casts there too, on every kind but the Lake (`meshes_on_ground`, on the flat ground at -eye here;
    /// `cast_on_ground_at` on the planes' relief). (0, 0) above the horizon and without a rail or meshes.
    pub fn cast_on_ground(&self, d: Vec3f, texel: f32, key: Option<Vec3f>) -> (f32, f32) {
        self.cast_on_ground_at(d, texel, key, None)
    }

    /// [`Self::cast_on_ground`] where the ground along `d` is not the flat plane at -eye: `ground` its distance along `d`
    /// and its normal there (the planes' relief: a dune's slope, the tops of a grass field's blades), which a mesh
    /// scene's shadow falls on. The guardrail casts on the flat road as before. A mesh scene's shadow falls there on
    /// every kind but the Lake (whose water mirrors; its shore takes none yet).
    pub fn cast_on_ground_at(&self, d: Vec3f, texel: f32, key: Option<Vec3f>, ground: Option<(f32, Vec3f)>) -> (f32, f32) {
        let (shadow, hidden, _) = self.cast_on_ground_lit(d, texel, key, ground);
        (shadow, hidden)
    }

    /// [`Self::cast_on_ground_at`], and the light a mesh scene's things send down to the ground where they hide its sky,
    /// as a share of the sky's light there per channel (the share of the sky they hide, the small things lying on the
    /// ground left out, times their own light over it: `with_mesh_light`'s glow): none without a scene.
    pub fn cast_on_ground_lit(&self, d: Vec3f, texel: f32, key: Option<Vec3f>, ground: Option<(f32, Vec3f)>) -> (f32, f32, Vec3f) {
        let road = self.road_casters_on_ground(d, texel, key);
        match self.meshes.as_deref().filter(|_| self.takes_mesh_shadows()) {
            Some(scene) => {
                let (shadow, hidden, big, filled) = self.meshes_on_ground(scene, d, texel, key, ground);
                // (the glow of the band the hidden share falls in, between the bands' middles)
                let n = super::mesh_light::GLOW_BANDS;
                let at = (big * n as f32 - 0.5).clamp(0.0, (n - 1) as f32);
                let (lo, mix) = (at.floor() as usize, at.fract());
                let glow = self.mesh_glow[lo] * (1.0 - mix) + self.mesh_glow[(lo + 1).min(n - 1)] * mix;
                (1.0 - (1.0 - road.0) * (1.0 - shadow), 1.0 - (1.0 - road.1) * (1.0 - hidden), glow * filled)
            }
            None => (road.0, road.1, Vec3f::default()),
        }
    }

    /// [`Self::cast_on_ground`] of a mesh scene standing on the ground (the plane at -eye, or `ground`: the relief's
    /// distance along `d` and its normal, the ground taken as that tangent plane over the texel): the share of the texel
    /// in its shadow from a key along `key` and the share of the sky it hides there, read from what the scene leaves of
    /// the key's and the sky's light on the ground, made once per scene and key (`with_mesh_light`, mesh_light.rs): the
    /// key's through the instances' sun maps over the texel's footprint and the penumbra (the disc, KEY_DISC, over the
    /// run from what stands in the way to the ground: it widens with the caster's height), the sky's from the scene's
    /// grid of it (and the small things near the texel looked at exactly). The aureole round the key (AUREOLE_DEG, its
    /// share `aureole` of the sky's light) is hidden as the key is, through the same maps read over its wider cone.
    /// Nothing without them (a scene set on a model the bake's Env did not light). Third, the share of the sky the
    /// grid's things hide where the small things leave it open (`GroundSky::hidden`), which picks the band of their own
    /// light; fourth, that share with the aureole's part taken from the maps as the hidden share's is: the share their
    /// own light fills, never more than the sky hidden.
    fn meshes_on_ground(&self, scene: &super::mesh_scene::MeshScene, d: Vec3f, texel: f32, key: Option<Vec3f>, ground: Option<(f32, Vec3f)>) -> (f32, f32, f32, f32) {
        if !(d.y < -1.0e-3) {
            return (0.0, 0.0, 0.0, 0.0);
        }
        let (to_ground, up) = match ground {
            Some((dist, n)) if dist > 0.0 && dist.is_finite() && n.dot(d) < -1.0e-3 => (dist, n),
            _ => (self.eye / -d.y, vec3f(0.0, 1.0, 0.0)),
        };
        if to_ground > SHADOW_REACH_M {
            return (0.0, 0.0, 0.0, 0.0);
        }
        let g = d * to_ground;
        // the texel's footprint on the ground: half its width across the look, half its length along it
        let across = Vec3f::cross(d, up).normalize();
        let along = Vec3f::cross(up, across);
        let wide = to_ground * texel;
        let foot = (across * (0.5 * wide), along * (0.5 * wide / -d.dot(up)));
        let key = key.filter(|k| k.y > KEY_LOWEST);
        let sun = self.sun_maps.as_deref().zip(key).filter(|(sun, k)| sun.key().dot(*k) > 1.0 - 1.0e-6).map(|(sun, _)| sun);
        let kept = sun.map_or([1.0; 2], |sun| {
            sun.kept(g, foot, [KEY_DISC, if self.aureole > 0.0 { (0.5 * AUREOLE_DEG).to_radians().tan() } else { 0.0 }])
        });
        let (mut hidden, big) = self.ground_sky.as_deref().map_or((0.0, 0.0), |sky| {
            sky.hidden(scene, g, up, (wide * wide / -d.dot(up)).sqrt())
        });
        let mut filled = big;
        if sun.is_some() && self.aureole > 0.0 {
            hidden = hidden * (1.0 - self.aureole) + (1.0 - kept[1]) * self.aureole;
            filled = big * (1.0 - self.aureole) + (1.0 - kept[1]).min(big) * self.aureole;
        }
        (1.0 - kept[0], hidden, big, filled)
    }

    /// [`Self::cast_on_ground`] of the guardrail.
    fn road_casters_on_ground(&self, d: Vec3f, texel: f32, key: Option<Vec3f>) -> (f32, f32) {
        if self.kind != FloorKind::Road || self.rail.is_none() || !(d.y < -1.0e-3) {
            return (0.0, 0.0);
        }
        let to_ground = self.eye / -d.y;
        if to_ground > SHADOW_REACH_M {
            return (0.0, 0.0);
        }
        let g = d * to_ground;
        // (none from a light under 2 degrees: its shadows run out of sight)
        let key = key.filter(|k| k.y > 0.035);
        let footprint = to_ground * texel / -d.y;
        let frame = self.rail.as_ref().map(|_| self.road.frame(g.x, g.z));
        let off_rail = |rail: &super::guardrail::Guardrail, v: f32| rail.lines.iter().fold(f32::INFINITY, |least, line| least.min((v - line).abs()));
        let rail_hides = self.rail.as_deref().zip(frame).is_some_and(|(rail, f)| off_rail(rail, f.v) < 1.2 + footprint);
        // (the blades stand within half a metre of the beam's line: their shadows and the sky they hide are looked
        // for only by it)
        let by_grass = self.rail.as_deref().zip(frame).is_some_and(|(rail, f)| off_rail(rail, f.v) < 0.75 + footprint && g.length() < super::guardrail::GRASS_REACH_M + 2.0);

        let rail_shades = key.zip(self.rail.as_deref()).zip(frame).is_some_and(|((k, rail), f)| {
            // the key's direction across the road (+ left) and along it
            let (across, along) = (k.x * f.t[1] - k.z * f.t[0], k.x * f.t[0] + k.z * f.t[1]);
            let (top, bottom) = (super::guardrail::RAIL_TOP_M, super::guardrail::RAIL_TOP_M - super::guardrail::RAIL_SECTION_M);
            rail.lines.iter().any(|line| {
                let side = line - f.v;
                if side.abs() < 0.25 + footprint {
                    // (under the beam itself)
                    return true;
                }
                if !(side * across > 0.0) {
                    return false;
                }
                let run = side / across;
                let slack = 0.06 + run * (1.3 * KEY_DISC + if self.road.bends() { run * 0.004 } else { 0.0 }) + footprint * k.y / across.abs();
                let h = run * k.y;
                if h > top + slack {
                    return false;
                }
                if h > bottom - slack {
                    return true;
                }
                // under the beam: by a post (one every RAIL_POST_SPACING_M from half of it)
                let spacing = super::guardrail::RAIL_POST_SPACING_M;
                let u = (f.u + run * along - 0.5 * spacing).rem_euclid(spacing);
                u.min(spacing - u) < 0.4 + slack * across.abs().max(along.abs()) / k.y.max(0.05) + if self.road.bends() { 0.4 } else { 0.0 }
            })
        });
        if !(rail_shades || rail_hides) {
            return (0.0, 0.0);
        }
        let (mut shadow, mut hidden) = (0.0f32, 0.0f32);
        let lift = vec3f(0.0, 0.004, 0.0);
        // the sky the beam hides, from the texel's middle (it is soft)
        if let Some(rail) = self.rail.as_deref().filter(|_| rail_hides) {
            for &(x, y, z, share) in &SKY_LOOKS {
                let look = vec3f(x, y, z);
                if rail.mesh.blocks(g + lift, look) || (by_grass && rail.grass.as_ref().is_some_and(|blades| blades.blocks(g + lift, look))) {
                    hidden += share;
                }
            }
        }
        if let Some(k) = key.filter(|_| rail_shades) {
            let n = if texel > 0.0 && footprint > FINE_FOOTPRINT_M { 3 } else { 1 };
            let w = 1.0 / (n * n) as f32;
            let e1 = Vec3f::cross(d, vec3f(0.0, 1.0, 0.0)).normalize();
            let e2 = Vec3f::cross(d, e1);
            let mut points: Vec<Vec3f> = Vec::with_capacity(n * n);
            for i in 0..n {
                for j in 0..n {
                    let sd = if n == 1 {
                        d
                    } else {
                        let (u, v) = (((i as f32 + 0.5) / n as f32 - 0.5) * texel, ((j as f32 + 0.5) / n as f32 - 0.5) * texel);
                        (d + e1 * u + e2 * v).normalize()
                    };
                    if sd.y < -1.0e-4 {
                        points.push(sd * (self.eye / -sd.y) + lift);
                    }
                }
            }
            // the key's disc: across and up from its middle
            let s1 = Vec3f::cross(k, vec3f(0.0, 1.0, 0.0)).normalize();
            let s2 = Vec3f::cross(k, s1);
            let at = |x: f32, y: f32| (k + (s1 * x + s2 * y) * KEY_DISC).normalize();
            // the disc's middle from every point, its rim from the texel's middle
            let middle = points.iter().filter(|&&p| self.blocked_by(p, k, by_grass)).count();
            // (turned off the disc's axes: a look straight up the disc can run along a seam of a caster's mesh)
            let rim = [(0.921, 0.389), (-0.921, -0.389), (-0.389, 0.921), (0.389, -0.921)].iter().filter(|&&(x, y)| self.blocked_by(g + lift, at(x, y), by_grass)).count();
            if !by_grass && ((middle == 0 && rim == 0) || (middle == points.len() && rim == 4)) {
                shadow = middle as f32 * w;
            } else {
                let looks = if points.len() == 1 { 24 } else { 8 };
                for (q, &p) in points.iter().enumerate() {
                    for i in 0..looks {
                        let (r, a) = (((i as f32 + 0.5) / looks as f32).sqrt(), i as f32 * 2.399_963 + q as f32 * 0.7);
                        if self.blocked_by(p, at(r * a.cos(), r * a.sin()), by_grass) {
                            shadow += w / looks as f32;
                        }
                    }
                }
            }
        }
        // (a far shadow thinner than a texel's footprint on the ground: its mean, which is next to none)
        let fine = 1.0 - smooth(0.6, 2.5, footprint);
        (shadow * fine, hidden * fine)
    }
    /// The road's centre line.
    pub fn road(&self) -> &RoadPath {
        &self.road
    }

    /// Where the eye stands across a Road (`FloorParams::road_across`, metres, + left of the heading; 0 for every
    /// other kind): what the GPU's ask takes (`makepad_floor::FloorAsk::road_across`).
    pub fn road_across(&self) -> f32 {
        if self.kind == FloorKind::Road { self.road.eye_across() } else { 0.0 }
    }

    /// The light a yacht deck's own lights put on a face at `p` (metres from the viewer) facing `n` (unit).
    /// Nothing by day or without a deck.
    pub fn lamp_irradiance(&self, p: Vec3f, n: Vec3f) -> Vec3f {
        self.deck_irradiance(p, n)
    }

    /// A yacht deck's own lights (yacht/lights.rs) on a face at `p` facing `n` (the map's frame), as lit as
    /// `lamps_lit`: nothing by day or without a deck.
    fn deck_irradiance(&self, p: Vec3f, n: Vec3f) -> Vec3f {
        match &self.deck {
            Some(deck) if self.lamps_lit > 0.0 && self.deck_lights => {
                let local_n = vec3f(deck.axes[0].dot(n), deck.axes[1].dot(n), deck.axes[2].dot(n));
                let e = if self.deck_fore { super::yacht::lights::fore_irradiance(deck.to_local(p), local_n) } else { super::yacht::lights::irradiance(deck.to_local(p), local_n) };
                e * self.lamps_lit
            }
            _ => Vec3f::default(),
        }
    }

    /// The foredeck's roof lamps (yacht/lights.rs `roof_irradiance`) on a face at `p` facing `n` (the map's frame), as
    /// lit as the deck's other lights: each only where `blocks(from, toward, reach)` finds nothing of the mesh scene
    /// between the face and its lens. Nothing by day, without them or with the deck's lights off.
    pub fn roof_irradiance(&self, p: Vec3f, n: Vec3f, blocks: &dyn Fn(Vec3f, Vec3f, f32) -> bool) -> Vec3f {
        match &self.deck {
            Some(deck) if self.roof_lamps && self.deck_lights && self.lamps_lit > 0.0 => {
                let local_n = vec3f(deck.axes[0].dot(n), deck.axes[1].dot(n), deck.axes[2].dot(n));
                let from = p + n * 0.01;
                let seen = |lamp: &super::yacht::lights::DeckLamp| {
                    let v = deck.to_world(lamp.at) - from;
                    let reach = v.length();
                    // (short of the lens, which stands in its own drum)
                    !blocks(from, v * (1.0 / reach), reach - 0.03)
                };
                super::yacht::lights::roof_irradiance(deck.to_local(p), local_n, &seen) * self.lamps_lit
            }
            _ => Vec3f::default(),
        }
    }

    /// Whether the foredeck's roof lamps are lit (switched on, the deck's lights on, after dusk).
    pub fn roof_lamps_lit(&self) -> bool {
        self.deck.is_some() && self.roof_lamps && self.deck_lights && self.lamps_lit > 0.0
    }

    /// The light of the lamps under a yacht's hull (yacht/lights.rs `HullGlow`) leaving the open sea along `d` (the
    /// map's frame, below the horizon) where its water's share is `water` and its resolved ripple's normal `ripples`:
    /// the pools' radiance through that ripple (all but what it mirrors back down, by its own Fresnel), read where the
    /// refracted look reaches POOL_DEPTH_M under it, so the ripples break the pool as in the photographs; lit as the
    /// deck's lights. Worked out only for water the eye sees: water within the pools' reach of the hull (a plan test)
    /// and past where the deck hides the sea at that azimuth (`sea_seen_from`).
    /// None elsewhere, by day, with the lights off and on every other floor.
    pub fn hull_glow(&self, d: Vec3f, water: f32, ripples: Vec3f) -> Option<Vec3f> {
        let deck = self.deck.as_ref()?;
        if !(self.deck_lights && self.lamps_lit > 0.0 && self.open_sea.is_some() && d.y < 0.0) {
            return None;
        }
        let g = d * (self.eye / -d.y);
        let local = deck.to_local(g);
        let hull = super::yacht::lights::hull_glow(self.deck_fore);
        if !hull.reaches(local.x, local.z) {
            return None;
        }
        if (g.x * g.x + g.z * g.z).sqrt() < self.sea_seen_from(d) {
            return None;
        }
        // the look through the texel's own ripple (`ripples`, the wavelets it resolves): what the surface does not
        // mirror by that facet's Fresnel, and the lit water seen along the refracted look POOL_DEPTH_M under it, so a
        // wavelet tilted toward the hull looks into the brighter water and one tilted away into the darker
        let v = d.normalize();
        let c = (-v.dot(ripples)).clamp(0.0, 1.0);
        let through = 1.0 - (0.02 + 0.98 * (1.0 - c).powi(5));
        let eta = 1.0 / 1.333;
        let k = (1.0 - eta * eta * (1.0 - c * c)).max(0.0);
        let t = v * eta + ripples * (eta * c - k.sqrt());
        let under = if t.y < -0.05 { g + t * (POOL_DEPTH_M / -t.y) } else { g };
        let seen = deck.to_local(under);
        Some(hull.at(seen.x, seen.z) * (through * water * self.lamps_lit))
    }

    /// The nearest the open sea shows past the deck along `d`'s azimuth, metres along the ground from under the eye:
    /// the table's two bins round it, the nearer (`sea_seen`). Made once a model, the first time it is asked: from the
    /// eye a ray to the water every SEA_SEEN_STEP_M out along each of SEA_SEEN_AZIMUTHS azimuths through the mesh
    /// scene, the first point of two unhidden in a row is where the sea shows (the rail's thin tubes past it hide
    /// bands the mesh pass draws over anyway); an azimuth whose look leaves the pools' reach (`HullGlow::reaches`)
    /// before the sea shows stops there (past it nothing is drawn: behind the wheelhouse the look never meets the
    /// water). 0 without a mesh scene or a deck.
    fn sea_seen_from(&self, d: Vec3f) -> f32 {
        let (Some(scene), Some(deck)) = (self.meshes.as_deref(), self.deck.as_ref()) else { return 0.0 };
        let table = self.sea_seen.get_or_init(|| {
            let started = makepad_draw::monotonic_seconds();
            let eye = self.eye;
            let hull = super::yacht::lights::hull_glow(self.deck_fore);
            let rays = std::sync::atomic::AtomicUsize::new(0);
            let table: Vec<f32> = (0..SEA_SEEN_AZIMUTHS)
                .map(|k| {
                    let a = (k as f32 + 0.5) / SEA_SEEN_AZIMUTHS as f32 * std::f32::consts::TAU;
                    let (sa, ca) = a.sin_cos();
                    let open = |r: f32| {
                        let to = vec3f(r * sa, -eye, -r * ca);
                        let reach = to.length();
                        rays.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        !scene.blocks(Vec3f::default(), to * (1.0 / reach), reach - 0.01)
                    };
                    let (mut r, mut entered) = (SEA_SEEN_STEP_M, false);
                    while r < SEA_SEEN_MAX_M {
                        let at = deck.to_local(vec3f(r * sa, -eye, -r * ca));
                        let reaches = hull.reaches(at.x, at.z);
                        if entered && !reaches {
                            // (no sea shows within the pools' reach: none of it is drawn)
                            return SEA_SEEN_MAX_M;
                        }
                        entered |= reaches;
                        if open(r) && open(r + SEA_SEEN_STEP_M) {
                            break;
                        }
                        r += SEA_SEEN_STEP_M;
                    }
                    r - SEA_SEEN_STEP_M
                })
                .collect();
            log!("hdri yacht: where the sea shows past the deck, {} azimuths, {} rays, in {} ms", table.len(), rays.into_inner(), ((makepad_draw::monotonic_seconds() - started) * 1.0e3) as u128);
            table
        });
        let n = table.len();
        let a = d.x.atan2(-d.z).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU * n as f32 - 0.5;
        let k = a.floor().rem_euclid(n as f32) as usize % n;
        table[k].min(table[(k + 1) % n])
    }

    /// Whether a yacht's deck stands on this floor (props "yacht aft deck" or "yacht foredeck").
    pub fn has_deck(&self) -> bool {
        self.deck.is_some()
    }

    /// What a mesh face sends out of itself (a yacht deck's lenses and LED strip, yacht/lights.rs `glow`), as lit as
    /// `lamps_lit`: nothing by day or for any other face.
    pub fn deck_glow(&self, at: &super::mesh_scene::SurfacePoint) -> Vec3f {
        if self.deck.is_some() && self.lamps_lit > 0.0 && self.deck_lights && (super::yacht::TEAK..=super::yacht::LAST).contains(&at.material) {
            super::yacht::lights::glow(at) * self.lamps_lit
        } else {
            Vec3f::default()
        }
    }

    /// The guardrail and its grass between `from_m` and `reach_m` metres along `d` (unit, from the viewer) for a lookup
    /// `texel` radians wide, shaded by `shade`.
    pub fn lamps_seen_within(&self, d: Vec3f, texel: f32, from_m: f32, reach_m: f32, shade: &dyn Fn(Vec3f, Vec3f, TriMaterial) -> Vec3f) -> LampCover {
        self.rail_seen_by(d, texel, from_m, reach_m, false, shade)
    }

    /// [`Self::lamps_seen_within`] for a room standing on the road, which draws the rail in front of its own surfaces,
    /// and its outside, which draws what lies past the room: a texel whose four corner rays all meet one flat face of
    /// the beam lies on it whole, and is shaded from those four alone (its rays between them would meet the same face).
    pub fn rail_seen_within(&self, d: Vec3f, texel: f32, from_m: f32, reach_m: f32, shade: &dyn Fn(Vec3f, Vec3f, TriMaterial) -> Vec3f) -> LampCover {
        self.rail_seen_by(d, texel, from_m, reach_m, true, shade)
    }

    /// [`Self::lamps_seen_within`], a texel the beam covers whole shaded from its corners where `whole` says so.
    fn rail_seen_by(&self, d: Vec3f, texel: f32, from_m: f32, reach_m: f32, whole: bool, shade: &dyn Fn(Vec3f, Vec3f, TriMaterial) -> Vec3f) -> LampCover {
        let mut seen = LampCover::default();
        let Some(rail) = self.rail.as_deref().filter(|rail| rail.within(d, texel) && self.passes_rail(rail, d, texel, super::guardrail::RAIL_TOP_M + 0.06, 0.5, from_m, reach_m)) else {
            return seen;
        };
        // (the grass round it: only where the look passes over the strip the blades stand in)
        let blades = rail.grass.as_ref().filter(|_| self.passes_rail(rail, d, texel, 0.45, 0.65, from_m, (super::guardrail::GRASS_REACH_M + 2.0).min(reach_m)));
        let finest = rail.finest(d, texel);
        let n = if texel > 0.0 { ((texel / finest).ceil().max(1.0) as usize * 2).clamp(4, 32) } else { 1 };
        let w = 1.0 / (n * n) as f32;
        // the texel's two tangent directions
        let e1 = if d.y.abs() < 0.9 { Vec3f::cross(d, vec3f(0.0, 1.0, 0.0)).normalize() } else { Vec3f::cross(d, vec3f(1.0, 0.0, 0.0)).normalize() };
        let e2 = Vec3f::cross(d, e1);
        let ray = |i: usize, j: usize| {
            if n == 1 {
                d
            } else {
                let (u, v) = (((i as f32 + 0.5) / n as f32 - 0.5) * texel, ((j as f32 + 0.5) / n as f32 - 0.5) * texel);
                (d + e1 * u + e2 * v).normalize()
            }
        };
        if whole && n > 2 {
            let beam_foot = super::guardrail::RAIL_TOP_M - super::guardrail::RAIL_SECTION_M - self.eye;
            let corner = |i: usize, j: usize| {
                let sd = ray(i, j);
                let hit = rail.mesh.hit(Vec3f::default(), sd).filter(|h| h.material == TriMaterial::Rail && h.t >= from_m && h.t < reach_m && sd.y * h.t > beam_foot)?;
                let nearer = blades.and_then(|blades| blades.hit(Vec3f::default(), sd)).is_some_and(|b| b.t < hit.t);
                (!nearer).then_some((sd, hit))
            };
            let corners = [corner(0, 0), corner(n - 1, 0), corner(0, n - 1), corner(n - 1, n - 1)];
            if let [Some(a), Some(b), Some(c), Some(e)] = corners {
                let slack = 0.01 + 0.01 * a.1.t;
                let heights = [a, b, c, e].map(|(sd, hit)| sd.y * hit.t);
                let spread = heights.iter().fold(f32::NEG_INFINITY, |m, &y| m.max(y)) - heights.iter().fold(f32::INFINITY, |m, &y| m.min(y));
                if spread < WHOLE_SPREAD_M && [b, c, e].iter().all(|o| o.1.n.dot(a.1.n) > WHOLE_TURN && (o.1.t - a.1.t).abs() < slack) {
                    for (sd, hit) in [a, b, c, e] {
                        seen.colour += shade(sd * hit.t, hit.n, hit.material) * 0.25;
                    }
                    seen.housing += 1.0;
                    return seen;
                }
            }
        }
        for i in 0..n {
            for j in 0..n {
                let sd = ray(i, j);
                let mut best: Option<TriHit> = None;
                if let Some(hit) = rail.mesh.hit(Vec3f::default(), sd) {
                    if hit.t >= from_m && hit.t < reach_m {
                        best = Some(hit);
                    }
                }
                if let Some(hit) = blades.and_then(|blades| blades.hit(Vec3f::default(), sd)) {
                    if hit.t >= from_m && hit.t < reach_m && best.map_or(true, |b| hit.t < b.t) {
                        best = Some(hit);
                    }
                }
                if let Some(hit) = best {
                    seen.colour += shade(sd * hit.t, hit.n, hit.material) * w;
                    seen.housing += w;
                }
            }
        }
        seen
    }
    /// A Road's asphalt share at the ground point along `d` (unit, below the horizon): 1 on the road, 0 beside it,
    /// its edge soft over a texel's footprint as `sample_with` draws it; 0 for every other kind and above the
    /// horizon. The hand-over's second material (`FloorMatch`).
    pub fn road_share(&self, d: Vec3f, texel: f32) -> f32 {
        self.road_shares(d, texel).0
    }

    /// [`Self::road_share`] and a runway's apron's share there (`runway_ground`; 0 for a road): the apron is paved
    /// but is not the asphalt the hand-over measured, so it keeps its own albedo (`Env::floor_carry`).
    pub fn road_shares(&self, d: Vec3f, texel: f32) -> (f32, f32) {
        if self.kind != FloorKind::Road {
            return (0.0, 0.0);
        }
        let s = (-d.y).min(1.0);
        if !(s > 0.0) {
            return (0.0, 0.0);
        }
        let to_ground = self.eye / s;
        let (x, z) = (d.x * to_ground, d.z * to_ground);
        let r = (d.x * d.x + d.z * d.z).sqrt() * to_ground;
        let foot = if texel > 0.0 { self.eye * texel / (s * s).max(1.0e-30) } else { 0.0 };
        let frame = self.road.frame(x, z);
        let lateral = frame.v.abs();
        let ahead = (x * frame.t[0] + z * frame.t[1]).abs();
        let width = if r > 0.0 { (foot * lateral + r * texel * ahead) / r } else { 0.0 };
        let road = 1.0 - soft_step(lateral - self.half, width);
        self.runway_ground(frame, x, z, r, foot, r * texel, road, 0.0, false).map_or((road, 0.0), |(_, road, _, apron)| (road - apron, apron))
    }

    /// A runway's ground at the ground point (x, z) `r` metres out (its road frame `frame`; the footprint along the
    /// look `foot` and across it `side`), its road's and verge's shares by its sides `road` and `verge`: the road's and
    /// the verge's shares with its ends in, and with `albedo` its pavement's albedo there (the asphalt under its rubber,
    /// its paint's share over it: runway.rs, as the GPU's `far_at`; under snow weather's cover the cover's). The road's
    /// share takes in the terminal's apron at night, paved (its damp film the pavement's: `damp_slopes_at`), and the
    /// apron's share of it comes last. None for a road.
    #[allow(clippy::too_many_arguments)]
    fn runway_ground(&self, frame: RoadFrame, x: f32, z: f32, r: f32, foot: f32, side: f32, road: f32, verge: f32, albedo: bool) -> Option<(Vec3f, f32, f32, f32)> {
        let (runway, paint) = self.runway.as_ref()?;
        let lateral = frame.v.abs();
        let ahead = (x * frame.t[0] + z * frame.t[1]).abs();
        let (wx, wa) = if r > 0.0 { ((foot * lateral + side * ahead) / r, (foot * ahead + side * lateral) / r) } else { (0.0, 0.0) };
        let end = runway.end(frame.u);
        let (ke, kv) = (1.0 - soft_step(end, wa), 1.0 - soft_step(end - self.verge, wa));
        let (road, verge) = (road * ke, (road + verge) * kv - road * ke);
        // the terminal's apron at night, paved over the field (runway.rs `Runway::apron`)
        let shown = if self.runway_lights.is_some() { super::runway::apron_shown(self.runway_lit()) } else { 0.0 };
        let apron = if shown > 0.0 { shown * runway.apron(frame.v, frame.u, wx, wa) * (1.0 - road - verge).max(0.0) } else { 0.0 };
        if !albedo || self.snow {
            return Some((self.main, road + apron, verge, apron));
        }
        let rubber = runway.rubber(frame.v, frame.u);
        let marks = if runway.painted { runway.marks(frame.v, frame.u, wx, wa) * self.paint_kept } else { 0.0 };
        let main = (self.main * (1.0 - 0.6 * rubber)).mix(*paint * (1.0 - 0.7 * rubber), marks);
        if apron > 0.0 {
            let concrete = vec3f(super::runway::APRON_ALBEDO[0], super::runway::APRON_ALBEDO[1], super::runway::APRON_ALBEDO[2]);
            return Some(((main * road + concrete * apron) * (1.0 / (road + apron)), road + apron, verge, apron));
        }
        Some((main, road, verge, 0.0))
    }

    /// The share of the ground along `d` (unit, below the horizon) a runway's standing water covers at Wet ground `wet`
    /// (`Env::floor_puddles`); None for a road and every other kind. A wet runway is one thin film over the whole
    /// pavement (`Env::damp_sheen`, its streaks long and even, broken only where the paint under it is); water stands only in the worn wheel
    /// paths of the touchdown zone (`Runway::rubber`: soft bands along the runway metres wide, fading in and out over
    /// hundreds of metres), at most RUNWAY_PATH_WATER of the ground there, more of it the wetter; the grass beside
    /// holds none (as Grass: `wet_cover`). Past 0.9 the water rises over all of it (`puddle_flood`). (The weather's
    /// puddle field, blots of fbm metres across, laid sharp mirrors of the black night sky in patches over the lit
    /// film: a camouflage over the whole runway.)
    pub(crate) fn runway_standing(&self, d: Vec3f, wet: f32) -> Option<f32> {
        let (runway, _) = self.runway.as_ref()?;
        let s = (-d.y).min(1.0);
        if !(s > 0.0) || !(wet > 0.0) {
            return Some(0.0);
        }
        let to_ground = self.eye / s;
        let frame = self.road.frame(d.x * to_ground, d.z * to_ground);
        let road = (1.0 - soft_step(frame.v.abs() - self.half, RUNWAY_WATER_EDGE_M)) * (1.0 - soft_step(runway.end(frame.u), RUNWAY_WATER_EDGE_M));
        let held = road * runway.rubber(frame.v, frame.u) * RUNWAY_PATH_WATER * smooth(0.3, 1.0, wet);
        let flood = super::weather::puddle_flood(wet);
        Some(if flood > 0.0 { 1.0 - (1.0 - held) * (1.0 - flood) } else { held })
    }

    /// A runway as the GPU's ask takes it (`makepad_floor::FloorAsk::runway`); None for a road and every other kind.
    pub fn runway_ask(&self) -> Option<[f32; 2]> {
        self.runway.as_ref().map(|(r, _)| r.ask())
    }

    /// A Lake's ground at the ground point (x, z) `r` metres out (`texel` the lookup's width in radians, `foot` its
    /// footprint along the look, metres): its beach's share and its water's (the rest is the far bank).
    fn lake_ground(&self, x: f32, z: f32, r: f32, texel: f32, foot: f32) -> (f32, f32) {
        let front = LAKE_FRONT_AZ_DEG.to_radians();
        let (fx, fz) = (front.sin(), -front.cos());
        // the angle off straight behind past the shore's sector there (Shore: its share of the back half), from
        // their cosines (the sector's edge is no wider than a texel: the difference of cosines over the
        // sector's sine is the angle there; a sector of no width is all water)
        let cos_behind = if r > 0.0 { (-(x * fx + z * fz) / r).clamp(-1.0, 1.0) } else { 1.0 };
        let sector = self.numbers[2] * std::f32::consts::FRAC_PI_2;
        let past = (sector.cos() - cos_behind) / sector.sin().max(0.05);
        let land = 1.0 - soft_step(past, texel);
        let beach = land * (1.0 - soft_step(r - LAKE_BEACH_M, foot));
        // (under the skyline the water runs on to the horizon: Far shore applies only without it, Q3)
        let water = if self.skyline { 1.0 - land } else { (1.0 - land) * (1.0 - soft_step(r - self.numbers[0], foot)) };
        (beach, water)
    }

    /// The slopes (variance per axis) of the damp film between the puddles at the ground point along `d` (unit, below
    /// the horizon; `Env::damp_sheen`): each ground's own (`damp_films`) in its share of the texel, as `sample_with`
    /// lays them: a Road's asphalt, its verge and what lies beside it, a Lake's beach and its far bank (its water has
    /// no damp ground), the other kinds' one ground. The shares' slopes add as variances: the mixed facets' second
    /// moment. Above the horizon, the main ground's.
    pub(crate) fn damp_slopes_at(&self, d: Vec3f, texel: f32) -> f32 {
        let [main, second, third] = self.films;
        let s = (-d.y).min(1.0);
        if !(s > 0.0) || !matches!(self.kind, FloorKind::Road | FloorKind::Lake) {
            return main;
        }
        let to_ground = self.eye / s;
        let (x, z) = (d.x * to_ground, d.z * to_ground);
        let r = (d.x * d.x + d.z * d.z).sqrt() * to_ground;
        let foot = if texel > 0.0 { self.eye * texel / (s * s).max(1.0e-30) } else { 0.0 };
        if self.kind == FloorKind::Road {
            // (the road's and the verge's edges as `sample_with` softens them)
            let frame = self.road.frame(x, z);
            let lateral = frame.v.abs();
            let ahead = (x * frame.t[0] + z * frame.t[1]).abs();
            let width = if r > 0.0 { (foot * lateral + r * texel * ahead) / r } else { 0.0 };
            let road = 1.0 - soft_step(lateral - self.half, width);
            let verge = (1.0 - soft_step(lateral - self.half - self.verge, width)) - road;
            let (road, verge) = self.runway_ground(frame, x, z, r, foot, r * texel, road, verge, false).map_or((road, verge), |(_, road, verge, _)| (road, verge));
            return main * road + second * verge + third * (1.0 - road - verge);
        }
        // (the open sea is water all round: no far bank's film)
        if self.open_sea.is_some() {
            return second;
        }
        let (beach, water) = self.lake_ground(x, z, r, texel, foot);
        let ground = 1.0 - water;
        if ground > 0.0 { (second * beach + third * (ground - beach)) / ground } else { second }
    }

    /// The kind's own numbers as the GPU's ask takes them (`FloorParams::kind_numbers`, as clamped): under the skyline
    /// a Lake's Far shore is its farthest (Q3: the water runs on to the horizon; the planes never reach it).
    pub fn ask_numbers(&self) -> [f32; 8] {
        let mut numbers = self.numbers;
        if self.skyline && self.kind == FloorKind::Lake {
            numbers[0] = FLOOR_FAR_SHORE_RANGE.1;
        }
        // a Beach's first: its Water as the viewer stands (short of the vegetation line); its fifth and sixth: the
        // sand's height under the viewer over the still water and the meander's offset there (`BeachShore`), so the
        // GPU's eye stands where the far model's does
        if let Some(beach) = &self.beach {
            // (its wind, the kind's fifth, as the shore holds it, goes seventh: the fifth and sixth are the engine's)
            numbers[6] = beach.wind;
            numbers[0] = beach.water();
            numbers[4] = beach.stand;
            numbers[5] = beach.m0;
            // and its eighth (no overgrowth on a beach): the deviation of the Jacobian's trace its lagoon's waves give
            numbers[7] = beach.chop_deviation();
        }
        numbers
    }

    /// The flat floor's test: no distant map.
    #[cfg(test)]
    pub(crate) fn without_variation(mut self) -> FloorModel {
        self.vary = false;
        self
    }

    pub fn kind(&self) -> FloorKind {
        self.kind
    }

    /// A Beach's shore (its waterline, vegetation line, wrack lines and height), None for the other kinds.
    pub fn beach(&self) -> Option<&BeachShore> {
        self.beach.as_ref()
    }

    /// A Beach's islet out at sea along `d` (`BeachShore::islet_seen`), a texel `texel` radians wide; None for every
    /// other kind and off the islet.
    pub fn islet_seen(&self, d: Vec3f, texel: f32) -> Option<IsletHit> {
        let shore = self.beach.as_ref()?;
        shore.islet_seen(d, self.eye + shore.stand, texel)
    }

    /// The floor's seed.
    pub fn seed(&self) -> u32 {
        self.seed
    }

    /// The near reach R, metres.
    pub fn reach_m(&self) -> f32 {
        self.reach
    }

    /// This model with the near reach its attached planes were drawn with (`FloorPlanes::reach`; 0, unknown: the full
    /// reach), where a pitch's mown turf leaves its share of the wear to them (`FloorFar::pitch_near`).
    pub fn with_planes_reach(mut self, reach_m: f32) -> FloorModel {
        self.planes_reach = if reach_m > 0.0 { reach_m } else { self.reach };
        self
    }

    /// The eye over the ground, metres.
    pub fn eye_m(&self) -> f32 {
        self.eye
    }

    /// Under the summit with the ruin (props "summit ruin" on a Mountain): the valley floor under the eye, metres (its
    /// drop and the eye over the summit), from which the skyline's ranges are seen (`Env::strip_look`). None for every
    /// other floor, a plain Mountain's included: its valley takes all below the horizon (plan hdri-8 Q4).
    pub fn valley_depth_m(&self) -> Option<f32> {
        (self.kind == FloorKind::Mountain && self.summit_ruin).then(|| self.numbers[0] + self.eye)
    }

    /// How tall the blades standing on the ground are, metres: a Grass field's (its Length, as the GPU's `blen`), the
    /// field's beside a road of grass (`ROAD_FIELD_STAND_M`, the canopy's tallest there), else 0 (a ground that lies
    /// flat). The speckle's strokes are as tall as the canopy's top shows in the map (`FloorMatch::speckle_row`).
    pub fn standing_m(&self) -> f32 {
        match self.kind {
            FloorKind::Grass => self.numbers[0].clamp(0.02, 0.6),
            FloorKind::Road if self.numbers[4] < 0.5 => ROAD_FIELD_STAND_M,
            _ => 0.0,
        }
    }

    /// The kind's material constants this model was made with.
    /// The Grass field beside a road and on a lake's far bank (linear RGB as `field` holds it, the weather's snow
    /// not): the GPU ask's `field` (plan hdri-8 T3b), so the near relief's field is the far model's.
    pub fn field_albedo(&self) -> [f32; 3] {
        arr3(self.field)
    }

    /// The weather's snow cover as the floor takes it: its albedo (rgb, untinted) and its roughness (the Snow kind's):
    /// the GPU ask's `cover`.
    pub fn snow_cover() -> [f32; 4] {
        let [r, g, b] = SNOW_ALBEDO;
        [r, g, b, FloorModel::recipe(FloorKind::Snow).roughness]
    }

    /// The far model's mean material where the near relief hands over to it, at twice the near reach R (the ground
    /// eye / (2R) down): its albedo (tint and the weather's snow in, `mean_albedo`) and its roughness (the kind's, or
    /// the snow cover's under snow weather): the GPU ask's `far`.
    pub fn far_material(&self) -> [f32; 4] {
        let [r, g, b] = self.mean_albedo((self.eye / (2.0 * self.reach)).atan());
        let roughness = if self.snow { FloorModel::snow_cover()[3] } else { self.recipe.roughness };
        [r, g, b, roughness]
    }

    pub fn kinds_recipe(&self) -> FloorRecipe {
        self.recipe
    }

    /// A Grass pitch's turf as the GPU's mown turf draws it (the app's `FloorAsk::turf`); None off a pitch.
    pub fn turf(&self) -> Option<PitchTurf> {
        self.pitch.as_ref().map(Pitch::turf)
    }

    /// True when the planes hand over to this far model by twice the near reach on the eye's own ground, where
    /// `FloorMatch` carries their lit mean and fine texture on: every kind but the Mountain, Sand and the Lake. A
    /// Mountain's planes run on to the coarse reach and their top rows are already its far valley (the GPU fades the
    /// valley into the far model's mean by the coarse reach, onto the flat valley floor's distance): a hand-over measured
    /// on the eye's own ground just inside R reads the valley far below against the summit's rock there (a gain that
    /// darkened the whole far valley), and its speckle (cells of 2.5 planes texels, 5.5 tall) runs on with that contrast
    /// over the far ridges and up the haze band to the horizon: vertical stripes. Sand's planes run on over its dunes
    /// to the coarse reach: the hand-over read the dune the viewer stands on against the flat ground, and its gain and
    /// speckle (the ripples' contrast) ran on over the far dunes: tinted bands and vertical stripes. The Lake's ground
    /// just inside R is its beach, and past 2R it has none but the far bank: the pebbles' contrast ran on over the bank's
    /// grass and up the haze as stripes. The Moon's planes run on to its horizon and over it.
    /// A Beach's ground just inside R is sand, past 2R mostly its sea.
    pub fn hands_over_at_reach(&self) -> bool {
        !matches!(self.kind, FloorKind::Mountain | FloorKind::Sand | FloorKind::Lake | FloorKind::Moon | FloorKind::Beach)
    }

    /// True when the floor mirrors the sky (a Lake's water or ice, a Beach's sea, the skyline's sea it carries on), so
    /// the discs' reflections are as small as they are.
    pub fn mirrors(&self) -> bool {
        matches!(self.kind, FloorKind::Lake | FloorKind::Beach) || self.sea.is_some()
    }

    /// True when the floor's water has ripples (a Lake that is not frozen, Ripples over 0, or under rain): its sun is
    /// drawn as an analytic glitter (`glitter`), not as the mirrored disc.
    /// The skyline's sea (never frozen: the strip's sea is open water under any weather) ripples at SEA_RIPPLES; a
    /// Beach's lagoon by its own waves (`BeachShore::sea_normal`).
    pub fn rippled(&self) -> bool {
        (self.kind == FloorKind::Lake && !self.snow && (self.numbers[1] > 0.0 || self.rain.is_some() || self.open_sea.is_some()) && self.vary) || ((self.sea.is_some() || self.kind == FloorKind::Beach) && self.vary)
    }

    /// The water's Ripples: a Lake's own, else the skyline's sea's.
    fn ripples(&self) -> f32 {
        if self.kind == FloorKind::Lake { self.numbers[1] } else { SEA_RIPPLES }
    }

    /// True when the weather's snow covers the floor: the planes are rendered with it (the kinds' relief and plants
    /// under the snow), so what they hide of a thing changes with it (`Env::mesh_looks_key`).
    pub(crate) fn snowed(&self) -> bool {
        self.snow
    }

    /// True when a Lake is frozen (the weather snows, §3.8).
    pub fn frozen(&self) -> bool {
        self.kind == FloorKind::Lake && self.snow
    }

    /// The far model's mean albedo of the kind's own ground (its main zone: the road's band, the lake's bed or its ice,
    /// the summit), seen `depression` radians down, without the distant map: what the near relief's mean comes to at
    /// 2R (§4.9's test). Tint and the weather's snow are in.
    pub fn mean_albedo(&self, depression: f32) -> [f32; 3] {
        arr3(self.main_at(depression.sin().clamp(0.0, 1.0)))
    }

    fn main_at(&self, s: f32) -> Vec3f {
        self.main + self.main_slope * s
    }

    /// The far model along `d` (unit, map frame, below the horizon), for a lookup `texel` radians wide (0: an exact
    /// direction, everything at full detail).
    pub fn sample(&self, d: Vec3f, texel: f32) -> FloorFar {
        self.sample_with(d, texel, true)
    }

    /// [`Self::sample`]; `ripples` false leaves the water's ripples unresolved (a held bake's lever): its normal, which
    /// the sky's mirror is turned by, straight up.
    pub fn sample_with(&self, d: Vec3f, texel: f32, ripples: bool) -> FloorFar {
        let up = vec3f(0.0, 1.0, 0.0);
        let s = (-d.y).min(1.0);
        if !(s > 0.0) {
            return FloorFar { albedo: self.main_at(0.0), water: 0.0, ice: 0.0, normal: up, keep: 1.0, shade: 1.0, glint: up, slopes: 0.0, slopes_all: 0.0, rough: 0.0, dist: f32::MAX, pitch: None, pitch_near: None };
        }
        let h = (d.x * d.x + d.z * d.z).sqrt();
        // the ground point and its distance, and a texel's footprint on the ground: along the look and across it
        let to_ground = self.eye / s;
        let (x, z) = (d.x * to_ground, d.z * to_ground);
        let r = h * to_ground;
        let foot = if texel > 0.0 { self.eye * texel / (s * s).max(1.0e-30) } else { 0.0 };
        let side = r * texel;
        let mut far = FloorFar { albedo: self.main_at(s), water: 0.0, ice: 0.0, normal: up, keep: 1.0, shade: 1.0, glint: up, slopes: 0.0, slopes_all: 0.0, rough: 0.0, dist: to_ground.min(f32::MAX), pitch: None, pitch_near: None };
        match self.kind {
            FloorKind::Road => {
                // the ground point in the road's own frame: across it and along it, the road's direction there
                let frame = self.road.frame(x, z);
                let lateral = frame.v.abs();
                let ahead = (x * frame.t[0] + z * frame.t[1]).abs();
                // the edges' softening: the radial footprint across the road and the lateral one along it
                let width = if r > 0.0 { (foot * lateral + side * ahead) / r } else { 0.0 };
                let road = 1.0 - soft_step(lateral - self.half, width);
                let verge = (1.0 - soft_step(lateral - self.half - self.verge, width)) - road;
                far.albedo = match self.runway_ground(frame, x, z, r, foot, side, road, verge, true) {
                    Some((main, road, verge, _)) => main * road + self.second * verge + self.third * (1.0 - road - verge),
                    None => self.main * road + self.second * verge + self.third * (1.0 - road - verge),
                };
            }
            FloorKind::Mountain => {
                let plateau = 1.0 - soft_step(r - self.summit, foot);
                // the valley floor, the drop and the eye below: farther at the same depression
                let depth = self.numbers[0] + self.eye;
                let valley_r = h * depth / s;
                let valley_foot = if texel > 0.0 { depth * texel / (s * s).max(1.0e-30) } else { 0.0 };
                // (each zone's distant map only where it shows)
                let (valley, _) = if plateau < 1.0 { self.distant(self.second, d.x * depth / s, d.z * depth / s, valley_foot, VALLEY_SCALE, 1.0) } else { (self.second, 1.0) };
                let haze = (-(valley_r * valley_r + depth * depth).sqrt() / MOUNTAIN_HAZE_M).exp();
                let (summit, shade) = if plateau > 0.0 { self.distant(self.main, x, z, foot, 1.0, self.fade_in(r)) } else { (self.main, 1.0) };
                far.albedo = summit * plateau + valley * (1.0 - plateau);
                far.shade = shade;
                far.keep = plateau + haze * (1.0 - plateau);
                far.dist = far.dist * plateau + (depth / s).min(f32::MAX) * (1.0 - plateau);
                return far;
            }
            FloorKind::Beach => {
                let shore = self.beach.as_ref().expect("a Beach's model has its shore");
                // the look's ground: the still water's plane (the sand under the viewer stands `stand` over it), or,
                // inside the island, the island's level, the eye's own ground (the planes' too: `BeachShore`)
                let eye_w = self.eye + shore.stand;
                let to_water = eye_w / s;
                let (wx, wz) = (d.x * to_water, d.z * to_water);
                let (dw, aw) = shore.to_shore(wx, wz);
                let foot_w = if texel > 0.0 { eye_w * texel / (s * s).max(1.0e-30) } else { 0.0 };
                let side_w = h * to_water * texel;
                // (the island's plateau past its far shore: where the look meets the island's level well inside the
                // waterline, the look is on land whatever its still-water point beyond lies over)
                let (dl, al) = shore.to_shore(x, z);
                let land = if dl > shore.vegetation_line(al) + 20.0 { 1.0 } else { soft_step(dw, foot_w) };
                let water = 1.0 - land;
                if land > 0.0 {
                    // the sand up to the vegetation line, the humus-darkened sand behind it (its share as the near relief
                    // lays it)
                    let vl = shore.vegetation_line(al) + 2.0;
                    let dry = self.second.mix(self.third, smooth(vl - 1.5, vl + 3.0, dl));
                    let (dry, shade) = self.distant(dry, x, z, foot, 1.0, self.fade_in(r));
                    far.albedo = dry;
                    far.shade = shade;
                }
                if water > 0.0 || r < 2.0 * self.reach {
                    // the lagoon's water by its depth over its bed (`BeachShore::body_at`: the refracted look's cosine
                    // from the look's own), the reef flat's foam, the ocean's past the reef; the breakers on the reef's
                    // edge stand over it all (`surf`), white water lit as the ground is
                    let u = (-dw).max(0.0);
                    let wfoot = foot_w.max(foot);
                    let ct = (1.0 - h * h / 1.777).max(0.0).sqrt();
                    let mut body = shore.body_at(wx, wz, u, aw, (wfoot * side_w).sqrt(), ct);
                    // the waves (their normal, the slopes the texel leaves, all of them) and the whitecaps they fold
                    // into; the reef's white water
                    let (normal, slopes, all, caps) = if self.vary { shore.sea_normal(wx, wz, wfoot, side_w, u) } else { (up, 0.0, 0.0, shore.whitecaps_mean(u)) };
                    let foam = 1.0 - (1.0 - shore.reef_foam(u, aw)) * (1.0 - caps);
                    body = body.mix(vec3f(0.8, 0.8, 0.78), foam);
                    let (surf, high, light, shade) = if water > 0.0 { shore.surf(d, eye_w, texel) } else { (0.0, 0.0, 1.0, 1.0) };
                    // (lit on each puff's face as the sun finds it, relative to level ground: `surf`'s third)
                    let white = (vec3f(0.03, 0.085, 0.12) * shade).mix(Vec3f::all(BeachShore::whiten(0.88 * light)), smooth(0.0, 0.35, high));
                    far.albedo = far.albedo * land + body.mix(white, surf) * water;
                    far.dist = to_ground * land + to_water * water;
                    far.water = water * (1.0 - 0.8 * foam) * (1.0 - surf);
                    far.rough = slopes;
                    (far.glint, far.slopes, far.slopes_all) = (normal, slopes, all);
                    // Rain (the weather lane), as on the Lake: its young rings the texel resolves turn the mirror with the
                    // waves, the rest of its slopes spread it; the glitter takes all of the rain's slopes as unresolved
                    let mut centre = if ripples { normal } else { up };
                    if let Some(rain) = &self.rain {
                        let (gx, gz, left) = rain.at(wx, wz, wfoot, side_w);
                        if ripples {
                            centre = vec3f(centre.x / centre.y - gx, 1.0, centre.z / centre.y - gz).normalize();
                        }
                        far.rough += left;
                        far.slopes += rain.all();
                        far.slopes_all += rain.all();
                    }
                    far.normal = visible_tilt(centre, far.rough, wx, wz, s);
                }
                return far;
            }
            FloorKind::Lake if self.open_sea.is_some() => {
                // the open sea all round: the ocean's waves for its wind (the Beach's spectrum, far out past any reef),
                // the ship's wake on them (its waves turn the normal, its foam whitens the water as the whitecaps do)
                let (shore, body, wake) = self.open_sea.as_ref().expect("an open sea");
                let (mut normal, slopes, all, caps) = if self.vary { shore.sea_normal(x, z, foot, side, OPEN_SEA_OUT_M) } else { (up, 0.0, 0.0, shore.whitecaps_mean(OPEN_SEA_OUT_M)) };
                let mut foam = caps;
                let mut body = *body;
                if let Some(w) = wake {
                    let (dd, xx) = w.local(x, z);
                    if w.reaches(dd, xx) {
                        // (the wider of the footprint's two sides: the lace and the waves are band-limited along the look too)
                        let fw = foot.max(side);
                        if self.vary {
                            let (gx, gz) = w.slopes(x, z, fw);
                            normal = vec3f(normal.x / normal.y - gx, 1.0, normal.z / normal.y - gz).normalize();
                        }
                        // (the foam's lace is cells of 13 and 38 cm: at a grazing look the footprint along it is many
                        // times the one across it, so it is taken at the footprint across and averaged over looks
                        // spread along the footprint, up to eight: a lace band-limited by the long side was a smear,
                        // by the short side alone a speckle)
                        let n = (foot / side.max(1.0e-4)).ceil().clamp(1.0, 8.0) as usize;
                        let (rx, rz) = if r > 0.0 { (x / r, z / r) } else { (0.0, 1.0) };
                        let (mut f, mut aerated) = (0.0f32, 0.0f32);
                        for k in 0..n {
                            let o = ((k as f32 + 0.5) / n as f32 - 0.5) * foot;
                            let (kd, kx) = w.local(x + rx * o, z + rz * o);
                            let (fk, ak) = w.foam(kd, kx, side);
                            f += fk;
                            aerated += ak;
                        }
                        let (f, aerated) = (f / n as f32, aerated / n as f32);
                        foam = 1.0 - (1.0 - foam) * (1.0 - f);
                        body = body.mix(OPEN_SEA_AERATED, aerated);
                    }
                }
                far.albedo = body.mix(vec3f(0.8, 0.8, 0.78), foam);
                far.water = 1.0 - 0.9 * foam;
                far.rough = slopes;
                (far.glint, far.slopes, far.slopes_all) = (normal, slopes, all);
                let centre = if ripples { normal } else { up };
                far.normal = visible_tilt(centre, far.rough, x, z, s);
                return far;
            }
            FloorKind::Lake => {
                let (beach, water) = self.lake_ground(x, z, r, texel, foot);
                let ground = (1.0 - water).max(0.0);
                // the lake's own share keeps its bed's or its ice's colour unvaried: what shows there is its mirror
                let (dry, shade) = if ground > 0.0 { self.distant((self.second * beach + self.third * (ground - beach)) * (1.0 / ground), x, z, foot, 1.0, self.fade_in(r)) } else { (self.main, 1.0) };
                far.albedo = dry * ground + self.main * water;
                far.shade = shade;
                if self.snow {
                    far.ice = water;
                } else if water > 0.0 || r < 2.0 * self.reach {
                    far.water = water;
                    // (a held bake leaves the ripples it resolves level; its glitter follows the wavelets as a released
                    // one's does). The ripples also run under the shore's sector within the planes' 2R, where their own
                    // waterline meanders past the wedge's edge: their water there takes this normal too (only the
                    // water reads it), so it ripples on across the edge's column instead of lying flat beside it
                    // The mirror: the ripples as the gusts there raise them (`gust`), and the slopes the texel leaves
                    // unresolved as they raise them, which the mirror's facets spread by (`rough`, `mirror_lobe`) round
                    // their visible mean (`visible_tilt`), held or released alike: the far lake is the same in a drag
                    // and once released. The sun's glitter keeps the lake's mean ripples: a gust lane resolved at one
                    // bake width and averaged at another would change its light, which holds across widths (`glitter`)
                    let (normal, slopes) = self.ripple_normal(x, z, foot, side);
                    // (no ripples, no gusts to scale)
                    let gust = if slopes > 0.0 || normal.y < 1.0 { self.gust(x, z, foot, side) } else { 1.0 };
                    let mut centre = if ripples { vec3f(gust * normal.x / normal.y, 1.0, gust * normal.z / normal.y).normalize() } else { up };
                    far.rough = slopes * gust * gust;
                    (far.glint, far.slopes, far.slopes_all) = (normal, slopes, self.all_slopes());
                    // Rain (the weather lane): its young rings the texel resolves turn the mirror with the ripples (a held
                    // bake leaves them level, as it does the ripples), the rest of its slopes spread it; the glitter takes
                    // all of the rain's slopes as unresolved
                    if let Some(rain) = &self.rain {
                        let (gx, gz, left) = rain.at(x, z, foot, side);
                        if ripples {
                            centre = vec3f(centre.x / centre.y - gx, 1.0, centre.z / centre.y - gz).normalize();
                        }
                        far.rough += left;
                        far.slopes += rain.all();
                        far.slopes_all += rain.all();
                    }
                    far.normal = visible_tilt(centre, far.rough, x, z, s);
                }
                self.sea_over(&mut far, d, s, texel, (x, z, foot, side), ripples);
                return far;
            }
            _ => {}
        }
        (far.albedo, far.shade) = self.distant(far.albedo, x, z, foot, 1.0, self.fade_in(r));
        if let Some(pitch) = &self.pitch {
            let m = self.main_at(s);
            // (the share of the wear the planes' mown turf draws: their near share at the reach they were drawn with, as
            // the GPU's `near_rd`)
            let pr = self.planes_reach;
            let drawn = if r < 2.0 * pr { 1.0 - smooth(pr * fade_start(d, self.seed), 2.0 * pr, r) } else { 0.0 };
            let (all, near) = pitch.at(x, z, r, s, foot, side, luma(m), drawn);
            far.pitch = Some(all);
            far.pitch_near = near;
            // (the mown sward seen as low as here: the GPU's drawn turf has it, `pitch::sward_view`)
            far.albedo = far.pitched(far.albedo * super::pitch::sward_view(s));
        }
        self.sea_over(&mut far, d, s, texel, (x, z, foot, side), ripples);
        far
    }

    /// The skyline's sea over `far` along `d` (`s` the sine of its depression, `texel` the lookup's width in radians;
    /// `ground` the ground point, its footprint along the look and across it), where this floor carries it on (D2):
    /// open water between the strip's far and near edge there (`SeaEdge::at`, by angle, each edge softened over the
    /// texel), over the deep water's dark body (the Lake's), rippled at SEA_RIPPLES (or a Lake's Ripples); a beach of the
    /// Lake's pebbles and sand SEA_BEACH_M wide inward of the shore; both over the floor's dry share only (a Lake's water
    /// or ice stays its own). Nothing without a sea.
    fn sea_over(&self, far: &mut FloorFar, d: Vec3f, s: f32, texel: f32, ground: (f32, f32, f32, f32), ripples: bool) {
        let Some(edge) = &self.sea else { return };
        let dry = (1.0 - far.water - far.ice).max(0.0);
        if !(dry > 0.0) {
            return;
        }
        let [open_from, near] = edge.at(ibl::dir_to_equirect_uv([d.x, d.y, d.z])[0]);
        if !(near > open_from) {
            return;
        }
        let al = s.min(1.0).asin();
        let cover = |edge: f32| soft_step(al - edge, texel);
        let open = if open_from > 0.0 { cover(open_from) } else { 1.0 };
        let water = (open - cover(near)).max(0.0) * dry;
        // the beach: from the shore inward by SEA_BEACH_M of the floor's own ground (all of it when the shore is nearer)
        let shore_r = self.eye / near.tan().max(1.0e-6);
        let inner = if shore_r > SEA_BEACH_M { (self.eye / (shore_r - SEA_BEACH_M)).atan() } else { std::f32::consts::FRAC_PI_2 + 1.0 };
        let beach = (cover(near) - cover(inner)).max(0.0) * dry;
        if !(water > 0.0 || beach > 0.0) {
            return;
        }
        let recipe = FloorModel::recipe(FloorKind::Lake);
        let bed = v3(recipe.alt);
        let sand = if self.snow { v3(SNOW_ALBEDO) } else { v3(recipe.albedo) };
        far.albedo = far.albedo * (1.0 - water - beach) + bed * water + sand * beach;
        if water > 0.0 {
            far.water += water;
            if far.slopes_all == 0.0 {
                let (x, z, foot, side) = ground;
                let (normal, slopes) = self.ripple_normal(x, z, foot, side);
                far.normal = if ripples { normal } else { vec3f(0.0, 1.0, 0.0) };
                (far.glint, far.slopes, far.slopes_all) = (normal, slopes, self.all_slopes());
                // rain on the sea (the weather lane): far off, its slopes are all a sheen, which the mirror's facets
                // spread it by round their visible mean
                if let Some(rain) = &self.rain {
                    far.rough = rain.all();
                    far.slopes += rain.all();
                    far.slopes_all += rain.all();
                    far.normal = visible_tilt(far.normal, far.rough, x, z, s);
                }
            }
        }
    }

    /// `c` under the distant map at ground point (x, z), its octaves band-limited to a footprint `foot` (§3.9);
    /// `scale` stretches the wavelengths (a Mountain's valley). Its mean over the ground is `c` (value noise is 0.5 on
    /// average), so the far model stays the near relief's mean.
    /// Also its brightness factor.
    /// `fade` (0..1, `fade_in`) is how much of it shows: the distant map fades in with distance (§3.9).
    fn distant(&self, c: Vec3f, x: f32, z: f32, foot: f32, scale: f32, fade: f32) -> (Vec3f, f32) {
        if !self.vary || !(fade > 0.0) {
            return (c, 1.0);
        }
        let mut bright = 0.0;
        let mut hue = 0.0;
        let per_foot = if foot > 0.0 { 1.0 / foot } else { f32::INFINITY };
        for k in 0..3 {
            let wavelength = DISTANT_WAVELENGTHS_M[k] * scale;
            let weight = band_ratio(wavelength * per_foot);
            if weight > 0.0 {
                let seed = self.seed.wrapping_mul(0x9e37_79b9) ^ (0x51ed_0000 + k as u32);
                let inv = 1.0 / wavelength;
                let n = 2.0 * cell_noise(x * inv, z * inv, seed) - 1.0;
                bright += weight * DISTANT_AMPLITUDES[k] * n;
                // the hue drifts with the largest patches' brightness: the brighter patches the drier
                if k == 0 {
                    hue = weight * n;
                }
            }
        }
        let (bright, hue) = (bright * fade, hue * fade);
        let out = c * (1.0 + bright) + self.drift * hue;
        (vec3f(out.x.max(0.0), out.y.max(0.0), out.z.max(0.0)), 1.0 + bright)
    }

    /// The variance (per axis) of all the ripples' slopes: a wave of slope a has a^2 / 2 along it and its bend
    /// (RIPPLE_BEND_RATE x RIPPLE_BEND)^2 / 2 of that across it, a^2 / 4 per axis over its turns.
    fn all_slopes(&self) -> f32 {
        let amount = if self.vary { self.ripples().max(0.0) } else { 0.0 };
        let bent = 1.0 + 0.5 * (RIPPLE_BEND_RATE * RIPPLE_BEND) * (RIPPLE_BEND_RATE * RIPPLE_BEND);
        RIPPLE_WAVES as f32 * 0.25 * (amount * RIPPLE_SLOPE) * (amount * RIPPLE_SLOPE) * bent
    }

    /// The kind's own ground texture at ground point (x, z), as its GPU shader draws its largest octaves (the same
    /// wavelengths and amplitudes: Grass's mottle, the Rock summit's tone patches), each faded at its Nyquist for a
    /// footprint `foot` (as the GPU's `lod` with the released samples): what the far model carries on where the planes
    /// hand over to it (`Env::floor_carry`), so the field's texture keeps its feature scale and contrast across the fade.
    /// The factor (mean 1) and its standard deviation. (1, 0) for the kinds without one.
    pub fn fine_texture(&self, x: f32, z: f32, foot: f32) -> (f32, f32) {
        let s = self.numbers[0].clamp(0.05, 2.0);
        let octaves: &[(f32, f32)] = match self.kind {
            FloorKind::Grass => &[(1.6, 0.2), (0.45, 0.15), (0.13, 0.12)],
            FloorKind::Rock => &[(2.5, 0.2), (9.0, 0.14), (5.0, 0.1)],
            _ => &[],
        };
        let scale = if self.kind == FloorKind::Rock { s } else { 1.0 };
        let (mut f, mut var) = (1.0f32, 0.0f32);
        for (k, &(wavelength, amplitude)) in octaves.iter().enumerate() {
            let l = wavelength * scale;
            // (the GPU's lod with four samples a texel: whole over two footprints, gone under one)
            let keep = if foot > 0.0 { smooth(1.0, 2.0, l / foot) } else { 1.0 };
            if keep > 0.0 {
                let seed = self.seed.wrapping_mul(0x27d4_eb2d) ^ (0x7e57_0000 + k as u32);
                // (value noise about its mean, scaled to the gradient noise's spread the GPU draws with)
                let n = 2.0 * (cell_noise(x / l, z / l, seed) - 0.5) * 1.6;
                f += keep * amplitude * n;
                var += (keep * amplitude * 0.42) * (keep * amplitude * 0.42);
            }
        }
        (f.max(0.0), var.sqrt())
    }

    /// How much of the distant map shows at ground distance `r` (§2, §3.9): none within the near reach R, where the
    /// near relief carries the ground's own detail, all of it from 2R, fading in over the fade zone between.
    fn fade_in(&self, r: f32) -> f32 {
        smooth(self.reach, 2.0 * self.reach, r)
    }

    /// The gusts' factor on the Lake's ripples at ground point (x, z) (GUST_CELLS_M; 1 for the skyline's sea on the other
    /// kinds): two octaves of value noise in a frame turned to the ripples' seeded wind (`ripple_waves`), drawn out
    /// along it, each band-limited to the footprint as it lies in the lanes' frame (`foot` along the look, `side`
    /// across it: a lane along the look stays where one across it is long gone); past the footprint the factor's
    /// mean square, 1 (the slopes' variance it scales holds). In a shore's lee it falls to GUST_LEE (`lee`).
    fn gust(&self, x: f32, z: f32, foot: f32, side: f32) -> f32 {
        let Some(frame) = self.gusts.as_ref().filter(|_| self.vary) else {
            return 1.0;
        };
        let [wx, wz] = frame.wind;
        let r = (x * x + z * z).sqrt();
        let (vx, vz) = if r > 0.0 { (x / r, z / r) } else { (0.0, 1.0) };
        // the footprint's reach in the lanes' cells, along the wind and across it
        let (va, vc) = (vx * wx + vz * wz, vz * wx - vx * wz);
        let along = ((va * foot) * (va * foot) + (vc * side) * (vc * side)).sqrt() / GUST_CELLS_M[0];
        let across = ((vc * foot) * (vc * foot) + (va * side) * (va * side)).sqrt() / GUST_CELLS_M[1];
        let cells = along.max(across);
        let keep = |scale: f32| if cells > 0.0 { smooth(GUST_GONE, GUST_FULL, scale / cells) } else { 1.0 };
        let (k1, k2) = (keep(1.0), keep(0.4));
        let lee = self.lee(x, z, frame);
        if !(k1 > 0.0) {
            return lee;
        }
        let (u, v) = (x * wx + z * wz, z * wx - x * wz);
        let seed = self.seed.wrapping_mul(0x2545_f491);
        let n1 = cell_noise(u / GUST_CELLS_M[0], v / GUST_CELLS_M[1], seed ^ 0x6a51_0000);
        let n2 = cell_noise(u / (0.4 * GUST_CELLS_M[0]) + 5.3, v / (0.4 * GUST_CELLS_M[1]) + 1.7, seed ^ 0x6a52_0000);
        let n = 0.5 + 0.7 * (n1 - 0.5) + 0.3 * (n2 - 0.5) * k2;
        let g = GUST_SCALE * (0.35 + 1.1 * smooth(0.2, 0.8, n));
        (1.0 + (g * g - 1.0) * k1).max(0.0).sqrt() * lee
    }

    /// The Lake's lee at ground point (x, z) for its gusts' wind (`frame`): GUST_LEE where the shore up-wind (the far
    /// shore at Far shore, without the skyline; the shore's sector behind the viewer) is within GUST_LEE_M.0, rising
    /// to 1 by GUST_LEE_M.1 of open water up-wind. The wind wraps round the point of land under the viewer's feet, so the
    /// sector shelters the water only as much as the wind crosses its edge GUST_LEE_M.1 or more from the point (none at
    /// the point: the lee has no edge along the line the wind passes the point on).
    /// A point inside the sector is its land, or the water of a bay the GPU's meander cuts into it within 2R (`wig` in
    /// lake.rs: up to about 1.8 m in from the straight edge, which `sample_with` gives a mirror too): it takes the lee of
    /// the open water just outside the nearer edge, so the shelter runs on across the edge's line. A bay lies in the
    /// land's lee where the wind blows off the land there and open to it where the wind blows in, as the water beside it.
    fn lee(&self, x: f32, z: f32, frame: &GustFrame) -> f32 {
        let [wx, wz] = frame.wind;
        let (mut x, mut z) = (x, z);
        if let Some(edges) = &frame.edges {
            let inside = edges.map(|[_, _, nx, nz]| x * nx + z * nz);
            if inside[0] >= 0.0 && inside[1] >= 0.0 {
                let k = if inside[0] <= inside[1] { 0 } else { 1 };
                let out = inside[k] + LEE_EDGE_OUT_M;
                (x, z) = (x - out * edges[k][2], z - out * edges[k][3]);
            }
        }
        let open = |fetch: f32| smooth(GUST_LEE_M.0, GUST_LEE_M.1, fetch);
        let mut shelter = 0.0f32;
        let pw = x * wx + z * wz;
        let r2 = x * x + z * z;
        if !self.skyline {
            let f = self.numbers[0];
            let q = pw * pw - r2 + f * f;
            if q >= 0.0 && r2 < f * f {
                shelter = shelter.max(1.0 - open(pw + q.sqrt()));
            }
        }
        // the sector's two edges: rays from the eye's foot, Shore x 90 degrees either side of straight behind
        if let Some(edges) = &frame.edges {
            for &[bx, bz, _, _] in edges {
                // where the wind up-wind of p crosses the edge: p - s w = t b, s up-wind of p, t out from the point
                let det = wx * bz - wz * bx;
                if det.abs() > 1.0e-6 {
                    let s = (x * bz - z * bx) / det;
                    let t = (wx * z - wz * x) / det;
                    if s >= 0.0 && t >= 0.0 {
                        shelter = shelter.max((1.0 - open(s)) * smooth(0.0, GUST_LEE_M.1, t));
                    }
                }
            }
        }
        1.0 - (1.0 - GUST_LEE) * shelter
    }

    /// The water's normal at ground point (x, z) (§3.8): the seeded wind waves of Ripples' slope, their crests bent, each
    /// band-limited to the texel's footprint along its own direction (`foot` along the look, `side` across it: a wave
    /// running across the look stays while one running along it is long gone, so far water keeps its horizontal
    /// streaks); straight up at Ripples 0 and where every wave is finer than the texel. With it the variance (per axis)
    /// of the slopes the normal leaves out, which the glitter spreads its lobe by: the waves the band limit took and how
    /// much the kept ones turn within the footprint, so the sun's glitter follows the ripples the texel shows and never
    /// sparkles from texel to texel.
    fn ripple_normal(&self, x: f32, z: f32, foot: f32, side: f32) -> (Vec3f, f32) {
        let up = vec3f(0.0, 1.0, 0.0);
        let amount = self.ripples();
        if !(amount > 0.0) || !self.vary {
            return (up, 0.0);
        }
        let bent = 1.0 + 0.5 * (RIPPLE_BEND_RATE * RIPPLE_BEND) * (RIPPLE_BEND_RATE * RIPPLE_BEND);
        let quarter = 0.25 * (amount * RIPPLE_SLOPE) * (amount * RIPPLE_SLOPE) * bent;
        let mut left = 0.0f32;
        let r = (x * x + z * z).sqrt();
        let (vx, vz) = if r > 0.0 { (x / r, z / r) } else { (0.0, 1.0) };
        let (mut gx, mut gz) = (0.0f32, 0.0f32);
        for k in 0..RIPPLE_WAVES {
            let [kx, kz, wavenumber, phase, bend] = self.waves[k];
            // the footprint along the wave's own direction
            let (a, c) = (kx * vx + kz * vz, kx * vz - kz * vx);
            let f = ((a * foot) * (a * foot) + (c * side) * (c * side)).sqrt();
            let weight = if f > 0.0 { smooth(RIPPLE_GONE, RIPPLE_FULL, RIPPLE_WAVELENGTHS_M[k] / f) } else { 1.0 };
            // (what the band limit took, and the kept share's turn over the footprint: wavenumber x footprint radians)
            let turn = wavenumber * f;
            left += quarter * ((1.0 - weight * weight) + weight * weight * (turn * turn).min(2.0));
            if weight > 0.0 {
                // its crests bent along their length: the phase shifted by a slow wave across it
                let across = (z * kx - x * kz) * wavenumber * RIPPLE_BEND_RATE + bend;
                let along = (x * kx + z * kz) * wavenumber + phase + RIPPLE_BEND * across.sin();
                let slope = weight * amount * RIPPLE_SLOPE * along.cos();
                let tilt = RIPPLE_BEND * RIPPLE_BEND_RATE * across.cos();
                gx += slope * (kx - tilt * kz);
                gz += slope * (kz + tilt * kx);
            }
        }
        (vec3f(-gx, 1.0, -gz).normalize(), left)
    }
}

// ---- plan hdri-8 T2: the planes the GPU renders, the floor's light, the composition --------------------------------

/// Bytes a packed plane texel takes (§4.2), as makepad-floor packs it:
///
/// | bytes | value | encoding |
/// |---|---|---|
/// | 0..3 | albedo x AO, rgb | 8-bit sRGB-encoded |
/// | 3 | the key light's term (0..1) | 8-bit linear |
/// | 4 | hollow | 8-bit linear |
/// | 5 | water share | 8-bit linear |
/// | 6 | ice share | 8-bit linear |
/// | 7 | roughness | 8-bit linear |
/// | 8 | sparkle | 8-bit linear |
/// | 9 | front cover | 8-bit linear |
/// | 10..12 | normal x | 16-bit snorm, little-endian |
/// | 12..14 | normal z | 16-bit snorm, little-endian |
/// | 14..16 | distance (m) | IEEE half, little-endian |
///
/// The normal's y is implied (facing up). The front cover is the share of a thing standing on the ground (a stadium's
/// boards, goals and corner flags) that the ground's own cover hides at its foot: the mown turf's blades before it
/// (makepad-floor's `TurfFeet`); 0 on every other floor.
pub const FLOOR_TEXEL_BYTES: usize = 16;

/// One plane texel, unpacked (§4.2: every value the mean of the texel's samples).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FloorTexel {
    /// Albedo x ambient occlusion, linear RGB (tint and the weather's snow in).
    pub albedo: [f32; 3],
    /// The key light's term: the mean of max(0, n.l) x its shadow, plus grass's transmission, 0..1.
    pub key: f32,
    /// How far the texel lies below its neighbourhood, 0..1 (the puddles' threshold is applied to it on the CPU).
    pub hollow: f32,
    pub water: f32,
    pub ice: f32,
    pub roughness: f32,
    pub sparkle: f32,
    /// The share of a thing standing on the ground there that the ground's cover hides at its foot (the table's front
    /// cover), 0..1.
    pub front: f32,
    /// The surface's normal, unit, y up.
    pub normal: [f32; 3],
    /// The distance to what the texel shows, metres.
    pub dist: f32,
}

/// The 8-bit sRGB code's linear values, built once.
fn srgb_table() -> &'static [f32; 256] {
    static TABLE: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        std::array::from_fn(|i| {
            let x = i as f32 / 255.0;
            if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
        })
    })
}

/// 0..1 to a byte (NaN and below 0 to 0).
fn unorm8(x: f32) -> u8 {
    if x > 0.0 { (x.min(1.0) * 255.0 + 0.5) as u8 } else { 0 }
}

/// -1..1 to a 16-bit snorm (NaN to 0).
fn snorm16(x: f32) -> i16 {
    if x.is_nan() { 0 } else { (x.clamp(-1.0, 1.0) * 32767.0).round() as i16 }
}

/// An IEEE half's value, subnormals included.
pub fn f16_to_f32(h: u16) -> f32 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let (e, m) = ((h >> 10) & 0x1f, (h & 0x3ff) as u32);
    match e {
        0 => sign * m as f32 * (1.0 / 16_777_216.0),
        31 => if m == 0 { sign * f32::INFINITY } else { f32::NAN },
        _ => f32::from_bits(((h as u32 & 0x8000) << 16) | ((e as u32 + 112) << 23) | (m << 13)),
    }
}

/// The nearest IEEE half to `x` (ties to even); past the largest half, infinity; NaN stays NaN.
pub fn f32_to_f16(x: f32) -> u16 {
    let bits = x.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let a = x.abs();
    if a.is_nan() {
        return 0x7e00;
    }
    if a >= 65520.0 {
        return sign | 0x7c00;
    }
    if a < 6.103_515_6e-5 {
        return sign | (a * 16_777_216.0).round_ties_even() as u16;
    }
    let e = ((bits >> 23) & 0xff) as i32 - 112;
    let m = bits & 0x7f_ffff;
    let mut h = ((e as u32) << 10) | (m >> 13);
    let rest = m & 0x1fff;
    if rest > 0x1000 || (rest == 0x1000 && h & 1 == 1) {
        h += 1;
    }
    sign | h as u16
}

impl FloorTexel {
    /// The texel packed (FLOOR_TEXEL_BYTES' table): values out of range are held into it, NaN is 0, a distance that is
    /// not finite or not above 0 is 0.
    pub fn pack(&self) -> [u8; FLOOR_TEXEL_BYTES] {
        let mut o = [0u8; FLOOR_TEXEL_BYTES];
        for i in 0..3 {
            let x = self.albedo[i];
            o[i] = unorm8(if x <= 0.003_130_8 { 12.92 * x } else { 1.055 * x.min(1.0).powf(1.0 / 2.4) - 0.055 });
        }
        for (k, x) in [self.key, self.hollow, self.water, self.ice, self.roughness, self.sparkle, self.front].into_iter().enumerate() {
            o[3 + k] = unorm8(x);
        }
        o[10..12].copy_from_slice(&snorm16(self.normal[0]).to_le_bytes());
        o[12..14].copy_from_slice(&snorm16(self.normal[2]).to_le_bytes());
        let d = if self.dist.is_finite() && self.dist > 0.0 { f32_to_f16(self.dist) } else { 0 };
        o[14..16].copy_from_slice(&d.to_le_bytes());
        o
    }

    /// A packed texel's values; always finite (an infinite or NaN distance is 0, a normal past the unit disc is level).
    pub fn unpack(b: &[u8; FLOOR_TEXEL_BYTES]) -> FloorTexel {
        let s = srgb_table();
        let u = |i: usize| b[i] as f32 * (1.0 / 255.0);
        let sn = |i: usize| (i16::from_le_bytes([b[i], b[i + 1]]) as f32 * (1.0 / 32767.0)).clamp(-1.0, 1.0);
        let (nx, nz) = (sn(10), sn(12));
        let dist = f16_to_f32(u16::from_le_bytes([b[14], b[15]]));
        FloorTexel {
            albedo: [s[b[0] as usize], s[b[1] as usize], s[b[2] as usize]],
            key: u(3),
            hollow: u(4),
            water: u(5),
            ice: u(6),
            roughness: u(7),
            sparkle: u(8),
            front: u(9),
            normal: unit_normal(nx, nz),
            dist: if dist.is_finite() && dist > 0.0 { dist } else { 0.0 },
        }
    }
}

/// The unit normal whose x and z are `nx` and `nz`, y up; level where they leave no room for y.
fn unit_normal(nx: f32, nz: f32) -> [f32; 3] {
    let yy = 1.0 - nx * nx - nz * nz;
    if yy > 0.0 {
        [nx, yy.sqrt(), nz]
    } else {
        let l = (nx * nx + nz * nz).sqrt();
        if l > 0.0 { [nx / l, 0.0, nz / l] } else { [0.0, 1.0, 0.0] }
    }
}

/// The planes (§4.2): plain data, like `SkylineBand`. `w` columns over the whole turn in the map's own frame (column x
/// centred at azimuth ((x + 0.5) / w - 0.5) x 360 degrees, a bake's own columns), `h` rows of 360 / w degrees from
/// `top_deg` (the top row's top edge, on a bake's row grid) down, the last ending at nadir; each texel packed
/// (FLOOR_TEXEL_BYTES' table). Never wider than FLOOR_PLANES_MAX_WIDTH (Q9): wider bakes read them bilinearly.
#[derive(Clone, Debug, PartialEq)]
pub struct FloorPlanes {
    w: usize,
    h: usize,
    top_deg: f32,
    eye_m: f32,
    texels: Vec<[u8; FLOOR_TEXEL_BYTES]>,
    /// The near reach they were rendered with (metres; the quality's: a held ask's is half the floor's), 0 when the
    /// host did not say (the floor's own is then taken): where the far model takes over (`FloorMatch`).
    reach: f32,
    /// Whether the hollow lane holds each texel's share of the open sky instead (`with_sky_share`): the albedo is then
    /// the ground's own, unshaded, and the key term carries every term of the key's light, so only the sky's light is
    /// taken by that share. False for every kind but a Mountain drawn as baked ranges.
    sky_share: bool,
}

/// The widest planes (Q9).
pub const FLOOR_PLANES_MAX_WIDTH: usize = 4096;

/// The highest the planes' top edge may stand, degrees over the horizon: the Moon's hills (`MOON_HILLS_TOP_DEG`) with
/// room to spare.
pub const FLOOR_PLANES_TOP_MAX_DEG: f32 = 30.0;

/// How far over the horizon the Moon's planes reach, degrees: its hills never stand higher (the GPU's march gives up
/// on a ray over 0.23 of a rise a run, 12.95 degrees).
pub const MOON_HILLS_TOP_DEG: f32 = 13.0;

impl FloorPlanes {
    /// The handoff, made safe: `w` at least 2, `h` at least 1, the texels cut or padded (with zeros: black, level,
    /// dry) to w x h, `top_deg` held to -90..=FLOOR_PLANES_TOP_MAX_DEG (0 where it is not finite: only a kind whose
    /// planes rise over the horizon, the Moon's hills, has its top above 0), an eye that is not finite or not above 0
    /// read as 0.
    pub fn new(w: usize, h: usize, top_deg: f32, eye_m: f32, mut texels: Vec<[u8; FLOOR_TEXEL_BYTES]>) -> FloorPlanes {
        let (w, h) = (w.max(2), h.max(1));
        texels.resize(w * h, [0; FLOOR_TEXEL_BYTES]);
        let top_deg = if top_deg.is_finite() { top_deg.clamp(-90.0, FLOOR_PLANES_TOP_MAX_DEG) } else { 0.0 };
        let eye_m = if eye_m.is_finite() && eye_m > 0.0 { eye_m } else { 0.0 };
        FloorPlanes { w, h, top_deg, eye_m, texels, reach: 0.0, sky_share: false }
    }

    /// These planes, rendered with the near reach `reach_m` (the ask's, the quality's share in): where they hand over
    /// to the far model. Not finite or not above 0: unknown.
    pub fn with_reach(mut self, reach_m: f32) -> FloorPlanes {
        self.reach = if reach_m.is_finite() && reach_m > 0.0 { reach_m } else { 0.0 };
        self
    }

    /// The near reach they were rendered with (metres), 0 when unknown.
    pub fn reach(&self) -> f32 {
        self.reach
    }

    /// These planes, their hollow lane each texel's share of the open sky (a Mountain drawn as baked ranges, whose
    /// albedo is unshaded and whose key term carries every term of the key's light): `Env` lights them so.
    pub fn with_sky_share(mut self) -> FloorPlanes {
        self.sky_share = true;
        self
    }

    /// Whether the hollow lane holds the sky's share (`with_sky_share`).
    pub fn sky_share(&self) -> bool {
        self.sky_share
    }

    /// Planes made on the CPU (tests; a host's synthetic planes): `texel(d)` at each texel's centre direction (map
    /// frame).
    pub fn from_fn(w: usize, h: usize, top_deg: f32, eye_m: f32, texel: impl Fn(Vec3f) -> FloorTexel) -> FloorPlanes {
        let (w, h) = (w.max(2), h.max(1));
        let row = 360.0 / w as f32;
        let mut texels = Vec::with_capacity(w * h);
        for y in 0..h {
            let el = top_deg - (y as f32 + 0.5) * row;
            for x in 0..w {
                let az = ((x as f32 + 0.5) / w as f32 - 0.5) * 360.0;
                texels.push(texel(super::dir_from_az_el(az, el.max(-90.0))).pack());
            }
        }
        FloorPlanes::new(w, h, top_deg, eye_m, texels)
    }

    /// The rows of planes `w` wide that reach from nadir up past `depression_deg`: (h, top_deg), the top edge on a
    /// bake's row grid (edges at 90 - k 360 / w degrees).
    pub fn rows_for(w: usize, depression_deg: f32) -> (usize, f32) {
        let w = w.max(2);
        let d = 360.0 / w as f64;
        let k = ((90.0 + (depression_deg as f64).clamp(0.0, 90.0)) / d).floor() as usize;
        let k = k.min(w / 2 - 1);
        (w / 2 - k, (90.0 - k as f64 * d) as f32)
    }

    pub fn width(&self) -> usize {
        self.w
    }

    pub fn height(&self) -> usize {
        self.h
    }

    pub fn top_deg(&self) -> f32 {
        self.top_deg
    }

    pub fn eye_m(&self) -> f32 {
        self.eye_m
    }

    /// The bytes the planes hold.
    pub fn bytes(&self) -> usize {
        self.texels.len() * FLOOR_TEXEL_BYTES
    }

    /// Texel (x, y), unpacked (x wraps, y is held to the rows).
    pub fn texel(&self, x: usize, y: usize) -> FloorTexel {
        FloorTexel::unpack(&self.texels[y.min(self.h - 1) * self.w + x % self.w])
    }

    /// The planes along `d` (unit, map frame), read bilinearly between texel centres (a bake at the planes' width
    /// reads each texel at its centre), and the share of the lookup they hold: 1 from two rows under their top edge
    /// down, fading to 0 at the top edge, so they hand over to the far model without a seam. None above their top.
    pub fn sample(&self, d: Vec3f) -> Option<(FloorTexel, f32)> {
        let el = d.y.clamp(-1.0, 1.0).asin().to_degrees();
        let row = 360.0 / self.w as f32;
        let fy = (self.top_deg - el) / row - 0.5;
        if !(fy > -0.5) {
            return None;
        }
        let share = smooth(-0.5, 1.5, fy);
        let u = 0.5 + d.x.atan2(-d.z) * (1.0 / std::f32::consts::TAU);
        let fx = u * self.w as f32 - 0.5;
        let fy = fy.clamp(0.0, (self.h - 1) as f32);
        // within a thousandth of a texel of a centre (a bake at the planes' own width) the texel itself: one unpack, not
        // four
        let snap = |f: f32| {
            let r = f.round();
            if (f - r).abs() < 1.0e-3 { r } else { f }
        };
        let (fx, fy) = (snap(fx), snap(fy));
        let (x0, tx) = (fx.floor(), fx - fx.floor());
        let (y0, ty) = (fy.floor(), fy - fy.floor());
        let x0 = (x0 as i64).rem_euclid(self.w as i64) as usize;
        let y0 = y0 as usize;
        let (x1, y1) = ((x0 + 1) % self.w, (y0 + 1).min(self.h - 1));
        let t = if tx == 0.0 && ty == 0.0 {
            self.texel(x0, y0)
        } else {
            // (planes that rise over the horizon hold their albedo premultiplied by the share of a texel's samples that
            // met the ground, their sparkle, and the key, the normal and the distance as the means over those alone: the
            // latter are weighed by that share too, so halfway across a hill's outline the light is half the hill's,
            // not a quarter, and no dark rim runs round it)
            let mut acc = Bilinear { covered: self.top_deg > 0.0, ..Bilinear::default() };
            for (x, y, weight) in [(x0, y0, (1.0 - tx) * (1.0 - ty)), (x1, y0, tx * (1.0 - ty)), (x0, y1, (1.0 - tx) * ty), (x1, y1, tx * ty)] {
                if weight > 0.0 {
                    acc.add(&self.texel(x, y), weight);
                }
            }
            acc.texel()
        };
        Some((t, share))
    }
}

impl FloorPlanes {
    /// The distance of the ground the planes show along `d` (unit, map frame), and the share of the lookup they hold
    /// there; None above their top and where no texel round it has a distance. Read as `sample` reads (a bake at the
    /// planes' width takes the texel itself), blended over the four texels that have a distance, except where the
    /// ground breaks off between them (a dune's brow before the far dunes): there a blend is a point in the air past
    /// the brow, so the nearest is taken, the ground the texel shows. The four break off where the farthest is more
    /// than half as far again past the nearest as level ground would put the next row.
    pub fn ground_dist(&self, d: Vec3f) -> Option<(f32, f32)> {
        let (four, share, breaks) = self.four_dists(d)?;
        let (mut near, mut sum, mut weight) = (f32::INFINITY, 0.0f32, 0.0f32);
        for (dist, w) in four.into_iter().flatten() {
            near = near.min(dist);
            sum += dist * w;
            weight += w;
        }
        Some((if breaks { near } else { sum / weight }, share))
    }

    /// What a look through them reads of them besides the floor's settings they were rendered from: their size, their
    /// top's elevation, the eye and the near reach (`MeshLight::looks_key`).
    pub(crate) fn looks_key(&self) -> [u32; 5] {
        [self.w as u32, self.h as u32, self.top_deg.to_bits(), self.eye_m.to_bits(), self.reach.to_bits()]
    }

    /// How much of a look along `d` (unit, map frame) the ground the planes show hides of a thing `t` along it (0 to
    /// 1), the planes' distance taken over level ground's (`flat`) by the share of the lookup they hold; None where
    /// `ground_dist` has none. Where the four texels round the look hold one surface the ground hides all of it or
    /// none, by their blended distance (`ground_dist`); where the ground breaks off between them (a dune's brow before
    /// the far dunes) each texel hides by its own distance and the four are blended by where the look falls among
    /// them, so a brow's line over a thing behind it runs smooth through the texels instead of stepping from texel to
    /// texel.
    pub fn ground_hides(&self, d: Vec3f, t: f32, flat: f32) -> Option<f32> {
        let (four, share, breaks) = self.four_dists(d)?;
        if !(share > 0.0) {
            return None;
        }
        let nearer = |dist: f32| if flat + (dist - flat) * share < t { 1.0 } else { 0.0 };
        let (mut sum, mut hid, mut weight) = (0.0f32, 0.0f32, 0.0f32);
        for (dist, w) in four.into_iter().flatten() {
            sum += dist * w;
            hid += nearer(dist) * w;
            weight += w;
        }
        Some(if breaks { hid / weight } else { nearer(sum / weight) })
    }

    /// The distances of the four texels round `d` that have one, with their bilinear weights (as `sample` reads: a
    /// bake at the planes' width takes the texel itself), the share of the lookup the planes hold, and whether the
    /// ground breaks off between them (`ground_dist`); None above their top and where none has a distance.
    fn four_dists(&self, d: Vec3f) -> Option<([Option<(f32, f32)>; 4], f32, bool)> {
        let el = d.y.clamp(-1.0, 1.0).asin().to_degrees();
        let row = 360.0 / self.w as f32;
        let fy = (self.top_deg - el) / row - 0.5;
        if !(fy > -0.5) {
            return None;
        }
        let share = smooth(-0.5, 1.5, fy);
        let fx = (0.5 + d.x.atan2(-d.z) * (1.0 / std::f32::consts::TAU)) * self.w as f32 - 0.5;
        let fy = fy.clamp(0.0, (self.h - 1) as f32);
        let snap = |f: f32| {
            let r = f.round();
            if (f - r).abs() < 1.0e-3 { r } else { f }
        };
        let (fx, fy) = (snap(fx), snap(fy));
        let (tx, ty) = (fx - fx.floor(), fy - fy.floor());
        let x0 = (fx.floor() as i64).rem_euclid(self.w as i64) as usize;
        let y0 = fy.floor() as usize;
        let (x1, y1) = ((x0 + 1) % self.w, (y0 + 1).min(self.h - 1));
        let (mut near, mut far, mut weight) = (f32::INFINITY, 0.0f32, 0.0f32);
        let mut four = [None; 4];
        for (k, (x, y, w)) in [(x0, y0, (1.0 - tx) * (1.0 - ty)), (x1, y0, tx * (1.0 - ty)), (x0, y1, (1.0 - tx) * ty), (x1, y1, tx * ty)].into_iter().enumerate() {
            if w <= 0.0 {
                continue;
            }
            let t = self.texel(x, y);
            if t.dist > 0.0 {
                near = near.min(t.dist);
                far = far.max(t.dist);
                weight += w;
                four[k] = Some((t.dist, w));
            }
        }
        if !(weight > 0.0) {
            return None;
        }
        // level ground's next row is farther by the ratio of the rows' depressions' sines
        let dip = |y: usize| (((y as f32 + 0.5) * row - self.top_deg).max(1.0e-3)).to_radians().sin();
        let ratio = (dip(y1) / dip(y0)).max(1.0);
        let breaks = far > near * (1.0 + 1.5 * (ratio - 1.0)) + 0.05;
        Some((four, share, breaks))
    }
}

/// The weighted sum of a few texels (`FloorPlanes::sample`'s four), its normal made unit once at the end. `covered`:
/// the key, the normal and the distance weighed by each texel's sparkle too (planes over the horizon, whose sparkle is
/// the share of the texel that met the ground), the key and the distance divided by those weights' sum.
#[derive(Default)]
struct Bilinear {
    v: [f32; 14],
    covered: bool,
    met: f32,
}

impl Bilinear {
    fn add(&mut self, t: &FloorTexel, w: f32) {
        let x = [t.albedo[0], t.albedo[1], t.albedo[2], t.key, t.hollow, t.water, t.ice, t.roughness, t.sparkle, t.normal[0], t.normal[1], t.normal[2], t.dist, t.front];
        let wm = if self.covered { w * t.sparkle } else { w };
        self.met += wm;
        for (i, (a, x)) in self.v.iter_mut().zip(x).enumerate() {
            *a += x * if matches!(i, 3 | 9 | 10 | 11 | 12) { wm } else { w };
        }
    }

    fn texel(&self) -> FloorTexel {
        let v = &self.v;
        let len = (v[9] * v[9] + v[10] * v[10] + v[11] * v[11]).sqrt();
        let met = if self.covered && self.met > 0.0 { 1.0 / self.met } else { 1.0 };
        FloorTexel {
            albedo: [v[0], v[1], v[2]],
            key: v[3] * met,
            hollow: v[4],
            water: v[5],
            ice: v[6],
            roughness: v[7],
            sparkle: v[8],
            front: v[13],
            normal: if len > 0.0 { [v[9] / len, v[10] / len, v[11] / len] } else { [0.0, 1.0, 0.0] },
            dist: v[12] * met,
        }
    }
}

/// The GPU's integer hash (makepad-floor's `hu`), for `fade_start`: noise.rs's lowbias32, the same constants.
use crate::noise::hash_u32 as gpu_hash;

/// A periodic value noise round the turn (makepad-floor's `ring`): u 0..1, n knots, layer k; 0..1.
fn ring(u: f32, n: f32, k: u32, seed: u32) -> f32 {
    let f = u * n;
    let i = f.floor();
    let t = f - i;
    let s = t * t * (3.0 - 2.0 * t);
    let a = i - n * (i / n).floor();
    let b = (i + 1.0) - n * ((i + 1.0) / n).floor();
    let salt = k.wrapping_mul(1000).wrapping_add(seed.wrapping_mul(7919));
    let h = |c: f32| (gpu_hash((c as u32).wrapping_add(salt)) >> 8) as f32 * (1.0 / 16_777_216.0);
    h(a) + (h(b) - h(a)) * s
}

/// Where the planes' near share starts to fade along `d` (makepad-floor's `fade_start`): a share 0.6..1 of the near
/// reach wandering with the azimuth, seeded, so the hand-over is long and never a circle; it ends at twice the reach.
pub fn fade_start(d: Vec3f, seed: u32) -> f32 {
    let u = 0.5 + d.x.atan2(-d.z) * (1.0 / std::f32::consts::TAU);
    0.6 + 0.4 * (0.6 * ring(u, 7.0, 1, seed) + 0.4 * ring(u, 19.0, 2, seed))
}

/// Where the ground stands at (x, z) (metres east and south of the viewer), as its height in the viewer's frame (the eye
/// at 0): the foot of a thing standing there. The flat ground at -eye on the kinds the CPU takes as flat (Road, Grass,
/// Plaza, Lake, Mountain); on the kinds whose relief the planes raise under an eye lifted over its top (makepad-floor's
/// `eye`: the eye's height over the relief's highest point), that relief's ground: Sand's dunes there (`DuneTwin`, the
/// shader's own), Rock's gravel between its stones, Snow's mean surface; on a Beach its sand as the GPU draws it
/// (`BeachShore::height`: the beach falling to the water, the berm, the foredune behind the vegetation line).
pub fn ground_y_at(floor: &FloorParams, x: f32, z: f32) -> f32 {
    let numbers = floor.kind_numbers();
    let eye = floor.eye_m;
    match floor.kind() {
        FloorKind::Sand => DuneTwin::new(floor.seed, numbers[1], eye, floor.detail_m).ground_y(x, z),
        FloorKind::Rock => {
            // (makepad-floor rock.rs: `sz`, `top`, `gl`)
            let s = numbers[0].clamp(0.05, 2.0);
            let gravel = s * (0.04 + 0.1 * numbers[1].clamp(0.0, 1.0));
            gravel - eye - 0.62 * s
        }
        // (snow.rs: `top`, `mean_h`)
        FloorKind::Snow => 0.3 - eye - SNOW_RELIEF_M,
        FloorKind::Beach => BeachShore::new(floor).ground_y(x, z, eye),
        _ => -eye,
    }
}

/// [`ground_y_at`] of `floor` as a function of (x, z), what it reads of the floor made once (a dune field's twin)
/// rather than at each call: for what asks the ground's height at many points (a mesh scene's shadows and sky).
pub fn ground_y_fn(floor: &FloorParams) -> Arc<dyn Fn(f32, f32) -> f32 + Send + Sync> {
    if floor.kind() == FloorKind::Sand {
        let twin = DuneTwin::new(floor.seed, floor.kind_numbers()[1], floor.eye_m, floor.detail_m);
        return Arc::new(move |x, z| twin.ground_y(x, z));
    }
    if floor.kind() == FloorKind::Beach {
        let (shore, eye) = (BeachShore::new(floor), floor.eye_m);
        return Arc::new(move |x, z| shore.ground_y(x, z, eye));
    }
    let on = floor.clone();
    Arc::new(move |x, z| ground_y_at(&on, x, z))
}

/// What `ground_y_at` reads of `floor`, as text: things set on its ground stand where they stood while this is the
/// same (a Grass field's wind or a road's verge moves none of them).
pub fn ground_key(floor: &FloorParams) -> String {
    let numbers = floor.kind_numbers();
    let eye = floor.eye_m.to_bits();
    match floor.kind() {
        FloorKind::Sand => format!("sand|{}|{:x}|{eye:x}|{:x}", floor.seed, numbers[1].to_bits(), floor.detail_m.to_bits()),
        FloorKind::Rock => format!("rock|{:x}|{:x}|{eye:x}", numbers[0].to_bits(), numbers[1].to_bits()),
        FloorKind::Snow => format!("snow|{eye:x}"),
        // (what `BeachShore::new` and its height read: the seed's noise, the shore's way, the viewer's place up the beach
        // and the beach's width, and the eye, which holds the land's rise under it)
        FloorKind::Beach => format!("beach|{}|{:x}|{:x}|{:x}|{eye:x}", floor.seed, floor.beach_heading().to_bits(), floor.beach_water().to_bits(), floor.beach_width().to_bits()),
        _ => format!("flat|{eye:x}"),
    }
}

/// The GPU's dunes on the CPU (makepad-floor kinds/sand.rs `dunes` and `height` at a footprint of 0, and march.rs's
/// hashes and value noise they read, `hu`, `h3`, `cell`, `hb4`, `sk`, `fh`, `vn`, with render.rs's seed salt): crescent
/// brinks round hollows at jittered points, a crest under the viewer's feet, settling to their mean by the coarse reach.
/// The same arithmetic in f32, so a foot set on a dune stands where the planes draw its sand. A copy, not shared code:
/// it follows those files as they were at e5d4ef497 (2026-11-13), and a change to the dunes there is made here too.
pub struct DuneTwin {
    seed: u32,
    salt: [f32; 3],
    eye: f32,
    dune_h: f32,
    dune_l: f32,
    wind: [f32; 2],
    reach_c: f32,
}

/// The dunes' mean over their height (sand.rs `mean_n`) and Sand's coarse reach (the app's `coarse_reach_m`), metres.
const DUNE_MEAN_N: f32 = 0.38;
const DUNE_COARSE_REACH_M: f32 = 500.0;

impl DuneTwin {
    /// The dunes of seed `seed` at Dunes `dunes` (0..1), seen from `eye` metres over their crests with the near reach
    /// `reach_m` (a released ask's).
    pub fn new(seed: u32, dunes: f32, eye: f32, reach_m: f32) -> DuneTwin {
        let salt = |k: u32| {
            let mut x = seed.wrapping_mul(0x9e37_79b9) ^ k.wrapping_mul(0x85eb_ca6b);
            x ^= x >> 15;
            x = x.wrapping_mul(0x2c1b_3c6d);
            x ^= x >> 12;
            (x >> 8) as f32 / 16_777_216.0
        };
        let mut twin = DuneTwin { seed, salt: [salt(1), salt(2), salt(3)], eye, dune_h: 0.0, dune_l: 0.0, wind: [1.0, 0.0], reach_c: 0.0 };
        let d = dunes.clamp(0.0, 1.0);
        twin.dune_h = 40.0 * d * d;
        twin.dune_l = (7.5 * twin.dune_h).max(20.0) * (0.8 + 0.4 * twin.sk(2));
        let a = twin.sk(1) * 6.283_185_3;
        twin.wind = [a.cos(), a.sin()];
        twin.reach_c = DUNE_COARSE_REACH_M.max(2.0 * reach_m) * (eye + twin.dune_h - DUNE_MEAN_N * twin.dune_h) / eye.max(0.1);
        twin
    }

    fn h3(&self, a: u32, b: u32, c: u32) -> u32 {
        gpu_hash(a.wrapping_mul(2_654_435_761) ^ (b.wrapping_mul(2_246_822_507).wrapping_add(c.wrapping_mul(3_266_489_909)).wrapping_add((self.seed as f32 as u32).wrapping_mul(668_265_263))))
    }

    fn sk(&self, k: u32) -> f32 {
        (self.h3(77, 91, k) >> 8) as f32 / 16_777_216.0
    }

    fn cell(&self, cx: f32, cy: f32, k: u32) -> u32 {
        self.h3((cx as i32 as u32).wrapping_add(8192), (cy as i32 as u32).wrapping_add(8192), k)
    }

    /// The float hash of lattice point (ix, iy), layer k (march.rs `fh`).
    fn fh(&self, ix: f32, iy: f32, k: f32) -> f32 {
        let fract = |v: f32| v - v.floor();
        let mut p = [
            fract(ix * 0.1031 + self.salt[0] + k * 0.1379),
            fract(iy * 0.1031 + self.salt[1] + k * 0.2711),
            fract(ix * 0.1031 + self.salt[2] + k * 0.0917),
        ];
        let dot = p[0] * (p[1] + 33.33) + p[1] * (p[2] + 33.33) + p[2] * (p[0] + 33.33);
        p = [p[0] + dot, p[1] + dot, p[2] + dot];
        fract((p[0] + p[1]) * p[2])
    }

    /// Value noise 0..1 at (x, y) (cells of 1), layer k (march.rs `vn`).
    fn vn(&self, x: f32, y: f32, k: f32) -> f32 {
        let (ix, iy) = (x.floor(), y.floor());
        let (fx, fy) = (x - ix, y - iy);
        let q = |f: f32| f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
        let (ux, uy) = (q(fx), q(fy));
        let (a, b) = (self.fh(ix, iy, k), self.fh(ix + 1.0, iy, k));
        let (c, d) = (self.fh(ix, iy + 1.0, k), self.fh(ix + 1.0, iy + 1.0, k));
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
        mix(mix(a, b, ux), mix(c, d, ux), uy)
    }

    /// The dunes at (x, z), 0..1 of their height (sand.rs `dunes`, footprint 0).
    fn dunes(&self, x: f32, z: f32) -> f32 {
        let [wx, wy] = self.wind;
        let l = self.dune_l;
        let ly = 1.6 * l;
        let mut q = [x * wx + z * wy, x * -wy + z * wx];
        let qs = [q[0] / (1.4 * l), q[1] / (1.4 * ly)];
        q[0] += 0.3 * l * (2.0 * self.vn(qs[0], qs[1], 40.0) - 1.0);
        q[1] += 0.3 * ly * (2.0 * self.vn(qs[0] + 3.1, qs[1] + 7.7, 41.0) - 1.0);
        let hc = 0.55 + 0.35 * self.vn(x / (1.3 * ly), z / (1.3 * ly), 42.0);
        let ls = (hc * self.dune_h / (0.8 * 0.625)).max(0.05);
        let lst = (l - ls).max(0.5 * l);
        let (c0x, c0y) = ((q[0] / l).floor(), (q[1] / ly).floor());
        let mut d = 8.0f32;
        for j in 0..3 {
            for i in 0..4 {
                let (cx, cy) = (c0x + i as f32 - 2.0, c0y + j as f32 - 1.0);
                let h = self.cell(cx, cy, 43);
                let (jx, jy) = ((h & 255) as f32 * 0.003_921_569, ((h >> 8) & 255) as f32 * 0.003_921_569);
                let (vx, vy) = (q[0] - (cx + 0.15 + 0.7 * jx) * l, q[1] - (cy + 0.15 + 0.7 * jy) * ly);
                let ax = if vx < 0.0 { vx / ls } else { 1.3 * vx / (lst + 0.3 * vx) };
                d = d.min((ax * ax + (vy / ly) * (vy / ly)).sqrt());
            }
        }
        let t = (d - 0.2) / 0.8;
        let mut pr = t;
        if t < 0.08 {
            pr = 0.0;
            if t > -0.08 {
                pr = (t + 0.08) * (t + 0.08) / 0.32;
            }
        }
        if pr > 0.96 {
            pr = 0.96 + 0.14 * (1.0 - ((0.96 - pr) / 0.14).exp());
        }
        let mut h = hc * pr;
        let r = (x * x + z * z).sqrt();
        h = 1.0 + (h - 1.0) * smooth(3.0, 3.0 + 2.5 * self.dune_h, r);
        h + (DUNE_MEAN_N - h) * smooth(0.6 * self.reach_c, self.reach_c, r)
    }

    /// The sand's height at (x, z) in the viewer's frame (the eye at 0; the GPU's eye stands `eye` over the dunes'
    /// highest point).
    pub fn ground_y(&self, x: f32, z: f32) -> f32 {
        self.dune_h * self.dunes(x, z) - self.eye - self.dune_h
    }
}

/// The depression's sine over which a speckle cell `cell` radians across is SPECKLE_UPRIGHT times as tall as wide over
/// a canopy `canopy` (`FloorMatch::speckle_row`): where `cell s + canopy s^1.5` reaches that height (at most 1). By
/// Newton's steps on sqrt(s) from above (both terms rise with it, so they never overshoot the root).
fn upright_from(cell: f32, canopy: f32) -> f32 {
    let tall = SPECKLE_UPRIGHT * cell;
    let mut u = if canopy > 0.0 { (tall / canopy).cbrt().min(SPECKLE_UPRIGHT.sqrt()) } else { SPECKLE_UPRIGHT.sqrt() };
    for _ in 0..8 {
        let f = canopy * u * u * u + cell * u * u - tall;
        let g = 3.0 * canopy * u * u + 2.0 * cell * u;
        if !(g > 0.0) {
            break;
        }
        u -= f / g;
    }
    (u * u).min(1.0)
}

/// Azimuth bins of the far model's hand-over (`FloorMatch`): 64, 5.6 degrees each.
const MATCH_BINS: usize = 64;
/// The speckle's cells, in planes texels, and their weights: the fine texture the far model carries on with
/// (`FloorMatch::speckle`).
const SPECKLE_CELLS: [(f32, f32); 2] = [(1.0, 0.7), (2.5, 0.5)];
/// The standard deviation of the speckle's raw noise (the two octaves above about their mean): the contrast it
/// carries is the measured one over this.
const SPECKLE_SD: f32 = 0.115;
/// How much taller than wide a speckle cell is where the canopy's top shows that tall in the map (the GPU's 1 x 2.2 and
/// 2.5 x 5.5 texel cells).
const SPECKLE_UPRIGHT: f32 = 2.2;
/// The field beside a road: its canopy's tallest (m; road.rs `rs_canopy`'s 0.3, the GPU's `spk_row` there).
const ROAD_FIELD_STAND_M: f32 = 0.3;
/// The blades' canopy as the GPU draws it (grass.rs `bl_sig`): the tips' layer is the top 0.45 of the blades' length
/// (their heights spread over 0.55..1 of the tallest), and the blades' optical depth per metre of level travel rises
/// across it from none at the top to 4444 x 0.006 x 0.64 x (1 - 0.8 x 0.55) = 9.56 at its foot. A look sinking into
/// it at the depression's sine s meets optical depth 1 at sqrt(2 x 0.45 L s / 9.56) m under the top (L the blades'
/// length): the depth of the canopy the look sees, the height its strokes show in the map.
const CANOPY_TIPS: f32 = 0.45;
const CANOPY_DEPTH_PER_M: f32 = 9.56;

/// How the far model carries on where the planes hand over to it (the look pass's shared fade, plan hdri-8). The
/// near relief's own lit mean and texture differ from the far model's flat ground (a grass canopy's light depends
/// on the sun and the look; its texture is the blades'), so where the planes fade out (R..2R) and beyond, the far
/// ground takes, per azimuth bin, the ratio of the planes' lit ground to the far model's measured just inside R
/// (colour included), and a fine speckle of the planes' own texel contrast there, fading with distance. Measured
/// once when the planes are attached, from their texels and the map's light: bare lookups and maps without planes
/// are unchanged.
///
/// A road is two grounds, the asphalt and what lies beside it, and it bends: the ratio at the road's azimuths just
/// inside R is the asphalt's (and its paint's), which painted radially out to the horizon drew a straight road over
/// the bent far road. So where the far model
/// tells its own material apart (`material`: the road's share at a ground point), the asphalt takes one ratio over
/// the whole turn and the ground beside it the bins', each texel by its own share; a far point then takes the ratio
/// of what it is, wherever the road runs.
#[derive(Clone, Debug, PartialEq)]
pub struct FloorMatch {
    reach: f32,
    gain: Vec<Vec3f>,
    contrast: Vec<f32>,
    /// The second material's ratio over the whole turn (a road's asphalt), where the far model has one.
    second: Option<Vec3f>,
    /// A planes texel (radians): the speckle's scale.
    texel: f32,
    /// The canopy's visible depth over the eye's height per square root of the depression's sine (sqrt(2 x
    /// CANOPY_TIPS x L / CANOPY_DEPTH_PER_M) / eye, L `FloorModel::standing_m`; 0 for a ground that lies flat): a
    /// stroke is that times s^1.5 tall in the map (`speckle_row`).
    canopy: f32,
    /// Per speckle octave (SPECKLE_CELLS), the depression's sine over which its strokes are SPECKLE_UPRIGHT times as
    /// tall as wide (`speckle_row`).
    upright_from: [f32; 2],
    seed: u32,
}

impl FloorMatch {
    /// Measured over the planes' rows from 0.4 to 0.58 of the near reach `reach` (where the planes are wholly the
    /// near relief: their fade starts at 0.6 R at the earliest, `fade_start`): `near(d, texel)` is the planes' lit ground along d, `far(d)` the far model's. None when no
    /// texel lies in that band. `material(d)` is the far model's share of its second material at the ground point
    /// along d (a road's asphalt; None for a ground of one material), whose ratio is taken over the whole turn.
    pub fn measure(planes: &FloorPlanes, reach: f32, seed: u32, near: &dyn Fn(Vec3f, &FloorTexel) -> Vec3f, far: &dyn Fn(Vec3f) -> Vec3f, material: Option<&dyn Fn(Vec3f) -> f32>) -> Option<FloorMatch> {
        let eye = planes.eye_m();
        if !(reach > 0.0 && eye > 0.0) {
            return None;
        }
        let (w, h) = (planes.width(), planes.height());
        let row = 360.0 / w as f32;
        let (top, bottom) = ((eye / (0.58 * reach)).atan().to_degrees(), (eye / (0.4 * reach)).atan().to_degrees());
        let mut near_sum = vec![Vec3f::default(); MATCH_BINS];
        let mut far_sum = vec![Vec3f::default(); MATCH_BINS];
        let mut weight = vec![0.0f32; MATCH_BINS];
        let (mut near_second, mut far_second, mut weight_second) = (Vec3f::default(), Vec3f::default(), 0.0f32);
        let mut spread = vec![0.0f32; MATCH_BINS];
        let mut rows = vec![0.0f32; MATCH_BINS];
        for y in 0..h {
            let el = planes.top_deg() - (y as f32 + 0.5) * row;
            if -el < top || -el > bottom {
                continue;
            }
            // per bin within the row its mean and its spread (one depression: no trend with distance in it)
            let mut l1 = [0.0f32; MATCH_BINS];
            let mut l2 = [0.0f32; MATCH_BINS];
            let mut n = [0.0f32; MATCH_BINS];
            // (a bin's statistics need no more than about sixteen texels a row: wide planes are read in steps)
            for x in (0..w).step_by((w / 1024).max(1)) {
                let az = ((x as f32 + 0.5) / w as f32 - 0.5) * 360.0;
                let d = super::dir_from_az_el(az, el);
                let b = x * MATCH_BINS / w;
                let ln = near(d, &planes.texel(x, y));
                let lf = far(d);
                let m = material.map_or(0.0, |material| material(d).clamp(0.0, 1.0));
                near_sum[b] += ln * (1.0 - m);
                far_sum[b] += lf * (1.0 - m);
                weight[b] += 1.0 - m;
                near_second += ln * m;
                far_second += lf * m;
                weight_second += m;
                let l = crate::sky::luminance(ln);
                l1[b] += l;
                l2[b] += l * l;
                n[b] += 1.0;
            }
            for b in 0..MATCH_BINS {
                if n[b] > 0.0 && l1[b] > 0.0 {
                    let m = l1[b] / n[b];
                    spread[b] += (l2[b] / n[b] - m * m).max(0.0).sqrt() / m;
                    rows[b] += 1.0;
                }
            }
        }
        if !rows.iter().any(|&r| r > 0.0) {
            return None;
        }
        let ratio = |a: f32, b: f32| if b > 0.0 && a.is_finite() { (a / b).clamp(0.5, 2.0) } else { 1.0 };
        let ratio3 = |a: Vec3f, b: Vec3f| vec3f(ratio(a.x, b.x), ratio(a.y, b.y), ratio(a.z, b.z));
        // the ground beside the second material, over the whole turn: the bins the second material fills (fewer than
        // a texel's worth of the first in them) take it
        let whole = ratio3(near_sum.iter().fold(Vec3f::default(), |s, &v| s + v), far_sum.iter().fold(Vec3f::default(), |s, &v| s + v));
        let mut gain: Vec<Vec3f> = (0..MATCH_BINS).map(|b| if weight[b] >= 1.0 { ratio3(near_sum[b], far_sum[b]) } else { whole }).collect();
        let second = material.map(|_| if weight_second > 0.0 { ratio3(near_second, far_second) } else { whole });
        let mut contrast: Vec<f32> = (0..MATCH_BINS).map(|b| if rows[b] > 0.0 { (spread[b] / rows[b]).clamp(0.0, 0.3) } else { 0.0 }).collect();
        // smoothed round the turn (two passes of 1 2 1), so the bins never show as sectors
        for _ in 0..2 {
            let (g, c) = (gain.clone(), contrast.clone());
            for b in 0..MATCH_BINS {
                let (p, q) = ((b + MATCH_BINS - 1) % MATCH_BINS, (b + 1) % MATCH_BINS);
                gain[b] = (g[p] + g[b] * 2.0 + g[q]) * 0.25;
                contrast[b] = (c[p] + c[b] * 2.0 + c[q]) * 0.25;
            }
        }
        let texel = std::f32::consts::TAU / w as f32;
        Some(FloorMatch { reach, gain, contrast, second, texel, canopy: 0.0, upright_from: [1.0; 2], seed }.standing(0.0, eye))
    }

    /// The same hand-over over a ground under blades `stand_m` long (`FloorModel::standing_m`; 0: a ground that lies
    /// flat), seen from `eye_m` over it: its speckle's strokes are as tall as the canopy's top shows in the map.
    pub fn standing(mut self, stand_m: f32, eye_m: f32) -> FloorMatch {
        self.canopy = if eye_m > 0.0 && stand_m > 0.0 { (2.0 * CANOPY_TIPS * stand_m / CANOPY_DEPTH_PER_M).sqrt() / eye_m } else { 0.0 };
        for (k, &(cells, _)) in SPECKLE_CELLS.iter().enumerate() {
            self.upright_from[k] = upright_from(cells * self.texel, self.canopy);
        }
        self
    }

    /// The near reach it hands over at (metres).
    pub fn reach(&self) -> f32 {
        self.reach
    }

    /// The contrast measured at the hand-over along `d` (the bins' mean of the planes' texel spread over their mean).
    pub fn contrast_at(&self, d: Vec3f) -> f32 {
        let u = 0.5 + d.x.atan2(-d.z) * (1.0 / std::f32::consts::TAU);
        let b = ((u * MATCH_BINS as f32) as i64).rem_euclid(MATCH_BINS as i64) as usize;
        self.contrast[b]
    }

    /// What the far ground along `d` (r metres away on the ground) is multiplied by: the bins' gain, read linearly
    /// between their centres (the second material's over the whole turn by its share `material` at the point), times
    /// the speckle (`residual`: the share of the measured contrast the far model's own texture does not already
    /// carry); and how much of that applies, 0 until the planes' fade starts (`fade_start`) rising to 1 at 2R, the
    /// GPU's `near_rd`. `texel` is the lookup's (radians): the speckle fades where its cells are finer than it.
    pub fn at(&self, d: Vec3f, r: f32, texel: f32, residual: f32, material: f32) -> (Vec3f, f32) {
        let share = smooth(self.reach * fade_start(d, self.seed), 2.0 * self.reach, r);
        if !(share > 0.0) {
            return (Vec3f::all(1.0), 0.0);
        }
        let u = 0.5 + d.x.atan2(-d.z) * (1.0 / std::f32::consts::TAU);
        let f = u * MATCH_BINS as f32 - 0.5;
        let b0 = f.floor();
        let t = f - b0;
        let b0 = (b0 as i64).rem_euclid(MATCH_BINS as i64) as usize;
        let b1 = (b0 + 1) % MATCH_BINS;
        let mut gain = self.gain[b0] * (1.0 - t) + self.gain[b1] * t;
        if let Some(second) = self.second {
            let m = material.clamp(0.0, 1.0);
            gain = gain * (1.0 - m) + second * m;
        }
        let contrast = (self.contrast[b0] * (1.0 - t) + self.contrast[b1] * t) * residual * (self.reach / r.max(self.reach)).sqrt();
        (gain * (1.0 + contrast * self.speckle(d, texel)).max(0.0), share)
    }

    /// The far model's fine texture along `d`: two octaves of value noise in the map's own angles (cells of 1 and
    /// 2.5 planes texels across: the near relief's texture at the hand-over, the same at every bake width; their rows
    /// `speckle_row`), scaled to a standard deviation of about 1, each fading where a lookup `texel` radians wide is
    /// wider than its cells, and where its rows are shorter than the lookup at the spread of a mean over the rows it
    /// spans (`speckle_rows_kept`).
    fn speckle(&self, d: Vec3f, texel: f32) -> f32 {
        let az = d.x.atan2(-d.z);
        let el = d.y.clamp(-1.0, 1.0).asin();
        let mut s = 0.0;
        for (k, &(cells, weight)) in SPECKLE_CELLS.iter().enumerate() {
            let cell = cells * self.texel;
            let keep = if texel > 0.0 { smooth(1.0, 2.0, cell / texel) } else { 1.0 };
            if keep > 0.0 {
                let seed = self.seed.wrapping_mul(0x85eb_ca6b) ^ (0x5bec_0000 + k as u32);
                let rows = self.speckle_rows_kept(-d.y, cell, self.upright_from[k], texel);
                s += keep * rows * weight * (cell_noise(az / cell, self.speckle_row(el, -d.y, cell, self.upright_from[k]), seed) - 0.5);
            }
        }
        s * (1.0 / SPECKLE_SD)
    }

    /// How much of the speckle's spread a lookup `texel` radians tall keeps at the depression's sine `s` for cells
    /// `cell` radians across (upright over `s0`, `speckle_row`): where a row is shorter than the lookup (under s0 it is
    /// `cell s + canopy s^1.5` tall: for 1-texel cells 0.14 of an 8192 map's texel 170 m off a 1.7 m eye over a
    /// road's field, 0.011 at 1 km), the lookup is the mean over texel / height rows of independent noise, whose spread is sqrt(height / texel)
    /// of one row's; 1 where a row spans the lookup. A point lookup in one row at full spread drew every texel row from
    /// an unrelated noise row, a grain that changed with the bake's width.
    fn speckle_rows_kept(&self, s: f32, cell: f32, s0: f32, texel: f32) -> f32 {
        if !(texel > 0.0) || s >= s0 {
            return 1.0;
        }
        let s = s.max(0.0);
        let height = cell * s + self.canopy * s * s.sqrt();
        if height >= texel { 1.0 } else { (height / texel).sqrt() }
    }

    /// The speckle's row coordinate at elevation `el` (the depression's sine `s`) for cells `cell` radians across, upright
    /// over the sine `s0` (`upright_from`): a cell is as tall in the map as what it draws shows there, the ground's own
    /// depth of a cell as deep as it is wide (`cell s`) and the depth of the canopy the look sees under its top (its
    /// height over the distance, `canopy` s^1.5), never more than SPECKLE_UPRIGHT times its width (the blades' upright
    /// strokes near). Under s0 the rows run on at the integral of one over that height, 2/cell ln(sqrt(s) / (cell +
    /// canopy sqrt(s))), so a far stroke is no taller than the canopy shows. Cells 2.2 times as tall as wide at any
    /// distance were, 300 m off in an 8192 map, 0.6 m of ground wide and 220 m deep: streaks of ground running at the
    /// eye, the far field's upright stripes (a field photographed has none: its column share under the horizon stays
    /// under 1, the strokes' was 2 to 4.7).
    fn speckle_row(&self, el: f32, s: f32, cell: f32, s0: f32) -> f32 {
        let tall = SPECKLE_UPRIGHT * cell;
        if s >= s0 {
            return el / tall;
        }
        let rows = |s: f32| {
            let r = s.max(1.0e-30).sqrt();
            (r / (cell + self.canopy * r)).ln() * (2.0 / cell)
        };
        -s0.asin() / tall + rows(s0) - rows(s)
    }
}

/// The share of the level sky's light that the terrain hiding a texel's sky sends back onto it (planes with a sky's
/// share, `FloorLighting::day_shared`): the baked ranges' proof's (render21: 0.15 of the sky's irradiance, half of it
/// facing the texel).
pub const SKY_HIDDEN_BOUNCE: f32 = 0.075;

/// What the GPU's planes are lit for (`Env::floor_light`, the app's `FloorKey`): the key light's direction in the
/// map's own frame (the sun while any of its disc is up, else the moon once it is the key, `Env`'s key rule; None
/// without one: the planes' key term is then 0), and whether the weather snows and a lake freezes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FloorLight {
    pub key_dir: Option<[f32; 3]>,
    pub snow: bool,
    pub frozen: bool,
}

/// The map's light as the floor's planes are composed with it (`Env`'s, measured once in its first phase): the
/// atmosphere's sky on a level ground and its sun at normal incidence, the night's ground light and the moon's part of
/// it, which of the two is the key, and the sky as drawn as L1 moments (its integral and its first moment over the
/// upper hemisphere: M0 and M), from which a tilted face's sky light is worked out.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FloorLighting {
    pub sky: Vec3f,
    pub sun: Vec3f,
    pub sun_level: f32,
    pub sun_key: bool,
    pub night: Vec3f,
    pub moon: Vec3f,
    /// The moon's light at normal incidence when it is the key.
    pub moon_key: Option<Vec3f>,
    pub sh: [Vec3f; 4],
}

impl FloorLighting {
    /// The light of `sh` on a level face (L1: M0 / 4 + My / 2), per channel, and its inverse where it is above 0
    /// (0 where it is not: `tilt` is then 1).
    fn level(&self) -> (Vec3f, Vec3f) {
        let [m0, _, my, _] = self.sh;
        let up = m0 * 0.25 + my * 0.5;
        let inv = |u: f32| if u > 0.0 { 1.0 / u } else { 0.0 };
        (up, vec3f(inv(up.x), inv(up.y), inv(up.z)))
    }
}

impl FloorLighting {
    /// The sky's light on a face of normal `n` over a level face's, per channel: L1's irradiance M0 / 4 + M.n / 2 over
    /// its value straight up (exact for a uniform sky over the upper hemisphere). 1 for a level face, bit for bit; 1
    /// where the sky puts no light.
    pub fn tilt(&self, n: [f32; 3]) -> Vec3f {
        // a level face: 1, bit for bit
        if n == [0.0, 1.0, 0.0] {
            return Vec3f::all(1.0);
        }
        let [m0, mx, my, mz] = self.sh;
        let (up, inv) = self.level();
        let at = m0 * 0.25 + (mx * n[0] + my * n[1] + mz * n[2]) * 0.5;
        let r = |a: f32, u: f32, i: f32| if u > 0.0 { (a * i).max(0.0) } else { 1.0 };
        vec3f(r(at.x, up.x, inv.x), r(at.y, up.y, inv.y), r(at.z, up.z, inv.z))
    }

    /// The day's light on a texel (irradiance, before the albedo): the sky's, tilted, and the sun's by the planes' key
    /// term when the sun is the key (else on a level ground, as the flat ground took it).
    pub fn day(&self, n: [f32; 3], key: f32) -> Vec3f {
        let k = if self.sun_key { key } else { self.sun_level };
        self.sky * self.tilt(n) + self.sun * k
    }

    /// [`Self::day`] on a texel of planes whose hollow lane is the sky's share `share` (`FloorPlanes::sky_share`): the
    /// sky's light, tilted, on the share of the sky the texel sees, and on the rest the sky's light the terrain that
    /// hides it sends back (SKY_HIDDEN_BOUNCE of the level sky's); the key's by the key term, which carries its every
    /// term (the shadow, the local and the terrain's bounce).
    pub fn day_shared(&self, n: [f32; 3], key: f32, share: f32) -> Vec3f {
        let k = if self.sun_key { key } else { self.sun_level };
        let share = share.clamp(0.0, 1.0);
        self.sky * (self.tilt(n) * share + Vec3f::all(SKY_HIDDEN_BOUNCE * (1.0 - share))) + self.sun * k
    }

    /// The night's light on a texel (irradiance): its sky's, tilted, the moon's part by the planes' key term when the
    /// moon is the key.
    pub fn night(&self, n: [f32; 3], key: f32) -> Vec3f {
        match self.moon_key {
            Some(moon) => (self.night - self.moon) * self.tilt(n) + moon * key,
            None => self.night * self.tilt(n),
        }
    }

    /// The light a face of normal `n` takes from the ground round it (irradiance; day, night): the ground a level
    /// Lambertian plane of albedo `ground`, lit as level ground is (the sky and the sun on it, the night's light), so
    /// its radiance is ground x E / pi, which the face sees over the view factor (1 - n.y) / 2. `tilt`'s moments are
    /// the sky's upper hemisphere alone, so a tilted face took no light from the ground it faces: a slip face in the
    /// sun's shadow took the blue sky only. One bounce, exact for a level plane round the face; 0 for a level face.
    pub fn bounce(&self, n: [f32; 3], ground: Vec3f) -> (Vec3f, Vec3f) {
        let view = ((1.0 - n[1]) * 0.5).clamp(0.0, 1.0);
        if !(view > 0.0) {
            return (Vec3f::default(), Vec3f::default());
        }
        let g = ground * view;
        (g * (self.sky + self.sun * self.sun_level), g * self.night)
    }
}

/// The floor along one direction for the map (`Env::floor_at`): the far model there and, where the planes reach, their
/// texel and the share of the lookup they hold.
#[derive(Clone, Copy, Debug)]
pub struct FloorHere {
    pub far: FloorFar,
    pub near: Option<(FloorTexel, f32)>,
}

impl FloorHere {
    fn mixed(&self, far: f32, near: impl Fn(&FloorTexel) -> f32) -> f32 {
        match &self.near {
            Some((t, w)) => far + (near(t) - far) * *w,
            None => far,
        }
    }

    /// The share of the texel that is open water.
    pub fn water(&self) -> f32 {
        self.mixed(self.far.water, |t| t.water)
    }

    /// The share that is ice.
    pub fn ice(&self) -> f32 {
        self.mixed(self.far.ice, |t| t.ice)
    }

    /// How much of the atmosphere's blend into the horizon haze the ground keeps: the far model's, or over a valley
    /// the planes' distance (the Mountain's aerial perspective).
    pub fn keep(&self, kind: FloorKind) -> f32 {
        match kind {
            FloorKind::Mountain => self.mixed(self.far.keep, |t| if t.dist > 0.0 { (-t.dist / MOUNTAIN_HAZE_M).exp() } else { 1.0 }),
            _ => self.far.keep,
        }
    }

    /// How far the ground the texel shows lies, metres: the far model's, or the planes' own distance where they reach.
    /// A planes' texel at their distance's cap (PLANES_DIST_MAX_M) shows ground at least that far: the far model's
    /// ground beyond (a Mountain's valley floor 100 km out near the horizon) where that is farther.
    pub fn dist(&self) -> f32 {
        self.mixed(self.far.dist, |t| match t.dist {
            d if d >= PLANES_DIST_MAX_M => d.max(self.far.dist),
            d if d > 0.0 => d,
            _ => self.far.dist,
        })
    }
}

/// The share of a texel a wet ground puts under water by the floor's kind (plan hdri-8 §3, Q6), from `cover`, the
/// puddles' share where the ground's own hollows (the planes' hollow plane, or the weather's field over the floor's eye
/// beyond them) would hold them, at Wet ground `wet`: Grass holds none until the water rises between the blades
/// (`puddle_flood`, from 0.9); Sand and a Beach's sand only in their troughs from 0.8; Snow (slush) in its hollows
/// from 0.6; the rest
/// (stones, ruts, joints, the summit's rock, the lake's shore) in their hollows from the start.
pub fn wet_cover(kind: FloorKind, wet: f32, cover: f32) -> f32 {
    let flood = super::weather::puddle_flood(wet);
    let held = match kind {
        FloorKind::Grass => 0.0,
        FloorKind::Sand | FloorKind::Beach => cover * smooth(0.8, 0.9, wet),
        FloorKind::Snow => cover * smooth(0.6, 0.7, wet),
        _ => cover,
    };
    if flood > 0.0 { 1.0 - (1.0 - held) * (1.0 - flood) } else { held }
}

/// The slopes (variance per axis) of the film of water on a wet ground between its puddles (`Env::damp_sheen`), by
/// what its surface is: the Road's asphalt and the Plaza's stones paved (weather::DAMP_SLOPES), Sand and Snow (slush)
/// granular, as the plain ground's sand and soil without a floor, and the Moon's dust (DAMP_SLOPES_GRAINS), Rock, a
/// Mountain's scree and a Lake's shore stony (DAMP_SLOPES_STONES), Grass its blades (DAMP_SLOPES_BLADES).
pub(crate) fn damp_slopes(kind: Option<FloorKind>) -> f32 {
    use super::weather::{DAMP_SLOPES, DAMP_SLOPES_BLADES, DAMP_SLOPES_GRAINS, DAMP_SLOPES_STONES};
    match kind {
        Some(FloorKind::Road | FloorKind::Plaza) => DAMP_SLOPES,
        Some(FloorKind::Sand | FloorKind::Snow | FloorKind::Moon | FloorKind::Beach) | None => DAMP_SLOPES_GRAINS,
        Some(FloorKind::Rock | FloorKind::Mountain | FloorKind::Lake) => DAMP_SLOPES_STONES,
        Some(FloorKind::Grass) => DAMP_SLOPES_BLADES,
    }
}

/// The damp films of a floor's main, second and third grounds (`FloorModel::films`, as `damp_slopes` gives each
/// ground's): a Road's asphalt, its verge (a gravel shoulder: stony) and what lies beside it (the Grass field's blades,
/// Gravel's stones, Sand's grains, Concrete and a room's paving paved); a Lake's beach (its shore's, stony) and its far
/// bank (half soil, granular, half the Grass field: their mixed variance); the other kinds' one ground throughout.
fn damp_films(floor: &FloorParams) -> [f32; 3] {
    use super::weather::{DAMP_SLOPES, DAMP_SLOPES_BLADES, DAMP_SLOPES_GRAINS, DAMP_SLOPES_STONES};
    let kind = floor.kind();
    let main = damp_slopes(Some(kind));
    match kind {
        FloorKind::Road => {
            let beside = match floor.beside() {
                RoadBeside::Grass => DAMP_SLOPES_BLADES,
                RoadBeside::Gravel => DAMP_SLOPES_STONES,
                RoadBeside::Sand => DAMP_SLOPES_GRAINS,
                RoadBeside::Concrete | RoadBeside::Room => DAMP_SLOPES,
            };
            [main, DAMP_SLOPES_STONES, beside]
        }
        FloorKind::Lake => [main, main, 0.5 * (DAMP_SLOPES_GRAINS + DAMP_SLOPES_BLADES)],
        _ => [main; 3],
    }
}

/// The puddles' share of a texel from its hollow (0..1) at Wet ground `wet`: the deepest hollows first, more of them
/// the wetter it is (a hollow of 1 holds water from the first drop; at Wet 1, every hollow over 0.1).
pub fn hollow_cover(hollow: f32, wet: f32) -> f32 {
    let threshold = 1.0 - 0.9 * wet.clamp(0.0, 1.0);
    smooth(threshold - 0.05, threshold + 0.05, hollow)
}

/// The analytic glitter of a light on rippled water (§3.8: not sampled, so it never sparkles from texel to texel):
/// Cox and Munk's facets, a Gaussian of slopes whose variance per axis is `slopes` (the ripples' the texel leaves
/// unresolved) plus the light's own disc (`radius`, radians) and the texel's spread (`texel`, radians), centred on the
/// slope of `n`, the resolved ripples' normal (straight up: all the ripples in `slopes`). The lobe's geometry is the
/// level surface's: the facets' slopes are offset by the resolved ones, not the surface turned, so over the texels the
/// resolved slopes sample, the light is the whole lobe's whatever share is resolved. `v` is toward the eye, `l` toward
/// the light, `irradiance` the light's at normal incidence. Its light over the view directions is the mirror's,
/// Fresnel's share of the light, less what the facets hide from each other near the horizon (Smith's masking and
/// shadowing by `all`, the variance of all the ripples' slopes).
pub fn glitter(v: Vec3f, l: Vec3f, n: Vec3f, irradiance: Vec3f, radius: f32, slopes: f32, all: f32, texel: f32, f0: f32) -> Vec3f {
    let h = (v + l).normalize();
    let (ch, cv) = (h.y, v.y);
    if !(ch > 0.0 && cv > 0.0 && l.y > 0.0 && n.y > 0.0) {
        return Vec3f::default();
    }
    // (the texel: a reflected lobe 2 sigma wide spans a texel and a half, so a bake samples it, never misses it)
    let s2 = slopes + 0.125 * radius * radius + 0.5 * texel * texel;
    if !(s2 > 0.0) {
        return Vec3f::default();
    }
    // the facet slope the light needs (the half vector's) less the resolved slope there
    let (dx, dz) = (h.x / ch - n.x / n.y, h.z / ch - n.z / n.y);
    let tan2 = dx * dx + dz * dz;
    // past 8 sigma the lobe is nothing (e^-32)
    if tan2 > 64.0 * s2 {
        return Vec3f::default();
    }
    let p = (-0.5 * tan2 / s2).exp() / (std::f32::consts::TAU * s2);
    let vh = v.dot(h).clamp(0.0, 1.0);
    let fresnel = f0 + (1.0 - f0) * (1.0 - vh).powi(5);
    // the facets' masking and shadowing (Smith's, of all the ripples' slopes `all`): near the horizon the ripples hide
    // each other, so the glitter fades there instead of growing as 1 / cv
    let masked = |c: f32| 2.0 / (1.0 + (1.0 + 2.0 * all * (1.0 - c * c).max(0.0) / (c * c)).sqrt());
    irradiance * (fresnel * p * masked(cv) * masked(l.y) / (4.0 * cv * ch * ch * ch * ch))
}

/// What lies beside a road (`FloorParams::beside`), its albedo under the floor's `tint`; None for Grass (the field:
/// the GPU's verge and field draw it). Gravel the Rock kind's gravel, Sand the Sand kind's, Concrete a mid grey
/// paving, Room the colour the room standing on the ground gives it (`beside_color`, untinted: it is the room's own).
fn road_beside(floor: &FloorParams, tint: Vec3f) -> Option<Vec3f> {
    match floor.beside() {
        RoadBeside::Grass => None,
        RoadBeside::Gravel => Some(v3(FloorModel::recipe(FloorKind::Rock).alt) * tint),
        RoadBeside::Sand => Some(v3(FloorModel::recipe(FloorKind::Sand).albedo) * tint),
        RoadBeside::Concrete => Some(v3(CONCRETE_ALBEDO) * tint),
        RoadBeside::Room => Some(v3(floor.beside_color.unwrap_or(CONCRETE_ALBEDO))),
    }
}

/// The road's centre line on the ground (plan §3.5; bends 2026-11-07): a straight along Heading through the
/// viewer's place, or one that bends ahead: straight to where the bend starts, then a circular arc of the bend's
/// radius through a quarter turn, then straight on along the new way. With the start at or behind the viewer the
/// viewer stands on the arc, which began that far behind (never more than a quarter turn behind), the road's
/// direction at the viewer still the Heading, so a room standing on the road (a tunnel, a bridge) keeps the road
/// between its mouths. Both the far model and the GPU's relief (`makepad_floor`'s road shader, the same pieces) read
/// a ground point through `frame`: how far it lies across the road (signed, + to the left of the way ahead) and
/// along it, and the road's direction there, so the lanes, their markings and the ruts follow the bend.
#[derive(Clone, Copy, Debug)]
pub struct RoadPath {
    /// The heading (unit, x and z: a light's azimuth, 0 north) and the lateral unit (+: left of it).
    a: [f32; 2],
    n: [f32; 2],
    /// The arc's radius (metres) and which side its centre lies (+1 left, -1 right; 0: straight).
    r: f32,
    sgn: f32,
    /// The arc's centre, the unit from it to the anchor (where the road's direction is the heading), the heading
    /// there, the arc's angles from the anchor (radians, `lo` 0 or less, `hi` the quarter turn) and the anchor's
    /// distance along the road.
    c: [f32; 2],
    e1: [f32; 2],
    e2: [f32; 2],
    lo: f32,
    hi: f32,
    u0: f32,
    /// Where the eye stands across the road (`FloorParams::road_across`, metres, + left of the heading): the whole
    /// path lies that far to the eye's right, so a ground point is read `across` further left (`shift`, x and z).
    across: f32,
    shift: [f32; 2],
}

/// A ground point in the road's frame (`RoadPath::frame`): across the road (`v`, metres, + to the left of the way
/// ahead), along it (`u`, metres, + ahead) and the road's direction there (`t`, unit, x and z).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoadFrame {
    pub v: f32,
    pub u: f32,
    pub t: [f32; 2],
}

/// The bend's sweep: a quarter turn, then straight on.
const ROAD_SWEEP: f32 = std::f32::consts::FRAC_PI_2;

impl RoadPath {
    /// A road along `heading_deg`, bending with `signed_radius` (`FloorParams::signed_curve_radius`: 0 straight,
    /// negative left, positive right) from `start_m` ahead (0 or less: the viewer stands on the bend).
    pub fn new(heading_deg: f32, signed_radius: f32, start_m: f32) -> RoadPath {
        let h = heading_deg.to_radians();
        // a light's azimuth: 0 north (-z), 90 east (+x); the lateral unit has the road's +v side on its left
        let a = [h.sin(), -h.cos()];
        let n = [a[1], -a[0]];
        let r = signed_radius.abs();
        let sgn = if !(r >= 1.0) || !signed_radius.is_finite() { 0.0 } else if signed_radius < 0.0 { 1.0 } else { -1.0 };
        let r = if sgn == 0.0 { 0.0 } else { r };
        let start = if start_m.is_finite() { start_m } else { 0.0 };
        let u0 = start.max(0.0);
        let lo = if sgn == 0.0 { 0.0 } else { (start.min(0.0) / r).max(-ROAD_SWEEP) };
        let anchor = [a[0] * u0, a[1] * u0];
        let c = [anchor[0] + sgn * r * n[0], anchor[1] + sgn * r * n[1]];
        let e1 = [-sgn * n[0], -sgn * n[1]];
        RoadPath { a, n, r, sgn, c, e1, e2: a, lo, hi: ROAD_SWEEP, u0, across: 0.0, shift: [0.0; 2] }
    }

    /// The same road with the eye `across` metres off its centre line (+ to the left of the heading): the path moved
    /// rigidly to the eye's right, its bend, lamps and guardrail with it (they all read `frame` and `point`). 0 (or
    /// not a number) leaves it as it was, bit for bit.
    pub fn across(mut self, across: f32) -> RoadPath {
        let across = if across.is_finite() { across } else { 0.0 };
        self.across = across;
        self.shift = [self.n[0] * across, self.n[1] * across];
        self
    }

    /// Where the eye stands across the road (`across`), metres.
    pub fn eye_across(&self) -> f32 {
        self.across
    }

    /// Whether the road bends.
    pub fn bends(&self) -> bool {
        self.sgn != 0.0
    }

    /// The arc's point, outward radial and direction at angle `phi` from the anchor.
    fn arc(&self, phi: f32) -> ([f32; 2], [f32; 2], [f32; 2]) {
        let (sn, cs) = phi.sin_cos();
        let rad = [self.e1[0] * cs + self.e2[0] * sn, self.e1[1] * cs + self.e2[1] * sn];
        let t = [-self.e1[0] * sn + self.e2[0] * cs, -self.e1[1] * sn + self.e2[1] * cs];
        ([self.c[0] + self.r * rad[0], self.c[1] + self.r * rad[1]], rad, t)
    }

    /// The ground point (x, z) in the road's frame.
    pub fn frame(&self, x: f32, z: f32) -> RoadFrame {
        // (the eye off the centre line: the point as the path on the centre line reads it)
        let (x, z) = if self.across != 0.0 { (x + self.shift[0], z + self.shift[1]) } else { (x, z) };
        if self.sgn == 0.0 {
            return RoadFrame { v: x * self.a[1] - z * self.a[0], u: x * self.a[0] + z * self.a[1], t: self.a };
        }
        let q = [x - self.c[0], z - self.c[1]];
        let theta = (q[0] * self.e2[0] + q[1] * self.e2[1]).atan2(q[0] * self.e1[0] + q[1] * self.e1[1]);
        if theta >= self.lo && theta <= self.hi {
            let rho = (q[0] * q[0] + q[1] * q[1]).sqrt();
            let (_, _, t) = self.arc(theta);
            return RoadFrame { v: -self.sgn * (rho - self.r), u: self.u0 + self.r * theta, t };
        }
        let phi = if theta < self.lo { self.lo } else { self.hi };
        let (s, rad, t) = self.arc(phi);
        let w = [x - s[0], z - s[1]];
        RoadFrame { v: -self.sgn * (w[0] * rad[0] + w[1] * rad[1]), u: self.u0 + self.r * phi + w[0] * t[0] + w[1] * t[1], t }
    }

    /// The point `u` metres along the road and the road's direction there.
    pub fn point(&self, u: f32) -> ([f32; 2], [f32; 2]) {
        let (p, t) = self.centred_point(u);
        if self.across != 0.0 {
            return ([p[0] - self.shift[0], p[1] - self.shift[1]], t);
        }
        (p, t)
    }

    /// `point` of the path on the eye's centre line.
    fn centred_point(&self, u: f32) -> ([f32; 2], [f32; 2]) {
        if self.sgn == 0.0 {
            return ([self.a[0] * u, self.a[1] * u], self.a);
        }
        let theta = (u - self.u0) / self.r;
        if theta >= self.lo && theta <= self.hi {
            let (p, _, t) = self.arc(theta);
            return (p, t);
        }
        let phi = if theta < self.lo { self.lo } else { self.hi };
        let (s, _, t) = self.arc(phi);
        let along = u - (self.u0 + self.r * phi);
        ([s[0] + t[0] * along, s[1] + t[1] * along], t)
    }

    /// The lateral unit at direction `t`: the road's left.
    pub fn left_of(t: [f32; 2]) -> [f32; 2] {
        [t[1], -t[0]]
    }

    /// The heading's lateral unit (the road's left at the viewer).
    pub fn left(&self) -> [f32; 2] {
        self.n
    }
}

/// What the guardrail covers of a lookup (`FloorModel::rail_seen_within`): its share (`housing`) and shaded colour.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LampCover {
    pub housing: f32,
    pub colour: Vec3f,
}

/// The cosine within which the four corner rays of a texel on the guardrail's beam meet faces turned alike for the
/// texel to be drawn from them (`FloorModel::rail_seen_within`): the beam's section bends about this much over a near
/// texel.
const WHOLE_TURN: f32 = 0.97;
/// How far apart in height those four may meet the beam, metres: inside one of its section's flat or sloping stretches
/// (2 to 3 cm tall), well under the 13 cm between two faces of the section turned alike, so the four never land a wave
/// apart.
const WHOLE_SPREAD_M: f32 = 0.05;
/// A wet runway's standing water (`FloorModel::runway_standing`): at most this share of the ground in the worn wheel
/// paths, its edges soft over RUNWAY_WATER_EDGE_M (m) at the pavement's sides and ends.
const RUNWAY_PATH_WATER: f32 = 0.5;
const RUNWAY_WATER_EDGE_M: f32 = 0.5;
/// A runway's dry paint as a mirror (`FloorModel::runway_sheen`): its film fills the asphalt's texture and is smooth
/// enough to mirror at a grazing look over most of it (RUNWAY_SHEEN_SHARE), through facets of an RMS slope of about
/// 0.15 (RUNWAY_SHEEN_SLOPES per axis), a dielectric's Fresnel at normal incidence.
const RUNWAY_SHEEN_SLOPES: f32 = 0.012;
const RUNWAY_SHEEN_SHARE: f32 = 0.6;
const RUNWAY_SHEEN_F0: f32 = 0.04;
/// How deep under the open sea the light of a yacht's hull lamps is seen scattered (`FloorModel::hull_glow`), metres.
const POOL_DEPTH_M: f32 = 1.5;
/// The night air's visibility in a clear sky's haze (1): the distance over which the ground's light falls to 1/e on
/// its way to the viewer (`FloorModel::night_keep`); a clear night's meteorological range.
pub(crate) const NIGHT_VISIBILITY_M: f32 = 20_000.0;
/// The glow's level round a lit light in a clear sky's haze (1), as a share of the light's radiance where the glow's
/// shape is 1 (`FloorModel::lamp_halo`): next to the light about the night sky's level, a faint glow in the air round
/// a small, bright luminaire.
pub const LAMP_HALO: f32 = 1.0 / 20000.0;

/// A mid grey concrete paving's albedo (linear): what lies beside a road set to Concrete.
const CONCRETE_ALBEDO: [f32; 3] = [0.36, 0.35, 0.33];

/// How far the ground beside a road creeps over the asphalt's edge on average at Overgrowth 1, metres (the GPU's
/// `og_creep`).
const OVERGROWTH_CREEP_M: f32 = 0.225;
/// The overgrowth's moss and fine grass along the cracks: their mean albedo green and at dryness 1 (the GPU's `mo_col`,
/// mixed by the dryness squared).
const OVERGROWTH_MOSS: [[f32; 3]; 2] = [[0.07, 0.118, 0.031], [0.11, 0.127, 0.049]];
/// The moss's brightness against those greens (the GPU's `mo_col` scales its colour the same): luminance about
/// 0.04-0.07 against the greens' 0.10. Chosen over the full greens, which read as lime paint in the joints at noon;
/// at a 7 degree sun the road's cracks read darker, still green.
const OVERGROWTH_MOSS_SHADE: f32 = 0.52;
/// A road's cracks' length a square metre over Wear squared (along the tracks, across, the bays' secondary and tertiary
/// ones, as `cracks` lays them; measured against the near relief's mean; the fatigue mesh is `road_fatigue`'s).
const ROAD_CRACKS_M: f32 = 2.2;
/// The Rock floor's slab's share of its ground (the GPU's `smoothstep(0.52, 0.66, ..)` of a gradient noise).
const ROCK_SLAB_SHARE: f32 = 0.25;
/// The moss's cushions' mean cover over its band (the GPU's `mo_take` under the footprint: its resolved cushions'
/// mean over a band's profile).
const MOSS_CUSHIONS: f32 = 0.83;

/// A road's fatigue cracking at Wear `wr` on lanes `lane` m wide (the GPU's `gshare`, `gator`): the share of the road
/// it has cracked (two bands of about 0.6 m a lane, the share of their length over its threshold, as `crack_mean`) and
/// the length a square metre of road of the mesh's lines the moss lines (its long lines, its cracks across and its
/// chords: 4.5, 2.5 and 1.2 m a square metre of the mesh, the chords by Wear).
fn road_fatigue(wr: f32, lane: f32) -> (f32, f32) {
    if !(wr > 0.6) {
        return (0.0, 0.0);
    }
    let th = 1.0 - 1.7333 * (wr - 0.6);
    let share = 1.2 / lane.max(0.5) * (0.98 - 1.2 * (th - 0.025)).clamp(0.0, 1.0);
    (share, share * (4.5 + 2.5 + 1.2 * ((wr - 0.6) / 0.3).clamp(0.0, 1.0)))
}

/// The share of a Plaza's ground the moss's band takes at reach `reach` (m) on paving of `pattern`, tile `tile` m, its
/// joints `joint` of the ground (the GPU's `og_bmean`): the joints and a rim of the reach inside every unit, the rims'
/// overlap at the units' corners taken in, with L the joints' half width (the GPU's `jh`) plus the reach, a square tile
/// or slab 1 - (1 - 2 L / s)^2, a brick 1 - (1 - 2 L / s)(1 - 4 L / s), a fan's sett its rounded square inset by L; a
/// sett 0.8 k^2 of its cell, its rim along the GPU's first order distance: t^2 of it kept, t^4 + b t^3 = 1, b = 8.14
/// reach / (k s).
fn plaza_band(pattern: FloorPattern, tile: f32, joint: f32, reach: f32) -> f32 {
    let (s, c) = (tile, joint);
    if pattern == FloorPattern::Cobbles {
        let k = ((1.0 - c) / 0.8).sqrt().min(0.97);
        let b = 8.14 * reach / (k * s);
        let mut t = 1.0 / (1.0 + 0.25 * b);
        for _ in 0..2 {
            t -= (t * t * t * (t + b) - 1.0) / (t * t * (4.0 * t + 3.0 * b));
        }
        return 1.0 - 0.8 * k * k * t * t;
    }
    let jh = match pattern {
        FloorPattern::Herringbone => 0.5 * s * (3.0 - (9.0 - 8.0 * c).sqrt()) / 4.0,
        FloorPattern::Fan => {
            let q = 0.25 * s.min(0.2) / s;
            let b = 4.0 - 1.7168147 * q;
            s * (b - (b * b - 12.566371 * (c - 0.8584073 * q * q)).sqrt()) / 6.2831853
        }
        _ => 0.5 * s * (1.0 - (1.0 - c).sqrt()),
    };
    let u = (jh + reach) / s;
    let a = (1.0 - 2.0 * u).max(0.0);
    match pattern {
        FloorPattern::Herringbone => 1.0 - a * (1.0 - 4.0 * u).max(0.0),
        FloorPattern::Fan => {
            let qr = (0.25 * s.min(0.2) / s - u).max(0.0);
            1.0 - (a * a - 0.8584073 * qr * qr).max(0.0)
        }
        _ => 1.0 - a * a,
    }
}

/// The share of the cracks' courses the moss and fine grass have taken where `mo_take` is given the share `sh` (the
/// GPU's `mo_patch`, its mean: its threshold 0.76 - 0.52 sh over a noise held as `smoothstep(th - 0.26, th + 0.26, ..)`).
fn moss_patch(sh: f32) -> f32 {
    let x = sh.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// The overgrowth's plants' mean albedo, untinted (the GPU's `og_pmean`): a clump's blades (greener and darker on a
/// weed, paler on the dune grass, by how `upright` they stand) and their straw by the dryness `dry`, a rosette's leaves,
/// by the share of rosettes `rshare`.
fn overgrowth_plants(rshare: f32, upright: f32, dry: f32) -> Vec3f {
    let blades = v3([0.058, 0.11, 0.03]).mix(v3([0.13, 0.15, 0.085]), upright).mix(v3([0.3, 0.26, 0.13]), 0.5 * dry * dry + 0.15 * dry);
    blades.mix(v3([0.047, 0.075, 0.029]), rshare)
}

/// The overgrowth's plants' mean cover seen `s` (the sine of the depression) down, at Overgrowth `og`, for a kind whose
/// plants stand one in a cell `cell` m across by Overgrowth's chance times the kind's mean say `say`, the largest
/// `size` (a rosette's radius, a clump's height, m) at Overgrowth 1, a share `rshare` of them rosettes, the clumps'
/// blades `upright` (the GPU's `og_tau`, `og_mean`): n a square metre; a rosette 0.675 of the largest radius on
/// average, its leaves 0.6 of its disc, a third as high as wide; a clump 0.7 of the tallest high, its blades' cover
/// from above and from the side by that height (the GPU's `og_cs`: 0.0032 and 0.0064 m^2 a metre for a weed's,
/// 0.005 and 0.0205 for the dune grass's).
fn overgrowth_cover(cell: f32, size: [f32; 2], rshare: f32, upright: f32, say: f32, og: f32, s: f32) -> f32 {
    let n = og * say / (cell * cell);
    let rr = 0.675 * size[0] * (0.6 + 0.4 * og);
    let hc = 0.7 * size[1] * (0.5 + 0.5 * og);
    let pi = std::f32::consts::PI;
    let mx = |a: f32, b: f32| a + (b - a) * upright;
    let top = rshare * 0.6 * pi * rr * rr + (1.0 - rshare) * mx(0.0032, 0.005) * hc;
    let side = rshare * 0.33 * rr * rr + (1.0 - rshare) * mx(0.0064, 0.0205) * hc;
    let cot = (1.0 - s * s).max(0.0).sqrt() / s.max(1.0e-6);
    1.0 - (-n * (top + side * cot)).exp()
}

/// A Grass field's mean albedo seen `s` (the sine of the depression) down (§3.1): green running to golden by
/// Dryness, bare soil in patches that grow with Dryness (seen from any angle) and between the blades (seen only
/// looking down: at grazing angles only blades show).
fn grass_mean(recipe: &FloorRecipe, dryness: f32, s: f32) -> Vec3f {
    // (the hue turns golden late: a field at Dryness 0.2 is still green)
    let blades = v3(recipe.albedo).mix(v3(recipe.alt), dryness * dryness);
    let soil = 0.35 * smooth(0.5, 1.0, dryness) + 0.15 * s;
    blades.mix(v3(recipe.under), soil)
}

/// How much of a Grass field the weather's 10 cm of snow covers: all of short grass, the tips of long grass poking out.
fn grass_snow(length_m: f32) -> f32 {
    1.0 - 0.35 * smooth(0.10, 0.6, length_m)
}

/// What a look meets of a Beach's islet out at sea (`BeachShore::islet_seen`): the share of the texel it covers, the
/// albedo of what it shows there (the bush's canopy, the palms' crowns and trunks, the strip of sand at its foot, by
/// their shares) and its distance (m).
#[derive(Clone, Copy, Debug)]
pub struct IsletHit {
    pub cover: f32,
    pub albedo: [f32; 3],
    pub dist: f32,
}

/// A Beach's shore as the GPU draws it (`makepad_floor`'s `mod.draw.DrawFloorBeach`), its CPU twin: the island's disc
/// BEACH_ISLAND_M round with the viewer `water` metres up the beach from its waterline and the sea toward the heading;
/// the waterline's meander and its cusps, the scarp of the last high tide, the vegetation line and the wrack lines and
/// the beach's height, from the same seeded gradient and value noise as the shader (`FloorScene`'s `gn` and `vn`: its
/// float hash, salted by the seed as `makepad_floor` salts its uniforms). The far model reads its shoreline, so the
/// planes' water and the far water meet at 2R; the near objects (palms, bush, driftwood, husks, fronds: meshes) read
/// where the vegetation line and the wrack lines lie and the height to stand on. Shore coordinates: d metres inside the
/// waterline (under 0 the water), a metres along it (positive toward the heading + 90 degrees).
#[derive(Clone, Debug)]
pub struct BeachShore {
    salt: [f32; 3],
    /// The way the sea lies (x, z, unit) and the way along the shore, 90 degrees of azimuth on.
    u: [f32; 2],
    v: [f32; 2],
    water: f32,
    width: f32,
    /// The meander's offset under the viewer, which the waterline leaves out there (the GPU's sixth number).
    pub m0: f32,
    /// The sand under the viewer over the still water, metres (the GPU's fifth number): the eye stands eye_m over it,
    /// the far model's water lies eye_m + stand under the eye and the island's level eye_m.
    pub stand: f32,
    /// The lagoon's waves (`sea_waves`) and the variance per axis of all their slopes: the swells', and the wind
    /// waves' with the capillaries' (which the wind's patches raise and calm, `sea_normal`).
    waves: Vec<[f32; 7]>,
    all_swell: f32,
    all_wind: f32,
    /// The wind over the sea (m/s); the variance per axis of the slopes finer than the waves inside the lagoon, and what
    /// the ocean past the reef adds to all the slopes; the variance of the Jacobian's trace the wind waves give (at the
    /// wind patches' 1); the waves' significant height arriving at the reef (the swell and the ocean's wind sea, m).
    wind: f32,
    micro: f32,
    ocean: f32,
    chop_var: f32,
    reef_h: f32,
    /// The refracted cosine of the sun's way down through the water (`FloorModel::with_sun`; the GPU's from its key):
    /// 0.9 until it is set, the proof's 55 degrees.
    sun_ct: f32,
    /// The sun's direction (map frame, unit; the GPU's key): the reef's white water is shaded by it (`surf`).
    sun: [f32; 3],
    /// Whether there is a key light to shade the reef's white water by (`set_key`; the GPU's key.w): without one its
    /// faces take their mean light.
    sun_lit: bool,
    /// The fetch its wind sea grew over (metres: BEACH_FETCH_M in a lagoon) and its swells' lengths and heights over a
    /// lagoon's (1, 1; the open sea's longer and higher).
    fetch: f32,
    swell: [f32; 2],
    /// The scale on the land's rise over the viewer's sand that keeps its highest 0.3 m under the eye (the GPU's
    /// `rise`): the floor draws only what lies under the horizon, and a dune's crest over the eye was cut flat there.
    rise: f32,
    /// The colours under the water kept to the sand beside them (the shader's `lc`): the recipe's sand over the island
    /// proof's (0.80, 0.68, 0.50); white coral's is BEACH_UNDERWATER.
    lc: [f32; 3],
}

impl BeachShore {
    pub fn new(floor: &FloorParams) -> BeachShore {
        let seed = floor.seed;
        // (`makepad_floor::render`'s salt: three fractions from an integer mix of the seed)
        let salt = |k: u32| {
            let mut x = seed.wrapping_mul(0x9e37_79b9) ^ k.wrapping_mul(0x85eb_ca6b);
            x ^= x >> 15;
            x = x.wrapping_mul(0x2c1b_3c6d);
            x ^= x >> 12;
            (x >> 8) as f32 / 16_777_216.0
        };
        let h = floor.beach_heading().to_radians();
        let (u, v) = ([h.sin(), -h.cos()], [h.cos(), h.sin()]);
        let mut shore = BeachShore {
            salt: [salt(1), salt(2), salt(3)],
            u,
            v,
            water: floor.beach_water().clamp(super::params::FLOOR_BEACH_WATER_RANGE.0, super::params::FLOOR_BEACH_WATER_RANGE.1),
            width: floor.beach_width().clamp(super::params::FLOOR_BEACH_WIDTH_RANGE.0, super::params::FLOOR_BEACH_WIDTH_RANGE.1),
            m0: 0.0,
            stand: 0.0,
            waves: Vec::new(),
            all_swell: 0.0,
            all_wind: 0.0,
            wind: Some(floor.beach_wind()).filter(|w| w.is_finite()).unwrap_or(6.0).clamp(super::params::FLOOR_BEACH_WIND_RANGE.0, super::params::FLOOR_BEACH_WIND_RANGE.1),
            micro: 0.0,
            ocean: 0.0,
            chop_var: 0.0,
            reef_h: 0.0,
            sun_ct: 0.9,
            sun: [0.0, 0.9, 0.436],
            sun_lit: true,
            fetch: BEACH_FETCH_M,
            swell: [1.0, 1.0],
            rise: 1.0,
            lc: match floor.beach_sand_kind() {
                BeachSand::WhiteCoral => BEACH_UNDERWATER,
                sand => {
                    let a = FloorModel::beach_recipe(sand).albedo;
                    [a[0] / 0.80, a[1] / 0.68, a[2] / 0.50]
                }
            },
        };
        shore.make_waves(h);
        // the viewer stays on the beach's open sand, at least 1.5 m short of the vegetation line where it stands (a
        // Water past it would put the eye inside the dune, whose crest is drawn by the island's level, the viewer's
        // own); the GPU takes this Water (`FloorModel::ask_numbers`)
        shore.water = shore.water.min(shore.vegetation_line(0.0) - 1.5).max(super::params::FLOOR_BEACH_WATER_RANGE.0);
        shore.m0 = shore.meander(0.0);
        // the sand under the viewer: the profile there (the hummocks are 0 at the origin, a lattice point of each of
        // their octaves), on the berm short of the vegetation line
        let (d, a) = shore.to_shore(0.0, 0.0);
        shore.stand = shore.profile(d, a, None);
        // the most the land rises over the viewer's sand (the dune's crest, up to 1.4 m, or 0.15 m over the widest
        // berm's highest: the vegetation line at most Width + 6.72 m out, 4.2 m of noise at 1.6, over `pa`'s bound of 1;
        // the scarp's foot at most 6.09 m, 4.35 + 1.09 x 1.6; the scarp at most 0.36 m high), held 0.3 m under the eye
        // (the GPU's `rmax` and `rise`). The land's heights over the viewer's sand scale with it, so they depend on the
        // eye: what stands on `height` reads it after this
        let x = shore.width + 6.72 - 6.09;
        let hv = 0.135 * 6.09 + 0.36 + 0.03 * x.min(8.0) + 0.065 * (x - 8.0).clamp(0.0, 18.0);
        let rmax = (hv + 0.15 - shore.stand).max(1.4);
        shore.rise = ((floor.eye_m - 0.3) / rmax).clamp(0.05, 1.0);
        shore
    }

    /// The open sea (`FloorParams::open_sea`): a Beach's ocean far out, its wind sea grown over OPEN_SEA_FETCH_M for a
    /// wind of `wind` m/s from azimuth `from_deg`, its swells eight times a lagoon's length and fifteen times its height.
    pub fn open_sea(floor: &FloorParams, wind: f32, from_deg: f32) -> BeachShore {
        // (the Beach's wind blows toward its heading + 160 degrees)
        let beach = FloorParams { kind: "beach".to_string(), beach_wind_ms: Some(wind), beach_heading_deg: Some((from_deg + 20.0).rem_euclid(360.0)), ..floor.clone() };
        let mut shore = BeachShore::new(&beach);
        shore.fetch = OPEN_SEA_FETCH_M;
        shore.swell = [8.0, 15.0];
        shore.make_waves(beach.beach_heading().to_radians());
        shore
    }

    fn fract(x: f32) -> f32 {
        x - x.floor()
    }

    /// The viewer's distance up the beach from the waterline, metres: Water, short of the vegetation line.
    pub fn water(&self) -> f32 {
        self.water
    }

    /// The sun's way down through the water for the sun's direction `sun` (map frame, unit; the GPU's `cts` from its
    /// key's height), and the direction the reef's white water is shaded by.
    fn set_sun(&mut self, sun: Vec3f) {
        let ky = if sun.y.is_finite() { sun.y.clamp(0.05, 1.0) } else { 0.9 };
        self.sun_ct = (1.0 - (1.0 - ky * ky) / 1.777).sqrt();
        if sun.x.is_finite() && sun.y.is_finite() && sun.z.is_finite() && sun.length() > 0.0 {
            let s = sun.normalize();
            self.sun = [s.x, s.y, s.z];
        }
    }

    /// The shader's float hash at lattice point (x, y), layer k: (`fh`, `fg`'s first and second).
    fn hash3(&self, x: f32, y: f32, k: f32, m: [f32; 3]) -> [f32; 3] {
        let s = self.salt;
        let mut p = [Self::fract(x * m[0] + s[0] + k * 0.1379), Self::fract(y * m[1] + s[1] + k * 0.2711), Self::fract(x * m[2] + s[2] + k * 0.0917)];
        let dot = p[0] * (p[1] + 33.33) + p[1] * (p[2] + 33.33) + p[2] * (p[0] + 33.33);
        for c in p.iter_mut() {
            *c += dot;
        }
        p
    }

    /// Value noise 0..1 at (x, y), layer k (`FloorScene::vn`).
    pub fn vn(&self, x: f32, y: f32, k: f32) -> f32 {
        let (ix, iy) = (x.floor(), y.floor());
        let (fx, fy) = (x - ix, y - iy);
        let q = |f: f32| f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
        let (ux, uy) = (q(fx), q(fy));
        let h = |i: f32, j: f32| {
            let p = self.hash3(i, j, k, [0.1031; 3]);
            Self::fract((p[0] + p[1]) * p[2])
        };
        let (a, b, c, d) = (h(ix, iy), h(ix + 1.0, iy), h(ix, iy + 1.0), h(ix + 1.0, iy + 1.0));
        let (ab, cd) = (a + (b - a) * ux, c + (d - c) * ux);
        ab + (cd - ab) * uy
    }

    /// Gradient noise about -1..1 at (x, y), layer k (`FloorScene::gn`).
    pub fn gn(&self, x: f32, y: f32, k: f32) -> f32 {
        let (ix, iy) = (x.floor(), y.floor());
        let (fx, fy) = (x - ix, y - iy);
        let q = |f: f32| f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
        let (ux, uy) = (q(fx), q(fy));
        let g = |i: f32, j: f32, dx: f32, dy: f32| {
            let p = self.hash3(i, j, k, [0.1031, 0.1030, 0.0973]);
            let (gx, gy) = (Self::fract((p[0] + p[1]) * p[2]) * 2.0 - 1.0, Self::fract((p[0] + p[2]) * p[1]) * 2.0 - 1.0);
            gx * dx + gy * dy
        };
        let (a, b) = (g(ix, iy, fx, fy), g(ix + 1.0, iy, fx - 1.0, fy));
        let (c, d) = (g(ix, iy + 1.0, fx, fy - 1.0), g(ix + 1.0, iy + 1.0, fx - 1.0, fy - 1.0));
        let (ab, cd) = (a + (b - a) * ux, c + (d - c) * ux);
        1.6 * (ab + (cd - ab) * uy)
    }

    /// Gradient noise along the shore at a (wavelength about l, layer k), about -1..1, periodic round the island: a
    /// whole number of lattice cells round the waterline, so nothing jumps where a comes round at heading + 180 (the
    /// shader's `pa`).
    fn pa(&self, a: f32, l: f32, k: f32) -> f32 {
        let c = std::f32::consts::TAU * BEACH_ISLAND_M;
        let n = (c / l + 0.5).floor().max(1.0);
        let x = a * n / c;
        let i = x.floor();
        let f = x - i;
        let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
        let i0 = i - n * (i / n).floor();
        let i1 = i0 + 1.0 - n * ((i0 + 1.0) / n).floor();
        let (g0, g1) = ((2.0 * self.fh(i0, 0.5, k) - 1.0) * f, (2.0 * self.fh(i1, 0.5, k) - 1.0) * (f - 1.0));
        2.0 * (g0 + (g1 - g0) * u)
    }

    /// Value noise along the shore, 0..1, periodic as `pa` (the shader's `pv`).
    fn pv(&self, a: f32, l: f32, k: f32) -> f32 {
        let c = std::f32::consts::TAU * BEACH_ISLAND_M;
        let n = (c / l + 0.5).floor().max(1.0);
        let x = a * n / c;
        let i = x.floor();
        let f = x - i;
        let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
        let i0 = i - n * (i / n).floor();
        let i1 = i0 + 1.0 - n * ((i0 + 1.0) / n).floor();
        let (h0, h1) = (self.fh(i0, 0.5, k), self.fh(i1, 0.5, k));
        h0 + (h1 - h0) * u
    }

    /// The islet out at sea along `d` from the eye eye_w m over the still water, a texel `texel` radians wide, None off
    /// it: a low coral islet 1.7-2.6 km off, 20-50 degrees to one side of the sea's heading (seeded), 360-800 m long,
    /// standing across the look. Its outline as the eye sees it at that distance: a strip of sand at the water, the
    /// bush's canopy 3-9 m high in rounded swells (gradient noise along it, lowest at its tapering ends), and the
    /// coconut palms standing out of it (one in most of the cells of 11 m along it), 7-23 m high (lower toward the
    /// ends), leaning, each crown a dome 8-11 m across whose fronds hang down past its middle in tips, on a thin trunk
    /// (its share of a texel by its width). The earth's curve drops it by D^2 / 2R. Every edge is the texel's share
    /// (no stair steps); the GPU's floor draws only under the horizon, so this stands in the sky's lookup
    /// (`Env::islet_over`), seen through the air over its distance. No image: the shapes are generated.
    pub fn islet_seen(&self, d: Vec3f, eye_w: f32, texel: f32) -> Option<IsletHit> {
        let hr = (d.x * d.x + d.z * d.z).sqrt();
        if hr <= 0.0 || d.y.abs() > 0.012 * hr {
            return None;
        }
        let (s1, s2, s3, s4) = (self.fh(3.0, 7.0, 801.0), self.fh(3.0, 7.0, 802.0), self.fh(3.0, 7.0, 803.0), self.fh(3.0, 7.0, 804.0));
        let heading = self.u[0].atan2(-self.u[1]);
        let side = if s2 < 0.5 { -1.0 } else { 1.0 };
        let centre = heading + side * (20.0 + 30.0 * s1).to_radians();
        let dist = 1700.0 + 900.0 * s3;
        let half = 180.0 + 220.0 * s4;
        let mut off = d.x.atan2(-d.z) - centre;
        off -= std::f32::consts::TAU * (off / std::f32::consts::TAU).round();
        if off.abs() > 0.5 {
            return None;
        }
        let x = dist * off.tan();
        let core = |x: f32| 1.0 - (x / half) * (x / half);
        if core(x) < -0.06 {
            return None;
        }
        // (the height the look stands at over the sea there, and a texel's size there, m)
        let y = eye_w + dist * (d.y / hr) + dist * dist / (2.0 * 6.371e6);
        let tm = (texel * dist).max(0.05);
        if y < -tm {
            return None;
        }
        let soft = |e: f32| (e / tm + 0.5).clamp(0.0, 1.0);
        let c0 = core(x).max(0.0);
        // the strip of sand at its foot and the bush's canopy over it
        // (its beach wider and higher in places, narrow where the bush overhangs it, as its own reef and the wind leave it)
        let sand_top = (0.35 + 1.25 * smooth(-0.3, 0.6, self.gn(x / 31.0, 8.3, 809.0) + 0.5 * self.gn(x / 9.0, 8.7, 810.0))) * smooth(-0.06, 0.04, core(x));
        let hb = (3.0 + 5.5 * c0.sqrt() + 1.6 * self.gn(x / 23.0, 9.1, 811.0) + 0.9 * self.gn(x / 8.0, 9.7, 812.0) + 0.4 * self.gn(x / 3.0, 9.3, 813.0)) * smooth(0.0, 0.18, core(x));
        let bush = soft(hb + sand_top - y) * soft(y - sand_top) * if hb > 0.0 { 1.0 } else { 0.0 };
        let sand = soft(sand_top - y) * soft(y + 0.5 * tm);
        // the palms in the cells of 11 m round x
        let (mut crown, mut trunk) = (0.0f32, 0.0f32);
        let cell = (x / 11.0).floor();
        for i in -1..=1 {
            let ci = cell + i as f32;
            let r = [self.fh(ci, 2.0, 815.0), self.fh(ci, 3.0, 816.0), self.fh(ci, 4.0, 817.0), self.fh(ci, 5.0, 818.0), self.fh(ci, 6.0, 819.0)];
            let xi = (ci + 0.2 + 0.6 * r[1]) * 11.0;
            let ki = core(xi);
            if ki <= 0.0 || r[0] > 0.8 * smooth(0.0, 0.35, ki) {
                continue;
            }
            let base = sand_top.max(0.3);
            let hp = base + (7.0 + 9.0 * r[2]) * (0.55 + 0.45 * ki.sqrt()) + 4.0 * r[3] * ki;
            let cx = xi + (r[3] - 0.5) * 0.35 * (hp - base);
            let rc = 4.0 + 1.5 * r[4];
            let t = (x - cx) / rc;
            if t.abs() < 1.0 {
                // the dome of the crown and its fronds hanging down in tips past its middle
                let top = hp + 1.1 * (1.0 - t * t);
                let tips = (std::f32::consts::PI * (3.5 * t + 6.0 * r[4])).sin().abs();
                let bottom = hp - 0.5 - 2.6 * t * t + 1.2 * tips * t.abs();
                crown = crown.max(soft(top - y) * soft(y - bottom) * soft((1.0 - t.abs()) * rc));
            }
            if y > base && y < hp - 0.3 {
                let xt = xi + (cx - xi) * ((y - base) / (hp - base)).powf(1.5);
                let w = 0.4;
                trunk = trunk.max((1.0 - (x - xt).abs() / (0.5 * (w + tm))).clamp(0.0, 1.0) * (w / tm).min(1.0));
            }
        }
        let parts = [(sand, [0.62, 0.58, 0.5]), (bush, [0.045, 0.072, 0.03]), (trunk, [0.2, 0.18, 0.14]), (crown, [0.06, 0.088, 0.036])];
        let cover = 1.0 - parts.iter().fold(1.0, |k, (c, _)| k * (1.0 - c));
        if cover <= 0.0 {
            return None;
        }
        // (the nearer part over the farther: the crowns over the trunks over the bush over the sand)
        let mut albedo = [0.0f32; 3];
        let mut left = 1.0;
        for (c, a) in parts.iter().rev() {
            let k = c * left;
            for j in 0..3 {
                albedo[j] += a[j] * k;
            }
            left -= k;
        }
        for a in albedo.iter_mut() {
            *a /= cover;
        }
        Some(IsletHit { cover, albedo, dist })
    }

    /// The waterline's meander along the shore, metres (bays and points tens of metres long).
    fn meander(&self, a: f32) -> f32 {
        1.5 * self.pa(a, 45.0, 11.0) + 0.55 * self.pa(a, 14.0, 12.0)
    }

    /// Ground point (x, z) (metres from the viewer's foot, the map's frame) in shore coordinates: (d, a).
    pub fn to_shore(&self, x: f32, z: f32) -> (f32, f32) {
        let r = BEACH_ISLAND_M;
        let (cx, cz) = (x + self.u[0] * (r - self.water), z + self.u[1] * (r - self.water));
        let a = r * (cx * self.v[0] + cz * self.v[1]).atan2(cx * self.u[0] + cz * self.u[1]);
        let d0 = r - (cx * cx + cz * cz).sqrt();
        let e = (d0 - 1.0) / 3.0;
        // (the cusps only near the water, as the shader takes them)
        let cusp = if e.abs() < 3.5 { 0.55 * self.pa(a + 4.5 * self.pa(a, 31.0, 13.0), 7.5, 14.0) * (-e * e).exp() } else { 0.0 };
        (d0 + self.meander(a) - self.m0 + cusp, a)
    }

    /// The ground point (x, z) of shore coordinates (d, a) on the island's disc, the meander and cusps left out (they
    /// move the waterline by up to about two metres): a place to start from, `to_shore` to check it.
    pub fn to_ground(&self, d: f32, a: f32) -> (f32, f32) {
        let r = BEACH_ISLAND_M;
        let (th, rr) = (a / r, r - d);
        let (along_u, along_v) = (rr * th.cos(), rr * th.sin());
        (along_u * self.u[0] + along_v * self.v[0] - self.u[0] * (r - self.water), along_u * self.u[1] + along_v * self.v[1] - self.u[1] * (r - self.water))
    }

    /// The vegetation line at a, metres inside the waterline: where the bush and the palms begin (the sand darkens with
    /// humus from 2 m before it).
    pub fn vegetation_line(&self, a: f32) -> f32 {
        self.width + 3.0 * self.pa(a, 22.0, 25.0) + 1.2 * self.pa(a, 6.0, 26.0)
    }

    /// The scarp of the last high tide at a: its foot (m inside the waterline), its height and its face's width (m),
    /// every octave in.
    pub fn scarp(&self, a: f32) -> [f32; 3] {
        let ds = self.scarp_foot(a) + 0.14 * self.pa(a, 1.4, 621.0) + 0.05 * self.pa(a, 0.45, 622.0);
        let mut sh = (0.16 + 0.11 * self.pa(a, 11.0, 23.0) + 0.05 * self.pa(a, 3.3, 24.0)).clamp(0.03, 0.36);
        // (where it fades, slumped: its face up to six times as wide; and in stretches of a metre or two its lip fallen
        // in, a ramp up to five times as wide; the shader's `scarp`)
        let fd = 0.05 + 0.95 * smooth(-0.3, 0.3, self.pa(a, 19.0, 623.0) + 0.3 * self.pa(a, 6.3, 628.0));
        sh *= fd * (0.8 + 0.2 * self.pv(a, 0.9, 624.0));
        let vw = self.pv(a, 5.5, 625.0);
        let fall = 1.0 + 4.0 * smooth(0.1, 0.5, self.pa(a, 2.6, 629.0));
        [ds, sh, (0.07 + 0.3 * vw * vw + 0.05 * self.pv(a, 1.1, 626.0)) * (1.0 + 5.0 * (1.0 - fd)) * fall]
    }

    /// The scarp's foot at a by its broad octaves, metres inside the waterline (the shader's `sfoot`).
    fn scarp_foot(&self, a: f32) -> f32 {
        4.35 + 0.65 * self.pa(a, 14.0, 21.0) + 0.25 * self.pa(a, 4.5, 22.0)
    }

    /// The wrack lines at a: where the fresh line (at the scarp's foot) and the old one (a few metres up the beach) run,
    /// metres inside the waterline; each is a band a metre or two wide, broken into stretches. They follow the scarp's
    /// foot by its broad octaves (the GPU's lines alike: the fine crumbling fades with its footprint).
    pub fn wrack_lines(&self, a: f32) -> [f32; 2] {
        let ds = self.scarp_foot(a);
        [ds - 0.55 + 0.35 * self.gn(a / 6.0, 4.1, 81.0), ds + 3.6 + self.gn(a / 11.0, 5.1, 84.0)]
    }

    /// The beach's height over the still water at d, a (the shader's `profile`); `stand` the island's level (None while
    /// it is being worked out: the berm's height at the vegetation line then).
    fn profile(&self, d: f32, a: f32, stand: Option<f32>) -> f32 {
        if d < 0.0 {
            let u = -d;
            return -(0.135 * u.min(3.0) + 0.055 * (u - 3.0).clamp(0.0, 14.0) + 0.022 * (u - 17.0).max(0.0));
        }
        let [ds, sh, w] = self.scarp(a);
        let t = (d - ds) / w;
        let lip = 0.135 * ds + sh;
        // (the face's rise and the apron fade out over the last 0.6 m to the waterline, so a slumped scarp's wide face
        // leaves no ledge there: the shader's `profile`)
        let wl = smooth(0.0, 0.6, d);
        let mut h = 0.135 * d.min(ds) + sh * smooth(-0.6, 1.0, t) * wl;
        // (the apron of fallen sand at its foot, gone at the lip: the shader's `profile`)
        if t < 1.0 {
            h += 0.18 * sh * (t.min(0.0) / 3.0).exp() * (0.4 + self.pv(a, 1.7, 627.0)) * (1.0 - smooth(-0.6, 1.0, t)) * wl;
        }
        // (the land's rise over the viewer's sand held under the eye, `rise`; the beach falling seaward kept)
        let held = |h: f32| match stand {
            Some(stand) => h.min(stand + (h - stand) * self.rise),
            None => h,
        };
        if d <= ds {
            return held(h);
        }
        let vl = self.vegetation_line(a);
        let berm = |x: f32| 0.03 * x.min(8.0) + 0.065 * (x - 8.0).clamp(0.0, 18.0);
        h += berm(d.clamp(ds, vl) - ds);
        let e = d - vl;
        if e > 0.0 {
            let hv = lip + berm(vl - ds);
            let Some(stand) = stand else { return hv };
            // the foredune: its face over 4.5 m, its crest hummocky along the shore and notched by blowouts
            let blow = 0.35 * smooth(0.55, 0.8, self.pv(a, 13.0, 29.0));
            let crest = (stand + 0.9 + 0.25 * self.pa(a, 9.0, 28.0) + 0.25 * self.pa(a, 27.0, 30.0) - blow).max(hv + 0.15);
            h = if e < 4.5 { hv + (crest - hv) * smooth(0.0, 4.5, e) } else { crest + (stand - crest) * smooth(4.5, 20.0, e) };
        }
        held(h)
    }

    /// The ground at (x, z) in the viewer's frame for an eye `eye` metres over the viewer's sand (`ground_y_at`).
    pub fn ground_y(&self, x: f32, z: f32, eye: f32) -> f32 {
        self.height(x, z) - self.stand - eye
    }

    /// Where a thing laid out as if the beach ran straight stands on the island's curved shore: (x, z) (the map's frame)
    /// is taken as `s` = metres up the beach from the viewer (against the sea's way) and `a` = metres along it, and set
    /// down `a` metres along the shore at the same distance inside the waterline as `s` puts it at the viewer, plus what
    /// `lift(a)` rises over `lift(0)` (the line it keeps to, as the vegetation line or the wrack line wander), the
    /// waterline's meander kept (`to_shore`). The ground point, and the turn of the shore's way there from the viewer's
    /// as (cos, sin) of a turn in (x, z) that carries the way along the shore at the viewer to the way there. At the
    /// viewer's a = 0 it is the point itself, unturned (but for `lift`).
    pub fn rolled(&self, x: f32, z: f32, lift: &dyn Fn(f32) -> f32) -> (f32, f32, [f32; 2]) {
        let (s, a) = (-(x * self.u[0] + z * self.u[1]), x * self.v[0] + z * self.v[1]);
        let d = self.water + s + lift(a) - lift(0.0) - self.meander(a) + self.m0;
        let (gx, gz) = self.to_ground(d, a);
        let (bx, bz) = self.to_ground(d, a + 0.5);
        let (cx, cz) = self.to_ground(d, a - 0.5);
        let (tx, tz) = (bx - cx, bz - cz);
        let n = (tx * tx + tz * tz).sqrt().max(1.0e-9);
        let (tx, tz) = (tx / n, tz / n);
        (gx, gz, [self.v[0] * tx + self.v[1] * tz, self.v[0] * tz - self.v[1] * tx])
    }

    /// The beach's height over the still water at ground point (x, z), metres: its profile and the dry sand's hummocks
    /// (the relief things lie on; the sand's centimetre relief and the small things on it left out).
    pub fn height(&self, x: f32, z: f32) -> f32 {
        let (d, a) = self.to_shore(x, z);
        let h = self.profile(d, a, Some(self.stand));
        if d < 3.0 {
            return h;
        }
        h + smooth(3.0, 6.0, d) * (0.07 * self.gn(x / 3.5, z / 3.5, 51.0) + 0.03 * self.gn(x / 1.2, z / 1.2, 52.0) + 0.012 * self.gn(x / 0.45, z / 0.45, 53.0))
    }

    /// An octave of wavelength `lam` at footprint `fp` as the shader keeps it with a released texel's four samples
    /// (`FloorScene::lod`): whole over two footprints, gone under one.
    fn lod(lam: f32, fp: f32) -> f32 {
        1.0 - smooth(0.5 * lam, lam, fp)
    }

    /// The lagoon's bed at ground point (x, z), u metres out from the waterline and a along the shore, its octaves
    /// band-limited to the footprint `fp` (the shader's `lag`): its depth under the still water (m), and its coral, weed
    /// and channel shares. The foreshore's slope running on to a shelf of sand 1.2-1.6 m deep whose wandering edge
    /// (35-75 m out) drops to the lagoon's basin 3-5.5 m deep, with broad undulations and sand shoals rising to about
    /// 1.3 m; a sand channel winding out toward a pass in the reef, patch reefs, weed beds where the sea grass grows
    /// (0.8-3 m), the reef flat a few decimetres deep from 75 m inside the reef's edge and the reef front falling away
    /// to the ocean past it.
    pub fn lagoon(&self, x: f32, z: f32, u: f32, a: f32, fp: f32) -> [f32; 4] {
        let mut dep = 0.135 * u.min(3.0) + 0.055 * (u - 3.0).clamp(0.0, 14.0) + 0.008 * (u - 17.0).clamp(0.0, 50.0);
        if u < 6.0 {
            return [dep, 0.0, 0.0, 0.0];
        }
        let edge = 55.0 + 40.0 * self.gn(x / 140.0, z / 140.0, 47.0) * Self::lod(140.0, fp);
        let basin = 4.2 + 2.0 * self.gn(x / 110.0, z / 110.0, 48.0) * Self::lod(110.0, fp);
        let deep = smooth(edge - 12.0, edge + 14.0, u);
        dep += (basin - dep) * deep;
        dep += smooth(12.0, 50.0, u) * (0.55 * self.gn(x / 70.0, z / 70.0, 31.0) + 0.25 * self.gn(x / 23.0, z / 23.0, 32.0));
        // (the shoals' threshold widened by the octaves the footprint drops, as the coral's and the weed's)
        let (l60, l21) = (Self::lod(60.0, fp), Self::lod(21.0, fp));
        let sh = self.gn(x / 60.0, z / 60.0, 49.0) * l60 + 0.4 * self.gn(x / 21.0, z / 21.0, 50.0) * l21;
        let sw = 0.35 * ((1.0 - l60) + 0.4 * (1.0 - l21));
        dep += (dep.min(1.3) - dep) * smooth(0.2 - sw, 0.45 + sw, sh) * deep;
        let ac = 70.0 + 30.0 * self.gn(u / 90.0, 0.3, 33.0) + 8.0 * self.gn(u / 25.0, 0.9, 34.0);
        let ch = smooth(1.0, 0.35, (a - ac).abs() / (9.0 + 6.0 * self.vn(u / 60.0, 1.1, 35.0))) * smooth(25.0, 70.0, u);
        dep += 1.6 * ch;
        // (every octave band-limited to the footprint; a threshold over octaves the footprint drops is widened by their
        // spread, about 0.35 of their amplitude, so the coral's and the weed's shares keep their mean far out)
        let warp = 9.0 * Self::lod(25.0, fp);
        let (wx, wz) = (x + warp * self.gn(x / 25.0, z / 25.0, 36.0), z + warp * self.gn(x / 25.0, z / 25.0, 37.0));
        let clus = smooth(-0.1, 0.5, self.gn(wx / 120.0, wz / 120.0, 38.0));
        let (l9, l35, l12) = (Self::lod(9.0, fp), Self::lod(3.5, fp), Self::lod(1.2, fp));
        let heads = self.gn(wx / 9.0, wz / 9.0, 39.0) * l9 + 0.55 * self.gn(wx / 3.5, wz / 3.5, 40.0) * l35 + 0.3 * self.gn(wx / 1.2, wz / 1.2, 41.0) * l12;
        let hw = 0.35 * ((1.0 - l9) + 0.55 * (1.0 - l35) + 0.3 * (1.0 - l12)) * (0.45 + 0.9 * clus);
        let mut coral = smooth(0.45 - hw, 0.75 + hw, heads * (0.45 + 0.9 * clus) + 0.3 * clus) * smooth(14.0, 35.0, u) * (1.0 - ch);
        let (l30, l8, l25) = (Self::lod(30.0, fp), Self::lod(8.0, fp), Self::lod(2.5, fp));
        // (the beds' edges ragged down to the tufts, 0.9 m, and crisp: the shader's `lag`)
        let l09 = Self::lod(0.9, fp);
        let wn = self.gn(wx / 30.0, wz / 30.0, 42.0) * l30 + 0.45 * self.gn(wx / 8.0, wz / 8.0, 43.0) * l8 + 0.25 * self.gn(wx / 2.5, wz / 2.5, 44.0) * l25 + 0.15 * self.gn(x / 0.9, z / 0.9, 59.0) * l09;
        let ww = 0.35 * ((1.0 - l30) + 0.45 * (1.0 - l8) + 0.25 * (1.0 - l25) + 0.15 * (1.0 - l09));
        let weed = smooth(0.28 - ww, 0.38 + ww, wn) * smooth(6.0, 18.0, u) * (1.0 - ch) * (1.0 - coral) * smooth(0.7, 1.0, dep) * (1.0 - smooth(2.6, 3.4, dep));
        dep -= coral * (0.6 + 0.9 * clus) * (dep / 2.5).min(1.0);
        let rr = BEACH_REEF_M;
        if u > rr - 75.0 {
            let rf = smooth(rr - 75.0, rr - 30.0, u);
            dep += (0.45 + 0.25 * self.gn(x / 12.0, z / 12.0, 45.0) * Self::lod(12.0, fp) - dep) * rf;
            let l6 = Self::lod(6.0, fp);
            let rw = 0.35 * (1.0 - l6);
            coral = coral.max(rf * smooth(-rw, 0.6 + rw, 0.6 + self.gn(x / 6.0, z / 6.0, 46.0) * l6));
            dep += (30.0 - dep) * smooth(rr, rr + 40.0, u);
        }
        [dep, coral, weed, ch]
    }

    /// The lagoon's water at ground point (x, z) (u, a, fp as `lagoon`) seen down a look whose refracted cosine is `ct`,
    /// as the host shows a water's bed (`weather::water_surface`; the shader's `body` over its `bedm`): the bed's mean
    /// albedo (wet coral sand, paler in the channel, dark coral heads and weed beds) through the light's way down (the
    /// sun's, `with_sun`) and up (Beer: a clear tropical water's per metre), the deep water's own body where it fades.
    /// Pale aqua over the sand flats, turquoise, blue over the deeper floor, dark patches over the reefs and the weed,
    /// the reef flat's bright band, the ocean's deep blue past it.
    pub fn body_at(&self, x: f32, z: f32, u: f32, a: f32, fp: f32, ct: f32) -> Vec3f {
        let [dep, coral, weed, ch] = self.lagoon(x, z, u, a, fp);
        let lc = v3(self.lc);
        let bed = (vec3f(0.52, 0.47, 0.37) * ((1.0 + 0.12 * ch) * (1.0 - coral - weed)) + vec3f(0.16, 0.14, 0.09) * coral + vec3f(0.03, 0.05, 0.03) * weed) * lc;
        let path = dep / self.sun_ct + dep / ct.max(0.05);
        let tr = vec3f((-0.36 * path).exp(), (-0.068 * path).exp(), (-0.028 * path).exp());
        let deep = vec3f(0.0025, 0.02, 0.085) * lc;
        (vec3f(bed.x * tr.x, bed.y * tr.y, bed.z * tr.z) + vec3f(deep.x * (1.0 - tr.x), deep.y * (1.0 - tr.y), deep.z * (1.0 - tr.z))) * 1.608
    }

    /// The wind's patches on the lagoon at (x, z) (cat's paws): the chop stronger in drifting patches 3-20 m across,
    /// glassy lanes between, 0.3..1.55; its octaves band-limited to `fp` (the shader's `gust`, which the caustics take).
    pub fn gust(&self, x: f32, z: f32, fp: f32) -> f32 {
        let g = self.gn(x / 11.0, z / 11.0, 181.0) * Self::lod(11.0, fp) + 0.55 * self.gn(x / 3.7, z / 3.7, 182.0) * Self::lod(3.7, fp) + 0.25 * self.gn(x / 1.3, z / 1.3, 183.0) * Self::lod(1.3, fp);
        0.3 + 1.25 * smooth(-0.45, 0.55, g)
    }

    /// The shader's value hash at lattice point (i, j), layer k (`fh`), 0..1.
    fn fh(&self, i: f32, j: f32, k: f32) -> f32 {
        let p = self.hash3(i, j, k, [0.1031; 3]);
        Self::fract((p[0] + p[1]) * p[2])
    }

    /// Wave i of the lagoon's wind sea for a wind of `u` m/s blowing toward `wd` (x, z, unit): [x, z of its direction,
    /// wavenumber, amplitude (m), phase]. Its wavelength in the i-th of BEACH_WIND_WAVES equal steps of the logarithm
    /// from BEACH_WAVE_MIN_M to four times the peak's (somewhere in its step), its amplitude the JONSWAP spectrum's
    /// over that step (S(w) over the fetch: alpha 0.076 (U^2 / F g)^0.22, peak 22 (g^2 / U F)^(1/3), gamma 3.3; taken
    /// to the wavenumber, a = (S(w) w dln k)^(1/2)), its direction off the wind a Gaussian of the cos^2s spread's width
    /// (2 / s)^(1/2). The shader builds the same waves from the same hash inline (its loop over the 40 waves, in the bed's block of the
    /// fragment). No wind: no wave.
    pub(crate) fn sea_wave(&self, i: usize, u: f32, wd: [f32; 2]) -> [f32; 5] {
        let g = 9.81f32;
        let fi = i as f32;
        let (r1, r2, r3, r4) = (self.fh(fi, 1.0, 601.0), self.fh(fi, 2.0, 601.0), self.fh(fi, 3.0, 601.0), self.fh(fi, 4.0, 601.0));
        let wp = 22.0 * (g * g / (u.max(0.3) * self.fetch)).cbrt();
        let lmax = (4.0 * std::f32::consts::TAU * g / (wp * wp)).max(0.5);
        let alpha = 0.076 * (u * u / (self.fetch * g)).powf(0.22);
        let dl = (lmax / BEACH_WAVE_MIN_M).ln() / BEACH_WIND_WAVES as f32;
        let k = std::f32::consts::TAU / (BEACH_WAVE_MIN_M.ln() + (fi + r1) * dl).exp();
        let w = (g * k).sqrt();
        let e = (w - wp) / (if w <= wp { 0.07 } else { 0.09 } * wp);
        let s = alpha * g * g * w.powi(-5) * (-1.25 * (wp / w).powi(4)).exp() * 3.3f32.powf((-0.5 * e * e).exp());
        let amp = if u >= 0.3 { (s * w * dl).sqrt() } else { 0.0 };
        let spread = if w <= wp { 10.0 } else { (10.0 * (w / wp).powf(-2.5)).max(2.0) };
        let th = (2.0 / spread).sqrt() * (-2.0 * r2.max(1.0e-6).ln()).sqrt() * (std::f32::consts::TAU * r3).cos();
        let (sn, cs) = th.sin_cos();
        [wd[0] * cs - wd[1] * sn, wd[0] * sn + wd[1] * cs, k, amp, std::f32::consts::TAU * r4]
    }

    /// The lagoon's waves for the sea's heading `h` (radians): BEACH_SWELLS low swells that cross the reef, crests
    /// along the shore (5-13 m, 1-3 cm high), and the wind sea (`sea_wave`) round the trade wind (toward the heading +
    /// 160 degrees: along the shore and onto it); [x, z of its direction, wavenumber, amplitude (m), phase, 1 for the
    /// wind's]. With them the variance per axis of the swells' slopes and of the wind's (its waves' and the
    /// capillaries' under them: Cox and Munk's for the wind, BEACH_LAGOON_SLOPES of it in the lagoon), what the ocean
    /// adds past the reef, the variance of the Jacobian's trace the wind waves give, and the height arriving at the reef.
    fn make_waves(&mut self, h: f32) {
        use std::f32::consts::{PI, TAU};
        let mut waves: Vec<[f32; 7]> = Vec::with_capacity(BEACH_SWELLS + BEACH_WIND_WAVES);
        let (mut swell, mut wind, mut trace) = (0.0f32, 0.0f32, 0.0f32);
        for i in 0..BEACH_SWELLS {
            let fi = i as f32;
            let az = h + PI + (self.fh(fi, 6.0, 602.0) + self.fh(fi, 7.0, 602.0) - 1.0) * 0.9;
            let k = TAU / ((5.0 + 8.0 * self.fh(fi, 5.0, 602.0)) * self.swell[0]);
            let amp = (0.012 + 0.016 * self.fh(fi, 8.0, 602.0)) * self.swell[1];
            swell += 0.25 * (k * amp) * (k * amp);
            waves.push([az.sin(), -az.cos(), k, amp, TAU * self.fh(fi, 9.0, 602.0), 0.0, 0.0]);
        }
        if self.wind >= 0.3 {
            let az = h + 160f32.to_radians();
            let kp = (22.0 * (9.81f32 * 9.81 / (self.wind * self.fetch)).cbrt()).powi(2) / 9.81;
            for i in 0..BEACH_WIND_WAVES {
                let [dx, dz, k, amp, phase] = self.sea_wave(i, self.wind, [az.sin(), -az.cos()]);
                let foam = 1.0 - smooth((BEACH_FOAM_KP - 1.0) * kp, (BEACH_FOAM_KP + 1.0) * kp, k);
                wind += 0.25 * (k * amp) * (k * amp);
                trace += 0.5 * (foam * k * amp) * (foam * k * amp);
                waves.push([dx, dz, k, amp, phase, 1.0, foam]);
            }
        }
        let cm = 0.5 * (0.003 + 0.00512 * self.wind);
        self.micro = (BEACH_LAGOON_SLOPES * cm - wind).max(0.2 * cm);
        self.ocean = (cm - wind - self.micro).max(0.0) + (1.0 - BEACH_LAGOON_SLOPES) * cm;
        self.chop_var = BEACH_CHOP * BEACH_CHOP * trace;
        let ws = 0.21 * self.wind * self.wind / 9.81;
        self.reef_h = (BEACH_SWELL_M * BEACH_SWELL_M + ws * ws).sqrt();
        (self.waves, self.all_swell, self.all_wind) = (waves, swell, wind + self.micro);
    }

    /// The share of a texel whose surface folds into whitecaps: under BEACH_FOAM_J, soft over BEACH_FOAM_SOFT, for a
    /// Jacobian `j` the resolved waves give and `var`, the variance the rest add to it (a Gaussian about it).
    fn whitecap(j: f32, var: f32) -> f32 {
        normal_cdf_pdf((BEACH_FOAM_J - j) / (var + BEACH_FOAM_SOFT * BEACH_FOAM_SOFT).sqrt()).0
    }

    /// The whitecaps' share of the open ocean for the wind (Monahan and O'Muircheartaigh 1980: 3.84e-6 U^3.41).
    fn ocean_caps(&self) -> f32 {
        (3.84e-6 * self.wind.powf(3.41)).min(0.3)
    }

    /// The whitecaps' mean share u metres out from the waterline (the lagoon's from its waves' compression, the
    /// ocean's past the reef), where the waves are not resolved (a held bake).
    pub fn whitecaps_mean(&self, u: f32) -> f32 {
        let ocean = smooth(BEACH_REEF_M + 5.0, BEACH_REEF_M + 60.0, u);
        let lagoon = BEACH_FAR_CAPS * Self::whitecap(1.0, self.chop_var) * smooth(0.0, 8.0, u);
        lagoon + (self.ocean_caps().max(lagoon) - lagoon) * ocean
    }

    /// The deviation of the Jacobian's trace the lagoon's waves give at the wind patches' 1: the shader's far
    /// whitecaps take it (its near ones build the waves themselves, in the shader's loop over the 40 waves).
    pub fn chop_deviation(&self) -> f32 {
        self.chop_var.sqrt()
    }

    /// The lagoon's normal at ground point (x, z), u metres out from the waterline, for a texel whose footprint there is
    /// `foot` along the look and `side` across it: the swells and the wind waves (`make_waves`, the wind's raised and
    /// calmed by the wind's patches, `gust`), their crests wandering (a slow warp of the place), each band-limited to the
    /// footprint along its own direction (a grazing look's footprint is a long strip: the proof's third fix, the host's
    /// rule `FloorModel::ripple_normal`); calming over the swash's last two metres, rougher on the ocean past the reef.
    /// With it the variance per axis of the slopes it leaves out (the waves the band limit took, how much the kept ones
    /// turn over the footprint, the capillaries'), which the host's mirror spreads its facets by (`mirror_lobe`, whose
    /// facets count by the area they show the eye: the proof's first fix) and its glitter its lobe (`glitter`, masked by
    /// Smith's: the second). And the variance of all the slopes there, which the glitter's masking takes: the wind
    /// waves' raised and calmed as their patch does, calming over the swash, the ocean's past the reef. And the share
    /// of the texel in whitecaps: where the wind waves' choppy displacement (BEACH_CHOP) compresses the surface until
    /// its Jacobian folds under BEACH_FOAM_J (the resolved waves' Jacobian, the rest's spread about it, `whitecap`), so
    /// they gather on the crests of the waves the texel resolves and in the wind's patches; past the reef the open
    /// ocean's share for the wind as well (`ocean_caps`), in the wind's patches.
    pub(crate) fn sea_normal(&self, x: f32, z: f32, foot: f32, side: f32, u: f32) -> (Vec3f, f32, f32, f32) {
        let r = (x * x + z * z).sqrt();
        let (vx, vz) = if r > 0.0 { (x / r, z / r) } else { (0.0, 1.0) };
        let g = self.gust(x, z, (foot * side).sqrt());
        // (the crests wander over metres and bend and break at their own scale, as wind ripples are short-crested: a
        // warp of some 4 cm over 0.3 m and 2 cm over 0.13 m; the 40 single plane waves alone crossed into a regular
        // lattice, which drew the shader's sun's net from standing as an even grey cross-hatch and this mirror's
        // ripples as a weave; the shader's `pw` alike)
        // (each faded out where the footprint along the look passes it: else it shifts the kept longer waves at random
        // from texel to texel, a grain; their noises worked only where they are kept)
        let (k3, k1) = (0.12 * Self::lod(0.3, foot), 0.06 * Self::lod(0.13, foot));
        let mut wx = x + 0.9 * self.gn(x / 5.0, z / 5.0, 131.0);
        let mut wz = z + 0.9 * self.gn(x / 5.0, z / 5.0, 132.0);
        if k3 > 0.0 {
            wx += k3 * self.gn(x / 0.3, z / 0.3, 133.0);
            wz += k3 * self.gn(x / 0.3, z / 0.3, 134.0);
        }
        if k1 > 0.0 {
            wx += k1 * self.gn(x / 0.13, z / 0.13, 135.0);
            wz += k1 * self.gn(x / 0.13, z / 0.13, 136.0);
        }
        let (mut gx, mut gz, mut left) = (0.0f32, 0.0f32, self.micro * g * g);
        // (the choppy displacement's derivatives, the trace's variance the texel leaves unresolved)
        let (mut jxx, mut jzz, mut jxz, mut jleft) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        // (the slopes' covariance the texel's mean keeps of the waves it does not resolve)
        let (mut rxx, mut rzz, mut rxz, mut rlen) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        for &[dx, dz, k, amp, phase, wind, foam] in &self.waves {
            let amp = if wind > 0.5 { amp * g } else { amp };
            let (a, c) = (dx * vx + dz * vz, dx * vz - dz * vx);
            let f = ((a * foot) * (a * foot) + (c * side) * (c * side)).sqrt();
            let weight = if f > 0.0 { smooth(RIPPLE_GONE, RIPPLE_FULL, std::f32::consts::TAU / (k * f)) } else { 1.0 };
            let turn = k * f;
            let ka = k * amp;
            left += 0.25 * ka * ka * ((1.0 - weight * weight) + weight * weight * (turn * turn).min(2.0));
            // (a wave the texel does not resolve is not gone from its mean: the mean of a sine of random phase over a
            // footprint f along it keeps the box's attenuation, its variance about 1 / (1 + 3.3 (f / wavelength)^2) of
            // the wave's (sinc^2 and its mean beyond the first zero); what the band limit dropped of that is the texel
            // mean's own wander, a tilt that differs from texel to texel)
            let x = f * k / std::f32::consts::TAU;
            let res = 0.5 * ka * ka * (1.0 / (1.0 + 3.3 * x * x) - weight * weight).max(0.0);
            rxx += res * dx * dx;
            rzz += res * dz * dz;
            rxz += res * dx * dz;
            rlen += res * std::f32::consts::TAU / k;
            if wind > 0.5 {
                jleft += 0.5 * (foam * ka) * (foam * ka) * (1.0 - weight * weight);
            }
            if weight > 0.0 {
                let (sn, cs) = (k * (dx * wx + dz * wz) + phase).sin_cos();
                let slope = weight * ka * cs;
                gx += slope * dx;
                gz += slope * dz;
                if wind > 0.5 {
                    // (the height is a sum of amp sin: the displacement amp cos along the wave, its crests close up)
                    let s = foam * weight * ka * sn;
                    jxx += s * dx * dx;
                    jzz += s * dz * dz;
                    jxz += s * dx * dz;
                }
            }
        }
        // the wave texture under the footprint (the middle distance's, which the band limit had left smooth): the texel
        // means' wander, as a pair of noises on a lattice of the texel's own footprint (along the look and across it),
        // so each texel draws its own and neighbours differ, shaped to the covariance it keeps; it is no longer part of
        // what the texel's facets spread about its mean
        if rxx + rzz > 0.0 && foot > 0.0 && side > 0.0 {
            // (the value noise's mean variance on its lattice is 0.046: these are near unit. Along the look a cell is the
            // footprint; across it, round the eye, the crests' length of the waves the texel leaves (BEACH_CREST_WAVES of
            // their wavelengths, weighted by what each leaves) where that is longer than the footprint across (the far
            // water's dashes), the footprint where not: by the peak's wavelength alone, 2.5 of it, the dashes ran on
            // 60-170 texels and drew the middle distance as brushed streaks)
            let crest = BEACH_CREST_WAVES * rlen / (rxx + rzz);
            // (round the eye, the angle's cut where it comes round moved to the land side, the look away from the sea:
            // at a look along -x it had lain over the lagoon for some headings, a seam down one column. A whole turn
            // added below the land's angle keeps the lattice where the map's columns fall on it, so the texels' pattern
            // is the same everywhere else)
            let land = (-self.u[1]).atan2(-self.u[0]);
            let a0 = z.atan2(x);
            let ang = if a0 < land { a0 + std::f32::consts::TAU } else { a0 };
            let (la, lc) = (r / foot, r * ang / side.max(crest));
            // (each noise over its deviation at the place on its lattice it is read: the texels fall on the lattice at
            // the same offsets row after row, near the cells' middles, where the corners' mean leaves 0.144 of the
            // 0.2145 the lattice's mean has, and the wander had kept 0.45 of the variance it stands for)
            let q = |f: f32| f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
            let (ua, uc) = (q(la - la.floor()), q(lc - lc.floor()));
            let sd = 0.288_675_13 * (((1.0 - ua) * (1.0 - ua) + ua * ua) * ((1.0 - uc) * (1.0 - uc) + uc * uc)).sqrt();
            let n1 = (self.vn(la, lc, 141.0) - 0.5) / sd;
            let n2 = (self.vn(la, lc, 142.0) - 0.5) / sd;
            let l11 = rxx.max(0.0).sqrt();
            let l21 = if l11 > 0.0 { rxz / l11 } else { 0.0 };
            let l22 = (rzz - l21 * l21).max(0.0).sqrt();
            gx += l11 * n1;
            gz += l21 * n1 + l22 * n2;
            left = (left - 0.5 * (rxx + rzz)).max(0.0);
        }
        let calm = smooth(0.0, 1.85, u);
        let past = smooth(BEACH_REEF_M + 5.0, BEACH_REEF_M + 60.0, u);
        let ocean = self.ocean * past;
        let rough = left * calm * calm + ocean;
        let all = (self.all_swell + self.all_wind * g * g) * calm * calm + ocean;
        let l = BEACH_CHOP * calm;
        let j = (1.0 - l * jxx) * (1.0 - l * jzz) - (l * jxz) * (l * jxz);
        let caps = Self::whitecap(j, l * l * jleft) * smooth(0.0, 8.0, u);
        let caps = caps + ((self.ocean_caps() * g * g).min(1.0) - caps).max(0.0) * past;
        (vec3f(-gx * calm, 1.0, -gz * calm).normalize(), rough, all, caps)
    }

    /// One puff of the reef's white water in the `layer`-th row of cells along the reef's ring (0: the big ones, cells
    /// of BEACH_PUFF_M[0]; 1: the small ones on their outline, cells of BEACH_PUFF_M[1]), the i-th cell's, for a heap
    /// `top0` metres high whose big puffs' outline stands `under` at the cell's middle (the small ones' seat; unused for
    /// the big): [its centre along the arc (m), its centre's height (m), its radius along the arc, up, and how far its
    /// centre stands toward the eye (m)], or None where the small row has a gap. The big ones' tops stand 0.75-1.3 of
    /// top0, the small ones rise 0.1-0.75 m (by the heap's size) over the big ones' outline, many taller than wide: the
    /// plumes (the shader's `puff`).
    fn reef_puff(&self, layer: usize, i: f32, top0: f32, under: f32) -> Option<[f32; 5]> {
        let s = BEACH_PUFF_M[layer];
        let k = 611.0 + 10.0 * layer as f32;
        let (r1, r2, r3, r4, r5) = (self.fh(i, 1.0, k), self.fh(i, 2.0, k), self.fh(i, 3.0, k), self.fh(i, 4.0, k), self.fh(i, 5.0, k));
        let c = (i + 0.15 + 0.7 * r1) * s;
        if layer == 0 {
            let sz = (top0 / 1.2).clamp(0.5, 1.2);
            let rx = s * (0.25 + 0.4 * r2 * r2) * sz;
            let ry = rx * (0.35 + 0.45 * r3);
            Some([c, top0 * (0.8 + 0.35 * r4) - ry, rx, ry, (r5 - 0.5) * 0.6 * rx])
        } else {
            if self.fh(i, 6.0, k) > 0.9 {
                return None;
            }
            let sz = top0.clamp(0.4, 1.2);
            let rx = s * (0.35 + 0.35 * r2) * sz;
            let ry = rx * (0.8 + 0.9 * r3);
            Some([c, under - 0.45 * ry + 0.35 * ry * r4, rx, ry, 0.25 + 0.2 * r5])
        }
    }

    /// The big puffs' outline at `arc` for a heap `top0` high, over the white wall under them (0.7 of top0; the
    /// shader's `hbig`).
    fn reef_big(&self, arc: f32, top0: f32) -> f32 {
        let c0 = (arc / BEACH_PUFF_M[0]).floor();
        let mut top = 0.7 * top0;
        for i in [c0 - 1.0, c0, c0 + 1.0] {
            if let Some([c, yc, rx, ry, _]) = self.reef_puff(0, i, top0, 0.0) {
                let dx = (arc - c) / rx;
                if dx.abs() < 1.0 {
                    top = top.max(yc + ry * (1.0 - dx * dx).sqrt());
                }
            }
        }
        top
    }

    /// The outline of the reef's white water at `arc` for a heap `top0` high: the big puffs' (`reef_big`), then the
    /// small ones' over it; each row faded to its mean outline where the texel, `fh` m along the arc, does not resolve
    /// its puffs (BEACH_PUFF_SEEN; the shader's `heap`).
    fn reef_heap(&self, arc: f32, top0: f32, fh: f32) -> f32 {
        let kb = 1.0 - smooth(BEACH_PUFF_SEEN[0].0, BEACH_PUFF_SEEN[0].1, fh);
        let ks = 1.0 - smooth(BEACH_PUFF_SEEN[1].0, BEACH_PUFF_SEEN[1].1, fh);
        let mut top = 0.95 * top0;
        if kb > 0.0 {
            top += (self.reef_big(arc, top0) - top) * kb;
        }
        let mut small = top;
        if ks > 0.0 {
            let c0 = (arc / BEACH_PUFF_M[1]).floor();
            for i in [c0 - 1.0, c0, c0 + 1.0] {
                let under = self.reef_big((i + 0.5) * BEACH_PUFF_M[1], top0);
                if let Some([c, yc, rx, ry, _]) = self.reef_puff(1, i, top0, under) {
                    let dx = (arc - c) / rx;
                    if dx.abs() < 1.0 {
                        small = small.max(yc + ry * (1.0 - dx * dx).sqrt());
                    }
                }
            }
        }
        top + ks * (small - top) + (1.0 - ks) * 0.15 * top0.clamp(0.4, 1.2)
    }

    /// How the sun lights a face of the reef's white water of normal `n` (the ring's frame: along the arc, up, toward
    /// the island's middle) relative to the level ground it is lit as, for the sun `l` in that frame: foam scatters
    /// light through itself, so its faces turned from the sun are not as dark as a solid's (a cosine wrapped by
    /// BEACH_SURF_WRAP), and the sky and the white round it (BEACH_SURF_SKY of the light) light what faces up a little
    /// more than what faces down (the shader's `flit`).
    fn reef_face(n: [f32; 3], l: [f32; 3]) -> f32 {
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1.0e-6);
        let (nx, ny, nz) = (n[0] / len, n[1] / len, n[2] / len);
        let flat = (l[1] + BEACH_SURF_WRAP) / (1.0 + BEACH_SURF_WRAP);
        let cosine = ((nx * l[0] + ny * l[1] + nz * l[2] + BEACH_SURF_WRAP) / (1.0 + BEACH_SURF_WRAP)).max(0.0);
        (1.0 - BEACH_SURF_SKY) * cosine / flat.max(1.0e-3) + BEACH_SURF_SKY * (0.8 + 0.2 * ny)
    }

    /// How the sun lights the reef's white water at (arc, y) (y m over the still water) relative to the level ground,
    /// for the sun `l` in the ring's frame (`reef_face`): the face of the front-most puff the look meets there
    /// (`reef_puff`), or the white wall under them (facing the eye, tilted up a little, its foot in the puffs' shade).
    /// Its mean where the texel, `fh` m along the arc, does not resolve the puffs (the shader's `plit`).
    fn reef_lit(&self, arc: f32, y: f32, top0: f32, fh: f32, l: [f32; 3]) -> f32 {
        let kb = 1.0 - smooth(BEACH_PUFF_SEEN[0].0, BEACH_PUFF_SEEN[0].1, fh);
        if !self.sun_lit || !(l[1] > 0.02) || !(kb > 0.0) {
            return BEACH_SURF_LIT_MEAN;
        }
        let ks = 1.0 - smooth(BEACH_PUFF_SEEN[1].0, BEACH_PUFF_SEEN[1].1, fh);
        let wall = Self::reef_face([0.0, 0.25, 0.97], l) * (0.8 + 0.2 * (y / (0.7 * top0).max(1.0e-3)).clamp(0.0, 1.0));
        // the front-most puff containing (arc, y): its normal, by rows (the big ones alone, then with the small)
        let mut front = f32::MIN;
        let meet = |p: Option<[f32; 5]>, front: &mut f32| -> Option<[f32; 3]> {
            let [c, yc, rx, ry, zc] = p?;
            let (dx, dy) = ((arc - c) / rx, (y - yc) / ry);
            let q = dx * dx + dy * dy;
            if !(q < 1.0) {
                return None;
            }
            let dz = (1.0 - q).sqrt();
            let z = zc + rx * dz;
            if z > *front {
                *front = z;
                Some([dx / rx, dy / ry, dz / rx])
            } else {
                None
            }
        };
        let mut n_big = None;
        let c0 = (arc / BEACH_PUFF_M[0]).floor();
        for i in [c0 - 1.0, c0, c0 + 1.0] {
            if let Some(n) = meet(self.reef_puff(0, i, top0, 0.0), &mut front) {
                n_big = Some(n);
            }
        }
        let mut n_all = n_big;
        if ks > 0.0 {
            let c1 = (arc / BEACH_PUFF_M[1]).floor();
            for i in [c1 - 1.0, c1, c1 + 1.0] {
                let under = self.reef_big((i + 0.5) * BEACH_PUFF_M[1], top0);
                if let Some(n) = meet(self.reef_puff(1, i, top0, under), &mut front) {
                    n_all = Some(n);
                }
            }
        }
        let big = n_big.map_or(wall, |n| Self::reef_face(n, l));
        let all = n_all.map_or(wall, |n| Self::reef_face(n, l));
        BEACH_SURF_LIT_MEAN + kb * (big + ks * (all - big) - BEACH_SURF_LIT_MEAN)
    }

    /// The breakers on the reef's edge along `d` (unit, below the horizon) seen side-on from an eye `eye_w` metres over
    /// the still water, for a lookup `texel` radians wide: (their cover, how high up the breaker the look meets it, 0..1,
    /// how the sun lights it relative to the level ground). The white water thrown up where each set breaks
    /// (`reef_set`: sets some 70 m long) is a heap of puffs, as Ningaloo's reef surf shows it from the shore at the same
    /// scale: big round puffs 1.5-3 m across whose tops stand 0.75-1.3 of the heap's height (about the set's, towering
    /// where a peak plunges) over a wall of white water, small puffs and plumes on their outline, each lit by the sun on
    /// its own face (`reef_lit`), a little spray over it, and the bores of the sets before running on over the flat
    /// under it (a smooth white stripe 2-3 px tall at the eye's distance, lit as level ground, where the photograph's
    /// surf is shaded, ragged heaps of 4-10 px at a 8192 map's 22.8 px/deg); the share of the texel's height it covers.
    pub fn surf(&self, d: Vec3f, eye_w: f32, texel: f32) -> (f32, f32, f32, f32) {
        if !(self.reef_h > 0.0) {
            return (0.0, 0.0, 1.0, 1.0);
        }
        let s = (-d.y).min(1.0);
        let h = (d.x * d.x + d.z * d.z).sqrt();
        if !(s > 0.0 && h > 0.0) {
            return (0.0, 0.0, 1.0, 1.0);
        }
        // where the look's track leaves the reef's ring round the island's middle c
        let rr = BEACH_ISLAND_M + BEACH_REEF_M + 2.0;
        let (cx, cz) = (-self.u[0] * (BEACH_ISLAND_M - self.water), -self.u[1] * (BEACH_ISLAND_M - self.water));
        let (hx, hz) = (d.x / h, d.z / h);
        let b = hx * cx + hz * cz;
        let disc = b * b - (cx * cx + cz * cz) + rr * rr;
        if !(disc > 0.0) {
            return (0.0, 0.0, 1.0, 1.0);
        }
        let t0 = b + disc.sqrt();
        let (px, pz) = (hx * t0 - cx, hz * t0 - cz);
        let (pu, pv) = (px * self.u[0] + pz * self.u[1], px * self.v[0] + pz * self.v[1]);
        let arc = rr * pv.atan2(pu);
        let (hl, mut ub) = self.reef_set(arc);
        // (where this stretch's set crosses unbroken there is no crest, but the bores of the bigger sets before it still
        // run on over the flat from where those broke: the stretch's biggest set's break)
        let mut crest = 1.0;
        if !(ub > 0.0) {
            ub = self.reef_break(self.reef_h * 1.2 * (0.85 + 0.3 * self.vn(arc / 9.0, 2.62, 262.0)), arc);
            crest = 0.0;
            if !(ub > 0.0) {
                return (0.0, 0.0, 1.0, 1.0);
            }
        }
        // (the crest stands where its set breaks, up to 40 m out past the reef's edge, where its white water starts)
        let rb = BEACH_ISLAND_M + ub + 2.0;
        let t = b + (b * b - (cx * cx + cz * cz) + rb * rb).max(0.0).sqrt();
        let y = eye_w - s / h * t;
        // (a texel whose middle lies under the water at the crest still has its upper part on it; one wholly under it
        // may still meet the bores nearer, which stand over the water there: none where the texel lies wholly under it
        // already at the nearest bore's ring)
        let fpy = (t * texel).max(0.002);
        let rn = (rb - 102.0).max(BEACH_ISLAND_M + BEACH_REEF_M - 95.0);
        let tn = b + (b * b - (cx * cx + cz * cz) + rn * rn).max(0.0).sqrt();
        if eye_w - s / h * tn + 0.5 * (tn * texel).max(0.002) < 0.0 {
            return (0.0, 0.0, 1.0, 1.0);
        }
        let sets = smooth(0.3, 0.75, self.vn(arc / 70.0, 2.3, 261.0));
        // the heap's height: about the set's, varying over some 7 m; its outline the puffs' (`reef_heap`), the texel's
        // footprint along the arc the same as up (the map's texels are square)
        // the plunging peaks (`reef_peel`): beside Ningaloo at the same scale a peak is no tall mound but a wave peeling
        // one way: its broken white towering where the lip lands (up to 1.9 times the heap, falling back over 6 m), and
        // on the other side the unbroken shoulder, a dark blue-green face 4-10 m long tapering to the water, a thin white
        // lip along its top that curls over and hangs down where it lands, the tube under it in shade; the heap rises
        // again from 0.85 of the shoulder to 2 m past its end (the shader's `surf` alike)
        let (peel, tw, wm) = self.reef_peel(arc);
        let hf = peel.map_or(0.0, |(ps, ls, hm)| hl * hm * (1.0 - ps / ls).max(0.0) * (1.0 + 0.5 * ps / ls));
        let top0 = hl * (0.75 + 0.5 * self.vn(arc / 7.0, 3.3, 264.0)) * tw;
        let topw = self.reef_heap(arc, top0, fpy) * wm;
        let top = topw.max(hf);
        // (the share of the texel's height, t x texel at the ring, the breaker covers: a breaker lower than the texel is
        // tall still covers what of it it does, so a thin line of surf keeps its white over a far texel)
        let mut inside = crest * ((y + 0.5 * fpy).min(top) - (y - 0.5 * fpy).max(0.0)).max(0.0) / fpy;
        let mut high = (y / topw.max(1.0e-3)).clamp(0.0, 1.0);
        // the sun in the ring's frame at the crest: along the arc (the way it grows), up, toward the island's middle
        // (the eye's side)
        let pl = (px * px + pz * pz).sqrt().max(1.0e-6);
        let (tx, tz) = ((pu * self.v[0] - pv * self.u[0]) / pl, (pu * self.v[1] - pv * self.u[1]) / pl);
        let [sx, sy, sz] = self.sun;
        let l = [sx * tx + sz * tz, sy, -(sx * px + sz * pz) / pl];
        let mut shade = 1.0;
        let mut light = BEACH_SURF_LIT_MEAN;
        if let Some((ps, ls, hm)) = peel.filter(|_| y > topw && hf > 0.0) {
            // on the shoulder's face: the lip along its top, thinning along the shoulder, its white gone within half the
            // shoulder past the curl; never under half the texel, its white then its mean; where it lands it hangs down
            // over half the face (over the shoulder's first quarter, 1.2-3 m) with the tube under it in its shade (the
            // shader's alike)
            let (q, hh) = (ps / ls, hl * hm);
            let lc = (0.25 * ls).clamp(1.2, 3.0);
            let lw = 0.12 * hh * (1.0 - q) + 0.5 * hh * (1.0 - ps / lc).max(0.0).powi(2);
            let lwe = lw.max(0.5 * fpy);
            // (its white's share, edge, fade and cover under the texel taken alike: the white mixes in by
            // smooth(0, 0.35, high), so high is that share through the smoothstep's inverse)
            let share = smooth(hf - 1.15 * lwe, hf - lwe, y) * (1.0 - smooth(0.0, 0.5, q - 0.5 * lc / ls)) * lw / lwe;
            high = 0.35 * (0.5 - ((1.0 - 2.0 * share.clamp(0.0, 1.0)).asin() / 3.0).sin());
            shade = 0.5 + 0.5 * smooth(0.0, 1.5 * lc, ps);
            if self.sun_lit && sy > 0.02 {
                light = Self::reef_face([0.0, 0.6, 0.8], l);
            }
        } else if inside > 0.0 {
            light = self.reef_lit(arc, y.clamp(0.0, topw), top0, fpy, l);
        }
        // the white water's own grain: thin places and folds turned in, where the water shows through it grey; each wall
        // its own, at its own height and footprint
        light *= self.foam_grain(arc, y, fpy);
        // the bores: the broken waves of the sets before run on over the flat as walls of tumbling white water, one
        // every 22-30 m behind the break, lower the farther they have run; seen from the beach they stand under the crest
        // as the lower half of the white band, so the reef's white runs on between the sets (the shader's `surf`). They
        // die where the reef flat gives way to the lagoon's deep water (fading from REEF - 35 m to none at REEF - 65 m).
        // Laid far to near: each nearer one covers what stands behind it; a wall facing the eye, its foot in shade. Where
        // a set breaks, Ningaloo shows its white heap over open blue water and under that a second, spent line far in:
        // the first two stand only in the lulls, and the third is that spent line, the white water of a bigger set before
        // run on 70-100 m over the flat, low and ragged, dying over the flat's back edge (REEF - 95 m to REEF - 75 m)
        let bore = if self.sun_lit && sy > 0.02 { Self::reef_face([0.0, 0.3, 1.0], l) } else { BEACH_SURF_LIT_MEAN };
        for bi in [1.0f32, 2.0, 3.0] {
            let (rk, hs) = if bi > 2.5 {
                let rk = rb - 70.0 - 30.0 * self.vn(arc / 31.0, 7.1, 267.0);
                (rk, 0.32 * smooth(BEACH_REEF_M - 95.0, BEACH_REEF_M - 75.0, rk - BEACH_ISLAND_M))
            } else {
                let rk = rb - bi * (22.0 + 8.0 * self.vn(arc / 23.0, 4.1 + bi, 267.0));
                (rk, 0.55 * (-0.45 * bi).exp() * smooth(BEACH_REEF_M - 65.0, BEACH_REEF_M - 35.0, rk - BEACH_ISLAND_M) * (1.0 - crest))
            };
            let tk = b + (b * b - (cx * cx + cz * cz) + rk * rk).max(0.0).sqrt();
            let yk = eye_w - s / h * tk;
            let hk = hs * self.reef_h * (0.6 + 0.8 * self.vn(arc / 5.0, 4.7 + bi, 268.0)) * (0.7 + 0.3 * self.vn(arc / 1.2, 5.3 + bi, 270.0));
            let fk = (tk * texel).max(0.002);
            let ik = ((yk + 0.5 * fk).min(hk) - (yk - 0.5 * fk).max(0.0)).max(0.0) / fk;
            let ni = ik + (1.0 - ik) * inside;
            let share = ik / ni.max(1.0e-4);
            let hb = (yk / hk.max(1.0e-3)).clamp(0.0, 1.0);
            high += (0.5 + 0.5 * hb - high) * share;
            if share > 0.0 {
                light += (bore * (0.8 + 0.2 * hb) * self.foam_grain(arc + 37.0 * bi, yk, fk) - light) * share;
            }
            inside = ni;
        }
        let spray = if y > top { (1.0 - (y - top) / (0.8 * top + 0.05)).clamp(0.0, 1.0) * sets * 0.18 * crest } else { 0.0 };
        ((inside + spray * (1.0 - inside)).clamp(0.0, 1.0), high, light, shade)
    }

    /// The plunging peak of the cell `ci` (cells of 24 m along the reef's ring, seven in ten holding one): where its lip
    /// lands along the ring (m), the way it peels (-1 or 1), its shoulder's length (4-10 m) and its face's height over
    /// the set's (1.1-1.6); None where the cell holds none (the shader's `pk`).
    fn reef_peak(&self, ci: f32) -> Option<(f32, f32, f32, f32)> {
        if !(self.fh(ci, 1.0, 681.0) < 0.7) {
            return None;
        }
        let c = (ci + 0.2 + 0.6 * self.fh(ci, 2.0, 681.0)) * 24.0;
        let dir = if self.fh(ci, 3.0, 681.0) < 0.5 { -1.0 } else { 1.0 };
        Some((c, dir, 4.0 + 6.0 * self.fh(ci, 4.0, 681.0), 1.1 + 0.5 * self.fh(ci, 5.0, 681.0)))
    }

    /// The plunging peaks round `arc` (m along the reef's ring; `reef_peak`): the one whose unbroken shoulder's face
    /// stands highest there (how far along the way it peels `arc` lies past where its lip lands, m, 0 to the
    /// shoulder's length; the shoulder's length; its face's height over the set's), None where no shoulder reaches; and
    /// what they make of the white heap: how many times it towers (its broken white up to 1.9 times the heap where a lip
    /// lands, falling back over 6 m) and the share of it left over a shoulder (none to 0.85 of the shoulder, whole 2 m
    /// past its end). Where two peaks reach, the highest tower and the lowest share hold, so the white runs on without
    /// a cut (the shader's `peel` and `peelw`).
    fn reef_peel(&self, arc: f32) -> (Option<(f32, f32, f32)>, f32, f32) {
        let c0 = (arc / 24.0).floor();
        let (mut best, mut bf) = (None, 0.0f32);
        let (mut tw, mut wm) = (1.0f32, 1.0f32);
        for ci in [c0 - 1.0, c0, c0 + 1.0] {
            let Some((c, dir, ls, hm)) = self.reef_peak(ci) else {
                continue;
            };
            let s = (arc - c) * dir;
            if s > -6.0 && s < 0.0 {
                tw = tw.max(1.0 + 0.9 * (1.0 - smooth(0.0, 6.0, -s)));
            }
            if s >= 0.0 && s < ls + 3.0 {
                wm = wm.min(smooth(0.85 * ls, ls + 2.0, s));
            }
            if s >= 0.0 && s < ls {
                let f = hm * (1.0 - s / ls) * (1.0 + 0.5 * s / ls);
                if f > bf {
                    bf = f;
                    best = Some((s, ls, hm));
                }
            }
        }
        (best, tw, wm)
    }

    /// The reef's white water's albedo times its face's light, `x`: as it is up to 0.9, then rolling off toward 1 with
    /// a first slope of 1, as the GPU's P0 keeps an albedo of at most 1 (a low sun's lit faces, up to 1.35, had been cut
    /// flat to one white there; the shader's `whiten`).
    fn whiten(x: f32) -> f32 {
        if x <= 0.9 {
            x
        } else {
            0.9 + 0.1 * (1.0 - ((0.9 - x) / 0.1).exp())
        }
    }

    /// The reef's white water's grain at (arc, y) (m along the reef's ring, m over the still water) for a texel `fh` m
    /// high there: 1 where it is thick, down to 0.55 where it is thin or a fold turns in and the water shows through it
    /// grey, in flecks 0.2-0.5 m across and a half metre to a decimetre high (beside Ningaloo's reef surf the white of
    /// one even light read as a cut-out); 0.87, its mean, where the texel does not resolve them (the shader's
    /// `foamgrain`).
    fn foam_grain(&self, arc: f32, y: f32, fh: f32) -> f32 {
        let k1 = Self::lod(0.5, fh);
        if !(k1 > 0.0) {
            return 0.87;
        }
        let k2 = Self::lod(0.22, fh);
        let n = self.vn(arc / 0.5, y / 0.3, 631.0) + 0.5 * (self.vn(arc / 0.22, y / 0.13, 632.0) - 0.5) * k2;
        let g = 1.0 - 0.45 * smooth(0.5, 0.85, n);
        0.87 + (g - 0.87) * k1
    }

    /// The waves arriving at the reef at `arc` metres along its edge: the set's height there (m: the swell and the
    /// ocean's wind sea, `reef_h`, in sets some 70 m long) and where it breaks, metres out from the waterline (0: it
    /// crosses the flat unbroken). A depth-limited breaker: where the reef front's depth (falling from 30 m to the
    /// flat's over its 40 m, the lagoon's `smooth(rr, rr + 40, u)`) comes down to 1 / 0.78 of its height, so a bigger
    /// set breaks farther out and one lower than 0.78 of the flat's depth (0.25-0.65 m along the reef) does not.
    fn reef_set(&self, arc: f32) -> (f32, f32) {
        let sets = smooth(0.3, 0.75, self.vn(arc / 70.0, 2.3, 261.0));
        let hl = self.reef_h * (0.45 + 0.75 * sets) * (0.85 + 0.3 * self.vn(arc / 9.0, 2.62, 262.0));
        (hl, self.reef_break(hl, arc))
    }

    /// Where waves `hl` metres high break at `arc`, metres out from the waterline (0: they cross the flat unbroken; the
    /// shader's `rbrk`).
    fn reef_break(&self, hl: f32, arc: f32) -> f32 {
        let flat = 0.45 + 0.2 * self.gn(arc / 12.0, 5.3, 266.0);
        let y = (hl / 0.78 - flat) / (30.0 - flat);
        if !(y > 0.0) {
            return 0.0;
        }
        // (smoothstep's inverse)
        let t = 0.5 - ((1.0 - 2.0 * y.min(1.0)).asin() / 3.0).sin();
        BEACH_REEF_M + 40.0 * t
    }

    /// The reef's white water at u metres out from the waterline, a along the shore: from where each set breaks
    /// (`reef_set`) it runs on over the flat in streaks, thinning over 6 m and 10 m more per metre of the set's height;
    /// nothing seaward of the break, nothing where a set crosses unbroken. Its mean over a far texel (its streaks run
    /// across the look, finer than the footprint along it).
    pub fn reef_foam(&self, u: f32, a: f32) -> f32 {
        let rr = BEACH_REEF_M;
        if !(u > rr - 80.0 && u < rr + 41.0) {
            return 0.0;
        }
        let arc = a * (BEACH_ISLAND_M + rr) / BEACH_ISLAND_M;
        let (hl, ub) = self.reef_set(arc);
        if !(ub > 0.0) {
            return 0.0;
        }
        let behind = ub - u;
        0.85 * smooth(-1.0, 0.5, behind) * (-behind.max(0.0) / (6.0 + 10.0 * hl)).exp()
    }
}


#[cfg(test)]
pub(crate) mod tests {
    use super::super::*;
    use super::{v3, FloorModel, SeaEdge, FLOOR_FAR_SHORE_RANGE, SNOW_ALBEDO};

    /// Runs every index on four scoped threads, interleaved, as fan_out would.
    fn four_threads(n: usize, f: &(dyn Fn(usize) + Sync)) {
        std::thread::scope(|scope| {
            for t in 0..4 {
                scope.spawn(move || {
                    let mut i = t;
                    while i < n {
                        f(i);
                        i += 4;
                    }
                });
            }
        });
    }

    /// A synthetic strip: a dark city 0 to 6 degrees up with lit windows, a near rise and its flat ground under the
    /// horizon, distances by row, at the strip's eye.
    fn synthetic_band() -> std::sync::Arc<skyline::SkylineBand> {
        let (w, h, top, bottom) = (96usize, 24usize, 8.0f32, -4.0f32);
        let row = (top - bottom) / h as f32;
        let mut texels = Vec::with_capacity(w * h);
        let mut dist = Vec::with_capacity(w * h);
        for y in 0..h {
            let el = top - (y as f32 + 0.5) * row;
            for x in 0..w {
                let tall = 2.0 + 4.0 * ((x * 7 % 11) as f32 / 10.0);
                let (t, far) = if el > tall {
                    ([0.0; 4], 0.0)
                } else if el > 0.0 {
                    let lit = if (x + y) % 5 == 0 { 0.6 } else { 0.02 };
                    ([lit, lit * 0.8, lit * 0.5, 1.0], 1500.0 + 40.0 * x as f32)
                } else {
                    let floor = (-el / 2.0).min(1.0);
                    ([0.03 * (1.0 - floor), 0.03 * (1.0 - floor), 0.02 * (1.0 - floor), 1.0 - floor], 200.0)
                };
                texels.push(t);
                dist.push(far);
            }
        }
        std::sync::Arc::new(skyline::SkylineBand::new(w, h, texels, dist, top, bottom).with_eye(6.3))
    }

    /// The maps the floor block is checked on (plan hdri-8 §6): Clear noon, Sunset, Overcast; rain with Wet ground 0.7; the
    /// Snow kind; the moonlit night under rain; a studio window filled with sky; Blue hour under rain (Wet ground 0.5)
    /// with a synthetic skyline strip attached.
    pub(crate) fn floor_baseline_cases() -> Vec<(&'static str, HdriParams, ImageSet)> {
        use super::super::presets::preset;
        let plain = ImageSet::default();
        let weather = |kind: &str, wet: f32| Some(WeatherParams { kind: kind.to_string(), wet_ground: wet, ..WeatherParams::default() });
        let noon = preset("Clear noon").unwrap();
        let mut rain = noon.clone();
        rain.sky.weather = weather("rain", 0.7);
        let mut snow = noon.clone();
        snow.sky.weather = weather("snow", 0.0);
        let mut moonlit_rain = preset("Moonlit night").unwrap();
        moonlit_rain.sky.weather = weather("rain", 0.0);
        moonlit_rain.sky.clouds.coverage = 0.5;
        let window = LightParams { gobo: Some(GoboParams { panes_x: 1, panes_y: 1, frame: 0.0, fill_sky: true, ..GoboParams::default() }), ..LightParams::default() };
        let studio = HdriParams { mode: "studio".to_string(), lights: vec![window], ..noon.clone() };
        let mut city = preset("Blue hour").unwrap();
        city.sky.weather = weather("rain", 0.5);
        city.skyline = Some(SkylineParams { on: true, seed: 7, turn_deg: 20.0, lights_by_day: 0.0, settings: Default::default() });
        let with_band = ImageSet { skyline: Some(synthetic_band()), ..ImageSet::default() };
        vec![
            ("clear_noon", noon, plain.clone()),
            ("sunset", preset("Sunset").unwrap(), plain.clone()),
            ("overcast", preset("Overcast").unwrap(), plain.clone()),
            ("rain_wet", rain, plain.clone()),
            ("snow", snow, plain.clone()),
            ("moonlit_rain", moonlit_rain, plain.clone()),
            ("studio_window", studio, plain),
            ("city_band", city, with_band),
        ]
    }

    // ---- plan hdri-8 T1: the floor block and the far model ---------------------------------------------------------

    fn floor_of(kind: &str) -> FloorParams {
        FloorParams { kind: kind.to_string(), ..FloorParams::default() }
    }

    fn with_floor(p: &HdriParams, floor: Option<FloorParams>) -> HdriParams {
        HdriParams { floor, ..p.clone() }
    }

    /// Two maps that must draw alike: every bake (serial, parallel, an export width), the key, the keyless copy and
    /// the strip's light are equal, bit for bit.
    fn same_maps(a: &HdriParams, b: &HdriParams, images: &ImageSet, what: &str) {
        let (ea, eb) = (Env::new_with(a, images), Env::new_with(b, images));
        let (ma, mb) = (ea.bake(128), eb.bake(128));
        assert!(ma == mb, "{what}: the 128 bake");
        assert!(eb.bake_par(128, four_threads) == mb, "{what}: the parallel bake");
        assert_eq!(ea.sun(), eb.sun(), "{what}: the key");
        assert!(ea.bake_keyless_par(&ma, four_threads) == eb.bake_keyless_par(&mb, four_threads), "{what}: the keyless copy");
        assert!(ea.skyline_light() == eb.skyline_light(), "{what}: the strip's light");
        assert!(ea.bake(512) == eb.bake(512), "{what}: an export width");
    }

    /// Plan hdri-8 §6: a floor block that is off, a floor in Studio mode and a floor under an image that is the whole
    /// base draw nothing: every bake, the key, the keyless copy and the strip's light are the floorless map's.
    #[test]
    fn floor_block_changes_nothing() {
        let off = FloorParams { on: false, ..floor_of("lake") };
        for (name, p, images) in floor_baseline_cases() {
            same_maps(&p, &with_floor(&p, Some(off.clone())), &images, &format!("{name}, a block that is off"));
        }
        let cases = floor_baseline_cases();
        let studio = &cases.iter().find(|(name, _, _)| *name == "studio_window").unwrap().1;
        for kind in FLOOR_KIND_NAMES {
            same_maps(studio, &with_floor(studio, Some(floor_of(kind))), &ImageSet::default(), &format!("Studio mode, {kind}"));
        }
        let mut images = ImageSet::default();
        images.images.insert("photo".to_string(), std::sync::Arc::new(EnvMap::from_fn(64, |d| if d[1] > 0.0 { [0.8, 0.9, 1.2] } else { [0.2, 0.2, 0.15] })));
        let mut photo = super::super::presets::preset("Clear noon").unwrap();
        photo.base_image = Some(BaseImageParams { key: "photo".to_string(), ..BaseImageParams::default() });
        photo.sky.weather = Some(WeatherParams { kind: "rain".to_string(), wet_ground: 0.6, ..WeatherParams::default() });
        for kind in FLOOR_KIND_NAMES {
            same_maps(&photo, &with_floor(&photo, Some(floor_of(kind))), &images, &format!("the whole base an image, {kind}"));
        }
    }

    /// Plan hdri-8 §6: a floor of one plain albedo is the old ground of that colour. A Snow floor (one albedo, 0.85,
    /// at every depression) tinted to the map's ground colour, its distant map off, lights the ground as the floorless
    /// map lights `ground_color`: by day, under an overcast, by night and under rain on a wet ground, within 1e-5.
    #[test]
    fn a_flat_floor_far_model_is_the_old_ground() {
        use super::super::presets::preset;
        let mut wet = preset("Clear noon").unwrap();
        wet.sky.weather = Some(WeatherParams { kind: "rain".to_string(), wet_ground: 0.7, ..WeatherParams::default() });
        let mut state = 7u32;
        let mut next = move || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) as f32 / 16_777_216.0
        };
        for (name, p) in [("noon", preset("Clear noon").unwrap()), ("overcast", preset("Overcast").unwrap()), ("night", preset("Moonlit night").unwrap()), ("rain on wet ground", wet)] {
            let g = p.sky.atmosphere.ground_color;
            let recipe = FloorModel::recipe(FloorKind::Snow).albedo;
            // (at the weather's own eye, 2 m, the puddles lie where the floorless map's do)
            let flat = FloorParams { tint: [g[0] / recipe[0], g[1] / recipe[1], g[2] / recipe[2]], eye_m: 2.0, ..floor_of("snow") };
            let old = Env::new(&p);
            let mut new = Env::new(&with_floor(&p, Some(flat)));
            new.floor = new.floor.take().map(|floor| floor.without_variation());
            let mut worst = 0.0f32;
            for _ in 0..400 {
                // by night the floor's ground runs on through the night air (`night_keep`) where the old ground
                // fades out over the 2 degrees under the horizon: the same below that band, to the air's share
                let el = if name == "night" { -2.0 - 87.9 * next() } else { -0.05 - 89.9 * next() };
                let d = dir_from_az_el(360.0 * next(), el);
                for texel in [0.0, std::f32::consts::TAU / 1024.0] {
                    let at = Sampling { texel, ..Sampling::default() };
                    let (a, b) = (old.radiance_with(d, None, at), new.radiance_with(d, None, at));
                    let scale = a.max_elem().max(1.0e-6);
                    worst = worst.max((a - b).abs().max_elem() / scale);
                }
            }
            println!("{name}: the flat floor is the old ground within {worst:e}");
            assert!(worst <= if name == "night" { 1.0e-2 } else { 1.0e-5 }, "{name}: {worst}");
        }
    }

    /// The mean luminance of the lower hemisphere of a bake (each row by its solid angle).
    fn ground_luminance(map: &EnvMap) -> f32 {
        let (w, h) = (map.width, map.height);
        let (mut sum, mut weight) = (0.0f64, 0.0f64);
        for y in h / 2..h {
            let el = (0.5 - (y as f32 + 0.5) / h as f32) * std::f32::consts::PI;
            let cos = el.cos() as f64;
            for x in 0..w {
                let t = map.data[y * w + x];
                sum += crate::sky::luminance(vec3f(t[0], t[1], t[2])) as f64 * cos;
                weight += cos;
            }
        }
        (sum / weight) as f32
    }

    /// Plan hdri-8 T1: every kind bakes a finite map, by day, at sunset, at night and under snow weather, and none
    /// lights its lower hemisphere more than the Snow floor does. The one exception is the Lake's open water under a
    /// low sun: a mirror at grazing angles, it shows the sun's glint and the bright sky by the sun, which outshine any
    /// diffuse ground lit by that sun (the floorless map's wet ground does the same); it is held to finite there.
    #[test]
    fn every_kind_bakes_a_finite_map_no_brighter_than_snow() {
        use super::super::presets::preset;
        let mut snowing = preset("Clear noon").unwrap();
        snowing.sky.weather = Some(WeatherParams { kind: "snow".to_string(), ..WeatherParams::default() });
        for (name, p) in [("noon", preset("Clear noon").unwrap()), ("sunset", preset("Sunset").unwrap()), ("night", preset("Moonlit night").unwrap()), ("snowing", snowing)] {
            let snow = ground_luminance(&Env::new(&with_floor(&p, Some(floor_of("snow")))).bake(128));
            for kind in FLOOR_KIND_NAMES {
                let map = Env::new(&with_floor(&p, Some(floor_of(kind)))).bake(128);
                assert!(map.data.iter().flatten().all(|v| v.is_finite()), "{name}, {kind}: a texel that is not finite");
                let lum = ground_luminance(&map);
                println!("{name}, {kind}: the ground's mean luminance {lum:.4} (snow {snow:.4})");
                assert!(lum > 0.0, "{name}, {kind}: dark");
                if !(*kind == "lake" && name == "sunset") {
                    assert!(lum <= snow * 1.001, "{name}, {kind}: {lum} against snow's {snow}");
                }
            }
        }
    }

    /// The RMS of the second differences of the far model's luminance along rows and down columns of a bake
    /// `width` wide, over its rows from `top` to `bottom` degrees down and its columns from azimuth `az.0` to `az.1`,
    /// relative to their mean: how much the far model changes from texel to texel faster than two texels.
    fn texel_noise(model: &FloorModel, width: usize, top: f32, bottom: f32, az: (f32, f32), texel: f32) -> f32 {
        let h = width / 2;
        let row_of = |el: f32| ((0.5 - el / 180.0) * h as f32) as usize;
        let lum = |x: usize, y: usize| {
            let el = 90.0 - (y as f32 + 0.5) * 180.0 / h as f32;
            let az = (x as f32 + 0.5) * 360.0 / width as f32;
            crate::sky::luminance(model.sample(dir_from_az_el(az, el), texel).albedo)
        };
        let (mut sum2, mut mean, mut n) = (0.0f64, 0.0f64, 0usize);
        for y in row_of(-top).max(h / 2 + 1)..=row_of(-bottom) {
            let column = |a: f32| (a / 360.0 * width as f32) as usize;
            for x in (column(az.0).max(1)..column(az.1).min(width - 1)).step_by(3) {
                let c = lum(x, y);
                let across = lum(x - 1, y) - 2.0 * c + lum(x + 1, y);
                let down = lum(x, y - 1) - 2.0 * c + lum(x, y + 1);
                sum2 += (across * across + down * down) as f64 * 0.5;
                mean += c as f64;
                n += 1;
            }
        }
        ((sum2 / n as f64).sqrt() / (mean / n as f64)) as f32
    }

    /// Plan hdri-8 §3.9: the far model is band-limited to the bake's texel. Near the horizon of a 1K bake (0.3 to 8
    /// degrees down, where a texel spans metres to kilometres of ground) the distant map's second differences from
    /// texel to texel stay under 1 % of its mean for every kind; the same model read along exact directions (texel 0,
    /// every octave whole) is several times noisier there. Each kind is read where its ground has no edge of its own
    /// (a road's, a shore's, the summit's), which are real lines the far model softens over a texel: the field beside
    /// the road, the lake's far bank behind the viewer past its beach, the mountain's valley above the summit's edge.
    #[test]
    fn the_far_model_is_band_limited() {
        let texel = std::f32::consts::TAU / 1024.0;
        let whole = (0.0, 360.0);
        for (kind, top, bottom, az) in [
            ("grass", 0.3, 8.0, whole),
            ("sand", 0.3, 8.0, whole),
            ("snow", 0.3, 8.0, whole),
            ("rock", 0.3, 8.0, whole),
            ("road", 0.3, 8.0, (50.0, 130.0)),
            ("plaza", 0.3, 8.0, whole),
            ("mountain", 0.3, 2.0, whole),
            ("lake", 0.3, 3.5, (160.0, 200.0)),
        ] {
            let model = FloorModel::new(&floor_of(kind), false);
            let limited = texel_noise(&model, 1024, top, bottom, az, texel);
            let exact = texel_noise(&model, 1024, top, bottom, az, 0.0);
            println!("{kind}: texel-to-texel {limited:.5} band-limited, {exact:.5} exact");
            assert!(limited < 0.01, "{kind}: {limited}");
            assert!(exact > 2.0 * limited, "{kind}: the exact model is noisier, so the bound means something ({exact})");
        }
    }

    /// Plan hdri-8 §3.5: a road runs through the viewer's place along its heading, both ways. At each depression its
    /// band is asin(half width x tan(depression) / eye) to each side of the heading and of the heading + 180 (its
    /// edges where the lateral distance is half its width), so it narrows to its two vanishing points on the horizon.
    #[test]
    fn the_road_band_narrows_to_its_vanishing_points() {
        let floor = FloorParams { heading_deg: 30.0, markings: false, ..floor_of("road") };
        let model = FloorModel::new(&floor, false).without_variation();
        let asphalt = model.sample(dir_from_az_el(30.0, -45.0), 0.0).albedo;
        let half = 0.5 * floor.lanes as f32 * floor::LANE_WIDTH_M;
        let mut last = f32::INFINITY;
        for depression in [20.0f32, 10.0, 3.0, 1.0, 0.3] {
            let want = (half * depression.to_radians().tan() / floor.eye_m).asin().to_degrees();
            for centre in [30.0f32, 210.0] {
                for side in [-1.0f32, 1.0] {
                    // walk out from the centre line in 0.001 degree steps to the first texel that is not asphalt
                    let mut off = 0.0f32;
                    while model.sample(dir_from_az_el(centre + side * off, -depression), 0.0).albedo == asphalt {
                        off += 0.001;
                        assert!(off < 90.0, "no edge");
                    }
                    assert!((off - want).abs() < 0.01, "{depression} degrees down, about {centre}: the edge at {off}, not {want}");
                }
            }
            assert!(want < last, "it narrows toward the horizon");
            last = want;
        }
        // across the turn from the road it is the field
        let field = model.sample(dir_from_az_el(120.0, -5.0), 0.0).albedo;
        assert!(field != asphalt);
    }

    /// Road bends (2026-11-07): the road's frame is the straight one up to the bend's start, then follows a quarter
    /// turn of the radius (to the right: east of a north heading), then runs straight on; a point on the centre line
    /// reads as across 0, along its distance, whatever the piece. With the start behind the viewer, the viewer stands
    /// on the bend and the road's direction at the viewer is still the heading.
    #[test]
    fn a_bent_road_turns_a_quarter_round_its_radius_and_runs_on() {
        let straight = super::RoadPath::new(0.0, 0.0, 30.0);
        let f = straight.frame(2.0, -10.0);
        assert_eq!((f.v, f.u, f.t), (-2.0, 10.0, [0.0, -1.0]), "a north road: + across is west, + along is north");
        let right = super::RoadPath::new(0.0, 100.0, 30.0);
        assert!(right.bends());
        // before the bend the frames agree
        let (a, b) = (straight.frame(1.5, -20.0), right.frame(1.5, -20.0));
        assert!((a.v - b.v).abs() < 1.0e-4 && (a.u - b.u).abs() < 1.0e-4 && a.t == b.t, "{a:?} {b:?}");
        // the bend's end: a quarter turn of 100 m from 30 m ahead ends 130 m up the road, 100 m east of the straight
        // line (the centre at (100, -30)), heading east
        let (end, t) = right.point(30.0 + 100.0 * std::f32::consts::FRAC_PI_2);
        assert!((end[0] - 100.0).abs() < 1.0e-3 && (end[1] + 130.0).abs() < 1.0e-3, "{end:?}");
        assert!((t[0] - 1.0).abs() < 1.0e-4 && t[1].abs() < 1.0e-4, "{t:?}");
        // past it the road runs east: 50 m on is (150, -130)
        let (on, _) = right.point(30.0 + 100.0 * std::f32::consts::FRAC_PI_2 + 50.0);
        assert!((on[0] - 150.0).abs() < 1.0e-3 && (on[1] + 130.0).abs() < 1.0e-3, "{on:?}");
        // the centre line reads as across 0, along u, on every piece; 2 m to its left as across +2
        for u in [-40.0f32, 0.0, 29.0, 31.0, 100.0, 180.0, 220.0, 400.0] {
            let (p, t) = right.point(u);
            let f = right.frame(p[0], p[1]);
            assert!(f.v.abs() < 1.0e-2 && (f.u - u).abs() < 1.0e-2, "{u}: {f:?}");
            assert!((f.t[0] - t[0]).abs() < 1.0e-3 && (f.t[1] - t[1]).abs() < 1.0e-3, "{u}: {f:?} against {t:?}");
            let n = super::RoadPath::left_of(t);
            let g = right.frame(p[0] + 2.0 * n[0], p[1] + 2.0 * n[1]);
            assert!((g.v - 2.0).abs() < 1.0e-2 && (g.u - u).abs() < 1.0e-2, "{u}: {g:?}");
        }
        // to the left the bend is mirrored: its end 100 m west
        let left = super::RoadPath::new(0.0, -100.0, 30.0);
        let (end, _) = left.point(30.0 + 100.0 * std::f32::consts::FRAC_PI_2);
        assert!((end[0] + 100.0).abs() < 1.0e-3 && (end[1] + 130.0).abs() < 1.0e-3, "{end:?}");
        // the viewer on the bend: the road's direction at the viewer is the heading, the arc began 50 m behind, and
        // behind that it is straight along the way it had there
        let on_it = super::RoadPath::new(0.0, 100.0, -50.0);
        let (p0, t0) = on_it.point(0.0);
        assert!(p0[0].abs() < 1.0e-4 && p0[1].abs() < 1.0e-4 && (t0[1] + 1.0).abs() < 1.0e-4, "{p0:?} {t0:?}");
        let (p1, t1) = on_it.point(-50.0);
        // (the arc's centre lies 100 m east: behind the viewer too the road bends toward it)
        assert!((p1[0] - (100.0 - 100.0 * 0.5f32.cos())).abs() < 1.0e-2 && (p1[1] - 100.0 * 0.5f32.sin()).abs() < 1.0e-2, "{p1:?}");
        let (p2, t2) = on_it.point(-80.0);
        assert!((t2[0] - t1[0]).abs() < 1.0e-4 && (t2[1] - t1[1]).abs() < 1.0e-4, "straight before the arc");
        assert!(((p2[0] - p1[0]) + 30.0 * t1[0]).abs() < 1.0e-2 && ((p2[1] - p1[1]) + 30.0 * t1[1]).abs() < 1.0e-2, "{p2:?}");
        // the far model follows it: 150 m up a road bending right from 30 m, the asphalt lies east of north
        let floor = FloorParams { curve: Some("right".to_string()), curve_radius_m: Some(100.0), curve_start_m: Some(30.0), markings: false, ..floor_of("road") };
        let model = FloorModel::new(&floor, false).without_variation();
        let asphalt = model.sample(dir_from_az_el(0.0, -45.0), 0.0).albedo;
        let (p, _) = model.road().point(150.0);
        let (az, el) = az_el_from_dir(vec3f(p[0], -floor.eye_m, p[1]).normalize());
        assert!(az > 20.0 && az < 90.0, "150 m along, the road lies east of north: {az}");
        assert_eq!(model.sample(dir_from_az_el(az, el), 0.0).albedo, asphalt, "asphalt there");
        assert_ne!(model.sample(dir_from_az_el(0.0, el), 0.0).albedo, asphalt, "and the field straight north at that depression");
    }

    #[test]
    fn night_visibility_depends_on_distance_and_haze() {
        let floor = floor_of("road");
        let clear = FloorModel::new(&floor, false);
        let hazy = FloorModel::new(&floor, false).with_haze(3.0);
        // by night the ground's light runs on: nearly all of it from 100 m, over half from 10 km in clear air, less in
        // haze; none at or above the horizon
        let look = |r: f32| vec3f(0.0, -floor.eye_m, -r).normalize();
        assert!(clear.night_keep(look(100.0)) > 0.99 && clear.night_keep(look(10_000.0)) > 0.55 && clear.night_keep(look(10_000.0)) < 0.65, "{} {}", clear.night_keep(look(100.0)), clear.night_keep(look(10_000.0)));
        assert!(hazy.night_keep(look(10_000.0)) < 0.25, "{}", hazy.night_keep(look(10_000.0)));
        assert_eq!(clear.night_keep(vec3f(0.0, 0.0, -1.0)), 0.0);
    }

    /// Plan hdri-8 §3.8 (D2: one water model): the far lake's open water is the weather's full-water ground for the
    /// same direction, its bed the floor's: a flat Lake (Ripples 0) under a clear noon sky equals, within 1e-5, the
    /// floorless map under a clear weather with Wet ground 1.00 and the lake bed's colour for its ground.
    #[test]
    fn the_lake_water_mirrors_the_sky() {
        use super::super::presets::preset;
        for name in ["Clear noon", "Sunset", "Moonlit night"] {
            let base = preset(name).unwrap();
            let lake = FloorParams { lake_ripples: 0.0, shore: 0.0, far_shore_m: 5000.0, ..floor_of("lake") };
            let floored = Env::new(&with_floor(&base, Some(lake)));
            let mut wet = base.clone();
            let tint = FloorParams::default().tint;
            let bed = FloorModel::recipe(FloorKind::Lake).alt;
            wet.sky.atmosphere.ground_color = [bed[0] * tint[0], bed[1] * tint[1], bed[2] * tint[2]];
            wet.sky.weather = Some(WeatherParams { kind: "clear".to_string(), wet_ground: 1.0, ..WeatherParams::default() });
            let puddled = Env::new(&wet);
            let mut worst = 0.0f32;
            // by night the floor's water runs on through the night air (`FloorModel::night_keep`) where the old
            // ground fades out over the 2 degrees under the horizon: the same below that band, to the air's share
            let night = name == "Moonlit night";
            for depression in [0.5f32, 2.0, 5.0, 15.0, 40.0, 80.0] {
                if night && depression < 2.0 {
                    continue;
                }
                for az in [-60.0f32, -20.0, 0.0, 35.0, 70.0] {
                    let d = dir_from_az_el(floor::LAKE_FRONT_AZ_DEG + az, -depression);
                    let (a, b) = (floored.radiance(d), puddled.radiance(d));
                    worst = worst.max((a - b).abs().max_elem() / a.max_elem().max(1.0e-6));
                }
            }
            println!("{name}: the lake is the full-water ground within {worst:e}");
            assert!(worst <= if night { 5.0e-3 } else { 1.0e-5 }, "{name}: {worst}");
        }
    }

    /// Plan hdri-8 §3.8: a Lake mirrors the sky's discs, so their reflections are refined as the puddles' are, and a
    /// frozen one (snow weather) is ice: glossier than snow and still a mirror, the sun's glint in it.
    #[test]
    fn a_lake_freezes_under_snow_weather() {
        use super::super::presets::preset;
        let mut snowing = preset("Clear noon").unwrap();
        snowing.sky.weather = Some(WeatherParams { kind: "snow".to_string(), rain: 0.0, ..WeatherParams::default() });
        let env = Env::new(&with_floor(&snowing, Some(floor_of("lake"))));
        assert!(env.floor.as_ref().unwrap().frozen());
        let d = dir_from_az_el(floor::LAKE_FRONT_AZ_DEG, -10.0);
        let far = env.floor.as_ref().unwrap().sample(d, 0.0);
        assert_eq!((far.water, far.ice), (0.0, 1.0));
        let open = Env::new(&with_floor(&preset("Clear noon").unwrap(), Some(FloorParams { lake_ripples: 0.0, ..floor_of("lake") })));
        assert!(!open.floor.as_ref().unwrap().frozen());
        let bare = Env::new(&preset("Clear noon").unwrap()).hot_spots().len();
        assert!(open.hot_spots().len() == 2 * bare, "a flat lake's sun is refined as the sun is");
        let rippled = Env::new(&with_floor(&preset("Clear noon").unwrap(), Some(floor_of("lake"))));
        assert!(rippled.hot_spots().len() == bare, "a rippled lake's sun is its smooth glitter");
        let mut no_floor = snowing.clone();
        no_floor.floor = None;
        assert_eq!(env.hot_spots().len(), 2 * Env::new(&no_floor).hot_spots().len(), "the ice mirrors the sun");
        assert!(env.bake(128).data.iter().flatten().all(|v| v.is_finite()));
    }

    /// clamp() holds every floor field to its range: NaN to its default, infinities and strays to the nearest bound,
    /// the heading wrapped, an unknown kind or pattern to the first, each change reported under `floor.`.
    #[test]
    fn the_floor_block_is_clamped_field_by_field() {
        let d = FloorParams::default();
        let floats: [(&str, fn(&mut FloorParams) -> &mut f32, (f32, f32)); 20] = [
            ("detail_m", |f| &mut f.detail_m, FLOOR_DETAIL_RANGE),
            ("eye_m", |f| &mut f.eye_m, FLOOR_EYE_RANGE),
            ("grass_length_m", |f| &mut f.grass_length_m, FLOOR_GRASS_LENGTH_RANGE),
            ("dryness", |f| &mut f.dryness, FLOOR_DRYNESS_RANGE),
            ("wind", |f| &mut f.wind, FLOOR_WIND_RANGE),
            ("ripples", |f| &mut f.ripples, FLOOR_RIPPLES_RANGE),
            ("dunes", |f| &mut f.dunes, FLOOR_DUNES_RANGE),
            ("softness", |f| &mut f.softness, FLOOR_SOFTNESS_RANGE),
            ("sparkle", |f| &mut f.sparkle, FLOOR_SPARKLE_RANGE),
            ("stone_m", |f| &mut f.stone_m, FLOOR_STONE_RANGE),
            ("gravel", |f| &mut f.gravel, FLOOR_GRAVEL_RANGE),
            ("wear", |f| &mut f.wear, FLOOR_WEAR_RANGE),
            ("tile_m", |f| &mut f.tile_m, FLOOR_TILE_RANGE),
            ("drop_m", |f| &mut f.drop_m, FLOOR_DROP_RANGE),
            ("ruggedness", |f| &mut f.ruggedness, FLOOR_RUGGEDNESS_RANGE),
            ("snow_line", |f| &mut f.snow_line, FLOOR_SNOW_LINE_RANGE),
            ("far_shore_m", |f| &mut f.far_shore_m, FLOOR_FAR_SHORE_RANGE),
            ("lake_ripples", |f| &mut f.lake_ripples, FLOOR_LAKE_RIPPLES_RANGE),
            ("shore", |f| &mut f.shore, FLOOR_SHORE_RANGE),
            ("heading_deg", |f| &mut f.heading_deg, (0.0, 360.0)),
        ];
        let clamped = |f: FloorParams| {
            let mut p = HdriParams { floor: Some(f), ..HdriParams::default() };
            let report = p.clamp();
            (p.floor.unwrap(), report)
        };
        for (field, get, (lo, hi)) in floats {
            let path = format!("floor.{field}");
            let mut f = d.clone();
            *get(&mut f) = f32::NAN;
            let (mut held, report) = clamped(f);
            assert_eq!(*get(&mut held), *get(&mut d.clone()), "{field}: NaN is the default");
            assert_eq!(report, vec![path.clone()]);
            if field == "heading_deg" {
                let mut f = d.clone();
                f.heading_deg = 370.0;
                assert_eq!(clamped(f).0.heading_deg, 10.0);
                let mut f = d.clone();
                f.heading_deg = f32::INFINITY;
                assert_eq!(clamped(f).0.heading_deg, 0.0);
                continue;
            }
            for (given, want) in [(f32::INFINITY, hi), (f32::NEG_INFINITY, lo), (hi + 1.0, hi), (lo - 1.0, lo)] {
                let mut f = d.clone();
                *get(&mut f) = given;
                let (mut held, report) = clamped(f);
                assert_eq!(*get(&mut held), want, "{field}: {given}");
                assert_eq!(report, vec![path.clone()], "{field}: {given}");
            }
            let mut f = d.clone();
            *get(&mut f) = 0.5 * (lo + hi);
            assert!(clamped(f).1.is_empty(), "{field}: in range");
        }
        // the Beach's own (Options: None stays None, a stray is held, NaN is its default, the heading wraps)
        let beach: [(&str, fn(&mut FloorParams) -> &mut Option<f32>, (f32, f32), f32); 5] = [
            ("beach_water_m", |f| &mut f.beach_water_m, FLOOR_BEACH_WATER_RANGE, 6.0),
            ("beach_heading_deg", |f| &mut f.beach_heading_deg, (0.0, 360.0), 90.0),
            ("beach_width_m", |f| &mut f.beach_width_m, FLOOR_BEACH_WIDTH_RANGE, 17.0),
            ("beach_wrack", |f| &mut f.beach_wrack, FLOOR_BEACH_WRACK_RANGE, 0.5),
            ("beach_wind_ms", |f| &mut f.beach_wind_ms, FLOOR_BEACH_WIND_RANGE, 6.0),
        ];
        for (field, get, (lo, hi), default) in beach {
            let path = format!("floor.{field}");
            let held = |given: f32| {
                let mut f = d.clone();
                *get(&mut f) = Some(given);
                let (mut f, report) = clamped(f);
                (get(&mut f).unwrap(), report)
            };
            assert_eq!(held(f32::NAN), (default, vec![path.clone()]), "{field}: NaN is the default");
            if field == "beach_heading_deg" {
                assert_eq!(held(370.0).0, 10.0);
                assert_eq!(held(-90.0).0, 270.0);
            } else {
                for (given, want) in [(f32::INFINITY, hi), (f32::NEG_INFINITY, lo), (hi + 1.0, hi), (lo - 1.0, lo)] {
                    assert_eq!(held(given), (want, vec![path.clone()]), "{field}: {given}");
                }
            }
            assert!(held(0.5 * (lo + hi)).1.is_empty(), "{field}: in range");
            assert_eq!(*get(&mut clamped(d.clone()).0), None, "{field}: None stays None");
        }
        let f = FloorParams { tint: [-1.0, 2.0, f32::NAN], kind: " Lake ".to_string(), pattern: "zigzag".to_string(), seed: 1_000_000, lanes: 9, ..d.clone() };
        let (held, report) = clamped(f);
        assert_eq!(held.tint, [0.0, 1.0, 1.0]);
        assert_eq!((held.kind.as_str(), held.kind()), ("lake", FloorKind::Lake));
        assert_eq!((held.pattern.as_str(), held.pattern()), ("square", FloorPattern::Square));
        assert_eq!((held.seed, held.lanes), (FLOOR_SEED_MAX, FLOOR_LANES_RANGE.1));
        assert_eq!(report, ["floor.kind", "floor.seed", "floor.tint", "floor.lanes", "floor.pattern"]);
        let (held, _) = clamped(FloorParams { kind: "carpet".to_string(), lanes: 0, ..d.clone() });
        assert_eq!((held.kind(), held.lanes), (FloorKind::Grass, 1));
        // a runway's fields (None reads as their defaults): held to their ranges, NaN to the default, an unknown letter
        // to none; a runway only on a Road
        let f = FloorParams { markings_style: Some(" Runway ".to_string()), runway_width_m: Some(f32::INFINITY), runway_number: Some(40), runway_letter: Some("middle".to_string()), runway_threshold_m: Some(f32::NAN), runway_lights_ev: Some(f32::INFINITY), weathering: Some(f32::INFINITY), field_tint: Some([2.0, -1.0, f32::NAN]), ..d.clone() };
        let (held, report) = clamped(f);
        assert_eq!((held.markings_style.as_deref(), held.runway_width_m, held.runway_number), (Some("runway"), Some(RUNWAY_WIDTH_RANGE.1), Some(RUNWAY_NUMBER_RANGE.1)));
        assert_eq!((held.runway_letter.as_deref(), held.runway_threshold_m), (Some("none"), Some(70.0)));
        assert_eq!((held.runway_lights_ev, held.weathering), (Some(RUNWAY_LIGHTS_EV_RANGE.1), Some(ROAD_WEATHERING_RANGE.1)));
        assert_eq!(held.field_tint, Some([FLOOR_TINT_RANGE.1, 0.0, 1.0]));
        assert_eq!(report, ["floor.markings_style", "floor.runway_width_m", "floor.runway_number", "floor.runway_letter", "floor.runway_threshold_m", "floor.runway_lights_ev", "floor.weathering", "floor.field_tint"]);
        // the weathering only on a Road
        assert!(held.weathering() == 0.0 && FloorParams { kind: "road".to_string(), ..held.clone() }.weathering() == 1.0);
        assert!(!held.runway() && FloorParams { kind: "road".to_string(), ..held.clone() }.runway());
        // its lights: on with the runway unless turned off, never on a road
        let road = FloorParams { kind: "road".to_string(), ..held.clone() };
        assert!(!held.runway_lights() && road.runway_lights() && !FloorParams { runway_lights: Some(false), ..road.clone() }.runway_lights());
        let (held, _) = clamped(FloorParams { runway_width_m: Some(1.0), runway_number: Some(0), runway_threshold_m: Some(-1e6), runway_lights_ev: Some(-9.0), weathering: Some(-1.0), ..d.clone() });
        assert_eq!((held.runway_width_m, held.runway_number, held.runway_threshold_m), (Some(RUNWAY_WIDTH_RANGE.0), Some(RUNWAY_NUMBER_RANGE.0), Some(RUNWAY_THRESHOLD_RANGE.0)));
        assert_eq!((held.runway_lights_ev, held.weathering), (Some(RUNWAY_LIGHTS_EV_RANGE.0), Some(ROAD_WEATHERING_RANGE.0)));
        assert!(clamped(d.clone()).1.is_empty(), "the defaults are in range");
        for kind in FloorKind::ALL {
            assert_eq!(floor_of(kind.as_str()).kind(), kind);
        }
    }

    /// A map whose floor is NaN everywhere bakes finite for every kind.
    #[test]
    fn a_nan_floor_bakes_finite() {
        use super::super::presets::preset;
        let nan = f32::NAN;
        for kind in FLOOR_KIND_NAMES {
            let f = FloorParams {
                tint: [nan; 3], detail_m: nan, eye_m: nan, grass_length_m: nan, dryness: nan, wind: nan, ripples: nan, dunes: nan, softness: nan,
                sparkle: nan, stone_m: nan, gravel: nan, heading_deg: nan, wear: nan, tile_m: nan, drop_m: nan, ruggedness: nan, snow_line: nan,
                far_shore_m: nan, lake_ripples: nan, shore: nan, beach_water_m: Some(nan), beach_heading_deg: Some(nan), beach_width_m: Some(nan),
                beach_wrack: Some(nan), beach_wind_ms: Some(nan), ..floor_of(kind)
            };
            let model = FloorModel::new(&f, false);
            assert_eq!(model.eye_m(), FloorParams::default().eye_m);
            let map = Env::new(&with_floor(&preset("Clear noon").unwrap(), Some(f))).bake(64);
            assert!(map.data.iter().flatten().all(|v| v.is_finite()), "{kind}");
        }
    }

    /// The floor block's JSON: it round-trips, a file from before it loads with no floor, a patch creates a whole
    /// block from its template and names its paths, and a tint of the wrong length is refused by name.
    #[test]
    fn the_floor_block_round_trips_and_old_files_load_without_one() {
        let mut p = super::super::presets::preset("Clear noon").unwrap();
        p.floor = Some(FloorParams { kind: "road".to_string(), heading_deg: 45.0, lanes: 3, markings: false, tint: [0.9, 0.8, 0.7], ..FloorParams::default() });
        assert_eq!(HdriParams::from_json(&p.to_json()).unwrap(), p);
        let mut beach = p.clone();
        beach.floor = Some(FloorParams { kind: "beach".to_string(), beach_water_m: Some(9.0), beach_heading_deg: Some(300.0), beach_width_m: Some(22.0), beach_wrack: Some(0.4), beach_wind_ms: Some(9.5), ..FloorParams::default() });
        assert_eq!(HdriParams::from_json(&beach.to_json()).unwrap(), beach);
        let old = HdriParams::from_json(&super::super::presets::preset("Clear noon").unwrap().to_json()).unwrap();
        assert_eq!(old.floor, None, "a file from before the floor has none");
        // (but a hybrid studio standing on the ground: a tunnel's or a bridge's floor is the ground's; a sky preset
        // may bring the ground, as Country road does)
        for name in super::super::presets::PRESET_NAMES {
            let p = super::super::presets::preset(name).unwrap();
            if let Some(room) = p.studio.room.as_ref() {
                assert_eq!(p.floor.is_some(), room.open_floor(), "{name}: a floor exactly where a room stands on the ground");
            }
        }
        let (merged, report) = old.merge_json(r#"{"floor": {"kind": "sand", "dunes": 0.7, "seed": 12.6}}"#).unwrap();
        let floor = merged.floor.unwrap();
        assert_eq!((floor.kind(), floor.dunes, floor.seed, floor.on), (FloorKind::Sand, 0.7, 13, true));
        assert_eq!(floor.ripples, FloorParams::default().ripples, "the rest from the template");
        assert!(report.iter().any(|r| r == "floor.seed"), "{report:?}");
        let (_, report) = old.merge_json(r#"{"floor": {"bogus": 1}}"#).unwrap();
        assert!(report.iter().any(|r| r.contains("floor.bogus")), "{report:?}");
        let err = old.merge_json(r#"{"floor": {"tint": [1, 1]}}"#).unwrap_err();
        assert!(err.contains("floor.tint"), "{err}");
        let (off, _) = p.merge_json(r#"{"floor": null}"#).unwrap();
        assert_eq!(off.floor, None);
        // things standing on the ground: they round-trip, a floor saved before them loads with none, and a patch's
        // items are held to their shapes and ranges by name
        let mut q = super::super::presets::preset("Country road").unwrap();
        assert_eq!(q.floor.as_ref().unwrap().props, None, "a floor from before them has none");
        let item = PropItem { shape: "lattice".to_string(), east_m: -9.0, north_m: 24.0, turn_deg: Some(11.5), scale: Some(1.5), seed: Some(2), height_m: None, length_m: None, count: None };
        let pylon = PropItem { shape: "tension pylon".to_string(), east_m: -38.0, north_m: 12.0, turn_deg: Some(0.0), scale: None, seed: Some(7), height_m: Some(26.0), length_m: None, count: None };
        let palms = PropItem { shape: "palms".to_string(), east_m: -12.0, north_m: 0.0, turn_deg: Some(180.0), scale: None, seed: Some(3), height_m: None, length_m: Some(60.0), count: Some(12) };
        q.floor.as_mut().unwrap().props = Some(PropsParams { items: vec![item, PropItem::default(), pylon, palms] });
        assert_eq!(HdriParams::from_json(&q.to_json()).unwrap(), q);
        // (an item written before a pylon's height loads without one)
        let (before, _) = q.merge_json(r#"{"floor": {"props": {"items": [{"shape": "lattice", "east_m": -9, "north_m": 24}]}}}"#).unwrap();
        let before = before.floor.unwrap().props.unwrap();
        assert_eq!((before.items[0].height_m, before.items[0].length_m, before.items[0].count), (None, None, None));
        let (merged, report) = q.merge_json(r#"{"floor": {"props": {"items": [{"shape": "Pyramid", "east_m": 5000, "north_m": 3, "turn_deg": 270, "scale": 50, "seed": 123456, "height_m": 300, "length_m": 0.5, "count": 5000}]}}}"#).unwrap();
        let items = merged.floor.unwrap().props.unwrap().items;
        assert_eq!(items.len(), 1);
        assert_eq!((items[0].shape.as_str(), items[0].east_m, items[0].north_m, items[0].turn_deg, items[0].scale, items[0].seed, items[0].height_m), ("box", 2000.0, 3.0, Some(-90.0), Some(10.0), Some(9999), Some(60.0)));
        assert_eq!((items[0].length_m, items[0].count), (Some(2.0), Some(200)));
        for field in ["shape", "east_m", "turn_deg", "scale", "seed", "height_m", "length_m", "count"] {
            assert!(report.iter().any(|r| *r == format!("floor.props.items.0.{field}")), "{field}: {report:?}");
        }
        let (merged, _) = q.merge_json(r#"{"floor": {"props": {"items": [{"shape": "pylon", "east_m": -50, "north_m": 20, "height_m": 5}]}}}"#).unwrap();
        let items = merged.floor.unwrap().props.unwrap().items;
        assert_eq!((items[0].shape.as_str(), items[0].height_m), ("pylon", Some(20.0)));
    }

    // ---- plan hdri-8 T2: planes, the floor's light and the composition ----------------------------------------------

    use super::{FloorHere, FloorPlanes, FloorTexel};
    use std::sync::Arc;

    /// A sky lit by a manual sun at `elevation` degrees, azimuth 135, with a floor of `kind`.
    fn sun_floor(elevation: f32, kind: &str) -> HdriParams {
        let mut p = super::super::presets::preset("Clear noon").unwrap();
        p.sky.sun.mode = "manual".to_string();
        p.sky.sun.elevation_deg = elevation;
        p.sky.sun.azimuth_deg = 135.0;
        p.floor = Some(floor_of(kind));
        p
    }

    /// A level texel of `albedo` lit by the key as a level ground is (`key` its term: the key's sine), dry.
    fn level(albedo: [f32; 3], key: f32) -> FloorTexel {
        FloorTexel { albedo, key, normal: [0.0, 1.0, 0.0], dist: 10.0, ..FloorTexel::default() }
    }

    /// Planes `w` wide for `env`'s floor, reaching past twice its reach, of `texel` at each texel's centre.
    fn planes_for(env: &Env, w: usize, texel: impl Fn(Vec3f) -> FloorTexel) -> Arc<FloorPlanes> {
        let floor = env.floor.as_ref().unwrap();
        let far_deg = (floor.eye_m() / (2.0 * floor.reach_m())).atan().to_degrees();
        let (h, top) = FloorPlanes::rows_for(w, far_deg);
        Arc::new(FloorPlanes::from_fn(w, h, top, floor.eye_m(), texel))
    }

    /// The sine of the floor's key above the horizon (0 without one).
    fn key_sine(env: &Env) -> f32 {
        env.floor_light().and_then(|light| light.key_dir).map_or(0.0, |k| k[1].max(0.0))
    }

    /// Directions inside the planes' full share: depressions from 8 to 80 degrees, all the way round.
    fn near_dirs() -> Vec<Vec3f> {
        let mut dirs = Vec::new();
        for depression in [8.0f32, 15.0, 30.0, 55.0, 80.0] {
            for k in 0..12 {
                dirs.push(dir_from_az_el(k as f32 * 30.0 + 7.0, -depression));
            }
        }
        dirs
    }

    fn worst_relative(a: &[Vec3f], b: &[Vec3f]) -> f32 {
        a.iter().zip(b).map(|(a, b)| (*a - *b).abs().max_elem() / a.max_elem().max(1.0e-6)).fold(0.0, f32::max)
    }

    /// Plan hdri-8 §6: a flat floor is the old ground. A plane texel with an upward normal, no occlusion, no shadow, no
    /// hollow and the old ground colour for albedo composes to the floorless map's ground: by day, under an overcast,
    /// by night (the moon the key) and under rain on a wet ground (whose puddles a texel with no hollow does not hold:
    /// the old damp ground between them: the floor is Sand, whose film is the plain ground's grains, `damp_films`).
    /// Exactly, within 1e-5, through the composition itself (`sky_layers_on`, the ground relit by the cover, and the
    /// weather's wet ground); and through packed planes attached to the map within their 8-bit key term (1 %).
    #[test]
    fn a_flat_floor_is_the_old_ground() {
        use super::super::presets::preset;
        let mut wet = preset("Clear noon").unwrap();
        wet.sky.weather = Some(WeatherParams { kind: "rain".to_string(), wet_ground: 0.7, ..WeatherParams::default() });
        for (name, mut p) in [("sun", preset("Clear noon").unwrap()), ("overcast", preset("Overcast").unwrap()), ("night", preset("Moonlit night").unwrap()), ("wet", wet)] {
            // a ground colour 8-bit sRGB holds exactly, so the packed planes carry it as it is
            let code = FloorTexel::unpack(&level(p.sky.atmosphere.ground_color, 0.0).pack()).albedo;
            p.sky.atmosphere.ground_color = code;
            let old = Env::new(&p);
            // The sand's far model tinted so its mean albedo (what the sky's ground bounce reads, 30 degrees down) is
            // the old ground's: the atmosphere over the floor is then the floorless map's.
            let mut sand = floor_of("sand");
            let mean = FloorModel::new(&sand, false).mean_albedo(30f32.to_radians());
            sand.tint = std::array::from_fn(|c| sand.tint[c] * code[c] / mean[c]);
            let mut floored = with_floor(&p, Some(sand));
            floored.floor.as_mut().unwrap().eye_m = 2.0;
            let env = Env::new(&floored);
            let key = key_sine(&env);
            assert!(key > 0.0, "{name}: the key is up");
            let atmo = env.atmo.as_ref().unwrap();
            // the ground behind the weather's veil (the veil is the weather's, the same over both), without puddles
            let behind = Sampling { damp_ground: true, unveiled: true, ..Sampling::default() };
            let (mut want, mut got) = (Vec::new(), Vec::new());
            for d in near_dirs() {
                let mut far = env.floor.as_ref().unwrap().sample(d, 0.0);
                far.shade = 1.0;
                let here = FloorHere { far, near: Some((level(code, key), 1.0)) };
                let c = weather::relit_ground(d, env.sky_layers_on(d, atmo, None, Sampling::default(), Some(&here)), env.ground_gain);
                let c = match &env.weather {
                    // the mirror shows the sky as the weather shows it (`base_layer`'s `seen`; no strip here), the damp
                    // ground's sheen through its film's facets (`Env::damp_sheen`)
                    Some(weather) => {
                        let seen = |v: Vec3f| weather.veil(v, env.sky_layers(v, atmo, None, Sampling::default()), env.weather_sun, env.dome) + weather.lightning(v, 0.0);
                        let sheen = || env.damp_sheen(d, behind);
                        weather.ground_sheened(d, env.sky_layers_on(d, atmo, None, Sampling::default(), Some(&here)), env.ground_gain, &seen, 0.0, None, &sheen)
                    }
                    None => c,
                };
                got.push(c);
                want.push(old.base_layer(d, None, behind));
            }
            let exact = worst_relative(&want, &got);
            let mut env = env.with_floor(planes_for(&Env::new(&floored), 512, |_| level(code, key)));
            env.floor = env.floor.take().map(|floor| floor.without_variation());
            let attached: Vec<Vec3f> = near_dirs().iter().map(|&d| env.base_layer(d, None, behind)).collect();
            let packed = worst_relative(&want, &attached);
            println!("{name}: the flat floor is the old ground within {exact:e} composed, {packed:e} through packed planes");
            // by night the floor's ground runs on through the night air (`FloorModel::night_keep`): the old ground to
            // the air's share (the near directions all lie under the glow's 2 degree band)
            assert!(exact <= if name == "night" { 5.0e-3 } else { 1.0e-5 }, "{name}: {exact}");
            assert!(packed <= 0.01, "{name}: {packed}");
        }
    }

    /// Plan hdri-8 T2: the key's term shapes the floor: under a low sun a face turned toward it is brighter than a
    /// level one, and a shadowed one darker; the sky's light on the tilted face is the L1 sky's.
    #[test]
    fn a_slope_toward_the_key_is_brighter_and_a_shadow_darker() {
        let p = sun_floor(12.0, "rock");
        let env = Env::new(&p);
        let sun = vec(env.floor_light().unwrap().key_dir.unwrap());
        let level_key = sun.y;
        // a face tilted 25 degrees toward the sun's azimuth
        let toward = vec3f(sun.x, 0.0, sun.z).normalize();
        let n = (vec3f(0.0, 1.0, 0.0) * 25f32.to_radians().cos() + toward * 25f32.to_radians().sin()).normalize();
        let sector = |d: Vec3f| ((az_el_from_dir(d).0 / 120.0) as usize) % 3;
        let a = [0.3, 0.3, 0.3];
        let planes = planes_for(&env, 512, |d| match sector(d) {
            0 => level(a, level_key),
            1 => FloorTexel { normal: [n.x, n.y, n.z], key: n.dot(sun), ..level(a, 0.0) },
            _ => level(a, 0.0),
        });
        let env = env.with_floor(planes);
        let lum = |az: f32| crate::sky::luminance(env.radiance(dir_from_az_el(az, -40.0)));
        let (flat, slope, shadow) = (lum(60.0), lum(180.0), lum(300.0));
        println!("level {flat:.4}, toward the sun {slope:.4}, shadowed {shadow:.4}");
        assert!(slope > 1.5 * flat, "{slope} against {flat}");
        assert!(shadow < 0.8 * flat, "{shadow} against {flat}");
        // the sky's light on the tilted face: near the level face's, by the sky's shape. A low sun's sky is brighter
        // toward it (its aureole), and real ones are as much: the same L1 tilt, 25 degrees toward a 12-17 degree sun,
        // measured on real HDRIs comes to 1.32 (sunny_vondelpark, red), 1.20 (rural_crossroads), 1.13 (chapmans_drive);
        // the calibrated sky's is 1.22 red, 1.16 green, 1.08 blue (before the calibration, under 1.2).
        let tilt = env.floor_lit.tilt([n.x, n.y, n.z]);
        assert!(tilt.max_elem() < 1.35 && tilt.min_elem() > 0.8 && tilt != Vec3f::all(1.0), "{tilt:?}");
        assert_eq!(env.floor_lit.tilt([0.0, 1.0, 0.0]), Vec3f::all(1.0));
    }

    /// A strip for the water's mirror: dark city blocks 0 to `tall` degrees up (2 to 8 by column, 8 x their distance),
    /// nothing under the horizon.
    fn mirror_band() -> Arc<skyline::SkylineBand> {
        let (w, h, top, bottom) = (96usize, 22usize, 10.0f32, -1.0f32);
        let row = (top - bottom) / h as f32;
        let mut texels = Vec::new();
        let mut dist = Vec::new();
        for y in 0..h {
            let el = top - (y as f32 + 0.5) * row;
            for x in 0..w {
                let tall = 2.0 + 6.0 * ((x * 7 % 11) as f32 / 10.0);
                let city = el > 0.0 && el < tall;
                texels.push(if city { [0.01, 0.01, 0.012, 1.0] } else { [0.0; 4] });
                dist.push(if city { 1500.0 } else { 0.0 });
            }
        }
        Arc::new(skyline::SkylineBand::new(w, h, texels, dist, top, bottom).with_eye(6.3))
    }

    /// Plan hdri-8 T2: water in the planes mirrors the sky as the weather shows it, and the strip where it stands: the
    /// city in the lake. Under a thin fog, a water texel whose mirror finds a city block is darker than the same
    /// texel without the strip, and one whose mirror finds open sky is as it was.
    #[test]
    fn the_planes_water_mirrors_the_sky_and_the_strip() {
        let mut p = sun_floor(35.0, "rock");
        p.sky.weather = Some(WeatherParams { kind: "clear".to_string(), fog: 0.02, ..WeatherParams::default() });
        p.skyline = Some(SkylineParams { on: true, seed: 1, turn_deg: 0.0, lights_by_day: 0.0, settings: Default::default() });
        let water = |env: &Env| planes_for(env, 512, |_| FloorTexel { water: 1.0, ..level([0.2, 0.2, 0.2], 0.5) });
        let bare = Env::new(&p);
        let bare = bare.with_floor(water(&Env::new(&p)));
        let city = Env::new(&p).with_skyline(mirror_band()).with_floor(water(&Env::new(&p)));
        // the band's column x is centred at azimuth ((x + 0.5) / 96 - 0.5) x 360 (its turn is 0)
        let (mut darker, mut same) = (0, 0);
        for x in 0..96 {
            let tall = 2.0 + 6.0 * ((x * 7 % 11) as f32 / 10.0);
            let az = ((x as f32 + 0.5) / 96.0 - 0.5) * 360.0;
            let d = dir_from_az_el(az, -6.0);
            let (a, b) = (crate::sky::luminance(bare.radiance(d)), crate::sky::luminance(city.radiance(d)));
            if tall > 7.0 {
                assert!(b < 0.9 * a, "column {x}: the city in the lake {b} against the sky's {a}");
                darker += 1;
            } else if tall < 5.0 {
                assert!((b - a).abs() <= 1.0e-4 * a, "column {x}: open sky {b} against {a}");
                same += 1;
            }
        }
        println!("{darker} columns mirror the city, {same} the open sky");
        assert!(darker > 5 && same > 5);
    }

    /// Plan hdri-8 T2: the weather's veil lies over the floor once: the floor as drawn is the veil over the floor
    /// behind it (`unveiled`), exactly, with planes attached, water in them and puddles in their hollows.
    #[test]
    fn the_veil_lies_over_the_floor_once() {
        let mut p = sun_floor(20.0, "rock");
        p.sky.weather = Some(WeatherParams { kind: "rain".to_string(), fog: 0.3, wet_ground: 0.6, ..WeatherParams::default() });
        let env = Env::new(&p);
        let env = env.with_floor(planes_for(&Env::new(&p), 512, |d| FloorTexel { hollow: if d.x > 0.0 { 0.9 } else { 0.0 }, water: if d.z > 0.5 { 1.0 } else { 0.0 }, ..level([0.25, 0.22, 0.2], 0.3) }));
        let weather = env.weather.as_ref().unwrap();
        for d in near_dirs() {
            let drawn = env.base_layer(d, None, Sampling::default());
            let behind = env.base_layer(d, None, Sampling { unveiled: true, ..Sampling::default() });
            let once = weather.veil(d, behind, env.weather_sun, env.dome) + weather.lightning(d, 0.0);
            assert!((drawn - once).abs().max_elem() <= 1.0e-6 * drawn.max_elem().max(1.0e-6), "{d:?}: {drawn:?} against {once:?}");
            assert!(drawn != behind, "the veil is there");
        }
    }

    /// Plan hdri-8 §4.3: the key is the same with and without planes, by day and by night.
    #[test]
    fn the_key_is_the_same_with_and_without_planes() {
        use super::super::presets::preset;
        let mut night = preset("Moonlit night").unwrap();
        night.floor = Some(floor_of("snow"));
        for p in [sun_floor(30.0, "grass"), sun_floor(2.0, "lake"), night] {
            let env = Env::new(&p);
            let key = env.sun();
            let light = env.floor_light();
            let env = env.with_floor(planes_for(&Env::new(&p), 256, |_| level([0.9, 0.9, 0.9], 1.0)));
            assert_eq!(env.sun(), key);
            assert_eq!(env.floor_light(), light);
            assert!(key.is_some());
        }
    }

    /// Plan hdri-8 §4.3: the bare lookups never read the planes: the strip's light (its rings, its ground ring, its
    /// damp ring), the dome, the ground gain, the floor's own light and every bare look are the same with planes.
    #[test]
    fn bare_lookups_never_read_the_planes() {
        let mut p = sun_floor(25.0, "lake");
        p.sky.weather = Some(WeatherParams { kind: "rain".to_string(), wet_ground: 0.6, ..WeatherParams::default() });
        p.skyline = Some(SkylineParams { on: true, seed: 1, turn_deg: 30.0, lights_by_day: 0.0, settings: Default::default() });
        let without = Env::new(&p).with_skyline(mirror_band());
        let with = Env::new(&p).with_skyline(mirror_band()).with_floor(planes_for(&Env::new(&p), 512, |_| FloorTexel { hollow: 1.0, water: 0.5, ..level([0.9, 0.1, 0.1], 0.0) }));
        assert!(without.skyline_light() == with.skyline_light(), "the strip's light");
        assert_eq!((without.dome, without.ground_gain, without.floor_lit), (with.dome, with.ground_gain, with.floor_lit));
        let bare = Sampling { bare: true, unveiled: true, even_ground: true, ..Sampling::default() };
        for d in near_dirs() {
            assert_eq!(without.radiance_with(d, None, bare), with.radiance_with(d, None, bare), "{d:?}");
            assert!(without.radiance(d) != with.radiance(d), "the map itself reads them");
        }
    }

    /// Plan hdri-8 §4.3: planes attached later are the map built with them, bit for bit, in either order with the
    /// strip, with a blooming caster in front of the floor (its bloom is rastered again).
    #[test]
    fn attached_planes_are_the_built_maps_bit_for_bit() {
        let mut p = sun_floor(20.0, "rock");
        p.skyline = Some(SkylineParams { on: true, seed: 1, turn_deg: 0.0, lights_by_day: 0.0, settings: Default::default() });
        p.lights.push(LightParams {
            azimuth_deg: 135.0,
            elevation_deg: 0.0,
            width_deg: 50.0,
            height_deg: 50.0,
            caster: Some(CasterParams { bloom_strength: 1.0, bloom_length_deg: 10.0, bloom_threshold_ev: -6.0, ..CasterParams::default() }),
            ..LightParams::new_caster()
        });
        let planes = planes_for(&Env::new(&p), 256, |d| level([0.2 + 0.5 * d.x.abs(), 0.3, 0.2], 0.4));
        let images = ImageSet { skyline: Some(mirror_band()), ..ImageSet::default() };
        let built = Env::new_with(&p, &images).with_floor(planes.clone());
        let floor_first = Env::new(&p).with_floor(planes.clone()).with_skyline(mirror_band());
        let strip_first = Env::new(&p).with_skyline(mirror_band()).with_floor(planes.clone());
        let map = built.bake(128);
        assert!(floor_first.bake(128) == map, "the floor, then the strip");
        assert!(strip_first.bake(128) == map, "the strip, then the floor");
        assert_eq!(floor_first.sun(), built.sun());
        assert!(built.bake(128) != Env::new_with(&p, &images).bake(128), "the planes are drawn");
    }

    /// Plan hdri-8 T2: planes whose values are NaN, infinite or arbitrary bytes bake a finite map, for every kind,
    /// by day, by night and under rain.
    #[test]
    fn nan_planes_stay_finite() {
        use super::super::presets::preset;
        let nan = f32::NAN;
        let mut rain = preset("Clear noon").unwrap();
        rain.sky.weather = Some(WeatherParams { kind: "rain".to_string(), wet_ground: 0.8, ..WeatherParams::default() });
        for base in [preset("Clear noon").unwrap(), preset("Moonlit night").unwrap(), rain] {
            for kind in FLOOR_KIND_NAMES {
                let p = with_floor(&base, Some(floor_of(kind)));
                let env = Env::new(&p);
                let poisoned = planes_for(&env, 128, |_| FloorTexel { albedo: [nan, f32::INFINITY, -1.0], key: nan, hollow: nan, water: nan, ice: f32::INFINITY, roughness: nan, sparkle: nan, front: nan, normal: [nan, nan, nan], dist: nan });
                let mut state = 12345u32;
                let noise: Vec<[u8; 16]> = (0..poisoned.width() * poisoned.height())
                    .map(|_| std::array::from_fn(|_| {
                        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                        (state >> 24) as u8
                    }))
                    .collect();
                let bytes = Arc::new(FloorPlanes::new(poisoned.width(), poisoned.height(), poisoned.top_deg(), 1.7, noise));
                for planes in [poisoned, bytes] {
                    let map = Env::new(&p).with_floor(planes).bake(64);
                    assert!(map.data.iter().flatten().all(|v| v.is_finite()), "{kind}");
                }
            }
        }
    }

    /// Plan hdri-8 §4.2: the planes are read bilinearly: at a texel's centre its own value, half way between two
    /// columns their mean; and a bake jittered half a texel at the planes' width reads that mean (the composition is
    /// linear in the albedo).
    #[test]
    fn a_jittered_bake_reads_the_planes_bilinearly() {
        let p = sun_floor(40.0, "rock");
        let env = Env::new(&p);
        let key = key_sine(&env);
        let w = 64usize;
        let column = |d: Vec3f| (((0.5 + d.x.atan2(-d.z) / std::f32::consts::TAU) * w as f32).floor() as usize) % w;
        let planes = planes_for(&env, w, |d| level(if column(d) % 2 == 0 { [0.1, 0.1, 0.1] } else { [0.5, 0.5, 0.5] }, key));
        let y = planes.height() - 8;
        let el = planes.top_deg() - (y as f32 + 0.5) * 360.0 / w as f32;
        for x in 0..4 {
            let az = ((x as f32 + 0.5) / w as f32 - 0.5) * 360.0;
            let (t, share) = planes.sample(dir_from_az_el(az, el)).unwrap();
            assert_eq!(share, 1.0);
            assert!((t.albedo[0] - planes.texel(x, y).albedo[0]).abs() < 1.0e-4, "column {x} at its centre");
            let (t, _) = planes.sample(dir_from_az_el(az + 180.0 / w as f32, el)).unwrap();
            let mean = 0.5 * (planes.texel(x, y).albedo[0] + planes.texel(x + 1, y).albedo[0]);
            assert!((t.albedo[0] - mean).abs() < 1.0e-3, "between {x} and {}", x + 1);
        }
        let mut env = env.with_floor(planes);
        env.floor = env.floor.take().map(|floor| floor.without_variation());
        let rows = |jitter: [f32; 2]| {
            let out = std::sync::Mutex::new(vec![[0.0f32; 4]; w * w / 2]);
            env.bake_rows_jittered_par(w, jitter, four_threads, &|row, texels| out.lock().unwrap()[row * w..(row + 1) * w].copy_from_slice(texels));
            out.into_inner().unwrap()
        };
        let (centred, half) = (rows([0.0, 0.0]), rows([0.5, 0.0]));
        let row = (w / 2) * 3 / 4;
        for x in 0..w - 1 {
            let want = 0.5 * (centred[row * w + x][1] + centred[row * w + x + 1][1]);
            let got = half[row * w + x][1];
            assert!((got - want).abs() <= 1.0e-3 * want, "texel {x}: {got} against {want}");
        }
    }

    /// Plan hdri-8 §3.8: a frozen lake's ice is glossy (it mirrors the sky by ice's Fresnel, so at grazing angles it
    /// outshines the same albedo without ice) and its snow is diffuse (looking down the two nearly agree).
    #[test]
    fn frozen_ice_is_glossy_and_snow_on_it_is_diffuse() {
        let mut p = sun_floor(20.0, "lake");
        p.sky.weather = Some(WeatherParams { kind: "snow".to_string(), rain: 0.0, ..WeatherParams::default() });
        let env = Env::new(&p);
        assert!(env.floor.as_ref().unwrap().frozen() && env.floor_light().unwrap().frozen);
        let a = [0.5, 0.55, 0.6];
        let planes = planes_for(&env, 512, |d| FloorTexel { ice: if d.x > 0.0 { 1.0 } else { 0.0 }, ..level(a, 0.2) });
        let env = env.with_floor(planes);
        let lum = |az: f32, depression: f32| crate::sky::luminance(env.radiance(dir_from_az_el(az, -depression)));
        // east (x > 0) is ice, west snow; the sun stands at azimuth 135 (south-east)
        for depression in [8.0f32, 12.0] {
            let (ice, snow) = (lum(90.0, depression), lum(270.0, depression));
            println!("{depression} degrees down: ice {ice:.4}, snow {snow:.4}");
            assert!(ice > snow, "{depression}: the ice mirrors");
        }
        let (ice, snow) = (lum(90.0, 80.0), lum(270.0, 80.0));
        assert!((ice - snow).abs() < 0.08 * snow, "looking down: {ice} against {snow}");
    }

    /// Plan hdri-8 §3.8: the sun's glitter on the lake's ripples is analytic, so its light holds across the bake's
    /// width: the light it adds to the map (the lake with its glitter less the lake without) is the same at 256, 512,
    /// 1024 and 2048 wide within 2 %, and so is a held bake's.
    #[test]
    fn the_sun_glitter_on_ripples_holds_its_light_across_widths() {
        let mut p = sun_floor(25.0, "lake");
        p.floor.as_mut().unwrap().lake_ripples = 0.6;
        let energy = |map: &EnvMap| {
            let (w, h) = (map.width, map.height);
            let mut sum = 0.0f64;
            for y in h / 2..h {
                let el = (0.5 - (y as f32 + 0.5) / h as f32) * std::f32::consts::PI;
                let cell = (std::f32::consts::TAU / w as f32) * (std::f32::consts::PI / h as f32) * el.cos();
                for x in 0..w {
                    sum += crate::sky::luminance(vec3f(map.data[y * w + x][0], map.data[y * w + x][1], map.data[y * w + x][2])) as f64 * cell as f64;
                }
            }
            sum
        };
        let glitter = |width: usize, held: bool| {
            let env = if held { Env::new(&p).with_held_floor() } else { Env::new(&p) };
            let mut dark = if held { Env::new(&p).with_held_floor() } else { Env::new(&p) };
            dark.glints.clear();
            energy(&env.bake_par(width, four_threads)) - energy(&dark.bake_par(width, four_threads))
        };
        let reference = glitter(2048, false);
        assert!(reference > 0.0);
        for (width, held) in [(256, false), (512, false), (1024, false), (512, true), (1024, true)] {
            let e = glitter(width, held);
            println!("{width} wide{}: the glitter's light {e:.4} ({:.3} of 2048's)", if held { ", held" } else { "" }, e / reference);
            assert!((e / reference - 1.0).abs() < 0.02, "{width}, held {held}: {e} against {reference}");
        }
    }

    /// Plan hdri-8 §3 and Q6, T2: a wet ground's puddles lie by the floor's kind, in its own hollows: none on Grass
    /// until the water rises between the blades, on Sand only in its troughs past 0.8, in the stones' hollows from the
    /// start; the planes' deep hollows hold water, their crowns none.
    #[test]
    fn puddles_lie_by_the_floors_kind_in_its_hollows() {
        use super::{hollow_cover, wet_cover};
        assert_eq!(wet_cover(FloorKind::Grass, 0.7, 1.0), 0.0);
        assert!(wet_cover(FloorKind::Grass, 0.95, 0.0) > 0.2);
        assert_eq!(wet_cover(FloorKind::Sand, 0.7, 1.0), 0.0);
        assert!(wet_cover(FloorKind::Sand, 0.88, 1.0) > 0.5);
        assert_eq!(wet_cover(FloorKind::Snow, 0.5, 1.0), 0.0);
        for kind in [FloorKind::Rock, FloorKind::Road, FloorKind::Plaza, FloorKind::Mountain, FloorKind::Lake] {
            assert_eq!(wet_cover(kind, 0.3, 0.7), 0.7, "{kind:?}");
        }
        assert!(hollow_cover(0.9, 0.3) > 0.9 && hollow_cover(0.1, 0.3) == 0.0 && hollow_cover(0.3, 1.0) == 1.0);
        // in the map: Rock under rain, the planes' east half hollows, the west crowns
        let mut p = sun_floor(30.0, "rock");
        p.sky.weather = Some(WeatherParams { kind: "clear".to_string(), wet_ground: 0.4, ..WeatherParams::default() });
        let env = Env::new(&p);
        let env = env.with_floor(planes_for(&Env::new(&p), 512, |d| FloorTexel { hollow: if d.x > 0.0 { 1.0 } else { 0.0 }, ..level([0.3, 0.3, 0.3], 0.5) }));
        let weather = env.weather.as_ref().unwrap();
        let (east, west) = (dir_from_az_el(90.0, -20.0), dir_from_az_el(270.0, -20.0));
        let cover = |d: Vec3f| env.floor_puddles(weather, d, &env.floor_at(d, Sampling::default()).unwrap(), weather::Puddles::Field);
        assert!(cover(east) > 0.999 && cover(west) == 0.0, "{} {}", cover(east), cover(west));
        let mut grass = p.clone();
        grass.floor = Some(floor_of("grass"));
        let env = Env::new(&grass);
        let env = env.with_floor(planes_for(&Env::new(&grass), 512, |_| FloorTexel { hollow: 1.0, ..level([0.1, 0.2, 0.05], 0.5) }));
        let weather = env.weather.as_ref().unwrap();
        assert_eq!(env.floor_puddles(weather, east, &env.floor_at(east, Sampling::default()).unwrap(), weather::Puddles::Field), 0.0, "grass holds no puddle at 0.4");
    }

    /// Plan hdri-8 §4.2: the packing round-trips within its codes, and the planes' handoff is made safe.
    #[test]
    fn plane_texels_pack_and_the_handoff_is_made_safe() {
        let t = FloorTexel { albedo: [0.2, 0.5, 0.9], key: 0.3, hollow: 0.6, water: 1.0, ice: 0.0, roughness: 0.7, sparkle: 0.1, front: 0.4, normal: [0.3, 0.9, -0.2], dist: 123.4 };
        let u = FloorTexel::unpack(&t.pack());
        for (a, b) in t.albedo.iter().zip(u.albedo) {
            assert!((a - b).abs() < 0.01 * a, "{a} {b}");
        }
        assert!((u.key - 0.3).abs() < 0.003 && (u.dist - 123.4).abs() < 0.1 && (u.normal[0] - 0.3).abs() < 1.0e-4);
        assert!((u.normal[0] * u.normal[0] + u.normal[1] * u.normal[1] + u.normal[2] * u.normal[2] - 1.0).abs() < 1.0e-5);
        for h in [0u16, 1, 0x03ff, 0x0400, 0x3c00, 0x7bff] {
            assert_eq!(super::f32_to_f16(super::f16_to_f32(h)), h, "{h:#06x}");
        }
        let short = FloorPlanes::new(0, 0, f32::NAN, f32::INFINITY, vec![[7u8; 16]; 1]);
        assert_eq!((short.width(), short.height(), short.top_deg(), short.eye_m(), short.bytes()), (2, 1, 0.0, 0.0, 32));
        assert_eq!(FloorPlanes::rows_for(1024, 3.2), (247, -3.1640625));
    }

    // ---- plan hdri-8 T7: the skyline meets the floor ----------------------------------------------------------------

    /// The skyline's block on (Turn 0), the band a test hands.
    fn skyline_on() -> SkylineParams {
        SkylineParams { on: true, seed: 3, turn_deg: 0.0, lights_by_day: 0.0, settings: Default::default() }
    }

    /// A strip `w` wide from +6 to -6 degrees, its texels by (strip u, elevation of the texel's centre, degrees).
    fn strip(w: usize, texel: impl Fn(f32, f32) -> [f32; 4]) -> Arc<skyline::SkylineBand> {
        let (top, bottom) = (6.0f32, -6.0f32);
        let h = ((top - bottom) / 360.0 * w as f32).round() as usize;
        let row = (top - bottom) / h as f32;
        let texels = (0..w * h).map(|i| texel((i % w) as f32 / w as f32 + 0.5 / w as f32, top - ((i / w) as f32 + 0.5) * row)).collect();
        Arc::new(skyline::SkylineBand::new(w, h, texels, Vec::new(), top, bottom))
    }

    /// The sea of the T7 tests: open sea north (equirect u 0.35 to 0.65), its shore `near_deg` down, land elsewhere.
    fn north_sea(near_deg: f32) -> Arc<SeaEdge> {
        Arc::new(SeaEdge::new((0..512).map(|i| {
            let u = (i as f32 + 0.5) / 512.0;
            if (0.35..0.65).contains(&u) { [0.0, near_deg.to_radians()] } else { [0.0; 2] }
        }).collect()))
    }

    /// The sea the strip hands is the floor's by angle, whatever its eye (D2, Q1): open water from the horizon down to
    /// its shore in the sea's columns (`SeaEdge::at`), a beach SEA_BEACH_M of the floor's own ground inward of it, the
    /// floor's own ground beyond and on the land's columns; under snow weather the sea stays open. The edge's columns
    /// read linearly and wrap; NaN and out-of-range edges are made safe.
    #[test]
    fn the_floors_sea_is_the_strips_by_angle() {
        let edge = SeaEdge::new(vec![[0.0, 0.1], [0.0, 0.3], [f32::NAN, 9.0]]);
        assert_eq!(edge.at(0.5 / 3.0), [0.0, 0.1]);
        assert!((edge.at(1.0 / 3.0)[1] - 0.2).abs() < 1e-6, "linear between columns");
        assert_eq!(edge.at(2.5 / 3.0), [0.0, std::f32::consts::FRAC_PI_2], "made safe");
        assert!((edge.at(0.0)[1] - edge.at(1.0)[1]).abs() < 1e-6, "wraps");
        assert_eq!(edge.texels().len(), 6);
        for (weather, kind) in [(None, "grass"), (Some("snow"), "grass"), (None, "road"), (None, "lake")] {
            let mut p = with_floor(&HdriParams::default(), Some(floor_of(kind)));
            p.skyline = Some(skyline_on());
            p.sky.weather = weather.map(|kind| WeatherParams { kind: kind.to_string(), ..WeatherParams::default() });
            let images = ImageSet { skyline_sea: Some(north_sea(5.0)), ..ImageSet::default() };
            let env = Env::new_with(&p, &images);
            let model = env.floor.as_ref().unwrap();
            assert!(model.sea().is_some() && model.mirrors() && model.rippled(), "{kind}: the sea is carried on");
            let at = |az: f32, el: f32| model.sample(dir_from_az_el(az, el), 0.0);
            // (a Lake's own water lies in front, north: the sea's columns there are its water whatever)
            let sea_az = if kind == "lake" { 160.0 } else { 0.0 };
            let (sea_az, sea_u) = (sea_az, 0.5 + sea_az / 360.0);
            if kind == "lake" {
                // the shore behind a Lake: move the sea there
                let images = ImageSet { skyline_sea: Some(Arc::new(SeaEdge::new((0..512).map(|i| {
                    let u = (i as f32 + 0.5) / 512.0;
                    if (sea_u - 0.05..sea_u + 0.05).contains(&u) { [0.0, 5f32.to_radians()] } else { [0.0; 2] }
                }).collect()))), ..ImageSet::default() };
                let env = Env::new_with(&p, &images);
                let model = env.floor.as_ref().unwrap();
                let at = |el: f32| model.sample(dir_from_az_el(sea_az, el), 0.0);
                assert!(at(-3.0).water > 0.999 && at(-7.0).water == 0.0, "{kind}: the sea over the shore sector");
                continue;
            }
            for el in [-0.2, -2.0, -4.9] {
                let far = at(sea_az, el);
                assert!(far.water > 0.999 && far.ice == 0.0, "{kind} {weather:?}: water at {el}: {far:?}");
            }
            // the shore 5 degrees down at the floor's eye of 1.7 m: 19.4 m out; the beach to 15.4 m (6.3 degrees)
            let beach = at(sea_az, -5.6);
            assert!(beach.water == 0.0 && (beach.albedo - if weather.is_some() { v3(SNOW_ALBEDO) } else { v3(FloorModel::recipe(FloorKind::Lake).albedo) }).abs().max_elem() < 1e-6, "{kind}: the beach {beach:?}");
            let inland = at(sea_az, -10.0);
            assert!(inland.water == 0.0 && inland.albedo != beach.albedo, "{kind}: the floor's own ground inland");
            assert_eq!(at(sea_az + 180.0, -2.0).water, 0.0, "{kind}: none on the land's columns");
        }
        // a Mountain takes no sea (Q4), and without the skyline no floor does
        let mut p = with_floor(&HdriParams::default(), Some(floor_of("mountain")));
        p.skyline = Some(skyline_on());
        let images = ImageSet { skyline_sea: Some(north_sea(5.0)), ..ImageSet::default() };
        assert!(Env::new_with(&p, &images).floor.as_ref().unwrap().sea().is_none(), "a Mountain");
        p.floor = Some(floor_of("grass"));
        p.skyline = Some(SkylineParams { on: false, ..skyline_on() });
        assert!(Env::new_with(&p, &images).floor.as_ref().unwrap().sea().is_none(), "the skyline off");
    }

    /// Plan hdri-8 §3.10 (D2): over the sea's columns the floor's water carries the strip's sea on below the band
    /// without a line. The strip here is the sea as the floor draws it (each texel the floorless-of-strip map's own water
    /// at its centre) and clear over the land's columns, as a strip that gives way to a floor draws them. Over the sea,
    /// the map's step across the band's bottom (1e-3 degrees above it against as far below) is the floor's own step
    /// there within 1e-4 of the water's light (the skirt test's bound: no skirt over the floor, the band's lowest degree
    /// fading into the same water), and below the band the map is the floor's alone, bit for bit, its water rippled.
    /// Without a floor the same strip's skirt shows below it (the premise).
    #[test]
    fn the_floors_water_meets_the_strips_sea() {
        let mut p = sun_floor(30.0, "grass");
        p.skyline = Some(skyline_on());
        let sea = north_sea(12.0);
        let images = ImageSet { skyline_sea: Some(sea.clone()), ..ImageSet::default() };
        let alone = Env::new_with(&p, &images);
        let water = |d: Vec3f| alone.base_under_skyline(d, None, Sampling::default());
        let band = strip(1024, |u, el| {
            if el >= 0.0 {
                [0.0; 4]
            } else if sea.at(u)[1] > 0.0 {
                let c = water(dir_at(u, el));
                [c.x, c.y, c.z, 1.0]
            } else {
                [0.0; 4]
            }
        });
        let images = ImageSet { skyline: Some(band.clone()), skyline_sea: Some(sea.clone()), ..ImageSet::default() };
        let env = Env::new_with(&p, &images);
        let eps = 1e-3;
        let (mut worst, mut n) = (0.0f32, 0);
        for i in 0..64 {
            let u = 0.37 + 0.26 * i as f32 / 63.0;
            let (above, below) = (dir_at(u, band.bottom_deg + eps), dir_at(u, band.bottom_deg - eps));
            let lum = |c: Vec3f| 0.2126 * c.x + 0.7152 * c.y + 0.0722 * c.z;
            let (map_step, floor_step) = (lum(env.radiance(above)) - lum(env.radiance(below)), lum(alone.radiance(above)) - lum(alone.radiance(below)));
            worst = worst.max((map_step - floor_step).abs() / lum(alone.radiance(below)));
            n += 1;
            for el in [band.bottom_deg - 0.01, band.bottom_deg - 1.0, band.bottom_deg - 3.0] {
                let d = dir_at(u, el);
                assert!(env.radiance(d) == alone.radiance(d), "u {u}, {el}: below the band the floor alone");
                assert!(env.floor.as_ref().unwrap().sample(d, 0.0).water > 0.999, "u {u}, {el}: its water");
            }
        }
        println!("{n} sea columns: the step across the band's bottom is the floor's own within {worst:.2e} of its light");
        assert!(worst < 1e-4, "{worst}");
        // the premise: a floorless map runs the strip on in its skirt
        let mut bare = p.clone();
        bare.floor = None;
        let (with, without) = (Env::new_with(&bare, &images), Env::new_with(&bare, &ImageSet { skyline_sea: Some(sea), ..ImageSet::default() }));
        let d = dir_at(0.5, band.bottom_deg - 1.0);
        assert!(with.radiance(d) != without.radiance(d), "the floorless skirt");
    }

    /// The direction at equirect `u` and elevation `el_deg` (a bake's mapping).
    fn dir_at(u: f32, el_deg: f32) -> Vec3f {
        vec(makepad_render_material::ibl::equirect_uv_to_dir([u, 0.5 - el_deg / 180.0]))
    }

    /// Plan hdri-8 §3.10 (Q2): the strip leaves all of its flat ground to the floor, and the floor shows under it as it
    /// is, its own puddles in it, dry or wet: a strip texel below the horizon lies over the floor by its own coverage,
    /// never scaled into the share it left (the wet strip's rule without a floor, `under_band`). The strip's light hands
    /// the floor (`SkylineLight::floor`) only with one.
    #[test]
    fn a_floor_shows_under_the_strips_flat_ground() {
        let band = strip(512, |u, el| if el >= 0.0 { [0.02, 0.02, 0.02, 1.0] } else if (u * 16.0) as usize % 2 == 0 { [0.01, 0.012, 0.008, 0.3] } else { [0.0; 4] });
        for wet in [None, Some(0.7)] {
            let mut p = sun_floor(30.0, "rock");
            p.skyline = Some(skyline_on());
            p.sky.weather = wet.map(|wet_ground| WeatherParams { kind: "rain".to_string(), wet_ground, ..WeatherParams::default() });
            let env = Env::new_with(&p, &ImageSet { skyline: Some(band.clone()), ..ImageSet::default() });
            assert!(env.skyline_light().floor && !Env::new(&HdriParams { floor: None, ..p.clone() }).skyline_light().floor);
            let (mut worst, mut n) = (0.0f32, 0);
            for i in 0..96 {
                let u = (i as f32 + 0.5) / 96.0;
                for el in [-0.8, -2.0, -4.5] {
                    let d = dir_at(u, el);
                    let s = band.sample(d, 0.0);
                    // (the floor as it is under this strip: its puddles mirror the strip standing over them)
                    let base = env.base_under_skyline(d, None, Sampling::default());
                    let want = match &env.weather {
                        Some(weather) => skyline::over_veiled(s, base, &|x| env.city_veil(weather, d, None, x, 0.0)),
                        None => skyline::over_veiled(s, base, &|x| x),
                    };
                    let got = env.base_at(d, None, Sampling::default());
                    worst = worst.max((got - want).abs().max_elem() / want.max_elem().max(1e-6));
                    n += 1;
                }
            }
            println!("wet {wet:?}: {n} looks under the strip, the floor as it is within {worst:.1e}");
            assert!(worst < 1e-5, "{wet:?}: {worst}");
        }
    }

    /// Plan hdri-8 Q3: with the skyline the Lake's water runs on under the strip to the horizon (Far shore applies only
    /// without the skyline, and the GPU's ask then takes its farthest), and without a weather it mirrors the strip
    /// standing over it (the city in the lake).
    #[test]
    fn the_lake_runs_to_the_horizon_under_the_strip() {
        let mut p = sun_floor(30.0, "lake");
        p.floor.as_mut().unwrap().far_shore_m = 50.0;
        let without = Env::new(&p);
        let model = without.floor.as_ref().unwrap();
        let ahead = |model: &FloorModel| model.sample(dir_from_az_el(0.0, -0.5), 0.0);
        assert!(ahead(model).water == 0.0 && model.ask_numbers()[0] == 50.0, "without the skyline the far bank lies past 50 m");
        p.skyline = Some(skyline_on());
        let band = strip(512, |u, el| if el >= 0.0 && el < 4.0 && (u - 0.5).abs() < 0.1 { [20.0, 16.0, 10.0, 1.0] } else { [0.0; 4] });
        let env = Env::new_with(&p, &ImageSet { skyline: Some(band), ..ImageSet::default() });
        let model = env.floor.as_ref().unwrap();
        assert!(ahead(model).water > 0.999 && model.ask_numbers()[0] == FLOOR_FAR_SHORE_RANGE.1, "under the skyline the water runs to the horizon");
        let bare = Env::new(&p);
        let d = dir_from_az_el(0.0, -2.0);
        let (city, sky) = (env.radiance(d), bare.radiance(d));
        assert!(city.max_elem() > 1.2 * sky.max_elem(), "the lit city mirrored in the clear lake: {city:?} against the sky's {sky:?}");
    }

    /// Plan hdri-8 Q4: a Mountain's valley takes everything below the horizon from the strip, its sea and lakes too: the
    /// strip keeps only what stands above it. Below the horizon the map is the floor's alone (a strip opaque there,
    /// as its sea would be), above it the strip's.
    #[test]
    fn the_mountain_takes_all_below_the_horizon() {
        let mut p = sun_floor(30.0, "mountain");
        p.skyline = Some(skyline_on());
        let band = strip(512, |_, el| if el >= 0.0 { [0.03, 0.03, 0.04, 1.0] } else { [0.05, 0.1, 0.2, 1.0] });
        let images = ImageSet { skyline: Some(band.clone()), skyline_sea: Some(north_sea(5.0)), ..ImageSet::default() };
        let env = Env::new_with(&p, &images);
        let alone = Env::new(&p);
        for i in 0..64 {
            let u = (i as f32 + 0.5) / 64.0;
            for el in [-0.05, -1.0, -5.9, -7.0] {
                let d = dir_at(u, el);
                assert!(env.radiance(d) == alone.radiance(d), "u {u}, {el}: the valley");
            }
            let up = dir_at(u, 3.0);
            assert!((env.radiance(up) - vec3f(0.03, 0.03, 0.04) * env.scale()).abs().max_elem() < 1e-6, "u {u}: the strip above");
        }
    }

    /// Plan hdri-8 §6 with the skyline: without the skyline (no block, or its block off) a sea handed with the images
    /// changes nothing, and with the skyline a floor without a sea (all land) bakes as the floor under the skyline did
    /// before T7 but for the strip's give-way: every bake of these is bit-identical to the one without the sea.
    #[test]
    fn the_skyline_off_leaves_the_floor_as_it_was() {
        for kind in ["grass", "lake", "road"] {
            for block in [None, Some(SkylineParams { on: false, ..skyline_on() })] {
                let mut p = sun_floor(30.0, kind);
                p.floor.as_mut().unwrap().far_shore_m = 80.0;
                p.skyline = block;
                let plain = Env::new(&p);
                let with_sea = Env::new_with(&p, &ImageSet { skyline_sea: Some(north_sea(8.0)), ..ImageSet::default() });
                assert!(with_sea.floor.as_ref().unwrap().sea().is_none() && !with_sea.floor.as_ref().unwrap().under_skyline());
                assert!(plain.bake(128) == with_sea.bake(128), "{kind}: the sea of a skyline that is off");
                assert_eq!(plain.floor.as_ref().unwrap().ask_numbers(), p.floor.as_ref().unwrap().clamped().kind_numbers(), "{kind}: the numbers as set");
            }
        }
    }
}
