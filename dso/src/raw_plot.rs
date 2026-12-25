use super::*;
use crate::volts;
use crate::raw_record::{Tool,Window};
use crate::raw_test::Rule;

pub(crate) const OVERVIEW_HEIGHT: f64 = 54.;

impl DsoPlot {
    pub(super) fn draw_raw_record(&mut self, cx: &mut Cx2d, rect: Rect) {
        if rect.size.y <= OVERVIEW_HEIGHT + 10. || rect.size.x < 10. { return; }
        let pixel = 1./cx.current_dpi_factor().max(1.);
        let Some(s) = cx.get_global_ref::<Instrument>() else { return; };
        let dots = s.appearance.sample_dots;
        let record = s.raw.record.clone();
        let window = s.raw.window;
        let histogram=if s.raw.tool==Tool::Histogram {
            s.raw.histogram.gate.map(|g|(g,s.raw.histogram.axis,s.raw.histogram.result.clone(),s.raw.histogram.height_fraction()))
        } else {None};
        let hist_axis=if s.raw.tool==Tool::Histogram && s.raw.histogram.original_window.is_some() {
            record.as_ref().map(|r|s.raw.histogram.display_axis(r))
        } else {None};
        let rule = (s.raw.tool == Tool::Test).then(|| s.raw.test.rule.clone()).flatten();
        let reference = s.raw.refs.visible.then(|| s.raw.refs.slots[s.raw.refs.selected].clone()).flatten();
        let appearance=s.raw.refs.appearance[s.raw.refs.selected].clone();
        let delta=s.raw.delta.clone();
        let on_reference_tab=s.raw.tool==Tool::Reference;
        let ref_slot = s.raw.refs.selected+1;
        let search=(s.raw.tool==Tool::Search).then(||{
            let q=&s.raw.search;
            (q.criteria.threshold,q.get(q.selected),q.overview)
        });
        let hit = if matches!(s.raw.tool,Tool::Test|Tool::Zoom) {s.raw.hit} else {None};
        let weight = s.trace_weight;
        self.trace_overrides = s.trace_colors;
        let main = rectangle(rect.pos.x, rect.pos.y, rect.size.x, rect.size.y-OVERVIEW_HEIGHT-4.);
        let strip = rectangle(rect.pos.x, rect.pos.y+rect.size.y-OVERVIEW_HEIGHT, rect.size.x, OVERVIEW_HEIGHT);
        self.grid(cx, main, pixel);
        self.draw_rect.end_many_instances(cx);
        let Some(r) = record else {
            self.empty_notice(cx, main, false, "No calibrated RAW page for this input");
            return;
        };
        let ink = self.waveform_colors(r.channel).0;
        let full = Window::full(r.data.samples.len());
        let position = |i: usize| strip.size.x * i as f64 / full.span() as f64;
        let left = position(window.first);
        let right = position(window.last);
        self.draw_rect.color = self.surface_color;
        self.draw_rect.draw_abs(cx,strip);
        self.draw_rect.color = self.grid_color;
        self.draw_rect.draw_abs(cx,rectangle(strip.pos.x+left,strip.pos.y,(right-left).max(pixel),strip.size.y));
        self.raw_stroke(cx,strip,&r.data.samples,0.,full.span() as f64,r.scale,r.offset,1.,ink,pixel,&r.extrema,dots);
        let (scale,offset)=hist_axis.unwrap_or((r.scale,r.offset));
        let from = r.time(window.first);
        let duration = window.span() as f64*r.data.x_increment;
        let x_at = |t:f64| main.pos.x+main.size.x*((t-from)/duration).clamp(0.,1.);
        let y_at = |v:f64| main.pos.y+main.size.y*(0.5-(v+offset)/(8.*scale)).clamp(0.,1.);
        let projection = |t0:f64,dt:f64| ((from-t0)/dt,duration/dt);
        if let Some((threshold,hit,columns))=search {
            self.draw_rect.color=vec4f(0.42,0.68,0.67,0.88);
            if (threshold+offset).abs()<=4.*scale {
                let y=y_at(threshold).min(main.pos.y+main.size.y-pixel);
                self.draw_rect.draw_abs(cx,rectangle(main.pos.x,y,main.size.x,pixel));
            }
            for i in 0..256 {
                if columns[i/64] & (1u64<<(i%64)) != 0 {
                    let x=strip.pos.x+strip.size.x*i as f64/256.;
                    self.draw_rect.draw_abs(cx,rectangle(x,strip.pos.y+strip.size.y-6.,(strip.size.x/256.).max(pixel),6.));
                }
            }
            if let Some(hit)=hit {
                if let Some(width)=hit.width {
                    let (l,h)=(x_at(hit.time),x_at(hit.time+width));
                    if h>l {
                        self.draw_rect.color=vec4f(0.27,0.69,0.67,0.21);
                        self.draw_rect.draw_abs(cx,rectangle(l,main.pos.y,h-l,main.size.y));
                    }
                }
                if hit.time>=from && hit.time<=r.time(window.last) {
                    let x=x_at(hit.time).min(main.pos.x+main.size.x-2.);
                    self.draw_rect.color=vec4f(0.54,0.96,0.87,1.);
                    self.draw_rect.draw_abs(cx,rectangle(x,main.pos.y,2.,main.size.y));
                }
            }
        }
        if let Some((g,axis,d,extent))=histogram {
            let (left,right)=(x_at(g.from),x_at(g.to));
            let (top,bottom)=(y_at(g.high),y_at(g.low));
            self.draw_rect.color=vec4f(0.10,0.38,0.39,0.18);
            self.draw_rect.draw_abs(cx,rectangle(left,top,right-left,bottom-top));
            let peak=d.peak().max(1) as f64;
            self.draw_rect.color=vec4f(0.29,0.71,0.74,0.82);
            for (i,&n) in d.bins.iter().enumerate().filter(|(_,n)|**n>0) {
                let lo=i as f64/crate::histogram::BINS as f64;
                let hi=(i+1) as f64/crate::histogram::BINS as f64;
                let size=n as f64/peak*extent;
                let bin=match axis {
                    crate::histogram::Axis::Voltage=>{
                        let a=y_at(g.low+lo*(g.high-g.low));
                        let b=y_at(g.low+hi*(g.high-g.low));
                        rectangle(main.pos.x,b,main.size.x*size,a-b)
                    }
                    crate::histogram::Axis::Time=>{
                        let a=x_at(g.from+lo*(g.to-g.from));
                        let b=x_at(g.from+hi*(g.to-g.from));
                        rectangle(a,main.pos.y+main.size.y*(1.-size),b-a,main.size.y*size)
                    }
                };
                if bin.size.x>0. && bin.size.y>0. {self.draw_rect.draw_abs(cx,bin);}
            }
            self.draw_rect.color=vec4f(0.37,0.72,0.73,1.);
            if left<right && top<bottom {
                for x in [left,right-pixel] { self.draw_rect.draw_abs(cx,rectangle(x,top,pixel,bottom-top)); }
                for y in [top,bottom-pixel] { self.draw_rect.draw_abs(cx,rectangle(left,y,right-left,pixel)); }
            }
        }
        if let Some(rule) = rule {
            match rule {
                Rule::Mask{base,lower,upper,..} => {
                    let (start,span)=projection(base.data.x_origin,base.data.x_increment);
                    for edge in [&lower,&upper] {
                        self.raw_stroke(cx,main,edge,start,span,scale,offset,1.25,vec4f(0.49,0.77,0.72,1.),pixel,&[],false);
                    }
                }
                Rule::Exclude{zone,..} => {
                    let (l,h)=(x_at(zone.from),x_at(zone.to));
                    let (top,bottom)=(y_at(zone.high),y_at(zone.low));
                    if h>l && bottom>top {
                        self.draw_rect.color=vec4f(0.75,0.32,0.25,0.23);
                        self.draw_rect.draw_abs(cx,rectangle(l,top,h-l,bottom-top));
                        self.draw_rect.color=vec4f(0.96,0.54,0.39,1.);
                        for y in [top,bottom-1.] { self.draw_rect.draw_abs(cx,rectangle(l,y,h-l,1.)); }
                        for x in [l,h-1.] { self.draw_rect.draw_abs(cx,rectangle(x,top,1.,bottom-top)); }
                    }
                }
            }
        }
        let mut legend = String::new();
        if let Some(reference) = reference.filter(|_|delta.is_none()) {
            let (start,span)=projection(reference.data.x_origin,reference.data.x_increment);
            let intersects=start+span >= 0. && start <= (reference.data.samples.len()-1) as f64;
            legend=format!("R{ref_slot}   CH{} #{}{}",reference.channel.number(),reference.id,if intersects {""} else {"   outside window"});
            let (color,[red,green,blue])=crate::reference::COLORS[appearance.color];
            legend=format!("{legend}   {}   ×{}   {}   {color}",appearance.label,appearance.gain,volts(appearance.offset,3));
            self.raw_stroke(cx,main,&reference.data.samples,start,span,scale/appearance.gain,(offset+appearance.offset)/appearance.gain,weight+1.25,vec4f(red,green,blue,1.),pixel,&reference.extrema,dots);
        }
        let center_voltage=if let Some(d)=delta {
            let (start,span)=projection(d.data.x_origin,d.data.x_increment);
            legend=format!("CH{} − R{ref_slot}   ·   calibrated difference",r.channel.number());
            self.raw_stroke(cx,main,&d.data.samples,start,span,scale,0.,weight,ink,pixel,&d.extrema,dots);
            0.
        } else {
            self.raw_stroke(cx,main,&r.data.samples,window.first as f64,window.span() as f64,scale,offset,weight,ink,pixel,&r.extrema,dots);
            -offset
        };
        self.draw_rect.color = vec4f(0.55,0.87,0.84,1.);
        for x in [left, right] {
            self.draw_rect.draw_abs(cx, rectangle(strip.pos.x + x.min(strip.size.x-2.), strip.pos.y, 2., strip.size.y));
        }
        if let Some(t)=hit.filter(|t|*t>=from && *t<=from+duration) {
            let x=x_at(t).min(main.pos.x+main.size.x-2.);
            self.draw_rect.color=vec4f(1.,0.43,0.32,1.);
            self.draw_rect.draw_abs(cx,rectangle(x,main.pos.y,2.,main.size.y));
            self.draw_text.draw_abs(cx,main.pos+dvec2(8.,main.size.y-19.),&format!("First violation   {}",seconds(t,6)));
        }
        if !legend.is_empty() && !on_reference_tab {
            let w=Self::text_width(&self.draw_text,cx,&legend);
            self.annotation(cx,main.pos+dvec2(8.,27.),&legend,w,false);
        }
        let label = format!("{}{} / div    {} / div    center {}", if hist_axis.is_some() {"Fit gate   "} else {""}, volts(scale, 3), seconds(window.span() as f64*r.data.x_increment/10., 3),volts(center_voltage,3));
        let w = Self::text_width(&self.draw_text, cx, &label);
        self.annotation(cx, main.pos + dvec2(8.,7.), &label, w, false);
    }
}
