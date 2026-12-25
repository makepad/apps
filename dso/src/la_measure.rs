//! Measurements on logic lines and on decoded bus traffic.
//!
//! An edge lies between two samples and counts at the later one, so every time here is a whole
//! number of sample intervals.
#![forbid(unsafe_code)]

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogicState { High, Low, Toggling }

/// Timing of one logic line. A time is `None` until the record holds what it measures: a whole
/// period, or a pulse with both its edges.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LogicLineMeasure {
    pub state: LogicState,
    pub frequency_hz: Option<f64>,
    pub period_s: Option<f64>,
    /// High time over whole periods.
    pub duty_percent: Option<f64>,
    pub pos_width_min_s: Option<f64>,
    pub pos_width_avg_s: Option<f64>,
    pub pos_width_max_s: Option<f64>,
    pub neg_width_min_s: Option<f64>,
    pub neg_width_avg_s: Option<f64>,
    pub neg_width_max_s: Option<f64>,
    pub rising_edges: u64,
    pub falling_edges: u64,
    /// The part of the whole record the line is high, 0 to 1.
    pub high_fraction: f64,
}

/// Minimum, average and maximum of the values added so far.
#[derive(Clone, Copy)]
struct Spread { min: f64, max: f64, sum: f64, count: u64 }

impl Spread {
    const NONE: Self = Self { min: f64::INFINITY, max: f64::NEG_INFINITY, sum: 0.0, count: 0 };
    fn add(&mut self, value: f64) {
        self.min = self.min.min(value);
        self.max = self.max.max(value);
        self.sum += value;
        self.count += 1;
    }
    fn min(&self) -> Option<f64> { (self.count > 0).then_some(self.min) }
    fn avg(&self) -> Option<f64> { (self.count > 0).then(|| self.sum / self.count as f64) }
    fn max(&self) -> Option<f64> { (self.count > 0).then_some(self.max) }
}

fn usable_interval(dt: f64) -> bool { dt.is_finite() && dt > 0.0 }

/// Measures line `bit` of a record with `dt` seconds between samples.
///
/// `None` for an empty record, a line past 15 or an unusable interval.
pub fn measure_logic_line(words: &[u16], bit: u8, dt: f64) -> Option<LogicLineMeasure> {
    let &first = words.first()?;
    if bit > 15 || !usable_interval(dt) { return None }
    let mask = 1u16 << bit;
    // By level: low, high.
    let mut widths = [Spread::NONE; 2];
    let mut edges = [0u64; 2];
    // The first and last edge into each level, and the high samples up to them.
    let mut first_edge = [None; 2];
    let mut last_edge = [(0usize, 0usize); 2];
    let mut previous_edge = None;
    let mut high_samples = 0usize;
    let mut run_start = 0;
    let mut level = (first & mask != 0) as usize;
    for (i, &word) in words.iter().enumerate() {
        let now = (word & mask != 0) as usize;
        if now == level { continue }
        high_samples += (i - run_start) * level;
        run_start = i;
        if let Some(previous) = previous_edge { widths[level].add((i - previous) as f64 * dt) }
        previous_edge = Some(i);
        edges[now] += 1;
        first_edge[now].get_or_insert((i, high_samples));
        last_edge[now] = (i, high_samples);
        level = now;
    }
    high_samples += (words.len() - run_start) * level;
    // Periods run between edges of one direction: the one with more of them.
    let direction = if edges[1] >= edges[0] { 1 } else { 0 };
    let periods = first_edge[direction].filter(|_| edges[direction] > 1).map(|(start, high)| {
        let (end, high_end) = last_edge[direction];
        let samples = (end - start) as f64;
        (samples * dt / (edges[direction] - 1) as f64, 100.0 * (high_end - high) as f64 / samples)
    });
    let [neg, pos] = widths;
    Some(LogicLineMeasure {
        state: match (edges, level) {
            ([0, 0], 0) => LogicState::Low,
            ([0, 0], _) => LogicState::High,
            _ => LogicState::Toggling,
        },
        frequency_hz: periods.map(|(period, _)| 1.0 / period),
        period_s: periods.map(|(period, _)| period),
        duty_percent: periods.map(|(_, duty)| duty),
        pos_width_min_s: pos.min(),
        pos_width_avg_s: pos.avg(),
        pos_width_max_s: pos.max(),
        neg_width_min_s: neg.min(),
        neg_width_avg_s: neg.avg(),
        neg_width_max_s: neg.max(),
        rising_edges: edges[1],
        falling_edges: edges[0],
        high_fraction: high_samples as f64 / words.len() as f64,
    })
}

