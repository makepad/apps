//! Timing of the current calibrated acquisition. Native OOS scalar measurements
//! can lag the waveform or hold a previous RAW result between peak-envelope records.
use crate::capture::Frame;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Reading {
    pub frequency_hz: f64,
    pub period_seconds: f64,
    pub positive_duty_percent: f64,
    pub cycles: u32,
    pub aperture_seconds: f64,
    pub source: &'static str,
}

pub(crate) type Measurement = Result<Reading, &'static str>;

impl Frame {
    pub(crate) fn timing(&self) -> Measurement {
        *self.timing_cache.get_or_init(|| {
            if self.clipped { return Err("Input clipped"); }
            if self.timed_samples == Some(true) {
                average(&self.samples, self.x_increment, self.volts_per_div, "timed_display")
            } else if let Some(raw) = &self.phase_raw {
                average(&raw.samples, raw.x_increment, self.volts_per_div, "timed_raw")
            } else {
                Err("Timed samples unavailable")
            }
        })
    }
}

pub(crate) const MAX_POINTS: usize = 32_768;
const UNSTABLE: &str = "No stable repeating edges";

/// Coordinates of the samples and interpolated crossings behind the current rows.
/// All times use the acquisition clock, including the trigger offset.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct MeasurementAnchors {
    pub gate_time: (f64, f64),
    pub min_pt: Option<(f64, f64)>,
    pub max_pt: Option<(f64, f64)>,
    pub mean_v: Option<f64>,
    pub rms_v: Option<f64>,
    pub mid_v: Option<f64>,
    pub period_span: Option<(f64, f64)>,
    pub duty_high_span: Option<(f64, f64)>,
    pub first_edge_t: Option<f64>,
}

/// Measure the first complete cycle of the selected slice, preserving partial
/// results (such as the first edge) when the gate ends before the next rise.
pub(crate) fn measure(samples: &[f32], first: usize, origin: f64, dt: f64, volts_per_div: f64, source: &'static str)
    -> Result<(MeasurementAnchors, Measurement), &'static str>
{
    if samples.is_empty() { return Err("No samples inside gate"); }
    let time = |i: f64| origin + (first as f64 + i) * dt;
    let (mut sum, mut squares) = (0., 0.);
    let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut min_i, mut max_i) = (0, 0);
    for (i, &v) in samples.iter().enumerate() {
        let v = f64::from(v);
        if !v.is_finite() {
            return Err("Invalid sample");
        }
        sum += v;
        squares += v * v;
        if v < min { (min, min_i) = (v, i); }
        if v > max { (max, max_i) = (v, i); }
    }
    let count = samples.len() as f64;
    let mut anchors = MeasurementAnchors {
        gate_time: (time(0.), time(count - 1.)),
        min_pt: Some((time(min_i as f64), min)),
        max_pt: Some((time(max_i as f64), max)),
        mean_v: Some(sum / count),
        rms_v: Some((squares / count).sqrt()),
        ..Default::default()
    };
    let timing = crossings(samples, min, max, volts_per_div).and_then(|mut c| {
        anchors.mid_v = Some(c.mid_v);
        anchors.first_edge_t = c.first_edge.map(time);
        let cycle = c.cycles.next().ok_or("Need one complete cycle")??;
        let (rise, fall, end) = (time(cycle.rise), time(cycle.fall), time(cycle.end));
        let period = end - rise;
        if !(rise < fall && fall < end && period.is_finite() && period.recip().is_finite()) {
            return Err("Timing calibration unavailable");
        }
        anchors.period_span = Some((rise, end));
        anchors.duty_high_span = Some((rise, fall));
        Ok(Reading { frequency_hz: period.recip(), period_seconds: period, positive_duty_percent: 100. * ((fall - rise) / period),
            cycles: 1, aperture_seconds: anchors.gate_time.1 - anchors.gate_time.0, source })
    });
    Ok((anchors, timing))
}

