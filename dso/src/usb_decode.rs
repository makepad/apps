//! Says in plain words what a USB packet is. The decoder follows the control transfers of one
//! device: its configuration tells what each endpoint carries.
#![forbid(unsafe_code)]
use crate::{
    readout::{rewrite, TextLines},
    usb_gadget_deck::{character, key, key_name},
};
use makepad_os_core::usb::{
    parse_device, walk_config, ConfigItem, InterfaceDesc, SetupPacket, TransferType, AUDIO_SUBCLASS_MIDI, CLASS_AUDIO, CLASS_CDC, CLASS_CDC_DATA,
    CLASS_HID, CLASS_HUB, CLASS_MISC, CLASS_MSC, CLASS_VIDEO, CLASS_WIRELESS, DESC_CONFIG, DESC_DEVICE, DESC_HID, DESC_HID_REPORT, DESC_STRING,
};
use makepad_os_dwc3_gadget::{
    telemetry::{describe_midi, describe_setup, BusEventV2, Direction, Note, FLAG_STALLED},
    usb2::*,
};
use std::fmt::{self, Display, Write};

/// What a packet is to the log's filter and to the strip on the scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Setup,
    In,
    Out,
    Stall,
    Bus,
}
impl Kind {
    pub fn of(event: &BusEventV2) -> Self {
        match event.dir {
            _ if event.flags & FLAG_STALLED != 0 || event.note == Note::Stall => Self::Stall,
            Direction::Setup => Self::Setup,
            Direction::In => Self::In,
            Direction::Out => Self::Out,
            Direction::Bus => Self::Bus,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Setup => "SETUP",
            Self::In => "IN",
            Self::Out => "OUT",
            Self::Stall => "STALL",
            Self::Bus => "BUS",
        }
    }
}

/// The endpoint a packet crossed, with its direction bit; 0 for the control pipe.
pub fn endpoint(event: &BusEventV2) -> u8 {
    if event.dir == Direction::In && event.ep != 0 { event.ep | 0x80 } else { event.ep }
}

pub fn class_name(class: u8, subclass: u8) -> &'static str {
    match (class, subclass) {
        (0, _) => "Per interface",
        (CLASS_AUDIO, AUDIO_SUBCLASS_MIDI) => "MIDI",
        (CLASS_AUDIO, _) => "Audio",
        (CLASS_CDC, _) | (CLASS_CDC_DATA, _) => "Serial",
        (CLASS_HID, _) => "HID",
        (6, _) => "Camera",
        (7, _) => "Printer",
        (CLASS_MSC, _) => "Storage",
        (CLASS_HUB, _) => "Hub",
        (CLASS_VIDEO, _) => "Video",
        (CLASS_WIRELESS, _) => "Wireless",
        (CLASS_MISC, _) => "Composite",
        (0xff, _) => "Vendor",
        _ => "Other",
    }
}

#[derive(Default)]
pub struct Decoded {
    pub text: String,
    /// What the bytes mean, one per line, for the packet's detail view.
    pub(crate) facts: TextLines,
}
impl Decoded {
    fn say(&mut self, text: impl Display) {
        rewrite(&mut self.text, text);
    }
    fn fact(&mut self, fact: impl Display) {
        self.facts.push(fact);
    }
}

struct Endpoint {
    address: u8,
    /// The interface setting it belongs to.
    interface: (u8, u8),
    class: u8,
    subclass: u8,
    protocol: u8,
}

#[derive(Default)]
pub struct Decoder {
    setup: Option<SetupPacket>,
    /// The data stage so far.
    stage: Vec<u8>,
    endpoints: Vec<Endpoint>,
    /// Class of each interface number.
    interfaces: Vec<(u8, u8)>,
    /// The setting in use of each interface that has left setting 0.
    settings: Vec<(u8, u8)>,
    /// What a disk is doing: the command and the data bytes it announced.
    command: Option<Scsi>,
}

impl Decoder {
    /// Forget an unfinished transfer: packets were missed.
    pub fn gap(&mut self) {
        self.setup = None;
        self.stage.clear();
        self.command = None;
    }
    /// Says what `event` is in the storage of `out`.
    pub fn decode(&mut self, event: &BusEventV2, out: &mut Decoded) {
        out.facts.clear();
        let data = event.preview();
        match (event.note, event.dir) {
            (Note::Stall, _) => self.stall(event.ep, out),
            (_, Direction::Bus) => {
                if matches!(event.note, Note::Attached | Note::Detached | Note::FrontUnplugged) {
                    *self = Self::default();
                } else if event.note == Note::Reset {
                    self.gap();
                }
                out.say(event.note.text());
            }
            (_, Direction::Setup) => self.begin(data, out),
            (Note::Zero, _) if event.ep == 0 => self.status(out),
            (Note::Zero, _) => out.say("Zero length, end of transfer"),
            _ if event.ep == 0 => self.control(data, out),
            _ => self.data(event, data, out),
        }
    }

    fn stall(&mut self, ep: u8, out: &mut Decoded) {
        if ep != 0 {
            return out.say(format_args!("STALL on EP{ep:02X}, halted until the host clears it"));
        }
        self.stage.clear();
        match self.setup.take() {
            Some(s) => out.say(format_args!("STALL, refused {}", self.request(s))),
            None => out.say("STALL on the control pipe"),
        }
    }

    // ---- control transfers --------------------------------------------------------------------

