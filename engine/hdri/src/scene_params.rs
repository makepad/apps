//! Per-scene parameters (the owner, 2026-11-25: "all scenes should have their own set of parameters to tweak things
//! like that"): each place declares the knobs that make sense for it as a table, next to its own code (`Scene`,
//! e.g. `beach_scene.rs`), and the app shows every table through one panel and one AI tool, with no per-scene UI code.
//!
//! A knob reads and writes the settings through its own accessors: the value stays in the block it lives in today
//! (`get` / `set`), and a knob over a constant the code hard-codes is an Option field whose None is that constant.
//! `set` with the knob's default (or None) writes None, so a preset nobody touched keeps its JSON, its keys and
//! every pixel. A scene's `applies` reads the settings, never a preset's name, so a person's own file opens the same
//! fold.

use crate::params::{BackdropKind, HdriParams, LightParams, Mode, RoomParams};

/// What a knob is and its range: a number (its slider's range, step, default and shown decimals), a choice (the
/// names the settings store, the words the panel shows, the default's index) or an on/off.
#[derive(Clone, Copy, Debug)]
pub enum Knob {
    Number { min: f32, max: f32, step: f32, default: f32, precision: u8 },
    Choice { names: &'static [&'static str], labels: &'static [&'static str], default: usize },
    Toggle { default: bool },
}

impl Knob {
    /// The knob's default as `SceneParam::get` reads it: the number, the choice's index, a toggle's 0 or 1.
    pub fn default_value(&self) -> f32 {
        match *self {
            Knob::Number { default, .. } => default,
            Knob::Choice { default, .. } => default as f32,
            Knob::Toggle { default } => if default { 1.0 } else { 0.0 },
        }
    }

    /// `v` held to the knob: a number to its range (on its step's grid from min, as the slider snaps), a choice to
    /// a whole index of its list, a toggle to 0 or 1.
    pub fn hold(&self, v: f32) -> f32 {
        match *self {
            Knob::Number { min, max, step, precision, .. } => {
                let v = if v.is_finite() { v.clamp(min, max) } else { self.default_value() };
                // on the step's grid from min, then to the shown decimals in f64, so 0.3 stores as 0.3 and not as
                // the step's f32 multiple 0.29999998
                let x = min as f64 + ((v - min) as f64 / step as f64).round() * step as f64;
                let k = 10f64.powi(precision as i32);
                (((x * k).round() / k) as f32).clamp(min, max)
            }
            Knob::Choice { names, .. } => if v.is_finite() { v.round().clamp(0.0, (names.len() - 1) as f32) } else { self.default_value() },
            Knob::Toggle { .. } => if v >= 0.5 { 1.0 } else { 0.0 },
        }
    }
}

/// One knob of a scene. `get` reads it from the settings (a number, a choice's index, a toggle's 0 or 1); `set`
/// writes a value already held to the knob (`Knob::hold`), and None or the default as no stored value at all.
#[derive(Clone, Copy)]
pub struct SceneParam {
    /// Its key inside the scene: the AI tool's `<scene>.<key>`.
    pub key: &'static str,
    /// The panel's caption.
    pub label: &'static str,
    /// The panel's tip, in plain words.
    pub tip: &'static str,
    pub knob: Knob,
    /// Whether the knob has something to act on in these settings (a room's floodlights where it has some): the
    /// panel shows only these rows and the AI tool takes only these keys. Most knobs show wherever their scene does
    /// (`always`).
    pub shows: fn(&HdriParams) -> bool,
    pub get: fn(&HdriParams) -> f32,
    pub set: fn(&mut HdriParams, Option<f32>),
}

/// A number knob: its range (a clamp() `*_RANGE`), step, default and shown decimals.
pub const fn number(range: (f32, f32), step: f32, default: f32, precision: u8) -> Knob {
    Knob::Number { min: range.0, max: range.1, step, default, precision }
}

/// `SceneParam::shows` for a knob that shows wherever its scene does.
pub fn always(_: &HdriParams) -> bool {
    true
}

/// The map draws its outside: Sky mode, or a studio's room that opens onto it (`HdriParams::is_hybrid`).
pub fn outdoors(p: &HdriParams) -> bool {
    p.mode() == Mode::Sky || p.is_hybrid()
}

/// The studio's room when the map draws it (Studio mode, its Backdrop a room).
pub fn room(p: &HdriParams) -> Option<&RoomParams> {
    p.studio.room.as_ref().filter(|_| p.backdrop_kind() == BackdropKind::Room)
}

pub fn room_mut(p: &mut HdriParams) -> Option<&mut RoomParams> {
    if p.backdrop_kind() != BackdropKind::Room {
        return None;
    }
    p.studio.room.as_mut()
}

/// The map's lights whose names start with one of `prefixes` (a preset's group: "Floodlight", "High-bays", ...).
fn group<'a>(p: &'a HdriParams, prefixes: &'a [&'a str]) -> impl Iterator<Item = &'a LightParams> + 'a {
    p.lights.iter().filter(move |l| prefixes.iter().any(|pre| l.name.starts_with(pre)))
}

/// A light group's toggle: it shows where the map has such lights.
pub fn group_shows(p: &HdriParams, prefixes: &[&str]) -> bool {
    group(p, prefixes).next().is_some()
}

/// A light group's toggle reads on (1) while any of its lights is on.
pub fn group_on(p: &HdriParams, prefixes: &[&str]) -> f32 {
    if group(p, prefixes).any(|l| l.enabled) { 1.0 } else { 0.0 }
}

/// Turns every light of a group on or off (None: on, the toggles' default); nothing else of a light changes.
pub fn set_group(p: &mut HdriParams, prefixes: &[&str], v: Option<f32>) {
    let on = v.is_none_or(|v| v >= 0.5);
    for light in p.lights.iter_mut().filter(|l| prefixes.iter().any(|pre| l.name.starts_with(pre))) {
        light.enabled = on;
    }
}

