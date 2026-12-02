//! The knobs every outdoor map, every studio and every space map shares (`scene_params`), last in the list so a
//! place's own fold comes first: the sky's haze, wet ground and fog; a studio's key light and its floor's gloss; the
//! first body of a space map and its nebula. Each reads and writes the settings' own fields. Every body of a space
//! map has its own copy of one more table (`BODY_PARAMS`): the Place inspector lists the bodies with it, one fold per
//! body.

use crate::params::{
    BackdropKind, BlackHoleParams, GasGiantParams, HdriParams, LightParams, Mode, RingParams, RockyMoonParams, SkyBodyParams, StarParams, WeatherParams, WorldParams, BLACK_HOLE_SIZE_RANGE,
    BLACK_HOLE_TILT_RANGE, GAS_GIANT_BANDS_RANGE, GAS_GIANT_STYLE_NAMES, KELVIN_DEFAULT, KELVIN_RANGE, ROCKY_CRATERS_RANGE, ROCKY_MARIA_RANGE, SKY_BODY_KIND_NAMES, SKY_BODY_SIZE_RANGE,
    SPACE_NEBULA_LEVEL_RANGE, STAR_IRRADIANCE_RANGE, STAR_KELVIN_RANGE, STAR_SIZE_RANGE, WORLD_CLOUDS_RANGE, WORLD_LAND_RANGE,
};
use crate::scene_params::{always, number, outdoors, room, room_mut, Knob, Scene, SceneParam};

/// A knob over one of the weather's numbers: None (no weather) reads 0, and a value over 0 puts in a clear weather
/// holding it.
macro_rules! weather_number {
    ($key:literal, $label:literal, $tip:literal, $field:ident) => {
        SceneParam {
            key: $key,
            label: $label,
            tip: $tip,
            knob: number((0.0, 1.0), 0.01, 0.0, 2),
            shows: always,
            get: |p| p.sky.weather.as_ref().map_or(0.0, |w| w.$field),
            set: |p, v| {
                let v = v.unwrap_or(0.0);
                match p.sky.weather.as_mut() {
                    Some(w) => w.$field = v,
                    None if v > 0.0 => p.sky.weather = Some(WeatherParams { $field: v, ..WeatherParams::default() }),
                    None => {}
                }
            },
        }
    };
}

/// The wet ground below the horizon (the Weather panel's): the sky's, and the runway's, whose owner named it.
pub const WET_GROUND: SceneParam = weather_number!("wet", "Wet ground", "Wet ground after rain: a mirror of the sky with puddles. 0 = dry", wet_ground);

pub const SKY: Scene = Scene {
    key: "sky",
    label: "Sky",
    // (not in open space, which has no air)
    applies: |p| outdoors(p) && p.sky.open_space != Some(true),
    params: &[
        SceneParam {
            key: "haze",
            label: "Haze",
            tip: "The air's haze (aerosol): 1 = a clear day, 3 = a hazy one",
            knob: number((0.0, 10.0), 0.01, 1.0, 2),
            shows: always,
            get: |p| p.sky.atmosphere.haze,
            set: |p, v| p.sky.atmosphere.haze = v.unwrap_or(1.0),
        },
        WET_GROUND,
        weather_number!("fog", "Fog", "A fog's veil: 0.05 whitens the horizon, 0.7 hides the sky", fog),
    ],
};

/// The studio's key light: the first light ticked Key.
fn key(p: &HdriParams) -> Option<&LightParams> {
    p.lights.iter().find(|l| l.key)
}

fn key_mut(p: &mut HdriParams) -> Option<&mut LightParams> {
    p.lights.iter_mut().find(|l| l.key)
}

pub const STUDIO: Scene = Scene {
    key: "studio",
    label: "Studio",
    applies: |p| p.mode() == Mode::Studio && p.backdrop_kind() != BackdropKind::Cathedral,
    params: &[
        SceneParam {
            key: "key_ev",
            label: "Key light (EV)",
            tip: "How bright the key light is, in stops (the light ticked Key in its own inspector)",
            // on 0.001 EV: Hangar at night's key is its high-bays' 9.5 + HIGH_BAY_FACE_EV (4.956)
            knob: number((-10.0, 20.0), 0.001, 3.0, 3),
            shows: |p| key(p).is_some(),
            get: |p| key(p).map_or(3.0, |l| l.intensity_ev),
            set: |p, v| {
                if let Some(l) = key_mut(p) {
                    l.intensity_ev = v.unwrap_or(3.0);
                }
            },
        },
        SceneParam {
            key: "key_kelvin",
            label: "Key colour (K)",
            tip: "The key light's colour temperature, in kelvin: 3200 = tungsten, 5600 = daylight",
            knob: number(KELVIN_RANGE, 50.0, KELVIN_DEFAULT, 0),
            shows: |p| key(p).is_some(),
            get: |p| key(p).map_or(KELVIN_DEFAULT, |l| l.kelvin),
            set: |p, v| {
                if let Some(l) = key_mut(p) {
                    l.kelvin = v.unwrap_or(KELVIN_DEFAULT);
                }
            },
        },
        SceneParam {
            key: "floor_gloss",
            label: "Floor gloss",
            tip: "How much the room's floor mirrors: 0 = matte, 1 = polished",
            knob: number((0.0, 1.0), 0.01, 0.3, 2),
            shows: |p| room(p).is_some(),
            get: |p| room(p).map_or(0.3, |r| r.floor_gloss),
            set: |p, v| {
                if let Some(r) = room_mut(p) {
                    r.floor_gloss = v.unwrap_or(0.3);
                }
            },
        },
    ],
};

