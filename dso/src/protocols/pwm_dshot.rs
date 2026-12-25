//! Pulse width modulation, and the DShot motor frames built from it.
use super::*;

const SIGNAL: usize = 0;
const MODE: usize = 0;
const INVERT: usize = 1;
const PWM: u32 = 0;
pub const SPEC: Spec = Spec {
    name: "PWM/DShot",
    aliases: &["PWM", "DShot"],
    category: "LED & Motor",
    pins: &[pin("SIG", 0)],
    params: &[
        choice("mode", PWM, &[(PWM, "PWM"), (150, "DShot150"), (300, "DShot300"), (600, "DShot600")]),
        // Bidirectional DShot idles high and inverts its checksum.
        choice("invert", 0, &[(0, "Active high"), (1, "Active low")]),
    ],
    lanes: &[],
    decode,
};

fn decode(bus: &SampledBus, params: &Params, out: &mut DecodeResult) -> Result<(), String> {
    let invert = params[INVERT] != 0;
    if params[MODE] == PWM {
        pwm(bus, invert, out);
        return Ok(());
    }
    let period = period(bus, params[MODE] * 1000, 5., "DShot needs at least five samples per bit")?;
    dshot(bus, period, invert, out);
    Ok(())
}

fn pwm(bus: &SampledBus, invert: bool, out: &mut DecodeResult) {
    let mut active = None::<signal::Pulse>;
    for p in bus.pulses(SIGNAL) {
        if p.high != invert {
            active = Some(p).filter(|p| p.whole);
        } else if let Some(on) = active.take().filter(|_| p.whole) {
            let seconds = |samples: usize| samples as f64 * bus.dt;
            let detail = Detail::Pulse { period_s: seconds(p.end - on.start), high_s: seconds(on.len()) };
            out.push(Event::new(on.start, p.end, Kind::Pulse).detail(detail));
        }
    }
}

fn dshot(bus: &SampledBus, period: f64, invert: bool, out: &mut DecodeResult) {
    let (mut ready, mut bits, mut word, mut wrong) = (false, 0, 0u16, false);
    // Where the frame began, its latest bit began and that bit's pulse ended.
    let (mut first, mut last, mut end) = (0, 0, 0);
    let mut finish = |bits: u32, word: u16, first, last, wrong: bool| {
        if bits == 0 {
            return;
        }
        if bits != 16 {
            out.push(Event::new(first, last, Kind::Partial).error("incomplete frame"));
            return;
        }
        let body = word >> 4;
        let sum = (body ^ body >> 4 ^ body >> 8 ^ if invert { 0xF } else { 0 }) & 0xF;
        let detail = Detail::DShot { throttle: word >> 5, telemetry: word & 0x10 != 0 };
        let error = if sum != word & 0xF { "CRC-4" } else if wrong { "bit timing" } else { "" };
        out.push(Event::new(first, last, Kind::Frame).value(word.into(), 16).detail(detail).error(error));
    };
    for p in bus.pulses(SIGNAL) {
        let length = p.len() as f64 / period;
        if p.high == invert {
            // The low part of a bit is always shorter than one period.
            if length >= 1.5 {
                finish(bits, word, first, end, wrong);
                (ready, bits, word, wrong) = (true, 0, 0, false);
            }
            continue;
        }
        if !ready || !p.whole {
            continue;
        }
        if bits == 0 {
            first = p.start;
        } else {
            wrong |= ((p.start - last) as f64 / period - 1.).abs() > 0.25;
        }
        last = p.start;
        end = p.end;
        // A one lasts three quarters of the period, a zero three eighths.
        word = word << 1 | u16::from(length > 0.5625);
        bits += 1;
    }
    finish(bits, word, first, end, wrong);
}
