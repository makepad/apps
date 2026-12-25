//! Automated bench runs: a Splash script drives the generator, captures the inputs, measures and
//! asserts. The same script runs against a simulated device under test ([`SimBench`]) and on the
//! instrument ([`ScopeBench`]).
//!
//! A script sees one module, `bench` (`mod.bench`), and `mod.math`:
//!
//! ```text
//! bench.channel(1, 0.5)                                  // CH1 at 0.5 V/div
//! bench.channel(2, 0.5)
//! for hz in [100, 1000, 10000] {
//!     bench.sine(hz, 2)                                  // 2 Vpp
//!     bench.output(true)
//!     bench.time_div(1 / hz / 2)
//!     bench.capture(4)
//!     bench.sweep_point(hz, bench.gain_db(1, 2), bench.phase_deg(1, 2))
//! }
//! bench.assert_below("THD", bench.thd_db(2), -40, "dB")
//! ```
//!
//! However a run ends (its last line, an error, the instruction limit, a cancel or a panic),
//! [`AfgOutputGuard`] switches `GEN OUT` off.
#![forbid(unsafe_code)]

use crate::{capture::Coupling, generator::WAVES, input_options::Bandwidth};
pub use crate::{generator::Settings, input_options::{ProbeKind, ProbeType}};
use makepad_widgets::makepad_script::{interrupt::ScriptInterrupt, *};
use std::{
    cell::RefCell,
    f64::consts::{PI, TAU},
    rc::Rc,
    sync::{atomic::{AtomicBool, AtomicUsize, Ordering}, Arc, Mutex},
};

/// The generator's table length.
pub const WAVE_LEN: usize = 8192;
/// Points of a simulated capture, over [`DIVISIONS`].
const TRACE_POINTS: usize = 1000;
const DIVISIONS: f64 = 10.0;
/// Harmonics in a THD figure, the fundamental included.
const HARMONICS: usize = 10;
/// Splash instructions of one run: some ten times what a hundred-point sweep with its own
/// waveform function takes.
const STEP_LIMIT: u64 = 50_000_000;

// --- waveforms ------------------------------------------------------------------------------------

/// One period for the generator's arbitrary waveform memory, full scale +-32767.
#[derive(Clone, Debug, PartialEq)]
pub struct WaveBuilder {
    pub samples: Vec<i16>,
    /// The repetition rate that gives the pattern its real time scale, where it has one.
    pub repeat_hz: Option<f64>,
}

impl WaveBuilder {
    /// `f` gives -1..1 for each phase from 0 to 1.
    pub fn from_fn(mut f: impl FnMut(f64) -> f64) -> Result<Self, String> {
        let samples = (0..WAVE_LEN)
            .map(|i| {
                let v = f(i as f64 / WAVE_LEN as f64);
                // Rounding may pass full scale by a hair; NaN is in no range.
                (-1.000001..=1.000001).contains(&v).then(|| (v.clamp(-1.0, 1.0) * 32767.0).round() as i16)
                    .ok_or_else(|| format!("The waveform is {v} at phase {}; it must stay within -1 to 1", i as f64 / WAVE_LEN as f64))
            })
            .collect::<Result<_, _>>()?;
        Ok(Self { samples, repeat_hz: None })
    }

    pub fn sine() -> Self {
        Self::sure(|t| (TAU * t).sin())
    }

    /// High for `percent` of the period.
    pub fn square(percent: f64) -> Result<Self, String> {
        share(percent, "duty cycle").map(|duty| Self::sure(|t| if t < duty { 1.0 } else { -1.0 }))
    }

    /// Rising for `percent` of the period.
    pub fn ramp(percent: f64) -> Result<Self, String> {
        let rise = share(percent, "symmetry")?;
        Ok(Self::sure(|t| if t < rise { 2.0 * t / rise - 1.0 } else { 1.0 - 2.0 * (t - rise) / (1.0 - rise) }))
    }

    /// From 0 to full scale for `percent` of the period: a pulse from the baseline.
    pub fn pulse(percent: f64) -> Result<Self, String> {
        share(percent, "width").map(|width| Self::sure(|t| if t < width { 1.0 } else { 0.0 }))
    }

    /// A linear sweep from `f0` to `f1` cycles per period of the table.
    pub fn chirp(f0: f64, f1: f64) -> Result<Self, String> {
        cycles(f0)?;
        cycles(f1)?;
        Ok(Self::sure(|t| (TAU * (f0 * t + (f1 - f0) * t * t / 2.0)).sin()))
    }

    /// Harmonics as (number, relative amplitude, phase in degrees), scaled to full scale.
    pub fn multitone(tones: &[(f64, f64, f64)]) -> Result<Self, String> {
        for &(harmonic, amplitude, phase) in tones {
            cycles(harmonic)?;
            if harmonic.fract() != 0.0 || !amplitude.is_finite() || !phase.is_finite() {
                return Err("A tone is a whole harmonic number, an amplitude and a phase".into());
            }
        }
        let sum = |t: f64| tones.iter().map(|&(h, a, p)| a * (TAU * h * t + p.to_radians()).sin()).sum::<f64>();
        let peak = (0..WAVE_LEN).map(|i| sum(i as f64 / WAVE_LEN as f64).abs()).fold(0.0, f64::max);
        if peak < 1e-9 {
            return Err("The tones cancel out".into());
        }
        Ok(Self::sure(|t| sum(t) / peak))
    }

    /// A carrier of `carrier` cycles, amplitude-modulated to `depth` (0..1) and swung by
    /// `deviation` cycles either way, both by a sine of `modulation` cycles.
    pub fn am_fm(carrier: f64, modulation: f64, depth: f64, deviation: f64) -> Result<Self, String> {
        cycles(carrier + deviation.abs())?;
        cycles(modulation)?;
        if [carrier, modulation].iter().any(|v| v.fract() != 0.0) || modulation == 0.0 || !(0.0..=1.0).contains(&depth) {
            return Err("AM/FM takes whole carrier and modulation cycles and a depth from 0 to 1".into());
        }
        Ok(Self::sure(|t| {
            let m = TAU * modulation * t;
            (1.0 + depth * m.sin()) / (1.0 + depth) * (TAU * carrier * t + deviation / modulation * (1.0 - m.cos())).sin()
        }))
    }

    /// The maximum-length sequence of a shift register of `order` (3 to 13) bits.
    pub fn prbs(order: u32) -> Result<Self, String> {
        // Feedback taps of a primitive polynomial per order.
        let taps: &[u32] = match order {
            3 => &[3, 2], 4 => &[4, 3], 5 => &[5, 3], 6 => &[6, 5], 7 => &[7, 6], 8 => &[8, 6, 5, 4],
            9 => &[9, 5], 10 => &[10, 7], 11 => &[11, 9], 12 => &[12, 11, 10, 4], 13 => &[13, 12, 11, 8],
            _ => return Err("PRBS takes an order from 3 to 13".into()),
        };
        let mut register = 1u32;
        let bits = (0..(1 << order) - 1)
            .map(|_| {
                let bit = register & 1 != 0;
                // Bit n of the polynomial is the register's bit order - n: it shifts right.
                let feedback = taps.iter().fold(0, |x, tap| x ^ register >> (order - tap)) & 1;
                register = register >> 1 | feedback << (order - 1);
                bit
            })
            .collect::<Vec<_>>();
        Ok(Self::bits(&bits))
    }

    /// `bytes` as 8N1 at `baud`, idle for two bits at the end. High is the idle level.
    pub fn uart_pattern(bytes: &[u8], baud: f64) -> Result<Self, String> {
        let mut bits = Vec::with_capacity(bytes.len() * 10 + 2);
        for byte in bytes {
            bits.push(false);
            bits.extend((0..8).map(|i| byte >> i & 1 != 0));
            bits.push(true);
        }
        bits.extend([true; 2]);
        if bytes.is_empty() || bits.len() * 8 > WAVE_LEN || !(baud > 0.0 && baud.is_finite()) {
            return Err(format!("A UART pattern takes 1 to {} bytes and a positive baud rate", (WAVE_LEN / 8 - 2) / 10));
        }
        Ok(Self { repeat_hz: Some(baud / bits.len() as f64), ..Self::bits(&bits) })
    }

    /// `pulses` pulses whose duty cycle goes from `from` to `to` percent.
    pub fn pwm_ramp(pulses: usize, from: f64, to: f64) -> Result<Self, String> {
        let (from, to) = (share(from, "duty cycle")?, share(to, "duty cycle")?);
        if !(2..=WAVE_LEN / 16).contains(&pulses) {
            return Err(format!("A PWM ramp takes 2 to {} pulses", WAVE_LEN / 16));
        }
        Ok(Self::sure(|t| {
            let at = t * pulses as f64;
            let duty = from + (to - from) * at.floor() / (pulses - 1) as f64;
            if at.fract() < duty { 1.0 } else { -1.0 }
        }))
    }

