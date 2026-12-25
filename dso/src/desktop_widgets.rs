//! The bench's own widgets: another live view beside the scope, what lies over the signals and
//! takes the mouse there, a table that draws only the rows in view, and the decoded frames on the
//! time axis of the signals above them.
use super::*;
use crate::{desktop_mode::{Bar, Flag, Grip, Show}, desktop_theme::Ink, event::DigitId, protocols::Kind};

script_mod! {
    use mod.prelude.widgets_internal.*
    use mod.widgets.*

    mod.widgets.DsoBenchPane = set_type_default() do #(DsoBenchPane::register_widget(vm)){
        width: Fill height: Fill
        plot: DsoPlot{on_surface: true}
    }
    mod.widgets.DsoBenchSurface = set_type_default() do #(DsoBenchSurface::register_widget(vm)){
        width: Fill height: Fill
        draw_text +: {text_style: theme.font_code{font_size: 9.0}}
        draw_bold +: {text_style: theme.font_bold{font_size: 8.5}}
        draw_tag +: {
            pixel: fn(){
                let sdf = Sdf2d.viewport_px(self.pos * self.rect_size, self.draw_pass.dpi_factor)
                sdf.box(0.0, 0.0, self.rect_size.x, self.rect_size.y, 4.0)
                sdf.fill(self.color)
                return sdf.result
            }
        }
        // Flags point at the picture: from the left side, from the right side and from the top.
        draw_left +: {
            pixel: fn(){
                let size = self.rect_size
                let sdf = Sdf2d.viewport_px(self.pos * size, self.draw_pass.dpi_factor)
                sdf.move_to(0.0, 0.0)
                sdf.line_to(size.x - 7.0, 0.0)
                sdf.line_to(size.x, size.y * 0.5)
                sdf.line_to(size.x - 7.0, size.y)
                sdf.line_to(0.0, size.y)
                sdf.close_path()
                sdf.fill(self.color)
                return sdf.result
            }
        }
        draw_right +: {
            pixel: fn(){
                let size = self.rect_size
                let sdf = Sdf2d.viewport_px(self.pos * size, self.draw_pass.dpi_factor)
                sdf.move_to(7.0, 0.0)
                sdf.line_to(size.x, 0.0)
                sdf.line_to(size.x, size.y)
                sdf.line_to(7.0, size.y)
                sdf.line_to(0.0, size.y * 0.5)
                sdf.close_path()
                sdf.fill(self.color)
                return sdf.result
            }
        }
        draw_top +: {
            pixel: fn(){
                let size = self.rect_size
                let sdf = Sdf2d.viewport_px(self.pos * size, self.draw_pass.dpi_factor)
                sdf.move_to(0.0, 0.0)
                sdf.line_to(size.x, 0.0)
                sdf.line_to(size.x * 0.5, size.y)
                sdf.close_path()
                sdf.fill(self.color)
                return sdf.result
            }
        }
    }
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

/// A live view beside the scope, or in a card.
#[derive(Script, ScriptHook, Widget)]
pub struct DsoBenchPane {
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[redraw] #[rust] area: Area,
    #[live] pub plot: WidgetRef,
    #[rust] show: Option<Show>,
}

impl DsoBenchPane {
    pub(crate) fn show(&mut self, cx: &mut Cx, show: Option<Show>) {
        if self.show == show { return; }
        self.show = show;
        self.area.redraw(cx);
    }
}

impl Widget for DsoBenchPane {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) { if self.show.is_some() { self.plot.handle_event(cx, event, scope); } }

    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        cx.begin_turtle(walk, Layout::default());
        if let (Some(show), Some(mut plot)) = (self.show, self.plot.borrow_mut::<plot::DsoPlot>()) { plot.draw_bench_pane(cx, Walk::fill(), show); }
        cx.end_turtle_with_area(&mut self.area);
        DrawStep::done()
    }
}

/// A stretch of a time axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TimePane { pub rect: Rect, pub middle: f64, pub span: f64 }