    fn begin(&mut self, data: &[u8], out: &mut Decoded) {
        self.stage.clear();
        let Ok(bytes) = <[u8; 8]>::try_from(data) else {
            self.setup = None;
            return out.say(format_args!("SETUP of {} bytes", data.len()));
        };
        let s = SetupPacket::from_u64(u64::from_le_bytes(bytes));
        self.setup = Some(s);
        match (s.request_type, s.request) {
            (0, SET_CONFIGURATION) => self.settings.clear(),
            (1, SET_INTERFACE) => {
                self.settings.retain(|v| v.0 != s.index as u8);
                self.settings.push((s.index as u8, s.value as u8));
            }
            _ => {}
        }
        let kind = ["Standard", "Class", "Vendor", "Reserved"][usize::from(s.request_type >> 5 & 3)];
        let to = ["device", "interface", "endpoint", "other"][usize::from(s.request_type & 3)];
        let way = if s.device_to_host() { "device to host" } else { "host to device" };
        out.say(self.request(s));
        out.fact(format_args!("bmRequestType {:02X}  {kind}, {to}, {way}", s.request_type));
        out.fact(format_args!("bRequest {:02X}  wValue {:04X}", s.request, s.value));
        out.fact(format_args!("wIndex {:04X}  wLength {}", s.index, s.length));
    }
    fn class_of(&self, interface: u16) -> Option<(u8, u8)> {
        self.interfaces.get(usize::from(interface as u8)).copied()
    }
    /// A request by name.
    fn request(&self, s: SetupPacket) -> impl Display {
        let class = self.class_of(s.index).map(|c| c.0);
        fmt::from_fn(move |f| match (s.request_type, s.request) {
            (0x80 | 0x81, GET_DESCRIPTOR) if s.value >> 8 == u16::from(DESC_HID_REPORT) => write!(f, "GET_DESCRIPTOR(HID Report, if{})", s.index),
            (2, CLEAR_FEATURE) if s.value == 0 => write!(f, "CLEAR_FEATURE(HALT, EP{:02X})", s.index),
            (2, SET_FEATURE) if s.value == 0 => write!(f, "SET_FEATURE(HALT, EP{:02X})", s.index),
            (0, SET_FEATURE | CLEAR_FEATURE) if s.value == 1 => {
                write!(f, "{}_FEATURE(REMOTE_WAKEUP)", if s.request == SET_FEATURE { "SET" } else { "CLEAR" })
            }
            (0xa1, 0xfe) if class != Some(CLASS_HID) => f.write_str("GET_MAX_LUN"),
            (0x21, 0xff) if class != Some(CLASS_HID) => f.write_str("BULK_ONLY_RESET"),
            (0x21 | 0xa1 | 0x22 | 0xa2, request) if class == Some(CLASS_AUDIO) => {
                let name = match request {
                    0x01 => "SET_CUR",
                    0x81 => "GET_CUR",
                    0x82 => "GET_MIN",
                    0x83 => "GET_MAX",
                    0x84 => "GET_RES",
                    _ => return write!(f, "Audio request {request:02X} (wValue {:04X})", s.value),
                };
                write!(f, "{name}(audio, control {:02X})", s.value >> 8)
            }
            (0x21 | 0xa1, request @ (SET_REPORT | GET_REPORT)) if class == Some(CLASS_HID) => {
                let kind = ["", "Input ", "Output ", "Feature "].get(usize::from(s.value >> 8)).copied().unwrap_or("");
                write!(f, "{}_REPORT({kind}{}, if{})", if request == SET_REPORT { "SET" } else { "GET" }, s.value & 0xff, s.index)
            }
            (kind, request) if kind >> 5 & 3 == 2 => {
                let way = if s.device_to_host() { "IN" } else { "OUT" };
                write!(f, "Vendor {way} request {request:02X} (wValue {:04X}, wIndex {:04X}, {} B)", s.value, s.index, s.length)
            }
            _ => f.write_str(&describe_setup(s)),
        })
    }
    fn status(&mut self, out: &mut Decoded) {
        self.stage.clear();
        let Some(s) = self.setup.take() else { return out.say("Zero length") };
        out.say(self.request(s));
        let name = out.text.split('(').next().unwrap_or_default().trim_end().len();
        out.text.truncate(name);
        out.text.push_str(" done");
    }
    fn control(&mut self, data: &[u8], out: &mut Decoded) {
        self.stage.extend_from_slice(data);
        let Some(s) = self.setup else { return out.say(format_args!("Control data  {}", preview(data))) };
        let b = std::mem::take(&mut self.stage);
        if self.answer(s, &b, out).is_none() {
            out.facts.clear();
            out.say(format_args!("{} B  {}", b.len(), preview(data)));
        }
        self.stage = b;
    }
    /// The data stage of a request, `b` being all of it so far. None when it says nothing.
    fn answer(&mut self, s: SetupPacket, b: &[u8], out: &mut Decoded) -> Option<()> {
        match (s.request_type, s.request) {
            (0x80 | 0x81, GET_DESCRIPTOR) => return self.descriptor((s.value >> 8) as u8, s.value as u8, b, out),
            (0x80..=0x82, GET_STATUS) => {
                let v = u16::from(*b.first()?);
                match s.request_type {
                    0x82 if v & 1 != 0 => out.say("Status: halted"),
                    0x82 => out.say("Status: not halted"),
                    0x80 => out.say(format_args!("Status: {}-powered{}", if v & 1 != 0 { "self" } else { "bus" }, if v & 2 != 0 { ", may wake the host" } else { "" })),
                    _ => out.say("Status"),
                }
            }
            (0x80, GET_CONFIGURATION) => out.say(format_args!("Configuration {}", b.first()?)),
            (0x81, GET_INTERFACE) => out.say(format_args!("Interface {} uses setting {}", s.index, b.first()?)),
            (0x21, SET_LINE_CODING) | (0xa1, GET_LINE_CODING) if b.len() == 7 => {
                let c = CdcLineCoding::parse(b)?;
                out.say(format_args!("Line coding {}", line_coding(c)));
                out.fact(format_args!("{} baud, {} data bits", c.baud, c.data_bits));
                out.fact(format_args!("parity {}, {} stop", ["none", "odd", "even", "mark", "space"][usize::from(c.parity)],
                    ["1", "1.5", "2"][usize::from(c.stop_bits)]));
            }
            (0xa1, 0xfe) => out.say(format_args!("{} disk unit(s)", u16::from(*b.first()?) + 1)),
            (0x21, SET_REPORT) if b.len() == 1 && s.value >> 8 == 2 => {
                let on = [(1, "Num"), (2, "Caps"), (4, "Scroll")].into_iter().filter(|l| b[0] & l.0 != 0).map(|l| l.1);
                out.say(format_args!("Keyboard lights: {}", list(on, ", ", "off")));
            }
            _ => return None,
        }
        Some(())
    }
    fn descriptor(&mut self, kind: u8, index: u8, b: &[u8], out: &mut Decoded) -> Option<()> {
        match kind {
            DESC_DEVICE => {
                let Some(d) = parse_device(b) else {
                    out.say(format_args!("Device descriptor, first {} B", b.len()));
                    return Some(());
                };
                out.say(format_args!("Device {:04X}:{:04X}, {}", d.vendor, d.product, class_name(d.class, b[5])));
                out.fact(format_args!("VID {:04X}  PID {:04X}", d.vendor, d.product));
                out.fact(format_args!("bDeviceClass {:02X} {}", d.class, class_name(d.class, b[5])));
                out.fact(format_args!("USB {:x}.{:x}, EP0 {} B, {} configuration(s)", d.usb_bcd >> 8, d.usb_bcd >> 4 & 15, d.max_packet0, d.configs));
            }
            DESC_CONFIG => return self.configuration(b, out),
            DESC_STRING if index == 0 => out.say("String languages"),
            DESC_STRING => {
                let end = usize::from(*b.first()?).min(b.len());
                let units = b.get(2..end)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]]));
                out.say(fmt::from_fn(|f| {
                    f.write_char('"')?;
                    char::decode_utf16(units.clone()).try_for_each(|c| f.write_char(c.unwrap_or(char::REPLACEMENT_CHARACTER)))?;
                    f.write_char('"')
                }));
            }
            6 => out.say("Device qualifier"),
            7 => out.say(format_args!("Other speed configuration, {} B", b.len())),
            DESC_HID => out.say("HID descriptor"),
            DESC_HID_REPORT => out.say(format_args!("HID report descriptor, {} B", b.len())),
            _ => return None,
        }
        Some(())
    }
    fn configuration(&mut self, b: &[u8], out: &mut Decoded) -> Option<()> {
        let &[_, _, lo, hi, interfaces, value, ..] = b else { return None };
        let total = u16::from_le_bytes([lo, hi]);
        if b.len() < usize::from(total) {
            out.say(format_args!("Configuration {value}, {} of {total} B", b.len()));
            return Some(());
        }
        self.endpoints.clear();
        self.interfaces.clear();
        let mut now: Option<InterfaceDesc> = None;
        let mut names: Vec<&str> = Vec::new();
        walk_config(b, |item| match item {
            ConfigItem::Interface(i) => {
                now = Some(i);
                let at = usize::from(i.number);
                if self.interfaces.len() <= at {
                    self.interfaces.resize(at + 1, (0, 0));
                }
                self.interfaces[at] = (i.class, i.subclass);
                let name = class_name(i.class, i.subclass);
                if !names.contains(&name) {
                    names.push(name);
                }
                let setting = fmt::from_fn(|f| if i.alt == 0 { Ok(()) } else { write!(f, " setting {}", i.alt) });
                out.fact(format_args!("if{}{setting}  class {:02X} {name}", i.number, i.class));
            }
            ConfigItem::Endpoint(e) => {
                let Some(i) = now else { return };
                let kind = match e.transfer_type() {
                    TransferType::Control => "control",
                    TransferType::Isochronous => "isochronous",
                    TransferType::Bulk => "bulk",
                    TransferType::Interrupt => "interrupt",
                };
                out.fact(format_args!("   EP{:02X} {} {kind} {} B", e.address, if e.is_in() { "IN" } else { "OUT" }, e.max_packet_size()));
                self.endpoints.push(Endpoint { address: e.address, interface: (i.number, i.alt), class: i.class, subclass: i.subclass, protocol: i.protocol });
            }
            _ => {}
        });
        out.say(format_args!("Configuration {value}, {interfaces} interface(s): {}", list(names.iter(), ", ", "")));
        Some(())
    }

    // ---- data endpoints -----------------------------------------------------------------------

    fn data(&mut self, event: &BusEventV2, b: &[u8], out: &mut Decoded) {
        let ep = endpoint(event);
        let used = |e: &&Endpoint| {
            let setting = self.settings.iter().find(|s| s.0 == e.interface.0).map_or(0, |s| s.1);
            e.address == ep && e.interface.1 == setting
        };
        let of = self.endpoints.iter().find(used).or_else(|| self.endpoints.iter().find(|e| e.address == ep));
        match of.map(|e| (e.class, e.subclass, e.protocol)) {
            Some((CLASS_HID, _, protocol)) => hid(protocol, b, out),
            Some((CLASS_CDC_DATA, ..)) => out.say(format_args!("Serial  {}", ascii(b))),
            Some((CLASS_CDC, ..)) => notification(b, out),
            Some((CLASS_AUDIO, AUDIO_SUBCLASS_MIDI, _)) => midi(b, out),
            Some((CLASS_MSC, ..)) => self.storage(event, b, out),
            // Also a disk whose enumeration the log missed: these signatures are its own.
            _ if b.len() == 31 && b.starts_with(CBW) || b.len() == 13 && b.starts_with(CSW) => self.storage(event, b, out),
            of => out.say(format_args!("{}  {}", of.map_or("Data", |c| class_name(c.0, c.1)), preview(b))),
        }
    }
    fn storage(&mut self, event: &BusEventV2, b: &[u8], out: &mut Decoded) {
        let word = |at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        if b.len() == 31 && b.starts_with(CBW) {
            let length = word(8);
            let scsi = Scsi::parse(&b[15..31]);
            self.command = Some(scsi);
            out.say(format_args!("CBW {scsi}"));
            out.fact(format_args!("CBW tag {:08X}, unit {}", word(4), b[13] & 15));
            out.fact(format_args!("{length} B {}", if b[12] & 0x80 != 0 { "to the host" } else { "to the device" }));
            return out.fact(format_args!("SCSI {:02X} {}", scsi.code, scsi.name()));
        }
        if b.len() == 13 && b.starts_with(CSW) {
            let result = match b[12] {
                0 => "Pass",
                1 => "Fail",
                2 => "Phase error",
                _ => "Unknown status",
            };
            match self.command.take() {
                Some(c) => out.say(format_args!("CSW {result}, {}", c.name())),
                None => out.say(format_args!("CSW {result}")),
            }
            out.fact(format_args!("CSW tag {:08X}", word(4)));
            return out.fact(format_args!("residue {} B, status {}", word(8), b[12]));
        }
        let big = |at: usize| b.get(at..at + 4).map(|v| u32::from_be_bytes([v[0], v[1], v[2], v[3]]));
        match self.command {
            Some(Scsi { code: 0x12, .. }) if b.len() >= 32 => out.say(format_args!("INQUIRY data: {} {}", ascii(unpadded(&b[8..16])), ascii(unpadded(&b[16..32])))),
            Some(Scsi { code: 0x25, .. }) if b.len() == 8 => {
                let (last, size) = (big(0).unwrap_or(0), big(4).unwrap_or(0));
                let bytes = (u64::from(last) + 1) * u64::from(size);
                out.say(format_args!("Capacity {:.1} GB, {size} B blocks", bytes as f64 / 1e9));
            }
            Some(c) => out.say(format_args!("{} data, {} B", c.name(), event.wire_len)),
            None => out.say(format_args!("Storage data, {} B", event.wire_len)),
        }
    }
}

