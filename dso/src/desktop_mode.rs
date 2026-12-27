//! The two layouts of the DSO: the touch screen of the instrument, and a desktop bench that gives
//! nearly the whole window to the live signals. Both show the one `Instrument`; the bench adds
//! only what it looks at (`Desk`) and where that lies (`Desk::lay_out`).
use super::*;
use crate::{desktop_log::Log, desktop_actions::MATH_VIEW, desktop_widgets::DsoBenchPane, pane_overlays::PaneOverlay, screen_sync::CursorPositions};

/// The narrowest window that holds the bench's top bar.
pub(crate) const DESKTOP_WIDTH: f64 = 1050.;
/// How often the bench's readings follow the instrument.
const REFRESH: Duration = Duration::from_millis(150);
/// The heights of the bar at the top and of the line at the bottom.
const BAR: f64 = 42.;
const FOOT: f64 = 26.;
/// The width of the Settings sheet. The signals make room for it.
const SHEET: f64 = 480.;
/// The line above each pane with its name and view.
pub(crate) const HEAD: f64 = 24.;
pub(crate) const GAP: f64 = 8.;
/// The decoded frames below the logic lanes.
const LANE: f64 = 58.;
/// The room cards leave at the sides of the canvas and below the panes' own lines.
const EDGE: f64 = 12.;
/// Closer to a side than this, a card goes to it.
const SNAP: f64 = 16.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum UiMode {
    #[default]
    Auto,
    Desktop,
    Touch,
}

impl UiMode {
    pub(crate) const ALL: [Self; 3] = [Self::Auto, Self::Desktop, Self::Touch];

    pub(crate) fn name(self) -> &'static str {
        match self { Self::Auto => "auto", Self::Desktop => "desktop", Self::Touch => "touch" }
    }

    pub(crate) fn parse(name: &str) -> Option<Self> {
        let name = name.trim();
        Self::ALL.into_iter().find(|mode| mode.name().eq_ignore_ascii_case(name))
    }

    /// Whether a window `width` wide shows the bench. `on_lcd` is the instrument's own 7" screen.
    pub(crate) fn is_desktop(self, width: f64, on_lcd: bool) -> bool {
        match self { Self::Auto => width >= DESKTOP_WIDTH && !on_lcd, Self::Desktop => true, Self::Touch => false }
    }
}

/// Whether this app draws on the instrument's built-in screen. A stream viewer
/// (such as a window inside MakepadOS Desktop) is never on the 7" LCD, and with
/// that screen switched off the scope has the HDMI monitor to itself.
fn on_lcd(display: Option<display_appearance::DisplayState>, viewer: bool) -> bool {
    if viewer { return false; }
    let embedded = cfg!(any(makepad_os, target_os = "none")) || cfg!(target_os = "linux") && std::env::var_os("MAKEPAD_DSO_PANEL").is_some();
    embedded && !display.is_some_and(|d| d.monitor && d.panel == display_appearance::PanelPower::Off
        && d.output == display_appearance::HdmiOutputMode::Scope1080p)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Space { #[default] Focus, Split, Mixed, Spectrum, Quad }

impl Space {
    pub(crate) const ALL: [Self; 5] = [Self::Focus, Self::Split, Self::Mixed, Self::Spectrum, Self::Quad];
}

/// The cards that float over the signals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CardKind { Lens, Measure, Display, Packets, Ascii }

impl CardKind {
    pub(crate) const ALL: [Self; 5] = [Self::Lens, Self::Measure, Self::Display, Self::Packets, Self::Ascii];
    /// The smallest size of a card that can be resized.
    fn least(self) -> Option<Vec2d> {
        match self { Self::Lens => Some(dvec2(280., 160.)), Self::Ascii => Some(dvec2(370., 150.)), _ => None }
    }
}

/// A card's place, as its share of the room it can move in: 0 and 1 are the sides, so a card at a
/// side stays there when the canvas changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Card {
    pub open: bool,
    pub at: Vec2d,
    pub size: Vec2d,
    /// It was dragged past the signals, over the USB pane.
    pub over_usb: bool,
}

/// Where the cards can lie: beside the USB pane, and also over it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct CardRoom { pub signals: Rect, pub all: Rect }

impl CardRoom {
    pub(crate) fn of(&self, card: Card) -> Rect { if card.over_usb { self.all } else { self.signals } }

    /// Puts a dragged card's corner at `pos`. Past the signals it has the whole canvas.
    pub(crate) fn drag(&self, card: &mut Card, pos: Vec2d) {
        let past = pos + card.size - self.signals.pos - self.signals.size;
        card.over_usb = self.all != self.signals && (past.x > SNAP || past.y > SNAP);
        card.move_to(self.of(*card), pos);
    }
}

impl Card {
    pub(crate) fn rect(self, room: Rect) -> Rect {
        let size = dvec2(self.size.x.min(room.size.x), self.size.y.min(room.size.y));
        let at = room.pos + (room.size - size) * self.at;
        Rect { pos: dvec2(at.x.round(), at.y.round()), size }
    }

    /// Puts the card's corner at `pos`, inside the room, or at a side it comes close to.
    pub(crate) fn move_to(&mut self, room: Rect, pos: Vec2d) {
        let share = |pos: f64, from: f64, free: f64| {
            let to = pos - from;
            if free <= 0. || to < SNAP { 0. } else if to > free - SNAP { 1. } else { to / free }
        };
        let free = room.size - self.size;
        self.at = dvec2(share(pos.x, room.pos.x, free.x), share(pos.y, room.pos.y, free.y));
    }

    /// Moves the lower right corner to `to`. The upper left one stays.
    pub(crate) fn resize(&mut self, room: Rect, to: Vec2d, least: Vec2d) {
        let from = self.rect(room).pos;
        let most = room.pos + room.size - from;
        let size = to - from;
        self.size = dvec2(size.x.min(most.x).max(least.x), size.y.min(most.y).max(least.y));
        let free = room.size - self.size;
        let share = |from: f64, free: f64| if free <= 0. { 0. } else { (from / free).clamp(0., 1.) };
        self.at = dvec2(share(from.x - room.pos.x, free.x), share(from.y - room.pos.y, free.y));
    }
}

/// A pair of cursors.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Pair { pub on: bool, pub at: Option<[f64; 2]> }

/// What a pane beside the scope shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Show {
    /// One channel in its own view.
    Channel(Channel),
    /// A view of the selected channel, and its place among those of the workspace.
    View(RenderMode, usize),
    Math,
}

