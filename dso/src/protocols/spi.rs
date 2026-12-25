//! SPI in modes 0 to 3, one or both data directions, with or without a select line.
use super::*;

const MOSI: usize = 0;
const CLK: usize = 1;
const CS: usize = 2;
const MISO: usize = 3;
const MODE: usize = 0;
const SELECT: usize = 1;
const BITS: usize = 2;
const ORDER: usize = 3;
pub const SPEC: Spec = Spec {
    name: "SPI",
    aliases: &[],
    category: "Embedded",
    pins: &[pin("MOSI", 0), pin("CLK", 1), optional("CS", PinSource::Logic(2)), optional("MISO", PinSource::Unassigned)],
    params: &[
        choice("mode", 0, &[(0, "Mode 0"), (1, "Mode 1"), (2, "Mode 2"), (3, "Mode 3")]),
        choice("cs_high", 0, &[(0, "CS low"), (1, "CS high")]),
        number("bits", 8, &[4, 8, 12, 16, 24, 32], (4, 32), "bits"),
        choice("order", 0, &[(0, "MSB first"), (1, "LSB first")]),
    ],
    lanes: &["MOSI", "MISO"],
    decode,
};

/// Without a select line, a clock this many periods late starts a new word.
const PAUSE: usize = 16;

fn decode(bus: &SampledBus, params: &Params, out: &mut DecodeResult) -> Result<(), String> {
    let (width, lsb) = (params[BITS] as u8, params[ORDER] != 0);
    let rising = matches!(params[MODE], 0 | 3);
    let (clk, cs) = (1u16 << CLK, 1u16 << CS);
    let selects = bus.has(CS);
    let selected = |level: u16| !selects || (level & cs != 0) == (params[SELECT] != 0);
    let mut sync = !selects;
    let (mut bits, mut first, mut last, mut words) = (0, 0, 0, [0u64; 2]);
    let mut shortest = usize::MAX;
    for (j, p) in bus.levels.windows(2).enumerate() {
        let i = j + 1;
        let (a, b) = (p[0], p[1]);
        if selects && (a ^ b) & cs != 0 {
            if !selected(b) && sync && bits != 0 {
                out.push(Event::new(first, i, Kind::Partial).error("select released"));
            }
            sync = selected(b);
            bits = 0;
            words = [0; 2];
            continue;
        }
        if !(sync && selected(b) && (a ^ b) & clk != 0 && (b & clk != 0) == rising) {
            continue;
        }
        if bits != 0 {
            let gap = i - last;
            if !selects && gap / PAUSE > shortest {
                out.push(Event::new(first, last, Kind::Partial).error("clock paused"));
                bits = 0;
                words = [0; 2];
            } else {
                shortest = shortest.min(gap);
            }
        }
        last = i;
        if bits == 0 {
            first = i;
        }
        for (word, pin) in words.iter_mut().zip([MOSI, MISO]) {
            let bit = u64::from(b >> pin & 1);
            *word = if lsb { *word | bit << bits } else { *word << 1 | bit };
        }
        bits += 1;
        if bits == width {
            for (lane, pin) in [(0, MOSI), (1, MISO)] {
                if bus.has(pin) {
                    out.push(Event::new(first, i, Kind::Data).value(words[usize::from(lane)], width).lane(lane));
                }
            }
            bits = 0;
            words = [0; 2];
        }
    }
    if bits != 0 {
        out.push(Event::new(first, bus.len() - 1, Kind::Partial).error("capture ended"));
    }
    Ok(())
}
