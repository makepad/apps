#![forbid(unsafe_code)]
use super::*;

enum Command {
    Connect,
    Host,
    Profile(GadgetProfile),
    Tab(GadgetProfile),
    Filter(u8),
    Clear,
    Modifier(u8),
    Key(u8, bool),
    Hello,
    Copy,
    Enter,
    TabKey,
    Arrows,
    Leds,
    Octave(i8),
    Velocity(i8),
    Mod,
    Cut,
    Bend,
    Sustain,
    Chord(bool),
    HostMidi,
    Button(u8, bool),
    Scroll(i8),
    Send(String),
    HostSerial,
}
impl Panel {
    fn command(&mut self, c: Command) -> UsbResult {
        use Command::*;
        match c {
            Connect => self.connect(),
            Host => self.toggle(),
            Profile(p) => self.select(p),
            Tab(p) => {
                if self.tab != p {
                    self.release_inputs();
                    self.tab = p;
                }
                Ok(())
            }
            Filter(f) => {
                self.log_dirty = true;
                self.filter = f;
                Ok(())
            }
            Clear => {
                self.log_dirty = true;
                self.engine.telemetry.clear();
                Ok(())
            }
            Modifier(m) => {
                self.modifiers ^= m;
                self.report_key()
            }
            Key(k, down) => self.key(k, down),
            Hello => {
                for (k, m) in [(11, 2), (8, 0), (15, 0), (15, 0), (18, 0)] {
                    self.tap(k, m)?
                }
                Ok(())
            }
            Copy => self.tap(6, 1),
            Enter => self.tap(40, self.modifiers),
            TabKey => self.tap(43, self.modifiers),
            Arrows => {
                for key in [80, 82, 79, 81] {
                    self.tap(key, self.modifiers)?
                }
                Ok(())
            }
            Leds => {
                let v = (self.engine.leds.0 + 1) & 7;
                self.host.leds(&mut self.engine, v)
            }
            Octave(d) => {
                self.octave = (self.octave as i8 + d).clamp(0, 7) as u8;
                Ok(())
            }
            Velocity(d) => {
                self.velocity = (i16::from(self.velocity) + i16::from(d)).clamp(1, 127) as u8;
                Ok(())
            }
            Mod => {
                self.modulation = next_cc(self.modulation);
                self.engine
                    .midi(MidiEventPacket::control_change(0, 1, self.modulation))
            }
            Cut => {
                self.cutoff = next_cc(self.cutoff);
                self.engine
                    .midi(MidiEventPacket::control_change(0, 74, self.cutoff))
            }
            Bend => {
                self.bend = match self.bend {
                    8192 => 16383,
                    16383 => 0,
                    _ => 8192,
                };
                self.engine.midi(MidiEventPacket::pitch_bend(0, self.bend))
            }
            Sustain => {
                self.sustain = !self.sustain;
                self.engine.midi(MidiEventPacket::control_change(
                    0,
                    64,
                    if self.sustain { 127 } else { 0 },
                ))
            }
            Chord(arp) => self.sequence(arp),
            HostMidi => self.host.send_out(
                &mut self.engine,
                MIDI_OUT,
                &MidiEventPacket::note_on(0, 60, self.velocity).0,
            ),
            Button(mask, down) => {
                if down {
                    self.buttons |= mask
                } else {
                    self.buttons &= !mask
                }
                self.engine.mouse(MouseReport {
                    buttons: self.buttons,
                    ..Default::default()
                })
            }
            Scroll(wheel) => self.engine.mouse(MouseReport {
                buttons: self.buttons,
                wheel,
                ..Default::default()
            }),
            Send(s) => {
                self.engine.serial(s.as_bytes())?;
                self.line(format!("TX  {}", s.trim_end()));
                Ok(())
            }
            HostSerial => self.host.send_out(&mut self.engine, SERIAL_OUT, b"Host OUT\r\n"),
        }
    }
}
fn next_cc(v: u8) -> u8 {
    if v == 127 {
        0
    } else {
        v.saturating_add(16).min(127)
    }
}
impl App {
    pub(crate) fn handle_usb_gadget(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        let panel = self.panel.clone();
        let clicked = |cx: &mut Cx, id: &[LiveId]| panel.button(cx, id).clicked(actions);
        if clicked(cx, ids!(usb_device_open)) {
            cx.get_global::<Instrument>().usb_menu(true);
            return true;
        }
        if !cx.get_global::<Instrument>().usb_gadget.open {
            return false;
        }
        if clicked(cx, ids!(usb_back)) {
            cx.get_global::<Instrument>().usb_menu(false);
            return true;
        }
        let mut commands = Vec::new();
        for (id, p) in PROFILES {
            if clicked(cx, id) {
                commands.push(Command::Profile(p))
            }
        }
        for (id, p) in TABS {
            if clicked(cx, id) {
                commands.push(Command::Tab(p))
            }
        }
        for (id, m) in MODS {
            if clicked(cx, id) {
                commands.push(Command::Modifier(m))
            }
        }
        let input = panel.text_input(cx, ids!(usb_text));
        if clicked(cx, ids!(usb_send)) || input.returned(actions).is_some() {
            commands.push(Command::Send(input.text()));
            input.set_text(cx, "");
        }
        use Command::*;
        for (id, c) in [
            (ids!(usb_connect), Connect),
            (ids!(usb_host), Host),
            (ids!(usb_all), Filter(0)),
            (ids!(usb_setup), Filter(1)),
            (ids!(usb_data), Filter(2)),
            (ids!(usb_clear), Clear),
            (ids!(usb_hello), Hello),
            (ids!(usb_copy), Copy),
            (ids!(usb_enter), Enter),
            (ids!(usb_tab), TabKey),
            (ids!(usb_arrows), Arrows),
            (ids!(usb_host_led), Leds),
            (ids!(usb_oct_less), Octave(-1)),
            (ids!(usb_oct_more), Octave(1)),
            (ids!(usb_vel_less), Velocity(-8)),
            (ids!(usb_vel_more), Velocity(8)),
            (ids!(usb_mod), Mod),
            (ids!(usb_cut), Cut),
            (ids!(usb_bend), Bend),
            (ids!(usb_sustain), Sustain),
            (ids!(usb_chord), Chord(false)),
            (ids!(usb_arp), Chord(true)),
            (ids!(usb_host_midi), HostMidi),
            (ids!(usb_up), Scroll(1)),
            (ids!(usb_down), Scroll(-1)),
            (ids!(usb_host_serial), HostSerial),
        ] {
            if clicked(cx, id) {
                commands.push(c)
            }
        }
        for (id, s) in [
            (ids!(usb_at), "AT"),
            (ids!(usb_ping), "PING"),
            (ids!(usb_idn), "*IDN?"),
        ] {
            if clicked(cx, id) {
                commands.push(Send(format!("{s}\r\n")))
            }
        }
        for (id, mask) in [(ids!(usb_left), 1), (ids!(usb_middle), 4), (ids!(usb_right), 2)] {
            let b = panel.button(cx, id);
            if b.pressed(actions) {
                commands.push(Button(mask, true))
            }
            if b.released(actions) || b.clicked(actions) {
                commands.push(Button(mask, false))
            }
        }
        for &(id, k) in KEY_IDS {
            let b = panel.button(cx, id);
            if b.pressed(actions) {
                commands.push(Key(k, true))
            }
            if b.released(actions) || b.clicked(actions) {
                commands.push(Key(k, false))
            }
        }
        if !commands.is_empty() {
            let s = cx.get_global::<Instrument>();
            for c in commands {
                let r = s.usb_gadget.command(c);
                s.usb_gadget.feedback(r)
            }
            s.dirty = true;
        }
        true
    }
}
const KEY_IDS: &[(&[LiveId], u8)] = &[
    (ids!(usb_key_1), 30),
    (ids!(usb_key_2), 31),
    (ids!(usb_key_3), 32),
    (ids!(usb_key_4), 33),
    (ids!(usb_key_5), 34),
    (ids!(usb_key_6), 35),
    (ids!(usb_key_7), 36),
    (ids!(usb_key_8), 37),
    (ids!(usb_key_9), 38),
    (ids!(usb_key_0), 39),
    (ids!(usb_key_q), 20),
    (ids!(usb_key_w), 26),
    (ids!(usb_key_e), 8),
    (ids!(usb_key_r), 21),
    (ids!(usb_key_t), 23),
    (ids!(usb_key_y), 28),
    (ids!(usb_key_u), 24),
    (ids!(usb_key_i), 12),
    (ids!(usb_key_o), 18),
    (ids!(usb_key_p), 19),
    (ids!(usb_key_a), 4),
    (ids!(usb_key_s), 22),
    (ids!(usb_key_d), 7),
    (ids!(usb_key_f), 9),
    (ids!(usb_key_g), 10),
    (ids!(usb_key_h), 11),
    (ids!(usb_key_j), 13),
    (ids!(usb_key_k), 14),
    (ids!(usb_key_l), 15),
    (ids!(usb_key_z), 29),
    (ids!(usb_key_x), 27),
    (ids!(usb_key_c), 6),
    (ids!(usb_key_v), 25),
    (ids!(usb_key_b), 5),
    (ids!(usb_key_n), 17),
    (ids!(usb_key_m), 16),
    (ids!(usb_space), 44),
];
