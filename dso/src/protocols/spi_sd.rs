//! SD cards on an SPI bus: commands, responses and data blocks with their checksums.
use super::{
    spi::{Cut, Item},
    *,
};

const MISO: usize = 3;
const CHECK: usize = 0;
pub const SPEC: Spec = Spec {
    name: "SD over SPI",
    aliases: &["SD card", "SPI-SD", "SD"],
    category: "Parallel & Storage",
    // In the order of `spi::SPEC`.
    pins: &[pin("MOSI", 0), pin("CLK", 1), optional("CS", PinSource::Logic(2)), optional("MISO", PinSource::Logic(3))],
    // A card checks only CMD0 and CMD8 until CMD59 tells it to check all, so hosts may send dummies.
    params: &[choice("crc", 0, &[(0, "CRC as the card"), (1, "Check every CRC")])],
    lanes: &["Host", "Card"],
    decode,
};

pub fn command_name(index: u8, application: bool) -> &'static str {
    match (index, application) {
        (13, true) => "SD status",
        (22, true) => "Send written blocks",
        (23, true) => "Set pre-erase count",
        (41, true) => "Send operating condition",
        (51, true) => "Send SCR",
        (0, _) => "Go idle",
        (1, _) => "Send operating condition",
        (6, _) => "Switch function",
        (8, _) => "Send interface condition",
        (9, _) => "Send CSD",
        (10, _) => "Send CID",
        (12, _) => "Stop transmission",
        (13, _) => "Send status",
        (16, _) => "Set block length",
        (17, _) => "Read single block",
        (18, _) => "Read multiple blocks",
        (24, _) => "Write block",
        (25, _) => "Write multiple blocks",
        (27, _) => "Program CSD",
        (32, _) => "Erase start",
        (33, _) => "Erase end",
        (38, _) => "Erase",
        (55, _) => "Application command",
        (58, _) => "Read OCR",
        (59, _) => "Switch CRC",
        _ => "command",
    }
}

/// CRC-7 with polynomial 0x09, in the upper bits as it is sent.
pub fn crc7(crc: u8, byte: u8) -> u8 {
    (0..8).fold(crc ^ byte, |c, _| c << 1 ^ if c & 0x80 != 0 { 0x12 } else { 0 })
}
/// CRC-16 with polynomial 0x1021, most significant bit first.
pub fn crc16(crc: u16, byte: u8) -> u16 {
    (0..8).fold(crc ^ u16::from(byte) << 8, |c, _| c << 1 ^ if c & 0x8000 != 0 { 0x1021 } else { 0 })
}

#[derive(Clone, Copy)]
struct Byte {
    first: usize,
    last: usize,
    value: u8,
}
impl Byte {
    fn event(self, kind: Kind, lane: u8) -> Event {
        Event::new(self.first, self.last, kind).value(self.value.into(), 8).lane(lane)
    }
}

/// A data block under way, then its two checksum bytes.
#[derive(Clone, Copy)]
struct Block {
    left: u32,
    crc: u16,
    high: Option<Byte>,
}
impl Block {
    fn new(bytes: u32) -> Self {
        Self { left: bytes, crc: 0, high: None }
    }
    /// Returns true after the last byte of the checksum.
    fn take(&mut self, b: Byte, lane: u8, checked: bool, out: &mut DecodeResult) -> bool {
        if self.left > 0 {
            self.left -= 1;
            self.crc = crc16(self.crc, b.value);
            out.push(b.event(Kind::Data, lane));
            return false;
        }
        let Some(high) = self.high else {
            self.high = Some(b);
            return false;
        };
        let sent = u16::from_be_bytes([high.value, b.value]);
        let e = Event::new(high.first, b.last, Kind::Crc).value(sent.into(), 16).lane(lane);
        out.push(checksum(e, sent == self.crc, checked, "CRC-16"));
        true
    }
}
fn checksum(e: Event, good: bool, checked: bool, name: &'static str) -> Event {
    e.error_if(!good && checked, name).text_if(!good && !checked, "not checked")
}

enum Host {
    Idle,
    Command { bytes: [Byte; 6], count: usize },
    /// Blocks to write follow. True for any number of them.
    Token(bool),
    Block(bool, Block),
}

/// What the card sends next.
enum Card {
    Quiet,
    /// A response within this many bytes. The first `skip` bytes still belong to a stopped read.
    Response { skip: u8, left: u8 },
    /// The bytes of a response after the first one.
    Rest { first: usize, left: u8, value: u64, bits: u8 },
    Token,
    Block(Block),
    /// The answer to a written block.
    Written,
}

