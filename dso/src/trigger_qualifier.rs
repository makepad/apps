//! Per-family setup keys in the DHO backend. Unknown or incomplete groups have
//! no controls until their instrument readbacks agree with the active family.
use crate::trigger_family::Family;
pub const WINDOWS: [&str; 3] = ["Enter", "Exit", "Inside"];
pub const STANDARDS: [&str; 2] = ["Pal", "Ntsc"];
pub const SYNCS: [&str; 5] = ["AllLines", "Line", "Odd", "Even", "AllFields"];
pub fn choice(list: &[&'static str], s: &str) -> Option<&'static str> {
    list.iter().copied().find(|v| v.eq_ignore_ascii_case(s))
}
pub fn next(list: &[&'static str], s: &str) -> &'static str {
    list[(list.iter().position(|n| *n == s).unwrap_or(0) + 1) % list.len()]
}
pub fn sync_label(s: &str) -> &str {
    match s {
        "AllLines" => "All lines",
        "Line" => "Selected line",
        "Odd" => "Odd field",
        "Even" => "Even field",
        "AllFields" => "All fields",
        s => s,
    }
}
pub const EDGES: [&str; 3] = ["Rise", "Fall", "Either"];
pub const ANALOG: [&str; 4] = ["CHAN1", "CHAN2", "CHAN3", "CHAN4"];
const REF: [&str; 10] = ["R1", "R2", "R3", "R4", "R5", "R6", "R7", "R8", "R9", "R10"];
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Secondary {
    pub source: &'static str,
    pub slope: &'static str,
    pub volts: f64,
}
impl Secondary {
    fn parse(src: &str, slope: &str, v: &str) -> Option<Self> {
        Some(Self {
            source: choice(&ANALOG, src).or_else(|| choice(&REF, src))?,
            slope: choice(&EDGES, slope)?,
            volts: voltage(v)?,
        })
    }
}
fn voltage(s: &str) -> Option<f64> {
    s.parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && (*v as f32).is_finite())
}
pub const BIT_NAMES: [&str; 5] = ["H", "L", "X", "R", "F"];
pub fn bit_label(i: u8) -> &'static str {
    ["High", "Low", "Ignore", "Rise", "Fall"][i as usize]
}
fn parse_four<T>(s: &str, parse: impl Fn(&str) -> Option<T>) -> Option<[T; 4]> {
    let mut fields = s.split_ascii_whitespace();
    let values = [
        parse(fields.next()?)?,
        parse(fields.next()?)?,
        parse(fields.next()?)?,
        parse(fields.next()?)?,
    ];
    fields.next().is_none().then_some(values)
}
fn bits(s: &str) -> Option<[u8; 4]> {
    parse_four(s, |v| {
        BIT_NAMES
            .iter()
            .position(|b| b.eq_ignore_ascii_case(v))
            .map(|i| i as u8)
    })
}
fn bits_text(b: [u8; 4]) -> String {
    b.map(|i| BIT_NAMES[i as usize]).join(" ")
}
fn levels_text(v: [f64; 4]) -> String {
    v.map(|n| n.to_string()).join(" ")
}
pub fn family_query(f: Option<Family>) -> &'static [u8] {
    match f {
        Some(Family::Pattern|Family::Duration)=>b":TRIG:MODE?;:SYST:GET? pat;:SYST:GET? pat_levels;",
        Some(Family::Delay)=>b":TRIG:MODE?;:TRIG:SOUR2?;:SYST:GET? trig_slope2;:SYST:GET? trig_level2;",
        Some(Family::SetupHold)=>b":TRIG:MODE?;:TRIG:SOUR2?;:SYST:GET? trig_slope2;:SYST:GET? trig_level2;:SYST:GET? setup;:SYST:GET? hold;",
        Some(Family::Window) => b":TRIG:MODE?;:SYST:GET? win_mode;",
        Some(Family::NthEdge) => b":TRIG:MODE?;:SYST:GET? nth_n;:SYST:GET? nth_idle;",
        Some(Family::Video) => {
            b":TRIG:MODE?;:SYST:GET? video_std;:SYST:GET? video_sync;:SYST:GET? video_line;"
        }
        _ => b"",
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Values {
    #[default]
    None,
    Pattern(Family, [u8; 4], [f64; 4]),
    Delay(Secondary),
    SetupHold(Secondary, f64, f64),
    Window(&'static str),
    Nth(u16, f64),
    Video(&'static str, &'static str, u16),
}
impl Values {
    pub fn parse(fields: &[&str]) -> Self {
        let data = || {
            Some(match fields {
                [f @ ("PATT" | "DUR"), b, v] => {
                    Self::Pattern(Family::parse(f)?, bits(b)?, parse_four(v, voltage)?)
                }
                ["DEL", src, slope, v] => Self::Delay(Secondary::parse(src, slope, v)?),
                ["SET", src, slope, v, setup, hold] => {
                    Self::SetupHold(Secondary::parse(src, slope, v)?, time(setup)?, time(hold)?)
                }
                ["WIND", mode] => Self::Window(choice(&WINDOWS, mode)?),
                ["NEDG", n, idle] => Self::Nth(count(n)?, time(idle)?),
                ["VID", standard, sync, line] => Self::Video(
                    choice(&STANDARDS, standard)?,
                    choice(&SYNCS, sync)?,
                    count(line)?,
                ),
                _ => return None,
            })
        };
        data().unwrap_or_default()
    }
    pub fn to_wire(self) -> String {
        match self {
            Self::None => String::new(),
            Self::Pattern(f, b, v) => format!(";{};{};{}", f.token(), bits_text(b), levels_text(v)),
            Self::Delay(b) => format!(";DEL;{};{};{}", b.source, b.slope, b.volts),
            Self::SetupHold(b, s, h) => {
                format!(";SET;{};{};{};{s};{h}", b.source, b.slope, b.volts)
            }
            Self::Window(v) => format!(";WIND;{v}"),
            Self::Nth(n, t) => format!(";NEDG;{n};{t}"),
            Self::Video(std, sync, n) => format!(";VID;{std};{sync};{n}"),
        }
    }
}
fn count(s: &str) -> Option<u16> {
    s.parse::<u16>().ok().filter(|v| *v != 0)
}
fn time(s: &str) -> Option<f64> {
    s.parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v >= 0. && (*v as f32).is_finite())
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    BitAt(u8, u8),
    LevelAt(u8, f64),
    Pattern([u8; 4]),
    Levels([f64; 4]),
    Source2(&'static str),
    Slope2(&'static str),
    Level2(f64),
    Setup(f64),
    Hold(f64),
    Window(&'static str),
    Nth(u16),
    Idle(f64),
    Standard(&'static str),
    Sync(&'static str),
    Line(u16),
}
const BIT_KEYS: [&str; 4] = ["pat_ch1", "pat_ch2", "pat_ch3", "pat_ch4"];
const LEVEL_KEYS: [&str; 4] = [
    "pat_level_ch1",
    "pat_level_ch2",
    "pat_level_ch3",
    "pat_level_ch4",
];
impl Change {
    pub fn addressed(self) -> bool {
        matches!(self, Self::BitAt(..) | Self::LevelAt(..))
    }

    pub fn pair(self) -> (&'static str, String) {
        match self {
            Self::BitAt(i, bit) => (BIT_KEYS[i as usize], BIT_NAMES[bit as usize].into()),
            Self::LevelAt(i, v) => (LEVEL_KEYS[i as usize], v.to_string()),
            Self::Pattern(b) => ("pat", bits_text(b)),
            Self::Levels(v) => ("pat_levels", levels_text(v)),
            Self::Source2(s) => ("source_b", s.into()),
            Self::Slope2(s) => ("trig_slope2", s.into()),
            Self::Level2(v) => ("trig_level2", v.to_string()),
            Self::Setup(t) => ("setup", t.to_string()),
            Self::Hold(t) => ("hold", t.to_string()),
            Self::Window(m) => ("win_mode", m.into()),
            Self::Nth(n) => ("nth_n", n.to_string()),
            Self::Idle(t) => ("nth_idle", t.to_string()),
            Self::Standard(s) => ("video_std", s.into()),
            Self::Sync(s) => ("video_sync", s.into()),
            Self::Line(n) => ("video_line", n.to_string()),
        }
    }
    pub fn parse(key: &str, v: &str) -> Option<Self> {
        if let Some(i) = BIT_KEYS.iter().position(|s| *s == key) {
            return Some(Self::BitAt(
                i as u8,
                BIT_NAMES.iter().position(|s| s.eq_ignore_ascii_case(v))? as u8,
            ));
        }
        if let Some(i) = LEVEL_KEYS.iter().position(|s| *s == key) {
            return Some(Self::LevelAt(i as u8, voltage(v)?));
        }
        Some(match key {
            "pat" => Self::Pattern(bits(v)?),
            "pat_levels" => Self::Levels(parse_four(v, voltage)?),
            "source_b" => Self::Source2(choice(&ANALOG, v)?),
            "trig_slope2" => Self::Slope2(choice(&EDGES, v)?),
            "trig_level2" => Self::Level2(voltage(v)?),
            "setup" => Self::Setup(time(v)?),
            "hold" => Self::Hold(time(v)?),
            "win_mode" => Self::Window(choice(&WINDOWS, v)?),
            "nth_n" => Self::Nth(count(v)?),
            "nth_idle" => Self::Idle(time(v)?),
            "video_std" => Self::Standard(choice(&STANDARDS, v)?),
            "video_sync" => Self::Sync(choice(&SYNCS, v)?),
            "video_line" => Self::Line(count(v).filter(|n| *n <= 302)?),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optional_fields_round_trip_without_mixing_family_specific_parameters() {
        for tail in [
            "WIND;Inside",
            "NEDG;4;0.00005",
            "VID;Ntsc;Line;22",
            "PATT;H L R X;0.25 -0.5 0 1",
            "DUR;X H L X;0 1 2 3",
            "DEL;CHAN3;Fall;-0.25",
            "SET;CHAN2;Either;0.25;0.00002;0.00001",
        ] {
            let value =
                crate::trigger_path::Settings::from_reply(&format!("LFR;1;0.00002;{tail};1"));
            assert_eq!(value.qualifier.to_wire(), format!(";{tail}"));
            let mut data = Vec::new();
            value.write(&mut data).unwrap();
            assert_eq!(
                crate::trigger_path::Settings::read(&mut &data[4..]).unwrap(),
                value
            );
        }
        for fields in [
            &["NEDG", "0", "0.01"][..],
            &["NEDG", "4", "NaN"],
            &["VID", "Ntsc", "Unknown", "22"],
            &["WIND", "Inside", "1"],
        ] {
            assert_eq!(Values::parse(fields), Values::None);
        }
        assert!(Change::parse("win_mode", "Inside;*RST").is_none());
        assert!(Change::parse("video_line", "303").is_none());
    }
}