/// The border that a bar moves: one of the workspace's, that above the math trace, or that
/// between two rows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Cut { At(usize), Math, Rows(usize, usize) }

/// A bar between two panes. It lies at a share of `span` from `from`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Bar { pub rect: Rect, pub upright: bool, pub cut: Cut, pub from: f64, pub span: f64 }

impl Bar {
    pub(crate) fn upright(x: f64, y: f64, height: f64, cut: Cut, from: f64, span: f64) -> Self {
        Self { rect: Rect { pos: dvec2(x, y), size: dvec2(GAP, height) }, upright: true, cut, from, span }
    }
    pub(crate) fn level(x: f64, y: f64, width: f64, cut: Cut, from: f64, span: f64) -> Self {
        Self { rect: Rect { pos: dvec2(x, y), size: dvec2(width, GAP) }, upright: false, cut, from, span }
    }
}

/// Where everything of a workspace lies.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Plan {
    /// The scope itself, with its head.
    pub scene: Option<Rect>,
    pub panes: Vec<(Rect, Show)>,
    pub packets: Option<Rect>,
    pub bars: Vec<Bar>,
}

/// What a press on the signals takes hold of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Grip { Level { source: Channel }, Offset(Channel), Position, Picture { ch: Channel, across: Option<bool> } }

/// A flag at the side of a pane that holds a setting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Flag { pub grip: Grip, pub rect: Rect, pub ink: Vec4f }

/// How the traces lie on the screen. Each layout and each workspace of the bench keeps its own.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Arrangement {
    layout: ChannelLayout,
    groups: [u8; 4],
    modes: [RenderMode; 4],
    meters: [bool; 4],
}

impl Arrangement {
    fn first(space: Space) -> Self {
        let mode = if space == Space::Quad { RenderMode::Phosphor } else { RenderMode::Trace };
        Self { layout: ChannelLayout::Overlay, groups: [0; 4], modes: [mode; 4], meters: [false; 4] }
    }
    fn read(s: &Instrument) -> Self {
        Self { layout: s.channel_layout, groups: s.view_groups, modes: s.channel_modes, meters: s.channel_meters }
    }
    fn apply(self, s: &mut Instrument) {
        (s.channel_layout, s.view_groups, s.channel_modes, s.channel_meters) = (self.layout, self.groups, self.modes, self.meters);
        s.dirty = true;
    }
}

/// The search for the display on the bus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Search { #[default] Off, Wanted, Running }

/// What the bench shows and where.
pub(crate) struct Desk {
    /// The bench is in place of the touch layout.
    pub on: bool,
    pub space: Space,
    /// The line at the bottom is shown.
    pub foot: bool,
    /// The cards of each workspace, in the order of `CardKind::ALL`.
    cards: [[Card; 5]; 5],
    /// The borders between the panes of each workspace.
    cuts: [[f64; 2]; 5],
    math_cut: f64,
    /// The heights of the rows of Split against each other: CH1 to CH4 and the math trace.
    rows: [f64; 5],
    /// The views of the panes beside the scope.
    views: [[RenderMode; 3]; 5],
    /// The time cursors in seconds from the trigger.
    pub times: Pair,
    /// The voltage cursors as shares of the height of the selected channel's pane.
    pub volts: Pair,
    pub log: Log,
    /// The packet card lists only frames with an error.
    pub errors: bool,
    /// The chosen protocol is decoded while something shows its frames.
    pub bus: bool,
    pub search: Search,
    /// The stored references drawn with the traces: slots A and B.
    pub refs: [bool; 2],
    /// The traces and cursors of the touch layout while the bench is up.
    touch: Option<(Arrangement, CursorPositions)>,
    spaces: [Arrangement; 5],
}

