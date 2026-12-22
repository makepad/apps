use crate::replay_panel::FileOp;
use crate::*;
use makepad_widgets::makepad_script::*;
fn action(vm: &mut ScriptVm, f: impl FnOnce(&mut Instrument) -> Result<(), String>) -> ScriptValue {
    let result = vm.with_cx_mut(|cx| {
        let s = cx.get_global::<Instrument>();
        let r = f(s);
        s.dirty = true;
        r
    });
    match result {
        Ok(()) => TRUE,
        Err(e) => script_err_invalid_args!(vm.trap(), "{e}"),
    }
}
fn file(vm: &mut ScriptVm, op: FileOp) -> ScriptValue {
    let pool = vm.with_cx_mut(|cx| cx.task_pool());
    action(vm, |s| s.replay.file(&pool, op))
}
fn four(v: ScriptValue) -> Option<usize> {
    v.as_number()
        .filter(|n| n.fract() == 0. && (1.0..=4.0).contains(n))
        .map(|n| n as usize - 1)
}
pub fn install(vm: &mut ScriptVm, module: ScriptObject) {
    vm.add_method(
        module,
        id_lut!(replay_menu),
        script_args!(open = NIL),
        |vm, args| {
            let Some(open) = vm.value(args, id!(open)).as_bool() else {
                return script_err_invalid_args!(vm.trap(), "Expected replay menu visibility");
            };
            vm.with_cx_mut(|cx| cx.get_global::<Instrument>().set_replay_menu(open));
            TRUE
        },
    );
    vm.add_method(
        module,
        id_lut!(replay_capture),
        script_args!(channel = NIL),
        |vm, args| {
            let value = vm.value(args, id!(channel));
            let channel = if value.is_nil() {
                None
            } else if let Some(i) = four(value) {
                Some(CHANNELS[i])
            } else {
                return script_err_invalid_args!(vm.trap(), "Choose a source channel 1–4");
            };
            action(vm, |s| s.capture_replay(channel))
        },
    );
    vm.add_method(
        module,
        id_lut!(replay_slot),
        script_args!(slot = NIL),
        |vm, args| {
            let Some(i) = four(vm.value(args, id!(slot))) else {
                return script_err_invalid_args!(vm.trap(), "Choose slot 1–4");
            };
            action(vm, |s| s.replay.select_slot(i))
        },
    );
    vm.add_method(
        module,
        id_lut!(replay_save),
        script_args!(replace = NIL),
        |vm, args| {
            let v = vm.value(args, id!(replace));
            let replace = if v.is_nil() {
                false
            } else if let Some(b) = v.as_bool() {
                b
            } else {
                return script_err_invalid_args!(vm.trap(), "Expected explicit overwrite boolean");
            };
            file(vm, FileOp::Save(replace))
        },
    );
    vm.add_method(module, id_lut!(replay_load), script_args!(), |vm, _| {
        file(vm, FileOp::Load)
    });
    vm.add_method(module, id_lut!(replay_export), script_args!(), |vm, _| {
        file(vm, FileOp::Export)
    });
    vm.add_method(
        module,
        id_lut!(replay_seek),
        script_args!(fraction = NIL),
        |vm, args| {
            let Some(f) = vm.value(args, id!(fraction)).as_number() else {
                return script_err_invalid_args!(vm.trap(), "Expected cursor fraction");
            };
            action(vm, |s| s.replay.preview(f))
        },
    );
    vm.add_method(
        module,
        id_lut!(replay_play),
        script_args!(playing = NIL),
        |vm, args| {
            let v = vm.value(args, id!(playing));
            let playing = if v.is_nil() {
                true
            } else if let Some(p) = v.as_bool() {
                p
            } else {
                return script_err_invalid_args!(vm.trap(), "Expected playback boolean");
            };
            action(vm, |s| s.replay.set_playing(playing))
        },
    );
    vm.add_method(module, id_lut!(replay_pause), script_args!(), |vm, _| {
        action(vm, |s| s.replay.set_playing(false))
    });
    vm.add_method(module, id_lut!(replay_rewind), script_args!(), |vm, _| {
        action(vm, |s| s.replay.preview(0.))
    });
}
pub fn status(vm: &mut ScriptVm) -> ScriptValue {
    let Some((open, slot, position, playing, record, message, reason, stage, detail)) =
        vm.with_cx(|cx| {
            let p = &cx.get_global_ref::<Instrument>()?.replay;
            let (slot, playing, message, reason, stage, detail) = p.status();
            Some((
                p.open,
                slot,
                p.index(),
                playing,
                p.record.clone(),
                message,
                reason,
                stage,
                detail,
            ))
        })
    else {
        return NIL;
    };
    let obj = vm.new_object();
    let (source, busy, confirm, file) = vm.with_cx(|cx| {
        let p = &cx.get_global_ref::<Instrument>().unwrap().replay;
        let (src, busy, confirm) = p.file_status();
        (src, busy, confirm, p.last_file.clone())
    });
    vm.set_value_def(obj, id_lut!(source_channel), f64::from(source.number()));
    vm.set_value_def(obj, id_lut!(file_busy), busy);
    vm.set_value_def(obj, id_lut!(overwrite_pending), confirm);
    if let Some(path) = file {
        let v = vm.new_string(&path.to_string_lossy());
        vm.set_value_def(obj, id_lut!(last_file), v);
    }
    vm.set_value_def(obj, id_lut!(open), open);
    vm.set_value_def(obj, id_lut!(slot), slot as f64);
    vm.set_value_def(obj, id_lut!(playing), playing);
    for (id, s) in [
        (id_lut!(message), &*message),
        (id_lut!(afg_stage), &*stage),
        (id_lut!(afg_status), &*detail),
    ] {
        let v = vm.new_string(s);
        vm.set_value_def(obj, id, v);
    }
    if let Some(reason) = reason {
        let v = vm.new_string(&reason);
        vm.set_value_def(obj, id_lut!(afg_unavailable), v);
    }
    if let Some(r) = record {
        for (id, v) in [
            (id_lut!(channel), f64::from(r.channel.number())),
            (id_lut!(points), r.data.samples.len() as f64),
            (id_lut!(record), r.id as f64),
            (id_lut!(sample), position as f64 + 1.),
            (id_lut!(cursor_volts), f64::from(r.data.samples[position])),
            (id_lut!(cursor_seconds), r.time(position)),
            (id_lut!(time_origin), r.data.x_origin),
            (id_lut!(time_increment), r.data.x_increment),
            (id_lut!(repeat_hz), r.repeat_hz()),
            (id_lut!(vpp), r.max - r.min),
            (id_lut!(offset), (r.max + r.min) * 0.5),
        ] {
            vm.set_value_def(obj, id, v);
        }
        vm.set_value_def(obj, id_lut!(raw), r.raw);
        vm.set_value_def(obj, id_lut!(clipped), r.clipped);
    }
    obj.into()
}
