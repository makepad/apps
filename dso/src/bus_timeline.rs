use crate::{
    bus_record::{timed, Record},
    seconds, Instrument,
};
use makepad_widgets::*;
use std::sync::{Arc, Weak};

script_mod! {
    use mod.prelude.widgets_internal.*
    mod.widgets.BusTimeline = set_type_default() do #(BusTimeline::register_widget(vm)){
        width: Fill height: 134
        draw_text +: {color: #xc9ded8 text_style: theme.font_code{font_size: 9}}
    }
}

#[derive(Default, Clone, Copy)]
struct Column {
    bits: u8,
    changes: u8,
    analog: Option<(f32, f32)>,
    digital: Option<(bool, bool)>,
}

#[derive(Default)]
struct Projection {
    table: Weak<Record>,
    selected: usize,
    columns: Vec<Column>,
    analog_label: String,
    digital_label: String,
    start: f64,
    end: f64,
    marker: [f64; 2],
}

impl Projection {
    fn update(&mut self, table: &Arc<Record>, selected: usize, n: usize) {
        if self.selected == selected
            && self.columns.len() == n
            && self.table.ptr_eq(&Arc::downgrade(table))
        {
            return;
        }
        *self = Self {
            table: Arc::downgrade(table),
            selected,
            columns: vec![Default::default(); n],
            ..Default::default()
        };
        let e = table.events[selected];
        let margin = ((e.end - e.start) / 4).max(4);
        let first = e.start.saturating_sub(margin);
        let last = (e.end.saturating_add(margin)).min(table.levels.len() - 1);
        let count = last - first + 1;
        self.start = table.time(first);
        self.end = table.time(last);
        self.marker = [
            (e.start - first) as f64 / count as f64,
            (e.end - first + 1) as f64 / count as f64,
        ];
        let analog = table
            .analog
            .iter()
            .enumerate()
            .filter_map(|(i, v)| Some((i, v.as_ref()?, timed(v.as_ref()?)?)))
            .find(|(_, _, (s, dt, t0))| {
                *t0 <= self.end && *t0 + *dt * (s.len() - 1) as f64 >= self.start
            });
        if let Some((i, f, _)) = analog {
            self.analog_label = format!("CH{}   {}/div", i + 1, crate::volts(f.volts_per_div, 2));
        }
        let digital = table.digital.as_ref().filter(|r| {
            table.config.analog
                && table.digital_mask != 0
                && r.x_origin <= self.end
                && r.x_origin + r.x_increment * (r.words.len().saturating_sub(1)) as f64
                    >= self.start
        });
        if digital.is_some() {
            self.digital_label = format!("D{}", table.digital_mask.trailing_zeros());
        }
        // Use each source's own sample clock. A point outside the record leaves a gap.
        for (x, c) in self.columns.iter_mut().enumerate() {
            let l = first + ((x as u64 * count as u64) / n as u64) as usize;
            let h = (first + (((x + 1) as u64 * count as u64).div_ceil(n as u64)) as usize)
                .min(last + 1);
            let data = &table.levels[l..h];
            c.bits = data[0];
            c.changes = data.iter().fold(0, |changes, v| changes | (*v ^ c.bits));
            let t0 = self.start + table.dt * (x as f64 * count as f64 / n as f64);
            let t1 = self.start + table.dt * ((x + 1) as f64 * count as f64 / n as f64);
            let interval = |origin: f64, dt: f64, len: usize| {
                if len == 0 || dt <= 0. || t1 < origin || t0 > origin + dt * (len - 1) as f64 {
                    return None;
                }
                let a = (((t0 - origin) / dt).floor() as usize).min(len - 1);
                let b = (((t1 - origin) / dt).ceil() as usize).clamp(a + 1, len);
                Some(a..b)
            };
            if let Some((_, f, (samples, dt, origin))) = analog {
                if let Some(range) = interval(origin, dt, samples.len()) {
                    let (lo, hi) = samples[range]
                        .iter()
                        .copied()
                        .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), v| {
                            (lo.min(v), hi.max(v))
                        });
                    let scaled =
                        |v: f32| ((f64::from(v) + f.offset_volts) / f.volts_per_div) as f32;
                    c.analog = Some((scaled(lo), scaled(hi)));
                }
            }
            if let Some(d) = digital {
                if let Some(range) = interval(d.x_origin, d.x_increment, d.words.len()) {
                    let mask = 1u16 << table.digital_mask.trailing_zeros();
                    let w = &d.words[range];
                    let bit = w[0] & mask != 0;
                    c.digital = Some((bit, w.iter().any(|v| (v & mask != 0) != bit)));
                }
            }
        }
    }
}
#[derive(Script, ScriptHook, Widget)]
pub struct BusTimeline {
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
    projection: Projection,
}
impl BusTimeline {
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
}
impl Widget for BusTimeline {
    fn handle_event(&mut self, _cx: &mut Cx, _e: &Event, _s: &mut Scope) {}
    fn draw_walk(&mut self, cx: &mut Cx2d, _s: &mut Scope, walk: Walk) -> DrawStep {
        let r = cx.walk_turtle_with_area(&mut self.area, walk);
        let Some(state) = cx.get_global_ref::<Instrument>() else {
            return DrawStep::done();
        };
        let Some(table) = state.bus.table.clone() else {
            return DrawStep::done();
        };
        let selected = state.bus.selected;
        if selected >= table.events.len() || r.size.x < 150. || r.size.y < 20. {
            return DrawStep::done();
        }
        let left = r.pos.x + 130.;
        let top = r.pos.y + 16.;
        let width = r.size.x - 134.;
        let n = width.ceil() as usize;
        self.projection.update(&table, selected, n);
        let p = &self.projection;
        let marks = p.marker;
        let a_label = p.analog_label.clone();
        let d_label = p.digital_label.clone();
        let span = format!("{}  …  {}", seconds(p.start, 4), seconds(p.end, 4));
        let palette = state.theme.palette();
        self.draw_text.color = palette.text;
        let bg = palette.surface;
        let shade = palette.grid;
        let ink = vec4f(0.42, 0.85, 0.77, 1.);
        let yellow = vec4f(0.96, 0.81, 0.34, 1.);
        self.fill(cx, r.pos.x, r.pos.y, r.size.x, r.size.y, bg);
        self.fill(
            cx,
            left + marks[0] * width,
            top,
            (marks[1] - marks[0]) * width,
            r.size.y - 16.,
            shade,
        );
        self.draw_text
            .draw_abs(cx, dvec2(left, r.pos.y + 1.), &span);
        let roles = table.config.protocol.roles();
        let rows = roles + usize::from(!a_label.is_empty()) + usize::from(!d_label.is_empty());
        let height = (r.size.y - 18.) / rows as f64;
        let mut labels = Vec::new();
        for i in 0..roles {
            let name = match table.config.protocol {
                crate::bus_decode::Protocol::I2c => ["SDA", "SCL", ""],
                crate::bus_decode::Protocol::Spi => ["MOSI", "SCLK", "CS"],
                crate::bus_decode::Protocol::Uart => ["RX", "", ""],
            }[i];
            labels.push(if table.config.analog {
                format!("{name} CH{}", table.config.lines[i] + 1)
            } else {
                format!("{name} D{}", table.config.lines[i])
            });
        }
        if !d_label.is_empty() {
            labels.push(d_label.clone());
        }
        if !a_label.is_empty() {
            labels.push(a_label);
        }
        for (row, label) in labels.iter().enumerate() {
            let y = top + height * row as f64;
            self.draw_text
                .draw_abs(cx, dvec2(r.pos.x + 5., y + height * 0.5 - 5.), label);
            let mut prior = None::<f64>;
            for x in 0..n {
                let c = self.projection.columns[x];
                let xx = left + x as f64 * width / n as f64;
                let w = width / n as f64 + 0.2;
                if row < roles || row == roles && !d_label.is_empty() {
                    let pair = if row < roles {
                        Some((c.bits & (1 << row) != 0, c.changes & (1 << row) != 0))
                    } else {
                        c.digital
                    };
                    if let Some((high, change)) = pair {
                        let yy = y + height * if high { 0.22 } else { 0.77 };
                        let edge = change || prior.is_some_and(|v| (v - yy).abs() > 1.);
                        self.fill(
                            cx,
                            xx,
                            if edge { y + height * 0.22 } else { yy },
                            w,
                            if edge { height * 0.55 + 1. } else { 1.4 },
                            ink,
                        );
                        prior = Some(yy);
                    } else {
                        prior = None;
                    }
                } else if let Some((lo, hi)) = c.analog {
                    let yy = |v: f32| y + height * (0.5 - f64::from(v) / 8.).clamp(0.02, 0.96);
                    let bottom = yy(lo);
                    let upper = yy(hi);
                    self.fill(
                        cx,
                        xx,
                        upper.min(prior.unwrap_or(upper)),
                        w,
                        1.4 + bottom.max(prior.unwrap_or(bottom))
                            - upper.min(prior.unwrap_or(upper)),
                        yellow,
                    );
                    prior = Some(bottom);
                } else {
                    prior = None;
                }
            }
        }
        DrawStep::done()
    }
}