impl Default for Desk {
    fn default() -> Self {
        let cards = Space::ALL.map(|space| CardKind::ALL.map(|kind| {
            let (at, size) = match kind {
                CardKind::Lens => (dvec2(1., 1.), dvec2(430., 236.)),
                CardKind::Measure => (dvec2(1., 0.), dvec2(304., 100.)),
                CardKind::Display => (dvec2(1., 0.5), dvec2(284., 222.)),
                CardKind::Packets => (dvec2(0., 1.), dvec2(470., 232.)),
                CardKind::Ascii => (dvec2(0.5, 1.), dvec2(540., 250.)),
            };
            let open = match space {
                Space::Focus => matches!(kind, CardKind::Lens | CardKind::Measure),
                Space::Split | Space::Mixed => kind == CardKind::Measure,
                Space::Spectrum | Space::Quad => false,
            };
            Card { open, at, size, over_usb: false }
        }));
        use RenderMode::*;
        Self { on: false, space: Space::Focus, foot: true, cards, cuts: [[0.5, 0.5], [0.56, 0.5], [0.6, 0.5], [0.46, 0.43], [0.55, 0.52]],
            math_cut: 0.68, rows: [1.; 5], views: Space::ALL.map(|space| if space == Space::Spectrum { [Spectrum, SpectrumScroll, Surface] } else { [Spectrum, Surface, Phase] }),
            times: Pair::default(), volts: Pair::default(), log: Log::default(), errors: false, bus: true, search: Search::Off, refs: [false; 2],
            touch: None, spaces: Space::ALL.map(Arrangement::first) }
    }
}

impl Desk {
    pub(crate) fn card(&self, kind: CardKind) -> Card { self.cards[self.space as usize][kind as usize] }
    pub(crate) fn card_mut(&mut self, kind: CardKind) -> &mut Card { &mut self.cards[self.space as usize][kind as usize] }
    pub(crate) fn view_mut(&mut self, slot: usize) -> &mut RenderMode { &mut self.views[self.space as usize][slot] }
    /// The instrument reads the digital lines only while something shows them.
    pub(crate) fn needs_logic(&self) -> bool { self.needs_bus() }
    /// Something shows the frames of the bus or the display it drives.
    pub(crate) fn needs_bus(&self) -> bool {
        self.on && (self.space == Space::Mixed || self.card(CardKind::Packets).open || self.card(CardKind::Display).open)
    }
    /// Time above and frequency below in one pane, where Split has no second channel to show.
    pub(crate) fn split(&self) -> bool { self.on && self.space == Space::Split }
    /// The scope's shares above the math trace and above the spectrum.
    pub(crate) fn scene_cuts(&self) -> [f64; 2] { [self.math_cut, self.cuts[Space::Split as usize][0]] }
    /// The share of the traces above the logic lanes.
    fn logic_cut(&self) -> f64 { self.cuts[Space::Mixed as usize][0] }

    /// Puts a bar at `at`, along the way it moves.
    pub(crate) fn drag_bar(&mut self, bar: Bar, at: f64) {
        // A pane keeps a height, or width, that still shows a picture.
        let least = (90. / bar.span.max(1.)).min(0.45);
        let share = ((at - bar.from) / bar.span.max(1.)).clamp(least, 1. - least);
        match bar.cut {
            Cut::At(i) => self.cuts[self.space as usize][i] = share,
            Cut::Math => self.math_cut = share,
            Cut::Rows(a, b) => {
                let both = self.rows[a] + self.rows[b];
                (self.rows[a], self.rows[b]) = (both * share, both * (1. - share));
            }
        }
    }

