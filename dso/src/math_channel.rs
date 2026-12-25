//! A trace computed from two channels: `A(t) op B(t - delay)`, on A's time base.
#![forbid(unsafe_code)]

use crate::prefilter::{PrefilterConfig, PrefilterKind, PrefilterScratch};

/// The smallest divisor; a quotient never reaches infinity on B's zero crossings.
const MIN_DIVISOR: f64 = 1e-6;
/// Two sample positions this close, in samples, are the same one.
const SAME_SAMPLE: f64 = 1e-6;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MathOp {
    /// `A - B`: pseudo-differential, or the error against a delayed copy.
    #[default]
    Sub,
    Add,
    /// `A * B`: power, from a voltage and a current.
    Mul,
    Div,
    Neg,
    Abs,
    /// `|A - B|`.
    AbsDiff,
    Derivative,
    Integral,
    /// `sqrt(A^2 + B^2)`.
    Hypot,
}

impl MathOp {
    pub const ALL: [Self; 10] = [
        Self::Sub, Self::Add, Self::Mul, Self::Div, Self::Neg, Self::Abs, Self::AbsDiff, Self::Derivative, Self::Integral, Self::Hypot,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Sub => "A − B",
            Self::Add => "A + B",
            Self::Mul => "A × B",
            Self::Div => "A / B",
            Self::Neg => "−A",
            Self::Abs => "|A|",
            Self::AbsDiff => "|A − B|",
            Self::Derivative => "dA/dt",
            Self::Integral => "∫A dt",
            Self::Hypot => "√(A² + B²)",
        }
    }

    pub fn uses_b(self) -> bool {
        matches!(self, Self::Sub | Self::Add | Self::Mul | Self::Div | Self::AbsDiff | Self::Hypot)
    }

    /// The unit of the result for sources in units `a` and `b`; one-source operations ignore `b`.
    pub fn unit(self, a: MathUnit, b: MathUnit) -> MathUnit {
        use MathUnit::*;
        match (self, a, b) {
            (Self::Neg | Self::Abs, a, _) => a,
            (Self::Sub | Self::Add | Self::AbsDiff | Self::Hypot, a, b) if a == b => a,
            (Self::Mul, Volts, Amps) | (Self::Mul, Amps, Volts) => Watts,
            (Self::Mul, Volts, Volts) => VoltsSquared,
            (Self::Mul, Amps, Amps) => AmpsSquared,
            (Self::Mul, Ratio, other) | (Self::Mul | Self::Div, other, Ratio) => other,
            (Self::Div, Volts, Amps) => Ohms,
            (Self::Div, Amps, Volts) => Siemens,
            (Self::Div, Watts, Volts) => Amps,
            (Self::Div, Watts, Amps) => Volts,
            (Self::Div, a, b) if a == b && a != Mixed => Ratio,
            (Self::Derivative, Volts, _) => VoltsPerSec,
            (Self::Derivative, Amps, _) => AmpsPerSec,
            (Self::Integral, Volts, _) => VoltSec,
            (Self::Integral, Amps, _) => AmpSec,
            (Self::Integral, Watts, _) => Joules,
            _ => Mixed,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MathUnit {
    #[default]
    Volts,
    Amps,
    Watts,
    VoltsPerSec,
    VoltSec,
    Ratio,
    VoltsSquared,
    AmpsSquared,
    AmpsPerSec,
    AmpSec,
    Ohms,
    Siemens,
    Joules,
    /// The sources' units have no common result, as in volts plus amps.
    Mixed,
}

impl MathUnit {
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Volts => "V",
            Self::Amps => "A",
            Self::Watts => "W",
            Self::VoltsPerSec => "V/s",
            Self::VoltSec => "V·s",
            Self::Ratio => "",
            Self::VoltsSquared => "V²",
            Self::AmpsSquared => "A²",
            Self::AmpsPerSec => "A/s",
            Self::AmpSec => "A·s",
            Self::Ohms => "Ω",
            Self::Siemens => "S",
            Self::Joules => "J",
            Self::Mixed => "?",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MathConfig {
    pub enabled: bool,
    pub op: MathOp,
    pub source_a: u8,
    pub source_b: u8,
    /// Moves B later (positive) or earlier (negative), in seconds.
    pub delay_b_s: f64,
    /// The result is `scale * (A op B) + offset`.
    pub scale: f64,
    pub offset: f64,
    /// Runs over both sources before the operation.
    pub prefilter: PrefilterConfig,
}

impl Default for MathConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            op: MathOp::Sub,
            source_a: 0,
            source_b: 1,
            delay_b_s: 0.0,
            scale: 1.0,
            offset: 0.0,
            prefilter: PrefilterConfig::default(),
        }
    }
}

