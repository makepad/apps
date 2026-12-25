use crate::{
    bus_decode::PinSource,
    bus_record::{timed, Record},
    seconds, Instrument,
};
use makepad_widgets::*;
use std::{
    ops::Range,
    sync::{Arc, Weak},
};

script_mod! {
    use mod.prelude.widgets_internal.*
    mod.widgets.BusTimeline = set_type_default() do #(BusTimeline::register_widget(vm)){
        width: Fill height: 134
        draw_text +: {color: #xc9ded8 text_style: theme.font_code{font_size: 9}}
    }
}

/// One row of the timeline. Heights run from 0 at its bottom to 1 at its top.
struct Row {
    label: String,
    trace: Trace,
}
enum Trace {
    /// The level in each column, and whether it changes there.
    Levels(Vec<Option<(bool, bool)>>),
    /// The lowest and highest point in each column, and the comparator's dead band.
    Wave { columns: Vec<Option<(f32, f32)>>, band: Option<(f32, f32)> },
    Bubbles(Vec<Bubble>),
}
struct Bubble {
    from: f64,
    to: f64,
    text: String,
    error: bool,
}

#[derive(Default)]
struct Projection {
    table: Weak<Record>,
    selected: usize,
    width: usize,
    rows: Vec<Row>,
    start: f64,
    end: f64,
    marker: [f64; 2],
}

/// The samples of a source that fall into a column.
struct Columns {
    start: f64,
    step: f64,
    count: usize,
}
impl Columns {
    fn each<T>(&self, (len, dt, origin): (usize, f64, f64), map: impl Fn(Range<usize>) -> T) -> Vec<Option<T>> {
        (0..self.count)
            .map(|x| {
                let (t0, t1) = (self.start + self.step * x as f64, self.start + self.step * (x + 1) as f64);
                // A point outside the record leaves a gap.
                if len == 0 || dt <= 0. || t1 < origin || t0 > origin + dt * (len - 1) as f64 {
                    return None;
                }
                let a = (((t0 - origin) / dt).floor() as usize).min(len - 1);
                let b = (((t1 - origin) / dt).ceil() as usize).clamp(a + 1, len);
                Some(map(a..b))
            })
            .collect()
    }
    fn levels(&self, words: &[u16], bit: usize, dt: f64, origin: f64) -> Trace {
        Trace::Levels(self.each((words.len(), dt, origin), |range| {
            let high = |w: &u16| w >> bit & 1 != 0;
            let first = high(&words[range.start]);
            (first, words[range].iter().any(|w| high(w) != first))
        }))
    }
}
fn extremes(volts: impl Iterator<Item = f32>) -> (f32, f32) {
    volts.fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)))
}

impl Projection {
    fn update(&mut self, table: &Arc<Record>, selected: usize, n: usize) {
        if self.selected == selected
            && self.width == n
            && self.table.ptr_eq(&Arc::downgrade(table))
        {
            return;
        }
        let e = table.events()[selected];
        let margin = ((e.end - e.start) / 2).max(4);
        let first = e.start.saturating_sub(margin);
        let last = (e.end.saturating_add(margin)).min(table.bus.len() - 1);
        let count = last - first + 1;
        let place = |i: usize| (i.clamp(first, last + 1) - first) as f64 / count as f64;
        *self = Self {
            table: Arc::downgrade(table),
            selected,
            width: n,
            rows: Vec::new(),
            start: table.time(first),
            end: table.time(last),
            marker: [place(e.start), place(e.end + 1)],
        };
        let columns = Columns { start: self.start, step: table.bus.dt * count as f64 / n as f64, count: n };
        let spec = table.config.protocol.spec();
        for (i, (pin, source)) in table.config.pins().enumerate().filter(|(_, (_, s))| s.assigned()) {
            let trace = analog_pin(&columns, table, source).unwrap_or_else(|| columns.levels(&table.bus.levels, i, table.bus.dt, table.bus.t0));
            self.rows.push(Row { label: format!("{} {}", pin.name, source.label()), trace });
        }
        // Events are in order of their starts. An earlier one can reach into view past later ones,
        // but only as far as the other streams of the bus overlap it.
        let events = table.events();
        let from = events.partition_point(|e| e.start < first).saturating_sub(16);
        let to = events.partition_point(|e| e.start <= last);
        for lane in 0..spec.lanes.len().max(1) as u8 {
            let bubbles: Vec<_> = events[from..to]
                .iter()
                .filter(|e| e.lane == lane && e.end >= first)
                .map(|e| Bubble { from: place(e.start), to: place(e.end + 1), text: e.short_text(), error: !e.error.is_empty() })
                .collect();
            let label = if spec.lanes.is_empty() { spec.name.into() } else { format!("{} data", spec.lane(lane)) };
            self.rows.push(Row { label, trace: Trace::Bubbles(bubbles) });
        }
        // One more trace of the same acquisition, of the kind the bus itself does not use.
        if !table.config.uses_analog() {
            self.rows.extend(self.scope_input(&columns, table));
        } else if let Some(d) = table.digital.as_ref().filter(|_| !table.config.uses_logic() && table.digital_mask != 0) {
            if self.sees(d.words.len(), d.x_increment, d.x_origin) {
                let bit = table.digital_mask.trailing_zeros() as usize;
                self.rows.push(Row { label: format!("D{bit}"), trace: columns.levels(&d.words, bit, d.x_increment, d.x_origin) });
            }
        }
    }
    fn sees(&self, len: usize, dt: f64, origin: f64) -> bool {
        len > 0 && origin <= self.end && origin + dt * (len - 1) as f64 >= self.start
    }
    fn scope_input(&self, columns: &Columns, table: &Record) -> Option<Row> {
        let timed = table.analog.iter().enumerate().filter_map(|(i, f)| Some((i, f.as_ref()?, timed(f.as_ref()?)?)));
        let (i, f, (samples, dt, origin)) = timed.into_iter().find(|(_, _, (s, dt, origin))| self.sees(s.len(), *dt, *origin))?;
        let scaled = |v: f32| (0.5 + (f64::from(v) + f.offset_volts) / f.volts_per_div / 8.).clamp(0., 1.) as f32;
        let columns = columns.each((samples.len(), dt, origin), |range| {
            let (lo, hi) = extremes(samples[range].iter().copied());
            (scaled(lo), scaled(hi))
        });
        Some(Row { label: format!("CH{}   {}/div", i + 1, crate::volts(f.volts_per_div, 2)), trace: Trace::Wave { columns, band: None } })
    }
}