/// The space map's first body.
fn body(p: &HdriParams) -> Option<&SkyBodyParams> {
    p.sky.bodies.as_ref()?.first()
}

fn body_mut(p: &mut HdriParams) -> Option<&mut SkyBodyParams> {
    p.sky.bodies.as_mut()?.first_mut()
}

/// A knob over one of the first body's numbers.
macro_rules! body_number {
    ($key:literal, $label:literal, $tip:literal, $range:expr, $default:literal, $field:ident) => {
        SceneParam {
            key: $key,
            label: $label,
            tip: $tip,
            knob: number($range, 0.01, $default, 2),
            shows: |p| body(p).is_some(),
            get: |p| body(p).map_or($default, |b| b.$field),
            set: |p, v| {
                if let Some(b) = body_mut(p) {
                    b.$field = v.unwrap_or($default);
                }
            },
        }
    };
}

/// The SPACE knobs over the first body: the Place inspector shows that body in its list of bodies (`BODY_PARAMS`)
/// instead, so it leaves these rows out; the assistant's set_scene keeps them.
pub const SPACE_FIRST_BODY_KEYS: &[&str] = &["body_size", "body_height", "body_toward"];

pub const SPACE: Scene = Scene {
    key: "space",
    label: "Space",
    applies: |p| {
        p.mode() == Mode::Sky
            && (p.sky.open_space == Some(true) || p.sky.bodies.as_ref().is_some_and(|b| !b.is_empty()) || p.sky.night.space_nebula.as_ref().is_some_and(|n| n.on))
    },
    params: &[
        body_number!("body_size", "Body size (°)", "How wide the first body (the planet, the star, the hole) stands across its equator, in degrees", SKY_BODY_SIZE_RANGE, 20.0, size_deg),
        body_number!("body_height", "Body height (°)", "How high the first body stands over the horizon, in degrees", (-90.0, 90.0), 20.0, elevation_deg),
        body_number!("body_toward", "Body toward (°)", "The first body's direction, in degrees: 0 = north, 90 = east", (0.0, 359.9), 0.0, azimuth_deg),
        SceneParam {
            key: "nebula",
            label: "Nebula (EV)",
            tip: "How bright the nebula round you is, in stops over its own level",
            knob: number(SPACE_NEBULA_LEVEL_RANGE, 0.1, 0.0, 1),
            shows: |p| p.sky.night.space_nebula.as_ref().is_some_and(|n| n.on),
            get: |p| p.sky.night.space_nebula.as_ref().map_or(0.0, |n| n.level_ev),
            set: |p, v| {
                if let Some(n) = p.sky.night.space_nebula.as_mut() {
                    n.level_ev = v.unwrap_or(0.0);
                }
            },
        },
    ],
};

/// One knob of a body in the space map's list (`SkyParams::bodies`): as a `SceneParam`, but over one body, so the
/// same table serves every body of the list. `get` reads a number, a choice's index or a toggle's 0 or 1; `set`
/// writes a value held to the knob (None: its default). A kind's own block that is None reads its defaults, and a
/// write that changes nothing writes nothing (`set_body_value`), so a list nobody touched keeps its JSON.
#[derive(Clone, Copy)]
pub struct BodyParam {
    pub key: &'static str,
    pub label: &'static str,
    pub tip: &'static str,
    pub knob: Knob,
    /// Whether the knob acts on this body (a kind's own knobs show for that kind only).
    pub shows: fn(&SkyBodyParams) -> bool,
    pub get: fn(&SkyBodyParams) -> f32,
    pub set: fn(&mut SkyBodyParams, Option<f32>),
}

/// The words the panel shows for SKY_BODY_KIND_NAMES and GAS_GIANT_STYLE_NAMES, in their order.
pub const SKY_BODY_KIND_LABELS: &[&str] = &["Gas giant", "Star", "Rocky moon", "Earthlike world", "Black hole"];
const GAS_GIANT_STYLE_LABELS: &[&str] = &["Jupiter", "Saturn", "Ice giant"];

