//! System -> Wi-Fi: the state of the USB adapter, the networks in range, and a keyboard for a
//! network's password. The system does the work; this page asks for it and shows what came of it.
use super::*;
use crate::display_appearance::Page as SystemPage;
use crate::wifi_host::{band_of, Network, Passphrase, Port, Refusal, Security, State, Status, Uplink, PASSPHRASE_MAX};
#[cfg(not(target_arch = "wasm32"))]
use crate::device_key::OnScreen;
/// A browser's page has no port, so no password either.
#[cfg(target_arch = "wasm32")]
struct OnScreen;
#[cfg(target_arch = "wasm32")]
impl OnScreen { fn new() -> Self { Self } }

const POLL: Duration = Duration::from_millis(400);
const HARDWARE: &str = "a TP-Link Archer T3U, or another with the RTL8822BU chip";

const KEYS: [LiveId; 26] = [
    id!(wifi_k0), id!(wifi_k1), id!(wifi_k2), id!(wifi_k3), id!(wifi_k4), id!(wifi_k5), id!(wifi_k6), id!(wifi_k7), id!(wifi_k8),
    id!(wifi_k9), id!(wifi_k10), id!(wifi_k11), id!(wifi_k12), id!(wifi_k13), id!(wifi_k14), id!(wifi_k15), id!(wifi_k16), id!(wifi_k17),
    id!(wifi_k18), id!(wifi_k19), id!(wifi_k20), id!(wifi_k21), id!(wifi_k22), id!(wifi_k23), id!(wifi_k24), id!(wifi_k25),
];
const BARS: [LiveId; 4] = [id!(wifi_bar1), id!(wifi_bar2), id!(wifi_bar3), id!(wifi_bar4)];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Layer {
    #[default]
    Lower,
    /// Upper case for one letter.
    Shift,
    Caps,
    Digits,
    Symbols,
}

impl Layer {
    /// What the 26 keys type, in rows of 10, 9 and 7. The layers hold all of printable ASCII.
    fn keys(self) -> &'static [u8; 26] {
        match self {
            Self::Lower => b"qwertyuiopasdfghjklzxcvbnm",
            Self::Shift | Self::Caps => b"QWERTYUIOPASDFGHJKLZXCVBNM",
            Self::Digits => b"1234567890-/:;()$&@\".,?!'_",
            Self::Symbols => b"1234567890[]{}#%^*+=\\|~<>`",
        }
    }
    fn letters(self) -> bool { matches!(self, Self::Lower | Self::Shift | Self::Caps) }
    /// The key left of the last row of letters.
    fn shifted(self) -> Self {
        match self {
            Self::Lower => Self::Shift,
            Self::Shift => Self::Caps,
            Self::Caps => Self::Lower,
            Self::Digits => Self::Symbols,
            Self::Symbols => Self::Digits,
        }
    }
}

/// The keyboard, open for one network's password.
struct Entry {
    network: Network,
    text: Passphrase,
    layer: Layer,
    /// Held while the screen shows the password itself.
    shown: Option<OnScreen>,
    save: bool,
    note: &'static str,
}

impl Entry {
    fn new(network: Network) -> Self {
        Self { network, text: Passphrase::default(), layer: Layer::Lower, shown: None, save: true, note: "" }
    }
    fn type_char(&mut self, c: char) {
        self.note = if self.text.push(c) { "" } else if self.text.len() == PASSPHRASE_MAX { "A password has at most 63 characters" }
            else { "A Wi-Fi password has only plain letters, digits and symbols" };
        if self.layer == Layer::Shift { self.layer = Layer::Lower; }
    }
    /// The last `room` characters, or as many dots.
    fn visible(&self, room: usize) -> String {
        let text = self.text.text();
        let tail = &text[text.len().saturating_sub(room)..];
        if self.shown.is_some() { tail.into() } else { "•".repeat(tail.len()) }
    }
}

