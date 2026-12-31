//! Time-aligned D0–D15 lanes for the independent digital input.
use crate::{capture::LogicTrace, readout::{rewrite, Quantity}, usb_strip, usb_sync::Window, Instrument};
use makepad_widgets::*;

script_mod! {
    use mod.prelude.widgets_internal.*
    mod.widgets.LogicPlot = set_type_default() do #(LogicPlot::register_widget(vm)){
        width: Fill height: Fill
        draw_text +: {color: #xadddd6 text_style: theme.font_code{font_size: 10}}
    }
}

#[derive(Default, Clone, Copy)]
pub(crate) struct DigitalColumn {
    first: u16,
    last: u16,
    changes: u16,
    valid: bool,
}

// Keep transitions that fall between display columns, including a narrow pulse
// that returns to its original level inside a single pixel.
pub(crate) fn project(trace: &LogicTrace, from: f64, span: f64, width: usize, columns: &mut Vec<DigitalColumn>) {
    columns.clear();
    columns.resize(width, DigitalColumn::default());
    if width == 0 || span <= 0.0 || trace.words.is_empty() || trace.x_increment <= 0.0 { return; }
    let step = span / (width as f64 * trace.x_increment);
    let start = (from - trace.x_origin) / trace.x_increment;
    let end = trace.words.len();
    for (x, col) in columns.iter_mut().enumerate() {
        let at = start + x as f64 * step;
        let next = at + step;
        if at >= end as f64 || next <= 0.0 { continue; }
        let lo = at.max(0.0).floor() as usize;
        let hi = (next.ceil() as usize).clamp(lo + 1, end);
        let samples = &trace.words[lo..hi];
        let (mut any, mut all) = (0u16, u16::MAX);
        for v in samples { any |= v; all &= v; }
        *col = DigitalColumn { first: samples[0], last: samples[samples.len()-1], changes: any ^ all, valid: true };
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct LogicPlot {
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[redraw] #[live] draw_rect: DrawColor,
    #[live] draw_text: DrawText,
    #[area] #[rust] area: Area,
    #[rust] key: Option<(u64, u64, u64, u64, u64, usize, usize)>,
    #[rust] columns: Vec<DigitalColumn>,
    #[rust] line_text: String,
    #[rust] usb: usb_strip::Picture,
}

impl LogicPlot {
    /// The USB packet drawn at a point.
    pub(crate) fn usb_packet_at(&self, at: Vec2d) -> Option<u32> { crate::usb_strip::hit(&self.usb.targets, at) }
    fn fill(&mut self, cx: &mut Cx2d, x:f64, y:f64, w:f64, h:f64, ink:Vec4f) {
        self.draw_rect.color = ink;
        self.draw_rect.draw_abs(cx, Rect { pos: dvec2(x,y), size: dvec2(w,h) });
    }

}

/// One line as a rail of levels and edges.
pub(crate) fn rail(draw: &mut DrawColor, cx: &mut Cx2d, columns: &[DigitalColumn], bit: u16, area: Rect, pitch: f64, weight: f64, ink: Vec4f) {
    draw.color = ink;
    let mut fill = |x, y, w, h| draw.draw_abs(cx, Rect { pos: dvec2(x, y), size: dvec2(w, h) });
    let high = area.pos.y + area.size.y * 0.24;
    let low = area.pos.y + area.size.y * 0.77;
    let half = weight * 0.5;
    let mut run: Option<(usize, bool)> = None;
    for i in 0..=columns.len() {
        let col = columns.get(i).copied().unwrap_or_default();
        let first = col.first & bit != 0;
        let transition = col.changes & bit != 0;
        let edge = area.pos.x + i as f64 * pitch;
        let mut join = transition;
        if let Some((begin, on)) = run {
            if !col.valid || first != on || transition {
                let x = area.pos.x + begin as f64 * pitch;
                let y = if on { high } else { low };
                fill(x, y - half, edge - x, weight);
                join |= first != on;
                run = None;
            }
        }
        if !col.valid { continue; }
        if join {
            let x = (edge - half).max(area.pos.x);
            let right = (edge + half).min(area.pos.x + area.size.x);
            fill(x, high - half, right - x, low - high + weight);
        }
        if run.is_none() { run = Some((i, col.last & bit != 0)); }
    }
}

impl Widget for LogicPlot {
    fn handle_event(&mut self,_cx:&mut Cx,_e:&Event,_s:&mut Scope) {}
    fn draw_walk(&mut self,cx:&mut Cx2d,_s:&mut Scope,walk:Walk)->DrawStep {
        let rect = cx.walk_turtle_with_area(&mut self.area,walk);
        self.usb.targets.clear();
        if rect.size.x < 100. || rect.size.y < 28. { return DrawStep::done(); }
        let Some(state) = cx.get_global_ref::<Instrument>() else { return DrawStep::done() };
        let palette=state.theme.palette(); self.draw_text.color=palette.text;
        let Some(digital) = state.capture.as_ref().map(|c| c.logic()) else { return DrawStep::done() };
        let (trace_weight, bench, theme) = (state.trace_weight, state.desk.on, state.theme);
        let horizontal = state.snapshot.as_ref().and_then(|s| s.setup.horizontal);
        let held = state.usb_held_logic().cloned();
        let pixel = 1.0 / cx.current_dpi_factor().max(1.);
        let (left,top) = (rect.pos.x,rect.pos.y);
        self.fill(cx,left,top,rect.size.x,rect.size.y,palette.surface);
        self.fill(cx,left,top,rect.size.x,1.0,palette.axis);
        self.draw_text.draw_abs(cx,dvec2(left+9.,top+5.), "LA");
        let Some(trace) = held.as_ref().or(digital.trace.as_ref()).filter(|_| digital.probe != Some(false) && digital.enabled == Some(true)) else {
            self.key=None;self.columns.clear();
            self.draw_text.draw_abs(cx,dvec2(left+44.,top+5.), &digital.status);
            return DrawStep::done();
        };
        let (from,span) = horizontal.filter(|(v,_)| *v > 0.).map(|(v,t)| (t-5.*v,10.*v))
            .unwrap_or((trace.x_origin,trace.words.len() as f64*trace.x_increment));
        let summary=rewrite(&mut self.line_text,format_args!("D0–D15   {}/div{}", Quantity::seconds(span/10.,2), if held.is_some() { "   held" } else { "" }));
        self.draw_text.draw_abs(cx,dvec2(left+44.,top+5.),summary);
        // Beside the bench's other panes the lanes share their time axis, and the names lie over them.
        let (inset, room) = if bench { (0., 0.) } else { (44., 50.) };
        let w = (rect.size.x-room).max(1.);
        let n = (w/pixel).ceil() as usize;
        let key=(trace.hardware_frames,trace.x_increment.to_bits(),trace.x_origin.to_bits(),from.to_bits(),span.to_bits(),trace.words.len(),n);
        if self.key!=Some(key) { project(trace,from,span,n,&mut self.columns);self.key=Some(key); }
        // USB packets on the time axis of the lanes, between the header and the first of them.
        let strip = cx.get_global_ref::<Instrument>().and_then(|s| s.usb_logic_strip(trace.hardware_frames, Window { from, span }, std::mem::take(&mut self.usb.marks)));
        let lanes = 23. + strip.as_ref().map_or(0., |_| usb_strip::HEIGHT);
        let lines = digital.lines;
        if lines==0 {
            self.draw_text.draw_abs(cx,dvec2(left+9.,top+25.), "Select digital lines in the LA tab");
            return DrawStep::done();
        }
        let x=left+inset; let h=(rect.size.y-lanes-2.)/f64::from(lines.count_ones());
        for division in 0..=10 { self.fill(cx,x+w*division as f64/10.,top+23.,pixel,rect.size.y-23.,palette.grid); }
        let mut row=0;
        for line in 0..16 {
            let bit=1<<line;
            if lines&bit==0 {continue;}
            let y=top+lanes+h*f64::from(row);row+=1;
            let color=if line<8 {vec4f(0.38,0.91,0.78,1.)} else {vec4f(0.47,0.73,0.99,1.)};
            self.draw_text.font_scale=(h/13.).clamp(0.58,1.) as f32;
            self.draw_text.draw_abs(cx,dvec2(left+7.,y+(h-12.).max(0.)*0.5),rewrite(&mut self.line_text,format_args!("D{line}")));
            let weight = trace_weight.min(h * 0.22).max(pixel);
            self.draw_rect.begin_many_instances(cx);
            rail(&mut self.draw_rect, cx, &self.columns, bit, Rect { pos: dvec2(x, y), size: dvec2(w, h) }, w / n as f64, weight, color);
            self.draw_rect.end_many_instances(cx);
        }
        self.draw_text.font_scale=1.0;
        if let Some(strip) = strip {
            let plot = Rect { pos: dvec2(x, top + 23.), size: dvec2(w, rect.size.y - 23.) };
            let track = Rect { pos: plot.pos, size: dvec2(w, usb_strip::HEIGHT) };
            let skin = usb_strip::Skin::new(theme);
            usb_strip::draw(cx, (&mut self.draw_rect, &mut self.draw_text), &skin, strip, [plot, plot, track], pixel, &mut self.usb);
        }
        DrawStep::done()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn short_digital_pulses_survive_projection_and_outside_stays_empty() {
        let trace=LogicTrace{words:vec![0,1,0,0,0x8000,0x8000,0x8000,0x8000],x_increment:1.0,x_origin:0.,hardware_frames:7};
        let mut c=vec![DigitalColumn { valid: true, ..Default::default() }; 9];
        project(&trace,-4.,16.,4,&mut c);
        assert_eq!(c.len(),4);
        assert!(!c[0].valid && !c[3].valid);
        assert_eq!((c[1].first,c[1].last,c[1].changes),(0,0,1));
        assert_eq!((c[2].first,c[2].last,c[2].changes),(0x8000,0x8000,0));
    }
}
