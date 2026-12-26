//! Live DHO waveforms and DC voltage on a Makepad display.
//!
//! Use `--connect host:5555` to acquire from OOS. Use `--stream-stdin` for
//! published waveforms over SSH, `--stream-socket path` for a local stream, or
//! `--stream-tcp host[:port]` for a MakepadOS scope's LAN stream (port 5558),
//! which also carries the viewer's typed controls. A socket viewer can forward
//! settings through `--control-socket path`. Its panels and custom Splash
//! scripts stay local to the viewer.
//!
//! `dsoctl 'mod.dso.status()'` returns current calibrated readbacks as JSON.
//! Feeding `instrument.splash` to `dsoctl` replaces the running widget tree.
//! Native rendering and acquisition continue across a layout replacement.
pub use makepad_widgets;
use makepad_widgets::*;
use makepad_widgets::event::TouchState;

#[cfg(target_os = "macos")]
mod data_log;
#[cfg(target_os = "macos")]
mod log_window;
#[cfg(not(target_os = "macos"))]
mod log_window {
    use makepad_widgets::*;
    #[derive(Default)]
    pub struct DesktopLog;
    script_mod! {
        use mod.widgets.*
        mod.widgets.DsoLogWindow = Root{}
    }
}
mod host;
mod capture;
mod connection;
#[cfg(not(target_arch = "wasm32"))]
mod control;
#[allow(dead_code)]
mod endpoint;
#[cfg(not(target_arch = "wasm32"))]
mod ai_service;
#[cfg(not(target_arch = "wasm32"))]
use ai_service::InstrumentAi;
#[cfg(not(target_arch = "wasm32"))]
mod api_pair;
#[cfg(not(target_arch = "wasm32"))]
mod device_key;
#[cfg(not(target_arch = "wasm32"))]
mod lan_api;
mod display_lease;
mod meter_history;
mod component_meter;
mod component_panel;
mod audio_meter;
mod audio_panel;
mod usb_gadget_deck;
mod usb_gadget_link;
pub mod usb_gadget_panel;
mod usb_gadget_widgets;
mod usb_decode;
mod usb_passthrough;
mod usb_passthrough_widgets;
mod usb_strip;
mod usb_sync;
mod audio_plot;
mod fixture_drive;
mod input_options;
mod safe_mode;
mod settings_swipe;
use settings_swipe::{ChannelPage, Page, TriggerPage};
mod swipe_set;
use swipe_set::SwipeSet;
mod pane_overlays;
mod screen_link;
mod screen_sync;
#[cfg(any(all(target_os="linux", target_arch="aarch64", not(makepad_os)), test))]
mod shared_frame_policy;
#[cfg(all(target_os="linux", target_arch="aarch64", not(makepad_os)))]
mod shared_frames;
#[cfg(all(target_os = "linux", not(makepad_os)))]
mod worker_display;
mod timing;
mod trigger_family;
mod trigger_multi;
mod trigger_panel;
mod trigger_path;
mod generator;
mod generator_panel;
mod replay_api;
mod replay_drive;
mod replay_panel;
mod network_admin;
mod network_panel;
mod wifi_host;
mod wifi_panel;
mod qr_widget;
mod replay_plot;
mod replay_record;
mod fra;
mod fra_panel;
mod fra_api;
mod trigger_qualifier;
mod gated_measurement;
pub mod la_measure;
pub mod math_channel;
pub mod prefilter;
pub mod display_emu;
mod measurement_panel;
mod logic_plot;
mod bus_api;
mod bus_decode;
#[cfg(target_os = "macos")]
mod bus_log;
mod bus_record;
mod bus_panel;
mod bus_timeline;
mod bus_measure;
mod bus_display;
mod protocols;
mod record_history;
mod raw_record;
mod event_search;
mod event_exchange;
mod display_appearance;
mod persistence;
mod event_controls;
mod histogram;
mod reference;
mod raw_test;
mod raw_controls;
mod plot;
use plot::measurement_gizmos;
mod spectrum;
pub mod script_bench;
mod splash_api;
mod conditioning;
mod signal_panel;
mod desktop_mode;
mod desktop_theme;
mod desktop_widgets;
mod desktop_log;
mod desktop_view;
mod desktop_actions;
mod serial_ascii;
mod serial_ascii_widget;
use desktop_mode::UiMode;
mod stream;

#[cfg(not(target_arch = "wasm32"))]
pub mod web_remote;
use capture::{
    Capture, Channel, Control, Coupling, Frame, Snapshot, TriggerSettings, TriggerSlope,
    TriggerSource, TriggerStatus, TriggerSweep,
};
use host::Instant;
use math_channel::MathUnit;
use std::{fmt::{self, Display}, sync::Arc, time::Duration};

app_main!(App);

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*
    startup() do #(App::script_component(vm)){
        ui: Root{
            main_window := Window{
                window.title: "Makepad DSO"
                window.inner_size: vec2(1160, 660)
                show_caption_bar: false
                caption_under_wm: true
                touch_first: true
                pass.clear_color: #x191127
                body +: {
                    flow: Overlay padding: 0 spacing: 0
                    instrument_host := View{width: Fill height: Fill}
                    safe_mode_banner := DsoSafeModeBanner{}
                }
            }
            log_window := DsoLogWindow{}
        }
    }
}

const PANEL: &str = include_str!("instrument.splash");
const DEFAULT_WATERFALL_DEPTH: f64 = 0.65;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RenderMode {
    Trace, Phosphor, Waterfall, Surface, Spectrum, SpectrumScroll, SpectrumFlyout, Phase, Multimeter,
}

impl RenderMode {
    const ALL: [Self; 9] = [Self::Trace, Self::Phosphor, Self::Waterfall, Self::Surface, Self::Spectrum, Self::SpectrumScroll, Self::SpectrumFlyout, Self::Phase, Self::Multimeter];

