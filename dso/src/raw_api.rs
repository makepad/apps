use super::*;
#[path="event_api.rs"]
mod event_api;
use crate::raw_record::Tool;
use crate::raw_test::{Rule,Zone};

pub(super) fn status(vm: &mut ScriptVm, obj: ScriptObject) {
    let raw = vm.with_cx(|cx| cx.get_global_ref::<Instrument>().and_then(|s| {
        let ch = s.raw.source?;
        let raw=&s.raw;
        let test=&raw.test;
        let slot=raw.refs.selected;
        let stored=raw.refs.slots[slot].as_ref().map(|r|(r.channel.number(),r.id));
        Some((ch, raw.record.clone(), raw.window, raw.tool, test.rule.clone(), test.running,
            test.passed,test.failed,test.skipped,test.failures.len(),raw.hit,slot,stored,raw.refs.visible,raw.refs.appearance[slot].clone(),raw.delta.clone(),raw.message.clone(),raw.download.is_some()))
    }));
    if let Some((ch,record,w,tool,rule,running,passed,failed,skipped,count,hit,slot,stored,visible,appearance,delta,message,loading)) = raw {
        let info = vm.new_object();
        vm.set_value_def(info, id_lut!(channel), f64::from(ch.number()));
        if let Some(r) = record {
            vm.set_value_def(info, id_lut!(full_memory), r.deep);
            vm.set_value_def(info, id_lut!(hardware_frames), r.id as f64);
            vm.set_value_def(info, id_lut!(points), r.data.samples.len() as f64);
            vm.set_value_def(info, id_lut!(first_index), w.first as f64);
            vm.set_value_def(info, id_lut!(last_index), w.last as f64);
            vm.set_value_def(info, id_lut!(x_origin), r.data.x_origin);
            vm.set_value_def(info, id_lut!(x_increment), r.data.x_increment);
            vm.set_value_def(info, id_lut!(from_seconds), r.time(w.first));
            vm.set_value_def(info, id_lut!(to_seconds), r.time(w.last));
        }
        let tool=vm.new_string(match tool {Tool::Zoom=>"zoom",Tool::Test=>"test",Tool::Reference=>"reference",Tool::Histogram=>"histogram",Tool::Search=>"search"});
        vm.set_value_def(info,id_lut!(tool),tool);
        let kind=vm.new_string(match rule {None=>"none",Some(Rule::Mask{..})=>"mask",Some(Rule::Exclude{..})=>"exclude"});
        vm.set_value_def(info,id_lut!(rule),kind);
        match rule {
            Some(Rule::Mask {x,y,..}) => {
                vm.set_value_def(info,id_lut!(tolerance_samples),x as f64);
                vm.set_value_def(info,id_lut!(tolerance_volts),y);
            }
            Some(Rule::Exclude{zone,..}) => {
                for (key,value) in [(id_lut!(zone_from),zone.from),(id_lut!(zone_to),zone.to),(id_lut!(zone_low),zone.low),(id_lut!(zone_high),zone.high)] {
                    vm.set_value_def(info,key,value);
                }
            }
            None=>{}
        }
        vm.set_value_def(info,id_lut!(testing),running);
        vm.set_value_def(info,id_lut!(tested),(passed+failed) as f64);
        vm.set_value_def(info,id_lut!(passed),passed as f64);
        vm.set_value_def(info,id_lut!(failed),failed as f64);
        vm.set_value_def(info,id_lut!(skipped),skipped as f64);
        vm.set_value_def(info,id_lut!(retained_failures),count as f64);
        vm.set_value_def(info,id_lut!(violation_seconds),hit.map(ScriptValue::from).unwrap_or(NIL));
        vm.set_value_def(info,id_lut!(ref_slot),(slot+1) as f64);
        let msg=message.as_ref().map(|s| vm.new_string(s)).unwrap_or(NIL);
        vm.set_value_def(info,id_lut!(message),msg);
        vm.set_value_def(info,id_lut!(loading),loading);
        vm.set_value_def(info,id_lut!(difference),delta.is_some());
        if let Some(d)=delta {
            vm.set_value_def(info,id_lut!(difference_points),d.data.samples.len() as f64);
            vm.set_value_def(info,id_lut!(difference_origin),d.data.x_origin);
        }
        vm.set_value_def(info,id_lut!(ref_gain),appearance.gain);
        vm.set_value_def(info,id_lut!(ref_offset),appearance.offset);
        let label=vm.new_string(&appearance.label);
        vm.set_value_def(info,id_lut!(ref_label),label);
        let color=vm.new_string(crate::reference::COLORS[appearance.color].0);
        vm.set_value_def(info,id_lut!(ref_color),color);
        vm.set_value_def(info,id_lut!(ref_visible),visible && stored.is_some());
        if let Some((channel,id))=stored {
            vm.set_value_def(info,id_lut!(ref_channel),f64::from(channel));
            vm.set_value_def(info,id_lut!(ref_record),id as f64);
        }
        let histogram=vm.with_cx(|cx| {
            let s=cx.get_global_ref::<Instrument>()?;
            let h=&s.raw.histogram;
            let g=h.gate?;
            Some((h.axis.name(),g,h.accumulating,h.result.clone(),h.width()?,h.center(h.result.median_index())?,h.center(h.result.mode_index() as f64)?,h.height_fraction()))
        });
        if let Some((axis,g,accumulating,d,width,median,mode,size))=histogram {
            let h=vm.new_object();
            if let Some((fitted,(scale,offset)))=vm.with_cx(|cx|{
                let raw=&cx.get_global_ref::<Instrument>()?.raw;
                Some((raw.histogram.original_window.is_some(),raw.histogram.display_axis(raw.record.as_ref()?)))
            }){
                vm.set_value_def(h,id_lut!(fitted),fitted);
                vm.set_value_def(h,id_lut!(display_volts_per_div),scale);
                vm.set_value_def(h,id_lut!(display_center_volts),-offset);
            }
            let axis=vm.new_string(axis);vm.set_value_def(h,id_lut!(axis),axis);
            vm.set_value_def(h,id_lut!(accumulating),accumulating);
            for (key,v) in [(id_lut!(hits),d.hits as f64),(id_lut!(records),d.records as f64),(id_lut!(peak_count),d.peak() as f64),
                (id_lut!(bin_width),width),(id_lut!(size_fraction),size),(id_lut!(from_seconds),g.from),(id_lut!(to_seconds),g.to),
                (id_lut!(low_volts),g.low),(id_lut!(high_volts),g.high)] {vm.set_value_def(h,key,v);}
            vm.set_value_def(h,id_lut!(median),d.exact_median.map(ScriptValue::from).unwrap_or(NIL));
            if d.hits>0 {
                for (key,v) in [(id_lut!(minimum),d.min),(id_lut!(maximum),d.max),(id_lut!(span),d.max-d.min),
                    (id_lut!(mean),d.mean),(id_lut!(standard_deviation),d.deviation()),(id_lut!(median_bin),median),(id_lut!(mode_bin),mode)] {vm.set_value_def(h,key,v);}
            }
            let bins=vm.heap_mut().new_array();
            for n in d.bins {vm.heap_mut().array_push_unchecked(bins,ScriptValue::from(n as f64));}
            vm.set_value_def(h,id_lut!(bins),ScriptValue::from(bins));vm.set_value_def(info,id_lut!(histogram),h);
        }
        event_api::status(vm,info);
        vm.set_value_def(obj,id_lut!(raw_inspector),info);
    }
}

