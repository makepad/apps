//! `DuckLinkV2`: length-framed messages between a duck and whoever drives it, over TCP.
//!
//! A frame is `D K`, the version, the message's kind, the payload's length (u32) and the payload,
//! everything little endian. Joints come in the order of `fab_microduck::cad::Joint::ALL`, the beak
//! last, in rad. This file uses `std` alone: the bridge on the robot is built from it too.

use std::fmt;
use std::io::{ErrorKind, Read, Write};

pub const VERSION: u8 = 2;
/// The most a frame may carry: a 640x480 picture and room to spare.
pub const MAX_PAYLOAD: usize = 1 << 20;
pub const HEADER: usize = 8;
/// The joints, then the beak.
pub const SERVOS: usize = 15;
pub const TOF_ZONES: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SkillRequest {
    StandUp,
    SitToggle,
    GroundPick,
    KickLeft,
    KickRight,
    Roulade,
}

impl SkillRequest {
    pub const ALL: [Self; 6] = [Self::StandUp, Self::SitToggle, Self::GroundPick, Self::KickLeft, Self::KickRight, Self::Roulade];
}

/// What the duck's legs are doing, as far as the wire tells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum WireMode {
    #[default]
    Idle,
    Stand,
    Walk,
    Limp,
    EmergencyStop,
}

impl WireMode {
    pub const ALL: [Self; 5] = [Self::Idle, Self::Stand, Self::Walk, Self::Limp, Self::EmergencyStop];
}

/// Up to `N` printable ASCII characters in place, for state that is copied and never allocates. What is
/// longer is cut, and any other character becomes a `?`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ShortStr<const N: usize> {
    len: u8,
    /// Zero after `len`, so that equal texts are equal bytes.
    bytes: [u8; N],
}

impl<const N: usize> ShortStr<N> {
    pub fn of(text: &str) -> Self {
        let mut out = Self::default();
        out.set(text);
        out
    }

    pub fn set(&mut self, text: &str) {
        *self = Self::default();
        self.push(text);
    }

    pub fn push(&mut self, text: &str) {
        const { assert!(N <= u8::MAX as usize) };
        let from = usize::from(self.len);
        for (byte, c) in self.bytes[from..].iter_mut().zip(text.chars()) {
            *byte = if matches!(c, ' '..='~') { c as u8 } else { b'?' };
            self.len += 1;
        }
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or_default()
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl<const N: usize> Default for ShortStr<N> {
    fn default() -> Self {
        Self { len: 0, bytes: [0; N] }
    }
}

impl<const N: usize> fmt::Debug for ShortStr<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.as_str().fmt(f)
    }
}

/// The places a robot has for policies, in the order of [`Telemetry::policy_slots`].
pub const POLICY_SLOTS: [&str; 7] = ["walk", "stand", "sitstand", "ground_pick", "kick_left", "kick_right", "roulade"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PolicySlotInfo {
    /// The file whose policy is loaded there; empty for none.
    pub model: ShortStr<28>,
    /// It drives the joints now.
    pub active: bool,
}

/// What a duck runs and how it fares, beside its joints. Numbers that nobody measured are zero, and
/// texts that nobody told are empty.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Telemetry {
    /// The slot whose policy drives, or why none does: `held`, `limp`, `procedural`.
    pub policy_mode: ShortStr<24>,
    /// The file of the policy that drives. While the duck is held, of the one that will.
    pub policy_model: ShortStr<32>,
    pub policy_slots: [PolicySlotInfo; POLICY_SLOTS.len()],
    /// Forward, left (m/s), turning left (rad/s): as asked for, and as the policy got it.
    pub move_requested: [f32; 3],
    pub move_applied: [f32; 3],
    /// What stands between the two, or `none`.
    pub limited_by: ShortStr<40>,
    /// The joints' position gain.
    pub safety_gain: u16,
    pub battery_pct: f32,
    pub motor_max_c: f32,
    pub motor_mean_c: f32,
    pub hottest_motor: ShortStr<16>,
    pub cpu_khz: u32,
    /// Failed exchanges on the servo bus since the last good one.
    pub bus_consec_err: u16,
    /// Reads of the IMU that brought nothing new.
    pub imu_stale: u32,
    pub camera_fps: f32,
    /// Above zero where the robot protects a joint from a hard hit.
    pub impact_guard: [u8; SERVOS],
}
const _: () = assert!(size_of::<Telemetry>() <= 512 && !std::mem::needs_drop::<Telemetry>());

