//! Weather over the sky (phase 1b).
//!
//! A weather **kind** is a preset over the sky's existing fields, applied when
//! the map is built and never written back into the params: it raises the
//! haze, closes the cloud deck and softens it ([`weathered_sky`]), and brings
//! floors for the weather's own effects ([`effects`]). The kinds follow
//! apps/apps/weather's `SkyKind` classes (clear, overcast, rain, snow, fog, thunder
//! as "storm") plus "hazy" ([`kind_for_sky_kind`]).
//!
//! The effects, in the order they are drawn over the dry sky:
//! - **Ground.** The ground is lit by the sky the map draws: under a closed
//!   deck by the deck's light, not by the clear sky's sun (`Env` measures the
//!   gain once per map, the plan owner's D7, wherever anything covers the
//!   sky, with or without a weather: [`relit_ground`]). Snow is a ground
//!   albedo of 0.8 (through the weathered ground colour). Wet ground mirrors
//!   the sky by water's Fresnel reflectance, the bolt included, as a dull
//!   sheen on damp ground (blurred by its film's rough facets in the map,
//!   `DAMP_SLOPES`, `Env::damp_sheen`) and as a flat mirror in fbm puddles. Under rain the
//!   puddles do not mirror flat (rain_water.rs, `Env::rain_puddle`): each drop
//!   leaves a ring of capillary-gravity waves, the young rings turn the mirror
//!   where a texel resolves them and the rest of the rain's slopes spread it
//!   into a sheen; the floor's lake and sea take the same slopes.
//! - **Rain.** Haze that greys the distance, with virga: shafts hanging under
//!   the deck toward the horizon, darker curtains over the haze and what is
//!   behind it. An environment map holds no streaks.
//! - **Fog.** A veil lying on the ground: thin overhead, opaque toward the
//!   horizon, glowing toward the sun; dense at 1, when only the ground at the
//!   feet shows through it. It spreads round the sky the sunlight it takes
//!   out of the sun's beam, and no more (D7).
//! - **Bows.** The sunlit fog sends back a fog bow (rainbow.rs, `Weather::with_bows`): single scattering of the sun's
//!   beam through the slab by its drops' bow phase, where the sun is up and lights it (under a closed deck or behind a
//!   cloud the sun under the clouds is gone, and the bow with it). The rain's rainbow stands in the showers' shafts
//!   (cloud_placed.rs), not in the veil, which has no place.
//! - **Lightning.** A bolt from the deck toward the horizon and a flash lobe
//!   around its top that fades out at the horizon, standing inside the rain.
//!   Its channel is halved again and again with each midpoint pushed aside
//!   (jagged at every scale), forks leave it and fork again, fading toward
//!   their tips, and the air round its coarse shape glows violet (`build_bolt`):
//!   one per lightning layer (`BoltPlace::of_layer`: placed, sized, turned and
//!   seeded by the layer; `Bolts` draws them on a map with no weather), and the
//!   weather's own seeded bolt where its Lightning tick asks (an older form;
//!   no kind brings one). A bake averages the channel over each texel, so the
//!   bolt's light does not depend on the bake's width (D7).
//!
//! The rain haze and the fog are lit by the dome as the map draws it (under a
//! deck, the deck's own light), greyed as the clouds grey it.
//!
//! Directions are in the map's own frame (before the map rotation); radiance
//! is in the atmosphere's units.

use makepad_draw::*;
use super::cloud_facts::CloudFacts;
use super::clouds::hg_phase;
use super::noise::{fbm2, fbm3_seen, hash01};
use super::rain_water::RainOnWater;
use super::rainbow::{bows_share, Bow, Drops, BOW_PASS};
use super::{dir_from_az_el, LightParams, SkyParams, WeatherKind, WeatherParams, LIGHTNING_GLOW_RGB, LIGHTNING_WIDTH_DEG, WEATHER_FOG_SEA_RANGE, WEATHER_FOG_TOP_RANGE};
use crate::sky::luminance;

/// Snow on the ground: albedo 0.8.
pub(crate) const SNOW_ALBEDO: [f32; 3] = [0.8, 0.8, 0.8];
/// The viewer's height above the ground: how near the ground below is.
pub(crate) const EYE_M: f32 = 2.0;

/// Fog's optical depth straight up is FOG_ZENITH times its thickened amount
/// (`thickened`); the layer is FOG_HEIGHT_M thick and a level path through it
/// is capped at FOG_RANGE_M (the Earth curves away).
const FOG_ZENITH: f32 = 2.5;
const FOG_HEIGHT_M: f32 = 150.0;
const FOG_RANGE_M: f32 = 6000.0;
/// Fog thickens steeply over the last stretch of its range: its depth goes
/// with fog x (1 + FOG_DENSE x fog^16). The kinds' amounts (0.7 and under)
/// stay within 2.5 % of linear, about 330 m of sight at the ground at 0.7,
/// and fog 1 is dense fog, 11 times as deep as 0.7: about 30 m of sight.
const FOG_DENSE: f32 = 7.0;
/// Fog's forward scattering (Henyey-Greenstein g) and the share of the sun's
/// light it spreads evenly by its many scatterings: the shape of its glow,
/// whose whole light is what the fog takes out of the sun's beam (D7).
const FOG_G: f32 = 0.6;
const FOG_DIFFUSE: f32 = 0.6;
/// Under a fog's top (`Weather::fog_phase`): the share of its glow in the droplets' narrow forward lobe, and that
/// lobe's g (half its light within about 10 degrees of the sun).
const FOG_PEAK_SHARE: f32 = 0.75;
const FOG_PEAK_G: f32 = 0.9;
/// The sphere the fog's glow is summed over once per map: rows equally spaced
/// in the sine of the elevation (equal solid angles), fine enough for the
/// slab's steep edge at the horizon, by columns of azimuth.
const FOG_SUM_ROWS: usize = 256;
const FOG_SUM_COLUMNS: usize = 64;
/// A sea of fog under the eye (`Weather::sea_depth`): its density rises from nothing at its top to the whole over the
/// SEA_RAMP_M under it, so a tower's foot goes into it over a few metres; its top heaves SEA_RELIEF_M (one standard
/// deviation) in billows whose first octave is SEA_RELIEF_CELL_M across, over SEA_RELIEF_OCTAVES octaves; its droplets
/// send back SEA_ALBEDO of the light on it, a flank turned from the sun still SEA_TRANSLUCENT of what a level top
/// takes (the light through the billow); the air between the eye and the top keeps exp(-t / SEA_AIR_M) of it.
const SEA_RAMP_M: f32 = 120.0;
const SEA_RELIEF_M: f32 = 14.0;
const SEA_RELIEF_CELL_M: f32 = 320.0;
const SEA_RELIEF_OCTAVES: u32 = 3;
const SEA_ALBEDO: f32 = 0.8;
const SEA_TRANSLUCENT: f32 = 0.1;
const SEA_AIR_M: f32 = 25000.0;
/// The steepest a billow of the sea's top rises (its height over its run): about three of SEA_RELIEF_M's deviations
/// over half the first octave's cell.
const SEA_SLOPE: f32 = 0.35;
/// A sea's gaps (`Weather::sea_thickness`): the share of its density left in them, and their patches' size (m).
const SEA_THIN: f32 = 0.25;
const SEA_GAP_CELL_M: f32 = 700.0;
/// A sea's swell (`Weather::sea_relief`): how far its top rises and sinks over its mean (m, about one spread) and
/// across how much (m).
const SEA_SWELL_M: f32 = 9.0;
const SEA_SWELL_CELL_M: f32 = 900.0;
/// The mist a wall's foot draws up out of a sea (`Weather::sea_path`): how high over the top it reaches (m), its streaks'
/// width (m) and the depth of it (m at the fog's density) seen across the wall at the top.
const SEA_WISP_M: f32 = 30.0;
const SEA_CLIMB_CELL_M: f32 = 250.0;
/// The lumps inside a sea's top layer (`Weather::sea_path`): their size (m).
const SEA_LUMP_CELL_M: f32 = 50.0;
const SEA_WISP_CELL_M: f32 = 6.0;
const SEA_WISP_DEPTH_M: f32 = 25.0;

/// Rain 1 has this optical depth straight up, through a slab up to the deck.
const RAIN_ZENITH: f32 = 1.2;
const RAIN_RANGE_M: f32 = 12_000.0;
/// Rain is a dull grey of the ambient; falling snow is nearly white.
const RAIN_ALBEDO: f32 = 0.6;
const SNOWFALL_ALBEDO: f32 = 0.9;
/// The share of the light the rain and the fog take out of a light's beam that they scatter forward, close round it
/// (plan hdri-6 R4: lights shine through): a light seen through them keeps exp(-(1 - LIGHT_FORWARD) tau) of its light
/// (`light_through`), its glow, where a surface keeps exp(-tau). Fog and rain droplets are many wavelengths across and
/// scatter mostly forward; 0.75 is the brief's start, which shows the Rain kind's city lights 1-2 km off.
pub(crate) const LIGHT_FORWARD: f32 = 0.75;
/// The most a shaft of virga darkens the rain haze and what is behind it.
const VIRGA_DARKEN: f32 = 0.5;
/// Radius of the circle the shaft noise is read on (cells): the azimuth wraps
/// around it without a seam. 5 gives shafts some ten degrees apart.
const VIRGA_RING: f32 = 5.0;
/// How far the wind leans the shafts (radians of azimuth per unit of sine).
const VIRGA_SLANT: f32 = 0.6;

/// The bolt's shape, after the midpoint-displacement bolts of NVIDIA's
/// lightning sample and drilian's write-up: the channel from the deck to its
/// foot is halved BOLT_LEVELS times, every new midpoint pushed across its
/// piece by up to the piece's length times the level's kink (KINK_COARSE for
/// the whole channel, KINK_FINE for the last pieces: a gentle wander with
/// sharp small kinks, as photographed bolts are), so it is jagged at every
/// scale; 8 levels make pieces of a 256th of the channel, a texel of a 4K map.
const BOLT_LEVELS: usize = 8;
const KINK_COARSE: f32 = 0.15;
const KINK_FINE: f32 = 0.32;
/// How far the foot may lean off below the top, a share of the channel's drop.
const BOLT_LEAN: f32 = 0.15;
/// Forks: when a piece is halved at a level it may fork at the new midpoint,
/// with the level's chance times the layer's branches / 2. The fork leaves
/// FORK_TURN radians off the piece's way (between the two), toward either
/// side, FORK_LENGTH times as long as the half it leaves from (so early forks
/// are long and late ones twigs), and is halved like the channel at the
/// levels that follow: its own forks branch off it in turn.
const FORK_CHANCE: [f32; BOLT_LEVELS] = [0.7, 0.9, 0.9, 0.85, 0.75, 0.5, 0.2, 0.0];
const FORK_TURN: [f32; 2] = [0.3, 0.8];
const FORK_LENGTH: [f32; 2] = [0.7, 1.6];
/// The most a fork's way may rise (the sine of its slope; below 0 it falls).
const FORK_RISE: f32 = -0.15;
/// A fork's brightness where it leaves, a share of the channel's there (rolled
/// evenly in its logarithm: most forks are faint, a few nearly as bright as the
/// channel), and at its tip, a share of its start: only the channel that
/// reaches the ground carries the stroke's full current, so in a photograph
/// it clips white while its forks show as thin violet lines that fade out
/// toward their tips. No fork leaves a channel dimmer than FORK_MIN.
const FORK_WEIGHT: [f32; 2] = [0.004, 0.15];
const FORK_TIP: f32 = 0.03;
const FORK_MIN: f32 = 1.0e-5;
/// The channel's core, its halo and the glow of the air round it: peak
/// radiances (the channel's own, 1 along the main channel) and widths
/// (radians: 0.05, 0.23 and 2 degrees). The core is far thinner than a texel
/// below 8K, so a bake averages it over the texel and it draws as a line a
/// texel or two wide whatever the bake's width; the halo is the bloom a camera
/// sees round it; the glow is the rain and air lit by the stroke, drawn round
/// the channel's coarse shape (its pieces after GLOW_LEVELS halvings) and only
/// the brightest forks.
const BOLT_CORE: f32 = 4200.0;
const BOLT_HALO: f32 = 14.0;
const BOLT_GLOW: f32 = 1.6;
const CORE_SIGMA: f32 = 0.0008;
const HALO_SIGMA: f32 = 0.003;
const GLOW_SIGMA: f32 = 0.035;
const GLOW_LEVELS: usize = 4;
const GLOW_MIN_WEIGHT: f32 = 0.05;
/// How far from a piece's centre line its halo is looked for: past it the
/// halo is under e^-36 of its peak, wherever a mitred end puts the piece.
const HALO_REACH: f32 = 9.0 * HALO_SIGMA;
/// A bake draws the channel from pieces no shorter than DETAIL_TEXELS of its
/// texels: from the fine pieces where its texels are as small, else from every
/// 2nd, 4th ... point of each channel (DETAIL_LEVELS in all), each such piece
/// carrying the light of the fine ones it stands for: as much light, from
/// fewer pieces.
const DETAIL_TEXELS: f32 = 0.5;
const DETAIL_LEVELS: usize = 6;
/// A texel at least TENT_SIGMAS core widths across holds the core's light of
/// each piece through a smooth bell three texels wide each way round its
/// centre (`tent`): the bells of the texels add up to 1 everywhere, so the
/// pieces' lengths, and the channel's light, add up exactly at every width,
/// and the core falls off smoothly from texel to texel, so a look between
/// texels (a caster's bloom samples the light behind it) reads it alike
/// wherever it falls (through a tent two texels wide, which peaks sharply,
/// 0.65 to 1.33 of the mean as the caster moved). Read along and across each piece instead (the profile averaged over
/// the texel, `cover`), as a finer bake reads it, short pieces held it only on
/// average: 0.89 to 1.10 of it from 96 to 192 wide; through the texel's square
/// alone the core was a hard-edged band the bloom's samples caught once or
/// twice, which bloomed 0.72 to 1.21 of the mean as a caster moved.
const TENT_SIGMAS: f32 = 6.0;
/// The cell of the grid a bolt keeps its pieces in (radians of its plane).
const BOLT_CELL: f32 = 0.01;
/// How a sum over directions (a window key's integral, D1) reads the channel:
/// as a bake of texels CHANNEL_FOOTPRINT wide draws it (`lightning`'s
/// `texel`), the pieces added up as every bake adds them, sampled
/// CHANNEL_STEP apart where it runs (`fine_step_near`). Averaged over four
/// times the spacing, jittered samples hold the bolt's light to well under a
/// percent. CHANNEL_REACH is how far from the centre line the averaged core
/// and halo reach: four halo widths, plus half the footprint (the glow is
/// smooth at a key's own spacing).
pub const CHANNEL_FOOTPRINT: f32 = 0.0084;
const CHANNEL_STEP: f32 = 0.25 * CHANNEL_FOOTPRINT;
const CHANNEL_REACH: f32 = 4.0 * HALO_SIGMA + 0.5 * CHANNEL_FOOTPRINT;
/// The bolt's plane (x = turn x cos(elevation), y = elevation) shears the sky
/// by turn x sin(elevation), under 0.5 where the channel runs: a distance in
/// it is at most this many times the angle between the two directions.
const CHANNEL_PLANE_SLACK: f32 = 1.5;
/// The flash: the cloud around the channel's top, lit from inside. Radiance at
/// its centre, its width (14 degrees) and the cosine past which it is nothing.
const FLASH: f32 = 3.0;
const FLASH_SIGMA: f32 = 0.25;
const FLASH_COS_MIN: f32 = 0.64;
/// The bolt's colours from its glow's (`LightningParams::glow_rgb`, violet by
/// default), its luminance held to the default's so the colour sets only hue
/// and saturation: the air's glow is that colour, the halo and the lit cloud
/// are it moved this far toward white, the core (which clips white in any
/// photograph) further still; each at the luminance the violet bolt had.
const HALO_WHITE: f32 = 0.3;
const FLASH_WHITE: f32 = 0.45;
const CORE_WHITE: f32 = 0.7;
const CORE_LUMINANCE: f32 = 0.87;
const HALO_LUMINANCE: f32 = 0.71;
const FLASH_LUMINANCE: f32 = 0.75;

/// Water's reflectance head-on (Schlick's F0).
pub(crate) const WATER_F0: f32 = 0.02;
/// Wet ground is darker (water fills its pores) and has a dull sheen.
const WET_DARKEN: f32 = 0.45;
const WET_SHEEN: f32 = 0.5;
/// The slopes (variance per axis) of the film of water on damp ground between the puddles: the film fills the
/// ground's fine texture (its pores, under half a millimetre) and follows its coarse texture (a road's macrotexture:
/// profile depths of 0.2-3 mm over wavelengths of 0.5-50 mm), whose slopes are of the order of 0.2. So damp ground
/// mirrors the sky through facets of an RMS slope of 0.2 (Beckmann's m, 0.02 per axis): a blurred sheen drawn out
/// toward the eye, the streaks of a wet road, where a puddle's level water mirrors sharply (`Env::damp_sheen`).
/// A paved ground's: the Road's asphalt and the Plaza's stones (`floor::damp_slopes` gives each ground its own).
pub(crate) const DAMP_SLOPES: f32 = 0.02;
/// A granular ground's film (damp sand, slush, the plain ground's sand and soil): the water stands in the necks between
/// grains of 0.1-2 mm and the surface over them is the grains' caps with their menisci. The bare caps' slopes run to
/// 30-40 degrees (an RMS slope of 0.5); the water levels the menisci between them, and saturated sand at a swash line
/// is a near-level film (about 0.01 per axis, measured on a beach toward a low sun). Damp ground lies between: an RMS
/// slope of about 0.35 (0.06 per axis). At 0.125 its facets turned some 20 degrees toward the eye met a grazing look
/// at a Fresnel of 0.1-0.15 and mirrored the sky 30-50 degrees up, so wet sand toward the sun read as dry. Its sheen
/// is a soft brightening toward the light, 20-30 degrees wide.
pub(crate) const DAMP_SLOPES_GRAINS: f32 = 0.06;
/// A stony ground's film (gravel, the rock's stones, a mountain's scree, a lake's shore): wet stones of centimetres
/// to decimetres, rounded, their faces at any tilt up to their flanks: an RMS slope of about 0.7 (0.25 per axis).
pub(crate) const DAMP_SLOPES_STONES: f32 = 0.25;
/// Wet grass's film: drops and sheets on blades that stand at every tilt (grasses' leaves are mostly steep), an RMS
/// slope of about 1 (0.5 per axis): the dew's diffuse glow round the light's mirror direction, no mirror image.
pub(crate) const DAMP_SLOPES_BLADES: f32 = 0.5;
/// What shows of the ground through a puddle.
const PUDDLE_BOTTOM: f32 = 0.35;
/// Metres per cell of the puddle noise across the ground's fall and along it, and the distances between which the
/// puddles blur into their mean share (they are below a texel out there). Standing water lies in the ground's hollows,
/// which run long with its fall: the noise is the ground under the water's line, its cells 2.25 times longer along
/// the fall than across, read through a warp of PUDDLE_WARP_M by a PUDDLE_WARP_CELL_M field so the hollows wind. (One
/// isotropic 1.5 m fbm cut at a 0.06 ramp drew a camouflage of hard-edged blotches, unrelated to any hollow.)
const PUDDLE_M: f32 = 2.0;
const PUDDLE_ALONG_M: f32 = 4.5;
const PUDDLE_WARP_M: f32 = 5.0;
const PUDDLE_WARP_CELL_M: f32 = 15.0;
/// The fall's direction over the plain ground (radians from east toward south).
const PUDDLE_FALL: f32 = 0.6;
/// Half the width of the water's edge in the noise (its middle over the threshold, `puddle_share`'s): the water thins
/// to a film over the ground's slope there, a sheen where it is shallowest, and the damp ground beyond.
const PUDDLE_EDGE: f32 = 0.05;
const PUDDLE_FADE_START_M: f32 = 30.0;
const PUDDLE_FADE_END_M: f32 = 200.0;
/// sin(3 deg): the band below the horizon over which the atmosphere blends its
/// ground into the horizon haze (atmosphere.rs, GROUND_BLEND_DEG).
const GROUND_BLEND: f32 = 0.0523;

/// What a kind asks of the sky: floors and a ceiling over the sky's own
/// fields, floors under the weather's effects, and how much light the deck
/// passes to the clouds' undersides. (The ground is lit by the sky the map
/// draws: `Env::measure_ground_gain`, `relit_ground`.)
struct KindPreset {
    haze_min: f32,
    coverage_min: f32,
    sharpness_max: f32,
    fog: f32,
    rain: f32,
    wet_ground: f32,
    snow: bool,
    lightning: bool,
    cloud_gain: f32,
}

/// Fair weather: nothing asked.
const FAIR: KindPreset = KindPreset {
    haze_min: 0.0,
    coverage_min: 0.0,
    sharpness_max: 1.0,
    fog: 0.0,
    rain: 0.0,
    wet_ground: 0.0,
    snow: false,
    lightning: false,
    cloud_gain: 1.0,
};

/// The kind's floors as `w` draws them: under a sea of fog below the eye (`fog_top_m` in WEATHER_FOG_SEA_RANGE) the
/// eye stands over the inversion, in the fair air over the cloud, so only the kind's fog is kept (the cover, haze and
/// wet ground it brings are those of the overcast under it).
fn kind_preset(w: &WeatherParams) -> KindPreset {
    let kind = preset(w.kind());
    match w.fog_top_m {
        Some(top) if top.is_finite() && top <= WEATHER_FOG_SEA_RANGE.1 => KindPreset { fog: kind.fog, ..FAIR },
        _ => kind,
    }
}

fn preset(kind: WeatherKind) -> KindPreset {
    match kind {
        WeatherKind::Clear => FAIR,
        WeatherKind::Hazy => KindPreset { haze_min: 3.0, fog: 0.08, ..FAIR },
        WeatherKind::Overcast => KindPreset { haze_min: 1.5, coverage_min: 0.95, sharpness_max: 0.25, fog: 0.03, ..FAIR },
        WeatherKind::Fog => KindPreset {
            haze_min: 2.0,
            coverage_min: 0.9,
            sharpness_max: 0.2,
            fog: 0.7,
            wet_ground: 0.2,
            ..FAIR
        },
        WeatherKind::Rain => KindPreset {
            haze_min: 2.0,
            coverage_min: 1.0,
            sharpness_max: 0.2,
            fog: 0.1,
            rain: 0.6,
            wet_ground: 0.7,
            cloud_gain: 0.7,
            ..FAIR
        },
        WeatherKind::Storm => KindPreset {
            haze_min: 2.5,
            coverage_min: 1.0,
            sharpness_max: 0.3,
            fog: 0.12,
            rain: 0.9,
            wet_ground: 0.9,
            // (its bolts are lightning layers: the app adds one with the kind; the Lightning tick still adds the
            // weather's own seeded bolt to any kind, for older files)
            cloud_gain: 0.45,
            ..FAIR
        },
        WeatherKind::Snow => KindPreset {
            haze_min: 1.5,
            coverage_min: 0.95,
            sharpness_max: 0.2,
            fog: 0.2,
            rain: 0.35,
            snow: true,
            cloud_gain: 0.85,
            ..FAIR
        },
    }
}

/// How much light a kind's deck passes to the clouds' undersides, its `cloud_gain`: Rain 0.7, Storm 0.45, Snow 0.85,
/// every other kind 1. The lift carries it into each older layer as its Brightness, the cirrus and the volume
/// included, since the gain darkens them too; a weather pick carries it into the layer it adds.
pub fn kind_cloud_gain(kind: WeatherKind) -> f32 {
    preset(kind).cloud_gain
}

/// The weather's own effects after the kind's floors: what is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Effects {
    pub fog: f32,
    pub rain: f32,
    pub wet_ground: f32,
    pub snow: bool,
    pub lightning: bool,
}

/// The effects of a weather block: each explicit number or tick, or the
/// kind's own amount when that is more. So a kind alone is complete, and the
/// numbers only add to it.
pub fn effects(w: &WeatherParams) -> Effects {
    // As clamp() holds it: its ranges and defaults are written once (L:231).
    let w = &w.clamped();
    let kind = kind_preset(w);
    Effects {
        fog: w.fog.max(kind.fog),
        rain: w.rain.max(kind.rain),
        wet_ground: w.wet_ground.max(kind.wet_ground),
        snow: w.snow || kind.snow,
        lightning: w.lightning || kind.lightning,
    }
}

/// A copy of the sky settings with the weather's kind folded into the fields
/// it presets: the haze and the cloud coverage raised to the kind's floors,
/// the sharpness lowered to its ceiling, the ground white under snow. The
/// layers are built from this copy; the stored params stay the user's. With
/// no weather, or kind "clear" and no snow, the copy equals the input. The
/// cover floor and the sharpness ceiling are the older clouds' (design §2.5):
/// over a cloud stack its layers are what they say, and only the haze and the
/// snow fold in.
pub fn weathered_sky(sky: &SkyParams) -> SkyParams {
    let mut out = sky.clone();
    let Some(weather) = &sky.weather else {
        return out;
    };
    let kind = kind_preset(weather);
    out.atmosphere.haze = out.atmosphere.haze.max(kind.haze_min);
    if sky.cloud_stack.is_none() {
        out.clouds.coverage = out.clouds.coverage.max(kind.coverage_min);
        out.clouds.sharpness = out.clouds.sharpness.min(kind.sharpness_max);
    }
    if effects(weather).snow {
        out.atmosphere.ground_color = SNOW_ALBEDO;
    }
    out
}