/// One channel's calibrated record: sample `i` is at `t0 + i * dt` seconds.
#[derive(Clone, Copy, Debug)]
pub struct MathSource<'a> {
    pub samples: &'a [f32],
    pub t0: f64,
    pub dt: f64,
    pub unit: MathUnit,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MathTrace {
    pub samples: Vec<f32>,
    pub dt: f64,
    pub t0: f64,
    pub unit: MathUnit,
    pub min: f32,
    pub max: f32,
    pub rms: f32,
    pub mean: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MathError {
    Disabled,
    /// This source has no record.
    NoSource(u8),
    /// A sample interval, start time or delay is not a usable number.
    BadTimebase,
    /// The delayed B never meets A.
    NoOverlap,
}

impl std::fmt::Display for MathError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Disabled => f.write_str("math is off"),
            Self::NoSource(index) => write!(f, "channel {} has no record", *index as u32 + 1),
            Self::BadTimebase => f.write_str("the time base is not usable"),
            Self::NoOverlap => f.write_str("the delayed channel does not overlap the other"),
        }
    }
}

/// The engine's working memory, reused from frame to frame.
#[derive(Default)]
pub struct MathScratch {
    a: Vec<f32>,
    b: Vec<f32>,
    filter: PrefilterScratch,
}

/// Where A's samples fall on the delayed B: A's sample `first + i` is at B's `position + i * step`.
struct Overlap {
    first: usize,
    len: usize,
    position: f64,
    step: f64,
}

impl Overlap {
    fn new(a: &MathSource, b: &MathSource, delay_b_s: f64) -> Option<Self> {
        let step = a.dt / b.dt;
        let start = (a.t0 - b.t0 - delay_b_s) / b.dt;
        let last_b = b.samples.len().checked_sub(1)? as f64;
        let first = (-start / step - SAME_SAMPLE).ceil().max(0.0);
        let last = ((last_b - start) / step + SAME_SAMPLE).floor().min(a.samples.len().checked_sub(1)? as f64);
        (first <= last).then(|| Self {
            first: first as usize,
            len: (last - first) as usize + 1,
            position: start + first * step,
            step,
        })
    }
}

impl MathConfig {
    /// Computes the trace into `out`, keeping its buffer. `sources` is indexed by channel.
    ///
    /// The trace covers the part of A that the delayed B reaches. On an error `out` is empty.
    pub fn compute(&self, sources: &[Option<MathSource>], out: &mut MathTrace, scratch: &mut MathScratch) -> Result<(), MathError> {
        out.samples.clear();
        (out.min, out.max, out.rms, out.mean) = (0.0, 0.0, 0.0, 0.0);
        if !self.enabled { return Err(MathError::Disabled) }
        let source = |index: u8| {
            let source = sources.get(index as usize).copied().flatten().filter(|s| !s.samples.is_empty());
            let source = source.ok_or(MathError::NoSource(index))?;
            if source.dt.is_finite() && source.dt > 0.0 && source.t0.is_finite() { Ok(source) } else { Err(MathError::BadTimebase) }
        };
        let mut a = source(self.source_a)?;
        let mut b = if self.op.uses_b() { source(self.source_b)? } else { a };
        if self.prefilter.kind != PrefilterKind::Off {
            self.prefilter.apply(a.samples, 1.0 / a.dt, &mut scratch.a, &mut scratch.filter);
            a.samples = &scratch.a;
            if self.op.uses_b() {
                self.prefilter.apply(b.samples, 1.0 / b.dt, &mut scratch.b, &mut scratch.filter);
                b.samples = &scratch.b;
            }
        }
        out.dt = a.dt;
        out.t0 = a.t0;
        out.unit = self.op.unit(a.unit, b.unit);
        let samples = &mut out.samples;
        let (scale, offset) = (self.scale, self.offset);
        let finish = |v: f64| (v * scale + offset) as f32;
        if self.op.uses_b() {
            if !self.delay_b_s.is_finite() { return Err(MathError::BadTimebase) }
            let overlap = Overlap::new(&a, &b, self.delay_b_s).ok_or(MathError::NoOverlap)?;
            out.t0 = a.t0 + overlap.first as f64 * a.dt;
            let a = &a.samples[overlap.first..][..overlap.len];
            let b = b.samples;
            match self.op {
                MathOp::Add => combine(a, b, &overlap, samples, |a, b| finish(a + b)),
                MathOp::Mul => combine(a, b, &overlap, samples, |a, b| finish(a * b)),
                MathOp::Div => combine(a, b, &overlap, samples, |a, b| {
                    finish(a / if b.abs() < MIN_DIVISOR { MIN_DIVISOR.copysign(b) } else { b })
                }),
                MathOp::AbsDiff => combine(a, b, &overlap, samples, |a, b| finish((a - b).abs())),
                MathOp::Hypot => combine(a, b, &overlap, samples, |a, b| finish(a.hypot(b))),
                _ => combine(a, b, &overlap, samples, |a, b| finish(a - b)),
            }
        } else {
            let (a, dt) = (a.samples, a.dt);
            match self.op {
                MathOp::Abs => samples.extend(a.iter().map(|&v| finish(v.abs() as f64))),
                MathOp::Derivative => {
                    let last = a.len() - 1;
                    // One-sided at both ends.
                    samples.extend((0..a.len()).map(|i| {
                        let (before, after) = (i.saturating_sub(1), (i + 1).min(last));
                        let span = (after - before).max(1) as f64 * dt;
                        finish((a[after] as f64 - a[before] as f64) / span)
                    }));
                }
                MathOp::Integral => {
                    let mut area = 0.0;
                    samples.push(finish(area));
                    samples.extend(a.windows(2).map(|pair| {
                        let slice = 0.5 * (pair[0] as f64 + pair[1] as f64) * dt;
                        // A gap adds nothing, so the integral goes on after it.
                        if slice.is_finite() { area += slice }
                        finish(area)
                    }));
                }
                _ => samples.extend(a.iter().map(|&v| finish(-v as f64))),
            }
        }
        out.measure();
        Ok(())
    }
}

