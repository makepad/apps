use super::*;
use crate::wifi_host::mock::Mock;
use std::rc::Rc;

/// The page's state over a mock, which the test keeps a hand on.
struct Shared(Rc<Mock>);
impl crate::wifi_host::Calls for Shared {
    fn status(&self, out: &mut [u8]) -> isize { self.0.status(out) }
    fn scan(&self) -> i32 { self.0.scan() }
    fn connect(&self, ssid: &[u8], passphrase: &[u8], save: bool) -> i32 { self.0.connect(ssid, passphrase, save) }
    fn disconnect(&self) -> i32 { self.0.disconnect() }
    fn forget(&self, ssid: &[u8]) -> i32 { self.0.forget(ssid) }
}

fn panel(scene: &str) -> (Panel, Rc<Mock>) {
    let mock = Rc::new(Mock::scene(scene).unwrap());
    let mut p = Panel { port: Some(Port::new(Box::new(Shared(mock.clone())))), sought: true, ..Default::default() };
    read(&mut p);
    (p, mock)
}
fn read(p: &mut Panel) { p.next = None; p.poll(Instant::now()); }
fn tap(p: &mut Panel, ssid: &str) { let i = p.networks().iter().position(|n| n.ssid == ssid).unwrap(); p.choose(i); }
fn type_text(p: &mut Panel, text: &str) {
    for c in text.chars() {
        let layer = p.entry.as_ref().unwrap().layer;
        let key = layer.keys().iter().position(|k| *k as char == c).unwrap();
        assert!(p.type_key(KEYS[key]));
    }
}

#[test]
fn a_status_is_read_at_most_every_400_ms() {
    let (mut p, mock) = panel("ready");
    let now = Instant::now();
    p.next = None;
    let before = mock.reads.get();
    for ms in 0..2000 { p.poll(now + Duration::from_millis(ms)); }
    assert_eq!(mock.reads.get() - before, 5);
}

#[test]
fn every_state_has_a_subtitle_and_says_what_to_do() {
    for (scene, subtitle, headline) in [("no_adapter", "No USB adapter", "No Wi-Fi adapter"), ("unsupported", "Unsupported adapter", "Adapter not supported"),
        ("missing_firmware", "Missing firmware", "Missing firmware"), ("missing_phy", "Missing PHY profile", "Missing PHY profile"),
        ("ready", "Ready", "Ready"), ("ethernet", "Ethernet active", "Ready"), ("connected", "Connected · Workshop", "Connected to Workshop"),
        ("both", "Connected · Workshop", "Connected to Workshop"),
        ("error", "Adapter fault", "Adapter fault")] {
        let (p, _) = panel(scene);
        let (title, detail) = describe(p.status.as_ref().unwrap());
        assert_eq!((p.subtitle().as_str(), title.as_str()), (subtitle, headline));
        assert!(!detail.is_empty());
    }
    let shown = |scene: &str| {
        let s = panel(scene).0.status.unwrap();
        (s.uplink, s.ipv4.clone(), s.eth_ipv4.clone(), describe(&s).1)
    };
    assert_eq!(shown("both"), (Uplink::Both, "192.0.2.7".into(), "198.51.100.7".into(), "Ethernet and Wi-Fi both carry the scope's traffic.".into()));
    assert_eq!(shown("connected"), (Uplink::Wifi, "192.0.2.7".into(), String::new(), "Wi-Fi carries the scope's traffic.".into()));
    assert!(Mock::scene("asleep").is_none());
    assert_eq!(Panel::default().subtitle(), "USB adapter");
}

#[test]
fn scan_connect_disconnect_and_forget_go_through_the_radio() {
    let (mut p, mock) = panel("ready");
    p.click(id!(wifi_scan));
    read(&mut p);
    assert_eq!(p.state(), Some(State::Scanning));
    for _ in 0..3 { read(&mut p); }
    assert_eq!(p.state(), Some(State::Ready));
    // A saved network takes one tap on Connect, and an open one too.
    for ssid in ["Workshop", "Lab guest"] {
        tap(&mut p, ssid);
        assert!(p.entry.is_none());
        p.click(id!(wifi_connect));
        read(&mut p);
        assert_eq!(p.state(), Some(State::Connecting));
        assert_eq!(*mock.asked.borrow(), Some((ssid.to_owned(), 0, true)));
        for _ in 0..3 { read(&mut p); }
        assert!(p.state() == Some(State::Connected) && p.chosen().unwrap().connected);
    }
    p.click(id!(wifi_disconnect));
    read(&mut p);
    assert_eq!(p.state(), Some(State::Ready));
    // A saved network that is not in range can go as well.
    for ssid in ["Workshop", "Field van"] {
        tap(&mut p, ssid);
        p.click(id!(wifi_forget));
        read(&mut p);
        assert!(!p.networks().iter().any(|n| n.ssid == ssid && n.saved));
    }
    let (mut p, _) = panel("no_adapter");
    p.click(id!(wifi_scan));
    assert_eq!(p.note, Refusal::NoRadio.describe());
}

