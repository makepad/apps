//! What MicroDuck's remote in a browser and the Duck app say to each other.
//!
//! The browser sends one [`Command`] per line on `LINES`. The Duck app sends [`Reply`] lines there,
//! the newest [`Telemetry`] with the newest picture on `LIVE`, and a [`Map`] on [`MAPS`].
#![forbid(unsafe_code)]

use makepad_strict_json::{parse, Value};
use std::fmt::Write;

mod map;
pub use map::Map;

/// The channel of the maps, each sent once and in order.
pub const MAPS: u8 = 3;
/// The socket's name in the page's address: `/ws/duck`.
pub const SOCKET: &str = "duck";
/// A drive command holds for this long. The remote repeats it well within that time.
pub const DEADMAN_MS: u64 = 500;
/// How often the remote repeats what the sticks say.
pub const STICK_MS: u64 = 50;
pub const SERVOS: usize = 15;
/// The longest text to say or ask, in characters.
pub const MAX_TEXT: usize = 400;
/// A goal further than this from the map's origin is no place the duck can know, in metres.
pub const MAX_GOAL_M: f32 = 100.0;
/// How far the head turns either way, as `[pitch, yaw, roll]` in radians.
pub const HEAD_LIMITS: [f32; 3] = [30.0 * RAD, 50.0 * RAD, 25.0 * RAD];
const RAD: f32 = std::f32::consts::PI / 180.0;

/// An enum that travels by name. Its first item is the default.
macro_rules! words {
    ($(#[$doc:meta])* $name:ident { $(#[$first_doc:meta])* $first:ident = $first_word:literal $(, $(#[$item_doc:meta])* $item:ident = $word:literal)* $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub enum $name { $(#[$first_doc])* #[default] $first, $($(#[$item_doc])* $item),* }

        impl $name {
            pub const ALL: &'static [Self] = &[Self::$first, $(Self::$item),*];

            pub fn word(self) -> &'static str {
                match self { Self::$first => $first_word, $(Self::$item => $word),* }
            }

            pub fn parse(word: &str) -> Option<Self> {
                match word { $first_word => Some(Self::$first), $($word => Some(Self::$item),)* _ => None }
            }
        }
    };
}

words!(/// How the duck should be.
    Stance { Stand = "stand", Sit = "sit",
        /// The motors let go.
        Relax = "relax",
        /// The motors hold again.
        Wake = "wake" });

words!(/// A feeling or a gesture.
    Emote { Quack = "quack", Wave = "wave", Happy = "happy", Curious = "curious", Nod = "nod", Shake = "shake" });

words!(/// What the duck does by itself while nobody asks anything of it.
    Idle { HeadOnly = "head", Full = "full", Still = "still" });

words!(/// What the lights of a room, or all of them, do.
    Switch { Toggle = "toggle", On = "on", Off = "off" });

words!(/// Which duck the sticks reach.
    Link { Off = "off", Sim = "sim", Live = "live",
        /// The robot was there and is looked for.
        Lost = "lost" });

/// What a remote asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// The sticks: forward, left and the turn to the left, each as a share (-1 to 1) of the top
    /// speed, which only the host knows.
    Drive([f32; 3]),
    /// Where the head looks: pitch, yaw and roll in radians.
    Head([f32; 3]),
    /// How far the beak is open, 0 to 1.
    Beak(f32),
    Lamp([u8; 3]),
    Stance(Stance),
    Emote(Emote),
    Estop,
    Say(String),
    Ask(String),
    /// The lights of a room; no room is the whole house.
    Hue { room: Option<String>, switch: Switch },
    Scene(String),
    /// A place on the map, in metres.
    Goto([f32; 2]),
    Idle(Idle),
    /// Answered at once with the same number, which tells how long a line takes.
    Ping(u32),
}

/// Why a line is no command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Json(&'static str),
    /// Not one object with a known `t`.
    Unknown,
    /// A field is missing, of another kind, or not one of this command's.
    Field,
}

/// The fields of one object, which must all be used.
struct Fields<'a> { pairs: &'a [(String, Value)], used: usize }