fn combine(a: &[f32], b: &[f32], overlap: &Overlap, out: &mut Vec<f32>, op: impl Fn(f64, f64) -> f32) {
    let last = b.len() - 1;
    // The sample below a position, and how far past it the position is.
    let locate = |position: f64| {
        let nearest = position.round();
        let below = if (position - nearest).abs() < SAME_SAMPLE { nearest } else { position.floor() };
        ((below.max(0.0) as usize).min(last), (position - below).clamp(0.0, 1.0))
    };
    let (start, fraction) = locate(overlap.position);
    let drift = (overlap.step - 1.0).abs() * a.len() as f64;
    if drift < SAME_SAMPLE {
        let b = &b[start..];
        if fraction < SAME_SAMPLE && b.len() >= a.len() {
            out.extend(a.iter().zip(b).map(|(&a, &b)| op(a as f64, b as f64)));
            return;
        }
        if b.len() > a.len() {
            out.extend(a.iter().zip(b.windows(2)).map(|(&a, pair)| {
                op(a as f64, pair[0] as f64 + (pair[1] as f64 - pair[0] as f64) * fraction)
            }));
            return;
        }
    }
    out.extend(a.iter().enumerate().map(|(i, &a)| {
        let (below, fraction) = locate(overlap.position + i as f64 * overlap.step);
        let low = b[below] as f64;
        // On a sample the next one plays no part, not even as a gap.
        let value = if fraction < SAME_SAMPLE { low } else { low + (b[(below + 1).min(last)] as f64 - low) * fraction };
        op(a as f64, value)
    }));
}

impl MathTrace {
    /// Gaps in a source (NaN) stay out of the statistics.
    fn measure(&mut self) {
        let (mut min, mut max) = (f32::INFINITY, f32::NEG_INFINITY);
        let (mut sum, mut squares, mut count) = (0.0, 0.0, 0usize);
        for &v in self.samples.iter().filter(|v| v.is_finite()) {
            min = min.min(v);
            max = max.max(v);
            sum += v as f64;
            squares += v as f64 * v as f64;
            count += 1;
        }
        if count > 0 {
            (self.min, self.max) = (min, max);
            self.mean = (sum / count as f64) as f32;
            self.rms = (squares / count as f64).sqrt() as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    const DT: f64 = 1e-5;

    fn wave(len: usize, t0: f64, dt: f64, f: impl Fn(f64) -> f64) -> Vec<f32> {
        (0..len).map(|i| f(t0 + i as f64 * dt) as f32).collect()
    }
    fn sine(hz: f64, t: f64) -> f64 { (2.0 * PI * hz * t).sin() }
    fn volts(samples: &[f32]) -> MathSource<'_> {
        MathSource { samples, t0: 0.0, dt: DT, unit: MathUnit::Volts }
    }
    fn amps(samples: &[f32]) -> MathSource<'_> {
        MathSource { unit: MathUnit::Amps, ..volts(samples) }
    }
    fn config(op: MathOp) -> MathConfig { MathConfig { enabled: true, op, ..MathConfig::default() } }
    fn run(config: MathConfig, a: MathSource, b: MathSource) -> MathTrace {
        let mut out = MathTrace::default();
        config.compute(&[Some(a), Some(b)], &mut out, &mut MathScratch::default()).unwrap();
        out
    }
    fn close(a: f32, b: f64, tolerance: f64) -> bool { (a as f64 - b).abs() <= tolerance }

