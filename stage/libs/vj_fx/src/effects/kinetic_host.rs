//! Kinetic type in a VJ deck: a document with `engine: "kinetic"` names a
//! kit (makepad-kinetic-kits) and keeps the VJ's own text request keys
//! (`text_source`, `pick`, `rss`, `text_file`, ...); the view resolves its
//! words from the text feed and makepad-kinetic-type-live's `KineticHost` draws
//! them on the kit, as it draws Motion's KineticText. `input0: "text"`
//! documents get their text picture from the `text_picture` kit.

use super::doc::{slot_for_place, DialDecl, KIT_MAX_DIALS};
use makepad_widgets::*;

/// Every kinetic kit's BEAT dial: how hard the beat drives the kit (0 no
/// influence of the beat, 1 the full beat). The kit names it `beat_amt`
/// (`beat` is the clock); hosts label it BEAT and the console gives it a
/// control of its own ([`super::view::VjFxView::set_console_beat`]).
pub const BEAT_DIAL: &str = "beat_amt";
pub const BEAT_LABEL: &str = "BEAT";

/// A dial's knob label: its name in capitals, the BEAT dial as BEAT.
pub fn dial_label(name: &str) -> String {
    if name == BEAT_DIAL {
        BEAT_LABEL.to_string()
    } else {
        name.to_uppercase()
    }
}

// A kit carries as many dials as a document declares: the kinetic frame
// holds one per entry of the document's list (view.rs `kinetic_frame`).
const _: () = assert!(KIT_MAX_DIALS == makepad_kinetic_type_live::kit::MAX_DIALS, "a kit's dials and a kinetic document's must be as many");

/// A document's kit (engine `kinetic`): its name, its source and its dials
/// (the kit's, in order, for a console's knobs: dial k on the slot of its
/// place, [`slot_for_place`], so p0 p1 p2 p4 .. p10 and never the host's
/// lever). Plain data, so a document still builds off the UI thread.
#[derive(Clone, Debug)]
pub struct KineticSpec {
    pub kit: String,
    pub source: String,
    pub dials: Vec<DialDecl>,
    /// The form the kit shows first draws through the frame's camera, so
    /// the deck's view gizmo moves it (`KitValues::turns_with_camera`);
    /// what `VjFxView::is_3d` says until the kit's view is made.
    pub turns: bool,
    /// The kit is a flat design (`flat: true`): no view gizmo, no dolly.
    pub flat: bool,
}

impl KineticSpec {
    /// Read a kit's dials through the document VM (a kit that does not
    /// read has none, and turns; the view reports its error when it draws).
    pub fn read(vm: &mut ScriptVm, kit: &str, source: &str) -> Self {
        let values = makepad_kinetic_type_live::kit::load(vm, source, &format!("kinetic/{kit}")).map(|k| k.values).ok();
        let dials = values.as_ref()
            .map(|v| v.dials.iter().take(KIT_MAX_DIALS).enumerate().map(|(k, (name, d))| DialDecl { label: dial_label(name), index: slot_for_place(k), default: *d }).collect())
            .unwrap_or_default();
        let turns = values.as_ref().is_none_or(|v| v.shown_first().turns_with_camera());
        let flat = values.as_ref().is_some_and(|v| v.flat);
        Self { kit: kit.to_string(), source: source.to_string(), dials, turns, flat }
    }
}
