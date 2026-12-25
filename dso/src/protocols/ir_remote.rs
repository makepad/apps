//! Infrared remotes: NEC, Philips RC-5 and Sony SIRC, from a receiver or the raw carrier.
use super::*;

const IR: usize = 0;
const PROTOCOL: usize = 0;
const ACTIVE: usize = 1;
const ANY: u32 = 0;
const NEC: u32 = 1;
const RC5: u32 = 2;
const SIRC: u32 = 3;
pub const SPEC: Spec = Spec {
    name: "IR remote",
    aliases: &["IR", "NEC", "RC-5", "RC5", "SIRC"],
    category: "RF & IR",
    pins: &[pin("IR", 0)],
    params: &[
        choice("protocol", ANY, &[(ANY, "Any remote"), (NEC, "NEC"), (RC5, "RC-5"), (SIRC, "SIRC")]),
        // A receiver pulls its output low while it sees the carrier.
        choice("active", 0, &[(0, "Active auto"), (1, "Active low"), (2, "Active high")]),
    ],
    lanes: &[],
    decode,
};

/// Bursts closer than this are one mark seen through its carrier, and a shorter mark is a glitch.
const JOIN: f64 = 100e-6;
/// Longer than any space inside a frame.
const PAUSE: f64 = 5.6e-3;
const RC5_HALF: f64 = 889e-6;

#[derive(Clone, Copy)]
struct Mark {
    start: usize,
    end: usize,
}

struct Remote<'a> {
    bus: &'a SampledBus,
    marks: &'a [Mark],
}
impl Remote<'_> {
    fn seconds(&self, samples: usize) -> f64 {
        samples as f64 * self.bus.dt
    }
    fn mark(&self, i: usize) -> f64 {
        self.seconds(self.marks[i].end - self.marks[i].start)
    }
    fn space(&self, i: usize) -> f64 {
        self.seconds(self.marks[i + 1].start - self.marks[i].end)
    }

    fn nec(&self, out: &mut DecodeResult) -> Result<(), &'static str> {
        let m = self.marks;
        if !(7.5e-3..10.5e-3).contains(&self.mark(0)) {
            return Err("no NEC leader");
        }
        if m.len() < 2 {
            return Err("incomplete frame");
        }
        if m.len() == 2 && (1.7e-3..2.8e-3).contains(&self.space(0)) {
            out.push(Event::new(m[0].start, m[1].end, Kind::Repeat).detail(Detail::Text("NEC")));
            return Ok(());
        }
        if !(3.6e-3..5.4e-3).contains(&self.space(0)) {
            return Err("no NEC leader");
        }
        // Each of the 32 bits is a mark and the space after it. A last mark ends the final space.
        if m.len() != 34 {
            return Err("incomplete frame");
        }
        let bits = (0..32).fold(0u32, |v, i| v | u32::from(self.space(i + 1) > 1.12e-3) << i);
        let [address, high, command, inverse] = bits.to_le_bytes();
        out.push(Event::new(m[0].start, m[1].start, Kind::Sync).detail(Detail::Text("NEC")));
        let e = Event::new(m[1].start, m[17].start, Kind::Id);
        out.push(if high == !address {
            e.value(address.into(), 8).detail(Detail::Text("address"))
        } else {
            e.value((bits & 0xFFFF).into(), 16).detail(Detail::Text("extended address"))
        });
        out.push(Event::new(m[17].start, m[33].end, Kind::Command).value(command.into(), 8).error_if(inverse != !command, "inverted command"));
        Ok(())
    }

    fn sirc(&self, out: &mut DecodeResult) -> Result<(), &'static str> {
        let m = self.marks;
        if !(1.9e-3..2.9e-3).contains(&self.mark(0)) {
            return Err("no SIRC leader");
        }
        let bits = m.len() - 1;
        let name = match bits {
            12 => "SIRC-12",
            15 => "SIRC-15",
            20 => "SIRC-20",
            _ => return Err("incomplete frame"),
        };
        let word = (0..bits).fold(0u64, |v, i| v | u64::from(self.mark(i + 1) > 0.9e-3) << i);
        let span = |kind, first: usize, count: usize| {
            Event::new(m[first + 1].start, m[first + count].end, kind).value(word >> first & ((1 << count) - 1), count as u8)
        };
        out.push(Event::new(m[0].start, m[1].start, Kind::Sync).detail(Detail::Text(name)));
        out.push(span(Kind::Command, 0, 7));
        out.push(span(Kind::Id, 7, if bits == 15 { 8 } else { 5 }).detail(Detail::Text("address")));
        if bits == 20 {
            out.push(span(Kind::Id, 12, 8).detail(Detail::Text("extended")));
        }
        Ok(())
    }

    fn rc5(&self, out: &mut DecodeResult) -> Result<(), &'static str> {
        const BITS: usize = 14;
        let m = self.marks;
        // Levels of the half bits. A one is a space and then a mark, so the first half is unseen.
        let mut halves = vec![(false, m[0].start)];
        for i in 0..m.len() {
            let after = if i + 1 < m.len() { Some(self.space(i)) } else { None };
            for (on, start, time) in [(true, m[i].start, Some(self.mark(i))), (false, m[i].end, after)] {
                let Some(time) = time else { continue };
                let n = (time / RC5_HALF).round();
                if !(1. ..=2.).contains(&n) || (time / RC5_HALF - n).abs() > 0.4 {
                    return Err("bit timing");
                }
                halves.extend((0..n as usize).map(|k| (on, start + (k as f64 * RC5_HALF / self.bus.dt) as usize)));
            }
        }
        // The space that ends a last zero runs into the pause.
        if halves.len() == 2 * BITS - 1 {
            halves.push((false, m[m.len() - 1].end));
        }
        if halves.len() != 2 * BITS {
            return Err("incomplete frame");
        }
        if halves.chunks(2).any(|h| h[0].0 == h[1].0) {
            return Err("bi-phase");
        }
        let field = |from: usize, count: usize| halves[2 * from..2 * (from + count)].chunks(2).fold(0u64, |v, h| v << 1 | u64::from(h[1].0));
        let end = m[m.len() - 1].end;
        let at = |bit: usize| halves[2 * bit].1;
        // RC-5X sends the inverse of a seventh command bit in place of the second start bit.
        let extended = field(1, 1) == 0;
        out.push(Event::new(m[0].start, at(2), Kind::Sync).detail(Detail::Text(if extended { "RC-5X" } else { "RC-5" })));
        out.push(Event::new(at(2), at(3), Kind::Control).value(field(2, 1), 1).detail(Detail::Text("toggle")));
        out.push(Event::new(at(3), at(8), Kind::Id).value(field(3, 5), 5).detail(Detail::Text("address")));
        let command = field(8, 6) | u64::from(extended) << 6;
        out.push(Event::new(at(8), end, Kind::Command).value(command, if extended { 7 } else { 6 }));
        Ok(())
    }
}

