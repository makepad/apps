//! The stock layout has slots for overlays whose order matters. Settings pages
//! share a vertical stack and can be appended in the order they are visited.
use super::*;

#[derive(Clone, Copy)]
struct Panel {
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

const SHELL: &[Panel] = &[
    panel!(settings_modal, ids!(instrument_workspace), Some(id!(settings_mount)), "panels/settings_shell.splash"),
    panel!(settings_tabs, ids!(settings_contents), Some(id!(tabs_mount)), "panels/settings_tabs.splash"),
    panel!(settings_quickbar, ids!(settings_contents), Some(id!(quickbar_mount)), "panels/settings_quickbar.splash"),
    panel!(settings_columns, drawer_settings),
    panel!(gallery_traces, gallery),
    panel!(gallery_spectra, gallery),
    panel!(gallery_meters, gallery),
];
const LOGIC: Panel = panel!(logic_pane, ids!(scope_scene), Some(id!(logic_mount)), "panels/logic_pane.splash");
const METER: Panel = panel!(meter_panel, ids!(instrument_workspace), Some(id!(meter_mount)), "panels/meter_panel.splash");
const RAW: Panel = panel!(raw_workspace, ids!(instrument_workspace), Some(id!(raw_mount)), "panels/raw_workspace.splash");
const FIXTURE: Panel = panel!(fixture_workspace, &[], Some(id!(fixture_mount)), "panels/fixture_workspace.splash");
const USB: Panel = panel!(usb_gadget_workspace, &[], Some(id!(usb_mount)), "usb_gadget.splash",
    "\nmod.dso.panels.usb_gadget_workspace = mod.widgets.UsbGadgetWorkspace{visible: false}");
const AUDIO: Panel = panel!(audio_workspace, &[], Some(id!(audio_mount)), "audio.splash",
    "\nmod.dso.panels.audio_workspace = mod.widgets.AudioWorkspace{visible: false}");
const INPUT: Panel = panel!(channel_input_page, drawer_settings);
const TIMING: Panel = panel!(timing_panel, drawer_settings);
const STATS: Panel = panel!(statistics_panel, drawer_settings);
const THEME: Panel = panel!(theme_controls, settings_pages);
const DIGITAL: Panel = panel!(logic_settings, settings_page_content);
const BUS: Panel = panel!(bus_panel, logic_settings);
const SYSTEM: Panel = panel!(system_panel, settings_page_content);
const HISTORY: Panel = panel!(history_settings, system_panel);
const TRIGGER: Panel = panel!(trigger_panel, settings_page_content);
const GENERATOR: Panel = panel!(generator_panel, settings_page_content);
const FRA: Panel = panel!(fra_panel, settings_page_content);
const NETWORK: Panel = panel!(network_panel, settings_page_content);
const PAIR: Panel = panel!(pair_stage, controls_drawer);
const REPLAY: Panel = panel!(replay_panel, settings_page_content);
const WORKSPACES: [Panel; 6] = [LOGIC, METER, RAW, FIXTURE, USB, AUDIO];
const PAGES: [Panel; 14] = [INPUT, TIMING, STATS, THEME, DIGITAL, BUS, SYSTEM, HISTORY,
    TRIGGER, GENERATOR, FRA, NETWORK, PAIR, REPLAY];

fn styles(vm: &mut ScriptVm) -> ScriptObject {
    let dso = vm.module(id!(dso));
    if let Some(panels) = vm.value(dso, id!(panels)).as_object() { return panels; }
    vm.capture_errors();
    vm.eval(ScriptMod::new(env!("CARGO_MANIFEST_DIR"), "dso_panels", "src/instrument_panels.splash",
        0, 0, include_str!("instrument_panels.splash"), &[]));
    for error in vm.take_errors() { error!("DSO panels: {}", error); }
    vm.value(dso, id!(panels)).as_object().expect("DSO panel styles")
}

impl Panel {
    fn register(self, vm: &mut ScriptVm) -> ScriptValue {
        let panels = styles(vm);
        let value = vm.value(panels, self.name);
        if value.is_object() { return value; }
        vm.capture_errors();
        if self.name == LOGIC.name { logic_plot::script_mod(vm); }
        if self.name == BUS.name { bus_timeline::script_mod(vm); }
        if self.name == AUDIO.name { audio_plot::script_mod(vm); }
        if self.name == USB.name { usb_gadget_widgets::script_mod(vm); }
        if self.name == REPLAY.name { replay_plot::script_mod(vm); }
        if self.name == PAIR.name { qr_widget::script_mod(vm); }
        vm.eval(ScriptMod::new(env!("CARGO_MANIFEST_DIR"), "dso_panels", self.file, 0, 0, self.source, &[]));
        for error in vm.take_errors() { error!("DSO {}: {}", self.file, error); }
        vm.value(panels, self.name)
    }
}

#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub(super) enum PanelPrewarmStep {
    #[default]
    Styles,
    Evaluate(usize),
    Mount(usize),
    Bind,
    Shader(usize),
    Text(usize),
    Preview(usize),
    Glyphs(usize),
    Done,
}

