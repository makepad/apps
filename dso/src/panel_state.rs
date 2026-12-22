//! What the panels' Splash reads (`mod.dso.state`) and sends (`mod.dso.send`). A readout is
//! published as its value, and written out only when a visible binding reads a new one.
use crate::{capture::Channel, *};
use makepad_widgets::makepad_script::*;

/// A value and how the panel writes it.
#[derive(Clone, Copy)]
pub(super) struct Text<T>(pub T, pub fn(T) -> String);

impl<T: Copy + PartialEq + 'static> ScriptStateValue for Text<T> {
    fn differs(&self, previous: &Self) -> bool { self.0 != previous.0 }
    fn to_script(&self, vm: &mut ScriptVm) -> ScriptValue { vm.new_string(&(self.1)(self.0)) }
}

/// A measured or read back number: no answer and no finite answer are both "—".
pub(super) type Reading = Text<Option<f64>>;

macro_rules! reading {
    ($value:expr, |$v:ident| $text:expr) => {
        Text($value.filter(|v: &f64| v.is_finite()), |v: Option<f64>| v.map_or_else(|| "—".to_owned(), |$v| $text))
    };
}
pub(super) use reading;

pub(super) fn volts_reading(v: Option<f64>) -> Reading { reading!(v, |v| volts(v, 4)) }
pub(super) fn seconds_reading(t: Option<f64>) -> Reading { reading!(t, |t| seconds(t, 4)) }

macro_rules! commands {
    ($vm:ident, $($sink:ident: $command:ident),*) => {$(
        $vm.set_command_sink::<$command>(ids!(dso.send.$sink));
        let api = $command::script_api($vm);
        let send = $vm.module(id!(dso));
        let send = $vm.value(send, id!(send)).as_object().expect("made by the sink");
        $vm.set_value_def(send, id_lut!($command), api);
    )*};
}

/// Before any panel is evaluated, and again on a reload.
pub(super) fn install(vm: &mut ScriptVm) {
    use {audio_panel::*, bus_panel::*, component_panel::*, display_appearance::*, event_controls::*, fra_panel::*, generator_panel::*, measurement_panel::*,
        network_panel::*, raw_controls::*, replay_panel::*, safe_mode::*, trigger_panel::*, usb_gadget_panel::*};
    vm.declare_state::<PanelState>(ids!(dso.state.panel));
    vm.declare_state::<ViewState>(ids!(dso.state.view));
    vm.declare_state::<ReadoutState>(ids!(dso.state.readout));
    vm.declare_state::<LogicState>(ids!(dso.state.logic));
    vm.declare_state::<TriggerState>(ids!(dso.state.trigger));
    vm.declare_state::<GeneratorState>(ids!(dso.state.generator));
    vm.declare_state::<TimingState>(ids!(dso.state.timing));
    vm.declare_state::<StatisticsState>(ids!(dso.state.statistics));
    vm.declare_state::<AppearanceState>(ids!(dso.state.appearance));
    vm.declare_state::<BusState>(ids!(dso.state.bus));
    vm.declare_state::<RawState>(ids!(dso.state.raw));
    vm.declare_state::<SearchState>(ids!(dso.state.search));
    vm.declare_state::<ReplayState>(ids!(dso.state.replay));
    vm.declare_state::<ResponseState>(ids!(dso.state.response));
    vm.declare_state::<ComponentState>(ids!(dso.state.component));
    vm.declare_state::<AudioState>(ids!(dso.state.audio));
    vm.declare_state::<UsbState>(ids!(dso.state.usb));
    vm.declare_state::<NetworkState>(ids!(dso.state.network));
    vm.declare_state::<PairingState>(ids!(dso.state.pairing));
    vm.declare_state::<BrowserState>(ids!(dso.state.browser));
    vm.declare_state::<SafeState>(ids!(dso.state.safe_mode));
    #[cfg(target_os = "macos")]
    {
        vm.declare_state::<log_window::LogState>(ids!(dso.state.logger));
        use log_window::LogCmd;
        commands!(vm, logger: LogCmd);
    }
    commands!(vm, panel: PanelCmd, view: ViewCmd, instrument: ScopeCmd, trigger: TriggerCmd, path: PathCmd,
        generator: GeneratorCmd, statistics: StatisticsCmd, appearance: AppearanceCmd, bus: BusCmd, raw: RawCmd, search: SearchCmd,
        replay: ReplayCmd, response: ResponseCmd, component: ComponentCmd, audio: AudioCmd, usb: UsbCmd, network: NetworkCmd, safe_mode: SafeModeCmd);
}

/// `mod.dso.state.panel`: which parts of the panel are up.
#[derive(ScriptState)]
pub struct PanelState {
    /// Settings are open.
    open: bool,
    /// "component", "usb" or "audio" has the whole display. Nil: the instrument has.
    workspace: Option<&'static str>,
    /// A pairing card has the settings sheet.
    staged: bool,
    meter: bool,
    scope: bool,
    /// The digital pane is up beside the analog one.
    digital: bool,
    locked: bool,
    confirming: bool,
    /// The theme palette covers the settings page.
    palette: bool,
    settings_key: bool,
    /// Nil hides the badge.
    fps: Option<u32>,
    /// "channel", "logic", "system", "trigger", or none
    tab: &'static str,
    page: &'static str,
    channel: u8,
    bus: bool,
    input1: Option<bool>,
    input2: Option<bool>,
    input3: Option<bool>,
    input4: Option<bool>,
    logic: Option<bool>,
    screen_sync: bool,
}

/// `mod.dso.state.view`: how the edited channel is drawn and connected.
#[derive(ScriptState)]
pub struct ViewState {
    /// A `RenderMode` name, or "meter".
    mode: &'static str,
    spectral: bool,
    /// The input is off: its previews show examples.
    examples: bool,
    width: f64,
    depth: Text<f64>,
    zoom: bool,
    layout: &'static str,
    peaks: bool,
    compare: &'static str,
    phase_x: u8,
    phase_y: u8,
    /// The channels sharing this one's pane, bit by bit.
    pane: Text<u8>,
    shared: bool,
    merge1: bool,
    merge2: bool,
    merge3: bool,
    merge4: bool,
    volts_div: Text<Option<f64>>,
    offset: Text<Option<f64>>,
    coupling: Option<&'static str>,
    probe: Text<Option<f64>>,
    ratio: Option<f64>,
    bandwidth: Text<Option<input_options::Bandwidth>>,
}

