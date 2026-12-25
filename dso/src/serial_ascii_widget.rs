//! The card with the text of the serial inputs. The bench has one in each workspace; the touch
//! layout lays its own over whatever it shows.
use super::*;
use crate::{
    desktop_actions::{carried, Carry}, desktop_mode::{move_view, Card, CardKind, Pair}, desktop_theme::{self, Ink},
    desktop_widgets::glyph_width, screen_sync::CursorPositions, serial_ascii::{Look, Mode, Page as TextPage, Source, Span, Tone}, usb_gadget_deck,
};

script_mod! {
    use mod.prelude.widgets_internal.*
    use mod.widgets.*

    mod.widgets.DsoSerialText = set_type_default() do #(DsoSerialText::register_widget(vm)){
        width: Fill height: Fill
        row: 17.0
        draw_text +: {text_style: theme.font_code{font_size: 8.75}}
    }
}

/// The room at the sides of the text.
const EDGE: f64 = 12.;
/// The touch layout's card stays this far inside the window.
const MARGIN: f64 = 8.;
const LEAST: Vec2d = dvec2(500., 190.);
const CARD: LiveId = id!(ascii_card);

fn ink(tone: Tone) -> Ink {
    match tone {
        Tone::Plain => Ink::Plain, Tone::Muted => Ink::Muted, Tone::Dim => Ink::Dim,
        Tone::Red => Ink::Bad, Tone::Green => Ink::Good, Tone::Amber => Ink::Warn,
        Tone::Cyan => Ink::Lead(1), Tone::Magenta => Ink::Lead(2), Tone::Blue | Tone::Sent => Ink::Lead(3), Tone::Received => Ink::Lead(4),
    }
}

/// What the lines were drawn from: a change draws them anew.
#[derive(Clone, Debug, Default, PartialEq)]
struct Shown { theme: display_appearance::Theme, usb: bool, revision: u64, look: Look, chosen: Option<u64>, empty: String }

#[derive(Clone, Debug, Default)]
pub(crate) enum SerialTextAction { #[default] None, Line(u64) }

#[derive(Script, ScriptHook, Widget)]
pub struct DsoSerialText {
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[redraw] #[live] draw_rect: DrawColor,
    #[live] draw_text: DrawText,
    #[live] row: f64,
    #[area] #[rust] area: Area,
    #[rust] shown: Shown,
    #[rust] page: TextPage,
    /// The distance to the last row. The text stays at its end while new lines arrive, and at
    /// its place while someone reads further up.
    #[rust] above_end: f64,
    /// Where the finger went down, and the distance then.
    #[rust] dragged: Option<(f64, f64)>,
}

impl DsoSerialText {
    fn show(&mut self, cx: &mut Cx, shown: Shown) {
        if self.shown == shown { return; }
        self.shown = shown;
        self.area.redraw(cx);
    }

    fn range(&self, view: f64) -> f64 { (self.page.count() as f64 * self.row - view).max(0.) }

