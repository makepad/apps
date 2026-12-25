//! USB 1.1 packets at low and full speed, from the two data lines.
use super::*;

const PLUS: usize = 0;
const MINUS: usize = 1;
const SPEED: usize = 0;
const AUTO: u32 = 0;
const LOW: u32 = 1;
const FULL: u32 = 2;
pub const SPEC: Spec = Spec {
    name: "USB",
    aliases: &["USB 1.1", "USB LS", "USB FS"],
    category: "USB & High-Speed",
    pins: &[pin("D+", 0), pin("D-", 1)],
    params: &[choice("speed", AUTO, &[(AUTO, "Speed auto"), (LOW, "Low speed"), (FULL, "Full speed")])],
    lanes: &[],
    decode,
};

const LOW_RATE: u32 = 1_500_000;
const FULL_RATE: u32 = 12_000_000;
/// Both lines low for this long reset the bus. The end of a packet lasts at most half as long.
const RESET: f64 = 2.5e-6;
/// After six ones a zero is stuffed in, so no level lasts longer.
const LONGEST: usize = 7;
/// A hub takes this packet at full speed. The one after it runs at low speed.
const PRE: u64 = 0x3C;

#[derive(Clone, Copy, PartialEq)]
enum Line {
    /// Both low, the single-ended zero that ends a packet.
    Zero,
    J,
    K,
    /// Both high, which no device sends.
    One,
}
#[derive(Clone, Copy)]
struct Run {
    line: Line,
    start: usize,
    end: usize,
    whole: bool,
}

/// The line states. The two lines never switch at quite the same time, so a short state in
/// which they agree belongs half to its neighbours.
fn runs(bus: &SampledBus, full: bool, shortest: f64) -> impl Iterator<Item = Run> + '_ {
    let mut from = 0;
    let mut raw = move || {
        let levels = bus.levels.get(from)? & 3;
        let start = from;
        from += bus.levels[from..].iter().position(|v| v & 3 != levels).unwrap_or(bus.len() - from);
        let line = match (levels >> PLUS & 1 != 0, levels >> MINUS & 1 != 0) {
            (false, false) => Line::Zero,
            (true, true) => Line::One,
            (plus, _) if plus == full => Line::J,
            _ => Line::K,
        };
        Some(Run { line, start, end: from, whole: start > 0 && from < bus.len() })
    };
    let mut held = raw();
    std::iter::from_fn(move || {
        let mut run = held.take()?;
        while let Some(next) = raw() {
            if matches!(next.line, Line::Zero | Line::One) && ((next.end - next.start) as f64) < shortest {
                continue;
            }
            if next.line == run.line {
                (run.end, run.whole) = (next.end, run.whole && next.whole);
                continue;
            }
            run.end = (run.end + next.start).div_ceil(2);
            held = Some(Run { start: run.end, ..next });
            break;
        }
        Some(run)
    })
}

/// The bits of a packet without the stuffed ones, and where each begins.
#[derive(Default)]
struct Packet {
    bits: Vec<(bool, usize)>,
    ones: u8,
    end: usize,
}
impl Packet {
    /// A level that lasts `n` bits: one change of the line, which is a zero, then ones.
    fn push(&mut self, run: Run, n: usize) {
        for k in 0..n {
            let stuffed = self.ones == 6;
            self.ones = if k > 0 { self.ones + 1 } else { 0 };
            if !stuffed {
                self.bits.push((k > 0, run.start + k * (run.end - run.start) / n));
            }
        }
        self.end = run.end;
    }
    fn place(&self, bit: usize) -> usize {
        self.bits.get(bit).map_or(self.end, |b| b.1)
    }
    /// Low bit first, as everything but the checksums' definition has it.
    fn field(&self, from: usize, count: usize, kind: Kind) -> Event {
        let value = (0..count).fold(0, |v, i| v | u64::from(self.bits[from + i].0) << i);
        Event::new(self.place(from), self.place(from + count), kind).value(value, count as u8)
    }
    /// The first bit after the sync pattern, seven zeros and a one. A hub may swallow some zeros.
    fn body(&self) -> Option<usize> {
        self.bits.iter().position(|b| b.0).filter(|zeros| (3..=7).contains(zeros)).map(|zeros| zeros + 1)
    }
    fn is_preamble(&self) -> bool {
        self.body().is_some_and(|b| self.bits.len() == b + 8 && self.field(b, 8, Kind::Command).value == Some(PRE))
    }
    /// The fields of a packet, or of the whole bytes of one that broke off.
    fn decode(&self, broken: bool, out: &mut DecodeResult) {
        let Some(start) = self.body() else {
            return out.push(Event::new(self.place(0), self.end, Kind::Error).error("no sync pattern"));
        };
        out.push(Event::new(self.place(0), self.place(start), Kind::Sync).value(0x80, 8));
        let length = self.bits.len() - start;
        if length < 8 {
            if !broken {
                out.push(Event::new(self.place(start), self.end, Kind::Partial).error("no packet identifier"));
            }
            return;
        }
        let pid = self.field(start, 8, Kind::Command);
        let byte = pid.value.unwrap_or(0);
        if byte >> 4 != !byte & 0xF {
            return out.push(pid.error("packet identifier"));
        }
        let name = match byte & 0xF {
            0x1 => "OUT",
            0x9 => "IN",
            0x5 => "SOF",
            0xD => "SETUP",
            0x3 => "DATA0",
            0xB => "DATA1",
            0x2 => "ACK",
            0xA => "NAK",
            0xE => "STALL",
            0xC => "PRE",
            _ => "reserved",
        };
        let kind = if byte & 3 == 2 { Kind::Acknowledge } else { Kind::Command };
        out.push(Event { kind, ..pid }.detail(Detail::Text(name)));
        let (at, left) = (start + 8, length - 8);
        let wrong_length = Event::new(self.place(at), self.end, Kind::Partial).error("packet length");
        match byte & 3 {
            1 if left == 16 => {
                if name == "SOF" {
                    out.push(self.field(at, 11, Kind::Frame).detail(Detail::Text("frame number")));
                } else {
                    out.push(self.field(at, 7, Kind::Id).detail(Detail::Text("address")));
                    out.push(self.field(at + 7, 4, Kind::Control).detail(Detail::Text("endpoint")));
                }
                let wanted = crc5(self.field(at, 11, Kind::Id).value.unwrap_or(0));
                let crc = self.field(at + 11, 5, Kind::Crc);
                out.push(crc.error_if(crc.value != Some(wanted), "CRC-5"));
            }
            3 => {
                let whole = !broken && left >= 16 && left % 8 == 0;
                let bytes = if whole { left / 8 - 2 } else { left / 8 };
                let mut wanted = 0xFFFF;
                for n in 0..bytes {
                    let e = self.field(at + 8 * n, 8, Kind::Data);
                    wanted = crc16_reflected(wanted, e.value.unwrap_or(0) as u8);
                    out.push(e);
                }
                if whole {
                    let crc = self.field(at + 8 * bytes, 16, Kind::Crc);
                    out.push(crc.error_if(crc.value != Some(u64::from(!wanted)), "CRC-16"));
                } else if !broken {
                    out.push(Event::new(self.place(at + 8 * bytes).min(self.end - 1), self.end, Kind::Partial).error("packet length"));
                }
            }
            1 if !broken => out.push(wrong_length),
            _ if left != 0 && !broken => out.push(wrong_length),
            _ => {}
        }
    }
}

