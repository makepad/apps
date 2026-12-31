//! Puts USB packets and captures on one time axis, whose zero is the trigger of the capture.
#![forbid(unsafe_code)]
use crate::host::Instant;
use std::{collections::VecDeque, fmt::{self, Display}, sync::OnceLock};

/// The clock starts above zero, so an instant from before its first use still has a number.
const START_NS: u64 = 1 << 40;

/// This process's monotonic clock in nanoseconds: the one simulated packets and the captures
/// beside them share. On the scope both come from the system's counter instead.
pub fn now_ns() -> u64 {
    ns_at(Instant::now())
}
pub fn ns_at(at: Instant) -> u64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    let epoch = *EPOCH.get_or_init(Instant::now);
    match at.checked_duration_since(epoch) {
        Some(after) => START_NS + after.as_nanos() as u64,
        None => START_NS.saturating_sub(epoch.saturating_duration_since(at).as_nanos() as u64),
    }
}

/// `to - from` in seconds, either way round.
pub fn seconds_between(from: u64, to: u64) -> f64 {
    to.wrapping_sub(from) as i64 as f64 * 1e-9
}

/// When a capture triggered, on the clock of the packets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TriggerClock {
    pub trigger_ns: u64,
    /// The packet that made the capture trigger, where one did.
    pub usb_ns: Option<u64>,
}
impl TriggerClock {
    /// `None` for a capture without a trigger time. The source answers 0 for "none".
    pub fn new(trigger_ns: u64, usb_ns: u64) -> Option<Self> {
        (trigger_ns != 0).then_some(Self { trigger_ns, usb_ns: (usb_ns != 0).then_some(usb_ns) })
    }
    /// Where a packet lies on the time axis of the capture, in seconds.
    pub fn time_of(&self, packet_ns: u64) -> f64 {
        seconds_between(self.trigger_ns, packet_ns)
    }
    /// How long after its packet the capture triggered.
    pub fn skew(&self) -> Option<f64> {
        self.usb_ns.map(|usb| seconds_between(usb, self.trigger_ns))
    }
}

/// The stretch of time a pane shows, in seconds from the trigger.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub from: f64,
    pub span: f64,
}
impl Window {
    pub fn contains(&self, t: f64) -> bool {
        self.span > 0. && t >= self.from && t <= self.from + self.span
    }
    /// Where a time lies across the pane: 0 at its left edge, 1 at the right.
    pub fn place(&self, t: f64) -> f64 {
        (t - self.from) / self.span
    }
    /// The entries of a log, oldest first, that lie in the window.
    pub fn overlap<T>(&self, clock: TriggerClock, log: &VecDeque<T>, ns: impl Fn(&T) -> u64) -> std::ops::Range<usize> {
        if self.span <= 0. {
            return 0..0;
        }
        let first = log.partition_point(|e| clock.time_of(ns(e)) < self.from);
        let end = log.partition_point(|e| clock.time_of(ns(e)) <= self.from + self.span);
        first..end.max(first)
    }
}

/// The trigger times of the last captures, where the frames do not carry their own.
#[derive(Default)]
pub struct Stamps(VecDeque<(u64, TriggerClock)>);
impl Stamps {
    /// As many as the record history keeps.
    const KEPT: usize = 128;
    /// Note a capture by its number. False when it is known already.
    pub fn note(&mut self, capture: u64, clock: impl FnOnce() -> TriggerClock) -> bool {
        if self.get(capture).is_some() {
            return false;
        }
        if self.0.len() == Self::KEPT {
            self.0.pop_front();
        }
        self.0.push_back((capture, clock()));
        true
    }
    pub fn get(&self, capture: u64) -> Option<TriggerClock> {
        self.0.iter().rev().find(|s| s.0 == capture).map(|s| s.1)
    }
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// A signed time in the unit that fits it: `+142.3 µs`.
pub fn signed_time(t: f64) -> impl Display {
    let (scale, unit) = match t.abs() {
        a if a >= 1. => (1., "s"),
        a if a >= 1e-3 => (1e3, "ms"),
        a if a >= 1e-6 => (1e6, "µs"),
        _ => (1e9, "ns"),
    };
    let v = t * scale;
    let digits = if unit == "ns" { 0 } else if v.abs() >= 100. { 1 } else { 2 };
    fmt::from_fn(move |f| write!(f, "{}{:.digits$} {unit}", if t < 0. { "−" } else { "+" }, v.abs()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_packet_lies_at_its_distance_from_the_trigger() {
        let clock = TriggerClock::new(5_000_000_000, 4_999_987_600).unwrap();
        assert!((clock.time_of(5_000_142_300) - 142.3e-6).abs() < 1e-12);
        assert!((clock.time_of(4_999_000_000) + 1e-3).abs() < 1e-12);
        // Triggered by a packet 12.4 µs before.
        assert!((clock.skew().unwrap() - 12.4e-6).abs() < 1e-12);
        assert_eq!(TriggerClock::new(0, 7), None);
        assert_eq!(TriggerClock::new(9, 0).unwrap().skew(), None);
        assert_eq!(signed_time(142.3e-6).to_string(), "+142.3 µs");
        assert_eq!(signed_time(-1.5e-3).to_string(), "−1.50 ms");
        assert_eq!(signed_time(12e-9).to_string(), "+12 ns");
    }
    #[test]
    fn a_window_takes_the_packets_between_its_edges() {
        let clock = TriggerClock::new(1_000_000, 0).unwrap();
        let window = Window { from: -0.5e-3, span: 1e-3 };
        let log: VecDeque<u64> = [100_000, 500_000, 900_000, 1_400_000, 1_600_000].into();
        assert_eq!(window.overlap(clock, &log, |&ns| ns), 1..4);
        assert_eq!(Window { from: 1., span: 1. }.overlap(clock, &log, |&ns| ns), 5..5);
        assert_eq!(Window { from: 0., span: 0. }.overlap(clock, &log, |&ns| ns), 0..0);
        assert!((window.place(0.) - 0.5).abs() < 1e-12);
        assert!((window.place(clock.time_of(1_250_000)) - 0.75).abs() < 1e-9);
        assert!(window.contains(-0.5e-3) && !window.contains(0.6e-3));
    }
    #[test]
    fn instants_and_packets_share_the_clock() {
        let before = Instant::now();
        let ns = now_ns();
        assert!(ns_at(before) <= ns && ns_at(before) > 0);
        let later = ns_at(before + Duration::from_micros(250));
        assert_eq!(later - ns_at(before), 250_000);
        let mut stamps = Stamps::default();
        for id in 0..200 {
            assert!(stamps.note(id, || TriggerClock { trigger_ns: id + 1, usb_ns: None }));
        }
        assert!(!stamps.note(199, || unreachable!()));
        assert_eq!((stamps.get(199).unwrap().trigger_ns, stamps.get(3)), (200, None));
    }
}