impl TimePane {
    pub(crate) fn x(self, time: f64) -> f64 { self.rect.pos.x + (0.5 + (time - self.middle) / self.span) * self.rect.size.x }
    pub(crate) fn time(self, x: f64) -> f64 { self.middle + ((x - self.rect.pos.x) / self.rect.size.x - 0.5) * self.span }
    fn shows(self, time: f64) -> bool { (time - self.middle).abs() <= 0.5 * self.span }
}

/// What lies over the signals.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Scene {
    pub theme: display_appearance::Theme,
    /// The panes that share the time cursors, from the top.
    pub panes: Vec<TimePane>,
    pub times: Option<[f64; 2]>,
    /// The panes whose picture the mouse moves.
    pub moved: Vec<Rect>,
    /// The pane with the voltage cursors, their shares of its height, and the names of all three values.
    pub volts: Option<(Rect, [f64; 2], [String; 3])>,
    pub flags: Vec<Flag>,
    pub bars: Vec<Bar>,
    /// Other controls over or beside the signals, which take their own mouse.
    pub holes: Vec<Rect>,
}

/// The mouse or a finger on the signals.
#[derive(Clone, Debug, Default)]
pub(crate) enum SurfaceAction {
    #[default]
    None,
    Down { at: Vec2d, digit: DigitId },
    Move { at: Vec2d, digit: DigitId },
    Up { at: Vec2d, digit: DigitId, cancelled: bool },
    Over { at: Vec2d },
    Scroll { at: Vec2d, delta: f64, upright: bool },
}

#[derive(Script, ScriptHook, Widget)]
pub struct DsoBenchSurface {
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[redraw] #[live] draw_rect: DrawColor,
    #[live] draw_text: DrawText,
    #[live] draw_bold: DrawText,
    #[live] draw_tag: DrawColor,
    #[live] draw_left: DrawColor,
    #[live] draw_right: DrawColor,
    #[live] draw_top: DrawColor,
    #[area] #[rust] area: Area,
    #[rust] scene: Scene,
}

/// The height of the names of the cursors, and of the box with what lies between them.
const TAG: f64 = 17.;
const PILL: f64 = 24.;

fn pill_place(about: Rect, size: Vec2d, room: Rect) -> Vec2d {
    const AWAY: f64 = 6.;
    let (from, to) = (room.pos + dvec2(AWAY, 4.), room.pos + room.size - size - dvec2(AWAY, 4.));
    let (right, left) = (about.pos.x + about.size.x + AWAY, about.pos.x - AWAY - size.x);
    let (x, y) = if right <= to.x { (right, about.pos.y) } else if left >= from.x { (left, about.pos.y) }
        else { (about.center().x - size.x * 0.5, about.pos.y - size.y - AWAY) };
    dvec2(x.min(to.x).max(from.x), y.min(to.y).max(from.y))
}

impl DsoBenchSurface {
    pub(crate) fn show(&mut self, cx: &mut Cx, scene: Scene) {
        if self.scene == scene { return; }
        self.scene = scene;
        self.area.redraw(cx);
    }

    fn dashes(&mut self, cx: &mut Cx2d, from: Vec2d, to: Vec2d, ink: Vec4f) {
        let pixel = 1. / cx.current_dpi_factor().max(1.);
        self.draw_rect.color = ink;
        let upright = from.x == to.x;
        let length = if upright { to.y - from.y } else { to.x - from.x };
        for n in 0..(length / 7.).ceil().max(0.) as usize {
            let start = n as f64 * 7.;
            let run = (length - start).min(4.);
            let (pos, size) = if upright { (dvec2(from.x, from.y + start), dvec2(pixel.max(1.), run)) } else { (dvec2(from.x + start, from.y), dvec2(run, pixel.max(1.))) };
            self.draw_rect.draw_abs(cx, Rect { pos, size });
        }
    }

