//! Bus protocols. Each decoder file holds one `Spec`: its name, pins, settings and decode
//! function. The panel, the scripting API and the exports read everything else from it.
#![forbid(unsafe_code)]
use std::fmt::{self, Display};

mod can;
mod can_fd;
mod dmx512;
mod i2c;
mod i2s;
mod ir_remote;
mod jtag;
mod lin;
mod manchester;
mod mdio;
mod modbus_rtu;
mod onewire;
mod parallel;
mod ps2;
mod pwm_dshot;
mod qspi;
mod quadrature;
pub mod signal;
pub(crate) mod spi;
mod spi_sd;
mod swd;
#[cfg(test)]
mod tests;
mod uart;
mod usb_ls_fs;
mod ws2812;

pub use signal::{PinSource, SampledBus};

/// One bit of a `SampledBus` word each.
pub const MAX_PINS: usize = 16;
pub const MAX_PARAMS: usize = 6;
/// Setting values in the order of the protocol's `Spec::params`.
pub type Params = [u32; MAX_PARAMS];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Protocol {
    #[default]
    I2c,
    Spi,
    Uart,
    OneWire,
    Can,
    Lin,
    I2s,
    Swd,
    Ws2812,
    Pwm,
    Jtag,
    Usb,
    CanFd,
    Qspi,
    Parallel,
    Quadrature,
    Infrared,
    Manchester,
    Mdio,
    Modbus,
    Dmx,
    Ps2,
    SdCard,
}
impl Protocol {
    pub const ALL: [Self; 23] = [
        Self::I2c, Self::Spi, Self::Uart, Self::OneWire, Self::Can, Self::Lin, Self::I2s, Self::Swd, Self::Ws2812, Self::Pwm,
        Self::Jtag, Self::Usb, Self::CanFd, Self::Qspi, Self::Parallel, Self::Quadrature, Self::Infrared, Self::Manchester,
        Self::Mdio, Self::Modbus, Self::Dmx, Self::Ps2, Self::SdCard,
    ];
    pub fn spec(self) -> &'static Spec {
        match self {
            Self::I2c => &i2c::SPEC,
            Self::Spi => &spi::SPEC,
            Self::Uart => &uart::SPEC,
            Self::OneWire => &onewire::SPEC,
            Self::Can => &can::SPEC,
            Self::Lin => &lin::SPEC,
            Self::I2s => &i2s::SPEC,
            Self::Swd => &swd::SPEC,
            Self::Ws2812 => &ws2812::SPEC,
            Self::Pwm => &pwm_dshot::SPEC,
            Self::Jtag => &jtag::SPEC,
            Self::Usb => &usb_ls_fs::SPEC,
            Self::CanFd => &can_fd::SPEC,
            Self::Qspi => &qspi::SPEC,
            Self::Parallel => &parallel::SPEC,
            Self::Quadrature => &quadrature::SPEC,
            Self::Infrared => &ir_remote::SPEC,
            Self::Manchester => &manchester::SPEC,
            Self::Mdio => &mdio::SPEC,
            Self::Modbus => &modbus_rtu::SPEC,
            Self::Dmx => &dmx512::SPEC,
            Self::Ps2 => &ps2::SPEC,
            Self::SdCard => &spi_sd::SPEC,
        }
    }
    pub fn name(self) -> &'static str {
        self.spec().name
    }
    pub fn named(name: &str) -> Option<Self> {
        let name = name.trim();
        Self::ALL.into_iter().find(|p| p.name().eq_ignore_ascii_case(name) || p.spec().aliases.iter().any(|a| a.eq_ignore_ascii_case(name)))
    }
}

pub struct Spec {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub category: &'static str,
    pub pins: &'static [PinSpec],
    pub params: &'static [ParamSpec],
    /// Names of parallel event streams, or empty when the bus has a single one.
    pub lanes: &'static [&'static str],
    pub decode: fn(&SampledBus, &Params, &mut DecodeResult) -> Result<(), String>,
}
impl Spec {
    pub fn lane(&self, lane: u8) -> &'static str {
        self.lanes.get(usize::from(lane)).copied().unwrap_or("")
    }
}

pub struct PinSpec {
    pub name: &'static str,
    pub required: bool,
    pub default: PinSource,
}
const fn pin(name: &'static str, line: u8) -> PinSpec {
    PinSpec { name, required: true, default: PinSource::Logic(line) }
}
const fn optional(name: &'static str, default: PinSource) -> PinSpec {
    PinSpec { name, required: false, default }
}

