//! Desktop scripting uses the same pinned record, decoder and index as touch.
use crate::{
    bus_decode::{Config, Parity, Protocol},
    bus_panel, Instrument,
};
use makepad_widgets::{makepad_script::*, *};

fn result(vm: &mut ScriptVm, r: Result<(), String>) -> ScriptValue {
    match r {
        Ok(()) => TRUE,
        Err(e) => script_err_invalid_args!(vm.trap(), "{e}"),
    }
}
fn configure(
    vm: &mut ScriptVm,
    edit: impl FnOnce(&mut Config) -> Result<(), String>,
) -> ScriptValue {
    let r = vm.with_cx_mut(|cx| {
        let s = cx.get_global::<Instrument>();
        let mut config = s.bus.config;
        edit(&mut config)?;
        s.bus.configure(config);
        s.dirty = true;
        Ok(())
    });
    result(vm, r)
}
fn integer(v: ScriptValue, lo: u32, hi: u32) -> Option<u32> {
    v.as_number()
        .filter(|x| x.fract() == 0. && (f64::from(lo)..=f64::from(hi)).contains(x))
        .map(|v| v as u32)
}
pub fn status(vm: &mut ScriptVm) -> ScriptValue {
    let Some((c, r, selected, detail, message, query, busy)) = vm.with_cx(|cx| {
        let b = &cx.get_global_ref::<Instrument>()?.bus;
        Some((
            b.config,
            b.table.clone(),
            b.selected,
            b.detail,
            b.message.clone(),
            b.query.clone(),
            b.busy(),
        ))
    }) else {
        return NIL;
    };
    let obj = vm.new_object();
    for (id, txt) in [
        (id_lut!(protocol), c.protocol.name()),
        (id_lut!(inputs), if c.analog { "analog" } else { "digital" }),
        (id_lut!(parity), c.parity.name()),
        (id_lut!(message), &message),
        (id_lut!(query), &query),
    ] {
        let v = vm.new_string(txt);
        vm.set_value_def(obj, id, v);
    }
    for (id, n) in [
        (id_lut!(threshold), c.threshold),
        (id_lut!(spi_mode), c.spi_mode.into()),
        (id_lut!(baud), c.baud.into()),
        (id_lut!(bits), c.bits.into()),
        (id_lut!(stops), c.stops.into()),
        (
            id_lut!(events),
            r.as_ref().map_or(0., |r| r.events.len() as f64),
        ),
    ] {
        vm.set_value_def(obj, id, n);
    }
    for (id, v) in [
        (id_lut!(busy), busy),
        (id_lut!(detail), detail),
        (id_lut!(cs_high), c.cs_high),
        (id_lut!(idle_low), c.invert),
    ] {
        vm.set_value_def(obj, id, v);
    }
    for (i, id) in [id_lut!(data), id_lut!(clock), id_lut!(select)]
        .into_iter()
        .enumerate()
    {
        let n = (i < c.protocol.roles())
            .then(|| ScriptValue::from(f64::from(c.lines[i] + u8::from(c.analog))))
            .unwrap_or(NIL);
        vm.set_value_def(obj, id, n);
    }
    if let Some(r) = r {
        vm.set_value_def(obj, id_lut!(record), r.hardware as f64);
        let src = vm.new_string(r.source);
        vm.set_value_def(obj, id_lut!(source), src);
        vm.set_value_def(obj, id_lut!(points), r.levels.len() as f64);
        vm.set_value_def(obj, id_lut!(seconds_per_sample), r.dt);
        vm.set_value_def(obj, id_lut!(origin_seconds), r.t0);
        if !r.events.is_empty() {
            vm.set_value_def(obj, id_lut!(selected), (selected + 1) as f64);
        }
    }
    obj.into()
}
pub fn install(vm: &mut ScriptVm, module: ScriptObject) {
    vm.add_method(
        module,
        id_lut!(bus_protocol),
        script_args!(name = NIL),
        |vm, args| {
            let v = vm.value(args, id!(name));
            let name = vm.cast_to_string(v);
            configure(vm, |c| {
                c.protocol = Protocol::ALL
                    .into_iter()
                    .find(|p| p.name().eq_ignore_ascii_case(&name))
                    .ok_or("Expected I2C, SPI or UART")?;
                Ok(())
            })
        },
    );
    vm.add_method(
        module,
        id_lut!(bus_inputs),
        script_args!(source = NIL, data = NIL, clock = NIL, select = NIL),
        |vm, args| {
            let src = vm.value(args, id!(source));
            let src = vm.cast_to_string(src);
            let lines = [id!(data), id!(clock), id!(select)].map(|id| vm.value(args, id));
            configure(vm, |c| {
                c.analog = match src.as_str() {
                    "analog" => true,
                    "digital" => false,
                    _ => return Err("Expected analog or digital inputs".into()),
                };
                for (i, v) in lines.into_iter().enumerate() {
                    if i >= c.protocol.roles() && v.is_nil() {
                        c.lines[i] %= if c.analog { 4 } else { 16 };
                        continue;
                    }
                    let lo = u32::from(c.analog);
                    let hi = if c.analog { 4 } else { 15 };
                    c.lines[i] = (integer(v, lo, hi)
                        .ok_or("Expected CH1–4 or D0–15 for each active bus signal")?
                        - lo) as u8;
                }
                Ok(())
            })
        },
    );
    vm.add_method(
        module,
        id_lut!(bus_threshold),
        script_args!(volts = NIL),
        |vm, args| {
            let v = vm
                .value(args, id!(volts))
                .as_number()
                .filter(|v| v.is_finite());
            configure(vm, |c| {
                c.threshold = v.ok_or("Expected a finite threshold in volts")?;
                Ok(())
            })
        },
    );
    vm.add_method(
        module,
        id_lut!(bus_spi),
        script_args!(mode = NIL, cs_high = NIL),
        |vm, args| {
            let mode = integer(vm.value(args, id!(mode)), 0, 3);
            let high = vm.value(args, id!(cs_high)).as_bool();
            configure(vm, |c| {
                c.spi_mode = mode.ok_or("Expected SPI mode 0–3")? as u8;
                c.cs_high = high.ok_or("Expected boolean CS polarity")?;
                Ok(())
            })
        },
    );
    vm.add_method(
        module,
        id_lut!(bus_uart),
        script_args!(
            baud = NIL,
            bits = NIL,
            parity = NIL,
            stops = NIL,
            idle_low = NIL
        ),
        |vm, args| {
            let baud = integer(vm.value(args, id!(baud)), 1, u32::MAX);
            let bits = integer(vm.value(args, id!(bits)), 5, 8);
            let p = vm.value(args, id!(parity));
            let p = vm.cast_to_string(p);
            let stops = integer(vm.value(args, id!(stops)), 1, 2);
            let invert = vm.value(args, id!(idle_low)).as_bool();
            configure(vm, |c| {
                c.baud = baud.ok_or("Expected a positive integer baud rate")?;
                c.bits = bits.ok_or("Expected 5–8 bits")? as u8;
                c.parity = match p.as_str() {
                    "none" => Parity::None,
                    "even" => Parity::Even,
                    "odd" => Parity::Odd,
                    _ => return Err("Expected none, even or odd parity".into()),
                };
                c.stops = stops.ok_or("Expected one or two stop bits")? as u8;
                c.invert = invert.ok_or("Expected boolean idle_low")?;
                Ok(())
            })
        },
    );
    vm.add_method(module, id_lut!(bus_capture), script_args!(), |vm, _| {
        let r = vm.with_cx_mut(bus_panel::capture);
        result(vm, r)
    });
    vm.add_method(
        module,
        id_lut!(bus_select),
        script_args!(index = NIL),
        |vm, args| {
            let index = integer(vm.value(args, id!(index)), 1, u32::MAX);
            vm.with_cx_mut(|cx| {
                let s = cx.get_global::<Instrument>();
                let ok = index.is_some_and(|n| s.bus.select(n as usize - 1));
                s.dirty |= ok;
                ok
            })
            .into()
        },
    );
    vm.add_method(
        module,
        id_lut!(bus_find),
        script_args!(query = NIL),
        |vm, args| {
            let q = vm.value(args, id!(query));
            let q = vm.cast_to_string(q).to_string();
            let r = vm.with_cx_mut(|cx| {
                let pool = cx.task_pool();
                cx.get_global::<Instrument>().bus.search(&pool, q)
            });
            result(vm, r)
        },
    );
    vm.add_method(module, id_lut!(bus_export), script_args!(), |vm, _| {
        let r = vm.with_cx_mut(|cx| {
            let pool = cx.task_pool();
            cx.get_global::<Instrument>().bus.export(&pool)
        });
        result(vm, r)
    });
    vm.add_method(
        module,
        id_lut!(bus_event),
        script_args!(index = NIL),
        |vm, args| {
            let index = integer(vm.value(args, id!(index)), 1, u32::MAX);
            let Some((e, first, last)) = vm.with_cx(|cx| {
                let r = cx.get_global_ref::<Instrument>()?.bus.table.as_ref()?;
                let e = *r.events.get(index? as usize - 1)?;
                Some((e, r.time(e.start), r.time(e.end)))
            }) else {
                return NIL;
            };
            let obj = vm.new_object();
            let kind = vm.new_string(e.kind.name());
            let error = vm.new_string(e.error);
            vm.set_value_def(obj, id_lut!(kind), kind);
            vm.set_value_def(obj, id_lut!(error), error);
            vm.set_value_def(
                obj,
                id_lut!(byte),
                e.value
                    .map(|v| ScriptValue::from(f64::from(v)))
                    .unwrap_or(NIL),
            );
            vm.set_value_def(
                obj,
                id_lut!(ack),
                e.ack.map(ScriptValue::from).unwrap_or(NIL),
            );
            vm.set_value_def(obj, id_lut!(start_seconds), first);
            vm.set_value_def(obj, id_lut!(end_seconds), last);
            obj.into()
        },
    );
}