/// The rain on standing water of the weather block `w` (rain_water.rs), its drops placed by its seed: None where it asks
/// for calm water (`WeatherParams::rain_on_water` false), without rain, and under snow (the snow kind's rain is the
/// snowfall's haze, which leaves no rings, and its lake is frozen). Water under falling rain is never calm (the rainbow
/// lane, round 3: a calm mirror under rain showed the whole reflected bow round the ground), so a block that does not
/// say (None, files from before it) has the rain break it.
pub(crate) fn rain_on_water(w: &WeatherParams) -> Option<RainOnWater> {
    rain_on_water_of(w, &effects(w))
}

/// [`rain_on_water`] for the effects `drawn` of the block `w` (over a cloud stack, `drawn_effects`').
fn rain_on_water_of(w: &WeatherParams, drawn: &Effects) -> Option<RainOnWater> {
    if w.rain_on_water == Some(false) {
        return None;
    }
    if drawn.rain > 0.0 && !drawn.snow { RainOnWater::of(drawn.rain, w.seed) } else { None }
}

/// True where a Storm or Rain kind's rain falls from a placed storm alone (`CloudFacts::storm_rain`): their rain and fog
/// floors are a closed deck's, the same veil round the eye in every direction, which hid the storm in a flat grey. The
/// other kinds' fog is their own look (Fog, Hazy, Overcast) and stays.
fn under_storm_rain(w: &WeatherParams, facts: Option<&CloudFacts>) -> bool {
    facts.is_some_and(|facts| facts.storm_rain) && matches!(w.kind(), WeatherKind::Storm | WeatherKind::Rain)
}

/// The effects the weather block `w` draws over a cloud stack with the facts `facts` (None: on the older clouds):
/// [`effects`], but under a placed storm's own rain (`under_storm_rain`) the user's own Rain and Fog only. The storm
/// draws its shafts and its dark base itself; the kind keeps its wet ground, its haze and its bolts.
pub fn drawn_effects(w: &WeatherParams, facts: Option<&CloudFacts>) -> Effects {
    let mut drawn = effects(w);
    if under_storm_rain(w, facts) {
        let own = w.clamped();
        (drawn.rain, drawn.fog) = (own.rain, own.fog);
    }
    drawn
}

/// The kind for one of apps/apps/weather's `SkyKind` discriminants
/// (apps/apps/weather/src/model.rs: Clear = 0, Partly = 1, Overcast = 2, Rain = 3,
/// Snow = 4, Fog = 5, Thunder = 6, Unknown = 7), for a host that feeds live
/// weather. Partly cloudy is fair weather with the caller's own cloud cover.
pub fn kind_for_sky_kind(index: u32) -> WeatherKind {
    match index {
        2 => WeatherKind::Overcast,
        3 => WeatherKind::Rain,
        4 => WeatherKind::Snow,
        5 => WeatherKind::Fog,
        6 => WeatherKind::Storm,
        _ => WeatherKind::Clear,
    }
}

/// One stretch of the bolt in its own plane: x across (radians of great
/// circle from the bolt's azimuth), y elevation (radians).
struct BoltSegment {
    a: [f32; 2],
    b: [f32; 2],
    /// The unit direction of a-b in the bolt's plane, and its length: a
    /// texel's extent along and across the segment is measured on them.
    along: [f32; 2],
    length: f32,
    /// 1 along the main channel, less along a fork.
    weight: f32,
}

impl BoltSegment {
    fn new(a: [f32; 2], b: [f32; 2], weight: f32) -> BoltSegment {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let length = (dx * dx + dy * dy).sqrt();
        let along = if length > 0.0 { [dx / length, dy / length] } else { [0.0, -1.0] };
        BoltSegment { a, b, along, length, weight }
    }

    /// Where `p` lies against the segment's line: how far along it from a,
    /// and how far across it.
    fn place(&self, p: [f32; 2]) -> (f32, f32) {
        let (rx, ry) = (p[0] - self.a[0], p[1] - self.a[1]);
        (rx * self.along[0] + ry * self.along[1], (ry * self.along[0] - rx * self.along[1]).abs())
    }

    /// How much of a texel centred `t` along the segment lies beside the
    /// segment's own run, the texel's square seen along the segment as the
    /// two sides `sides` long it projects to: the share of the texel this
    /// segment's piece of the channel fills, so the pieces of one channel add
    /// up to it along the texel. Cut square at both ends, a piece leaves a
    /// wedge outside a kink that the next piece overlaps inside it, as much
    /// light either way: the channel holds its light, and its core is too thin
    /// for the wedges to show.
    fn cover(&self, t: f32, sides: [f32; 2]) -> f32 {
        (trapezoid_step(t, sides) - trapezoid_step(t - self.length, sides)).clamp(0.0, 1.0)
    }

    /// The segment's run weighed by the bell of the texel centred `p` (`wide`
    /// by `high` in the bolt's plane): the quadratic B-spline three texels
    /// wide across x times the same in y, each over its own side so that each
    /// integrates to 1. The bells of a grid of such texels add up to 1 / (wide
    /// x high), so the runs they weigh add up to the segment's length; the bell
    /// is smooth, so the core falls off evenly round the channel. Exact: the
    /// weight is a polynomial of the fourth degree between the points where the
    /// segment crosses a bell's joints (three-point Gauss-Legendre).
    fn tent(&self, p: [f32; 2], wide: f32, high: f32) -> f32 {
        let (a, d, size) = (self.a, [self.b[0] - self.a[0], self.b[1] - self.a[1]], [wide, high]);
        // Nothing of the segment within the bell's feet.
        for axis in 0..2 {
            let (lo, hi) = (a[axis].min(self.b[axis]), a[axis].max(self.b[axis]));
            if hi <= p[axis] - 1.5 * size[axis] || lo >= p[axis] + 1.5 * size[axis] {
                return 0.0;
            }
        }
        let mut cuts = [0.0f32; 10];
        let mut n = 0;
        cuts[n] = 0.0;
        n += 1;
        for axis in 0..2 {
            if d[axis] == 0.0 {
                continue;
            }
            for k in [-1.5f32, -0.5, 0.5, 1.5] {
                let t = (p[axis] + k * size[axis] - a[axis]) / d[axis];
                if t > 0.0 && t < 1.0 {
                    cuts[n] = t;
                    n += 1;
                }
            }
        }
        cuts[n] = 1.0;
        n += 1;
        let cuts = &mut cuts[..n];
        cuts.sort_unstable_by(|x, y| x.total_cmp(y));
        let bell = |x: f32| {
            let x = x.abs();
            if x < 0.5 {
                0.75 - x * x
            } else if x < 1.5 {
                0.5 * (1.5 - x) * (1.5 - x)
            } else {
                0.0
            }
        };
        let weight = |t: f32| {
            let along = |axis: usize| bell((a[axis] + d[axis] * t - p[axis]) / size[axis]) / size[axis];
            along(0) * along(1)
        };
        // Gauss-Legendre's three points on -1..1 and their weights.
        let (node, outer, inner) = ((0.6f32).sqrt(), 5.0 / 9.0, 8.0 / 9.0);
        let mut sum = 0.0f32;
        for pair in cuts.windows(2) {
            let (t0, t1) = (pair[0], pair[1]);
            if t1 > t0 {
                let (mid, half) = (0.5 * (t0 + t1), 0.5 * (t1 - t0));
                sum += half * (outer * (weight(mid - half * node) + weight(mid + half * node)) + inner * weight(mid));
            }
        }
        sum * self.length
    }
}

/// The unit direction from a to b (straight down for a point).
fn unit(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let length = (dx * dx + dy * dy).sqrt();
    if length > 0.0 { [dx / length, dy / length] } else { [0.0, -1.0] }
}

/// A channel of the bolt while it is built: its points from where it leaves
/// to its tip, the brightness at each, and the number its kinks are rolled on.
#[derive(Clone)]
struct Channel {
    id: u32,
    points: Vec<[f32; 2]>,
    weights: Vec<f32>,
}

impl Channel {
    /// Its pieces from every `step`th point (1: every point), appended to
    /// `out`; each carries the light of the fine pieces it stands for, so its
    /// brightness is theirs times their length over its own.
    fn segments(&self, step: usize, out: &mut Vec<BoltSegment>) {
        let (p, w) = (&self.points, &self.weights);
        let distance = |a: [f32; 2], b: [f32; 2]| ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
        let mut i = 0;
        while i + 1 < p.len() {
            let j = (i + step).min(p.len() - 1);
            let light: f32 = (i..j).map(|k| 0.5 * (w[k] + w[k + 1]) * distance(p[k], p[k + 1])).sum();
            let length = distance(p[i], p[j]);
            out.push(BoltSegment::new(p[i], p[j], if length > 0.0 { light / length } else { 0.5 * (w[i] + w[j]) }));
            i = j;
        }
    }
}

/// A bolt's pieces at one level of detail (`DETAIL_TEXELS`).
struct Detail {
    segments: Vec<BoltSegment>,
    grid: SegmentGrid,
    /// Half the longest piece: how far a piece's middle may lie from a point of it.
    reach_of_piece: f32,
    /// The square root of the share of each piece's light the weather lets through where it stands (`Weather`
    /// fills it; empty, as for `Bolts` on a map without weather, is all of it): a fine piece's where its middle
    /// stands, a coarser one's the mean of its fine pieces' by their light.
    haze: Vec<f32>,
    /// The fine pieces each piece stands for (indices into the fine detail's pieces, end excluded).
    fine: Vec<[u32; 2]>,
}

impl Detail {
    fn new(channels: &[Channel], step: usize) -> Detail {
        let (mut segments, mut fine) = (Vec::new(), Vec::new());
        let mut first = 0u32;
        for channel in channels {
            let from = segments.len();
            channel.segments(step, &mut segments);
            // The channel's fine pieces, taken `step` at a time (its last piece the rest).
            let pieces = channel.points.len().saturating_sub(1) as u32;
            for k in 0..(segments.len() - from) as u32 {
                fine.push([first + k * step as u32, (first + (k + 1) * step as u32).min(first + pieces)]);
            }
            first += pieces;
        }
        Detail {
            grid: SegmentGrid::new(&segments),
            reach_of_piece: segments.iter().fold(0.0f32, |m, s| m.max(0.5 * s.length)),
            haze: Vec::new(),
            segments,
            fine,
        }
    }
}

/// A bolt's pieces by where they stand: a grid of BOLT_CELL cells over the
/// bolt's plane, each listing the pieces whose middle lies in it.
struct SegmentGrid {
    origin: [f32; 2],
    columns: usize,
    rows: usize,
    /// Cell c's pieces are items[start[c]..start[c + 1]].
    start: Vec<u32>,
    items: Vec<u32>,
}

impl SegmentGrid {
    fn new(segments: &[BoltSegment]) -> SegmentGrid {
        let middle = |s: &BoltSegment| [0.5 * (s.a[0] + s.b[0]), 0.5 * (s.a[1] + s.b[1])];
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for s in segments {
            let m = middle(s);
            lo = [lo[0].min(m[0]), lo[1].min(m[1])];
            hi = [hi[0].max(m[0]), hi[1].max(m[1])];
        }
        if segments.is_empty() {
            return SegmentGrid { origin: [0.0; 2], columns: 0, rows: 0, start: vec![0], items: Vec::new() };
        }
        let columns = ((hi[0] - lo[0]) / BOLT_CELL) as usize + 1;
        let rows = ((hi[1] - lo[1]) / BOLT_CELL) as usize + 1;
        let cell_of = |s: &BoltSegment| {
            let m = middle(s);
            let (c, r) = (((m[0] - lo[0]) / BOLT_CELL) as usize, ((m[1] - lo[1]) / BOLT_CELL) as usize);
            r.min(rows - 1) * columns + c.min(columns - 1)
        };
        let mut start = vec![0u32; columns * rows + 1];
        for s in segments {
            start[cell_of(s) + 1] += 1;
        }
        for c in 0..columns * rows {
            start[c + 1] += start[c];
        }
        let mut fill = start.clone();
        let mut items = vec![0u32; segments.len()];
        for (i, s) in segments.iter().enumerate() {
            let c = cell_of(s);
            items[fill[c] as usize] = i as u32;
            fill[c] += 1;
        }
        SegmentGrid { origin: lo, columns, rows, start, items }
    }

    /// Calls `f` with each piece whose middle may lie within `radius` of `p`,
    /// until it returns true; whether one did.
    fn visit(&self, p: [f32; 2], radius: f32, mut f: impl FnMut(usize) -> bool) -> bool {
        if self.columns == 0 {
            return false;
        }
        let cell = |v: f32, o: f32| ((v - o) / BOLT_CELL).floor() as i64;
        let (c0, c1) = (cell(p[0] - radius, self.origin[0]).max(0), cell(p[0] + radius, self.origin[0]).min(self.columns as i64 - 1));
        let (r0, r1) = (cell(p[1] - radius, self.origin[1]).max(0), cell(p[1] + radius, self.origin[1]).min(self.rows as i64 - 1));
        for r in r0..=r1 {
            for c in c0..=c1 {
                let at = r as usize * self.columns + c as usize;
                for &i in &self.items[self.start[at] as usize..self.start[at + 1] as usize] {
                    if f(i as usize) {
                        return true;
                    }
                }
            }
        }
        false
    }
}

struct Bolt {
    /// Where it strikes, radians clockwise from north.
    azimuth: f32,
    /// The centre of the flash, just above the top.
    flash_dir: Vec3f,
    /// The channel and its forks, piece by piece: its fine pieces first, then every 2nd, 4th ... point's.
    details: Vec<Detail>,
    /// The length of the main channel's fine pieces (its drop over 2^BOLT_LEVELS).
    piece: f32,
    /// The coarse shape the air's glow lies round: the channel and its brightest forks after GLOW_LEVELS halvings.
    glow: Vec<BoltSegment>,
    /// Where the channel's light, and the glow's, may reach in the bolt's plane: [x0, x1, y0, y1].
    channel_box: [f32; 4],
    glow_box: [f32; 4],
    /// How far below the horizon (radians) the channel's light is looked for: -0.02 for a foot over the horizon, or
    /// more for a bolt a layer moved down or turned.
    floor: f32,
    /// The bolt's brightness (a layer's intensity_ev; 1 for the weather's own).
    gain: f32,
    /// Its core's, halo's, glow's and flash's colours (`BoltPlace::glow`).
    colors: [Vec3f; 4],
    /// Toward the top of its channel (its first point), where its flash lights the cloud from inside.
    top_dir: Vec3f,
    /// Its flash's share: 1, or over a cloud stack min(1, 4 x the cover at `top_dir`) (`Weather::with_flash_cover`).
    flash: f32,
}

/// The core's, halo's, glow's and flash's colours of a bolt whose glow is `glow` (HALO_WHITE and the rest): its
/// luminance held to LIGHTNING_GLOW_RGB's; black, or anything not a colour, is the default.
fn bolt_colors(glow: [f32; 3]) -> [Vec3f; 4] {
    let luminance = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let target = luminance(LIGHTNING_GLOW_RGB);
    let own = luminance(glow);
    let glow = if own > 1.0e-4 && own.is_finite() { glow.map(|c| c.max(0.0) * target / own) } else { LIGHTNING_GLOW_RGB };
    // The glow moved `share` toward white of its own luminance, then brought to `lum`.
    let shade = |share: f32, lum: f32| (vec3f(glow[0], glow[1], glow[2]) * (1.0 - share) + vec3f(target, target, target) * share) * (lum / target);
    [shade(CORE_WHITE, CORE_LUMINANCE), shade(HALO_WHITE, HALO_LUMINANCE), shade(0.0, target), shade(FLASH_WHITE, FLASH_LUMINANCE)]
}

/// Where a bolt stands and how it looks: the weather's own (`seeded`) or a lightning layer's (`of_layer`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoltPlace {
    /// Where it strikes, radians clockwise from north.
    pub azimuth: f32,
    /// The elevations of the channel's top and foot, radians.
    pub top: f32,
    pub foot: f32,
    /// How far it wanders sideways, 1 the weather's own bolt's.
    pub spread: f32,
    /// Turned about the middle of its channel, radians clockwise as seen.
    pub roll: f32,
    /// Its kinks and forks.
    pub seed: u32,
    /// How much it branches: 0 a bare channel, 2 a natural bolt's, 6 a dense tree of forks.
    pub forks: usize,
    /// Its brightness, 1 the natural one.
    pub gain: f32,
    /// Its glow's colour (`LightningParams::glow_rgb`).
    pub glow: [f32; 3],
}

impl BoltPlace {
    /// The weather's own bolt of `seed`: at a seeded azimuth, from 22..34 degrees up to its foot 0.5..2 up.
    pub fn seeded(seed: u32) -> BoltPlace {
        let roll = |index: usize, stream: i32| hash01(index as i32, stream, 0, seed ^ 0x0b01_7000);
        BoltPlace {
            azimuth: roll(0, 0) * std::f32::consts::TAU,
            top: (22.0 + 12.0 * roll(1, 0)).to_radians(),
            foot: (0.5 + 1.5 * roll(2, 0)).to_radians(),
            spread: 1.0,
            roll: 0.0,
            seed,
            forks: 2,
            gain: 1.0,
            glow: LIGHTNING_GLOW_RGB,
        }
    }

    /// A lightning layer's bolt (`LightningParams`), None for another kind or one switched off. The layer as clamp()
    /// holds it: its elevation is the channel's middle, its height the channel's run, its width the spread.
    pub fn of_layer(layer: &LightParams) -> Option<BoltPlace> {
        if !layer.enabled || !layer.is_lightning() {
            return None;
        }
        let l = layer.clamped();
        let block = l.lightning_params();
        let (middle, half) = (l.elevation_deg.to_radians(), 0.5 * l.height_deg.to_radians());
        Some(BoltPlace {
            azimuth: l.azimuth_deg.to_radians(),
            top: middle + half,
            foot: middle - half,
            spread: l.width_deg / LIGHTNING_WIDTH_DEG,
            roll: l.roll_deg.to_radians(),
            seed: block.seed,
            forks: block.branches as usize,
            gain: 2.0f32.powf(block.brightness_ev),
            glow: block.glow(),
        })
    }
}

/// A channel's number for the fork that leaves its piece `index` at `level`.
fn fork_id(parent: u32, level: usize, index: usize) -> u32 {
    let mut h = parent.wrapping_mul(0x9e37_79b1) ^ ((level as u32) << 24) ^ (index as u32).wrapping_mul(0x85eb_ca77);
    h ^= h >> 15;
    h = h.wrapping_mul(0xc2b2_ae3d);
    h ^ (h >> 13)
}

/// The seeded bolt (the module's notes: BOLT_LEVELS and the forks): the
/// channel from the deck to just over the horizon, halved level by level, the
/// forks leaving it on the way, and theirs. Each kink and fork is rolled on
/// its channel's number, its level and its place, so a bolt keeps its shape
/// when its branches change: more branches add forks to the same channel.
/// Placed by `place` (stretched sideways and turned when a layer asks).
fn build_bolt(place: &BoltPlace) -> Bolt {
    let seed = place.seed ^ 0x0b01_7000;
    let roll = |id: u32, level: usize, index: usize, stream: i32| hash01(index as i32, stream * 16 + level as i32, id as i32, seed);
    let lerp = |range: [f32; 2], t: f32| range[0] + (range[1] - range[0]) * t;
    let (azimuth, top, foot) = (place.azimuth, place.top, place.foot);
    let lean = (2.0 * roll(0, 0, 0, 0) - 1.0) * BOLT_LEAN * (top - foot);
    let density = 0.5 * place.forks as f32;
    let mut channels = vec![Channel { id: 0, points: vec![[0.0, top], [lean, foot]], weights: vec![1.0, 1.0] }];
    let mut coarse = Vec::new();
    for level in 0..BOLT_LEVELS {
        let kink = KINK_COARSE + (KINK_FINE - KINK_COARSE) * level as f32 / (BOLT_LEVELS - 1) as f32;
        let chance = (FORK_CHANCE[level] * density).min(0.9);
        let mut forks = Vec::new();
        for channel in channels.iter_mut() {
            let n = channel.points.len();
            let (mut points, mut weights) = (Vec::with_capacity(2 * n - 1), Vec::with_capacity(2 * n - 1));
            for i in 0..n - 1 {
                let (a, b) = (channel.points[i], channel.points[i + 1]);
                let (wa, wb) = (channel.weights[i], channel.weights[i + 1]);
                // The midpoint, pushed across the piece by up to `kink` of its length.
                let push = (2.0 * roll(channel.id, level, i, 1) - 1.0) * kink;
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                let m = [0.5 * (a[0] + b[0]) - dy * push, 0.5 * (a[1] + b[1]) + dx * push];
                let wm = 0.5 * (wa + wb);
                points.extend([a, m]);
                weights.extend([wa, wm]);
                if !(wm >= FORK_MIN && roll(channel.id, level, i, 2) < chance) {
                    continue;
                }
                // A fork from the midpoint, turned off the way the piece came.
                let id = fork_id(channel.id, level, i);
                let way = unit(a, b);
                let side = if roll(id, level, i, 3) < 0.5 { -1.0 } else { 1.0 };
                let turn = lerp(FORK_TURN, roll(id, level, i, 4));
                let turned = |angle: f32| {
                    let (s, c) = angle.sin_cos();
                    [way[0] * c - way[1] * s, way[0] * s + way[1] * c]
                };
                let mut d = turned(side * turn);
                // It runs on down from the deck, not along under it: the other side, or none.
                if d[1] > FORK_RISE {
                    d = turned(-side * turn);
                }
                if d[1] > FORK_RISE {
                    continue;
                }
                let (hx, hy) = (m[0] - a[0], m[1] - a[1]);
                let mut length = (hx * hx + hy * hy).sqrt() * lerp(FORK_LENGTH, roll(id, level, i, 5));
                // Only the channel reaches the ground: a fork ends over the foot.
                if d[1] < 0.0 {
                    length = length.min(((m[1] - foot - 0.002) / -d[1]).max(0.0));
                }
                if length < 1.0e-4 {
                    continue;
                }
                let start = wm * FORK_WEIGHT[0] * (FORK_WEIGHT[1] / FORK_WEIGHT[0]).powf(roll(id, level, i, 6));
                forks.push(Channel { id, points: vec![m, [m[0] + d[0] * length, m[1] + d[1] * length]], weights: vec![start, start * FORK_TIP] });
            }
            points.push(channel.points[n - 1]);
            weights.push(channel.weights[n - 1]);
            channel.points = points;
            channel.weights = weights;
        }
        channels.extend(forks);
        if level + 1 == GLOW_LEVELS {
            coarse = channels.iter().filter(|c| c.weights[0] >= GLOW_MIN_WEIGHT).cloned().collect();
        }
    }
    if !(place.spread == 1.0 && place.roll == 0.0) {
        // Stretched sideways and turned about the channel's middle, in the bolt's own plane.
        let middle = 0.5 * (top + foot);
        let (s, c) = place.roll.sin_cos();
        let moved = |p: [f32; 2]| {
            let (x, y) = (p[0] * place.spread, p[1] - middle);
            [x * c + y * s, middle - x * s + y * c]
        };
        for channel in channels.iter_mut().chain(coarse.iter_mut()) {
            channel.points.iter_mut().for_each(|p| *p = moved(*p));
        }
    }
    let details: Vec<Detail> = (0..DETAIL_LEVELS).map(|k| Detail::new(&channels, 1 << k)).collect();
    let mut glow = Vec::new();
    coarse.iter().for_each(|c| c.segments(1, &mut glow));
    let segments = &details[0].segments;
    let bounds = |segments: &[BoltSegment], margin: f32| {
        let mut b = [f32::MAX, f32::MIN, f32::MAX, f32::MIN];
        for s in segments {
            for p in [s.a, s.b] {
                b = [b[0].min(p[0]), b[1].max(p[0]), b[2].min(p[1]), b[3].max(p[1])];
            }
        }
        [b[0] - margin, b[1] + margin, b[2] - margin, b[3] + margin]
    };
    let channel_box = bounds(segments, HALO_REACH);
    let glow_box = bounds(&glow, 4.5 * GLOW_SIGMA);
    let low = channel_box[2] + HALO_REACH;
    // The top of its channel (its first point), where the flash stands just above.
    let start = channels[0].points[0];
    let turn = (azimuth + start[0] / start[1].cos().max(0.05)).to_degrees();
    Bolt {
        azimuth,
        flash_dir: dir_from_az_el(turn, start[1].to_degrees() + 4.0),
        piece: (top - foot).abs() / (1 << BOLT_LEVELS) as f32,
        details,
        glow,
        channel_box,
        glow_box,
        floor: if low >= 0.0 { -0.02 } else { low - 0.05 },
        gain: place.gain,
        colors: bolt_colors(place.glow),
        top_dir: dir_from_az_el(turn, start[1].to_degrees()),
        flash: 1.0,
    }
}

