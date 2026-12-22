#![forbid(unsafe_code)]
use super::{panel_state::Text, *};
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
const PROFILES: [(GadgetProfile, &str); 5] = [(HidKeyboard, "keyboard"), (UsbMidi, "midi"), (HidMouse, "mouse"), (CdcSerial, "serial"), (CompositeDebug, "composite")];

fn profile_name(profile: GadgetProfile) -> &'static str {
    PROFILES.iter().find(|(known, _)| *known == profile).map_or("", |(_, name)| name)
}

fn named_profile(name: &str) -> Option<GadgetProfile> {
    PROFILES.iter().find(|(_, known)| *known == name).map(|(profile, _)| *profile)
}

/// `mod.dso.state.usb`: the USB device the port acts as.
#[derive(ScriptState)]
pub struct UsbState {
    badge: &'static str,
    connected: bool,
    /// A host in this app takes the place of the port.
    simulated: bool,
    notice: Arc<str>,
    counts: Text<[u64; 4]>,
    /// A `PROFILES` name.
    profile: &'static str,
    /// The controls shown: the profile's, or the one chosen of a composite device.
    surface: &'static str,
    modifiers: u8,
    caps: bool,
    num: bool,
    scroll: bool,
    note: Arc<str>,
    octave: u8,
    velocity: u8,
    modulation: u8,
    cutoff: u8,
    bend: Text<i32>,
    sustain: bool,
    buttons: u8,
    delta: Text<(i32, i32)>,
    lines: Arc<str>,
    console: Arc<str>,
    typed: Arc<str>,
    endpoints: Arc<str>,
    /// "all", "setup" or "data".
    filter: &'static str,
    packets: Arc<str>,
}

const FILTERS: [&str; 3] = ["all", "setup", "data"];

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
    log: Arc<str>,
    /// Serial text not sent yet.
    typed: Arc<str>,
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
            log: "".into(),
            typed: "".into(),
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
    pub(super) fn hold_key(&mut self, key: u8, down: bool) {
        let result = self.key(key, down);
        self.feedback(result)
    }
    pub(super) fn hold_button(&mut self, mask: u8, down: bool) {
        if down { self.buttons |= mask } else { self.buttons &= !mask }
        let result = self.engine.mouse(MouseReport { buttons: self.buttons, ..Default::default() });
        self.feedback(result)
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
pub use controls::UsbCmd;

impl App {
    fn usb_state(&self, p: &Panel) -> UsbState {
        let c = p.engine.telemetry.counters;
        let (coding, lines) = (p.engine.coding, p.engine.lines);
        let lamp = |on: bool| if on { "●" } else { "○" };
        let parity = ["N", "O", "E", "M", "S"][usize::from(coding.parity)];
        let stops = ["1", "1.5", "2"][usize::from(coding.stop_bits)];
        UsbState {
            badge: p.badge(),
            connected: p.engine.state != DeviceState::Detached,
            simulated: p.sim,
            notice: p.message().into(),
            counts: Text([c.tx_bytes, c.tx_packets, c.rx_bytes, c.rx_packets],
                |[sent, out, received, inward]| format!("TX {sent} B / {out} pkt   RX {received} B / {inward} pkt")),
            profile: profile_name(p.engine.profile),
            surface: profile_name(p.surface()),
            modifiers: p.modifiers,
            caps: p.engine.leds.caps(),
            num: p.engine.leds.num(),
            scroll: p.engine.leds.scroll(),
            note: p.last_note.as_str().into(),
            octave: p.octave,
            velocity: p.velocity,
            modulation: p.modulation,
            cutoff: p.cutoff,
            bend: Text(i32::from(p.bend) - 8192, |bend| format!("Bend · {bend:+}")),
            sustain: p.sustain,
            buttons: p.buttons,
            delta: Text(p.delta, |(x, y)| format!("dX {x:+}   dY {y:+}")),
            lines: format!("{} DTR   {} RTS   {} {}{parity}{stops}", lamp(lines.dtr), lamp(lines.rts), coding.baud, coding.data_bits).into(),
            console: p.console.iter().rev().map(String::as_str).collect::<Vec<_>>().join("\n").into(),
            typed: p.typed.clone(),
            endpoints: p.endpoints().into(),
            filter: FILTERS[usize::from(p.filter)],
            packets: p.log.clone(),
        }
    }

    pub(super) fn tick_usb_gadget(&mut self, cx: &mut Cx) -> bool {
        let state = cx.get_global::<Instrument>();
        let p = &mut state.usb_gadget;
        if !p.open {
            state.dirty |= self.shown_usb.take().is_some();
            return false;
        }
        let r = p.service();
        if r.is_err() {
            p.feedback(r)
        }
        let stamp = (p.rev, p.engine.telemetry.sequence());
        let shown = self.shown_usb.replace(stamp);
        if shown == Some(stamp) { return true; }
        if std::mem::take(&mut p.log_dirty) || shown.is_none_or(|(_, seq)| seq != stamp.1) { p.log = p.packets().into(); }
        if shown.is_none() {
            (self.settings_system, self.settings_logic, self.settings_swipe) = (true, false, None);
            let now = self.panel_state(state, Some("usb"), false, None);
            cx.publish_state(now);
        }
        let now = self.usb_state(&cx.get_global::<Instrument>().usb_gadget);
        cx.publish_state(now);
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