/// The body's state, 50 times a second.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RobotState {
    pub mode: WireMode,
    pub fallen: bool,
    pub limp: bool,
    pub picked_up: bool,
    /// Unit length, w first.
    pub quat_wxyz: [f32; 4],
    pub gyro_rad_s: [f32; 3],
    /// Where odometry has the torso, in m; `z` is not used.
    pub position_m: [f32; 3],
    pub joints_rad: [f32; SERVOS],
    pub goals_rad: [f32; SERVOS],
    pub velocities_rad_s: [f32; SERVOS],
    pub currents_ma: [f32; SERVOS],
    /// Zero when not measured, as are the voltage and the processor's temperature.
    pub temps_c: [f32; SERVOS],
    pub battery_v: f32,
    pub cpu_temp_c: f32,
    pub loop_hz: f32,
    pub missed_ticks: u32,
    pub telemetry: Telemetry,
}

/// The head's 8x8 depth sensor, row by row from the top left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TofFrame {
    pub dist_mm: [u16; TOF_ZONES],
    /// The sensor's own code: 5 is a valid range, 255 no target.
    pub status: [u8; TOF_ZONES],
}

/// A picture, three bytes a pixel, rows packed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CameraFrame {
    pub width: u16,
    pub height: u16,
    pub rgb: Vec<u8>,
}

impl CameraFrame {
    /// The picture's bytes fit its size, and it has any.
    pub fn is_whole(&self) -> bool {
        !self.rgb.is_empty() && picture_bytes(self.width, self.height) == Some(self.rgb.len())
    }
}

/// How many bytes a picture of this size has, where that can be counted at all.
fn picture_bytes(width: u16, height: u16) -> Option<usize> {
    usize::from(width).checked_mul(usize::from(height))?.checked_mul(3)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    // From the duck.
    State(RobotState),
    Tof(TofFrame),
    /// The tag at the head; 0 when it left.
    Nfc(u8),
    Camera(CameraFrame),
    Mic16k(Vec<i16>),
    /// This duck cannot do the command of that kind.
    Refused(u8),
    // To the duck.
    Init,
    /// Hands the duck to its policy.
    Enable,
    Relax,
    EStop,
    /// Forward, left (m/s) and turning left (rad/s). A duck that heard none for 500 ms stops walking,
    /// so whoever drives repeats it.
    Drive([f32; 3]),
    /// Neck, pitch, yaw, roll.
    Head([f32; 4]),
    /// Height offset (m), roll, pitch.
    BodyPose([f32; 3]),
    /// 0 closed to 1 open.
    Beak(f32),
    Skill(SkillRequest),
    Flashlight([u8; 3]),
    Quack,
    Speaker24k(Vec<i16>),
    /// Asks for one picture. Asking again when it came keeps a slow link from filling up.
    RequestCamera,
}

pub mod kind {
    pub const STATE: u8 = 0x01;
    pub const TOF: u8 = 0x02;
    pub const NFC: u8 = 0x03;
    pub const CAMERA: u8 = 0x04;
    pub const MIC: u8 = 0x05;
    pub const REFUSED: u8 = 0x06;
    pub const INIT: u8 = 0x40;
    pub const ENABLE: u8 = 0x41;
    pub const RELAX: u8 = 0x42;
    pub const ESTOP: u8 = 0x43;
    pub const DRIVE: u8 = 0x44;
    pub const HEAD: u8 = 0x45;
    pub const BODY_POSE: u8 = 0x46;
    pub const BEAK: u8 = 0x47;
    pub const SKILL: u8 = 0x48;
    pub const FLASHLIGHT: u8 = 0x49;
    pub const QUACK: u8 = 0x4a;
    pub const SPEAKER: u8 = 0x4b;
    pub const REQUEST_CAMERA: u8 = 0x4c;
}

