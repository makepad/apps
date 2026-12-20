//! The ten-day list: 44 pt rows of day, condition glyph with its chance,
//! low, the temperature range on one shared domain, and high; today alone
//! carries the current-temperature dot. The range bar is a small shader
//! (track, palette-coloured segment, the dot with its contrast outline).
use crate::model::{glyph, range_color, range_domain, range_fraction, temp, Day, Glyph, TempUnit};
use makepad_widgets::*;

pub const ROW_H: f64 = 44.0;

script_mod! {
    use mod.prelude.widgets_internal.*
    use mod.shader.*
    use mod.widgets.*

    mod.widgets.DrawRangeBar = set_type_default() do #(DrawRangeBar::script_shader(vm)) {
        ..mod.draw.DrawQuad
        lo: 0.0
        hi: 1.0
        color_lo: #6baeff
        color_hi: #f5a35b
        dot: -1.0
        track: #ffffff33
        pixel: fn() {
            let sdf = Sdf2d.viewport(self.pos * self.rect_size)
            let w = self.rect_size.x
            let h = self.rect_size.y
            // The 4 pt track through the middle of the 8 pt row band.
            let ty = (h - 4.0) * 0.5
            sdf.box(0.0, ty, w, 4.0, 1.0)
            sdf.fill(self.track)
            // The coloured segment, at least a 4 pt capsule when the ends meet.
            let x0 = self.lo * w
            let x1 = max(self.hi * w, x0 + 4.0)
            sdf.box(x0, ty, x1 - x0, 4.0, 1.0)
            let f = clamp((self.pos.x * w - x0) / max(x1 - x0, 1.0), 0.0, 1.0)
            sdf.fill(mix(self.color_lo, self.color_hi, f))
            // Today's observation: a 4 pt dot with a 1 pt contrast outline.
            if self.dot >= 0.0 {
                let cx = clamp(self.dot * w, 3.0, w - 3.0)
                sdf.circle(cx, h * 0.5, 3.0)
                sdf.fill(vec4(0.10, 0.12, 0.16, 0.9))
                sdf.circle(cx, h * 0.5, 2.0)
                sdf.fill(vec4(1.0, 1.0, 1.0, 1.0))
            }
            return sdf.result
        }
    }

    mod.widgets.ForecastDaysBase = #(ForecastDays::register_widget(vm))
    mod.widgets.ForecastDays = set_type_default() do mod.widgets.ForecastDaysBase{
        width: Fill height: Fit
        day_text +: {text_style: theme.font_bold{font_size: 12.75} color: #ffffff}
        chance_text +: {text_style: theme.font_regular{font_size: 8.25} color: #a8d8ff}
        low_text +: {text_style: theme.font_regular{font_size: 12.75} color: #ffffffbf}
        high_text +: {text_style: theme.font_regular{font_size: 12.75} color: #ffffff}
        line +: {color: #ffffff1f}
        bar: mod.widgets.DrawRangeBar{}
        sun +: {svg: crate_resource("self:resources/icons/sun.svg")}
        moon +: {svg: crate_resource("self:resources/icons/moon.svg")}
        partly_day +: {svg: crate_resource("self:resources/icons/partly-day.svg")}
        partly_night +: {svg: crate_resource("self:resources/icons/partly-night.svg")}
        cloud +: {svg: crate_resource("self:resources/icons/cloud.svg")}
        drizzle +: {svg: crate_resource("self:resources/icons/drizzle.svg")}
        rain +: {svg: crate_resource("self:resources/icons/rain.svg")}
        snow +: {svg: crate_resource("self:resources/icons/snow.svg")}
        fog +: {svg: crate_resource("self:resources/icons/fog.svg")}
        thunder +: {svg: crate_resource("self:resources/icons/thunder.svg")}
    }
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawRangeBar {
    #[deref]
    draw_super: DrawQuad,
    #[live]
    lo: f32,
    #[live(1.0)]
    hi: f32,
    #[live]
    color_lo: Vec4f,
    #[live]
    color_hi: Vec4f,
    #[live(-1.0)]
    dot: f32,
    #[live]
    track: Vec4f,
}

#[derive(Script, ScriptHook, Widget)]
pub struct ForecastDays {
    #[uid]
    uid: WidgetUid,
    #[source]
    source: ScriptObjectRef,
    #[walk]
    walk: Walk,
    #[redraw]
    #[rust]
    area: Area,
    #[live]
    day_text: DrawText,
    #[live]
    chance_text: DrawText,
    #[live]
    low_text: DrawText,
    #[live]
    high_text: DrawText,
    #[live]
    line: DrawColor,
    #[live]
    bar: DrawRangeBar,
    #[live]
    sun: DrawSvg,
    #[live]
    moon: DrawSvg,
    #[live]
    partly_day: DrawSvg,
    #[live]
    partly_night: DrawSvg,
    #[live]
    cloud: DrawSvg,
    #[live]
    drizzle: DrawSvg,
    #[live]
    rain: DrawSvg,
    #[live]
    snow: DrawSvg,
    #[live]
    fog: DrawSvg,
    #[live]
    thunder: DrawSvg,
    #[rust]
    days: Vec<Day>,
    #[rust]
    observed: Option<f64>,
    #[rust]
    unit: TempUnit,
}

impl ForecastDays {
    pub fn set_days(&mut self, cx: &mut Cx, days: Vec<Day>, observed: Option<f64>, unit: TempUnit) {
        if days != self.days || observed != self.observed || unit != self.unit {
            self.days = days;
            self.observed = observed;
            self.unit = unit;
            self.redraw(cx);
        }
    }

    fn glyph(&mut self, kind: Glyph) -> &mut DrawSvg {
        match kind {
            Glyph::Sun => &mut self.sun,
            Glyph::Moon => &mut self.moon,
            Glyph::PartlyDay => &mut self.partly_day,
            Glyph::PartlyNight => &mut self.partly_night,
            Glyph::Cloud => &mut self.cloud,
            Glyph::Drizzle => &mut self.drizzle,
            Glyph::Rain => &mut self.rain,
            Glyph::Snow => &mut self.snow,
            Glyph::Fog => &mut self.fog,
            Glyph::Thunder => &mut self.thunder,
        }
    }
}

fn draw_text_at(text: &mut DrawText, cx: &mut Cx2d, x: f64, y: f64, h: f64, right_edge: Option<f64>, s: &str) {
    if let Some(run) = text.prepare_single_line_run(cx, s) {
        let ink = (run.ascender_in_lpxs - run.descender_in_lpxs) as f64;
        let x = right_edge.map(|e| e - run.width_in_lpxs as f64).unwrap_or(x);
        text.draw_abs(cx, dvec2(x, y + (h - ink) * 0.5), s);
    }
}

struct Columns {
    icon: Option<f64>,
    low_right: f64,
    bar_start: f64,
    bar_width: f64,
}

impl Columns {
    fn fit(width: f64, day_width: f64, low_width: f64, high_width: f64) -> Self {
        let bar_end = width - high_width - 8.0;
        let icon = (width * 0.30).min(82.0).max(day_width + 20.0);
        let show_icon = icon + 20.0 + low_width <= bar_end;
        let low_right = if show_icon { icon + 20.0 + low_width } else { day_width + 6.0 + low_width };
        let bar_start = low_right + 8.0;
        let room = bar_end - bar_start;
        Self {
            icon: show_icon.then_some(icon),
            low_right: if room >= 24.0 { low_right } else { bar_end },
            bar_start,
            bar_width: if room >= 24.0 { room } else { 0.0 },
        }
    }
}

impl Widget for ForecastDays {
    fn handle_event(&mut self, _cx: &mut Cx, _event: &Event, _scope: &mut Scope) {}

    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let rows = self.days.len().max(1) as f64;
        let walk = Walk { height: Size::Fixed(rows * ROW_H), ..walk };
        cx.begin_turtle(walk, Layout::default());
        let r = cx.turtle().rect();
        let w = r.size.x;
        let days = std::mem::take(&mut self.days);
        let domain = range_domain(&days, self.observed);
        let mut day_width = 0.0f64;
        let mut low_width = 0.0f64;
        let mut high_width = 0.0f64;
        let labels: Vec<_> = days.iter().enumerate().map(|(i, day)| {
            let name = if i == 0 && w >= 150.0 { "Today" } else if day.weekday.is_empty() { day.date.as_str() } else { day.weekday };
            let low = temp(day.low, self.unit);
            let high = temp(day.high, self.unit);
            let mut measure = |text: &DrawText, s: &str| text.prepare_single_line_run(cx, s).map_or(0.0, |run| run.width_in_lpxs as f64);
            day_width = day_width.max(measure(&self.day_text, name));
            low_width = low_width.max(measure(&self.low_text, &low));
            high_width = high_width.max(measure(&self.high_text, &high));
            (name, low, high)
        }).collect();
        let columns = Columns::fit(w, day_width, low_width, high_width);
        for (i, (day, (name, low, high))) in days.iter().zip(labels).enumerate() {
            let y = r.pos.y + i as f64 * ROW_H;
            draw_text_at(&mut self.day_text, cx, r.pos.x, y, ROW_H, None, name);
            if let (Some(center), Some(g)) = (columns.icon, day.code.and_then(|code| glyph(code, true))) {
                let chance = day.precip_chance.filter(|c| *c >= 1.0);
                let x = r.pos.x + center;
                let top = y + (ROW_H - if chance.is_some() { 36.0 } else { 22.0 }) * 0.5;
                self.glyph(g).draw_abs(cx, Rect { pos: dvec2(x - 11.0, top), size: dvec2(22.0, 22.0) });
                if let Some(c) = chance {
                    let text = format!("{}%", c.round() as i64);
                    if let Some(run) = self.chance_text.prepare_single_line_run(cx, &text) {
                        let ink = (run.ascender_in_lpxs - run.descender_in_lpxs) as f64;
                        self.chance_text.draw_abs(cx, dvec2(x - run.width_in_lpxs as f64 * 0.5, top + 30.0 - ink * 0.5), &text);
                    }
                }
            }
            draw_text_at(&mut self.low_text, cx, 0.0, y, ROW_H, Some(r.pos.x + columns.low_right), &low);
            draw_text_at(&mut self.high_text, cx, 0.0, y, ROW_H, Some(r.pos.x + w), &high);
            // The range bar: only the coloured segment needs both ends.
            let (lo, hi) = (day.low, day.high);
            let (lo_f, hi_f) = match (lo, hi) {
                (Some(lo), Some(hi)) => (range_fraction(lo, domain), range_fraction(hi, domain)),
                _ => (-1.0, -1.0),
            };
            self.bar.lo = lo_f as f32;
            self.bar.hi = hi_f as f32;
            self.bar.color_lo = range_color(lo.unwrap_or(domain.0));
            self.bar.color_hi = range_color(hi.unwrap_or(domain.1));
            self.bar.dot = if i == 0 { self.observed.map(|t| range_fraction(t, domain) as f32).unwrap_or(-1.0) } else { -1.0 };
            if lo_f < 0.0 {
                // Missing endpoint: the track alone.
                self.bar.lo = 0.0;
                self.bar.hi = 0.0;
                self.bar.color_lo = self.bar.track;
                self.bar.color_hi = self.bar.track;
            }
            if columns.bar_width > 0.0 {
                self.bar.draw_abs(cx, Rect { pos: dvec2(r.pos.x + columns.bar_start, y + (ROW_H - 8.0) * 0.5), size: dvec2(columns.bar_width, 8.0) });
            }
            if i + 1 < days.len() {
                self.line.draw_abs(cx, Rect { pos: dvec2(r.pos.x, y + ROW_H - 0.5), size: dvec2(w, 0.5) });
            }
        }
        self.days = days;
        cx.end_turtle_with_area(&mut self.area);
        DrawStep::done()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_rows_reserve_both_temperature_slots() {
        for width in [180.0, 240.0, 276.0, 336.0] {
            let columns = Columns::fit(width, 50.0, 42.0, 46.0);
            assert!(columns.low_right - 42.0 >= 50.0);
            assert!(columns.low_right + 8.0 <= width - 46.0);
            if let Some(icon) = columns.icon {
                assert!(icon - 20.0 >= 50.0 && icon + 20.0 <= columns.low_right - 42.0);
            }
            if width >= 240.0 {
                assert!(columns.icon.is_some() && columns.bar_width >= 24.0);
                assert!(columns.bar_start >= columns.low_right + 8.0);
                assert!(columns.bar_start + columns.bar_width <= width - 46.0 - 8.0);
            }
        }
    }
}
