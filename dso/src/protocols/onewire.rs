//! 1-Wire resets, ROM selection and data, at standard and overdrive speed.
use super::*;

const DQ: usize = 0;
const SPEED: usize = 0;
pub const SPEC: Spec = Spec {
    name: "1-Wire",
    aliases: &["OneWire", "1Wire"],
    category: "Embedded",
    pins: &[pin("DQ", 0)],
    params: &[choice("overdrive", 0, &[(0, "Standard speed"), (1, "Overdrive")])],
    lanes: &[],
    decode,
};

/// Slot timing in seconds.
struct Timing {
    /// The shortest low that is a reset rather than a zero.
    reset: f64,
    /// The shortest reset the standard allows, less 5 % for clocks.
    legal_reset: f64,
    /// A device answers a reset within this time, with a low at least `presence` long.
    answer: f64,
    presence: f64,
    /// A shorter low is a one.
    one: f64,
}
const STANDARD: Timing = Timing { reset: 240e-6, legal_reset: 456e-6, answer: 120e-6, presence: 45e-6, one: 15e-6 };
const OVERDRIVE: Timing = Timing { reset: 24e-6, legal_reset: 45e-6, answer: 12e-6, presence: 5e-6, one: 2.5e-6 };

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    /// Nothing is aligned before the first reset.
    Waiting,
    RomCommand,
    /// Eight bytes that name one device.
    Rom,
    /// Triplets of a bit, its complement and the chosen direction.
    Search,
    Function,
    Data,
}

struct Decoder<'a> {
    out: &'a mut DecodeResult,
    phase: Phase,
    overdrive: bool,
    first: usize,
    last: usize,
    bits: u32,
    word: u64,
    /// The two answers of the search triplet under way, and whether one found no device.
    triplet: [bool; 2],
    absent: bool,
    /// Data bytes since the function command, for a scratchpad's closing CRC.
    scratchpad: Option<(u8, u8)>,
}

fn rom_error(rom: u64) -> bool {
    rom.to_le_bytes().into_iter().fold(0, crc8_onewire) != 0
}

impl Decoder<'_> {
    fn enter(&mut self, phase: Phase) {
        self.phase = phase;
        self.bits = 0;
        self.word = 0;
        self.absent = false;
    }
    fn flush(&mut self, error: &'static str) {
        if self.bits != 0 {
            self.out.push(Event::new(self.first, self.last, Kind::Partial).error(error));
        }
        self.bits = 0;
        self.word = 0;
    }
    fn bit(&mut self, bit: bool, start: usize, end: usize) {
        if self.phase == Phase::Waiting {
            return;
        }
        if self.bits == 0 {
            self.first = start;
        }
        self.last = end;
        let n = self.bits;
        self.bits += 1;
        if self.phase == Phase::Search {
            if n % 3 < 2 {
                self.triplet[(n % 3) as usize] = bit;
                return;
            }
            self.absent |= self.triplet == [true; 2];
            self.word |= u64::from(bit) << (n / 3);
            if self.bits == 192 {
                let e = self.event(Kind::Id, 64).detail(Detail::Text("found"));
                let error = if self.absent { "no device" } else if rom_error(self.word) { "CRC-8" } else { "" };
                self.out.push(e.error(error));
                self.enter(Phase::Function);
            }
            return;
        }
        self.word |= u64::from(bit) << n;
        if self.phase == Phase::Rom {
            if self.bits == 64 {
                let e = self.event(Kind::Id, 64).error_if(rom_error(self.word), "CRC-8");
                self.out.push(e);
                self.enter(Phase::Function);
            }
        } else if self.bits == 8 {
            self.byte(self.word as u8);
        }
    }
    fn event(&self, kind: Kind, bits: u8) -> Event {
        Event::new(self.first, self.last, kind).value(self.word, bits)
    }
    fn byte(&mut self, byte: u8) {
        match self.phase {
            Phase::RomCommand => {
                let (name, next) = match byte {
                    0xF0 => ("Search ROM", Phase::Search),
                    0xEC => ("Alarm search", Phase::Search),
                    0x33 => ("Read ROM", Phase::Rom),
                    0x55 => ("Match ROM", Phase::Rom),
                    0x69 => ("Overdrive match ROM", Phase::Rom),
                    0xCC => ("Skip ROM", Phase::Function),
                    0x3C => ("Overdrive skip ROM", Phase::Function),
                    0xA5 => ("Resume", Phase::Function),
                    _ => ("", Phase::Data),
                };
                let e = self.event(Kind::Command, 8).text_if(!name.is_empty(), name).error_if(name.is_empty(), "unknown ROM command");
                self.out.push(e);
                // The bits after either overdrive command already run at the higher speed.
                self.overdrive |= matches!(byte, 0x69 | 0x3C);
                self.scratchpad = None;
                self.enter(next);
            }
            Phase::Function => {
                let e = self.event(Kind::Command, 8).text_if(byte == 0xBE, "Read scratchpad").text_if(byte == 0x44, "Convert");
                self.out.push(e);
                self.scratchpad = (byte == 0xBE).then_some((0, 0));
                self.enter(Phase::Data);
            }
            _ => {
                let mut e = self.event(Kind::Data, 8);
                if let Some((count, crc)) = &mut self.scratchpad {
                    if *count == 8 {
                        e.kind = Kind::Crc;
                        e = e.error_if(byte != *crc, "CRC-8");
                    }
                    *count = count.saturating_add(1);
                    *crc = crc8_onewire(*crc, byte);
                }
                self.out.push(e);
                self.enter(Phase::Data);
            }
        }
    }
}