    /// Divides the canvas. `channels` are those that are on; the USB device needs the scope's pane.
    pub(crate) fn lay_out(&self, canvas: Rect, channels: [bool; 4], math: bool, usb: bool) -> Plan {
        let Rect { pos, size } = canvas;
        let cuts = self.cuts[self.space as usize];
        let views = self.views[self.space as usize];
        let rect = |x: f64, y: f64, w: f64, h: f64| Rect { pos: dvec2(x, y), size: dvec2(w, h) };
        // The bar between two panes lies in the gap that they leave.
        let part = |from: f64, span: f64, cut: f64| {
            let first = ((span - GAP) * cut).round();
            (first, from + first + GAP, span - first - GAP)
        };
        let count = channels.iter().filter(|on| **on).count();
        match self.space {
            Space::Split if count > 1 && !usb => {
                let shown: Vec<_> = CHANNELS.into_iter().filter(|ch| channels[ch.index()]).map(|ch| (ch.index(), Show::Channel(ch)))
                    .chain(math.then_some((4, Show::Math))).collect();
                let total: f64 = shown.iter().map(|(row, _)| self.rows[*row]).sum();
                let room = size.y - GAP * (shown.len() - 1) as f64;
                let mut plan = Plan::default();
                let mut y = pos.y;
                for (i, &(row, show)) in shown.iter().enumerate() {
                    // The last row takes up what rounding leaves.
                    let last = i + 1 == shown.len();
                    let height = if last { pos.y + size.y - y } else { (room * self.rows[row] / total).round() };
                    plan.panes.push((rect(pos.x, y, size.x, height), show));
                    if !last {
                        let next = shown[i + 1].0;
                        let span = room * (self.rows[row] + self.rows[next]) / total;
                        plan.bars.push(Bar::level(pos.x, y + height, size.x, Cut::Rows(row, next), y, span));
                    }
                    y += height + GAP;
                }
                plan
            }
            Space::Mixed => {
                let lane = rect(pos.x, pos.y + size.y - LANE, size.x, LANE);
                Plan { scene: Some(rect(pos.x, pos.y, size.x, size.y - LANE)), packets: Some(lane), ..Plan::default() }
            }
            Space::Spectrum if !usb => {
                let (top, y, below) = part(pos.y, size.y, cuts[0]);
                let (left, x, right) = part(pos.x, size.x, cuts[1]);
                Plan { panes: vec![(rect(pos.x, pos.y, size.x, top), Show::View(views[0], 0)), (rect(pos.x, y, left, below), Show::View(views[1], 1)),
                        (rect(x, y, right, below), Show::View(views[2], 2))],
                    bars: vec![Bar::level(pos.x, y - GAP, size.x, Cut::At(0), pos.y, size.y), Bar::upright(x - GAP, y, below, Cut::At(1), pos.x, size.x)],
                    ..Plan::default() }
            }
            Space::Quad => {
                let (left, x, right) = part(pos.x, size.x, cuts[0]);
                let (top, y, below) = part(pos.y, size.y, cuts[1]);
                Plan { scene: Some(rect(pos.x, pos.y, left, top)),
                    panes: vec![(rect(x, pos.y, right, top), Show::View(views[0], 0)), (rect(pos.x, y, left, below), Show::View(views[1], 1)),
                        (rect(x, y, right, below), Show::View(views[2], 2))],
                    bars: vec![Bar::upright(x - GAP, pos.y, size.y, Cut::At(0), pos.x, size.x), Bar::level(pos.x, y - GAP, size.x, Cut::At(1), pos.y, size.y)],
                    ..Plan::default() }
            }
            _ => Plan { scene: Some(canvas), ..Plan::default() },
        }
    }
}

impl Instrument {
    /// Whether the bench is in place, also while its sheet lends the touch layout its actions.
    pub(crate) fn bench_up(&self) -> bool { self.desk.touch.is_some() }

    /// Puts the bench up or takes it down. The acquisition and every instrument setting stay as they are.
    fn set_desktop(&mut self, on: bool) {
        if self.desk.on == on { return; }
        self.hover_gizmo(None);
        self.desk.on = on;
        self.link_screens();
        if on {
            let cursors = self.cursors.screen_positions();
            self.desk.touch = Some((Arrangement::read(self), cursors));
            // The bench has cursors of its own, which cross its panes.
            self.cursors.apply_screen_positions(CursorPositions { axis: 0, ..cursors });
            self.desk.spaces[self.desk.space as usize].apply(self);
        } else {
            self.keep_space();
            if let Some((touch, cursors)) = self.desk.touch.take() {
                touch.apply(self);
                self.cursors.apply_screen_positions(cursors);
            }
        }
        self.dirty = true;
    }

    fn keep_space(&mut self) { self.desk.spaces[self.desk.space as usize] = Arrangement::read(self); }

    pub(crate) fn set_space(&mut self, space: Space) {
        if self.desk.space == space { return; }
        self.hover_gizmo(None);
        self.keep_space();
        self.desk.space = space;
        self.desk.spaces[space as usize].apply(self);
    }

    pub(crate) fn set_desk_view(&mut self, view: Preset) {
        let mask = self.group_mask(self.selected_channel());
        for ch in CHANNELS { if mask & 1 << ch.index() != 0 { self.set_preset(ch, view); } }
    }

    /// The scope's cursor key and that of the Settings sheet step through the bench's cursors.
    fn adopt_cursors(&mut self) {
        if self.cursors.mode_name() == "off" { return; }
        let positions = self.cursors.screen_positions();
        self.cursors.apply_screen_positions(CursorPositions { axis: 0, ..positions });
        self.next_desk_cursors();
    }

    /// Time, voltage, both, none.
    fn next_desk_cursors(&mut self) {
        let (times, volts) = match (self.desk.times.on, self.desk.volts.on) {
            (false, false) => (true, false), (true, false) => (false, true), (false, true) => (true, true), (true, true) => (false, false),
        };
        if self.desk.times.on != times { self.toggle_times(); }
        if self.desk.volts.on != volts { self.toggle_volts(); }
    }

    /// The seconds that the time axis shows: its middle and its width.
    pub(crate) fn time_window(&self) -> Option<(f64, f64)> {
        let (scale, delay) = self.snapshot.as_ref()?.setup.horizontal?;
        (scale.is_finite() && scale > 0. && delay.is_finite()).then(|| (delay, 10. * if self.wave_zoom { scale * 0.25 } else { scale }))
    }