    fn name(self) -> &'static str {
        match self {
            Self::Trace => "trace",
            Self::Phosphor => "phosphor",
            Self::Waterfall => "waterfall",
            Self::Surface => "surface",
            Self::Spectrum => "spectrum",
            Self::SpectrumScroll => "spectrum_scroll",
            Self::SpectrumFlyout => "spectrum_flyout",
            Self::Phase => "xy",
            Self::Multimeter => "multimeter",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        match name {
            "framebuffer_waterfall" => Some(Self::Waterfall),
            "framebuffer_surface" => Some(Self::Surface),
            "fft" => Some(Self::Spectrum),
            "phase" | "stereo_xy" => Some(Self::Phase),
            "spectrogram" | "fft_scroll" => Some(Self::SpectrumScroll),
            "fft_flyout" => Some(Self::SpectrumFlyout),
            _ => Self::ALL.into_iter().find(|mode| mode.name() == name),
        }
    }

    fn is_spectrum(self) -> bool {
        matches!(self, Self::Spectrum | Self::SpectrumScroll | Self::SpectrumFlyout)
    }

    fn is_3d(self) -> bool {
        matches!(self, Self::Waterfall | Self::Surface | Self::SpectrumFlyout)
    }

}

// The DC meter is the eighth page. Keep its remembered waveform preset when entering it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Preset { Wave(RenderMode), Meter }

impl Preset {
    // Keep the public preview slots, dial and swipe order identical.
    const ALL: [Self; 10] = [
        Self::Wave(RenderMode::Trace), Self::Wave(RenderMode::Phosphor), Self::Wave(RenderMode::Waterfall),
        Self::Wave(RenderMode::Surface), Self::Wave(RenderMode::Spectrum), Self::Wave(RenderMode::SpectrumScroll),
        Self::Wave(RenderMode::SpectrumFlyout), Self::Meter, Self::Wave(RenderMode::Phase),
        Self::Wave(RenderMode::Multimeter),
    ];
    fn step(self, delta: i64) -> Self {
        let index = Self::ALL.iter().position(|&p| p == self).unwrap();
        Self::ALL[(index as i64 + delta).rem_euclid(Self::ALL.len() as i64) as usize]
    }
    fn is_wave(self) -> bool {
        matches!(self, Self::Wave(RenderMode::Trace | RenderMode::Phosphor | RenderMode::Waterfall | RenderMode::Surface))
    }
    /// Members of a pane stand on one frequency and dBV grid.
    fn shares_spectra(self) -> bool {
        matches!(self, Self::Wave(RenderMode::Spectrum | RenderMode::SpectrumFlyout))
    }
    fn name(self) -> &'static str {
        match self { Self::Wave(mode) => mode.name(), Self::Meter => "meter" }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Wave(RenderMode::Trace) => "Trace",
            Self::Wave(RenderMode::Phosphor) => "Phosphor",
            Self::Wave(RenderMode::Waterfall) => "Waterfall",
            Self::Wave(RenderMode::Surface) => "Surface",
            Self::Wave(RenderMode::Spectrum) => "Spectrum",
            Self::Wave(RenderMode::SpectrumScroll) => "Spectrogram",
            Self::Wave(RenderMode::SpectrumFlyout) => "FFT Flyout",
            Self::Wave(RenderMode::Phase) => "X–Y · Math",
            Self::Wave(RenderMode::Multimeter) => "Multimeter",
            Self::Meter => "DC meter",
        }
    }
    /// The label where ten keys share a row.
    fn short(self) -> &'static str {
        match self {
            Self::Wave(RenderMode::Waterfall) => "Fall",
            Self::Wave(RenderMode::Spectrum) => "FFT",
            Self::Wave(RenderMode::SpectrumScroll) => "Scroll",
            Self::Wave(RenderMode::SpectrumFlyout) => "Flyout",
            Self::Wave(RenderMode::Phase) => "X–Y",
            Self::Wave(RenderMode::Multimeter) => "DMM",
            Self::Meter => "DC",
            _ => self.label(),
        }
    }
    fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|preset| preset.name() == name)
    }

}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ChannelLayout {
    Overlay,
    Rows,
    Columns,
    #[default]
    Grid,
}

impl ChannelLayout {
    fn name(self) -> &'static str {
        match self { Self::Overlay => "overlay", Self::Rows => "rows", Self::Columns => "columns", Self::Grid => "grid" }
    }
    fn from_name(name: &str) -> Option<Self> {
        match name {
            "overlay" => Some(Self::Overlay), "rows" | "stacked" => Some(Self::Rows),
            "columns" => Some(Self::Columns), "grid" => Some(Self::Grid), _ => None,
        }
    }
}

const LOGIC_LINES: [LiveId; 16] = [
    id!(logic_d0), id!(logic_d1), id!(logic_d2), id!(logic_d3), id!(logic_d4), id!(logic_d5), id!(logic_d6), id!(logic_d7), id!(logic_d8), id!(logic_d9), id!(logic_d10), id!(logic_d11), id!(logic_d12), id!(logic_d13), id!(logic_d14), id!(logic_d15)
];

const CHANNELS: [Channel; 4] = [Channel::Ch1, Channel::Ch2, Channel::Ch3, Channel::Ch4];

