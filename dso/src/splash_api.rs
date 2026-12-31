//! Typed instrument controls live in the app's ordinary Splash VM. Native
//! capture state outlives every panel and does not enter the Splash heap.
//!
//! Configure a DC measurement with `mod.dso.channel(1)`, `mod.dso.coupling("DC")`,
//! `mod.dso.volts_div(0.5)` and `mod.dso.view("meter")`. `time_div` and `delay`
//! take seconds. `offset` and `trigger_level` take volts. A successful setter
//! queues an instrument command. `status()` gives the next confirmed readback.
//! Scripts can redefine `panel(code, delta)` and delegate to `default_panel`.
//! `panel("channel_pair", 31)` means CH3 pressed first and CH1 second.
//! `panel("horizontal_menu", 1)` toggles Settings.
//! `afg_sine(1000, 2)` and its siblings set the generator, `afg_output(true)` switches it on.
//! `bench_run(script, target)` runs an automated bench (see `script_bench`) beside the UI.
//! The `layout` and `trace_color` methods update the view without touching the ADC.
use crate::{capture::{Channel, Control, Coupling, TriggerSlope, TriggerStatus, TriggerSweep}, Adjustment, ChannelLayout, Instrument, RenderMode, UiMode, DEFAULT_WATERFALL_DEPTH};
use crate::{generator::{Change, LevelCal, Request, Settings, DIRECT}, input_options::{ProbeKind, ProbeType}, script_bench as bench, conditioning::Filter, plot::MATH_OPS};
use makepad_widgets::{makepad_script::*, *};
use std::sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex};

#[path="raw_api.rs"]
mod raw_api;

fn fail(vm: &mut ScriptVm, message: &str) -> ScriptValue {
    script_err_invalid_args!(vm.trap(), "{message}")
}

fn submit(vm: &mut ScriptVm, command: Control) -> ScriptValue {
    match vm.with_cx_mut(|cx| cx.get_global::<Instrument>().set(command)) {
        Ok(()) => TRUE,
        Err(e) => fail(vm, &e),
    }
}

fn set_numbers(vm: &mut ScriptVm, visible: bool) -> ScriptValue {
    match vm.with_cx_mut(|cx| cx.get_global::<Instrument>().set_overlays_visible(visible)) {
        Ok(()) => TRUE, Err(error) => fail(vm, &format!("Saving numbers setting: {error}")),
    }
}

fn channel(n: i32) -> Option<Channel> {
    Some(match n { 1 => Channel::Ch1, 2 => Channel::Ch2, 3 => Channel::Ch3, 4 => Channel::Ch4, _ => return None })
}

/// The names of [`MATH_OPS`].
const MATH_NAMES: [&str; 7] = ["sub", "add", "mul", "div", "absdiff", "derivative", "integral"];

fn channel_arg(v: ScriptValue) -> Option<Channel> {
    v.as_number().filter(|n| n.fract() == 0.).and_then(|n| channel(n as i32))
}

fn measurement_stats(vm: &mut ScriptVm, ch: Channel) -> ScriptValue {
    let data = vm.with_cx(|cx| cx.get_global_ref::<Instrument>().map(|state| {
        let s = &state.statistics[ch.index()];
        let fresh = state.channel_frames()[ch.index()].is_some();
        (s.watching, s.gate, s.metric.token(), s.window, fresh.then_some(s.aperture).flatten(),
            s.current.ok().filter(|_| fresh), s.summary.filter(|_| fresh), if fresh {s.count()} else {0})
    }));
    let Some((watching, gate, metric, window, aperture, current, summary, count)) = data else { return NIL; };
    let obj = vm.new_object();
    let metric = vm.new_string(metric);
    let source = aperture.map(|a| vm.new_string(a.source)).unwrap_or(NIL);
    vm.set_value_def(obj, id_lut!(channel), ch.number() as f64);
    vm.set_value_def(obj, id_lut!(enabled), watching);
    vm.set_value_def(obj, id_lut!(metric), metric);
    vm.set_value_def(obj, id_lut!(source), source);
    vm.set_value_def(obj, id_lut!(start_percent), f64::from(gate[0]));
    vm.set_value_def(obj, id_lut!(end_percent), f64::from(gate[1]));
    vm.set_value_def(obj, id_lut!(window), window as f64);
    vm.set_value_def(obj, id_lut!(count), count as f64);
    for (id,value) in [(id_lut!(start_seconds),aperture.map(|a|a.first)), (id_lut!(end_seconds),aperture.map(|a|a.last)),
        (id_lut!(points),aperture.map(|a|a.points as f64)), (id_lut!(current),current),
        (id_lut!(min),summary.map(|s|s.min)), (id_lut!(max),summary.map(|s|s.max)),
        (id_lut!(mean),summary.map(|s|s.mean)), (id_lut!(deviation),summary.map(|s|s.deviation))] {
        vm.set_value_def(obj,id,value.map(ScriptValue::from).unwrap_or(NIL));
    }
    obj.into()
}

fn set_view(vm: &mut ScriptVm, meter: bool) {
    vm.with_cx_mut(|cx| {
        let s = cx.get_global::<Instrument>();
        s.set_meter(meter);
    });
}

#[path="instrument_status.rs"]
mod instrument_status;
use instrument_status::status;

fn panel(vm: &mut ScriptVm, code: &str, delta: i32) -> ScriptValue {
    if matches!(code, "horizontal_menu" | "menu") {
        if delta <= 0 { return FALSE; }
        vm.with_cx_mut(|cx| {
            let state = cx.get_global::<Instrument>();
            state.set_focus(!state.focus);
        });
        return TRUE;
    }
    if code == "channel_pair" {
        let Some((first, second)) = channel(delta / 10).zip(channel(delta % 10)).filter(|(a, b)| a != b) else {
            return fail(vm, "channel_pair expects two distinct channel numbers as decimal digits, e.g. 31 for CH3 then CH1");
        };
        return match vm.with_cx_mut(|cx| cx.get_global::<Instrument>().toggle_channel_pair(first, second)) {
            Ok(()) => TRUE,
            Err(message) => fail(vm, &message),
        };
    }
    if matches!(code, "multi1" | "multi2") && delta != 0 &&
        vm.with_cx_mut(|cx| cx.get_global::<Instrument>().adjust_cursor(usize::from(code == "multi2"), delta)) {
        return TRUE;
    }
    if code == "volts_div" && delta == 0 {
        vm.with_cx_mut(|cx| cx.get_global::<Instrument>().open_channel_settings());
        return TRUE;
    }
    if code == "time_div" && delta == 0 {
        vm.with_cx_mut(|cx| { cx.get_global::<Instrument>().toggle_wave_zoom(); });
        return TRUE;
    }
    if delta > 0 {
        match code {
            "auto" => return submit(vm, Control::Autoset),
            "clear" => return match vm.with_cx_mut(|cx| cx.get_global::<Instrument>().clear_display()) {
                Ok(()) => TRUE, Err(message) => fail(vm, &message),
            },
            "default" | "quick" | "touch_lock" | "math" | "logic" | "generator" => {
                vm.with_cx_mut(|cx| {
                    let state = cx.get_global::<Instrument>();
                    match code {
                        "default" => state.request_default_setup(),
                        "quick" => state.request_screenshot(),
                        "touch_lock" => state.toggle_touch_lock(),
                        "logic" => state.open_logic_settings(),
                        "generator" => state.set_generator_menu(true),
                        _ => state.set_render_mode(RenderMode::Spectrum),
                    }
                });
                return TRUE;
            }
            "cursor" => return vm.with_cx_mut(|cx| cx.get_global::<Instrument>().cycle_cursors()).into(),
            "navigate" | "play" => return vm.with_cx_mut(|cx| cx.get_global::<Instrument>().toggle_record_history()).into(),
            "back" | "forward" => return vm.with_cx_mut(|cx| cx.get_global::<Instrument>().step_record_history(if code == "back" { -1 } else { 1 })).into(),
            _ => {}
        }
    }
    if code == "multi1" {
        vm.with_cx_mut(|cx| {
            let state = cx.get_global::<Instrument>();
            if delta == 0 {
                state.mode_detents = 0;
                state.set_focus(!state.focus);
            } else {
                state.turn_mode_dial(delta);
            }
        });
        return TRUE;
    }
    if code == "reference" && delta > 0 {
        vm.with_cx_mut(|cx| {
            let s=cx.get_global::<Instrument>();
            s.inspect_raw(s.selected_channel());
            s.raw.tool=crate::raw_record::Tool::Reference;
        });
        return TRUE;
    }
    if code == "measure" {
        vm.with_cx_mut(|cx| cx.get_global::<Instrument>().toggle_multimeter());
        return TRUE;
    }
    if code == "trigger_menu" {
        vm.with_cx_mut(|cx| {
            let state = cx.get_global::<Instrument>();
            state.set_trigger_menu(!state.trigger_menu);
        });
        return TRUE;
    }
    if code == "trigger_slope" {
        let slope = vm.with_cx(|cx| cx.get_global_ref::<Instrument>()?.trigger().map(|t| t.slope));
        let next = match slope {
            Some(TriggerSlope::Rising) => TriggerSlope::Falling,
            Some(TriggerSlope::Falling) => TriggerSlope::Either,
            Some(TriggerSlope::Either) => TriggerSlope::Rising,
            None => return fail(vm, "Trigger slope readback is unavailable"),
        };
        return submit(vm, Control::TriggerSlope(next));
    }
    if let Some(ch) = code.strip_prefix("channel").and_then(|n| n.parse().ok()).and_then(channel) {
        if delta <= 0 { return FALSE; }
        return match vm.with_cx_mut(|cx| {
            let state = cx.get_global::<Instrument>();
            let command = state.channel_key_control(ch)?;
            state.set(command)
        }) {
            Ok(()) => TRUE, Err(message) => fail(vm, &message),
        };
    }
    if code == "single" { return submit(vm, Control::Single); }
    if code == "force" { return submit(vm, Control::ForceTrigger); }
    if code == "run_stop" {
        let running = vm.with_cx(|cx| {
            let state = cx.get_global_ref::<Instrument>()?;
            state.trigger().map(|t| t.status != TriggerStatus::Stopped)
                .or_else(|| state.frame().map(|f| f.running))
        });
        let Some(running) = running else { return FALSE; };
        return submit(vm, Control::Running(!running));
    }
    let Some((field, step)) = encoder(code, delta) else { return FALSE; };
    let result = vm.with_cx_mut(|cx| cx.get_global::<Instrument>().adjust(field, step));
    match result { Ok(()) => TRUE, Err(e) => fail(vm, &e) }
}

