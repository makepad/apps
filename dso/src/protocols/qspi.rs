//! Serial flash on one, two or four data lines, with the usual commands known by their opcode.
//! Modes 0 and 3 both sample on the rising clock, so they need no setting.
use super::{
    spi::{clocks, Tick},
    *,
};

const CLK: usize = 0;
const IO0: usize = 1;
const IO1: usize = 2;
const IO2: usize = 3;
const IO3: usize = 4;
const CS: usize = 5;
const LANES: usize = 0;
const ADDRESS: usize = 1;
const DUMMY: usize = 2;
const SELECT: usize = 3;
const AUTO: u32 = 0;
const NO_DUMMY: u32 = 255;
pub const SPEC: Spec = Spec {
    name: "QSPI",
    aliases: &["Quad-SPI", "Dual-SPI", "SPI flash"],
    category: "Parallel & Storage",
    pins: &[
        pin("CLK", 0),
        pin("IO0", 1),
        pin("IO1", 2),
        optional("IO2", PinSource::Logic(3)),
        optional("IO3", PinSource::Logic(4)),
        optional("CS", PinSource::Logic(5)),
    ],
    params: &[
        // Lines for the command, the address and the data. Known opcodes keep their own.
        choice("lanes", AUTO, &[(AUTO, "Lines auto"), (111, "1-1-1"), (112, "1-1-2"), (122, "1-2-2"), (114, "1-1-4"), (144, "1-4-4")]),
        choice("address", AUTO, &[(AUTO, "Address auto"), (24, "24-bit address"), (32, "32-bit address")]),
        choice(
            "dummy",
            AUTO,
            &[(AUTO, "Dummy auto"), (NO_DUMMY, "No dummy"), (2, "2 dummy"), (4, "4 dummy"), (6, "6 dummy"), (8, "8 dummy"), (10, "10 dummy")],
        ),
        choice("cs_high", 0, &[(0, "CS low"), (1, "CS high")]),
    ],
    lanes: &["Host", "Flash"],
    decode,
};

#[derive(Clone, Copy, PartialEq)]
enum Data {
    /// The command has none, or an unknown one may have it either way.
    Unknown,
    Write,
    Read,
}
use Data::{Read, Unknown, Write};