// ---- HID ------------------------------------------------------------------------------------------

fn hid(protocol: u8, b: &[u8], out: &mut Decoded) {
    match (protocol, b) {
        (1, &[modifiers, reserved, a, b, c, d, e, f]) => keyboard([modifiers, reserved, a, b, c, d, e, f], out),
        (2, &[buttons, dx, dy, ref rest @ ..]) => mouse(buttons, dx as i8, dy as i8, rest.first().map_or(0, |&w| w as i8), out),
        _ => out.say(format_args!("HID report, {} B  {}", b.len(), hex(b, 10))),
    }
}
fn usage_name(usage: u8) -> impl Display {
    fmt::from_fn(move |f| {
        let name = key_name(usage);
        if !name.is_empty() {
            return f.write_str(name);
        }
        match usage {
            key::F1..=key::F12 => write!(f, "F{}", usage - key::F1 + 1),
            0x46 => f.write_str("Print Screen"),
            0x47 => f.write_str("Scroll Lock"),
            0x48 => f.write_str("Pause"),
            0x49 => f.write_str("Insert"),
            0x53 => f.write_str("Num Lock"),
            0x54..=0x57 => write!(f, "Keypad {}", ["/", "*", "−", "+"][usize::from(usage - 0x54)]),
            0x58 => f.write_str("Keypad Enter"),
            0x59..=0x61 => write!(f, "Keypad {}", usage - 0x58),
            0x62 => f.write_str("Keypad 0"),
            0x63 => f.write_str("Keypad ."),
            0x65 => f.write_str("Menu"),
            0x68..=0x73 => write!(f, "F{}", usage - 0x68 + 13),
            _ => match character(usage, false) {
                Some(c) => write!(f, "{}", c.to_uppercase()),
                None => write!(f, "key {usage:02X}"),
            },
        }
    })
}
fn keyboard(b: [u8; 8], out: &mut Decoded) {
    const MODIFIERS: [&str; 8] = ["Ctrl", "Shift", "Alt", "GUI", "Right Ctrl", "Right Shift", "Right Alt", "Right GUI"];
    let r = BootKeyboardReport::parse(b);
    if r.keys.iter().all(|&k| k == 1) {
        return out.say("Keyboard: too many keys");
    }
    let modifiers = MODIFIERS.into_iter().enumerate().filter(|(i, _)| r.modifiers & 1 << i != 0).map(|(_, name)| name);
    let keys = r.keys.into_iter().filter(|&k| k > 3);
    if modifiers.clone().next().is_none() && keys.clone().next().is_none() {
        return out.say("Keyboard: all keys up");
    }
    let plus = if modifiers.clone().next().is_some() && keys.clone().next().is_some() { " + " } else { "" };
    out.say(format_args!("Keyboard: {}{plus}{}", list(modifiers, " + ", ""), list(keys.clone().map(usage_name), " + ", "")));
    out.fact(format_args!("modifiers {:02X}, usages{}", r.modifiers, fmt::from_fn(|f| keys.clone().try_for_each(|k| write!(f, " {k:02X}")))));
}
fn mouse(buttons: u8, dx: i8, dy: i8, wheel: i8, out: &mut Decoded) {
    let down = [(1, "Left"), (2, "Right"), (4, "Middle")].into_iter().filter(|b| buttons & b.0 != 0).map(|b| b.1);
    out.say(format_args!("Mouse: {} dx {dx:+} dy {dy:+}", list(down, " + ", "no button")));
    if wheel != 0 {
        let _ = write!(out.text, " wheel {wheel:+}");
    }
}