    fn tag(&mut self, cx: &mut Cx2d, middle: Vec2d, text: &str, ink: Vec4f, on: Vec4f) {
        let width = plot::DsoPlot::text_width(&self.draw_bold, cx, text);
        let size = dvec2(width + 10., TAG);
        self.draw_tag.color = ink;
        self.draw_tag.draw_abs(cx, Rect { pos: middle - size * 0.5, size });
        self.draw_bold.color = on;
        self.draw_bold.draw_abs(cx, middle - dvec2(width * 0.5, 5.5), text);
    }

    /// A box with a value for each name beside what it is about: at the right of it, else at the
    /// left, else above.
    fn pill(&mut self, cx: &mut Cx2d, about: Rect, room: Rect, parts: &[(&str, String)]) {
        let theme = self.scene.theme;
        let widths: Vec<_> = parts.iter().map(|(name, value)| (plot::DsoPlot::text_width(&self.draw_text, cx, name) + 6., plot::DsoPlot::text_width(&self.draw_text, cx, value))).collect();
        let size = dvec2(widths.iter().map(|w| w.0 + w.1 + 16.).sum::<f64>() + 4., PILL);
        let pos = pill_place(about, size, room);
        self.draw_tag.color = Ink::Accent.color(theme);
        self.draw_tag.draw_abs(cx, Rect { pos, size });
        self.draw_tag.color = Ink::Panel.color(theme);
        self.draw_tag.draw_abs(cx, Rect { pos: pos + dvec2(1., 1.), size: size - dvec2(2., 2.) });
        let mut x = pos.x + 10.;
        for (i, ((name, value), (name_width, value_width))) in parts.iter().zip(widths).enumerate() {
            if i > 0 {
                self.draw_tag.color = Ink::Rim.color(theme);
                self.draw_tag.draw_abs(cx, Rect { pos: dvec2(x - 8.5, pos.y + 6.), size: dvec2(1., PILL - 12.) });
            }
            self.draw_text.color = Ink::Muted.color(theme);
            self.draw_text.draw_abs(cx, dvec2(x, pos.y + 6.5), name);
            self.draw_text.color = Ink::Plain.color(theme);
            self.draw_text.draw_abs(cx, dvec2(x + name_width, pos.y + 6.5), value);
            x += name_width + value_width + 16.;
        }
    }
}

