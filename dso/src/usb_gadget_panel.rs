//! The USB channel: a pane of the scope screen that is the device plugged into the rear USB
//! port. The kernel drives the port; elsewhere a simulated host answers through the same calls.
#![forbid(unsafe_code)]
use super::*;
use crate::{
    usb_gadget_deck::{character, key, Deck, Mode, Output, Phase, ALT, CTRL, SHIFT},
    usb_decode::{line_coding, Kind},
    usb_audio_panel::AudioView,
    usb_gadget_link::HardwareLink,
    usb_passthrough::{Custom, Filter, Passthrough, UsbTrigger},
    usb_sync,
};
use makepad_os_dwc3_gadget::{
    descriptors::outline,
    port::{GadgetLink, Input, LinkState, PortStatus},
    simulator::Simulator,
    telemetry::BusEvent,
    usb2::{CdcLineCoding, Speed},
};
use makepad_terminal_core::{TermKeyCode, Terminal};
use makepad_widgets::makepad_script::*;
use panes::Panes;
use std::collections::VecDeque;

const MODES: [(LiveId, Mode); 9] = [
    (id!(usb_piano), Mode::Piano),
    (id!(usb_keyboard), Mode::Keyboard),
    (id!(usb_touchpad), Mode::Touchpad),
    (id!(usb_gamepad), Mode::Gamepad),
    (id!(usb_serial), Mode::Serial),
    (id!(usb_media), Mode::Media),
    (id!(usb_composite), Mode::Composite),
    (id!(usb_audio_device), Mode::Audio),
    (id!(usb_passthrough), Mode::Passthrough),
];
/// The same devices on the settings sheet, where each has a name that fits its key.
const SETTINGS_MODES: [(LiveId, Mode); 9] = [
    (id!(usb_as_piano), Mode::Piano),
    (id!(usb_as_keyboard), Mode::Keyboard),
    (id!(usb_as_touchpad), Mode::Touchpad),
    (id!(usb_as_gamepad), Mode::Gamepad),
    (id!(usb_as_serial), Mode::Serial),
    (id!(usb_as_media), Mode::Media),
    (id!(usb_as_composite), Mode::Composite),
    (id!(usb_as_audio), Mode::Audio),
    (id!(usb_as_passthrough), Mode::Passthrough),
];
const TRIGGERS: [(LiveId, UsbTrigger); 6] = [
    (id!(usb_trig_off), UsbTrigger::Off),
    (id!(usb_trig_setup), UsbTrigger::Setup),
    (id!(usb_trig_out), UsbTrigger::Out),
    (id!(usb_trig_in), UsbTrigger::In),
    (id!(usb_trig_stall), UsbTrigger::Stall),
    (id!(usb_trig_custom), UsbTrigger::Custom),
];
const FILTERS: [(LiveId, Option<Kind>); 5] = [
    (id!(usb_show_all), None),
    (id!(usb_show_setup), Some(Kind::Setup)),
    (id!(usb_show_in), Some(Kind::In)),
    (id!(usb_show_out), Some(Kind::Out)),
    (id!(usb_show_stall), Some(Kind::Stall)),
];

enum Link {
    Hardware(HardwareLink),
    Simulated(Box<Simulator>),
}
impl Link {
    fn port(&mut self) -> &mut dyn GadgetLink {
        match self {
            Self::Hardware(link) => link,
            Self::Simulated(link) => &mut **link,
        }
    }
    /// Whether the port can forward a front device.
    fn forwards(&self) -> bool {
        match self {
            Self::Hardware(link) => link.forwards(),
            Self::Simulated(_) => true,
        }
    }
    /// A simulated host, whose packets are on this process's clock.
    fn simulated() -> Self {
        let mut host = Simulator::default();
        host.set_clock(usb_sync::now_ns);
        Self::Simulated(Box::new(host))
    }
}

/// One decoded line of the bus log.
pub struct LogLine {
    pub event: BusEvent,
    pub title: String,
    pub text: String,
    pub bytes: String,
}
impl LogLine {
    /// As many as fit the drawer.
    const BYTES: usize = 14;
    fn new(event: BusEvent) -> Self {
        let mut bytes: String = event.preview().iter().take(Self::BYTES).map(|b| format!("{b:02X} ")).collect();
        if event.wire_len as usize > Self::BYTES {
            bytes.push('…');
        }
        Self { title: event.title(), text: event.describe(), bytes, event }
    }
}

