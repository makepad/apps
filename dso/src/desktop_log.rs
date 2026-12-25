//! The frames the decoder found in the latest acquisitions, one line each.
use crate::{bus_decode::{Detail, Event, Protocol}, bus_record::Record, desktop_mode::Filter, protocols::Kind};
use std::{collections::VecDeque, ops::Range, sync::{Arc, Weak}};

/// The lines kept. Older ones make room for those of new acquisitions.
const LINES: usize = 512;
/// The bytes in a line.
const BYTES: usize = 16;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Line {
    pub number: u64,
    /// Seconds from the trigger of its acquisition.
    pub time: f64,
    pub protocol: Protocol,
    pub frame: &'static str,
    pub payload: String,
    pub status: &'static str,
    pub bad: bool,
}

#[derive(Default)]
pub(crate) struct Log {
    lines: VecDeque<Line>,
    seen: Weak<Record>,
    count: u64,
    /// Changes with the lines.
    pub revision: u64,
}

/// Bytes in a row on one lane read as one frame; every other event is a frame of its own.
fn frames(events: &[Event]) -> Vec<Range<usize>> {
    let plain = |e: &Event| matches!(e.kind, Kind::Data | Kind::Sample) && e.error.is_empty() && e.ack != Some(false);
    let mut out: Vec<Range<usize>> = Vec::new();
    for (i, e) in events.iter().enumerate() {
        match out.last_mut() {
            Some(r) if plain(e) && plain(&events[r.start]) && events[r.start].lane == e.lane && r.len() < BYTES => r.end = i + 1,
            _ => out.push(i..i + 1),
        }
    }
    out
}

fn line(record: &Record, events: &[Event], number: u64) -> Line {
    let e = &events[0];
    let mut payload = String::new();
    for e in events {
        if !payload.is_empty() { payload.push(' '); }
        payload.push_str(&e.value_text());
    }
    if let Some(address) = e.address() { payload.push_str(&format!("  address 0x{address:02X}")); }
    let ascii: String = events.iter().filter_map(|e| if let Detail::Ascii(c) = e.detail { Some(char::from(c)) } else { None }).collect();
    if !ascii.is_empty() { payload.push_str(&format!("  '{ascii}'")); }
    else if e.detail != Detail::None { payload.push_str(&format!("  {}", e.detail)); }
    let bad = !e.error.is_empty() || e.ack == Some(false);
    let status = if e.ack == Some(false) { "NACK" } else if !e.error.is_empty() { e.error } else { "OK" };
    let lane = record.config.protocol.spec().lane(e.lane);
    let frame = if lane.is_empty() || e.kind != Kind::Data { e.kind.name() } else { lane };
    Line { number, time: record.time(e.start), protocol: record.config.protocol, frame, payload: payload.trim().into(), status, bad }
}

impl Log {
    /// Adds the frames of a record the log has not seen.
    pub(crate) fn add(&mut self, record: &Arc<Record>) {
        if self.seen.ptr_eq(&Arc::downgrade(record)) { return; }
        self.seen = Arc::downgrade(record);
        let events = record.events();
        let frames = frames(events);
        let first = frames.len().saturating_sub(LINES);
        let start = self.count + 1;
        self.count += frames.len() as u64;
        self.revision += 1;
        for (i, range) in frames.into_iter().enumerate().skip(first) {
            if self.lines.len() == LINES { self.lines.pop_front(); }
            self.lines.push_back(line(record, &events[range], start + i as u64));
        }
    }

    pub(crate) fn lines(&self, filter: Filter) -> impl Iterator<Item = &Line> {
        self.lines.iter().filter(move |line| match filter {
            Filter::All => true,
            Filter::Bus(protocol) => line.protocol == protocol,
            Filter::Errors => line.bad,
        })
    }

    pub(crate) fn is_empty(&self) -> bool { self.lines.is_empty() }

    pub(crate) fn clear(&mut self) {
        self.lines.clear();
        self.revision += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{bus_decode::Config, bus_measure::tests::{i2c, record}};

    #[test]
    fn frames_join_bytes_and_each_record_is_logged_once() {
        let bytes: Vec<u8> = [0x78, 0x40].into_iter().chain(0..20).collect();
        let first = Arc::new(record(Config::new(Protocol::I2c), i2c(&[&bytes], true), 1e-6));
        let mut log = Log::default();
        log.add(&first);
        log.add(&first);
        let frames: Vec<_> = log.lines(Filter::All).map(|l| l.frame).collect();
        assert_eq!(frames, ["Start", "Address write", "Data", "Data", "Stop"]);
        let data: Vec<_> = log.lines(Filter::All).filter(|l| l.frame == "Data").map(|l| l.payload.split(' ').count()).collect();
        assert_eq!(data, [16, 5]);
        assert_eq!((log.lines(Filter::Errors).count(), log.lines(Filter::Bus(Protocol::Spi)).count()), (0, 0));
        // A device that does not answer stands under Errors.
        log.add(&Arc::new(record(Config::new(Protocol::I2c), i2c(&[&[0x78]], false), 1e-6)));
        assert!(log.lines(Filter::Errors).any(|l| l.status == "NACK"));
        let numbers: Vec<_> = log.lines(Filter::All).map(|l| l.number).collect();
        assert!(numbers.windows(2).all(|n| n[1] == n[0] + 1));
        for _ in 0..200 { log.add(&Arc::new(record(Config::new(Protocol::I2c), i2c(&[&bytes], true), 1e-6))); }
        assert_eq!(log.lines(Filter::All).count(), LINES);
    }
}