const IDLE_SLICE: Duration = Duration::from_micros(2500);
const SHADER_SLICE: Duration = Duration::from_millis(2);

impl App {
    // User Splash can refer to any instrument widget, including those absent
    // from the active layout. Registration alone never attaches a workspace.
    pub(super) fn register_panels(vm: &mut ScriptVm) {
        for panel in SHELL.iter().chain(&WORKSPACES).chain(&PAGES) { panel.register(vm); }
    }

    fn mount(&mut self, cx: &mut Cx, panel: Panel) {
        let host = if panel.parent.is_empty() { self.panel.clone() } else { self.panel.widget(cx, panel.parent) };
        let Some(mut view) = host.borrow_mut::<View>() else { return; };
        let slot = if let Some(slot) = panel.slot {
            let Some(index) = view.children.iter().position(|(id, _)| *id == slot) else { return; };
            Some(index)
        } else {
            if view.children.iter().any(|(id, _)| *id == panel.name) { return; }
            None
        };
        let widget = cx.with_vm(|vm| {
            let value = panel.register(vm);
            WidgetRef::script_from_value(vm, value)
        });
        if widget.is_empty() { error!("DSO missing panel: {:?}", panel.name); return; }
        let child = (panel.name, widget.clone());
        if let Some(index) = slot { view.children[index] = child; } else { view.children.push(child); }
        cx.widget_tree_mark_dirty(view.widget_uid());
        drop(view);
        Self::apply_theme(cx, &widget);
        if panel.name == LOGIC.name {
            self.has_logic_pane = true;
            self.logic_view_stamp = None;
        }
        if panel.name == SYSTEM.name {
            widget.widget(cx, ids!(data_log_open)).set_visible(cx, cfg!(target_os = "macos"));
            widget.widget(cx, ids!(desktop_navigation_hint)).set_visible(cx, matches!(cx.os_type(), OsType::Macos | OsType::Windows | OsType::LinuxWindow(_)));
        }
        if panel.name == PAIR.name {
            let staged = cx.get_global::<Instrument>().network.staged;
            widget.set_visible(cx, staged);
            self.panel.widget(cx, ids!(settings_contents)).set_visible(cx, !staged);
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
            self.channel_page = ChannelPage::Views;
            self.settings_logic = false;
            self.settings_channel = Some(ch);
            self.settings_system = false;
        }
        if std::mem::take(&mut s.logic_tab_requested) {
            self.settings_logic = true;
            self.settings_system = false;
        }
        if s.generator_open || s.fra.open || s.fixture.open || s.replay.open || s.network.open {
            self.settings_logic = false;
            self.settings_system = true;
        }
        if self.custom_layout { return; }
        let (raw, fixture, usb, audio, meter) = (s.raw.source.is_some(), s.fixture.open,
            s.usb_gadget.open, s.audio.open, s.meter());
        if usb { self.mount(cx, USB); return; }
        if audio { self.mount(cx, AUDIO); return; }
        if fixture { self.mount(cx, FIXTURE); return; }
        if raw { self.mount(cx, RAW); }
        if meter { self.mount(cx, METER); }
        let s = cx.get_global::<Instrument>();
        if s.focus { return; }
        use PanelPrewarmStep::*;
        while matches!(self.panel_prewarm, Styles | Evaluate(_) | Mount(_) | Bind) {
            self.prewarm_step(cx);
        }
        let s = cx.get_global::<Instrument>();
        if s.confirm_default { return; }
        if self.theme_palette_open { self.mount(cx, THEME); }
        else if s.trigger_menu { self.mount(cx, TRIGGER); }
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
            if self.appearance_page == display_appearance::Page::History { self.mount(cx, HISTORY); }
        } else {
            match self.channel_page {
                ChannelPage::Views => (),
                ChannelPage::Input => self.mount(cx, INPUT),
                ChannelPage::Measurements => self.mount(cx, TIMING),
                ChannelPage::Statistics => self.mount(cx, STATS),
            }
        }
    }

    pub(super) fn prewarm_settings(&mut self, cx: &mut Cx, frame: u64, time: f64, tick_start: Instant) {
        use PanelPrewarmStep::*;
        if self.panel_prewarm == Done || self.custom_layout { return; }
        let previous = self.last_panel_frame.replace(time);
        let state = cx.get_global::<Instrument>();
        if frame < 10 || !previous.is_some_and(|last| (0.0..=0.018).contains(&(time - last)))
            || !state.focus || state.raw.source.is_some() || self.settings_motion.amount > 0.0 { return; }
        let start = Instant::now();
        let frame_budget = Duration::from_micros(16_600);
        if tick_start.elapsed() + IDLE_SLICE > frame_budget { return; }
        // VM evaluation, widget construction and shader compilation cannot
        // yield mid-call. Only batch a second shader after a cheap cache hit.
        let is_shader = |step| matches!(step, Shader(_) | Text(_) | Preview(_));
        let step = self.panel_prewarm;
        self.prewarm_step(cx);
        if is_shader(step) && is_shader(self.panel_prewarm)
            && start.elapsed() + SHADER_SLICE <= IDLE_SLICE && tick_start.elapsed() + SHADER_SLICE <= frame_budget {
            self.prewarm_step(cx);
        }
    }

    fn prewarm_step(&mut self, cx: &mut Cx) {
        use PanelPrewarmStep::*;
        self.panel_prewarm = match self.panel_prewarm {
            Styles => { cx.with_vm(styles); Evaluate(0) }
            Evaluate(i) => { cx.with_vm(|vm| SHELL[i].register(vm)); Mount(i) }
            Mount(i) => {
                self.mount(cx, SHELL[i]);
                if i + 1 == SHELL.len() { Bind } else { Evaluate(i + 1) }
            }
            Bind => { self.bind_panels(cx); Shader(0) }
            Shader(i) => {
                let path = SHADERS[i];
                let widget = self.panel.widget(cx, path);
                if let Some(mut view) = widget.borrow_mut::<View>() {
                    view.draw_bg.draw_vars.ensure_compiled(cx);
                } else if let Some(mut button) = widget.borrow_mut::<Button>() {
                    button.draw_bg.draw_vars.ensure_compiled(cx);
                } else {
                    // Toggle and slider keep their draw fields private. Compile
                    // the very same shader object into the VM shader cache.
                    let source = widget.script_source();
                    cx.with_vm(|vm| {
                        let value = vm.value(source, id!(draw_bg));
                        if path == ids!(channel_trace_width) {
                            let mut slider = slider::DrawSlider::script_from_value(vm, value);
                            slider.draw_vars.shader_id_in(vm);
                        } else {
                            let mut draw = DrawQuad::script_from_value(vm, value);
                            draw.draw_vars.shader_id_in(vm);
                        }
                    });
                }
                if i+1 == SHADERS.len() { Text(0) } else { Shader(i+1) }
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
                } else { Glyphs(0) }
            }
            Glyphs(i) => {
                self.prewarm_font(cx, i);
                if i + 1 < FONT_SIZES.len() * FONT_FACES.len() { Glyphs(i+1) } else { Done }
            }
            Done => Done,
        };
    }

    fn prewarm_font(&self, cx: &mut Cx, index: usize) {
        use makepad_widgets::makepad_draw::text::{fonts::Fonts, layouter::{BorrowedLayoutParams, Style}};
        use std::{cell::RefCell, rc::Rc};
        let widget = self.panel.widget(cx, FONT_FACES[index / FONT_SIZES.len()]);
        let label = widget.borrow::<Label>();
        let button = widget.borrow::<Button>();
        let draw = if let Some(label) = label.as_ref() { &label.draw_text }
            else if let Some(button) = button.as_ref() { &button.draw_text } else { return; };
        let dpi = cx.get_dpi_factor_of(&self.panel.area()) as f32;
        draw.text_style.ensure_fonts_loaded(cx);
        let Some(fonts) = cx.get_global_ref::<Rc<RefCell<Fonts>>>() else { return; };
        let mut fonts = fonts.borrow_mut();
        let run = fonts.get_or_layout(BorrowedLayoutParams {
            text: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789 !\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~−↑↓›‹·",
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
    ids!(mode_trace), ids!(channel_input_open), ids!(zero_delay), ids!(channel_trace_width),
];
const FONT_FACES: &[&[LiveId]] = &[ids!(channel_input_open), ids!(tab_ch1), ids!(time_div)];
const FONT_SIZES: &[f32] = &[10., 11., 12., 13., 14., 15., 16., 18., 22.];

#[test]
fn deferred_panels_follow_the_current_layout() {
    let mut cx = Cx::new(Box::new(|_, _| {}));
    cx.init_cx_os();
    cx.set_global(Instrument::default());
    let mut app = cx.with_vm(|vm| {
        makepad_widgets::script_mod(vm);
        plot::script_mod(vm);
        splash_api::install(vm);
        let mut app = App::script_new(vm);
        let root = script_eval!(vm, {
            use mod.widgets.*
            View{instrument_host := View{}}
        });
        app.ui = WidgetRef::script_from_value(vm, root);
        app
    });
    let install = |cx: &mut Cx, app: &mut App, source: &str| {
        cx.with_vm(|vm| {
            vm.capture_errors();
            vm.eval_transient(ScriptMod::new("", "dso-test", "layout.splash", 0, 0, source, &[]));
            assert_eq!(vm.take_errors().len(), 0);
        });
        app.swap_layout(cx);
    };
    let _ = makepad_platform::shader_error::take();
    install(&mut cx, &mut app, PANEL);
    let plot = app.panel.widget(&cx, ids!(plot));
    assert!(!plot.is_empty());
    let absent = |cx: &Cx, app: &App, panel: Panel| {
        if let Some(slot) = panel.slot { assert!(!app.panel.widget(cx, &[slot]).is_empty()); }
        assert!(app.panel.widget(cx, &[panel.name]).is_empty(), "{:?}", panel.name);
    };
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
    for frame in 12..100 {
        let before = app.panel_prewarm;
        app.prewarm_settings(&mut cx, frame, 0.316 + (frame - 11) as f64 / 60., Instant::now());
        match before {
            PanelPrewarmStep::Evaluate(i) => assert_eq!(app.panel_prewarm, PanelPrewarmStep::Mount(i)),
            PanelPrewarmStep::Shader(i) => if let PanelPrewarmStep::Shader(j) = app.panel_prewarm {
                assert!((1..=2).contains(&(j-i)));
            }
            PanelPrewarmStep::Done => break,
            _ => {}
        }
    }
    assert_eq!(app.panel_prewarm, PanelPrewarmStep::Done);
    assert_eq!(makepad_platform::shader_error::take(), None, "settings prewarm failed");
    assert!(app.has_settings_modal && app.has_channel_tabs && !app.has_logic_pane);
    assert_eq!(app.preview_tiles.len(), PREVIEWS.len());
    let modal = app.panel.widget(&cx, ids!(settings_modal));
    assert!(!modal.visible());
    cx.get_global::<Instrument>().set_focus(false);
    app.load_visible_panels(&mut cx);
    for panel in WORKSPACES.into_iter().chain(PAGES) { absent(&cx, &app, panel); }
    app.channel_page = ChannelPage::Measurements;
    app.load_visible_panels(&mut cx);
    assert!(!app.panel.widget(&cx, ids!(timing_frequency)).is_empty());
    absent(&cx, &app, STATS);
    cx.get_global::<Instrument>().open_logic_settings();
    app.load_visible_panels(&mut cx);
    assert!(app.has_logic_pane);
    absent(&cx, &app, BUS);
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
    assert!(app.panel.check_box(&cx, ids!(fps_switch)).borrow().is_some());
    assert_eq!(app.panel.widget(&cx, ids!(settings_modal)).widget_uid(), modal.widget_uid());
    assert_eq!(app.panel.widget(&cx, ids!(plot)).widget_uid(), plot.widget_uid());

    install(&mut cx, &mut app, "use mod.widgets.*\nmod.dso.layout(View{settings_mount := View{} settings_modal := View{custom := Label{}}})");
    assert!(app.custom_layout && app.has_settings_modal);
    app.load_visible_panels(&mut cx);
    assert!(!app.panel.widget(&cx, ids!(custom)).is_empty());
    assert!(!app.has_channel_tabs);
    install(&mut cx, &mut app, include_str!("bin/dsoctl/voltage.splash"));
    assert!(app.custom_layout && !app.has_settings_modal);
    cx.get_global::<Instrument>().set_focus(true);
    install(&mut cx, &mut app, PANEL);
    for frame in 9..=12 {
        app.prewarm_settings(&mut cx, frame, frame as f64 / 60., Instant::now());
    }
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