/// The waveform a pin's comparator sees, scaled so the visible part fills the row.
fn analog_pin(columns: &Columns, table: &Record, source: PinSource) -> Option<Trace> {
    let (pos, neg) = source.inputs()?;
    let (threshold, hysteresis) = source.level()?;
    let input = |ch: u8| timed(table.analog[usize::from(ch)].as_ref()?);
    let (a, dt, origin) = input(pos)?;
    let mut wave = match neg {
        None => columns.each((a.len(), dt, origin), |range| extremes(a[range].iter().copied())),
        Some(neg) => {
            let (b, ..) = input(neg)?;
            columns.each((a.len().min(b.len()), dt, origin), |range| extremes(a[range.clone()].iter().zip(&b[range]).map(|(a, b)| a - b)))
        }
    };
    let band = (threshold - hysteresis * 0.5, threshold + hysteresis * 0.5);
    let (lo, hi) = extremes(wave.iter().flatten().flat_map(|(lo, hi)| [*lo, *hi]).chain([band.0, band.1]));
    let scale = 1. / (hi - lo).max(1e-6);
    let scaled = |v: f32| (v - lo) * scale;
    for c in wave.iter_mut().flatten() {
        *c = (scaled(c.0), scaled(c.1));
    }
    Some(Trace::Wave { columns: wave, band: Some((scaled(band.0), scaled(band.1))) })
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
        if selected >= table.events().len() || r.size.x < 150. || r.size.y < 20. {
            return DrawStep::done();
        }
        let left = r.pos.x + 130.;
        let top = r.pos.y + 16.;
        let width = r.size.x - 134.;
        let n = width.ceil() as usize;
        self.projection.update(&table, selected, n);
        // Drawing needs the widget, so the rows leave it meanwhile.
        let p = std::mem::take(&mut self.projection);
        let marks = p.marker;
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
        let height = (r.size.y - 18.) / p.rows.len() as f64;
        for (row, Row { label, trace }) in p.rows.iter().enumerate() {
            let y = top + height * row as f64;
            // A trace keeps clear of its neighbours.
            let place = |v: f64| y + height * (0.88 - 0.76 * v);
            let text_y = y + height * 0.5 - 5.;
            self.draw_text.color = palette.text;
            self.draw_text.draw_abs(cx, dvec2(r.pos.x + 5., text_y), label);
            let step = width / n as f64;
            match trace {
                Trace::Levels(columns) => {
                    let mut prior = None::<bool>;
                    for (x, level) in columns.iter().enumerate() {
                        if let Some((high, change)) = *level {
                            let edge = change || prior.is_some_and(|was| was != high);
                            let y0 = place(if edge || high { 1. } else { 0. });
                            let h = if edge { place(0.) - y0 + 1.4 } else { 1.4 };
                            self.fill(cx, left + x as f64 * step, y0, step + 0.2, h, ink);
                        }
                        prior = level.map(|l| l.0);
                    }
                }
                Trace::Wave { columns, band } => {
                    if let Some((lo, hi)) = *band {
                        let (y0, y1) = (place(hi.into()), place(lo.into()));
                        self.fill(cx, left, y0, width, (y1 - y0).max(1.), vec4f(1., 0.55, 0.35, 0.45));
                    }
                    let mut prior = None::<(f64, f64)>;
                    for (x, c) in columns.iter().enumerate() {
                        let span = c.map(|(lo, hi)| (place(hi.into()), place(lo.into())));
                        if let Some((mut y0, mut y1)) = span {
                            // Reach the column before, so a steep edge has no gaps.
                            if let Some((p0, p1)) = prior {
                                y0 = y0.min(p1);
                                y1 = y1.max(p0);
                            }
                            self.fill(cx, left + x as f64 * step, y0, step + 0.2, 1.4 + y1 - y0, yellow);
                        }
                        prior = span;
                    }
                }
                Trace::Bubbles(bubbles) => {
                    for b in bubbles {
                        let (x, w) = (left + b.from * width, ((b.to - b.from) * width).max(2.));
                        let color = if b.error { vec4f(0.62, 0.2, 0.2, 1.) } else { vec4f(0.13, 0.4, 0.42, 1.) };
                        self.fill(cx, x + 0.5, y + 1., w - 1., height - 2., color);
                        // The code face at this size advances about 7.3 a character.
                        let text = b.text.chars().count() as f64 * 7.3;
                        if text <= w - 4. {
                            self.draw_text.color = vec4f(1., 1., 1., 1.);
                            self.draw_text.draw_abs(cx, dvec2(x + (w - text) * 0.5, text_y), &b.text);
                        }
                    }
                }
            }
        }
        self.projection = p;
        DrawStep::done()
    }
}
