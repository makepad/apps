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

pub mod instruction {
    pub const PING: u8 = 0x01;
    pub const READ: u8 = 0x02;
    pub const WRITE: u8 = 0x03;
    pub const STATUS: u8 = 0x55;
    pub const SYNC_READ: u8 = 0x82;
    pub const SYNC_WRITE: u8 = 0x83;
}

/// XL330-M288-T control table addresses.
pub mod register {
    pub const MODEL_NUMBER: u16 = 0;
    pub const FIRMWARE_VERSION: u16 = 6;
    pub const RETURN_DELAY_TIME: u16 = 9;
    pub const OPERATING_MODE: u16 = 11;
    pub const TEMPERATURE_LIMIT: u16 = 31;
    pub const MAX_VOLTAGE_LIMIT: u16 = 32;
    pub const MIN_VOLTAGE_LIMIT: u16 = 34;
    pub const MAX_POSITION_LIMIT: u16 = 48;
    pub const MIN_POSITION_LIMIT: u16 = 52;
    /// The hardware errors that turn the torque off.
    pub const SHUTDOWN: u16 = 63;
    pub const TORQUE_ENABLE: u16 = 64;
    pub const HARDWARE_ERROR_STATUS: u16 = 70;
    pub const POSITION_P_GAIN: u16 = 84;
    pub const BUS_WATCHDOG: u16 = 98;
    pub const GOAL_CURRENT: u16 = 102;
    pub const GOAL_POSITION: u16 = 116;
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
    /// A goal that is NaN or infinite.
    NotFinite { joint: usize },
    /// The port itself failed.
    Transport(&'static str),
}

impl fmt::Display for DxlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Timeout { id } => write!(f, "servo {id} does not answer"),
            Self::Refused { id, error } => write!(f, "servo {id} refused the instruction (error {error})"),
            Self::Length { id } => write!(f, "servo {id} answered with the wrong length"),
            Self::TooLong => write!(f, "the packet is longer than {MAX_PACKET} bytes"),
            Self::NotFinite { joint } => write!(f, "the goal of joint {joint} is not finite"),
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
    bytes.iter().fold(0, |crc, byte| crc << 8 ^ CRC_TABLE[usize::from((crc >> 8) as u8 ^ byte)])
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

    /// The goal, inside the joint's range, as its servo's entry in a sync write.
    fn goal_entry(&self, goal: f32) -> (u8, [u8; 4]) {
        let (min, max) = self.tick_limits();
        (self.id, self.ticks(goal).clamp(min, max).to_le_bytes())
    }

