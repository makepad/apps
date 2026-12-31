//! The duck's servo bus: DYNAMIXEL Protocol 2.0 packets, the XL330-M288-T's registers and units,
//! and a driver for the fourteen joints and the beak over any half-duplex [`ServoTransport`].
//!
//! Source: ROBOTIS e-Manual, "DYNAMIXEL Protocol 2.0", "CRC" and "XL330-M288-T". Packets are built
//! and read in fixed buffers: nothing here allocates after construction, the simulated bus included.

use crate::{BEAK_SERVO_ID, JOINTS, SERVOS};
use std::collections::VecDeque;
use std::f32::consts::TAU;
use std::fmt;
use std::ops::Range;

const HEADER: [u8; 4] = [0xff, 0xff, 0xfd, 0x00];
/// Header, id and length: the bytes before the instruction.
const PREFIX: usize = 7;
/// The longest packet read or written here.
pub const MAX_PACKET: usize = 256;
const BROADCAST: u8 = 0xfe;
/// The highest id a servo may have. The ones above are the protocol's own, or mean none.
const MAX_ID: u8 = 252;

pub mod instruction {
    pub const PING: u8 = 0x01;
    pub const READ: u8 = 0x02;
    pub const WRITE: u8 = 0x03;
    pub const REBOOT: u8 = 0x08;
    pub const STATUS: u8 = 0x55;
    pub const SYNC_READ: u8 = 0x82;
    pub const SYNC_WRITE: u8 = 0x83;
    /// As [`SYNC_READ`], but all answer in one packet. X330 servos know it from firmware 46 on.
    pub const FAST_SYNC_READ: u8 = 0x8a;
}

/// XL330-M288-T control table addresses.
pub mod register {
    pub const MODEL_NUMBER: u16 = 0;
    pub const FIRMWARE_VERSION: u16 = 6;
    pub const RETURN_DELAY_TIME: u16 = 9;
    pub const DRIVE_MODE: u16 = 10;
    pub const OPERATING_MODE: u16 = 11;
    /// A second id that the servo takes writes for, without answering. Above 252: none.
    pub const SECONDARY_ID: u16 = 12;
    pub const TEMPERATURE_LIMIT: u16 = 31;
    pub const MAX_VOLTAGE_LIMIT: u16 = 32;
    pub const MIN_VOLTAGE_LIMIT: u16 = 34;
    pub const MAX_POSITION_LIMIT: u16 = 48;
    pub const MIN_POSITION_LIMIT: u16 = 52;
    /// The hardware errors that turn the torque off.
    pub const SHUTDOWN: u16 = 63;
    pub const TORQUE_ENABLE: u16 = 64;
    pub const REGISTERED_INSTRUCTION: u16 = 69;
    pub const HARDWARE_ERROR_STATUS: u16 = 70;
    pub const POSITION_P_GAIN: u16 = 84;
    pub const BUS_WATCHDOG: u16 = 98;
    pub const GOAL_PWM: u16 = 100;
    pub const GOAL_CURRENT: u16 = 102;
    pub const PROFILE_ACCELERATION: u16 = 108;
    pub const GOAL_POSITION: u16 = 116;
    /// From here on everything is read-only.
    pub const REALTIME_TICK: u16 = 120;
    /// Current (2 bytes), velocity (4) and position (4) follow each other from here.
    pub const PRESENT_CURRENT: u16 = 126;
    pub const PRESENT_VELOCITY: u16 = 128;
    pub const PRESENT_POSITION: u16 = 132;
    pub const PRESENT_INPUT_VOLTAGE: u16 = 144;
    pub const PRESENT_TEMPERATURE: u16 = 146;
}

/// Bits of Hardware Error Status. They stay until a reboot or a power cycle.
pub mod hardware_error {
    pub const INPUT_VOLTAGE: u8 = 1;
    pub const OVERHEATING: u8 = 1 << 2;
    pub const ELECTRICAL_SHOCK: u8 = 1 << 4;
    pub const OVERLOAD: u8 = 1 << 5;
}

/// XL330-M288-T ratings at 5 V.
pub mod xl330 {
    pub const MODEL_NUMBER: u16 = 1200;
    pub const MASS_KG: f64 = 0.018;
    pub const STALL_TORQUE_NM: f64 = 0.52;
    pub const NO_LOAD_RAD_S: f64 = 103. * std::f64::consts::TAU / 60.;
    pub const TORQUE_PER_AMP: f64 = 0.354;
    pub const MAX_CURRENT_MA: i16 = 1750;
    /// Position follows its goal, with Goal Current as the torque limit.
    pub const CURRENT_BASED_POSITION_MODE: u8 = 5;
    /// The PWM register's value at full drive.
    pub const FULL_PWM: f64 = 885.;
    pub const DEFAULT_POSITION_P_GAIN: u16 = 400;
    pub const MAX_POSITION_P_GAIN: u16 = 16383;
    /// The factory's Shutdown mask: voltage, heat, electrical shock and overload.
    pub const SHUTDOWN: u8 = 53;
    pub const TEMPERATURE_LIMIT_C: u8 = 70;
    /// Lowest and highest supply, in 0.1 V.
    pub const VOLTAGE_LIMITS: [u16; 2] = [35, 70];
    /// Drive Mode's bit for a torque that a goal write turns on.
    pub const TORQUE_ON_BY_GOAL: u8 = 1 << 3;
    /// Bus Watchdog's unit.
    pub const WATCHDOG_UNIT_US: u32 = 20_000;
    /// What Bus Watchdog reads once it has tripped, -1.
    pub const WATCHDOG_TRIPPED: u8 = 0xff;
}

pub const TICKS_PER_TURN: i32 = 4096;
const VELOCITY_UNIT_RAD_S: f32 = 0.229 * TAU / 60.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DxlError {
    /// No answer from this servo, after every retry.
    Timeout { id: u8 },
    /// The servo refused the instruction; the protocol's error number (1 result, 2 instruction,
    /// 3 CRC, 4 data range, 5 data length, 6 data limit, 7 access).
    Refused { id: u8, error: u8 },
    /// An answer of the wrong length.
    Length { id: u8 },
    /// The packet does not fit [`MAX_PACKET`].
    TooLong,
    /// The device is another model than the XL330-M288-T.
    WrongModel { id: u8, model: u16 },
    /// Two of the duck's servos are given the same id.
    SharedId { id: u8 },
    /// An id that no servo can have.
    ReservedId { id: u8 },
    /// The servo also takes what is written to another of the duck's servos.
    SecondaryId { id: u8, secondary: u8 },
    /// The servo shut itself down with these bits of [`hardware_error`]. Only a restart clears them.
    ShutDown { id: u8, error: u8 },
    /// The servo stands so far outside its joint's range that holding it would make it jump.
    OutOfRange { id: u8, ticks: i32 },
    /// A goal that is NaN or infinite.
    NotFinite { joint: usize },
    /// A time step that is negative, NaN or infinite.
    BadPeriod,
    /// The line did not fall silent after a request: whatever is sent now may run into an answer.
    BusBusy,
    /// The port itself failed.
    Transport(&'static str),
}

impl fmt::Display for DxlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Timeout { id } => write!(f, "servo {id} does not answer"),
            Self::Refused { id, error } => write!(f, "servo {id} refused the instruction (error {error})"),
            Self::Length { id } => write!(f, "servo {id} answered with the wrong length"),
            Self::WrongModel { id, model } => write!(f, "servo {id} is no XL330-M288-T but model {model}"),
            Self::SharedId { id } => write!(f, "two servos are given id {id}"),
            Self::ReservedId { id } => write!(f, "{id} is no id for a servo"),
            Self::SecondaryId { id, secondary } => write!(f, "servo {id} also listens to servo {secondary}'s id"),
            Self::ShutDown { id, error } => write!(f, "servo {id} has shut itself down (hardware error {error:#04x})"),
            Self::OutOfRange { id, ticks } => write!(f, "servo {id} stands outside its joint's range, at {ticks}"),
            Self::BadPeriod => write!(f, "the time step is negative or not finite"),
            Self::TooLong => write!(f, "the packet is longer than {MAX_PACKET} bytes"),
            Self::NotFinite { joint } => write!(f, "the goal of joint {joint} is not finite"),
            Self::BusBusy => write!(f, "the servo line does not fall silent"),
            Self::Transport(why) => write!(f, "servo port: {why}"),
        }
    }
}

impl std::error::Error for DxlError {}

const CRC_TABLE: [u16; 256] = {
    let mut table = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = (i as u16) << 8;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 0x8000 != 0 { crc << 1 ^ 0x8005 } else { crc << 1 };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

/// CRC-16 with polynomial 0x8005, most significant bit first, from zero.
pub fn crc16(bytes: &[u8]) -> u16 {
    crc16_on(0, bytes)
}

/// The checksum of what `crc` is the checksum of, with `bytes` behind it.
fn crc16_on(crc: u16, bytes: &[u8]) -> u16 {
    bytes.iter().fold(crc, |crc, byte| crc << 8 ^ CRC_TABLE[usize::from((crc >> 8) as u8 ^ byte)])
}

/// Writes one packet, stuffed and checksummed, and returns its length. Stuffing covers everything
/// after the length field; the length and the CRC count the stuffed bytes.
pub fn encode(id: u8, instruction: u8, params: impl IntoIterator<Item = u8>, out: &mut [u8; MAX_PACKET]) -> Result<usize, DxlError> {
    out[..4].copy_from_slice(&HEADER);
    out[4] = id;
    let mut len = PREFIX;
    // How much of FF FF FD the bytes so far end with.
    let mut matched = 0;
    for byte in std::iter::once(instruction).chain(params) {
        matched = match (matched, byte) {
            (2, 0xfd) => 3,
            (2, 0xff) => 2,
            (_, 0xff) => matched + 1,
            _ => 0,
        };
        let copies = if matched == 3 { 2 } else { 1 };
        if len + copies + 2 > MAX_PACKET {
            return Err(DxlError::TooLong);
        }
        out[len..len + copies].fill(byte);
        len += copies;
        if matched == 3 {
            matched = 0;
        }
    }
    let field = (len + 2 - PREFIX) as u16;
    out[5..7].copy_from_slice(&field.to_le_bytes());
    let crc = crc16(&out[..len]);
    out[len..len + 2].copy_from_slice(&crc.to_le_bytes());
    Ok(len + 2)
}

/// What the front of a receive buffer holds. `skip` bytes are used up in every case.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scan {
    /// The bytes after `skip` may become a packet once more arrive.
    Incomplete { skip: usize },
    /// A header with a wrong length, stuffing or checksum behind it.
    Damaged { skip: usize },
    /// A packet; `params` indexes the buffer, unstuffed in place.
    Packet { skip: usize, id: u8, instruction: u8, params: Range<usize> },
}

/// Finds the first packet in `bytes`, skipping noise before its header.
pub fn scan(bytes: &mut [u8]) -> Scan {
    let start = (0..bytes.len()).find(|&at| bytes[at..].iter().zip(HEADER).all(|(a, b)| *a == b)).unwrap_or(bytes.len());
    let Some(prefix) = bytes.get(start..start + PREFIX) else { return Scan::Incomplete { skip: start } };
    let (id, length) = (prefix[4], usize::from(u16::from_le_bytes([prefix[5], prefix[6]])));
    let damaged = Scan::Damaged { skip: start + HEADER.len() };
    // An instruction and a CRC at the least.
    if length < 3 || PREFIX + length > MAX_PACKET {
        return damaged;
    }
    let end = start + PREFIX + length;
    if bytes.len() < end {
        return Scan::Incomplete { skip: start };
    }
    if crc16(&bytes[start..end - 2]) != u16::from_le_bytes([bytes[end - 2], bytes[end - 1]]) {
        return damaged;
    }
    let body = start + PREFIX;
    let (mut from, mut to) = (body, body);
    while from < end - 2 {
        bytes[to] = bytes[from];
        from += 1;
        to += 1;
        if to - body >= 3 && bytes[to - 3..to] == HEADER[..3] {
            if from == end - 2 || bytes[from] != 0xfd {
                return damaged;
            }
            from += 1;
        }
    }
    Scan::Packet { skip: end, id, instruction: bytes[body], params: body + 1..to }
}

/// What each device adds to a Fast Sync Read's answer besides its data: error, id and a checksum.
const FAST_OVERHEAD: usize = 4;

/// What the front of a receive buffer holds of a Fast Sync Read's answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FastScan {
    /// Bytes in front that are no part of the answer, used up in every case.
    pub skip: usize,
    /// Devices whose answers are whole, right and in the order asked. They went to `take`.
    pub taken: usize,
    /// No more bytes of the answer are to come.
    pub complete: bool,
    /// A checksum, a length or an id is wrong, and all behind it is lost. It may still be on its way:
    /// nothing may be sent before the answer is complete, or the line has fallen silent.
    pub damaged: bool,
}

/// Reads the one packet that `ids` answer a Fast Sync Read with: header, id 0xfe, length and 0x55,
/// then from each device its error, its id, `N` bytes and a checksum. Every checksum covers the packet
/// from its header on, so the devices before a cut or damaged place can be trusted. Unlike all other
/// packets it is not stuffed: the data may look like a header.
///
/// Devices before the `skip`th were handed out by an earlier scan of the same bytes.
pub fn scan_fast<const N: usize>(bytes: &[u8], ids: &[u8], skip: usize, mut take: impl FnMut(u8, u8, &[u8; N])) -> FastScan {
    let length = (1 + ids.len() * (N + FAST_OVERHEAD)) as u16;
    let ([low, high], [h0, h1, h2, h3]) = (length.to_le_bytes(), HEADER);
    let head = [h0, h1, h2, h3, BROADCAST, low, high, instruction::STATUS];
    // The echo of the request differs in its last byte.
    let Some(start) = bytes.windows(head.len()).position(|window| window == head) else {
        // An answer of another length than asked for: how much of it is to come is not known.
        let other = bytes.windows(head.len()).position(|window| window[..5] == head[..5] && window[7] == head[7]);
        // The end may be the start of a head.
        let skip = other.map_or(bytes.len().saturating_sub(head.len() - 1), |at| at + head.len());
        return FastScan { skip, taken: 0, complete: false, damaged: other.is_some() };
    };
    let mut crc = crc16(&head);
    let body = &bytes[start + head.len()..];
    let arrived = body.len() >= ids.len() * (N + FAST_OVERHEAD);
    for (i, (&id, block)) in ids.iter().zip(body.chunks(N + FAST_OVERHEAD)).enumerate() {
        let Some((said, check)) = block.split_last_chunk::<2>().filter(|_| block.len() == N + FAST_OVERHEAD) else {
            return FastScan { skip: start, taken: i, complete: false, damaged: false };
        };
        crc = crc16_on(crc, said);
        let (&[error, from], Ok(data)) = (&[said[0], said[1]], <&[u8; N]>::try_from(&said[2..])) else { break };
        if crc != u16::from_le_bytes(*check) || from != id {
            return FastScan { skip: start, taken: i, complete: arrived, damaged: true };
        }
        crc = crc16_on(crc, check);
        if i >= skip {
            take(id, error, data);
        }
    }
    FastScan { skip: start, taken: (body.len() / (N + FAST_OVERHEAD)).min(ids.len()), complete: arrived, damaged: false }
}

/// A half-duplex serial port to the servos.
pub trait ServoTransport {
    /// Throws away input that arrived before the next request.
    fn discard_input(&mut self);
    fn send(&mut self, packet: &[u8]) -> Result<(), DxlError>;
    /// Waits for input up to the port's time-out; 0 when none came.
    fn receive(&mut self, into: &mut [u8]) -> Result<usize, DxlError>;
    /// The time spent sending and waiting so far; it stays 0 on a port that does not measure it.
    fn busy_us(&self) -> u64 {
        0
    }
}

/// One joint's servo: its place on the bus, how its ticks map to the joint, and its limits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JointServo {
    pub id: u8,
    /// The servo turns against the joint's axis.
    pub reversed: bool,
    /// The servo's position at joint angle zero.
    pub zero_ticks: i32,
    pub min_rad: f32,
    pub max_rad: f32,
    pub max_rad_s: f32,
    pub max_torque_nm: f32,
}

impl JointServo {
    fn sign(&self) -> f32 {
        if self.reversed { -1. } else { 1. }
    }

    fn reading(&self, error: u8, [a, b, c, d, e, f, g, h, i, j]: [u8; READING_LEN]) -> JointReading {
        JointReading {
            position_rad: self.radians(i32::from_le_bytes([g, h, i, j])),
            velocity_rad_s: self.sign() * i32::from_le_bytes([c, d, e, f]) as f32 * VELOCITY_UNIT_RAD_S,
            torque_nm: self.sign() * f32::from(i16::from_le_bytes([a, b])) * xl330::TORQUE_PER_AMP as f32 / 1000.,
            alert: error & 0x80 != 0,
        }
    }

    pub fn ticks(&self, rad: f32) -> i32 {
        self.zero_ticks.saturating_add((self.sign() * rad * TICKS_PER_TURN as f32 / TAU).round() as i32)
    }

    pub fn radians(&self, ticks: i32) -> f32 {
        self.sign() * ticks.saturating_sub(self.zero_ticks) as f32 * TAU / TICKS_PER_TURN as f32
    }

    /// The joint's lowest and highest servo positions, inside the servo's own turn.
    pub fn tick_limits(&self) -> (i32, i32) {
        let ends = [self.ticks(self.min_rad), self.ticks(self.max_rad)].map(|t| t.clamp(0, TICKS_PER_TURN - 1));
        (ends[0].min(ends[1]), ends[0].max(ends[1]))
    }

    /// The goal as the servo takes it: in ticks, inside the joint's range.
    fn goal_ticks(&self, goal: f32) -> i32 {
        let (min, max) = self.tick_limits();
        self.ticks(goal).clamp(min, max)
    }

    /// The nearest goal the joint may take `seconds` after `previous`: inside its range and no
    /// faster than its speed limit. `None` for a goal that is not finite or a time that is negative.
    pub fn limit_goal(&self, goal: f32, previous: f32, seconds: f32) -> Option<f32> {
        if !goal.is_finite() || !(seconds >= 0.) {
            return None;
        }
        let step = self.max_rad_s * seconds;
        Some((previous + (goal - previous).clamp(-step, step)).clamp(self.min_rad, self.max_rad))
    }

    /// The Goal Current that holds the servo to the joint's torque limit.
    pub fn current_limit_ma(&self) -> i16 {
        (f64::from(self.max_torque_nm) / xl330::TORQUE_PER_AMP * 1000.).clamp(0., f64::from(xl330::MAX_CURRENT_MA)) as i16
    }
}

/// The control table up to Hardware Error Status: what a servo is, its stored settings, and
/// whether it has shut itself down.
const SETTINGS_LEN: usize = register::HARDWARE_ERROR_STATUS as usize + 1;
type Settings = [u8; SETTINGS_LEN];

/// How far outside its range a joint may be found and still be held, at its limit: play and the
/// stops' give. It moves no further than one tick of the control step's gentle homing.
const HOLD_SLACK_TICKS: u32 = 15;