fn encoder(code: &str, delta: i32) -> Option<(Adjustment, i32)> {
    // The DHO panel encodes clockwise as +1. Both scale knobs zoom in,
    // horizontal position moves the trace right, vertical position moves it up.
    Some(match code {
        "volts_div" if delta != 0 => (Adjustment::VerticalScale, delta.saturating_neg()),
        "time_div" if delta != 0 => (Adjustment::TimeScale, delta.saturating_neg()),
        "vertical_offset" => (Adjustment::Offset, delta),
        "delay" | "horizontal_offset" => (Adjustment::Delay, delta.saturating_neg()),
        "trigger_level" => (Adjustment::Trigger, delta),
        _ => return None,
    })

}

fn number(vm: &ScriptVm, args: ScriptObject, id: LiveId) -> f64 {
    // NaN fails every limit.
    vm.value(args, id).as_number().unwrap_or(f64::NAN)
}

/// Sets the generator, leaving its output as it is. In one step where this app runs on the
/// instrument, else setting by setting over its remote control.
fn afg(vm: &mut ScriptVm, settings: Settings) -> ScriptValue {
    if let Err(error) = settings.check() { return fail(vm, &error); }
    if DIRECT.present() { return request(vm, Request::Configure(settings)); }
    let Some(on) = generator_settings(vm).map(|s| s.on) else { return fail(vm, "Open Generator to confirm the output state"); };
    for change in [Change::Wave(settings.wave), Change::Hz(settings.hz), Change::Vpp(settings.vpp), Change::Offset(settings.offset), Change::Duty(settings.duty), Change::Symmetry(settings.symmetry)] {
        // DC and noise have no frequency or amplitude of their own to send.
        if matches!(change, Change::Hz(v) if v <= 0.) { continue; }
        let sent = submit(vm, Control::Generator(change, on));
        if sent != TRUE { return sent; }
    }
    TRUE
}

fn request(vm: &mut ScriptVm, request: Request) -> ScriptValue {
    match DIRECT.submit(request) { Ok(_) => TRUE, Err(error) => fail(vm, &error) }
}

fn generator_settings(vm: &mut ScriptVm) -> Option<Settings> {
    vm.with_cx(|cx| cx.get_global_ref::<Instrument>()?.snapshot.as_ref()?.setup.generator)
}

/// A table from a list of -1..1 or from `fn(phase)`.
fn wave_table(vm: &mut ScriptVm, wave: ScriptValue) -> Result<Vec<i16>, String> {
    let Some(list) = wave.as_array() else { return bench::wave_from_script(vm, wave).map(|w| w.samples); };
    let len = vm.array_len(list);
    if !(2..=bench::WAVE_LEN).contains(&len) { return Err(format!("A waveform has 2 to {} points", bench::WAVE_LEN)); }
    (0..len).map(|i| {
        vm.array_index_trap(list, i).as_number().filter(|v| (-1.0..=1.0).contains(v)).map(|v| (v * 32767.).round() as i16)
            .ok_or_else(|| format!("Point {i} of the waveform is not a number from -1 to 1"))
    }).collect()
}

/// The present bench run, or the last one.
#[derive(Default)]
struct Bench { run: Option<Arc<BenchRun>> }

pub(crate) struct BenchRun {
    target: String,
    cancel: bench::BenchCancel,
    running: AtomicBool,
    report: Mutex<Option<bench::BenchReport>>,
}

impl BenchRun {
    /// The present run or the last one.
    pub(crate) fn current(cx: &mut Cx) -> Option<Arc<Self>> { cx.global::<Bench>().run.clone() }

    pub(crate) fn running(&self) -> bool { self.running.load(Ordering::Acquire) }

    pub(crate) fn cancel(&self) { self.cancel.cancel(); }

    /// The run in one line.
    pub(crate) fn summary(&self) -> String {
        let (passed, failed) = self.cancel.progress();
        let checks = format!("{passed} passed   ·   {failed} failed");
        if self.running() {
            let state = if self.cancel.cancelled() { "stopping" } else { "running" };
            return format!("Bench on {} {state}   ·   {checks}", self.target);
        }
        let error = self.report.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map_or_else(|| Some("the run was lost".to_owned()), |r| r.error.clone());
        match error {
            Some(error) => format!("Bench on {} ended: {error}", self.target),
            None => format!("Bench on {} done   ·   {checks}", self.target),
        }
    }
}

