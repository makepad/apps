use crate::{
    generator::{Change, Settings, WAVES},
    panel_state::{reading, volts_reading, Reading, Text},
    *,
};
use makepad_widgets::makepad_script::*;

/// `mod.dso.state.generator`. Nil until the generator has been read back.
#[derive(ScriptState)]
pub struct GeneratorState {
    on: Option<bool>,
    /// The instrument's name for the wave: SIN, SQU, RAMP, PULS, NOIS, DC or ARB.
    wave: Option<&'static str>,
    writable: bool,
    frequency: Reading,
    amplitude: Reading,
    offset: Reading,
    shape: Text<Option<(&'static str, f64)>>,
}

/// `mod.dso.send.generator`. A `bool` is a step up.
#[derive(Script, ScriptHook, Clone, Debug, PartialEq)]
pub enum GeneratorCmd {
    #[pick] Open,
    Close,
    Output,
    #[live(Default::default())] Wave(String),
    #[live(false)] Frequency(bool),
    #[live(false)] Amplitude(bool),
    #[live(false)] Offset(bool),
    #[live(false)] Shape(bool),
}

/// The change `cmd` asks for, from the settings last read back.
fn generator_change(cmd: &GeneratorCmd, s: &Settings) -> Option<Change> {
    let signed = |step: f64, up: bool| if up { step } else { -step };
    Some(match *cmd {
        GeneratorCmd::Open | GeneratorCmd::Close => return None,
        GeneratorCmd::Output => Change::Output(!s.on),
        GeneratorCmd::Wave(ref name) => return Change::parse("wave", name).filter(|wave| *wave != Change::Wave(s.wave)),
        GeneratorCmd::Frequency(up) => Change::Hz(step_125(s.hz, up)),
        GeneratorCmd::Amplitude(up) => Change::Vpp(step_125(s.vpp.max(0.001), up)),
        GeneratorCmd::Offset(up) => Change::Offset(s.offset + signed(0.05, up)),
        GeneratorCmd::Shape(up) if WAVES[s.wave].0 == "RAMP" => Change::Symmetry((s.symmetry + signed(5., up)).clamp(0., 100.)),
        GeneratorCmd::Shape(up) => Change::Duty((s.duty + signed(5., up)).clamp(5., 95.)),
    })
}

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
    pub(super) fn generator_state(&self, state: &Instrument) -> GeneratorState {
        let s = state.snapshot.as_ref().and_then(|s| s.setup.generator);
        GeneratorState {
            on: s.map(|s| s.on),
            wave: s.map(|s| WAVES[s.wave].0),
            writable: s.is_some() && state.capture.as_ref().is_some_and(Capture::can_control),
            frequency: reading!(s.map(|s| s.hz), |hz| quantity(hz, 4, "Hz", &[(1e6, "M"), (1e3, "k"), (1., ""), (1e-3, "m")])),
            amplitude: volts_reading(s.map(|s| s.vpp)),
            offset: volts_reading(s.map(|s| s.offset)),
            shape: Text(s.map(|s| if WAVES[s.wave].0 == "RAMP" { ("Symmetry", s.symmetry) } else { ("Duty", s.duty) }),
                |shape| shape.map_or_else(|| "—".into(), |(name, percent)| format!("{name}   {percent:.1} %"))),
        }
    }

    pub(super) fn generator_command(&mut self, cx: &mut Cx, cmd: &GeneratorCmd) {
        let state = cx.get_global::<Instrument>();
        match cmd {
            GeneratorCmd::Open => state.set_generator_menu(true),
            GeneratorCmd::Close => state.set_generator_menu(false),
            _ => {
                let settings = state.snapshot.as_ref().and_then(|s| s.setup.generator);
                let control = settings.and_then(|s| Some(Control::Generator(generator_change(cmd, &s)?, s.on)));
                self.control(cx, control);
            }
        }
    }
}

#[test]
fn generator_commands_start_from_the_readback() {
    use GeneratorCmd as C;
    let sine = Settings { on: false, wave: 0, hz: 1000., vpp: 0., offset: -0.25, duty: 95., symmetry: 98. };
    let ramp = Settings { wave: 2, ..sine };
    for (cmd, s, expected) in [
        (C::Output, sine, Some(Change::Output(true))), (C::Wave("SIN".into()), sine, None), (C::Wave("DC".into()), sine, Some(Change::Wave(5))),
        (C::Wave("no such wave".into()), sine, None),
        (C::Frequency(true), sine, Some(Change::Hz(2000.))), (C::Amplitude(true), sine, Some(Change::Vpp(0.002))),
        (C::Offset(false), sine, Some(Change::Offset(-0.3))), (C::Shape(true), sine, Some(Change::Duty(95.))),
        (C::Shape(true), ramp, Some(Change::Symmetry(100.))), (C::Open, sine, None),
    ] { assert_eq!(generator_change(&cmd, &s), expected, "{cmd:?}"); }
}