/// Current, velocity and position, from [`register::PRESENT_CURRENT`].
const READING_LEN: usize = 10;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct JointReading {
    pub position_rad: f32,
    pub velocity_rad_s: f32,
    /// Estimated from the motor current.
    pub torque_nm: f32,
    /// The servo reports a hardware error (overload, heat, voltage).
    pub alert: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServoIdentity {
    pub model: u16,
    pub firmware: u8,
}

/// One servo as its answers last told it. The joints' motion is read every control step; the
/// temperature, voltage and errors of one servo after the other ([`ServoBus::poll_health`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ServoHealth {
    pub id: u8,
    /// Bits of [`hardware_error`].
    pub hw_error: u8,
    /// It answers. Of a servo that does not, the rest is what it said last.
    pub online: bool,
    pub angle_rad: f32,
    /// The last goal sent, as the servo got it: inside the joint's range, in whole ticks.
    pub goal_rad: f32,
    pub vel_rad_s: f32,
    pub torque_nm: f32,
    /// The torque as a share of the stall torque.
    pub load_pct: f32,
    pub temp_c: f32,
    pub voltage_v: f32,
}
const _: () = assert!(size_of::<ServoHealth>() <= 32 && !std::mem::needs_drop::<ServoHealth>());

impl ServoHealth {
    fn take(&mut self, reading: &JointReading) {
        (self.angle_rad, self.vel_rad_s, self.torque_nm) = (reading.position_rad, reading.velocity_rad_s, reading.torque_nm);
        self.load_pct = 100. * reading.torque_nm.abs() / xl330::STALL_TORQUE_NM as f32;
    }
}

/// What the driver counted on the bus since it was made.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BusStats {
    /// Requests sent, those sent again included.
    pub tx_packets: u64,
    /// Whole answers received.
    pub rx_packets: u64,
    /// Answers with a wrong checksum, length or stuffing.
    pub crc_errors: u64,
    /// Waits that ended without every answer.
    pub timeouts: u64,
    /// Requests sent again.
    pub retries: u64,
    /// Answers given up on.
    pub dropped: u64,
    /// The share of the last control step the bus was busy, for a transport that tells its time.
    pub bus_load_pct: f32,
}
const _: () = assert!(size_of::<BusStats>() <= 56 && !std::mem::needs_drop::<BusStats>());

/// The driver of the fourteen joints, and of the beak where there is one. A joint that is lost is an
/// error or a missing reading; the duck walks on without its beak, which comes back by itself.
pub struct ServoBus<T> {
    pub transport: T,
    pub joints: [JointServo; JOINTS],
    pub beak: Option<JointServo>,
    /// How often a request is sent before its servo counts as lost.
    pub attempts: u32,
    /// The joints are asked by Fast Sync Read first, which turns the bus around once instead of once a
    /// servo, and those it brings nothing from by Sync Read. Every servo needs firmware 46 for it.
    pub fast_sync_read: bool,
    /// The joints in their order, then the beak.
    pub health: [ServoHealth; SERVOS],
    pub stats: BusStats,
    position_p_gain: u16,
    /// The torque is meant to be on.
    energised: bool,
    /// Why each servo is not used, if what answers there is not fit to be.
    faults: [Option<DxlError>; SERVOS],
    /// Servos last read to be another model, a bit each, whatever else is wrong with them.
    wrong_models: u16,
    /// Whose health is asked for next.
    polled: usize,
    /// Servos to ask besides that one, a bit each: they were silent and may have lost their power.
    suspects: u16,
    packet: [u8; MAX_PACKET],
    input: [u8; 2 * MAX_PACKET],
    input_len: usize,
}

impl<T: ServoTransport> ServoBus<T> {
    pub fn new(transport: T, joints: [JointServo; JOINTS]) -> Self {
        Self {
            transport,
            joints,
            beak: None,
            attempts: 3,
            fast_sync_read: false,
            health: std::array::from_fn(|i| ServoHealth { id: joints.get(i).map_or(BEAK_SERVO_ID, |joint| joint.id), ..Default::default() }),
            stats: BusStats::default(),
            position_p_gain: xl330::DEFAULT_POSITION_P_GAIN,
            energised: false,
            faults: [None; SERVOS],
            wrong_models: 0,
            polled: 0,
            suspects: 0,
            packet: [0; MAX_PACKET],
            input: [0; 2 * MAX_PACKET],
            input_len: 0,
        }
    }

    /// The bus with the beak's servo on it too.
    pub fn with_beak(mut self, servo: JointServo) -> Self {
        self.health[JOINTS].id = servo.id;
        self.beak = Some(servo);
        self
    }

    fn send(&mut self, id: u8, instruction: u8, params: impl IntoIterator<Item = u8>) -> Result<(), DxlError> {
        let len = encode(id, instruction, params, &mut self.packet)?;
        self.transport.discard_input();
        self.input_len = 0;
        self.stats.tx_packets += 1;
        self.transport.send(&self.packet[..len])
    }

    fn drop_input(&mut self, count: usize) {
        self.input.copy_within(count..self.input_len, 0);
        self.input_len -= count;
    }

    /// Hands status packets to `take` (id, error byte, parameters) until it returns true, or
    /// returns false when the port times out first.
    fn receive(&mut self, mut take: impl FnMut(u8, u8, &[u8]) -> bool) -> Result<bool, DxlError> {
        let mut timed_out = false;
        loop {
            match scan(&mut self.input[..self.input_len]) {
                Scan::Packet { skip, id, instruction, params } => {
                    // Everything else is the echo of a request.
                    let done = match self.input[params].split_first() {
                        Some((&error, data)) if instruction == instruction::STATUS => {
                            self.stats.rx_packets += 1;
                            take(id, error, data)
                        }
                        _ => false,
                    };
                    self.drop_input(skip);
                    if done {
                        return Ok(true);
                    }
                }
                Scan::Damaged { skip } => {
                    self.stats.crc_errors += 1;
                    self.drop_input(skip);
                }
                Scan::Incomplete { skip } => {
                    self.drop_input(skip);
                    if timed_out {
                        if self.input_len < PREFIX {
                            self.stats.timeouts += 1;
                            return Ok(false);
                        }
                        // A damaged length may have swallowed good packets behind it.
                        self.drop_input(HEADER.len());
                        continue;
                    }
                    let count = self.transport.receive(&mut self.input[self.input_len..])?;
                    self.input_len += count;
                    timed_out = count == 0;
                }
            }
        }
    }

    /// Sends a request to one servo until it answers with `N` bytes.
    fn request<const N: usize>(&mut self, id: u8, instruction: u8, params: &[u8]) -> Result<[u8; N], DxlError> {
        self.request_alert(id, instruction, params).map(|(data, _)| data)
    }

    /// [`Self::request`], and whether the servo reports a hardware error along with its answer.
    fn request_alert<const N: usize>(&mut self, id: u8, instruction: u8, params: &[u8]) -> Result<([u8; N], bool), DxlError> {
        let mut result = Err(DxlError::Timeout { id });
        for attempt in 0..self.attempts {
            self.stats.retries += u64::from(attempt > 0);
            self.send(id, instruction, params.iter().copied())?;
            self.receive(|from, error, data| {
                if from != id {
                    return false;
                }
                result = match (error & 0x7f, <[u8; N]>::try_from(data)) {
                    (0, Ok(data)) => Ok((data, error & 0x80 != 0)),
                    (0, Err(_)) => Err(DxlError::Length { id }),
                    (error, _) => Err(DxlError::Refused { id, error }),
                };
                true
            })?;
            // The servo saw a damaged request (error 3): send it again, as after a time-out.
            if !matches!(result, Err(DxlError::Timeout { .. } | DxlError::Refused { error: 3, .. })) {
                break;
            }
        }
        self.stats.dropped += u64::from(matches!(result, Err(DxlError::Timeout { .. })));
        result
    }

    pub fn ping(&mut self, id: u8) -> Result<ServoIdentity, DxlError> {
        let [low, high, firmware] = self.request(id, instruction::PING, &[])?;
        Ok(ServoIdentity { model: u16::from_le_bytes([low, high]), firmware })
    }

    pub fn read<const N: usize>(&mut self, id: u8, address: u16) -> Result<[u8; N], DxlError> {
        let ([a, b], [c, d]) = (address.to_le_bytes(), (N as u16).to_le_bytes());
        self.request(id, instruction::READ, &[a, b, c, d])
    }

    pub fn write<const N: usize>(&mut self, id: u8, address: u16, value: [u8; N]) -> Result<(), DxlError> {
        let mut params = [0; MAX_PACKET];
        let Some(data) = params.get_mut(2..2 + N) else { return Err(DxlError::TooLong) };
        data.copy_from_slice(&value);
        params[..2].copy_from_slice(&address.to_le_bytes());
        self.request::<0>(id, instruction::WRITE, &params[..2 + N]).map(|_| ())
    }

    /// Writes one register of several servos in one packet. Nothing answers a sync write.
    fn sync_write<const N: usize>(&mut self, address: u16, values: impl IntoIterator<Item = (u8, [u8; N])>) -> Result<(), DxlError> {
        let head = address.to_le_bytes().into_iter().chain((N as u16).to_le_bytes());
        let body = values.into_iter().flat_map(|(id, value)| std::iter::once(id).chain(value));
        self.send(BROADCAST, instruction::SYNC_WRITE, head.chain(body))
    }

    /// Reads `N` bytes from the same address of several devices, which answer in one packet, and hands
    /// each one's id, error byte and data to `take`. Returns how many answered: the first ones asked,
    /// as nothing behind a device that is silent or damaged can be told apart. It is sent once.
    ///
    /// It returns when the answer has passed, damaged or not: the line is free for the next request.
    /// If that takes too long it is [`DxlError::BusBusy`], and nothing may be sent yet.
    pub fn fast_sync_read<const N: usize>(&mut self, address: u16, ids: &[u8], mut take: impl FnMut(u8, u8, &[u8; N])) -> Result<usize, DxlError> {
        // The echo of the request comes into the same buffer.
        if ids.len() * (N + FAST_OVERHEAD + 1) + MAX_PACKET / 4 > self.input.len() {
            return Err(DxlError::TooLong);
        }
        for (i, &id) in ids.iter().enumerate() {
            if id > MAX_ID {
                return Err(DxlError::ReservedId { id });
            }
            if ids[..i].contains(&id) {
                return Err(DxlError::SharedId { id });
            }
        }
        if ids.is_empty() {
            return Ok(0);
        }
        let head = address.to_le_bytes().into_iter().chain((N as u16).to_le_bytes());
        self.send(BROADCAST, instruction::FAST_SYNC_READ, head.chain(ids.iter().copied()))?;
        let (mut taken, mut heard, mut damaged) = (0, 0, false);
        loop {
            let found = scan_fast(&self.input[..self.input_len], ids, taken, &mut take);
            self.drop_input(found.skip);
            (taken, damaged) = (found.taken, damaged | found.damaged);
            // A line that never falls silent must not hold the control step for ever.
            if !found.complete && heard > 2 * self.input.len() {
                self.stats.crc_errors += u64::from(damaged);
                return Err(DxlError::BusBusy);
            }
            let count = if found.complete { 0 } else { self.transport.receive(&mut self.input[self.input_len..])? };
            self.input_len += count;
            heard += count;
            if count == 0 {
                self.stats.crc_errors += u64::from(damaged);
                self.stats.rx_packets += u64::from(found.complete && !found.damaged);
                self.stats.timeouts += u64::from(!found.complete && !damaged);
                return Ok(taken);
            }
        }
    }

    /// Sets the joints' Position P Gain in one packet, until [`Self::enable`] or [`Self::resume`] puts
    /// the one given to `enable` back. The beak keeps its own. Nothing confirms it: send it again
    /// while it matters.
    pub fn write_gains(&mut self, gain: u16) -> Result<(), DxlError> {
        let gain = gain.min(xl330::MAX_POSITION_P_GAIN).to_le_bytes();
        self.sync_write(register::POSITION_P_GAIN, self.joints.map(|joint| (joint.id, gain)))
    }

    /// Writes an EEPROM register only when its stored value differs, avoiding flash wear.
    fn write_if_changed<const N: usize>(&mut self, id: u8, found: &Settings, address: u16, value: [u8; N]) -> Result<(), DxlError> {
        if found[usize::from(address)..][..N] != value {
            self.write(id, address, value)?;
        }
        Ok(())
    }

    /// Notes whether the beak did what it was asked. Only a failing port is an error.
    fn beak_answered(&mut self, result: Result<(), DxlError>) -> Result<(), DxlError> {
        self.health[JOINTS].online = result.is_ok();
        match result {
            Err(DxlError::Transport(_)) => result,
            _ => Ok(()),
        }
    }

    /// Why the beak's servo is not used, if what answers there is not fit to be: another model, a
    /// joint's id, or one that listens to a joint's id too.
    pub fn beak_fault(&self) -> Option<DxlError> {
        self.faults[JOINTS]
    }

    /// Asks a servo what it is, writing nothing, and returns its settings if it is one of the duck's.
    /// One found to listen to another's id is taken to do so until it is read again and does not.
    fn identify(&mut self, slot: usize, servo: JointServo) -> Result<Settings, DxlError> {
        let id = servo.id;
        let result = if id > MAX_ID {
            Err(DxlError::ReservedId { id })
        } else if self.joints[..slot].iter().any(|joint| joint.id == id) {
            Err(DxlError::SharedId { id })
        } else {
            self.read::<SETTINGS_LEN>(id, register::MODEL_NUMBER).and_then(|found| {
                let (model, secondary) = (u16::from_le_bytes([found[0], found[1]]), found[usize::from(register::SECONDARY_ID)]);
                self.wrong_models = self.wrong_models & !(1 << slot) | u16::from(model != xl330::MODEL_NUMBER) << slot;
                // First, as other models too take what is written to their second id.
                if secondary <= MAX_ID && secondary != id && self.joints.iter().chain(&self.beak).any(|other| other.id == secondary) {
                    return Err(DxlError::SecondaryId { id, secondary });
                }
                if model != xl330::MODEL_NUMBER {
                    return Err(DxlError::WrongModel { id, model });
                }
                Ok(found)
            })
        };
        match (result, self.faults[slot]) {
            (Ok(_), _) => self.faults[slot] = None,
            (Err(DxlError::Transport(_)), _) => {}
            (Err(fault @ (DxlError::WrongModel { .. } | DxlError::SecondaryId { .. })), _) => self.faults[slot] = Some(fault),
            (Err(_), Some(shadow @ DxlError::SecondaryId { .. })) => return Err(shadow),
            // Silence and noise say nothing new about what is there.
            (Err(DxlError::Timeout { .. } | DxlError::Refused { error: 3, .. }), _) => {}
            (Err(fault), _) => self.faults[slot] = Some(fault),
        }
        result
    }

    /// Sets the beak's servo up, with the torque on if the joints have theirs. A device that is no
    /// servo for the beak gets no write at all. Returns the beak if it takes a joint's writes while
    /// the joints have their torque.
    fn start_beak(&mut self) -> Result<Option<usize>, DxlError> {
        let Some(beak) = self.beak else { return Ok(None) };
        let mut result = self.identify(JOINTS, beak).and_then(|found| self.set_up(JOINTS, beak, &found));
        if result.is_ok() && self.energised {
            result = self.energise_beak(beak);
        }
        let shadows = self.energised && matches!(result, Err(DxlError::SecondaryId { .. }));
        self.beak_answered(result)?;
        Ok(shadows.then_some(JOINTS))
    }

    /// Sets every servo up and holds the pose it finds. First each says what it is, before any is
    /// written to; then limits, gain and watchdog, with the torque off, and the present position as
    /// the goal; the torque last. On an error no servo is left pushing.
    pub fn enable(&mut self, position_p_gain: u16) -> Result<(), DxlError> {
        self.position_p_gain = position_p_gain;
        self.take_up(self.beak)
    }

    /// Takes the torque up again after [`Self::release`], with all of [`Self::enable`]'s checks: a
    /// servo may have been changed or turned by hand meanwhile. [`Self::health`] then has the pose
    /// held as the goals. A beak that was silent is asked too: what is there now may listen to a
    /// joint's id. It takes 45 ms on the wire at 1 Mbaud, so the control step it falls in runs over
    /// its time.
    pub fn resume(&mut self) -> Result<(), DxlError> {
        self.take_up(self.beak)
    }

    fn take_up(&mut self, mut beak: Option<JointServo>) -> Result<(), DxlError> {
        let pushing = std::mem::replace(&mut self.energised, false);
        let (mut found, mut result) = ([[0; SETTINGS_LEN]; SERVOS], Ok(()));
        for (slot, servo) in self.joints.into_iter().chain(beak).enumerate() {
            match self.identify(slot, servo) {
                Ok(settings) => found[slot] = settings,
                // The duck does without its beak, unless that would do as a joint is told.
                Err(error) if slot == JOINTS && !matches!(error, DxlError::SecondaryId { .. } | DxlError::Transport(_)) => {
                    (beak, self.health[JOINTS].online) = (None, false);
                }
                Err(error) => result = result.and(Err(error)),
            }
        }
        if result.is_ok() {
            result = self.set_up_all(beak, &found).and_then(|()| self.enable_torque());
        } else if !pushing {
            return result;
        }
        if result.is_err() {
            // Those that have their torque already must not keep it. The first error is the one to tell.
            _ = self.release();
        }
        result
    }

    fn set_up_all(&mut self, beak: Option<JointServo>, found: &[Settings; SERVOS]) -> Result<(), DxlError> {
        for (slot, joint) in self.joints.into_iter().enumerate() {
            self.set_up(slot, joint, &found[slot])?;
        }
        if let Some(beak) = beak {
            let ready = self.set_up(JOINTS, beak, &found[JOINTS]);
            self.beak_answered(ready)?;
        }
        Ok(())
    }

