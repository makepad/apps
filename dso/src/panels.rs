//! The stock layout has slots for overlays whose order matters. Settings pages
//! share a vertical stack. Their roots are hidden until selected.
#![forbid(unsafe_code)]
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Panel {
    parent: &'static [LiveId],
    slot: Option<LiveId>,
    name: LiveId,
    file: &'static str,
    source: &'static str,
}

macro_rules! panel {
    ($name:ident, $parent:expr, $slot:expr, $file:literal, $suffix:literal) => {
        Panel { parent: $parent, slot: $slot, name: id!($name), file: concat!("src/", $file),
            source: concat!(include_str!($file), $suffix) }
    };
    ($name:ident, $parent:expr, $slot:expr, $file:literal) => {
        panel!($name, $parent, $slot, $file, "")
    };
    ($name:ident, $parent:ident) => {
        Panel { parent: ids!($parent), slot: None, name: id!($name),
            file: concat!("src/panels/", stringify!($name), ".splash"),
            source: include_str!(concat!("panels/", stringify!($name), ".splash")) }
    };
}

const COLUMNS: Panel = panel!(settings_columns, drawer_settings);
const SHELL: &[Panel] = &[
    panel!(settings_modal, ids!(instrument_workspace), Some(id!(settings_mount)), "panels/settings_shell.splash"),
    panel!(settings_tabs, ids!(settings_contents), Some(id!(tabs_mount)), "panels/settings_tabs.splash"),
    panel!(settings_views, ids!(settings_page_content), Some(id!(views_mount)), "panels/settings_views.splash"),
    panel!(settings_quickbar, ids!(settings_views), Some(id!(quickbar_mount)), "panels/settings_quickbar.splash"),
    COLUMNS,
    panel!(channel_input_page, ids!(settings_columns), Some(id!(input_mount)), "panels/channel_input_page.splash"),
    panel!(gallery_traces, gallery),
    panel!(gallery_spectra, gallery),
    panel!(gallery_meters, gallery),
];
const LOGIC: Panel = panel!(logic_pane, ids!(signal_panes), Some(id!(logic_mount)), "panels/logic_pane.splash");
pub(super) const METER: Panel = panel!(meter_panel, ids!(instrument_workspace), Some(id!(meter_mount)), "panels/meter_panel.splash");
const RAW: Panel = panel!(raw_workspace, ids!(instrument_workspace), Some(id!(raw_mount)), "panels/raw_workspace.splash");
const FIXTURE: Panel = panel!(fixture_workspace, &[], Some(id!(fixture_mount)), "panels/fixture_workspace.splash");
const USB: Panel = panel!(usb_gadget_workspace, ids!(scope_scene), Some(id!(usb_mount)), "usb_gadget.splash",
    "\nmod.dso.panels.usb_gadget_workspace = mod.widgets.UsbGadgetWorkspace{visible: false}");
const AUDIO: Panel = panel!(audio_workspace, &[], Some(id!(audio_mount)), "audio.splash",
    "\nmod.dso.panels.audio_workspace = mod.widgets.AudioWorkspace{visible: false}");
const TOOLS: Panel = panel!(view_tools, drawer_settings);
const TIMING: Panel = panel!(timing_panel, drawer_settings);
const STATS: Panel = panel!(statistics_panel, drawer_settings);
const DIGITAL: Panel = panel!(logic_settings, settings_page_content);
const BUS: Panel = panel!(bus_panel, logic_settings);
const SYSTEM: Panel = panel!(system_panel, settings_page_content);
const THEME: Panel = panel!(theme_controls, ids!(system_appearance), Some(id!(theme_mount)), "panels/theme_controls.splash");
const USB_SETTINGS: Panel = panel!(usb_settings, settings_page_content);
const HISTORY: Panel = panel!(history_settings, system_panel);
const WIFI: Panel = panel!(wifi_panel, system_panel);
const TRIGGER: Panel = panel!(trigger_panel, settings_page_content);
const GENERATOR: Panel = panel!(generator_panel, settings_page_content);
const FRA: Panel = panel!(fra_panel, settings_page_content);
const NETWORK: Panel = panel!(network_panel, settings_page_content);
const PAIR: Panel = panel!(pair_stage, controls_drawer);
const REPLAY: Panel = panel!(replay_panel, settings_page_content);
const WORKSPACES: [Panel; 6] = [LOGIC, METER, RAW, FIXTURE, USB, AUDIO];
const PAGES: [Panel; 16] = [TOOLS, TIMING, STATS, DIGITAL, BUS, SYSTEM, THEME, HISTORY, WIFI, USB_SETTINGS,
    TRIGGER, GENERATOR, FRA, NETWORK, PAIR, REPLAY];

/// Evaluates one of the DSO's own Splash files. `module` is the crate its `self:` resources use.
fn evaluate(vm: &mut ScriptVm, module: &str, file: &str, source: &str) {
    vm.capture_errors();
    vm.eval(ScriptMod::new(env!("CARGO_MANIFEST_DIR"), module, file, 0, 0, source, &[]));
    let errors = vm.take_errors();
    if cfg!(test) { assert!(errors.is_empty(), "{file}: {errors:#?}"); }
    for error in errors { error!("DSO {file}: {error}"); }
}

/// The parts the layout and every panel are made of. They belong to the app's `script_mod`, which
/// starts `mod.dso` afresh on a reload; the panels' own registrations follow at their next use.
pub(super) fn instrument_styles(vm: &mut ScriptVm) {
    evaluate(vm, "dso_panel", "src/instrument_styles.splash", include_str!("instrument_styles.splash"));
}

/// A row of the Wi-Fi list, which can grow long after its page was made.
pub(super) fn wifi_row(vm: &mut ScriptVm) -> WidgetRef {
    WIFI.register(vm);
    let panels = styles(vm);
    let row = vm.value(panels, id!(wifi_row));
    WidgetRef::script_from_value(vm, row)
}

fn styles(vm: &mut ScriptVm) -> ScriptObject {
    let dso = vm.module(id!(dso));
    if let Some(panels) = vm.value(dso, id!(panels)).as_object() { return panels; }
    evaluate(vm, "dso_panels", "src/instrument_panels.splash", include_str!("instrument_panels.splash"));
    vm.value(dso, id!(panels)).as_object().expect("DSO panel styles")
}

/// The shaders of the sci-fi themes, which the touch layout and the bench share.
pub(super) fn install_shaders(vm: &mut ScriptVm) {
    evaluate(vm, "dso_shaders", "src/scifi_shaders.splash", include_str!("scifi_shaders.splash"));
}