#[derive(Default)]
pub(super) struct Panel {
    port: Option<Port>,
    /// Whether the system was asked for its port. It has one or not for the whole run.
    sought: bool,
    status: Option<Status>,
    fault: Option<Refusal>,
    next: Option<Instant>,
    selected: Option<(String, Security)>,
    entry: Option<Entry>,
    note: &'static str,
}

impl Panel {
    fn seek(&mut self) {
        if !std::mem::replace(&mut self.sought, true) { self.port = Port::find(); }
    }

    /// Reads the status when it is time to; whether the page has something new to show.
    fn poll(&mut self, now: Instant) -> bool {
        let Some(port) = &mut self.port else { return false; };
        if self.next.is_some_and(|at| now < at) { return false; }
        self.next = Some(now + POLL);
        let fault = match port.poll() {
            Ok(None) => None,
            Ok(Some(status)) => { self.status = Some(status); self.fault = None; return true; }
            Err(why) => Some(why),
        };
        std::mem::replace(&mut self.fault, fault) != fault
    }

    /// The page closes: nothing typed or chosen on it stays. Whether there was anything.
    fn leave(&mut self) -> bool {
        self.note = "";
        self.selected.take().is_some() | self.entry.take().is_some()
    }

    fn state(&self) -> Option<State> { self.status.as_ref().filter(|_| self.fault.is_none()).map(|s| s.state) }
    fn networks(&self) -> &[Network] { self.status.as_ref().map_or(&[], |s| &s.networks) }

    fn chosen(&self) -> Option<&Network> {
        let (ssid, security) = self.selected.as_ref()?;
        self.networks().iter().find(|n| n.ssid == *ssid && n.security == *security)
    }

    /// The words under the tool's name on the System page.
    fn subtitle(&self) -> String {
        let Some(s) = self.status.as_ref().filter(|_| self.fault.is_none()) else { return "USB adapter".into(); };
        match s.state {
            State::NoAdapter => "No USB adapter".into(),
            State::UnsupportedHw => "Unsupported adapter".into(),
            State::MissingFirmware => "Missing firmware".into(),
            State::MissingPhyProfile => "Missing PHY profile".into(),
            State::Connected => format!("Connected · {}", shown_name(&s.ssid)),
            State::Connecting => "Connecting…".into(),
            State::Scanning => "Scanning…".into(),
            State::Error => "Adapter fault".into(),
            State::Ready if s.uplink == Uplink::Ethernet => "Ethernet active".into(),
            State::Ready => "Ready".into(),
        }
    }

    fn request(&mut self, ask: impl FnOnce(&Port) -> Result<(), Refusal>) -> Result<(), Refusal> {
        let result = self.port.as_ref().map_or(Err(Refusal::NoRadio), ask);
        self.note = result.err().map_or("", Refusal::describe);
        self.next = None;
        result
    }

    /// A tap on a network. One that needs a password and has none opens the keyboard.
    fn choose(&mut self, index: usize) {
        let Some(network) = self.networks().get(index).cloned() else { return; };
        self.selected = Some((network.ssid.clone(), network.security));
        self.note = match network.security {
            Security::Unsupported => Refusal::Unsupported.describe(),
            Security::Unheard if self.state().is_some_and(State::is_operational) => Refusal::OutOfRange.describe(),
            _ => "",
        };
        if network.security.takes_passphrase() && !network.saved && !network.connected { self.entry = Some(Entry::new(network)); }
    }

    fn connect(&mut self) {
        let Some(network) = self.chosen().cloned() else { return; };
        if network.security.takes_passphrase() && !network.saved { self.entry = Some(Entry::new(network)); }
        else { let _ = self.request(|port| port.connect(&network, None, true)); }
    }

    fn change_password(&mut self) {
        if let Some(network) = self.chosen().filter(|n| n.security.takes_passphrase()).cloned() { self.entry = Some(Entry::new(network)); }
    }

