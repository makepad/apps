//! I²S and the left and right-justified formats of the same three wires.
use super::*;

const BCLK: usize = 0;
const WS: usize = 1;
const SD: usize = 2;
const FORMAT: usize = 0;
const BITS: usize = 1;
const LEFT: usize = 2;
const PHILIPS: u32 = 0;
const RIGHT_JUSTIFIED: u32 = 2;
pub const SPEC: Spec = Spec {
    name: "I2S",
    aliases: &["I²S", "PCM"],
    category: "Audio",
    pins: &[pin("BCLK", 0), pin("WS", 1), pin("SD", 2)],
    params: &[
        choice("format", PHILIPS, &[(PHILIPS, "Philips"), (1, "Left-justified"), (RIGHT_JUSTIFIED, "Right-justified")]),
        choice("bits", 16, &[(16, "16 bits"), (24, "24 bits"), (32, "32 bits")]),
        // Philips sends the left word while WS is low, the justified formats while it is high.
        choice("left", 0, &[(0, "Left auto"), (1, "Left on WS low"), (2, "Left on WS high")]),
    ],
    lanes: &["Left", "Right"],
    decode,
};

/// The bits clocked in since a word select edge.
struct Slot {
    lane: u8,
    word: u64,
    bits: usize,
    /// Where the latest bits were clocked, by bit number modulo the length.
    places: [usize; 64],
}
impl Slot {
    fn store(&mut self, bit: bool, at: usize) {
        self.word = self.word << 1 | u64::from(bit);
        self.places[self.bits % 64] = at;
        self.bits += 1;
    }
    /// The latest `width` bits as one signed sample.
    fn sample(&self, width: usize) -> Event {
        let (first, last) = (self.places[(self.bits - width) % 64], self.places[(self.bits - 1) % 64]);
        Event::new(first, last, Kind::Sample).value(self.word & ((1 << width) - 1), width as u8).lane(self.lane)
    }
}

fn decode(bus: &SampledBus, params: &Params, out: &mut DecodeResult) -> Result<(), String> {
    let width = params[BITS] as usize;
    let (philips, right) = (params[FORMAT] == PHILIPS, params[FORMAT] == RIGHT_JUSTIFIED);
    let left_high = match params[LEFT] {
        0 => !philips,
        n => n == 2,
    };
    let mut slot = None::<Slot>;
    let mut select = None;
    let (clk, ws, sd) = (1u16 << BCLK, 1u16 << WS, 1u16 << SD);
    for (j, p) in bus.levels.windows(2).enumerate() {
        if p[0] & clk != 0 || p[1] & clk == 0 {
            continue;
        }
        let i = j + 1;
        let (high, bit) = (p[1] & ws != 0, p[1] & sd != 0);
        let changed = select.replace(high).is_some_and(|was| was != high);
        let next = changed.then(|| Slot { lane: u8::from(high != left_high), word: 0, bits: 0, places: [i; 64] });
        // In Philips format the clock that shows the new select still carries the old word's last bit.
        let (mut ended, mut current) = if changed { (slot.take(), next) } else { (None, slot.take()) };
        let owner = if philips && changed { &mut ended } else { &mut current };
        // A longer slot pads the word. Formats aligned to its start ignore what follows.
        if let Some(s) = owner.as_mut().filter(|s| right || s.bits < width) {
            s.store(bit, i);
            if !right && s.bits == width {
                out.push(s.sample(width));
            }
        }
        if let Some(s) = ended {
            if s.bits < width {
                out.push(Event::new(s.places[0], i, Kind::Partial).lane(s.lane).error("short word"));
            } else if right {
                out.push(s.sample(width));
            }
        }
        slot = current;
    }
    Ok(())
}
