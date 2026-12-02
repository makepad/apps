//! The city's knobs (`scene_params`): the skyline's lit windows, its glow and haze, its lamps' colour and how many
//! burn by day, and, where the near buildings stand, theirs. The skyline's values are its own settings by their keys
//! (`SkylineParams::settings`, a key the block lacks being the skyline's default, which the app's test holds against
//! makepad_skyline's table), the buildings' their block's fields. It applies wherever the skyline or the buildings
//! are on.

use crate::params::{HdriParams, SkylineParams, BUILDINGS_HEIGHT_RANGE};
use crate::scene_params::{number, outdoors, Scene, SceneParam};

fn skyline(p: &HdriParams) -> Option<&SkylineParams> {
    p.skyline.as_ref().filter(|s| s.on && outdoors(p))
}

fn skyline_mut(p: &mut HdriParams) -> Option<&mut SkylineParams> {
    if skyline(p).is_none() {
        return None;
    }
    p.skyline.as_mut()
}

/// A skyline setting as stored: `v` to `decimals` places in f64 (0.6, not 0.6000000238), or no key for None.
pub fn store(settings: &mut std::collections::HashMap<String, f64>, key: &str, v: Option<f32>, decimals: i32) {
    match v {
        Some(v) => {
            let k = 10f64.powi(decimals);
            settings.insert(key.to_string(), (v as f64 * k).round() / k);
        }
        None => {
            settings.remove(key);
        }
    }
}

/// A knob over one of the skyline's own settings by its key (makepad_skyline::PARAMS: its range, step and default).
macro_rules! skyline_setting {
    ($key:literal, $setting:literal, $label:literal, $tip:literal, $range:expr, $step:literal, $default:literal, $precision:literal) => {
        SceneParam {
            key: $key,
            label: $label,
            tip: $tip,
            knob: number($range, $step, $default, $precision),
            shows: |p| skyline(p).is_some(),
            get: |p| skyline(p).and_then(|s| s.settings.get($setting)).map_or($default, |v| *v as f32),
            set: |p, v| {
                if let Some(s) = skyline_mut(p) {
                    store(&mut s.settings, $setting, v, $precision);
                }
            },
        }
    };
}

/// A knob over one of the near buildings' numbers (`BuildingsParams::default()`'s is its default).
macro_rules! buildings_number {
    ($key:literal, $label:literal, $tip:literal, $range:expr, $step:literal, $default:literal, $precision:literal, $field:ident) => {
        SceneParam {
            key: $key,
            label: $label,
            tip: $tip,
            knob: number($range, $step, $default, $precision),
            shows: |p| p.buildings.as_ref().is_some_and(|b| b.on),
            get: |p| p.buildings.as_ref().filter(|b| b.on).map_or($default, |b| b.$field),
            set: |p, v| {
                if let Some(b) = p.buildings.as_mut().filter(|b| b.on) {
                    b.$field = v.unwrap_or($default);
                }
            },
        }
    };
}

/// The setting keys the city's knobs name, with their (min, max, step, default), for the app's test against the
/// skyline's own table.
pub const SKYLINE_KEYS: &[(&str, (f32, f32, f32, f32))] =
    &[("win_d", (0.0, 1.0, 0.01, 0.45)), ("glow", (0.0, 2.0, 0.01, 0.5)), ("haze", (0.0, 1.0, 0.01, 0.5)), ("temp", (1800.0, 9000.0, 50.0, 3200.0)), ("lights", (0.0, 10.0, 0.1, 3.0))];

pub const SCENE: Scene = Scene {
    key: "city",
    label: "City",
    applies: |p| skyline(p).is_some() || p.buildings.as_ref().is_some_and(|b| b.on),
    params: &[
        skyline_setting!("lit_windows", "win_d", "Lit windows", "The share of the city's windows lit at night", (0.0, 1.0), 0.01, 0.45, 2),
        skyline_setting!("lights", "lights", "City lights", "How bright the city's lights are", (0.0, 10.0), 0.1, 3.0, 1),
        skyline_setting!("temp", "temp", "Colour temperature (K)", "The colour of the city's lights, in kelvin: lower is warmer", (1800.0, 9000.0), 50.0, 3200.0, 0),
        skyline_setting!("glow", "glow", "City glow", "The glow of the city's light on the air over it", (0.0, 2.0), 0.01, 0.5, 2),
        skyline_setting!("haze", "haze", "Haze", "The haze between you and the far city", (0.0, 1.0), 0.01, 0.5, 2),
        SceneParam {
            key: "by_day",
            label: "Lights by day",
            tip: "The share of the city's lights kept on by day",
            knob: number((0.0, 1.0), 0.01, 0.0, 2),
            shows: |p| skyline(p).is_some(),
            get: |p| skyline(p).map_or(0.0, |s| s.lights_by_day),
            set: |p, v| {
                if let Some(s) = skyline_mut(p) {
                    s.lights_by_day = v.unwrap_or(0.0);
                }
            },
        },
        buildings_number!("rooms_lit", "Rooms lit", "The share of the near buildings' rooms whose lamps are on (offices by day too)", (0.0, 1.0), 0.01, 0.25, 2, lit_windows),
        buildings_number!("density", "Built lots", "The share of the near lots built (the rest open plots, yards and squares)", (0.0, 1.0), 0.01, 0.85, 2, density),
        buildings_number!("storeys", "Storeys", "The storeys of a mid-rise block; the towers toward downtown scale with it", BUILDINGS_HEIGHT_RANGE, 0.5, 7.0, 1, height),
        buildings_number!("wear", "Wear", "Streaks from roofs and sills, grime low on walls, worn streets", (0.0, 1.0), 0.01, 0.35, 2, wear),
    ],
};
