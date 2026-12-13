//! Capture and decode only the newest waiting bus record. The UI thread copies
//! frame references and drains a small batch of events; decoding owns no hardware controls.
use crate::{
    bus_decode::{Config, Event, Parity, Protocol},
    bus_record::Record,
    capture::LogicSnapshot,
    record_history::Frames,
    Instrument,
};
use makepad_widgets::{
    makepad_platform::thread::{Class, TaskHandle},
    Cx,
};
use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};

const EVENTS_PER_TICK: usize = 256;
const RECENT_KEYS: usize = 64;

pub struct Batch {
    pub session: Option<Instant>,
    pub hardware: u64,
    /// Local receipt/observation on the host, never the hardware trigger time.
    pub observed_at: Instant,
    /// Instrument-relative receipt if a timed analog frame in this acquisition supplied it.
    pub source_elapsed_ns: Option<u64>,
    pub config: Config,
    pub source: &'static str,
    pub t0: f64,
    pub dt: f64,
    pub first_event: usize,
    pub total_events: usize,
    pub events: Vec<Event>,
}

impl Batch {
    pub fn time(&self, index: usize) -> f64 {
        self.t0 + index as f64 * self.dt
    }

    pub fn input_label(&self) -> String {
        let roles = match self.config.protocol {
            Protocol::I2c => &["SDA", "SCL"][..],
            Protocol::Spi => &["Data", "Clock", "CS"][..],
            Protocol::Uart => &["RX"][..],
        };
        roles
            .iter()
            .zip(self.config.lines)
            .map(|(role, n)| {
                if self.config.analog {
                    format!("{role} CH{}", n + 1)
                } else {
                    format!("{role} D{n}")
                }
            })
            .collect::<Vec<_>>()
            .join(" · ")
    }

