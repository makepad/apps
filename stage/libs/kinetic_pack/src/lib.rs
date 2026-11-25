//! The kinetic text pack: the kinetic type kits by name, drawn by
//! makepad-kinetic-type-live, as a [`makepad_content_packs::TextPack`].
//! A host that carries the kits calls [`install`] once at start.

use makepad_content_packs::text::{TextFrame, TextPack, TextView};
use makepad_kinetic_type_live::{FontSource, Karaoke, KineticFrame, KineticHost};
use makepad_widgets::{Cx, Cx2d, DrawPassId, ScriptVm, Texture};
use std::path::PathBuf;
use std::sync::Arc;

/// Install the kinetic text pack (once; later calls do nothing).
pub fn install() {
    makepad_content_packs::install_text(Arc::new(KineticPack));
}

struct KineticPack;

impl TextPack for KineticPack {
    fn name(&self) -> &'static str {
        "kinetic"
    }

    /// A kit's view registers its own shaders when it is made.
    fn script_mod(&self, _vm: &mut ScriptVm) {}

    fn has_kit(&self, name: &str) -> bool {
        makepad_kinetic_kits::kit(name).is_some()
    }

    fn max_dials(&self) -> usize {
        makepad_kinetic_type_live::kit::MAX_DIALS
    }

    fn view(&self, name: &str) -> Box<dyn TextView> {
        let bare = name.strip_prefix("vjfx/").unwrap_or(name);
        Box::new(KitView(match makepad_kinetic_kits::kit(name) {
            Some(source) => KineticHost::new(name, source),
            None => KineticHost::failed(name, format!("no kinetic kit `{bare}` (engine/resources/kits/kinetic)")),
        }))
    }
}

struct KitView(KineticHost);

impl TextView for KitView {
    fn error(&self) -> Option<String> {
        self.0.error().map(str::to_string)
    }

    fn ready(&mut self, cx: &mut Cx) -> bool {
        self.0.view(cx).is_some()
    }

    fn shape_weight(&mut self, cx: &mut Cx) -> Option<f32> {
        self.0.view(cx).and_then(|view| view.values.shape.weight)
    }

    fn set_overlay(&mut self, cx: &mut Cx, overlay: bool) {
        if let Some(view) = self.0.view(cx) {
            view.set_overlay(overlay);
        }
    }

    fn set_axes(&mut self, cx: &mut Cx, weight: Option<f32>, axes: &[(u32, f32)]) {
        if let Some(view) = self.0.view(cx) {
            view.set_axes(weight, axes);
        }
    }

    fn set_font(&mut self, cx: &mut Cx, font: Option<PathBuf>) {
        if let Some(view) = self.0.view(cx) {
            view.set_font(font.map(FontSource::Path));
        }
    }

    fn set_text(&mut self, cx: &mut Cx, text: &str, since: f32) {
        if let Some(view) = self.0.view(cx) {
            view.set_text(cx, text, since);
        }
    }

    fn render(&mut self, cx: &mut Cx2d, px: (u32, u32), frame: &TextFrame) -> Option<Texture> {
        let mut dials = [None; makepad_kinetic_type_live::kit::MAX_DIALS];
        for (slot, value) in dials.iter_mut().zip(&frame.dials) {
            *slot = *value;
        }
        let frame = KineticFrame {
            time: frame.time,
            beat: frame.beat,
            bpm: frame.bpm,
            energy: frame.energy,
            bands: frame.bands,
            dials,
            karaoke: frame.karaoke.map_or(Karaoke::None, Karaoke::Progress),
            content: frame.content.clone(),
            audio: frame.audio.clone(),
        };
        self.0.view(cx.cx)?.render(cx, px, &frame)
    }

    fn scene_pass(&self) -> DrawPassId {
        self.0.scene_pass().expect("a kit draws after its view is made")
    }
}