    /// Cursors that are out of sight come back into the picture when they are switched on.
    pub(crate) fn toggle_times(&mut self) {
        let window = self.time_window();
        let times = &mut self.desk.times;
        times.on = !times.on;
        if let Some((middle, span)) = window {
            let seen = |t: f64| (t - middle).abs() < 0.5 * span;
            if times.at.is_none_or(|at| !at.into_iter().any(seen)) { times.at = Some([middle - 0.15 * span, middle + 0.15 * span]); }
        }
        self.dirty = true;
    }

    pub(crate) fn toggle_volts(&mut self) {
        let volts = &mut self.desk.volts;
        volts.on = !volts.on;
        volts.at.get_or_insert([0.3, 0.6]);
        self.dirty = true;
    }

    /// The keys of the bench. False when the key is not one of them.
    pub(crate) fn desk_key(&mut self, key: KeyCode) -> Result<bool, String> {
        // The sheet has fields to type in, so only the keys that close it work beside it.
        if !self.focus && !matches!(key, KeyCode::Escape | KeyCode::KeyH) { return Ok(false); }
        match key {
            KeyCode::Space => return self.toggle_run().map(|()| true),
            KeyCode::KeyS => self.set(Control::Single)?,
            KeyCode::KeyA => self.set(Control::Autoset)?,
            KeyCode::KeyC => self.next_desk_cursors(),
            KeyCode::KeyR => self.next_reference()?,
            KeyCode::KeyM => self.toggle_card(CardKind::Measure),
            KeyCode::KeyL => self.toggle_card(CardKind::Lens),
            KeyCode::KeyD => self.toggle_card(CardKind::Display),
            KeyCode::KeyP => self.toggle_card(CardKind::Packets),
            KeyCode::KeyT => self.toggle_card(CardKind::Ascii),
            KeyCode::KeyF => self.desk.foot = !self.desk.foot,
            KeyCode::KeyH => self.set_focus(!self.focus),
            KeyCode::Escape => self.set_focus(true),
            KeyCode::Key1 => self.choose_channel(Channel::Ch1)?,
            KeyCode::Key2 => self.choose_channel(Channel::Ch2)?,
            KeyCode::Key3 => self.choose_channel(Channel::Ch3)?,
            KeyCode::Key4 => self.choose_channel(Channel::Ch4)?,
            _ => return Ok(false),
        }
        self.dirty = true;
        Ok(true)
    }

    /// Selects a channel, and switches it on when it is off.
    fn choose_channel(&mut self, ch: Channel) -> Result<(), String> {
        if self.channels_on()[ch.index()] { self.focus_pane_channel(ch); return Ok(()); }
        self.set(Control::SelectChannel(ch))
    }

    pub(crate) fn toggle_run(&mut self) -> Result<(), String> {
        let stopped = self.trigger().is_some_and(|t| t.status == TriggerStatus::Stopped);
        self.set(Control::Running(stopped))
    }

    pub(crate) fn toggle_card(&mut self, kind: CardKind) {
        let card = self.desk.card_mut(kind);
        card.open = !card.open;
        if card.open && kind == CardKind::Display && self.bus.screen.is_none() { self.desk.search = Search::Wanted; }
        self.dirty = true;
    }

    /// What a pane with `show` would draw now.
    fn pane_ink(&self, show: Show) -> Drawn {
        let (ch, preset) = match show {
            Show::Channel(ch) => (ch, self.preset(ch)),
            Show::View(mode, _) => (self.selected_channel(), Preset::Wave(mode)),
            Show::Math => (self.selected_channel(), Preset::Wave(RenderMode::Phase)),
        };
        let mode = if let Preset::Wave(mode) = preset { mode } else { RenderMode::Trace };
        let frames = self.plot_frames();
        let over = |kind| matches!(show, Show::Channel(_)) && self.shown_overlay(ch, kind);
        // Math, X–Y, the meters and the logic lanes follow more than the pane's own record.
        let alone = (preset.is_wave() || mode.is_spectrum()) && !over(PaneOverlay::Math) && !over(PaneOverlay::Logic);
        let views = std::array::from_fn(|i| frames[i].as_deref().filter(|_| i == ch.index() || !alone)
            .map(|f| WaveformView::of(f, if alone { mode } else { RenderMode::Trace })));
        let spectral = mode.is_spectrum() || over(PaneOverlay::Fft);
        (views, frames[ch.index()].as_deref().filter(|_| spectral).and_then(|f| self.spectrum_for(f)).map(|s| s.result_id))
    }

    /// The channels that are on, as the scope read them back.
    pub(crate) fn channels_on(&self) -> [bool; 4] { self.snapshot.as_ref().and_then(|s| s.channel_enabled).unwrap_or([false; 4]) }
}

/// The view of the spectrum card.
const LENS: Show = Show::View(RenderMode::Spectrum, 0);

/// What a pane shows: its records, and the result of its spectrum. The same again is no new picture.
type Drawn = ([Option<WaveformView>; 4], Option<u64>);

