#![forbid(unsafe_code)]
use super::*;

/// `mod.dso.send.usb`. A `bool` is a step up. `UsbGadgetHold` holds the keys and buttons.
#[derive(Script, ScriptHook, Clone, Debug, PartialEq)]
pub enum UsbCmd {
    #[pick] Open,
    Close,
    Connect,
    Host,
    #[live(Default::default())] Profile(String),
    #[live(Default::default())] Surface(String),
    #[live(Default::default())] Filter(String),
    ClearLog,
    #[live(0)] Modifier(u32),
    Hello,
    Copy,
    Enter,
    Tab,
    Arrows,
    HostLeds,
    #[live(false)] Octave(bool),
    #[live(false)] Velocity(bool),
    Modulation,
    Cutoff,
    Bend,
    Sustain,
    Chord,
    Arpeggio,
    HostNote,
    #[live(false)] Scroll(bool),
    #[live(Default::default())] Type(String),
    Send,
    // Sends a line of its own.
    #[live(Default::default())] Line(String),
    HostSerial,
}
impl Panel {
    fn command(&mut self, c: &UsbCmd) -> UsbResult {
        match *c {
            UsbCmd::Open | UsbCmd::Close => Ok(()),
            UsbCmd::Connect => self.connect(),
            UsbCmd::Host => self.toggle(),
            UsbCmd::Profile(ref name) => named_profile(name).map_or(Ok(()), |p| self.select(p)),
            UsbCmd::Surface(ref name) => {
                if let Some(p) = named_profile(name).filter(|p| self.tab != *p) {
                    self.release_inputs();
                    self.tab = p;
                }
                Ok(())
            }
            UsbCmd::Filter(ref name) => {
                self.log_dirty = true;
                self.filter = FILTERS.iter().position(|known| known == name).unwrap_or(0) as u8;
                Ok(())
            }
            UsbCmd::ClearLog => {
                self.log_dirty = true;
                self.engine.telemetry.clear();
                Ok(())
            }
            UsbCmd::Modifier(mask) => {
                self.modifiers ^= mask as u8 & 15;
                self.report_key()
            }
            UsbCmd::Hello => {
                for (k, m) in [(11, 2), (8, 0), (15, 0), (15, 0), (18, 0)] {
                    self.tap(k, m)?
                }
                Ok(())
            }
            UsbCmd::Copy => self.tap(6, 1),
            UsbCmd::Enter => self.tap(40, self.modifiers),
            UsbCmd::Tab => self.tap(43, self.modifiers),
            UsbCmd::Arrows => {
                for key in [80, 82, 79, 81] {
                    self.tap(key, self.modifiers)?
                }
                Ok(())
            }
            UsbCmd::HostLeds => {
                let v = (self.engine.leds.0 + 1) & 7;
                self.host.leds(&mut self.engine, v)
            }
            UsbCmd::Octave(up) => {
                self.octave = (self.octave as i8 + if up { 1 } else { -1 }).clamp(0, 7) as u8;
                Ok(())
            }
            UsbCmd::Velocity(up) => {
                self.velocity = (i16::from(self.velocity) + if up { 8 } else { -8 }).clamp(1, 127) as u8;
                Ok(())
            }
            UsbCmd::Modulation => {
                self.modulation = next_cc(self.modulation);
                self.engine
                    .midi(MidiEventPacket::control_change(0, 1, self.modulation))
            }
            UsbCmd::Cutoff => {
                self.cutoff = next_cc(self.cutoff);
                self.engine
                    .midi(MidiEventPacket::control_change(0, 74, self.cutoff))
            }
            UsbCmd::Bend => {
                self.bend = match self.bend {
                    8192 => 16383,
                    16383 => 0,
                    _ => 8192,
                };
                self.engine.midi(MidiEventPacket::pitch_bend(0, self.bend))
            }
            UsbCmd::Sustain => {
                self.sustain = !self.sustain;
                self.engine.midi(MidiEventPacket::control_change(
                    0,
                    64,
                    if self.sustain { 127 } else { 0 },
                ))
            }
            UsbCmd::Chord => self.sequence(false),
            UsbCmd::Arpeggio => self.sequence(true),
            UsbCmd::HostNote => self.host.send_out(
                &mut self.engine,
                MIDI_OUT,
                &MidiEventPacket::note_on(0, 60, self.velocity).0,
            ),
            UsbCmd::Scroll(up) => self.engine.mouse(MouseReport {
                buttons: self.buttons,
                wheel: if up { 1 } else { -1 },
                ..Default::default()
            }),
            UsbCmd::Type(ref text) => { self.typed = text.as_str().into(); Ok(()) }
            UsbCmd::Send => {
                let text = std::mem::replace(&mut self.typed, "".into());
                self.send(&text)
            }
            UsbCmd::Line(ref line) => self.send(&format!("{line}\r\n")),
            UsbCmd::HostSerial => self.host.send_out(&mut self.engine, SERIAL_OUT, b"Host OUT\r\n"),
        }
    }
    fn send(&mut self, text: &str) -> UsbResult {
        self.engine.serial(text.as_bytes())?;
        self.line(format!("TX  {}", text.trim_end()));
        Ok(())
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
    pub(crate) fn usb_command(&mut self, cx: &mut Cx, cmd: &UsbCmd) {
        let s = cx.get_global::<Instrument>();
        if *cmd == UsbCmd::Open { s.usb_menu(true); }
        if !s.usb_gadget.open { return; }
        if *cmd == UsbCmd::Close { return s.usb_menu(false); }
        let result = s.usb_gadget.command(cmd);
        s.usb_gadget.feedback(result);
        s.dirty = true;
    }
}

#[test]
fn a_command_drives_the_device_it_is_connected_as() {
    use UsbCmd as C;
    let mut p = Panel::default();
    p.connect().unwrap();
    p.command(&C::Profile("composite".into())).unwrap();
    for (cmd, surface) in [(C::Surface("mouse".into()), HidMouse), (C::Surface("no such surface".into()), HidMouse), (C::Surface("midi".into()), UsbMidi)] {
        p.command(&cmd).unwrap();
        assert_eq!(p.surface(), surface, "{cmd:?}");
    }
    p.command(&C::Profile("serial".into())).unwrap();
    p.command(&C::Type("PING".into())).unwrap();
    p.command(&C::Send).unwrap();
    assert_eq!((&*p.typed, p.console.back().map(String::as_str)), ("", Some("TX  PING")));
    p.command(&C::Profile("mouse".into())).unwrap();
    p.hold_button(1, true);
    p.hold_button(4, true);
    p.hold_button(1, false);
    assert_eq!(p.buttons, 4);
    p.release_inputs();
    assert_eq!(p.buttons, 0);
}
