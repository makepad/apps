//! The yacht's knobs (`scene_params`; the owner, 2026-11-25: "all scenes should have their own set of parameters"):
//! which of its two decks you stand on, whether it is under way and how fast (its wake, yacht/wake.rs), its own lights
//! after dusk and the foredeck's roof lamps (yacht/lights.rs). Each reads and writes the values the yacht's settings
//! already hold: the deck is the props item's shape, under way its wake, the speed the wake's; the two lights' switches
//! are `FloorParams::yacht`. It applies wherever the floor carries a yacht's deck.

use crate::params::{FloorParams, HdriParams, YachtParams, WAKE_SPEED_RANGE};
use crate::scene_params::{always, number, Knob, Scene, SceneParam};

/// The decks the props item may be, in the Deck knob's order, and the panel's words for them.
const DECKS: &[&str] = &["yacht aft deck", "yacht foredeck"];
const DECK_LABELS: &[&str] = &["Aft deck", "Foredeck"];
/// The wake's speed where nothing else says (the presets' 9 m/s, 17.5 knots).
const SPEED_MS: f32 = 9.0;

/// The floor's yacht: the floor when it is on and carries a deck, and which deck (its index in DECKS).
fn yacht(p: &HdriParams) -> Option<(&FloorParams, usize)> {
    let f = p.floor.as_ref().filter(|f| f.on)?;
    let deck = f.props.as_ref()?.items.iter().find_map(|item| DECKS.iter().position(|d| *d == item.shape))?;
    Some((f, deck))
}

fn yacht_mut(p: &mut HdriParams) -> Option<(&mut FloorParams, usize)> {
    let deck = yacht(p)?.1;
    Some((p.floor.as_mut()?, deck))
}

/// The floor the presets give a deck (presets.rs: its eye, its wake, its props item), the template a switch of the
/// deck takes that deck's numbers from.
fn deck_floor(deck: usize, seed: u32) -> FloorParams {
    if deck == 1 { crate::presets::yacht_fore_sea(seed) } else { crate::presets::yacht_sea(seed) }
}

/// Writes one of the lights' switches (None: its default), and no yacht block at all when both are their defaults.
fn set_switch(p: &mut HdriParams, write: fn(&mut YachtParams, Option<bool>), v: Option<f32>) {
    if let Some((f, _)) = yacht_mut(p) {
        let mut y = f.yacht.take().unwrap_or_default();
        write(&mut y, v.map(|v| v >= 0.5));
        f.yacht = Some(y).filter(|y| *y != YachtParams::default());
    }
}

pub const SCENE: Scene = Scene {
    key: "yacht",
    label: "Yacht",
    applies: |p| yacht(p).is_some(),
    params: &[
        SceneParam {
            key: "deck",
            label: "Deck",
            tip: "Where you stand: on the motoryacht's aft deck, the sofa before you and the sea astern, or on the superyacht's foredeck over the bow. The eye's height and the wake follow the deck",
            knob: Knob::Choice { names: DECKS, labels: DECK_LABELS, default: 0 },
            shows: always,
            get: |p| yacht(p).map_or(0.0, |(_, deck)| deck as f32),
            set: |p, v| {
                let to = v.map_or(0, |v| (v.round().max(0.0) as usize).min(DECKS.len() - 1));
                let Some((f, deck)) = yacht_mut(p) else { return };
                if deck == to {
                    return;
                }
                let template = deck_floor(to, f.seed);
                f.eye_m = template.eye_m;
                if let Some(item) = f.props.as_mut().and_then(|props| props.items.iter_mut().find(|item| DECKS.contains(&item.shape.as_str()))) {
                    item.shape = DECKS[to].to_string();
                }
                // (the new deck's wake at the speed the yacht was making)
                if let (Some(wake), Some(new)) = (f.open_sea.as_mut().and_then(|sea| sea.wake.as_mut()), template.open_sea.and_then(|sea| sea.wake)) {
                    *wake = crate::params::WakeParams { speed_ms: wake.speed_ms, ..new };
                }
                let eye = template.eye_m;
                p.sky.atmosphere.viewer_height_m = Some(eye);
            },
        },
        SceneParam {
            key: "under_way",
            label: "Under way",
            tip: "The yacht under way, its wake running from its stern; off: lying still on the sea",
            knob: Knob::Toggle { default: true },
            shows: |p| yacht(p).is_some_and(|(f, _)| f.open_sea.is_some()),
            get: |p| yacht(p).map_or(1.0, |(f, _)| if f.open_sea.as_ref().is_some_and(|sea| sea.wake.is_some()) { 1.0 } else { 0.0 }),
            set: |p, v| {
                let on = v.is_none_or(|v| v >= 0.5);
                let Some((f, deck)) = yacht_mut(p) else { return };
                let template = deck_floor(deck, f.seed).open_sea.and_then(|sea| sea.wake);
                if let Some(sea) = f.open_sea.as_mut() {
                    sea.wake = if on { sea.wake.take().or(template) } else { None };
                }
            },
        },
        SceneParam {
            key: "speed",
            label: "Speed (m/s)",
            tip: "How fast the yacht runs, in metres a second (9 = 17.5 knots); its wake follows",
            knob: number(WAKE_SPEED_RANGE, 0.5, SPEED_MS, 1),
            shows: |p| yacht(p).is_some_and(|(f, _)| f.open_sea.as_ref().is_some_and(|sea| sea.wake.is_some())),
            get: |p| yacht(p).and_then(|(f, _)| f.open_sea.as_ref()?.wake.as_ref().map(|w| w.speed_ms)).unwrap_or(SPEED_MS),
            set: |p, v| {
                if let Some(wake) = yacht_mut(p).and_then(|(f, _)| f.open_sea.as_mut()?.wake.as_mut()) {
                    wake.speed_ms = v.unwrap_or(SPEED_MS);
                }
            },
        },
        SceneParam {
            key: "lights",
            label: "Lights",
            tip: "The yacht's own lights after dusk: its deck lamps, the LED strip and the lights under its hull",
            knob: Knob::Toggle { default: true },
            shows: always,
            get: |p| yacht(p).map_or(1.0, |(f, _)| if f.yacht_lights() { 1.0 } else { 0.0 }),
            set: |p, v| set_switch(p, |y, on| y.lights = on, v),
        },
        SceneParam {
            key: "roof_lamps",
            label: "Roof lamps",
            tip: "Floods and spots on the wheelhouse roof's front lighting the foredeck ahead after dusk",
            knob: Knob::Toggle { default: false },
            shows: |p| yacht(p).is_some_and(|(_, deck)| deck == 1),
            get: |p| yacht(p).map_or(0.0, |(f, _)| if f.yacht_roof_lamps() { 1.0 } else { 0.0 }),
            set: |p, v| set_switch(p, |y, on| y.roof_lamps = on, v),
        },
    ],
};