impl Panel {
    fn register(self, vm: &mut ScriptVm) -> ScriptValue {
        let panels = styles(vm);
        let value = vm.value(panels, self.name);
        if value.is_object() { return value; }
        // The gallery's rows use the tiles of the columns' file, also when a reload came between.
        if self.parent == ids!(gallery) { COLUMNS.register(vm); }
        if self.name == LOGIC.name { logic_plot::script_mod(vm); }
        if self.name == BUS.name { bus_timeline::script_mod(vm); }
        if self.name == AUDIO.name { audio_plot::script_mod(vm); }
        if self.name == USB.name { usb_gadget_widgets::script_mod(vm); usb_passthrough_widgets::script_mod(vm); usb_audio_plot::script_mod(vm); }
        if self.name == REPLAY.name { replay_plot::script_mod(vm); }
        if self.name == NETWORK.name || self.name == PAIR.name {
            let widgets = vm.module(id!(widgets));
            if !vm.value(widgets, id!(DsoQrView)).is_object() { qr_widget::script_mod(vm); }
        }
        // Packaged self: resources use the crate name from the module path.
        evaluate(vm, module_path!(), self.file, self.source);
        vm.value(panels, self.name)
    }
}

#[derive(Default, Clone, PartialEq, Debug)]
pub(super) enum PanelPrewarmStep {
    #[default]
    Styles,
    Evaluate(usize),
    Mount(usize),
    Theme(usize, Option<WidgetRef>),
    Bind,
    Shader(usize),
    Text(usize),
    Preview(usize),
    EvaluatePage(usize),
    MountPage(usize),
    ThemePage(usize, Option<WidgetRef>),
    PageShader(usize),
    PageInputText,
    FirstDraw(std::ops::Range<usize>),
    Glyphs { font: usize, chunk: usize },
    Workspace(usize),
    Done,
}

const IDLE_SLICE: Duration = Duration::from_millis(6);

/// The boot prewarm's steps up to its glyphs, the preview layer's shaders counted as one. They
/// fill the first half of the boot screen's app band (`boot_progress`); the first draw's shader
/// probes and glyph runs fill the second.
const BOOT_STEPS: u32 = (1 + 3 * SHELL.len() + 1 + SHADERS.len() + FONT_FACES.len() + 1
    + 3 * PAGES.len() + PAGE_SHADERS.len() + 1) as u32;

fn has_idle_slice(interval: f64, elapsed: Duration, prelink_ready: bool) -> bool {
    prelink_ready && interval > 0.0 && interval <= 0.018 && elapsed + IDLE_SLICE <= Duration::from_micros(16_600)
}

impl App {
    // User Splash can refer to any instrument widget, including those absent
    // from the active layout. Registration alone never attaches a workspace.
    pub(super) fn register_panels(vm: &mut ScriptVm) {
        for panel in SHELL.iter().chain(&WORKSPACES).chain(&PAGES) { panel.register(vm); }
    }

    fn attach_panel(&self, cx: &mut Cx, panel: Panel) -> Option<WidgetRef> {
        let host = if panel.parent.is_empty() { self.panel.clone() } else { self.panel.widget(cx, panel.parent) };
        let mut view = host.borrow_mut::<View>()?;
        let slot = if let Some(slot) = panel.slot {
            Some(view.children.iter().position(|(id, _)| *id == slot)?)
        } else {
            if view.children.iter().any(|(id, _)| *id == panel.name) { return None; }
            None
        };
        let widget = cx.with_vm(|vm| {
            let value = panel.register(vm);
            WidgetRef::script_from_value(vm, value)
        });
        if widget.is_empty() { error!("DSO missing panel: {:?}", panel.name); return None; }
        let child = (panel.name, widget.clone());
        if let Some(index) = slot { view.children[index] = child; } else { view.children.push(child); }
        cx.widget_tree_mark_dirty(view.widget_uid());
        Some(widget)
    }

    pub(super) fn mount(&mut self, cx: &mut Cx, panel: Panel) {
        // A request between the mount and theme frames takes over that page.
        let widget = match &mut self.panel_prewarm {
            PanelPrewarmStep::ThemePage(i, pending) if PAGES[*i].name == panel.name => pending.take(),
            _ => self.attach_panel(cx, panel),
        };
        let Some(widget) = widget else { return; };
        self.finish_mount(cx, panel, &widget);
        if panel.name == PAIR.name {
            let staged = cx.get_global::<Instrument>().network.staged;
            widget.set_visible(cx, staged);
            self.panel.widget(cx, ids!(settings_contents)).set_visible(cx, !staged);
        }
    }

    fn finish_mount(&mut self, cx: &mut Cx, panel: Panel, widget: &WidgetRef) {
        Self::apply_theme(cx, widget);
        if panel.name == LOGIC.name {
            self.has_logic_pane = true;
            self.logic_view_stamp = None;
        }
        if panel.name == USB.name {
            self.shown_usb = None;
            self.shown_panes = None;
        }
        if panel.name == BUS.name {
            // The settings sheet has its own way back and title.
            let (page, back) = (widget, widget.widget(cx, ids!(bus_back)));
            if let Some(header) = cx.widget_tree().parent_of(back.widget_uid()) {
                let header = cx.widget_tree().widget(header);
                header.set_visible(cx, false);
            }
            if let Some(mut page) = page.borrow_mut::<View>() { page.layout.spacing = 6.; }
        }
        if panel.name == SYSTEM.name {
            widget.widget(cx, ids!(data_log_tile)).set_visible(cx, cfg!(target_os = "macos"));
            widget.widget(cx, ids!(desktop_navigation_hint)).set_visible(cx, matches!(cx.os_type(), OsType::Macos | OsType::Windows | OsType::LinuxWindow(_) | OsType::Web(_)));
        }
        if self.has_settings_modal {
            // A page first visited after resize needs its responsive layout too.
            self.settings_motion.window_size = Vec2d::default();
        }
    }

    pub(super) fn mount_logic_pane(&mut self, cx: &mut Cx) {
        if !self.custom_layout && !self.has_logic_pane { self.mount(cx, LOGIC); }
    }

    pub(super) fn load_visible_panels(&mut self, cx: &mut Cx) {
        if self.panel.is_empty() { return; }
        let s = cx.get_global::<Instrument>();
        if let Some(ch) = s.requested_channel_tab.take() {
            self.channel_page = ChannelPage::Main;
            self.settings_channel = Some(ch);
            self.show_settings_tab(Page::Channel(ch));
        }
        if std::mem::take(&mut s.logic_tab_requested) {
            self.show_settings_tab(Page::Logic);
        }
        if s.generator_open || s.fra.open || s.fixture.open || s.replay.open || s.network.open {
            self.show_settings_tab(Page::System);
        }
        if self.custom_layout { return; }
        let (raw, fixture, usb, audio, meter) = (s.raw.source.is_some(), s.fixture.open,
            s.usb_gadget.open, s.audio.open, s.meter());
        if usb { self.mount(cx, USB); }
        if audio { self.mount(cx, AUDIO); return; }
        if fixture { self.mount(cx, FIXTURE); return; }
        if raw { self.mount(cx, RAW); }
        if meter { self.mount(cx, METER); }
        let s = cx.get_global::<Instrument>();
        if s.focus { return; }
        use PanelPrewarmStep::*;
        while matches!(self.panel_prewarm, Styles | Evaluate(_) | Mount(_) | Theme(..) | Bind) {
            self.prewarm_step(cx);
        }
        let s = cx.get_global::<Instrument>();
        if s.confirm_default { return; }
        if s.trigger_menu { self.mount(cx, TRIGGER); }
        else if self.settings_logic {
            self.mount_logic_pane(cx);
            self.mount(cx, DIGITAL);
            if self.settings_bus { self.mount(cx, BUS); }
        } else if s.network.open {
            let staged = s.network.staged;
            self.mount(cx, NETWORK);
            if staged { self.mount(cx, PAIR); }
        } else if s.generator_open { self.mount(cx, GENERATOR); }
        else if s.fra.open { self.mount(cx, FRA); }
        else if s.replay.open { self.mount(cx, REPLAY); }
        else if self.settings_system {
            self.mount(cx, SYSTEM);
            self.mount(cx, THEME);
            if self.appearance_page == display_appearance::Page::History { self.mount(cx, HISTORY); }
            if self.appearance_page == display_appearance::Page::Wifi { self.mount(cx, WIFI); }
        } else if self.settings_usb {
            self.mount(cx, USB_SETTINGS);
        } else if !self.settings_views {
            match self.channel_page {
                ChannelPage::Main => (),
                ChannelPage::Tools => self.mount(cx, TOOLS),
                ChannelPage::Measurements => self.mount(cx, TIMING),
                ChannelPage::Statistics => self.mount(cx, STATS),
            }
        }
    }

