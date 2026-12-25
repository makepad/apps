use super::*;
use crate::histogram::Axis;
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

const TOOLS: [(LiveId, Tool); 5] = [
    (id!(raw_find), Tool::Search),
    (id!(raw_zoom_tab), Tool::Zoom),
    (id!(raw_test_tab), Tool::Test),
    (id!(raw_ref_tab), Tool::Reference),
    (id!(raw_hist_tab), Tool::Histogram),
];

impl App {
    pub(super) fn cancel_raw_contact(&mut self, cx: &mut Cx) {
        if let Some(pan)=self.raw_drag.take() { pan.apply(inst(cx),pan.start_x,true); }
        self.zone_contact=None;
    }
    pub(super) fn sync_raw_controls(&mut self, cx: &mut Cx) {
        let s = inst(cx);
        let Some(ch) = s.raw.source else {
            self.panel.ui(cx).show(id!(raw_workspace), false);
            return;
        };
        let (title, axis) = match &s.raw.record {
            Some(r) => {
                let w = s.raw.window;
                (format!("CH{}   {} #{}", ch.number(),if r.deep {"Full RAW"} else {"RAW page"},r.id),
                 format!("{} … {}   ·   {} / {} samples",
                    seconds(r.time(w.first), 5), seconds(r.time(w.last), 5), w.span()+1, r.data.samples.len()))
            }
            None => (format!("CH{}   RAW unavailable", ch.number()), "Freeze latest after a RAW page arrives".into()),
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
            Tool::Reference if diff => format!("CH{} − {ref_name}   ·   original calibrated volts",ch.number()),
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
        let ui = &mut self.panel.ui(cx);
        ui.show(id!(raw_workspace), true)
            .show(id!(raw_deep), direct)
            .enable(id!(raw_deep), !loading)
            .choose(&TOOLS[1..], Some(if tool==Tool::Search {Tool::Zoom} else {tool}))
            .show(id!(raw_zoom_controls), tool==Tool::Zoom)
            .show(id!(raw_test_controls), tool==Tool::Test)
            .show(id!(raw_ref_controls), tool==Tool::Reference)
            .show(id!(raw_hist_controls), tool==Tool::Histogram);
        for id in [id!(raw_in),id!(raw_fit),id!(raw_out),id!(raw_mask),id!(raw_zone),id!(raw_store)] {
            ui.enable(id, has_record);
        }
        for id in [id!(raw_ref_show),id!(raw_ref_clear),id!(raw_recall),id!(raw_ref_edit)] {
            ui.enable(id, stored);
        }
        if self.shown_ref_label.as_ref().is_none_or(|(i,name)|*i!=slot || *name!=a.label) {
            ui.text(id!(raw_label), &a.label);
            self.shown_ref_label=Some((slot,a.label.clone()));
        }
        ui.enable(id!(raw_start), has_rule)
            .text(id!(raw_start), if running {"Stop test"} else {"Start test"})
            .enable(id!(raw_failure), has_failures)
            .text(id!(raw_failure), failure)
            .show(id!(raw_ref_slots), !edit_ref)
            .show(id!(raw_ref_editor), edit_ref)
            .text(id!(raw_ref_edit), if edit_ref {"Done editing"} else {"Position & label"})
            .show(id!(raw_difference), !edit_ref)
            .enable(id!(raw_difference), stored && has_record)
            .text(id!(raw_difference), if diff {"Show waveform"} else {"Subtract reference"})
            .text(id!(raw_gain), format_args!("Gain   {}×",a.gain))
            .text(id!(raw_color), crate::reference::COLORS[a.color].0)
            .text(id!(raw_slot), format_args!("R{}   ›",slot+1))
            .text(id!(raw_ref_show), if show_ref {"Hide"} else {"Show"})
            .text_or_hide(id!(raw_x_tol), mask.map(|(x,_)| format!("X   ±{x} samples   ›")))
            .text_or_hide(id!(raw_y_tol), mask.map(|(_,y)| format!("Y   ±{}   ›",volts(y,3))))
            .show(id!(raw_tolerance), mask.is_some())
            .text(id!(raw_title), title)
            .text(id!(raw_axis), axis);
        if tool==Tool::Histogram {
            ui.enable(id!(hist_fit), gate)
                .text(id!(hist_fit), if fitted {"Restore axes"} else {"Fit gate"})
                .enable(id!(hist_signal), gate)
                .text(id!(hist_axis), match hist_axis {Axis::Voltage=>"Voltage   ›",Axis::Time=>"Time   ›"})
                .text(id!(hist_size), format_args!("Size   {:.0}%",hist_size*100.))
                .text(id!(hist_run), if hist_run {"Pause"} else {"Accumulate"})
                .show(id!(hist_gate_controls), !hist_details)
                .text(id!(hist_stats), if hist_details {"Edit gate"} else {"Statistics"})
                .show(id!(hist_details), hist_details);
            for (id,text) in [id!(hist_extrema),id!(hist_mean),id!(hist_bins)].into_iter().zip(report) {
                ui.text(id, text);
            }
        }
        ui.at(id!(raw_plot)).redraw(ui.cx);
    }

    pub(super) fn handle_raw_controls(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        let clicks = self.panel.clicks(cx, actions);
        if clicks.as_slice().contains(&id!(raw_open)) {
            let ch = self.settings_channel.unwrap_or_else(|| inst(cx).selected_channel());
            inst(cx).inspect_raw(ch);
            return true;
        }
        let Some(ch) = inst(cx).raw.source.filter(|_| inst(cx).focus) else { return false; };
        if clicks.as_slice().contains(&id!(raw_close)) {
            inst(cx).close_raw();
            self.raw_drag = None;
            self.zone_contact = None;
            // Back to the page that opened it.
            self.select_settings_page(cx, Page::Channel(ch));
            inst(cx).set_focus(false);
            return true;
        }
        for id in clicks { self.raw_click(cx, id, ch); }
        if inst(cx).raw.tool==Tool::Search {crate::event_controls::handle(cx,&self.panel,actions);}
        if self.panel.text_input(cx,ids!(raw_label)).returned(actions).is_some() { self.raw_click(cx, id!(raw_apply_label), ch); }
        let stage = self.panel.view(cx,ids!(raw_stage));
        let rect = stage.area().rect(cx);
        let fraction = |x:f64| (x-rect.pos.x)/rect.size.x;
        let plot_height=rect.size.y-crate::plot::OVERVIEW_HEIGHT-4.;
        let drawing_hist=inst(cx).raw.histogram.drawing;
        if drawing_hist || inst(cx).raw.drawing_zone {
            if let Some(d)=stage.finger_down(actions).filter(|d|d.is_primary_hit() && d.abs.y<rect.pos.y+plot_height) {
                self.zone_contact=Some((d.digit_id,d.abs));
            }
            if let Some((digit,a))=self.zone_contact {
                if let Some(u)=stage.finger_up(actions).filter(|u|u.digit_id==digit) {
                    self.zone_contact=None;
                    let s=inst(cx);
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
            let s = inst(cx);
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
                pan.apply(inst(cx),m.abs.x,false);
            }
            if let Some(u) = stage.finger_up(actions).filter(|u| u.digit_id==pan.digit) {
                pan.apply(inst(cx),u.abs.x,u.cancelled);
                self.raw_drag = None;
            }
        }
        true
    }

    fn raw_click(&mut self, cx: &mut Cx, id: LiveId, ch: Channel) {
        let label = self.panel.text_input(cx,ids!(raw_label));
        let s = inst(cx);
        let session = s.capture.as_ref().and_then(Capture::session_started);
        let slot = s.raw.refs.selected;
        let raw = &mut s.raw;
        let h = &mut raw.histogram;
        s.dirty |= match id {
            id!(raw_deep) => s.freeze_full(),
            id!(raw_latest) => { let frames=s.acquired_frames(); s.raw.freeze(ch,frames[ch.index()].as_deref(),session); true }
            id!(raw_in) => s.raw_window(2.,None),
            id!(raw_out) => s.raw_window(0.5,None),
            id!(raw_fit) => s.raw_window(f64::MIN_POSITIVE,None),
            id!(raw_start) => s.raw_test_running(!s.raw.test.running),
            id!(hist_fit) => { let on=h.original_window.is_none(); raw.fit_histogram(on) }
            id!(hist_signal) => raw.gate_to_signal(),
            id!(hist_view) => raw.histogram_view(),
            id!(hist_axis) => {
                let axis=cycle(&[Axis::Voltage,Axis::Time],h.axis);
                h.gate.is_some_and(|g| raw.histogram_gate(g,axis))
            }
            id!(hist_zero) => { h.zero(); true }
            id!(hist_draw) => { h.drawing=raw.record.is_some(); true }
            id!(hist_size) => { h.extent=(h.extent+1)%4; true }
            id!(hist_stats) => { h.show_stats=!h.show_stats; true }
            id!(hist_run) => { if h.accumulating {h.accumulating=false;} else {h.start(session);} true }
            id!(raw_mask) => {
                let Some(r) = &raw.record else { return };
                raw.set_mask(0,r.scale*0.25);
                true
            }
            id!(raw_x_tol) | id!(raw_y_tol) => {
                let Some(Rule::Mask{base,x,y,..})=&raw.test.rule else { return };
                let (x,y) = if id==id!(raw_x_tol) { ([0,1,2,4,8,16,32].into_iter().find(|i| i>x).unwrap_or(0),*y) }
                    else { (*x,[0.125,0.25,0.5,1.,2.].into_iter().map(|v|v*base.scale).find(|v|v>y).unwrap_or(0.125*base.scale)) };
                let Some(rule)=Rule::mask(base.clone(),x,y) else { return };
                raw.test.configure(rule);
                raw.hit=None;
                true
            }
            id!(raw_zone) => { raw.drawing_zone=raw.record.is_some(); true }
            id!(raw_failure) => {
                let n=raw.test.failures.len();
                raw.failure(raw.test.viewing.filter(|i|*i>0).map_or(0,|i|n-i))
            }
            id!(raw_reset) => { raw.test.reset_counts(); raw.hit=None; true }
            id!(raw_difference) => { raw.difference(raw.delta.is_none()); true }
            id!(raw_gain) | id!(raw_shift_up) | id!(raw_shift_down) | id!(raw_restore) => {
                let Some(r)=&raw.record else { return };
                let (a,step)=(&raw.refs.appearance[slot],r.scale*0.25);
                let (gain,offset)=match id {
                    id!(raw_gain) => ([0.25,0.5,1.,2.,4.].into_iter().find(|v|*v>a.gain).unwrap_or(0.25),a.offset),
                    id!(raw_shift_up) => (a.gain,a.offset+step),
                    id!(raw_shift_down) => (a.gain,a.offset-step),
                    _ => (1.,0.),
                };
                raw.reference_position(gain,offset)
            }
            id!(raw_color) => { let a=&mut raw.refs.appearance[slot]; a.color=(a.color+1)%crate::reference::COLORS.len(); true }
            id!(raw_apply_label) => {
                raw.message=(!raw.reference_label(&label.text())).then(|| "Use up to 20 printable characters".into());
                true
            }
            id!(raw_ref_edit) | id!(raw_slot) | id!(raw_store) | id!(raw_ref_clear) | id!(raw_recall) | id!(raw_ref_show) => {
                match id {
                    id!(raw_ref_edit) => raw.edit_reference=!raw.edit_reference,
                    id!(raw_slot) => _ = raw.reference((slot+1)%10,"select"),
                    id!(raw_store) => _ = raw.reference(slot,"store"),
                    id!(raw_ref_clear) => _ = raw.reference(slot,"clear"),
                    id!(raw_recall) => _ = raw.reference(slot,"recall"),
                    _ => _ = raw.reference(slot,if raw.refs.visible {"hide"} else {"show"}),
                }
                s.dirty=true;
                let name=raw.refs.appearance[raw.refs.selected].label.clone();
                return label.set_text(cx,&name);
            }
            _ => {
                let Some(tool)=choice_of(&TOOLS,id).filter(|tool| *tool!=raw.tool) else { return };
                raw.switch_tool(tool);
                self.zone_contact=None;
                true
            }
        };
    }
}
