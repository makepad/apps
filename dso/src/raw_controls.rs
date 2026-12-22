use super::*;
use crate::raw_record::Tool;
use crate::raw_test::{Rule, Zone};

/// Both targets retain the initial mapping until release. A cancelled gesture
/// restores the starting window, including an overview jump on contact.
pub(crate) struct Pan {
    digit: event::DigitId,
    data: std::sync::Arc<crate::capture::PhaseSamples>,
    original: crate::raw_record::Window,
    start_x: f64,
    center: f64,
    // Fraction of the whole aperture traversed by one logical point.
    rate: f64,
}

impl Pan {
    fn apply(&self, s: &mut Instrument, x: f64, cancelled: bool) {
        if !s.raw.record.as_ref().is_some_and(|r| std::sync::Arc::ptr_eq(&r.data,&self.data)) { return; }
        if cancelled {
            s.raw.window=self.original;
            s.dirty=true;
        } else {
            s.raw_window(1.,Some(self.center + (x-self.start_x)*self.rate));
        }
    }
}

impl App {
    pub(super) fn cancel_raw_contact(&mut self, cx: &mut Cx) {
        if let Some(pan)=self.raw_drag.take() { pan.apply(cx.get_global::<Instrument>(),pan.start_x,true); }
        self.zone_contact=None;
    }
    pub(super) fn sync_raw_controls(&mut self, cx: &mut Cx) {
        let s = cx.get_global::<Instrument>();
        let source = s.raw.source;
        if source.is_none() {
            self.panel.widget(cx,ids!(raw_workspace)).set_visible(cx,false);
            return;
        }
        let (title, axis) = match (source, &s.raw.record) {
            (Some(ch), Some(r)) => {
                let w = s.raw.window;
                (format!("CH{}   {} #{}", ch.number(),if r.deep {"Full RAW"} else {"RAW page"},r.id),
                 format!("{} … {}   ·   {} / {} samples",
                    seconds(r.time(w.first), 5), seconds(r.time(w.last), 5), w.span()+1, r.data.samples.len()))
            }
            (Some(ch), None) => (format!("CH{}   RAW unavailable", ch.number()), "Freeze latest after a RAW page arrives".into()),
            (None, _) => (String::new(), String::new()),
        };
        let raw = &s.raw;
        let tool = raw.tool;
        let test = &raw.test;
        let mask = match test.rule.as_ref() { Some(Rule::Mask {x,y,..}) => Some((*x,*y)), _ => None };
        let has_record = raw.record.is_some();
        let has_rule = test.rule.is_some();
        let has_failures = !test.failures.is_empty();
        let stats = if raw.drawing_zone { "Drag diagonally across the waveform to set an exclusion zone".to_string() }
            else {
                let rule = match test.rule { Some(Rule::Mask {..}) => "Mask", Some(Rule::Exclude {..}) => "Exclusion zone", None => "No rule" };
                format!("{}   ·   {} tested   {} passed   {} failed   {} skipped", rule, test.passed+test.failed, test.passed, test.failed, test.skipped)
            };
        let failure = match test.viewing {
            Some(i) => format!("Failure {} of {}   ‹",i+1,test.failures.len()),
            None => format!("Review failures  ({})",test.failures.len()),
        };
        let running = test.running;
        let slot = raw.refs.selected;
        let r = &raw.refs.slots[slot];
        let ref_name = r.as_ref().map_or_else(|| format!("R{}   empty",slot+1),|r| format!("R{}   CH{} #{}",slot+1,r.channel.number(),r.id));
        let stored = r.is_some();
        let a=raw.refs.appearance[slot].clone();
        let edit_ref=raw.edit_reference && stored;
        let diff=raw.delta.is_some();
        let show_ref = r.is_some() && raw.refs.visible;
        let axis = match tool {
            Tool::Search => crate::event_controls::caption(&raw.search),
            Tool::Histogram => {
                let h=&raw.histogram;
                if h.drawing { "Drag diagonally to gate sample times and voltages".into() }
                else { format!("{} hits   ·   {} {}   ·   peak bin {}   ·   width {}",
                    h.result.hits,h.result.records,if h.result.records==1 {"record"} else {"records"},h.result.peak(),h.width().map_or_else(||"—".into(),|w|h.axis.format(w))) }
            }
            Tool::Test => stats,
            Tool::Reference if diff => format!("CH{} − {ref_name}   ·   original calibrated volts",source.unwrap().number()),
            Tool::Reference if show_ref => format!("{ref_name}   {}   ·   {}×   {}   {}",a.label,a.gain,volts(a.offset,3),crate::reference::COLORS[a.color].0),
            Tool::Reference => format!("{ref_name}   ·   Overlay off"),
            Tool::Zoom => axis,
        };
        let copy_state=if tool==Tool::Search && raw.search.editing {s.require_edge_family().err()} else {None};
        let axis=copy_state.or_else(||raw.message.clone()).unwrap_or(axis);
        let h=&raw.histogram;
        let hist_run=h.accumulating;
        let hist_axis=h.axis;
        let hist_size=h.height_fraction();
        let hist_details=h.show_stats;
        let fitted=h.original_window.is_some();
        let gate=h.gate.is_some();
        let report=if tool==Tool::Histogram && h.show_stats && h.result.hits>0 {
            let d=&h.result;
            [format!("Min {}    Max {}    Span {}",h.axis.format(d.min),h.axis.format(d.max),h.axis.format(d.max-d.min)),
             format!("Mean {}    σ {}",h.axis.format(d.mean),h.axis.format(d.deviation())),
             format!("{} {}    Mode bin {}",if d.exact_median.is_some() {"Median"} else {"Median bin"},h.axis.format(d.exact_median.unwrap_or_else(||h.center(d.median_index()).unwrap())),h.axis.format(h.center(d.mode_index() as f64).unwrap()))]
        } else { ["No hits".into(),String::new(),String::new()] };
        let direct=s.capture.as_ref().is_some_and(Capture::direct);
        let loading=raw.download.is_some();
        self.sync_event_controls(cx,tool==Tool::Search);
        self.panel.widget(cx,ids!(raw_deep)).set_visible(cx,direct);
        self.panel.button(cx,ids!(raw_deep)).set_enabled(cx,!loading);
        self.panel.widget(cx, ids!(raw_workspace)).set_visible(cx, source.is_some());
        if source.is_some() {
            for (key,enabled) in [(ids!(raw_in),has_record),(ids!(raw_fit),has_record),(ids!(raw_out),has_record),
                (ids!(raw_mask),has_record),(ids!(raw_zone),has_record),(ids!(raw_store),has_record),
                (ids!(raw_ref_show),stored),(ids!(raw_ref_clear),stored),(ids!(raw_start),has_rule),(ids!(raw_failure),has_failures)] {
                self.panel.button(cx,key).set_enabled(cx,enabled);
            }
            for (key,tab,controls) in [(ids!(raw_zoom_tab),Tool::Zoom,ids!(raw_zoom_controls)),
                (ids!(raw_test_tab),Tool::Test,ids!(raw_test_controls)),(ids!(raw_ref_tab),Tool::Reference,ids!(raw_ref_controls)),(ids!(raw_hist_tab),Tool::Histogram,ids!(raw_hist_controls))] {
                highlight_button(cx,&self.panel,key,tab == tool || tab==Tool::Zoom && tool==Tool::Search);
                self.panel.widget(cx,controls).set_visible(cx,tab == tool);
            }
            if self.shown_ref_label.as_ref().is_none_or(|(i,name)|*i!=slot || *name!=a.label) {
                self.panel.text_input(cx,ids!(raw_label)).set_text(cx,&a.label);
                self.shown_ref_label=Some((slot,a.label.clone()));
            }
            self.panel.widget(cx,ids!(raw_ref_slots)).set_visible(cx,!edit_ref);
            self.panel.widget(cx,ids!(raw_ref_edit)).set_text(cx,if edit_ref {"Done editing"} else {"Position & label"});
            self.panel.widget(cx,ids!(raw_difference)).set_visible(cx,!edit_ref);
            self.panel.button(cx,ids!(raw_recall)).set_enabled(cx,stored);
            self.panel.widget(cx,ids!(raw_ref_editor)).set_visible(cx,edit_ref);
            self.panel.button(cx,ids!(raw_ref_edit)).set_enabled(cx,stored);
            self.panel.button(cx,ids!(raw_difference)).set_enabled(cx,stored && has_record);
            self.panel.widget(cx,ids!(raw_difference)).set_text(cx,if diff {"Show waveform"} else {"Subtract reference"});
            self.panel.widget(cx,ids!(raw_gain)).set_text(cx,&format!("Gain   {}×",a.gain));
            self.panel.widget(cx,ids!(raw_color)).set_text(cx,crate::reference::COLORS[a.color].0);
            if tool==Tool::Histogram {
                self.panel.widget(cx,ids!(hist_fit)).set_text(cx,if fitted {"Restore axes"} else {"Fit gate"});
                self.panel.button(cx,ids!(hist_fit)).set_enabled(cx,gate);
                self.panel.button(cx,ids!(hist_signal)).set_enabled(cx,gate);
                self.panel.widget(cx,ids!(hist_axis)).set_text(cx,match hist_axis {crate::histogram::Axis::Voltage=>"Voltage   ›",crate::histogram::Axis::Time=>"Time   ›"});
                self.panel.widget(cx,ids!(hist_size)).set_text(cx,&format!("Size   {:.0}%",hist_size*100.));
                self.panel.widget(cx,ids!(hist_run)).set_text(cx,if hist_run {"Pause"} else {"Accumulate"});
                self.panel.widget(cx,ids!(hist_gate_controls)).set_visible(cx,!hist_details);
                self.panel.widget(cx,ids!(hist_stats)).set_text(cx,if hist_details {"Edit gate"} else {"Statistics"});
                self.panel.widget(cx,ids!(hist_details)).set_visible(cx,hist_details);
                for (key,text) in [ids!(hist_extrema),ids!(hist_mean),ids!(hist_bins)].into_iter().zip(&report) {
                    self.panel.label(cx,key).set_text(cx,text);
                }
            }
            self.panel.widget(cx,ids!(raw_tolerance)).set_visible(cx,mask.is_some());
            if let Some((x,y)) = mask {
                self.panel.widget(cx,ids!(raw_x_tol)).set_text(cx,&format!("X   ±{x} samples   ›"));
                self.panel.widget(cx,ids!(raw_y_tol)).set_text(cx,&format!("Y   ±{}   ›",volts(y,3)));
            }
            self.panel.widget(cx,ids!(raw_start)).set_text(cx,if running {"Stop test"} else {"Start test"});
            self.panel.widget(cx,ids!(raw_failure)).set_text(cx,&failure);
            self.panel.widget(cx,ids!(raw_slot)).set_text(cx,&format!("R{}   ›",slot+1));
            self.panel.widget(cx,ids!(raw_ref_show)).set_text(cx,if show_ref {"Hide"} else {"Show"});
            self.panel.widget(cx, ids!(raw_title)).set_text(cx, &title);
            self.panel.widget(cx, ids!(raw_axis)).set_text(cx, &axis);
            self.panel.widget(cx, ids!(raw_plot)).redraw(cx);
        }
    }