    // Startup hands its entire shader queue to the HAL before the first draw.
    // Reuse the normal mount sequence, including anything a startup script opened.
    pub(super) fn prewarm_boot_settings(&mut self, cx: &mut Cx) {
        use PanelPrewarmStep::*;
        if self.custom_layout || self.panel.is_empty() || matches!(self.panel_prewarm, FirstDraw(_) | Workspace(_) | Done) { return; }
        let start = Instant::now();
        let first = cx.draw_shaders.shaders.len();
        makepad_platform::boot_progress::reset();
        let mut done = 0;
        while !matches!(self.panel_prewarm, Glyphs { .. } | Done) {
            self.prewarm_step(cx);
            // the last step is reported once the loop is over
            done += 1;
            makepad_platform::boot_progress::report(done.min(BOOT_STEPS - 1), 2 * BOOT_STEPS);
        }
        makepad_platform::boot_progress::report(BOOT_STEPS, 2 * BOOT_STEPS);
        let shaders = first..cx.draw_shaders.shaders.len();
        let pages = PAGES.iter().filter(|p| !self.panel.widget(cx, &[p.name]).is_empty()).count();
        eprintln!("DSO boot prewarm pages={pages}/{} shaders={} elapsed_ms={}", PAGES.len(), shaders.len(), start.elapsed().as_millis());
        self.panel_prewarm = FirstDraw(shaders);
    }

    pub(super) fn finish_boot_prewarm(&mut self, cx: &mut Cx, event: &DrawEvent) {
        use PanelPrewarmStep::*;
        let FirstDraw(shaders) = &self.panel_prewarm else { return; };
        let probes = (shaders.len() + FONT_FACES.len()) as u32;
        let mut done = probes;
        // Probing after Startup submission includes hidden pipelines in the
        // HAL's first-frame resource gate. It pumps events while they finish.
        for index in shaders.clone() {
            cx.draw_shader_ready(makepad_platform::DrawShaderId { index }, false);
            done += 1;
            makepad_platform::boot_progress::report(done, 2 * probes);
        }
        self.panel_prewarm = Workspace(0);

        // Prepare the actual on-screen glyph format at the window's density.
        // A background SDF request doesn't warm small coverage text. A text-only
        // pass feeds the same first-frame gate without drawing a hidden page.
        let dpi = cx.get_dpi_factor_of(&self.panel.area());
        let pass = DrawPass::new(cx);
        let mut draw = CxDraw::new(cx, event);
        let mut cx = Cx2d::new(&mut draw);
        cx.begin_pass(&pass, Some(dpi));
        let alphabet = GLYPH_CHUNKS.concat();
        for path in FONT_FACES {
            let widget = self.panel.widget(&cx, path);
            if let Some(button) = widget.borrow::<Button>() {
                button.draw_text.prepare_single_line_run(&mut cx, &alphabet);
            } else if let Some(mut label) = widget.borrow_mut::<Label>() {
                let text = &mut label.draw_text;
                text.prepare_single_line_run(&mut cx, &alphabet);
                let size = text.text_style.font_size;
                // Plot grid, FPS badge and channel readout use the code face.
                for pts in [9., 10., 11.] {
                    text.text_style.font_size = pts;
                    text.prepare_single_line_run(&mut cx, "0123456789.+-/% CHFPSkMGHzmµnVsdiv×");
                }
                text.text_style.font_size = size;
            };
            done += 1;
            makepad_platform::boot_progress::report(done, 2 * probes);
        }
        // Readout digits are large and sized by their pane: warm them as the plot laid them out.
        if let Some(mut plot) = self.panel.widget(&cx, ids!(plot)).borrow_mut::<plot::DsoPlot>() {
            plot.prewarm_readouts(&mut cx);
        }
        cx.end_pass(&pass);
    }

    pub(super) fn prewarm_settings(&mut self, cx: &mut Cx, frame: u64, time: f64, tick_start: Instant) {
        use PanelPrewarmStep::*;
        if matches!(self.panel_prewarm, Done | FirstDraw(_)) || self.custom_layout { return; }
        let Some(last) = self.last_panel_frame.replace(time) else { return; };
        if frame < 10 || !has_idle_slice(time - last, tick_start.elapsed(), makepad_platform::runtime_early_prelink_ready()) { return; }
        let state = cx.get_global::<Instrument>();
        if !state.focus || state.raw.source.is_some() || state.screen_slide.is_some()
            || self.settings_motion.caches_controls() || self.settings_motion.started.is_some()
            || self.settings_swipe.is_some() || self.panel_touching || cx.fingers.any_areas_captured() { return; }
        self.prewarm_step(cx);
    }

