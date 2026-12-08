//! The tropical beach's knobs (`scene_params`): the sand it is made of, and the settings the Floor panel's Beach
//! group already holds (FloorParams' beach fields, through their own accessors). It applies wherever the floor is a
//! Beach that is on.

use crate::params::{
    BeachSand, FloorKind, FloorParams, HdriParams, BEACH_SAND_LABELS, BEACH_SAND_NAMES, FLOOR_BEACH_WATER_RANGE, FLOOR_BEACH_WIDTH_RANGE,
    FLOOR_BEACH_WIND_RANGE, FLOOR_BEACH_WRACK_RANGE,
};
use crate::scene_params::{always, Knob, Scene, SceneParam};

fn beach(p: &HdriParams) -> Option<&FloorParams> {
    p.floor.as_ref().filter(|f| f.on && f.kind() == FloorKind::Beach)
}

fn beach_mut(p: &mut HdriParams) -> Option<&mut FloorParams> {
    p.floor.as_mut().filter(|f| f.on && f.kind() == FloorKind::Beach)
}

/// A knob over one of the floor's beach numbers (None: its default).
macro_rules! beach_number {
    ($key:literal, $label:literal, $tip:literal, $range:expr, $step:literal, $default:literal, $precision:literal, $read:ident, $field:ident) => {
        SceneParam {
            key: $key,
            label: $label,
            tip: $tip,
            knob: Knob::Number { min: $range.0, max: $range.1, step: $step, default: $default, precision: $precision },
            shows: always,
            get: |p| beach(p).map_or($default, |f| f.$read()),
            set: |p, v| {
                if let Some(f) = beach_mut(p) {
                    f.$field = v;
                }
            },
        }
    };
}

pub const SCENE: Scene = Scene {
    key: "beach",
    label: "Beach",
    applies: |p| beach(p).is_some(),
    params: &[
        SceneParam {
            key: "sand",
            label: "Sand",
            tip: "What the sand is made of: white coral sand (a coral island's), or yellow quartz sand (a mainland beach's golden sand). The wet sand and the shallow water over it follow",
            knob: Knob::Choice { names: BEACH_SAND_NAMES, labels: BEACH_SAND_LABELS, default: 0 },
            shows: always,
            get: |p| beach(p).map_or(0.0, |f| f.beach_sand_kind() as usize as f32),
            set: |p, v| {
                if let Some(f) = beach_mut(p) {
                    f.beach_sand = v.map(|i| BeachSand::ALL[(i.round().max(0.0) as usize).min(BeachSand::ALL.len() - 1)].as_str().to_string());
                }
            },
        },
        beach_number!("from_water", "From the water (m)", "How far up the beach from the water's edge you stand, in metres", FLOOR_BEACH_WATER_RANGE, 0.5, 6.0, 1, beach_water, beach_water_m),
        beach_number!("sea_toward", "Sea toward (°)", "Direction the sea lies from you, in degrees: 0 = north, 90 = east; the island is behind you", (0.0f32, 359.5f32), 0.5, 90.0, 1, beach_heading, beach_heading_deg),
        beach_number!("width", "Beach width (m)", "Width of the beach from the water's edge to where the vegetation starts, in metres", FLOOR_BEACH_WIDTH_RANGE, 0.5, 17.0, 1, beach_width, beach_width_m),
        beach_number!("wrack", "Wrack", "How much the high-tide lines hold: dried seagrass in mats, shells, coral bits and pumice. 0 = a clean beach", FLOOR_BEACH_WRACK_RANGE, 0.01, 0.5, 2, beach_wrack_amount, beach_wrack),
        beach_number!("sea_wind", "Sea wind (m/s)", "Wind over the sea, in metres a second: 0 = a glassy lagoon, 6 = the trade wind, 12 and over = whitecaps everywhere", FLOOR_BEACH_WIND_RANGE, 0.5, 6.0, 1, beach_wind, beach_wind_ms),
    ],
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene_params::{scenes_of, set_value};

    /// The sand's choice: the default is White coral and stores nothing; Yellow quartz stores its name and reads
    /// back; the beach knobs show on a Beach only.
    #[test]
    fn the_sand_choice_stores_only_a_change() {
        let mut p = crate::presets::preset("Tropical beach").unwrap();
        assert_eq!(scenes_of(&p).first().map(|s| s.key), Some("beach"));
        let sand = &SCENE.params[0];
        assert_eq!((sand.get)(&p), 0.0);
        let before = p.to_json();
        set_value(&mut p, sand, Some(1.0));
        assert_eq!(p.floor.as_ref().unwrap().beach_sand.as_deref(), Some("yellow quartz"));
        assert_eq!(p.floor.as_ref().unwrap().beach_sand_kind(), BeachSand::YellowQuartz);
        set_value(&mut p, sand, None);
        assert_eq!(p.to_json(), before, "back to White coral stores nothing");
        let clear = crate::presets::preset("Clear noon").unwrap();
        assert!(scenes_of(&clear).iter().all(|s| s.key != "beach"));
    }
}
