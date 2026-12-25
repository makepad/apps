//! UART on one or two lines, at a set or a measured baud rate.
use super::*;

const TX: usize = 0;
const RX: usize = 1;
const BAUD: usize = 0;
const BITS: usize = 1;
const PARITY: usize = 2;
const STOPS: usize = 3;
const IDLE: usize = 4;
const ORDER: usize = 5;
pub const PARITY_PARAM: ParamSpec = choice("parity", 0, &[(0, "No parity"), (1, "Even parity"), (2, "Odd parity")]);
/// In half bits.
pub const STOP_PARAM: ParamSpec = choice("stop_halves", 2, &[(2, "1 stop"), (3, "1.5 stop"), (4, "2 stop")]);
pub const IDLE_PARAM: ParamSpec = choice("idle_low", 0, &[(0, "Idle high"), (1, "Idle low")]);
pub const RATES: &[u32] =
    &[0, 1200, 2400, 4800, 9600, 19200, 31250, 38400, 57600, 115_200, 230_400, 250_000, 460_800, 500_000, 921_600, 1_000_000, 2_000_000, 3_000_000];
pub const SPEC: Spec = Spec {
    name: "UART",
    aliases: &["RS-232", "RS-485", "serial"],
    category: "Serial",
    pins: &[pin("TX", 0), optional("RX", PinSource::Unassigned)],
    params: &[
        number("baud", 115_200, RATES, (1, u32::MAX), "baud"),
        choice("bits", 8, &[(5, "5 bits"), (6, "6 bits"), (7, "7 bits"), (8, "8 bits"), (9, "9 bits")]),
        PARITY_PARAM,
        STOP_PARAM,
        IDLE_PARAM,
        choice("order", 0, &[(0, "LSB first"), (1, "MSB first")]),
    ],
    lanes: &["TX", "RX"],
    decode,
};

const TOO_FAST: &str = "UART needs at least three samples per bit";

fn decode(bus: &SampledBus, params: &Params, out: &mut DecodeResult) -> Result<(), String> {
    let lines = lines(bus);
    let Some(period) = bit_period(bus, &lines, params, out)? else { return Ok(()) };
    let lanes = lines.iter().map(|&pin| {
        let mut lane = DecodeResult::default();
        characters(bus, pin, *params, period).for_each(|e| lane.push(e));
        lane
    });
    out.merge(lanes.collect::<Vec<_>>());
    Ok(())
}

/// The pins in use of a bus that is wired like a UART.
pub fn lines(bus: &SampledBus) -> Vec<usize> {
    [TX, RX].into_iter().filter(|p| bus.has(*p)).collect()
}

/// Samples per bit at the set baud rate, or at the measured one. None without traffic.
pub fn bit_period(bus: &SampledBus, lines: &[usize], params: &Params, out: &mut DecodeResult) -> Result<Option<f64>, String> {
    if params[BAUD] != 0 {
        return period(bus, params[BAUD], 3., TOO_FAST).map(Some);
    }
    let Some(unit) = bus.bit_width(lines) else { return Ok(None) };
    let period = measured_period(bus, lines, params, unit).ok_or(TOO_FAST)?;
    let rate = 1. / (period * bus.dt);
    let usual = usual_rate(rate, RATES);
    out.note = format!("measured {} baud", usual.unwrap_or(rate.round() as u32));
    Ok(Some(usual.map_or(period, |r| 1. / (bus.dt * f64::from(r)))))
}

/// The shortest pulse can span more than one bit. Of the bit times that explain it, takes the
/// longest that frames the first characters best.
fn measured_period(bus: &SampledBus, lines: &[usize], params: &Params, unit: f64) -> Option<f64> {
    const TRIAL: usize = 256;
    let mut best = None::<(f64, f64)>;
    for period in [1., 2., 3.].map(|n| unit / n).into_iter().filter(|p| *p >= 3.) {
        let trial: Vec<_> = lines.iter().flat_map(|&pin| characters(bus, pin, *params, period).take(TRIAL)).collect();
        let wrong = trial.iter().filter(|e| !e.error.is_empty()).count() as f64 / trial.len().max(1) as f64;
        if best.is_none_or(|(w, _)| wrong < w) {
            best = Some((wrong, period));
        }
    }
    best.map(|(_, period)| period)
}

/// The characters on one line. TX is pin 0 and lane 0, RX pin 1 and lane 1.
pub fn characters(bus: &SampledBus, pin: usize, params: Params, period: f64) -> impl Iterator<Item = Event> + '_ {
    let bits = params[BITS] as u8;
    let (parity, invert) = (params[PARITY], params[IDLE] != 0);
    let high = move |i: usize| bus.high(pin, i) != invert;
    let parity_at = f64::from(bits) + 1.5;
    let stop_at = parity_at + f64::from(u8::from(parity != 0));
    // The middle of the first stop bit, and of what follows it.
    let last_stop = stop_at + match params[STOPS] { 3 => 0.75, 4 => 1., _ => 0. };
    let mut from = Some(1);
    std::iter::from_fn(move || loop {
        let i = bus.next_edge(pin, from?, invert)?;
        let at = |bit: f64| i.saturating_add((bit * period).round() as usize);
        if at(0.5) >= bus.len() || !high(at(0.5)) && at(last_stop) >= bus.len() {
            from = None;
            return Some(Event::new(i, bus.len() - 1, Kind::Partial).error("capture ended").lane(pin as u8));
        }
        if high(at(0.5)) {
            from = Some(i + 1);
            continue;
        }
        let mut word = 0u64;
        for bit in 0..bits {
            let place = if params[ORDER] != 0 { bits - 1 - bit } else { bit };
            word |= u64::from(high(at(f64::from(bit) + 1.5))) << place;
        }
        let parity_bit = parity != 0 && high(at(parity_at));
        let parity_error = parity != 0 && parity_bit != ((word.count_ones() % 2 == 1) != (parity == 2));
        let stop_error = !high(at(stop_at)) || !high(at(last_stop));
        let held_low = word == 0 && !parity_bit && !high(at(stop_at));
        let e = if held_low {
            let end = bus.next_edge(pin, i + 1, !invert).unwrap_or(bus.len() - 1);
            Event::new(i, end, Kind::Break).error("break")
        } else {
            let e = Event::new(i, at(last_stop), Kind::Data).value(word, bits).error(match (parity_error, stop_error) {
                (true, true) => "parity + framing",
                (true, false) => "parity",
                (false, true) => "framing",
                _ => "",
            });
            if (0x20..0x7F).contains(&word) { e.detail(Detail::Ascii(word as u8)) } else { e }
        };
        from = Some(e.end + 1);
        return Some(e.lane(pin as u8));
    })
}
