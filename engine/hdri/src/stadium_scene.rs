//! The stadium's knobs (`scene_params`): its roofs, floodlights, how lit it is, its crowd, the night's mist and its
//! seed, all over `StadiumParams`' own fields (None at a field's default, as the block always stored them). It applies
//! wherever the stadium is on.

use crate::params::{HdriParams, StadiumParams, STADIUM_FLOODS_NAMES, STADIUM_ROOF_NAMES, STADIUM_SHARE_RANGE};
use crate::scene_params::{always, number, Knob, Scene, SceneParam};

fn stadium(p: &HdriParams) -> Option<&StadiumParams> {
    p.stadium.as_ref().filter(|s| s.on)
}

fn stadium_mut(p: &mut HdriParams) -> Option<&mut StadiumParams> {
    p.stadium.as_mut().filter(|s| s.on)
}

/// A choice's index in `names` for a stored name (loosely, as the stadium reads it), else the first.
fn index(names: &[&str], name: &str) -> f32 {
    names.iter().position(|n| n.eq_ignore_ascii_case(name.trim())).unwrap_or(0) as f32
}

/// A knob over one of the stadium's 0..1 shares (None: its default).
macro_rules! share {
    ($key:literal, $label:literal, $tip:literal, $default:literal, $read:ident, $field:ident) => {
        SceneParam {
            key: $key,
            label: $label,
            tip: $tip,
            knob: number(STADIUM_SHARE_RANGE, 0.01, $default, 2),
            shows: always,
            get: |p| stadium(p).map_or($default, |s| s.$read()),
            set: |p, v| {
                if let Some(s) = stadium_mut(p) {
                    s.$field = v;
                }
            },
        }
    };
}

pub const SCENE: Scene = Scene {
    key: "stadium",
    label: "Stadium",
    applies: |p| stadium(p).is_some(),
    params: &[
        SceneParam {
            key: "roof",
            label: "Roofs",
            tip: "The stands' roofs: a hangar's top swept along each stand, none (open stands under the sky), or those and the hangar's arched roof over the whole bowl",
            knob: Knob::Choice { names: STADIUM_ROOF_NAMES, labels: &["Roofed", "Open", "Arched"], default: 0 },
            shows: always,
            get: |p| stadium(p).map_or(0.0, |s| if s.arched() { 2.0 } else if s.roofed() { 0.0 } else { 1.0 }),
            set: |p, v| {
                if let Some(s) = stadium_mut(p) {
                    s.roof = v.map(|i| STADIUM_ROOF_NAMES[(i.round().max(0.0) as usize).min(STADIUM_ROOF_NAMES.len() - 1)].to_string());
                }
            },
        },
        SceneParam {
            key: "floods",
            label: "Floodlights",
            tip: "The floodlights: four corner masts, a row along each roof's front edge, or off",
            knob: Knob::Choice { names: STADIUM_FLOODS_NAMES, labels: &["Corner masts", "Along the roofs", "Off"], default: 0 },
            shows: always,
            get: |p| stadium(p).map_or(0.0, |s| index(STADIUM_FLOODS_NAMES, s.floods())),
            set: |p, v| {
                if let Some(s) = stadium_mut(p) {
                    s.floods = v.map(|i| STADIUM_FLOODS_NAMES[(i.round().max(0.0) as usize).min(STADIUM_FLOODS_NAMES.len() - 1)].to_string());
                }
            },
        },
        share!("lit", "Lit", "How lit the floodlights, the lamps under the roofs and the LED boards are: 0 = all dark, 1 = a match night", 1.0, lit, lit),
        share!("crowd", "Crowd", "The share of the seats taken: 0 = empty stands, 1 = sold out. People come in groups, the home end fullest", 0.8, occupancy, occupancy),
        share!("mist", "Mist", "The damp night air the floodlights light: 0 = clear air, 0.5 = a light mist, 1 = twice that. After dusk only", 0.5, mist, mist),
        SceneParam {
            key: "seed",
            label: "Seed",
            tip: "Another stadium of the same kind: the seats' wear, who sits where, the fittings' spread",
            knob: number((0.0, 9999.0), 1.0, 7.0, 0),
            shows: always,
            get: |p| stadium(p).map_or(7.0, |s| s.seed() as f32),
            set: |p, v| {
                if let Some(s) = stadium_mut(p) {
                    s.seed = v.map(|v| v.round().max(0.0) as u32);
                }
            },
        },
    ],
};
