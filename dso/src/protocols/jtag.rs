//! JTAG: follows the IEEE 1149.1 state machine and collects what each scan shifts.
use super::*;

const TCK: usize = 0;
const TMS: usize = 1;
const TDI: usize = 2;
const TDO: usize = 3;
const FROM: usize = 0;
const STATES: usize = 1;
pub const SPEC: Spec = Spec {
    name: "JTAG",
    aliases: &["IEEE 1149.1"],
    category: "Debug",
    pins: &[pin("TCK", 0), pin("TMS", 1), pin("TDI", 2), optional("TDO", PinSource::Logic(3))],
    params: &[
        // Nothing in a record that begins between scans tells their kind before the next reset.
        choice("from", 0, &[(0, "Starts idle"), (1, "Wait for reset")]),
        choice("states", 0, &[(0, "Scans only"), (1, "Scans + states")]),
    ],
    lanes: &["TDI", "TDO", "State"],
    decode,
};

const RESET: usize = 0;
const IDLE: usize = 1;
const SHIFT_DR: usize = 4;
const UPDATE_DR: usize = 8;
const SHIFT_IR: usize = 11;
const UPDATE_IR: usize = 15;
/// Each state's name, and the states that a clock with TMS low and high leads to.
const TAP: [(&str, [usize; 2]); 16] = [
    ("Test-Logic-Reset", [1, 0]),
    ("Run-Test/Idle", [1, 2]),
    ("Select-DR-Scan", [3, 9]),
    ("Capture-DR", [4, 5]),
    ("Shift-DR", [4, 5]),
    ("Exit1-DR", [6, 8]),
    ("Pause-DR", [6, 7]),
    ("Exit2-DR", [4, 8]),
    ("Update-DR", [1, 2]),
    ("Select-IR-Scan", [10, 0]),
    ("Capture-IR", [11, 12]),
    ("Shift-IR", [11, 12]),
    ("Exit1-IR", [13, 15]),
    ("Pause-IR", [13, 14]),
    ("Exit2-IR", [11, 15]),
    ("Update-IR", [1, 2]),
];

/// What a scan has shifted, up to 64 bits at a time. A pause does not end it.
#[derive(Default)]
struct Scan {
    bits: u8,
    words: [u64; 2],
    first: usize,
    last: usize,
    continued: bool,
}
impl Scan {
    fn shift(&mut self, levels: u16, at: usize) {
        if self.bits == 0 {
            self.first = at;
        }
        for (word, pin) in self.words.iter_mut().zip([TDI, TDO]) {
            *word |= u64::from(levels >> pin & 1) << self.bits;
        }
        self.bits += 1;
        self.last = at;
    }
    fn flush(&mut self, bus: &SampledBus, instruction: bool, error: &'static str, out: &mut DecodeResult) {
        if self.bits == 0 {
            return;
        }
        let (kind, name) = match (instruction, self.continued) {
            (true, false) => (Kind::Command, "IR"),
            (true, true) => (Kind::Command, "IR continued"),
            (false, false) => (Kind::Data, "DR"),
            (false, true) => (Kind::Data, "DR continued"),
        };
        for (lane, pin) in [(0, TDI), (1, TDO)] {
            if bus.has(pin) {
                let e = Event::new(self.first, self.last, kind).value(self.words[usize::from(lane)], self.bits);
                out.push(e.lane(lane).detail(Detail::Text(name)).error(error));
            }
        }
        *self = Self { continued: true, ..Default::default() };
    }
}

fn decode(bus: &SampledBus, params: &Params, out: &mut DecodeResult) -> Result<(), String> {
    // Every state the port may be in. Five clocks with TMS high leave only the reset.
    let mut possible: u16 = if params[FROM] == 0 { 1 << IDLE } else { u16::MAX };
    let mut scan = Scan::default();
    let mut entered = 0;
    let known = |possible: u16| (possible.count_ones() == 1).then(|| possible.trailing_zeros() as usize);
    let stay = |state: Option<usize>, from: usize, to: usize, out: &mut DecodeResult| {
        let Some(state) = state.filter(|s| *s == RESET || params[STATES] != 0) else { return };
        let kind = if state == RESET { Kind::Reset } else { Kind::State };
        out.push(Event::new(from, to, kind).detail(Detail::Text(TAP[state].0)).lane(2));
    };
    let mut from = 1;
    while let Some(i) = bus.next_edge(TCK, from, true) {
        from = i + 1;
        let state = known(possible);
        if let Some(shifting @ (SHIFT_DR | SHIFT_IR)) = state {
            if scan.bits == 64 {
                scan.flush(bus, shifting == SHIFT_IR, "", out);
            }
            scan.shift(bus.levels[i], i);
        }
        let high = usize::from(bus.high(TMS, i));
        possible = (0..TAP.len()).filter(|s| possible >> s & 1 != 0).fold(0, |all, s| all | 1 << TAP[s].1[high]);
        let next = known(possible);
        if next == state {
            continue;
        }
        stay(state, entered, i, out);
        entered = i;
        if let Some(update @ (UPDATE_DR | UPDATE_IR)) = next {
            scan.flush(bus, update == UPDATE_IR, "", out);
            scan.continued = false;
        }
    }
    let state = known(possible);
    scan.flush(bus, state.is_some_and(|s| s >= SHIFT_IR), "capture ended", out);
    stay(state, entered, bus.len() - 1, out);
    // A scan is known at its end, after the states inside it.
    out.sort();
    Ok(())
}
