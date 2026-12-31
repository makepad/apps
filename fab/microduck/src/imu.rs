//! Body orientation and rates: the BNO085's sensor frames, the LSM6DSV16X's FIFO words, and the
//! quaternion maths on them.
//!
//! Source: CEVA, "BNO08X Data Sheet" 1.17 (SHTP header, channels, timestamps) and "SH-2 Reference
//! Manual" 1.9 (input report layouts and Q points); ST, "LSM6DSV16X" data sheet (FIFO words, ranges,
//! timestamp unit). Body axes: x forward, y left, z up. A
//! quaternion turns body vectors into the world.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImuSample {
    pub quat_wxyz: [f32; 4],
    pub gyro_rad_s: [f32; 3],
    /// Specific force: +g on z when standing still.
    pub accel_m_s2: [f32; 3],
    pub timestamp_us: u64,
}

impl Default for ImuSample {
    fn default() -> Self {
        Self { quat_wxyz: [1., 0., 0., 0.], gyro_rad_s: [0.; 3], accel_m_s2: [0., 0., 9.81], timestamp_us: 0 }
    }
}

/// The quaternion at unit length, or `None` for one with no direction.
pub fn normalized(quat: [f32; 4]) -> Option<[f32; 4]> {
    let norm = quat.iter().map(|v| v * v).sum::<f32>().sqrt();
    (norm.is_finite() && norm > 1e-6).then(|| quat.map(|v| v / norm))
}

/// Which way is down, in the body frame, as a unit vector: `[0, 0, -1]` upright. The part of the
/// orientation a walking policy sees: turning about the vertical does not change it.
pub fn projected_gravity([w, x, y, z]: [f32; 4]) -> [f32; 3] {
    [2. * (w * y - x * z), -2. * (y * z + w * x), 2. * (x * x + y * y) - 1.]
}

/// Roll, pitch and yaw, turned in the order yaw, pitch, roll. Positive pitch is nose down.
pub fn roll_pitch_yaw([w, x, y, z]: [f32; 4]) -> [f32; 3] {
    [
        (2. * (w * x + y * z)).atan2(1. - 2. * (x * x + y * y)),
        (2. * (w * y - z * x)).clamp(-1., 1.).asin(),
        (2. * (w * z + x * y)).atan2(1. - 2. * (y * y + z * z)),
    ]
}

/// The angle between the body's up and the world's.
pub fn tilt(quat: [f32; 4]) -> f32 {
    (-projected_gravity(quat)[2]).clamp(-1., 1.).acos()
}

/// Decides that the duck has fallen: past `limit_rad` for `hold_us` on end, or far past it at once.
#[derive(Clone, Copy, Debug)]
pub struct FallDetector {
    pub limit_rad: f32,
    pub hold_us: u64,
    over_since: Option<u64>,
}

impl FallDetector {
    pub fn new(limit_rad: f32, hold_us: u64) -> Self {
        Self { limit_rad, hold_us, over_since: None }
    }

    /// True once the duck counts as fallen. An orientation without a direction counts too.
    pub fn update(&mut self, sample: &ImuSample) -> bool {
        let tilt = normalized(sample.quat_wxyz).map_or(f32::INFINITY, tilt);
        if tilt < self.limit_rad {
            self.over_since = None;
            return false;
        }
        let since = *self.over_since.get_or_insert(sample.timestamp_us);
        tilt > 1.5 * self.limit_rad || sample.timestamp_us.saturating_sub(since) >= self.hold_us
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImuError {
    /// Fewer bytes than the header or its length says.
    Truncated,
    /// A length that no frame has.
    BadLength,
    /// The rest of a longer transfer, which the sensor reports never need.
    Continuation,
    /// A report this parser does not know the length of.
    UnknownReport(u8),
    /// A rotation that is no rotation.
    BadQuaternion,
}

impl fmt::Display for ImuError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated => write!(f, "the IMU frame is cut short"),
            Self::BadLength => write!(f, "the IMU frame has an impossible length"),
            Self::Continuation => write!(f, "the IMU frame continues another"),
            Self::UnknownReport(id) => write!(f, "unknown IMU report {id:#04x}"),
            Self::BadQuaternion => write!(f, "the IMU's rotation has no direction"),
        }
    }
}

impl std::error::Error for ImuError {}

/// The SHTP channels that carry sensor reports: normal and wake.
const REPORT_CHANNELS: [u8; 2] = [3, 4];

