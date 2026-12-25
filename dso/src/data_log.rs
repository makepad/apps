//! One local log per viewer. The capture worker observes each channel before
//! the display mailbox coalesces frames. UI redraws only read stored rows.
use crate::{
    bus_decode::{Event, Protocol},
    bus_log::Batch,
    protocols::Kind,
    capture::{Frame, Snapshot},
};
use std::{
    fs,
    io::{self, Write},
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

const MAX_ROWS: usize = 200_000;
static BOOK: OnceLock<Mutex<Book>> = OnceLock::new();
pub fn book() -> &'static Mutex<Book> {
    BOOK.get_or_init(Default::default)
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Measurements,
    Events,
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Framing,
    Errors,
}
impl Filter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All events",
            Self::Framing => "Framing",
            Self::Errors => "Errors",
        }
    }
}

const MEASURE: &[&str] = &[
    "Acq. time (s)",
    "Record",
    "Channel",
    "DC (V)",
    "Mean (V)",
    "RMS (V)",
    "Min (V)",
    "Max (V)",
    "Vpp (V)",
    "Quality",
    "Clock",
    "Session",
];
const BUS: &[&str] = &[
    "Acq. time (s)",
    "Record",
    "Protocol",
    "Event",
    "Direction",
    "Address",
    "Value",
    "ACK",
    "Error",
    "Start (s)",
    "End (s)",
    "Inputs",
    "Clock",
    "Session",
    "First sample",
    "Last sample",
    "Decoder settings",
];
impl Tab {
    pub fn headers(self) -> &'static [&'static str] {
        match self {
            Self::Measurements => MEASURE,
            Self::Events => BUS,
        }
    }
}

#[derive(Clone, Copy)]
struct Stamp {
    ns: Option<u64>,
    publisher: bool,
    session: usize,
    record: u64,
}
impl Stamp {
    fn seconds(self) -> String {
        self.ns
            .map(|n| format!("{}.{:09}", n / 1_000_000_000, n % 1_000_000_000))
            .unwrap_or_else(|| "Unavailable".into())
    }
    fn clock(self) -> &'static str {
        if self.publisher {
            "Scope elapsed"
        } else {
            "Session receipt"
        }
    }
}

pub enum Row {
    Measurements(Measurement),
    Bus(BusRow),
}
pub struct Measurement {
    stamp: Stamp,
    channel: u8,
    values: [f64; 6],
    clipped: bool,
    quality: &'static str,
}
struct BusRecord {
    stamp: Stamp,
    protocol: Protocol,
    inputs: String,
    settings: String,
}
pub struct BusRow {
    record: Arc<BusRecord>,
    event: Event,
    start: f64,
    end: f64,
    address: Option<u64>,
    direction: &'static str,
}
impl Row {
    pub fn display_cell(&self, col: usize) -> String {
        // Keep calibrated CSV precision while fitting scientific values in a grid column.
        let value = match self {
            Row::Measurements(m) if (3..=8).contains(&col) && !m.clipped => Some(m.values[col - 3]),
            Row::Bus(b) if col == 9 => Some(b.start),
            Row::Bus(b) if col == 10 => Some(b.end),
            _ => None,
        };
        if let Some(v) = value.filter(|v| v.is_finite()) {
            if v != 0. && (v.abs() < 1e-4 || v.abs() >= 1e7) {
                return format!("{v:.5e}");
            }
            return format!("{v:.6}")
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_owned();
        }
        self.cell(col)
    }
    pub fn cell(&self, col: usize) -> String {
        match self {
            Self::Measurements(m) => match col {
                0 => m.stamp.seconds(),
                1 => m.stamp.record.to_string(),
                2 => format!("CH{}", m.channel),
                3..=8 if m.clipped => "Clipped".into(),
                3..=8 => {
                    let v = m.values[col - 3];
                    if v.is_finite() {
                        v.to_string()
                    } else {
                        "Unavailable".into()
                    }
                }
                9 => m.quality.into(),
                10 => m.stamp.clock().into(),
                11 => m.stamp.session.to_string(),
                _ => String::new(),
            },
            Self::Bus(b) => match col {
                0 => b.record.stamp.seconds(),
                1 => b.record.stamp.record.to_string(),
                2 => b.record.protocol.name().into(),
                3 => b.event.kind.name().into(),
                // A bus with parallel streams names the one the event came from.
                4 => match b.record.protocol.spec().lane(b.event.lane) {
                    "" => b.direction.into(),
                    lane => lane.into(),
                },
                5 => b.address.map(|v| format!("0x{v:02X}")).unwrap_or_default(),
                6 => format!("{} {}", b.event.value_text(), b.event.detail).trim().to_owned(),
                7 => b
                    .event
                    .ack
                    .map(|a| if a { "ACK" } else { "NACK" })
                    .unwrap_or("")
                    .into(),
                8 => b.event.error.into(),
                9 => b.start.to_string(),
                10 => b.end.to_string(),
                11 => b.record.inputs.clone(),
                12 => b.record.stamp.clock().into(),
                13 => b.record.stamp.session.to_string(),
                14 => b.event.start.to_string(),
                15 => b.event.end.to_string(),
                16 => b.record.settings.clone(),
                _ => String::new(),
            },
        }
    }
}