// ---- serial and MIDI ------------------------------------------------------------------------------

pub fn line_coding(c: CdcLineCoding) -> impl Display {
    let parity = ["N", "O", "E", "M", "S"][usize::from(c.parity.min(4))];
    let stops = ["1", "1.5", "2"][usize::from(c.stop_bits.min(2))];
    fmt::from_fn(move |f| write!(f, "{} {}{parity}{stops}", c.baud, c.data_bits))
}
fn notification(b: &[u8], out: &mut Decoded) {
    match b {
        [0xa1, 0x20, _, _, _, _, _, _, bits, ..] => {
            let on = ["DCD", "DSR", "break", "RI", "framing error", "parity error", "overrun"].into_iter().enumerate()
                .filter(|(i, _)| bits & 1 << i != 0).map(|(_, n)| n);
            out.say(format_args!("Serial state: {}", list(on, ", ", "idle")));
        }
        [0xa1, 0x00, on, ..] => out.say(if *on != 0 { "Network connected" } else { "Network disconnected" }),
        _ => out.say(format_args!("Notification  {}", hex(b, 10))),
    }
}
fn midi(b: &[u8], out: &mut Decoded) {
    let mut events = b.chunks_exact(4).filter(|c| c.iter().any(|&v| v != 0)).map(|c| describe_midi(MidiEventPacket([c[0], c[1], c[2], c[3]])));
    let Some(first) = events.next() else { return out.say("MIDI, empty") };
    let mut more = 0;
    for event in events {
        if more == 0 { out.fact(&first); }
        out.fact(event);
        more += 1;
    }
    if more == 0 { out.say(first) } else { out.say(format_args!("{first}, {more} more")) }
}