    fn forget(&mut self) {
        let Some(ssid) = self.chosen().filter(|n| n.saved).map(|n| n.ssid.clone()) else { return; };
        let _ = self.request(|port| port.forget(&ssid));
    }

    /// Joins with the password typed. It is wiped once the system has it.
    fn join(&mut self) {
        let Some(mut entry) = self.entry.take() else { return; };
        if let Err(why) = self.request(|port| port.connect(&entry.network, Some(&entry.text), entry.save)) {
            entry.note = why.describe();
            self.entry = Some(entry);
        }
    }

    /// A tap on the keyboard; whether it was one.
    fn type_key(&mut self, id: LiveId) -> bool {
        let Some(entry) = &mut self.entry else { return false; };
        match id {
            id!(wifi_space) => entry.type_char(' '),
            id!(wifi_backspace) => entry.text.pop(),
            id!(wifi_clear) => entry.text.clear(),
            id!(wifi_shift) => entry.layer = entry.layer.shifted(),
            id!(wifi_layer) => entry.layer = if entry.layer.letters() { Layer::Digits } else { Layer::Lower },
            id!(wifi_show) => entry.shown = if entry.shown.is_none() { Some(OnScreen::new()) } else { None },
            id!(wifi_save) => entry.save = !entry.save,
            id!(wifi_cancel) => self.entry = None,
            id!(wifi_join) => self.join(),
            _ => {
                let Some(key) = KEYS.iter().position(|key| *key == id) else { return false; };
                entry.type_char(entry.layer.keys()[key] as char);
            }
        }
        true
    }

    fn click(&mut self, id: LiveId) -> bool {
        match id {
            id!(wifi_scan) => _ = self.request(Port::scan),
            id!(wifi_connect) => self.connect(),
            id!(wifi_disconnect) => _ = self.request(Port::disconnect),
            id!(wifi_change) => self.change_password(),
            id!(wifi_forget) => self.forget(),
            _ => return self.type_key(id),
        }
        true
    }
}

/// A name as another's radio sent it, on one line.
fn shown_name(ssid: &str) -> String {
    if ssid.is_empty() { return "Hidden network".into(); }
    ssid.chars().map(|c| if c.is_control() { '\u{fffd}' } else { c }).collect()
}

/// How a network is protected, or why that is not known.
fn protection(n: &Network, radio: bool) -> &'static str {
    if n.security == Security::Unheard && !radio { "Radio off" } else { n.security.name() }
}

fn signal_bars(rssi_dbm: Option<i32>) -> usize {
    match rssi_dbm { None => 0, Some(-55..) => 4, Some(-67..) => 3, Some(-78..) => 2, Some(_) => 1 }
}

fn dbm(rssi: i32) -> String { format!("{}{} dBm", if rssi < 0 { "−" } else { "" }, rssi.unsigned_abs()) }

/// The name of a state and what to do about it.
fn describe(s: &Status) -> (String, String) {
    match s.state {
        State::NoAdapter => ("No Wi-Fi adapter".into(), format!("Plug a supported USB Wi-Fi adapter into the scope: {HARDWARE}.")),
        State::UnsupportedHw => ("Adapter not supported".into(), format!("The scope has no driver for this adapter. Use {HARDWARE}.")),
        State::MissingFirmware => ("Missing firmware".into(), "The adapter needs its firmware. Copy the file to this path on the scope. It starts by itself.".into()),
        State::MissingPhyProfile => ("Missing PHY profile".into(),
            "The transmitter stays off without a radio profile (MPRTPHY1) for this chip cut and RFE type. Copy the file to this path on the scope.".into()),
        State::Ready => ("Ready".into(), "Choose a network to connect to.".into()),
        State::Scanning => ("Scanning…".into(), "Looking for networks in range.".into()),
        State::Connecting => (format!("Connecting to {}", shown_name(&s.ssid)), "Waiting for the network to answer.".into()),
        State::Connected => (format!("Connected to {}", shown_name(&s.ssid)), match s.uplink {
            _ if s.ipv4.is_empty() => "Waiting for an address.",
            Uplink::Both => "Ethernet and Wi-Fi both carry the scope's traffic.",
            _ => "Wi-Fi carries the scope's traffic.",
        }.into()),
        State::Error => ("Adapter fault".into(), "The scope tries again every 5 seconds. Unplug the adapter and plug it in again if this stays.".into()),
    }
}

