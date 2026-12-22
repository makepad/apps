//! Distribution of calibrated RAW samples inside a rectangular time/voltage gate.
use crate::raw_record::{Record, Window};
use crate::raw_test::Zone;

pub(crate) const BINS: usize = 64;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) enum Axis {
    #[default]
    Voltage,
    Time,
}

impl Axis {
    pub fn name(self) -> &'static str {
        match self {
            Self::Voltage => "voltage",
            Self::Time => "time",
        }
    }
    pub fn format(self, value: f64) -> String {
        match self {
            Self::Voltage => crate::volts(value, 4),
            Self::Time => crate::seconds(value, 4),
        }
    }
}

#[derive(Clone)]
pub(crate) struct Distribution {
    pub bins: [u64; BINS],
    pub hits: u64,
    pub records: u64,
    pub min: f64,
    pub max: f64,
    pub mean: f64,
    pub exact_median: Option<f64>,
    squared_error: f64,
}

impl Default for Distribution {
    fn default() -> Self {
        Self {
            bins: [0; BINS],
            hits: 0,
            records: 0,
            min: f64::INFINITY,
            max: f64::NEG_INFINITY,
            mean: 0.,
            exact_median: None,
            squared_error: 0.,
        }
    }
}

fn indices(r: &Record, gate: Zone) -> std::ops::Range<usize> {
    let data = &r.data;
    // Include samples on all four gate boundaries. Correct estimate rounding
    // against the actual calibrated sample time on the candidate boundaries.

    let boundary = |t: f64, inclusive: bool| {
        let mut lo = 0;
        let mut hi = data.samples.len();
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let time = r.time(mid);
            if time < t || inclusive && time == t {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    };
    let first = boundary(gate.from, false);
    let stop = boundary(gate.to, true);
    first..stop
}

// Select a voltage order statistic without retaining every hit from a deep
// capture. IEEE f32 bit keys sort numerically after this sign transformation.
fn median(r: &Record, gate: Zone, axis: Axis, d: &Distribution) -> Option<f64> {
    if d.hits == 0 {
        return None;
    }
    if d.max == d.min {
        return Some(d.min);
    }
    let range = indices(r, gate);
    let hits = || {
        r.data.samples[range.clone()]
            .iter()
            .enumerate()
            .filter(|(_, v)| (gate.low..=gate.high).contains(&f64::from(**v)))
    };
    let k = [(d.hits - 1) / 2, d.hits / 2];
    if axis == Axis::Time {
        let mut sum = 0.;
        for (rank, (i, _)) in hits().enumerate() {
            if rank == k[0] as usize {
                sum += r.time(i + range.start);
            }
            if rank == k[1] as usize {
                return Some((sum + r.time(i + range.start)) * 0.5);
            }
        }
        return None;
    }
    let key = |v: f32| {
        let bits = v.to_bits();
        if bits >> 31 != 0 {
            !bits
        } else {
            bits ^ 0x8000_0000
        }
    };
    let mut ranks = k;
    let mut prefix = [0u32; 2];
    let mut mask = 0;
    for shift in [24, 16, 8, 0] {
        let mut counts = [[0u64; 256]; 2];
        for (_, v) in hits() {
            let bits = key(*v);
            for j in 0..2 {
                if bits & mask == prefix[j] {
                    counts[j][((bits >> shift) & 255) as usize] += 1;
                }
            }
        }
        for j in 0..2 {
            for (byte, &n) in counts[j].iter().enumerate() {
                if ranks[j] < n {
                    prefix[j] |= (byte as u32) << shift;
                    break;
                }
                ranks[j] -= n;
            }
        }
        mask |= 255 << shift;
    }
    let [a, b] = prefix.map(|k| f64::from(f32::from_bits(if k >> 31 != 0 { k ^ 0x8000_0000 } else { !k })));
    Some((a + b) * 0.5)
}

impl Distribution {
    fn add(&mut self, r: &Record, gate: Zone, axis: Axis) {
        self.records += 1;
        self.exact_median = None;
        let range = indices(r, gate);
        let first = range.start;
        let data = &r.data;
        let (lo, hi) = match axis {
            Axis::Voltage => (gate.low, gate.high),
            Axis::Time => (gate.from, gate.to),
        };
        let scale = BINS as f64 / (hi - lo);
        let edges: [f64; BINS - 1] = std::array::from_fn(|i| lo + (hi - lo) * ((i + 1) as f64 / BINS as f64));
        for (i, &v) in data.samples[range].iter().enumerate() {
            let volts = f64::from(v);
            if !(gate.low..=gate.high).contains(&volts) {
                continue;
            }
            let value = match axis {
                Axis::Voltage => volts,
                Axis::Time => r.time(i + first),
            };
            let estimate = (((value - lo) * scale) as usize).min(BINS - 1);
            // Near an edge, subtraction and multiplication can round to the
            // preceding bin even when the calibrated sample equals the edge.
            let bin = if (estimate > 0 && value < edges[estimate - 1])
                || (estimate < BINS - 1 && value >= edges[estimate])
            {
                edges.partition_point(|&edge| edge <= value)
            } else {
                estimate
            };
            self.bins[bin] += 1;
            self.hits += 1;
            self.min = self.min.min(value);
            self.max = self.max.max(value);
            let d = value - self.mean;
            self.mean += d / self.hits as f64;
            self.squared_error += d * (value - self.mean);
        }
    }

    pub fn deviation(&self) -> f64 {
        (self.squared_error / self.hits as f64).max(0.).sqrt()
    }
    pub fn peak(&self) -> u64 {
        self.bins.iter().copied().max().unwrap_or(0)
    }

    pub fn mode_index(&self) -> usize {
        let peak = self.peak();
        self.bins.iter().position(|&v| v == peak).unwrap_or(0)
    }

    pub fn median_index(&self) -> f64 {
        let middle = self.hits.saturating_sub(1);
        let lower = middle / 2;
        let upper = self.hits / 2;
        let mut total = 0;
        let mut low = 0;
        for (i, v) in self.bins.iter().enumerate() {
            if total <= lower {
                low = i;
            }
            total += v;
            if total > upper {
                return (low + i) as f64 * 0.5;
            }
        }
        0.
    }
}

#[derive(Default)]
pub(crate) struct Histogram {
    pub axis: Axis,
    pub gate: Option<Zone>,
    pub result: Distribution,
    pub accumulating: bool,
    pub show_stats: bool,
    pub extent: usize,
    pub drawing: bool,
    pub original_window: Option<Window>,
    last: Option<u64>,
    session: Option<crate::host::Instant>,
}
impl Histogram {
    pub fn height_fraction(&self) -> f64 {
        [0.30, 0.45, 0.60, 0.15][self.extent]
    }
    pub fn domain(&self) -> Option<(f64, f64)> {
        let g = self.gate?;
        Some(match self.axis {
            Axis::Voltage => (g.low, g.high),
            Axis::Time => (g.from, g.to),
        })
    }
    pub fn width(&self) -> Option<f64> {
        self.domain().map(|(lo, hi)| (hi - lo) / BINS as f64)
    }
    pub fn center(&self, i: f64) -> Option<f64> {
        let (lo, hi) = self.domain()?;
        Some(lo + (i + 0.5) * (hi - lo) / BINS as f64)
    }

    pub fn display_axis(&self, r: &Record) -> (f64, f64) {
        if self.original_window.is_some() {
            if let Some(g) = self.gate {
                let scale = (g.high - g.low) * 1.10 / 8.;
                let offset = -(g.high * 0.5 + g.low * 0.5);
                if scale > 0. && scale.is_finite() && offset.is_finite() {
                    return (scale, offset);
                }
            }
        }
        (r.scale, r.offset)
    }

    pub fn measure(&mut self, r: &Record, gate: Zone, axis: Axis) {
        self.gate = Some(gate);
        self.axis = axis;
        self.result = Distribution::default();
        self.result.add(r, gate, axis);
        self.result.exact_median = median(r, gate, axis, &self.result);
        self.last = Some(r.id);
        self.accumulating = false;
        self.drawing = false;
    }
    pub fn zero(&mut self) {
        self.result = Distribution::default();
    }

    pub fn start(&mut self, session: Option<crate::host::Instant>) {
        self.session = session;
        self.accumulating = self.gate.is_some();
    }

    pub fn observe(&mut self, r: &Record, session: Option<crate::host::Instant>) -> bool {
        if !self.accumulating {
            return false;
        }
        if self.session != session || self.last.is_some_and(|id| r.id < id) {
            self.accumulating = false;
            return true;
        }
        if self.last == Some(r.id) {
            return false;
        }
        let Some(g) = self.gate else {
            return false;
        };
        self.last = Some(r.id);
        // A clipped transfer could silently bias the distribution. Accumulation
        // accepts only records whose time aperture covers the chosen gate.
        if r.time(0) > g.from || r.time(r.data.samples.len() - 1) < g.to {
            return false;
        }
        self.result.add(r, g, self.axis);
        true
    }
}

impl crate::raw_record::Inspector {
    pub fn fit_histogram(&mut self, on: bool) -> bool {
        if !on {
            if let Some(w) = self.histogram.original_window.take() {
                self.window = w;
            }
            return true;
        }
        let (Some(r), Some(g)) = (&self.record, self.histogram.gate) else {
            return false;
        };
        if self.tool != crate::raw_record::Tool::Histogram {
            return false;
        }
        let scaled = (g.high - g.low) * 1.10 / 8.;
        if !scaled.is_finite() || scaled <= 0. {
            return false;
        }
        self.histogram.original_window.get_or_insert(self.window);
        let start = (g.from - r.data.x_origin) / r.data.x_increment;
        let end = (g.to - r.data.x_origin) / r.data.x_increment;
        let span = ((end.ceil() - start.floor()) * 1.10).ceil().max(1.) as usize;
        self.window = Window::centered(r.data.samples.len(), span, (start + end) * 0.5);
        true
    }

    pub fn gate_to_signal(&mut self) -> bool {
        let (Some(r), Some(g)) = (&self.record, self.histogram.gate) else {
            return false;
        };
        if self.tool != crate::raw_record::Tool::Histogram {
            return false;
        }
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for &sample in &r.data.samples[indices(r, g)] {
            if sample.is_finite() {
                lo = lo.min(f64::from(sample));
                hi = hi.max(f64::from(sample));
            }
        }
        if !lo.is_finite() {
            return false;
        }
        if hi == lo {
            let pad = (r.scale * 1e-6).max(lo.abs() * 1e-7).max(f64::from(f32::MIN_POSITIVE));
            lo -= pad;
            hi += pad;
        }
        let Some(gate) = Zone::new(g.from, g.to, lo, hi) else {
            return false;
        };
        self.histogram.measure(r, gate, self.histogram.axis);
        self.fit_histogram(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{capture::PhaseSamples, plot::test_waveform};
    use std::sync::Arc;

    #[test]
    fn fit_preserves_accumulated_counts_and_reframes_flat_dc_without_changing_record_axes() {
        let mut frame = test_waveform(81);
        frame.volts_per_div = 10.;
        frame.offset_volts = -0.5;
        frame.phase_raw =
            Some(Arc::new(PhaseSamples { samples: vec![0.125; 1024], x_origin: -0.003, x_increment: 1e-6 }));
        let mut raw = crate::raw_record::Inspector::default();
        raw.freeze(frame.channel, Some(&frame), None);
        raw.switch_tool(crate::raw_record::Tool::Histogram);
        let gate = Zone::new(-0.0029, -0.0028, 0.124, 0.126).unwrap();
        assert!(raw.histogram_gate(gate, Axis::Voltage));
        let mut second = raw.record.clone().unwrap();
        second.id += 1;
        raw.histogram.start(None);
        assert!(raw.histogram.observe(&second, None));
        let bins = raw.histogram.result.bins;
        let w = raw.window;
        assert!(raw.fit_histogram(true));
        assert_eq!(raw.histogram.result.records, 2);
        assert_eq!(raw.histogram.result.bins, bins);
        assert!(raw.histogram.accumulating && raw.window.span() < w.span());
        raw.switch_tool(crate::raw_record::Tool::Zoom);
        assert_eq!(raw.window, w);
        let r = raw.record.as_ref().unwrap();
        assert_eq!(raw.histogram.display_axis(r), (10., -0.5));
        raw.switch_tool(crate::raw_record::Tool::Histogram);
        assert!(raw.gate_to_signal());
        let g = raw.histogram.gate.unwrap();
        assert!(g.low < 0.125 && g.high > 0.125);
        let (scale, offset) = raw.histogram.display_axis(raw.record.as_ref().unwrap());
        assert!(scale > 0. && scale < 0.00001);
        assert_eq!(offset, -0.125);
        assert_eq!(raw.histogram.result.records, 1);
    }

    #[test]
    fn time_bins_include_their_calibrated_left_edge_at_a_nonzero_origin() {
        let mut frame = test_waveform(81);
        frame.phase_raw =
            Some(Arc::new(PhaseSamples { samples: vec![0.; 1144], x_origin: -0.009, x_increment: 160e-9 }));
        let record = Record::capture(&frame).unwrap();
        let gate = Zone::new(record.time(1000) - 80e-9, record.time(1143) + 80e-9, -1., 1.).unwrap();
        let mut histogram = Histogram::default();
        histogram.measure(&record, gate, Axis::Time);
        for (i, observed) in histogram.result.bins.iter().enumerate() {
            let edge = |n: usize| gate.from + (gate.to - gate.from) * n as f64 / BINS as f64;
            let expected = (1000..=1143)
                .map(|j| record.time(j))
                .filter(|&t| t >= edge(i) && (t < edge(i + 1) || (i + 1 == BINS && t == gate.to)))
                .count();
            assert_eq!(*observed, expected as u64, "time bin {i}");
        }
    }

    #[test]
    fn closed_rectangular_gate_time_voltage_moments_and_unique_sweeps() {
        let mut f = test_waveform(80);
        f.phase_raw = Some(Arc::new(PhaseSamples {
            samples: vec![-5., -1., 0., 0., 1., 8.],
            x_origin: -1.,
            x_increment: 0.25,
        }));
        let mut r = Record::capture(&f).unwrap();
        let gate = Zone::new(-0.75, 0., -1., 1.).unwrap();
        let mut h = Histogram::default();
        h.measure(&r, gate, Axis::Voltage);
        let d = &h.result;
        assert_eq!((d.hits, d.min, d.max, d.mean, d.peak()), (4, -1., 1., 0., 2));
        assert!((d.deviation() - 0.5f64.sqrt()).abs() < 1e-12);
        assert_eq!(d.exact_median, Some(0.));
        assert_eq!((d.bins[0], d.bins[32], d.bins[63]), (1, 2, 1));
        h.measure(&r, gate, Axis::Time);
        assert_eq!(h.result.mean, -0.375);
        assert_eq!(h.result.exact_median, Some(-0.375));
        assert_eq!((h.result.min, h.result.max), (-0.75, 0.));
        h.start(None);
        assert!(!h.observe(&r, None));
        r.id += 1;
        assert!(h.observe(&r, None));
        assert_eq!(h.result.hits, 8);
        h.zero();
        assert!(h.gate.is_some());
        assert!(!h.observe(&r, None));
        r.id += 1;
        assert!(h.observe(&r, None));
        assert_eq!(h.result.hits, 4);
    }
}
