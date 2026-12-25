//! The screen protocol carries presentation choices and normalized pointer movement.
//! Both processes render their own calibrated acquisition. Applying a packet never queues SCPI.
use super::*;
use makepad_widgets::makepad_platform::makepad_micro_serde::*;

const VERSION: u8 = 1;
// The high bit of the V1 appearance generation carries the fixed-numbers flag.
// V1 peers still receive the effective overlay boolean and the same packet size.
const FIXED_NUMBERS: u64 = 1 << 63;
const SHOW_FPS: u64 = 1 << 62;
const GENERATION_MASK: u64 = !(FIXED_NUMBERS | SHOW_FPS);
const LAYOUTS: [ChannelLayout; 4] = [ChannelLayout::Overlay, ChannelLayout::Rows, ChannelLayout::Columns, ChannelLayout::Grid];
const COMPARE: [spectrum::CompareMode; 3] = [spectrum::CompareMode::Live, spectrum::CompareMode::Average, spectrum::CompareMode::MaxHold];
use display_appearance::{Grid, Page};
const GRIDS: [Grid; 3] = [Grid::Full, Grid::Half, Grid::None];
// The page each V1 code opens. Codes 1 and 2 were the plot and phosphor pages, 7 the themes.
const PAGES: [Page; 8] = [Page::System, Page::Waveform, Page::Waveform, Page::Screen, Page::Waveform,
    Page::Acquisition, Page::History, Page::System];
const ORIGINAL_APPEARANCE_PAGES: u8 = 5;
fn page_code(page: Page) -> u8 {
    match page { Page::System => 0, Page::Screen => 3, Page::Waveform => 4, Page::Acquisition => 5, Page::History => 6,
        // Each screen has its own Wi-Fi. The others show the page it lies under.
        Page::Wifi => 0 }
}
// These parent codes are part of the V1 frame, independent of the local directory.
fn legacy_settings_parent(code: u8) -> Option<u8> {
    match code { 7 => Some(1), 5 | 6 => Some(0), _ => None }
}
const SETTINGS_WINDOW_TAG: u32 = u32::from_be_bytes(*b"DSO\0");
const RAW_TOOLS: [raw_record::Tool; 5] = [raw_record::Tool::Zoom, raw_record::Tool::Test,
    raw_record::Tool::Reference, raw_record::Tool::Histogram, raw_record::Tool::Search];

fn slot<T: PartialEq>(choices: &[T], value: T) -> u8 {
    choices.iter().position(|v| v == &value).expect("exhaustive screen choices") as u8
}

#[derive(Clone, Copy, Debug, PartialEq, SerBin, DeBin)]
pub struct Slide {
    pub channel: u8,
    pub position: i16,
    pub phase: u8, // dragging, returning, committing previous, committing next
}
impl Slide {
    pub(crate) fn new(index: usize, fraction: f64, phase: u8) -> Self {
        Self { channel: index as u8, position: (fraction.clamp(-1., 1.) * 32767.).round() as i16, phase }
    }
    pub(crate) fn fraction(self) -> f64 { f64::from(self.position) / 32767. }
}

#[derive(Clone, Copy, PartialEq, SerBin, DeBin)]
pub struct CursorPositions {
    pub axis: u8,
    pub times: [Option<[f64; 2]>; 4],
    pub voltages: [Option<[f64; 2]>; 4],
}

#[derive(Clone, Copy, PartialEq, SerBin, DeBin)]
struct Menu {
    channel: u8, system: u8, logic: bool, timing: u8, statistics: bool, bus: bool,
    bus_config: bool, bus_keypad: bool, picker: u8, rails: bool, secondary: bool,
    pattern_input: u8, appearance: u8,
}

// The v1 System byte was a bool (zero is false, every nonzero byte is true).
// Preserve 0/1 and the original frame length. An original viewer shows System
// for each new subpage and continues to mirror all the other fields.
use component_meter::Mode;
const COMPONENT_MODES: [Mode;5] = [Mode::Continuity, Mode::Resistance, Mode::Capacitance, Mode::Diode, Mode::Impedance];
const FIRST_COMPONENT: u8 = 2;
// Each block uses COMPONENT_MODES order. The original component pages mean 1 kΩ.
const COMPONENT_RANGES: [(u8, u32); 3] = [(FIRST_COMPONENT, 1_000), (22, 10_000), (27, 100_000)];
const REPLAY_PAGE: u8 = 7;
const NETWORK_PAGE:u8=8;
const FIRST_VOLTAGE: u8 = 9;
const FIRST_AUDIO: u8 = 16;

impl Menu {
    fn audio(self) -> Option<(audio_panel::View,bool)> {
        let v=self.system.checked_sub(FIRST_AUDIO)?;
        (v<6).then(|| (audio_panel::View::ALL[usize::from(v%3)],v>=3))
    }
    fn component(self) -> Option<(Mode, u32)> {
        COMPONENT_RANGES.iter().find_map(|&(first, ohms)| {
            let index = usize::from(self.system.checked_sub(first)?);
            COMPONENT_MODES.get(index).map(|&mode| (mode, ohms))
        })
    }
    fn voltage_channel(self) -> Option<Channel> {
        CHANNELS.get(usize::from(self.system.checked_sub(FIRST_VOLTAGE)?)).copied()
    }
    fn fixture_page(fixture: &component_panel::Panel) -> u8 {
        if let Some(ch) = fixture.voltage_input {
            return FIRST_VOLTAGE + ch.index() as u8;
        }
        COMPONENT_RANGES.iter()
            .find(|&&(_, ohms)| ohms == fixture.reference_ohms)
            .map_or(1, |&(first, _)| first + slot(&COMPONENT_MODES, fixture.mode))
    }
    fn read(app: &App, s: &Instrument) -> Self {
        Self { channel: app.settings_channel.unwrap_or(Channel::Ch1).index() as u8,
            system: if s.network.open { NETWORK_PAGE } else if s.audio.open { FIRST_AUDIO + slot(&audio_panel::View::ALL,s.audio.view) + 3*u8::from(s.audio.help) } else if s.replay.open { REPLAY_PAGE } else if s.fixture.open { Self::fixture_page(&s.fixture) } else { u8::from(app.settings_system) }, logic: !s.network.open && !s.audio.open && !s.replay.open && !s.fixture.open && app.settings_logic, timing: match app.channel_page { ChannelPage::Main | ChannelPage::Tools => 0, ChannelPage::Measurements | ChannelPage::Statistics => 1 },
            statistics: app.channel_page == ChannelPage::Statistics, bus: app.settings_bus, bus_config: app.bus_config_open,
            bus_keypad: app.bus_keypad_open, picker: match app.trigger_page { TriggerPage::Main => 0, TriggerPage::Conditions => 2 },
            rails: false, secondary: false, pattern_input: app.pattern_input as u8,
            appearance: page_code(app.appearance_page) }
    }
    fn apply_component(self, fixture: &mut component_panel::Panel) {
        if fixture.armed() { return; }
        // Local menu-close also stops the stimulus. A peer only selects a passive view.
        if let Some(ch) = self.voltage_channel() {
            if fixture.voltage_input != Some(ch) { let _ = fixture.select_voltage(ch); }
            fixture.open = true;
        } else if let Some((mode, ohms)) = self.component() {
            if fixture.voltage_input.is_some() || fixture.mode != mode { let _ = fixture.select(mode); }
            if fixture.reference_ohms != ohms { let _ = fixture.select_reference(ohms); }
            fixture.open = true;
        } else {
            fixture.open = false;
        }
    }
    fn apply(self, app: &mut App, s: &mut Instrument) {
        self.apply_component(&mut s.fixture);
        s.network.visibility(self.system==NETWORK_PAGE);
        s.audio.visibility(self.audio().is_some());
        if let Some((view,help))=self.audio(){s.audio.view=view;s.audio.help=help;}
        // A peer only selects the page. Each viewer owns its saved samples and
        // the holder of an electrical lease chooses when to release it.
        if !s.replay.holds_output() {
            if self.system == REPLAY_PAGE { s.replay.open = true; }
            else if s.replay.open { s.replay.close(); }
        }
        app.settings_channel = Some(CHANNELS[self.channel as usize]);
        app.settings_system = self.system != 0;
        app.settings_logic = self.logic;
        app.settings_views = false;
        app.settings_usb = false;
        app.channel_page = match self.timing {
            1 if self.statistics => ChannelPage::Statistics,
            1 => ChannelPage::Measurements, _ => ChannelPage::Main,
        };
        app.settings_bus = self.bus;
        app.bus_config_open = self.bus_config;
        app.bus_keypad_open = self.bus_keypad;
        app.trigger_page = if self.picker == 2 { TriggerPage::Conditions } else { TriggerPage::Main };
        app.pattern_input = self.pattern_input as usize;
        if page_code(app.appearance_page) != self.appearance { app.appearance_page = PAGES[self.appearance as usize]; }
    }
    fn label(self, trigger: bool) -> &'static str {
        if trigger { "trigger" } else if self.logic { "logic" } else if self.audio().is_some() { "audio" } else if self.system == NETWORK_PAGE { "network" } else if self.system == REPLAY_PAGE { "replay" } else if self.component().is_some() || self.voltage_channel().is_some() { "component" } else if self.system != 0 { "system" }
        else { ["ch1","ch2","ch3","ch4"][usize::from(self.channel)] }
    }
}