    fn prewarm_step(&mut self, cx: &mut Cx) {
        use PanelPrewarmStep::*;
        self.panel_prewarm = match std::mem::take(&mut self.panel_prewarm) {
            Styles => { cx.with_vm(styles); Evaluate(0) }
            Evaluate(i) => { cx.with_vm(|vm| SHELL[i].register(vm)); Mount(i) }
            Mount(i) => Theme(i, self.attach_panel(cx, SHELL[i])),
            Theme(i, widget) => {
                if let Some(widget) = widget { Self::apply_theme(cx, &widget); }
                if i + 1 == SHELL.len() { Bind } else { Evaluate(i + 1) }
            }
            Bind => {
                self.bind_panels(cx);
                if let Some(mut plot) = self.panel.widget(cx, ids!(plot)).borrow_mut::<plot::DsoPlot>() { plot.prewarm_theme(cx); }
                Shader(0)
            }
            step @ (Shader(i) | PageShader(i)) => {
                let pages = matches!(step, PageShader(_));
                let path = if pages { PAGE_SHADERS[i] } else { SHADERS[i] };
                Self::compile_shaders(cx, &self.panel.widget(cx, path), path == ids!(plot_trace_width));
                if pages {
                    if i+1 == PAGE_SHADERS.len() { PageInputText } else { PageShader(i+1) }
                } else if i+1 == SHADERS.len() { Text(0) } else { Shader(i+1) }
            }
            Text(i) => {
                let widget = self.panel.widget(cx, FONT_FACES[i]);
                if let Some(mut label) = widget.borrow_mut::<Label>() {
                    label.draw_text.draw_vars.ensure_compiled(cx);
                } else if let Some(mut button) = widget.borrow_mut::<Button>() {
                    button.draw_text.draw_vars.ensure_compiled(cx);
                }
                if i+1 == FONT_FACES.len() { Preview(0) } else { Text(i+1) }
            }
            Preview(i) => {
                if self.preview_layer.borrow_mut::<plot::DsoPreviewLayer>().is_some_and(|mut layer| layer.prewarm_shader(cx, i)) {
                    Preview(i+1)
                } else { EvaluatePage(0) }
            }
            // Finish the hidden pages before the longer glyph sweep. Registration
            // and attachment both reuse work done by an earlier manual visit.
            EvaluatePage(i) => { cx.with_vm(|vm| PAGES[i].register(vm)); MountPage(i) }
            MountPage(i) => ThemePage(i, self.attach_panel(cx, PAGES[i])),
            ThemePage(i, widget) => {
                if let Some(widget) = widget { self.finish_mount(cx, PAGES[i], &widget); }
                if i+1 == PAGES.len() { PageShader(0) } else { EvaluatePage(i+1) }
            }
            PageInputText => {
                if let Some(mut input) = self.panel.widget(cx, ids!(bus_query)).borrow_mut::<TextInput>() {
                    input.draw_text.draw_vars.ensure_compiled(cx);
                }
                Glyphs { font: 0, chunk: 0 }
            }
            Glyphs { font, chunk } => {
                self.prewarm_font(cx, font, chunk);
                if chunk + 1 < GLYPH_CHUNKS.len() { Glyphs { font, chunk: chunk + 1 } }
                else if font + 1 < FONT_SIZES.len() * FONT_FACES.len() { Glyphs { font: font + 1, chunk: 0 } }
                else { Done }
            }
            Workspace(i) => {
                self.prewarm_workspace(cx, WORKSPACES[i]);
                if i+1 == WORKSPACES.len() { Done } else { Workspace(i+1) }
            }
            step @ (FirstDraw(_) | Done) => step,
        };
    }

    /// Compiles what a widget of the shell or a page draws its ground with.
    fn compile_shaders(cx: &mut Cx, widget: &WidgetRef, slider: bool) {
        if let Some(mut view) = widget.borrow_mut::<View>() {
            view.draw_bg.draw_vars.ensure_compiled(cx);
            // The sheet's unnamed dividers use the plain SolidView shader.
            for (_, child) in &view.children {
                if let Some(mut child) = child.borrow_mut::<View>() {
                    if child.show_bg { child.draw_bg.draw_vars.ensure_compiled(cx); }
                }
            }
        } else if let Some(mut button) = widget.borrow_mut::<Button>() {
            button.draw_bg.draw_vars.ensure_compiled(cx);
            // The disabled animator also addresses the stock trailing icon.
            button.draw_icon.draw_vars.ensure_compiled(cx);
            button.draw_icon_end.draw_vars.ensure_compiled(cx);
        } else if let Some(mut input) = widget.borrow_mut::<TextInput>() {
            input.draw_bg.draw_vars.ensure_compiled(cx);
        } else if let Some(mut image) = widget.borrow_mut::<Image>() {
            image.draw_bg.draw_vars.ensure_compiled(cx);
        } else {
            // Toggle and slider keep their draw fields private. Compile
            // the very same shader object into the VM shader cache.
            let source = widget.script_source();
            cx.with_vm(|vm| {
                let value = vm.value(source, id!(draw_bg));
                if slider {
                    let mut slider = slider::DrawSlider::script_from_value(vm, value);
                    slider.draw_vars.shader_id_in(vm);
                } else {
                    let mut draw = DrawQuad::script_from_value(vm, value);
                    draw.draw_vars.shader_id_in(vm);
                }
            });
        }
    }

    /// Draws a workspace that is not open once into a pass nobody shows, so that opening it finds
    /// its source evaluated and its shaders made. It never joins the panel: it starts no service.
    fn prewarm_workspace(&mut self, cx: &mut Cx, workspace: Panel) {
        if !self.panel.widget(cx, &[workspace.name]).is_empty() { return; }
        let widget = cx.with_vm(|vm| {
            let value = workspace.register(vm);
            WidgetRef::script_from_value(vm, value)
        });
        Self::apply_theme(cx, &widget);
        widget.set_visible(cx, true);
        let (pass, mut list, event) = (DrawPass::new(cx), DrawList2d::new(cx), DrawEvent::default());
        let size = dvec2(1024., 600.);
        pass.set_size(cx, size);
        let mut draw = CxDraw::new(cx, &event);
        let mut cx = Cx2d::new(&mut draw);
        cx.begin_pass(&pass, Some(1.));
        list.begin_always(&mut cx);
        cx.begin_root_turtle(size, Layout::flow_overlay());
        widget.draw_walk_all(&mut cx, &mut Scope::empty(), Walk::fill());
        cx.end_pass_sized_turtle();
        list.end(&mut cx);
        cx.end_pass(&pass);
    }

    /// The bench's closed cards and quiet keys, in an app that made its pages at boot.
    pub(super) fn prewarm_bench(&mut self, cx: &mut Cx) {
        if !matches!(self.panel_prewarm, PanelPrewarmStep::FirstDraw(_) | PanelPrewarmStep::Workspace(_) | PanelPrewarmStep::Done) { return; }
        for path in BENCH_SHADERS { Self::compile_shaders(cx, &self.bench.over.widget(cx, path), false); }
    }

    fn prewarm_font(&self, cx: &mut Cx, index: usize, chunk: usize) {
        use makepad_widgets::makepad_draw::text::{fonts::Fonts, layouter::{BorrowedLayoutParams, Style}};
        use std::{cell::RefCell, rc::Rc};
        let widget = self.panel.widget(cx, FONT_FACES[index / FONT_SIZES.len()]);
        let label = widget.borrow::<Label>();
        let button = widget.borrow::<Button>();
        let draw = if let Some(label) = label.as_ref() { &label.draw_text }
            else if let Some(button) = button.as_ref() { &button.draw_text } else { return; };
        let dpi = cx.get_dpi_factor_of(&self.panel.area()) as f32;
        if chunk == 0 { draw.text_style.ensure_fonts_loaded(cx); }
        let Some(fonts) = cx.get_global_ref::<Rc<RefCell<Fonts>>>() else { return; };
        let mut fonts = fonts.borrow_mut();
        let run = fonts.get_or_layout(BorrowedLayoutParams {
            text: GLYPH_CHUNKS[chunk],
            style: Style { font_family_id: draw.text_style.font_family_id(),
                font_size_in_pts: FONT_SIZES[index % FONT_SIZES.len()], color: None },
            options: Default::default(),
        });
        let mut rasterizer = fonts.rasterizer().borrow_mut();
        for glyph in run.rows.iter().flat_map(|row| row.glyphs.iter()) {
            let _ = rasterizer.get_or_queue_glyph_outline_sdf(&glyph.font, glyph.id, glyph.font_size_in_lpxs * dpi * draw.font_scale);
        }
    }
}

