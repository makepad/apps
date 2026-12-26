use super::*;
use crate::{capture::Frame, pane_overlays::PaneOverlay, spectrum::Spectrum};

/// The spectrum of `frame`, also where no pane shows one. `known` was read for the same status.
fn spectrum_of(s: &Instrument, frame: &Frame, known: Option<&Arc<Spectrum>>) -> Option<Arc<Spectrum>> {
    known.filter(|k| k.channel == frame.channel && k.hardware_frames == frame.hardware_frames).cloned()
        .or_else(|| s.capture.as_ref()?.read_spectrum(frame))
}

pub(super) fn status(vm: &mut ScriptVm) -> ScriptValue {
    let (frame, spectrum, trigger, channels, ethernet_ip, status, meter, menu, focus, mode, depth, display_fps) = vm.with_cx(|cx| {
        cx.get_global_ref::<Instrument>().map(|s| {
            (s.frame(), s.frame().and_then(|f| spectrum_of(s, &f, None)), s.trigger(), s.snapshot.as_ref().and_then(|s| s.channel_enabled), s.snapshot.as_ref().and_then(|s| s.ethernet_ip), s.status().to_owned(),
                s.meter(), s.trigger_menu, s.focus, s.render_mode(), s.waterfall_depth, s.display_fps)
        }).unwrap_or_else(|| (None, None, None, None, None, "Starting".into(), false, false, true, RenderMode::Surface, DEFAULT_WATERFALL_DEPTH, 0.0))
    });
    let obj = vm.new_object();
    let path=vm.with_cx(|cx|cx.get_global_ref::<Instrument>().and_then(|s|s.snapshot.as_ref()).map_or_else(Default::default,|s|s.setup.trigger_path));
    let coupling=path.coupling.map(|v|vm.new_string(v.token())).unwrap_or(NIL);
    vm.set_value_def(obj,id_lut!(trigger_coupling),coupling);
    vm.set_value_def(obj,id_lut!(trigger_noise_reject),path.noise.map(ScriptValue::from).unwrap_or(NIL));
    vm.set_value_def(obj,id_lut!(trigger_holdoff_seconds),path.holdoff.map(ScriptValue::from).unwrap_or(NIL));
    use crate::trigger_qualifier::Values;
    let extra=vm.new_object();
    match path.qualifier{
        Values::None=>{}
        Values::Pattern(_,bits,levels)=>{
            let b=vm.heap_mut().new_array();let v=vm.heap_mut().new_array();
            for (i,level) in bits.into_iter().zip(levels){let name=vm.new_string(crate::trigger_qualifier::BIT_NAMES[i as usize]);vm.heap_mut().array_push_unchecked(b,name);vm.heap_mut().array_push_unchecked(v,level.into());}
            vm.set_value_def(extra,id_lut!(pattern),ScriptValue::from(b));vm.set_value_def(extra,id_lut!(thresholds),ScriptValue::from(v));
        }
        Values::Delay(b)|Values::SetupHold(b,_,_)=>{
            let src=vm.new_string(b.source);let slope=vm.new_string(b.slope);
            vm.set_value_def(extra,id_lut!(source_b),src);vm.set_value_def(extra,id_lut!(slope_b),slope);vm.set_value_def(extra,id_lut!(level_b),b.volts);
            if let Values::SetupHold(_,s,h)=path.qualifier{vm.set_value_def(extra,id_lut!(setup),s);vm.set_value_def(extra,id_lut!(hold),h);}
        }
        Values::Window(s)=>{let v=vm.new_string(s);vm.set_value_def(extra,id_lut!(win_mode),v);}
        Values::Nth(n,t)=>{vm.set_value_def(extra,id_lut!(nth_n),f64::from(n));vm.set_value_def(extra,id_lut!(nth_idle),t);}
        Values::Video(s,sync,n)=>{let s=vm.new_string(s);let sync=vm.new_string(sync);vm.set_value_def(extra,id_lut!(video_std),s);vm.set_value_def(extra,id_lut!(video_sync),sync);vm.set_value_def(extra,id_lut!(video_line),f64::from(n));}
    }
    vm.set_value_def(obj,id_lut!(trigger_qualifiers),extra);
    let usb = crate::usb_gadget_panel::status(vm); vm.set_value_def(obj,id_lut!(usb_device),usb);
    let audio=crate::audio_panel::status(vm); vm.set_value_def(obj,id_lut!(audio),audio);
    let fixture=crate::component_panel::status(vm); vm.set_value_def(obj,id_lut!(component_meter),fixture);
    let fra=crate::fra_api::status(vm);
    vm.set_value_def(obj,id_lut!(fra),fra);
    let net=crate::network_panel::status(vm); vm.set_value_def(obj,id_lut!(network),net);
    let replay=crate::replay_api::status(vm); vm.set_value_def(obj,id_lut!(replay),replay);
    let generator=crate::generator_panel::status(vm);
    vm.set_value_def(obj,id_lut!(generator),generator);
    let bus=crate::bus_api::status(vm);
    vm.set_value_def(obj,id_lut!(bus),bus);
    raw_api::status(vm, obj);
    let panes = vm.with_cx(|cx| cx.get_global_ref::<Instrument>().map(|s| {
        let frames = s.channel_frames();
        let spectra = frames.each_ref().map(|entry| entry.as_ref().and_then(|f| spectrum_of(s, f, spectrum.as_ref())));
        let comparisons = spectra.each_ref().map(|v| v.as_ref().and_then(|scan| s.comparison_for(scan)));
        let meters = Channel::ALL.map(|ch| {
            (s.preset(ch) == crate::Preset::Wave(RenderMode::Multimeter))
                .then(|| s.pane_meter_readout(ch, s.meter_functions[ch.index()]))
        });
        (s.shown_layout().name(), s.view_groups, Channel::ALL.map(|ch| s.channel_view_name(ch)), s.meter_functions, meters, frames, spectra,
            s.active_channel(), Channel::ALL.map(|ch| s.channel_setup(ch)), s.phase_inputs, s.fft_markers, s.fft_comparison, comparisons, Channel::ALL.map(|ch| PaneOverlay::ALL.map(|kind| s.pane_overlay(ch, kind))), s.snapshot.as_ref().map_or_else(Default::default, |s| s.setup.options))
    }));
    if let Some((layout, groups, modes, meter_functions, meters, frames, spectra, active, setups, phase_inputs, markers, compare_modes, comparisons, overlays, options)) = panes {
        let layout = vm.new_string(layout);
        vm.set_value_def(obj, id_lut!(channel_layout), layout);
        vm.set_value_def(obj, id_lut!(channel), active.map(|ch| ScriptValue::from(ch.number() as f64)).unwrap_or(NIL));
        let panes = vm.new_object();
        for (i, id) in [id_lut!(ch1), id_lut!(ch2), id_lut!(ch3), id_lut!(ch4)].into_iter().enumerate() {
            let pane = vm.new_object();
            let mode = vm.new_string(modes[i]);
            vm.set_value_def(pane, id_lut!(render_mode), mode);
            let function = vm.new_string(crate::component_panel::pane_function_name(meter_functions[i]));
            vm.set_value_def(pane, id_lut!(meter_function), function);
            if let Some((value, note)) = &meters[i] {
                let display = vm.new_string(value);
                vm.set_value_def(pane, id_lut!(meter_display), display);
                let note = vm.new_string(note);
                vm.set_value_def(pane, id_lut!(meter_note), note);
            }
            vm.set_value_def(pane, id_lut!(probe_ratio), options[i].probe_ratio.map(ScriptValue::from).unwrap_or(NIL));
            let band = options[i].bandwidth.map(|b| vm.new_string(&b.token())).unwrap_or(NIL);
            vm.set_value_def(pane, id_lut!(bandwidth), band);
            for (id, on) in [id_lut!(math_overlay), id_lut!(fft_overlay), id_lut!(la_overlay)].into_iter().zip(overlays[i]) { vm.set_value_def(pane, id, on); }
            vm.set_value_def(pane, id_lut!(fft_markers), markers[i]);
            let compare_mode = vm.new_string(compare_modes[i].name());
            vm.set_value_def(pane, id_lut!(fft_comparison), compare_mode);
            vm.set_value_def(pane, id_lut!(fft_comparison_sweeps), comparisons[i].as_ref().map_or(0.0, |c| c.count as f64));
            let peak = comparisons[i].as_ref().and_then(|c| c.peak);
            vm.set_value_def(pane, id_lut!(fft_comparison_peak_hz), peak.map(|p| ScriptValue::from(p.0)).unwrap_or(NIL));
            vm.set_value_def(pane, id_lut!(fft_comparison_peak_dbv), peak.map(|p| ScriptValue::from(p.1)).unwrap_or(NIL));
            let provenance = spectra[i].as_ref().map(|s| vm.new_string(s.source.token())).unwrap_or(NIL);
            vm.set_value_def(pane, id_lut!(fft_source), provenance);
            let rbw = spectra[i].as_ref().map(|s| ScriptValue::from(1.5*s.resolution_hz)).unwrap_or(NIL);
            vm.set_value_def(pane, id_lut!(fft_enbw_hz), rbw);
            let list = vm.heap_mut().new_array();
            if let Some(spectrum) = &spectra[i] {
                for peak in &spectrum.peaks {
                    let item = vm.new_object();
                    vm.set_value_def(item, id_lut!(hz), peak.hz);
                    vm.set_value_def(item, id_lut!(dbv_rms), peak.dbv);
                    vm.heap_mut().array_push_unchecked(list, item.into());
                }
            }
            vm.set_value_def(pane, id_lut!(fft_peaks), ScriptValue::from(list));
            vm.set_value_def(pane, id_lut!(phase_x), phase_inputs[i][0].number() as f64);
            vm.set_value_def(pane, id_lut!(phase_y), phase_inputs[i][1].number() as f64);
            vm.set_value_def(pane, id_lut!(view_group), (groups[i] + 1) as f64);
            vm.set_value_def(pane, id_lut!(enabled), channels.map(|mask| ScriptValue::from(mask[i])).unwrap_or(NIL));
            vm.set_value_def(pane, id_lut!(selected), active == Some(Channel::ALL[i]));
            let frame = frames[i].as_deref();
            let timing = frame.and_then(|f| f.timing().ok());
            let source = timing.map(|r| vm.new_string(r.source)).unwrap_or(NIL);
            vm.set_value_def(pane, id_lut!(timing_source), source);
            vm.set_value_def(pane, id_lut!(points), frame.map_or(0., |f| f.samples.len() as f64));
            let coupling = setups[i].map(|(_, _, c)| vm.new_string(c.token())).unwrap_or(NIL);
            vm.set_value_def(pane, id_lut!(coupling), coupling);
            vm.set_value_def(pane, id_lut!(clipped), frame.map(|f| ScriptValue::from(f.clipped)).unwrap_or(NIL));
            for (field, number) in [
                (id_lut!(frequency_hz), timing.map(|r| r.frequency_hz)),
                (id_lut!(period_seconds), timing.map(|r| r.period_seconds)),
                (id_lut!(positive_duty_percent), timing.map(|r| r.positive_duty_percent)),
                (id_lut!(timing_aperture_seconds), timing.map(|r| r.aperture_seconds)),
                (id_lut!(timing_cycles), timing.map(|r| f64::from(r.cycles))),
                (id_lut!(dc_volts), frame.filter(|f| !f.clipped).map(|f| f.dc_volts)),
                (id_lut!(display_mean_volts), frame.map(|f| f.mean_volts)),
                (id_lut!(rms_volts), frame.map(|f| f.rms_volts)), (id_lut!(min_volts), frame.map(|f| f.min_volts)),
                (id_lut!(max_volts), frame.map(|f| f.max_volts)), (id_lut!(volts_div), setups[i].map(|s| s.0)),
                (id_lut!(offset), setups[i].map(|s| s.1)), (id_lut!(x_origin), frame.map(|f| f.x_origin)),
                (id_lut!(x_increment), frame.map(|f| f.x_increment)),
                (id_lut!(spectrum_peak_hz), spectra[i].as_ref().and_then(|s| s.peak_hz)),
                (id_lut!(spectrum_peak_dbv), spectra[i].as_ref().and_then(|s| s.peak_dbv)),
            ] {
                vm.set_value_def(pane, field, number.filter(|n| n.is_finite()).map(ScriptValue::from).unwrap_or(NIL));
            }
            let stats = measurement_stats(vm, Channel::ALL[i]);
            vm.set_value_def(pane, id_lut!(statistics), stats);
            vm.set_value_def(panes, id, pane);
        }
        vm.set_value_def(obj, id_lut!(channels), panes);
    }
    let family = vm.with_cx(|cx| cx.get_global_ref::<Instrument>().and_then(|s| s.snapshot.as_ref().map(|s| s.setup.trigger_family))).unwrap_or_default();
    let token=family.family.map(|f|vm.new_string(f.token())).unwrap_or(NIL);
    vm.set_value_def(obj,id_lut!(trigger_family),token);
    let when=family.condition.map(|c|vm.new_string(c.token())).unwrap_or(NIL);
    vm.set_value_def(obj,id_lut!(trigger_condition),when);
    let pol=family.positive.map(|p|vm.new_string(if p {"Pos"} else {"Neg"})).unwrap_or(NIL);
    vm.set_value_def(obj,id_lut!(trigger_polarity),pol);
    for (id,n) in [(id_lut!(trigger_time_seconds),family.time),(id_lut!(trigger_upper_seconds),family.upper_time),
        (id_lut!(trigger_low_volts),family.low),(id_lut!(trigger_high_volts),family.high)] {
        vm.set_value_def(obj,id,n.map(ScriptValue::from).unwrap_or(NIL));
    }
    let status = vm.new_string(&status);
    let view = vm.new_string(if meter { "meter" } else { "waveform" });
    vm.set_value_def(obj, id_lut!(status), status);
    vm.set_value_def(obj, id_lut!(view), view);
    let ip = ethernet_ip.map(|ip| vm.new_string(&ip.to_string())).unwrap_or(NIL);
    vm.set_value_def(obj, id_lut!(ethernet_ip), ip);
    vm.set_value_def(obj, id_lut!(connected), channels.is_some());
    vm.set_value_def(obj, id_lut!(trigger_menu), menu);
    vm.set_value_def(obj, id_lut!(focus), focus);
    let (sync, page, slide) = vm.with_cx(|cx| cx.get_global_ref::<Instrument>().map_or((true, "ch1", None),
        |s| (s.screen_sync_enabled, s.screen_page, s.screen_slide)));
    vm.set_value_def(obj, id_lut!(screen_sync), sync);
    vm.set_value_def(obj, id_lut!(screen_sync_connected), crate::screen_link::connected());
    let page = vm.new_string(page);
    vm.set_value_def(obj, id_lut!(settings_page), page);
    vm.set_value_def(obj, id_lut!(swipe_channel), slide.map(|g| (1. + f64::from(g.channel)).into()).unwrap_or(NIL));
    vm.set_value_def(obj, id_lut!(swipe_fraction), slide.map(|g| g.fraction().into()).unwrap_or(NIL));
    let visible = vm.with_cx(|cx| cx.get_global_ref::<Instrument>().is_none_or(|s| s.overlays_visible));
    let numbers_mode = vm.new_string(if visible { "on" } else { "off" });
    vm.set_value_def(obj, id_lut!(numbers_mode), numbers_mode);
    vm.set_value_def(obj, id_lut!(overlays_visible), visible);
    let (locked, zoom, cursors, history, digital) = vm.with_cx(|cx| cx.get_global_ref::<Instrument>().map(|s|
        (s.touch_locked, s.wave_zoom, s.cursors.mode_name(), s.history_record(), s.capture.as_ref().map(|c| c.logic())))
        .unwrap_or((false, false, "off", None, None)));
    vm.set_value_def(obj, id_lut!(touch_locked), locked);
    vm.set_value_def(obj, id_lut!(wave_zoom), zoom);
    let cursors = vm.new_string(cursors);
    vm.set_value_def(obj, id_lut!(cursors), cursors);
    vm.set_value_def(obj, id_lut!(history_record), history.map(|n| ScriptValue::from(n as f64)).unwrap_or(NIL));
    if let Some(d) = digital {
        let l = vm.new_object();
        vm.set_value_def(l,id_lut!(enabled), d.enabled.map(ScriptValue::from).unwrap_or(NIL));
        vm.set_value_def(l,id_lut!(probe), d.probe.map(ScriptValue::from).unwrap_or(NIL));
        vm.set_value_def(l,id_lut!(lines), f64::from(d.lines));
        let status = vm.new_string(&d.status);
        vm.set_value_def(l,id_lut!(status),status);
        let record = d.trace.as_deref();
        vm.set_value_def(l,id_lut!(points),record.map_or(0.,|t| t.words.len() as f64));
        for (id,num) in [(id_lut!(threshold1),d.thresholds.map(|a| a[0])), (id_lut!(threshold2),d.thresholds.map(|a| a[1])),
            (id_lut!(x_origin),record.map(|r|r.x_origin)), (id_lut!(x_increment),record.map(|r|r.x_increment)),
            (id_lut!(hardware_frames),record.map(|r|r.hardware_frames as f64))] {
            vm.set_value_def(l,id,num.map(ScriptValue::from).unwrap_or(NIL));
        }
        vm.set_value_def(obj,id_lut!(logic),l);
    }
    let theme=vm.with_cx(|cx|cx.get_global_ref::<Instrument>().map_or_else(|| crate::display_appearance::Theme::default().name(), |s| s.theme.name()));
    let theme=vm.new_string(theme);
    vm.set_value_def(obj,id_lut!(theme),theme);
    let pen = vm.with_cx(|cx| cx.get_global_ref::<Instrument>().map_or(2.5, |s| s.trace_weight));
    vm.set_value_def(obj, id_lut!(trace_weight), pen);
    if let Some(a)=vm.with_cx(|cx|cx.get_global_ref::<Instrument>().map(|s|s.appearance)) {
        let mode=vm.new_string(a.grid.name());
        vm.set_value_def(obj,id_lut!(graticule),mode);
        let persistence=vm.new_string(a.persistence.name());vm.set_value_def(obj,id_lut!(persistence_time),persistence);
        vm.set_value_def(obj,id_lut!(waveform_freeze),a.hold_history);
        vm.set_value_def(obj,id_lut!(cursor_brightness),f64::from(a.cursor_brightness));
        vm.set_value_def(obj,id_lut!(window_transparency),f64::from(a.transparency));
        vm.set_value_def(obj,id_lut!(show_scale),a.show_scale);
        vm.set_value_def(obj,id_lut!(color_grade),a.color_grade);
        let style = vm.new_string(if a.sample_dots { "dots" } else { "vector" });
        vm.set_value_def(obj,id_lut!(trace_style),style);
        let counts = vm.with_cx(|cx| cx.get_global_ref::<Instrument>().filter(|s| s.appearance.color_grade && s.graded_epoch == s.appearance.phosphor_epoch).map_or([0; 4], |s| s.graded_acquisitions));
        let graded = vm.new_object();
        for (key, count) in [id_lut!(ch1),id_lut!(ch2),id_lut!(ch3),id_lut!(ch4)].into_iter().zip(counts) {
            vm.set_value_def(graded, key, f64::from(count));
        }
        vm.set_value_def(obj,id_lut!(graded_acquisitions),graded);
        vm.set_value_def(obj,id_lut!(grid_brightness),f64::from(a.grid_brightness));
        vm.set_value_def(obj,id_lut!(trace_intensity),f64::from(a.trace_intensity));
    }
    let glow = mode == RenderMode::Phosphor;
    vm.set_value_def(obj, id_lut!(glow), glow);
    vm.set_value_def(obj, id_lut!(persistence), glow);
    let mode_name = vm.new_string(mode.name());
    vm.set_value_def(obj, id_lut!(render_mode), mode_name);
    vm.set_value_def(obj, id_lut!(waterfall), mode.is_3d());
    vm.set_value_def(obj, id_lut!(waterfall_depth), depth);
    let (ui_mode, desktop, show_fps) = vm.with_cx(|cx| cx.get_global_ref::<Instrument>()
        .map_or_else(Default::default, |s| (s.ui_mode, s.desk.on, s.show_fps)));
    let ui_mode = vm.new_string(ui_mode.name());
    vm.set_value_def(obj, id_lut!(ui_mode), ui_mode);
    // The layout in use: the setting, or what Auto found.
    let ui_layout = vm.new_string(if desktop { "desktop" } else { "touch" });
    vm.set_value_def(obj, id_lut!(ui_layout), ui_layout);
    vm.set_value_def(obj, id_lut!(show_fps), show_fps);
    vm.set_value_def(obj, id_lut!(display_fps), display_fps);
    let held = vm.with_cx(|cx| cx.get_global_ref::<Instrument>().is_some_and(|s| s.panel_render_held));
    vm.set_value_def(obj, id_lut!(panel_render_held), held);
    let reason = if held { vm.new_string("local_gpu_lease") } else { NIL };
    vm.set_value_def(obj, id_lut!(panel_render_hold_reason), reason);
    let spectrum = spectrum.as_deref();
    let source = spectrum.map(|s| vm.new_string(s.source.token())).unwrap_or(NIL);
    vm.set_value_def(obj, id_lut!(spectrum_source), source);
    for (id, value) in [
        (id_lut!(spectrum_result_id), spectrum.map(|s| s.result_id as f64)),
        (id_lut!(spectrum_input_points), spectrum.map(|s| s.input_points as f64)),
        (id_lut!(spectrum_fft_points), spectrum.map(|s| s.fft_points as f64)),
        (id_lut!(spectrum_peak_hz), spectrum.and_then(|s| s.peak_hz)),
        (id_lut!(spectrum_peak_dbv), spectrum.and_then(|s| s.peak_dbv)),
        (id_lut!(spectrum_resolution_hz), spectrum.map(|s| s.resolution_hz)),
        (id_lut!(spectrum_bin_spacing_hz), spectrum.map(|s| s.bin_hz)),
        (id_lut!(spectrum_nyquist_hz), spectrum.map(|s| s.nyquist_hz)),
    ] {
        vm.set_value_def(obj, id, value.filter(|v| v.is_finite()).map(ScriptValue::from).unwrap_or(NIL));
    }
    // Trigger readbacks remain available between acquisitions, including when the selected
    // waveform is disabled. Earlier stream records carry only status and level.
    let trigger_status = trigger.map(|t| t.status).or_else(|| frame.as_ref().map(|f| f.trigger_status));
    let trigger_level = trigger.map(|t| t.level_volts).or_else(|| frame.as_ref().map(|f| f.trigger_level));
    for (field, text) in [
        (id_lut!(trigger_sweep), trigger.map(|t| t.sweep.as_str().to_owned())),
        (id_lut!(trigger_source), trigger.map(|t| t.source.to_string())),
        (id_lut!(trigger_slope), trigger.map(|t| t.slope.as_str().to_owned())),
        (id_lut!(trigger_status), trigger_status.map(|s| format!("{s:?}"))),
    ] {
        let text = text.as_deref().map(|s| vm.new_string(s)).unwrap_or(NIL);
        vm.set_value_def(obj, field, text);
    }
    let running = trigger.map(|t| t.status != TriggerStatus::Stopped).or_else(|| frame.as_ref().map(|f| f.running));
    vm.set_value_def(obj, id_lut!(running), running.map(ScriptValue::from).unwrap_or(NIL));
    vm.set_value_def(obj, id_lut!(trigger_level), trigger_level.filter(|v| v.is_finite()).map(ScriptValue::from).unwrap_or(NIL));
    if let Some(channels) = channels {
        for (id, enabled) in [id_lut!(ch1_enabled), id_lut!(ch2_enabled), id_lut!(ch3_enabled), id_lut!(ch4_enabled)].into_iter().zip(channels) {
            vm.set_value_def(obj, id, enabled);
        }
    }
    let dc = frame.as_ref().filter(|f| !f.clipped && matches!(f.coupling, Coupling::DC | Coupling::DC50))
        .map(|f| f.dc_volts).filter(|v| v.is_finite()).map(ScriptValue::from).unwrap_or(NIL);
    vm.set_value_def(obj, id_lut!(dc_volts), dc);
    if let Some(f) = frame {
        for (id, value) in [
            (id_lut!(sequence), f.sequence as f64), (id_lut!(hardware_frames), f.hardware_frames as f64),
            (id_lut!(volts_div), f.volts_per_div), (id_lut!(time_div), f.seconds_per_div),
            (id_lut!(offset), f.offset_volts), (id_lut!(delay), f.delay_seconds),
            (id_lut!(min_volts), f.min_volts),
            (id_lut!(max_volts), f.max_volts), (id_lut!(rms_volts), f.rms_volts),
            (id_lut!(adc_sample_rate_hz), f.adc_sample_rate_hz), (id_lut!(hardware_fps), f.hardware_fps), (id_lut!(display_mean_volts), f.mean_volts),
            (id_lut!(waveforms_per_second), f.transfer_fps), (id_lut!(points), f.samples.len() as f64),
            (id_lut!(x_origin), f.x_origin), (id_lut!(x_increment), f.x_increment),
        ] {
            vm.set_value_def(obj, id, if value.is_finite() {value.into()} else {NIL});
        }
        let ch = f.channel.number();
        vm.set_value_def(obj, id_lut!(channel), ch as f64);
        vm.set_value_def(obj, id_lut!(clipped), f.clipped);
        let coupling = vm.new_string(match f.coupling {Coupling::DC => "DC", Coupling::AC => "AC", Coupling::Ground => "GND", Coupling::DC50 => "DC50"});
        vm.set_value_def(obj, id_lut!(coupling), coupling);
    }
    obj.into()
}
