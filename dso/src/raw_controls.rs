use super::{panel_state::Text, *};
use crate::{histogram::{self, Histogram}, raw_record::{Inspector, Tool}, raw_test::{Rule, Zone}};
use makepad_widgets::makepad_script::*;

/// `mod.dso.state.raw`: the frozen record and what is done with it.
#[derive(ScriptState)]
pub struct RawState {
    open: bool,
    title: Text<Option<(u8, Option<(bool, u64)>)>>,
    /// Says what the tool found, or what went wrong.
    line: Arc<str>,
    /// "zoom", "test", "reference", "histogram" or "search".
    tool: &'static str,
    recorded: bool,
    /// The whole acquisition memory can be read.
    direct: bool,
    loading: bool,
    ruled: bool,
    running: bool,
    failures: Text<(Option<usize>, usize)>,
    failed: bool,
    x_tolerance: Option<usize>,
    y_tolerance: Option<Text<f64>>,
    slot: usize,
    stored: bool,
    overlay: bool,
    editing: bool,
    difference: bool,
    gain: f64,
    color: &'static str,
    label: Arc<str>,
    axis: &'static str,
    size: Text<f64>,
    counting: bool,
    gated: bool,
    fitted: bool,
    /// The histogram's numbers take the place of its gate.
    details: bool,
    extrema: Arc<str>,
    mean: Arc<str>,
    bins: Arc<str>,
}

/// `mod.dso.send.raw`.
#[derive(Script, ScriptHook, Clone, Debug, PartialEq)]
pub enum RawCmd {
    #[pick] Open,
    Close,
    Full,
    Latest,
    // Magnifies the record by a factor; 0 shows all of it.
    #[live(2.0)] Zoom(f64),
    // A name of `RawState::tool`.
    #[live(Default::default())] Tool(String),
    Mask,
    Zone,
    Test,
    ToleranceX,
    ToleranceY,
    Failure,
    ResetCounts,
    Slot,
    Store,
    Recall,
    Overlay,
    ClearReference,
    EditReference,
    Difference,
    Gain,
    #[live(false)] Shift(bool),
    Restore,
    Color,
    #[live(Default::default())] TypeLabel(String),
    SetLabel,
    Axis,
    DrawGate,
    GateToView,
    GateToSignal,
    FitGate,
    Count,
    ZeroCounts,
    Size,
    Details,
}

const TOOLS: [(Tool, &str); 5] = [(Tool::Zoom, "zoom"), (Tool::Test, "test"), (Tool::Reference, "reference"), (Tool::Histogram, "histogram"), (Tool::Search, "search")];

fn test_line(raw: &Inspector) -> String {
    if raw.drawing_zone { return "Drag diagonally across the waveform to set an exclusion zone".into(); }
    let test = &raw.test;
    let rule = match test.rule { Some(Rule::Mask {..}) => "Mask", Some(Rule::Exclude {..}) => "Exclusion zone", None => "No rule" };
    format!("{rule}   ·   {} tested   {} passed   {} failed   {} skipped", test.passed + test.failed, test.passed, test.failed, test.skipped)
}

fn histogram_line(h: &Histogram) -> String {
    if h.drawing { return "Drag diagonally to gate sample times and voltages".into(); }
    let unit = if h.result.records == 1 { "record" } else { "records" };
    let width = h.width().map_or_else(|| "—".into(), |w| h.axis.format(w));
    format!("{} hits   ·   {} {unit}   ·   peak bin {}   ·   width {width}", h.result.hits, h.result.records, h.result.peak())
}

fn histogram_details(h: &Histogram) -> [String; 3] {
    let d = &h.result;
    if d.hits == 0 { return ["No hits".into(), String::new(), String::new()]; }
    let text = |v: f64| h.axis.format(v);
    let median = d.exact_median.unwrap_or_else(|| h.center(d.median_index()).unwrap());
    [format!("Min {}    Max {}    Span {}", text(d.min), text(d.max), text(d.max - d.min)),
        format!("Mean {}    σ {}", text(d.mean), text(d.deviation())),
        format!("{} {}    Mode bin {}", if d.exact_median.is_some() { "Median" } else { "Median bin" }, text(median), text(h.center(d.mode_index() as f64).unwrap()))]
}