#[derive(Clone, Copy, PartialEq, SerBin, DeBin)]
struct Appearance {
    theme: u8, grid: u8, brightness: u8, intensity: u8, cursor: u8, transparency: u8, scale: bool,
    grade: bool, dots: bool, persistence: u8, hold: bool, clear_generation: u64,
    weight: f64, depth: f64, colors: [Option<[f32; 4]>; 4],
}

impl Appearance {
    fn read(s: &Instrument) -> Self {
        let a = s.appearance;
        Self { theme: s.theme as u8, grid: slot(&GRIDS, a.grid), brightness: a.grid_brightness, intensity: a.trace_intensity,
            cursor: a.cursor_brightness, transparency: a.transparency, scale: a.show_scale, grade: a.color_grade,
            dots: a.sample_dots, persistence: slot(&persistence::Persistence::ALL, a.persistence), hold: a.hold_history,
            clear_generation: (a.phosphor_epoch & GENERATION_MASK) | FIXED_NUMBERS | if s.show_fps { SHOW_FPS } else { 0 },
            weight: s.trace_weight, depth: s.waterfall_depth,
            colors: s.trace_colors.map(|c| c.map(|v| [v.x, v.y, v.z, v.w])) }
    }
    fn valid(&self) -> bool {
        usize::from(self.theme) < display_appearance::Theme::ALL.len() && self.grid < 3 && self.persistence < 10 && self.brightness <= 100 && (1..=100).contains(&self.intensity)
            && self.cursor <= 100 && self.transparency <= 100 && (1.0..=6.0).contains(&self.weight)
            && (0.2..=1.0).contains(&self.depth) && self.colors.iter().flatten().flatten().all(|c| (0.0..=1.0).contains(c))
    }
    fn apply(self, s: &mut Instrument) {
        s.show_fps = self.clear_generation & SHOW_FPS != 0;
        s.apply_peer_theme(display_appearance::Theme::ALL[usize::from(self.theme)]);
        s.appearance = display_appearance::Appearance { grid: GRIDS[self.grid as usize], grid_brightness: self.brightness,
            trace_intensity: self.intensity, cursor_brightness: self.cursor, transparency: self.transparency,
            show_scale: self.scale, color_grade: self.grade, sample_dots: self.dots,
            persistence: persistence::Persistence::ALL[self.persistence as usize], hold_history: self.hold, phosphor_epoch: self.clear_generation & GENERATION_MASK };
        s.trace_weight = self.weight;
        s.waterfall_depth = self.depth;
        s.trace_colors = self.colors.map(|c| c.map(|v| vec4f(v[0], v[1], v[2], v[3])));
    }
}

#[derive(Clone, Copy, PartialEq, SerBin, DeBin)]
struct Display {
    modes: [u8; 4], meters: [u8; 4], layout: u8, last_multiview: u8, groups: [u8; 4],
    selected: u8, order: [u8; 4], axes: [[u8; 2]; 4], markers: [bool; 4], comparison: [u8; 4],
    focus: bool, overlays: bool, lock: bool, zoom: bool, trigger: bool, path: bool, generator: bool, fra: bool,
    confirmation: bool, fra_inputs: [u8; 2], appearance: Appearance, cursors: CursorPositions,
    history: Option<u64>, raw_id: Option<u64>, raw_source: Option<u8>, raw_tool: u8, raw_window: [u32; 2], raw_editor: bool, raw_slot: u8,
    statistics: [([u8; 2], u8, u32); 4],
}