// One representative per shader prototype. Instances share compiled code.
const SHADERS: &[&[LiveId]] = &[
    ids!(settings_flat_backdrop), ids!(settings_contents), ids!(channel_tile1),
    ids!(tab_ch1), ids!(enable_ch1), ids!(settings_close), ids!(trigger_tab),
    ids!(tile_trace), ids!(mode_trace), ids!(pick_trace), ids!(timing_open), ids!(zero_delay), ids!(coupling_dc),
    ids!(settings_columns), ids!(views_card), ids!(settings_stage), ids!(view_rows), ids!(quick_run), ids!(pane_ch1),
];
// BusTimeline, ReplayPlot and the QR view share the preview's DrawColor
// and DrawText. These page controls add their own shader prototypes.
const PAGE_SHADERS: &[&[LiveId]] = &[
    ids!(theme_graphite), ids!(theme_enterprise), ids!(plot_trace_width), ids!(gen_wave_sine), ids!(pair_request),
    ids!(pair_countdown), ids!(pair_allow), ids!(bus_query), ids!(bus_screen),
];
// What the bench shows only once a card opens.
const BENCH_SHADERS: &[&[LiveId]] = &[
    ids!(dk_lens), ids!(dk_lens.dk_close), ids!(dk_size), ids!(dk_gate), ids!(dk_errors), ids!(dk_display.dk_next), ids!(dk_screen),
];
const FONT_FACES: &[&[LiveId]] = &[ids!(timing_open), ids!(tab_ch1), ids!(time_div)];
const FONT_SIZES: &[f32] = &[10., 11., 12., 13., 14., 15., 16., 18., 22.];
const GLYPH_CHUNKS: &[&str] = &[
    "ABCDEFGHIJKLM", "NOPQRSTUVWXYZ", "abcdefghijklm", "nopqrstuvwxyz",
    "0123456789 !\"", "#$%&'()*+,-.", "/:;<=>?@[\\]^", "_`{|}~−↑↓←→–", "›‹·•µΩ×—…±°σ²",
];

#[test]
fn idle_prewarm_needs_prelink_and_six_free_milliseconds() {
    let tick = Duration::from_micros(10_600);
    assert!(!has_idle_slice(0.016, tick, false));
    assert!(has_idle_slice(0.016, tick, true));
    assert!(!has_idle_slice(0.016, tick + Duration::from_micros(1), true));
    assert!(!has_idle_slice(0.0, tick, true));
    assert!(!has_idle_slice(0.020, tick, true));
}

#[test]
fn glyph_chunks_cover_printable_ascii_and_symbols_once() {
    for text in GLYPH_CHUNKS { assert!((12..=16).contains(&text.chars().count())); }
    let mut chars: Vec<_> = GLYPH_CHUNKS.concat().chars().collect();
    chars.sort_unstable();
    let mut expected: Vec<_> = (' '..='~').chain("−↑↓←→–›‹·•µΩ×—…±°σ²".chars()).collect();
    expected.sort_unstable();
    assert_eq!(chars, expected);
}

#[cfg(test)]
pub(super) fn source(name: &str) -> &'static str {
    PAGES.iter().find(|p| p.name == LiveId::from_str(name)).unwrap().source
}

#[cfg(test)]
fn install_test_layout(cx: &mut Cx, app: &mut App, source: &str) {
    cx.with_vm(|vm| {
        vm.capture_errors();
        vm.eval_transient(ScriptMod::new("", "dso-test", "layout.splash", 0, 0, source, &[]));
        assert_eq!(vm.take_errors().len(), 0);
    });
    app.swap_layout(cx);
}

#[cfg(test)]
pub(super) fn panel_app() -> (Cx, App) {
    let mut cx = Cx::new(Box::new(|_, _| {}));
    cx.init_cx_os();
    cx.set_global(Instrument::default());
    let mut app = cx.with_vm(|vm| {
        makepad_widgets::script_mod(vm);
        plot::script_mod(vm);
        splash_api::install(vm);
        instrument_styles(vm);
        let mut app = App::script_new(vm);
        let root = script_eval!(vm, {
            use mod.widgets.*
            View{instrument_host := View{}}
        });
        app.ui = WidgetRef::script_from_value(vm, root);
        app
    });
    install_test_layout(&mut cx, &mut app, PANEL);
    (cx, app)
}

#[cfg(test)]
pub(super) fn test_frame(cx: &mut Cx) -> impl FnMut(&mut Cx, &WidgetRef) { test_frame_sized(cx, dvec2(1024., 600.)) }

#[cfg(test)]
pub(super) fn test_frame_sized(cx: &mut Cx, size: Vec2d) -> impl FnMut(&mut Cx, &WidgetRef) {
    let pass = DrawPass::new(cx);
    let mut list = DrawList2d::new(cx);
    pass.set_size(cx, size);
    move |cx: &mut Cx, root: &WidgetRef| {
        let event = std::mem::take(&mut cx.new_draw_event);
        let mut draw = CxDraw::new(cx, &event);
        let mut cx = Cx2d::new(&mut draw);
        cx.begin_pass(&pass, Some(1.));
        list.begin_always(&mut cx);
        cx.begin_root_turtle(size, Layout::flow_overlay());
        root.draw_walk_all(&mut cx, &mut Scope::empty(), Walk::fill());
        cx.end_pass_sized_turtle();
        list.end(&mut cx);
        cx.end_pass(&pass);
    }
}

#[test]
fn settings_icons_load_and_follow_the_label_on_every_accent() {
    let (mut cx, mut app) = panel_app();
    app.tick(&mut cx, true);
    app.prewarm_boot_settings(&mut cx);
    let mut keys = Vec::new();
    fn collect(widget: &WidgetRef, keys: &mut Vec<WidgetRef>) {
        if widget.borrow::<Button>().is_some_and(|b| b.draw_icon.svg.is_some()) {
            keys.push(widget.clone());
        }
        widget.children(&mut |_, child| collect(&child, keys));
    }
    collect(&app.panel.widget(&cx, ids!(settings_modal)), &mut keys);
    for (id, _) in trigger_panel::FAMILIES {
        let family = app.panel.widget(&cx, &[id]);
        assert!(keys.iter().any(|key| key.widget_uid() == family.widget_uid()), "{id}");
    }
    for widget in keys {
        let mut key = widget.borrow_mut::<Button>().unwrap();
        let size = key.draw_icon.measure(&mut cx, Walk::fit()).unwrap();
        assert!(size.x > 0. && size.y > 0., "{}", key.text());
    }
    let key = app.panel.widget(&cx, ids!(usb_as_piano));
    for theme in display_appearance::Theme::ALL {
        inst(&mut cx).theme = theme;
        App::apply_theme(&mut cx, &key);
        for on in [true, false] {
            app.panel.ui(&mut cx).active(id!(usb_as_piano), on);
            let button = key.borrow::<Button>().unwrap();
            for vars in [&button.draw_icon.draw_vars, &button.draw_text.draw_vars] {
                for (field, expected) in [(id!(active), on), (id!(light_ink), theme.light_ink())] {
                    let mut value = [-1.];
                    vars.get_instance(&mut cx, field, &mut value);
                    assert_eq!(value, [f32::from(expected)], "{theme:?} {field}");
                }
            }
        }
    }
}

