//! Stereo measurements of one calibrated acquisition. Triggered scope records
//! have no sample-continuity guarantee; every record starts fresh filters and gates.
use crate::{
    capture::{Channel, Coupling, Frame},
    record_history::Frames,
    spectrum::RealFft,
};
use makepad_audio_dsp::loudness::{lufs, KWeighting};
use makepad_widgets::makepad_platform::thread::{Class, TaskHandle, TaskPool};
use std::{collections::VecDeque, sync::Arc, time::Instant};

#[derive(Debug)]
pub struct Band {
    pub hz: f64,
    /// Stereo mean power in this band, relative to the square of the peak-voltage reference.
    pub dbfs: Option<f64>,
}

#[derive(Clone, Copy, Debug)]
pub struct RadarPoint {
    pub record: u64,
    pub observed_at: Instant,
    /// End of the measured window relative to this record's receipt (zero at its last sample).
    pub offset_s: f64,
    pub lufs: Option<f64>,
    pub rms_dbfs: f64,
    pub gap_before: bool,
}

#[derive(Debug)]
pub struct Reading {
    pub record: u64,
    pub samples: usize,
    pub sample_rate_hz: f64,
    #[allow(dead_code)]
    pub full_scale_vpk: f64,
    pub source: &'static str,
    pub peak_dbfs: [f64; 2],
    pub rms_dbfs: [f64; 2],
    pub correlation: Option<f64>,
    pub mono_delta_db: Option<f64>,
    pub momentary_lufs: Option<f64>,
    pub short_term_lufs: Option<f64>,
    pub integrated_lufs: Option<f64>,
    /// FIR-valid interior only. The neighboring samples outside a scope record are unknown.
    pub true_peak_dbtp: [Option<f64>; 2],
    pub bands: Vec<Band>,
    #[allow(dead_code)]
    pub rta_resolution_hz: f64,
    /// Simultaneous L/R samples in peak-reference units.
    pub phase: Vec<[f32; 2]>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Setup {
    reference: u64,
    raw: bool,
    n: usize,
    dt: u64,
    origin: u64,
    scales: [u64; 2],
    offsets: [u64; 2],
    coupling: [Coupling; 2],
}

struct Pair<'a> {
    samples: [&'a [f32]; 2],
    record: u64,
    observed_at: Instant,
    setup: Setup,
}
impl<'a> Pair<'a> {
    fn from_frames(frames: [&'a Frame; 2], reference: f64) -> Result<Self, &'static str> {
        let [l, r] = frames;
        if !reference.is_finite() || reference <= 0. {
            return Err("Enter a positive finite full-scale voltage");
        }
        if l.channel != Channel::Ch1
            || r.channel != Channel::Ch2
            || frames
                .iter()
                .any(|f| !f.channel_enabled[0] || !f.channel_enabled[1])
        {
            return Err("Enable CH1 left and CH2 right");
        }
        if l.hardware_frames != r.hardware_frames || l.sequence != r.sequence {
            return Err("Waiting for the same stereo acquisition");
        }
        if frames.iter().any(|f| f.clipped) {
            return Err("Input clipped · increase the voltage range");
        }
        if frames.iter().any(|f| {
            f.coupling == Coupling::Ground
                || !f.volts_per_div.is_finite()
                || f.volts_per_div <= 0.
                || !f.offset_volts.is_finite()
        }) {
            return Err("Stereo voltage calibration unavailable");
        }
        let (left, right, raw) = if let (Some(a), Some(b)) = (&l.phase_raw, &r.phase_raw) {
            (
                (a.samples.as_slice(), a.x_increment, a.x_origin),
                (b.samples.as_slice(), b.x_increment, b.x_origin),
                true,
            )
        } else if l.timed_samples == Some(true) && r.timed_samples == Some(true) {
            (
                (l.samples.as_slice(), l.x_increment, l.x_origin),
                (r.samples.as_slice(), r.x_increment, r.x_origin),
                false,
            )
        } else {
            return Err("Waiting for paired RAW or certified timed samples");
        };
        let (samples, dt, origin) = left;
        let n = samples.len();
        let tol = dt.min(right.1) * 1e-6;
        if n < 2
            || right.0.len() != n
            || !dt.is_finite()
            || !right.1.is_finite()
            || dt <= 0.
            || right.1 <= 0.
            || !dt.recip().is_finite()
            || !origin.is_finite()
            || !right.2.is_finite()
            || !(origin + dt * n as f64).is_finite()
            || (origin - right.2).abs() > tol
            || ((origin - right.2) + (n - 1) as f64 * (dt - right.1)).abs() > tol
        {
            return Err("Stereo sample grids differ or have no calibrated timebase");
        }
        let setup = Setup {
            reference: reference.to_bits(),
            raw,
            n,
            dt: dt.to_bits(),
            origin: origin.to_bits(),
            scales: frames.map(|f| f.volts_per_div.to_bits()),
            offsets: frames.map(|f| f.offset_volts.to_bits()),
            coupling: frames.map(|f| f.coupling),
        };
        Ok(Self {
            samples: [samples, right.0],
            record: l.hardware_frames,
            observed_at: l.received_at.max(r.received_at),
            setup,
        })
    }
}

const RADAR_POINTS: usize = 600;
const RADAR_SECONDS: f64 = 60.;
fn db(v: f64) -> f64 {
    20. * v.log10()
}

struct Analysis {
    reading: Reading,
    radar: VecDeque<RadarPoint>,
}
fn measure(pair: Pair<'_>) -> Result<Analysis, &'static str> {
    let [left, right] = pair.samples;
    let n = left.len();
    let dt = f64::from_bits(pair.setup.dt);
    let rate = dt.recip();
    let reference = f64::from_bits(pair.setup.reference);
    let ref_db = db(reference);
    let mut peaks = [0_f64; 2];
    let mut power = [0.; 2];
    let mut cross = 0.;
    let mut mono = 0.;
    for (&l, &r) in left.iter().zip(right) {
        if !l.is_finite() || !r.is_finite() {
            return Err("Non-finite stereo sample");
        }
        let (l, r) = (f64::from(l), f64::from(r));
        peaks[0] = peaks[0].max(l.abs());
        peaks[1] = peaks[1].max(r.abs());
        power[0] += l * l;
        power[1] += r * r;
        cross += l * r;
        let mid = 0.5 * (l + r);
        mono += mid * mid;
    }
    if peaks[0].max(peaks[1]) / reference > f64::from(f32::MAX) {
        return Err("Full-scale reference too small for phase display");
    }
    // Zero-lag normalized cross-power and coherent (L+R)/2 fold-down.
    let correlation = (power[0] > 0. && power[1] > 0.)
        .then(|| (cross / (power[0] * power[1]).sqrt()).clamp(-1., 1.));
    let stereo_power = (power[0] + power[1]) * 0.5;
    let mono_delta_db = (stereo_power > 0.).then(|| 10. * (mono / stereo_power).log10());
    let rms_dbfs = power.map(|p| 10. * (p / n as f64).log10() - ref_db);
    let rms = 10. * (stereo_power / n as f64).log10() - ref_db;
    let peak_dbfs = peaks.map(|p| db(p) - ref_db);
    let count = n.min(512);
    let phase = (0..count)
        .map(|j| {
            let i = j * (n - 1) / (count - 1);
            [
                (f64::from(left[i]) / reference) as f32,
                (f64::from(right[i]) / reference) as f32,
            ]
        })
        .collect();
    let (bands, rta_resolution_hz) = rta(pair.samples, rate, peaks[0].max(peaks[1]), ref_db);
    let (momentary_lufs, short_term_lufs, integrated_lufs, radar) =
        loudness(&pair, rate, ref_db, rms);
    let true_peak_dbtp = pair
        .samples
        .map(|x| true_peak(x, rate).map(|v| db(v) - ref_db));
    let reading = Reading {
        record: pair.record,
        samples: n,
        sample_rate_hz: rate,
        full_scale_vpk: reference,
        source: if pair.setup.raw {
            "Paired RAW"
        } else {
            "Timed display"
        },
        peak_dbfs,
        rms_dbfs,
        correlation,
        mono_delta_db,
        momentary_lufs,
        short_term_lufs,
        integrated_lufs,
        true_peak_dbtp,
        bands,
        rta_resolution_hz,
        phase,
    };
    Ok(Analysis { reading, radar })
}

const CENTERS: [f64; 31] = [
    20., 25., 31.5, 40., 50., 63., 80., 100., 125., 160., 200., 250., 315., 400., 500., 630., 800.,
    1000., 1250., 1600., 2000., 2500., 3150., 4000., 5000., 6300., 8000., 10000., 12500., 16000.,
    20000.,
];

/// One-sided Hann periodogram of the latest common window. Fractional edge
/// bins distribute energy between adjacent bands. Padding never increases
/// the record's resolving power. L/R are combined in power, preserving antiphase audio.
fn rta(samples: [&[f32]; 2], rate: f64, peak: f64, ref_db: f64) -> (Vec<Band>, f64) {
    let used = samples[0].len().min(crate::capture::ANALYSIS_POINTS);
    let fft_len = used.next_power_of_two().max(16384);
    let bin = rate / fft_len as f64;
    let resolution = rate / used as f64;
    let mut bands: Vec<_> = CENTERS.iter().map(|&hz| Band { hz, dbfs: None }).collect();
    let mut ranges = Vec::new();
    for (i, &center) in CENTERS.iter().enumerate() {
        let low = if i == 0 {
            20.
        } else {
            (CENTERS[i - 1] * center).sqrt()
        };
        let high = if i + 1 == CENTERS.len() {
            20000.
        } else {
            (center * CENTERS[i + 1]).sqrt()
        };
        if high <= rate * 0.5 * (1. + 1e-12) && high - low >= resolution {
            ranges.push((i, low / bin, high / bin));
        }
    }
    if ranges.is_empty() {
        return (bands, resolution);
    }
    if peak == 0. {
        for &(i, _, _) in &ranges {
            bands[i].dbfs = Some(f64::NEG_INFINITY);
        }
        return (bands, resolution);
    }
    let mut data = vec![0_f32; fft_len];
    let mut fft = RealFft::default();
    let window: Vec<_> = (0..used)
        .map(|i| 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / used as f64).cos())
        .collect();
    let window_power = window.iter().map(|v| v * v).sum::<f64>();
    let mut energy = vec![0.; fft_len / 2 + 1];
    for x in samples {
        let suffix = &x[x.len() - used..];
        let mean = suffix.iter().map(|&v| f64::from(v)).sum::<f64>() / used as f64;
        let mut nyquist = 0.;
        for (i, ((&sample, &w), slot)) in suffix.iter().zip(&window).zip(&mut data).enumerate() {
            *slot = ((f64::from(sample) - mean) / peak * w) as f32;
            nyquist += if i % 2 == 0 {
                f64::from(*slot)
            } else {
                -f64::from(*slot)
            };
        }
        for (sum, power) in energy[1..].iter_mut().zip(fft.interior_powers(&data)) {
            *sum += power;
        }
        // The Nyquist bin has no conjugate; its one-sided bandwidth is half a bin.
        energy[fft_len / 2] += nyquist * nyquist;
    }
    let correction = db(peak) - ref_db - 10. * (fft_len as f64 * window_power).log10();
    for (i, low, high) in ranges {
        let lo = (low - 0.5).ceil().max(1.) as usize;
        let hi = ((high + 0.5).floor() as usize).min(energy.len() - 1);
        let mut sum = 0.;
        for (k, &v) in energy.iter().enumerate().take(hi + 1).skip(lo) {
            let overlap = (high.min(k as f64 + 0.5) - low.max(k as f64 - 0.5)).clamp(0., 1.);
            sum += overlap * v;
        }
        bands[i].dbfs = Some(10. * sum.log10() + correction);
    }
    (bands, resolution)
}

// BS.1770-5 Annex 2, four phases of the 48-tap interpolation FIR, in units of 1/8192.
// Only windows with all twelve real samples enter the estimate.
const TP_FIR: [[f64; 12]; 4] = [
    [
        14., 90., -161., 272., -487., 1125., 7964., -838., 390., -218., 122., -68.,
    ],
    [
        -239., 240., -424., 730., -1364., 3810., 6388., -1641., 832., -477., 271., -155.,
    ],
    [
        -155., 271., -477., 832., -1641., 6388., 3810., -1364., 730., -424., 240., -239.,
    ],
    [
        -68., 122., -218., 390., -838., 7964., 1125., -487., 272., -161., 90., 14.,
    ],
];
fn true_peak(samples: &[f32], rate: f64) -> Option<f64> {
    if rate < 48_000. * (1. - 1e-12) || samples.len() < 12 {
        return None;
    }
    let mut max = 0_f64;
    for window in samples.windows(12) {
        for phase in &TP_FIR {
            let mut sum = 0.;
            for (&v, &tap) in window.iter().zip(phase) {
                sum += f64::from(v) * tap;
            }
            max = max.max(sum.abs());
        }
    }
    Some(max / 8192.)
}

#[derive(Clone, Copy, Default)]
struct Energy {
    weighted: f64,
    stereo: f64,
    samples: usize,
}
fn gated(blocks: &[f64], ref_db: f64) -> Option<f64> {
    let average_above = |gate: f64| {
        let threshold =
            10f64.powf((gate + ref_db - makepad_audio_dsp::loudness::LUFS_OFFSET) / 10.);
        let (total, n) = blocks
            .iter()
            .filter(|&&v| v > threshold)
            .fold((0., 0_usize), |(s, n), v| (s + v, n + 1));
        (n > 0).then(|| lufs(total / n as f64) - ref_db)
    };
    let absolute = average_above(-70.)?;
    average_above((-70_f64).max(absolute - 10.))
}

fn loudness(
    pair: &Pair<'_>,
    rate: f64,
    ref_db: f64,
    record_rms: f64,
) -> (Option<f64>, Option<f64>, Option<f64>, VecDeque<RadarPoint>) {
    let [left, right] = pair.samples;
    let n = left.len();
    let mut radar = VecDeque::new();
    let point = |end: usize, m, rms, gap| RadarPoint {
        record: pair.record,
        observed_at: pair.observed_at,
        offset_s: -((n - end) as f64) / rate,
        lufs: m,
        rms_dbfs: rms,
        gap_before: gap,
    };
    // Round only clock representation noise down; a fractional missing sample
    // never completes a 400 ms or 3 s observation.
    let frames_for = |seconds: f64| {
        let count = rate * seconds;
        (count * (1. - 4. * f64::EPSILON)).ceil().max(1.) as usize
    };
    let m_len = frames_for(0.4);
    let s_len = frames_for(3.);
    if rate < 8_000. || n < m_len {
        radar.push_back(point(n, None, record_rms, true));
        return (None, None, None, radar);
    }
    let mut k = [KWeighting::new(rate); 2];
    let (mut tail_m, mut tail_s, mut tail_rms) = (0., 0., 0.);
    let mut steps = VecDeque::<Energy>::with_capacity(4);
    let mut block = Energy::default();
    let mut powers = Vec::new();
    let mut step_index = 1_usize;
    let step_end = |j: usize| frames_for(j as f64 / 10.);
    let mut next = step_end(step_index);
    for (i, (&l, &r)) in left.iter().zip(right).enumerate() {
        let l = f64::from(l);
        let r = f64::from(r);
        let kl = k[0].process(l);
        let kr = k[1].process(r);
        let weighted = kl * kl + kr * kr;
        let stereo = 0.5 * (l * l + r * r);
        block.weighted += weighted;
        block.stereo += stereo;
        block.samples += 1;
        if i >= n - m_len {
            tail_m += weighted;
            tail_rms += stereo;
        }
        if n >= s_len && i >= n - s_len {
            tail_s += weighted;
        }
        if i + 1 == next {
            if steps.len() == 4 {
                steps.pop_front();
            }
            steps.push_back(std::mem::take(&mut block));
            if steps.len() == 4 {
                let len = steps.iter().map(|s| s.samples).sum::<usize>() as f64;
                let p = steps.iter().map(|s| s.weighted).sum::<f64>() / len;
                let rms =
                    10. * (steps.iter().map(|s| s.stereo).sum::<f64>() / len).log10() - ref_db;
                powers.push(p);
                if (n - next) as f64 / rate <= RADAR_SECONDS {
                    radar.push_back(point(next, Some(lufs(p) - ref_db), rms, radar.is_empty()));
                }
            }
            step_index += 1;
            next = step_end(step_index);
        }
    }
    let m = lufs(tail_m / m_len as f64) - ref_db;
    let s = (n >= s_len).then(|| lufs(tail_s / s_len as f64) - ref_db);
    if radar.back().is_none_or(|p| p.offset_s != 0.) {
        radar.push_back(point(
            n,
            Some(m),
            10. * (tail_rms / m_len as f64).log10() - ref_db,
            radar.is_empty(),
        ));
    }
    (Some(m), s, gated(&powers, ref_db), radar)
}

type Job = TaskHandle<Result<Analysis, &'static str>>;
#[derive(Default)]
pub struct Worker {
    pub latest: Option<Arc<Reading>>,
    pub history: VecDeque<RadarPoint>,
    pub status: String,
    setup: Option<Setup>,
    submitted: Option<u64>,
    generation: u64,
    job: Option<(u64, Job)>,
}
impl Worker {
    /// Release the previous session, reference, and radar. A cancelled job
    /// keeps its handle until completion so rapid changes cannot queue a backlog.
    pub fn clear(&mut self) {
        self.setup = None;
        self.history.clear();
        self.status.clear();
        self.invalidate();
    }

    fn invalidate(&mut self) {
        self.submitted = None;
        self.latest = None;
        self.generation = self.generation.wrapping_add(1);
        if let Some((_, job)) = &self.job {
            job.cancel();
        }
    }

    fn accept(&mut self, analysis: Analysis) {
        let stamp = analysis.radar.back().map(|p| p.observed_at);
        // Reprocessing the same held record after an invalid input or setup
        // change replaces its points. Trigger-relative windows can overlap
        // on the receipt-time axis; prefer the latest observation there.
        if let Some(first) = analysis.radar.front() {
            let when = |p: &RadarPoint| {
                p.observed_at
                    .checked_sub(std::time::Duration::from_secs_f64(-p.offset_s))
            };
            while self
                .history
                .back()
                .is_some_and(|p| p.record == first.record || when(p) >= when(first))
            {
                self.history.pop_back();
            }
        }
        self.history.extend(analysis.radar);
        if let Some(now) = stamp {
            self.history.retain(|p| {
                now.saturating_duration_since(p.observed_at).as_secs_f64() - p.offset_s
                    <= RADAR_SECONDS
            });
        }
        while self.history.len() > RADAR_POINTS {
            self.history.pop_front();
        }
        if let Some(first) = self.history.front_mut() {
            first.gap_before = true;
        }
        self.latest = Some(Arc::new(analysis.reading));
        self.status.clear();
    }

    /// Poll on the UI thread only while the meter is demanded. Input checks
    /// here inspect metadata; filtering, interpolation and FFTs run in the pool.
    pub fn poll(&mut self, pool: &TaskPool, frames: &Frames, full_scale_vpk: f64) -> bool {
        let inputs = frames[0].as_ref().zip(frames[1].as_ref());
        let pair = inputs
            .ok_or("Waiting for CH1 left and CH2 right")
            .and_then(|(l, r)| Pair::from_frames([l, r], full_scale_vpk));
        let pair = match pair {
            Ok(p) => p,
            Err(reason) => {
                let changed = self.submitted.is_some() || self.status != reason;
                if self.submitted.is_some() {
                    self.invalidate();
                }
                if changed {
                    self.status = reason.into();
                }
                return changed;
            }
        };
        let mut changed = false;
        if self.setup != Some(pair.setup) || self.submitted.is_some_and(|id| pair.record < id) {
            if self
                .setup
                .is_some_and(|s| s.reference != pair.setup.reference)
            {
                self.history.clear();
            }
            self.invalidate();
            self.setup = Some(pair.setup);
            changed = true;
        }
        if let Some((generation, result)) = self
            .job
            .as_mut()
            .and_then(|(g, j)| j.try_take().map(|result| (*g, result)))
        {
            self.job = None;
            if generation == self.generation {
                match result {
                    Ok(Ok(analysis)) => self.accept(analysis),
                    Ok(Err(reason)) => {
                        self.latest = None;
                        self.status = reason.into();
                    }
                    Err(error) => {
                        self.latest = None;
                        self.status = error.to_string();
                    }
                }
                changed = true;
            }
        }
        if self.job.is_none() && self.submitted != Some(pair.record) {
            let (l, r) = inputs.unwrap();
            let (l, r) = (Arc::clone(l), Arc::clone(r));
            match pool.submit_named(Class::Background, "DSO stereo audio", move || {
                measure(Pair::from_frames([&l, &r], full_scale_vpk)?)
            }) {
                Ok(job) => {
                    self.submitted = Some(pair.record);
                    self.job = Some((self.generation, job));
                    if self.latest.is_none() {
                        self.status = "Analyzing stereo record".into();
                        changed = true;
                    }
                }
                Err(e) => {
                    let message = e.to_string();
                    changed |= self.status != message;
                    self.status = message;
                }
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signal(n: usize, rate: f64, mut f: impl FnMut(usize) -> [f32; 2]) -> [Vec<f32>; 2] {
        assert!(rate > 0.);
        let (l, r) = (0..n)
            .map(|i| {
                let [l, r] = f(i);
                (l, r)
            })
            .unzip();
        [l, r]
    }
    fn sine(n: usize, rate: f64, hz: f64, peak: f64, right: f64) -> [Vec<f32>; 2] {
        signal(n, rate, |i| {
            let l = peak * (std::f64::consts::TAU * hz * i as f64 / rate).sin();
            [l as f32, (l * right) as f32]
        })
    }
    fn pair<'a>(x: &'a [Vec<f32>; 2], rate: f64, reference: f64, id: u64) -> Pair<'a> {
        Pair {
            samples: [&x[0], &x[1]],
            record: id,
            observed_at: Instant::now(),
            setup: Setup {
                n: x[0].len(),
                reference: reference.to_bits(),
                raw: true,
                dt: (1. / rate).to_bits(),
                origin: 0,
                scales: [1f64.to_bits(); 2],
                offsets: [0; 2],
                coupling: [Coupling::DC; 2],
            },
        }
    }
    fn near(value: f64, expected: f64, tol: f64) {
        assert!(
            (value - expected).abs() <= tol,
            "{value} vs {expected} ± {tol}"
        );
    }

    #[test]
    fn stereo_levels_polarity_fold_down_phase_and_band_energy_are_calibrated() {
        let fs = 48000.;
        let n = 32768;
        let mut x = sine(n, fs, 1000., 2., -1.);
        let a = measure(pair(&x, fs, 2., 1)).unwrap();
        near(a.reading.peak_dbfs[0], 0., 1e-5);
        near(a.reading.rms_dbfs[1], -3.0103, 0.003);
        near(a.reading.correlation.unwrap(), -1., 1e-12);
        assert_eq!(a.reading.mono_delta_db, Some(f64::NEG_INFINITY));
        assert!(a.reading.phase.iter().all(|s| s[0] == -s[1]));
        let strongest = a
            .reading
            .bands
            .iter()
            .max_by(|a, b| a.dbfs.unwrap().total_cmp(&b.dbfs.unwrap()))
            .unwrap();
        assert_eq!(strongest.hz, 1000.);
        near(strongest.dbfs.unwrap(), -3.0103, 0.002);
        assert!(a.reading.short_term_lufs.is_none());
        assert!(a.reading.momentary_lufs.is_some());
        x[1] = x[0].clone();
        let b = measure(pair(&x, fs, 4., 2)).unwrap();
        near(b.reading.peak_dbfs[0], -6.0206, 1e-5);
        near(b.reading.correlation.unwrap(), 1., 1e-12);
        near(b.reading.mono_delta_db.unwrap(), 0., 1e-10);
        near(
            b.reading.integrated_lufs.unwrap() - a.reading.integrated_lufs.unwrap(),
            -6.0206,
            0.001,
        );
    }

    #[test]
    fn ebu_3341_stereo_reference_and_both_integrated_gates() {
        // Tech 3341 test 1, stereo 1 kHz sine with -23 dBFS peak per channel.
        for rate in [44100., 48000., 96000.] {
            let n = (rate * 3.2) as usize;
            let x = sine(n, rate, 1000., 10f64.powf(-23. / 20.), 1.);
            let a = measure(pair(&x, rate, 1., 1)).unwrap();
            for v in [
                a.reading.momentary_lufs,
                a.reading.short_term_lufs,
                a.reading.integrated_lufs,
            ] {
                near(v.unwrap(), -23., 0.1);
            }
            assert!(a.radar.front().unwrap().gap_before);
            near(a.radar.back().unwrap().offset_s, 0., 1e-12);
        }
        let p = |db: f64| 10f64.powf((db - makepad_audio_dsp::loudness::LUFS_OFFSET) / 10.);
        near(
            gated(&[p(-80.), p(-23.), p(-23.), p(-40.)], 0.).unwrap(),
            -23.,
            1e-12,
        );
        assert!(gated(&[0., p(-71.)], 0.).is_none());
        near(
            gated(&[p(-23.), p(-29.)], 0.).unwrap(),
            -23. + 10. * ((1. + 10f64.powf(-0.6)) / 2.).log10(),
            1e-12,
        );
    }

    #[test]
    fn triggered_records_never_bridge_loudness_windows_or_radar_gaps() {
        let x = sine(12_000, 48000., 1000., 1., 1.);
        let mut w = Worker::default();
        for id in 0..16 {
            w.accept(measure(pair(&x, 48000., 1., id)).unwrap());
        }
        assert!(w
            .history
            .iter()
            .all(|p| p.gap_before && p.lufs.is_none() && p.rms_dbfs.is_finite()));
        let a = w.latest.as_ref().unwrap();
        assert!(
            a.momentary_lufs.is_none()
                && a.short_term_lufs.is_none()
                && a.integrated_lufs.is_none()
        );
        let silence = [vec![0.; 19200], vec![0.; 19200]];
        let a = measure(pair(&silence, 48000., 1., 20)).unwrap().reading;
        assert_eq!(a.momentary_lufs, Some(f64::NEG_INFINITY));
        assert_eq!(a.integrated_lufs, None);
        assert_eq!(a.correlation, None);
        assert_eq!(a.mono_delta_db, None);
        assert_eq!(a.peak_dbfs, [f64::NEG_INFINITY; 2]);
        assert_eq!(a.true_peak_dbtp, [Some(f64::NEG_INFINITY); 2]);
        let low = measure(pair(&x, 12000., 1., 21)).unwrap().reading;
        assert!(low.bands.last().unwrap().dbfs.is_none());
        assert_eq!(low.true_peak_dbtp, [None; 2]);
    }

    #[test]
    fn bs1770_interpolated_true_peak_passes_ebu_3341_tones_15_to_19() {
        for (period, phase, amp, expected) in [
            (4., 0., 0.5, -6.),
            (4., 45., 0.5, -6.),
            (6., 60., 0.5, -6.),
            (8., 67.5, 0.5, -6.),
            (4., 45., 1.41, 3.),
        ] {
            let x: Vec<_> = (0..4096)
                .map(|i| {
                    let fade = (i.min(4095 - i) as f64 / 480.).min(1.);
                    (fade
                        * amp
                        * (std::f64::consts::TAU * (i as f64 / period + phase / 360.)).sin())
                        as f32
                })
                .collect();
            let level = db(true_peak(&x, 48000.).unwrap());
            assert!(
                (expected - 0.4..=expected + 0.2).contains(&level),
                "{period} {phase}: {level}"
            );
            if amp > 1. {
                assert!(db(x.iter().map(|x| f64::from(x.abs())).fold(0., f64::max)) < 0.1);
            }
        }
        assert!(true_peak(&[0.5; 11], 48000.).is_none());
    }
    #[test]
    fn ebu_3341_absolute_and_relative_gates_on_a_continuous_programme() {
        // Tech 3341 test 4. The un-gated last 400 ms remain quiet.
        let rate = 48_000usize;
        let mut left = Vec::with_capacity(rate * 100);
        for (seconds, dbfs) in [(10, -72.), (10, -36.), (60, -23.), (10, -36.), (10, -72.)] {
            let amp = 10f64.powf(dbfs / 20.);
            left.extend(
                (0..seconds * rate)
                    .map(|i| (amp * (std::f64::consts::TAU * (i % 48) as f64 / 48.).sin()) as f32),
            );
        }
        let x = [left.clone(), left];
        let p = pair(&x, rate as f64, 1., 1);
        let (m, s, i, history) = loudness(&p, rate as f64, 0., 0.);
        near(m.unwrap(), -72., 0.1);
        near(s.unwrap(), -72., 0.1);
        near(i.unwrap(), -23., 0.1);
        assert!(history.front().unwrap().gap_before && history.front().unwrap().offset_s >= -60.);
    }

    #[test]
    fn incomplete_windows_and_real_record_metadata_are_enforced() {
        for (rate, samples) in [(48_000., 19_199), (48_000.5, 19_200)] {
            let x = sine(samples, rate, 1000., 1., 1.);
            let (m, s, i, _) = loudness(&pair(&x, rate, 1., 1), rate, 0., 0.);
            assert_eq!((m, s, i), (None, None, None));
        }
        let mut l = crate::plot::test_waveform(32);
        let mut r = crate::plot::test_waveform(32);
        l.channel = Channel::Ch1;
        r.channel = Channel::Ch2;
        assert!(Pair::from_frames([&l, &r], 1.).is_err());
        l.timed_samples = Some(true);
        r.timed_samples = Some(true);
        assert!(Pair::from_frames([&l, &r], 1.).is_ok());
        r.x_origin += r.x_increment;
        assert!(Pair::from_frames([&l, &r], 1.).is_err());
        r.x_origin = l.x_origin;
        r.sequence += 1;
        assert!(Pair::from_frames([&l, &r], 1.).is_err());
        r.sequence = l.sequence;
        r.clipped = true;
        assert!(Pair::from_frames([&l, &r], 1.).is_err());
        r.clipped = false;
        r.coupling = Coupling::Ground;
        assert!(Pair::from_frames([&l, &r], 1.).is_err());
        r.coupling = Coupling::AC;
        assert!(Pair::from_frames([&l, &r], 0.).is_err());
        l.phase_raw = Some(Arc::new(crate::capture::PhaseSamples {
            samples: vec![0.; 10],
            x_origin: -0.15,
            x_increment: 0.01,
        }));
        r.phase_raw = l.phase_raw.clone();
        let p = Pair::from_frames([&l, &r], 1.).unwrap();
        assert!(p.setup.raw);
        assert_eq!(p.setup.n, 10);
        assert_eq!(f64::from_bits(p.setup.dt), 0.01);
    }

    #[test]
    fn worker_handles_held_records_clipping_and_reference_changes() {
        use std::time::Duration;
        let cx = makepad_widgets::Cx::new(Box::new(|_, _| {}));
        let pool = cx.task_pool();
        let mut worker = Worker::default();
        let frames = |id, sequence, clipped| -> Frames {
            std::array::from_fn(|ch| {
                let channel = *[Channel::Ch1, Channel::Ch2].get(ch)?;
                let mut frame = crate::plot::test_waveform(id);
                frame.channel = channel;
                frame.sequence = sequence;
                frame.timed_samples = Some(true);
                frame.clipped = clipped && ch == 1;
                Some(Arc::new(frame))
            })
        };
        let wait = |worker: &mut Worker, frames: &Frames, reference| {
            let deadline = Instant::now() + Duration::from_secs(4);
            while worker.latest.is_none() {
                worker.poll(&pool, frames, reference);
                assert!(Instant::now() < deadline, "{}", worker.status);
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        let initial = frames(17, 10, false);
        wait(&mut worker, &initial, 2.);
        assert_eq!(worker.latest.as_ref().unwrap().peak_dbfs, [0.; 2]);
        assert_eq!(worker.history.len(), 1);
        assert!(!worker.poll(&pool, &frames(17, 11, false), 2.));

        // Invalidate an in-flight transfer before the UI consumes its result.
        worker.poll(&pool, &frames(18, 12, false), 2.);
        assert!(worker.poll(&pool, &frames(18, 13, true), 2.));
        assert!(worker.latest.is_none() && worker.status.contains("clipped"));
        let after = frames(19, 14, false);
        wait(&mut worker, &after, 2.);
        let ids: Vec<_> = worker.history.iter().map(|p| p.record).collect();
        assert_eq!(ids, [17, 19]);
        assert!(worker.history.iter().all(|p| p.gap_before));

        assert!(worker.poll(&pool, &after, 4.));
        assert!(worker.latest.is_none() && worker.history.is_empty());
        wait(&mut worker, &after, 4.);
        let reading = worker.latest.as_ref().unwrap();
        assert_eq!(reading.record, 19);
        assert_eq!(reading.source, "Timed display");
        near(reading.peak_dbfs[0], -6.0206, 0.0001);
        assert_eq!(worker.history.len(), 1);
        worker.clear();
        assert!(worker.latest.is_none() && worker.history.is_empty());
    }

    #[test]
    fn rta_reports_both_ends_and_excludes_out_of_band_power() {
        let fs = 48_000.;
        let n = 32_768;
        for (hz, expected) in [(21., 20.), (19_500., 20_000.)] {
            let x = sine(n, fs, hz, 0.5, -1.);
            let (bands, _) = rta([&x[0], &x[1]], fs, 0.5, 0.);
            let peak = bands
                .iter()
                .max_by(|a, b| a.dbfs.unwrap().total_cmp(&b.dbfs.unwrap()))
                .unwrap();
            assert_eq!(peak.hz, expected);
            near(
                peak.dbfs.unwrap(),
                -9.0309,
                if hz < 22. { 2.0 } else { 0.01 },
            );
        }
        let x = sine(n, fs, 22_100., 1., 1.);
        let (bands, _) = rta([&x[0], &x[1]], fs, 1., 0.);
        assert!(bands.iter().all(|b| b.dbfs.unwrap() < -100.));
        let x = sine(100, fs, 1000., 1., 1.);
        assert!(rta([&x[0], &x[1]], fs, 1., 0.).0[0].dbfs.is_none());
    }
}