/// Why the list is empty.
fn nothing_listed(state: Option<State>) -> &'static str {
    match state {
        Some(State::Scanning) => "Scanning…",
        Some(s) if s.is_operational() => "No networks found yet. Tap Scan.",
        _ => "Networks in range show here once the adapter works.",
    }
}

impl App {
    /// The page on screen that shows Wi-Fi: its own, or System with the tool's subtitle.
    fn wifi_page(&self, s: &Instrument) -> Option<SystemPage> {
        let covered = s.focus || s.confirm_default || s.network.open || s.replay.open || s.fra.open || s.generator_open || s.fixture.open || s.audio.open;
        (!covered && self.settings_page(s) == Page::System && matches!(self.appearance_page, SystemPage::System | SystemPage::Wifi))
            .then_some(self.appearance_page)
    }

    /// Runs on every tick. It reads the status only while a page shows it.
    pub(super) fn tick_wifi(&self, cx: &mut Cx) {
        let s = inst(cx);
        let page = self.wifi_page(s);
        if page != Some(SystemPage::Wifi) {
            let left = s.wifi.leave();
            s.dirty |= left;
            if left { self.scrub_typed(cx); }
        }
        if page.is_none() { return; }
        let s = inst(cx);
        s.wifi.seek();
        s.dirty |= s.wifi.poll(Instant::now());
    }

    /// Writes over the label's text, which can hold the password.
    fn scrub_typed(&self, cx: &mut Cx) {
        self.panel.ui(cx).text(id!(wifi_typed), "•".repeat(PASSPHRASE_MAX)).text(id!(wifi_typed), "");
    }

    pub(super) fn wifi_typing(&self, s: &Instrument) -> bool {
        s.wifi.entry.is_some() && self.wifi_page(s) == Some(SystemPage::Wifi)
    }

    /// Typing on a real keyboard. While the page asks for a password, plain keys do nothing else.
    pub(super) fn wifi_key_event(&self, cx: &mut Cx, event: &Event) -> bool {
        if !matches!(event, Event::KeyDown(_) | Event::TextInput(_)) || !self.wifi_typing(inst(cx)) { return false; }
        let p = &mut edit(cx).wifi;
        match event {
            Event::KeyDown(key) => {
                if key.modifiers.control || key.modifiers.logo { return false; }
                match key.key_code {
                    KeyCode::Backspace => _ = p.type_key(id!(wifi_backspace)),
                    KeyCode::ReturnKey | KeyCode::NumpadEnter if !key.is_repeat => p.join(),
                    KeyCode::Escape => p.entry = None,
                    _ => {}
                }
            }
            Event::TextInput(text) if text.composition.is_none() => if let Some(entry) = &mut p.entry {
                for c in text.input.chars().filter(|c| !c.is_control()) { entry.type_char(c); }
            },
            _ => {}
        }
        if p.entry.is_none() { self.scrub_typed(cx); }
        true
    }

    pub(super) fn wifi_click(&self, cx: &mut Cx, id: LiveId) {
        let p = &mut inst(cx).wifi;
        let typing = p.entry.is_some();
        if !p.click(id) { return; }
        if typing && p.entry.is_none() { self.scrub_typed(cx); }
        self.wifi_changed(cx, typing);
    }