    fn scroll_to(&mut self, cx: &mut Cx, above_end: f64, view: f64) {
        let to = above_end.clamp(0., self.range(view));
        if to != self.above_end { self.above_end = to; self.area.redraw(cx); }
    }
}

impl Widget for DsoSerialText {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        let rect = self.area.rect(cx);
        let view = rect.size.y;
        match event.hits(cx, self.area) {
            Hit::FingerScroll(e) => self.scroll_to(cx, self.above_end - e.scroll.y, view),
            Hit::FingerHoverIn(_) => cx.set_cursor(MouseCursor::Hand),
            Hit::FingerDown(e) if e.is_primary_hit() => self.dragged = Some((e.abs.y, self.above_end)),
            Hit::FingerMove(e) => if let Some((from, above_end)) = self.dragged { self.scroll_to(cx, above_end + e.abs.y - from, view); },
            Hit::FingerUp(e) => {
                self.dragged = None;
                if !e.is_over || !e.was_tap() { return; }
                let row = (e.abs.y - rect.pos.y + self.range(view) - self.above_end) / self.row;
                let line = self.page.rows(row.max(0.) as usize).next().map(|(line, _)| line);
                if let Some(line) = line { cx.widget_action(self.uid, SerialTextAction::Line(line)); }
            }
            _ => {}
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        cx.begin_turtle(walk, Layout { clip_x: true, clip_y: true, ..Layout::default() });
        let rect = cx.turtle().rect();
        let glyph = glyph_width(&self.draw_text, cx).max(1.);
        let columns = ((rect.size.x - 2. * EDGE) / glyph).max(1.) as usize;
        let mut page = std::mem::take(&mut self.page);
        let new = cx.get_global_ref::<Instrument>().map_or(0, |s| page.follow(s.ascii.shows_usb(), s.ascii.shown(), s.ascii.look, columns));
        self.page = page;
        if self.above_end > 0. { self.above_end += new as f64 * self.row; }
        let range = self.range(rect.size.y);
        self.above_end = self.above_end.min(range);
        let theme = self.shown.theme;
        let top = range - self.above_end;
        let first = (top / self.row) as usize;
        let page = std::mem::take(&mut self.page);
        // The height of a line of the code font, centred in its row.
        let drop = (0.5 * (self.row - 1.4 * f64::from(self.draw_text.text_style.font_size))).round();
        for (i, (line, spans)) in page.rows(first).take((rect.size.y / self.row) as usize + 2).enumerate() {
            let y = rect.pos.y + (first + i) as f64 * self.row - top;
            if self.shown.chosen == Some(line) {
                self.draw_rect.color = Ink::Chip.color(theme);
                self.draw_rect.draw_abs(cx, Rect { pos: dvec2(rect.pos.x, y), size: dvec2(rect.size.x, self.row) });
            }
            self.draw_row(cx, dvec2(rect.pos.x + EDGE, y + drop), glyph, columns, theme, spans);
        }
        self.page = page;
        if self.page.count() == 0 {
            self.draw_text.color = Ink::Muted.color(theme);
            self.draw_text.draw_abs(cx, rect.pos + dvec2(EDGE, 8.), &self.shown.empty);
        }
        cx.end_turtle_with_area(&mut self.area);
        DrawStep::done()
    }
}

impl DsoSerialText {
    /// Every stretch begins on the grid of the code font, whichever font its characters come from.
    fn draw_row(&mut self, cx: &mut Cx2d, at: Vec2d, glyph: f64, columns: usize, theme: display_appearance::Theme, spans: &[Span]) {
        let mut column = 0;
        for span in spans {
            if column > columns { return; }
            if !span.text.trim().is_empty() {
                self.draw_text.color = ink(span.tone).color(theme);
                self.draw_text.draw_abs(cx, at + dvec2(column as f64 * glyph, 0.), &span.text);
            }
            column += span.text.chars().count();
        }
    }
}

impl Instrument {
    /// The text view of the layout in place is up.
    pub(crate) fn ascii_open(&self) -> bool { if self.bench_up() { self.desk.card(CardKind::Ascii).open } else { self.ascii_card.open } }

    /// Settings cover the touch layout, and the view with it.
    fn ascii_shown(&self) -> bool { self.ascii_open() && (self.bench_up() || self.focus) }

    pub(crate) fn ascii_needs_bus(&self) -> bool { self.ascii_shown() && !self.ascii.shows_usb() }

    /// Switches the text view on or off. In the touch layout Settings make way for it.
    pub(crate) fn toggle_ascii(&mut self) {
        if self.bench_up() { self.toggle_card(CardKind::Ascii); return; }
        self.ascii_card.open = !self.ascii_card.open;
        if self.ascii_card.open { self.set_focus(true); }
        self.dirty = true;
    }

    /// Takes in the bytes that arrived: those of the bus while the view shows them.
    fn feed_ascii(&mut self) {
        let serial = self.usb_gadget.open && self.usb_gadget.deck.mode == usb_gadget_deck::Mode::Serial;
        self.ascii.turn(|view| view.usb_active = serial);
        // Its bytes have the time they came at, so they are taken in whether or not they show.
        let console = &self.usb_gadget.console;
        if console.dumped > 0 {
            let now = Instant::now();
            let time = now.duration_since(*self.ascii_since.get_or_insert(now)).as_secs_f64();
            self.ascii.add_usb(console.hex.iter().map(|row| (row.sent, row.bytes.as_slice())), console.dumped, time);
        }
        if !self.ascii_shown() { return; }
        if let Some(record) = &self.bus.table { self.ascii.add(record); }
    }