impl Bolt {
    /// Fills each detail's `haze` from the share of light the weather lets through along a direction: each piece's
    /// where its middle stands.
    fn shade(&mut self, haze: &dyn Fn(Vec3f) -> f32) {
        let fine: Vec<f32> = self.details[0].segments.iter().map(|s| haze(vec3f(0.0, (0.5 * (s.a[1] + s.b[1])).sin(), 0.0)).sqrt()).collect();
        let (pieces, rest) = self.details.split_first_mut().unwrap();
        for detail in rest {
            detail.haze = detail
                .fine
                .iter()
                .map(|r| {
                    let (mut light, mut seen) = (0.0f32, 0.0f32);
                    for i in r[0] as usize..r[1] as usize {
                        let piece = &pieces.segments[i];
                        light += piece.weight * piece.length;
                        seen += piece.weight * piece.length * fine[i];
                    }
                    if light > 0.0 { seen / light } else { 1.0 }
                })
                .collect();
        }
        pieces.haze = fine;
    }

    /// The detail a bake of `texel` (radians) draws: the finest whose pieces are no shorter than DETAIL_TEXELS of
    /// a texel (the fine pieces for a lookup along one direction, `texel` 0).
    fn detail(&self, texel: f32) -> &Detail {
        let ratio = DETAIL_TEXELS * texel / self.piece.max(1.0e-6);
        let level = if ratio > 1.0 { ratio.log2().ceil() as usize } else { 0 };
        &self.details[level.min(self.details.len() - 1)]
    }

    /// Where `d` lies in the bolt's plane: [across, elevation].
    fn plane_point(&self, d: Vec3f) -> [f32; 2] {
        let elevation = d.y.clamp(-1.0, 1.0).asin();
        let tau = std::f32::consts::TAU;
        let mut turn = d.x.atan2(-d.z) - self.azimuth;
        // Into -pi..pi: the bolt may stand on either side of north.
        turn -= tau * (turn / tau).round();
        [turn * elevation.cos(), elevation]
    }
}

/// Lightning layers' bolts on a map without weather (`Env`): drawn as the
/// weather's are, with no rain or fog between them and the eye.
pub struct Bolts(Vec<Bolt>);

impl Bolts {
    /// The enabled lightning layers' bolts; None when there are none.
    pub fn of_layers(lights: &[LightParams]) -> Option<Bolts> {
        let bolts: Vec<Bolt> = lights.iter().filter_map(BoltPlace::of_layer).map(|place| build_bolt(&place)).collect();
        (!bolts.is_empty()).then_some(Bolts(bolts))
    }

    /// Their light along `d`, as `Weather::lightning` draws a bolt.
    pub fn light(&self, d: Vec3f, texel: f32) -> Vec3f {
        let clear = |_: Vec3f| 1.0;
        self.0.iter().fold(Vec3f::default(), |sum, bolt| sum + bolt_light(bolt, d, texel, &clear))
    }

    /// `Weather::fine_step_near` for these bolts (and their mirror in water when `mirrors`).
    pub fn fine_step_near(&self, d: Vec3f, radius: f32, mirrors: bool) -> Option<f32> {
        self.0.iter().find_map(|bolt| bolt_fine_step(bolt, d, radius, mirrors))
    }

    /// These bolts with each flash as strong as the cloud round its channel's top (`Weather::with_flash_cover`).
    pub(crate) fn with_flash_cover(mut self, cover: &dyn Fn(Vec3f) -> f32) -> Bolts {
        for bolt in &mut self.0 {
            bolt.flash = flash_share(cover(bolt.top_dir));
        }
        self
    }
}

/// A flash's share over a cloud stack with a modern layer (design §2.6): min(1, 4 x the cover round the channel's
/// top). A bolt at Cover 0 lights no cloud, and a quarter's cover lights it whole. Elsewhere the share is 1.
fn flash_share(cover: f32) -> f32 {
    if cover > 0.0 { (4.0 * cover).min(1.0) } else { 0.0 }
}

/// One bolt's light along `d` (`Weather::lightning`), `haze` the share of its light the rain and fog let through
/// along a direction (1 with no weather; the channel's pieces read it from the bolt's `haze`).
fn bolt_light(bolt: &Bolt, d: Vec3f, texel: f32, haze: &dyn Fn(Vec3f) -> f32) -> Vec3f {
    // The flash is the cloud lit from inside, and the glow the air lit round
    // the channel: both fade out over the atmosphere's blend from the horizon
    // haze into the ground (D7).
    let above_ground = 1.0 - smooth(0.0, GROUND_BLEND, -d.y);
    let mut flash = 0.0f32;
    let cos_flash = d.dot(bolt.flash_dir);
    if bolt.flash > 0.0 && cos_flash > FLASH_COS_MIN {
        let angle = cos_flash.min(1.0).acos() / FLASH_SIGMA;
        // Over a cloud stack the flash is as strong as the cloud round the channel's top (design §2.6).
        flash = FLASH * (-0.5 * angle * angle).exp() * above_ground * bolt.flash;
    }
    let texel = if texel.is_finite() { texel.max(0.0) } else { 0.0 };
    let p = bolt.plane_point(d);
    // A texel's bell reaches 1.5 texels each way (`BoltSegment::tent`).
    let margin = 1.5 * texel;
    let inside = |b: &[f32; 4]| p[0] > b[0] - margin && p[0] < b[1] + margin && p[1] > b[2] - margin && p[1] < b[3] + margin;
    let across = p[1].cos();
    let (wide, high) = (texel * across, texel);
    let mut glow = 0.0f32;
    if above_ground > 0.0 && inside(&bolt.glow_box) {
        // The air's glow round the coarse shape: the brightest piece's, a texel's average of it.
        for segment in &bolt.glow {
            let distance = segment_distance(p, segment.a, segment.b);
            glow = glow.max(segment.weight * texel_gauss(distance, GLOW_SIGMA, [wide, high]));
        }
        glow *= above_ground;
    }
    let (mut core, mut halo) = (0.0f32, 0.0f32);
    if p[1] > bolt.floor - texel && inside(&bolt.channel_box) {
        let detail = bolt.detail(texel);
        let radius = HALO_REACH + detail.reach_of_piece + 2.2 * texel;
        if texel > 0.0 {
            // A bake's texel (D7): each piece's share of the core, averaged
            // over the texel's square, and the pieces add up, so a wiggle of
            // the channel inside one texel does not widen it. Each piece is
            // dimmed by the haze where it stands: a texel that reaches below
            // the horizon sees the bolt's foot through the haze over the foot,
            // not through the few metres down to the ground. The halo, wider
            // than the pieces are long, is the brightest piece's averaged over
            // the texel, the pieces joined with round caps, so the wedges its
            // square cuts leave at the kinks (wider than the core's) do not
            // show. It holds a hundredth of the channel's light.
            let tent = wide.min(high) >= TENT_SIGMAS * CORE_SIGMA;
            detail.grid.visit(p, radius, |i| {
                let segment = &detail.segments[i];
                let (t, off) = segment.place(p);
                // The texel's square seen across the piece, and along it.
                let (u, v) = (segment.along[0].abs(), segment.along[1].abs());
                let sides = [wide * v, high * u];
                // Past the halo's reach, and the bell's (1.5 texels each way, its corners further).
                let reach = if tent { (sides[0] + sides[1]).max(6.0 * HALO_SIGMA) } else { 6.0 * HALO_SIGMA };
                if off - 0.5 * (sides[0] + sides[1]) > reach {
                    return false;
                }
                let seen = segment.weight * detail.haze.get(i).copied().unwrap_or(1.0);
                halo = halo.max(seen * texel_gauss(segment_distance(p, segment.a, segment.b), HALO_SIGMA, sides));
                if tent {
                    // The core's light across the channel, sigma x sqrt(pi), over the piece's run the texel's bell weighs.
                    let run = segment.tent(p, wide, high);
                    if run > 0.0 {
                        core += seen * run * CORE_SIGMA * std::f32::consts::PI.sqrt();
                    }
                } else {
                    let cover = segment.cover(t, [wide * u, high * v]);
                    if cover > 0.0 {
                        core += seen * cover * texel_gauss(off, CORE_SIGMA, sides);
                    }
                }
                false
            });
        } else {
            // One direction: the nearest piece's profile, which joins the
            // pieces with round caps.
            detail.grid.visit(p, radius, |i| {
                let segment = &detail.segments[i];
                let distance = segment_distance(p, segment.a, segment.b);
                core = core.max(segment.weight * gauss(distance, CORE_SIGMA));
                halo = halo.max(segment.weight * gauss(distance, HALO_SIGMA));
                false
            });
            let through = haze(d).sqrt();
            core *= through;
            halo *= through;
        }
    }
    // The flash and the glow stand in the rain round the bolt, half the veil's depth in.
    let through = if flash > 0.0 || glow > 0.0 { haze(d).sqrt() } else { 0.0 };
    if !(core > 0.0 || halo > 0.0 || through > 0.0) {
        return Vec3f::default();
    }
    let [core_color, halo_color, glow_color, flash_color] = bolt.colors;
    (core_color * (BOLT_CORE * core) + halo_color * (BOLT_HALO * halo) + glow_color * (BOLT_GLOW * glow * through) + flash_color * (flash * through))
        * bolt.gain
}

/// `Weather::fine_step_near` for one bolt: CHANNEL_STEP where its channel, or its mirror image in water when `mirrors`,
/// may pass within `radius` of `d`.
fn bolt_fine_step(bolt: &Bolt, d: Vec3f, radius: f32, mirrors: bool) -> Option<f32> {
    let within = CHANNEL_PLANE_SLACK * radius.max(0.0) + CHANNEL_REACH;
    let near = |d: Vec3f| {
        let p = bolt.plane_point(d);
        let fine = &bolt.details[0];
        fine.grid.visit(p, within + fine.reach_of_piece, |i| {
            let segment = &fine.segments[i];
            segment_distance(p, segment.a, segment.b) < within
        })
    };
    (near(d) || (mirrors && near(vec3f(d.x, -d.y, d.z)))).then_some(CHANNEL_STEP)
}

/// The weather of one map, ready to draw over the dry sky.
pub struct Weather {
    effects: Effects,
    /// How much of the clouds' light a rain or storm deck keeps.
    cloud_gain: f32,
    ground_color: [f32; 3],
    /// The rain slab reaches up to the cloud base, metres (over a cloud stack
    /// the lowest listed Nimbostratus's, `CloudFacts::rain_height_m`).
    rain_height: f32,
    /// The cloud cover the map is drawn with (the kind's floor or the sky's
    /// own, whichever is more): it greys the fog's light as it greys the deck's.
    /// Over a cloud stack, the share of the dome its layers hide (`CloudFacts::grey_share`).
    coverage: f32,
    sun_dir: Vec3f,
    /// The fog's glow per unit of the sun's irradiance under the clouds: the
    /// most that keeps its light within what the fog takes out of the beam
    /// (`fog_glow_share`, D7).
    fog_glow: f32,
    seed: u32,
    /// The weather's own bolt (its Lightning tick, or Storm's), and the lightning layers'.
    bolt: Option<Bolt>,
    bolts: Vec<Bolt>,
    /// How much of the virga hangs: 1 over the older clouds; over a cloud stack the drawn share of its band under the
    /// raining layers (`CloudFacts::virga_share`), 0 at Cover 0.
    virga_share: f32,
    /// The rain falling on standing water (rain_water.rs): the rings each drop leaves and the sheen of steady rain, on
    /// the puddles (`Env::rain_puddle`) and the floor's water. None without rain, and under snow, whose rain is the
    /// snowfall's haze.
    rain_water: Option<RainOnWater>,
    /// The fog's bow under this map's sun (`with_bows`); None draws none.
    bows: Option<Box<Bows>>,
    /// The eye over the ground the rain's and the fog's slabs end on below the horizon (`slab_path_from`): EYE_M, or
    /// a roof's eye over the street (`with_ground_eye`).
    eye_m: f32,
    /// The fog's top over the eye (`WeatherParams::fog_top_m`), None: FOG_HEIGHT_M over the ground, the eye at its foot.
    fog_top: Option<f32>,
    /// The fog's wisps (`WeatherParams::fog_wisps`), None where there are none.
    wisps: Option<Wisps>,
}

/// Wisps of fog drifting across the near scene (`WeatherParams::fog_wisps`): over the first WISP_RANGE_M of a look the
/// fog is `1 - amount + amount w` times as dense, w a 3D fbm in metres round the eye stretched WISP_SCALE_M along the
/// wind, across it and up and stepped up where it passes WISP_EDGE (its mean 1): long streaks lying level, the fog
/// thin between them.
#[derive(Clone, Copy, Debug)]
struct Wisps {
    amount: f32,
    /// The wind's way and the level way across it (unit, level).
    along: Vec3f,
    across: Vec3f,
    seed: u32,
}

/// How far along a look the wisps are read (m), and in how many steps: the first lie close (the steps grow as the
/// square of their index, so a parapet 12 m off still crosses several), the last some 30 m long where the fog in
/// front has hidden most of what is behind. The steps lie at the same distances on every look, whatever it meets.
const WISP_RANGE_M: f32 = 250.0;
const WISP_STEPS: usize = 16;
/// The wisps' streaks: their first octave's size along the wind, across it and up (m).
const WISP_SCALE_M: [f32; 3] = [30.0, 9.0, 4.0];
/// The wisps' shape: where their fbm passes WISP_EDGE they thicken over its width (its spread is about 0.12, so about
/// a third of the fog lies in them), WISP_MEAN the mean of that step, so the fog keeps its mean density.
const WISP_EDGE: [f32; 2] = [0.45, 0.65];
const WISP_MEAN: f32 = 0.35;

impl Wisps {
    /// The wisps of `amount`, the wind's way from `seed`.
    fn new(amount: f32, seed: u32) -> Wisps {
        let turn = hash01(seed as i32, 0x3d1, 0x7a, 0x5e1f_9b0d) * std::f32::consts::TAU;
        let along = vec3f(turn.sin(), 0.0, -turn.cos());
        Wisps { amount, along, across: vec3f(-along.z, 0.0, along.x), seed: seed ^ 0x6b2a_91f3 }
    }

    /// How much more fog than the even slab's (m of it, at its density) a look along `d` meets over its first
    /// WISP_RANGE_M, up to `path` (where it leaves the fog or meets what it sees): the integral of the wisps' factor less
    /// one over WISP_STEPS steps growing as the square of their index, each read at its middle; the steps lie at the same
    /// distances on every look and the one `path` ends in counts up to it, so a surface's distance moves no sample and
    /// its veil stays smooth across it. Seen by a texel `texel` (radians) across: a neighbouring look reads a step `t`
    /// off t x texel away, and the noise keeps no octave finer than that (`fbm3_seen`), so far steps never sparkle.
    /// Never less than the path's own length less, so the depth stays positive.
    fn excess(&self, d: Vec3f, path: f32, texel: f32) -> f32 {
        let reach = path.min(WISP_RANGE_M);
        if !(reach > 0.0) {
            return 0.0;
        }
        let [a, b, c] = WISP_SCALE_M;
        // the look's way in the wisps' frame, per metre of it; a neighbouring look's sample a metre off, in the finest
        // axis' cells
        let k = vec3f(d.dot(self.along) / a, d.y / c, d.dot(self.across) / b);
        let spread = texel.max(0.0) / a.min(b).min(c);
        let n = WISP_STEPS as f32;
        let at = |f: f32| WISP_RANGE_M * f * f;
        let mut sum = 0.0f32;
        for i in 0..WISP_STEPS {
            let start = at(i as f32 / n);
            if !(start < reach) {
                break;
            }
            let end = at((i as f32 + 1.0) / n).min(reach);
            let t = at((i as f32 + 0.5) / n);
            let p = k * t;
            let noise = fbm3_seen(p.x, p.y, p.z, 3, self.seed, t * spread);
            let factor = 1.0 - self.amount + self.amount * smooth(WISP_EDGE[0], WISP_EDGE[1], noise) * (1.0 / WISP_MEAN);
            sum += (factor - 1.0) * (end - start);
        }
        sum
    }
}

/// The fog bow of the fog, as the sun's light at the ground (`sun_white`, before the clouds) shows it. (The rain's
/// rainbow is the showers': cloud_placed.rs.)
struct Bows {
    fog: Bow,
    sun_white: Vec3f,
    /// Toward the sun, once a map: the fog's optical depth, and what of its light passes a shaft of virga and the rain
    /// over the fog at BOW_PASS.
    fog_sun: f32,
    fog_lit: f32,
}

impl Weather {
    /// `sky` is the user's own (clamped) sky block, weather included; the
    /// kind's floors are worked out here. None when the weather draws nothing:
    /// no weather block, or fair weather with every effect at zero.
    pub fn new(sky: &SkyParams, sun_dir: Vec3f) -> Option<Weather> {
        Weather::built(sky, sun_dir, None)
    }

    /// `new`, with the lightning layers of `lights` drawn as its bolts too (under its rain and fog, in its wet ground).
    pub fn new_with(sky: &SkyParams, sun_dir: Vec3f, lights: &[LightParams]) -> Option<Weather> {
        let mut weather = Weather::new(sky, sun_dir)?;
        weather.bolts = weather.layer_bolts(lights);
        Some(weather)
    }

    /// `new_with` over a cloud stack (design §2.5), its facts in place of the older block.
    /// - The rain falls from `facts.rain_height_m`.
    /// - The fog is greyed by `facts.grey_share`.
    /// - The clouds keep all their light (cloud_gain 1): each layer's Brightness carries its darkness.
    /// - The virga hangs by `facts.virga_share`.
    /// - Under a placed storm's own rain (`facts.storm_rain`) a Storm or Rain kind's rain and fog floors and the virga
    ///   are off (`drawn_effects`).
    ///
    /// None exactly where `new_with` is None.
    pub(crate) fn new_on_stack(sky: &SkyParams, sun_dir: Vec3f, lights: &[LightParams], facts: &CloudFacts) -> Option<Weather> {
        let mut weather = Weather::built(sky, sun_dir, Some(facts))?;
        weather.bolts = weather.layer_bolts(lights);
        Some(weather)
    }

    /// The bolts of the lightning layers in `lights`, drawn under this weather's rain and fog: each piece is dimmed
    /// by the haze between it and the eye.
    fn layer_bolts(&self, lights: &[LightParams]) -> Vec<Bolt> {
        let mut bolts: Vec<Bolt> = lights.iter().filter_map(BoltPlace::of_layer).map(|place| build_bolt(&place)).collect();
        bolts.iter_mut().for_each(|bolt| bolt.shade(&|d| self.haze_transmittance(d)));
        bolts
    }

    /// `new`'s body, over the older block (`facts` None) or a cloud stack's facts.
    fn built(sky: &SkyParams, sun_dir: Vec3f, facts: Option<&CloudFacts>) -> Option<Weather> {
        let params = sky.weather.as_ref()?;
        let kind = kind_preset(params);
        let storm_rain = under_storm_rain(params, facts);
        let drawn = drawn_effects(params, facts);
        let idle = drawn.fog <= 0.0 && drawn.rain <= 0.0 && drawn.wet_ground <= 0.0 && !drawn.snow && !drawn.lightning;
        if idle && kind.cloud_gain == 1.0 {
            return None;
        }
        let sun = sun_dir.normalize();
        let sun = if sun.is_finite() && sun.length() > 0.5 { sun } else { vec3f(0.0, 1.0, 0.0) };
        let (rain_height, coverage, cloud_gain, virga_share) = match facts {
            None => {
                // Rain falls from the cloud base: the volume's when there is one, else
                // the deck's, each as clamp() holds it (L:231).
                let clouds = sky.clouds.clamped();
                let base = sky.volumetric.as_ref().map_or(clouds.altitude_m, |vol| vol.clamped().base_m);
                (base, clouds.coverage.max(kind.coverage_min), kind.cloud_gain, 1.0)
            }
            // (no virga under a storm's own rain: its shafts hang under its base)
            Some(facts) => (facts.rain_height_m, facts.grey_share, 1.0, if storm_rain { 0.0 } else { facts.virga_share }),
        };
        let mut weather = Weather {
            effects: drawn,
            cloud_gain,
            ground_color: if drawn.snow { SNOW_ALBEDO } else { sky.atmosphere.ground_color },
            rain_height,
            coverage,
            sun_dir: sun,
            fog_glow: 0.0,
            seed: params.seed,
            bolt: if drawn.lightning { Some(build_bolt(&BoltPlace::seeded(params.seed))) } else { None },
            bolts: Vec::new(),
            virga_share,
            // (under a storm's own rain the standing water rings only with the user's own Rain: the storm's shafts
            // stand where they stand, and the kind's rain rang every puddle round the eye)
            rain_water: rain_on_water_of(params, &drawn),
            bows: None,
            eye_m: EYE_M,
            fog_top: params.fog_top_m.filter(|top| top.is_finite()).map(|top| if top <= WEATHER_FOG_SEA_RANGE.1 { top.max(WEATHER_FOG_SEA_RANGE.0) } else { top.clamp(WEATHER_FOG_TOP_RANGE.0, WEATHER_FOG_TOP_RANGE.1) }),
            wisps: params.fog_wisps.filter(|&amount| drawn.fog > 0.0 && amount > 0.0).map(|amount| Wisps::new(amount.min(1.0), params.seed)),
        };
        weather.fog_glow = weather.fog_glow_share();
        if let Some(mut bolt) = weather.bolt.take() {
            bolt.shade(&|d| weather.haze_transmittance(d));
            weather.bolt = Some(bolt);
        }
        Some(weather)
    }

    /// This weather with each bolt's flash as strong as the cloud round its channel's top, the cloud lit from inside
    /// (design §2.6). The flash is x min(1, 4 x `cover` there), so at Cover 0 no cloud glows round a bolt. `cover` is
    /// the stack's cover along a direction: 1 - its transmittance, 0 with nothing built. Only a map whose stack has a
    /// modern layer calls it; lifted layers alone keep the whole flash.
    pub(crate) fn with_flash_cover(mut self, cover: &dyn Fn(Vec3f) -> f32) -> Weather {
        for bolt in self.bolt.iter_mut().chain(self.bolts.iter_mut()) {
            bolt.flash = flash_share(cover(bolt.top_dir));
        }
        self
    }

    /// This weather seen from `eye_m` over the ground (a roof's eye over the street, `RoomParams::roof_eye`, or a
    /// floor's eye higher than EYE_M): a look below the horizon runs through the fog and the rain to the ground that far
    /// down (`slab_path_from`), so the fogged street fades into the fog as the sky does and no near grey band stands
    /// under it, and its puddles without a floor lie there (`puddle_cover`). Nothing above the horizon changes. Without
    /// it the ground lies EYE_M down. (A roof without a floor outside hands it over once its Env is built: nothing that
    /// building measures looks below the horizon through the weather, the dome lying above it and the skyline's skirt
    /// unveiled; a measurement that does takes the eye first.)
    pub(crate) fn with_ground_eye(mut self, eye_m: f32) -> Weather {
        if eye_m.is_finite() && eye_m > 0.0 {
            self.eye_m = eye_m;
        }
        self
    }

    /// This weather with its fog's bow (rainbow.rs) under `atmo`'s sun. The fog's glow gives up the share of its light
    /// the bow takes (`bows_share`), so the fog still spreads no more than it takes out of the beam (D7).
    ///
    /// The rain veil draws no rainbow (the rainbow lane, round 3). It is the same rain everywhere, from the ground to the
    /// cloud base out to RAIN_RANGE_M round the eye, so a bow in it is a whole ring of one strength over an even pale
    /// disc, wherever the sky is clear. Real rain with the sun out falls in showers under their clouds: the bow stands in
    /// the shower's shaft where the sun reaches it (the placed Cumulonimbus, cloud_placed.rs `PlacedVolume::rain_light`),
    /// and under a deck closed enough for rain to fall everywhere the sun does not reach the rain at all.
    pub(crate) fn with_bows(mut self, atmo: &crate::atmosphere::Atmosphere) -> Weather {
        // (a sea of fog under the eye draws no bow: the sun's light meets its top, not a slab the eye looks through)
        if !(self.effects.fog > 0.0) || !(self.sun_dir.y > 0.0) || self.sea_depth().is_some() {
            return self;
        }
        let sun = atmo.sun_bands();
        let (rain_sun, shaft) = (self.rain_depth(self.sun_dir), 1.0 - self.virga(self.sun_dir));
        self.bows = Some(Box::new(Bows {
            fog: Bow::new(Drops::fog(), &sun),
            sun_white: atmo.sun_irradiance(),
            fog_sun: self.fog_depth_even(self.sun_dir),
            fog_lit: shaft * (-BOW_PASS * rain_sun).exp(),
        }));
        self.fog_glow *= 1.0 - bows_share();
        self
    }