    /// Taps on the networks. Each row has a key of the same name.
    pub(super) fn wifi_row_clicks(&self, cx: &mut Cx, actions: &Actions) {
        if self.appearance_page != SystemPage::Wifi { return; }
        let rows: Vec<_> = self.panel.view(cx, ids!(wifi_list)).borrow().map_or_else(Vec::new, |list| list.children.iter().map(|(_, row)| row.clone()).collect());
        let Some(index) = rows.iter().position(|row| row.button(cx, ids!(wifi_pick)).clicked(actions)) else { return; };
        inst(cx).wifi.choose(index);
        self.wifi_changed(cx, false);
        // On a phone the keys for the chosen network are above the list.
        if self.panel.view(cx, ids!(wifi_panel)).borrow().is_some_and(|v| v.layout.flow == Flow::Down) {
            self.panel.view(cx, ids!(system_panel)).set_scroll_pos(cx, dvec2(0., 0.));
        }
    }

    fn wifi_changed(&self, cx: &mut Cx, was_typing: bool) {
        if edit(cx).wifi.entry.is_some() && !was_typing {
            // Typing goes to this page, not to a field that had it before.
            cx.set_key_focus(Area::Empty);
            self.panel.view(cx, ids!(system_panel)).set_scroll_pos(cx, dvec2(0., 0.));
        }
    }

    pub(super) fn show_wifi_tile(&self, cx: &mut Cx) {
        let p = &mut inst(cx).wifi;
        // The page may show before its first tick.
        p.seek();
        if p.status.is_none() { p.poll(Instant::now()); }
        let subtitle = p.port.is_some().then(|| p.subtitle());
        self.panel.ui(cx).show(id!(wifi_tile), subtitle.is_some()).text(id!(tool_wifi), subtitle.unwrap_or_default());
    }

    pub(super) fn show_wifi(&self, cx: &mut Cx) {
        let narrow = self.settings_motion.window_size.x < 620.;
        let p = std::mem::take(&mut inst(cx).wifi);
        let typing = p.entry.as_ref();
        self.panel.ui(cx).show(id!(wifi_status_card), typing.is_none()).show(id!(wifi_list_card), typing.is_none()).show(id!(wifi_entry), typing.is_some());
        match typing {
            Some(entry) => self.show_wifi_entry(cx, entry, narrow),
            None => { self.show_wifi_status(cx, &p); self.show_wifi_rows(cx, &p); }
        }
        inst(cx).wifi = p;
    }

    fn show_wifi_entry(&self, cx: &mut Cx, entry: &Entry, narrow: bool) {
        let layer = entry.layer;
        let ui = &mut self.panel.ui(cx);
        for (id, key) in KEYS.into_iter().zip(layer.keys()) { ui.text(id, *key as char); }
        ui.text(id!(wifi_entry_title), format_args!("Password for {}", shown_name(&entry.network.ssid)))
            .text(id!(wifi_entry_note), if !entry.note.is_empty() { entry.note } else if narrow { "" } else { "8 to 63 characters" })
            .text(id!(wifi_typed), entry.visible(if narrow { 18 } else { PASSPHRASE_MAX }))
            .text(id!(wifi_length), format_args!("{} / {PASSPHRASE_MAX}", entry.text.len()))
            .text(id!(wifi_show), if entry.shown.is_some() { "Hide" } else { "Show" })
            .active(id!(wifi_show), entry.shown.is_some())
            .text(id!(wifi_shift), match layer { Layer::Lower | Layer::Shift => "Shift", Layer::Caps => "Caps", Layer::Digits => "#+=", Layer::Symbols => "123" })
            .active(id!(wifi_shift), matches!(layer, Layer::Shift | Layer::Caps))
            .text(id!(wifi_layer), if layer.letters() { "123" } else { "ABC" })
            .active(id!(wifi_save), entry.save)
            .enable(id!(wifi_backspace), entry.text.len() > 0)
            .enable(id!(wifi_clear), entry.text.len() > 0)
            .enable(id!(wifi_join), entry.text.is_complete());
    }

