//! Says in plain words what a USB packet is. The decoder follows the control transfers of one
//! device: its configuration tells what each endpoint carries.
#![forbid(unsafe_code)]
use crate::usb_gadget_deck::{character, key, key_name};
use makepad_os_core::usb::{
    parse_device, walk_config, ConfigItem, InterfaceDesc, SetupPacket, TransferType, AUDIO_SUBCLASS_MIDI, CLASS_AUDIO, CLASS_CDC, CLASS_CDC_DATA,
    CLASS_HID, CLASS_HUB, CLASS_MISC, CLASS_MSC, CLASS_VIDEO, CLASS_WIRELESS, DESC_CONFIG, DESC_DEVICE, DESC_HID, DESC_HID_REPORT, DESC_STRING,
};
use makepad_os_dwc3_gadget::{
    telemetry::{describe_midi, describe_setup, BusEventV2, Direction, Note, FLAG_STALLED},
    usb2::*,
};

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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Decoded {
    pub text: String,
    /// What the bytes mean, one per line, for the packet's detail view.
    pub facts: Vec<String>,
}
impl Decoded {
    fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), facts: Vec::new() }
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
    pub fn decode(&mut self, event: &BusEventV2) -> Decoded {
        let data = event.preview();
        match (event.note, event.dir) {
            (Note::Stall, _) => self.stall(event.ep),
            (_, Direction::Bus) => {
                if matches!(event.note, Note::Attached | Note::Detached | Note::FrontUnplugged) {
                    *self = Self::default();
                } else if event.note == Note::Reset {
                    self.gap();
                }
                Decoded::new(event.note.text())
            }
            (_, Direction::Setup) => self.begin(data),
            (Note::Zero, _) if event.ep == 0 => self.status(),
            (Note::Zero, _) => Decoded::new("Zero length, end of transfer"),
            _ if event.ep == 0 => self.control(data),
            _ => self.data(event, data),
        }
    }

    fn stall(&mut self, ep: u8) -> Decoded {
        if ep != 0 {
            return Decoded::new(format!("STALL on EP{ep:02X}, halted until the host clears it"));
        }
        self.stage.clear();
        match self.setup.take() {
            Some(s) => Decoded::new(format!("STALL, refused {}", self.request(s))),
            None => Decoded::new("STALL on the control pipe"),
        }
    }

    // ---- control transfers --------------------------------------------------------------------

    fn begin(&mut self, data: &[u8]) -> Decoded {
        self.stage.clear();
        let Ok(bytes) = <[u8; 8]>::try_from(data) else {
            self.setup = None;
            return Decoded::new(format!("SETUP of {} bytes", data.len()));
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
        Decoded {
            text: self.request(s),
            facts: vec![
                format!("bmRequestType {:02X}  {kind}, {to}, {way}", s.request_type),
                format!("bRequest {:02X}  wValue {:04X}", s.request, s.value),
                format!("wIndex {:04X}  wLength {}", s.index, s.length),
            ],
        }
    }
    fn class_of(&self, interface: u16) -> Option<(u8, u8)> {
        self.interfaces.get(usize::from(interface as u8)).copied()
    }
    /// A request by name.
    fn request(&self, s: SetupPacket) -> String {
        let class = self.class_of(s.index).map(|c| c.0);
        match (s.request_type, s.request) {
            (0x80 | 0x81, GET_DESCRIPTOR) if s.value >> 8 == u16::from(DESC_HID_REPORT) => format!("GET_DESCRIPTOR(HID Report, if{})", s.index),
            (2, CLEAR_FEATURE) if s.value == 0 => format!("CLEAR_FEATURE(HALT, EP{:02X})", s.index),
            (2, SET_FEATURE) if s.value == 0 => format!("SET_FEATURE(HALT, EP{:02X})", s.index),
            (0, SET_FEATURE | CLEAR_FEATURE) if s.value == 1 => {
                format!("{}_FEATURE(REMOTE_WAKEUP)", if s.request == SET_FEATURE { "SET" } else { "CLEAR" })
            }
            (0xa1, 0xfe) if class != Some(CLASS_HID) => "GET_MAX_LUN".into(),
            (0x21, 0xff) if class != Some(CLASS_HID) => "BULK_ONLY_RESET".into(),
            (0x21 | 0xa1 | 0x22 | 0xa2, request) if class == Some(CLASS_AUDIO) => {
                let name = match request {
                    0x01 => "SET_CUR",
                    0x81 => "GET_CUR",
                    0x82 => "GET_MIN",
                    0x83 => "GET_MAX",
                    0x84 => "GET_RES",
                    _ => return format!("Audio request {request:02X} (wValue {:04X})", s.value),
                };
                format!("{name}(audio, control {:02X})", s.value >> 8)
            }
            (0x21 | 0xa1, request @ (SET_REPORT | GET_REPORT)) if class == Some(CLASS_HID) => {
                let kind = ["", "Input ", "Output ", "Feature "].get(usize::from(s.value >> 8)).copied().unwrap_or("");
                format!("{}_REPORT({kind}{}, if{})", if request == SET_REPORT { "SET" } else { "GET" }, s.value & 0xff, s.index)
            }
            (kind, request) if kind >> 5 & 3 == 2 => {
                let way = if s.device_to_host() { "IN" } else { "OUT" };
                format!("Vendor {way} request {request:02X} (wValue {:04X}, wIndex {:04X}, {} B)", s.value, s.index, s.length)
            }
            _ => describe_setup(s),
        }
    }
    fn status(&mut self) -> Decoded {
        self.stage.clear();
        match self.setup.take() {
            Some(s) => Decoded::new(format!("{} done", self.request(s).split('(').next().unwrap_or_default().trim_end())),
            None => Decoded::new("Zero length"),
        }
    }
    fn control(&mut self, data: &[u8]) -> Decoded {
        self.stage.extend_from_slice(data);
        let Some(s) = self.setup else { return Decoded::new(format!("Control data  {}", preview(data))) };
        let b = std::mem::take(&mut self.stage);
        let out = self.answer(s, &b).unwrap_or_else(|| Decoded::new(format!("{} B  {}", b.len(), preview(data))));
        self.stage = b;
        out
    }
    /// The data stage of a request, `b` being all of it so far.
    fn answer(&mut self, s: SetupPacket, b: &[u8]) -> Option<Decoded> {
        Some(match (s.request_type, s.request) {
            (0x80 | 0x81, GET_DESCRIPTOR) => return self.descriptor((s.value >> 8) as u8, s.value as u8, b),
            (0x80..=0x82, GET_STATUS) => {
                let v = u16::from(*b.first()?);
                Decoded::new(match s.request_type {
                    0x82 if v & 1 != 0 => "Status: halted".to_string(),
                    0x82 => "Status: not halted".to_string(),
                    0x80 => format!("Status: {}-powered{}", if v & 1 != 0 { "self" } else { "bus" }, if v & 2 != 0 { ", may wake the host" } else { "" }),
                    _ => "Status".to_string(),
                })
            }
            (0x80, GET_CONFIGURATION) => Decoded::new(format!("Configuration {}", b.first()?)),
            (0x81, GET_INTERFACE) => Decoded::new(format!("Interface {} uses setting {}", s.index, b.first()?)),
            (0x21, SET_LINE_CODING) | (0xa1, GET_LINE_CODING) if b.len() == 7 => {
                let c = CdcLineCoding::parse(b)?;
                Decoded {
                    text: format!("Line coding {}", line_coding(c)),
                    facts: vec![
                        format!("{} baud, {} data bits", c.baud, c.data_bits),
                        format!("parity {}, {} stop", ["none", "odd", "even", "mark", "space"][usize::from(c.parity)],
                            ["1", "1.5", "2"][usize::from(c.stop_bits)]),
                    ],
                }
            }
            (0xa1, 0xfe) => Decoded::new(format!("{} disk unit(s)", u16::from(*b.first()?) + 1)),
            (0x21, SET_REPORT) if b.len() == 1 && s.value >> 8 == 2 => {
                let on: Vec<_> = [(1, "Num"), (2, "Caps"), (4, "Scroll")].iter().filter(|l| b[0] & l.0 != 0).map(|l| l.1).collect();
                Decoded::new(format!("Keyboard lights: {}", if on.is_empty() { "off".into() } else { on.join(", ") }))
            }
            _ => return None,
        })
    }
    fn descriptor(&mut self, kind: u8, index: u8, b: &[u8]) -> Option<Decoded> {
        match kind {
            DESC_DEVICE => {
                let Some(d) = parse_device(b) else { return Some(Decoded::new(format!("Device descriptor, first {} B", b.len()))) };
                Some(Decoded {
                    text: format!("Device {:04X}:{:04X}, {}", d.vendor, d.product, class_name(d.class, b[5])),
                    facts: vec![
                        format!("VID {:04X}  PID {:04X}", d.vendor, d.product),
                        format!("bDeviceClass {:02X} {}", d.class, class_name(d.class, b[5])),
                        format!("USB {:x}.{:x}, EP0 {} B, {} configuration(s)", d.usb_bcd >> 8, d.usb_bcd >> 4 & 15, d.max_packet0, d.configs),
                    ],
                })
            }
            DESC_CONFIG => self.configuration(b),
            DESC_STRING if index == 0 => Some(Decoded::new("String languages")),
            DESC_STRING => {
                let end = usize::from(*b.first()?).min(b.len());
                let units: Vec<u16> = b.get(2..end)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                Some(Decoded::new(format!("\"{}\"", String::from_utf16_lossy(&units))))
            }
            6 => Some(Decoded::new("Device qualifier")),
            7 => Some(Decoded::new(format!("Other speed configuration, {} B", b.len()))),
            DESC_HID => Some(Decoded::new("HID descriptor")),
            DESC_HID_REPORT => Some(Decoded::new(format!("HID report descriptor, {} B", b.len()))),
            _ => None,
        }
    }
    fn configuration(&mut self, b: &[u8]) -> Option<Decoded> {
        let &[_, _, lo, hi, interfaces, value, ..] = b else { return None };
        let total = u16::from_le_bytes([lo, hi]);
        if b.len() < usize::from(total) {
            return Some(Decoded::new(format!("Configuration {value}, {} of {total} B", b.len())));
        }
        (self.endpoints, self.interfaces) = (Vec::new(), Vec::new());
        let mut facts = Vec::new();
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
                let setting = if i.alt == 0 { String::new() } else { format!(" setting {}", i.alt) };
                facts.push(format!("if{}{setting}  class {:02X} {name}", i.number, i.class));
            }
            ConfigItem::Endpoint(e) => {
                let Some(i) = now else { return };
                let kind = match e.transfer_type() {
                    TransferType::Control => "control",
                    TransferType::Isochronous => "isochronous",
                    TransferType::Bulk => "bulk",
                    TransferType::Interrupt => "interrupt",
                };
                facts.push(format!("   EP{:02X} {} {kind} {} B", e.address, if e.is_in() { "IN" } else { "OUT" }, e.max_packet_size()));
                self.endpoints.push(Endpoint { address: e.address, interface: (i.number, i.alt), class: i.class, subclass: i.subclass, protocol: i.protocol });
            }
            _ => {}
        });
        Some(Decoded { text: format!("Configuration {value}, {interfaces} interface(s): {}", names.join(", ")), facts })
    }

    // ---- data endpoints -----------------------------------------------------------------------

    fn data(&mut self, event: &BusEventV2, b: &[u8]) -> Decoded {
        let ep = endpoint(event);
        let used = |e: &&Endpoint| {
            let setting = self.settings.iter().find(|s| s.0 == e.interface.0).map_or(0, |s| s.1);
            e.address == ep && e.interface.1 == setting
        };
        let of = self.endpoints.iter().find(used).or_else(|| self.endpoints.iter().find(|e| e.address == ep));
        match of.map(|e| (e.class, e.subclass, e.protocol)) {
            Some((CLASS_HID, _, protocol)) => hid(protocol, b),
            Some((CLASS_CDC_DATA, ..)) => Decoded::new(format!("Serial  {}", ascii(b))),
            Some((CLASS_CDC, ..)) => notification(b),
            Some((CLASS_AUDIO, AUDIO_SUBCLASS_MIDI, _)) => midi(b),
            Some((CLASS_MSC, ..)) => self.storage(event, b),
            // Also a disk whose enumeration the log missed: these signatures are its own.
            _ if b.len() == 31 && b.starts_with(CBW) || b.len() == 13 && b.starts_with(CSW) => self.storage(event, b),
            of => Decoded::new(format!("{}  {}", of.map_or("Data", |c| class_name(c.0, c.1)), preview(b))),
        }
    }
    fn storage(&mut self, event: &BusEventV2, b: &[u8]) -> Decoded {
        let word = |at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        if b.len() == 31 && b.starts_with(CBW) {
            let length = word(8);
            let scsi = Scsi::parse(&b[15..31]);
            self.command = Some(scsi);
            return Decoded {
                text: format!("CBW {scsi}"),
                facts: vec![
                    format!("CBW tag {:08X}, unit {}", word(4), b[13] & 15),
                    format!("{length} B {}", if b[12] & 0x80 != 0 { "to the host" } else { "to the device" }),
                    format!("SCSI {:02X} {}", scsi.code, scsi.name()),
                ],
            };
        }
        if b.len() == 13 && b.starts_with(CSW) {
            let result = match b[12] {
                0 => "Pass",
                1 => "Fail",
                2 => "Phase error",
                _ => "Unknown status",
            };
            let what = self.command.take().map_or_else(String::new, |c| format!(", {}", c.name()));
            return Decoded {
                text: format!("CSW {result}{what}"),
                facts: vec![format!("CSW tag {:08X}", word(4)), format!("residue {} B, status {}", word(8), b[12])],
            };
        }
        let big = |at: usize| b.get(at..at + 4).map(|v| u32::from_be_bytes([v[0], v[1], v[2], v[3]]));
        match self.command {
            Some(Scsi { code: 0x12, .. }) if b.len() >= 32 => Decoded::new(format!("INQUIRY data: {} {}", ascii(&b[8..16]).trim(), ascii(&b[16..32]).trim())),
            Some(Scsi { code: 0x25, .. }) if b.len() == 8 => {
                let (last, size) = (big(0).unwrap_or(0), big(4).unwrap_or(0));
                let bytes = (u64::from(last) + 1) * u64::from(size);
                Decoded::new(format!("Capacity {:.1} GB, {size} B blocks", bytes as f64 / 1e9))
            }
            Some(c) => Decoded::new(format!("{} data, {} B", c.name(), event.wire_len)),
            None => Decoded::new(format!("Storage data, {} B", event.wire_len)),
        }
    }
}