    /// The light a slab's bow sends along `d`, single scattering through the slab: `phase` its bows' phase there (as
    /// the sun's light at the ground shows it), `view` the slab's optical depth along `d`, `reach` how much of the
    /// slab's height that path climbs (0..1), `sun` its depth toward the sun from the ground, `lit` what else lets the
    /// sun through to it. A drop a share t along the path is lit through (1 - reach t) of `sun` and seen through t of
    /// `view`, each at BOW_PASS: integral over t of view exp(-BOW_PASS (t view + (1 - reach t) sun)).
    fn bow_light(phase: Vec3f, view: f32, reach: f32, sun: f32, lit: f32) -> Vec3f {
        if !(view > 0.0) || !(lit > 0.0) {
            return Vec3f::default();
        }
        let (k, sunlit) = (view - reach * sun, (-BOW_PASS * sun).exp());
        let column = if (BOW_PASS * k).abs() < 1.0e-4 {
            view * sunlit
        } else {
            // (both exponents at or below zero: no overflow however deep the slab)
            view * (sunlit - (-BOW_PASS * (view + (1.0 - reach) * sun)).exp()) / (BOW_PASS * k)
        };
        phase * (column * lit)
    }

    /// The fog's glow per unit of the sun's irradiance (D7). The fog takes
    /// out of the sun's beam the share 1 - T of what reaches it through the
    /// rain and its shafts, and spreads that round the sky in the glow's
    /// shape: even, from its many scatterings, and forward toward the sun.
    /// Seen through the fog, the glow along d is its shape times 1 - T(d). The
    /// factor is the largest that keeps both measures of the light: the
    /// glow's whole light (summed over the sphere) is no more than the light
    /// taken out of the beam, so fog brightens no map, and the light it puts
    /// on a level surface no more than the beam's share of that, so it
    /// brightens no ground either. Untied, the glow brightened a fair day's
    /// map by up to 2.2 times and put up to 1.9 times the beam's lost light
    /// on the ground (L:259).
    fn fog_glow_share(&self) -> f32 {
        let sun = self.sun_dir;
        if self.effects.fog <= 0.0 || !(sun.y > 0.0) {
            return 0.0;
        }
        // (on the even slab: the wisps thicken and thin the fog texel by texel, `veil_with`, never the whole map's glow)
        let taken = (-self.rain_depth(sun)).exp() * (1.0 - self.virga(sun)) * (1.0 - (-self.fog_depth_even(sun)).exp());
        let even = FOG_DIFFUSE * sun.y / std::f32::consts::PI;
        // The sun's horizontal direction, for the azimuth about the zenith.
        let level = (sun.x * sun.x + sun.z * sun.z).sqrt();
        let (mut whole, mut down) = (0.0f64, 0.0f64);
        for j in 0..FOG_SUM_ROWS {
            let y = -1.0 + 2.0 * (j as f32 + 0.5) / FOG_SUM_ROWS as f32;
            let across = (1.0 - y * y).max(0.0).sqrt();
            let veiled = 1.0 - (-self.fog_depth_even(vec3f(across, y, 0.0))).exp();
            let mut row = 0.0f32;
            for i in 0..FOG_SUM_COLUMNS {
                let phi = (i as f32 + 0.5) / FOG_SUM_COLUMNS as f32 * std::f32::consts::TAU;
                row += even + self.fog_phase(y * sun.y + across * level * phi.cos());
            }
            whole += (row * veiled) as f64;
            if y > 0.0 {
                down += (row * veiled * y) as f64;
            }
        }
        // Each direction stands for an equal share of the sphere's 4 pi.
        let cell = 4.0 * std::f64::consts::PI / (FOG_SUM_ROWS * FOG_SUM_COLUMNS) as f64;
        let (whole, down) = (whole * cell, down * cell);
        if !(whole > 0.0 && down > 0.0) {
            return 0.0;
        }
        (taken as f64 * (1.0 / whole).min(sun.y as f64 / down)) as f32
    }

    pub fn effects(&self) -> Effects {
        self.effects
    }

    /// Factor on the clouds' own light: below 1 under rain and storm.
    pub fn cloud_gain(&self) -> f32 {
        self.cloud_gain
    }

    /// The ground colour the atmosphere was built with (`weathered_sky`):
    /// white under snow, else the sky's own.
    pub fn ground_color(&self) -> [f32; 3] {
        self.ground_color
    }

    /// True when the ground mirrors the sky (so the sun's reflection is as
    /// small a bright spot as the sun).
    pub fn mirrors(&self) -> bool {
        self.effects.wet_ground > 0.0
    }

    /// True when the veil does anything: rain or fog (`veil_with` skips each at 0, and then passes `c` itself).
    pub fn veils(&self) -> bool {
        self.effects.rain > 0.0 || self.effects.fog > 0.0
    }

    /// The rain falling on standing water (rain_water.rs), None without rain or under snow.
    pub(crate) fn rain_water(&self) -> Option<&RainOnWater> {
        self.rain_water.as_ref()
    }

    /// True when rain falls on the wet ground's puddles: they then mirror through the rain's slopes
    /// (`ground_sheened`, `Env::rain_puddle`), not as flat mirrors.
    pub(crate) fn rains_on_puddles(&self) -> bool {
        self.rain_water.is_some() && self.effects.wet_ground > 0.0
    }

    /// The ground below the horizon under this weather. `ground` is what the
    /// dry sky drew along `d`, lit by the clear sky; `gain` is what this map's
    /// sky does to that light (`Env` measures it: under a closed deck the
    /// deck's light over the clear sky's, D7); `sky_at` answers what the sky
    /// shows along a direction above the horizon (it is asked for the mirror
    /// image of `d`; `Env` passes the sky as the weather shows it, through the
    /// rain and fog and with the bolt, so the mirror is no brighter than the
    /// sky above it). Above the horizon `ground` passes unchanged. The damp
    /// ground between the puddles mirrors `sky_at` flat, by Fresnel's share of
    /// its sheen; the map blurs that sheen through its film's facets
    /// (`ground_sheened`, `Env::damp_sheen`).
    pub fn ground(&self, d: Vec3f, ground: Vec3f, gain: Vec3f, sky_at: &dyn Fn(Vec3f) -> Vec3f) -> Vec3f {
        self.ground_with(d, ground, gain, sky_at, Puddles::Field)
    }

    fn ground_with(&self, d: Vec3f, ground: Vec3f, gain: Vec3f, sky_at: &dyn Fn(Vec3f) -> Vec3f, puddles: Puddles) -> Vec3f {
        self.ground_with_cover(d, ground, gain, sky_at, &|| self.puddle_cover(d, puddles))
    }

    fn ground_with_cover(&self, d: Vec3f, ground: Vec3f, gain: Vec3f, sky_at: &dyn Fn(Vec3f) -> Vec3f, cover: &dyn Fn() -> f32) -> Vec3f {
        self.ground_with_water(d, ground, gain, sky_at, cover, None, None)
    }

    /// The ground as the map draws it: the puddles' share `cover`, their water `water(c)` where given (under rain) or a
    /// flat mirror of `sky_at`, and between them the damp ground's sheen `sheen()`: what its film of water mirrors along
    /// `d` through its rough facets (DAMP_SLOPES, `Env::damp_sheen`), Fresnel's share in, in place of the flat mirror's
    /// sharp image. So only standing water mirrors sharply. A dry ground is `ground`'s, bit for bit.
    pub(crate) fn ground_sheened(&self, d: Vec3f, ground: Vec3f, gain: Vec3f, sky_at: &dyn Fn(Vec3f) -> Vec3f, cover: f32, water: Option<&dyn Fn(Vec3f) -> Vec3f>, sheen: &dyn Fn() -> Vec3f) -> Vec3f {
        self.ground_with_water(d, ground, gain, sky_at, &|| cover, water, Some(sheen))
    }

    fn ground_with_water(&self, d: Vec3f, ground: Vec3f, gain: Vec3f, sky_at: &dyn Fn(Vec3f) -> Vec3f, cover: &dyn Fn() -> f32, water: Option<&dyn Fn(Vec3f) -> Vec3f>, sheen: Option<&dyn Fn() -> Vec3f>) -> Vec3f {
        if !(d.y < 0.0) {
            return ground;
        }
        let down = (-d.y).min(1.0);
        let c = relit_ground(d, ground, gain);
        let wet = self.effects.wet_ground;
        if wet <= 0.0 {
            return c;
        }
        // Schlick's Fresnel for water: a mirror at grazing angles, 2 % head-on.
        let fresnel = water_fresnel(down);
        let puddle = cover();
        // (the sky's flat mirror image, looked up only where something mirrors it flat)
        let mirror = || sky_at(vec3f(d.x, -d.y, d.z));
        // Damp ground between the puddles: darker, with a dull sheen (its film's, or the flat mirror's by Fresnel). A
        // puddle: a flat mirror over what shows of its bottom (or the water given).
        let damp = match sheen {
            Some(sheen) if puddle < 1.0 => c * (1.0 - WET_DARKEN * wet) + sheen() * self.film_share(),
            Some(_) => c * (1.0 - WET_DARKEN * wet),
            None => c * (1.0 - WET_DARKEN * wet) + mirror() * (fresnel * WET_SHEEN * wet),
        };
        if !(puddle > 0.0) && sheen.is_some() {
            return damp;
        }
        let water = match water {
            Some(water) if puddle > 0.0 => water(c),
            _ => water_surface(c, mirror(), fresnel),
        };
        damp.mix(water, puddle)
    }

    /// The share of the damp ground's sheen (`Env::damp_sheen`) that `ground_sheened` adds between the puddles: the
    /// film's, WET_SHEEN of the wetness.
    pub(crate) fn film_share(&self) -> f32 {
        WET_SHEEN * self.effects.wet_ground
    }

    /// How much of what the ground along `d` mirrors `ground_sheened` lets through (the puddles' share `cover`; `rained`
    /// when rain roughens them): the ground is affine in the mirror, and this is its slope; 0 above the horizon or on a
    /// dry ground. The damp ground's sheen is a spread of the sky read from a table (`Env::damp_sheen`), and so are
    /// rained puddles (`Env::rain_puddle`), so only the flat puddles' Fresnel term lets `d`'s own mirror through. What
    /// `Env` takes out of the floor's veil where the mirror shows the skyline's strip, which is veiled over its own
    /// distance instead (plan hdri-6 R1).
    pub(crate) fn mirror_share_sheened(&self, d: Vec3f, cover: f32, rained: bool) -> f32 {
        let wet = self.effects.wet_ground;
        if wet <= 0.0 || !(d.y < 0.0) || rained {
            return 0.0;
        }
        water_fresnel((-d.y).min(1.0)) * cover
    }

    /// The puddles' share of the ground along `d` (0..1; 0 above the horizon or on a dry ground), the ground the
    /// slabs end on (`with_ground_eye`: EYE_M, or a roof's street) under the eye.
    pub(crate) fn puddle_cover(&self, d: Vec3f, puddles: Puddles) -> f32 {
        self.puddle_cover_at(d, puddles, self.eye_m)
    }

    /// [`Self::puddle_cover`] seen from `eye` metres over the ground (the weather's own ground without a floor; the
    /// floor's own eye with one, plan hdri-8 T2).
    pub(crate) fn puddle_cover_at(&self, d: Vec3f, puddles: Puddles, eye: f32) -> f32 {
        let wet = self.effects.wet_ground;
        if wet <= 0.0 || !(d.y < 0.0) || puddles == Puddles::Dry {
            return 0.0;
        }
        if puddles == Puddles::Full {
            return 1.0;
        }
        let down = (-d.y).min(1.0);
        // Far away the puddles are smaller than a texel: their mean share
        // instead, so the horizon does not sparkle.
        let share = self.puddle_share();
        if puddles == Puddles::Even {
            return share;
        }
        // Standing water in the ground's hollows over the plane, an eye height below (the noise is the ground under the
        // water's line: long winding hollows along the fall, PUDDLE_M across)
        let reach = eye / down.max(1.0e-3);
        let distance = reach * (1.0 - down * down).max(0.0).sqrt();
        let detail = 1.0 - smooth(PUDDLE_FADE_START_M, PUDDLE_FADE_END_M, distance);
        if !(detail > 0.0) {
            return share;
        }
        let (gx, gz) = (d.x * reach, d.z * reach);
        let wx = fbm2(gx / PUDDLE_WARP_CELL_M, gz / PUDDLE_WARP_CELL_M, 2, self.seed ^ 0x51ed_270b) - 0.5;
        let wz = fbm2(gx / PUDDLE_WARP_CELL_M + 17.3, gz / PUDDLE_WARP_CELL_M - 9.1, 2, self.seed ^ 0x2c1b_3c6d) - 0.5;
        let (px, pz) = (gx + 2.0 * PUDDLE_WARP_M * wx, gz + 2.0 * PUDDLE_WARP_M * wz);
        let (c, s) = (PUDDLE_FALL.cos(), PUDDLE_FALL.sin());
        let puddle_noise = fbm2((c * px + s * pz) / PUDDLE_ALONG_M, (c * pz - s * px) / PUDDLE_M, 4, self.seed ^ 0x9d01_e5);
        // More of the ground is under water the wetter it is (`puddle_threshold`), and past 0.9 the water rises between
        // the puddles (`puddle_flood`), as in their share; the edge's middle stays at the share's threshold + 0.03.
        let threshold = puddle_threshold(wet);
        let puddle = flooded(smooth(threshold + 0.03 - PUDDLE_EDGE, threshold + 0.03 + PUDDLE_EDGE, puddle_noise), puddle_flood(wet));
        share + (puddle - share) * detail
    }

    /// The puddles' mean share (the far ground's), 0 on a dry ground, 1 at Wet ground 1.00 and only there.
    pub fn puddle_share(&self) -> f32 {
        let wet = self.effects.wet_ground;
        if wet <= 0.0 {
            return 0.0;
        }
        // the fbm is near normal (mean 0.49, deviation 0.12): the share of it over the threshold, its edge's middle; then
        // the water risen between them (`puddle_flood`)
        let threshold = puddle_threshold(wet);
        flooded(smooth(-2.0, 2.0, (0.49 - (threshold + 0.03)) / 0.12), puddle_flood(wet))
    }

    /// The lightning along `d`: the bolt's channel and the flash around its
    /// top, already dimmed by half the veil's depth where they stand (the bolt
    /// stands inside the rain, not behind it). Zero without a bolt. `texel` is
    /// the angular size of a bake's texels (radians): the channel, far thinner
    /// than a texel below 4K, is averaged over the texel there, so the bolt
    /// holds its light whatever the bake's width (D7). 0, a lookup along one
    /// exact direction, is the channel itself.
    pub fn lightning(&self, d: Vec3f, texel: f32) -> Vec3f {
        if self.bolt.is_none() && self.bolts.is_empty() {
            return Vec3f::default();
        }
        let haze = |d: Vec3f| self.haze_transmittance(d);
        self.bolt.iter().chain(&self.bolts).fold(Vec3f::default(), |sum, bolt| sum + bolt_light(bolt, d, texel, &haze))
    }

    /// The spacing a sum over directions must sample this weather's drawing
    /// at within `radius` (radians) of `d`: the channel's (`CHANNEL_STEP`)
    /// where the bolt's channel, or its mirror image in wet ground, may pass;
    /// None where the weather draws nothing thinner than its haze and flash.
    /// A window filled with sky as the key integrates the sky it lets in so
    /// (D1, the review's item 4), reading it averaged over
    /// `CHANNEL_FOOTPRINT`: at its cells' own spacing, 0.3 degrees, the 0.12
    /// degree channel held 0.95 to 1.06 of the light the bake draws.
    /// Conservative: it may say Some a little further out.
    pub fn fine_step_near(&self, d: Vec3f, radius: f32) -> Option<f32> {
        let mirrors = self.mirrors();
        self.bolt.iter().chain(&self.bolts).find_map(|bolt| bolt_fine_step(bolt, d, radius, mirrors))
    }

    /// The veil between the eye and what is drawn along `d`: rain haze, its
    /// virga shafts over the haze and what is behind it, then fog.
    /// `sun_irradiance` is the sun's light under the clouds (already through
    /// the cover along the sun), `ambient` the mean radiance of the dome above
    /// the veil as the map draws it, the clouds and their light included
    /// (`Env` measures it once per map).
    pub fn veil(&self, d: Vec3f, c: Vec3f, sun_irradiance: Vec3f, ambient: Vec3f) -> Vec3f {
        self.veil_with(d, c, sun_irradiance, ambient, true, f32::INFINITY, 0.0)
    }

    /// `veil` as a bake's texel `texel` (radians) across sees it: the bows averaged over the texel (`Bow::phase`), so
    /// they hold no detail finer than the bake. 0 is `veil`.
    pub fn veil_at(&self, d: Vec3f, c: Vec3f, sun_irradiance: Vec3f, ambient: Vec3f, texel: f32) -> Vec3f {
        self.veil_with(d, c, sun_irradiance, ambient, true, f32::INFINITY, texel)
    }

    /// `veil` without the rain's shafts: the rain haze and the fog only, over their whole path along `d`. What stands in
    /// front of the shafts, the skyline's strip, is veiled so (plan hdri-6 §5b) where its distance is not known
    /// (`veil_within`).
    pub fn veil_without_virga(&self, d: Vec3f, c: Vec3f, sun_irradiance: Vec3f, ambient: Vec3f) -> Vec3f {
        self.veil_with(d, c, sun_irradiance, ambient, false, f32::INFINITY, 0.0)
    }

    /// `veil_without_virga` in front of what stands `far_m` (metres) along `d`: the rain haze and the fog over their path
    /// to it, each slab's path capped at `far_m`, never more than the whole path; the same colours scatter in. What the
    /// skyline's strip shows is veiled so, over its own distance (plan hdri-6 R1): the city 1-3 km off stays visible
    /// under rain, the far ranges veiled more. At or beyond the path this is `veil_without_virga`, bit for bit (the
    /// capped path is the path itself); still affine in `c`.
    pub fn veil_within(&self, d: Vec3f, c: Vec3f, sun_irradiance: Vec3f, ambient: Vec3f, far_m: f32) -> Vec3f {
        self.veil_with(d, c, sun_irradiance, ambient, false, far_m, 0.0)
    }

    /// `veil_within` as a bake's texel `texel` (radians) across sees it, the bows averaged over the texel as `veil_at`
    /// averages them: what the skyline's strip shows is veiled so (`Env::city_veil`). `far_m` INFINITY is
    /// `veil_without_virga` so seen; texel 0 is `veil_within`.
    pub fn veil_within_at(&self, d: Vec3f, c: Vec3f, sun_irradiance: Vec3f, ambient: Vec3f, far_m: f32, texel: f32) -> Vec3f {
        self.veil_with(d, c, sun_irradiance, ambient, false, far_m, texel)
    }

    /// `veil_within_at` as its two parts, (k, s): what it leaves of a colour `c` is c k + s (it is affine in `c`), so a
    /// host that veils several colours seen over one path (a floor's mirror states, a strip texel's surface and its
    /// coverage) works the path out once: under wisps each veil is a march (`Wisps::excess`). The same steps as
    /// `veil_with` without the shafts, so the same veil to rounding.
    pub fn veil_parts_within_at(&self, d: Vec3f, sun_irradiance: Vec3f, ambient: Vec3f, far_m: f32, texel: f32) -> (f32, Vec3f) {
        let (mut k, mut s) = (1.0f32, Vec3f::default());
        let grey = luminance(ambient);
        if self.effects.rain > 0.0 {
            let through = (-self.rain_depth_within(d, far_m)).exp();
            let haze = grey * if self.effects.snow { SNOWFALL_ALBEDO } else { RAIN_ALBEDO };
            (k, s) = (k * through, s * through + vec3f(haze, haze, haze) * (1.0 - through));
        }
        if let Some(depth) = self.sea_depth().filter(|_| self.effects.fog > 0.0) {
            let (kf, sf) = self.sea_parts(d, depth, sun_irradiance, ambient, far_m, texel);
            (k, s) = (k * kf, s * kf + sf);
        } else if self.effects.fog > 0.0 {
            let depth = self.fog_depth_with(d, far_m, texel, true);
            let through = (-depth).exp();
            let sky = ambient.mix(vec3f(grey, grey, grey), 0.5 + 0.5 * self.coverage);
            let even = FOG_DIFFUSE * self.sun_dir.y.max(0.0) / std::f32::consts::PI;
            let glow = self.fog_phase(d.dot(self.sun_dir));
            (k, s) = (k * through, s * through + (sky + sun_irradiance * (self.fog_glow * (even + glow))) * (1.0 - through));
            if let Some(bows) = self.bows.as_deref() {
                let white = bows.sun_white;
                let cover = |s: f32, w: f32| if w > 0.0 { s / w } else { 0.0 };
                let cover = vec3f(cover(sun_irradiance.x, white.x), cover(sun_irradiance.y, white.y), cover(sun_irradiance.z, white.z));
                let reach = slab_reach(d.y, self.fog_height(), FOG_RANGE_M, far_m, self.eye_m);
                s += Weather::bow_light(bows.fog.phase(d.dot(self.sun_dir), texel), depth, reach, bows.fog_sun, bows.fog_lit) * cover;
            }
        }
        (k, s)
    }

    /// True where the fog has wisps: each veil along a look is then a march (`Wisps::excess`), worth working out once
    /// per path (`veil_parts_within_at`).
    pub(crate) fn marches(&self) -> bool {
        self.wisps.is_some() && self.effects.fog > 0.0
    }

    /// The share of a light's own light that reaches the eye through the rain and the fog from `far_m` (metres) along `d`
    /// (plan hdri-6 R4): exp(-(1 - LIGHT_FORWARD) tau), tau their optical depth over the path `veil_within` takes (each
    /// slab's path capped at `far_m`, never more than the whole path; INFINITY: the whole path). What they scatter
    /// forward stays round the light, so a light keeps more than a surface's exp(-tau), never more than F of what it
    /// lost; the haze in front of it is the surface's, added once (`Env::base_at`). 1 where nothing veils.
    pub fn light_through(&self, d: Vec3f, far_m: f32) -> f32 {
        let mut tau = 0.0;
        if self.effects.rain > 0.0 {
            tau += self.rain_depth_within(d, far_m);
        }
        if self.effects.fog > 0.0 {
            tau += self.fog_depth_within(d, far_m);
        }
        (-(1.0 - LIGHT_FORWARD) * tau).exp()
    }

    /// `veil`'s body; `shafts` lays the rain's virga over the haze, and the slabs' paths are capped at `far_m`; the
    /// bows are averaged over a texel `texel` across.
    #[allow(clippy::too_many_arguments)]
    fn veil_with(&self, d: Vec3f, c: Vec3f, sun_irradiance: Vec3f, ambient: Vec3f, shafts: bool, far_m: f32, texel: f32) -> Vec3f {
        let mut c = c;
        // The air under a deck is lit by what that deck passes down, as the
        // clouds' own undersides are: `ambient` is that deck's light, the
        // kind's cloud light included, so a storm's rain is dark.
        let grey = luminance(ambient);
        if self.effects.rain > 0.0 {
            let through = (-self.rain_depth_within(d, far_m)).exp();
            let haze = grey * if self.effects.snow { SNOWFALL_ALBEDO } else { RAIN_ALBEDO };
            c = c * through + vec3f(haze, haze, haze) * (1.0 - through);
            // Shafts of rain under the deck are denser curtains of it: they
            // darken the distance and the rain haze before it alike.
            if shafts {
                c = c * (1.0 - self.virga(d));
            }
        }
        if let Some(depth) = self.sea_depth().filter(|_| self.effects.fog > 0.0) {
            // A sea of fog under the eye: its sunlit top, through the air over it (`sea_parts`).
            let (k, s) = self.sea_parts(d, depth, sun_irradiance, ambient, far_m, texel);
            c = c * k + s;
        } else if self.effects.fog > 0.0 {
            let depth = self.fog_depth_with(d, far_m, texel, true);
            let through = (-depth).exp();
            // Fog is lit by the dome, greyed as the clouds grey it (half on a
            // clear day, all of it under a closed deck), and by the sun:
            // evenly, from the many scatterings inside it, and with a glow
            // toward the sun.
            let sky = ambient.mix(vec3f(grey, grey, grey), 0.5 + 0.5 * self.coverage);
            // The glow's whole light is the sunlight the fog takes out of the
            // beam (`fog_glow_share`): it spreads the sun's light, it makes none.
            let even = FOG_DIFFUSE * self.sun_dir.y.max(0.0) / std::f32::consts::PI;
            let glow = self.fog_phase(d.dot(self.sun_dir));
            c = c * through + (sky + sun_irradiance * (self.fog_glow * (even + glow))) * (1.0 - through);
            // The bow's light: the sun's under the clouds (as a share of its light at the ground, which the bow's
            // colours were worked out with) through what hangs toward it.
            if let Some(bows) = self.bows.as_deref() {
                let white = bows.sun_white;
                let cover = |s: f32, w: f32| if w > 0.0 { s / w } else { 0.0 };
                let cover = vec3f(cover(sun_irradiance.x, white.x), cover(sun_irradiance.y, white.y), cover(sun_irradiance.z, white.z));
                let reach = slab_reach(d.y, self.fog_height(), FOG_RANGE_M, far_m, self.eye_m);
                c += Weather::bow_light(bows.fog.phase(d.dot(self.sun_dir), texel), depth, reach, bows.fog_sun, bows.fog_lit) * cover;
            }
        }
        c
    }