pub mod report {
    pub const ACCELEROMETER: u8 = 0x01;
    pub const GYROSCOPE: u8 = 0x02;
    pub const ROTATION_VECTOR: u8 = 0x05;
    pub const GAME_ROTATION_VECTOR: u8 = 0x08;
    pub const TIMESTAMP_REBASE: u8 = 0xfa;
    pub const BASE_TIMESTAMP: u8 = 0xfb;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShtpHeader {
    /// Header included.
    pub length: usize,
    pub continuation: bool,
    pub channel: u8,
    pub sequence: u8,
}

impl ShtpHeader {
    pub const LEN: usize = 4;

    pub fn read(bytes: &[u8]) -> Result<Self, ImuError> {
        let &[low, high, channel, sequence, ..] = bytes else { return Err(ImuError::Truncated) };
        let word = u16::from_le_bytes([low, high]);
        let length = usize::from(word & 0x7fff);
        // 0xffff is what a dead bus reads as.
        if word == 0xffff || length < Self::LEN {
            return Err(ImuError::BadLength);
        }
        Ok(Self { length, continuation: word & 0x8000 != 0, channel, sequence })
    }
}

/// What one frame changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImuUpdate {
    pub rotation: bool,
    pub gyro: bool,
    pub accel: bool,
}

/// The latest sample, built up from the BNO085's frames.
#[derive(Clone, Copy, Debug, Default)]
pub struct Bno085 {
    pub sample: ImuSample,
}

impl Bno085 {
    /// Takes one SHTP frame read after the interrupt at `interrupt_us`. Frames of other channels
    /// change nothing. A malformed frame is refused whole: the sample keeps its last good values.
    pub fn take_frame(&mut self, frame: &[u8], interrupt_us: u64) -> Result<ImuUpdate, ImuError> {
        let header = ShtpHeader::read(frame)?;
        let mut reports = frame.get(ShtpHeader::LEN..header.length).ok_or(ImuError::Truncated)?;
        let (mut sample, mut update) = (self.sample, ImuUpdate::default());
        if !REPORT_CHANNELS.contains(&header.channel) {
            return Ok(update);
        }
        if header.continuation {
            return Err(ImuError::Continuation);
        }
        // Ticks of 100 us from the interrupt back to the time the reports' delays count from.
        let mut base_ticks = 0i64;
        while let Some(&id) = reports.first() {
            let len = match id {
                report::TIMESTAMP_REBASE | report::BASE_TIMESTAMP => 5,
                // Acceleration, gyroscope, magnetic field, linear acceleration, gravity.
                0x01..=0x04 | 0x06 => 10,
                report::ROTATION_VECTOR | 0x09 => 14,
                0x07 => 16,
                report::GAME_ROTATION_VECTOR => 12,
                _ => return Err(ImuError::UnknownReport(id)),
            };
            let (body, rest) = reports.split_at_checked(len).ok_or(ImuError::Truncated)?;
            reports = rest;
            let word = |at: usize| f32::from(i16::from_le_bytes([body[at], body[at + 1]]));
            let ticks = || i64::from(i32::from_le_bytes([body[1], body[2], body[3], body[4]]));
            let vector = |q: i32| [4, 6, 8].map(|at| word(at) / (1 << q) as f32);
            match id {
                report::BASE_TIMESTAMP => {
                    base_ticks = ticks();
                    continue;
                }
                report::TIMESTAMP_REBASE => {
                    base_ticks -= ticks();
                    continue;
                }
                report::ROTATION_VECTOR | report::GAME_ROTATION_VECTOR => {
                    // The report's order is i, j, k, real, in Q14.
                    let quat = [10, 4, 6, 8].map(|at| word(at) / 16384.);
                    let norm = quat.iter().map(|v| v * v).sum::<f32>().sqrt();
                    if !(0.9..1.1).contains(&norm) {
                        return Err(ImuError::BadQuaternion);
                    }
                    sample.quat_wxyz = quat.map(|v| v / norm);
                    update.rotation = true;
                }
                report::GYROSCOPE => {
                    sample.gyro_rad_s = vector(9);
                    update.gyro = true;
                }
                report::ACCELEROMETER => {
                    sample.accel_m_s2 = vector(8);
                    update.accel = true;
                }
                _ => continue,
            }
            let delay = i64::from(body[2] >> 2) << 8 | i64::from(body[3]);
            sample.timestamp_us = interrupt_us.saturating_add_signed((delay - base_ticks) * 100);
        }
        self.sample = sample;
        Ok(update)
    }
}