/// Why a stream cannot be read on. It has no way back into step, so the connection must close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkError {
    NotDuckLink,
    Version(u8),
    TooLong(usize),
    UnknownKind(u8),
    /// A payload of the wrong length, or with a value out of range.
    Malformed(u8),
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotDuckLink => write!(f, "the other side does not speak DuckLink"),
            Self::Version(version) => write!(f, "the other side speaks DuckLink version {version}, not {VERSION}"),
            Self::TooLong(len) => write!(f, "a frame of {len} bytes is too long"),
            Self::UnknownKind(kind) => write!(f, "unknown message kind {kind:#04x}"),
            Self::Malformed(kind) => write!(f, "a malformed message of kind {kind:#04x}"),
        }
    }
}

impl Message {
    pub fn kind(&self) -> u8 {
        match self {
            Self::State(_) => kind::STATE,
            Self::Tof(_) => kind::TOF,
            Self::Nfc(_) => kind::NFC,
            Self::Camera(_) => kind::CAMERA,
            Self::Mic16k(_) => kind::MIC,
            Self::Refused(_) => kind::REFUSED,
            Self::Init => kind::INIT,
            Self::Enable => kind::ENABLE,
            Self::Relax => kind::RELAX,
            Self::EStop => kind::ESTOP,
            Self::Drive(_) => kind::DRIVE,
            Self::Head(_) => kind::HEAD,
            Self::BodyPose(_) => kind::BODY_POSE,
            Self::Beak(_) => kind::BEAK,
            Self::Skill(_) => kind::SKILL,
            Self::Flashlight(_) => kind::FLASHLIGHT,
            Self::Quack => kind::QUACK,
            Self::Speaker24k(_) => kind::SPEAKER,
            Self::RequestCamera => kind::REQUEST_CAMERA,
        }
    }

    /// Adds the message's frame to `out`. One that the other side would have to refuse, for its
    /// length or a value out of range, is left out, and the answer is false.
    pub fn encode_into(&self, out: &mut Vec<u8>) -> bool {
        let start = out.len();
        let fits = match self {
            Self::Camera(frame) => frame.is_whole() && frame.rgb.len() <= MAX_PAYLOAD - 4,
            Self::Mic16k(pcm) | Self::Speaker24k(pcm) => pcm.len() <= MAX_PAYLOAD / 2,
            Self::Beak(open) => (0. ..=1.).contains(open),
            _ => true,
        };
        if !fits {
            return false;
        }
        out.extend_from_slice(&[b'D', b'K', VERSION, self.kind(), 0, 0, 0, 0]);
        match self {
            Self::State(s) => {
                out.extend_from_slice(&[s.mode as u8, u8::from(s.fallen) | u8::from(s.limp) << 1 | u8::from(s.picked_up) << 2]);
                for values in [&s.quat_wxyz[..], &s.gyro_rad_s, &s.position_m, &s.joints_rad, &s.goals_rad, &s.velocities_rad_s, &s.currents_ma, &s.temps_c, &[s.battery_v, s.cpu_temp_c, s.loop_hz]] {
                    put_floats(out, values);
                }
                out.extend_from_slice(&s.missed_ticks.to_le_bytes());
                put_telemetry(out, &s.telemetry);
            }
            Self::Tof(frame) => {
                for mm in frame.dist_mm {
                    out.extend_from_slice(&mm.to_le_bytes());
                }
                out.extend_from_slice(&frame.status);
            }
            Self::Nfc(byte) | Self::Refused(byte) => out.push(*byte),
            Self::Camera(frame) => {
                out.extend_from_slice(&frame.width.to_le_bytes());
                out.extend_from_slice(&frame.height.to_le_bytes());
                out.extend_from_slice(&frame.rgb);
            }
            Self::Mic16k(pcm) | Self::Speaker24k(pcm) => out.extend(pcm.iter().flat_map(|v| v.to_le_bytes())),
            Self::Drive(v) | Self::BodyPose(v) => put_floats(out, v),
            Self::Head(v) => put_floats(out, v),
            Self::Beak(v) => put_floats(out, &[*v]),
            Self::Skill(skill) => out.push(*skill as u8),
            Self::Flashlight(rgb) => out.extend_from_slice(rgb),
            Self::Init | Self::Enable | Self::Relax | Self::EStop | Self::Quack | Self::RequestCamera => {}
        }
        let len = (out.len() - start - HEADER) as u32;
        out[start + 4..start + HEADER].copy_from_slice(&len.to_le_bytes());
        true
    }

