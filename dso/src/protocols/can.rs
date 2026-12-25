//! Classic CAN frames with 11 and 29-bit identifiers, from a transceiver pin or the bus pair.
use super::*;

const BUS: usize = 0;
const RATE: usize = 0;
const POINT: usize = 1;
const DOMINANT: usize = 2;
pub const RATES: &[u32] =
    &[0, 10_000, 20_000, 33_333, 50_000, 83_333, 100_000, 125_000, 250_000, 500_000, 800_000, 1_000_000];
pub const POINT_PARAM: ParamSpec =
    choice("sample_point", 75, &[(50, "Sample 50 %"), (62, "Sample 62 %"), (75, "Sample 75 %"), (80, "Sample 80 %"), (87, "Sample 87 %")]);
/// A transceiver's logic side and CAN_L are low while dominant, CAN_H − CAN_L is high.
pub const DOMINANT_PARAM: ParamSpec = choice("dominant", 0, &[(0, "Dominant auto"), (1, "Dominant low"), (2, "Dominant high")]);
pub const SPEC: Spec = Spec {
    name: "CAN",
    aliases: &["CAN 2.0", "CAN 2.0A", "CAN 2.0B"],
    category: "Automotive",
    pins: &[pin("CAN", 0)],
    params: &[
        number("bitrate", 0, RATES, (1, 1_000_000), "bit/s"),
        POINT_PARAM,
        DOMINANT_PARAM,
    ],
    lanes: &[],
    decode,
};

/// Why a frame stopped early.
pub enum Fault {
    CaptureEnded,
    Stuff,
    Form,
    /// The reserved bit that announces a CAN FD frame.
    Flexible,
}

/// Bit timing: samples per bit, and where in the bit its level counts.
#[derive(Clone, Copy)]
pub struct Rate {
    pub unit: f64,
    pub point: f64,
}

/// How to read the bus.
#[derive(Clone, Copy)]
pub struct Setup {
    pub dominant_high: bool,
    pub nominal: Rate,
    /// The rate of the data phase, to also read CAN FD frames.
    pub data: Option<Rate>,
    /// CAN FD checksums as ISO 11898-1 has them since 2015.
    pub iso: bool,
}

/// Width and polynomial of the CAN checksums: classic, then CAN FD up to and over 16 bytes.
pub const CRCS: [(u32, u32); 3] = [(15, 0x4599), (17, 0x1685B), (21, 0x10_2899)];

pub struct Reader<'a> {
    pub setup: Setup,
    bus: &'a SampledBus,
    /// The timing of the phase under way.
    pub rate: Rate,
    /// Where the next bit begins.
    at: f64,
    /// One remainder for each of `CRCS`. Which one counts shows only later in the frame.
    pub crcs: [u32; 3],
    pub last: bool,
    run: u8,
    /// Stuff bits so far.
    pub stuffed: u32,
}
impl<'a> Reader<'a> {
    fn new(bus: &'a SampledBus, setup: Setup, start: usize) -> Self {
        let crcs = if setup.iso { [0, 1 << 16, 1 << 20] } else { [0; 3] };
        Self { setup, bus, rate: setup.nominal, at: start as f64, crcs, last: true, run: 0, stuffed: 0 }
    }
    fn recessive(&self, i: usize) -> bool {
        self.bus.high(BUS, i) != self.setup.dominant_high
    }
    /// One bit as sent. Each edge to dominant realigns the bit clock.
    pub fn raw(&mut self) -> Result<bool, Fault> {
        self.raw_then(self.rate)
    }
    /// One bit as sent. A recessive one changes the bit rate at its sample point.
    pub fn raw_then(&mut self, next: Rate) -> Result<bool, Fault> {
        let sampled = self.at + self.rate.point * self.rate.unit;
        let i = sampled as usize;
        if i >= self.bus.len() {
            return Err(Fault::CaptureEnded);
        }
        let bit = self.recessive(i);
        if bit {
            self.rate = next;
        }
        self.at = sampled + (1. - self.rate.point) * self.rate.unit;
        if bit {
            let next = ((self.at + self.rate.point * self.rate.unit) as usize).min(self.bus.len() - 1);
            if let Some(edge) = (i + 1..=next).find(|k| !self.recessive(*k)) {
                self.at = edge as f64;
            }
        }
        Ok(bit)
    }
    pub fn feed(&mut self, crc: usize, bit: bool) {
        let (width, polynomial) = CRCS[crc];
        let v = &mut self.crcs[crc];
        let feedback = bit != (*v >> (width - 1) & 1 != 0);
        *v = (*v << 1 ^ if feedback { polynomial } else { 0 }) & ((1 << width) - 1);
    }
    /// Drops the opposite bit that follows five equal ones.
    fn unstuff(&mut self) -> Result<(), Fault> {
        if self.run == 5 {
            let bit = self.raw()?;
            if bit == self.last {
                return Err(Fault::Stuff);
            }
            self.last = bit;
            self.run = 1;
            self.stuffed += 1;
            // Only the CAN FD checksums cover stuff bits.
            self.feed(1, bit);
            self.feed(2, bit);
        }
        Ok(())
    }
    /// One bit of the stuffed part of a frame.
    pub fn bit(&mut self) -> Result<bool, Fault> {
        self.unstuff()?;
        self.bit_then(self.rate)
    }
    /// A bit right after `unstuff`, or one that cannot follow five equal ones.
    pub fn bit_then(&mut self, next: Rate) -> Result<bool, Fault> {
        let bit = self.raw_then(next)?;
        self.run = if bit == self.last { self.run + 1 } else { 1 };
        self.last = bit;
        (0..CRCS.len()).for_each(|crc| self.feed(crc, bit));
        Ok(bit)
    }
    pub fn field(&mut self, bits: u32) -> Result<u64, Fault> {
        (0..bits).try_fold(0, |v, _| Ok(v << 1 | u64::from(self.bit()?)))
    }
    pub fn place(&self) -> usize {
        (self.at.round() as usize).min(self.bus.len() - 1)
    }
    pub fn data(&mut self, bytes: u8, out: &mut DecodeResult) -> Result<(), Fault> {
        for _ in 0..bytes {
            let at = self.place();
            let byte = self.field(8)?;
            out.push(Event::new(at, self.place(), Kind::Data).value(byte, 8));
        }
        Ok(())
    }