/// The LSM6DSV16X's gyroscope range, by its register code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum GyroRange {
    Dps125 = 0,
    Dps250 = 1,
    Dps500 = 2,
    Dps1000 = 3,
    #[default]
    Dps2000 = 4,
    Dps4000 = 12,
}

impl GyroRange {
    pub fn mdps_per_bit(self) -> f32 {
        match self {
            Self::Dps125 => 4.375,
            Self::Dps250 => 8.75,
            Self::Dps500 => 17.5,
            Self::Dps1000 => 35.,
            Self::Dps2000 => 70.,
            Self::Dps4000 => 140.,
        }
    }
}

/// The LSM6DSV16X's accelerometer range, by its register code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum AccelRange {
    G2 = 0,
    G4 = 1,
    #[default]
    G8 = 2,
    G16 = 3,
}

impl AccelRange {
    pub fn mg_per_bit(self) -> f32 {
        match self {
            Self::G2 => 0.061,
            Self::G4 => 0.122,
            Self::G8 => 0.244,
            Self::G16 => 0.488,
        }
    }
}

pub mod fifo_tag {
    pub const GYROSCOPE: u8 = 0x01;
    pub const ACCELEROMETER: u8 = 0x02;
    pub const TIMESTAMP: u8 = 0x04;
    pub const GAME_ROTATION_VECTOR: u8 = 0x13;
}

/// One word of the LSM6DSV16X's FIFO: a tag byte and six bytes of data.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FifoWord {
    /// In bits, by the range set.
    Gyro([i16; 3]),
    Accel([i16; 3]),
    /// In ticks of [`FifoWord::TICK_NS`].
    Timestamp(u32),
    /// Unit length, w first.
    Rotation([f32; 4]),
    /// Any other tag: gyroscope bias, gravity, compressed and auxiliary data, an empty slot.
    Other(u8),
}

impl FifoWord {
    pub const LEN: usize = 7;
    /// The timestamp's unit, typical.
    pub const TICK_NS: u64 = 21_750;

    pub fn read([tag, a, b, c, d, e, f]: [u8; Self::LEN]) -> Result<Self, ImuError> {
        let words = [[a, b], [c, d], [e, f]];
        // The low three bits count and are not the tag's.
        Ok(match tag >> 3 {
            fifo_tag::GYROSCOPE => Self::Gyro(words.map(i16::from_le_bytes)),
            fifo_tag::ACCELEROMETER => Self::Accel(words.map(i16::from_le_bytes)),
            fifo_tag::TIMESTAMP => Self::Timestamp(u32::from_le_bytes([a, b, c, d])),
            fifo_tag::GAME_ROTATION_VECTOR => {
                let [x, y, z] = words.map(|word| half(u16::from_le_bytes(word)));
                let square = x * x + y * y + z * z;
                // Rounding takes it a little over 1; NaN and the rest are no rotation.
                if square.is_nan() || square > 1.1 {
                    return Err(ImuError::BadQuaternion);
                }
                Self::Rotation(normalized([(1. - square).max(0.).sqrt(), x, y, z]).ok_or(ImuError::BadQuaternion)?)
            }
            other => Self::Other(other),
        })
    }
}

/// An IEEE half-precision number.
fn half(bits: u16) -> f32 {
    let (exponent, fraction) = (i32::from(bits >> 10 & 0x1f), f32::from(bits & 0x3ff));
    let size = match exponent {
        0 => fraction * 2f32.powi(-24),
        31 => return if fraction == 0. { f32::INFINITY.copysign(if bits >> 15 == 0 { 1. } else { -1. }) } else { f32::NAN },
        _ => (1024. + fraction) * 2f32.powi(exponent - 25),
    };
    if bits >> 15 == 0 { size } else { -size }
}

/// What the LSM6DSV16X's FIFO last said.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lsm6dsv16xSample {
    /// Stamped with the host's time, as every [`ImuSample`].
    pub imu: ImuSample,
    /// The sensor's own clock at its last timestamp word, for the spacing of samples.
    pub sensor_time_us: u64,
}
const _: () = assert!(size_of::<Lsm6dsv16xSample>() <= 64 && !std::mem::needs_drop::<Lsm6dsv16xSample>());

/// The latest sample, built up from the LSM6DSV16X's FIFO. The duck has one in the body and one in
/// the head.
#[derive(Clone, Copy, Debug, Default)]
pub struct Lsm6dsv16x {
    pub gyro_range: GyroRange,
    pub accel_range: AccelRange,
    pub sample: Lsm6dsv16xSample,
    /// The sensor's clock, carried past its 32 bits.
    ticks: u64,
}

