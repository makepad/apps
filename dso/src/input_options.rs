//! Per-input probe and analog bandwidth settings reported by OOS.
use std::io::{self, Read, Write};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bandwidth { Auto, Full, Ground, Megahertz(u16) }

impl Bandwidth {
    pub fn parse(token: &str) -> Option<Self> {
        let token = token.trim().to_ascii_uppercase();
        match token.as_str() {
            "AUTO" => Some(Self::Auto),
            "OFF" | "FULL" => Some(Self::Full),
            "GND" => Some(Self::Ground),
            _ => {
                let token = token.strip_suffix("HZ").unwrap_or(&token);
                let mhz = if let Some(v) = token.strip_suffix('G') { v.parse::<f64>().ok()? * 1000. }
                          else { token.strip_suffix('M')?.parse::<f64>().ok()? };
                (mhz.is_finite() && mhz >= 1. && mhz <= 65535. && mhz.fract() == 0.).then_some(Self::Megahertz(mhz as u16))
            }
        }
    }

    pub fn token(self) -> String {
        match self {
            Self::Auto => "AUTO".into(), Self::Full => "OFF".into(), Self::Ground => "GND".into(),
            Self::Megahertz(mhz) if mhz >= 1000 => format!("{}GHZ", f64::from(mhz) / 1000.),
            Self::Megahertz(mhz) => format!("{mhz}M"),
        }
    }

