//! LIN frames: break, sync, protected identifier, data and checksum.
use super::*;

const LIN: usize = 0;
const BAUD: usize = 0;
const CHECKSUM: usize = 1;
const RATES: &[u32] = &[0, 2400, 4800, 9600, 10_400, 19_200, 20_000];
pub const SPEC: Spec = Spec {
    name: "LIN",
    aliases: &[],
    category: "Automotive",
    pins: &[pin("LIN", 0)],
    params: &[
        number("baud", 0, RATES, (1, 115_200), "baud"),
        choice("checksum", 0, &[(0, "Any checksum"), (1, "Classic"), (2, "Enhanced")]),
    ],
    lanes: &[],
    decode,
};

/// Eight data bytes and the checksum.
const MOST_BYTES: usize = 9;

/// The shortest low that is a break. A byte holds at most nine low bits and a master sends 13.
const BREAK_BITS: f64 = 9.8;

struct Byte {
    start: usize,
    end: usize,
    value: u8,
    framed: bool,
}

enum Next {
    Byte(Byte),
    /// Another break, or nothing more on the line.
    Done,
    CaptureEnded(usize),
}

fn next_byte(bus: &SampledBus, from: usize, unit: f64) -> Next {
    let Some(start) = bus.next_edge(LIN, from, false) else { return Next::Done };
    let at = |bit: f64| start + (bit * unit).round() as usize;
    let rise = bus.next_change(LIN, start + 1).unwrap_or(bus.len());
    if (rise - start) as f64 > BREAK_BITS * unit {
        return Next::Done;
    }
    if at(9.5) >= bus.len() {
        return Next::CaptureEnded(start);
    }
    let value = (0..8).fold(0, |v, bit| v | u8::from(bus.high(LIN, at(f64::from(bit) + 1.5))) << bit);
    Next::Byte(Byte { start, end: at(9.5), value, framed: bus.high(LIN, at(9.5)) })
}

pub fn protected_id(id: u8) -> u8 {
    let bit = |n: u8| id >> n & 1;
    let p0 = bit(0) ^ bit(1) ^ bit(2) ^ bit(4);
    let p1 = 1 ^ bit(1) ^ bit(3) ^ bit(4) ^ bit(5);
    id & 0x3F | p0 << 6 | p1 << 7
}

/// The inverted sum with end-around carry.
pub fn checksum(bytes: impl IntoIterator<Item = u8>) -> u8 {
    !bytes.into_iter().fold(0u8, |sum, b| {
        let (sum, carry) = sum.overflowing_add(b);
        sum + u8::from(carry)
    })
}

/// The sync byte: nine alternating bits. Returns the measured bit time and where it ends.
fn sync(bus: &SampledBus, from: usize) -> Option<(usize, f64, usize)> {
    let start = bus.next_edge(LIN, from, false)?;
    let mut edges = [start; 10];
    for i in 1..edges.len() {
        edges[i] = bus.next_change(LIN, edges[i - 1] + 1)?;
    }
    let unit = (edges[8] - start) as f64 / 8.;
    let even = edges.windows(2).all(|e| ((e[1] - e[0]) as f64 / unit - 1.).abs() < 0.4);
    even.then_some((start, unit, edges[9]))
}

fn decode(bus: &SampledBus, params: &Params, out: &mut DecodeResult) -> Result<(), String> {
    const TOO_FAST: &str = "LIN needs at least four samples per bit";
    let set = if params[BAUD] != 0 { Some(period(bus, params[BAUD], 4., TOO_FAST)?) } else { None };
    let Some(expected) = set.or_else(|| bus.bit_width(&[LIN])) else { return Ok(()) };
    if expected < 4. {
        return Err(TOO_FAST.into());
    }
    let mut at = 0;
    while let Some(start) = bus.next_edge(LIN, at, false) {
        let Some(end) = bus.next_change(LIN, start + 1) else { break };
        at = end;
        if ((end - start) as f64) < BREAK_BITS * expected {
            continue;
        }
        let pulse = Event::new(start, end, Kind::Break);
        let Some((s, unit, sync_end)) = sync(bus, end) else {
            out.push(pulse);
            let e = Event::new(end, bus.next_edge(LIN, end, false).unwrap_or(bus.len() - 1), Kind::Sync);
            out.push(e.error("no sync byte"));
            continue;
        };
        out.push(pulse.error_if(((end - start) as f64) < 12.5 * unit, "short break"));
        let e = Event::new(s, sync_end, Kind::Sync).value(0x55, 8);
        out.push(e.error_if(set.is_some_and(|b| (unit / b - 1.).abs() > 0.15), "baud rate"));
        if set.is_none() && out.note.is_empty() {
            let rate = 1. / (unit * bus.dt);
            out.note = format!("measured {} baud", usual_rate(rate, RATES).unwrap_or(rate.round() as u32));
        }
        at = frame(bus, sync_end, unit, params[CHECKSUM], out);
    }
    Ok(())
}

/// The identifier and response after a sync byte. Returns where the next break can begin.
fn frame(bus: &SampledBus, from: usize, unit: f64, model: u32, out: &mut DecodeResult) -> usize {
    let mut at = from;
    let pid = match next_byte(bus, at, unit) {
        Next::Byte(b) => b,
        Next::Done => {
            out.push(Event::new(at, at, Kind::Partial).error("no identifier"));
            return at;
        }
        Next::CaptureEnded(start) => {
            out.push(Event::new(start, bus.len() - 1, Kind::Partial).error("capture ended"));
            return bus.len();
        }
    };
    let id = pid.value & 0x3F;
    let e = Event::new(pid.start, pid.end, Kind::Id).value(id.into(), 6).detail(Detail::ProtectedId(pid.value));
    out.push(e.error(match (pid.framed, protected_id(id) == pid.value) {
        (false, _) => "framing",
        (_, false) => "identifier parity",
        _ => "",
    }));
    at = pid.end;
    let mut bytes = Vec::with_capacity(MOST_BYTES);
    let mut cut = None;
    while bytes.len() < MOST_BYTES {
        match next_byte(bus, at, unit) {
            Next::Byte(b) => {
                at = b.end;
                bytes.push(b);
            }
            Next::Done => break,
            Next::CaptureEnded(start) => {
                cut = Some(start);
                break;
            }
        }
    }
    let check = if cut.is_none() && bytes.len() > 1 { bytes.pop() } else { None };
    for b in &bytes {
        out.push(Event::new(b.start, b.end, Kind::Data).value(b.value.into(), 8).error_if(!b.framed, "framing"));
    }
    if let Some(start) = cut {
        out.push(Event::new(start, bus.len() - 1, Kind::Partial).error("capture ended"));
        return bus.len();
    }
    let Some(check) = check else {
        let error = if bytes.is_empty() { "no response" } else { "no checksum" };
        out.push(Event::new(at, at, Kind::Partial).error(error));
        return at;
    };
    let data = || bytes.iter().map(|b| b.value);
    let classic = check.value == checksum(data());
    let enhanced = check.value == checksum([pid.value].into_iter().chain(data()));
    // Diagnostic frames always carry the classic sum.
    let model = if id >= 0x3C { 1 } else { model };
    let e = Event::new(check.start, check.end, Kind::Checksum).value(check.value.into(), 8);
    out.push(match model {
        1 => e.detail(Detail::Text("classic")).error_if(!classic, "checksum"),
        2 => e.detail(Detail::Text("enhanced")).error_if(!enhanced, "checksum"),
        _ => e.text_if(classic, "classic").text_if(enhanced, "enhanced").error_if(!classic && !enhanced, "checksum"),
    });
    at
}