impl Display {
    fn read(s: &Instrument) -> Self {
        let index = |c: Channel| c.index() as u8;
        // V1 reads every nonzero meter byte as its original DC/history page.
        // Bit 0 still selects that page. Bit 1 marks Multimeter as the channel mode.
        Self { modes: s.channel_modes.map(|mode| if mode == RenderMode::Multimeter { 0 } else { slot(&RenderMode::ALL, mode) }),
            meters: std::array::from_fn(|i| u8::from(s.channel_meters[i]) | (u8::from(s.channel_modes[i] == RenderMode::Multimeter) << 1)),
            layout: slot(&LAYOUTS, s.channel_layout), last_multiview: slot(&LAYOUTS, s.last_multiview),
            groups: s.view_groups, selected: index(s.selected_channel()), order: s.focus_order.map(index),
            axes: s.phase_inputs.map(|pair| pair.map(index)), markers: s.fft_markers,
            comparison: s.fft_comparison.map(|m| slot(&COMPARE, m)), focus: s.focus, overlays: s.overlays_visible,
            lock: s.touch_locked, zoom: s.wave_zoom, trigger: s.trigger_menu, path: s.trigger_path_open,
            generator: s.generator_open, fra: s.fra.open, confirmation: s.confirm_default, fra_inputs: s.fra.inputs.map(index),
            appearance: Appearance::read(s), cursors: s.cursors.screen_positions(), history: s.history_record(),
            raw_id: s.raw.record.as_ref().map(|r| r.id).or(s.peer_raw.filter(|(ch,_)| s.raw.source == Some(*ch)).map(|(_,id)|id)),
            raw_source: s.raw.source.map(index),
            raw_tool: slot(&RAW_TOOLS, s.raw.tool), raw_window: if s.raw.source.is_some() { [s.raw.window.first as u32, s.raw.window.last as u32] } else if s.audio.open { [0,(s.audio.reference as f32).to_bits()] } else { [0, 0] },
            raw_editor: s.raw.edit_reference, raw_slot: s.raw.refs.selected as u8,
            statistics: s.statistics.each_ref().map(|v| (v.gate, slot(&gated_measurement::Metric::ALL, v.metric), v.window as u32)) }
    }
    fn valid(&self) -> bool {
        let mut order = self.order;
        order.sort_unstable();
        self.modes.iter().zip(self.meters).all(|(&mode, meter)| meter < 4 && if meter & 2 != 0 {
            mode == 0
        } else { RenderMode::ALL.get(usize::from(mode)).is_some_and(|&m| m != RenderMode::Multimeter) })
            && self.layout < 4 && self.last_multiview < 4
            && self.groups.iter().all(|&n| n < 4 && self.groups[n as usize] == n) && self.selected < 4 && order == [0,1,2,3]
            && self.axes.iter().all(|p| p[0] < 4 && p[1] < 4 && p[0] != p[1]) && self.comparison.iter().all(|&m| m < 3)
            && self.fra_inputs[0] < 4 && self.fra_inputs[1] < 4 && self.fra_inputs[0] != self.fra_inputs[1]
            && self.appearance.valid() && self.cursors.axis < 3 && self.cursors.times.iter().chain(&self.cursors.voltages)
                .flatten().flatten().all(|n| n.is_finite())
            && self.raw_source.is_none_or(|i| i < 4) && self.raw_tool < 5 && self.raw_slot < 10
            && self.raw_window[0] <= self.raw_window[1]
            && self.statistics.iter().all(|(g, m, w)| g[0] < g[1] && g[1] <= 100 && usize::from(*m) < gated_measurement::Metric::ALL.len() && (1..=4096).contains(w))
    }
    fn apply(self, s: &mut Instrument) {
        s.channel_modes = std::array::from_fn(|i| if self.meters[i] & 2 != 0 {
            RenderMode::Multimeter
        } else { RenderMode::ALL[self.modes[i] as usize] });
        s.channel_meters = self.meters.map(|meter| meter & 1 != 0);
        s.channel_layout = LAYOUTS[self.layout as usize];
        s.last_multiview = LAYOUTS[self.last_multiview as usize];
        s.view_groups = self.groups;
        let selected = CHANNELS[self.selected as usize];
        if s.selected_channel() != selected { s.pane_channel = None; s.peer_channel = Some(selected); }
        s.focus_order = self.order.map(|i| CHANNELS[i as usize]);
        s.phase_inputs = self.axes.map(|p| p.map(|i| CHANNELS[i as usize]));
        s.fft_markers = self.markers;
        s.fft_comparison = self.comparison.map(|i| COMPARE[i as usize]);
        s.focus = self.focus;
        s.overlays_visible = self.overlays;
        s.touch_locked = self.lock;
        s.wave_zoom = self.zoom;
        s.trigger_menu = self.trigger;
        s.trigger_path_open = self.path;
        s.generator_open = self.generator;
        s.fra.open = self.fra;
        s.fra.inputs = self.fra_inputs.map(|i| CHANNELS[i as usize]);
        s.confirm_default = self.confirmation;
        s.pending_plot_tap = None;
        s.requested_channel_tab = None;
        s.logic_tab_requested = false;
        s.cursors.apply_screen_positions(self.cursors);
        self.appearance.apply(s);
        let source = self.raw_source.map(|i| CHANNELS[i as usize]);
        s.record_history.select_shared(self.history);
        if source != s.raw.source || source.is_some() && self.raw_id != s.raw.record.as_ref().map(|r| r.id) {
            if let Some(ch) = source {
                let frame = self.raw_id.and_then(|id| s.record_history.channel_at(id, ch)
                    .or_else(|| s.acquired_frames()[ch.index()].clone().filter(|f| f.hardware_frames == id)));
                s.raw.freeze(ch, frame.as_deref(), s.capture.as_ref().and_then(Capture::session_started));
                s.peer_raw = self.raw_id.map(|id| (ch, id));
                if self.raw_id.is_some() && s.raw.record.is_none() {
                    s.raw.message = Some("Shared RAW record unavailable on this display".into());
                }
            } else { s.close_raw(); s.peer_raw = None; }
        }
        if source.is_some() {
            let mut first = self.raw_window[0] as usize;
            let mut last = self.raw_window[1] as usize;
            if let Some(record) = &s.raw.record {
                last = last.clamp(1, record.data.samples.len() - 1);
                first = first.min(last - 1);
            }
            s.raw.window = raw_record::Window { first, last };
        }
        s.raw.tool = RAW_TOOLS[self.raw_tool as usize];
        s.raw.edit_reference = self.raw_editor;
        s.raw.refs.selected = usize::from(self.raw_slot);
        for (i, (gate, m, window)) in self.statistics.into_iter().enumerate() {
            let stats = &mut s.statistics[i];
            let metric = gated_measurement::Metric::ALL[m as usize];
            if (stats.gate, stats.metric, stats.window) != (gate, metric, window as usize) {
                stats.configure(gate, metric, window as usize);
            }
        }
        s.dirty = true;
    }
}

const METER_FUNCTIONS: [Option<Mode>; 6] = [
    Some(Mode::Resistance), Some(Mode::Continuity), Some(Mode::Capacitance),
    Some(Mode::Diode), Some(Mode::Impedance), None,
];

#[derive(Clone, Copy, PartialEq)]
struct GridMeter { functions: [Option<Mode>; 4], reference: u32 }

impl Default for GridMeter {
    fn default() -> Self { Self { functions: [Some(Mode::Resistance); 4], reference: 1_000 } }
}

impl GridMeter {
    fn read(s: &Instrument) -> Self { Self { functions: s.meter_functions, reference: s.fixture.reference_ohms } }

    fn encode(self) -> [u8; 8] {
        let [a,b,c,d] = self.functions.map(|f| slot(&METER_FUNCTIONS, f));
        [b'D', b'M', 1, a, b, c, d, slot(&[1_000, 10_000, 100_000], self.reference)]
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        let &[b'D', b'M', 1, a, b, c, d, range] = bytes else { return None };
        let function = |index: u8| METER_FUNCTIONS.get(usize::from(index)).copied();
        Some(Self { functions: [function(a)?, function(b)?, function(c)?, function(d)?],
            reference: *[1_000, 10_000, 100_000].get(usize::from(range))? })
    }

    fn apply(self, s: &mut Instrument) {
        if s.fixture.armed() { return; }
        if s.fixture.reference_ohms != self.reference {
            let _ = s.fixture.select_reference(self.reference);
        }
        s.meter_functions = self.functions;
        s.dirty = true;
    }
}

/// One channel's swipe set, and the settings pages V1 has no field for. They travel in the RAW
/// window, which V1 reads only while its RAW inspector is open.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Extras { channel: u8, set: SwipeSet, views: bool, usb: bool, tools: bool }

const EXTRAS_TAG: u32 = 0xfd << 24;
const NO_VIEW: u32 = 10;

impl Extras {
    fn read(app: &App, s: &Instrument, slide: Option<Slide>) -> Self {
        let ch = if let Some(slide) = slide { CHANNELS[usize::from(slide.channel)] }
            else if !s.focus && !app.settings_views { app.settings_channel.unwrap_or(Channel::Ch1) }
            else { s.selected_channel() };
        Self { channel: ch.index() as u8, set: s.swipe_sets[ch.index()], views: app.settings_views,
            usb: app.settings_usb, tools: app.channel_page == ChannelPage::Tools }
    }

    fn encode(self) -> [u32; 2] {
        let view = |i: usize| self.set.views().get(i).map_or(NO_VIEW, |v| u32::from(slot(&Preset::ALL, *v)));
        let first = (0..8).fold(0, |word, i| word | view(i) << (4 * i));
        let flags = u32::from(self.channel) | u32::from(self.views) << 2 | u32::from(self.usb) << 3 | u32::from(self.tools) << 4;
        [first, EXTRAS_TAG | flags << 16 | view(9) << 4 | view(8)]
    }

    fn tagged(window: [u32; 2]) -> bool { window[1] & 0xff << 24 == EXTRAS_TAG }

