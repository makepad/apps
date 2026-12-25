//! PS/2 keyboards and mice, in both directions.
use super::*;

const CLK: usize = 0;
const DATA: usize = 1;
const DEVICE: usize = 0;
const KEYBOARD: u32 = 0;
const BYTES: u32 = 3;
pub const SPEC: Spec = Spec {
    name: "PS/2",
    aliases: &["PS2"],
    category: "Embedded",
    pins: &[pin("CLK", 0), pin("DATA", 1)],
    params: &[choice("device", KEYBOARD, &[(KEYBOARD, "Keyboard"), (1, "Mouse"), (2, "Wheel mouse"), (BYTES, "Plain bytes")])],
    lanes: &["Device", "Host"],
    decode,
};

/// The host holds the clock low at least 100 µs to speak. A clock's low lasts at most 50 µs.
const INHIBIT: f64 = 75e-6;
/// A device's clock never pauses this long inside a frame.
const PAUSE: f64 = 250e-6;

/// Keys of scan code set 2, which every keyboard starts with.
fn key(code: u8, extended: bool) -> &'static str {
    if extended {
        return match code {
            0x11 => "Right Alt", 0x14 => "Right Ctrl", 0x1F => "Left GUI", 0x27 => "Right GUI", 0x2F => "Menu",
            0x4A => "Keypad /", 0x5A => "Keypad Enter", 0x69 => "End", 0x6B => "Left", 0x6C => "Home",
            0x70 => "Insert", 0x71 => "Delete", 0x72 => "Down", 0x74 => "Right", 0x75 => "Up",
            0x7A => "Page Down", 0x7C => "Print Screen", 0x7D => "Page Up",
            _ => "",
        };
    }
    match code {
        0x01 => "F9", 0x03 => "F5", 0x04 => "F3", 0x05 => "F1", 0x06 => "F2", 0x07 => "F12", 0x09 => "F10", 0x0A => "F8",
        0x0B => "F6", 0x0C => "F4", 0x0D => "Tab", 0x0E => "`", 0x11 => "Left Alt", 0x12 => "Left Shift", 0x14 => "Left Ctrl",
        0x15 => "Q", 0x16 => "1", 0x1A => "Z", 0x1B => "S", 0x1C => "A", 0x1D => "W", 0x1E => "2", 0x21 => "C", 0x22 => "X",
        0x23 => "D", 0x24 => "E", 0x25 => "4", 0x26 => "3", 0x29 => "Space", 0x2A => "V", 0x2B => "F", 0x2C => "T", 0x2D => "R",
        0x2E => "5", 0x31 => "N", 0x32 => "B", 0x33 => "H", 0x34 => "G", 0x35 => "Y", 0x36 => "6", 0x3A => "M", 0x3B => "J",
        0x3C => "U", 0x3D => "7", 0x3E => "8", 0x41 => ",", 0x42 => "K", 0x43 => "I", 0x44 => "O", 0x45 => "0", 0x46 => "9",
        0x49 => ".", 0x4A => "/", 0x4B => "L", 0x4C => ";", 0x4D => "P", 0x4E => "-", 0x52 => "'", 0x54 => "[", 0x55 => "=",
        0x58 => "Caps Lock", 0x59 => "Right Shift", 0x5A => "Enter", 0x5B => "]", 0x5D => "\\", 0x61 => "ISO \\", 0x66 => "Backspace",
        0x69 => "Keypad 1", 0x6B => "Keypad 4", 0x6C => "Keypad 7", 0x70 => "Keypad 0", 0x71 => "Keypad .", 0x72 => "Keypad 2",
        0x73 => "Keypad 5", 0x74 => "Keypad 6", 0x75 => "Keypad 8", 0x76 => "Esc", 0x77 => "Num Lock", 0x78 => "F11",
        0x79 => "Keypad +", 0x7A => "Keypad 3", 0x7B => "Keypad -", 0x7C => "Keypad *", 0x7D => "Keypad 9", 0x7E => "Scroll Lock",
        0x83 => "F7",
        _ => "",
    }
}
fn command(byte: u8, mouse: bool) -> &'static str {
    match (byte, mouse) {
        (0xFF, _) => "Reset",
        (0xFE, _) => "Resend",
        (0xF6, _) => "Set defaults",
        (0xF5, _) => "Disable",
        (0xF4, _) => "Enable",
        (0xF2, _) => "Read ID",
        (0xF3, false) => "Set repeat rate",
        (0xF0, false) => "Select scan codes",
        (0xEE, false) => "Echo",
        (0xED, false) => "Set lights",
        (0xF3, true) => "Set sample rate",
        (0xF0, true) => "Set remote mode",
        (0xEB, true) => "Read data",
        (0xEA, true) => "Set stream mode",
        (0xE9, true) => "Status request",
        (0xE8, true) => "Set resolution",
        (0xE7, true) => "Scale 2:1",
        (0xE6, true) => "Scale 1:1",
        _ => "",
    }
}

