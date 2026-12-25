//! Desktop scripting uses the same pinned record, decoder and index as touch.
use crate::{
    bus_decode::{Config, PinSource, Protocol},
    bus_display,
    bus_panel::{self, View},
    protocols::signal::pair_level,
    Instrument,
};
use makepad_widgets::{makepad_script::*, *};

fn result(vm: &mut ScriptVm, r: Result<(), String>) -> ScriptValue {
    match r {
        Ok(()) => TRUE,
        Err(e) => script_err_invalid_args!(vm.trap(), "{e}"),
    }
}
fn inspect(
    vm: &mut ScriptVm,
    edit: impl FnOnce(&mut bus_panel::Inspector) -> Result<(), String>,
) -> ScriptValue {
    let r = vm.with_cx_mut(|cx| {
        let s = cx.get_global::<Instrument>();
        edit(&mut s.bus)?;
        s.dirty = true;
        Ok(())
    });
    result(vm, r)
}
/// Edits a protocol's setup, in use or not.
fn configure(
    vm: &mut ScriptVm,
    protocol: Option<Protocol>,
    edit: impl FnOnce(&mut Config, (f32, f32)) -> Result<(), String>,
) -> ScriptValue {
    inspect(vm, |bus| {
        let mut config = bus.setup(protocol.unwrap_or(bus.config.protocol));
        edit(&mut config, bus.level())?;
        bus.store(config);
        Ok(())
    })
}
/// The decimal a voltage was set to, without the digits an `f32` adds to it.
fn decimal(v: f32) -> f64 {
    (f64::from(v) * 1e4).round() / 1e4
}
fn voltage(v: ScriptValue) -> Option<f32> {
    v.as_number().map(|v| v as f32).filter(|v| v.is_finite())
}
fn integer(v: ScriptValue, lo: u32, hi: u32) -> Option<u32> {
    v.as_number()
        .filter(|x| x.fract() == 0. && (f64::from(lo)..=f64::from(hi)).contains(x))
        .map(|v| v as u32)
}
pub fn status(vm: &mut ScriptVm) -> ScriptValue {
    let Some((c, spi, uart, level, r, selected, detail, message, query, busy, live, readings, displays, display)) = vm.with_cx(|cx| {
        let b = &cx.get_global_ref::<Instrument>()?.bus;
        Some((
            b.config,
            b.setup(Protocol::Spi),
            b.setup(Protocol::Uart),
            b.level(),
            b.table.clone(),
            b.selected,
            b.detail,
            b.message.clone(),
            b.query.clone(),
            b.busy(),
            b.live,
            b.readings.iter().map(|(name, value)| format!("{name}: {value}")).collect::<Vec<_>>().join("; "),
            b.displays.iter().map(bus_display::candidate_text).collect::<Vec<_>>().join("; "),
            b.screen.as_ref().map_or_else(String::new, |s| format!("{} · {}", bus_display::spec_text(&s.spec), s.text())),
        ))
    }) else {
        return NIL;
    };
    let spec = c.protocol.spec();
    let inputs = match (c.uses_logic(), c.uses_analog()) {
        (true, true) => "mixed",
        (false, true) => "analog",
        _ => "digital",
    };
    let obj = vm.new_object();
    for (id, txt) in [
        (id_lut!(protocol), c.protocol.name()),
        (id_lut!(category), spec.category),
        (id_lut!(inputs), inputs),
        (id_lut!(parity), ["none", "even", "odd"][uart.param("parity") as usize]),
        (id_lut!(message), &message),
        (id_lut!(query), &query),
        (id_lut!(pins), &c.input_label()),
        (id_lut!(settings), &c.settings_label()),
        (id_lut!(measured), r.as_ref().map_or("", |r| &r.decoded.note)),
        (id_lut!(measurements), &readings),
        (id_lut!(displays), &displays),
        (id_lut!(display), &display),
    ] {
        let v = vm.new_string(txt);
        vm.set_value_def(obj, id, v);
    }
    for (id, n) in [
        (id_lut!(threshold), decimal(level.0)),
        (id_lut!(hysteresis), decimal(level.1)),
        (id_lut!(spi_mode), spi.param("mode").into()),
        (id_lut!(baud), uart.param("baud").into()),
        (id_lut!(bits), uart.param("bits").into()),
        (id_lut!(stops), f64::from(uart.param("stop_halves")) / 2.),
        (
            id_lut!(events),
            r.as_ref().map_or(0., |r| r.events().len() as f64),
        ),
        (
            id_lut!(events_seen),
            r.as_ref().map_or(0., |r| r.decoded.total_seen as f64),
        ),
    ] {
        vm.set_value_def(obj, id, n);
    }
    for (id, v) in [
        (id_lut!(busy), busy),
        (id_lut!(live), live),
        (id_lut!(detail), detail),
        (id_lut!(cs_high), spi.param("cs_high") != 0),
        (id_lut!(idle_low), uart.param("idle_low") != 0),
        (id_lut!(truncated), r.as_ref().is_some_and(|r| r.decoded.truncated())),
    ] {
        vm.set_value_def(obj, id, v);
    }
    for (pin, id) in c.pins.into_iter().zip([id_lut!(data), id_lut!(clock), id_lut!(select)]) {
        let n = match pin {
            PinSource::Logic(n) => f64::from(n).into(),
            PinSource::Analog { ch, .. } => f64::from(ch + 1).into(),
            _ => NIL,
        };
        vm.set_value_def(obj, id, n);
    }
    if let Some(r) = r {
        vm.set_value_def(obj, id_lut!(record), r.hardware as f64);
        let src = vm.new_string(r.source);
        vm.set_value_def(obj, id_lut!(source), src);
        vm.set_value_def(obj, id_lut!(points), r.bus.len() as f64);
        vm.set_value_def(obj, id_lut!(seconds_per_sample), r.bus.dt);
        vm.set_value_def(obj, id_lut!(origin_seconds), r.bus.t0);
        if !r.events().is_empty() {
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
            inspect(vm, |bus| {
                let protocol = Protocol::named(&name).ok_or_else(|| {
                    format!("Expected one of {}", Protocol::ALL.map(Protocol::name).join(", "))
                })?;
                bus.configure(bus.setup(protocol));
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
            configure(vm, None, |c, (threshold_v, hysteresis_v)| {
                let analog = match src.as_str() {
                    "analog" => true,
                    "digital" => false,
                    _ => return Err("Expected analog or digital inputs".into()),
                };
                let (lo, hi) = if analog { (1, 4) } else { (0, 15) };
                for ((spec, pin), v) in c.protocol.spec().pins.iter().zip(&mut c.pins).zip(lines) {
                    if v.is_nil() && !spec.required {
                        *pin = PinSource::Unassigned;
                        continue;
                    }
                    let n = integer(v, lo, hi)
                        .ok_or("Expected CH1–4 or D0–15 for each active bus signal")? as u8;
                    let own = pin.level().filter(|_| !pin.is_differential());
                    let (threshold_v, hysteresis_v) = own.unwrap_or((threshold_v, hysteresis_v));
                    *pin = if analog {
                        PinSource::Analog { ch: n - 1, threshold_v, hysteresis_v }
                    } else {
                        PinSource::Logic(n)
                    };
                }
                Ok(())
            })
        },
    );
    vm.add_method(
        module,
        id_lut!(bus_pin),
        script_args!(name = NIL, input = NIL, threshold = NIL, hysteresis = NIL),
        |vm, args| {
            let [name, input] = [id!(name), id!(input)].map(|id| {
                let v = vm.value(args, id);
                vm.cast_to_string(v)
            });
            let levels = [id!(threshold), id!(hysteresis)].map(|id| vm.value(args, id));
            configure(vm, None, |c, seed| {
                let spec = c.protocol.spec();
                let i = spec
                    .pins
                    .iter()
                    .position(|p| p.name.eq_ignore_ascii_case(&name))
                    .ok_or_else(|| format!("{} has the pins {}", spec.name, spec.pins.iter().map(|p| p.name).collect::<Vec<_>>().join(", ")))?;
                let source = PinSource::parse(&input, seed).ok_or("Expected D0 to D15, CH1 to CH4, a pair such as CH1-CH2, or off")?;
                let start = if source.is_differential() { pair_level(c.protocol) } else { seed };
                let same = c.pins[i].is_differential() == source.is_differential();
                let mut level = c.pins[i].level().filter(|_| same).unwrap_or(start);
                if !levels[0].is_nil() {
                    level.0 = voltage(levels[0]).ok_or("Expected a finite threshold in volts")?;
                }
                if !levels[1].is_nil() {
                    level.1 = voltage(levels[1]).filter(|v| *v >= 0.).ok_or("Expected a hysteresis of zero volts or more")?;
                }
                if spec.pins[i].required && !source.assigned() {
                    return Err(format!("{} needs its {} pin", spec.name, spec.pins[i].name));
                }
                c.pins[i] = source.with_level(level);
                Ok(())
            })
        },
    );
    vm.add_method(
        module,
        id_lut!(bus_param),
        script_args!(name = NIL, value = NIL),
        |vm, args| {
            let [name, value] = [id!(name), id!(value)].map(|id| {
                let v = vm.value(args, id);
                vm.cast_to_string(v)
            });
            configure(vm, None, |c, _| {
                let params = c.protocol.spec().params;
                let i = params
                    .iter()
                    .position(|p| p.key.eq_ignore_ascii_case(&name))
                    .ok_or_else(|| format!("Expected one of {}", params.iter().map(|p| p.key).collect::<Vec<_>>().join(", ")))?;
                c.params[i] = params[i].parse(&value).ok_or_else(|| format!("{value} is not a {name} setting"))?;
                Ok(())
            })
        },
    );
    vm.add_method(
        module,
        id_lut!(bus_threshold),
        script_args!(volts = NIL, hysteresis = NIL),
        |vm, args| {
            let volts = voltage(vm.value(args, id!(volts)));
            let hysteresis = vm.value(args, id!(hysteresis));
            inspect(vm, |bus| {
                let threshold = volts.ok_or("Expected a finite threshold in volts")?;
                let hysteresis = if hysteresis.is_nil() {
                    bus.level().1
                } else {
                    voltage(hysteresis).filter(|v| *v >= 0.).ok_or("Expected a hysteresis of zero volts or more")?
                };
                bus.set_level((threshold, hysteresis));
                Ok(())
            })
        },
    );
    vm.add_method(module, id_lut!(bus_auto_threshold), script_args!(), |vm, _| {
        let r = vm.with_cx_mut(bus_panel::measure_levels);
        result(vm, r)
    });
    vm.add_method(
        module,
        id_lut!(bus_spi),
        script_args!(mode = NIL, cs_high = NIL),
        |vm, args| {
            let mode = integer(vm.value(args, id!(mode)), 0, 3);
            let high = vm.value(args, id!(cs_high)).as_bool();
            configure(vm, Some(Protocol::Spi), |c, _| {
                c.set("mode", mode.ok_or("Expected SPI mode 0–3")?)?;
                c.set("cs_high", high.ok_or("Expected boolean CS polarity")?.into())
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
            let baud = integer(vm.value(args, id!(baud)), 0, u32::MAX);
            let bits = integer(vm.value(args, id!(bits)), 5, 9);
            let p = vm.value(args, id!(parity));
            let p = vm.cast_to_string(p);
            let stops = vm.value(args, id!(stops)).as_number().map(|v| v * 2.);
            let invert = vm.value(args, id!(idle_low)).as_bool();
            configure(vm, Some(Protocol::Uart), |c, _| {
                c.set("baud", baud.ok_or("Expected a positive integer baud rate, or 0 to measure it")?)?;
                c.set("bits", bits.ok_or("Expected 5–9 bits")?)?;
                let parity = ["none", "even", "odd"].iter().position(|name| *name == p.as_str());
                c.set("parity", parity.ok_or("Expected none, even or odd parity")? as u32)?;
                let stops = stops.filter(|v| [2., 3., 4.].contains(v));
                c.set("stop_halves", stops.ok_or("Expected 1, 1.5 or 2 stop bits")? as u32)?;
                c.set("idle_low", invert.ok_or("Expected boolean idle_low")?.into())
            })
        },
    );
    vm.add_method(module, id_lut!(bus_capture), script_args!(), |vm, _| {
        let r = vm.with_cx_mut(bus_panel::capture);
        result(vm, r)
    });
    vm.add_method(
        module,
        id_lut!(bus_view),
        script_args!(name = NIL, live = NIL),
        |vm, args| {
            let name = vm.value(args, id!(name));
            let name = vm.cast_to_string(name);
            let live = vm.value(args, id!(live));
            inspect(vm, |bus| {
                bus.view = match name.as_str() {
                    "events" => View::Events,
                    "measurements" => View::Measurements,
                    "display" => View::Display,
                    _ => return Err("Expected events, measurements or display".into()),
                };
                bus.live = live.as_bool().unwrap_or(bus.live);
                Ok(())
            })
        },
    );
    vm.add_method(module, id_lut!(bus_detect_display), script_args!(), |vm, _| {
        let r = vm.with_cx_mut(bus_panel::detect_displays);
        result(vm, r)
    });
    vm.add_method(
        module,
        id_lut!(bus_display),
        script_args!(index = NIL),
        |vm, args| {
            let index = integer(vm.value(args, id!(index)), 1, u32::MAX);
            let r = vm.with_cx_mut(|cx| {
                let pool = cx.task_pool();
                let s = cx.get_global::<Instrument>();
                let found = index.and_then(|n| s.bus.displays.get(n as usize - 1)).ok_or("Expected the number of a display in status().bus.displays")?;
                let spec = found.spec;
                s.dirty = true;
                s.bus.apply_display(&pool, spec)
            });
            result(vm, r)
        },
    );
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
            let Some((e, lane, first, last)) = vm.with_cx(|cx| {
                let r = cx.get_global_ref::<Instrument>()?.bus.table.as_ref()?;
                let e = *r.events().get(index? as usize - 1)?;
                Some((e, r.config.protocol.spec().lane(e.lane), r.time(e.start), r.time(e.end)))
            }) else {
                return NIL;
            };
            let obj = vm.new_object();
            // The text keeps every digit of a value beyond 53 bits.
            for (id, text) in [
                (id_lut!(kind), e.kind.name()),
                (id_lut!(error), e.error),
                (id_lut!(lane), lane),
                (id_lut!(value), &e.value_text()),
                (id_lut!(detail), &e.detail.to_string()),
            ] {
                let text = vm.new_string(text);
                vm.set_value_def(obj, id, text);
            }
            vm.set_value_def(
                obj,
                id_lut!(byte),
                e.value
                    .map(|v| ScriptValue::from(v as f64))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_set_up_any_protocol_and_the_first_calls_keep_working() {
        let (mut cx, _app) = crate::panels::panel_app();
        let config = |cx: &mut Cx| cx.get_global::<Instrument>().bus.config;
        cx.with_vm(|vm| {
            script_eval!(vm, {
                mod.dso.bus_protocol("SPI")
                mod.dso.bus_inputs("analog", 1, 2, 3)
                mod.dso.bus_threshold(0.5)
                mod.dso.bus_spi(3, true)
                mod.dso.bus_uart(32000, 8, "even", 1.5, false)
            })
        });
        let c = config(&mut cx);
        assert_eq!(c.input_label(), "MOSI CH1 · CLK CH2 · CS CH3");
        assert_eq!(c.settings_label(), "Mode 3 · CS high · 8 bits · MSB first · MOSI 0.5 V hysteresis 0.1 V · CLK 0.5 V hysteresis 0.1 V · CS 0.5 V hysteresis 0.1 V");
        let status = |cx: &mut Cx| {
            cx.with_vm(|vm| {
                let v = script_eval!(vm, {
                    let b = mod.dso.status().bus
                    "" + b.protocol + "|" + b.inputs + "|" + b.data + "|" + b.threshold + "|" + b.spi_mode + "|" + b.baud + "|" + b.stops + "|" + b.parity
                });
                vm.cast_to_string(v).to_string()
            })
        };
        assert_eq!(status(&mut cx), "SPI|analog|1|0.5|3|32000|1.5|even");
        cx.with_vm(|vm| {
            script_eval!(vm, {
                mod.dso.bus_pin("miso", "D7")
                mod.dso.bus_pin("CS", "off")
                mod.dso.bus_param("bits", 16)
                mod.dso.bus_param("order", "LSB first")
            })
        });
        let c = config(&mut cx);
        assert_eq!((c.input_label().as_str(), c.param("bits"), c.param("order")), ("MOSI CH1 · CLK CH2 · MISO D7", 16, 1));
        assert!(status(&mut cx).starts_with("SPI|mixed|"));
        cx.with_vm(|vm| {
            script_eval!(vm, {
                mod.dso.bus_protocol("can")
                mod.dso.bus_pin("CAN", "CH1-CH2")
                mod.dso.bus_param("bitrate", 250000)
            })
        });
        let c = config(&mut cx);
        assert_eq!((c.protocol, c.input_label().as_str(), c.param("bitrate")), (Protocol::Can, "CAN CH1−CH2", 250_000));
        assert_eq!(c.pins[0].level(), Some((0.7, 0.4)));
        // Rejected calls change nothing.
        for call in 0..5 {
            cx.with_vm(|vm| match call {
                0 => script_eval!(vm, { mod.dso.bus_protocol("telex") }),
                1 => script_eval!(vm, { mod.dso.bus_pin("CAN", "CH5") }),
                2 => script_eval!(vm, { mod.dso.bus_pin("CAN", "off") }),
                3 => script_eval!(vm, { mod.dso.bus_param("bitrate", 5000000) }),
                _ => script_eval!(vm, { mod.dso.bus_threshold(1, -1) }),
            });
            assert_eq!(config(&mut cx), c, "{call}");
        }
    }
}