    fn decode(kind: u8, payload: &[u8]) -> Result<Self, LinkError> {
        let mut input = Payload(payload);
        let message = Self::read(kind, &mut input)?.ok_or(LinkError::Malformed(kind))?;
        if input.0.is_empty() { Ok(message) } else { Err(LinkError::Malformed(kind)) }
    }

    /// `None` for a payload that does not hold the message.
    fn read(kind: u8, input: &mut Payload) -> Result<Option<Self>, LinkError> {
        Ok(match kind {
            kind::STATE => input.state().map(Self::State),
            kind::TOF => input.tof().map(Self::Tof),
            kind::NFC => input.byte().map(Self::Nfc),
            kind::REFUSED => input.byte().map(Self::Refused),
            kind::CAMERA => input.camera().map(Self::Camera),
            kind::MIC => input.pcm().map(Self::Mic16k),
            kind::SPEAKER => input.pcm().map(Self::Speaker24k),
            kind::INIT => Some(Self::Init),
            kind::ENABLE => Some(Self::Enable),
            kind::RELAX => Some(Self::Relax),
            kind::ESTOP => Some(Self::EStop),
            kind::DRIVE => input.floats().map(Self::Drive),
            kind::HEAD => input.floats().map(Self::Head),
            kind::BODY_POSE => input.floats().map(Self::BodyPose),
            kind::BEAK => input.floats().filter(|[open]| (0. ..=1.).contains(open)).map(|[open]| Self::Beak(open)),
            kind::SKILL => input.byte().and_then(|i| SkillRequest::ALL.get(usize::from(i)).copied()).map(Self::Skill),
            kind::FLASHLIGHT => input.bytes().map(Self::Flashlight),
            kind::QUACK => Some(Self::Quack),
            kind::REQUEST_CAMERA => Some(Self::RequestCamera),
            other => return Err(LinkError::UnknownKind(other)),
        })
    }
}

fn put_floats(out: &mut Vec<u8>, values: &[f32]) {
    for value in values {
        out.extend_from_slice(&value.to_le_bytes());
    }
}

fn put_text<const N: usize>(out: &mut Vec<u8>, text: &ShortStr<N>) {
    out.push(text.len);
    out.extend_from_slice(&text.bytes);
}

fn put_telemetry(out: &mut Vec<u8>, t: &Telemetry) {
    put_text(out, &t.policy_mode);
    put_text(out, &t.policy_model);
    for slot in &t.policy_slots {
        put_text(out, &slot.model);
        out.push(u8::from(slot.active));
    }
    put_floats(out, &t.move_requested);
    put_floats(out, &t.move_applied);
    put_text(out, &t.limited_by);
    out.extend_from_slice(&t.safety_gain.to_le_bytes());
    put_floats(out, &[t.battery_pct, t.motor_max_c, t.motor_mean_c, t.camera_fps]);
    put_text(out, &t.hottest_motor);
    out.extend_from_slice(&t.cpu_khz.to_le_bytes());
    out.extend_from_slice(&t.bus_consec_err.to_le_bytes());
    out.extend_from_slice(&t.imu_stale.to_le_bytes());
    out.extend_from_slice(&t.impact_guard);
}