#[derive(Default)]
pub struct Book {
    pub recording: bool,
    pub limit: String,
    sessions: Vec<Option<Instant>>,
    last: [Option<(usize, u64)>; 4],
    measurements: Vec<Arc<Row>>,
    events: Vec<Arc<Row>>,
    errors: Vec<usize>,
    framing: Vec<usize>,
}
impl Book {
    fn stamp(
        &mut self,
        session: Option<Instant>,
        record: u64,
        observed: Instant,
        source: Option<u64>,
    ) -> Stamp {
        let index = self
            .sessions
            .iter()
            .rposition(|s| *s == session)
            .unwrap_or_else(|| {
                self.sessions.push(session);
                self.sessions.len() - 1
            });
        let local = || {
            session
                .and_then(|s| observed.checked_duration_since(s))
                .and_then(|d| u64::try_from(d.as_nanos()).ok())
        };
        Stamp {
            ns: source.or_else(local),
            publisher: source.is_some(),
            session: index + 1,
            record,
        }
    }
    fn reserve_record(&mut self, n: usize, record: u64) -> bool {
        if self.measurements.len() + self.events.len() + n <= MAX_ROWS {
            return true;
        }
        self.recording = false;
        self.limit = format!("Stopped at the {MAX_ROWS}-row limit. Record {record} did not fit. Save and clear to continue.");
        false
    }
    pub fn start(&mut self, capture: Option<&crate::Capture>) {
        self.recording = true;
        if let Some(capture) = capture {
            let session = capture.session_started();
            let latest = capture.latest();
            let frames = std::array::from_fn(|i| {
                latest.frames[i]
                    .as_ref()
                    .filter(|f| {
                        f.received_at.elapsed() < std::time::Duration::from_secs(3)
                            && session.is_none_or(|start| f.received_at >= start)
                    })
                    .cloned()
            });
            self.observe(&frames, session);
        }
    }
    fn observe(&mut self, frames: &[Option<Arc<Frame>>; 4], session: Option<Instant>) {
        if !self.recording {
            return;
        }
        let Some(first) = frames.iter().flatten().next() else {
            return;
        };
        let first_stamp = self.stamp(
            session,
            first.hardware_frames,
            first.received_at,
            first.source_elapsed_ns,
        );
        let new = |f: &Frame| {
            self.last[f.channel.index()] != Some((first_stamp.session, f.hardware_frames))
        };
        let n = frames.iter().flatten().filter(|f| new(f)).count();
        if n == 0 || !self.reserve_record(n, first.hardware_frames) {
            return;
        }
        for f in frames.iter().flatten() {
            let slot = &mut self.last[f.channel.index()];
            let key = Some((first_stamp.session, f.hardware_frames));
            if *slot == key {
                continue;
            }
            *slot = key;
            let stamp = self.stamp(
                session,
                f.hardware_frames,
                f.received_at,
                f.source_elapsed_ns,
            );
            let (mut mean, mut rms) = (f64::NAN, f64::NAN);
            let quality = if f.clipped {
                "Clipped"
            } else if f.timed_samples == Some(true) {
                mean = f.mean_volts;
                rms = f.rms_volts;
                "Timed samples"
            } else if let Some(raw) = f.phase_raw.as_ref().filter(|r| !r.samples.is_empty()) {
                let (sum, squares) = raw
                    .samples
                    .iter()
                    .map(|x| f64::from(*x))
                    .fold((0., 0.), |(s, q), v| (s + v, q + v * v));
                let n = raw.samples.len() as f64;
                mean = sum / n;
                rms = (squares / n).sqrt();
                "RAW mean/RMS"
            } else if f.timed_samples == Some(false) {
                "Peak envelope"
            } else {
                "Timing unavailable"
            };
            self.measurements
                .push(Arc::new(Row::Measurements(Measurement {
                    stamp,
                    channel: f.channel.number(),
                    clipped: f.clipped,
                    quality,
                    values: [
                        f.dc_volts,
                        mean,
                        rms,
                        f.min_volts,
                        f.max_volts,
                        f.max_volts - f.min_volts,
                    ],
                })));
        }
    }
    pub fn append(&mut self, batch: Batch) {
        if !self.limit.is_empty() || !self.reserve_record(batch.events.len(), batch.hardware) {
            return;
        }
        let stamp = self.stamp(
            batch.session,
            batch.hardware,
            batch.observed_at,
            batch.source_elapsed_ns,
        );
        let config = batch.config;
        let input = format!("{} · {}", batch.source, config.input_label());
        let settings = config.settings_label();
        let record = Arc::new(BusRecord {
            stamp,
            protocol: config.protocol,
            inputs: input,
            settings,
        });
        let (mut address, mut direction) = (None, "");
        for &event in &batch.events {
            match event.kind {
                Kind::Start | Kind::Restart => {
                    address = None;
                    direction = "";
                }
                Kind::AddressRead | Kind::AddressWrite => {
                    address = event.address();
                    direction = if event.kind == Kind::AddressRead {
                        "Read"
                    } else {
                        "Write"
                    };
                }
                _ => {}
            }
            let index = self.events.len();
            if !event.error.is_empty() {
                self.errors.push(index);
            }
            if matches!(
                event.kind,
                Kind::Start | Kind::Restart | Kind::Stop | Kind::Partial
            ) || event.error.contains("framing")
            {
                self.framing.push(index);
            }
            self.events.push(Arc::new(Row::Bus(BusRow {
                record: record.clone(),
                event,
                start: batch.time(event.start),
                end: batch.time(event.end),
                address,
                direction,
            })));
            if event.kind == Kind::Stop {
                address = None;
                direction = "";
            }
        }
    }
    pub fn count(&self, tab: Tab, filter: Filter) -> usize {
        match (tab, filter) {
            (Tab::Measurements, _) => self.measurements.len(),
            (_, Filter::All) => self.events.len(),
            (_, Filter::Errors) => self.errors.len(),
            (_, Filter::Framing) => self.framing.len(),
        }
    }
    pub fn row(&self, tab: Tab, filter: Filter, i: usize) -> Option<&Arc<Row>> {
        match (tab, filter) {
            (Tab::Measurements, _) => self.measurements.get(i),
            (_, Filter::All) => self.events.get(i),
            (_, Filter::Errors) => self.errors.get(i).and_then(|&j| self.events.get(j)),
            (_, Filter::Framing) => self.framing.get(i).and_then(|&j| self.events.get(j)),
        }
    }
    pub fn snapshot(&self, tab: Tab, filter: Filter) -> Vec<Arc<Row>> {
        (0..self.count(tab, filter))
            .filter_map(|i| self.row(tab, filter, i).cloned())
            .collect()
    }
}

