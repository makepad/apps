use super::*;
use crate::audio_meter::Worker;
use makepad_widgets::makepad_script::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum View {
    #[default]
    Radar,
    Rta,
    Stereo,
}
impl View {
    pub const ALL: [Self; 3] = [Self::Radar, Self::Rta, Self::Stereo];
    pub fn name(self) -> &'static str {
        match self {
            Self::Radar => "radar",
            Self::Rta => "rta",
            Self::Stereo => "stereo",
        }
    }
    fn parse(v: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.name() == v)
    }
}
pub(crate) struct Panel {
    pub open: bool,
    pub view: View,
    pub help: bool,
    pub reference: f64,
    pub worker: Worker,
}
impl Default for Panel {
    fn default() -> Self {
        Self {
            open: false,
            view: View::Radar,
            help: false,
            reference: 1.,
            worker: Worker::default(),
        }
    }
}
impl Panel {
    pub fn reference(&mut self, v: f64) -> Result<(), &'static str> {
        let v = f64::from(v as f32);
        if !(v.is_finite() && v > 0.) {
            return Err("Enter a positive finite peak voltage");
        }
        if self.reference != v {
            self.reference = v;
            self.worker.clear();
        }
        Ok(())
    }
    pub fn visibility(&mut self, open: bool) {
        if self.open != open {
            self.open = open;
            self.help = false;
            self.worker.clear();
        }
    }
}
impl Instrument {
    pub(super) fn audio_menu(&mut self, open: bool) -> Result<(), &'static str> {
        if self.audio.open == open {
            return Ok(());
        }
        if open && (self.fixture.armed() || self.replay.open) {
            return Err("Return to System from the current test first");
        }
        if open {
            self.fixture.open = false;
            self.generator_open = false;
            self.fra.open = false;
            self.trigger_menu = false;
            self.confirm_default = false;
            if self.raw.source.is_some() {
                self.close_raw();
            }
        }
        self.focus = false;
        self.audio.visibility(open);
        self.dirty = true;
        Ok(())
    }
}
pub(super) type Shown = (View, bool, u32);
impl App {
    pub(super) fn tick_audio(&mut self, cx: &mut Cx) -> bool {
        let state = cx.get_global::<Instrument>();
        if !state.audio.open {
            if self.shown_audio.take().is_some() {
                state.dirty = true;
                self.panel
                    .widget(cx, ids!(audio_workspace))
                    .set_visible(cx, false);
                self.panel
                    .widget(cx, ids!(instrument_workspace))
                    .set_visible(cx, true);
                self.panel.redraw(cx);
            }
            return false;
        }
        let first = self.shown_audio.is_none();
        let key = (
            state.audio.view,
            state.audio.help,
            (state.audio.reference as f32).to_bits(),
        );
        let changed = Some(key) != self.shown_audio;
        state.update_display_fps();
        if let Some(c) = &state.capture {
            let mask = if stream::phase_requested() { 15 } else { 3 };
            c.watch_phase(mask);
            c.watch_generator(stream::generator_requested());
            c.watch_trigger_path(stream::trigger_path_requested());
            c.watch_logic(state.bus_log_watch || stream::logic_requested());
            state.accept_snapshot(c.latest());
        }
        let frames = state.channel_frames();
        let pool = cx.task_pool();
        let state = cx.get_global::<Instrument>();
        let a = &mut state.audio;
        let updated = a.worker.poll(&pool, &frames, a.reference);
        if !updated && !changed {
            state.dirty = false;
            return true;
        }
        let read = a.worker.latest.clone();
        let status = a.worker.status.clone();
        let reference = a.reference;
        state.dirty = false;
        self.settings_system = true;
        self.settings_logic = false;
        if first {
            self.settings_swipe = None;
            self.panel.widget(cx, ids!(fixture_workspace)).set_visible(cx, false);
            self.panel
                .widget(cx, ids!(instrument_workspace))
                .set_visible(cx, false);
            self.panel
                .widget(cx, ids!(audio_workspace))
                .set_visible(cx, true);
            self.panel.redraw(cx);
        }
        if changed {
            self.panel
                .widget(cx, ids!(audio_face))
                .set_visible(cx, !key.1);
            self.panel
                .widget(cx, ids!(audio_help))
                .set_visible(cx, key.1);
            self.panel
                .widget(cx, ids!(audio_error))
                .set_visible(cx, false);
            for (id, view) in [
                (ids!(audio_radar), View::Radar),
                (ids!(audio_rta), View::Rta),
                (ids!(audio_phase), View::Stereo),
            ] {
                highlight_button(cx, &self.panel, id, !key.1 && view == key.0);
            }
            highlight_button(cx, &self.panel, ids!(audio_settings), key.1);
            if key.1 {
                self.panel
                    .text_input(cx, ids!(audio_reference))
                    .set_text(cx, &(reference as f32).to_string());
            }
            self.shown_audio = Some(key);
        }
        if updated || changed {
            let source = read.as_ref().map_or_else(
                || {
                    if status.is_empty() {
                        "Waiting for matched CH1 and CH2".into()
                    } else {
                        status
                    }
                },
                |r| {
                    format!(
                        "{}  ·  {} Sa/s  ·  {} samples  ·  {}",
                        if r.source.contains("raw") || r.source.contains("RAW") {
                            "RAW"
                        } else {
                            "Timed display"
                        },
                        quantity(r.sample_rate_hz, 4, "", &[(1e6, "M"), (1e3, "k"), (1., "")]),
                        r.samples,
                        seconds((r.samples.saturating_sub(1)) as f64 / r.sample_rate_hz, 3)
                    )
                },
            );
            let footer = read.as_ref().map_or_else(
                || source.clone(),
                |r| {
                    format!(
                        "{} · {} · {}",
                        r.source,
                        seconds((r.samples - 1) as f64 / r.sample_rate_hz, 3),
                        quantity(
                            r.sample_rate_hz,
                            3,
                            "Sa/s",
                            &[(1e6, "M"), (1e3, "k"), (1., "")]
                        )
                    )
                },
            );
            self.panel
                .widget(cx, ids!(audio_source))
                .set_text(cx, &format!("CH1 L  /  CH2 R    ·    {footer}"));
            self.panel
                .widget(cx, ids!(audio_scale))
                .set_text(cx, &format!("{} Vpk = 0 dBFS", reference as f32));
            if key.1 {
                self.panel
                    .widget(cx, ids!(audio_aperture))
                    .set_text(cx, &source);
            } else {
                self.panel.widget(cx, ids!(audio_face)).redraw(cx);
            }
        }
        true
    }
    pub(super) fn handle_audio(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        let hit = |cx: &mut Cx, id| self.panel.button(cx, id).clicked(actions);
        if hit(cx, ids!(audio_open)) {
            let _ = cx.get_global::<Instrument>().audio_menu(true);
            return true;
        }
        if !cx.get_global::<Instrument>().audio.open {
            return false;
        }
        if hit(cx, ids!(audio_back)) {
            self.settings_logic = false;
            self.settings_system = true;
            let _ = cx.get_global::<Instrument>().audio_menu(false);
            return true;
        }
        for (id, view) in [
            (ids!(audio_radar), View::Radar),
            (ids!(audio_rta), View::Rta),
            (ids!(audio_phase), View::Stereo),
        ] {
            if hit(cx, id) {
                let s = cx.get_global::<Instrument>();
                s.audio.view = view;
                s.audio.help = false;
                s.dirty = true;
                return true;
            }
        }
        if hit(cx, ids!(audio_settings)) {
            let s = cx.get_global::<Instrument>();
            s.audio.help = !s.audio.help;
            s.dirty = true;
            return true;
        }
        let input = self.panel.text_input(cx, ids!(audio_reference));
        if hit(cx, ids!(audio_apply)) || input.returned(actions).is_some() {
            let value = input.text().trim().parse().unwrap_or(f64::NAN);
            let s = cx.get_global::<Instrument>();
            let result = s.audio.reference(value);
            if result.is_ok() {
                s.audio.help = false;
                s.dirty = true;
            } else {
                let msg = self.panel.widget(cx, ids!(audio_error));
                msg.set_text(cx, "Enter a positive finite peak voltage");
                msg.set_visible(cx, true);
            }
        }
        true
    }
}
pub(super) fn install(vm: &mut ScriptVm, module: ScriptObject) {
    vm.add_method(
        module,
        id_lut!(audio_menu),
        script_args!(open = NIL),
        |vm, args| {
            let Some(open) = vm.value(args, id!(open)).as_bool() else {
                return script_err_invalid_args!(vm.trap(), "Expected menu visibility");
            };
            match vm.with_cx_mut(|cx| cx.get_global::<Instrument>().audio_menu(open)) {
                Ok(()) => TRUE,
                Err(e) => script_err_invalid_args!(vm.trap(), "{e}"),
            }
        },
    );
    vm.add_method(
        module,
        id_lut!(audio_view),
        script_args!(view = NIL),
        |vm, args| {
            let val = vm.value(args, id!(view));
            let Some(view) = View::parse(&vm.cast_to_string(val)) else {
                return script_err_invalid_args!(vm.trap(), "Expected radar, rta or stereo");
            };
            vm.with_cx_mut(|cx| {
                let s = cx.get_global::<Instrument>();
                s.audio.view = view;
                s.audio.help = false;
                s.dirty = true;
            });
            TRUE
        },
    );
    vm.add_method(
        module,
        id_lut!(audio_reference),
        script_args!(volts_peak = NIL),
        |vm, args| {
            let v = vm
                .value(args, id!(volts_peak))
                .as_number()
                .unwrap_or(f64::NAN);
            match vm.with_cx_mut(|cx| {
                let s = cx.get_global::<Instrument>();
                let r = s.audio.reference(v);
                s.dirty = true;
                r
            }) {
                Ok(()) => TRUE,
                Err(e) => script_err_invalid_args!(vm.trap(), "{e}"),
            }
        },
    );
}
pub(super) fn status(vm: &mut ScriptVm) -> ScriptValue {
    let Some((open, view, help, reference, r, msg, n)) = vm.with_cx(|cx| {
        let a = &cx.get_global_ref::<Instrument>()?.audio;
        Some((
            a.open,
            a.view,
            a.help,
            a.reference,
            a.worker.latest.clone(),
            a.worker.status.clone(),
            a.worker.history.len(),
        ))
    }) else {
        return NIL;
    };
    let o = vm.new_object();
    vm.set_value_def(o, id_lut!(open), open);
    let view = vm.new_string(view.name());
    vm.set_value_def(o, id_lut!(view), view);
    vm.set_value_def(o, id_lut!(calibration), help);
    vm.set_value_def(o, id_lut!(full_scale_vpk), reference);
    let msg = vm.new_string(&msg);
    vm.set_value_def(o, id_lut!(status), msg);
    vm.set_value_def(o, id_lut!(history_points), n as f64);
    if let Some(r) = r {
        vm.set_value_def(o, id_lut!(record), r.record as f64);
        vm.set_value_def(o, id_lut!(samples), r.samples as f64);
        vm.set_value_def(o, id_lut!(sample_rate_hz), r.sample_rate_hz);
        for (k, v) in [
            (id_lut!(momentary_lufs), r.momentary_lufs),
            (id_lut!(integrated_lufs), r.integrated_lufs),
            (id_lut!(short_term_lufs), r.short_term_lufs),
            (id_lut!(correlation), r.correlation),
            (id_lut!(mono_delta_db), r.mono_delta_db),
            (id_lut!(left_peak_dbfs), Some(r.peak_dbfs[0])),
            (id_lut!(right_peak_dbfs), Some(r.peak_dbfs[1])),
            (id_lut!(left_rms_dbfs), Some(r.rms_dbfs[0])),
            (id_lut!(right_rms_dbfs), Some(r.rms_dbfs[1])),
            (id_lut!(left_true_peak_dbtp), r.true_peak_dbtp[0]),
            (id_lut!(right_true_peak_dbtp), r.true_peak_dbtp[1]),
        ] {
            if let Some(v) = v.filter(|v| v.is_finite()) {
                vm.set_value_def(o, k, v);
            }
        }
        vm.set_value_def(
            o,
            id_lut!(resolved_bands),
            r.bands.iter().filter(|b| b.dbfs.is_some()).count() as f64,
        );
        vm.set_value_def(o, id_lut!(phase_points), r.phase.len() as f64);
    }
    o.into()
}