impl<'a> Fields<'a> {
    fn get(&mut self, name: &str) -> Result<&'a Value, Refusal> {
        let (_, value) = self.pairs.iter().find(|(key, _)| key == name).ok_or(Refusal::Field)?;
        self.used += 1;
        Ok(value)
    }

    fn number(&mut self, name: &str, limit: f32) -> Result<f32, Refusal> {
        number(self.get(name)?).map(|value| value.clamp(-limit, limit)).ok_or(Refusal::Field)
    }

    fn word<T>(&mut self, name: &str, parse: fn(&str) -> Option<T>) -> Result<T, Refusal> {
        self.get(name)?.as_str().and_then(parse).ok_or(Refusal::Field)
    }

    fn text(&mut self, name: &str) -> Result<String, Refusal> {
        let text = self.get(name)?.as_str().ok_or(Refusal::Field)?.trim();
        let fits = !text.is_empty() && text.chars().count() <= MAX_TEXT && !text.chars().any(|c| c.is_control() && c != '\n');
        fits.then(|| text.into()).ok_or(Refusal::Field)
    }
}

fn number(value: &Value) -> Option<f32> {
    match value {
        Value::Int(value) => Some(*value as f32),
        Value::F64(value) => Some(*value as f32).filter(|value| value.is_finite()),
        _ => None,
    }
}

/// Exactly `N` finite numbers.
fn numbers<const N: usize>(value: &Value) -> Option<[f32; N]> {
    let items = value.as_arr().filter(|items| items.len() == N)?;
    let mut out = [0.0; N];
    for (out, item) in out.iter_mut().zip(items) { *out = number(item)?; }
    Some(out)
}

impl Command {
    /// Reads one line. Numbers out of range are brought into it; anything else that is not exactly a command is refused.
    pub fn parse(line: &[u8]) -> Result<Self, Refusal> {
        let Value::Obj(pairs) = parse(line).map_err(Refusal::Json)? else { return Err(Refusal::Unknown) };
        let mut fields = Fields { pairs: &pairs, used: 0 };
        let kind = fields.get("t").ok().and_then(Value::as_str).ok_or(Refusal::Unknown)?;
        let command = match kind {
            "drive" => Self::Drive([fields.number("x", 1.0)?, fields.number("y", 1.0)?, fields.number("w", 1.0)?]),
            "head" => Self::Head([fields.number("pitch", HEAD_LIMITS[0])?, fields.number("yaw", HEAD_LIMITS[1])?, fields.number("roll", HEAD_LIMITS[2])?]),
            "beak" => Self::Beak(fields.number("open", 1.0)?.max(0.0)),
            "lamp" => {
                let rgb = fields.get("rgb")?;
                Self::Lamp(numbers::<3>(rgb).ok_or(Refusal::Field)?.map(|value| value.clamp(0.0, 255.0).round() as u8))
            }
            "stance" => Self::Stance(fields.word("to", Stance::parse)?),
            "emote" => Self::Emote(fields.word("is", Emote::parse)?),
            "estop" => Self::Estop,
            "say" => Self::Say(fields.text("text")?),
            "ask" => Self::Ask(fields.text("text")?),
            "hue" => match fields.get("scene") {
                Ok(_) => Self::Scene({ fields.used -= 1; fields.text("scene")? }),
                Err(_) => Self::Hue {
                    switch: fields.word("to", Switch::parse)?,
                    room: if pairs.iter().any(|(key, _)| key == "room") { Some(fields.text("room")?) } else { None },
                },
            },
            "goto" => Self::Goto([fields.number("x", MAX_GOAL_M)?, fields.number("y", MAX_GOAL_M)?]),
            "idle_toggle" => Self::Idle(fields.word("to", Idle::parse)?),
            "ping" => Self::Ping(fields.get("id")?.as_u64().and_then(|id| id.try_into().ok()).ok_or(Refusal::Field)?),
            _ => return Err(Refusal::Unknown),
        };
        if fields.used != pairs.len() { return Err(Refusal::Field); }
        Ok(command)
    }

