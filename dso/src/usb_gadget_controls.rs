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
/// What a click on this button asks for.
fn command(id: LiveId) -> Option<Command> {
    use Command::*;
    Some(match id {
        id!(usb_connect) => Connect,
        id!(usb_host) => Host,
        id!(usb_clear) => Clear,
        id!(usb_hello) => Hello,
        id!(usb_copy) => Copy,
        id!(usb_enter) => Enter,
        id!(usb_tab) => TabKey,
        id!(usb_arrows) => Arrows,
        id!(usb_host_led) => Leds,
        id!(usb_oct_less) => Octave(-1),
        id!(usb_oct_more) => Octave(1),
        id!(usb_vel_less) => Velocity(-8),
        id!(usb_vel_more) => Velocity(8),
        id!(usb_mod) => Mod,
        id!(usb_cut) => Cut,
        id!(usb_bend) => Bend,
        id!(usb_sustain) => Sustain,
        id!(usb_chord) => Chord(false),
        id!(usb_arp) => Chord(true),
        id!(usb_host_midi) => HostMidi,
        id!(usb_up) => Scroll(1),
        id!(usb_down) => Scroll(-1),
        id!(usb_host_serial) => HostSerial,
        id!(usb_at) => Send("AT\r\n".into()),
        id!(usb_ping) => Send("PING\r\n".into()),
        id!(usb_idn) => Send("*IDN?\r\n".into()),
        _ => return choice_of(&PROFILES, id).map(Profile)
            .or_else(|| choice_of(&TABS, id).map(Tab))
            .or_else(|| choice_of(&MODS, id).map(Modifier))
            .or_else(|| choice_of(&FILTERS, id).map(Filter)),
    })
}
impl App {
    pub(crate) fn handle_usb_gadget(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        let clicks = self.panel.clicks(cx, actions);
        if clicks.as_slice().contains(&id!(usb_device_open)) {
            inst(cx).usb_menu(true);
            return true;
        }
        if !inst(cx).usb_gadget.open {
            return false;
        }
        let mut commands = Vec::new();
        let input = self.panel.text_input(cx, ids!(usb_text));
        let mut send = input.returned(actions).is_some();
        for id in clicks {
            if id == id!(usb_back) {
                inst(cx).usb_menu(false);
                return true;
            }
            send |= id == id!(usb_send);
            commands.extend(command(id));
        }
        if send {
            commands.push(Command::Send(input.text()));
            input.set_text(cx, "");
        }
        for (id, mask) in [(ids!(usb_left), 1), (ids!(usb_middle), 4), (ids!(usb_right), 2)] {
            let b = self.panel.button(cx, id);
            if b.pressed(actions) {
                commands.push(Command::Button(mask, true))
            }
            if b.released(actions) || b.clicked(actions) {
                commands.push(Command::Button(mask, false))
            }
        }
        for &(id, k) in KEY_IDS {
            let b = self.panel.button(cx, id);
            if b.pressed(actions) {
                commands.push(Command::Key(k, true))
            }
            if b.released(actions) || b.clicked(actions) {
                commands.push(Command::Key(k, false))
            }
        }
        if !commands.is_empty() {
            let s = edit(cx);
            for c in commands {
                let r = s.usb_gadget.command(c);
                s.usb_gadget.feedback(r)
            }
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
