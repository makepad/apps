//! I²C with 7 and 10-bit addresses, and the optional SMBus packet error code.
use super::*;

const SDA: usize = 0;
const SCL: usize = 1;
const PEC: usize = 0;
pub const SPEC: Spec = Spec {
    name: "I2C",
    aliases: &["I²C", "SMBus"],
    category: "Embedded",
    pins: &[pin("SDA", 0), pin("SCL", 1)],
    params: &[choice("pec", 0, &[(0, "No PEC"), (1, "SMBus PEC")])],
    lanes: &[],
    decode,
};

/// What the next byte of a transaction is.
#[derive(Clone, Copy, PartialEq)]
enum Expect {
    Address,
    /// The low byte of a 10-bit address, after a prefix that began at `start`.
    AddressLow { high: u64, start: usize },
    Data,
}

struct Decoder<'a> {
    out: &'a mut DecodeResult,
    pec: bool,
    crc: u8,
    /// The last data byte and the code before it, held until it is known not to be the code itself.
    held: Option<(Event, u8)>,
}
impl Decoder<'_> {
    fn release(&mut self, stop: bool) {
        let Some((mut e, crc)) = self.held.take() else { return };
        if stop {
            e.kind = Kind::Crc;
            e = e.error_if(e.value != Some(crc.into()), "PEC");
        }
        self.out.push(e);
    }
    fn push(&mut self, e: Event) {
        self.release(false);
        self.out.push(e);
    }
    fn byte(&mut self, e: Event, byte: u8) {
        let before = self.crc;
        self.crc = crc8_smbus(self.crc, byte);
        if self.pec && e.kind == Kind::Data {
            self.release(false);
            self.held = Some((e, before));
        } else {
            self.push(e);
        }
    }
}

fn decode(bus: &SampledBus, params: &Params, out: &mut DecodeResult) -> Result<(), String> {
    let mut d = Decoder { out, pec: params[PEC] != 0, crc: 0, held: None };
    let (sda, scl) = (1u16 << SDA, 1u16 << SCL);
    let (mut active, mut expect, mut reading, mut ten) = (false, Expect::Address, false, None);
    let (mut first, mut bits, mut byte) = (0, 0, 0u8);
    for (j, p) in bus.levels.windows(2).enumerate() {
        let i = j + 1;
        let (a, b) = (p[0], p[1]);
        let data = b & sda != 0;
        if a & scl != 0 && b & scl != 0 && (a ^ b) & sda != 0 {
            if active && bits > 1 {
                d.push(Event::new(first, i, Kind::Partial).error("incomplete byte"));
            }
            if let (true, Expect::AddressLow { high, start }) = (active, expect) {
                d.push(Event::new(start, i, Kind::AddressWrite).value(0xF0 | high >> 7, 8).error("incomplete address"));
            }
            if !data {
                d.push(Event::new(i, i, if active { Kind::Restart } else { Kind::Start }));
                if !active {
                    d.crc = 0;
                    ten = None;
                }
                active = true;
                expect = Expect::Address;
                reading = false;
            } else if active {
                d.release(true);
                d.out.push(Event::new(i, i, Kind::Stop));
                active = false;
            }
            bits = 0;
            byte = 0;
        } else if active && a & scl == 0 && b & scl != 0 {
            if bits == 0 {
                first = i;
            }
            if bits < 8 {
                byte = byte << 1 | u8::from(data);
                bits += 1;
                continue;
            }
            let ack = !data;
            let mut next = Expect::Data;
            let e = match expect {
                Expect::Address => {
                    reading = byte & 1 != 0;
                    let kind = if reading { Kind::AddressRead } else { Kind::AddressWrite };
                    let e = Event::new(first, i, kind).value(byte.into(), 8);
                    let high = u64::from(byte >> 1 & 3) << 8;
                    if byte & 0xF8 != 0xF0 {
                        Some(e)
                    } else if reading {
                        // The read repeats only the prefix. Its low byte came with the write before it.
                        Some(match ten.filter(|full| full & 0x300 == high) {
                            Some(full) => e.value(full, 10),
                            None => e.detail(Detail::Text("10-bit prefix")),
                        })
                    } else if ack {
                        next = Expect::AddressLow { high, start: first };
                        None
                    } else {
                        Some(e.detail(Detail::Text("10-bit prefix")))
                    }
                }
                Expect::AddressLow { high, start } => {
                    let full = high | u64::from(byte);
                    ten = Some(full);
                    Some(Event::new(start, i, Kind::AddressWrite).value(full, 10))
                }
                Expect::Data => Some(Event::new(first, i, Kind::Data).value(byte.into(), 8)),
            };
            match e {
                // A reader ends its transfer by not acknowledging the last byte.
                Some(e) => d.byte(e.ack(ack).error_if(!ack && !(reading && e.kind == Kind::Data), "not acknowledged"), byte),
                None => d.crc = crc8_smbus(d.crc, byte),
            }
            expect = next;
            bits = 0;
            byte = 0;
        }
    }
    d.release(false);
    if active && bits != 0 {
        d.push(Event::new(first, bus.len() - 1, Kind::Partial).error("capture ended"));
    }
    Ok(())
}