    pub fn line(&self) -> String {
        let mut out = Object::new();
        match self {
            Self::Drive([x, y, w]) => out.word("t", "drive").number("x", *x).number("y", *y).number("w", *w),
            Self::Head([pitch, yaw, roll]) => out.word("t", "head").number("pitch", *pitch).number("yaw", *yaw).number("roll", *roll),
            Self::Beak(open) => out.word("t", "beak").number("open", *open),
            Self::Lamp(rgb) => out.word("t", "lamp").numbers("rgb", &rgb.map(f32::from)),
            Self::Stance(to) => out.word("t", "stance").word("to", to.word()),
            Self::Emote(is) => out.word("t", "emote").word("is", is.word()),
            Self::Estop => out.word("t", "estop"),
            Self::Say(text) => out.word("t", "say").word("text", text),
            Self::Ask(text) => out.word("t", "ask").word("text", text),
            Self::Hue { room: None, switch } => out.word("t", "hue").word("to", switch.word()),
            Self::Hue { room: Some(room), switch } => out.word("t", "hue").word("to", switch.word()).word("room", room),
            Self::Scene(name) => out.word("t", "hue").word("scene", name),
            Self::Goto([x, y]) => out.word("t", "goto").number("x", *x).number("y", *y),
            Self::Idle(to) => out.word("t", "idle_toggle").word("to", to.word()),
            Self::Ping(id) => out.word("t", "ping").whole("id", *id as i64),
        };
        out.end()
    }
}

/// Writes one JSON object.
struct Object(String);

impl Object {
    fn new() -> Self { Self("{".into()) }

    fn key(&mut self, name: &str) {
        if self.0.len() > 1 { self.0.push(','); }
        let _ = write!(self.0, "\"{name}\":");
    }

    fn value(&mut self, name: &str, value: &Value) -> &mut Self {
        self.key(name);
        value.write_into(&mut self.0);
        self
    }

    fn word(&mut self, name: &str, word: &str) -> &mut Self { self.value(name, &Value::Str(word.into())) }

    fn whole(&mut self, name: &str, value: i64) -> &mut Self { self.value(name, &Value::Int(value)) }

    fn number(&mut self, name: &str, value: f32) -> &mut Self {
        self.key(name);
        self.push(value);
        self
    }

    fn numbers(&mut self, name: &str, values: &[f32]) -> &mut Self {
        self.key(name);
        self.list(values);
        self
    }

    /// Nothing at all for `None`.
    fn maybe(&mut self, name: &str, values: Option<&[f32]>) -> &mut Self {
        if let Some(values) = values { self.numbers(name, values); }
        self
    }

    fn list(&mut self, values: &[f32]) {
        self.0.push('[');
        for (i, value) in values.iter().enumerate() {
            if i > 0 { self.0.push(','); }
            self.push(*value);
        }
        self.0.push(']');
    }

    /// Four decimals: a tenth of a millimetre, or of a milliradian.
    fn push(&mut self, value: f32) {
        let value = if value.is_finite() { (value as f64 * 1e4).round() / 1e4 } else { 0.0 };
        let _ = write!(self.0, "{}", if value == 0.0 { 0.0 } else { value });
    }

    fn end(mut self) -> String {
        self.0.push('}');
        self.0
    }
}

/// How the duck is, twenty times a second.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Telemetry {
    pub link: Link,
    /// Whether the sticks reach the duck.
    pub can_drive: bool,
    /// The emergency stop holds the motors.
    pub stopped: bool,
    /// What the duck does, as the app words it.
    pub mode: String,
    /// What is wrong, or what was refused.
    pub note: String,
    pub battery_pct: Option<f32>,
    pub volts: Option<f32>,
    pub soc_c: Option<f32>,
    /// The velocity asked of the walking policy: forward and left in m/s, the turn in rad/s.
    pub velocity: [f32; 3],
    /// The velocity of full sticks.
    pub top: [f32; 3],
    /// Roll and pitch of the head and of the body, in radians.
    pub head_lean: Option<[f32; 2]>,
    pub body_lean: Option<[f32; 2]>,
    /// Angle in degrees and temperature in °C of each servo; 0 °C is not known.
    pub servos: [[f32; 2]; SERVOS],
    /// Where the duck is on the map, and its heading.
    pub pose: Option<[f32; 3]>,
    pub goal: Option<[f32; 2]>,
    pub idle: Idle,
}

impl Telemetry {
    /// The hottest servo and its temperature.
    pub fn hottest(&self) -> Option<(usize, f32)> {
        self.servos.iter().map(|servo| servo[1]).enumerate().filter(|(_, temp)| *temp > 0.0).max_by(|a, b| a.1.total_cmp(&b.1))
    }

