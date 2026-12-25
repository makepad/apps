use super::*;
use crate::{app_actions::render_mode_tests::tap, panels::{panel_app, test_frame, test_frame_sized}};
use makepad_widgets::makepad_script::script_eval;

/// The bench as a window 1440 × 900 shows it.
struct Shown { cx: Cx, app: App, frame: Box<dyn FnMut(&mut Cx, &WidgetRef)>, time: f64 }

impl Shown {
    fn new() -> Self {
        let (mut cx, app) = panel_app();
        let frame = Box::new(test_frame_sized(&mut cx, dvec2(1440., 900.)));
        inst(&mut cx).set_ui_mode(UiMode::Desktop).unwrap();
        let mut shown = Self { cx, app, frame, time: 10. };
        shown.settle();
        shown
    }
    /// The scope takes its place after the first drawing.
    fn settle(&mut self) {
        for _ in 0..2 {
            self.app.tick(&mut self.cx, true);
            (self.frame)(&mut self.cx, &self.app.panel);
        }
    }
    fn click(&mut self, path: &[LiveId]) {
        let rect = self.app.bench.shell.widget(&self.cx, path).area().rect(&self.cx);
        assert!(rect.size.x > 4. && rect.size.y > 4., "{path:?} is not shown: {rect:?}");
        self.time += 1.;
        tap(&mut self.cx, &mut self.app, self.time, rect.center());
        self.settle();
    }
    fn s(&mut self) -> &mut Instrument { inst(&mut self.cx) }
}

#[test]
fn auto_gives_wide_windows_the_bench_and_the_built_in_screen_the_touch_layout() {
    for (width, lcd, desktop) in [(1024., true, false), (1024., false, false), (1049., false, false), (1050., false, true), (1440., false, true), (1920., true, false)] {
        assert_eq!(UiMode::Auto.is_desktop(width, lcd), desktop, "{width} {lcd}");
        assert!(UiMode::Desktop.is_desktop(width, lcd) && !UiMode::Touch.is_desktop(width, lcd));
    }
    for mode in UiMode::ALL { assert_eq!(UiMode::parse(mode.name()), Some(mode)); }
    assert_eq!((UiMode::parse(" Desktop\n"), UiMode::parse("tablet"), UiMode::default()), (Some(UiMode::Desktop), None, UiMode::Auto));
}

#[test]
fn switching_keeps_the_instrument_and_mounts_one_bench_only_while_it_shows() {
    let _session = crate::stream::lan_tests::SESSION.lock().unwrap_or_else(|e| e.into_inner());
    let (mut cx, mut app) = panel_app();
    let capture = Capture::start_host_page().unwrap();
    capture.host_bytes(0, &[1]);
    capture.host_lines();
    inst(&mut cx).capture = Some(capture);
    app.tick(&mut cx, true);
    let mounted = |cx: &mut Cx, app: &App| app.panel.widget(cx, ids!(desktop_mount)).borrow::<View>().map_or(0, |mount| mount.children.len());
    assert!(!inst(&mut cx).desk.on && mounted(&mut cx, &app) == 0 && app.bench.shell.is_empty(), "the touch layout never builds the bench");

    let s = inst(&mut cx);
    s.theme = display_appearance::Theme::Paper;
    s.channel_layout = ChannelLayout::Columns;
    s.channel_modes = [RenderMode::Phosphor; 4];
    s.set_prefilter(Channel::Ch2, conditioning::Filter::LowPass.config(1e6));
    s.bus.configure(crate::bus_decode::Config::new(Protocol::Spi));
    let state = |cx: &mut Cx| {
        let s = inst(cx);
        (s.theme, s.channel_layout, s.channel_modes, s.view_groups, s.channel_meters, s.prefilter(Channel::Ch2), s.bus.config, s.capture.is_some())
    };
    let before = state(&mut cx);
    let mut frame = test_frame(&mut cx);
    for _ in 0..3 {
        inst(&mut cx).set_ui_mode(UiMode::Desktop).unwrap();
        for _ in 0..3 { app.tick(&mut cx, true); frame(&mut cx, &app.panel); }
        assert!(inst(&mut cx).desk.on && mounted(&mut cx, &app) == 1);
        let s = inst(&mut cx);
        assert_eq!((s.theme, s.bus.config, s.channel_layout), (before.0, before.6, ChannelLayout::Overlay));
        assert!(s.capture.is_some() && s.prefilter(Channel::Ch2) == before.5);
        assert!(app.panel.widget(&cx, ids!(scope_scene)).visible() && app.panel.widget(&cx, ids!(desktop_mount)).visible());

        inst(&mut cx).set_ui_mode(UiMode::Touch).unwrap();
        app.tick(&mut cx, true);
        frame(&mut cx, &app.panel);
        assert!(!inst(&mut cx).desk.on && state(&mut cx) == before);
        assert!(app.panel.widget(&cx, ids!(scope_scene)).visible() && !app.panel.widget(&cx, ids!(desktop_mount)).visible());
        // The signals fill the touch screen again.
        assert_eq!(app.panel.widget(&cx, ids!(scope_scene)).area().rect(&cx).size.x, 1024.);
    }
    let lines = inst(&mut cx).capture.as_ref().unwrap().host_lines();
    assert!(lines.is_none_or(|l| !String::from_utf8(l).unwrap().contains("CTL")), "switching sends the instrument nothing");
}