/// What is left of a payload; each read takes its part, or is `None` where that is not there.
struct Payload<'a>(&'a [u8]);

impl Payload<'_> {
    fn bytes<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*head)
    }

    fn byte(&mut self) -> Option<u8> {
        self.bytes().map(|[byte]| byte)
    }

    fn u16(&mut self) -> Option<u16> {
        self.bytes().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.bytes().map(u32::from_le_bytes)
    }

    /// A text as [`put_text`] writes it, and nothing else in its place.
    fn text<const N: usize>(&mut self) -> Option<ShortStr<N>> {
        let text = ShortStr { len: self.byte()?, bytes: self.bytes::<N>()? };
        let (used, rest) = text.bytes.split_at_checked(usize::from(text.len))?;
        (used.iter().all(|byte| matches!(byte, b' '..=b'~')) && rest.iter().all(|byte| *byte == 0)).then_some(text)
    }

    fn slot(&mut self) -> Option<PolicySlotInfo> {
        Some(PolicySlotInfo { model: self.text()?, active: self.byte()? != 0 })
    }

    fn telemetry(&mut self) -> Option<Telemetry> {
        let (policy_mode, policy_model) = (self.text()?, self.text()?);
        let mut policy_slots = [PolicySlotInfo::default(); POLICY_SLOTS.len()];
        for slot in &mut policy_slots {
            *slot = self.slot()?;
        }
        let (move_requested, move_applied, limited_by, safety_gain) = (self.floats()?, self.floats()?, self.text()?, self.u16()?);
        let [battery_pct, motor_max_c, motor_mean_c, camera_fps] = self.floats()?;
        Some(Telemetry {
            policy_mode, policy_model, policy_slots, move_requested, move_applied, limited_by, safety_gain, battery_pct, motor_max_c, motor_mean_c, camera_fps,
            hottest_motor: self.text()?, cpu_khz: self.u32()?, bus_consec_err: self.u16()?, imu_stale: self.u32()?, impact_guard: self.bytes()?,
        })
    }

    /// Finite numbers only: nothing that moves a robot may be NaN.
    fn floats<const N: usize>(&mut self) -> Option<[f32; N]> {
        let mut out = [0.; N];
        for value in &mut out {
            *value = f32::from_le_bytes(self.bytes()?);
            if !value.is_finite() {
                return None;
            }
        }
        Some(out)
    }

    fn state(&mut self) -> Option<RobotState> {
        let mode = *WireMode::ALL.get(usize::from(self.byte()?))?;
        let flags = self.byte()?;
        let (quat_wxyz, gyro_rad_s, position_m) = (self.floats()?, self.floats()?, self.floats()?);
        let (joints_rad, goals_rad, velocities_rad_s, currents_ma, temps_c) = (self.floats()?, self.floats()?, self.floats()?, self.floats()?, self.floats()?);
        let [battery_v, cpu_temp_c, loop_hz] = self.floats()?;
        let missed_ticks = self.u32()?;
        Some(RobotState {
            mode, fallen: flags & 1 != 0, limp: flags & 2 != 0, picked_up: flags & 4 != 0,
            quat_wxyz, gyro_rad_s, position_m, joints_rad, goals_rad, velocities_rad_s, currents_ma, temps_c,
            battery_v, cpu_temp_c, loop_hz, missed_ticks, telemetry: self.telemetry()?,
        })
    }

    fn tof(&mut self) -> Option<TofFrame> {
        let mut dist_mm = [0; TOF_ZONES];
        for mm in &mut dist_mm {
            *mm = self.u16()?;
        }
        Some(TofFrame { dist_mm, status: self.bytes()? })
    }

    fn camera(&mut self) -> Option<CameraFrame> {
        let (width, height) = (self.u16()?, self.u16()?);
        // Before the copy: a frame that is not what it says costs nothing.
        if self.0.is_empty() || picture_bytes(width, height) != Some(self.0.len()) {
            return None;
        }
        Some(CameraFrame { width, height, rgb: std::mem::take(&mut self.0).to_vec() })
    }

    fn pcm(&mut self) -> Option<Vec<i16>> {
        let (samples, rest) = self.0.as_chunks::<2>();
        if !rest.is_empty() {
            return None;
        }
        self.0 = rest;
        Some(samples.iter().map(|b| i16::from_le_bytes(*b)).collect())
    }
}