struct Instrument {
    capture: Option<Capture>,
    viewer: bool,
    snapshot: Option<Arc<Snapshot>>,
    record_history: record_history::RecordHistory,
    statistics: [gated_measurement::Statistics; 4],
    gizmos: measurement_gizmos::Gizmos,
    bus: bus_panel::Inspector,
    bus_log_watch: bool,
    fra: fra_panel::Inspector,
    startup_error: String,
    cursors: plot::Cursors,
    raw: raw_record::Inspector,
    wave_zoom: bool,
    trace_weight: f64,
    appearance: display_appearance::Appearance,
    theme: display_appearance::Theme,
    ui_mode: UiMode,
    desk: desktop_mode::Desk,
    ascii: serial_ascii::SerialAscii,
    /// The text view over the touch layout. The bench has a card of its own for it.
    ascii_card: desktop_mode::Card,
    /// When the USB serial device had its first byte.
    ascii_since: Option<Instant>,
    graded_acquisitions: [u32; 4],
    graded_epoch: u64,
    needs_display_clear: bool,
    save_picture: bool,
    confirm_default: bool,
    logic_tab_requested: bool,
    pending_layout: Option<WidgetRef>,
    channel_meters: [bool; 4],
    pane_channel: Option<(Channel, Instant)>,
    // Predict queued visibility edits for the next key or detent. The display
    // continues to use the confirmed hardware mask for layout and switches.
    pending_channel_mask: Option<([bool; 4], Instant)>,
    peer_channel: Option<Channel>,
    peer_raw: Option<(Channel,u64)>,
    screen_sync_enabled: bool,
    screen_page: &'static str,
    screen_slide: Option<screen_sync::Slide>,
    focus: bool,
    overlays_visible: bool,
    show_fps: bool,
    display: Option<display_appearance::DisplayPort>,
    display_state: Option<display_appearance::DisplayState>,
    touch_locked: bool,
    requested_channel_tab: Option<Channel>,
    pending_plot_tap: Option<(f64, Vec2d)>,
    channel_modes: [RenderMode; 4],
    swipe_sets: [SwipeSet; 4],
    phase_inputs: [[Channel; 2]; 4],
    math: plot::MathViews,
    conditioning: conditioning::Conditioning,
    fft_markers: [bool; 4],
    fft_comparison: [spectrum::CompareMode; 4],
    spectrum_views: [plot::SpectrumView; 4],
    // Canonical zero-based representative of each explicit pane group.
    view_groups: [u8; 4],
    carried_overlays: pane_overlays::CarriedOverlays,
    focus_order: [Channel; 4],
    meter_history: [meter_history::MeterHistory; 4],
    meter_functions: [Option<component_meter::Mode>; 4],
    before_multimeter: [Preset; 4],
    mode_detents: i32,
    channel_layout: ChannelLayout,
    last_multiview: ChannelLayout,
    waterfall_depth: f64,
    trigger_menu: bool,
    trigger_path_open: bool,
    generator_open: bool,
    replay: replay_panel::Panel,
    network:network_panel::Panel,
    wifi: wifi_panel::Panel,
    audio: audio_panel::Panel,
    usb_gadget: usb_gadget_panel::Panel,
    fixture: component_panel::Panel,
    dirty: bool,
    panel_render_held: bool,
    presentation_sample: Option<(Instant, u64)>,
    display_fps: f64,
    trace_colors: [Option<Vec4f>; 4],
    last_adjustment: Option<(Instant, Adjustment, Option<TriggerSource>, f64)>,
}

impl Default for Instrument {
    fn default() -> Self {
        Self {
            usb_gadget:Default::default(),audio:Default::default(),network:Default::default(),wifi:Default::default(),replay:Default::default(),fixture:Default::default(), bus: Default::default(), bus_log_watch: false, fra: Default::default(),
            statistics: Default::default(), gizmos: Default::default(), capture: None, viewer: false, snapshot: None, record_history: Default::default(), startup_error: String::new(),
            ascii: Default::default(), ascii_card: serial_ascii_widget::touch_card(), ascii_since: None,
            raw: Default::default(), cursors: Default::default(), wave_zoom: false, trace_weight: 2.5, appearance:Default::default(), theme:Default::default(), ui_mode: Default::default(), desk: Default::default(), graded_acquisitions: [0; 4], graded_epoch: 0, needs_display_clear: false,
            save_picture: false, confirm_default: false, logic_tab_requested: false,
            pending_layout: None, channel_meters: [false; 4], pane_channel: None, pending_channel_mask: None, peer_channel: None, peer_raw: None, screen_sync_enabled: true, screen_page: "ch1", screen_slide: None, focus: true, channel_modes: [RenderMode::Surface; 4], swipe_sets: Default::default(), phase_inputs: [[Channel::Ch1, Channel::Ch2]; 4], math: Default::default(), conditioning: Default::default(), fft_markers: [false; 4], fft_comparison: Default::default(), spectrum_views: Default::default(), mode_detents: 0,
            view_groups: [0, 1, 2, 3], carried_overlays: Default::default(), focus_order: CHANNELS,
            overlays_visible: true, show_fps: false, display: None, display_state: None, touch_locked: false, requested_channel_tab: None, pending_plot_tap: None,
            meter_history: Default::default(),
            meter_functions: [Some(component_meter::Mode::Resistance); 4],
            before_multimeter: [Preset::Wave(RenderMode::Trace); 4],
            channel_layout: ChannelLayout::Grid, last_multiview: ChannelLayout::Grid,
            waterfall_depth: DEFAULT_WATERFALL_DEPTH, trigger_menu: false, trigger_path_open: false, generator_open: false, dirty: false,
            panel_render_held: false, presentation_sample: None, display_fps: 0.0, trace_colors: [None; 4], last_adjustment: None,
        }
    }
}

mod instrument_controls;