// ---- HID ------------------------------------------------------------------------------------------

fn hid(protocol: u8, b: &[u8]) -> Decoded {
    match (protocol, b) {
        (1, &[modifiers, reserved, a, b, c, d, e, f]) => keyboard([modifiers, reserved, a, b, c, d, e, f]),
        (2, &[buttons, dx, dy, ref rest @ ..]) => mouse(buttons, dx as i8, dy as i8, rest.first().map_or(0, |&w| w as i8)),
        _ => Decoded::new(format!("HID report, {} B  {}", b.len(), hex(b, 10))),
    }
}
fn usage_name(usage: u8) -> String {
    let name = key_name(usage);
    if !name.is_empty() {
        return name.into();
    }
    match usage {
        key::F1..=key::F12 => format!("F{}", usage - key::F1 + 1),
        0x46 => "Print Screen".into(),
        0x47 => "Scroll Lock".into(),
        0x48 => "Pause".into(),
        0x49 => "Insert".into(),
        0x53 => "Num Lock".into(),
        0x54..=0x57 => format!("Keypad {}", ["/", "*", "−", "+"][usize::from(usage - 0x54)]),
        0x58 => "Keypad Enter".into(),
        0x59..=0x61 => format!("Keypad {}", usage - 0x58),
        0x62 => "Keypad 0".into(),
        0x63 => "Keypad .".into(),
        0x65 => "Menu".into(),
        0x68..=0x73 => format!("F{}", usage - 0x68 + 13),
        _ => character(usage, false).map_or_else(|| format!("key {usage:02X}"), |c| c.to_uppercase().to_string()),
    }
}
fn keyboard(b: [u8; 8]) -> Decoded {
    const MODIFIERS: [&str; 8] = ["Ctrl", "Shift", "Alt", "GUI", "Right Ctrl", "Right Shift", "Right Alt", "Right GUI"];
    let r = BootKeyboardReport::parse(b);
    if r.keys.iter().all(|&k| k == 1) {
        return Decoded::new("Keyboard: too many keys");
    }
    let mut held: Vec<String> = MODIFIERS.iter().enumerate().filter(|(i, _)| r.modifiers & 1 << i != 0).map(|(_, n)| n.to_string()).collect();
    let keys: Vec<u8> = r.keys.into_iter().filter(|&k| k > 3).collect();
    held.extend(keys.iter().map(|&k| usage_name(k)));
    if held.is_empty() {
        return Decoded::new("Keyboard: all keys up");
    }
    let usages: String = keys.iter().map(|k| format!(" {k:02X}")).collect();
    Decoded { text: format!("Keyboard: {}", held.join(" + ")), facts: vec![format!("modifiers {:02X}, usages{usages}", r.modifiers)] }
}
fn mouse(buttons: u8, dx: i8, dy: i8, wheel: i8) -> Decoded {
    let down: Vec<_> = [(1, "Left"), (2, "Right"), (4, "Middle")].iter().filter(|b| buttons & b.0 != 0).map(|b| b.1).collect();
    let mut text = format!("Mouse: {} dx {dx:+} dy {dy:+}", if down.is_empty() { "no button".into() } else { down.join(" + ") });
    if wheel != 0 {
        text += &format!(" wheel {wheel:+}");
    }
    Decoded::new(text)
}