/// `mod.dso.state.readout`: live values for the stock panel and for custom layouts.
#[derive(ScriptState)]
pub struct ReadoutState {
    time_div: Reading,
    delay: Reading,
    ethernet: Text<Option<std::net::Ipv4Addr>>,
    link: Arc<str>,
    run: &'static str,
    /// The active input: nil before the instrument reports one.
    channel: Option<u8>,
    dc: Reading,
    dc_note: &'static str,
    /// Pinned to CH1 across front-panel selection changes.
    ch1_dc: Reading,
    ch1_dc_note: &'static str,
    min: Reading,
    max: Reading,
    peak_to_peak: Reading,
    rms: Reading,
    points: Option<usize>,
    adc_rate: Reading,
    rates: Text<Option<(f64, f64, f64)>>,
    cursor_channel: u8,
    cursors: &'static str,
    record: Option<u64>,
}

/// `mod.dso.state.logic`.
#[derive(ScriptState)]
pub struct LogicState {
    status: Arc<str>,
    lines: u16,
    record: Text<(Option<bool>, Option<(usize, f64)>)>,
    threshold1: Reading,
    threshold2: Reading,
}

/// `mod.dso.send.panel`.
#[derive(Script, ScriptHook, Clone, Debug, PartialEq)]
pub enum PanelCmd {
    #[pick] Toggle,
    Close,
    Lock,
    #[live(1)] Channel(u32),
    Logic,
    Trigger,
    System,
    // "views", "input", "measurements" or "statistics"
    #[live(Default::default())] Page(String),
    #[live(false)] Scroll(bool),
    ScreenSync,
    Screenshot,
    /// Asks before the defaults are restored.
    Defaults,
    #[live(false)] Restore(bool),
}

/// `mod.dso.send.view`: the edited channel's picture. A `bool` is a step up.
#[derive(Script, ScriptHook, Clone, Debug, PartialEq)]
pub enum ViewCmd {
    #[pick] Zoom,
    #[live(Default::default())] Mode(String),
    #[live(Default::default())] Layout(String),
    #[live(2.5)] Width(f64),
    #[live(false)] Depth(bool),
    #[live(1)] Merge(u32),
    Separate,
    Peaks,
    Compare,
    ClearCompare,
    #[live(1)] PhaseX(u32),
    #[live(1)] PhaseY(u32),
    ClearHistory,
    History,
    #[live(false)] Record(bool),
    Cursors,
    #[live(false)] CursorA(bool),
    #[live(false)] CursorB(bool),
}

/// `mod.dso.send.instrument`: the instrument's own controls. A `bool` alone is a step up.
#[derive(Script, ScriptHook, Clone, Debug, PartialEq)]
pub enum ScopeCmd {
    #[pick] Autoset,
    #[live(true)] Run(bool),
    Single,
    #[live(false)] Time(bool),
    #[live(false)] Delay(bool),
    ZeroDelay,
    #[live(false)] Volts(bool),
    #[live(false)] Offset(bool),
    ZeroOffset,
    #[live(Default::default())] Coupling(String),
    #[live(1.0)] Probe(f64),
    #[live(Default::default())] Bandwidth(String),
    #[live(1, false)] Input(u32, bool),
    #[live(false)] Logic(bool),
    #[live(0)] LogicLine(u32),
    #[live(1, false)] LogicThreshold(u32, bool),
}

/// Channel 1 to 4 by the number on its key.
pub(super) fn numbered(channel: u32) -> Option<Channel> {
    CHANNELS.get((channel as usize).checked_sub(1)?).copied()
}

fn coupling_name(coupling: Coupling) -> &'static str {
    match coupling { Coupling::DC => "DC", Coupling::AC => "AC", Coupling::Ground => "Ground", Coupling::DC50 => "DC50" }
}

/// What `cmd` asks of the instrument for the edited channel. Nothing when it already is so, or
/// when the state it starts from was never read back.
fn scope_control(cmd: &ScopeCmd, edit: Channel, inputs: Option<[bool; 4]>, logic: Option<&capture::LogicSnapshot>) -> Option<Control> {
    Some(match cmd {
        ScopeCmd::Autoset => Control::Autoset,
        &ScopeCmd::Run(on) => Control::Running(on),
        ScopeCmd::Single => Control::Single,
        ScopeCmd::ZeroDelay => Control::DelaySeconds(0.),
        ScopeCmd::ZeroOffset => Control::ChannelOffset(edit, 0.),
        ScopeCmd::Coupling(name) => Control::ChannelCoupling(edit,
            [Coupling::DC, Coupling::AC, Coupling::Ground].into_iter().find(|c| coupling_name(*c) == name)?),
        &ScopeCmd::Probe(ratio) => Control::ProbeRatio(edit, ratio),
        ScopeCmd::Bandwidth(token) => Control::Bandwidth(edit, input_options::Bandwidth::parse(token)?),
        &ScopeCmd::Input(number, on) => {
            let ch = numbered(number)?;
            if inputs?[ch.index()] == on { return None; }
            Control::ChannelEnabled(ch, on)
        }
        &ScopeCmd::Logic(on) => {
            if logic?.enabled? == on { return None; }
            Control::LogicEnabled(on)
        }
        &ScopeCmd::LogicLine(line) => Control::LogicLine(line as u8, logic?.lines & 1u16.checked_shl(line)? == 0),
        &ScopeCmd::LogicThreshold(pod, up) => {
            let level = logic?.thresholds?.get((pod as usize).checked_sub(1)?)? + if up { 0.1 } else { -0.1 };
            Control::LogicThreshold(pod as u8, ((level * 10.).round() / 10.).clamp(-15., 15.))
        }
        ScopeCmd::Time(_) | ScopeCmd::Delay(_) | ScopeCmd::Volts(_) | ScopeCmd::Offset(_) => return None,
    })
}