/// A place and its knobs.
#[derive(Clone, Copy)]
pub struct Scene {
    /// The AI tool's scene key.
    pub key: &'static str,
    /// The panel's fold title and the outliner row's caption.
    pub label: &'static str,
    /// Whether the settings show this place (read from the settings themselves).
    pub applies: fn(&HdriParams) -> bool,
    pub params: &'static [SceneParam],
}

/// Every place's table, the most specific first: a map shows a fold for each one that applies, in this order.
pub const SCENES: &[&Scene] = &[
    &crate::cathedral_scene::SCENE,
    &crate::stadium_scene::SCENE,
    &crate::room_scenes::OFFICE,
    &crate::room_scenes::HANGAR,
    &crate::room_scenes::ROOFTOP,
    &crate::room_scenes::GARAGE,
    &crate::room_scenes::TUNNEL,
    &crate::road_scenes::RUNWAY,
    &crate::road_scenes::ROAD,
    &crate::city_scene::SCENE,
    &crate::beach_scene::SCENE,
    &crate::yacht_scene::SCENE,
    &crate::ground_scenes::LAKE,
    &crate::ground_scenes::DESERT,
    &crate::ground_scenes::SNOW,
    &crate::ground_scenes::MOUNTAINS,
    &crate::ground_scenes::GRASS,
    &crate::sky_scenes::SPACE,
    &crate::sky_scenes::STUDIO,
    &crate::sky_scenes::SKY,
];

/// The scenes `p` shows, the most specific first: those that apply and have a knob with something to act on.
pub fn scenes_of(p: &HdriParams) -> Vec<&'static Scene> {
    SCENES.iter().copied().filter(|scene| (scene.applies)(p) && scene.params.iter().any(|k| (k.shows)(p))).collect()
}

/// The knobs of `scene` that show in `p`, with their index in its table.
pub fn shown_params<'a>(scene: &'a Scene, p: &'a HdriParams) -> impl Iterator<Item = (usize, &'a SceneParam)> + 'a {
    scene.params.iter().enumerate().filter(move |(_, k)| (k.shows)(p))
}

/// A scene and a knob by their keys.
pub fn find(scene: &str, key: &str) -> Option<(&'static Scene, &'static SceneParam)> {
    let s = SCENES.iter().copied().find(|s| s.key == scene)?;
    Some((s, s.params.iter().find(|k| k.key == key)?))
}

/// Writes knob `param` of `p`: `v` held to the knob, or None for its default. A value the knob already reads
/// writes nothing (a preset keeps its JSON as it was), the default writes None (no stored value). Returns the value
/// it now reads.
pub fn set_value(p: &mut HdriParams, param: &SceneParam, v: Option<f32>) -> f32 {
    let held = v.map_or(param.knob.default_value(), |v| param.knob.hold(v));
    if held != (param.get)(p) {
        (param.set)(p, Some(held).filter(|v| *v != param.knob.default_value()));
    }
    (param.get)(p)
}

/// The value as the AI tool and the panel name it: a number, a choice's stored name, true or false.
pub fn shown(param: &SceneParam, v: f32) -> String {
    match param.knob {
        Knob::Number { precision, .. } => format!("{:.*}", precision as usize, v),
        Knob::Choice { names, .. } => names.get(v.round().max(0.0) as usize).copied().unwrap_or(names[0]).to_string(),
        Knob::Toggle { .. } => (v >= 0.5).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presets::{preset, PRESET_NAMES};

    /// Every knob's default reads back where nothing is stored, and writing it (or None) stores nothing: every
    /// preset's settings come out of a write of each of its own knobs' current values unchanged, JSON and all.
    #[test]
    fn writing_a_presets_own_values_changes_nothing() {
        let mut changed = Vec::new();
        for name in PRESET_NAMES {
            let p = preset(name).unwrap();
            for scene in scenes_of(&p) {
                for (_, param) in shown_params(scene, &p) {
                    let mut q = p.clone();
                    let v = (param.get)(&q);
                    set_value(&mut q, param, Some(v));
                    if q.to_json() != p.to_json() {
                        changed.push(format!("{name}: {}.{} at {v}", scene.key, param.key));
                    }
                }
            }
        }
        assert!(changed.is_empty(), "{changed:#?}");
    }

    /// Keys are unique, ranges and choices sane, and every default is a value its knob holds as it is.
    #[test]
    fn every_table_is_well_formed() {
        let mut scenes: Vec<&str> = SCENES.iter().map(|s| s.key).collect();
        scenes.sort();
        scenes.dedup();
        assert_eq!(scenes.len(), SCENES.len(), "scene keys are unique");
        for scene in SCENES {
            assert!(!scene.params.is_empty(), "{}", scene.key);
            let mut keys: Vec<&str> = scene.params.iter().map(|k| k.key).collect();
            keys.sort();
            keys.dedup();
            assert_eq!(keys.len(), scene.params.len(), "{}: knob keys are unique", scene.key);
            for param in scene.params {
                let d = param.knob.default_value();
                assert_eq!(param.knob.hold(d), d, "{}.{}", scene.key, param.key);
                match param.knob {
                    Knob::Number { min, max, step, default, .. } => assert!(min < max && step > 0.0 && (min..=max).contains(&default), "{}.{}", scene.key, param.key),
                    Knob::Choice { names, labels, default } => assert!(names.len() == labels.len() && default < names.len(), "{}.{}", scene.key, param.key),
                    Knob::Toggle { .. } => {}
                }
                assert!(!param.tip.is_empty() && !param.label.is_empty());
            }
        }
    }
}