/// What the bytes so far say about the next one from the device.
struct Meaning {
    device: u32,
    extended: bool,
    released: bool,
    /// Bytes left of the Pause key, which has a code of its own.
    pause: u8,
    /// The place in a mouse packet, and its first byte.
    place: u8,
    flags: u8,
    /// The host has spoken and the device has not answered yet.
    asked: bool,
}
impl Meaning {
    fn of(&mut self, byte: u8) -> Detail {
        let reply = match byte {
            0xFA => "acknowledge",
            0xFE => "resend",
            0xAA => "self-test passed",
            0xFC => "self-test failed",
            _ => "",
        };
        if self.device == BYTES {
            return Detail::None;
        }
        if std::mem::take(&mut self.asked) && !reply.is_empty() {
            return Detail::Text(reply);
        }
        if self.device != KEYBOARD {
            return self.mouse(byte);
        }
        if self.pause > 0 {
            self.pause -= 1;
            return Detail::Text("Pause");
        }
        match byte {
            0xE0 => self.extended = true,
            0xF0 => self.released = true,
            0xE1 => {
                self.pause = 7;
                return Detail::Text("Pause");
            }
            _ if !reply.is_empty() => return Detail::Text(reply),
            _ => {
                let (extended, released) = (std::mem::take(&mut self.extended), std::mem::take(&mut self.released));
                let name = key(byte, extended);
                return if name.is_empty() { Detail::None } else { Detail::Key { name, released } };
            }
        }
        Detail::Text(if byte == 0xE0 { "extended" } else { "release" })
    }
    fn mouse(&mut self, byte: u8) -> Detail {
        let place = self.place;
        // Bit 3 of a packet's first byte is always one.
        if place == 0 && byte & 8 == 0 {
            return Detail::None;
        }
        self.place = (place + 1) % if self.device == 2 { 4 } else { 3 };
        // The first byte holds the signs of the movements.
        let moved = |axis, sign: u8| Detail::Moved { axis, by: i16::from(byte) - if self.flags & sign != 0 { 256 } else { 0 } };
        match place {
            0 => {
                self.flags = byte;
                Detail::Buttons(byte & 7)
            }
            1 => moved('X', 0x10),
            2 => moved('Y', 0x20),
            _ => Detail::Moved { axis: 'Z', by: i16::from((byte << 4) as i8 >> 4) },
        }
    }
}

fn decode(bus: &SampledBus, params: &Params, out: &mut DecodeResult) -> Result<(), String> {
    if bus.dt > 15e-6 {
        return Err("PS/2 needs a sample every 15 µs".into());
    }
    let mut meaning = Meaning { device: params[DEVICE], extended: false, released: false, pause: 0, place: 0, flags: 0, asked: false };
    let (mut bits, mut word, mut first, mut last, mut host) = (0, 0u16, 0, 0, false);
    for low in bus.pulses(CLK).filter(|p| !p.high && p.start > 0) {
        let seconds = |samples: usize| samples as f64 * bus.dt;
        if bits != 0 && seconds(low.start - last) > PAUSE {
            out.push(Event::new(first, last, Kind::Partial).lane(host.into()).error("clock paused"));
            bits = 0;
        }
        if seconds(low.len()) > INHIBIT {
            if bits != 0 {
                out.push(Event::new(first, last, Kind::Partial).lane(host.into()).error("inhibited"));
            }
            // The host asks to send by letting go of the clock while it holds the data low.
            (bits, host) = (0, low.whole && !bus.high(DATA, low.end));
            (first, last) = (low.end.min(bus.len() - 1), low.end.min(bus.len() - 1));
            continue;
        }
        if bits == 0 {
            word = 0;
            if !host {
                first = low.start;
            }
        }
        last = low.start;
        // The sender changes the data after this edge, so the bit is the level before it.
        word |= u16::from(bus.high(DATA, low.start - 1)) << bits;
        bits += 1;
        if bits < 11 {
            continue;
        }
        bits = 0;
        let byte = (word >> 1) as u8;
        let error = if word & 1 != 0 {
            "start bit"
        } else if (word >> 1 & 0x1FF).count_ones() % 2 == 0 {
            "parity"
        } else if !host && word & 0x400 == 0 {
            "framing"
        } else {
            ""
        };
        let e = Event::new(first, last, Kind::Data).value(byte.into(), 8);
        if std::mem::take(&mut host) {
            // The device answers in place of the stop bit, which passes between two of these edges.
            let ack = word & 0x400 == 0;
            let name = if meaning.device == BYTES { "" } else { command(byte, meaning.device != KEYBOARD) };
            let e = Event { kind: if name.is_empty() { Kind::Data } else { Kind::Command }, ..e };
            out.push(e.lane(1).text_if(!name.is_empty(), name).ack(ack).error(if error.is_empty() && !ack { "not acknowledged" } else { error }));
            (meaning.asked, meaning.place) = (true, 0);
        } else {
            // A damaged byte says nothing about the ones after it.
            out.push(if error.is_empty() { e.detail(meaning.of(byte)) } else { e.error(error) });
        }
    }
    if bits != 0 {
        out.push(Event::new(first, bus.len() - 1, Kind::Partial).lane(host.into()).error("capture ended"));
    }
    Ok(())
}