/// Full-record consumers require stable, repeated cycles and average their durations.
pub(crate) fn average(record: &[f32], dt: f64, volts_per_div: f64, source: &'static str) -> Measurement {
    const INCOMPLETE: &str = "Need two complete cycles";
    if !dt.is_finite() || dt <= 0.0 { return Err("Timing calibration unavailable"); }
    if record.len() < 18 { return Err(INCOMPLETE); }
    let len = record.len().min(MAX_POINTS);
    let start = (record.len() - len) / 2;
    let samples = &record[start..start + len];
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    for &v in samples {
        let v = f64::from(v);
        if !v.is_finite() { return Err("Invalid sample"); }
        min = min.min(v);
        max = max.max(v);
    }
    let mut cycles = 0u32;
    let (mut period_sum, mut high_sum) = (0.0, 0.0);
    let (mut shortest, mut longest) = (f64::INFINITY, 0.0_f64);
    let (mut duty_min, mut duty_max) = (f64::INFINITY, 0.0_f64);
    for cycle in crossings(samples, min, max, volts_per_div)?.cycles {
        let Cycle { rise, fall, end } = cycle?;
        let period = end - rise;
        let high_time = fall - rise;
        let duty = high_time / period;
        shortest = shortest.min(period);
        longest = longest.max(period);
        duty_min = duty_min.min(duty);
        duty_max = duty_max.max(duty);
        cycles += 1;
        period_sum += period;
        high_sum += high_time;
    }
    if cycles < 2 { return Err(INCOMPLETE); }
    let period_samples = period_sum / f64::from(cycles);
    if longest - shortest > (0.08 * period_samples).max(1.5)
        || duty_max - duty_min > (1.5 / period_samples).max(0.06) {
        return Err(UNSTABLE);
    }
    let period_seconds = period_samples * dt;
    let frequency_hz = 1.0 / period_seconds;
    let aperture_seconds = (len - 1) as f64 * dt;
    if !frequency_hz.is_finite() || !aperture_seconds.is_finite() { return Err("Timing calibration unavailable"); }
    Ok(Reading { frequency_hz, period_seconds, positive_duty_percent: 100.0 * high_sum / period_sum,
        cycles, aperture_seconds, source })
}

/// Consecutive confirmed midpoint crossings in fractional sample indices.
struct Cycle {
    pub rise: f64,
    pub fall: f64,
    pub end: f64,
}

struct Crossings<I> {
    pub mid_v: f64,
    pub first_edge: Option<f64>,
    pub cycles: I,
}