/// Bytes as they came from the socket, and the messages in them.
#[derive(Default)]
pub struct FrameReader {
    bytes: Vec<u8>,
    /// Up to here the bytes were read.
    taken: usize,
}

impl FrameReader {
    pub fn push(&mut self, bytes: &[u8]) {
        self.bytes.drain(..self.taken);
        self.taken = 0;
        self.bytes.extend_from_slice(bytes);
    }

    /// The next whole message, or `None` until more bytes come. After an error the stream is lost.
    pub fn next(&mut self) -> Result<Option<Message>, LinkError> {
        let input = &self.bytes[self.taken..];
        // A stranger is told by its first bytes; it may never send a whole header.
        if input.iter().zip(b"DK").any(|(got, wanted)| got != wanted) {
            return Err(LinkError::NotDuckLink);
        }
        let Some((&[_, _, version, kind, a, b, c, d], rest)) = input.split_first_chunk::<HEADER>() else { return Ok(None) };
        if version != VERSION {
            return Err(LinkError::Version(version));
        }
        let len = u32::from_le_bytes([a, b, c, d]) as usize;
        if len > MAX_PAYLOAD {
            return Err(LinkError::TooLong(len));
        }
        let Some(payload) = rest.get(..len) else { return Ok(None) };
        let message = Message::decode(kind, payload)?;
        self.taken += HEADER + len;
        Ok(Some(message))
    }
}

/// Frames on their way into a socket that never blocks: what it does not take now waits here.
#[derive(Default)]
pub struct Outbox {
    pub bytes: Vec<u8>,
    /// Up to here the socket took them.
    pub sent: usize,
    /// Where the first frame begins that has not left whole.
    pub begun: usize,
}

impl Outbox {
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    pub fn push(&mut self, message: &Message) {
        message.encode_into(&mut self.bytes);
    }

    /// Where the frame that begins at `at` ends.
    pub fn frame_end(&self, at: usize) -> usize {
        at + HEADER + self.bytes[at + 4..].first_chunk().map_or(0, |len| u32::from_le_bytes(*len) as usize)
    }

    /// Writes what the socket takes without waiting, and tells `left` the kind of each frame whose
    /// last byte it took. Returns whether it took any.
    pub fn flush(&mut self, to: &mut impl Write, mut left: impl FnMut(u8)) -> std::io::Result<bool> {
        let before = self.sent;
        while self.sent < self.bytes.len() {
            match to.write(&self.bytes[self.sent..]) {
                Ok(0) => return Err(ErrorKind::WriteZero.into()),
                Ok(len) => {
                    self.sent += len;
                    while self.begun < self.sent && self.frame_end(self.begun) <= self.sent {
                        left(self.bytes[self.begun + 3]);
                        self.begun = self.frame_end(self.begun);
                    }
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) if error.kind() == ErrorKind::WouldBlock => return Ok(self.sent > before),
                Err(error) => return Err(error),
            }
        }
        let wrote = self.sent > before;
        self.bytes.clear();
        (self.sent, self.begun) = (0, 0);
        Ok(wrote)
    }
}

/// What a socket that never blocks had to give.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    Nothing,
    Bytes,
    End,
}