impl Widget for DsoBenchSurface {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        let holes = &self.scene.holes;
        let open = |pos: Vec2d| !holes.iter().any(|hole| hole.contains(pos));
        if let Event::Scroll(e) = event {
            if !e.handled_x.get() && !e.handled_y.get() && self.area.rect(cx).contains(e.abs) && open(e.abs) {
                e.handled_x.set(true);
                e.handled_y.set(true);
                let delta = if e.scroll.y != 0. { e.scroll.y } else { e.scroll.x };
                // A mouse that counts whole notches gives them as they are.
                let notches = if e.is_mouse && delta.abs() < 2. { delta.signum() } else { delta / if e.is_mouse { 32. } else { 48. } };
                cx.widget_action(self.uid, SurfaceAction::Scroll { at: e.abs, delta: if delta == 0. { 0. } else { notches }, upright: e.modifiers.shift });
            }
            return;
        }
        let action = match event.hits_with_test(cx, self.area, |pos, rect, _| rect.contains(pos) && open(pos) && self.scene.takes(pos)) {
            Hit::FingerDown(e) if e.is_primary_hit() => SurfaceAction::Down { at: e.abs, digit: e.digit_id },
            Hit::FingerMove(e) => SurfaceAction::Move { at: e.abs, digit: e.digit_id },
            Hit::FingerUp(e) => SurfaceAction::Up { at: e.abs, digit: e.digit_id, cancelled: e.cancelled },
            Hit::FingerHoverIn(e) | Hit::FingerHoverOver(e) => SurfaceAction::Over { at: e.abs },
            _ => return,
        };
        cx.widget_action(self.uid, action);
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        cx.begin_turtle(walk, Layout { clip_x: true, clip_y: true, ..Layout::default() });
        let scene = std::mem::take(&mut self.scene);
        let theme = scene.theme;
        self.scene.theme = theme;
        let (accent, on_accent) = (Ink::Accent.color(theme), Ink::OnAccent.color(theme));
        for bar in &scene.bars {
            // Where two bars cross, each has its handle beside the crossing.
            let crossed = scene.bars.iter().any(|other| other.upright != bar.upright && {
                let both = other.rect.clip((bar.rect.pos, bar.rect.pos + bar.rect.size));
                both.size.x > 0. && both.size.y > 0.
            });
            let middle = bar.rect.pos + bar.rect.size * if !crossed { dvec2(0.5, 0.5) } else if bar.upright { dvec2(0.5, 0.25) } else { dvec2(0.25, 0.5) };
            let size = if bar.upright { dvec2(4., 42.) } else { dvec2(42., 4.) };
            self.draw_tag.color = Ink::Rim.color(theme);
            self.draw_tag.draw_abs(cx, Rect { pos: middle - size * 0.5, size });
        }
        if let (Some(times), Some(first)) = (scene.times, scene.panes.first().copied()) {
            for pane in &scene.panes {
                for time in times.into_iter().filter(|t| pane.shows(*t)) {
                    let x = pane.x(time).round();
                    self.dashes(cx, dvec2(x, pane.rect.pos.y), dvec2(x, pane.rect.pos.y + pane.rect.size.y), accent);
                }
            }
            if times.into_iter().any(|t| first.shows(t)) {
                let y = first.rect.pos.y + first.rect.size.y - 34.;
                let ends = times.map(|t| first.x(t).clamp(first.rect.pos.x + 14., first.rect.pos.x + first.rect.size.x - 14.));
                self.draw_rect.color = accent;
                self.draw_rect.draw_abs(cx, Rect { pos: dvec2(ends[0].min(ends[1]), y - 0.5), size: dvec2((ends[1] - ends[0]).abs(), 1.) });
                for (i, x) in ends.into_iter().enumerate().filter(|(i, _)| first.shows(times[*i])) { self.tag(cx, dvec2(x, y), ["T1", "T2"][i], accent, on_accent); }
                let delta = (times[1] - times[0]).abs();
                let mut parts = vec![("ΔT", seconds(delta, 4))];
                if delta > 0. { parts.push(("1/ΔT", conditioning::hertz(1. / delta))); }
                let (left, right) = (ends[0].min(ends[1]) - 12., ends[0].max(ends[1]) + 12.);
                self.pill(cx, Rect { pos: dvec2(left, y - PILL * 0.5), size: dvec2(right - left, PILL) }, first.rect, &parts);
            }
        }
        if let Some((pane, shares, [one, two, between])) = &scene.volts {
            let (warm, right) = (Ink::Warn.color(theme), pane.pos.x + pane.size.x - 62.);
            let heights = shares.map(|share| (pane.pos.y + pane.size.y * share).round());
            for y in heights { self.dashes(cx, dvec2(pane.pos.x, y), dvec2(pane.pos.x + pane.size.x, y), warm); }
            for (i, y) in heights.into_iter().enumerate() {
                self.tag(cx, dvec2(right, y.clamp(pane.pos.y + TAG * 0.5, pane.pos.y + pane.size.y - TAG * 0.5)), ["V1", "V2"][i], warm, on_accent);
            }
            // The tags leave no room at their right.
            self.pill(cx, Rect { pos: dvec2(right - 80., (heights[0] + heights[1] - PILL) * 0.5), size: dvec2(pane.size.x, PILL) }, *pane, &[("V1", one.clone()), ("V2", two.clone()), ("ΔV", between.clone())]);
        }
        for flag in &scene.flags {
            let (draw, text, at) = match flag.grip {
                Grip::Offset(ch) => (&mut self.draw_left, ["1", "2", "3", "4"][ch.index()], dvec2(6., 3.)),
                Grip::Level { .. } => (&mut self.draw_right, "T", dvec2(11., 3.)),
                _ => (&mut self.draw_top, "", Vec2d::default()),
            };
            draw.color = flag.ink;
            draw.draw_abs(cx, flag.rect);
            self.draw_bold.color = on_accent;
            if !text.is_empty() { self.draw_bold.draw_abs(cx, flag.rect.pos + at, text); }
        }
        self.scene = scene;
        cx.end_turtle_with_area(&mut self.area);
        DrawStep::done()
    }
}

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
    /// The row that was clicked last.
    #[rust] chosen: Option<usize>,
}

