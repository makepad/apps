//! Parameters of the procedural HDRI generator.
//!
//! One serialisable struct is the in-app state, the preset file format and
//! the AI tool format at once. Every field has a documented range, and
//! [`HdriParams::clamp`] enforces the ranges and reports what it changed, so
//! a hand-edited file or an AI patch can never feed NaN or an unknown choice
//! into the model.
//!
//! micro-serde rules this file follows:
//! - There is no default attribute: a missing field fails to load unless its
//!   type is `Option<..>`. Every field added after phase 1a is therefore an
//!   `Option`, so files saved by 1a keep loading.
//! - Rust enums serialise as `{"Variant":[]}`, which is awkward to write by
//!   hand or from a model, so choices are lowercase strings with typed
//!   accessors (`HdriParams::mode`, `LightParams::shape`, ...).
//! - NaN and infinity serialise as `null` and then fail to load: clamp
//!   before saving.
//! - No `pub(crate)` on these structs or their fields; it breaks the derive.

use makepad_draw::makepad_micro_serde::*;
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, OnceLock};

/// Most layers a map holds, lights and shadow casters together (16 in phase
/// 1b; 256 since the car rooms, which stand as many lights as a room wants).
/// clamp() cuts a longer list at its end. What each light costs a bake grows
/// with the list (its lookup per texel where its cone holds, its share of
/// the room's pieces, which ROOM_PIECES bounds in all, and the floor's
/// mirror, which `room::MIRROR_LAYERS_MAX` bounds).
pub const LIGHT_LIMIT: usize = 256;
/// The name `LightParams::default()` gives a light, and the one an app shows
/// for a light whose name is empty.
pub const DEFAULT_LIGHT_NAME: &str = "Light";
/// The name a shadow caster gets where none is given (`LightParams::new_caster`,
/// a caster a patch adds: `merge_json`), and the one an app shows for a caster
/// whose name is empty.
pub const DEFAULT_CASTER_NAME: &str = "Caster";
/// The name a lightning layer gets where none is given (`LightParams::new_lightning`, a patch's), and the one an app
/// shows for one whose name is empty.
pub const DEFAULT_LIGHTNING_NAME: &str = "Lightning";
/// The params format this build reads and writes; clamp() pins `version` to it.
pub const PARAMS_VERSION: u32 = 1;
/// Accepted values of `HdriParams::mode`; the first is where unknown strings fall back to.
pub const MODE_NAMES: &[&str] = &["sky", "studio"];
/// Accepted values of `SunParams::mode`; the first is the fallback.
pub const SUN_MODE_NAMES: &[&str] = &["time", "manual"];
/// `AtmosphereParams::aerosol`: the haze's kind (atmosphere.rs, `Aerosol`). Continental is the calibrated default.
pub const AEROSOL_NAMES: &[&str] = &["continental", "maritime", "urban", "desert"];
/// What clamp() keeps of `AtmosphereParams::haze_top_m`, in metres: a shallow morning layer to a desert
/// afternoon's. The panel's slider and the assistant's schema read it from here (D17).
pub const HAZE_TOP_RANGE_M: (f32, f32) = (300.0, 3000.0);
/// The layer's top when the panel turns it on, and where clamp() puts a NaN one: a fair afternoon's over land.
pub const HAZE_TOP_DEFAULT_M: f32 = 1500.0;
/// `AtmosphereParams::viewer_height_m`: the viewer's height over the ground, metres: a person on a plain to an
/// airliner's cruise and above it.
pub const VIEWER_HEIGHT_RANGE: (f32, f32) = (1.0, 20_000.0);
/// `AtmosphereParams::multiple_scattering`: the multiple scattering's light from none of it to four times the calibrated
/// air's.
pub const MULTIPLE_SCATTERING_RANGE: (f32, f32) = (0.0, 4.0);
/// `AtmosphereParams::haze_multiple_scattering`: the low haze's light scattered more than once, as an isotropic share
/// of its single scattering of the sun's light, from none to four times the share of one even scattering.
pub const HAZE_MULTIPLE_SCATTERING_RANGE: (f32, f32) = (0.0, 4.0);
/// The viewer's height the clear sky was calibrated at (atmosphere.rs, VIEWER_HEIGHT): what None stands for, and
/// where clamp() puts a NaN height.
pub const VIEWER_HEIGHT_DEFAULT: f32 = 200.0;
/// Accepted values of `LightParams::shape`; the first is the fallback. Phase 1b
/// added polygon, stroke and scrim, which the shape core draws (hdri/shape.rs).
/// Plan P2 added pattern, an SVG pattern of tubes and panels on a 3D face (pattern.rs).
pub const LIGHT_SHAPE_NAMES: &[&str] = &["rect", "disc", "ring", "polygon", "stroke", "scrim", "paint", "pattern"];
/// Accepted values of `PatternParams::source`; the first is the fallback:
/// the generators (each writes the SVG it draws, pattern.rs), then "svg", the
/// document's own SVG text (`PatternParams::svg`).
pub const PATTERN_SOURCE_NAMES: &[&str] = &["hexagons", "bars", "chevrons", "triangles", "frames", "lines", "svg"];
/// Accepted values of `LightParams::blend`; the first is the fallback.
pub const BLEND_NAMES: &[&str] = &["add", "multiply"];
/// Accepted values of `LightParams::kind`; the first is the fallback (redesign §5):
/// a light, or a shadow caster (a pattern layer that darkens what is drawn
/// before it and adds no light).
pub const LIGHT_KIND_NAMES: &[&str] = &["light", "caster", "lightning"];
/// `RoomParams::cove_walls`: which walls a cyc cove rounds into the floor.
/// "back" is the wall at azimuth 0, the one a backdrop hangs on.
pub const COVE_WALL_NAMES: &[&str] = &["none", "back", "all"];
/// `RoomParams::open_walls`: which walls stand open to the environment
/// outside. "back" is the wall at azimuth 0 (north), "front" the one behind
/// the camera (south), "ends" both of them, "east" and "west" the walls at
/// azimuth 90 and 270, "sides" both of those, "all" every wall.
pub const OPEN_WALL_NAMES: &[&str] = &["none", "back", "front", "ends", "east", "west", "sides", "all"];
/// `RoadParams::lanes`: the fewest and the most lanes a room's road has.
pub const ROAD_LANES_RANGE: (u32, u32) = (1, 8);
/// `ModifierParams::kind`: what a light's face looks like (modifier.rs). A
/// window is a template (a gobo filled with sky), no pattern of its own.
pub const MODIFIER_KIND_NAMES: &[&str] = &[
    "none", "softbox", "strip", "octabox", "umbrella", "silver_umbrella", "beauty_dish", "ring_light", "fresnel", "bulb", "led_panel", "gradient", "street_lamp", "window", "reflector", "fluorescent", "candle",
];
/// Accepted values of `WeatherParams::kind`; the first is the fallback. The
/// kinds follow apps/weather's SkyKind classes (clear, overcast, rain, snow,
/// fog, thunder as "storm"), plus "hazy".
pub const WEATHER_KIND_NAMES: &[&str] = &["clear", "hazy", "overcast", "fog", "rain", "storm", "snow"];
/// Accepted values of `GoboParams::kind`; the first is the fallback.
pub const GOBO_KIND_NAMES: &[&str] = &["window", "blinds", "leaves", "fern", "grid", "image"];

/// Accepted values of `LightImageParams::fit`; the first is the fallback.
pub const IMAGE_FIT_NAMES: &[&str] = &["stretch", "fit", "fill"];
/// Longest image key kept, in characters: a path, with room to spare. A
/// light's picture (`LightImageParams::key`), a gobo's (`GoboParams::image`)
/// and the base image (`BaseImageParams::key`).
const IMAGE_KEY_LIMIT: usize = 1024;

/// Longest light name kept, in characters; a list row has no room for more.
const LIGHT_NAME_LIMIT: usize = 64;

/// The colour temperatures a light takes, kelvin: its `kelvin` and a stroke's
/// `end_kelvin`, the range `studio::kelvin_to_rgb`'s fit of the blackbody
/// colours holds over. clamp() holds both to it, and the colour and the CRI
/// readout both read the light as clamp() holds it (`LightParams::clamped`),
/// so they read one Kelvin for any settings (L:104).
pub const KELVIN_RANGE: (f32, f32) = (1000.0, 20_000.0);
/// A light's Kelvin by default, and where clamp() puts a NaN one.
pub const KELVIN_DEFAULT: f32 = 6500.0;
/// Most points a polygon's outline or a stroke keeps; clamp() drops the rest,
/// and the point editor adds no more.
pub const POINT_LIMIT: usize = 64;
/// Most width multipliers a stroke's profile keeps; clamp() drops the rest.
pub const PROFILE_LIMIT: usize = 32;
/// What clamp() keeps of `CasterParams::strength` (1 blocks fully). The panel's
/// slider and the assistant's schema read the caster ranges from here (D17).
pub const CASTER_STRENGTH_RANGE: (f32, f32) = (0.0, 1.0);
/// What clamp() keeps of `CasterParams::softness`.
pub const CASTER_SOFTNESS_RANGE: (f32, f32) = (0.0, 1.0);
/// What clamp() keeps of `CasterParams::bloom_threshold_ev`: EV of the map's
/// own radiance, as the map shows it (the sun's disc is about 2^18).
pub const CASTER_BLOOM_THRESHOLD_EV_RANGE: (f32, f32) = (-10.0, 20.0);
/// What clamp() keeps of `CasterParams::bloom_strength` (0 is bloom off).
pub const CASTER_BLOOM_STRENGTH_RANGE: (f32, f32) = (0.0, 1.0);
/// What clamp() keeps of `CasterParams::bloom_length_deg`, in degrees.
pub const CASTER_BLOOM_LENGTH_RANGE: (f32, f32) = (0.0, 45.0);
/// What clamp() keeps of `MilkyWayParams::strength` (1: the real sky's band). The inspector's sliders and the
/// assistant's schema read the night's ranges from here (D17).
pub const MILKY_WAY_STRENGTH_RANGE: (f32, f32) = (0.0, 4.0);
/// What clamp() keeps of `MilkyWayParams::tilt_deg`, degrees.
pub const MILKY_WAY_TILT_RANGE: (f32, f32) = (-90.0, 90.0);
/// What clamp() keeps of `MilkyWayParams::core` (1 real).
pub const MILKY_WAY_CORE_RANGE: (f32, f32) = (0.0, 4.0);
/// What clamp() keeps of `MilkyWayParams::dust` (1 real).
pub const MILKY_WAY_DUST_RANGE: (f32, f32) = (0.0, 2.0);
/// What clamp() keeps of `NebulaParams::amount`.
pub const NEBULA_AMOUNT_RANGE: (f32, f32) = (0.0, 1.0);
/// What clamp() keeps of `NebulaParams::size` (x).
pub const NEBULA_SIZE_RANGE: (f32, f32) = (0.25, 4.0);
/// What clamp() keeps of `NebulaParams::brightness` (x).
pub const NEBULA_BRIGHTNESS_RANGE: (f32, f32) = (0.0, 10.0);
/// What clamp() keeps of `NebulaParams::realism`.
pub const NEBULA_REALISM_RANGE: (f32, f32) = (0.0, 1.0);
/// What clamp() keeps of `AuroraParams::strength` (the green line's brightest column / 50 kR: IBC I to IV).
pub const AURORA_STRENGTH_RANGE: (f32, f32) = (0.02, 20.0);
/// What clamp() keeps of each line of `AuroraParams::mix`.
pub const AURORA_MIX_RANGE: (f32, f32) = (0.0, 2.0);
/// What clamp() keeps of `AuroraParams::height_deg`, degrees.
pub const AURORA_HEIGHT_RANGE: (f32, f32) = (1.0, 75.0);
/// What clamp() keeps of `AuroraParams::width_deg`, degrees.
pub const AURORA_WIDTH_RANGE: (f32, f32) = (10.0, 180.0);
/// What clamp() keeps of `AuroraParams::folds`.
pub const AURORA_FOLDS_RANGE: (f32, f32) = (0.0, 1.0);
/// What clamp() keeps of `AuroraParams::rays`.
pub const AURORA_RAYS_RANGE: (f32, f32) = (0.0, 1.0);
/// What clamp() keeps of `LightPollutionParams::strength` (hundreds of thousands of people: 1 is a town of 100 000,
/// 0.01 a village of 1000; the On box turns it off).
pub const LIGHT_POLLUTION_STRENGTH_RANGE: (f32, f32) = (0.01, 100.0);
/// What clamp() keeps of `LightPollutionParams::distance_km`.
pub const LIGHT_POLLUTION_DISTANCE_RANGE: (f32, f32) = (1.0, 300.0);
/// What clamp() keeps of `LightPollutionParams::lamps` (0 sodium .. 1 white LED).
pub const LIGHT_POLLUTION_LAMPS_RANGE: (f32, f32) = (0.0, 1.0);
/// What clamp() keeps of `LightPollutionParams::radius_km`, and the radius a first edit starts from.
pub const LIGHT_POLLUTION_RADIUS_RANGE: (f32, f32) = (0.5, 50.0);
pub const LIGHT_POLLUTION_RADIUS_DEFAULT_KM: f32 = 3.0;
/// What clamp() keeps of `LightPollutionParams::led_kelvin` (the white LED's colour temperature), and a new block's.
pub const LIGHT_POLLUTION_LED_KELVIN_RANGE: (f32, f32) = (2200.0, 6500.0);
pub const LIGHT_POLLUTION_LED_KELVIN_DEFAULT: f32 = 3500.0;
/// A new town's white share of its light (`LightPollutionParams::lamps`): a 2020s city's, see `Default`.
pub const LIGHT_POLLUTION_LAMPS_DEFAULT: f32 = 0.9;
/// Accepted values of `AuroraParams::color`; the first is the fallback.
pub const AURORA_COLOR_NAMES: &[&str] = &["classic", "magenta tops", "storm", "custom"];
/// The colour presets' line amounts (green 557.7 nm, red 630.0 nm, nitrogen: 427.8 nm plus the first positive
/// bands), each x 50 kR on the brightest lines of sight at Strength 1: classic, magenta tops, storm (plan hdri-7 §4,
/// refs §5.1; Task 4 pins their colours by height). Classic's red and nitrogen are small enough that its lower edge
/// and body are green and teal, with at most a trace of violet at the top (with 0.06 and 0.2 its nitrogen fringe at
/// 103.75 km and its red top at 186 to 189 km outshone the green; with the first positive bands' 600 nm group in the
/// nitrogen, 0.1 outshone it at 103.75 km). Magenta tops' red, 0.25, is 11 kR face-on at the default Strength 3,
/// about 3.2 G0 over 210 km with the bands' blue (refs: 10 to 15 kR, 2.4 to 3.6 G0): faint beside the green, as the
/// owner's photographs show it. Task L1 (owner: "usually we mostly see the cyan part"): classic's red 0.005, a trace
/// over its fading cyan top, so no purple strip shows where the green and the bands' blue end.
pub const AURORA_PRESET_MIX: [[f32; 3]; 3] = [[1.0, 0.005, 0.05], [1.0, 0.25, 0.2], [2.0, 0.4, 2.0]];

/// clamp()'s rule for one number: NaN is `fallback`, anything else
/// (infinities too) is held into `lo..=hi`.
fn hold(value: f32, (lo, hi): (f32, f32), fallback: f32) -> f32 {
    if value.is_nan() {
        fallback
    } else {
        value.clamp(lo, hi)
    }
}

/// `clamped()` on every settings block that has a range: the sky's sun,
/// atmosphere, sun disc, deck, night, volume and weather, the studio's
/// backdrop, a base image, and each light with its polygon, stroke, scrim,
/// picture, gobo, aim, wear and caster block. A block's ranges, its defaults and its rule
/// for NaN are written once, in its `clamp_fields` (D17): no layer holds a
/// field on its own. Each layer's reader takes its block through
/// `clamped()`: the atmosphere, the sun's direction, the deck, the night,
/// the volume, the weather, the base image, the studio's backdrop, and a
/// light once where its drawing is built (`Studio`'s prepared light,
/// `LightFx::new`, `ShapedLight::new`), its colour and its CRI readout
/// (`light_color`, `light_white`, `cri::light_spectrum`), its picture, gobo,
/// aim and wear (`LightImage::new`, `Gobo::new`, `Aim::new`,
/// `Imperfections::new`). What they hand a held
/// light or number to reads it as it is (`studio::held_light_color`, the
/// shape helpers `half_extents`, `unit_to_dir`, `dir_to_unit`, `stroke_box`,
/// `light_fx::face_axes`, which the panel calls with its held lights).
/// `Env` clamps its copy of the settings first, so in a map the copy is the
/// block as it was; the panel, the assistant and a host that call a reader
/// directly get clamp()'s reading too. What keeps a guard of its own is a
/// function handed a number rather than a block (`kelvin_to_rgb`,
/// `tint_rgb`, `planck`, `led`, `gobo::penumbra`, `Foliage::leaves`,
/// `StrokeParams::around`, the edge softness `Aim::new` and the latitude and
/// solar hour `NightSky::new` are given, sky.rs's `noaa_solar_position`): it
/// holds its own domain, whoever calls it.
macro_rules! clamped_copy {
    ($($block:ty),* $(,)?) => {
        $(impl $block {
            /// A copy of the block as clamp() leaves it (`clamped_copy!`).
            pub fn clamped(&self) -> $block {
                let mut held = self.clone();
                held.clamp_fields("", &mut Fixes::default());
                held
            }
        })*
    };
}

// The cloud layers' data model (design §1.1) lives in its own file, a child of this module, so it shares clamp's
// `Fixes`, `is_choice`, `join_path`, `LIGHT_NAME_LIMIT` and `clamped_copy!`.
#[path = "cloud_params.rs"]
mod cloud_params;
pub use cloud_params::*;
// A candle light's block (modifier kind "candle"), a child for the same reason.
#[path = "candle_params.rs"]
mod candle_params;
pub use candle_params::*;

clamped_copy!(
    SunParams,
    AtmosphereParams,
    SunDiscParams,
    CloudParams,
    NightParams,
    MilkyWayParams,
    NebulaParams,
    AuroraParams,
    VolumetricParams,
    WeatherParams,
    StudioParams,
    RoomParams,
    RoomWindow,
    RoadParams,
    ModifierParams,
    SpaceParams,
    PatternParams,
    GlowParams,
    LightParams,
    PolygonParams,
    StrokeParams,
    ScrimParams,
    LightImageParams,
    GoboParams,
    AimParams,
    ImperfectionParams,
    CasterParams,
    BaseImageParams,
    SkylineParams,
    FloorParams,
    StadiumParams,
    BuildingsParams,
);

/// Everything that defines one environment map.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct HdriParams {
    /// Always PARAMS_VERSION (1).
    pub version: u32,
    /// "sky" | "studio": the base layer under the lights.
    pub mode: String,
    /// -10..=10. Scales the whole map by 2^intensity_ev.
    pub intensity_ev: f32,
    /// -180..=180, wrapped. Turns the content about +Y, positive
    /// counter-clockwise seen from above (the sign of `EnvMap::procedural`
    /// and the engine's `Ibl.rotation_deg`): content at azimuth a appears at
    /// a - rotation_deg, so +90 moves a light at north (-Z) to west (-X).
    pub rotation_deg: f32,
    /// Seed of every procedural layer (clouds, stars).
    pub seed: u32,
    pub sky: SkyParams,
    pub studio: StudioParams,
    /// At most LIGHT_LIMIT, lights and shadow casters (`LightParams::kind`)
    /// together. An overlay over the base layer in both modes, evaluated in
    /// list order: a later entry draws over the earlier ones.
    pub lights: Vec<LightParams>,
    /// A loaded equirect as the base under the lights (1b): the whole base, or
    /// only its part below the horizon with the generated sky above. None = off.
    pub base_image: Option<BaseImageParams>,
    /// The night skyline as a layer of the sky (`hdri/skyline.rs`): a city
    /// strip the app renders and hands over in `ImageSet::skyline`, laid over
    /// the base under the lights. None = no skyline (presets from before it).
    pub skyline: Option<SkylineParams>,
    /// The floor (plan hdri-8, `hdri/floor.rs`): the lower hemisphere in Sky
    /// mode as a ground of one kind. None (presets and files from before it),
    /// or a block that is off, draws the atmosphere's flat ground as before.
    pub floor: Option<FloorParams>,
    /// The football stadium round the viewer (plan hdri-stadium stage 3, `hdri/stadium.rs`): its stands with their
    /// seats and crowd, the roofs with their steel and lamps, the fascia and facade, and its floodlights' light. Sky
    /// mode only. None (presets and files from before it), or a block that is off, has no stadium: every map is then
    /// drawn as before, bit for bit.
    pub stadium: Option<StadiumParams>,
    /// The near buildings round the viewer (plan hdri-buildings, `hdri/buildings`): lots across the streets from
    /// the viewer's own building out to where the skyline's lots begin. None (presets and files from before it):
    /// nothing.
    pub buildings: Option<BuildingsParams>,
    /// The white the camera is balanced at, kelvin (KELVIN_RANGE): the whole map as a camera balanced there sees it
    /// (`Env::white`), so a light of that colour temperature reads white and the sky and the sun, the display's own
    /// white, read bluer below it (the night hangar balanced at its high-bays' 5700 K). None: the display's white. A
    /// kelvin is on the Planckian locus, a little under the display's D65, so even 6500 (the clamp's fallback for a
    /// value that is no number) is about 5 % greener than None.
    pub white_balance_k: Option<f32>,
}

/// The stadium's settings (plan hdri-stadium section 6). Every field after `on` is an Option, so a file written
/// before a field existed reads back as it was, and SerJson writes no key for None.
#[derive(Clone, Debug, Default, PartialEq, SerJson, DeJson)]
pub struct StadiumParams {
    pub on: bool,
    /// The stadium's own seed (STADIUM_SEED_RANGE): the seats' wear, the crowd, the fittings' spread. None: 7.
    pub seed: Option<u32>,
    /// The share of the seats taken, 0..1 (0: empty stands). People come in groups with gaps between, the home end
    /// fullest; raising it only adds people, each the same person. None: 0.8.
    pub occupancy: Option<f32>,
    /// The stands' roofs (`STADIUM_ROOF_NAMES`): the top of a hangar swept along each stand; those and the hangar's
    /// arched roof over the whole bowl, its skylights lighting the pitch by day and the floodlights hung under it at
    /// night ("arched"); or none. None: hangar.
    pub roof: Option<String>,
    /// The floodlights (`STADIUM_FLOODS_NAMES`): four corner masts, a row along each roof's front edge, or off.
    /// None: corner masts.
    pub floods: Option<String>,
    /// How lit the floodlights, the lamps under the roofs and the boards are, 0..1. None: 1.
    pub lit: Option<f32>,
    /// The home side's colours (its main and its second) and the away side's, linear RGB 0..1 each. None: a dark
    /// blue and yellow at home, a red and white away.
    pub home_colour: Option<[f32; 3]>,
    pub home_second: Option<[f32; 3]>,
    pub away_colour: Option<[f32; 3]>,
    pub away_second: Option<[f32; 3]>,
    /// The damp night air the floodlights light, 0..1 (0: clear air; 0.5 Mezokovesd's light mist, its extinction
    /// 2.2 per kilometre; 1 twice that): the banks' halos and the glow over the bowl, the far stands veiled. After
    /// dusk only (by day the atmosphere's own haze is the air). None: 0.5.
    pub mist: Option<f32>,
}

/// The stadium: `seed`.
pub const STADIUM_SEED_RANGE: (u32, u32) = (0, 9999);
/// The stadium: `occupancy`, `lit` and `mist`.
pub const STADIUM_SHARE_RANGE: (f32, f32) = (0.0, 1.0);
/// The stadium: `roof`.
pub const STADIUM_ROOF_NAMES: &[&str] = &["hangar", "none", "arched"];
/// The stadium: `floods`.
pub const STADIUM_FLOODS_NAMES: &[&str] = &["corner_masts", "roof_edge", "off"];

impl StadiumParams {
    pub fn seed(&self) -> u32 {
        self.seed.unwrap_or(7)
    }
    pub fn occupancy(&self) -> f32 {
        self.occupancy.unwrap_or(0.8)
    }
    /// Whether the stands have their roofs.
    pub fn roofed(&self) -> bool {
        self.roof.as_deref().is_none_or(|r| is_choice(r, "hangar") || is_choice(r, "arched"))
    }
    /// Whether the hangar's arched roof spans the whole bowl (over the stands' own roofs).
    pub fn arched(&self) -> bool {
        self.roof.as_deref().is_some_and(|r| is_choice(r, "arched"))
    }
    /// The floodlights' layout's name.
    pub fn floods(&self) -> &str {
        self.floods.as_deref().unwrap_or("corner_masts")
    }
    pub fn lit(&self) -> f32 {
        self.lit.unwrap_or(1.0)
    }
    pub fn mist(&self) -> f32 {
        self.mist.unwrap_or(0.5)
    }
    pub fn home(&self) -> [[f32; 3]; 2] {
        [self.home_colour.unwrap_or([0.025, 0.05, 0.24]), self.home_second.unwrap_or([0.50, 0.36, 0.03])]
    }
    pub fn away(&self) -> [[f32; 3]; 2] {
        [self.away_colour.unwrap_or([0.38, 0.03, 0.028]), self.away_second.unwrap_or([0.66, 0.65, 0.62])]
    }

    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        if let Some(seed) = self.seed.as_mut() {
            if *seed > STADIUM_SEED_RANGE.1 {
                *seed = STADIUM_SEED_RANGE.1;
                f.push(prefix, "seed");
            }
        }
        if let Some(o) = self.occupancy.as_mut() {
            f.range(prefix, "occupancy", o, STADIUM_SHARE_RANGE.0, STADIUM_SHARE_RANGE.1, 0.8);
        }
        if let Some(r) = self.roof.as_mut() {
            f.choice(prefix, "roof", r, STADIUM_ROOF_NAMES);
        }
        if let Some(r) = self.floods.as_mut() {
            f.choice(prefix, "floods", r, STADIUM_FLOODS_NAMES);
        }
        if let Some(l) = self.lit.as_mut() {
            f.range(prefix, "lit", l, STADIUM_SHARE_RANGE.0, STADIUM_SHARE_RANGE.1, 1.0);
        }
        if let Some(m) = self.mist.as_mut() {
            f.range(prefix, "mist", m, STADIUM_SHARE_RANGE.0, STADIUM_SHARE_RANGE.1, 0.5);
        }
        for (name, c) in [("home_colour", &mut self.home_colour), ("home_second", &mut self.home_second), ("away_colour", &mut self.away_colour), ("away_second", &mut self.away_second)] {
            if let Some(c) = c.as_mut() {
                let held = c.map(|x| hold(x, STADIUM_SHARE_RANGE, 0.5));
                if c.iter().any(|x| x.is_nan()) || held != *c {
                    *c = held;
                    f.push(prefix, name);
                }
            }
        }
    }
}

/// The near buildings' settings (the owner's decision 11): the rest is drawn from the seed.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct BuildingsParams {
    /// Whether the kit is drawn: read by its caller (who builds `buildings::Buildings` only when on), not by the kit.
    pub on: bool,
    pub seed: u32,
    /// 0..1: the share of lots built (0.85 by default; the rest open plots, yards and squares). The lots opposite
    /// the viewer (across an office's street and plazas, round a roof) are built at any density, 0 included.
    pub density: f32,
    /// BUILDINGS_HEIGHT_RANGE: the storeys of a mid-rise block, which the towers toward downtown scale with.
    pub height: f32,
    /// One of BUILDINGS_DISTRICT_NAMES: the lots' uses and the mix of types (mixed, the default and the fallback:
    /// shops under homes, homes, offices; old town: brick and stone of 4-8 storeys, mostly homes; downtown: glass
    /// and frame towers, mostly offices; business: offices, a hotel now and then, homes rare: an office's caller sets
    /// it, a roof's follows its own scene).
    pub district: String,
    /// BUILDINGS_STREET_RANGE: metres from building line to building line (pavements and road).
    pub street_width_m: f32,
    /// 0..1: streaks from roofs and sills, grime low on walls, worn streets.
    pub wear: f32,
    /// 0..1: the share of rooms whose lamps are on: office floors (lit by day too) and homes (a few by day).
    pub lit_windows: f32,
    /// Round a roof the eye stands on: its building stands alone over the district (a car park over a low town, a
    /// lone tower), the rest of its block left open (car parks and gardens at its foot) and the lots round it at the
    /// district's own heights; else (None, false) it stands in a city block, its neighbours against its walls at
    /// about its height.
    pub stands_alone: Option<bool>,
}

pub const BUILDINGS_DISTRICT_NAMES: &[&str] = &["mixed", "old_town", "downtown", "business"];
pub const BUILDINGS_HEIGHT_RANGE: (f32, f32) = (2.0, 30.0);
pub const BUILDINGS_STREET_RANGE: (f32, f32) = (12.0, 50.0);

impl Default for BuildingsParams {
    fn default() -> Self {
        BuildingsParams { on: true, seed: 1, density: 0.85, height: 7.0, district: "mixed".to_string(), street_width_m: 22.0, wear: 0.35, lit_windows: 0.25, stands_alone: None }
    }
}

impl BuildingsParams {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = BuildingsParams::default();
        f.range(prefix, "density", &mut self.density, 0.0, 1.0, d.density);
        f.range(prefix, "height", &mut self.height, BUILDINGS_HEIGHT_RANGE.0, BUILDINGS_HEIGHT_RANGE.1, d.height);
        f.choice(prefix, "district", &mut self.district, BUILDINGS_DISTRICT_NAMES);
        f.range(prefix, "street_width_m", &mut self.street_width_m, BUILDINGS_STREET_RANGE.0, BUILDINGS_STREET_RANGE.1, d.street_width_m);
        f.range(prefix, "wear", &mut self.wear, 0.0, 1.0, d.wear);
        f.range(prefix, "lit_windows", &mut self.lit_windows, 0.0, 1.0, d.lit_windows);
    }
}

/// The skyline layer's settings. The engine reads `on` and `turn_deg`; the
/// app renders the strip from the rest (makepad-skyline), so the engine never
/// depends on the skyline's own crate.
#[derive(Clone, Debug, PartialEq, DeJson)]
pub struct SkylineParams {
    pub on: bool,
    pub seed: u32,
    /// Rotates the skyline round the viewer, degrees, -180..180.
    pub turn_deg: f32,
    /// Share of the city's lights kept on by day, 0..1.
    pub lights_by_day: f32,
    /// The skyline's own settings by their Rust keys (makepad_skyline::PARAMS[i].key),
    /// e.g. "ct_d" -> 0.6. Missing keys take the skyline's defaults; the app
    /// owns their ranges (the engine never reads them).
    pub settings: HashMap<String, f64>,
}

/// As the derive writes it, but `settings` in the order of its keys: a HashMap's own order differs from one map to
/// the next, and a built-in preset's card is cached under its JSON (City at dusk), so the same settings must save
/// as the same text every time.
impl SerJson for SkylineParams {
    fn ser_json(&self, d: usize, s: &mut SerJsonState) {
        s.st_pre();
        s.field(d + 1, "on");
        self.on.ser_json(d + 1, s);
        s.conl();
        s.field(d + 1, "seed");
        self.seed.ser_json(d + 1, s);
        s.conl();
        s.field(d + 1, "turn_deg");
        self.turn_deg.ser_json(d + 1, s);
        s.conl();
        s.field(d + 1, "lights_by_day");
        self.lights_by_day.ser_json(d + 1, s);
        s.conl();
        s.field(d + 1, "settings");
        s.st_pre();
        let mut keys: Vec<&String> = self.settings.keys().collect();
        keys.sort();
        for (i, key) in keys.iter().enumerate() {
            if i > 0 {
                s.conl();
            }
            s.field(d + 2, key);
            self.settings[*key].ser_json(d + 2, s);
        }
        if !keys.is_empty() {
            s.indent(d + 1);
        }
        s.out.push('}');
        s.st_post(d);
    }
}

/// A loaded equirect (a photographed panorama, a render) as the base layer
/// under the lights. `hdri/composite.rs` draws it.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct BaseImageParams {
    /// A key of the caller's `ImageSet`. "" or a key the set lacks: no base
    /// image. The model reads no files; the app's keys are the paths of the
    /// files the person picked. Up to 1024 characters.
    pub key: String,
    /// -180..=180, wrapped. Turns the image about +Y with the map rotation's
    /// sign: content at azimuth a shows at a - yaw_deg.
    pub yaw_deg: f32,
    /// -10..=10 stops on the image.
    pub ev: f32,
    /// Cut the image's own sun out of the map (its cone filled with the sky
    /// around it). `Env::sun` reports that sun either way.
    pub remove_sun: bool,
    /// Sky replacement: above the mask's line the mode's own base shows (the
    /// generated sky), below it the image, its exposure matched to the new sky.
    /// Off: the image is the whole base.
    pub replace_sky: bool,
    /// -45..=45 degrees of elevation: the mask's line.
    pub horizon_deg: f32,
    /// 0..=45 degrees: the width of the soft hand-over, centred on the line.
    pub feather_deg: f32,
    /// 0..=1: how much the image's own look decides what counts as sky above
    /// the line. 0: elevation only. 1: only bright, blue or neutral texels are
    /// replaced, so trees and roofs standing against the sky stay.
    pub sky_key: f32,
}

impl Default for BaseImageParams {
    fn default() -> Self {
        BaseImageParams {
            key: String::new(),
            yaw_deg: 0.0,
            ev: 0.0,
            remove_sun: false,
            replace_sky: false,
            horizon_deg: 0.0,
            feather_deg: 4.0,
            sky_key: 0.0,
        }
    }
}

impl BaseImageParams {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = BaseImageParams::default();
        if self.key.chars().count() > IMAGE_KEY_LIMIT {
            self.key = self.key.chars().take(IMAGE_KEY_LIMIT).collect();
            f.push(prefix, "key");
        }
        f.wrap180(prefix, "yaw_deg", &mut self.yaw_deg, d.yaw_deg);
        f.range(prefix, "ev", &mut self.ev, -10.0, 10.0, d.ev);
        f.range(prefix, "horizon_deg", &mut self.horizon_deg, -45.0, 45.0, d.horizon_deg);
        f.range(prefix, "feather_deg", &mut self.feather_deg, 0.0, 45.0, d.feather_deg);
        f.range(prefix, "sky_key", &mut self.sky_key, 0.0, 1.0, d.sky_key);
    }
}

/// The outdoor base layer.
#[derive(Clone, Debug, Default, PartialEq, SerJson, DeJson)]
pub struct SkyParams {
    pub sun: SunParams,
    pub atmosphere: AtmosphereParams,
    pub sun_disc: SunDiscParams,
    pub clouds: CloudParams,
    pub night: NightParams,
    /// Volumetric clouds (1b): Some marches a cloud volume that stands on the
    /// 2D deck's footprint; None keeps the flat 2D deck.
    pub volumetric: Option<VolumetricParams>,
    /// Weather (1b): a kind that presets the sky's own fields when the map is
    /// built, plus fog, rain, wet ground, snow and lightning. None = fair.
    pub weather: Option<WeatherParams>,
    /// The cloud layers (design §1.1). None: the older form (`clouds`, `volumetric` and the weather kind's cover
    /// floors), drawn by today's code in every host. Last in the struct, so a file saved without it is written as
    /// before and an older build skips it as a key it does not know.
    pub cloud_stack: Option<CloudStackParams>,
    /// The bodies in the sky (plan hdri-space): planets and stars drawn over the stars behind them, the planets lit by
    /// the sun as the one key; the first star is that sun. Drawn in ascending `order`, so the nearest is last. None or
    /// empty draws none (files from before it).
    pub bodies: Option<Vec<SkyBodyParams>>,
    /// Open space (plan hdri-space): no air (the haze, the air, the ozone and the stratosphere are taken as 0), no
    /// night lift, and the stars, the Milky Way and the nebulas drawn with the sun up at their own level; nothing is
    /// cut at the horizon unless a floor is on. None or false is the sky as before.
    pub open_space: Option<bool>,
}

/// Accepted values of `SkyBodyParams::kind`; the first is the fallback.
pub const SKY_BODY_KIND_NAMES: &[&str] = &["gas giant", "star", "rocky moon", "earthlike world", "black hole"];
/// Accepted values of `GasGiantParams::style`; the first is the fallback.
pub const GAS_GIANT_STYLE_NAMES: &[&str] = &["jupiter", "saturn", "ice"];
/// What clamp() keeps of `SkyBodyParams::size_deg` (degrees across); a star's is STAR_SIZE_RANGE.
pub const SKY_BODY_SIZE_RANGE: (f32, f32) = (0.5, 120.0);
/// What clamp() keeps of a star's `SkyBodyParams::size_deg`: the sun disc's own top, 20 degrees (a saved map's wider
/// disc is no longer found as its key when the map is loaded again).
pub const STAR_SIZE_RANGE: (f32, f32) = (0.5, 20.0);
/// What clamp() keeps of `StarParams::kelvin`, `StarParams::irradiance`, `StarParams::bloom`, `StarParams::spots` and
/// `StarParams::corona`.
pub const STAR_KELVIN_RANGE: (f32, f32) = (2000.0, 40000.0);
pub const STAR_IRRADIANCE_RANGE: (f32, f32) = (0.0, 200.0);
pub const STAR_BLOOM_RANGE: (f32, f32) = (0.0, 2.0);
pub const STAR_SPOTS_RANGE: (f32, f32) = (0.0, 2.0);
pub const STAR_CORONA_RANGE: (f32, f32) = (0.0, 1000.0);
/// What clamp() keeps of `RingParams::opacity` and `RingParams::scale`.
pub const RING_OPACITY_RANGE: (f32, f32) = (0.0, 2.0);
pub const RING_SCALE_RANGE: (f32, f32) = (0.92, 1.6);
/// What clamp() keeps of `SkyBodyParams::order`.
pub const SKY_BODY_ORDER_RANGE: (f32, f32) = (-1000.0, 1000.0);
/// What clamp() keeps of `GasGiantParams::bands` (x the style's own count).
pub const GAS_GIANT_BANDS_RANGE: (f32, f32) = (0.25, 3.0);
/// What clamp() keeps of `GasGiantParams::turbulence` and `GasGiantParams::storms`.
pub const GAS_GIANT_TURBULENCE_RANGE: (f32, f32) = (0.0, 2.0);
pub const GAS_GIANT_STORMS_RANGE: (f32, f32) = (0.0, 2.0);
/// What clamp() keeps of `SkyBodyParams::distance` (against the other bodies'; None is 1).
pub const SKY_BODY_DISTANCE_RANGE: (f32, f32) = (0.02, 50.0);
/// What clamp() keeps of `RockyMoonParams::maria`, `RockyMoonParams::craters`, `RockyMoonParams::rays` and
/// `RockyMoonParams::albedo`.
pub const ROCKY_MARIA_RANGE: (f32, f32) = (0.0, 2.0);
pub const ROCKY_CRATERS_RANGE: (f32, f32) = (0.0, 2.0);
pub const ROCKY_RAYS_RANGE: (f32, f32) = (0.0, 6.0);
pub const ROCKY_ALBEDO_RANGE: (f32, f32) = (0.03, 0.5);
/// What clamp() keeps of `WorldParams::land`, `WorldParams::clouds`, `WorldParams::air`, `WorldParams::wind` and
/// `WorldParams::ice`.
pub const WORLD_LAND_RANGE: (f32, f32) = (0.05, 0.9);
pub const WORLD_CLOUDS_RANGE: (f32, f32) = (0.0, 1.0);
pub const WORLD_AIR_RANGE: (f32, f32) = (0.0, 4.0);
pub const WORLD_WIND_RANGE: (f32, f32) = (1.0, 20.0);
pub const WORLD_ICE_RANGE: (f32, f32) = (0.0, 2.0);
/// What clamp() keeps of a black hole's `SkyBodyParams::size_deg` (its shadow's angular size across): up to 60 degrees,
/// a viewer some 4.6 Schwarzschild radii away.
pub const BLACK_HOLE_SIZE_RANGE: (f32, f32) = (0.5, 60.0);
/// What clamp() keeps of `BlackHoleParams::tilt_deg`, `kelvin`, `level_ev`, `inner` and `outer` (the radii in the hole's
/// Schwarzschild radii; `outer` is held at least BLACK_HOLE_DISK_LEAST past `inner`).
pub const BLACK_HOLE_TILT_RANGE: (f32, f32) = (0.0, 180.0);
pub const BLACK_HOLE_KELVIN_RANGE: (f32, f32) = (1500.0, 30000.0);
pub const BLACK_HOLE_LEVEL_RANGE: (f32, f32) = (-8.0, 8.0);
pub const BLACK_HOLE_INNER_RANGE: (f32, f32) = (3.0, 20.0);
pub const BLACK_HOLE_OUTER_RANGE: (f32, f32) = (6.0, 60.0);
pub const BLACK_HOLE_DISK_LEAST: f32 = 2.0;
/// What clamp() keeps of `StarGrainParams::density`.
pub const STAR_GRAIN_DENSITY_RANGE: (f32, f32) = (0.0, 1.0);
/// What clamp() keeps of `StarGrainParams::grain_ev` and `StarGrainParams::bright_ev` (stops over real starlight).
pub const STAR_GRAIN_EV_RANGE: (f32, f32) = (0.0, 30.0);

/// One body in the sky (`SkyParams::bodies`, hdri/bodies.rs): where it stands, how large it looks, how its pole and
/// face are turned, and its kind's own block.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct SkyBodyParams {
    /// One of SKY_BODY_KIND_NAMES.
    pub kind: String,
    /// Where its centre stands: degrees clockwise from north, wrapped to 0..360, and -90..=90 up.
    pub azimuth_deg: f32,
    pub elevation_deg: f32,
    /// Its equator's angular size across, SKY_BODY_SIZE_RANGE degrees.
    pub size_deg: f32,
    /// Where its north pole points (the spin axis): an azimuth wrapped to 0..360 and an elevation -90..=90. 90 up
    /// lays its bands level.
    pub pole_azimuth_deg: f32,
    pub pole_elevation_deg: f32,
    /// Turns its face about the pole, degrees, wrapped to 0..360.
    pub spin_deg: f32,
    /// Its face's layout (bands, eddies, storms). Not clamped.
    pub seed: u32,
    /// Draw order, SKY_BODY_ORDER_RANGE: a body of a higher order is nearer and draws over a lower one (ties keep the
    /// list's order). Where any body sets its `distance`, the distances order them first and this breaks their ties.
    pub order: f32,
    /// The gas giant's settings (kind "gas giant"); None is the default block.
    pub giant: Option<GasGiantParams>,
    /// The star's settings (kind "star"); None is the default block. The first star in the list is the scene's sun
    /// (its key light, in place of the sun disc); a later one is light in the map only.
    pub star: Option<StarParams>,
    /// The rocky moon's settings (kind "rocky moon"); None is the default block.
    pub rocky: Option<RockyMoonParams>,
    /// The earthlike world's settings (kind "earthlike world"); None is the default block.
    pub world: Option<WorldParams>,
    /// How far it stands from the viewer against the other bodies, SKY_BODY_DISTANCE_RANGE; None is 1. The shadows
    /// the bodies cast on the moons and worlds and the light they send each other follow it, and so, where any body
    /// sets it, does which draws over which (its size in the sky is `size_deg` whatever it is).
    pub distance: Option<f32>,
    /// The black hole's settings (kind "black hole"); None is the default block.
    pub hole: Option<BlackHoleParams>,
}

impl Default for SkyBodyParams {
    fn default() -> Self {
        SkyBodyParams {
            kind: SKY_BODY_KIND_NAMES[0].to_string(),
            azimuth_deg: 0.0,
            elevation_deg: 20.0,
            size_deg: 20.0,
            pole_azimuth_deg: 0.0,
            pole_elevation_deg: 90.0,
            spin_deg: 0.0,
            seed: 1,
            order: 0.0,
            giant: Some(GasGiantParams::default()),
            star: None,
            rocky: None,
            world: None,
            distance: None,
            hole: None,
        }
    }
}

/// A black hole (hdri/black_hole.rs): its shadow (`SkyBodyParams::size_deg` across, which sets how near it is), the
/// light of everything behind it bent round it, and a thin hot accretion disk.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct BlackHoleParams {
    /// Whether it has its disk.
    pub disk: bool,
    /// The disk's north from the look toward the viewer, BLACK_HOLE_TILT_RANGE degrees: 0 face-on, 90 edge-on (its north
    /// up the sky), past 90 seen from under its north face (the gas then turns the other way as seen).
    pub tilt_deg: f32,
    /// Turns the disk about the look, degrees, wrapped to 0..360.
    pub turn_deg: f32,
    /// Its gas's temperature where it is hottest, BLACK_HOLE_KELVIN_RANGE (its colour; the side coming toward the viewer
    /// is bluer and brighter, the receding side redder).
    pub kelvin: f32,
    /// Stops over its own level, BLACK_HOLE_LEVEL_RANGE.
    pub level_ev: f32,
    /// Its inner and outer radius in the hole's Schwarzschild radii, BLACK_HOLE_INNER_RANGE (3: the last stable orbit)
    /// and BLACK_HOLE_OUTER_RANGE.
    pub inner: f32,
    pub outer: f32,
}

impl Default for BlackHoleParams {
    fn default() -> Self {
        BlackHoleParams { disk: true, tilt_deg: 80.0, turn_deg: 0.0, kelvin: 2000.0, level_ev: 0.0, inner: 3.0, outer: 14.0 }
    }
}

/// A rocky airless moon's face (hdri/bodies.rs, moon_face.rs): the Moon's recipe on a seeded layout.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct RockyMoonParams {
    /// x the basins and maria (their number), ROCKY_MARIA_RANGE (0 none, 1 as many as the Moon's near side).
    pub maria: f32,
    /// x the crater field's density, ROCKY_CRATERS_RANGE (1 the Moon's highlands).
    pub craters: f32,
    /// How many young ray craters, ROCKY_RAYS_RANGE (rounded; the first as large as Tycho).
    pub rays: f32,
    /// The highlands' albedo, ROCKY_ALBEDO_RANGE (the Moon's 0.12; its maria about half).
    pub albedo: f32,
}

impl Default for RockyMoonParams {
    fn default() -> Self {
        RockyMoonParams { maria: 1.0, craters: 1.0, rays: 2.0, albedo: 0.12 }
    }
}

/// An earthlike world (hdri/bodies.rs, world_face.rs): continents, oceans, ice and weather under a thin blue air.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct WorldParams {
    /// The share of its surface that is dry land, WORLD_LAND_RANGE (Earth's 0.3).
    pub land: f32,
    /// How much of it the clouds cover, WORLD_CLOUDS_RANGE (Earth's about 0.5 as seen).
    pub clouds: f32,
    /// Its air's thickness against Earth's, WORLD_AIR_RANGE (2: twice Earth's, so the rim shows at a few degrees).
    pub air: f32,
    /// The wind over the sea (m/s), WORLD_WIND_RANGE: the sun's glint on it is wider the stronger it blows.
    pub wind: f32,
    /// x the ice caps' reach, WORLD_ICE_RANGE (0 none, 1 Earth's).
    pub ice: f32,
}

impl Default for WorldParams {
    fn default() -> Self {
        WorldParams { land: 0.3, clouds: 0.5, air: 2.0, wind: 7.0, ice: 1.0 }
    }
}

/// A banded gas giant's face (hdri/bodies.rs): a style's palette and flow, and how much of each.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct GasGiantParams {
    /// One of GAS_GIANT_STYLE_NAMES: its colours, band count, contrast, turbulence and flattening.
    pub style: String,
    /// x the style's band count, GAS_GIANT_BANDS_RANGE.
    pub bands: f32,
    /// x the style's eddies and curls, GAS_GIANT_TURBULENCE_RANGE (0 smooth bands).
    pub turbulence: f32,
    /// x the style's storms (their number and size), GAS_GIANT_STORMS_RANGE (0 none).
    pub storms: f32,
    /// Turns the palette's hue, degrees, wrapped to -180..=180.
    pub hue_deg: f32,
    /// A ring system in its equator's plane; None has none.
    pub rings: Option<RingParams>,
}

impl Default for GasGiantParams {
    fn default() -> Self {
        GasGiantParams { style: GAS_GIANT_STYLE_NAMES[0].to_string(), bands: 1.0, turbulence: 1.0, storms: 1.0, hue_deg: 0.0, rings: None }
    }
}

/// A gas giant's rings (hdri/bodies.rs): Saturn's rings as the template (the D, C, B, A, F and G rings, the Cassini
/// division, the Encke and Keeler gaps), their ringlets seeded by the body's seed.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct RingParams {
    /// x the template's optical depth, RING_OPACITY_RANGE (0 none, 1 Saturn's).
    pub opacity: f32,
    /// x the template's radii, RING_SCALE_RANGE (1: from 1.11 to 2.87 of the planet's radius).
    pub scale: f32,
}

impl Default for RingParams {
    fn default() -> Self {
        RingParams { opacity: 1.0, scale: 1.0 }
    }
}

/// A star seen from nearby (hdri/bodies.rs): its photosphere's temperature (its colour and how its limb darkens), the
/// light it gives, a little bloom round its disc, its spots and its corona.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct StarParams {
    /// The photosphere's temperature, STAR_KELVIN_RANGE (3000 a red dwarf, 5772 the Sun, 25000 a blue giant).
    pub kelvin: f32,
    /// What a surface facing it receives, per channel at the Sun's colour, STAR_IRRADIANCE_RANGE (20: the sun's
    /// light, at every size, so a bigger star is dimmer per area).
    pub irradiance: f32,
    /// x the soft small halo round its disc, STAR_BLOOM_RANGE.
    pub bloom: f32,
    /// x its spots (their number), STAR_SPOTS_RANGE (0 none). A hot star (over 10 000 K) has none.
    pub spots: f32,
    /// x its corona's real level, STAR_CORONA_RANGE: at 1 it shows only round a disc a body covers.
    pub corona: f32,
}

impl Default for StarParams {
    fn default() -> Self {
        StarParams { kelvin: 5772.0, irradiance: 20.0, bloom: 1.0, spots: 1.0, corona: 1.0 }
    }
}

/// The dense fine star grain of a deep sky (plan hdri-space): tens of thousands of faint sharp points under the night's
/// own stars, and the night's stars drawn sharper. Drawn where the stars draw. None or off draws nothing.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct StarGrainParams {
    pub on: bool,
    /// How many of the grain's cells hold a star, STAR_GRAIN_DENSITY_RANGE (1: about 180 000 over the sphere).
    pub density: f32,
    /// The grain's level (in open space the Milky Way's and the nebulas' too) and, in open space, the night's own
    /// stars', stops over real starlight (STAR_GRAIN_EV_RANGE): look levels set beside a space map at view EV 0, not
    /// physical ones (real stars are some 40 stops under the sun).
    pub grain_ev: f32,
    pub bright_ev: f32,
}

impl Default for StarGrainParams {
    fn default() -> Self {
        StarGrainParams { on: true, density: 1.0, grain_ev: 17.0, bright_ev: 21.0 }
    }
}

/// Accepted values of `SpaceCloudParams::kind`; the first is the fallback.
pub const SPACE_CLOUD_KIND_NAMES: &[&str] = &["whole sky", "emission", "reflection", "pillars"];
/// What clamp() keeps of `SpaceNebulaParams::palette`, `level_ev` and `galaxies`.
pub const SPACE_NEBULA_PALETTE_RANGE: (f32, f32) = (0.0, 1.0);
pub const SPACE_NEBULA_LEVEL_RANGE: (f32, f32) = (-8.0, 8.0);
pub const SPACE_NEBULA_GALAXIES_RANGE: (f32, f32) = (0.0, 400.0);
/// What clamp() keeps of `SpaceCloudParams::radius_deg`, `brightness`, `cover`, `dust`, `stars`, `swirl` and `glitter`.
pub const SPACE_CLOUD_RADIUS_RANGE: (f32, f32) = (2.0, 90.0);
pub const SPACE_CLOUD_BRIGHTNESS_RANGE: (f32, f32) = (0.0, 8.0);
pub const SPACE_CLOUD_SHARE_RANGE: (f32, f32) = (0.0, 1.0);
pub const SPACE_CLOUD_STARS_RANGE: (f32, f32) = (0.0, 40.0);
pub const SPACE_CLOUD_SWIRL_RANGE: (f32, f32) = (0.0, 3.0);

/// The deep sky of space (plan hdri-space, hdri/space_nebula.rs): clouds of glowing gas and dark dust seen from inside
/// or nearby, and galaxies, lit by their own stars (never the scene's sun), drawn where the stars draw, in open space
/// only (`SkyParams::open_space`; under air the block is kept but draws nothing). None or off draws nothing.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct SpaceNebulaParams {
    pub on: bool,
    /// Their colours, SPACE_NEBULA_PALETTE_RANGE: 0 natural (hydrogen red-pink, oxygen teal, reflection blue), 1 sci-fi
    /// (blue-violet gas, magenta cores, teal patches).
    pub palette: f32,
    /// Stops over their own level, SPACE_NEBULA_LEVEL_RANGE: at 0 the clouds light a surface 6 to 7 stops under the
    /// key.
    pub level_ev: f32,
    /// How many galaxies, SPACE_NEBULA_GALAXIES_RANGE: spirals at every slant, ellipticals and a few irregular ones,
    /// from a few arc minutes to a few degrees across.
    pub galaxies: f32,
    /// The galaxies' layout. Not clamped.
    pub seed: u32,
    /// The clouds, drawn over one another as they lie (a whole sky's far haze behind every cloud, its near dust in
    /// front).
    pub clouds: Vec<SpaceCloudParams>,
}

impl Default for SpaceNebulaParams {
    fn default() -> Self {
        SpaceNebulaParams { on: true, palette: 1.0, level_ev: 0.0, galaxies: 40.0, seed: 1, clouds: vec![SpaceCloudParams::default()] }
    }
}

/// One cloud of a space nebula (`SpaceNebulaParams::clouds`): its kind, where it stands, how large, and its kind's
/// knobs.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct SpaceCloudParams {
    /// One of SPACE_CLOUD_KIND_NAMES: "whole sky" (layered clouds over the whole sky: far haze, gas round hot stars,
    /// near dust), "emission" (a large cloud lit by its own hot star, with a dust lane across it), "reflection" (blue
    /// dust round a few bright stars) or "pillars" (a dust wall eroded into pillars pointing at a hot star).
    pub kind: String,
    /// Where its middle stands: degrees clockwise from north, wrapped to 0..360, and -90..=90 up (a whole sky: none).
    pub azimuth_deg: f32,
    pub elevation_deg: f32,
    /// Its radius, SPACE_CLOUD_RADIUS_RANGE degrees (a whole sky: the size of its clouds, 30 the default).
    pub radius_deg: f32,
    /// Turns it about its middle, degrees, wrapped to 0..360 (the pillars' up, the reflection's streaks).
    pub roll_deg: f32,
    /// Its shapes. Not clamped.
    pub seed: u32,
    /// x its light, SPACE_CLOUD_BRIGHTNESS_RANGE.
    pub brightness: f32,
    /// A whole sky's share of the sky its gas fills, SPACE_CLOUD_SHARE_RANGE.
    pub cover: f32,
    /// A whole sky's near dust, an emission cloud's lane, SPACE_CLOUD_SHARE_RANGE.
    pub dust: f32,
    /// A whole sky's hot stars, a reflection cloud's stars (1 to 8), the pillars (1 to 6), SPACE_CLOUD_STARS_RANGE.
    pub stars: f32,
    /// A whole sky's curl round its hot stars, radians, SPACE_CLOUD_SWIRL_RANGE.
    pub swirl: f32,
    /// A whole sky's grain in its glow (the light gathered into specks), SPACE_CLOUD_SHARE_RANGE.
    pub glitter: f32,
}

impl Default for SpaceCloudParams {
    fn default() -> Self {
        SpaceCloudParams {
            kind: SPACE_CLOUD_KIND_NAMES[0].to_string(),
            azimuth_deg: 0.0,
            elevation_deg: 0.0,
            radius_deg: 30.0,
            roll_deg: 0.0,
            seed: 1,
            brightness: 1.0,
            cover: 0.5,
            dust: 0.6,
            stars: 8.0,
            swirl: 0.0,
            glitter: 0.0,
        }
    }
}

impl SpaceNebulaParams {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = SpaceNebulaParams::default();
        f.range(prefix, "palette", &mut self.palette, SPACE_NEBULA_PALETTE_RANGE.0, SPACE_NEBULA_PALETTE_RANGE.1, d.palette);
        f.range(prefix, "level_ev", &mut self.level_ev, SPACE_NEBULA_LEVEL_RANGE.0, SPACE_NEBULA_LEVEL_RANGE.1, d.level_ev);
        f.range(prefix, "galaxies", &mut self.galaxies, SPACE_NEBULA_GALAXIES_RANGE.0, SPACE_NEBULA_GALAXIES_RANGE.1, d.galaxies);
        for (i, cloud) in self.clouds.iter_mut().enumerate() {
            cloud.clamp_fields(&format!("{}[{i}]", join_path(prefix, "clouds")), f);
        }
    }
}

impl SpaceCloudParams {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = SpaceCloudParams::default();
        f.choice(prefix, "kind", &mut self.kind, SPACE_CLOUD_KIND_NAMES);
        f.wrap360(prefix, "azimuth_deg", &mut self.azimuth_deg, d.azimuth_deg);
        f.range(prefix, "elevation_deg", &mut self.elevation_deg, -90.0, 90.0, d.elevation_deg);
        f.range(prefix, "radius_deg", &mut self.radius_deg, SPACE_CLOUD_RADIUS_RANGE.0, SPACE_CLOUD_RADIUS_RANGE.1, d.radius_deg);
        f.wrap360(prefix, "roll_deg", &mut self.roll_deg, d.roll_deg);
        f.range(prefix, "brightness", &mut self.brightness, SPACE_CLOUD_BRIGHTNESS_RANGE.0, SPACE_CLOUD_BRIGHTNESS_RANGE.1, d.brightness);
        f.range(prefix, "cover", &mut self.cover, SPACE_CLOUD_SHARE_RANGE.0, SPACE_CLOUD_SHARE_RANGE.1, d.cover);
        f.range(prefix, "dust", &mut self.dust, SPACE_CLOUD_SHARE_RANGE.0, SPACE_CLOUD_SHARE_RANGE.1, d.dust);
        f.range(prefix, "stars", &mut self.stars, SPACE_CLOUD_STARS_RANGE.0, SPACE_CLOUD_STARS_RANGE.1, d.stars);
        f.range(prefix, "swirl", &mut self.swirl, SPACE_CLOUD_SWIRL_RANGE.0, SPACE_CLOUD_SWIRL_RANGE.1, d.swirl);
        f.range(prefix, "glitter", &mut self.glitter, SPACE_CLOUD_SHARE_RANGE.0, SPACE_CLOUD_SHARE_RANGE.1, d.glitter);
    }
}

impl SkyBodyParams {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = SkyBodyParams::default();
        f.choice(prefix, "kind", &mut self.kind, SKY_BODY_KIND_NAMES);
        f.wrap360(prefix, "azimuth_deg", &mut self.azimuth_deg, d.azimuth_deg);
        f.range(prefix, "elevation_deg", &mut self.elevation_deg, -90.0, 90.0, d.elevation_deg);
        let size = if self.is_star() {
            STAR_SIZE_RANGE
        } else if self.is_black_hole() {
            BLACK_HOLE_SIZE_RANGE
        } else {
            SKY_BODY_SIZE_RANGE
        };
        f.range(prefix, "size_deg", &mut self.size_deg, size.0, size.1, d.size_deg.min(size.1));
        f.wrap360(prefix, "pole_azimuth_deg", &mut self.pole_azimuth_deg, d.pole_azimuth_deg);
        f.range(prefix, "pole_elevation_deg", &mut self.pole_elevation_deg, -90.0, 90.0, d.pole_elevation_deg);
        f.wrap360(prefix, "spin_deg", &mut self.spin_deg, d.spin_deg);
        f.range(prefix, "order", &mut self.order, SKY_BODY_ORDER_RANGE.0, SKY_BODY_ORDER_RANGE.1, d.order);
        if let Some(giant) = self.giant.as_mut() {
            giant.clamp_fields(&join_path(prefix, "giant"), f);
        }
        if let Some(star) = self.star.as_mut() {
            star.clamp_fields(&join_path(prefix, "star"), f);
        }
        if let Some(rocky) = self.rocky.as_mut() {
            let path = join_path(prefix, "rocky");
            let d = RockyMoonParams::default();
            f.range(&path, "maria", &mut rocky.maria, ROCKY_MARIA_RANGE.0, ROCKY_MARIA_RANGE.1, d.maria);
            f.range(&path, "craters", &mut rocky.craters, ROCKY_CRATERS_RANGE.0, ROCKY_CRATERS_RANGE.1, d.craters);
            f.range(&path, "rays", &mut rocky.rays, ROCKY_RAYS_RANGE.0, ROCKY_RAYS_RANGE.1, d.rays);
            f.range(&path, "albedo", &mut rocky.albedo, ROCKY_ALBEDO_RANGE.0, ROCKY_ALBEDO_RANGE.1, d.albedo);
        }
        if let Some(world) = self.world.as_mut() {
            let path = join_path(prefix, "world");
            let d = WorldParams::default();
            f.range(&path, "land", &mut world.land, WORLD_LAND_RANGE.0, WORLD_LAND_RANGE.1, d.land);
            f.range(&path, "clouds", &mut world.clouds, WORLD_CLOUDS_RANGE.0, WORLD_CLOUDS_RANGE.1, d.clouds);
            f.range(&path, "air", &mut world.air, WORLD_AIR_RANGE.0, WORLD_AIR_RANGE.1, d.air);
            f.range(&path, "wind", &mut world.wind, WORLD_WIND_RANGE.0, WORLD_WIND_RANGE.1, d.wind);
            f.range(&path, "ice", &mut world.ice, WORLD_ICE_RANGE.0, WORLD_ICE_RANGE.1, d.ice);
        }
        if let Some(distance) = self.distance.as_mut() {
            f.range(prefix, "distance", distance, SKY_BODY_DISTANCE_RANGE.0, SKY_BODY_DISTANCE_RANGE.1, 1.0);
        }
        if let Some(hole) = self.hole.as_mut() {
            let path = join_path(prefix, "hole");
            let d = BlackHoleParams::default();
            f.range(&path, "tilt_deg", &mut hole.tilt_deg, BLACK_HOLE_TILT_RANGE.0, BLACK_HOLE_TILT_RANGE.1, d.tilt_deg);
            f.wrap360(&path, "turn_deg", &mut hole.turn_deg, d.turn_deg);
            f.range(&path, "kelvin", &mut hole.kelvin, BLACK_HOLE_KELVIN_RANGE.0, BLACK_HOLE_KELVIN_RANGE.1, d.kelvin);
            f.range(&path, "level_ev", &mut hole.level_ev, BLACK_HOLE_LEVEL_RANGE.0, BLACK_HOLE_LEVEL_RANGE.1, d.level_ev);
            f.range(&path, "inner", &mut hole.inner, BLACK_HOLE_INNER_RANGE.0, BLACK_HOLE_INNER_RANGE.1, d.inner);
            f.range(&path, "outer", &mut hole.outer, BLACK_HOLE_OUTER_RANGE.0, BLACK_HOLE_OUTER_RANGE.1, d.outer);
            if hole.outer < hole.inner + BLACK_HOLE_DISK_LEAST {
                hole.outer = hole.inner + BLACK_HOLE_DISK_LEAST;
                f.push(&path, "outer");
            }
        }
    }

    /// Whether the body is a star (kind "star").
    pub fn is_star(&self) -> bool {
        self.kind == "star"
    }

    /// Whether the body is a black hole (kind "black hole").
    pub fn is_black_hole(&self) -> bool {
        self.kind == "black hole"
    }

    /// How far it stands from the viewer against the other bodies (`distance`, 1 without one).
    pub fn distance(&self) -> f32 {
        self.distance.unwrap_or(1.0)
    }
}

impl GasGiantParams {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = GasGiantParams::default();
        f.choice(prefix, "style", &mut self.style, GAS_GIANT_STYLE_NAMES);
        f.range(prefix, "bands", &mut self.bands, GAS_GIANT_BANDS_RANGE.0, GAS_GIANT_BANDS_RANGE.1, d.bands);
        f.range(prefix, "turbulence", &mut self.turbulence, GAS_GIANT_TURBULENCE_RANGE.0, GAS_GIANT_TURBULENCE_RANGE.1, d.turbulence);
        f.range(prefix, "storms", &mut self.storms, GAS_GIANT_STORMS_RANGE.0, GAS_GIANT_STORMS_RANGE.1, d.storms);
        f.wrap180(prefix, "hue_deg", &mut self.hue_deg, d.hue_deg);
        if let Some(rings) = self.rings.as_mut() {
            let path = join_path(prefix, "rings");
            let d = RingParams::default();
            f.range(&path, "opacity", &mut rings.opacity, RING_OPACITY_RANGE.0, RING_OPACITY_RANGE.1, d.opacity);
            f.range(&path, "scale", &mut rings.scale, RING_SCALE_RANGE.0, RING_SCALE_RANGE.1, d.scale);
        }
    }
}

impl StarParams {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = StarParams::default();
        f.range(prefix, "kelvin", &mut self.kelvin, STAR_KELVIN_RANGE.0, STAR_KELVIN_RANGE.1, d.kelvin);
        f.range(prefix, "irradiance", &mut self.irradiance, STAR_IRRADIANCE_RANGE.0, STAR_IRRADIANCE_RANGE.1, d.irradiance);
        f.range(prefix, "bloom", &mut self.bloom, STAR_BLOOM_RANGE.0, STAR_BLOOM_RANGE.1, d.bloom);
        f.range(prefix, "spots", &mut self.spots, STAR_SPOTS_RANGE.0, STAR_SPOTS_RANGE.1, d.spots);
        f.range(prefix, "corona", &mut self.corona, STAR_CORONA_RANGE.0, STAR_CORONA_RANGE.1, d.corona);
    }
}

impl StarGrainParams {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = StarGrainParams::default();
        f.range(prefix, "density", &mut self.density, STAR_GRAIN_DENSITY_RANGE.0, STAR_GRAIN_DENSITY_RANGE.1, d.density);
        f.range(prefix, "grain_ev", &mut self.grain_ev, STAR_GRAIN_EV_RANGE.0, STAR_GRAIN_EV_RANGE.1, d.grain_ev);
        f.range(prefix, "bright_ev", &mut self.bright_ev, STAR_GRAIN_EV_RANGE.0, STAR_GRAIN_EV_RANGE.1, d.bright_ev);
    }
}

/// Where the sun is: from a date, time and place (NOAA), or set by hand.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct SunParams {
    /// "time" (position from the date, hour and place) | "manual" (elevation_deg, azimuth_deg).
    pub mode: String,
    /// 1900..=2100, the range the NOAA formulas are good for.
    pub year: i32,
    /// 1..=12.
    pub month: u32,
    /// 1..=days in that month.
    pub day: u32,
    /// 0..=24, local clock time.
    pub hour: f32,
    /// -12..=14, hours east of UTC.
    pub tz_offset: f32,
    /// -90..=90, degrees north.
    pub latitude: f32,
    /// -180..=180, degrees east.
    pub longitude: f32,
    /// -90..=90 (manual mode).
    pub elevation_deg: f32,
    /// 0..360 clockwise from north, wrapped (manual mode).
    pub azimuth_deg: f32,
}

#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct AtmosphereParams {
    /// 0..=10, aerosol (Mie) density; 1 = a clear day, an aerosol optical
    /// depth of 0.07 at 550 nm (atmosphere.rs, AEROSOL_DEPTH); 3 a hazy one.
    pub haze: f32,
    /// 0..=10, air (Rayleigh) density; 1 = Earth.
    pub air: f32,
    /// 0..=10, ozone absorption; 1 = Earth.
    pub ozone: f32,
    /// Linear 0..=1, the ground below the horizon.
    pub ground_color: [f32; 3],
    /// 0..=20, the stratosphere's thin haze (the Junge layer, 15-25 km); 1 = a quiet year's (a vertical optical
    /// depth of 0.008), 10-20 = the year after a large volcanic eruption. Lit by a sun that has set for the air
    /// below it, it makes the glow over the sunset point and the purple light of civil twilight. None is 1 (files
    /// saved before it).
    pub stratosphere: Option<f32>,
    /// The haze's kind (`AEROSOL_NAMES`): continental (inland, the calibrated default), maritime (sea salt: whiter,
    /// a stronger glow round the sun), urban (soot: greyer, it absorbs), desert (dust: yellow, it absorbs blue).
    /// None is continental (files saved before it).
    pub aerosol: Option<String>,
    /// The top of the haze's boundary layer (`HAZE_TOP_RANGE_M`, metres, the mixing height): the haze even from the
    /// ground up to it and thin over it, the free troposphere's, its optical depth still the Haze control's. A low top
    /// packs the haze near the ground: a whiter horizon band under a cleaner sky, and seen from above, the layer's top
    /// as a line. None: no layer, the haze thins out evenly with height (a 1.2 km scale height), the calibrated sky.
    pub haze_top_m: Option<f32>,
    /// The viewer's height over the ground, metres (VIEWER_HEIGHT_RANGE): the sky is seen from it, its horizon dips
    /// below level by the ground's curve (1.4 deg from 2000 m) and the ground below it is seen through the air
    /// between, so it fades into the haze with its distance (aerial perspective); a floor stands its eye below the
    /// viewer and is seen through the air over its own distance. None is the sky as it was: 200 m, the ground below
    /// the horizon blended into the horizon's haze over 3 degrees (files saved before it).
    pub viewer_height_m: Option<f32>,
    /// The air's multiple scattering's light times this (MULTIPLE_SCATTERING_RANGE): more of the sun's light the haze
    /// and the air pass on after their first scattering, a paler, brighter sky and haze in the same air. None is 1,
    /// the calibrated air (files saved before it).
    pub multiple_scattering: Option<f32>,
    /// The low haze's light scattered more than once, as an isotropic source its single scattering of the sun's light
    /// feeds (HAZE_MULTIPLE_SCATTERING_RANGE): its phase gains this over 4 pi, the same from every side, so a haze lit
    /// from the side or behind glows pale in the sun's colour, where the whole medium's multiple scattering
    /// (`multiple_scattering`) is the sky's blue light scattered on. The air (Rayleigh) and the stratosphere's haze keep
    /// their phases. None is none, the calibrated air (files saved before it). The baked ranges' preset takes its
    /// proof's (round 2's isotropic multiple scattering x2.4).
    pub haze_multiple_scattering: Option<f32>,
}

#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct SunDiscParams {
    /// 0.1..=20 degrees across (the real sun is 0.53). The disc keeps its energy as it grows.
    pub size_deg: f32,
    /// 0..=1, limb softness.
    pub softness: f32,
    pub visible: bool,
}

#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct CloudParams {
    /// 0..=1; 0 means no cloud layer.
    pub coverage: f32,
    /// 0..=1, edge sharpness.
    pub sharpness: f32,
    /// 0.1..=10, feature size.
    pub scale: f32,
    /// 500..=12000 metres, the height of the cloud layer.
    pub altitude_m: f32,
    /// 0..=1, high wispy cloud.
    pub cirrus: f32,
}

/// The marched cloud volume (`hdri/volumetric.rs`). `clouds.coverage`,
/// `sharpness` and `scale` still say where the clouds are and how large;
/// these say how the volume stands on that footprint.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct VolumetricParams {
    /// 0..=4, 1 = a fair-weather cumulus. Scales the extinction; 0 draws no volume.
    pub density: f32,
    /// 200..=8000 metres: the cloud base.
    pub base_m: f32,
    /// base_m + 200..=12000 metres: the highest tops.
    pub top_m: f32,
    /// 0..=1: how deep the fine detail eats into the edges.
    pub erosion: f32,
    /// 16..=96: the march's step budget toward the horizon (half of it overhead).
    pub steps: u32,
}

impl Default for VolumetricParams {
    fn default() -> Self {
        VolumetricParams { density: 1.0, base_m: 1500.0, top_m: 4000.0, erosion: 0.5, steps: 64 }
    }
}

impl VolumetricParams {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = VolumetricParams::default();
        f.range(prefix, "density", &mut self.density, 0.0, 4.0, d.density);
        f.range(prefix, "base_m", &mut self.base_m, 200.0, 8000.0, d.base_m);
        // After the base: the top is only valid above it. A NaN top lands a
        // default layer's thickness over the base.
        let lowest = self.base_m + 200.0;
        f.range(prefix, "top_m", &mut self.top_m, lowest, 12_000.0, (self.base_m + 2500.0).min(12_000.0));
        f.range(prefix, "erosion", &mut self.erosion, 0.0, 1.0, d.erosion);
        f.int(prefix, "steps", &mut self.steps, 16, 96);
    }
}

/// Weather over the sky (`hdri/weather.rs`). The kind is a preset over the
/// sky's existing fields, applied when the map is built and never written
/// back: it raises the haze and the cloud cover and brings its own fog, rain,
/// wet ground, snow or lightning. The numbers and ticks here only add to what
/// the kind brings; with kind "clear" they act alone.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct WeatherParams {
    /// "clear" | "hazy" | "overcast" | "fog" | "rain" | "storm" | "snow".
    pub kind: String,
    /// 0..=1, a fog veil: 0.05 whitens the horizon, 0.7 hides the sky.
    pub fog: f32,
    /// 0..=1, rain as haze with virga under the deck (in the snow kind: the snowfall's haze).
    pub rain: f32,
    /// 0..=1, wet ground below the horizon: a mirror of the sky with puddles.
    pub wet_ground: f32,
    /// Snow on the ground (albedo 0.8).
    pub snow: bool,
    /// The weather's own seeded bolt with its flash (an older form: a bolt is now a lightning layer, `LightningParams`,
    /// which the app turns this into).
    pub lightning: bool,
    /// Seed of the bolt, the virga and the puddles.
    pub seed: u32,
    /// The rain breaks the water's mirror (hdri/rain_water.rs; the weather lane, 2026-11-09): each drop leaves a ring of
    /// fine waves, drawn by the eye where a texel resolves them, and the rain's slopes spread the mirror of the puddles,
    /// the floor's lake and its sea into a sheen as the rain grows. None (files before it) as true: water under falling
    /// rain is never calm. False: the water mirrors as calm water under any rain. Nothing without rain, nor under snow.
    pub rain_on_water: Option<bool>,
    /// The fog's top over the eye, m (WEATHER_FOG_TOP_RANGE; the rooftop lane, plan hdri-rooftop b): the fog stands
    /// from the ground to this far over the eye, as dense per metre as its amount makes it, so a roof's eye stands in
    /// the cloud with the sky over it showing through the few metres above, the sun a bright patch in it. Things in
    /// the near scene (a roof's deck, its parapet, a hut) are seen through the fog over their own distance. None (files
    /// before it): the fog is FOG_HEIGHT_M deep over the ground with the eye at its foot, and a room's surfaces draw
    /// without it.
    /// A top at or under -1 lies that far under the eye (WEATHER_FOG_SEA_RANGE; a roof over the clouds): the fog is
    /// a sea seen from above, its sunlit top lying under the horizon with the near towers standing out of it.
    pub fog_top_m: Option<f32>,
    /// 0..=1, wisps of fog drifting across the near scene: the fog over the first WISP_RANGE_M of a look thicker and
    /// thinner in long streaks along the wind. None or 0 draws none.
    pub fog_wisps: Option<f32>,
}

/// `WeatherParams::fog_top_m`: the range clamp() keeps (m over the eye).
pub const WEATHER_FOG_TOP_RANGE: (f32, f32) = (1.0, 150.0);
/// `WeatherParams::fog_top_m` under the eye: the range clamp() keeps for a top at or under its upper end (m).
pub const WEATHER_FOG_SEA_RANGE: (f32, f32) = (-900.0, -1.0);

impl Default for WeatherParams {
    fn default() -> Self {
        WeatherParams {
            kind: "clear".to_string(),
            fog: 0.0,
            rain: 0.0,
            wet_ground: 0.0,
            snow: false,
            lightning: false,
            seed: 1,
            rain_on_water: None,
            fog_top_m: None,
            fog_wisps: None,
        }
    }
}

/// Typed view of `WeatherParams::kind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeatherKind {
    Clear,
    Hazy,
    Overcast,
    Fog,
    Rain,
    Storm,
    Snow,
}

impl WeatherKind {
    /// The string stored in `WeatherParams::kind`.
    pub fn as_str(self) -> &'static str {
        match self {
            WeatherKind::Clear => "clear",
            WeatherKind::Hazy => "hazy",
            WeatherKind::Overcast => "overcast",
            WeatherKind::Fog => "fog",
            WeatherKind::Rain => "rain",
            WeatherKind::Storm => "storm",
            WeatherKind::Snow => "snow",
        }
    }
}

impl WeatherParams {
    pub fn kind(&self) -> WeatherKind {
        if is_choice(&self.kind, "hazy") {
            WeatherKind::Hazy
        } else if is_choice(&self.kind, "overcast") {
            WeatherKind::Overcast
        } else if is_choice(&self.kind, "fog") {
            WeatherKind::Fog
        } else if is_choice(&self.kind, "rain") {
            WeatherKind::Rain
        } else if is_choice(&self.kind, "storm") {
            WeatherKind::Storm
        } else if is_choice(&self.kind, "snow") {
            WeatherKind::Snow
        } else {
            WeatherKind::Clear
        }
    }

    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = WeatherParams::default();
        f.choice(prefix, "kind", &mut self.kind, WEATHER_KIND_NAMES);
        f.range(prefix, "fog", &mut self.fog, 0.0, 1.0, d.fog);
        f.range(prefix, "rain", &mut self.rain, 0.0, 1.0, d.rain);
        f.range(prefix, "wet_ground", &mut self.wet_ground, 0.0, 1.0, d.wet_ground);
        // (a NaN top is no top: the fog of old, as deep as before with the eye at its foot, as `Weather` reads one)
        if self.fog_top_m.is_some_and(f32::is_nan) {
            self.fog_top_m = None;
            f.push(prefix, "fog_top_m");
        }
        if let Some(top) = self.fog_top_m.as_mut() {
            // (a top under the eye: a sea of fog, its own range; between the two, a top over the eye)
            if *top <= WEATHER_FOG_SEA_RANGE.1 {
                f.range(prefix, "fog_top_m", top, WEATHER_FOG_SEA_RANGE.0, WEATHER_FOG_SEA_RANGE.1, WEATHER_FOG_SEA_RANGE.1);
            } else {
                f.range(prefix, "fog_top_m", top, WEATHER_FOG_TOP_RANGE.0, WEATHER_FOG_TOP_RANGE.1, WEATHER_FOG_TOP_RANGE.1);
            }
        }
        if let Some(wisps) = self.fog_wisps.as_mut() {
            f.range(prefix, "fog_wisps", wisps, 0.0, 1.0, 0.0);
        }
    }
}

#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct NightParams {
    /// 0..=1, star density.
    pub stars: f32,
    /// 0..=10.
    pub star_brightness: f32,
    pub moon: bool,
    /// -90..=90.
    pub moon_elevation_deg: f32,
    /// 0..360 clockwise from north, wrapped.
    pub moon_azimuth_deg: f32,
    /// 0.1..=10 degrees across (the real moon is 0.52).
    pub moon_size_deg: f32,
    /// 0..=10.
    pub moon_brightness: f32,
    /// Linear 0..=1, the night glow's colour: it tints the whole natural glow (its lines and continuum) channel by
    /// channel against the default [0.02, 0.03, 0.06], the physical glow; black turns it off.
    pub glow_color: [f32; 3],
    /// 0..=10.
    pub glow_strength: f32,
    /// Plan hdri-7 §2: the Milky Way. None (presets from before it) or off draws nothing.
    pub milky_way: Option<MilkyWayParams>,
    /// Plan hdri-7 §3: the nebulas. None or off draws nothing.
    pub nebulas: Option<NebulaParams>,
    /// Plan hdri-7 §4: the aurora. None or off draws nothing.
    pub aurora: Option<AuroraParams>,
    /// A town's glow over the horizon (light pollution). None or off draws nothing.
    pub light_pollution: Option<LightPollutionParams>,
    /// The dense fine star grain (plan hdri-space). None or off draws nothing.
    pub star_grain: Option<StarGrainParams>,
    /// The deep sky of space: its clouds and galaxies (plan hdri-space). None or off draws nothing.
    pub space_nebula: Option<SpaceNebulaParams>,
}

/// A town's light scattered in the night air: a dome over the horizon toward it, Garstang-style (1986). None, or Some
/// with `on` false, draws nothing.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct LightPollutionParams {
    pub on: bool,
    /// The town's size in hundreds of thousands of people, 0.01..=100 (1: a town of 100 000; its glow 45 degrees up
    /// toward it follows Walker's law, 0.01 P D^-2.5 of the natural sky).
    pub strength: f32,
    /// Where the town lies, degrees clockwise from north, wrapped to 0..360.
    pub azimuth_deg: f32,
    /// How far away it is, km, 1..=300: near, the glow climbs high; far, it is a low dome.
    pub distance_km: f32,
    /// The town's lamps, the share of its light that is white LED, 0 all high-pressure sodium (orange) .. 1 all
    /// white LED (bluer, and scattered higher); with `led_kelvin` set, the white is that colour temperature's.
    pub lamps: f32,
    /// The city's lit area, a disc of this radius in km, 0.5..=50, its people (`strength`) spread over it: a dense core
    /// is many people in a small disc (Manhattan's 1.6 million in about 4 km). None: a town's own, 3 km at 100 000
    /// people and growing as the square root of them (their density held), 1 to 20 km.
    pub radius_km: Option<f32>,
    /// The town's light as a spectrum mix: `lamps` of it white LED at this colour temperature, 2200..=6500 K, the rest
    /// high-pressure sodium, each lamp's spectrum (spectrum.rs `led`, `sodium_high_pressure`) mixed at its share of
    /// the light and taken to colour once (`night::town_light_rgb`). None: the older look, the two lamps' colours at
    /// 2100 K and 4000 K on the blackbody's line mixed by `lamps`.
    pub led_kelvin: Option<f32>,
}

/// Plan hdri-7 §2: the Milky Way's band. None, or Some with `on` false, draws nothing: the map is the base's.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct MilkyWayParams {
    /// Drawn when true. A block an edit made while off keeps its settings (the inspector's grey rows).
    pub on: bool,
    /// The band's brightness, 0..=4: 1 is the real sky's (the core region about 20.3 mag/arcsec², 4.4x the default glow)
    /// as the eye sees it (the nebulas' Realism 1); a long exposure (Realism 0) shows it 14x brighter.
    pub strength: f32,
    /// Turns the whole night sphere (stars, band, nebulas) about the celestial pole, degrees, wrapped to 0..360: a
    /// season. 116 puts the galactic centre on the meridian at 22 h (a late-July evening).
    pub turn_deg: f32,
    /// Tilts the whole night sphere about the observer's east-west line, degrees, -90..=90 (0: the latitude's own
    /// sky; positive raises the north).
    pub tilt_deg: f32,
    /// The bulge round the galactic centre, 0..=4, 1 real.
    pub core: f32,
    /// The dust lanes' optical depth, 0..=2, 1 real (the Great Rift about 1 to 1.5 mag deep).
    pub dust: f32,
}

/// Plan hdri-7 §3: glowing gas clouds, mostly along the Milky Way (anywhere when it is off). None or off draws nothing.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct NebulaParams {
    pub on: bool,
    /// How many of the seed's twelve candidates show, 0..=1; each fades in over its own twelfth.
    pub amount: f32,
    /// Their angular size, 0.25..=4 (x; 1: about 3 to 15 degrees across).
    pub size: f32,
    /// x the brightness the chosen Realism gives, 0..=10.
    pub brightness: f32,
    /// 0 space-art (astrophotography's colours, filaments, bright cores) .. 1 naked-eye real (faint, nearly grey, soft).
    /// It sets the Milky Way's look too (its brightness, colours and grain), whether the nebulas draw or not.
    pub realism: f32,
    /// Their layout (placement, shapes, knots), kept across Realism, Amount, Size and Brightness. Not clamped.
    pub seed: u32,
}

/// Plan hdri-7 §4: curtains of light 100 to 300 km up, as folded, rayed arcs. None or off draws nothing.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct AuroraParams {
    pub on: bool,
    /// The green line's brightest column / 50 kR, 0.02..=20 (IBC I to IV; 1: 50 kR). The default is 3: a clear arc at
    /// the night presets' Auto exposure (owner, 2026-10-24).
    pub strength: f32,
    /// The line mix, one of AURORA_COLOR_NAMES. Read through `color()`.
    pub color: String,
    /// The custom mix (read when `color` is "custom"): green 557.7, red 630.0, nitrogen (427.8 nm + N2 1PG), each
    /// x 50 kR at Strength 1, 0..=2.
    pub mix: [f32; 3],
    /// Azimuth of the arc's middle, degrees clockwise from north, wrapped to 0..360.
    pub direction_deg: f32,
    /// Elevation of the lower border at the arc's middle, degrees, 1..=75.
    pub height_deg: f32,
    /// The arc's span round the sky, degrees of azimuth, 10..=180.
    pub width_deg: f32,
    /// 0 one calm smooth arc .. 1 deep folds and a second and third arc.
    pub folds: f32,
    /// 0 no rays .. 1 strong rays reaching high.
    pub rays: f32,
    /// The folds' and rays' layout. Not clamped.
    pub seed: u32,
}

/// Typed view of `AuroraParams::color` (never serialised).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuroraColor {
    Classic,
    MagentaTops,
    Storm,
    Custom,
}

impl AuroraColor {
    /// In AURORA_COLOR_NAMES' order.
    pub const ALL: [AuroraColor; 4] = [AuroraColor::Classic, AuroraColor::MagentaTops, AuroraColor::Storm, AuroraColor::Custom];

    /// The string stored in `AuroraParams::color`.
    pub fn as_str(self) -> &'static str {
        match self {
            AuroraColor::Classic => "classic",
            AuroraColor::MagentaTops => "magenta tops",
            AuroraColor::Storm => "storm",
            AuroraColor::Custom => "custom",
        }
    }
}

/// The studio base layer: a vertical gradient backdrop, or (`room`) a room
/// the lights stand in and light.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct StudioParams {
    /// Linear 0..=10, straight up.
    pub top: [f32; 3],
    /// Linear 0..=10, at the horizon.
    pub horizon: [f32; 3],
    /// Linear 0..=10, straight down.
    pub floor: [f32; 3],
    /// 0.01..=1, how far the horizon colour spreads.
    pub horizon_softness: f32,
    /// A room round the camera in place of the gradient (room.rs): its floor,
    /// walls and ceiling are lit by the lights, which stand in it, and a
    /// glossy floor mirrors them. None draws the gradient above. Last in the
    /// struct, so a file saved without it is written as before.
    pub room: Option<RoomParams>,
    /// A gothic cathedral's nave round the camera in place of the gradient or the room (cathedral/scene.rs): built
    /// and lit once for these parameters and seen from its eye. None draws the room or the gradient. Last in the
    /// struct, so a file saved without it is written as before.
    pub cathedral: Option<CathedralParams>,
}

/// The cathedral round the camera (`StudioParams::cathedral`, cathedral/scene.rs): the nave's length in bays, where
/// the eye stands in it and where the sun stands, in the nave's own frame (x across from its axis, y up from its
/// floor, z along it from the great east window, in metres; the sun's azimuth 0 along -z, toward the east end, and 90
/// from +x).
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct CathedralParams {
    /// 3..=12 bays of 6 m.
    pub bays: u32,
    /// The eye: across within the nave's arcades (-4..=4 m), 0.3..=20 m up, along within the nave.
    pub eye_m: [f32; 3],
    /// The sun's azimuth (wraps into 0..360) and elevation (15..=60 degrees: the clear morning sky the nave's light is
    /// built from, cathedral light.rs `Light::morning`).
    pub sun_azimuth_deg: f32,
    pub sun_elevation_deg: f32,
    /// 0..=4: the nave's haze, a factor on its dust and on the motes the sun lights (nave.rs `HAZE`, `MOTES`): 0 clean
    /// air with no shafts, 2..4 incense. None is 1, today's air, bit for bit. Last, so a file saved without it reads
    /// back as it was.
    pub haze: Option<f32>,
}

impl Default for CathedralParams {
    /// The cathedral's best-of view (his words, 2026-11-21: "ja, op 1,6 m ooghoogte"): six bays, the eye 1.6 m over
    /// the floor on the nave's axis three metres in from its west end, the morning sun 28 degrees up behind the
    /// clerestory and ahead down the nave.
    fn default() -> Self {
        CathedralParams { bays: 6, eye_m: [0.0, 1.6, 33.0], sun_azimuth_deg: 40.0, sun_elevation_deg: 28.0, haze: None }
    }
}

impl CathedralParams {
    /// Within their ranges, NaN to the default's.
    pub fn clamped(&self) -> CathedralParams {
        let d = CathedralParams::default();
        let f = |v: f32, def: f32, lo: f32, hi: f32| if v.is_nan() { def } else { v.clamp(lo, hi) };
        let bays = self.bays.clamp(3, 12);
        let length = 6.0 * bays as f32;
        let az = if self.sun_azimuth_deg.is_finite() { self.sun_azimuth_deg.rem_euclid(360.0) } else { d.sun_azimuth_deg };
        CathedralParams {
            bays,
            eye_m: [f(self.eye_m[0], d.eye_m[0], -4.0, 4.0), f(self.eye_m[1], d.eye_m[1], 0.3, 20.0), f(self.eye_m[2], length - 3.0, 0.5, length - 0.5)],
            sun_azimuth_deg: az,
            sun_elevation_deg: f(self.sun_elevation_deg, d.sun_elevation_deg, 15.0, 60.0),
            haze: self.haze.map(|k| f(k, 1.0, 0.0, 4.0)),
        }
    }
}

/// The furthest the camera stands off a room's middle, as a share of its width or depth (`RoomParams::offset_x`,
/// `offset_z`): 1 % of the room short of a wall.
pub const ROOM_CAMERA_OFFSET_MAX: f32 = 0.49;

/// The studio's room (`StudioParams::room`, room.rs): a box round the camera,
/// in metres, its floor rounded into its walls by a cyc cove where asked,
/// with stands under the lights and a pipe grid under the ceiling.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct RoomParams {
    /// 2..=60 m across (east to west), 2..=60 m deep (north to south), 2..=20 m high.
    pub width_m: f32,
    pub depth_m: f32,
    pub height_m: f32,
    /// 0.1 m up to 0.1 m under the ceiling: the camera's height above the floor.
    pub camera_height_m: f32,
    /// -ROOM_CAMERA_OFFSET_MAX..=ROOM_CAMERA_OFFSET_MAX: the camera off the room's middle, as a share of its width
    /// (toward the east, azimuth 90) and of its depth (toward the north, azimuth 0).
    pub offset_x: f32,
    pub offset_z: f32,
    /// 0..=4 m: the radius of the cove that rounds the floor into the walls
    /// `cove_walls` names (`COVE_WALL_NAMES`); 0 is a sharp corner.
    pub cove_m: f32,
    pub cove_walls: String,
    /// Albedo 0..=1 per channel: the floor, the walls and the ceiling. A cove
    /// blends the floor's into the wall's as it turns up.
    pub floor: [f32; 3],
    pub wall: [f32; 3],
    pub ceiling: [f32; 3],
    /// 0..=1: how much the floor mirrors (0 matte, 1 a polished floor with
    /// a Fresnel mirror), and 0..=1 how blurred its mirror image is.
    pub floor_gloss: f32,
    pub floor_roughness: f32,
    /// 0..=1: the light the room bounces round itself, as a share of what
    /// its albedo would (1); 0 lights every surface by the lights alone.
    pub bounce: f32,
    /// A stand under every light that stands on the floor, and a drop pipe
    /// over every light hung near the ceiling (`LightParams::stand` turns one
    /// off or on).
    pub stands: bool,
    /// A grid of pipes just under the ceiling, `grid_spacing_m` (0.5..=6 m) apart.
    pub ceiling_grid: bool,
    pub grid_spacing_m: f32,
    /// Plan P3: the walls that stand open (`OPEN_WALL_NAMES`), a tunnel's
    /// mouths: the environment outside shows through them (the sky a window
    /// filled with sky looks out at) and its daylight comes in through them.
    /// None (or "none") is a closed room. Last with `road`, so a file saved
    /// without them is written as before.
    pub open_walls: Option<String>,
    /// Plan P3: a road painted on the floor (`RoadParams`); None is the plain floor.
    pub road: Option<RoadParams>,
    /// The sides that stand open, wall by wall and the floor (`RoomSides`): in
    /// place of `open_walls`, which a file saved before keeps and `open()`
    /// still reads while this is None. An open floor stands the room on the
    /// scene's ground (the Floor entry's kind, its road and what lies beside
    /// it) in place of its own floor colour: a tunnel's or a bridge's floor.
    pub sides: Option<RoomSides>,
    /// Real windows: openings in the closed walls (`RoomWindow`) the outside
    /// shows through and lights the room through, unlike a window light (a
    /// fake window: an area light with panes). None or empty: no real window.
    pub windows: Option<Vec<RoomWindow>>,
    /// What the floor, the walls and the ceiling are made of (`ROOM_MATERIAL_NAMES`, room_material.rs): a pattern
    /// round the surface's own colour above, whose mean is that colour. None (or "none") is the flat colour.
    pub floor_material: Option<String>,
    pub wall_material: Option<String>,
    pub ceiling_material: Option<String>,
    /// 0..=1: how worn the room's materials are (grime along the floor's seams, peeling paint, stains, oil; 0 new).
    /// None: ROOM_WEAR_DEFAULT.
    pub wear: Option<f32>,
    /// A parking deck's structure standing in the room (`RoomColumns`): columns on a grid of bays, beams over their
    /// lines, a painted band along the foot of the columns and the walls. None: an empty box, as before.
    pub columns: Option<RoomColumns>,
    /// 0..=1: standing water on the room's own floor (ROOM_PUDDLES_RANGE): the slab's hollows fill from the lowest
    /// up, the water mirrors the room sharply and the concrete round it is damp and darker. None or 0: a dry floor.
    pub puddles: Option<f32>,
    /// 0..=1: how many of the walls' cast panels (form concrete) sit out of true (ROOM_UNEVEN_RANGE): set back or
    /// proud of their neighbours by a few millimetres, a touch out of plumb or out of line, their joints of uneven
    /// width; about one panel in four at 1, the rest flush. None or 0: every panel flush.
    pub uneven_panels: Option<f32>,
    /// An arched roof (`RoomArch`, arch.rs): the room is one cross-section drawn along its length (north to south),
    /// straight side walls under a vault whose crown is `height_m`. Only its two ends (north and south) and its floor
    /// may stand open (on the floor's side it stands on the scene's ground; a hangar's slab keeps its own floor inside),
    /// it has no cove, no columns and no ceiling grid (clamp() takes them out). It is never a roof: the vault wins over
    /// an open ceiling and a parapet (clamp() closes the one and takes out the other). None: the box, as before.
    pub arch: Option<RoomArch>,
    /// ROOM_PARAPET_RANGE (m): the closed walls stand only this high over the floor, open above it to the outside (a
    /// roof's parapet, its daylight and its sun coming in over it), held under the room's height. With the ceiling open
    /// (`RoomSides::ceiling`) and 0 the room is a floor alone under the open sky; clamp() puts a NaN at 0 too (no
    /// walls rather than whole ones). A real window in such a wall is held under the parapet's top. None: the walls
    /// stand whole.
    pub parapet_m: Option<f32>,
    /// ROOM_ROOF_RANGE (m): the room stands this high over the street, a roof: the ground outside lies this far under
    /// the room's floor (the outside's floor and its fog are seen from the camera's eye over the street), while the
    /// skyline keeps its own perspective. Read only for a room with its own floor (not standing on the ground). None:
    /// the ground outside lies level with the room's floor, as before.
    pub roof_m: Option<f32>,
    /// ROOM_PARAPET_WALL_RANGE (m): how thick a parapet (`parapet_m`) stands, from the walls' planes inward, under a
    /// coping: a precast cap a little deeper than the wall and proud of its face toward the floor, whose underside is
    /// a drip edge in its own shadow. Read only with a parapet. None: the parapet is the wall's plane alone.
    pub parapet_wall_m: Option<f32>,
    /// Stair heads and plant rooms standing on the floor (`RoomHut`), each a box of the walls' material (or clad in
    /// painted steel sheet) under a flat roof, a steel door in one face and a louvre in another; held inside the room and under its height, one over the
    /// camera left out. None or empty: none.
    pub huts: Option<Vec<RoomHut>>,
    /// A roof's plant standing on its floor (`RoomPlant`, room_plant.rs): air conditioning condensers in a row on a
    /// steel rack, a packaged unit on its dunnage, a telecom mast on its ballast with drum dishes, vents, a duct run on
    /// its stands, a water tank on its braced stand; their bodies the room's solid parts (boxes and cylinders), their
    /// thin steel rods. Held inside the room; a piece over the camera left out. None or empty: none.
    pub plant: Option<Vec<RoomPlant>>,
    /// A car park's painted bays on the room's floor (`RoomBays`, room_marks.rs): aisles with a row of stalls each
    /// side, their lines and the aisles' arrows in paint, drain grates in the aisles, the cars' tyre marks and oil
    /// stains. None: a plain floor.
    pub bays: Option<RoomBays>,
    /// 0..=1 (ROOM_DEW_RANGE): a fog's or a clear night's dew over a roof's floor, a morning before it has dried: the
    /// whole deck damp and darker with a faint sheen, each laid unit (a paver) its own dampness as it soaks and dries
    /// its own way, a sunk one wetter, damp longest along its joints, the joints dark with the water and the grime
    /// they hold. None or 0: a floor as dry as its other settings leave it.
    pub dew: Option<f32>,
    /// An office (`RoomOffice`, office/): the room is the office's own, its kind's size, built and lit by the office in
    /// place of the room's box, its windows looking out at the scene's outdoor one (the outside of a hybrid room). The
    /// storey it stands on is `roof_m` (its floor over the street, `office_storey_m`); None there: on the street. The
    /// camera stands where `offset_x`, `offset_z` and `camera_height_m` put it in the office's room. The box's own
    /// fields (its colours, materials, openings) are not read. None: the room's box, as before.
    pub office: Option<RoomOffice>,
}

/// `RoomPlant::kind`: what a piece of a roof's plant is.
pub const ROOM_PLANT_KIND_NAMES: &[&str] = &["condensers", "packaged_unit", "mast", "vents", "duct", "tank", "helipad"];
/// `RoomPlant`: the ranges clamp() keeps for its count and its length (m).
pub const ROOM_PLANT_COUNT_RANGE: (u32, u32) = (1, 12);
pub const ROOM_PLANT_LENGTH_RANGE: (f32, f32) = (1.0, 30.0);

/// A piece of a roof's plant (`RoomParams::plant`), standing on the floor on its own skids, rack, dunnage, ballast or
/// stand, never straight on the deck, as real roofs stand theirs. What `count` and `length_m` say depends on its kind
/// (`ROOM_PLANT_KIND_NAMES`):
/// - "condensers": `count` split condensers side by side on a galvanised rack, their fans toward `facing`.
/// - "packaged_unit": a packaged rooftop unit on two steel beams, its condenser coil at the end toward `facing`, under
///   `count` (at most 3) fan shrouds on its top.
/// - "mast": a telecom mast on a concrete ballast box, a square lattice `length_m` high (6 to 16) with `count` (at most
///   6) drum dishes on its faces, the first toward `facing`, panel antennas and whips over it.
/// - "vents": `count` (at most 6) vents round the point: mushroom vents, turbines on their curbs, a stack with a cap.
/// - "duct": a rectangular duct up out of a curb at the point and along the deck toward `facing`, `length_m` long on
///   pipe stands, up a riser under a rain cap at its end.
/// - "tank": a steel water tank on a braced stand `length_m` high (2 to 6), a ladder up its side toward `facing`.
/// - "helipad": a helipad painted on the deck, a square `length_m` on a side round the point (a white border, the
///   touchdown circle, the H with its legs toward `facing`, a thin cross), `count` green perimeter lights a side on
///   short stalks round it, lit from dusk. Paint and lights only: nothing stands on the deck.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct RoomPlant {
    pub kind: String,
    /// Where it stands, metres from the room's middle toward the east and toward the north (ROOM_HUT_PLACE_RANGE).
    pub east_m: f32,
    pub north_m: f32,
    /// The way it faces (`ROOM_WALL_NAMES`).
    pub facing: String,
    /// ROOM_PLANT_COUNT_RANGE, and ROOM_PLANT_LENGTH_RANGE (m), as its kind reads them.
    pub count: u32,
    pub length_m: f32,
    /// Its own variants (each condenser's type and paint, the dishes' sizes, the vents' kinds and places, grime). Not
    /// clamped.
    pub seed: u32,
}

impl Default for RoomPlant {
    fn default() -> Self {
        RoomPlant { kind: "condensers".to_string(), east_m: 0.0, north_m: 6.0, facing: "south".to_string(), count: 4, length_m: 6.0, seed: 1 }
    }
}

impl RoomPlant {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = RoomPlant::default();
        f.choice(prefix, "kind", &mut self.kind, ROOM_PLANT_KIND_NAMES);
        f.range(prefix, "east_m", &mut self.east_m, ROOM_HUT_PLACE_RANGE.0, ROOM_HUT_PLACE_RANGE.1, d.east_m);
        f.range(prefix, "north_m", &mut self.north_m, ROOM_HUT_PLACE_RANGE.0, ROOM_HUT_PLACE_RANGE.1, d.north_m);
        f.choice(prefix, "facing", &mut self.facing, ROOM_WALL_NAMES);
        f.int(prefix, "count", &mut self.count, ROOM_PLANT_COUNT_RANGE.0, ROOM_PLANT_COUNT_RANGE.1);
        f.range(prefix, "length_m", &mut self.length_m, ROOM_PLANT_LENGTH_RANGE.0, ROOM_PLANT_LENGTH_RANGE.1, d.length_m);
    }
}

/// `RoomBays::aisles`: the way a car park's aisles run.
pub const ROOM_BAYS_AISLE_NAMES: &[&str] = &["north_south", "east_west"];
/// `RoomBays`: the ranges clamp() keeps (m; `used` 0..1).
pub const ROOM_BAYS_OFFSET_RANGE: (f32, f32) = (-30.0, 30.0);
pub const ROOM_BAYS_AISLE_RANGE: (f32, f32) = (3.0, 12.0);
pub const ROOM_BAYS_STALL_WIDTH_RANGE: (f32, f32) = (2.0, 4.0);
pub const ROOM_BAYS_STALL_DEPTH_RANGE: (f32, f32) = (3.0, 8.0);
pub const ROOM_BAYS_LINE_RANGE: (f32, f32) = (0.05, 0.3);
pub const ROOM_BAYS_STEP_RANGE: (f32, f32) = (0.0, 60.0);
/// The shortest step between the bays' arrows or drains (m) other than 0 (none): a shorter one is raised to it, as
/// arrows closer than their own length would merge into one painted aisle and drains every few decimetres grate it all.
pub const ROOM_BAYS_STEP_MIN: f32 = 3.0;

/// A car park's painted bays (`RoomParams::bays`): aisles `aisle_m` wide running `aisles`, the first with its middle
/// `offset_m` from the room's middle (east of it for aisles running north and south, north of it for the others), and
/// on across the deck every aisle and two stall rows on; each aisle a row of stalls either side, `stall_w_m` wide along
/// it and `stall_d_m` deep, the rows of neighbouring aisles back to back on a shared line. Lines `line_m` wide in paint
/// `paint` (the parking deck's marks' paint: the floor's shade under it, flaking as the deck wears), a white arrow in
/// each aisle every `arrows_m` (the aisles one way in turn), a cast iron drain grate in each aisle's middle every
/// `drains_m` (0: none), and as `used` (0 new .. 1 years of cars) the tyres' rubber along the aisles and in arcs into
/// the stalls, worn paint where they cross the lines and oil under about a third of the stalls.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct RoomBays {
    pub aisles: String,
    pub offset_m: f32,
    pub aisle_m: f32,
    pub stall_w_m: f32,
    pub stall_d_m: f32,
    pub line_m: f32,
    pub paint: [f32; 3],
    pub arrows_m: f32,
    pub drains_m: f32,
    pub used: f32,
    /// The marks' and the stains' layout. Not clamped.
    pub seed: u32,
}

impl Default for RoomBays {
    fn default() -> Self {
        RoomBays {
            aisles: "north_south".to_string(),
            offset_m: 0.0,
            aisle_m: 6.5,
            stall_w_m: 2.5,
            stall_d_m: 5.0,
            line_m: 0.1,
            paint: [0.72, 0.72, 0.69],
            arrows_m: 24.0,
            drains_m: 16.0,
            used: 0.6,
            seed: 1,
        }
    }
}

impl RoomBays {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = RoomBays::default();
        f.choice(prefix, "aisles", &mut self.aisles, ROOM_BAYS_AISLE_NAMES);
        f.range(prefix, "offset_m", &mut self.offset_m, ROOM_BAYS_OFFSET_RANGE.0, ROOM_BAYS_OFFSET_RANGE.1, d.offset_m);
        f.range(prefix, "aisle_m", &mut self.aisle_m, ROOM_BAYS_AISLE_RANGE.0, ROOM_BAYS_AISLE_RANGE.1, d.aisle_m);
        f.range(prefix, "stall_w_m", &mut self.stall_w_m, ROOM_BAYS_STALL_WIDTH_RANGE.0, ROOM_BAYS_STALL_WIDTH_RANGE.1, d.stall_w_m);
        f.range(prefix, "stall_d_m", &mut self.stall_d_m, ROOM_BAYS_STALL_DEPTH_RANGE.0, ROOM_BAYS_STALL_DEPTH_RANGE.1, d.stall_d_m);
        f.range(prefix, "line_m", &mut self.line_m, ROOM_BAYS_LINE_RANGE.0, ROOM_BAYS_LINE_RANGE.1, d.line_m);
        f.color(prefix, "paint", &mut self.paint, 1.0, d.paint);
        f.range(prefix, "arrows_m", &mut self.arrows_m, ROOM_BAYS_STEP_RANGE.0, ROOM_BAYS_STEP_RANGE.1, d.arrows_m);
        f.range(prefix, "drains_m", &mut self.drains_m, ROOM_BAYS_STEP_RANGE.0, ROOM_BAYS_STEP_RANGE.1, d.drains_m);
        for (field, step) in [("arrows_m", &mut self.arrows_m), ("drains_m", &mut self.drains_m)] {
            if *step > 0.0 && *step < ROOM_BAYS_STEP_MIN {
                *step = ROOM_BAYS_STEP_MIN;
                f.push(prefix, field);
            }
        }
        f.range(prefix, "used", &mut self.used, 0.0, 1.0, d.used);
    }

    /// The aisles run north and south (along z); else east and west.
    pub fn north_south(&self) -> bool {
        !is_choice(&self.aisles, "east_west")
    }
}

/// `RoomParams::parapet_wall_m`: the range clamp() keeps (m).
pub const ROOM_PARAPET_WALL_RANGE: (f32, f32) = (0.1, 0.6);
/// `RoomHut`: the ranges clamp() keeps for its place (m from the room's middle) and its sizes (m); the lowest holds
/// its door's head and frame (2.15 m) under its roof slab (18 cm) with a few centimetres of wall over them.
pub const ROOM_HUT_PLACE_RANGE: (f32, f32) = (-30.0, 30.0);
pub const ROOM_HUT_SIZE_RANGE: (f32, f32) = (1.0, 12.0);
pub const ROOM_HUT_HEIGHT_RANGE: (f32, f32) = (2.4, 8.0);

/// A stair head or a plant room on a roof (`RoomParams::huts`): a box standing on the floor, its sides along the
/// room's, of the walls' material and colour, under a flat roof slab that overhangs it a little; in the face its
/// door names a steel door (a painted leaf in its frame, a handle), its head 2.1 m up, and in the face its louvre
/// names a louvred vent high up (galvanised blades over the dark inside). A light over the door is the scene's own
/// (a room light placed there).
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct RoomHut {
    /// Its middle, metres from the room's middle toward the east and toward the north (ROOM_HUT_PLACE_RANGE).
    pub east_m: f32,
    pub north_m: f32,
    /// Across (east to west) and deep (north to south), ROOM_HUT_SIZE_RANGE, and high, ROOM_HUT_HEIGHT_RANGE.
    pub width_m: f32,
    pub depth_m: f32,
    pub height_m: f32,
    /// The faces its door and its louvre stand in (`ROOM_WALL_NAMES`: the face toward that side).
    pub door: String,
    pub louvre: String,
    /// Its walls clad in profiled steel sheet painted this colour (0..1 each), the ribs running up 20 cm apart, as
    /// a plant room's or a car park's stair head is (`room_material::cladding`). None: the room's walls' material
    /// and colour.
    pub cladding: Option<[f32; 3]>,
}

impl Default for RoomHut {
    fn default() -> Self {
        RoomHut { east_m: 0.0, north_m: 6.0, width_m: 3.0, depth_m: 4.0, height_m: 3.0, door: "south".to_string(), louvre: "east".to_string(), cladding: None }
    }
}

/// An arched room's section (`RoomParams::arch`): the east and west walls stand `wall_m` high (0 springs the arc from
/// the floor, a Nissen hut's), and a circular arc runs through their tops and the crown at the room's height. The
/// arc rises ROOM_ARCH_RISE_RANGE of the room's width over the walls: from a low hangar's vault to a half circle.
///
/// A hangar's steel and roof light go with it (each None: none, as before them): lattice arches (ribs) across the room
/// every `rib_bay_m` along it, lattice columns up the walls deepening over a haunch at each springing to `rib_depth_m`
/// between their two chords round the vault, painted `rib_color`, with lattice ties along the crown and the eaves, a
/// column in the middle of every wall bay and, with purlins, fly braces up to every other purlin and struts along the
/// hall at their feet; purlins along the vault every `purlin_m` round it (and girts along the walls), `purlin_color`;
/// skylights in the vault (`RoomSkylights`) and with them a translucent eave strip along both walls' tops; over each
/// door in an end wall (a real window down to the floor) a lattice girder `girder_m` deep, wall to wall, a jamb column
/// either side and the door's sliding leaves stacked against the end; and a hangar's slab on the floor (`slab_joint_m`:
/// saw-cut joints that far apart both ways, grit in them, oil and rubber stains, tyre streaks along the middle, fine
/// grime and scuffs; None: the floor as set).
#[derive(Clone, Debug, Default, PartialEq, SerJson, DeJson)]
pub struct RoomArch {
    pub wall_m: f32,
    pub rib_bay_m: Option<f32>,
    pub rib_depth_m: Option<f32>,
    pub rib_color: Option<[f32; 3]>,
    pub purlin_m: Option<f32>,
    pub purlin_color: Option<[f32; 3]>,
    pub skylights: Option<RoomSkylights>,
    pub girder_m: Option<f32>,
    pub slab_joint_m: Option<f32>,
}

/// An arched room's skylights (`RoomArch::skylights`): translucent panels set in the vault, `along_m` along the room
/// and `round_m` round the vault, one in every other bay between the ribs on each side, the two sides staggered, their
/// middles `at` of the way from the crown (0) down to the springings (1). Their milky glass lets `glass` of the light
/// on it through, spread (no sun patch under it), tinted `tint`.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct RoomSkylights {
    pub at: f32,
    pub along_m: f32,
    pub round_m: f32,
    pub glass: f32,
    pub tint: [f32; 3],
}

/// `RoomArch`: the arc's rise over the walls, as a share of the room's width, that clamp() keeps (a half circle at most).
pub const ROOM_ARCH_RISE_RANGE: (f32, f32) = (0.05, 0.5);
/// `RoomArch`: the ribs' bay and depth, the purlins' spacing and the girder's depth (metres) that clamp() keeps, and
/// what an unset rib depth or colour and purlin colour stand for.
pub const ROOM_RIB_BAY_RANGE: (f32, f32) = (1.5, 20.0);
pub const ROOM_RIB_DEPTH_RANGE: (f32, f32) = (0.2, 2.5);
pub const ROOM_PURLIN_RANGE: (f32, f32) = (0.5, 5.0);
pub const ROOM_GIRDER_RANGE: (f32, f32) = (0.3, 4.0);
pub const ROOM_SLAB_JOINT_RANGE: (f32, f32) = (1.0, 20.0);
pub const ROOM_RIB_DEPTH_DEFAULT_M: f32 = 0.7;
pub const ROOM_RIB_COLOR_DEFAULT: [f32; 3] = [0.6, 0.55, 0.45];
pub const ROOM_PURLIN_COLOR_DEFAULT: [f32; 3] = [0.3, 0.17, 0.1];

impl RoomArch {
    /// Holds the walls under a room `width` wide and `height` high: the arc rises ROOM_ARCH_RISE_RANGE of the width
    /// (as far as the walls can make it; in a room lower than the least rise the arc springs from the floor); the
    /// steel, the slab and the skylights in their ranges.
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes, width: f32, height: f32) {
        let (lo, hi) = ((height - ROOM_ARCH_RISE_RANGE.1 * width).max(0.0), (height - ROOM_ARCH_RISE_RANGE.0 * width).max(0.0));
        f.range(prefix, "wall_m", &mut self.wall_m, lo, hi, hi);
        if let Some(bay) = self.rib_bay_m.as_mut() {
            f.range(prefix, "rib_bay_m", bay, ROOM_RIB_BAY_RANGE.0, ROOM_RIB_BAY_RANGE.1, 5.0);
        }
        // (a rib never deeper than a third of the span: its two halves' inner chords stay apart)
        if let Some(depth) = self.rib_depth_m.as_mut() {
            let hi = ROOM_RIB_DEPTH_RANGE.1.min(width / 3.0).max(ROOM_RIB_DEPTH_RANGE.0);
            f.range(prefix, "rib_depth_m", depth, ROOM_RIB_DEPTH_RANGE.0, hi, ROOM_RIB_DEPTH_DEFAULT_M.min(hi));
        }
        if let Some(color) = self.rib_color.as_mut() {
            f.color(prefix, "rib_color", color, 1.0, ROOM_RIB_COLOR_DEFAULT);
        }
        if let Some(spacing) = self.purlin_m.as_mut() {
            f.range(prefix, "purlin_m", spacing, ROOM_PURLIN_RANGE.0, ROOM_PURLIN_RANGE.1, 1.5);
        }
        if let Some(color) = self.purlin_color.as_mut() {
            f.color(prefix, "purlin_color", color, 1.0, ROOM_PURLIN_COLOR_DEFAULT);
        }
        if let Some(girder) = self.girder_m.as_mut() {
            f.range(prefix, "girder_m", girder, ROOM_GIRDER_RANGE.0, ROOM_GIRDER_RANGE.1, 1.2);
        }
        if let Some(joint) = self.slab_joint_m.as_mut() {
            f.range(prefix, "slab_joint_m", joint, ROOM_SLAB_JOINT_RANGE.0, ROOM_SLAB_JOINT_RANGE.1, 6.0);
        }
        if let Some(sky) = self.skylights.as_mut() {
            let prefix = &join_path(prefix, "skylights");
            f.range(prefix, "at", &mut sky.at, 0.0, 1.0, 0.6);
            f.range(prefix, "along_m", &mut sky.along_m, 0.3, 20.0, 3.6);
            f.range(prefix, "round_m", &mut sky.round_m, 0.3, 10.0, 2.6);
            f.range(prefix, "glass", &mut sky.glass, 0.0, 1.0, 0.5);
            f.color(prefix, "tint", &mut sky.tint, 1.0, [1.0, 0.9, 0.62]);
        }
    }
}

/// A hut's door (`RoomHut::door`): its width and height (m), and how far its middle stands off its face's middle, as
/// a share of the face's width (toward the east on a north or south face, the north on an east or west face), held so
/// the door and its frame stay on the face.
pub const ROOM_HUT_DOOR_M: [f32; 2] = [1.0, 2.1];
/// `RoomHut::cladding`: where clamp() puts a colour it cannot read, a light grey paint.
pub const ROOM_HUT_CLADDING: [f32; 3] = [0.55, 0.55, 0.52];
pub const ROOM_HUT_DOOR_OFF: f32 = 0.2;

impl RoomHut {
    /// The way out of the face toward `side` (`ROOM_WALL_NAMES`), (east, north).
    pub fn face_out(&self, side: &str) -> [f32; 2] {
        match side {
            "north" => [0.0, 1.0],
            "south" => [0.0, -1.0],
            "east" => [1.0, 0.0],
            _ => [-1.0, 0.0],
        }
    }

    /// Where its door stands: the middle of its foot on its face, metres from the room's middle toward the east and
    /// the north (`ROOM_HUT_DOOR_OFF` off the face's middle), and the way out of that face. What a light over the
    /// door is placed by.
    pub fn door_foot(&self) -> ([f32; 2], [f32; 2]) {
        let out = self.face_out(&self.door);
        // (along the face: its width across a north or south face, its depth across an east or west one)
        let face = if out[0] == 0.0 { self.width_m } else { self.depth_m };
        let off = (ROOM_HUT_DOOR_OFF * face).min((0.5 * face - 0.5 * ROOM_HUT_DOOR_M[0] - 0.15).max(0.0));
        let (half_w, half_d) = (0.5 * self.width_m, 0.5 * self.depth_m);
        let foot = if out[0] == 0.0 { [self.east_m + off, self.north_m + out[1] * half_d] } else { [self.east_m + out[0] * half_w, self.north_m + off] };
        (foot, out)
    }

    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = RoomHut::default();
        f.range(prefix, "east_m", &mut self.east_m, ROOM_HUT_PLACE_RANGE.0, ROOM_HUT_PLACE_RANGE.1, d.east_m);
        f.range(prefix, "north_m", &mut self.north_m, ROOM_HUT_PLACE_RANGE.0, ROOM_HUT_PLACE_RANGE.1, d.north_m);
        f.range(prefix, "width_m", &mut self.width_m, ROOM_HUT_SIZE_RANGE.0, ROOM_HUT_SIZE_RANGE.1, d.width_m);
        f.range(prefix, "depth_m", &mut self.depth_m, ROOM_HUT_SIZE_RANGE.0, ROOM_HUT_SIZE_RANGE.1, d.depth_m);
        f.range(prefix, "height_m", &mut self.height_m, ROOM_HUT_HEIGHT_RANGE.0, ROOM_HUT_HEIGHT_RANGE.1, d.height_m);
        f.choice(prefix, "door", &mut self.door, ROOM_WALL_NAMES);
        f.choice(prefix, "louvre", &mut self.louvre, ROOM_WALL_NAMES);
        if let Some(c) = self.cladding.as_mut() {
            f.color(prefix, "cladding", c, 1.0, ROOM_HUT_CLADDING);
        }
    }
}

/// `RoomParams::parapet_m`: the range clamp() keeps (m).
pub const ROOM_PARAPET_RANGE: (f32, f32) = (0.0, 2.0);
/// `RoomParams::roof_m`: the range clamp() keeps (m), a low shed's to a tower's.
pub const ROOM_ROOF_RANGE: (f32, f32) = (2.0, 900.0);
/// `RoomParams::roof_m`: where clamp() puts a NaN height and the roof presets stand: a block's roof, the city at the
/// horizon.
pub const ROOM_ROOF_DEFAULT_M: f32 = 40.0;

/// `RoomOffice::kind`: the office's kind (office/mod.rs `Kind`): an open floor after Ofis, cubicles after Oficina,
/// bench desks after office.blend, and the open floor's room as a server room.
pub const OFFICE_KIND_NAMES: &[&str] = &["open", "cubicles", "bench", "server"];
/// `RoomOffice::fitting`: the ceiling's fittings (office/mod.rs `Fitting`): square LED panels flush in the ceiling,
/// louvre troffers in a tile ceiling, fluorescent battens hung under it.
pub const OFFICE_FITTING_NAMES: &[&str] = &["panels", "troffers", "battens"];
/// `RoomOffice`: the ranges clamp() keeps: the lamps' dimmer, the LED strip's face (cd/m²).
pub const OFFICE_LAMPS_RANGE: (f32, f32) = (0.0, 2.0);
pub const OFFICE_STRIP_RANGE: (f32, f32) = (0.0, 20.0);
/// An office's storeys (`office_storey_m`): the ground floor's height and a storey's over it (m), as the office's
/// harness stands its tower (office_look.rs): its 11th floor 37.2 m over the street.
pub const OFFICE_GROUND_STOREY_M: f32 = 4.2;
pub const OFFICE_STOREY_M: f32 = 3.3;
/// `office_storey_m`'s range of storeys (0: on the street).
pub const OFFICE_STOREY_RANGE: (f32, f32) = (0.0, 60.0);

/// The height over the street of an office's floor on `storey` (0: the street's own level).
pub fn office_storey_m(storey: f32) -> f32 {
    if storey < 0.5 { 0.0 } else { OFFICE_GROUND_STOREY_M + (storey.round() - 1.0) * OFFICE_STOREY_M }
}

/// The storey whose floor stands nearest `floor_m` over the street (`office_storey_m`'s inverse).
pub fn office_storey(floor_m: f32) -> f32 {
    if floor_m < 0.5 * OFFICE_GROUND_STOREY_M { 0.0 } else { (((floor_m - OFFICE_GROUND_STOREY_M) / OFFICE_STOREY_M).round() + 1.0).max(1.0) }
}

/// An office as a studio's room (`RoomParams::office`, plan hdri-integration-3 wiring 3): its kind and the seed its
/// layout is drawn from, and the settings the app gives it over the kind's own (office/mod.rs `Settings::new`; None
/// keeps the kind's): the blinds (the share of every window's glass they cover; None: each window its own by the
/// seed, a server room's shut), the ceiling's fittings, the lamps' dimmer (0 all off), the share of fittings left
/// off, their colour temperature (K) and the LED strip low along the walls (its face, cd/m²; 0 none).
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct RoomOffice {
    pub kind: String,
    pub seed: u32,
    pub blinds: Option<f32>,
    pub fitting: Option<String>,
    pub lamps: Option<f32>,
    pub lamps_off: Option<f32>,
    pub kelvin: Option<f32>,
    pub strip: Option<f32>,
}

impl Default for RoomOffice {
    fn default() -> Self {
        RoomOffice { kind: "open".to_string(), seed: 0, blinds: None, fitting: None, lamps: None, lamps_off: None, kelvin: None, strip: None }
    }
}

impl RoomOffice {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        f.choice(prefix, "kind", &mut self.kind, OFFICE_KIND_NAMES);
        if let Some(fitting) = self.fitting.as_mut() {
            f.choice(prefix, "fitting", fitting, OFFICE_FITTING_NAMES);
        }
        for (name, value, range, fallback) in [
            ("blinds", &mut self.blinds, (0.0, 1.0), 0.0),
            ("lamps", &mut self.lamps, OFFICE_LAMPS_RANGE, 1.0),
            ("lamps_off", &mut self.lamps_off, (0.0, 1.0), 0.0),
            ("kelvin", &mut self.kelvin, KELVIN_RANGE, 4000.0),
            ("strip", &mut self.strip, OFFICE_STRIP_RANGE, 0.0),
        ] {
            if let Some(v) = value.as_mut() {
                f.range(prefix, name, v, range.0, range.1, fallback);
            }
        }
    }

    /// Its kind (`OFFICE_KIND_NAMES`, read loosely).
    pub fn kind(&self) -> crate::office::Kind {
        use crate::office::Kind;
        [Kind::Open, Kind::Cubicles, Kind::Bench, Kind::Server][OFFICE_KIND_NAMES.iter().position(|n| is_choice(&self.kind, n)).unwrap_or(0)]
    }

    /// Its room's size (m: x west to east, y floor to ceiling, z north to south), its kind's.
    pub fn size(&self) -> makepad_draw::Vec3f {
        self.kind().size()
    }
}

/// `RoomColumns`: the ranges clamp() keeps (metres).
pub const ROOM_BAY_RANGE: (f32, f32) = (3.0, 20.0);
pub const ROOM_COLUMN_RANGE: (f32, f32) = (0.2, 1.5);
pub const ROOM_BEAM_RANGE: (f32, f32) = (0.0, 1.5);
pub const ROOM_BAND_RANGE: (f32, f32) = (0.0, 3.0);
/// `RoomParams::puddles`: the range clamp() keeps.
pub const ROOM_PUDDLES_RANGE: (f32, f32) = (0.0, 1.0);
/// `RoomParams::dew`: the range clamp() keeps.
pub const ROOM_DEW_RANGE: (f32, f32) = (0.0, 1.0);
/// `RoomParams::uneven_panels`: the range clamp() keeps.
pub const ROOM_UNEVEN_RANGE: (f32, f32) = (0.0, 1.0);

/// The structure of a parking deck (`RoomParams::columns`): square concrete columns from the floor to the ceiling on
/// a grid of bays (an aisle runs through the room's middle both ways, so the grid's lines lie half a bay off it),
/// downstand beams over the column lines, and a painted band along the foot of the columns and the walls. The
/// columns are of the walls' material and colour, the beams of the ceiling's; they hide what stands behind them (a
/// light too, `Room::hides`), the floor's mirror shows them, and daylight through an opening is cut by them.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct RoomColumns {
    /// ROOM_BAY_RANGE: the bays between the columns' centres, across the room (east to west) and along it (north to
    /// south).
    pub bay_x_m: f32,
    pub bay_z_m: f32,
    /// ROOM_COLUMN_RANGE: a column's side.
    pub size_m: f32,
    /// ROOM_BEAM_RANGE: how deep the beams over the column lines hang under the ceiling (the ones across the room;
    /// the ones along it hang 0.6 of that); 0: none.
    pub beam_m: f32,
    /// ROOM_BAND_RANGE: the painted band's height up the columns and the walls (0: none), and its paint's albedo.
    pub band_m: f32,
    pub band: [f32; 3],
    /// ROOM_LEVEL_RANGE: the deck's level, painted in the band's colour as a mark on the walls ("P" and the level)
    /// with each column's bay number stencilled on its faces; None: no marks.
    pub level: Option<i32>,
}

/// `RoomColumns::level`: the range clamp() keeps.
pub const ROOM_LEVEL_RANGE: (i32, i32) = (-9, 99);

impl Default for RoomColumns {
    fn default() -> Self {
        RoomColumns { bay_x_m: 8.0, bay_z_m: 8.0, size_m: 0.6, beam_m: 0.5, band_m: 1.1, band: [0.2, 0.27, 0.17], level: None }
    }
}

#[cfg(test)]
mod room_columns_tests {
    use super::*;

    #[test]
    fn the_columns_and_the_puddles_clamp_and_round_trip() {
        let mut p = HdriParams::default();
        p.studio.room = Some(RoomParams {
            columns: Some(RoomColumns { bay_x_m: 1.0, bay_z_m: 90.0, size_m: f32::NAN, beam_m: -1.0, band_m: 9.0, band: [2.0, -1.0, 0.5], level: Some(-20) }),
            puddles: Some(3.0),
            ..RoomParams::default()
        });
        let changed = p.clamp();
        assert!(!changed.is_empty());
        let room = p.studio.room.clone().unwrap();
        let d = RoomColumns::default();
        assert_eq!(
            room.columns,
            Some(RoomColumns { bay_x_m: ROOM_BAY_RANGE.0, bay_z_m: ROOM_BAY_RANGE.1, size_m: d.size_m, beam_m: 0.0, band_m: ROOM_BAND_RANGE.1, band: [1.0, 0.0, 0.5], level: Some(ROOM_LEVEL_RANGE.0) })
        );
        assert_eq!(room.puddles, Some(1.0));
        assert!(p.clone().clamp().is_empty(), "clamped once, it holds");
        // saved and read back the same; a file from before them reads as a room without them
        let back = HdriParams::from_json(&p.serialize_json()).unwrap();
        assert_eq!(back.studio.room, p.studio.room);
        let mut before = p.clone();
        let old = before.studio.room.as_mut().unwrap();
        (old.columns, old.puddles) = (None, None);
        let text = before.serialize_json();
        assert!(!text.contains("columns") && !text.contains("puddles"), "{text}");
        assert_eq!(HdriParams::from_json(&text).unwrap().studio.room, before.studio.room);
        // the level is an Option after every older field: columns without it write no such key and read back without
        let mut unmarked = p.clone();
        unmarked.studio.room.as_mut().unwrap().columns.as_mut().unwrap().level = None;
        let text = unmarked.serialize_json();
        assert!(text.contains("columns") && !text.contains("\"level\""), "{text}");
        assert_eq!(HdriParams::from_json(&text).unwrap().studio.room, unmarked.studio.room);
        // an arch after them: its walls held under the least rise, its east and west walls shut (it may stand on the
        // ground), its columns out; a file from before it reads as the box, and the box writes no such key
        let mut arched = p.clone();
        let room = arched.studio.room.as_mut().unwrap();
        (room.arch, room.sides) = (Some(RoomArch { wall_m: 9.0, ..RoomArch::default() }), Some(RoomSides { north: true, east: true, floor: true, ..RoomSides::default() }));
        assert!(!arched.clamp().is_empty());
        let room = arched.studio.room.clone().unwrap();
        assert_eq!(room.arch, Some(RoomArch { wall_m: room.height_m - ROOM_ARCH_RISE_RANGE.0 * room.width_m, ..RoomArch::default() }));
        assert_eq!((room.sides, room.columns.is_none()), (Some(RoomSides { north: true, floor: true, ..RoomSides::default() }), true));
        assert!(arched.clone().clamp().is_empty(), "clamped once, it holds");
        assert_eq!(HdriParams::from_json(&arched.serialize_json()).unwrap().studio.room, arched.studio.room);
        assert!(!p.serialize_json().contains("\"arch\""));
        // a hangar's steel and skylights after its walls: held in their ranges, written and read back
        let mut steel = arched.clone();
        let arch = steel.studio.room.as_mut().unwrap().arch.as_mut().unwrap();
        arch.rib_bay_m = Some(0.5);
        arch.rib_depth_m = Some(9.0);
        arch.rib_color = Some([1.5, 0.5, -1.0]);
        arch.purlin_m = Some(1.5);
        arch.girder_m = Some(f32::NAN);
        arch.slab_joint_m = Some(0.2);
        arch.skylights = Some(RoomSkylights { at: 2.0, along_m: 3.6, round_m: 2.6, glass: 0.5, tint: [1.0, 0.9, 0.6] });
        assert_eq!(steel.clamp(), ["studio.room.arch.rib_bay_m", "studio.room.arch.rib_depth_m", "studio.room.arch.rib_color", "studio.room.arch.girder_m", "studio.room.arch.slab_joint_m", "studio.room.arch.skylights.at"]);
        let arch = steel.studio.room.clone().unwrap().arch.unwrap();
        assert_eq!((arch.rib_bay_m, arch.rib_color, arch.girder_m, arch.slab_joint_m, arch.skylights.as_ref().map(|s| s.at)), (Some(ROOM_RIB_BAY_RANGE.0), Some([1.0, 0.5, 0.0]), Some(1.2), Some(ROOM_SLAB_JOINT_RANGE.0), Some(1.0)));
        assert!(arch.rib_depth_m.is_some_and(|d| d <= ROOM_RIB_DEPTH_RANGE.1));
        assert!(steel.clone().clamp().is_empty(), "clamped once, it holds");
        assert_eq!(HdriParams::from_json(&steel.serialize_json()).unwrap().studio.room, steel.studio.room);
    }

    #[test]
    fn the_open_ceiling_the_parapet_and_the_roof_clamp_and_round_trip() {
        let mut p = HdriParams::default();
        p.studio.room = Some(RoomParams {
            sides: Some(RoomSides { ceiling: Some(true), ..RoomSides::default() }),
            parapet_m: Some(9.0),
            roof_m: Some(f32::NAN),
            parapet_wall_m: Some(f32::NAN),
            huts: Some(vec![RoomHut { east_m: 99.0, width_m: 0.0, height_m: 20.0, door: " West ".to_string(), louvre: "up".to_string(), cladding: Some([1.5, f32::NAN, 0.4]), ..RoomHut::default() }]),
            plant: Some(vec![RoomPlant { kind: " Mast ".to_string(), north_m: -99.0, facing: "up".to_string(), count: 40, length_m: f32::NAN, ..RoomPlant::default() }]),
            bays: Some(RoomBays { aisles: "diagonal".to_string(), aisle_m: 1.0, stall_w_m: 9.0, line_m: f32::NAN, paint: [2.0, -1.0, 0.5], drains_m: -3.0, used: 4.0, ..RoomBays::default() }),
            dew: Some(1.7),
            ..RoomParams::default()
        });
        assert!(!p.clamp().is_empty());
        let room = p.studio.room.clone().unwrap();
        assert_eq!((room.parapet_m, room.roof_m), (Some(ROOM_PARAPET_RANGE.1), Some(ROOM_ROOF_DEFAULT_M)));
        assert_eq!(room.parapet_wall_m, Some(ROOM_PARAPET_WALL_RANGE.0));
        let cladding = Some([1.0, ROOM_HUT_CLADDING[1], 0.4]);
        let hut = RoomHut { east_m: ROOM_HUT_PLACE_RANGE.1, width_m: ROOM_HUT_SIZE_RANGE.0, height_m: ROOM_HUT_HEIGHT_RANGE.1, door: "west".to_string(), louvre: "north".to_string(), cladding, ..RoomHut::default() };
        assert_eq!(room.huts, Some(vec![hut.clone()]));
        let piece = RoomPlant { kind: "mast".to_string(), north_m: ROOM_HUT_PLACE_RANGE.0, facing: "north".to_string(), count: ROOM_PLANT_COUNT_RANGE.1, length_m: RoomPlant::default().length_m, ..RoomPlant::default() };
        assert_eq!(room.plant, Some(vec![piece]));
        let bays = room.bays.clone().unwrap();
        assert!(bays.north_south() && bays.aisles == "north_south", "{bays:?}");
        assert_eq!((bays.aisle_m, bays.stall_w_m, bays.line_m), (ROOM_BAYS_AISLE_RANGE.0, ROOM_BAYS_STALL_WIDTH_RANGE.1, RoomBays::default().line_m));
        assert_eq!((bays.paint, bays.drains_m, bays.used), ([1.0, 0.0, 0.5], 0.0, 1.0));
        assert_eq!(room.dew, Some(ROOM_DEW_RANGE.1));
        // the door stands on its face, its frame clear of the face's ends, and a light over it is placed from the same
        let ([east, north], out) = hut.door_foot();
        assert_eq!((east, out), (hut.east_m - 0.5 * hut.width_m, [-1.0, 0.0]));
        assert!((north - hut.north_m).abs() + 0.5 * ROOM_HUT_DOOR_M[0] <= 0.5 * hut.depth_m - 0.15, "{north}");
        assert!(room.open_ceiling() && room.is_hybrid());
        assert_eq!(room.roof_eye(), Some(ROOM_ROOF_DEFAULT_M + room.camera_height_m));
        assert!(p.clone().clamp().is_empty(), "clamped once, it holds");
        let back = HdriParams::from_json(&p.serialize_json()).unwrap();
        assert_eq!(back.studio.room, p.studio.room);
        // a file from before them writes no such keys and reads back as a closed room on the street
        let mut before = p.clone();
        let old = before.studio.room.as_mut().unwrap();
        (old.sides, old.parapet_m, old.roof_m, old.parapet_wall_m, old.huts, old.plant, old.bays, old.dew) = (Some(RoomSides::default()), None, None, None, None, None, None, None);
        let text = before.serialize_json();
        assert!(!text.contains("\"ceiling\":true"), "{text}");
        assert!(!text.contains("parapet_m") && !text.contains("roof_m") && !text.contains("parapet_wall_m") && !text.contains("huts"), "{text}");
        assert!(!text.contains("plant") && !text.contains("bays") && !text.contains("\"dew\""), "{text}");
        let read = HdriParams::from_json(&text).unwrap().studio.room.unwrap();
        assert_eq!(Some(read.clone()), before.studio.room);
        assert!(!read.open_ceiling() && read.roof_eye().is_none() && !read.is_hybrid());
        // a room standing on the ground is no roof
        let mut grounded = room.clone();
        grounded.sides = Some(RoomSides { floor: true, ceiling: Some(true), ..RoomSides::default() });
        assert_eq!(grounded.roof_eye(), None);
    }
}

impl RoomColumns {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = RoomColumns::default();
        f.range(prefix, "bay_x_m", &mut self.bay_x_m, ROOM_BAY_RANGE.0, ROOM_BAY_RANGE.1, d.bay_x_m);
        f.range(prefix, "bay_z_m", &mut self.bay_z_m, ROOM_BAY_RANGE.0, ROOM_BAY_RANGE.1, d.bay_z_m);
        f.range(prefix, "size_m", &mut self.size_m, ROOM_COLUMN_RANGE.0, ROOM_COLUMN_RANGE.1, d.size_m);
        f.range(prefix, "beam_m", &mut self.beam_m, ROOM_BEAM_RANGE.0, ROOM_BEAM_RANGE.1, d.beam_m);
        f.range(prefix, "band_m", &mut self.band_m, ROOM_BAND_RANGE.0, ROOM_BAND_RANGE.1, d.band_m);
        f.color(prefix, "band", &mut self.band, 1.0, d.band);
        if let Some(level) = &mut self.level {
            f.int(prefix, "level", level, ROOM_LEVEL_RANGE.0, ROOM_LEVEL_RANGE.1);
        }
    }
}

/// `RoomParams::floor_material`, `wall_material`, `ceiling_material`: what a surface is made of; "none" is its flat
/// colour. Any surface takes any of them (a brick floor, a plank wall), though each is drawn for its usual place.
pub const ROOM_MATERIAL_NAMES: &[&str] = &[
    "none", "plaster", "brick", "painted_brick", "form_concrete", "polished_concrete", "terrazzo", "epoxy", "planks", "herringbone", "chevron",
    "basket_weave", "corrugated", "pavers", "stone_slabs", "deck_concrete",
];
/// `RoomParams::wear`: what None stands for, and the range clamp() keeps.
pub const ROOM_WEAR_DEFAULT: f32 = 0.3;
pub const ROOM_WEAR_RANGE: (f32, f32) = (0.0, 1.0);

/// `RoomWindow::wall`: the walls a real window can stand in, as `RoomParams::open`
/// orders them (north is the back wall at azimuth 0, south the one behind the
/// camera, east at azimuth 90, west at 270).
pub const ROOM_WALL_NAMES: &[&str] = &["north", "south", "east", "west"];

/// Which sides of a room stand open (`RoomParams::sides`): each wall, and the
/// floor (the room then stands on the scene's ground).
#[derive(Clone, Copy, Debug, Default, PartialEq, SerJson, DeJson)]
pub struct RoomSides {
    pub north: bool,
    pub south: bool,
    pub east: bool,
    pub west: bool,
    pub floor: bool,
    /// The ceiling stands open to the sky (a roof, with the walls a parapet: `RoomParams::parapet_m`). None: closed,
    /// as a file saved before it reads.
    pub ceiling: Option<bool>,
}

/// A real window (`RoomParams::windows`): a rectangle open in one of the
/// room's closed walls, its frame and its bars (the panes' mullions) left as
/// wall. The outside shows through its panes and lights the room through them.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct RoomWindow {
    /// The wall it stands in (`ROOM_WALL_NAMES`).
    pub wall: String,
    /// -30..=30 m: its middle along the wall from the wall's middle (toward
    /// the east on the north and south walls, toward the north on the east and
    /// west walls).
    pub along_m: f32,
    /// 0..=19 m: its sill above the floor; 0.2..=60 m wide, 0.2..=20 m high
    /// (held inside its wall).
    pub sill_m: f32,
    pub width_m: f32,
    pub height_m: f32,
    /// 1..=12 panes across and up, the frame and the bars between them
    /// 0..=0.5 m wide.
    pub panes_x: u32,
    pub panes_y: u32,
    pub frame_m: f32,
    /// 0..=1 m: the wall's thickness round the window, its reveal (the jambs,
    /// the head and the sill as the wall's depth), the frame set into it.
    /// None: ROOM_WINDOW_DEPTH_M.
    pub depth_m: Option<f32>,
    /// 0..=1: the glass in its panes, 1 clear glass that mirrors the room at
    /// its Fresnel share (4 % straight on), 0 an open hole. None: 1.
    pub glass: Option<f32>,
    /// The window light (a fake window) it was made real from, by name, so it
    /// can be made fake again (the light comes back on); None for one of its own.
    pub from_light: Option<String>,
    /// How its panes are held (`WINDOW_STYLE_NAMES`): "grid" one frame and
    /// even bars (what a window had before styles, and None), "sash" two
    /// sliding sashes (the upper of `panes_x` x `panes_y`, the lower of
    /// `lower_panes_x` x `lower_panes_y`) meeting on a thicker rail, "casement"
    /// side-hinged leaves (`leaves`, two by default) on a mullion, each of
    /// `panes_x` x `panes_y`, "steel" a thin steel frame of many tall panes.
    /// The fields after `from_light` are all None in a file saved before
    /// them, which then draws as before.
    pub style: Option<String>,
    /// Its head (`WINDOW_TOP_NAMES`): "flat" (None), a "segmental" arch
    /// `rise_m` high or a "round" one (a half circle). The arch cuts the
    /// opening, its reveal and its frame along the curve.
    pub top: Option<String>,
    /// 0.02..=10 m: a segmental arch's rise over its springing, held under half
    /// the width. None: WINDOW_RISE_DEFAULT_M.
    pub rise_m: Option<f32>,
    /// 1..=12: a sash window's lower sash panes across and up. None: one pane.
    pub lower_panes_x: Option<u32>,
    pub lower_panes_y: Option<u32>,
    /// What stands round it on the wall's room face (`WINDOW_SURROUND_NAMES`):
    /// "none" (None), "plain" (a projecting sill and a lintel band) or
    /// "classical" (pilasters with brackets under a cornice cap, a sill and,
    /// under a window, a panelled apron).
    pub surround: Option<String>,
    /// 0..=0.5 m: how far its sill and its lintel band (or cornice) stand out
    /// of the wall into the room. None: WINDOW_SILL_OUT_M and WINDOW_LINTEL_OUT_M.
    pub sill_out_m: Option<f32>,
    pub lintel_out_m: Option<f32>,
    /// It is a door: its opening runs down to the floor (its sill is 0
    /// whatever `sill_m` says), closed by `leaves` (1..=2) of the `leaf` kind
    /// (`DOOR_LEAF_NAMES`, "panelled" when None), with a glazed transom
    /// `transom_m` (0..=2 m, None 0: none) high over them.
    pub door: Option<bool>,
    pub leaves: Option<u32>,
    pub leaf: Option<String>,
    pub transom_m: Option<f32>,
    /// What the rules pick within the kit's ranges (the surround's sizes, a
    /// door's panels): windows of one seed are one building's set. None: 0.
    pub seed: Option<u32>,
    /// Albedo 0..=1 per channel: the frame's and the bars' paint (None: the
    /// style's, white, a steel window's grey), the surround's (None: the
    /// wall's) and a door's leaves (None: the leaf's, the frame's paint for a
    /// panelled or glazed leaf).
    pub frame_color: Option<[f32; 3]>,
    pub surround_color: Option<[f32; 3]>,
    pub door_color: Option<[f32; 3]>,
}

impl Default for RoomWindow {
    /// A 3 m wide, 2 m high window of 3 x 2 panes in the back wall, its sill
    /// at 0.9 m, with an 8 cm frame and bars.
    fn default() -> Self {
        RoomWindow {
            wall: "north".to_string(),
            along_m: 0.0,
            sill_m: 0.9,
            width_m: 3.0,
            height_m: 2.0,
            panes_x: 3,
            panes_y: 2,
            frame_m: 0.08,
            depth_m: None,
            glass: None,
            from_light: None,
            style: None,
            top: None,
            rise_m: None,
            lower_panes_x: None,
            lower_panes_y: None,
            surround: None,
            sill_out_m: None,
            lintel_out_m: None,
            door: None,
            leaves: None,
            leaf: None,
            transom_m: None,
            seed: None,
            frame_color: None,
            surround_color: None,
            door_color: None,
        }
    }
}

/// `RoomWindow::depth_m` when it has none: a brick wall's 25 cm.
pub const ROOM_WINDOW_DEPTH_M: f32 = 0.25;

/// `RoomWindow::style`, `top`, `surround` and `leaf`, in the panel's order.
pub const WINDOW_STYLE_NAMES: &[&str] = &["grid", "sash", "casement", "steel"];
pub const WINDOW_TOP_NAMES: &[&str] = &["flat", "segmental", "round"];
pub const WINDOW_SURROUND_NAMES: &[&str] = &["none", "plain", "classical"];
pub const DOOR_LEAF_NAMES: &[&str] = &["panelled", "glazed", "flush", "shutter"];
/// The building kits `RoomWindow::with_kit` picks a consistent set from.
pub const WINDOW_KIT_NAMES: &[&str] = &["victorian", "factory", "modern"];

/// `RoomWindow::rise_m`, `sill_out_m`, `lintel_out_m` when None, metres.
pub const WINDOW_RISE_DEFAULT_M: f32 = 0.4;
pub const WINDOW_SILL_OUT_M: f32 = 0.06;
pub const WINDOW_LINTEL_OUT_M: f32 = 0.05;
/// The ranges clamp() holds them to.
pub const WINDOW_RISE_RANGE: (f32, f32) = (0.02, 10.0);
pub const WINDOW_OUT_RANGE: (f32, f32) = (0.0, 0.5);
pub const WINDOW_TRANSOM_RANGE: (f32, f32) = (0.0, 2.0);
pub const DOOR_LEAVES_RANGE: (u32, u32) = (1, 2);

/// Typed view of `RoomWindow::style`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowStyle {
    Grid,
    Sash,
    Casement,
    Steel,
}

/// Typed view of `RoomWindow::top`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowTop {
    Flat,
    Segmental,
    Round,
}

/// Typed view of `RoomWindow::surround`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowSurround {
    None,
    Plain,
    Classical,
}

/// Typed view of `RoomWindow::leaf`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoorLeaf {
    Panelled,
    Glazed,
    Flush,
    Shutter,
}

/// A building's set of windows and doors (`RoomWindow::with_kit`): after
/// the two facade kits the owner chose (an apartment block's sash windows
/// and panelled doors in a black classical surround; a factory's arched
/// steel windows, flush steel doors and a roller shutter in concrete) and a
/// modern one (white casements and a glazed door).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowKit {
    Victorian,
    Factory,
    Modern,
}

impl WindowKit {
    /// A kit by name (`WINDOW_KIT_NAMES`, read loosely).
    pub fn named(name: &str) -> Option<WindowKit> {
        [WindowKit::Victorian, WindowKit::Factory, WindowKit::Modern].into_iter().zip(WINDOW_KIT_NAMES).find(|(_, n)| is_choice(name, n)).map(|(kit, _)| kit)
    }
}

/// A seed's value at `salt` in 0..1 (the same for the same seed and salt).
pub fn window_rule(seed: u32, salt: u32) -> f32 {
    let mut h = seed.wrapping_mul(0x9E37_79B1) ^ salt.wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h >> 8) as f32 / (1u32 << 24) as f32
}

/// `lo..hi` at the seed's value for `salt`.
fn rule_in(seed: u32, salt: u32, lo: f32, hi: f32) -> f32 {
    lo + (hi - lo) * window_rule(seed, salt)
}

impl RoomWindow {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = RoomWindow::default();
        f.choice(prefix, "wall", &mut self.wall, ROOM_WALL_NAMES);
        f.range(prefix, "along_m", &mut self.along_m, -30.0, 30.0, d.along_m);
        f.range(prefix, "sill_m", &mut self.sill_m, 0.0, 19.0, d.sill_m);
        f.range(prefix, "width_m", &mut self.width_m, 0.2, 60.0, d.width_m);
        f.range(prefix, "height_m", &mut self.height_m, 0.2, 20.0, d.height_m);
        f.int(prefix, "panes_x", &mut self.panes_x, 1, 12);
        f.int(prefix, "panes_y", &mut self.panes_y, 1, 12);
        f.range(prefix, "frame_m", &mut self.frame_m, 0.0, 0.5, d.frame_m);
        if let Some(depth) = self.depth_m.as_mut() {
            f.range(prefix, "depth_m", depth, 0.0, 1.0, ROOM_WINDOW_DEPTH_M);
        }
        if let Some(glass) = self.glass.as_mut() {
            f.range(prefix, "glass", glass, 0.0, 1.0, 1.0);
        }
        if let Some(style) = self.style.as_mut() {
            f.choice(prefix, "style", style, WINDOW_STYLE_NAMES);
        }
        if let Some(top) = self.top.as_mut() {
            f.choice(prefix, "top", top, WINDOW_TOP_NAMES);
        }
        if let Some(rise) = self.rise_m.as_mut() {
            f.range(prefix, "rise_m", rise, WINDOW_RISE_RANGE.0, WINDOW_RISE_RANGE.1, WINDOW_RISE_DEFAULT_M);
        }
        if let Some(n) = self.lower_panes_x.as_mut() {
            f.int(prefix, "lower_panes_x", n, 1, 12);
        }
        if let Some(n) = self.lower_panes_y.as_mut() {
            f.int(prefix, "lower_panes_y", n, 1, 12);
        }
        if let Some(surround) = self.surround.as_mut() {
            f.choice(prefix, "surround", surround, WINDOW_SURROUND_NAMES);
        }
        if let Some(out) = self.sill_out_m.as_mut() {
            f.range(prefix, "sill_out_m", out, WINDOW_OUT_RANGE.0, WINDOW_OUT_RANGE.1, WINDOW_SILL_OUT_M);
        }
        if let Some(out) = self.lintel_out_m.as_mut() {
            f.range(prefix, "lintel_out_m", out, WINDOW_OUT_RANGE.0, WINDOW_OUT_RANGE.1, WINDOW_LINTEL_OUT_M);
        }
        if let Some(n) = self.leaves.as_mut() {
            f.int(prefix, "leaves", n, DOOR_LEAVES_RANGE.0, DOOR_LEAVES_RANGE.1);
        }
        if let Some(leaf) = self.leaf.as_mut() {
            f.choice(prefix, "leaf", leaf, DOOR_LEAF_NAMES);
        }
        if let Some(transom) = self.transom_m.as_mut() {
            f.range(prefix, "transom_m", transom, WINDOW_TRANSOM_RANGE.0, WINDOW_TRANSOM_RANGE.1, 0.0);
        }
        if let Some(c) = self.frame_color.as_mut() {
            f.color(prefix, "frame_color", c, 1.0, WINDOW_WHITE);
        }
        if let Some(c) = self.surround_color.as_mut() {
            f.color(prefix, "surround_color", c, 1.0, WINDOW_WHITE);
        }
        if let Some(c) = self.door_color.as_mut() {
            f.color(prefix, "door_color", c, 1.0, WINDOW_WHITE);
        }
    }

    /// Its wall's index in `ROOM_WALL_NAMES` (`RoomParams::open`'s order), read loosely.
    pub fn wall_index(&self) -> usize {
        ROOM_WALL_NAMES.iter().position(|name| is_choice(&self.wall, name)).unwrap_or(0)
    }

    /// `style` read loosely: Grid when None or unknown.
    pub fn style(&self) -> WindowStyle {
        let at = self.style.as_deref().and_then(|s| WINDOW_STYLE_NAMES.iter().position(|n| is_choice(s, n))).unwrap_or(0);
        [WindowStyle::Grid, WindowStyle::Sash, WindowStyle::Casement, WindowStyle::Steel][at]
    }

    /// `top` read loosely: Flat when None or unknown.
    pub fn top(&self) -> WindowTop {
        let at = self.top.as_deref().and_then(|s| WINDOW_TOP_NAMES.iter().position(|n| is_choice(s, n))).unwrap_or(0);
        [WindowTop::Flat, WindowTop::Segmental, WindowTop::Round][at]
    }

    /// `surround` read loosely: None when None or unknown.
    pub fn surround(&self) -> WindowSurround {
        let at = self.surround.as_deref().and_then(|s| WINDOW_SURROUND_NAMES.iter().position(|n| is_choice(s, n))).unwrap_or(0);
        [WindowSurround::None, WindowSurround::Plain, WindowSurround::Classical][at]
    }

    /// `leaf` read loosely: Panelled when None or unknown.
    pub fn leaf(&self) -> DoorLeaf {
        let at = self.leaf.as_deref().and_then(|s| DOOR_LEAF_NAMES.iter().position(|n| is_choice(s, n))).unwrap_or(0);
        [DoorLeaf::Panelled, DoorLeaf::Glazed, DoorLeaf::Flush, DoorLeaf::Shutter][at]
    }

    /// It is a door (`door`).
    pub fn is_door(&self) -> bool {
        self.door == Some(true)
    }

    /// The leaves it has: a door's `leaves` (one when None), a casement's
    /// (two when None, one on a window narrower than 80 cm), else one.
    pub fn leaves(&self) -> u32 {
        let default = if !self.is_door() && self.style() == WindowStyle::Casement && self.width_m >= 0.8 { 2 } else { 1 };
        self.leaves.unwrap_or(default).clamp(DOOR_LEAVES_RANGE.0, DOOR_LEAVES_RANGE.1)
    }

    /// A segmental arch's rise (`rise_m`, WINDOW_RISE_DEFAULT_M when None).
    pub fn rise(&self) -> f32 {
        self.rise_m.unwrap_or(WINDOW_RISE_DEFAULT_M)
    }

    /// The glazed transom over a door's leaves, metres (0: none).
    pub fn transom(&self) -> f32 {
        self.transom_m.unwrap_or(0.0)
    }

    pub fn seed(&self) -> u32 {
        self.seed.unwrap_or(0)
    }

    /// How far its sill and its lintel band stand out of the wall.
    pub fn sill_out(&self) -> f32 {
        self.sill_out_m.unwrap_or(WINDOW_SILL_OUT_M)
    }

    pub fn lintel_out(&self) -> f32 {
        self.lintel_out_m.unwrap_or(WINDOW_LINTEL_OUT_M)
    }

    /// The paint of its frame and bars: `frame_color`, or its style's.
    pub fn frame_paint(&self) -> [f32; 3] {
        self.frame_color.unwrap_or(if self.style() == WindowStyle::Steel { WINDOW_STEEL } else { WINDOW_WHITE })
    }

    /// The paint of a door's leaves: `door_color`, or its leaf's (the frame's for a panelled or glazed one).
    pub fn door_paint(&self) -> [f32; 3] {
        self.door_color.unwrap_or(match self.leaf() {
            DoorLeaf::Panelled | DoorLeaf::Glazed => self.frame_paint(),
            DoorLeaf::Flush => WINDOW_FLUSH_STEEL,
            DoorLeaf::Shutter => WINDOW_SHUTTER,
        })
    }

    /// It draws as a window did before styles: a grid with a flat head,
    /// no surround, not a door (then `room::Room` keeps its old path).
    pub fn is_plain(&self) -> bool {
        self.style() == WindowStyle::Grid && self.top() == WindowTop::Flat && self.surround() == WindowSurround::None && !self.is_door()
    }

    /// The window (or, `door`, the door) of `kit`'s set for `seed`, in its
    /// place and at its size: the style, the head, the pane counts (each pane
    /// about as big as the kit's, the same for every window of the seed), the
    /// frame, the surround and the colours, chosen within the kit's ranges
    /// from the seed alone, so every window and door of one seed in a room is
    /// one building's set. A door keeps `leaves` and `leaf` when they are set.
    pub fn with_kit(mut self, kit: WindowKit, seed: u32, door: bool) -> RoomWindow {
        self.seed = Some(seed);
        self.door = if door { Some(true) } else { None };
        if door {
            self.sill_m = 0.0;
        }
        let r = |salt: u32| window_rule(seed, salt);
        let across = |pane: f32, width: f32| ((width / pane).round() as u32).clamp(1, 12);
        match kit {
            WindowKit::Victorian => {
                // an upper sash of small panes about 25 cm across and two or three up over one big pane
                self.style = Some("sash".to_string());
                self.top = Some(if r(1) < 0.25 { "segmental" } else { "flat" }.to_string());
                self.rise_m = Some((0.1 * self.width_m).clamp(WINDOW_RISE_RANGE.0, WINDOW_RISE_RANGE.1));
                self.panes_x = across(rule_in(seed, 2, 0.24, 0.3), self.width_m).clamp(2, 4);
                self.panes_y = if r(3) < 0.7 { 2 } else { 3 };
                self.lower_panes_x = Some(1);
                self.lower_panes_y = Some(1);
                self.frame_m = rule_in(seed, 4, 0.055, 0.065);
                self.surround = Some("classical".to_string());
                self.sill_out_m = Some(rule_in(seed, 5, 0.07, 0.09));
                self.lintel_out_m = Some(rule_in(seed, 6, 0.14, 0.18));
                // the kit's near-black paint, now and then a deep green; the door black, green or oxblood
                let paint = if r(7) < 0.75 { [0.1, 0.1, 0.105] } else { [0.06, 0.13, 0.095] };
                self.frame_color = Some(paint);
                self.surround_color = Some(paint);
                self.door_color = Some([[0.06, 0.06, 0.065], [0.06, 0.14, 0.1], [0.3, 0.08, 0.06]][(r(8) * 3.0) as usize % 3]);
                if door {
                    (self.style, self.top, self.rise_m, self.lower_panes_x, self.lower_panes_y) = (None, None, None, None, None);
                    self.leaves.get_or_insert(if self.width_m >= 1.4 { 2 } else { 1 });
                    self.leaf.get_or_insert_with(|| "panelled".to_string());
                    self.transom_m = Some(rule_in(seed, 9, 0.22, 0.3));
                }
            }
            WindowKit::Factory => {
                // steel panes about 22 cm across and 35 up, a segmental head, on a concrete sill under a lintel
                self.style = Some("steel".to_string());
                self.top = Some("segmental".to_string());
                self.rise_m = Some((rule_in(seed, 1, 0.09, 0.13) * self.width_m).clamp(WINDOW_RISE_RANGE.0, WINDOW_RISE_RANGE.1));
                self.panes_x = across(rule_in(seed, 2, 0.28, 0.34), self.width_m);
                self.panes_y = across(rule_in(seed, 3, 0.42, 0.52), self.height_m);
                self.frame_m = rule_in(seed, 4, 0.03, 0.04);
                self.surround = Some("plain".to_string());
                self.sill_out_m = Some(rule_in(seed, 5, 0.06, 0.09));
                self.lintel_out_m = Some(rule_in(seed, 6, 0.04, 0.07));
                self.frame_color = Some(WINDOW_STEEL);
                self.surround_color = Some([0.4, 0.39, 0.37]);
                self.door_color = None;
                if door {
                    (self.style, self.top, self.rise_m) = (None, None, None);
                    self.leaves.get_or_insert(if self.width_m >= 1.3 { 2 } else { 1 });
                    self.leaf.get_or_insert_with(|| "flush".to_string());
                    self.door_color = Some(if self.leaf() == DoorLeaf::Shutter { WINDOW_SHUTTER } else { WINDOW_FLUSH_STEEL });
                    self.transom_m = None;
                }
            }
            WindowKit::Modern => {
                // white casements of one pane a leaf (now and then a top light), a slim plain surround
                self.style = Some("casement".to_string());
                self.top = None;
                self.panes_x = 1;
                self.panes_y = if r(3) < 0.3 { 2 } else { 1 };
                self.frame_m = rule_in(seed, 4, 0.065, 0.08);
                self.surround = Some("plain".to_string());
                self.sill_out_m = Some(rule_in(seed, 5, 0.03, 0.05));
                self.lintel_out_m = Some(0.0);
                self.frame_color = Some([0.86, 0.86, 0.84]);
                self.surround_color = None;
                self.door_color = Some(if r(8) < 0.5 { [0.86, 0.86, 0.84] } else { [0.08, 0.085, 0.09] });
                if door {
                    self.style = None;
                    self.leaves.get_or_insert(1);
                    self.leaf.get_or_insert_with(|| "glazed".to_string());
                    self.transom_m = None;
                }
            }
        }
        self.clamped()
    }
}

/// The paints a window's parts take when they have no colour of their own:
/// a white frame, a steel window's grey, a flush steel door's and a roller
/// shutter's.
pub const WINDOW_WHITE: [f32; 3] = [0.78, 0.78, 0.76];
pub const WINDOW_STEEL: [f32; 3] = [0.3, 0.31, 0.32];
pub const WINDOW_FLUSH_STEEL: [f32; 3] = [0.42, 0.41, 0.37];
pub const WINDOW_SHUTTER: [f32; 3] = [0.07, 0.075, 0.08];

/// Plan P3: a road on a room's floor (`RoomParams::road`), a tunnel's: dark
/// asphalt with lanes, solid edge lines and dashed lines between the lanes.
/// It runs along the room's long side (north to south when the room is at
/// least as deep as it is wide, else east to west), centred on the room's
/// middle line; the floor beside it keeps the room's own floor colour, gloss
/// and roughness. A road wider than the room is cut off by its walls.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct RoadParams {
    /// `ROAD_LANES_RANGE` lanes, each 2..=5 m wide.
    pub lanes: u32,
    pub lane_width_m: f32,
    /// The asphalt's albedo, 0..=1 per channel, and 0..=1 how much it varies
    /// (patches and wear, a few metres across).
    pub asphalt: [f32; 3],
    pub variation: f32,
    /// 0..=1: how much the road mirrors (a wet road high) and how blurred
    /// that is, as the floor's `floor_gloss` and `floor_roughness`; the paint
    /// on it takes the same.
    pub gloss: f32,
    pub roughness: f32,
    /// The paint: its lines 0.05..=0.5 m wide, its albedo 0..=1.
    pub line_width_m: f32,
    pub paint: f32,
    /// A solid line along each edge of the road.
    pub edge_lines: bool,
    /// The lines between the lanes: dashes 0.5..=30 m long with gaps of
    /// 0..=30 m between them (0: a solid line).
    pub dash_m: f32,
    pub gap_m: f32,
}

impl Default for RoadParams {
    /// Two 3.5 m lanes of dark, a little uneven asphalt, dry, with 15 cm
    /// white edge lines and 3 m dashes 6 m apart between the lanes.
    fn default() -> Self {
        RoadParams {
            lanes: 2,
            lane_width_m: 3.5,
            asphalt: [0.06, 0.06, 0.065],
            variation: 0.3,
            gloss: 0.1,
            roughness: 0.5,
            line_width_m: 0.15,
            paint: 0.7,
            edge_lines: true,
            dash_m: 3.0,
            gap_m: 6.0,
        }
    }
}

impl RoadParams {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = RoadParams::default();
        f.int(prefix, "lanes", &mut self.lanes, ROAD_LANES_RANGE.0, ROAD_LANES_RANGE.1);
        f.range(prefix, "lane_width_m", &mut self.lane_width_m, 2.0, 5.0, d.lane_width_m);
        f.color(prefix, "asphalt", &mut self.asphalt, 1.0, d.asphalt);
        f.range(prefix, "variation", &mut self.variation, 0.0, 1.0, d.variation);
        f.range(prefix, "gloss", &mut self.gloss, 0.0, 1.0, d.gloss);
        f.range(prefix, "roughness", &mut self.roughness, 0.0, 1.0, d.roughness);
        f.range(prefix, "line_width_m", &mut self.line_width_m, 0.05, 0.5, d.line_width_m);
        f.range(prefix, "paint", &mut self.paint, 0.0, 1.0, d.paint);
        f.range(prefix, "dash_m", &mut self.dash_m, 0.5, 30.0, d.dash_m);
        f.range(prefix, "gap_m", &mut self.gap_m, 0.0, 30.0, d.gap_m);
    }
}

impl Default for RoomParams {
    fn default() -> Self {
        RoomParams {
            width_m: 10.0,
            depth_m: 12.0,
            height_m: 5.0,
            camera_height_m: 1.6,
            offset_x: 0.0,
            offset_z: 0.0,
            cove_m: 0.0,
            cove_walls: "none".to_string(),
            floor: [0.25; 3],
            wall: [0.6; 3],
            ceiling: [0.3; 3],
            floor_gloss: 0.3,
            floor_roughness: 0.3,
            bounce: 1.0,
            stands: true,
            ceiling_grid: false,
            grid_spacing_m: 1.5,
            open_walls: None,
            road: None,
            sides: None,
            windows: None,
            floor_material: None,
            wall_material: None,
            ceiling_material: None,
            wear: None,
            columns: None,
            puddles: None,
            uneven_panels: None,
            arch: None,
            parapet_m: None,
            roof_m: None,
            parapet_wall_m: None,
            huts: None,
            plant: None,
            bays: None,
            dew: None,
            office: None,
        }
    }
}

impl RoomParams {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = RoomParams::default();
        f.range(prefix, "width_m", &mut self.width_m, 2.0, 60.0, d.width_m);
        f.range(prefix, "depth_m", &mut self.depth_m, 2.0, 60.0, d.depth_m);
        f.range(prefix, "height_m", &mut self.height_m, 2.0, 20.0, d.height_m);
        // The camera stays a hand's width under the ceiling and inside the walls (the app's camera map keeps it its
        // place's margin from them, `ROOM_CAMERA_OFFSET_MAX`).
        let top = self.height_m - 0.1;
        f.range(prefix, "camera_height_m", &mut self.camera_height_m, 0.1, top, d.camera_height_m.min(top));
        f.range(prefix, "offset_x", &mut self.offset_x, -ROOM_CAMERA_OFFSET_MAX, ROOM_CAMERA_OFFSET_MAX, d.offset_x);
        f.range(prefix, "offset_z", &mut self.offset_z, -ROOM_CAMERA_OFFSET_MAX, ROOM_CAMERA_OFFSET_MAX, d.offset_z);
        f.range(prefix, "cove_m", &mut self.cove_m, 0.0, 4.0, d.cove_m);
        f.choice(prefix, "cove_walls", &mut self.cove_walls, COVE_WALL_NAMES);
        f.color(prefix, "floor", &mut self.floor, 1.0, d.floor);
        f.color(prefix, "wall", &mut self.wall, 1.0, d.wall);
        f.color(prefix, "ceiling", &mut self.ceiling, 1.0, d.ceiling);
        f.range(prefix, "floor_gloss", &mut self.floor_gloss, 0.0, 1.0, d.floor_gloss);
        f.range(prefix, "floor_roughness", &mut self.floor_roughness, 0.0, 1.0, d.floor_roughness);
        f.range(prefix, "bounce", &mut self.bounce, 0.0, 1.0, d.bounce);
        f.range(prefix, "grid_spacing_m", &mut self.grid_spacing_m, 0.5, 6.0, d.grid_spacing_m);
        if let Some(open) = self.open_walls.as_mut() {
            f.choice(prefix, "open_walls", open, OPEN_WALL_NAMES);
        }
        if let Some(road) = self.road.as_mut() {
            road.clamp_fields(&join_path(prefix, "road"), f);
        }
        if let Some(windows) = self.windows.as_mut() {
            for (i, window) in windows.iter_mut().enumerate() {
                window.clamp_fields(&format!("{}[{}]", join_path(prefix, "windows"), i), f);
            }
        }
        for (name, material) in [("floor_material", &mut self.floor_material), ("wall_material", &mut self.wall_material), ("ceiling_material", &mut self.ceiling_material)] {
            if let Some(m) = material.as_mut() {
                f.choice(prefix, name, m, ROOM_MATERIAL_NAMES);
            }
        }
        if let Some(wear) = self.wear.as_mut() {
            f.range(prefix, "wear", wear, ROOM_WEAR_RANGE.0, ROOM_WEAR_RANGE.1, ROOM_WEAR_DEFAULT);
        }
        if let Some(columns) = self.columns.as_mut() {
            columns.clamp_fields(&join_path(prefix, "columns"), f);
        }
        if let Some(puddles) = self.puddles.as_mut() {
            f.range(prefix, "puddles", puddles, ROOM_PUDDLES_RANGE.0, ROOM_PUDDLES_RANGE.1, 0.0);
        }
        if let Some(uneven) = self.uneven_panels.as_mut() {
            f.range(prefix, "uneven_panels", uneven, ROOM_UNEVEN_RANGE.0, ROOM_UNEVEN_RANGE.1, 0.0);
        }
        if let Some(arch) = self.arch.as_mut() {
            arch.clamp_fields(&join_path(prefix, "arch"), f, self.width_m, self.height_m);
            // the camera a hand's width under the vault where it stands (off the middle the vault is lower)
            let section = crate::arch::ArchSection::new(self.width_m, arch.wall_m, self.height_m);
            let top = (section.roof(self.offset_x * self.width_m) - 0.1).max(0.1);
            f.range(prefix, "camera_height_m", &mut self.camera_height_m, 0.1, top, d.camera_height_m.min(top));
            // only its ends open (a vault has no east or west wall to leave out), and no cove, column or ceiling grid:
            // each is drawn for a flat ceiling; it may stand on the scene's ground (the outside sees it as its prism)
            let sides = self.sides();
            if sides.east || sides.west {
                self.sides = Some(RoomSides { east: false, west: false, ..sides });
                f.push(prefix, "sides");
            }
            // An arched room is never a roof: the vault wins. Its roof is the vault, so its ceiling never stands open
            // (`RoomSides::ceiling`) and its walls never stand only as a parapet (`parapet_m`, `parapet_wall_m`): the
            // side walls stand to the springings and the ends to the outline, as the vault needs them.
            let sides = self.sides();
            if sides.ceiling == Some(true) {
                self.sides = Some(RoomSides { ceiling: Some(false), ..sides });
                f.push(prefix, "sides");
            }
            if self.parapet_m.take().is_some() {
                f.push(prefix, "parapet_m");
            }
            if self.parapet_wall_m.take().is_some() {
                f.push(prefix, "parapet_wall_m");
            }
            if self.cove_m > 0.0 {
                self.cove_m = 0.0;
                f.push(prefix, "cove_m");
            }
            if self.columns.take().is_some() {
                f.push(prefix, "columns");
            }
            if self.ceiling_grid {
                self.ceiling_grid = false;
                f.push(prefix, "ceiling_grid");
            }
        }
        if let Some(parapet) = self.parapet_m.as_mut() {
            f.range(prefix, "parapet_m", parapet, ROOM_PARAPET_RANGE.0, ROOM_PARAPET_RANGE.1, ROOM_PARAPET_RANGE.0);
        }
        if let Some(roof) = self.roof_m.as_mut() {
            f.range(prefix, "roof_m", roof, ROOM_ROOF_RANGE.0, ROOM_ROOF_RANGE.1, ROOM_ROOF_DEFAULT_M);
        }
        if let Some(wall) = self.parapet_wall_m.as_mut() {
            f.range(prefix, "parapet_wall_m", wall, ROOM_PARAPET_WALL_RANGE.0, ROOM_PARAPET_WALL_RANGE.1, ROOM_PARAPET_WALL_RANGE.0);
        }
        if let Some(huts) = self.huts.as_mut() {
            for (i, hut) in huts.iter_mut().enumerate() {
                hut.clamp_fields(&format!("{}[{}]", join_path(prefix, "huts"), i), f);
            }
        }
        if let Some(plant) = self.plant.as_mut() {
            for (i, piece) in plant.iter_mut().enumerate() {
                piece.clamp_fields(&format!("{}[{}]", join_path(prefix, "plant"), i), f);
            }
        }
        if let Some(bays) = self.bays.as_mut() {
            bays.clamp_fields(&join_path(prefix, "bays"), f);
        }
        if let Some(dew) = self.dew.as_mut() {
            f.range(prefix, "dew", dew, ROOM_DEW_RANGE.0, ROOM_DEW_RANGE.1, 0.0);
        }
        if let Some(office) = self.office.as_mut() {
            office.clamp_fields(&join_path(prefix, "office"), f);
            // The office's room is its kind's (office/mod.rs `Kind::size`), closed on every side but its windows (an
            // office never stands on the ground or under the sky): the camera is held inside it as in any room.
            let size = office.size();
            for (name, field, v) in [("width_m", &mut self.width_m, size.x), ("height_m", &mut self.height_m, size.y), ("depth_m", &mut self.depth_m, size.z)] {
                if *field != v {
                    *field = v;
                    f.push(prefix, name);
                }
            }
            let top = self.height_m - 0.1;
            f.range(prefix, "camera_height_m", &mut self.camera_height_m, 0.1, top, d.camera_height_m.min(top));
            if self.sides.is_some_and(|s| s != RoomSides::default()) || self.open_walls.is_some() {
                (self.sides, self.open_walls) = (None, None);
                f.push(prefix, "sides");
            }
            if self.arch.take().is_some() {
                f.push(prefix, "arch");
            }
            if self.parapet_m.take().is_some() {
                f.push(prefix, "parapet_m");
            }
        }
    }

    /// The parapet's height over the floor (`parapet_m`, held under the room's height); None for walls standing whole.
    pub fn parapet(&self) -> Option<f32> {
        self.parapet_m.map(|p| p.min(self.height_m))
    }

    /// The ceiling stands open (`RoomSides::ceiling`).
    pub fn open_ceiling(&self) -> bool {
        self.sides().ceiling == Some(true)
    }

    /// The camera's eye over the street where the room is a roof (`roof_m`) with its own floor: the roof's height and
    /// the camera's over the roof, within what a floor's eye may be (FLOOR_EYE_RANGE). None for every other room.
    pub fn roof_eye(&self) -> Option<f32> {
        let roof = self.roof_m.filter(|_| !self.open_floor())?;
        Some((roof + self.camera_height_m).clamp(FLOOR_EYE_RANGE.0, FLOOR_EYE_RANGE.1))
    }

    /// The open sides as `sides` holds them, or (a file saved before it) as
    /// `open_walls` names them, its floor closed.
    pub fn sides(&self) -> RoomSides {
        if let Some(sides) = self.sides {
            return sides;
        }
        let [north, south, east, west] = self.open_walls_named();
        RoomSides { north, south, east, west, floor: false, ceiling: None }
    }

    /// The room stands on the scene's ground: its floor side is open.
    pub fn open_floor(&self) -> bool {
        self.sides().floor
    }

    /// Its real windows (`windows`), none when None.
    pub fn real_windows(&self) -> &[RoomWindow] {
        self.windows.as_deref().unwrap_or(&[])
    }

    /// The studio is hybrid (inside and outside at once): a wall or the floor
    /// stands open, or a real window opens a wall. A window light (a fake
    /// window) never makes it so. An open ceiling or walls under a parapet's height do.
    pub fn is_hybrid(&self) -> bool {
        let s = self.sides();
        s.north || s.south || s.east || s.west || s.floor || !self.real_windows().is_empty() || s.ceiling == Some(true) || self.parapet().is_some_and(|p| p < self.height_m) || self.office.is_some()
    }

    /// Which walls the cove rounds: `COVE_WALL_NAMES` read loosely, 0 when
    /// the radius is 0.
    pub fn cove(&self) -> CoveWalls {
        if !(self.cove_m > 0.0) {
            return CoveWalls::None;
        }
        if is_choice(&self.cove_walls, "back") {
            CoveWalls::Back
        } else if is_choice(&self.cove_walls, "all") {
            CoveWalls::All
        } else {
            CoveWalls::None
        }
    }

    /// Which walls stand open (`sides`, else `open_walls` read loosely):
    /// [north, south, east, west], the walls at azimuth 0, 180, 90 and 270.
    pub fn open(&self) -> [bool; 4] {
        let s = self.sides();
        [s.north, s.south, s.east, s.west]
    }

    /// The walls `open_walls` names (a file saved before `sides`).
    fn open_walls_named(&self) -> [bool; 4] {
        let Some(open) = self.open_walls.as_deref() else { return [false; 4] };
        let is = |name: &str| is_choice(open, name);
        let (back, front) = (is("back") || is("ends") || is("all"), is("front") || is("ends") || is("all"));
        let (east, west) = (is("east") || is("sides") || is("all"), is("west") || is("sides") || is("all"));
        [back, front, east, west]
    }
}

/// Typed view of `RoomParams::cove_walls`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoveWalls {
    None,
    Back,
    All,
}

/// One layer of the map's list, placed on the sphere in its own angular
/// frame: a shaped light, or (`kind` "caster") a shadow caster.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct LightParams {
    pub enabled: bool,
    /// Up to 64 characters.
    pub name: String,
    /// "rect" | "disc" | "ring" (phase 1b adds more). A strip is a thin rect.
    pub shape: String,
    /// 0..=1: rounds a rect's or a polygon's corners.
    pub corner: f32,
    /// 0..=0.95 (ring only).
    pub inner: f32,
    /// 0..360 clockwise from north, wrapped.
    pub azimuth_deg: f32,
    /// -90..=90.
    pub elevation_deg: f32,
    /// 0.1..=170 degrees; 0.1..=120 for a polygon, a scrim and a caster (`max_span_deg`).
    pub width_deg: f32,
    /// 0.1..=170 degrees; 0.1..=120 for a polygon, a scrim and a caster (`max_span_deg`).
    pub height_deg: f32,
    /// -180..=180, wrapped.
    pub roll_deg: f32,
    /// 0..=1, edge falloff.
    pub softness: f32,
    /// 0..=1, centre falloff.
    pub hotspot: f32,
    /// -10..=20.
    pub intensity_ev: f32,
    /// 1000..=20000.
    pub kelvin: f32,
    /// -1..=1: negative is green, positive magenta.
    pub tint: f32,
    /// "add" | "multiply" (multiply darkens everything drawn before it: flags).
    pub blend: String,
    /// At most one light is the key; clamp() keeps the first. A caster never is.
    pub key: bool,
    /// Explicit linear colour, 0..=1 per channel; overrides kelvin and tint when Some.
    pub rgb: Option<[f32; 3]>,
    /// Shape "polygon" (1b): the outline. None draws the default hexagon.
    pub polygon: Option<PolygonParams>,
    /// Shape "stroke" (1b), a Lumi-curve. None, or a block with fewer than
    /// two points, draws the arch `StrokeParams::around` the light's place.
    pub stroke: Option<StrokeParams>,
    /// Shape "scrim" (1b): the source behind the cloth and the frame. None is ScrimParams::default().
    pub scrim: Option<ScrimParams>,
    /// Gels in front of the light (1b): up to `gels::GEL_LIMIT` names from
    /// `gels::GEL_NAMES`. None or an empty list is a bare light.
    pub gels: Option<Vec<String>>,
    /// A named light source from `spectrum::SOURCE_NAMES` (1b): its spectrum
    /// gives the colour, in place of `kelvin`. `tint` still applies; `rgb`
    /// still wins. None = the Kelvin blackbody. The source `led` is the
    /// parametric LED: it keeps `kelvin` and reads `source_quality`.
    pub source: Option<String>,
    /// The parametric LED's quality knob, 0..=1 (1b): 0 a cheap LED (CRI
    /// about 53), 0.5 about 80, 1 a full-spectrum one (about 95). Only the
    /// source `led` reads it. None = `spectrum::LED_QUALITY_DEFAULT`.
    pub source_quality: Option<f32>,
    /// A picture as the light's content (1b): see `LightImageParams`.
    pub image: Option<LightImageParams>,
    /// A pattern hung in front of the light (1b): a window, blinds, leaves,
    /// a fern, a grid of bars or an image mask. None: nothing.
    pub gobo: Option<GoboParams>,
    /// Which way the light's face points, and its grid and barn doors (1b). None: facing the centre, bare.
    pub aim: Option<AimParams>,
    /// The wear of the light's diffuser: wrinkles, dust and weave (1b). None: a clean face.
    pub imperfections: Option<ImperfectionParams>,
    /// `LIGHT_KIND_NAMES`: "light" (None, the default), "lightning" (a bolt:
    /// see `LightningParams`) or "caster": a shadow caster, a pattern layer that darkens what is drawn before it and adds
    /// no light (redesign §5). A caster reads its placement (azimuth,
    /// elevation, width, height, roll, enabled, name) and its pattern, the
    /// `gobo` block (None: the whole box covers); the pattern's own distance,
    /// fill_sky and project_on_backdrop are not read. clamp() keeps its shape
    /// "rect", its key false and its span within `max_span_deg`. The
    /// light-only fields (intensity, colour, source, gels, picture, blend,
    /// aim, surface, polygon, stroke, scrim) are kept but never read. An
    /// unknown kind is a light. Last in the struct, so a file saved without
    /// it is written as before.
    pub kind: Option<String>,
    /// A caster's own settings (redesign §5); None = CasterParams::default().
    /// Kept, never read, on a light; clamp() holds it whatever the kind.
    pub caster: Option<CasterParams>,
    /// Shape "paint" (plan 9c): the layer's brush strokes. None paints nothing.
    /// The layer's colour (kelvin, tint, source, rgb) is a stroke's when the
    /// stroke has none of its own, and its `intensity_ev` adds to every
    /// stroke's. A paint layer is never the key and has no gobo, aim, picture
    /// or wear (clamp() clears them); its width, height and roll are not read.
    /// Last in the struct, as `kind`.
    pub paint: Option<PaintParams>,
    /// A lightning layer's own settings; None = LightningParams::default().
    /// Kept, never read, on another kind; clamp() holds it whatever the kind.
    /// Last in the struct, so a file saved without it is written as before.
    pub lightning: Option<LightningParams>,
    /// In a room (`StudioParams::room`): how far the light stands from the
    /// camera, 0..=60 m, held inside the room. None, or under 0.3 m (the
    /// panel's 0), stands it 70 % of the way to the wall it faces. Its width and height stay what the camera
    /// sees, so a nearer light is a smaller one. Last in the struct, as `kind`.
    pub distance_m: Option<f32>,
    /// In a room: a stand under the light (or a drop pipe over it, hung near
    /// the ceiling) when Some(true), none when Some(false); None follows
    /// `RoomParams::stands`.
    pub stand: Option<bool>,
    /// What the light's face looks like up close (modifier.rs): a softbox's
    /// housing, an umbrella's ribs, a beauty dish's plate. None: a bare face.
    pub modifier: Option<ModifierParams>,
    /// Plan P1: the light placed in 3D, a face of its own size at its own
    /// place, turned its own way (`SpaceParams`, space.rs). None: the light
    /// as before, a face looking back at the camera from its azimuth and
    /// elevation, `width_deg` x `height_deg` as the camera sees it. Read only
    /// for a light (not a caster or a bolt) whose shape is a rect, disc,
    /// ring, polygon or scrim (`LightParams::in_space`); a stroke and a paint
    /// layer keep it but are drawn as before. While it is read, the light's
    /// azimuth, elevation, width, height and roll are not read but follow
    /// its face (clamp() keeps them so, `space::follow_face`), so a light
    /// that stops reading it stays where it stood; its `distance_m` is kept
    /// but not read, nor its aim's yaw and pitch (the face's own turn
    /// replaces them; the aim's grid and doors hang on the face). Last in
    /// the struct, as `kind`.
    pub space: Option<SpaceParams>,
    /// Plan P2: shape "pattern", an SVG pattern of light tubes and panels on
    /// the light's face (`PatternParams`, pattern.rs). None draws the default
    /// pattern (`PatternParams::default`, a honeycomb). A pattern always
    /// stands in 3D: clamp() gives a pattern light without `space` one
    /// (`pattern::hold_face`). Kept, not read, on another shape. Last in the
    /// struct, as `kind`.
    pub pattern: Option<PatternParams>,
    /// A soft halo round the light's face in its own colour (`GlowParams`):
    /// a little bloom, set per light. None, or strength 0, draws none. A
    /// stroke and a pattern (a fitting's face: a halo round it, pattern.rs;
    /// not the key's, whose light is its face's) lit with Add read it, and a
    /// pattern of round fittings round each lamp (pattern.rs `RoundFaces`);
    /// kept, not read, on the other shapes and blends. Last in the struct,
    /// as `kind`.
    pub glow: Option<GlowParams>,
}

/// What clamp() keeps of `GlowParams::strength` (0 is no glow).
pub const LIGHT_GLOW_STRENGTH_RANGE: (f32, f32) = (0.0, 1.0);
/// What clamp() keeps of `GlowParams::reach_deg`, in degrees.
pub const LIGHT_GLOW_REACH_RANGE: (f32, f32) = (0.1, 10.0);

/// A light's glow (`LightParams::glow`, owner 2026-11-07: "a bit of glow in
/// neon"): a soft halo round its face in its own colour, as the air and the
/// glass round a lit neon tube show it. A little bloom, set per light; never
/// rays or a lens flare, which are the camera's and are not drawn in a map.
/// It falls off as e^(-x / reach) with x the angle out from the face's edge,
/// faded to nothing by 6 x reach, and it adds to the light's own light.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct GlowParams {
    /// `LIGHT_GLOW_STRENGTH_RANGE`, 0..=1 (default 0.3): the halo's light as a
    /// share of the face's own (0 draws none).
    pub strength: f32,
    /// `LIGHT_GLOW_REACH_RANGE`, 0.1..=10 degrees (default 1.5): how far out
    /// from the face's edge the halo falls to a third (e^-1).
    pub reach_deg: f32,
}

impl Default for GlowParams {
    fn default() -> Self {
        GlowParams { strength: 0.3, reach_deg: 1.5 }
    }
}

impl GlowParams {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = GlowParams::default();
        f.range(prefix, "strength", &mut self.strength, LIGHT_GLOW_STRENGTH_RANGE.0, LIGHT_GLOW_STRENGTH_RANGE.1, d.strength);
        f.range(prefix, "reach_deg", &mut self.reach_deg, LIGHT_GLOW_REACH_RANGE.0, LIGHT_GLOW_REACH_RANGE.1, d.reach_deg);
    }
}

/// Plan P2: a pattern light's pattern (`LightParams::pattern`, pattern.rs).
///
/// The pattern is SVG: a generator writes it from the numbers below
/// (`pattern::pattern_svg`), or the document carries its own (`svg`), and
/// one parser path draws both, so a generated pattern and a drawn one
/// behave the same. Its viewBox fills the light's face (`SpaceParams`'s
/// width and height): the face holds the pattern's aspect (clamp() sets its
/// height from its width, `pattern::hold_face`), so scaling the face scales
/// the pattern uniformly, tubes and all. A generator's sizes are metres at
/// its natural size (`pattern::natural_size_m`, the face's size a new
/// pattern light gets); a face scaled away from it shows the pattern scaled.
///
/// Strokes are tubes (their stroke-width the tube's width), fills flat
/// panels; their colours (gradients too) tint the light, white being the
/// light's own colour and intensity, opacity dims it, black or none emits
/// nothing. Text, filters, masks, clip paths, scripts, images and external
/// files are skipped (logged once when the pattern is rastered).
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct PatternParams {
    /// `PATTERN_SOURCE_NAMES`: a generator, "hexagons" (a honeycomb of
    /// hexagon outlines), "bars" (parallel straight tubes), "chevrons" (rows
    /// of arrows), "triangles" (a strip of triangle outlines), "frames"
    /// (nested rectangles) or "lines" (a grid), or "svg" (`svg`).
    pub source: String,
    /// The pattern's own SVG text, read when `source` is "svg"; a generator
    /// leaves it as it is, unread (empty for a pattern that never had one).
    /// Shared between copies of the settings (`PatternSvg`).
    pub svg: PatternSvg,
    /// The generators' module, metres, `PATTERN_CELL_RANGE_M`: a hexagon's
    /// width corner to corner, a bar's length, a chevron's width, a
    /// triangle's side, a grid square's side; the frames' outer frame is
    /// `columns` x `rows` of it.
    pub cell_m: f32,
    /// The tubes' width, metres, `PATTERN_TUBE_RANGE_M` (and at most half
    /// the cell).
    pub tube_m: f32,
    /// The generators' rows and columns of cells, 1..=`PATTERN_COUNT_MAX`
    /// (the frames' outer size in cells).
    pub rows: u32,
    pub columns: u32,
    /// Metres, 0..=`PATTERN_GAP_MAX_M`: the space between neighbouring
    /// cells (hexagons, bars side by side and end to end, chevrons,
    /// triangles; 0 shares their edges where they tile), the spacing
    /// between nested frames (0: one frame), or the gap the grid's lines
    /// leave at each crossing (0: unbroken lines).
    pub gap_m: f32,
    /// -180..=180 degrees, wrapped: the bars' tilt off upright (positive
    /// toward the right at the top, held to 75 either way), the chevrons'
    /// arms' slope off 45 degrees (held to 10..=80 in all); the other
    /// generators do not read it (the face's roll turns a whole pattern).
    pub angle_deg: f32,
    /// 0..=1, the tubes' look (owner, 2026-11-01): 0 neon, a round glass
    /// tube with a bright core, a soft glow round it and a slightly uneven
    /// brightness along its length; 1 an LED tube, a flat even diffuser with
    /// crisp edges and dark end caps; between, a blend. Fills are flat
    /// panels whatever it is.
    pub look: f32,
    /// Metres, 0..=`PATTERN_GAP_MAX_M`: how far apart a tube's mounts are,
    /// the dimmer spots where it is fixed (a clip, a hanger); 0 none.
    pub mount_spacing_m: f32,
    /// 0..=1: how much a mount dims the tube where it sits (1 dark).
    pub mount_dim: f32,
    /// 0..=1: how much a tube's corners and bends dim (its connectors: a
    /// honeycomb's Y joints, a frame's corners; 1 dark).
    pub corner_dim: f32,
    /// 0..=1, or None (2026-11-10): each tube of a generator sits in a light
    /// fitting's body, a box this albedo (a grey or aluminium housing) round
    /// it on the face's back, drawn in a room and lit as the room is
    /// (pattern.rs `housings`, room.rs `Housing`). A housed tube's light
    /// ends square at the ends of its centre line, the housing's end plates
    /// past them, where a bare LED tube's round dark caps still glow a
    /// little. None: bare tubes, as before.
    pub housing: Option<f32>,
    /// Some(true), or None (2026-11-19): housed bars (`housing`, the "bars" generator) are round fittings, each a
    /// high-bay: its light round-ended under a dome (pattern.rs `domed`, room.rs `Housing::dome`) hung from its top on
    /// one drop pipe. None or false: linear fittings, each in a box on two wires, as before.
    pub round: Option<bool>,
    /// Linear RGB 0..=1 each, or None (2026-11-20): the housing's paint outside (an enamelled high-bay's ochre bell),
    /// in place of the grey `housing`, which still sets whether there is one; a round fitting's enamel inside stays
    /// white. None: the grey, as before.
    pub housing_color: Option<[f32; 3]>,
}

/// A pattern's own SVG text (`PatternParams::svg`), shared: a copy of the
/// settings (the undo history's, a panel's working copy, a gizmo's
/// clamped light) shares the one text, so a copy is a reference count and
/// a compare of two copies a pointer compare, whatever the drawing's size.
/// Its hash, the pattern raster's cache key, is taken once when it is made
/// (a file loaded, a document read). Saved as a plain JSON string, as a
/// `String` was.
#[derive(Clone)]
pub struct PatternSvg {
    text: Arc<str>,
    key: u64,
}

impl PatternSvg {
    pub fn new(text: impl Into<Arc<str>>) -> PatternSvg {
        let text: Arc<str> = text.into();
        let mut hasher = DefaultHasher::new();
        text.hash(&mut hasher);
        PatternSvg { text, key: hasher.finish() }
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The text's hash, taken when it was made.
    pub fn key(&self) -> u64 {
        self.key
    }
}

impl Default for PatternSvg {
    /// The empty text, one shared copy (clamp() makes a default pattern a light).
    fn default() -> PatternSvg {
        static EMPTY: OnceLock<PatternSvg> = OnceLock::new();
        EMPTY.get_or_init(|| PatternSvg::new("")).clone()
    }
}

impl std::ops::Deref for PatternSvg {
    type Target = str;
    fn deref(&self) -> &str {
        &self.text
    }
}

impl From<String> for PatternSvg {
    fn from(text: String) -> PatternSvg {
        PatternSvg::new(text)
    }
}

impl From<&str> for PatternSvg {
    fn from(text: &str) -> PatternSvg {
        PatternSvg::new(text)
    }
}

impl PartialEq for PatternSvg {
    fn eq(&self, other: &PatternSvg) -> bool {
        Arc::ptr_eq(&self.text, &other.text) || (self.key == other.key && *self.text == *other.text)
    }
}

impl std::fmt::Debug for PatternSvg {
    /// Its size and hash, not the drawing (which may be megabytes).
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PatternSvg({} bytes, {:016x})", self.text.len(), self.key)
    }
}

impl SerJson for PatternSvg {
    fn ser_json(&self, d: usize, s: &mut SerJsonState) {
        self.as_str().ser_json(d, s);
    }
}

impl DeJson for PatternSvg {
    fn de_json(s: &mut DeJsonState, i: &mut std::str::Chars) -> Result<PatternSvg, DeJsonErr> {
        Ok(PatternSvg::new(String::de_json(s, i)?))
    }
}

/// `PatternParams::cell_m`, metres.
pub const PATTERN_CELL_RANGE_M: (f32, f32) = (0.02, 50.0);
/// `PatternParams::tube_m`, metres.
pub const PATTERN_TUBE_RANGE_M: (f32, f32) = (0.001, 1.0);
/// The most rows or columns a generator lays (`PatternParams::rows`, `columns`).
pub const PATTERN_COUNT_MAX: u32 = 256;
/// The widest gap and mount spacing, metres (`PatternParams::gap_m`, `mount_spacing_m`).
pub const PATTERN_GAP_MAX_M: f32 = 50.0;
/// A housing's albedo where one is turned on or comes in as NaN (`PatternParams::housing`): grey
/// powder-coated metal or weathered aluminium.
pub const PATTERN_HOUSING_DEFAULT: f32 = 0.5;

impl Default for PatternParams {
    /// A new pattern light's (owner's car rooms): a honeycomb of 5 x 4
    /// hexagons 0.6 m across in 3 cm LED tubes with shared edges, its joints
    /// a little dimmer, no mounts.
    fn default() -> Self {
        PatternParams {
            source: PATTERN_SOURCE_NAMES[0].to_string(),
            svg: PatternSvg::default(),
            cell_m: 0.6,
            tube_m: 0.03,
            rows: 4,
            columns: 5,
            gap_m: 0.0,
            angle_deg: 0.0,
            look: 1.0,
            mount_spacing_m: 0.0,
            mount_dim: 0.5,
            corner_dim: 0.4,
            housing: None,
            round: None,
            housing_color: None,
        }
    }
}

/// Typed view of `PatternParams::source`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatternSource {
    Hexagons,
    Bars,
    Chevrons,
    Triangles,
    Frames,
    Lines,
    Svg,
}

impl PatternSource {
    pub const ALL: [PatternSource; 7] =
        [PatternSource::Hexagons, PatternSource::Bars, PatternSource::Chevrons, PatternSource::Triangles, PatternSource::Frames, PatternSource::Lines, PatternSource::Svg];

    pub fn as_str(self) -> &'static str {
        match self {
            PatternSource::Hexagons => "hexagons",
            PatternSource::Bars => "bars",
            PatternSource::Chevrons => "chevrons",
            PatternSource::Triangles => "triangles",
            PatternSource::Frames => "frames",
            PatternSource::Lines => "lines",
            PatternSource::Svg => "svg",
        }
    }
}

impl PatternParams {
    /// The source, read loosely as the other choices are.
    pub fn source(&self) -> PatternSource {
        PatternSource::ALL.into_iter().find(|s| is_choice(&self.source, s.as_str())).unwrap_or(PatternSource::Hexagons)
    }

    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = PatternParams::default();
        f.choice(prefix, "source", &mut self.source, PATTERN_SOURCE_NAMES);
        let (lo, hi) = PATTERN_CELL_RANGE_M;
        f.range(prefix, "cell_m", &mut self.cell_m, lo, hi, d.cell_m);
        let (lo, hi) = PATTERN_TUBE_RANGE_M;
        f.range(prefix, "tube_m", &mut self.tube_m, lo, hi.min(0.5 * self.cell_m), d.tube_m.min(0.5 * self.cell_m));
        f.int(prefix, "rows", &mut self.rows, 1, PATTERN_COUNT_MAX);
        f.int(prefix, "columns", &mut self.columns, 1, PATTERN_COUNT_MAX);
        f.range(prefix, "gap_m", &mut self.gap_m, 0.0, PATTERN_GAP_MAX_M, d.gap_m);
        f.wrap180(prefix, "angle_deg", &mut self.angle_deg, d.angle_deg);
        f.range(prefix, "look", &mut self.look, 0.0, 1.0, d.look);
        f.range(prefix, "mount_spacing_m", &mut self.mount_spacing_m, 0.0, PATTERN_GAP_MAX_M, d.mount_spacing_m);
        f.range(prefix, "mount_dim", &mut self.mount_dim, 0.0, 1.0, d.mount_dim);
        f.range(prefix, "corner_dim", &mut self.corner_dim, 0.0, 1.0, d.corner_dim);
        if let Some(albedo) = self.housing.as_mut() {
            f.range(prefix, "housing", albedo, 0.0, 1.0, PATTERN_HOUSING_DEFAULT);
        }
        if let Some(color) = self.housing_color.as_mut() {
            f.color(prefix, "housing_color", color, 1.0, [PATTERN_HOUSING_DEFAULT; 3]);
        }
    }
}

/// Plan P1: a light placed in 3D (`LightParams::space`, space.rs).
///
/// The frame is the map's own, the one `dir_from_az_el` and the room
/// (room.rs) use: the camera at the origin, x toward the east (azimuth
/// 90), y up, z toward the south (north, azimuth 0, is -z), in metres. In a
/// room the origin is the camera, `camera_height_m` above the floor.
///
/// The face is a flat rectangle `width_m` x `height_m` round `position_m`,
/// and the light's shape is drawn on it as a 2D light's is drawn in its box
/// (a disc is the ellipse inside it, a polygon's unit box is the face). Its
/// turn is measured from facing the camera: at yaw, pitch and roll 0 its
/// front looks straight back at the camera, upright as the camera sees it,
/// the very face a 2D light shows in that direction at that size. It turns
/// as a 2D light's roll and aim turn its face: rolled first, then yawed
/// about its rolled up axis, then pitched about its rolled and yawed right
/// axis (`space::space_frame`).
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct SpaceParams {
    /// The face's middle, metres: each within `SPACE_POSITION_RANGE_M`, and
    /// at least `SPACE_NEAR_M` from the camera (clamp() pushes a nearer one
    /// out along its own direction; one at the camera takes the default).
    pub position_m: [f32; 3],
    /// -180..=180 degrees, wrapped: the (rolled) face turned about its own
    /// up axis off facing the camera, positive toward its right, as an
    /// aim's yaw. Past 90 the camera sees the face's back.
    pub yaw_deg: f32,
    /// -90..=90 degrees: then tilted about its own right axis, positive upward.
    pub pitch_deg: f32,
    /// -180..=180 degrees, wrapped: first of the three, the face turned
    /// about the line from the camera to its middle, positive
    /// counter-clockwise as the camera sees it, as `LightParams::roll_deg`.
    pub roll_deg: f32,
    /// The face's size, metres, each within `SPACE_SIZE_RANGE_M`.
    pub width_m: f32,
    pub height_m: f32,
    /// 0..=1: how the face's radiance falls off away from its axis (the way
    /// its front looks). 0 is a diffuse face, as bright from any side in
    /// front of it (only its outline thins as it turns); toward 1 a spot,
    /// whose radiance is cos(θ)^k, its half-power angle running evenly from
    /// 90 degrees at 0 down to 5 degrees at 1 (`space::beam_exponent`). From
    /// behind every face is dark.
    pub beam: f32,
}

/// The nearest a light's face may stand to the camera, metres (`SpaceParams::position_m`).
pub const SPACE_NEAR_M: f32 = 0.05;
/// The range of each of `SpaceParams::position_m`, metres.
pub const SPACE_POSITION_RANGE_M: (f32, f32) = (-1000.0, 1000.0);
/// The range of `SpaceParams::width_m` and `height_m`, metres.
pub const SPACE_SIZE_RANGE_M: (f32, f32) = (0.005, 500.0);

impl Default for SpaceParams {
    /// The default light's face (30 x 20 degrees, 30 degrees up, due north)
    /// three metres off: 1.6 x 1.06 m, facing the camera, diffuse.
    fn default() -> Self {
        SpaceParams { position_m: [0.0, 1.5, -2.598], yaw_deg: 0.0, pitch_deg: 0.0, roll_deg: 0.0, width_m: 1.608, height_m: 1.058, beam: 0.0 }
    }
}

impl SpaceParams {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = SpaceParams::default();
        let (lo, hi) = SPACE_POSITION_RANGE_M;
        for (i, v) in self.position_m.iter_mut().enumerate() {
            f.range(prefix, &format!("position_m[{i}]"), v, lo, hi, d.position_m[i]);
        }
        let length = self.distance();
        if !(length >= SPACE_NEAR_M) {
            // Too near to have a size: pushed out along its own direction, or
            // to the default place when it has none. A hair past SPACE_NEAR_M
            // (5 micrometres), so the length read again from the scaled
            // place, which f32 can round an ulp short, passes the next
            // clamp and clamping twice changes nothing.
            const PAST_NEAR: f32 = 1.0001;
            self.position_m = if length > 1.0e-6 { self.position_m.map(|v| v * (PAST_NEAR * SPACE_NEAR_M / length)) } else { d.position_m };
            f.push(prefix, "position_m");
        }
        f.wrap180(prefix, "yaw_deg", &mut self.yaw_deg, d.yaw_deg);
        f.range(prefix, "pitch_deg", &mut self.pitch_deg, -90.0, 90.0, d.pitch_deg);
        f.wrap180(prefix, "roll_deg", &mut self.roll_deg, d.roll_deg);
        let (lo, hi) = SPACE_SIZE_RANGE_M;
        f.range(prefix, "width_m", &mut self.width_m, lo, hi, d.width_m);
        f.range(prefix, "height_m", &mut self.height_m, lo, hi, d.height_m);
        f.range(prefix, "beam", &mut self.beam, 0.0, 1.0, d.beam);
    }

    /// How far the face's middle is from the camera, metres.
    pub fn distance(&self) -> f32 {
        let [x, y, z] = self.position_m;
        (x * x + y * y + z * z).sqrt()
    }
}

/// A light's modifier (`LightParams::modifier`, modifier.rs).
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct ModifierParams {
    /// `MODIFIER_KIND_NAMES`.
    pub kind: String,
    /// 0..=0.3: the dark housing's width round the face, a share of its half size.
    pub rim: f32,
    /// 0..=1: how much brighter its middle is (a baffle's, a flash's hot spot).
    pub baffle: f32,
    /// 0..=48: ribs of an umbrella, LEDs of a ring, steps of a fresnel, diodes across a panel;
    /// a reflector's finish (0 white, 1 silver, 2 gold); a fluorescent bank's tubes.
    pub ribs: u32,
    /// 0..=0.8: the centre plate of a beauty dish, the strobe head in an umbrella, a share of the radius.
    pub plate: f32,
    /// 0..=0.8: how evenly the face spreads the flash: a closed softbox's,
    /// strip's or octabox's cloth (modifier.rs `Modifier::spot`, 0 the single
    /// diffuser the Profoto plates show), a reflector bowl's finish (toward
    /// satin), a beauty dish's bowl (0 silver to 0.8 white), an umbrella's
    /// front cover (RLS026, RLS027), how far behind a gradient's scrim its
    /// lamp stands (modifier.rs `Scrim`), a ring light's thick diffuser
    /// (`Modifier::ring_diffused`). None (older files) is 0, a gradient's 0.6.
    pub diffusion: Option<f32>,
    /// -1..=1: where across a reflector the light that lights it stands
    /// (reflector.rs): -1 over its left edge, 1 over its right, None (older
    /// files) 0, its middle; where across a gradient's scrim its lamp stands
    /// (modifier.rs `Scrim`: -0.5 its left edge, -1 far off it).
    pub across: Option<f32>,
    /// 0..=1: how deep a gradient's scrim is creased (modifier.rs `Scrim`: a
    /// few long smooth folds from a pinch near its middle to the frame, lit by
    /// its lamp); None (older files) `SCRIM_CREASES_DEFAULT`, the plates' scrim.
    pub creases: Option<f32>,
    /// 0..=1: a gradient's second lamp, of the first's kind, depth and beam,
    /// its light that share of the first's (RLS048); None none.
    pub fill: Option<f32>,
    /// -1..=1: where across the scrim the second lamp stands, as `across`;
    /// None `SCRIM_FILL_ACROSS_DEFAULT`, off the right edge.
    pub fill_across: Option<f32>,
    /// -1..=1: where a gradient's round lamp is aimed, up (+) or down (-) the
    /// scrim's middle line from its middle, past its edge from 0.5 on
    /// (SoftBox_Gradient: a lamp near the bottom aimed far below it); None
    /// the middle.
    pub aim: Option<f32>,
    /// 0..=1: how taut a reflector's metallised cloth is pulled one way
    /// (reflector.rs): 0 crumpled and opened again (RLS038-041), 1 its long
    /// parallel tension folds alone (the round bounce cards); None 0.
    pub pull: Option<f32>,
    /// -90..=90: the way a reflector's cloth is pulled, so its tension folds
    /// run, in degrees counter-clockwise from the face's x (the silver card
    /// 11, the gold -18); None 0.
    pub pull_angle: Option<f32>,
    /// Kind "candle": the candles, their flames, holder and mount
    /// (`CandleParams`, candle_params.rs). None reads as its defaults; kept,
    /// not read, on another kind.
    pub candle: Option<CandleParams>,
}

/// A gradient scrim's crease depth when a file leaves it out
/// (`ModifierParams::creases`), and its second lamp's place
/// (`ModifierParams::fill_across`).
pub const SCRIM_CREASES_DEFAULT: f32 = 1.0;
pub const SCRIM_FILL_ACROSS_DEFAULT: f32 = 0.6;

impl Default for ModifierParams {
    fn default() -> Self {
        ModifierParams { kind: "softbox".to_string(), rim: 0.04, baffle: 0.4, ribs: 16, plate: 0.3, diffusion: None, across: None, creases: None, fill: None, fill_across: None, aim: None, pull: None, pull_angle: None, candle: None }
    }
}

impl ModifierParams {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = ModifierParams::default();
        f.choice(prefix, "kind", &mut self.kind, MODIFIER_KIND_NAMES);
        f.range(prefix, "rim", &mut self.rim, 0.0, 0.3, d.rim);
        f.range(prefix, "baffle", &mut self.baffle, 0.0, 1.0, d.baffle);
        f.int(prefix, "ribs", &mut self.ribs, 0, 48);
        f.range(prefix, "plate", &mut self.plate, 0.0, 0.8, d.plate);
        if let Some(diffusion) = self.diffusion.as_mut() {
            f.range(prefix, "diffusion", diffusion, 0.0, 0.8, 0.0);
        }
        if let Some(across) = self.across.as_mut() {
            f.range(prefix, "across", across, -1.0, 1.0, 0.0);
        }
        if let Some(creases) = self.creases.as_mut() {
            f.range(prefix, "creases", creases, 0.0, 1.0, SCRIM_CREASES_DEFAULT);
        }
        if let Some(fill) = self.fill.as_mut() {
            f.range(prefix, "fill", fill, 0.0, 1.0, 0.0);
        }
        if let Some(fill_across) = self.fill_across.as_mut() {
            f.range(prefix, "fill_across", fill_across, -1.0, 1.0, SCRIM_FILL_ACROSS_DEFAULT);
        }
        if let Some(aim) = self.aim.as_mut() {
            f.range(prefix, "aim", aim, -1.0, 1.0, 0.0);
        }
        if let Some(pull) = self.pull.as_mut() {
            f.range(prefix, "pull", pull, 0.0, 1.0, 0.0);
        }
        if let Some(pull_angle) = self.pull_angle.as_mut() {
            f.range(prefix, "pull_angle", pull_angle, -90.0, 90.0, 0.0);
        }
        if let Some(candle) = self.candle.as_mut() {
            candle.clamp_fields(&join_path(prefix, "candle"), f);
        }
    }

    /// The kind, read loosely; an unknown name is none.
    pub fn kind(&self) -> ModifierKind {
        match self.kind.trim().to_ascii_lowercase().as_str() {
            "softbox" => ModifierKind::Softbox,
            "strip" => ModifierKind::Strip,
            "octabox" => ModifierKind::Octabox,
            "umbrella" => ModifierKind::Umbrella,
            "silver_umbrella" => ModifierKind::SilverUmbrella,
            "beauty_dish" => ModifierKind::BeautyDish,
            "ring_light" => ModifierKind::RingLight,
            "fresnel" => ModifierKind::Fresnel,
            "bulb" => ModifierKind::Bulb,
            "led_panel" => ModifierKind::LedPanel,
            "gradient" => ModifierKind::Gradient,
            "street_lamp" => ModifierKind::StreetLamp,
            "window" => ModifierKind::Window,
            "reflector" => ModifierKind::Reflector,
            "fluorescent" => ModifierKind::Fluorescent,
            "candle" => ModifierKind::Candle,
            _ => ModifierKind::None,
        }
    }
}

/// Typed view of `ModifierParams::kind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModifierKind {
    None,
    Softbox,
    Strip,
    Octabox,
    Umbrella,
    SilverUmbrella,
    BeautyDish,
    RingLight,
    Fresnel,
    Bulb,
    LedPanel,
    Gradient,
    StreetLamp,
    Window,
    /// A flat collapsible reflector panel (reflector.rs): `ribs` its finish,
    /// 0 white, 1 silver, 2 gold.
    Reflector,
    /// A bank of fluorescent tubes (modifier.rs `fluorescent_raw`): `ribs`
    /// its tubes, `plate` its reflector (0 crumpled foil to 0.8 a polished
    /// trough per tube), `baffle` a cloth over it, `rim` its housing.
    Fluorescent,
    /// Candles and their flames (`ModifierParams::candle`,
    /// light_model_candle.rs): always in 3D, upright, standing on its mount.
    Candle,
}

/// A paint layer's strokes (`LightParams::paint`), drawn in their order, each
/// over the ones before it as the layer's blend does, and its pixels.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct PaintParams {
    /// Any number: each is culled by its own cone, so a texel pays only for
    /// the strokes near it.
    pub strokes: Vec<PaintStroke>,
    /// The pixel layer's key in `ImageSet::paints` (`paint_raster`), at most
    /// 1024 characters; None or a key that is not loaded paints no pixels.
    pub pixels: Option<String>,
    /// How the pixels go over what is drawn before the layer:
    /// `PAINT_BLEND_NAMES`, "normal" (over it, as paint), "add" or "multiply".
    pub blend: String,
    /// 0..=1, the pixels' opacity.
    pub opacity: f32,
}

impl Default for PaintParams {
    fn default() -> Self {
        PaintParams { strokes: Vec::new(), pixels: None, blend: PAINT_BLEND_NAMES[0].to_string(), opacity: 1.0 }
    }
}

/// A pixel layer's blends (`PaintParams::blend`).
pub const PAINT_BLEND_NAMES: &[&str] = &["normal", "add", "multiply"];

/// Typed view of `PaintParams::blend`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PaintBlend {
    #[default]
    Normal,
    Add,
    Multiply,
}

impl PaintBlend {
    pub const ALL: [PaintBlend; 3] = [PaintBlend::Normal, PaintBlend::Add, PaintBlend::Multiply];

    pub fn as_str(self) -> &'static str {
        match self {
            PaintBlend::Normal => "normal",
            PaintBlend::Add => "add",
            PaintBlend::Multiply => "multiply",
        }
    }

    pub fn index(self) -> usize {
        PaintBlend::ALL.iter().position(|b| *b == self).unwrap_or(0)
    }
}

/// One brush stroke of a paint layer.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct PaintStroke {
    /// The centre line and its width: `points`, `curviness`, `width_deg` and
    /// `profile` as a stroke light reads them, without the stroke light's
    /// point and profile caps (a brush keeps a point a degree; the profile
    /// is spread evenly along the stroke, any length). `closed` and the
    /// colour ramp are not read.
    pub stroke: StrokeParams,
    /// 0..=1, the soft edge, as a stroke light's softness.
    pub softness: f32,
    /// -10..=20, added to the layer's `intensity_ev` (a new paint layer's is 0).
    pub intensity_ev: f32,
    /// Linear 0..=1 per channel; None is the layer's colour.
    pub rgb: Option<[f32; 3]>,
}

impl Default for PaintStroke {
    fn default() -> Self {
        // As bright as a new light (`LightParams::default`'s EV 3).
        PaintStroke { stroke: StrokeParams::default(), softness: 0.5, intensity_ev: 3.0, rgb: None }
    }
}

impl PaintParams {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        for (i, stroke) in self.strokes.iter_mut().enumerate() {
            stroke.clamp_fields(&format!("{prefix}.strokes[{i}]"), f);
        }
        if self.pixels.as_ref().is_some_and(|key| key.chars().count() > 1024) {
            f.push(prefix, "pixels");
            self.pixels = None;
        }
        f.choice(prefix, "blend", &mut self.blend, PAINT_BLEND_NAMES);
        f.range(prefix, "opacity", &mut self.opacity, 0.0, 1.0, 1.0);
    }

    /// The pixels' blend.
    pub fn blend(&self) -> PaintBlend {
        if is_choice(&self.blend, "add") {
            PaintBlend::Add
        } else if is_choice(&self.blend, "multiply") {
            PaintBlend::Multiply
        } else {
            PaintBlend::Normal
        }
    }
}

impl PaintStroke {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = PaintStroke::default();
        self.stroke.clamp_paint_fields(&join_path(prefix, "stroke"), f);
        f.range(prefix, "softness", &mut self.softness, 0.0, 1.0, d.softness);
        f.range(prefix, "intensity_ev", &mut self.intensity_ev, -10.0, 20.0, d.intensity_ev);
        if let Some(rgb) = self.rgb.as_mut() {
            f.color(prefix, "rgb", rgb, 1.0, [1.0; 3]);
        }
    }
}

/// A picture shown by a light: it fills the light's box, is cut by the
/// light's shape, and is scaled to mean luminance 1 so the light's colour
/// and `intensity_ev` keep their meaning.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct LightImageParams {
    /// The picture's key in the `ImageSet` given to `Env::new_with` (the app
    /// uses the file's path), at most 1024 characters. "" or a key that is
    /// not loaded draws the plain light.
    pub key: String,
    /// "stretch" (fill the box, ignoring the picture's aspect) | "fit" (the
    /// whole picture inside the box) | "fill" (cover the box, cropping).
    pub fit: String,
    /// The picture's alpha cuts the light out; false ignores alpha.
    pub alpha_as_mask: bool,
    /// `IMAGE_PENUMBRA_RANGE`, 0..=1 (P1; None = 0, NaN is held to 0): the
    /// picture fades out over a band inside its own border, smoothly, to 0
    /// at the border. The band is `penumbra` x the picture's depth in the
    /// light's tangent plane, the scale the light's Softness takes, so 1
    /// fades right to the picture's centre. Only the border fades; the
    /// picture's content stays sharp, and a masked picture's cut-out edges
    /// are `mask_softness`'s (P2). At 0 the light draws exactly as without
    /// it.
    /// - "fit": the border is the letterboxed picture's own, where the light
    ///   is dark past it; the band is penumbra x its inradius (half its
    ///   shorter side), the same along both of its axes (their product
    ///   rounds the corners). The fade multiplies the light, as the
    ///   picture's alpha does, so nothing past the picture is lit. Along the
    ///   two sides where the picture fills the box, the light's own Softness
    ///   ramps there too and the two multiply; Softness's outer half, past
    ///   the picture, was already cut there at Penumbra 0.
    /// - "stretch" and "fill": the picture covers the whole light, so its
    ///   border is the light's own edge, where Softness already ramps.
    ///   There Penumbra widens that one ramp inward by penumbra x the
    ///   light's depth (half a rect's or a disc's shorter side, a ring's
    ///   half thickness, a polygon's inside depth, a stroke's half width),
    ///   its outer end staying where Softness puts it: the two bands add
    ///   into one smoothstep, from (Softness / 2 + Penumbra) x the depth
    ///   inside the outline to Softness / 2 x it outside, not two falloffs
    ///   multiplied, so the light's reach is unchanged and at Penumbra 0
    ///   the edge is Softness's alone. Where that ramp starts deeper than
    ///   the light's deepest point (Softness / 2 + Penumbra above 1), it
    ///   reads no deeper than that point: a long rect's deepest stretch,
    ///   round its centre along its long axis, is flat; a long disc (P2)
    ///   reads its exact distance more the deeper the ramp reaches, so it
    ///   peaks at its centre alone.
    pub penumbra: Option<f32>,
    /// `IMAGE_MASK_SOFTNESS_RANGE`, 0..=1 (P2, the owner's decision; None =
    /// 0, NaN is held to 0): with `alpha_as_mask`, the picture's own cut-out
    /// edges soften through an exact box filter of the premultiplied picture
    /// (its colour times its alpha, and its alpha), so the colour fades with
    /// its alpha and no dark fringe shows where the alpha was 0. The box is
    /// `mask_softness` x `image_light::MASK_SOFTNESS_SHARE` (5 %) of the
    /// picture's smaller side across, in the picture's own texels: 1 blurs a
    /// hard edge over 5 % of it, 0 keeps the sharp cut-out. It is the
    /// picture's own, whatever the Penumbra (which fades only the border)
    /// and the fit. The box softens detail finer than it with the edges.
    /// Nothing without `alpha_as_mask`. A preset saved with P1's
    /// `soften_mask` tick, which this replaced, loads with its edges sharp:
    /// presets load leniently, so the old field is skipped.
    pub mask_softness: Option<f32>,
}

/// What clamp() keeps of `LightImageParams::penumbra`; NaN is 0.
pub const IMAGE_PENUMBRA_RANGE: (f32, f32) = (0.0, 1.0);

/// What clamp() keeps of `LightImageParams::mask_softness`; NaN is 0.
pub const IMAGE_MASK_SOFTNESS_RANGE: (f32, f32) = (0.0, 1.0);

impl Default for LightImageParams {
    fn default() -> Self {
        LightImageParams { key: String::new(), fit: "stretch".to_string(), alpha_as_mask: false, penumbra: None, mask_softness: None }
    }
}

/// Typed view of `LightImageParams::fit`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFit {
    Stretch,
    Fit,
    Fill,
}

impl ImageFit {
    pub fn as_str(self) -> &'static str {
        match self {
            ImageFit::Stretch => "stretch",
            ImageFit::Fit => "fit",
            ImageFit::Fill => "fill",
        }
    }
}

impl LightImageParams {
    pub fn fit(&self) -> ImageFit {
        if is_choice(&self.fit, "fit") {
            ImageFit::Fit
        } else if is_choice(&self.fit, "fill") {
            ImageFit::Fill
        } else {
            ImageFit::Stretch
        }
    }

    /// `penumbra`, None read as 0. As it is: a block clamp() holds is in range.
    pub fn penumbra(&self) -> f32 {
        self.penumbra.unwrap_or(0.0)
    }

    /// `mask_softness`, None read as 0. As it is: a block clamp() holds is in range.
    pub fn mask_softness(&self) -> f32 {
        self.mask_softness.unwrap_or(0.0)
    }

    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        if self.key.chars().count() > IMAGE_KEY_LIMIT {
            self.key = self.key.chars().take(IMAGE_KEY_LIMIT).collect();
            f.push(prefix, "key");
        }
        f.choice(prefix, "fit", &mut self.fit, IMAGE_FIT_NAMES);
        if let Some(penumbra) = self.penumbra.as_mut() {
            f.range(prefix, "penumbra", penumbra, IMAGE_PENUMBRA_RANGE.0, IMAGE_PENUMBRA_RANGE.1, 0.0);
        }
        if let Some(mask_softness) = self.mask_softness.as_mut() {
            f.range(prefix, "mask_softness", mask_softness, IMAGE_MASK_SOFTNESS_RANGE.0, IMAGE_MASK_SOFTNESS_RANGE.1, 0.0);
        }
    }
}

/// Widest a polygon, a scrim or a shadow caster may be, each way, in degrees.
/// clamp() holds them there and reports the change; the panel resyncs its
/// Width and Height sliders to it (A11 resyncs whenever clamp() changed
/// something). `LightParams::max_span_deg` says which cap a light takes.
pub const SHAPED_SPAN_MAX_DEG: f32 = 120.0;

/// Widest any other light (rect, disc, ring, stroke) may be, each way, in degrees (A1).
const LIGHT_SPAN_MAX_DEG: f32 = 170.0;

/// A polygon light's outline, in the light's unit box: x and y from -1 to 1,
/// y up and x toward increasing azimuth (the viewer's right on the panorama),
/// stretched to the light's width and height.
#[derive(Clone, Debug, PartialEq, DeJson)]
pub struct PolygonParams {
    /// 3..=64 corners of the regular polygon or star; its first corner points straight up.
    pub sides: u32,
    /// 0..=0.95. 0 is a regular polygon. Above 0 it becomes a star whose inner
    /// corners sit at (1 - star) of the polygon's own inner radius.
    pub star: f32,
    /// Up to 64 corners in the box, in order. Three or more replace the regular
    /// polygon; clamp() drops a list of fewer than three.
    pub points: Vec<[f32; 2]>,
}

impl Default for PolygonParams {
    fn default() -> Self {
        PolygonParams { sides: 6, star: 0.0, points: Vec::new() }
    }
}

/// Written by hand, as the derive would write it: micro-serde has SerJson for
/// slices (`impl<T> SerJson for [T]`) but not for fixed-size arrays, so a
/// derived `Vec<[f32; 2]>` field does not compile; DeJson for `[T; N]` exists.
impl SerJson for PolygonParams {
    fn ser_json(&self, d: usize, s: &mut SerJsonState) {
        s.st_pre();
        s.field(d + 1, "sides");
        self.sides.ser_json(d + 1, s);
        s.conl();
        s.field(d + 1, "star");
        self.star.ser_json(d + 1, s);
        s.conl();
        s.field(d + 1, "points");
        ser_points(&self.points, d + 1, s);
        s.st_post(d);
    }
}

/// A list of 2D points as a JSON array of [x, y] arrays, laid out like a Vec.
fn ser_points(points: &[[f32; 2]], d: usize, s: &mut SerJsonState) {
    s.out.push('[');
    if !points.is_empty() {
        let last = points.len() - 1;
        for (i, p) in points.iter().enumerate() {
            s.indent(d + 1);
            p[..].ser_json(d + 1, s);
            if i != last {
                s.out.push(',');
            }
        }
        s.indent(d);
    }
    s.out.push(']');
}

impl PolygonParams {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = PolygonParams::default();
        f.int(prefix, "sides", &mut self.sides, 3, 64);
        f.range(prefix, "star", &mut self.star, 0.0, 0.95, d.star);
        let points = unit_box_points(&self.points);
        if points != self.points {
            self.points = points;
            f.push(prefix, "points");
        }
    }
}

/// Finite points only, the first 64, each held inside the unit box. Fewer
/// than three make no outline, so then none are kept.
fn unit_box_points(points: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let kept: Vec<[f32; 2]> = points
        .iter()
        .filter(|p| p[0].is_finite() && p[1].is_finite())
        .take(POINT_LIMIT)
        .map(|p| [p[0].clamp(-1.0, 1.0), p[1].clamp(-1.0, 1.0)])
        .collect();
    if kept.len() < 3 {
        Vec::new()
    } else {
        kept
    }
}

/// A pattern hung in front of a light (a gobo, or cookie), laid out in the
/// light's own rectangle: its azimuth, elevation, width, height and roll.
/// Fields a kind does not use are kept, so switching kinds loses nothing.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct GoboParams {
    /// "window" | "blinds" | "leaves" | "fern" | "grid" | "image".
    pub kind: String,
    /// 1..=16 panes across (window, grid).
    pub panes_x: u32,
    /// 1..=16 panes down (window, grid).
    pub panes_y: u32,
    /// 0..=0.5: the muntin bars' width, as a fraction of the smaller pane pitch.
    pub bar: f32,
    /// 0..=0.5: the window frame's width, as a fraction of the light's smaller half size.
    pub frame: f32,
    /// 2..=64 blind slats across the light.
    pub slats: u32,
    /// 0..=90 degrees: the slats' tilt from edge-on. 0 is open, 90 shut.
    pub tilt_deg: f32,
    /// 0.5..=1.5: a slat's width (its depth when open), in slat pitches. The
    /// pitch is the light's size over `slats`, so this also sets the gap:
    /// above 1 shut blinds overlap and pass nothing, below 1 a gap of
    /// (1 - slat_width) pitches stays open even when they are shut.
    pub slat_width: f32,
    /// Vertical slats; horizontal otherwise.
    pub vertical: bool,
    /// 0..=1: how much of the light leaves or fern fronds cover.
    pub density: f32,
    /// 0.1..=10: the size of leaves and fronds (1: a leaf about a sixth of the light's smaller side).
    pub scale: f32,
    /// Where leaves and fronds fall and how they turn, and how far each blind
    /// slat sits off the blinds' tilt.
    pub seed: u32,
    /// 0..=1: how far in front of the light the gobo hangs. 0 gives sharp
    /// edges (blinds too), 1 a penumbra about an eighth of the light's
    /// smaller half size. The blur moves light about and keeps it: a gobo
    /// passes the same share of its light at any distance (leaves and fern
    /// to within a few per cent).
    pub distance: f32,
    /// Image gobo: the name of an image the app has loaded; "" is none.
    pub image: String,
    /// The light is a window: it shows the map's own sky through the gobo
    /// instead of its colour. At intensity_ev 0 the sky shows as it is outside.
    pub fill_sky: bool,
    /// Studio mode: the gobo's shadow also falls on the backdrop, on the
    /// floor under the light (`gobo::BackdropGobo`).
    pub project_on_backdrop: bool,
}

impl Default for GoboParams {
    fn default() -> Self {
        GoboParams {
            kind: "window".to_string(),
            panes_x: 3,
            panes_y: 2,
            bar: 0.06,
            frame: 0.08,
            slats: 12,
            tilt_deg: 30.0,
            slat_width: 1.08,
            vertical: false,
            density: 0.5,
            scale: 1.0,
            seed: 1,
            distance: 0.1,
            image: String::new(),
            fill_sky: false,
            project_on_backdrop: false,
        }
    }
}

/// Typed view of `GoboParams::kind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoboKind {
    /// A frame and muntin bars between panes.
    Window,
    /// Venetian blinds.
    Blinds,
    /// Scattered leaves (foliage.rs).
    Leaves,
    /// Fern fronds (foliage.rs).
    Fern,
    /// Bars between panes, without a frame.
    Grid,
    /// An image mask from the app's ImageSet.
    Image,
}

impl GoboKind {
    pub fn as_str(self) -> &'static str {
        match self {
            GoboKind::Window => "window",
            GoboKind::Blinds => "blinds",
            GoboKind::Leaves => "leaves",
            GoboKind::Fern => "fern",
            GoboKind::Grid => "grid",
            GoboKind::Image => "image",
        }
    }
}

impl GoboParams {
    pub fn kind(&self) -> GoboKind {
        if is_choice(&self.kind, "blinds") {
            GoboKind::Blinds
        } else if is_choice(&self.kind, "leaves") {
            GoboKind::Leaves
        } else if is_choice(&self.kind, "fern") {
            GoboKind::Fern
        } else if is_choice(&self.kind, "grid") {
            GoboKind::Grid
        } else if is_choice(&self.kind, "image") {
            GoboKind::Image
        } else {
            GoboKind::Window
        }
    }

    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = GoboParams::default();
        f.choice(prefix, "kind", &mut self.kind, GOBO_KIND_NAMES);
        f.int(prefix, "panes_x", &mut self.panes_x, 1, 16);
        f.int(prefix, "panes_y", &mut self.panes_y, 1, 16);
        f.range(prefix, "bar", &mut self.bar, 0.0, 0.5, d.bar);
        f.range(prefix, "frame", &mut self.frame, 0.0, 0.5, d.frame);
        f.int(prefix, "slats", &mut self.slats, 2, 64);
        f.range(prefix, "tilt_deg", &mut self.tilt_deg, 0.0, 90.0, d.tilt_deg);
        f.range(prefix, "slat_width", &mut self.slat_width, 0.5, 1.5, d.slat_width);
        f.range(prefix, "density", &mut self.density, 0.0, 1.0, d.density);
        f.range(prefix, "scale", &mut self.scale, 0.1, 10.0, d.scale);
        f.range(prefix, "distance", &mut self.distance, 0.0, 1.0, d.distance);
        // The same kind of key as an image light's (a path into the ImageSet),
        // so the same limit: a name cut shorter than its key is no gobo.
        if self.image.chars().count() > IMAGE_KEY_LIMIT {
            self.image = self.image.chars().take(IMAGE_KEY_LIMIT).collect();
            f.push(prefix, "image");
        }
    }
}

/// Which way a light's face points, and what hangs on it.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct AimParams {
    /// -90..=90 degrees: the face turned off the direction to the centre,
    /// positive toward the viewer's right. Turned (with the pitch) within
    /// about five degrees of edge-on, the whole face fades out.
    pub yaw_deg: f32,
    /// -90..=90 degrees: the face tilted, positive upward.
    pub pitch_deg: f32,
    /// 0..=1: a honeycomb grid on the face, from none (0) to a 15 degree grid (1).
    pub grid: f32,
    /// Barn doors top, right, bottom, left as the viewer sees the light,
    /// each 0..=90: 0 folded flat (no door), 45 straight out, 90 closed.
    pub barn_doors: [f32; 4],
}

impl Default for AimParams {
    fn default() -> Self {
        AimParams { yaw_deg: 0.0, pitch_deg: 0.0, grid: 0.0, barn_doors: [0.0; 4] }
    }
}

impl AimParams {
    /// True when the aim changes nothing: facing the centre, no grid, no doors.
    pub fn is_neutral(&self) -> bool {
        self.yaw_deg == 0.0 && self.pitch_deg == 0.0 && self.grid == 0.0 && self.barn_doors.iter().all(|d| *d == 0.0)
    }

    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        f.range(prefix, "yaw_deg", &mut self.yaw_deg, -90.0, 90.0, 0.0);
        f.range(prefix, "pitch_deg", &mut self.pitch_deg, -90.0, 90.0, 0.0);
        f.range(prefix, "grid", &mut self.grid, 0.0, 1.0, 0.0);
        for (i, door) in self.barn_doors.iter_mut().enumerate() {
            f.range(prefix, &format!("barn_doors[{i}]"), door, 0.0, 90.0, 0.0);
        }
    }
}

/// The wear of a light's diffuser. The patterns vary the light around its
/// mean, which stays true, so intensity_ev keeps its meaning.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct ImperfectionParams {
    /// 0..=1: folds in the cloth.
    pub wrinkle: f32,
    /// 0..=1: specks and smudges.
    pub dust: f32,
    /// 0..=1: the cloth's weave.
    pub weave: f32,
    /// Where the folds and the specks fall.
    pub seed: u32,
}

impl Default for ImperfectionParams {
    fn default() -> Self {
        ImperfectionParams { wrinkle: 0.0, dust: 0.0, weave: 0.0, seed: 1 }
    }
}

impl ImperfectionParams {
    /// True when nothing is set: the face is clean.
    pub fn is_clear(&self) -> bool {
        !(self.wrinkle > 0.0) && !(self.dust > 0.0) && !(self.weave > 0.0)
    }

    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        f.range(prefix, "wrinkle", &mut self.wrinkle, 0.0, 1.0, 0.0);
        f.range(prefix, "dust", &mut self.dust, 0.0, 1.0, 0.0);
        f.range(prefix, "weave", &mut self.weave, 0.0, 1.0, 0.0);
    }
}

/// A shadow caster's own settings (redesign §5), on an entry of
/// `HdriParams::lights` whose `kind` is "caster". The caster multiplies what
/// is drawn before it (everything listed before it: the base layer, the base
/// image, the lights before it) by its transmission `1 - s*m + s*m*tint`,
/// where `m` is its pattern's coverage after softness and bloom and `s` its
/// strength, so it never adds light; what is listed after it is untouched.
/// The fields are plain because the block itself is the Option; a field
/// added later must be an `Option`.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct CasterParams {
    /// `CASTER_STRENGTH_RANGE`, 0..=1 (default 1): 1 blocks fully where the
    /// pattern covers, 0 is no caster.
    pub strength: f32,
    /// Linear, 0..=1 per channel (default black): what the caster lets
    /// through where it covers. Black blocks every colour; a colour lets that
    /// colour through (glass, foliage). Never above 1, so it never adds light.
    pub tint: [f32; 3],
    /// `CASTER_SOFTNESS_RANGE`, 0..=1 (default 0): blurs the whole caster (out
    /// of focus) through the exact box filter the image gobos use, so the
    /// light it lets through stays right. 0 is the sharp pattern.
    pub softness: f32,
    /// `CASTER_BLOOM_THRESHOLD_EV_RANGE`, -10..=20 (default 10): what behind
    /// the caster counts as bright: luminance above 2^bloom_threshold_ev in
    /// the map's own radiance, as the map shows it (after its intensity_ev).
    /// The sun's disc is about 2^18, a softbox at EV 3 is 8.
    pub bloom_threshold_ev: f32,
    /// `CASTER_BLOOM_STRENGTH_RANGE`, 0..=1 (default 0 = bloom off): how much
    /// that bright light eats into the caster's silhouette.
    pub bloom_strength: f32,
    /// `CASTER_BLOOM_LENGTH_RANGE`, 0..=45 degrees (default 5): how far it reaches in.
    pub bloom_length_deg: f32,
}

impl Default for CasterParams {
    fn default() -> Self {
        CasterParams { strength: 1.0, tint: [0.0; 3], softness: 0.0, bloom_threshold_ev: 10.0, bloom_strength: 0.0, bloom_length_deg: 5.0 }
    }
}

impl CasterParams {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = CasterParams::default();
        f.range(prefix, "strength", &mut self.strength, CASTER_STRENGTH_RANGE.0, CASTER_STRENGTH_RANGE.1, d.strength);
        f.color(prefix, "tint", &mut self.tint, 1.0, d.tint);
        f.range(prefix, "softness", &mut self.softness, CASTER_SOFTNESS_RANGE.0, CASTER_SOFTNESS_RANGE.1, d.softness);
        f.range(
            prefix,
            "bloom_threshold_ev",
            &mut self.bloom_threshold_ev,
            CASTER_BLOOM_THRESHOLD_EV_RANGE.0,
            CASTER_BLOOM_THRESHOLD_EV_RANGE.1,
            d.bloom_threshold_ev,
        );
        f.range(prefix, "bloom_strength", &mut self.bloom_strength, CASTER_BLOOM_STRENGTH_RANGE.0, CASTER_BLOOM_STRENGTH_RANGE.1, d.bloom_strength);
        f.range(prefix, "bloom_length_deg", &mut self.bloom_length_deg, CASTER_BLOOM_LENGTH_RANGE.0, CASTER_BLOOM_LENGTH_RANGE.1, d.bloom_length_deg);
    }
}

/// A lightning layer's own settings: an entry of `HdriParams::lights` whose
/// `kind` is "lightning" is one bolt and its flash, drawn into the sky (under
/// the weather's rain and fog, mirrored in wet ground and water) wherever its
/// placement puts it. It reads its azimuth (where it strikes), its elevation
/// (the middle of its channel), `height_deg` (from the channel's top to its
/// foot), `width_deg` (how far it wanders sideways: `LIGHTNING_WIDTH_DEG` is
/// the natural spread, wider stretches its kinks), `roll_deg`, `enabled` and
/// `name`, and this block; the light-only fields are kept but never read. It adds no layer of its own: where it sits
/// in the list does not change it. Its key is false (clamp()).
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct LightningParams {
    /// The channel's kinks and forks (clamp() holds no seed).
    pub seed: u32,
    /// `LIGHTNING_BRANCHES_RANGE`, 0..=6 (default 2): forks off the channel.
    pub branches: u32,
    /// `LIGHTNING_BRIGHTNESS_RANGE`, -10..=10 EV (default 0, the natural bolt's): the channel and its flash.
    pub brightness_ev: f32,
    /// The colour of its glow (linear, 0..=1 per channel; None is LIGHTNING_GLOW_RGB, violet): the air lit round the
    /// channel, its halo and the cloud lit at its top, and a touch of the core, which clips white. Only its hue and
    /// saturation are read (Brightness sets how bright): blue, violet or pink as rain and dust tint photographed bolts.
    pub glow_rgb: Option<[f32; 3]>,
}

impl LightningParams {
    /// The glow's colour, LIGHTNING_GLOW_RGB when none is set.
    pub fn glow(&self) -> [f32; 3] {
        self.glow_rgb.unwrap_or(LIGHTNING_GLOW_RGB)
    }
}

/// `LightningParams::branches`.
pub const LIGHTNING_BRANCHES_RANGE: (u32, u32) = (0, 6);
/// `LightningParams::brightness_ev`.
pub const LIGHTNING_BRIGHTNESS_RANGE: (f32, f32) = (-10.0, 10.0);
/// `LightningParams::glow_rgb`'s default: the violet of bolts seen through rain.
pub const LIGHTNING_GLOW_RGB: [f32; 3] = [0.62, 0.5, 1.0];
/// A lightning layer's `width_deg` at which its channel wanders as the
/// weather's own bolt does.
pub const LIGHTNING_WIDTH_DEG: f32 = 20.0;

impl Default for LightningParams {
    fn default() -> Self {
        LightningParams { seed: 1, branches: 2, brightness_ev: 0.0, glow_rgb: None }
    }
}

impl LightningParams {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = LightningParams::default();
        f.range(prefix, "brightness_ev", &mut self.brightness_ev, LIGHTNING_BRIGHTNESS_RANGE.0, LIGHTNING_BRIGHTNESS_RANGE.1, d.brightness_ev);
        if let Some(rgb) = self.glow_rgb.as_mut() {
            f.color(prefix, "glow_rgb", rgb, 1.0, LIGHTNING_GLOW_RGB);
        }
        if self.branches > LIGHTNING_BRANCHES_RANGE.1 {
            self.branches = LIGHTNING_BRANCHES_RANGE.1;
            f.push(prefix, "branches");
        }
    }
}

/// The largest `SkylineParams::seed` clamp() keeps.
pub const SKYLINE_SEED_MAX: u32 = 9_999_999;

/// `FloorParams::kind`, in the inspector's order (plan hdri-8 §3).
pub const FLOOR_KIND_NAMES: &[&str] = &["grass", "sand", "snow", "rock", "road", "plaza", "mountain", "lake", "moon", "beach"];
/// `FloorParams::pattern`, the Plaza's paving: square slabs, a herringbone of bricks, cobbles in curving rows, concrete
/// slabs with saw-cut joints, setts in fan arcs.
pub const FLOOR_PATTERN_NAMES: &[&str] = &["square", "herringbone", "cobbles", "concrete", "fan"];
/// `FloorParams::joints`, what fills the Plaza's joints: open (dark, deep, moss in patches), sand (warm, nearly flush)
/// or mortar (light, nearly flush).
pub const FLOOR_JOINT_NAMES: &[&str] = &["open", "sand", "mortar"];
/// The largest `FloorParams::seed` clamp() keeps (the panel's dice draws 0..=99999).
pub const FLOOR_SEED_MAX: u32 = 99_999;
/// Each channel of `FloorParams::tint`.
pub const FLOOR_TINT_RANGE: (f32, f32) = (0.0, 1.0);
/// `FloorParams::detail_m`, the near reach R in metres.
pub const FLOOR_DETAIL_RANGE: (f32, f32) = (10.0, 100.0);
/// `FloorParams::eye_m`, the eye over the ground in metres: a person's to a roof's over the street (a room's
/// `RoomParams::roof_m` sees the ground outside from there). The panel's slider is logarithmic over it, so a person's
/// eye keeps most of its travel; an eye over EYE_M (2 m) lays the fog's ground under it too.
pub const FLOOR_EYE_RANGE: (f32, f32) = (0.5, 1000.0);
/// Grass: `grass_length_m`, metres.
pub const FLOOR_GRASS_LENGTH_RANGE: (f32, f32) = (0.02, 0.6);
/// Grass: `dryness`.
pub const FLOOR_DRYNESS_RANGE: (f32, f32) = (0.0, 1.0);
/// Grass: `wind`.
pub const FLOOR_WIND_RANGE: (f32, f32) = (0.0, 1.0);
/// Sand: `ripples`.
pub const FLOOR_RIPPLES_RANGE: (f32, f32) = (0.0, 1.0);
/// Sand: `dunes`.
pub const FLOOR_DUNES_RANGE: (f32, f32) = (0.0, 1.0);
/// Snow: `softness`.
pub const FLOOR_SOFTNESS_RANGE: (f32, f32) = (0.0, 1.0);
/// Snow: `sparkle`.
pub const FLOOR_SPARKLE_RANGE: (f32, f32) = (0.0, 1.0);
/// Rock: `stone_m`, metres.
pub const FLOOR_STONE_RANGE: (f32, f32) = (0.05, 2.0);
/// Rock: `gravel`.
pub const FLOOR_GRAVEL_RANGE: (f32, f32) = (0.0, 1.0);
/// Road: `lanes` (up to 8, as a tunnel's road had).
pub const FLOOR_LANES_RANGE: (u32, u32) = (1, 8);
/// Road: `lane_width_m`, metres.
pub const FLOOR_LANE_WIDTH_RANGE: (f32, f32) = (2.0, 5.0);
/// Road: `beside`, what lies beside the road: Grass (a gravel shoulder giving way to the grass over a verge, then a
/// field), Gravel, Concrete, Sand, or Room (the colour of the floor of the room standing on the ground: a tunnel's
/// walkways in its own concrete, `beside_color`).
pub const ROAD_BESIDE_NAMES: &[&str] = &["grass", "gravel", "concrete", "sand", "room"];
/// Road: `wear`.
pub const FLOOR_WEAR_RANGE: (f32, f32) = (0.0, 1.0);
/// Road: `curve`, which way the road bends ahead: straight, or round to the left or the right (`RoadCurve`).
pub const ROAD_CURVE_NAMES: &[&str] = &["straight", "left", "right"];
/// Road: `curve_radius_m`, the bend's radius in metres (a hairpin to a motorway's sweep).
pub const FLOOR_CURVE_RADIUS_RANGE: (f32, f32) = (20.0, 2000.0);
/// Road: `curve_start_m`, where the bend starts along the road, metres ahead of the viewer; 0 or less puts the viewer
/// on the bend, which began that far behind.
pub const FLOOR_CURVE_START_RANGE: (f32, f32) = (-300.0, 500.0);
/// Road: `guardrail`, the steel guardrail along the road's edges (`RoadGuardrail`, guardrail.rs): none, on the
/// left, on the right or on both sides.
pub const ROAD_GUARDRAIL_NAMES: &[&str] = &["none", "left", "right", "both"];
/// Plaza: `tile_m`, metres (a sett of 10 cm to a car park's concrete slab of 6 m).
pub const FLOOR_TILE_RANGE: (f32, f32) = (0.1, 6.0);
/// Mountain: `drop_m`, the drop below the summit in metres.
pub const FLOOR_DROP_RANGE: (f32, f32) = (100.0, 3000.0);
/// Mountain: `ruggedness`.
pub const FLOOR_RUGGEDNESS_RANGE: (f32, f32) = (0.0, 1.0);
/// Mountain: `snow_line`, a share of the drop.
pub const FLOOR_SNOW_LINE_RANGE: (f32, f32) = (0.0, 1.0);
/// Lake: `far_shore_m`, metres.
pub const FLOOR_FAR_SHORE_RANGE: (f32, f32) = (50.0, 5000.0);
/// Lake: `lake_ripples`.
pub const FLOOR_LAKE_RIPPLES_RANGE: (f32, f32) = (0.0, 1.0);
/// Lake: `shore`, the share of the turn behind the viewer that is land.
pub const FLOOR_SHORE_RANGE: (f32, f32) = (0.0, 1.0);
/// Road, Plaza, Rock, Sand: `overgrowth`, the plants neglected ground sprouts (0: none).
pub const FLOOR_OVERGROWTH_RANGE: (f32, f32) = (0.0, 1.0);
/// Road: `markings_style`, what the road is laid and painted as (`RoadStyle`): a road, or an airport's runway.
pub const ROAD_STYLE_NAMES: &[&str] = &["road", "runway"];
/// Road as a runway: `runway_width_m`, metres (a small airfield's 18 m to an older wide runway's 60 m).
pub const RUNWAY_WIDTH_RANGE: (f32, f32) = (18.0, 60.0);
/// Road as a runway: `runway_number`, its designation, the landing heading in tens of degrees.
pub const RUNWAY_NUMBER_RANGE: (u32, u32) = (1, 36);
/// Road as a runway: `runway_letter`, the letter a parallel runway carries under its number (`RunwayLetter`).
pub const RUNWAY_LETTER_NAMES: &[&str] = &["none", "left", "centre", "right"];
/// Road as a runway: `runway_threshold_m`, how far past its threshold the viewer stands, metres (less than 0: before
/// it, on its paved area within RUNWAY_PAD_M, on the ground the approach crosses beyond, out to the approach lights'
/// last barrette 900 m before it).
pub const RUNWAY_THRESHOLD_RANGE: (f32, f32) = (-900.0, 1500.0);
/// A runway's length from threshold to threshold, metres: the pavement ends at both, each end painted alike. The
/// floor's runway shader repeats it by hand (makepad-floor's road.rs `rw_len`): change both together.
pub const RUNWAY_LENGTH_M: f32 = 3000.0;
/// Before either threshold the pavement runs on this far as a paved area without paint (its blast pad), the approach
/// lights there set into it. The floor's runway shader repeats it by hand (makepad-floor's road.rs `rw_pad`): change
/// both together.
pub const RUNWAY_PAD_M: f32 = 60.0;
/// Road as a runway: `runway_lights_ev`, the lights' brightness in stops over their own.
pub const RUNWAY_LIGHTS_EV_RANGE: (f32, f32) = (-4.0, 4.0);
/// Road as a runway: `runway_hill_m`, the height of the hill the town round the airport climbs beyond the runway's far
/// end, metres (0: level land, the town on it and hidden by the skyline's trees as at a lowland airfield).
pub const RUNWAY_HILL_RANGE: (f32, f32) = (0.0, 400.0);
/// Road: `weathering`, how old its surface is (0 today's look, 1 an old airfield's).
pub const ROAD_WEATHERING_RANGE: (f32, f32) = (0.0, 1.0);
/// Beach: `beach_water_m`, how far the viewer stands up the beach from the waterline, metres.
pub const FLOOR_BEACH_WATER_RANGE: (f32, f32) = (1.0, 40.0);
/// Beach: `beach_width_m`, the beach's width from the waterline to the vegetation line, metres.
pub const FLOOR_BEACH_WIDTH_RANGE: (f32, f32) = (8.0, 60.0);
/// Beach: `beach_wrack`, how much wrack (weed, shell and coral bits) the high-tide lines hold (0: none).
pub const FLOOR_BEACH_WRACK_RANGE: (f32, f32) = (0.0, 1.0);
/// Beach: `beach_wind_ms`, the wind over the sea 10 m up, metres a second: from a glassy lagoon (0) through the trade
/// wind (5-8: a ruffled lagoon, a few whitecaps on the ocean past the reef) to a gale's whitecaps everywhere (20).
pub const FLOOR_BEACH_WIND_RANGE: (f32, f32) = (0.0, 20.0);
/// Beach: `beach_sand`, what the sand is made of (`BeachSand`): white coral sand, the beach as it has always been
/// drawn, or yellow quartz sand, a mainland beach's golden sand.
pub const BEACH_SAND_NAMES: &[&str] = &["white coral", "yellow quartz"];
/// The words the panel shows for BEACH_SAND_NAMES.
pub const BEACH_SAND_LABELS: &[&str] = &["White coral", "Yellow quartz"];
/// Grass, a football pitch: `mow_stripes`, the mowing stripes' strength (0: none; 1 about 0.7 stops between a light
/// and a dark band seen along their lean).
pub const FLOOR_MOW_STRIPES_RANGE: (f32, f32) = (0.0, 1.0);
/// Grass, a football pitch: `stripe_width_m`, one mown band's width, metres (fitted to a whole number of bands over
/// the pitch's length).
pub const FLOOR_STRIPE_WIDTH_RANGE: (f32, f32) = (3.0, 10.0);
/// Grass: `pitch_marks`, the line paint: none, or a football pitch's (105 x 68 m, FIFA's layout).
pub const PITCH_MARKS_NAMES: &[&str] = &["none", "football"];
/// Grass, a football pitch: `pitch_wear`, the turf worn thin where the play wears it (0: none).
pub const FLOOR_PITCH_WEAR_RANGE: (f32, f32) = (0.0, 1.0);
/// Grass, a football pitch: each axis of `pitch_centre_m`, the centre spot from the viewer's foot, metres.
pub const FLOOR_PITCH_CENTRE_RANGE: (f32, f32) = (-200.0, 200.0);

/// The floor (plan hdri-8): the map's lower hemisphere in Sky mode as a ground of one kind, seen from `eye_m` over
/// it. The engine draws its far model (`hdri/floor.rs`) from these settings alone; the app renders the near relief on
/// the graphics card (makepad-floor) and hands it over. Every kind's own fields are kept whatever the kind, so a
/// switch back finds them as they were; a kind reads only its own (§3's tables). None, or `on` false, is no floor:
/// every map is then the floorless one, bit for bit.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct FloorParams {
    pub on: bool,
    /// One of FLOOR_KIND_NAMES. Read through `kind()`.
    pub kind: String,
    /// 0..=FLOOR_SEED_MAX.
    pub seed: u32,
    /// Linear RGB 0..=1, multiplies the kind's own albedo.
    pub tint: [f32; 3],
    /// The near reach R, metres (FLOOR_DETAIL_RANGE): the relief at full detail within it, faded by 2R.
    pub detail_m: f32,
    /// The eye over the ground, metres (FLOOR_EYE_RANGE).
    pub eye_m: f32,
    /// Grass: the blades' length, metres.
    pub grass_length_m: f32,
    /// Grass: 0 green, 1 golden with bare soil.
    pub dryness: f32,
    /// Grass: the blades' lean and its sheen.
    pub wind: f32,
    /// Sand: the ripples' size.
    pub ripples: f32,
    /// Sand: the dunes' height.
    pub dunes: f32,
    /// Snow: 1 smooth pillows, 0 wind-carved ridges.
    pub softness: f32,
    /// Snow: the glints' density.
    pub sparkle: f32,
    /// Rock: the stones' size, metres.
    pub stone_m: f32,
    /// Rock: the gravel's share between the stones.
    pub gravel: f32,
    /// Road: lanes of 3.5 m, FLOOR_LANES_RANGE. A runway sets its own (`paved`).
    pub lanes: u32,
    /// Road: its heading, degrees in the map's own frame, wrapped to 0..360 (a light's azimuth).
    pub heading_deg: f32,
    /// Road: the wheel tracks' wear.
    pub wear: f32,
    /// Road: the painted centre and edge lines.
    pub markings: bool,
    /// Plaza: the tiles' size, metres.
    pub tile_m: f32,
    /// Plaza: one of FLOOR_PATTERN_NAMES. Read through `pattern()`.
    pub pattern: String,
    /// Mountain: the drop below the summit, metres.
    pub drop_m: f32,
    /// Mountain: the valley's ruggedness.
    pub ruggedness: f32,
    /// Mountain: the snow line, a share of the drop.
    pub snow_line: f32,
    /// Lake: the far shore's distance, metres (without the skyline).
    pub far_shore_m: f32,
    /// Lake: the ripples on the water.
    pub lake_ripples: f32,
    /// Lake: the share of the turn behind the viewer that is land (0: a jetty in open water).
    pub shore: f32,
    /// Road: each lane's width, metres (FLOOR_LANE_WIDTH_RANGE). None (a file saved before it): 3.5. A runway sets
    /// its own (`paved`).
    pub lane_width_m: Option<f32>,
    /// Road: what lies beside it (`ROAD_BESIDE_NAMES`). None: grass.
    pub beside: Option<String>,
    /// Road beside "room": the colour there (linear albedo 0..=1), the floor colour of the room standing on the
    /// ground (a hybrid studio's map sets it from its room). None: a mid grey concrete.
    pub beside_color: Option<[f32; 3]>,
    /// Road: which way it bends ahead (`ROAD_CURVE_NAMES`). None: straight. A runway is straight whatever it says
    /// (`signed_curve_radius`), and so takes neither the radius nor the start.
    pub curve: Option<String>,
    /// Road: the bend's radius, metres (FLOOR_CURVE_RADIUS_RANGE). None: 150.
    pub curve_radius_m: Option<f32>,
    /// Road: where the bend starts, metres ahead along the road (FLOOR_CURVE_START_RANGE); 0 or less: the viewer
    /// stands on the bend, which began that far behind. None: 30. A room standing on the road (a tunnel, a bridge)
    /// keeps the bend past its mouths.
    pub curve_start_m: Option<f32>,
    /// Road: where the eye stands across it, metres off its centre line (+ to the left of Heading), within the
    /// asphalt's half width (`road_across_limit`): out to either edge, inside a guardrail's beam. The whole road moves
    /// under the eye: its lanes, bend and guardrail with it. None: 0, the centre line. A runway keeps its centre line.
    pub road_across_m: Option<f32>,
    /// Road: the guardrail along its edges (`ROAD_GUARDRAIL_NAMES`). None: none.
    pub guardrail: Option<String>,
    /// Plaza: what fills the joints (`FLOOR_JOINT_NAMES`). None: open, as before the fills.
    pub joints: Option<String>,
    /// Road, Plaza, Rock, Sand: the plants neglected ground sprouts, 0..1 (FLOOR_OVERGROWTH_RANGE): tufts of the Grass
    /// kind's blades out of a road's cracks and seams and over its edge, in a plaza's joints, in rock's crevices and at
    /// the foot of its stones, in clumps on sand. None or 0: none, every floor as before.
    pub overgrowth: Option<f32>,
    /// Road: what it is laid and painted as (`ROAD_STYLE_NAMES`): a road, or an airport's runway: `runway_width_m`
    /// wide whatever the lanes (it is paved in strips of about 6 m), straight from its threshold `runway_threshold_m`
    /// behind the viewer to the far one RUNWAY_LENGTH_M on, paved on unpainted RUNWAY_PAD_M before either threshold,
    /// the ground beside it all round past its ends, with no
    /// lanes' wheel tracks; Markings paint it as a runway (threshold bars, its number, the centre line, the touchdown
    /// zone's bars, side stripes), with the tyres' rubber black over its touchdown zones. None: a road.
    pub markings_style: Option<String>,
    /// Road as a runway: its width, metres (RUNWAY_WIDTH_RANGE). None: 45.
    pub runway_width_m: Option<f32>,
    /// Road as a runway: its number (RUNWAY_NUMBER_RANGE), painted past the threshold the viewer has behind; the far
    /// end carries the reciprocal (18 more or less). None: 27.
    pub runway_number: Option<u32>,
    /// Road as a runway: the letter under its number (`RUNWAY_LETTER_NAMES`). None: none.
    pub runway_letter: Option<String>,
    /// Road as a runway: how far past its threshold the viewer stands, metres (RUNWAY_THRESHOLD_RANGE; less than 0:
    /// before it). None: 70, the threshold bars and the number behind, the touchdown zone ahead.
    pub runway_threshold_m: Option<f32>,
    /// Road as a runway: its lights (runway.rs `RunwayLights`), lit from dusk as the street lamps are: warm edge rows
    /// with a pool of light under each, yellow over the last 600 m; the centre row, white, then red and white, then
    /// red toward the end, and the touchdown zone's barrettes, each lighting a short wedge of the pavement along its
    /// beam; the bars across both ends, green seen from outside and red from on the runway, and the threshold's wing
    /// bars; PAPI beside the aiming point; the approach lights before the threshold; the parallel taxiway's blue edge
    /// lights; lit signs beside the runway and its links; and round the airport the terminal's lit front over its
    /// paved apron, its apron's floodlights, two hangars with their doors open and lit, the tower,
    /// masts with red lights and a town of street lamps and lit windows on dark buildings, most of it climbing a hill beyond the runway's far end (the far ones
    /// hidden where the skyline stands nearer). The terminal and its apron, the hangars, the tower, the town's
    /// buildings, the signs and the hill come in over the last of dusk; by day only the runway's and the taxiway's fittings show. None: on.
    pub runway_lights: Option<bool>,
    /// Road as a runway: the lights' brightness, stops over their own (RUNWAY_LIGHTS_EV_RANGE), the town's and the
    /// terminal's with them. None: 0.
    pub runway_lights_ev: Option<f32>,
    /// Road as a runway: the height of the hill the town climbs beyond the runway's far end, metres (RUNWAY_HILL_RANGE;
    /// 0: level land). None: 200.
    pub runway_hill_m: Option<f32>,
    /// Road: how old its surface is (ROAD_WEATHERING_RANGE): the binder worn off the stones in pale ravelled flecks of
    /// every size, gathered in drifts and along the joints; its stretches laid at different times in different tones
    /// between straight sawn joints; mottled stains; the cracks sealed with tar; the paint thin and broken where the
    /// surface under it ravelled (a runway's an old airfield's faint ghost of its marks by 1). None or 0: the surface
    /// as it was drawn before.
    pub weathering: Option<f32>,
    /// Road beside grass: the field's own tint (each channel 0..FLOOR_TINT_RANGE's most): the field is then the Grass
    /// at the floor's Dryness under it, and the Tint the road's alone. None: as before, the Grass at its default
    /// dryness under the floor's Tint.
    pub field_tint: Option<[f32; 3]>,
    /// Beach: how far up the beach from the waterline the viewer stands, metres (FLOOR_BEACH_WATER_RANGE). None: 6.
    pub beach_water_m: Option<f32>,
    /// Beach: the way the sea lies from the viewer, degrees in the map's own frame (a light's azimuth), wrapped to
    /// 0..360; the island's land lies the other way. None: 90 (east).
    pub beach_heading_deg: Option<f32>,
    /// Beach: the beach's width from the waterline to the vegetation line, metres (FLOOR_BEACH_WIDTH_RANGE). None: 17.
    pub beach_width_m: Option<f32>,
    /// Beach: how much wrack the high-tide lines hold, 0..1 (FLOOR_BEACH_WRACK_RANGE). None: 0.5.
    pub beach_wrack: Option<f32>,
    /// Beach: the wind over the sea, m/s 10 m up (FLOOR_BEACH_WIND_RANGE): the waves' spectrum, their slopes, the
    /// whitecaps and the swell breaking on the reef follow it. None: 6, the trade wind.
    pub beach_wind_ms: Option<f32>,
    /// Things standing on the ground as meshes (mesh_scene.rs), each a shape set down at a point beside the viewer on
    /// the plane at -eye_m: drawn over every kind outside a room (a hybrid room's outside leaves them out), their
    /// shadows cast on a Road, a Grass field and a Plaza only (the kinds whose ground the CPU knows). None or empty:
    /// none, every floor as before.
    pub props: Option<PropsParams>,
    /// Grass, a football pitch (plan hdri-stadium stage 1; the stripes, the line paint or the wear makes the field
    /// one, `is_pitch`, with or without a stadium; the other pitch settings only shape it): the mowing stripes'
    /// strength, 0..1 (FLOOR_MOW_STRIPES_RANGE): bands mown alternately back and forth, so their blades lean one way
    /// or the other and a band reads light or dark by the view. None or 0: none.
    pub mow_stripes: Option<f32>,
    /// Grass, a football pitch: one band's width, metres (FLOOR_STRIPE_WIDTH_RANGE). None: 5.5.
    pub stripe_width_m: Option<f32>,
    /// Grass, a football pitch: a second, weaker set of bands mown across the first (a checked pitch). None: no.
    pub stripes_crossed: Option<bool>,
    /// Grass: the line paint (`PITCH_MARKS_NAMES`). None: none.
    pub pitch_marks: Option<String>,
    /// Grass, a football pitch: the turf worn thin and to soil where the play wears it (the goalmouths, the corners,
    /// the touchlines, the centre circle), 0..1 (FLOOR_PITCH_WEAR_RANGE). None: 0.
    pub pitch_wear: Option<f32>,
    /// Grass, a football pitch: its centre spot from the viewer's foot, metres east and north
    /// (FLOOR_PITCH_CENTRE_RANGE each). None: under the viewer.
    pub pitch_centre_m: Option<[f32; 2]>,
    /// Grass, a football pitch: the azimuth its length runs along, degrees (a light's: 0 north, 90 east), wrapped to
    /// 0..360. None: 0.
    pub pitch_heading_deg: Option<f32>,
    /// Beach: what the sand is made of (BEACH_SAND_NAMES; `beach_sand_kind`). None: white coral, the beach as it was.
    pub beach_sand: Option<String>,
    /// Lake: open sea (the yacht scenes): the water runs on to the horizon all round, under the wind sea of the
    /// Beach's ocean (its spectrum for `OpenSeaParams::wind_ms`), with a ship's wake on it if it has one. None: a lake.
    pub open_sea: Option<OpenSeaParams>,
    /// Mountain: drawn as the baked ranges (`ranges`; the eroded ranges' grids, baked from the seed by the app when
    /// first shown and cached) instead of the noise valley. None: the noise valley, as before.
    pub ranges: Option<bool>,
    /// A yacht's deck standing on it (props "yacht aft deck" or "yacht foredeck"): its own lights' switches
    /// (`YachtParams`). None: as before, the deck's lights on after dusk and no roof lamps.
    pub yacht: Option<YachtParams>,
}

/// The switches of a yacht's own lights (`FloorParams::yacht`, the Yacht place's knobs, yacht_scene.rs): each None
/// is its default.
#[derive(Clone, Debug, Default, PartialEq, SerJson, DeJson)]
pub struct YachtParams {
    /// The yacht's own lights after dusk: its deck lamps, its LED strip, their lenses' glow and the lights under its
    /// hull (yacht/lights.rs). None: on.
    pub lights: Option<bool>,
    /// The foredeck's roof lamps: floods and spots on the wheelhouse's brow lighting the foredeck ahead
    /// (yacht/lights.rs `roof_lamps`). None: off.
    pub roof_lamps: Option<bool>,
}

/// Typed view of `FloorParams::beach_sand`, in BEACH_SAND_NAMES' order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BeachSand {
    WhiteCoral,
    YellowQuartz,
}

impl BeachSand {
    pub const ALL: [BeachSand; 2] = [BeachSand::WhiteCoral, BeachSand::YellowQuartz];

    /// The string stored in `FloorParams::beach_sand`.
    pub fn as_str(self) -> &'static str {
        BEACH_SAND_NAMES[self as usize]
    }
}

/// A Lake as the open sea (`FloorParams::open_sea`): the wind over it 10 m up (m/s, FLOOR_BEACH_WIND_RANGE) and the
/// wake of the ship the viewer stands on, if it is under way.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct OpenSeaParams {
    pub wind_ms: f32,
    /// The azimuth the wind blows from, degrees (a light's: 0 north).
    pub wind_from_deg: f32,
    pub wake: Option<WakeParams>,
}

/// The wake of the ship under the viewer (yacht/wake.rs): its heading (the azimuth it moves toward, degrees), its
/// speed (m/s, WAKE_SPEED_RANGE), its beam at the stern and its length (metres), and how far behind the eye its transom
/// stands along its track (metres).
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct WakeParams {
    pub heading_deg: f32,
    pub speed_ms: f32,
    pub beam_m: f32,
    pub length_m: f32,
    pub stern_m: f32,
}

pub const WAKE_SPEED_RANGE: (f32, f32) = (2.0, 20.0);
pub const WAKE_BEAM_RANGE: (f32, f32) = (1.0, 30.0);
pub const WAKE_LENGTH_RANGE: (f32, f32) = (4.0, 150.0);
pub const WAKE_STERN_RANGE: (f32, f32) = (0.0, 100.0);

/// Typed view of `FloorParams::markings_style`, in ROAD_STYLE_NAMES' order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RoadStyle {
    Road,
    Runway,
}

/// Typed view of `FloorParams::runway_letter`, in RUNWAY_LETTER_NAMES' order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RunwayLetter {
    None,
    Left,
    Centre,
    Right,
}

/// The things standing on a floor's ground (`FloorParams::props`).
#[derive(Clone, Debug, Default, PartialEq, SerJson, DeJson)]
pub struct PropsParams {
    pub items: Vec<PropItem>,
}

/// One thing standing on the ground: its shape (PROP_SHAPE_NAMES), where its foot stands (metres east and north of
/// the viewer, in the map's own frame: north is azimuth 0), its turn about the vertical (degrees, counter-clockwise
/// seen from above), its size (PROP_SCALE_RANGE times the shape's own) and its seed. A pylon's turn is its line's
/// heading (0: the line runs north and south, 90: east and west), its size is left at its own (its height sets its
/// proportions), and its height is `height_m` (PROP_PYLON_HEIGHT_RANGE; None: 32 to 54 m from its seed). A group laid
/// along a line (a group of palms, a bush, a beach's litter) stands along the line through its point at the heading
/// `turn_deg` (0: the line runs north and south), `length_m` long (PROP_LENGTH_RANGE; None: 40 m), a group of palms or
/// a beach's litter with `count` things (PROP_COUNT_RANGE; None: a dozen palms, about forty pieces; a bush fills its
/// length with its runs and ranks and takes no count); the side the heading turns right to (east of a line running
/// north) is its front: the palms lean out over it, the bush faces it and its litter lies before it.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct PropItem {
    pub shape: String,
    pub east_m: f32,
    pub north_m: f32,
    pub turn_deg: Option<f32>,
    pub scale: Option<f32>,
    pub seed: Option<u32>,
    pub height_m: Option<f32>,
    pub length_m: Option<f32>,
    pub count: Option<u32>,
}

impl Default for PropItem {
    fn default() -> Self {
        PropItem { shape: PROP_SHAPE_NAMES[0].to_string(), east_m: 0.0, north_m: 10.0, turn_deg: None, scale: None, seed: None, height_m: None, length_m: None, count: None }
    }
}

/// The shapes a prop may take: plain test shapes the mesh carrier is proved with (a 2 x 1 x 1 m concrete box, a
/// 7 m lattice tower of 4 cm steel bars, a red ball 1.4 m across), and a lattice power pylon with its line (power.rs:
/// a suspension tower, or a tension tower where the line is anchored), its wires running to the towers either side and
/// on along its heading; and the groups laid along a line: coconut palms (palm.rs), a coastal bush (bush.rs) and the
/// things a beach is littered with (beach_litter.rs); and a motoryacht's aft deck round the eye (yacht/mod.rs: its foot on
/// the water under the eye, its stern toward the item's turn), and a motor yacht's foredeck round the eye (yacht/fore.rs:
/// the coach roof the viewer stands on, the bow lounge, the bow; its bow toward the item's turn).
pub const PROP_SHAPE_NAMES: &[&str] = &["box", "lattice", "ball", "pylon", "tension pylon", "palms", "bush", "beach litter", "yacht aft deck", "yacht foredeck", "summit ruin"];
/// How far from the viewer a prop's foot may stand along each axis, metres, and its size range.
pub const PROP_REACH_M: f32 = 2000.0;
pub const PROP_SCALE_RANGE: (f32, f32) = (0.1, 10.0);
pub const PROP_SEED_MAX: u32 = 9999;
/// A group's line, metres, and how many things it may hold.
pub const PROP_LENGTH_RANGE: (f32, f32) = (2.0, 400.0);
pub const PROP_COUNT_RANGE: (u32, u32) = (1, 200);
/// A pylon's height range, metres (`PropItem::height_m`).
pub const PROP_PYLON_HEIGHT_RANGE: (f32, f32) = (20.0, 60.0);

/// Typed view of `FloorParams::curve`, in ROAD_CURVE_NAMES' order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RoadCurve {
    Straight,
    Left,
    Right,
}

/// Typed view of `FloorParams::guardrail`, in ROAD_GUARDRAIL_NAMES' order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RoadGuardrail {
    None,
    Left,
    Right,
    Both,
}
/// Typed view of `FloorParams::beside`, in ROAD_BESIDE_NAMES' order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RoadBeside {
    Grass,
    Gravel,
    Concrete,
    Sand,
    Room,
}

impl Default for FloorParams {
    fn default() -> Self {
        FloorParams {
            on: true,
            kind: "grass".to_string(),
            seed: 1,
            tint: [1.0, 1.0, 1.0],
            detail_m: 30.0,
            eye_m: 1.7,
            grass_length_m: 0.15,
            dryness: 0.2,
            wind: 0.3,
            ripples: 0.5,
            dunes: 0.4,
            softness: 0.6,
            sparkle: 0.3,
            stone_m: 0.4,
            gravel: 0.4,
            lanes: 2,
            heading_deg: 0.0,
            wear: 0.3,
            markings: true,
            tile_m: 0.5,
            pattern: "square".to_string(),
            drop_m: 800.0,
            ruggedness: 0.5,
            snow_line: 0.6,
            far_shore_m: 600.0,
            lake_ripples: 0.3,
            shore: 0.4,
            lane_width_m: None,
            beside: None,
            beside_color: None,
            curve: None,
            curve_radius_m: None,
            curve_start_m: None,
            road_across_m: None,
            guardrail: None,
            joints: None,
            overgrowth: None,
            markings_style: None,
            runway_width_m: None,
            runway_number: None,
            runway_letter: None,
            runway_threshold_m: None,
            runway_lights: None,
            runway_lights_ev: None,
            runway_hill_m: None,
            weathering: None,
            field_tint: None,
            beach_water_m: None,
            beach_heading_deg: None,
            beach_width_m: None,
            beach_wrack: None,
            beach_wind_ms: None,
            props: None,
            mow_stripes: None,
            stripe_width_m: None,
            stripes_crossed: None,
            pitch_marks: None,
            pitch_wear: None,
            pitch_centre_m: None,
            pitch_heading_deg: None,
            beach_sand: None,
            open_sea: None,
            ranges: None,
            yacht: None,
        }
    }
}

/// Typed view of `FloorParams::kind`, in FLOOR_KIND_NAMES' order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FloorKind {
    Grass,
    Sand,
    Snow,
    Rock,
    Road,
    Plaza,
    Mountain,
    Lake,
    Moon,
    Beach,
}

impl FloorKind {
    pub const ALL: [FloorKind; 10] =
        [FloorKind::Grass, FloorKind::Sand, FloorKind::Snow, FloorKind::Rock, FloorKind::Road, FloorKind::Plaza, FloorKind::Mountain, FloorKind::Lake, FloorKind::Moon, FloorKind::Beach];

    /// The string stored in `FloorParams::kind`.
    pub fn as_str(self) -> &'static str {
        FLOOR_KIND_NAMES[self as usize]
    }
}

/// Typed view of `FloorParams::pattern`, in FLOOR_PATTERN_NAMES' order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FloorPattern {
    Square,
    Herringbone,
    Cobbles,
    Concrete,
    Fan,
}

/// Typed view of `FloorParams::joints`, in FLOOR_JOINT_NAMES' order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlazaJoints {
    Open,
    Sand,
    Mortar,
}

impl FloorParams {
    /// The kind; an unknown string is Grass, as clamp() makes it.
    pub fn kind(&self) -> FloorKind {
        FloorKind::ALL.into_iter().find(|kind| is_choice(&self.kind, kind.as_str())).unwrap_or(FloorKind::Grass)
    }

    /// The yacht's own lights after dusk (`YachtParams::lights`; None: on).
    pub fn yacht_lights(&self) -> bool {
        self.yacht.as_ref().and_then(|y| y.lights).unwrap_or(true)
    }

    /// The foredeck's roof lamps (`YachtParams::roof_lamps`; None: off).
    pub fn yacht_roof_lamps(&self) -> bool {
        self.yacht.as_ref().and_then(|y| y.roof_lamps).unwrap_or(false)
    }

    /// Whether this floor is a Mountain drawn as the baked ranges (`ranges`).
    pub fn draws_ranges(&self) -> bool {
        self.ranges == Some(true) && self.kind() == FloorKind::Mountain
    }

    /// The Plaza's paving; an unknown string is Square, as clamp() makes it.
    pub fn pattern(&self) -> FloorPattern {
        if is_choice(&self.pattern, "herringbone") {
            FloorPattern::Herringbone
        } else if is_choice(&self.pattern, "cobbles") {
            FloorPattern::Cobbles
        } else if is_choice(&self.pattern, "concrete") {
            FloorPattern::Concrete
        } else if is_choice(&self.pattern, "fan") {
            FloorPattern::Fan
        } else {
            FloorPattern::Square
        }
    }

    /// Plaza: what fills the joints; None or an unknown string is Open.
    pub fn joints(&self) -> PlazaJoints {
        match self.joints.as_deref() {
            Some(j) if is_choice(j, "sand") => PlazaJoints::Sand,
            Some(j) if is_choice(j, "mortar") => PlazaJoints::Mortar,
            _ => PlazaJoints::Open,
        }
    }

    /// Road: each lane's width (3.5 m when None).
    pub fn lane_width(&self) -> f32 {
        self.lane_width_m.unwrap_or(3.5)
    }

    /// Road: what lies beside it; None or an unknown string is Grass.
    pub fn beside(&self) -> RoadBeside {
        match self.beside.as_deref() {
            Some(b) if is_choice(b, "gravel") => RoadBeside::Gravel,
            Some(b) if is_choice(b, "concrete") => RoadBeside::Concrete,
            Some(b) if is_choice(b, "sand") => RoadBeside::Sand,
            Some(b) if is_choice(b, "room") => RoadBeside::Room,
            _ => RoadBeside::Grass,
        }
    }

    /// Road: the verge between the road's edge and what lies beside it, metres: Grass's gravel shoulder giving way to
    /// the grass (3 m), none for the others (they meet the asphalt at its edge) and on a runway 1.2 m (an airfield's
    /// lawn mown to its pavement's crumbled edge, standing on it in loose clumps: the GPU's `rwy_verge`).
    pub fn verge_m(&self) -> f32 {
        match self.beside() { RoadBeside::Grass if self.runway() => 1.2, RoadBeside::Grass => 3.0, _ => 0.0 }
    }

    /// Road: which way it bends; None or an unknown string is Straight.
    pub fn curve(&self) -> RoadCurve {
        match self.curve.as_deref() {
            Some(c) if is_choice(c, "left") => RoadCurve::Left,
            Some(c) if is_choice(c, "right") => RoadCurve::Right,
            _ => RoadCurve::Straight,
        }
    }

    /// Road: the bend's radius, metres (150 when None).
    pub fn curve_radius(&self) -> f32 {
        self.curve_radius_m.unwrap_or(150.0)
    }

    /// Road: where the bend starts, metres ahead (30 when None; 0 or less: the viewer stands on it).
    pub fn curve_start(&self) -> f32 {
        self.curve_start_m.unwrap_or(30.0)
    }

    /// Road: how far the eye stands off its centre line, metres, + to the left of Heading (0 when None, on a runway,
    /// or not a number).
    pub fn road_across(&self) -> f32 {
        match self.road_across_m {
            Some(a) if a.is_finite() && !self.runway() => a,
            _ => 0.0,
        }
    }

    /// Road: the farthest the eye stands off its centre line either way, metres: the asphalt's half width, so a
    /// guardrail's beam (`guardrail::RAIL_OFF_EDGE` past the edge) and the lamps' poles stand clear of the eye (0 on a
    /// runway).
    pub fn road_across_limit(&self) -> f32 {
        if self.runway() {
            return 0.0;
        }
        let (lanes, lane) = self.paved();
        0.5 * lanes as f32 * lane
    }

    /// Road: the bend's radius signed by its way, as the GPU ask takes it: 0 straight, negative to the left, positive
    /// to the right.
    pub fn signed_curve_radius(&self) -> f32 {
        // a runway is straight, its lights laid in straight rows
        if self.runway() {
            return 0.0;
        }
        match self.curve() {
            RoadCurve::Straight => 0.0,
            RoadCurve::Left => -self.curve_radius(),
            RoadCurve::Right => self.curve_radius(),
        }
    }

    /// Road: the guardrail along its edges; None or an unknown string is none.
    pub fn guardrail(&self) -> RoadGuardrail {
        match self.guardrail.as_deref() {
            Some(c) if is_choice(c, "left") => RoadGuardrail::Left,
            Some(c) if is_choice(c, "right") => RoadGuardrail::Right,
            Some(c) if is_choice(c, "both") => RoadGuardrail::Both,
            _ => RoadGuardrail::None,
        }
    }

    /// Road: what it is laid and painted as; None or an unknown string is a road.
    pub fn style(&self) -> RoadStyle {
        match self.markings_style.as_deref() {
            Some(c) if is_choice(c, "runway") => RoadStyle::Runway,
            _ => RoadStyle::Road,
        }
    }

    /// True when the floor is a Road laid as a runway (`style`).
    pub fn runway(&self) -> bool {
        self.kind() == FloorKind::Road && self.style() == RoadStyle::Runway
    }

    /// Road as a runway: its width, metres (45 when None).
    pub fn runway_width(&self) -> f32 {
        self.runway_width_m.unwrap_or(45.0)
    }

    /// Road as a runway: its number (27 when None).
    pub fn runway_number(&self) -> u32 {
        self.runway_number.unwrap_or(27)
    }

    /// Road as a runway: the letter under its number; None or an unknown string is none.
    pub fn runway_letter(&self) -> RunwayLetter {
        match self.runway_letter.as_deref() {
            Some(c) if is_choice(c, "left") => RunwayLetter::Left,
            Some(c) if is_choice(c, "centre") => RunwayLetter::Centre,
            Some(c) if is_choice(c, "right") => RunwayLetter::Right,
            _ => RunwayLetter::None,
        }
    }

    /// Road as a runway: how far past its threshold the viewer stands, metres (70 when None).
    pub fn runway_threshold(&self) -> f32 {
        self.runway_threshold_m.unwrap_or(70.0)
    }

    /// Road as a runway: whether its lights stand along it (on when None; never on a road).
    pub fn runway_lights(&self) -> bool {
        self.runway() && self.runway_lights.unwrap_or(true)
    }

    /// Road as a runway: the lights' brightness, stops (0 when None).
    pub fn runway_lights_ev(&self) -> f32 {
        self.runway_lights_ev.unwrap_or(0.0)
    }

    /// Road as a runway: the height of the hill the town climbs, metres (200 when None).
    pub fn runway_hill(&self) -> f32 {
        self.runway_hill_m.unwrap_or(200.0)
    }

    /// Road: its lanes and a lane's width, metres, as it is paved: a road's own; a runway's width in strips of about
    /// 6 m (up to FLOOR_LANES_RANGE's most), whose joints its cracks along follow.
    pub fn paved(&self) -> (u32, f32) {
        if self.runway() {
            let w = self.runway_width();
            let n = ((w / 6.0).ceil() as u32).clamp(1, FLOOR_LANES_RANGE.1);
            (n, w / n as f32)
        } else {
            (self.lanes, self.lane_width())
        }
    }

    /// Road as a runway, as the GPU ask takes it (`makepad_floor::FloorAsk::runway`): how far past the threshold the
    /// viewer stands, metres, and its number plus 40 times its letter (`RunwayLetter` as its index). None for a road.
    pub fn runway_ask(&self) -> Option<[f32; 2]> {
        self.runway().then(|| [self.runway_threshold(), (self.runway_number() + 40 * self.runway_letter() as u32) as f32])
    }

    /// Road beside grass: the field's tint ([1, 1, 1] when None).
    pub fn field_tint(&self) -> [f32; 3] {
        self.field_tint.unwrap_or([1.0; 3])
    }

    /// Road: how old its surface is (0 when None; none on the other kinds).
    pub fn weathering(&self) -> f32 {
        if self.kind() == FloorKind::Road { self.weathering.unwrap_or(0.0) } else { 0.0 }
    }

    /// Beach: metres from the waterline up to the viewer (6 when None).
    pub fn beach_water(&self) -> f32 {
        self.beach_water_m.unwrap_or(6.0)
    }

    /// Beach: the way the sea lies, degrees (90 when None).
    pub fn beach_heading(&self) -> f32 {
        self.beach_heading_deg.unwrap_or(90.0)
    }

    /// Beach: metres from the waterline to the vegetation line (17 when None).
    pub fn beach_width(&self) -> f32 {
        self.beach_width_m.unwrap_or(17.0)
    }

    /// Beach: the wrack on the high-tide lines (0.5 when None).
    pub fn beach_wrack_amount(&self) -> f32 {
        self.beach_wrack.unwrap_or(0.5)
    }

    /// Beach: the wind over the sea, m/s (6 when None).
    pub fn beach_wind(&self) -> f32 {
        self.beach_wind_ms.unwrap_or(6.0)
    }

    /// Beach: the sand (white coral when None or an unknown name, as clamp() makes it).
    pub fn beach_sand_kind(&self) -> BeachSand {
        let name = self.beach_sand.as_deref().unwrap_or("");
        BeachSand::ALL.into_iter().find(|s| is_choice(name, s.as_str())).unwrap_or(BeachSand::WhiteCoral)
    }

    /// Road, Plaza, Rock, Sand: the overgrowth (0 when None); the other kinds take none.
    pub fn overgrowth(&self) -> f32 {
        match self.kind() {
            FloorKind::Road | FloorKind::Plaza | FloorKind::Rock | FloorKind::Sand => self.overgrowth.unwrap_or(0.0),
            _ => 0.0,
        }
    }

    /// Grass: the mowing stripes' strength (0 when None).
    pub fn mow_stripes(&self) -> f32 {
        self.mow_stripes.unwrap_or(0.0)
    }

    /// Grass: one mown band's width, metres (5.5 when None).
    pub fn stripe_width(&self) -> f32 {
        self.stripe_width_m.unwrap_or(5.5)
    }

    /// Grass: whether a second set of bands is mown across the first (no when None).
    pub fn stripes_crossed(&self) -> bool {
        self.stripes_crossed.unwrap_or(false)
    }

    /// Grass: whether a football pitch's lines are painted (None or an unknown string: none).
    pub fn pitch_lines(&self) -> bool {
        matches!(self.pitch_marks.as_deref(), Some(m) if is_choice(m, "football"))
    }

    /// Grass: the pitch's wear (0 when None).
    pub fn pitch_wear(&self) -> f32 {
        self.pitch_wear.unwrap_or(0.0)
    }

    /// Grass: the centre spot from the viewer's foot, metres east and north (under the viewer when None).
    pub fn pitch_centre(&self) -> [f32; 2] {
        self.pitch_centre_m.unwrap_or([0.0, 0.0])
    }

    /// Grass: the azimuth the pitch's length runs along, degrees (0 when None).
    pub fn pitch_heading(&self) -> f32 {
        self.pitch_heading_deg.unwrap_or(0.0)
    }

    /// Whether the floor is a football pitch: Grass with any of the stripes, the line paint or the wear.
    pub fn is_pitch(&self) -> bool {
        self.kind() == FloorKind::Grass && (self.mow_stripes() > 0.0 || self.pitch_lines() || self.pitch_wear() > 0.0)
    }

    /// The kind's own numbers in the order of §3's tables, the rest 0 (the GPU ask's `params`, plan hdri-8 §4.9):
    /// Grass length, dryness, wind; Sand ripples, dunes; Snow softness, sparkle; Rock stone size, gravel; Road lanes,
    /// heading, wear, lane width, what lies beside it (`RoadBeside` as its index; markings apart, the verge's width
    /// follows from it), the bend's signed radius (`signed_curve_radius`: 0 straight) and where it starts;
    /// Plaza tile size and the joints' fill (`PlazaJoints` as its index; the pattern apart); Mountain drop, ruggedness,
    /// snow line; Lake far shore, ripples, shore; the Moon none (its ground is its seed's); Beach the viewer's distance from the
    /// waterline, the sea's heading, the beach's width, the wrack, the wind over the sea (the GPU takes it as its seventh:
    /// `FloorModel::ask_numbers`). The eighth is the
    /// overgrowth on the kinds that take it (`overgrowth`).
    pub fn kind_numbers(&self) -> [f32; 8] {
        let n = |a: &[f32]| {
            let mut out = [0.0; 8];
            out[..a.len()].copy_from_slice(a);
            out
        };
        let mut out = match self.kind() {
            FloorKind::Grass => n(&[self.grass_length_m, self.dryness, self.wind]),
            FloorKind::Sand => n(&[self.ripples, self.dunes]),
            FloorKind::Snow => n(&[self.softness, self.sparkle]),
            FloorKind::Rock => n(&[self.stone_m, self.gravel]),
            FloorKind::Road => n(&[
                self.paved().0 as f32,
                self.heading_deg,
                self.wear,
                self.paved().1,
                self.beside() as usize as f32,
                self.signed_curve_radius(),
                self.curve_start(),
            ]),
            FloorKind::Plaza => n(&[self.tile_m, self.joints() as usize as f32]),
            FloorKind::Mountain => n(&[self.drop_m, self.ruggedness, self.snow_line]),
            FloorKind::Lake => n(&[self.far_shore_m, self.lake_ripples, self.shore]),
            FloorKind::Moon => n(&[]),
            FloorKind::Beach => n(&[self.beach_water(), self.beach_heading(), self.beach_width(), self.beach_wrack_amount(), self.beach_wind()]),
        };
        out[7] = self.overgrowth();
        out
    }

    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = FloorParams::default();
        f.choice(prefix, "kind", &mut self.kind, FLOOR_KIND_NAMES);
        f.int(prefix, "seed", &mut self.seed, 0, FLOOR_SEED_MAX);
        f.color(prefix, "tint", &mut self.tint, FLOOR_TINT_RANGE.1, d.tint);
        f.range(prefix, "detail_m", &mut self.detail_m, FLOOR_DETAIL_RANGE.0, FLOOR_DETAIL_RANGE.1, d.detail_m);
        f.range(prefix, "eye_m", &mut self.eye_m, FLOOR_EYE_RANGE.0, FLOOR_EYE_RANGE.1, d.eye_m);
        f.range(prefix, "grass_length_m", &mut self.grass_length_m, FLOOR_GRASS_LENGTH_RANGE.0, FLOOR_GRASS_LENGTH_RANGE.1, d.grass_length_m);
        f.range(prefix, "dryness", &mut self.dryness, FLOOR_DRYNESS_RANGE.0, FLOOR_DRYNESS_RANGE.1, d.dryness);
        f.range(prefix, "wind", &mut self.wind, FLOOR_WIND_RANGE.0, FLOOR_WIND_RANGE.1, d.wind);
        f.range(prefix, "ripples", &mut self.ripples, FLOOR_RIPPLES_RANGE.0, FLOOR_RIPPLES_RANGE.1, d.ripples);
        f.range(prefix, "dunes", &mut self.dunes, FLOOR_DUNES_RANGE.0, FLOOR_DUNES_RANGE.1, d.dunes);
        f.range(prefix, "softness", &mut self.softness, FLOOR_SOFTNESS_RANGE.0, FLOOR_SOFTNESS_RANGE.1, d.softness);
        f.range(prefix, "sparkle", &mut self.sparkle, FLOOR_SPARKLE_RANGE.0, FLOOR_SPARKLE_RANGE.1, d.sparkle);
        f.range(prefix, "stone_m", &mut self.stone_m, FLOOR_STONE_RANGE.0, FLOOR_STONE_RANGE.1, d.stone_m);
        f.range(prefix, "gravel", &mut self.gravel, FLOOR_GRAVEL_RANGE.0, FLOOR_GRAVEL_RANGE.1, d.gravel);
        f.int(prefix, "lanes", &mut self.lanes, FLOOR_LANES_RANGE.0, FLOOR_LANES_RANGE.1);
        f.wrap360(prefix, "heading_deg", &mut self.heading_deg, d.heading_deg);
        f.range(prefix, "wear", &mut self.wear, FLOOR_WEAR_RANGE.0, FLOOR_WEAR_RANGE.1, d.wear);
        f.range(prefix, "tile_m", &mut self.tile_m, FLOOR_TILE_RANGE.0, FLOOR_TILE_RANGE.1, d.tile_m);
        f.choice(prefix, "pattern", &mut self.pattern, FLOOR_PATTERN_NAMES);
        f.range(prefix, "drop_m", &mut self.drop_m, FLOOR_DROP_RANGE.0, FLOOR_DROP_RANGE.1, d.drop_m);
        f.range(prefix, "ruggedness", &mut self.ruggedness, FLOOR_RUGGEDNESS_RANGE.0, FLOOR_RUGGEDNESS_RANGE.1, d.ruggedness);
        f.range(prefix, "snow_line", &mut self.snow_line, FLOOR_SNOW_LINE_RANGE.0, FLOOR_SNOW_LINE_RANGE.1, d.snow_line);
        f.range(prefix, "far_shore_m", &mut self.far_shore_m, FLOOR_FAR_SHORE_RANGE.0, FLOOR_FAR_SHORE_RANGE.1, d.far_shore_m);
        f.range(prefix, "lake_ripples", &mut self.lake_ripples, FLOOR_LAKE_RIPPLES_RANGE.0, FLOOR_LAKE_RIPPLES_RANGE.1, d.lake_ripples);
        f.range(prefix, "shore", &mut self.shore, FLOOR_SHORE_RANGE.0, FLOOR_SHORE_RANGE.1, d.shore);
        if let Some(w) = self.lane_width_m.as_mut() {
            f.range(prefix, "lane_width_m", w, FLOOR_LANE_WIDTH_RANGE.0, FLOOR_LANE_WIDTH_RANGE.1, 3.5);
        }
        if let Some(b) = self.beside.as_mut() {
            f.choice(prefix, "beside", b, ROAD_BESIDE_NAMES);
        }
        if let Some(c) = self.beside_color.as_mut() {
            f.color(prefix, "beside_color", c, 1.0, [0.4, 0.4, 0.38]);
        }
        if let Some(c) = self.curve.as_mut() {
            f.choice(prefix, "curve", c, ROAD_CURVE_NAMES);
        }
        if let Some(r) = self.curve_radius_m.as_mut() {
            f.range(prefix, "curve_radius_m", r, FLOOR_CURVE_RADIUS_RANGE.0, FLOOR_CURVE_RADIUS_RANGE.1, 150.0);
        }
        if let Some(s) = self.curve_start_m.as_mut() {
            f.range(prefix, "curve_start_m", s, FLOOR_CURVE_START_RANGE.0, FLOOR_CURVE_START_RANGE.1, 30.0);
        }
        if let Some(c) = self.guardrail.as_mut() {
            f.choice(prefix, "guardrail", c, ROAD_GUARDRAIL_NAMES);
        }
        if let Some(j) = self.joints.as_mut() {
            f.choice(prefix, "joints", j, FLOOR_JOINT_NAMES);
        }
        if let Some(o) = self.overgrowth.as_mut() {
            f.range(prefix, "overgrowth", o, FLOOR_OVERGROWTH_RANGE.0, FLOOR_OVERGROWTH_RANGE.1, 0.0);
        }
        if let Some(c) = self.markings_style.as_mut() {
            f.choice(prefix, "markings_style", c, ROAD_STYLE_NAMES);
        }
        if let Some(w) = self.runway_width_m.as_mut() {
            f.range(prefix, "runway_width_m", w, RUNWAY_WIDTH_RANGE.0, RUNWAY_WIDTH_RANGE.1, 45.0);
        }
        if let Some(n) = self.runway_number.as_mut() {
            f.int(prefix, "runway_number", n, RUNWAY_NUMBER_RANGE.0, RUNWAY_NUMBER_RANGE.1);
        }
        if let Some(c) = self.runway_letter.as_mut() {
            f.choice(prefix, "runway_letter", c, RUNWAY_LETTER_NAMES);
        }
        if let Some(t) = self.runway_threshold_m.as_mut() {
            f.range(prefix, "runway_threshold_m", t, RUNWAY_THRESHOLD_RANGE.0, RUNWAY_THRESHOLD_RANGE.1, 70.0);
        }
        if let Some(e) = self.runway_lights_ev.as_mut() {
            f.range(prefix, "runway_lights_ev", e, RUNWAY_LIGHTS_EV_RANGE.0, RUNWAY_LIGHTS_EV_RANGE.1, 0.0);
        }
        if let Some(m) = self.runway_hill_m.as_mut() {
            f.range(prefix, "runway_hill_m", m, RUNWAY_HILL_RANGE.0, RUNWAY_HILL_RANGE.1, 200.0);
        }
        if let Some(w) = self.weathering.as_mut() {
            f.range(prefix, "weathering", w, ROAD_WEATHERING_RANGE.0, ROAD_WEATHERING_RANGE.1, 0.0);
        }
        // (after the lanes, their width and the style, which set how wide the road is)
        let across = self.road_across_limit();
        if let Some(a) = self.road_across_m.as_mut() {
            f.range(prefix, "road_across_m", a, -across, across, 0.0);
        }
        if let Some(t) = self.field_tint.as_mut() {
            f.color(prefix, "field_tint", t, FLOOR_TINT_RANGE.1, [1.0; 3]);
        }
        if let Some(w) = self.beach_water_m.as_mut() {
            f.range(prefix, "beach_water_m", w, FLOOR_BEACH_WATER_RANGE.0, FLOOR_BEACH_WATER_RANGE.1, 6.0);
        }
        if let Some(h) = self.beach_heading_deg.as_mut() {
            f.wrap360(prefix, "beach_heading_deg", h, 90.0);
        }
        if let Some(w) = self.beach_width_m.as_mut() {
            f.range(prefix, "beach_width_m", w, FLOOR_BEACH_WIDTH_RANGE.0, FLOOR_BEACH_WIDTH_RANGE.1, 17.0);
        }
        if let Some(k) = self.beach_wrack.as_mut() {
            f.range(prefix, "beach_wrack", k, FLOOR_BEACH_WRACK_RANGE.0, FLOOR_BEACH_WRACK_RANGE.1, 0.5);
        }
        if let Some(w) = self.beach_wind_ms.as_mut() {
            f.range(prefix, "beach_wind_ms", w, FLOOR_BEACH_WIND_RANGE.0, FLOOR_BEACH_WIND_RANGE.1, 6.0);
        }
        if let Some(s) = self.beach_sand.as_mut() {
            f.choice(prefix, "beach_sand", s, BEACH_SAND_NAMES);
        }
        if let Some(props) = self.props.as_mut() {
            for (i, item) in props.items.iter_mut().enumerate() {
                let at = join_path(prefix, &format!("props.items.{i}"));
                f.choice(&at, "shape", &mut item.shape, PROP_SHAPE_NAMES);
                f.range(&at, "east_m", &mut item.east_m, -PROP_REACH_M, PROP_REACH_M, 0.0);
                f.range(&at, "north_m", &mut item.north_m, -PROP_REACH_M, PROP_REACH_M, 10.0);
                if let Some(t) = item.turn_deg.as_mut() {
                    f.wrap180(&at, "turn_deg", t, 0.0);
                }
                if let Some(s) = item.scale.as_mut() {
                    f.range(&at, "scale", s, PROP_SCALE_RANGE.0, PROP_SCALE_RANGE.1, 1.0);
                }
                if let Some(s) = item.seed.as_mut() {
                    f.int(&at, "seed", s, 0, PROP_SEED_MAX);
                }
                if let Some(h) = item.height_m.as_mut() {
                    f.range(&at, "height_m", h, PROP_PYLON_HEIGHT_RANGE.0, PROP_PYLON_HEIGHT_RANGE.1, 40.0);
                }
                if let Some(l) = item.length_m.as_mut() {
                    f.range(&at, "length_m", l, PROP_LENGTH_RANGE.0, PROP_LENGTH_RANGE.1, 40.0);
                }
                if let Some(c) = item.count.as_mut() {
                    f.int(&at, "count", c, PROP_COUNT_RANGE.0, PROP_COUNT_RANGE.1);
                }
            }
        }
        if let Some(m) = self.mow_stripes.as_mut() {
            f.range(prefix, "mow_stripes", m, FLOOR_MOW_STRIPES_RANGE.0, FLOOR_MOW_STRIPES_RANGE.1, 0.0);
        }
        if let Some(w) = self.stripe_width_m.as_mut() {
            f.range(prefix, "stripe_width_m", w, FLOOR_STRIPE_WIDTH_RANGE.0, FLOOR_STRIPE_WIDTH_RANGE.1, 5.5);
        }
        if let Some(m) = self.pitch_marks.as_mut() {
            f.choice(prefix, "pitch_marks", m, PITCH_MARKS_NAMES);
        }
        if let Some(w) = self.pitch_wear.as_mut() {
            f.range(prefix, "pitch_wear", w, FLOOR_PITCH_WEAR_RANGE.0, FLOOR_PITCH_WEAR_RANGE.1, 0.0);
        }
        if let Some(c) = self.pitch_centre_m.as_mut() {
            let held = c.map(|x| hold(x, FLOOR_PITCH_CENTRE_RANGE, 0.0));
            if c.iter().any(|x| x.is_nan()) || held != *c {
                *c = held;
                f.push(prefix, "pitch_centre_m");
            }
        }
        if let Some(h) = self.pitch_heading_deg.as_mut() {
            f.wrap360(prefix, "pitch_heading_deg", h, 0.0);
        }
        if let Some(sea) = self.open_sea.as_mut() {
            f.range(prefix, "open_sea.wind_ms", &mut sea.wind_ms, FLOOR_BEACH_WIND_RANGE.0, FLOOR_BEACH_WIND_RANGE.1, 6.0);
            f.wrap360(prefix, "open_sea.wind_from_deg", &mut sea.wind_from_deg, 0.0);
            if let Some(w) = sea.wake.as_mut() {
                f.wrap360(prefix, "open_sea.wake.heading_deg", &mut w.heading_deg, 0.0);
                f.range(prefix, "open_sea.wake.speed_ms", &mut w.speed_ms, WAKE_SPEED_RANGE.0, WAKE_SPEED_RANGE.1, 9.0);
                f.range(prefix, "open_sea.wake.beam_m", &mut w.beam_m, WAKE_BEAM_RANGE.0, WAKE_BEAM_RANGE.1, 6.6);
                f.range(prefix, "open_sea.wake.length_m", &mut w.length_m, WAKE_LENGTH_RANGE.0, WAKE_LENGTH_RANGE.1, 18.0);
                f.range(prefix, "open_sea.wake.stern_m", &mut w.stern_m, WAKE_STERN_RANGE.0, WAKE_STERN_RANGE.1, 2.6);
            }
        }
    }
}

impl SkylineParams {
    /// The turn wraps, the share and the seed are held; a setting that is not
    /// finite is dropped (the skyline's default takes its place), reported as
    /// `settings.<key>`. The settings' own ranges are the app's.
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        f.wrap180(prefix, "turn_deg", &mut self.turn_deg, 0.0);
        f.range(prefix, "lights_by_day", &mut self.lights_by_day, 0.0, 1.0, 0.0);
        f.int(prefix, "seed", &mut self.seed, 0, SKYLINE_SEED_MAX);
        // Sorted, so the report comes out the same every time.
        let mut dropped: Vec<String> = self.settings.iter().filter(|(_, value)| !value.is_finite()).map(|(key, _)| key.clone()).collect();
        dropped.sort();
        for key in dropped {
            self.settings.remove(&key);
            f.push(prefix, &format!("settings.{key}"));
        }
    }
}

/// A stroke light (a Lumi-curve): a smooth curve through directions on the sky.
#[derive(Clone, Debug, PartialEq, DeJson)]
pub struct StrokeParams {
    /// Up to 64 (azimuth, elevation) directions in degrees, in the map's own
    /// frame, that the curve passes through. Azimuth wraps into 0..360,
    /// elevation is -90..=90. Fewer than two draw the arch over the light's
    /// place instead (`shaped::stroke_of`).
    pub points: Vec<[f32; 2]>,
    /// 0..=2: 0 straight lines between the points, 1 a natural curve, 2 a loose one.
    pub curviness: f32,
    /// 0.1..=45 degrees, the full width.
    pub width_deg: f32,
    /// Joins the last point back to the first.
    pub closed: bool,
    /// Up to 32 width multipliers 0..=4, spread evenly along the stroke;
    /// empty is 1 all along. The brightness follows min(multiplier, 1).
    pub profile: Vec<f32>,
    /// 1000..=20000. A Kelvin ramp: the colour temperature slides from the
    /// light's `kelvin` at the first point to this at the last, evenly in
    /// mired, at the light's tint and brightness. A light with an explicit
    /// `rgb`, or a named lamp (any `source` but `led`), has a colour but no
    /// temperature to slide from: it blends from that colour to this
    /// temperature's. None is one colour all along.
    pub end_kelvin: Option<f32>,
    /// Linear 0..=1 per channel. A colour ramp: the light's colour at the
    /// first point blends to this one at the last, at the light's level.
    /// Wins over `end_kelvin` when both are set.
    pub end_rgb: Option<[f32; 3]>,
}

impl Default for StrokeParams {
    /// No points: the arch over the light's place is drawn until some are
    /// given, so a block made by a width slider or by a partial patch does
    /// not move the stroke away from its light.
    fn default() -> Self {
        StrokeParams {
            points: Vec::new(),
            curviness: 1.0,
            width_deg: 2.0,
            closed: false,
            profile: Vec::new(),
            end_kelvin: None,
            end_rgb: None,
        }
    }
}

/// An azimuth folded into 0..360.
fn wrap_azimuth(azimuth_deg: f32) -> f32 {
    let wrapped = azimuth_deg.rem_euclid(360.0);
    // rem_euclid rounds up to exactly 360 for tiny negative inputs.
    if wrapped >= 360.0 {
        0.0
    } else {
        wrapped
    }
}

impl StrokeParams {
    /// The default stroke with a gentle arch of three points centred on
    /// (azimuth, elevation) and `span_deg` wide: what a stroke light draws
    /// until it has points of its own.
    pub fn around(azimuth_deg: f32, elevation_deg: f32, span_deg: f32) -> StrokeParams {
        let az = if azimuth_deg.is_finite() { azimuth_deg } else { 0.0 };
        let el = if elevation_deg.is_finite() { elevation_deg } else { 30.0 };
        let half = if span_deg.is_finite() { (0.5 * span_deg).clamp(1.0, 80.0) } else { 15.0 };
        let lift = 0.2 * half;
        StrokeParams {
            points: vec![
                [wrap_azimuth(az - half), (el - lift).clamp(-90.0, 90.0)],
                [wrap_azimuth(az), (el + lift).clamp(-90.0, 90.0)],
                [wrap_azimuth(az + half), (el - lift).clamp(-90.0, 90.0)],
            ],
            ..StrokeParams::default()
        }
    }

    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        self.clamp_capped(prefix, f, POINT_LIMIT, PROFILE_LIMIT);
    }

    /// A paint stroke's (`PaintStroke::stroke`): every finite point and every
    /// profile value kept, however many.
    fn clamp_paint_fields(&mut self, prefix: &str, f: &mut Fixes) {
        self.clamp_capped(prefix, f, usize::MAX, usize::MAX);
    }

    fn clamp_capped(&mut self, prefix: &str, f: &mut Fixes, point_limit: usize, profile_limit: usize) {
        let d = StrokeParams::default();
        let points: Vec<[f32; 2]> = self
            .points
            .iter()
            .filter(|p| p[0].is_finite() && p[1].is_finite())
            .take(point_limit)
            .map(|p| [wrap_azimuth(p[0]), p[1].clamp(-90.0, 90.0)])
            .collect();
        if points != self.points {
            self.points = points;
            f.push(prefix, "points");
        }
        f.range(prefix, "curviness", &mut self.curviness, 0.0, 2.0, d.curviness);
        f.range(prefix, "width_deg", &mut self.width_deg, 0.1, 45.0, d.width_deg);
        let profile: Vec<f32> = self
            .profile
            .iter()
            .take(profile_limit)
            .map(|v| if v.is_finite() { v.clamp(0.0, 4.0) } else { 1.0 })
            .collect();
        // NaN never equals itself, so a profile holding one is replaced too.
        if profile != self.profile {
            self.profile = profile;
            f.push(prefix, "profile");
        }
        if let Some(kelvin) = self.end_kelvin.as_mut() {
            f.range(prefix, "end_kelvin", kelvin, KELVIN_RANGE.0, KELVIN_RANGE.1, KELVIN_DEFAULT);
        }
        if let Some(rgb) = self.end_rgb.as_mut() {
            f.color(prefix, "end_rgb", rgb, 1.0, [1.0; 3]);
        }
    }
}

/// Written by hand for the `Vec<[f32; 2]>` field, as for PolygonParams. The
/// two optional ends are written only when set, the way the derive writes an
/// `Option` field, so a stroke without a ramp stays as short as before.
impl SerJson for StrokeParams {
    fn ser_json(&self, d: usize, s: &mut SerJsonState) {
        s.st_pre();
        s.field(d + 1, "points");
        ser_points(&self.points, d + 1, s);
        s.conl();
        s.field(d + 1, "curviness");
        self.curviness.ser_json(d + 1, s);
        s.conl();
        s.field(d + 1, "width_deg");
        self.width_deg.ser_json(d + 1, s);
        s.conl();
        s.field(d + 1, "closed");
        self.closed.ser_json(d + 1, s);
        s.conl();
        s.field(d + 1, "profile");
        self.profile.ser_json(d + 1, s);
        if let Some(kelvin) = &self.end_kelvin {
            s.conl();
            s.field(d + 1, "end_kelvin");
            kelvin.ser_json(d + 1, s);
        }
        if let Some(rgb) = &self.end_rgb {
            s.conl();
            s.field(d + 1, "end_rgb");
            rgb[..].ser_json(d + 1, s);
        }
        s.st_post(d);
    }
}

/// A scrim light: a rect of diffusion cloth lit from behind.
#[derive(Clone, Debug, PartialEq, SerJson, DeJson)]
pub struct ScrimParams {
    /// 0.05..=1: the spread of the glow the lamp behind the cloth makes, as a
    /// fraction of the half size. The cloth glows with the lamp's irradiance,
    /// (1 + (r/d)²)^-1.5 at r half sizes from its middle, the lamp d = 1.54 x
    /// this behind it, so the glow falls to half where a Gaussian of this
    /// sigma would. 0.05 is a tight hot spot, 1 nearly even; at 0.5 the lamp is
    /// 0.77 half sizes back, as a photographed backlit scrim's is.
    pub source_size: f32,
    /// 0..=0.2: a dark frame inside the outline, as a fraction of the shorter half size.
    pub frame: f32,
}

impl Default for ScrimParams {
    fn default() -> Self {
        ScrimParams { source_size: 0.5, frame: 0.0 }
    }
}

impl ScrimParams {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = ScrimParams::default();
        f.range(prefix, "source_size", &mut self.source_size, 0.05, 1.0, d.source_size);
        f.range(prefix, "frame", &mut self.frame, 0.0, 0.2, d.frame);
    }
}

/// Typed view of `HdriParams::mode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Sky,
    Studio,
}

/// What stands round the camera, the Backdrop entry's one choice (2026-11-07): nothing (an outdoor sky, Sky mode),
/// the gradient (Studio with no room) or a room (Studio with `StudioParams::room`). A view over `HdriParams::mode`
/// and `studio.room`, which the file keeps as before (`HdriParams::backdrop_kind`, `set_backdrop_kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackdropKind {
    None,
    Gradient,
    Room,
    Cathedral,
}

/// The Backdrop choice's names, in `BackdropKind` order.
pub const BACKDROP_NAMES: &[&str] = &["none", "gradient", "room", "cathedral"];

impl BackdropKind {
    pub const ALL: [BackdropKind; 4] = [BackdropKind::None, BackdropKind::Gradient, BackdropKind::Room, BackdropKind::Cathedral];

    pub fn as_str(self) -> &'static str {
        BACKDROP_NAMES[self as usize]
    }

    /// The kind at `index` of `ALL`; past the end is the last.
    pub fn from_index(index: usize) -> BackdropKind {
        BackdropKind::ALL[index.min(BackdropKind::ALL.len() - 1)]
    }
}

/// Typed view of `SunParams::mode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SunMode {
    Time,
    Manual,
}

/// Typed view of `LightParams::shape`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LightShape {
    Rect,
    Disc,
    Ring,
    /// A regular polygon, a star, or up to 64 points (shaped.rs).
    Polygon,
    /// A Lumi-curve: a stroke through (azimuth, elevation) points (shaped.rs).
    Stroke,
    /// A rect of diffusion cloth lit from behind (shaped.rs).
    Scrim,
    /// A paint layer (plan 9c): any number of brush strokes, each its own
    /// width, softness, colour and brightness (`PaintParams`, shaped.rs).
    Paint,
    /// Plan P2: an SVG pattern of tubes and panels on a 3D face
    /// (`PatternParams`, pattern.rs).
    Pattern,
}

/// Typed view of `LightParams::blend`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blend {
    Add,
    Multiply,
}

/// Typed view of `LightParams::kind` (redesign §5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LightKind {
    /// A light: it adds its light over what is drawn before it (a Multiply
    /// light, a flag, darkens it instead).
    Light,
    /// A shadow caster: its pattern multiplies what is drawn before it by its
    /// transmission, and it never adds light.
    Caster,
    /// A lightning bolt (`LightningParams`), drawn into the sky.
    Lightning,
}

impl Mode {
    /// The string stored in `HdriParams::mode`.
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Sky => "sky",
            Mode::Studio => "studio",
        }
    }
}

impl SunMode {
    pub fn as_str(self) -> &'static str {
        match self {
            SunMode::Time => "time",
            SunMode::Manual => "manual",
        }
    }
}

impl LightShape {
    pub fn as_str(self) -> &'static str {
        match self {
            LightShape::Rect => "rect",
            LightShape::Disc => "disc",
            LightShape::Ring => "ring",
            LightShape::Polygon => "polygon",
            LightShape::Stroke => "stroke",
            LightShape::Scrim => "scrim",
            LightShape::Paint => "paint",
            LightShape::Pattern => "pattern",
        }
    }
}

impl Blend {
    pub fn as_str(self) -> &'static str {
        match self {
            Blend::Add => "add",
            Blend::Multiply => "multiply",
        }
    }
}

impl LightKind {
    pub fn as_str(self) -> &'static str {
        match self {
            LightKind::Light => "light",
            LightKind::Caster => "caster",
            LightKind::Lightning => "lightning",
        }
    }
}

impl Default for HdriParams {
    fn default() -> Self {
        HdriParams {
            version: PARAMS_VERSION,
            mode: "sky".to_string(),
            intensity_ev: 0.0,
            rotation_deg: 0.0,
            seed: 1,
            sky: SkyParams::default(),
            studio: StudioParams::default(),
            lights: Vec::new(),
            base_image: None,
            skyline: None,
            floor: None,
            stadium: None,
            buildings: None,
            white_balance_k: None,
        }
    }
}

impl Default for SunParams {
    fn default() -> Self {
        SunParams {
            mode: "time".to_string(),
            year: 2026,
            month: 6,
            day: 21,
            hour: 13.0,
            tz_offset: 0.0,
            latitude: 45.0,
            longitude: 0.0,
            elevation_deg: 45.0,
            azimuth_deg: 180.0,
        }
    }
}

impl Default for AtmosphereParams {
    fn default() -> Self {
        AtmosphereParams { haze: 1.0, air: 1.0, ozone: 1.0, ground_color: [0.18, 0.17, 0.15], stratosphere: None, aerosol: None, haze_top_m: None, viewer_height_m: None, multiple_scattering: None, haze_multiple_scattering: None }
    }
}

impl Default for SunDiscParams {
    fn default() -> Self {
        SunDiscParams { size_deg: 0.53, softness: 0.2, visible: true }
    }
}

impl Default for CloudParams {
    fn default() -> Self {
        CloudParams { coverage: 0.0, sharpness: 0.5, scale: 1.0, altitude_m: 2000.0, cirrus: 0.0 }
    }
}

impl Default for NightParams {
    fn default() -> Self {
        NightParams {
            stars: 0.5,
            star_brightness: 1.0,
            moon: true,
            moon_elevation_deg: 30.0,
            moon_azimuth_deg: 135.0,
            moon_size_deg: 0.52,
            moon_brightness: 1.0,
            glow_color: [0.02, 0.03, 0.06],
            glow_strength: 1.0,
            milky_way: None,
            nebulas: None,
            aurora: None,
            light_pollution: None,
            star_grain: None,
            space_nebula: None,
        }
    }
}

impl Default for LightPollutionParams {
    fn default() -> Self {
        // A 2020s city's light (the owner's lane P1, 2026-11-20): street lamps are about a fifth of a city's upward
        // light (Tucson 2019, the city's own lamps, already LED, dimmed and restored under VIIRS: 13 to 21 %, Kyba et
        // al. 2021, Lighting Res. Technol. 53, 189), and by 2020 a third to a half of the street lamps left were sodium
        // (Britain 66 % LED in December 2020, the UK Roads Liaison Group's survey; half of Flanders' LED by 2024; all
        // of New York City's 250 000 LED by 2017 at 3000 K): sodium from the streets about 0.2 x (0.34 to 0.5), 7 to
        // 10 % of the light. The rest of the light (windows, shops, signs, car parks, floodlights) is mostly white,
        // with a little sodium left in car parks and yards. So about a tenth sodium (lamps 0.9), the white at 3500 K,
        // between the 3000 K of the newer streets and the 4000 K of the first conversions and of most white light round
        // them.
        LightPollutionParams {
            on: true,
            strength: 1.0,
            azimuth_deg: 180.0,
            distance_km: 30.0,
            lamps: LIGHT_POLLUTION_LAMPS_DEFAULT,
            radius_km: None,
            led_kelvin: Some(LIGHT_POLLUTION_LED_KELVIN_DEFAULT),
        }
    }
}

impl Default for MilkyWayParams {
    fn default() -> Self {
        MilkyWayParams { on: true, strength: 1.0, turn_deg: 116.0, tilt_deg: 0.0, core: 1.0, dust: 1.0 }
    }
}

impl Default for NebulaParams {
    fn default() -> Self {
        NebulaParams { on: true, amount: 0.5, size: 1.0, brightness: 1.0, realism: 0.0, seed: 7 }
    }
}

impl Default for AuroraParams {
    fn default() -> Self {
        AuroraParams {
            on: true,
            strength: 3.0,
            color: "classic".to_string(),
            mix: AURORA_PRESET_MIX[0],
            direction_deg: 0.0,
            height_deg: 15.0,
            width_deg: 100.0,
            folds: 0.4,
            rays: 0.5,
            seed: 7,
        }
    }
}

impl Default for StudioParams {
    fn default() -> Self {
        StudioParams { top: [0.05; 3], horizon: [0.2; 3], floor: [0.1; 3], horizon_softness: 0.2, room: None, cathedral: None }
    }
}

impl Default for LightParams {
    fn default() -> Self {
        LightParams {
            enabled: true,
            name: DEFAULT_LIGHT_NAME.to_string(),
            shape: "rect".to_string(),
            corner: 0.2,
            inner: 0.5,
            azimuth_deg: 0.0,
            elevation_deg: 30.0,
            width_deg: 30.0,
            height_deg: 20.0,
            roll_deg: 0.0,
            softness: 0.2,
            hotspot: 0.0,
            intensity_ev: 3.0,
            kelvin: KELVIN_DEFAULT,
            tint: 0.0,
            blend: "add".to_string(),
            key: false,
            rgb: None,
            polygon: None,
            stroke: None,
            scrim: None,
            gels: None,
            source: None,
            source_quality: None,
            image: None,
            gobo: None,
            aim: None,
            imperfections: None,
            kind: None,
            caster: None,
            paint: None,
            lightning: None,
            distance_m: None,
            stand: None,
            modifier: None,
            space: None,
            pattern: None,
            glow: None,
        }
    }
}

/// Case-insensitive, whitespace-tolerant choice test. The accessors use it so
/// they read loose spellings correctly even before clamp() normalises them.
fn is_choice(value: &str, name: &str) -> bool {
    value.trim().eq_ignore_ascii_case(name)
}

impl HdriParams {
    pub fn mode(&self) -> Mode {
        if is_choice(&self.mode, "studio") {
            Mode::Studio
        } else {
            Mode::Sky
        }
    }

    /// A hybrid studio (2026-11-05): a studio whose room opens onto the
    /// outside (`RoomParams::is_hybrid`: an open wall or floor, or a real
    /// window). Its outside is the scene's outdoor one (sun and time, clouds,
    /// weather, night, skyline, ground), with the controls a sky has.
    pub fn is_hybrid(&self) -> bool {
        self.mode() == Mode::Studio && self.studio.room.as_ref().is_some_and(|room| room.is_hybrid())
    }

    /// The Backdrop choice the scene shows (`BackdropKind`): None in Sky mode, whatever the studio holds; in Studio
    /// the Cathedral when it has one, else a Room when it has one, else the Gradient.
    pub fn backdrop_kind(&self) -> BackdropKind {
        match self.mode() {
            Mode::Sky => BackdropKind::None,
            Mode::Studio if self.studio.cathedral.is_some() => BackdropKind::Cathedral,
            Mode::Studio if self.studio.room.is_some() => BackdropKind::Room,
            Mode::Studio => BackdropKind::Gradient,
        }
    }

    /// Picks the Backdrop choice: None sets Sky mode and keeps the studio as it is, so a switch back restores it;
    /// Gradient sets Studio mode and takes the room away, handing it back for the caller to keep; Room sets Studio
    /// mode and, with no room, puts in `last_room` (the last one the caller kept) or `RoomParams::default()`;
    /// Cathedral sets Studio mode, takes the room away as Gradient does and, with no cathedral, puts in
    /// `CathedralParams::default()`. Gradient and Room take the cathedral away. Only `mode`, `studio.room` and
    /// `studio.cathedral` change.
    pub fn set_backdrop_kind(&mut self, kind: BackdropKind, last_room: Option<&RoomParams>) -> Option<RoomParams> {
        match kind {
            BackdropKind::None => {
                self.mode = Mode::Sky.as_str().to_string();
                None
            }
            BackdropKind::Gradient => {
                self.mode = Mode::Studio.as_str().to_string();
                self.studio.cathedral = None;
                self.studio.room.take()
            }
            BackdropKind::Cathedral => {
                self.mode = Mode::Studio.as_str().to_string();
                if self.studio.cathedral.is_none() {
                    self.studio.cathedral = Some(CathedralParams::default());
                }
                self.studio.room.take()
            }
            BackdropKind::Room => {
                self.mode = Mode::Studio.as_str().to_string();
                self.studio.cathedral = None;
                if self.studio.room.is_none() {
                    self.studio.room = Some(last_room.cloned().unwrap_or_default());
                }
                None
            }
        }
    }

    /// One road (2026-11-05): a room's own road (`RoomParams::road`, a file saved before) becomes the ground's. The
    /// room's floor side opens (it stands on the ground), its open walls carry over to `sides`, and the floor is a
    /// Road at the old road's lanes, lane width and markings, the room's floor colour beside it. Reported as
    /// "studio.room.road".
    fn move_room_road(&mut self, f: &mut Fixes) {
        let Some(room) = self.studio.room.as_mut() else { return };
        let Some(road) = room.road.take() else { return };
        let mut sides = room.sides();
        sides.floor = true;
        room.sides = Some(sides);
        room.open_walls = None;
        let beside = room.floor;
        let floor = self.floor.get_or_insert_with(FloorParams::default);
        floor.on = true;
        floor.kind = FloorKind::Road.as_str().to_string();
        floor.lanes = road.lanes.clamp(FLOOR_LANES_RANGE.0, FLOOR_LANES_RANGE.1);
        floor.lane_width_m = Some(road.lane_width_m);
        floor.markings = road.edge_lines || road.gap_m > 0.0 || road.dash_m > 0.0;
        floor.beside = Some("room".to_string());
        floor.beside_color = Some(beside);
        f.push("studio.room", "road");
    }

    /// Sanitises NaN/∞, clamps every field into its documented range, maps unknown
    /// enum strings to the default ("sky", "time", "rect", "add", "light"), truncates
    /// lights to LIGHT_LIMIT (shadow casters count), and keeps at most one key light
    /// (the first; a caster never is one: `LightParams::clamp_fields` clears its key).
    /// Returns the dotted paths it changed, e.g. "sky.clouds.coverage", "lights[2].shape".
    ///
    /// NaN becomes the field's default, infinities the nearest bound. Angles
    /// wrap rather than clamp: azimuths into [0, 360), rotation and roll into
    /// [-180, 180]. Choice strings are trimmed and lowercased; a spelling fix
    /// counts as a change.
    pub fn clamp(&mut self) -> Vec<String> {
        let defaults = HdriParams::default();
        let mut f = Fixes::default();
        if self.version != PARAMS_VERSION {
            self.version = PARAMS_VERSION;
            f.push("", "version");
        }
        f.choice("", "mode", &mut self.mode, MODE_NAMES);
        self.move_room_road(&mut f);
        f.range("", "intensity_ev", &mut self.intensity_ev, -10.0, 10.0, defaults.intensity_ev);
        f.wrap180("", "rotation_deg", &mut self.rotation_deg, defaults.rotation_deg);
        self.sky.clamp_fields("sky", &mut f);
        self.studio.clamp_fields("studio", &mut f);
        if self.lights.len() > LIGHT_LIMIT {
            self.lights.truncate(LIGHT_LIMIT);
            f.push("", "lights");
        }
        let mut have_key = false;
        for (i, light) in self.lights.iter_mut().enumerate() {
            let prefix = format!("lights[{i}]");
            light.clamp_fields(&prefix, &mut f);
            // The engine takes one key light; the first one claimed wins.
            if light.key {
                if have_key {
                    light.key = false;
                    f.push(&prefix, "key");
                }
                have_key = true;
            }
        }
        if let Some(base) = self.base_image.as_mut() {
            base.clamp_fields("base_image", &mut f);
        }
        if let Some(skyline) = self.skyline.as_mut() {
            skyline.clamp_fields("skyline", &mut f);
        }
        if let Some(floor) = self.floor.as_mut() {
            floor.clamp_fields("floor", &mut f);
        }
        if let Some(stadium) = self.stadium.as_mut() {
            stadium.clamp_fields("stadium", &mut f);
        }
        if let Some(buildings) = self.buildings.as_mut() {
            buildings.clamp_fields("buildings", &mut f);
        }
        if let Some(kelvin) = self.white_balance_k.as_mut() {
            f.range("", "white_balance_k", kelvin, KELVIN_RANGE.0, KELVIN_RANGE.1, KELVIN_DEFAULT);
        }
        f.changed
    }

    /// Pretty JSON: the preset file format.
    pub fn to_json(&self) -> String {
        self.serialize_json_pretty()
    }

    /// Loads JSON leniently (keys this build does not know are skipped, so
    /// files from newer builds load), then clamps.
    pub fn from_json(json: &str) -> Result<HdriParams, String> {
        let mut params = HdriParams::deserialize_json_lenient(json).map_err(|e| e.to_string())?;
        params.clamp();
        Ok(params)
    }

    /// Deep-merges a partial JSON object into a copy of self: objects merge key by key,
    /// arrays and scalars replace. Unknown keys are dropped and reported as "ignored: <path>".
    /// The merged copy is then clamped; clamped paths are reported too.
    /// "lights" given as an array replaces the whole list; a light object missing fields
    /// is completed from LightParams::default(). So does "sky.cloud_stack.layers", from
    /// CloudLayerParams::default() and each type block from its own defaults, and a
    /// layer it adds without a name or a seed gets "<Type> N" and a fresh seed. On a map
    /// with cloud layers the older deck and volume are not drawn: a patch to them is put
    /// back and reported ("ignored: sky.clouds.coverage (the clouds are layers:
    /// hdri.set_clouds)").
    ///
    /// A value of the wrong JSON kind (a string for a number, a scalar for an
    /// object) is an error naming its path, and so is a list of another length
    /// where the type fixes it (a colour, the barn doors, a point's [x, y]:
    /// `fixed_length`). Numbers aimed at integer fields are
    /// rounded (a rounding counts as a clamp). `null` clears an optional field
    /// such as a light's `rgb`; on a required field it is an error.
    pub fn merge_json(&self, patch: &str) -> Result<(HdriParams, Vec<String>), String> {
        let parsed = JsonValue::deserialize_json_strict(patch)
            .map_err(|e| format!("the patch is not valid JSON: {e}"))?;
        let patch_fields = match &parsed {
            JsonValue::Object(fields) => fields,
            _ => return Err("the patch must be a JSON object, e.g. {\"intensity_ev\": 1}".to_string()),
        };
        // Start from a clamped copy: an unclamped NaN would serialise as null
        // and the merged tree would not load back.
        let mut base = self.clone();
        let mut report = base.clamp();
        let patched_from = report.len();
        let mut tree = json_tree(&base)?;
        match &mut tree {
            JsonValue::Object(root) => merge_object(root, patch_fields, "", &mut report)?,
            _ => return Err("internal: the settings did not serialise as an object".to_string()),
        }
        let mut merged = HdriParams::deserialize_json_lenient(&tree.serialize_json()).map_err(|e| {
            format!(
                "the patched settings do not fit ({}); null only clears optional fields such as a light's rgb",
                e.msg
            )
        })?;
        // The typed struct keeps every key it knows, so a patch key missing
        // from its round trip is unknown: report it instead of dropping it silently.
        collect_ignored(&json_tree(&merged)?, patch_fields, "", &mut report);
        // Every light of a patched list starts from the default light, whose
        // name is "Light": a caster the patch names nothing is called what
        // "+ Caster" calls one (plan 4's final review M9). Here and not in
        // clamp(), which also holds a name typed in the panel: a caster typed
        // "Light", or "Lighthouse" on its way there, keeps what was typed.
        if let Some(JsonValue::Array(items)) = patch_fields.get("lights") {
            for (light, item) in merged.lights.iter_mut().zip(items) {
                let named = item.as_object().is_some_and(|fields| fields.contains_key("name"));
                if !named && light.is_caster() {
                    light.name = DEFAULT_CASTER_NAME.to_string();
                }
                if !named && light.is_lightning() {
                    light.name = DEFAULT_LIGHTNING_NAME.to_string();
                }
            }
        }
        // A cloud layer a patched list adds is named and seeded as "+ Cloud" names and seeds one (design §1.5).
        let sky_patch = patch_fields.get("sky");
        if let Some(JsonValue::Array(items)) = sky_patch.and_then(|sky| sky.get("cloud_stack")).and_then(|stack| stack.get("layers")) {
            let map_seed = merged.seed;
            if let Some(stack) = merged.sky.cloud_stack.as_mut() {
                complete_cloud_layers(&mut stack.layers, items, map_seed);
            }
        }
        // On a map with cloud layers the older deck and volume are not drawn: a patch to them is put back, and said.
        if let Some(sky) = sky_patch.filter(|_| merged.sky.cloud_stack.is_some()) {
            keep_older_clouds(&mut merged.sky, &base.sky, sky, patched_from, &mut report);
        }
        report.extend(merged.clamp());
        // Report each path once, at its first mention.
        let mut seen = HashSet::new();
        report.retain(|path| seen.insert(path.clone()));
        Ok((merged, report))
    }
}

impl SkyParams {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        self.sun.clamp_fields(&join_path(prefix, "sun"), f);
        self.atmosphere.clamp_fields(&join_path(prefix, "atmosphere"), f);
        self.sun_disc.clamp_fields(&join_path(prefix, "sun_disc"), f);
        self.clouds.clamp_fields(&join_path(prefix, "clouds"), f);
        self.night.clamp_fields(&join_path(prefix, "night"), f);
        if let Some(volumetric) = self.volumetric.as_mut() {
            volumetric.clamp_fields(&join_path(prefix, "volumetric"), f);
        }
        if let Some(weather) = self.weather.as_mut() {
            weather.clamp_fields(&join_path(prefix, "weather"), f);
        }
        if let Some(stack) = self.cloud_stack.as_mut() {
            stack.clamp_fields(&join_path(prefix, "cloud_stack"), f);
        }
        if let Some(bodies) = self.bodies.as_mut() {
            for (i, body) in bodies.iter_mut().enumerate() {
                body.clamp_fields(&format!("{}[{i}]", join_path(prefix, "bodies")), f);
            }
        }
    }

    /// Whether the sky is open space (`open_space` Some and true).
    pub fn is_open_space(&self) -> bool {
        self.open_space == Some(true)
    }

    /// The bodies the sky draws (`bodies`, or none).
    pub fn bodies_drawn(&self) -> &[SkyBodyParams] {
        self.bodies.as_deref().unwrap_or(&[])
    }
}

impl SunParams {
    pub fn mode(&self) -> SunMode {
        if is_choice(&self.mode, "manual") {
            SunMode::Manual
        } else {
            SunMode::Time
        }
    }

    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = SunParams::default();
        f.choice(prefix, "mode", &mut self.mode, SUN_MODE_NAMES);
        f.int(prefix, "year", &mut self.year, 1900, 2100);
        f.int(prefix, "month", &mut self.month, 1, 12);
        // After the month: a day is only valid for its month (and leap year).
        let days = crate::sky::days_in_month(self.year, self.month as u8) as u32;
        f.int(prefix, "day", &mut self.day, 1, days);
        f.range(prefix, "hour", &mut self.hour, 0.0, 24.0, d.hour);
        f.range(prefix, "tz_offset", &mut self.tz_offset, -12.0, 14.0, d.tz_offset);
        f.range(prefix, "latitude", &mut self.latitude, -90.0, 90.0, d.latitude);
        f.range(prefix, "longitude", &mut self.longitude, -180.0, 180.0, d.longitude);
        f.range(prefix, "elevation_deg", &mut self.elevation_deg, -90.0, 90.0, d.elevation_deg);
        f.wrap360(prefix, "azimuth_deg", &mut self.azimuth_deg, d.azimuth_deg);
    }
}

impl AtmosphereParams {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = AtmosphereParams::default();
        f.range(prefix, "haze", &mut self.haze, 0.0, 10.0, d.haze);
        f.range(prefix, "air", &mut self.air, 0.0, 10.0, d.air);
        f.range(prefix, "ozone", &mut self.ozone, 0.0, 10.0, d.ozone);
        f.color(prefix, "ground_color", &mut self.ground_color, 1.0, d.ground_color);
        if let Some(strat) = self.stratosphere.as_mut() {
            f.range(prefix, "stratosphere", strat, 0.0, 20.0, 1.0);
        }
        if let Some(kind) = self.aerosol.as_mut() {
            f.choice(prefix, "aerosol", kind, AEROSOL_NAMES);
        }
        if let Some(top) = self.haze_top_m.as_mut() {
            let (lo, hi) = HAZE_TOP_RANGE_M;
            f.range(prefix, "haze_top_m", top, lo, hi, HAZE_TOP_DEFAULT_M);
        }
        if let Some(height) = self.viewer_height_m.as_mut() {
            f.range(prefix, "viewer_height_m", height, VIEWER_HEIGHT_RANGE.0, VIEWER_HEIGHT_RANGE.1, VIEWER_HEIGHT_DEFAULT);
        }
        if let Some(gain) = self.multiple_scattering.as_mut() {
            f.range(prefix, "multiple_scattering", gain, MULTIPLE_SCATTERING_RANGE.0, MULTIPLE_SCATTERING_RANGE.1, 1.0);
        }
        if let Some(gain) = self.haze_multiple_scattering.as_mut() {
            f.range(prefix, "haze_multiple_scattering", gain, HAZE_MULTIPLE_SCATTERING_RANGE.0, HAZE_MULTIPLE_SCATTERING_RANGE.1, 0.0);
        }
    }
}

impl SunDiscParams {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = SunDiscParams::default();
        f.range(prefix, "size_deg", &mut self.size_deg, 0.1, 20.0, d.size_deg);
        f.range(prefix, "softness", &mut self.softness, 0.0, 1.0, d.softness);
    }
}

impl CloudParams {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = CloudParams::default();
        f.range(prefix, "coverage", &mut self.coverage, 0.0, 1.0, d.coverage);
        f.range(prefix, "sharpness", &mut self.sharpness, 0.0, 1.0, d.sharpness);
        f.range(prefix, "scale", &mut self.scale, 0.1, 10.0, d.scale);
        f.range(prefix, "altitude_m", &mut self.altitude_m, 500.0, 12_000.0, d.altitude_m);
        f.range(prefix, "cirrus", &mut self.cirrus, 0.0, 1.0, d.cirrus);
    }
}

impl NightParams {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = NightParams::default();
        f.range(prefix, "stars", &mut self.stars, 0.0, 1.0, d.stars);
        f.range(prefix, "star_brightness", &mut self.star_brightness, 0.0, 10.0, d.star_brightness);
        f.range(prefix, "moon_elevation_deg", &mut self.moon_elevation_deg, -90.0, 90.0, d.moon_elevation_deg);
        f.wrap360(prefix, "moon_azimuth_deg", &mut self.moon_azimuth_deg, d.moon_azimuth_deg);
        f.range(prefix, "moon_size_deg", &mut self.moon_size_deg, 0.1, 10.0, d.moon_size_deg);
        f.range(prefix, "moon_brightness", &mut self.moon_brightness, 0.0, 10.0, d.moon_brightness);
        f.color(prefix, "glow_color", &mut self.glow_color, 1.0, d.glow_color);
        f.range(prefix, "glow_strength", &mut self.glow_strength, 0.0, 10.0, d.glow_strength);
        if let Some(b) = self.milky_way.as_mut() {
            b.clamp_fields(&join_path(prefix, "milky_way"), f);
        }
        if let Some(b) = self.nebulas.as_mut() {
            b.clamp_fields(&join_path(prefix, "nebulas"), f);
        }
        if let Some(b) = self.aurora.as_mut() {
            b.clamp_fields(&join_path(prefix, "aurora"), f);
        }
        if let Some(b) = self.light_pollution.as_mut() {
            b.clamp_fields(&join_path(prefix, "light_pollution"), f);
        }
        if let Some(b) = self.star_grain.as_mut() {
            b.clamp_fields(&join_path(prefix, "star_grain"), f);
        }
        if let Some(b) = self.space_nebula.as_mut() {
            b.clamp_fields(&join_path(prefix, "space_nebula"), f);
        }
    }

    /// The space nebula's block when it draws: Some and on.
    pub fn space_nebula_drawn(&self) -> Option<&SpaceNebulaParams> {
        self.space_nebula.as_ref().filter(|b| b.on)
    }

    /// The star grain's block when it draws: Some and on.
    pub fn star_grain_drawn(&self) -> Option<&StarGrainParams> {
        self.star_grain.as_ref().filter(|b| b.on)
    }

    /// The Milky Way's block when it draws: Some and on.
    pub fn milky_way_drawn(&self) -> Option<&MilkyWayParams> {
        self.milky_way.as_ref().filter(|b| b.on)
    }

    /// The nebulas' block when it draws: Some and on.
    pub fn nebulas_drawn(&self) -> Option<&NebulaParams> {
        self.nebulas.as_ref().filter(|b| b.on)
    }

    /// The aurora's block when it draws: Some and on.
    pub fn aurora_drawn(&self) -> Option<&AuroraParams> {
        self.aurora.as_ref().filter(|b| b.on)
    }

    /// The town's glow when it draws: Some, on and of some strength.
    pub fn light_pollution_drawn(&self) -> Option<&LightPollutionParams> {
        self.light_pollution.as_ref().filter(|b| b.on && b.strength > 0.0)
    }
}

impl LightPollutionParams {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = LightPollutionParams::default();
        f.range(prefix, "strength", &mut self.strength, LIGHT_POLLUTION_STRENGTH_RANGE.0, LIGHT_POLLUTION_STRENGTH_RANGE.1, d.strength);
        f.wrap360(prefix, "azimuth_deg", &mut self.azimuth_deg, d.azimuth_deg);
        f.range(prefix, "distance_km", &mut self.distance_km, LIGHT_POLLUTION_DISTANCE_RANGE.0, LIGHT_POLLUTION_DISTANCE_RANGE.1, d.distance_km);
        f.range(prefix, "lamps", &mut self.lamps, LIGHT_POLLUTION_LAMPS_RANGE.0, LIGHT_POLLUTION_LAMPS_RANGE.1, d.lamps);
        if let Some(radius) = self.radius_km.as_mut() {
            f.range(prefix, "radius_km", radius, LIGHT_POLLUTION_RADIUS_RANGE.0, LIGHT_POLLUTION_RADIUS_RANGE.1, LIGHT_POLLUTION_RADIUS_DEFAULT_KM);
        }
        if let Some(kelvin) = self.led_kelvin.as_mut() {
            f.range(prefix, "led_kelvin", kelvin, LIGHT_POLLUTION_LED_KELVIN_RANGE.0, LIGHT_POLLUTION_LED_KELVIN_RANGE.1, LIGHT_POLLUTION_LED_KELVIN_DEFAULT);
        }
    }
}

impl MilkyWayParams {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = MilkyWayParams::default();
        f.range(prefix, "strength", &mut self.strength, MILKY_WAY_STRENGTH_RANGE.0, MILKY_WAY_STRENGTH_RANGE.1, d.strength);
        f.wrap360(prefix, "turn_deg", &mut self.turn_deg, d.turn_deg);
        f.range(prefix, "tilt_deg", &mut self.tilt_deg, MILKY_WAY_TILT_RANGE.0, MILKY_WAY_TILT_RANGE.1, d.tilt_deg);
        f.range(prefix, "core", &mut self.core, MILKY_WAY_CORE_RANGE.0, MILKY_WAY_CORE_RANGE.1, d.core);
        f.range(prefix, "dust", &mut self.dust, MILKY_WAY_DUST_RANGE.0, MILKY_WAY_DUST_RANGE.1, d.dust);
    }
}

impl NebulaParams {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = NebulaParams::default();
        f.range(prefix, "amount", &mut self.amount, NEBULA_AMOUNT_RANGE.0, NEBULA_AMOUNT_RANGE.1, d.amount);
        f.range(prefix, "size", &mut self.size, NEBULA_SIZE_RANGE.0, NEBULA_SIZE_RANGE.1, d.size);
        f.range(prefix, "brightness", &mut self.brightness, NEBULA_BRIGHTNESS_RANGE.0, NEBULA_BRIGHTNESS_RANGE.1, d.brightness);
        f.range(prefix, "realism", &mut self.realism, NEBULA_REALISM_RANGE.0, NEBULA_REALISM_RANGE.1, d.realism);
    }
}

impl AuroraParams {
    /// `color` as clamp() holds it (`is_choice`: case and space forgiving); anything else is Classic.
    pub fn color(&self) -> AuroraColor {
        if is_choice(&self.color, "magenta tops") {
            AuroraColor::MagentaTops
        } else if is_choice(&self.color, "storm") {
            AuroraColor::Storm
        } else if is_choice(&self.color, "custom") {
            AuroraColor::Custom
        } else {
            AuroraColor::Classic
        }
    }

    /// The line amounts the layer draws (green, red, nitrogen): the preset's, or `mix` for Custom.
    pub fn line_mix(&self) -> [f32; 3] {
        match self.color() {
            AuroraColor::Classic => AURORA_PRESET_MIX[0],
            AuroraColor::MagentaTops => AURORA_PRESET_MIX[1],
            AuroraColor::Storm => AURORA_PRESET_MIX[2],
            AuroraColor::Custom => self.mix,
        }
    }

    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = AuroraParams::default();
        f.range(prefix, "strength", &mut self.strength, AURORA_STRENGTH_RANGE.0, AURORA_STRENGTH_RANGE.1, d.strength);
        f.choice(prefix, "color", &mut self.color, AURORA_COLOR_NAMES);
        // `color` holds each channel to 0..=hi and reports the field once; the lines' floor is 0 as AURORA_MIX_RANGE says.
        f.color(prefix, "mix", &mut self.mix, AURORA_MIX_RANGE.1, d.mix);
        f.wrap360(prefix, "direction_deg", &mut self.direction_deg, d.direction_deg);
        f.range(prefix, "height_deg", &mut self.height_deg, AURORA_HEIGHT_RANGE.0, AURORA_HEIGHT_RANGE.1, d.height_deg);
        f.range(prefix, "width_deg", &mut self.width_deg, AURORA_WIDTH_RANGE.0, AURORA_WIDTH_RANGE.1, d.width_deg);
        f.range(prefix, "folds", &mut self.folds, AURORA_FOLDS_RANGE.0, AURORA_FOLDS_RANGE.1, d.folds);
        f.range(prefix, "rays", &mut self.rays, AURORA_RAYS_RANGE.0, AURORA_RAYS_RANGE.1, d.rays);
    }
}

impl StudioParams {
    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = StudioParams::default();
        f.color(prefix, "top", &mut self.top, 10.0, d.top);
        f.color(prefix, "horizon", &mut self.horizon, 10.0, d.horizon);
        f.color(prefix, "floor", &mut self.floor, 10.0, d.floor);
        f.range(prefix, "horizon_softness", &mut self.horizon_softness, 0.01, 1.0, d.horizon_softness);
        if let Some(room) = self.room.as_mut() {
            room.clamp_fields(&join_path(prefix, "room"), f);
        }
        if let Some(cathedral) = self.cathedral.as_mut() {
            let clamped = cathedral.clamped();
            if clamped != *cathedral {
                f.push(prefix, "cathedral");
                *cathedral = clamped;
            }
        }
    }
}

impl LightParams {
    pub fn shape(&self) -> LightShape {
        if is_choice(&self.shape, "disc") {
            LightShape::Disc
        } else if is_choice(&self.shape, "ring") {
            LightShape::Ring
        } else if is_choice(&self.shape, "polygon") {
            LightShape::Polygon
        } else if is_choice(&self.shape, "stroke") {
            LightShape::Stroke
        } else if is_choice(&self.shape, "scrim") {
            LightShape::Scrim
        } else if is_choice(&self.shape, "paint") {
            LightShape::Paint
        } else if is_choice(&self.shape, "pattern") {
            LightShape::Pattern
        } else {
            LightShape::Rect
        }
    }

    pub fn blend(&self) -> Blend {
        if is_choice(&self.blend, "multiply") {
            Blend::Multiply
        } else {
            Blend::Add
        }
    }

    /// Light or shadow caster. None, and a kind that is not a listed name,
    /// read as a light; loose spellings read right before clamp() fixes them.
    pub fn kind(&self) -> LightKind {
        match self.kind.as_deref() {
            Some(kind) if is_choice(kind, "caster") => LightKind::Caster,
            Some(kind) if is_choice(kind, "lightning") => LightKind::Lightning,
            _ => LightKind::Light,
        }
    }

    /// True for a shadow caster (`kind` "caster").
    pub fn is_caster(&self) -> bool {
        self.kind() == LightKind::Caster
    }

    /// True for a lightning bolt (`kind` "lightning"): not a light the layers draw.
    pub fn is_lightning(&self) -> bool {
        self.kind() == LightKind::Lightning
    }

    /// The lightning block as clamp() holds it, or the defaults when there is none.
    pub fn lightning_params(&self) -> LightningParams {
        let mut block = self.lightning.clone().unwrap_or_default();
        block.clamp_fields("", &mut Fixes::default());
        block
    }

    /// A new lightning layer as "+ Lightning" adds it (the app names it): the
    /// bolt of `seed` where the weather's own bolt of that seed stands
    /// (`weather::BoltPlace::seeded`), at its natural spread, brightness and
    /// branches. Already clamped.
    pub fn new_lightning(seed: u32) -> LightParams {
        let place = crate::weather::BoltPlace::seeded(seed);
        let (top, foot) = (place.top.to_degrees(), place.foot.to_degrees());
        LightParams {
            name: DEFAULT_LIGHTNING_NAME.to_string(),
            shape: LightShape::Rect.as_str().to_string(),
            azimuth_deg: place.azimuth.to_degrees().rem_euclid(360.0),
            elevation_deg: 0.5 * (top + foot),
            width_deg: LIGHTNING_WIDTH_DEG,
            height_deg: top - foot,
            roll_deg: 0.0,
            softness: 0.0,
            intensity_ev: 0.0,
            kind: Some(LightKind::Lightning.as_str().to_string()),
            lightning: Some(LightningParams { seed, ..LightningParams::default() }),
            ..LightParams::default()
        }
    }

    /// Plan P1: the 3D placement the light is drawn at, or None for a light
    /// drawn as a 2D one: no `space`, or a caster, a bolt, a stroke or a
    /// paint layer, which keep the block but are placed as before (a stroke
    /// in 3D is phase 2's). A pattern (plan P2) is always 3D: clamp() gives
    /// it a face.
    pub fn in_space(&self) -> Option<&SpaceParams> {
        let space = self.space.as_ref()?;
        let in_box = matches!(self.shape(), LightShape::Rect | LightShape::Disc | LightShape::Ring | LightShape::Polygon | LightShape::Scrim | LightShape::Pattern);
        (self.kind() == LightKind::Light && in_box).then_some(space)
    }

    /// The caster block as clamp() holds it, or the defaults when there is none.
    pub fn caster_params(&self) -> CasterParams {
        self.caster.as_ref().map(CasterParams::clamped).unwrap_or_default()
    }

    /// The widest `width_deg` / `height_deg` clamp() keeps: SHAPED_SPAN_MAX_DEG
    /// (120) for a polygon, a scrim and a caster, which are drawn in the
    /// light's gnomonic box (it stretches toward its edges), 170 otherwise.
    /// clamp_fields and the gizmo (R7) read it.
    pub fn max_span_deg(&self) -> f32 {
        if self.is_caster() || matches!(self.shape(), LightShape::Polygon | LightShape::Scrim) {
            SHAPED_SPAN_MAX_DEG
        } else {
            LIGHT_SPAN_MAX_DEG
        }
    }

    /// A new caster as "+ Caster" adds it (the app names and places it, R6):
    /// a 60 x 45 degree box of leaves at azimuth 0, 15 degrees up, sharp,
    /// blocking fully. It is also a Multiply flag at EV 0, so one that loses
    /// its kind (a patch that leaves it out, an older build) adds no light.
    /// Already clamped.
    pub fn new_caster() -> LightParams {
        LightParams {
            name: DEFAULT_CASTER_NAME.to_string(),
            shape: LightShape::Rect.as_str().to_string(),
            azimuth_deg: 0.0,
            elevation_deg: 15.0,
            width_deg: 60.0,
            height_deg: 45.0,
            roll_deg: 0.0,
            softness: 0.0,
            intensity_ev: 0.0,
            blend: Blend::Multiply.as_str().to_string(),
            gobo: Some(GoboParams { kind: GoboKind::Leaves.as_str().to_string(), distance: 0.0, ..GoboParams::default() }),
            kind: Some(LightKind::Caster.as_str().to_string()),
            caster: Some(CasterParams::default()),
            ..LightParams::default()
        }
    }

    fn clamp_fields(&mut self, prefix: &str, f: &mut Fixes) {
        let d = LightParams::default();
        // A shadow caster (redesign §5) reads only its placement and its
        // pattern, laid in its rectangle: it is always a rect, never the key
        // (below, after `blend`), and spans at most max_span_deg (below).
        // `kind()` reads loose spellings, so this holds before `kind` itself
        // is fixed at the end.
        let caster_kind = self.is_caster();
        // A lightning layer is never the key either: it adds no layer light.
        let no_key = caster_kind || self.is_lightning();
        if self.name.chars().count() > LIGHT_NAME_LIMIT {
            self.name = self.name.chars().take(LIGHT_NAME_LIMIT).collect();
            f.push(prefix, "name");
        }
        if caster_kind && self.shape() != LightShape::Rect {
            self.shape = LightShape::Rect.as_str().to_string();
            f.push(prefix, "shape");
        }
        f.choice(prefix, "shape", &mut self.shape, LIGHT_SHAPE_NAMES);
        f.range(prefix, "corner", &mut self.corner, 0.0, 1.0, d.corner);
        f.range(prefix, "inner", &mut self.inner, 0.0, 0.95, d.inner);
        f.wrap360(prefix, "azimuth_deg", &mut self.azimuth_deg, d.azimuth_deg);
        f.range(prefix, "elevation_deg", &mut self.elevation_deg, -90.0, 90.0, d.elevation_deg);
        f.range(prefix, "width_deg", &mut self.width_deg, 0.1, LIGHT_SPAN_MAX_DEG, d.width_deg);
        f.range(prefix, "height_deg", &mut self.height_deg, 0.1, LIGHT_SPAN_MAX_DEG, d.height_deg);
        f.wrap180(prefix, "roll_deg", &mut self.roll_deg, d.roll_deg);
        f.range(prefix, "softness", &mut self.softness, 0.0, 1.0, d.softness);
        f.range(prefix, "hotspot", &mut self.hotspot, 0.0, 1.0, d.hotspot);
        f.range(prefix, "intensity_ev", &mut self.intensity_ev, -10.0, 20.0, d.intensity_ev);
        f.range(prefix, "kelvin", &mut self.kelvin, KELVIN_RANGE.0, KELVIN_RANGE.1, d.kelvin);
        f.range(prefix, "tint", &mut self.tint, -1.0, 1.0, d.tint);
        f.choice(prefix, "blend", &mut self.blend, BLEND_NAMES);
        if no_key && self.key {
            // A caster adds no light, so it never is the key (nor a bolt). Cleared here
            // (and so in clamped()), it never takes clamp()'s single key slot.
            self.key = false;
            f.push(prefix, "key");
        }
        if self.shape() == LightShape::Paint {
            // A paint layer is strokes anywhere on the sky: not one light the
            // engine can stand in for, and nothing hangs in front of it.
            if self.key {
                self.key = false;
                f.push(prefix, "key");
            }
            for (field, cleared) in [
                ("image", self.image.take().is_some()),
                ("gobo", self.gobo.take().is_some()),
                ("aim", self.aim.take().is_some()),
                ("imperfections", self.imperfections.take().is_some()),
            ] {
                if cleared {
                    f.push(prefix, field);
                }
            }
        }
        if let Some(paint) = self.paint.as_mut() {
            paint.clamp_fields(&join_path(prefix, "paint"), f);
        }
        if let Some(rgb) = self.rgb.as_mut() {
            f.color(prefix, "rgb", rgb, 1.0, [1.0; 3]);
        }
        if let Some(polygon) = self.polygon.as_mut() {
            polygon.clamp_fields(&join_path(prefix, "polygon"), f);
        }
        if let Some(stroke) = self.stroke.as_mut() {
            stroke.clamp_fields(&join_path(prefix, "stroke"), f);
        }
        if let Some(scrim) = self.scrim.as_mut() {
            scrim.clamp_fields(&join_path(prefix, "scrim"), f);
        }
        // A polygon, a scrim or a caster is drawn in the light's gnomonic
        // box, which stretches toward its edges: past about 120 degrees
        // across a shape distorts (the spec's limit for one shaped light). A
        // stroke may be longer, and rect, disc and ring keep A1's 170 above.
        let span = self.max_span_deg();
        if span < LIGHT_SPAN_MAX_DEG {
            f.range(prefix, "width_deg", &mut self.width_deg, 0.1, span, d.width_deg);
            f.range(prefix, "height_deg", &mut self.height_deg, 0.1, span, d.height_deg);
        }
        if let Some(gels) = self.gels.as_mut() {
            // Known names only, spelled as the table spells them, at most GEL_LIMIT.
            let clean = super::gels::clean_names(gels);
            if clean != *gels {
                *gels = clean;
                f.push(prefix, "gels");
            }
        }
        if let Some(name) = self.source.take() {
            // A known source, spelled as the table spells it. An unknown one
            // hands the colour back to the Kelvin.
            self.source = super::spectrum::source(&name).map(|row| row.name.to_string());
            if self.source.as_deref() != Some(name.as_str()) {
                f.push(prefix, "source");
            }
        }
        if let Some(quality) = self.source_quality.as_mut() {
            f.range(prefix, "source_quality", quality, 0.0, 1.0, super::spectrum::LED_QUALITY_DEFAULT);
        }
        if let Some(image) = self.image.as_mut() {
            image.clamp_fields(&join_path(prefix, "image"), f);
        }
        if let Some(gobo) = self.gobo.as_mut() {
            gobo.clamp_fields(&join_path(prefix, "gobo"), f);
        }
        if let Some(aim) = self.aim.as_mut() {
            aim.clamp_fields(&join_path(prefix, "aim"), f);
        }
        if let Some(imperfections) = self.imperfections.as_mut() {
            imperfections.clamp_fields(&join_path(prefix, "imperfections"), f);
        }
        if let Some(kind) = self.kind.as_mut() {
            f.choice(prefix, "kind", kind, LIGHT_KIND_NAMES);
        }
        if let Some(block) = self.caster.as_mut() {
            // Held whatever the kind: a light keeps a block it does not read.
            block.clamp_fields(&join_path(prefix, "caster"), f);
        }
        if let Some(block) = self.lightning.as_mut() {
            block.clamp_fields(&join_path(prefix, "lightning"), f);
        }
        if let Some(modifier) = self.modifier.as_mut() {
            modifier.clamp_fields(&join_path(prefix, "modifier"), f);
        }
        if let Some(distance) = self.distance_m.as_mut() {
            f.range(prefix, "distance_m", distance, 0.0, 60.0, 0.0);
        }
        if let Some(space) = self.space.as_mut() {
            space.clamp_fields(&join_path(prefix, "space"), f);
        }
        if let Some(pattern) = self.pattern.as_mut() {
            pattern.clamp_fields(&join_path(prefix, "pattern"), f);
        }
        if let Some(glow) = self.glow.as_mut() {
            glow.clamp_fields(&join_path(prefix, "glow"), f);
        }
        if self.shape() == LightShape::Pattern && self.kind() == LightKind::Light {
            // A pattern is its own content on its own face: no picture, gobo,
            // aim (its face's beam shapes it), wear or modifier housing.
            for (field, cleared) in [
                ("image", self.image.take().is_some()),
                ("gobo", self.gobo.take().is_some()),
                ("aim", self.aim.take().is_some()),
                ("imperfections", self.imperfections.take().is_some()),
                ("modifier", self.modifier.take().is_some()),
            ] {
                if cleared {
                    f.push(prefix, field);
                }
            }
            // Always 3D, its face holding the pattern's aspect.
            let had_space = self.space.is_some();
            if let Some(field) = super::pattern::hold_face(self) {
                if had_space {
                    f.push(&join_path(prefix, "space"), field);
                }
            }
        }
        // A candle stands in 3D, upright, as its flame (candle_params.rs).
        hold_candle(self, prefix, f);
        // A 3D light's 2D placement follows its face (not read, so not reported).
        super::space::follow_face(self);
    }
}

/// The dotted paths clamp() changed, in visiting order.
#[derive(Default)]
struct Fixes {
    changed: Vec<String>,
}

impl Fixes {
    fn push(&mut self, prefix: &str, field: &str) {
        self.changed.push(join_path(prefix, field));
    }

    /// NaN becomes the field's default; everything else (infinities included) is clamped.
    fn range(&mut self, prefix: &str, field: &str, value: &mut f32, lo: f32, hi: f32, fallback: f32) {
        let old = *value;
        let new = hold(old, (lo, hi), fallback);
        if old.is_nan() || new != old {
            *value = new;
            self.push(prefix, field);
        }
    }

    /// Azimuths wrap into [0, 360) instead of clamping: 370 means 10.
    fn wrap360(&mut self, prefix: &str, field: &str, value: &mut f32, fallback: f32) {
        let old = *value;
        if (0.0..360.0).contains(&old) {
            return;
        }
        *value = if old.is_finite() { wrap_azimuth(old) } else { fallback };
        self.push(prefix, field);
    }

    /// Yaw and roll wrap into [-180, 180]; both ends are kept as given.
    fn wrap180(&mut self, prefix: &str, field: &str, value: &mut f32, fallback: f32) {
        let old = *value;
        if (-180.0..=180.0).contains(&old) {
            return;
        }
        *value = if old.is_finite() { (old + 180.0).rem_euclid(360.0) - 180.0 } else { fallback };
        self.push(prefix, field);
    }

    fn int<T: PartialOrd + Copy>(&mut self, prefix: &str, field: &str, value: &mut T, lo: T, hi: T) {
        let old = *value;
        let new = if old < lo {
            lo
        } else if old > hi {
            hi
        } else {
            old
        };
        if new != old {
            *value = new;
            self.push(prefix, field);
        }
    }

    /// A colour: each channel from 0 to `hi` like range(), reported once.
    fn color(&mut self, prefix: &str, field: &str, value: &mut [f32; 3], hi: f32, fallback: [f32; 3]) {
        let mut changed = false;
        for (channel, default) in value.iter_mut().zip(fallback) {
            let old = *channel;
            let new = if old.is_nan() { default } else { old.clamp(0.0, hi) };
            if old.is_nan() || new != old {
                *channel = new;
                changed = true;
            }
        }
        if changed {
            self.push(prefix, field);
        }
    }

    /// Trims and lowercases a known choice; anything else falls back to the first choice.
    fn choice(&mut self, prefix: &str, field: &str, value: &mut String, choices: &[&str]) {
        let normal = value.trim().to_ascii_lowercase();
        let new = if choices.contains(&normal.as_str()) { normal } else { choices[0].to_string() };
        if *value != new {
            *value = new;
            self.push(prefix, field);
        }
    }
}

/// `prefix.field`; the root has no prefix.
fn join_path(prefix: &str, field: &str) -> String {
    if prefix.is_empty() {
        field.to_string()
    } else {
        format!("{prefix}.{field}")
    }
}

/// The path with every list index blanked (`lights[3].rgb` becomes
/// `lights[].rgb`): the form template_for() and integer_range() match on.
fn schema_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    let mut in_index = false;
    for ch in path.chars() {
        match ch {
            '[' => {
                in_index = true;
                out.push('[');
            }
            ']' => {
                in_index = false;
                out.push(']');
            }
            _ if in_index => {}
            _ => out.push(ch),
        }
    }
    out
}

/// A value as a JSON tree, through its own serialiser.
fn json_tree<T: SerJson>(value: &T) -> Result<JsonValue, String> {
    JsonValue::deserialize_json(&value.serialize_json()).map_err(|e| format!("internal: {e}"))
}

/// The complete object a patch starts from when it creates something that is
/// not there yet. Every light in a patched "lights" list starts from the
/// default light, so a patch names only the fields it changes; so does a
/// light's optional shape block.
fn template_for(schema: &str) -> Option<JsonValue> {
    match schema {
        "lights[]" => json_tree(&LightParams::default()).ok(),
        "lights[].polygon" => json_tree(&PolygonParams::default()).ok(),
        "lights[].stroke" => json_tree(&StrokeParams::default()).ok(),
        "lights[].scrim" => json_tree(&ScrimParams::default()).ok(),
        "lights[].image" => json_tree(&LightImageParams::default()).ok(),
        "lights[].gobo" => json_tree(&GoboParams::default()).ok(),
        "lights[].aim" => json_tree(&AimParams::default()).ok(),
        "lights[].imperfections" => json_tree(&ImperfectionParams::default()).ok(),
        "lights[].caster" => json_tree(&CasterParams::default()).ok(),
        "lights[].paint" => json_tree(&PaintParams::default()).ok(),
        "lights[].paint.strokes[]" => json_tree(&PaintStroke::default()).ok(),
        "lights[].paint.strokes[].stroke" => json_tree(&StrokeParams::default()).ok(),
        "lights[].lightning" => json_tree(&LightningParams::default()).ok(),
        "studio.room" => json_tree(&RoomParams::default()).ok(),
        "studio.room.road" => json_tree(&RoadParams::default()).ok(),
        "studio.room.windows[]" => json_tree(&RoomWindow::default()).ok(),
        "lights[].modifier" => json_tree(&ModifierParams::default()).ok(),
        "lights[].space" => json_tree(&SpaceParams::default()).ok(),
        "lights[].pattern" => json_tree(&PatternParams::default()).ok(),
        "lights[].glow" => json_tree(&GlowParams::default()).ok(),
        "base_image" => json_tree(&BaseImageParams::default()).ok(),
        "sky.volumetric" => json_tree(&VolumetricParams::default()).ok(),
        "sky.weather" => json_tree(&WeatherParams::default()).ok(),
        "sky.cloud_stack" => json_tree(&CloudStackParams::default()).ok(),
        "sky.cloud_stack.layers[]" => json_tree(&CloudLayerParams::default()).ok(),
        "sky.cloud_stack.layers[].cirrus" => json_tree(&CirrusParams::default()).ok(),
        "sky.cloud_stack.layers[].cirrostratus" => json_tree(&CirrostratusParams::default()).ok(),
        "sky.cloud_stack.layers[].altocumulus" => json_tree(&AltocumulusParams::default()).ok(),
        "sky.cloud_stack.layers[].nimbostratus" => json_tree(&NimbostratusParams::default()).ok(),
        "sky.cloud_stack.layers[].stratus" => json_tree(&StratusParams::default()).ok(),
        "sky.cloud_stack.layers[].stratocumulus" => json_tree(&StratocumulusParams::default()).ok(),
        "sky.cloud_stack.layers[].cumulus" => json_tree(&CumulusParams::default()).ok(),
        "sky.cloud_stack.layers[].classic" => json_tree(&ClassicLook::default()).ok(),
        "sky.night.milky_way" => json_tree(&MilkyWayParams::default()).ok(),
        "sky.night.nebulas" => json_tree(&NebulaParams::default()).ok(),
        "sky.night.aurora" => json_tree(&AuroraParams::default()).ok(),
        "sky.night.light_pollution" => json_tree(&LightPollutionParams::default()).ok(),
        "sky.night.star_grain" => json_tree(&StarGrainParams::default()).ok(),
        "sky.night.space_nebula" => json_tree(&SpaceNebulaParams::default()).ok(),
        "sky.night.space_nebula.clouds[]" => json_tree(&SpaceCloudParams::default()).ok(),
        "sky.bodies[]" => json_tree(&SkyBodyParams::default()).ok(),
        "sky.bodies[].giant" => json_tree(&GasGiantParams::default()).ok(),
        "sky.bodies[].giant.rings" => json_tree(&RingParams::default()).ok(),
        "sky.bodies[].star" => json_tree(&StarParams::default()).ok(),
        "sky.bodies[].rocky" => json_tree(&RockyMoonParams::default()).ok(),
        "sky.bodies[].world" => json_tree(&WorldParams::default()).ok(),
        "sky.bodies[].hole" => json_tree(&BlackHoleParams::default()).ok(),
        "floor" => json_tree(&FloorParams::default()).ok(),
        "buildings" => json_tree(&BuildingsParams::default()).ok(),
        _ => None,
    }
}

/// Integer fields, with the range their Rust type holds. micro-serde refuses
/// `3.6` or `-1` for a `u32`, so numbers aimed at these are rounded into range
/// before the typed parse.
fn integer_range(schema: &str) -> Option<(f64, f64)> {
    match schema {
        "version" | "seed" | "buildings.seed" | "sky.sun.month" | "sky.sun.day" | "lights[].polygon.sides" => Some((0.0, u32::MAX as f64)),
        "sky.sun.year" | "studio.room.columns.level" => Some((i32::MIN as f64, i32::MAX as f64)),
        "lights[].gobo.panes_x" | "lights[].gobo.panes_y" | "lights[].gobo.slats" | "lights[].gobo.seed" => Some((0.0, u32::MAX as f64)),
        "lights[].imperfections.seed" => Some((0.0, u32::MAX as f64)),
        "lights[].pattern.rows" | "lights[].pattern.columns" => Some((0.0, u32::MAX as f64)),
        "sky.volumetric.steps" => Some((0.0, u32::MAX as f64)),
        "sky.weather.seed" => Some((0.0, u32::MAX as f64)),
        "sky.cloud_stack.march_steps" | "sky.cloud_stack.layers[].seed" => Some((0.0, u32::MAX as f64)),
        "sky.night.nebulas.seed" | "sky.night.aurora.seed" => Some((0.0, u32::MAX as f64)),
        "sky.bodies[].seed" => Some((0.0, u32::MAX as f64)),
        "sky.night.space_nebula.seed" | "sky.night.space_nebula.clouds[].seed" => Some((0.0, u32::MAX as f64)),
        "floor.seed" | "floor.lanes" => Some((0.0, u32::MAX as f64)),
        "studio.room.road.lanes" => Some((0.0, u32::MAX as f64)),
        "studio.room.windows[].panes_x" | "studio.room.windows[].panes_y" | "studio.room.windows[].lower_panes_x" | "studio.room.windows[].lower_panes_y" => Some((0.0, u32::MAX as f64)),
        "studio.room.windows[].leaves" | "studio.room.windows[].seed" => Some((0.0, u32::MAX as f64)),
        _ => None,
    }
}

/// Lists of numbers whose length their Rust type fixes (`[f32; N]`), with
/// that length: the colours, the barn doors and each [x, y] of a point list.
/// micro-serde refuses another length with a token at a position in the
/// merged text, so `check_length` names the field instead (M13).
fn fixed_length(schema: &str) -> Option<usize> {
    match schema {
        "sky.atmosphere.ground_color" | "sky.night.glow_color" | "studio.top" | "studio.horizon" | "studio.floor" => Some(3),
        "studio.room.floor" | "studio.room.wall" | "studio.room.ceiling" | "studio.room.road.asphalt" => Some(3),
        "lights[].rgb" | "lights[].stroke.end_rgb" | "lights[].caster.tint" | "lights[].paint.strokes[].rgb" => Some(3),
        "lights[].lightning.glow_rgb" => Some(3),
        "lights[].aim.barn_doors" => Some(4),
        "lights[].space.position_m" => Some(3),
        "sky.night.aurora.mix" | "floor.tint" | "floor.beside_color" => Some(3),
        "floor.pitch_centre_m" => Some(2),
        "studio.room.windows[].frame_color" | "studio.room.windows[].surround_color" | "studio.room.windows[].door_color" => Some(3),
        "lights[].polygon.points[]" | "lights[].stroke.points[]" | "lights[].paint.strokes[].stroke.points[]" => Some(2),
        _ => None,
    }
}

/// A value given for a fixed-length list (`fixed_length`) must be a list of
/// that many numbers, and so must each item of a point list; the error names
/// the field, or the item. Anything else passes through.
fn check_length(value: &JsonValue, schema: &str, path: &str) -> Result<(), String> {
    if let Some(n) = fixed_length(schema) {
        return match value.as_array() {
            Some(items) if items.len() == n && items.iter().all(|item| item.is_number()) => Ok(()),
            _ => Err(format!("{path} must be a list of {n} numbers")),
        };
    }
    let item_schema = format!("{schema}[]");
    if let (Some(items), Some(_)) = (value.as_array(), fixed_length(&item_schema)) {
        for (i, item) in items.iter().enumerate() {
            check_length(item, &item_schema, &format!("{path}[{i}]"))?;
        }
    }
    Ok(())
}

/// Keys in sorted order, so reports come out the same every time.
fn sorted_keys(map: &HashMap<String, JsonValue>) -> Vec<&String> {
    let mut keys: Vec<&String> = map.keys().collect();
    keys.sort();
    keys
}

fn kind_name(value: &JsonValue) -> &'static str {
    match value {
        JsonValue::Object(_) => "an object",
        JsonValue::Array(items) if items.first().is_some_and(|item| item.is_number()) => "a list of numbers",
        JsonValue::Array(_) => "a list",
        JsonValue::String(_) => "a string",
        JsonValue::Bool(_) => "true or false",
        JsonValue::Null => "null",
        other if other.is_number() => "a number",
        _ => "a value",
    }
}

/// A patch value must have the JSON kind of the value it replaces, so the
/// error names the field instead of a position in an internal string.
fn check_kind(existing: &JsonValue, value: &JsonValue, path: &str) -> Result<(), String> {
    let fits = match existing {
        JsonValue::Object(_) => value.is_object(),
        JsonValue::Array(items) => match value.as_array() {
            // A colour stays a list of numbers.
            Some(new_items) => {
                !items.first().is_some_and(|item| item.is_number())
                    || new_items.iter().all(|item| item.is_number())
            }
            None => false,
        },
        JsonValue::String(_) => value.is_string(),
        JsonValue::Bool(_) => value.as_bool().is_some(),
        other if other.is_number() => value.is_number(),
        _ => true,
    };
    if fits {
        Ok(())
    } else {
        Err(format!("{path} must be {}", kind_name(existing)))
    }
}

/// Rounds a number aimed at an integer field into that field's type, and
/// reports the path when that changed it. Any other value passes through.
fn coerce_number(value: &JsonValue, schema: &str, path: &str, report: &mut Vec<String>) -> JsonValue {
    match (integer_range(schema), value.as_f64()) {
        (Some((lo, hi)), Some(number)) => {
            let fixed = number.round().clamp(lo, hi);
            if fixed != number {
                report.push(path.to_string());
            }
            if lo >= 0.0 {
                JsonValue::U64(fixed as u64)
            } else {
                JsonValue::I64(fixed as i64)
            }
        }
        _ => value.clone(),
    }
}

/// Merges `patch` into `base` key by key: objects recurse, everything else replaces.
fn merge_object(
    base: &mut HashMap<String, JsonValue>,
    patch: &HashMap<String, JsonValue>,
    prefix: &str,
    report: &mut Vec<String>,
) -> Result<(), String> {
    for key in sorted_keys(patch) {
        let value = &patch[key];
        let path = join_path(prefix, key);
        let schema = schema_path(&path);
        // A list whose items have a template (the lights) is replaced whole,
        // and each item starts from the template.
        if let (Some(items), Some(template)) = (value.as_array(), template_for(&format!("{schema}[]"))) {
            let mut list = Vec::with_capacity(items.len());
            for (i, item) in items.iter().enumerate() {
                let item_path = format!("{path}[{i}]");
                let fields = item.as_object().ok_or_else(|| format!("{item_path} must be an object"))?;
                let mut merged = template.clone();
                if let JsonValue::Object(target) = &mut merged {
                    merge_object(target, fields, &item_path, report)?;
                }
                list.push(merged);
            }
            base.insert(key.clone(), JsonValue::Array(list));
            continue;
        }
        match base.get_mut(key.as_str()) {
            Some(existing) if !existing.is_null() && !value.is_null() => match (existing, value) {
                (JsonValue::Object(target), JsonValue::Object(fields)) => {
                    merge_object(target, fields, &path, report)?;
                }
                (existing, value) => {
                    check_kind(existing, value, &path)?;
                    check_length(value, &schema, &path)?;
                    *existing = coerce_number(value, &schema, &path, report);
                }
            },
            _ => {
                // Not in the current settings: an optional field that is off,
                // or an unknown key (merge_json's typed round trip tells them
                // apart). A null clears an optional field.
                let fresh = match (value, template_for(&schema)) {
                    (JsonValue::Object(fields), Some(mut template)) => {
                        if let JsonValue::Object(target) = &mut template {
                            merge_object(target, fields, &path, report)?;
                        }
                        template
                    }
                    _ => {
                        if !value.is_null() {
                            check_length(value, &schema, &path)?;
                        }
                        coerce_number(value, &schema, &path, report)
                    }
                };
                base.insert(key.clone(), fresh);
            }
        }
    }
    Ok(())
}

/// Reports every patch key that the typed round trip (`kept`) dropped.
fn collect_ignored(kept: &JsonValue, patch: &HashMap<String, JsonValue>, prefix: &str, report: &mut Vec<String>) {
    for key in sorted_keys(patch) {
        let value = &patch[key];
        let path = join_path(prefix, key);
        match (kept.get(key), value) {
            (None, _) => {
                // A null on an absent key is either an optional field that is
                // already off or an unknown key; neither changes anything.
                if !value.is_null() {
                    report.push(format!("ignored: {path}"));
                }
            }
            (Some(kept_value), JsonValue::Object(fields)) if kept_value.is_object() => {
                collect_ignored(kept_value, fields, &path, report);
            }
            (Some(JsonValue::Array(kept_items)), JsonValue::Array(items)) => {
                for (i, (kept_item, item)) in kept_items.iter().zip(items).enumerate() {
                    if let (JsonValue::Object(_), JsonValue::Object(fields)) = (kept_item, item) {
                        collect_ignored(kept_item, fields, &format!("{path}[{i}]"), report);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Names and seeds the cloud layers of a patched list as "+ Cloud" names and seeds one (design §1.5). An item the
/// patch gives no "name" gets the lowest free "<Type> N", in list order, among the layers named so far (the names the
/// patch gives and the ones given before it here). One it gives no "seed" gets the first fresh seed, from its own
/// index up, that no other layer holds (the seeds the patch gives and the ones given before it here), so it never
/// draws the clumps of a layer the patch keeps. A genus this build does not know keeps the template's "" and 0. An item
/// that names a species of its type takes that species' rows as the Species row gives them (`set_species`), but for the
/// numbers the item gives itself, which stay as given, and then keeps the name only while its numbers hold it
/// (`settle_species`). One given with its lifted look (`classic`) keeps that look, and a species with a row this build
/// has no number for (a type whose block is not built yet) sets none: both keep the name as written.
fn complete_cloud_layers(layers: &mut [CloudLayerParams], items: &[JsonValue], map_seed: u32) {
    let given = |item: &JsonValue, key: &str| item.as_object().is_some_and(|fields| fields.contains_key(key));
    for (index, item) in items.iter().enumerate().take(layers.len()) {
        let Some(genus) = layers[index].genus() else {
            continue;
        };
        let species = item.get("species").and_then(JsonValue::as_str).and_then(|name| crate::cloud_species::find_species(genus, name));
        let readable = |species: &&crate::cloud_species::CloudSpecies| species.rows.iter().all(|(key, _)| layers[index].row(key).is_some());
        if let Some(species) = species.filter(|_| !given(item, "classic")).filter(readable) {
            let block = item.get(genus.as_str());
            let named = |key: &str| given(item, key) || block.is_some_and(|block| given(block, key));
            for &(key, value) in species.rows.iter().filter(|(key, _)| !named(key)) {
                layers[index].set_row(key, value);
            }
            layers[index].settle_species();
        }
        if !given(item, "name") {
            let named: Vec<CloudLayerParams> = layers.iter().filter(|layer| !layer.name.trim().is_empty()).cloned().collect();
            layers[index].name = next_cloud_name(&named, genus);
        }
        if !given(item, "seed") {
            let held = |seed: u32| layers.iter().enumerate().any(|(other, layer)| other != index && layer.seed == seed);
            let seed = (index..).map(|k| fresh_cloud_seed(map_seed, k, genus)).find(|&seed| !held(seed)).expect("a list holds finitely many seeds");
            layers[index].seed = seed;
        }
    }
}

/// On a map with cloud layers the older deck and volume are not drawn (design §1.5). So every field the patch names
/// under `sky.clouds`, and `sky.volumetric`, is put back as it was in `base` and reported. The assistant learns where
/// the clouds are, and no stale number waits in a block nothing reads. Keys this build does not know stay
/// collect_ignored's. A rounding the patch made in a put-back field is not reported as a clamp.
fn keep_older_clouds(merged: &mut SkyParams, base: &SkyParams, sky_patch: &JsonValue, patched_from: usize, report: &mut Vec<String>) {
    const WHY: &str = "(the clouds are layers: hdri.set_clouds)";
    if let Some(fields) = sky_patch.get("clouds").and_then(JsonValue::as_object) {
        for key in sorted_keys(fields) {
            let (kept, was) = match key.as_str() {
                "coverage" => (&mut merged.clouds.coverage, base.clouds.coverage),
                "sharpness" => (&mut merged.clouds.sharpness, base.clouds.sharpness),
                "scale" => (&mut merged.clouds.scale, base.clouds.scale),
                "altitude_m" => (&mut merged.clouds.altitude_m, base.clouds.altitude_m),
                "cirrus" => (&mut merged.clouds.cirrus, base.clouds.cirrus),
                _ => continue,
            };
            *kept = was;
            forget_reports_under(report, patched_from, &format!("sky.clouds.{key}"));
            report.push(format!("ignored: sky.clouds.{key} {WHY}"));
        }
    }
    if sky_patch.get("volumetric").is_some() {
        merged.volumetric = base.volumetric.clone();
        forget_reports_under(report, patched_from, "sky.volumetric");
        report.push(format!("ignored: sky.volumetric {WHY}"));
    }
}

/// Drops what the patch reported (from `from` on) at `path` or under it: a value that was put back was not
/// clamped, so only its "ignored" line is said.
fn forget_reports_under(report: &mut Vec<String>, from: usize, path: &str) {
    let mut patched = report.split_off(from);
    patched.retain(|p| !(p == path || p.strip_prefix(path).is_some_and(|rest| rest.starts_with('.'))));
    report.append(&mut patched);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A studio set-up with a key light and a coloured multiply light.
    fn studio_params() -> HdriParams {
        let mut p = HdriParams {
            mode: "studio".to_string(),
            intensity_ev: 1.5,
            rotation_deg: -12.5,
            seed: 42,
            ..Default::default()
        };
        p.studio.top = [0.3, 0.3, 0.35];
        p.lights.push(LightParams {
            name: "Key".to_string(),
            key: true,
            azimuth_deg: 37.5,
            elevation_deg: 20.0,
            kelvin: 4500.0,
            ..LightParams::default()
        });
        p.lights.push(LightParams {
            name: "Flag".to_string(),
            shape: "ring".to_string(),
            blend: "multiply".to_string(),
            rgb: Some([0.9, 0.8, 0.7]),
            ..LightParams::default()
        });
        p
    }

    /// Every f32 field (colours included) set to `v`, with one light.
    fn all_numbers(v: f32) -> HdriParams {
        let mut p = HdriParams {
            intensity_ev: v,
            rotation_deg: v,
            ..Default::default()
        };
        let sun = &mut p.sky.sun;
        sun.hour = v;
        sun.tz_offset = v;
        sun.latitude = v;
        sun.longitude = v;
        sun.elevation_deg = v;
        sun.azimuth_deg = v;
        let atmosphere = &mut p.sky.atmosphere;
        atmosphere.haze = v;
        atmosphere.air = v;
        atmosphere.ozone = v;
        atmosphere.ground_color = [v; 3];
        p.sky.sun_disc.size_deg = v;
        p.sky.sun_disc.softness = v;
        let clouds = &mut p.sky.clouds;
        clouds.coverage = v;
        clouds.sharpness = v;
        clouds.scale = v;
        clouds.altitude_m = v;
        clouds.cirrus = v;
        let night = &mut p.sky.night;
        night.stars = v;
        night.star_brightness = v;
        night.moon_elevation_deg = v;
        night.moon_azimuth_deg = v;
        night.moon_size_deg = v;
        night.moon_brightness = v;
        night.glow_color = [v; 3];
        night.glow_strength = v;
        let studio = &mut p.studio;
        studio.top = [v; 3];
        studio.horizon = [v; 3];
        studio.floor = [v; 3];
        studio.horizon_softness = v;
        p.lights.push(LightParams {
            corner: v,
            inner: v,
            azimuth_deg: v,
            elevation_deg: v,
            width_deg: v,
            height_deg: v,
            roll_deg: v,
            softness: v,
            hotspot: v,
            intensity_ev: v,
            kelvin: v,
            tint: v,
            rgb: Some([v; 3]),
            ..LightParams::default()
        });
        p
    }

    /// The built cloud types, one layer each (the five phase-1 types, then the Altocumulus and the Cirrostratus), every number set to `v`
    /// (each Option `Some(v)`), each layer with its own block; the stack's Cover and wind `v` too.
    fn stack_numbers(v: f32) -> HdriParams {
        let common = |genus: CloudGenus| CloudLayerParams {
            genus: genus.as_str().to_string(),
            seed: 1,
            cover: Some(v),
            wind_deg: Some(v),
            drift_km: Some(v),
            brightness: Some(v),
            sky_light: Some(v),
            lining: Some(v),
            shade_below: Some(v),
            ..CloudLayerParams::default()
        };
        let cirrus = CloudLayerParams {
            cirrus: Some(CirrusParams { base_m: v, size_km: v, streak_length: v, fineness: v, hooks: v, fall_streaks: v, patchiness: v, opacity: v, contrails: None }),
            ..common(CloudGenus::Cirrus)
        };
        let nimbostratus = CloudLayerParams {
            nimbostratus: Some(NimbostratusParams { base_m: v, tops_m: v, size_km: v, darkness: v, unevenness: v, ragged_base: v, scud: v, scud_height_m: v, rain_curtains: v, volume: false, density: v }),
            ..common(CloudGenus::Nimbostratus)
        };
        let stratus = CloudLayerParams {
            stratus: Some(StratusParams { base_m: v, size_km: v, density: v, mottling: v, streaks: v, ragged_edges: v }),
            ..common(CloudGenus::Stratus)
        };
        let stratocumulus = CloudLayerParams {
            stratocumulus: Some(StratocumulusParams { base_m: v, tops_m: v, size_km: v, softness: v, shading: v, billows: v, rolls: v, volume: false, density: v }),
            ..common(CloudGenus::Stratocumulus)
        };
        let cumulus = CloudLayerParams {
            cumulus: Some(CumulusParams { base_m: v, tops_m: v, size_km: v, puffiness: v, flat_base: v, towers: v, clustering: v, streets: v, lean: v, softness: v, volume: true, density: v }),
            ..common(CloudGenus::Cumulus)
        };
        let altocumulus = CloudLayerParams {
            altocumulus: Some(AltocumulusParams { base_m: v, cell_m: v, regularity: v, rows: v, turrets: v, softness: v }),
            ..common(CloudGenus::Altocumulus)
        };
        let cirrostratus = CloudLayerParams {
            cirrostratus: Some(CirrostratusParams { base_m: v, size_km: v, milkiness: v, mottling: v, fibres: v, halo: v }),
            ..common(CloudGenus::Cirrostratus)
        };
        let mut p = HdriParams::default();
        p.sky.cloud_stack = Some(CloudStackParams { cover: v, wind_deg: Some(v), march_steps: 64, layers: vec![cirrus, nimbostratus, stratus, stratocumulus, cumulus, altocumulus, cirrostratus], city_into_deck: Some(true) });
        p
    }

    #[test]
    fn defaults_and_a_studio_setup_pass_clamp_unchanged() {
        let mut p = HdriParams::default();
        p.lights.push(LightParams::default());
        let before = p.clone();
        assert_eq!(p.clamp(), Vec::<String>::new());
        assert_eq!(p, before);
        let mut s = studio_params();
        assert!(s.clamp().is_empty());
        assert_eq!(s.mode(), Mode::Studio);
        assert_eq!(s.lights[1].shape(), LightShape::Ring);
        assert_eq!(s.lights[1].blend(), Blend::Multiply);
        assert_eq!(HdriParams::default().mode(), Mode::Sky);
        assert_eq!(HdriParams::default().sky.sun.mode(), SunMode::Time);
    }

    #[test]
    fn every_numeric_field_is_bounded_and_reported() {
        let mut p = all_numbers(1.0e9);
        p.sky.sun.year = 99_999;
        p.sky.sun.month = 99;
        p.sky.sun.day = 99;
        let changed = p.clamp();
        let want = [
            "intensity_ev", "rotation_deg",
            "sky.sun.year", "sky.sun.month", "sky.sun.day", "sky.sun.hour", "sky.sun.tz_offset",
            "sky.sun.latitude", "sky.sun.longitude", "sky.sun.elevation_deg", "sky.sun.azimuth_deg",
            "sky.atmosphere.haze", "sky.atmosphere.air", "sky.atmosphere.ozone", "sky.atmosphere.ground_color",
            "sky.sun_disc.size_deg", "sky.sun_disc.softness",
            "sky.clouds.coverage", "sky.clouds.sharpness", "sky.clouds.scale", "sky.clouds.altitude_m",
            "sky.clouds.cirrus",
            "sky.night.stars", "sky.night.star_brightness", "sky.night.moon_elevation_deg",
            "sky.night.moon_azimuth_deg", "sky.night.moon_size_deg", "sky.night.moon_brightness",
            "sky.night.glow_color", "sky.night.glow_strength",
            "studio.top", "studio.horizon", "studio.floor", "studio.horizon_softness",
            "lights[0].corner", "lights[0].inner", "lights[0].azimuth_deg", "lights[0].elevation_deg",
            "lights[0].width_deg", "lights[0].height_deg", "lights[0].roll_deg", "lights[0].softness",
            "lights[0].hotspot", "lights[0].intensity_ev", "lights[0].kelvin", "lights[0].tint",
            "lights[0].rgb",
        ];
        assert_eq!(changed, want);
        assert_eq!(p.intensity_ev, 10.0);
        assert_eq!((p.sky.sun.year, p.sky.sun.month, p.sky.sun.day), (2100, 12, 31));
        assert_eq!(p.sky.clouds.altitude_m, 12_000.0);
        assert_eq!(p.studio.top, [10.0; 3]);
        assert_eq!(p.sky.night.glow_color, [1.0; 3]);
        assert_eq!(p.lights[0].kelvin, 20_000.0);
        assert_eq!(p.lights[0].inner, 0.95);
        assert_eq!(p.lights[0].rgb, Some([1.0; 3]));
        assert!((0.0..360.0).contains(&p.sky.sun.azimuth_deg));
        assert!((-180.0..=180.0).contains(&p.rotation_deg));
        assert!(p.clamp().is_empty(), "clamping twice changes nothing");

        // The cloud layers (design §8: the field walks gain a stack case), a separate map: every number of the stack
        // and of the six types' blocks is held to its CLOUD_* range and reported once, in clamp's order; seeds too.
        let mut s = stack_numbers(1.0e9);
        let stack = s.sky.cloud_stack.as_mut().unwrap();
        stack.march_steps = 9999;
        for layer in &mut stack.layers {
            layer.seed = u32::MAX;
        }
        let changed = s.clamp();
        let mut want: Vec<String> = ["sky.cloud_stack.cover", "sky.cloud_stack.wind_deg", "sky.cloud_stack.march_steps"].map(String::from).to_vec();
        let blocks: [(&str, &[&str]); 7] = [
            ("cirrus", &["base_m", "size_km", "streak_length", "fineness", "hooks", "fall_streaks", "patchiness", "opacity"]),
            ("nimbostratus", &["base_m", "tops_m", "size_km", "darkness", "unevenness", "ragged_base", "scud", "scud_height_m", "rain_curtains", "density"]),
            ("stratus", &["base_m", "size_km", "density", "mottling", "streaks", "ragged_edges"]),
            ("stratocumulus", &["base_m", "tops_m", "size_km", "softness", "shading", "billows", "rolls", "density"]),
            ("cumulus", &["base_m", "tops_m", "size_km", "puffiness", "flat_base", "towers", "clustering", "streets", "lean", "softness", "density"]),
            ("altocumulus", &["base_m", "cell_m", "regularity", "rows", "turrets", "softness"]),
            ("cirrostratus", &["base_m", "size_km", "milkiness", "mottling", "fibres", "halo"]),
        ];
        for (i, (block, fields)) in blocks.iter().enumerate() {
            let layer = format!("sky.cloud_stack.layers[{i}]");
            for common in ["seed", "cover", "wind_deg", "drift_km", "brightness", "sky_light", "lining", "shade_below"] {
                want.push(format!("{layer}.{common}"));
            }
            for field in fields.iter() {
                want.push(format!("{layer}.{block}.{field}"));
            }
        }
        assert_eq!(changed, want);
        let stack = s.sky.cloud_stack.as_ref().unwrap();
        assert_eq!((stack.cover, stack.wind_deg, stack.march_steps), (1.0, Some(280.0), 96));
        assert!(stack.layers.iter().all(|l| l.seed == CLOUD_SEED_MAX && l.cover == Some(1.0) && l.wind_deg == Some(280.0) && l.drift_km == Some(50.0) && l.brightness == Some(2.0)));
        assert_eq!(stack.layers[0].cirrus.as_ref().unwrap().base_m, 18_000.0);
        assert_eq!(stack.layers[1].nimbostratus.as_ref().unwrap().tops_m, 12_200.0, "the tops clear a base at the top of its range by 200 m");
        assert_eq!(stack.layers[2].stratus.as_ref().unwrap().density, 1.0, "the slab's density is its own 0..1");
        assert_eq!(stack.layers[4].cumulus.as_ref().unwrap().tops_m, 12_000.0);
        assert_eq!(stack.layers[5].altocumulus.as_ref().unwrap().cell_m, CLOUD_ALTOCUMULUS_CELL_RANGE.1);
        assert_eq!(stack.layers[6].cirrostratus.as_ref().unwrap().size_km, CLOUD_CIRROSTRATUS_SIZE_RANGE.1);
        assert_eq!(stack.layers[4].cumulus.as_ref().unwrap().density, 4.0);
        assert!(s.clamp().is_empty(), "clamping a stack twice changes nothing");
    }

    #[test]
    fn nan_becomes_the_default_and_infinity_the_bound() {
        let mut p = all_numbers(f32::NAN);
        let changed = p.clamp();
        // Every float field was NaN; the three integer date fields were not touched.
        assert_eq!(changed.len(), 44, "{changed:?}");
        assert_eq!(p.sky, SkyParams::default());
        assert_eq!(p.studio, StudioParams::default());
        assert_eq!((p.intensity_ev, p.rotation_deg), (0.0, 0.0));
        assert_eq!(p.lights[0], LightParams { rgb: Some([1.0; 3]), ..LightParams::default() });
        // Clean params serialise without null, so they load again.
        let json = p.to_json();
        assert!(!json.contains("null"), "{json}");
        assert_eq!(HdriParams::from_json(&json), Ok(p.clone()));

        let mut q = all_numbers(f32::NEG_INFINITY);
        q.clamp();
        assert_eq!(q.intensity_ev, -10.0);
        assert_eq!(q.sky.clouds.altitude_m, 500.0);
        assert_eq!(q.sky.sun_disc.size_deg, 0.1);
        assert_eq!(q.lights[0].width_deg, 0.1);
        assert_eq!(q.studio.top, [0.0; 3]);
        // An infinite angle has no direction: it falls back to the default.
        assert_eq!(q.sky.sun.azimuth_deg, SunParams::default().azimuth_deg);
        assert_eq!(q.rotation_deg, 0.0);

        // The cloud layers, a separate map: a NaN block number is its default, a Some(NaN) row the type's own (None),
        // the stack's NaN Cover its default 1 and its NaN wind the seeded one (None); 106 fields, and it saves clean.
        let mut s = stack_numbers(f32::NAN);
        let changed = s.clamp();
        assert_eq!(changed.len(), 106, "{changed:?}");
        let blank = |genus: CloudGenus| CloudLayerParams { genus: genus.as_str().to_string(), seed: 1, ..CloudLayerParams::default() };
        let want = vec![
            CloudLayerParams { cirrus: Some(CirrusParams::default()), ..blank(CloudGenus::Cirrus) },
            CloudLayerParams { nimbostratus: Some(NimbostratusParams::default()), ..blank(CloudGenus::Nimbostratus) },
            CloudLayerParams { stratus: Some(StratusParams::default()), ..blank(CloudGenus::Stratus) },
            CloudLayerParams { stratocumulus: Some(StratocumulusParams::default()), ..blank(CloudGenus::Stratocumulus) },
            CloudLayerParams { cumulus: Some(CumulusParams::default()), ..blank(CloudGenus::Cumulus) },
            CloudLayerParams { altocumulus: Some(AltocumulusParams::default()), ..blank(CloudGenus::Altocumulus) },
            CloudLayerParams { cirrostratus: Some(CirrostratusParams::default()), ..blank(CloudGenus::Cirrostratus) },
        ];
        assert_eq!(s.sky.cloud_stack, Some(CloudStackParams { layers: want, city_into_deck: Some(true), ..CloudStackParams::default() }));
        let json = s.to_json();
        assert!(!json.contains("null"), "{json}");
        assert_eq!(HdriParams::from_json(&json), Ok(s.clone()));
        let mut q = stack_numbers(f32::NEG_INFINITY);
        q.clamp();
        let stack = q.sky.cloud_stack.as_ref().unwrap();
        assert_eq!((stack.cover, stack.wind_deg), (0.0, None), "an infinite wind has no heading: the seeded one");
        assert_eq!(stack.layers[0].cirrus.as_ref().unwrap().base_m, CLOUD_CIRRUS_BASE_RANGE.0);
        assert_eq!(stack.layers[1].nimbostratus.as_ref().unwrap().tops_m, CLOUD_NIMBOSTRATUS_TOPS_RANGE.0);
        assert_eq!(stack.layers[4].cumulus.as_ref().unwrap().tops_m, CLOUD_CUMULUS_TOPS_RANGE.0);
        assert!(stack.layers.iter().all(|l| l.cover == Some(0.0) && l.drift_km == Some(CLOUD_DRIFT_RANGE.0) && l.wind_deg.is_none()));
    }

    #[test]
    fn clamp_wraps_angles_instead_of_pinning_them() {
        let mut p = HdriParams { rotation_deg: 190.0, ..Default::default() };
        p.sky.sun.azimuth_deg = 370.0;
        p.sky.night.moon_azimuth_deg = -90.0;
        p.lights.push(LightParams { azimuth_deg: -30.0, roll_deg: 200.0, ..LightParams::default() });
        let changed = p.clamp();
        assert_eq!(p.rotation_deg, -170.0);
        assert_eq!(p.sky.sun.azimuth_deg, 10.0);
        assert_eq!(p.sky.night.moon_azimuth_deg, 270.0);
        assert_eq!(p.lights[0].azimuth_deg, 330.0);
        assert_eq!(p.lights[0].roll_deg, -160.0);
        assert_eq!(
            changed,
            ["rotation_deg", "sky.sun.azimuth_deg", "sky.night.moon_azimuth_deg", "lights[0].azimuth_deg", "lights[0].roll_deg"]
        );
        // The ends of the documented ranges stay put.
        let mut edge = HdriParams { rotation_deg: 180.0, ..Default::default() };
        edge.lights.push(LightParams { roll_deg: -180.0, azimuth_deg: 0.0, ..LightParams::default() });
        assert!(edge.clamp().is_empty());
    }

    #[test]
    fn clamp_keeps_the_date_real() {
        let date = |year: i32, month: u32, day: u32| {
            let mut p = HdriParams::default();
            p.sky.sun.year = year;
            p.sky.sun.month = month;
            p.sky.sun.day = day;
            let changed = p.clamp();
            ((p.sky.sun.year, p.sky.sun.month, p.sky.sun.day), changed)
        };
        assert_eq!(date(2026, 6, 31).0, (2026, 6, 30));
        assert_eq!(date(2026, 2, 29).0, (2026, 2, 28));
        assert_eq!(date(2028, 2, 29), ((2028, 2, 29), Vec::<String>::new()));
        assert_eq!(date(2026, 13, 5).0, (2026, 12, 5));
        assert_eq!(date(2026, 0, 0), ((2026, 1, 1), vec!["sky.sun.month".to_string(), "sky.sun.day".to_string()]));
        assert_eq!(date(1500, 6, 21).0, (1900, 6, 21));
    }

    /// The Backdrop choice (2026-11-07) reads Sky as None and a studio by its room, and setting it changes `mode` and
    /// `studio.room` only: None keeps the studio for a switch back, Gradient hands the room back, Room puts back the
    /// room it is given or a default one, and a file's JSON is the same as before for each.
    #[test]
    fn the_backdrop_choice_is_a_view_over_mode_and_room() {
        assert_eq!(BackdropKind::ALL.map(BackdropKind::as_str), ["none", "gradient", "room", "cathedral"]);
        assert_eq!((BackdropKind::from_index(1), BackdropKind::from_index(9)), (BackdropKind::Gradient, BackdropKind::Cathedral));
        let mut p = HdriParams::default();
        assert_eq!(p.backdrop_kind(), BackdropKind::None);
        p.studio.top = [0.5, 0.25, 0.125];
        let mut room = RoomParams::default();
        room.width_m = 20.0;
        p.studio.room = Some(room.clone());
        // Sky keeps its studio: still None, and the room is kept.
        assert_eq!(p.backdrop_kind(), BackdropKind::None);
        let before = p.clone();
        assert_eq!(p.set_backdrop_kind(BackdropKind::Room, None), None);
        assert_eq!((p.mode(), p.backdrop_kind()), (Mode::Studio, BackdropKind::Room));
        assert_eq!(p.studio, before.studio, "the kept room comes back");
        assert_eq!(p.set_backdrop_kind(BackdropKind::Gradient, None), Some(room.clone()), "the room is handed back");
        assert_eq!((p.mode(), p.backdrop_kind(), p.studio.room.is_none()), (Mode::Studio, BackdropKind::Gradient, true));
        assert_eq!(p.studio.top, [0.5, 0.25, 0.125]);
        assert_eq!(p.set_backdrop_kind(BackdropKind::Room, Some(&room)), None);
        assert_eq!(p.studio.room.as_ref().map(|r| r.width_m), Some(20.0), "the last room comes back");
        p.set_backdrop_kind(BackdropKind::Gradient, None);
        p.set_backdrop_kind(BackdropKind::Room, None);
        assert_eq!(p.studio.room, Some(RoomParams::default()), "no last room: a default one");
        assert_eq!(p.set_backdrop_kind(BackdropKind::None, None), None);
        assert_eq!((p.mode(), p.backdrop_kind(), p.studio.room.is_some()), (Mode::Sky, BackdropKind::None, true));
        // Only mode and the room changed: everything else is as it was.
        let mut back = before.clone();
        back.studio.room = p.studio.room.clone();
        assert_eq!(p, back);
    }

    #[test]
    fn unknown_choices_fall_back_and_case_is_forgiven() {
        let mut p = HdriParams { mode: " Studio".to_string(), ..Default::default() };
        p.sky.sun.mode = "sundial".to_string();
        p.lights.push(LightParams { shape: "hexagon".to_string(), blend: "Multiply".to_string(), ..LightParams::default() });
        p.lights.push(LightParams { shape: "DISC".to_string(), ..LightParams::default() });
        // The accessors already read the loose spellings before clamp().
        assert_eq!(p.mode(), Mode::Studio);
        assert_eq!(p.lights[1].shape(), LightShape::Disc);
        let changed = p.clamp();
        assert_eq!((p.mode.as_str(), p.sky.sun.mode.as_str()), ("studio", "time"));
        assert_eq!((p.lights[0].shape.as_str(), p.lights[0].blend.as_str()), ("rect", "multiply"));
        assert_eq!(p.lights[1].shape, "disc");
        assert_eq!(changed, ["mode", "sky.sun.mode", "lights[0].shape", "lights[0].blend", "lights[1].shape"]);
        assert_eq!(p.lights[0].blend(), Blend::Multiply);
        assert_eq!(Mode::Studio.as_str(), MODE_NAMES[1]);
        assert_eq!(SunMode::Manual.as_str(), "manual");
        assert_eq!(LightShape::Ring.as_str(), "ring");
        assert_eq!(Blend::Add.as_str(), BLEND_NAMES[0]);
    }

    #[test]
    fn every_choice_name_round_trips_through_its_accessor() {
        // Each listed name reads back through its typed accessor as a variant whose
        // as_str is that name, and clamp() keeps it as it is. An unknown string reads
        // as the list's first name, and every variant is listed. A name added to a
        // list but not to its accessor (or the other way round) fails here.
        let light = |shape: &str, blend: &str| HdriParams {
            lights: vec![LightParams { shape: shape.to_string(), blend: blend.to_string(), ..LightParams::default() }],
            ..Default::default()
        };
        let mut seen = Vec::new();
        for name in MODE_NAMES {
            let mut p = HdriParams { mode: name.to_string(), ..Default::default() };
            seen.push(p.mode().as_str());
            assert!(p.clamp().is_empty() && p.mode == *name, "mode {name}");
        }
        assert_eq!(seen, MODE_NAMES);
        seen.clear();
        for name in SUN_MODE_NAMES {
            let mut p = HdriParams::default();
            p.sky.sun.mode = name.to_string();
            seen.push(p.sky.sun.mode().as_str());
            assert!(p.clamp().is_empty() && p.sky.sun.mode == *name, "sun mode {name}");
        }
        assert_eq!(seen, SUN_MODE_NAMES);
        seen.clear();
        for name in LIGHT_SHAPE_NAMES {
            let mut p = light(name, BLEND_NAMES[0]);
            seen.push(p.lights[0].shape().as_str());
            assert!(p.clamp().is_empty() && p.lights[0].shape == *name, "shape {name}");
        }
        assert_eq!(seen, LIGHT_SHAPE_NAMES);
        seen.clear();
        for name in BLEND_NAMES {
            let mut p = light(LIGHT_SHAPE_NAMES[0], name);
            seen.push(p.lights[0].blend().as_str());
            assert!(p.clamp().is_empty() && p.lights[0].blend == *name, "blend {name}");
        }
        assert_eq!(seen, BLEND_NAMES);

        let unknown = light("?", "?");
        assert_eq!(HdriParams { mode: "?".to_string(), ..Default::default() }.mode().as_str(), MODE_NAMES[0]);
        let sun = SunParams { mode: "?".to_string(), ..Default::default() };
        assert_eq!(sun.mode().as_str(), SUN_MODE_NAMES[0]);
        assert_eq!(unknown.lights[0].shape().as_str(), LIGHT_SHAPE_NAMES[0]);
        assert_eq!(unknown.lights[0].blend().as_str(), BLEND_NAMES[0]);

        // Every variant has its name listed. The matches stop compiling when a
        // variant is added, until it is added to the arrays beside them too.
        for m in [Mode::Sky, Mode::Studio] {
            match m {
                Mode::Sky | Mode::Studio => assert!(MODE_NAMES.contains(&m.as_str()), "{m:?}"),
            }
        }
        for m in [SunMode::Time, SunMode::Manual] {
            match m {
                SunMode::Time | SunMode::Manual => assert!(SUN_MODE_NAMES.contains(&m.as_str()), "{m:?}"),
            }
        }
        for s in [LightShape::Rect, LightShape::Disc, LightShape::Ring, LightShape::Polygon, LightShape::Stroke, LightShape::Scrim, LightShape::Paint, LightShape::Pattern] {
            match s {
                LightShape::Rect | LightShape::Disc | LightShape::Ring | LightShape::Polygon | LightShape::Stroke | LightShape::Scrim | LightShape::Paint | LightShape::Pattern => {
                    assert!(LIGHT_SHAPE_NAMES.contains(&s.as_str()), "{s:?}")
                }
            }
        }
        for b in [Blend::Add, Blend::Multiply] {
            match b {
                Blend::Add | Blend::Multiply => assert!(BLEND_NAMES.contains(&b.as_str()), "{b:?}"),
            }
        }
    }

    #[test]
    fn lights_are_capped_and_only_the_first_key_survives() {
        let mut p = HdriParams::default();
        for i in 0..(LIGHT_LIMIT + 2) {
            p.lights.push(LightParams { name: format!("L{i}"), key: i == 0 || i == 2, ..LightParams::default() });
        }
        p.lights[1].name = "x".repeat(100);
        let changed = p.clamp();
        assert_eq!(p.lights.len(), LIGHT_LIMIT);
        assert_eq!(p.lights[7].name, "L7", "the list is cut at the end");
        assert!(p.lights[0].key && !p.lights[2].key);
        assert_eq!(p.lights.iter().filter(|l| l.key).count(), 1);
        assert_eq!(p.lights[1].name, "x".repeat(64));
        assert_eq!(changed, ["lights", "lights[1].name", "lights[2].key"]);
    }

    #[test]
    fn json_round_trips_and_tolerates_newer_files() {
        let p = studio_params();
        let json = p.to_json();
        assert!(json.contains('\n'), "preset files are pretty-printed");
        assert_eq!(json.matches("\"rgb\"").count(), 1, "Some(rgb) is written, None is left out");
        assert_eq!(HdriParams::from_json(&json), Ok(p.clone()));
        // A file from a newer build with a field this build does not know still loads.
        let newer = json.replacen('{', "{\"future_field\": {\"x\": [1, 2]},", 1);
        assert_eq!(HdriParams::from_json(&newer), Ok(p.clone()));
        // Loading clamps.
        let mut wild = HdriParams::default();
        wild.sky.clouds.coverage = 5.0;
        assert_eq!(HdriParams::from_json(&wild.to_json()).unwrap().sky.clouds.coverage, 1.0);
        // Missing fields and broken JSON are errors, not silent defaults.
        assert!(HdriParams::from_json("{\"version\": 1}").is_err());
        assert!(HdriParams::from_json("{\"mode\": ").is_err());
    }

    #[test]
    fn merge_changes_only_what_the_patch_names() {
        let base = studio_params();
        let (merged, report) = base
            .merge_json(r#"{"sky": {"clouds": {"coverage": 0.4}}, "studio": {"top": [1, 1, 1]}}"#)
            .unwrap();
        let mut want = base.clone();
        want.sky.clouds.coverage = 0.4;
        want.studio.top = [1.0; 3];
        assert_eq!(merged, want);
        assert!(report.is_empty(), "{report:?}");
        let (same, report) = base.merge_json("{}").unwrap();
        assert_eq!(same, base);
        assert!(report.is_empty(), "{report:?}");
    }

    #[test]
    fn merge_reports_unknown_keys() {
        let base = HdriParams::default();
        let (merged, report) = base
            .merge_json(r#"{"colour": "red", "sky": {"clouds": {"fluffiness": 1, "cirrus": 0.5}}}"#)
            .unwrap();
        assert_eq!(merged.sky.clouds.cirrus, 0.5);
        assert_eq!(report, vec!["ignored: colour", "ignored: sky.clouds.fluffiness"]);
        let mut want = base.clone();
        want.sky.clouds.cirrus = 0.5;
        assert_eq!(merged, want, "unknown keys change nothing");
    }

    #[test]
    fn merge_clamps_and_rounds_integers() {
        let (merged, report) = HdriParams::default()
            .merge_json(r#"{"intensity_ev": 99, "seed": -5, "sky": {"sun": {"month": 3.6, "year": 2030.0}}, "white_balance_k": 50000}"#)
            .unwrap();
        assert_eq!(merged.intensity_ev, 10.0);
        assert_eq!(merged.white_balance_k, Some(KELVIN_RANGE.1));
        assert_eq!(merged.seed, 0);
        assert_eq!(merged.sky.sun.month, 4);
        assert_eq!(merged.sky.sun.year, 2030);
        for path in ["intensity_ev", "seed", "sky.sun.month", "white_balance_k"] {
            assert!(report.iter().any(|r| r == path), "{path} missing from {report:?}");
        }
        assert!(!report.iter().any(|r| r == "sky.sun.year"), "2030.0 is already a whole year: {report:?}");
    }

    #[test]
    fn merge_completes_new_lights_from_the_default() {
        let base = studio_params();
        let (merged, report) = base
            .merge_json(r#"{"lights": [{"shape": "disc", "azimuth_deg": 90, "rgb": [1, 0.5, 0.25]}]}"#)
            .unwrap();
        assert_eq!(
            merged.lights,
            vec![LightParams {
                shape: "disc".to_string(),
                azimuth_deg: 90.0,
                rgb: Some([1.0, 0.5, 0.25]),
                ..LightParams::default()
            }]
        );
        assert!(report.is_empty(), "{report:?}");
        let (cleared, _) = base.merge_json(r#"{"lights": []}"#).unwrap();
        assert!(cleared.lights.is_empty(), "an array replaces the whole list");
        let (unknown, report) = base.merge_json(r#"{"lights": [{"colour": "red"}]}"#).unwrap();
        assert_eq!(unknown.lights, vec![LightParams::default()]);
        assert_eq!(report, vec!["ignored: lights[0].colour"]);
    }

    #[test]
    fn merge_refuses_malformed_patches() {
        let base = HdriParams::default();
        assert!(base.merge_json("[1, 2]").is_err(), "the patch must be an object");
        assert!(base.merge_json("{\"sky\": ").is_err(), "broken JSON");
        let err = base.merge_json(r#"{"sky": {"clouds": {"coverage": "lots"}}}"#).unwrap_err();
        assert!(err.contains("sky.clouds.coverage"), "{err}");
        let err = base.merge_json(r#"{"lights": [3]}"#).unwrap_err();
        assert!(err.contains("lights[0]"), "{err}");
        let err = base.merge_json(r#"{"sky": {"atmosphere": {"ground_color": ["a", "b", "c"]}}}"#).unwrap_err();
        assert!(err.contains("ground_color"), "{err}");
        assert!(base.merge_json(r#"{"intensity_ev": null}"#).is_err(), "null only clears optional fields");
    }

    /// Every list of numbers in `value` (each item of a list of lists too), by path.
    fn number_lists(value: &JsonValue, path: &str, out: &mut Vec<String>) {
        match value {
            JsonValue::Object(fields) => {
                for (key, field) in fields {
                    number_lists(field, &join_path(path, key), out);
                }
            }
            JsonValue::Array(items) if items.first().is_some_and(|item| item.is_number()) => out.push(path.to_string()),
            JsonValue::Array(items) => {
                for (i, item) in items.iter().enumerate() {
                    number_lists(item, &format!("{path}[{i}]"), out);
                }
            }
            _ => {}
        }
    }

    /// The value at `path` ("lights[0].stroke.points[1]") in `tree`.
    fn value_at<'a>(tree: &'a mut JsonValue, path: &str) -> &'a mut JsonValue {
        path.split('.').fold(tree, |node, part| match part.split_once('[') {
            Some((key, index)) => {
                let i: usize = index.trim_end_matches(']').parse().unwrap();
                &mut node.get_mut(key).unwrap().as_array_mut().unwrap()[i]
            }
            None => node.get_mut(part).unwrap(),
        })
    }

    /// M13: a list whose length its type fixes (a colour, a caster's tint,
    /// the barn doors, a point) given another length is refused naming its field, not by the
    /// typed parse's token at a position in an internal string. Every list of
    /// numbers a full map holds is tried one longer and one shorter, so a
    /// fixed-size field added without its length fails here; a list of any
    /// length (a stroke's profile) merges.
    #[test]
    fn a_list_of_the_wrong_length_is_refused_naming_its_field() {
        let mut full = HdriParams::default();
        full.sky.night.aurora = Some(AuroraParams::default());
        full.lights.push(LightParams {
            rgb: Some([0.5, 0.4, 0.3]),
            polygon: Some(PolygonParams { points: vec![[0.0, 1.0], [-1.0, -1.0], [1.0, -1.0]], ..Default::default() }),
            stroke: Some(StrokeParams {
                points: vec![[10.0, 20.0], [40.0, 30.0]],
                profile: vec![1.0, 0.5],
                end_kelvin: Some(3000.0),
                end_rgb: Some([1.0, 0.5, 0.2]),
                ..Default::default()
            }),
            aim: Some(AimParams { barn_doors: [10.0, 0.0, 0.0, 0.0], ..Default::default() }),
            caster: Some(CasterParams { tint: [0.2, 0.3, 0.1], ..CasterParams::default() }),
            ..LightParams::default()
        });
        let tree = json_tree(&full).unwrap();
        let mut lists = Vec::new();
        number_lists(&tree, "", &mut lists);
        lists.sort();
        assert!(lists.len() >= 12, "{lists:?}");
        for path in &lists {
            for longer in [true, false] {
                let mut patch = tree.clone();
                let list = value_at(&mut patch, path).as_array_mut().unwrap();
                if longer {
                    list.push(JsonValue::F64(0.5));
                } else {
                    list.pop();
                }
                match full.merge_json(&patch.serialize_json()) {
                    Ok(_) => assert_eq!(schema_path(path), "lights[].stroke.profile", "{path} took a list of another length"),
                    Err(err) => assert!(err.starts_with(&format!("{path} must be a list of ")), "{path}: {err}"),
                }
            }
        }
        // The fields a model most often gets wrong, on a fresh light too.
        for (patch, says) in [
            (r#"{"lights": [{"aim": {"barn_doors": [90, 0]}}]}"#, "lights[0].aim.barn_doors must be a list of 4 numbers"),
            (r#"{"lights": [{"rgb": [1, 0.5]}]}"#, "lights[0].rgb must be a list of 3 numbers"),
            (r#"{"lights": [{"rgb": "red"}]}"#, "lights[0].rgb must be a list of 3 numbers"),
            (r#"{"lights": [{"polygon": {"points": [[0, 1], [1, -1, 0], [-1, -1]]}}]}"#, "lights[0].polygon.points[1] must be a list of 2 numbers"),
            (r#"{"lights": [{"stroke": {"points": [10, 20, 30, 40]}}]}"#, "lights[0].stroke.points[0] must be a list of 2 numbers"),
            (r#"{"lights": [{"stroke": {"end_rgb": [1, 1]}}]}"#, "lights[0].stroke.end_rgb must be a list of 3 numbers"),
            (r#"{"studio": {"top": [1, 1, 1, 1]}}"#, "studio.top must be a list of 3 numbers"),
        ] {
            let err = HdriParams::default().merge_json(patch).unwrap_err();
            assert_eq!(err, says, "{patch}");
        }
        // A list of the right length, and null on an optional one, still merge.
        let (merged, _) = HdriParams::default().merge_json(r#"{"lights": [{"rgb": [1, 0.5, 0.25], "aim": {"barn_doors": [90, 0, 0, 0]}}]}"#).unwrap();
        assert_eq!(merged.lights[0].rgb, Some([1.0, 0.5, 0.25]));
        assert!(full.merge_json(r#"{"lights": [{"rgb": null}]}"#).is_ok());
    }
}

#[cfg(test)]
mod shape_param_tests {
    use super::*;

    #[test]
    fn the_shaped_light_names_are_choices() {
        assert_eq!(LIGHT_SHAPE_NAMES, &["rect", "disc", "ring", "polygon", "stroke", "scrim", "paint", "pattern"]);
        for (name, shape) in [("polygon", LightShape::Polygon), ("stroke", LightShape::Stroke), ("scrim", LightShape::Scrim), ("paint", LightShape::Paint)] {
            let mut p = HdriParams::default();
            p.lights.push(LightParams { shape: name.to_ascii_uppercase(), ..LightParams::default() });
            assert_eq!(p.lights[0].shape(), shape, "the accessor reads a loose spelling");
            let changed = p.clamp();
            assert_eq!(p.lights[0].shape, name);
            assert_eq!(changed, ["lights[0].shape"], "only the spelling was fixed");
            assert_eq!(shape.as_str(), name);
        }
    }

    #[test]
    fn polygon_params_clamp_and_round_trip() {
        let mut p = HdriParams::default();
        p.lights.push(LightParams {
            shape: "polygon".to_string(),
            polygon: Some(PolygonParams { sides: 1, star: 2.0, points: vec![[f32::NAN, 0.0], [5.0, 0.0], [0.0, 1.0], [-1.0, -1.0]] }),
            ..LightParams::default()
        });
        let changed = p.clamp();
        let poly = p.lights[0].polygon.clone().unwrap();
        assert_eq!(poly.sides, 3);
        assert_eq!(poly.star, 0.95);
        assert_eq!(poly.points, vec![[1.0, 0.0], [0.0, 1.0], [-1.0, -1.0]], "NaN dropped, the rest held in the box");
        assert_eq!(changed, ["lights[0].polygon.sides", "lights[0].polygon.star", "lights[0].polygon.points"]);
        // Fewer than three points make no outline: they go, and the regular polygon shows.
        p.lights[0].polygon = Some(PolygonParams { sides: 5, star: 0.0, points: vec![[0.0, 0.0], [1.0, 1.0]] });
        assert_eq!(p.clamp(), ["lights[0].polygon.points"]);
        assert!(p.lights[0].polygon.as_ref().unwrap().points.is_empty());
        // JSON: pretty and compact both load back, and a missing polygon stays None.
        p.lights[0].polygon = Some(poly.clone());
        assert_eq!(HdriParams::from_json(&p.to_json()).unwrap(), p);
        assert_eq!(PolygonParams::deserialize_json(&poly.serialize_json()).unwrap(), poly);
        let plain = HdriParams { lights: vec![LightParams::default()], ..HdriParams::default() };
        assert!(!plain.to_json().contains("polygon"), "an absent polygon is not written");
        assert_eq!(HdriParams::from_json(&plain.to_json()).unwrap().lights[0].polygon, None);
    }

    #[test]
    fn a_partial_polygon_patch_is_completed_from_the_defaults() {
        let (merged, report) = HdriParams::default()
            .merge_json(r#"{"lights": [{"shape": "polygon", "polygon": {"sides": 5.4, "star": 0.5}}]}"#)
            .unwrap();
        assert_eq!(merged.lights[0].polygon, Some(PolygonParams { sides: 5, star: 0.5, points: Vec::new() }));
        assert_eq!(report, ["lights[0].polygon.sides"], "5.4 was rounded to a whole number of sides");
    }

    #[test]
    fn polygons_and_scrims_stay_under_120_degrees_but_strokes_do_not() {
        let mut p = HdriParams::default();
        for shape in ["polygon", "scrim", "stroke", "rect"] {
            p.lights.push(LightParams { shape: shape.to_string(), width_deg: 150.0, height_deg: 130.0, ..LightParams::default() });
        }
        let changed = p.clamp();
        let span = |i: usize| (p.lights[i].width_deg, p.lights[i].height_deg);
        assert_eq!(span(0), (SHAPED_SPAN_MAX_DEG, SHAPED_SPAN_MAX_DEG), "a polygon lives in its gnomonic box");
        assert_eq!(span(1), (SHAPED_SPAN_MAX_DEG, SHAPED_SPAN_MAX_DEG), "so does a scrim");
        // A stroke may be longer (its points place it), and A3's rect keeps A1's 170.
        assert_eq!(span(2), (150.0, 130.0));
        assert_eq!(span(3), (150.0, 130.0));
        assert_eq!(changed, ["lights[0].width_deg", "lights[0].height_deg", "lights[1].width_deg", "lights[1].height_deg"]);
    }

    #[test]
    fn stroke_params_clamp_and_round_trip() {
        let stroke = StrokeParams {
            points: (0..70).map(|i| [400.0 + i as f32, 100.0]).collect(),
            curviness: 5.0,
            width_deg: 0.0,
            closed: true,
            profile: (0..40).map(|i| if i == 0 { f32::NAN } else { -1.0 }).collect(),
            end_kelvin: Some(500.0),
            end_rgb: Some([2.0, f32::NAN, -1.0]),
        };
        let mut p = HdriParams::default();
        p.lights.push(LightParams { shape: "stroke".to_string(), stroke: Some(stroke), ..LightParams::default() });
        let changed = p.clamp();
        let s = p.lights[0].stroke.clone().unwrap();
        assert_eq!(s.points.len(), 64);
        assert_eq!(s.points[0], [40.0, 90.0], "azimuth wrapped, elevation held");
        assert_eq!((s.curviness, s.width_deg), (2.0, 0.1));
        assert_eq!(s.profile.len(), 32);
        assert_eq!((s.profile[0], s.profile[1]), (1.0, 0.0), "NaN becomes 1, negatives 0");
        assert_eq!(s.end_kelvin, Some(1000.0));
        assert_eq!(s.end_rgb, Some([1.0, 1.0, 0.0]), "each channel into 0..1, NaN to 1");
        assert_eq!(
            changed,
            [
                "lights[0].stroke.points",
                "lights[0].stroke.curviness",
                "lights[0].stroke.width_deg",
                "lights[0].stroke.profile",
                "lights[0].stroke.end_kelvin",
                "lights[0].stroke.end_rgb"
            ]
        );
        assert_eq!(HdriParams::from_json(&p.to_json()).unwrap(), p);
        assert_eq!(StrokeParams::deserialize_json(&s.serialize_json()).unwrap(), s);
        // The default block has no points (the arch over the light is drawn) and
        // no ramp: it writes neither end, and loads back as it was.
        let plain = StrokeParams::default();
        assert!(plain.points.is_empty());
        assert!(!plain.serialize_json().contains("end_"), "{}", plain.serialize_json());
        assert_eq!(StrokeParams::deserialize_json(&plain.serialize_json()).unwrap(), plain);
        let arch = StrokeParams::around(350.0, 85.0, 40.0);
        assert_eq!(arch.points.len(), 3);
        assert!(arch.points.iter().all(|q| (0.0..360.0).contains(&q[0]) && q[1] <= 90.0), "{:?}", arch.points);
        assert_eq!(StrokeParams { points: Vec::new(), ..arch }, plain, "the arch is the default plus its points");
        // A partial patch makes a block without points, so the stroke stays over its light.
        let (merged, _) = HdriParams::default()
            .merge_json(r#"{"lights": [{"shape": "stroke", "stroke": {"width_deg": 5, "end_kelvin": 3000}}]}"#)
            .unwrap();
        let got = merged.lights[0].stroke.clone().unwrap();
        assert_eq!((got.width_deg, got.end_kelvin, got.end_rgb), (5.0, Some(3000.0), None));
        assert!(got.points.is_empty(), "no points were given: the rest is the default block");
    }

    #[test]
    fn scrim_params_clamp_and_round_trip() {
        let mut p = HdriParams::default();
        p.lights.push(LightParams {
            shape: "scrim".to_string(),
            scrim: Some(ScrimParams { source_size: 0.0, frame: f32::NAN }),
            ..LightParams::default()
        });
        let changed = p.clamp();
        assert_eq!(p.lights[0].scrim, Some(ScrimParams { source_size: 0.05, frame: 0.0 }));
        assert_eq!(changed, ["lights[0].scrim.source_size", "lights[0].scrim.frame"]);
        assert_eq!(HdriParams::from_json(&p.to_json()).unwrap(), p);
        let (merged, _) = HdriParams::default()
            .merge_json(r#"{"lights": [{"shape": "scrim", "scrim": {"frame": 0.1}}]}"#)
            .unwrap();
        assert_eq!(merged.lights[0].scrim, Some(ScrimParams { source_size: 0.5, frame: 0.1 }));
    }
}

#[cfg(test)]
mod source_param_tests {
    use super::*;

    #[test]
    fn gel_lists_are_cleaned_and_round_trip() {
        let mut p = HdriParams::default();
        p.lights.push(LightParams {
            gels: Some(vec![" CTO_Half".to_string(), "fog".to_string(), "nd_0.3".to_string(), "red".to_string()]),
            ..LightParams::default()
        });
        assert_eq!(p.clamp(), ["lights[0].gels"]);
        assert_eq!(p.lights[0].gels, Some(vec!["cto_half".to_string(), "nd_0.3".to_string()]));
        assert!(p.clamp().is_empty(), "a clean list stays as it is");
        // An empty list is a bare light and is left alone, so a patch can clear the gels.
        p.lights[0].gels = Some(Vec::new());
        assert!(p.clamp().is_empty());
        p.lights[0].gels = Some(vec!["amber".to_string()]);
        assert_eq!(HdriParams::from_json(&p.to_json()), Ok(p.clone()));
        // A light without gels writes no key, so 1a files and 1b files look alike.
        let plain = HdriParams { lights: vec![LightParams::default()], ..HdriParams::default() };
        assert!(!plain.to_json().contains("gels"));
        assert_eq!(HdriParams::from_json(&plain.to_json()).unwrap().lights[0].gels, None);
    }

    #[test]
    fn a_patch_sets_and_clears_gels() {
        let base = HdriParams::default();
        let (merged, report) = base.merge_json(r#"{"lights": [{"gels": ["ctb_quarter", "Blue", "pink"]}]}"#).unwrap();
        assert_eq!(merged.lights[0].gels, Some(vec!["ctb_quarter".to_string(), "blue".to_string()]));
        assert_eq!(report, ["lights[0].gels"], "the spelling fix and the dropped third gel are reported once");
        let (cleared, report) = merged.merge_json(r#"{"lights": [{"gels": []}]}"#).unwrap();
        assert_eq!(cleared.lights[0].gels, Some(Vec::new()));
        assert!(report.is_empty(), "{report:?}");
        let err = base.merge_json(r#"{"lights": [{"gels": "red"}]}"#).unwrap_err();
        assert!(err.contains("do not fit"), "{err}");
    }

    #[test]
    fn sources_are_known_names_or_nothing() {
        let mut p = HdriParams::default();
        p.lights.push(LightParams { source: Some(" Sodium_Low_Pressure".to_string()), ..LightParams::default() });
        p.lights.push(LightParams { source: Some("candle".to_string()), ..LightParams::default() });
        p.lights.push(LightParams { source: Some("halogen".to_string()), ..LightParams::default() });
        // The parametric LED's knob is held to 0..1; NaN is the default quality.
        p.lights.push(LightParams { source: Some("led".to_string()), source_quality: Some(1.5), ..LightParams::default() });
        p.lights.push(LightParams { source: Some("led".to_string()), source_quality: Some(f32::NAN), ..LightParams::default() });
        assert_eq!(p.clamp(), ["lights[0].source", "lights[1].source", "lights[3].source_quality", "lights[4].source_quality"]);
        assert_eq!(p.lights[0].source.as_deref(), Some("sodium_low_pressure"));
        assert_eq!(p.lights[1].source, None, "an unknown source hands the colour back to the Kelvin");
        assert_eq!(p.lights[2].source.as_deref(), Some("halogen"));
        assert_eq!(p.lights[3].source_quality, Some(1.0));
        assert_eq!(p.lights[4].source_quality, Some(crate::spectrum::LED_QUALITY_DEFAULT));
        assert!(p.clamp().is_empty());
        assert_eq!(HdriParams::from_json(&p.to_json()), Ok(p.clone()));
        let plain = HdriParams { lights: vec![LightParams::default()], ..HdriParams::default() };
        assert!(!plain.to_json().contains("source"));
    }

    #[test]
    fn a_patch_sets_and_clears_the_source() {
        let (merged, report) = HdriParams::default()
            .merge_json(r#"{"lights": [{"source": "led_warm_cri95", "tint": 0.1}]}"#)
            .unwrap();
        assert_eq!(merged.lights[0].source.as_deref(), Some("led_warm_cri95"));
        assert!(report.is_empty(), "{report:?}");
        // A lights array replaces the list, so leaving the key out clears it; so does null.
        let (cleared, _) = merged.merge_json(r#"{"lights": [{"source": null}]}"#).unwrap();
        assert_eq!(cleared.lights[0].source, None);
        let (unknown, report) = merged.merge_json(r#"{"lights": [{"source": "candle"}]}"#).unwrap();
        assert_eq!(unknown.lights[0].source, None);
        assert_eq!(report, ["lights[0].source"]);
        // The parametric LED with its knob.
        let (knob, report) = HdriParams::default()
            .merge_json(r#"{"lights": [{"source": "led", "kelvin": 3000.0, "source_quality": 0.9}]}"#)
            .unwrap();
        assert!(report.is_empty(), "{report:?}");
        assert_eq!((knob.lights[0].source.as_deref(), knob.lights[0].source_quality), (Some("led"), Some(0.9)));
    }

    #[test]
    fn image_blocks_clamp_and_round_trip() {
        let mut p = HdriParams::default();
        p.lights.push(LightParams {
            image: Some(LightImageParams { key: "C:\\pics\\window.png".to_string(), fit: " FILL".to_string(), alpha_as_mask: true, ..LightImageParams::default() }),
            ..LightParams::default()
        });
        assert_eq!(p.lights[0].image.as_ref().unwrap().fit(), ImageFit::Fill, "the accessor reads a loose spelling");
        assert_eq!(p.clamp(), ["lights[0].image.fit"]);
        let image = p.lights[0].image.clone().unwrap();
        assert_eq!((image.key.as_str(), image.fit.as_str(), image.alpha_as_mask), ("C:\\pics\\window.png", "fill", true));
        // A key is a path: backslashes and spaces survive the file format.
        assert_eq!(HdriParams::from_json(&p.to_json()), Ok(p.clone()));
        p.lights[0].image.as_mut().unwrap().fit = "tile".to_string();
        p.lights[0].image.as_mut().unwrap().key = "k".repeat(2000);
        assert_eq!(p.clamp(), ["lights[0].image.key", "lights[0].image.fit"]);
        assert_eq!(p.lights[0].image.as_ref().unwrap().fit, "stretch");
        assert_eq!(p.lights[0].image.as_ref().unwrap().key.len(), 1024);
        assert_eq!(ImageFit::Fit.as_str(), IMAGE_FIT_NAMES[1]);
        let plain = HdriParams { lights: vec![LightParams::default()], ..HdriParams::default() };
        assert!(!plain.to_json().contains("image"));
    }

    /// P1, P2: Penumbra and Mask softness are Options, so a preset saved
    /// before them loads (with neither), and clamp() holds them to
    /// `IMAGE_PENUMBRA_RANGE` and `IMAGE_MASK_SOFTNESS_RANGE` (NaN to 0, the
    /// default) and reports it, as it does every other field.
    #[test]
    fn a_pictures_penumbra_and_mask_softness_are_held_and_old_presets_load() {
        let mut p = HdriParams::default();
        for value in [-0.5, 1.5, f32::NAN, f32::INFINITY, 0.3, 0.0, 1.0] {
            let image = LightImageParams { key: "a.png".to_string(), penumbra: Some(value), mask_softness: Some(value), ..LightImageParams::default() };
            p.lights.push(LightParams { image: Some(image), ..LightParams::default() });
        }
        let held: Vec<String> = (0..4).flat_map(|i| [format!("lights[{i}].image.penumbra"), format!("lights[{i}].image.mask_softness")]).collect();
        assert_eq!(p.clamp(), held);
        let want = [Some(0.0), Some(1.0), Some(0.0), Some(1.0), Some(0.3), Some(0.0), Some(1.0)];
        let penumbras: Vec<Option<f32>> = p.lights.iter().map(|l| l.image.as_ref().unwrap().penumbra).collect();
        let softnesses: Vec<Option<f32>> = p.lights.iter().map(|l| l.image.as_ref().unwrap().mask_softness).collect();
        assert_eq!((penumbras.as_slice(), softnesses.as_slice()), (&want[..], &want[..]));
        assert!(p.clamp().is_empty(), "held values stay");
        assert_eq!((IMAGE_PENUMBRA_RANGE, IMAGE_MASK_SOFTNESS_RANGE), ((0.0, 1.0), (0.0, 1.0)));
        // Saved and loaded with the settings, as the other picture fields are.
        assert_eq!(HdriParams::from_json(&p.to_json()), Ok(p.clone()));
        // A file from before P1: its image blocks have neither field.
        let mut tree = JsonValue::deserialize_json(&p.to_json()).unwrap();
        for light in tree.get_mut("lights").and_then(JsonValue::as_array_mut).unwrap() {
            let Some(JsonValue::Object(image)) = light.get_mut("image") else { panic!("an image block") };
            assert!(image.remove("penumbra").is_some() && image.remove("mask_softness").is_some());
        }
        let old = tree.serialize_json();
        assert!(!old.contains("penumbra") && !old.contains("mask_softness"));
        let mut loaded = HdriParams::from_json(&old).expect("a preset saved before P1 loads");
        assert!(loaded.clamp().is_empty());
        for light in &loaded.lights {
            let image = light.image.as_ref().unwrap();
            assert_eq!((image.penumbra, image.mask_softness, image.penumbra(), image.mask_softness()), (None, None, 0.0, 0.0));
        }
        // A patch names them as it names the other picture fields.
        let (merged, report) = HdriParams::default().merge_json(r#"{"lights": [{"image": {"key": "a.png", "penumbra": 7, "mask_softness": 3}}]}"#).unwrap();
        let image = merged.lights[0].image.as_ref().unwrap();
        assert_eq!((image.penumbra, image.mask_softness), (Some(1.0), Some(1.0)));
        assert_eq!(report, ["lights[0].image.penumbra", "lights[0].image.mask_softness"]);
    }

    /// P2: a preset saved with P1's Soften mask edges tick (`soften_mask`,
    /// a bool, only between P1 and P2) still loads: `from_json` reads
    /// leniently, so the field this build no longer has is skipped and the
    /// picture's cut-out edges load sharp (Mask softness None), the rest of
    /// the block as it was; saved again it is gone. A patch that still names
    /// it is told so ("ignored"), as for any unknown key.
    #[test]
    fn a_preset_saved_with_p1s_soften_mask_still_loads() {
        // A preset as P1 saved it: its picture's block carries the tick.
        let image = LightImageParams { key: "logo.png".to_string(), fit: "fit".to_string(), alpha_as_mask: true, penumbra: Some(0.3), mask_softness: None };
        let saved = HdriParams { lights: vec![LightParams { name: "Logo".to_string(), image: Some(image), ..LightParams::default() }], ..HdriParams::default() };
        let mut tree = JsonValue::deserialize_json(&saved.to_json()).unwrap();
        let Some(JsonValue::Object(block)) = tree.get_mut("lights").and_then(JsonValue::as_array_mut).unwrap()[0].get_mut("image") else { panic!("an image block") };
        block.remove("mask_softness");
        block.insert("soften_mask".to_string(), JsonValue::Bool(true));
        let p1 = tree.serialize_json();
        assert!(p1.contains(r#""soften_mask":true"#) && !p1.contains("mask_softness\""), "{p1}");
        let loaded = HdriParams::from_json(&p1).expect("a P1 preset with soften_mask loads");
        let image = loaded.lights[0].image.as_ref().expect("its picture");
        assert_eq!((image.key.as_str(), image.fit.as_str(), image.alpha_as_mask, image.penumbra), ("logo.png", "fit", true, Some(0.3)));
        assert_eq!((image.mask_softness, image.mask_softness()), (None, 0.0));
        assert_eq!(loaded.lights[0].name, "Logo");
        assert!(!loaded.to_json().contains("soften_mask"), "never written back");
        let (merged, report) = HdriParams::default().merge_json(r#"{"lights": [{"image": {"key": "a.png", "soften_mask": true}}]}"#).unwrap();
        assert_eq!(merged.lights[0].image.as_ref().unwrap().mask_softness, None);
        assert_eq!(report, ["ignored: lights[0].image.soften_mask"]);
    }

    #[test]
    fn a_partial_image_patch_is_completed_from_the_defaults() {
        let (merged, report) = HdriParams::default()
            .merge_json(r#"{"lights": [{"image": {"key": "a.png"}}]}"#)
            .unwrap();
        assert_eq!(merged.lights[0].image, Some(LightImageParams { key: "a.png".to_string(), ..LightImageParams::default() }));
        assert!(report.is_empty(), "{report:?}");
        let (merged, report) = merged.merge_json(r#"{"lights": [{"image": {"key": "a.png", "fit": "fit", "zoom": 2}}]}"#).unwrap();
        assert_eq!(merged.lights[0].image.as_ref().unwrap().fit(), ImageFit::Fit);
        assert_eq!(report, ["ignored: lights[0].image.zoom"]);
    }

    /// A file saved before window styles (a real window with only its first
    /// fields) loads as it was and is written back byte for byte, its window
    /// still plain (drawn as before); the new fields are held by clamp() and
    /// saved and loaded like the others.
    #[test]
    fn a_window_saved_before_styles_loads_byte_for_byte() {
        let old = RoomWindow { wall: "east".to_string(), along_m: 1.5, sill_m: 0.7, width_m: 2.0, height_m: 1.5, panes_x: 4, panes_y: 2, frame_m: 0.06, depth_m: Some(0.3), glass: Some(0.8), ..RoomWindow::default() };
        let saved = HdriParams { mode: "studio".to_string(), studio: StudioParams { room: Some(RoomParams { windows: Some(vec![old]), ..RoomParams::default() }), ..StudioParams::default() }, ..HdriParams::default() };
        let text = saved.to_json();
        let window_text = saved.studio.room.as_ref().unwrap().real_windows()[0].serialize_json();
        for key in ["style", "top", "rise_m", "lower_panes", "surround", "sill_out_m", "lintel_out_m", "door", "leaves", "leaf", "transom_m", "seed", "frame_color", "surround_color", "door_color"] {
            assert!(!window_text.contains(&format!("\"{key}")), "{key} is not written for an old window: {window_text}");
        }
        let mut loaded = HdriParams::from_json(&text).unwrap();
        assert!(loaded.clamp().is_empty());
        assert_eq!(loaded.to_json(), text, "written back byte for byte");
        let window = &loaded.studio.room.as_ref().unwrap().real_windows()[0];
        assert!(window.is_plain() && window.style() == WindowStyle::Grid && window.surround() == WindowSurround::None);
        // the new fields: out of range held, a name read loosely, kept through a save
        let mut styled = HdriParams::default();
        let wild = RoomWindow {
            style: Some(" SASH ".to_string()),
            top: Some("dome".to_string()),
            rise_m: Some(40.0),
            lower_panes_x: Some(0),
            leaves: Some(5),
            transom_m: Some(-1.0),
            sill_out_m: Some(2.0),
            frame_color: Some([2.0, -1.0, 0.5]),
            ..RoomWindow::default()
        };
        styled.studio.room = Some(RoomParams { windows: Some(vec![wild]), ..RoomParams::default() });
        let fixed = styled.clamp();
        let w = &styled.studio.room.as_ref().unwrap().real_windows()[0];
        assert_eq!((w.style.as_deref(), w.top.as_deref(), w.rise_m, w.lower_panes_x, w.leaves, w.transom_m, w.sill_out_m, w.frame_color), (Some("sash"), Some("flat"), Some(10.0), Some(1), Some(2), Some(0.0), Some(0.5), Some([1.0, 0.0, 0.5])));
        assert_eq!(fixed.len(), 8, "{fixed:?}");
        assert_eq!(HdriParams::from_json(&styled.to_json()).unwrap(), styled);
    }

    /// One seed's kit picks one building's set: two windows of one size match
    /// in everything but their place, and its door shares their paint.
    #[test]
    fn a_kit_picks_one_set_per_seed() {
        for kit in [WindowKit::Victorian, WindowKit::Factory, WindowKit::Modern] {
            let at = |along_m: f32| RoomWindow { along_m, width_m: 1.4, height_m: 2.2, ..RoomWindow::default() }.with_kit(kit, 5, false);
            let (a, b) = (at(-2.0), at(2.0));
            assert_eq!(RoomWindow { along_m: 0.0, ..a.clone() }, RoomWindow { along_m: 0.0, ..b }, "{kit:?}");
            assert!(!a.is_plain() && a.clamped() == a, "{kit:?}");
            let door = RoomWindow { width_m: 1.0, height_m: 2.4, ..RoomWindow::default() }.with_kit(kit, 5, true);
            assert!(door.is_door() && door.sill_m == 0.0 && door.frame_color == a.frame_color, "{kit:?}");
        }
        assert_eq!(RoomWindow::default().with_kit(WindowKit::Victorian, 1, false).style(), WindowStyle::Sash);
        assert_eq!(RoomWindow::default().with_kit(WindowKit::Factory, 1, false).style(), WindowStyle::Steel);
        assert_eq!(WindowKit::named("Factory"), Some(WindowKit::Factory));
    }
}

#[cfg(test)]
mod fx_param_tests {
    use super::*;

    #[test]
    fn clamp_fixes_gobo_fields() {
        let mut p = HdriParams::default();
        p.lights.push(LightParams {
            gobo: Some(GoboParams { kind: "portal".to_string(), panes_x: 99, bar: f32::NAN, tilt_deg: 400.0, slat_width: 3.0, ..GoboParams::default() }),
            ..LightParams::default()
        });
        let changed = p.clamp();
        let g = p.lights[0].gobo.as_ref().expect("the gobo stays");
        assert_eq!(g.kind, "window", "an unknown kind falls back to the first");
        assert_eq!(g.panes_x, 16);
        assert_eq!(g.bar, GoboParams::default().bar, "NaN becomes the default");
        assert_eq!(g.tilt_deg, 90.0);
        assert_eq!(g.slat_width, 1.5);
        assert_eq!(
            changed,
            ["lights[0].gobo.kind", "lights[0].gobo.panes_x", "lights[0].gobo.bar", "lights[0].gobo.tilt_deg", "lights[0].gobo.slat_width"]
        );
        // The typed accessor reads a loose spelling before clamp() fixes it.
        let loose = GoboParams { kind: " Blinds".to_string(), ..GoboParams::default() };
        assert_eq!(loose.kind(), GoboKind::Blinds);
        for (name, kind) in GOBO_KIND_NAMES.iter().zip([GoboKind::Window, GoboKind::Blinds, GoboKind::Leaves, GoboKind::Fern, GoboKind::Grid, GoboKind::Image]) {
            assert_eq!(GoboParams { kind: name.to_string(), ..GoboParams::default() }.kind(), kind);
            assert_eq!(kind.as_str(), *name);
        }
    }

    #[test]
    fn a_partial_gobo_patch_is_completed_from_the_defaults() {
        let patch = r#"{"lights": [{"name": "Window", "gobo": {"kind": "blinds", "slats": 20.4}}]}"#;
        let (merged, report) = HdriParams::default().merge_json(patch).expect("the patch merges");
        let g = merged.lights[0].gobo.as_ref().expect("a gobo");
        assert_eq!(g.kind, "blinds");
        assert_eq!(g.slats, 20);
        assert_eq!(g.panes_x, GoboParams::default().panes_x, "a field left out takes its default");
        assert_eq!(report, ["lights[0].gobo.slats"], "20.4 was rounded to a whole number of slats");
        // null takes the gobo away again.
        let (cleared, _) = merged.merge_json(r#"{"lights": [{"gobo": null}]}"#).expect("null merges");
        assert_eq!(cleared.lights[0].gobo, None);
    }

    #[test]
    fn a_gobo_round_trips_through_json() {
        let mut p = HdriParams::default();
        p.lights.push(LightParams {
            gobo: Some(GoboParams { kind: "blinds".to_string(), slats: 20, vertical: true, fill_sky: true, ..GoboParams::default() }),
            ..LightParams::default()
        });
        assert_eq!(HdriParams::from_json(&p.to_json()).expect("loads"), p);
        let plain = HdriParams { lights: vec![LightParams::default()], ..HdriParams::default() };
        assert!(!plain.to_json().contains("gobo"), "an absent gobo is not written");
        assert_eq!(HdriParams::from_json(&plain.to_json()).expect("loads").lights[0].gobo, None);
    }

    #[test]
    fn a_gobo_picture_name_is_kept_as_long_as_a_light_pictures_key() {
        // Both are keys of the same ImageSet (a path as text): a name cut
        // shorter than the key the picture was loaded under is no gobo.
        let mut p = HdriParams::default();
        let long = format!("C:\\{}\\mask.png", "d".repeat(990));
        p.lights.push(LightParams { gobo: Some(GoboParams { kind: "image".to_string(), image: long.clone(), ..GoboParams::default() }), ..LightParams::default() });
        assert!(p.clamp().is_empty());
        assert_eq!(p.lights[0].gobo.as_ref().unwrap().image, long);
        p.lights[0].gobo.as_mut().unwrap().image = "k".repeat(2000);
        assert_eq!(p.clamp(), ["lights[0].gobo.image"]);
        assert_eq!(p.lights[0].gobo.as_ref().unwrap().image.len(), IMAGE_KEY_LIMIT);
    }

    #[test]
    fn clamp_fixes_aim_fields() {
        let mut p = HdriParams::default();
        p.lights.push(LightParams {
            aim: Some(AimParams { yaw_deg: 200.0, grid: -1.0, barn_doors: [0.0, 120.0, f32::NAN, 45.0], ..AimParams::default() }),
            ..LightParams::default()
        });
        let changed = p.clamp();
        let a = p.lights[0].aim.clone().expect("the aim stays");
        assert_eq!((a.yaw_deg, a.grid, a.barn_doors), (90.0, 0.0, [0.0, 90.0, 0.0, 45.0]));
        assert_eq!(changed, ["lights[0].aim.yaw_deg", "lights[0].aim.grid", "lights[0].aim.barn_doors[1]", "lights[0].aim.barn_doors[2]"]);
        assert!(!a.is_neutral());
        assert!(AimParams::default().is_neutral());
    }

    #[test]
    fn a_partial_aim_patch_is_completed_and_round_trips() {
        let (merged, report) = HdriParams::default().merge_json(r#"{"lights": [{"aim": {"grid": 0.5, "barn_doors": [90, 0, 0, 0]}}]}"#).expect("merges");
        assert_eq!(merged.lights[0].aim, Some(AimParams { grid: 0.5, barn_doors: [90.0, 0.0, 0.0, 0.0], ..AimParams::default() }));
        assert!(report.is_empty(), "{report:?}");
        assert_eq!(HdriParams::from_json(&merged.to_json()).expect("loads"), merged);
        // Four doors, no fewer: a short list does not fit.
        assert!(HdriParams::default().merge_json(r#"{"lights": [{"aim": {"barn_doors": [90, 0]}}]}"#).is_err());
    }

    #[test]
    fn imperfection_params_clamp_merge_and_round_trip() {
        let mut p = HdriParams::default();
        p.lights.push(LightParams {
            imperfections: Some(ImperfectionParams { wrinkle: 3.0, dust: f32::NAN, weave: -1.0, seed: 4 }),
            ..LightParams::default()
        });
        let changed = p.clamp();
        let im = p.lights[0].imperfections.clone().expect("it stays");
        assert_eq!((im.wrinkle, im.dust, im.weave, im.seed), (1.0, 0.0, 0.0, 4));
        assert_eq!(changed, ["lights[0].imperfections.wrinkle", "lights[0].imperfections.dust", "lights[0].imperfections.weave"]);
        assert!(!im.is_clear() && ImperfectionParams::default().is_clear());
        let (merged, report) = HdriParams::default().merge_json(r#"{"lights": [{"imperfections": {"dust": 0.3, "seed": 8.2}}]}"#).expect("merges");
        assert_eq!(merged.lights[0].imperfections, Some(ImperfectionParams { dust: 0.3, seed: 8, ..ImperfectionParams::default() }));
        assert_eq!(report, ["lights[0].imperfections.seed"], "8.2 was rounded");
        assert_eq!(HdriParams::from_json(&merged.to_json()).expect("loads"), merged);
    }
}

/// Redesign §5 (plan R1): an entry of `HdriParams::lights` is a light or a
/// shadow caster (`kind`), and a caster carries its own block (`caster`).
#[cfg(test)]
mod layer_param_tests {
    use super::*;

    /// A default light with this `kind`.
    fn with_kind(kind: Option<&str>) -> LightParams {
        LightParams { kind: kind.map(str::to_string), ..LightParams::default() }
    }

    /// The entry as clamp() leaves it, alone in a map, and what clamp() reported.
    fn clamp_one(light: LightParams) -> (LightParams, Vec<String>) {
        let mut p = HdriParams { lights: vec![light], ..HdriParams::default() };
        let changed = p.clamp();
        (p.lights.remove(0), changed)
    }

    /// A studio map whose one light has every optional block older than R1,
    /// held by clamp(): what a preset saved before R1 may hold.
    fn every_older_block() -> HdriParams {
        let mut p = HdriParams { mode: "studio".to_string(), ..HdriParams::default() };
        p.lights.push(LightParams {
            key: true,
            rgb: Some([0.9, 0.8, 0.7]),
            polygon: Some(PolygonParams::default()),
            stroke: Some(StrokeParams { points: vec![[10.0, 20.0], [40.0, 30.0]], ..StrokeParams::default() }),
            scrim: Some(ScrimParams::default()),
            gels: Some(Vec::new()),
            source: Some("led".to_string()),
            source_quality: Some(0.5),
            image: Some(LightImageParams { key: "a.png".to_string(), penumbra: Some(0.2), mask_softness: Some(0.4), ..LightImageParams::default() }),
            gobo: Some(GoboParams { kind: "leaves".to_string(), ..GoboParams::default() }),
            aim: Some(AimParams::default()),
            imperfections: Some(ImperfectionParams::default()),
            ..LightParams::default()
        });
        p.clamp();
        p
    }

    #[test]
    fn a_layer_kind_reads_loose_spellings_and_falls_back_to_light() {
        assert_eq!(LIGHT_KIND_NAMES, &["light", "caster", "lightning"]);
        for (kind, want) in [
            (None, LightKind::Light),
            (Some("light"), LightKind::Light),
            (Some("caster"), LightKind::Caster),
            (Some(" Caster "), LightKind::Caster),
            (Some("CASTER"), LightKind::Caster),
            (Some("lightning"), LightKind::Lightning),
            (Some(" Lightning"), LightKind::Lightning),
            (Some(""), LightKind::Light),
            (Some("shadow"), LightKind::Light),
        ] {
            let light = with_kind(kind);
            assert_eq!(light.kind(), want, "{kind:?}");
            assert_eq!(light.is_caster(), want == LightKind::Caster, "{kind:?}");
        }
        // Each listed name reads back as the variant spelled that way, and
        // clamp() keeps it as it is.
        let mut seen = Vec::new();
        for name in LIGHT_KIND_NAMES {
            let (held, changed) = clamp_one(with_kind(Some(*name)));
            seen.push(held.kind().as_str());
            assert!(changed.is_empty(), "kind {name}: {changed:?}");
            assert_eq!(held.kind.as_deref(), Some(*name));
        }
        assert_eq!(seen, LIGHT_KIND_NAMES);
        // A loose spelling is fixed once, and reported.
        let (held, changed) = clamp_one(with_kind(Some(" Caster")));
        assert_eq!(changed, ["lights[0].kind"]);
        assert_eq!(held.kind.as_deref(), Some("caster"));
        // Every variant has its name listed: the match stops compiling when a
        // variant is added, until it is listed too.
        for k in [LightKind::Light, LightKind::Caster, LightKind::Lightning] {
            match k {
                LightKind::Light | LightKind::Caster | LightKind::Lightning => assert!(LIGHT_KIND_NAMES.contains(&k.as_str()), "{k:?}"),
            }
        }
    }

    #[test]
    fn clamp_holds_every_caster_field_and_reports_it() {
        assert_eq!(CASTER_STRENGTH_RANGE, (0.0, 1.0));
        assert_eq!(CASTER_SOFTNESS_RANGE, (0.0, 1.0));
        assert_eq!(CASTER_BLOOM_THRESHOLD_EV_RANGE, (-10.0, 20.0));
        assert_eq!(CASTER_BLOOM_STRENGTH_RANGE, (0.0, 1.0));
        assert_eq!(CASTER_BLOOM_LENGTH_RANGE, (0.0, 45.0));
        assert_eq!(
            CasterParams::default(),
            CasterParams { strength: 1.0, tint: [0.0; 3], softness: 0.0, bloom_threshold_ev: 10.0, bloom_strength: 0.0, bloom_length_deg: 5.0 }
        );
        let all = [
            "lights[0].caster.strength",
            "lights[0].caster.tint",
            "lights[0].caster.softness",
            "lights[0].caster.bloom_threshold_ev",
            "lights[0].caster.bloom_strength",
            "lights[0].caster.bloom_length_deg",
        ];
        let held = |block: CasterParams| {
            let (light, changed) = clamp_one(LightParams { caster: Some(block), ..LightParams::new_caster() });
            (light.caster.expect("the block stays"), changed)
        };
        // Above every range: each field to its top, reported in field order.
        let (high, changed) = held(CasterParams { strength: 2.0, tint: [2.0, 0.5, 1.5], softness: 1.5, bloom_threshold_ev: 50.0, bloom_strength: 3.0, bloom_length_deg: 90.0 });
        assert_eq!(high, CasterParams { strength: 1.0, tint: [1.0, 0.5, 1.0], softness: 1.0, bloom_threshold_ev: 20.0, bloom_strength: 1.0, bloom_length_deg: 45.0 });
        assert_eq!(changed, all);
        // Below: each field to its bottom.
        let (low, changed) = held(CasterParams { strength: -1.0, tint: [-1.0, 0.5, -0.2], softness: -0.5, bloom_threshold_ev: -50.0, bloom_strength: -1.0, bloom_length_deg: -5.0 });
        assert_eq!(low, CasterParams { strength: 0.0, tint: [0.0, 0.5, 0.0], softness: 0.0, bloom_threshold_ev: -10.0, bloom_strength: 0.0, bloom_length_deg: 0.0 });
        assert_eq!(changed, all);
        // NaN: each field to its default (a tint channel to black).
        let nan = f32::NAN;
        let (fallback, changed) = held(CasterParams { strength: nan, tint: [nan, 0.5, nan], softness: nan, bloom_threshold_ev: nan, bloom_strength: nan, bloom_length_deg: nan });
        assert_eq!(fallback, CasterParams { tint: [0.0, 0.5, 0.0], ..CasterParams::default() });
        assert_eq!(changed, all);
        // Infinities: the nearest bound.
        let (inf, changed) = held(CasterParams {
            strength: f32::INFINITY,
            tint: [f32::INFINITY; 3],
            softness: f32::NEG_INFINITY,
            bloom_threshold_ev: f32::INFINITY,
            bloom_strength: f32::NEG_INFINITY,
            bloom_length_deg: f32::INFINITY,
        });
        assert_eq!(inf, CasterParams { strength: 1.0, tint: [1.0; 3], softness: 0.0, bloom_threshold_ev: 20.0, bloom_strength: 0.0, bloom_length_deg: 45.0 });
        assert_eq!(changed, all);
        // The ends of each range stay put, and clamped() holds what clamp() holds.
        for block in [high, low] {
            assert_eq!(held(block.clone()), (block.clone(), Vec::<String>::new()));
            assert_eq!(block.clamped(), block);
        }
        let wild = CasterParams { strength: 2.0, bloom_length_deg: nan, ..CasterParams::default() };
        assert_eq!(wild.clamped(), CasterParams { strength: 1.0, ..CasterParams::default() });
    }

    #[test]
    fn an_unknown_kind_is_a_light_and_is_reported() {
        let raw = LightParams { kind: Some("flag".to_string()), shape: "disc".to_string(), key: true, width_deg: 150.0, ..LightParams::default() };
        assert_eq!(raw.kind(), LightKind::Light, "read as a light before clamp()");
        let (held, changed) = clamp_one(raw);
        assert_eq!(changed, ["lights[0].kind"]);
        assert_eq!(held.kind.as_deref(), Some("light"), "it falls back to the first name");
        assert_eq!((held.shape.as_str(), held.key, held.width_deg), ("disc", true, 150.0), "and keeps what a light keeps");
        // A patch that names a kind of its own makes a light too, and says so.
        let (merged, report) = HdriParams::default().merge_json(r#"{"lights": [{"kind": "tree"}]}"#).expect("the patch merges");
        assert_eq!(merged.lights[0].kind.as_deref(), Some("light"));
        assert_eq!(report, ["lights[0].kind"]);
    }

    #[test]
    fn a_caster_is_always_a_rect_and_never_the_key() {
        // Every other shape becomes a rect, reported once (a loose or an
        // unknown spelling too): a caster's pattern lies in its rectangle.
        for shape in ["disc", "ring", "polygon", "stroke", "scrim", " Disc", "hexagon"] {
            let (held, changed) = clamp_one(LightParams { shape: shape.to_string(), ..LightParams::new_caster() });
            assert_eq!(changed, ["lights[0].shape"], "{shape:?}");
            assert_eq!((held.shape.as_str(), held.shape()), ("rect", LightShape::Rect), "{shape:?}");
        }
        // A caster claimed as the key is not (it adds no light), and a light
        // listed after it keeps the key: the caster never took the one slot.
        let mut p = HdriParams::default();
        p.lights.push(LightParams { key: true, ..LightParams::new_caster() });
        p.lights.push(LightParams { name: "Key".to_string(), key: true, ..LightParams::default() });
        assert_eq!(p.clamp(), ["lights[0].key"]);
        assert!(!p.lights[0].key && p.lights[1].key, "a caster never is the key");
        // clamped() holds both rules, as every reader takes a light through it.
        let held = LightParams { shape: "ring".to_string(), key: true, ..LightParams::new_caster() }.clamped();
        assert_eq!((held.shape.as_str(), held.key), ("rect", false));
        // A light keeps its shape and its key.
        let light = LightParams { shape: "ring".to_string(), key: true, ..LightParams::default() };
        assert_eq!(light.clamped(), light);
    }

    #[test]
    fn a_caster_spans_at_most_120_degrees() {
        let mut p = HdriParams::default();
        p.lights.push(LightParams { width_deg: 150.0, height_deg: 130.0, ..LightParams::new_caster() });
        p.lights.push(LightParams { width_deg: 150.0, height_deg: 130.0, ..LightParams::default() });
        assert_eq!(p.clamp(), ["lights[0].width_deg", "lights[0].height_deg"]);
        assert_eq!((p.lights[0].width_deg, p.lights[0].height_deg), (SHAPED_SPAN_MAX_DEG, SHAPED_SPAN_MAX_DEG), "a caster lives in its gnomonic box");
        assert_eq!((p.lights[1].width_deg, p.lights[1].height_deg), (150.0, 130.0), "a rect light keeps A1's 170");
        // max_span_deg() says what clamp() keeps, for every shape and for a caster.
        for (shape, light_span) in [("rect", 170.0), ("disc", 170.0), ("ring", 170.0), ("polygon", 120.0), ("stroke", 170.0), ("scrim", 120.0)] {
            let light = LightParams { shape: shape.to_string(), ..LightParams::default() };
            let caster = LightParams { shape: shape.to_string(), ..LightParams::new_caster() };
            assert_eq!(light.max_span_deg(), light_span, "a {shape} light");
            assert_eq!(caster.max_span_deg(), SHAPED_SPAN_MAX_DEG, "a caster that says {shape}");
            for l in [light, caster] {
                let wide = LightParams { width_deg: 1000.0, height_deg: 1000.0, ..l.clone() }.clamped();
                assert_eq!((wide.width_deg, wide.height_deg), (l.max_span_deg(), l.max_span_deg()), "{shape}, caster {}", l.is_caster());
            }
        }
    }

    #[test]
    fn a_light_keeps_a_caster_block_it_does_not_read() {
        let block = CasterParams { strength: 3.0, softness: 0.4, ..CasterParams::default() };
        let raw = LightParams { shape: "disc".to_string(), key: true, width_deg: 150.0, caster: Some(block), ..LightParams::default() };
        assert_eq!(raw.kind(), LightKind::Light);
        assert_eq!(raw.caster_params().strength, 1.0, "the accessor reads the block as clamp() holds it");
        assert_eq!(raw.caster.as_ref().unwrap().strength, 3.0, "and leaves the block itself as it is");
        let mut p = HdriParams { lights: vec![raw], ..HdriParams::default() };
        assert_eq!(p.clamp(), ["lights[0].caster.strength"], "held, whatever the kind");
        let held = &p.lights[0];
        assert_eq!(held.caster, Some(CasterParams { strength: 1.0, softness: 0.4, ..CasterParams::default() }));
        assert_eq!((held.shape.as_str(), held.key, held.width_deg), ("disc", true, 150.0), "a light keeps its shape, its key and its span");
        assert!(!held.is_caster());
        assert_eq!(HdriParams::from_json(&p.to_json()), Ok(p.clone()), "and saves the block");
        // With no block, the accessor gives the defaults.
        assert_eq!(LightParams::default().caster_params(), CasterParams::default());
    }

    /// Redesign §5: `kind` and `caster` are Options after every older field,
    /// so a preset saved before them (no such keys) loads as lights with no
    /// caster block, and one saved now is written as before: a light with
    /// neither writes neither key (the derive writes struct order and leaves
    /// a None out; Step 1's probe compares the text itself byte for byte).
    #[test]
    fn old_presets_load_unchanged() {
        use super::super::presets::{preset, PRESET_NAMES};
        let mut sets: Vec<(String, HdriParams)> = PRESET_NAMES.iter().map(|n| (n.to_string(), preset(n).unwrap())).collect();
        sets.push(("every older block".to_string(), every_older_block()));
        for (name, p) in &sets {
            // Saved now: no light writes `kind` or `caster`.
            let tree = JsonValue::deserialize_json(&p.to_json()).unwrap();
            for (i, light) in tree.get("lights").and_then(JsonValue::as_array).unwrap().iter().enumerate() {
                let fields = light.as_object().unwrap_or_else(|| panic!("{name}: lights[{i}] is an object"));
                assert!(!fields.contains_key("kind") && !fields.contains_key("caster"), "{name}: lights[{i}] writes {:?}", sorted_keys(fields));
            }
            // A file from before R1: the same settings with both keys taken
            // out of every light (written here first, then removed).
            let mut marked = p.clone();
            for light in &mut marked.lights {
                light.kind = Some("light".to_string());
                light.caster = Some(CasterParams::default());
            }
            let mut tree = JsonValue::deserialize_json(&marked.to_json()).unwrap();
            for light in tree.get_mut("lights").and_then(JsonValue::as_array_mut).unwrap() {
                let fields = light.as_object_mut().unwrap();
                assert!(fields.remove("kind").is_some() && fields.remove("caster").is_some(), "{name}");
            }
            let old = tree.serialize_json();
            assert!(!old.contains("\"caster\""), "{name}");
            let loaded = HdriParams::from_json(&old).unwrap_or_else(|e| panic!("{name}: a preset saved before R1 loads: {e}"));
            assert_eq!(&loaded, p, "{name}");
            assert!(loaded.lights.iter().all(|l| l.kind.is_none() && l.caster.is_none() && l.kind() == LightKind::Light), "{name}");
            assert_eq!(loaded.to_json(), p.to_json(), "{name}: saved again as it was");
            // The skyline is an Option after every older field: a preset without it
            // loads without one, and one saved now writes no such key. City at dusk and City at night bring one, the Hangars (the
            // tree line and the low town past their door), the roofs over its city, the offices (its city through their
            // windows), Runway (its tree line and hills; at night with a low town), Thunderstorm (its low town) and the Summit with ruin (its far ranges).
            assert_eq!(
                p.skyline.is_some(),
                matches!(name.as_str(), "City at dusk" | "City at night" | "Rooftop at dusk" | "Rooftop" | "Rooftop in the clouds" | "Rooftop car park at dusk" | "Thunderstorm" | "Cubicle office" | "Server room" | "Server room at night" | "Summit with ruin")
                    || name.starts_with("Hangar")
                    || name.starts_with("Runway"),
                "{name}"
            );
            assert_eq!(loaded.skyline, p.skyline, "{name}");
            assert_eq!(old.contains("\"skyline\""), p.skyline.is_some(), "{name}");
            assert_eq!(p.to_json().contains("\"skyline\""), p.skyline.is_some(), "{name}");
            // The camera's white balance is an Option after every older field: Hangar at night alone is balanced (at its
            // high-bays), and no other preset writes the key.
            assert_eq!(p.white_balance_k.is_some(), name == "Hangar at night", "{name}");
            assert_eq!(loaded.white_balance_k, p.white_balance_k, "{name}");
            assert_eq!(p.to_json().contains("\"white_balance_k\""), p.white_balance_k.is_some(), "{name}");
            // Plan hdri-7: the night's blocks are Options after every older field: none loads, none is written.
            // The Milky Way preset alone brings the band and the nebulas, Northern lights alone the aurora.
            let night = &p.sky.night;
            assert_eq!((night.milky_way.is_some(), night.nebulas.is_some(), night.aurora.is_some()), (name == "Milky Way", name == "Milky Way", name == "Northern lights"), "{name}");
            for (key, there) in [("\"milky_way\"", night.milky_way.is_some()), ("\"nebulas\"", night.nebulas.is_some()), ("\"aurora\"", night.aurora.is_some())] {
                assert_eq!((old.contains(key), p.to_json().contains(key)), (there, there), "{name}: {key}");
            }
            // Plan hdri-space: the bodies, open space and the star grain are Options after every older field: none
            // loads, none is written. The space presets alone bring them, the space nebula with them.
            let space = name == "Ringed giant over a moon" || name == "Inside a nebula" || name == "Red dwarf" || name == "Black hole";
            let blocks = [
                ("\"bodies\"", p.sky.bodies.is_some()),
                ("\"open_space\"", p.sky.open_space.is_some()),
                ("\"star_grain\"", night.star_grain.is_some()),
                ("\"space_nebula\"", night.space_nebula.is_some()),
            ];
            for (key, there) in blocks {
                assert_eq!(there, space, "{name}: {key}");
                assert_eq!((old.contains(key), p.to_json().contains(key)), (there, there), "{name}: {key}");
            }
        }
        // A skyline block round-trips, its settings included.
        let mut p = every_older_block();
        p.mode = "sky".to_string();
        let settings: HashMap<String, f64> = [("ct_d".to_string(), 0.6), ("lt_n".to_string(), 3.0)].into_iter().collect();
        p.skyline = Some(SkylineParams { on: true, seed: 42, turn_deg: -35.5, lights_by_day: 0.25, settings });
        assert!(p.clone().clamp().is_empty());
        assert_eq!(HdriParams::from_json(&p.to_json()), Ok(p.clone()), "presets save the skyline");
        assert_eq!(HdriParams::deserialize_json(&p.serialize_json()).unwrap(), p);
        let off = HdriParams { skyline: Some(SkylineParams { on: false, settings: HashMap::new(), ..p.skyline.clone().unwrap() }), ..p.clone() };
        assert_eq!(HdriParams::from_json(&off.to_json()), Ok(off.clone()), "an empty settings map too");
    }

    #[test]
    fn clamp_holds_the_skyline_and_reports_it() {
        let mut settings: HashMap<String, f64> = HashMap::new();
        settings.insert("ct_d".to_string(), 0.6);
        settings.insert("zz".to_string(), f64::NAN);
        settings.insert("aa".to_string(), f64::INFINITY);
        let mut p = HdriParams { skyline: Some(SkylineParams { on: true, seed: 20_000_000, turn_deg: 270.0, lights_by_day: 1.5, settings }), ..HdriParams::default() };
        let changed = p.clamp();
        assert_eq!(changed, ["skyline.turn_deg", "skyline.lights_by_day", "skyline.seed", "skyline.settings.aa", "skyline.settings.zz"]);
        let held = p.skyline.as_ref().unwrap();
        assert_eq!((held.turn_deg, held.lights_by_day, held.seed), (-90.0, 1.0, SKYLINE_SEED_MAX));
        assert_eq!(held.settings.len(), 1);
        assert_eq!(held.settings.get("ct_d"), Some(&0.6));
        // NaN takes the field's default; the ends stay put; clamped() holds what clamp() holds.
        let nan = SkylineParams { on: false, seed: 0, turn_deg: f32::NAN, lights_by_day: f32::NAN, settings: HashMap::new() };
        assert_eq!(nan.clamped(), SkylineParams { turn_deg: 0.0, lights_by_day: 0.0, ..nan.clone() });
        let ends = SkylineParams { on: true, seed: SKYLINE_SEED_MAX, turn_deg: 180.0, lights_by_day: 0.0, settings: HashMap::new() };
        assert_eq!(ends.clamped(), ends);
        assert!(HdriParams { skyline: Some(ends), ..HdriParams::default() }.clamp().is_empty());
    }

    #[test]
    fn a_caster_round_trips_through_json() {
        let mut p = HdriParams { mode: "studio".to_string(), ..HdriParams::default() };
        p.lights.push(LightParams { name: "Key".to_string(), key: true, ..LightParams::default() });
        p.lights.push(LightParams::new_caster());
        p.lights.push(LightParams {
            name: "Glass".to_string(),
            gobo: Some(GoboParams { kind: "image".to_string(), image: "C:\\masks\\tree.png".to_string(), ..GoboParams::default() }),
            caster: Some(CasterParams { strength: 0.7, tint: [0.2, 0.5, 0.1], softness: 0.3, bloom_threshold_ev: 12.5, bloom_strength: 0.6, bloom_length_deg: 8.0 }),
            ..LightParams::new_caster()
        });
        assert!(p.clone().clamp().is_empty());
        let json = p.to_json();
        assert_eq!(HdriParams::from_json(&json), Ok(p.clone()), "presets save casters");
        let tree = JsonValue::deserialize_json(&json).unwrap();
        let lights = tree.get("lights").and_then(JsonValue::as_array).unwrap();
        let kinds: Vec<Option<&str>> = lights.iter().map(|l| l.get("kind").and_then(JsonValue::as_str)).collect();
        assert_eq!(kinds, [None, Some("caster"), Some("caster")], "a None kind is left out");
        let blocks: Vec<bool> = lights.iter().map(|l| l.get("caster").is_some()).collect();
        assert_eq!(blocks, [false, true, true], "Some(caster) is written, None is left out");
        // Compact JSON too, and the block on its own.
        assert_eq!(HdriParams::deserialize_json(&p.serialize_json()).unwrap(), p);
        let block = p.lights[2].caster.clone().unwrap();
        assert_eq!(CasterParams::deserialize_json(&block.serialize_json()).unwrap(), block);
    }

    #[test]
    fn a_partial_caster_patch_is_completed_from_the_defaults() {
        let patch = r#"{"lights": [{"name": "Tree", "kind": "caster", "caster": {"strength": 0.5, "tint": [0.1, 0.3, 0.1]}}]}"#;
        let (merged, report) = HdriParams::default().merge_json(patch).expect("the patch merges");
        let tree = &merged.lights[0];
        assert!(tree.is_caster());
        assert_eq!(tree.caster, Some(CasterParams { strength: 0.5, tint: [0.1, 0.3, 0.1], ..CasterParams::default() }), "a field left out takes its default");
        assert!(report.is_empty(), "{report:?}");
        // Held and reported as every other block is; an unknown key is named.
        let (held, report) = merged
            .merge_json(r#"{"lights": [{"kind": "caster", "caster": {"bloom_length_deg": 90, "blur": 1}}]}"#)
            .expect("the patch merges");
        assert_eq!(held.lights[0].caster, Some(CasterParams { bloom_length_deg: 45.0, ..CasterParams::default() }));
        assert_eq!(report, ["ignored: lights[0].caster.blur", "lights[0].caster.bloom_length_deg"]);
        // null takes the block away again: the caster reads the defaults.
        let (cleared, _) = merged.merge_json(r#"{"lights": [{"kind": "caster", "caster": null}]}"#).expect("null merges");
        assert_eq!(cleared.lights[0].caster, None);
        assert_eq!(cleared.lights[0].caster_params(), CasterParams::default());
    }

    /// Plan 4's final review M9: a caster a patch adds without a name is
    /// called "Caster", as "+ Caster" calls one, not the default light's
    /// "Light". A name the patch gives is kept, and so is a light's. A name
    /// typed in the panel ("Light", or "Lighthouse" on its way) never goes
    /// through the merge, so clamp() leaves it as it is.
    #[test]
    fn a_caster_a_patch_adds_without_a_name_is_called_caster() {
        let patch = r#"{"lights": [{"kind": "caster"}, {"kind": "Caster ", "name": "Tree"}, {"kind": "caster", "name": ""}, {}, {"kind": "light"}]}"#;
        let (merged, report) = HdriParams::default().merge_json(patch).expect("the patch merges");
        let names: Vec<&str> = merged.lights.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, [DEFAULT_CASTER_NAME, "Tree", "", DEFAULT_LIGHT_NAME, DEFAULT_LIGHT_NAME]);
        assert_eq!(report, ["lights[1].kind"], "the name is no clamp: only the kind's spelling is reported");
        assert_eq!(LightParams::new_caster().name, DEFAULT_CASTER_NAME);
        assert_eq!(LightParams::default().name, DEFAULT_LIGHT_NAME);
        // clamp() keeps a caster's name, whatever it says.
        let mut p = HdriParams::default();
        p.lights.push(LightParams { name: DEFAULT_LIGHT_NAME.to_string(), ..LightParams::new_caster() });
        assert!(p.clamp().is_empty());
        assert_eq!(p.lights[0].name, DEFAULT_LIGHT_NAME);
    }

    #[test]
    fn a_caster_tint_of_the_wrong_length_is_refused_by_its_field() {
        for (patch, says) in [
            (r#"{"lights": [{"kind": "caster", "caster": {"tint": [0.2, 0.3]}}]}"#, "lights[0].caster.tint must be a list of 3 numbers"),
            (r#"{"lights": [{"kind": "caster", "caster": {"tint": [0.2, 0.3, 0.4, 0.5]}}]}"#, "lights[0].caster.tint must be a list of 3 numbers"),
            (r#"{"lights": [{"kind": "caster", "caster": {"tint": "green"}}]}"#, "lights[0].caster.tint must be a list of numbers"),
        ] {
            assert_eq!(HdriParams::default().merge_json(patch).unwrap_err(), says, "{patch}");
        }
        let (merged, report) = HdriParams::default()
            .merge_json(r#"{"lights": [{"kind": "caster", "caster": {"tint": [0.2, 0.3, 0.4]}}]}"#)
            .expect("three numbers merge");
        assert_eq!(merged.lights[0].caster_params().tint, [0.2, 0.3, 0.4]);
        assert!(report.is_empty(), "{report:?}");
    }

    #[test]
    fn casters_count_toward_the_layer_limit() {
        let mut p = HdriParams::default();
        for i in 0..LIGHT_LIMIT + 4 {
            let mut layer = if i % 2 == 0 { LightParams::new_caster() } else { LightParams::default() };
            layer.name = format!("L{i}");
            p.lights.push(layer);
        }
        assert_eq!(p.clamp(), ["lights"]);
        assert_eq!(p.lights.len(), LIGHT_LIMIT, "LIGHT_LIMIT layers in all, lights and casters together");
        assert_eq!(p.lights.iter().filter(|l| l.is_caster()).count(), LIGHT_LIMIT / 2);
        let last = LIGHT_LIMIT - 1;
        assert_eq!(p.lights[last].name, format!("L{last}"), "the list is cut at the end (the outliner's top)");
        assert!(p.lights[last - 1].is_caster() && !p.lights[last].is_caster());
    }

    #[test]
    fn a_new_caster_is_already_clamped() {
        let c = LightParams::new_caster();
        assert_eq!(c.clamped(), c);
        let mut p = HdriParams { mode: "studio".to_string(), lights: vec![c.clone()], ..HdriParams::default() };
        assert!(p.clamp().is_empty(), "clamp() reports nothing");
        assert_eq!(p.lights[0], c);
        // What "+ Caster" adds (the app names and places it, R6).
        assert_eq!((c.kind(), c.name.as_str(), c.shape(), c.enabled, c.key), (LightKind::Caster, "Caster", LightShape::Rect, true, false));
        assert_eq!((c.azimuth_deg, c.elevation_deg, c.width_deg, c.height_deg, c.roll_deg, c.softness), (0.0, 15.0, 60.0, 45.0, 0.0, 0.0));
        assert_eq!(c.gobo, Some(GoboParams { kind: "leaves".to_string(), distance: 0.0, ..GoboParams::default() }));
        assert_eq!(c.caster, Some(CasterParams::default()));
        // So that one which loses its kind is harmless: a Multiply flag at EV 0.
        assert_eq!((c.blend(), c.intensity_ev), (Blend::Multiply, 0.0));
        let lost = LightParams { kind: None, ..c.clone() };
        assert!(!lost.is_caster() && lost.blend() == Blend::Multiply);
    }
}

#[cfg(test)]
mod base_image_param_tests {
    use super::*;

    #[test]
    fn base_image_params_clamp_and_round_trip() {
        let mut p = HdriParams::default();
        assert_eq!(p.base_image, None);
        assert!(!p.to_json().contains("base_image"), "an absent base image is not written");
        p.base_image = Some(BaseImageParams {
            key: "C:/maps/field.hdr".to_string(),
            yaw_deg: 190.0,
            ev: 99.0,
            remove_sun: true,
            replace_sky: true,
            horizon_deg: -80.0,
            feather_deg: f32::NAN,
            sky_key: 3.0,
        });
        let changed = p.clamp();
        assert_eq!(
            changed,
            ["base_image.yaw_deg", "base_image.ev", "base_image.horizon_deg", "base_image.feather_deg", "base_image.sky_key"]
        );
        let base = p.base_image.clone().unwrap();
        assert_eq!(base.key, "C:/maps/field.hdr");
        assert_eq!(
            (base.yaw_deg, base.ev, base.horizon_deg, base.feather_deg, base.sky_key),
            (-170.0, 10.0, -45.0, BaseImageParams::default().feather_deg, 1.0)
        );
        assert!(base.remove_sun && base.replace_sky);
        assert_eq!(HdriParams::from_json(&p.to_json()), Ok(p.clone()));
        assert!(p.clamp().is_empty(), "clamping twice changes nothing");
        // A key longer than any path is cut, and that is reported.
        p.base_image.as_mut().unwrap().key = "k".repeat(2000);
        assert_eq!(p.clamp(), ["base_image.key"]);
        assert_eq!(p.base_image.as_ref().unwrap().key.len(), 1024);
    }

    #[test]
    fn a_partial_base_image_patch_is_completed_and_null_removes_it() {
        let (merged, report) = HdriParams::default()
            .merge_json(r#"{"base_image": {"key": "field.hdr", "replace_sky": true}}"#)
            .unwrap();
        assert_eq!(
            merged.base_image,
            Some(BaseImageParams { key: "field.hdr".to_string(), replace_sky: true, ..BaseImageParams::default() })
        );
        assert!(report.is_empty(), "{report:?}");
        let (cleared, _) = merged.merge_json(r#"{"base_image": null}"#).unwrap();
        assert_eq!(cleared.base_image, None);
        let (same, report) = merged.merge_json(r#"{"base_image": {"flavour": 1}}"#).unwrap();
        assert_eq!(same, merged);
        assert_eq!(report, ["ignored: base_image.flavour"]);
    }
}

#[cfg(test)]
mod volumetric_param_tests {
    use super::*;

    #[test]
    fn volumetric_params_clamp_and_round_trip() {
        let mut p = HdriParams::default();
        assert_eq!(p.sky.volumetric, None);
        assert!(!p.to_json().contains("volumetric"), "the 2D layer is the default and writes nothing");
        p.sky.volumetric = Some(VolumetricParams { density: 9.0, base_m: 50.0, top_m: 100.0, erosion: f32::NAN, steps: 500 });
        let changed = p.clamp();
        assert_eq!(
            changed,
            [
                "sky.volumetric.density",
                "sky.volumetric.base_m",
                "sky.volumetric.top_m",
                "sky.volumetric.erosion",
                "sky.volumetric.steps"
            ]
        );
        let v = p.sky.volumetric.clone().unwrap();
        assert_eq!(
            (v.density, v.base_m, v.top_m, v.erosion, v.steps),
            (4.0, 200.0, 400.0, VolumetricParams::default().erosion, 96)
        );
        assert_eq!(HdriParams::from_json(&p.to_json()), Ok(p.clone()));
        assert!(p.clamp().is_empty(), "clamping twice changes nothing");
        // The top clears the base by 200 m wherever the base is dragged.
        p.sky.volumetric = Some(VolumetricParams { base_m: 8000.0, top_m: 3000.0, ..VolumetricParams::default() });
        assert_eq!(p.clamp(), ["sky.volumetric.top_m"]);
        assert_eq!(p.sky.volumetric.as_ref().unwrap().top_m, 8200.0);
        // The defaults are inside their own ranges.
        p.sky.volumetric = Some(VolumetricParams::default());
        assert!(p.clamp().is_empty());
    }

    #[test]
    fn a_partial_volumetric_patch_is_completed_and_rounds_its_steps() {
        let (merged, report) = HdriParams::default()
            .merge_json(r#"{"sky": {"volumetric": {"density": 2, "steps": 40.4}}}"#)
            .unwrap();
        assert_eq!(merged.sky.volumetric, Some(VolumetricParams { density: 2.0, steps: 40, ..VolumetricParams::default() }));
        assert_eq!(report, ["sky.volumetric.steps"], "40.4 was rounded to a whole number of steps");
        let (flat, _) = merged.merge_json(r#"{"sky": {"volumetric": null}}"#).unwrap();
        assert_eq!(flat.sky.volumetric, None);
    }
}

#[cfg(test)]
mod weather_param_tests {
    use super::*;

    #[test]
    fn every_weather_kind_round_trips() {
        assert_eq!(WEATHER_KIND_NAMES.len(), 7);
        for (i, name) in WEATHER_KIND_NAMES.iter().enumerate() {
            let mut p = HdriParams::default();
            p.sky.weather = Some(WeatherParams {
                kind: name.to_string(),
                fog: 0.25,
                rain: 0.5,
                wet_ground: 0.75,
                snow: i % 2 == 0,
                lightning: i % 3 == 0,
                seed: 7 + i as u32,
                rain_on_water: (i % 2 == 1).then_some(true),
                fog_top_m: (i % 2 == 0).then_some(8.0 + i as f32),
                fog_wisps: (i % 3 == 1).then_some(0.5),
            });
            assert!(p.clamp().is_empty(), "{name} is a documented kind");
            assert_eq!(p.sky.weather.as_ref().unwrap().kind().as_str(), *name);
            assert_eq!(HdriParams::from_json(&p.to_json()), Ok(p.clone()), "{name}");
        }
        assert_eq!(WeatherParams::default().kind(), WeatherKind::Clear);
        assert_eq!(WeatherKind::Storm.as_str(), "storm");
        assert!(!HdriParams::default().to_json().contains("weather"), "no weather writes nothing");
    }

    #[test]
    fn weather_params_clamp_and_forgive_spelling() {
        let mut p = HdriParams::default();
        p.sky.weather = Some(WeatherParams {
            kind: " Storm".to_string(),
            fog: 4.0,
            rain: -1.0,
            wet_ground: f32::NAN,
            ..WeatherParams::default()
        });
        assert_eq!(p.sky.weather.as_ref().unwrap().kind(), WeatherKind::Storm, "the accessor reads loose spellings");
        let changed = p.clamp();
        assert_eq!(changed, ["sky.weather.kind", "sky.weather.fog", "sky.weather.rain", "sky.weather.wet_ground"]);
        let w = p.sky.weather.clone().unwrap();
        assert_eq!((w.kind.as_str(), w.fog, w.rain, w.wet_ground), ("storm", 1.0, 0.0, 0.0));
        // An unknown kind falls back to clear.
        p.sky.weather.as_mut().unwrap().kind = "monsoon".to_string();
        assert_eq!(p.clamp(), ["sky.weather.kind"]);
        assert_eq!(p.sky.weather.as_ref().unwrap().kind, "clear");
        // The fog's top and its wisps are held to their ranges; a NaN top stands as deep as the fog of old.
        let w = p.sky.weather.as_mut().unwrap();
        (w.fog_top_m, w.fog_wisps) = (Some(0.2), Some(3.0));
        assert_eq!(p.clamp(), ["sky.weather.fog_top_m", "sky.weather.fog_wisps"]);
        let w = p.sky.weather.as_mut().unwrap();
        assert_eq!((w.fog_top_m, w.fog_wisps), (Some(WEATHER_FOG_TOP_RANGE.0), Some(1.0)));
        w.fog_top_m = Some(f32::NAN);
        assert_eq!(p.clamp(), ["sky.weather.fog_top_m"]);
        assert_eq!(p.sky.weather.as_ref().unwrap().fog_top_m, None);
    }

    #[test]
    fn a_kind_alone_is_a_complete_weather_patch() {
        let (merged, report) = HdriParams::default().merge_json(r#"{"sky": {"weather": {"kind": "rain"}}}"#).unwrap();
        assert_eq!(merged.sky.weather, Some(WeatherParams { kind: "rain".to_string(), ..WeatherParams::default() }));
        assert!(report.is_empty(), "{report:?}");
        let (seeded, report) = merged.merge_json(r#"{"sky": {"weather": {"seed": 12.4}}}"#).unwrap();
        assert_eq!(seeded.sky.weather.as_ref().unwrap().seed, 12);
        assert_eq!(seeded.sky.weather.as_ref().unwrap().kind, "rain", "the rest of the block stays");
        assert_eq!(report, ["sky.weather.seed"]);
        let (off, _) = seeded.merge_json(r#"{"sky": {"weather": null}}"#).unwrap();
        assert_eq!(off.sky.weather, None);
    }
}

#[cfg(test)]
mod night_param_tests {
    use super::*;

    /// Plan hdri-7 §1: the three blocks are Options after every older field; a block's defaults sit inside its
    /// ranges, clamp() holds every field and reports it once (a seed is not clamped), and the blocks round-trip.
    #[test]
    fn the_night_blocks_clamp_and_round_trip() {
        let mut p = HdriParams::default();
        assert!(p.sky.night.milky_way.is_none() && p.sky.night.nebulas.is_none() && p.sky.night.aurora.is_none());
        p.sky.night.milky_way = Some(MilkyWayParams::default());
        p.sky.night.nebulas = Some(NebulaParams::default());
        p.sky.night.aurora = Some(AuroraParams::default());
        assert!(p.clamp().is_empty(), "the defaults are inside their own ranges");
        assert_eq!(HdriParams::from_json(&p.to_json()), Ok(p.clone()));
        // owner, 2026-10-24: at Strength 1 the default arc was a faint smear at the night presets' Auto exposure
        assert_eq!(AuroraParams::default().strength, 3.0, "the aurora's default Strength");
        p.sky.night.milky_way = Some(MilkyWayParams { on: true, strength: f32::INFINITY, turn_deg: 370.0, tilt_deg: f32::NAN, core: -1.0, dust: 3.0 });
        p.sky.night.nebulas = Some(NebulaParams { on: true, amount: 2.0, size: 0.0, brightness: f32::NEG_INFINITY, realism: f32::NAN, seed: u32::MAX });
        p.sky.night.aurora = Some(AuroraParams {
            on: true,
            strength: 0.0,
            color: " Magenta Tops ".to_string(),
            mix: [f32::NAN, 3.0, -1.0],
            direction_deg: -90.0,
            height_deg: 90.0,
            width_deg: 5.0,
            folds: 2.0,
            rays: f32::NAN,
            seed: 0,
        });
        let changed = p.clamp();
        assert_eq!(
            changed,
            [
                "sky.night.milky_way.strength", "sky.night.milky_way.turn_deg", "sky.night.milky_way.tilt_deg", "sky.night.milky_way.core",
                "sky.night.milky_way.dust", "sky.night.nebulas.amount", "sky.night.nebulas.size", "sky.night.nebulas.brightness",
                "sky.night.nebulas.realism", "sky.night.aurora.strength", "sky.night.aurora.color", "sky.night.aurora.mix",
                "sky.night.aurora.direction_deg", "sky.night.aurora.height_deg", "sky.night.aurora.width_deg", "sky.night.aurora.folds",
                "sky.night.aurora.rays",
            ]
        );
        let mw = p.sky.night.milky_way.clone().unwrap();
        assert_eq!((mw.strength, mw.turn_deg, mw.tilt_deg, mw.core, mw.dust), (4.0, 10.0, 0.0, 0.0, 2.0));
        let neb = p.sky.night.nebulas.clone().unwrap();
        assert_eq!((neb.amount, neb.size, neb.brightness, neb.realism, neb.seed), (1.0, 0.25, 0.0, 0.0, u32::MAX));
        let aur = p.sky.night.aurora.clone().unwrap();
        assert_eq!(
            (aur.strength, aur.color.as_str(), aur.mix, aur.direction_deg, aur.height_deg, aur.width_deg, aur.folds, aur.rays),
            (0.02, "magenta tops", [AURORA_PRESET_MIX[0][0], 2.0, 0.0], 270.0, 75.0, 10.0, 1.0, 0.5)
        );
        assert!(p.clamp().is_empty(), "clamping twice changes nothing");
        assert_eq!(HdriParams::from_json(&p.to_json()), Ok(p.clone()));
        // The space blocks beside them (plan hdri-space): the star grain, the bodies, open space and the space nebula.
        assert!(p.sky.night.star_grain.is_none() && p.sky.bodies.is_none() && p.sky.open_space.is_none() && p.sky.night.space_nebula.is_none());
        p.sky.night.star_grain = Some(StarGrainParams::default());
        let clouds = SPACE_CLOUD_KIND_NAMES.iter().map(|k| SpaceCloudParams { kind: k.to_string(), ..SpaceCloudParams::default() }).collect();
        p.sky.night.space_nebula = Some(SpaceNebulaParams { clouds, ..SpaceNebulaParams::default() });
        let ringed = GasGiantParams { rings: Some(RingParams::default()), ..GasGiantParams::default() };
        let star = SkyBodyParams { kind: "star".to_string(), star: Some(StarParams::default()), size_deg: STAR_SIZE_RANGE.1, ..SkyBodyParams::default() };
        let moon = SkyBodyParams { kind: "rocky moon".to_string(), rocky: Some(RockyMoonParams::default()), distance: Some(1.0), ..SkyBodyParams::default() };
        let world = SkyBodyParams { kind: "earthlike world".to_string(), world: Some(WorldParams::default()), ..SkyBodyParams::default() };
        let hole = SkyBodyParams { kind: "black hole".to_string(), hole: Some(BlackHoleParams::default()), ..SkyBodyParams::default() };
        p.sky.bodies = Some(vec![SkyBodyParams { giant: Some(ringed), ..SkyBodyParams::default() }, star, moon, world, hole]);
        p.sky.open_space = Some(true);
        assert!(p.clamp().is_empty(), "the space defaults are inside their own ranges");
        assert_eq!(HdriParams::from_json(&p.to_json()), Ok(p.clone()));
        p.sky.night.star_grain = Some(StarGrainParams { on: true, density: 2.0, grain_ev: f32::NAN, bright_ev: -1.0 });
        p.sky.night.space_nebula = Some(SpaceNebulaParams {
            on: true,
            palette: 2.0,
            level_ev: f32::NAN,
            galaxies: 1.0e6,
            seed: u32::MAX,
            clouds: vec![SpaceCloudParams {
                kind: "Pillar".to_string(),
                azimuth_deg: -90.0,
                elevation_deg: -100.0,
                radius_deg: 0.0,
                roll_deg: 720.0,
                seed: 0,
                brightness: f32::INFINITY,
                cover: -1.0,
                dust: f32::NAN,
                stars: 100.0,
                swirl: 9.0,
                glitter: 2.0,
            }],
        });
        p.sky.bodies = Some(vec![SkyBodyParams {
            kind: " Gas Giant ".to_string(),
            azimuth_deg: -30.0,
            elevation_deg: 100.0,
            size_deg: 0.0,
            pole_azimuth_deg: 400.0,
            pole_elevation_deg: f32::NAN,
            spin_deg: 360.0,
            seed: u32::MAX,
            order: f32::INFINITY,
            giant: Some(GasGiantParams {
                style: "neptune".to_string(),
                bands: 9.0,
                turbulence: -1.0,
                storms: f32::NAN,
                hue_deg: 190.0,
                rings: Some(RingParams { opacity: 3.0, scale: f32::NAN }),
            }),
            star: None,
            rocky: Some(RockyMoonParams { maria: -1.0, craters: f32::NAN, rays: 7.0, albedo: 0.0 }),
            world: Some(WorldParams { land: 1.0, clouds: -0.5, air: f32::INFINITY, wind: 0.0, ice: 3.0 }),
            distance: Some(0.0),
            hole: None,
        }, SkyBodyParams {
            kind: "Star".to_string(),
            size_deg: 30.0,
            star: Some(StarParams { kelvin: 100.0, irradiance: -1.0, bloom: f32::INFINITY, spots: 3.0, corona: f32::NAN }),
            ..SkyBodyParams::default()
        }, SkyBodyParams {
            kind: "black hole".to_string(),
            size_deg: 90.0,
            hole: Some(BlackHoleParams { disk: true, tilt_deg: 200.0, turn_deg: -90.0, kelvin: 100.0, level_ev: f32::NAN, inner: 25.0, outer: 6.0 }),
            ..SkyBodyParams::default()
        }]);
        assert_eq!(
            p.clamp(),
            [
                "sky.night.star_grain.density", "sky.night.star_grain.grain_ev", "sky.night.star_grain.bright_ev",
                "sky.night.space_nebula.palette", "sky.night.space_nebula.level_ev", "sky.night.space_nebula.galaxies",
                "sky.night.space_nebula.clouds[0].kind", "sky.night.space_nebula.clouds[0].azimuth_deg",
                "sky.night.space_nebula.clouds[0].elevation_deg", "sky.night.space_nebula.clouds[0].radius_deg",
                "sky.night.space_nebula.clouds[0].roll_deg", "sky.night.space_nebula.clouds[0].brightness", "sky.night.space_nebula.clouds[0].cover",
                "sky.night.space_nebula.clouds[0].dust", "sky.night.space_nebula.clouds[0].stars", "sky.night.space_nebula.clouds[0].swirl",
                "sky.night.space_nebula.clouds[0].glitter", "sky.bodies[0].kind",
                "sky.bodies[0].azimuth_deg", "sky.bodies[0].elevation_deg", "sky.bodies[0].size_deg", "sky.bodies[0].pole_azimuth_deg",
                "sky.bodies[0].pole_elevation_deg", "sky.bodies[0].spin_deg", "sky.bodies[0].order", "sky.bodies[0].giant.style",
                "sky.bodies[0].giant.bands", "sky.bodies[0].giant.turbulence", "sky.bodies[0].giant.storms", "sky.bodies[0].giant.hue_deg",
                "sky.bodies[0].giant.rings.opacity", "sky.bodies[0].giant.rings.scale", "sky.bodies[0].rocky.maria",
                "sky.bodies[0].rocky.craters", "sky.bodies[0].rocky.rays", "sky.bodies[0].rocky.albedo", "sky.bodies[0].world.land",
                "sky.bodies[0].world.clouds", "sky.bodies[0].world.air", "sky.bodies[0].world.wind", "sky.bodies[0].world.ice",
                "sky.bodies[0].distance", "sky.bodies[1].kind", "sky.bodies[1].size_deg",
                "sky.bodies[1].star.kelvin", "sky.bodies[1].star.irradiance", "sky.bodies[1].star.bloom", "sky.bodies[1].star.spots",
                "sky.bodies[1].star.corona", "sky.bodies[2].size_deg", "sky.bodies[2].hole.tilt_deg", "sky.bodies[2].hole.turn_deg",
                "sky.bodies[2].hole.kelvin", "sky.bodies[2].hole.level_ev", "sky.bodies[2].hole.inner", "sky.bodies[2].hole.outer",
            ]
        );
        let body = &p.sky.bodies.as_ref().unwrap()[0];
        assert_eq!(
            (body.kind.as_str(), body.azimuth_deg, body.elevation_deg, body.size_deg, body.pole_azimuth_deg, body.pole_elevation_deg, body.spin_deg, body.order),
            ("gas giant", 330.0, 90.0, SKY_BODY_SIZE_RANGE.0, 40.0, 90.0, 0.0, SKY_BODY_ORDER_RANGE.1)
        );
        let giant = body.giant.clone().unwrap();
        assert_eq!((giant.style.as_str(), giant.bands, giant.turbulence, giant.storms, giant.hue_deg), ("jupiter", GAS_GIANT_BANDS_RANGE.1, 0.0, 1.0, -170.0));
        assert_eq!(giant.rings, Some(RingParams { opacity: RING_OPACITY_RANGE.1, scale: 1.0 }));
        // a star keeps the sun disc's top size (20 degrees)
        let star = &p.sky.bodies.as_ref().unwrap()[1];
        assert_eq!((star.kind.as_str(), star.size_deg), ("star", STAR_SIZE_RANGE.1));
        assert_eq!(star.star, Some(StarParams { kelvin: STAR_KELVIN_RANGE.0, irradiance: 0.0, bloom: STAR_BLOOM_RANGE.1, spots: STAR_SPOTS_RANGE.1, corona: 1.0 }));
        // a black hole's shadow keeps to 60 degrees, its disk's outer radius past its inner one
        let hole = &p.sky.bodies.as_ref().unwrap()[2];
        assert_eq!(hole.size_deg, BLACK_HOLE_SIZE_RANGE.1);
        let inner = BLACK_HOLE_INNER_RANGE.1;
        assert_eq!(
            hole.hole,
            Some(BlackHoleParams { disk: true, tilt_deg: 180.0, turn_deg: 270.0, kelvin: BLACK_HOLE_KELVIN_RANGE.0, level_ev: 0.0, inner, outer: inner + BLACK_HOLE_DISK_LEAST })
        );
        let grain = p.sky.night.star_grain.clone().unwrap();
        assert_eq!((grain.density, grain.grain_ev, grain.bright_ev), (1.0, 17.0, 0.0));
        let nebula = p.sky.night.space_nebula.clone().unwrap();
        assert_eq!((nebula.palette, nebula.level_ev, nebula.galaxies, nebula.seed), (SPACE_NEBULA_PALETTE_RANGE.1, 0.0, SPACE_NEBULA_GALAXIES_RANGE.1, u32::MAX));
        let cloud = &nebula.clouds[0];
        assert_eq!(
            (cloud.kind.as_str(), cloud.azimuth_deg, cloud.elevation_deg, cloud.radius_deg, cloud.roll_deg, cloud.brightness, cloud.cover, cloud.dust),
            ("whole sky", 270.0, -90.0, SPACE_CLOUD_RADIUS_RANGE.0, 0.0, SPACE_CLOUD_BRIGHTNESS_RANGE.1, 0.0, 0.6)
        );
        assert_eq!((cloud.stars, cloud.swirl, cloud.glitter), (SPACE_CLOUD_STARS_RANGE.1, SPACE_CLOUD_SWIRL_RANGE.1, 1.0));
        assert!(p.clamp().is_empty(), "clamping twice changes nothing");
        assert_eq!(HdriParams::from_json(&p.to_json()), Ok(p.clone()));
    }

    /// Every range the inspector and the assistant state is what clamp() keeps (D17); the two azimuths wrap.
    #[test]
    fn the_night_ranges_are_what_clamp_keeps() {
        fn full() -> HdriParams {
            let mut p = HdriParams::default();
            p.sky.night.milky_way = Some(MilkyWayParams::default());
            p.sky.night.nebulas = Some(NebulaParams::default());
            p.sky.night.aurora = Some(AuroraParams::default());
            p
        }
        type At = fn(&mut HdriParams) -> &mut f32;
        let fields: [(&str, (f32, f32), At); 15] = [
            ("milky_way.strength", MILKY_WAY_STRENGTH_RANGE, |p| &mut p.sky.night.milky_way.as_mut().unwrap().strength),
            ("milky_way.tilt_deg", MILKY_WAY_TILT_RANGE, |p| &mut p.sky.night.milky_way.as_mut().unwrap().tilt_deg),
            ("milky_way.core", MILKY_WAY_CORE_RANGE, |p| &mut p.sky.night.milky_way.as_mut().unwrap().core),
            ("milky_way.dust", MILKY_WAY_DUST_RANGE, |p| &mut p.sky.night.milky_way.as_mut().unwrap().dust),
            ("nebulas.amount", NEBULA_AMOUNT_RANGE, |p| &mut p.sky.night.nebulas.as_mut().unwrap().amount),
            ("nebulas.size", NEBULA_SIZE_RANGE, |p| &mut p.sky.night.nebulas.as_mut().unwrap().size),
            ("nebulas.brightness", NEBULA_BRIGHTNESS_RANGE, |p| &mut p.sky.night.nebulas.as_mut().unwrap().brightness),
            ("nebulas.realism", NEBULA_REALISM_RANGE, |p| &mut p.sky.night.nebulas.as_mut().unwrap().realism),
            ("aurora.strength", AURORA_STRENGTH_RANGE, |p| &mut p.sky.night.aurora.as_mut().unwrap().strength),
            ("aurora.mix[0]", AURORA_MIX_RANGE, |p| &mut p.sky.night.aurora.as_mut().unwrap().mix[0]),
            ("aurora.mix[2]", AURORA_MIX_RANGE, |p| &mut p.sky.night.aurora.as_mut().unwrap().mix[2]),
            ("aurora.height_deg", AURORA_HEIGHT_RANGE, |p| &mut p.sky.night.aurora.as_mut().unwrap().height_deg),
            ("aurora.width_deg", AURORA_WIDTH_RANGE, |p| &mut p.sky.night.aurora.as_mut().unwrap().width_deg),
            ("aurora.folds", AURORA_FOLDS_RANGE, |p| &mut p.sky.night.aurora.as_mut().unwrap().folds),
            ("aurora.rays", AURORA_RAYS_RANGE, |p| &mut p.sky.night.aurora.as_mut().unwrap().rays),
        ];
        for (name, (lo, hi), at) in fields {
            for (given, want) in [(-1.0e9f32, lo), (1.0e9, hi)] {
                let mut p = full();
                *at(&mut p) = given;
                p.clamp();
                assert_eq!(*at(&mut p), want, "{name}: {given}");
            }
        }
        let mut p = full();
        p.sky.night.milky_way.as_mut().unwrap().turn_deg = 360.0;
        p.sky.night.aurora.as_mut().unwrap().direction_deg = -10.0;
        p.clamp();
        assert_eq!((p.sky.night.milky_way.unwrap().turn_deg, p.sky.night.aurora.unwrap().direction_deg), (0.0, 350.0));
    }

    /// A partial patch on an absent block (the assistant's set_settings) is completed from the block's defaults, a
    /// fractional seed is rounded, a mix of another length is refused naming it, and null clears the block.
    #[test]
    fn a_partial_night_patch_is_completed_and_rounds_its_seed() {
        let (merged, report) = HdriParams::default().merge_json(r#"{"sky": {"night": {"aurora": {"strength": 0.5, "seed": 3.6}}}}"#).unwrap();
        assert_eq!(merged.sky.night.aurora, Some(AuroraParams { strength: 0.5, seed: 4, ..AuroraParams::default() }));
        assert_eq!(report, ["sky.night.aurora.seed"], "3.6 was rounded to a whole seed");
        let (merged, _) = merged.merge_json(r#"{"sky": {"night": {"nebulas": {"realism": 1}, "milky_way": {"dust": 0.5}}}}"#).unwrap();
        assert_eq!(merged.sky.night.nebulas, Some(NebulaParams { realism: 1.0, ..NebulaParams::default() }));
        assert_eq!(merged.sky.night.milky_way, Some(MilkyWayParams { dust: 0.5, ..MilkyWayParams::default() }));
        let err = merged.merge_json(r#"{"sky": {"night": {"aurora": {"mix": [1, 2]}}}}"#).unwrap_err();
        assert!(err.starts_with("sky.night.aurora.mix must be a list of 3 numbers"), "{err}");
        let (cleared, _) = merged.merge_json(r#"{"sky": {"night": {"aurora": null}}}"#).unwrap();
        assert_eq!(cleared.sky.night.aurora, None);
        // The space blocks likewise (plan hdri-space): a body a patch lists starts from the default body, its giant's
        // block from the default giant, and its seed is rounded.
        let (merged, report) = cleared
            .merge_json(
                r#"{"sky": {"open_space": true, "night": {"star_grain": {"density": 0.5}}, "bodies": [{"size_deg": 35, "seed": 2.4, "giant": {"style": "saturn", "rings": {"opacity": 0.5}}}, {"kind": "star", "star": {"kelvin": 3000}}]}}"#,
            )
            .unwrap();
        assert_eq!(report, ["sky.bodies[0].seed"], "2.4 was rounded to a whole seed");
        assert_eq!(merged.sky.open_space, Some(true));
        assert_eq!(merged.sky.night.star_grain, Some(StarGrainParams { density: 0.5, ..StarGrainParams::default() }));
        // (a ring block and a star block a patch names start from their defaults too)
        let giant = GasGiantParams { style: "saturn".to_string(), rings: Some(RingParams { opacity: 0.5, ..RingParams::default() }), ..GasGiantParams::default() };
        let star = SkyBodyParams { kind: "star".to_string(), star: Some(StarParams { kelvin: 3000.0, ..StarParams::default() }), ..SkyBodyParams::default() };
        assert_eq!(merged.sky.bodies, Some(vec![SkyBodyParams { size_deg: 35.0, seed: 2, giant: Some(giant), ..SkyBodyParams::default() }, star]));
        let (cleared, _) = merged.merge_json(r#"{"sky": {"bodies": null, "open_space": null}}"#).unwrap();
        assert_eq!((cleared.sky.bodies, cleared.sky.open_space), (None, None));
    }

    /// The aurora's colour is a choice string with a typed accessor: every name round-trips, loose spellings read,
    /// anything else is the first; the line mix is the preset's or the custom one.
    #[test]
    fn every_aurora_colour_round_trips_through_its_accessor() {
        assert_eq!(AURORA_COLOR_NAMES, &["classic", "magenta tops", "storm", "custom"]);
        for (i, name) in AURORA_COLOR_NAMES.iter().enumerate() {
            let mut p = HdriParams::default();
            p.sky.night.aurora = Some(AuroraParams { color: name.to_string(), ..AuroraParams::default() });
            assert!(p.clamp().is_empty(), "{name}");
            let a = p.sky.night.aurora.unwrap();
            assert_eq!((a.color(), a.color().as_str()), (AuroraColor::ALL[i], *name));
        }
        assert_eq!(AuroraParams { color: " STORM ".to_string(), ..AuroraParams::default() }.color(), AuroraColor::Storm);
        assert_eq!(AuroraParams { color: "pink".to_string(), ..AuroraParams::default() }.color(), AuroraColor::Classic);
        // Every variant has its name listed: the match stops compiling when a variant is added.
        for c in AuroraColor::ALL {
            match c {
                AuroraColor::Classic | AuroraColor::MagentaTops | AuroraColor::Storm | AuroraColor::Custom => assert!(AURORA_COLOR_NAMES.contains(&c.as_str())),
            }
        }
        let custom = AuroraParams { color: "custom".to_string(), mix: [0.3, 0.4, 0.5], ..AuroraParams::default() };
        assert_eq!(custom.line_mix(), [0.3, 0.4, 0.5]);
        assert_eq!(AuroraParams { mix: [0.3, 0.4, 0.5], ..AuroraParams::default() }.line_mix(), AURORA_PRESET_MIX[0], "classic ignores the mix");
        assert_eq!(AuroraParams { color: "magenta tops".into(), ..AuroraParams::default() }.line_mix(), AURORA_PRESET_MIX[1]);
        assert_eq!(AuroraParams { color: "storm".into(), ..AuroraParams::default() }.line_mix(), AURORA_PRESET_MIX[2]);
        assert_eq!(AuroraParams::default().mix, AURORA_PRESET_MIX[0]);
    }

    /// A block draws when it is there and on; a block that exists draws by default (a template, `full()`).
    #[test]
    fn a_night_block_draws_when_it_is_there_and_on() {
        let mut n = NightParams::default();
        assert!(n.milky_way_drawn().is_none() && n.nebulas_drawn().is_none() && n.aurora_drawn().is_none());
        n.milky_way = Some(MilkyWayParams { on: false, ..MilkyWayParams::default() });
        n.nebulas = Some(NebulaParams { on: false, ..NebulaParams::default() });
        n.aurora = Some(AuroraParams { on: false, ..AuroraParams::default() });
        assert!(n.milky_way_drawn().is_none() && n.nebulas_drawn().is_none() && n.aurora_drawn().is_none(), "off draws nothing");
        n.milky_way.as_mut().unwrap().on = true;
        n.nebulas.as_mut().unwrap().on = true;
        n.aurora.as_mut().unwrap().on = true;
        assert!(n.milky_way_drawn().is_some() && n.nebulas_drawn().is_some() && n.aurora_drawn().is_some());
        assert!(MilkyWayParams::default().on && NebulaParams::default().on && AuroraParams::default().on);
    }
}

/// D17 (L:31, :71, :104, :132, :231): every reader of a settings block reads
/// the block as clamp() holds it, so a block's ranges, its defaults and its
/// rule for NaN are written once, in its `clamp_fields`. `Env` clamps its own
/// copy first, so inside a map this changes nothing; the panel, the assistant
/// and a host call the readers directly, and they get clamp()'s reading too.
#[cfg(test)]
mod reader_tests {
    use super::*;
    use super::super::aim::Aim;
    use super::super::atmosphere::{sun_direction, Atmosphere};
    use super::super::clouds::CloudLayer;
    use super::super::composite::BaseImage;
    use super::super::cri::light_spectrum;
    use super::super::gobo::Gobo;
    use super::super::imperfections::Imperfections;
    use super::super::light_fx::{face_axes, LightFx};
    use super::super::night::NightSky;
    use super::super::shaped::{polygon_unit_points, stroke_of, ShapedLight};
    use super::super::studio::{light_color, light_white, Studio};
    use super::super::weather::effects;
    use super::super::{dir_from_az_el, ImageSet};
    use makepad_draw::*;
    use makepad_render_material::ibl::EnvMap;

    /// The light as clamp() leaves it.
    fn held(light: &LightParams) -> LightParams {
        let mut p = HdriParams { lights: vec![light.clone()], ..HdriParams::default() };
        p.clamp();
        p.lights.remove(0)
    }

    /// Directions over the whole sphere, every 7.5 degrees of azimuth and elevation.
    fn directions() -> Vec<Vec3f> {
        let mut out = Vec::new();
        for i in 0..48 {
            for j in 0..23 {
                out.push(dir_from_az_el(7.5 * i as f32, -82.5 + 7.5 * j as f32));
            }
        }
        out
    }

    /// L:104: the render and the CRI readout read one Kelvin, clamp()'s.
    #[test]
    fn a_lights_colour_and_its_readout_read_one_kelvin() {
        for kelvin in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 500.0, 30_000.0, 3200.0] {
            let raw = LightParams { kelvin, ..LightParams::default() };
            let clamped = held(&raw);
            assert_eq!(light_color(&raw), light_color(&clamped), "the colour of a {kelvin} K light");
            assert_eq!(light_spectrum(&raw), light_spectrum(&clamped), "the readout of a {kelvin} K light");
        }
    }

    /// L:31, :71: a stroke's, a scrim's and a polygon's drawing.
    #[test]
    fn a_shaped_light_draws_as_clamp_holds_it() {
        let arc: Vec<[f32; 2]> = (0..70).map(|i| [370.0 + 2.0 * i as f32, 10.0 + (i % 7) as f32]).collect();
        let stroke = |s: StrokeParams| LightParams { shape: "stroke".to_string(), stroke: Some(s), ..LightParams::default() };
        let scrim = |s: ScrimParams| LightParams { shape: "scrim".to_string(), width_deg: 60.0, height_deg: 40.0, scrim: Some(s), ..LightParams::default() };
        let polygon = |p: PolygonParams| LightParams { shape: "polygon".to_string(), width_deg: 50.0, height_deg: 40.0, polygon: Some(p), ..LightParams::default() };
        let lights = [
            stroke(StrokeParams {
                points: vec![[350.0, 10.0], [f32::NAN, 5.0], [20.0, 120.0], [40.0, 20.0]],
                curviness: -3.0,
                width_deg: f32::INFINITY,
                profile: (0..40).map(|i| [f32::NAN, 9.0, -1.0, 0.5][i % 4]).collect(),
                end_kelvin: Some(f32::NAN),
                ..StrokeParams::default()
            }),
            stroke(StrokeParams { points: arc, curviness: f32::NAN, width_deg: f32::NAN, end_kelvin: Some(f32::INFINITY), ..StrokeParams::default() }),
            stroke(StrokeParams { points: vec![[10.0, 5.0]], width_deg: 300.0, end_rgb: Some([2.0, f32::NAN, -1.0]), ..StrokeParams::default() }),
            scrim(ScrimParams { source_size: f32::INFINITY, frame: 0.5 }),
            scrim(ScrimParams { source_size: 0.0, frame: f32::NAN }),
            polygon(PolygonParams { sides: 100, star: f32::NAN, points: vec![[f32::NAN, 0.0], [5.0, 0.0], [0.0, 1.0], [-1.0, -1.0]] }),
            polygon(PolygonParams { sides: 1, star: 2.0, points: Vec::new() }),
        ];
        for (i, raw) in lights.iter().enumerate() {
            let clamped = held(raw);
            assert_eq!(stroke_of(raw), stroke_of(&clamped), "light {i}: the stroke it draws");
            if let Some(p) = &raw.polygon {
                assert_eq!(polygon_unit_points(p), polygon_unit_points(clamped.polygon.as_ref().unwrap()), "light {i}: the outline");
            }
            let (a, b) = (ShapedLight::new(raw), ShapedLight::new(&clamped));
            assert_eq!(a.is_some(), b.is_some(), "light {i} builds as its clamped copy does");
            let (Some(a), Some(b)) = (a, b) else { continue };
            let (ca, cb) = (light_color(raw), light_color(&clamped));
            for d in directions() {
                let (sa, sb) = (a.sample(d), b.sample(d));
                assert!(sa == sb, "light {i} at {d:?}: {sa:?} against {sb:?}");
                let (pa, pb) = (a.compose(d, Vec3f::all(0.25), ca), b.compose(d, Vec3f::all(0.25), cb));
                assert!(pa == pb, "light {i} at {d:?}: {pa:?} against {pb:?}");
            }
        }
    }

    /// L:132: a gobo's pattern.
    #[test]
    fn a_gobo_passes_as_clamp_holds_it() {
        let bad = |kind: &str| GoboParams {
            kind: kind.to_string(),
            panes_x: 0,
            panes_y: 40,
            bar: f32::NAN,
            frame: f32::INFINITY,
            slats: 100,
            tilt_deg: -10.0,
            slat_width: f32::NAN,
            density: f32::NAN,
            scale: f32::INFINITY,
            distance: 2.0,
            ..GoboParams::default()
        };
        let images = ImageSet::default();
        for kind in ["window", "blinds", "leaves", "fern", "grid"] {
            for raw in [bad(kind), GoboParams { tilt_deg: f32::NAN, distance: f32::NAN, slats: 0, ..bad(kind) }] {
                let light = held(&LightParams { gobo: Some(raw.clone()), ..LightParams::default() });
                let clamped = light.gobo.unwrap();
                let (a, b) = (Gobo::new(&raw, vec2f(0.3, 0.2), &images).unwrap(), Gobo::new(&clamped, vec2f(0.3, 0.2), &images).unwrap());
                for i in 0..41 {
                    for j in 0..41 {
                        let q = vec2f(-0.33 + 0.0165 * i as f32, -0.22 + 0.011 * j as f32);
                        assert_eq!(a.transmission(q), b.transmission(q), "{kind} at {q:?}");
                    }
                }
            }
        }
    }

    /// `a` and `b` are the same three numbers, bit for bit (NaN equals NaN).
    #[track_caller]
    fn same(a: Vec3f, b: Vec3f, what: std::fmt::Arguments) {
        let bits = |c: Vec3f| [c.x, c.y, c.z].map(f32::to_bits);
        assert!(bits(a) == bits(b), "{what}: {a:?} against {b:?}");
    }

    /// A light of every kind with its own numbers out of range or NaN, each
    /// where clamp() reads it otherwise than a reader holding it by hand
    /// did: a NaN width, softness, corner, inner radius, level or tint is the
    /// default, an infinite height or hotspot the top of the range, a
    /// polygon or a scrim at most SHAPED_SPAN_MAX_DEG wide, an RGB 0..1 with
    /// NaN as 1, a knob LED's NaN Kelvin 6500 K and its infinite quality 1.
    fn wild_lights() -> Vec<LightParams> {
        let wild = LightParams {
            key: true,
            width_deg: f32::NAN,
            height_deg: f32::INFINITY,
            softness: f32::NAN,
            corner: f32::NAN,
            hotspot: f32::INFINITY,
            inner: f32::NAN,
            intensity_ev: f32::NAN,
            tint: f32::NAN,
            ..LightParams::default()
        };
        let boxed = |shape: &str| LightParams { shape: shape.to_string(), width_deg: 150.0, height_deg: 130.0, ..wild.clone() };
        vec![
            wild.clone(),
            LightParams { shape: "disc".to_string(), ..wild.clone() },
            LightParams { shape: "ring".to_string(), width_deg: 60.0, ..wild.clone() },
            LightParams { rgb: Some([f32::NAN, 2.0, -1.0]), intensity_ev: f32::NEG_INFINITY, width_deg: 40.0, ..wild.clone() },
            LightParams { polygon: Some(PolygonParams::default()), ..boxed("polygon") },
            LightParams { scrim: Some(ScrimParams::default()), ..boxed("scrim") },
            LightParams {
                shape: "stroke".to_string(),
                stroke: Some(StrokeParams { points: vec![[10.0, 5.0], [40.0, 25.0], [70.0, 5.0]], end_kelvin: Some(9000.0), ..StrokeParams::default() }),
                ..wild.clone()
            },
            LightParams { source: Some("led".to_string()), kelvin: f32::NAN, source_quality: Some(f32::INFINITY), width_deg: 40.0, ..wild.clone() },
            LightParams { source: Some("sodium_high_pressure".to_string()), width_deg: 40.0, ..wild.clone() },
        ]
    }

    /// D17 (H8's fix round 1): a light's own numbers, its box, softness,
    /// corner, hotspot, inner radius, level, tint, RGB and source, are read
    /// as clamp() holds them by its colour, its CRI readout, the studio's
    /// drawing, what hangs in front of it and the shape core's drawing, where
    /// each of them held them by hand before.
    #[test]
    fn a_lights_own_numbers_read_as_clamp_holds_them() {
        let images = ImageSet::default();
        for (i, raw) in wild_lights().iter().enumerate() {
            let clamped = held(raw);
            let shape = &raw.shape;
            same(light_color(raw), light_color(&clamped), format_args!("light {i} ({shape}): its colour"));
            same(light_white(raw), light_white(&clamped), format_args!("light {i} ({shape}): its white"));
            assert_eq!(light_spectrum(raw).map(|s| s.map(f32::to_bits)), light_spectrum(&clamped).map(|s| s.map(f32::to_bits)), "light {i} ({shape}): its CRI readout's spectrum");
            let (sa, sb) = (Studio::new(&StudioParams::default(), std::slice::from_ref(raw)), Studio::new(&StudioParams::default(), std::slice::from_ref(&clamped)));
            let (fa, fb) = (LightFx::new(raw, &images), LightFx::new(&clamped, &images));
            let (a, b) = (ShapedLight::new(raw), ShapedLight::new(&clamped));
            assert_eq!(a.is_some(), b.is_some(), "light {i} ({shape}) builds as its clamped copy does");
            for d in directions() {
                let (pa, pb) = (sa.apply_lights(d, Vec3f::all(0.25)), sb.apply_lights(d, Vec3f::all(0.25)));
                same(pa, pb, format_args!("light {i} ({shape}): the studio's drawing at {d:?}"));
                let (xa, xb) = (fa.apply(d, Vec3f::all(0.25), vec3f(2.0, 1.5, 1.0)), fb.apply(d, Vec3f::all(0.25), vec3f(2.0, 1.5, 1.0)));
                same(xa, xb, format_args!("light {i} ({shape}): what passes in front of it at {d:?}"));
                if let (Some(a), Some(b)) = (&a, &b) {
                    let (ma, mb) = (a.sample(d), b.sample(d));
                    assert_eq!((ma.mask.to_bits(), ma.emit.to_bits()), (mb.mask.to_bits(), mb.emit.to_bits()), "light {i} ({shape}): the shape at {d:?}, {ma:?} against {mb:?}");
                }
            }
        }
    }

    /// D17 (H8's fix round 1): what hangs on a light reads the light, its aim
    /// and its wear as clamp() holds them: the softness of the doors'
    /// shadows, the level a window filled with sky shows the sky at, the
    /// face's yaw, pitch, grid and doors, and the wear's three amounts.
    /// `Aim::new` and `Imperfections::new` held the aim's and the wear's
    /// fields by hand with clamp()'s own ranges and NaN rule, so for these
    /// two blocks raw and held read alike either way (the tie is
    /// `the_aim_and_the_wear_take_every_value_clamp_keeps`); the light's own
    /// softness and level did not.
    #[test]
    fn a_lights_aim_and_wear_read_as_clamp_holds_them() {
        let wide = AimParams { yaw_deg: 130.0, pitch_deg: f32::NEG_INFINITY, grid: 3.0, barn_doors: [-5.0, 200.0, f32::NAN, 40.0] };
        let mild = AimParams { yaw_deg: 9.0, pitch_deg: f32::NAN, grid: 0.2, barn_doors: [25.0, f32::NAN, -10.0, 140.0] };
        let worn = ImperfectionParams { wrinkle: 3.0, dust: f32::NAN, weave: 1.5, seed: 4 };
        let window = GoboParams { kind: "window".to_string(), fill_sky: true, ..GoboParams::default() };
        let base = LightParams { width_deg: 40.0, height_deg: 30.0, softness: f32::NAN, intensity_ev: f32::NAN, ..LightParams::default() };
        let lights = [
            LightParams { aim: Some(mild.clone()), imperfections: Some(worn.clone()), ..base.clone() },
            LightParams { aim: Some(wide.clone()), ..base.clone() },
            LightParams { gobo: Some(window), aim: Some(mild.clone()), ..base.clone() },
            LightParams { shape: "scrim".to_string(), width_deg: 150.0, aim: Some(mild.clone()), imperfections: Some(worn.clone()), ..base.clone() },
        ];
        let images = ImageSet::default();
        for (i, raw) in lights.iter().enumerate() {
            let clamped = held(raw);
            let (a, b) = (LightFx::new(raw, &images), LightFx::new(&clamped, &images));
            let (before, after, sky) = (Vec3f::all(0.25), vec3f(2.0, 1.5, 1.0), vec3f(0.3, 0.5, 0.9));
            for d in directions() {
                same(a.apply(d, before, after), b.apply(d, before, after), format_args!("light {i}: what passes its extras at {d:?}"));
                same(a.window(d, 0.5, before, &|_| sky), b.window(d, 0.5, before, &|_| sky), format_args!("light {i}: its window at {d:?}"));
            }
        }
        // The two blocks' own readers, handed the face as `LightFx` hands it.
        let (frame, sx, half) = face_axes(&held(&base));
        for (j, raw) in [wide, mild].iter().enumerate() {
            let clamped = held(&LightParams { aim: Some(raw.clone()), ..base.clone() }).aim.unwrap();
            let make = |a: &AimParams| Aim::new(a, frame.center, frame.right * sx, frame.up, half, 0.2);
            let (a, b) = (make(raw), make(&clamped));
            assert_eq!(format!("{a:?}"), format!("{b:?}"), "aim {j}");
            let (Some(a), Some(b)) = (a, b) else { continue };
            for d in directions() {
                for q in [vec2f(0.0, 0.0), vec2f(0.3, -0.2), vec2f(-0.35, 0.25)] {
                    assert_eq!(a.transmission(d, q).to_bits(), b.transmission(d, q).to_bits(), "aim {j} at {d:?}, {q:?}");
                }
            }
        }
        let clamped = held(&LightParams { imperfections: Some(worn.clone()), ..base.clone() }).imperfections.unwrap();
        let (a, b) = (Imperfections::new(&worn, half).unwrap(), Imperfections::new(&clamped, half).unwrap());
        assert_eq!(format!("{a:?}"), format!("{b:?}"), "the wear");
        for u in 0..21 {
            for v in 0..21 {
                let q = vec2f(-half.x + 0.1 * half.x * u as f32, -half.y + 0.1 * half.y * v as f32);
                assert_eq!(a.factor(q).to_bits(), b.factor(q).to_bits(), "the wear at {q:?}");
            }
        }
    }

    /// D17 (H8's fix round 1, the review's spec issue): the aim's and the
    /// wear's readers take every value clamp() keeps. At each end of each
    /// field's range, as clamp() is probed to hold it (what it keeps of -1e9
    /// and 1e9), a step inside reads otherwise than the end. A reader that
    /// held a field inside a range of its own, as `Aim::new` and
    /// `Imperfections::new` did with clamp()'s ranges written again, reads
    /// the end and the step alike once `clamp_fields` alone is widened, so
    /// this ties the two to it the way `ranges.rs` ties the panel's sliders.
    #[test]
    fn the_aim_and_the_wear_take_every_value_clamp_keeps() {
        let base = LightParams { width_deg: 40.0, height_deg: 30.0, ..LightParams::default() };
        let (frame, sx, half) = face_axes(&held(&base));
        // clamp()'s range of a field of `light`, written through `field`.
        let range_of = |field: &dyn Fn(&mut LightParams) -> &mut f32| {
            let mut light = LightParams { aim: Some(AimParams::default()), imperfections: Some(ImperfectionParams::default()), ..base.clone() };
            let mut ends = [-1.0e9f32, 1.0e9].map(|v| {
                *field(&mut light) = v;
                *field(&mut held(&light))
            });
            ends.sort_by(f32::total_cmp);
            ends
        };
        let ends_and_steps = |[lo, hi]: [f32; 2]| {
            let step = 1.0e-3 * (hi - lo);
            [(lo, lo + step), (hi, hi - step)]
        };
        type AimField = fn(&mut AimParams) -> &mut f32;
        let aim_fields: [(&str, AimField); 7] = [
            ("yaw_deg", |a| &mut a.yaw_deg),
            ("pitch_deg", |a| &mut a.pitch_deg),
            ("grid", |a| &mut a.grid),
            ("barn_doors[0]", |a| &mut a.barn_doors[0]),
            ("barn_doors[1]", |a| &mut a.barn_doors[1]),
            ("barn_doors[2]", |a| &mut a.barn_doors[2]),
            ("barn_doors[3]", |a| &mut a.barn_doors[3]),
        ];
        let mid = AimParams { yaw_deg: 10.0, pitch_deg: 5.0, grid: 0.3, barn_doors: [20.0; 4] };
        for (name, field) in aim_fields {
            let range = range_of(&|l: &mut LightParams| field(l.aim.as_mut().unwrap()));
            let aim = |v: f32| {
                let mut a = mid.clone();
                *field(&mut a) = v;
                format!("{:?}", Aim::new(&a, frame.center, frame.right * sx, frame.up, half, 0.2))
            };
            for (end, step) in ends_and_steps(range) {
                assert_ne!(aim(end), aim(step), "Aim::new reads {name} {end} as {step}: it holds the field inside clamp()'s {range:?}");
            }
        }
        type WearField = fn(&mut ImperfectionParams) -> &mut f32;
        let wear_fields: [(&str, WearField); 3] = [("wrinkle", |p| &mut p.wrinkle), ("dust", |p| &mut p.dust), ("weave", |p| &mut p.weave)];
        let mid = ImperfectionParams { wrinkle: 0.4, dust: 0.3, weave: 0.2, seed: 5 };
        for (name, field) in wear_fields {
            let range = range_of(&|l: &mut LightParams| field(l.imperfections.as_mut().unwrap()));
            let wear = |v: f32| {
                let mut p = mid.clone();
                *field(&mut p) = v;
                format!("{:?}", Imperfections::new(&p, half))
            };
            for (end, step) in ends_and_steps(range) {
                assert_ne!(wear(end), wear(step), "Imperfections::new reads {name} {end} as {step}: it holds the field inside clamp()'s {range:?}");
            }
        }
    }

    /// D17 (H8's fix round 1): plan 1a's sky layers read their blocks as
    /// clamp() holds them: the atmosphere and the sun disc, the sun's date,
    /// the night sky and the studio's backdrop. The night takes the
    /// latitude and the solar hour as numbers, held (`Env` passes them so).
    #[test]
    fn the_sky_layers_and_the_backdrop_read_as_clamp_holds_them() {
        let mut raw = HdriParams::default();
        raw.sky.atmosphere = AtmosphereParams { haze: f32::INFINITY, air: f32::NAN, ozone: -1.0, ground_color: [f32::NAN, 2.0, -1.0], stratosphere: None, aerosol: None, haze_top_m: None, viewer_height_m: Some(f32::NAN), multiple_scattering: None, haze_multiple_scattering: None };
        raw.sky.sun_disc = SunDiscParams { size_deg: f32::INFINITY, softness: f32::NEG_INFINITY, ..SunDiscParams::default() };
        raw.sky.sun.month = 2;
        raw.sky.sun.day = 31;
        raw.sky.sun.hour = f32::NAN;
        raw.sky.night = NightParams {
            stars: f32::INFINITY,
            star_brightness: f32::NAN,
            moon: true,
            moon_elevation_deg: f32::NAN,
            moon_azimuth_deg: 200.0,
            moon_size_deg: f32::INFINITY,
            moon_brightness: f32::NAN,
            glow_color: [f32::NAN, 0.5, -1.0],
            glow_strength: f32::INFINITY,
            milky_way: Some(MilkyWayParams { on: true, strength: f32::INFINITY, turn_deg: f32::NAN, tilt_deg: 200.0, core: f32::NAN, dust: -1.0 }),
            nebulas: Some(NebulaParams { on: true, amount: f32::NAN, size: f32::INFINITY, brightness: -1.0, realism: 2.0, seed: 3 }),
            aurora: Some(AuroraParams { on: true, strength: f32::INFINITY, color: "Storm ".to_string(), mix: [f32::NAN; 3], direction_deg: f32::NAN, height_deg: 500.0, width_deg: f32::NEG_INFINITY, folds: f32::NAN, rays: 7.0, seed: 1 }),
            light_pollution: Some(LightPollutionParams { on: true, strength: f32::INFINITY, azimuth_deg: f32::NAN, distance_km: -4.0, lamps: f32::NAN, radius_km: Some(f32::NAN), led_kelvin: Some(f32::NAN) }),
            star_grain: None,
            space_nebula: None,
        };
        raw.studio = StudioParams { top: [f32::NAN, 20.0, -1.0], horizon: [0.5, f32::INFINITY, 0.2], floor: [0.1; 3], horizon_softness: f32::NAN, room: None, cathedral: None };
        let mut clamped = raw.clone();
        clamped.clamp();
        let (sa, sb) = (sun_direction(&raw.sky.sun), sun_direction(&clamped.sky.sun));
        same(sa, sb, format_args!("the sun of February 31 at hour {}", raw.sky.sun.hour));
        let sun = dir_from_az_el(150.0, 25.0);
        let atmosphere = |p: &HdriParams| Atmosphere::new(sun, &p.sky.atmosphere, &p.sky.sun_disc);
        let (aa, ab) = (atmosphere(&raw), atmosphere(&clamped));
        let night = |p: &HdriParams| NightSky::new(&p.sky.night, 7, dir_from_az_el(200.0, -30.0), 22.0, clamped.sky.sun.latitude);
        let (na, nb) = (night(&raw), night(&clamped));
        let (ba, bb) = (Studio::new(&raw.studio, &[]), Studio::new(&clamped.studio, &[]));
        for d in directions() {
            same(aa.sky(d), ab.sky(d), format_args!("the sky at {d:?}"));
            same(aa.sun_disc(d), ab.sun_disc(d), format_args!("the sun's disc at {d:?}"));
            for (what, a, b) in [("stars", na.stars(d), nb.stars(d)), ("moon", na.moon(d), nb.moon(d)), ("glow", na.glow(d), nb.glow(d)), ("deep sky", na.deep_sky(d, 0.0), nb.deep_sky(d, 0.0)), ("aurora", na.aurora(d, 0.0), nb.aurora(d, 0.0))] {
                same(a, b, format_args!("the night's {what} at {d:?}"));
            }
            same(ba.backdrop(d), bb.backdrop(d), format_args!("the backdrop at {d:?}"));
        }
    }

    /// L:231: the cloud deck, a base image and the weather.
    #[test]
    fn the_sky_blocks_read_as_clamp_holds_them() {
        let mut raw = HdriParams::default();
        raw.sky.clouds = CloudParams { coverage: f32::INFINITY, sharpness: f32::NAN, scale: f32::NAN, altitude_m: f32::INFINITY, cirrus: -2.0 };
        raw.sky.weather = Some(WeatherParams { fog: f32::INFINITY, rain: f32::NAN, wet_ground: 3.0, ..WeatherParams::default() });
        raw.base_image = Some(BaseImageParams {
            key: "pano".to_string(),
            yaw_deg: f32::NAN,
            ev: f32::INFINITY,
            horizon_deg: 90.0,
            feather_deg: f32::NAN,
            sky_key: f32::INFINITY,
            replace_sky: true,
            ..BaseImageParams::default()
        });
        let mut clamped = raw.clone();
        clamped.clamp();
        let sun = vec3f(0.3, 0.5, -0.8).normalize();
        let (a, b) = (CloudLayer::new(&raw.sky.clouds, 7, sun).unwrap(), CloudLayer::new(&clamped.sky.clouds, 7, sun).unwrap());
        let mut images = ImageSet::default();
        images.insert("pano", EnvMap::from_fn(64, |d| [0.4 + 0.5 * d[1].max(0.0), 0.3, 0.6 + 0.2 * d[0]]));
        let base = |p: &HdriParams| BaseImage::new(p.base_image.as_ref().unwrap(), &images, Some(2.0)).unwrap();
        let (ia, ib) = (base(&raw), base(&clamped));
        for d in directions() {
            assert_eq!(format!("{:?}", a.sample(d)), format!("{:?}", b.sample(d)), "the deck at {d:?}");
            assert_eq!(ia.compose(d, Vec3f::all(0.5)), ib.compose(d, Vec3f::all(0.5)), "the base image at {d:?}");
        }
        assert_eq!(effects(raw.sky.weather.as_ref().unwrap()), effects(clamped.sky.weather.as_ref().unwrap()));
    }
}
