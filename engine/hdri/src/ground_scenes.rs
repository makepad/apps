//! The knobs of the open grounds (`scene_params`): a lake, a desert, snow, mountains and grass, each over the numbers
//! the Floor panel's group of that kind already holds (`FloorParams`' fields, written as they are). Each applies
//! wherever the floor the map draws is of its kind.

use crate::params::{
    FloorKind, FloorParams, HdriParams, FLOOR_DROP_RANGE, FLOOR_DRYNESS_RANGE, FLOOR_DUNES_RANGE, FLOOR_FAR_SHORE_RANGE, FLOOR_GRASS_LENGTH_RANGE,
    FLOOR_LAKE_RIPPLES_RANGE, FLOOR_MOW_STRIPES_RANGE, FLOOR_PITCH_WEAR_RANGE, FLOOR_RIPPLES_RANGE, FLOOR_RUGGEDNESS_RANGE, FLOOR_SHORE_RANGE,
    FLOOR_SNOW_LINE_RANGE, FLOOR_SOFTNESS_RANGE, FLOOR_SPARKLE_RANGE, FLOOR_WIND_RANGE,
};
use crate::scene_params::{always, number, outdoors, Scene, SceneParam};

/// The floor the map draws, if it is of `kind`.
fn ground(p: &HdriParams, kind: FloorKind) -> Option<&FloorParams> {
    p.floor.as_ref().filter(|f| f.on && f.kind() == kind && outdoors(p))
}

/// A knob over one of a kind's plain numbers (`FloorParams::default()`'s is its default).
macro_rules! ground_number {
    ($kind:ident, $key:literal, $label:literal, $tip:literal, $range:expr, $step:literal, $default:literal, $precision:literal, $field:ident) => {
        SceneParam {
            key: $key,
            label: $label,
            tip: $tip,
            knob: number($range, $step, $default, $precision),
            shows: always,
            get: |p| ground(p, FloorKind::$kind).map_or($default, |f| f.$field),
            set: |p, v| {
                if ground(p, FloorKind::$kind).is_some() {
                    if let Some(f) = p.floor.as_mut() {
                        f.$field = v.unwrap_or($default);
                    }
                }
            },
        }
    };
}

pub const LAKE: Scene = Scene {
    key: "lake",
    label: "Lake",
    applies: |p| ground(p, FloorKind::Lake).is_some(),
    params: &[
        ground_number!(Lake, "far_shore", "Far shore (m)", "How far off the lake's far shore lies, in metres (where no skyline stands there)", FLOOR_FAR_SHORE_RANGE, 10.0, 600.0, 0, far_shore_m),
        ground_number!(Lake, "ripples", "Ripples", "The ripples on the water: 0 = a mirror", FLOOR_LAKE_RIPPLES_RANGE, 0.01, 0.3, 2, lake_ripples),
        ground_number!(Lake, "shore", "Shore", "The share of the turn behind you that is land: 0 = a jetty in open water", FLOOR_SHORE_RANGE, 0.01, 0.4, 2, shore),
    ],
};

pub const DESERT: Scene = Scene {
    key: "desert",
    label: "Desert",
    applies: |p| ground(p, FloorKind::Sand).is_some(),
    params: &[
        ground_number!(Sand, "dunes", "Dunes", "How high the dunes stand", FLOOR_DUNES_RANGE, 0.01, 0.4, 2, dunes),
        ground_number!(Sand, "ripples", "Ripples", "How big the wind's ripples in the sand are", FLOOR_RIPPLES_RANGE, 0.01, 0.5, 2, ripples),
    ],
};

pub const SNOW: Scene = Scene {
    key: "snow",
    label: "Snow",
    applies: |p| ground(p, FloorKind::Snow).is_some(),
    params: &[
        ground_number!(Snow, "softness", "Softness", "How the snow lies: 1 = smooth pillows, 0 = ridges the wind carved", FLOOR_SOFTNESS_RANGE, 0.01, 0.6, 2, softness),
        ground_number!(Snow, "sparkle", "Sparkle", "How many glints the snow's crystals throw", FLOOR_SPARKLE_RANGE, 0.01, 0.3, 2, sparkle),
    ],
};

pub const MOUNTAINS: Scene = Scene {
    key: "mountains",
    label: "Mountains",
    applies: |p| ground(p, FloorKind::Mountain).is_some(),
    params: &[
        ground_number!(Mountain, "drop", "Drop (m)", "How far the land falls below the summit you stand on, in metres", FLOOR_DROP_RANGE, 10.0, 800.0, 0, drop_m),
        ground_number!(Mountain, "ruggedness", "Ruggedness", "How rugged the valley below is", FLOOR_RUGGEDNESS_RANGE, 0.01, 0.5, 2, ruggedness),
        ground_number!(Mountain, "snow_line", "Snow line", "The snow line, as a share of the drop", FLOOR_SNOW_LINE_RANGE, 0.01, 0.6, 2, snow_line),
    ],
};

pub const GRASS: Scene = Scene {
    key: "grass",
    label: "Grass",
    applies: |p| ground(p, FloorKind::Grass).is_some(),
    params: &[
        ground_number!(Grass, "length", "Length (m)", "How long the grass grows, in metres", FLOOR_GRASS_LENGTH_RANGE, 0.01, 0.15, 2, grass_length_m),
        ground_number!(Grass, "dryness", "Dryness", "How dry the grass is: 0 = green, 1 = golden with bare soil", FLOOR_DRYNESS_RANGE, 0.01, 0.2, 2, dryness),
        ground_number!(Grass, "wind", "Wind", "The wind in the grass: how far the blades lean, and their sheen", FLOOR_WIND_RANGE, 0.01, 0.3, 2, wind),
        SceneParam {
            key: "mow_stripes",
            label: "Mowing stripes",
            tip: "A football pitch's mowing stripes: 0 = none",
            knob: number(FLOOR_MOW_STRIPES_RANGE, 0.01, 0.0, 2),
            shows: |p| ground(p, FloorKind::Grass).is_some_and(|f| f.is_pitch()),
            get: |p| ground(p, FloorKind::Grass).map_or(0.0, |f| f.mow_stripes()),
            set: |p, v| {
                if let Some(f) = p.floor.as_mut() {
                    f.mow_stripes = v;
                }
            },
        },
        SceneParam {
            key: "pitch_wear",
            label: "Pitch wear",
            tip: "A football pitch's turf worn thin and to soil where play wears it: the goalmouths, corners, touchlines, centre circle",
            knob: number(FLOOR_PITCH_WEAR_RANGE, 0.01, 0.0, 2),
            shows: |p| ground(p, FloorKind::Grass).is_some_and(|f| f.is_pitch()),
            get: |p| ground(p, FloorKind::Grass).map_or(0.0, |f| f.pitch_wear()),
            set: |p, v| {
                if let Some(f) = p.floor.as_mut() {
                    f.pitch_wear = v;
                }
            },
        },
    ],
};