    fn show_wifi_status(&self, cx: &mut Cx, p: &Panel) {
        let ui = &mut self.panel.ui(cx);
        let state = p.state();
        let radio = state.is_some_and(State::is_operational);
        let chosen = p.chosen();
        let idle = radio && !matches!(state, Some(State::Scanning | State::Connecting));
        let joins = |n: &Network| !n.connected && !matches!(n.security, Security::Unsupported | Security::Unheard);
        ui.enable(id!(wifi_scan), idle)
            .text(id!(wifi_scan), if state == Some(State::Scanning) { "Scanning…" } else { "Scan" })
            .enable(id!(wifi_connect), radio && state != Some(State::Connecting) && chosen.is_some_and(joins))
            .enable(id!(wifi_disconnect), matches!(state, Some(State::Connected | State::Connecting)))
            .enable(id!(wifi_change), radio && chosen.is_some_and(|n| n.saved && n.security.takes_passphrase()))
            .enable(id!(wifi_forget), chosen.is_some_and(|n| n.saved));
        match chosen {
            Some(n) => ui.text(id!(wifi_choice), format_args!("Selected: {} · {}", shown_name(&n.ssid), protection(n, radio))),
            None if radio => ui.text(id!(wifi_choice), "Tap a network to select it"),
            None => ui.text(id!(wifi_choice), ""),
        };
        let Some(s) = p.status.as_ref().filter(|_| p.fault.is_none()) else {
            let why = p.fault.map_or("Asking the scope…", Refusal::describe);
            ui.text(id!(wifi_headline), "Wi-Fi").text(id!(wifi_detail), why).text(id!(wifi_uplink), "").show(id!(wifi_error), false);
            for row in [id!(wifi_eth_row), id!(wifi_ip_row), id!(wifi_signal_row), id!(wifi_adapter_row), id!(wifi_chip_row), id!(wifi_file_row)] { ui.show(row, false); }
            return;
        };
        let (headline, detail) = describe(s);
        let error = if p.note.is_empty() { s.error.as_str() } else { p.note };
        let linked = matches!(s.state, State::Connected | State::Connecting);
        let signal = [s.rssi_dbm.map(dbm), s.channel.map(|c| format!("{} · ch {c}", band_of(c)))].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let chip = [(!s.chip_cut.is_empty()).then(|| format!("Cut {}", s.chip_cut)), s.rfe_type.map(|t| format!("RFE type {t}"))].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let file = match s.state { State::MissingFirmware => &s.fw_path, State::MissingPhyProfile => &s.phy_path, _ => "" };
        ui.text(id!(wifi_headline), headline)
            .text(id!(wifi_detail), detail)
            .text_or_hide(id!(wifi_error), (!error.is_empty()).then(|| shown_name(error)))
            .text(id!(wifi_uplink), match s.uplink { Uplink::Both => "Uplink: Ethernet + Wi-Fi", Uplink::Ethernet => "Uplink: Ethernet", Uplink::Wifi => "Uplink: Wi-Fi", Uplink::None => "Uplink: None" })
            .show(id!(wifi_eth_row), !s.eth_ipv4.is_empty()).text(id!(wifi_eth), &s.eth_ipv4)
            .show(id!(wifi_ip_row), radio).text(id!(wifi_ip), if s.ipv4.is_empty() { "—" } else { &s.ipv4 })
            .show(id!(wifi_signal_row), linked && !signal.is_empty()).text(id!(wifi_signal), signal)
            .show(id!(wifi_adapter_row), !s.vid.is_empty()).text(id!(wifi_adapter), format_args!("{}:{}", s.vid, s.pid))
            .show(id!(wifi_chip_row), !chip.is_empty()).text(id!(wifi_chip), chip)
            .show(id!(wifi_file_row), !file.is_empty()).text(id!(wifi_file), file);
    }