/// Data timing around the sampling edges of a clock.
///
/// Only a data edge inside the neighbouring clock periods counts: data that did not change says
/// nothing about its margin. Data that changes in the clock edge's own sample has zero hold.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SetupHoldMeasure {
    pub setup_min_s: Option<f64>,
    pub setup_avg_s: Option<f64>,
    pub hold_min_s: Option<f64>,
    pub hold_avg_s: Option<f64>,
    /// From a sampling edge to its nearest data edge; negative when the data moves first.
    pub skew_avg_s: Option<f64>,
    pub sampled_edges: u64,
}

impl SetupHoldMeasure {
    /// True when some edge had less setup or hold than required.
    pub fn is_violated(&self, required_setup_s: f64, required_hold_s: f64) -> bool {
        self.setup_min_s.is_some_and(|s| s < required_setup_s) || self.hold_min_s.is_some_and(|h| h < required_hold_s)
    }
}

/// Measures `data_bit` against the rising (or falling) edges of `clk_bit`.
///
/// `None` for an empty record, a line past 15 or an unusable interval.
pub fn measure_setup_hold(words: &[u16], clk_bit: u8, data_bit: u8, rising_clk: bool, dt: f64) -> Option<SetupHoldMeasure> {
    let &first = words.first()?;
    if clk_bit > 15 || data_bit > 15 || !usable_interval(dt) { return None }
    let (clk, data) = (1u16 << clk_bit, 1u16 << data_bit);
    let (mut setup, mut hold, mut skew) = (Spread::NONE, Spread::NONE, Spread::NONE);
    let mut sampled_edges = 0;
    // The clock edge last seen with its setup, and the first data edge from there on.
    let mut open: Option<(usize, Option<usize>)> = None;
    let mut first_data = None;
    let mut last_data = None;
    let mut close = |(edge, before): (usize, Option<usize>), after: Option<usize>| {
        let before = before.map(|at| edge - at);
        let after = after.map(|at| at - edge);
        if let Some(samples) = before { setup.add(samples as f64 * dt) }
        if let Some(samples) = after { hold.add(samples as f64 * dt) }
        match (before, after) {
            (Some(before), after) if after.is_none_or(|after| before < after) => skew.add(-(before as f64) * dt),
            (_, Some(after)) => skew.add(after as f64 * dt),
            _ => {}
        }
    };
    let mut previous = first;
    for (i, &word) in words.iter().enumerate() {
        let changed = word ^ previous;
        previous = word;
        if changed & (clk | data) == 0 { continue }
        if changed & clk != 0 && (word & clk != 0) == rising_clk {
            if let Some(edge) = open { close(edge, first_data) }
            open = Some((i, last_data));
            (first_data, last_data) = (None, None);
            sampled_edges += 1;
        }
        if changed & data != 0 {
            first_data.get_or_insert(i);
            last_data = Some(i);
        }
    }
    if let Some(edge) = open { close(edge, first_data) }
    Some(SetupHoldMeasure {
        setup_min_s: setup.min(),
        setup_avg_s: setup.avg(),
        hold_min_s: hold.min(),
        hold_avg_s: hold.avg(),
        skew_avg_s: skew.avg(),
        sampled_edges,
    })
}