impl Lsm6dsv16x {
    pub fn new(gyro_range: GyroRange, accel_range: AccelRange) -> Self {
        Self { gyro_range, accel_range, ..Self::default() }
    }

    /// Takes the whole words read from the FIFO after the interrupt at `interrupt_us`, oldest first.
    /// Words of other tags change nothing. A cut or damaged read is refused whole: the sample keeps
    /// its last good values.
    pub fn take_fifo(&mut self, bytes: &[u8], interrupt_us: u64) -> Result<ImuUpdate, ImuError> {
        let (words, rest) = bytes.as_chunks::<{ FifoWord::LEN }>();
        if !rest.is_empty() {
            return Err(ImuError::Truncated);
        }
        let (mut sample, mut ticks, mut update) = (self.sample, self.ticks, ImuUpdate::default());
        for word in words {
            match FifoWord::read(*word)? {
                FifoWord::Gyro(bits) => {
                    sample.imu.gyro_rad_s = bits.map(|v| (f32::from(v) * self.gyro_range.mdps_per_bit() / 1000.).to_radians());
                    update.gyro = true;
                }
                FifoWord::Accel(bits) => {
                    sample.imu.accel_m_s2 = bits.map(|v| f32::from(v) * self.accel_range.mg_per_bit() * 9.80665e-3);
                    update.accel = true;
                }
                FifoWord::Rotation(quat) => {
                    sample.imu.quat_wxyz = quat;
                    update.rotation = true;
                }
                FifoWord::Timestamp(now) => {
                    ticks += u64::from(now.wrapping_sub(ticks as u32));
                    sample.sensor_time_us = ticks * FifoWord::TICK_NS / 1000;
                }
                FifoWord::Other(_) => {}
            }
        }
        if update != ImuUpdate::default() {
            sample.imu.timestamp_us = interrupt_us;
        }
        (self.sample, self.ticks) = (sample, ticks);
        Ok(update)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_1_SQRT_2 as H, FRAC_PI_2, FRAC_PI_4};

