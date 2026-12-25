//! SPI in modes 0 to 3, one or both data directions, with or without a select line.
use super::*;

pub const MOSI: usize = 0;
pub const CLK: usize = 1;
pub const CS: usize = 2;
const MISO: usize = 3;
/// Data (high) or command (low) on a display's bus. The decoder has no use for it.
pub const DC: usize = 4;
pub const MODE: usize = 0;
pub const SELECT: usize = 1;
pub const BITS: usize = 2;
const ORDER: usize = 3;
pub const SPEC: Spec = Spec {
    name: "SPI",
    aliases: &[],
    category: "Embedded",
    pins: &[pin("MOSI", 0), pin("CLK", 1), optional("CS", PinSource::Logic(2)), optional("MISO", PinSource::Unassigned), optional("D/C", PinSource::Unassigned)],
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

/// Why a run of clocks ended.
#[derive(Clone, Copy, PartialEq)]
pub enum Cut {
    Released,
    Paused,
    CaptureEnded,
}
impl Cut {
    pub fn text(self) -> &'static str {
        match self {
            Self::Released => "select released",
            Self::Paused => "clock paused",
            Self::CaptureEnded => "capture ended",
        }
    }
}
pub enum Tick {
    /// A sampling clock edge and the levels at it.
    Clock(usize, u16),
    End(usize, Cut),
}

/// The sampling edges of a selected device, and where each run of them ends.
pub fn clocks(bus: &SampledBus, clk: usize, cs: usize, cs_high: bool, rising: bool, mut sink: impl FnMut(Tick)) {
    let selects = bus.has(cs);
    let (clk, cs) = (1u16 << clk, 1u16 << cs);
    let selected = |level: u16| !selects || (level & cs != 0) == cs_high;
    let mut sync = !selects;
    let mut last = None;
    let mut shortest = usize::MAX;
    for (j, p) in bus.levels.windows(2).enumerate() {
        let i = j + 1;
        let (a, b) = (p[0], p[1]);
        if selects && (a ^ b) & cs != 0 {
            if !selected(b) && sync {
                sink(Tick::End(i, Cut::Released));
            }
            sync = selected(b);
            continue;
        }
        if !(sync && selected(b) && (a ^ b) & clk != 0 && (b & clk != 0) == rising) {
            continue;
        }
        if let Some(last) = last.replace(i).filter(|_| !selects) {
            let gap = i - last;
            if gap / PAUSE > shortest {
                sink(Tick::End(last, Cut::Paused));
            } else {
                shortest = shortest.min(gap);
            }
        }
        sink(Tick::Clock(i, b));
    }
    if sync {
        sink(Tick::End(bus.len() - 1, Cut::CaptureEnded));
    }
}

pub enum Item {
    /// One word of each direction, MOSI first, with its first and last clock.
    Word { first: usize, last: usize, words: [u64; 2] },
    /// The clocks stopped. `begun` is where an unfinished word started.
    End { begun: Option<usize>, at: usize, cut: Cut },
}

/// The words of a bus with this protocol's pins and settings.
pub fn words(bus: &SampledBus, params: &Params, mut sink: impl FnMut(Item)) {
    let (width, lsb) = (params[BITS], params[ORDER] != 0);
    let rising = matches!(params[MODE], 0 | 3);
    let (mut bits, mut first, mut words) = (0, 0, [0u64; 2]);
    clocks(bus, CLK, CS, params[SELECT] != 0, rising, |tick| match tick {
        Tick::Clock(i, level) => {
            if bits == 0 {
                first = i;
            }
            for (word, pin) in words.iter_mut().zip([MOSI, MISO]) {
                let bit = u64::from(level >> pin & 1);
                *word = if lsb { *word | bit << bits } else { *word << 1 | bit };
            }
            bits += 1;
            if bits == width {
                sink(Item::Word { first, last: i, words });
                (bits, words) = (0, [0; 2]);
            }
        }
        Tick::End(at, cut) => {
            sink(Item::End { begun: (bits != 0).then_some(first), at, cut });
            (bits, words) = (0, [0; 2]);
        }
    });
}

fn decode(bus: &SampledBus, params: &Params, out: &mut DecodeResult) -> Result<(), String> {
    words(bus, params, |item| match item {
        Item::Word { first, last, words } => {
            for (lane, pin) in [(0, MOSI), (1, MISO)] {
                if bus.has(pin) {
                    out.push(Event::new(first, last, Kind::Data).value(words[usize::from(lane)], params[BITS] as u8).lane(lane));
                }
            }
        }
        Item::End { begun: Some(first), at, cut } => out.push(Event::new(first, at, Kind::Partial).error(cut.text())),
        Item::End { .. } => {}
    });
    Ok(())
}