#[derive(Script, ScriptHook)]
pub struct App {
    #[live] ui: WidgetRef,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    #[rust] logger: log_window::DesktopLog,
    #[cfg(not(target_arch = "wasm32"))]
    #[rust] ai: InstrumentAi,
    #[rust] panel: WidgetRef,
    #[rust] next: NextFrame,
    #[rust] display_service_timer: Timer,
    /// Ticks while no display asks for frames (`unseen_tick`).
    #[rust] unseen_timer: Timer,
    #[rust] frame_ticked: Option<Instant>,
    #[rust] panel_has_scanout: bool,
    #[rust] custom_layout: bool,
    #[rust] panel_prewarm: panels::PanelPrewarmStep,
    #[rust] last_panel_frame: Option<f64>,
    #[rust] panel_touching: bool,
    #[rust] has_controls_drawer: bool,
    #[rust] has_settings_modal: bool,
    #[rust] has_channel_tabs: bool,
    #[rust] has_reset_confirm: bool,
    #[rust] settings_channel: Option<Channel>,
    #[rust] zone_contact: Option<(event::DigitId, Vec2d)>,
    #[rust] shown_ref_label: Option<(usize,String)>,
    #[rust] raw_drag: Option<raw_controls::Pan>,
    #[rust] channel_page: ChannelPage,
    /// The probe types stand in the place of the input's rows.
    #[rust] probe_picker: bool,
    #[rust] trigger_page: TriggerPage,
    #[rust] settings_overflow: Option<(usize, usize, bool, bool)>,
    #[rust] pattern_input: usize,
    /// The open tab of the settings sheet: none of these is a channel's (`settings_page`).
    #[rust(true)] settings_views: bool,
    #[rust] settings_usb: bool,
    #[rust] settings_system: bool,
    #[rust] settings_logic: bool,
    #[rust] settings_bus: bool,
    #[rust] bus_config_open: bool,
    #[rust] bus_keypad_open: bool,
    #[rust] has_logic_pane: bool,
    #[rust] logic_view_stamp: Option<(Option<bool>, Option<bool>, u16, Option<u64>)>,
    #[rust] pending_picture: Option<(u64, std::path::PathBuf, Instant)> ,
    #[rust] preview_tiles: Vec<WidgetRef>,
    #[rust] preview_layer: WidgetRef,
    #[rust] unlock_contact: Option<(u64, Vec2d)>,
    #[rust] last_touch_lock: bool,
    #[rust] shown_options: Option<(Channel, input_options::InputOptions)>,
    #[rust] shown_coupling: Option<(Channel, Option<Coupling>)>,
    #[rust] settings_motion: SettingsMotion,
    /// Where the scope lies in the Views page; none while it has the whole screen.
    #[rust] scope_stage: Option<Rect>,
    /// The part of it on the scrolled page.
    #[rust] scope_shown: Option<Rect>,
    #[rust] revealed_tile: Option<LiveId>,
    #[cfg_attr(not(all(target_os = "linux", target_arch = "aarch64", not(makepad_os))), allow(dead_code))]
    #[rust] shared_public_after: Option<u64>,
    #[rust] screen: screen_sync::Sync,
    #[rust] shown_theme: Option<display_appearance::Theme>,
    #[rust] appearance_page: display_appearance::Page,
    #[rust] shown_usb: Option<usb_gadget_panel::Shown>,
    #[rust] shown_strip: Option<usb_gadget_panel::StripStamp>,
    #[rust] shown_panes: Option<panes::Panes>,
    #[rust] shown_audio: Option<audio_panel::Shown>,
    #[rust] settings_swipe: Option<settings_swipe::PageSwipe>,
    #[rust] drawn_fps: Option<u32>,
    #[rust] drawn_waveforms: [Option<WaveformView>; 4],
    #[rust] drawn_channels: Option<(Option<[bool; 4]>, Option<Channel>)>,
    #[rust] compare_demand: [spectrum::CompareMode; 4],
    #[rust] drawn_comparison: [Option<(u64,u64,spectrum::CompareMode)>; 4],
    #[rust] drawn_spectrum_result: [Option<u64>; 4],
    #[rust] drawn_empty_status: String,
    #[rust] last_labels: Option<Instant>,
    #[rust] trigger_selection: Option<(TriggerSweep, TriggerSource, TriggerSlope)>,
    #[rust] last_error: Option<(Instant, String)>,
    #[rust] safe_mode: safe_mode::SafeModeBanner,
    #[rust] bench: desktop_mode::Bench,
    #[rust] ascii: serial_ascii_widget::Overlay,
}

#[derive(Default)]
struct SettingsMotion {
    open: bool,
    amount: f64,
    from: f64,
    started: Option<Instant>,
    window_size: Vec2d,
    transparency: Option<u8>,
}

impl SettingsMotion {
    fn caches_controls(&self) -> bool {
        self.open || self.amount > 0.0
    }

    fn advance(&mut self, open: bool, now: Instant) -> bool {
        if self.open != open {
            self.open = open;
            self.from = self.amount;
            self.started = Some(now);
        }
        let Some(start) = self.started else { return false; };
        let target = if open { 1.0 } else { 0.0 };
        let duration = 0.11;
        let t = (now.duration_since(start).as_secs_f64() / duration).min(1.0);
        self.amount = self.from + (target - self.from) * (t * t * (3.0 - 2.0 * t));
        if t == 1.0 { self.amount = target; self.started = None; }
        true
    }
}

/// Release the cached controls once the closing fade has finished.
fn discard_settings_cache(cx: &mut Cx, view: &mut View) {
    if let Some((pass, _)) = view.texture_cache_ids() {
        cx.passes[pass].paint_dirty = false;
        drop(view.take_texture_snapshot(cx));
        view.draw_bg.draw_vars.empty_texture(0);
    }
}

// The first hardware counter always follows a synthetic sequence in the plot
// histories, even if the counter starts below the last warm-up sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum WaveformRecord {
    Sequence(u64),
    Hardware(u64),
    Spectrum,
}

impl Frame {
    fn waveform_record(&self) -> WaveformRecord {
        if self.synthetic_warmup { WaveformRecord::Sequence(self.sequence) }
        else { WaveformRecord::Hardware(self.hardware_frames) }
    }
}

#[derive(PartialEq)]
struct WaveformView {
    phase: (Option<bool>, Option<(usize, f64, f64)>),
    record: WaveformRecord,
    channel: Channel,
    coupling: Coupling,
    scales: [f64; 6],
    points: usize,
    running: bool,
    trigger: Option<TriggerSettings>,
}

