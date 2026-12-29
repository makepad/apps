use super::*;
use crate::{app_actions::render_mode_tests::tap, bus_decode::Protocol, desktop_actions::MATH_VIEW, display_appearance::Theme, event::{TouchPoint, TouchUpdateEvent}, panels::{panel_app, test_frame, test_frame_sized}};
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
        let rect = self.app.panel.widget(&self.cx, path).area().rect(&self.cx);
        assert!(rect.size.x > 4. && rect.size.y > 4., "{path:?} is not shown: {rect:?}");
        self.time += 1.;
        tap(&mut self.cx, &mut self.app, self.time, rect.center());
        self.settle();
    }
    fn drag(&mut self, from: Vec2d, to: Vec2d) {
        self.time += 1.;
        for (step, state) in [(0., TouchState::Start), (0.5, TouchState::Move), (1., TouchState::Move), (1., TouchState::Stop)] {
            let point = TouchPoint { state, abs: from + (to - from) * step, time: self.time + step, uid: 7, rotation_angle: 0., force: 1., radius: dvec2(1., 1.),
                handled: Default::default(), sweep_lock: Default::default() };
            let event = Event::TouchUpdate(TouchUpdateEvent { time: self.time + step, window_id: CxWindowPool::id_zero(), modifiers: Default::default(), touches: vec![point.clone()] });
            let panel = self.app.panel.clone();
            let actions = self.cx.capture_actions(|cx| panel.handle_event(cx, &event, &mut Scope::empty()));
            self.cx.fingers.process_touch_update_end(&[point]);
            self.app.handle_actions(&mut self.cx, &actions);
            self.settle();
        }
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
    // A stream viewer window (such as MakepadOS Desktop over Desk Link / HDMI) is never on the 7" LCD.
    assert!(!on_lcd(None, true));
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
    s.theme = Theme::Paper;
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
fn keys_run_the_instrument_and_open_the_cards() {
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
    for (key, kind) in [(KeyCode::KeyL, CardKind::Lens), (KeyCode::KeyM, CardKind::Measure), (KeyCode::KeyD, CardKind::Display), (KeyCode::KeyP, CardKind::Packets), (KeyCode::KeyT, CardKind::Ascii)] {
        let open = s.desk.card(kind).open;
        assert!(s.desk_key(key).unwrap() && s.desk.card(kind).open != open);
        s.desk_key(key).unwrap();
        assert_eq!(s.desk.card(kind).open, open);
    }
    s.desk_key(KeyCode::KeyF).unwrap();
    assert!(!s.desk.foot);
    let cursors = |s: &mut Instrument| { s.desk_key(KeyCode::KeyC).unwrap(); (s.desk.times.on, s.desk.volts.on) };
    assert_eq!([(); 4].map(|_| cursors(&mut s)), [(true, false), (false, true), (true, true), (false, false)]);
    // Beside the open sheet, whose fields take text, only the keys that close it work.
    s.desk_key(KeyCode::KeyH).unwrap();
    assert!(!s.focus && s.desk_key(KeyCode::KeyM) == Ok(false) && s.desk_key(KeyCode::Space) == Ok(false));
    s.desk_key(KeyCode::Escape).unwrap();
    assert!(s.focus);
    for (key, ch) in [KeyCode::Key1, KeyCode::Key2, KeyCode::Key3, KeyCode::Key4].into_iter().zip(CHANNELS) {
        assert!(s.desk_key(key).unwrap());
        assert_eq!(s.selected_channel(), ch);
    }
    assert_eq!(s.desk_key(KeyCode::KeyQ), Ok(false));
}

#[test]
fn a_pane_draws_again_only_for_what_it_shows() {
    let mut s = Instrument::default();
    // The inks of a pane of Ch1, one of Ch2, a waterfall, a spectrum and the math trace.
    let mut inks = |records: [u64; 2]| {
        let mut frames = record_history::Frames::default();
        for (i, record) in records.into_iter().enumerate() {
            frames[i] = Some(Arc::new(Frame { channel: CHANNELS[i], sequence: record, ..plot::test_waveform(record) }));
        }
        s.snapshot = Some(Arc::new(Snapshot { channel_enabled: Some([true, true, false, false]), active_channel: Some(Channel::Ch1), setup: Default::default(),
            frames, frame: None, trigger: None, ethernet_ip: None, status: String::new() }));
        [Show::Channel(Channel::Ch1), Show::Channel(Channel::Ch2), Show::View(RenderMode::Waterfall, 1), LENS, Show::Math].map(|show| s.pane_ink(show))
    };
    let first = inks([1, 1]);
    let mut changed = |records| { let next = inks(records); std::array::from_fn(|i| next[i] != first[i]) };
    assert_eq!(changed([1, 1]), [false; 5]);
    assert_eq!(changed([1, 2]), [false, true, false, false, true]);
    // A spectrum follows its result, which is not there yet.
    assert_eq!(changed([2, 1]), [true, false, true, false, true]);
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
    for (i, space) in Space::ALL.into_iter().enumerate().rev() {
        shown.click(&[id!(dk_space), desktop_actions::PICKS[i]]);
        assert_eq!(shown.s().desk.space, space);
    }
    for (i, view) in desktop_actions::VIEWS.into_iter().enumerate().rev() {
        shown.click(&[id!(dk_view), desktop_actions::PICKS[i]]);
        assert_eq!(shown.s().preset(Channel::Ch1), Preset::Wave(view));
    }
    for kind in CardKind::ALL {
        let (key, card) = (desktop_view::CARD_KEYS[kind as usize], desktop_view::CARDS[kind as usize]);
        if !shown.s().desk.card(kind).open { shown.click(&[key]); }
        assert!(shown.s().desk.card(kind).open && shown.app.panel.widget(&shown.cx, &[card]).visible());
        shown.click(&[card, id!(dk_close)]);
        assert!(!shown.s().desk.card(kind).open && !shown.app.panel.widget(&shown.cx, &[card]).visible());
    }
    shown.click(ids!(dk_times));
    shown.click(ids!(dk_volts));
    assert!(shown.s().desk.times.on && shown.s().desk.volts.on);
    shown.click(ids!(dk_math));
    assert!(shown.s().math(MATH_VIEW).enabled);
    let theme = shown.s().theme;
    shown.click(ids!(dk_theme));
    assert_ne!(shown.s().theme, theme);
    assert_eq!(shown.app.panel.widget(&shown.cx, ids!(desktop_mount)).borrow::<View>().unwrap().children.len(), 1);
    // The key above a pane steps its view, and only that pane's.
    shown.click(&[id!(dk_space), id!(dk4)]);
    let views = |shown: &Shown| shown.app.bench.plan.panes.iter().map(|p| p.1).collect::<Vec<_>>();
    let before = views(&shown);
    shown.click(&[id!(dk_pane1), id!(dk_next)]);
    let after = views(&shown);
    assert!(before[1] != after[1] && before[0] == after[0] && before[2] == after[2]);
}

#[test]
fn gizmos_preview_the_selected_channel_and_keep_pins_when_hidden() {
    use crate::{event::MouseMoveEvent, gated_measurement::Metric, measurement_gizmos::GizmoKind};
    let mut shown = Shown::new();
    let mut wave = crate::plot::test_waveform(1);
    wave.timed_samples = Some(true);
    let frames = [None, Some(Arc::new(wave)), None, None];
    shown.s().statistics[1].configure([20, 60], Metric::Mean, 4);
    shown.s().accept_snapshot(Arc::new(Snapshot { setup: Default::default(), ethernet_ip: None, trigger: None, status: String::new(), frame: None, frames,
        active_channel: Some(Channel::Ch2), channel_enabled: Some([false, true, false, false]) }));
    shown.click(ids!(dk_measure.dk_close));
    shown.click(ids!(dk_gizmos));
    assert!(shown.s().desk.card(CardKind::Measure).open && shown.s().gizmos.enabled);
    // CH2's +2 V sample is outside this gate. The ungated reading would be 4 Vpp.
    assert_eq!(shown.app.panel.widget(&shown.cx, ids!(dk_vpp.dk_value)).text(), "2.000 V");
    let row = shown.app.panel.widget(&shown.cx, ids!(dk_vpp)).area().rect(&shown.cx);
    let event = Event::MouseMove(MouseMoveEvent { abs: row.center(), time: shown.time + 0.1, window_id: CxWindowPool::id_zero(),
        lock_delta: Default::default(), modifiers: Default::default(), handled: Default::default() });
    let actions = shown.cx.capture_actions(|cx| shown.app.panel.handle_event(cx, &event, &mut Scope::empty()));
    shown.app.handle_actions(&mut shown.cx, &actions);
    assert!(shown.s().gizmos.hovered == Some(GizmoKind::Vpp) && !shown.s().gizmos.pinned(GizmoKind::Vpp));
    shown.click(ids!(dk_measure.dk_close));
    assert!(shown.s().gizmos.hovered.is_none());
    shown.click(ids!(dk_t_measure));
    for (key, kind) in desktop_view::GIZMO_KEYS.into_iter().zip(GizmoKind::ALL) {
        let before = shown.s().gizmos.pinned(kind);
        shown.click(&[key]);
        assert_ne!(shown.s().gizmos.pinned(kind), before, "{key:?}");
    }
    shown.click(ids!(dk_gizmos));
    assert!(!shown.s().gizmos.enabled && shown.app.panel.widget(&shown.cx, ids!(dk_readings)).visible());
    shown.click(ids!(dk_gizmos));
    assert!(shown.s().gizmos.enabled && shown.s().gizmos.pinned(GizmoKind::Vpp));
}

#[test]
fn touch_drags_the_gate_instead_of_swiping_the_waveform() {
    let mut shown = Shown::new();
    shown.s().set_ui_mode(UiMode::Touch).unwrap();
    shown.settle();
    let mut wave = crate::plot::test_waveform(1);
    wave.timed_samples = Some(true);
    wave.delay_seconds = 0.;
    let frames = [None, Some(Arc::new(wave)), None, None];
    let s = shown.s();
    s.accept_snapshot(Arc::new(Snapshot { setup: Default::default(), ethernet_ip: None, trigger: None, status: String::new(), frame: None, frames,
        active_channel: Some(Channel::Ch2), channel_enabled: Some([false, true, false, false]) }));
    s.set_focus(true);
    s.set_channel_render_mode(Channel::Ch2, RenderMode::Trace);
    s.toggle_gizmos();
    shown.settle();
    let r = shown.app.panel.widget(&shown.cx, ids!(plot)).area().rect(&shown.cx);
    assert!(!shown.s().desk.on && r.size.x > 500.);
    let first = dvec2(r.pos.x + 4., r.center().y);
    let last = dvec2(r.pos.x + r.size.x - 4., r.center().y);
    shown.drag(first, first + dvec2(r.size.x * 0.2, 0.));
    shown.drag(last, last - dvec2(r.size.x * 0.4, 0.));
    assert_eq!(shown.s().statistics[1].gate, [20, 60]);
    assert_eq!(shown.s().statistics[1].anchors.unwrap().max_pt.unwrap().1, 0.);
    assert_eq!(shown.s().preset(Channel::Ch2), Preset::Wave(RenderMode::Trace));
}

#[test]
fn the_sheet_stands_beside_the_signals_and_its_keys_work_once() {
    let mut shown = Shown::new();
    let stage = |shown: &Shown| shown.app.scope_stage.unwrap();
    let wide = stage(&shown);
    // The signals have nearly the whole window.
    assert!(wide.size.x * wide.size.y >= 0.88 * 1440. * 900., "{wide:?}");
    shown.click(ids!(dk_settings));
    std::thread::sleep(Duration::from_millis(400));
    shown.settle();
    let sheet = shown.app.panel.widget(&shown.cx, ids!(settings_modal)).area().rect(&shown.cx);
    let narrow = stage(&shown);
    assert_eq!((sheet.size.x, narrow.size.x), (480., 960.));
    // Every input has its whole tile and switch inside the sheet.
    for id in [id!(channel_tile1), id!(channel_tile2), id!(channel_tile3), id!(channel_tile4), id!(logic_tile), id!(usb_tile), id!(enable_ch4), id!(enable_usb), id!(system_tab), id!(settings_close)] {
        let r = shown.app.panel.widget(&shown.cx, &[id]).area().rect(&shown.cx);
        assert!(r.size.x >= 50. && r.pos.x >= sheet.pos.x + 12. && r.pos.x + r.size.x <= sheet.pos.x + sheet.size.x - 12., "{id:?} {r:?}");
    }
    assert!(narrow.pos.x + narrow.size.x <= sheet.pos.x && sheet.pos.y == 42., "{narrow:?} {sheet:?}");
    let usb = shown.s().usb_gadget.open;
    shown.click(ids!(settings_close));
    std::thread::sleep(Duration::from_millis(400));
    shown.settle();
    assert!(shown.s().focus && shown.s().desk.on && shown.s().usb_gadget.open == usb);
    assert_eq!(stage(&shown), wide);
}

#[test]
fn no_page_card_or_view_of_the_bench_waits_for_a_shader() { bench_has_its_shaders(Theme::Unicorn); }

#[test]
fn no_page_card_or_view_of_a_sci_fi_bench_waits_for_a_shader() { bench_has_its_shaders(Theme::Enterprise); }

fn bench_has_its_shaders(theme: Theme) {
    let (mut cx, mut app) = panel_app();
    inst(&mut cx).apply_peer_theme(theme);
    let mut frame = test_frame_sized(&mut cx, dvec2(1440., 900.));
    inst(&mut cx).set_ui_mode(UiMode::Desktop).unwrap();
    app.prewarm_boot_settings(&mut cx);
    app.tick(&mut cx, true);
    frame(&mut cx, &app.panel);
    app.finish_boot_prewarm(&mut cx, &DrawEvent::default());
    for frame in 10..=16 { app.prewarm_settings(&mut cx, frame, frame as f64 / 83., Instant::now()); }
    assert_eq!(app.panel_prewarm, crate::panels::PanelPrewarmStep::Done);
    let mut shown = Shown { cx, app, frame: Box::new(frame), time: 10. };
    shown.settle();
    let mut known = shown.cx.draw_shaders.shaders.len();
    let mut late = Vec::new();
    let mut look = |shown: &mut Shown, what: &str| {
        shown.settle();
        let shaders = &shown.cx.draw_shaders.shaders;
        late.extend(shaders[known..].iter().map(|s| format!("{what}: {}", s.debug_id)));
        known = shaders.len();
    };
    let wave = |sequence| {
        let mut wave = crate::plot::test_waveform(sequence);
        wave.timed_samples = Some(true);
        Some(Arc::new(wave))
    };
    let frames = [wave(1), wave(1), None, None];
    shown.s().accept_snapshot(Arc::new(Snapshot { setup: Default::default(), ethernet_ip: None, trigger: None, status: String::new(), frame: None, frames,
        active_channel: Some(Channel::Ch1), channel_enabled: Some([true, true, false, false]) }));
    look(&mut shown, "signals");
    for space in Space::ALL {
        shown.s().set_space(space);
        shown.s().dirty = true;
        look(&mut shown, &format!("{space:?}"));
        for kind in CardKind::ALL {
            for _ in 0..2 {
                shown.s().toggle_card(kind);
                look(&mut shown, &format!("{space:?} {kind:?}"));
            }
        }
    }
    shown.s().set_space(Space::Focus);
    for mode in RenderMode::ALL {
        for ch in [Channel::Ch1, Channel::Ch2] { shown.s().set_preset(ch, Preset::Wave(mode)); }
        look(&mut shown, mode.name());
    }
    shown.s().set_preset(Channel::Ch1, Preset::Meter);
    look(&mut shown, "meter");
    shown.s().set_focus(false);
    look(&mut shown, "Settings");
    for page in [Page::Channel(Channel::Ch1), Page::Logic, Page::Usb, Page::Trigger, Page::System, Page::Views] {
        shown.app.show_settings_tab(page);
        look(&mut shown, "a settings page");
    }
    shown.s().set_focus(true);
    shown.s().usb_channel(true);
    look(&mut shown, "USB");
    shown.s().usb_channel(false);
    shown.s().audio.open = true;
    look(&mut shown, "Audio");
    shown.s().audio.open = false;
    shown.s().set_ui_mode(UiMode::Touch).unwrap();
    look(&mut shown, "Touch");
    assert_eq!(late, Vec::<String>::new());
}

#[test]
fn the_mouse_moves_cards_bars_and_cursors() {
    let mut shown = Shown::new();
    let room = shown.app.card_room().all;
    let grip = |shown: &Shown| shown.app.panel.widget(&shown.cx, ids!(dk_lens.dk_grip)).area().rect(&shown.cx).center();
    let from = grip(&shown);
    shown.drag(from, from - dvec2(300., 200.));
    let place = shown.app.card_place(&mut shown.cx, CardKind::Lens);
    let moved = grip(&shown) - from;
    assert!((moved.x + 300.).abs() <= 1. && (moved.y + 200.).abs() <= 1., "{moved:?}");
    let corner = place.pos + place.size;
    shown.drag(corner - dvec2(6., 6.), corner + dvec2(44., 24.));
    let grown = shown.app.card_place(&mut shown.cx, CardKind::Lens);
    assert!((grown.size.x - place.size.x - 50.).abs() <= 1. && (grown.size.y - place.size.y - 30.).abs() <= 1., "{grown:?}");
    let at = grip(&shown);
    shown.drag(at, dvec2(-500., -500.));
    assert_eq!(shown.app.card_place(&mut shown.cx, CardKind::Lens).pos, room.pos);
    // Another workspace has its own cards, and this one finds its own again.
    shown.click(&[id!(dk_space), id!(dk4)]);
    assert!(!shown.s().desk.card(CardKind::Lens).open);
    for i in 0..2 {
        let bar = shown.app.bench.plan.bars[i];
        let middle = bar.rect.center();
        // Beside the crossing, where only this bar lies.
        let start = if bar.upright { dvec2(middle.x, bar.rect.pos.y + 60.) } else { dvec2(bar.rect.pos.x + 60., middle.y) };
        shown.drag(start, start + dvec2(70., 70.));
        let to = shown.app.bench.plan.bars[i].rect.center() - middle;
        assert!((if bar.upright { to.x } else { to.y } - 70.).abs() <= 2., "{to:?}");
    }
    shown.click(&[id!(dk_space), id!(dk0)]);
    assert_eq!(shown.app.card_place(&mut shown.cx, CardKind::Lens).pos, room.pos);
}

#[test]
fn cards_leave_the_usb_pane_free_until_one_is_dragged_there() {
    let mut shown = Shown::new();
    let place = |shown: &mut Shown, kind| shown.app.card_place(&mut shown.cx, kind);
    let usb = |shown: &Shown| shown.app.panel.widget(&shown.cx, ids!(usb_gadget_workspace)).area().rect(&shown.cx);
    let clear = |shown: &mut Shown| {
        let pane = usb(shown);
        assert!(pane.size.x > 400. && pane.size.y > 400., "{pane:?}");
        for kind in CardKind::ALL {
            let card = place(shown, kind);
            assert!(card.pos.x + card.size.x <= pane.pos.x || card.pos.y + card.size.y <= pane.pos.y, "{kind:?} {card:?} {pane:?}");
        }
    };
    let before = CardKind::ALL.map(|kind| place(&mut shown, kind));
    shown.s().usb_channel(true);
    shown.settle();
    assert!(shown.s().desk.card(CardKind::Lens).open && shown.s().desk.card(CardKind::Measure).open);
    clear(&mut shown);
    let (lens, stage) = (place(&mut shown, CardKind::Lens), shown.app.scope_stage.unwrap());
    assert!(lens.pos.y + lens.size.y <= stage.pos.y + stage.size.y - 2. * usb_strip::HEIGHT, "{lens:?}");
    shown.s().channel_layout = ChannelLayout::Rows;
    shown.s().dirty = true;
    shown.settle();
    clear(&mut shown);
    shown.s().channel_layout = ChannelLayout::Overlay;
    shown.s().usb_channel(false);
    shown.settle();
    assert_eq!(CardKind::ALL.map(|kind| place(&mut shown, kind)), before);
    shown.s().usb_channel(true);
    shown.settle();
    let at = shown.app.panel.widget(&shown.cx, ids!(dk_measure.dk_grip)).area().rect(&shown.cx).center();
    let from = place(&mut shown, CardKind::Measure).pos;
    shown.drag(at, at + dvec2(300., 200.));
    let to = place(&mut shown, CardKind::Measure).pos - from;
    assert!((to.x - 300.).abs() <= 1. && (to.y - 200.).abs() <= 1., "{to:?}");
    shown.drag(at + dvec2(300., 200.), at);
    assert_eq!(place(&mut shown, CardKind::Measure).pos, from);
}

#[test]
fn a_history_in_perspective_turns_and_its_cursors_keep_its_time_axis() {
    let mut shown = Shown::new();
    let mut frames: crate::record_history::Frames = Default::default();
    frames[1] = Some(Arc::new(crate::plot::test_waveform(1)));
    let setup = crate::capture::InputSetup { horizontal: Some((0.004, 0.003)), ..Default::default() };
    let s = shown.s();
    s.snapshot = Some(Arc::new(Snapshot { setup, ethernet_ip: None, trigger: None, status: String::new(), frame: None, frames,
        active_channel: Some(Channel::Ch2), channel_enabled: Some([false, true, false, false]) }));
    s.desk.times.on = true;
    s.desk.times.at = Some([-0.007, 0.013]);
    shown.click(&[id!(dk_space), id!(dk3)]);
    let whole = shown.app.bench.plan.panes.iter().find(|(_, show)| matches!(show, Show::View(RenderMode::Surface, _))).unwrap().0;
    let front = |shown: &mut Shown| shown.app.surface_scene(&mut shown.cx).panes.into_iter().find(|pane| whole.contains(pane.rect.center())).unwrap();
    let before = front(&mut shown);
    assert!(before.rect.size.x < 0.95 * whole.size.x && before.rect.is_inside_of(whole), "{before:?} {whole:?}");
    // A drag on the picture leaves the view alone.
    let at = dvec2(before.x(0.003), whole.center().y);
    shown.drag(at, at + dvec2(60., 40.));
    assert_eq!(front(&mut shown).rect, before.rect);
    // One on the gizmo below the header turns it, and leaves the scope's settings and the cursors alone.
    let at = dvec2(whole.pos.x + whole.size.x - 36., whole.pos.y + HEAD + 66.);
    shown.drag(at, at + dvec2(-60., 40.));
    let turned = front(&mut shown);
    assert!(turned.rect != before.rect && shown.app.bench.hold.is_none(), "{turned:?}");
    assert_eq!(shown.s().desk.times.at, Some([-0.007, 0.013]));
    // On its line a cursor moves along the turned axis.
    let at = dvec2(turned.x(-0.007), turned.rect.center().y);
    shown.drag(at, dvec2(turned.x(-0.002), at.y));
    let [first, second] = shown.s().desk.times.at.unwrap();
    assert!((first + 0.002).abs() < 1e-4 && second == 0.013, "{first} {second}");
}

#[test]
fn a_card_stays_in_its_room_and_at_the_side_it_was_put() {
    let room = Rect { pos: dvec2(10., 60.), size: dvec2(1000., 600.) };
    let mut card = Card { open: true, at: dvec2(0., 0.), size: dvec2(300., 200.), over_usb: false };
    card.move_to(room, dvec2(400., 300.));
    assert_eq!(card.rect(room).pos, dvec2(400., 300.));
    card.move_to(room, dvec2(5000., 452.));
    assert_eq!(card.rect(room).pos, dvec2(710., 460.));
    // A smaller canvas moves it with its side.
    let small = Rect { size: dvec2(560., 600.), ..room };
    assert_eq!(card.rect(small).pos.x + 300., 570.);
    card.resize(room, dvec2(0., 0.), dvec2(280., 160.));
    assert_eq!((card.size, card.rect(room).pos), (dvec2(280., 160.), dvec2(710., 460.)));
    card.resize(room, dvec2(9000., 9000.), dvec2(280., 160.));
    assert_eq!((card.size, card.rect(room).pos), (dvec2(300., 200.), dvec2(710., 460.)));
}

#[test]
fn every_workspace_fills_the_canvas_without_overlaps() {
    let canvas = Rect { pos: dvec2(0., 42.), size: dvec2(1440., 832.) };
    let mut desk = Desk { on: true, ..Desk::default() };
    for space in Space::ALL {
        desk.space = space;
        for (channels, math, usb) in [([true; 4], true, false), ([true, true, false, false], false, false), ([false, true, false, false], true, false), ([false; 4], false, false), ([true; 4], true, true)] {
            for _ in 0..2 {
                let plan = desk.lay_out(canvas, channels, math, usb);
                let parts: Vec<Rect> = plan.scene.into_iter().chain(plan.panes.iter().map(|p| p.0)).chain(plan.packets).collect();
                assert!(!usb || plan.scene.is_some(), "the USB device lies in the scope's pane");
                let area: f64 = parts.iter().chain(plan.bars.iter().map(|b| &b.rect)).map(|r| r.size.x * r.size.y).sum();
                // Two bars of a workspace may cross once.
                assert!((area - 1440. * 832.).abs() <= GAP * GAP + 1., "{space:?} {area}");
                for (i, a) in parts.iter().enumerate() {
                    assert!(a.pos.x >= 0. && a.pos.y >= 42. && a.pos.x + a.size.x <= 1440. && a.pos.y + a.size.y <= 874., "{space:?} {a:?}");
                    for b in &parts[..i] {
                        let (from, to) = (dvec2(a.pos.x.max(b.pos.x), a.pos.y.max(b.pos.y)), dvec2((a.pos.x + a.size.x).min(b.pos.x + b.size.x), (a.pos.y + a.size.y).min(b.pos.y + b.size.y)));
                        assert!(to.x <= from.x || to.y <= from.y, "{space:?} {a:?} {b:?}");
                    }
                }
                // Far beyond the end a bar still leaves both panes room.
                for bar in plan.bars { desk.drag_bar(bar, 1e6); }
            }
        }
    }
}

/// Two decoded lines, 1 ms after the trigger.
fn two_lines() -> Arc<crate::bus_record::Record> {
    let mut config = crate::bus_decode::Config::new(Protocol::Uart);
    config.set("baud", 200_000).unwrap();
    Arc::new(crate::bus_measure::tests::record(config, crate::serial_ascii::tests::uart(b"boot\r\nready\r\n", &[]), 1e-6))
}

#[test]
fn the_text_card_moves_grows_and_finds_its_lines_in_both_layouts() {
    let mut shown = Shown::new();
    let record = two_lines();
    shown.s().bus.table = Some(record.clone());
    shown.click(ids!(dk_t_ascii));
    let place = |shown: &Shown, id: LiveId| shown.app.panel.widget(&shown.cx, &[id]).area().rect(&shown.cx);
    for (card, desktop) in [(id!(dk_ascii), true), (id!(ascii_card), false)] {
        if !desktop {
            shown.s().set_ui_mode(UiMode::Touch).unwrap();
            shown.settle();
            assert!(!shown.s().ascii_open(), "each layout has its own card");
            shown.s().toggle_ascii();
            shown.settle();
            shown.settle();
        }
        assert_eq!(shown.s().ascii.shown().len(), 2);
        let before = place(&shown, card);
        let grip = shown.app.panel.widget(&shown.cx, &[card, id!(dk_grip)]).area().rect(&shown.cx).center();
        shown.drag(grip, grip - dvec2(60., 120.));
        let moved = place(&shown, card);
        assert!((moved.pos - before.pos + dvec2(60., 120.)).length() < 2. && moved.size == before.size, "{before:?} {moved:?}");
        let corner = moved.pos + moved.size - dvec2(6., 6.);
        shown.drag(corner, corner + dvec2(50., 40.));
        let grown = place(&shown, card);
        assert!((grown.pos - moved.pos).length() < 2. && (grown.size - moved.size - dvec2(50., 40.)).length() < 2., "{moved:?} {grown:?}");
        // It stays in the window, however far the finger goes.
        let grip = shown.app.panel.widget(&shown.cx, &[card, id!(dk_grip)]).area().rect(&shown.cx).center();
        shown.drag(grip, dvec2(5000., 5000.));
        let end = place(&shown, card);
        assert!(end.pos.x + end.size.x <= 1440. && end.pos.y + end.size.y <= 900.);
        assert!(!shown.app.pane_accepts_input(&mut shown.cx, end.center()) || desktop && !shown.app.bench_accepts(&mut shown.cx, end.center()));

        for key in [id!(as_hex), id!(as_escaped), id!(as_times), id!(as_pause), id!(as_clear)] { shown.click(&[card, key]); }
        let view = &shown.s().ascii;
        assert_eq!((view.look.mode, view.look.times, view.paused(), view.shown().len()), (crate::serial_ascii::Mode::Escaped, !desktop, true, 0));
        shown.click(&[card, id!(as_pause)]);
        shown.click(&[card, id!(as_escaped)]);
        // The next record. A tap on its last line puts the time cursors at both ends of it.
        let next = two_lines();
        shown.s().bus.table = Some(next.clone());
        shown.settle();
        let text = shown.app.panel.widget(&shown.cx, &[card, id!(as_lines)]).area().rect(&shown.cx);
        shown.time += 1.;
        tap(&mut shown.cx, &mut shown.app, shown.time, text.pos + dvec2(80., if desktop { 25. } else { 31. }));
        shown.settle();
        let s = shown.s();
        let line = s.ascii.shown().line(s.ascii.chosen.expect("a line is chosen")).unwrap().clone();
        let event = line.place.unwrap().event;
        assert_eq!((next.events()[event].value, s.bus.selected), (Some(u64::from(b'r')), event));
        let at = [line.time, line.end];
        assert!(if desktop { s.desk.times == Pair { on: true, at: Some(at) } } else { s.cursors.mode_name() == "time" && s.cursors.screen_positions().times == [Some(at); 4] });
        shown.click(&[card, id!(dk_close)]);
        assert!(!shown.s().ascii_open());
    }
}