/// One decoded stretch of a bus: a frame, or a part of one.
///
/// Spans may nest and overlap (a frame around its bytes, two lanes at once). Each bit and byte
/// belongs to one span only, so a frame that lists its bytes carries none itself.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ProtocolSpan {
    pub start_s: f64,
    pub end_s: f64,
    pub bits: u32,
    pub bytes: u32,
    pub is_frame: bool,
    pub is_ack: bool,
    pub is_nack: bool,
    pub is_error: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ProtocolTraffic {
    /// Bits over the time the bus is busy: the speed on the wire.
    pub bit_rate_bps: f64,
    /// Bytes over the whole capture: the throughput.
    pub byte_rate_bps: f64,
    pub frame_rate_hz: f64,
    pub bus_utilization_pct: f64,
    pub total_frames: u64,
    pub ack_count: u64,
    pub nack_count: u64,
    pub error_count: u64,
    /// Frames with an error in them, out of all frames.
    pub error_rate_pct: f64,
    /// Idle time between frames; `None` below two frames. Overlapping frames have no gap.
    pub inter_frame_gap_min_s: Option<f64>,
    pub inter_frame_gap_avg_s: Option<f64>,
    pub inter_frame_gap_max_s: Option<f64>,
}

/// Measures the traffic in a capture of `capture_duration_s`. Spans may come in any order; one
/// without a usable time is left out.
pub fn measure_protocol_traffic(spans: &[ProtocolSpan], capture_duration_s: f64) -> ProtocolTraffic {
    // A frame comes before its parts that start with it.
    let order = |a: &ProtocolSpan, b: &ProtocolSpan| a.start_s.total_cmp(&b.start_s).then(b.is_frame.cmp(&a.is_frame));
    if spans.is_sorted_by(|a, b| order(a, b).is_le()) { return measure_ordered(spans, capture_duration_s) }
    let mut spans = spans.to_vec();
    spans.sort_by(order);
    measure_ordered(&spans, capture_duration_s)
}