fn decode(bus: &SampledBus, params: &Params, out: &mut DecodeResult) -> Result<(), String> {
    if bus.dt > 100e-6 {
        return Err("IR remotes need a sample every 100 µs".into());
    }
    let active_high = match params[ACTIVE] {
        // The line rests between frames, so its longest level is the idle one.
        0 => !bus.pulses(IR).max_by_key(|p| p.len()).is_some_and(|p| p.high),
        n => n == 2,
    };
    let samples = |seconds: f64| seconds / bus.dt;
    let mut marks: Vec<Mark> = Vec::new();
    for p in bus.pulses(IR).filter(|p| p.high == active_high) {
        match marks.last_mut() {
            Some(m) if ((p.start - m.end) as f64) < samples(JOIN) => m.end = p.end.min(bus.len() - 1),
            last => {
                if last.is_some_and(|m| ((m.end - m.start) as f64) < samples(JOIN)) {
                    marks.pop();
                }
                marks.push(Mark { start: p.start, end: p.end.min(bus.len() - 1) });
            }
        }
    }
    marks.retain(|m| (m.end - m.start) as f64 >= samples(JOIN));
    for frame in marks.chunk_by(|a, b| ((b.start - a.end) as f64) < samples(PAUSE)) {
        let (start, end) = (frame[0].start, frame[frame.len() - 1].end);
        if start == 0 {
            // A line that never leaves the active level is no remote.
            if end + 1 < bus.len() {
                out.push(Event::new(start, end, Kind::Partial).error("capture began inside"));
            }
            continue;
        }
        let remote = Remote { bus, marks: frame };
        let protocol = match (params[PROTOCOL], remote.mark(0)) {
            (ANY, t) if t > 5e-3 => NEC,
            (ANY, t) if t > 1.95e-3 => SIRC,
            (ANY, _) => RC5,
            (set, _) => set,
        };
        let result = match protocol {
            NEC => remote.nec(out),
            RC5 => remote.rc5(out),
            _ => remote.sirc(out),
        };
        if let Err(error) = result {
            // The rest of the frame may lie past the record.
            let cut = ((bus.len() - end) as f64) < samples(PAUSE);
            let e = Event::new(start, end, if cut { Kind::Partial } else { Kind::Error });
            out.push(e.error(if cut { "capture ended" } else { error }));
        }
    }
    Ok(())
}
