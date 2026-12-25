//! What a decoded record says about its bus: clock, pulse widths, load and faults.
use crate::{
    bus_decode::{Event, Protocol},
    bus_record::Record,
    la_measure::{measure_logic_line, measure_protocol_traffic, measure_setup_hold, ProtocolSpan},
    protocols::{spi, Kind},
    quantity, seconds,
};

/// A measurement as the panel and the scripts name and show it.
pub type Reading = (&'static str, String);
/// The most any protocol has.
pub const MAX_READINGS: usize = 10;

fn hertz(value: f64) -> String {
    quantity(value, 4, "Hz", &[(1e6, "M"), (1e3, "k"), (1., "")])
}
fn bits_per_second(value: f64) -> String {
    quantity(value, 4, "bit/s", &[(1e6, "M"), (1e3, "k"), (1., "")])
}

/// The pin whose edges time the others.
fn clock_pin(protocol: Protocol) -> Option<usize> {
    let names = ["SCL", "CLK", "BCLK", "TCK", "SWCLK", "MDC", "CLK/B15"];
    protocol.spec().pins.iter().position(|p| names.contains(&p.name))
}

/// Protocols that send one bit per bit time, so their shortest pulse is one bit.
fn is_one_level_per_bit(protocol: Protocol) -> bool {
    matches!(protocol, Protocol::Uart | Protocol::Can | Protocol::Lin | Protocol::Dmx | Protocol::Modbus)
}

/// The event that opens a frame, for a protocol whose frames are several events.
fn frame_opener(protocol: Protocol) -> Option<Kind> {
    match protocol {
        Protocol::I2c => Some(Kind::Start),
        Protocol::Can | Protocol::CanFd => Some(Kind::Id),
        Protocol::Lin | Protocol::Dmx => Some(Kind::Break),
        _ => None,
    }
}

/// The samples of each frame, for a protocol whose traffic comes in frames.
fn frames(r: &Record) -> Option<Vec<(usize, usize)>> {
    let protocol = r.config.protocol;
    if protocol == Protocol::Spi && r.bus.has(spi::CS) {
        let high = r.config.params[spi::SELECT] != 0;
        return Some(r.bus.pulses(spi::CS).filter(|p| p.high == high).map(|p| (p.start, p.end.min(r.bus.len() - 1))).collect());
    }
    let opener = frame_opener(protocol)?;
    let mut frames: Vec<(usize, usize)> = Vec::new();
    for e in r.events() {
        if e.kind == opener {
            frames.push((e.start, e.end));
        } else if let Some(frame) = frames.last_mut() {
            frame.1 = frame.1.max(e.end);
        }
    }
    Some(frames)
}

fn span(r: &Record, (start, end): (usize, usize)) -> ProtocolSpan {
    ProtocolSpan { start_s: r.time(start), end_s: r.time(end), ..Default::default() }
}

fn event_span(r: &Record, e: &Event) -> ProtocolSpan {
    let is_payload = matches!(e.kind, Kind::Data | Kind::Sample | Kind::Color);
    ProtocolSpan {
        bits: u32::from(e.bits) + u32::from(e.ack.is_some()),
        bytes: if is_payload { u32::from(e.bits.div_ceil(8)) } else { 0 },
        is_ack: e.ack == Some(true),
        is_nack: e.ack == Some(false),
        is_error: !e.error.is_empty(),
        ..span(r, (e.start, e.end))
    }
}

/// The median width of a pin's whole high or low pulses.
fn usual_width(r: &Record, pin: usize, high: bool) -> Option<f64> {
    let mut widths: Vec<usize> = r.bus.pulses(pin).filter(|p| p.whole && p.high == high).map(|p| p.len()).collect();
    let middle = widths.len() / 2;
    (!widths.is_empty()).then(|| *widths.select_nth_unstable(middle).1 as f64 * r.bus.dt)
}

fn width(min: Option<f64>, avg: Option<f64>, max: Option<f64>) -> String {
    match (min, avg, max) {
        (Some(min), Some(avg), Some(max)) => format!("{} · {} · {}", seconds(min, 3), seconds(avg, 3), seconds(max, 3)),
        _ => "—".into(),
    }
}

/// The readings of a record, the bus's own speed first.
pub fn readings(r: &Record) -> Vec<Reading> {
    let (c, bus) = (r.config, &r.bus);
    let line = |pin: usize| measure_logic_line(&bus.levels, pin as u8, bus.dt).filter(|_| bus.has(pin));
    let clock = clock_pin(c.protocol).filter(|pin| bus.has(*pin));
    let measured = clock.unwrap_or(0);
    let mut out: Vec<Reading> = Vec::with_capacity(MAX_READINGS);
    if let Some(m) = line(measured) {
        if clock.is_some() {
            // A clock rests between bytes, which moves its averages and not its usual high and low.
            let one = usual_width(r, measured, true).zip(usual_width(r, measured, false));
            out.push(("Clock", one.map_or("—".into(), |(high, low)| hertz(1. / (high + low)))));
            out.push(("Clock duty", one.map_or("—".into(), |(high, low)| format!("{:.1} %", 100. * high / (high + low)))));
        } else if is_one_level_per_bit(c.protocol) {
            out.push(("Bit rate", m.pos_width_min_s.zip(m.neg_width_min_s).map_or("—".into(), |(high, low)| bits_per_second(1. / high.min(low)))));
        } else {
            out.push(("Frequency", m.frequency_hz.map_or("—".into(), hertz)));
            out.push(("Duty", m.duty_percent.map_or("—".into(), |v| format!("{v:.1} %"))));
        }
        out.push(("High min · avg · max", width(m.pos_width_min_s, m.pos_width_avg_s, m.pos_width_max_s)));
        out.push(("Low min · avg · max", width(m.neg_width_min_s, m.neg_width_avg_s, m.neg_width_max_s)));
    }
    let margin = |rising| measure_setup_hold(&bus.levels, spi::CLK as u8, spi::MOSI as u8, rising, bus.dt);
    if let Some(m) = (c.protocol == Protocol::Spi).then(|| margin(matches!(c.params[spi::MODE], 0 | 3))).flatten() {
        if let (Some(setup), Some(hold)) = (m.setup_min_s, m.hold_min_s) {
            out.push(("Setup / hold", format!("{} / {}", seconds(setup, 3), seconds(hold, 3))));
        }
    }
    let frames = frames(r);
    let spans: Vec<_> = frames.iter().flatten().map(|f| ProtocolSpan { is_frame: true, ..span(r, *f) })
        .chain(r.events().iter().map(|e| event_span(r, e)))
        .collect();
    let t = measure_protocol_traffic(&spans, bus.dt * bus.len() as f64);
    out.push(("Bus busy", format!("{:.1} %", t.bus_utilization_pct)));
    out.push(("Payload", quantity(t.byte_rate_bps, 3, "B/s", &[(1e6, "M"), (1e3, "k"), (1., "")])));
    if frames.is_some() {
        out.push(("Frames", format!("{} · {:.1} % with errors", t.total_frames, t.error_rate_pct)));
    }
    if r.events().iter().any(|e| e.ack.is_some()) {
        out.push(("ACK / NAK", format!("{} / {}", t.ack_count, t.nack_count)));
    }
    out.push(("Errors", t.error_count.to_string()));
    out
}

/// The bus in a line: its speed, load and faults.
pub fn summary(readings: &[Reading]) -> String {
    let shown = readings.iter().take(1).chain(readings.iter().filter(|r| matches!(r.0, "Bus busy" | "ACK / NAK" | "Errors")));
    shown.map(|(name, value)| format!("{name} {value}")).collect::<Vec<_>>().join(" · ")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{
        bus_decode::{Config, PinSource},
        capture::{LogicSnapshot, LogicTrace},
    };
    use std::sync::Arc;

    /// A pod record, `dt` seconds a sample.
    pub(crate) fn record(c: Config, words: Vec<u16>, dt: f64) -> Record {
        let trace = LogicTrace { words, x_increment: dt, x_origin: 0., hardware_frames: 7 };
        let logic = LogicSnapshot { enabled: Some(true), lines: u16::MAX, trace: Some(Arc::new(trace)), ..Default::default() };
        Record::capture(c, Default::default(), Arc::new(logic)).unwrap()
    }
    /// I²C writes of whole messages, address byte first: a clock low for six samples and high for four.
    pub(crate) fn i2c(messages: &[&[u8]], ack: bool) -> Vec<u16> {
        let mut words = vec![3u16; 40];
        for message in messages {
            words.extend([3, 3, 3, 3, 2, 2, 2, 2]);
            for byte in *message {
                for bit in (0..8).rev().map(|n| u16::from(byte >> n & 1)).chain([u16::from(!ack)]) {
                    words.extend([[bit; 3].as_slice(), &[bit | 2; 4], &[bit; 3]].concat());
                }
            }
            words.extend([[0; 3].as_slice(), &[2; 4], &[3; 40]].concat());
        }
        words
    }
    fn reading<'a>(all: &'a [Reading], name: &str) -> &'a str {
        all.iter().find(|r| r.0 == name).map_or("none", |r| &r.1)
    }

    #[test]
    fn i2c_readings_give_the_clock_load_and_acknowledges() {
        let all = readings(&record(Config::default(), i2c(&[&[0x78, 0x40, 0x55], &[0x78, 0x00]], true), 2.5e-7));
        assert_eq!(reading(&all, "Clock"), "400.0 kHz");
        assert_eq!(reading(&all, "Clock duty"), "40.0 %");
        assert_eq!(reading(&all, "Frames"), "2 · 0.0 % with errors");
        assert_eq!(reading(&all, "ACK / NAK"), "5 / 0");
        assert_eq!(reading(&all, "Errors"), "0");
        assert!(all.len() <= MAX_READINGS);
        assert_eq!(summary(&all), format!("Clock 400.0 kHz · Bus busy {} · ACK / NAK 5 / 0 · Errors 0", reading(&all, "Bus busy")));
        let all = readings(&record(Config::default(), i2c(&[&[0x78]], false), 2.5e-7));
        assert_eq!((reading(&all, "ACK / NAK"), reading(&all, "Errors")), ("0 / 1", "1"));
        assert_eq!(reading(&all, "Frames"), "1 · 100.0 % with errors");
    }

    #[test]
    fn each_kind_of_bus_reads_in_its_own_terms() {
        // 0x55 in mode 0: data on bit 0 moves two samples before the clock on bit 1 rises, select is bit 2.
        let mut words = vec![4u16; 4];
        words.extend((0..8).flat_map(|n| [n & 1, n & 1, n & 1 | 2, n & 1 | 2]));
        words.extend([0, 4, 4]);
        let all = readings(&record(Config::new(Protocol::Spi), words, 1e-7));
        assert_eq!((reading(&all, "Clock"), reading(&all, "Setup / hold"), reading(&all, "Frames")), ("2.500 MHz", "200 ns / 200 ns", "1 · 0.0 % with errors"));
        let mut c = Config::new(Protocol::Uart);
        c.pins[1] = PinSource::Unassigned;
        c.set("baud", 100_000).unwrap();
        let levels = [1u16, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 1].into_iter().flat_map(|bit| [bit; 10]);
        let all = readings(&record(c, levels.collect(), 1e-6));
        assert_eq!((reading(&all, "Bit rate"), reading(&all, "Clock")), ("100.0 kbit/s", "none"));
        let square = (0..1000).map(|i| u16::from(i % 100 < 25)).collect();
        let all = readings(&record(Config::new(Protocol::Pwm), square, 1e-6));
        assert_eq!((reading(&all, "Frequency"), reading(&all, "Duty")), ("10.00 kHz", "25.0 %"));
        assert!(all.len() <= MAX_READINGS);
    }
}
