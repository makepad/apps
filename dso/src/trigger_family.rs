//! The DHO backend programs these analog trigger families in the FPGA.
//! Time-condition and polarity controls are OOS setup keys. Their values in
//! this structure always come from the instrument.
use std::io::{self, Read, Write};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Edge,
    Pulse,
    Runt,
    Timeout,
    Slope,
    Video,
    Pattern,
    Duration,
    Window,
    Delay,
    SetupHold,
    NthEdge,
    Bus,
}

impl Family {
    pub const ALL: [Self; 13] = [
        Self::Edge,
        Self::Pulse,
        Self::Runt,
        Self::Timeout,
        Self::Slope,
        Self::Video,
        Self::Pattern,
        Self::Duration,
        Self::Window,
        Self::Delay,
        Self::SetupHold,
        Self::NthEdge,
        Self::Bus,
    ];
    pub fn token(self) -> &'static str {
        match self {
            Self::Edge => "EDGE",
            Self::Pulse => "PULS",
            Self::Runt => "RUNT",
            Self::Timeout => "TIM",
            Self::Slope => "SLOP",
            Self::Video => "VID",
            Self::Pattern => "PATT",
            Self::Duration => "DUR",
            Self::Window => "WIND",
            Self::Delay => "DEL",
            Self::SetupHold => "SET",
            Self::NthEdge => "NEDG",
            Self::Bus => "BUS",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Edge => "Edge",
            Self::Pulse => "Pulse",
            Self::Runt => "Runt",
            Self::Timeout => "Timeout",
            Self::Slope => "Slope",
            Self::Video => "Video",
            Self::Pattern => "Pattern",
            Self::Duration => "Duration",
            Self::Window => "Window",
            Self::Delay => "Delay",
            Self::SetupHold => "Setup/hold",
            Self::NthEdge => "Nth edge",
            Self::Bus => "Bus",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|m| m.token().eq_ignore_ascii_case(s) || m.name().eq_ignore_ascii_case(s))
    }
    pub fn has_condition(self) -> bool {
        matches!(
            self,
            Self::Pulse | Self::Runt | Self::Slope | Self::Duration | Self::Delay
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Condition {
    Off,
    Greater,
    Less,
    Inside,
    Outside,
}
impl Condition {
    pub const ALL: [Self; 5] = [
        Self::Off,
        Self::Greater,
        Self::Less,
        Self::Inside,
        Self::Outside,
    ];
    pub fn token(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Greater => "Gt",
            Self::Less => "Lt",
            Self::Inside => "In",
            Self::Outside => "Out",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Any width",
            Self::Greater => "Longer than",
            Self::Less => "Shorter than",
            Self::Inside => "Inside range",
            Self::Outside => "Outside range",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|m| m.token().eq_ignore_ascii_case(s))
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Settings {
    pub family: Option<Family>,
    pub condition: Option<Condition>,
    pub positive: Option<bool>,
    pub time: Option<f64>,
    pub upper_time: Option<f64>,
    pub low: Option<f64>,
    pub high: Option<f64>,
}

pub const QUERY:&str=":TRIG:MODE?;:SYST:GET? trig_when;:SYST:GET? trig_pol;:SYST:GET? trig_t1;:SYST:GET? trig_t2;:TRIG:RUNT:LOW?;:TRIG:RUNT:UPP?;";

impl Settings {
    pub fn from_fields(fields: [&str; 7]) -> Self {
        let [family, when, pol, t1, t2, low, high] = fields;
        let number = |s: &str| {
            s.parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && v.abs() < 9e37)
        };
        Self {
            family: Family::parse(family),
            condition: Condition::parse(when),
            positive: match pol {
                "Pos" => Some(true),
                "Neg" => Some(false),
                _ => None,
            },
            time: number(t1).filter(|v| *v >= 0.),
            upper_time: number(t2).filter(|v| *v >= 0.),
            low: number(low),
            high: number(high),
        }
    }
    // DSO8 is negotiated separately. Legacy DSO1–7 frame bytes are untouched.
    pub fn write(self, out: &mut impl Write) -> io::Result<()> {
        out.write_all(b"DSO8")?;
        out.write_all(&44u32.to_le_bytes())?;
        let family = self.family.map_or(0, |f| f as u8 + 1);
        let condition = self.condition.map_or(0, |c| c as u8 + 1);
        out.write_all(&[
            family,
            condition,
            self.positive.map_or(0, |p| if p { 1 } else { 2 }),
            0,
        ])?;
        for n in [self.time, self.upper_time, self.low, self.high] {
            out.write_all(&n.unwrap_or(f64::NAN).to_le_bytes())?;
        }
        Ok(())
    }
    pub fn read(input: &mut impl Read) -> io::Result<Self> {
        let mut data = [0; 40];
        input.read_exact(&mut data)?;
        let invalid = || {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "Invalid instrument settings packet",
            )
        };
        if data[..4] != 44u32.to_le_bytes()
            || data[4] as usize > Family::ALL.len()
            || data[5] as usize > Condition::ALL.len()
            || data[6] > 2
            || data[7] != 0
        {
            return Err(invalid());
        }
        let mut values = [None; 4];
        for (slot, bytes) in values.iter_mut().zip(data[8..].chunks_exact(8)) {
            let v = f64::from_le_bytes(bytes.try_into().unwrap());
            if v.is_infinite() {
                return Err(invalid());
            }
            *slot = v.is_finite().then_some(v);
        }
        let [time, upper_time, low, high] = values;
        if time.is_some_and(|s| s < 0.) || upper_time.is_some_and(|s| s < 0.) {
            return Err(invalid());
        }
        Ok(Self {
            family: data[4].checked_sub(1).map(|i| Family::ALL[i as usize]),
            condition: data[5].checked_sub(1).map(|i| Condition::ALL[i as usize]),
            positive: match data[6] {
                1 => Some(true),
                2 => Some(false),
                _ => None,
            },
            time,
            upper_time,
            low,
            high,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    Qualifier(crate::trigger_qualifier::Change),
    Coupling(crate::trigger_path::Coupling),
    Noise(bool),
    Holdoff(f64),
    Family(Family),
    Condition(Condition),
    Positive(bool),
    Time(f64),
    UpperTime(f64),
    Low(f64),
    High(f64),
}
impl Setting {
    pub fn pair(self) -> (&'static str, String) {
        match self {
            Self::Qualifier(v) => v.pair(),
            Self::Coupling(v) => ("coupling", v.token().into()),
            Self::Noise(v) => ("noise_reject", if v { "1" } else { "0" }.into()),
            Self::Holdoff(v) => ("holdoff", v.to_string()),
            Self::Family(f) => ("family", f.token().into()),
            Self::Condition(c) => ("condition", c.token().into()),
            Self::Positive(p) => ("polarity", if p { "Pos" } else { "Neg" }.into()),
            Self::Time(v) => ("time", v.to_string()),
            Self::UpperTime(v) => ("upper_time", v.to_string()),
            Self::Low(v) => ("low", v.to_string()),
            Self::High(v) => ("high", v.to_string()),
        }
    }
    pub fn parse(key: &str, val: &str) -> Option<Self> {
        let num = || {
            val.parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && (*v as f32).is_finite())
        };
        Some(match key {
            "coupling" => Self::Coupling(crate::trigger_path::Coupling::parse(val)?),
            "noise_reject" => Self::Noise(match val {
                "1" | "true" => true,
                "0" | "false" => false,
                _ => return None,
            }),
            "holdoff" => Self::Holdoff(num().filter(|v| (0.0..=10.0).contains(v))?),
            "family" => Self::Family(Family::parse(val).filter(|f| *f != Family::Bus)?),
            "condition" => Self::Condition(Condition::parse(val)?),
            "polarity" => Self::Positive(match val {
                "Pos" => true,
                "Neg" => false,
                _ => return None,
            }),
            "time" => Self::Time(num().filter(|v| *v >= 0.)?),
            "upper_time" => Self::UpperTime(num().filter(|v| *v >= 0.)?),
            "low" => Self::Low(num()?),
            "high" => Self::High(num()?),
            other => Self::Qualifier(crate::trigger_qualifier::Change::parse(other, val)?),
        })
    }
    pub fn scpi(self) -> String {
        let (key, val) = self.pair();
        if let Self::Qualifier(crate::trigger_qualifier::Change::Source2(src)) = self {
            return format!(":TRIG:SOUR2 {src};");
        }
        if matches!(self, Self::Qualifier(_)) {
            return format!(":SYST:SET {key} = {val};");
        }
        let cmd = match key {
            "coupling" => ":TRIG:COUP ",
            "noise_reject" => ":TRIG:NREJ ",
            "holdoff" => ":TRIG:HOLD ",
            "family" => ":TRIG:MODE ",
            "condition" => ":SYST:SET trig_when = ",
            "polarity" => ":SYST:SET trig_pol = ",
            "time" => ":SYST:SET trig_t1 = ",
            "upper_time" => ":SYST:SET trig_t2 = ",
            "low" => ":TRIG:RUNT:LOW ",
            "high" => ":TRIG:RUNT:UPP ",
            _ => unreachable!(),
        };
        format!("{cmd}{val};")
    }
}