#[test]
fn first_settings_open_and_page_draws_use_boot_shaders() {
    let (mut cx, mut app) = panel_app();
    let mut frame = test_frame(&mut cx);
    app.tick(&mut cx, true);
    app.prewarm_boot_settings(&mut cx);
    frame(&mut cx, &app.panel);
    app.finish_boot_prewarm(&mut cx, &DrawEvent::default());
    let shaders = cx.draw_shaders.shaders.len();

    cx.get_global::<Instrument>().set_focus(false);
    app.tick(&mut cx, true);
    frame(&mut cx, &app.panel);
    assert_eq!(cx.draw_shaders.shaders.len(), shaders, "Views");
    app.select_settings_page(&mut cx, Page::Channel(Channel::Ch1));
    app.tick(&mut cx, true);
    frame(&mut cx, &app.panel);
    assert_eq!(cx.draw_shaders.shaders.len(), shaders, "Channel");
    app.open_channel_page(&mut cx, ChannelPage::Measurements);
    app.tick(&mut cx, true);
    assert!(app.panel.widget(&cx, ids!(timing_panel)).visible());
    frame(&mut cx, &app.panel);
    assert_eq!(cx.draw_shaders.shaders.len(), shaders, "Measurements");
    app.show_settings_tab(Page::System);
    app.tick(&mut cx, true);
    assert!(app.panel.widget(&cx, ids!(system_panel)).visible());
    frame(&mut cx, &app.panel);
    assert_eq!(cx.draw_shaders.shaders.len(), shaders, "System");

    // Exercise every page's draw code without starting its instrument service.
    for panel in PAGES {
        let page = app.panel.widget(&cx, &[panel.name]);
        page.set_visible(&mut cx, true);
        frame(&mut cx, &page);
        assert_eq!(cx.draw_shaders.shaders.len(), shaders, "{:?}", panel.name);
    }
}

#[cfg(test)]
fn absent(cx: &Cx, app: &App, panel: Panel) {
    // The slot of a page that lies in another page comes with that page.
    let host = panel.parent.is_empty() || !app.panel.widget(cx, panel.parent).is_empty();
    if let Some(slot) = panel.slot.filter(|_| host) { assert!(!app.panel.widget(cx, &[slot]).is_empty()); }
    assert!(app.panel.widget(cx, &[panel.name]).is_empty(), "{:?}", panel.name);
}

#[cfg(test)]
fn assert_hidden_settings(cx: &mut Cx, app: &App) -> [WidgetUid; PAGES.len()] {
    assert!(app.has_settings_modal && app.has_channel_tabs && !app.has_logic_pane);
    assert_eq!(app.preview_tiles.len(), PREVIEWS.len());
    assert!(!app.panel.widget(cx, ids!(settings_modal)).visible());
    for panel in WORKSPACES { absent(cx, app, panel); }
    let state = cx.get_global::<Instrument>();
    assert!(state.focus && !state.network.open && !state.network.staged && !state.replay.open
        && !state.generator_open && !state.fra.open && !state.trigger_menu && !state.bus_log_watch
        && !state.audio.open && !state.usb_gadget.open && !state.fixture.open);
    PAGES.map(|panel| {
        let page = app.panel.widget(cx, &[panel.name]);
        assert!(!page.is_empty() && !page.visible(), "{:?}", panel.name);
        page.widget_uid()
    })
}

#[cfg(test)]
fn assert_page_shader(widget: WidgetRef) {
    assert!(widget.borrow::<Button>().is_some_and(|b| b.draw_bg.draw_vars.draw_shader_id.is_some())
        || widget.borrow::<View>().is_some_and(|v| v.draw_bg.draw_vars.draw_shader_id.is_some())
        || widget.borrow::<TextInput>().is_some_and(|t| t.draw_bg.draw_vars.draw_shader_id.is_some())
        || widget.borrow::<Image>().is_some_and(|i| i.draw_bg.draw_vars.draw_shader_id.is_some())
        // A slider keeps its shader private; the first draw of its page needs no new one.
        || widget.borrow::<slider::Slider>().is_some());
}

#[test]
fn boot_prewarm_finishes_before_presentation_and_reuses_all_hidden_pages() {
    use PanelPrewarmStep::*;
    let _ = makepad_platform::shader_error::take();
    let (mut cx, mut app) = panel_app();
    let plot = app.panel.widget(&cx, ids!(plot));
    app.prewarm_boot_settings(&mut cx);
    assert!(matches!(&app.panel_prewarm, FirstDraw(ids) if !ids.is_empty()));
    let pages = assert_hidden_settings(&mut cx, &app);
    for path in PAGE_SHADERS { assert_page_shader(app.panel.widget(&cx, path)); }
    for code in [ids!(web_url_qr), ids!(web_link_qr), ids!(pair_qr_view)] {
        assert!(app.panel.widget(&cx, code).borrow::<qr_widget::DsoQrView>().is_some(), "{code:?}");
    }
    assert!(app.panel.widget(&cx, ids!(bus_query)).borrow::<TextInput>().unwrap().draw_text.draw_vars.draw_shader_id.is_some());
    assert_eq!(makepad_platform::shader_error::take(), None);
    app.finish_boot_prewarm(&mut cx, &DrawEvent::default());
    assert_eq!(app.panel_prewarm, Workspace(0));
    app.prewarm_boot_settings(&mut cx);
    app.finish_boot_prewarm(&mut cx, &DrawEvent::default());
    for frame in 1..=16 { app.prewarm_settings(&mut cx, frame, frame as f64 / 83., Instant::now()); }
    assert_eq!(app.panel_prewarm, Done, "the closed workspaces follow in idle frames");
    let shaders = cx.draw_shaders.shaders.len();
    app.prewarm_settings(&mut cx, 17, 17. / 83., Instant::now());
    assert_eq!(cx.draw_shaders.shaders.len(), shaders);
    assert_eq!(assert_hidden_settings(&mut cx, &app), pages);
    assert_eq!(plot.widget_uid(), app.panel.widget(&cx, ids!(plot)).widget_uid());
    cx.get_global::<Instrument>().set_focus(false);
    app.show_settings_tab(Page::Channel(Channel::Ch1));
    for page in [ChannelPage::Main, ChannelPage::Measurements, ChannelPage::Statistics, ChannelPage::Tools] {
        app.channel_page = page;
        app.load_visible_panels(&mut cx);
    }
    for page in [Page::System, Page::Usb, Page::Views] {
        app.show_settings_tab(page);
        app.load_visible_panels(&mut cx);
    }
    assert_eq!(pages, PAGES.map(|panel| app.panel.widget(&cx, &[panel.name]).widget_uid()));
}

