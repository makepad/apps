//! Decode pinned, time-ordered logic levels. Bit zero is data, bit one clock,
//! bit two chip select. All indices refer to the same sampled record.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Protocol {
    #[default]
    I2c,
    Spi,
    Uart,
}
impl Protocol {
    pub const ALL: [Self; 3] = [Self::I2c, Self::Spi, Self::Uart];
    pub fn name(self) -> &'static str {
        match self {
            Self::I2c => "I2C",
            Self::Spi => "SPI",
            Self::Uart => "UART",
        }
    }
    pub fn roles(self) -> usize {
        match self {
            Self::Uart => 1,
            Self::I2c => 2,
            Self::Spi => 3,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Parity {
    #[default]
    None,
    Even,
    Odd,
}
impl Parity {
    pub fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Even => "even",
            Self::Odd => "odd",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
    pub protocol: Protocol,
    pub analog: bool,
    pub lines: [u8; 3],
    pub threshold: f64,
    pub spi_mode: u8,
    pub cs_high: bool,
    pub baud: u32,
    pub bits: u8,
    pub parity: Parity,
    pub stops: u8,
    pub invert: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            protocol: Protocol::I2c,
            analog: false,
            lines: [0, 1, 2],
            threshold: 1.4,
            spi_mode: 0,
            cs_high: false,
            baud: 115_200,
            bits: 8,
            parity: Parity::None,
            stops: 1,
            invert: false,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Start,
    Restart,
    Stop,
    AddressRead,
    AddressWrite,
    Data,
    Partial,
}
impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Start => "Start",
            Self::Restart => "Restart",
            Self::Stop => "Stop",
            Self::AddressRead => "Address read",
            Self::AddressWrite => "Address write",
            Self::Data => "Data",
            Self::Partial => "Partial word",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    pub start: usize,
    pub end: usize,
    pub kind: Kind,
    pub value: Option<u8>,
    pub ack: Option<bool>,
    pub error: &'static str,
}
impl Event {
    fn interval(start: usize, end: usize, kind: Kind) -> Self {
        Self {
            start,
            end,
            kind,
            value: None,
            ack: None,
            error: "",
        }
    }
    pub fn text(self) -> String {
        let mut s = self.kind.name().to_owned();
        if let Some(v) = self.value {
            s.push_str(&format!("  0x{v:02X}"));
        }
        if let Some(ack) = self.ack {
            s.push_str(if ack { "   ACK" } else { "   NACK" });
        }
        if !self.error.is_empty() {
            s.push_str("   ");
            s.push_str(self.error);
        }
        s
    }
}

// A 32M-sample digital memory can contain one I²C start/stop per sample.
// Refuse a dense record explicitly while its event index still fits the panel.
const MAX_EVENTS: usize = 131_072;
fn push(events: &mut Vec<Event>, event: Event) -> Result<(), String> {
    if events.len() == MAX_EVENTS {
        return Err("More than 131072 bus events; capture a shorter record".into());
    }
    events.push(event);
    Ok(())
}

pub fn decode(samples: &[u8], dt: f64, c: Config) -> Result<Vec<Event>, String> {
    if samples.len() < 2 || !dt.is_finite() || dt <= 0. {
        return Err("A calibrated record with at least two samples is required".into());
    }
    match c.protocol {
        Protocol::I2c => i2c(samples),
        Protocol::Spi => spi(samples, c),
        Protocol::Uart => uart(samples, dt, c),
    }
}

fn i2c(samples: &[u8]) -> Result<Vec<Event>, String> {
    let mut events = Vec::new();
    let (mut active, mut address, mut reading) = (false, true, false);
    let (mut first, mut bits, mut byte) = (0, 0, 0u8);
    for (j, p) in samples.windows(2).enumerate() {
        let i = j + 1;
        let (a, b) = (p[0], p[1]);
        let data = b & 1;
        if a & 2 != 0 && b & 2 != 0 && (a ^ b) & 1 != 0 {
            if active && bits > 1 {
                let mut e = Event::interval(first, i, Kind::Partial);
                e.error = "incomplete byte";
                push(&mut events, e)?;
            }
            if data == 0 {
                push(
                    &mut events,
                    Event::interval(i, i, if active { Kind::Restart } else { Kind::Start }),
                )?;
                active = true;
                address = true;
                reading = false;
            } else if active {
                push(&mut events, Event::interval(i, i, Kind::Stop))?;
                active = false;
            }
            bits = 0;
            byte = 0;
        } else if active && a & 2 == 0 && b & 2 != 0 {
            if bits == 0 {
                first = i;
            }
            if bits < 8 {
                byte = (byte << 1) | data;
                bits += 1;
            } else {
                let kind = if address {
                    reading = byte & 1 != 0;
                    if reading {
                        Kind::AddressRead
                    } else {
                        Kind::AddressWrite
                    }
                } else {
                    Kind::Data
                };
                let mut e = Event::interval(first, i, kind);
                e.value = Some(byte);
                e.ack = Some(data == 0);
                if data != 0 && (address || !reading) {
                    e.error = "not acknowledged";
                }
                push(&mut events, e)?;
                address = false;
                bits = 0;
                byte = 0;
            }
        }
    }
    if active && bits != 0 {
        let mut e = Event::interval(first, samples.len() - 1, Kind::Partial);
        e.error = "capture ended";
        push(&mut events, e)?;
    }
    Ok(events)
}

fn spi(samples: &[u8], c: Config) -> Result<Vec<Event>, String> {
    let mut events = Vec::new();
    let (mut sync, mut bits, mut first, mut byte) = (false, 0, 0, 0u8);
    let rising = matches!(c.spi_mode, 0 | 3);
    for (j, p) in samples.windows(2).enumerate() {
        let i = j + 1;
        let (a, b) = (p[0], p[1]);
        let select = (b & 4 != 0) == c.cs_high;
        if (a ^ b) & 4 != 0 {
            if !select && sync && bits != 0 {
                let mut e = Event::interval(first, i, Kind::Partial);
                e.error = "select released";
                push(&mut events, e)?;
            }
            sync = select;
            bits = 0;
            byte = 0;
            continue;
        }
        if sync && select && (a ^ b) & 2 != 0 && (b & 2 != 0) == rising {
            if bits == 0 {
                first = i;
            }
            byte = (byte << 1) | (b & 1);
            bits += 1;
            if bits == 8 {
                let mut e = Event::interval(first, i, Kind::Data);
                e.value = Some(byte);
                push(&mut events, e)?;
                bits = 0;
                byte = 0;
            }
        }
    }
    if bits != 0 {
        let mut e = Event::interval(first, samples.len() - 1, Kind::Partial);
        e.error = "capture ended";
        push(&mut events, e)?;
    }
    Ok(events)
}

fn uart(samples: &[u8], dt: f64, c: Config) -> Result<Vec<Event>, String> {
    if !(5..=8).contains(&c.bits) || !(1..=2).contains(&c.stops) || c.baud == 0 {
        return Err("Invalid UART word format".into());
    }
    let period = 1. / (dt * f64::from(c.baud));
    if !period.is_finite() || period < 3. {
        return Err("UART needs at least three samples per bit".into());
    }
    let high = |i: usize| (samples[i] & 1 != 0) ^ c.invert;
    let span =
        1 + usize::from(c.bits) + usize::from(c.parity != Parity::None) + usize::from(c.stops);
    let mut result = Vec::new();
    let mut i = 1;
    while i < samples.len() {
        if !high(i - 1) || high(i) {
            i += 1;
            continue;
        }
        let index = |bit: usize| i.saturating_add(((bit as f64 + 0.5) * period).round() as usize);
        if index(0) >= samples.len() || !high(index(0)) && index(span - 1) >= samples.len() {
            let mut e = Event::interval(i, samples.len() - 1, Kind::Partial);
            e.error = "capture ended";
            push(&mut result, e)?;
            break;
        }
        if high(index(0)) {
            i += 1;
            continue;
        }
        let mut byte = 0u8;
        for bit in 0..c.bits {
            if high(index(usize::from(bit) + 1)) {
                byte |= 1 << bit;
            }
        }
        let parity_at = usize::from(c.bits) + 1;
        let mut stop_at = parity_at;
        let mut parity_error = false;
        if c.parity != Parity::None {
            parity_error = high(index(parity_at))
                != ((byte.count_ones() % 2 == 1) ^ (c.parity == Parity::Odd));
            stop_at += 1;
        }
        let stop_error = (stop_at..span).any(|bit| !high(index(bit)));
        let mut e = Event::interval(i, index(span - 1), Kind::Data);
        e.value = Some(byte);
        e.error = match (parity_error, stop_error) {
            (true, true) => "parity + framing",
            (true, false) => "parity",
            (false, true) => "framing",
            _ => "",
        };
        push(&mut result, e)?;
        i = e.end + 1;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decode_sampled_buses_and_keep_error_bytes() {
        let mut bus = vec![3, 2]; // SDA falling while SCL is high
        for (byte, ack) in [(0xa0u8, 0), (0x35, 1)] {
            for bit in (0..8).rev().map(|n| (byte >> n) & 1).chain([ack]) {
                bus.extend([bit, bit | 2, bit]);
            }
        }
        bus.extend([0, 2, 3]);
        let events = decode(&bus, 1e-6, Config::default()).unwrap();
        assert_eq!(events[1].kind, Kind::AddressWrite);
        assert_eq!(
            (events[1].value, events[2].value, events[2].ack),
            (Some(0xa0), Some(0x35), Some(false))
        );
        assert_eq!(events[2].error, "not acknowledged");
        assert_eq!(events.last().unwrap().kind, Kind::Stop);
        for mode in 0..4 {
            let idle = if mode < 2 { 0 } else { 2 };
            let mut s = vec![idle | 4, idle];
            for n in (0..8).rev() {
                let b = (0x96 >> n) & 1;
                let leading = if mode % 2 == 0 { b } else { b ^ 1 };
                let trailing = leading ^ 1;
                s.extend([
                    idle | leading,
                    (idle ^ 2) | leading,
                    (idle ^ 2) | trailing,
                    idle | trailing,
                ]);
            }
            s.push(idle | 4);
            let e = decode(
                &s,
                1e-6,
                Config {
                    protocol: Protocol::Spi,
                    spi_mode: mode,
                    ..Default::default()
                },
            )
            .unwrap();
            assert_eq!(e.len(), 1);
            assert_eq!(e[0].value, Some(0x96));
        }
        let mut s = vec![1; 8];
        for b in [0, 1, 0, 1, 0, 0, 1, 0, 1, 1, 0] {
            s.extend([b; 8]);
        } // A5, incorrect even parity and stop
        let r = decode(
            &s,
            1. / 8000.,
            Config {
                protocol: Protocol::Uart,
                baud: 1000,
                parity: Parity::Even,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!((r[0].value, r[0].error), (Some(0xa5), "parity + framing"));
    }
}
