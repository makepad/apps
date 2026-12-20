//! Present-day civil time for a small offline city catalogue.
use makepad_civil_time::{self as civil, from_ymd, weekday};
use makepad_widgets::*;
use crate::digits::draw_line;

#[derive(Clone, Copy)]
enum Rules { Fixed, Europe, NorthAmerica, EasternAustralia }

struct City(&'static str, i32, Rules);

use Rules::*;

const CITIES: &[City] = &[
    City("Amsterdam", 60, Europe),
    City("Bangkok", 420, Fixed),
    City("Berlin", 60, Europe),
    City("Chicago", -360, NorthAmerica),
    City("Delhi", 330, Fixed),
    City("Denver", -420, NorthAmerica),
    City("Dubai", 240, Fixed),
    City("Hong Kong", 480, Fixed),
    City("Honolulu", -600, Fixed),
    City("Kathmandu", 345, Fixed),
    City("London", 0, Europe),
    City("Los Angeles", -480, NorthAmerica),
    City("Mexico City", -360, Fixed),
    City("Nairobi", 180, Fixed),
    City("New York", -300, NorthAmerica),
    City("Paris", 60, Europe),
    City("São Paulo", -180, Fixed),
    City("Seoul", 540, Fixed),
    City("Singapore", 480, Fixed),
    City("Sydney", 600, EasternAustralia),
    City("Tokyo", 540, Fixed),
    City("Toronto", -300, NorthAmerica),
    City("UTC", 0, Fixed),
];

impl City {
    fn offset(&self, now: i64) -> i32 {
        let year = civil::utc(now).year;
        let sunday = |month, first, hour| {
            let start = from_ymd(year, month, first);
            let day = start + (6 - weekday(start)) as i32;
            day as i64 * 86400 + hour as i64 * 3600
        };
        let standard = now + self.1 as i64 * 60;
        let dst = match self.2 {
            Fixed => false,
            Europe => now >= sunday(3, 25, 1) && now < sunday(10, 25, 1),
            NorthAmerica => standard >= sunday(3, 8, 2) && standard < sunday(11, 1, 1),
            EasternAustralia => standard >= sunday(10, 1, 2) || standard < sunday(4, 1, 2),
        };
        self.1 + if dst { 60 } else { 0 }
    }

    fn row(&self, now: i64, local_day: i32) -> Row {
        let offset = self.offset(now);
        let date = civil::utc(now + offset as i64 * 60);
        let day = match date.day_number() - local_day {
            -1 => "Yesterday",
            0 => "Today",
            1 => "Tomorrow",
            _ => civil::weekday_name(date.weekday()),
        };
        let sign = if offset < 0 { '−' } else { '+' };
        let caption = format!("{day} · UTC{sign}{:02}:{:02}", offset.abs() / 60, offset.abs() % 60);
        Row { city: self.0, caption, time: date.hm() }
    }
}

struct Row {
    city: &'static str,
    caption: String,
    time: String,
}

script_mod! {
    use mod.prelude.widgets_internal.*
    mod.widgets.WorldList = set_type_default() do #(WorldList::register_widget(vm)){
        width: Fill height: Fit
        name +: {text_style: theme.font_bold{font_size: 12} color: theme.color_text}
        detail +: {text_style: theme.font_regular{font_size: 10} color: theme.color_text}
        time +: {text_style: theme.font_regular{font_size: 18} color: theme.color_text}
        line +: {color: theme.color_text_disabled}
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct WorldList {
    #[uid] uid: WidgetUid,
    #[source] source: ScriptObjectRef,
    #[walk] walk: Walk,
    #[redraw] #[rust] area: Area,
    #[live] name: DrawText,
    #[live] detail: DrawText,
    #[live] time: DrawText,
    #[live] line: DrawColor,
    #[rust] rows: Vec<Row>,
}

impl WorldList {
    pub fn update(&mut self, cx: &mut Cx, now: i64, query: &str) {
        let local = civil::local_or_utc(now).day_number();
        let key = |s: &str| s.trim().to_lowercase().replace('ã', "a");
        let query = key(query);
        self.rows = CITIES.iter().filter(|c| key(c.0).contains(&query)).map(|c| c.row(now, local)).collect();
        self.redraw(cx);
    }
}

impl Widget for WorldList {
    fn handle_event(&mut self, _cx: &mut Cx, _event: &Event, _scope: &mut Scope) {}

    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, mut walk: Walk) -> DrawStep {
        const ROW: f64 = 64.0;
        walk.height = Size::Fixed(self.rows.len().max(1) as f64 * ROW);
        cx.begin_turtle(walk, Layout::default());
        let r = cx.turtle().rect();
        let (lo, hi) = cx.turtle_ancestor_clip();
        if self.rows.is_empty() {
            draw_line(&mut self.detail, cx, r, 0.0, "No matching cities");
        }
        let ink = self.detail.color;
        self.detail.color = vec4(ink.x, ink.y, ink.z, 0.72);
        let from = ((lo.y - r.pos.y) / ROW).floor() as usize;
        let to = ((hi.y - r.pos.y) / ROW).ceil() as usize;
        for i in from..to.min(self.rows.len()) {
            let row = &self.rows[i];
            let y = r.pos.y + i as f64 * ROW;
            let col = (r.size.x - 84.0).max(0.0);
            let slot = |x, top, w, h| Rect { pos: dvec2(r.pos.x + x, y + top), size: dvec2(w, h) };
            draw_line(&mut self.name, cx, slot(0.0, 9.0, col, 24.0), 0.0, row.city);
            draw_line(&mut self.detail, cx, slot(0.0, 33.0, col, 22.0), 0.0, &row.caption);
            draw_line(&mut self.time, cx, slot(col, 0.0, 84.0, ROW), 1.0, &row.time);
            self.line.draw_abs(cx, Rect { pos: dvec2(r.pos.x, y + ROW - 0.5), size: dvec2(r.size.x, 0.5) });
        }
        self.detail.color = ink;
        cx.end_turtle_with_area(&mut self.area);
        DrawStep::done()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_follow_transition_instants_in_both_hemispheres() {
        let march = from_ymd(2026, 3, 8) as i64 * 86400 + 7 * 3600;
        let ny = City("New York", -300, NorthAmerica);
        assert_eq!((ny.offset(march - 1), ny.offset(march)), (-300, -240));
        let winter = from_ymd(2026, 1, 1) as i64 * 86400;
        let summer = from_ymd(2026, 7, 1) as i64 * 86400;
        let sydney = City("Sydney", 600, EasternAustralia);
        let london = City("London", 0, Europe);
        assert_eq!((sydney.offset(winter), sydney.offset(summer)), (660, 600));
        assert_eq!((london.offset(winter), london.offset(summer)), (0, 60));
        let row = City("Delhi", 330, Fixed).row(20 * 3600, 0);
        assert_eq!(row.time, "01:30");
        assert_eq!(row.caption, "Tomorrow · UTC+05:30");
    }
}