/// What Enter sends on the serial line.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum LineEnd {
    #[default]
    Cr,
    Lf,
    CrLf,
}
impl LineEnd {
    fn bytes(self) -> &'static [u8] {
        match self {
            Self::Cr => b"\r",
            Self::Lf => b"\n",
            Self::CrLf => b"\r\n",
        }
    }
    fn next(self) -> Self {
        match self {
            Self::Cr => Self::Lf,
            Self::Lf => Self::CrLf,
            Self::CrLf => Self::Cr,
        }
    }
}
/// A row of the hex view: up to 16 bytes of one direction.
pub struct HexRow {
    pub sent: bool,
    pub bytes: Vec<u8>,
}
pub struct Console {
    pub terminal: Terminal,
    pub hex: VecDeque<HexRow>,
    /// The bytes that `hex` ever got.
    pub dumped: u64,
    pub hex_view: bool,
    pub keys: bool,
    echo: bool,
    loopback: bool,
    line_end: LineEnd,
    /// Typed bytes the port has not taken yet.
    pending: Vec<u8>,
    pub take_focus: bool,
    pub revision: u64,
}
impl Default for Console {
    fn default() -> Self {
        Self {
            terminal: Terminal::new(80, 24),
            hex: VecDeque::new(),
            dumped: 0,
            hex_view: false,
            keys: true,
            echo: false,
            loopback: false,
            line_end: LineEnd::default(),
            pending: Vec::new(),
            take_focus: false,
            revision: 0,
        }
    }
}
impl Console {
    const HEX_ROWS: usize = 512;
    fn dump(&mut self, sent: bool, bytes: &[u8]) {
        self.dumped += bytes.len() as u64;
        for &byte in bytes {
            match self.hex.back_mut() {
                Some(row) if row.sent == sent && row.bytes.len() < 16 => row.bytes.push(byte),
                _ => {
                    if self.hex.len() == Self::HEX_ROWS {
                        self.hex.pop_front();
                    }
                    self.hex.push_back(HexRow { sent, bytes: vec![byte] });
                }
            }
        }
        self.revision += 1;
    }
    /// Bytes for the host, from the keyboard or an answer of the terminal itself.
    fn send(&mut self, bytes: &[u8], echo: bool) {
        self.pending.extend_from_slice(bytes);
        if echo && self.echo {
            self.terminal.process_bytes(bytes);
            if bytes == b"\r" {
                self.terminal.process_bytes(b"\n");
            }
            self.revision += 1;
        }
    }
    fn receive(&mut self, bytes: &[u8]) {
        self.dump(false, bytes);
        self.terminal.process_bytes(bytes);
        let answer = self.terminal.take_outbound();
        self.send(&answer, false);
        if self.loopback {
            self.send(bytes, false);
        }
    }
    /// A key by its HID usage, from the on-screen keyboard.
    fn usage(&mut self, usage: u8, modifiers: u8) {
        let (shift, ctrl, alt) = (modifiers & SHIFT != 0, modifiers & CTRL != 0, modifiers & ALT != 0);
        const FUNCTION: [TermKeyCode; 12] = [
            TermKeyCode::F1, TermKeyCode::F2, TermKeyCode::F3, TermKeyCode::F4, TermKeyCode::F5, TermKeyCode::F6,
            TermKeyCode::F7, TermKeyCode::F8, TermKeyCode::F9, TermKeyCode::F10, TermKeyCode::F11, TermKeyCode::F12,
        ];
        let code = match usage {
            key::ENTER => TermKeyCode::Return,
            key::ESCAPE => TermKeyCode::Escape,
            key::BACKSPACE => TermKeyCode::Backspace,
            key::TAB => TermKeyCode::Tab,
            key::DELETE => TermKeyCode::Delete,
            key::HOME => TermKeyCode::Home,
            key::END => TermKeyCode::End,
            key::PAGE_UP => TermKeyCode::PageUp,
            key::PAGE_DOWN => TermKeyCode::PageDown,
            key::UP => TermKeyCode::Up,
            key::DOWN => TermKeyCode::Down,
            key::LEFT => TermKeyCode::Left,
            key::RIGHT => TermKeyCode::Right,
            key::F1..=key::F12 => FUNCTION[usize::from(usage - key::F1)],
            _ => TermKeyCode::None,
        };
        if code != TermKeyCode::None {
            self.key(code, shift, ctrl, alt);
        } else if let Some(c) = character(usage, shift) {
            self.character(c, ctrl, alt);
        }
    }
    pub fn key(&mut self, code: TermKeyCode, shift: bool, ctrl: bool, alt: bool) {
        if code == TermKeyCode::Return && !alt {
            self.send(self.line_end.bytes(), true);
        } else if let Some(bytes) = self.terminal.encode_key(code, "", shift, ctrl, alt) {
            self.send(&bytes, true);
        }
    }
    pub fn character(&mut self, c: char, ctrl: bool, alt: bool) {
        // The control characters beside the letters, as on a VT220.
        let control = match c {
            _ if !ctrl => None,
            ' ' | '@' | '2' => Some(0),
            '[' | '{' | '3' => Some(0x1b),
            '\\' | '|' | '4' => Some(0x1c),
            ']' | '}' | '5' => Some(0x1d),
            '^' | '6' => Some(0x1e),
            '_' | '-' | '/' | '7' => Some(0x1f),
            '?' | '8' => Some(0x7f),
            _ => None,
        };
        let bytes = match control {
            Some(byte) if alt => Some(vec![0x1b, byte]),
            Some(byte) => Some(vec![byte]),
            None if ctrl && alt => self.terminal.encode_key(TermKeyCode::None, &c.to_string(), false, true, false)
                .map(|b| [&[0x1b], &b[..]].concat()),
            None => self.terminal.encode_key(TermKeyCode::None, &c.to_string(), false, ctrl, alt),
        };
        if let Some(bytes) = bytes {
            self.send(&bytes, true);
        }
    }
    pub fn paste(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\n', std::str::from_utf8(self.line_end.bytes()).unwrap_or("\r"));
        if self.terminal.modes.bracketed_paste {
            self.send(format!("\x1b[200~{text}\x1b[201~").as_bytes(), false);
        } else {
            self.send(text.as_bytes(), true);
        }
    }
    fn clear(&mut self) {
        let (cols, rows) = (self.terminal.cols(), self.terminal.rows());
        self.terminal = Terminal::new(cols, rows);
        self.hex.clear();
        self.revision += 1;
    }
}

pub struct Panel {
    /// The channel is on, whether or not something covers its pane.
    pub(super) open: bool,
    /// Nothing covers the pane, so fingers and keys reach it.
    pub(super) reachable: bool,
    link: Option<Link>,
    /// The pull-up is meant to be on.
    wanted: bool,
    pub(super) status: PortStatus,
    pub deck: Deck,
    pub console: Console,
    pub passthrough: Passthrough,
    pub(crate) audio: AudioView,
    /// Passthrough shows the forwarded sound in place of its packets.
    forwarded_audio: bool,
    last_service: Instant,
    debug: bool,
    paused: bool,
    pub log: VecDeque<LogLine>,
    seen: u32,
    pub log_revision: u64,
    macros_loaded: bool,
}
impl Default for Panel {
    fn default() -> Self {
        Self {
            open: false,
            reachable: false,
            link: None,
            wanted: true,
            status: Default::default(),
            deck: Default::default(),
            console: Default::default(),
            passthrough: Default::default(),
            audio: Default::default(),
            forwarded_audio: false,
            last_service: Instant::now(),
            debug: false,
            paused: false,
            log: Default::default(),
            seen: 0,
            log_revision: 0,
            macros_loaded: false,
        }
    }
}
impl Panel {
    const LOG_LINES: usize = 400;

