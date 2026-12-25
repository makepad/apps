//! CAN with flexible data rate. Reads classic frames on the same bus as well.
use super::{
    can::{dominant_high, frames, Fault, Rate, Reader, Setup, CRCS, DOMINANT_PARAM, POINT_PARAM, RATES},
    *,
};

const BUS: usize = 0;
const NOMINAL: usize = 0;
const DATA: usize = 1;
const POINT: usize = 2;
const DATA_POINT: usize = 3;
const DOMINANT: usize = 4;
const CRC: usize = 5;
const DATA_RATES: &[u32] = &[0, 500_000, 1_000_000, 2_000_000, 4_000_000, 5_000_000, 8_000_000];
pub const SPEC: Spec = Spec {
    name: "CAN FD",
    aliases: &["CANFD", "CAN-FD"],
    category: "Automotive",
    pins: &[pin("CAN", 0)],
    params: &[
        number("bitrate", 0, RATES, (1, 1_000_000), "bit/s"),
        number("data_bitrate", 0, DATA_RATES, (1, 12_000_000), "bit/s data"),
        POINT_PARAM,
        choice("data_point", 75, &[(50, "Data 50 %"), (62, "Data 62 %"), (70, "Data 70 %"), (75, "Data 75 %"), (80, "Data 80 %"), (87, "Data 87 %")]),
        DOMINANT_PARAM,
        choice("crc", 0, &[(0, "ISO CRC"), (1, "Non-ISO CRC")]),
    ],
    lanes: &[],
    decode,
};

const LENGTHS: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 12, 16, 20, 24, 32, 48, 64];

impl Reader<'_> {
    /// The rest of a CAN FD frame up to its acknowledgement, from the bit after FDF.
    pub fn flexible(&mut self, data: Rate, out: &mut DecodeResult) -> Result<(), Fault> {
        let at = self.place();
        if self.bit()? {
            return Err(Fault::Form);
        }
        let switched = self.bit_then(data)?;
        let passive = self.bit()?;
        let e = Event::new(at, self.place(), Kind::Control).value(u64::from(switched) << 1 | u64::from(passive), 2);
        out.push(e.detail(Detail::Text(match (switched, passive) {
            (true, false) => "FD rate switch",
            (true, true) => "FD rate switch + error passive",
            (false, false) => "FD",
            (false, true) => "FD error passive",
        })));
        let at = self.place();
        let code = self.field(4)?;
        let length = LENGTHS[code as usize];
        out.push(Event::new(at, self.place(), Kind::Control).value(code, 4).detail(Detail::Bytes(length)));
        self.data(length, out)?;

        let (which, name) = if length <= 16 { (1, "CRC-17") } else { (2, "CRC-21") };
        let width = CRCS[which].0;
        let mut place = 0;
        if self.setup.iso {
            // The number of stuff bits modulo 8 in Gray code, and its parity.
            let count = self.stuffed & 7;
            let gray = count ^ count >> 1;
            let wanted = u64::from(gray << 1 | gray.count_ones() & 1);
            let at = self.place();
            let sent = self.fixed(4, &mut place, Some(which))?;
            let e = Event::new(at, self.place(), Kind::Checksum).value(sent, 4).detail(Detail::Text("stuff count"));
            out.push(e.error_if(sent != wanted, "stuff count"));
        }
        let wanted = u64::from(self.crcs[which]);
        let at = self.place();
        let sent = self.fixed(width, &mut place, None)?;
        out.push(Event::new(at, self.place(), Kind::Crc).value(sent, width as u8).detail(Detail::Text(name)).error_if(sent != wanted, name));
        if self.raw_then(self.setup.nominal)? { Ok(()) } else { Err(Fault::Form) }
    }
    /// Bits of the checksum field, where a stuff bit precedes every fourth bit whatever the data.
    fn fixed(&mut self, bits: u32, place: &mut u32, feed: Option<usize>) -> Result<u64, Fault> {
        let mut value = 0;
        for _ in 0..bits {
            if *place % 4 == 0 && self.raw()? == self.last {
                return Err(Fault::Stuff);
            }
            let bit = self.raw()?;
            self.last = bit;
            *place += 1;
            value = value << 1 | u64::from(bit);
            if let Some(crc) = feed {
                self.feed(crc, bit);
            }
        }
        Ok(value)
    }
}

fn decode(bus: &SampledBus, params: &Params, out: &mut DecodeResult) -> Result<(), String> {
    const TOO_FAST: &str = "CAN FD needs at least four samples per data bit";
    let set = |param: usize| if params[param] == 0 { Ok(None) } else { period(bus, params[param], 4., TOO_FAST).map(Some) };
    let (nominal, data) = (set(NOMINAL)?, set(DATA)?);
    let point = |param: usize| f64::from(params[param]) / 100.;
    let setup = |nominal: f64, data: f64| Setup {
        dominant_high: dominant_high(bus, params[DOMINANT]),
        nominal: Rate { unit: nominal, point: point(POINT) },
        data: Some(Rate { unit: data, point: point(DATA_POINT) }),
        iso: params[CRC] == 0,
    };
    let (nominal, data) = match (nominal, data) {
        (Some(nominal), Some(data)) => (nominal, data),
        _ => {
            let Some(shortest) = bus.bit_width(&[BUS]) else { return Ok(()) };
            if shortest < 4. {
                return Err(TOO_FAST.into());
            }
            let hertz = |unit: f64| 1. / (unit * bus.dt);
            let usual = usual_rate(hertz(shortest), DATA_RATES).or_else(|| usual_rate(hertz(shortest), RATES));
            let shortest = usual.map_or(shortest, |r| 1. / (bus.dt * f64::from(r)));
            // The shortest pulse is a data bit where frames switch rates, and a nominal one elsewhere.
            let data = data.unwrap_or(shortest);
            let nominal = nominal.unwrap_or_else(|| measured_nominal(bus, shortest, |nominal| setup(nominal, data)));
            out.note = format!("measured {:.0} and {:.0} bit/s", hertz(nominal), hertz(data));
            (nominal, data)
        }
    };
    frames(bus, setup(nominal, data), usize::MAX, out);
    Ok(())
}

/// Only frames show the slower rate, so takes the usual one that reads the first of them best.
fn measured_nominal(bus: &SampledBus, shortest: f64, setup: impl Fn(f64) -> Setup) -> f64 {
    const TRIAL: usize = 16;
    let units = RATES.iter().filter(|r| **r > 0).map(|r| 1. / (bus.dt * f64::from(*r)));
    let mut best = (0, shortest);
    for unit in units.filter(|u| *u >= shortest * 0.97) {
        let mut trial = DecodeResult::default();
        frames(bus, setup(unit), TRIAL, &mut trial);
        let good = trial.events.iter().filter(|e| e.kind == Kind::Crc && e.error.is_empty()).count();
        if good > best.0 {
            best = (good, unit);
        }
    }
    best.1
}