    /// Corrects a servo's stored settings, sets what it forgets without power, and readies it to hold
    /// the pose it is in, its torque still off. `found` is what [`Self::identify`] read from it.
    fn set_up(&mut self, slot: usize, servo: JointServo, found: &Settings) -> Result<(), DxlError> {
        let (id, (min, max)) = (servo.id, servo.tick_limits());
        let word = |at: u16| u16::from_le_bytes([found[usize::from(at)], found[usize::from(at) + 1]]);
        let error = found[usize::from(register::HARDWARE_ERROR_STATUS)];
        self.health[slot].hw_error = error;
        if error != 0 {
            return Err(DxlError::ShutDown { id, error });
        }
        self.write(id, register::TORQUE_ENABLE, [0])?;
        // Before any goal: it may let a goal turn the torque on. The direction is `reversed`'s.
        self.write_if_changed(id, found, register::DRIVE_MODE, [0])?;
        self.write_if_changed(id, found, register::RETURN_DELAY_TIME, [0])?;
        self.write_if_changed(id, found, register::OPERATING_MODE, [xl330::CURRENT_BASED_POSITION_MODE])?;
        self.write_if_changed(id, found, register::SHUTDOWN, [xl330::SHUTDOWN])?;
        // Stricter limits than the factory's stay.
        if found[usize::from(register::TEMPERATURE_LIMIT)] > xl330::TEMPERATURE_LIMIT_C {
            self.write(id, register::TEMPERATURE_LIMIT, [xl330::TEMPERATURE_LIMIT_C])?;
        }
        let [lowest, highest] = xl330::VOLTAGE_LIMITS;
        if word(register::MIN_VOLTAGE_LIMIT) < lowest {
            self.write(id, register::MIN_VOLTAGE_LIMIT, lowest.to_le_bytes())?;
        }
        if word(register::MAX_VOLTAGE_LIMIT) > highest {
            self.write(id, register::MAX_VOLTAGE_LIMIT, highest.to_le_bytes())?;
        }
        self.write_if_changed(id, found, register::MIN_POSITION_LIMIT, min.to_le_bytes())?;
        self.write_if_changed(id, found, register::MAX_POSITION_LIMIT, max.to_le_bytes())?;
        // Zero clears a watchdog that has tripped, which refuses goals.
        self.write(id, register::BUS_WATCHDOG, [0])?;
        self.write(id, register::POSITION_P_GAIN, self.position_p_gain.to_le_bytes())?;
        self.write(id, register::GOAL_CURRENT, servo.current_limit_ma().to_le_bytes())?;
        let ticks = i32::from_le_bytes(self.read(id, register::PRESENT_POSITION)?);
        let goal = ticks.clamp(min, max);
        if ticks.abs_diff(goal) > HOLD_SLACK_TICKS {
            return Err(DxlError::OutOfRange { id, ticks });
        }
        self.write(id, register::GOAL_POSITION, goal.to_le_bytes())?;
        self.health[slot].goal_rad = servo.radians(goal);
        // Arm the watchdog before energising torque so a crash mid-enable cannot leave a servo
        // pushing: 100 ms without a packet stops it once its torque is on.
        self.write(id, register::BUS_WATCHDOG, [5])?;
        self.health[slot].online = true;
        Ok(())
    }

    /// Turns one servo's torque on. One that confirms it but reports a hardware error has shut itself
    /// down since it was asked, and does not push.
    fn energise(&mut self, slot: usize, id: u8) -> Result<(), DxlError> {
        let [low, high] = register::TORQUE_ENABLE.to_le_bytes();
        let ([], alert) = self.request_alert(id, instruction::WRITE, &[low, high, 1])?;
        if alert {
            let [error] = self.read(id, register::HARDWARE_ERROR_STATUS)?;
            self.health[slot].hw_error = error;
            return Err(DxlError::ShutDown { id, error });
        }
        Ok(())
    }

    /// Turns the beak's torque on, or off again if it does not confirm: it may have got it.
    fn energise_beak(&mut self, beak: JointServo) -> Result<(), DxlError> {
        let result = self.energise(JOINTS, beak.id);
        if result.is_err() {
            // Should this be lost too, the beak answers a later poll and is set up again from the start.
            _ = self.write(beak.id, register::TORQUE_ENABLE, [0]);
        }
        result
    }

    /// Turns the torque on, joint by joint, each confirming.
    fn enable_torque(&mut self) -> Result<(), DxlError> {
        self.joints.into_iter().enumerate().try_for_each(|(slot, joint)| self.energise(slot, joint.id))?;
        self.energised = true;
        if let Some(beak) = self.beak.filter(|_| self.health[JOINTS].online) {
            let result = self.energise_beak(beak);
            self.beak_answered(result)?;
        }
        Ok(())
    }

    /// Restarts a servo, which is what clears its hardware error. It comes back with its torque off
    /// and holds nothing until [`Self::enable`] or [`Self::resume`].
    pub fn reboot(&mut self, id: u8) -> Result<(), DxlError> {
        self.request::<0>(id, instruction::REBOOT, &[]).map(|_| ())
    }

    /// Lets every servo go at once. Nothing confirms it: send it again while it must hold. Devices
    /// found to be no servos of the duck are not written to.
    pub fn release(&mut self) -> Result<(), DxlError> {
        self.energised = false;
        // One that listens to a second id may be pushing, as it was told what a joint was.
        let (faults, wrong_models) = (self.faults, self.wrong_models);
        let ours = |slot: usize| wrong_models >> slot & 1 == 0 && matches!(faults[slot], None | Some(DxlError::SecondaryId { .. }));
        let servos = self.joints.into_iter().chain(self.beak).enumerate().filter(|(slot, _)| ours(*slot));
        self.sync_write(register::TORQUE_ENABLE, servos.map(|(_, servo)| (servo.id, [0])))
    }

    /// Sends the joints their goals, each clamped to its range. No goal is sent if one is not finite.
    pub fn write_goals(&mut self, goals: &[f32; JOINTS]) -> Result<(), DxlError> {
        if let Some(joint) = goals.iter().position(|goal| !goal.is_finite()) {
            return Err(DxlError::NotFinite { joint });
        }
        let joints = self.joints;
        let ticks: [i32; JOINTS] = std::array::from_fn(|i| joints[i].goal_ticks(goals[i]));
        self.sync_write(register::GOAL_POSITION, joints.iter().zip(ticks).map(|(joint, ticks)| (joint.id, ticks.to_le_bytes())))?;
        for (health, (joint, ticks)) in self.health.iter_mut().zip(joints.iter().zip(ticks)) {
            health.goal_rad = joint.radians(ticks);
        }
        Ok(())
    }

    /// Moves the joints towards these goals, as far as `seconds` allow each from the last goal that its
    /// servo was sent: inside its range and no faster than its speed limit. When the port refuses the
    /// packet that goal stays as it was, and the next move starts from it again.
    pub fn move_joints(&mut self, goals: &[f32; JOINTS], seconds: f32) -> Result<(), DxlError> {
        if !(seconds.is_finite() && seconds >= 0.) {
            return Err(DxlError::BadPeriod);
        }
        let mut limited = [0.; JOINTS];
        for (i, joint) in self.joints.iter().enumerate() {
            limited[i] = joint.limit_goal(goals[i], self.health[i].goal_rad, seconds).ok_or(DxlError::NotFinite { joint: i })?;
        }
        self.write_goals(&limited)
    }

    /// Moves the beak towards this opening, from 0 (closed) to 1, as far as `seconds` allow from its
    /// last goal: from where it was found, after its torque was off.
    pub fn write_beak(&mut self, open: f32, seconds: f32) -> Result<(), DxlError> {
        if !open.is_finite() {
            return Err(DxlError::NotFinite { joint: JOINTS });
        }
        if !(seconds.is_finite() && seconds >= 0.) {
            return Err(DxlError::BadPeriod);
        }
        // A silent beak may come back as it was before its set-up: it is asked first.
        let ready = self.health[JOINTS].online && self.suspects >> JOINTS & 1 == 0;
        let Some(beak) = self.beak.filter(|_| ready) else { return Ok(()) };
        let wanted = beak.min_rad + open.clamp(0., 1.) * (beak.max_rad - beak.min_rad);
        let Some(goal) = beak.limit_goal(wanted, self.health[JOINTS].goal_rad, seconds) else { return Err(DxlError::NotFinite { joint: JOINTS }) };
        let ticks = beak.goal_ticks(goal);
        self.sync_write(register::GOAL_POSITION, [(beak.id, ticks.to_le_bytes())])?;
        self.health[JOINTS].goal_rad = beak.radians(ticks);
        Ok(())
    }

    /// Asks the next servo in turn for its errors, voltage and temperature, and before it one that was
    /// silent, if any: the round goes on whatever a servo with a loose cable does. A beak that answers
    /// again after it was gone, or does not push with its torque meant to be on, is set up again, but
    /// not with a hardware error, which only a restart clears.
    ///
    /// Returns the servo that the duck must not go on standing with while its torque is meant to be
    /// on: a joint found without its torque or with an error, or a beak that takes a joint's writes.
    /// That comes before any failure of the port, which is an error only when neither found one.
    pub fn poll_health(&mut self) -> Result<Option<usize>, DxlError> {
        let turn = self.polled;
        self.polled = (turn + 1) % SERVOS;
        let mut asked = Ok(None);
        if self.suspects != 0 {
            let suspect = self.suspects.trailing_zeros() as usize;
            asked = self.poll_servo(suspect);
            if matches!(asked, Ok(Some(_))) || suspect == turn {
                return asked;
            }
        }
        match self.poll_servo(turn) {
            Ok(None) => asked,
            found => found,
        }
    }

    fn poll_servo(&mut self, slot: usize) -> Result<Option<usize>, DxlError> {
        let Some(servo) = self.joints.get(slot).copied().or(self.beak) else { return Ok(None) };
        if slot == JOINTS && self.faults[JOINTS].is_some() {
            // Only its identity is of interest, in case the right one is there now.
            self.suspects &= !(1 << slot);
            return self.start_beak();
        }
        // From Torque Enable over Hardware Error Status to Bus Watchdog.
        const STATE_LEN: usize = (register::BUS_WATCHDOG - register::TORQUE_ENABLE) as usize + 1;
        const ERROR_AT: usize = (register::HARDWARE_ERROR_STATUS - register::TORQUE_ENABLE) as usize;
        let state = match self.read::<STATE_LEN>(servo.id, register::TORQUE_ENABLE) {
            Ok(state) => state,
            Err(DxlError::Transport(why)) => return Err(DxlError::Transport(why)),
            Err(_) => {
                // A joint stays suspect until it has said how it is; whether it is there is told by its
                // own reading, every control step. The beak is taken for gone, and gets no goals.
                if slot == JOINTS {
                    self.health[slot].online = false;
                    self.suspects &= !(1 << slot);
                }
                return Ok(None);
            }
        };
        self.suspects &= !(1 << slot);
        let error = state[ERROR_AT];
        let limp = self.energised && (state[0] != 1 || state[STATE_LEN - 1] == xl330::WATCHDOG_TRIPPED);
        // Good to know, but what the state says stands without it.
        let supply = self.read::<3>(servo.id, register::PRESENT_INPUT_VOLTAGE);
        let health = &mut self.health[slot];
        health.hw_error = error;
        if let Ok([low, high, celsius]) = supply {
            (health.voltage_v, health.temp_c) = (f32::from(u16::from_le_bytes([low, high])) / 10., f32::from(celsius));
        }
        if slot < JOINTS {
            return Ok((limp || self.energised && error != 0).then_some(slot));
        }
        if (!health.online || limp) && error == 0 {
            return self.start_beak();
        }
        Ok(None)
    }

    /// Reads all joints in one exchange, asking again only for those whose answer was lost. With
    /// [`Self::fast_sync_read`] that is the first exchange, and the others are Sync Reads.
    /// A joint that stays silent is `None`. The beak's reading goes to [`Self::health`].
    pub fn read_joints(&mut self) -> Result<[Option<JointReading>; JOINTS], DxlError> {
        let mut readings = [None; JOINTS];
        let beak = self.beak.filter(|_| self.health[JOINTS].online);
        let mut beak_reading = None;
        for attempt in 0..self.attempts {
            let (joints, seen) = (self.joints, readings);
            // The beak is asked once: its silence must not take the legs' time. But in one packet with
            // the joints it is last, and a joint before it may have been what cut the answer short.
            let asked = beak.filter(|_| attempt == 0 || attempt == 1 && self.fast_sync_read && beak_reading.is_none());
            let mut take = |id: u8, error: u8, data: [u8; READING_LEN]| {
                if error & 0x7f != 0 {
                    return false;
                }
                if let Some(i) = joints.iter().position(|joint| joint.id == id) {
                    readings[i] = Some(joints[i].reading(error, data));
                } else if let Some(beak) = asked.filter(|beak| beak.id == id) {
                    beak_reading = Some(beak.reading(error, data));
                }
                readings.iter().all(Option::is_some) && (asked.is_none() || beak_reading.is_some())
            };
            let missing = (0..JOINTS).filter(|&i| seen[i].is_none()).map(|i| joints[i].id).chain(asked.map(|beak| beak.id));
            self.stats.retries += u64::from(attempt > 0);
            if attempt == 0 && self.fast_sync_read {
                let (mut ids, mut count) = ([0; SERVOS], 0);
                for (slot, id) in ids.iter_mut().zip(missing) {
                    (*slot, count) = (id, count + 1);
                }
                self.fast_sync_read(register::PRESENT_CURRENT, &ids[..count], |id, error, data| _ = take(id, error, *data))?;
            } else {
                let head = register::PRESENT_CURRENT.to_le_bytes().into_iter().chain((READING_LEN as u16).to_le_bytes());
                self.send(BROADCAST, instruction::SYNC_READ, head.chain(missing))?;
                self.receive(|id, error, data| data.try_into().is_ok_and(|data| take(id, error, data)))?;
            }
            if readings.iter().all(Option::is_some) {
                break;
            }
        }
        for (i, (health, reading)) in self.health.iter_mut().zip(&readings).enumerate() {
            if reading.is_some() && !health.online {
                self.suspects |= 1 << i;
            }
            health.online = reading.is_some();
            if let Some(reading) = reading {
                health.take(reading);
            }
        }
        match &beak_reading {
            Some(reading) => self.health[JOINTS].take(reading),
            None if beak.is_some() => self.suspects |= 1 << JOINTS,
            None => {}
        }
        let silent = readings.iter().filter(|reading| reading.is_none()).count() + usize::from(beak.is_some() && beak_reading.is_none());
        self.stats.dropped += silent as u64;
        Ok(readings)
    }
}

/// What can go wrong with one packet on the simulated bus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The packet never arrives.
    Drop,
    /// One bit of it flips.
    Corrupt,
}

const TABLE_LEN: usize = 147;

/// The protocol's error numbers that the simulated servos answer with.
mod refusal {
    pub const DATA_RANGE: u8 = 4;
    pub const DATA_LENGTH: u8 = 5;
    pub const ACCESS: u8 = 7;
}

/// One simulated servo: its control table.
#[derive(Clone)]
struct MockServo {
    id: u8,
    powered: bool,
    /// Time since it last heard a packet with its torque on, for Bus Watchdog.
    quiet_us: u32,
    table: [u8; TABLE_LEN],
}

impl MockServo {
    /// A servo as the factory sends it, just switched on.
    fn new(id: u8) -> Self {
        let mut servo = Self { id, powered: true, quiet_us: 0, table: [0; TABLE_LEN] };
        servo.set(register::MODEL_NUMBER, xl330::MODEL_NUMBER.to_le_bytes());
        servo.set(register::FIRMWARE_VERSION, [48]);
        servo.set(register::SECONDARY_ID, [0xff]);
        servo.set(register::TEMPERATURE_LIMIT, [xl330::TEMPERATURE_LIMIT_C]);
        let [lowest, highest] = xl330::VOLTAGE_LIMITS;
        servo.set(register::MAX_VOLTAGE_LIMIT, highest.to_le_bytes());
        servo.set(register::MIN_VOLTAGE_LIMIT, lowest.to_le_bytes());
        servo.set(register::SHUTDOWN, [xl330::SHUTDOWN]);
        servo.set(register::MAX_POSITION_LIMIT, (TICKS_PER_TURN - 1).to_le_bytes());
        servo.set(register::PRESENT_POSITION, (TICKS_PER_TURN / 2).to_le_bytes());
        servo.set(register::PRESENT_INPUT_VOLTAGE, 50u16.to_le_bytes());
        servo.set(register::PRESENT_TEMPERATURE, [30]);
        servo.restart();
        servo
    }

    /// Power comes or goes, or the servo reboots: the settings above the EEPROM are the defaults
    /// again, the torque is off, no error stands and nothing moves. It is where it was.
    fn restart(&mut self) {
        self.quiet_us = 0;
        self.table[usize::from(register::TORQUE_ENABLE)..usize::from(register::PRESENT_POSITION)].fill(0);
        self.set(register::POSITION_P_GAIN, xl330::DEFAULT_POSITION_P_GAIN.to_le_bytes());
        self.set(register::GOAL_CURRENT, xl330::MAX_CURRENT_MA.to_le_bytes());
        let present: [u8; 4] = self.get(register::PRESENT_POSITION);
        self.set(register::GOAL_POSITION, present);
    }

    fn torque_on(&self) -> bool {
        self.get(register::TORQUE_ENABLE) == [1]
    }

    fn tripped(&self) -> bool {
        self.get(register::BUS_WATCHDOG) == [xl330::WATCHDOG_TRIPPED]
    }

    /// The position it turns to, or `None` while it does not push.
    fn goal_ticks(&self) -> Option<i32> {
        (self.powered && self.torque_on() && !self.tripped()).then(|| i32::from_le_bytes(self.get(register::GOAL_POSITION)))
    }

    /// Takes a write, however it came, or returns the protocol's error number.
    fn write(&mut self, address: u16, data: &[u8]) -> Result<(), u8> {
        let (start, end) = (usize::from(address), usize::from(address) + data.len());
        if end > TABLE_LEN {
            return Err(refusal::DATA_LENGTH);
        }
        let on = |first: u16, end_at: u16| start < usize::from(end_at) && end > usize::from(first);
        let read_only = [(register::MODEL_NUMBER, register::FIRMWARE_VERSION + 1), (register::REGISTERED_INSTRUCTION, register::HARDWARE_ERROR_STATUS + 1), (register::REALTIME_TICK, TABLE_LEN as u16)];
        if read_only.iter().any(|&(first, end_at)| on(first, end_at)) {
            return Err(refusal::ACCESS);
        }
        let (was_on, tripped) = (self.torque_on(), self.tripped());
        // The first registers cannot change while the torque is on.
        if was_on && address < register::TORQUE_ENABLE {
            return Err(refusal::ACCESS);
        }
        let position = on(register::GOAL_POSITION, register::GOAL_POSITION + 4);
        if tripped && (position || on(register::GOAL_PWM, register::PROFILE_ACCELERATION)) {
            return Err(refusal::DATA_RANGE);
        }
        if on(register::BUS_WATCHDOG, register::BUS_WATCHDOG + 1) {
            // Off or a time; once tripped, only off.
            let time = data[usize::from(register::BUS_WATCHDOG) - start];
            if time > 127 || tripped && time != 0 {
                return Err(refusal::DATA_RANGE);
            }
        }
        self.table[start..end].copy_from_slice(data);
        let [mode] = self.get(register::DRIVE_MODE);
        if position && mode & xl330::TORQUE_ON_BY_GOAL != 0 {
            self.set(register::TORQUE_ENABLE, [1]);
        }
        // A servo that shut itself down stays off until it restarts, whatever it is told.
        if !was_on && self.get(register::HARDWARE_ERROR_STATUS) != [0] {
            self.set(register::TORQUE_ENABLE, [0]);
        }
        Ok(())
    }