/// A gate consumes the first complete cycle. Full-record timing averages the train.
fn crossings(samples: &[f32], min: f64, max: f64, volts_per_div: f64)
    -> Result<Crossings<impl Iterator<Item = Result<Cycle, &'static str>> + '_>, &'static str>
{
    if !volts_per_div.is_finite() || volts_per_div <= 0.0 { return Err("Timing calibration unavailable"); }
    let len = samples.len();
    // Use robust levels rather than the single most extreme sample. At least
    // 0.08 vertical division of signal and 2% of samples at either level are
    // required to distinguish a repeated excursion from quantization or spikes.
    let range = max - min;
    if range <= 0. || range < 0.08 * volts_per_div { return Err("Signal too small"); }
    let mut levels = [0u32; 256];
    let index_scale = 255.0 / range;
    for &v in samples {
        levels[((f64::from(v) - min) * index_scale).round() as usize] += 1;
    }
    let quantile = |rank: u32| {
        let mut total = 0;
        let index = levels.iter().position(|&count| { total += count; total > rank }).unwrap_or(255);
        min + index as f64 / index_scale
    };
    let base = quantile((len / 50) as u32);
    let top = quantile((len - 1 - len / 50) as u32);
    let amplitude = top - base;
    if amplitude < 0.08 * volts_per_div { return Err("Signal too small"); }
    let (low, mid, high) = (base + 0.30 * amplitude, base + 0.50 * amplitude, base + 0.70 * amplitude);

    // A midpoint crossing becomes an edge only after reaching the opposite
    // hysteresis threshold. Combine successive rising–falling–rising triplets;
    // the partial pulses at the start and end contribute to neither mean.
    let mut side = 0;
    let mut midpoint = None;
    let mut prev = f64::from(samples[0]);
    let mut edges = samples.iter().enumerate().filter_map(move |(i, &sample)| {
        let v = f64::from(sample);
        if side < 0 && prev < mid && v >= mid || side > 0 && prev > mid && v <= mid {
            midpoint = Some(i as f64 - 1.0 + (mid - prev) / (v - prev));
        }
        let reached = if v <= low { -1 } else if v >= high { 1 } else { 0 };
        prev = v;
        if reached == 0 || side == reached { return None; }
        side = reached;
        midpoint.take().map(|edge| (edge, reached > 0))
    }).peekable();
    let first_edge = edges.peek().map(|&(edge, _)| edge);
    let (mut rise, mut fall) = (None, None);
    let cycles = edges.filter_map(move |(end, rising)| {
        if !rising {
            fall = Some(end);
            return None;
        }
        let (rise, fall) = rise.replace(end).zip(fall.take())?;
        Some(if end - rise < 8.0 || fall - rise < 2.5 || end - fall < 2.5 {
            Err(UNSTABLE)
        } else {
            Ok(Cycle { rise, fall, end })
        })
    });
    Ok(Crossings { mid_v: mid, first_edge, cycles })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpolates_the_first_confirmed_edge_and_retains_each_cycle() {
        let samples: Vec<_> = (0..90).map(|i| match i {
            0..=2 | 6 | 7 | 20..=25 | 40..=45 | 61..=66 | 81..=86 => 3.,
            5 => 0.,
            _ => -1.,
        }).collect();
        let mut edges = crossings(&samples, -1., 3., 1.).unwrap();
        assert_eq!(edges.mid_v, 1.);
        assert_eq!(edges.first_edge, Some(2.5));
        // The narrow leading pulse cannot be resolved as a cycle.
        assert!(edges.cycles.next().unwrap().is_err());
        let cycle = edges.cycles.next().unwrap().unwrap();
        assert_eq!((cycle.rise, cycle.fall, cycle.end), (19.5, 25.5, 39.5));
        let cycle = edges.cycles.next().unwrap().unwrap();
        assert_eq!((cycle.rise, cycle.fall, cycle.end), (39.5, 45.5, 60.5));
        let mut partial = crossings(&samples[4..8], -1., 3., 1.).unwrap();
        assert!((partial.first_edge.unwrap() - (1. + 1. / 3.)).abs() < 1e-15);
        assert!(partial.cycles.next().is_none());
    }

    #[test]
    fn counts_only_complete_pulses_and_interpolates_midpoints() {
        // Positive level is 12 of 40 samples; partial high phases at both edges.
        let pulse: Vec<_> = (0..171).map(|i| if (i + 5) % 40 < 12 { 3.8 } else { -0.7 }).collect();
        let r = average(&pulse, 2e-6, 1.0, "timed_raw").unwrap();
        assert!((r.frequency_hz - 12500.0).abs() < 1e-8);
        assert!((r.period_seconds - 80e-6).abs() < 1e-16);
        assert!((r.positive_duty_percent - 30.).abs() < 1e-8);
        assert!((r.aperture_seconds - 340e-6).abs() < 1e-16);
        assert_eq!((r.source, r.cycles), ("timed_raw", 3));
        // A non-integer number of samples per sine period exercises sub-sample timing.
        let sine: Vec<_> = (0..413).map(|i| (std::f64::consts::TAU * i as f64 / 27.47 + 0.32).sin() as f32).collect();
        // A rebound that crosses 50% but stays above the 30% re-arm
        // threshold must not produce a second rising edge.
        let ring: Vec<_> = (0..250).map(|i| match i % 40 { 0 | 2..=11 => 3., 1 => 0.6, _ => -1. }).collect();
        let r = average(&ring, 2e-6, 1., "timed_display").unwrap();
        assert!((r.positive_duty_percent - 30.).abs() < 1e-8);
        let r = average(&sine, 1e-6, 1., "timed_display").unwrap();
        assert!((r.period_seconds - 27.47e-6).abs() < 0.004e-6);
        assert!((r.positive_duty_percent - 50.).abs() < 0.2);
    }

    #[test]
    fn rejects_invalid_flat_noisy_incomplete_and_underresolved_records() {
        assert!(average(&[1.2; 512], 2e-6, 0.2, "timed_raw").is_err());
        let mut seed = 431u32;
        let noise: Vec<_> = (0..1024).map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223); seed as f32 / u32::MAX as f32
        }).collect();
        assert!(average(&noise, 5e-6, 0.5, "timed_raw").is_err());
        let pulse = |n, p| (0..n).map(|i| if i % p < p / 2 { 1. } else { -1. }).collect::<Vec<_>>();
        assert!(average(&pulse(85, 40), 1e-6, 1., "timed_raw").is_err());
        assert!(average(&pulse(1000, 4), 1e-6, 1., "timed_raw").is_err());
        assert!(average(&pulse(1000, 40), 0., 1., "timed_raw").is_err());
        let mut corrupt = pulse(1000, 40);
        corrupt[120] = f32::NAN;
        assert!(average(&corrupt, 1e-6, 1., "timed_raw").is_err());
    }

    #[test]
    fn ignores_envelopes_and_uncertified_legacy_data_and_suppresses_clipping() {
        let mut f = crate::plot::test_waveform(13);
        f.samples = (0..210).map(|i| if i % 40 < 14 {1.} else {-1.}).collect();
        assert!(f.timing().is_err());
        f.timing_cache.take();
        f.timed_samples = Some(false);
        assert!(f.timing().is_err());
        f.timing_cache.take();
        f.phase_raw = Some(std::sync::Arc::new(crate::capture::PhaseSamples {
            samples: f.samples.clone(), x_origin: -0.02, x_increment: 3e-6,
        }));
        assert_eq!(f.timing().unwrap().source, "timed_raw");
        f.timing_cache.take();
        f.clipped = true;
        assert!(f.timing().is_err());
    }
}