#[test]
fn a_new_network_asks_for_its_password_and_an_unsupported_one_says_so() {
    let (mut p, mock) = panel("ready");
    tap(&mut p, "Office");
    assert!(p.entry.is_none() && p.note == Refusal::Unsupported.describe());
    p.click(id!(wifi_connect));
    assert!(mock.asked.borrow().is_none());
    tap(&mut p, "Bench 2");
    type_text(&mut p, "secret1".trim_end_matches('1'));
    p.click(id!(wifi_join));
    assert!(p.entry.as_ref().unwrap().note == Refusal::BadPassphrase.describe() && mock.asked.borrow().is_none());
    type_text(&mut p, "xy");
    p.click(id!(wifi_save));
    p.click(id!(wifi_join));
    assert!(p.entry.is_none());
    assert_eq!(*mock.asked.borrow(), Some(("Bench 2".into(), 8, false)));
    // A saved one keeps its password until another is typed.
    tap(&mut p, "Upstairs");
    assert!(p.entry.is_none());
    p.click(id!(wifi_change));
    assert!(p.entry.is_some());
    p.click(id!(wifi_cancel));
    assert!(p.entry.is_none());
}

#[test]
fn the_keyboard_types_every_character_a_password_can_have() {
    let mut all: Vec<u8> = [Layer::Lower, Layer::Caps, Layer::Digits, Layer::Symbols].iter().flat_map(|l| l.keys()).copied().chain([b' ']).collect();
    all.sort_unstable();
    all.dedup();
    assert_eq!(all, (b' '..=b'~').collect::<Vec<_>>());
    let (mut p, _) = panel("ready");
    tap(&mut p, "Bench 2");
    p.click(id!(wifi_shift));
    type_text(&mut p, "A");
    type_text(&mut p, "b");
    for _ in 0..2 { p.click(id!(wifi_shift)); }
    type_text(&mut p, "CD");
    p.click(id!(wifi_layer));
    type_text(&mut p, "1");
    p.click(id!(wifi_shift));
    type_text(&mut p, "#");
    p.click(id!(wifi_layer));
    p.click(id!(wifi_space));
    type_text(&mut p, "e");
    let entry = p.entry.as_ref().unwrap();
    assert_eq!((entry.text.text(), entry.visible(3).as_str()), ("AbCD1# e", "•••"));
    p.click(id!(wifi_backspace));
    p.click(id!(wifi_show));
    assert_eq!(p.entry.as_ref().unwrap().visible(3), "1# ");
    assert!(crate::device_key::revealed());
    p.click(id!(wifi_clear));
    assert_eq!(p.entry.as_ref().unwrap().text.len(), 0);
}

