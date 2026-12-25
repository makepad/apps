use crate::{
    generator::{Change, Settings, WAVES},
    *,
};
use makepad_widgets::makepad_script::*;

// The addresses follow the instrument's canonical waveform order.
pub(super) const WAVE_BUTTONS: [(LiveId, usize); WAVES.len()] = [
    (id!(gen_wave_sine), 0), (id!(gen_wave_square), 1), (id!(gen_wave_ramp), 2), (id!(gen_wave_pulse), 3),
    (id!(gen_wave_noise), 4), (id!(gen_wave_dc), 5), (id!(gen_wave_arbitrary), 6),
];

pub fn status(vm: &mut ScriptVm) -> ScriptValue {
    let (open, settings) = vm.with_cx(|cx| {
        cx.get_global_ref::<Instrument>()
            .map_or((false, None), |s| {
                (
                    s.generator_open,
                    s.snapshot.as_ref().and_then(|s| s.setup.generator),
                )
            })
    });
    let obj = vm.new_object();
    vm.set_value_def(obj, id_lut!(open), open);
    let load = vm.new_string("high impedance");
    vm.set_value_def(obj, id_lut!(amplitude_reference), load);
    vm.set_value_def(obj, id_lut!(external_load_ohms), NIL);
    if let Some(s) = settings {
        vm.set_value_def(obj, id_lut!(output), s.on);
        let wave = vm.new_string(WAVES[s.wave].0);
        vm.set_value_def(obj, id_lut!(wave), wave);
        for (id, v) in [
            (id_lut!(frequency_hz), s.hz),
            (id_lut!(amplitude_vpp), s.vpp),
            (id_lut!(offset_volts), s.offset),
            (id_lut!(duty_percent), s.duty),
            (id_lut!(symmetry_percent), s.symmetry),
        ] {
            vm.set_value_def(obj, id, v);
        }
    }
    obj.into()
}
impl App {
    pub fn show_generator(&self, cx: &mut Cx, s: Option<Settings>) {
        let writable = inst(cx).capture.as_ref().is_some_and(Capture::can_control);
        let waves = self.panel.view(cx, ids!(generator_waves));
        if let Some(mut row) = waves.borrow_mut() {
            let width = row.area().rect(cx).size.x;
            if width > 0. {
                let flow = if width < 490. { Flow::Down } else { Flow::right() };
                if row.layout.flow != flow { row.layout.flow = flow; row.redraw(cx); }
            }
        }
        let run = splash_api::BenchRun::current(cx);
        let running = run.as_ref().is_some_and(|run| run.running());
        self.panel.ui(cx).show(id!(bench_cancel), running)
            .text_or_hide(id!(bench_state), run.map(|run| run.summary()));
        let output = match s.map(|v| v.on) {
            Some(false) => "Output off   ·   Enable",
            Some(true) => "Output on   ·   Disable",
            None => "No output readback",
        };
        let wave = s.map(|v| WAVES[v.wave].0);
        let ui = &mut self.panel.ui(cx);
        for (id, _) in WAVE_BUTTONS {
            ui.enable(id, writable && s.is_some());
        }
        let hz = s.map(|v| quantity(v.hz, 4, "Hz", &[(1e6, "M"), (1e3, "k"), (1., ""), (1e-3, "m")]));
        ui.choose(&WAVE_BUTTONS, s.map(|v| v.wave))
            .text(id!(generator_output), output)
            .active(id!(generator_output), s.is_some_and(|v| v.on))
            .text(id!(generator_frequency), OrDash(hz))
            .text(id!(generator_amplitude), OrDash(s.map(|v| volts(v.vpp, 4))))
            .text(id!(generator_offset), OrDash(s.map(|v| volts(v.offset, 4))))
            .show(id!(gen_frequency_row), wave.is_some_and(|w| w != "DC" && w != "NOIS"))
            .show(id!(gen_amplitude_row), wave.is_some_and(|w| w != "DC"))
            .show(id!(gen_shape_row), matches!(wave, Some("SQU" | "RAMP" | "PULS")))
            .show(id!(gen_offset_row), s.is_some());
        if let Some(v) = s {
            let (name, value) = if wave == Some("RAMP") { ("Symmetry", v.symmetry) } else { ("Duty", v.duty) };
            ui.text(id!(generator_shape), format_args!("{name}   {value:.1} %"));
        }
    }
    pub fn handle_generator(&mut self, cx: &mut Cx, actions: &Actions) {
        for id in self.panel.clicks(cx, actions) {
            let s = inst(cx);
            match id {
                id!(generator_open) => s.set_generator_menu(true),
                id!(bench_cancel) => if let Some(run) = splash_api::BenchRun::current(cx) { run.cancel(); },
                _ => if let Some(change) = generator_change(s, id) {
                    let sent = s.set(change);
                    self.report(sent);
                }
            }
        }
    }
}
/// The change this button asks for.
fn generator_change(state: &Instrument, id: LiveId) -> Option<Control> {
    if !state.generator_open { return None; }
    generator_step(state, id)
}

pub(super) fn generator_step(state: &Instrument, id: LiveId) -> Option<Control> {
    let s = state.snapshot.as_ref()?.setup.generator?;
    let change = match id {
        id!(generator_output) => Change::Output(!s.on),
        id!(gen_f_less) => Change::Hz(step_125(s.hz, false)),
        id!(gen_f_more) => Change::Hz(step_125(s.hz, true)),
        id!(gen_a_less) => Change::Vpp(step_125(s.vpp.max(0.001), false)),
        id!(gen_a_more) => Change::Vpp(step_125(s.vpp.max(0.001), true)),
        id!(gen_o_less) => Change::Offset(s.offset - 0.05),
        id!(gen_o_more) => Change::Offset(s.offset + 0.05),
        id!(gen_shape_less) | id!(gen_shape_more) => {
            let d = if id == id!(gen_shape_more) { 5. } else { -5. };
            if WAVES[s.wave].0 == "RAMP" {
                Change::Symmetry((s.symmetry + d).clamp(0., 100.))
            } else {
                Change::Duty((s.duty + d).clamp(5., 95.))
            }
        }
        _ => Change::Wave(choice_of(&WAVE_BUTTONS, id).filter(|wave| *wave != s.wave)?),
    };
    Some(Control::Generator(change, s.on))
}