impl WaveformView {
    fn of(frame: &Frame, mode: RenderMode) -> Self {
        Self {
            phase: (frame.timed_samples, frame.phase_raw.as_ref().map(|r| (r.samples.len(),r.x_origin,r.x_increment))),
            record: match mode {
                RenderMode::Trace => WaveformRecord::Sequence(frame.sequence),
                // The FFT's result ID drives its redraw after the worker finishes.
                mode if mode.is_spectrum() => WaveformRecord::Spectrum,
                _ => frame.waveform_record(),
            },
            channel: frame.channel,
            coupling: frame.coupling,
            scales: [frame.seconds_per_div, frame.delay_seconds, frame.x_origin, frame.x_increment,
                frame.volts_per_div, frame.offset_volts],
            points: frame.samples.len(),
            running: frame.running,
            trigger: frame.trigger,
        }
    }
}

const RENDER_CHOICES: [(LiveId, RenderMode); 9] = [
    (id!(mode_trace), RenderMode::Trace), (id!(glow_toggle), RenderMode::Phosphor),
    (id!(mode_waterfall), RenderMode::Waterfall), (id!(mode_surface), RenderMode::Surface),
    (id!(mode_spectrum), RenderMode::Spectrum), (id!(mode_spectrum_scroll), RenderMode::SpectrumScroll),
    (id!(mode_spectrum_flyout), RenderMode::SpectrumFlyout), (id!(mode_xy), RenderMode::Phase),
    (id!(mode_multimeter), RenderMode::Multimeter),
];

const CHANNEL_KEYS: [(LiveId, LiveId); 4] = [
    (id!(enable_ch1), id!(active_ch1)), (id!(enable_ch2), id!(active_ch2)),
    (id!(enable_ch3), id!(active_ch3)), (id!(enable_ch4), id!(active_ch4)),
];
fn inst(cx: &mut Cx) -> &mut Instrument { cx.get_global::<Instrument>() }

/// The instrument, about to change: the panels show it again.
fn edit(cx: &mut Cx) -> &mut Instrument {
    let s = inst(cx);
    s.dirty = true;
    s
}

/// The value after `now`, around the list.
fn cycle<T: Copy + PartialEq>(list: &[T], now: T) -> T {
    list[list.iter().position(|v| *v == now).map_or(0, |i| (i + 1) % list.len())]
}

/// A readback, or a dash while there is none.
struct OrDash<T>(Option<T>);

impl<T: Display> Display for OrDash<T> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match &self.0 { Some(v) => v.fmt(f), None => f.write_str("—") }
    }
}

impl App {
    fn report(&mut self, result: Result<(), String>) {
        if let Err(e) = result { self.last_error = Some((Instant::now(), e)); }
    }
}

fn show_input_switch(cx: &mut Cx, panel: &WidgetRef, id: LiveId, state: Option<bool>) {
    let ui = &mut panel.ui(cx);
    let widget = ui.at(id);
    if let Some(mut toggle) = widget.borrow_mut::<CheckBox>() {
        let confirmed = match state {
            Some(true) => CheckState::On, Some(false) => CheckState::Off, None => CheckState::Mixed,
        };
        if toggle.state(ui.cx) != confirmed { toggle.set_state(ui.cx, confirmed, Animate::No); }
        return;
    }
    // Older live layouts use ordinary buttons, including their state captions.
    ui.text(id, match state { Some(true) => "On", Some(false) => "Off", None => "—" })
        .enable(id, state.is_some())
        .active(id, state == Some(true));
    if let Some(mut button) = widget.borrow_mut::<Button>() {
        if button.draw_bg.draw_vars.set_dyn_instance(ui.cx, id!(known), &[f32::from(state.is_some())]) { button.redraw(ui.cx); }
    };
}

#[derive(Clone, Copy)]
enum InputSwitchRequest { Set(bool), Toggle }

impl InputSwitchRequest {
    fn read(cx: &mut Cx, panel: &WidgetRef, id: LiveId, actions: &Actions) -> Option<Self> {
        panel.check_box(cx, &[id]).changed(actions).map(Self::Set)
            .or_else(|| panel.button(cx, &[id]).clicked(actions).then_some(Self::Toggle))
    }

    fn resolve(self, current: bool) -> Option<bool> {
        let target = match self { Self::Set(on) => on, Self::Toggle => !current };
        (current != target).then_some(target)
    }
}

/// Sets a shader value of a widget; whether that changed it.
fn set_instance(ui: &mut Ui, id: LiveId, field: LiveId, on: bool) -> bool {
    let widget = ui.at(id);
    let value = [f32::from(on)];
    if let Some(mut view) = widget.borrow_mut::<View>() {
        let changed = view.draw_bg.draw_vars.set_dyn_instance(ui.cx, field, &value);
        if changed { view.redraw(ui.cx); }
        return changed;
    }
    if let Some(mut button) = widget.borrow_mut::<Button>() {
        let changed = button.draw_bg.draw_vars.set_dyn_instance(ui.cx, field, &value);
        if changed { button.redraw(ui.cx); }
        return changed;
    }
    false
}