impl Instrument {
    pub(super) fn trigger_status(&self) -> Option<TriggerStatus> {
        self.trigger().map(|t| t.status).or_else(|| self.frame().map(|f| f.trigger_status))
    }

    pub(super) fn free_running(&self) -> bool {
        self.trigger().is_some_and(|t| t.sweep == TriggerSweep::FreeRun && t.status != TriggerStatus::Stopped)
    }

    /// The edited channel's present record, without the synthetic ones that fill a plot at the start.
    pub(super) fn reading(&self, ch: Channel) -> Option<Arc<Frame>> {
        self.plot_frames()[ch.index()].clone().filter(|f| !f.synthetic_warmup)
    }

    fn inputs(&self) -> Option<[bool; 4]> { self.snapshot.as_ref()?.channel_enabled }
}

/// `text` in `cached`'s allocation while it stays the same.
fn cached_text(cached: &mut Arc<str>, text: &str) -> Arc<str> {
    if **cached != *text { *cached = text.into(); }
    cached.clone()
}

impl App {
    pub(super) fn edited_channel(&self, s: &Instrument) -> Channel {
        if self.has_channel_tabs { self.settings_channel.unwrap_or(Channel::Ch1) } else { s.selected_channel() }
    }

    /// The settings tab in front, and its page.
    pub(super) fn settings_page(&self, s: &Instrument) -> (&'static str, &'static str) {
        let channel = || match self.channel_page {
            ChannelPage::Views => "views", ChannelPage::Input => "input",
            ChannelPage::Measurements => "measurements", ChannelPage::Statistics => "statistics",
        };
        if s.trigger_menu { ("trigger", "trigger") }
        else if self.has_channel_tabs && self.settings_logic { ("logic", "logic") }
        else if self.has_channel_tabs && self.settings_system {
            ("system", if s.fixture.open { "component" } else if s.network.open { "network" } else if s.generator_open { "generator" }
                else if s.fra.open { "response" } else if s.replay.open { "replay" } else { "system" })
        } else if s.confirm_default && !s.focus && self.has_reset_confirm { ("", channel()) }
        else { ("channel", channel()) }
    }

    pub(super) fn panel_state(&self, s: &Instrument, workspace: Option<&'static str>, meter: bool, fps: Option<u32>) -> PanelState {
        let logic = s.logic_enabled();
        let inputs = s.inputs();
        let input = |i: usize| inputs.map(|on| on[i]);
        let digital = self.has_logic_pane && logic == Some(true);
        let hint = cfg!(target_os = "macos") || meter || self.controls_hint_until.is_some();
        let (tab, page) = self.settings_page(s);
        PanelState {
            open: !s.focus,
            workspace,
            // A custom panel without the stage keeps its settings on screen.
            staged: s.network.staged && (!self.custom_layout || self.has_pair_stage),
            meter,
            scope: !meter && (!digital || inputs.is_some_and(|on| on.contains(&true))),
            digital,
            locked: s.touch_locked,
            confirming: s.confirm_default && !s.focus && self.has_reset_confirm,
            palette: self.theme_palette_open,
            settings_key: s.raw.source.is_none() && (!self.has_settings_modal || s.focus) && (!s.focus || s.overlays_visible && hint),
            fps,
            tab, page,
            channel: self.edited_channel(s).number(),
            bus: self.settings_bus,
            input1: input(0), input2: input(1), input3: input(2), input4: input(3),
            logic,
            screen_sync: s.screen_sync_enabled,
        }
    }

    pub(super) fn view_state(&self, s: &Instrument) -> ViewState {
        let edit = self.edited_channel(s);
        let i = edit.index();
        let inputs = s.inputs();
        let on = inputs.unwrap_or([false; 4]);
        let options = s.snapshot.as_ref().map(|s| s.setup.options[i]).unwrap_or_default();
        let vertical = s.channel_setup(edit);
        // A pane is offered its neighbours only while the edited input is on.
        let pane = if on[i] { CHANNELS.iter().fold(0u8, |mask, ch| mask | u8::from(s.view_groups[ch.index()] == s.view_groups[i]) << ch.index()) } else { 0 };
        let merge = |other: usize| pane != 0 && on[other] && pane & (1 << other) == 0;
        let meter = s.channel_meters[i];
        ViewState {
            mode: if meter { "meter" } else { s.channel_modes[i].name() },
            spectral: !meter && s.channel_modes[i].is_spectrum(),
            examples: inputs.is_some_and(|on| !on[i]),
            width: s.trace_weight,
            depth: Text(s.waterfall_depth, |depth| format!("Depth   {:.0}%", depth * 100.)),
            zoom: s.wave_zoom,
            layout: s.channel_layout.name(),
            peaks: s.fft_markers[i],
            compare: s.fft_comparison[i].label(),
            phase_x: s.phase_inputs[i][0].number(),
            phase_y: s.phase_inputs[i][1].number(),
            pane: Text(pane, |mask| {
                let members: Vec<_> = CHANNELS.iter().filter(|ch| mask & (1 << ch.index()) != 0).map(|ch| format!("CH{}", ch.number())).collect();
                format!("PANE   {}", members.join(" + "))
            }),
            shared: pane.count_ones() > 1,
            merge1: merge(0), merge2: merge(1), merge3: merge(2), merge4: merge(3),
            volts_div: Text(vertical.map(|v| v.0), |v| v.map_or_else(|| "— /div".into(), |v| format!("{}/div", volts(v, 2)))),
            offset: Text(vertical.map(|v| v.1), |v| v.map_or_else(|| "— V".into(), |v| volts(v, 3))),
            coupling: vertical.map(|v| coupling_name(v.2)),
            probe: Text(options.probe_ratio, |ratio| ratio.map_or_else(|| "PROBE   —".into(), |ratio| format!("PROBE   {ratio}×"))),
            ratio: options.probe_ratio,
            bandwidth: Text(options.bandwidth, |band| format!("BANDWIDTH   {}", band.map_or_else(|| "—".into(), |band| band.label()))),
        }
    }