impl Drop for Bench {
    fn drop(&mut self) { if let Some(run) = &self.run { run.cancel.cancel(); } }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn bench_run(vm: &mut ScriptVm, script: bench::BenchScript, target: &str) -> Result<(), String> {
    /// Also when the worker unwinds.
    struct Finished(Arc<BenchRun>);
    impl Drop for Finished {
        fn drop(&mut self) { self.0.running.store(false, Ordering::Release); }
    }
    let run = Arc::new(BenchRun { target: target.to_owned(), cancel: Default::default(), running: AtomicBool::new(true), report: Mutex::new(None) });
    let dut = if target == "scope" { None } else {
        Some(bench::Dut::parse(target).ok_or("The target is scope, loopback, rc:1000 (its cutoff in Hz), gain:2 or clip:0.5")?)
    };
    if dut.is_none() { bench::ScopeBench::new(run.cancel.clone())?; }
    vm.with_cx_mut(|cx| {
        let state = cx.global::<Bench>();
        if state.run.as_ref().is_some_and(|run| run.running()) { return Err("A bench run is under way".into()); }
        state.run = Some(run.clone());
        let options = ThreadOptions { name: Some("dso-bench".into()), ..Default::default() };
        let finished = Finished(run);
        let worker = cx.thread_spawner().spawn_worker(options, move || {
            let run = &finished.0;
            let report = match dut {
                Some(dut) => bench::run_script(bench::SimBench::new(dut), &script, &run.cancel),
                None => match bench::ScopeBench::new(run.cancel.clone()) {
                    Ok(scope) => bench::run_script(scope, &script, &run.cancel),
                    Err(error) => bench::BenchReport { error: Some(error), ..Default::default() },
                },
            };
            *run.report.lock().unwrap_or_else(|e| e.into_inner()) = Some(report);
        });
        worker.map(|handle| handle.detach()).map_err(|error| format!("Starting the bench: {error}"))
    })
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn bench_run(_: &mut ScriptVm, _: bench::BenchScript, _: &str) -> Result<(), String> {
    Err("A bench runs in the desktop app or on the instrument".into())
}

fn bench_status(vm: &mut ScriptVm) -> ScriptValue {
    let Some(run) = vm.with_cx_mut(BenchRun::current) else { return NIL; };
    let running = run.running();
    let (passed, failed) = run.cancel.progress();
    let report = run.report.lock().unwrap_or_else(|e| e.into_inner()).clone();
    // NaN and the open end of a limit are nil: JSON has neither.
    let finite = |v: f64| if v.is_finite() { v.into() } else { NIL };
    let obj = vm.new_object();
    vm.set_value_def(obj, id_lut!(running), running);
    let error = match &report {
        Some(report) => report.error.clone(),
        None => (!running).then(|| "The run was lost".into()),
    };
    let report = report.unwrap_or_default();
    vm.set_value_def(obj, id_lut!(ok), !running && error.is_none() && report.ok());
    let error = error.map_or(NIL, |e| vm.new_string(&e));
    vm.set_value_def(obj, id_lut!(error), error);
    vm.set_value_def(obj, id_lut!(passed), passed as f64);
    vm.set_value_def(obj, id_lut!(failed), failed as f64);
    let checks = vm.heap_mut().new_array();
    for c in &report.checks {
        let check = vm.new_object();
        let (name, unit) = (vm.new_string(&c.name), vm.new_string(&c.unit));
        for (id, v) in [(id_lut!(name), name), (id_lut!(measured), finite(c.measured)), (id_lut!(min), finite(c.min)), (id_lut!(max), finite(c.max)), (id_lut!(unit), unit), (id_lut!(passed), c.passed.into())] {
            vm.set_value_def(check, id, v);
        }
        vm.heap_mut().array_push_unchecked(checks, check.into());
    }
    vm.set_value_def(obj, id_lut!(checks), checks);
    let points = vm.heap_mut().new_array();
    for p in &report.sweep_points {
        let point = vm.new_object();
        for (id, v) in [(id_lut!(hz), p.hz), (id_lut!(gain_db), p.gain_db), (id_lut!(phase_deg), p.phase_deg)] { vm.set_value_def(point, id, finite(v)); }
        vm.heap_mut().array_push_unchecked(points, point.into());
    }
    vm.set_value_def(obj, id_lut!(sweep_points), points);
    obj.into()
}

/// The channel's probe, and its mean in the probe's unit.
fn probe_status(vm: &mut ScriptVm, ch: Channel) -> ScriptValue {
    let (probe, mean) = vm.with_cx(|cx| {
        let state = cx.get_global_ref::<Instrument>()?;
        Some((state.probe(ch), state.channel_frames()[ch.index()].as_ref().map(|f| f.mean_volts)))
    }).unwrap_or_default();
    let Some(probe) = probe else { return NIL; };
    let ratio = probe.ratio();
    let obj = vm.new_object();
    let (kind, unit) = (vm.new_string(probe.kind().name()), vm.new_string(probe.unit()));
    // The frame's volts are the tip's already.
    let mean = mean.map_or(NIL, |v| vm.new_string(&probe.format_scaled(v / ratio)));
    for (id, v) in [(id_lut!(kind), kind), (id_lut!(value), probe.value().into()), (id_lut!(ratio), ratio.into()), (id_lut!(unit), unit), (id_lut!(mean), mean)] {
        vm.set_value_def(obj, id, v);
    }
    obj.into()
}

fn install_bench(vm: &mut ScriptVm, module: ScriptObject) {
    vm.add_method(module, id_lut!(afg_sine), script_args!(hz = NIL, vpp = NIL, offset = 0.0), |vm, args| {
        let s = Settings { wave: 0, hz: number(vm, args, id!(hz)), vpp: number(vm, args, id!(vpp)), offset: number(vm, args, id!(offset)), ..Default::default() };
        afg(vm, s)
    });
    vm.add_method(module, id_lut!(afg_square), script_args!(hz = NIL, vpp = NIL, offset = 0.0, duty = 50.0), |vm, args| {
        let s = Settings { wave: 1, hz: number(vm, args, id!(hz)), vpp: number(vm, args, id!(vpp)), offset: number(vm, args, id!(offset)), duty: number(vm, args, id!(duty)), ..Default::default() };
        afg(vm, s)
    });
    vm.add_method(module, id_lut!(afg_ramp), script_args!(hz = NIL, vpp = NIL, offset = 0.0, symmetry = 50.0), |vm, args| {
        let s = Settings { wave: 2, hz: number(vm, args, id!(hz)), vpp: number(vm, args, id!(vpp)), offset: number(vm, args, id!(offset)), symmetry: number(vm, args, id!(symmetry)), ..Default::default() };
        afg(vm, s)
    });
    vm.add_method(module, id_lut!(afg_pulse), script_args!(hz = NIL, vpp = NIL, offset = 0.0, duty = 50.0), |vm, args| {
        let s = Settings { wave: 3, hz: number(vm, args, id!(hz)), vpp: number(vm, args, id!(vpp)), offset: number(vm, args, id!(offset)), duty: number(vm, args, id!(duty)), ..Default::default() };
        afg(vm, s)
    });
    vm.add_method(module, id_lut!(afg_noise), script_args!(vpp = NIL, offset = 0.0), |vm, args| {
        let s = Settings { wave: 4, vpp: number(vm, args, id!(vpp)), offset: number(vm, args, id!(offset)), ..Default::default() };
        afg(vm, s)
    });
    vm.add_method(module, id_lut!(afg_dc), script_args!(volts = NIL), |vm, args| {
        let s = Settings { wave: 5, offset: number(vm, args, id!(volts)), ..Default::default() };
        afg(vm, s)
    });
    vm.add_method(module, id_lut!(afg_arb), script_args!(wave = NIL, hz = NIL, vpp = NIL, offset = 0.0), |vm, args| {
        let s = Settings { wave: 6, hz: number(vm, args, id!(hz)), vpp: number(vm, args, id!(vpp)), offset: number(vm, args, id!(offset)), ..Default::default() };
        if let Err(error) = s.check() { return fail(vm, &error); }
        let wave = vm.value(args, id!(wave));
        match wave_table(vm, wave) {
            Ok(table) => { let sent = request(vm, Request::Table(table)); if sent == TRUE { request(vm, Request::Configure(s)) } else { sent } }
            Err(error) => fail(vm, &error),
        }
    });
    vm.add_method(module, id_lut!(afg_output), script_args!(on = NIL), |vm, args| {
        let Some(on) = vm.value(args, id!(on)).as_bool() else { return fail(vm, "afg_output expects a boolean"); };
        if DIRECT.present() { return request(vm, Request::Output(on)); }
        let Some(before) = generator_settings(vm).map(|s| s.on) else { return fail(vm, "Open Generator to confirm the output state"); };
        submit(vm, Control::Generator(Change::Output(on), before))
    });
    vm.add_method(module, id_lut!(afg_level_cal), script_args!(range = NIL, amp_per_volt = NIL, offset_zero = NIL, offset_per_volt = NIL), |vm, args| {
        let Some(range) = vm.value(args, id!(range)).as_number().filter(|v| v.fract() == 0. && (16.0..=31.0).contains(v)) else {
            return fail(vm, "afg_level_cal expects an output range from 16 to 31, amplitude codes per volt of peak, the offset code of 0 V and offset codes per volt");
        };
        let cal = LevelCal { range: range as u32, amp_per_volt: number(vm, args, id!(amp_per_volt)), offset_zero: number(vm, args, id!(offset_zero)), offset_per_volt: number(vm, args, id!(offset_per_volt)) };
        request(vm, Request::LevelCal(cal))
    });
    vm.add_method(module, id_lut!(afg_status), script_args!(), |vm, _| {
        let settings = generator_settings(vm);
        let obj = vm.new_object();
        vm.set_value_def(obj, id_lut!(direct), DIRECT.present());
        let error = DIRECT.error().map_or(NIL, |e| vm.new_string(&e));
        vm.set_value_def(obj, id_lut!(error), error);
        let Some(s) = settings else { return obj.into(); };
        let wave = vm.new_string(crate::generator::WAVES[s.wave].0);
        for (id, v) in [(id_lut!(on), s.on.into()), (id_lut!(wave), wave), (id_lut!(hz), s.hz.into()), (id_lut!(vpp), s.vpp.into()), (id_lut!(offset), s.offset.into()), (id_lut!(duty), s.duty.into()), (id_lut!(symmetry), s.symmetry.into())] {
            vm.set_value_def(obj, id, v);
        }
        obj.into()
    });
    vm.add_method(module, id_lut!(probe_type), script_args!(number = NIL, kind = NIL, value = 1.0), |vm, args| {
        let Some(ch) = channel_arg(vm.value(args, id!(number))) else { return fail(vm, "probe_type expects channel 1 to 4"); };
        let kind = vm.value(args, id!(kind));
        if kind.is_nil() { return probe_status(vm, ch); }
        let probe = ProbeKind::parse(&vm.cast_to_string(kind)).and_then(|kind| ProbeType::new(kind, number(vm, args, id!(value))));
        let Some(probe) = probe else { return fail(vm, "probe_type expects voltage, current or differential and a positive ratio (current: volts per ampere)"); };
        match vm.with_cx_mut(|cx| cx.get_global::<Instrument>().set_probe(ch, probe)) { Ok(()) => TRUE, Err(e) => fail(vm, &e) }
    });
    // A simulated device unless the script names the scope: that one puts voltage on GEN OUT.
    vm.add_method(module, id_lut!(bench_run), script_args!(script = NIL, target = NIL), |vm, args| {
        let (script, target) = (vm.value(args, id!(script)), vm.value(args, id!(target)));
        let script = match script.as_object().and_then(|f| vm.fn_image(f)) {
            Some(image) => bench::BenchScript::Function(image),
            None if script.is_string_like() => bench::BenchScript::Source(vm.cast_to_string(script).to_string()),
            None => return fail(vm, "bench_run expects a function without arguments or source text"),
        };
        let target = if target.is_nil() { "loopback".to_owned() } else { vm.cast_to_string(target).to_string() };
        match bench_run(vm, script, &target) { Ok(()) => TRUE, Err(error) => fail(vm, &error) }
    });
    vm.add_method(module, id_lut!(bench_status), script_args!(), |vm, _| bench_status(vm));
    vm.add_method(module, id_lut!(bench_cancel), script_args!(), |vm, _| {
        vm.with_cx_mut(BenchRun::current).inspect(|run| run.cancel()).is_some().into()
    });
}

pub fn install(vm: &mut ScriptVm) {
    let module = vm.new_module(id_lut!(dso));
    install_bench(vm, module);
    crate::panels::install_shaders(vm);
    crate::bus_api::install(vm,module);
    crate::fra_api::install(vm,module);
    crate::replay_api::install(vm,module);
    crate::network_panel::install(vm,module);
    crate::component_panel::install(vm,module);
    crate::usb_gadget_panel::install(vm,module);
    crate::audio_panel::install(vm,module);
    crate::replay_drive::install(vm,module);
    vm.add_method(module,id_lut!(generator_menu),script_args!(open=NIL),|vm,args|{
        let Some(open)=vm.value(args,id!(open)).as_bool() else{return fail(vm,"Expected generator menu visibility");};
        vm.with_cx_mut(|cx|cx.get_global::<Instrument>().set_generator_menu(open));TRUE
    });
    vm.add_method(module,id_lut!(generator_set),script_args!(key=NIL,value=NIL,expected=NIL),|vm,args|{
        let key=vm.value(args,id!(key)); let key=vm.cast_to_string(key);
        let val=vm.value(args,id!(value));
        let value=val.as_number().map(|n|n.to_string()).or_else(||val.as_bool().map(|v|v.to_string())).unwrap_or_else(||vm.cast_to_string(val).to_string());
        let Some(change)=crate::generator::Change::parse(&key,&value) else{return fail(vm,"Invalid generator setting");};
        let expected=vm.value(args,id!(expected));
        let on=if expected.is_nil(){vm.with_cx(|cx|cx.get_global_ref::<Instrument>()?.snapshot.as_ref()?.setup.generator.map(|s|s.on))}else{expected.as_bool()};
        let Some(on)=on else{return fail(vm,"Open Generator to confirm the output state");};
        submit(vm,Control::Generator(change,on))
    });
    vm.add_method(module, id_lut!(status), script_args!(), |vm, _| status(vm));
    raw_api::install(vm,module);
    vm.add_method(module,id_lut!(persistence_time),script_args!(duration=NIL),|vm,args| {
        let value=vm.value(args,id!(duration));let name=vm.cast_to_string(value);
        let Some(mode)=crate::persistence::Persistence::ALL.into_iter().find(|v|v.name()==name) else{return fail(vm,"Expected auto, min, 100ms, 200ms, 500ms, 1s, 2s, 5s, 10s or infinite");};
        vm.with_cx_mut(|cx|{let s=cx.get_global::<Instrument>();s.appearance.set_persistence(mode);s.dirty=true;});TRUE
    });
    vm.add_method(module,id_lut!(waveform_freeze),script_args!(on=NIL),|vm,args|{
        let Some(hold)=vm.value(args,id!(on)).as_bool() else {return fail(vm,"Expected a boolean");};
        vm.with_cx_mut(|cx|{let s=cx.get_global::<Instrument>();s.appearance.hold_history=hold;s.dirty=true;});TRUE
    });
    vm.add_method(module,id_lut!(clear_phosphor),script_args!(),|vm,_|{
        vm.with_cx_mut(|cx|{let s=cx.get_global::<Instrument>();s.appearance.clear_phosphor();s.dirty=true;});TRUE
    });
    vm.add_method(module,id_lut!(graticule),script_args!(mode=NIL),|vm,args|{
        use crate::display_appearance::Grid;
        let v=vm.value(args,id!(mode));
        let grid=match vm.cast_to_string(v).as_str() {"full"=>Grid::Full,"half"=>Grid::Half,"none"=>Grid::None,_=>return fail(vm,"Expected full, half or none")};
        vm.with_cx_mut(|cx|{let s=cx.get_global::<Instrument>();s.appearance.grid=grid;s.dirty=true;});TRUE
    });
    vm.add_method(module, id_lut!(trace_style), script_args!(style=NIL), |vm,args| {
        let value = vm.value(args,id!(style));
        let dots = match vm.cast_to_string(value).as_str() {
            "vector" => false, "dots" => true, _ => return fail(vm,"Expected vector or dots"),
        };
        vm.with_cx_mut(|cx| { let s = cx.get_global::<Instrument>(); s.appearance.set_sample_dots(dots); s.dirty = true; });
        TRUE
    });
    vm.add_method(module, id_lut!(color_grade), script_args!(on=NIL), |vm,args| {
        let Some(on) = vm.value(args,id!(on)).as_bool() else { return fail(vm,"Expected a boolean"); };
        vm.with_cx_mut(|cx| { let s = cx.get_global::<Instrument>(); s.appearance.set_color_grade(on); s.dirty = true; });
        TRUE
    });
    vm.add_method(module, id_lut!(show_scale), script_args!(on=NIL), |vm,args| {
        let Some(show) = vm.value(args,id!(on)).as_bool() else { return fail(vm,"Expected a boolean"); };
        vm.with_cx_mut(|cx| { let s = cx.get_global::<Instrument>(); s.appearance.show_scale = show; s.dirty = true; });
        TRUE
    });
    // On-demand per-pass paint serials include cold-start work before a GPU
    // profiler attaches. Merely allocating a Gauss pass does not advance it.
    vm.add_method(module,id_lut!(render_passes),script_args!(),|vm,_args|{
        let passes=vm.with_cx(|cx|cx.passes.id_iter().enumerate().filter_map(|(index,id)|{
            let p=&cx.passes[id];
            (!p.debug_name.is_empty() || p.main_draw_list_id.is_some()).then(||
                (index,p.debug_name.clone(),p.painted_serial,p.main_draw_list_id.is_some()))
        }).collect::<Vec<_>>());
        let list=vm.heap_mut().new_array();
        for (id,name,serial,recorded) in passes {
            let row=vm.new_object();
            let name=vm.new_string(&name);
            vm.set_value_def(row,id_lut!(id),id as f64);
            vm.set_value_def(row,id_lut!(name),name);
            vm.set_value_def(row,id_lut!(last_paint),serial as f64);
            vm.set_value_def(row,id_lut!(recorded),recorded);
            vm.heap_mut().array_push_unchecked(list,row.into());
        }
        list.into()
    });
    vm.add_method(module, id_lut!(themes), script_args!(), |vm, _| {
        let names = vm.heap_mut().new_array();
        for theme in crate::display_appearance::Theme::ALL {
            let name = vm.new_string(theme.name());
            vm.heap_mut().array_push_unchecked(names, name);
        }
        names.into()
    });
    vm.add_method(module,id_lut!(theme),script_args!(name=NIL),|vm,args|{
        let value=vm.value(args,id!(name));
        if value.is_nil() {
            let name=vm.with_cx(|cx|cx.get_global_ref::<Instrument>().map_or_else(|| crate::display_appearance::Theme::default().name(), |s| s.theme.name()));
            return vm.new_string(name);
        }
        let Some(theme)=crate::display_appearance::Theme::parse(&vm.cast_to_string(value)) else { return fail(vm,"Unknown theme. Call mod.dso.themes() for the available names."); };
        match vm.with_cx_mut(|cx|cx.get_global::<Instrument>().set_theme(theme)) {
            Ok(()) => TRUE, Err(e) => fail(vm,&format!("Saving theme: {e}")),
        }
    });
    use crate::display_appearance::Percent;
    for (method,setting) in [(id_lut!(grid_brightness),Percent::Grid),(id_lut!(trace_intensity),Percent::Trace),
        (id_lut!(cursor_brightness),Percent::Cursor),(id_lut!(window_transparency),Percent::Transparency)] {
        vm.add_method(module,method,script_args!(percent=NIL),move|vm,args|{
            let lo=f64::from(setting.minimum());
            let Some(v)=vm.value(args,id!(percent)).as_number().filter(|v|v.fract()==0. && (lo..=100.).contains(v)) else {return fail(vm,"Expected an integer percentage within the control range");};
            vm.with_cx_mut(|cx|{let s=cx.get_global::<Instrument>();*setting.field(&mut s.appearance)=v as u8;s.dirty=true;});TRUE
        });
    }
    vm.add_method(module,id_lut!(trace_weight),script_args!(width=NIL),|vm,args| {
        let Some(weight) = vm.value(args,id!(width)).as_number() else { return fail(vm,"Expected a trace width between 1 and 6"); };
        vm.with_cx_mut(|cx| cx.get_global::<Instrument>().set_trace_weight(weight)).into()
    });
    vm.add_method(module,id_lut!(logic_enabled),script_args!(value=NIL),|vm,args| {
        match vm.value(args,id!(value)).as_bool() {
            Some(on) => submit(vm,Control::LogicEnabled(on)), None => fail(vm,"logic_enabled expects a boolean"),
        }
    });
    vm.add_method(module,id_lut!(logic_line),script_args!(number=NIL,value=NIL),|vm,args| {
        let n = vm.value(args,id!(number)).as_number().filter(|v| v.fract()==0. && (0.0..=15.0).contains(v));
        match (n,vm.value(args,id!(value)).as_bool()) {
            (Some(n),Some(on)) => submit(vm,Control::LogicLine(n as u8,on)), _ => fail(vm,"Expected line 0–15 and a boolean"),
        }
    });
    vm.add_method(module,id_lut!(logic_threshold),script_args!(pod=NIL,volts=NIL),|vm,args| {
        let pod = vm.value(args,id!(pod)).as_number().filter(|v| *v == 1. || *v == 2.);
        match (pod,vm.value(args,id!(volts)).as_number()) {
            (Some(n),Some(v)) => submit(vm,Control::LogicThreshold(n as u8,v)), _ => fail(vm,"Expected pod 1 or 2 and threshold volts"),
        }
    });
    vm.add_method(module,id_lut!(logic_word),script_args!(index=NIL),|vm,args| {
        let Some(index) = vm.value(args,id!(index)).as_number().filter(|v| v.is_finite() && v.fract()==0. && *v>=0.) else { return NIL; };
        vm.with_cx(|cx| {
            let state = cx.get_global_ref::<Instrument>()?;
            let d = state.capture.as_ref()?.logic();
            d.trace.as_ref()?.words.get(index as usize).map(|v| ScriptValue::from(f64::from(*v)))
        }).unwrap_or(NIL)
    });
    type Numeric = fn(f64) -> Control;
    for (name, positive, make) in [
        (id_lut!(volts_div), true, Control::VoltsPerDiv as Numeric),
        (id_lut!(time_div), true, Control::SecondsPerDiv as Numeric),
        (id_lut!(offset), false, Control::OffsetVolts as Numeric),
        (id_lut!(delay), false, Control::DelaySeconds as Numeric),
        (id_lut!(trigger_level), false, Control::TriggerLevel as Numeric),
    ] {
        vm.add_method(module, name, script_args!(value = NIL), move |vm, args| {
            let v = vm.value(args, id!(value)).as_number();
            match v.filter(|v| v.is_finite() && (!positive || *v > 0.)) {
                Some(v) => submit(vm, make(v)),
                None => fail(vm, if positive {"Scale must be finite and positive"} else {"A finite number is required"}),
            }
        });
    }
    for (name, make) in [
        (id_lut!(channel_volts_div), Control::ChannelVoltsPerDiv as fn(Channel, f64) -> Control),
        (id_lut!(channel_input_scale_step), Control::ChannelInputScaleStep),
        (id_lut!(channel_offset), Control::ChannelOffset),
    ] {
        vm.add_method(module, name, script_args!(number = NIL, value = NIL), move |vm, args| {
            let ch = channel_arg(vm.value(args, id!(number)));
            match (ch, vm.value(args, id!(value)).as_number()) {
                (Some(ch), Some(value)) => submit(vm, make(ch, value)),
                _ => fail(vm, "Expected channel 1 to 4 and a numeric setting"),
            }
        });
    }
    vm.add_method(module, id_lut!(channel_probe), script_args!(number = NIL, ratio = NIL), |vm, args| {
        match (channel_arg(vm.value(args, id!(number))), vm.value(args, id!(ratio)).as_number()) {
            (Some(ch), Some(ratio)) => submit(vm, Control::ProbeRatio(ch, ratio)),
            _ => fail(vm, "channel_probe expects channel 1 to 4 and a positive numeric ratio"),
        }
    });
    vm.add_method(module, id_lut!(channel_bandwidth), script_args!(number = NIL, value = NIL), |vm, args| {
        let value = vm.value(args, id!(value));
        match (channel_arg(vm.value(args, id!(number))), crate::input_options::Bandwidth::parse(&vm.cast_to_string(value))) {
            (Some(ch), Some(band)) => submit(vm, Control::Bandwidth(ch, band)),
            _ => fail(vm, "channel_bandwidth expects a channel and a filter such as AUTO, OFF or 20M"),
        }
    });
    vm.add_method(module, id_lut!(channel_coupling), script_args!(number = NIL, value = NIL), |vm, args| {
        let ch = channel_arg(vm.value(args, id!(number)));
        let value = vm.value(args, id!(value));
        match (ch, Coupling::parse(&vm.cast_to_string(value))) {
            (Some(ch), Ok(c)) => submit(vm, Control::ChannelCoupling(ch, c)),
            _ => fail(vm, "channel_coupling expects channel 1 to 4 and DC, AC or GND"),
        }
    });
    vm.add_method(module, id_lut!(running), script_args!(value = NIL), |vm, args| {
        match vm.value(args, id!(value)).as_bool() {
            Some(on) => submit(vm, Control::Running(on)), None => fail(vm, "running expects a boolean"),
        }
    });
    vm.add_method(module, id_lut!(channel), script_args!(value = NIL), |vm, args| {
        match vm.value(args, id!(value)).as_number().filter(|v| v.fract() == 0.).and_then(|v| channel(v as i32)) {
            Some(ch) => submit(vm, Control::SelectChannel(ch)), None => fail(vm, "channel expects an integer from 1 to 4"),
        }
    });
    vm.add_method(module, id_lut!(focus_channel), script_args!(number = NIL), |vm, args| {
        let Some(ch) = channel_arg(vm.value(args, id!(number))) else {
            return fail(vm, "focus_channel expects channel 1 to 4");
        };
        if vm.with_cx_mut(|cx| cx.get_global::<Instrument>().focus_pane_channel(ch)) { TRUE } else { FALSE }
    });
    vm.add_method(module, id_lut!(toggle_channel), script_args!(number = NIL), |vm, args| {
        match channel_arg(vm.value(args, id!(number))) {
            Some(ch) => submit(vm, Control::ToggleChannel(ch)), None => fail(vm, "toggle_channel expects channel 1 to 4"),
        }
    });
    vm.add_method(module, id_lut!(channel_layout), script_args!(value = NIL), |vm, args| {
        let value = vm.value(args, id!(value));
        let Some(layout) = ChannelLayout::from_name(&vm.cast_to_string(value)) else {
            return fail(vm, "channel_layout expects rows, columns, grid or overlay");
        };
        vm.with_cx_mut(|cx| cx.get_global::<Instrument>().set_channel_layout(layout));
        TRUE
    });
    for (name, enable) in [(id_lut!(merge_channels), false), (id_lut!(enable_pair), true)] {
        vm.add_method(module, name, script_args!(a = NIL, b = NIL), move |vm, args| {
            let ch = |value: ScriptValue| value.as_number().filter(|n| n.fract() == 0.).and_then(|n| channel(n as i32));
            let (Some(a), Some(b)) = (ch(vm.value(args, id!(a))), ch(vm.value(args, id!(b)))) else {
                return fail(vm, "expected two channel numbers from 1 to 4");
            };
            if enable {
                if a == b { return fail(vm, "enable_pair expects two distinct channels"); }
                return submit(vm, Control::EnablePair(a, b));
            }
            vm.with_cx_mut(|cx| cx.get_global::<Instrument>().merge_channels(a, b)).into()
        });
    }
    vm.add_method(module, id_lut!(unmerge_channel), script_args!(a = NIL), |vm, args| {
        let Some(ch) = vm.value(args, id!(a)).as_number().filter(|n| n.fract() == 0.).and_then(|n| channel(n as i32)) else {
            return fail(vm, "unmerge_channel expects a channel number from 1 to 4");
        };
        vm.with_cx_mut(|cx| cx.get_global::<Instrument>().unmerge_channel(ch)).into()
    });
    vm.add_method(module, id_lut!(pane_overlay), script_args!(number = NIL, kind = NIL, on = NIL), |vm, args| {
        let kind = vm.value(args, id!(kind));
        let kind = crate::pane_overlays::PaneOverlay::from_name(&vm.cast_to_string(kind));
        let (Some(ch), Some(kind), Some(on)) = (channel_arg(vm.value(args, id!(number))), kind, vm.value(args, id!(on)).as_bool()) else {
            return fail(vm, "pane_overlay expects channel 1 to 4, math, fft or la, and a boolean");
        };
        match vm.with_cx_mut(|cx| cx.get_global::<Instrument>().set_pane_overlay(ch, kind, on)) {
            Ok(()) => TRUE, Err(err) => fail(vm, &err),
        }
    });
    vm.add_method(module, id_lut!(phase_inputs), script_args!(view = NIL, x = NIL, y = NIL), |vm, args| {
        let (Some(view), Some(x), Some(y)) = (channel_arg(vm.value(args, id!(view))), channel_arg(vm.value(args, id!(x))), channel_arg(vm.value(args, id!(y))))
            else { return fail(vm, "phase_inputs(view, x, y) expects analog channels 1 to 4"); };
        if x == y { return fail(vm, "X and Y must be distinct analog channels"); }
        vm.with_cx_mut(|cx| cx.get_global::<Instrument>().set_phase_inputs(view, [x, y]));
        TRUE
    });
    // Without a kind it reads the channel's filter.
    vm.add_method(module, id_lut!(prefilter), script_args!(number = NIL, kind = NIL, first = NIL, second = NIL), |vm, args| {
        let Some(ch) = channel_arg(vm.value(args, id!(number))) else { return fail(vm, "prefilter expects channel 1 to 4"); };
        let kind = vm.value(args, id!(kind));
        if !kind.is_nil() {
            let filter = Filter::parse(&vm.cast_to_string(kind));
            let [first, second] = [id!(first), id!(second)].map(|id| Some(vm.value(args, id)).filter(|v| !v.is_nil()).map(|v| v.as_number().unwrap_or(f64::NAN)));
            let config = filter.and_then(|f| f.with(first, second, vm.with_cx(|cx| cx.get_global_ref::<Instrument>().map_or(f64::NAN, |s| s.filter_rate(ch)))));
            let Some(config) = config else {
                return fail(vm, "prefilter expects off, notch50, notch60, lowpass, highpass, bandpass, boxcar or median and positive numbers");
            };
            vm.with_cx_mut(|cx| cx.get_global::<Instrument>().set_prefilter(ch, config));
        }
        let name = vm.with_cx(|cx| cx.get_global_ref::<Instrument>().and_then(|s| s.prefilter_badge(ch))).map_or_else(|| "off".into(), |badge| badge.to_string());
        vm.new_string(&name)
    });
    vm.add_method(module, id_lut!(math), script_args!(view = NIL, op = NIL, delay = 0.0), |vm, args| {
        let Some(view) = channel_arg(vm.value(args, id!(view))) else { return fail(vm, "math expects the pane of channel 1 to 4"); };
        let op = vm.value(args, id!(op));
        if op.as_bool() == Some(false) {
            vm.with_cx_mut(|cx| cx.get_global::<Instrument>().set_math(view, |math| math.enabled = false));
            return TRUE;
        }
        let name = vm.cast_to_string(op).to_string();
        let op = MATH_NAMES.iter().position(|n| *n == name).map(|i| MATH_OPS[i]);
        let delay = vm.value(args, id!(delay)).as_number().filter(|v| v.is_finite());
        let (Some(op), Some(delay)) = (op, delay) else {
            return fail(vm, "math(view, op, delay) expects sub, add, mul, div, absdiff, derivative, integral or false, and seconds");
        };
        vm.with_cx_mut(|cx| {
            let s = cx.get_global::<Instrument>();
            s.set_math(view, |math| (math.enabled, math.op, math.delay_b_s) = (true, op, delay));
            s.set_channel_render_mode(view, RenderMode::Phase);
        });
        TRUE
    });
    vm.add_method(module, id_lut!(measurement_statistics), script_args!(number=NIL, metric=NIL, start=NIL, end=NIL, window=NIL), |vm,args| {
        let Some(ch) = channel_arg(vm.value(args,id!(number))) else { return fail(vm,"Expected CH1–CH4"); };
        let token = vm.value(args,id!(metric));
        let token = vm.cast_to_string(token);
        let Some(metric) = crate::gated_measurement::Metric::ALL.into_iter().find(|m| m.token()==token) else { return fail(vm,"Unknown measurement metric"); };
        let integer = |v: ScriptValue, max: f64| v.as_number().filter(|n| n.fract()==0. && (0.0..=max).contains(n));
        let (Some(lo),Some(hi),Some(window)) = (integer(vm.value(args,id!(start)),100.),integer(vm.value(args,id!(end)),100.),integer(vm.value(args,id!(window)),256.)) else { return fail(vm,"Expected integer gate percentages and 1–256 acquisitions"); };
        if lo>=hi || window<1. { return fail(vm,"Expected start < end and at least one acquisition"); }
        vm.with_cx_mut(|cx| {
            let state=cx.get_global::<Instrument>();
            state.statistics[ch.index()].configure([lo as u8,hi as u8],metric,window as usize);
            state.refresh_statistics(ch);
        });
        TRUE
    });
    vm.add_method(module, id_lut!(reset_measurement_statistics), script_args!(number=NIL), |vm,args| {
        let Some(ch) = channel_arg(vm.value(args,id!(number))) else { return fail(vm,"Expected CH1–CH4"); };
        vm.with_cx_mut(|cx| {
            let state=cx.get_global::<Instrument>(); state.statistics[ch.index()].clear(); state.dirty=true;
        }); TRUE
    });
    vm.add_method(module, id_lut!(channel_fft_comparison), script_args!(number=NIL, value=NIL), |vm,args| {
        let Some(ch) = channel_arg(vm.value(args,id!(number))) else { return fail(vm,"expected analog channel 1–4"); };
        let value = vm.value(args,id!(value));
        let Some(mode) = crate::spectrum::CompareMode::parse(&vm.cast_to_string(value)) else { return fail(vm,"expected live, average or max_hold"); };
        vm.with_cx_mut(|cx| cx.get_global::<Instrument>().set_fft_comparison(ch,mode));
        TRUE
    });
    vm.add_method(module, id_lut!(clear_fft_comparison), script_args!(number=NIL), |vm,args| {
        let Some(ch) = channel_arg(vm.value(args,id!(number))) else { return fail(vm,"expected analog channel 1–4"); };
        vm.with_cx_mut(|cx| cx.get_global::<Instrument>().clear_fft_comparison(ch));
        TRUE
    });
    vm.add_method(module, id_lut!(channel_fft_markers), script_args!(number=NIL, visible=NIL), |vm, args| {
        match (channel_arg(vm.value(args, id!(number))), vm.value(args, id!(visible)).as_bool()) {
            (Some(ch), Some(show)) => { vm.with_cx_mut(|cx| cx.get_global::<Instrument>().set_fft_markers(ch,show)); TRUE }
            _ => fail(vm, "channel_fft_markers expects a channel number (1–4) and boolean"),
        }
    });
    vm.add_method(module, id_lut!(channel_render_mode), script_args!(number = NIL, value = NIL), |vm, args| {
        let Some(ch) = channel_arg(vm.value(args, id!(number))) else {
            return fail(vm, "channel_render_mode expects channel 1 to 4");
        };
        let value = vm.value(args, id!(value));
        let name = vm.cast_to_string(value);
        if name == "meter" {
            vm.with_cx_mut(|cx| cx.get_global::<Instrument>().set_channel_meter(ch, true));
        } else if let Some(mode) = RenderMode::from_name(&name) {
            vm.with_cx_mut(|cx| cx.get_global::<Instrument>().set_channel_render_mode(ch, mode));
        } else { return fail(vm, "unknown channel render mode"); }
        TRUE
    });
    vm.add_method(module, id_lut!(channel_enabled), script_args!(number = NIL, enabled = NIL), |vm, args| {
        let channel = vm.value(args, id!(number)).as_number().filter(|v| v.fract() == 0.).and_then(|v| channel(v as i32));
        let enabled = vm.value(args, id!(enabled)).as_bool();
        let (Some(channel), Some(enabled)) = (channel, enabled) else { return fail(vm, "channel_enabled expects a channel number from 1 to 4 and a boolean"); };
        submit(vm, Control::ChannelEnabled(channel, enabled))
    });
    vm.add_method(module, id_lut!(coupling), script_args!(value = NIL), |vm, args| {
        let v = vm.value(args, id!(value));
        match vm.cast_to_string(v).as_str() {
            "DC" => submit(vm, Control::Coupling(Coupling::DC)),
            "AC" => submit(vm, Control::Coupling(Coupling::AC)),
            "GND" => submit(vm, Control::Coupling(Coupling::Ground)),
            _ => fail(vm, "coupling expects DC, AC or GND"),
        }
    });
    vm.add_method(module,id_lut!(trigger_path),script_args!(open=NIL),|vm,args|{
        let Some(open)=vm.value(args,id!(open)).as_bool() else{return fail(vm,"Expected boolean trigger_path visibility");};
        vm.with_cx_mut(|cx|{let s=cx.get_global::<Instrument>();if open{s.set_trigger_menu(true);}s.trigger_path_open=open;s.dirty=true;});
        TRUE
    });
    vm.add_method(module, id_lut!(trigger_setting), script_args!(key=NIL,value=NIL), |vm,args| {
        let key=vm.value(args,id!(key)); let key=vm.cast_to_string(key);
        let val=vm.value(args,id!(value));
        let val=val.as_number().map(|n|n.to_string()).unwrap_or_else(||vm.cast_to_string(val).to_string());
        match crate::trigger_family::Setting::parse(&key,&val) {
            Some(s)=>submit(vm, Control::TriggerSetting(s)), None=>fail(vm,"Unknown trigger setting or invalid value"),
        }
    });
    vm.add_method(module, id_lut!(trigger_sweep), script_args!(value = NIL), |vm, args| {
        let value = vm.value(args, id!(value));
        match vm.cast_to_string(value).parse::<TriggerSweep>() {
            Ok(sweep) => submit(vm, Control::TriggerSweep(sweep)),
            Err(_) => fail(vm, "trigger_sweep expects free, auto, normal or single"),
        }
    });
    vm.add_method(module, id_lut!(trigger_source), script_args!(value = NIL), |vm, args| {
        let n = vm.value(args, id!(value)).as_number().filter(|v| v.fract() == 0.0);
        match n.and_then(|v| channel(v as i32)) {
            Some(ch) => submit(vm, Control::TriggerSource(ch)),
            None => fail(vm, "trigger_source expects an analog channel number from 1 to 4"),
        }
    });
    vm.add_method(module, id_lut!(trigger_slope), script_args!(value = NIL), |vm, args| {
        let value = vm.value(args, id!(value));
        match vm.cast_to_string(value).parse::<TriggerSlope>() {
            Ok(slope) => submit(vm, Control::TriggerSlope(slope)),
            Err(_) => fail(vm, "trigger_slope expects rising, falling or either"),
        }
    });
    vm.add_method(module, id_lut!(trigger_menu), script_args!(open = NIL), |vm, args| {
        let Some(open) = vm.value(args, id!(open)).as_bool() else { return fail(vm, "trigger_menu expects a boolean"); };
        vm.with_cx_mut(|cx| cx.get_global::<Instrument>().set_trigger_menu(open));
        TRUE
    });
    vm.add_method(module, id_lut!(screen_sync), script_args!(enabled = NIL), |vm, args| {
        let Some(on) = vm.value(args, id!(enabled)).as_bool() else { return fail(vm, "screen_sync expects a boolean"); };
        vm.with_cx_mut(|cx| cx.get_global::<Instrument>().set_screen_sync(on));
        TRUE
    });
    vm.add_method(module, id_lut!(focus), script_args!(value = NIL), |vm, args| {
        let Some(focus) = vm.value(args, id!(value)).as_bool() else { return fail(vm, "focus expects a boolean"); };
        vm.with_cx_mut(|cx| cx.get_global::<Instrument>().set_focus(focus));
        TRUE
    });
    vm.add_method(module, id_lut!(single), script_args!(), |vm, _| submit(vm, Control::Single));
    vm.add_method(module, id_lut!(autoset), script_args!(), |vm, _| submit(vm, Control::Autoset));
    vm.add_method(module, id_lut!(reset_setup), script_args!(), |vm, _| submit(vm, Control::DefaultSetup));
    vm.add_method(module, id_lut!(clear_display), script_args!(), |vm, _| {
        match vm.with_cx_mut(|cx| cx.get_global::<Instrument>().clear_display()) {
            Ok(()) => TRUE, Err(error) => fail(vm, &error),
        }
    });
    vm.add_method(module, id_lut!(numbers_mode), script_args!(value = NIL), |vm, args| {
        let value = vm.value(args, id!(value));
        if value.is_nil() {
            let visible = vm.with_cx(|cx| cx.get_global_ref::<Instrument>().is_none_or(|s| s.overlays_visible));
            return vm.new_string(if visible { "on" } else { "off" });
        }
        let visible = match vm.cast_to_string(value).trim().to_ascii_lowercase().as_str() {
            "on" => true, "off" => false,
            "tap" => return TRUE, // Older layouts may ask for tap behavior. Preserve the display setting.
            _ => return fail(vm, "numbers_mode expects on or off"),
        };
        set_numbers(vm, visible)
    });
    vm.add_method(module, id_lut!(ui_mode), script_args!(value = NIL), |vm, args| {
        let value = vm.value(args, id!(value));
        if value.is_nil() {
            let mode = vm.with_cx(|cx| cx.get_global_ref::<Instrument>().map_or_else(Default::default, |s| s.ui_mode));
            return vm.new_string(mode.name());
        }
        let Some(mode) = UiMode::parse(&vm.cast_to_string(value)) else { return fail(vm, "ui_mode expects auto, desktop or touch"); };
        match vm.with_cx_mut(|cx| cx.get_global::<Instrument>().set_ui_mode(mode)) {
            Ok(()) => TRUE, Err(err) => fail(vm, &format!("Saving UI mode: {err}")),
        }
    });
    vm.add_method(module, id_lut!(ascii_overlay), script_args!(on = NIL), |vm, args| {
        let on = vm.value(args, id!(on)).as_bool();
        vm.with_cx_mut(|cx| {
            let s = cx.get_global::<Instrument>();
            if on.is_some_and(|on| on != s.ascii_open()) { s.toggle_ascii(); }
            s.ascii_open()
        }).into()
    });
    vm.add_method(module, id_lut!(show_fps), script_args!(value = NIL), |vm, args| {
        let value = vm.value(args, id!(value));
        if value.is_nil() {
            return vm.with_cx(|cx| cx.get_global_ref::<Instrument>().is_some_and(|s| s.show_fps)).into();
        }
        let Some(visible) = value.as_bool() else { return fail(vm, "show_fps expects a boolean"); };
        match vm.with_cx_mut(|cx| cx.get_global::<Instrument>().set_show_fps(visible)) {
            Ok(()) => TRUE, Err(err) => fail(vm, &format!("Saving frame rate setting: {err}")),
        }
    });
    vm.add_method(module, id_lut!(overlays_visible), script_args!(value = NIL), |vm, args| {
        let Some(visible) = vm.value(args, id!(value)).as_bool() else { return fail(vm, "overlays_visible expects a boolean"); };
        set_numbers(vm, visible)
    });
    vm.add_method(module, id_lut!(force), script_args!(), |vm, _| submit(vm, Control::ForceTrigger));
    vm.add_method(module, id_lut!(view), script_args!(value = NIL), |vm, args| {
        let v = vm.value(args, id!(value));
        match vm.cast_to_string(v).as_str() {
            "waveform" => set_view(vm, false), "meter" => set_view(vm, true),
            _ => return fail(vm, "view expects waveform or meter"),
        }
        TRUE
    });
    vm.add_method(module, id_lut!(render_mode), script_args!(value = NIL), |vm, args| {
        let value = vm.value(args, id!(value));
        let Some(mode) = RenderMode::from_name(&vm.cast_to_string(value)) else {
            return fail(vm, "render_mode expects trace, phosphor, waterfall, surface, spectrum, spectrum_scroll, spectrum_flyout, xy or multimeter");
        };
        vm.with_cx_mut(|cx| cx.get_global::<Instrument>().set_render_mode(mode));
        TRUE
    });
    vm.add_method(module, id_lut!(waterfall), script_args!(value = NIL), |vm, args| {
        let Some(enabled) = vm.value(args, id!(value)).as_bool() else { return fail(vm, "waterfall expects a boolean"); };
        let mode = if enabled { RenderMode::Waterfall } else { RenderMode::Trace };
        vm.with_cx_mut(|cx| cx.get_global::<Instrument>().set_render_mode(mode));
        TRUE
    });
    vm.add_method(module, id_lut!(waterfall_depth), script_args!(value = NIL), |vm, args| {
        let Some(depth) = vm.value(args, id!(value)).as_number().filter(|v| v.is_finite()) else {
            return fail(vm, "waterfall_depth expects a finite number");
        };
        vm.with_cx_mut(|cx| cx.get_global::<Instrument>().set_waterfall_depth(depth));
        TRUE
    });
    for method in [id_lut!(persistence), id_lut!(glow)] {
        vm.add_method(module, method, script_args!(value = NIL), |vm, args| {
            let Some(enabled) = vm.value(args, id!(value)).as_bool() else { return fail(vm, "Persistence expects a boolean"); };
            let mode = if enabled { RenderMode::Phosphor } else { RenderMode::Trace };
            vm.with_cx_mut(|cx| cx.get_global::<Instrument>().set_render_mode(mode));
            TRUE
        });
    }
    vm.add_method(module, id_lut!(trace_color), script_args!(value = NIL), |vm, args| {
        let Some(color) = vm.value(args, id!(value)).as_color() else {return fail(vm, "trace_color expects a Splash color");};
        vm.with_cx_mut(|cx| {
            let s = cx.get_global::<Instrument>();
            s.set_trace_color(Vec4f::from_u32(color));
            s.dirty = true;
        });
        TRUE
    });
    vm.add_method(module, id_lut!(layout), script_args!(widget = NIL), |vm, args| {
        let value = vm.value(args, id!(widget));
        if !value.is_object() { return fail(vm, "layout expects a widget"); }
        let widget = WidgetRef::script_from_value(vm, value);
        if widget.is_empty() { return fail(vm, "layout expects a registered widget"); }
        vm.with_cx_mut(|cx| cx.get_global::<Instrument>().pending_layout = Some(widget));
        TRUE
    });
    vm.add_method(module, id_lut!(default_panel), script_args!(code = NIL, delta = NIL), |vm, args| {
        let code = vm.value(args, id!(code));
        let delta = vm.value(args, id!(delta)).as_number();
        if !code.is_string_like() || !delta.is_some_and(|d| d.is_finite() && d.fract() == 0.) {
            return fail(vm, "panel expects a control name and integer delta");
        }
        panel(vm, &vm.cast_to_string(code), delta.unwrap() as i32)
    });
    script_eval!(vm, {
        mod.dso.panel = fn(code, delta) { mod.dso.default_panel(code, delta) }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generator_probe_and_bench_calls_answer_scripts() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.init_cx_os();
        cx.set_global(Instrument::default());
        cx.with_vm(|vm| { makepad_widgets::script_mod(vm); install(vm); });
        let mut eval = |code: &str| cx.with_vm(|vm| {
            vm.capture_errors();
            let value = vm.eval_transient(ScriptMod::new("", "", "test", 0, 0, code, &[]));
            let errors = vm.take_errors();
            if let Some(error) = errors.into_iter().next() { return Err(error); }
            let json = vm.heap_mut().to_json(value);
            Ok(vm.cast_to_string(json).to_string())
        });
        // Refused by the limits, and without an instrument, before anything is sent.
        for (code, error) in [
            ("mod.dso.afg_sine(1000, 11)", "10 Vpp"),
            ("mod.dso.afg_sine(1000, 9, 1)", "within 5 V"),
            ("mod.dso.afg_ramp(2000000, 1)", "RAMP runs"),
            ("mod.dso.afg_sine(1000)", "10 Vpp"),
            ("mod.dso.afg_sine(1000, 1)", "Open Generator"),
            ("mod.dso.afg_output(true)", "Open Generator"),
            ("mod.dso.afg_arb([0, 2], 1000, 1)", "Point 1"),
            ("mod.dso.afg_arb(fn(t) { 2 * t - 1 }, 1000, 1)", "does not run on the instrument"),
            ("mod.dso.afg_level_cal(16, 20000, 32768, -6000)", "does not run on the instrument"),
            ("mod.dso.probe_type(1, \"light\", 1)", "voltage, current or differential"),
            ("mod.dso.bench_run(\"1\", \"scope\")", "needs the generator"),
            ("mod.dso.bench_run(\"1\", \"motor\")", "The target is"),
            ("mod.dso.bench_run(3)", "expects a function"),
        ] {
            assert!(eval(code).is_err_and(|e| e.contains(error)), "{code}: {:?}", eval(code));
        }
        assert_eq!(eval("mod.dso.afg_status().direct").as_deref(), Ok("false"));
        assert_eq!(eval("mod.dso.bench_status()").as_deref(), Ok("null"));

        let run = r#"mod.dso.bench_run(fn() {
            bench.channel(1, 0.5) bench.channel(2, 0.5)
            bench.sine(1000, 2) bench.output(true) bench.capture(2)
            bench.sweep_point(1000, bench.gain_db(1, 2), bench.phase_deg(1, 2))
            bench.assert_below("half power", bench.gain_db(1, 2), -2.9, "dB")
        }, "rc:1000")"#;
        assert_eq!(eval(run).as_deref(), Ok("true"));
        let until = crate::host::Instant::now() + std::time::Duration::from_secs(20);
        while eval("mod.dso.bench_status().running").as_deref() == Ok("true") && crate::host::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let status = eval("mod.dso.bench_status()").unwrap();
        for part in ["\"ok\":true", "\"passed\":1", "\"half power\"", "\"min\":null", "\"phase_deg\":-4"] {
            assert!(status.replace(' ', "").contains(&part.replace(' ', "")), "{part}: {status}");
        }
    }
}
