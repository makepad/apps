//! The two layouts of the DSO: the touch screen of the instrument, and a desktop bench with its
//! controls around the live signals. Both show the one `Instrument`; the bench adds only what it
//! looks at (`Desk`).
use super::*;
use crate::{bus_decode::Protocol, desktop_log::Log};

/// The narrowest window that holds the bench with both side panels.
pub(crate) const DESKTOP_WIDTH: f64 = 1050.;
/// How often the bench's readings follow the instrument.
const REFRESH: Duration = Duration::from_millis(150);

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

/// Whether this app draws on the instrument's built-in screen. With that screen switched off the
/// app has the HDMI monitor to itself.
fn on_lcd(display: Option<display_appearance::DisplayState>) -> bool {
    let embedded = cfg!(any(makepad_os, target_os = "none")) || cfg!(target_os = "linux") && std::env::var_os("MAKEPAD_DSO_PANEL").is_some();
    embedded && !display.is_some_and(|d| d.monitor && d.panel == display_appearance::PanelPower::Off
        && d.output == display_appearance::HdmiOutputMode::Scope1080p)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Space { #[default] Scope, Mixed, Spectrum, Quad }

impl Space {
    pub(crate) const ALL: [Self; 4] = [Self::Scope, Self::Mixed, Self::Spectrum, Self::Quad];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Tab { #[default] Input, Trigger, Decode, Bench, System }

impl Tab {
    pub(crate) const ALL: [Self; 5] = [Self::Input, Self::Trigger, Self::Decode, Self::Bench, Self::System];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum DockTab { #[default] Log, Statistics, Display, Bench }

impl DockTab {
    pub(crate) const ALL: [Self; 4] = [Self::Log, Self::Statistics, Self::Display, Self::Bench];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Filter { #[default] All, Bus(Protocol), Errors }

impl Filter {
    pub(crate) const ALL: [Self; 5] = [Self::All, Self::Bus(Protocol::I2c), Self::Bus(Protocol::Spi), Self::Bus(Protocol::Uart), Self::Errors];
}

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
        let (layout, groups) = if space == Space::Quad { (ChannelLayout::Grid, [0, 1, 2, 3]) } else { (ChannelLayout::Overlay, [0; 4]) };
        Self { layout, groups, modes: [RenderMode::Trace; 4], meters: [false; 4] }
    }
    fn read(s: &Instrument) -> Self {
        Self { layout: s.channel_layout, groups: s.view_groups, modes: s.channel_modes, meters: s.channel_meters }
    }
    fn apply(self, s: &mut Instrument) {
        (s.channel_layout, s.view_groups, s.channel_modes, s.channel_meters) = (self.layout, self.groups, self.modes, self.meters);
        s.dirty = true;
    }
}

/// What the bench shows and where.
pub(crate) struct Desk {
    /// The bench is in place of the touch layout.
    pub on: bool,
    pub space: Space,
    pub tab: Tab,
    pub dock_tab: DockTab,
    pub filter: Filter,
    pub rail: bool,
    pub inspector: bool,
    pub dock: bool,
    pub ribbon: bool,
    /// The signals have the whole window between the toolbar and the status bar.
    pub maximized: bool,
    /// The folded sections, by their place in `desktop_view::SECTIONS`.
    pub folded: u32,
    pub log: Log,
    /// The chosen protocol is decoded while something shows its frames.
    pub bus: bool,
    /// The stored references drawn with the traces: slots A and B.
    pub refs: [bool; 2],
    /// The bench script's report is hidden until the next run.
    pub bench_cleared: bool,
    pub notice: String,
    /// The traces of the touch layout while the bench is up.
    touch: Option<Arrangement>,
    spaces: [Arrangement; 4],
}

impl Default for Desk {
    fn default() -> Self {
        Self { on: false, space: Space::Scope, tab: Tab::Input, dock_tab: DockTab::Log, filter: Filter::All, rail: true, inspector: true,
            dock: true, ribbon: true, maximized: false, folded: 0, log: Log::default(), bus: false, refs: [false; 2], bench_cleared: false, notice: String::new(),
            touch: None, spaces: Space::ALL.map(Arrangement::first) }
    }
}

impl Desk {
    fn shows(&self, tab: Tab) -> bool { self.on && self.inspector && !self.maximized && self.tab == tab }
    fn docks(&self, tab: DockTab) -> bool { self.on && self.dock && !self.maximized && self.dock_tab == tab }
    pub(crate) fn rail_shown(&self) -> bool { self.rail && !self.maximized }
    pub(crate) fn inspector_shown(&self) -> bool { self.inspector && !self.maximized }
    pub(crate) fn dock_shown(&self) -> bool { self.dock && !self.maximized }
    pub(crate) fn ribbon_shown(&self) -> bool { self.ribbon && !self.maximized }
    /// The instrument reads these only while something shows them.
    pub(crate) fn needs_generator(&self) -> bool { self.on && self.rail_shown() || self.shows(Tab::Bench) }
    pub(crate) fn needs_trigger_path(&self) -> bool { self.shows(Tab::Trigger) }
    pub(crate) fn needs_logic(&self) -> bool { self.on && (self.space == Space::Mixed || self.bus && self.needs_bus()) }
    /// Something shows the frames of the bus or the display it drives.
    pub(crate) fn needs_bus(&self) -> bool {
        self.on && self.space == Space::Mixed || self.docks(DockTab::Log) || self.docks(DockTab::Display) || self.shows(Tab::Decode)
    }
    pub(crate) fn needs_statistics(&self) -> bool { self.docks(DockTab::Statistics) }
    /// Time above and frequency below in one pane.
    pub(crate) fn split(&self) -> bool { self.on && self.space == Space::Spectrum }
}

impl Instrument {
    /// Puts the bench up or takes it down. The acquisition and every instrument setting stay as they are.
    fn set_desktop(&mut self, on: bool) {
        if self.desk.on == on { return; }
        // Pages of the touch layout close with it, and stop what they drive.
        self.set_focus(true);
        self.desk.on = on;
        self.link_screens();
        if on {
            self.desk.touch = Some(Arrangement::read(self));
            self.desk.spaces[self.desk.space as usize].apply(self);
        } else {
            self.keep_space();
            if let Some(touch) = self.desk.touch.take() { touch.apply(self); }
            self.replay.close();
        }
        self.dirty = true;
    }

    fn keep_space(&mut self) { self.desk.spaces[self.desk.space as usize] = Arrangement::read(self); }

    pub(crate) fn set_space(&mut self, space: Space) {
        if self.desk.space == space { return; }
        self.keep_space();
        self.desk.space = space;
        self.desk.spaces[space as usize].apply(self);
    }

    /// Shows another tab. Leaving the Bench tab ends an electrical replay, as closing its page does.
    pub(crate) fn set_desk_tab(&mut self, tab: Tab) {
        if self.desk.tab == Tab::Bench && tab != Tab::Bench { self.replay.close(); }
        (self.desk.tab, self.desk.inspector, self.desk.maximized) = (tab, true, false);
        self.dirty = true;
    }

    pub(crate) fn open_dock(&mut self, tab: DockTab) {
        (self.desk.dock_tab, self.desk.dock, self.desk.maximized) = (tab, true, false);
        self.dirty = true;
    }

    /// The channels a view key changes: those that share the selected channel's pane.
    fn viewed(&self) -> u8 { self.group_mask(self.selected_channel()) }

    pub(crate) fn set_desk_view(&mut self, view: Preset) {
        let mask = self.viewed();
        for ch in CHANNELS { if mask & 1 << ch.index() != 0 { self.set_preset(ch, view); } }
    }

    /// Follows requests that open a page of the touch layout: the same controls have a tab here.
    fn adopt_pages(&mut self) {
        let tab = if self.trigger_menu { Tab::Trigger }
            else if self.generator_open || self.fra.open || self.replay.open && !self.focus { Tab::Bench }
            else if self.network.open || self.confirm_default && !self.focus { Tab::System }
            else if std::mem::take(&mut self.logic_tab_requested) { Tab::Decode }
            else if let Some(ch) = self.requested_channel_tab.take() { self.focus_pane_channel(ch); Tab::Input }
            else { return self.focus_bench() };
        if self.network.open { self.network.visibility(false); }
        (self.trigger_menu, self.generator_open, self.fra.open) = (false, false, false);
        self.set_desk_tab(tab);
        self.focus_bench();
    }

    /// The bench has no page that covers the signals, so they always have the focus.
    fn focus_bench(&mut self) {
        self.dirty |= !self.focus;
        self.focus = true;
    }

    /// The keys of the bench. False when the key is not one of them.
    pub(crate) fn desk_key(&mut self, key: KeyCode) -> Result<bool, String> {
        let toggle = |shown: &mut bool, maximized: &mut bool| {
            *shown = !*shown || *maximized;
            *maximized = false;
        };
        match key {
            KeyCode::Space => {
                let stopped = self.trigger().is_some_and(|t| t.status == TriggerStatus::Stopped);
                self.set(Control::Running(stopped))?;
            }
            KeyCode::KeyS => self.set(Control::Single)?,
            KeyCode::KeyC => self.toggle_desk_cursors()?,
            KeyCode::KeyB => toggle(&mut self.desk.dock, &mut self.desk.maximized),
            KeyCode::KeyI => toggle(&mut self.desk.inspector, &mut self.desk.maximized),
            KeyCode::KeyL => toggle(&mut self.desk.rail, &mut self.desk.maximized),
            KeyCode::Escape => self.desk.maximized = false,
            KeyCode::Key1 => self.open_input(Channel::Ch1),
            KeyCode::Key2 => self.open_input(Channel::Ch2),
            KeyCode::Key3 => self.open_input(Channel::Ch3),
            KeyCode::Key4 => self.open_input(Channel::Ch4),
            _ => return Ok(false),
        }
        self.dirty = true;
        Ok(true)
    }

    /// Selects a channel and shows its controls. One that is off keeps its state.
    pub(crate) fn open_input(&mut self, ch: Channel) {
        if !self.focus_pane_channel(ch) { self.remember_channel(Some(ch)); }
        self.set_desk_tab(Tab::Input);
    }

    pub(crate) fn toggle_desk_cursors(&mut self) -> Result<(), String> {
        let off = self.cursors.mode_name() != "off";
        loop {
            if !self.cycle_cursors() { return Err("Choose a waveform view for cursors".into()); }
            if !off || self.cursors.mode_name() == "off" { return Ok(()); }
        }
    }
}

/// The widgets of the bench in place.
#[derive(Default)]
pub(crate) struct Bench {
    pub shell: WidgetRef,
    theme: Option<display_appearance::Theme>,
    refreshed: Option<Instant>,
    /// The arrangement of the middle that is on the screen.
    pub room: Option<desktop_view::Room>,
    /// The lines in the log's table.
    pub logged: Option<(u64, Filter)>,
}

impl App {
    /// Chooses the layout for the window, and takes the bench up or down when that changes.
    pub(super) fn sync_desktop(&mut self, cx: &mut Cx) {
        let width = self.ui.window(cx, ids!(main_window)).get_inner_size(cx).x;
        let s = inst(cx);
        let on = !self.custom_layout && !self.panel.is_empty() && s.ui_mode.is_desktop(width, on_lcd(s.display_state));
        if on != s.desk.on {
            s.set_desktop(on);
            self.scope_stage = None;
            self.panel.widget(cx, ids!(desktop_mount)).set_visible(cx, on);
            // The signals wait until the bench has a place for them.
            self.panel.widget(cx, ids!(scope_scene)).set_visible(cx, !on);
            if let Some(mut plot) = self.panel.widget(cx, ids!(plot)).borrow_mut::<plot::DsoPlot>() { plot.cancel_swipe(cx); }
            if !on { self.panel.view(cx, ids!(scope_scene)).set_walk(cx, Walk::fill()); }
            self.shown_panes = None;
            self.settings_motion = SettingsMotion::default();
            self.panel.widget(cx, ids!(settings_modal)).set_visible(cx, false);
            self.ui.redraw(cx);
        }
        if !on { return; }
        inst(cx).adopt_pages();
        if inst(cx).desk.space == Space::Mixed { self.mount_logic_pane(cx); }
        let theme = inst(cx).theme;
        if self.bench.theme != Some(theme) || self.bench.shell.is_empty() { self.mount_bench(cx, theme); }
    }

    /// Builds the bench in the colours of a theme. All it shows comes from the instrument, so a
    /// new one takes the place of the old.
    fn mount_bench(&mut self, cx: &mut Cx, theme: display_appearance::Theme) {
        let mount = self.panel.widget(cx, ids!(desktop_mount));
        let shell = cx.with_vm(|vm| desktop_theme::shell(vm, theme));
        if let Some(mut mount) = mount.borrow_mut::<View>() {
            mount.children.clear();
            mount.children.push((id!(desktop_shell), shell.clone()));
            cx.widget_tree_mark_dirty(mount.widget_uid());
        }
        self.bench = Bench { shell, theme: Some(theme), ..Bench::default() };
        desktop_view::prepare(cx, &self.bench.shell);
        mount.redraw(cx);
    }

    /// Lays the scope over the bench's canvas and shows new readings.
    pub(super) fn tick_desktop(&mut self, cx: &mut Cx, dirty: bool) {
        if !inst(cx).desk.on { return; }
        if inst(cx).desk.needs_bus() { bus_panel::follow(cx); }
        let s = inst(cx);
        if let Some(record) = s.bus.table.clone() { s.desk.log.add(&record); }
        if s.desk.needs_statistics() { for ch in CHANNELS { s.start_statistics(ch); } }
        let now = Instant::now();
        if !dirty && self.bench.refreshed.is_some_and(|at| now.duration_since(at) < REFRESH) { return; }
        self.bench.refreshed = Some(now);
        self.show_bench(cx);
    }

    /// The part of the window the signals have in the bench; none until it has been drawn.
    pub(super) fn bench_stage(&self, cx: &mut Cx) -> Option<Rect> {
        let canvas = self.bench.shell.view(cx, ids!(dk_canvas)).area().rect(cx);
        (canvas.size.x > 100. && canvas.size.y > 60.).then_some(canvas)
    }
}

#[cfg(test)]
#[path = "desktop_tests.rs"]
mod tests;
