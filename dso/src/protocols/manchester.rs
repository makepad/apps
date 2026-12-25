//! Manchester code in both conventions: each bit is an edge in its middle.
use super::*;

const DATA: usize = 0;
const RATE: usize = 0;
const CONVENTION: usize = 1;
const BITS: usize = 2;
const ORDER: usize = 3;
const RATES: &[u32] =
    &[0, 1000, 2000, 4000, 10_000, 50_000, 100_000, 125_000, 250_000, 500_000, 1_000_000, 2_500_000, 10_000_000];
pub const SPEC: Spec = Spec {
    name: "Manchester",
    aliases: &["bi-phase"],
    category: "Serial",
    pins: &[pin("DATA", 0)],
    params: &[
        number("bitrate", 0, RATES, (1, 100_000_000), "bit/s"),
        // A one rises in the middle of its bit in the first, and falls in the second.
        choice("convention", 0, &[(0, "IEEE 802.3"), (1, "Thomas")]),
        number("bits", 8, &[8, 16], (1, 64), "bits"),
        choice("order", 0, &[(0, "MSB first"), (1, "LSB first")]),
    ],
    lanes: &[],
    decode,
};

/// A level held for this many half bits is a pause between frames.
const IDLE: f64 = 4.;

/// Half bits from one edge to the next.
fn halves(from: usize, to: usize, half: f64) -> f64 {
    ((to - from) as f64 / half).round().max(1.)
}

/// Whether an edge is in the middle of a bit. The next level of two half bits tells, since it
/// runs from one middle to the next. A stretch of equal bits fits both and counts as one.
fn in_middle(bus: &SampledBus, mut edge: usize, half: f64) -> bool {
    let mut middle = true;
    while let Some(next) = bus.next_change(DATA, edge + 1) {
        match halves(edge, next, half) {
            1. => middle = !middle,
            2. => return middle,
            _ => break,
        }
        edge = next;
    }
    true
}

fn decode(bus: &SampledBus, params: &Params, out: &mut DecodeResult) -> Result<(), String> {
    const TOO_FAST: &str = "Manchester code needs at least three samples per half bit";
    let half = if params[RATE] != 0 {
        period(bus, params[RATE], 6., TOO_FAST)? / 2.
    } else {
        let Some(half) = bus.bit_width(&[DATA]) else { return Ok(()) };
        if half < 3. {
            return Err(TOO_FAST.into());
        }
        let rate = 0.5 / (half * bus.dt);
        let usual = usual_rate(rate, RATES);
        out.note = format!("measured {} bit/s", usual.unwrap_or(rate.round() as u32));
        usual.map_or(half, |r| 0.5 / (bus.dt * f64::from(r)))
    };
    let around = |edge: usize| {
        let half = half as usize;
        (edge.saturating_sub(half), (edge + half).min(bus.len() - 1))
    };
    let (mut bits, mut word, mut first, mut last) = (0u8, 0u64, 0, 0);
    let flush = |bits: &mut u8, word: &mut u64, first: usize, last: usize, out: &mut DecodeResult| {
        if *bits != 0 {
            out.push(Event::new(first, last, Kind::Partial).value(*word, *bits).error("incomplete word"));
        }
        (*bits, *word) = (0, 0);
    };
    let Some(mut edge) = bus.next_change(DATA, 1) else { return Ok(()) };
    let mut middle = in_middle(bus, edge, half);
    loop {
        if middle {
            let (start, end) = around(edge);
            if bits == 0 {
                first = start;
            }
            last = end;
            let bit = u64::from(bus.high(DATA, edge) == (params[CONVENTION] == 0));
            word = if params[ORDER] != 0 { word | bit << bits } else { word << 1 | bit };
            bits += 1;
            if u32::from(bits) == params[BITS] {
                out.push(Event::new(first, last, Kind::Data).value(word, bits));
                (bits, word) = (0, 0);
            }
        }
        let Some(next) = bus.next_change(DATA, edge + 1) else { break };
        let n = halves(edge, next, half);
        if n == 1. || n == 2. && middle {
            middle ^= n == 1.;
        } else {
            flush(&mut bits, &mut word, first, last, out);
            if n < IDLE {
                out.push(Event::new(edge, next, Kind::Error).error("phase violation"));
            }
            middle = in_middle(bus, next, half);
        }
        edge = next;
    }
    flush(&mut bits, &mut word, first, last, out);
    // Two words can share the edge between their outer half bits.
    out.sort();
    Ok(())
}