// ---- serial and MIDI ------------------------------------------------------------------------------

pub fn line_coding(c: CdcLineCoding) -> String {
    let parity = ["N", "O", "E", "M", "S"][usize::from(c.parity.min(4))];
    let stops = ["1", "1.5", "2"][usize::from(c.stop_bits.min(2))];
    format!("{} {}{parity}{stops}", c.baud, c.data_bits)
}
fn notification(b: &[u8]) -> Decoded {
    match b {
        [0xa1, 0x20, _, _, _, _, _, _, bits, ..] => {
            let on: Vec<_> = ["DCD", "DSR", "break", "RI", "framing error", "parity error", "overrun"].iter().enumerate()
                .filter(|(i, _)| bits & 1 << i != 0).map(|(_, n)| *n).collect();
            Decoded::new(format!("Serial state: {}", if on.is_empty() { "idle".into() } else { on.join(", ") }))
        }
        [0xa1, 0x00, on, ..] => Decoded::new(if *on != 0 { "Network connected" } else { "Network disconnected" }),
        _ => Decoded::new(format!("Notification  {}", hex(b, 10))),
    }
}
fn midi(b: &[u8]) -> Decoded {
    let events: Vec<_> = b.chunks_exact(4).filter(|c| c.iter().any(|&v| v != 0)).map(|c| describe_midi(MidiEventPacket([c[0], c[1], c[2], c[3]]))).collect();
    match events.as_slice() {
        [] => Decoded::new("MIDI, empty"),
        [one] => Decoded::new(one.clone()),
        [first, ..] => Decoded { text: format!("{first}, {} more", events.len() - 1), facts: events },
    }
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

pub fn hex(b: &[u8], most: usize) -> String {
    let mut s: String = b.iter().take(most).map(|v| format!("{v:02X} ")).collect();
    if b.len() > most {
        s.push('…');
    }
    s.trim_end().into()
}
/// Printable text as it is, line ends as their escapes and other bytes as dots.
pub fn ascii(b: &[u8]) -> String {
    let mut s = String::new();
    for &v in b {
        match v {
            b'\r' => s.push_str("\\r"),
            b'\n' => s.push_str("\\n"),
            b'\t' => s.push_str("\\t"),
            0x20..=0x7e => s.push(v.into()),
            _ => s.push('.'),
        }
    }
    s
}
/// Text where the bytes are text, otherwise the bytes and their characters.
fn preview(b: &[u8]) -> String {
    if !b.is_empty() && b.iter().all(|v| matches!(v, 0x20..=0x7e | b'\r' | b'\n' | b'\t')) {
        return ascii(b);
    }
    let letters: String = b.iter().take(8).map(|&v| if v.is_ascii_graphic() { char::from(v) } else { '.' }).collect();
    format!("{}  {letters}", hex(b, 8))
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

    struct Bus(Decoder);
    impl Bus {
        fn say(&mut self, dir: Direction, ep: u8, note: Note, data: &[u8]) -> Decoded {
            self.0.decode(&test_event(1, 0, dir, ep, note, data))
        }
        fn setup(&mut self, s: SetupPacket) -> String {
            self.say(Direction::Setup, 0, Note::Setup, &s.to_u64().to_le_bytes()).text
        }
        fn answer(&mut self, data: &[u8]) -> Decoded {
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
            let mut bus = Self(Decoder::default());
            bus.setup(SetupPacket::get_descriptor(DESC_CONFIG, 0, 255));
            bus.answer(&config);
            bus
        }
    }

    #[test]
    fn standard_requests_and_their_descriptors_are_named() {
        let mut bus = Bus(Decoder::default());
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
        let mut fresh = Bus(Decoder::default());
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
        assert_eq!(Bus(Decoder::default()).data(1, &cbw(&[0x12], true)), "CBW INQUIRY");
    }
    #[test]
    fn vendor_requests_show_their_fields() {
        let mut bus = Bus(Decoder::default());
        let s = SetupPacket::new(0xc0, 1, 0x1234, 2, 4);
        assert_eq!(bus.setup(s), "Vendor IN request 01 (wValue 1234, wIndex 0002, 4 B)");
        assert_eq!(bus.answer(&[0xde, 0xad, b'O', b'K']).text, "4 B  DE AD 4F 4B  ..OK");
        let facts = bus.say(Direction::Setup, 0, Note::Setup, &s.to_u64().to_le_bytes()).facts;
        assert_eq!(facts[0], "bmRequestType C0  Vendor, device, device to host");
        assert_eq!(bus.data(0x88, b"hello"), "Data  hello");
    }
}