    fn decode([first, last]: [u32; 2]) -> Option<Self> {
        let flags = last >> 16 & 0xff;
        if flags >> 5 != 0 || last & 0xff00 != 0 { return None; }
        let codes: [u32; 10] = std::array::from_fn(|i| if i < 8 { first >> (4 * i) & 15 } else { last >> (4 * (i - 8)) & 15 });
        let count = codes.iter().position(|&c| c == NO_VIEW).unwrap_or(10);
        if codes[count..].iter().any(|&c| c != NO_VIEW) { return None; }
        let views: Option<Vec<_>> = codes[..count].iter().map(|&c| Preset::ALL.get(c as usize).copied()).collect();
        Some(Self { channel: (flags & 3) as u8, set: SwipeSet::new(&views?)?, views: flags & 4 != 0, usb: flags & 8 != 0, tools: flags & 16 != 0 })
    }

    /// Whether the channel's set changed.
    fn apply(self, app: &mut App, s: &mut Instrument) -> bool {
        app.settings_views = self.views;
        app.settings_usb = self.usb;
        if self.tools && app.channel_page == ChannelPage::Main { app.channel_page = ChannelPage::Tools; }
        if !self.tools && app.channel_page == ChannelPage::Tools { app.channel_page = ChannelPage::Main; }
        s.dirty = true;
        let set = &mut s.swipe_sets[usize::from(self.channel)];
        std::mem::replace(set, self.set) != self.set
    }
}

#[derive(SerBin, DeBin)]
struct WireScene { version: u8, display: Display, menu: Menu, scroll: u16, slide: Option<Slide> }

#[derive(Clone, Copy, PartialEq)]
struct Scene { version: u8, display: Display, menu: Menu, scroll: u16, slide: Option<Slide>, grid_meter: GridMeter, extras: Option<Extras> }

impl Scene {
    fn read(app: &App, cx: &Cx, scroll: u16, slide: Option<Slide>) -> Self {
        let instrument = cx.get_global_ref::<Instrument>().unwrap();
        Self { version: VERSION, display: Display::read(instrument), menu: Menu::read(app,instrument), scroll, slide, grid_meter: GridMeter::read(instrument),
            extras: Some(Extras::read(app, instrument, slide)) }
    }
    fn packet(self) -> Vec<u8> {
        let mut base = WireScene { version: self.version, display: self.display, menu: self.menu, scroll: self.scroll, slide: self.slide };
        // V1 validates its five appearance codes. A newer settings destination
        // sends its familiar parent plus the detail in the unused RAW window.
        let spare = self.display.raw_source.is_none() && self.menu.audio().is_none() && self.display.raw_window == [0, 0];
        if self.menu.appearance >= ORIGINAL_APPEARANCE_PAGES {
            base.menu.appearance = legacy_settings_parent(self.menu.appearance).unwrap_or(0);
            if spare { base.display.raw_window[1] = SETTINGS_WINDOW_TAG | u32::from(self.menu.appearance); }
        } else if let Some(extras) = self.extras.filter(|_| spare) {
            base.display.raw_window = extras.encode();
        }
        // With the RAW inspector closed, V1 ignores raw_id. Old peers can still
        // mirror every other field, including the DC fallback for a Multimeter pane.
        // An open RAW inspector keeps its genuine acquisition ID and sample window.
        let needs_settings = self.grid_meter != GridMeter::default();
        if needs_settings && self.display.raw_source.is_none() {
            base.display.raw_id = Some(u64::from_le_bytes(self.grid_meter.encode()));
        }
        let mut packet = base.serialize_bin();
        if needs_settings && self.display.raw_source.is_some() {
            packet.extend_from_slice(&self.grid_meter.encode());
        }
        packet
    }

    fn decode(packet: &[u8]) -> Option<Self> {
        if packet.first() != Some(&VERSION) || packet.len() > 4096 { return None; }
        let mut n = 0;
        let WireScene { version, mut display, mut menu, scroll, slide } = WireScene::de_bin(&mut n, packet).ok()?;
        let [first, tagged] = display.raw_window;
        if display.raw_source.is_none() && menu.audio().is_none() && first == 0 && tagged & !0xff == SETTINGS_WINDOW_TAG {
            let code = tagged as u8;
            if legacy_settings_parent(code)? != menu.appearance { return None; }
            menu.appearance = code;
            display.raw_window = [0, 0];
        }
        let mut extras = None;
        if display.raw_source.is_none() && menu.audio().is_none() && Extras::tagged(display.raw_window) {
            extras = Some(Extras::decode(display.raw_window)?);
            display.raw_window = [0, 0];
        }
        let mut grid_meter = GridMeter::default();
        if n != packet.len() {
            display.raw_source?;
            grid_meter = GridMeter::decode(&packet[n..])?;
        } else if display.raw_source.is_none() {
            if let Some(bytes) = display.raw_id.map(u64::to_le_bytes).filter(|b| b.starts_with(b"DM")) {
                grid_meter = GridMeter::decode(&bytes)?;
                display.raw_id = None;
            }
        }
        // This page already advertised its physical reference before grid meters existed.
        if let Some((_, reference)) = menu.component() { grid_meter.reference = reference; }
        let s = Self { version, display, menu, scroll, slide, grid_meter, extras };
        (s.display.valid() && s.menu.channel < 4 && s.menu.timing <= 2 && s.menu.picker <= 2 && (matches!(s.menu.system, 0 | 1 | REPLAY_PAGE | NETWORK_PAGE) || s.menu.component().is_some() || s.menu.voltage_channel().is_some() || s.menu.audio().is_some_and(|_| {
                let reference=f32::from_bits(s.display.raw_window[1]);
                s.display.raw_source.is_none() && s.display.raw_window[0]==0 && reference.is_finite() && reference>0. && !s.display.focus
            })) && s.menu.pattern_input < 4 && usize::from(s.menu.appearance) < PAGES.len()
            && s.slide.is_none_or(|g| g.channel < 4 && g.position != i16::MIN && g.phase <= 3)).then_some(s)
    }
}

#[derive(Default)]
pub(super) struct Sync { last: Option<Scene>, connected: bool, scroll: Option<FollowScroll>, deferred: Option<Scene> }

impl Sync {
    fn incoming(&mut self, peer: Option<Scene>, armed: bool, current: Scene) -> Option<Scene> {
        if let Some(peer) = peer {
            self.deferred = None;
            if armed && (peer.grid_meter != current.grid_meter || peer.menu.system != current.menu.system || peer.menu.logic || current.display.focus || peer.display.focus
                || peer.display.trigger || peer.display.generator || peer.display.fra || peer.display.confirmation
                || peer.display.raw_source.is_some()) {
                self.deferred = Some(peer);
                return None;
            }
            return Some(peer);
        }
        if armed { None } else { self.deferred.take() }
    }
}

// Retain the sender's intent even when the receiving window fits the entire page.
// Scrolling locally takes ownership as soon as the local offset changes.
struct FollowScroll { id: LiveId, target: u16, actual: u16, max: Option<f64> }