    fn near(a: &[f32], b: &[f32]) {
        assert!(a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3), "{a:?} is not {b:?}");
    }

    #[test]
    fn gravity_and_angles_at_quarter_turns() {
        for (quat, gravity, angles) in [
            ([1., 0., 0., 0.], [0., 0., -1.], [0., 0., 0.]),
            // Left side up: down is towards the body's right, -y.
            ([H, H, 0., 0.], [0., -1., 0.], [FRAC_PI_2, 0., 0.]),
            // Nose down: down is forward.
            ([H, 0., H, 0.], [1., 0., 0.], [0., FRAC_PI_2, 0.]),
            ([H, 0., 0., H], [0., 0., -1.], [0., 0., FRAC_PI_2]),
            ([0., 1., 0., 0.], [0., 0., 1.], [std::f32::consts::PI, 0., 0.]),
        ] {
            near(&projected_gravity(quat), &gravity);
            near(&roll_pitch_yaw(quat), &angles);
        }
        let (s, c) = (FRAC_PI_4 / 2.).sin_cos();
        near(&[tilt([c, s, 0., 0.])], &[FRAC_PI_4]);
        near(&normalized([2., 0., 0., 2.]).unwrap(), &[H, 0., 0., H]);
        assert_eq!(normalized([0.; 4]), None);
        assert_eq!(normalized([f32::NAN, 0., 0., 1.]), None);
    }

    fn frame(channel: u8, reports: &[&[u8]]) -> Vec<u8> {
        let body = reports.concat();
        let mut out = ((body.len() + 4) as u16).to_le_bytes().to_vec();
        out.extend([channel, 9]);
        out.extend(body);
        out
    }

    fn sensor(id: u8, delay: u16, values: &[i16]) -> Vec<u8> {
        let mut out = vec![id, 1, (delay >> 8) as u8 * 4 + 3, delay as u8];
        out.extend(values.iter().flat_map(|v| v.to_le_bytes()));
        out
    }

    #[test]
    fn reads_rotation_gyro_and_time() {
        let base = [0xfb, 120, 0, 0, 0];
        let rotation = sensor(0x05, 0, &[0, 11585, 0, 11585, 50]);
        let gyro = sensor(0x02, 17, &[512, -256, 1024]);
        let accel = sensor(0x01, 300, &[0, 256, 2511]);
        let mut imu = Bno085::default();
        let update = imu.take_frame(&frame(3, &[&base, &rotation]), 1_000_000).unwrap();
        assert_eq!(update, ImuUpdate { rotation: true, ..Default::default() });
        near(&imu.sample.quat_wxyz, &[H, 0., H, 0.]);
        // The data sheet's example: 12 ms before the interrupt, and a report 1.7 ms after that.
        assert_eq!(imu.sample.timestamp_us, 988_000);
        imu.take_frame(&frame(3, &[&base, &rotation, &gyro]), 1_000_000).unwrap();
        assert_eq!((imu.sample.gyro_rad_s, imu.sample.timestamp_us), ([1., -0.5, 2.], 989_700));
        // The reference manual's rebase example: 5 s, base 4 s, rebase 1.5 s, delay 1 s.
        let [a, b, c, d] = 40_000i32.to_le_bytes();
        let [e, f, g, h] = 15_000i32.to_le_bytes();
        let late = sensor(0x02, 10_000, &[0; 3]);
        imu.take_frame(&frame(3, &[&[0xfb, a, b, c, d], &[0xfa, e, f, g, h], &late]), 5_000_000).unwrap();
        assert_eq!(imu.sample.timestamp_us, 3_500_000);
        assert!(imu.take_frame(&frame(3, &[&accel, &sensor(0x03, 0, &[1; 3])]), 0).unwrap().accel);
        near(&imu.sample.accel_m_s2, &[0., 1., 9.809]);
    }

    #[test]
    fn a_bad_frame_changes_nothing() {
        let good = frame(3, &[&[0xfb, 1, 0, 0, 0], &sensor(0x02, 0, &[512, 0, 0]), &sensor(0x05, 0, &[0, 0, 0, 16384, 0])]);
        let mut imu = Bno085::default();
        let before = imu.sample;
        for end in 0..good.len() {
            assert!(imu.take_frame(&good[..end], 7).is_err(), "cut at {end}");
        }
        let refused = |imu: &mut Bno085, bytes: &[u8]| imu.take_frame(bytes, 7).unwrap_err();
        assert_eq!(refused(&mut imu, &[0xff; 8]), ImuError::BadLength);
        assert_eq!(refused(&mut imu, &[0; 8]), ImuError::BadLength);
        assert_eq!(refused(&mut imu, &frame(3, &[&sensor(0x02, 0, &[9; 3]), &[0x77, 0]])), ImuError::UnknownReport(0x77));
        assert_eq!(refused(&mut imu, &frame(3, &[&sensor(0x02, 0, &[9; 3]), &sensor(0x05, 0, &[0; 5])])), ImuError::BadQuaternion);
        assert_eq!(refused(&mut imu, &frame(3, &[&sensor(0x02, 0, &[9; 3]), &[0x05, 0, 0]])), ImuError::Truncated);
        let mut continued = good.clone();
        continued[1] |= 0x80;
        assert_eq!(refused(&mut imu, &continued), ImuError::Continuation);
        assert_eq!(imu.take_frame(&frame(0, &[&[1, 2, 3]]), 7), Ok(ImuUpdate::default()));
        assert_eq!(imu.sample, before);
        assert!(imu.take_frame(&good, 7).is_ok());
    }

    fn fifo(tag: u8, values: [i16; 3]) -> [u8; 7] {
        let [[a, b], [c, d], [e, f]] = values.map(i16::to_le_bytes);
        // A count in the low bits, as the part sends.
        [tag << 3 | 0b101, a, b, c, d, e, f]
    }

    #[test]
    fn half_numbers_decode() {
        for (bits, value) in [(0x3800, 0.5), (0xb400, -0.25), (0x3c00, 1.), (0, 0.), (0x0001, 2f32.powi(-24)), (0x0400, 2f32.powi(-14)), (0x7bff, 65504.), (0xfc00, f32::NEG_INFINITY)] {
            assert_eq!(half(bits), value, "{bits:#06x}");
        }
        assert!(half(0x7e00).is_nan());
    }

    #[test]
    fn fifo_words_give_rotation_rates_and_time() {
        let mut imu = Lsm6dsv16x::new(GyroRange::Dps1000, AccelRange::G4);
        // Half a turn's sine on each axis: 0x3800 is 0.5, 0xb400 -0.25.
        let words = [
            [0x04 << 3, 0xe8, 0x03, 0, 0, 0, 0],
            fifo(fifo_tag::GAME_ROTATION_VECTOR, [0x3800, 0xb400u16 as i16, 0]),
            fifo(0x16, [i16::MAX; 3]),
            fifo(fifo_tag::GYROSCOPE, [1000, -2000, 0]),
            fifo(0x17, [i16::MIN; 3]),
            fifo(fifo_tag::ACCELEROMETER, [0, -4098, 8197]),
        ]
        .concat();
        assert_eq!(imu.take_fifo(&words, 77), Ok(ImuUpdate { rotation: true, gyro: true, accel: true }));
        let sample = imu.sample.imu;
        near(&sample.quat_wxyz, &[0.6875f32.sqrt(), 0.5, -0.25, 0.]);
        near(&sample.gyro_rad_s, &[35f32.to_radians(), -70f32.to_radians(), 0.]);
        near(&sample.accel_m_s2, &[0., -4.9029, 9.8070]);
        assert_eq!((sample.timestamp_us, imu.sample.sensor_time_us), (77, 21_750));
        // Every scale: full range in bits is the range in the name, to the part's own rounding.
        for (range, dps) in [(GyroRange::Dps125, 125.), (GyroRange::Dps250, 250.), (GyroRange::Dps500, 500.), (GyroRange::Dps1000, 1000.), (GyroRange::Dps2000, 2000.), (GyroRange::Dps4000, 4000.)] {
            assert!((range.mdps_per_bit() * 32.768 / dps - 1.147).abs() < 0.001, "{range:?}");
        }
        // The newest word of a kind counts, and the clock carries on past 32 bits.
        let time = |ticks: u32| {
            let [a, b, c, d] = ticks.to_le_bytes();
            [0x04 << 3, a, b, c, d, 0, 0]
        };
        assert_eq!(imu.take_fifo(&[time(u32::MAX), time(999)].concat(), 80), Ok(ImuUpdate::default()));
        assert_eq!(imu.sample.sensor_time_us, ((1 << 32) + 999) * 21_750 / 1000);
        assert_eq!(imu.sample.imu.timestamp_us, 77, "time alone is no sample");
        imu.take_fifo(&[fifo(1, [5; 3]), fifo(1, [0; 3])].concat(), 81).unwrap();
        assert_eq!(imu.sample.imu.gyro_rad_s, [0.; 3]);
    }

    #[test]
    fn a_damaged_fifo_read_changes_nothing() {
        let good = [fifo(fifo_tag::GYROSCOPE, [9; 3]), fifo(fifo_tag::GAME_ROTATION_VECTOR, [0; 3])].concat();
        let mut imu = Lsm6dsv16x::default();
        let before = imu.sample;
        for end in (0..good.len()).filter(|end| end % 7 != 0) {
            assert_eq!(imu.take_fifo(&good[..end], 7), Err(ImuError::Truncated), "cut at {end}");
        }
        // 1.0 twice, NaN, infinity.
        for bad in [[0x3c00, 0x3c00, 0], [0x7e00, 0, 0], [0, 0x7c00, 0]] {
            let words = [fifo(fifo_tag::GYROSCOPE, [9; 3]), fifo(fifo_tag::GAME_ROTATION_VECTOR, bad)].concat();
            assert_eq!(imu.take_fifo(&words, 7), Err(ImuError::BadQuaternion));
        }
        // An empty FIFO, and a bus that reads all ones or zeros.
        for silent in [&[][..], &[0xff; 14], &[0; 14]] {
            assert_eq!(imu.take_fifo(silent, 7), Ok(ImuUpdate::default()));
        }
        assert_eq!(imu.sample, before);
        assert!(imu.take_fifo(&good, 7).unwrap().rotation);
    }

    #[test]
    fn falls_are_detected() {
        let at = |angle: f32, timestamp_us| ImuSample { quat_wxyz: [(angle / 2.).cos(), (angle / 2.).sin(), 0., 0.], timestamp_us, ..Default::default() };
        let mut fall = FallDetector::new(0.8, 100_000);
        assert!(!fall.update(&at(0.7, 0)));
        assert!(!fall.update(&at(0.9, 20_000)));
        assert!(!fall.update(&at(0.5, 100_000)), "back upright starts over");
        assert!(!fall.update(&at(0.9, 120_000)));
        assert!(fall.update(&at(0.9, 220_000)));
        assert!(FallDetector::new(0.8, 100_000).update(&at(1.4, 0)), "far over counts at once");
        assert!(FallDetector::new(0.8, 0).update(&ImuSample { quat_wxyz: [0.; 4], ..Default::default() }));
    }
}
