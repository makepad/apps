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
const VIEWS: [(LiveId, View); 3] =
    [(id!(audio_radar), View::Radar), (id!(audio_rta), View::Rta), (id!(audio_phase), View::Stereo)];
impl App {
    pub(super) fn tick_audio(&mut self, cx: &mut Cx) -> bool {
        let state = inst(cx);
        if !state.audio.open {
            if self.shown_audio.take().is_some() {
                state.dirty = true;
                self.panel.ui(cx).show(id!(audio_workspace), false).show(id!(instrument_workspace), true);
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
        let state = inst(cx);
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
            self.panel.ui(cx)
                .show(id!(fixture_workspace), false)
                .show(id!(instrument_workspace), false)
                .show(id!(audio_workspace), true);
            self.panel.redraw(cx);
        }
        let (view, help, _) = key;
        let ui = &mut self.panel.ui(cx);
        if changed {
            ui.show(id!(audio_face), !help)
                .show(id!(audio_help), help)
                .show(id!(audio_error), false)
                .choose(&VIEWS, (!help).then_some(view))
                .active(id!(audio_settings), help);
            if help {
                ui.text(id!(audio_reference), reference as f32);
            }
            self.shown_audio = Some(key);
        }
        let (source, footer) = match &read {
            Some(r) => {
                let kind = if r.source.contains("raw") || r.source.contains("RAW") { "RAW" } else { "Timed display" };
                let rate = |digits, unit| quantity(r.sample_rate_hz, digits, unit, &[(1e6, "M"), (1e3, "k"), (1., "")]);
                let length = seconds(r.samples.saturating_sub(1) as f64 / r.sample_rate_hz, 3);
                (format!("{kind}  ·  {} Sa/s  ·  {} samples  ·  {length}", rate(4, ""), r.samples),
                    format!("{} · {length} · {}", r.source, rate(3, "Sa/s")))
            }
            None if status.is_empty() => ("Waiting for matched CH1 and CH2".into(), "Waiting for matched CH1 and CH2".into()),
            None => (status.clone(), status),
        };
        ui.text(id!(audio_source), format_args!("CH1 L  /  CH2 R    ·    {footer}"))
            .text(id!(audio_scale), format_args!("{} Vpk = 0 dBFS", reference as f32));
        if help {
            ui.text(id!(audio_aperture), source);
        } else {
            ui.at(id!(audio_face)).redraw(ui.cx);
        }
        true
    }
    pub(super) fn handle_audio(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        let clicks = self.panel.clicks(cx, actions);
        if clicks.as_slice().contains(&id!(audio_open)) {
            let _ = inst(cx).audio_menu(true);
            return true;
        }
        if !inst(cx).audio.open {
            return false;
        }
        let input = self.panel.text_input(cx, ids!(audio_reference));
        let mut apply = input.returned(actions).is_some();
        for id in clicks {
            match id {
                id!(audio_back) => {
                    self.settings_logic = false;
                    self.settings_system = true;
                    let _ = inst(cx).audio_menu(false);
                }
                id!(audio_settings) => {
                    let audio = &mut edit(cx).audio;
                    audio.help = !audio.help;
                }
                id!(audio_apply) => apply = true,
                _ => if let Some(view) = choice_of(&VIEWS, id) {
                    let audio = &mut edit(cx).audio;
                    (audio.view, audio.help) = (view, false);
                }
            }
        }
        if apply {
            let value = input.text().trim().parse().unwrap_or(f64::NAN);
            match inst(cx).audio.reference(value) {
                Ok(()) => edit(cx).audio.help = false,
                Err(e) => _ = self.panel.ui(cx).text_or_hide(id!(audio_error), Some(e)),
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
            match vm.with_cx_mut(|cx| inst(cx).audio_menu(open)) {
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
                let s = inst(cx);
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
                let s = inst(cx);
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