// ---- storage --------------------------------------------------------------------------------------

const CBW: &[u8] = &0x4342_5355u32.to_le_bytes();
const CSW: &[u8] = &0x5342_5355u32.to_le_bytes();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Scsi {
    code: u8,
    /// First block and how many, for a command that has them.
    blocks: Option<(u64, u32)>,
}
impl Scsi {
    /// `b` is the 16-byte command field of a wrapper.
    fn parse(b: &[u8]) -> Self {
        let number = |at: usize, n: usize| b.get(at..at + n).map_or(0, |v| v.iter().fold(0u64, |a, &x| a << 8 | u64::from(x)));
        let code = b.first().copied().unwrap_or(0);
        let blocks = match code {
            0x28 | 0x2a | 0x2f => Some((number(2, 4), number(7, 2) as u32)),
            0xa8 | 0xaa => Some((number(2, 4), number(6, 4) as u32)),
            0x88 | 0x8a => Some((number(2, 8), number(10, 4) as u32)),
            _ => None,
        };
        Self { code, blocks }
    }
    fn name(self) -> &'static str {
        match self.code {
            0x00 => "TEST_UNIT_READY",
            0x03 => "REQUEST_SENSE",
            0x12 => "INQUIRY",
            0x1a | 0x5a => "MODE_SENSE",
            0x1b => "START_STOP_UNIT",
            0x1e => "PREVENT_REMOVAL",
            0x23 => "READ_FORMAT_CAPACITIES",
            0x25 | 0x9e => "READ_CAPACITY",
            0x28 => "READ(10)",
            0x2a => "WRITE(10)",
            0x2f => "VERIFY(10)",
            0x35 => "SYNCHRONIZE_CACHE",
            0x88 => "READ(16)",
            0x8a => "WRITE(16)",
            0xa0 => "REPORT_LUNS",
            0xa8 => "READ(12)",
            0xaa => "WRITE(12)",
            _ => "SCSI command",
        }
    }
}
impl std::fmt::Display for Scsi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())?;
        match self.blocks {
            Some((lba, n)) => write!(f, " LBA {lba}, {n} block{}", if n == 1 { "" } else { "s" }),
            None if self.name() == "SCSI command" => write!(f, " {:02X}", self.code),
            None => Ok(()),
        }
    }
}

// ---- bytes as text --------------------------------------------------------------------------------