/// What was done to the table.
#[derive(Clone, Debug, Default)]
pub(crate) enum DeskTableAction { #[default] None, Row(usize) }

impl DsoDeskTable {
    pub(crate) fn show(&mut self, cx: &mut Cx, columns: &'static [Column], rows: Vec<Vec<Cell>>, empty: &str) {
        if self.columns == columns && self.rows == rows && self.empty == empty { return; }
        // New rows push the chosen one away from its place.
        if self.rows != rows { self.chosen = None; }
        (self.columns, self.rows) = (columns, rows);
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
pub(crate) fn glyph_width(text: &DrawText, cx: &mut Cx2d) -> f64 { plot::DsoPlot::text_width(text, cx, "0000000000") / 10. }

impl Widget for DsoDeskTable {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        let rect = self.area.rect(cx);
        let view = rect.size.y - HEADER;
        let range = self.range(view);
        match event.hits(cx, self.area) {
            Hit::FingerScroll(e) => {
                let to = (self.above_end.min(range) - e.scroll.y).clamp(0., range);
                if to != self.above_end { self.above_end = to; self.area.redraw(cx); }
            }
            Hit::FingerHoverIn(_) => cx.set_cursor(MouseCursor::Hand),
            Hit::FingerUp(e) if e.is_over && e.was_tap() => {
                let y = e.abs.y - rect.pos.y - HEADER;
                let row = ((y + range - self.above_end.min(range)) / ROW) as usize;
                if y >= 0. && row < self.rows.len() {
                    self.chosen = Some(row);
                    self.area.redraw(cx);
                    cx.widget_action(self.uid, DeskTableAction::Row(row));
                }
            }
            _ => {}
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
            if self.chosen == Some(i) || i % 2 == 1 {
                self.draw_rect.color = if self.chosen == Some(i) { Ink::Chip } else { Ink::Well }.color(theme);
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
    fn a_time_pane_maps_both_ways() {
        let pane = TimePane { rect: Rect { pos: dvec2(100., 0.), size: dvec2(1000., 50.) }, middle: 1e-3, span: 1e-2 };
        assert_eq!((pane.x(1e-3), pane.x(-4e-3)), (600., 100.));
        assert!((pane.time(850.) - 3.5e-3).abs() < 1e-15);
        assert!(pane.shows(6e-3) && !pane.shows(6.1e-3));
    }

    #[test]
    fn the_values_of_the_cursors_never_cover_their_tags() {
        let room = Rect { pos: dvec2(0., 60.), size: dvec2(480., 350.) };
        let size = dvec2(200., PILL);
        let place = |left: f64, right: f64| pill_place(Rect { pos: dvec2(left, 300.), size: dvec2(right - left, PILL) }, size, room);
        assert_eq!(place(100., 200.), dvec2(206., 300.));
        assert_eq!(place(250., 400.), dvec2(44., 300.));
        assert_eq!(place(150., 350.), dvec2(150., 270.));
    }

    #[test]
    fn columns_share_the_room_and_long_text_ends_in_an_ellipsis() {
        const COLUMNS: [Column; 4] = [("#", 40.), ("A", 0.), ("B", 0.), ("C", 60.)];
        let widths = [0, 1, 2, 3].map(|i| DsoDeskTable::width(&COLUMNS, i, 300.));
        assert_eq!(widths, [40., 100., 100., 60.]);
        assert_eq!(shortened("0x3C  0x00", 8), "0x3C  0…");
        assert_eq!(shortened("µs", 2), "µs");
    }
}
