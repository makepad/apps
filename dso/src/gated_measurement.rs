//! Local measurements over a contiguous calibrated aperture. One observation per
//! hardware acquisition, even if a stopped scope transfers it many times.
use crate::math_channel::MathUnit;
use crate::capture::{Coupling, Frame};
use crate::input_options::InputOptions;
use crate::host::Instant;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Metric {
    #[default]
    Mean,
    Rms,
    PeakToPeak,
    Frequency,
    Period,
    Duty,
    Minimum,
    Maximum,
}

impl Metric {
    pub const ALL: [Self; 8] = [
        Self::Mean,
        Self::Rms,
        Self::PeakToPeak,
        Self::Frequency,
        Self::Period,
        Self::Duty,
        Self::Minimum,
        Self::Maximum,
    ];
    pub const TABLE_ORDER: [Self; 8] = [
        Self::Mean,
        Self::Rms,
        Self::Minimum,
        Self::Maximum,
        Self::PeakToPeak,
        Self::Frequency,
        Self::Period,
        Self::Duty,
    ];

    pub fn token(self) -> &'static str {
        match self {
            Self::Minimum => "min_volts",
            Self::Maximum => "max_volts",
            Self::Mean => "mean_volts",
            Self::Rms => "rms_volts",
            Self::PeakToPeak => "peak_to_peak_volts",
            Self::Frequency => "frequency_hz",
            Self::Period => "period_seconds",
            Self::Duty => "positive_duty_percent",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Minimum => "Min voltage",
            Self::Maximum => "Max voltage",
            Self::Mean => "Mean voltage",
            Self::Rms => "RMS voltage",
            Self::PeakToPeak => "Peak to peak",
            Self::Frequency => "Frequency",
            Self::Period => "Period",
            Self::Duty => "Positive duty",
        }
    }
    pub fn unit(self, input: MathUnit) -> &'static str {
        match self {
            Self::Frequency => "Hz",
            Self::Period => "s",
            Self::Duty => "%",
            _ => input.symbol(),
        }
    }
}
type Reading = Result<f64, &'static str>;
const N: usize = Metric::ALL.len();

pub(crate) use crate::timing::MeasurementAnchors;

fn measure_all(samples: &[f32], first: usize, axes: &Axes) -> ([Reading; N], Option<MeasurementAnchors>) {
    let (anchors, timing) = match crate::timing::measure(samples, first, axes.origin, axes.dt, axes.volts_div, axes.source) {
        Ok(result) => result,
        Err(reason) => return ([Err(reason); N], None),
    };
    let min = anchors.min_pt.map(|(_, v)| v).ok_or("Invalid sample");
    let max = anchors.max_pt.map(|(_, v)| v).ok_or("Invalid sample");
    let rows = Metric::ALL.map(|metric| match metric {
        Metric::Mean => anchors.mean_v.ok_or("Invalid sample"),
        Metric::Rms => anchors.rms_v.ok_or("Invalid sample"),
        Metric::PeakToPeak => max.and_then(|hi| min.map(|lo| hi - lo)),
        Metric::Minimum => min,
        Metric::Maximum => max,
        Metric::Frequency => timing.map(|t| t.frequency_hz),
        Metric::Period => timing.map(|t| t.period_seconds),
        Metric::Duty => timing.map(|t| t.positive_duty_percent),
    });
    (rows, Some(anchors))
}

#[derive(Clone, Copy, PartialEq)]
struct Axes {
    origin: f64,
    dt: f64,
    len: usize,
    source: &'static str,
    volts_div: f64,
    offset: f64,
    coupling: Coupling,
    options: InputOptions,
    session: Option<Instant>,
}