/// The items with `between` them, or `none`.
pub fn list<T: Display>(items: impl Iterator<Item = T> + Clone, between: &'static str, none: &'static str) -> impl Display {
    fmt::from_fn(move |f| {
        let mut items = items.clone();
        let Some(first) = items.next() else { return f.write_str(none) };
        write!(f, "{first}")?;
        items.try_for_each(|item| write!(f, "{between}{item}"))
    })
}
pub fn hex(b: &[u8], most: usize) -> impl Display + '_ {
    fmt::from_fn(move |f| {
        for (i, v) in b.iter().take(most).enumerate() {
            if i > 0 { f.write_char(' ')?; }
            write!(f, "{v:02X}")?;
        }
        if b.len() > most { f.write_str(" …") } else { Ok(()) }
    })
}
/// Printable text as it is, line ends as their escapes and other bytes as dots.
pub fn ascii(b: &[u8]) -> impl Display + '_ {
    fmt::from_fn(move |f| b.iter().try_for_each(|&v| match v {
        b'\r' => f.write_str("\\r"),
        b'\n' => f.write_str("\\n"),
        b'\t' => f.write_str("\\t"),
        0x20..=0x7e => f.write_char(v.into()),
        _ => f.write_char('.'),
    }))
}
/// A fixed field without the spaces around its text.
fn unpadded(b: &[u8]) -> &[u8] {
    let text = |v: &u8| *v != b' ';
    match (b.iter().position(text), b.iter().rposition(text)) {
        (Some(from), Some(to)) => &b[from..=to],
        _ => &[],
    }
}
/// Text where the bytes are text, otherwise the bytes and their characters.
fn preview(b: &[u8]) -> impl Display + '_ {
    fmt::from_fn(move |f| {
        if !b.is_empty() && b.iter().all(|v| matches!(v, 0x20..=0x7e | b'\r' | b'\n' | b'\t')) {
            return write!(f, "{}", ascii(b));
        }
        write!(f, "{}  ", hex(b, 8))?;
        b.iter().take(8).try_for_each(|&v| f.write_char(if v.is_ascii_graphic() { v.into() } else { '.' }))
    })
}

