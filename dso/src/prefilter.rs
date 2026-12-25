//! Digital prefilters for one analog channel's record.
//!
//! A record is a short window on a signal that was already running, so no filter starts from rest:
//! notches first take out the hum they find in the opening cycles, the others start settled on the
//! record's own level or run in over its mirrored edge.
#![forbid(unsafe_code)]

use std::f64::consts::{PI, SQRT_2};

/// Mains drifts by about a tenth of a hertz; this quality keeps the notch wide enough to follow it.
const MAINS_Q: f64 = 5.0;
/// The highest usable corner, as a fraction of the sample rate.
const MAX_CORNER: f64 = 0.48;
/// Fundamental, second and third harmonic.
const MAX_NOTCHES: usize = 3;
/// The cycles of hum a notch reads to start settled.
const FIT_CYCLES: f64 = 4.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum PrefilterKind {
    #[default]
    Off,
    Notch50Hz,
    Notch60Hz,
    /// One notch at any frequency. Its width is `center_hz / q`.
    Notch { center_hz: f64, q: f64 },
    /// Butterworth, order 1 or 2. `zero_phase` runs it both ways, so edges keep their place.
    LowPass { cutoff_hz: f64, order: u8, zero_phase: bool },
    /// Butterworth, order 1 or 2: AC coupling at any corner.
    HighPass { cutoff_hz: f64, order: u8, zero_phase: bool },
    BandPass { low_hz: f64, high_hz: f64, zero_phase: bool },
    /// Centred moving average; an even `taps` takes one more, so edges keep their place.
    Boxcar { taps: usize },
    /// Centred median of 3, 5 or 7 samples: drops spikes and keeps edges sharp.
    Median { taps: usize },
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PrefilterConfig {
    pub kind: PrefilterKind,
    /// The mains notches also take out the second and third harmonic.
    pub harmonics: bool,
}

/// Working memory [`PrefilterConfig::apply`] reuses from frame to frame.
#[derive(Default)]
pub struct PrefilterScratch {
    samples: Vec<f32>,
}

impl PrefilterConfig {
    pub fn new(kind: PrefilterKind) -> Self {
        Self { kind, harmonics: false }
    }

    /// The shortest record that tells this notch's hum from a slope: one cycle.
    ///
    /// On a shorter one the notch does next to nothing. `None` for the other filters.
    pub fn min_window_s(&self) -> Option<f64> {
        let (centers, _) = self.notches()?;
        (centers[0].is_finite() && centers[0] > 0.0).then(|| 1.0 / centers[0])
    }

    fn notches(&self) -> Option<([f64; MAX_NOTCHES], f64)> {
        let mains = |hz: f64| {
            let harmonic = |n: f64| if self.harmonics { hz * n } else { f64::NAN };
            Some(([hz, harmonic(2.0), harmonic(3.0)], MAINS_Q))
        };
        match self.kind {
            PrefilterKind::Notch50Hz => mains(50.0),
            PrefilterKind::Notch60Hz => mains(60.0),
            PrefilterKind::Notch { center_hz, q } => {
                let q = if q.is_finite() { q.clamp(0.1, 1000.0) } else { MAINS_Q };
                Some(([center_hz, f64::NAN, f64::NAN], q))
            }
            _ => None,
        }
    }

    /// Filters `input` into `out`, which ends up as long as `input`.
    ///
    /// A gap (NaN or infinity) holds the last good sample. A filter with no meaning at this
    /// sample rate, such as a notch above Nyquist, leaves the samples as they are.
    pub fn apply(&self, input: &[f32], sample_rate_hz: f64, out: &mut Vec<f32>, scratch: &mut PrefilterScratch) {
        out.clear();
        out.extend_from_slice(input);
        if self.kind == PrefilterKind::Off || !sample_rate_hz.is_finite() || sample_rate_hz <= 0.0 || !fill_gaps(out) {
            return;
        }
        let corner = |hz: f64| (hz.is_finite() && hz > 0.0).then(|| hz.min(sample_rate_hz * MAX_CORNER) / sample_rate_hz);
        match self.kind {
            PrefilterKind::Off => {}
            PrefilterKind::Notch50Hz | PrefilterKind::Notch60Hz | PrefilterKind::Notch { .. } => {
                let Some((centers, q)) = self.notches() else { return };
                notch(out, centers.map(|hz| hz / sample_rate_hz), q);
            }
            PrefilterKind::LowPass { cutoff_hz, order, zero_phase } => {
                let Some(corner) = corner(cutoff_hz) else { return };
                low_pass(out, corner, order, zero_phase, scratch);
            }
            PrefilterKind::HighPass { cutoff_hz, order, zero_phase } => {
                let Some(corner) = corner(cutoff_hz) else { return };
                high_pass(out, corner, order, zero_phase);
            }
            PrefilterKind::BandPass { low_hz, high_hz, zero_phase } => {
                let (Some(a), Some(b)) = (corner(low_hz), corner(high_hz)) else { return };
                high_pass(out, a.min(b), 2, zero_phase);
                low_pass(out, a.max(b), 2, zero_phase, scratch);
            }
            PrefilterKind::Boxcar { taps } => boxcar(out, taps, scratch),
            PrefilterKind::Median { taps } => match taps {
                0..=3 => median::<3>(out, scratch),
                4..=5 => median::<5>(out, scratch),
                _ => median::<7>(out, scratch),
            },
        }
    }
}

/// Replaces every NaN and infinity by the last good sample before it, or the first good one.
/// False when no sample is good.
fn fill_gaps(samples: &mut [f32]) -> bool {
    let Some(&first) = samples.iter().find(|v| v.is_finite()) else { return false };
    let mut last = first;
    for v in samples {
        if v.is_finite() { last = *v } else { *v = last }
    }
    true
}

fn mean(samples: &[f32]) -> f64 {
    samples.iter().map(|&v| v as f64).sum::<f64>() / samples.len().max(1) as f64
}

#[derive(Clone, Copy, PartialEq)]
enum Response { Low, High, Notch }

/// A first or second order section in trapezoidal state-variable form, which stays exact with
/// corners a billion times below the sample rate, where a direct-form biquad loses its poles.
struct Section {
    response: Response,
    first_order: bool,
    k: f64,
    a1: f64,
    a2: f64,
    a3: f64,
    s1: f64,
    s2: f64,
}

impl Section {
    /// `g` is the prewarped corner, `tan(pi * corner / sample rate)`.
    fn new(response: Response, g: f64, q: f64, first_order: bool) -> Self {
        let k = 1.0 / q;
        let a1 = if first_order { g / (1.0 + g) } else { 1.0 / (1.0 + g * (g + k)) };
        Self { response, first_order, k, a1, a2: g * a1, a3: g * g * a1, s1: 0.0, s2: 0.0 }
    }

    /// The state of a section that has seen `level` forever.
    fn settle(&mut self, level: f64) {
        (self.s1, self.s2) = if self.first_order { (level, 0.0) } else { (0.0, level) };
    }

    #[inline(always)]
    fn step(&mut self, x: f64) -> f64 {
        if self.first_order {
            let v = (x - self.s1) * self.a1;
            let low = v + self.s1;
            self.s1 = low + v;
            return if self.response == Response::Low { low } else { x - low };
        }
        let v3 = x - self.s2;
        let band = self.a1 * self.s1 + self.a2 * v3;
        let low = self.s2 + self.a2 * self.s1 + self.a3 * v3;
        self.s1 = 2.0 * band - self.s1;
        self.s2 = 2.0 * low - self.s2;
        match self.response {
            Response::Low => low,
            Response::High => x - self.k * band - low,
            Response::Notch => x - self.k * band,
        }
    }
}

/// Both passes of a zero-phase filter together reach -3 dB at the corner asked for, so each pass
/// has its own corner moved out by this factor.
fn zero_phase_shift(order: u8) -> f64 {
    (SQRT_2 - 1.0).powf(-0.5 / if order <= 1 { 1.0 } else { 2.0 })
}

fn low_pass(samples: &mut [f32], corner: f64, order: u8, zero_phase: bool, scratch: &mut PrefilterScratch) {
    let Some(last) = samples.len().checked_sub(1) else { return };
    let mut g = (PI * corner).tan();
    if zero_phase { g *= zero_phase_shift(order) }
    let mut section = Section::new(Response::Low, g, SQRT_2.recip(), order <= 1);
    // Eight time constants of mirrored signal, when the record has them.
    let pad = ((8.0 / (2.0 * g)).ceil() as usize).min(last);
    // Mirrored through the end point, so a level and a slope both run on unbroken.
    let mirror = |edge: f32, v: f32| 2.0 * edge as f64 - v as f64;
    let edge = samples[0];
    section.settle(mirror(edge, samples[pad]));
    for &v in samples[1..=pad].iter().rev() { section.step(mirror(edge, v)); }
    let tail = &mut scratch.samples;
    tail.clear();
    if zero_phase {
        let edge = samples[last];
        tail.extend(samples[last - pad..last].iter().rev().map(|&v| mirror(edge, v) as f32));
    }
    for v in samples.iter_mut() { *v = section.step(*v as f64) as f32 }
    if zero_phase {
        for v in tail.iter_mut() { *v = section.step(*v as f64) as f32 }
        section.settle(tail.last().map_or(samples[last], |&v| v) as f64);
        for &v in tail.iter().rev() { section.step(v as f64); }
        for v in samples.iter_mut().rev() { *v = section.step(*v as f64) as f32 }
    }
}

fn high_pass(samples: &mut [f32], corner: f64, order: u8, zero_phase: bool) {
    let mut g = (PI * corner).tan();
    if zero_phase { g /= zero_phase_shift(order) }
    let mut section = Section::new(Response::High, g, SQRT_2.recip(), order <= 1);
    // The record's mean is its DC level, wherever in a cycle the record begins.
    section.settle(mean(samples));
    for v in samples.iter_mut() { *v = section.step(*v as f64) as f32 }
    if zero_phase {
        section.settle(mean(samples));
        for v in samples.iter_mut().rev() { *v = section.step(*v as f64) as f32 }
    }
}

/// Notches at `centers` (fractions of the sample rate; those past Nyquist or NaN are skipped).
///
/// A notch at rest rings for `q` cycles when hum arrives. The hum in the opening cycles is
/// subtracted from the whole record first: a settled notch passes none of it, so the result is
/// the notch's own output with only its start-up ringing gone.
fn notch(samples: &mut [f32], centers: [f64; MAX_NOTCHES], q: f64) {
    let mut omega = [0.0; MAX_NOTCHES];
    let mut count = 0;
    for center in centers {
        if center > 0.0 && center <= MAX_CORNER {
            omega[count] = 2.0 * PI * center;
            count += 1;
        }
    }
    let omega = &omega[..count];
    let Some(&base) = omega.first() else { return };
    let cycle = 2.0 * PI / base;
    let window = &samples[..samples.len().min((cycle * FIT_CYCLES).ceil() as usize)];
    // One sample short of a cycle still spans it.
    if window.len() as f64 + 1.0 >= cycle && window.len() > 4 * count + 2 {
        if let Some(hum) = fit_hum(window, omega) {
            let middle = (window.len() - 1) as f64 * 0.5;
            for (&w, (cosine, sine)) in omega.iter().zip(hum) {
                let mut turn = Turn::new(w, -middle);
                for v in samples.iter_mut() {
                    *v = (*v as f64 - cosine * turn.cos - sine * turn.sin) as f32;
                    turn.advance();
                }
            }
        }
    }
    let level = mean(samples);
    for &w in omega {
        let mut section = Section::new(Response::Notch, (w * 0.5).tan(), q, false);
        section.settle(level);
        for v in samples.iter_mut() { *v = section.step(*v as f64) as f32 }
    }
}

/// A unit phasor stepping by a fixed angle per sample.
struct Turn { cos: f64, sin: f64, step_cos: f64, step_sin: f64 }

impl Turn {
    fn new(omega: f64, start: f64) -> Self {
        let (sin, cos) = (omega * start).sin_cos();
        let (step_sin, step_cos) = omega.sin_cos();
        Self { cos, sin, step_cos, step_sin }
    }
    #[inline(always)]
    fn advance(&mut self) {
        (self.cos, self.sin) = (
            self.cos * self.step_cos - self.sin * self.step_sin,
            self.sin * self.step_cos + self.cos * self.step_sin,
        );
    }
}

/// Least-squares cosine and sine amplitudes of each tone, next to a free DC level.
///
/// Time runs from the window's middle: cosines and sines are then orthogonal, and the sums of
/// their products have closed forms, so only the signal's own products need a pass.
fn fit_hum(window: &[f32], omega: &[f64]) -> Option<[(f64, f64); MAX_NOTCHES]> {
    const N: usize = MAX_NOTCHES + 1;
    let len = window.len() as f64;
    let middle = (len - 1.0) * 0.5;
    // Sum over the window of cos(w * t).
    let kernel = |w: f64| {
        let half = (w * 0.5).sin();
        if half.abs() < 1e-15 { len } else { (len * w * 0.5).sin() / half }
    };
    let mut even = [[0.0; N + 1]; N];
    let mut odd = [[0.0; N + 1]; N];
    let level = mean(window);
    even[0][0] = len;
    for (i, &a) in omega.iter().enumerate() {
        even[0][i + 1] = kernel(a);
        even[i + 1][0] = kernel(a);
        for (j, &b) in omega.iter().enumerate() {
            let (difference, sum) = (kernel(a - b), kernel(a + b));
            even[i + 1][j + 1] = 0.5 * (difference + sum);
            odd[i][j] = 0.5 * (difference - sum);
        }
        let mut turn = Turn::new(a, -middle);
        let (mut cosine, mut sine) = (0.0, 0.0);
        for &v in window {
            let v = v as f64 - level;
            cosine += v * turn.cos;
            sine += v * turn.sin;
            turn.advance();
        }
        even[i + 1][N] = cosine;
        odd[i][N] = sine;
    }
    let cosines = solve(&mut even, omega.len() + 1)?;
    let sines = solve(&mut odd, omega.len())?;
    let mut hum = [(0.0, 0.0); MAX_NOTCHES];
    for (i, tone) in hum.iter_mut().enumerate().take(omega.len()) {
        *tone = (cosines[i + 1], sines[i]);
    }
    Some(hum)
}

/// Solves the first `n` equations by elimination with pivoting; the last column is the right side.
fn solve<const N: usize, const M: usize>(m: &mut [[f64; M]; N], n: usize) -> Option<[f64; N]> {
    let scale = (0..n).map(|i| m[i][i].abs()).fold(0.0, f64::max);
    for col in 0..n {
        let pivot = (col..n).max_by(|&a, &b| m[a][col].abs().total_cmp(&m[b][col].abs()))?;
        m.swap(col, pivot);
        let row = m[col];
        if !(row[col].abs() > scale * 1e-9) { return None }
        for (r, other) in m.iter_mut().enumerate().take(n) {
            if r == col { continue }
            let factor = other[col] / row[col];
            for (v, p) in other.iter_mut().zip(row) { *v -= factor * p }
        }
    }
    let mut x = [0.0; N];
    for i in 0..n { x[i] = m[i][M - 1] / m[i][i] }
    Some(x)
}

/// Near the ends the average covers the samples there are.
fn boxcar(samples: &mut [f32], taps: usize, scratch: &mut PrefilterScratch) {
    let half = (taps / 2).min(samples.len());
    if half == 0 { return }
    let source = &mut scratch.samples;
    source.clear();
    source.extend_from_slice(samples);
    let mut sum: f64 = source[..half].iter().map(|&v| v as f64).sum();
    for (i, v) in samples.iter_mut().enumerate() {
        if let Some(&entering) = source.get(i + half) { sum += entering as f64 }
        if i > half { sum -= source[i - half - 1] as f64 }
        let count = (i + half + 1).min(source.len()) - i.saturating_sub(half);
        *v = (sum / count as f64) as f32;
    }
}

/// The end samples repeat past the ends.
fn median<const N: usize>(samples: &mut [f32], scratch: &mut PrefilterScratch) {
    let Some(last) = samples.len().checked_sub(1) else { return };
    let source = &mut scratch.samples;
    source.clear();
    source.extend_from_slice(samples);
    for (i, v) in samples.iter_mut().enumerate() {
        let mut window: [f32; N] = std::array::from_fn(|k| source[(i + k).saturating_sub(N / 2).min(last)]);
        window.sort_unstable_by(f32::total_cmp);
        *v = window[N / 2];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f64 = 100_000.0;

    fn wave(len: usize, fs: f64, f: impl Fn(f64) -> f64) -> Vec<f32> {
        (0..len).map(|i| f(i as f64 / fs) as f32).collect()
    }
    fn sine(hz: f64, t: f64) -> f64 { (2.0 * PI * hz * t).sin() }
    fn run(kind: PrefilterKind, harmonics: bool, input: &[f32], fs: f64) -> Vec<f32> {
        let mut out = Vec::new();
        PrefilterConfig { kind, harmonics }.apply(input, fs, &mut out, &mut PrefilterScratch::default());
        assert_eq!(out.len(), input.len());
        out
    }
    /// The amplitude of one tone over whole cycles.
    fn tone(samples: &[f32], hz: f64, fs: f64) -> f64 {
        let (mut re, mut im) = (0.0, 0.0);
        for (i, &v) in samples.iter().enumerate() {
            let (s, c) = (2.0 * PI * hz * i as f64 / fs).sin_cos();
            re += v as f64 * c;
            im += v as f64 * s;
        }
        2.0 * re.hypot(im) / samples.len() as f64
    }
    fn db(ratio: f64) -> f64 { 20.0 * ratio.log10() }
    fn peak(samples: &[f32]) -> f32 { samples.iter().fold(0.0, |m, v| m.max(v.abs())) }

    #[test]
    fn mains_notches_strip_hum_and_keep_the_signal() {
        for (kind, mains) in [(PrefilterKind::Notch50Hz, 50.0), (PrefilterKind::Notch60Hz, 60.0)] {
            // The phase puts the record's start at the hum's worst place for a filter at rest.
            let input = wave(10_000, FS, |t| 1.2 + 2.0 * (2.0 * PI * mains * t + 1.0).sin() + 0.5 * sine(1000.0, t) + 0.25 * sine(10_000.0, t));
            let out = run(kind, false, &input, FS);
            assert!(db(tone(&out, mains, FS) / 2.0) < -40.0, "{mains}: {}", db(tone(&out, mains, FS) / 2.0));
            assert!((tone(&out, 1000.0, FS) / 0.5 - 1.0).abs() < 0.02);
            assert!((tone(&out, 10_000.0, FS) / 0.25 - 1.0).abs() < 0.02);
            assert!((mean(&out) - 1.2).abs() < 0.01);
            // Every sample, the first included, stays within the clean signal's own swing.
            let clean = wave(10_000, FS, |t| 1.2 + 0.5 * sine(1000.0, t) + 0.25 * sine(10_000.0, t));
            let worst = out.iter().zip(&clean).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(worst < 0.05, "{mains}: {worst}");
        }
    }

    #[test]
    fn the_notch_follows_drifting_mains() {
        // 49.9 Hz on a one-second record.
        let input = wave(20_000, 20_000.0, |t| sine(49.9, t));
        let out = run(PrefilterKind::Notch50Hz, false, &input, 20_000.0);
        assert!(peak(&out) < 0.04, "{}", peak(&out));
    }

    #[test]
    fn mains_harmonics_go_only_when_asked() {
        let input = wave(10_000, FS, |t| sine(50.0, t) + 0.4 * sine(100.0, t) + 0.3 * sine(150.0, t) + 0.5 * sine(1000.0, t));
        let kept = run(PrefilterKind::Notch50Hz, false, &input, FS);
        assert!(tone(&kept, 100.0, FS) > 0.35 && tone(&kept, 150.0, FS) > 0.27);
        let out = run(PrefilterKind::Notch50Hz, true, &input, FS);
        for (hz, amplitude) in [(50.0, 1.0), (100.0, 0.4), (150.0, 0.3)] {
            assert!(db(tone(&out, hz, FS) / amplitude) < -35.0, "{hz}");
        }
        assert!((tone(&out, 1000.0, FS) / 0.5 - 1.0).abs() < 0.02);
    }

    #[test]
    fn a_notch_shorter_than_its_hum_leaves_the_record_alone() {
        // 1 ms at 1 GSa/s: 50 Hz is a slope here.
        let config = PrefilterConfig::new(PrefilterKind::Notch50Hz);
        assert_eq!(config.min_window_s(), Some(0.02));
        let input = wave(100_000, 1e8, |t| 3.3 + 0.5 * sine(10_000.0, t));
        let out = run(config.kind, false, &input, 1e8);
        let worst = out.iter().zip(&input).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(worst < 0.01, "{worst}");
    }

    #[test]
    fn an_arbitrary_notch_takes_out_ripple() {
        let input = wave(20_000, 1e7, |t| 5.0 + 0.2 * sine(100_000.0, t) + 0.1 * sine(5_000.0, t));
        let out = run(PrefilterKind::Notch { center_hz: 100_000.0, q: 8.0 }, false, &input, 1e7);
        assert!(db(tone(&out, 100_000.0, 1e7) / 0.2) < -40.0);
        assert!((tone(&out, 5_000.0, 1e7) / 0.1 - 1.0).abs() < 0.02);
    }

    #[test]
    fn low_pass_is_three_db_down_at_its_corner() {
        for order in [1, 2] {
            for zero_phase in [false, true] {
                let kind = PrefilterKind::LowPass { cutoff_hz: 1000.0, order, zero_phase };
                let at = |hz: f64| tone(&run(kind, false, &wave(10_000, FS, |t| sine(hz, t)), FS)[4000..6000], hz, FS);
                assert!((db(at(1000.0)) + 3.01).abs() < 0.1, "{order} {zero_phase}: {}", db(at(1000.0)));
                assert!(at(100.0) > 0.985);
                assert!(db(at(20_000.0)) < if order == 1 { -25.0 } else { -45.0 });
            }
        }
    }

    #[test]
    fn zero_phase_keeps_an_edge_in_place() {
        let step: Vec<f32> = (0..2000).map(|i| if i < 1000 { 0.0 } else { 1.0 }).collect();
        let crossing = |zero_phase| {
            let out = run(PrefilterKind::LowPass { cutoff_hz: 2000.0, order: 2, zero_phase }, false, &step, FS);
            assert!(out[0].abs() < 1e-3 && (out[1999] - 1.0).abs() < 1e-3);
            out.iter().position(|&v| v >= 0.5).unwrap()
        };
        assert!((999..=1001).contains(&crossing(true)));
        assert!(crossing(false) > 1005);
        // A level and a slope reach both ends unbent.
        let ramp: Vec<f32> = (0..2000).map(|i| 2.0 + i as f32 * 1e-3).collect();
        let out = run(PrefilterKind::LowPass { cutoff_hz: 2000.0, order: 2, zero_phase: true }, false, &ramp, FS);
        assert!(out.iter().zip(&ramp).all(|(a, b)| (a - b).abs() < 1e-3));
    }

    #[test]
    fn high_pass_takes_the_dc_from_the_first_sample_on() {
        let input = wave(10_000, FS, |t| 12.0 + 0.1 * sine(1000.0, t));
        for order in [1, 2] {
            for zero_phase in [false, true] {
                let out = run(PrefilterKind::HighPass { cutoff_hz: 10.0, order, zero_phase }, false, &input, FS);
                assert!(peak(&out) < 0.11, "{order} {zero_phase}: {}", peak(&out));
                assert!((tone(&out, 1000.0, FS) / 0.1 - 1.0).abs() < 0.01);
            }
        }
        let kind = PrefilterKind::HighPass { cutoff_hz: 1000.0, order: 2, zero_phase: true };
        let corner = tone(&run(kind, false, &wave(10_000, FS, |t| sine(1000.0, t)), FS)[4000..6000], 1000.0, FS);
        assert!((db(corner) + 3.01).abs() < 0.1, "{}", db(corner));
    }

    #[test]
    fn band_pass_keeps_only_the_band() {
        let input = wave(20_000, FS, |t| 3.0 + sine(50.0, t) + sine(2000.0, t) + sine(40_000.0, t));
        for zero_phase in [false, true] {
            // The corners may come in either order.
            let out = run(PrefilterKind::BandPass { low_hz: 5000.0, high_hz: 800.0, zero_phase }, false, &input, FS);
            let settled = &out[4000..16_000];
            assert!((0.9..1.02).contains(&tone(settled, 2000.0, FS)));
            assert!(db(tone(settled, 50.0, FS)) < -40.0 && db(tone(settled, 40_000.0, FS)) < -35.0);
            assert!(mean(settled).abs() < 1e-3);
        }
    }

    #[test]
    fn boxcar_averages_and_stays_centred() {
        let mut input = vec![0.0; 21];
        input[10] = 5.0;
        for taps in [4, 5] {
            let out = run(PrefilterKind::Boxcar { taps }, false, &input, FS);
            for (i, v) in out.iter().enumerate() {
                assert!((v - if (8..=12).contains(&i) { 1.0 } else { 0.0 }).abs() < 1e-6);
            }
        }
        let level = run(PrefilterKind::Boxcar { taps: 999 }, false, &[2.0; 10], FS);
        assert!(level.iter().all(|&v| v == 2.0));
    }

    #[test]
    fn median_drops_spikes_and_keeps_edges() {
        let clean: Vec<f32> = (0..100).map(|i| if i < 50 { 0.0 } else { 3.3 }).collect();
        for (taps, width) in [(3, 1), (5, 2), (7, 3)] {
            let mut input = clean.clone();
            input[20..20 + width].fill(40.0);
            input[70..70 + width].fill(-40.0);
            assert_eq!(run(PrefilterKind::Median { taps }, false, &input, FS), clean, "{taps}");
        }
    }

    #[test]
    fn odd_settings_and_records_never_break_the_trace() {
        let bad = [f64::NAN, f64::INFINITY, -1.0, 0.0, 1e-9, 1e12];
        let mut kinds = vec![PrefilterKind::Off, PrefilterKind::Notch50Hz, PrefilterKind::Notch60Hz];
        kinds.extend([0, 1, 2, 3, usize::MAX].map(|taps| PrefilterKind::Boxcar { taps }));
        kinds.extend([0, 4, usize::MAX].map(|taps| PrefilterKind::Median { taps }));
        for hz in bad {
            kinds.extend(bad.map(|q| PrefilterKind::Notch { center_hz: hz, q }));
            for zero_phase in [false, true] {
                kinds.extend([0, 1, 9].map(|order| PrefilterKind::LowPass { cutoff_hz: hz, order, zero_phase }));
                kinds.extend([0, 1, 9].map(|order| PrefilterKind::HighPass { cutoff_hz: hz, order, zero_phase }));
                kinds.push(PrefilterKind::BandPass { low_hz: hz, high_hz: 100.0, zero_phase });
            }
        }
        let gaps = [f32::NAN, 1.0, f32::INFINITY, 2.0, f32::NEG_INFINITY, 1.5, 1.0, 2.0, 1.0, 2.0];
        for kind in kinds {
            for fs in [f64::NAN, 0.0, 1.0, 120.0, 1e9] {
                for len in 0..=gaps.len() {
                    let out = run(kind, true, &gaps[..len], fs);
                    if len > 1 && fs > 0.0 && kind != PrefilterKind::Off {
                        assert!(out.iter().all(|v| v.is_finite() && v.abs() < 20.0), "{kind:?} {fs} {len}: {out:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn buffers_are_reused() {
        let input = wave(1000, FS, |t| sine(1000.0, t));
        let (mut out, mut scratch) = (Vec::new(), PrefilterScratch::default());
        let config = PrefilterConfig::new(PrefilterKind::LowPass { cutoff_hz: 5000.0, order: 2, zero_phase: true });
        config.apply(&input, FS, &mut out, &mut scratch);
        let before = (out.as_ptr(), scratch.samples.as_ptr());
        config.apply(&input, FS, &mut out, &mut scratch);
        assert_eq!(before, (out.as_ptr(), scratch.samples.as_ptr()));
    }
}