impl Axes {
    fn from_frame(frame: &Frame, options: InputOptions, session: Option<Instant>) -> Option<(&[f32], Self)> {
        if frame.synthetic_warmup || session.is_some_and(|s| frame.received_at < s) { return None; }
        let (samples, dt, origin) = frame.timed_record()?;
        if samples.len() < 2 || !(dt > 0. && dt.is_finite() && origin.is_finite()) { return None; }
        Some((samples, Self {
            origin,
            dt,
            len: samples.len(),
            source: if frame.timed_samples == Some(true) { "timed_display" } else { "timed_raw" },
            volts_div: frame.volts_per_div,
            offset: frame.offset_volts,
            coupling: frame.coupling,
            options,
            session,
        }))
    }

    fn bounds(&self) -> (usize, usize) {
        let len = self.len.min(crate::timing::MAX_POINTS);
        let center = (self.len - len) / 2;
        (center, center + len - 1)
    }

    fn time(&self, index: usize) -> f64 {
        self.origin + index as f64 * self.dt
    }
}

/// Measure a peer channel over the reference channel's absolute gate. Compare
/// timestamps directly so an inclusive boundary survives fractional sample clocks.
pub(crate) fn anchors_in_gate(frame: &Frame, gate_time: (f64, f64)) -> Option<MeasurementAnchors> {
    if frame.clipped || !gate_time.0.is_finite() || !gate_time.1.is_finite() { return None; }
    let (samples, axes) = Axes::from_frame(frame, Default::default(), None)?;
    let (start, last) = axes.bounds();
    let partition = |limit: f64, after_equal: bool| {
        let (mut lo, mut hi) = (start, last + 1);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let t = axes.time(mid);
            if t < limit || (after_equal && t == limit) { lo = mid + 1; } else { hi = mid; }
        }
        lo
    };
    let first = partition(gate_time.0, false);
    let end = partition(gate_time.1, true);
    if first >= end { return None; }
    measure_all(&samples[first..end], first, &axes).1
}

#[derive(Clone, Copy)]
pub struct Aperture {
    pub source: &'static str,
    pub first: f64,
    pub last: f64,
    pub points: usize,
}

#[derive(Clone, Copy, Default)]
pub struct Summary {
    pub min: f64,
    pub max: f64,
    pub mean: f64,
    pub deviation: f64,
}

#[derive(Clone, Copy)]
pub struct Row {
    pub current: Reading,
    pub summary: Option<Summary>,
    pub count: usize,
}
impl Default for Row {
    fn default() -> Self {
        Self {
            current: Err("Waiting for waveform"),
            summary: None,
            count: 0,
        }
    }
}
pub struct Statistics {
    pub watching: bool,
    /// What the input's samples count.
    pub unit: MathUnit,
    pub gate: [u8; 2],
    pub window: usize,
    pub metric: Metric,
    pub aperture: Option<Aperture>,
    pub anchors: Option<MeasurementAnchors>,
    // The legacy Splash endpoint addresses one selected metric.
    pub current: Reading,
    pub summary: Option<Summary>,
    rows: [Row; N],
    records: VecDeque<(u64, [Option<f64>; N])>,
    axes: Option<Axes>,
    last: Option<(u64, bool)>,
}

impl Default for Statistics {
    fn default() -> Self {
        Self {
            watching: false,
            unit: MathUnit::Volts,
            gate: [0, 100],
            window: 16,
            metric: Metric::Mean,
            aperture: None,
            anchors: None,
            current: Err("Waiting for waveform"),
            summary: None,
            rows: [Row::default(); N],
            records: VecDeque::new(),
            axes: None,
            last: None,
        }
    }
}

impl Statistics {
    /// Full time range on the current record before percentage gating.
    pub fn gate_domain(&self) -> Option<(f64, f64)> {
        let axes = self.axes?;
        let (first, last) = axes.bounds();
        let (start, end) = (axes.time(first), axes.time(last));
        (start.is_finite() && end.is_finite() && start < end).then_some((start, end))
    }

