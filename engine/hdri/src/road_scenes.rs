//! The knobs of a road and a runway (`scene_params`), both a Road floor: the runway's lights, size, markings and
//! the ground's wet, and a road's rails, verge, lanes, lamps and curve, over `FloorParams`' own fields through their
//! accessors (None at a field's default, as the block always stored them).

use crate::params::{
    FloorKind, FloorParams, HdriParams, FLOOR_LANES_RANGE, FLOOR_OVERGROWTH_RANGE, ROAD_BESIDE_NAMES, ROAD_CURVE_NAMES,
    ROAD_GUARDRAIL_NAMES, ROAD_WEATHERING_RANGE, RUNWAY_HILL_RANGE, RUNWAY_LETTER_NAMES, RUNWAY_LIGHTS_EV_RANGE, RUNWAY_NUMBER_RANGE,
    RUNWAY_THRESHOLD_RANGE, RUNWAY_WIDTH_RANGE,
};
use crate::scene_params::{always, number, outdoors, Knob, Scene, SceneParam};

/// The Road floor the map draws (on, outdoors).
fn road(p: &HdriParams) -> Option<&FloorParams> {
    p.floor.as_ref().filter(|f| f.on && f.kind() == FloorKind::Road && outdoors(p))
}

fn road_mut(p: &mut HdriParams) -> Option<&mut FloorParams> {
    if road(p).is_none() {
        return None;
    }
    p.floor.as_mut()
}

/// The stored name of choice `v` of `names`.
fn named(names: &[&str], v: f32) -> String {
    names[(v.round().max(0.0) as usize).min(names.len() - 1)].to_string()
}

/// A knob over one of the road's Option numbers (None: its default).
macro_rules! road_number {
    ($key:literal, $label:literal, $tip:literal, $range:expr, $step:literal, $default:literal, $precision:literal, $read:expr, $field:ident) => {
        SceneParam {
            key: $key,
            label: $label,
            tip: $tip,
            knob: number($range, $step, $default, $precision),
            shows: always,
            get: |p| road(p).map_or($default, $read),
            set: |p, v| {
                if let Some(f) = road_mut(p) {
                    f.$field = v;
                }
            },
        }
    };
}

/// A choice over one of the road's Option names (None: the first), read through its typed accessor.
macro_rules! road_choice {
    ($key:literal, $label:literal, $tip:literal, $names:expr, $labels:expr, $read:expr, $field:ident) => {
        SceneParam {
            key: $key,
            label: $label,
            tip: $tip,
            knob: Knob::Choice { names: $names, labels: $labels, default: 0 },
            shows: always,
            get: |p| road(p).map_or(0.0, $read),
            set: |p, v| {
                if let Some(f) = road_mut(p) {
                    f.$field = v.map(|v| named($names, v));
                }
            },
        }
    };
}

const WEATHERING: SceneParam = road_number!(
    "weathering",
    "Weathering",
    "The surface's age: stretches laid at different times, stains, cracks sealed with tar, the paint thin and broken. 0 = new",
    ROAD_WEATHERING_RANGE,
    0.01,
    0.0,
    2,
    |f| f.weathering(),
    weathering
);

pub const RUNWAY: Scene = Scene {
    key: "runway",
    label: "Runway",
    applies: |p| road(p).is_some_and(|f| f.runway()),
    params: &[
        SceneParam {
            key: "lights",
            label: "Runway lights on",
            tip: "The airfield's lights: the runway's and the taxiway's fittings, and after dusk the town's and the signs",
            knob: Knob::Toggle { default: true },
            shows: always,
            get: |p| road(p).map_or(1.0, |f| if f.runway_lights() { 1.0 } else { 0.0 }),
            set: |p, v| {
                if let Some(f) = road_mut(p) {
                    f.runway_lights = v.map(|v| v >= 0.5);
                }
            },
        },
        road_number!("lights_ev", "Lights (EV)", "How bright the runway's lights are, in stops over their own (the town's and the terminal's with them)", RUNWAY_LIGHTS_EV_RANGE, 0.1, 0.0, 1, |f| f.runway_lights_ev(), runway_lights_ev),
        crate::sky_scenes::WET_GROUND,
        road_number!("width", "Width (m)", "The runway's width, in metres (45 for a big airport's)", RUNWAY_WIDTH_RANGE, 0.5, 45.0, 1, |f| f.runway_width(), runway_width_m),
        SceneParam {
            key: "number",
            label: "Number",
            tip: "The runway's number painted at its threshold: its heading in tens of degrees (27 = west)",
            knob: number((RUNWAY_NUMBER_RANGE.0 as f32, RUNWAY_NUMBER_RANGE.1 as f32), 1.0, 27.0, 0),
            shows: always,
            get: |p| road(p).map_or(27.0, |f| f.runway_number() as f32),
            set: |p, v| {
                if let Some(f) = road_mut(p) {
                    f.runway_number = v.map(|v| v.round().max(1.0) as u32);
                }
            },
        },
        road_choice!("letter", "Letter", "The letter under the number, for parallel runways", RUNWAY_LETTER_NAMES, &["None", "Left", "Centre", "Right"], |f| f.runway_letter() as usize as f32, runway_letter),
        road_number!("threshold", "Threshold (m)", "How far past the runway's threshold you stand, in metres; under 0 = before it", RUNWAY_THRESHOLD_RANGE, 1.0, 70.0, 0, |f| f.runway_threshold(), runway_threshold_m),
        road_number!("hill", "Hill (m)", "How high the hill the town climbs past the runway's far end is, in metres: 0 = level land", RUNWAY_HILL_RANGE, 5.0, 200.0, 0, |f| f.runway_hill(), runway_hill_m),
        WEATHERING,
    ],
};

pub const ROAD: Scene = Scene {
    key: "road",
    label: "Road",
    applies: |p| road(p).is_some_and(|f| !f.runway()),
    params: &[
        road_choice!("rails", "Guardrails", "Steel guardrails along the road's sides", ROAD_GUARDRAIL_NAMES, &["None", "Left", "Right", "Both"], |f| f.guardrail() as usize as f32, guardrail),
        road_choice!("verge", "Verge", "What lies along the road: grass, gravel, concrete, sand, or the room's own floor", ROAD_BESIDE_NAMES, &["Grass", "Gravel", "Concrete", "Sand", "Room"], |f| f.beside() as usize as f32, beside),
        SceneParam {
            key: "lanes",
            label: "Lanes",
            tip: "How many lanes the road has",
            knob: number((FLOOR_LANES_RANGE.0 as f32, FLOOR_LANES_RANGE.1 as f32), 1.0, 2.0, 0),
            shows: always,
            get: |p| road(p).map_or(2.0, |f| f.lanes as f32),
            set: |p, v| {
                if let Some(f) = road_mut(p) {
                    f.lanes = v.unwrap_or(2.0).round().max(1.0) as u32;
                }
            },
        },
        road_choice!("curve", "Curve", "Whether the road runs straight or bends left or right ahead", ROAD_CURVE_NAMES, &["Straight", "Left", "Right"], |f| f.curve() as usize as f32, curve),
        WEATHERING,
        road_number!("overgrowth", "Overgrowth", "Grass tufts out of the cracks and seams and over the edge. 0 = none", FLOOR_OVERGROWTH_RANGE, 0.01, 0.0, 2, |f| f.overgrowth(), overgrowth),
    ],
};