impl App {
    pub(super) fn scroll_body(&self, s: &Instrument) -> Option<&'static [LiveId]> {
        if s.focus || s.confirm_default || s.raw.source.is_some() { return None; }
        if s.audio.open {return s.audio.help.then(|| &ids!(audio_help)[..]);}
        if s.trigger_menu { Some(ids!(trigger_panel)) } else if self.settings_logic { Some(ids!(logic_settings)) }
        else if s.network.open { Some(ids!(network_panel)) } else if s.replay.open { Some(ids!(replay_panel)) } else if s.fixture.open { Some(ids!(fixture_body)) } else if s.fra.open { Some(ids!(fra_panel)) } else if s.generator_open { Some(ids!(generator_panel)) }
        else if self.settings_system { Some(ids!(system_panel)) } else if self.settings_usb { Some(ids!(usb_settings)) }
        else if self.settings_views { Some(ids!(settings_views)) } else { Some(ids!(drawer_settings)) }
    }

    fn screen_scroll(&mut self, cx: &mut Cx, incoming: Option<u16>) -> u16 {
        let Some(id) = self.scroll_body(cx.get_global::<Instrument>()) else { self.screen.scroll = None; return 0; };
        let v = self.panel.view(cx, id);
        if let Some(target) = incoming {
            self.screen.scroll = Some(FollowScroll { id: id[0], target, actual: 0, max: None });
        }
        if self.screen.scroll.as_ref().is_some_and(|p| p.id != id[0]) { self.screen.scroll = None; }
        let Some(ext) = v.scroll_extent() else { return self.screen.scroll.as_ref().map_or(0, |p| p.target); };
        let max = ext.max().y;
        let position = |y: f64| if max > 0.0 { ((y / max).clamp(0.,1.) * 65535.).round() as u16 } else { 0 };
        let actual = position(ext.pos.y);
        if let Some(p) = self.screen.scroll.as_mut() {
            if p.max != Some(max) {
                v.set_scroll_pos(cx, dvec2(0., f64::from(p.target) / 65535. * max));
                p.max = Some(max);
                p.actual = v.scroll_extent().map_or(actual, |ext| position(ext.pos.y));
            } else if actual.abs_diff(p.actual) > 1 {
                self.screen.scroll = None;
                return actual;
            }
            return p.target;
        }
        actual
    }
}

impl Instrument {
    pub(super) fn set_screen_sync(&mut self, on: bool) {
        #[cfg(all(target_os="linux", target_arch="aarch64", not(makepad_os)))]
        if !on { crate::shared_frames::revoke(); }
        if self.screen_sync_enabled != on {
            self.screen_sync_enabled = on;
            self.link_screens();
            self.dirty = true;
        }
    }

    /// Two screens stay in step only in the touch layout, which both of them have.
    pub(super) fn link_screens(&self) {
        #[cfg(all(target_os="linux", target_arch="aarch64", not(makepad_os)))]
        if self.desk.on { crate::shared_frames::revoke(); }
        screen_link::set_enabled(self.screen_sync_enabled && !self.desk.on);
    }
}