#[test]
fn keys_run_the_instrument_and_fold_the_bench() {
    let _session = crate::stream::lan_tests::SESSION.lock().unwrap_or_else(|e| e.into_inner());
    let capture = Capture::start_host_page().unwrap();
    capture.host_bytes(0, &[1]);
    capture.host_lines();
    let mut s = Instrument { capture: Some(capture), ..Default::default() };
    s.set_desktop(true);
    let sent = |s: &Instrument| s.capture.as_ref().unwrap().host_lines().map(|l| String::from_utf8(l).unwrap()).unwrap_or_default();
    let trigger = |status| Some(Arc::new(Snapshot {
        trigger: Some(crate::capture::TriggerSettings { sweep: TriggerSweep::Auto, source: crate::capture::TriggerSource::Channel(Channel::Ch1),
            slope: TriggerSlope::Rising, level_volts: 0., status }),
        channel_enabled: Some([true, true, false, false]), active_channel: Some(Channel::Ch1), setup: Default::default(),
        frames: Default::default(), frame: None, ethernet_ip: None, status: String::new(),
    }));
    s.snapshot = trigger(TriggerStatus::Triggered);
    assert!(s.desk_key(KeyCode::Space).unwrap() && sent(&s) == "CTL running false\n");
    s.snapshot = trigger(TriggerStatus::Stopped);
    assert!(s.desk_key(KeyCode::Space).unwrap() && sent(&s) == "CTL running true\n");
    assert!(s.desk_key(KeyCode::KeyS).unwrap() && sent(&s) == "CTL single\n");
    let panes = |s: &Instrument| (s.desk.rail_shown(), s.desk.inspector_shown(), s.desk.dock_shown());
    assert_eq!(panes(&s), (true, true, true));
    s.desk_key(KeyCode::KeyL).unwrap();
    assert_eq!(panes(&s), (false, true, true));
    s.desk_key(KeyCode::KeyI).unwrap();
    s.desk_key(KeyCode::KeyB).unwrap();
    assert_eq!(panes(&s), (false, false, false));
    // From the maximized signals a key brings its own panel back.
    (s.desk.rail, s.desk.inspector, s.desk.dock, s.desk.maximized) = (true, false, true, true);
    s.desk_key(KeyCode::KeyI).unwrap();
    assert_eq!(panes(&s), (true, true, true));
    assert_eq!(s.cursors.mode_name(), "off");
    s.desk_key(KeyCode::KeyC).unwrap();
    assert_ne!(s.cursors.mode_name(), "off");
    s.desk_key(KeyCode::KeyC).unwrap();
    assert_eq!(s.cursors.mode_name(), "off");
    for (key, ch) in [KeyCode::Key1, KeyCode::Key2, KeyCode::Key3, KeyCode::Key4].into_iter().zip(CHANNELS) {
        s.desk.tab = Tab::System;
        assert!(s.desk_key(key).unwrap());
        assert_eq!((s.selected_channel(), s.desk.tab), (ch, Tab::Input));
    }
    assert_eq!(s.desk_key(KeyCode::KeyQ), Ok(false));
}