    pub fn from_cx(cx: &mut Cx) -> Option<&mut Self> {
        cx.has_global::<Instrument>().then(|| &mut inst(cx).usb_gadget)
    }
    fn simulated(&self) -> bool {
        matches!(self.link, Some(Link::Simulated(_)))
    }
    /// The debug drawer is out. Passthrough has a log of its own.
    fn drawer(&self) -> bool {
        self.debug && self.deck.mode != Mode::Passthrough
    }
    /// The audio view has the body of the pane.
    pub(super) fn shows_audio(&self) -> bool {
        self.deck.mode == Mode::Audio || self.deck.mode == Mode::Passthrough && self.forwarded_audio
    }
    fn forwards(&self) -> bool {
        self.link.as_ref().is_none_or(Link::forwards)
    }
    fn badge(&self) -> String {
        if self.deck.mode == Mode::Passthrough {
            return self.rear_badge();
        }
        let speed = if self.status.speed == Speed::High { "HS" } else { "FS" };
        let state = match (self.status.state, self.status.error) {
            (_, Some(_)) => return "Port error".into(),
            (LinkState::Detached, _) => return "Detached".into(),
            (LinkState::Attached, _) if self.status.cable == Some(false) => return "No cable".into(),
            (LinkState::Attached, _) => return "Waiting for host".into(),
            (LinkState::Suspended, _) => return "Host asleep".into(),
            (LinkState::Default | LinkState::Addressed, _) => "Enumerating",
            (LinkState::Configured, _) if self.simulated() => "Simulated",
            (LinkState::Configured, _) => "Configured",
        };
        format!("{state} · {speed}")
    }
    /// How far the host on the rear port got with the forwarded device.
    fn rear_badge(&self) -> String {
        let speed = if self.status.speed == Speed::High { "HS" } else { "FS" };
        let state = match (self.status.state, self.passthrough.forwarding()) {
            _ if !self.passthrough.able => return "Not available".into(),
            _ if self.passthrough.unplugged => return "Front unplugged".into(),
            (_, None) if self.status.error.is_some() => return "Port error".into(),
            (_, None) => return "Detached".into(),
            (LinkState::Detached | LinkState::Attached, _) => return "Waiting for rear host".into(),
            (LinkState::Suspended, _) => return "Host asleep".into(),
            (LinkState::Default | LinkState::Addressed, _) => "Enumerating",
            (LinkState::Configured, _) => "Configured",
        };
        format!("{state} · {speed}")
    }
    /// Why the badge says what it says, for the debugger drawer.
    fn message(&self) -> &'static str {
        if self.deck.mode == Mode::Passthrough && !self.forwards() {
            return "This system image is too old to forward a front device. The other USB modes work as before; update MakepadOS for Passthrough.";
        }
        match self.status.error {
            Some(_) => "The controller stopped. Connect to start it again.",
            None if self.simulated() && cfg!(makepad_os) => "This system image has no USB device port. A simulated host answers.",
            None if self.simulated() => "A simulated host answers on this computer.",
            None => "",
        }
    }
    pub(super) fn send(&mut self, outputs: Vec<Output>) {
        let Some(link) = &mut self.link else { return };
        for output in outputs {
            // While no host has configured the device the port refuses, and the badge says why.
            let _ = match output {
                Output::Keyboard(r) => link.port().send(Input::Keyboard, &r.bytes()),
                Output::Mouse(r) => link.port().send(Input::Mouse, &r.bytes()),
                Output::Midi(p) => link.port().send(Input::Midi, &p.0),
                Output::Gamepad(r) => link.port().send(Input::Gamepad, &r.bytes()),
                Output::Media(r) => {
                    let (bytes, n) = r.bytes();
                    link.port().send(Input::Media, &bytes[..n])
                }
                Output::Type { usage, modifiers } => {
                    self.console.usage(usage, modifiers);
                    0
                }
            };
        }
    }
    pub(super) fn touch(&mut self, id: u64, phase: Phase, at: Vec2d) {
        if phase == Phase::Down && !self.reachable {
            return;
        }
        let mut out = Vec::new();
        let macros = self.deck.macros;
        self.deck.touch(id, phase, at, Instant::now(), &mut out);
        self.send(out);
        if self.deck.macros != macros {
            display_appearance::save_usb_macros(&self.deck.saved_macros());
        }
    }
    pub(super) fn set_reachable(&mut self, reachable: bool) {
        if self.reachable && !reachable {
            self.release_inputs();
        }
        self.reachable = reachable;
    }
    /// Let go of every control when fingers lose the surface.
    pub(super) fn release_inputs(&mut self) {
        let mut out = Vec::new();
        self.deck.release(&mut out);
        self.send(out);
    }
    fn connect(&mut self) {
        self.console.pending.clear();
        let profile = self.deck.mode.profile().filter(|_| self.wanted);
        if let Some(link) = &mut self.link {
            match profile {
                Some(profile) => link.port().connect(profile),
                // Nothing goes to the host before the user picks a front device.
                None => link.port().disconnect(),
            };
        }
    }
    fn select(&mut self, mode: Mode) {
        self.console.take_focus = mode == Mode::Serial;
        if mode == self.deck.mode {
            return;
        }
        self.release_inputs();
        self.stop_passthrough();
        self.deck.set_mode(mode);
        self.connect();
        self.start_passthrough();
    }
    fn start_passthrough(&mut self) {
        if self.open && self.deck.mode == Mode::Passthrough {
            self.passthrough.enter(self.forwards(), self.simulated(), self.status.sequence);
        }
    }
    fn stop_passthrough(&mut self) {
        if let Some(link) = &mut self.link {
            self.passthrough.leave(link.port());
        }
    }
    /// Work on the passthrough and the port together.
    pub(super) fn with_passthrough<R>(&mut self, f: impl FnOnce(&mut Passthrough, &mut dyn GadgetLink, &PortStatus) -> R) -> Option<R> {
        let link = self.link.as_mut()?;
        Some(f(&mut self.passthrough, link.port(), &self.status))
    }
    fn open(&mut self) {
        if !std::mem::replace(&mut self.macros_loaded, true) {
            self.deck.load_macros(&display_appearance::load_usb_macros());
        }
        self.link.get_or_insert_with(|| {
            HardwareLink::find().map_or_else(Link::simulated, Link::Hardware)
        });
        self.last_service = Instant::now();
        self.console.take_focus = self.deck.mode == Mode::Serial;
        self.open = true;
        self.connect();
        self.start_passthrough();
    }
    /// The process stops: what the audio workers hold goes back before it does.
    pub(super) fn shut_down(&mut self) {
        self.close();
        self.audio.finish();
    }
    pub(super) fn close(&mut self) {
        if self.open {
            self.audio.leave();
            self.release_inputs();
            self.stop_passthrough();
            if let Some(link) = &mut self.link {
                link.port().disconnect();
                if let Link::Simulated(host) = link {
                    let _ = host.tick(0);
                }
                if let Some(status) = link.port().status() {
                    self.status = status;
                }
            }
            self.open = false;
        }
    }
    /// Once per frame: move data between the port, the deck and the console.
    pub(super) fn service(&mut self) {
        if !self.open {
            return;
        }
        let now = Instant::now();
        let mut out = Vec::new();
        self.deck.tick(now, &mut out);
        self.send(out);
        let Some(link) = &mut self.link else { return };
        if let Link::Simulated(host) = link {
            let elapsed = now.duration_since(self.last_service).as_millis() as u32;
            self.last_service += Duration::from_millis(elapsed.into());
            if let Err(e) = host.tick(elapsed) {
                error!("simulated USB host: {e:?}");
            }
        }
        let port = link.port();
        if let Some(status) = port.status() {
            self.status = status;
        }
        if self.deck.leds != self.status.leds {
            self.deck.leds = self.status.leds;
            self.deck.revision += 1;
        }
        match self.deck.mode {
            Mode::Piano | Mode::Composite => {
                let mut packets = Vec::new();
                port.receive_midi(&mut packets);
                for packet in packets {
                    self.deck.host_midi(packet);
                }
            }
            Mode::Serial => {
                let mut bytes = [0; 1024];
                // A few reads per frame: a flood stays in the port, and the host waits.
                for _ in 0..8 {
                    let n = port.receive_serial(&mut bytes);
                    if n == 0 {
                        break;
                    }
                    self.console.receive(&bytes[..n]);
                }
                if self.status.configured() {
                    while !self.console.pending.is_empty() {
                        let n = port.write_serial(&mut self.console.pending);
                        if n == 0 {
                            break;
                        }
                        let sent: Vec<u8> = self.console.pending.drain(..n).collect();
                        self.console.dump(true, &sent);
                    }
                } else {
                    // Keys typed without a host must not arrive when one appears.
                    self.console.pending.clear();
                }
            }
            Mode::Passthrough => self.passthrough.service(port, &self.status, now),
            _ => {}
        }
        self.service_audio();
        let Some(link) = &mut self.link else { return };
        let port = link.port();
        if self.debug && !self.paused && self.seen != self.status.sequence {
            let mut events = Vec::new();
            port.events(self.seen, &mut events);
            if let Some(last) = events.last() {
                self.seen = last.seq;
                self.log.extend(events.into_iter().map(LogLine::new));
                let extra = self.log.len().saturating_sub(Self::LOG_LINES);
                self.log.drain(..extra);
                self.log_revision += 1;
            }
        }
    }
    fn service_audio(&mut self) {
        let forward = self.deck.mode == Mode::Passthrough;
        // The packets may be up while the monitor plays what is forwarded.
        let on = self.shows_audio() || forward && self.audio.at_work();
        let live = self.status.configured();
        self.audio.port_changed(forward);
        self.audio.service(on, self.simulated(), live && !forward, live && forward && self.passthrough.forwarding().is_some());
    }
    fn click(&mut self, id: LiveId) {
        let c = &mut self.console;
        match id {
            id!(usb_connect) if self.deck.mode == Mode::Passthrough => {
                self.with_passthrough(|p, port, _| p.stop(port));
            }
            id!(usb_connect) => {
                self.wanted = self.status.state == LinkState::Detached;
                self.release_inputs();
                self.connect();
            }
            id!(usb_debug) => self.debug = !self.debug,
            id!(usb_forward_audio) => self.forwarded_audio = true,
            id!(usb_audio_packets) => self.forwarded_audio = false,
            id!(usb_pause) => self.paused = !self.paused,
            id!(usb_log_clear) => {
                self.log.clear();
                self.log_revision += 1;
            }
            id!(usb_keys) => c.keys = !c.keys,
            id!(usb_hex) => {
                c.hex_view = !c.hex_view;
                c.revision += 1;
            }
            id!(usb_echo) => c.echo = !c.echo,
            id!(usb_loop) => c.loopback = !c.loopback,
            id!(usb_line_end) => c.line_end = c.line_end.next(),
            id!(usb_clear) => c.clear(),
            _ => {
                let Some(mode) = choice_of(&MODES, id) else {
                    if !self.audio.click(id) {
                        self.click_passthrough(id);
                    }
                    return;
                };
                self.select(mode);
            }
        }
        // The buttons took the keyboard from the terminal.
        self.console.take_focus = self.deck.mode == Mode::Serial;
    }
    fn click_passthrough(&mut self, id: LiveId) {
        if let Some(trigger) = choice_of(&TRIGGERS, id) {
            self.with_passthrough(|p, port, _| p.set_trigger(port, trigger));
            return;
        }
        let p = &mut self.passthrough;
        if let Some(kind) = choice_of(&FILTERS, id) {
            p.set_filter(Filter { kind, ..p.filter });
            return;
        }
        let mut custom = p.custom;
        match id {
            id!(usb_auto) => p.set_auto(!p.auto()),
            id!(usb_show_ep) => p.set_filter(Filter { endpoint: p.next_endpoint(p.filter.endpoint), ..p.filter }),
            id!(usb_sync) => {
                p.sync = !p.sync;
                p.revision += 1;
            }
            id!(usb_hold) => {
                p.paused = !p.paused;
                p.revision += 1;
            }
            id!(usb_custom_ep) => custom.endpoint = p.next_endpoint(custom.endpoint),
            id!(usb_custom_before) => custom.offset = custom.offset.saturating_sub(1),
            id!(usb_custom_after) => custom.offset = custom.offset.saturating_add(1),
            id!(usb_custom_less) => custom.byte = Some(custom.byte.unwrap_or(1).wrapping_sub(1)),
            id!(usb_custom_more) => custom.byte = Some(custom.byte.map_or(0, |b| b.wrapping_add(1))),
            id!(usb_custom_any) => custom.byte = None,
            id!(usb_custom_copy) => {
                if let Some(packet) = p.selection() {
                    custom = Custom {
                        endpoint: Some(crate::usb_decode::endpoint(&packet.event)),
                        offset: custom.offset,
                        byte: packet.event.preview().get(usize::from(custom.offset)).copied(),
                    };
                }
            }
            _ => {}
        }
        if custom != p.custom {
            p.custom = custom;
            self.with_passthrough(|p, port, _| p.set_trigger(port, UsbTrigger::Custom));
        }
    }
    fn descriptor_summary(&self) -> String {
        let s = &self.status;
        let mut lines = vec![format!("VID {:04X}  PID {:04X}  addr {}", s.vendor, s.product, s.address)];
        // Endpoints join their interface's line; the drawer is narrow.
        for line in outline(s.profile, s.speed) {
            match line.strip_prefix("  ") {
                Some(endpoint) => lines.push(format!("   {endpoint}")),
                None => lines.push(line),
            }
        }
        lines.join("\n")
    }
}
impl Instrument {
    pub(super) fn usb_channel(&mut self, on: bool) {
        if self.usb_gadget.open != on {
            if on { self.usb_gadget.open() } else { self.usb_gadget.close() }
            self.dirty = true;
        }
    }
    /// Turn the channel on and bring the scope screen forward, unless a test is driving hardware.
    pub(super) fn show_usb_channel(&mut self) {
        self.usb_channel(true);
        if self.fixture.armed() || self.replay.open {
            return;
        }
        if self.raw.source.is_some() {
            self.close_raw()
        }
        self.set_focus(true);
    }
}
pub(super) fn install(vm: &mut ScriptVm, module: ScriptObject) {
    // The second argument names a device: piano, keyboard, touchpad, gamepad, serial, media,
    // composite, audio or passthrough.
    vm.add_method(module, id_lut!(usb_device_open), script_args!(open = NIL, device = NIL), |vm, args| {
        let Some(open) = vm.value(args, id!(open)).as_bool() else {
            return script_err_invalid_args!(vm.trap(), "Expected channel visibility");
        };
        let device = vm.value(args, id!(device));
        let mode = if device.is_nil() {
            None
        } else {
            let name = vm.string_with(device, |_, name| name.to_string()).unwrap_or_default();
            let Some(mode) = Mode::ALL.iter().find(|m| m.1 == name).map(|m| m.0) else {
                return script_err_invalid_args!(vm.trap(), "Unknown USB device");
            };
            Some(mode)
        };
        vm.with_cx_mut(|cx| {
            let s = inst(cx);
            if open { s.show_usb_channel() } else { s.usb_channel(false) }
            if let (true, Some(mode)) = (open, mode) {
                s.usb_gadget.select(mode);
            }
            s.usb_gadget.open == open
        })
        .into()
    });
    vm.add_method(module, id_lut!(usb_device_status), script_args!(), |vm, _| status(vm));
    vm.add_method(module, id_lut!(usb_audio_status), script_args!(), |vm, _| crate::usb_audio_panel::status(vm));
}
pub(super) fn status(vm: &mut ScriptVm) -> ScriptValue {
    let Some((open, sim, badge, profile, message, seq)) = vm.with_cx(|cx| {
        let p = &cx.get_global_ref::<Instrument>()?.usb_gadget;
        Some((p.open, p.simulated(), p.badge(), p.deck.mode.profile().map_or("Passthrough", |profile| profile.product()), p.message(), p.status.sequence))
    }) else {
        return NIL;
    };
    let obj = vm.new_object();
    vm.set_value_def(obj, id_lut!(open), open);
    vm.set_value_def(obj, id_lut!(host_sim), sim);
    for (key, s) in [(id_lut!(state), badge.as_str()), (id_lut!(profile), profile), (id_lut!(message), message)] {
        let v = vm.new_string(s);
        vm.set_value_def(obj, key, v);
    }
    vm.set_value_def(obj, id_lut!(sequence), f64::from(seq));
    obj.into()
}

