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

fn measure_all(samples: &[f32], axes: &Axes) -> [Reading; N] {
    let (mut sum, mut squares) = (0., 0.);
    let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
    for &v in samples {
        let v = f64::from(v);
        if !v.is_finite() {
            return [Err("Invalid sample"); N];
        }
        sum += v;
        squares += v * v;
        min = min.min(v);
        max = max.max(v);
    }
    let count = samples.len() as f64;
    let timing = crate::timing::measure(samples, axes.dt, axes.volts_div, axes.source);
    Metric::ALL.map(|metric| match metric {
        Metric::Mean => Ok(sum / count),
        Metric::Rms => Ok((squares / count).sqrt()),
        Metric::PeakToPeak => Ok(max - min),
        Metric::Minimum => Ok(min),
        Metric::Maximum => Ok(max),
        Metric::Frequency => timing.map(|t| t.frequency_hz),
        Metric::Period => timing.map(|t| t.period_seconds),
        Metric::Duty => timing.map(|t| t.positive_duty_percent),
    })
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
    pub fn configure(&mut self, gate: [u8; 2], metric: Metric, window: usize) {
        self.watching = true;
        if self.gate != gate {
            self.gate = gate;
            self.axes = None;
            self.last = None;
            self.aperture = None;
            self.rows = [Row::default(); N];
            self.clear();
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
        let timed = frame
            .filter(|f| session.is_none_or(|s| f.received_at >= s))
            .and_then(|f| {
                let (samples, dt, origin, source) = if f.timed_samples == Some(true) {
                    (&f.samples, f.x_increment, f.x_origin, "timed_display")
                } else {
                    let raw = f.phase_raw.as_ref()?;
                    (&raw.samples, raw.x_increment, raw.x_origin, "timed_raw")
                };
                if samples.len() < 2 || !(dt > 0. && dt.is_finite() && origin.is_finite()) {
                    return None;
                }
                Some((
                    f,
                    samples,
                    Axes {
                        origin,
                        dt,
                        len: samples.len(),
                        source,
                        volts_div: f.volts_per_div,
                        offset: f.offset_volts,
                        coupling: f.coupling,
                        options,
                        session,
                    },
                ))
            });
        let Some((f, samples, axes)) = timed else {
            self.clear();
            self.axes = None;
            self.last = None;
            self.aperture = None;
            let error = if frame.is_some() {
                "Timed samples unavailable"
            } else {
                "Waiting for waveform"
            };
            for row in &mut self.rows {
                row.current = Err(error);
            }
            self.sync_selected();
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
        let len = samples.len().min(crate::timing::MAX_POINTS);
        let center = (samples.len() - len) / 2;
        let first = center + ((len - 1) * usize::from(self.gate[0])).div_ceil(100);
        let last = center + (len - 1) * usize::from(self.gate[1]) / 100;
        self.aperture = None;
        let readings = if first > last {
            [Err("No samples inside gate"); N]
        } else {
            let t1 = axes.origin + first as f64 * axes.dt;
            let t2 = axes.origin + last as f64 * axes.dt;
            if !t1.is_finite() || !t2.is_finite() {
                [Err("Time calibration unavailable"); N]
            } else {
                self.aperture = Some(Aperture {
                    source: axes.source,
                    first: t1,
                    last: t2,
                    points: last + 1 - first,
                });
                if f.clipped {
                    [Err("Input clipped"); N]
                } else {
                    measure_all(&samples[first..=last], &axes)
                }
            }
        };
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
