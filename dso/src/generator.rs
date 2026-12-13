//! DHO924S generator settings. The voltage convention is Vpp into high impedance.
//! The instrument does not report the external load.
use std::io::{self, Read, Write};

pub const QUERY: &[u8] = b":SOUR1:OUTP?;:SOUR1:FUNC?;:SOUR1:FREQ?;:SOUR1:VOLT?;:SOUR1:VOLT:OFFS?;:SOUR1:FUNC:SQU:DUTY?;:SOUR1:FUNC:RAMP:SYMM?;*IDN?\n";
pub const OUTPUT_QUERY: &[u8] = b":SOUR1:OUTP?;*IDN?\n";
pub const WAVES: [(&str, &str); 7] = [
    ("SIN", "Sine"),
    ("SQU", "Square"),
    ("RAMP", "Ramp"),
    ("PULS", "Pulse"),
    ("NOIS", "Noise"),
    ("DC", "DC"),
    ("ARB", "Arbitrary"),
];

fn number(s: &str) -> Option<f64> {
    s.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}
fn flag(s: &str) -> Option<bool> {
    match s {
        "1" | "true" => Some(true),
        "0" | "false" => Some(false),
        _ => None,
    }
}
fn strip_identity(line: &str) -> Option<&str> {
    let (fields, id) = line.trim().rsplit_once(';')?;
    id.starts_with("OOS,DHO924S,").then_some(fields)
}
pub fn output_reply(line: &str) -> Option<bool> {
    flag(strip_identity(line)?)
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub on: bool,
    pub wave: usize,
    pub hz: f64,
    pub vpp: f64,
    pub offset: f64,
    pub duty: f64,
    pub symmetry: f64,
}
impl Settings {
    fn parse(s: &str) -> Option<Self> {
        let mut f = s.split(';');
        let on = flag(f.next()?)?;
        let token = f.next()?;
        let wave = WAVES.iter().position(|(t, _)| *t == token)?;
        let hz = number(f.next()?).filter(|v| *v > 0.)?;
        let vpp = number(f.next()?).filter(|v| *v >= 0.)?;
        let offset = number(f.next()?)?;
        let duty = number(f.next()?).filter(|v| (0.0..=100.).contains(v))?;
        let symmetry = number(f.next()?).filter(|v| (0.0..=100.).contains(v))?;
        f.next().is_none().then_some(Self {
            on,
            wave,
            hz,
            vpp,
            offset,
            duty,
            symmetry,
        })
    }
    pub fn from_reply(s: &str) -> Option<Self> {
        Self::parse(strip_identity(s)?)
    }
}
#[cfg_attr(makepad_os, allow(dead_code))]
pub fn write(w: &mut impl Write, settings: Option<Settings>) -> io::Result<()> {
    let s = settings.map_or_else(String::new, |s| {
        format!(
            "{};{};{};{};{};{};{}",
            u8::from(s.on),
            WAVES[s.wave].0,
            s.hz,
            s.vpp,
            s.offset,
            s.duty,
            s.symmetry
        )
    });
    w.write_all(b"DSOB")?;
    w.write_all(&(8 + s.len() as u32).to_le_bytes())?;
    w.write_all(s.as_bytes())
}
pub fn read(r: &mut impl Read) -> io::Result<Option<Settings>> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "Invalid generator settings");
    let mut len = [0; 4];
    r.read_exact(&mut len)?;
    let n = u32::from_le_bytes(len);
    if n == 8 {
        return Ok(None);
    }
    if !(9..=1032).contains(&n) {
        return Err(invalid());
    }
    let mut buf = vec![0; (n - 8) as usize];
    r.read_exact(&mut buf)?;
    Settings::parse(std::str::from_utf8(&buf).map_err(|_| invalid())?)
        .map(Some)
        .ok_or_else(invalid)
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    Output(bool),
    Wave(usize),
    Hz(f64),
    Vpp(f64),
    Offset(f64),
    Duty(f64),
    Symmetry(f64),
}
impl Change {
    pub fn parse(k: &str, v: &str) -> Option<Self> {
        Some(match k {
            "output" => Self::Output(flag(v)?),
            "wave" => Self::Wave(
                WAVES
                    .iter()
                    .position(|(t, n)| t.eq_ignore_ascii_case(v) || n.eq_ignore_ascii_case(v))?,
            ),
            "frequency" => Self::Hz(number(v).filter(|x| *x > 0.)?),
            "amplitude" => Self::Vpp(number(v).filter(|x| *x >= 0.)?),
            "offset" => Self::Offset(number(v)?),
            "duty" => Self::Duty(number(v).filter(|x| (5.0..=95.).contains(x))?),
            "symmetry" => Self::Symmetry(number(v).filter(|x| (0.0..=100.).contains(x))?),
            _ => return None,
        })
    }
    pub fn field(self) -> (&'static str, &'static str, String) {
        match self {
            Self::Output(v) => ("output", "OUTP", u8::from(v).to_string()),
            Self::Wave(i) => ("wave", "FUNC", WAVES[i].0.into()),
            Self::Hz(v) => ("frequency", "FREQ", v.to_string()),
            Self::Vpp(v) => ("amplitude", "VOLT", v.to_string()),
            Self::Offset(v) => ("offset", "VOLT:OFFS", v.to_string()),
            Self::Duty(v) => ("duty", "FUNC:SQU:DUTY", v.to_string()),
            Self::Symmetry(v) => ("symmetry", "FUNC:RAMP:SYMM", v.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn generator_requires_confirmed_fields_and_negotiates_missing_readback() {
        let s = Settings::from_reply("0;SIN;1000;1;-0.25;50;75;OOS,DHO924S,fixture,1").unwrap();
        for v in [Some(s), None] {
            let mut b = Vec::new();
            write(&mut b, v).unwrap();
            assert_eq!(&b[..4], b"DSOB");
            assert_eq!(read(&mut &b[4..]).unwrap(), v);
        }
        assert_eq!(output_reply("1;OOS,DHO924S,id,1"), Some(true));
        assert_eq!(output_reply("OOS,DHO924S,id,1"), None);
        assert!(Settings::from_reply("0;SIN;1000;NaN;0;50;50;OOS,DHO924S,id,1").is_none());
        assert!(Change::parse("amplitude", "inf").is_none());
        assert!(Change::parse("wave", "SIN;:RUN").is_none());
    }
}
