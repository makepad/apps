//! The bench's own widgets: a table that draws only the rows in view, and the decoded frames on
//! the time axis of the signals above them.
use super::*;
use crate::{desktop_theme::Ink, protocols::Kind};

script_mod! {
    use mod.prelude.widgets_internal.*
    use mod.widgets.*

    mod.widgets.DsoDeskTable = set_type_default() do #(DsoDeskTable::register_widget(vm)){
        width: Fill height: Fill
        draw_text +: {text_style: theme.font_code{font_size: 8.75}}
    }
    mod.widgets.DsoDeskPackets = set_type_default() do #(DsoDeskPackets::register_widget(vm)){
        width: Fill height: Fill
        draw_text +: {text_style: theme.font_code{font_size: 8.75}}
    }
}

const HEADER: f64 = 21.;
const ROW: f64 = 22.;
const EDGE: f64 = 12.;

/// The title and width of a column. Those without a width share what is left.
pub(crate) type Column = (&'static str, f64);

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Cell { pub text: String, pub ink: Ink }

pub(crate) fn cell(text: impl Into<String>, ink: Ink) -> Cell { Cell { text: text.into(), ink } }

#[derive(Script, ScriptHook, Widget)]
pub struct DsoDeskTable {
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[redraw] #[live] draw_rect: DrawColor,
    #[live] draw_text: DrawText,
    #[area] #[rust] area: Area,
    #[rust] columns: &'static [Column],
    #[rust] rows: Vec<Vec<Cell>>,
    #[rust] empty: String,
    /// The distance to the last row. The table stays at its end while new rows arrive.
    #[rust] above_end: f64,
    /// Starts at the first row instead of the last.
    #[rust] from_top: bool,
}

impl DsoDeskTable {
    pub(crate) fn show(&mut self, cx: &mut Cx, columns: &'static [Column], rows: Vec<Vec<Cell>>, from_top: bool, empty: &str) {
        if self.columns == columns && self.rows == rows && self.empty == empty { return; }
        if self.from_top != from_top || self.columns != columns { self.above_end = if from_top { f64::MAX } else { 0. }; }
        (self.columns, self.rows, self.from_top) = (columns, rows, from_top);
        self.empty.clear();
        self.empty.push_str(empty);
        self.area.redraw(cx);
    }

    fn range(&self, view: f64) -> f64 { (self.rows.len() as f64 * ROW - view).max(0.) }

    fn width(columns: &[Column], index: usize, room: f64) -> f64 {
        let fixed: f64 = columns.iter().map(|c| c.1).sum();
        let shares = columns.iter().filter(|c| c.1 == 0.).count().max(1);
        if columns[index].1 > 0. { columns[index].1 } else { ((room - fixed) / shares as f64).max(20.) }
    }

    fn line(&mut self, cx: &mut Cx2d, at: Vec2d, room: f64, glyph: f64, theme: display_appearance::Theme, cells: impl Iterator<Item = (Ink, String)>) {
        let mut x = at.x;
        for (i, (ink, text)) in cells.enumerate().take(self.columns.len()) {
            let width = Self::width(self.columns, i, room);
            self.draw_text.color = ink.color(theme);
            self.draw_text.draw_abs(cx, dvec2(x, at.y), &shortened(&text, ((width - 6.) / glyph) as usize));
            x += width;
        }
    }
}

/// The text, or its start and an ellipsis when it has more than `most` characters.
fn shortened(text: &str, most: usize) -> std::borrow::Cow<'_, str> {
    match text.char_indices().nth(most) {
        Some(_) => text.chars().take(most.saturating_sub(1)).chain(['…']).collect::<String>().into(),
        None => text.into(),
    }
}

/// The width of a character of the code font.
fn glyph_width(text: &DrawText, cx: &mut Cx2d) -> f64 { plot::DsoPlot::text_width(text, cx, "0000000000") / 10. }