    /// The fraction of light that passes the veil along `d`: the rain, the
    /// shaft of virga hanging there and the fog, as `veil` dims what is behind
    /// them. It dims the key light, so a sun behind a shaft hands the engine
    /// what the map shows of it (D1).
    pub fn transmittance_toward(&self, d: Vec3f) -> f32 {
        self.haze_transmittance(d) * (1.0 - self.virga(d))
    }

    /// The fraction of light that passes the rain and the fog along `d`, the
    /// shafts apart. Half its depth dims the bolt, which stands inside the
    /// rain, shafts and all.
    fn haze_transmittance(&self, d: Vec3f) -> f32 {
        (-(self.fog_depth(d) + self.rain_depth(d))).exp()
    }

    fn fog_depth(&self, d: Vec3f) -> f32 {
        self.fog_depth_within(d, f32::INFINITY)
    }

    fn rain_depth(&self, d: Vec3f) -> f32 {
        self.rain_depth_within(d, f32::INFINITY)
    }

    /// `fog_depth` and `rain_depth` over the path along `d` capped at `far_m` (`slab_depth`).
    fn fog_depth_within(&self, d: Vec3f, far_m: f32) -> f32 {
        self.fog_depth_with(d, far_m, 0.0, true)
    }

    /// The fog's depth along `d` (unit) over its whole path, as the even slab gives it, without its wisps: what scales
    /// the whole map's glow (`fog_glow_share`) and its bow, so no one noise line sets them.
    fn fog_depth_even(&self, d: Vec3f) -> f32 {
        self.fog_depth_with(d, f32::INFINITY, 0.0, false)
    }

    /// `fog_depth_within`, with the wisps where `wisps` and the weather has them, read as a texel `texel` (radians)
    /// across sees them (`Wisps::excess`; 0: every octave).
    fn fog_depth_with(&self, d: Vec3f, far_m: f32, texel: f32, wisps: bool) -> f32 {
        let zenith = thickened(self.effects.fog) * FOG_ZENITH;
        // (a sea of fog under the eye: as dense per metre as a fog with its top over the eye, no wisps)
        if let Some(depth) = self.sea_depth() {
            return zenith / FOG_HEIGHT_M * self.sea_path(d, depth, far_m, texel);
        }
        if self.fog_top.is_none() && (self.wisps.is_none() || !wisps) {
            return slab_depth(d.y, zenith, FOG_HEIGHT_M, FOG_RANGE_M, far_m, self.eye_m);
        }
        // (with a top, the slab is as dense per metre as the amount makes the old one, and ends that far over the eye)
        let height = self.fog_height();
        let per_m = zenith / FOG_HEIGHT_M;
        if !(per_m > 0.0) {
            return 0.0;
        }
        let path = capped(slab_path_from(d.y, height, FOG_RANGE_M, self.eye_m), far_m);
        let wisps = self.wisps.as_ref().filter(|_| wisps).map_or(0.0, |w| w.excess(d, path, texel));
        per_m * (path + wisps)
    }

    /// The fog's glow round the sun at the cosine `cos` off it: Henyey-Greenstein FOG_G, the broad lobe of the light
    /// the deep fog scatters many times over. Under a fog's top (`fog_top`) the eye sees the sun through a few tens of
    /// metres of it, where its droplets scatter the light once, and most of it close round the sun (their diffraction
    /// peak): FOG_PEAK_SHARE of the glow then lies in a lobe of FOG_PEAK_G, a bright patch a few degrees round the sun
    /// in a softer glow, where the broad lobe alone spread it over half the sky.
    fn fog_phase(&self, cos: f32) -> f32 {
        match self.fog_top {
            None => hg_phase(cos, FOG_G),
            Some(_) => FOG_PEAK_SHARE * hg_phase(cos, FOG_PEAK_G) + (1.0 - FOG_PEAK_SHARE) * hg_phase(cos, FOG_G),
        }
    }

    /// How far under the eye the top of a sea of fog lies (a top under the eye, `WeatherParams::fog_top_m`): None where
    /// the eye stands in the fog or under its top.
    fn sea_depth(&self) -> Option<f32> {
        self.fog_top.filter(|&top| top < 0.0).map(|top| -top)
    }

    /// How far (m) the sea's top at the level point (x, z) (m from the eye) heaves over its mean, seen by a lookup
    /// `foot_m` across: billows of `fbm3_seen` (its spread about 0.12), no finer than the lookup resolves.
    fn sea_relief(&self, x: f32, z: f32, foot_m: f32) -> f32 {
        let cell = SEA_RELIEF_CELL_M;
        let n = fbm3_seen(x / cell, 0.0, z / cell, SEA_RELIEF_OCTAVES, self.seed ^ 0x5ea0_70f5, foot_m / cell);
        // (billows: domes meeting in creases, the noise's distance from its middle, as a cloud deck's top heaps up in
        // rounded cells with narrow folds between them)
        // (and the deck's top swells over hundreds of metres, tens of metres up and down, as a sea of low cloud heaps
        // up against some towers and sinks round others)
        let swell = fbm3_seen(x / SEA_SWELL_CELL_M, 0.0, z / SEA_SWELL_CELL_M, 2, self.seed ^ 0x5e11_0b0e, foot_m / SEA_SWELL_CELL_M);
        SEA_RELIEF_M * (((n - 0.5) / 0.12).abs() - 0.8) + SEA_SWELL_M * (swell - 0.5) / 0.12
    }

    /// A look's footprint (m) where it meets the level `t` m along it, a texel `texel` (radians) across: texel t
    /// across the look, 1 / `down` times that along it (no more than 50 times), read as the square of the same area
    /// (their geometric mean), so a grazing look keeps the billows its texel resolves across it.
    fn sea_foot(texel: f32, t: f32, down: f32) -> f32 {
        texel.max(0.0) * t / down.max(0.02).sqrt()
    }

    /// The path (m, at the fog's full density) a look along `d` runs through a sea of fog whose mean top lies `depth`
    /// under the eye, to the street `eye_m` down or `far_m` along it: the depth under the top's billow where it ends,
    /// the first SEA_RAMP_M of it rising from nothing, over the look's sine down. 0 above the horizon, and where the
    /// fog's top lies under the street.
    fn sea_path(&self, d: Vec3f, depth: f32, far_m: f32, texel: f32) -> f32 {
        let down = -d.y;
        if !(down > 0.0) || !(self.eye_m > depth) {
            return 0.0;
        }
        let end = capped(self.eye_m / down, far_m);
        let top = depth - self.sea_relief(d.x * end, d.z * end, Weather::sea_foot(texel, end, down));
        let under = down * end - top;
        if !(under > 0.0) {
            // (a look ending on a wall a little over the top: the mist its foot draws up round it, thinning upward in
            // streaks, seen across the wall's sheath of it)
            let (x, z) = (d.x * end, d.z * end);
            // (how high it climbs: more round some towers than others, over a few hundred metres)
            let climb = SEA_WISP_M * (0.3 + 1.4 * smooth(0.3, 0.7, fbm3_seen(x / SEA_CLIMB_CELL_M, 0.0, z / SEA_CLIMB_CELL_M, 2, self.seed ^ 0x0c11_3b00, 0.0)));
            if end < self.eye_m / down && under > -climb {
                let rise = 1.0 + under / climb;
                let streak = fbm3_seen(x / SEA_WISP_CELL_M, -under / (4.0 * SEA_WISP_CELL_M), z / SEA_WISP_CELL_M, 3, self.seed ^ 0x3157_a9e1, texel * end / SEA_WISP_CELL_M);
                return SEA_WISP_DEPTH_M * rise * rise * smooth(0.3, 0.7, streak + 0.25 * rise);
            }
            return 0.0;
        }
        let column = if under < SEA_RAMP_M { under * under / (2.0 * SEA_RAMP_M) } else { under - 0.5 * SEA_RAMP_M };
        // (inside its top layer it is lumpy: denser and thinner heaps tens of metres across, where the look ends there)
        let (lx, lz) = (d.x * end, d.z * end);
        let lump = fbm3_seen(lx / SEA_LUMP_CELL_M, under / SEA_LUMP_CELL_M, lz / SEA_LUMP_CELL_M, 2, self.seed ^ 0x1a3b_77c5, texel * end / SEA_LUMP_CELL_M);
        let inside = 1.0 - smooth(0.0, SEA_RAMP_M, under);
        let column = column * (1.0 + inside * (0.1 + 2.0 * smooth(0.35, 0.65, lump) - 1.0));
        // (the deck is thinner in places, where it lets the street through as a cloud's gaps do: by where the look
        // enters its top)
        let at = depth / down;
        column / down * self.sea_thickness(d.x * at, d.z * at, Weather::sea_foot(texel, at, down))
    }

    /// How thick the sea is at the level point (x, z) (m from the eye) for a lookup `foot_m` across: 1 where whole, down
    /// to SEA_THIN in its gaps (patches of SEA_GAP_CELL_M).
    fn sea_thickness(&self, x: f32, z: f32, foot_m: f32) -> f32 {
        let cell = SEA_GAP_CELL_M;
        let n = fbm3_seen(x / cell, 0.0, z / cell, 2, self.seed ^ 0x6a95_0c1d, foot_m / cell);
        SEA_THIN + (1.0 - SEA_THIN) * smooth(0.36, 0.52, n)
    }

    /// The light a sea of fog sends up along -`d` (unit, down) where the look meets its billowed top, and how far off
    /// that is (m): the sun on the billow's face (its flanks turned away still lit through, SEA_TRANSLUCENT) and the
    /// dome over it (`ambient`, its mean radiance), sent back at SEA_ALBEDO, and the sun's light its top scatters once
    /// toward the eye. The point is found by three steps of the
    /// billow's height under the look, its face from the billow's slope over a free path in the fog (or the lookup's
    /// footprint where wider).
    fn sea_light(&self, d: Vec3f, depth: f32, sun_irradiance: Vec3f, ambient: Vec3f, texel: f32) -> (Vec3f, f32) {
        let down = -d.y;
        let mut t = depth / down;
        // (each step moves the point by the billow's height over the look's sine down: where the billows are steeper
        // than the look the steps leap from billow to billow, a texel's neighbours landing on others, so a grazing
        // look sees them flattened by its sine over SEA_SLOPE, their steepest, and the steps close in)
        let lean = (down / SEA_SLOPE).min(1.0);
        for _ in 0..3 {
            let foot = Weather::sea_foot(texel, t, down);
            t = ((depth - lean * self.sea_relief(d.x * t, d.z * t, foot)) / down).max(0.0);
        }
        // (the sun's light spreads through the billow over about a free path in the fog before it comes back out, so
        // its face is the billow's slope over that much of it, the lookup's footprint where that is wider)
        let (x, z) = (d.x * t, d.z * t);
        let free = FOG_HEIGHT_M / (thickened(self.effects.fog) * FOG_ZENITH);
        let h = Weather::sea_foot(texel, t, down).max(free);
        let r0 = self.sea_relief(x, z, h);
        let (rx, rz) = (self.sea_relief(x + h, z, h), self.sea_relief(x, z + h, h));
        let n = vec3f(-(rx - r0) / h, 1.0, -(rz - r0) / h).normalize();
        let sun = self.sun_dir;
        let face = n.dot(sun).max(0.0);
        let lit = face * (1.0 - SEA_TRANSLUCENT) + SEA_TRANSLUCENT * sun.y.max(0.0);
        // and the sun's light its top scatters once toward the eye (a half-infinite slab's single scattering: mu0 /
        // (mu0 + mu) of the phase, FOG_G's broad lobe, mu0 the face's light with what comes through a flank): the sea
        // glows toward the sun, as a lit fog's top does
        let seen = (-n.dot(d)).max(0.01);
        let once = if lit > 0.0 { lit / (lit + seen) * hg_phase(d.dot(sun), FOG_G) } else { 0.0 };
        ((sun_irradiance * (lit / std::f32::consts::PI) + ambient) * SEA_ALBEDO + sun_irradiance * once, t)
    }

    /// A sea of fog's veil along `d` as its parts (k, s), what it leaves of a colour c behind it being c k + s: the
    /// fog's share over its path (`sea_path`) lit as its top (`sea_light`), through the air between the eye and the
    /// top. (1, 0) where the look stays over the top.
    fn sea_parts(&self, d: Vec3f, depth: f32, sun_irradiance: Vec3f, ambient: Vec3f, far_m: f32, texel: f32) -> (f32, Vec3f) {
        let tau = thickened(self.effects.fog) * FOG_ZENITH / FOG_HEIGHT_M * self.sea_path(d, depth, far_m, texel);
        if !(tau > 0.0) {
            return (1.0, Vec3f::default());
        }
        let (light, t) = self.sea_light(d, depth, sun_irradiance, ambient, texel);
        let share = (1.0 - (-tau).exp()) * (-t / SEA_AIR_M).exp();
        (1.0 - share, light * share)
    }

    /// How deep the fog stands over the eye: its top (`fog_top`), else FOG_HEIGHT_M.
    fn fog_height(&self) -> f32 {
        self.fog_top.unwrap_or(FOG_HEIGHT_M)
    }

    /// True where the near scene is seen through the fog over its own distance (`Env`'s room in a hybrid studio): a fog
    /// with a top (`WeatherParams::fog_top_m`), the eye standing in it. Before it a room's surfaces drew unveiled.
    pub(crate) fn veils_near(&self) -> bool {
        self.effects.fog > 0.0 && self.fog_top.is_some()
    }

    fn rain_depth_within(&self, d: Vec3f, far_m: f32) -> f32 {
        slab_depth(d.y, self.effects.rain * RAIN_ZENITH, self.rain_height, RAIN_RANGE_M, far_m, self.eye_m)
    }

    /// How much a shaft of virga darkens along `d`: 0..VIRGA_DARKEN. Shafts
    /// are a function of the azimuth alone (leaned a little by the wind), so
    /// they hang straight; they show between the horizon and the deck. Over a
    /// cloud stack they hang by the drawn share of their band under its raining
    /// layers (`virga_share`), none at Cover 0.
    pub(super) fn virga(&self, d: Vec3f) -> f32 {
        if self.effects.rain <= 0.0 || !(d.y > 0.0) || !(self.virga_share > 0.0) {
            return 0.0;
        }
        let band = smooth(0.0, 0.04, d.y) * (1.0 - smooth(0.2, 0.45, d.y));
        if band <= 0.0 {
            return 0.0;
        }
        let azimuth = d.x.atan2(-d.z) + VIRGA_SLANT * d.y;
        // Read on a circle, so the azimuth wraps without a seam.
        let noise = fbm2(VIRGA_RING * azimuth.cos(), VIRGA_RING * azimuth.sin(), 4, self.seed ^ 0x51a_f7);
        VIRGA_DARKEN * self.effects.rain.min(1.0) * smooth(0.5, 0.72, noise) * band * self.virga_share
    }
}

/// The puddle noise's threshold at wetness `wet`. Up to 0.5 the old 0.72 - 0.34 wet, bit for bit (the fog kind's 0.2).
/// Toward 0.9 it drops 0.04 more (a little more water under the rain and storm kinds). Past 0.9 the water rises between
/// the puddles instead (`puddle_flood`).
pub(crate) fn puddle_threshold(wet: f32) -> f32 {
    // up to 0.5 the extra term is 0, and a - 0 is a: the old threshold bit for bit
    0.72 - 0.34 * wet - 0.04 * smooth(0.5, 0.9, wet)
}

/// Schlick's Fresnel for water seen `down` (the sine of the depression, 0..1) over a level surface: a mirror at grazing
/// angles, WATER_F0 head-on (the skyline strip's sea has the same F0): the puddles' and the floor's lake's (plan hdri-8 D2).
pub(crate) fn water_fresnel(down: f32) -> f32 {
    WATER_F0 + (1.0 - WATER_F0) * (1.0 - down).powi(5)
}

/// Standing water over a ground `c` (as lit, `relit_ground`) that mirrors `mirror` by `fresnel` (`water_fresnel`): what
/// shows of its bottom, PUDDLE_BOTTOM of it, through the rest.
pub(crate) fn water_surface(c: Vec3f, mirror: Vec3f, fresnel: f32) -> Vec3f {
    c * (PUDDLE_BOTTOM * (1.0 - fresnel)) + mirror * fresnel
}

/// How far the water has risen over the ground between the puddles at wetness `wet`: 0 up to 0.9, all of it at 1.00,
/// growing with each step between (((wet - 0.9) / 0.1)^2: a quarter at 0.95, 0.81 at 0.99). The puddles' share then
/// grows step by step to the whole floor, reached only at 1.00 (plan hdri-6 §5); the threshold alone would cover the
/// floor from about 0.96 (its noise share saturates there), and the slider's last steps would change nothing.
pub(crate) fn puddle_flood(wet: f32) -> f32 {
    let top = ((wet - 0.9) / 0.1).clamp(0.0, 1.0);
    top * top
}

/// A cover `cover` with the water risen by `flood` (`puddle_flood`) over the rest: `cover` itself at 0 (bit for bit),
/// exactly 1 at 1.
fn flooded(cover: f32, flood: f32) -> f32 {
    if flood > 0.0 { 1.0 - (1.0 - cover) * (1.0 - flood) } else { cover }
}

/// How a wet ground's puddles are read (`Weather::puddle_cover`): their field (the map's own), their mean share everywhere, none
/// (the damp ground between them), or everywhere (the floor's water, what shows where the skyline's strip gives way).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Puddles {
    Field,
    Even,
    Dry,
    Full,
}

/// The ground the dry sky drew along `d` (`ground`), lit by the clear sky,
/// taken to this map's light by `gain` (`Env` measures it once per map: under
/// a closed deck the deck's light over the clear sky's, D7; exactly 1 when
/// nothing covers the sky). The atmosphere and the night lit their ground
/// with the clear sky and its discs; the gain follows the atmosphere's own
/// blend from the horizon haze into the ground. Above the horizon `ground`
/// passes unchanged. With or without a weather: the clouds alone can close
/// the deck.
pub fn relit_ground(d: Vec3f, ground: Vec3f, gain: Vec3f) -> Vec3f {
    if !(d.y < 0.0) {
        return ground;
    }
    let down = (-d.y).min(1.0);
    let one = Vec3f::all(1.0);
    ground * (one + (gain - one) * smooth(0.0, GROUND_BLEND, down))
}

/// What [`haze_relit`] reads along a ground-side direction (only where the ground side still blends into the haze):
/// the stack's light just above the horizon along its azimuth over the clear sky's luminance there (`ring`, the
/// horizon ring's), the clear sky's horizon haze along that azimuth, its lit ground, its ground side along the
/// direction itself, and the night's part of the ground side there (`Env::night_ground_side`: the night sky's
/// light on the ground, through the night air), which the day's clear sky never explains.
pub(crate) struct HazeFrame {
    pub(crate) ring: Vec3f,
    pub(crate) haze: Vec3f,
    pub(crate) ground: Vec3f,
    pub(crate) clear: Vec3f,
    pub(crate) night: Vec3f,
}

/// The ground side `c` along `d` as it goes into [`relit_ground`] under a modern cloud stack (design §12.14 item 2).
/// The clear ground side is the horizon haze blended into the lit ground over the atmosphere's blend; under the stack
/// each part takes its own light: the haze the stack's light just above the horizon along `d`'s azimuth (in the
/// stack's own colour, so the ground side is continuous with the sky there and keeps no blue of the clear haze), the
/// ground `gain` (the light under the clouds, `Env::ground_gain`); `c`'s own detail over the clear ground side (a floor,
/// the weather's ground, the night) is kept, over `relit_ground`'s own factor. So the ground side goes from the
/// horizon's light to the lit ground's and never past either. `c` at and above the horizon and where the blend has
/// reached the ground, which read no `frame()`. (Round 4 took the ring's ratio over the whole clear blend, the sunlit
/// clear ground's share too: toward the sun the ground side rose to 1.75 times the horizon's light 1.5 degrees down,
/// a lighter strip under the horizon.) The night's part of `c` (`HazeFrame::night`) passes through untouched: it is
/// the night sky's light, which the clear day sky's light never explains, so relighting it by
/// the stack's day light took a lit road to black over the lowest three degrees (the owner's "why does the road
/// stop", 2026-11-07); the deck's own take on the night's light is the night sky's (the moon it hides).
pub(crate) fn haze_relit(d: Vec3f, c: Vec3f, gain: Vec3f, frame: &dyn Fn() -> HazeFrame) -> Vec3f {
    if !(d.y < 0.0) {
        return c;
    }
    let s = smooth(0.0, GROUND_BLEND, (-d.y).min(1.0));
    if s >= 1.0 {
        return c;
    }
    let f = frame();
    let c = c - f.night;
    let lit = f.ring * luminance(f.haze) * (1.0 - s) + f.ground * gain * s;
    let over = |lit: f32, c: f32, clear: f32, g: f32| {
        let detail = if clear > 1.0e-9 && c.is_finite() { c / clear } else { 1.0 };
        let k = 1.0 + (g - 1.0) * s;
        if k > 1.0e-9 && lit.is_finite() { lit * detail / k } else { c }
    };
    vec3f(over(lit.x, c.x, f.clear.x, gain.x), over(lit.y, c.y, f.clear.y, gain.y), over(lit.z, c.z, f.clear.z, gain.z)) + f.night
}

/// How the clouds relight the air between a viewer at a height of its own and the ground, per part of its light
/// (`atmosphere::AirLight`), per channel; `Env` measures it once a map with the ground's gain. Half or more of the clear
/// air's light is the sun's, scattered once (from 2000 m with the sun 30 degrees up, half of it away from the sun and
/// three quarters toward it: Rayleigh-blue, with the haze's glow toward the sun), and a closed deck hides the sun from
/// that air: the ground's gain kept that part, so the land under a grey deck stayed sky-blue and glowed toward the
/// hidden sun.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AirRelight {
    /// What reaches the air of the sun's light: the clouds' cover along the sun's disc, as the key takes it.
    pub(crate) sunlit: Vec3f,
    /// The light round the air under the clouds over the clear sky's: what the multiple scattering is a scattering of.
    pub(crate) diffuse: Vec3f,
}

/// What [`aerial_relit`] reads over the lowest GROUND_BLEND under a cloud stack with a modern entry, where the air takes
/// the horizon's light, as [`HazeFrame`]'s: the stack's light just above the horizon along the direction's azimuth over
/// the clear sky's luminance there (`ring`), the clear sky's horizon haze along that azimuth (`haze`) and the night's
/// part of the ground side (`night`).
pub(crate) struct AirFrame {
    pub(crate) ring: Vec3f,
    pub(crate) haze: Vec3f,
    pub(crate) night: Vec3f,
}

/// [`haze_relit`] and [`relit_ground`] for a sky seen from a viewer height (`AtmosphereParams::viewer_height_m`), under
/// any cover. There the clear ground side `c` is no blend of the horizon's haze into the ground over GROUND_BLEND: at
/// every depression it is the air's own light in front of the ground (`air`, `Atmosphere::air_light`) plus the ground's
/// light through that air, the ground fading into the haze by its distance; `grounded` says whether a ground stands
/// behind the air at all (not between level and the grazing ray over the planet's ground). Each part takes its own
/// light (`relight`): the air's sunlit part what reaches it of the sun, its diffuse part the light round it under the
/// clouds, their sum held inside the gamut as the clear air's is (`AirLight::relit`; summed raw, a low sun's negative
/// blue took the ground side toward it below 0), the ground behind it `gain` (the light on the ground under the clouds,
/// `Env::ground_gain`). The gain alone relit the whole ground side, which keeps the clear air's sunlit share: from
/// 2000 m under a closed Nimbostratus the land 10 degrees down was 2.4 times as blue as red, and 3 degrees down toward
/// the hidden sun four times the ground's light. Over the lowest GROUND_BLEND the air blends into its light at level,
/// as `relit_ground` blends: under a cloud stack with a modern entry (`horizon`) the stack's light just above the
/// horizon along `d`'s azimuth over the clear haze's there, per channel (`ring` times the haze's luminance over the
/// haze: at level the air is that haze and takes the stack's own colour, as `haze_relit`'s haze does), and the night's
/// part passes through untouched; under the other covers (a classic stack, the older deck, the volume, the weather's
/// deck) its clear light, as `relit_ground` leaves the horizon. What `c` holds past an air with no ground behind it (a
/// disc over a dipped horizon, the stars) passes unrelit. Returned over `relit_ground`'s own factor, as `haze_relit`'s
/// is. `horizon` is read only over the band, `air` below the horizon.
pub(crate) fn aerial_relit(
    d: Vec3f,
    c: Vec3f,
    gain: Vec3f,
    relight: &AirRelight,
    grounded: bool,
    air: &dyn Fn() -> crate::atmosphere::AirLight,
    horizon: Option<&dyn Fn() -> AirFrame>,
) -> Vec3f {
    if !(d.y < 0.0) {
        return c;
    }
    let s = smooth(0.0, GROUND_BLEND, (-d.y).min(1.0));
    let air = air();
    let total = air.total();
    // the air under the clouds: its sunlit part by the sun's light that reaches it, its diffuse part by the light round
    // it, held inside the gamut as the clear air is
    let under = air.relit(relight.sunlit, relight.diffuse);
    // the air's light at level: the stack's horizon light over the band under a modern stack, else its clear light
    let (c, level, night) = match horizon {
        Some(frame) if s < 1.0 => {
            let f = frame();
            let lum = luminance(f.haze);
            let ring = |air: f32, ring: f32, haze: f32| if haze > 1.0e-9 && air.is_finite() { ring * lum * (air / haze) } else { f32::NAN };
            (c - f.night, vec3f(ring(total.x, f.ring.x, f.haze.x), ring(total.y, f.ring.y, f.haze.y), ring(total.z, f.ring.z, f.haze.z)), f.night)
        }
        _ => (c, total, Vec3f::default()),
    };
    let relit = |c: f32, total: f32, level: f32, under: f32, g: f32| {
        // (a dark clear horizon, which gives no ratio, takes the air under the clouds at level too)
        let level = if level.is_finite() { level } else { under };
        let rest = c - total;
        let lit = level * (1.0 - s) + under * s + if grounded { rest * g } else { rest };
        let k = 1.0 + (g - 1.0) * s;
        if k > 1.0e-9 && lit.is_finite() { lit / k } else { c }
    };
    vec3f(
        relit(c.x, total.x, level.x, under.x, gain.x),
        relit(c.y, total.y, level.y, under.y, gain.y),
        relit(c.z, total.z, level.z, under.z, gain.z),
    ) + night
}