    /// Lets time go by without a packet. After Bus Watchdog's time the servo stops pushing. Whether a
    /// real one holds or goes limp is still to be seen on the hardware.
    fn pass_time(&mut self, us: u32) {
        let [time] = self.get(register::BUS_WATCHDOG);
        if !self.torque_on() || !(1..=127).contains(&time) {
            self.quiet_us = 0;
            return;
        }
        self.quiet_us += us;
        if self.quiet_us >= u32::from(time) * xl330::WATCHDOG_UNIT_US {
            self.set(register::BUS_WATCHDOG, [xl330::WATCHDOG_TRIPPED]);
        }
    }

    fn get<const N: usize>(&self, address: u16) -> [u8; N] {
        std::array::from_fn(|i| self.table[usize::from(address) + i])
    }

    fn set<const N: usize>(&mut self, address: u16, value: [u8; N]) {
        self.table[usize::from(address)..][..N].copy_from_slice(&value);
    }

    fn slice(&mut self, address: u16, len: usize) -> Option<&mut [u8]> {
        self.table.get_mut(usize::from(address)..)?.get_mut(..len)
    }
}

/// Simulated servos behind a port with latency and repeatable faults. A simulator moves them with
/// [`MockServoBus::set_joint`] and [`MockServoBus::set_supply`]; on their own they turn towards
/// their goals in [`MockServoBus::advance`].
pub struct MockServoBus {
    servos: Vec<MockServo>,
    /// The answers' bytes, and how many of them are read. The buffer is kept from one request to
    /// the next.
    output: Vec<u8>,
    read: usize,
    /// Faults for the next packets, whichever way they go: one entry a packet, `None` lets it by.
    pub faults: VecDeque<Option<Fault>>,
    /// Chance in 1000 that a packet meets a fault, drops and damage alike.
    pub fault_per_mille: u32,
    /// Chance in 1000 that a packet is lost, whichever way it goes.
    pub drop_per_mille: u16,
    random: u32,
    /// Time one packet takes. An answer slower than `timeout_us` never arrives.
    pub latency_us: u64,
    pub timeout_us: u64,
    /// Bus time used so far.
    pub elapsed_us: u64,
}

impl MockServoBus {
    pub fn new(ids: impl IntoIterator<Item = u8>) -> Self {
        Self {
            servos: ids.into_iter().map(MockServo::new).collect(),
            output: Vec::with_capacity(SERVOS * MAX_PACKET),
            read: 0,
            faults: VecDeque::new(),
            fault_per_mille: 0,
            drop_per_mille: 0,
            random: 0x2545_f491,
            latency_us: 60,
            timeout_us: 1000,
            elapsed_us: 0,
        }
    }

    /// Pulls the cables of the servos in the mask, servo 1 being bit 0, and plugs in all others. A
    /// servo without its cable has neither power nor bus. Plugged in again it has its stored settings
    /// and no torque.
    pub fn set_disconnected(&mut self, mask: u32) {
        for servo in &mut self.servos {
            let powered = !(1..=32).contains(&servo.id) || mask >> (servo.id - 1) & 1 == 0;
            if powered != servo.powered {
                servo.powered = powered;
                servo.restart();
            }
        }
    }

    /// Takes every servo's torque off, without a packet that could be lost.
    pub fn cut_torque(&mut self) {
        self.servos.iter_mut().for_each(|servo| servo.set(register::TORQUE_ENABLE, [0]));
    }

    /// The servos whose cables are out, as [`Self::set_disconnected`] takes them.
    pub fn disconnected_mask(&self) -> u32 {
        self.servos.iter().filter(|servo| !servo.powered).fold(0, |mask, servo| mask | 1 << (servo.id - 1))
    }

    /// The servo, if a packet can reach it.
    fn reach(&mut self, id: u8) -> Option<&mut MockServo> {
        self.servo_mut(id).filter(|servo| servo.powered)
    }

    /// Writes to the servo with this id, and to those that have it as their second one, which reaches
    /// no stored setting. Returns the first's error number, 0 for none, or `None` if it is not there
    /// to answer.
    fn write(&mut self, id: u8, address: u16, data: &[u8]) -> Option<u8> {
        let shared = id <= MAX_ID && address >= register::TORQUE_ENABLE;
        for servo in self.servos.iter_mut().filter(|servo| shared && servo.id != id && servo.powered) {
            if servo.get(register::SECONDARY_ID) == [id] {
                _ = servo.write(address, data);
            }
        }
        self.reach(id).map(|servo| servo.write(address, data).err().unwrap_or(0))
    }

    fn servo(&self, id: u8) -> Option<&MockServo> {
        self.servos.iter().find(|servo| servo.id == id)
    }

    fn servo_mut(&mut self, id: u8) -> Option<&mut MockServo> {
        self.servos.iter_mut().find(|servo| servo.id == id)
    }

    /// The joint's goal, or `None` while its servo does not push: its torque is off, its watchdog has
    /// tripped, or it has no power.
    pub fn goal(&self, joint: &JointServo) -> Option<f32> {
        self.servo(joint.id)?.goal_ticks().map(|ticks| joint.radians(ticks))
    }

    /// The joint's position gain register, and its torque limit from Goal Current.
    pub fn drive(&self, joint: &JointServo) -> Option<(u16, f64)> {
        let servo = self.servo(joint.id)?;
        let current = i16::from_le_bytes(servo.get(register::GOAL_CURRENT));
        Some((u16::from_le_bytes(servo.get(register::POSITION_P_GAIN)), f64::from(current) / 1000. * xl330::TORQUE_PER_AMP))
    }

    /// Puts the joint where the simulator has it, at the servo's own resolution.
    pub fn set_joint(&mut self, joint: &JointServo, reading: JointReading) {
        let Some(servo) = self.servo_mut(joint.id) else { return };
        let sign = joint.sign();
        servo.set(register::PRESENT_POSITION, joint.ticks(reading.position_rad).to_le_bytes());
        servo.set(register::PRESENT_VELOCITY, ((sign * reading.velocity_rad_s / VELOCITY_UNIT_RAD_S).round() as i32).to_le_bytes());
        servo.set(register::PRESENT_CURRENT, ((sign * reading.torque_nm / xl330::TORQUE_PER_AMP as f32 * 1000.).round() as i16).to_le_bytes());
    }

    /// Gives a servo its supply voltage and its temperature. Past its limits it reports a hardware
    /// error and lets go, until it restarts.
    pub fn set_supply(&mut self, id: u8, voltage_v: f64, temp_c: f64) {
        let Some(servo) = self.reach(id) else { return };
        let (voltage, temperature) = ((voltage_v * 10.).round() as u16, temp_c.round() as u8);
        servo.set(register::PRESENT_INPUT_VOLTAGE, voltage.to_le_bytes());
        servo.set(register::PRESENT_TEMPERATURE, [temperature]);
        let [low, high] = [register::MIN_VOLTAGE_LIMIT, register::MAX_VOLTAGE_LIMIT].map(|at| u16::from_le_bytes(servo.get(at)));
        let [[mut error], [limit], [shutdown]] = [register::HARDWARE_ERROR_STATUS, register::TEMPERATURE_LIMIT, register::SHUTDOWN].map(|at| servo.get(at));
        if temperature > limit {
            error |= hardware_error::OVERHEATING;
        }
        if !(low..=high).contains(&voltage) {
            error |= hardware_error::INPUT_VOLTAGE;
        }
        servo.set(register::HARDWARE_ERROR_STATUS, [error]);
        if error & shutdown != 0 {
            servo.set(register::TORQUE_ENABLE, [0]);
        }
    }

    /// Lets simulated time go by, for the servos' watchdogs. The bus's own time is part of it.
    pub fn pass_time(&mut self, us: u32) {
        self.servos.iter_mut().for_each(|servo| servo.pass_time(us));
    }

    /// Turns every servo that pushes towards its goal at no more than its no-load speed, as if
    /// packets went on meanwhile.
    pub fn advance(&mut self, seconds: f64) {
        let step = (xl330::NO_LOAD_RAD_S * seconds * f64::from(TICKS_PER_TURN) / std::f64::consts::TAU) as i32;
        for servo in &mut self.servos {
            if let Some(goal) = servo.goal_ticks() {
                let present = i32::from_le_bytes(servo.get(register::PRESENT_POSITION));
                servo.set(register::PRESENT_POSITION, (present + (goal - present).clamp(-step, step)).to_le_bytes());
            }
        }
    }

    fn random(&mut self) -> u32 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        self.random
    }

    /// Passes a packet over the wire; false when it is lost.
    fn carry(&mut self, packet: &mut [u8]) -> bool {
        self.elapsed_us += self.latency_us;
        let roll = self.random();
        let fault = match self.faults.pop_front() {
            Some(fault) => fault,
            None if roll % 1000 < self.fault_per_mille => Some(if roll & 0x10000 == 0 { Fault::Drop } else { Fault::Corrupt }),
            None if self.drop_per_mille > 0 && self.random() % 1000 < u32::from(self.drop_per_mille) => Some(Fault::Drop),
            None => None,
        };
        if fault == Some(Fault::Corrupt) {
            let bit = self.random() as usize % (packet.len() * 8);
            packet[bit / 8] ^= 1 << (bit % 8);
        }
        fault != Some(Fault::Drop) && self.latency_us <= self.timeout_us
    }

    fn answer(&mut self, id: u8, error: u8, data: &[u8]) -> Result<(), DxlError> {
        let mut out = [0; MAX_PACKET];
        let alert = self.servo(id).is_some_and(|servo| servo.get(register::HARDWARE_ERROR_STATUS) != [0]);
        let error = error | if alert { 0x80 } else { 0 };
        let len = encode(id, instruction::STATUS, std::iter::once(error).chain(data.iter().copied()), &mut out)?;
        if self.carry(&mut out[..len]) {
            self.output.extend_from_slice(&out[..len]);
        }
        Ok(())
    }

    fn read_answer(&mut self, id: u8, address: u16, len: u16) -> Result<(), DxlError> {
        let mut copy = [0; TABLE_LEN];
        let Some(servo) = self.reach(id) else { return Ok(()) };
        match servo.slice(address, usize::from(len)) {
            Some(data) => {
                let copy = &mut copy[..data.len()];
                copy.copy_from_slice(data);
                self.answer(id, 0, copy)
            }
            None => self.answer(id, refusal::DATA_LENGTH, &[]),
        }
    }
}

impl MockServoBus {
    /// All listed servos' answer in one packet. Each waits for the one before it, so it ends at the
    /// first that is not there or whose firmware does not know the instruction.
    fn fast_answer(&mut self, ids: &[u8], address: u16, len: u16) {
        let mut out = [0; 2 * MAX_PACKET];
        let length = 1 + ids.len() * (usize::from(len) + FAST_OVERHEAD);
        let mut end = PREFIX + 1;
        if PREFIX + length > out.len() {
            return;
        }
        out[..4].copy_from_slice(&HEADER);
        out[4] = BROADCAST;
        out[5..PREFIX].copy_from_slice(&(length as u16).to_le_bytes());
        out[PREFIX] = instruction::STATUS;
        for &id in ids {
            let Some(servo) = self.reach(id).filter(|servo| servo.get(register::FIRMWARE_VERSION) >= [46]) else { break };
            let alert = servo.get(register::HARDWARE_ERROR_STATUS) != [0];
            let Some(data) = servo.slice(address, usize::from(len)) else { break };
            out[end..end + 2].copy_from_slice(&[if alert { 0x80 } else { 0 }, id]);
            end += 2;
            out[end..end + data.len()].copy_from_slice(data);
            end += data.len();
            let crc = crc16(&out[..end]);
            out[end..end + 2].copy_from_slice(&crc.to_le_bytes());
            end += 2;
        }
        if end > PREFIX + 1 && self.carry(&mut out[..end]) {
            self.output.extend_from_slice(&out[..end]);
        }
    }
}

impl ServoTransport for MockServoBus {
    fn discard_input(&mut self) {
        self.output.clear();
        self.read = 0;
    }

