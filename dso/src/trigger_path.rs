//! Optional edge-filter, hardware hysteresis and trigger holdoff readbacks.
//! The DSOA payload is length-delimited so later fields can be appended.
use std::io::{self, Read, Write};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coupling {
    Dc,
    Ac,
    LowReject,
    HighReject,
}
impl Coupling {
    pub const ALL: [Self; 4] = [Self::Dc, Self::Ac, Self::LowReject, Self::HighReject];
    pub fn token(self) -> &'static str {
        match self {
            Self::Dc => "DC",
            Self::Ac => "AC",
            Self::LowReject => "LFR",
            Self::HighReject => "HFR",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::LowReject => "LF reject",
            Self::HighReject => "HF reject",
            _ => self.token(),
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "DC" => Some(Self::Dc),
            "AC" => Some(Self::Ac),
            "LFR" | "LFREJECT" => Some(Self::LowReject),
            "HFR" | "HFREJECT" => Some(Self::HighReject),
            _ => None,
        }
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    pub coupling: Option<Coupling>,
    pub noise: Option<bool>,
    pub holdoff: Option<f64>,
    pub qualifier: crate::trigger_qualifier::Values,
}
fn interval(s: &str) -> Option<f64> {
    s.parse().ok().filter(|v| (0.0..=10.0).contains(v))
}
impl Settings {
    pub fn query(f: Option<crate::trigger_family::Family>) -> Vec<u8> {
        let mut q = b":TRIG:COUP?;:TRIG:NREJ?;:TRIG:HOLD?;".to_vec();
        q.extend_from_slice(crate::trigger_qualifier::family_query(f));
        q.extend_from_slice(b"*OPC?\n");
        q
    }
    pub fn fields(coupling: &str, noise: &str, time: &str) -> Self {
        Self {
            coupling: Coupling::parse(coupling),
            noise: match noise {
                "1" => Some(true),
                "0" => Some(false),
                _ => None,
            },
            holdoff: interval(time),
            qualifier: Default::default(),
        }
    }
    pub fn from_reply(line: &str) -> Self {
        let fields: Vec<_> = line.trim().split(';').map(str::trim).collect();
        match fields.as_slice() {
            [c, n, t, rest @ .., "1"] => {
                let mut s = Self::fields(c, n, t);
                s.qualifier = crate::trigger_qualifier::Values::parse(rest);
                s
            }
            _ => Self::default(),
        }
    }
    pub fn write(self, w: &mut impl Write) -> io::Result<()> {
        let text = format!(
            "{};{};{}",
            self.coupling.map_or("", Coupling::token),
            self.noise.map_or("", |n| if n { "1" } else { "0" }),
            self.holdoff.map_or_else(String::new, |v| v.to_string())
        );
        let text = text + &self.qualifier.to_wire();
        w.write_all(b"DSOA")?;
        w.write_all(&((8 + text.len()) as u32).to_le_bytes())?;
        w.write_all(text.as_bytes())
    }
    pub fn read(r: &mut impl Read) -> io::Result<Self> {
        let invalid = || {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "Invalid extended trigger settings",
            )
        };
        let mut len = [0; 4];
        r.read_exact(&mut len)?;
        let n = u32::from_le_bytes(len);
        if !(10..=1032).contains(&n) {
            return Err(invalid());
        }
        let mut bytes = vec![0; (n - 8) as usize];
        r.read_exact(&mut bytes)?;
        let mut f = std::str::from_utf8(&bytes)
            .map_err(|_| invalid())?
            .split(';');
        let mut values = Self::fields(
            f.next().ok_or_else(invalid)?,
            f.next().ok_or_else(invalid)?,
            f.next().ok_or_else(invalid)?,
        );
        values.qualifier = crate::trigger_qualifier::Values::parse(&f.collect::<Vec<_>>());
        Ok(values)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn optional_trigger_path_rejects_incomplete_scpi_and_reads_extensible_packet() {
        let s = Settings::from_reply("LFReject;1;2.5e-6;1");
        assert_eq!(
            (s.coupling, s.noise, s.holdoff),
            (Some(Coupling::LowReject), Some(true), Some(2.5e-6))
        );
        let mut bytes = Vec::new();
        s.write(&mut bytes).unwrap();
        assert_eq!(Settings::read(&mut &bytes[4..]).unwrap(), s);
        assert_eq!(Settings::from_reply("1;2.5e-6;1"), Settings::default());
        assert!(Settings::from_reply("DC;1;11;1").holdoff.is_none());
    }
}