    fn frame(&mut self, out: &mut DecodeResult) -> Result<(), Fault> {
        let start = self.place();
        self.bit()?;
        let first = self.place();
        out.push(Event::new(start, first, Kind::Start));
        let mut id = self.field(11)?;
        let mut end = self.place();
        let mut remote = self.bit()?;
        let extended = self.bit()?;
        if extended {
            id = id << 18 | self.field(18)?;
            end = self.place();
            remote = self.bit()?;
        }
        let e = Event::new(first, end, Kind::Id).value(id, if extended { 29 } else { 11 });
        out.push(e.text_if(remote, "remote request"));
        if self.bit()? {
            let Some(data) = self.setup.data else { return Err(Fault::Flexible) };
            self.flexible(data, out)?;
            return self.finish(true, out);
        }
        if extended {
            self.bit()?;
        }
        let at = self.place();
        let length = self.field(4)?;
        out.push(Event::new(at, self.place(), Kind::Control).value(length, 4).detail(Detail::Text("length")));
        self.data(if remote { 0 } else { length.min(8) as u8 }, out)?;
        let (at, wanted) = (self.place(), u64::from(self.crcs[0]));
        let crc = self.field(15)?;
        self.unstuff()?;
        out.push(Event::new(at, self.place(), Kind::Crc).value(crc, 15).error_if(crc != wanted, "CRC-15"));
        if !self.raw()? {
            return Err(Fault::Form);
        }
        self.finish(false, out)
    }
    /// The acknowledgement and the end of a frame.
    fn finish(&mut self, flexible: bool, out: &mut DecodeResult) -> Result<(), Fault> {
        let at = self.place();
        let ack = !self.raw()?;
        out.push(Event::new(at, self.place(), Kind::Acknowledge).ack(ack).error_if(!ack, "not acknowledged"));
        // The delimiter and the end of frame. Its last bit may already be an overload flag.
        for n in 0..7 {
            match self.raw() {
                Ok(true) => {}
                // Acknowledgements of a CAN FD frame may add up to two bits.
                Ok(false) if flexible && n == 0 => {}
                Ok(false) => return Err(Fault::Form),
                // A record that stops after the acknowledgement holds the whole frame.
                Err(_) => return Ok(()),
            }
        }
        Ok(())
    }
}

pub fn dominant_high(bus: &SampledBus, setting: u32) -> bool {
    match setting {
        0 => bus.differential >> BUS & 1 != 0,
        n => n == 2,
    }
}

fn decode(bus: &SampledBus, params: &Params, out: &mut DecodeResult) -> Result<(), String> {
    const TOO_FAST: &str = "CAN needs at least four samples per bit";
    let unit = if params[RATE] != 0 {
        period(bus, params[RATE], 4., TOO_FAST)?
    } else {
        let Some(unit) = bus.bit_width(&[BUS]) else { return Ok(()) };
        if unit < 4. {
            return Err(TOO_FAST.into());
        }
        let rate = 1. / (unit * bus.dt);
        let usual = usual_rate(rate, RATES);
        out.note = format!("measured {} bit/s", usual.unwrap_or(rate.round() as u32));
        usual.map_or(unit, |r| 1. / (bus.dt * f64::from(r)))
    };
    let nominal = Rate { unit, point: f64::from(params[POINT]) / 100. };
    frames(bus, Setup { dominant_high: dominant_high(bus, params[DOMINANT]), nominal, data: None, iso: false }, usize::MAX, out);
    Ok(())
}

/// Decodes the first `most` frames of the record.
pub fn frames(bus: &SampledBus, setup: Setup, most: usize, out: &mut DecodeResult) {
    let unit = setup.nominal.unit;
    // A frame never holds more than five recessive bits in a row, so six precede each start.
    // The search resumes inside the end of the last frame, whose recessive run it still sees.
    let mut done = 0;
    let mut idle = None;
    let mut seen = 0;
    for p in bus.pulses(BUS) {
        if p.high != setup.dominant_high {
            idle = Some(p.len());
            continue;
        }
        if p.start < done || idle.is_none_or(|n| (n as f64) < 5.5 * unit) {
            continue;
        }
        if seen == most {
            break;
        }
        seen += 1;
        let mut r = Reader::new(bus, setup, p.start);
        let result = r.frame(out);
        done = r.place();
        let error = match result {
            Ok(()) => continue,
            Err(Fault::CaptureEnded) => {
                out.push(Event::new(p.start, bus.len() - 1, Kind::Partial).error("capture ended"));
                break;
            }
            Err(Fault::Stuff) => "bit stuffing",
            Err(Fault::Form) => "frame format",
            Err(Fault::Flexible) => "CAN FD frame",
        };
        out.push(Event::new((r.at - r.rate.unit).max(0.) as usize, done, Kind::Error).error(error));
    }
}
