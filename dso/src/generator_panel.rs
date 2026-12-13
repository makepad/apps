use crate::{
    generator::{Change, Settings, WAVES},
    *,
};
use makepad_widgets::makepad_script::*;

// The addresses follow the instrument's canonical waveform order.
const WAVE_BUTTONS: [&[LiveId]; WAVES.len()] = [
    ids!(gen_wave_sine), ids!(gen_wave_square), ids!(gen_wave_ramp), ids!(gen_wave_pulse),
    ids!(gen_wave_noise), ids!(gen_wave_dc), ids!(gen_wave_arbitrary),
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
        let panel = &self.panel;
        let label = |cx: &mut Cx, id: &[LiveId], s: &str| panel.widget(cx, id).set_text(cx, s);
        let visible = |cx: &mut Cx, id: &[LiveId], v| panel.widget(cx, id).set_visible(cx, v);
        label(
            cx,
            ids!(generator_output),
            match s.map(|v| v.on) {
                Some(false) => "Output off   ·   Enable",
                Some(true) => "Output on   ·   Disable",
                None => "No output readback",
            },
        );
        highlight_button(cx, panel, ids!(generator_output), s.is_some_and(|v| v.on));
        let waves = panel.view(cx, ids!(generator_waves));
        if let Some(mut row) = waves.borrow_mut() {
            let width = row.area().rect(cx).size.x;
            if width > 0. {
                let flow = if width < 490. { Flow::Down } else { Flow::right() };
                if row.layout.flow != flow { row.layout.flow = flow; row.redraw(cx); }
            }
        }
        let writable = cx.get_global::<Instrument>().capture.as_ref().is_some_and(Capture::can_control);
        for (wave, id) in WAVE_BUTTONS.iter().enumerate() {
            panel.button(cx, id).set_enabled(cx, writable && s.is_some());
            highlight_button(cx, panel, id, s.is_some_and(|v| v.wave == wave));
        }
        label(
            cx,
            ids!(generator_frequency),
            &s.map_or_else(
                || "—".into(),
                |v| {
                    quantity(
                        v.hz,
                        4,
                        "Hz",
                        &[(1e6, "M"), (1e3, "k"), (1., ""), (1e-3, "m")],
                    )
                },
            ),
        );
        label(
            cx,
            ids!(generator_amplitude),
            &s.map_or_else(|| "—".into(), |v| volts(v.vpp, 4)),
        );
        label(
            cx,
            ids!(generator_offset),
            &s.map_or_else(|| "—".into(), |v| volts(v.offset, 4)),
        );
        let wave = s.map(|v| WAVES[v.wave].0);
        visible(
            cx,
            ids!(gen_frequency_row),
            wave.is_some() && !matches!(wave, Some("DC" | "NOIS")),
        );
        visible(
            cx,
            ids!(gen_amplitude_row),
            wave.is_some() && wave != Some("DC"),
        );
        visible(
            cx,
            ids!(gen_shape_row),
            matches!(wave, Some("SQU" | "RAMP" | "PULS")),
        );
        visible(cx, ids!(gen_offset_row), s.is_some());
        if let Some(v) = s {
            let ramp = wave == Some("RAMP");
            let label_text = if ramp { "Symmetry" } else { "Duty" };
            label(
                cx,
                ids!(generator_shape),
                &format!(
                    "{label_text}   {:.1} %",
                    if ramp { v.symmetry } else { v.duty }
                ),
            );
        }
    }
    pub fn handle_generator(&mut self, cx: &mut Cx, actions: &Actions) {
        let panel = self.panel.clone();
        let clicked = |cx: &mut Cx, id: &[LiveId]| panel.button(cx, id).clicked(actions);
        if clicked(cx, ids!(generator_open)) {
            cx.get_global::<Instrument>().set_generator_menu(true);
            return;
        }
        if clicked(cx, ids!(generator_back)) {
            cx.get_global::<Instrument>().set_generator_menu(false);
            return;
        }
        let state = cx.get_global::<Instrument>();
        if !state.generator_open {
            return;
        }
        let Some(s) = state.snapshot.as_ref().and_then(|s| s.setup.generator) else {
            return;
        };
        let step = |cx: &mut Cx, less: &[LiveId], more: &[LiveId]| {
            if clicked(cx, less) {
                Some(false)
            } else if clicked(cx, more) {
                Some(true)
            } else {
                None
            }
        };
        let edit = if clicked(cx, ids!(generator_output)) {
            Change::Output(!s.on)
        } else if let Some(wave) = WAVE_BUTTONS.iter().position(|id| clicked(cx, id)) {
            if wave == s.wave { return; }
            Change::Wave(wave)
        } else if let Some(up) = step(cx, ids!(gen_f_less), ids!(gen_f_more)) {
            Change::Hz(step_125(s.hz, up))
        } else if let Some(up) = step(cx, ids!(gen_a_less), ids!(gen_a_more)) {
            Change::Vpp(step_125(s.vpp.max(0.001), up))
        } else if let Some(up) = step(cx, ids!(gen_o_less), ids!(gen_o_more)) {
            Change::Offset(s.offset + if up { 0.05 } else { -0.05 })
        } else if let Some(up) = step(cx, ids!(gen_shape_less), ids!(gen_shape_more)) {
            let d = if up { 5. } else { -5. };
            if WAVES[s.wave].0 == "RAMP" {
                Change::Symmetry((s.symmetry + d).clamp(0., 100.))
            } else {
                Change::Duty((s.duty + d).clamp(5., 95.))
            }
        } else {
            return;
        };
        if let Err(e) = cx
            .get_global::<Instrument>()
            .set(Control::Generator(edit, s.on))
        {
            self.last_error = Some((Instant::now(), e));
        }
    }
}