/// The switch of a tab that is not open looks calmer: a tap on it only opens the tab.
fn show_input_tab(ui: &mut Ui, tab: LiveId, tile: LiveId, switch: LiveId, selected: bool) {
    ui.active(tab, selected);
    if set_instance(ui, tile, id!(selected), selected) {
        let quiet = f64::from(!selected);
        let mut switch = ui.at(switch);
        let cx = &mut *ui.cx;
        script_apply_eval!(cx, switch, { draw_bg +: { quiet: #(quiet) } });
    }
}

const EDIT_TABS: [LiveId; 4] = [id!(tab_ch1), id!(tab_ch2), id!(tab_ch3), id!(tab_ch4)];
const EDIT_TILES: [LiveId; 4] = [id!(channel_tile1), id!(channel_tile2), id!(channel_tile3), id!(channel_tile4)];
const PHASE_SOURCE_KEYS: [[LiveId; 4]; 2] = [
    [id!(phase_x1), id!(phase_x2), id!(phase_x3), id!(phase_x4)],
    [id!(phase_y1), id!(phase_y2), id!(phase_y3), id!(phase_y4)],
];
const PREVIEWS: [LiveId; 10] = [
    id!(preview_trace), id!(preview_phosphor), id!(preview_waterfall), id!(preview_surface),
    id!(preview_spectrum), id!(preview_scroll), id!(preview_flyout), id!(preview_meter), id!(preview_xy),
    id!(preview_multimeter),
];
/// The tiles of a channel's sheet: the plate, the key that adds the view to the swipe set.
const GALLERY: [(LiveId, LiveId, Preset); 10] = [
    (id!(tile_trace), id!(pick_trace), Preset::Wave(RenderMode::Trace)),
    (id!(tile_phosphor), id!(pick_phosphor), Preset::Wave(RenderMode::Phosphor)),
    (id!(tile_waterfall), id!(pick_waterfall), Preset::Wave(RenderMode::Waterfall)),
    (id!(tile_surface), id!(pick_surface), Preset::Wave(RenderMode::Surface)),
    (id!(tile_spectrum), id!(pick_spectrum), Preset::Wave(RenderMode::Spectrum)),
    (id!(tile_scroll), id!(pick_scroll), Preset::Wave(RenderMode::SpectrumScroll)),
    (id!(tile_flyout), id!(pick_flyout), Preset::Wave(RenderMode::SpectrumFlyout)),
    (id!(tile_meter), id!(pick_meter), Preset::Meter),
    (id!(tile_xy), id!(pick_xy), Preset::Wave(RenderMode::Phase)),
    (id!(tile_multimeter), id!(pick_multimeter), Preset::Wave(RenderMode::Multimeter)),
];
const COUPLING_KEYS: [(LiveId, Coupling); 3] =
    [(id!(coupling_dc), Coupling::DC), (id!(coupling_ac), Coupling::AC), (id!(coupling_gnd), Coupling::Ground)];
const MERGE_KEYS: [LiveId; 4] = [id!(merge_ch1), id!(merge_ch2), id!(merge_ch3), id!(merge_ch4)];
const LAYOUT_KEYS: [(LiveId, ChannelLayout); 4] = [
    (id!(view_rows), ChannelLayout::Rows), (id!(view_columns), ChannelLayout::Columns), (id!(view_grid), ChannelLayout::Grid),
    (id!(view_overlay), ChannelLayout::Overlay),
];
// The chips under the live scope: what its selected pane holds.
const PANE_KEYS: [LiveId; 4] = [id!(pane_ch1), id!(pane_ch2), id!(pane_ch3), id!(pane_ch4)];
const PANE_OVERLAY_KEYS: [(LiveId, pane_overlays::PaneOverlay); 3] = [
    (id!(pane_math), pane_overlays::PaneOverlay::Math), (id!(pane_fft), pane_overlays::PaneOverlay::Fft), (id!(pane_logic), pane_overlays::PaneOverlay::Logic),
];

const BANDWIDTH_KEYS: [(LiveId, input_options::Bandwidth); 3] = [
    (id!(bw_full), input_options::Bandwidth::Full), (id!(bw_20), input_options::Bandwidth::Megahertz(20)),
    (id!(bw_auto), input_options::Bandwidth::Auto),
];
const WEIGHT_KEYS: [(LiveId, f64); 4] = [(id!(weight_fine), 1.), (id!(weight_normal), 2.5), (id!(weight_bold), 4.), (id!(weight_max), 6.)];

const TRIGGER_CHOICES: [(LiveId, Control); 11] = [
    (id!(trig_free), Control::TriggerSweep(TriggerSweep::FreeRun)),
    (id!(trig_auto), Control::TriggerSweep(TriggerSweep::Auto)),
    (id!(trig_normal), Control::TriggerSweep(TriggerSweep::Normal)),
    (id!(trig_single), Control::TriggerSweep(TriggerSweep::Single)),
    (id!(trig_ch1), Control::TriggerSource(Channel::Ch1)),
    (id!(trig_ch2), Control::TriggerSource(Channel::Ch2)),
    (id!(trig_ch3), Control::TriggerSource(Channel::Ch3)),
    (id!(trig_ch4), Control::TriggerSource(Channel::Ch4)),
    (id!(trig_rise), Control::TriggerSlope(TriggerSlope::Rising)),
    (id!(trig_fall), Control::TriggerSlope(TriggerSlope::Falling)),
    (id!(trig_either), Control::TriggerSlope(TriggerSlope::Either)),
];

fn trigger_status_text(status: TriggerStatus) -> &'static str {
    match status {
        TriggerStatus::Stopped => "STOPPED",
        TriggerStatus::Waiting => "WAITING",
        TriggerStatus::Triggered => "TRIGGERED",
        TriggerStatus::Auto => "AUTO",
    }
}

fn quantity(value: f64, precision: usize, unit: &str, scales: &[(f64, &str)]) -> String {
    if !value.is_finite() { return "—".into(); }
    if value.abs() < scales.last().unwrap().0 * 0.001 {
        return format!("0 {unit}");
    }
    let &(scale, prefix) = scales.iter().find(|(scale, _)| value.abs() >= *scale).unwrap_or(scales.last().unwrap());
    let scaled = value / scale;
    let decimals = (precision as i32 - 1 - scaled.abs().log10().floor() as i32).clamp(0, 5) as usize;
    format!("{scaled:.decimals$} {prefix}{unit}")
}

/// Where captures and exports are written. A browser has no such place.
fn capture_directory(folder:&str)->std::io::Result<std::path::PathBuf> {
    if cfg!(target_arch="wasm32") {
        return Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "Saving files is not available in the browser"));
    }
    Ok(if cfg!(target_os="linux") && std::env::var_os("MAKEPAD_DSO_PANEL").is_some() {
        std::env::temp_dir().join("makepad-dso-captures")
    } else {
        std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir)
            .join(folder).join("Makepad DSO")
    })
}