/// Optical depth along a ray of elevation sine `sin_elevation` through a level
/// slab `height_m` thick whose depth straight up is `zenith_depth`, over its
/// path (`slab_path_from`, the ground `eye_m` below) up to `far_m`: what stands nearer is seen through only
/// that much of the slab. `f32::INFINITY` (or any `far_m` at least the path)
/// is the whole path, bit for bit (`capped`).
fn slab_depth(sin_elevation: f32, zenith_depth: f32, height_m: f32, range_m: f32, far_m: f32, eye_m: f32) -> f32 {
    if !(zenith_depth > 0.0) {
        return 0.0;
    }
    zenith_depth / height_m * capped(slab_path_from(sin_elevation, height_m, range_m, eye_m), far_m)
}

/// `path` capped at `far_m`: `far_m` where it is shorter, else `path` itself, the very float (also a NaN path, which
/// `f32::min` would turn into `far_m`; a NaN `far_m` caps nothing).
fn capped(path: f32, far_m: f32) -> f32 {
    if far_m < path { far_m } else { path }
}

/// The path (m) a ray of elevation sine `sin_elevation` runs through a level
/// slab `height_m` thick. A level path is capped at `range_m`; below the
/// horizon the ray ends on the ground, an eye height below, once the
/// atmosphere's ground blend (GROUND_BLEND) is past. The two branches meet at
/// the horizon. The eye is EYE_M over the ground (`slab_path_from` for another).
#[cfg(test)]
fn slab_path(sin_elevation: f32, height_m: f32, range_m: f32) -> f32 {
    slab_path_from(sin_elevation, height_m, range_m, EYE_M)
}

/// [`slab_path`] with the ground `eye_m` below the eye (a roof's eye over the street: `Weather::with_ground_eye`), so
/// a look down runs that much further to it. The slab still stands on the ground with the eye at its foot.
fn slab_path_from(sin_elevation: f32, height_m: f32, range_m: f32, eye_m: f32) -> f32 {
    if sin_elevation >= 0.0 {
        height_m / (sin_elevation + height_m / range_m)
    } else {
        // Just below the horizon the atmosphere still draws distant haze (its
        // ground blend): that is as far off as the horizon itself. The path
        // shortens to the ground an eye height below as the ground takes over.
        let ground = eye_m / (-sin_elevation + eye_m / range_m);
        range_m + (ground - range_m) * smooth(0.0, GROUND_BLEND, -sin_elevation)
    }
}

/// How much of a level slab `height_m` thick a path along elevation sine `sin_elevation` climbs before it leaves it or
/// ends (`slab_path`, capped at `far_m`): 0..1, 0 at and below the horizon.
fn slab_reach(sin_elevation: f32, height_m: f32, range_m: f32, far_m: f32, eye_m: f32) -> f32 {
    (capped(slab_path_from(sin_elevation, height_m, range_m, eye_m), far_m) * sin_elevation.max(0.0) / height_m).clamp(0.0, 1.0)
}

/// A fog amount as the depth it gives, per FOG_ZENITH: linear over the kinds'
/// amounts, then steeply denser toward 1 (FOG_DENSE).
fn thickened(fog: f32) -> f32 {
    fog * (1.0 + FOG_DENSE * fog.powi(16))
}

/// Distance from point `p` to the segment a-b, all in the bolt's plane.
fn segment_distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (abx, aby) = (b[0] - a[0], b[1] - a[1]);
    let (apx, apy) = (p[0] - a[0], p[1] - a[1]);
    let length2 = abx * abx + aby * aby;
    let t = if length2 > 0.0 { ((apx * abx + apy * aby) / length2).clamp(0.0, 1.0) } else { 0.0 };
    let (dx, dy) = (apx - abx * t, apy - aby * t);
    (dx * dx + dy * dy).sqrt()
}

use crate::patterns::gauss;

/// `gauss` across a line, averaged over a texel whose square projects onto
/// the line's normal as two sides `sides` long: the profile convolved with
/// both boxes (the square's shadow on the normal is their convolution, a
/// trapezoid), at `distance` from the line (D7). Its integral across the line
/// is `gauss`'s, sigma x sqrt(pi), at every texel size, so a bake holds the
/// line's light whatever its width; sides under a twentieth of sigma are the
/// profile itself. Computed through the profile's second antiderivative,
/// four terms in f64 (they cancel to the few digits that remain).
fn texel_gauss(distance: f32, sigma: f32, sides: [f32; 2]) -> f32 {
    let (a, b) = (sides[0].max(sides[1]) as f64, sides[0].min(sides[1]) as f64);
    let s = sigma as f64;
    if !(a > 0.05 * s) {
        return gauss(distance, sigma);
    }
    let z = distance.abs() as f64;
    // Nothing of the line reaches the trapezoid (e^-36).
    if (z - 0.5 * (a + b)) / s > 6.0 {
        return 0.0;
    }
    // The profile's first antiderivative is s sqrt(pi)/2 erf(x/s); its second:
    let second = |x: f64| x * erf(x / s) + s / std::f64::consts::PI.sqrt() * (-(x / s) * (x / s)).exp();
    let k = 0.5 * s * std::f64::consts::PI.sqrt();
    let value = if b > 0.05 * s {
        k * (second(z + 0.5 * (a + b)) - second(z + 0.5 * (a - b)) - second(z - 0.5 * (a - b)) + second(z - 0.5 * (a + b))) / (a * b)
    } else {
        // One box: the first antiderivative's difference.
        k * (erf((z + 0.5 * a) / s) - erf((z - 0.5 * a) / s)) / a
    };
    value.max(0.0) as f32
}

/// The share of a texel that lies past a point of a line, the texel centred
/// `t` beyond the point and its square projected onto the line as two sides
/// `sides` long (a trapezoid of unit area): 0 well before the point, 1 well
/// past it, a smooth piecewise ramp between. The cover of a run [0, L] is the
/// step at t less the step at t - L.
fn trapezoid_step(t: f32, sides: [f32; 2]) -> f32 {
    let (a, b) = (sides[0].max(sides[1]) as f64, sides[0].min(sides[1]) as f64);
    let t = t as f64;
    if !(a > 0.0) {
        return if t >= 0.0 { 1.0 } else { 0.0 };
    }
    let step = if b > 1.0e-6 * a {
        // The step's second antiderivative is max(x, 0)^2 / 2.
        let q = |x: f64| 0.5 * x.max(0.0) * x.max(0.0);
        (q(t + 0.5 * (a + b)) - q(t + 0.5 * (a - b)) - q(t - 0.5 * (a - b)) + q(t - 0.5 * (a + b))) / (a * b)
    } else {
        (t / a + 0.5).clamp(0.0, 1.0)
    };
    step.clamp(0.0, 1.0) as f32
}

/// The error function (Abramowitz and Stegun 7.1.26, within 1.5e-7).
fn erf(x: f64) -> f64 {
    let t = 1.0 / (1.0 + 0.327_591_1 * x.abs());
    let poly = t * (0.254_829_592 + t * (-0.284_496_736 + t * (1.421_413_741 + t * (-1.453_152_027 + t * 1.061_405_429))));
    let value = 1.0 - poly * (-x * x).exp();
    if x < 0.0 { -value } else { value }
}

use crate::patterns::smooth;

#[cfg(test)]
mod tests {
    use super::*;

    fn sun() -> Vec3f {
        dir_from_az_el(180.0, 40.0)
    }

    /// The default sky under one weather kind, everything else at its default.
    /// A sky under `kind`; a storm with the Lightning tick, so it has its bolt (Storm brings none of its own: its
    /// bolts are lightning layers).
    fn sky_with(kind: &str) -> SkyParams {
        let mut sky = SkyParams::default();
        sky.weather = Some(WeatherParams { kind: kind.to_string(), lightning: kind == "storm", ..WeatherParams::default() });
        sky
    }

    fn weather(kind: &str) -> Weather {
        Weather::new(&sky_with(kind), sun()).expect("this kind draws something")
    }

    #[test]
    fn kinds_are_floors_over_the_skys_own_fields() {
        let plain = SkyParams::default();
        assert_eq!(weathered_sky(&plain), plain, "no weather, no change");
        assert_eq!(weathered_sky(&sky_with("clear")), sky_with("clear"));
        let overcast = weathered_sky(&sky_with("overcast"));
        assert!(overcast.clouds.coverage >= 0.95 && overcast.clouds.sharpness <= 0.25 && overcast.atmosphere.haze >= 1.5);
        // A floor never lowers what the user set higher.
        let mut hazy = sky_with("hazy");
        hazy.atmosphere.haze = 6.0;
        assert_eq!(weathered_sky(&hazy).atmosphere.haze, 6.0);
        assert_eq!(weathered_sky(&sky_with("hazy")).atmosphere.haze, 3.0);
        // The stored weather block is not rewritten, and folding twice changes nothing more.
        let storm = weathered_sky(&sky_with("storm"));
        assert_eq!(storm.weather, sky_with("storm").weather);
        assert_eq!(weathered_sky(&storm), storm);
        // Snow lies on the ground at albedo 0.8, from the kind or from the tick.
        assert_eq!(weathered_sky(&sky_with("snow")).atmosphere.ground_color, [0.8, 0.8, 0.8]);
        let mut dusting = sky_with("clear");
        dusting.weather.as_mut().unwrap().snow = true;
        assert_eq!(weathered_sky(&dusting).atmosphere.ground_color, [0.8, 0.8, 0.8]);
        assert_eq!(weathered_sky(&sky_with("rain")).atmosphere.ground_color, plain.atmosphere.ground_color);
    }

    #[test]
    fn a_kind_alone_brings_its_effects_and_the_numbers_only_add() {
        let of = |kind: &str| effects(&WeatherParams { kind: kind.to_string(), ..WeatherParams::default() });
        assert_eq!(of("clear"), Effects { fog: 0.0, rain: 0.0, wet_ground: 0.0, snow: false, lightning: false });
        assert!(of("fog").fog >= 0.5);
        assert!(of("rain").rain >= 0.5 && of("rain").wet_ground >= 0.5 && !of("rain").lightning);
        // (a storm's bolts are lightning layers: the kind brings none of its own)
        assert!(!of("storm").lightning && of("storm").rain > of("rain").rain);
        assert!(of("snow").snow && !of("rain").snow);
        // On clear the numbers act alone.
        let wet = effects(&WeatherParams { fog: 0.4, wet_ground: 1.0, lightning: true, ..WeatherParams::default() });
        assert_eq!((wet.fog, wet.wet_ground, wet.lightning), (0.4, 1.0, true));
        // On a kind they add; they never take away from it.
        let rain = effects(&WeatherParams { kind: "rain".to_string(), rain: 0.1, fog: 0.9, ..WeatherParams::default() });
        assert_eq!((rain.rain, rain.fog), (of("rain").rain, 0.9));
    }

    #[test]
    fn kinds_follow_the_weather_apps_sky_kinds() {
        // apps/apps/weather/src/model.rs: Clear = 0, Partly = 1, Overcast = 2, Rain = 3,
        // Snow = 4, Fog = 5, Thunder = 6, Unknown = 7.
        let kinds: Vec<WeatherKind> = (0..8).map(kind_for_sky_kind).collect();
        assert_eq!(
            kinds,
            [
                WeatherKind::Clear,
                WeatherKind::Clear,
                WeatherKind::Overcast,
                WeatherKind::Rain,
                WeatherKind::Snow,
                WeatherKind::Fog,
                WeatherKind::Storm,
                WeatherKind::Clear
            ]
        );
        assert_eq!(kind_for_sky_kind(99), WeatherKind::Clear);
    }

    #[test]
    fn fair_weather_draws_nothing() {
        assert!(Weather::new(&SkyParams::default(), sun()).is_none());
        assert!(Weather::new(&sky_with("clear"), sun()).is_none());
        assert!(Weather::new(&sky_with("hazy"), sun()).is_some());
        let rain = weather("rain");
        let storm = weather("storm");
        assert!(storm.cloud_gain() < rain.cloud_gain() && rain.cloud_gain() < 1.0);
        assert_eq!(weather("hazy").cloud_gain(), 1.0);
        assert!(rain.mirrors() && !weather("hazy").mirrors());
        assert_eq!(weather("snow").ground_color(), [0.8, 0.8, 0.8]);
        assert_eq!(rain.ground_color(), SkyParams::default().atmosphere.ground_color);
        assert_eq!(rain.effects(), effects(sky_with("rain").weather.as_ref().unwrap()));
    }

    #[test]
    fn fog_veils_the_horizon_before_the_zenith_and_glows_toward_the_sun() {
        let fog = weather("fog");
        let up = vec3f(0.0, 1.0, 0.0);
        assert!(fog.transmittance_toward(dir_from_az_el(0.0, 0.5)) < 0.01, "the horizon is lost in fog");
        let overhead = fog.transmittance_toward(up);
        assert!(overhead > 0.05 && overhead < 0.5, "the sky overhead is dimmed, not gone: {overhead}");
        // Looking down, the ground an eye height below is close: little fog in between.
        assert!(fog.transmittance_toward(vec3f(0.0, -1.0, 0.0)) > 0.9);
        // Continuous through the horizon.
        let mist = Weather::new(&{ let mut s = sky_with("clear"); s.weather.as_mut().unwrap().fog = 0.02; s }, sun()).unwrap();
        let (above, below) = (
            mist.transmittance_toward(vec3f(1.0, 1.0e-6, 0.0).normalize()),
            mist.transmittance_toward(vec3f(1.0, -1.0e-6, 0.0).normalize()),
        );
        assert!((above - below).abs() < 0.01, "{above} vs {below}");
        // What is behind thick fog is replaced by the fog's own light...
        let (sun_e, ambient) = (vec3f(10.0, 10.0, 10.0), vec3f(0.3, 0.4, 0.6));
        let red = vec3f(100.0, 0.0, 0.0);
        let level = fog.veil(dir_from_az_el(0.0, 0.5), red, sun_e, ambient);
        assert!(level.x < 5.0 && level.z > 0.1, "{level:?}");
        // ...and overhead part of it still shows.
        assert!(fog.veil(up, red, sun_e, ambient).x > 5.0);
        // Fog scatters forward: it is brighter toward the sun than away from it.
        let toward = luminance(fog.veil(dir_from_az_el(180.0, 1.0), Vec3f::default(), sun_e, ambient));
        let away = luminance(fog.veil(dir_from_az_el(0.0, 1.0), Vec3f::default(), sun_e, ambient));
        assert!(toward > 1.5 * away, "{toward} vs {away}");
        // With the sun gone the fog is the sky's own grey.
        let unlit = fog.veil(dir_from_az_el(0.0, 0.5), red, Vec3f::default(), ambient);
        assert!(unlit.x > 0.2 && unlit.x < 0.5 && unlit.z > unlit.x, "{unlit:?}");
    }

    /// Fog 1 is dense fog, about 30 m of sight at the ground: the deck
    /// overhead and the ground past ten metres or so are lost in it, and only
    /// the ground at the feet shows (an eye 2 m up looks down through 2 m of
    /// it). The kinds' own amounts, 0.7 and under, keep their depth (B17's fix
    /// round: fog 1 was only 1.4 times as deep as fog 0.7, and hid nothing more).
    #[test]
    fn the_densest_fog_leaves_only_the_ground_at_the_feet() {
        let mut sky = sky_with("fog");
        sky.weather.as_mut().unwrap().fog = 1.0;
        let dense = Weather::new(&sky, sun()).unwrap();
        let up = vec3f(0.0, 1.0, 0.0);
        let overhead = dense.transmittance_toward(up);
        assert!(overhead < 1.0e-3, "the deck overhead is lost: {overhead}");
        let (ten, five) = (dense.transmittance_toward(dir_from_az_el(0.0, -10.0)), dense.transmittance_toward(dir_from_az_el(0.0, -5.0)));
        assert!(ten < 0.35 && five < 0.1, "the ground 11 m and 23 m off: {ten}, {five}");
        let feet = dense.transmittance_toward(vec3f(0.0, -1.0, 0.0));
        assert!(feet > 0.5, "the ground at the feet still shows: {feet}");
        // The kind's own fog 0.7 is within 3 % of its linear depth.
        let kind = weather("fog").fog_depth(up);
        let linear = slab_depth(1.0, 0.7 * FOG_ZENITH, FOG_HEIGHT_M, FOG_RANGE_M, f32::INFINITY, EYE_M);
        assert!((kind / linear - 1.0).abs() < 0.03, "{kind} vs {linear}");
    }

    #[test]
    fn rain_greys_the_distance_and_hangs_virga_under_the_deck() {
        let rain = weather("rain");
        assert!(rain.transmittance_toward(dir_from_az_el(90.0, 1.0)) < 0.2);
        assert!(rain.transmittance_toward(vec3f(0.0, 1.0, 0.0)) > 0.3);
        // Virga hangs between the horizon and the deck: none below the horizon, none overhead.
        assert_eq!(rain.virga(dir_from_az_el(10.0, -5.0)), 0.0);
        assert_eq!(rain.virga(vec3f(0.0, 1.0, 0.0)), 0.0);
        let shafts: Vec<f32> = (0..360).map(|az| rain.virga(dir_from_az_el(az as f32, 8.0))).collect();
        let lo = shafts.iter().cloned().fold(f32::MAX, f32::min);
        let hi = shafts.iter().cloned().fold(0.0, f32::max);
        assert!(hi > 0.15 && lo < 0.02, "shafts and gaps: {lo}..{hi}");
        assert!(shafts.iter().all(|v| (0.0..=VIRGA_DARKEN).contains(v)));
        // The azimuth wraps without a seam.
        let seam = (rain.virga(dir_from_az_el(359.99, 8.0)) - rain.virga(dir_from_az_el(0.01, 8.0))).abs();
        assert!(seam < 0.02, "{seam}");
        // Fog has no shafts.
        assert_eq!(weather("fog").virga(dir_from_az_el(10.0, 8.0)), 0.0);
    }

    #[test]
    fn a_storm_draws_one_seeded_bolt_and_its_flash() {
        let storm = weather("storm");
        let bolt = storm.bolt.as_ref().expect("a storm has its bolt");
        let fine = &bolt.details[0].segments;
        assert!(fine.len() > 1 << BOLT_LEVELS, "a channel and its forks");
        // Where the channel leaves the deck.
        let top = fine[0].a[1];
        // The direction of a point of the bolt's own plane (x across, y elevation; radians).
        let at = |x: f32, y: f32| dir_from_az_el((bolt.azimuth + x / y.cos()).to_degrees(), y.to_degrees());
        // On the channel the bolt outshines everything; just above its top only the flash is left.
        let on_channel = luminance(storm.lightning(at(0.0, top), 0.0));
        let above = luminance(storm.lightning(at(0.0, top + 0.06), 0.0));
        assert!(above > 0.0, "the flash lights the cloud around the channel's top");
        assert!(on_channel > 50.0 * above, "{on_channel} vs {above}");
        // Far from the bolt there is no light at all.
        assert_eq!(storm.lightning(dir_from_az_el(bolt.azimuth.to_degrees() + 180.0, 20.0), 0.0), Vec3f::default());
        // The same seed draws the same bolt; another seed strikes elsewhere.
        assert_eq!(weather("storm").bolt.as_ref().unwrap().azimuth, bolt.azimuth);
        let mut elsewhere = sky_with("storm");
        elsewhere.weather.as_mut().unwrap().seed = 2;
        let other = Weather::new(&elsewhere, sun()).unwrap();
        assert_ne!(other.bolt.as_ref().unwrap().azimuth, bolt.azimuth);
        // Rain alone has no lightning; the tick adds a bolt to any weather.
        assert!(weather("rain").bolt.is_none());
        assert_eq!(weather("rain").lightning(at(0.0, top), 0.0), Vec3f::default());
        let mut ticked = sky_with("clear");
        ticked.weather.as_mut().unwrap().lightning = true;
        assert!(Weather::new(&ticked, sun()).unwrap().bolt.is_some());
    }

    /// D7 (L:245): the flash is the cloud round the bolt's top lit from
    /// inside, so it fades out over the atmosphere's ground blend below the
    /// horizon (3 degrees). It reached about 24 degrees down, where the near
    /// ground glowed at several times the storm ground's own light.
    #[test]
    fn the_flash_fades_at_the_horizon() {
        let storm = weather("storm");
        let bolt = storm.bolt.as_ref().unwrap();
        // Twenty degrees beside the channel only the flash lights the sky.
        let beside = bolt.azimuth.to_degrees() + 20.0;
        let at = |el: f32| luminance(storm.lightning(dir_from_az_el(beside, el), 0.0));
        assert!(at(0.0) > 0.0 && at(5.0) > 0.0, "the flash lights the sky by the bolt");
        for el in [-3.5f32, -5.0, -10.0, -20.0] {
            assert_eq!(at(el), 0.0, "{el} degrees down");
        }
        // No step: from 4 degrees down to 4 up no 0.01 degrees changes it by
        // 3 % of the most it shows there.
        let sweep: Vec<f32> = (0..=800).map(|i| at(-4.0 + 0.01 * i as f32)).collect();
        let most = sweep.iter().cloned().fold(0.0, f32::max);
        for (i, pair) in sweep.windows(2).enumerate() {
            assert!((pair[1] - pair[0]).abs() < 0.03 * most, "{} degrees: {} -> {}", -4.0 + 0.01 * (i + 1) as f32, pair[0], pair[1]);
        }
    }

