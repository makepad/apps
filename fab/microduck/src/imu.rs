//! Body orientation and rates: the BNO085's sensor frames and the quaternion maths on them.
//!
//! Source: CEVA, "BNO08X Data Sheet" 1.17 (SHTP header, channels, timestamps) and "SH-2 Reference
//! Manual" 1.9 (input report layouts and Q points). Body axes: x forward, y left, z up. A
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