fn decode(bus: &SampledBus, params: &Params, out: &mut DecodeResult) -> Result<(), String> {
    let overdrive = params[SPEED] != 0;
    if bus.dt > if overdrive { 0.8e-6 } else { 5e-6 } {
        return Err(format!("1-Wire needs a sample every {}", if overdrive { "0.8 µs" } else { "5 µs" }));
    }
    let mut d = Decoder {
        out,
        phase: Phase::Waiting,
        overdrive,
        first: 0,
        last: 0,
        bits: 0,
        word: 0,
        triplet: [false; 2],
        absent: false,
        scratchpad: None,
    };
    // Where the master let go of a reset that no device has answered yet.
    let mut released = None::<usize>;
    for p in bus.pulses(DQ).filter(|p| !p.high && p.start > 0) {
        let width = p.len() as f64 * bus.dt;
        let t = if d.overdrive { &OVERDRIVE } else { &STANDARD };
        if width >= t.reset {
            if let Some(at) = released.take() {
                d.out.push(Event::new(at, at, Kind::Presence).error("no presence"));
            }
            d.flush("incomplete byte");
            // A standard reset returns every device to standard speed.
            d.overdrive &= width < STANDARD.reset;
            let legal = if d.overdrive { OVERDRIVE.legal_reset } else { STANDARD.legal_reset };
            let e = Event::new(p.start, p.end.min(bus.len() - 1), Kind::Reset);
            d.enter(Phase::RomCommand);
            if !p.whole {
                d.out.push(e.error("capture ended"));
                return Ok(());
            }
            d.out.push(e.error_if(width < legal, "short reset"));
            released = Some(p.end);
            continue;
        }
        if !p.whole {
            if d.phase != Phase::Waiting {
                d.last = bus.len() - 1;
                d.flush("capture ended");
            }
            return Ok(());
        }
        if let Some(at) = released.take() {
            if (p.start - at) as f64 * bus.dt <= t.answer && width >= t.presence {
                d.out.push(Event::new(p.start, p.end, Kind::Presence));
                continue;
            }
            d.out.push(Event::new(at, at, Kind::Presence).error("no presence"));
        }
        d.bit(width < t.one, p.start, p.end);
    }
    if let Some(at) = released {
        let answer = if d.overdrive { OVERDRIVE.answer } else { STANDARD.answer };
        if (bus.len() - at) as f64 * bus.dt > answer {
            d.out.push(Event::new(at, at, Kind::Presence).error("no presence"));
        }
    }
    d.flush("capture ended");
    Ok(())
}
