//! One bus as the user set it up: a protocol, where its pins come from and its settings.
pub use crate::protocols::{DecodeResult, Detail, Event, PinSource, Protocol, SampledBus, MAX_PARAMS, MAX_PINS};
use crate::protocols::{Params, PinSpec};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
    pub protocol: Protocol,
    /// In the order of the protocol's pins. The rest are unassigned.
    pub pins: [PinSource; MAX_PINS],
    /// In the order of the protocol's settings.
    pub params: Params,
}
impl Default for Config {
    fn default() -> Self {
        Self::new(Protocol::default())
    }
}
impl Config {
    pub fn new(protocol: Protocol) -> Self {
        let spec = protocol.spec();
        Self {
            protocol,
            pins: std::array::from_fn(|i| spec.pins.get(i).map_or(PinSource::Unassigned, |p| p.default)),
            params: std::array::from_fn(|i| spec.params.get(i).map_or(0, |p| p.default)),
        }
    }
    /// The protocol's pins with their sources.
    pub fn pins(&self) -> impl Iterator<Item = (&'static PinSpec, PinSource)> + '_ {
        self.protocol.spec().pins.iter().zip(self.pins)
    }
    pub fn uses_logic(&self) -> bool {
        self.pins.iter().any(|p| p.is_logic())
    }
    pub fn uses_analog(&self) -> bool {
        self.pins.iter().any(|p| p.level().is_some())
    }
    fn slot(&self, key: &str) -> Option<usize> {
        self.protocol.spec().params.iter().position(|p| p.key == key)
    }
    /// A setting by its key. Zero for one the protocol does not have.
    pub fn param(&self, key: &str) -> u32 {
        self.slot(key).map_or(0, |i| self.params[i])
    }
    pub fn set(&mut self, key: &str, value: u32) -> Result<(), String> {
        let i = self.slot(key).ok_or_else(|| format!("{} has no setting {key}", self.protocol.name()))?;
        if !self.protocol.spec().params[i].allows(value) {
            return Err(format!("{value} is not a {key} setting of {}", self.protocol.name()));
        }
        self.params[i] = value;
        Ok(())
    }
    pub fn input_label(&self) -> String {
        let pins = self.pins().filter(|(_, source)| source.assigned());
        pins.map(|(pin, source)| format!("{} {}", pin.name, source.label())).collect::<Vec<_>>().join(" · ")
    }
    /// The settings, and the comparator levels of the analog pins.
    pub fn settings_label(&self) -> String {
        let params = self.protocol.spec().params.iter().zip(self.params).map(|(p, v)| p.text(v));
        let levels = self.pins().filter_map(|(pin, source)| source.level().map(|(t, h)| format!("{} {t} V hysteresis {h} V", pin.name)));
        params.chain(levels).collect::<Vec<_>>().join(" · ")
    }
}

pub fn decode(bus: &SampledBus, c: &Config) -> Result<DecodeResult, String> {
    if bus.len() < 2 || !bus.dt.is_finite() || bus.dt <= 0. {
        return Err("A calibrated record with at least two samples is required".into());
    }
    if let Some((pin, _)) = c.pins().enumerate().find(|(i, (pin, _))| pin.required && !bus.has(*i)).map(|(_, p)| p) {
        return Err(format!("Choose an input for {}", pin.name));
    }
    let mut out = DecodeResult::default();
    (c.protocol.spec().decode)(bus, &c.params, &mut out)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocols::Kind;
    /// The first three pins as bits of each sample.
    fn sampled(levels: &[u16], dt: f64, c: Config) -> Vec<Event> {
        let assigned = (0..MAX_PINS).filter(|i| c.pins[*i].assigned()).fold(0, |m, i| m | 1 << i);
        decode(&SampledBus { t0: 0., dt, levels: levels.to_vec(), assigned, differential: 0 }, &c).unwrap().events
    }
    #[test]
    fn decode_sampled_buses_and_keep_error_bytes() {
        let mut bus = vec![3, 2]; // SDA falling while SCL is high
        for (byte, ack) in [(0xa0u16, 0), (0x35, 1)] {
            for bit in (0..8).rev().map(|n| (byte >> n) & 1).chain([ack]) {
                bus.extend([bit, bit | 2, bit]);
            }
        }
        bus.extend([0, 2, 3]);
        let events = sampled(&bus, 1e-6, Config::default());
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
            let mut c = Config::new(Protocol::Spi);
            c.set("mode", mode).unwrap();
            let e = sampled(&s, 1e-6, c);
            assert_eq!(e.len(), 1);
            assert_eq!(e[0].value, Some(0x96));
        }
        let mut s = vec![1; 8];
        for b in [0, 1, 0, 1, 0, 0, 1, 0, 1, 1, 0] {
            s.extend([b; 8]);
        } // A5, incorrect even parity and stop
        let mut c = Config::new(Protocol::Uart);
        c.set("baud", 1000).unwrap();
        c.set("parity", 1).unwrap();
        let r = sampled(&s, 1. / 8000., c);
        assert_eq!((r[0].value, r[0].error), (Some(0xa5), "parity + framing"));
    }
}