pub fn observe(snapshot: &Snapshot, session: &Mutex<Option<Instant>>) {
    if let Some(book) = BOOK.get() {
        let session = *session.lock().unwrap();
        book.lock().unwrap().observe(&snapshot.frames, session);
    }
}

pub fn export(rows: Vec<Arc<Row>>, tab: Tab, filter: Filter) -> io::Result<PathBuf> {
    let dir = crate::capture_directory("Documents")?;
    fs::create_dir_all(&dir)?;
    let title = match tab {
        Tab::Measurements => "measurements",
        Tab::Events => match filter {
            Filter::All => "bus-events",
            Filter::Framing => "bus-framing",
            Filter::Errors => "bus-errors",
        },
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let path = dir.join(format!("{title}-{}-{now}.csv", std::process::id()));
    crate::event_exchange::atomic_csv(&path, |out| {
        out.write_all(b"\xEF\xBB\xBF")?;
        writeln_crlf(out, tab.headers().iter().map(|s| s.to_string()))?;
        for row in rows {
            writeln_crlf(out, (0..tab.headers().len()).map(|c| row.cell(c)))?;
        }
        Ok(())
    })?;
    Ok(path)
}
fn writeln_crlf(out: &mut impl Write, cells: impl Iterator<Item = String>) -> io::Result<()> {
    for (i, cell) in cells.enumerate() {
        if i > 0 {
            out.write_all(b",")?;
        }
        if cell.contains([',', '"', '\r', '\n']) {
            write!(out, "\"{}\"", cell.replace('"', "\"\""))?;
        } else {
            out.write_all(cell.as_bytes())?;
        }
    }
    out.write_all(b"\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::Channel;
    fn held(channel: Channel, id: u64) -> Arc<Frame> {
        let mut f = crate::plot::test_waveform(id);
        f.channel = channel;
        f.source_elapsed_ns = Some(250_000_003);
        Arc::new(f)
    }

    #[test]
    fn held_acquisitions_are_unique_per_channel_and_session_and_keep_explicit_missing_values() {
        let mut b = Book::default();
        let session = Some(Instant::now());
        let frames = [
            Some(held(Channel::Ch1, 8)),
            Some(held(Channel::Ch2, 8)),
            None,
            None,
        ];
        b.recording = true;
        b.observe(&frames, session);
        b.observe(&frames, session);
        assert_eq!(b.measurements.len(), 2);
        assert_eq!(b.measurements[0].cell(0), "0.250000003");
        assert_eq!(b.measurements[0].cell(4), "Unavailable");
        assert_eq!(b.measurements[0].cell(9), "Timing unavailable");
        b.recording = false;
        b.observe(&[Some(held(Channel::Ch1, 9)), None, None, None], session);
        assert_eq!(b.measurements.len(), 2);
        b.recording = true;
        b.observe(&frames, session);
        assert_eq!(b.measurements.len(), 2);
        b.observe(
            &frames,
            session.map(|t| t + std::time::Duration::from_secs(2)),
        );
        assert_eq!(b.measurements.len(), 4);
        assert_eq!(b.measurements[3].cell(11), "2");
    }

    #[test]
    fn a_full_log_stops_before_adding_any_channel_of_the_next_record() {
        let mut b = Book::default();
        b.recording = true;
        b.observe(&[Some(held(Channel::Ch1, 1)), None, None, None], None);
        b.measurements
            .resize(MAX_ROWS - 1, b.measurements[0].clone());
        let frames = [
            Some(held(Channel::Ch1, 2)),
            Some(held(Channel::Ch2, 2)),
            None,
            None,
        ];
        b.observe(&frames, None);
        assert!(!b.recording);
        assert!(b.limit.contains("Record 2"));
        assert_eq!(b.measurements.len(), MAX_ROWS - 1);
        b.observe(&frames, None);
        assert_eq!(b.measurements.len(), MAX_ROWS - 1);
    }

    #[test]
    fn csv_preserves_unicode_quotes_commas_and_record_boundaries() {
        let mut raw = Vec::new();
        writeln_crlf(
            &mut raw,
            ["D15, D8", "3.3 V", "parity \"error\"", "a\nb", "µs"]
                .into_iter()
                .map(String::from),
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(raw).unwrap(),
            "\"D15, D8\",3.3 V,\"parity \"\"error\"\"\",\"a\nb\",µs\r\n"
        );
    }
}