/// CRC-5 with polynomial 0x05 over 11 bits, both low bit first as they are sent.
fn crc5(bits: u64) -> u64 {
    (0..11).fold(0x1F, |c, i| c >> 1 ^ if (c ^ bits >> i) & 1 != 0 { 0x14 } else { 0 }) ^ 0x1F
}

enum State {
    /// Between packets, or lost until the bus rests again.
    Lost,
    Idle,
    Packet(Packet),
}

fn decode(bus: &SampledBus, params: &Params, out: &mut DecodeResult) -> Result<(), String> {
    let full = match params[SPEED] {
        AUTO => {
            let Some(unit) = bus.bit_width(&[PLUS, MINUS]) else { return Ok(()) };
            let full = 1. / (unit * bus.dt) > 4.5e6;
            out.note = if full { "full speed" } else { "low speed" }.into();
            full
        }
        speed => speed == FULL,
    };
    let unit = period(bus, if full { FULL_RATE } else { LOW_RATE }, 3., "USB needs at least 36 MS/s, or 4.5 MS/s at low speed")?;
    let last = bus.len() - 1;
    let clamp = |e: usize| e.min(last);
    // Eight for a low-speed packet behind a hub, which keeps the levels of full speed.
    let mut slower = 1.;
    let mut state = State::Lost;
    for run in runs(bus, full, unit * 0.6) {
        let n = (((run.end - run.start) as f64 / (unit * slower)).round() as usize).max(1);
        state = match (state, run.line) {
            (before, Line::Zero) => {
                let time = (run.end - run.start) as f64 * bus.dt;
                let ends = Event::new(run.start, clamp(run.end), Kind::Stop);
                match before {
                    State::Packet(p) => {
                        p.decode(false, out);
                        out.push(ends.detail(Detail::Text("EOP")));
                    }
                    // Low speed marks each frame this way, to keep devices from going to sleep.
                    State::Idle if time < RESET && !full => out.push(ends.detail(Detail::Text("keep-alive"))),
                    _ => {}
                }
                if time >= RESET {
                    out.push(Event { kind: Kind::Reset, ..ends }.detail(Detail::Duration(time)));
                }
                slower = 1.;
                State::Idle
            }
            (before, Line::One) => {
                if let State::Packet(p) = before {
                    p.decode(true, out);
                }
                out.push(Event::new(run.start, clamp(run.end), Kind::Error).error("both lines high"));
                State::Lost
            }
            (State::Packet(mut p), _) if n > LONGEST && run.whole => {
                // The bits before the missing zero still count.
                let end = run.start + (LONGEST as f64 * unit * slower) as usize;
                p.push(Run { end, ..run }, LONGEST);
                p.decode(true, out);
                out.push(Event::new(run.start, clamp(run.end), Kind::Error).error("bit stuffing"));
                if run.line == Line::J { State::Idle } else { State::Lost }
            }
            (State::Packet(mut p), _) => {
                p.push(run, n.min(LONGEST));
                if full && slower == 1. && p.is_preamble() {
                    p.decode(false, out);
                    slower = 8.;
                    State::Idle
                } else {
                    State::Packet(p)
                }
            }
            (State::Lost, Line::J) if n > LONGEST => State::Idle,
            (State::Lost, _) => State::Lost,
            (State::Idle, Line::J) => State::Idle,
            (State::Idle, _) if n > LONGEST => {
                out.push(Event::new(run.start, clamp(run.end), Kind::State).detail(Detail::Text("resume")));
                State::Lost
            }
            (State::Idle, _) => {
                let mut p = Packet::default();
                p.push(run, n);
                State::Packet(p)
            }
        };
    }
    if let State::Packet(mut p) = state {
        p.end = clamp(p.end);
        p.decode(true, out);
        out.push(Event::new(p.place(0), last, Kind::Partial).error("capture ended"));
        // It is reported from the packet's start, before the fields that were whole.
        out.sort();
    }
    Ok(())
}