    /// The nearest goal the joint may take `seconds` after `previous`: inside its range and no
    /// faster than its speed limit. `None` for a goal that is not finite.
    pub fn limit_goal(&self, goal: f32, previous: f32, seconds: f32) -> Option<f32> {
        if !goal.is_finite() {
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
    /// The last goal sent.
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
    /// The joints in their order, then the beak.
    pub health: [ServoHealth; SERVOS],
    pub stats: BusStats,
    position_p_gain: u16,
    /// The torque is meant to be on.
    energised: bool,
    /// Whose health is asked for next.
    polled: usize,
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
            health: std::array::from_fn(|i| ServoHealth { id: joints.get(i).map_or(BEAK_SERVO_ID, |joint| joint.id), ..Default::default() }),
            stats: BusStats::default(),
            position_p_gain: xl330::DEFAULT_POSITION_P_GAIN,
            energised: false,
            polled: 0,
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
        let mut result = Err(DxlError::Timeout { id });
        for attempt in 0..self.attempts {
            self.stats.retries += u64::from(attempt > 0);
            self.send(id, instruction, params.iter().copied())?;
            self.receive(|from, error, data| {
                if from != id {
                    return false;
                }
                result = match (error & 0x7f, <[u8; N]>::try_from(data)) {
                    (0, Ok(data)) => Ok(data),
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

    /// Writes an EEPROM register only when its stored value differs, avoiding flash wear.
    fn write_if_changed<const N: usize>(&mut self, id: u8, address: u16, value: [u8; N]) -> Result<(), DxlError> {
        if self.read::<N>(id, address)? != value {
            self.write(id, address, value)?;
        }
        Ok(())
    }

    /// Clears any tripped watchdog (`-1`) and arms the 100 ms bus watchdog before torque is enabled.
    pub fn arm_watchdog(&mut self) -> Result<(), DxlError> {
        for joint in self.joints {
            self.write(joint.id, register::BUS_WATCHDOG, [0])?;
            // 100 ms without a packet stops the servo once torque is on.
            self.write(joint.id, register::BUS_WATCHDOG, [5])?;
        }
        if let Some(beak) = self.beak.filter(|_| self.health[JOINTS].online) {
            let armed = self.write(beak.id, register::BUS_WATCHDOG, [0]).and_then(|()| self.write(beak.id, register::BUS_WATCHDOG, [5]));
            self.beak_answered(armed)?;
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

    /// Sets the beak's servo up, with the torque on if the joints have theirs.
    fn start_beak(&mut self) -> Result<(), DxlError> {
        let Some(beak) = self.beak else { return Ok(()) };
        let mut result = self.set_up(beak);
        if result.is_ok() && self.energised {
            result = self.write(beak.id, register::TORQUE_ENABLE, [1]);
        }
        self.beak_answered(result)
    }

    /// Sets every servo up and holds the pose it finds: limits, gain and watchdog first, with the
    /// torque off, then the present position as the goal, and the torque last.
    pub fn enable(&mut self, position_p_gain: u16) -> Result<(), DxlError> {
        (self.position_p_gain, self.energised) = (position_p_gain, false);
        for joint in self.joints {
            self.set_up(joint)?;
        }
        self.start_beak()?;
        self.enable_torque()
    }

    /// Readies one servo to hold the pose it is in, its torque still off.
    fn set_up(&mut self, joint: JointServo) -> Result<(), DxlError> {
        let (id, (min, max)) = (joint.id, joint.tick_limits());
        self.write(id, register::TORQUE_ENABLE, [0])?;
        // Zero clears a watchdog that has tripped, which refuses goals.
        self.write(id, register::BUS_WATCHDOG, [0])?;
        self.write_if_changed(id, register::RETURN_DELAY_TIME, [0])?;
        self.write_if_changed(id, register::OPERATING_MODE, [xl330::CURRENT_BASED_POSITION_MODE])?;
        self.write_if_changed(id, register::MIN_POSITION_LIMIT, min.to_le_bytes())?;
        self.write_if_changed(id, register::MAX_POSITION_LIMIT, max.to_le_bytes())?;
        self.write(id, register::POSITION_P_GAIN, self.position_p_gain.to_le_bytes())?;
        self.write(id, register::GOAL_CURRENT, joint.current_limit_ma().to_le_bytes())?;
        let present = i32::from_le_bytes(self.read(id, register::PRESENT_POSITION)?);
        self.write(id, register::GOAL_POSITION, present.clamp(min, max).to_le_bytes())?;
        // Arm the watchdog before energising torque so a crash mid-enable cannot leave a servo pushing.
        self.write(id, register::BUS_WATCHDOG, [5])
    }

    /// Turns the torque on, joint by joint, each confirming.
    pub fn enable_torque(&mut self) -> Result<(), DxlError> {
        self.joints.map(|joint| joint.id).into_iter().try_for_each(|id| self.write(id, register::TORQUE_ENABLE, [1]))?;
        self.energised = true;
        if let Some(beak) = self.beak.filter(|_| self.health[JOINTS].online) {
            let result = self.write(beak.id, register::TORQUE_ENABLE, [1]);
            self.beak_answered(result)?;
        }
        Ok(())
    }

    /// Lets every servo go at once. Nothing confirms it: send it again while it must hold.
    pub fn release(&mut self) -> Result<(), DxlError> {
        self.energised = false;
        let (joints, beak) = (self.joints, self.beak);
        self.sync_write(register::TORQUE_ENABLE, joints.into_iter().chain(beak).map(|servo| (servo.id, [0])))
    }

    /// Sends the joints their goals, each clamped to its range. No goal is sent if one is not finite.
    pub fn write_goals(&mut self, goals: &[f32; JOINTS]) -> Result<(), DxlError> {
        if let Some(joint) = goals.iter().position(|goal| !goal.is_finite()) {
            return Err(DxlError::NotFinite { joint });
        }
        for (health, goal) in self.health.iter_mut().zip(goals) {
            health.goal_rad = *goal;
        }
        let joints = self.joints;
        self.sync_write(register::GOAL_POSITION, joints.iter().zip(goals).map(|(joint, goal)| joint.goal_entry(*goal)))
    }

    /// Opens the beak this far, from 0 (closed) to 1.
    pub fn write_beak(&mut self, open: f32) -> Result<(), DxlError> {
        let Some(beak) = self.beak.filter(|_| self.health[JOINTS].online) else { return Ok(()) };
        if !open.is_finite() {
            return Err(DxlError::NotFinite { joint: JOINTS });
        }
        let goal = beak.min_rad + open.clamp(0., 1.) * (beak.max_rad - beak.min_rad);
        self.health[JOINTS].goal_rad = goal;
        self.sync_write(register::GOAL_POSITION, [beak.goal_entry(goal)])
    }

    /// Asks the next servo in turn for its errors, voltage and temperature: one servo a call. A beak
    /// that answers again after it was gone, or lost its torque with its power, is set up again.
    pub fn poll_health(&mut self) -> Result<(), DxlError> {
        let slot = self.polled;
        self.polled = (slot + 1) % SERVOS;
        let Some(servo) = self.joints.get(slot).copied().or(self.beak) else { return Ok(()) };
        // From Torque Enable to Hardware Error Status.
        let state = self.read::<7>(servo.id, register::TORQUE_ENABLE);
        let answer = match state {
            Ok([torque, .., error]) => self.read::<3>(servo.id, register::PRESENT_INPUT_VOLTAGE).map(|supply| (torque, error, supply)),
            Err(error) => Err(error),
        };
        match answer {
            Ok((torque, error, [low, high, celsius])) => {
                let health = &mut self.health[slot];
                (health.hw_error, health.temp_c) = (error, f32::from(celsius));
                health.voltage_v = f32::from(u16::from_le_bytes([low, high])) / 10.;
                let limp = self.energised && torque == 0 && error == 0;
                if slot == JOINTS && (!health.online || limp) {
                    self.start_beak()?;
                }
                Ok(())
            }
            Err(DxlError::Transport(why)) => Err(DxlError::Transport(why)),
            Err(_) => {
                // Whether a joint is there is told by its own reading, every control step.
                if slot == JOINTS {
                    self.health[slot].online = false;
                }
                Ok(())
            }
        }
    }

    /// Reads all joints in one exchange, asking again only for those whose answer was lost.
    /// A joint that stays silent is `None`. The beak's reading goes to [`Self::health`].
    pub fn read_joints(&mut self) -> Result<[Option<JointReading>; JOINTS], DxlError> {
        let mut readings = [None; JOINTS];
        let beak = self.beak.filter(|_| self.health[JOINTS].online);
        let mut beak_reading = None;
        for attempt in 0..self.attempts {
            let (joints, seen) = (self.joints, readings);
            // The beak is asked once: its silence must not take the legs' time.
            let asked = beak.filter(|_| attempt == 0);
            let missing = (0..JOINTS).filter(|&i| seen[i].is_none()).map(|i| joints[i].id).chain(asked.map(|beak| beak.id));
            let head = register::PRESENT_CURRENT.to_le_bytes().into_iter().chain((READING_LEN as u16).to_le_bytes());
            self.stats.retries += u64::from(attempt > 0);
            self.send(BROADCAST, instruction::SYNC_READ, head.chain(missing))?;
            self.receive(|id, error, data| {
                if let (0, Ok(data)) = (error & 0x7f, <[u8; READING_LEN]>::try_from(data)) {
                    if let Some(i) = joints.iter().position(|joint| joint.id == id) {
                        readings[i] = Some(joints[i].reading(error, data));
                    } else if let Some(beak) = asked.filter(|beak| beak.id == id) {
                        beak_reading = Some(beak.reading(error, data));
                    }
                }
                readings.iter().all(Option::is_some) && (asked.is_none() || beak_reading.is_some())
            })?;
            if readings.iter().all(Option::is_some) {
                break;
            }
        }
        for (health, reading) in self.health.iter_mut().zip(&readings) {
            health.online = reading.is_some();
            if let Some(reading) = reading {
                health.take(reading);
            }
        }
        if let Some(reading) = &beak_reading {
            self.health[JOINTS].take(reading);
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

/// One simulated servo: its control table.
#[derive(Clone)]
struct MockServo {
    id: u8,
    table: [u8; TABLE_LEN],
}

impl MockServo {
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
    /// Servos whose cable is out, without power or bus: servo 1 is bit 0. One that is plugged in
    /// again has its torque off.
    pub disconnected_mask: u32,
    random: u32,
    /// Time one packet takes. An answer slower than `timeout_us` never arrives.
    pub latency_us: u64,
    pub timeout_us: u64,
    /// Bus time used so far.
    pub elapsed_us: u64,
}

impl MockServoBus {
    pub fn new(ids: impl IntoIterator<Item = u8>) -> Self {
        let servos = ids
            .into_iter()
            .map(|id| {
                let mut servo = MockServo { id, table: [0; TABLE_LEN] };
                servo.set(register::MODEL_NUMBER, xl330::MODEL_NUMBER.to_le_bytes());
                servo.set(register::FIRMWARE_VERSION, [48]);
                servo.set(register::TEMPERATURE_LIMIT, [70]);
                servo.set(register::MAX_VOLTAGE_LIMIT, 70u16.to_le_bytes());
                servo.set(register::MIN_VOLTAGE_LIMIT, 35u16.to_le_bytes());
                servo.set(register::SHUTDOWN, [53]);
                servo.set(register::MAX_POSITION_LIMIT, (TICKS_PER_TURN - 1).to_le_bytes());
                servo.set(register::POSITION_P_GAIN, xl330::DEFAULT_POSITION_P_GAIN.to_le_bytes());
                servo.set(register::PRESENT_POSITION, (TICKS_PER_TURN / 2).to_le_bytes());
                servo.set(register::GOAL_POSITION, (TICKS_PER_TURN / 2).to_le_bytes());
                servo.set(register::PRESENT_INPUT_VOLTAGE, 50u16.to_le_bytes());
                servo.set(register::PRESENT_TEMPERATURE, [30]);
                servo
            })
            .collect();
        Self {
            servos,
            output: Vec::with_capacity(SERVOS * MAX_PACKET),
            read: 0,
            faults: VecDeque::new(),
            fault_per_mille: 0,
            drop_per_mille: 0,
            disconnected_mask: 0,
            random: 0x2545_f491,
            latency_us: 60,
            timeout_us: 1000,
            elapsed_us: 0,
        }
    }

    fn is_connected(&self, id: u8) -> bool {
        !(1..=32).contains(&id) || self.disconnected_mask >> (id - 1) & 1 == 0
    }

    /// The servo, if a packet can reach it.
    fn reach(&mut self, id: u8) -> Option<&mut MockServo> {
        if self.is_connected(id) { self.servo_mut(id) } else { None }
    }

    fn servo(&self, id: u8) -> Option<&MockServo> {
        self.servos.iter().find(|servo| servo.id == id)
    }

    fn servo_mut(&mut self, id: u8) -> Option<&mut MockServo> {
        self.servos.iter_mut().find(|servo| servo.id == id)
    }

    /// The joint's goal, or `None` while its torque is off.
    pub fn goal(&self, joint: &JointServo) -> Option<f32> {
        let servo = self.servo(joint.id).filter(|_| self.is_connected(joint.id))?;
        (servo.get(register::TORQUE_ENABLE) == [1]).then(|| joint.radians(i32::from_le_bytes(servo.get(register::GOAL_POSITION))))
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
    /// error and lets go, until it was without power.
    pub fn set_supply(&mut self, id: u8, voltage_v: f64, temp_c: f64) {
        let connected = self.is_connected(id);
        let Some(servo) = self.servo_mut(id) else { return };
        if !connected {
            servo.set(register::TORQUE_ENABLE, [0]);
            servo.set(register::HARDWARE_ERROR_STATUS, [0]);
            return;
        }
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

    /// Turns every servo with torque on towards its goal at no more than its no-load speed.
    pub fn advance(&mut self, seconds: f64) {
        let step = (xl330::NO_LOAD_RAD_S * seconds * f64::from(TICKS_PER_TURN) / std::f64::consts::TAU) as i32;
        for servo in &mut self.servos {
            if servo.get(register::TORQUE_ENABLE) == [1] {
                let [goal, present] = [register::GOAL_POSITION, register::PRESENT_POSITION].map(|at| i32::from_le_bytes(servo.get(at)));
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
            None => self.answer(id, 5, &[]),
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
                let Some(servo) = self.reach(id) else { return Ok(()) };
                let locked = word(0) < register::TORQUE_ENABLE && servo.get(register::TORQUE_ENABLE) == [1];
                let error = match servo.slice(word(0), params.len() - 2) {
                    // The first registers cannot change while the torque is on.
                    Some(_) if locked => 7,
                    Some(target) => {
                        target.copy_from_slice(&params[2..]);
                        0
                    }
                    None => 5,
                };
                self.answer(id, error, &[])?;
            }
            instruction::SYNC_READ if params.len() > 4 => {
                for &id in &params[4..] {
                    self.read_answer(id, word(0), word(2))?;
                }
            }
            instruction::SYNC_WRITE if params.len() > 4 => {
                let len = usize::from(word(2));
                for entry in params[4..].chunks_exact(len + 1) {
                    if let Some(target) = self.reach(entry[0]).and_then(|servo| servo.slice(word(0), len)) {
                        target.copy_from_slice(&entry[1..]);
                    }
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

    fn joints() -> [JointServo; JOINTS] {
        std::array::from_fn(|i| JointServo { id: i as u8 + 1, reversed: i % 2 == 1, zero_ticks: 2048 + i as i32, min_rad: -1.2, max_rad: 0.9, max_rad_s: 8., max_torque_nm: 0.4 })
    }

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
        assert_eq!(joint.limit_goal(f32::NAN, 0., 0.02), None);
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

    #[test]
    fn the_beak_opens_and_the_joints_do_without_it() {
        let mut bus = whole_bus();
        bus.enable(800).unwrap();
        bus.write_beak(0.5).unwrap();
        bus.transport.advance(1.);
        assert!(bus.read_joints().unwrap().iter().all(Option::is_some));
        assert!(bus.health[JOINTS].online && (bus.health[JOINTS].angle_rad - 0.3).abs() < 0.001, "{:?}", bus.health[JOINTS]);
        assert_eq!(bus.write_beak(f32::NAN), Err(DxlError::NotFinite { joint: JOINTS }));
        bus.write_beak(9.).unwrap();
        assert_eq!(bus.health[JOINTS].goal_rad, 0.6);
        // Unplugged: the joints still answer, at one time-out until a poll finds the beak gone.
        bus.transport.disconnected_mask = 1 << (BEAK_SERVO_ID - 1);
        bus.transport.set_supply(BEAK_SERVO_ID, 5., 25.);
        let before = bus.stats;
        assert!(bus.read_joints().unwrap().iter().all(Option::is_some));
        assert_eq!((bus.stats.dropped, bus.stats.timeouts, bus.stats.retries), (before.dropped + 1, before.timeouts + 1, before.retries));
        (0..SERVOS).for_each(|_| bus.poll_health().unwrap());
        assert!(!bus.health[JOINTS].online);
        let before = bus.stats;
        assert!(bus.read_joints().unwrap().iter().all(Option::is_some));
        assert_eq!(bus.stats.timeouts, before.timeouts, "nobody waits for it any more");
        // Plugged in again it is set up and holds.
        bus.transport.disconnected_mask = 0;
        assert_eq!(bus.transport.goal(&beak()), None);
        (0..SERVOS).for_each(|_| bus.poll_health().unwrap());
        assert!(bus.health[JOINTS].online && bus.transport.goal(&beak()).is_some());
        // Even when it was gone too shortly for anyone to miss it.
        bus.transport.servo_mut(BEAK_SERVO_ID).unwrap().set(register::TORQUE_ENABLE, [0]);
        (0..SERVOS).for_each(|_| bus.poll_health().unwrap());
        assert!(bus.transport.goal(&beak()).is_some());
        bus.release().unwrap();
        (0..SERVOS).for_each(|_| bus.poll_health().unwrap());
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
        bus.transport.disconnected_mask = 1 << 4;
        let (before, readings) = (bus.stats, bus.read_joints().unwrap());
        assert!(readings.iter().enumerate().all(|(i, reading)| reading.is_some() == (i != 4) && bus.health[i].online == (i != 4)));
        assert_eq!((bus.stats.dropped, bus.stats.retries), (before.dropped + 1, before.retries + 2));
        assert_eq!(bus.transport.goal(&joints()[4]), None);
        // Too hot: it says so, lets go, and does not take the torque back when it cools.
        bus.transport.set_supply(1, 5., 71.);
        assert!(bus.read_joints().unwrap()[0].unwrap().alert);
        assert_eq!(bus.transport.goal(&joints()[0]), None);
        bus.write(1, register::TORQUE_ENABLE, [1]).unwrap();
        bus.transport.set_supply(1, 3., 40.);
        assert_eq!(bus.transport.goal(&joints()[0]), None);
        (0..SERVOS).for_each(|_| bus.poll_health().unwrap());
        assert_eq!(bus.health[0].hw_error, hardware_error::OVERHEATING | hardware_error::INPUT_VOLTAGE);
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
}