    /// D7 (M7): the bolt's channel, 0.12 degrees across with a 0.5 degree
    /// halo, is averaged over each texel of a bake (`lightning`'s `texel`),
    /// so a storm map holds the bolt's light at every width; sampled at the
    /// texel centres alone it held -41 to +23 % of it from 256 to 512 wide
    /// (the review's probe; 0.45 at 64 wide here). The light of the bolt and
    /// its flash in a bake of each width from 96 to 1024, against a 2048
    /// wide one, for six seeds, and what a studio window filled with sky shows
    /// of it from 128 to 1024, for two. (At 64 wide, 5.6 degree texels, it
    /// holds 0.94 to 1.03: the channel kinks more finely than such a texel.)
    #[test]
    fn the_bolts_light_does_not_change_with_the_bake_width() {
        /// How far a bake's bolt may stray from the finest one's: a straight
        /// channel holds its light exactly, a kinked one to the grid's
        /// sampling of its joints (2.5 % at 128 wide, 1.3 % from 192).
        const BOLT_LIGHT_TOLERANCE: f64 = 0.03;
        let pi = std::f32::consts::PI;
        for seed in [1u32, 2, 3, 4, 5, 6] {
            let mut sky = sky_with("storm");
            sky.weather.as_mut().unwrap().seed = seed;
            let storm = Weather::new(&sky, sun()).unwrap();
            let light = |width: usize| -> f64 {
                let height = width / 2;
                let texel = std::f32::consts::TAU / width as f32;
                let mut sum = 0.0f64;
                for y in 0..height {
                    let v = (y as f32 + 0.5) / height as f32;
                    let area = (texel * (pi / height as f32) * (v * pi).sin()) as f64;
                    for x in 0..width {
                        let d = vec3f_of(makepad_render_material::ibl::equirect_uv_to_dir([(x as f32 + 0.5) / width as f32, v]));
                        sum += luminance(storm.lightning(d, texel)) as f64 * area;
                    }
                }
                sum
            };
            let finest = light(2048);
            for width in [96usize, 128, 192, 256, 384, 512, 1024] {
                let ratio = light(width) / finest;
                assert!((ratio - 1.0).abs() < BOLT_LIGHT_TOLERANCE, "seed {seed}, {width} wide: {ratio:.4} of the bolt's light");
            }
        }
        // And through a studio window filled with sky, which shows the
        // lightless Sky-mode copy behind the studio (the review's item 4): a
        // bake hands the copy its texel too. Point-sampled there, the window
        // held 0.59 to 1.16 of the finest bake's light from 128 to 1024 wide
        // (0.975 to 1.002 now). The light over the window's box (a black
        // backdrop, one pane, no frame: the sky and the bolt it shows), at each
        // width against the finest.
        for seed in [1u32, 2] {
            let mut sky = sky_with("storm");
            sky.weather.as_mut().unwrap().seed = seed;
            let bolt = Weather::new(&sky, sun()).unwrap().bolt.unwrap();
            let (azimuth, elevation) = (bolt.azimuth.to_degrees(), 17.0f32);
            let mut p = crate::HdriParams { mode: "studio".to_string(), sky, ..crate::HdriParams::default() };
            p.studio.top = [0.0; 3];
            p.studio.horizon = [0.0; 3];
            p.studio.floor = [0.0; 3];
            p.lights = vec![crate::LightParams {
                azimuth_deg: azimuth,
                elevation_deg: elevation,
                width_deg: 36.0,
                height_deg: 40.0,
                softness: 0.05,
                intensity_ev: 0.0,
                gobo: Some(crate::GoboParams { panes_x: 1, panes_y: 1, frame: 0.0, fill_sky: true, ..crate::GoboParams::default() }),
                ..crate::LightParams::default()
            }];
            let env = crate::Env::new(&p);
            let light = |width: usize| -> f64 {
                let height = width / 2;
                let texel = std::f32::consts::TAU / width as f32;
                let at = crate::Sampling::bake(width, None);
                let mut sum = 0.0f64;
                for y in 0..height {
                    let v = (y as f32 + 0.5) / height as f32;
                    let el = 90.0 - v * 180.0;
                    if !(-5.0..=elevation + 24.0).contains(&el) {
                        continue;
                    }
                    let area = (texel * (pi / height as f32) * (v * pi).sin()) as f64;
                    for x in 0..width {
                        let d = vec3f_of(makepad_render_material::ibl::equirect_uv_to_dir([(x as f32 + 0.5) / width as f32, v]));
                        let mut turn = d.x.atan2(-d.z).to_degrees() - azimuth;
                        turn -= 360.0 * (turn / 360.0).round();
                        if turn.abs() > 24.0 {
                            continue;
                        }
                        sum += luminance(env.radiance_with(d, None, at)) as f64 * area;
                    }
                }
                sum
            };
            let finest = light(2048);
            for width in [128usize, 256, 512, 1024] {
                let ratio = light(width) / finest;
                assert!((ratio - 1.0).abs() < BOLT_LIGHT_TOLERANCE, "seed {seed}, a studio window {width} wide: {ratio:.4} of its light");
            }
        }
    }

    fn vec3f_of(d: [f32; 3]) -> Vec3f {
        vec3f(d[0], d[1], d[2])
    }

    /// `mirror_share_sheened` is the slope of the ground as the map draws it in what it mirrors (`ground_sheened` is
    /// affine in it, the damp ground's sheen held), for every way the puddles are read, on a damp, a puddled, a flooding
    /// and a flooded floor, near the horizon and near the feet.
    #[test]
    fn the_mirror_share_is_the_grounds_slope_in_its_mirror() {
        for wet_ground in [0.3, 0.7, 0.95, 1.0] {
            let mut sky = sky_with("clear");
            sky.weather.as_mut().unwrap().wet_ground = wet_ground;
            let w = Weather::new(&sky, sun()).unwrap();
            let one = Vec3f::all(1.0);
            let sheen = || vec3f(0.3, 0.4, 0.5);
            for puddles in [Puddles::Field, Puddles::Even, Puddles::Dry] {
                for i in 0..48 {
                    let d = dir_from_az_el(i as f32 * 7.5, -[0.3, 1.0, 2.0, 5.0, 12.0, 40.0][i % 6]);
                    let cover = w.puddle_cover(d, puddles);
                    let at = |m: f32| w.ground_sheened(d, vec3f(0.2, 0.15, 0.1), one, &|_| Vec3f::all(m), cover, None, &sheen);
                    let slope = (at(10.0) - at(0.0)).x / 10.0;
                    let share = w.mirror_share_sheened(d, cover, false);
                    assert!((slope - share).abs() <= 1e-5, "wet {wet_ground}, {puddles:?}, {d:?}: the slope {slope}, the share {share}");
                }
            }
            assert_eq!(w.mirror_share_sheened(dir_from_az_el(10.0, 5.0), 1.0, false), 0.0, "above the horizon nothing is mirrored");
        }
    }

    #[test]
    fn wet_ground_mirrors_the_sky_at_grazing_angles_and_stands_in_puddles() {
        let mut soaked = sky_with("clear");
        soaked.weather.as_mut().unwrap().wet_ground = 1.0;
        let wet = Weather::new(&soaked, sun()).unwrap();
        let ground = vec3f(0.2, 0.2, 0.2);
        // A blue sky to mirror; it is only ever asked about directions above the horizon.
        let sky = |m: Vec3f| {
            assert!(m.y > 0.0, "the mirror looks up");
            vec3f(0.0, 0.0, 10.0)
        };
        // Straight down water mirrors 2 %: the ground is darker (wet), hardly bluer.
        let one = Vec3f::all(1.0);
        let down = wet.ground(vec3f(0.0, -1.0, 0.0), ground, one, &sky);
        assert!(down.x < 0.2 && down.z < 0.4, "{down:?}");
        // At a grazing angle the sky takes over.
        let grazing = wet.ground(dir_from_az_el(30.0, -1.0), ground, one, &sky);
        assert!(grazing.z > 4.0, "{grazing:?}");
        // Puddles: around the feet some spots mirror far more than others (below Wet ground 1.00, which is all water).
        let mut puddled = sky_with("clear");
        puddled.weather.as_mut().unwrap().wet_ground = 0.7;
        let wet = Weather::new(&puddled, sun()).unwrap();
        let near: Vec<f32> = (0..72).map(|i| wet.ground(dir_from_az_el(i as f32 * 5.0, -20.0), ground, one, &sky).z).collect();
        let lo = near.iter().cloned().fold(f32::MAX, f32::min);
        let hi = near.iter().cloned().fold(0.0, f32::max);
        assert!(hi > 1.3 * lo, "puddles and damp ground: {lo}..{hi}");
        // Above the horizon nothing is ground.
        assert_eq!(wet.ground(dir_from_az_el(30.0, 10.0), ground, vec3f(0.2, 0.3, 0.4), &sky), ground);
        // Dry weather leaves the ground alone, apart from the light this sky
        // puts on it (the gain `Env` measures), past the horizon's blend.
        assert_eq!(weather("hazy").ground(vec3f(0.0, -1.0, 0.0), ground, one, &sky), ground);
        let gain = vec3f(0.2, 0.3, 0.4);
        let lit = weather("overcast").ground(vec3f(0.0, -1.0, 0.0), ground, gain, &|_| Vec3f::default());
        assert!((lit - ground * gain).length() < 1.0e-6, "{lit:?}");
        let at_the_horizon = weather("hazy").ground(dir_from_az_el(0.0, -0.01), ground, gain, &sky);
        assert!((at_the_horizon - ground).length() < 1.0e-3, "{at_the_horizon:?}");
    }

    /// Plan hdri-6 §5: below 1.00 the puddles grow with wetness as before. Up to 0.5 the threshold is the old one, bit for
    /// bit; the rain and storm kinds get a little more water; at 1.00 the whole floor is water, and only there.
    #[test]
    fn the_puddles_grow_as_before_and_fill_the_floor_at_one() {
        let old = |wet: f32| 0.72 - 0.34 * wet;
        for i in 0..=50 {
            let w = i as f32 / 100.0;
            assert_eq!(puddle_threshold(w).to_bits(), old(w).to_bits(), "{w}");
        }
        let share = |t: f32| smooth(-2.0, 2.0, (0.49 - (t + 0.03)) / 0.12);
        let (rain_old, rain) = (share(old(0.7)), share(puddle_threshold(0.7)));
        let (storm_old, storm) = (share(old(0.9)), share(puddle_threshold(0.9)));
        println!("rain {rain_old:.3} -> {rain:.3}, storm {storm_old:.3} -> {storm:.3}");
        assert!(rain > rain_old && rain < rain_old + 0.1, "rain: {rain_old} -> {rain}");
        assert!(storm > storm_old && storm < storm_old + 0.15, "storm: {storm_old} -> {storm}");
        // past the storm's 0.9 the water rises between the puddles, over all of the ground at 1.00
        assert_eq!((puddle_flood(0.9), puddle_flood(1.0)), (0.0, 1.0));
        assert_eq!((flooded(0.37, 0.0).to_bits(), flooded(0.37, 1.0)), (0.37f32.to_bits(), 1.0));
        let mut last = f32::MAX;
        for i in 0..=100 {
            let t = puddle_threshold(i as f32 / 100.0);
            assert!(t < last);
            last = t;
        }
    }

    /// Plan hdri-6 §5, "reaching full cover only at 1.00": the slider's last steps still add water. Up to 0.99 the far
    /// ground (the puddles' mean share, which the skyline's strip takes as its wetness) keeps some ground between the
    /// puddles, each step from 0.95 on adds at least a hundredth of the floor, and near the feet some looks are still
    /// visibly less than water; at 1.00 it is all water.
    #[test]
    fn the_floor_fills_step_by_step_and_is_full_only_at_one() {
        let at = |w: f32| {
            let mut sky = sky_with("clear");
            sky.weather.as_mut().unwrap().wet_ground = w;
            Weather::new(&sky, sun()).unwrap()
        };
        let mut last = at(0.94).puddle_share();
        for i in 95..=99 {
            let share = at(i as f32 / 100.0).puddle_share();
            println!("Wet ground 0.{i}: the far share {share:.4}");
            assert!(share >= last + 0.01 && share <= 0.98, "Wet ground 0.{i}: the far share {last} -> {share}");
            last = share;
        }
        assert_eq!(at(1.0).puddle_share(), 1.0);
        // near looks, where the puddles are drawn in full (closer than PUDDLE_FADE_START_M)
        let near = at(0.99);
        let covers: Vec<f32> = (0..720).map(|i| near.puddle_cover(dir_from_az_el(i as f32 * 0.5, -20.0 - (i % 7) as f32 * 5.0), Puddles::Field)).collect();
        let (least, mean) = (covers.iter().cloned().fold(1.0, f32::min), covers.iter().sum::<f32>() / covers.len() as f32);
        println!("Wet ground 0.99 near the feet: the least cover {least:.3}, the mean {mean:.4}");
        assert!(least < 0.9 && mean < 0.99, "Wet ground 0.99 is all water near the feet: the least cover {least}, the mean {mean}");
    }

    /// At Wet ground 1.00 no direction below the horizon is dry ground: near and far it is under water, and the ground
    /// there is the water's (its bottom through it, the mirror by Fresnel).
    #[test]
    fn at_wet_ground_one_the_whole_floor_is_water() {
        let mut soaked = sky_with("clear");
        soaked.weather.as_mut().unwrap().wet_ground = 1.0;
        let wet = Weather::new(&soaked, sun()).unwrap();
        let (ground, one) = (vec3f(0.2, 0.2, 0.2), Vec3f::all(1.0));
        let sky = |_: Vec3f| vec3f(0.5, 0.6, 2.0);
        let mut state = 7u32;
        let mut next = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) as f32 / 16_777_216.0
        };
        for _ in 0..4000 {
            let d = dir_from_az_el(360.0 * next(), -0.05 - 89.9 * next());
            assert_eq!((wet.puddle_cover(d, Puddles::Field), wet.puddle_cover(d, Puddles::Even)), (1.0, 1.0), "{d:?} is dry");
            let down = (-d.y).min(1.0);
            let fresnel = WATER_F0 + (1.0 - WATER_F0) * (1.0 - down).powi(5);
            let want = relit_ground(d, ground, one) * (PUDDLE_BOTTOM * (1.0 - fresnel)) + sky(d) * fresnel;
            assert!((wet.ground(d, ground, one, &sky) - want).length() < 1e-6, "{d:?}");
        }
        assert_eq!(wet.puddle_share(), 1.0);
        assert_eq!(wet.puddle_cover(dir_from_az_el(10.0, 5.0), Puddles::Field), 0.0, "above the horizon nothing is ground");
    }

    #[test]
    fn the_weather_dims_the_key() {
        let toward_sun = sun();
        assert!(weather("fog").transmittance_toward(toward_sun) < 0.5);
        let hazy = weather("hazy").transmittance_toward(toward_sun);
        assert!(hazy > 0.6 && hazy < 1.0, "{hazy}");
        assert!(weather("storm").transmittance_toward(toward_sun) < weather("rain").transmittance_toward(toward_sun));
    }

    /// D1 (L:260): a rain shaft in front of a low sun dims its disc in the
    /// map (`veil`), so it dims the key by as much: what passes the veil
    /// along a direction is what `transmittance_toward` gives, shaft and all.
    /// The bolt keeps its own dimming (the haze alone, as before).
    #[test]
    fn a_rain_shaft_dims_the_key_as_it_dims_the_disc() {
        let mut sky = SkyParams::default();
        sky.weather = Some(WeatherParams { rain: 0.8, fog: 0.2, ..WeatherParams::default() });
        let rain = Weather::new(&sky, sun()).expect("rain is weather");
        let ring: Vec<Vec3f> = (0..360).map(|az| dir_from_az_el(az as f32, 8.0)).collect();
        let shaft = ring.iter().copied().max_by(|a, b| rain.virga(*a).total_cmp(&rain.virga(*b))).unwrap();
        assert!(rain.virga(shaft) > 0.1, "a shaft hangs on the ring: {}", rain.virga(shaft));
        for d in ring {
            let through = rain.veil(d, vec3f(1.0, 1.0, 1.0), Vec3f::default(), Vec3f::default()).y;
            assert!((rain.transmittance_toward(d) - through).abs() < 1.0e-6, "{through} through the veil, {} toward the key", rain.transmittance_toward(d));
        }
        assert!(rain.transmittance_toward(shaft) < (-(rain.fog_depth(shaft) + rain.rain_depth(shaft))).exp() * 0.95);
    }

    /// Plan hdri-6 §5b: the veil without the shafts is the veil wherever no shaft hangs (below the horizon, high up, under
    /// fog alone), and only the shafts differ.
    #[test]
    fn the_veil_without_virga_is_the_veil_where_no_shaft_hangs() {
        let (sun_light, dome) = (vec3f(3.0, 2.8, 2.5), vec3f(0.3, 0.35, 0.5));
        let c = vec3f(0.7, 0.5, 0.3);
        let rain = weather("rain");
        for d in [dir_from_az_el(30.0, -5.0), dir_from_az_el(30.0, 40.0)] {
            assert_eq!(rain.veil_without_virga(d, c, sun_light, dome), rain.veil(d, c, sun_light, dome), "{d:?}");
        }
        let fog = weather("fog");
        for az in 0..36 { let d = dir_from_az_el(az as f32 * 10.0, 8.0); assert_eq!(fog.veil_without_virga(d, c, sun_light, dome), fog.veil(d, c, sun_light, dome)); }
        let differ = (0..360).any(|az| { let d = dir_from_az_el(az as f32, 8.0); rain.virga(d) > 0.05 && rain.veil_without_virga(d, c, sun_light, dome) != rain.veil(d, c, sun_light, dome) });
        assert!(differ, "the premise: a shaft hangs at 8 degrees and only the veil with it darkens there");
    }

    /// Plan hdri-6 R4: a light seen through the rain and the fog keeps exp(-(1 - LIGHT_FORWARD) tau) of its light, tau
    /// the slabs' depth over the path `veil_within` takes (here from their own constants over 2 km at 1 degree, and the
    /// whole path at INFINITY): more than a surface's exp(-tau), never more than F of what it lost (what it keeps over
    /// exp(-tau) is light scattered forward, not made). A weather that veils nothing passes it whole.
    #[test]
    fn a_light_keeps_its_forward_scattered_light() {
        let (sun_light, dome) = (vec3f(3.0, 2.8, 2.5), vec3f(0.3, 0.35, 0.5));
        for kind in ["rain", "storm", "fog", "snow"] {
            let w = weather(kind);
            for (el, far) in [(1.0f32, 2000.0f32), (1.0, f32::INFINITY), (8.0, 500.0), (-2.0, 1000.0), (30.0, f32::INFINITY)] {
                let d = dir_from_az_el(30.0, el);
                let tau = w.rain_depth_within(d, far) + w.fog_depth_within(d, far);
                let t = (w.veil_within(d, Vec3f::all(1.0), sun_light, dome, far) - w.veil_within(d, Vec3f::default(), sun_light, dome, far)).x;
                let l = w.light_through(d, far);
                assert!((l - (-(1.0 - LIGHT_FORWARD) * tau).exp()).abs() <= 1e-6, "{kind} at {el} deg, {far} m: {l}, tau {tau}");
                assert!(l >= t && l - t <= LIGHT_FORWARD * (1.0 - t) + 1e-6, "{kind} at {el} deg, {far} m: the light keeps {l}, a surface {t}");
            }
        }
        let rain = weather("rain");
        let d = dir_from_az_el(30.0, 1.0);
        let t2k = (-(rain.effects.rain * RAIN_ZENITH / rain.rain_height * 2000.0 + thickened(rain.effects.fog) * FOG_ZENITH / FOG_HEIGHT_M * 2000.0)).exp();
        assert!((rain.light_through(d, 2000.0) - t2k.powf(1.0 - LIGHT_FORWARD)).abs() <= 1e-5, "the rain kind over 2 km");
        let mut clear = weather("rain");
        (clear.effects.rain, clear.effects.fog) = (0.0, 0.0);
        assert_eq!(clear.light_through(d, 2000.0), 1.0, "nothing veils");
    }

    /// Plan hdri-6 R1: the veil over what stands `far_m` along `d` is the shaft-free veil with each slab's path capped at
    /// `far_m`: its transmittance the rain's and the fog's depth over that path from their own constants, its in-scatter
    /// the same colours. At or beyond the path it is `veil_without_virga`, bit for bit.
    #[test]
    fn a_veil_within_a_distance_takes_the_slab_path_to_it() {
        let (sun_light, dome) = (vec3f(3.0, 2.8, 2.5), vec3f(0.3, 0.35, 0.5));
        let rain = weather("rain");
        let d = dir_from_az_el(30.0, 1.0);
        let far = 2000.0f32;
        // the premise: both slabs' paths at 1 degree run past 2 km
        let (fog_path, rain_path) = (slab_path(d.y, FOG_HEIGHT_M, FOG_RANGE_M), slab_path(d.y, rain.rain_height, RAIN_RANGE_M));
        assert!(fog_path > far && rain_path > far, "{fog_path} {rain_path}");
        let (t_rain, t_fog) = ((-(rain.effects.rain * RAIN_ZENITH / rain.rain_height * far)).exp(), (-(thickened(rain.effects.fog) * FOG_ZENITH / FOG_HEIGHT_M * far)).exp());
        let within = |c: Vec3f| rain.veil_within(d, c, sun_light, dome, far);
        let zero = within(Vec3f::default());
        for c in [vec3f(1.0, 1.0, 1.0), vec3f(5.0, 0.5, 0.1)] {
            let slope = within(c) - zero;
            let want = c * (t_rain * t_fog);
            assert!((slope - want).length() <= 1e-5 * want.length(), "{c:?}: {slope:?} passes, the slabs' depth over 2 km {want:?}");
        }
        // the in-scatter: the rain's grey haze, then the fog's own light, over their capped paths
        let grey = luminance(dome);
        let sky = dome.mix(vec3f(grey, grey, grey), 0.5 + 0.5 * rain.coverage);
        let even = FOG_DIFFUSE * rain.sun_dir.y.max(0.0) / std::f32::consts::PI;
        let fog_light = sky + sun_light * (rain.fog_glow * (even + hg_phase(d.dot(rain.sun_dir), FOG_G)));
        let want = Vec3f::all(grey * RAIN_ALBEDO * (1.0 - t_rain)) * t_fog + fog_light * (1.0 - t_fog);
        assert!((zero - want).length() <= 1e-5 * want.length(), "the in-scatter {zero:?}, the veil's colours over 2 km {want:?}");
        // far beyond today's path today's veil, and so at the path itself: the cap hands the same float back
        let c = vec3f(0.7, 0.5, 0.3);
        for path in [fog_path, rain_path] {
            for far in [path, path * 2.0, f32::INFINITY, f32::NAN] {
                assert_eq!(capped(path, far).to_bits(), path.to_bits(), "{path} capped at {far}");
            }
            assert_eq!(capped(path, far), far);
        }
        assert!(capped(f32::NAN, f32::INFINITY).is_nan(), "a NaN path stays one, as before the cap");
        for d in [d, dir_from_az_el(200.0, 8.0), dir_from_az_el(30.0, -0.5), dir_from_az_el(30.0, -5.0), dir_from_az_el(30.0, 40.0)] {
            let path = slab_path(d.y, FOG_HEIGHT_M, FOG_RANGE_M).max(slab_path(d.y, rain.rain_height, RAIN_RANGE_M));
            for far in [path, 1.0e6, f32::INFINITY] {
                assert_eq!(rain.veil_within(d, c, sun_light, dome, far), rain.veil_without_virga(d, c, sun_light, dome), "{d:?} at {far} m");
            }
        }
        for kind in ["fog", "storm", "snow"] {
            let w = weather(kind);
            assert_eq!(w.veil_within(d, c, sun_light, dome, 1.0e6), w.veil_without_virga(d, c, sun_light, dome), "{kind}");
        }
        // nearer, a thinner veil, and nothing at all at the eye
        assert!(within(c).x > rain.veil_without_virga(d, c, sun_light, dome).x);
        assert_eq!(rain.veil_within(d, c, sun_light, dome, 0.0), c);
        // still affine in c (`skyline::over_veiled` relies on it)
        let (x, y, a, b) = (vec3f(2.0, 0.3, 0.1), vec3f(0.1, 4.0, 1.0), 0.7, -0.4);
        let (lhs, rhs) = (within(x * a + y * b), within(x) * a + within(y) * b - zero * (a + b - 1.0));
        assert!((lhs - rhs).length() <= 1e-5 * (1.0 + lhs.length()), "{lhs:?} vs {rhs:?}");
    }
}

#[cfg(test)]
mod env_tests {
    use super::*;
    use crate::{az_el_from_dir, vec, Env, HdriParams, KeyTerm, Sampling, WEATHER_KIND_NAMES};

    fn sky_params(kind: Option<&str>) -> HdriParams {
        let mut p = HdriParams::default();
        p.sky.sun.mode = "manual".to_string();
        p.sky.sun.elevation_deg = 40.0;
        p.sky.sun.azimuth_deg = 180.0;
        // (a storm with the Lightning tick, so it has its bolt: Storm brings none of its own)
        if let Some(kind) = kind {
            p.sky.weather = Some(WeatherParams { kind: kind.to_string(), lightning: kind == "storm", ..WeatherParams::default() });
        }
        p
    }

    #[test]
    fn clear_weather_bakes_the_plain_sky_bit_for_bit() {
        assert_eq!(Env::new(&sky_params(Some("clear"))).bake(32), Env::new(&sky_params(None)).bake(32));
    }

    #[test]
    fn a_kind_closes_the_sky_without_rewriting_the_params() {
        let clear = Env::new(&sky_params(None));
        let rain = Env::new(&sky_params(Some("rain")));
        // The kind raised the cover as if the user had: the disc is hidden and the key is gone under it.
        let at_sun = dir_from_az_el(180.0, 40.0);
        assert!(luminance(rain.radiance(at_sun)) < 1.0e-3 * luminance(clear.radiance(at_sun)));
        let key = rain.sun().expect("the sun is still the key, only dimmed");
        assert!(luminance(key.radiance) < 0.05 * luminance(clear.sun().unwrap().radiance));
        // The stored params are the user's: the coverage slider still reads 0.
        assert_eq!(rain.params().sky.clouds.coverage, 0.0);
        assert_eq!(rain.params().sky.atmosphere.haze, clear.params().sky.atmosphere.haze);
        // Fog dims the key too, through the veil.
        let foggy = Env::new(&sky_params(Some("fog"))).sun().expect("still the key");
        assert!(luminance(foggy.radiance) < 0.5 * luminance(clear.sun().unwrap().radiance));
    }

    #[test]
    fn a_storm_is_darker_than_rain_and_brightest_at_its_bolt() {
        let rain = Env::new(&sky_params(Some("rain")));
        let p = sky_params(Some("storm"));
        let storm = Env::new(&p);
        let up = vec3f(0.0, 1.0, 0.0);
        assert!(luminance(storm.radiance(up)) < luminance(rain.radiance(up)));
        // The bolt and its flash are the brightest thing in a storm map.
        let bolt_azimuth = Weather::new(&p.sky, dir_from_az_el(180.0, 40.0)).unwrap().bolt.as_ref().unwrap().azimuth.to_degrees();
        let map = storm.bake(64);
        let (azimuth, elevation) = az_el_from_dir(vec(map.brightest_direction()));
        let apart = ((azimuth - bolt_azimuth + 540.0).rem_euclid(360.0) - 180.0).abs();
        assert!(apart < 30.0 && elevation > -2.0 && elevation < 50.0, "brightest at ({azimuth}, {elevation}), the bolt at {bolt_azimuth}");
        // The same settings bake the same storm.
        assert_eq!(map, Env::new(&p).bake(64));
    }