fn volts(value: f64, digits: usize) -> String { amount(value, digits, MathUnit::Volts) }

/// A value in the unit of its channel or math trace.
fn amount(value: f64, digits: usize, unit: MathUnit) -> String {
    use MathUnit::*;
    let scales: &[(f64, &str)] = match unit {
        Volts | Amps | Watts | Joules => &[(1e3, "k"), (1., ""), (1e-3, "m"), (1e-6, "µ")],
        // A prefix on a square would be squared with it.
        VoltsSquared | AmpsSquared | Ratio | Mixed => &[(1., "")],
        _ => &[(1e9, "G"), (1e6, "M"), (1e3, "k"), (1., ""), (1e-3, "m"), (1e-6, "µ"), (1e-9, "n")],
    };
    quantity(value, digits, unit.symbol(), scales).trim_end().to_owned()
}

fn dc_readout(frame: Option<&Frame>) -> (String, &'static str) {
    match frame {
        None => ("—".into(), "Waiting for waveform"),
        Some(f) if matches!(f.coupling, Coupling::AC) => ("—".into(), "AC coupled"),
        Some(f) if matches!(f.coupling, Coupling::Ground) => ("—".into(), "Ground coupled"),
        Some(f) if f.clipped => ("—".into(), "Input clipped"),
        Some(f) if !f.dc_volts.is_finite() => ("—".into(), "Average unavailable"),
        Some(f) => (amount(f.dc_volts, 4, f.unit), "DC coupled  ·  mean"),
    }
}

fn seconds(value: f64, digits: usize) -> String {
    quantity(value, digits, "s", &[(1., ""), (1e-3, "m"), (1e-6, "µ"), (1e-9, "n")])
}

#[derive(Clone, Copy, PartialEq)]
enum Adjustment { VerticalScale, TimeScale, Offset, Delay, Trigger }

fn shift_scale(mut value: f64, steps: i32) -> f64 {
    for _ in 0..steps.unsigned_abs().min(32) {
        value = step_125(value, steps > 0);
    }
    value
}

/// Move to the neighboring 1–2–5 division, including from a fine-adjusted value.
fn step_125(value: f64, up: bool) -> f64 {
    let base = 10f64.powf(value.log10().floor());
    let factors = [0.5, 1., 2., 5., 10., 20.];
    if up {
        factors.iter().copied().map(|f| f * base).find(|&v| v > value * 1.001).unwrap_or(base * 20.)
    } else {
        factors.iter().rev().copied().map(|f| f * base).find(|&v| v < value * 0.999).unwrap_or(base * 0.5)
    }
}

mod app_display;
mod panes;
mod panels;
mod app_actions;