    /// Shows where a line is: the time cursors at its ends, on the screen, and its first event in
    /// the bus table while that still has it.
    fn pick_line(&mut self, number: u64) -> Result<(), String> {
        let Some(line) = self.ascii.shown().line(number) else { return Ok(()) };
        let (at, place) = ([line.time, line.end], line.place);
        self.ascii.chosen = Some(number);
        self.dirty = true;
        // The bytes of the USB device are on no time axis.
        let Some(place) = place else { return Ok(()) };
        if self.bus.table.as_ref().is_some_and(|record| record.hardware == place.hardware) { self.bus.select(place.event); }
        if self.bench_up() { self.desk.times = Pair { on: true, at: Some(at) }; }
        else { self.cursors.apply_screen_positions(CursorPositions { axis: 1, times: [Some(at); 4], ..self.cursors.screen_positions() }); }
        match self.time_window() {
            Some((middle, span)) if (at[0] - middle).abs() > 0.5 * span => self.set(Control::DelaySeconds(at[0])),
            _ => Ok(()),
        }
    }
}

/// The keys of a card, whichever layout it is in.
pub(crate) fn press(cx: &mut Cx, id: LiveId) {
    let s = inst(cx);
    let look = &mut s.ascii.look;
    let mut mode = |to: Mode| look.mode = if look.mode == to { Mode::Ascii } else { to };
    match id {
        id!(as_hex) => mode(Mode::Hex),
        id!(as_escaped) => mode(Mode::Escaped),
        id!(as_times) => look.times = !look.times,
        id!(as_wrap) => look.wrap = !look.wrap,
        id!(as_pause) => s.ascii.pause(!s.ascii.paused()),
        id!(as_clear) => s.ascii.clear(),
        id!(as_source) => s.ascii.turn(|view| view.source = cycle(&Source::ALL, view.source)),
        id!(as_copy) => { let text = s.ascii.copy(); cx.copy_to_clipboard(&text); }
        _ => return,
    }
    inst(cx).dirty = true;
}

/// Handles a tap on a line of a card.
pub(crate) fn tap_line(cx: &mut Cx, card: &WidgetRef, actions: &Actions) -> Result<(), String> {
    let uid = card.widget(cx, ids!(as_lines)).widget_uid();
    let line = actions.iter().filter_map(|a| a.as_widget_action()).filter(|a| a.widget_uid == uid)
        .find_map(|a| match a.action.downcast_ref() { Some(SerialTextAction::Line(line)) => Some(*line), _ => None });
    line.map_or(Ok(()), |line| inst(cx).pick_line(line))
}

/// Shows the state of the view on a card.
pub(crate) fn show(cx: &mut Cx, card: &WidgetRef) {
    let s = inst(cx);
    let (view, config) = (&s.ascii, &s.bus.config);
    let usb = view.shows_usb();
    let title = if usb { "USB Serial".into() } else { format!("{} · {}", config.protocol.name(), config.input_label()) };
    let empty = match usb {
        true if !view.usb_active => "Turn on the Serial device of the USB port to see its bytes".into(),
        true => "Waiting for bytes on the USB serial port".into(),
        false if s.bus.table.is_none() && !s.bus.message.is_empty() => s.bus.message.clone(),
        false => format!("Waiting for {} on {}", config.protocol.name(), config.input_label()),
    };
    let stream = view.shown();
    let mut status = if view.paused() { format!("Paused · {} new", view.waiting()) } else { format!("{} lines", stream.len()) };
    if stream.dropped > 0 { status.push_str(&format!(" · {} bytes dropped", stream.dropped)); }
    let (look, paused, source) = (view.look, view.paused(), view.source);
    let shown = Shown { theme: s.theme, usb, revision: stream.revision, look, chosen: view.chosen, empty };
    let ui = &mut card.ui(cx);
    ui.text(id!(dk_text), title).text(id!(as_status), status).text(id!(as_source), format_args!("Source: {}", source.name()))
        .text(id!(as_pause), if paused { "Resume" } else { "Pause" })
        .active(id!(as_hex), look.mode == Mode::Hex).active(id!(as_escaped), look.mode == Mode::Escaped).active(id!(as_times), look.times)
        .active(id!(as_wrap), look.wrap).enable(id!(as_wrap), look.mode != Mode::Hex).active(id!(as_pause), paused);
    let lines = ui.at(id!(as_lines));
    if let Some(mut lines) = lines.borrow_mut::<DsoSerialText>() { lines.show(ui.cx, shown); };
}

/// The card of the touch layout, in the colours of a theme.
#[derive(Default)]
pub(crate) struct Overlay { card: WidgetRef, theme: Option<display_appearance::Theme>, carry: Option<Carry> }

pub(crate) fn touch_card() -> Card { Card { open: false, at: dvec2(0.5, 1.), size: dvec2(600., 270.), over_usb: false } }

impl App {
    fn ascii_room(&self, cx: &mut Cx) -> Rect {
        let Rect { pos, size } = self.panel.widget(cx, ids!(ascii_mount)).area().rect(cx);
        Rect { pos: pos + dvec2(MARGIN, MARGIN), size: size - dvec2(2. * MARGIN, 2. * MARGIN) }
    }