/// The body's kind as an index of SKY_BODY_KIND_NAMES (one the list does not know reads as the first, as clamp()
/// takes it).
pub fn kind_index(b: &SkyBodyParams) -> usize {
    SKY_BODY_KIND_NAMES.iter().position(|k| *k == b.kind).unwrap_or(0)
}

fn is_kind(b: &SkyBodyParams, kind: &str) -> bool {
    SKY_BODY_KIND_NAMES[kind_index(b)] == kind
}

/// Whether a body's size knob is the general one (a giant, a moon, a world: SKY_BODY_SIZE_RANGE); a star's and a black
/// hole's have their own ranges.
fn general_size(b: &SkyBodyParams) -> bool {
    !is_kind(b, "star") && !is_kind(b, "black hole")
}

/// A knob over one of a body's own numbers.
macro_rules! own_number {
    ($key:literal, $label:literal, $tip:literal, ($range:expr, $step:literal, $default:literal, $precision:literal), $shows:expr, $field:ident) => {
        BodyParam {
            key: $key,
            label: $label,
            tip: $tip,
            knob: number($range, $step, $default, $precision),
            shows: $shows,
            get: |b| b.$field,
            set: |b, v| b.$field = v.unwrap_or($default),
        }
    };
}

/// A knob over a number of a kind's own block (None reads the block's defaults; a write puts the block in).
macro_rules! block_number {
    ($key:literal, $label:literal, $tip:literal, $kind:literal, $block:ident, $ty:ident, ($range:expr, $step:literal, $default:literal, $precision:literal), $field:ident) => {
        BodyParam {
            key: $key,
            label: $label,
            tip: $tip,
            knob: number($range, $step, $default, $precision),
            shows: |b| is_kind(b, $kind),
            get: |b| b.$block.as_ref().map_or($default, |k| k.$field),
            set: |b, v| b.$block.get_or_insert_with($ty::default).$field = v.unwrap_or($default),
        }
    };
}