/// The widgets of the bench in place.
#[derive(Default)]
pub(crate) struct Bench {
    /// The bars above and below the signals.
    pub shell: WidgetRef,
    /// What lies over the signals: the other panes, the cursors and the cards.
    pub over: WidgetRef,
    theme: Option<display_appearance::Theme>,
    refreshed: Option<Instant>,
    pub plan: Plan,
    /// The part of the window that the signals have.
    pub canvas: Rect,
    /// What each pane last drew, and the lens after them.
    drawn: [Option<Drawn>; desktop_view::PANES.len() + 1],
    /// The logic pane's own height in the touch layout.
    logic_walk: Option<Walk>,
    pub hold: Option<desktop_actions::Hold>,
    pub carry: Option<desktop_actions::Carry>,
    /// The part of a wheel step that is left over.
    pub wheel: f64,
    /// The bar shows its long names.
    pub roomy: Option<bool>,
    /// The lines in the packet card.
    pub logged: Option<(u64, bool)>,
}

impl App {
    /// Chooses the layout for the window, and takes the bench up or down when that changes.
    pub(super) fn sync_desktop(&mut self, cx: &mut Cx) {
        let width = self.ui.window(cx, ids!(main_window)).get_inner_size(cx).x;
        let s = inst(cx);
        let on = !self.custom_layout && !self.panel.is_empty() && s.ui_mode.is_desktop(width, on_lcd(s.display_state, s.viewer));
        if on != s.desk.on {
            s.set_desktop(on);
            self.scope_stage = None;
            if let Some(mut plot) = self.panel.widget(cx, ids!(plot)).borrow_mut::<plot::DsoPlot>() {
                plot.set_stage_active(false);
            }
            self.panel.widget(cx, ids!(desktop_mount)).set_visible(cx, on);
            // The signals wait until the bench has a place for them.
            self.panel.widget(cx, ids!(scope_scene)).set_visible(cx, !on);
            if let Some(mut plot) = self.panel.widget(cx, ids!(plot)).borrow_mut::<plot::DsoPlot>() { plot.cancel_swipe(cx); }
            if !on { self.leave_bench(cx); }
            self.shown_panes = None;
            // The sheet stays open, in the other layout's place.
            self.settings_motion = SettingsMotion::default();
            self.panel.widget(cx, ids!(settings_modal)).set_visible(cx, false);
            self.ui.redraw(cx);
        }
        if !on { return; }
        let s = inst(cx);
        s.adopt_cursors();
        if s.desk.space == Space::Mixed { self.mount_logic_pane(cx); }
        let theme = inst(cx).theme;
        if self.bench.theme != Some(theme) || self.bench.shell.is_empty() { self.mount_bench(cx, theme); }
    }

    /// Gives the touch layout back its widgets as they were.
    fn leave_bench(&mut self, cx: &mut Cx) {
        for id in [ids!(scope_scene), ids!(settings_modal)] { self.panel.view(cx, id).set_walk(cx, Walk::fill()); }
        if let Some(walk) = self.bench.logic_walk { self.panel.view(cx, ids!(logic_pane)).set_walk(cx, walk); }
        self.panel.widget(cx, ids!(settings_stage)).set_visible(cx, true);
        self.show_over(cx, None);
        self.bench = Bench::default();
        if let Some(mut mount) = self.panel.widget(cx, ids!(desktop_mount)).borrow_mut::<View>() {
            mount.children.clear();
            cx.widget_tree_mark_dirty(mount.widget_uid());
        }
    }

    /// Builds the bench in the colours of a theme. All it shows comes from the instrument, so a
    /// new one takes the place of the old.
    fn mount_bench(&mut self, cx: &mut Cx, theme: display_appearance::Theme) {
        let mount = self.panel.widget(cx, ids!(desktop_mount));
        let (shell, over) = cx.with_vm(|vm| desktop_theme::build(vm, theme));
        if let Some(mut mount) = mount.borrow_mut::<View>() {
            mount.children.clear();
            mount.children.push((id!(desktop_shell), shell.clone()));
            cx.widget_tree_mark_dirty(mount.widget_uid());
        }
        self.show_over(cx, Some(over.clone()));
        self.bench = Bench { shell, over, theme: Some(theme), logic_walk: self.bench.logic_walk, ..Bench::default() };
        desktop_view::prepare(cx, &self.bench);
        self.prewarm_bench(cx);
        mount.redraw(cx);
    }

    /// Lays the bench's own parts right over the scope, below everything else the window can open.
    fn show_over(&self, cx: &mut Cx, over: Option<WidgetRef>) {
        let workspace = self.panel.widget(cx, ids!(instrument_workspace));
        if let Some(mut view) = workspace.borrow_mut::<View>() {
            view.children.retain(|(id, _)| *id != id!(desktop_over));
            if let Some(over) = over {
                let at = view.children.iter().position(|(id, _)| *id == id!(scope_scene)).map_or(0, |i| i + 1);
                view.children.insert(at, (id!(desktop_over), over));
            }
            cx.widget_tree_mark_dirty(view.widget_uid());
        };
    }

