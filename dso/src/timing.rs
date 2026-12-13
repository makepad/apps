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
                measure(&self.samples, self.x_increment, self.volts_per_div, "timed_display")
            } else if let Some(raw) = &self.phase_raw {
                measure(&raw.samples, raw.x_increment, self.volts_per_div, "timed_raw")
            } else {
                Err("Timed samples unavailable")
            }
        })
    }
}

pub(crate) const MAX_POINTS: usize = 32_768;

pub(crate) fn measure(record: &[f32], dt: f64, volts_per_div: f64, source: &'static str) -> Measurement {
    const INCOMPLETE: &str = "Need two complete cycles";
    const UNSTABLE: &str = "No stable repeating edges";
    if !dt.is_finite() || dt <= 0.0 || !volts_per_div.is_finite() || volts_per_div <= 0.0 {
        return Err("Timing calibration unavailable");
    }
    if record.len() < 18 { return Err(INCOMPLETE); }
    let len = record.len().min(MAX_POINTS);
    let start = (record.len() - len) / 2;
    let samples = &record[start..start + len];
    let mut min = f32::INFINITY;
    let mut max = f32::NEG_INFINITY;
    for &v in samples {
        if !v.is_finite() { return Err("Invalid sample"); }
        min = min.min(v);
        max = max.max(v);
    }
    // Use robust levels rather than the single most extreme sample. At least
    // 0.08 vertical division of signal and 2% of samples at either level are
    // required to distinguish a repeated excursion from quantization or spikes.
    let range = f64::from(max) - f64::from(min);
    if range < 0.08 * volts_per_div { return Err("Signal too small"); }
    let mut levels = [0u32; 256];
    let index_scale = 255.0 / range;
    for &v in samples {
        levels[((f64::from(v) - f64::from(min)) * index_scale).round() as usize] += 1;
    }
    let quantile = |rank: u32| {
        let mut total = 0;
        let index = levels.iter().position(|&count| { total += count; total > rank }).unwrap_or(255);
        f64::from(min) + index as f64 / index_scale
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
    let (mut rise, mut fall) = (None::<f64>, None::<f64>);
    let mut cycles = 0u32;
    let (mut period_sum, mut high_sum) = (0.0, 0.0);
    let (mut shortest, mut longest) = (f64::INFINITY, 0.0_f64);
    let (mut duty_min, mut duty_max) = (f64::INFINITY, 0.0_f64);
    let mut prev = f64::from(samples[0]);
    for (i, &sample) in samples.iter().enumerate() {
        let v = f64::from(sample);
        if side < 0 && prev < mid && v >= mid || side > 0 && prev > mid && v <= mid {
            midpoint = Some(i as f64 - 1.0 + (mid - prev) / (v - prev));
        }
        let reached = if v <= low { -1 } else if v >= high { 1 } else { 0 };
        if reached != 0 && side != reached {
            if let Some(edge) = midpoint.take() {
                if reached < 0 {
                    fall = Some(edge);
                } else {
                    if let (Some(first), Some(down)) = (rise, fall.take()) {
                        let period = edge - first;
                        let high_time = down - first;
                        if period < 8.0 || high_time < 2.5 || edge - down < 2.5 { return Err(UNSTABLE); }
                        let duty = high_time / period;
                        shortest = shortest.min(period);
                        longest = longest.max(period);
                        duty_min = duty_min.min(duty);
                        duty_max = duty_max.max(duty);
                        cycles += 1;
                        period_sum += period;
                        high_sum += high_time;
                    }
                    rise = Some(edge);
                }
            }
            side = reached;
        }
        prev = v;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_only_complete_pulses_and_interpolates_midpoints() {
        // Positive level is 12 of 40 samples; partial high phases at both edges.
        let pulse: Vec<_> = (0..171).map(|i| if (i + 5) % 40 < 12 { 3.8 } else { -0.7 }).collect();
        let r = measure(&pulse, 2e-6, 1.0, "timed_raw").unwrap();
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
        let r = measure(&ring, 2e-6, 1., "timed_display").unwrap();
        assert!((r.positive_duty_percent - 30.).abs() < 1e-8);
        let r = measure(&sine, 1e-6, 1., "timed_display").unwrap();
        assert!((r.period_seconds - 27.47e-6).abs() < 0.004e-6);
        assert!((r.positive_duty_percent - 50.).abs() < 0.2);
    }

    #[test]
    fn rejects_invalid_flat_noisy_incomplete_and_underresolved_records() {
        assert!(measure(&[1.2; 512], 2e-6, 0.2, "timed_raw").is_err());
        let mut seed = 431u32;
        let noise: Vec<_> = (0..1024).map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223); seed as f32 / u32::MAX as f32
        }).collect();
        assert!(measure(&noise, 5e-6, 0.5, "timed_raw").is_err());
        let pulse = |n, p| (0..n).map(|i| if i % p < p / 2 { 1. } else { -1. }).collect::<Vec<_>>();
        assert!(measure(&pulse(85, 40), 1e-6, 1., "timed_raw").is_err());
        assert!(measure(&pulse(1000, 4), 1e-6, 1., "timed_raw").is_err());
        assert!(measure(&pulse(1000, 40), 0., 1., "timed_raw").is_err());
        let mut corrupt = pulse(1000, 40);
        corrupt[120] = f32::NAN;
        assert!(measure(&corrupt, 1e-6, 1., "timed_raw").is_err());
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