/// Every body's knobs, the shared ones first, then each kind's two or three (the space plan's list: kind, place, size,
/// seed and a few knobs for its kind; rings are one toggle on a giant).
pub const BODY_PARAMS: &[BodyParam] = &[
    BodyParam {
        key: "kind",
        label: "Kind",
        tip: "What the body is: a banded gas giant, a star (the first star is the sun), a rocky moon, an earthlike world or a black hole",
        knob: Knob::Choice { names: SKY_BODY_KIND_NAMES, labels: SKY_BODY_KIND_LABELS, default: 0 },
        shows: |_| true,
        get: |b| kind_index(b) as f32,
        set: |b, v| b.kind = SKY_BODY_KIND_NAMES[(v.unwrap_or(0.0) as usize).min(SKY_BODY_KIND_NAMES.len() - 1)].to_string(),
    },
    own_number!("toward", "Toward (°)", "The body's direction, in degrees: 0 = north, 90 = east", ((0.0, 359.9), 0.01, 0.0, 2), |_| true, azimuth_deg),
    own_number!("height", "Height (°)", "How high the body's centre stands over the horizon, in degrees (below 0 under it)", ((-90.0, 90.0), 0.01, 20.0, 2), |_| true, elevation_deg),
    own_number!("size", "Size (°)", "How wide the body stands across its equator, in degrees", (SKY_BODY_SIZE_RANGE, 0.01, 20.0, 2), general_size, size_deg),
    own_number!("star_size", "Size (°)", "How wide the star's disc stands, in degrees (to 20, the sun disc's own top)", (STAR_SIZE_RANGE, 0.01, 20.0, 2), |b| is_kind(b, "star"), size_deg),
    own_number!("hole_size", "Size (°)", "How wide the black hole's shadow stands, in degrees: larger is nearer", (BLACK_HOLE_SIZE_RANGE, 0.01, 20.0, 2), |b| is_kind(b, "black hole"), size_deg),
    BodyParam {
        key: "seed",
        label: "Seed",
        tip: "Picks another layout of its face: bands, storms, craters, continents, spots",
        knob: number((0.0, 65535.0), 1.0, 1.0, 0),
        shows: |_| true,
        get: |b| b.seed as f32,
        set: |b, v| b.seed = v.unwrap_or(1.0) as u32,
    },
    BodyParam {
        key: "style",
        label: "Style",
        tip: "The giant's palette and flow: Jupiter's warm belts, Saturn's soft gold, an ice giant's pale blue",
        knob: Knob::Choice { names: GAS_GIANT_STYLE_NAMES, labels: GAS_GIANT_STYLE_LABELS, default: 0 },
        shows: |b| is_kind(b, "gas giant"),
        get: |b| b.giant.as_ref().map_or(0, |g| GAS_GIANT_STYLE_NAMES.iter().position(|s| *s == g.style).unwrap_or(0)) as f32,
        set: |b, v| b.giant.get_or_insert_with(GasGiantParams::default).style = GAS_GIANT_STYLE_NAMES[(v.unwrap_or(0.0) as usize).min(GAS_GIANT_STYLE_NAMES.len() - 1)].to_string(),
    },
    block_number!("bands", "Bands", "How many bands, times the style's own count", "gas giant", giant, GasGiantParams, (GAS_GIANT_BANDS_RANGE, 0.01, 1.0, 2), bands),
    BodyParam {
        key: "rings",
        label: "Rings",
        tip: "A ring system in the giant's equator, as Saturn's",
        knob: Knob::Toggle { default: false },
        shows: |b| is_kind(b, "gas giant"),
        get: |b| if b.giant.as_ref().is_some_and(|g| g.rings.is_some()) { 1.0 } else { 0.0 },
        set: |b, v| b.giant.get_or_insert_with(GasGiantParams::default).rings = v.filter(|v| *v >= 0.5).map(|_| RingParams::default()),
    },
    block_number!("kelvin", "Colour (K)", "The star's surface temperature: 3000 a red dwarf, 5772 the Sun, 25000 a blue giant", "star", star, StarParams, (STAR_KELVIN_RANGE, 1.0, 5772.0, 0), kelvin),
    block_number!("light", "Light", "The light a surface facing the star receives: 20 is the sun's, at every size", "star", star, StarParams, (STAR_IRRADIANCE_RANGE, 0.1, 20.0, 1), irradiance),
    block_number!("maria", "Maria", "How many dark basins, times the Moon's near side (0 none)", "rocky moon", rocky, RockyMoonParams, (ROCKY_MARIA_RANGE, 0.01, 1.0, 2), maria),
    block_number!("craters", "Craters", "How dense the craters lie, times the Moon's highlands", "rocky moon", rocky, RockyMoonParams, (ROCKY_CRATERS_RANGE, 0.01, 1.0, 2), craters),
    block_number!("land", "Land", "The share of the world's surface that is dry land (Earth's 0.3)", "earthlike world", world, WorldParams, (WORLD_LAND_RANGE, 0.01, 0.3, 2), land),
    block_number!("clouds", "Clouds", "How much of the world the clouds cover", "earthlike world", world, WorldParams, (WORLD_CLOUDS_RANGE, 0.01, 0.5, 2), clouds),
    BodyParam {
        key: "disk",
        label: "Disk",
        tip: "The thin hot disk of gas round the black hole",
        knob: Knob::Toggle { default: true },
        shows: |b| is_kind(b, "black hole"),
        get: |b| if b.hole.as_ref().is_none_or(|h| h.disk) { 1.0 } else { 0.0 },
        set: |b, v| b.hole.get_or_insert_with(BlackHoleParams::default).disk = v.is_none_or(|v| v >= 0.5),
    },
    block_number!("tilt", "Disk tilt (°)", "How the disk is turned toward you: 0 face-on, 90 edge-on", "black hole", hole, BlackHoleParams, (BLACK_HOLE_TILT_RANGE, 0.1, 80.0, 1), tilt_deg),
];

/// Writes knob `param` of body `b`: `v` held to the knob, or None for its default; a value it already reads writes
/// nothing. Returns the value it now reads.
pub fn set_body_value(b: &mut SkyBodyParams, param: &BodyParam, v: Option<f32>) -> f32 {
    let held = v.map_or(param.knob.default_value(), |v| param.knob.hold(v));
    if held != (param.get)(b) {
        (param.set)(b, Some(held).filter(|v| *v != param.knob.default_value()));
    }
    (param.get)(b)
}

/// The list's "+ Body": a body of kind `kind` (an index of SKY_BODY_KIND_NAMES) at the body defaults with its kind's
/// own block, toward `azimuth_deg`, nearer than every other (`order`) and seeded `seed`. A star and a moon start
/// smaller than a planet.
pub fn new_body(kind: usize, azimuth_deg: f32, order: f32, seed: u32) -> SkyBodyParams {
    let kind = SKY_BODY_KIND_NAMES[kind.min(SKY_BODY_KIND_NAMES.len() - 1)];
    let mut b = SkyBodyParams { kind: kind.to_string(), azimuth_deg, order, seed, giant: None, ..SkyBodyParams::default() };
    match kind {
        "gas giant" => b.giant = Some(GasGiantParams::default()),
        "star" => {
            b.star = Some(StarParams::default());
            b.size_deg = 5.0;
        }
        "rocky moon" => {
            b.rocky = Some(RockyMoonParams::default());
            b.size_deg = 6.0;
        }
        "earthlike world" => b.world = Some(WorldParams::default()),
        _ => b.hole = Some(BlackHoleParams::default()),
    }
    b
}