    /// White noise, the same every time.
    pub fn noise() -> Self {
        let mut x = 0x9e37_79b9u32;
        Self::sure(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            f64::from(x) / f64::from(u32::MAX) * 2.0 - 1.0
        })
    }

    fn bits(bits: &[bool]) -> Self {
        Self::sure(|t| if bits[(t * bits.len() as f64) as usize] { 1.0 } else { -1.0 })
    }

    /// A shape that is within full scale by construction.
    fn sure(f: impl FnMut(f64) -> f64) -> Self {
        Self::from_fn(f).expect("bounded shape")
    }

    /// The table behind one of the generator's own waveforms; None for the loaded one.
    fn standard(s: &Settings) -> Result<Option<Self>, String> {
        Ok(Some(match WAVES[s.wave].0 {
            "SIN" => Self::sine(),
            "SQU" | "PULS" => Self::square(s.duty)?,
            "RAMP" => Self::ramp(s.symmetry)?,
            "NOIS" => Self::noise(),
            "DC" => Self::sure(|_| 0.0),
            _ => return Ok(None),
        }))
    }
}

fn share(percent: f64, what: &str) -> Result<f64, String> {
    (0.0..=100.0).contains(&percent).then_some(percent / 100.0).ok_or_else(|| format!("The {what} goes from 0 to 100 %"))
}

/// A cycle needs eight table points to keep its shape.
fn cycles(n: f64) -> Result<(), String> {
    (0.0..=(WAVE_LEN / 8) as f64).contains(&n).then_some(()).ok_or_else(|| format!("A table holds 0 to {} cycles", WAVE_LEN / 8))
}

// --- captures and measurements --------------------------------------------------------------------

/// One input's waveform, in the unit at its probe's tip.
#[derive(Clone, Debug)]
pub struct Trace {
    pub samples: Vec<f32>,
    pub dt: f64,
    pub units_per_div: f64,
    pub clipped: bool,
}

/// The four inputs of one acquisition, sampled at the same time.
pub type Capture = [Option<Trace>; 4];

impl Trace {
    fn values(&self) -> impl Iterator<Item = f64> + '_ {
        self.samples.iter().map(|v| f64::from(*v))
    }

    pub fn min(&self) -> f64 { self.values().fold(f64::NAN, f64::min) }
    pub fn max(&self) -> f64 { self.values().fold(f64::NAN, f64::max) }
    pub fn vpp(&self) -> f64 { self.max() - self.min() }
    pub fn mean(&self) -> f64 { self.values().sum::<f64>() / self.samples.len() as f64 }
    pub fn rms(&self) -> f64 { (self.values().map(|v| v * v).sum::<f64>() / self.samples.len() as f64).sqrt() }

    fn timing(&self) -> Option<crate::timing::Reading> {
        crate::timing::average(&self.samples, self.dt, self.units_per_div, "bench").ok()
    }
    pub fn freq(&self) -> f64 { self.timing().map_or(f64::NAN, |r| r.frequency_hz) }
    /// Percent.
    pub fn duty(&self) -> f64 { self.timing().map_or(f64::NAN, |r| r.positive_duty_percent) }

    /// The settled low and high levels: the medians of the samples below and above the middle.
    fn levels(&self) -> Option<(f64, f64)> {
        let mid = (self.min() + self.max()) / 2.0;
        let (mut low, mut high): (Vec<f64>, Vec<f64>) = self.values().partition(|v| *v < mid);
        let median = |v: &mut Vec<f64>| {
            let n = v.len() / 2;
            (!v.is_empty()).then(|| *v.select_nth_unstable_by(n, f64::total_cmp).1)
        };
        Some((median(&mut low)?, median(&mut high)?)).filter(|(l, h)| h > l)
    }

    /// From 10 to 90 % of the settled levels, the mean of the record's rising edges.
    pub fn rise_time_s(&self) -> f64 {
        let Some((low, high)) = self.levels() else { return f64::NAN };
        let (start, end) = (low + 0.1 * (high - low), low + 0.9 * (high - low));
        let (mut started, mut total, mut edges) = (None, 0.0, 0);
        for (i, w) in self.samples.windows(2).enumerate() {
            let (a, b) = (f64::from(w[0]), f64::from(w[1]));
            let at = |level: f64| i as f64 + (level - a) / (b - a);
            if a < start && b >= start { started = Some(at(start)); }
            if a < end && b >= end {
                if let Some(from) = started.take() {
                    total += at(end) - from;
                    edges += 1;
                }
            }
        }
        if edges == 0 { f64::NAN } else { total / f64::from(edges) * self.dt }
    }

    /// How far the peak passes the settled high level, in percent of the step.
    pub fn overshoot_pct(&self) -> f64 {
        self.levels().map_or(f64::NAN, |(low, high)| 100.0 * (self.max() - high) / (high - low))
    }

    /// The phasors (re, im) of `hz` and its harmonics: a least-squares fit of all of them with
    /// the mean, which unlike a plain DFT needs no whole number of cycles in the record. None
    /// with less than one cycle or too few samples per cycle.
    fn tones(&self, hz: f64) -> Option<Vec<[f64; 2]>> {
        let n = self.samples.len();
        let step = hz * self.dt;
        if !(step > 0.0 && step * n as f64 >= 0.999 && step <= 0.25) {
            return None;
        }
        let count = HARMONICS.min((0.45 / step) as usize);
        let size = 2 * count + 1;
        let mut m = vec![vec![0.0; size + 1]; size];
        let mut row = vec![1.0; size + 1];
        for (i, v) in self.values().enumerate() {
            let phase = TAU * step * (i as f64 - n as f64 / 2.0);
            for k in 0..count {
                (row[2 * k + 2], row[2 * k + 1]) = (phase * (k + 1) as f64).sin_cos();
            }
            row[size] = v;
            for (r, line) in m.iter_mut().enumerate() {
                for (cell, x) in line.iter_mut().zip(&row) { *cell += row[r] * x; }
            }
        }
        let x = solve(m)?;
        Some((0..count).map(|k| [x[2 * k + 1], -x[2 * k + 2]]).collect())
    }
}

/// Solves a system given as rows with their right side, by elimination with pivots.
fn solve(mut m: Vec<Vec<f64>>) -> Option<Vec<f64>> {
    let n = m.len();
    for i in 0..n {
        let pivot = (i..n).max_by(|a, b| m[*a][i].abs().total_cmp(&m[*b][i].abs()))?;
        if m[pivot][i].is_nan() || m[pivot][i].abs() < 1e-9 { return None; }
        m.swap(i, pivot);
        let (done, rest) = m.split_at_mut(i + 1);
        for line in rest {
            let factor = line[i] / done[i][i];
            for (cell, above) in line[i..].iter_mut().zip(&done[i][i..]) { *cell -= factor * above; }
        }
    }
    let mut x = vec![0.0; n];
    for i in (0..n).rev() {
        x[i] = (m[i][n] - (i + 1..n).map(|k| m[i][k] * x[k]).sum::<f64>()) / m[i][i];
    }
    Some(x)
}

#[derive(Clone, Debug, PartialEq)]
pub struct CheckResult {
    pub name: String,
    pub measured: f64,
    pub min: f64,
    pub max: f64,
    pub unit: String,
    pub passed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SweepPoint {
    pub hz: f64,
    pub gain_db: f64,
    pub phase_deg: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BenchReport {
    pub passed: usize,
    pub failed: usize,
    pub checks: Vec<CheckResult>,
    pub sweep_points: Vec<SweepPoint>,
    /// What ended the run early, or an output that would not switch off.
    pub error: Option<String>,
}

impl BenchReport {
    pub fn ok(&self) -> bool { self.error.is_none() && self.failed == 0 }
}

// --- drivers --------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChannelSetup {
    /// In the unit at the probe's tip.
    pub units_per_div: f64,
    pub coupling: Coupling,
    /// None for all of the instrument's bandwidth.
    pub bandwidth_mhz: Option<u16>,
    pub probe: ProbeType,
}

/// What a bench script drives: the instrument or a simulation of one. A call returns when its
/// setting is in effect.
pub trait BenchDriver {
    /// Waveform and level; [`Settings::on`] is not looked at.
    fn set_afg(&mut self, settings: &Settings) -> Result<(), String>;
    fn load_arb(&mut self, samples: &[i16]) -> Result<(), String>;
    fn set_afg_output(&mut self, on: bool) -> Result<(), String>;
    fn configure_channel(&mut self, channel: usize, setup: &ChannelSetup) -> Result<(), String>;
    fn set_time_div(&mut self, seconds: f64) -> Result<(), String>;
    /// `count` acquisitions that began after every earlier call returned.
    fn capture_frames(&mut self, count: usize) -> Result<Vec<Capture>, String>;
    fn sleep_ms(&mut self, ms: u64) -> Result<(), String>;
}

/// The device between CH1 (which sees the generator) and CH2 of a simulated bench.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dut {
    Loopback,
    /// A first-order low-pass with this cutoff in Hz.
    RcLowPass { cutoff_hz: f64 },
    Amplifier { gain: f64 },
    /// Limits at this voltage either way.
    Clipping { limit: f64 },
}

