#![forbid(unsafe_code)]
use super::*;
use makepad_os_dwc3_gadget::{
    descriptors::{configuration, MIDI_OUT, SERIAL_IN, SERIAL_OUT},
    gadget::{Error as UsbError, GadgetEngine, GadgetTransport, Result as UsbResult, VirtualHostSim},
    telemetry::Direction,
    usb2::*,
};
use makepad_widgets::makepad_script::*;
use std::{collections::VecDeque, fmt::Write as _};
use GadgetProfile::{CdcSerial, CompositeDebug, HidKeyboard, HidMouse, UsbMidi};

const AWAITING: &str = "Hardware OTG (0xfe80_0000) awaiting kernel binding";
const PROFILES: [(&[LiveId], GadgetProfile); 5] = [
    (ids!(usb_keyboard), HidKeyboard),
    (ids!(usb_midi), UsbMidi),
    (ids!(usb_mouse), HidMouse),
    (ids!(usb_serial), CdcSerial),
    (ids!(usb_composite), CompositeDebug),
];
const TABS: [(&[LiveId], GadgetProfile); 3] = [
    (ids!(usb_tab_k), HidKeyboard),
    (ids!(usb_tab_i), UsbMidi),
    (ids!(usb_tab_m), HidMouse),
];
const MODS: [(&[LiveId], u8); 4] = [
    (ids!(usb_ctrl), 1),
    (ids!(usb_shift), 2),
    (ids!(usb_alt), 4),
    (ids!(usb_cmd), 8),
];
pub struct Panel {
    pub(super) open: bool,
    engine: GadgetEngine,
    host: VirtualHostSim,
    sim: bool,
    hardware: Option<Box<dyn GadgetTransport>>,
    notice: String,
    tab: GadgetProfile,
    filter: u8,
    rev: u64,
    last_service: Instant,
    log_dirty: bool,
    pub(super) input_generation: u64,
    modifiers: u8,
    keys: Vec<u8>,
    pub(super) octave: u8,
    pub(super) velocity: u8,
    modulation: u8,
    cutoff: u8,
    bend: u16,
    sustain: bool,
    timed: VecDeque<(Instant, MidiEventPacket)>,
    last_note: String,
    buttons: u8,
    delta: (i32, i32),
    console: VecDeque<String>,
}
impl Default for Panel {
    fn default() -> Self {
        Self {
            open: false,
            engine: Default::default(),
            host: Default::default(),
            sim: !cfg!(makepad_os),
            hardware: None,
            notice: String::new(),
            tab: HidKeyboard,
            filter: 0,
            rev: 0,
            last_service: Instant::now(),
            log_dirty: true,
            input_generation: 0,
            modifiers: 0,
            keys: Vec::new(),
            octave: 3,
            velocity: 96,
            modulation: 0,
            cutoff: 64,
            bend: 8192,
            sustain: false,
            timed: VecDeque::new(),
            last_note: String::new(),
            buttons: 0,
            delta: (0, 0),
            console: VecDeque::new(),
        }
    }
}
impl Panel {
    /// Called on the app thread after the kernel binding acquires OTG0. Ownership and the
    /// allocated product IDs travel together. Attaching leaves the port disconnected.
    pub fn attach_hardware_transport(
        &mut self,
        hardware: Box<dyn GadgetTransport>,
        vendor: u16,
        products: [u16; 5],
    ) -> UsbResult {
        self.detach()?;
        self.engine.set_identity(vendor, products)?;
        self.hardware = Some(hardware);
        self.sim = false;
        self.notice.clear();
        self.rev += 1;
        Ok(())
    }
    pub fn from_cx(cx: &mut Cx) -> Option<&mut Self> {
        if !cx.has_global::<Instrument>() {
            return None;
        }
        Some(&mut cx.get_global::<Instrument>().usb_gadget)
    }
    fn badge(&self) -> &'static str {
        match self.engine.state {
            DeviceState::Detached => "DISCONNECTED",
            DeviceState::Attached => "ATTACHED",
            DeviceState::Default => "RESET",
            DeviceState::Addressed(_) => "ADDRESSED",
            DeviceState::Configured(_) if self.engine.speed == Speed::High => "CONFIGURED HS",
            DeviceState::Configured(_) => "CONFIGURED FS",
            DeviceState::Suspended => "SUSPENDED",
        }
    }
    fn message(&self) -> &str {
        if !self.sim && self.hardware.is_none() {
            AWAITING
        } else {
            &self.notice
        }
    }
    fn surface(&self) -> GadgetProfile {
        if self.engine.profile == CompositeDebug {
            self.tab
        } else {
            self.engine.profile
        }
    }
    fn reset_controls(&mut self) {
        self.input_generation += 1;
        self.keys.clear();
        self.modifiers = 0;
        self.buttons = 0;
        self.sustain = false;
        self.timed.clear();
        self.last_note.clear();
    }
    /// Clear held reports when a finger loses its surface or the window gives up focus.
    pub(super) fn release_inputs(&mut self) {
        if matches!(self.engine.state, DeviceState::Configured(_)) {
            if self.engine.profile.keyboard() && (!self.keys.is_empty() || self.modifiers != 0) {
                let r = self.engine.keyboard(BootKeyboardReport::default());
                self.feedback(r);
            }
            if self.engine.profile.mouse() && self.buttons != 0 {
                let r = self.engine.mouse(MouseReport::default());
                self.feedback(r);
            }
            if self.engine.profile.midi() && (self.surface() == UsbMidi || !self.timed.is_empty()) {
                for cc in [64, 123] {
                    let r = self.engine.midi(MidiEventPacket::control_change(0, cc, 0));
                    self.feedback(r);
                }
            }
        }
        self.reset_controls();
        self.rev += 1;
    }
    fn detach(&mut self) -> UsbResult {
        if self.sim {
            self.engine.disconnect(&mut self.host)?
        } else if let Some(t) = self.hardware.as_deref_mut() {
            self.engine.disconnect(t)?
        }
        self.reset_controls();
        Ok(())
    }
    fn connect(&mut self) -> UsbResult {
        self.reset_controls();
        self.notice.clear();
        if self.sim {
            self.engine.connect(&mut self.host)?;
            self.host.enumerate(&mut self.engine)
        } else if let Some(t) = self.hardware.as_deref_mut() {
            self.engine.connect(t)
        } else {
            Ok(())
        }
    }
    fn select(&mut self, p: GadgetProfile) -> UsbResult {
        if p == self.engine.profile {
            return Ok(());
        }
        let live = self.engine.state != DeviceState::Detached;
        self.detach()?;
        self.engine.profile = p;
        self.tab = HidKeyboard;
        if live {
            self.connect()?
        }
        Ok(())
    }
    fn toggle(&mut self) -> UsbResult {
        self.detach()?;
        self.sim = !self.sim;
        self.notice.clear();
        if self.sim {
            self.connect()?
        }
        Ok(())
    }
    pub(super) fn close(&mut self) {
        if self.open {
            let result = self.detach();
            self.feedback(result);
            self.open = false;
        }
    }
    fn feedback(&mut self, result: UsbResult) {
        match result {
            Ok(()) => {}
            Err(UsbError::Disconnected) => self.notice = "Connect the device to send a report".into(),
            Err(e) => self.notice = format!("USB transfer failed · {e:?}"),
        }
        self.rev += 1;
    }
    fn report_key(&mut self) -> UsbResult {
        let mut keys = [0; 6];
        if self.keys.len() > 6 {
            keys.fill(1)
        } else {
            keys[..self.keys.len()].copy_from_slice(&self.keys)
        }
        self.engine.keyboard(BootKeyboardReport {
            modifiers: self.modifiers,
            keys,
        })
    }
    fn key(&mut self, k: u8, down: bool) -> UsbResult {
        self.keys.retain(|&v| v != k);
        if down {
            self.keys.push(k)
        }
        self.report_key()
    }
    fn tap(&mut self, k: u8, mods: u8) -> UsbResult {
        let mut r = BootKeyboardReport {
            modifiers: mods,
            ..Default::default()
        };
        r.keys[0] = k;
        self.engine.keyboard(r)?;
        self.report_key()
    }
    pub(super) fn note(&mut self, n: u8, down: bool) {
        let p = if down {
            MidiEventPacket::note_on(0, n, self.velocity)
        } else {
            MidiEventPacket::note_off(0, n, 0)
        };
        self.last_note = format!("{}  {n}", p.summary());
        let r = self.engine.midi(p);
        self.feedback(r)
    }
    pub(super) fn motion(&mut self, dx: i32, dy: i32) {
        self.delta = (dx, dy);
        let (mut x, mut y) = (dx, dy);
        while x != 0 || y != 0 {
            let (a, b) = (x.clamp(-127, 127), y.clamp(-127, 127));
            let r = self.engine.mouse(MouseReport {
                buttons: self.buttons,
                dx: a as i8,
                dy: b as i8,
                wheel: 0,
            });
            if r.is_err() {
                self.feedback(r);
                break;
            }
            x -= a;
            y -= b;
        }
        self.rev += 1;
    }
    fn line(&mut self, s: String) {
        if self.console.len() == 128 {
            self.console.pop_front();
        }
        self.console.push_back(s);
    }
    fn service(&mut self) -> UsbResult {
        let now = Instant::now();
        let elapsed = now
            .duration_since(self.last_service)
            .as_millis()
            .min(u128::from(u32::MAX)) as u32;
        self.last_service += Duration::from_millis(u64::from(elapsed));
        self.engine.advance_ms(elapsed);
        while self.timed.front().is_some_and(|(at, _)| *at <= now) {
            if let Some((_, p)) = self.timed.pop_front() {
                self.engine.midi(p)?
            }
        }
        // Yield after a burst. Pending controller events remain in its ring for the next turn.
        for _ in 0..64 {
            let progressed = if self.sim {
                self.engine.step(&mut self.host)?
            } else if let Some(t) = self.hardware.as_deref_mut() {
                self.engine.step(t)?
            } else {
                false
            };
            if !progressed {
                break;
            }
        }
        if self.sim {
            while let Some((ep, bytes)) = self.host.received.pop_front() {
                if self.engine.profile == CdcSerial && ep == SERIAL_IN {
                    self.host.send_out(&mut self.engine, SERIAL_OUT, &bytes)?
                }
            }
        }
        if !self.engine.serial_rx.is_empty() {
            let bytes = self.engine.serial_rx.drain(..).collect::<Vec<_>>();
            self.line(format!("RX  {}", String::from_utf8_lossy(&bytes).trim_end()));
        }
        while let Some(p) = self.engine.midi_rx.pop_front() {
            self.last_note = format!("Host · {}  {}", p.summary(), p.0[2])
        }
        Ok(())
    }
    fn sequence(&mut self, arp: bool) -> UsbResult {
        if !matches!(self.engine.state, DeviceState::Configured(_)) {
            return Err(UsbError::Disconnected);
        }
        let start = Instant::now();
        let root = 12 * (self.octave + 1);
        for (i, n) in [root, root + 4, root + 7].into_iter().enumerate() {
            let at = start + Duration::from_millis(if arp { i as u64 * 160 } else { 0 });
            self.timed
                .push_back((at, MidiEventPacket::note_on(0, n, self.velocity)));
            self.timed.push_back((
                at + Duration::from_millis(if arp { 145 } else { 400 }),
                MidiEventPacket::note_off(0, n, 0),
            ));
        }
        self.timed.make_contiguous().sort_by_key(|v| v.0);
        Ok(())
    }
    fn endpoints(&self) -> String {
        let mut s = format!("Addr {}  ·  EP0 control", self.engine.address);
        if matches!(self.engine.state, DeviceState::Configured(_)) {
            let cfg = configuration(self.engine.profile, self.engine.speed);
            makepad_os_dwc3_gadget::descriptors::for_each_endpoint(&cfg, |ep| {
                let _ = write!(
                    s,
                    "  ·  EP{} {}",
                    ep & 15,
                    if ep & 128 == 0 { "OUT" } else { "IN" }
                );
            });
        }
        s
    }
    fn packets(&self) -> String {
        let mut out = String::new();
        for e in self
            .engine
            .telemetry
            .events()
            .rev()
            .filter(|e| match self.filter {
                1 => e.dir == Direction::Setup,
                2 => matches!(e.dir, Direction::In | Direction::Out),
                _ => true,
            })
        {
            let d = match e.dir {
                Direction::Setup => "SETUP",
                Direction::In => "IN",
                Direction::Out => "OUT",
                Direction::Bus => "BUS",
            };
            let _ = writeln!(out, "#{}  EP{}  {}  {}", e.seq, e.ep & 15, d, e.summary);
            if e.len > 0 {
                out.push_str("  [");
                for (i, b) in e.payload[..usize::from(e.len)].iter().enumerate() {
                    if i > 0 {
                        out.push(' ')
                    }
                    let _ = write!(out, "{b:02X}");
                }
                if e.wire_len > usize::from(e.len) {
                    out.push_str(" …")
                }
                out.push_str("]\n")
            }
        }
        out
    }
}
impl Instrument {
    pub(super) fn usb_menu(&mut self, open: bool) {
        if open {
            if self.fixture.armed() || self.replay.open {
                return;
            }
            self.audio.visibility(false);
            self.fixture.open = false;
            self.fra.open = false;
            self.generator_open = false;
            self.trigger_menu = false;
            if self.raw.source.is_some() {
                self.close_raw()
            }
            self.focus = false;
            if !self.usb_gadget.open && self.usb_gadget.sim {
                let r = self.usb_gadget.connect();
                self.usb_gadget.feedback(r);
            }
            self.usb_gadget.open = true;
        } else {
            self.usb_gadget.close()
        }
        self.dirty = true;
    }
}
pub(super) fn install(vm: &mut ScriptVm, module: ScriptObject) {
    vm.add_method(
        module,
        id_lut!(usb_device_open),
        script_args!(open = NIL),
        |vm, args| {
            let Some(open) = vm.value(args, id!(open)).as_bool() else {
                return script_err_invalid_args!(vm.trap(), "Expected menu visibility");
            };
            vm.with_cx_mut(|cx| {
                let s = cx.get_global::<Instrument>();
                s.usb_menu(open);
                s.usb_gadget.open == open
            })
            .into()
        },
    );
    vm.add_method(module, id_lut!(usb_device_status), script_args!(), |vm, _| {
        status(vm)
    });
}
pub(super) fn status(vm: &mut ScriptVm) -> ScriptValue {
    let Some((open, sim, badge, profile, message, seq)) = vm.with_cx(|cx| {
        let p = &cx.get_global_ref::<Instrument>()?.usb_gadget;
        Some((
            p.open,
            p.sim,
            p.badge(),
            p.engine.profile.product(),
            p.message().to_string(),
            p.engine.telemetry.sequence(),
        ))
    }) else {
        return NIL;
    };
    let obj = vm.new_object();
    vm.set_value_def(obj, id_lut!(open), open);
    vm.set_value_def(obj, id_lut!(host_sim), sim);
    for (key, s) in [
        (id_lut!(state), badge),
        (id_lut!(profile), profile),
        (id_lut!(message), message.as_str()),
    ] {
        let v = vm.new_string(s);
        vm.set_value_def(obj, key, v);
    }
    vm.set_value_def(obj, id_lut!(sequence), seq as f64);
    obj.into()
}