    pub fn row(&self, metric: Metric) -> Row {
        self.rows[metric as usize]
    }
    pub fn count(&self) -> usize {
        self.row(self.metric).count
    }
    fn sync_selected(&mut self) {
        let row = self.row(self.metric);
        self.current = row.current;
        self.summary = row.summary;
    }
    pub fn clear(&mut self) {
        self.records.clear();
        for row in &mut self.rows {
            row.count = 0;
            row.summary = None;
        }
        self.sync_selected();
    }
    /// Discard the current reading too when its samples or gate change.
    pub fn invalidate(&mut self) {
        self.axes = None;
        self.last = None;
        self.aperture = None;
        self.anchors = None;
        self.records.clear();
        self.rows = [Row::default(); N];
        self.sync_selected();
    }
    pub fn configure(&mut self, gate: [u8; 2], metric: Metric, window: usize) {
        self.watching = true;
        if self.gate != gate {
            self.gate = gate;
            self.invalidate();
        }
        self.metric = metric;
        self.window = window.max(1);
        if self.records.len() > self.window {
            self.records.drain(..self.records.len() - self.window);
            self.summarize();
        }
        self.sync_selected();
    }
    fn summarize(&mut self) {
        for (i, row) in self.rows.iter_mut().enumerate() {
            let mut s = Summary {
                min: f64::INFINITY,
                max: f64::NEG_INFINITY,
                ..Default::default()
            };
            let mut m2 = 0.;
            row.count = 0;
            for v in self.records.iter().filter_map(|(_, v)| v[i]) {
                row.count += 1;
                let delta = v - s.mean;
                s.mean += delta / row.count as f64;
                m2 += delta * (v - s.mean);
                s.min = s.min.min(v);
                s.max = s.max.max(v);
            }
            row.summary = (row.count > 0).then(|| {
                s.deviation = (m2 / row.count as f64).max(0.).sqrt();
                s
            });
        }
        self.sync_selected();
    }
    pub fn tsv(&self, channel: u8, availability: Option<&str>) -> String {
        use std::fmt::Write;
        let mut out=String::from("Channel\tMeasurement\tUnit\tCurrent\tMin\tMax\tMean\tSD\tCount\tStatus\tGate start (%)\tGate end (%)\tWindow");
        for m in Metric::TABLE_ORDER {
            let row = self.row(m);
            let s = row.summary.filter(|_| availability.is_none());
            let current = row.current.ok().filter(|_| availability.is_none());
            let values = [
                current,
                s.map(|v| v.min),
                s.map(|v| v.max),
                s.map(|v| v.mean),
                s.map(|v| v.deviation),
            ];
            let _ = write!(out, "\r\nCH{channel}\t{}\t{}", m.label(), m.unit(self.unit));
            for v in values {
                out.push('\t');
                if let Some(v) = v {
                    let _ = write!(out, "{v}");
                }
            }
            let reason = availability.or(row.current.err()).unwrap_or("");
            let _ = write!(
                out,
                "\t{}\t{reason}\t{}\t{}\t{}",
                if availability.is_none() { row.count } else { 0 },
                self.gate[0],
                self.gate[1],
                self.window
            );
        }
        out
    }
    pub fn observe(
        &mut self,
        frame: Option<&Frame>,
        options: InputOptions,
        session: Option<Instant>,
    ) {
        if !self.watching {
            return;
        }
        if let Some(f) = frame { self.unit = f.unit; }
        let timed = frame.and_then(|f| Axes::from_frame(f, options, session));
        let (Some(f), Some((samples, axes))) = (frame, timed) else {
            self.invalidate();
            if frame.is_some() {
                for row in &mut self.rows { row.current = Err("Timed samples unavailable"); }
                self.sync_selected();
            }
            return;
        };
        if self.axes != Some(axes) || self.last.is_some_and(|(n, _)| n > f.hardware_frames) {
            self.clear();
            self.last = None;
            self.axes = Some(axes);
        }
        let key = (f.hardware_frames, f.clipped);
        if self.last == Some(key) {
            return;
        }
        let duplicate = self.last.is_some_and(|(n, _)| n == f.hardware_frames);
        self.last = Some(key);
        let (center, end) = axes.bounds();
        let first = center + ((end - center) * usize::from(self.gate[0])).div_ceil(100);
        let last = center + (end - center) * usize::from(self.gate[1]) / 100;
        self.aperture = None;
        let (readings, anchors) = if first > last {
            ([Err("No samples inside gate"); N], None)
        } else {
            let t1 = axes.time(first);
            let t2 = axes.time(last);
            if !t1.is_finite() || !t2.is_finite() {
                ([Err("Time calibration unavailable"); N], None)
            } else {
                self.aperture = Some(Aperture {
                    source: axes.source,
                    first: t1,
                    last: t2,
                    points: last + 1 - first,
                });
                if f.clipped {
                    ([Err("Input clipped"); N], None)
                } else {
                    measure_all(&samples[first..=last], first, &axes)
                }
            }
        };
        self.anchors = anchors;
        for (row, value) in self.rows.iter_mut().zip(readings) {
            row.current = value;
        }
        let values = readings.map(Result::ok);
        if duplicate {
            if let Some((_, previous)) = self.records.back_mut() {
                *previous = values;
            }
        } else {
            if self.records.len() == self.window {
                self.records.pop_front();
            }
            self.records.push_back((f.hardware_frames, values));
        }
        self.summarize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_selects_one_complete_pwm_cycle_and_excludes_outside_peaks() {
        let mut f = crate::plot::test_waveform(1);
        f.timed_samples = Some(true);
        f.x_origin = -25.;
        f.x_increment = 0.25;
        f.samples = (0..=200).map(|i| match i {
            0..=39 => -7.,
            121.. => 9.,
            _ if i % 40 < 12 => 3.,
            _ => -1.,
        }).collect();
        let mut stats = Statistics::default();
        stats.configure([20, 60], Metric::Duty, 4);
        stats.observe(Some(&f), Default::default(), None);
        let a = stats.anchors.unwrap();
        assert_eq!(stats.gate_domain(), Some((-25., 25.)));
        assert_eq!(a.gate_time, (-15., 5.));
        assert_eq!(a.max_pt, Some((-15., 3.)));
        assert_eq!(a.min_pt, Some((-12., -1.)));
        assert_eq!(a.mean_v, Some(19. / 81.));
        assert_eq!(a.rms_v, Some((281_f64 / 81.).sqrt()));
        assert_eq!(a.mid_v, Some(1.));
        assert_eq!(a.first_edge_t, Some(-12.125));
        assert_eq!(a.period_span, Some((-5.125, 4.875)));
        assert_eq!(a.duty_high_span, Some((-5.125, -2.125)));
        assert_eq!(stats.row(Metric::Mean).current.ok(), a.mean_v);
        assert_eq!(stats.row(Metric::Rms).current.ok(), a.rms_v);
        assert_eq!(stats.row(Metric::PeakToPeak).current, Ok(4.));
        assert_eq!(stats.row(Metric::Period).current, Ok(10.));
        assert_eq!(stats.row(Metric::Frequency).current, Ok(0.1));
        assert_eq!(stats.current, Ok(30.));

        stats.configure([20, 30], Metric::Duty, 4);
        assert!(stats.anchors.is_none());
        stats.observe(Some(&f), Default::default(), None);
        let a = stats.anchors.unwrap();
        assert_eq!(a.first_edge_t, Some(-12.125));
        assert!(a.period_span.is_none() && a.duty_high_span.is_none() && stats.current.is_err());
        f.clipped = true;
        stats.observe(Some(&f), Default::default(), None);
        assert!(stats.anchors.is_none());
    }

    #[test]
    fn sine_peaks_and_crossings_use_the_calibrated_sample_clock() {
        let mut f = crate::plot::test_waveform(1);
        f.timed_samples = Some(true);
        f.x_origin = -16.;
        f.x_increment = 0.25;
        f.samples = (0..64).map(|i| -(std::f64::consts::TAU * i as f64 / 16.).cos() as f32).collect();
        let a = anchors_in_gate(&f, (-16., 0.)).unwrap();
        assert_eq!(a.min_pt, Some((-16., -1.)));
        assert_eq!(a.max_pt, Some((-14., 1.)));
        assert!(a.mean_v.unwrap().abs() < 1e-14);
        assert!((a.rms_v.unwrap() - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-7);
        assert_eq!(a.mid_v, Some(0.));
        assert_eq!(a.period_span, Some((-15., -11.)));
        assert_eq!(a.duty_high_span, Some((-15., -13.)));
    }

    #[test]
    fn delayed_square_uses_the_same_absolute_gate_with_a_different_origin() {
        let mut f = crate::plot::test_waveform(1);
        f.timed_samples = Some(true);
        f.x_origin = -20.;
        f.x_increment = 0.25;
        let square = |delay| (0..=161).map(|i| {
            if (i + 32 - delay) % 32 < 16 { 1. } else { -1. }
        }).collect();
        f.samples = square(4);
        let a = anchors_in_gate(&f, (-12., 0.)).unwrap();
        f.x_origin -= f.x_increment;
        f.samples = square(13);
        let b = anchors_in_gate(&f, a.gate_time).unwrap();
        assert_eq!(a.gate_time, b.gate_time);
        let dt = b.first_edge_t.unwrap() - a.first_edge_t.unwrap();
        let (start, end) = a.period_span.unwrap();
        assert_eq!(dt, 2.);
        assert_eq!(360. * dt / (end - start), 90.);
        assert!(anchors_in_gate(&f, (21., 32.)).is_none());
    }

    #[test]
    fn both_inputs_use_the_centered_record_and_keep_empty_gates_draggable() {
        let mut f = crate::plot::test_waveform(1);
        f.timed_samples = Some(true);
        f.x_increment = 1.;
        f.x_origin = -10.;
        f.samples = vec![2.; crate::timing::MAX_POINTS + 20];
        f.samples[9] = -9.;
        let mut stats = Statistics::default();
        stats.configure([0, 100], Metric::Mean, 4);
        stats.observe(Some(&f), Default::default(), None);
        let domain = (0., (crate::timing::MAX_POINTS - 1) as f64);
        assert_eq!(stats.gate_domain(), Some(domain));
        let peer = anchors_in_gate(&f, (-10., domain.1 + 10.)).unwrap();
        assert_eq!(peer.gate_time, domain);
        assert_eq!(peer.min_pt, Some((0., 2.)));
        assert_eq!(stats.anchors.unwrap().min_pt, peer.min_pt);
        stats.invalidate();
        assert!(stats.anchors.is_none() && stats.current.is_err());
        f.samples.truncate(3);
        stats.configure([20, 40], Metric::Mean, 4);
        stats.observe(Some(&f), Default::default(), None);
        assert_eq!(stats.gate_domain(), Some((-10., -8.)));
        assert!(stats.anchors.is_none() && stats.aperture.is_none());
    }

    #[test]
    fn simultaneous_rows_keep_one_window_and_copy_numeric_si_cells() {
        let mut f = crate::plot::test_waveform(1);
        f.timed_samples = Some(true);
        f.clipped = false;
        f.volts_per_div = 1.;
        f.x_increment = 1e-6;
        f.x_origin = 0.;
        f.samples = (0..256)
            .map(|i| if i % 32 < 8 { 3. } else { -1. })
            .collect();
        let mut s = Statistics::default();
        s.configure([0, 100], Metric::Frequency, 2);
        s.observe(Some(&f), Default::default(), None);
        for m in Metric::ALL {
            assert_eq!(s.row(m).count, 1);
        }
        assert_eq!(s.row(Metric::Mean).current, Ok(0.));
        assert_eq!(s.row(Metric::Minimum).current, Ok(-1.));
        assert_eq!(s.row(Metric::Maximum).current, Ok(3.));
        assert!((s.current.unwrap() - 31250.).abs() < 1e-8);
        assert!((s.row(Metric::Duty).current.unwrap() - 25.).abs() < 1e-8);
        f.hardware_frames += 1;
        f.samples.fill(2.);
        s.observe(Some(&f), Default::default(), None);
        assert!(s.current.is_err());
        assert_eq!(s.count(), 1);
        let mean = s.row(Metric::Mean);
        assert_eq!(mean.count, 2);
        let summary = mean.summary.unwrap();
        assert_eq!(
            (summary.min, summary.max, summary.mean, summary.deviation),
            (0., 2., 1., 1.)
        );
        let tsv = s.tsv(3, None);
        let lines: Vec<Vec<&str>> = tsv.lines().map(|l| l.split('\t').collect()).collect();
        assert_eq!(lines.len(), 9);
        assert!(lines.iter().all(|r| r.len() == 13));
        assert_eq!(
            &lines[1][..10],
            &["CH3", "Mean voltage", "V", "2", "0", "2", "1", "1", "2", ""]
        );
        assert_eq!(lines[3][1], "Min voltage");
        let timing = lines.iter().find(|r| r[1] == "Frequency").unwrap();
        assert_eq!(
            (timing[2], timing[3], timing[8], timing[9]),
            ("Hz", "", "1", "Signal too small")
        );
        assert!(timing[6].parse::<f64>().is_ok());
        s.configure([0, 100], Metric::Rms, 2);
        assert_eq!(s.count(), 2);
        assert_eq!(s.current, Ok(2.));
        f.hardware_frames += 1;
        s.observe(Some(&f), Default::default(), None);
        assert_eq!(s.row(Metric::Frequency).count, 0);
        f.clipped = true;
        s.observe(Some(&f), Default::default(), None);
        assert_eq!(s.row(Metric::Rms).count, 1);
        s.clear();
        s.observe(Some(&f), Default::default(), None);
        assert!(Metric::ALL.iter().all(|m| s.row(*m).count == 0));
        assert!(s
            .tsv(3, Some("Input off"))
            .lines()
            .skip(1)
            .all(|l| l.contains("\t\t\t\t\t\t0\tInput off\t")));
    }

    #[test]
    fn gated_records_roll_once_and_reset_on_clock_or_source_changes() {
        use crate::capture::PhaseSamples;
        use std::sync::Arc;
        let mut f = crate::plot::test_waveform(10);
        f.timed_samples = Some(true);
        f.samples = vec![0., 1., 2., 3., 4.];
        let mut stats = Statistics::default();
        stats.configure([25, 75], Metric::Mean, 2);
        let observe =
            |stats: &mut Statistics, f: &Frame| stats.observe(Some(f), Default::default(), None);
        observe(&mut stats, &f);
        assert_eq!(stats.current, Ok(2.));
        assert_eq!(stats.aperture.unwrap().points, 3);
        f.hardware_frames += 1;
        f.samples[2] = 8.;
        observe(&mut stats, &f);
        observe(&mut stats, &f);
        assert_eq!(stats.count(), 2);
        let summary = stats.summary.unwrap();
        assert_eq!(
            (summary.min, summary.max, summary.mean, summary.deviation),
            (2., 4., 3., 1.)
        );
        f.hardware_frames += 1;
        observe(&mut stats, &f);
        assert_eq!(stats.summary.unwrap().min, 4.);
        stats.clear();
        observe(&mut stats, &f);
        assert_eq!(stats.count(), 0);
        f.timed_samples = Some(false);
        observe(&mut stats, &f);
        assert!(stats.aperture.is_none() && stats.current.is_err());
        f.phase_raw = Some(Arc::new(PhaseSamples {
            samples: vec![2.; 9],
            x_increment: 0.25,
            x_origin: -1.,
        }));
        observe(&mut stats, &f);
        let a = stats.aperture.unwrap();
        assert_eq!(
            (a.first, a.last, a.points, a.source),
            (-0.5, 0.5, 5, "timed_raw")
        );
        assert_eq!(stats.summary.unwrap().mean, 2.);
    }
}