#[test]
fn scripts_choose_the_layout_and_read_it_back() {
    let (mut cx, mut app) = panel_app();
    app.tick(&mut cx, true);
    let read = |cx: &mut Cx| cx.with_vm(|vm| {
        let v = script_eval!(vm, { let s = mod.dso.status() "" + s.ui_mode + " " + s.ui_layout });
        vm.cast_to_string(v).to_string()
    });
    // No window here, so Auto finds no room for the bench.
    assert_eq!(read(&mut cx), "auto touch");
    cx.with_vm(|vm| script_eval!(vm, { mod.dso.ui_mode("desktop") }));
    app.tick(&mut cx, true);
    assert_eq!(read(&mut cx), "desktop desktop");
    cx.with_vm(|vm| script_eval!(vm, { mod.dso.ui_mode("touch") }));
    app.tick(&mut cx, true);
    assert_eq!(read(&mut cx), "touch touch");
    cx.with_vm(|vm| {
        vm.capture_errors();
        script_eval!(vm, { mod.dso.ui_mode("tablet") });
        assert_eq!(vm.take_errors().len(), 1);
    });
    assert_eq!(read(&mut cx), "touch touch");
}

#[test]
fn clicks_reach_the_group_they_lie_in() {
    let mut shown = Shown::new();
    for id in desktop_actions::groups() { assert!(!shown.app.bench.shell.widget(&shown.cx, &[id]).is_empty(), "{id:?}"); }
    for (i, space) in Space::ALL.into_iter().enumerate().rev() {
        shown.click(&[id!(dk_space), desktop_actions::PICKS[i]]);
        assert_eq!(shown.s().desk.space, space);
    }
    for (i, tab) in Tab::ALL.into_iter().enumerate().rev() {
        shown.click(&[id!(dk_tabs), desktop_actions::PICKS[i]]);
        assert_eq!(shown.s().desk.tab, tab);
    }
    for (i, tab) in DockTab::ALL.into_iter().enumerate().rev() {
        shown.click(&[id!(dk_dock_tabs), desktop_actions::PICKS[i]]);
        assert_eq!(shown.s().desk.dock_tab, tab);
    }
    shown.click(&[id!(dk_filter), id!(dk4)]);
    assert_eq!(shown.s().desk.filter, Filter::Errors);
    shown.click(&[id!(dk_ch3), id!(dk_open)]);
    assert_eq!((shown.s().selected_channel(), shown.s().desk.tab), (Channel::Ch3, Tab::Input));
    let theme = shown.s().theme;
    shown.click(ids!(dk_theme_next));
    assert_ne!(shown.s().theme, theme);
    assert_eq!(shown.app.panel.widget(&shown.cx, ids!(desktop_mount)).borrow::<View>().unwrap().children.len(), 1);
    // Without a scope the bench says why a key did nothing, and the generator's switch stays off limits.
    shown.click(&[id!(dk_afg), id!(dk_on)]);
    assert_eq!(shown.s().desk.notice, "");
    shown.click(ids!(dk_autoset));
    assert_eq!(shown.s().desk.notice, "Acquisition unavailable");
    shown.click(ids!(dk_show_dock));
    assert!(!shown.s().desk.dock_shown());
    shown.click(ids!(dk_touch_layout));
    assert!(!shown.s().desk.on && shown.s().ui_mode == UiMode::Touch);
}