    pub(super) fn readout_state(&mut self, s: &Instrument) -> ReadoutState {
        let active = s.frame();
        let horizontal = s.snapshot.as_ref().and_then(|s| s.setup.horizontal)
            .or_else(|| active.as_ref().map(|f| (f.seconds_per_div, f.delay_seconds)));
        let (dc, dc_note) = dc_reading(active.as_deref());
        let (ch1_dc, ch1_dc_note) = dc_reading(s.reading(Channel::Ch1).as_deref());
        let shown = if self.has_channel_tabs && self.settings_page(s).0 == "channel" { s.reading(self.edited_channel(s)) } else { active };
        let f = shown.as_deref();
        let level = |value: fn(&Frame) -> f64| reading!(f.map(value), |v| volts(v, 3));
        let error = self.last_error.as_ref().filter(|(at, _)| at.elapsed().as_secs() < 4).map(|(_, error)| error.as_str());
        ReadoutState {
            time_div: reading!(horizontal.map(|h| h.0), |t| seconds(t, 2)),
            delay: reading!(horizontal.map(|h| h.1), |t| seconds(t, 3)),
            ethernet: Text(s.snapshot.as_ref().and_then(|s| s.ethernet_ip).or_else(|| s.network.verified_ipv4()),
                |ip| ip.map_or_else(|| "Unavailable".into(), |ip| ip.to_string())),
            link: cached_text(&mut self.link_text, error.unwrap_or(s.status())),
            run: match s.trigger_status() {
                Some(TriggerStatus::Stopped) => "STOP",
                Some(_) if s.free_running() => "FREE RUN",
                Some(TriggerStatus::Waiting) => "WAIT",
                Some(_) => "RUN",
                None if s.inputs().is_some() => "NO DATA",
                None => "OFFLINE",
            },
            channel: s.active_channel().map(|ch| ch.number()),
            dc: volts_reading(dc), dc_note,
            ch1_dc: volts_reading(ch1_dc), ch1_dc_note,
            min: level(|f| f.min_volts),
            max: level(|f| f.max_volts),
            peak_to_peak: level(|f| f.max_volts - f.min_volts),
            rms: level(|f| f.rms_volts),
            points: f.map(|f| f.samples.len()),
            adc_rate: reading!(f.map(|f| f.adc_sample_rate_hz), |hz| quantity(hz, 3, "Sa/s", &[(1e9, "G"), (1e6, "M"), (1e3, "k"), (1., "")])),
            rates: Text(f.map(|f| (s.display_fps, f.hardware_fps, f.transfer_fps)), |rates| rates.map_or_else(String::new, |(display, hardware, reads)|
                format!("{display:.1} display fps   ·   {hardware:.1} HW frames/s   ·   {reads:.1} reads/s"))),
            cursor_channel: s.selected_channel().number(),
            cursors: s.cursors.mode_name(),
            record: s.history_record(),
        }
    }

    pub(super) fn logic_state(&mut self, logic: &capture::LogicSnapshot) -> LogicState {
        let threshold = |pod: usize| reading!(logic.thresholds.map(|v| v[pod]), |v| volts(v, 2));
        LogicState {
            status: cached_text(&mut self.logic_text, &logic.status),
            lines: logic.lines,
            record: Text((logic.probe, logic.trace.as_ref().map(|r| (r.words.len(), r.x_increment))), |now| match now {
                (Some(false), _) => "Connect the digital probe to the LA port".into(),
                (_, Some((samples, step))) => format!("{samples} samples   ·   {}/sample", seconds(step, 3)),
                (Some(true), None) => "Probe connected".into(),
                _ => "Probe detection unavailable".into(),
            }),
            threshold1: threshold(0),
            threshold2: threshold(1),
        }
    }

    /// Shows what the instrument refused.
    pub(super) fn report(&mut self, result: Result<(), String>) {
        if let Err(error) = result { self.last_error = Some((Instant::now(), error)); }
    }

    pub(super) fn control(&mut self, cx: &mut Cx, control: Option<Control>) {
        if let Some(control) = control {
            let result = cx.get_global::<Instrument>().set(control);
            self.report(result);
        }
    }

    pub(super) fn panel_command(&mut self, cx: &mut Cx, cmd: &PanelCmd) {
        let s = cx.get_global::<Instrument>();
        s.dirty = true;
        if matches!(cmd, PanelCmd::Toggle | PanelCmd::Close | PanelCmd::Channel(_) | PanelCmd::Logic | PanelCmd::Trigger | PanelCmd::System) {
            self.theme_palette_open = false;
        }
        match cmd {
            PanelCmd::Toggle => s.set_focus(!s.focus),
            PanelCmd::Close => s.set_focus(true),
            PanelCmd::Lock => s.toggle_touch_lock(),
            PanelCmd::ScreenSync => s.set_screen_sync(!s.screen_sync_enabled),
            PanelCmd::Screenshot => { s.set_focus(true); s.request_screenshot(); }
            PanelCmd::Defaults => s.request_default_setup(),
            &PanelCmd::Restore(apply) => {
                let confirmed = std::mem::take(&mut s.confirm_default) && apply;
                self.control(cx, confirmed.then_some(Control::DefaultSetup));
            }
            &PanelCmd::Channel(number) => {
                let Some(ch) = numbered(number) else { return };
                s.set_trigger_menu(false);
                self.settings_channel = Some(ch);
                (self.settings_logic, self.settings_system) = (false, false);
                self.open_channel_page(cx, ChannelPage::Views);
            }
            PanelCmd::Logic => s.open_logic_settings(),
            PanelCmd::Trigger => {
                s.set_trigger_menu(true);
                self.settings_logic = false;
                self.open_trigger_page(cx, TriggerPage::Main);
            }
            PanelCmd::System => {
                let again = self.settings_system && !self.settings_logic && !s.trigger_menu;
                s.set_trigger_menu(false);
                (self.settings_logic, self.settings_system) = (false, true);
                if again {
                    self.appearance_page = display_appearance::Page::System;
                    self.panel.view(cx, ids!(system_panel)).set_scroll_pos(cx, dvec2(0., 0.));
                }
            }
            PanelCmd::Page(name) => self.open_channel_page(cx, match name.as_str() {
                "input" => ChannelPage::Input,
                "measurements" => ChannelPage::Measurements,
                "statistics" => ChannelPage::Statistics,
                _ => ChannelPage::Views,
            }),
            &PanelCmd::Scroll(down) => self.page_settings_scroll(cx, if down { 1 } else { -1 }),
        }
    }

