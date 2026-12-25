//! Classic CAN frames with 11 and 29-bit identifiers, from a transceiver pin or the bus pair.
use super::*;

const BUS: usize = 0;
const RATE: usize = 0;
const POINT: usize = 1;
const DOMINANT: usize = 2;
const RATES: &[u32] =
    &[0, 10_000, 20_000, 33_333, 50_000, 83_333, 100_000, 125_000, 250_000, 500_000, 800_000, 1_000_000];
pub const SPEC: Spec = Spec {
    name: "CAN",
    aliases: &["CAN 2.0", "CAN 2.0A", "CAN 2.0B"],
    category: "Automotive",
    pins: &[pin("CAN", 0)],
    params: &[
        number("bitrate", 0, RATES, (1, 1_000_000), "bit/s"),
        choice("sample_point", 75, &[(50, "Sample 50 %"), (62, "Sample 62 %"), (75, "Sample 75 %"), (80, "Sample 80 %"), (87, "Sample 87 %")]),
        // A transceiver's logic side and CAN_L are low while dominant, CAN_H − CAN_L is high.
        choice("dominant", 0, &[(0, "Dominant auto"), (1, "Dominant low"), (2, "Dominant high")]),
    ],
    lanes: &[],
    decode,
};

/// Why a frame stopped early.
enum Fault {
    CaptureEnded,
    Stuff,
    Form,
    /// The reserved bit that announces a CAN FD frame.
    Flexible,
}

struct Reader<'a> {
    bus: &'a SampledBus,
    dominant_high: bool,
    unit: f64,
    point: f64,
    /// Where the next bit begins.
    at: f64,
    crc: u16,
    last: bool,
    run: u8,
}
impl Reader<'_> {
    fn recessive(&self, i: usize) -> bool {
        self.bus.high(BUS, i) != self.dominant_high
    }
    /// One bit as sent. Each edge to dominant realigns the bit clock.
    fn raw(&mut self) -> Result<bool, Fault> {
        let i = (self.at + self.point * self.unit) as usize;
        if i >= self.bus.len() {
            return Err(Fault::CaptureEnded);
        }
        let bit = self.recessive(i);
        self.at += self.unit;
        if bit {
            let next = ((self.at + self.point * self.unit) as usize).min(self.bus.len() - 1);
            if let Some(edge) = (i + 1..=next).find(|k| !self.recessive(*k)) {
                self.at = edge as f64;
            }
        }
        Ok(bit)
    }
    /// One bit of the stuffed part of a frame. After five equal bits an opposite one is dropped.
    fn bit(&mut self) -> Result<bool, Fault> {
        let bit = self.raw()?;
        self.run = if bit == self.last { self.run + 1 } else { 1 };
        self.last = bit;
        let feedback = bit != (self.crc & 0x4000 != 0);
        self.crc = (self.crc << 1 ^ if feedback { 0x4599 } else { 0 }) & 0x7FFF;
        if self.run == 5 {
            if self.raw()? == bit {
                return Err(Fault::Stuff);
            }
            self.last = !bit;
            self.run = 1;
        }
        Ok(bit)
    }
    fn field(&mut self, bits: u32) -> Result<u64, Fault> {
        (0..bits).try_fold(0, |v, _| Ok(v << 1 | u64::from(self.bit()?)))
    }
    fn place(&self) -> usize {
        (self.at.round() as usize).min(self.bus.len() - 1)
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
            return Err(Fault::Flexible);
        }
        if extended {
            self.bit()?;
        }
        let at = self.place();
        let length = self.field(4)?;
        out.push(Event::new(at, self.place(), Kind::Control).value(length, 4).detail(Detail::Text("length")));
        for _ in 0..if remote { 0 } else { length.min(8) } {
            let at = self.place();
            let byte = self.field(8)?;
            out.push(Event::new(at, self.place(), Kind::Data).value(byte, 8));
        }
        let (at, wanted) = (self.place(), u64::from(self.crc));
        let crc = self.field(15)?;
        out.push(Event::new(at, self.place(), Kind::Crc).value(crc, 15).error_if(crc != wanted, "CRC-15"));
        if !self.raw()? {
            return Err(Fault::Form);
        }
        let at = self.place();
        let ack = !self.raw()?;
        out.push(Event::new(at, self.place(), Kind::Acknowledge).ack(ack).error_if(!ack, "not acknowledged"));
        // The delimiter and the end of frame. Its last bit may already be an overload flag.
        for _ in 0..7 {
            match self.raw() {
                Ok(true) => {}
                Ok(false) => return Err(Fault::Form),
                // A record that stops after the acknowledgement holds the whole frame.
                Err(_) => return Ok(()),
            }
        }
        Ok(())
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
    let dominant_high = match params[DOMINANT] {
        0 => bus.differential >> BUS & 1 != 0,
        n => n == 2,
    };
    // A frame never holds more than five recessive bits in a row, so six precede each start.
    // The search resumes inside the end of the last frame, whose recessive run it still sees.
    let mut done = 0;
    let mut idle = None;
    for p in bus.pulses(BUS) {
        if p.high != dominant_high {
            idle = Some(p.len());
            continue;
        }
        if p.start < done || idle.is_none_or(|n| (n as f64) < 5.5 * unit) {
            continue;
        }
        let mut r = Reader {
            bus,
            dominant_high,
            unit,
            point: f64::from(params[POINT]) / 100.,
            at: p.start as f64,
            crc: 0,
            last: true,
            run: 0,
        };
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
        out.push(Event::new((r.at - unit).max(0.) as usize, done, Kind::Error).error(error));
    }
    Ok(())
}