impl App {
    pub(super) fn sync_screen(&mut self, cx: &mut Cx) {
        let plot = self.panel.widget(cx, ids!(plot));
        let connected = screen_link::connected();
        let joining = connected && !self.screen.connected;
        let enabled = cx.get_global_ref::<Instrument>().is_some_and(|s| s.screen_sync_enabled && !s.desk.on);
        let lost = screen_link::take_peer_lost();
        if !enabled || lost || (self.screen.connected && !connected) {
            self.screen.deferred = None;
            if let Some(mut p) = plot.borrow_mut::<plot::DsoPlot>() { p.clear_peer_swipe(cx); }
        }
        self.screen.connected = connected;
        let slide = plot.borrow::<plot::DsoPlot>().and_then(|p| p.screen_swipe());
        let scroll = self.screen_scroll(cx, None);
        let mut scene = Scene::read(self, cx, scroll, slide);
        if enabled {
            let local_edit = self.screen.last.is_some_and(|last| last != scene);
            if local_edit && !joining {
                self.screen.deferred = None;
                screen_link::publish(scene.packet());
            }
            let received = screen_link::poll().and_then(|bytes| Scene::decode(&bytes));
            let s = cx.get_global::<Instrument>();
            let armed = s.fixture.armed() || s.replay.holds_output();
            if let Some(peer) = self.screen.incoming(received,armed,scene) {
                if scene.display != peer.display {
                    let s = cx.get_global::<Instrument>();
                    let previous = s.overlays_visible;
                    let previous_fps = s.show_fps;
                    peer.display.apply(s);
                    if !s.viewer && previous_fps != s.show_fps {
                        if let Err(err) = s.set_show_fps(s.show_fps) {
                            self.last_error = Some((Instant::now(), format!("Saving frame rate setting: {err}")));
                        }
                    }
                    if !s.viewer && previous != s.overlays_visible {
                        if let Err(err) = display_appearance::save_numbers(s.overlays_visible) {
                            self.last_error = Some((Instant::now(), format!("Saving numbers setting: {err}")));
                        }
                    }
                }
                if scene.grid_meter != peer.grid_meter { peer.grid_meter.apply(cx.get_global::<Instrument>()); }
                if scene.menu != peer.menu {
                    peer.menu.apply(self,cx.get_global::<Instrument>());
                    self.settings_swipe = None;
                    cx.get_global::<Instrument>().dirty = true;
                }
                if let Some(extras) = peer.extras.filter(|e| scene.menu != peer.menu || scene.extras != Some(*e)) {
                    let s = cx.get_global::<Instrument>();
                    // The scope keeps the sets; a viewer has its own.
                    if extras.apply(self, s) && !s.viewer {
                        if let Err(err) = display_appearance::save_swipe_sets(&s.swipe_sets) {
                            self.last_error = Some((Instant::now(), format!("Saving swipe sets: {err}")));
                        }
                    }
                }
                if peer.menu.audio().is_some() {
                    let reference=f64::from(f32::from_bits(peer.display.raw_window[1]));
                    let _=cx.get_global::<Instrument>().audio.reference(reference);
                }
                if scene.slide != peer.slide {
                    if let Some(mut p) = plot.borrow_mut::<plot::DsoPlot>() { p.apply_screen_swipe(cx, peer.slide); }
                }
                let scroll = if scene.scroll != peer.scroll || scene.menu != peer.menu || scene.display.focus != peer.display.focus {
                    self.screen_scroll(cx, Some(peer.scroll))
                } else { scene.scroll };
                scene = Scene::read(self, cx, scroll, peer.slide);
                if received.is_some() { screen_link::accepted(scene.packet()); }
                else { screen_link::publish(scene.packet()); }
            } else if received.is_some() {
                // The owner retains its active measurement. A fresh peer or local edit
                // supersedes the deferred request; an unperturbed release can replay it.
                screen_link::accepted(scene.packet());
            } else if self.screen.last.is_none() || local_edit && joining {
                screen_link::publish(scene.packet());
            }
            self.screen.last = Some(scene);
        } else { self.screen.last = None; self.screen.scroll = None; }
        let s = cx.get_global::<Instrument>();
        s.screen_page = scene.menu.label(scene.display.trigger);
        s.screen_slide = scene.slide;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn menu() -> Menu { Menu { channel: 2, system: 0, logic: false, timing: 0, statistics: false, bus: false,
        bus_config: false, bus_keypad: false, picker: 0, rails: false, secondary: false, pattern_input: 0, appearance: 4 } }

    #[test]
    fn numbers_modes_keep_legacy_visibility_and_preserve_phosphor_history() {
        let mut source = Instrument::default();
        let mut peer = Instrument::default();
        source.appearance.phosphor_epoch = 42;
        for visible in [true, false] {
            source.overlays_visible = visible;
            let scene = Scene { version: VERSION, display: Display::read(&source), menu: menu(),
                scroll: 0, slide: None, grid_meter: GridMeter::default(), extras: None };
            let bytes = scene.packet();
            let mut end = 0;
            assert_eq!(WireScene::de_bin(&mut end, &bytes).unwrap().display.overlays, visible);
            assert_eq!(end, bytes.len());
            Scene::decode(&bytes).unwrap().display.apply(&mut peer);
            assert_ne!(scene.display.appearance.clear_generation & FIXED_NUMBERS, 0);
            assert_eq!(peer.overlays_visible, visible);
            assert_eq!(peer.appearance.phosphor_epoch, 42);
        }
    }

    #[test]
    fn fps_visibility_mirrors_without_copying_the_display_rate_or_clearing_history() {
        let mut scope = Instrument::default();
        let mut peer = Instrument::default();
        assert!(!scope.show_fps);
        scope.appearance.phosphor_epoch = 41;
        scope.display_fps = 60.;
        peer.display_fps = 120.;
        for on in [false, true, false] {
            scope.show_fps = on;
            let scene = Scene { version: VERSION, display: Display::read(&scope), menu: menu(),
                scroll: 0, slide: None, grid_meter: GridMeter::default(), extras: None };
            let bytes = scene.packet();
            let mut end = 0;
            WireScene::de_bin(&mut end, &bytes).unwrap();
            assert_eq!(end, bytes.len());
            Scene::decode(&bytes).unwrap().display.apply(&mut peer);
            assert_eq!(peer.show_fps, on);
            assert_eq!(peer.display_fps, 120.);
            assert_eq!(peer.appearance.phosphor_epoch, 41);
        }
    }

    #[test]
    fn system_destinations_mirror_and_keep_the_legacy_parent_on_the_wire() {
        let mut scene = Scene { version: VERSION, grid_meter: GridMeter::default(), extras: None, display: Display::read(&Instrument::default()),
            menu: menu(), scroll: 0, slide: None };
        scene.display.focus = false;
        scene.menu.system = 1;
        for (code, parent, page) in [(5, 0, Page::Acquisition), (6, 0, Page::History), (7, 1, Page::System)] {
            scene.menu.appearance = code;
            let bytes = scene.packet();
            let base = WireScene::de_bin(&mut 0, &bytes).unwrap();
            assert!(base.display.valid());
            assert_eq!(base.menu.appearance, parent);
            assert!(Scene::decode(&bytes) == Some(scene) && PAGES[usize::from(code)] == page);
        }
        for page in [Page::System, Page::Screen, Page::Waveform, Page::Acquisition, Page::History] {
            assert!(PAGES[usize::from(page_code(page))] == page);
        }
        scene.display.raw_source = Some(0);
        scene.display.raw_window = [15, 220];
        let decoded = Scene::decode(&scene.packet()).unwrap();
        assert_eq!(decoded.display.raw_window, [15, 220]);
        assert_eq!(decoded.menu.appearance, 1);
        scene.display.raw_source = None;
        scene.menu.system = FIRST_AUDIO;
        scene.display.raw_window = [0, 1.0f32.to_bits()];
        let decoded = Scene::decode(&scene.packet()).unwrap();
        assert_eq!(decoded.display.raw_window, scene.display.raw_window);
        assert_eq!(decoded.menu.appearance, 1);
    }

    #[test]
    fn a_swipe_set_and_the_new_tabs_travel_in_the_frame_an_old_peer_reads() {
        let mut scene = Scene { version: VERSION, grid_meter: GridMeter::default(), extras: None,
            display: Display::read(&Instrument::default()), menu: menu(), scroll: 0, slide: None };
        let plain = scene.packet();
        assert!(Scene::decode(&plain).unwrap().extras.is_none());
        let mut reversed = Preset::ALL;
        reversed.reverse();
        for (channel, views) in [(0, &Preset::ALL[..]), (3, &reversed[..]), (2, &Preset::ALL[4..5]), (1, &reversed[..8])] {
            scene.extras = Some(Extras { channel, set: SwipeSet::new(views).unwrap(), views: channel == 0, usb: channel == 1, tools: channel == 3 });
            let bytes = scene.packet();
            assert_eq!(bytes.len(), plain.len());
            let old = WireScene::de_bin(&mut 0, &bytes).unwrap();
            assert!(old.display.valid() && old.display.raw_source.is_none());
            assert!(Scene::decode(&bytes) == Some(scene));
        }
        let [first, last] = scene.extras.unwrap().encode();
        for broken in [[first & !15 | 15, last], [first & !0xf0 | (first & 15) << 4, last], [first | 0xf0, last], [first, last | 1 << 23], [0xaaaa_aaaa, last]] {
            assert!(Extras::decode(broken).is_none(), "{broken:x?}");
        }
    }

    #[test]
    fn independent_grid_meters_keep_legacy_picture_slots_and_the_physical_reference() {
        let mut source = Instrument::default();
        source.channel_modes = [RenderMode::Multimeter, RenderMode::Trace, RenderMode::Multimeter, RenderMode::Phase];
        source.channel_meters = [false, false, true, false];
        source.meter_functions = [Some(Mode::Diode), None, Some(Mode::Continuity), Some(Mode::Impedance)];
        source.fixture.select_reference(100_000).unwrap();
        let scene = Scene { version: VERSION, display: Display::read(&source), menu: menu(), scroll: 0,
            slide: Some(Slide::new(0, 0.25, 0)), grid_meter: GridMeter::read(&source), extras: None };
        let bytes = scene.packet();
        let mut offset = 1;
        assert_eq!(<[u8; 4]>::de_bin(&mut offset, &bytes).unwrap(), [0, 0, 0, 7]);
        assert_eq!(<[bool; 4]>::de_bin(&mut offset, &bytes).unwrap(), [true, false, true, false]);
        let mut end = 0;
        WireScene::de_bin(&mut end, &bytes).unwrap();
        assert_eq!(end, bytes.len()); // An old V1 reader can consume the entire grid.
        let got = Scene::decode(&bytes).unwrap();
        assert!(scene == got);
        let mut peer = Instrument::default();
        got.display.apply(&mut peer);
        got.grid_meter.apply(&mut peer);
        assert_eq!(peer.channel_modes, source.channel_modes);
        assert_eq!(peer.channel_meters, source.channel_meters);
        assert_eq!(peer.meter_functions, source.meter_functions);
        assert_eq!(peer.view_groups, [0, 1, 2, 3]);
        assert_eq!(peer.fixture.reference_ohms, 100_000);
        peer.fixture.status = "latest reading".into();
        got.grid_meter.apply(&mut peer);
        assert_eq!(peer.fixture.status, "latest reading");
        assert!(!peer.fixture.open && !peer.fixture.armed());

        let mut old = WireScene { version: VERSION, display: Display::read(&Instrument::default()), menu: menu(), scroll: 0, slide: None };
        let legacy = Scene::decode(&old.serialize_bin()).unwrap();
        assert_eq!(legacy.packet(), old.serialize_bin());
        legacy.grid_meter.apply(&mut peer);
        assert_eq!(peer.meter_functions, [Some(Mode::Resistance); 4]);
        assert_eq!(peer.fixture.reference_ohms, 1_000);
        old.menu.system = 23; // An earlier range-aware viewer showing 10 kΩ resistance.
        assert_eq!(Scene::decode(&old.serialize_bin()).unwrap().grid_meter.reference, 10_000);
    }

    #[test]
    fn raw_inspection_preserves_the_real_record_id_and_rejects_malformed_grid_settings() {
        let mut s = Instrument::default();
        s.meter_functions = [Some(Mode::Capacitance), None, Some(Mode::Diode), Some(Mode::Continuity)];
        s.fixture.select_reference(10_000).unwrap();
        let mut scene = Scene { version: VERSION, display: Display::read(&s), menu: menu(), scroll: 0,
            slide: None, grid_meter: GridMeter::read(&s), extras: None };
        scene.display.raw_source = Some(3);
        scene.display.raw_window = [853, 3764];
        scene.display.raw_id = Some(u64::from_le_bytes(*b"DMrecord"));
        let bytes = scene.packet();
        let base = bytes.len() - 8;
        let received = Scene::decode(&bytes).unwrap();
        assert!(received == scene);
        let legacy_raw = Scene::decode(&bytes[..base]).unwrap();
        assert!(legacy_raw.grid_meter == GridMeter::default());
        assert_eq!(legacy_raw.display.raw_id, scene.display.raw_id);
        for cut in 1..8 { assert!(Scene::decode(&bytes[..base + cut]).is_none()); }
        for (index, invalid) in [(0, 0), (2, 2), (3, 6), (6, 255), (7, 3)] {
            let mut corrupt = bytes.clone();
            corrupt[base + index] = invalid;
            assert!(Scene::decode(&corrupt).is_none());
        }
        let mut sync = Sync::default();
        let mut owner = scene;
        owner.display.raw_source = None;
        owner.display.focus = true;
        let mut request = owner;
        request.display.focus = false;
        assert!(sync.incoming(Some(request), true, owner).is_none());
        request.grid_meter = GridMeter::default();
        assert!(sync.incoming(Some(request), true, owner).is_none());
        assert!(sync.incoming(None, true, owner).is_none());
        assert!(sync.incoming(None, false, owner) == Some(request));
    }

    #[test]
    fn audio_system_tags_preserve_frame_size_and_validate_full_scale() {
        let mut source=Instrument::default();
        let base=Scene{version:VERSION, grid_meter: GridMeter::default(), extras: None,display:Display::read(&source),menu:menu(),scroll:0,slide:None};
        source.focus=false;
        source.audio.visibility(true);
        source.audio.reference(2.5).unwrap();
        for (i,view) in audio_panel::View::ALL.into_iter().enumerate(){
            for help in [false,true] {
                let system=FIRST_AUDIO+i as u8+3*u8::from(help);
                let scene=Scene{menu:Menu{system,..menu()},display:Display::read(&source),..base};
                assert_eq!(scene.packet().len(),base.packet().len());
                let decoded=Scene::decode(&scene.packet()).unwrap();
                assert_eq!(decoded.menu.audio(),Some((view,help)));
                assert_eq!(f32::from_bits(decoded.display.raw_window[1]),2.5);
                assert_eq!(decoded.menu.label(false),"audio");
                for value in [0.,-1.,f32::INFINITY,f32::NAN]{
                    let mut corrupt=scene;
                    corrupt.display.raw_window[1]=value.to_bits();
                    assert!(Scene::decode(&corrupt.packet()).is_none());
                }
            }
        }
    }

    #[test]
    fn network_sync_only_selects_the_read_only_page() {
        let scene=Scene{version:VERSION, grid_meter: GridMeter::default(), extras: None,display:Display::read(&Instrument::default()),menu:Menu{system:NETWORK_PAGE,..menu()},scroll:0,slide:None};
        let decoded=Scene::decode(&scene.packet()).unwrap();
        assert_eq!(decoded.menu.label(false),"network");
        assert!(decoded.menu.component().is_none() && decoded.menu.audio().is_none());
    }

    #[test]
    fn replay_sync_selects_only_the_page() {
        let s=Scene{version:VERSION, grid_meter: GridMeter::default(), extras: None,display:Display::read(&Instrument::default()),menu:Menu{system:REPLAY_PAGE,..menu()},scroll:0,slide:None};
        let received=Scene::decode(&s.packet()).unwrap();
        assert_eq!(received.menu.label(false),"replay");
        assert!(received.menu.component().is_none());
        let mut sync=Sync::default(); let mut other=s;other.menu.system=1;
        assert!(sync.incoming(Some(other),true,s).is_none());
        assert!(sync.incoming(None,true,s).is_none());
        assert_eq!(sync.incoming(None,false,s).unwrap().menu.system,1);
    }

    #[test]
    fn themes_round_trip_in_the_original_one_byte_field() {
        use display_appearance::Theme;
        let mut state = Instrument::default();
        for (id, theme) in Theme::ALL.into_iter().enumerate() {
            state.theme = theme;
            assert_eq!(Theme::parse(theme.name()), Some(theme));
            let appearance = Appearance::read(&state);
            let bytes = appearance.serialize_bin();
            assert_eq!(usize::from(bytes[0]), id);
            assert_eq!(bool::de_bin(&mut 0, &bytes).unwrap(), id != 0);
            let decoded = Appearance::de_bin(&mut 0, &bytes).unwrap();
            assert!(decoded.valid());
            let mut peer = Instrument::default();
            decoded.apply(&mut peer);
            assert_eq!(peer.theme, theme);
        }
        let mut invalid = Appearance::read(&state);
        invalid.theme = 255;
        assert!(!invalid.valid());
    }

    #[test]
    fn snapshots_preserve_views_focus_appearance_and_fraction_across_pane_sizes() {
        let mut source = Instrument::default();
        source.channel_modes = [RenderMode::Trace, RenderMode::SpectrumScroll, RenderMode::Surface, RenderMode::Phase];
        source.channel_meters[0] = true;
        source.channel_layout = ChannelLayout::Columns;
        source.view_groups = [0, 1, 1, 3];
        source.focus_order = [Channel::Ch3, Channel::Ch2, Channel::Ch1, Channel::Ch4];
        source.peer_channel = Some(Channel::Ch3);
        source.waterfall_depth = 0.83;
        source.appearance.transparency = 72;
        source.theme = display_appearance::Theme::Graphite;
        source.trace_colors[2] = Some(vec4f(0.81, 0.6, 0.2, 1.));
        let display = Display::read(&source);
        for (fraction, phase) in [(-0.43, 0), (0.26, 0), (0.13, 1), (-0.82, 3), (0.89, 2)] {
            let wire = Scene { version: VERSION, grid_meter: GridMeter::default(), extras: None, display, menu: menu(), scroll: 4096, slide: Some(Slide::new(2, fraction, phase)) };
            let packet = wire.packet();
            assert!(packet.len() < 512);
            let received = Scene::decode(&packet).unwrap();
            let mut peer = Instrument::default();
            received.display.apply(&mut peer);
            // A duplicate packet produces identical effective state, without any acquisition connection.
            assert!(Display::read(&peer) == display);
            assert_eq!(received.menu.label(false), "ch3");
            let movement = received.slide.unwrap();
            assert_eq!((movement.channel, movement.phase), (2, phase));
            assert!((movement.fraction() * 1024. - fraction * 1024.).abs() < 0.03);
            assert!((movement.fraction() * 620. - fraction * 620.).abs() < 0.02);
        }
    }

    #[test]
    fn original_system_reader_accepts_all_component_pages_and_old_system_closes_a_passive_page() {
        let mut fixture = component_panel::Panel::default();
        let display = Display::read(&Instrument::default());
        let mut scene = Scene { version: VERSION, grid_meter: GridMeter::default(), extras: None, display, menu: menu(), scroll: 53248, slide: None };
        scene.display.focus=false;
        for (index, mode) in [Mode::Continuity, Mode::Resistance, Mode::Capacitance, Mode::Diode, Mode::Impedance].into_iter().enumerate() {
            scene.menu.system=2+index as u8;
            let mut wire=scene.packet();
            let mut offset=1;
            Display::de_bin(&mut offset,&wire).unwrap();
            assert_eq!(u8::de_bin(&mut offset,&wire).unwrap(),scene.menu.channel);
            let system_offset=offset;
            assert!(bool::de_bin(&mut offset,&wire).unwrap()); // the original System field reader
            let received=Scene::decode(&wire).unwrap();
            assert_eq!(received.scroll,53248);
            received.menu.apply_component(&mut fixture);
            assert!(fixture.open && !fixture.armed() && fixture.mode==mode);
            wire[system_offset]=1; // canonical System packet from an original viewer
            let old=Scene::decode(&wire).unwrap();
            assert_eq!(old.scroll,53248);
            old.menu.apply_component(&mut fixture);
            assert!(!fixture.open && !fixture.armed() && fixture.mode==mode);
            for invalid in [13,14,15,32,127,255] {
                wire[system_offset]=invalid;
                assert!(Scene::decode(&wire).is_none());
            }
        }
    }

    #[test]
    fn voltage_inputs_round_trip_and_duplicate_packets_preserve_local_measurements() {
        let mut sender = component_panel::Panel::default();
        let mut peer = component_panel::Panel::default();
        let base = Scene { version: VERSION, grid_meter: GridMeter::default(), extras: None, display: Display::read(&Instrument::default()), menu: menu(), scroll: 0, slide: None };
        let size = base.packet().len();
        sender.open = true;
        for (code, ch) in (9u8..=12).zip(CHANNELS) {
            sender.select_voltage(ch).unwrap();
            let system = Menu::fixture_page(&sender);
            assert_eq!(system, code);
            let scene = Scene { menu: Menu { system, ..menu() }, display: Display { focus: false, ..base.display }, ..base };
            let bytes = scene.packet();
            assert_eq!(bytes.len(), size);
            let incoming = Scene::decode(&bytes).unwrap().menu;
            assert_eq!(incoming.voltage_channel(), Some(ch));
            assert_eq!(incoming.label(false), "component");
            incoming.apply_component(&mut peer);
            assert!(peer.open && !peer.armed());
            assert_eq!(peer.voltage_input, Some(ch));
            assert_eq!(Menu::fixture_page(&peer), code);
            peer.status = "locally measured".into();
            incoming.apply_component(&mut peer);
            assert_eq!(peer.status, "locally measured");
        }
        // Returning to the remembered component mode must leave voltage mode.
        let component = Menu { system: FIRST_COMPONENT + slot(&COMPONENT_MODES, peer.mode), ..menu() };
        component.apply_component(&mut peer);
        assert!(peer.open && !peer.armed());
        assert_eq!(peer.voltage_input, None);
        assert_eq!(Menu::fixture_page(&peer), component.system);

        Menu { system: FIRST_VOLTAGE, ..menu() }.apply_component(&mut peer);
        Menu { system: 1, ..menu() }.apply_component(&mut peer);
        assert!(!peer.open && !peer.armed());
    }

    #[test]
    fn all_component_references_round_trip_without_resetting_a_repeated_measurement() {
        let mut sender = component_panel::Panel::default();
        let mut peer = component_panel::Panel::default();
        assert_eq!(sender.reference_ohms, 1_000);
        let base = Scene { version: VERSION, grid_meter: GridMeter::default(), extras: None, display: Display::read(&Instrument::default()), menu: menu(), scroll: 0, slide: None };
        let size = base.packet().len();
        peer.select_voltage(Channel::Ch4).unwrap();
        for (index, mode) in [Mode::Continuity, Mode::Resistance, Mode::Capacitance, Mode::Diode, Mode::Impedance].into_iter().enumerate() {
            sender.select(mode).unwrap();
            for (first, ohms) in [(2, 1_000), (22, 10_000), (27, 100_000)] {
                sender.select_reference(ohms).unwrap();
                let system = Menu::fixture_page(&sender);
                assert_eq!(system, first + index as u8);
                let wire = Scene { menu: Menu { system, ..menu() }, ..base }.packet();
                assert_eq!(wire.len(), size);
                let received = Scene::decode(&wire).unwrap().menu;
                assert_eq!(received.component(), Some((mode, ohms)));
                assert_eq!(received.label(false), "component");
                received.apply_component(&mut peer);
                assert!(peer.open && !peer.armed() && peer.voltage_input.is_none());
                assert_eq!((peer.mode, peer.reference_ohms), (mode, ohms));
                assert_eq!(Menu::fixture_page(&peer), system);
                peer.status = "local reading".into();
                peer.breaks = 9;
                received.apply_component(&mut peer);
                assert_eq!(peer.status, "local reading");
                assert_eq!(peer.breaks, 9);
                assert!(!peer.armed());
            }
        }
        // An old sender still selects the standard physical reference, even in the same mode.
        Menu { system: 6, ..menu() }.apply_component(&mut peer);
        assert_eq!((peer.mode, peer.reference_ohms), (Mode::Impedance, 1_000));
    }

    #[test]
    fn locally_owned_component_range_defers_the_last_range_change_until_release() {
        let mut sync = Sync::default();
        let mut current = Scene { version: VERSION, grid_meter: GridMeter::default(), extras: None, display: Display::read(&Instrument::default()), menu: Menu { system: 3, ..menu() }, scroll: 0, slide: None };
        current.display.focus = false;
        let request = |system| Scene { menu: Menu { system, ..current.menu }, ..current };
        assert!(sync.incoming(Some(request(23)), true, current).is_none());
        assert!(sync.incoming(Some(request(28)), true, current).is_none());
        assert!(sync.incoming(None, true, current).is_none());
        let mut fixture = component_panel::Panel::default();
        current.menu.apply_component(&mut fixture);
        assert_eq!((fixture.mode, fixture.reference_ohms), (Mode::Resistance, 1_000));
        let released = sync.incoming(None, false, current).unwrap();
        assert_eq!(released.menu.system, 28);
        released.menu.apply_component(&mut fixture);
        assert_eq!((fixture.mode, fixture.reference_ohms), (Mode::Resistance, 100_000));
        assert!(!fixture.armed());
        assert!(sync.incoming(None, false, current).is_none());
    }

    #[test]
    fn active_meter_defers_incompatible_pages_and_replays_only_the_latest_request_when_idle() {
        let mut s=Sync::default();
        let mut active=Scene{version:VERSION, grid_meter: GridMeter::default(), extras: None,display:Display::read(&Instrument::default()),menu:menu(),scroll:0,slide:None};
        active.menu.system=2;
        active.display.focus=false;
        let mut other=active;
        other.menu.system=FIRST_VOLTAGE+3;
        assert!(s.incoming(Some(other),true,active).is_none());
        assert!(s.incoming(None,true,active).is_none());
        assert!(s.incoming(None,false,active)==Some(other));
        other.menu.system=6;
        assert!(s.incoming(Some(other),true,active).is_none());
        assert!(s.incoming(None,true,active).is_none());
        other.menu.system=1;
        assert!(s.incoming(Some(other),true,active).is_none());
        assert!(s.incoming(None,false,active)==Some(other));
        assert!(s.incoming(None,false,active).is_none());
        other=active; other.display.focus=true;
        assert!(s.incoming(Some(other),true,active).is_none());
        let mut scroll=active; scroll.scroll=49152;
        assert!(s.incoming(Some(scroll),true,active)==Some(scroll));
        assert!(s.incoming(None,false,active).is_none());
    }

    #[test]
    fn reject_partial_snapshots_invalid_axes_and_unbounded_appearance() {
        let mut scene = Scene { version: VERSION, grid_meter: GridMeter::default(), extras: None, display: Display::read(&Instrument::default()), menu: menu(), scroll: 0, slide: None };
        let bytes = scene.packet();
        for len in 0..bytes.len() { assert!(Scene::decode(&bytes[..len]).is_none()); }
        let mut suffix = bytes.clone(); suffix.push(1);
        assert!(Scene::decode(&suffix).is_none());
        scene.display.axes[0] = [0,0];
        assert!(Scene::decode(&scene.packet()).is_none());
        scene.display.axes[0] = [0,1];
        scene.display.appearance.weight = f64::NAN;
        assert!(Scene::decode(&scene.packet()).is_none());
    }
}