#[test]
fn horizontal_menu_interrupts_idle_pages_and_resumes_after_closing() {
    use PanelPrewarmStep::*;
    let (mut cx, mut app) = panel_app();
    let press = |cx: &mut Cx, app: &mut App| {
        let result = cx.with_vm(|vm| script_eval!(vm, { mod.dso.panel("horizontal_menu", 1) }));
        assert_eq!(result.as_bool(), Some(true));
        app.load_visible_panels(cx);
    };
    press(&mut cx, &mut app);
    assert!(!cx.get_global::<Instrument>().focus && app.has_settings_modal && app.has_channel_tabs);
    assert_eq!(app.panel_prewarm, Shader(0));
    for panel in WORKSPACES.into_iter().chain(PAGES) { absent(&cx, &app, panel); }
    app.show_settings_tab(Page::Channel(Channel::Ch1));
    app.channel_page = ChannelPage::Measurements;
    app.load_visible_panels(&mut cx);
    let timing = app.panel.widget(&cx, ids!(timing_frequency));
    assert!(!timing.is_empty());
    for panel in PAGES.into_iter().filter(|p| p.name != TIMING.name) { absent(&cx, &app, panel); }
    press(&mut cx, &mut app);

    // Interrupt the first page after attachment but before its theme step.
    app.panel_prewarm = EvaluatePage(0);
    let idle = |app: &mut App, cx: &mut Cx, frame: u64| app.prewarm_settings(cx, frame, frame as f64 / 60., Instant::now());
    app.panel_touching = true;
    for frame in 9..=10 { idle(&mut app, &mut cx, frame); }
    assert_eq!(app.panel_prewarm, EvaluatePage(0));
    app.panel_touching = false;
    cx.get_global::<Instrument>().screen_slide = Some(screen_sync::Slide::new(0, 0.5, 1));
    idle(&mut app, &mut cx, 11);
    assert_eq!(app.panel_prewarm, EvaluatePage(0));
    cx.get_global::<Instrument>().screen_slide = None;
    idle(&mut app, &mut cx, 12);
    idle(&mut app, &mut cx, 13);
    assert!(matches!(app.panel_prewarm, ThemePage(0, Some(_))));
    let input = app.panel.widget(&cx, &[TOOLS.name]);
    app.channel_page = ChannelPage::Tools;
    press(&mut cx, &mut app);
    assert_eq!(app.panel_prewarm, ThemePage(0, None));
    assert_eq!(input.widget_uid(), app.panel.widget(&cx, &[TOOLS.name]).widget_uid());
    idle(&mut app, &mut cx, 14);
    assert_eq!(app.panel_prewarm, ThemePage(0, None));
    absent(&cx, &app, STATS);
    press(&mut cx, &mut app);
    app.settings_motion.amount = 0.5;
    idle(&mut app, &mut cx, 15);
    assert_eq!(app.panel_prewarm, ThemePage(0, None));
    app.settings_motion.amount = 0.0;
    for frame in 16..=19 { idle(&mut app, &mut cx, frame); }
    assert_eq!(app.panel_prewarm, EvaluatePage(2));
    assert_eq!(timing.widget_uid(), app.panel.widget(&cx, ids!(timing_frequency)).widget_uid());
    absent(&cx, &app, STATS);
    cx.get_global::<Instrument>().open_logic_settings();
    app.load_visible_panels(&mut cx);
    assert!(app.has_logic_pane);
    absent(&cx, &app, BUS);
}