struct Session<'a> {
    out: &'a mut DecodeResult,
    every_crc: bool,
    replies: bool,
    host: Host,
    card: Card,
    /// The command that the card answers.
    index: u8,
    application: bool,
    block_length: u32,
}
impl Session<'_> {
    /// How many bytes a read command returns per block, or zero.
    fn read_length(&self) -> u32 {
        match (self.index, self.application) {
            (13, true) | (6, false) => 64,
            (51, true) => 8,
            (22, true) => 4,
            (9 | 10, false) => 16,
            (17 | 18, false) => self.block_length,
            _ => 0,
        }
    }
    fn command(&mut self, bytes: [Byte; 6]) {
        let index = bytes[0].value & 0x3F;
        self.application = self.index == 55 && !self.application;
        self.index = index;
        let command = Event::new(bytes[0].first, bytes[0].last, Kind::Command).value(index.into(), 6);
        self.out.push(command.detail(Detail::SdCommand { index, application: self.application }));
        let argument = bytes[1..5].iter().fold(0, |v, b| v << 8 | u64::from(b.value));
        self.out.push(Event::new(bytes[1].first, bytes[4].last, Kind::Control).value(argument, 32).detail(Detail::Text("argument")));
        let sent = bytes[5].value;
        let good = bytes[..5].iter().fold(0, |c, b| crc7(c, b.value)) | 1 == sent;
        let checked = self.every_crc || matches!(index, 0 | 8);
        let e = Event::new(bytes[5].first, bytes[5].last, Kind::Crc).value((sent >> 1).into(), 7);
        self.out.push(checksum(e, good, checked, "CRC-7"));
        if !self.application {
            match index {
                16 if (1..=2048).contains(&argument) => self.block_length = argument as u32,
                59 => self.every_crc |= argument & 1 != 0,
                _ => {}
            }
        }
        self.host = match index {
            24 | 27 if !self.application => Host::Token(false),
            25 if !self.application => Host::Token(true),
            _ => Host::Idle,
        };
        if self.replies {
            self.card = Card::Response { skip: u8::from(index == 12), left: 10 };
        }
    }
    fn host(&mut self, b: Byte) {
        let starts = b.value & 0xC0 == 0x40;
        match &mut self.host {
            Host::Command { bytes, count } => {
                bytes[*count] = b;
                *count += 1;
                if *count == 6 {
                    let bytes = *bytes;
                    self.command(bytes);
                }
            }
            Host::Block(many, block) => {
                let many = *many;
                if block.take(b, 0, self.every_crc, self.out) {
                    self.host = if many { Host::Token(true) } else { Host::Idle };
                    if self.replies {
                        self.card = Card::Written;
                    }
                }
            }
            Host::Token(many) if b.value == if *many { 0xFC } else { 0xFE } => {
                let length = if self.index == 27 { 16 } else { self.block_length };
                self.host = Host::Block(*many, Block::new(length));
                self.out.push(b.event(Kind::Sync, 0).detail(Detail::Text("start block")));
            }
            Host::Token(true) if b.value == 0xFD => {
                self.out.push(b.event(Kind::Stop, 0).detail(Detail::Text("stop transmission")));
                self.host = Host::Idle;
            }
            Host::Idle | Host::Token(_) if starts => self.host = Host::Command { bytes: [b; 6], count: 1 },
            Host::Idle | Host::Token(_) => {}
        }
    }
    /// After the whole response: a read command's data comes next.
    fn answered(&mut self) {
        self.card = if self.read_length() != 0 { Card::Token } else { Card::Quiet };
    }
    fn card(&mut self, b: Byte) {
        match &mut self.card {
            Card::Quiet => {}
            Card::Response { skip, .. } if *skip > 0 => *skip -= 1,
            Card::Response { left, .. } if b.value & 0x80 != 0 => {
                *left -= 1;
                if *left == 0 {
                    self.out.push(b.event(Kind::Acknowledge, 1).error("no response"));
                    (self.card, self.host) = (Card::Quiet, Host::Idle);
                }
            }
            Card::Response { .. } => {
                let error = match b.value {
                    v if v & 0x04 != 0 => "illegal command",
                    v if v & 0x08 != 0 => "command CRC",
                    v if v & 0x20 != 0 => "address",
                    v if v & 0x40 != 0 => "parameter",
                    v if v & 0x10 != 0 => "erase sequence",
                    v if v & 0x02 != 0 => "erase reset",
                    _ => "",
                };
                let state = if b.value & 1 != 0 { "R1 idle" } else { "R1 ready" };
                self.out.push(b.event(Kind::Acknowledge, 1).detail(Detail::Text(state)).error(error));
                let rest = match self.index {
                    _ if !error.is_empty() => 0,
                    8 | 58 if !self.application => 4,
                    13 => 1,
                    _ => 0,
                };
                if rest > 0 {
                    self.card = Card::Rest { first: 0, left: rest, value: 0, bits: 0 };
                } else if error.is_empty() {
                    self.answered();
                } else {
                    // A refused command has no data.
                    self.card = Card::Quiet;
                    if matches!(self.host, Host::Token(_)) {
                        self.host = Host::Idle;
                    }
                }
            }
            Card::Rest { first, left, value, bits } => {
                if *bits == 0 {
                    *first = b.first;
                }
                *value = *value << 8 | u64::from(b.value);
                *bits += 8;
                *left -= 1;
                if *left == 0 {
                    let name = match self.index {
                        8 => "R7 interface",
                        58 => "R3 OCR",
                        _ => "R2 status",
                    };
                    let e = Event::new(*first, b.last, Kind::Control).value(*value, *bits).lane(1);
                    self.out.push(e.detail(Detail::Text(name)));
                    self.answered();
                }
            }
            Card::Token if b.value == 0xFE => {
                self.out.push(b.event(Kind::Sync, 1).detail(Detail::Text("start block")));
                self.card = Card::Block(Block::new(self.read_length()));
            }
            Card::Token if b.value != 0 && b.value < 0x20 => {
                let error = match b.value {
                    v if v & 0x08 != 0 => "out of range",
                    v if v & 0x04 != 0 => "card ECC failed",
                    v if v & 0x02 != 0 => "card controller",
                    v if v & 0x10 != 0 => "card locked",
                    _ => "read error",
                };
                self.out.push(b.event(Kind::Error, 1).error(error));
                self.card = Card::Quiet;
            }
            Card::Token => {}
            Card::Block(block) => {
                // A card always sends a true checksum, whether or not the host asks for it.
                if block.take(b, 1, true, self.out) {
                    self.card = if self.index == 18 { Card::Token } else { Card::Quiet };
                }
            }
            Card::Written if b.value & 0x11 == 1 => {
                let (name, error) = match b.value >> 1 & 7 {
                    2 => ("accepted", ""),
                    5 => ("", "CRC-16 refused"),
                    6 => ("", "write error"),
                    _ => ("", "invalid data response"),
                };
                self.out.push(b.event(Kind::Acknowledge, 1).text_if(!name.is_empty(), name).error(error));
                self.card = Card::Quiet;
            }
            Card::Written => {}
        }
    }
    /// The select line went away or the record ended.
    fn end(&mut self, at: usize, error: &'static str) {
        if let Host::Command { bytes, .. } = &self.host {
            self.out.push(Event::new(bytes[0].first, at, Kind::Partial).error(error));
        } else if matches!(self.host, Host::Block(..)) {
            self.out.push(Event::new(at, at, Kind::Partial).error(error));
        }
        if matches!(self.card, Card::Block(_) | Card::Rest { .. }) {
            self.out.push(Event::new(at, at, Kind::Partial).lane(1).error(error));
        }
        (self.host, self.card) = (Host::Idle, Card::Quiet);
    }
}

fn decode(bus: &SampledBus, params: &Params, out: &mut DecodeResult) -> Result<(), String> {
    let mut s = Session {
        out,
        every_crc: params[CHECK] != 0,
        replies: bus.has(MISO),
        host: Host::Idle,
        card: Card::Quiet,
        index: 0,
        application: false,
        block_length: 512,
    };
    // Mode 0, select low, bytes with the high bit first.
    spi::words(bus, &[0, 0, 8, 0, 0, 0], |item| match item {
        Item::Word { first, last, words } => {
            let byte = |side: usize| Byte { first, last, value: words[side] as u8 };
            // The card answers a command at the earliest in the byte after it.
            s.card(byte(1));
            s.host(byte(0));
        }
        Item::End { begun, at, cut } => {
            if let Some(first) = begun {
                s.out.push(Event::new(first, at, Kind::Partial).error(cut.text()));
            }
            // Without a select line, a pause between two bytes means nothing.
            if cut != Cut::Paused {
                s.end(at, cut.text());
            }
        }
    });
    // An unfinished command is reported from its start, after its last byte.
    out.sort();
    Ok(())
}