pub struct ParamSpec {
    pub key: &'static str,
    pub default: u32,
    pub kind: ParamKind,
}
pub enum ParamKind {
    Choice(&'static [(u32, &'static str)]),
    /// A number from `min` to `max`. The presets are the steps of a tap. Zero among them means automatic.
    Number { presets: &'static [u32], min: u32, max: u32, unit: &'static str },
}
const fn choice(key: &'static str, default: u32, choices: &'static [(u32, &'static str)]) -> ParamSpec {
    ParamSpec { key, default, kind: ParamKind::Choice(choices) }
}
const fn number(key: &'static str, default: u32, presets: &'static [u32], (min, max): (u32, u32), unit: &'static str) -> ParamSpec {
    ParamSpec { key, default, kind: ParamKind::Number { presets, min, max, unit } }
}
impl ParamSpec {
    pub fn text(&self, value: u32) -> String {
        match self.kind {
            ParamKind::Choice(choices) => choices.iter().find(|c| c.0 == value).map_or("—", |c| c.1).into(),
            ParamKind::Number { unit, .. } if value == 0 => format!("Auto {unit}"),
            ParamKind::Number { unit, .. } => format!("{value} {unit}"),
        }
    }
    pub fn allows(&self, value: u32) -> bool {
        match self.kind {
            ParamKind::Choice(choices) => choices.iter().any(|c| c.0 == value),
            ParamKind::Number { presets, min, max, .. } => (min..=max).contains(&value) || value == 0 && presets.contains(&0),
        }
    }
    /// The value of a choice by its shown text, or of a number.
    pub fn parse(&self, text: &str) -> Option<u32> {
        let named = match self.kind {
            ParamKind::Choice(choices) => choices.iter().find(|c| c.1.eq_ignore_ascii_case(text)).map(|c| c.0),
            ParamKind::Number { .. } => text.eq_ignore_ascii_case("auto").then_some(0),
        };
        named.or_else(|| text.parse().ok()).filter(|v| self.allows(*v))
    }
    pub fn next(&self, value: u32) -> u32 {
        match self.kind {
            ParamKind::Choice(choices) => choices[choices.iter().position(|c| c.0 == value).map_or(0, |i| (i + 1) % choices.len())].0,
            ParamKind::Number { presets, .. } => presets.iter().copied().find(|v| *v > value).unwrap_or(presets[0]),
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
    Reset,
    Presence,
    Break,
    Sync,
    Command,
    Id,
    Control,
    Request,
    Acknowledge,
    Crc,
    Checksum,
    Sample,
    Color,
    Pulse,
    Frame,
    State,
    Step,
    Index,
    Repeat,
    Error,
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
            Self::Reset => "Reset",
            Self::Presence => "Presence",
            Self::Break => "Break",
            Self::Sync => "Sync",
            Self::Command => "Command",
            Self::Id => "ID",
            Self::Control => "Control",
            Self::Request => "Request",
            Self::Acknowledge => "Acknowledge",
            Self::Crc => "CRC",
            Self::Checksum => "Checksum",
            Self::Sample => "Sample",
            Self::Color => "Color",
            Self::Pulse => "Pulse",
            Self::Frame => "Frame",
            Self::State => "State",
            Self::Step => "Step",
            Self::Index => "Index",
            Self::Repeat => "Repeat",
            Self::Error => "Bus error",
        }
    }
}

/// What an event says besides its value. Kept typed, so an event stays small and is only
/// formatted when it is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Detail {
    #[default]
    None,
    Text(&'static str),
    Ascii(u8),
    /// The position of a pixel after the reset.
    Pixel(u32),
    /// A LIN identifier with its parity bits.
    ProtectedId(u8),
    Swd { access_port: bool, read: bool, address: u8 },
    Pulse { period_s: f64, high_s: f64 },
    DShot { throttle: u16, telemetry: bool },
    /// A payload length in bytes.
    Bytes(u8),
    /// How long a condition lasted, in seconds.
    Duration(f64),
    /// The position of a DMX value after the start code, from 1.
    Slot(u32),
    /// An encoder step. A rate of zero is unknown.
    Step { clockwise: bool, count: i32, steps_per_s: f32, rpm: f32 },
    /// An encoder's index pulse and the count it arrived at.
    Index { number: u32, count: i32 },
    Key { name: &'static str, released: bool },
    /// Mouse buttons: left, right and middle from bit 0.
    Buttons(u8),
    Moved { axis: char, by: i16 },
    SdCommand { index: u8, application: bool },
}
impl Display for Detail {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match *self {
            Self::None => Ok(()),
            Self::Text(s) => f.write_str(s),
            Self::Ascii(c) => write!(f, "'{}'", char::from(c)),
            Self::Pixel(n) => write!(f, "pixel {n}"),
            Self::ProtectedId(v) => write!(f, "PID 0x{v:02X}"),
            Self::Swd { access_port, read, address } => {
                let port = if access_port { "AP" } else { "DP" };
                write!(f, "{port} {} 0x{address:X}", if read { "read" } else { "write" })?;
                match swd::register(access_port, read, address) {
                    "" => Ok(()),
                    name => write!(f, " {name}"),
                }
            }
            Self::Pulse { period_s, high_s } => {
                let hertz = crate::quantity(1. / period_s, 4, "Hz", &[(1e6, "M"), (1e3, "k"), (1., "")]);
                write!(f, "{hertz} {:.1} % {}", 100. * high_s / period_s, crate::seconds(high_s, 4))
            }
            Self::DShot { throttle, telemetry } => {
                match throttle {
                    0 => f.write_str("motor stop")?,
                    1..=47 => write!(f, "command {throttle}")?,
                    _ => write!(f, "throttle {}", throttle - 48)?,
                }
                f.write_str(if telemetry { " telemetry" } else { "" })
            }
            Self::Bytes(n) => write!(f, "{n} bytes"),
            Self::Duration(s) => f.write_str(&crate::seconds(s, 4)),
            Self::Slot(n) => write!(f, "slot {n}"),
            Self::Step { clockwise, count, steps_per_s, rpm } => {
                write!(f, "{} count {count}", if clockwise { "CW" } else { "CCW" })?;
                if steps_per_s == 0. { Ok(()) } else { write!(f, " {steps_per_s:.1} steps/s {rpm:.1} rpm") }
            }
            Self::Index { number, count } => write!(f, "{number} at count {count}"),
            Self::Key { name, released } => write!(f, "{name}{}", if released { " released" } else { "" }),
            Self::Buttons(0) => f.write_str("no buttons"),
            Self::Buttons(held) => {
                let names = ["left", "right", "middle"].into_iter().enumerate().filter(|(i, _)| held >> i & 1 != 0);
                names.enumerate().try_for_each(|(n, (_, name))| write!(f, "{}{name}", if n > 0 { " + " } else { "" }))
            }
            Self::Moved { axis, by } => write!(f, "{axis} {by:+}"),
            Self::SdCommand { index, application } => {
                write!(f, "{}{index} {}", if application { "ACMD" } else { "CMD" }, spi_sd::command_name(index, application))
            }
        }
    }
}

/// One decoded item. `start` and `end` are samples on the bus clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    pub start: usize,
    pub end: usize,
    pub lane: u8,
    pub kind: Kind,
    pub value: Option<u64>,
    /// How many bits of `value` were on the wire.
    pub bits: u8,
    pub ack: Option<bool>,
    pub detail: Detail,
    pub error: &'static str,
}
impl Event {
    pub fn new(start: usize, end: usize, kind: Kind) -> Self {
        Self { start, end, lane: 0, kind, value: None, bits: 0, ack: None, detail: Detail::None, error: "" }
    }
    pub fn value(mut self, value: u64, bits: u8) -> Self {
        self.value = Some(value);
        self.bits = bits;
        self
    }
    pub fn lane(mut self, lane: u8) -> Self {
        self.lane = lane;
        self
    }
    pub fn ack(mut self, ack: bool) -> Self {
        self.ack = Some(ack);
        self
    }
    pub fn detail(mut self, detail: Detail) -> Self {
        self.detail = detail;
        self
    }
    pub fn text_if(self, on: bool, text: &'static str) -> Self {
        if on { self.detail(Detail::Text(text)) } else { self }
    }
    pub fn error(mut self, error: &'static str) -> Self {
        self.error = error;
        self
    }
    pub fn error_if(self, wrong: bool, error: &'static str) -> Self {
        if wrong { self.error(error) } else { self }
    }

    /// The I²C device address in an address event, without the read bit.
    pub fn address(self) -> Option<u64> {
        matches!(self.kind, Kind::AddressRead | Kind::AddressWrite).then_some(())?;
        self.value.map(|v| if self.bits == 10 { v } else { v >> 1 })
    }
    /// The value as it reads on this kind of event: hex, a signed sample or a colour.
    pub fn value_text(self) -> String {
        let Some(v) = self.value else { return String::new() };
        let digits = usize::from(self.bits.div_ceil(4)).max(1);
        match self.kind {
            Kind::Sample => {
                let shift = 64 - u32::from(self.bits.clamp(1, 64));
                ((v << shift) as i64 >> shift).to_string()
            }
            Kind::Color => format!("#{v:0digits$X}"),
            _ => format!("0x{v:0digits$X}"),
        }
    }
    pub fn text(self) -> String {
        let mut s = self.kind.name().to_owned();
        if self.value.is_some() {
            s.push_str("  ");
            s.push_str(&self.value_text());
        }
        if let Some(address) = self.address() {
            s.push_str(&format!("  {}-bit 0x{address:02X}", if self.bits == 10 { 10 } else { 7 }));
        }
        if self.detail != Detail::None {
            s.push_str(&format!("  {}", self.detail));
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
    /// What fits in a bubble on the timeline.
    pub fn short_text(self) -> String {
        match (self.kind, self.detail) {
            (Kind::Pulse, detail) | (Kind::Frame | Kind::Request, detail @ (Detail::DShot { .. } | Detail::Swd { .. })) => detail.to_string(),
            (_, detail @ (Detail::Step { .. } | Detail::Key { .. } | Detail::Buttons(_) | Detail::Moved { .. } | Detail::SdCommand { .. })) => detail.to_string(),
            (Kind::State, detail) => detail.to_string(),
            (_, Detail::Ascii(c)) => format!("{} '{}'", self.value_text(), char::from(c)),
            _ if self.value.is_some() => self.value_text(),
            _ => self.kind.name().into(),
        }
    }
}

/// The most events kept of one record. A 32M-sample pod memory can hold one per sample.
pub const MAX_EVENTS: usize = 131_072;

/// The first `MAX_EVENTS` events of a record in time order, and how many there were.
#[derive(Clone, Debug, Default)]
pub struct DecodeResult {
    pub events: Vec<Event>,
    pub total_seen: usize,
    /// What an automatic setting settled on.
    pub note: String,
}
impl DecodeResult {
    pub fn truncated(&self) -> bool {
        self.total_seen > self.events.len()
    }
    fn push(&mut self, event: Event) {
        self.total_seen += 1;
        if self.events.len() < MAX_EVENTS {
            self.events.push(event);
        }
    }
    /// Adds separately decoded lanes in time order.
    fn merge(&mut self, lanes: impl IntoIterator<Item = Self>) {
        for lane in lanes {
            self.total_seen += lane.total_seen;
            self.events.extend(lane.events);
        }
        self.sort();
        self.events.truncate(MAX_EVENTS);
    }
    /// Puts events in order of their starts, for a decoder that finds overlapping ones by their ends.
    fn sort(&mut self) {
        self.events.sort_by_key(|e| e.start);
    }
}

/// Samples per bit at a rate. Fewer than `least` cannot place a bit.
fn period(bus: &SampledBus, rate: u32, least: f64, error: &str) -> Result<f64, String> {
    let period = 1. / (bus.dt * f64::from(rate));
    if period.is_finite() && period >= least { Ok(period) } else { Err(error.into()) }
}

/// The usual rate within 3 % of a measured one.
fn usual_rate(measured: f64, rates: &[u32]) -> Option<u32> {
    rates.iter().copied().filter(|r| *r > 0).find(|r| (measured / f64::from(*r) - 1.).abs() < 0.03)
}

/// CRC-8 with polynomial 0x07, most significant bit first, as SMBus uses.
fn crc8_smbus(crc: u8, byte: u8) -> u8 {
    (0..8).fold(crc ^ byte, |c, _| c << 1 ^ if c & 0x80 != 0 { 0x07 } else { 0 })
}
/// CRC-8 with polynomial 0x31, least significant bit first, as 1-Wire uses.
fn crc8_onewire(crc: u8, byte: u8) -> u8 {
    (0..8).fold(crc ^ byte, |c, _| c >> 1 ^ if c & 1 != 0 { 0x8C } else { 0 })
}
/// CRC-16 with polynomial 0x8005, least significant bit first, as USB and Modbus use.
fn crc16_reflected(crc: u16, byte: u8) -> u16 {
    (0..8).fold(crc ^ u16::from(byte), |c, _| c >> 1 ^ if c & 1 != 0 { 0xA001 } else { 0 })
}
