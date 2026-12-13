use crate::{Instrument, replay_record::Record, seconds, volts};
use makepad_widgets::*;
use std::sync::{Arc, Weak};

script_mod! {
    use mod.prelude.widgets_internal.*
    mod.widgets.ReplayPlot = set_type_default() do #(ReplayPlot::register_widget(vm)){
        width: Fill height: 130
        draw_text +: {color: #xc9ded8 text_style: theme.font_code{font_size: 10}}
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct ReplayPlot {
    #[uid]
    uid: WidgetUid,
    #[walk]
    walk: Walk,
    #[area]
    #[rust]
    area: Area,
    #[redraw]
    #[live]
    draw_rect: DrawColor,
    #[live]
    draw_text: DrawText,
    #[rust]
    record: Weak<Record>,
    #[rust]
    columns: Vec<(f32, f32)>,
}
impl ReplayPlot {
    fn fill(&mut self, cx: &mut Cx2d, x: f64, y: f64, w: f64, h: f64, color: Vec4f) {
        self.draw_rect.color = color;
        self.draw_rect.draw_abs(
            cx,
            Rect {
                pos: dvec2(x, y),
                size: dvec2(w, h),
            },
        );
    }
    fn update_columns(&mut self, r: &Arc<Record>, width: usize) {
        if self.columns.len() == width && Weak::ptr_eq(&self.record, &Arc::downgrade(r)) {
            return;
        }
        self.record = Arc::downgrade(r);
        self.columns.clear();
        let samples = &r.data.samples;
        for col in 0..width {
            // Keep the adjoining edge to connect consecutive columns. Include
            // every original sample so even an isolated impulse remains visible.
            let span = (samples.len() - 1) as f64 / width as f64;
            let a = col as f64 * span;
            let b = ((col + 1) as f64 * span).min((samples.len() - 1) as f64);
            let interpolate = |t: f64| {
                let i = t.floor() as usize;
                let f = t.fract();
                ((1. - f) * f64::from(samples[i])
                    + f * f64::from(samples[(i + 1).min(samples.len() - 1)])) as f32
            };
            let mut lo = interpolate(a).min(interpolate(b));
            let mut hi = interpolate(a).max(interpolate(b));
            for &v in &samples[a.ceil() as usize..b.floor() as usize + 1] {
                lo = lo.min(v);
                hi = hi.max(v);
            }
            self.columns.push((lo, hi));
        }
    }
}
impl Widget for ReplayPlot {
    fn handle_event(&mut self, cx: &mut Cx, e: &Event, _scope: &mut Scope) {
        let p = match e.hits(cx, self.area) {
            Hit::FingerDown(e) => e.abs,
            Hit::FingerMove(e) => e.abs,
            _ => return,
        };
        let r = self.area.rect(cx);
        let fraction = ((p.x - r.pos.x - 74.) / (r.size.x - 83.).max(1.)).clamp(0., 1.);
        let s = cx.get_global::<Instrument>();
        if s.replay.open {
            let _ = s.replay.preview(fraction);
            self.area.redraw(cx);
        }
    }
    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let rect = cx.walk_turtle_with_area(&mut self.area, walk);
        let Some(s) = cx.get_global_ref::<Instrument>() else {
            return DrawStep::done();
        };
        let palette = s.theme.palette();
        let rec = s.replay.record.clone();
        let index = s.replay.index();
        self.draw_text.color = palette.text;
        let (x, y, w, h) = (rect.pos.x, rect.pos.y, rect.size.x, rect.size.y);
        self.fill(cx, x, y, w, h, palette.surface);
        let Some(r) = rec else {
            self.draw_text.draw_abs(
                cx,
                dvec2(x + 12., y + 12.),
                "Capture a timed waveform or load a slot.",
            );
            return DrawStep::done();
        };
        let (left, top, width, height) = (x + 74., y + 11., (w - 83.).max(1.), (h - 36.).max(1.));
        let margin =
            ((r.max - r.min) * 0.06).max(if r.max == r.min { r.scale * 0.2 } else { 1e-10 });
        let low = r.min - margin;
        let high = r.max + margin;
        for i in 0..=4 {
            self.fill(
                cx,
                left + width * i as f64 / 4.,
                top,
                1.,
                height,
                palette.grid,
            );
            if i % 2 == 0 {
                let fraction = i as f64 / 4.;
                self.fill(cx, left, top + fraction * height, width, 1., palette.grid);
                self.draw_text.draw_abs(
                    cx,
                    dvec2(x + 4., top + fraction * height - 7.),
                    &volts(high - (high - low) * fraction, 3),
                );
            }
        }
        let width_px = width.round().clamp(1., 4096.) as usize;
        self.update_columns(&r, width_px);
        let map_y = |v: f32| top + height * (high - f64::from(v)) / (high - low);
        for col in 0..width_px {
            let (lo, hi) = self.columns[col];
            let a = map_y(hi);
            self.fill(
                cx,
                left + width * col as f64 / width_px as f64,
                a,
                (width / width_px as f64).max(1.),
                (map_y(lo) - a).max(1.6),
                vec4f(0.96, 0.84, 0.36, 1.),
            );
        }
        let last = r.data.samples.len() - 1;
        let cursor_x = left + width * index as f64 / last as f64;
        self.fill(cx, cursor_x, top, 1.5, height, vec4f(0.37, 0.87, 0.78, 1.));
        self.fill(
            cx,
            cursor_x - 2.5,
            map_y(r.data.samples[index]) - 2.5,
            5.,
            5.,
            vec4f(0.59, 1., 0.89, 1.),
        );
        let start = seconds(r.time(0), 4);
        let end = seconds(r.time(last), 4);
        self.draw_text
            .draw_abs(cx, dvec2(left, top + height + 4.), &start);
        self.draw_text.draw_abs(
            cx,
            dvec2(
                left + width - (end.chars().count() as f64 * 8.).min(width / 2.),
                top + height + 4.,
            ),
            &end,
        );
        DrawStep::done()
    }
}