/// Reads once into `reader`, by way of `input`.
pub fn hear(from: &mut impl Read, input: &mut [u8], reader: &mut FrameReader) -> std::io::Result<Heard> {
    match from.read(input) {
        Ok(0) => Ok(Heard::End),
        Ok(len) => {
            reader.push(&input[..len]);
            Ok(Heard::Bytes)
        }
        Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => Ok(Heard::Nothing),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn telemetry() -> Telemetry {
        let mut slots = ["velstand.onnx", "", "alpha_sitstand.onnx", "alpha_ground_pick.onnx", "ball_kick_left.onnx", "ball_kick_right.onnx", ""]
            .map(|model| PolicySlotInfo { model: ShortStr::of(model), active: false });
        slots[4].active = true;
        Telemetry {
            policy_mode: ShortStr::of("kick_left"), policy_model: ShortStr::of("ball_kick_left.onnx"), policy_slots: slots,
            move_requested: [0.4, -0.1, 1.2], move_applied: [0.2, 0., 0.6], limited_by: ShortStr::of("deadman, skill"), safety_gain: 200,
            battery_pct: 38.2, motor_max_c: 36., motor_mean_c: 28.5, hottest_motor: ShortStr::of("mouth"), cpu_khz: 1_800_000,
            bus_consec_err: 3, imu_stale: 70_000, camera_fps: 29.9, impact_guard: std::array::from_fn(|i| i as u8),
        }
    }

    #[test]
    fn a_short_text_is_cut_and_stays_ascii() {
        let mut text = ShortStr::<8>::of("velstand.onnx");
        assert_eq!((text.as_str(), text.is_empty()), ("velstand", false));
        text.push("more");
        assert_eq!(text.as_str(), "velstand");
        text.set("a\u{e9}\n");
        assert_eq!((text.as_str(), text), ("a??", ShortStr::of("a??")), "nothing is left of the text before");
        text.push("b");
        assert_eq!(text.as_str(), "a??b");
        assert!(ShortStr::<8>::of("").is_empty() && ShortStr::<0>::of("a").is_empty());
    }

    #[test]
    fn a_text_that_is_none_is_refused() {
        let mut wire = Vec::new();
        Message::State(RobotState { telemetry: telemetry(), ..Default::default() }).encode_into(&mut wire);
        let at = wire.windows(9).position(|bytes| bytes == b"kick_left").unwrap();
        // Longer than its place, a byte that is no letter, and one behind its end.
        for (at, byte) in [(at - 1, 25), (at, 0xff), (at + 9, b'x')] {
            let mut broken = wire.clone();
            broken[at] = byte;
            assert_eq!(read(&broken), Err(LinkError::Malformed(kind::STATE)), "{byte}");
        }
    }

    fn every_message() -> Vec<Message> {
        let mut state = RobotState { mode: WireMode::Walk, limp: true, quat_wxyz: [1., 0., 0., 0.], battery_v: 7.1, missed_ticks: 9, ..Default::default() };
        state.joints_rad = std::array::from_fn(|i| i as f32 * 0.1);
        state.temps_c[14] = 32.;
        (state.velocities_rad_s[3], state.currents_ma[9]) = (-1.5, 240.);
        state.telemetry = telemetry();
        let mut messages = vec![
            Message::State(state),
            Message::Tof(TofFrame { dist_mm: std::array::from_fn(|i| i as u16 * 60), status: std::array::from_fn(|i| i as u8) }),
            Message::Nfc(3),
            Message::Camera(CameraFrame { width: 320, height: 180, rgb: (0..320 * 180 * 3).map(|i| i as u8).collect() }),
            Message::Mic16k(vec![-5, i16::MIN, i16::MAX]),
            Message::Refused(kind::DRIVE),
            Message::Init,
            Message::Enable,
            Message::Relax,
            Message::EStop,
            Message::Drive([0.1, -0.05, 0.6]),
            Message::Head([0.1, 0.2, -0.3, 0.4]),
            Message::BodyPose([-0.01, 0.1, 0.]),
            Message::Beak(0.5),
            Message::Flashlight([1, 2, 255]),
            Message::Quack,
            Message::Speaker24k(vec![]),
            Message::RequestCamera,
        ];
        messages.extend(SkillRequest::ALL.map(Message::Skill));
        messages
    }

    #[test]
    fn every_message_comes_back_however_the_stream_is_cut() {
        let messages = every_message();
        let mut wire = Vec::new();
        for message in &messages {
            message.encode_into(&mut wire);
        }
        for cut in [1, 7, 1000, wire.len()] {
            let (mut reader, mut got) = (FrameReader::default(), Vec::new());
            for bytes in wire.chunks(cut) {
                reader.push(bytes);
                while let Some(message) = reader.next().unwrap() {
                    got.push(message);
                }
            }
            assert!(got == messages, "cut every {cut} bytes");
        }
    }

    fn read(frame: &[u8]) -> Result<Option<Message>, LinkError> {
        let mut reader = FrameReader::default();
        reader.push(frame);
        reader.next()
    }

    fn frame(kind: u8, payload: &[u8]) -> Vec<u8> {
        let mut out = vec![b'D', b'K', VERSION, kind];
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(payload);
        out
    }

    #[test]
    fn malformed_frames_are_refused() {
        assert_eq!(read(b"GET / HTTP/1.1"), Err(LinkError::NotDuckLink));
        assert_eq!(read(b"X"), Err(LinkError::NotDuckLink));
        assert_eq!(read(&[b'D', b'K', 1, kind::INIT, 0, 0, 0, 0]), Err(LinkError::Version(1)));
        assert_eq!(read(&[b'D', b'K', VERSION, kind::CAMERA, 0, 0, 0, 0xff]), Err(LinkError::TooLong(0xff00_0000)));
        assert_eq!(read(&frame(0x7f, &[])), Err(LinkError::UnknownKind(0x7f)));
        for (kind, payload) in [
            (kind::INIT, &[0u8][..]),
            (kind::NFC, &[]),
            (kind::SKILL, &[6]),
            (kind::MIC, &[1, 2, 3]),
            (kind::BEAK, &f32::NAN.to_le_bytes()),
            (kind::BEAK, &1.01f32.to_le_bytes()),
            (kind::BEAK, &(-0.01f32).to_le_bytes()),
            (kind::DRIVE, &[0; 11]),
            (kind::DRIVE, &[0; 13]),
            // 2 x 1 pixels with a byte too few, one too many, and a picture of nothing.
            (kind::CAMERA, &[2, 0, 1, 0, 9, 9, 9, 9, 9]),
            (kind::CAMERA, &[2, 0, 1, 0, 9, 9, 9, 9, 9, 9, 9]),
            (kind::CAMERA, &[0, 0, 0, 0]),
            // 65535 x 65535 pixels are more bytes than 32 bits count.
            (kind::CAMERA, &[255, 255, 255, 255, 9, 9, 9]),
        ] {
            assert_eq!(read(&frame(kind, payload)), Err(LinkError::Malformed(kind)), "{payload:?}");
        }
        // Every message cut short inside its payload is waited for, never misread.
        for message in every_message() {
            let mut wire = Vec::new();
            message.encode_into(&mut wire);
            assert_eq!(read(&wire[..wire.len() - 1]), Ok(None), "{:#x}", message.kind());
            // The same payload one byte short, but announced so.
            if wire.len() > HEADER {
                let short = frame(message.kind(), &wire[HEADER..wire.len() - 1]);
                assert_eq!(read(&short), Err(LinkError::Malformed(message.kind())));
            }
        }
    }

    #[test]
    fn what_the_other_side_would_refuse_is_not_sent() {
        let mut wire = Vec::new();
        for message in [
            Message::Beak(1.5),
            Message::Beak(f32::NAN),
            Message::Mic16k(vec![0; MAX_PAYLOAD / 2 + 1]),
            Message::Camera(CameraFrame { width: 2, height: 1, rgb: vec![0; 5] }),
            Message::Camera(CameraFrame { width: 1000, height: 400, rgb: vec![0; 1_200_000] }),
        ] {
            assert!(!message.encode_into(&mut wire) && wire.is_empty(), "{:#x}", message.kind());
        }
        assert!(Message::Mic16k(vec![0; MAX_PAYLOAD / 2]).encode_into(&mut wire));
        assert!(read(&wire).unwrap().is_some());
    }
}
