use crate::capture::{Coupling, Frame};
use std::collections::VecDeque;
use crate::host::Instant;
use std::time::Duration;

pub const WINDOW_SECS: u64 = 120;
const BIN_MS: u64 = 500;
const CAPACITY: usize = (WINDOW_SECS * 1000 / BIN_MS + 1) as usize;
const WINDOW: Duration = Duration::from_secs(WINDOW_SECS);

struct Bin {
    slot: u64,
    at: Instant,
    min: f64,
    max: f64,
    last: f64,
    starts_segment: bool,
}

#[derive(Default)]
pub struct MeterHistory {
    origin: Option<Instant>,
    bins: VecDeque<Bin>,
    last_capture: Option<u64>,
    last_scale: Option<(Coupling, f64, f64)>,
    interrupted: bool,
    pub unit: crate::math_channel::MathUnit,
}

impl MeterHistory {
    pub fn observe(&mut self, frame: Option<&Frame>) {
        let Some(f) = frame else {
            self.interrupted = true;
            return;
        };
        self.unit = f.unit;
        let scale = (f.coupling, f.volts_per_div, f.offset_volts);
        if self.last_scale.replace(scale) != Some(scale) { self.interrupted = true; }
        let valid = matches!(f.coupling, Coupling::DC | Coupling::DC50) && !f.clipped && f.dc_volts.is_finite();
        if !valid || !f.running { self.interrupted = true; }
        // SCPI can transfer the same hardware record many times while stopped
        // or waiting for a trigger. Only a new acquisition has a new voltage.
        let previous = self.last_capture.replace(f.hardware_frames);
        if previous.is_some_and(|id| id > f.hardware_frames) { self.interrupted = true; }
        if valid && previous != Some(f.hardware_frames) { self.push(f.received_at, f.dc_volts); }
        if !f.running { self.interrupted = true; }
    }

    fn push(&mut self, at: Instant, value: f64) {
        let origin = *self.origin.get_or_insert(at);
        let slot = (at.saturating_duration_since(origin).as_millis() / u128::from(BIN_MS)) as u64;
        if let Some(last) = self.bins.back_mut() {
            if at < last.at { return; }
            if last.slot == slot && !self.interrupted {
                last.at = at;
                last.min = last.min.min(value);
                last.max = last.max.max(value);
                last.last = value;
                return;
            }
            if at.duration_since(last.at) > Duration::from_secs(3) { self.interrupted = true; }
            if last.slot == slot { self.bins.pop_back(); }
        }
        let starts_segment = self.bins.is_empty() || self.interrupted;
        self.interrupted = false;
        self.bins.push_back(Bin { slot, at, min: value, max: value, last: value, starts_segment });
        while self.bins.len() > CAPACITY || self.bins.front().is_some_and(|b| at.duration_since(b.at) > WINDOW) {
            self.bins.pop_front();
        }
    }

    pub fn elapsed_seconds(&self, at: Instant) -> f64 {
        self.origin.map_or(0.0, |origin| at.saturating_duration_since(origin).as_secs_f64())
    }

    pub fn bins(&self, now: Instant) -> impl Iterator<Item = (f64, f64, f64, f64, bool)> + '_ {
        self.bins.iter().filter_map(move |b| {
            let age = now.checked_duration_since(b.at)?;
            (age <= WINDOW).then(|| (self.elapsed_seconds(b.at),
                b.min, b.max, b.last, b.starts_segment))
        })
    }

    pub fn range(&self, now: Instant) -> Option<(f64, f64)> {
        self.bins(now).map(|(_, min, max, _, _)| (min, max))
            .reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))
    }

    pub fn scrolling(&self, now: Instant) -> bool {
        // Include the refresh that removes the final point at the left edge.
        self.bins.back().is_some_and(|b| now.saturating_duration_since(b.at) <= WINDOW + Duration::from_secs(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polling_a_stopped_record_and_invalid_dc_never_fill_the_gap() {
        let start = Instant::now();
        let mut f = Frame {
            timing_cache: Default::default(), unit: Default::default(), synthetic_warmup: false, phase_raw: None, timed_samples: None,
            sequence: 1, channel: crate::Channel::Ch1, channel_enabled: [true; 4],
            samples: vec![], dc_volts: 1., mean_volts: 1., rms_volts: 1., min_volts: 1., max_volts: 1.,
            clipped: false, x_increment: 0.001, adc_sample_rate_hz: 1000., x_origin: 0.,
            volts_per_div: 2., offset_volts: 0., seconds_per_div: 0.01, delay_seconds: 0.,
            coupling: Coupling::DC, trigger_status: crate::TriggerStatus::Auto, trigger: None, running: true,
            trigger_level: 0., source_elapsed_ns: None, trigger_clock: None, received_at: start, transfer_fps: 0., hardware_frames: 10, hardware_fps: 0.,
        };
        let mut h = MeterHistory::default();
        h.observe(Some(&f));
        f.sequence += 1;
        f.running = false;
        f.received_at += Duration::from_secs(1);
        f.dc_volts = 10.;
        h.observe(Some(&f));
        assert_eq!(h.range(f.received_at), Some((1., 1.)));
        f.running = true;
        f.hardware_frames += 1;
        f.clipped = true;
        h.observe(Some(&f));
        f.hardware_frames += 1;
        f.coupling = Coupling::AC;
        f.clipped = false;
        h.observe(Some(&f));
        f.hardware_frames += 1;
        f.coupling = Coupling::DC;
        f.dc_volts = 3.;
        h.observe(Some(&f));
        assert_eq!(h.range(f.received_at), Some((1., 3.)));
        assert!(h.bins(f.received_at).all(|bin| bin.4));
    }

    #[test]
    fn extrema_gaps_and_expiry_use_acquisition_time() {
        let mut h = MeterHistory::default();
        let start = Instant::now();
        let at = |millis| start + Duration::from_millis(millis);
        for (ms, v) in [(0, 2.), (120, 0.), (440, 4.), (550, 1.), (6000, 3.)] {
            h.push(at(ms), v);
        }
        let bins: Vec<_> = h.bins(at(6000)).collect();
        assert_eq!(bins.len(), 3);
        assert_eq!(bins.iter().map(|b| b.0).collect::<Vec<_>>(), [0.44, 0.55, 6.0]);
        assert_eq!((bins[0].1, bins[0].2, bins[0].3), (0., 4., 4.));
        assert!(bins[0].4 && !bins[1].4 && bins[2].4);
        assert_eq!(h.range(at(121000)), Some((3., 3.)));
        assert_eq!(h.bins(at(121000)).next().unwrap().0, 6.0);
        assert!(h.range(at(127000)).is_none());
        for i in 1..1000 { h.push(at(6000 + i * BIN_MS), i as f64); }
        assert_eq!(h.bins.len(), CAPACITY);
    }
}