/// The phases of a transaction after its opcode.
#[derive(Clone, Copy)]
struct Format {
    name: &'static str,
    /// Address bits.
    address: u8,
    /// Lines for the address and for the data.
    lines: (u8, u8),
    /// A byte after the address that can make the next transaction start without an opcode.
    mode: bool,
    dummy: u32,
    data: Data,
    /// The address length does not follow the device's address mode.
    fixed: bool,
}
const fn op(name: &'static str, address: u8, data: Data) -> Format {
    Format { name, address, lines: (1, 1), mode: false, dummy: 0, data, fixed: address != 24 }
}
const fn fast(name: &'static str, address: u8, lines: (u8, u8), mode: bool, dummy: u32) -> Format {
    Format { lines, mode, dummy, ..op(name, address, Read) }
}
fn known(opcode: u8) -> Option<Format> {
    Some(match opcode {
        0x01 => op("Write status", 0, Write),
        0x02 => op("Page program", 24, Write),
        0x03 => op("Read", 24, Read),
        0x04 => op("Write disable", 0, Unknown),
        0x05 => op("Read status", 0, Read),
        0x06 => op("Write enable", 0, Unknown),
        0x0B => fast("Fast read", 24, (1, 1), false, 8),
        0x0C => fast("Fast read", 32, (1, 1), false, 8),
        0x11 => op("Write status 3", 0, Write),
        0x12 => op("Page program", 32, Write),
        0x13 => op("Read", 32, Read),
        0x15 => op("Read status 3", 0, Read),
        0x20 => op("Sector erase", 24, Unknown),
        0x21 => op("Sector erase", 32, Unknown),
        0x31 => op("Write status 2", 0, Write),
        0x32 => Format { lines: (1, 4), ..op("Quad page program", 24, Write) },
        0x34 => Format { lines: (1, 4), ..op("Quad page program", 32, Write) },
        0x35 => op("Read status 2", 0, Read),
        0x38 => Format { lines: (4, 4), ..op("Quad I/O page program", 24, Write) },
        0x3B => fast("Dual output read", 24, (1, 2), false, 8),
        0x3C => fast("Dual output read", 32, (1, 2), false, 8),
        0x50 => op("Volatile write enable", 0, Unknown),
        0x52 => op("Block erase 32K", 24, Unknown),
        0x5A => Format { fixed: true, ..fast("Read SFDP", 24, (1, 1), false, 8) },
        0x60 | 0xC7 => op("Chip erase", 0, Unknown),
        0x66 => op("Enable reset", 0, Unknown),
        0x6B => fast("Quad output read", 24, (1, 4), false, 8),
        0x6C => fast("Quad output read", 32, (1, 4), false, 8),
        0x75 => op("Suspend", 0, Unknown),
        0x7A => op("Resume", 0, Unknown),
        0x90 => Format { fixed: true, ..op("Read ID", 24, Read) },
        0x99 => op("Reset", 0, Unknown),
        0x9F => op("JEDEC ID", 0, Read),
        0xAB => Format { fixed: true, ..op("Release power-down", 24, Read) },
        0xB7 => op("Enter 4-byte mode", 0, Unknown),
        0xB9 => op("Power-down", 0, Unknown),
        0xBB => fast("Dual I/O read", 24, (2, 2), true, 0),
        0xBC => fast("Dual I/O read", 32, (2, 2), true, 0),
        0xD8 => op("Block erase 64K", 24, Unknown),
        0xDC => op("Block erase 64K", 32, Unknown),
        0xE9 => op("Leave 4-byte mode", 0, Unknown),
        0xEB => fast("Quad I/O read", 24, (4, 4), true, 4),
        0xEC => fast("Quad I/O read", 32, (4, 4), true, 4),
        _ => return None,
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Opcode,
    Address,
    Mode,
    Dummy,
    Data,
    /// Lines that the transaction needs are not connected.
    Unseen,
}

struct Decoder<'a> {
    bus: &'a SampledBus,
    params: &'a Params,
    out: &'a mut DecodeResult,
    phase: Phase,
    format: Format,
    four_byte: bool,
    /// The next transaction starts with the address of the same command.
    continuous: bool,
    /// Bits on the host's side and on the flash's side. They differ only on single lines.
    words: [u64; 2],
    bits: u32,
    first: usize,
    last: usize,
}
impl Decoder<'_> {
    fn format(&self, opcode: u8) -> Format {
        let known = known(opcode);
        let mut f = known.unwrap_or(op("", 0, Unknown));
        if f.address == 24 && !f.fixed && self.four_byte {
            f.address = 32;
        }
        if known.is_none() || f.address != 0 && !f.fixed {
            f.address = if self.params[ADDRESS] == AUTO { f.address } else { self.params[ADDRESS] as u8 };
        }
        if known.is_none() && self.params[LANES] != AUTO {
            f.lines = ((self.params[LANES] / 10 % 10) as u8, (self.params[LANES] % 10) as u8);
        }
        if known.is_none() || f.dummy != 0 || f.mode {
            f.dummy = match self.params[DUMMY] {
                AUTO => f.dummy,
                NO_DUMMY => 0,
                clocks => clocks,
            };
        }
        f
    }
    /// The first phase from this one on that the command has.
    fn enter(&mut self, phase: Phase) {
        let f = self.format;
        self.phase = match phase {
            Phase::Address if f.address == 0 => return self.enter(Phase::Mode),
            Phase::Mode if !f.mode => return self.enter(Phase::Dummy),
            Phase::Dummy if f.dummy == 0 => Phase::Data,
            phase => phase,
        };
        (self.bits, self.words) = (0, [0; 2]);
    }
    fn width(&self) -> (u8, u32) {
        match self.phase {
            Phase::Opcode => (1, 8),
            Phase::Address => (self.format.lines.0, self.format.address.into()),
            Phase::Mode => (self.format.lines.0, 8),
            // Counted in clocks.
            Phase::Dummy => (1, self.format.dummy),
            Phase::Data | Phase::Unseen => (self.format.lines.1, 8),
        }
    }
    fn clock(&mut self, at: usize, levels: u16) {
        if self.phase == Phase::Unseen {
            return;
        }
        let (lines, width) = self.width();
        if self.bits == 0 {
            self.first = at;
        }
        self.last = at;
        let io = u64::from(levels >> IO0) & ((1 << lines) - 1);
        self.words[0] = self.words[0] << lines | io;
        self.words[1] = self.words[1] << lines | if lines == 1 { u64::from(levels >> IO1 & 1) } else { io };
        self.bits += u32::from(lines);
        if self.bits < width {
            return;
        }
        let event = |kind| Event::new(self.first, at, kind);
        let sent = event(Kind::Control).value(self.words[0], width as u8);
        match self.phase {
            Phase::Opcode => {
                let opcode = self.words[0] as u8;
                self.format = self.format(opcode);
                match opcode {
                    0xB7 => self.four_byte = true,
                    0xE9 | 0x99 => self.four_byte = false,
                    _ => {}
                }
                let quad = self.format.lines.0.max(self.format.lines.1) == 4;
                let unseen = quad && !(self.bus.has(IO2) && self.bus.has(IO3));
                let e = Event { kind: Kind::Command, ..sent }.text_if(!self.format.name.is_empty(), self.format.name);
                self.out.push(e.error_if(unseen, "needs IO2 and IO3"));
                self.enter(if unseen { Phase::Unseen } else { Phase::Address });
            }
            Phase::Address => {
                self.out.push(sent.detail(Detail::Text("address")));
                self.enter(Phase::Mode);
            }
            Phase::Mode => {
                self.continuous = self.words[0] >> 4 & 3 == 2;
                self.out.push(sent.detail(Detail::Text(if self.continuous { "continuous read" } else { "mode" })));
                self.enter(Phase::Dummy);
            }
            Phase::Dummy => {
                self.out.push(event(Kind::Control).detail(Detail::Text("dummy")));
                self.enter(Phase::Data);
            }
            Phase::Data | Phase::Unseen => {
                let sides = match self.format.data {
                    Write => 0..1,
                    Read => 1..2,
                    // More lines carry the same bits for both.
                    Unknown if lines > 1 => 0..1,
                    Unknown => 0..2,
                };
                for side in sides {
                    self.out.push(event(Kind::Data).value(self.words[side], 8).lane(side as u8));
                }
                self.enter(Phase::Data);
            }
        }
    }
    fn end(&mut self, at: usize, error: &'static str) {
        if self.bits != 0 && self.phase != Phase::Unseen {
            self.out.push(Event::new(self.first, at, Kind::Partial).error(error));
            self.continuous = false;
        }
        self.enter(if self.continuous { Phase::Address } else { Phase::Opcode });
        self.continuous = false;
    }
}

fn decode(bus: &SampledBus, params: &Params, out: &mut DecodeResult) -> Result<(), String> {
    let mut d = Decoder {
        bus,
        params,
        out,
        phase: Phase::Opcode,
        format: op("", 0, Unknown),
        four_byte: false,
        continuous: false,
        words: [0; 2],
        bits: 0,
        first: 0,
        last: 0,
    };
    clocks(bus, CLK, CS, params[SELECT] != 0, true, |tick| match tick {
        Tick::Clock(at, levels) => d.clock(at, levels),
        Tick::End(at, cut) => d.end(at, cut.text()),
    });
    Ok(())
}