    pub fn json(&self) -> String {
        let mut out = Object::new();
        out.word("link", self.link.word());
        out.value("drive", &Value::Bool(self.can_drive)).value("stopped", &Value::Bool(self.stopped));
        out.word("mode", &self.mode).word("note", &self.note).word("idle", self.idle.word());
        out.maybe("battery", self.battery_pct.as_ref().map(std::slice::from_ref)).maybe("volts", self.volts.as_ref().map(std::slice::from_ref));
        out.maybe("soc", self.soc_c.as_ref().map(std::slice::from_ref));
        out.numbers("velocity", &self.velocity).numbers("top", &self.top);
        out.maybe("head", self.head_lean.as_ref().map(|v| &v[..])).maybe("body", self.body_lean.as_ref().map(|v| &v[..]));
        out.maybe("pose", self.pose.as_ref().map(|v| &v[..])).maybe("goal", self.goal.as_ref().map(|v| &v[..]));
        out.numbers("servos", self.servos.as_flattened());
        out.end()
    }

    pub fn parse(json: &[u8]) -> Option<Self> {
        let value = parse(json).ok()?;
        let text = |name: &str| value.get(name)?.as_str();
        let one = |name: &str| value.get(name).and_then(numbers::<1>).map(|[value]| value);
        let servos = numbers::<{ 2 * SERVOS }>(value.get("servos")?)?;
        Some(Self {
            link: Link::parse(text("link")?)?, can_drive: value.get("drive")?.as_bool()?, stopped: value.get("stopped")?.as_bool()?,
            mode: text("mode")?.into(), note: text("note")?.into(), idle: Idle::parse(text("idle")?)?,
            battery_pct: one("battery"), volts: one("volts"), soc_c: one("soc"),
            velocity: numbers(value.get("velocity")?)?, top: numbers(value.get("top")?)?,
            head_lean: value.get("head").and_then(numbers), body_lean: value.get("body").and_then(numbers),
            pose: value.get("pose").and_then(numbers), goal: value.get("goal").and_then(numbers),
            servos: std::array::from_fn(|i| [servos[2 * i], servos[2 * i + 1]]),
        })
    }
}

/// One `LIVE` message: the telemetry, and the picture if there is a new one. A link keeps only the
/// newest message of this channel, so what belongs together travels together.
pub fn live(telemetry: &str, jpeg: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + telemetry.len() + jpeg.len());
    out.extend_from_slice(&(telemetry.len() as u32).to_le_bytes());
    out.extend_from_slice(telemetry.as_bytes());
    out.extend_from_slice(jpeg);
    out
}

/// The telemetry and the picture, which may be empty, of a [`live`] message.
pub fn split_live(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let (len, rest) = bytes.split_first_chunk::<4>()?;
    rest.split_at_checked(u32::from_le_bytes(*len) as usize)
}

/// What the Duck app answers, or tells when it changes.
#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    Pong(u32),
    /// The names of the servos, and the house.
    About(About),
    /// What the duck says to a question that came from a remote.
    Answer(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct About {
    pub servos: Vec<String>,
    /// Each room, and whether a light burns there.
    pub rooms: Vec<(String, bool)>,
    pub scenes: Vec<String>,
}

impl Reply {
    pub fn line(&self) -> String {
        let names = |names: &[String]| Value::Arr(names.iter().map(|name| Value::Str(name.clone())).collect());
        let mut out = Object::new();
        match self {
            Self::Pong(id) => out.word("t", "pong").whole("id", *id as i64),
            Self::Answer(text) => out.word("t", "answer").word("text", text),
            Self::About(about) => out.word("t", "about").value("servos", &names(&about.servos)).value("scenes", &names(&about.scenes))
                .value("rooms", &Value::Arr(about.rooms.iter().map(|(name, on)| Value::Arr(vec![Value::Str(name.clone()), Value::Bool(*on)])).collect())),
        };
        out.end()
    }

    pub fn parse(line: &[u8]) -> Option<Self> {
        let value = parse(line).ok()?;
        let names = |name: &str| value.get(name)?.as_arr()?.iter().map(|name| name.as_str().map(String::from)).collect::<Option<Vec<_>>>();
        match value.get("t")?.as_str()? {
            "pong" => Some(Self::Pong(value.get("id")?.as_u64()?.try_into().ok()?)),
            "answer" => Some(Self::Answer(value.get("text")?.as_str()?.into())),
            "about" => Some(Self::About(About {
                servos: names("servos")?, scenes: names("scenes")?,
                rooms: value.get("rooms")?.as_arr()?.iter().map(|room| match room.as_arr()? {
                    [Value::Str(name), Value::Bool(on)] => Some((name.clone(), *on)),
                    _ => None,
                }).collect::<Option<_>>()?,
            })),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