#[cfg(test)]
pub(crate) fn test_event(seq: u32, t_ns: u64, dir: Direction, ep: u8, note: Note, data: &[u8]) -> BusEventV2 {
    let mut payload = [0; 64];
    let n = data.len().min(64);
    payload[..n].copy_from_slice(&data[..n]);
    let flags = makepad_os_dwc3_gadget::telemetry::FLAG_PASSTHROUGH | if note == Note::Stall { FLAG_STALLED } else { 0 };
    BusEventV2 { seq, t_ns, wire_len: data.len() as u32, dir, ep, note, flags, len: n as u8, ms: 0, payload }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Said { text: String, facts: Vec<String> }
    #[derive(Default)]
    struct Bus(Decoder, Decoded);
    impl Bus {
        fn say(&mut self, dir: Direction, ep: u8, note: Note, data: &[u8]) -> Said {
            let Self(decoder, out) = self;
            decoder.decode(&test_event(1, 0, dir, ep, note, data), out);
            Said { text: out.text.clone(), facts: (0..out.facts.len()).map(|i| out.facts.get(i).to_owned()).collect() }
        }
        fn setup(&mut self, s: SetupPacket) -> String {
            self.say(Direction::Setup, 0, Note::Setup, &s.to_u64().to_le_bytes()).text
        }
        fn answer(&mut self, data: &[u8]) -> Said {
            data.chunks(64).map(|part| self.say(Direction::In, 0, Note::ControlData, part)).last().unwrap()
        }
        fn data(&mut self, ep: u8, data: &[u8]) -> String {
            let dir = if ep & 0x80 != 0 { Direction::In } else { Direction::Out };
            self.say(dir, ep, Note::Data, data).text
        }
        /// A device with one interface per class triple, each with an IN and an OUT endpoint.
        fn with(interfaces: &[[u8; 3]]) -> Self {
            let mut config = vec![9, 2, 0, 0, interfaces.len() as u8, 1, 0, 0x80, 50];
            for (i, class) in interfaces.iter().enumerate() {
                let n = i as u8 + 1;
                config.extend([9, 4, i as u8, 0, 2, class[0], class[1], class[2], 0]);
                config.extend([7, 5, 0x80 | n, 3, 64, 0, 4, 7, 5, n, 2, 64, 0, 0]);
            }
            config[2] = config.len() as u8;
            let mut bus = Self::default();
            bus.setup(SetupPacket::get_descriptor(DESC_CONFIG, 0, 255));
            bus.answer(&config);
            bus
        }
    }

    #[test]
    fn standard_requests_and_their_descriptors_are_named() {
        let mut bus = Bus::default();
        assert_eq!(bus.setup(SetupPacket::get_descriptor(DESC_DEVICE, 0, 18)), "GET_DESCRIPTOR(Device)");
        let device = bus.answer(&[18, 1, 0, 2, 0xef, 2, 1, 64, 0x09, 0x12, 0x01, 0x00, 0, 1, 1, 2, 3, 1]);
        assert_eq!(device.text, "Device 1209:0001, Composite");
        assert_eq!(device.facts[0], "VID 1209  PID 0001");
        assert_eq!(bus.say(Direction::Out, 0, Note::Zero, &[]).text, "GET_DESCRIPTOR done");
        assert_eq!(bus.setup(SetupPacket::get_descriptor(6, 0, 10)), "GET_DESCRIPTOR(Qualifier)");
        assert_eq!(bus.say(Direction::Bus, 0, Note::Stall, &[]).text, "STALL, refused GET_DESCRIPTOR(Qualifier)");
        assert_eq!(bus.setup(SetupPacket::get_string_descriptor(2, 0x409, 255)), "GET_DESCRIPTOR(String 2)");
        assert_eq!(bus.answer(&[8, 3, b'U', 0, b'S', 0, b'B', 0]).text, "\"USB\"");
        assert_eq!(bus.setup(SetupPacket::hid_get_report_descriptor(0, 29)), "GET_DESCRIPTOR(HID Report, if0)");
        assert_eq!(bus.setup(SetupPacket::new(0, SET_ADDRESS, 7, 0, 0)), "SET_ADDRESS(7)");
        assert_eq!(bus.setup(SetupPacket::set_configuration(1)), "SET_CONFIGURATION(1)");
        assert_eq!(bus.setup(SetupPacket::set_interface(3, 1)), "SET_INTERFACE(if3, 1)");
        assert_eq!(bus.setup(SetupPacket::clear_endpoint_halt(0x81)), "CLEAR_FEATURE(HALT, EP81)");
        assert_eq!(bus.setup(SetupPacket::new(0x82, GET_STATUS, 0, 0x81, 2)), "GET_STATUS(EP81)");
        assert_eq!(bus.answer(&[1, 0]).text, "Status: halted");
    }
    #[test]
    fn a_long_configuration_is_put_together_and_teaches_the_endpoints() {
        let mut bus = Bus::with(&[[3, 1, 1], [10, 0, 0], [1, 3, 0], [8, 6, 0x50], [0xff, 0, 0]]);
        bus.setup(SetupPacket::get_descriptor(DESC_CONFIG, 0, 9));
        assert_eq!(bus.answer(&[9, 2, 127, 0, 4, 1, 0, 0x80, 50]).text, "Configuration 1, 9 of 127 B");
        assert_eq!(bus.data(0x81, &[2, 0, 4, 0, 0, 0, 0, 0]), "Keyboard: Shift + A", "a short read forgets nothing");
        assert_eq!(bus.data(2, b"ok\r\n"), "Serial  ok\\r\\n");
        assert_eq!(bus.data(5, &[0x55, 0xaa, 1, 2]), "Vendor  55 AA 01 02  U...");
        let mut fresh = Bus::default();
        fresh.setup(SetupPacket::get_descriptor(DESC_CONFIG, 0, 255));
        let config = fresh.answer(&[9, 2, 25, 0, 1, 1, 0, 0x80, 50, 9, 4, 0, 0, 1, 3, 1, 2, 0, 7, 5, 0x81, 3, 4, 0, 10]);
        assert_eq!(config.text, "Configuration 1, 1 interface(s): HID");
        assert_eq!(config.facts, ["if0  class 03 HID", "   EP81 IN interrupt 4 B"]);
    }
    #[test]
    fn keyboards_and_mice_say_what_they_do() {
        let mut bus = Bus::with(&[[3, 1, 1], [3, 1, 2], [3, 0, 0]]);
        assert_eq!(bus.data(0x81, &[0; 8]), "Keyboard: all keys up");
        assert_eq!(bus.data(0x81, &[0x05, 0, key::DELETE, 0, 0, 0, 0, 0]), "Keyboard: Ctrl + Alt + Del");
        assert_eq!(bus.data(0x81, &[0, 0, 0x3a, 0x1e, 0, 0, 0, 0]), "Keyboard: F1 + 1");
        assert_eq!(bus.data(0x81, &[0, 0, 1, 1, 1, 1, 1, 1]), "Keyboard: too many keys");
        assert_eq!(bus.data(0x82, &[1, 3, 0xfe]), "Mouse: Left dx +3 dy -2");
        assert_eq!(bus.data(0x82, &[0, 0, 0, 0xff]), "Mouse: no button dx +0 dy +0 wheel -1");
        assert_eq!(bus.data(0x83, &[7, 1, 2]), "HID report, 3 B  07 01 02");
    }
    #[test]
    fn serial_settings_lines_and_text_are_read() {
        let mut bus = Bus::with(&[[2, 2, 1], [10, 0, 0]]);
        assert_eq!(bus.setup(SetupPacket::new(0x21, SET_LINE_CODING, 0, 0, 7)), "SET_LINE_CODING");
        let coding = CdcLineCoding { baud: 9600, stop_bits: 2, parity: 2, data_bits: 7 };
        let line = bus.say(Direction::Out, 0, Note::ControlData, &coding.bytes());
        assert_eq!((line.text.as_str(), line.facts[1].as_str()), ("Line coding 9600 7E2", "parity even, 2 stop"));
        assert_eq!(bus.setup(SetupPacket::new(0x21, SET_CONTROL_LINE_STATE, 1, 0, 0)), "SET_CONTROL_LINE_STATE(DTR 1 RTS 0)");
        assert_eq!(bus.data(0x81, &[0xa1, 0x20, 0, 0, 0, 0, 2, 0, 3, 0]), "Serial state: DCD, DSR");
        assert_eq!(bus.data(0x82, b"AT\x01"), "Serial  AT.");
    }
    #[test]
    fn midi_events_are_read_one_by_one() {
        let mut bus = Bus::with(&[[1, 3, 0]]);
        assert_eq!(bus.data(0x81, &[9, 0x90, 60, 100]), "Note on C4 v100 ch1");
        assert_eq!(bus.data(0x81, &[8, 0x80, 60, 0]), "Note off C4 ch1");
        assert_eq!(bus.data(1, &[11, 0xb0, 7, 90, 0, 0, 0, 0]), "CC 7 = 90 ch1");
        assert_eq!(bus.data(1, &[14, 0xe0, 0, 80, 9, 0x90, 60, 1]), "Pitch bend +2048 ch1, 1 more");
    }
    #[test]
    fn a_disk_command_its_data_and_its_status_belong_together() {
        let mut bus = Bus::with(&[[8, 6, 0x50]]);
        let cbw = |command: &[u8], read: bool| {
            let mut b = [0; 31];
            b[..4].copy_from_slice(b"USBC");
            b[4] = 9;
            b[12] = if read { 0x80 } else { 0 };
            b[14] = command.len() as u8;
            b[15..15 + command.len()].copy_from_slice(command);
            b
        };
        let csw = |status| [b'U', b'S', b'B', b'S', 9, 0, 0, 0, 0, 0, 0, 0, status];
        assert_eq!(bus.data(1, &cbw(&[0x28, 0, 0, 1, 0, 0, 0, 0, 8, 0], true)), "CBW READ(10) LBA 65536, 8 blocks");
        assert_eq!(bus.data(0x81, &[7; 512]), "READ(10) data, 512 B");
        assert_eq!(bus.data(0x81, &csw(0)), "CSW Pass, READ(10)");
        assert_eq!(bus.data(1, &cbw(&[0x2a, 0, 0, 0, 0, 5, 0, 0, 1, 0], false)), "CBW WRITE(10) LBA 5, 1 block");
        assert_eq!(bus.data(0x81, &csw(1)), "CSW Fail, WRITE(10)");
        assert_eq!(bus.data(1, &cbw(&[0], false)), "CBW TEST_UNIT_READY");
        assert_eq!(bus.data(0x81, &csw(2)), "CSW Phase error, TEST_UNIT_READY");
        bus.data(1, &cbw(&[0x25], true));
        assert_eq!(bus.data(0x81, &[0, 0x1d, 0xcf, 0xff, 0, 0, 2, 0]), "Capacity 1.0 GB, 512 B blocks");
        bus.data(1, &cbw(&[0x12, 0, 0, 0, 36], true));
        let mut inquiry = [b' '; 36];
        inquiry[8..12].copy_from_slice(b"ACME");
        inquiry[16..20].copy_from_slice(b"Disk");
        assert_eq!(bus.data(0x81, &inquiry), "INQUIRY data: ACME Disk");
        // A log that starts in the middle still knows the wrappers.
        assert_eq!(Bus::default().data(1, &cbw(&[0x12], true)), "CBW INQUIRY");
    }
    /// The packets of a device at work, whose texts take the storage of older ones.
    #[test]
    fn a_running_device_is_decoded_without_an_allocation() {
        let Bus(mut decoder, _) = Bus::with(&[[3, 1, 1], [3, 1, 2], [10, 0, 0], [8, 6, 0x50], [0xff, 0, 0]]);
        let mut cbw = [0; 31];
        cbw[..4].copy_from_slice(CBW);
        cbw[15..25].copy_from_slice(&[0x28, 0, 0, 1, 0, 0, 0, 0, 8, 0]);
        let mut csw = [0; 13];
        csw[..4].copy_from_slice(CSW);
        let vendor = SetupPacket::new(0xc0, 1, 0x1234, 2, 4).to_u64().to_le_bytes();
        let events = [
            (Direction::Setup, 0, Note::Setup, &vendor[..]), (Direction::In, 0, Note::ControlData, &[0xde, 0xad, b'O', b'K']), (Direction::Out, 0, Note::Zero, &[]),
            (Direction::In, 1, Note::Data, &[5, 0, key::DELETE, 0x1e, 0x46, 0, 0, 0]), (Direction::In, 2, Note::Data, &[1, 3, 0xfe, 1]),
            (Direction::Out, 3, Note::Data, b"hello\r\n"), (Direction::Out, 4, Note::Data, &cbw), (Direction::In, 4, Note::Data, &[7; 64]),
            (Direction::In, 4, Note::Data, &csw), (Direction::In, 5, Note::Data, &[0x55, 0xaa, 1, 2]), (Direction::Bus, 0x81, Note::Stall, &[]),
        ].map(|(dir, ep, note, data)| test_event(1, 0, dir, ep, note, data));
        let mut out = Decoded::default();
        let mut run = || crate::test_alloc::measured(|| for event in &events { decoder.decode(event, &mut out); });
        assert!(run() > 0, "premise: the first packets make the storage");
        assert_eq!(run(), 0);
        assert_eq!((out.text.as_str(), out.facts.len()), ("STALL on EP81, halted until the host clears it", 0));
    }
    #[test]
    fn vendor_requests_show_their_fields() {
        let mut bus = Bus::default();
        let s = SetupPacket::new(0xc0, 1, 0x1234, 2, 4);
        assert_eq!(bus.setup(s), "Vendor IN request 01 (wValue 1234, wIndex 0002, 4 B)");
        assert_eq!(bus.answer(&[0xde, 0xad, b'O', b'K']).text, "4 B  DE AD 4F 4B  ..OK");
        let facts = bus.say(Direction::Setup, 0, Note::Setup, &s.to_u64().to_le_bytes()).facts;
        assert_eq!(facts[0], "bmRequestType C0  Vendor, device, device to host");
        assert_eq!(bus.data(0x88, b"hello"), "Data  hello");
    }
}