impl Dut {
    /// `loopback`, `rc:1000`, `gain:2.5` or `clip:0.5`.
    pub fn parse(text: &str) -> Option<Self> {
        if text == "loopback" { return Some(Self::Loopback); }
        let (kind, value) = text.split_once(':')?;
        let value = value.trim().parse::<f64>().ok().filter(|v| v.is_finite())?;
        match kind {
            "rc" if value > 0.0 => Some(Self::RcLowPass { cutoff_hz: value }),
            "gain" => Some(Self::Amplifier { gain: value }),
            "clip" if value > 0.0 => Some(Self::Clipping { limit: value }),
            _ => None,
        }
    }
}

/// A generator, a device and four 12-bit inputs in arithmetic: the same script gives the same
/// report every time, and time passes only in its clock.
pub struct SimBench {
    pub dut: Dut,
    pub output_on: bool,
    /// How often the output was switched off.
    pub offs: usize,
    settings: Settings,
    arbitrary: Option<Vec<i16>>,
    channels: [Option<ChannelSetup>; 4],
    time_div: f64,
    clock_s: f64,
}

impl SimBench {
    pub fn new(dut: Dut) -> Self {
        Self { dut, output_on: false, offs: 0, settings: Settings::default(), arbitrary: None, channels: [None; 4], time_div: 100e-6, clock_s: 0.0 }
    }

    /// One period of the generator's voltage, and the period.
    fn stimulus(&self) -> Result<(Vec<f64>, f64), String> {
        let s = &self.settings;
        let hz = if matches!(WAVES[s.wave].0, "NOIS" | "DC") { 1000.0 } else { s.hz };
        if !self.output_on { return Ok((vec![0.0; WAVE_LEN], 1.0 / hz)); }
        let table = match WaveBuilder::standard(s)? {
            Some(wave) => wave.samples,
            None => self.arbitrary.clone().ok_or("Load an arbitrary waveform first")?,
        };
        let peak = if WAVES[s.wave].0 == "DC" { 0.0 } else { s.vpp / 2.0 };
        Ok((table.iter().map(|v| f64::from(*v) / 32767.0 * peak + s.offset).collect(), 1.0 / hz))
    }
}

/// The periodic steady state of a first-order low-pass for one period of `input`, straight
/// between its points: exact at every point, with no settling to wait for.
fn low_pass(input: &[f64], period: f64, cutoff_hz: f64) -> Vec<f64> {
    let tau = 1.0 / (TAU * cutoff_hz);
    let step = period / input.len() as f64;
    let gain = -(-step / tau).exp_m1();
    let next = |i: usize| input[(i + 1) % input.len()];
    let advance = |y: f64, i: usize| y + (input[i] - y) * gain + (next(i) - input[i]) * (1.0 - gain * tau / step);
    // The start that one period returns to.
    let end = (0..input.len()).fold(0.0, advance);
    let mut y = end / -(-period / tau).exp_m1();
    (0..input.len())
        .map(|i| {
            let next = advance(y, i);
            std::mem::replace(&mut y, next)
        })
        .collect()
}

impl BenchDriver for SimBench {
    fn set_afg(&mut self, settings: &Settings) -> Result<(), String> {
        settings.check()?;
        self.settings = *settings;
        Ok(())
    }

    fn load_arb(&mut self, samples: &[i16]) -> Result<(), String> {
        if samples.len() != WAVE_LEN { return Err(format!("A table has {WAVE_LEN} points")); }
        self.arbitrary = Some(samples.to_vec());
        Ok(())
    }

    fn set_afg_output(&mut self, on: bool) -> Result<(), String> {
        self.output_on = on;
        self.offs += usize::from(!on);
        Ok(())
    }

    fn configure_channel(&mut self, channel: usize, setup: &ChannelSetup) -> Result<(), String> {
        self.channels[channel] = Some(*setup);
        Ok(())
    }

    fn set_time_div(&mut self, seconds: f64) -> Result<(), String> {
        self.time_div = seconds;
        Ok(())
    }

    fn capture_frames(&mut self, count: usize) -> Result<Vec<Capture>, String> {
        let (input, period) = self.stimulus()?;
        let output = match self.dut {
            Dut::Loopback => input.clone(),
            Dut::RcLowPass { cutoff_hz } => low_pass(&input, period, cutoff_hz),
            Dut::Amplifier { gain } => input.iter().map(|v| v * gain).collect(),
            Dut::Clipping { limit } => input.iter().map(|v| v.clamp(-limit, limit)).collect(),
        };
        let quiet = vec![0.0; WAVE_LEN];
        let window = self.time_div * DIVISIONS;
        let dt = window / TRACE_POINTS as f64;
        let mut signals: [Option<Vec<f64>>; 4] = [None, None, None, None];
        for (i, slot) in signals.iter_mut().enumerate() {
            let Some(setup) = &self.channels[i] else { continue };
            let mut v = [&input, &output, &quiet, &quiet][i].clone();
            if let Some(mhz) = setup.bandwidth_mhz { v = low_pass(&v, period, f64::from(mhz) * 1e6); }
            match setup.coupling {
                Coupling::Ground => v.fill(0.0),
                Coupling::AC => {
                    let mean = v.iter().sum::<f64>() / v.len() as f64;
                    v.iter_mut().for_each(|v| *v -= mean);
                }
                _ => {}
            }
            *slot = Some(v);
        }
        Ok((0..count)
            .map(|_| {
                let start = self.clock_s;
                // Free running: each acquisition begins at another phase.
                self.clock_s += window + 0.382 * period;
                std::array::from_fn(|i| {
                    let (setup, signal) = (self.channels[i]?, signals[i].as_ref()?);
                    // 12 bits left-aligned in 16, 7500 counts per division.
                    let volts_per_count = setup.units_per_div / setup.probe.ratio() / 7500.0;
                    let mut clipped = false;
                    let samples = (0..TRACE_POINTS)
                        .map(|n| {
                            let at = ((start + n as f64 * dt) / period).fract() * WAVE_LEN as f64;
                            let (k, part) = (at as usize % WAVE_LEN, at.fract());
                            let volts = signal[k] + (signal[(k + 1) % WAVE_LEN] - signal[k]) * part;
                            let counts = (volts / volts_per_count / 16.0).round() * 16.0;
                            clipped |= !(-32768.0..=32752.0).contains(&counts);
                            (counts.clamp(-32768.0, 32752.0) * volts_per_count * setup.probe.ratio()) as f32
                        })
                        .collect();
                    Some(Trace { samples, dt, units_per_div: setup.units_per_div, clipped })
                })
            })
            .collect())
    }

    fn sleep_ms(&mut self, ms: u64) -> Result<(), String> {
        self.clock_s += ms as f64 / 1000.0;
        Ok(())
    }
}

/// The instrument this app runs on. It belongs on a worker thread: every call waits.
#[cfg(not(target_arch = "wasm32"))]
pub struct ScopeBench {
    cancel: BenchCancel,
    channels: [Option<ChannelSetup>; 4],
    time_div: Option<f64>,
}

#[cfg(not(target_arch = "wasm32"))]
impl ScopeBench {
    pub fn new(cancel: BenchCancel) -> Result<Self, String> {
        if !crate::generator::DIRECT.present() {
            return Err("The scope target needs the generator of the instrument this app runs on".into());
        }
        Ok(Self { cancel, channels: [None; 4], time_div: None })
    }

    fn request(&self, request: crate::generator::Request) -> Result<(), String> {
        let ticket = crate::generator::DIRECT.submit(request)?;
        crate::generator::DIRECT.wait(ticket, std::time::Duration::from_secs(2))
    }

    /// A `mod.dso` call on the UI thread, which owns the acquisition's settings.
    fn call(&self, method: &str, args: &[makepad_micro_serde::JsonValue]) -> Result<(), String> {
        self.cancel.check()?;
        let op = crate::control::NetworkOp::Call { method: method.into(), args: args.to_vec() };
        crate::control::network(op).map(|_| ()).map_err(|(_, error)| error)
    }