    /// The place of the touch layout's card while it is up.
    pub(super) fn ascii_place(&self, cx: &mut Cx) -> Option<Rect> {
        let s = inst(cx);
        if s.bench_up() || !s.ascii_shown() { return None; }
        let room = self.ascii_room(cx);
        Some(inst(cx).ascii_card.rect(room))
    }

    /// Feeds the view of either layout, and keeps the touch layout's card in place.
    pub(super) fn tick_ascii(&mut self, cx: &mut Cx) {
        if inst(cx).ascii_needs_bus() {
            bus_panel::follow(cx);
            let s = inst(cx);
            s.dirty |= s.bus.drain();
        }
        inst(cx).feed_ascii();
        let mount = self.panel.widget(cx, ids!(ascii_mount));
        let s = inst(cx);
        let (on, theme) = (s.ascii_shown() && !s.bench_up(), s.theme);
        if mount.visible() != on { mount.set_visible(cx, on); self.ascii.carry = None; }
        if !on || mount.is_empty() { return; }
        if self.ascii.theme != Some(theme) {
            let card = cx.with_vm(|vm| desktop_theme::build_ascii(vm, theme));
            if let Some(mut view) = mount.borrow_mut::<View>() {
                view.children.clear();
                view.children.push((CARD, card.clone()));
                cx.widget_tree_mark_dirty(view.widget_uid());
            }
            self.ascii = Overlay { card, theme: Some(theme), carry: None };
        }
        self.place_ascii(cx);
        show(cx, &self.ascii.card);
    }

    fn place_ascii(&self, cx: &mut Cx) {
        let room = self.ascii_room(cx);
        // The mount has no size before it is first drawn.
        if room.size.x <= 0. || room.size.y <= 0. { self.panel.redraw(cx); return; }
        let place = inst(cx).ascii_card.rect(room);
        let card = self.panel.view(cx, &[id!(ascii_mount), CARD]);
        card.set_visible(cx, true);
        move_view(cx, &card, place.pos - room.pos + dvec2(MARGIN, MARGIN), place.size);
    }

    /// Handles the touch layout's card. The bench gives its own the same keys.
    pub(super) fn handle_ascii(&mut self, cx: &mut Cx, actions: &Actions) {
        let Some(place) = self.ascii_place(cx) else { return };
        let card = self.ascii.card.clone();
        if let Some((sizes, to)) = carried(cx, &mut self.ascii.carry, &card, CARD, place, actions) {
            let room = self.ascii_room(cx);
            let at = &mut inst(cx).ascii_card;
            if sizes { at.resize(room, to, LEAST); } else { at.move_to(room, to); }
            self.place_ascii(cx);
        }
        for id in card.clicks(cx, actions) {
            if id == id!(dk_close) { inst(cx).toggle_ascii(); } else { press(cx, id); }
        }
        let result = tap_line(cx, &card, actions);
        self.report(result);
    }
}
