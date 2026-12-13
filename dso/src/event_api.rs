use super::*;
use crate::event_search::{Criteria, Kind};

pub(super) fn status(vm: &mut ScriptVm, info: ScriptObject) {
    let state = vm.with_cx(|cx| {
        let raw = &cx.get_global_ref::<Instrument>()?.raw;
        if raw.tool != Tool::Search {
            return None;
        }
        let s = &raw.search;
        let copy = cx.get_global_ref::<Instrument>()?.edge_copy_available();
        Some((s.criteria, s.total, s.selected, s.get(s.selected), s.rows(), copy))
    });
    let Some((c, total, index, hit, rows, (read, apply))) = state else {
        return;
    };
    let out = vm.new_object();
    let kind = vm.new_string(c.kind.name());
    vm.set_value_def(out, id_lut!(kind), kind);
    vm.set_value_def(out, id_lut!(threshold_volts), c.threshold);
    vm.set_value_def(out, id_lut!(width_seconds), c.width);
    vm.set_value_def(out, id_lut!(count), total as f64);
    vm.set_value_def(out, id_lut!(can_read_edge), read);
    vm.set_value_def(out, id_lut!(can_apply_edge), apply);
    vm.set_value_def(
        out,
        id_lut!(selected),
        hit.map(|_| ScriptValue::from((index + 1) as f64)).unwrap_or(NIL),
    );
    vm.set_value_def(out, id_lut!(seconds), hit.map(|h| ScriptValue::from(h.time)).unwrap_or(NIL));
    vm.set_value_def(
        out,
        id_lut!(pulse_seconds),
        hit.and_then(|h| h.width).map(ScriptValue::from).unwrap_or(NIL),
    );
    let list = vm.heap_mut().new_array();
    for (i, h) in rows.into_iter().flatten() {
        let item = vm.new_object();
        vm.set_value_def(item, id_lut!(number), (i + 1) as f64);
        vm.set_value_def(item, id_lut!(seconds), h.time);
        vm.set_value_def(item, id_lut!(pulse_seconds), h.width.map(ScriptValue::from).unwrap_or(NIL));
        vm.heap_mut().array_push_unchecked(list, item.into());
    }
    vm.set_value_def(out, id_lut!(rows), list);
    if let Some((saving, applying, saved)) = vm.with_cx(|cx| {
        let q = &cx.get_global_ref::<Instrument>()?.raw.event_io;
        Some((q.saving(), q.applying(), q.saved.as_ref().map(|p| p.display().to_string())))
    }) {
        vm.set_value_def(out, id_lut!(saving), saving);
        vm.set_value_def(out, id_lut!(applying_trigger), applying);
        let value = saved.map(|p| vm.new_string(&p)).unwrap_or(NIL);
        vm.set_value_def(out, id_lut!(csv_path), value);
    }
    vm.set_value_def(info, id_lut!(search), out);
}

pub(super) fn install(vm: &mut ScriptVm, module: ScriptObject) {
    vm.add_method(
        module,
        id_lut!(edge_criteria),
        script_args!(number = NIL, slope = NIL, volts = NIL),
        |vm, args| {
            let Some(ch) = channel_arg(vm.value(args, id!(number))) else {
                return fail(vm, "Expected input 1–4");
            };
            let value = vm.value(args, id!(slope));
            let Ok(slope) = vm.cast_to_string(value).parse::<TriggerSlope>() else {
                return fail(vm, "Expected rising, falling or either");
            };
            let Some(v) = vm.value(args, id!(volts)).as_number() else {
                return fail(vm, "Expected a voltage level");
            };
            submit(vm, Control::EdgeCriteria(ch, slope, v))
        },
    );
    vm.add_method(module, id_lut!(search_trigger), script_args!(direction = NIL), |vm, args| {
        let value = vm.value(args, id!(direction));
        let direction = vm.cast_to_string(value);
        if !matches!(direction.as_str(), "read" | "apply") {
            return fail(vm, "Expected read or apply");
        }
        let result = vm.with_cx_mut(|cx| {
            let s = cx.get_global::<Instrument>();
            if direction == "read" {
                s.import_edge()
            } else {
                s.apply_edge()
            }
        });
        match result {
            Ok(()) => TRUE,
            Err(e) => fail(vm, &e),
        }
    });
    vm.add_method(module, id_lut!(raw_search_csv), script_args!(), |vm, _| {
        let result = vm.with_cx_mut(|cx| {
            let pool = cx.task_pool();
            cx.get_global::<Instrument>().save_events(&pool)
        });
        match result {
            Ok(()) => TRUE,
            Err(e) => fail(vm, &e),
        }
    });
    vm.add_method(
        module,
        id_lut!(raw_search),
        script_args!(kind = NIL, volts = NIL, width = NIL),
        |vm, args| {
            let value = vm.value(args, id!(kind));
            let name = vm.cast_to_string(value);
            let Some(kind) = Kind::ALL.into_iter().find(|k| k.name() == name) else {
                return fail(
                    vm,
                    "Expected rising, falling, either, high_short, high_long, low_short or low_long",
                );
            };
            let Some(threshold) = vm.value(args, id!(volts)).as_number() else {
                return fail(vm, "Expected a threshold in volts");
            };
            let limit = vm.value(args, id!(width));
            if !limit.is_nil() && limit.as_number().is_none() {
                return fail(vm, "Expected a pulse width in seconds");
            }
            let width = limit.as_number();
            vm.with_cx_mut(|cx| {
                let s = cx.get_global::<Instrument>();
                let Some(r) = &s.raw.record else {
                    return false;
                };
                let default_width = r.data.x_increment * ((r.data.samples.len() - 1) as f64 / 16.).max(1.);
                let width = width.unwrap_or_else(|| {
                    if s.raw.search.criteria.width > 0. {
                        s.raw.search.criteria.width
                    } else {
                        default_width
                    }
                });
                let ok = s.raw.configure_search(Criteria { kind, threshold, width });
                s.dirty |= ok;
                ok
            })
            .into()
        },
    );
    vm.add_method(module, id_lut!(raw_search_hit), script_args!(number = NIL), |vm, args| {
        let Some(i) = vm.value(args, id!(number)).as_number().filter(|n| n.fract() == 0. && *n >= 1.) else {
            return fail(vm, "Expected a one-based event number");
        };
        vm.with_cx_mut(|cx| {
            let s = cx.get_global::<Instrument>();
            if s.raw.tool != Tool::Search {
                return false;
            }
            let ok = s.raw.select_event(i as usize - 1);
            s.dirty |= ok;
            ok
        })
        .into()
    });
}