#[test]
fn deferred_panels_follow_the_current_layout() {
    let _ = makepad_platform::shader_error::take();
    let (mut cx, mut app) = panel_app();
    let plot = app.panel.widget(&cx, ids!(plot));
    assert!(!plot.is_empty());
    for frame in 1..10 {
        app.load_visible_panels(&mut cx);
        app.prewarm_settings(&mut cx, frame, frame as f64 / 60., Instant::now());
        assert_eq!(app.panel_prewarm, PanelPrewarmStep::Styles);
    }
    absent(&cx, &app, SHELL[0]);
    app.prewarm_settings(&mut cx, 10, 0.3, Instant::now());
    assert_eq!(app.panel_prewarm, PanelPrewarmStep::Styles);
    app.prewarm_settings(&mut cx, 11, 0.316, Instant::now() - Duration::from_millis(16));
    assert_eq!(app.panel_prewarm, PanelPrewarmStep::Styles);
    let glyph_steps = FONT_FACES.len() * FONT_SIZES.len() * GLYPH_CHUNKS.len();
    let mut glyphs = 0;
    let page_steps = 3 * PAGES.len() + PAGE_SHADERS.len() + 1;
    let mut boot_steps = 0;
    for frame in 12..100 + (glyph_steps + page_steps) as u64 {
        let before = app.panel_prewarm.clone();
        app.prewarm_settings(&mut cx, frame, 0.316 + (frame - 11) as f64 / 60., Instant::now());
        use PanelPrewarmStep::*;
        if !matches!(before, Preview(1..) | Glyphs { .. } | Done) { boot_steps += 1; }
        match before {
            Styles => assert_eq!(app.panel_prewarm, Evaluate(0)),
            Evaluate(i) => assert_eq!(app.panel_prewarm, Mount(i)),
            Mount(i) => assert!(matches!(app.panel_prewarm, Theme(j, Some(_)) if j == i)),
            Theme(i, _) => assert_eq!(app.panel_prewarm, if i+1 == SHELL.len() { Bind } else { Evaluate(i+1) }),
            Bind => assert_eq!(app.panel_prewarm, Shader(0)),
            Shader(i) => assert_eq!(app.panel_prewarm, if i+1 == SHADERS.len() { Text(0) } else { Shader(i+1) }),
            Text(i) => assert_eq!(app.panel_prewarm, if i+1 == FONT_FACES.len() { Preview(0) } else { Text(i+1) }),
            Preview(i) => assert!(app.panel_prewarm == Preview(i+1) || app.panel_prewarm == EvaluatePage(0)),
            EvaluatePage(i) => {
                assert_eq!(app.panel_prewarm, MountPage(i));
                absent(&cx, &app, PAGES[i]);
            }
            MountPage(i) => {
                assert!(matches!(app.panel_prewarm, ThemePage(j, Some(_)) if j == i));
                let page = app.panel.widget(&cx, &[PAGES[i].name]);
                assert!(!page.is_empty() && !page.visible(), "{:?}", PAGES[i].name);
            }
            ThemePage(i, _) => {
                assert_eq!(app.panel_prewarm, if i+1 == PAGES.len() { PageShader(0) } else { EvaluatePage(i+1) });
                assert!(!app.panel.widget(&cx, ids!(settings_modal)).visible());
                assert!(app.panel.widget(&cx, ids!(settings_contents)).visible());
            }
            PageShader(i) => {
                assert_eq!(app.panel_prewarm, if i+1 == PAGE_SHADERS.len() { PageInputText } else { PageShader(i+1) });
                assert_page_shader(app.panel.widget(&cx, PAGE_SHADERS[i]));
            }
            PageInputText => assert_eq!(app.panel_prewarm, Glyphs { font: 0, chunk: 0 }),
            FirstDraw(_) | Workspace(_) => panic!("only a boot prewarm holds presentation or draws the closed workspaces"),
            Glyphs { font, chunk } => {
                assert_eq!((font, chunk), (glyphs / GLYPH_CHUNKS.len(), glyphs % GLYPH_CHUNKS.len()));
                glyphs += 1;
            }
            Done => break,
        }
    }
    assert_eq!(glyphs, glyph_steps);
    assert_eq!(boot_steps, BOOT_STEPS, "the boot bar counts each step up to the glyphs, the preview as one");
    assert_eq!(app.panel_prewarm, PanelPrewarmStep::Done);
    assert_eq!(makepad_platform::shader_error::take(), None, "settings prewarm failed");
    let pages = assert_hidden_settings(&mut cx, &app);
    let modal = app.panel.widget(&cx, ids!(settings_modal));
    let sources = |vm: &mut ScriptVm| {
        let root = styles(vm);
        PAGES.map(|panel| vm.value(root, panel.name).as_object().unwrap())
    };
    let registered = cx.with_vm(sources);
    cx.get_global::<Instrument>().set_focus(false);
    app.show_settings_tab(Page::Channel(Channel::Ch1));
    for _ in 0..2 {
        for page in [ChannelPage::Tools, ChannelPage::Measurements, ChannelPage::Statistics, ChannelPage::Main] {
            app.channel_page = page;
            app.load_visible_panels(&mut cx);
        }
    }
    cx.get_global::<Instrument>().open_logic_settings();
    app.settings_bus = true;
    app.load_visible_panels(&mut cx);
    assert!(app.has_logic_pane);
    assert_eq!(pages, PAGES.map(|panel| app.panel.widget(&cx, &[panel.name]).widget_uid()));
    assert_eq!(registered, cx.with_vm(sources));
    cx.get_global::<Instrument>().audio.open = true;
    app.load_visible_panels(&mut cx);
    assert!(!app.panel.widget(&cx, ids!(audio_workspace)).is_empty());
    absent(&cx, &app, USB);
    cx.get_global::<Instrument>().audio.open = false;
    cx.with_vm(App::register_panels);
    for panel in WORKSPACES.into_iter().chain(PAGES) {
        app.mount(&mut cx, panel);
        if let Some(slot) = panel.slot { assert!(app.panel.widget(&cx, &[slot]).is_empty()); }
        assert!(!app.panel.widget(&cx, &[panel.name]).is_empty(), "{:?}", panel.name);
    }
    assert!(app.panel.check_box(&cx, ids!(enable_ch1)).borrow().is_some());
    assert_eq!(app.panel.widget(&cx, ids!(settings_modal)).widget_uid(), modal.widget_uid());
    assert_eq!(app.panel.widget(&cx, ids!(plot)).widget_uid(), plot.widget_uid());

    install_test_layout(&mut cx, &mut app, "use mod.widgets.*\nmod.dso.layout(View{settings_mount := View{} settings_modal := View{custom := Label{}}})");
    assert!(app.custom_layout && app.has_settings_modal);
    app.load_visible_panels(&mut cx);
    assert!(!app.panel.widget(&cx, ids!(custom)).is_empty());
    assert!(!app.has_channel_tabs);
    install_test_layout(&mut cx, &mut app, include_str!("bin/dsoctl/voltage.splash"));
    assert!(app.custom_layout && !app.has_settings_modal);
    cx.get_global::<Instrument>().set_focus(true);
    install_test_layout(&mut cx, &mut app, PANEL);
    for frame in 9..=12 {
        app.prewarm_settings(&mut cx, frame, frame as f64 / 60., Instant::now());
    }
    assert!(matches!(app.panel_prewarm, PanelPrewarmStep::Theme(0, Some(_))));
    let partial = app.panel.widget(&cx, ids!(settings_modal));
    assert!(!partial.is_empty());
    absent(&cx, &app, SHELL[1]);
    cx.get_global::<Instrument>().set_focus(false);
    app.load_visible_panels(&mut cx);
    assert!(!app.custom_layout && app.has_settings_modal && app.has_channel_tabs);
    assert_eq!(app.panel_prewarm, PanelPrewarmStep::Shader(0));
    assert_eq!(app.panel.widget(&cx, ids!(settings_modal)).widget_uid(), partial.widget_uid());
    assert_ne!(partial.widget_uid(), modal.widget_uid());
    absent(&cx, &app, AUDIO);
}

#[test]
fn panels_register_without_errors_after_a_live_edit() {
    use makepad_platform::script::reload::ScriptVmReload;
    let (mut cx, mut app) = panel_app();
    app.mount(&mut cx, SYSTEM);
    app.mount(&mut cx, WIFI);
    let panel = app.panel.widget_uid();
    let reload = |vm: &mut ScriptVm| vm.with_reload(|vm| {
        <App as AppMain>::script_mod(vm);
        vm.run_kept_for_reload();
    });
    cx.with_vm(|vm| {
        reload(vm);
        let dso = vm.module(id!(dso));
        let styles = vm.value(dso, id!(instrument_styles)).as_object().expect("instrument styles");
        for name in [id!(Ink), id!(Caption), id!(Key), id!(Row), id!(glass_lens)] {
            assert!(vm.value(styles, name).is_object(), "{name}");
        }
        let shaders = vm.value(dso, id!(scifi_shaders)).as_object().expect("sci-fi shaders");
        for name in [id!(scifi_panel_bg), id!(scifi_key_face)] { assert!(vm.value(shaders, name).is_object(), "{name}"); }
        // The bench is built anew in the theme in use, plain or with those shaders.
        for theme in [display_appearance::Theme::Unicorn, display_appearance::Theme::Enterprise] {
            assert_eq!(desktop_theme::define(vm, theme, &desktop_theme::FILES), [""; 0], "{theme:?}");
        }
        // Backwards, as a panel's next use after the edit need not follow the boot's order.
        // `evaluate` fails the test on a Splash error.
        for panel in SHELL.iter().chain(&WORKSPACES).chain(&PAGES).rev() {
            assert!(panel.register(vm).is_object(), "{:?}", panel.name);
        }
        reload(vm);
    });
    // The mounted Wi-Fi page still grows its list, and the layout on screen stays.
    assert!(!cx.with_vm(wifi_row).widget(&cx, ids!(wifi_name)).is_empty());
    assert!(inst(&mut cx).pending_layout.is_none());
    app.swap_layout(&mut cx);
    assert_eq!(app.panel.widget_uid(), panel);
}
