use crate::{fra::Point, *};
use makepad_widgets::makepad_script::*;
fn point(vm: &mut ScriptVm, p: Point) -> ScriptValue {
    let obj = vm.new_object();
    for (k, v) in [
        (id_lut!(excitation_channel), p.inputs[0] as f64),
        (id_lut!(response_channel), p.inputs[1] as f64),
        (id_lut!(hardware_record), p.record as f64),
        (id_lut!(frequency_hz), p.frequency),
        (id_lut!(gain_db), p.gain_db),
        (id_lut!(phase_deg), p.phase_deg),
        (id_lut!(excitation_peak_volts), p.peak[0]),
        (id_lut!(response_peak_volts), p.peak[1]),
        (id_lut!(excitation_tone_fraction), p.fraction[0]),
        (id_lut!(response_tone_fraction), p.fraction[1]),
        (id_lut!(samples), p.count as f64),
        (id_lut!(time_increment_seconds), p.dt),
        (id_lut!(time_origin_seconds), p.origin),
    ] {
        vm.set_value_def(obj, k, v);
    }
    for (k, t) in [
        (id_lut!(excitation_source), p.source[0]),
        (id_lut!(response_source), p.source[1]),
    ] {
        let v = vm.new_string(t);
        vm.set_value_def(obj, k, v);
    }
    obj.into()
}
pub fn status(vm: &mut ScriptVm) -> ScriptValue {
    let Some((open, pair, busy, n, index, p, message, path)) = vm.with_cx(|cx| {
        let s = &cx.get_global_ref::<Instrument>()?.fra;
        Some((
            s.open,
            s.inputs,
            s.busy(),
            s.points().len(),
            s.selected(),
            s.points().get(s.selected()).copied(),
            s.message().to_owned(),
            s.saved().cloned(),
        ))
    }) else {
        return NIL;
    };
    let obj = vm.new_object();
    vm.set_value_def(obj, id_lut!(open), open);
    vm.set_value_def(obj, id_lut!(busy), busy);
    for (k, v) in [
        (id_lut!(excitation_channel), pair[0].number() as f64),
        (id_lut!(response_channel), pair[1].number() as f64),
        (id_lut!(points), n as f64),
        (
            id_lut!(selected),
            if n == 0 { 0. } else { (index + 1) as f64 },
        ),
    ] {
        vm.set_value_def(obj, k, v);
    }
    let msg = vm.new_string(&message);
    vm.set_value_def(obj, id_lut!(message), msg);
    if let Some(path) = path {
        let v = vm.new_string(&path.to_string_lossy());
        vm.set_value_def(obj, id_lut!(saved), v);
    }
    if let Some(p) = p {
        let v = point(vm, p);
        vm.set_value_def(obj, id_lut!(point), v);
    }
    obj.into()
}
fn result(vm: &mut ScriptVm, r: Result<(), String>) -> ScriptValue {
    match r {
        Ok(()) => TRUE,
        Err(e) => script_err_invalid_args!(vm.trap(), "{e}"),
    }
}
pub fn install(vm: &mut ScriptVm, module: ScriptObject) {
    vm.add_method(
        module,
        id_lut!(fra_menu),
        script_args!(open = NIL),
        |vm, args| {
            let Some(open) = vm.value(args, id!(open)).as_bool() else {
                return script_err_invalid_args!(vm.trap(), "Expected menu visibility");
            };
            vm.with_cx_mut(|cx| cx.get_global::<Instrument>().set_fra_menu(open));
            TRUE
        },
    );
    vm.add_method(
        module,
        id_lut!(fra_inputs),
        script_args!(excitation = NIL, response = NIL),
        |vm, args| {
            let ch = |v: ScriptValue| {
                v.as_number()
                    .filter(|n| n.fract() == 0. && (1.0..=4.).contains(n))
                    .map(|n| CHANNELS[n as usize - 1])
            };
            let (Some(a), Some(b)) = (
                ch(vm.value(args, id!(excitation))),
                ch(vm.value(args, id!(response))),
            ) else {
                return script_err_invalid_args!(vm.trap(), "Expected two analog channels");
            };
            let r = vm.with_cx_mut(|cx| {
                let s = cx.get_global::<Instrument>();
                s.dirty = true;
                s.fra.inputs([a, b])
            });
            result(vm, r)
        },
    );
    vm.add_method(module, id_lut!(fra_capture), script_args!(), |vm, _| {
        let r = vm.with_cx_mut(|cx| {
            let pool = cx.task_pool();
            cx.get_global::<Instrument>().capture_tone(&pool)
        });
        result(vm, r)
    });
    vm.add_method(module, id_lut!(fra_export), script_args!(), |vm, _| {
        let r = vm.with_cx_mut(|cx| {
            let pool = cx.task_pool();
            cx.get_global::<Instrument>().fra.export(&pool)
        });
        result(vm, r)
    });
    vm.add_method(module, id_lut!(fra_clear), script_args!(), |vm, _| {
        let r = vm.with_cx_mut(|cx| {
            let s = cx.get_global::<Instrument>();
            s.dirty = true;
            s.fra.clear()
        });
        result(vm, r)
    });
    vm.add_method(
        module,
        id_lut!(fra_point),
        script_args!(index = NIL),
        |vm, args| {
            let Some(i) = vm
                .value(args, id!(index))
                .as_number()
                .filter(|i| i.fract() == 0. && (1.0..=1000.).contains(i))
            else {
                return NIL;
            };
            let p = vm.with_cx(|cx| {
                cx.get_global_ref::<Instrument>()?
                    .fra
                    .points()
                    .get(i as usize - 1)
                    .copied()
            });
            p.map_or(NIL, |p| point(vm, p))
        },
    );
}