    pub(super) fn view_command(&mut self, cx: &mut Cx, cmd: &ViewCmd) {
        let s = cx.get_global::<Instrument>();
        s.dirty = true;
        let edit = self.edited_channel(s);
        let steps = |up: bool| if up { 1 } else { -1 };
        match cmd {
            ViewCmd::Mode(name) if name == "meter" => s.set_channel_meter(edit, true),
            ViewCmd::Mode(name) => {
                let Some(mode) = RenderMode::from_name(name) else { return };
                s.set_channel_render_mode(edit, mode);
                if mode == RenderMode::Multimeter { s.set_focus(true); }
            }
            ViewCmd::Layout(name) => if let Some(layout) = ChannelLayout::from_name(name) { s.set_channel_layout(layout); },
            &ViewCmd::Width(width) => { s.set_trace_weight(width); }
            &ViewCmd::Depth(up) => s.set_waterfall_depth(s.waterfall_depth + if up { 0.1 } else { -0.1 }),
            ViewCmd::Zoom => { s.toggle_wave_zoom(); }
            &ViewCmd::Merge(number) => if let Some(other) = numbered(number) { s.merge_channels(edit, other); },
            ViewCmd::Separate => { s.unmerge_channel(edit); }
            ViewCmd::Peaks => s.set_fft_markers(edit, !s.fft_markers[edit.index()]),
            ViewCmd::Compare => { s.set_fft_comparison(edit, s.fft_comparison[edit.index()].next()); }
            ViewCmd::ClearCompare => { s.clear_fft_comparison(edit); }
            &ViewCmd::PhaseX(number) | &ViewCmd::PhaseY(number) => {
                let axis = usize::from(matches!(cmd, ViewCmd::PhaseY(_)));
                let Some(ch) = numbered(number) else { return };
                let mut pair = s.phase_inputs[edit.index()];
                if pair[1 - axis] == ch { pair.swap(0, 1); } else { pair[axis] = ch; }
                s.set_phase_inputs(edit, pair);
            }
            ViewCmd::ClearHistory => { let result = s.clear_display(); self.report(result); }
            ViewCmd::History => { s.toggle_record_history(); }
            &ViewCmd::Record(next) => { s.step_record_history(steps(next)); }
            ViewCmd::Cursors => if !s.cycle_cursors() { self.report(Err("Choose a waveform view for cursors".into())); },
            &ViewCmd::CursorA(up) => { s.adjust_cursor(0, steps(up)); }
            &ViewCmd::CursorB(up) => { s.adjust_cursor(1, steps(up)); }
        }
    }