fn measure_ordered(spans: &[ProtocolSpan], capture_duration_s: f64) -> ProtocolTraffic {
    let mut traffic = ProtocolTraffic::default();
    let (mut bits, mut bytes, mut bad_frames) = (0u64, 0u64, 0u64);
    let mut busy = 0.0;
    let mut busy_until = f64::NEG_INFINITY;
    let mut gaps = Spread::NONE;
    let mut frames_until: Option<f64> = None;
    // The latest frame's end, and whether an error was seen in it.
    let mut frame: Option<(f64, bool)> = None;
    for span in spans {
        if !span.start_s.is_finite() || !span.end_s.is_finite() || span.end_s < span.start_s { continue }
        bits += span.bits as u64;
        bytes += span.bytes as u64;
        traffic.ack_count += span.is_ack as u64;
        traffic.nack_count += span.is_nack as u64;
        traffic.error_count += span.is_error as u64;
        busy += (span.end_s - span.start_s.max(busy_until)).max(0.0);
        busy_until = busy_until.max(span.end_s);
        if span.is_frame {
            traffic.total_frames += 1;
            if let Some(end) = frames_until.filter(|&end| span.start_s >= end) { gaps.add(span.start_s - end) }
            frames_until = Some(frames_until.map_or(span.end_s, |end| end.max(span.end_s)));
            frame = Some((span.end_s, false));
        }
        if span.is_error {
            if let Some((end, bad)) = &mut frame {
                if !*bad && span.start_s <= *end {
                    *bad = true;
                    bad_frames += 1;
                }
            }
        }
    }
    if busy > 0.0 { traffic.bit_rate_bps = bits as f64 / busy }
    if usable_interval(capture_duration_s) {
        traffic.byte_rate_bps = bytes as f64 / capture_duration_s;
        traffic.frame_rate_hz = traffic.total_frames as f64 / capture_duration_s;
        traffic.bus_utilization_pct = (100.0 * busy / capture_duration_s).min(100.0);
    }
    if traffic.total_frames > 0 { traffic.error_rate_pct = 100.0 * bad_frames as f64 / traffic.total_frames as f64 }
    traffic.inter_frame_gap_min_s = gaps.min();
    traffic.inter_frame_gap_avg_s = gaps.avg();
    traffic.inter_frame_gap_max_s = gaps.max();
    traffic
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f64 = 1e-8;

    #[track_caller]
    fn near(value: impl Into<Option<f64>>, expected: f64) {
        let value = value.into().expect("a value");
        assert!((value - expected).abs() <= expected.abs() * 1e-9 + 1e-18, "{value} is not {expected}");
    }

    #[test]
    fn a_square_wave_measures_exactly() {
        // 30 high and 70 low samples, starting 10 into a high; line 5, next to a busy line 4.
        let words: Vec<u16> = (0..1000).map(|i| (((i + 10) % 100 < 30) as u16) << 5 | (i as u16 & 1) << 4).collect();
        let m = measure_logic_line(&words, 5, DT).unwrap();
        near(m.period_s, 1e-6);
        near(m.frequency_hz, 1e6);
        near(m.duty_percent, 30.0);
        for width in [m.pos_width_min_s, m.pos_width_avg_s, m.pos_width_max_s] { near(width, 3e-7) }
        for width in [m.neg_width_min_s, m.neg_width_avg_s, m.neg_width_max_s] { near(width, 7e-7) }
        assert_eq!((m.rising_edges, m.falling_edges, m.state), (10, 10, LogicState::Toggling));
        near(m.high_fraction, 0.3);
        near(measure_logic_line(&words, 4, DT).unwrap().frequency_hz, 5e7);
    }

    #[test]
    fn uneven_pulses_spread() {
        let mut words = vec![0u16; 5];
        for (high, low) in [(2, 10), (4, 20), (9, 5)] {
            words.extend(vec![1; high]);
            words.extend(vec![0; low]);
        }
        let m = measure_logic_line(&words, 0, 1.0).unwrap();
        assert_eq!((m.pos_width_min_s, m.pos_width_avg_s, m.pos_width_max_s), (Some(2.0), Some(5.0), Some(9.0)));
        // The last low has no end, the first no start.
        assert_eq!((m.neg_width_min_s, m.neg_width_avg_s, m.neg_width_max_s), (Some(10.0), Some(15.0), Some(20.0)));
        assert_eq!((m.rising_edges, m.falling_edges), (3, 3));
        near(m.high_fraction, 15.0 / 55.0);
    }

    #[test]
    fn a_still_line_has_a_state_and_no_times() {
        for (word, state, high) in [(0u16, LogicState::Low, 0.0), (0x8000, LogicState::High, 1.0)] {
            let m = measure_logic_line(&[word; 9], 15, DT).unwrap();
            assert_eq!((m.state, m.high_fraction, m.rising_edges + m.falling_edges), (state, high, 0));
            assert_eq!((m.frequency_hz, m.duty_percent, m.pos_width_min_s, m.neg_width_max_s), (None, None, None, None));
        }
        // One edge makes neither a period nor a pulse.
        let m = measure_logic_line(&[0, 0, 1], 0, DT).unwrap();
        assert_eq!((m.state, m.period_s, m.pos_width_avg_s), (LogicState::Toggling, None, None));
        assert!(measure_logic_line(&[], 0, DT).is_none());
        assert!(measure_logic_line(&[1], 16, DT).is_none());
        assert!(measure_logic_line(&[1], 0, 0.0).is_none());
    }

    /// Clock on line 0 with 10 low and 10 high samples per period; data on line 1 toggles at `edges`.
    fn clocked(periods: usize, edges: &[usize]) -> Vec<u16> {
        let mut data = 0;
        (0..periods * 20).map(|i| {
            if edges.contains(&i) { data ^= 2 }
            (i % 20 >= 10) as u16 | data
        }).collect()
    }

    #[test]
    fn setup_and_hold_come_from_the_nearest_data_edges() {
        // Rising clock edges at 10, 30, 50, 70. Data moves 4 before the first, 3 after the second
        // and 2 before the third; the fourth sees no change near it.
        let words = clocked(4, &[6, 33, 48]);
        let m = measure_setup_hold(&words, 0, 1, true, 1.0).unwrap();
        assert_eq!(m.sampled_edges, 4);
        // Setups: 4 at 10, 2 at 50. Hold: 3 at 30.
        assert_eq!((m.setup_min_s, m.setup_avg_s), (Some(2.0), Some(3.0)));
        assert_eq!((m.hold_min_s, m.hold_avg_s), (Some(3.0), Some(3.0)));
        // -4, +3 and -2.
        near(m.skew_avg_s, -1.0);
        assert!(!m.is_violated(2.0, 3.0));
        assert!(m.is_violated(2.5, 0.0) && m.is_violated(0.0, 3.5));
        // Falling edges at 20, 40, 60.
        let m = measure_setup_hold(&words, 0, 1, false, 1.0).unwrap();
        assert_eq!((m.sampled_edges, m.setup_min_s, m.hold_min_s), (3, Some(7.0), Some(8.0)));
    }

    #[test]
    fn data_moving_with_the_clock_has_no_hold() {
        let m = measure_setup_hold(&clocked(3, &[10, 30]), 0, 1, true, DT).unwrap();
        near(m.hold_min_s, 0.0);
        near(m.setup_min_s, 20.0 * DT);
        // The third clock edge has only the data edge a period before it.
        near(m.skew_avg_s, -20.0 / 3.0 * DT);
        assert!(m.is_violated(0.0, DT));
        let still = measure_setup_hold(&clocked(3, &[]), 0, 1, true, DT).unwrap();
        assert_eq!((still.sampled_edges, still.setup_min_s, still.hold_min_s, still.skew_avg_s), (3, None, None, None));
        assert!(measure_setup_hold(&[], 0, 1, true, DT).is_none());
        assert!(measure_setup_hold(&[0], 0, 16, true, DT).is_none());
    }

    /// An I2C-like frame of `bytes` 9-bit bytes at 100 kbit/s, the last one refused if `nack`.
    fn frame(start_s: f64, bytes: u32, nack: bool) -> Vec<ProtocolSpan> {
        let byte = 90e-6;
        let mut spans = vec![ProtocolSpan { start_s, end_s: start_s + byte * bytes as f64, is_frame: true, ..Default::default() }];
        spans.extend((0..bytes).map(|i| {
            let refused = nack && i + 1 == bytes;
            let start_s = start_s + byte * i as f64;
            ProtocolSpan { start_s, end_s: start_s + byte, bits: 9, bytes: 1, is_ack: !refused, is_nack: refused, is_error: refused, ..Default::default() }
        }));
        spans
    }

    #[test]
    fn traffic_counts_rates_gaps_and_errors() {
        // Frames of 2, 3, 1 and 4 bytes with gaps of 100, 300 and 200 us.
        let mut spans = frame(0.0, 2, false);
        spans.extend(frame(280e-6, 3, true));
        spans.extend(frame(850e-6, 1, false));
        spans.extend(frame(1140e-6, 4, false));
        let t = measure_protocol_traffic(&spans, 2e-3);
        near(t.bit_rate_bps, 100_000.0);
        near(t.byte_rate_bps, 5000.0);
        near(t.frame_rate_hz, 2000.0);
        near(t.bus_utilization_pct, 45.0);
        assert_eq!((t.total_frames, t.ack_count, t.nack_count, t.error_count), (4, 9, 1, 1));
        near(t.error_rate_pct, 25.0);
        near(t.inter_frame_gap_min_s, 100e-6);
        near(t.inter_frame_gap_avg_s, 200e-6);
        near(t.inter_frame_gap_max_s, 300e-6);
        spans.reverse();
        let reversed = measure_protocol_traffic(&spans, 2e-3);
        assert_eq!((reversed.total_frames, reversed.error_rate_pct), (4, 25.0));
        near(reversed.bus_utilization_pct, 45.0);
    }

    #[test]
    fn overlapping_lanes_share_the_bus_time() {
        let span = |start_s, end_s| ProtocolSpan { start_s, end_s, bits: 8, bytes: 1, is_frame: true, ..Default::default() };
        let t = measure_protocol_traffic(&[span(0.0, 1.0), span(0.5, 1.5), span(2.0, 3.0)], 5.0);
        near(t.bus_utilization_pct, 50.0);
        assert_eq!((t.inter_frame_gap_min_s, t.inter_frame_gap_max_s), (Some(0.5), Some(0.5)));
        // An unusable span or capture length adds nothing.
        assert_eq!(measure_protocol_traffic(&[span(f64::NAN, 1.0), span(2.0, 1.0)], 5.0), ProtocolTraffic::default());
        let t = measure_protocol_traffic(&[span(0.0, 1.0)], 0.0);
        assert_eq!((t.byte_rate_bps, t.bus_utilization_pct, t.total_frames), (0.0, 0.0, 1));
        assert_eq!(measure_protocol_traffic(&[], 1.0), ProtocolTraffic::default());
    }
}