pub(super) fn install(vm: &mut ScriptVm, module: ScriptObject) {
    event_api::install(vm,module);
    vm.add_method(module,id_lut!(inspect_raw),script_args!(number=NIL),|vm,args| {
        let Some(ch) = channel_arg(vm.value(args,id!(number))) else { return fail(vm,"Expected analog input 1–4"); };
        vm.with_cx_mut(|cx| cx.get_global::<Instrument>().inspect_raw(ch));
        TRUE
    });
    vm.add_method(module,id_lut!(freeze_full_raw),script_args!(),|vm,_| {
        vm.with_cx_mut(|cx|cx.get_global::<Instrument>().freeze_full()).into()
    });
    vm.add_method(module,id_lut!(close_raw),script_args!(),|vm,_| {
        vm.with_cx_mut(|cx| cx.get_global::<Instrument>().close_raw());
        TRUE
    });
    vm.add_method(module,id_lut!(raw_window),script_args!(factor=NIL, center=NIL),|vm,args| {
        let Some(factor) = vm.value(args,id!(factor)).as_number() else { return fail(vm,"Expected relative zoom factor"); };
        let center = vm.value(args,id!(center));
        if !center.is_nil() && center.as_number().is_none() { return fail(vm,"Expected normalized overview position"); }
        vm.with_cx_mut(|cx| cx.get_global::<Instrument>().raw_window(factor,center.as_number())).into()
    });
    vm.add_method(module,id_lut!(raw_point),script_args!(index=NIL),|vm,args| {
        let Some(i)=vm.value(args,id!(index)).as_number().filter(|n|n.fract()==0. && *n>=0.).map(|v|v as usize) else {return NIL;};
        let point=vm.with_cx(|cx| {
            let s=cx.get_global_ref::<Instrument>()?;
            let r=s.raw.record.as_ref()?;
            let v=*r.data.samples.get(i)?;
            let value=s.raw.delta.as_ref().and_then(|d|{
                let start=((d.data.x_origin-r.data.x_origin)/r.data.x_increment).round() as usize;
                d.data.samples.get(i.checked_sub(start)?).copied()
            });
            Some((r.time(i),v,value))
        });
        let Some((t,v,d))=point else {return NIL;};
        let o=vm.new_object(); vm.set_value_def(o,id_lut!(seconds),t); vm.set_value_def(o,id_lut!(volts),f64::from(v));
        vm.set_value_def(o,id_lut!(difference_volts),d.map(|v|ScriptValue::from(f64::from(v))).unwrap_or(NIL));
        o.into()
    });
    vm.add_method(module,id_lut!(raw_tool),script_args!(name=NIL),|vm,args| {
        let arg=vm.value(args,id!(name));
        let tool=match vm.cast_to_string(arg).as_str() { "zoom"=>Tool::Zoom, "test"=>Tool::Test, "reference"=>Tool::Reference,"histogram"=>Tool::Histogram,"search"=>Tool::Search,
            _=>return fail(vm,"Expected zoom, test, reference, histogram or search") };
        vm.with_cx_mut(|cx| { let s=cx.get_global::<Instrument>(); s.raw.switch_tool(tool); s.dirty=true; });
        TRUE
    });
    vm.add_method(module,id_lut!(histogram_fit),script_args!(on=NIL),|vm,args|{
        let Some(on)=vm.value(args,id!(on)).as_bool() else{return fail(vm,"Expected a boolean");};
        vm.with_cx_mut(|cx|{let s=cx.get_global::<Instrument>();let ok=s.raw.fit_histogram(on);s.dirty|=ok;ok}).into()
    });
    vm.add_method(module,id_lut!(histogram_gate_to_signal),script_args!(),|vm,_|{
        vm.with_cx_mut(|cx|{let s=cx.get_global::<Instrument>();let ok=s.raw.gate_to_signal();s.dirty|=ok;ok}).into()
    });
    vm.add_method(module,id_lut!(histogram_gate),script_args!(axis=NIL,from=NIL,to=NIL,low=NIL,high=NIL),|vm,args|{
        let value=vm.value(args,id!(axis));
        let axis=match vm.cast_to_string(value).as_str() {"time"=>crate::histogram::Axis::Time,"voltage"=>crate::histogram::Axis::Voltage,_=>return fail(vm,"Expected time or voltage")};
        let [Some(a),Some(b),Some(c),Some(d)]=[id!(from),id!(to),id!(low),id!(high)].map(|k|vm.value(args,k).as_number()) else{return fail(vm,"Expected four finite gate boundaries");};
        let Some(g)=Zone::new(a,b,c,d) else{return fail(vm,"Gate needs two distinct times and voltages");};
        vm.with_cx_mut(|cx|{let s=cx.get_global::<Instrument>();let ok=s.raw.histogram_gate(g,axis);s.dirty|=ok;ok}).into()
    });
    vm.add_method(module,id_lut!(histogram_run),script_args!(on=NIL),|vm,args|{
        let Some(on)=vm.value(args,id!(on)).as_bool() else {return fail(vm,"Expected a boolean");};
        vm.with_cx_mut(|cx|{let s=cx.get_global::<Instrument>();
            if on && s.raw.histogram.gate.is_none(){return false;}
            if on {s.raw.histogram.start(s.capture.as_ref().and_then(crate::capture::Capture::session_started));}else{s.raw.histogram.accumulating=false;}
            s.dirty=true;true}).into()
    });
    vm.add_method(module,id_lut!(histogram_size),script_args!(percent=NIL),|vm,args|{
        let n=vm.value(args,id!(percent)).as_number();
        let Some(i)=[30.,45.,60.,15.].iter().position(|v|Some(*v)==n) else{return fail(vm,"Expected 15, 30, 45 or 60 percent");};
        vm.with_cx_mut(|cx|{let s=cx.get_global::<Instrument>();s.raw.histogram.extent=i;s.dirty=true;});TRUE
    });
    vm.add_method(module,id_lut!(histogram_zero),script_args!(),|vm,_|{
        vm.with_cx_mut(|cx|{let s=cx.get_global::<Instrument>();s.raw.histogram.zero();s.dirty=true;});TRUE
    });
    vm.add_method(module,id_lut!(raw_mask),script_args!(samples=NIL,volts=NIL),|vm,args| {
        let Some(x)=vm.value(args,id!(samples)).as_number().filter(|n| n.fract()==0. && (0.0..=32.).contains(n)) else { return fail(vm,"X tolerance is 0–32 samples"); };
        let Some(y)=vm.value(args,id!(volts)).as_number() else { return fail(vm,"Expected Y tolerance in volts"); };
        vm.with_cx_mut(|cx| {let s=cx.get_global::<Instrument>(); let ok=s.raw.set_mask(x as usize,y); s.dirty=true; ok}).into()
    });
    vm.add_method(module,id_lut!(raw_zone),script_args!(from=NIL,to=NIL,low=NIL,high=NIL),|vm,args| {
        let [Some(from),Some(to),Some(low),Some(high)]=[id!(from),id!(to),id!(low),id!(high)].map(|id|vm.value(args,id).as_number()) else {return fail(vm,"Expected two times and two voltages");};
        let Some(zone)=Zone::new(from,to,low,high) else {return fail(vm,"Expected finite nonzero extents");};
        vm.with_cx_mut(|cx| {let s=cx.get_global::<Instrument>(); let ok=s.raw.set_zone(zone); s.dirty|=ok; ok}).into()
    });
    vm.add_method(module,id_lut!(raw_test_run),script_args!(running=NIL),|vm,args| {
        let Some(run)=vm.value(args,id!(running)).as_bool() else {return fail(vm,"Expected a boolean");};
        vm.with_cx_mut(|cx|cx.get_global::<Instrument>().raw_test_running(run)).into()
    });
    vm.add_method(module,id_lut!(raw_failure),script_args!(age=NIL),|vm,args| {
        let Some(age)=vm.value(args,id!(age)).as_number().filter(|n|n.fract()==0. && (0.0..16.).contains(n)) else { return fail(vm,"Expected failure age 0–15, newest first"); };
        vm.with_cx_mut(|cx|{let s=cx.get_global::<Instrument>(); let ok=s.raw.failure(age as usize); s.dirty|=ok; ok}).into()
    });
    vm.add_method(module,id_lut!(raw_test_reset),script_args!(),|vm,_| {
        vm.with_cx_mut(|cx|{let s=cx.get_global::<Instrument>(); s.raw.test.reset_counts(); s.raw.hit=None; s.dirty=true;}); TRUE
    });
    vm.add_method(module,id_lut!(reference_position),script_args!(gain=NIL,offset=NIL),|vm,args| {
        let (Some(g),Some(v))=(vm.value(args,id!(gain)).as_number(),vm.value(args,id!(offset)).as_number()) else {return fail(vm,"Expected a display gain and voltage offset");};
        vm.with_cx_mut(|cx| {let s=cx.get_global::<Instrument>(); let ok=s.raw.reference_position(g,v); s.dirty|=ok; ok}).into()
    });
    vm.add_method(module,id_lut!(reference_label),script_args!(text=NIL),|vm,args| {
        let v=vm.value(args,id!(text)); let label=vm.cast_to_string(v);
        vm.with_cx_mut(|cx| {let s=cx.get_global::<Instrument>(); let ok=s.raw.reference_label(&label); s.dirty|=ok; ok}).into()
    });
    vm.add_method(module,id_lut!(reference_color),script_args!(color=NIL),|vm,args| {
        let v=vm.value(args,id!(color)); let color=vm.cast_to_string(v);
        let Some(i)=crate::reference::COLORS.iter().position(|(name,_)|name.eq_ignore_ascii_case(&color)) else {return fail(vm,"Expected blue, rose, mint or white");};
        vm.with_cx_mut(|cx| {let s=cx.get_global::<Instrument>(); let slot=s.raw.refs.selected;
            if s.raw.refs.slots[slot].is_none(){return false;} s.raw.refs.appearance[slot].color=i; s.dirty=true; true}).into()
    });
    vm.add_method(module,id_lut!(reference_subtract),script_args!(on=NIL),|vm,args| {
        let Some(on)=vm.value(args,id!(on)).as_bool() else {return fail(vm,"Expected a boolean");};
        vm.with_cx_mut(|cx| {let s=cx.get_global::<Instrument>(); let ok=s.raw.difference(on); s.dirty=true; ok}).into()
    });
    vm.add_method(module,id_lut!(raw_reference),script_args!(slot=NIL,action=NIL),|vm,args| {
        let Some(slot)=vm.value(args,id!(slot)).as_number().filter(|v|v.fract()==0. && (1.0..=10.).contains(v)) else { return fail(vm,"Expected reference slot 1–10"); };
        let a=vm.value(args,id!(action)); let action=vm.cast_to_string(a);
        vm.with_cx_mut(|cx| {let s=cx.get_global::<Instrument>(); let ok=s.raw.reference(slot as usize-1,&action); s.dirty=true; ok}).into()
    });
}
