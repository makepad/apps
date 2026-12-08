//! The cathedral's knobs (`scene_params`): the time of day as the sun's height and direction, where the eye stands,
//! the nave's length and its haze, over `CathedralParams`' own fields within the ranges its `clamped()` keeps. It applies
//! wherever the Backdrop is the cathedral.

use crate::params::{BackdropKind, CathedralParams, HdriParams};
use crate::scene_params::{always, number, Scene, SceneParam};

fn cathedral(p: &HdriParams) -> Option<&CathedralParams> {
    p.studio.cathedral.as_ref().filter(|_| p.backdrop_kind() == BackdropKind::Cathedral)
}

fn cathedral_mut(p: &mut HdriParams) -> Option<&mut CathedralParams> {
    if cathedral(p).is_none() {
        return None;
    }
    p.studio.cathedral.as_mut()
}

/// A knob over one of the cathedral's numbers (its default: `CathedralParams::default()`'s).
macro_rules! nave_number {
    ($key:literal, $label:literal, $tip:literal, $range:expr, $step:literal, $default:literal, $precision:literal, |$c:ident| $place:expr) => {
        SceneParam {
            key: $key,
            label: $label,
            tip: $tip,
            knob: number($range, $step, $default, $precision),
            shows: always,
            get: |p| cathedral(p).map_or($default, |$c| $place),
            set: |p, v| {
                if let Some($c) = cathedral_mut(p) {
                    $place = v.unwrap_or($default);
                }
            },
        }
    };
}

pub const SCENE: Scene = Scene {
    key: "cathedral",
    label: "Cathedral",
    applies: |p| cathedral(p).is_some(),
    params: &[
        nave_number!(
            "sun_height",
            "Sun height (°)",
            "The time of day: how high the morning sun stands over the horizon, in degrees (15 = early, 60 = near noon)",
            (15.0, 60.0),
            0.5,
            28.0,
            1,
            |c| c.sun_elevation_deg
        ),
        nave_number!(
            "sun_toward",
            "Sun toward (°)",
            "Where the sun stands round the nave, in degrees: 0 = beyond the great east window, 90 = square to the nave's side",
            (0.0, 359.5),
            0.5,
            40.0,
            1,
            |c| c.sun_azimuth_deg
        ),
        nave_number!("eye_height", "Eye height (m)", "How high your eye stands over the nave's floor, in metres: 1.6 = standing, up to the gallery and the vault", (0.3, 20.0), 0.1, 1.6, 1, |c| c.eye_m[1]),
        SceneParam {
            key: "bays",
            label: "Bays",
            tip: "How long the nave is, in bays of 6 m",
            knob: number((3.0, 12.0), 1.0, 6.0, 0),
            shows: always,
            get: |p| cathedral(p).map_or(6.0, |c| c.bays as f32),
            set: |p, v| {
                if let Some(c) = cathedral_mut(p) {
                    c.bays = v.unwrap_or(6.0).round().clamp(3.0, 12.0) as u32;
                }
            },
        },
        SceneParam {
            key: "haze",
            label: "Haze",
            tip: "How much dust and incense hangs in the nave's air: 1 = as built, 0 = clean air with no sunbeams, up to 4 = thick incense",
            knob: number((0.0, 4.0), 0.05, 1.0, 2),
            shows: always,
            get: |p| cathedral(p).map_or(1.0, |c| c.haze.unwrap_or(1.0)),
            // None at the default (set_value), so the default nave is today's bit for bit
            set: |p, v| {
                if let Some(c) = cathedral_mut(p) {
                    c.haze = v;
                }
            },
        },
    ],
};