    #[test]
    fn subtracting_b_cancels_common_hum() {
        let hum = |t| 2.0 * sine(50.0, t);
        let a = wave(4000, 0.0, DT, |t| hum(t) + 0.5 * sine(1000.0, t));
        let b = wave(4000, 0.0, DT, |t| hum(t) - 0.5 * sine(1000.0, t));
        let out = run(config(MathOp::Sub), volts(&a), volts(&b));
        assert!(out.samples.iter().enumerate().all(|(i, &v)| close(v, sine(1000.0, i as f64 * DT), 1e-6)));
        assert_eq!((out.unit, out.t0, out.dt, out.samples.len()), (MathUnit::Volts, 0.0, DT, 4000));
        assert!(close(out.rms, 0.5f64.sqrt(), 1e-3) && close(out.mean, 0.0, 1e-3));
        assert!(close(out.max, 1.0, 1e-3) && close(out.min, -1.0, 1e-3));
    }

    #[test]
    fn a_delay_lines_b_up_with_a() {
        // B is A, early by `shift` samples (late when negative).
        let signal = |t: f64| sine(1000.0, t) + 0.3 * sine(370.0, t);
        for shift in [0.0, 25.0, -25.0, 12.25, -7.5, 0.4] {
            let a = wave(2000, 0.0, DT, signal);
            let b = wave(2000, 0.0, DT, |t| signal(t + shift * DT));
            let aligned = MathConfig { delay_b_s: shift * DT, ..config(MathOp::Sub) };
            let out = run(aligned, volts(&a), volts(&b));
            // Linear interpolation of a 1 kHz sine at 100 kSa/s is within (w dt)^2 / 8.
            let tolerance = if shift.fract() == 0.0 { 1e-6 } else { 6e-4 };
            assert!(out.samples.iter().all(|&v| close(v, 0.0, tolerance)), "{shift}: {} {}", out.min, out.max);
            // Nothing past B's ends.
            assert_eq!(out.samples.len(), 2000 - shift.abs().ceil() as usize, "{shift}");
            assert!((out.t0 - shift.max(0.0).ceil() * DT).abs() < 1e-12);
            if shift != 0.0 {
                assert!(run(config(MathOp::Sub), volts(&a), volts(&b)).max > 0.02);
            }
        }
    }

    #[test]
    fn two_source_operations_and_their_units() {
        let v = [3.0, -2.0, 1.0, 5.0];
        let i = [4.0, 0.5, 0.0, -2.0];
        let power = run(config(MathOp::Mul), volts(&v), amps(&i));
        assert_eq!((power.samples, power.unit), (vec![12.0, -1.0, 0.0, -10.0], MathUnit::Watts));
        let sum = run(config(MathOp::Add), volts(&v), volts(&i));
        assert_eq!((sum.samples, sum.unit), (vec![7.0, -1.5, 1.0, 3.0], MathUnit::Volts));
        let hypot = run(config(MathOp::Hypot), volts(&v), volts(&i));
        assert_eq!(hypot.samples[0], 5.0);
        let ratio = run(config(MathOp::Div), volts(&v), volts(&i));
        assert_eq!(ratio.unit, MathUnit::Ratio);
        assert_eq!((ratio.samples[0], ratio.samples[1], ratio.samples[3]), (0.75, -4.0, -2.5));
        assert!(ratio.samples[2].is_finite());
        assert_eq!(run(config(MathOp::Div), volts(&[0.0]), volts(&[0.0])).samples, [0.0]);
        assert_eq!(MathOp::Add.unit(MathUnit::Volts, MathUnit::Amps), MathUnit::Mixed);
        assert_eq!(MathOp::Div.unit(MathUnit::Volts, MathUnit::Amps), MathUnit::Ohms);
    }

