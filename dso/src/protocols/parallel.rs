//! A parallel bus of up to 16 bits, read at a clock's edges or at each change.
use super::*;

const CLK: usize = 0;
const EN: usize = 1;
/// The pin of bit 0. The two pins before it carry the highest bits of a bus that needs them.
const LOW: usize = 2;
const CLOCK: usize = 0;
const ENABLE: usize = 1;
const BITS: usize = 2;
const SETTLE: usize = 3;
const CHANGES: u32 = 0;
const RISING: u32 = 1;
const FALLING: u32 = 2;
const LINE: PinSource = PinSource::Unassigned;
pub const SPEC: Spec = Spec {
    name: "Parallel",
    aliases: &["parallel bus"],
    category: "Parallel & Storage",
    pins: &[
        optional("CLK/B15", PinSource::Logic(8)), optional("EN/B14", LINE),
        pin("B0", 0), optional("B1", PinSource::Logic(1)), optional("B2", PinSource::Logic(2)), optional("B3", PinSource::Logic(3)),
        optional("B4", PinSource::Logic(4)), optional("B5", PinSource::Logic(5)), optional("B6", PinSource::Logic(6)), optional("B7", PinSource::Logic(7)),
        optional("B8", LINE), optional("B9", LINE), optional("B10", LINE), optional("B11", LINE), optional("B12", LINE), optional("B13", LINE),
    ],
    params: &[
        choice("clock", RISING, &[(RISING, "Rising edge"), (FALLING, "Falling edge"), (3, "Either edge"), (CHANGES, "Every change")]),
        choice("enable", 0, &[(0, "No enable"), (1, "Enable high"), (2, "Enable low")]),
        number("bits", 8, &[4, 8, 12, 16], (1, 16), "bits"),
        // Lines never switch at quite the same time. Without a clock, a word must last this long.
        choice("settle", 2, &[(1, "Settle 1 sample"), (2, "Settle 2 samples"), (4, "Settle 4 samples"), (8, "Settle 8 samples"), (16, "Settle 16 samples")]),
    ],
    lanes: &[],
    decode,
};

fn decode(bus: &SampledBus, params: &Params, out: &mut DecodeResult) -> Result<(), String> {
    let (clock, bits) = (params[CLOCK], params[BITS] as usize);
    if bits == 16 && clock != CHANGES {
        return Err("A 16-bit bus takes the clock's pin for its highest bit. Read it at every change".into());
    }
    if bits >= 15 && params[ENABLE] != 0 {
        return Err("A bus of 15 or 16 bits takes the enable's pin for a data bit".into());
    }
    let pin_of = |bit: usize| match bit {
        15 => CLK,
        14 => EN,
        _ => LOW + bit,
    };
    let needed = (0..bits).map(pin_of).chain((clock != CHANGES).then_some(CLK)).chain((params[ENABLE] != 0).then_some(EN));
    if let Some(missing) = needed.into_iter().find(|p| !bus.has(*p)) {
        return Err(format!("Choose an input for {}", SPEC.pins[missing].name));
    }
    let word = |i: usize| {
        let levels = bus.levels[i];
        (levels >> LOW | (levels >> EN & 1) << 14 | (levels >> CLK & 1) << 15) & (u16::MAX >> (16 - bits))
    };
    let enabled = |i: usize| params[ENABLE] == 0 || bus.high(EN, i) == (params[ENABLE] == 1);
    let event = |start: usize, end: usize, word: u16| Event::new(start, end, Kind::Data).value(word.into(), bits as u8);

    // The latest word, shown until the next one replaces it.
    let mut shown = None::<(usize, u16)>;
    if clock != CHANGES {
        let (mut from, mut spacing) = (1, 1);
        while let Some(i) = bus.next_change(CLK, from) {
            from = i + 1;
            if clock == RISING && !bus.high(CLK, i) || clock == FALLING && bus.high(CLK, i) || !enabled(i - 1) {
                continue;
            }
            // A source may change its data on this very edge, so the word is the one before it.
            if let Some((start, value)) = shown.replace((i, word(i - 1))) {
                // A pause of the clock does not stretch the word before it.
                spacing = if spacing == 1 { i - start } else { spacing.min(i - start) };
                out.push(event(start, start + spacing, value));
            }
        }
        if let Some((start, value)) = shown {
            out.push(event(start, (start + spacing).min(bus.len() - 1), value));
        }
        return Ok(());
    }
    let mut start = 0;
    while start < bus.len() {
        let now = enabled(start).then(|| word(start));
        let end = (start + 1..bus.len()).find(|i| enabled(*i).then(|| word(*i)) != now).unwrap_or(bus.len());
        let from = std::mem::replace(&mut start, end);
        match (now, shown) {
            (Some(value), Some((_, old))) if value == old => {}
            (Some(value), _) if end - from >= params[SETTLE] as usize => {
                if let Some((first, old)) = shown.replace((from, value)) {
                    out.push(event(first, from - 1, old));
                }
            }
            (None, Some((first, old))) => {
                out.push(event(first, from - 1, old));
                shown = None;
            }
            _ => {}
        }
    }
    if let Some((first, value)) = shown {
        out.push(event(first, bus.len() - 1, value));
    }
    Ok(())
}