    fn show_wifi_rows(&self, cx: &mut Cx, p: &Panel) {
        let networks = p.networks();
        let state = p.state();
        let heard = networks.iter().filter(|n| n.security != Security::Unheard).count();
        self.panel.ui(cx).show(id!(wifi_empty), networks.is_empty()).text(id!(wifi_empty), nothing_listed(state))
            .show(id!(wifi_list), !networks.is_empty())
            .text(id!(wifi_count), if heard == 0 { String::new() } else { format!("{heard} in range") });
        let list = self.panel.view(cx, ids!(wifi_list));
        let have = list.borrow().map_or(0, |v| v.children.len());
        if have < networks.len() {
            let mut rows = Vec::new();
            for i in have..networks.len() {
                let row = cx.with_vm(|vm| {
                    let dso = vm.module(id!(dso));
                    let panels = vm.value(dso, id!(panels)).as_object()?;
                    let row = vm.value(panels, id!(wifi_row));
                    Some(WidgetRef::script_from_value(vm, row))
                });
                let Some(row) = row else { return; };
                Self::apply_theme(cx, &row);
                rows.push((live_id_num!(wifi_row, i as u64), row));
            }
            if let Some(mut view) = list.borrow_mut() {
                view.children.extend(rows);
                cx.widget_tree_mark_dirty(view.widget_uid());
            }
        }
        let rows: Vec<_> = list.borrow().map_or_else(Vec::new, |v| v.children.iter().map(|(_, row)| row.clone()).collect());
        let joining = p.status.as_ref().filter(|s| s.state == State::Connecting).map(|s| s.ssid.as_str());
        // The ink of a key's own text on the accent (`Key` in instrument.splash).
        let on_accent = if inst(cx).theme.light_ink() { vec4(1., 1., 1., 1.) } else { vec4(0.035, 0.055, 0.075, 1.) };
        for (i, row) in rows.iter().enumerate() {
            row.set_visible(cx, i < networks.len());
            let Some(n) = networks.get(i) else { continue };
            let selected = p.selected.as_ref().is_some_and(|(ssid, security)| *ssid == n.ssid && *security == n.security);
            let badge = if n.connected { "Connected" } else if joining == Some(&n.ssid) { "Connecting…" } else if n.saved { "Saved" } else { "" };
            let about = [n.rssi_dbm.map(dbm), (!n.band.is_empty()).then(|| n.band.into()), Some(protection(n, state.is_some_and(State::is_operational)).into())]
                .into_iter().flatten().collect::<Vec<_>>().join(" · ");
            row.ui(cx).active(id!(wifi_pick), selected).text(id!(wifi_name), shown_name(&n.ssid)).text(id!(wifi_about), about).text(id!(wifi_badge), badge);
            for (label, ink) in [(id!(wifi_name), Vec4f::from_u32(0xf1f6f1ff)), (id!(wifi_about), Vec4f::from_u32(0xb5c9c6ff)), (id!(wifi_badge), Vec4f::from_u32(0xf1f6f1ff))] {
                if let Some(mut label) = row.widget(cx, &[label]).borrow_mut::<Label>() { label.set_text_color(cx, if selected { on_accent } else { ink }); }
            }
            let (ink, lit) = (if selected { on_accent } else { Vec4f::from_u32(0xf1f6f1ff) }, signal_bars(n.rssi_dbm));
            for (at, bar) in BARS.into_iter().enumerate() {
                let bar = row.view(cx, &[bar]);
                let Some(mut bar) = bar.borrow_mut() else { continue };
                if bar.draw_bg.draw_vars.set_dyn_instance(cx, id!(color), &[ink.x, ink.y, ink.z, if at < lit { 1. } else { 0.26 }]) { bar.redraw(cx); }
            }
        }
    }

    /// Beside the status the list scrolls in its card. Under it, all rows lie on the page.
    pub(super) fn lay_out_wifi(&self, cx: &mut Cx, stacked: bool) {
        if let Some(mut list) = self.panel.view(cx, ids!(wifi_list)).borrow_mut() { list.walk.height = if stacked { Size::fit() } else { Size::fill() }; }
    }
}

#[cfg(test)]
#[path = "wifi_panel_tests.rs"]
mod tests;