    pub(super) fn scope_command(&mut self, cx: &mut Cx, cmd: &ScopeCmd) {
        let s = cx.get_global::<Instrument>();
        s.dirty = true;
        let edit = self.edited_channel(s);
        let steps = |up: bool| if up { 1 } else { -1 };
        let result = match *cmd {
            ScopeCmd::Time(up) => s.adjust(Adjustment::TimeScale, steps(up)),
            ScopeCmd::Delay(up) => s.adjust(Adjustment::Delay, steps(up)),
            ScopeCmd::Volts(up) => s.adjust_channel(edit, Adjustment::VerticalScale, steps(up)),
            ScopeCmd::Offset(up) => s.adjust_channel(edit, Adjustment::Offset, steps(up)),
            _ => {
                let logic = s.capture.as_ref().map(|c| c.logic());
                scope_control(cmd, edit, s.inputs(), logic.as_deref()).map_or(Ok(()), |control| s.set(control))
            }
        };
        self.report(result);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::{end_turn, panel_app_with, test_frame};
    use std::{alloc::{GlobalAlloc, Layout as AllocLayout, System}, cell::{Cell, RefCell}, rc::Rc};

    thread_local! {
        static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
        static EVALUATIONS: Cell<usize> = const { Cell::new(0) };
    }

    struct Counting;
    // SAFETY: every operation goes to `System` with the caller's own arguments.
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: AllocLayout) -> *mut u8 {
            let _ = ALLOCATIONS.try_with(|count| count.set(count.get() + 1));
            unsafe { System.alloc(layout) }
        }
        unsafe fn realloc(&self, at: *mut u8, layout: AllocLayout, size: usize) -> *mut u8 {
            let _ = ALLOCATIONS.try_with(|count| count.set(count.get() + 1));
            unsafe { System.realloc(at, layout, size) }
        }
        unsafe fn dealloc(&self, at: *mut u8, layout: AllocLayout) { unsafe { System.dealloc(at, layout) } }
    }
    #[global_allocator]
    static COUNTING: Counting = Counting;

    /// The stock panel, whose app gets the commands its controls send.
    struct Rig { cx: Cx, app: Rc<RefCell<App>> }

    impl Rig {
        fn new() -> Self {
            let slot = Rc::new(RefCell::new(None::<Rc<RefCell<App>>>));
            let running = slot.clone();
            let (mut cx, app) = panel_app_with(Box::new(move |cx, event| {
                let app = running.borrow().clone();
                if let (Event::Actions(actions), Some(app)) = (event, app) { app.borrow_mut().handle_actions(cx, actions); }
            }));
            cx.with_vm(|vm| vm.capture_errors());
            let app = Rc::new(RefCell::new(app));
            *slot.borrow_mut() = Some(app.clone());
            let mut rig = Self { cx, app };
            rig.read_back(|_| ());
            cx_state(&mut rig.cx).set_focus(false);
            rig.show();
            rig
        }

        fn read_back(&mut self, edit: impl FnOnce(&mut Snapshot)) {
            let mut snapshot = Snapshot { channel_enabled: Some([true, false, true, false]), active_channel: Some(Channel::Ch1), setup: Default::default(),
                frames: Default::default(), frame: None, trigger: None, ethernet_ip: None, status: "Connected".into() };
            edit(&mut snapshot);
            cx_state(&mut self.cx).accept_snapshot(Arc::new(snapshot));
        }

        fn show(&mut self) {
            self.app.borrow_mut().tick(&mut self.cx, true);
            end_turn(&mut self.cx);
        }

        fn widget(&self, id: LiveId) -> WidgetRef {
            let widget = self.app.borrow().panel.widget(&self.cx, &[id]);
            assert!(!widget.is_empty(), "no {id:?}");
            widget
        }

        /// The user presses the control `id`.
        fn press(&mut self, id: LiveId) {
            use makepad_widgets::makepad_platform::a11y_tree::*;
            let widget = self.widget(id);
            let request = |action| ActionRequest { req: 0, node: NodeId::widget(widget.widget_uid().0), action, arg: ActionArg::None };
            let result = if let Some(mut switch) = widget.borrow_mut::<CheckBox>() {
                switch.handle_action(&mut self.cx, &request(Actions::TOGGLE), &mut Scope::empty())
            } else {
                widget.borrow_mut::<Button>().expect("a control").handle_action(&mut self.cx, &request(Actions::PRESS), &mut Scope::empty())
            };
            assert_eq!(result, ActionResult::Handled, "{id:?}");
            self.cx.handle_actions();
            end_turn(&mut self.cx);
            self.show();
        }

        fn errors(&mut self) -> Vec<String> {
            self.cx.with_vm(|vm| { let errors = vm.take_errors(); vm.capture_errors(); errors.iter().map(|e| e.to_string()).collect() })
        }
    }

    fn cx_state(cx: &mut Cx) -> &mut Instrument { cx.get_global::<Instrument>() }

    #[test]
    fn every_page_shows_the_published_state_and_never_a_value_not_read_back() {
        let mut rig = Rig::new();
        assert!(rig.widget(id!(settings_columns)).visible());
        assert_eq!(rig.widget(id!(editor_title)).text(), "CH1 views");
        assert_eq!(rig.widget(id!(link_state)).text(), "Connected");
        let switch = |rig: &Rig, id| { let switch = rig.widget(id); let switch = switch.borrow::<CheckBox>().unwrap(); (switch.state(&rig.cx), switch.disabled(&rig.cx)) };
        assert_eq!(switch(&rig, id!(enable_ch1)), (CheckState::On, false));
        assert_eq!(switch(&rig, id!(enable_ch2)), (CheckState::Off, false));
        assert_eq!(switch(&rig, id!(enable_logic)), (CheckState::Mixed, true));
        rig.press(id!(tab_ch3));
        assert_eq!(rig.widget(id!(editor_title)).text(), "CH3 views");
        rig.press(id!(channel_input_open));
        assert!(rig.widget(id!(channel_input_page)).visible() && !rig.widget(id!(settings_columns)).visible());
        assert_eq!([id!(volts_div), id!(offset), id!(coupling_label), id!(probe_label), id!(bandwidth_label)].map(|id| rig.widget(id).text()),
            ["— /div", "— V", "COUPLING   —", "PROBE   —", "BANDWIDTH   —"]);
        rig.press(id!(channel_input_back));
        rig.press(id!(timing_open));
        assert_eq!([id!(timing_title), id!(timing_frequency), id!(timing_voltage)].map(|id| rig.widget(id).text()),
            ["CH3 measurements", "—", "DC  —     ·     Peak to peak  —"]);
        rig.press(id!(stats_open));
        rig.show();
        let rows = |rig: &Rig| rig.widget(id!(stats_table)).borrow::<View>().unwrap().children.iter()
            .map(|(_, line)| line.borrow::<View>().unwrap().children.iter().map(|(_, cell)| cell.text()).collect::<Vec<_>>().join("|")).collect::<Vec<_>>();
        assert_eq!(rows(&rig).len(), 9);
        assert_eq!(rows(&rig)[..2], ["Metric|Unit|Current|Min|Max|Mean|SD|Count", "Mean voltage|V|—|—|—|—|—|0"]);
        assert_eq!(rig.widget(id!(stats_missing)).text(), "Waiting for waveform");
        rig.press(id!(stats_window));
        rig.press(id!(stats_start_more));
        assert_eq!([id!(stats_window), id!(stats_gate)].map(|id| rig.widget(id).text()), ["Window   64 acquisitions", "Gate   10–100%"]);

        rig.press(id!(trigger_tab));
        assert_eq!([id!(trig_state), id!(trig_source_label), id!(trig_level), id!(family_open)].map(|id| rig.widget(id).text()),
            ["NO READBACK", "SOURCE   —", "—", "Family   —"]);
        rig.press(id!(path_open));
        assert!(rig.widget(id!(path_controls)).visible() && !rig.widget(id!(trigger_sweep_page)).visible());
        assert_eq!([id!(trigger_page_title), id!(path_noise), id!(path_holdoff), id!(path_status)].map(|id| rig.widget(id).text()),
            ["Signal path", "Noise rejection    —", "—", "Waiting for instrument path readback"]);
        rig.read_back(|s| {
            s.setup.trigger_path = crate::trigger_path::Settings::from_reply("LFR;1;0;1");
            s.setup.trigger_family.family = Some(crate::trigger_family::Family::Edge);
        });
        rig.show();
        assert_eq!([id!(path_noise), id!(path_holdoff), id!(path_status)].map(|id| rig.widget(id).text()),
            ["Noise rejection    On", "Off", "Edge coupling   LF reject"]);
        rig.press(id!(path_ac));
        assert_eq!(rig.widget(id!(link_state)).text(), "Acquisition unavailable", "the command reached the instrument, and its refusal the footer");

        rig.press(id!(path_noise));
        rig.press(id!(trigger_page_back));
        rig.press(id!(family_open));
        rig.press(id!(trigger_page_back));
        for (family, shown) in [(crate::trigger_family::Family::Pulse, [true, false]), (crate::trigger_family::Family::Delay, [false, true])] {
            rig.read_back(|s| s.setup.trigger_family = crate::trigger_family::Settings { family: Some(family), ..Default::default() });
            rig.show();
            rig.press(id!(qualifiers_open));
            assert_eq!([id!(family_polarity), id!(secondary_open)].map(|id| rig.widget(id).visible()), shown, "{family:?}");
            rig.press(id!(trigger_page_back));
        }

        rig.app.borrow_mut().last_error = None;
        rig.press(id!(zero_delay));
        assert_eq!(rig.widget(id!(link_state)).text(), "Acquisition unavailable");
        rig.press(id!(themes_open));
        assert!(rig.widget(id!(theme_controls)).visible() && !rig.widget(id!(settings_page_content)).visible());
        rig.press(id!(themes_back));
        assert!(!rig.widget(id!(theme_controls)).visible());

        rig.press(id!(system_tab));
        rig.press(id!(generator_open));
        assert!(rig.widget(id!(generator_panel)).visible() && !rig.widget(id!(system_panel)).visible());
        assert_eq!([id!(generator_output), id!(generator_frequency), id!(generator_offset)].map(|id| rig.widget(id).text()), ["No output readback", "—", "—"]);
        assert!(rig.widget(id!(gen_wave_sine)).disabled(&rig.cx) && !rig.widget(id!(gen_frequency_row)).visible());
        rig.press(id!(generator_back));
        rig.press(id!(tab_logic));
        assert_eq!(rig.widget(id!(logic_settings)).visible(), true);
        assert_eq!(rig.errors(), Vec::<String>::new());
    }

    #[test]
    fn every_tool_opens_from_its_link_and_leads_back() {
        let mut rig = Rig::new();
        rig.press(id!(themes_open));
        assert!(rig.widget(id!(theme_controls)).visible());
        rig.press(id!(theme_paper));
        assert_eq!(rig.widget(id!(themes_open)).text(), "Theme   ·   Paper");
        rig.press(id!(system_tab));
        assert!(!rig.widget(id!(theme_controls)).visible() && rig.widget(id!(system_panel)).visible());

        rig.press(id!(fra_open));
        assert!(rig.widget(id!(fra_panel)).visible() && !rig.widget(id!(system_panel)).visible());
        rig.press(id!(fra_back));
        rig.press(id!(replay_open));
        assert!(rig.widget(id!(replay_panel)).visible() && !rig.widget(id!(fra_panel)).visible());
        rig.press(id!(replay_back));

        rig.press(id!(network_open));
        assert!(rig.widget(id!(network_panel)).visible() && rig.widget(id!(network_main)).visible());
        assert_eq!(rig.widget(id!(network_login)).text(), "Ethernet address unavailable");
        assert!(!rig.widget(id!(pair_section)).visible() && !rig.widget(id!(network_ssh_actions)).visible(), "a viewer only reads");
        rig.press(id!(network_back));
        assert!(rig.widget(id!(system_panel)).visible());

        rig.press(id!(screen_open));
        let fps = |rig: &Rig| { let switch = rig.widget(id!(fps_switch)); let switch = switch.borrow::<CheckBox>().unwrap(); (switch.state(&rig.cx), switch.disabled(&rig.cx)) };
        let before = fps(&rig);
        assert!(!before.1);
        rig.press(id!(fps_switch));
        assert_ne!(fps(&rig).0, before.0);
        rig.press(id!(fps_switch));
        assert_eq!(fps(&rig), before);
        rig.press(id!(screen_back));

        for (open, workspace, back) in [(id!(audio_open), id!(audio_workspace), id!(audio_back)), (id!(usb_device_open), id!(usb_gadget_workspace), id!(usb_back))] {
            rig.press(open);
            assert!(rig.widget(workspace).visible() && !rig.widget(id!(instrument_workspace)).visible(), "{workspace:?}");
            if workspace == id!(usb_gadget_workspace) {
                assert!(rig.widget(id!(usb_keys)).visible());
                rig.press(id!(usb_midi));
                assert!(rig.widget(id!(usb_music)).visible() && !rig.widget(id!(usb_keys)).visible());
                rig.press(id!(usb_oct_more));
                assert_eq!(rig.widget(id!(usb_oct)).text(), "4");
            }
            rig.press(back);
            rig.show();
            assert!(!rig.widget(workspace).visible() && rig.widget(id!(system_panel)).visible(), "{workspace:?}");
        }

        rig.press(id!(tab_logic));
        rig.press(id!(bus_open));
        assert!(rig.widget(id!(bus_panel)).visible() && !rig.widget(id!(logic_inputs)).visible());
        rig.press(id!(bus_back));
        rig.press(id!(tab_ch1));
        rig.press(id!(raw_open));
        assert!(rig.widget(id!(raw_workspace)).visible());
        assert_eq!(rig.widget(id!(raw_title)).text(), "CH1   RAW unavailable");
        rig.press(id!(raw_close));
        assert!(!rig.widget(id!(raw_workspace)).visible());

        cx_state(&mut rig.cx).set_focus(false);
        rig.press(id!(system_tab));
        cx_state(&mut rig.cx).set_fixture_menu(true);
        rig.show();
        assert!(rig.widget(id!(fixture_workspace)).visible() && !rig.widget(id!(instrument_workspace)).visible());
        rig.press(id!(fixture_ohms));
        rig.press(id!(fixture_ref10k));
        assert_eq!(cx_state(&mut rig.cx).fixture.reference_ohms, 10_000);
        rig.press(id!(fixture_back));
        assert!(rig.widget(id!(instrument_workspace)).visible());
        assert_eq!(rig.errors(), Vec::<String>::new());
    }

    #[test]
    fn defaults_take_nothing_but_an_answer() {
        let mut rig = Rig::new();
        cx_state(&mut rig.cx).request_default_setup();
        rig.show();
        assert!(rig.widget(id!(reset_confirm)).visible() && !rig.widget(id!(settings_body_row)).visible());
        rig.press(id!(trigger_tab));
        assert!(!cx_state(&mut rig.cx).trigger_menu);
        rig.press(id!(reset_cancel));
        assert!(!cx_state(&mut rig.cx).confirm_default && rig.widget(id!(settings_body_row)).visible());
    }

    #[test]
    fn an_idle_frame_evaluates_and_allocates_nothing() {
        let mut rig = Rig::new();
        rig.press(id!(trigger_tab));
        // A witness for each state, reading what every page reads of it.
        let witness = rig.cx.with_vm(|vm| {
            let test = vm.new_module(id_lut!(dso_test));
            vm.add_method(test, id_lut!(count), script_args!(), |_, _| { EVALUATIONS.set(EVALUATIONS.get() + 1); NIL });
            let view = script_eval!(vm, {
                use mod.widgets.*
                let state = mod.dso.state
                let count = mod.dso_test.count
                View{
                    a := Label{bind +: {text: || {count() state.panel.page + state.panel.channel}}}
                    b := Label{bind +: {text: || {count() state.view.mode + state.view.width + state.view.pane}}}
                    c := Label{bind +: {text: || {count() state.readout.time_div + state.readout.link + state.readout.run}}}
                    d := Label{bind +: {text: || {count() state.trigger.page + state.trigger.status + state.trigger.level}}}
                }
            });
            WidgetRef::script_from_value(vm, view)
        });
        rig.app.borrow().ui.borrow_mut::<View>().unwrap().children.push((id!(witness), witness));
        rig.cx.widget_tree_mark_dirty(rig.app.borrow().ui.widget_uid());
        let mut frame = test_frame(&mut rig.cx);
        let root = rig.app.borrow().panel.clone();
        let idle = |rig: &mut Rig| {
            // As if the readout interval had passed.
            rig.app.borrow_mut().last_labels = None;
            rig.app.borrow_mut().tick(&mut rig.cx, false);
            end_turn(&mut rig.cx);
        };
        for _ in 0..4 { rig.show(); frame(&mut rig.cx, &root); idle(&mut rig); }
        assert!(EVALUATIONS.get() >= 4, "the witnesses ran");
        let evaluations = EVALUATIONS.get();
        for _ in 0..50 { idle(&mut rig); }
        assert_eq!(EVALUATIONS.get() - evaluations, 0);

        // Reading and publishing every state costs no more than the pump alone.
        let allocated = |run: &mut dyn FnMut()| { let before = ALLOCATIONS.get(); for _ in 0..50 { run(); } ALLOCATIONS.get() - before };
        let logic = capture::LogicSnapshot::default();
        let app = rig.app.clone();
        let publish = |cx: &mut Cx| {
            let mut app = app.borrow_mut();
            let now = app.panel_state(cx_state(cx), None, false, None); cx.publish_state(now);
            let now = app.view_state(cx_state(cx)); cx.publish_state(now);
            let now = app.readout_state(cx_state(cx)); cx.publish_state(now);
            let now = app.trigger_state(cx_state(cx)); cx.publish_state(now);
            let now = app.generator_state(cx_state(cx)); cx.publish_state(now);
            let now = app.timing_state(cx_state(cx)); cx.publish_state(now);
            let now = app.logic_state(&logic); cx.publish_state(now);
            drop(app);
            end_turn(cx);
        };
        for _ in 0..2 { publish(&mut rig.cx); }
        let pump = allocated(&mut || end_turn(&mut rig.cx));
        assert_eq!(allocated(&mut || publish(&mut rig.cx)), pump);
        // Nor does the whole frame, with settings open or closed.
        for _ in 0..2 { idle(&mut rig); }
        assert_eq!(allocated(&mut || idle(&mut rig)), pump, "with settings open");
        cx_state(&mut rig.cx).set_focus(true);
        rig.app.borrow_mut().settings_motion.started = None;
        for _ in 0..2 { rig.show(); }
        for _ in 0..2 { idle(&mut rig); }
        assert_eq!(allocated(&mut || idle(&mut rig)), pump, "with settings closed");
        cx_state(&mut rig.cx).set_focus(false);
        rig.show();
        rig.press(id!(path_open));
        assert!(EVALUATIONS.get() > evaluations, "and one that changes something does");
    }

    #[test]
    fn instrument_commands_start_from_the_readback() {
        use ScopeCmd as C;
        let logic = capture::LogicSnapshot { enabled: Some(true), lines: 0b10, thresholds: Some([1.4, -15.]), ..Default::default() };
        for (cmd, expected) in [
            (C::Input(2, true), Some(Control::ChannelEnabled(Channel::Ch2, true))), (C::Input(1, true), None), (C::Input(5, true), None),
            (C::Logic(true), None), (C::Logic(false), Some(Control::LogicEnabled(false))),
            (C::LogicLine(0), Some(Control::LogicLine(0, true))), (C::LogicLine(1), Some(Control::LogicLine(1, false))), (C::LogicLine(16), None),
            (C::LogicThreshold(1, true), Some(Control::LogicThreshold(1, 1.5))), (C::LogicThreshold(2, false), Some(Control::LogicThreshold(2, -15.))),
            (C::Coupling("Ground".into()), Some(Control::ChannelCoupling(Channel::Ch3, Coupling::Ground))),
            (C::Bandwidth("20M".into()), Some(Control::Bandwidth(Channel::Ch3, input_options::Bandwidth::Megahertz(20)))),
            (C::ZeroOffset, Some(Control::ChannelOffset(Channel::Ch3, 0.))), (C::Run(false), Some(Control::Running(false))),
        ] { assert_eq!(scope_control(&cmd, Channel::Ch3, Some([true, false, true, false]), Some(&logic)), expected, "{cmd:?}"); }
        for cmd in [C::Input(1, true), C::Logic(true), C::LogicLine(1), C::LogicThreshold(1, true)] {
            assert_eq!(scope_control(&cmd, Channel::Ch1, None, None), None, "{cmd:?} before a readback");
        }
    }
}