#[path = "usb_gadget_controls.rs"]
mod controls;

impl App {
    pub(super) fn tick_usb_gadget(&mut self, cx: &mut Cx) -> bool {
        let p = &mut cx.get_global::<Instrument>().usb_gadget;
        if !p.open {
            if self.shown_usb.take().is_some() {
                self.panel
                    .widget(cx, ids!(usb_gadget_workspace))
                    .set_visible(cx, false);
                self.panel
                    .widget(cx, ids!(instrument_workspace))
                    .set_visible(cx, true);
                self.panel.redraw(cx);
            }
            return false;
        }
        let r = p.service();
        if r.is_err() {
            p.feedback(r)
        }
        let stamp = (p.rev, p.engine.telemetry.sequence());
        if self.shown_usb == Some(stamp) {
            return true;
        }
        let first = self.shown_usb.is_none();
        let rebuild_log = first || p.log_dirty || self.shown_usb.is_some_and(|(_, seq)| seq != stamp.1);
        p.log_dirty = false;
        let packets = rebuild_log.then(|| p.packets());
        self.shown_usb = Some(stamp);
        let sim = p.sim;
        let filter = p.filter;
        let surface = p.surface();
        let profile = p.engine.profile;
        let leds = p.engine.leds;
        let mods = p.modifiers;
        let sustain = p.sustain;
        let buttons = p.buttons;
        let c = p.engine.telemetry.counters;
        let coding = p.engine.coding;
        let lines = p.engine.lines;
        let parity = ["N", "O", "E", "M", "S"][usize::from(coding.parity)];
        let stops = ["1", "1.5", "2"][usize::from(coding.stop_bits)];
        let message = p.message().to_string();
        let labels = [
            (ids!(usb_badge), p.badge().into()),
            (
                ids!(usb_counts),
                format!(
                    "TX {} B / {} pkt   RX {} B / {} pkt",
                    c.tx_bytes, c.tx_packets, c.rx_bytes, c.rx_packets
                ),
            ),
            (
                ids!(usb_connect),
                if p.engine.state == DeviceState::Detached {
                    "Connect".into()
                } else {
                    "Re-Enumerate".into()
                },
            ),
            (
                ids!(usb_host),
                format!("Host Sim {}", if sim { "●" } else { "○" }),
            ),
            (ids!(usb_notice), message.clone()),
            (ids!(usb_oct), p.octave.to_string()),
            (ids!(usb_vel), p.velocity.to_string()),
            (ids!(usb_mod), format!("Mod · {}", p.modulation)),
            (ids!(usb_cut), format!("Cutoff · {}", p.cutoff)),
            (ids!(usb_bend), format!("Bend · {:+}", i32::from(p.bend) - 8192)),
            (ids!(usb_note), p.last_note.clone()),
            (
                ids!(usb_delta),
                format!("dX {:+}   dY {:+}", p.delta.0, p.delta.1),
            ),
            (
                ids!(usb_lines),
                format!(
                    "{} DTR   {} RTS   {} {}{}{}",
                    if lines.dtr { "●" } else { "○" },
                    if lines.rts { "●" } else { "○" },
                    coding.baud,
                    coding.data_bits,
                    parity,
                    stops
                ),
            ),
            (ids!(usb_endpoints), p.endpoints()),
            (
                ids!(usb_console),
                p.console
                    .iter()
                    .rev()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
        ];
        if let Some(log) = packets {
            self.panel.widget(cx, ids!(usb_packets)).set_text(cx, &log);
        }
        if first {
            self.settings_system = true;
            self.settings_logic = false;
            self.settings_swipe = None;
            for id in [
                ids!(audio_workspace),
                ids!(fixture_workspace),
                ids!(instrument_workspace),
            ] {
                self.panel.widget(cx, id).set_visible(cx, false)
            }
            self.panel
                .widget(cx, ids!(usb_gadget_workspace))
                .set_visible(cx, true);
        }
        for (id, on) in [
            (ids!(usb_tabs), profile == CompositeDebug),
            (ids!(usb_keys), surface == HidKeyboard),
            (ids!(usb_music), surface == UsbMidi),
            (ids!(usb_pointer), surface == HidMouse),
            (ids!(usb_terminal), surface == CdcSerial),
            (ids!(usb_notice), !message.is_empty()),
            (ids!(usb_host_led), sim),
            (ids!(usb_host_serial), sim),
            (ids!(usb_host_midi), sim),
        ] {
            self.panel.widget(cx, id).set_visible(cx, on);
        }
        for (id, text) in labels {
            self.panel.widget(cx, id).set_text(cx, &text);
        }
        for (id, p) in PROFILES {
            highlight_button(cx, &self.panel, id, p == profile)
        }
        for (id, p) in TABS {
            highlight_button(cx, &self.panel, id, p == surface)
        }
        for (id, mask) in MODS {
            highlight_button(cx, &self.panel, id, mods & mask != 0)
        }
        for (id, on) in [
            (ids!(usb_host), sim),
            (ids!(usb_sustain), sustain),
            (ids!(usb_all), filter == 0),
            (ids!(usb_setup), filter == 1),
            (ids!(usb_data), filter == 2),
            (ids!(usb_left), buttons & 1 != 0),
            (ids!(usb_right), buttons & 2 != 0),
            (ids!(usb_middle), buttons & 4 != 0),
            (ids!(usb_caps), leds.caps()),
            (ids!(usb_num), leds.num()),
            (ids!(usb_scrl), leds.scroll()),
        ] {
            highlight_button(cx, &self.panel, id, on)
        }
        self.panel.widget(cx, ids!(usb_gadget_workspace)).redraw(cx);
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unbound_port_and_simulator_have_independent_connection_state() {
        let mut p = Panel::default();
        p.sim = false;
        p.connect().unwrap();
        assert_eq!(p.message(), AWAITING);
        assert_eq!(p.badge(), "DISCONNECTED");
        p.toggle().unwrap();
        assert_eq!(p.badge(), "CONFIGURED HS");
        p.select(CdcSerial).unwrap();
        p.engine.serial(b"PING").unwrap();
        p.service().unwrap();
        assert!(p.console.iter().any(|s| s == "RX  PING"));
        p.toggle().unwrap();
        assert_eq!(p.message(), AWAITING);
        assert_eq!(p.engine.address, 0);
    }
}
