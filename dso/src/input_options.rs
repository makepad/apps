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
}