    fn workspace(&self, cx: &mut Cx) -> Rect { self.panel.widget(cx, ids!(instrument_workspace)).area().rect(cx) }

    /// Lays the Settings sheet at the right of the signals, and gives its size.
    pub(super) fn place_sheet(&mut self, cx: &mut Cx) -> Vec2d {
        let room = self.workspace(cx);
        let foot = if inst(cx).desk.foot { FOOT } else { 0. };
        let size = dvec2(SHEET.min(room.size.x), (room.size.y - BAR - foot).max(0.));
        let left = room.size.x - (size.x * self.settings_motion.amount).round();
        move_view(cx, &self.panel.view(cx, ids!(settings_modal)), dvec2(left, BAR), size);
        // The scope itself is beside the sheet, so its page needs no stage for it.
        self.panel.widget(cx, ids!(settings_stage)).set_visible(cx, false);
        size
    }

    /// Divides the canvas, and gives the part that the scope has.
    pub(super) fn bench_stage(&mut self, cx: &mut Cx) -> Option<Rect> {
        let room = self.workspace(cx);
        let s = inst(cx);
        let foot = if s.desk.foot { FOOT } else { 0. };
        let sheet = (SHEET * self.settings_motion.amount).round();
        let canvas = Rect { pos: room.pos + dvec2(0., BAR), size: room.size - dvec2(sheet, BAR + foot) };
        if canvas.size.x < 200. || canvas.size.y < 120. { return self.scope_stage; }
        let plan = s.desk.lay_out(canvas, s.channels_on(), s.math(MATH_VIEW).enabled, s.usb_gadget.open);
        let logic = (s.desk.space == Space::Mixed).then(|| s.desk.logic_cut());
        let scene = plan.scene.map(|r| Rect { pos: r.pos + dvec2(0., HEAD), size: r.size - dvec2(0., HEAD) });
        if let (Some(cut), Some(scene)) = (logic, scene) {
            let height = (scene.size.y * (1. - cut)).round();
            let pane = self.panel.view(cx, ids!(logic_pane));
            let now = pane.borrow().map(|p| p.walk);
            if let Some(walk) = now.filter(|walk| walk.height != Size::Fixed(height)) {
                self.bench.logic_walk.get_or_insert(walk);
                pane.set_walk(cx, Walk { height: Size::Fixed(height), ..walk });
            }
        }
        if self.bench.plan != plan || self.bench.canvas != canvas {
            (self.bench.plan, self.bench.canvas) = (plan, canvas);
            self.place_panes(cx, room.pos);
        }
        scene
    }

    fn place_panes(&self, cx: &mut Cx, origin: Vec2d) {
        let over = &self.bench.over;
        let plan = &self.bench.plan;
        let mut place = |id: LiveId, rect: Option<Rect>| {
            let view = over.view(cx, &[id]);
            view.set_visible(cx, rect.is_some());
            if let Some(r) = rect { move_view(cx, &view, r.pos - origin, r.size); }
        };
        place(id!(dk_scene_head), plan.scene.map(|r| Rect { size: dvec2(r.size.x, HEAD), ..r }));
        place(id!(dk_lane), plan.packets);
        place(id!(dk_canvas), Some(self.bench.canvas));
        for (i, id) in desktop_view::PANES.into_iter().enumerate() { place(id, plan.panes.get(i).map(|p| p.0)); }
        for (i, id) in desktop_view::PANES.into_iter().enumerate() {
            if let Some(mut pane) = over.widget(cx, &[id, id!(dk_plot)]).borrow_mut::<DsoBenchPane>() { pane.show(cx, plan.panes.get(i).map(|p| p.1)); };
        }
        if let Some(mut lens) = over.widget(cx, ids!(dk_lens.dk_plot)).borrow_mut::<DsoBenchPane>() { lens.show(cx, Some(LENS)); };
    }

    /// The room that the cards move in: the canvas without the heads of the uppermost panes.
    pub(crate) fn card_room(&self) -> CardRoom {
        let Rect { pos, size } = self.bench.canvas;
        let all = Rect { pos: pos + dvec2(EDGE, HEAD + EDGE), size: size - dvec2(2. * EDGE, HEAD + 2. * EDGE) };
        let mut signals = all;
        // The USB pane has the right or the lower part of the scope. In Quad other panes lie beyond it.
        if let (Some(panes), Some(stage)) = (self.shown_panes.filter(|panes| panes.usb), self.scope_stage.filter(|r| r.size.x >= size.x)) {
            let usb = stage.pos + stage.size - panes.usb_size;
            if panes.beside {
                signals.size.x = (usb.x - EDGE - all.pos.x).max(0.);
                // The packets under the trace stay in sight.
                signals.size.y = (signals.size.y - usb_strip::HEIGHT - EDGE).max(0.);
            }
            else { signals.size.y = (usb.y - EDGE - all.pos.y).max(0.); }
        }
        CardRoom { signals, all }
    }