#[test]
fn the_page_types_from_a_real_keyboard_and_forgets_the_password_when_it_closes() {
    let (mut cx, mut app) = panels::panel_app();
    let (wifi, mock) = panel("ready");
    inst(&mut cx).wifi = wifi;
    inst(&mut cx).set_focus(false);
    app.select_settings_page(&mut cx, Page::System);
    app.tick(&mut cx, true);
    let text = |cx: &Cx, app: &App, id: LiveId| app.panel.widget(cx, &[id]).text();
    assert!(app.panel.widget(&cx, ids!(wifi_tile)).visible());
    assert_eq!(text(&cx, &app, id!(tool_wifi)), "Ready");
    app.open_system_page(&mut cx, SystemPage::Wifi);
    app.tick(&mut cx, true);
    assert_eq!(app.settings_below(inst(&mut cx)), Some(("System", "Wi-Fi")));
    assert!(app.panel.widget(&cx, ids!(wifi_panel)).visible() && !app.panel.widget(&cx, ids!(system_setup)).visible());
    let rows = app.panel.view(&cx, ids!(wifi_list)).borrow().unwrap().children.len();
    assert_eq!(rows, inst(&mut cx).wifi.networks().len());
    tap(&mut inst(&mut cx).wifi, "Bench 2");
    let key = |code| Event::KeyDown(KeyEvent { key_code: code, ..Default::default() });
    let typed = |text: &str| Event::TextInput(TextInputEvent { input: text.into(), ..Default::default() });
    // H and Escape leave the scope's settings elsewhere; here they belong to the field.
    for event in [key(KeyCode::KeyH), typed("Hé"), typed("ello wor\n"), key(KeyCode::Backspace), typed("rld")] { assert!(app.wifi_key_event(&mut cx, &event)); }
    app.wifi_click(&mut cx, id!(wifi_show));
    app.tick(&mut cx, true);
    assert_eq!(text(&cx, &app, id!(wifi_typed)), "Hello world");
    assert!(app.panel.widget(&cx, ids!(wifi_entry)).visible() && !app.panel.widget(&cx, ids!(wifi_list_card)).visible());
    inst(&mut cx).set_focus(true);
    app.tick_wifi(&mut cx);
    assert!(inst(&mut cx).wifi.entry.is_none() && text(&cx, &app, id!(wifi_typed)).is_empty());
    // With the settings closed nothing asks the radio, and keys do what they always did.
    let reads = mock.reads.get();
    inst(&mut cx).wifi.next = None;
    app.tick_wifi(&mut cx);
    assert_eq!(mock.reads.get(), reads);
    assert!(!app.wifi_key_event(&mut cx, &key(KeyCode::KeyH)));
    // Return connects.
    inst(&mut cx).set_focus(false);
    tap(&mut inst(&mut cx).wifi, "Bench 2");
    assert!(app.wifi_key_event(&mut cx, &typed("password")) && app.wifi_key_event(&mut cx, &key(KeyCode::ReturnKey)));
    assert_eq!(*mock.asked.borrow(), Some(("Bench 2".into(), 8, true)));
    assert!(app.settings_back(&mut cx) && app.appearance_page == SystemPage::System);
}

#[test]
fn the_tile_and_both_addresses_show_without_waiting_for_a_tick() {
    let (mut cx, mut app) = panels::panel_app();
    inst(&mut cx).set_focus(false);
    app.select_settings_page(&mut cx, Page::System);
    app.load_visible_panels(&mut cx);
    app.show_wifi_tile(&mut cx);
    assert!(inst(&mut cx).wifi.sought);
    let mock = Rc::new(Mock::scene("both").unwrap());
    inst(&mut cx).wifi = Panel { port: Some(Port::new(Box::new(Shared(mock)))), sought: true, ..Default::default() };
    app.show_wifi_tile(&mut cx);
    let text = |cx: &Cx, app: &App, id: LiveId| app.panel.widget(cx, &[id]).text();
    assert!(app.panel.widget(&cx, ids!(wifi_tile)).visible());
    assert_eq!(text(&cx, &app, id!(tool_wifi)), "Connected · Workshop");
    app.open_system_page(&mut cx, SystemPage::Wifi);
    app.tick(&mut cx, true);
    assert!(app.panel.widget(&cx, ids!(wifi_eth_row)).visible() && app.panel.widget(&cx, ids!(wifi_ip_row)).visible());
    assert_eq!((text(&cx, &app, id!(wifi_eth)), text(&cx, &app, id!(wifi_ip))), ("198.51.100.7".into(), "192.0.2.7".into()));
    assert_eq!(text(&cx, &app, id!(wifi_uplink)), "Uplink: Ethernet + Wi-Fi");
    // Ethernet's address stays when the adapter goes.
    inst(&mut cx).wifi = panel("ethernet").0;
    app.tick(&mut cx, true);
    assert_eq!((text(&cx, &app, id!(wifi_eth)), text(&cx, &app, id!(wifi_ip))), ("198.51.100.7".into(), "—".into()));
}

#[test]
fn a_scope_without_wifi_has_no_tile() {
    let (mut cx, mut app) = panels::panel_app();
    inst(&mut cx).wifi.sought = true;
    inst(&mut cx).set_focus(false);
    app.select_settings_page(&mut cx, Page::System);
    app.tick(&mut cx, true);
    assert!(!app.panel.widget(&cx, ids!(wifi_tile)).visible());
}

#[test]
fn names_from_the_air_stay_on_one_line() {
    assert_eq!((shown_name("a\nb\u{1b}"), shown_name("")), ("a\u{fffd}b\u{fffd}".into(), "Hidden network".into()));
    assert_eq!([None, Some(-90), Some(-70), Some(-60), Some(-40)].map(signal_bars), [0, 1, 2, 3, 4]);
    assert_eq!(dbm(-51), "−51 dBm");
}