    pub fn label(self) -> String {
        match self {
            Self::Auto => "Auto".into(), Self::Full => "Full".into(), Self::Ground => "Ground".into(),
            Self::Megahertz(mhz) => format!("{mhz} MHz"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct InputOptions {
    pub probe_ratio: Option<f64>,
    pub bandwidth: Option<Bandwidth>,
}

pub(crate) type All = [InputOptions; 4];

impl InputOptions {
    pub fn probe(value: f64) -> Option<f64> { (value > 0. && value.is_finite() && (value as f32).is_finite() && value as f32 > 0.0).then_some(value) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbeKind { Voltage, Current, Differential }

/// What a probe measures and how much of it one volt at the BNC stands for. The instrument and
/// the DSO6 record know only the ratio ([`Self::ratio`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ProbeType {
    Voltage { ratio: f64 },
    Current { volts_per_amp: f64 },
    Differential { ratio: f64 },
}

impl ProbeKind {
    pub fn name(self) -> &'static str {
        match self { Self::Voltage => "voltage", Self::Current => "current", Self::Differential => "differential" }
    }

    pub fn parse(name: &str) -> Option<Self> {
        [Self::Voltage, Self::Current, Self::Differential].into_iter().find(|k| k.name().eq_ignore_ascii_case(name.trim()))
    }

    /// The common probes: attenuations, or volts per ampere.
    pub fn presets(self) -> &'static [f64] {
        match self {
            Self::Voltage => &[0.1, 1., 5., 10., 20., 50., 100., 500., 1000.],
            Self::Current => &[0.01, 0.1, 1.],
            Self::Differential => &[10., 20., 50., 100., 500.],
        }
    }
}

impl ProbeType {
    /// `value` is an attenuation, or a current probe's volts per ampere: a preset or any other
    /// positive number.
    pub fn new(kind: ProbeKind, value: f64) -> Option<Self> {
        let probe = match kind {
            ProbeKind::Voltage => Self::Voltage { ratio: value },
            ProbeKind::Current => Self::Current { volts_per_amp: value },
            ProbeKind::Differential => Self::Differential { ratio: value },
        };
        InputOptions::probe(value).and(InputOptions::probe(probe.ratio())).map(|_| probe)
    }

    pub fn kind(self) -> ProbeKind {
        match self {
            Self::Voltage { .. } => ProbeKind::Voltage,
            Self::Current { .. } => ProbeKind::Current,
            Self::Differential { .. } => ProbeKind::Differential,
        }
    }

    pub fn value(self) -> f64 {
        match self { Self::Voltage { ratio } | Self::Differential { ratio } => ratio, Self::Current { volts_per_amp } => volts_per_amp }
    }

    /// Volts (or amperes) at the probe's tip per volt at the BNC.
    pub fn ratio(self) -> f64 {
        match self { Self::Voltage { ratio } | Self::Differential { ratio } => ratio, Self::Current { volts_per_amp } => 1. / volts_per_amp }
    }

    pub fn unit(self) -> &'static str {
        if self.kind() == ProbeKind::Current { "A" } else { "V" }
    }

    /// What `volts` at the BNC mean at the probe's tip, in V, mV or uV, or A, mA or uA.
    pub fn format_scaled(self, volts: f64) -> String {
        let value = volts * self.ratio();
        if !value.is_finite() { return format!("-- {}", self.unit()); }
        // The limits are where four digits round up to the next prefix.
        let (scaled, prefix) = match value.abs() {
            v if v == 0. || v >= 0.99995 => (value, ""),
            v if v >= 0.99995e-3 => (value * 1e3, "m"),
            _ => (value * 1e6, "u"),
        };
        let decimals = match scaled.abs() { v if v >= 999.95 => 0, v if v >= 99.995 => 1, v if v >= 9.9995 => 2, _ => 3 };
        format!("{scaled:.decimals$} {prefix}{}", self.unit())
    }
}

// DSO6 is a supplementary settings snapshot alongside negotiated DSO3/5
// records, so it can also describe all four inputs when acquisition is stopped.
#[cfg_attr(makepad_os, allow(dead_code))]
pub(crate) fn write(out: &mut impl Write, options: All) -> io::Result<()> {
    let mut packet = [0u8; 56];
    packet[..4].copy_from_slice(b"DSO6");
    packet[4..8].copy_from_slice(&56u32.to_le_bytes());
    for (i, s) in options.iter().enumerate() {
        let base = 8 + i * 12;
        packet[base..base+8].copy_from_slice(&s.probe_ratio.unwrap_or(0.).to_le_bytes());
        let code = match s.bandwidth {
            None => 0, Some(Bandwidth::Auto) => 1, Some(Bandwidth::Full) => 2,
            Some(Bandwidth::Ground) => 3, Some(Bandwidth::Megahertz(mhz)) => 0x10000 | u32::from(mhz),
        };
        packet[base+8..base+12].copy_from_slice(&code.to_le_bytes());
    }
    out.write_all(&packet)
}

pub(crate) fn read(input: &mut impl Read) -> io::Result<All> {
    let mut data = [0; 52];
    input.read_exact(&mut data)?;
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "Invalid DSO6 analog input settings");
    if data[..4] != 56u32.to_le_bytes() { return Err(invalid()); }
    let mut options = All::default();
    for (slot, chunk) in options.iter_mut().zip(data[4..].chunks_exact(12)) {
        let value = f64::from_le_bytes(chunk[..8].try_into().unwrap());
        slot.probe_ratio = if value == 0. { None } else { Some(InputOptions::probe(value).ok_or_else(invalid)?) };
        slot.bandwidth = match u32::from_le_bytes(chunk[8..12].try_into().unwrap()) {
            0 => None, 1 => Some(Bandwidth::Auto), 2 => Some(Bandwidth::Full), 3 => Some(Bandwidth::Ground),
            code @ 0x10001..=0x1ffff => Some(Bandwidth::Megahertz(code as u16)),
            _ => return Err(invalid()),
        };
    }
    Ok(options)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_confirmed_bandwidths_and_keeps_other_channels_and_unknowns_through_stream() {
        let modes = ["OFF", "20M", "AUTO", "1.5GHZ"].map(|v| Bandwidth::parse(v).unwrap());
        assert_eq!(modes, [Bandwidth::Full, Bandwidth::Megahertz(20), Bandwidth::Auto, Bandwidth::Megahertz(1500)]);
        assert!(Bandwidth::parse("garbage").is_none());
        let mut settings = All::default();
        for (s,v) in settings.iter_mut().zip(modes) { s.bandwidth = Some(v); }
        settings[2].probe_ratio = Some(10.);
        let mut bytes = Vec::new();
        write(&mut bytes,settings).unwrap();
        assert_eq!(read(&mut &bytes[4..]).unwrap(),settings);
        bytes[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(read(&mut &bytes[4..]).is_err());
    }

    #[test]
    fn probes_scale_to_their_unit_and_travel_as_their_ratio() {
        for kind in [ProbeKind::Voltage, ProbeKind::Current, ProbeKind::Differential] {
            assert_eq!(ProbeKind::parse(kind.name()), Some(kind));
            for &value in kind.presets() {
                let probe = ProbeType::new(kind, value).unwrap();
                assert_eq!((probe.kind(), probe.value()), (kind, value));
                let mut settings = All::default();
                settings[1] = InputOptions { probe_ratio: Some(probe.ratio()), bandwidth: Some(Bandwidth::Megahertz(20)) };
                let mut bytes = Vec::new();
                write(&mut bytes, settings).unwrap();
                assert_eq!(bytes.len(), 56);
                assert_eq!(read(&mut &bytes[4..]).unwrap(), settings);
            }
            for bad in [0., -1., f64::NAN, f64::INFINITY] { assert_eq!(ProbeType::new(kind, bad), None); }
        }
        let show = |kind, value, volts| ProbeType::new(kind, value).unwrap().format_scaled(volts);
        assert_eq!(show(ProbeKind::Voltage, 10., 0.5), "5.000 V");
        assert_eq!(show(ProbeKind::Voltage, 1., -0.0125), "-12.50 mV");
        assert_eq!(show(ProbeKind::Voltage, 0.1, 0.0005), "50.00 uV");
        assert_eq!(show(ProbeKind::Voltage, 7.5, 2.), "15.00 V", "any positive ratio");
        assert_eq!(show(ProbeKind::Differential, 500., 0.8), "400.0 V");
        assert_eq!(show(ProbeKind::Current, 0.1, 0.25), "2.500 A");
        assert_eq!(show(ProbeKind::Current, 0.01, 0.00035), "35.00 mA");
        assert_eq!(show(ProbeKind::Current, 1., 0.00002), "20.00 uA");
        assert_eq!(show(ProbeKind::Voltage, 1., 0.99999), "1.000 V", "never 1000 mV");
        assert_eq!(show(ProbeKind::Current, 1., f64::NAN), "-- A");
    }
}