    #[test]
    fn snow_lies_bright_and_wet_ground_changes_only_the_ground() {
        let down = dir_from_az_el(90.0, -30.0);
        let overcast = Env::new(&sky_params(Some("overcast")));
        let snow = Env::new(&sky_params(Some("snow")));
        assert!(luminance(snow.radiance(down)) > 2.0 * luminance(overcast.radiance(down)));
        // Wet ground on a clear day: the sky is untouched, the ground is not.
        let dry = Env::new(&sky_params(None));
        let mut soaked = sky_params(Some("clear"));
        soaked.sky.weather.as_mut().unwrap().wet_ground = 1.0;
        let wet = Env::new(&soaked);
        for &(az, el) in &[(0.0f32, 5.0f32), (180.0, 40.0), (270.0, 80.0)] {
            let d = dir_from_az_el(az, el);
            assert_eq!(wet.radiance(d), dry.radiance(d), "({az}, {el})");
        }
        let straight_down = vec3f(0.0, -1.0, 0.0);
        assert!(luminance(wet.radiance(straight_down)) < luminance(dry.radiance(straight_down)), "wet ground is darker head-on");
        let grazing = dir_from_az_el(0.0, -2.0);
        assert_ne!(wet.radiance(grazing), dry.radiance(grazing), "and mirrors the sky at a grazing angle");
    }

    #[test]
    fn every_kind_bakes_a_finite_map() {
        for kind in WEATHER_KIND_NAMES.iter().copied() {
            let map = Env::new(&sky_params(Some(kind))).bake(32);
            assert!(map.data.iter().all(|t| t.iter().all(|v| v.is_finite() && *v >= 0.0)), "{kind}");
        }
    }

    #[test]
    fn the_veil_has_no_seam_at_the_horizon() {
        // Half a degree above and below the horizon the atmosphere draws the
        // same distant haze, so the weather must veil both alike: no bright
        // strip under the horizon. Storm is left out: its bolt's foot stands
        // on the horizon.
        for kind in ["overcast", "fog", "rain", "snow"] {
            let env = Env::new(&sky_params(Some(kind)));
            let mean = |el: f32| (0..36).map(|i| luminance(env.radiance(dir_from_az_el(i as f32 * 10.0 + 3.0, el)))).sum::<f32>() / 36.0;
            let (above, below) = (mean(0.5), mean(-0.5));
            assert!((below / above - 1.0).abs() < 0.25, "{kind}: {above} above the horizon, {below} below it");
        }
    }

    /// Under a closed deck the veil is grey: the fog's light is greyed as the
    /// deck greys the dome's (B17's visual check: every horizon read sky blue
    /// under the fixed half greying, blue over red 1.47 to 1.63).
    #[test]
    fn the_veil_under_a_closed_deck_is_grey() {
        for kind in ["overcast", "fog", "rain", "storm", "snow"] {
            let env = Env::new(&sky_params(Some(kind)));
            for az in [30.0f32, 120.0, 300.0] {
                let c = env.radiance(dir_from_az_el(az, 1.0));
                assert!(c.z < 1.15 * c.x, "{kind} at the horizon, azimuth {az}: {c:?}");
            }
        }
    }

    /// `dome_light`, which lights the veil (B17's fix round), is the dry
    /// sky's mean over the upper hemisphere as the map draws it: on a fair
    /// sky the open dome's mean, as the brief's veil had it, and under a deck
    /// the deck's light, measured here on a finer grid of the dry sky than
    /// the map's own. (What the veil makes of it is pinned by
    /// `the_rain_haze_is_lit_by_the_dome_through_its_transmittance`.)
    #[test]
    fn dome_light_is_the_dry_skys_mean_over_the_upper_hemisphere() {
        let hazy = Env::new(&sky_params(Some("hazy")));
        let (dome, open) = (luminance(hazy.dome), luminance(hazy.cloud_ambient));
        assert!((dome / open - 1.0).abs() < 0.02, "a fair sky's dome is the open dome: {dome} vs {open}");
        for kind in ["overcast", "fog", "rain", "storm", "snow"] {
            let env = Env::new(&sky_params(Some(kind)));
            let atmo = env.atmo.as_ref().unwrap();
            let (rows, columns) = (24, 96);
            let mut sum = Vec3f::default();
            for j in 0..rows {
                let elevation = ((j as f32 + 0.5) / rows as f32).asin().to_degrees();
                for i in 0..columns {
                    sum += env.sky_layers(dir_from_az_el((i as f32 + 0.25) * 360.0 / columns as f32, elevation), atmo, Some(KeyTerm::Sun), Sampling::default());
                }
            }
            let fine = luminance(sum * (1.0 / (rows * columns) as f32));
            let dome = luminance(env.dome);
            assert!((dome / fine - 1.0).abs() < 0.05, "{kind}: the veil's dome {dome}, the dry sky's mean {fine}");
        }
    }

    /// M2: the rain's haze is lit by the dome as the map draws it, through
    /// its own transmittance: along any direction the rain leaves T of what
    /// is behind it and adds 1 - T of a grey of the dome's luminance times
    /// the rain's albedo (falling snow is whiter); the shafts and the fog act
    /// on that. Pinned at the zenith and 30 degrees up for rain, storm and
    /// snow: a haze lit 1.48 times too bright passed every other test while
    /// the zeniths rose 9 to 17 % (the review's mutation).
    #[test]
    fn the_rain_haze_is_lit_by_the_dome_through_its_transmittance() {
        for kind in ["rain", "storm", "snow"] {
            let p = sky_params(Some(kind));
            let env = Env::new(&p);
            let atmo = env.atmo.as_ref().unwrap();
            let weather = env.weather.as_ref().unwrap();
            // The fog over the haze on its own: the same weather, its rain taken out once it is built.
            let mut fog = Weather::new(&p.sky, atmo.sun_dir()).unwrap();
            fog.effects.rain = 0.0;
            let albedo = if kind == "snow" { SNOWFALL_ALBEDO } else { RAIN_ALBEDO };
            let haze = albedo * luminance(env.dome);
            for el in [90.0f32, 30.0] {
                let d = dir_from_az_el(17.0, el);
                let through = (-weather.rain_depth(d)).exp();
                let dry = env.sky_layers(d, atmo, None, Sampling::default());
                let rained = (dry * through + vec3f(haze, haze, haze) * (1.0 - through)) * (1.0 - weather.virga(d));
                let want = fog.veil(d, rained, env.weather_sun, env.dome) + weather.lightning(d, 0.0);
                let got = env.radiance(d);
                assert!((got - want).length() <= 1.0e-4 * want.length(), "{kind} at {el} degrees: {got:?} vs {want:?}");
                assert!(through < 0.9, "{kind} at {el} degrees: the rain hazes the sky ({through})");
            }
        }
    }

    /// D7 (L:259): fog on a fair day takes the sun's light out of its beam
    /// and spreads it round the sky, no more: it made light (the map's mean
    /// rose up to 2.2 times; a 70 degree sun under fog 0.7 put 1.21 E on a
    /// level surface against 0.94 E on a clear day, the review's figures).
    /// The map's mean does not rise with fog, at any sun and any amount, and
    /// the fog's glow puts on a level surface no more than the light the fog
    /// took out of the beam's share of it (within the bake's sampling, 2 %).
    /// The disc is hidden in the bake and its light added as the map shows
    /// it, through the veil: a 64 wide bake's refinement cannot hold a 0.53
    /// degree disc (its sub-samples lie 0.7 degrees apart), and it would then
    /// count the fog's glow but not the sun the glow came from.
    #[test]
    fn fog_on_a_fair_day_does_not_brighten_the_map() {
        for elevation in [5.0f32, 15.0, 40.0, 70.0] {
            let light = |fog: f32, glow: bool| {
                let mut p = sky_params(None);
                p.sky.sun.elevation_deg = elevation;
                p.sky.sun_disc.visible = false;
                if fog > 0.0 {
                    p.sky.weather = Some(WeatherParams { fog, ..WeatherParams::default() });
                }
                let mut env = Env::new(&p);
                if !glow {
                    env.weather.as_mut().unwrap().fog_glow = 0.0;
                }
                let map = env.bake(64);
                let atmo = env.atmo.as_ref().unwrap();
                // (the beam arrives from where the sun is seen, lifted by the refraction)
                let sun = atmo.disc_dir();
                let e = luminance(atmo.sun_irradiance());
                let weather = env.weather.as_ref();
                let disc = e * weather.map_or(1.0, |weather| weather.transmittance_toward(sun));
                let mean = crate::image::mean_luminance(&map) + disc / (4.0 * std::f32::consts::PI);
                let level = crate::composite::irradiance_above(&map, 0.0);
                // What the fog took out of the beam's light on a level surface.
                let lost = e * sun.y * weather.map_or(0.0, |weather| 1.0 - (-weather.fog_depth(sun)).exp());
                (mean, level, lost)
            };
            let (mean, _, _) = light(0.0, true);
            for fog in [0.08f32, 0.3, 0.7, 1.0] {
                let (foggy, level, lost) = light(fog, true);
                // Within 2 %: the fog is lit by the open dome's mean radiance,
                // which on a calibrated clear day (a bright horizon) is a little
                // above the light a level layer of fog receives (E / pi), and as
                // bright as the sunlit ground it veils: 1.5 % over at a 40 degree
                // sun and fog 1. The glow itself stays tied to the beam below.
                assert!(foggy <= 1.02 * mean, "sun at {elevation}, fog {fog}: the map's mean {foggy} against {mean} on a clear day");
                let (_, glowless, _) = light(fog, false);
                let glow = level - glowless;
                assert!(glow <= 1.02 * lost, "sun at {elevation}, fog {fog}: the glow puts {glow} on a level surface, the beam lost {lost} there");
            }
        }
    }

    /// D7 (L:261): under a closed deck the ground is lit by the light the
    /// deck passes down, the dome the map draws (`dome_light`), not by the
    /// clear sky's sun: it read about 0.8 of its sky under overcast and 9
    /// times it under snow (0.46 against 0.05). A Lambert ground of albedo a
    /// under a dome of mean radiance L reads about a x L. Whatever closes the
    /// deck: a kind, or the shipped Overcast preset's own coverage with no
    /// weather at all (its ground read 0.282 under a dome of 0.45).
    #[test]
    fn the_ground_under_a_closed_deck_is_lit_by_the_deck() {
        let mut decks: Vec<(&str, HdriParams)> = ["overcast", "snow"].iter().map(|kind| (*kind, sky_params(Some(kind)))).collect();
        decks.push(("the Overcast preset", crate::presets::preset("Overcast").unwrap()));
        for (name, p) in decks {
            let env = Env::new(&p);
            let albedo = env.weather.as_ref().map_or(p.sky.atmosphere.ground_color, |weather| weather.ground_color());
            let albedo = luminance(vec(albedo));
            let ground = luminance(env.radiance(vec3f(0.0, -1.0, 0.0)));
            let dome = luminance(env.dome_light().mean);
            let lit = albedo * dome;
            assert!(ground > 0.7 * lit && ground < 1.3 * lit, "{name}: the ground {ground} under a dome of {dome} (albedo {albedo})");
        }
    }

    /// D7 (L:261), the review's Important 1: the ground is lit by the deck
    /// with or without a weather block. It was so only where a Weather was
    /// built, so a deck closed by the Clouds coverage, or by the volume under
    /// Clear, kept the clear sky's sun-lit ground, and the first 0.01 of Fog
    /// then dropped it at once to the deck's light, about 5 times darker (the
    /// Overcast preset 10 degrees down: 0.462 with fog 0, 0.0836 with fog
    /// 0.01). Each deck with fog 0 against fog 0.01, 10 to 90 degrees down:
    /// the ground with fog 0.01 is the ground with fog 0 seen through that
    /// fog's veil: the few metres of fog down to the ground, whose own light
    /// brightens a ground as dark as the Overcast preset's by 1.4 % 10
    /// degrees down, and by no more than 2 % anywhere here.
    #[test]
    fn a_closed_deck_lights_the_ground_with_or_without_weather() {
        let mut coverage = sky_params(None);
        coverage.sky.clouds.coverage = 1.0;
        let mut volume = sky_params(Some("clear"));
        volume.sky.clouds.coverage = 1.0;
        volume.sky.volumetric = Some(crate::VolumetricParams::default());
        let decks = [("the Overcast preset", crate::presets::preset("Overcast").unwrap()), ("Clouds coverage 1", coverage), ("a closed volume under Clear", volume)];
        for (name, p) in decks {
            let fogged = |fog: f32| {
                let mut p = p.clone();
                if fog > 0.0 {
                    p.sky.weather.get_or_insert_with(WeatherParams::default).fog = fog;
                }
                Env::new(&p)
            };
            let (dry, misty) = (fogged(0.0), fogged(0.01));
            let fog = misty.weather.as_ref().expect("fog 0.01 is a weather");
            for el in [-10.0f32, -30.0, -60.0, -90.0] {
                for az in [10.0f32, 100.0, 190.0, 280.0] {
                    let d = dir_from_az_el(az, el);
                    let (a, b) = (dry.radiance(d), misty.radiance(d));
                    let veiled = fog.veil(d, a, misty.weather_sun, misty.dome);
                    let (a, b, veiled) = (luminance(a), luminance(b), luminance(veiled));
                    assert!(
                        (b / veiled - 1.0).abs() < 1.0e-4 && (b / a - 1.0).abs() < 0.02,
                        "{name} at ({az}, {el}): the ground {a} with fog 0 is {veiled} through fog 0.01, which draws {b}"
                    );
                }
            }
        }
    }

    /// D7 (L:246): the wet ground mirrors the bolt as it mirrors the sky. Rain
    /// with the Lightning tick against the same rain without it: under the
    /// mirror image of the channel the ground gains far more than beside it,
    /// where only the flash's broad glow can differ.
    #[test]
    fn the_wet_ground_mirrors_the_bolt() {
        let mut p = sky_params(Some("rain"));
        let plain = Env::new(&p);
        p.sky.weather.as_mut().unwrap().lightning = true;
        let lit = Env::new(&p);
        let bolt = lit.weather.as_ref().unwrap().bolt.as_ref().unwrap();
        // A point of the main channel half way down (its pieces come first), and its mirror image in the ground.
        let a = bolt.details[0].segments[1 << (BOLT_LEVELS - 1)].a;
        let on = dir_from_az_el((bolt.azimuth + a[0] / a[1].cos()).to_degrees(), a[1].to_degrees());
        let mirror = |d: Vec3f| vec3f(d.x, -d.y, d.z);
        let gain = |d: Vec3f| luminance(lit.radiance(mirror(d))) - luminance(plain.radiance(mirror(d)));
        let beside = crate::rotate_y(on, 5.0);
        assert!(gain(on) > 10.0 * gain(beside).abs().max(1.0e-6), "the mirror gains {} under the channel, {} beside it", gain(on), gain(beside));
    }

    /// Kind fog: the horizon is the fog's own light all round, no darker than
    /// the sky overhead, where the deck still shows through the thinner fog
    /// (B17's fix round: lit by the clear dome under a deck 45 % brighter than
    /// that, the horizon was the darkest band of the sky, sRGB 141 against
    /// 160 at the zenith).
    #[test]
    fn fog_lies_white_on_the_horizon() {
        let env = Env::new(&sky_params(Some("fog")));
        let ring = |el: f32| (0..36).map(|i| luminance(env.radiance(dir_from_az_el(i as f32 * 10.0 + 3.0, el)))).sum::<f32>() / 36.0;
        let (horizon, overhead) = (ring(1.0), ring(80.0));
        assert!(horizon > 0.98 * overhead, "{horizon} at the horizon, {overhead} overhead");
    }

    /// Fog 1 hides everything but its own light, its glow and the ground at
    /// the feet: wet ground no longer shows 3 degrees down (38 m off), which
    /// it brightens by about a quarter under the kind's own fog, and on a fair
    /// sky the sun's key is gone into it.
    #[test]
    fn fog_one_hides_the_distance_and_the_key() {
        let foggy = |kind: Option<&str>, fog: f32, wet: f32| {
            let mut p = sky_params(kind);
            let w = p.sky.weather.get_or_insert_with(WeatherParams::default);
            w.fog = fog;
            w.wet_ground = wet;
            Env::new(&p)
        };
        let ring = |env: &Env, el: f32| (0..36).map(|i| luminance(env.radiance(dir_from_az_el(i as f32 * 10.0 + 3.0, el)))).sum::<f32>() / 36.0;
        let change = |fog: f32| ring(&foggy(Some("fog"), fog, 1.0), -3.0) / ring(&foggy(Some("fog"), fog, 0.0), -3.0) - 1.0;
        let (kind, dense) = (change(0.0), change(1.0));
        assert!(kind.abs() > 0.05, "the kind's own fog shows the puddles: {kind}");
        assert!(dense.abs() < 0.01, "fog 1 hides them: {dense}");
        let clear = luminance(Env::new(&sky_params(None)).sun().unwrap().radiance);
        let key = foggy(Some("clear"), 1.0, 0.0).sun().map_or(0.0, |sun| luminance(sun.radiance));
        assert!(key < 1.0e-3 * clear, "{key} against {clear} on a clear day");
    }

    /// The virga shows in the map: the shafts darken the rain haze in front of
    /// the distance too, not only the distance behind it, which the haze hides
    /// (B17's visual check: 2 to 5 % along the ring when they stood behind it).
    #[test]
    fn rain_hangs_visible_shafts_under_the_deck() {
        let env = Env::new(&sky_params(Some("rain")));
        let ring: Vec<f32> = (0..360).map(|az| luminance(env.radiance(dir_from_az_el(az as f32, 15.0)))).collect();
        let lo = ring.iter().cloned().fold(f32::MAX, f32::min);
        let hi = ring.iter().cloned().fold(0.0, f32::max);
        assert!(hi > 1.08 * lo, "shafts and gaps 15 degrees up: {lo}..{hi}");
    }

    /// The wet ground mirrors the sky as the weather shows it, through the
    /// rain and the fog, so the ground a few degrees down is no brighter than
    /// the sky a few degrees up. (A mirror of the dry sky behind the veil
    /// reads 0.27 at -5 degrees under a storm, against 0.22 at +5.)
    #[test]
    fn the_wet_ground_mirrors_no_more_than_the_veiled_sky() {
        for kind in ["rain", "storm"] {
            let env = Env::new(&sky_params(Some(kind)));
            let mean = |el: f32| (0..36).map(|i| luminance(env.radiance(dir_from_az_el(i as f32 * 10.0 + 3.0, el)))).sum::<f32>() / 36.0;
            for el in [5.0f32, 10.0] {
                let (above, below) = (mean(el), mean(-el));
                assert!(below < above, "{kind} at {el} degrees: {above} above the horizon, {below} below it");
            }
        }
    }

    /// Plan 2's N3 under weather: the engine's lighting copy is the map
    /// without exactly the sun's disc (a whole bake through the lookup without
    /// the key), and the wet ground's reflection of the sun stays in it: that
    /// is light from below, which the directional light does not carry.
    #[test]
    fn a_wet_skys_lighting_copy_keeps_the_suns_reflection() {
        let mut p = sky_params(Some("clear"));
        p.sky.weather.as_mut().unwrap().wet_ground = 1.0;
        // A 2 degree disc: at 64 wide the refinement's 8 x 8 sub-samples lie
        // 0.7 degrees apart, and the real 0.53 degree disc at (180, 40) falls
        // between them, so neither the map nor the copy would show it (nor
        // its reflection).
        p.sky.sun_disc.size_deg = 2.0;
        let env = Env::new(&p);
        let serial = |n: usize, f: &(dyn Fn(usize) + Sync)| (0..n).for_each(f);
        let map = env.bake(64);
        let keyless = env.bake_keyless_par(&map, serial).expect("the sun is the key");
        assert!(Some(&keyless) == env.bake_without_key(64).as_ref(), "a whole bake through the lookup without the key");
        let sun = dir_from_az_el(180.0, 40.0);
        let mirrored = vec3f(sun.x, -sun.y, sun.z);
        assert!(keyless.sample(crate::arr(sun))[0] < map.sample(crate::arr(sun))[0], "the disc left the copy");
        assert_eq!(keyless.sample(crate::arr(mirrored)), map.sample(crate::arr(mirrored)), "its reflection in the wet ground stayed");
    }

    /// Design §2.5, §2.6 and §3.4 over a cloud stack.
    /// - The rain falls from the lowest listed Nimbostratus whatever the Clouds Cover, the layer's own Cover and its
    ///   eye, so none of them moves the rain haze.
    /// - The clouds keep all their light: Brightness carries a layer's darkness.
    /// - The virga hangs by the drawn share of its band: none at Cover 0, under a closed deck as the older Rain hangs
    ///   it.
    /// - A bolt's flash is the cloud round its channel's top: none at Cover 0.
    #[test]
    fn the_rain_does_not_move_with_cover() {
        use crate::{CloudGenus, CloudLayerParams, CloudStackParams};
        // Rain under one Nimbostratus based at 1500 m.
        let stack_map = |master: f32, cover: f32, enabled: bool| {
            let mut p = sky_params(Some("rain"));
            let mut ns = CloudLayerParams::new(CloudGenus::Nimbostratus, &[], p.seed);
            ns.nimbostratus.as_mut().expect("a new layer has its type's block").base_m = 1500.0;
            ns.cover = Some(cover);
            ns.enabled = enabled;
            p.sky.cloud_stack = Some(CloudStackParams { cover: master, layers: vec![ns], ..CloudStackParams::default() });
            p
        };
        // Above the virga's band: the rain haze alone.
        let up = dir_from_az_el(30.0, 50.0);
        let reference = Env::new(&stack_map(1.0, 1.0, true));
        let w = reference.weather.as_ref().expect("rain is a weather");
        assert_eq!(w.rain_height, 1500.0);
        assert_eq!(w.cloud_gain(), 1.0, "Brightness carries a layer's darkness: nothing darkens it twice");
        let haze = w.transmittance_toward(up);
        for (master, cover, enabled) in [(0.0f32, 1.0f32, true), (1.0e-4, 1.0, true), (0.3, 1.0, true), (1.0, 0.0, true), (1.0, 0.5, true), (1.0, 1.0, false)] {
            let env = Env::new(&stack_map(master, cover, enabled));
            let w = env.weather.as_ref().expect("the rain stays at any cover");
            let what = format!("Clouds Cover {master}, layer Cover {cover}, shown {enabled}");
            assert_eq!(w.rain_height, 1500.0, "{what}");
            assert_eq!(w.transmittance_toward(up).to_bits(), haze.to_bits(), "{what}");
        }
        // The virga 8 degrees up all round. The older Rain has it under its closed deck. Where nothing is built
        // there is none; otherwise it follows the share of the band the Nimbostratus draws.
        let virga = |env: &Env| (0..64).map(|i| env.weather.as_ref().unwrap().virga(dir_from_az_el(i as f32 * 5.625, 8.0))).sum::<f32>();
        let older = virga(&Env::new(&sky_params(Some("rain"))));
        assert!(older > 0.0, "the premise: the older Rain hangs virga there");
        assert_eq!(virga(&Env::new(&stack_map(0.0, 1.0, true))), 0.0, "Cover 0");
        assert_eq!(virga(&Env::new(&stack_map(1.0, 1.0, false))), 0.0, "the layer hidden");
        let (half, closed) = (virga(&Env::new(&stack_map(1.0, 0.5, true))), virga(&Env::new(&stack_map(1.0, 1.0, true))));
        assert!(half < closed && closed > 0.9 * older && closed <= older * (1.0 + 1.0e-6), "half {half}, closed {closed}, the older Rain {older}");
        // A bolt's flash: none at Cover 0, whole under the closed deck, for the weather's own bolt and a lone
        // lightning layer alike.
        let flash = |master: f32| {
            let mut p = stack_map(master, 1.0, true);
            p.sky.weather.as_mut().unwrap().lightning = true;
            Env::new(&p).weather.as_ref().unwrap().bolt.as_ref().expect("the Lightning tick's bolt").flash
        };
        assert_eq!((flash(0.0), flash(1.0)), (0.0, 1.0));
        let lone = |master: f32| {
            let mut p = stack_map(master, 1.0, true);
            p.sky.weather = None;
            p.lights = vec![LightParams::new_lightning(7)];
            Env::new(&p).lone_bolts.as_ref().expect("a lightning layer and no weather").0[0].flash
        };
        assert_eq!((lone(0.0), lone(1.0)), (0.0, 1.0));
        // The older form keeps its flash whole.
        let mut stormy = sky_params(Some("rain"));
        stormy.sky.weather.as_mut().unwrap().lightning = true;
        assert_eq!(Env::new(&stormy).weather.as_ref().unwrap().bolt.as_ref().unwrap().flash, 1.0);
    }
}