    fn send(&mut self, packet: &[u8]) -> Result<(), DxlError> {
        let mut copy = [0; MAX_PACKET];
        let wire = copy.get_mut(..packet.len()).ok_or(DxlError::TooLong)?;
        wire.copy_from_slice(packet);
        let packet = wire;
        if !self.carry(packet) {
            return Ok(());
        }
        let Scan::Packet { id, instruction, params, .. } = scan(packet) else { return Ok(()) };
        let params = &packet[params];
        // Any instruction feeds every watchdog, whomever it is for.
        self.servos.iter_mut().for_each(|servo| servo.quiet_us = 0);
        let word = |at: usize| u16::from_le_bytes([params[at], params[at + 1]]);
        match instruction {
            instruction::PING => {
                if let Some(servo) = self.reach(id) {
                    let ([low, high], [firmware]) = (servo.get(register::MODEL_NUMBER), servo.get(register::FIRMWARE_VERSION));
                    self.answer(id, 0, &[low, high, firmware])?;
                }
            }
            instruction::READ if params.len() == 4 => self.read_answer(id, word(0), word(2))?,
            instruction::WRITE if params.len() > 2 => {
                if let Some(error) = self.write(id, word(0), &params[2..]) {
                    self.answer(id, error, &[])?;
                }
            }
            instruction::REBOOT => {
                if self.reach(id).is_some() {
                    self.answer(id, 0, &[])?;
                    self.reach(id).into_iter().for_each(MockServo::restart);
                }
            }
            instruction::SYNC_READ if params.len() > 4 => {
                for &id in &params[4..] {
                    self.read_answer(id, word(0), word(2))?;
                }
            }
            instruction::FAST_SYNC_READ if params.len() > 4 => self.fast_answer(&params[4..], word(0), word(2)),
            instruction::SYNC_WRITE if params.len() > 4 => {
                let len = usize::from(word(2));
                for entry in params[4..].chunks_exact(len + 1) {
                    // Nothing answers a sync write, refused or not.
                    _ = self.write(entry[0], word(0), &entry[1..]);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn receive(&mut self, into: &mut [u8]) -> Result<usize, DxlError> {
        let unread = &self.output[self.read..];
        if unread.is_empty() {
            self.elapsed_us += self.timeout_us;
        }
        let count = unread.len().min(into.len());
        into[..count].copy_from_slice(&unread[..count]);
        self.read += count;
        Ok(count)
    }

    fn busy_us(&self) -> u64 {
        self.elapsed_us
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::behavior::{DuckCommand, DuckMode, StopCause};
    use crate::cad::{DuckDimensions, Joint, DEFAULT_POSE};
    use crate::control::{GaitController, Robot};
    use crate::imu::ImuSample;

    fn joints() -> [JointServo; JOINTS] {
        std::array::from_fn(|i| JointServo { id: i as u8 + 1, reversed: i % 2 == 1, zero_ticks: 2048 + i as i32, min_rad: -1.2, max_rad: 0.9, max_rad_s: 8., max_torque_nm: 0.4 })
    }

    const TICK_RAD: f32 = TAU / TICKS_PER_TURN as f32;

    fn bus() -> ServoBus<MockServoBus> {
        ServoBus::new(MockServoBus::new(joints().map(|j| j.id)), joints())
    }

    fn encoded(id: u8, instruction: u8, params: &[u8]) -> Vec<u8> {
        let mut out = [0; MAX_PACKET];
        let len = encode(id, instruction, params.iter().copied(), &mut out).unwrap();
        out[..len].to_vec()
    }

    /// The example packets of the vendor's protocol page, CRC included.
    #[test]
    fn writes_and_reads_the_published_packets() {
        let examples: [(u8, u8, &[u8], &[u8]); 8] = [
            (1, 0x01, &[], &[0xff, 0xff, 0xfd, 0, 1, 3, 0, 1, 0x19, 0x4e]),
            (1, 0x55, &[0, 6, 4, 0x26], &[0xff, 0xff, 0xfd, 0, 1, 7, 0, 0x55, 0, 6, 4, 0x26, 0x65, 0x5d]),
            (1, 0x02, &[0x84, 0, 4, 0], &[0xff, 0xff, 0xfd, 0, 1, 7, 0, 2, 0x84, 0, 4, 0, 0x1d, 0x15]),
            (1, 0x55, &[0, 0xa6, 0, 0, 0], &[0xff, 0xff, 0xfd, 0, 1, 8, 0, 0x55, 0, 0xa6, 0, 0, 0, 0x8c, 0xc0]),
            (1, 0x03, &[0x74, 0, 0, 2, 0, 0], &[0xff, 0xff, 0xfd, 0, 1, 9, 0, 3, 0x74, 0, 0, 2, 0, 0, 0xca, 0x89]),
            (1, 0x55, &[0], &[0xff, 0xff, 0xfd, 0, 1, 4, 0, 0x55, 0, 0xa1, 0x0c]),
            (0xfe, 0x82, &[0x84, 0, 4, 0, 1, 2], &[0xff, 0xff, 0xfd, 0, 0xfe, 9, 0, 0x82, 0x84, 0, 4, 0, 1, 2, 0xce, 0xfa]),
            (
                0xfe,
                0x83,
                &[0x74, 0, 4, 0, 1, 0x96, 0, 0, 0, 2, 0xaa, 0, 0, 0],
                &[0xff, 0xff, 0xfd, 0, 0xfe, 0x11, 0, 0x83, 0x74, 0, 4, 0, 1, 0x96, 0, 0, 0, 2, 0xaa, 0, 0, 0, 0x82, 0x87],
            ),
        ];
        for (id, instruction, params, packet) in examples {
            assert_eq!(encoded(id, instruction, params), packet);
            let mut bytes = packet.to_vec();
            let Scan::Packet { skip, id: got_id, instruction: got, params: range } = scan(&mut bytes) else { panic!("{packet:x?}") };
            assert_eq!((skip, got_id, got, &bytes[range]), (packet.len(), id, instruction, params));
        }
    }

    #[test]
    fn stuffing_round_trips_and_hides_headers() {
        let payloads: [&[u8]; 7] = [
            &[0xff, 0xff, 0xfd],
            &[0xff, 0xff, 0xfd, 0xfd, 0x00],
            &[0xff, 0xff, 0xff, 0xfd, 0xff, 0xff, 0xfd],
            &[0xff, 0xff, 0xfd, 0x00, 1, 3, 0, 1, 0x19, 0x4e],
            &[0xff, 0xfd, 0xff, 0xff],
            &[0xff, 0xff, 0xfd, 0xff, 0xff, 0xfd, 0xff, 0xff, 0xfd],
            &[],
        ];
        for payload in payloads {
            let mut bytes = encoded(7, instruction::WRITE, payload);
            assert!(!bytes[4..].windows(4).any(|w| w == HEADER), "a header inside {bytes:x?}");
            assert_eq!(usize::from(bytes[5]), bytes.len() - PREFIX);
            let Scan::Packet { params, .. } = scan(&mut bytes) else { panic!("{payload:x?}") };
            assert_eq!(&bytes[params], payload);
        }
        assert_eq!(encode(1, 3, std::iter::repeat_n(0, MAX_PACKET), &mut [0; MAX_PACKET]), Err(DxlError::TooLong));
    }

    #[test]
    fn scan_resynchronises() {
        let good = encoded(3, instruction::STATUS, &[0, 9]);
        let mut noisy = [&[0x12, 0xff, 0xff][..], &good].concat();
        assert!(matches!(scan(&mut noisy), Scan::Packet { id: 3, skip, .. } if skip == 3 + good.len()));
        for end in 0..good.len() {
            assert!(matches!(scan(&mut good[..end].to_vec()), Scan::Incomplete { .. }), "{end}");
        }
        for bit in 0..good.len() * 8 {
            let mut bad = good.clone();
            bad[bit / 8] ^= 1 << (bit % 8);
            assert!(!matches!(scan(&mut bad), Scan::Packet { .. }), "bit {bit}");
        }
        let mut lengthless = [0xff, 0xff, 0xfd, 0, 1, 2, 0, 0, 0];
        assert_eq!(scan(&mut lengthless), Scan::Damaged { skip: 4 });
    }

    #[test]
    fn units_and_limits() {
        let joint = joints()[1];
        for rad in [-1.2, -0.3, 0., 0.9] {
            assert!((joint.radians(joint.ticks(rad)) - rad).abs() <= TAU / 4096. / 2. + 1e-6);
        }
        assert_eq!(joint.ticks(std::f32::consts::FRAC_PI_2), 2049 - 1024);
        assert_eq!(joint.ticks(-1e12), i32::MAX);
        assert!(joint.ticks(0.5) < joint.ticks(-0.5));
        assert_eq!(joint.limit_goal(5., 0.85, 0.02), Some(0.9));
        assert_eq!(joint.limit_goal(-1., 0., 0.02), Some(-0.16));
        assert_eq!((joint.limit_goal(f32::NAN, 0., 0.02), joint.limit_goal(0., 0., -0.02), joint.limit_goal(0., 0., f32::NAN)), (None, None, None));
        assert_eq!(joint.current_limit_ma(), 1129);
        assert_eq!(JointServo { max_torque_nm: 99., ..joint }.current_limit_ma(), xl330::MAX_CURRENT_MA);
    }

    #[test]
    fn fourteen_joints_go_where_they_are_sent() {
        let mut bus = bus();
        assert_eq!(bus.ping(5), Ok(ServoIdentity { model: xl330::MODEL_NUMBER, firmware: 48 }));
        assert_eq!(bus.ping(99), Err(DxlError::Timeout { id: 99 }));
        assert_eq!(bus.read::<4>(1, 5000), Err(DxlError::Refused { id: 1, error: 5 }));
        bus.enable(800).unwrap();
        assert_eq!(bus.write(2, register::OPERATING_MODE, [3]), Err(DxlError::Refused { id: 2, error: 7 }));
        let mut goals = std::array::from_fn(|i| i as f32 * 0.1 - 0.6);
        goals[3] = 50.;
        goals[4] = -50.;
        bus.write_goals(&goals).unwrap();
        for ((health, joint), goal) in bus.health.iter().zip(joints()).zip(goals) {
            assert!((health.goal_rad - goal.clamp(-1.2, 0.9)).abs() < TICK_RAD, "what is told is what was sent: {health:?}");
            assert_eq!(Some(health.goal_rad), bus.transport.goal(&joint));
        }
        bus.transport.advance(1.);
        let readings = bus.read_joints().unwrap().map(Option::unwrap);
        for (i, (reading, goal)) in readings.iter().zip(goals).enumerate() {
            let reachable = goal.clamp(-1.2, 0.9);
            assert!((reading.position_rad - reachable).abs() < 0.001, "joint {i}: {} for {reachable}", reading.position_rad);
        }
        goals[6] = f32::NAN;
        assert_eq!(bus.write_goals(&goals), Err(DxlError::NotFinite { joint: 6 }));
        bus.release().unwrap();
        assert_eq!(bus.transport.goal(&joints()[0]), None);
    }

    /// The vendor's example of a Fast Sync Read: four bytes at 132 of servos 3, 7 and 4.
    const FAST_ANSWER: [u8; 32] = [
        0xff, 0xff, 0xfd, 0, 0xfe, 0x19, 0, 0x55, 0, 3, 0xa6, 0, 0, 0, 0x84, 0x08, //
        0, 7, 0x1f, 0x08, 0, 0, 0x16, 0xca, 0, 4, 0xff, 0x03, 0, 0, 0xd1, 0x9e,
    ];

    fn fast(bytes: &[u8]) -> (FastScan, Vec<(u8, u8, i32)>) {
        let mut out = Vec::new();
        let found = scan_fast(bytes, &[3, 7, 4], 0, |id, error, data| out.push((id, error, i32::from_le_bytes(*data))));
        (found, out)
    }

    #[test]
    fn a_fast_answer_is_read_as_far_as_it_is_right() {
        assert_eq!(
            encoded(0xfe, instruction::FAST_SYNC_READ, &[0x84, 0, 4, 0, 3, 7, 4]),
            [0xff, 0xff, 0xfd, 0, 0xfe, 0x0a, 0, 0x8a, 0x84, 0, 4, 0, 3, 7, 4, 0x20, 0xf2]
        );
        let all = [(3, 0, 166), (7, 0, 2079), (4, 0, 1023)];
        assert_eq!(fast(&FAST_ANSWER), (FastScan { skip: 0, taken: 3, complete: true, damaged: false }, all.to_vec()));
        // Behind noise and the request's echo.
        let noisy = [&[9, 0xff, 0xff], &encoded(0xfe, instruction::FAST_SYNC_READ, &[0x84, 0, 4, 0, 3, 7, 4])[..], &FAST_ANSWER].concat();
        let (found, got) = fast(&noisy);
        assert_eq!((found.skip, &got[..]), (noisy.len() - FAST_ANSWER.len(), &all[..]));
        // Cut anywhere, the whole devices before the cut count.
        for end in 0..FAST_ANSWER.len() {
            let (found, got) = fast(&FAST_ANSWER[..end]);
            let whole = end.saturating_sub(8) / 8;
            assert_eq!((found, &got[..]), (FastScan { skip: if end < 8 { end.saturating_sub(7) } else { 0 }, taken: whole, complete: false, damaged: false }, &all[..whole]), "cut at {end}");
        }
        // As a port brings it, byte by byte: each device is handed out once.
        let (mut taken, mut seen) = (0, Vec::new());
        for end in 0..=FAST_ANSWER.len() {
            taken = scan_fast(&FAST_ANSWER[..end], &[3, 7, 4], taken, |id, _, _: &[u8; 4]| seen.push(id)).taken;
        }
        assert_eq!(seen, [3, 7, 4]);
        // Any flipped bit: nothing wrong is ever taken, nor anything behind it.
        for bit in 0..FAST_ANSWER.len() * 8 {
            let mut bad = FAST_ANSWER;
            bad[bit / 8] ^= 1 << (bit % 8);
            let (found, got) = fast(&bad);
            let before = (bit / 64).saturating_sub(1);
            assert_eq!((found.taken, &got[..]), (before, &all[..before]), "bit {bit}");
            // In the header only another length still shows an answer.
            assert_eq!(found.damaged, bit >= 64 || (40..56).contains(&bit), "bit {bit}");
            assert_eq!(found.complete, bit >= 64, "bit {bit}");
        }
        // Another servo's answer where the second's should be, its checksums right.
        let mut other = FAST_ANSWER;
        other[17] = 9;
        let crc = crc16(&other[..22]).to_le_bytes();
        other[22..24].copy_from_slice(&crc);
        assert_eq!(fast(&other), (FastScan { skip: 0, taken: 1, complete: true, damaged: true }, all[..1].to_vec()));
    }

    #[test]
    fn fast_and_plain_reads_agree() {
        let mut bus = whole_bus();
        bus.enable(900).unwrap();
        // The third joint's bytes look like a header: in this answer they come as they are.
        for (i, joint) in joints().into_iter().chain([beak()]).enumerate() {
            bus.transport.set_joint(&joint, JointReading { position_rad: 0.05 * i as f32, velocity_rad_s: i as f32 - 7., torque_nm: 0.01 * i as f32, alert: false });
        }
        bus.transport.servo_mut(3).unwrap().set(register::PRESENT_VELOCITY, [0xff, 0xff, 0xfd, 0x00]);
        let plain = bus.read_joints().unwrap();
        let (health, before) = (bus.health, bus.stats);
        bus.fast_sync_read = true;
        assert_eq!(bus.read_joints().unwrap(), plain);
        assert!(plain.iter().all(Option::is_some) && plain[2].unwrap().velocity_rad_s.abs() > 1000.);
        assert_eq!(bus.health, health);
        assert_eq!((bus.stats.tx_packets - before.tx_packets, bus.stats.rx_packets - before.rx_packets), (1, 1), "one packet each way");
        assert_eq!((bus.stats.timeouts, bus.stats.crc_errors), (before.timeouts, before.crc_errors));
        // An alert goes with the servo it is about.
        bus.transport.servo_mut(5).unwrap().set(register::HARDWARE_ERROR_STATUS, [hardware_error::OVERLOAD]);
        let alerts = bus.read_joints().unwrap().map(|reading| reading.unwrap().alert);
        assert_eq!(alerts, std::array::from_fn(|i| i == 4));
    }

    #[test]
    fn a_fast_read_that_fails_is_followed_by_a_plain_one() {
        let mut bus = whole_bus();
        bus.enable(900).unwrap();
        bus.fast_sync_read = true;
        // Lost, damaged, and an answer lost: every joint and the beak are there all the same.
        for faults in [vec![Some(Fault::Drop)], vec![Some(Fault::Corrupt)], vec![None, Some(Fault::Drop)], vec![None, Some(Fault::Corrupt)]] {
            let lost = faults.last() == Some(&Some(Fault::Drop));
            bus.transport.faults = faults.into();
            assert!(bus.read_joints().unwrap().iter().all(Option::is_some));
            assert!(bus.health[JOINTS].online);
            // Damage may be to the beak's part alone, the last: it is asked for its health, as ever.
            assert!(!lost || bus.suspects == 0);
            poll_all(&mut bus);
            assert_eq!(bus.suspects, 0);
        }
        // A joint that is gone cuts the answer short; it alone is missing.
        bus.transport.set_disconnected(1 << 3);
        let readings = bus.read_joints().unwrap();
        assert!((0..JOINTS).all(|i| readings[i].is_some() == (i != 3)));
        assert!(bus.suspects >> JOINTS & 1 == 0, "the beak answered");
        bus.transport.set_disconnected(1 << (BEAK_SERVO_ID - 1));
        let sent = bus.stats.tx_packets;
        assert!(bus.read_joints().unwrap().iter().all(Option::is_some));
        assert_eq!(bus.stats.tx_packets - sent, 1, "the joints are before the beak");
        // Firmware from before the instruction.
        bus.transport.set_disconnected(0);
        bus.transport.servo_mut(1).unwrap().table[usize::from(register::FIRMWARE_VERSION)] = 45;
        assert!(bus.read_joints().unwrap().iter().all(Option::is_some));
    }

    /// The robot's whole round: fifteen servos and the board with the body's IMU, twelve bytes each.
    #[test]
    fn sixteen_devices_answer_in_one_packet() {
        const IMU: u8 = 100;
        let ids: [u8; SERVOS + 1] = std::array::from_fn(|i| if i < SERVOS { i as u8 + 1 } else { IMU });
        let mut bus = ServoBus::new(MockServoBus::new(ids), joints());
        let block: [u8; 12] = [0xff, 0xff, 0xfd, 0x00, 0xfe, 0xff, 0xff, 0xfd, 0xfd, 0x55, 1, 2];
        bus.transport.servo_mut(IMU).unwrap().set(124, block);
        let mut seen = Vec::new();
        assert_eq!(bus.fast_sync_read(124, &ids, |id, error, data: &[u8; 12]| seen.push((id, error, *data))), Ok(16));
        assert_eq!(seen.iter().map(|(id, ..)| *id).collect::<Vec<_>>(), ids);
        assert_eq!(seen[SERVOS], (IMU, 0, block));
        assert_eq!((bus.stats.tx_packets, bus.stats.rx_packets, bus.stats.timeouts), (1, 1, 0));
        let mut refused = |ids: &[u8]| bus.fast_sync_read(0, ids, |_, _, _: &[u8; 12]| ());
        assert_eq!(refused(&[1; 60]), Err(DxlError::TooLong));
        assert_eq!(refused(&[1, 2, 1]), Err(DxlError::SharedId { id: 1 }));
        assert_eq!(refused(&[1, BROADCAST]), Err(DxlError::ReservedId { id: BROADCAST }));
        assert_eq!(refused(&[]), Ok(0));
        assert_eq!(bus.stats.tx_packets, 1, "none of these is sent");
    }

    /// A half-duplex line that brings an answer in pieces, and notes what is sent into it.
    struct Pieces {
        bus: MockServoBus,
        size: usize,
        /// Changes the answer to a Fast Sync Read on its way.
        meddle: fn(&mut Vec<u8>),
        sent: Vec<u8>,
        overlaps: usize,
    }

    impl ServoTransport for Pieces {
        /// What has not arrived yet cannot be thrown away.
        fn discard_input(&mut self) {}

        fn send(&mut self, packet: &[u8]) -> Result<(), DxlError> {
            self.overlaps += usize::from(self.bus.read < self.bus.output.len());
            self.bus.discard_input();
            self.sent.push(packet[PREFIX]);
            self.bus.send(packet)?;
            if packet[PREFIX] == instruction::FAST_SYNC_READ {
                (self.meddle)(&mut self.bus.output);
            }
            Ok(())
        }

        fn receive(&mut self, into: &mut [u8]) -> Result<usize, DxlError> {
            let size = self.size.min(into.len());
            self.bus.receive(&mut into[..size])
        }
    }

    #[test]
    fn nothing_is_sent_into_an_answer_still_arriving() {
        const BLOCK: usize = READING_LEN + FAST_OVERHEAD;
        fn restamp(answer: &mut [u8], block: usize) {
            let end = PREFIX + 1 + (block + 1) * BLOCK - 2;
            let crc = crc16(&answer[..end]).to_le_bytes();
            answer[end..end + 2].copy_from_slice(&crc);
        }
        // What becomes of the answer, whether it counts as damage, and the requests it takes.
        let cases: [(fn(&mut Vec<u8>), bool, usize); 9] = [
            (|_| (), false, 1),
            (|answer| answer[12] ^= 1, true, 2),
            (|answer| answer[8 + 6 * BLOCK + 5] ^= 1, true, 2),
            // Another id in the first place, and another length, longer and shorter.
            (|answer| { answer[9] = 77; restamp(answer, 0) }, true, 2),
            (|answer| answer[6] = 1, true, 2),
            (|answer| answer[5] = 30, true, 2),
            // Bytes lost out of the middle, and an answer that is not there: silence tells.
            (|answer| _ = answer.drain(40..43), true, 2),
            (|answer| answer.clear(), false, 2),
            // More noise in front than there is room for.
            (|answer| _ = answer.splice(0..0, [0xff; 600]), false, 1),
        ];
        for (case, (meddle, damage, requests)) in cases.into_iter().enumerate() {
            for size in [1, 7, 22, 64, 512] {
                let line = Pieces { bus: MockServoBus::new(1..=BEAK_SERVO_ID), size, meddle, sent: Vec::new(), overlaps: 0 };
                let mut bus = ServoBus::new(line, joints()).with_beak(beak());
                bus.enable(900).unwrap();
                bus.fast_sync_read = true;
                bus.transport.sent.clear();
                let before = bus.stats;
                assert!(bus.read_joints().unwrap().iter().all(Option::is_some), "{case}, {size}");
                assert_eq!(bus.transport.overlaps, 0, "{case}, {size}");
                assert_eq!(bus.transport.sent, [instruction::FAST_SYNC_READ, instruction::SYNC_READ][..requests], "{case}, {size}");
                assert_eq!(bus.stats.crc_errors - before.crc_errors, u64::from(damage), "{case}, {size}");
                assert_eq!(bus.stats.timeouts - before.timeouts, u64::from(requests == 2 && !damage), "{case}, {size}");
            }
        }
    }

    /// So much noise in front that the driver gives up before the damaged answer behind it has passed.
    #[test]
    fn a_line_that_stays_busy_is_not_sent_into() {
        let noisy = |answer: &mut Vec<u8>| {
            assert_eq!(answer.len(), 218);
            answer[12] ^= 1;
            answer.splice(0..0, [0xff; 900]);
        };
        let line = Pieces { bus: MockServoBus::new(1..=BEAK_SERVO_ID), size: 1, meddle: noisy, sent: Vec::new(), overlaps: 0 };
        let mut bus = ServoBus::new(line, joints()).with_beak(beak());
        bus.enable(900).unwrap();
        bus.fast_sync_read = true;
        bus.transport.sent.clear();
        assert_eq!(bus.read_joints(), Err(DxlError::BusBusy));
        assert!(bus.transport.bus.read < bus.transport.bus.output.len(), "the answer is still arriving");
        assert_eq!((&bus.transport.sent[..], bus.transport.overlaps), (&[instruction::FAST_SYNC_READ][..], 0));
        // Once the line is silent the joints are read again.
        while bus.transport.receive(&mut [0; 64]).unwrap() > 0 {}
        bus.transport.meddle = |_| ();
        assert!(bus.read_joints().unwrap().iter().all(Option::is_some));
        assert_eq!(bus.transport.overlaps, 0);
    }

    /// A servo's own refusal comes with a right checksum: it is no reading, and no damage.
    #[test]
    fn a_refusal_in_a_fast_answer_is_no_reading() {
        let refuse = |answer: &mut Vec<u8>| {
            answer[8] = refusal::DATA_RANGE;
            // Every checksum behind it covers it.
            for end in (1..=SERVOS).map(|blocks| 6 + blocks * (READING_LEN + FAST_OVERHEAD)) {
                let crc = crc16(&answer[..end]).to_le_bytes();
                answer[end..end + 2].copy_from_slice(&crc);
            }
        };
        let line = Pieces { bus: MockServoBus::new(1..=BEAK_SERVO_ID), size: 9, meddle: refuse, sent: Vec::new(), overlaps: 0 };
        let mut bus = ServoBus::new(line, joints()).with_beak(beak());
        bus.enable(900).unwrap();
        let ids: [u8; SERVOS] = std::array::from_fn(|i| i as u8 + 1);
        let mut errors = Vec::new();
        assert_eq!(bus.fast_sync_read(register::PRESENT_CURRENT, &ids, |id, error, _: &[u8; READING_LEN]| errors.push((id, error))), Ok(SERVOS));
        assert_eq!(errors[..2], [(1, refusal::DATA_RANGE), (2, 0)]);
        // The joint is asked again, alone.
        bus.fast_sync_read = true;
        bus.attempts = 1;
        let readings = bus.read_joints().unwrap();
        assert!((0..JOINTS).all(|i| readings[i].is_some() == (i > 0)));
        bus.attempts = 2;
        assert!(bus.read_joints().unwrap().iter().all(Option::is_some));
        assert_eq!((bus.stats.crc_errors, bus.transport.overlaps), (0, 0));
    }

    #[test]
    fn gains_go_out_in_one_packet() {
        let mut bus = whole_bus();
        bus.enable(900).unwrap();
        let sent = bus.stats.tx_packets;
        bus.write_gains(50).unwrap();
        assert_eq!(bus.stats.tx_packets - sent, 1);
        let gain = |bus: &ServoBus<MockServoBus>, joint: JointServo| bus.transport.drive(&joint).unwrap().0;
        assert!(joints().iter().all(|joint| gain(&bus, *joint) == 50));
        assert_eq!(gain(&bus, beak()), 900);
        bus.write_gains(u16::MAX).unwrap();
        assert_eq!(gain(&bus, joints()[13]), xl330::MAX_POSITION_P_GAIN);
        bus.resume().unwrap();
        assert_eq!(gain(&bus, joints()[0]), 900);
    }

    #[test]
    fn joints_move_no_faster_than_they_may() {
        let mut bus = recorded_bus();
        bus.enable(900).unwrap();
        let far: [f32; JOINTS] = std::array::from_fn(|i| if i % 2 == 0 { 5. } else { -5. });
        let goals = |bus: &ServoBus<Recorder>| -> [f32; JOINTS] { std::array::from_fn(|i| bus.health[i].goal_rad) };
        let most = 8. * 0.02 + TICK_RAD / 2.;
        let mut last = goals(&bus);
        for step in 0..20 {
            // Packets that the port refuses move nothing on, and nobody catches up on them.
            bus.transport.lose = if step % 3 == 1 { Box::new(|_| Loss::Port) } else { Box::new(|_| Loss::None) };
            let sent = bus.move_joints(&far, 0.02);
            assert_eq!(sent.is_err(), step % 3 == 1);
            let now = goals(&bus);
            assert!(now.iter().zip(last).all(|(a, b)| (a - b).abs() <= if sent.is_ok() { most } else { 0. }), "{step}");
            last = now;
        }
        for (i, joint) in joints().iter().enumerate() {
            let end = if i % 2 == 0 { joint.max_rad } else { joint.min_rad };
            assert!((last[i] - end).abs() <= TICK_RAD, "{i}: {}", last[i]);
        }
        let mut bad = far;
        bad[4] = f32::NAN;
        assert_eq!(bus.move_joints(&bad, 0.02), Err(DxlError::NotFinite { joint: 4 }));
        assert_eq!((bus.move_joints(&far, f32::INFINITY), bus.move_joints(&far, -1.)), (Err(DxlError::BadPeriod), Err(DxlError::BadPeriod)));
        assert_eq!(goals(&bus), last);
    }

    #[test]
    fn lost_and_damaged_answers_are_asked_for_again() {
        let mut bus = bus();
        // The request arrives; servo 1's answer is damaged, servo 3's is lost.
        bus.transport.faults = [None, Some(Fault::Corrupt), None, Some(Fault::Drop)].into();
        assert!(bus.read_joints().unwrap().iter().all(Option::is_some));
        // A lost request.
        bus.transport.faults = [Some(Fault::Drop)].into();
        assert!(bus.write(1, register::GOAL_POSITION, [0; 4]).is_ok());
        // A servo that is not there leaves the others readable.
        bus.transport.servos.remove(4);
        let readings = bus.read_joints().unwrap();
        assert!(readings.iter().enumerate().all(|(i, reading)| reading.is_some() == (i != 4)));
        // Answers slower than the time-out are none.
        bus.transport.latency_us = 5000;
        assert_eq!(bus.ping(1), Err(DxlError::Timeout { id: 1 }));
    }

    fn beak() -> JointServo {
        JointServo { id: BEAK_SERVO_ID, reversed: true, zero_ticks: 2048, min_rad: 0., max_rad: 0.6, max_rad_s: 8., max_torque_nm: 0.2 }
    }

    fn whole_bus() -> ServoBus<MockServoBus> {
        ServoBus::new(MockServoBus::new(1..=BEAK_SERVO_ID), joints()).with_beak(beak())
    }

    fn poll_all(bus: &mut ServoBus<MockServoBus>) -> Vec<usize> {
        (0..SERVOS).filter_map(|_| bus.poll_health().unwrap()).collect()
    }

    #[test]
    fn the_beak_opens_and_the_joints_do_without_it() {
        let mut bus = whole_bus();
        bus.enable(800).unwrap();
        bus.write_beak(0.5, 1.).unwrap();
        bus.transport.advance(1.);
        assert!(bus.read_joints().unwrap().iter().all(Option::is_some));
        assert!(bus.health[JOINTS].online && (bus.health[JOINTS].angle_rad - 0.3).abs() < 0.001, "{:?}", bus.health[JOINTS]);
        let goal = bus.health[JOINTS].goal_rad;
        for open in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(bus.write_beak(open, 1.), Err(DxlError::NotFinite { joint: JOINTS }));
        }
        for seconds in [f32::NAN, f32::INFINITY, -0.02] {
            assert_eq!(bus.write_beak(1., seconds), Err(DxlError::BadPeriod));
        }
        assert_eq!(bus.health[JOINTS].goal_rad, goal);
        bus.write_beak(9., 0.02).unwrap();
        assert!((bus.health[JOINTS].goal_rad - 0.46).abs() < TICK_RAD, "no faster than it may");
        bus.write_beak(9., 1.).unwrap();
        assert!((bus.health[JOINTS].goal_rad - 0.6).abs() < TICK_RAD);
        // Unplugged: the joints still answer, at one time-out until a poll finds the beak gone.
        bus.transport.set_disconnected(1 << (BEAK_SERVO_ID - 1));
        let before = bus.stats;
        assert!(bus.read_joints().unwrap().iter().all(Option::is_some));
        assert_eq!((bus.stats.dropped, bus.stats.timeouts, bus.stats.retries), (before.dropped + 1, before.timeouts + 1, before.retries));
        poll_all(&mut bus);
        assert!(!bus.health[JOINTS].online);
        let before = bus.stats;
        assert!(bus.read_joints().unwrap().iter().all(Option::is_some));
        assert_eq!(bus.stats.timeouts, before.timeouts, "nobody waits for it any more");
        // Plugged in again it is set up and holds.
        bus.transport.set_disconnected(0);
        assert_eq!(bus.transport.goal(&beak()), None);
        poll_all(&mut bus);
        assert!(bus.health[JOINTS].online && bus.transport.goal(&beak()).is_some());
        // Even when it was gone too shortly for anyone to miss it.
        bus.transport.servo_mut(BEAK_SERVO_ID).unwrap().set(register::TORQUE_ENABLE, [0]);
        poll_all(&mut bus);
        assert!(bus.transport.goal(&beak()).is_some());
        bus.release().unwrap();
        poll_all(&mut bus);
        assert_eq!(bus.transport.goal(&beak()), None, "a released beak stays so");
    }

    #[test]
    fn health_goes_round_and_faults_are_counted() {
        let mut bus = whole_bus();
        bus.enable(800).unwrap();
        for id in 1..=BEAK_SERVO_ID {
            bus.transport.set_supply(id, 4.8, 30. + f64::from(id));
        }
        for turn in 0..SERVOS {
            assert_eq!(bus.health[turn].temp_c, 0.);
            bus.poll_health().unwrap();
            assert_eq!((bus.health[turn].temp_c, bus.health[turn].voltage_v, bus.health[turn].hw_error), (31. + turn as f32, 4.8, 0));
        }
        assert_eq!((bus.stats.timeouts, bus.stats.retries, bus.stats.dropped, bus.stats.crc_errors), (0, 0, 0, 0));
        assert!(bus.stats.tx_packets > 0 && bus.stats.rx_packets > 0);
        // One damaged answer: seen, and asked for again.
        bus.transport.faults = [None, Some(Fault::Corrupt)].into();
        bus.ping(1).unwrap();
        assert_eq!((bus.stats.timeouts, bus.stats.retries, bus.stats.dropped), (1, 1, 0));
        // Drops alone: retried, none of them damaged.
        let damaged = bus.stats.crc_errors;
        bus.transport.drop_per_mille = 50;
        (0..200).for_each(|_| _ = bus.read_joints().unwrap());
        assert!(bus.stats.retries > 20 && bus.stats.timeouts >= bus.stats.retries, "{:?}", bus.stats);
        assert_eq!(bus.stats.crc_errors, damaged);
        // An unplugged joint is lost, and only that one.
        bus.transport.drop_per_mille = 0;
        bus.transport.set_disconnected(1 << 4);
        let (before, readings) = (bus.stats, bus.read_joints().unwrap());
        assert!(readings.iter().enumerate().all(|(i, reading)| reading.is_some() == (i != 4) && bus.health[i].online == (i != 4)));
        assert_eq!((bus.stats.dropped, bus.stats.retries), (before.dropped + 1, before.retries + 2));
        assert_eq!(bus.transport.goal(&joints()[4]), None);
        // Too hot: it says so, lets go, and does not take the torque back when it cools.
        bus.transport.set_supply(1, 5., 71.);
        assert!(bus.read_joints().unwrap()[0].unwrap().alert);
        assert_eq!(bus.transport.goal(&joints()[0]), None);
        bus.write(1, register::TORQUE_ENABLE, [1]).unwrap();
        assert_eq!((bus.transport.goal(&joints()[0]), bus.read(1, register::TORQUE_ENABLE)), (None, Ok([0])));
        bus.sync_write(register::TORQUE_ENABLE, [(1, [1])]).unwrap();
        assert_eq!((bus.transport.goal(&joints()[0]), bus.read(1, register::TORQUE_ENABLE)), (None, Ok([0])));
        // Nor does writing over the error, on its own or on the way.
        for (at, data) in [(register::TORQUE_ENABLE, &[1, 0, 0, 0, 2, 0, 0][..]), (register::HARDWARE_ERROR_STATUS, &[0]), (register::PRESENT_POSITION, &[0; 4]), (register::MODEL_NUMBER, &[0; 2])] {
            assert_eq!(bus.transport.servo_mut(1).unwrap().write(at, data), Err(refusal::ACCESS));
        }
        assert_eq!((bus.transport.goal(&joints()[0]), bus.read(1, register::HARDWARE_ERROR_STATUS)), (None, Ok([hardware_error::OVERHEATING])));
        bus.transport.set_disconnected(0);
        assert_eq!(bus.resume(), Err(DxlError::ShutDown { id: 1, error: hardware_error::OVERHEATING }));
        bus.transport.set_supply(1, 3., 40.);
        poll_all(&mut bus);
        assert_eq!(bus.health[0].hw_error, hardware_error::OVERHEATING | hardware_error::INPUT_VOLTAGE);
        // Only a restart helps, and the torque is still not on then.
        bus.transport.set_supply(1, 5., 40.);
        bus.reboot(1).unwrap();
        assert_eq!((bus.read(1, register::HARDWARE_ERROR_STATUS), bus.transport.goal(&joints()[0])), (Ok([0]), None));
        bus.write(1, register::TORQUE_ENABLE, [1]).unwrap();
        assert!(bus.transport.goal(&joints()[0]).is_some());
    }

    #[test]
    fn a_joint_without_its_torque_is_told_of() {
        let mut bus = whole_bus();
        bus.enable(800).unwrap();
        bus.read_joints().unwrap();
        assert!(poll_all(&mut bus).is_empty());
        // Silent for one reading: it is the first to be asked, wherever the round is.
        bus.transport.set_disconnected(1 << 9);
        bus.read_joints().unwrap();
        bus.transport.set_disconnected(0);
        bus.read_joints().unwrap();
        assert_eq!(bus.poll_health(), Ok(Some(9)));
        // Too short for any reading to miss: the round comes by.
        bus.enable(800).unwrap();
        bus.transport.set_disconnected(1 << 2);
        bus.transport.set_disconnected(0);
        assert_eq!(poll_all(&mut bus), [2]);
        // Limp on purpose is nothing to tell.
        bus.release().unwrap();
        assert!(poll_all(&mut bus).is_empty());
    }

    #[test]
    fn a_stranger_on_the_beaks_id_is_left_alone() {
        let mut bus = whole_bus();
        let stranger = |bus: &mut ServoBus<MockServoBus>| bus.transport.servo_mut(BEAK_SERVO_ID).unwrap().clone();
        bus.transport.servo_mut(BEAK_SERVO_ID).unwrap().set(register::MODEL_NUMBER, 1190u16.to_le_bytes());
        let before = stranger(&mut bus).table;
        bus.enable(800).unwrap();
        assert_eq!((bus.health[JOINTS].online, bus.beak_fault()), (false, Some(DxlError::WrongModel { id: BEAK_SERVO_ID, model: 1190 })));
        bus.write_beak(1., 1.).unwrap();
        poll_all(&mut bus);
        bus.release().unwrap();
        bus.resume().unwrap();
        assert_eq!(stranger(&mut bus).table, before, "not one write");
        assert!(joints().iter().all(|joint| bus.transport.goal(joint).is_some()) && poll_all(&mut bus).is_empty());
        // The right one in its place is taken on.
        bus.transport.servo_mut(BEAK_SERVO_ID).unwrap().set(register::MODEL_NUMBER, xl330::MODEL_NUMBER.to_le_bytes());
        poll_all(&mut bus);
        assert!(bus.health[JOINTS].online && bus.beak_fault().is_none() && bus.transport.goal(&beak()).is_some());
        // In a joint's place a stranger stops everything.
        bus.transport.servo_mut(4).unwrap().set(register::MODEL_NUMBER, 1190u16.to_le_bytes());
        assert_eq!(bus.enable(800), Err(DxlError::WrongModel { id: 4, model: 1190 }));
    }

    #[test]
    fn an_id_given_twice_is_refused() {
        let mut bus = ServoBus::new(MockServoBus::new(1..=BEAK_SERVO_ID), joints()).with_beak(JointServo { id: 6, ..beak() });
        bus.enable(800).unwrap();
        assert_eq!((bus.health[JOINTS].online, bus.beak_fault()), (false, Some(DxlError::SharedId { id: 6 })));
        bus.write_beak(1., 1.).unwrap();
        assert!(poll_all(&mut bus).is_empty() && bus.read_joints().unwrap().iter().all(Option::is_some));
        // Joint 6 keeps its own goal and limits.
        assert!(bus.transport.goal(&joints()[5]).unwrap().abs() < 0.01);
        assert_eq!(bus.read(6, register::GOAL_CURRENT), Ok(joints()[5].current_limit_ma().to_le_bytes()));
        bus.joints[7].id = 1;
        assert_eq!(bus.enable(800), Err(DxlError::SharedId { id: 1 }));
    }

    #[test]
    fn stored_settings_are_put_right_before_any_goal() {
        let mut bus = whole_bus();
        for id in [3, BEAK_SERVO_ID] {
            let servo = bus.transport.servo_mut(id).unwrap();
            servo.set(register::DRIVE_MODE, [xl330::TORQUE_ON_BY_GOAL | 1]);
            servo.set(register::SHUTDOWN, [0]);
            servo.set(register::TEMPERATURE_LIMIT, [100]);
            servo.set(register::MAX_VOLTAGE_LIMIT, 60u16.to_le_bytes());
        }
        // As it comes, a goal alone makes it push.
        bus.sync_write(register::GOAL_POSITION, [(3, 0i32.to_le_bytes())]).unwrap();
        assert!(bus.transport.goal(&joints()[2]).is_some());
        bus.transport.set_disconnected(1 << 2);
        bus.transport.set_disconnected(0);
        // Set up with the torque off, neither pushes before it is told to.
        for (slot, servo) in [(2, joints()[2]), (JOINTS, beak())] {
            let found = bus.identify(slot, servo).unwrap();
            bus.set_up(slot, servo, &found).unwrap();
            assert_eq!((bus.transport.goal(&servo), bus.read(servo.id, register::DRIVE_MODE)), (None, Ok([0])));
            assert_eq!((bus.read(servo.id, register::SHUTDOWN), bus.read(servo.id, register::TEMPERATURE_LIMIT)), (Ok([53]), Ok([70])));
            assert_eq!(bus.read(servo.id, register::MAX_VOLTAGE_LIMIT), Ok(60u16.to_le_bytes()), "a stricter limit stays");
        }
        bus.enable(800).unwrap();
        assert!(bus.transport.goal(&beak()).is_some());
    }

    #[test]
    fn the_watchdog_stops_a_servo_nobody_talks_to() {
        let mut bus = whole_bus();
        bus.enable(800).unwrap();
        bus.transport.drop_per_mille = 1000;
        bus.release().unwrap();
        bus.transport.pass_time(99_000);
        assert!(bus.transport.goal(&joints()[0]).is_some());
        bus.transport.pass_time(1000);
        assert!(joints().iter().chain([&beak()]).all(|servo| bus.transport.goal(servo).is_none()));
        bus.transport.drop_per_mille = 0;
        assert_eq!(bus.read(1, register::BUS_WATCHDOG), Ok([xl330::WATCHDOG_TRIPPED]));
        // It takes no goal and no new time until it is cleared.
        for refused in [bus.write(1, register::GOAL_POSITION, [0; 4]), bus.write(1, register::BUS_WATCHDOG, [5])] {
            assert_eq!(refused, Err(DxlError::Refused { id: 1, error: 4 }));
        }
        bus.resume().unwrap();
        assert!(joints().iter().chain([&beak()]).all(|servo| bus.transport.goal(servo).is_some()));
        // Tripped behind the driver's back, a joint is told of and the beak set up again.
        bus.transport.pass_time(100_000);
        assert_eq!(poll_all(&mut bus), (0..JOINTS).collect::<Vec<_>>());
        assert!(bus.transport.goal(&beak()).is_some());
        // Packets to anyone keep them all going.
        (0..20).for_each(|_| {
            bus.ping(1).unwrap();
            bus.transport.pass_time(90_000);
        });
        assert!(bus.transport.goal(&beak()).is_some());
    }

    #[test]
    fn an_unplugged_servo_forgets_all_but_its_stored_settings() {
        let mut bus = whole_bus();
        bus.enable(800).unwrap();
        bus.write_goals(&[0.5; JOINTS]).unwrap();
        bus.transport.set_joint(&joints()[0], JointReading { velocity_rad_s: 3., torque_nm: 0.2, ..Default::default() });
        bus.transport.set_supply(2, 5., 90.);
        bus.transport.set_disconnected(0b11);
        assert_eq!(bus.transport.disconnected_mask(), 0b11);
        bus.transport.advance(1.);
        let present = |bus: &ServoBus<MockServoBus>, i: usize| joints()[i].radians(i32::from_le_bytes(bus.transport.servos[i].get(register::PRESENT_POSITION)));
        assert!(present(&bus, 0).abs() < 0.01 && (present(&bus, 2) - 0.5).abs() < 0.01, "only the third is driven");
        bus.transport.set_disconnected(0);
        for (id, joint) in [(1, joints()[0]), (2, joints()[1])] {
            assert_eq!((bus.transport.goal(&joint), bus.read(id, register::HARDWARE_ERROR_STATUS), bus.read(id, register::BUS_WATCHDOG)), (None, Ok([0]), Ok([0])));
            assert_eq!(bus.read(id, register::POSITION_P_GAIN), Ok(400u16.to_le_bytes()));
            assert_eq!(bus.read(id, register::PRESENT_CURRENT), Ok([0; 6]), "neither current nor speed");
            assert_eq!(bus.read(id, register::OPERATING_MODE), Ok([xl330::CURRENT_BASED_POSITION_MODE]));
        }
        assert!((present(&bus, 0) - joints()[0].radians(i32::from_le_bytes(bus.read(1, register::GOAL_POSITION).unwrap()))).abs() < 1e-6);
    }

    #[test]
    fn a_shut_down_beak_is_left_off_until_it_restarts() {
        let mut bus = whole_bus();
        bus.enable(800).unwrap();
        bus.transport.set_supply(BEAK_SERVO_ID, 5., 90.);
        bus.transport.set_supply(BEAK_SERVO_ID, 5., 30.);
        for gone in [false, true] {
            bus.health[JOINTS].online = !gone;
            let sent = bus.stats.tx_packets;
            assert!(poll_all(&mut bus).is_empty());
            assert_eq!(bus.stats.tx_packets, sent + 2 * SERVOS as u64, "asked, not set up");
            assert_eq!((bus.transport.goal(&beak()), bus.health[JOINTS].hw_error), (None, hardware_error::OVERHEATING));
        }
        bus.reboot(BEAK_SERVO_ID).unwrap();
        poll_all(&mut bus);
        assert!(bus.transport.goal(&beak()).is_some() && bus.health[JOINTS].online);
    }

    #[test]
    fn a_noisy_bus_never_reports_a_wrong_position() {
        let mut bus = bus();
        bus.transport.fault_per_mille = 100;
        for (i, joint) in joints().iter().enumerate() {
            bus.transport.set_joint(joint, JointReading { position_rad: i as f32 * 0.05, ..Default::default() });
        }
        let mut lost = 0;
        for _ in 0..200 {
            for (i, reading) in bus.read_joints().unwrap().iter().enumerate() {
                match reading {
                    Some(reading) => assert!((reading.position_rad - i as f32 * 0.05).abs() < 0.001),
                    None => lost += 1,
                }
            }
        }
        assert!(lost < 2800 / 50, "{lost} of 2800 readings lost after retries");
    }

    /// What becomes of a request on the [`Recorder`]'s line.
    #[derive(Clone, Copy, PartialEq)]
    enum Loss {
        None,
        Request,
        Answer,
        /// The port refuses it.
        Port,
        /// It arrives at a servo that has just shut itself down.
        ShutDown,
    }

    /// A request as it was sent, and which servos (id n is bit n) push once it is carried out.
    struct Sent {
        id: u8,
        instruction: u8,
        params: Vec<u8>,
        pushing: u32,
    }

    impl Sent {
        fn address(&self) -> u16 {
            self.params.get(..2).map_or(0, |at| u16::from_le_bytes([at[0], at[1]]))
        }

        /// What it writes at `address` to servo `id`, by either kind of write.
        fn written(&self, id: u8, address: u16) -> Option<&[u8]> {
            self.writes().find(|(to, ..)| *to == id).filter(|_| self.address() == address).map(|(_, data)| data)
        }

        /// The servos written to, with the data.
        fn writes(&self) -> impl Iterator<Item = (u8, &[u8])> {
            let (single, sync) = (self.instruction == instruction::WRITE, self.instruction == instruction::SYNC_WRITE);
            let len = if sync { usize::from(self.params[2]) + 1 } else { 1 };
            let entries = if sync { &self.params[4..] } else { &[] };
            single.then(|| (self.id, &self.params[2..])).into_iter().chain(entries.chunks_exact(len).map(|entry| (entry[0], &entry[1..])))
        }
    }

    /// The simulated bus with every request noted, and losses by what the request is.
    struct Recorder {
        bus: MockServoBus,
        sent: Vec<Sent>,
        lose: Box<dyn FnMut(&Sent) -> Loss>,
    }

    impl Recorder {
        fn new(bus: MockServoBus) -> Self {
            Self { bus, sent: Vec::new(), lose: Box::new(|_| Loss::None) }
        }

        fn servo(&mut self, id: u8) -> &mut MockServo {
            self.bus.servo_mut(id).unwrap()
        }

        /// Another servo in this one's place, as it comes from the factory, where this one was.
        fn replace(&mut self, id: u8, change: impl FnOnce(&mut MockServo)) {
            let servo = self.servo(id);
            let present: [u8; 4] = servo.get(register::PRESENT_POSITION);
            *servo = MockServo::new(id);
            servo.set(register::PRESENT_POSITION, present);
            change(servo);
        }

        fn pushing(&self) -> u32 {
            self.bus.servos.iter().filter(|servo| servo.goal_ticks().is_some()).fold(0, |mask, servo| mask | 1 << servo.id)
        }

        fn written_to(&self, id: u8) -> usize {
            self.sent.iter().flat_map(Sent::writes).filter(|(to, _)| *to == id).count()
        }

        /// The requests that write this to the servo.
        fn at(&self, id: u8, address: u16) -> Vec<(usize, &[u8])> {
            self.sent.iter().enumerate().filter_map(|(i, sent)| Some((i, sent.written(id, address)?))).collect()
        }

        /// Whether each servo confirmed a goal before its torque came on, and pushed no sooner.
        fn goals_before_torque(&self, ids: impl IntoIterator<Item = u8>) {
            for id in ids {
                let (goal, on) = (self.at(id, register::GOAL_POSITION)[0].0, self.at(id, register::TORQUE_ENABLE).iter().find(|(_, on)| *on == [1]).unwrap().0);
                assert!(goal < on, "servo {id}: goal {goal}, torque {on}");
                assert!(self.sent[..on].iter().all(|sent| sent.pushing >> id & 1 == 0) && self.sent[on].pushing >> id & 1 == 1, "servo {id}");
            }
        }
    }

    impl ServoTransport for Recorder {
        fn discard_input(&mut self) {
            self.bus.discard_input();
        }

        fn send(&mut self, packet: &[u8]) -> Result<(), DxlError> {
            let mut copy = packet.to_vec();
            let Scan::Packet { id, instruction, params, .. } = scan(&mut copy) else { panic!("{packet:x?}") };
            let mut sent = Sent { id, instruction, params: copy[params].to_vec(), pushing: 0 };
            let loss = (self.lose)(&sent);
            if loss == Loss::ShutDown {
                self.servo(id).set(register::HARDWARE_ERROR_STATUS, [hardware_error::OVERLOAD]);
                self.servo(id).set(register::TORQUE_ENABLE, [0]);
            }
            if matches!(loss, Loss::None | Loss::Answer | Loss::ShutDown) {
                self.bus.send(packet)?;
            }
            if loss == Loss::Answer {
                self.bus.discard_input();
            }
            sent.pushing = self.pushing();
            self.sent.push(sent);
            if loss == Loss::Port { Err(DxlError::Transport("unplugged")) } else { Ok(()) }
        }

        fn receive(&mut self, into: &mut [u8]) -> Result<usize, DxlError> {
            self.bus.receive(into)
        }
    }

    fn recorded_bus() -> ServoBus<Recorder> {
        ServoBus::new(Recorder::new(MockServoBus::new(1..=BEAK_SERVO_ID)), joints()).with_beak(beak())
    }

    /// Every servo's bit in [`Sent::pushing`].
    const ALL: u32 = (1 << (SERVOS + 1)) - 2;
    const BEAK: u32 = 1 << BEAK_SERVO_ID;

    /// The robot on a recorded bus: its own control step, upright and still.
    struct Rig {
        robot: Robot<Recorder, GaitController>,
        now_us: u64,
    }

    impl Rig {
        fn new() -> Self {
            let duck = DuckDimensions::default().build().unwrap();
            let (servos, beak) = (duck.servos(), duck.beak_servo());
            let mut bus = MockServoBus::new(1..=BEAK_SERVO_ID);
            for (servo, position_rad) in servos.iter().zip(DEFAULT_POSE).chain([(&beak, 0.)]) {
                bus.set_joint(servo, JointReading { position_rad, ..Default::default() });
            }
            let robot = Robot::start(ServoBus::new(Recorder::new(bus), servos).with_beak(beak), GaitController::new(&duck), 800).unwrap();
            Self { robot, now_us: 0 }
        }

        fn tick(&mut self, mode: DuckMode) -> Result<(), DxlError> {
            self.robot.control.brain.command(DuckCommand { mode, ..Default::default() }, self.now_us).unwrap();
            let imu = ImuSample { orientation_us: Some(self.now_us), gyro_us: Some(self.now_us), ..Default::default() };
            let result = self.robot.tick(self.now_us, &imu);
            self.now_us += 20_000;
            self.robot.bus.transport.bus.advance(0.02);
            result
        }

        fn ticks(&mut self, count: usize, mode: DuckMode) {
            (0..count).for_each(|_| self.tick(mode).unwrap());
            assert_eq!(self.robot.control.brain.mode(), mode);
        }

        fn line(&mut self) -> &mut Recorder {
            &mut self.robot.bus.transport
        }

        /// Turns a servo by hand.
        fn turn(&mut self, slot: usize, position_rad: f32) {
            let servo = self.robot.bus.joints.get(slot).copied().or(self.robot.bus.beak).unwrap();
            self.line().bus.set_joint(&servo, JointReading { position_rad, ..Default::default() });
        }

        fn stopped(&self) -> Option<StopCause> {
            self.robot.control.telemetry.stop
        }
    }

    #[test]
    fn torque_loss_counts_without_the_voltage() {
        let mut rig = Rig::new();
        rig.ticks(20, DuckMode::Stand);
        // Joint 4 loses its power for a tick, and then every question for a voltage is lost.
        rig.line().bus.set_disconnected(1 << 3);
        rig.ticks(1, DuckMode::Stand);
        rig.line().bus.set_disconnected(0);
        rig.line().sent.clear();
        rig.line().lose = Box::new(|sent| if sent.address() == register::PRESENT_INPUT_VOLTAGE { Loss::Request } else { Loss::None });
        rig.tick(DuckMode::Stand).unwrap();
        assert_eq!(rig.line().sent.iter().filter(|sent| sent.address() == register::PRESENT_INPUT_VOLTAGE).count(), 3);
        assert_eq!((rig.stopped(), rig.line().pushing()), (Some(StopCause::ServoFault), 0));
        // The same for a tripped watchdog and an error, and when the port itself fails.
        for loss in [Loss::Request, Loss::Answer, Loss::Port] {
            for (address, value) in [(register::TORQUE_ENABLE, 0), (register::BUS_WATCHDOG, xl330::WATCHDOG_TRIPPED), (register::HARDWARE_ERROR_STATUS, hardware_error::OVERLOAD)] {
                let mut bus = recorded_bus();
                bus.enable(800).unwrap();
                bus.transport.servo(1).set(address, [value]);
                bus.transport.lose = Box::new(move |sent| if sent.address() == register::PRESENT_INPUT_VOLTAGE { loss } else { Loss::None });
                assert_eq!(bus.poll_health(), Ok(Some(0)));
            }
        }
    }

    #[test]
    fn a_flaky_servo_does_not_hold_up_the_round() {
        // The beak's motion is lost every time, though it says it is well: always suspect.
        let mut bus = whole_bus();
        bus.enable(800).unwrap();
        bus.transport.servo_mut(12).unwrap().set(register::TORQUE_ENABLE, [0]);
        let found = (0..SERVOS).find_map(|_| {
            bus.transport.faults = [None; SERVOS].into_iter().chain([Some(Fault::Drop)]).collect();
            bus.read_joints().unwrap();
            assert_eq!(bus.suspects, 1 << JOINTS);
            bus.poll_health().unwrap()
        });
        assert_eq!(found, Some(11));
        // So with a joint that never says how it is. It stays suspect, and is asked every time.
        let mut bus = recorded_bus();
        bus.enable(800).unwrap();
        bus.suspects = 1 << 2;
        bus.transport.servo(12).set(register::TORQUE_ENABLE, [0]);
        bus.transport.lose = Box::new(|sent| if sent.id == 3 { Loss::Answer } else { Loss::None });
        assert_eq!((0..SERVOS).find_map(|_| bus.poll_health().unwrap()), Some(11));
        assert_eq!(bus.suspects, 1 << 2);
        bus.transport.lose = Box::new(|_| Loss::None);
        bus.transport.servo(3).set(register::TORQUE_ENABLE, [0]);
        assert_eq!((bus.poll_health(), bus.suspects), (Ok(Some(2)), 0));
    }

    #[test]
    fn it_wakes_as_it_was_left_and_moves_on_gently() {
        let mut rig = Rig::new();
        rig.ticks(3, DuckMode::Idle);
        rig.ticks(3, DuckMode::Limp);
        // Turned by hand after the last reading: a knee, and the beak.
        let (knee, turned) = (Joint::LeftKnee as usize, 0.1);
        assert!(DEFAULT_POSE[knee] - turned > 0.5);
        rig.turn(knee, turned);
        rig.turn(JOINTS, 0.4);
        let mut held = DEFAULT_POSE;
        held[knee] = turned;
        rig.line().sent.clear();
        rig.ticks(2, DuckMode::Idle);
        let (joints, beak) = (rig.robot.bus.joints, rig.robot.bus.beak.unwrap());
        rig.line().goals_before_torque(1..=BEAK_SERVO_ID);
        let radians = |servo: &JointServo, data: &[u8]| servo.radians(i32::from_le_bytes(data.try_into().unwrap()));
        let goals = |rig: &mut Rig, servo: &JointServo| -> Vec<f32> { rig.line().at(servo.id, register::GOAL_POSITION).iter().map(|(_, data)| radians(servo, data)).collect() };
        for (joint, held) in joints.iter().zip(held) {
            let goals = goals(&mut rig, joint);
            assert_eq!(goals.len(), 2, "the hold, then the first goal: {goals:?}");
            assert!((goals[0] - held).abs() < TICK_RAD, "{joint:?} holds at {} and not {held}", goals[0]);
            assert!((goals[1] - goals[0]).abs() < 0.024 + TICK_RAD, "{joint:?} goes on at {goals:?}");
        }
        assert!(goals(&mut rig, &joints[knee])[1] > turned + 0.02, "and it does go on");
        let jaw = goals(&mut rig, &beak);
        assert!((jaw[0] - 0.4).abs() < TICK_RAD && jaw.windows(2).all(|pair| (pair[1] - pair[0]).abs() < 8. * 0.02 + TICK_RAD), "{jaw:?}");
    }

    #[test]
    fn a_joint_outside_its_range_is_not_pushed_back() {
        let mut rig = Rig::new();
        rig.ticks(3, DuckMode::Idle);
        rig.ticks(3, DuckMode::Limp);
        let knee = Joint::LeftKnee as usize;
        let servo = rig.robot.bus.joints[knee];
        rig.turn(knee, servo.max_rad + 0.1);
        rig.line().sent.clear();
        let ticks = servo.ticks(servo.max_rad + 0.1);
        assert_eq!(rig.tick(DuckMode::Idle), Err(DxlError::OutOfRange { id: servo.id, ticks }));
        assert_eq!(rig.stopped(), Some(StopCause::ServoFault));
        assert!(rig.line().at(servo.id, register::GOAL_POSITION).is_empty() && rig.line().sent.iter().all(|sent| sent.pushing == 0));
        // Turned back, and told to, it gets up. A joint against its stop is close enough.
        rig.turn(knee, servo.max_rad + 0.02);
        rig.robot.control.brain.reset();
        rig.ticks(1, DuckMode::Limp);
        rig.ticks(1, DuckMode::Idle);
        assert_eq!(rig.line().pushing(), ALL);
        // The beak out of its range stays off, and the joints do without it.
        let mut bus = recorded_bus();
        bus.transport.bus.set_joint(&beak(), JointReading { position_rad: 0.8, ..Default::default() });
        bus.enable(800).unwrap();
        assert_eq!((bus.transport.pushing(), bus.health[JOINTS].online), (ALL & !BEAK, false));
    }

    #[test]
    fn a_servo_changed_while_limp_is_checked_like_the_first() {
        let limp = || {
            let mut bus = recorded_bus();
            bus.enable(800).unwrap();
            bus.release().unwrap();
            bus.transport.sent.clear();
            bus
        };
        // Another model in a joint's place: nothing is written, to it or to anyone.
        let mut bus = limp();
        bus.transport.replace(4, |servo| servo.set(register::MODEL_NUMBER, 1190u16.to_le_bytes()));
        assert_eq!(bus.resume(), Err(DxlError::WrongModel { id: 4, model: 1190 }));
        assert!(bus.transport.sent.iter().all(|sent| sent.writes().next().is_none()));
        bus.release().unwrap();
        assert_eq!((bus.transport.written_to(4), bus.transport.written_to(5), bus.transport.pushing()), (0, 1, 0));
        // In the beak's place: the joints go on without it, and it is never written to.
        let mut bus = limp();
        bus.transport.replace(BEAK_SERVO_ID, |servo| servo.set(register::MODEL_NUMBER, 1190u16.to_le_bytes()));
        bus.suspects = 1 << JOINTS;
        bus.resume().unwrap();
        bus.write_beak(1., 1.).unwrap();
        (0..2 * SERVOS).for_each(|_| assert_eq!((bus.poll_health(), bus.suspects), (Ok(None), 0)));
        bus.release().unwrap();
        assert_eq!((bus.beak_fault(), bus.transport.written_to(BEAK_SERVO_ID)), (Some(DxlError::WrongModel { id: BEAK_SERVO_ID, model: 1190 }), 0));
        // The right model, set to push as soon as it gets a goal, and with its settings all its own.
        let mut bus = limp();
        for id in [4, BEAK_SERVO_ID] {
            bus.transport.replace(id, |servo| servo.set(register::DRIVE_MODE, [xl330::TORQUE_ON_BY_GOAL]));
        }
        bus.resume().unwrap();
        bus.transport.goals_before_torque(1..=BEAK_SERVO_ID);
        assert_eq!(bus.transport.pushing(), ALL);
        for (id, servo) in [(4, joints()[3]), (BEAK_SERVO_ID, beak())] {
            assert_eq!((bus.read(id, register::DRIVE_MODE), bus.read(id, register::OPERATING_MODE)), (Ok([0]), Ok([xl330::CURRENT_BASED_POSITION_MODE])));
            assert_eq!(bus.read(id, register::MAX_POSITION_LIMIT), Ok(servo.tick_limits().1.to_le_bytes()));
        }
        // The robot stops on it.
        let mut rig = Rig::new();
        rig.ticks(3, DuckMode::Limp);
        rig.line().replace(4, |servo| servo.set(register::MODEL_NUMBER, 1190u16.to_le_bytes()));
        rig.line().sent.clear();
        assert_eq!(rig.tick(DuckMode::Idle), Err(DxlError::WrongModel { id: 4, model: 1190 }));
        rig.ticks(5, DuckMode::EmergencyStop);
        assert_eq!((rig.stopped(), rig.line().pushing(), rig.line().written_to(4)), (Some(StopCause::ServoFault), 0, 0));
    }

    #[test]
    fn a_servo_that_listens_to_anothers_id_is_refused() {
        for resuming in [false, true] {
            for (id, secondary) in [(3, 6), (6, 3), (3, BEAK_SERVO_ID), (BEAK_SERVO_ID, 6)] {
                let mut bus = recorded_bus();
                if resuming {
                    bus.enable(800).unwrap();
                    bus.release().unwrap();
                    bus.transport.sent.clear();
                }
                bus.transport.replace(id, |servo| servo.set(register::SECONDARY_ID, [secondary]));
                let result = if resuming { bus.resume() } else { bus.enable(800) };
                assert_eq!(result, Err(DxlError::SecondaryId { id, secondary }));
                assert!(bus.transport.sent.iter().all(|sent| sent.writes().next().is_none() && sent.pushing == 0));
            }
        }
        // Its own id, or one that nobody has, harms no one.
        let mut bus = recorded_bus();
        bus.transport.servo(3).set(register::SECONDARY_ID, [3]);
        bus.transport.servo(4).set(register::SECONDARY_ID, [77]);
        bus.enable(800).unwrap();
        // Such a beak plugged in while the duck stands gets the joint's goals: the duck must stop.
        bus.transport.bus.set_disconnected(1 << (BEAK_SERVO_ID - 1));
        bus.read_joints().unwrap();
        assert_eq!(bus.poll_health(), Ok(None));
        bus.transport.replace(BEAK_SERVO_ID, |servo| servo.set(register::SECONDARY_ID, [6]));
        let sixth = |servo: &mut MockServo| -> [u8; 4] { servo.get(register::GOAL_POSITION) };
        bus.write_goals(&[0.5; JOINTS]).unwrap();
        assert_eq!(sixth(bus.transport.servo(BEAK_SERVO_ID)), sixth(bus.transport.servo(6)), "it hears what is meant for the other");
        assert_eq!((0..SERVOS).find_map(|_| bus.poll_health().unwrap()), Some(JOINTS));
        assert_eq!(bus.beak_fault(), Some(DxlError::SecondaryId { id: BEAK_SERVO_ID, secondary: 6 }));
        bus.release().unwrap();
        assert_eq!(bus.resume(), Err(DxlError::SecondaryId { id: BEAK_SERVO_ID, secondary: 6 }));
        assert_eq!(bus.transport.pushing(), 0);
    }

    #[test]
    fn ids_no_servo_can_have_are_not_even_asked() {
        for id in [253, 254, 255] {
            let mut bus = recorded_bus();
            bus.joints[13].id = id;
            assert_eq!(bus.enable(800), Err(DxlError::ReservedId { id }));
            assert!(bus.transport.sent.iter().all(|sent| sent.id != id && sent.writes().next().is_none()));
            // The beak's is its own trouble.
            let mut bus = ServoBus::new(Recorder::new(MockServoBus::new(1..=BEAK_SERVO_ID)), joints()).with_beak(JointServo { id, ..beak() });
            bus.enable(800).unwrap();
            assert_eq!((bus.beak_fault(), bus.transport.pushing()), (Some(DxlError::ReservedId { id }), ALL & !BEAK));
            assert!(bus.transport.sent.iter().all(|sent| sent.id != id && sent.instruction != instruction::SYNC_WRITE));
        }
    }

    #[test]
    fn a_torque_that_fails_half_way_is_taken_back() {
        for slot in [0, 1, 13] {
            for loss in [Loss::Request, Loss::Answer, Loss::Port] {
                let id = slot as u8 + 1;
                let (failing, timeout) = (move |sent: &Sent| if sent.written(id, register::TORQUE_ENABLE) == Some(&[1]) && sent.instruction == instruction::WRITE { loss } else { Loss::None }, DxlError::Timeout { id });
                let error = if loss == Loss::Port { DxlError::Transport("unplugged") } else { timeout };
                let mut bus = recorded_bus();
                bus.transport.lose = Box::new(failing);
                assert_eq!(bus.enable(800), Err(error));
                assert_eq!(bus.transport.pushing(), 0);
                let most = bus.transport.sent.iter().map(|sent| sent.pushing.count_ones()).max();
                assert_eq!(most, Some(slot as u32 + u32::from(loss == Loss::Answer)), "those before it did push");
                // The robot, getting up: it stops, stays limp, and gets up when it can and is told to.
                let mut rig = Rig::new();
                rig.ticks(3, DuckMode::Limp);
                rig.line().lose = Box::new(failing);
                assert_eq!(rig.tick(DuckMode::Idle), Err(error));
                assert_eq!((rig.stopped(), rig.line().pushing()), (Some(StopCause::ServoFault), 0));
                rig.line().lose = Box::new(|_| Loss::None);
                rig.ticks(3, DuckMode::EmergencyStop);
                assert!(rig.tick(DuckMode::Idle).is_ok() && rig.line().pushing() == 0, "a new command alone is not enough");
                rig.robot.control.brain.reset();
                rig.ticks(1, DuckMode::Limp);
                rig.ticks(1, DuckMode::Idle);
                assert_eq!(rig.line().pushing(), ALL);
            }
        }
    }

    #[test]
    fn a_goal_the_port_did_not_take_is_not_told_of() {
        let mut bus = recorded_bus();
        bus.enable(800).unwrap();
        let before = bus.health;
        bus.transport.lose = Box::new(|_| Loss::Port);
        assert!(bus.write_goals(&[0.5; JOINTS]).is_err() && bus.write_beak(1., 0.02).is_err());
        assert_eq!(bus.health, before);
    }

    #[test]
    fn a_beak_shut_down_behind_a_fault_is_left_off() {
        let mut bus = recorded_bus();
        bus.transport.servo(BEAK_SERVO_ID).set(register::MODEL_NUMBER, 1190u16.to_le_bytes());
        bus.enable(800).unwrap();
        // The right one comes in its place, with an error standing.
        bus.transport.replace(BEAK_SERVO_ID, |servo| servo.set(register::HARDWARE_ERROR_STATUS, [hardware_error::OVERLOAD]));
        (0..2 * SERVOS).for_each(|_| assert_eq!(bus.poll_health(), Ok(None)));
        assert_eq!((bus.transport.written_to(BEAK_SERVO_ID), bus.health[JOINTS].hw_error, bus.beak_fault()), (0, hardware_error::OVERLOAD, None));
        bus.reboot(BEAK_SERVO_ID).unwrap();
        (0..SERVOS).for_each(|_| assert_eq!(bus.poll_health(), Ok(None)));
        assert_eq!(bus.transport.pushing(), ALL);
    }

    #[test]
    fn a_beak_that_would_do_as_a_joint_is_told_never_wakes_with_it() {
        const SHADOW: DxlError = DxlError::SecondaryId { id: BEAK_SERVO_ID, secondary: 6 };
        // Nothing is written to anyone, so the shadow's registers stay and no servo pushes.
        fn refused(bus: &mut ServoBus<Recorder>) {
            bus.transport.sent.clear();
            let before = bus.transport.servo(BEAK_SERVO_ID).table;
            assert_eq!(bus.resume(), Err(SHADOW));
            assert!(bus.transport.sent.iter().all(|sent| sent.writes().next().is_none() && sent.pushing == 0));
            assert_eq!((bus.transport.servo(BEAK_SERVO_ID).table, bus.transport.servo(BEAK_SERVO_ID).torque_on()), (before, false));
        }
        for model in [xl330::MODEL_NUMBER, 1190] {
            // Plugged in while the duck is limp, where there was none.
            let mut bus = recorded_bus();
            bus.transport.bus.set_disconnected(1 << (BEAK_SERVO_ID - 1));
            bus.enable(800).unwrap();
            assert_eq!((bus.health[JOINTS].online, bus.beak_fault()), (false, None));
            bus.release().unwrap();
            let shadow = |servo: &mut MockServo| {
                servo.set(register::MODEL_NUMBER, model.to_le_bytes());
                servo.set(register::SECONDARY_ID, [6]);
            };
            bus.transport.replace(BEAK_SERVO_ID, shadow);
            refused(&mut bus);
            // Silent afterwards, it may still listen.
            bus.transport.lose = Box::new(|sent| if sent.id == BEAK_SERVO_ID { Loss::Answer } else { Loss::None });
            (0..2).for_each(|_| refused(&mut bus));
            // Read again and found harmless, of whatever model, it holds up nobody.
            bus.transport.lose = Box::new(|_| Loss::None);
            bus.transport.servo(BEAK_SERVO_ID).set(register::SECONDARY_ID, [0xff]);
            bus.resume().unwrap();
            assert_eq!(bus.transport.pushing(), if model == 1190 { ALL & !BEAK } else { ALL });
            // Plugged in while the duck stands, it stops the duck.
            bus.transport.replace(BEAK_SERVO_ID, shadow);
            assert_eq!((0..SERVOS).find_map(|_| bus.poll_health().unwrap()), Some(JOINTS));
        }
    }

    #[test]
    fn another_model_with_a_second_id_gets_no_write_when_the_others_let_go() {
        for (id, secondary) in [(4, 6), (BEAK_SERVO_ID, 6)] {
            let shadow = DxlError::SecondaryId { id, secondary };
            let mut rig = Rig::new();
            rig.ticks(3, DuckMode::Limp);
            rig.line().replace(id, |servo| {
                servo.set(register::MODEL_NUMBER, 1190u16.to_le_bytes());
                servo.set(register::SECONDARY_ID, [secondary]);
            });
            rig.line().sent.clear();
            assert_eq!(rig.tick(DuckMode::Idle), Err(shadow));
            rig.ticks(5, DuckMode::EmergencyStop);
            assert_eq!((rig.stopped(), rig.line().pushing()), (Some(StopCause::ServoFault), 0));
            // Silence does not make it one of the duck's.
            rig.line().lose = Box::new(move |sent| if sent.id == id { Loss::Answer } else { Loss::None });
            assert_eq!(rig.robot.bus.resume(), Err(shadow));
            rig.robot.bus.release().unwrap();
            assert_eq!(rig.line().written_to(id), 0);
            assert!(rig.line().written_to(1) > 0, "the others are let go");
            // The right model in its place is let go too, though its second id still blocks waking.
            rig.line().lose = Box::new(|_| Loss::None);
            rig.line().replace(id, |servo| servo.set(register::SECONDARY_ID, [secondary]));
            assert_eq!(rig.robot.bus.resume(), Err(shadow));
            rig.robot.bus.release().unwrap();
            assert_eq!(rig.line().written_to(id), 1);
        }
    }

    #[test]
    fn a_failing_port_does_not_hide_a_limp_joint() {
        let failed = DxlError::Transport("unplugged");
        let mut bus = recorded_bus();
        bus.enable(800).unwrap();
        bus.suspects = 1 << JOINTS;
        bus.transport.servo(12).set(register::TORQUE_ENABLE, [0]);
        bus.transport.lose = Box::new(|sent| if sent.id == BEAK_SERVO_ID { Loss::Port } else { Loss::None });
        for _ in 0..11 {
            assert_eq!(bus.poll_health(), Err(failed));
        }
        assert_eq!((bus.poll_health(), bus.suspects), (Ok(Some(11)), 1 << JOINTS));
        // The robot stops on it, whichever of its requests the port refuses.
        let refusals: [fn(&Sent) -> bool; 3] = [
            |sent| sent.id == BEAK_SERVO_ID,
            |sent| sent.instruction == instruction::SYNC_WRITE && sent.written(1, register::GOAL_POSITION).is_some(),
            |sent| sent.instruction == instruction::SYNC_WRITE && sent.written(BEAK_SERVO_ID, register::GOAL_POSITION).is_some(),
        ];
        for (i, refused) in refusals.into_iter().enumerate() {
            let mut rig = Rig::new();
            rig.ticks(3, DuckMode::Stand);
            rig.robot.bus.suspects = if i == 0 { 1 << JOINTS } else { 0 };
            rig.line().servo(12).set(register::TORQUE_ENABLE, [0]);
            rig.line().lose = Box::new(move |sent| if refused(sent) { Loss::Port } else { Loss::None });
            for _ in 0..SERVOS {
                let result = rig.tick(DuckMode::Stand);
                if rig.stopped().is_some() {
                    break;
                }
                assert_eq!(result, Err(failed), "the port's failure is told");
            }
            assert_eq!((rig.stopped(), rig.line().pushing()), (Some(StopCause::ServoFault), 0), "refusal {i}");
        }
    }

    #[test]
    fn the_first_goal_after_waking_is_gentle() {
        let hip = Joint::LeftHipYaw as usize;
        for mode in [DuckMode::Idle, DuckMode::Stand] {
            for failures in 0..3 {
                let mut rig = Rig::new();
                rig.ticks(3, DuckMode::Idle);
                rig.ticks(3, DuckMode::Limp);
                rig.turn(hip, DEFAULT_POSE[hip] + 0.2);
                // The tick that wakes it sends the joints no goal but their hold.
                rig.tick(mode).unwrap();
                let held = rig.robot.bus.health;
                rig.line().lose = Box::new(|sent| if sent.instruction == instruction::SYNC_WRITE && sent.written(1, register::GOAL_POSITION).is_some() { Loss::Port } else { Loss::None });
                for _ in 0..failures {
                    assert_eq!(rig.tick(mode), Err(DxlError::Transport("unplugged")));
                    assert!((0..JOINTS).all(|i| rig.robot.bus.health[i].goal_rad == held[i].goal_rad));
                }
                rig.line().lose = Box::new(|_| Loss::None);
                rig.ticks(1, mode);
                let steps: [f32; JOINTS] = std::array::from_fn(|i| (rig.robot.bus.health[i].goal_rad - held[i].goal_rad).abs());
                assert!(steps.iter().all(|step| *step < 0.024 + TICK_RAD), "{mode:?} after {failures} failures: {steps:?}");
                assert!(steps[hip] > 0.02, "and it does go on");
            }
        }
    }

    #[test]
    fn a_release_the_port_refused_is_followed_by_a_whole_wake_up() {
        let failed = Err(DxlError::Transport("unplugged"));
        for (found_limp, at_once) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut rig = Rig::new();
            rig.ticks(3, DuckMode::Idle);
            rig.line().lose = Box::new(|sent| if sent.instruction == instruction::SYNC_WRITE && sent.address() == register::TORQUE_ENABLE { Loss::Port } else { Loss::None });
            if found_limp {
                rig.line().servo(2).set(register::TORQUE_ENABLE, [0]);
                assert_eq!((0..SERVOS).map(|_| rig.tick(DuckMode::Idle)).find(Result::is_err), Some(failed));
            } else {
                assert_eq!(rig.tick(DuckMode::Limp), failed);
            }
            assert_eq!((rig.stopped(), rig.robot.bus.energised), (Some(StopCause::ServoFault), false));
            assert!(rig.line().pushing() != 0, "they never heard of it");
            // A servo that a goal alone would wake comes in joint 4's place.
            rig.line().replace(4, |servo| servo.set(register::DRIVE_MODE, [xl330::TORQUE_ON_BY_GOAL]));
            rig.line().lose = Box::new(|_| Loss::None);
            rig.line().sent.clear();
            if !at_once {
                rig.tick(DuckMode::Idle).unwrap();
                assert_eq!((rig.line().at(4, register::GOAL_POSITION).len(), rig.line().pushing()), (0, 0), "let go, and no goal");
            }
            // Told to get up, even before any release got through, it is set up before it gets a goal.
            rig.robot.control.brain.reset();
            rig.line().sent.clear();
            rig.ticks(2, DuckMode::Idle);
            rig.line().goals_before_torque([4]);
            assert_eq!((rig.line().at(4, register::DRIVE_MODE).len(), rig.line().pushing()), (1, ALL));
        }
    }

    #[test]
    fn a_servo_that_shuts_down_as_it_wakes_is_not_taken_for_awake() {
        let wakes = |id: u8, loss: Loss| -> Box<dyn FnMut(&Sent) -> Loss> { Box::new(move |sent| if sent.instruction == instruction::WRITE && sent.written(id, register::TORQUE_ENABLE) == Some(&[1]) { loss } else { Loss::None }) };
        for slot in [0, 1, 13] {
            let id = slot as u8 + 1;
            let mut bus = recorded_bus();
            bus.transport.lose = wakes(id, Loss::ShutDown);
            assert_eq!(bus.enable(800), Err(DxlError::ShutDown { id, error: hardware_error::OVERLOAD }));
            assert_eq!((bus.transport.pushing(), bus.energised, bus.health[slot].hw_error), (0, false, hardware_error::OVERLOAD));
        }
        // The joints do without a beak that does so, or whose answer is lost: it is told to let go.
        for loss in [Loss::ShutDown, Loss::Answer] {
            for standing in [false, true] {
                let mut bus = recorded_bus();
                if standing {
                    bus.enable(800).unwrap();
                    bus.transport.servo(BEAK_SERVO_ID).set(register::TORQUE_ENABLE, [0]);
                }
                bus.transport.lose = wakes(BEAK_SERVO_ID, loss);
                if standing {
                    // As far as the beak's turn, and no further.
                    (0..SERVOS).for_each(|_| assert_eq!(bus.poll_health(), Ok(None)));
                } else {
                    bus.enable(800).unwrap();
                }
                assert_eq!((bus.health[JOINTS].online, bus.transport.pushing()), (false, ALL & !BEAK));
                assert_eq!(bus.transport.at(BEAK_SERVO_ID, register::TORQUE_ENABLE).last().unwrap().1, [0]);
                bus.transport.lose = Box::new(|_| Loss::None);
                (0..SERVOS).for_each(|_| assert_eq!(bus.poll_health(), Ok(None)));
                assert_eq!(bus.transport.pushing(), if loss == Loss::Answer { ALL } else { ALL & !BEAK });
            }
        }
    }

    #[test]
    fn a_second_id_reaches_no_stored_setting() {
        let mut bus = bus();
        bus.transport.servo_mut(3).unwrap().set(register::SECONDARY_ID, [6]);
        let stored = |bus: &ServoBus<MockServoBus>| bus.transport.servo(3).unwrap().table[..usize::from(register::TORQUE_ENABLE)].to_vec();
        let before = stored(&bus);
        bus.write(6, register::DRIVE_MODE, [xl330::TORQUE_ON_BY_GOAL]).unwrap();
        bus.write(6, register::MAX_POSITION_LIMIT, 3000i32.to_le_bytes()).unwrap();
        bus.sync_write(register::SHUTDOWN, [(6, [0])]).unwrap();
        assert_eq!((stored(&bus), bus.read(6, register::DRIVE_MODE), bus.read(6, register::SHUTDOWN)), (before, Ok([xl330::TORQUE_ON_BY_GOAL]), Ok([0])));
        bus.write(6, register::TORQUE_ENABLE, [1]).unwrap();
        assert_eq!(bus.read(3, register::TORQUE_ENABLE), Ok([1]), "the rest it takes");
    }
}