/// The mask after one tolerance has taken its next value, the smallest after the largest.
fn next_tolerance(rule: &Rule, across: bool) -> Option<Rule> {
    let Rule::Mask { base, x, y, .. } = rule else { return None };
    let (mut samples, mut level) = (*x, *y);
    if across {
        samples = [1, 2, 4, 8, 16, 32].into_iter().find(|v| *v > samples).unwrap_or(0);
    } else {
        level = [0.125, 0.25, 0.5, 1., 2.].map(|v| v * base.scale).into_iter().find(|v| *v > level).unwrap_or(0.125 * base.scale);
    }
    Rule::mask(base.clone(), samples, level)
}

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
    fn raw_line(&self, s: &Instrument) -> String {
        let raw = &s.raw;
        if raw.tool == Tool::Search && raw.search.editing {
            if let Err(reason) = s.require_edge_family() { return reason.to_string(); }
        }
        if let Some(message) = &raw.message { return message.clone(); }
        let slot = raw.refs.selected;
        let reference = || raw.refs.slots[slot].as_ref().map_or_else(|| format!("R{}   empty", slot + 1), |r| format!("R{}   CH{} #{}", slot + 1, r.channel.number(), r.id));
        match raw.tool {
            Tool::Search => crate::event_controls::caption(&raw.search),
            Tool::Histogram => histogram_line(&raw.histogram),
            Tool::Test => test_line(raw),
            Tool::Reference => {
                let a = &raw.refs.appearance[slot];
                if let (Some(_), Some(source)) = (&raw.delta, raw.source) { format!("CH{} − {}   ·   original calibrated volts", source.number(), reference()) }
                else if raw.refs.slots[slot].is_some() && raw.refs.visible {
                    format!("{}   {}   ·   {}×   {}   {}", reference(), a.label, a.gain, volts(a.offset, 3), crate::reference::COLORS[a.color].0)
                } else { format!("{}   ·   Overlay off", reference()) }
            }
            Tool::Zoom => raw.record.as_ref().map_or_else(|| "Freeze latest after a RAW page arrives".into(), |r| {
                let w = raw.window;
                format!("{} … {}   ·   {} / {} samples", seconds(r.time(w.first), 5), seconds(r.time(w.last), 5), w.span() + 1, r.data.samples.len())
            }),
        }
    }

    pub(super) fn raw_state(&self, s: &Instrument) -> RawState {
        let raw = &s.raw;
        let (test, h, slot) = (&raw.test, &raw.histogram, raw.refs.selected);
        let stored = raw.refs.slots[slot].is_some();
        let a = &raw.refs.appearance[slot];
        let mask = match &test.rule { Some(Rule::Mask { x, y, .. }) => Some((*x, *y)), _ => None };
        let [extrema, mean, bins] = if h.show_stats { histogram_details(h).map(Into::into) } else { std::array::from_fn(|_| "".into()) };
        RawState {
            open: raw.source.is_some(),
            title: Text(raw.source.map(|ch| (ch.number(), raw.record.as_ref().map(|r| (r.deep, r.id)))), |title| match title {
                Some((ch, Some((deep, id)))) => format!("CH{ch}   {} #{id}", if deep { "Full RAW" } else { "RAW page" }),
                Some((ch, None)) => format!("CH{ch}   RAW unavailable"),
                None => String::new(),
            }),
            line: if raw.source.is_some() { self.raw_line(s).into() } else { "".into() },
            tool: TOOLS.iter().find(|(tool, _)| *tool == raw.tool).map_or("", |(_, name)| name),
            recorded: raw.record.is_some(),
            direct: s.capture.as_ref().is_some_and(Capture::direct),
            loading: raw.download.is_some(),
            ruled: test.rule.is_some(),
            running: test.running,
            failures: Text((test.viewing, test.failures.len()), |(viewing, count)| match viewing {
                Some(i) => format!("Failure {} of {count}   ‹", i + 1),
                None => format!("Review failures  ({count})"),
            }),
            failed: !test.failures.is_empty(),
            x_tolerance: mask.map(|(x, _)| x),
            y_tolerance: mask.map(|(_, y)| Text(y, |y| volts(y, 3))),
            slot: slot + 1,
            stored,
            overlay: stored && raw.refs.visible,
            editing: raw.edit_reference && stored,
            difference: raw.delta.is_some(),
            gain: a.gain,
            color: crate::reference::COLORS[a.color].0,
            label: match &self.typed_label { Some((typed_for, text)) if *typed_for == slot => text.clone(), _ => a.label.as_str().into() },
            axis: h.axis.name(),
            size: Text(h.height_fraction(), |size| format!("Size   {:.0}%", size * 100.)),
            counting: h.accumulating,
            gated: h.gate.is_some(),
            fitted: h.original_window.is_some(),
            details: h.show_stats,
            extrema, mean, bins,
        }
    }

    pub(super) fn raw_command(&mut self, cx: &mut Cx, cmd: &RawCmd) {
        let s = cx.get_global::<Instrument>();
        if *cmd == RawCmd::Open { return s.inspect_raw(self.settings_channel.unwrap_or_else(|| s.selected_channel())); }
        let Some(source) = s.raw.source.filter(|_| s.focus) else { return };
        s.dirty = true;
        let session = s.capture.as_ref().and_then(Capture::session_started);
        let slot = s.raw.refs.selected;
        if matches!(cmd, RawCmd::Slot | RawCmd::Store | RawCmd::Recall | RawCmd::Overlay | RawCmd::ClearReference | RawCmd::EditReference) { self.typed_label = None; }
        match *cmd {
            RawCmd::Open => {}
            RawCmd::Close => {
                s.close_raw();
                (self.raw_drag, self.zone_contact, self.typed_label) = (None, None, None);
            }
            RawCmd::Full => { s.freeze_full(); }
            RawCmd::Latest => {
                let frames = s.channel_frames();
                s.raw.freeze(source, frames[source.index()].as_deref(), session);
            }
            RawCmd::Zoom(factor) => { s.raw_window(factor.max(f64::MIN_POSITIVE), None); }
            RawCmd::Tool(ref name) => if let Some(&(tool, _)) = TOOLS.iter().find(|(tool, known)| known == name && *tool != s.raw.tool) {
                s.raw.switch_tool(tool);
                self.zone_contact = None;
            },
            RawCmd::Mask => if let Some(r) = &s.raw.record { let level = r.scale * 0.25; s.raw.set_mask(0, level); },
            RawCmd::Zone => s.raw.drawing_zone = s.raw.record.is_some(),
            RawCmd::Test => { s.raw_test_running(!s.raw.test.running); }
            RawCmd::ToleranceX | RawCmd::ToleranceY => {
                if let Some(rule) = s.raw.test.rule.as_ref().and_then(|rule| next_tolerance(rule, *cmd == RawCmd::ToleranceX)) {
                    s.raw.test.configure(rule);
                    s.raw.hit = None;
                }
            }
            RawCmd::Failure => {
                let count = s.raw.test.failures.len();
                s.raw.failure(s.raw.test.viewing.filter(|i| *i > 0).map_or(0, |i| count - i));
            }
            RawCmd::ResetCounts => { s.raw.test.reset_counts(); s.raw.hit = None; }
            RawCmd::Slot => { s.raw.reference((slot + 1) % s.raw.refs.slots.len(), "select"); }
            RawCmd::Store => { s.raw.reference(slot, "store"); }
            RawCmd::Recall => { s.raw.reference(slot, "recall"); }
            RawCmd::Overlay => { s.raw.reference(slot, if s.raw.refs.visible { "hide" } else { "show" }); }
            RawCmd::ClearReference => { s.raw.reference(slot, "clear"); }
            RawCmd::EditReference => s.raw.edit_reference = !s.raw.edit_reference,
            RawCmd::Difference => { s.raw.difference(s.raw.delta.is_none()); }
            RawCmd::Gain | RawCmd::Shift(_) | RawCmd::Restore => if let Some(r) = &s.raw.record {
                let a = &s.raw.refs.appearance[slot];
                let (gain, offset) = match *cmd {
                    RawCmd::Gain => ([0.25, 0.5, 1., 2., 4.].into_iter().find(|v| *v > a.gain).unwrap_or(0.25), a.offset),
                    RawCmd::Shift(up) => (a.gain, a.offset + if up { 0.25 } else { -0.25 } * r.scale),
                    _ => (1., 0.),
                };
                s.raw.reference_position(gain, offset);
            },
            RawCmd::Color => {
                let a = &mut s.raw.refs.appearance[slot];
                a.color = (a.color + 1) % crate::reference::COLORS.len();
            }
            RawCmd::TypeLabel(ref text) => self.typed_label = Some((slot, text.as_str().into())),
            RawCmd::SetLabel => if let Some((_, label)) = self.typed_label.take_if(|(typed_for, _)| *typed_for == slot) {
                if s.raw.reference_label(&label) { s.raw.message = None; }
                else {
                    s.raw.message = Some("Use up to 20 printable characters".into());
                    self.typed_label = Some((slot, label));
                }
            },
            RawCmd::Axis => if let Some(gate) = s.raw.histogram.gate {
                use histogram::Axis;
                let axis = if s.raw.histogram.axis == Axis::Voltage { Axis::Time } else { Axis::Voltage };
                s.raw.histogram_gate(gate, axis);
            },
            RawCmd::DrawGate => s.raw.histogram.drawing = s.raw.record.is_some(),
            RawCmd::GateToView => { s.raw.histogram_view(); }
            RawCmd::GateToSignal => { s.raw.gate_to_signal(); }
            RawCmd::FitGate => { s.raw.fit_histogram(s.raw.histogram.original_window.is_none()); }
            RawCmd::Count => {
                let h = &mut s.raw.histogram;
                if h.accumulating { h.accumulating = false; } else { h.start(session); }
            }
            RawCmd::ZeroCounts => s.raw.histogram.zero(),
            RawCmd::Size => s.raw.histogram.extent = (s.raw.histogram.extent + 1) % 4,
            RawCmd::Details => s.raw.histogram.show_stats = !s.raw.histogram.show_stats,
        }
    }

    /// Drags on the frozen record. Whether it has the panel, so that nothing under it is touched.
    pub(super) fn handle_raw_stage(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        let s = cx.get_global::<Instrument>();
        if s.raw.source.is_none() || !s.focus { return false; }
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