    /// The channel's waveform with the settings this bench made.
    fn current(&self, i: usize, setup: &ChannelSetup) -> Option<Arc<crate::capture::Frame>> {
        let same = |a: f64, b: f64| (a - b).abs() <= b.abs() * 1e-6;
        crate::stream::latest_channel(i).filter(|f| {
            !f.synthetic_warmup && same(f.volts_per_div, setup.units_per_div) && f.coupling == setup.coupling
                && self.time_div.is_none_or(|t| same(f.seconds_per_div, t))
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl BenchDriver for ScopeBench {
    fn set_afg(&mut self, settings: &Settings) -> Result<(), String> {
        settings.check()?;
        self.request(crate::generator::Request::Configure(*settings))
    }

    fn load_arb(&mut self, samples: &[i16]) -> Result<(), String> {
        self.request(crate::generator::Request::Table(samples.to_vec()))
    }

    fn set_afg_output(&mut self, on: bool) -> Result<(), String> {
        self.request(crate::generator::Request::Output(on))
    }

    fn configure_channel(&mut self, channel: usize, setup: &ChannelSetup) -> Result<(), String> {
        use makepad_micro_serde::JsonValue::{Bool, String as Text, F64};
        let ch = F64((channel + 1) as f64);
        let band = setup.bandwidth_mhz.map_or(Bandwidth::Full, Bandwidth::Megahertz);
        self.call("channel_enabled", &[ch.clone(), Bool(true)])?;
        // The probe first: it rescales V/div and offset.
        self.call("probe_type", &[ch.clone(), Text(setup.probe.kind().name().into()), F64(setup.probe.value())])?;
        self.call("channel_volts_div", &[ch.clone(), F64(setup.units_per_div)])?;
        self.call("channel_offset", &[ch.clone(), F64(0.0)])?;
        self.call("channel_coupling", &[ch.clone(), Text(setup.coupling.token().into())])?;
        self.call("channel_bandwidth", &[ch, Text(band.token())])?;
        self.call("trigger_sweep", &[Text("auto".into())])?;
        self.call("running", &[Bool(true)])?;
        self.channels[channel] = Some(*setup);
        Ok(())
    }

    fn set_time_div(&mut self, seconds: f64) -> Result<(), String> {
        use makepad_micro_serde::JsonValue::F64;
        self.call("time_div", &[F64(seconds)])?;
        self.call("delay", &[F64(0.0)])?;
        self.time_div = Some(seconds);
        Ok(())
    }

    fn capture_frames(&mut self, count: usize) -> Result<Vec<Capture>, String> {
        let configured = || self.channels.iter().enumerate().filter_map(|(i, setup)| Some((i, setup.as_ref()?)));
        let Some((first, _)) = configured().next() else { return Err("Set up a channel before capturing".into()) };
        // The acquisition under way may have begun before the last setting: the second after now
        // is the first that surely did not.
        let mut last = crate::stream::latest_channel(first).map_or(0, |f| f.sequence) + 1;
        let patience = 3.0 + count as f64 * self.time_div.unwrap_or(0.0) * DIVISIONS * 4.0;
        let mut deadline = crate::host::Instant::now() + std::time::Duration::from_secs_f64(patience);
        let mut captures = Vec::new();
        while captures.len() < count {
            let frames: Vec<_> = configured().filter_map(|(i, setup)| Some((i, self.current(i, setup)?))).collect();
            // One acquisition: every channel with the same number.
            let sequence = frames.first().map_or(0, |(_, f)| f.sequence);
            if sequence > last && frames.len() == configured().count() && frames.iter().all(|(_, f)| f.sequence == sequence) {
                last = sequence;
                let mut capture: Capture = [None, None, None, None];
                for (i, f) in frames {
                    capture[i] = Some(Trace { samples: f.samples.clone(), dt: f.x_increment, units_per_div: f.volts_per_div, clipped: f.clipped });
                }
                captures.push(capture);
                deadline = crate::host::Instant::now() + std::time::Duration::from_secs_f64(patience);
                continue;
            }
            if crate::host::Instant::now() >= deadline { return Err("No acquisition with the bench's settings arrived".into()); }
            self.cancel.pause(2)?;
        }
        Ok(captures)
    }

    fn sleep_ms(&mut self, ms: u64) -> Result<(), String> {
        self.cancel.pause(ms)
    }
}

// --- a run ----------------------------------------------------------------------------------------

/// Ends a run from any thread.
#[derive(Clone, Default)]
pub struct BenchCancel(Arc<CancelState>);

#[derive(Default)]
struct CancelState {
    cancelled: AtomicBool,
    /// Checks so far.
    passed: AtomicUsize,
    failed: AtomicUsize,
    /// The script's, while one runs.
    script: Mutex<Option<ScriptInterrupt>>,
}

impl BenchCancel {
    pub fn cancel(&self) {
        self.0.cancelled.store(true, Ordering::Release);
        if let Some(script) = &*self.0.script.lock().unwrap_or_else(|e| e.into_inner()) { script.interrupt(); }
    }

    pub fn cancelled(&self) -> bool { self.0.cancelled.load(Ordering::Acquire) }

    /// The checks passed and failed so far, for whoever watches the run.
    pub fn progress(&self) -> (usize, usize) {
        (self.0.passed.load(Ordering::Relaxed), self.0.failed.load(Ordering::Relaxed))
    }

    fn check(&self) -> Result<(), String> {
        if self.cancelled() { Err("The run was cancelled".into()) } else { Ok(()) }
    }

    /// Sleeps in steps short enough to feel a cancel.
    #[cfg(not(target_arch = "wasm32"))]
    fn pause(&self, ms: u64) -> Result<(), String> {
        let until = crate::host::Instant::now() + std::time::Duration::from_millis(ms);
        loop {
            self.check()?;
            let left = until.saturating_duration_since(crate::host::Instant::now());
            if left.is_zero() { return Ok(()); }
            std::thread::sleep(left.min(std::time::Duration::from_millis(20)));
        }
    }
}

/// What the script's calls work on.
pub struct BenchSession<D> {
    driver: D,
    cancel: BenchCancel,
    /// The generator's present waveform while its output is on.
    settings: Settings,
    waves: Vec<WaveBuilder>,
    captures: Vec<Capture>,
    pub report: BenchReport,
}

impl<D: BenchDriver> BenchSession<D> {
    pub fn new(driver: D, cancel: BenchCancel) -> Self {
        Self { driver, cancel, settings: Settings::default(), waves: Vec::new(), captures: Vec::new(), report: BenchReport::default() }
    }

    pub fn afg(&mut self, settings: Settings) -> Result<(), String> {
        self.driver.set_afg(&settings)?;
        self.settings = Settings { on: self.settings.on, ..settings };
        // What was captured belongs to the old stimulus.
        self.captures.clear();
        Ok(())
    }

    pub fn arb(&mut self, wave: usize, hz: Option<f64>, vpp: f64, offset: f64) -> Result<(), String> {
        let wave = self.waves.get(wave).ok_or("Expected a waveform made by a wave_ function")?;
        let hz = hz.or(wave.repeat_hz).ok_or("This waveform needs a repetition rate in Hz")?;
        let settings = Settings { wave: 6, hz, vpp, offset, ..Settings::default() };
        settings.check()?;
        self.driver.load_arb(&wave.samples)?;
        self.afg(settings)
    }

    pub fn output(&mut self, on: bool) -> Result<(), String> {
        if on { self.cancel.check()?; }
        self.driver.set_afg_output(on)?;
        self.settings.on = on;
        self.captures.clear();
        Ok(())
    }

    /// Off, tried again when the instrument does not confirm it at once.
    fn force_off(&mut self) -> Result<(), String> {
        let mut result = self.driver.set_afg_output(false);
        for _ in 0..2 {
            if result.is_err() { result = self.driver.set_afg_output(false); }
        }
        self.settings.on &= result.is_err();
        result
    }

    pub fn capture(&mut self, count: usize) -> Result<(), String> {
        if !(1..=1000).contains(&count) { return Err("A capture takes 1 to 1000 acquisitions".into()); }
        self.captures = self.driver.capture_frames(count)?;
        Ok(())
    }

    fn traces(&self, channel: usize) -> Result<impl Iterator<Item = &Trace>, String> {
        if self.captures.is_empty() { return Err("Capture before measuring".into()); }
        if self.captures.iter().any(|c| c[channel].is_none()) { return Err(format!("Set up CH{} before capturing", channel + 1)); }
        Ok(self.captures.iter().filter_map(move |c| c[channel].as_ref()))
    }

    /// The mean over the captured acquisitions. NaN, which no assertion passes, when one of them
    /// clipped or cannot be measured.
    pub fn measure(&self, channel: usize, f: impl Fn(&Trace) -> f64) -> Result<f64, String> {
        let (mut sum, mut count) = (0.0, 0.0);
        for trace in self.traces(channel)? {
            sum += if trace.clipped { f64::NAN } else { f(trace) };
            count += 1.0;
        }
        Ok(sum / count)
    }

    /// The generator's frequency while it drives one, else what the trace shows.
    fn fundamental(&self, trace: &Trace) -> f64 {
        if self.settings.on && !matches!(WAVES[self.settings.wave].0, "NOIS" | "DC") { self.settings.hz } else { trace.freq() }
    }

    pub fn thd_db(&self, channel: usize) -> Result<f64, String> {
        self.measure(channel, |t| {
            let Some(tones) = t.tones(self.fundamental(t)).filter(|t| t.len() >= 2) else { return f64::NAN };
            let power = |p: &[f64; 2]| p[0] * p[0] + p[1] * p[1];
            10.0 * (tones[1..].iter().map(power).sum::<f64>() / power(&tones[0])).log10()
        })
    }

    /// Output over input at the fundamental, as (re, im) averaged over the acquisitions: the
    /// mean of vectors, as phases do not average.
    fn transfer(&self, input: usize, output: usize) -> Result<[f64; 2], String> {
        let (mut cross, mut power) = ([0.0; 2], 0.0);
        for (a, b) in self.traces(input)?.zip(self.traces(output)?) {
            let hz = self.fundamental(a);
            let (Some(x), Some(y)) = (a.tones(hz), b.tones(hz)) else { return Ok([f64::NAN; 2]) };
            if a.clipped || b.clipped { return Ok([f64::NAN; 2]); }
            let ([xr, xi], [yr, yi]) = (x[0], y[0]);
            cross = [cross[0] + yr * xr + yi * xi, cross[1] + yi * xr - yr * xi];
            power += xr * xr + xi * xi;
        }
        Ok(cross.map(|v| v / power))
    }

    pub fn gain_db(&self, input: usize, output: usize) -> Result<f64, String> {
        self.transfer(input, output).map(|[re, im]| 20.0 * re.hypot(im).log10())
    }

    pub fn phase_deg(&self, input: usize, output: usize) -> Result<f64, String> {
        self.transfer(input, output).map(|[re, im]| im.atan2(re) * 180.0 / PI)
    }

    /// Records a check. NaN is in no range.
    pub fn assert_in_range(&mut self, name: &str, measured: f64, min: f64, max: f64, unit: &str) -> bool {
        let passed = measured >= min && measured <= max;
        *if passed { &mut self.report.passed } else { &mut self.report.failed } += 1;
        let count = if passed { &self.cancel.0.passed } else { &self.cancel.0.failed };
        count.fetch_add(1, Ordering::Relaxed);
        self.report.checks.push(CheckResult { name: name.into(), measured, min, max, unit: unit.into(), passed });
        passed
    }

    pub fn assert_below(&mut self, name: &str, measured: f64, max: f64, unit: &str) -> bool {
        self.assert_in_range(name, measured, f64::NEG_INFINITY, max, unit)
    }

    pub fn assert_above(&mut self, name: &str, measured: f64, min: f64, unit: &str) -> bool {
        self.assert_in_range(name, measured, min, f64::INFINITY, unit)
    }
}

/// Holds `GEN OUT` for one run: when it drops, for whatever reason, the output goes off.
pub struct AfgOutputGuard<D: BenchDriver>(Rc<RefCell<BenchSession<D>>>);

impl<D: BenchDriver> Drop for AfgOutputGuard<D> {
    fn drop(&mut self) {
        // Free even in an unwind: a call that panicked returned its borrow on the way here.
        let Ok(mut session) = self.0.try_borrow_mut() else {
            eprintln!("DSO bench: GEN OUT may still be on");
            return;
        };
        if let Err(error) = session.force_off() {
            let error = format!("GEN OUT may still be on: {error}");
            eprintln!("DSO bench: {error}");
            session.report.error = Some(error);
        }
    }
}

/// A script as text, or a Splash fn without arguments from another VM.
pub enum BenchScript {
    Source(String),
    Function(ScriptFnImage),
}

/// Runs `script` to its end or its first error, and switches the output off.
pub fn run_script<D: BenchDriver + 'static>(driver: D, script: &BenchScript, cancel: &BenchCancel) -> BenchReport {
    run_limited(driver, script, cancel, STEP_LIMIT).0
}

fn run_limited<D: BenchDriver + 'static>(driver: D, script: &BenchScript, cancel: &BenchCancel, limit: u64) -> (BenchReport, Rc<RefCell<BenchSession<D>>>) {
    let session = Rc::new(RefCell::new(BenchSession::new(driver, cancel.clone())));
    let guard = AfgOutputGuard(session.clone());
    // Known to be off before the first line, whoever used the generator last.
    let mut error = session.borrow_mut().force_off().err();
    if error.is_none() {
        let mut host = ScriptVmHost::new((), ());
        let mut vm = ScriptVm { host: host.host_context(), bx: Box::new(ScriptVmBase::new()) };
        install(&mut vm, &session);
        let interrupt = vm.bx.interrupt_handle();
        *cancel.0.script.lock().unwrap_or_else(|e| e.into_inner()) = Some(interrupt.clone());
        if cancel.cancelled() { interrupt.interrupt(); }
        vm.capture_errors();
        vm.with_instruction_limit(limit, |vm| {
            const NAMES: &str = "use mod.math.*; let bench = mod.bench; ";
            match script {
                BenchScript::Source(source) => {
                    vm.eval(ScriptMod::new("", "", "dso:bench", 0, 0, &format!("{NAMES}{source}\n;"), &[]));
                }
                BenchScript::Function(image) => {
                    vm.eval(ScriptMod::new("", "", "dso:bench", 0, 0, NAMES, &[]));
                    let scope = vm.body_count().checked_sub(1).and_then(|body| vm.body_end_scope(body as u16));
                    if let Some(f) = scope.and_then(|scope| vm.adopt_fn(image, scope)) { vm.call(f.into(), &[]); }
                }
            }
        });
        *cancel.0.script.lock().unwrap_or_else(|e| e.into_inner()) = None;
        // The first is the cause; an interrupt of this module's own follows it.
        error = vm.take_errors().into_iter().next();
        if let Err(cancelled) = cancel.check() { error = Some(cancelled); }
    }
    session.borrow_mut().report.error = error;
    drop(guard);
    let report = session.borrow().report.clone();
    (report, session)
}

/// `mod.bench`. An error in any call, or anywhere before one, ends the run there with the
/// output off: nothing goes on driving a device under a script that lost its way.
fn install<D: BenchDriver + 'static>(vm: &mut ScriptVm, session: &Rc<RefCell<BenchSession<D>>>) {
    let module = vm.new_module(id_lut!(bench));
    let interrupt = vm.bx.interrupt_handle();
    let method = |vm: &mut ScriptVm, id: LiveId, args: &[(LiveId, ScriptValue)], f: fn(&mut ScriptVm, ScriptObject, &RefCell<BenchSession<D>>) -> Result<ScriptValue, String>| {
        let (session, interrupt) = (session.clone(), interrupt.clone());
        vm.add_method(module, id, args, move |vm, args| {
            let stopped = vm.has_captured_errors() || session.borrow().cancel.cancelled();
            let result = if stopped { Err("The run has ended".into()) } else { f(vm, args, &session) };
            result.unwrap_or_else(|error| {
                let value = script_err_invalid_args!(vm.trap(), "{error}");
                interrupt.interrupt();
                // The guard tries again and reports it if this fails.
                let _ = session.borrow_mut().force_off();
                value
            })
        });
    };

    // The generator.
    method(vm, id_lut!(sine), script_args!(hz = NIL, vpp = NIL, offset = 0.0), |vm, args, s| {
        s.borrow_mut().afg(Settings { wave: 0, hz: number(vm, args, id!(hz))?, vpp: number(vm, args, id!(vpp))?, offset: number(vm, args, id!(offset))?, ..Settings::default() })?;
        Ok(TRUE)
    });
    method(vm, id_lut!(square), script_args!(hz = NIL, vpp = NIL, offset = 0.0, duty = 50.0), |vm, args, s| {
        s.borrow_mut().afg(Settings { wave: 1, hz: number(vm, args, id!(hz))?, vpp: number(vm, args, id!(vpp))?, offset: number(vm, args, id!(offset))?, duty: number(vm, args, id!(duty))?, ..Settings::default() })?;
        Ok(TRUE)
    });
    method(vm, id_lut!(ramp), script_args!(hz = NIL, vpp = NIL, offset = 0.0, symmetry = 50.0), |vm, args, s| {
        s.borrow_mut().afg(Settings { wave: 2, hz: number(vm, args, id!(hz))?, vpp: number(vm, args, id!(vpp))?, offset: number(vm, args, id!(offset))?, symmetry: number(vm, args, id!(symmetry))?, ..Settings::default() })?;
        Ok(TRUE)
    });
    method(vm, id_lut!(noise), script_args!(vpp = NIL, offset = 0.0), |vm, args, s| {
        s.borrow_mut().afg(Settings { wave: 4, vpp: number(vm, args, id!(vpp))?, offset: number(vm, args, id!(offset))?, ..Settings::default() })?;
        Ok(TRUE)
    });
    method(vm, id_lut!(dc), script_args!(volts = NIL), |vm, args, s| {
        s.borrow_mut().afg(Settings { wave: 5, offset: number(vm, args, id!(volts))?, ..Settings::default() })?;
        Ok(TRUE)
    });
    method(vm, id_lut!(arb), script_args!(wave = NIL, vpp = NIL, hz = NIL, offset = 0.0), |vm, args, s| {
        let hz = if vm.value(args, id!(hz)).is_nil() { None } else { Some(number(vm, args, id!(hz))?) };
        s.borrow_mut().arb(whole(vm, args, id!(wave))?, hz, number(vm, args, id!(vpp))?, number(vm, args, id!(offset))?)?;
        Ok(TRUE)
    });
    method(vm, id_lut!(output), script_args!(on = NIL), |vm, args, s| {
        let on = vm.value(args, id!(on)).as_bool().ok_or("output expects true or false")?;
        s.borrow_mut().output(on)?;
        Ok(TRUE)
    });

    // Waveforms: each gives a number for `arb`.
    method(vm, id_lut!(wave_sine), script_args!(), |_, _, s| Ok(keep(s, WaveBuilder::sine())));
    method(vm, id_lut!(wave_square), script_args!(duty = 50.0), |vm, args, s| Ok(keep(s, WaveBuilder::square(number(vm, args, id!(duty))?)?)));
    method(vm, id_lut!(wave_ramp), script_args!(symmetry = 50.0), |vm, args, s| Ok(keep(s, WaveBuilder::ramp(number(vm, args, id!(symmetry))?)?)));
    method(vm, id_lut!(wave_pulse), script_args!(width = NIL), |vm, args, s| Ok(keep(s, WaveBuilder::pulse(number(vm, args, id!(width))?)?)));
    method(vm, id_lut!(wave_chirp), script_args!(f0 = NIL, f1 = NIL), |vm, args, s| {
        Ok(keep(s, WaveBuilder::chirp(number(vm, args, id!(f0))?, number(vm, args, id!(f1))?)?))
    });
    method(vm, id_lut!(wave_multitone), script_args!(tones = NIL), |vm, args, s| {
        const SHAPE: &str = "wave_multitone expects a list of [harmonic, amplitude, phase]";
        let list = vm.value(args, id!(tones)).as_array().ok_or(SHAPE)?;
        let mut tones = Vec::new();
        for i in 0..vm.array_len(list) {
            let tone = vm.array_index_trap(list, i).as_array().filter(|t| vm.array_len(*t) == 3).ok_or(SHAPE)?;
            let part = |k: usize| vm.array_index_trap(tone, k).as_number().ok_or(SHAPE);
            tones.push((part(0)?, part(1)?, part(2)?));
        }
        Ok(keep(s, WaveBuilder::multitone(&tones)?))
    });
    method(vm, id_lut!(wave_am_fm), script_args!(carrier = NIL, modulation = NIL, depth = 0.0, deviation = 0.0), |vm, args, s| {
        Ok(keep(s, WaveBuilder::am_fm(number(vm, args, id!(carrier))?, number(vm, args, id!(modulation))?, number(vm, args, id!(depth))?, number(vm, args, id!(deviation))?)?))
    });
    method(vm, id_lut!(wave_prbs), script_args!(order = NIL), |vm, args, s| Ok(keep(s, WaveBuilder::prbs(whole(vm, args, id!(order))? as u32)?)));
    method(vm, id_lut!(wave_uart), script_args!(bytes = NIL, baud = NIL), |vm, args, s| {
        const SHAPE: &str = "wave_uart expects text or a list of bytes";
        let value = vm.value(args, id!(bytes));
        let bytes = match value.as_array() {
            Some(list) => (0..vm.array_len(list)).map(|i| {
                vm.array_index_trap(list, i).as_number().filter(|v| v.fract() == 0.0 && (0.0..=255.0).contains(v)).map(|v| v as u8).ok_or(SHAPE)
            }).collect::<Result<Vec<_>, _>>()?,
            None if value.is_string_like() => vm.cast_to_string(value).as_bytes().to_vec(),
            None => return Err(SHAPE.into()),
        };
        Ok(keep(s, WaveBuilder::uart_pattern(&bytes, number(vm, args, id!(baud))?)?))
    });
    method(vm, id_lut!(wave_pwm_ramp), script_args!(pulses = NIL, start = NIL, end = NIL), |vm, args, s| {
        Ok(keep(s, WaveBuilder::pwm_ramp(whole(vm, args, id!(pulses))?, number(vm, args, id!(start))?, number(vm, args, id!(end))?)?))
    });
    method(vm, id_lut!(wave_fn), script_args!(shape = NIL), |vm, args, s| {
        let shape = vm.value(args, id!(shape));
        let wave = wave_from_script(vm, shape)?;
        Ok(keep(s, wave))
    });

    // The inputs.
    method(vm, id_lut!(channel), script_args!(number = NIL, units_div = 1.0, coupling = NIL, bandwidth = NIL, probe = 1.0, kind = NIL), |vm, args, s| {
        let ch = channel(vm, args, id!(number))?;
        let units_per_div = number(vm, args, id!(units_div))?;
        if units_per_div <= 0.0 { return Err("The vertical scale is a positive number per division".into()); }
        let coupling = match text(vm, args, id!(coupling)).as_deref() {
            None => Coupling::DC,
            Some(name) => Coupling::parse(name).ok().filter(|c| *c != Coupling::DC50).ok_or("The coupling is DC, AC or GND")?,
        };
        let bandwidth_mhz = match text(vm, args, id!(bandwidth)).as_deref().map(Bandwidth::parse) {
            None | Some(Some(Bandwidth::Full | Bandwidth::Auto | Bandwidth::Megahertz(250))) => None,
            Some(Some(Bandwidth::Megahertz(mhz @ (20 | 70 | 100 | 125)))) => Some(mhz),
            _ => return Err("The bandwidth is OFF, 20M, 70M, 100M or 125M".into()),
        };
        let kind = text(vm, args, id!(kind)).map_or(Some(ProbeKind::Voltage), |k| ProbeKind::parse(&k)).ok_or("The probe is voltage, current or differential")?;
        let probe = ProbeType::new(kind, number(vm, args, id!(probe))?).ok_or("The probe's ratio is a positive number")?;
        let mut s = s.borrow_mut();
        s.driver.configure_channel(ch, &ChannelSetup { units_per_div, coupling, bandwidth_mhz, probe })?;
        s.captures.clear();
        Ok(TRUE)
    });
    method(vm, id_lut!(time_div), script_args!(seconds = NIL), |vm, args, s| {
        let seconds = number(vm, args, id!(seconds))?;
        if !(1e-9..=10.0).contains(&seconds) { return Err("A bench time base goes from 1 ns to 10 s per division".into()); }
        let mut s = s.borrow_mut();
        s.driver.set_time_div(seconds)?;
        s.captures.clear();
        Ok(TRUE)
    });
    method(vm, id_lut!(capture), script_args!(count = 1.0), |vm, args, s| {
        let count = whole(vm, args, id!(count))?;
        s.borrow_mut().capture(count)?;
        Ok(TRUE)
    });
    method(vm, id_lut!(sleep), script_args!(ms = NIL), |vm, args, s| {
        let ms = number(vm, args, id!(ms))?;
        if !(0.0..=600_000.0).contains(&ms) { return Err("sleep takes 0 to 600000 ms".into()); }
        s.borrow_mut().driver.sleep_ms(ms as u64)?;
        Ok(TRUE)
    });

    // Measurements, each the mean over the last capture's acquisitions.
    macro_rules! measure {
        ($($id:ident => $f:expr),* $(,)?) => {$(
            method(vm, id_lut!($id), script_args!(number = NIL), |vm, args, s| {
                let ch = channel(vm, args, id!(number))?;
                Ok(s.borrow().measure(ch, $f)?.into())
            });
        )*};
    }
    measure!(vpp => Trace::vpp, rms => Trace::rms, mean => Trace::mean, min => Trace::min, max => Trace::max, freq => Trace::freq, duty => Trace::duty,
        rise_time_s => Trace::rise_time_s, overshoot_pct => Trace::overshoot_pct);
    method(vm, id_lut!(thd_db), script_args!(number = NIL), |vm, args, s| {
        let ch = channel(vm, args, id!(number))?;
        Ok(s.borrow().thd_db(ch)?.into())
    });
    method(vm, id_lut!(gain_db), script_args!(input = NIL, out = NIL), |vm, args, s| {
        let (a, b) = (channel(vm, args, id!(input))?, channel(vm, args, id!(out))?);
        Ok(s.borrow().gain_db(a, b)?.into())
    });
    method(vm, id_lut!(phase_deg), script_args!(input = NIL, out = NIL), |vm, args, s| {
        let (a, b) = (channel(vm, args, id!(input))?, channel(vm, args, id!(out))?);
        Ok(s.borrow().phase_deg(a, b)?.into())
    });

    // The report.
    method(vm, id_lut!(sweep_point), script_args!(hz = NIL, gain_db = NIL, phase_deg = NIL), |vm, args, s| {
        let value = |id| vm.value(args, id).as_number().ok_or("sweep_point expects three numbers");
        let point = SweepPoint { hz: value(id!(hz))?, gain_db: value(id!(gain_db))?, phase_deg: value(id!(phase_deg))? };
        s.borrow_mut().report.sweep_points.push(point);
        Ok(TRUE)
    });
    method(vm, id_lut!(assert_in_range), script_args!(name = NIL, measured = NIL, min = NIL, max = NIL, unit = NIL), |vm, args, s| {
        let (name, measured, unit) = checked(vm, args)?;
        let (min, max) = (number(vm, args, id!(min))?, number(vm, args, id!(max))?);
        Ok(s.borrow_mut().assert_in_range(&name, measured, min, max, &unit).into())
    });
    method(vm, id_lut!(assert_below), script_args!(name = NIL, measured = NIL, max = NIL, unit = NIL), |vm, args, s| {
        let (name, measured, unit) = checked(vm, args)?;
        let max = number(vm, args, id!(max))?;
        Ok(s.borrow_mut().assert_below(&name, measured, max, &unit).into())
    });
    method(vm, id_lut!(assert_above), script_args!(name = NIL, measured = NIL, min = NIL, unit = NIL), |vm, args, s| {
        let (name, measured, unit) = checked(vm, args)?;
        let min = number(vm, args, id!(min))?;
        Ok(s.borrow_mut().assert_above(&name, measured, min, &unit).into())
    });
}

fn keep<D>(session: &RefCell<BenchSession<D>>, wave: WaveBuilder) -> ScriptValue {
    let waves = &mut session.borrow_mut().waves;
    waves.push(wave);
    ((waves.len() - 1) as f64).into()
}

/// A Splash `fn(phase)` from 0 to 1 giving -1 to 1, as a table.
pub fn wave_from_script(vm: &mut ScriptVm, shape: ScriptValue) -> Result<WaveBuilder, String> {
    if !shape.as_object().is_some_and(|f| vm.heap().is_fn(f)) { return Err("Expected fn(phase) giving -1 to 1".into()); }
    let mut failed = false;
    let wave = WaveBuilder::from_fn(|t| {
        // After a first failure the rest is not worth running.
        if failed { return f64::NAN; }
        let v = vm.call(shape, &[t.into()]).as_number().unwrap_or(f64::NAN);
        failed = v.is_nan();
        v
    });
    wave
}

fn number(vm: &ScriptVm, args: ScriptObject, id: LiveId) -> Result<f64, String> {
    vm.value(args, id).as_number().filter(|v| v.is_finite()).ok_or_else(|| format!("Expected a number for {id}"))
}

fn whole(vm: &ScriptVm, args: ScriptObject, id: LiveId) -> Result<usize, String> {
    Some(number(vm, args, id)?).filter(|v| v.fract() == 0.0 && *v >= 0.0).map(|v| v as usize).ok_or_else(|| format!("Expected a whole number for {id}"))
}

fn channel(vm: &ScriptVm, args: ScriptObject, id: LiveId) -> Result<usize, String> {
    whole(vm, args, id).ok().filter(|n| (1..=4).contains(n)).map(|n| n - 1).ok_or_else(|| "Expected channel 1 to 4".into())
}

fn text(vm: &mut ScriptVm, args: ScriptObject, id: LiveId) -> Option<String> {
    let value = vm.value(args, id);
    (!value.is_nil()).then(|| vm.cast_to_string(value).to_string())
}

/// A check's name, value and unit. The value may be NaN: that is a failed check, not an error.
fn checked(vm: &mut ScriptVm, args: ScriptObject) -> Result<(String, f64, String), String> {
    let name = text(vm, args, id!(name)).ok_or("A check needs a name")?;
    let measured = vm.value(args, id!(measured)).as_number().ok_or("A check needs a measured number")?;
    Ok((name, measured, text(vm, args, id!(unit)).unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(text: &str) -> BenchScript { BenchScript::Source(text.into()) }

    fn run(dut: Dut, text: &str) -> BenchReport { run_script(SimBench::new(dut), &source(text), &BenchCancel::default()) }

    fn near(a: f64, b: f64, tolerance: f64) -> bool { (a - b).abs() <= tolerance }

    #[test]
    fn a_script_sweeps_an_rc_low_pass_to_its_cutoff() {
        let report = run(Dut::RcLowPass { cutoff_hz: 1000.0 }, r#"
            bench.channel(1, 0.5)
            bench.channel(2, 0.5)
            for hz in [100, 300, 1000, 3000, 10000] {
                bench.sine(hz, 2)
                bench.output(true)
                bench.time_div(1 / hz / 2.7)
                bench.capture(4)
                let gain = bench.gain_db(1, 2)
                let phase = bench.phase_deg(1, 2)
                bench.sweep_point(hz, gain, phase)
                if hz == 1000 {
                    bench.assert_in_range("gain at cutoff", gain, -3.11, -2.91, "dB")
                    bench.assert_in_range("phase at cutoff", phase, -45.5, -44.5, "deg")
                    bench.assert_in_range("frequency", bench.freq(2), 995, 1005, "Hz")
                    bench.assert_below("distortion", bench.thd_db(1), -55, "dB")
                }
            }
            bench.assert_above("impossible", 1, 2)
        "#);
        assert_eq!(report.error, None);
        assert_eq!((report.passed, report.failed, report.ok()), (4, 1, false), "{:?}", report.checks);
        assert_eq!(report.checks[4], CheckResult { name: "impossible".into(), measured: 1.0, min: 2.0, max: f64::INFINITY, unit: String::new(), passed: false });
        assert_eq!(report.sweep_points.len(), 5);
        for p in &report.sweep_points {
            let ratio = p.hz / 1000.0;
            assert!(near(p.gain_db, -10.0 * (1.0 + ratio * ratio).log10(), 0.1) && near(p.phase_deg, -ratio.atan().to_degrees(), 0.6), "{p:?}");
        }
    }

    #[test]
    fn measurements_know_their_waveforms() {
        let report = run(Dut::Loopback, r#"
            bench.channel(1, 0.5)
            bench.channel(2, 5, "AC", "20M", 10)
            bench.channel(3, 0.1, "GND")
            bench.square(1000, 2, 0.5, 25)
            bench.output(true)
            bench.time_div(0.0005)
            bench.capture(3)
            bench.assert_in_range("vpp", bench.vpp(1), 1.99, 2.01, "V")
            bench.assert_in_range("mean", bench.mean(1), -0.01, 0.01, "V")
            bench.assert_in_range("rms", bench.rms(1), 0.861, 0.871, "V")
            bench.assert_in_range("min", bench.min(1), -0.51, -0.49, "V")
            bench.assert_in_range("max", bench.max(1), 1.49, 1.51, "V")
            bench.assert_in_range("duty", bench.duty(1), 24, 26, "%")
            bench.assert_in_range("a 10x probe reads the tip", bench.vpp(2), 19.8, 20.3, "V")
            bench.assert_in_range("ground", bench.vpp(3), 0, 0, "V")
            bench.square(1000, 2)
            bench.capture(3)
            bench.assert_in_range("square THD to the 10th", bench.thd_db(1), -7.6, -7.1, "dB")
            bench.dc(1.25)
            bench.capture()
            bench.assert_in_range("dc", bench.mean(1), 1.249, 1.251, "V")
            bench.assert_below("nothing repeats", bench.freq(1), 1000000000)
        "#);
        assert_eq!((report.error, report.passed, report.failed), (None, 10, 1), "{:?}", report.checks);
        assert!(report.checks[10].measured.is_nan(), "a value that is none passes no check");

        let report = run(Dut::RcLowPass { cutoff_hz: 1000.0 }, r#"
            bench.channel(2, 0.5)
            bench.square(100, 2)
            bench.output(true)
            bench.time_div(0.002)
            bench.capture(2)
            bench.assert_in_range("rise", bench.rise_time_s(2), 0.000335, 0.000365, "s")
            bench.assert_below("overshoot", bench.overshoot_pct(2), 1, "%")
        "#);
        assert!(report.ok() && report.passed == 2, "{report:?}");

        for (dut, script) in [
            (Dut::parse("gain:-2").unwrap(), "bench.assert_in_range(\"gain\", bench.gain_db(1, 2), 5.97, 6.07) bench.assert_above(\"inverts\", abs(bench.phase_deg(1, 2)), 179)"),
            (Dut::parse("clip:0.5").unwrap(), "bench.assert_above(\"clips\", bench.thd_db(2), -20) bench.assert_below(\"clean in\", bench.thd_db(1), -55)"),
        ] {
            let report = run(dut, &format!("bench.channel(1, 0.5) bench.channel(2, 1) bench.sine(1000, 2) bench.output(true) bench.time_div(0.0003) bench.capture(2)\n{script}"));
            assert!(report.ok() && report.passed == 2, "{report:?}");
        }
        // The input's own limit: the reading is wrong, so there is none.
        let report = run(Dut::Loopback, "bench.channel(1, 0.1) bench.sine(1000, 2) bench.output(true) bench.capture() bench.assert_above(\"clipped\", bench.vpp(1), 0)");
        assert_eq!((report.error.is_none(), report.failed), (true, 1));
    }

    /// The share of a table's power at one harmonic.
    fn share_at(w: &WaveBuilder, harmonic: usize) -> f64 {
        let (mut re, mut im, mut power) = (0.0, 0.0, 0.0);
        for (i, v) in w.samples.iter().enumerate() {
            let (v, (s, c)) = (f64::from(*v), (TAU * (i * harmonic % WAVE_LEN) as f64 / WAVE_LEN as f64).sin_cos());
            re += v * c;
            im += v * s;
            power += v * v;
        }
        2.0 * (re * re + im * im) / WAVE_LEN as f64 / power
    }

    #[test]
    fn waveforms_are_full_scale_tables_with_the_right_content() {
        let peak = |w: &WaveBuilder| w.samples.iter().map(|v| v.unsigned_abs()).max().unwrap();
        let sine = WaveBuilder::sine();
        assert!(sine.samples.len() == WAVE_LEN && peak(&sine) == 32767 && share_at(&sine, 1) > 0.999999);

        let tones = WaveBuilder::multitone(&[(1.0, 1.0, 0.0), (3.0, 0.5, 90.0), (7.0, 0.5, 0.0)]).unwrap();
        assert!(peak(&tones) == 32767 && near(share_at(&tones, 1), 1.0 / 1.5, 1e-3) && near(share_at(&tones, 3), 0.25 / 1.5, 1e-3) && near(share_at(&tones, 7), 0.25 / 1.5, 1e-3));

        // A chirp from 4 to 60 cycles makes their mean, 32, in all: twice as many zero crossings.
        let chirp = WaveBuilder::chirp(4.0, 60.0).unwrap();
        let crossings = |s: &[i16]| s.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
        assert!((63..=65).contains(&crossings(&chirp.samples)));
        assert!(crossings(&chirp.samples[..2048]) * 4 < crossings(&chirp.samples[6144..]));

        let am = WaveBuilder::am_fm(100.0, 5.0, 1.0, 0.0).unwrap();
        assert!(near(share_at(&am, 100), 2.0 / 3.0, 1e-3) && near(share_at(&am, 95), 1.0 / 6.0, 1e-3) && near(share_at(&am, 105), 1.0 / 6.0, 1e-3));
        assert!(share_at(&WaveBuilder::am_fm(100.0, 5.0, 0.0, 20.0).unwrap(), 100) < 0.2, "FM moves the power to the sides");

        for order in 3..=13 {
            let len = (1usize << order) - 1;
            let w = WaveBuilder::prbs(order).unwrap();
            let bits: Vec<bool> = (0..len).map(|b| w.samples[(b * WAVE_LEN).div_ceil(len)] > 0).collect();
            assert_eq!(bits.iter().filter(|b| **b).count(), 1 << (order - 1), "order {order}");
            // Maximal length: every non-zero word of the register appears once.
            let words: std::collections::HashSet<usize> = (0..len).map(|i| (0..order as usize).fold(0, |w, k| w << 1 | usize::from(bits[(i + k) % len]))).collect();
            assert_eq!(words.len(), len, "order {order}");
        }

        let uart = WaveBuilder::uart_pattern(b"U\x01", 9600.0).unwrap();
        let bits: String = (0..22).map(|b| if uart.samples[(2 * b + 1) * WAVE_LEN / 44] > 0 { '1' } else { '0' }).collect();
        assert_eq!((bits.as_str(), uart.repeat_hz), ("0101010101010000000111", Some(9600.0 / 22.0)));

        let pwm = WaveBuilder::pwm_ramp(8, 10.0, 90.0).unwrap();
        let high = |k: usize| pwm.samples[k * 1024..(k + 1) * 1024].iter().filter(|v| **v > 0).count() as f64 / 1024.0;
        assert!(near(high(0), 0.1, 0.002) && near(high(7), 0.9, 0.002) && high(3) < high(4));

        for bad in [WaveBuilder::chirp(1.0, 5000.0), WaveBuilder::multitone(&[]), WaveBuilder::prbs(2), WaveBuilder::uart_pattern(&[], 9600.0), WaveBuilder::pwm_ramp(1, 0.0, 1.0), WaveBuilder::from_fn(|_| 1.5), WaveBuilder::from_fn(|_| f64::NAN)] {
            assert!(bad.is_err());
        }
    }

    #[test]
    fn a_splash_function_becomes_the_waveform_on_the_output() {
        let script = |body: &str| format!(r#"
            let wave = bench.wave_fn({body})
            bench.channel(1, 0.5)
            bench.arb(wave, 2, 1000)
            bench.output(true)
            bench.capture()
            bench.assert_in_range("third harmonic", bench.thd_db(1), -10.1, -9.0, "dB")
        "#);
        let report = run(Dut::Loopback, &script("fn(t) { 0.75 * sin(t * 2 * PI) + 0.25 * sin(t * 6 * PI) }"));
        assert!(report.ok() && report.passed == 1, "{report:?}");
        for bad in ["fn(t) { 2 * t }", "fn(t) { nil }", "3"] {
            let report = run(Dut::Loopback, &script(bad));
            assert!(report.error.is_some() && report.checks.is_empty(), "{bad}: {report:?}");
        }
    }

    #[test]
    fn a_function_from_the_app_runs_in_the_bench() {
        let mut host = ScriptVmHost::new((), ());
        let mut app = ScriptVm { host: host.host_context(), bx: Box::new(ScriptVmBase::new()) };
        let f = app.eval(ScriptMod::new("", "", "app", 0, 0, "fn() { bench.assert_above(\"adopted\", sqrt(4), 1.5) }", &[]));
        let image = app.fn_image(f.as_object().unwrap()).unwrap();
        let report = run_script(SimBench::new(Dut::Loopback), &BenchScript::Function(image), &BenchCancel::default());
        assert!(report.ok() && report.passed == 1, "{report:?}");
    }

    /// A simulated bench on which something happens in `sleep` or a capture.
    struct Trouble {
        sim: SimBench,
        cancel: BenchCancel,
        panics: bool,
        refuse_offs: usize,
        live: Rc<std::cell::Cell<bool>>,
        was_live: Rc<std::cell::Cell<bool>>,
    }
    impl BenchDriver for Trouble {
        fn set_afg(&mut self, s: &Settings) -> Result<(), String> { self.sim.set_afg(s) }
        fn load_arb(&mut self, s: &[i16]) -> Result<(), String> { self.sim.load_arb(s) }
        fn set_afg_output(&mut self, on: bool) -> Result<(), String> {
            if !on && self.live.get() && self.refuse_offs > 0 {
                self.refuse_offs -= 1;
                return Err("busy".into());
            }
            self.live.set(on);
            self.was_live.set(self.was_live.get() || on);
            self.sim.set_afg_output(on)
        }
        fn configure_channel(&mut self, c: usize, s: &ChannelSetup) -> Result<(), String> { self.sim.configure_channel(c, s) }
        fn set_time_div(&mut self, s: f64) -> Result<(), String> { self.sim.set_time_div(s) }
        fn capture_frames(&mut self, n: usize) -> Result<Vec<Capture>, String> {
            assert!(!self.panics, "the driver died");
            self.sim.capture_frames(n)
        }
        fn sleep_ms(&mut self, ms: u64) -> Result<(), String> {
            self.cancel.cancel();
            self.sim.sleep_ms(ms)
        }
    }

    #[test]
    fn the_output_is_off_after_every_kind_of_end() {
        const ON: &str = "bench.channel(1) bench.sine(1000, 1) bench.output(true)\n";
        let (live, was_live) = (Rc::new(std::cell::Cell::new(false)), Rc::new(std::cell::Cell::new(false)));
        let trouble = |panics, refuse_offs| {
            live.set(true); // Left on by someone before.
            was_live.set(false);
            let cancel = BenchCancel::default();
            (Trouble { sim: SimBench::new(Dut::Loopback), cancel: cancel.clone(), panics, refuse_offs, live: live.clone(), was_live: was_live.clone() }, cancel)
        };
        for (rest, error) in [
            ("", None),
            ("bench.capture() bench.output(false) bench.output(true)", None),
            ("no_such_thing.at_all()", Some("")),
            ("bench.sine(1000, 50)", Some("10 Vpp")),
            ("bench.vpp(1)", Some("Capture before")),
            ("bench.capture() bench.vpp(2)", Some("CH2")),
            ("loop { let x = 1 }", Some("")),
            ("bench.sleep(1) loop { let x = 1 }", Some("cancelled")),
            ("bench.sleep(1) bench.output(true)", Some("cancelled")),
        ] {
            let (driver, cancel) = trouble(false, 0);
            let (report, _) = run_limited(driver, &source(&format!("{ON}{rest}")), &cancel, 200_000);
            assert!(was_live.get() && !live.get(), "{rest}: the output was on and is off");
            assert_eq!(report.error.is_some(), error.is_some(), "{rest}: {report:?}");
            assert!(report.error.unwrap_or_default().contains(error.unwrap_or_default()), "{rest}");
        }

        // An error ends the run there: nothing switches the output on again.
        let (driver, cancel) = trouble(false, 0);
        let (report, _) = run_limited(driver, &source("bench.sine(1000, 50)\nbench.sine(1000, 1)\nbench.output(true)"), &cancel, 200_000);
        assert!(report.error.is_some() && !was_live.get() && !live.get());

        let (driver, cancel) = trouble(true, 0);
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_script(driver, &source(&format!("{ON}bench.capture()")), &cancel)));
        assert!(unwound.is_err() && was_live.get() && !live.get(), "a panic too");

        // An instrument that is slow to obey is asked again; one that does not is reported.
        let (driver, cancel) = trouble(false, 2);
        assert!(run_script(driver, &source(ON), &cancel).ok() && !live.get());
        let (driver, cancel) = trouble(false, 100);
        assert!(run_script(driver, &source(ON), &cancel).error.is_some_and(|e| e.contains("busy")) && !was_live.get());
    }
}