    /// Whether the scope takes a wheel or a pinch there: cards and other panes have their own.
    pub(super) fn bench_accepts(&self, cx: &mut Cx, pos: Vec2d) -> bool {
        let room = self.card_room();
        let desk = &inst(cx).desk;
        self.scope_stage.is_some_and(|stage| stage.contains(pos))
            && !CardKind::ALL.into_iter().any(|kind| desk.card(kind).open && desk.card(kind).rect(room.of(desk.card(kind))).contains(pos))
    }

    /// Follows the instrument: the panes with each acquisition, the readings a few times a second.
    pub(super) fn tick_desktop(&mut self, cx: &mut Cx, dirty: bool) {
        if !inst(cx).desk.on { return; }
        self.search_display(cx);
        if inst(cx).desk.needs_bus() { bus_panel::follow(cx); }
        let s = inst(cx);
        if let Some(record) = s.bus.table.clone() { s.desk.log.add(&record); }
        let lens = s.desk.card(CardKind::Lens).open.then_some(LENS);
        let shows: [_; desktop_view::PANES.len() + 1] = std::array::from_fn(|i|
            if i == desktop_view::PANES.len() { lens } else { self.bench.plan.panes.get(i).map(|pane| pane.1) });
        for (i, show) in shows.into_iter().enumerate() {
            let drawn = show.map(|show| inst(cx).pane_ink(show));
            if drawn.is_some() && (dirty || drawn != self.bench.drawn[i]) {
                let id = desktop_view::PANES.get(i).copied().unwrap_or(id!(dk_lens));
                self.bench.over.widget(cx, &[id, id!(dk_plot)]).redraw(cx);
            }
            self.bench.drawn[i] = drawn;
        }
        for pane in self.panes_with_time(cx) {
            if let Some(mut plot) = pane.borrow_mut::<plot::DsoPlot>() { plot.send_bench_drag(cx); };
        }
        self.place_cards(cx);
        if inst(cx).ascii_open() { serial_ascii_widget::show(cx, &self.bench.over.widget(cx, ids!(dk_ascii))); }
        self.show_surface(cx);
        let now = Instant::now();
        if !dirty && self.bench.refreshed.is_some_and(|at| now.duration_since(at) < REFRESH) { return; }
        self.bench.refreshed = Some(now);
        self.show_bench(cx);
    }

    /// Names the display from the decoded traffic, and shows the likeliest.
    fn search_display(&mut self, cx: &mut Cx) {
        let pool = cx.task_pool();
        let s = inst(cx);
        if s.desk.search == Search::Off || s.bus.busy() || s.bus.table.is_none() { return; }
        let result = if s.desk.search == Search::Wanted {
            s.desk.search = Search::Running;
            s.bus.displays.clear();
            bus_panel::detect_displays(cx)
        } else {
            s.desk.search = Search::Off;
            match s.bus.displays.first().map(|found| found.spec) { Some(spec) => s.bus.apply_display(&pool, spec), None => Ok(()) }
        };
        self.report(result);
    }

    /// The plots of the bench beside the scope's own that are in place.
    pub(crate) fn panes_with_time(&self, cx: &mut Cx) -> Vec<WidgetRef> {
        desktop_view::PANES.into_iter().take(self.bench.plan.panes.len())
            .filter_map(|id| self.bench.over.widget(cx, &[id, id!(dk_plot)]).borrow::<DsoBenchPane>().map(|pane| pane.plot.clone())).collect()
    }

    pub(crate) fn card_place(&self, cx: &mut Cx, kind: CardKind) -> Rect {
        let card = inst(cx).desk.card(kind);
        card.rect(self.card_room().of(card))
    }

    pub(crate) fn place_cards(&self, cx: &mut Cx) {
        let (room, origin) = (self.card_room(), self.workspace(cx).pos);
        inst(cx).gizmos.card_room = room;
        for kind in CardKind::ALL {
            let card = inst(cx).desk.card(kind);
            let view = self.bench.over.view(cx, &[desktop_view::CARDS[kind as usize]]);
            if view.visible() != card.open { view.set_visible(cx, card.open); }
            if card.open {
                let r = card.rect(room.of(card));
                move_view(cx, &view, r.pos - origin, r.size);
            }
        }
    }

    pub(crate) fn resize_card(&self, cx: &mut Cx, kind: CardKind, to: Vec2d) {
        let room = self.card_room();
        let card = inst(cx).desk.card_mut(kind);
        if let Some(least) = kind.least() { card.resize(room.of(*card), to, least); }
    }
}

/// Lays a view of an overlay at a place, and draws it anew only when that changes.
pub(crate) fn move_view(cx: &mut Cx, view: &ViewRef, at: Vec2d, size: Vec2d) {
    let walk = Walk { margin: Inset { left: at.x, top: at.y, right: 0., bottom: 0. }, ..Walk::fixed(size.x, size.y) };
    let same = view.borrow().is_none_or(|v| v.walk.width == walk.width && v.walk.height == walk.height && v.walk.margin.left == at.x && v.walk.margin.top == at.y);
    if !same { view.set_walk(cx, walk); }
}

#[cfg(test)]
#[path = "desktop_tests.rs"]
mod tests;