    pub fn settings_label(&self) -> String {
        let c = self.config;
        let mut settings = match c.protocol {
            Protocol::I2c => String::new(),
            Protocol::Spi => format!(
                "Mode {} · CS {}",
                c.spi_mode,
                if c.cs_high { "high" } else { "low" }
            ),
            Protocol::Uart => format!(
                "{} baud · {}{}{} · idle {}",
                c.baud,
                c.bits,
                match c.parity {
                    Parity::None => "N",
                    Parity::Even => "E",
                    Parity::Odd => "O",
                },
                c.stops,
                if c.invert { "low" } else { "high" }
            ),
        };
        if c.analog {
            if !settings.is_empty() {
                settings.push_str(" · ");
            }
            settings.push_str(&format!("{} V threshold", c.threshold));
        }
        settings
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Axis {
    hardware: u64,
    samples: usize,
    dt: u64,
    t0: u64,
    raw: bool,
    clipped: bool,
}

impl Axis {
    fn new(hardware: u64, samples: usize, dt: f64, t0: f64, raw: bool, clipped: bool) -> Self {
        Self {
            hardware,
            samples,
            dt: dt.to_bits(),
            t0: t0.to_bits(),
            raw,
            clipped,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Key {
    session: Option<Instant>,
    config: Config,
    axes: [Option<Axis>; 3],
    digital_mask: u16,
}

struct Input {
    key: Key,
    session: Option<Instant>,
    frames: Frames,
    logic: Arc<LogicSnapshot>,
    observed_at: Instant,
    source_elapsed_ns: Option<u64>,
}

impl Input {
    fn new(
        config: Config,
        session: Option<Instant>,
        frames: Frames,
        logic: Arc<LogicSnapshot>,
        now: Instant,
    ) -> Result<Self, &'static str> {
        let mut axes = [None; 3];
        let mut mask = 0;
        let mut observed_at = None;
        let mut source_elapsed_ns = None;
        if config.analog {
            for (slot, &line) in config.lines[..config.protocol.roles()].iter().enumerate() {
                let f = frames
                    .get(usize::from(line))
                    .and_then(Option::as_deref)
                    .ok_or("Waiting for selected analog inputs")?;
                if session.is_some_and(|start| f.received_at < start) {
                    return Err("Waiting for current session");
                }
                let raw = f.timed_samples != Some(true);
                let (n, dt, t0) = if raw {
                    f.phase_raw
                        .as_ref()
                        .map_or((0, f.x_increment, f.x_origin), |r| {
                            (r.samples.len(), r.x_increment, r.x_origin)
                        })
                } else {
                    (f.samples.len(), f.x_increment, f.x_origin)
                };
                axes[slot] = Some(Axis::new(f.hardware_frames, n, dt, t0, raw, f.clipped));
                observed_at.get_or_insert(f.received_at);
                source_elapsed_ns = source_elapsed_ns.or(f.source_elapsed_ns);
            }
        } else {
            if logic.enabled != Some(true) {
                return Err("Waiting for enabled digital capture");
            }
            if logic.probe == Some(false) {
                return Err("Digital probe disconnected");
            }
            let trace = logic
                .trace
                .as_deref()
                .ok_or("Waiting for digital samples")?;
            let wanted = config.lines[..config.protocol.roles()]
                .iter()
                .fold(0u16, |bits, &n| {
                    bits | 1u16.checked_shl(u32::from(n)).unwrap_or(0)
                });
            mask = logic.lines & wanted;
            axes[0] = Some(Axis::new(
                trace.hardware_frames,
                trace.words.len(),
                trace.x_increment,
                trace.x_origin,
                false,
                false,
            ));
            if let Some(f) = frames.iter().flatten().find(|f| {
                f.hardware_frames == trace.hardware_frames
                    && session.is_none_or(|start| f.received_at >= start)
            }) {
                observed_at = Some(f.received_at);
                source_elapsed_ns = f.source_elapsed_ns;
            }
        }
        Ok(Self {
            key: Key {
                session,
                config,
                axes,
                digital_mask: mask,
            },
            session,
            frames,
            logic,
            observed_at: observed_at.unwrap_or(now),
            source_elapsed_ns,
        })
    }

    fn decode(self) -> Result<Output, String> {
        let r = Record::capture(self.key.config, self.frames, self.logic)?;
        let batch = Batch {
            session: self.session,
            hardware: r.hardware,
            config: r.config,
            source: r.source,
            t0: r.t0,
            dt: r.dt,
            observed_at: self.observed_at,
            source_elapsed_ns: self.source_elapsed_ns,
            first_event: 0,
            total_events: r.events.len(),
            events: Vec::new(),
        };
        Ok(Output {
            batch,
            events: r.events.into_iter(),
        })
    }
}

struct Output {
    batch: Batch,
    events: std::vec::IntoIter<Event>,
}
impl Output {
    fn next(&mut self) -> Option<Batch> {
        if self.events.len() == 0 {
            return None;
        }
        let b = &self.batch;
        Some(Batch {
            session: b.session,
            hardware: b.hardware,
            config: b.config,
            source: b.source,
            t0: b.t0,
            dt: b.dt,
            observed_at: b.observed_at,
            source_elapsed_ns: b.source_elapsed_ns,
            total_events: b.total_events,
            first_event: b.total_events - self.events.len(),
            events: self.events.by_ref().take(EVENTS_PER_TICK).collect(),
        })
    }
}

// DSO4 logic blocks and analog frames travel independently. Join them by
// acquisition and session, even if another frame has already reached the UI.
#[derive(Clone, Copy)]
struct Receipt {
    session: Option<Instant>,
    hardware: u64,
    observed: Instant,
    elapsed_ns: Option<u64>,
}
#[derive(Default)]
struct Receipts(VecDeque<Receipt>);

impl Receipts {
    fn observe(&mut self, session: Option<Instant>, frames: &Frames) {
        for f in frames.iter().flatten() {
            if session.is_some_and(|s| f.received_at < s) {
                continue;
            }
            if let Some(prior) = self
                .0
                .iter_mut()
                .rev()
                .find(|r| r.session == session && r.hardware == f.hardware_frames)
            {
                // A repeated transfer has a later receipt. Keep the first observation.
                prior.elapsed_ns = prior.elapsed_ns.or(f.source_elapsed_ns);
                continue;
            }
            if self.0.len() == RECENT_KEYS {
                self.0.pop_front();
            }
            self.0.push_back(Receipt {
                session,
                hardware: f.hardware_frames,
                observed: f.received_at,
                elapsed_ns: f.source_elapsed_ns,
            });
        }
    }

    fn ready(&self, out: &mut Output, now: Instant) -> bool {
        let b = &mut out.batch;
        if b.source != "digital" || out.events.len() != b.total_events {
            return true;
        }
        // Latch the stamp before emitting the first chunk. Every row of one
        // acquisition must keep its original timestamp, including across ticks.
        if let Some(r) = self
            .0
            .iter()
            .rev()
            .find(|r| r.session == b.session && r.hardware == b.hardware)
        {
            b.observed_at = r.observed;
            b.source_elapsed_ns = r.elapsed_ns.or(b.source_elapsed_ns);
            return true;
        }
        // When a publisher sends the logic block first, give the matching
        // analog frame a short opportunity to arrive. Digital-only sources
        // and legacy senders keep their honest local receipt immediately.
        let awaiting_analog = self
            .0
            .iter()
            .rev()
            .find(|r| r.session == b.session)
            .is_some_and(|r| r.elapsed_ns.is_some() && r.hardware < b.hardware);
        !awaiting_analog
            || now.saturating_duration_since(b.observed_at) >= Duration::from_millis(100)
    }
}

#[derive(Default)]
pub struct Collector {
    pub status: String,
    /// Distinct observed records superseded before decode; transport gaps are unknown.
    pub skipped_records: u64,
    pub unsupported_records: u64,
    generation: u64,
    seen: VecDeque<Key>,
    receipts: Receipts,
    pending: Option<Input>,
    task: Option<(u64, Key, TaskHandle<Result<Output, String>>)>,
    output: Option<Output>,
}

impl Collector {
    fn note(&mut self, text: &str) {
        if self.status != text {
            self.status.clear();
            self.status.push_str(text);
        }
    }

    fn invalidate(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        if let Some((_, _, task)) = &self.task {
            task.cancel();
        }
        // Keep the handle until its worker actually completes so rapid resets
        // cannot enqueue simultaneous large decodes.
        self.pending = None;
        self.output = None;
    }

    /// After Stop, already accepted work can still be drained with poll(cx, false).
    pub fn draining(&self) -> bool {
        self.pending.is_some() || self.task.is_some() || self.output.is_some()
    }

    pub fn reset(&mut self) {
        self.invalidate();
        self.seen.clear();
        self.receipts.0.clear();
        self.skipped_records = 0;
        self.unsupported_records = 0;
        self.status.clear();
    }

    fn offer(&mut self, input: Input) {
        let key = input.key;
        if self.seen.contains(&key)
            || self.pending.as_ref().is_some_and(|p| p.key == key)
            || self
                .task
                .as_ref()
                .is_some_and(|(g, k, _)| *g == self.generation && *k == key)
        {
            return;
        }
        if self.pending.replace(input).is_some() {
            self.skipped_records += 1;
        }
    }

    fn finish(&mut self) {
        let Some((generation, key, task)) = &mut self.task else {
            return;
        };
        let Some(done) = task.try_take() else {
            return;
        };
        let (generation, key) = (*generation, *key);
        self.task = None;
        if generation != self.generation {
            return;
        }
        if self.seen.len() == RECENT_KEYS {
            self.seen.pop_front();
        }
        self.seen.push_back(key);
        match done.map_err(|e| e.to_string()).and_then(|r| r) {
            Ok(out) => {
                self.status = format!(
                    "{} · record {} · {} events",
                    out.batch.config.protocol.name(),
                    out.batch.hardware,
                    out.batch.total_events
                );
                self.output = Some(out);
            }
            Err(error) => {
                self.unsupported_records += 1;
                self.status = error;
            }
        }
    }

    pub fn poll(&mut self, cx: &mut Cx, recording: bool) -> Option<Batch> {
        let instrument = cx.get_global::<Instrument>();
        let config = instrument.bus.config;
        instrument.bus_log_watch = recording && !config.analog;
        self.finish();
        if recording || self.draining() {
            if let Some(capture) = &instrument.capture {
                let session = capture.session_started();
                let frames = instrument.channel_frames();
                self.receipts.observe(session, &frames);
                if recording {
                    match Input::new(config, session, frames, capture.logic(), Instant::now()) {
                        Ok(input) => self.offer(input),
                        Err(reason) => self.note(reason),
                    }
                }
            } else if recording {
                self.note("Waiting for acquisition");
            }
        }
        let batch = self.output.as_mut().and_then(|out| {
            if self.receipts.ready(out, Instant::now()) {
                out.next()
            } else {
                None
            }
        });
        if self
            .output
            .as_ref()
            .is_some_and(|out| out.events.len() == 0)
        {
            self.output = None;
        }
        if self.output.is_none() && self.task.is_none() {
            if let Some(input) = self.pending.take() {
                let key = input.key;
                match cx
                    .task_pool()
                    .submit(Class::Background, move || input.decode())
                {
                    Ok(task) => self.task = Some((self.generation, key, task)),
                    Err(e) => {
                        self.status = e.to_string();
                    }
                }
            }
        }
        batch
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{bus_decode::Kind, capture::LogicTrace, Channel};

    fn digital(config: Config, states: &[u8], id: u64, analog_id: u64, dt: f64) -> Input {
        let now = Instant::now();
        let mut frame = crate::plot::test_waveform(analog_id);
        frame.channel = Channel::Ch1;
        frame.received_at = now;
        frame.source_elapsed_ns = Some(98_765_432);
        let words = states
            .iter()
            .map(|&levels| {
                config.lines[..config.protocol.roles()]
                    .iter()
                    .enumerate()
                    .fold(0u16, |word, (role, &n)| {
                        word | (u16::from((levels >> role) & 1) << n)
                    })
            })
            .collect();
        let trace = LogicTrace {
            words,
            hardware_frames: id,
            x_increment: dt,
            x_origin: -45.25e-6,
        };
        let capture = LogicSnapshot {
            enabled: Some(true),
            probe: Some(true),
            lines: u16::MAX,
            trace: Some(Arc::new(trace)),
            ..Default::default()
        };
        Input::new(
            config,
            None,
            [Some(Arc::new(frame)), None, None, None],
            Arc::new(capture),
            now,
        )
        .unwrap()
    }

    #[test]
    fn i2c_and_spi_log_same_record_times_addresses_bytes_and_explicit_nack() {
        let mut bits = vec![3, 2];
        for (byte, ack) in [(0xA2u8, 0), (0xD6, 1)] {
            for b in (0..8).rev().map(|i| (byte >> i) & 1).chain([ack]) {
                bits.extend([b, b | 2, b]);
            }
        }
        bits.extend([0, 2, 3]);
        let c = Config {
            lines: [15, 8, 0],
            ..Default::default()
        };
        let mut out = digital(c, &bits, 31, 31, 0.25e-6).decode().unwrap();
        let batch = out.next().unwrap();
        assert_eq!(
            (batch.hardware, batch.source_elapsed_ns, batch.input_label()),
            (31, Some(98_765_432), "SDA D15 · SCL D8".into())
        );
        assert_eq!(batch.events[0].kind, Kind::Start);
        assert!((batch.time(batch.events[0].start) + 45e-6).abs() < 1e-15);
        assert_eq!(
            (
                batch.events[1].kind,
                batch.events[1].value,
                batch.events[1].ack
            ),
            (Kind::AddressWrite, Some(0xA2), Some(true))
        );
        assert_eq!(
            (
                batch.events[2].value,
                batch.events[2].ack,
                batch.events[2].error
            ),
            (Some(0xD6), Some(false), "not acknowledged")
        );
        assert_eq!(batch.events.last().unwrap().kind, Kind::Stop);
        assert!(out.next().is_none());

        let c = Config {
            protocol: Protocol::Spi,
            lines: [3, 12, 7],
            spi_mode: 3,
            ..Default::default()
        };
        let mut spi = vec![6, 2]; // Idle high, active-low select, sample trailing rising edge.
        for b in (0..8).rev().map(|n| (0x96u8 >> n) & 1) {
            spi.extend([2 | (b ^ 1), b ^ 1, b, 2 | b]);
        }
        spi.push(6);
        let batch = digital(c, &spi, 32, 33, 2e-7)
            .decode()
            .unwrap()
            .next()
            .unwrap();
        assert_eq!(
            (
                batch.events[0].value,
                batch.events[0].error,
                batch.source_elapsed_ns
            ),
            (Some(0x96), "", None)
        );
        assert_eq!(batch.settings_label(), "Mode 3 · CS low");
    }

    #[test]
    fn uart_analog_log_retains_bad_byte_rejects_clipping_and_envelope() {
        let mut level = vec![1; 8];
        for bit in [0, 1, 0, 1, 0, 0, 1, 0, 1, 1, 0] {
            level.extend([bit; 8]);
        }
        let c = Config {
            analog: true,
            lines: [1, 0, 2],
            protocol: Protocol::Uart,
            baud: 1000,
            parity: Parity::Even,
            ..Default::default()
        };
        let make = |timed, clipped| {
            let mut f = crate::plot::test_waveform(42);
            f.samples = level
                .iter()
                .map(|&v| if v == 1 { 3.2 } else { -0.2 })
                .collect();
            f.timed_samples = timed;
            f.clipped = clipped;
            f.x_increment = 0.000125;
            f.x_origin = -0.003;
            f.source_elapsed_ns = Some(1_234_567_890);
            Input::new(
                c,
                None,
                [None, Some(Arc::new(f)), None, None],
                Default::default(),
                Instant::now(),
            )
            .unwrap()
        };
        let batch = make(Some(true), false).decode().unwrap().next().unwrap();
        assert_eq!(
            (batch.events[0].value, batch.events[0].error),
            (Some(0xA5), "parity + framing")
        );
        assert_eq!(
            (batch.source, batch.source_elapsed_ns, batch.input_label()),
            ("display", Some(1_234_567_890), "RX CH2".into())
        );
        assert!((batch.time(batch.events[0].start) + 0.002).abs() < 1e-15);
        assert!(make(Some(true), true).decode().is_err());
        assert!(make(Some(false), false).decode().is_err());
        assert!(make(None, false).decode().is_err());
    }

    #[test]
    fn digital_clock_only_joins_matching_session_and_acquisition_before_first_chunk() {
        let mut receipts = Receipts::default();
        let past = Instant::now() - Duration::from_secs(2);
        let current = Some(past + Duration::from_secs(1));
        let bits = [3, 2, 0, 2, 3];
        let mut a = digital(Config::default(), &bits, 42, 41, 2e-6);
        a.session = current;
        let previous = a.frames.clone();
        receipts.observe(current, &previous);
        let mut out = a.decode().unwrap();
        let now = out.batch.observed_at;
        assert!(!receipts.ready(&mut out, now));
        assert!(receipts.ready(&mut out, now + Duration::from_millis(101)));
        assert_eq!(out.batch.source_elapsed_ns, None);

        let matching = digital(Config::default(), &bits, 42, 42, 2e-6);
        receipts.observe(Some(past), &matching.frames);
        assert!(!receipts.ready(&mut out, now));
        assert_eq!(out.batch.source_elapsed_ns, None);
        receipts.observe(current, &matching.frames);
        receipts.observe(current, &previous); // Older packet cannot replace match.
        assert!(receipts.ready(&mut out, now));
        let b = out.next().unwrap();
        assert_eq!(b.source_elapsed_ns, Some(98_765_432));
        assert_eq!(
            b.observed_at,
            matching.frames[0].as_ref().unwrap().received_at
        );
    }

    #[test]
    fn bounded_chunks_preserve_every_edge_and_do_not_repeat_held_records() {
        let c = Config::default();
        let states: Vec<_> = (0..1500).map(|i| if i % 2 == 0 { 3 } else { 2 }).collect();
        let input = |id| digital(c, &states, id, id, 1e-6);
        let mut collector = Collector::default();
        collector.offer(input(4));
        collector.offer(input(4));
        collector.offer(input(7));
        assert_eq!(collector.skipped_records, 1);
        let current = collector.pending.take().unwrap();
        let key = current.key;
        let mut out = current.decode().unwrap();
        let expected = out.batch.total_events;
        let mut found = 0;
        while let Some(batch) = out.next() {
            assert!(batch.events.len() <= EVENTS_PER_TICK);
            assert_eq!(batch.first_event, found);
            found += batch.events.len();
        }
        assert!(expected > 4 * EVENTS_PER_TICK && found == expected);
        collector.seen.push_back(key);
        collector.offer(input(7));
        assert!(collector.pending.is_none());
        collector.reset();
        collector.offer(input(7));
        assert!(collector.pending.is_some());
    }
}
