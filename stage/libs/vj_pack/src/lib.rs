//! The VJ effect pack: vj_fx's presets, library effect documents, seekable
//! views and procedural engines, as a [`makepad_content_packs::EffectPack`].
//! A host that carries the VJ effect library calls [`install`] once at start.
//! The pack's preset picker is [`picker::EffectPicker`].

pub mod picker;

use makepad_audio_reactive::AudioFrame;
use makepad_content_packs::effects::{BuiltEffect, DocFacts, EffectPack, EffectView, PreparedEffect};
use makepad_geom3d::fx_mesh::FxMesh;
use makepad_stage_vj_fx::effects::engine_kit::{self, KitEngine};
use makepad_stage_vj_fx::effects::expr::{Signals, SIG_COUNT};
use makepad_stage_vj_fx::effects::prepare::{prebuild, Prebuilt};
use makepad_stage_vj_fx::effects::{admit, seed, VjFxView};
use makepad_content_packs::picker::PresetPicker;
use makepad_widgets::{Cx, Cx2d, DVec2, DrawPassId, ScriptNew, ScriptVm, Texture, WidgetRef};
use std::sync::Arc;

/// Install the VJ effect pack (once; later calls do nothing).
pub fn install() {
    makepad_content_packs::install_effects(Arc::new(VjPack));
}

struct VjPack;

impl EffectPack for VjPack {
    fn name(&self) -> &'static str {
        "vj"
    }

    /// The library's widgets, then the picker's (it is drawn in Stage's
    /// look, with the frame view and the tile grid).
    fn script_mod(&self, vm: &mut ScriptVm) {
        makepad_stage_vj_fx::script_mod(vm);
        makepad_live_frame::script_mod(vm);
        makepad_flow_ui::theme::script_mod(vm);
        makepad_stage_ui::script_mod(vm);
        makepad_stage_ui::live_grid::script_mod(vm);
        picker::script_mod(vm);
    }

    fn picker_widget(&self) -> Option<&'static str> {
        Some("EffectPicker")
    }

    fn with_picker(&self, widget: &WidgetRef, f: &mut dyn FnMut(&mut dyn PresetPicker)) -> bool {
        let Some(mut picker) = widget.borrow_mut::<picker::EffectPicker>() else { return false };
        f(&mut *picker);
        true
    }

    fn presets(&self) -> &'static [(&'static str, &'static str)] {
        seed::bundled_presets()
    }

    fn resolve(&self, name: &str) -> Option<(&'static str, &'static str)> {
        seed::resolve_preset(name)
    }

    fn is_transition(&self, name: &str) -> bool {
        seed::is_transition_preset(name)
    }

    fn is_text(&self, name: &str) -> bool {
        seed::is_text_preset(name)
    }

    fn preset_title(&self, name: &str, source: &str) -> String {
        seed::preset_title(name, source)
    }

    fn preset_category(&self, name: &str) -> Option<&'static str> {
        seed::preset_category(name).map(|category| category.name())
    }

    fn doc_facts(&self, source: &str) -> DocFacts {
        let facts = admit::scan(source);
        DocFacts { engine: facts.engine, post_stages: facts.post.len() }
    }

    fn placeholder_bgra(&self, name: &str, w: usize, h: usize) -> Vec<u32> {
        seed::placeholder_bgra(name, w, h)
    }

    fn seek_refusal(&self, source: &str, literal_text: bool) -> Option<String> {
        let mut facts = admit::scan(source);
        if literal_text {
            facts.text_source = Some("literal".into());
        }
        facts.seek_refusal()
    }

    fn prepare(&self, cx: &mut Cx, key: &str, source: &str) -> Result<PreparedEffect, String> {
        let mut doc = VjFxView::parse_for_live(cx, key, source)?;
        if let Some(refusal) = VjFxView::seek_refusal(&doc) {
            return Err(refusal);
        }
        let engine = VjFxView::take_engine(&mut doc);
        Ok(PreparedEffect {
            build: Box::new(move || BuiltEffect(Box::new(prebuild(engine)))),
            install: Box::new(move |cx, built| {
                let prebuilt = *built.0.downcast::<Prebuilt>().expect("the VJ pack's own build");
                let mut view = cx.with_vm(|vm| VjFxView::script_new_with_default(vm));
                view.set_composite(false);
                view.set_manual_clock(true);
                view.set_static_fallback(true);
                view.install_prebuilt(cx, doc, prebuilt);
                Box::new(VjView(view)) as Box<dyn EffectView>
            }),
        })
    }

    fn engine_geometry(&self, engine: &str, params: &[(&str, f32)], texts: &[(&str, &str)], seed: u32, steps: &[(f32, f32)], out: &mut FxMesh) -> Result<(), String> {
        let mut e = headless(engine, params, texts, seed)?;
        for &(dt, t) in steps {
            let mut s = Signals([0.0; SIG_COUNT]);
            s.0[Signals::TIME] = t;
            s.0[Signals::DT] = dt;
            e.regen(dt, &s, out);
        }
        Ok(())
    }
}

/// The engine of a vj_fx kit: the kit as the host registered it, or, in a
/// process that registered none, as evaluated in a VM of its own.
fn headless(engine: &str, params: &[(&str, f32)], texts: &[(&str, &str)], seed: u32) -> Result<KitEngine, String> {
    if let Some(def) = engine_kit::find(engine) {
        return Ok(KitEngine::headless(def, params, texts, seed));
    }
    let mut cx = Cx::new(Box::new(|_, _| {}));
    cx.with_vm(|vm| {
        makepad_widgets::script_mod(vm);
        makepad_stage_vj_fx::script_mod(vm);
        engine_kit::headless(vm, engine, params, texts, seed)
    })
}

struct VjView(VjFxView);

impl EffectView for VjView {
    fn set_linear_output(&mut self, on: bool) {
        self.0.set_linear_output(on);
    }
    fn wants_deck_inputs(&self) -> bool {
        self.0.wants_deck_inputs()
    }
    fn set_input_texture(&mut self, index: usize, texture: Option<Texture>) {
        self.0.set_input_texture(index, texture);
    }
    fn set_card_dials(&mut self, card: &[Option<f32>], lever: Option<f32>) {
        self.0.set_card_dials(card, lever);
    }
    fn set_signals(&mut self, audio: [f32; 4]) {
        self.0.set_signals(audio);
    }
    fn set_audio(&mut self, binding: Option<AudioFrame>) {
        self.0.set_audio(binding);
    }
    fn set_speed_scale(&mut self, scale: f32) {
        self.0.set_speed_scale(scale);
    }
    fn set_bpm(&mut self, bpm: f64) {
        self.0.set_bpm(bpm);
    }
    fn set_time(&mut self, cx: &mut Cx, local_time: f64, beat: f64, dt: f64) {
        self.0.set_time(cx, local_time, beat, dt);
    }
    fn render_live(&mut self, cx: &mut Cx2d, pixels: DVec2) -> Option<Texture> {
        self.0.render_live(cx, pixels)
    }
    fn live_passes(&self) -> Option<(DrawPassId, DrawPassId)> {
        self.0.live_passes()
    }
    fn live_output_painted(&self, cx: &Cx, after: u64) -> bool {
        self.0.live_output_painted(cx, after)
    }
    fn live_output_exact(&self) -> bool {
        self.0.live_output_exact()
    }
    fn user_override(&self) -> Vec<Option<f32>> {
        self.0.user_override().to_vec()
    }
}