    pub(super) fn handle_raw_controls(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        if self.panel.button(cx,ids!(raw_open)).clicked(actions) {
            let ch = self.settings_channel.unwrap_or_else(|| cx.get_global::<Instrument>().selected_channel());
            cx.get_global::<Instrument>().inspect_raw(ch);
            return true;
        }
        let Some(ch) = cx.get_global::<Instrument>().raw.source else { return false; };
        if !cx.get_global::<Instrument>().focus { return false; }
        let panel = &self.panel;
        let clicked = |cx: &mut Cx, id: &[LiveId]| panel.button(cx,id).clicked(actions);
        if clicked(cx,ids!(raw_close)) {
            cx.get_global::<Instrument>().close_raw();
            self.raw_drag = None;
            self.zone_contact = None;
            return true;
        }
        if clicked(cx,ids!(raw_deep)) { cx.get_global::<Instrument>().freeze_full(); }
        if clicked(cx,ids!(raw_latest)) {
            let s=cx.get_global::<Instrument>();
            s.raw.freeze(ch,s.channel_frames()[ch.index()].as_deref(),s.capture.as_ref().and_then(Capture::session_started));
            s.dirty=true;
        }
        for (id, factor) in [(ids!(raw_in),2.), (ids!(raw_out),0.5), (ids!(raw_fit),f64::MIN_POSITIVE)] {
            if clicked(cx,id) { cx.get_global::<Instrument>().raw_window(factor,None); }
        }
        let s = cx.get_global::<Instrument>();
        let mut tool = s.raw.tool;
        for (key,tab) in [(ids!(raw_find),Tool::Search),(ids!(raw_zoom_tab),Tool::Zoom),(ids!(raw_test_tab),Tool::Test),(ids!(raw_ref_tab),Tool::Reference),(ids!(raw_hist_tab),Tool::Histogram)] {
            if clicked(cx,key) { tool=tab; }
        }
        let s = cx.get_global::<Instrument>();
        if tool != s.raw.tool { s.raw.switch_tool(tool); self.zone_contact=None; s.dirty=true; }
        if tool==Tool::Search {crate::event_controls::handle(cx,&self.panel,actions);}
        if clicked(cx,ids!(hist_fit)) {
            let s=cx.get_global::<Instrument>();
            s.dirty|=s.raw.fit_histogram(s.raw.histogram.original_window.is_none());
        }
        if clicked(cx,ids!(hist_signal)) {
            let s=cx.get_global::<Instrument>();s.dirty|=s.raw.gate_to_signal();
        }
        if clicked(cx,ids!(hist_view)) {
            let s=cx.get_global::<Instrument>();s.dirty |= s.raw.histogram_view();
        }
        if clicked(cx,ids!(hist_axis)) {
            use crate::histogram::Axis;
            let s=cx.get_global::<Instrument>();
            let h=&s.raw.histogram;
            if let Some(g)=h.gate {s.dirty |= s.raw.histogram_gate(g,if h.axis==Axis::Voltage {Axis::Time} else {Axis::Voltage});}
        }
        if clicked(cx,ids!(hist_zero)) {let s=cx.get_global::<Instrument>();s.raw.histogram.zero();s.dirty=true;}
        if clicked(cx,ids!(hist_draw)) {let s=cx.get_global::<Instrument>();s.raw.histogram.drawing=s.raw.record.is_some();s.dirty=true;}
        if clicked(cx,ids!(hist_size)) {let s=cx.get_global::<Instrument>();s.raw.histogram.extent=(s.raw.histogram.extent+1)%4;s.dirty=true;}
        if clicked(cx,ids!(hist_stats)) {let s=cx.get_global::<Instrument>();s.raw.histogram.show_stats=!s.raw.histogram.show_stats;s.dirty=true;}
        if clicked(cx,ids!(hist_run)) {
            let s=cx.get_global::<Instrument>();let h=&mut s.raw.histogram;
            if h.accumulating {h.accumulating=false;} else {h.start(s.capture.as_ref().and_then(Capture::session_started));}
            s.dirty=true;
        }
        if clicked(cx,ids!(raw_start)) {
            let s = cx.get_global::<Instrument>();
            s.raw_test_running(!s.raw.test.running);
        }
        if clicked(cx,ids!(raw_mask)) {
            let s = cx.get_global::<Instrument>();
            if let Some(r) = &s.raw.record { s.raw.set_mask(0,r.scale*0.25); s.dirty=true; }
        }
        let x_change=clicked(cx,ids!(raw_x_tol));
        let y_change=clicked(cx,ids!(raw_y_tol));
        if x_change || y_change {
            let s = cx.get_global::<Instrument>();
            if let Some(Rule::Mask{base,x,y,..})=&s.raw.test.rule {
                let x = if x_change { [0,1,2,4,8,16,32].into_iter().find(|i| i>x).unwrap_or(0) } else { *x };
                let y = if y_change { [0.125,0.25,0.5,1.,2.].into_iter().map(|v|v*base.scale).find(|v|v>y).unwrap_or(0.125*base.scale) } else { *y };
                if let Some(rule)=Rule::mask(base.clone(),x,y) { s.raw.test.configure(rule); s.raw.hit=None; s.dirty=true; }
            }
        }
        if clicked(cx,ids!(raw_zone)) {
            let s=cx.get_global::<Instrument>(); s.raw.drawing_zone=s.raw.record.is_some(); s.dirty=true;
        }
        if clicked(cx,ids!(raw_failure)) {
            let s=cx.get_global::<Instrument>();
            let n=s.raw.test.failures.len();
            let age=s.raw.test.viewing.filter(|i|*i>0).map_or(0,|i|n-i);
            s.dirty |= s.raw.failure(age);
        }
        if clicked(cx,ids!(raw_reset)) {
            let s=cx.get_global::<Instrument>(); s.raw.test.reset_counts(); s.raw.hit=None; s.dirty=true;
        }
        if clicked(cx,ids!(raw_difference)) {
            let s=cx.get_global::<Instrument>(); s.raw.difference(s.raw.delta.is_none()); s.dirty=true;
        }
        if clicked(cx,ids!(raw_ref_edit)) {
            let s=cx.get_global::<Instrument>(); s.raw.edit_reference=!s.raw.edit_reference; s.dirty=true;
            let label=s.raw.refs.appearance[s.raw.refs.selected].label.clone();
            self.panel.text_input(cx,ids!(raw_label)).set_text(cx,&label);
        }
        let change_gain=clicked(cx,ids!(raw_gain));
        let up=clicked(cx,ids!(raw_shift_up));
        let down=clicked(cx,ids!(raw_shift_down));
        let restore=clicked(cx,ids!(raw_restore));
        if change_gain || up || down || restore {
            let s=cx.get_global::<Instrument>(); let slot=s.raw.refs.selected;
            if let Some(r)=&s.raw.record {
                let a=&s.raw.refs.appearance[slot];
                let gain=if change_gain { [0.25,0.5,1.,2.,4.].into_iter().find(|v|*v>a.gain).unwrap_or(0.25) } else {a.gain};
                let offset=a.offset + f64::from(i32::from(up)-i32::from(down))*r.scale*0.25;
                let (gain,offset)=if restore {(1.,0.)} else {(gain,offset)};
                s.dirty |= s.raw.reference_position(gain,offset);
            }
        }
        if clicked(cx,ids!(raw_color)) {
            let s=cx.get_global::<Instrument>(); let a=&mut s.raw.refs.appearance[s.raw.refs.selected];
            a.color=(a.color+1)%crate::reference::COLORS.len(); s.dirty=true;
        }
        let name=self.panel.text_input(cx,ids!(raw_label));
        if clicked(cx,ids!(raw_apply_label)) || name.returned(actions).is_some() {
            let label=name.text();
            let s=cx.get_global::<Instrument>();
            if !s.raw.reference_label(&label) { s.raw.message=Some("Use up to 20 printable characters".into()); }
            else {s.raw.message=None;}
            s.dirty=true;
        }
        for (key,action) in [(ids!(raw_slot),"select"),(ids!(raw_store),"store"),(ids!(raw_ref_clear),"clear"),(ids!(raw_recall),"recall"),(ids!(raw_ref_show),"toggle")] {
            if clicked(cx,key) {
                let s=cx.get_global::<Instrument>();
                let i=s.raw.refs.selected;
                let slot=if action=="select" {(i+1)%10} else {i};
                let action=if action=="toggle" {if s.raw.refs.visible {"hide"} else {"show"}} else {action};
                s.raw.reference(slot,action); s.dirty=true;
                let name=s.raw.refs.appearance[slot].label.clone();
                self.panel.text_input(cx,ids!(raw_label)).set_text(cx,&name);
            }
        }
        let stage = self.panel.view(cx,ids!(raw_stage));
        let rect = stage.area().rect(cx);
        let fraction = |x:f64| (x-rect.pos.x)/rect.size.x;
        let plot_height=rect.size.y-crate::plot::OVERVIEW_HEIGHT-4.;
        let drawing_hist=cx.get_global::<Instrument>().raw.histogram.drawing;
        if drawing_hist || cx.get_global::<Instrument>().raw.drawing_zone {
            if let Some(d)=stage.finger_down(actions).filter(|d|d.is_primary_hit() && d.abs.y<rect.pos.y+plot_height) {
                self.zone_contact=Some((d.digit_id,d.abs));
            }
            if let Some((digit,a))=self.zone_contact {
                if let Some(u)=stage.finger_up(actions).filter(|u|u.digit_id==digit) {
                    self.zone_contact=None;
                    let s=cx.get_global::<Instrument>();
                    if !u.cancelled && (u.abs.x-a.x).abs()>=6. && (u.abs.y-a.y).abs()>=6. {
                        if let Some(r)=&s.raw.record {
                            let w=s.raw.window;
                            let time=|x:f64| r.time(w.first+(fraction(x).clamp(0.,1.)*w.span() as f64).round() as usize);
                            let (scale,offset)=if drawing_hist {s.raw.histogram.display_axis(r)} else {(r.scale,r.offset)};
                            let voltage=|y:f64| ((0.5-((y-rect.pos.y)/plot_height).clamp(0.,1.))*8.)*scale-offset;
                            if let Some(z)=Zone::new(time(a.x),time(u.abs.x),voltage(a.y),voltage(u.abs.y)) {
                                if drawing_hist {s.dirty |= s.raw.histogram_gate(z,s.raw.histogram.axis);}
                                else {s.dirty |= s.raw.set_zone(z);}
                            }
                        }
                    }
                }
            }
            return true;
        }
        if let Some(d) = stage.finger_down(actions).filter(|d| self.raw_drag.is_none() && d.is_primary_hit() && rect.contains(d.abs)) {
            let s = cx.get_global::<Instrument>();
            if let Some(r) = &s.raw.record {
                let n = (r.data.samples.len()-1) as f64;
                let w = s.raw.window;
                let original_center = w.center()/n;
                let overview = d.abs.y >= rect.pos.y + rect.size.y - crate::plot::OVERVIEW_HEIGHT;
                let x = fraction(d.abs.x);
                let half_handle = (w.span() as f64/n * rect.size.x).max(44.)*0.5;
                let jump = overview && (original_center-x).abs()*rect.size.x > half_handle;
                let pan = Pan {
                    digit: d.digit_id, data: r.data.clone(), original: w, start_x: d.abs.x,
                    center: if jump { x } else { original_center },
                    rate: if overview {1.} else {-((w.span() as f64)/n)} / rect.size.x,
                };
                pan.apply(s,d.abs.x,false);
                self.raw_drag=Some(pan);
            }
        }
        if let Some(pan) = &self.raw_drag {
            if let Some(m) = stage.finger_move(actions).filter(|m| m.digit_id==pan.digit) {
                pan.apply(cx.get_global::<Instrument>(),m.abs.x,false);
            }
            if let Some(u) = stage.finger_up(actions).filter(|u| u.digit_id==pan.digit) {
                pan.apply(cx.get_global::<Instrument>(),u.abs.x,u.cancelled);
                self.raw_drag = None;
            }
        }
        true
    }
}