impl Widget for DsoDeskTable {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        if let Hit::FingerScroll(e) = event.hits(cx, self.area) {
            let range = self.range(self.area.rect(cx).size.y - HEADER);
            let to = (self.above_end.min(range) - e.scroll.y).clamp(0., range);
            if to != self.above_end { self.above_end = to; self.area.redraw(cx); }
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        cx.begin_turtle(walk, Layout { clip_x: true, clip_y: true, ..Layout::default() });
        let rect = cx.turtle().rect();
        let Some(theme) = cx.get_global_ref::<Instrument>().map(|s| s.theme) else { cx.end_turtle_with_area(&mut self.area); return DrawStep::done() };
        let room = rect.size.x - 2. * EDGE;
        let glyph = glyph_width(&self.draw_text, cx).max(1.);
        let view = (rect.size.y - HEADER).max(0.);
        let first_y = rect.pos.y + HEADER - (self.range(view) - self.above_end.min(self.range(view)));
        let first = ((rect.pos.y + HEADER - first_y) / ROW) as usize;
        let last = (first + (view / ROW) as usize + 2).min(self.rows.len());
        let rows = std::mem::take(&mut self.rows);
        // The rows have a clip of their own, which keeps one that is partly scrolled out off the header.
        cx.begin_turtle(Walk::abs_rect(Rect { pos: rect.pos + dvec2(0., HEADER), size: dvec2(rect.size.x, view) }), Layout { clip_x: true, clip_y: true, ..Layout::default() });
        for i in first..last {
            let y = first_y + i as f64 * ROW;
            if i % 2 == 1 {
                self.draw_rect.color = Ink::Well.color(theme);
                self.draw_rect.draw_abs(cx, Rect { pos: dvec2(rect.pos.x, y), size: dvec2(rect.size.x, ROW) });
            }
            self.line(cx, dvec2(rect.pos.x + EDGE, y + 5.), room, glyph, theme, rows[i].iter().map(|c| (c.ink, c.text.clone())));
        }
        if rows.is_empty() && !self.empty.is_empty() {
            self.draw_text.color = Ink::Muted.color(theme);
            let text = std::mem::take(&mut self.empty);
            self.draw_text.draw_abs(cx, rect.pos + dvec2(EDGE, HEADER + 8.), &text);
            self.empty = text;
        }
        self.rows = rows;
        cx.end_turtle();
        self.draw_rect.color = Ink::Well.color(theme);
        self.draw_rect.draw_abs(cx, Rect { pos: rect.pos, size: dvec2(rect.size.x, HEADER) });
        self.draw_rect.color = Ink::Rule.color(theme);
        self.draw_rect.draw_abs(cx, Rect { pos: rect.pos + dvec2(0., HEADER - 1.), size: dvec2(rect.size.x, 1.) });
        let titles = self.columns;
        self.line(cx, rect.pos + dvec2(EDGE, 4.5), room, glyph, theme, titles.iter().map(|c| (Ink::Muted, c.0.to_owned())));
        cx.end_turtle_with_area(&mut self.area);
        DrawStep::done()
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct DsoDeskPackets {
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[redraw] #[live] draw_rect: DrawColor,
    #[live] draw_text: DrawText,
    #[area] #[rust] area: Area,
}

fn packet_ink(event: &protocols::Event) -> Ink {
    if !event.error.is_empty() || event.ack == Some(false) { return Ink::Bad; }
    match event.kind {
        Kind::Start | Kind::Restart => Ink::Good,
        Kind::Stop => Ink::Warn,
        Kind::AddressRead | Kind::AddressWrite | Kind::Command | Kind::Id => Ink::Accent,
        _ => Ink::Lead(desktop_theme::LOGIC),
    }
}

impl Widget for DsoDeskPackets {
    fn handle_event(&mut self, _cx: &mut Cx, _event: &Event, _scope: &mut Scope) {}

    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        cx.begin_turtle(walk, Layout { clip_x: true, clip_y: true, ..Layout::default() });
        let rect = cx.turtle().rect();
        let Some(s) = cx.get_global_ref::<Instrument>() else { cx.end_turtle_with_area(&mut self.area); return DrawStep::done() };
        let (theme, table, message) = (s.theme, s.bus.table.clone(), s.bus.message.clone());
        let window = s.snapshot.as_ref().and_then(|s| s.setup.horizontal).filter(|(scale, _)| *scale > 0.);
        let glyph = glyph_width(&self.draw_text, cx).max(1.);
        self.draw_rect.color = Ink::Rule.color(theme);
        for division in 1..10 {
            let x = rect.pos.x + rect.size.x * f64::from(division) / 10.;
            self.draw_rect.draw_abs(cx, Rect { pos: dvec2(x, rect.pos.y), size: dvec2(1., rect.size.y) });
        }
        let events = table.as_ref().map_or(&[][..], |r| r.events());
        if let Some(record) = table.as_ref().filter(|_| !events.is_empty()) {
            let (scale, delay) = window.unwrap_or((record.time(record.bus.len()) - record.bus.t0, record.bus.t0));
            let (start, span) = if window.is_some() { (delay - 5. * scale, 10. * scale) } else { (delay, scale) };
            let lanes = record.config.protocol.spec().lanes.len().max(1) as f64;
            let height = ((rect.size.y - 8.) / lanes).max(4.);
            let place = |sample: usize| rect.pos.x + (record.time(sample) - start) / span * rect.size.x;
            // Frames narrower than a column share the last one drawn there.
            let mut drawn = [f64::MIN; 16];
            for event in events {
                let (x0, x1) = (place(event.start).max(rect.pos.x), place(event.end + 1).min(rect.pos.x + rect.size.x));
                let lane = usize::from(event.lane).min(15);
                if x1 <= x0 || x1 < drawn[lane] + 1. { continue; }
                drawn[lane] = x1;
                let body = Rect { pos: dvec2(x0, rect.pos.y + 4. + height * lane as f64), size: dvec2((x1 - x0 - 1.).max(1.), height - 2.) };
                let ink = packet_ink(event).color(theme);
                self.draw_rect.color = ink;
                self.draw_rect.draw_abs(cx, body);
                if body.size.x < 5. { continue; }
                self.draw_rect.color = Ink::Tile.color(theme);
                self.draw_rect.draw_abs(cx, Rect { pos: body.pos + dvec2(1., 1.), size: body.size - dvec2(2., 2.) });
                let text = event.short_text();
                let width = glyph * text.chars().count() as f64;
                if width + 4. > body.size.x { continue; }
                self.draw_text.color = ink;
                self.draw_text.draw_abs(cx, body.pos + dvec2((body.size.x - width) * 0.5, body.size.y * 0.5 - 6.), &text);
            }
        } else {
            self.draw_text.color = Ink::Muted.color(theme);
            let text = if message.is_empty() { "Waiting for bus traffic" } else { &message };
            self.draw_text.draw_abs(cx, rect.pos + dvec2(EDGE, rect.size.y * 0.5 - 6.), text);
        }
        cx.end_turtle_with_area(&mut self.area);
        DrawStep::done()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_share_the_room_and_long_text_ends_in_an_ellipsis() {
        const COLUMNS: [Column; 4] = [("#", 40.), ("A", 0.), ("B", 0.), ("C", 60.)];
        let widths = [0, 1, 2, 3].map(|i| DsoDeskTable::width(&COLUMNS, i, 300.));
        assert_eq!(widths, [40., 100., 100., 60.]);
        assert_eq!(shortened("0x3C  0x00", 8), "0x3C  0…");
        assert_eq!(shortened("µs", 2), "µs");
    }
}