/// What the panel last showed, so a frame touches only what changed.
#[derive(Default, PartialEq, Clone)]
pub(super) struct Shown {
    fit: Option<(Panes, bool, bool, bool, crate::usb_audio_panel::Tab)>,
    audio: (u64, u64),
    bars: Option<Bars>,
    deck: u64,
    console: u64,
    log: u64,
    counters: (u64, u64),
    passthrough: u64,
}
/// What the strips on the scope show: the first and last packet, the selected one, whether a
/// trigger is armed and whether the capture has no time.
pub(super) type StripStamp = (Option<(u32, u32)>, Option<u32>, bool, bool);
#[derive(PartialEq, Clone)]
struct Bars {
    mode: Mode,
    audio: bool,
    badge: String,
    live: bool,
    detached: bool,
    debug: bool,
    paused: bool,
    message: &'static str,
    descriptors: String,
    toggles: [bool; 4],
    line_end: LineEnd,
    coding: CdcLineCoding,
    lines: (bool, bool),
}

impl App {
    /// The device lives on under Settings and other workspaces; only its controls rest.
    pub(super) fn service_usb(&mut self, cx: &mut Cx) {
        let modal = self.has_settings_modal;
        let s = inst(cx);
        s.usb_gadget.set_reachable(s.usb_gadget.open && (s.focus || !modal)
            && s.raw.source.is_none() && !s.audio.open && !s.fixture.open);
        s.usb_gadget.service();
    }
    /// Whether the keyboard writes to the serial line instead of working the scope.
    pub(super) fn usb_typing(&self, cx: &mut Cx) -> bool {
        let p = &inst(cx).usb_gadget;
        p.reachable && p.deck.mode == Mode::Serial && {
            let terminal = self.panel.widget(cx, ids!(usb_terminal)).area();
            !terminal.is_empty() && cx.has_key_focus(terminal)
        }
    }
    /// Whether a point of the USB pane belongs to one of its deck's controls, whose taps are the device's.
    pub(super) fn on_usb_control(&self, cx: &mut Cx, at: Vec2d) -> bool {
        if !inst(cx).usb_gadget.open { return false; }
        let mode = inst(cx).usb_gadget.deck.mode;
        if inst(cx).usb_gadget.shows_audio() {
            return self.panel.view(cx, ids!(usb_audio)).area().rect(cx).contains(at);
        }
        if mode == Mode::Passthrough {
            let body = self.panel.view(cx, ids!(usb_forward));
            return body.area().rect(cx).contains(at);
        }
        let deck = self.panel.widget(cx, if mode == Mode::Serial { ids!(usb_soft_keys) } else { ids!(usb_deck) });
        let r = deck.area().rect(cx);
        deck.visible() && r.contains(at) && inst(cx).usb_gadget.deck.cell_at(at - r.pos).is_some()
    }
    /// Arrange the pane's bars and drawer for its size: a full screen, a half or a wide strip.
    pub(super) fn fit_usb(&mut self, cx: &mut Cx, panes: Panes) {
        const BAR: f64 = 44.;
        const DRAWER: f64 = 334.;
        const KEYS: f64 = 268.;
        /// Below this the keys are too flat to hit; the terminal keeps its last few lines.
        const LOW_KEYS: f64 = 176.;
        const LAST_LINES: f64 = 64.;
        /// The front devices beside the log.
        const FRONT: f64 = 330.;
        /// The controls' part of a pane that has the drawer below them.
        const CONTROLS: f64 = 0.6;
        let size = panes.usb_size;
        let (left, right) = panes.usb_inset;
        let p = &inst(cx).usb_gadget;
        let (debug, forwarding, picked) = (p.drawer(), p.passthrough.forwarding().is_some(), p.passthrough.selected.is_some());
        let one_bar = size.x - left - right >= 900.;
        let stacked = size.x < 800.;
        let flow = |stack| if stack { Flow::Down } else { Flow::right() };
        let ui = &mut self.panel.ui(cx);
        let arrange = |id, to: &dyn Fn(&mut Layout)| {
            if let Some(mut view) = ui.at(id).borrow_mut::<View>() {
                to(&mut view.layout);
            };
        };
        arrange(id!(usb_bar), &|l| l.flow = flow(!one_bar));
        arrange(id!(usb_link_bar), &|l| (l.padding.left, l.padding.right) = (8. + left, if one_bar { 0. } else { 8. + right }));
        arrange(id!(usb_mode_bar), &|l| l.padding.right = if one_bar { 8. + right } else { 8. });
        arrange(id!(usb_body), &|l| l.flow = flow(stacked));
        arrange(id!(usb_drawer_body), &|l| l.flow = flow(!stacked));
        arrange(id!(usb_console_bar), &|l| l.flow = flow(stacked || debug));
        arrange(id!(usb_forward), &|l| l.flow = flow(stacked));
        let mut room = size.y - if one_bar { BAR } else { 2. * BAR };
        if stacked && debug {
            room *= CONTROLS;
        }
        room -= if stacked || debug { 80. } else { 40. };
        let fill = Walk::fill();
        // Above the log the list is one row while a device goes or a packet is read, and otherwise
        // ends in a part of a row that says it scrolls.
        let rows = if forwarding || picked { 1. } else if size.y > 700. { 2.5 } else { 1.5 };
        let (front, list) = if stacked { (Walk { height: Size::fit(), ..fill }, Walk { height: Size::Fixed(rows * usb_passthrough_widgets::DEVICE_ROW), ..fill }) }
            else { (Walk { width: Size::Fixed((size.x * 0.34).clamp(FRONT, 420.)), ..fill }, fill) };
        self.panel.view(cx, ids!(usb_front)).set_walk(cx, front);
        self.panel.view(cx, ids!(usb_front_rows)).set_walk(cx, list);
        for name in [id!(usb_trig_name), id!(usb_show_name), id!(usb_show_gap)] {
            self.panel.widget(cx, &[name]).set_visible(cx, !stacked);
        }
        self.panel.ui(cx).text(id!(usb_trig_custom), if stacked { "Custom" } else { "Custom EP / Byte" })
            .text(id!(usb_sync), if stacked { "Sync" } else { "Sync on Scope" });
        let detail = if size.y < 480. || stacked { 92. } else { 148. };
        // A narrow pane has room for the bytes once there are some.
        self.panel.view(cx, ids!(usb_packet_detail)).set_visible(cx, !stacked || picked);
        self.panel.view(cx, ids!(usb_packet_detail)).set_walk(cx, Walk { height: Size::Fixed(detail), ..fill });
        let part = |weight: f64| {
            let mut height = Size::fill();
            if let Size::Fill { weight: w, .. } = &mut height {
                *w *= weight;
            }
            Walk { height, ..fill }
        };
        let (controls, drawer) = if stacked { (part(CONTROLS), part(1. - CONTROLS)) }
            else { (fill, Walk { width: Size::Fixed(DRAWER), ..fill }) };
        self.panel.view(cx, ids!(usb_controls)).set_walk(cx, controls);
        self.panel.view(cx, ids!(usb_drawer)).set_walk(cx, drawer);
        // Descriptors scroll where they would leave the log no room.
        let info = if stacked || size.y < 480. { fill } else { Walk { height: Size::fit(), ..fill } };
        self.panel.view(cx, ids!(usb_info)).set_walk(cx, info);
        let bar = self.panel.view(cx, ids!(usb_bar)).area().rect(cx).size.y.max(if one_bar { BAR } else { 2. * BAR });
        let height = (size.y - bar) * if stacked && debug { CONTROLS } else { 1. };
        self.fit_usb_audio(cx, dvec2(size.x - if debug && !stacked { DRAWER } else { 0. }, height));
        let keys = (room * 0.6).clamp(LOW_KEYS, KEYS).min(room - LAST_LINES).max(0.);
        self.panel.view(cx, ids!(usb_soft_keys)).set_walk(cx, Walk { height: Size::Fixed(keys), ..fill });
    }
    pub(super) fn show_usb(&mut self, cx: &mut Cx, panes: Panes) {
        let p = &mut inst(cx).usb_gadget;
        if !panes.usb {
            self.shown_usb = None;
            return;
        }
        let fit = (panes, p.drawer(), p.passthrough.forwarding().is_some(), p.passthrough.selected.is_some(), p.audio.tab);
        if self.shown_usb.get_or_insert_default().fit != Some(fit) {
            self.fit_usb(cx, panes);
        }
        let p = &mut inst(cx).usb_gadget;
        let shown = self.shown_usb.get_or_insert_default();
        shown.fit = Some(fit);
        let (mode, status) = (p.deck.mode, p.status);
        let bars = Bars {
            mode,
            audio: p.shows_audio(),
            badge: p.badge(),
            live: status.configured(),
            detached: status.state == LinkState::Detached,
            debug: p.drawer(),
            paused: p.paused,
            message: p.message(),
            descriptors: if p.drawer() { p.descriptor_summary() } else { String::new() },
            toggles: [p.console.keys, p.console.hex_view, p.console.echo, p.console.loopback],
            line_end: p.console.line_end,
            coding: status.coding,
            lines: (status.lines.dtr, status.lines.rts),
        };
        let counters = (status.counters.tx_bytes, status.counters.rx_bytes);
        let bars_changed = shown.bars.as_ref() != Some(&bars);
        let deck_changed = std::mem::replace(&mut shown.deck, p.deck.revision) != p.deck.revision;
        let console_changed = std::mem::replace(&mut shown.console, p.console.revision) != p.console.revision;
        let log_changed = std::mem::replace(&mut shown.log, p.log_revision) != p.log_revision;
        let counters_changed = std::mem::replace(&mut shown.counters, counters) != counters;
        let passthrough_changed = std::mem::replace(&mut shown.passthrough, p.passthrough.revision) != p.passthrough.revision;
        let audio_changed = shown.audio.0 != p.audio.revision;
        let words_changed = shown.audio.1 != p.audio.words;
        shown.audio = (p.audio.revision, p.audio.words);
        let ui = &mut self.panel.ui(cx);
        if bars_changed {
            let audio = bars.audio;
            let forward = mode == Mode::Passthrough;
            let serial = mode == Mode::Serial;
            let [keys, hex, echo, loopback] = bars.toggles;
            let lamp = |on| if on { "●" } else { "○" };
            ui.choose(&MODES, Some(mode))
                .text(id!(usb_status), format!("{}  {}", lamp(bars.live), bars.badge))
                .text(id!(usb_connect), if bars.detached { "Connect" } else { "Disconnect" })
                .active(id!(usb_debug), bars.debug)
                .show(id!(usb_drawer), bars.debug)
                .text(id!(usb_descriptors), &bars.descriptors)
                .show(id!(usb_message), !bars.message.is_empty())
                .text(id!(usb_message), bars.message)
                .active(id!(usb_pause), bars.paused)
                .show(id!(usb_deck), !serial && !forward && !audio)
                .show(id!(usb_forward), forward && !audio)
                .show(id!(usb_audio), audio)
                // Its own log takes the place of the drawer, and each device has its button.
                .show(id!(usb_connect), !forward)
                .show(id!(usb_debug), !forward)
                .show(id!(usb_console), serial)
                .show(id!(usb_soft_keys), keys)
                // The drawer has the counters, and the bar no room for both.
                .show(id!(usb_serial_counts), !bars.debug)
                .active(id!(usb_keys), keys)
                .active(id!(usb_hex), hex)
                .active(id!(usb_echo), echo)
                .active(id!(usb_loop), loopback)
                .text(id!(usb_line_end), match bars.line_end {
                    LineEnd::Cr => "Enter: CR",
                    LineEnd::Lf => "Enter: LF",
                    LineEnd::CrLf => "Enter: CR LF",
                })
                .text(id!(usb_line), format!("{}   DTR {}   RTS {}", line_coding(bars.coding), lamp(bars.lines.0), lamp(bars.lines.1)));
            ui.at(id!(usb_gadget_workspace)).redraw(ui.cx);
            shown.bars = Some(bars);
        }
        if bars_changed || counters_changed {
            let c = status.counters;
            ui.text(id!(usb_counts), format!("TX {} B  {} pkt\nRX {} B  {} pkt", c.tx_bytes, c.tx_packets, c.rx_bytes, c.rx_packets))
                .text(id!(usb_serial_counts), format!("TX {}   RX {}", c.tx_bytes, c.rx_bytes));
        }
        for (id, changed) in [
            (id!(usb_deck), deck_changed),
            (id!(usb_soft_keys), deck_changed),
            (id!(usb_terminal), console_changed),
            (id!(usb_log), log_changed),
        ] {
            if changed {
                ui.at(id).redraw(ui.cx);
            }
        }
        let audio = shown.bars.as_ref().is_some_and(|b| b.audio);
        if audio && (bars_changed || audio_changed) {
            self.show_usb_audio(cx, bars_changed || words_changed);
        }
        if mode == Mode::Passthrough && !audio && (bars_changed || counters_changed || passthrough_changed) {
            self.show_passthrough(cx);
        }
    }
    /// Redraw the strips on the scope when a packet comes into their window or is selected.
    pub(super) fn show_usb_strips(&mut self, cx: &mut Cx) {
        let s = inst(cx);
        let usb = &s.usb_gadget.passthrough;
        if !usb.active && usb.log.is_empty() && self.shown_strip.is_none() {
            return;
        }
        let frame = s.display_frames().iter().flatten().next().cloned();
        let window = frame.as_deref().map(|f| crate::usb_passthrough::window_of(f, s.wave_zoom));
        let strip = window.and_then(|w| s.usb_strip(frame.as_deref(), w, &mut Vec::new()));
        let stamp = strip.map(|v| (v.marks.first().zip(v.marks.last()).map(|(a, b)| (a.seq, b.seq)), v.selected.map(|m| m.seq), v.armed, v.undated));
        // Without a frame only the logic lanes have a time axis, and each packet counts.
        let stamp = stamp.or_else(|| (frame.is_none() && usb.sync).then_some((Some((usb.revision as u32, 0)), usb.selected, false, true)));
        if self.shown_strip != stamp {
            self.shown_strip = stamp;
            for id in [ids!(plot), ids!(logic_plot)] {
                self.panel.widget(cx, id).redraw(cx);
            }
        }
    }
    /// The trigger page says when USB packets trigger the scope too, and can end it.
    pub(super) fn show_usb_trigger(&self, cx: &mut Cx) {
        let s = inst(cx);
        let trigger = s.usb_gadget.passthrough.trigger;
        let skew = s.usb_skew().map_or_else(String::new, |t| format!("   Δt = {}", usb_sync::signed_time(t)));
        self.panel.ui(cx).show(id!(usb_trigger_row), trigger != UsbTrigger::Off)
            .text(id!(usb_trigger_state), format_args!("USB packets: {}{skew}", trigger.name()));
    }
    fn show_passthrough(&self, cx: &mut Cx) {
        let s = inst(cx);
        let skew = s.usb_skew();
        let normal = s.trigger().is_some_and(|t| matches!(t.sweep, TriggerSweep::Normal | TriggerSweep::Single));
        let p = &s.usb_gadget;
        let (usb, c, hint) = (&p.passthrough, p.passthrough.counters(&p.status), p.message());
        let armed = usb.trigger != UsbTrigger::Off;
        let live = match skew {
            _ if !armed => String::new(),
            Some(t) => format!("USB TRIG · Δt = {}", usb_sync::signed_time(t)),
            None if normal || p.simulated() => format!("USB TRIG · waiting for {}", usb.trigger.name()),
            None => "USB TRIG · Normal sweep holds its captures".into(),
        };
        let counts = format!("IN {} B  {} pkt   OUT {} B  {} pkt\nSETUP {}   STALL {}{}", c.tx_bytes, c.tx_packets, c.rx_bytes, c.rx_packets,
            c.setup_count, usb.stalls, if usb.lost > 0 { format!("   missed {}", usb.lost) } else { String::new() });
        let ep = |ep: Option<u8>| ep.map_or("EP any".into(), |ep| format!("EP{ep:02X}"));
        let note = if usb.note.is_empty() || !usb.able { hint } else { &usb.note };
        let (able, trigger, filter, custom, sync, auto, paused, selected) =
            (usb.able, usb.trigger, usb.filter, usb.custom, usb.sync, usb.auto(), usb.paused, usb.selection().is_some());
        let note = note.to_owned();
        let ui = &mut self.panel.ui(cx);
        ui.choose(&TRIGGERS, Some(trigger))
            .choose(&FILTERS, Some(filter.kind))
            .active(id!(usb_auto), auto)
            .enable(id!(usb_auto), able)
            .text(id!(usb_auto), if auto { "Auto-forward next · On" } else { "Auto-forward next" })
            .text(id!(usb_front_counts), counts)
            .show(id!(usb_front_note), !note.is_empty())
            .text(id!(usb_front_note), note)
            .show(id!(usb_custom_row), trigger == UsbTrigger::Custom)
            .text(id!(usb_custom_ep), ep(custom.endpoint))
            .text(id!(usb_custom_offset), format_args!("Byte {}", custom.offset))
            .text(id!(usb_custom_byte), custom.byte.map_or("= any".into(), |b| format!("= {b:02X}")))
            .active(id!(usb_custom_any), custom.byte.is_none())
            .enable(id!(usb_custom_copy), selected)
            .show(id!(usb_trig_live), armed)
            .text(id!(usb_trig_live), live)
            .text(id!(usb_show_ep), ep(filter.endpoint))
            .active(id!(usb_show_ep), filter.endpoint.is_some())
            .active(id!(usb_sync), sync)
            .active(id!(usb_hold), paused);
        for (id, _) in TRIGGERS {
            ui.enable(id, able);
        }
        for id in [id!(usb_front_list), id!(usb_packet_log), id!(usb_packet_detail)] {
            ui.at(id).redraw(ui.cx);
        }
    }
    pub(crate) fn handle_usb_gadget(&mut self, cx: &mut Cx, actions: &Actions) {
        if let Some(up) = self.panel.view(cx, ids!(logic_pane)).finger_up(actions).filter(app_actions::is_tap) {
            let packet = self.panel.widget(cx, ids!(logic_plot)).borrow::<logic_plot::LogicPlot>().and_then(|plot| plot.usb_packet_at(up.abs));
            if let Some(seq) = packet {
                inst(cx).select_usb_packet(seq, true);
            }
        }
        for id in self.panel.clicks(cx, actions) {
            if matches!(id, id!(usb_link_show) | id!(usb_device_open)) {
                inst(cx).show_usb_channel();
            } else if let Some(mode) = choice_of(&SETTINGS_MODES, id) {
                edit(cx).usb_gadget.select(mode);
            } else if inst(cx).usb_gadget.open {
                match id {
                    // These work on the scope's records too.
                    id!(usb_packets_clear) => inst(cx).clear_usb_packets(),
                    id!(usb_trigger_off) => edit(cx).usb_gadget.click_passthrough(id!(usb_trig_off)),
                    id!(usb_link_toggle) => edit(cx).usb_gadget.click(id!(usb_connect)),
                    id!(usb_link_debug) => edit(cx).usb_gadget.click(id!(usb_debug)),
                    _ => inst(cx).usb_gadget.click(id),
                }
            }
        }
    }
    /// The USB page of the settings sheet.
    pub(super) fn show_usb_settings(&self, cx: &mut Cx) {
        let p = &inst(cx).usb_gadget;
        let (open, mode, debug, note) = (p.open, p.deck.mode, p.debug, p.message());
        let forward = mode == Mode::Passthrough;
        let detached = p.status.state == LinkState::Detached;
        let forwarding = p.passthrough.forwarding().is_some();
        let badge = if open { p.badge() } else { "Off".into() };
        let ui = &mut self.panel.ui(cx);
        ui.choose(&SETTINGS_MODES, Some(mode))
            .text(id!(usb_link), badge)
            .text(id!(usb_link_note), if open { note } else { "Tap the USB tab again to switch the device on." })
            .text(id!(usb_link_toggle), if forward { "Stop forwarding" } else if detached { "Connect" } else { "Disconnect" })
            .enable(id!(usb_link_toggle), open && (!forward || forwarding))
            .active(id!(usb_link_debug), debug)
            .enable(id!(usb_link_debug), open && !forward);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::usb_gadget_deck::Role;
    use makepad_os_dwc3_gadget::{telemetry::{Direction, Note}, usb2::MidiEventPacket};

    fn open(mode: Mode) -> Panel {
        let mut p = Panel { link: Some(Link::simulated()), macros_loaded: true, reachable: true, debug: true, ..Default::default() };
        p.open();
        p.select(mode);
        p.deck.resize(dvec2(1024., 556.));
        p.service();
        p
    }
    fn tap(p: &mut Panel, role: Role) {
        let r = p.deck.cells.iter().find(|c| c.role == role).unwrap().rect;
        let at = r.pos + dvec2(r.size.x * 0.5, r.size.y * 0.9);
        p.touch(1, Phase::Down, at);
        p.touch(1, Phase::Up, at);
        for _ in 0..4 {
            p.service();
        }
    }
    fn screen(p: &Panel) -> String {
        let grid = &p.console.terminal.screen().grid;
        (0..p.console.terminal.rows()).map(|y| grid.row_slice(y).iter().map(|c| c.codepoint).collect::<String>().trim_end().to_string() + "\n").collect()
    }

    #[test]
    fn every_mode_reaches_its_host_and_leaving_detaches() {
        for (mode, name) in Mode::ALL.into_iter().filter(|m| !matches!(m.0, Mode::Audio | Mode::Passthrough)) {
            let mut p = open(mode);
            assert_eq!(p.badge(), "Simulated · HS", "{name}");
            assert_eq!(Some(p.status.profile), mode.profile());
            let before = p.status.counters.tx_packets;
            let role = match mode {
                Mode::Piano | Mode::Composite => Role::Note(48),
                Mode::Keyboard => Role::Key(4),
                Mode::Touchpad => Role::Button(1, "Left"),
                Mode::Gamepad => Role::Cross,
                Mode::Serial => Role::Key(4),
                Mode::Media => Role::Consumer(0xcd, "Play / Pause"),
                Mode::Audio | Mode::Passthrough => unreachable!(),
            };
            tap(&mut p, role);
            assert!(p.status.counters.tx_packets > before, "{name}");
            assert!(p.log.iter().any(|l| l.text == "SET_CONFIGURATION(1)"));
            assert!(p.descriptor_summary().contains("VID 1209"));
            p.close();
            assert_eq!(p.link.as_mut().unwrap().port().status().unwrap().state, LinkState::Detached);
        }
    }
    #[test]
    fn connect_button_detaches_and_the_choice_survives_a_mode_change() {
        let mut p = open(Mode::Keyboard);
        p.click(id!(usb_connect));
        p.service();
        assert_eq!(p.badge(), "Detached");
        p.click(id!(usb_media));
        p.service();
        assert_eq!(p.badge(), "Detached");
        p.click(id!(usb_connect));
        p.service();
        assert_eq!((p.badge().as_str(), p.deck.mode), ("Simulated · HS", Mode::Media));
        p.click(id!(usb_serial));
        assert!(p.console.take_focus);
    }
    #[test]
    fn a_covered_pane_lets_go_and_takes_no_new_contacts() {
        let mut p = open(Mode::Keyboard);
        let at = p.deck.cells.iter().find(|c| c.role == Role::Key(4)).unwrap().rect.pos + dvec2(8., 8.);
        p.touch(1, Phase::Down, at);
        assert_eq!(p.deck.active(Role::Key(4)), 1.);
        p.set_reachable(false);
        assert_eq!(p.deck.active(Role::Key(4)), 0.);
        p.touch(2, Phase::Down, at);
        assert_eq!(p.deck.active(Role::Key(4)), 0.);
        p.service();
        assert_eq!(p.badge(), "Simulated · HS", "the device stays attached");
        p.set_reachable(true);
        p.touch(3, Phase::Down, at);
        assert_eq!(p.deck.active(Role::Key(4)), 1.);
    }
    #[test]
    fn the_console_is_a_terminal_on_the_wire() {
        let mut p = open(Mode::Serial);
        p.service();
        assert!(screen(&p).contains("USB serial  simulated host"), "{}", screen(&p));
        assert!(!screen(&p).contains('\x1b'));
        for role in [Role::Key(0x0b), Role::Key(0x0c)] {
            tap(&mut p, role);
        }
        assert!(screen(&p).contains("$ hi"));
        assert!(p.console.hex.iter().any(|r| r.sent && r.bytes == b"h"));
        // What each key puts on the wire.
        let mut c = Console::default();
        let mut sent = |f: &dyn Fn(&mut Console)| {
            c.pending.clear();
            f(&mut c);
            c.pending.clone()
        };
        assert_eq!(sent(&|c| c.character('c', true, false)), [3]);
        assert_eq!(sent(&|c| c.character('d', true, false)), [4]);
        assert_eq!(sent(&|c| c.character('[', true, false)), [0x1b]);
        assert_eq!(sent(&|c| c.character('é', false, false)), "é".as_bytes());
        assert_eq!(sent(&|c| c.character('b', false, true)), b"\x1bb");
        assert_eq!(sent(&|c| c.usage(key::UP, 0)), b"\x1b[A");
        assert_eq!(sent(&|c| { c.receive(b"\x1b[?1h"); c.usage(key::UP, 0) }), b"\x1bOA");
        assert_eq!(sent(&|c| c.usage(key::F1 + 4, 0)), b"\x1b[15~");
        assert_eq!(sent(&|c| c.usage(key::ENTER, 0)), b"\r");
        assert_eq!(sent(&|c| { c.line_end = LineEnd::CrLf; c.usage(key::ENTER, 0) }), b"\r\n");
        assert_eq!(sent(&|c| c.receive(b"\x1b[6n")), b"\x1b[1;1R", "the terminal answers the host");
        assert_eq!(sent(&|c| { c.loopback = true; c.receive(b"xy") }), b"xy");
    }
    #[test]
    fn host_midi_lights_the_keys_and_a_paused_log_stands_still() {
        let mut p = open(Mode::Piano);
        let at = p.deck.cells.iter().find(|c| c.role == Role::Note(48)).unwrap().rect.pos + dvec2(4., 300.);
        p.touch(1, Phase::Down, at);
        p.service();
        p.service();
        assert!(p.deck.last_note.starts_with("Host   Note on C3"), "{}", p.deck.last_note);
        assert!(p.log.iter().any(|l| l.title == "EP83 IN 4B" && l.bytes.starts_with("09 90 30")));
        p.paused = true;
        let lines = p.log.len();
        p.send(vec![Output::Midi(MidiEventPacket::note_on(0, 50, 1))]);
        p.service();
        assert_eq!(p.log.len(), lines);
        p.paused = false;
        p.service();
        assert!(p.log.len() > lines);
        assert!(p.log.iter().all(|l| l.event.note != Note::Overflow && !l.event.note.error()));
        assert!(p.log.iter().any(|l| l.event.dir == Direction::Setup));
    }
    #[test]
    fn a_port_from_before_the_front_one_keeps_its_devices() {
        use crate::usb_gadget_link::old_port;
        let mut p = Panel { link: Some(Link::Hardware(old_port::link())), macros_loaded: true, reachable: true, ..Default::default() };
        let run = |p: &mut Panel| for _ in 0..3 {
            old_port::tick();
            p.service();
        };
        p.open();
        run(&mut p);
        assert_eq!(p.badge(), "Configured · HS");
        p.select(Mode::Passthrough);
        run(&mut p);
        assert!(!p.passthrough.able && p.passthrough.devices.is_empty() && p.message().contains("too old"));
        assert_eq!(p.badge(), "Not available");
        for id in [id!(usb_trig_setup), id!(usb_auto), id!(usb_connect)] {
            p.click(id);
        }
        p.select(Mode::Keyboard);
        run(&mut p);
        assert_eq!((p.badge().as_str(), p.message()), ("Configured · HS", ""));
    }
    #[test]
    fn passthrough_follows_the_rear_host_and_ends_with_its_mode() {
        use makepad_os_dwc3_gadget::front_sim::SIM_DUT;
        let mut p = open(Mode::Passthrough);
        assert_eq!((p.badge().as_str(), p.passthrough.devices.len()), ("Detached", 3));
        p.with_passthrough(|usb, port, status| usb.toggle(port, status, SIM_DUT));
        assert_eq!(p.badge(), "Waiting for rear host");
        p.service();
        p.service();
        assert_eq!((p.badge().as_str(), p.status.passthrough), ("Configured · HS", SIM_DUT));
        p.click(id!(usb_trig_setup));
        p.click(id!(usb_custom_ep));
        assert_eq!((p.passthrough.trigger, p.passthrough.custom.endpoint), (UsbTrigger::Custom, Some(0)));
        p.click(id!(usb_custom_more));
        p.click(id!(usb_custom_less));
        p.click(id!(usb_custom_after));
        assert_eq!((p.passthrough.custom.offset, p.passthrough.custom.byte), (1, Some(0xff)));
        p.click(id!(usb_piano));
        p.service();
        assert_eq!((p.badge().as_str(), p.status.passthrough), ("Simulated · HS", 0));
        assert_eq!(p.passthrough.trigger, UsbTrigger::Off);
        // Its log stays to read, also through a visit to another mode.
        assert!(!p.passthrough.log.is_empty());
        p.click(id!(usb_passthrough));
        assert_eq!(p.passthrough.lost, 0);
        p.close();
        assert!(!p.passthrough.active);
    }
}