impl AppMain for App {
    fn script_mod(vm: &mut ScriptVm) -> ScriptValue {
        makepad_widgets::script_mod(vm);
        plot::script_mod(vm);
        log_window::script_mod(vm);
        safe_mode::script_mod(vm);
        splash_api::install(vm);
        self::script_mod(vm)
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event) {
        if matches!(event, Event::Startup) { self.start(cx); self.safe_mode.start(cx, &self.ui); }
        self.safe_mode.handle_event(cx, &self.ui, event);
        #[cfg(not(target_arch = "wasm32"))]
        {
            if matches!(event, Event::Startup) { self.ai.open(cx); }
            self.ai.handle_event(cx, event);
        }
        #[cfg(target_os = "macos")]
        if self.logger.local_input(cx, &self.ui, event) { return; }
        if cx.has_global::<Instrument>() {
            #[cfg(target_arch = "wasm32")]
            {
                self.serve_host_page(cx, event);
                // The bytes are the capture's alone. The next frame shows what they brought.
                if matches!(event, Event::WebHostBytes(_)) { return; }
            }
            // A pinch releases widget captures while the fingers are still down.
            match event {
                Event::TouchUpdate(e) => {
                    self.panel_touching = e.touches.iter().any(|p| !matches!(p.state, TouchState::Stop | TouchState::Cancel));
                    self.last_panel_frame = None;
                }
                Event::WindowLostFocus(_) => self.panel_touching = false,
                Event::Scroll(_) | Event::MouseDown(_) | Event::MouseUp(_) => self.last_panel_frame = None,
                _ => {}
            }
            if matches!(event,Event::Shutdown){
                let s=inst(cx);s.fixture.stop();s.usb_gadget.close();if let Some(c)=&s.capture{c.end();}
                // On the scope the process goes on, with another run of the app: a thread that
                // stays keeps this run's memory.
                #[cfg(not(target_arch = "wasm32"))]
                if cfg!(makepad_os) { lan_api::address(None); screen_link::end(); stream::end(); web_remote::end(); }
            }
            self.sync_display_lease(cx);
            if self.display_service_timer.is_event(event).is_some() {
                self.service_held_display(cx);
                #[cfg(not(target_arch = "wasm32"))]
                control::handle_event(cx);
                return;
            }
            if self.display_service_timer.is_empty() { self.swap_layout(cx); }
            let audio = inst(cx).audio.open;
            let meter_open = inst(cx).fixture.open;
            if !audio && !meter_open && self.handle_statistics_copy_event(cx, event) { return; }
            // While the Safe Mode popup covers the scope, input goes to the popup through the widget tree alone.
            let safe_mode = self.safe_mode.visible();
            if inst(cx).touch_locked && !safe_mode {
                if let Event::TouchUpdate(touch) = event {
                    // The lock blocks contacts throughout the UI except for a
                    // deliberate tap that starts and ends on the unlock button.
                    let unlock = self.panel.widget(cx, ids!(touch_unlock)).area().rect(cx);
                    let mut unlocked = false;
                    for p in &touch.touches {
                        match p.state {
                            TouchState::Start if unlock.contains(p.abs) => self.unlock_contact = Some((p.uid, p.abs)),
                            TouchState::Move if self.unlock_contact.is_some_and(|(uid, at)| uid == p.uid && at.distance(&p.abs) > 12.0) => self.unlock_contact = None,
                            TouchState::Stop | TouchState::Cancel if self.unlock_contact.is_some_and(|(uid, _)| uid == p.uid) => {
                                self.unlock_contact = None;
                                unlocked = p.state == TouchState::Stop && unlock.contains(p.abs);
                            }
                            _ => {}
                        }
                    }
                    // A hardware press can lock the UI midway through a touch.
                    // Release any existing widget captures without activating them.
                    if cx.fingers.is_touch_press_held() {
                        let mut cancelled = touch.clone();
                        for p in &mut cancelled.touches { p.state = TouchState::Cancel; }
                        self.ui.handle_event(cx, &Event::TouchUpdate(cancelled), &mut Scope::empty());
                    }
                    if unlocked { inst(cx).toggle_touch_lock(); }
                    return;
                }
            }
            if matches!(event, Event::WindowLostFocus(_)) { inst(cx).usb_gadget.release_inputs(); }
            if audio {
                if let Event::KeyDown(key) = event {
                    if key.key_code == KeyCode::Escape { let _ = inst(cx).audio_menu(false); }
                }
            } else if meter_open {
                if let Event::KeyDown(key) = event {
                    if key.key_code == KeyCode::Escape { inst(cx).set_focus(true); }
                }
            } else if !safe_mode {
            if self.network_touch(cx,event) { return; }
            if self.wifi_key_event(cx, event) { return; }
            if self.settings_pointer_event(cx, event) { return; }
            match event {
                Event::WindowLostFocus(_) => {
                    inst(cx).hover_gizmo(None);
                    self.cancel_raw_contact(cx);
                    if let Some(mut plot) = self.panel.widget(cx, ids!(plot)).borrow_mut::<plot::DsoPlot>() { plot.cancel_swipe(cx); }
                }
                Event::TouchUpdate(touch) => {
                    let allowed = touch.touches.iter().filter(|p| p.state == TouchState::Start)
                        .all(|p| self.pane_accepts_input(cx, p.abs));
                    let claim = self.panel.widget(cx, ids!(plot)).borrow_mut::<plot::DsoPlot>()
                        .map_or((false, None), |mut plot| plot.touch_navigation(cx, touch, allowed));
                    if let Some(cancelled) = claim.1 {
                        // Release the first finger's widget capture when a second finger takes over.
                        self.ui.handle_event(cx, &Event::TouchUpdate(cancelled), &mut Scope::empty());
                    }
                    if claim.0 { return; }
                }
                Event::Scroll(scroll) => {
                    let accept = self.pane_accepts_input(cx, scroll.abs);
                    if let Some(mut plot) = self.panel.widget(cx, ids!(plot)).borrow_mut::<plot::DsoPlot>() {
                        plot.navigate_scroll(cx, scroll, accept);
                    }
                }
                _ => {}
            }
            if let Event::KeyDown(key) = event {
                if !key.is_repeat && !key.modifiers.any() && !self.usb_typing(cx) {
                    let s = inst(cx);
                    match key.key_code {
                        code if s.desk.on => {
                            let done = s.desk_key(code).map(drop);
                            self.report(done);
                        }
                        KeyCode::KeyH => s.set_focus(!s.focus),
                        KeyCode::Escape => s.set_focus(true),
                        _ => {}
                    }
                }
            }
            }
            if self.display_service_timer.is_empty() {
                if let Some(frame) = self.next.is_event(event) {
                    let tick_start = Instant::now();
                    self.frame_ticked = Some(tick_start);
                    self.next = cx.new_next_frame_app();
                    self.tick(cx, false);
                    self.prewarm_settings(cx, frame.frame, frame.time, tick_start);
                } else if self.unseen_timer.is_event(event).is_some() {
                    self.unseen_tick(cx);
                } else if inst(cx).dirty {
                    self.tick(cx, true);
                }
            } else if matches!(event, Event::Draw(_)) {
                return;
            }
        }
        // Before the first picture, where the live trace would show every step as a late frame.
        // The web page's loading view is up until then.
        if matches!(event, Event::Startup) && (cfg!(any(makepad_os, target_arch = "wasm32")) || std::env::var("MAKEPAD_DSO_BOOT_PREWARM").as_deref() == Ok("1")) {
            self.prewarm_boot_settings(cx);
        }
        #[cfg(all(target_os="linux", target_arch="aarch64", not(makepad_os)))]
        if matches!(event, Event::Draw(_)) {
            let safe = cx.get_global_ref::<Instrument>().is_some_and(|s| s.focus && !s.desk.on && s.screen_sync_enabled
                && !s.network.open && !s.fixture.open && !s.audio.open && !s.usb_gadget.open && !s.replay.open && !s.ascii_card.open)
                && self.settings_motion.amount == 0.0;
            shared_frames::before_draw(cx, safe, &mut self.shared_public_after);
        }
        self.match_event(cx, event);
        // Settings and plot double-taps can open a menu between ticks.
        if matches!(event, Event::Actions(_)) && inst(cx).dirty {
            self.load_visible_panels(cx);
        }
        self.ui.handle_event(cx, event, &mut Scope::empty());
        if let Event::MouseMove(mv) = event {
            if self.scope_stage.is_some() && !inst(cx).desk.on {
                let over = self.pane_accepts_input(cx, mv.abs).then_some(mv.abs);
                if let Some(mut plot) = self.panel.widget(cx, ids!(plot)).borrow_mut::<plot::DsoPlot>() {
                    plot.hover_rotate(cx, over);
                }
            }
        }
        if let Event::Draw(draw) = event { self.finish_boot_prewarm(cx, draw); }
        #[cfg(not(target_arch = "wasm32"))]
        control::handle_event(cx);
    }
}