    #[test]
    fn one_source_operations_need_no_b() {
        let mut out = MathTrace::default();
        let mut compute = |op, samples: &[f32]| {
            config(op).compute(&[Some(volts(samples))], &mut out, &mut MathScratch::default()).unwrap();
            out.clone()
        };
        assert_eq!(compute(MathOp::Neg, &[1.0, -2.0]).samples, [-1.0, 2.0]);
        assert_eq!(compute(MathOp::Abs, &[1.0, -2.0]).samples, [1.0, 2.0]);

        let slope = compute(MathOp::Derivative, &wave(2000, 0.0, DT, |t| sine(100.0, t)));
        let w = 2.0 * PI * 100.0;
        assert_eq!(slope.unit, MathUnit::VoltsPerSec);
        assert!(slope.samples[1..1999].iter().enumerate().all(|(i, &v)| close(v, w * (w * (i + 1) as f64 * DT).cos(), 0.1)));
        assert_eq!(compute(MathOp::Derivative, &[1.0]).samples, [0.0]);

        let ramp = compute(MathOp::Integral, &[2.0; 1001]);
        assert_eq!(ramp.unit, MathUnit::VoltSec);
        assert!(ramp.samples.iter().enumerate().all(|(i, &v)| close(v, 2.0 * i as f64 * DT, 1e-8)));
    }

    #[test]
    fn different_time_bases_meet_on_a() {
        let signal = |t: f64| sine(200.0, t);
        let a = wave(1000, 0.002, DT, signal);
        // Four and a bit times slower, starting later and ending before A does.
        let dt = 4.3e-5;
        let b = wave(150, 0.004, dt, signal);
        let out = run(config(MathOp::Sub), MathSource { t0: 0.002, ..volts(&a) }, MathSource { t0: 0.004, dt, ..volts(&b) });
        assert!(out.samples.iter().all(|&v| close(v, 0.0, 5e-4)));
        assert!((out.t0 - 0.004).abs() < 1e-9);
        assert_eq!(out.samples.len(), (149.0 * dt / DT) as usize + 1);
    }

    #[test]
    fn scale_offset_and_prefilter_apply() {
        let out = run(MathConfig { scale: 10.0, offset: -1.0, ..config(MathOp::Add) }, volts(&[1.0, 2.0]), volts(&[1.0, 1.0]));
        assert_eq!(out.samples, [19.0, 29.0]);
        let mut a = vec![1.0; 50];
        a[20] = 30.0;
        let prefilter = PrefilterConfig::new(PrefilterKind::Median { taps: 3 });
        let out = run(MathConfig { prefilter, ..config(MathOp::Sub) }, volts(&a), volts(&[0.25; 50]));
        assert!(out.samples.iter().all(|&v| v == 0.75));
    }

    #[test]
    fn a_missing_or_unusable_source_is_named() {
        let (mut out, mut scratch) = (MathTrace::default(), MathScratch::default());
        let samples = [1.0; 10];
        let mut fail = |config: MathConfig, sources: &[Option<MathSource>]| {
            out.samples.push(1.0);
            let error = config.compute(sources, &mut out, &mut scratch).unwrap_err();
            assert!(out.samples.is_empty());
            error
        };
        let good = Some(volts(&samples));
        assert_eq!(fail(MathConfig::default(), &[good, good]), MathError::Disabled);
        assert_eq!(fail(config(MathOp::Sub), &[good, None]), MathError::NoSource(1));
        assert_eq!(fail(config(MathOp::Neg), &[Some(volts(&[]))]), MathError::NoSource(0));
        assert_eq!(fail(config(MathOp::Sub), &[good, Some(MathSource { dt: 0.0, ..volts(&samples) })]), MathError::BadTimebase);
        for delay_b_s in [1.0, -1.0] {
            assert_eq!(fail(MathConfig { delay_b_s, ..config(MathOp::Sub) }, &[good, good]), MathError::NoOverlap);
        }
        assert_eq!(fail(MathConfig { delay_b_s: f64::NAN, ..config(MathOp::Sub) }, &[good, good]), MathError::BadTimebase);
    }

    #[test]
    fn a_gap_stays_out_of_the_statistics() {
        let out = run(config(MathOp::Add), volts(&[1.0, f32::NAN, 3.0]), volts(&[0.0; 3]));
        assert_eq!((out.min, out.max, out.mean), (1.0, 3.0, 2.0));
        let area = run(config(MathOp::Integral), volts(&[1.0, 1.0, f32::NAN, 1.0, 1.0]), volts(&[]));
        assert!(close(area.samples[4], 2.0 * DT, 1e-10));
    }
}
