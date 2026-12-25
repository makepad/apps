//! Synthetic captures. Each protocol has an encoder that shares no code with its decoder,
//! and every capture goes through each kind of input.
use super::{signal::auto_threshold, *};
use crate::{
    bus_decode::{decode, Config},
    capture::{Frame, LogicSnapshot, LogicTrace},
    record_history::Frames,
};
use std::sync::Arc;

/// Levels of all pins over time, pin `n` in bit `n`.
struct Wire {
    levels: Vec<u16>,
    now: u16,
}
impl Wire {
    fn idle(now: u16, samples: usize) -> Self {
        Self { levels: vec![now; samples], now }
    }
    fn set(&mut self, pin: usize, high: bool) -> &mut Self {
        self.now = self.now & !(1 << pin) | u16::from(high) << pin;
        self
    }
    fn hold(&mut self, samples: usize) -> &mut Self {
        self.levels.resize(self.levels.len() + samples, self.now);
        self
    }
    fn bits(&mut self, pin: usize, bits: impl IntoIterator<Item = bool>, samples: usize) -> &mut Self {
        for bit in bits {
            self.set(pin, bit).hold(samples);
        }
        self
    }
}
/// The low `n` bits of `v`, the lowest first.
fn lsb(v: u64, n: usize) -> impl DoubleEndedIterator<Item = bool> + ExactSizeIterator {
    (0..n).map(move |i| v >> i & 1 != 0)
}
fn msb(v: u64, n: usize) -> impl Iterator<Item = bool> {
    lsb(v, n).rev()
}

struct Capture {
    config: Config,
    wire: Wire,
    dt: f64,
}
fn capture(protocol: Protocol, params: &[(&str, u32)], wire: Wire, dt: f64) -> Capture {
    let mut config = Config::new(protocol);
    for (key, value) in params {
        config.set(key, *value).unwrap();
    }
    Capture { config, wire, dt }
}

const ORIGIN: f64 = -1e-4;

fn frame(samples: Vec<f32>, dt: f64, t0: f64) -> Option<Arc<Frame>> {
    let mut f = crate::plot::test_waveform(7);
    (f.timed_samples, f.samples, f.x_increment, f.x_origin) = (Some(true), samples, dt, t0);
    Some(Arc::new(f))
}
fn pod(words: Vec<u16>, dt: f64) -> LogicSnapshot {
    let trace = LogicTrace { words, x_increment: dt, x_origin: ORIGIN, hardware_frames: 7 };
    LogicSnapshot { enabled: Some(true), lines: u16::MAX, trace: Some(Arc::new(trace)), ..Default::default() }
}

/// Repeatable noise between -1 and 1.
struct Noise(u32);
impl Noise {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1u32 << 23) as f32 - 1.
    }
}
/// A pin as a probe shows it: each edge overshoots and rings, under noise.
fn probe(levels: &[u16], pin: usize, (low, high): (f32, f32), noise: &mut Noise) -> Vec<f32> {
    let volts = |w: u16| if w >> pin & 1 != 0 { high } else { low };
    let (mut from, mut target, mut since) = (volts(levels[0]), volts(levels[0]), 0f32);
    levels
        .iter()
        .map(|&w| {
            if volts(w) != target {
                (from, target, since) = (target, volts(w), 0.);
            }
            let ringing = (-since / 1.6).exp() * (since * std::f32::consts::TAU / 6.).cos();
            since += 1.;
            target + (from - target) * ringing + noise.next() * 0.03 * (high - low)
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Front {
    Digital,
    /// The scope has four inputs. Pins beyond them stay on the pod.
    Analog,
    /// Even pins on the scope at half the pod's rate and over a shorter time, odd pins on the pod.
    Mixed,
    Differential,
}
impl Capture {
    fn decode(&self, front: Front) -> Result<(DecodeResult, SampledBus), String> {
        let mut c = self.config;
        let mut frames = Frames::default();
        let mut noise = Noise(11);
        let levels = &self.wire.levels;
        for i in 0..MAX_PINS {
            if !c.pins[i].assigned() {
                continue;
            }
            let (ch, neg) = (i as u8, 2 * i as u8 + 1);
            let analog = |(threshold_v, hysteresis_v)| PinSource::Analog { ch, threshold_v, hysteresis_v };
            c.pins[i] = match front {
                Front::Analog if i < frames.len() => {
                    let samples = probe(levels, i, (0., 3.3), &mut noise);
                    let level = auto_threshold(&samples).unwrap();
                    frames[i] = frame(samples, self.dt, ORIGIN);
                    analog(level)
                }
                Front::Mixed if i % 2 == 0 && i < frames.len() => {
                    let samples: Vec<_> = probe(levels, i, (0., 1.8), &mut noise).into_iter().skip(8).step_by(2).collect();
                    let level = auto_threshold(&samples).unwrap();
                    frames[i] = frame(samples, self.dt * 2., ORIGIN + 8. * self.dt);
                    analog(level)
                }
                Front::Differential => {
                    // Both lines carry the same hum, far above the threshold of either alone.
                    let mut p = probe(levels, i, (1.5, 3.5), &mut noise);
                    let mut n = probe(levels, i, (2.5, 1.5), &mut noise);
                    for (k, (p, n)) in p.iter_mut().zip(&mut n).enumerate() {
                        let hum = 6. * (k as f32 / 90.).sin();
                        *p += hum;
                        *n += hum;
                    }
                    frames[usize::from(neg - 1)] = frame(p, self.dt, ORIGIN);
                    frames[usize::from(neg)] = frame(n, self.dt, ORIGIN);
                    PinSource::Differential { pos: neg - 1, neg, threshold_v: 0.5, hysteresis_v: 0.4 }
                }
                _ => PinSource::Logic(i as u8 + 5),
            };
        }
        let logic = pod(levels.iter().map(|w| w << 5).collect(), self.dt);
        let (bus, ..) = SampledBus::capture(&c.pins, &frames, &logic)?;
        // On a differential source an unset CAN polarity reads the bus pair, so name the one drawn.
        if front == Front::Differential && matches!(c.protocol, Protocol::Can | Protocol::CanFd) {
            c.set("dominant", 1)?;
        }
        Ok((decode(&bus, &c)?, bus))
    }
    fn texts(&self) -> Vec<String> {
        texts(&self.decode(Front::Digital).unwrap().0)
    }
    /// Checks the events of the pod's capture, and that every other input gives the same.
    #[track_caller]
    fn check(&self, expected: &[&str]) {
        let (clean, clean_bus) = self.decode(Front::Digital).unwrap();
        assert_eq!(texts(&clean), expected);
        let pins = self.config.pins.iter().filter(|p| p.assigned()).count();
        for front in [Front::Analog, Front::Mixed, Front::Differential] {
            if front == Front::Mixed && pins == 1 || front == Front::Differential && pins > 2 {
                continue;
            }
            let (seen, bus) = self.decode(front).unwrap();
            assert_eq!(texts(&seen), expected, "{front:?}");
            for (a, b) in clean.events.iter().zip(&seen.events) {
                let time = |bus: &SampledBus, i: usize| bus.t0 + i as f64 * bus.dt;
                let shift = (time(&clean_bus, a.start) - time(&bus, b.start)).abs();
                // The record's end is no event, so a shorter one may report it earlier.
                assert!(shift < 6. * self.dt || a.error == "capture ended", "{front:?} {} moved {shift}", a.text());
            }
        }
    }
}
fn texts(result: &DecodeResult) -> Vec<String> {
    result.events.iter().map(|e| if e.lane == 0 { e.text() } else { format!("{}: {}", e.lane, e.text()) }).collect()
}

// ---- I²C

#[derive(Clone, Copy)]
enum I2c {
    Start,
    Byte(u8, bool),
    /// A byte whose clock the target holds low before the last bit.
    Stretched(u8),
    Stop,
}
fn i2c(steps: &[I2c]) -> Wire {
    const Q: usize = 8;
    let mut w = Wire::idle(3, 40);
    let clock = |w: &mut Wire, bit: bool, low: usize| {
        w.hold(Q).set(0, bit).hold(low).set(1, true).hold(2 * Q).set(1, false);
    };
    for step in steps {
        match *step {
            I2c::Start => _ = w.hold(Q).set(0, true).hold(Q).set(1, true).hold(Q).set(0, false).hold(Q).set(1, false),
            I2c::Byte(byte, ack) => msb(byte.into(), 8).chain([!ack]).for_each(|bit| clock(&mut w, bit, Q)),
            I2c::Stretched(byte) => {
                msb(byte.into(), 8).enumerate().for_each(|(i, bit)| clock(&mut w, bit, if i == 7 { 40 * Q } else { Q }));
                clock(&mut w, false, Q);
            }
            I2c::Stop => _ = w.hold(Q).set(0, false).hold(Q).set(1, true).hold(Q).set(0, true).hold(4 * Q),
        }
    }
    w.hold(40);
    w
}

#[test]
fn i2c_addresses_restarts_stretching_and_nack() {
    use I2c::*;
    let steps = [Start, Byte(0xA0, true), Stretched(0x35), Start, Byte(0xA1, true), Byte(0x7E, true), Byte(0x81, false), Stop];
    capture(Protocol::I2c, &[], i2c(&steps), 1e-7).check(&[
        "Start",
        "Address write  0xA0  7-bit 0x50   ACK",
        "Data  0x35   ACK",
        "Restart",
        "Address read  0xA1  7-bit 0x50   ACK",
        "Data  0x7E   ACK",
        "Data  0x81   NACK",
        "Stop",
    ]);
    // 0x2A5 is written as 11110 10 0 and A5, then read after a restart with the prefix alone.
    let ten = [Start, Byte(0xF4, true), Byte(0xA5, true), Byte(0x12, true), Start, Byte(0xF5, true), Byte(0x34, false), Stop, Start, Byte(0x22, false), Stop];
    capture(Protocol::I2c, &[], i2c(&ten), 1e-7).check(&[
        "Start",
        "Address write  0x2A5  10-bit 0x2A5   ACK",
        "Data  0x12   ACK",
        "Restart",
        "Address read  0x2A5  10-bit 0x2A5   ACK",
        "Data  0x34   NACK",
        "Stop",
        "Start",
        "Address write  0x22  7-bit 0x11   NACK   not acknowledged",
        "Stop",
    ]);
}

#[test]
fn smbus_packet_error_code_covers_both_addresses() {
    use I2c::*;
    // The CRC-8 check value of the digits 1 to 9 is F4.
    assert_eq!(b"123456789".iter().fold(0, |c, b| crc8_smbus(c, *b)), 0xF4);
    let bytes = [0xB4, 0x06, 0xB5, 0x3C, 0x01];
    let pec = bytes.iter().fold(0, |c, b| crc8_smbus(c, *b));
    let steps = |pec| i2c(&[Start, Byte(0xB4, true), Byte(6, true), Start, Byte(0xB5, true), Byte(0x3C, true), Byte(1, true), Byte(pec, false), Stop]);
    let good = capture(Protocol::I2c, &[("pec", 1)], steps(pec), 1e-7).texts();
    assert_eq!(good[7..], [format!("CRC  0x{pec:02X}   NACK"), "Stop".into()]);
    let bad = capture(Protocol::I2c, &[("pec", 1)], steps(pec ^ 4), 1e-7).texts();
    assert_eq!(bad[7], format!("CRC  0x{:02X}   NACK   PEC", pec ^ 4));
}

// ---- SPI

fn spi(mode: u32, words: &[(u64, u64)], bits: usize, lsb_first: bool, select: bool) -> Wire {
    const H: usize = 8;
    let (idle, second) = (mode >= 2, mode % 2 == 1);
    let mut w = Wire::idle(u16::from(idle) << 1 | 4, 32);
    if select {
        w.set(2, false).hold(H);
    }
    for (mosi, miso) in words {
        let order = |v: u64| -> Vec<bool> { if lsb_first { lsb(v, bits).collect() } else { msb(v, bits).collect() } };
        for (o, i) in order(*mosi).into_iter().zip(order(*miso)) {
            // The first clock edge samples in modes 0 and 2, and shifts in modes 1 and 3.
            if second {
                w.set(1, !idle);
            }
            w.set(0, o).set(3, i).hold(H);
            w.set(1, second == idle).hold(H);
            if !second {
                w.set(1, idle);
            }
        }
        w.hold(H);
    }
    w.set(2, true).hold(48);
    w
}

#[test]
fn spi_full_duplex_in_every_mode_size_and_order() {
    for mode in 0..4 {
        let mut c = capture(Protocol::Spi, &[("mode", mode)], spi(mode, &[(0x96, 0x3C), (0x01, 0xFE)], 8, false, true), 1e-8);
        c.config.pins[3] = PinSource::Logic(3);
        c.check(&["Data  0x96", "1: Data  0x3C", "Data  0x01", "1: Data  0xFE"]);
    }
    for (bits, value) in [(4, 0x9), (12, 0xA5C), (16, 0xBEEF), (32, 0xDEAD_BEEF)] {
        for lsb_first in [false, true] {
            let wire = spi(0, &[(value, 0)], bits, lsb_first, true);
            let c = capture(Protocol::Spi, &[("bits", bits as u32), ("order", lsb_first.into())], wire, 1e-8);
            assert_eq!(c.texts(), [format!("Data  0x{value:X}")]);
        }
    }
}

#[test]
fn spi_without_select_finds_words_again_after_a_pause() {
    let mut wire = spi(0, &[(0x5, 0)], 3, false, false);
    wire.hold(400);
    wire.levels.extend(spi(0, &[(0x96, 0), (0xE7, 0)], 8, false, false).levels);
    let mut c = capture(Protocol::Spi, &[], wire, 1e-8);
    c.config.pins[2] = PinSource::Unassigned;
    c.check(&["Partial word   clock paused", "Data  0x96", "Data  0xE7"]);
    let c = capture(Protocol::Spi, &[("cs_high", 1)], spi(0, &[(0x5, 0)], 3, false, true), 1e-8);
    assert_eq!(c.texts(), [""; 0], "the opposite polarity leaves the bus deselected");
}

// ---- UART

#[derive(Clone, Copy)]
struct Serial {
    bits: usize,
    /// None, or the parity bit that makes the count of ones even, or its opposite.
    parity: Option<bool>,
    /// Samples per bit, and per stop.
    unit: usize,
    stop: usize,
}
const SERIAL: Serial = Serial { bits: 8, parity: None, unit: 20, stop: 20 };
impl Serial {
    fn send(self, w: &mut Wire, pin: usize, value: u64) {
        let parity = self.parity.map(|odd| (value.count_ones() % 2 == 1) != odd);
        w.bits(pin, [false].into_iter().chain(lsb(value, self.bits)).chain(parity), self.unit);
        w.set(pin, true).hold(self.stop);
    }
}

#[test]
fn uart_both_directions_with_measured_baud() {
    // 20 samples at 2.304 MS/s are one bit at 115200 baud.
    let dt = 1. / 2_304_000.;
    let mut w = Wire::idle(3, 200);
    for b in *b"Hi" {
        SERIAL.send(&mut w, 0, b.into());
    }
    w.hold(35);
    SERIAL.send(&mut w, 1, 0x0D);
    SERIAL.send(&mut w, 1, 0xF0);
    w.hold(200);
    let mut c = capture(Protocol::Uart, &[("baud", 0)], w, dt);
    c.config.pins[1] = PinSource::Logic(1);
    c.check(&["Data  0x48  'H'", "Data  0x69  'i'", "1: Data  0x0D", "1: Data  0xF0"]);
    assert_eq!(c.decode(Front::Analog).unwrap().0.note, "measured 115200 baud");
    // Every pulse of these characters is two bits wide.
    let mut w = Wire::idle(1, 200);
    for _ in 0..8 {
        SERIAL.send(&mut w, 0, 0x66);
    }
    w.hold(200);
    let c = capture(Protocol::Uart, &[("baud", 0)], w, dt);
    assert_eq!(c.decode(Front::Digital).unwrap().0.note, "measured 115200 baud");
    assert_eq!(c.texts(), ["Data  0x66  'f'"; 8]);
}

#[test]
fn uart_word_formats_and_line_errors() {
    let dt = 1. / (20. * 9600.);
    let format = |s: Serial, params: &[(&str, u32)], value| {
        let mut w = Wire::idle(1, 60);
        s.send(&mut w, 0, value);
        s.send(&mut w, 0, value);
        w.hold(60);
        let mut all = vec![("baud", 9600)];
        all.extend(params);
        capture(Protocol::Uart, &all, w, dt)
    };
    let nine = format(Serial { bits: 9, stop: 40, ..SERIAL }, &[("bits", 9), ("stop_halves", 4)], 0x1A5);
    nine.check(&["Data  0x1A5", "Data  0x1A5"]);
    let five = format(Serial { bits: 5, parity: Some(true), stop: 30, ..SERIAL }, &[("bits", 5), ("parity", 2), ("stop_halves", 3)], 0x15);
    five.check(&["Data  0x15", "Data  0x15"]);
    let wrong = format(Serial { parity: Some(true), ..SERIAL }, &[("parity", 1)], 0x81);
    wrong.check(&["Data  0x81   parity", "Data  0x81   parity"]);

    // A missing stop bit, then a line held low, then an unfinished character. All inverted.
    let mut w = Wire::idle(1, 60);
    w.bits(0, [false].into_iter().chain(lsb(0xA5, 8)).chain([false, true, true]), 20);
    w.set(0, false).hold(400).set(0, true).hold(60);
    w.bits(0, [false, true, false], 20);
    w.levels.iter_mut().for_each(|v| *v ^= 1);
    capture(Protocol::Uart, &[("baud", 9600), ("idle_low", 1)], w, dt).check(&[
        "Data  0xA5   framing",
        "Break   break",
        "Partial word   capture ended",
    ]);
}

// ---- 1-Wire

struct OneWire {
    wire: Wire,
    overdrive: bool,
}
impl OneWire {
    const PER_US: usize = 4;
    fn low(&mut self, low: f64, high: f64) {
        let samples = |us: f64| (us * Self::PER_US as f64) as usize;
        self.wire.set(0, false).hold(samples(low)).set(0, true).hold(samples(high));
    }
    fn reset(&mut self, present: bool) {
        if self.overdrive { self.low(60., 3.) } else { self.low(500., 30.) }
        match (present, self.overdrive) {
            (true, true) => self.low(10., 45.),
            (true, false) => self.low(110., 400.),
            _ => _ = self.wire.hold(480 * Self::PER_US),
        }
    }
    fn bit(&mut self, bit: bool) {
        match (bit, self.overdrive) {
            (true, false) => self.low(6., 64.),
            (false, false) => self.low(60., 10.),
            (true, true) => self.low(1.25, 8.75),
            (false, true) => self.low(7.5, 2.5),
        }
    }
    fn bytes(&mut self, bytes: &[u8]) {
        bytes.iter().flat_map(|b| lsb((*b).into(), 8)).for_each(|b| self.bit(b));
    }
}
/// Family 02, serial 1B81C, as in the worked CRC example of the vendor's application note 27.
const ROM: [u8; 8] = [0x02, 0x1C, 0xB8, 0x01, 0, 0, 0, 0xA2];

#[test]
fn one_wire_rom_commands_search_scratchpad_and_errors() {
    let start = |overdrive| OneWire { wire: Wire::idle(1, 100), overdrive };
    let finish = |mut o: OneWire, params: &[(&str, u32)]| {
        o.wire.hold(1000);
        capture(Protocol::OneWire, params, o.wire, 1e-6 / OneWire::PER_US as f64)
    };
    let mut o = start(false);
    o.reset(true);
    o.bytes(&[0x33]);
    o.bytes(&ROM);
    o.reset(true);
    o.bytes(&[0xF0]);
    for bit in ROM.iter().flat_map(|b| lsb((*b).into(), 8)) {
        [bit, !bit, bit].into_iter().for_each(|b| o.bit(b));
    }
    o.reset(true);
    o.bytes(&[0xCC, 0xBE, 0x50, 0x05, 0x4B, 0x46, 0x7F, 0xFF, 0x0C, 0x10, 0x1C]);
    finish(o, &[]).check(&[
        "Reset", "Presence",
        "Command  0x33  Read ROM", "ID  0xA200000001B81C02",
        "Reset", "Presence",
        "Command  0xF0  Search ROM", "ID  0xA200000001B81C02  found",
        "Reset", "Presence",
        "Command  0xCC  Skip ROM", "Command  0xBE  Read scratchpad",
        "Data  0x50", "Data  0x05", "Data  0x4B", "Data  0x46", "Data  0x7F", "Data  0xFF", "Data  0x0C", "Data  0x10",
        "CRC  0x1C",
    ]);

    let mut o = start(false);
    o.reset(false);
    o.reset(true);
    o.bytes(&[0x55]);
    o.bytes(&[0x03, 0x1C, 0xB8, 0x01, 0, 0, 0, 0xA2]);
    o.bytes(&[0x44]);
    o.bit(true);
    o.reset(true);
    // The rest of this transaction runs at overdrive speed.
    o.bytes(&[0x3C]);
    o.overdrive = true;
    o.bytes(&[0x44, 0x81]);
    o.reset(true);
    o.bytes(&[0x12]);
    finish(o, &[]).check(&[
        "Reset", "Presence   no presence",
        "Reset", "Presence",
        "Command  0x55  Match ROM", "ID  0xA200000001B81C03   CRC-8", "Command  0x44  Convert",
        "Partial word   incomplete byte",
        "Reset", "Presence",
        "Command  0x3C  Overdrive skip ROM", "Command  0x44  Convert", "Data  0x81",
        "Reset", "Presence",
        "Command  0x12   unknown ROM command",
    ]);
    let mut o = start(true);
    o.reset(true);
    o.bytes(&[0xEC]);
    finish(o, &[("overdrive", 1)]).check(&["Reset", "Presence", "Command  0xEC  Alarm search"]);
}

// ---- CAN

/// A frame as sent, dominant bits as false. The CRC is a plain polynomial division.
fn can_bits(id: u64, extended: bool, remote: bool, data: &[u8], spoil_crc: bool, ack: bool) -> Vec<bool> {
    let mut bits = vec![false];
    if extended {
        bits.extend(msb(id >> 18, 11).chain([true, true]).chain(msb(id, 18)).chain([remote, false, false]));
    } else {
        bits.extend(msb(id, 11).chain([remote, false, false]));
    }
    bits.extend(msb(data.len() as u64, 4));
    if !remote {
        bits.extend(data.iter().flat_map(|b| msb((*b).into(), 8)));
    }
    let mut rest = bits.clone();
    rest.extend([false; 15]);
    for i in 0..bits.len() {
        if rest[i] {
            for (r, p) in rest[i..].iter_mut().zip(msb(0xC599, 16)) {
                *r ^= p;
            }
        }
    }
    let crc = rest.split_off(bits.len());
    bits.extend(crc);
    if spoil_crc {
        let last = bits.len() - 1;
        bits[last] ^= true;
    }
    let mut sent = Vec::new();
    for bit in bits {
        sent.push(bit);
        if sent.len() >= 5 && sent[sent.len() - 5..].iter().all(|b| *b == bit) {
            sent.push(!bit);
        }
    }
    sent.extend([true, !ack, true]);
    sent.extend([true; 10]);
    sent
}

#[test]
fn can_identifiers_stuffing_crc_and_acknowledgement() {
    let mut w = Wire::idle(1, 300);
    // Zero identifiers and bytes need the most stuff bits.
    w.bits(0, can_bits(0x123, false, false, &[0x11, 0, 0, 0xFF, 0xFF], false, true), 16);
    w.bits(0, can_bits(0x18DA_F110, true, false, &[0x02, 0x3E, 0x00], false, true), 16);
    w.bits(0, can_bits(0x7FF, false, true, &[0; 2], false, false), 16);
    w.bits(0, can_bits(0, false, false, &[0x55], true, true), 16);
    w.hold(200);
    let c = capture(Protocol::Can, &[], w, 1. / 8e6);
    let texts = c.texts();
    let crc = |i: usize| texts[i].clone();
    c.check(&[
        "Start", "ID  0x123", "Control  0x5  length",
        "Data  0x11", "Data  0x00", "Data  0x00", "Data  0xFF", "Data  0xFF", &crc(8), "Acknowledge   ACK",
        "Start", "ID  0x18DAF110", "Control  0x3  length", "Data  0x02", "Data  0x3E", "Data  0x00", &crc(16), "Acknowledge   ACK",
        "Start", "ID  0x7FF  remote request", "Control  0x2  length", &crc(21), "Acknowledge   NACK   not acknowledged",
        "Start", "ID  0x000", "Control  0x1  length", "Data  0x55", &crc(27), "Acknowledge   ACK",
    ]);
    assert!([8, 16, 21].iter().all(|i| texts[*i].starts_with("CRC") && !texts[*i].ends_with("CRC-15")) && texts[27].ends_with("CRC-15"));
    assert_eq!(c.decode(Front::Digital).unwrap().0.note, "measured 500000 bit/s");
}

#[test]
fn can_pair_polarity_and_broken_frames() {
    // CAN_H and CAN_L part by two volts while dominant.
    let mut w = Wire::idle(1, 300);
    w.bits(0, can_bits(0x2A, false, false, &[7], false, true), 16).hold(300);
    let pair = |dominant: f32| frame(w.levels.iter().map(|v| if v & 1 == 0 { dominant } else { 2.5 }).collect(), 1. / 8e6, 0.);
    let mut c = Config::new(Protocol::Can);
    c.pins[0] = PinSource::Differential { pos: 0, neg: 1, threshold_v: 0.7, hysteresis_v: 0.4 };
    let (bus, ..) = SampledBus::capture(&c.pins, &[pair(3.5), pair(1.5), None, None], &Default::default()).unwrap();
    assert_eq!(texts(&decode(&bus, &c).unwrap())[1..4], ["ID  0x02A", "Control  0x1  length", "Data  0x07"]);

    // Six equal bits in the data, then a good frame, then one the record cuts off.
    let good = can_bits(0x2A, false, false, &[7], false, true);
    let mut w = Wire::idle(1, 300);
    w.bits(0, good[..24].iter().copied().chain([false; 6]).chain([true; 12]), 16);
    w.bits(0, good.iter().copied(), 16);
    w.bits(0, good[..30].iter().copied(), 16);
    let c = capture(Protocol::Can, &[("bitrate", 500_000)], w, 1. / 8e6);
    let texts = c.texts();
    let place = texts.iter().position(|t| t == "Bus error   bit stuffing").expect("a stuffing error");
    assert_eq!(texts[place + 1..place + 5], ["Start", "ID  0x02A", "Control  0x1  length", "Data  0x07"]);
    assert_eq!(texts.last().unwrap(), "Partial word   capture ended");
}

// ---- LIN

fn lin(id: u8, data: &[u8], check: Option<u8>) -> Wire {
    let mut w = Wire::idle(1, 100);
    w.set(0, false).hold(13 * 20).set(0, true).hold(2 * 20);
    for byte in [0x55, id].into_iter().chain(data.iter().copied()).chain(check) {
        SERIAL.send(&mut w, 0, byte.into());
        w.hold(9);
    }
    w.hold(300);
    w
}

#[test]
fn lin_identifier_parity_and_both_checksums() {
    use super::lin::{checksum, protected_id};
    // Reference identifiers, and the example sum of the LIN 2 specification.
    assert_eq!([0x00, 0x10, 0x3C, 0x3D].map(protected_id), [0x80, 0x50, 0x3C, 0x7D]);
    assert_eq!(checksum([0x4A, 0x55, 0x93, 0xE5]), 0xE6);
    let data = [0x4A, 0x55, 0x93, 0xE5];
    let enhanced = checksum([0x50].into_iter().chain(data));
    let mut w = lin(0x50, &data, Some(0xE6));
    for next in [lin(0x50, &data, Some(enhanced)), lin(0x51, &data, Some(0x11)), lin(0x50, &[], None)] {
        w.levels.extend(next.levels);
    }
    let c = capture(Protocol::Lin, &[], w, 1. / (20. * 19_200.));
    let bytes = ["Data  0x4A", "Data  0x55", "Data  0x93", "Data  0xE5"];
    let good = ["Break", "Sync  0x55", "ID  0x10  PID 0x50"];
    let sum = format!("Checksum  0x{enhanced:02X}  enhanced");
    let mut expected: Vec<&str> = Vec::new();
    expected.extend(good.iter().chain(&bytes).chain(&["Checksum  0xE6  classic"]));
    expected.extend(good.iter().chain(&bytes).chain(&[sum.as_str()]));
    expected.extend(["Break", "Sync  0x55", "ID  0x11  PID 0x51   identifier parity"].iter().chain(&bytes).chain(&["Checksum  0x11   checksum"]));
    expected.extend(good.iter().chain(&["Partial word   no response"]));
    c.check(&expected);
    assert_eq!(c.decode(Front::Digital).unwrap().0.note, "measured 19200 baud");
    let classic_only = capture(Protocol::Lin, &[("baud", 19_200), ("checksum", 1)], lin(0x50, &data, Some(enhanced)), 1. / (20. * 19_200.));
    assert!(classic_only.texts().last().unwrap().ends_with("classic   checksum"));
}

// ---- I²S

/// Words alternate between left and right, each in a slot of `slot` clocks.
fn i2s(format: u32, words: &[i32], bits: usize, slot: usize) -> Wire {
    let mut w = Wire::idle(if format == 0 { 2 } else { 0 }, 32);
    let mut clocks = Vec::new();
    for (n, word) in words.iter().enumerate() {
        let left = n % 2 == 0;
        let pad = slot - bits;
        let data: Vec<bool> = msb(*word as u32 as u64 & ((1 << bits) - 1), bits).collect();
        // Padding repeats the opposite of its neighbour, so a wrong place shows.
        let slot = if format == 2 {
            [vec![!data[0]; pad], data].concat()
        } else {
            let fill = !data[bits - 1];
            [data, vec![fill; pad]].concat()
        };
        clocks.extend(slot.into_iter().map(|bit| (left == (format != 0), bit)));
    }
    let select = clocks.last().unwrap().0;
    clocks.push((!select, false));
    clocks.push((!select, false));
    // Philips data trails the select line by one clock.
    let late = usize::from(format == 0);
    for i in 0..clocks.len() {
        let bit = i.checked_sub(late).is_some_and(|k| clocks[k].1);
        w.set(0, false).set(1, clocks[i].0).set(2, bit).hold(8).set(0, true).hold(8);
    }
    w.set(0, false).hold(32);
    w
}

#[test]
fn i2s_signed_stereo_words_in_each_format() {
    for (format, bits, slot) in [(0, 16, 16), (0, 24, 32), (0, 32, 32), (1, 16, 32), (1, 24, 24), (2, 24, 32), (2, 16, 32), (2, 32, 32)] {
        let words = [1234, -5678, -32768, 32767, -1, 0];
        let c = capture(Protocol::I2s, &[("format", format), ("bits", bits as u32)], i2s(format, &words, bits, slot), 1e-8);
        // The first slot begins with the record, so its select edge may be missing.
        let (result, _) = c.decode(Front::Digital).unwrap();
        let seen: Vec<_> = result.events.iter().filter(|e| e.kind == Kind::Sample).map(|e| (e.lane, e.value_text())).collect();
        let expected: Vec<_> = words.iter().enumerate().map(|(i, w)| ((i % 2) as u8, w.to_string())).collect();
        assert_eq!(seen, expected[6 - seen.len()..], "{format} {bits} {slot}");
        assert!(seen.len() >= 5);
        for front in [Front::Analog, Front::Mixed] {
            assert_eq!(texts(&c.decode(front).unwrap().0), texts(&result), "{front:?}");
        }
    }
    let short = capture(Protocol::I2s, &[("bits", 24)], i2s(0, &[1, 2, 3], 16, 16), 1e-8);
    assert!(short.texts().iter().any(|t| t.ends_with("short word")));
}

// ---- SWD

struct Swd(Wire);
impl Swd {
    fn bits(&mut self, bits: impl IntoIterator<Item = bool>) {
        for bit in bits {
            self.0.set(0, false).set(1, bit).hold(8).set(0, true).hold(8);
        }
    }
    fn request(&mut self, access_port: bool, read: bool, address: u64, ack: u64) {
        let fields = u64::from(access_port) | u64::from(read) << 1 | address >> 2 << 2;
        let header = 0x81 | fields << 1 | u64::from(fields.count_ones() % 2) << 5;
        self.bits(lsb(header, 8).chain([true]).chain(lsb(ack, 3)));
    }
    fn data(&mut self, value: u64, spoil: bool) {
        self.bits(lsb(value, 32).chain([(value.count_ones() % 2 == 1) != spoil]));
    }
}

#[test]
fn swd_reset_transfers_acknowledgements_and_parity() {
    let mut s = Swd(Wire::idle(0, 32));
    s.bits([true; 52]);
    s.bits(lsb(0xE79E, 16));
    s.bits([true; 52]);
    s.bits([false; 4]);
    s.request(false, true, 0, 1);
    s.data(0x2BA0_1477, false);
    s.bits([true, false, false]);
    s.request(false, false, 8, 1);
    s.bits([true]);
    s.data(0x0100_00F0, false);
    s.bits([false; 3]);
    for ack in [2, 4] {
        s.request(true, true, 0xC, ack);
        s.bits([true, false, false]);
    }
    s.request(true, true, 0xC, 1);
    s.data(0xFFFF_FFFF, true);
    s.bits([true, false, false]);
    s.request(false, true, 4, 7);
    s.bits([true, false, false]);
    s.0.set(0, false).hold(40);
    capture(Protocol::Swd, &[], s.0, 1e-8).check(&[
        "Reset  line reset", "Sync  0xE79E  JTAG to SWD", "Reset  line reset",
        "Request  0xA5  DP read 0x0 DPIDR", "Acknowledge  0x1  OK   ACK", "Data  0x2BA01477",
        "Request  0xB1  DP write 0x8 SELECT", "Acknowledge  0x1  OK   ACK", "Data  0x010000F0",
        "Request  0x9F  AP read 0xC", "Acknowledge  0x2   NACK   WAIT",
        "Request  0x9F  AP read 0xC", "Acknowledge  0x4   NACK   FAULT",
        "Request  0x9F  AP read 0xC", "Acknowledge  0x1  OK   ACK", "Data  0xFFFFFFFF   parity",
        "Request  0x8D  DP read 0x4 CTRL/STAT", "Acknowledge  0x7   NACK   no response",
    ]);
}

// ---- WS2812

#[test]
fn ws2812_colours_pixels_and_reset() {
    let send = |w: &mut Wire, value: u64, bits: usize| {
        for bit in msb(value, bits) {
            let high = if bit { 16 } else { 7 };
            w.set(0, true).hold(high).set(0, false).hold(25 - high);
        }
    };
    let mut w = Wire::idle(0, 400);
    // Green first: orange FF8000 and blue 0000FF.
    send(&mut w, 0x80FF00, 24);
    send(&mut w, 0x0000FF, 24);
    w.hold(6000);
    send(&mut w, 0x123456, 24);
    send(&mut w, 0x5, 3);
    w.hold(6000);
    let c = capture(Protocol::Ws2812, &[], w, 5e-8);
    c.check(&[
        "Color  #FF8000  pixel 0", "Color  #0000FF  pixel 1", "Reset",
        "Color  #341256  pixel 0", "Partial word   incomplete pixel", "Reset",
    ]);
    let mut w = Wire::idle(0, 400);
    send(&mut w, 0x11223344, 32);
    w.hold(400);
    assert_eq!(capture(Protocol::Ws2812, &[("order", 2)], w, 5e-8).texts(), ["Color  #22113344  pixel 0"]);
}

// ---- PWM and DShot

#[test]
fn pwm_measures_and_dshot_checks_each_frame() {
    let mut w = Wire::idle(0, 50);
    for high in [250, 250, 750] {
        w.set(0, true).hold(high).set(0, false).hold(1000 - high);
    }
    w.set(0, true).hold(10).set(0, false).hold(50);
    let c = capture(Protocol::Pwm, &[], w, 1e-6);
    let texts = c.texts();
    assert_eq!(texts, ["Pulse  1.000 kHz 25.0 % 250.0 µs", "Pulse  1.000 kHz 25.0 % 250.0 µs", "Pulse  1.000 kHz 75.0 % 750.0 µs"]);
    let duty = |front| {
        let events = c.decode(front).unwrap().0.events;
        events.iter().map(|e| match e.detail { Detail::Pulse { period_s, high_s } => (high_s / period_s * 100.).round() as u32, _ => 0 }).collect::<Vec<_>>()
    };
    assert_eq!((duty(Front::Analog), duty(Front::Differential)), (vec![25, 25, 75], vec![25, 25, 75]));

    for (rate, invert) in [(150, 0), (300, 0), (600, 0), (300, 1)] {
        let unit = 24;
        let mut w = Wire::idle(0, 200);
        // 1046 without telemetry is the usual worked example: 1000001011000110.
        for (value, bits) in [(0x82C6u64, 16), (0x82C7, 16), (0x0011, 16), (0x1, 5)] {
            let value = if invert != 0 && bits == 16 { value ^ 0xF } else { value };
            for bit in msb(value, bits) {
                let high = if bit { 18 } else { 9 };
                w.set(0, true).hold(high).set(0, false).hold(unit - high);
            }
            w.hold(200);
        }
        if invert != 0 {
            w.levels.iter_mut().for_each(|v| *v ^= 1);
        }
        let [good, bad, stop] = [0x82C6, 0x82C7, 0x0011].map(|v| if invert != 0 { v ^ 0xF } else { v });
        capture(Protocol::Pwm, &[("mode", rate), ("invert", invert)], w, 1. / (f64::from(rate) * 1000. * unit as f64)).check(&[
            &format!("Frame  0x{good:04X}  throttle 998"),
            &format!("Frame  0x{bad:04X}  throttle 998   CRC-4"),
            &format!("Frame  0x{stop:04X}  motor stop telemetry"),
            "Partial word   incomplete frame",
        ]);
    }
}

// ---- JTAG

struct Jtag(Wire);
impl Jtag {
    fn clock(&mut self, tms: bool, tdi: bool, tdo: bool) {
        self.0.set(0, false).set(1, tms).set(2, tdi).set(3, tdo).hold(8).set(0, true).hold(8);
    }
    fn walk(&mut self, tms: &[u8]) {
        tms.iter().for_each(|t| self.clock(*t != 0, true, true));
    }
    /// From Run-Test/Idle through one scan and back. The last bit leaves the shift state.
    fn scan(&mut self, instruction: bool, bits: usize, tdi: u128, tdo: u128, pause_after: usize) {
        self.walk(if instruction { &[1, 1, 0, 0] } else { &[1, 0, 0] });
        for i in 0..bits {
            let pause = i + 1 == pause_after;
            self.clock(i + 1 == bits || pause, tdi >> i & 1 != 0, tdo >> i & 1 != 0);
            if pause {
                self.walk(&[0, 0, 1, 0]);
            }
        }
        self.walk(&[1, 0]);
    }
}

#[test]
fn jtag_scans_pauses_resets_and_states() {
    let mut j = Jtag(Wire::idle(0, 32));
    j.walk(&[1, 1, 1, 1, 1, 0]);
    j.scan(true, 4, 0xE, 0x1, 0);
    j.scan(false, 32, 0, 0x4BA0_0477, 0);
    // The access port register of an ARM debug port is 35 bits long.
    j.scan(false, 35, 0x5_1234_5678, 0x2_0000_0001, 20);
    j.scan(false, 70, 0x2A_0123_4567_89AB_CDEF, 0x15_FFFF_0000_FFFF_0000, 0);
    j.0.set(0, false).hold(40);
    let scans = [
        "2: Reset  Test-Logic-Reset",
        "Command  0xE  IR", "1: Command  0x1  IR",
        "Data  0x00000000  DR", "1: Data  0x4BA00477  DR",
        "Data  0x512345678  DR", "1: Data  0x200000001  DR",
        "Data  0x8123456789ABCDEF  DR", "1: Data  0x55FFFF0000FFFF0000  DR",
        "Data  0x2A  DR continued", "1: Data  0x15  DR continued",
    ];
    let mut scans = scans.map(String::from);
    // The first 64 bits of the long scan.
    (scans[7], scans[8]) = ("Data  0x0123456789ABCDEF  DR".into(), "1: Data  0xFFFF0000FFFF0000  DR".into());
    let scans: Vec<&str> = scans.iter().map(String::as_str).collect();
    capture(Protocol::Jtag, &[("from", 1)], Wire { levels: j.0.levels.clone(), now: 0 }, 1e-8).check(&scans);

    let mut j = Jtag(Wire::idle(0, 32));
    j.scan(true, 5, 0x1F, 0x01, 0);
    j.walk(&[1, 0, 0, 0, 0]);
    let (levels, now) = (j.0.levels, j.0.now);
    let all = capture(Protocol::Jtag, &[("states", 1)], Wire { levels: levels.clone(), now }, 1e-8).texts();
    let states: Vec<_> = all.iter().filter_map(|t| t.strip_prefix("2: State  ")).collect();
    assert_eq!(states, [
        "Run-Test/Idle", "Select-DR-Scan", "Select-IR-Scan", "Capture-IR", "Shift-IR", "Exit1-IR", "Update-IR",
        "Run-Test/Idle", "Select-DR-Scan", "Capture-DR", "Shift-DR",
    ]);
    // The record ends inside the last scan. Without a reset, no scan can be placed.
    assert!(all.contains(&"Data  0x3  DR   capture ended".to_owned()), "{all:?}");
    assert_eq!(capture(Protocol::Jtag, &[("from", 1)], Wire { levels, now }, 1e-8).texts(), [""; 0]);
}

// ---- USB

/// The remainder of a plain polynomial division, for bits in the order they are sent.
fn remainder(bits: &[bool], width: usize, polynomial: u64, start: u64) -> u64 {
    bits.iter().fold(start, |r, bit| {
        let out = (r >> (width - 1) & 1 != 0) != *bit;
        (r << 1 ^ if out { polynomial } else { 0 }) & ((1 << width) - 1)
    })
}

struct Usb {
    wire: Wire,
    /// D+ is high while a full-speed bus rests, D- at low speed.
    full: bool,
    unit: usize,
}
impl Usb {
    fn new(full: bool, unit: usize) -> Self {
        Self { wire: Wire::idle(if full { 1 } else { 2 }, 60 * unit), full, unit }
    }
    fn line(&mut self, j: bool) {
        // One line switches a sample before the other.
        let plus = j == self.full;
        self.wire.set(0, plus).hold(1).set(1, !plus).hold(self.unit - 1);
    }
    /// Sync, then the bits with a zero stuffed after six ones, unless `stuff` is false.
    fn bits(&mut self, bits: &[bool], stuff: bool) {
        let (mut j, mut ones) = (true, 0);
        for bit in lsb(0x80, 8).chain(bits.iter().copied()) {
            j ^= !bit;
            self.line(j);
            ones = if bit { ones + 1 } else { 0 };
            if ones == 6 && stuff {
                j = !j;
                self.line(j);
                ones = 0;
            }
        }
    }
    fn end(&mut self) {
        let unit = self.unit;
        self.wire.set(0, false).set(1, false).hold(2 * unit);
        self.wire.set(if self.full { 0 } else { 1 }, true).hold(10 * unit);
    }
    fn packet(&mut self, bits: &[bool]) {
        self.bits(bits, true);
        self.end();
    }
}
fn usb_token(pid: u64, value: u64, spoil: bool) -> Vec<bool> {
    let fields: Vec<bool> = lsb(value, 11).collect();
    let crc = !remainder(&fields, 5, 0x05, 0x1F) & 0x1F;
    lsb(pid, 8).chain(fields).chain(msb(crc ^ u64::from(spoil), 5)).collect()
}
fn usb_data(pid: u64, data: &[u8], spoil: bool) -> Vec<bool> {
    let fields: Vec<bool> = data.iter().flat_map(|b| lsb((*b).into(), 8)).collect();
    let crc = !remainder(&fields, 16, 0x8005, 0xFFFF) & 0xFFFF;
    lsb(pid, 8).chain(fields).chain(msb(crc ^ u64::from(spoil), 16)).collect()
}

#[test]
fn usb_transactions_at_both_speeds() {
    // A setup token to address and endpoint zero is 2D 00 10 on every bus analyser.
    assert_eq!(usb_token(0x2D, 0, false), lsb(0x10_002D, 24).collect::<Vec<_>>());
    let request = [0x80, 0x06, 0x00, 0x01, 0x00, 0x00, 0x40, 0x00];
    for (full, dt) in [(true, 1. / 192e6), (false, 1. / 24e6)] {
        let mut u = Usb::new(full, 16);
        u.packet(&usb_token(0x2D, 0, false));
        u.packet(&usb_data(0xC3, &request, false));
        u.packet(&lsb(0xD2, 8).collect::<Vec<_>>());
        u.packet(&usb_token(0x69, 0x05 | 0x1 << 7, false));
        // Ones across bytes need stuffing.
        u.packet(&usb_data(0x4B, &[0xFF, 0xFF, 0x3F], false));
        u.packet(&lsb(0x5A, 8).collect::<Vec<_>>());
        u.packet(&usb_token(0xA5, 0x53A, false));
        let c = capture(Protocol::Usb, &[], u.wire, dt);
        let texts = c.texts();
        let crcs: Vec<_> = texts.iter().filter(|t| t.starts_with("CRC")).cloned().collect();
        assert_eq!((crcs.len(), crcs[0].as_str(), crcs[1].as_str()), (5, "CRC  0x02", "CRC  0x94DD"));
        c.check(&[
            "Sync  0x80", "Command  0x2D  SETUP", "ID  0x00  address", "Control  0x0  endpoint", &crcs[0], "Stop  EOP",
            "Sync  0x80", "Command  0xC3  DATA0",
            "Data  0x80", "Data  0x06", "Data  0x00", "Data  0x01", "Data  0x00", "Data  0x00", "Data  0x40", "Data  0x00", &crcs[1], "Stop  EOP",
            "Sync  0x80", "Acknowledge  0xD2  ACK", "Stop  EOP",
            "Sync  0x80", "Command  0x69  IN", "ID  0x05  address", "Control  0x1  endpoint", &crcs[2], "Stop  EOP",
            "Sync  0x80", "Command  0x4B  DATA1", "Data  0xFF", "Data  0xFF", "Data  0x3F", &crcs[3], "Stop  EOP",
            "Sync  0x80", "Acknowledge  0x5A  NAK", "Stop  EOP",
            "Sync  0x80", "Command  0xA5  SOF", "Frame  0x53A  frame number", &crcs[4], "Stop  EOP",
        ]);
        assert_eq!(c.decode(Front::Analog).unwrap().0.note, if full { "full speed" } else { "low speed" });
    }
}

#[test]
fn usb_checksum_stuffing_identifier_and_reset_errors() {
    let mut u = Usb::new(true, 16);
    u.packet(&usb_token(0xE1, 0x123, true));
    u.packet(&usb_data(0xC3, &[1, 2], true));
    u.packet(&lsb(0xD3, 8).collect::<Vec<_>>());
    u.bits(&usb_data(0xC3, &[0x55, 0xFF, 0xFF], false), false);
    u.end();
    u.wire.set(0, false).hold(16 * 60).set(0, true).hold(16 * 20);
    u.packet(&lsb(0x1E, 8).collect::<Vec<_>>());
    u.bits(&usb_data(0x4B, &[7], false)[..12], true);
    let c = capture(Protocol::Usb, &[], u.wire, 1. / 192e6);
    let texts = c.texts();
    let bad: Vec<_> = texts.iter().filter(|t| t.contains("   ") || t.starts_with("Reset")).map(String::as_str).collect();
    assert!(bad[0].starts_with("CRC") && bad[0].ends_with("CRC-5") && bad[1].ends_with("CRC-16"), "{bad:?}");
    assert_eq!(bad[2..4], ["Command  0xD3   packet identifier", "Bus error   bit stuffing"]);
    assert!(bad[4].starts_with("Reset  5.0"), "{bad:?}");
    assert_eq!(bad[5..], ["Partial word   capture ended"]);
    assert!(texts.contains(&"Data  0x55".to_owned()) && texts.contains(&"Acknowledge  0x1E  STALL".to_owned()));
    for front in [Front::Analog, Front::Mixed, Front::Differential] {
        assert_eq!(texts_of(&c, front), texts, "{front:?}");
    }

    // A hub passes on a low-speed packet after this one, eight times slower on the same levels.
    let mut u = Usb::new(true, 8);
    u.bits(&lsb(0x3C, 8).collect::<Vec<_>>(), true);
    u.line(true);
    u.wire.hold(8 * 8);
    u.unit = 64;
    u.packet(&usb_token(0x69, 0x81, false));
    let texts = capture(Protocol::Usb, &[("speed", 2)], u.wire, 1. / 96e6).texts();
    assert_eq!(texts[..5], ["Sync  0x80", "Command  0x3C  PRE", "Sync  0x80", "Command  0x69  IN", "ID  0x01  address"]);
}
fn texts_of(c: &Capture, front: Front) -> Vec<String> {
    texts(&c.decode(front).unwrap().0)
}

// ---- CAN FD

/// What to spoil in a frame.
#[derive(Clone, Copy, PartialEq)]
enum Spoil {
    Nothing,
    Crc,
    StuffCount,
    FixedStuff,
}
/// A CAN FD frame as sent. The second value tells the bits that run at the data rate.
fn can_fd_bits(id: u64, extended: bool, switch: bool, data: &[u8], iso: bool, spoil: Spoil) -> Vec<(bool, bool)> {
    let code = [0, 1, 2, 3, 4, 5, 6, 7, 8, 12, 16, 20, 24, 32, 48, 64].iter().position(|n| *n == data.len()).unwrap();
    let mut bits = vec![false];
    if extended {
        bits.extend(msb(id >> 18, 11).chain([true, true]).chain(msb(id, 18)).chain([false]));
    } else {
        bits.extend(msb(id, 11).chain([false, false]));
    }
    bits.extend([true, false, switch]);
    let arbitration = bits.len();
    bits.push(false);
    bits.extend(msb(code as u64, 4).chain(data.iter().flat_map(|b| msb((*b).into(), 8))));
    let (mut sent, mut stuffed, mut fast) = (Vec::new(), 0u64, 0);
    for (i, bit) in bits.iter().enumerate() {
        if i == arbitration {
            fast = sent.len();
        }
        sent.push(*bit);
        // The fixed stuff bit takes the place of one after the last data bit.
        if i + 1 < bits.len() && sent.len() >= 5 && sent[sent.len() - 5..].iter().all(|b| b == bit) {
            sent.push(!bit);
            stuffed += 1;
        }
    }
    let (width, polynomial) = if data.len() <= 16 { (17, 0x1685B) } else { (21, 0x102899) };
    let mut tail = Vec::new();
    let mut start = 0;
    if iso {
        let gray: u64 = [0b000, 0b001, 0b011, 0b010, 0b110, 0b111, 0b101, 0b100][(stuffed % 8) as usize];
        let count = gray << 1 | u64::from(gray.count_ones() % 2);
        tail.extend(msb(if spoil == Spoil::StuffCount { count ^ 1 } else { count }, 4));
        start = 1 << (width - 1);
    }
    let covered: Vec<bool> = sent.iter().chain(&tail).copied().collect();
    let crc = remainder(&covered, width, polynomial, start);
    tail.extend(msb(crc ^ u64::from(spoil == Spoil::Crc), width));
    for four in tail.chunks(4) {
        let stuff = !sent[sent.len() - 1];
        sent.push(stuff != (spoil == Spoil::FixedStuff));
        sent.extend(four);
    }
    let slow = sent.len();
    sent.extend([true, false, true]);
    sent.extend([true; 10]);
    sent.into_iter().enumerate().map(|(i, bit)| (bit, switch && (fast..slow).contains(&i))).collect()
}
/// Draws frames with 64 samples per nominal bit and 16 per data bit, both sampled at 75 %.
fn can_fd(w: &mut Wire, bits: &[(bool, bool)]) {
    for (i, (bit, fast)) in bits.iter().enumerate() {
        let next = bits.get(i + 1).is_some_and(|b| b.1);
        let samples = match (fast, next) {
            (false, true) => 48 + 4,
            (false, false) => 64,
            (true, _) => 16,
        };
        // The bit after the data phase starts at its rate and ends at the nominal one.
        let after = i > 0 && bits[i - 1].1 && !fast;
        w.set(0, *bit).hold(if after { 12 + 16 } else { samples });
    }
}

#[test]
fn can_checksums_match_their_published_check_values() {
    // The remainder of the digits 1 to 9 from a zero start.
    let digits: Vec<bool> = b"123456789".iter().flat_map(|b| msb((*b).into(), 8)).collect();
    let check = |i: usize| remainder(&digits, can::CRCS[i].0 as usize, can::CRCS[i].1.into(), 0);
    assert_eq!([check(0), check(1), check(2)], [0x059E, 0x04F03, 0x0ED841]);
}

#[test]
fn can_fd_rate_switch_lengths_and_both_checksums() {
    let long: Vec<u8> = (0..64).map(|i: u8| if i % 8 < 4 { 0 } else { i.wrapping_mul(37) }).collect();
    let mut w = Wire::idle(1, 1200);
    can_fd(&mut w, &can_fd_bits(0x123, false, true, &[0x11, 0, 0, 0xFF, 0xFF], true, Spoil::Nothing));
    can_fd(&mut w, &can_fd_bits(0x18DA_F110, true, true, &long[..12], true, Spoil::Nothing));
    can_fd(&mut w, &can_fd_bits(0x7F0, false, true, &long, true, Spoil::Nothing));
    can_fd(&mut w, &can_fd_bits(0x040, false, false, &long[..20], true, Spoil::Nothing));
    // A classic frame on the same bus.
    w.bits(0, can_bits(0x2A, false, false, &[7], false, true), 64);
    w.hold(800);
    let c = capture(Protocol::CanFd, &[], w, 1. / 32e6);
    let texts = c.texts();
    let bytes = |n: usize| long[..n].iter().map(|b| format!("Data  0x{b:02X}"));
    let sums: Vec<&String> = texts.iter().filter(|t| t.starts_with("CRC") || t.starts_with("Checksum")).collect();
    assert_eq!(sums.len(), 9, "{texts:?}");
    for (sum, name) in sums.iter().zip(["count", "CRC-17", "count", "CRC-17", "count", "CRC-21", "count", "CRC-21"]) {
        assert!(sum.ends_with(name) && !sum.contains("   "), "{sum}");
    }
    let mut expected: Vec<String> = Vec::new();
    let mut frame = |id: &str, flags: Option<&str>, length: &str, data: Vec<String>, sums: &[&String]| {
        expected.extend(["Start".into(), format!("ID  {id}")]);
        expected.extend(flags.map(|f| format!("Control  {f}")));
        expected.push(format!("Control  {length}"));
        expected.extend(data);
        expected.extend(sums.iter().map(|s| s.to_string()));
        expected.push("Acknowledge   ACK".into());
    };
    let switched = Some("0x2  FD rate switch");
    frame("0x123", switched, "0x5  5 bytes", [0x11, 0, 0, 0xFF, 0xFF].map(|b| format!("Data  0x{b:02X}")).into(), &sums[..2]);
    frame("0x18DAF110", switched, "0x9  12 bytes", bytes(12).collect(), &sums[2..4]);
    frame("0x7F0", switched, "0xF  64 bytes", bytes(64).collect(), &sums[4..6]);
    frame("0x040", Some("0x0  FD"), "0xB  20 bytes", bytes(20).collect(), &sums[6..8]);
    frame("0x02A", None, "0x1  length", vec!["Data  0x07".into()], &sums[8..]);
    c.check(&expected.iter().map(String::as_str).collect::<Vec<_>>());
    assert_eq!(c.decode(Front::Analog).unwrap().0.note, "measured 500000 and 2000000 bit/s");
}

#[test]
fn can_fd_reports_damaged_checksums_and_stuffing() {
    let last = |bits: Vec<(bool, bool)>, crc: u32| {
        let mut w = Wire::idle(1, 1200);
        can_fd(&mut w, &bits);
        w.hold(1200);
        let params = [("bitrate", 500_000), ("data_bitrate", 2_000_000), ("crc", crc)];
        let texts = capture(Protocol::CanFd, &params, w, 1. / 32e6).texts();
        texts.into_iter().filter(|t| t.contains("   ")).collect::<Vec<_>>()
    };
    let bits = |bytes: usize, iso: bool, spoil: Spoil| can_fd_bits(0x55, false, true, &[0xA0; 64][..bytes], iso, spoil);
    let ends = |errors: Vec<String>, wanted: &[&str]| {
        assert_eq!(errors.len(), wanted.len(), "{errors:?}");
        assert!(errors.iter().zip(wanted).all(|(e, w)| e.ends_with(w)), "{errors:?}");
    };
    ends(last(bits(16, true, Spoil::Nothing), 0), &["ACK"]);
    ends(last(bits(16, true, Spoil::Crc), 0), &["   CRC-17", "ACK"]);
    ends(last(bits(32, true, Spoil::Crc), 0), &["   CRC-21", "ACK"]);
    ends(last(bits(16, true, Spoil::StuffCount), 0), &["   stuff count", "ACK"]);
    ends(last(bits(8, true, Spoil::FixedStuff), 0), &["   bit stuffing"]);
    ends(last(bits(16, false, Spoil::Nothing), 1), &["ACK"]);
    ends(last(bits(32, false, Spoil::Nothing), 1), &["ACK"]);
}

// ---- QSPI

/// One transaction. Each step sends the bits of a value over so many lines, high bits first.
fn flash(w: &mut Wire, steps: &[(usize, u64, usize)]) {
    w.set(5, false).hold(8);
    for &(lines, value, bits) in steps {
        for k in (0..bits / lines).rev() {
            for line in 0..lines {
                w.set(1 + line, value >> (k * lines + line) & 1 != 0);
            }
            w.hold(8).set(0, true).hold(8).set(0, false);
        }
    }
    w.hold(8).set(5, true).hold(60);
}

#[test]
fn qspi_reads_in_every_width_and_known_opcodes() {
    let mut w = Wire::idle(1 << 5, 40);
    flash(&mut w, &[(1, 0x06, 8)]);
    // The flash answers on the second line, bit by bit.
    let answer = |v: u64, bits: usize| (0..bits).fold(0, |all, i| all | (v >> i & 1) << (2 * i + 1));
    flash(&mut w, &[(1, 0x9F, 8), (2, answer(0xEF4018, 24), 48)]);
    flash(&mut w, &[(1, 0x03, 8), (1, 0x012345, 24), (2, answer(0xA5, 8), 16)]);
    flash(&mut w, &[(1, 0x02, 8), (1, 0x000100, 24), (1, 0xC3, 8)]);
    flash(&mut w, &[(1, 0x20, 8), (1, 0x00F000, 24)]);
    flash(&mut w, &[(1, 0x3B, 8), (1, 0x000010, 24), (1, 0, 8), (2, 0x96A5, 16)]);
    flash(&mut w, &[(1, 0x6B, 8), (1, 0x000020, 24), (1, 0, 8), (4, 0x5AF0, 16)]);
    flash(&mut w, &[(1, 0xBB, 8), (2, 0x000030, 24), (2, 0xF0, 8), (2, 0x3C, 8)]);
    // The mode byte keeps the read going, so the next transaction has no opcode.
    flash(&mut w, &[(1, 0xEB, 8), (4, 0x123456, 24), (4, 0xA5, 8), (4, 0, 16), (4, 0xDEAD, 16)]);
    flash(&mut w, &[(4, 0x123458, 24), (4, 0xFF, 8), (4, 0, 16), (4, 0xBE, 8)]);
    flash(&mut w, &[(1, 0x05, 8), (2, answer(0x02, 8), 16)]);
    capture(Protocol::Qspi, &[], w, 1e-8).check(&[
        "Command  0x06  Write enable",
        "Command  0x9F  JEDEC ID", "1: Data  0xEF", "1: Data  0x40", "1: Data  0x18",
        "Command  0x03  Read", "Control  0x012345  address", "1: Data  0xA5",
        "Command  0x02  Page program", "Control  0x000100  address", "Data  0xC3",
        "Command  0x20  Sector erase", "Control  0x00F000  address",
        "Command  0x3B  Dual output read", "Control  0x000010  address", "Control  dummy", "1: Data  0x96", "1: Data  0xA5",
        "Command  0x6B  Quad output read", "Control  0x000020  address", "Control  dummy", "1: Data  0x5A", "1: Data  0xF0",
        "Command  0xBB  Dual I/O read", "Control  0x000030  address", "Control  0xF0  mode", "1: Data  0x3C",
        "Command  0xEB  Quad I/O read", "Control  0x123456  address", "Control  0xA5  continuous read", "Control  dummy", "1: Data  0xDE", "1: Data  0xAD",
        "Control  0x123458  address", "Control  0xFF  mode", "Control  dummy", "1: Data  0xBE",
        "Command  0x05  Read status", "1: Data  0x02",
    ]);
}

#[test]
fn qspi_settings_describe_unknown_opcodes_and_missing_lines() {
    let mut w = Wire::idle(1 << 5, 40);
    flash(&mut w, &[(1, 0xE7, 8), (4, 0x00AB_CDEF, 24), (4, 0, 8), (4, 0x1234, 16)]);
    flash(&mut w, &[(1, 0xB7, 8)]);
    flash(&mut w, &[(1, 0x03, 8), (1, 0x0112_2334, 32), (1, 0x5, 3)]);
    let mut c = capture(Protocol::Qspi, &[("lanes", 144), ("address", 24), ("dummy", 2)], w, 1e-8);
    c.config.set("address", 24).unwrap();
    assert_eq!(c.texts()[..5], ["Command  0xE7", "Control  0xABCDEF  address", "Control  dummy", "Data  0x12", "Data  0x34"]);
    c.config.set("address", 0).unwrap();
    let texts = c.texts();
    assert_eq!(texts[texts.len() - 4..], ["Command  0xB7  Enter 4-byte mode", "Command  0x03  Read", "Control  0x01122334  address", "Partial word   select released"]);
    let mut w = Wire::idle(1 << 5, 40);
    flash(&mut w, &[(1, 0x6B, 8), (1, 0, 24), (1, 0, 8), (4, 0x5A, 8)]);
    let mut c = capture(Protocol::Qspi, &[], w, 1e-8);
    c.config.pins[4] = PinSource::Unassigned;
    assert_eq!(c.texts(), ["Command  0x6B  Quad output read   needs IO2 and IO3"]);
}

// ---- Parallel

/// The pins that carry a word's bits, with bit 0 on pin 2 and the top two on pins 1 and 0.
fn parallel_levels(word: u16) -> u16 {
    word << 2 | (word >> 14 & 1) << 1 | word >> 15
}

#[test]
fn parallel_words_at_clock_edges_and_changes() {
    let words = [0x3u16, 0xA, 0x5, 0x5, 0xF];
    for (clock, edges) in [(1, 1), (2, 1), (3, 2)] {
        let mut w = Wire::idle(0, 40);
        w.set(0, clock == 2);
        // The enable covers all but the last word.
        w.set(1, true).hold(20);
        for (i, word) in words.iter().enumerate() {
            w.now = w.now & 3 | word << 2;
            w.set(1, i != 4);
            w.hold(10).set(0, clock != 2).hold(10);
            if edges == 1 {
                w.set(0, clock == 2).hold(4);
            } else {
                w.now = w.now & 3 | (word ^ 0xF) << 2;
                w.hold(10).set(0, false).hold(10);
            }
        }
        w.hold(40);
        let mut c = capture(Protocol::Parallel, &[("clock", clock), ("enable", 1), ("bits", 4)], w, 1e-8);
        for (i, pin) in c.config.pins.iter_mut().enumerate() {
            *pin = if i < 6 { PinSource::Logic(i as u8) } else { PinSource::Unassigned };
        }
        let expected = words[..4].iter().flat_map(|v| if edges == 1 { vec![*v] } else { vec![*v, v ^ 0xF] });
        let expected: Vec<_> = expected.map(|v| format!("Data  0x{v:X}")).collect();
        c.check(&expected.iter().map(String::as_str).collect::<Vec<_>>());
    }
}

#[test]
fn parallel_buses_of_eight_and_sixteen_bits() {
    let read = |pins: usize, params: &[(&str, u32)], levels: Vec<u16>| {
        let mut c = Config::new(Protocol::Parallel);
        params.iter().for_each(|(key, value)| c.set(key, *value).unwrap());
        for (i, pin) in c.pins.iter_mut().enumerate() {
            *pin = if i < pins { PinSource::Logic(i as u8) } else { PinSource::Unassigned };
        }
        let (bus, ..) = SampledBus::capture(&c.pins, &Frames::default(), &pod(levels, 1e-8)).unwrap();
        decode(&bus, &c).map(|r| texts(&r))
    };
    // Lines that switch at different times pass through 0xBEFF, which does not last.
    let words = [(0x1234u16, 20), (0xBEFF, 1), (0xBEEF, 20), (0x8001, 20), (0x4000, 20)];
    let levels: Vec<u16> = words.iter().flat_map(|(w, n)| vec![parallel_levels(*w); *n]).collect();
    let changes = [("clock", 0), ("bits", 16)];
    assert_eq!(read(16, &changes, levels.clone()).unwrap(), ["Data  0x1234", "Data  0xBEEF", "Data  0x8001", "Data  0x4000"]);
    assert_eq!(read(16, &[("clock", 0), ("bits", 16), ("settle", 1)], levels.clone()).unwrap().len(), 5);
    let clocked: Vec<u16> = [0x5Au16, 0xC3].iter().flat_map(|w| [w << 2, w << 2 | 1].map(|v| [v; 10])).flatten().collect();
    assert_eq!(read(10, &[], clocked).unwrap(), ["Data  0x5A", "Data  0xC3"]);
    assert!(read(16, &[("bits", 16)], levels.clone()).unwrap_err().contains("every change"));
    assert!(read(9, &[], levels).unwrap_err().ends_with("B7"));
}

// ---- Quadrature

/// Steps through the cycle that A leads, forward or back.
fn quadrature(w: &mut Wire, at: &mut usize, steps: i32, samples: usize) {
    for _ in 0..steps.abs() {
        *at = if steps > 0 { *at + 1 } else { *at + 3 } % 4;
        w.set(0, matches!(*at, 1 | 2)).set(1, matches!(*at, 2 | 3)).hold(samples);
    }
}

#[test]
fn quadrature_counts_turns_speed_index_and_lost_steps() {
    let mut w = Wire::idle(0, 100);
    let mut at = 0;
    quadrature(&mut w, &mut at, 6, 100);
    w.set(2, true).hold(30).set(2, false).hold(20);
    quadrature(&mut w, &mut at, -3, 100);
    // Both lines at once.
    w.now ^= 3;
    at = (at + 2) % 4;
    w.hold(100);
    quadrature(&mut w, &mut at, 1, 100);
    let wire = |w: &Wire| Wire { levels: w.levels.clone(), now: w.now };
    let read = |params: &[(&str, u32)], front| {
        let mut c = capture(Protocol::Quadrature, params, wire(&w), 1e-5);
        c.config.pins[2] = PinSource::Logic(2);
        let events = c.decode(front).unwrap().0.events;
        events.into_iter().map(|e| match e.detail {
            Detail::Step { clockwise, count, .. } => format!("{}{count}", if clockwise { "CW " } else { "CCW " }),
            Detail::Index { number, count } => format!("Z{number} {count}"),
            _ => e.error.into(),
        }).collect::<Vec<_>>()
    };
    let x4 = ["CW 1", "CW 2", "CW 3", "CW 4", "CW 5", "CW 6", "Z1 6", "CCW -1", "CCW -2", "CCW -3", "invalid transition", "CW -2"];
    for front in [Front::Digital, Front::Analog] {
        assert_eq!(read(&[], front), x4, "{front:?}");
    }
    // Lines sampled by two clocks never change in the same sample.
    assert_eq!(read(&[], Front::Mixed)[..10], x4[..10]);
    assert_eq!(read(&[("index", 1)], Front::Digital)[7..], ["CCW 5", "CCW 4", "CCW 3", "invalid transition", "CW 4"]);
    assert_eq!(read(&[("count", 2)], Front::Digital), ["CW 1", "CW 2", "CW 3", "Z1 3", "CCW -1", "invalid transition"]);
    assert_eq!(read(&[("count", 1), ("direction", 1)], Front::Digital), ["CCW -1", "CCW -2", "Z1 -2", "CW 1", "invalid transition"]);
    // A step each millisecond, 96 to a turn.
    let c = capture(Protocol::Quadrature, &[], wire(&w), 1e-5);
    assert_eq!(c.texts()[1], "Step  CW count 2 1000.0 steps/s 625.0 rpm");
}

// ---- Infrared

/// Draws marks and spaces in microseconds on a line that rests high, as a receiver's does.
fn infrared(w: &mut Wire, times: &[u32], per_us: f64) {
    for (i, us) in times.iter().enumerate() {
        w.set(0, i % 2 == 1).hold((f64::from(*us) * per_us) as usize);
    }
    w.set(0, true);
}
fn nec(bytes: [u8; 4]) -> Vec<u32> {
    let bits = bytes.into_iter().flat_map(|b| lsb(b.into(), 8)).flat_map(|b| [560, if b { 1690 } else { 560 }]);
    [9000, 4500].into_iter().chain(bits).chain([560]).collect()
}
fn sirc(word: u64, bits: usize) -> Vec<u32> {
    [2400].into_iter().chain(lsb(word, bits).flat_map(|b| [600, if b { 1200 } else { 600 }])).collect()
}
/// Halves of 889 µs, joined where the level stays. The first is a space nobody sees.
fn rc5(word: u64) -> Vec<u32> {
    let halves: Vec<bool> = msb(word, 14).flat_map(|b| [!b, b]).collect();
    let mut times: Vec<u32> = halves[1..].chunk_by(|a, b| a == b).map(|h| 889 * h.len() as u32).collect();
    if times.len() % 2 == 0 {
        times.pop();
    }
    times
}

#[test]
fn infrared_remotes_are_told_apart_and_checked() {
    let mut w = Wire::idle(1, 3000);
    let rest = 1500;
    let frames = [
        nec([0x04, 0xFB, 0x08, 0xF7]),
        vec![9000, 2250, 560],
        nec([0x34, 0x12, 0x15, 0xEA]),
        nec([0x04, 0xFB, 0x08, 0xF6]),
        // Start bits, toggle, address 5, command 35.
        rc5(0b11_1_00101_110101),
        rc5(0b10_0_00101_000001),
        sirc(1 << 7 | 0x15, 12),
        sirc(0xA7 << 7 | 0x2E, 15),
        sirc(0x9C << 12 | 0x1A << 7 | 0x33, 20),
        sirc(0, 9),
    ];
    for times in &frames {
        infrared(&mut w, times, 0.05);
        w.hold(rest);
    }
    let expected = [
        "Sync  NEC", "ID  0x04  address", "Command  0x08",
        "Repeat  NEC",
        "Sync  NEC", "ID  0x1234  extended address", "Command  0x15",
        "Sync  NEC", "ID  0x04  address", "Command  0x08   inverted command",
        "Sync  RC-5", "Control  0x1  toggle", "ID  0x05  address", "Command  0x35",
        "Sync  RC-5X", "Control  0x0  toggle", "ID  0x05  address", "Command  0x41",
        "Sync  SIRC-12", "Command  0x15", "ID  0x01  address",
        "Sync  SIRC-15", "Command  0x2E", "ID  0xA7  address",
        "Sync  SIRC-20", "Command  0x33", "ID  0x1A  address", "ID  0x9C  extended",
        "Bus error   incomplete frame",
    ];
    capture(Protocol::Infrared, &[], w, 20e-6).check(&expected);

    // A photodiode shows the 38 kHz carrier itself, and a set protocol accepts no other.
    let mut w = Wire::idle(0, 20_000);
    for (i, us) in nec([0x04, 0xFB, 0x08, 0xF7]).into_iter().enumerate() {
        let from = w.levels.len();
        w.hold(us as usize);
        if i % 2 == 0 {
            w.levels[from..].iter_mut().enumerate().for_each(|(k, v)| *v = u16::from(k % 26 < 9));
        }
    }
    w.hold(20_000);
    let mut c = capture(Protocol::Infrared, &[], w, 1e-6);
    assert_eq!(c.texts(), expected[..3]);
    c.config.set("protocol", 3).unwrap();
    assert_eq!(c.texts(), ["Bus error   no SIRC leader"]);
}

// ---- Manchester

/// Halves of ten samples. `one_rises` tells the convention.
fn manchester(w: &mut Wire, bits: impl IntoIterator<Item = bool>, one_rises: bool) {
    for bit in bits {
        w.bits(0, [bit != one_rises, bit == one_rises], 10);
    }
}

#[test]
fn manchester_conventions_word_sizes_and_violations() {
    // 20 samples a bit at 100 kbit/s.
    let dt = 1. / 2e6;
    for convention in [0, 1] {
        for idle in [false, true] {
            let mut w = Wire::idle(idle.into(), 200);
            for bytes in [[0xA5u64, 0x3C, 0x00], [0xFF, 0x81, 0x7E]] {
                manchester(&mut w, bytes.into_iter().flat_map(|b| msb(b, 8)), convention == 0);
                w.set(0, idle).hold(200);
            }
            let c = capture(Protocol::Manchester, &[("convention", convention)], w, dt);
            c.check(&["Data  0xA5", "Data  0x3C", "Data  0x00", "Data  0xFF", "Data  0x81", "Data  0x7E"]);
            assert_eq!(c.decode(Front::Analog).unwrap().0.note, "measured 100000 bit/s");
        }
    }
    let mut w = Wire::idle(0, 200);
    manchester(&mut w, lsb(0xBEEF, 16), true);
    // A bit without its middle edge, then the next word.
    w.set(0, !(0xBEEF_u64 >> 15 & 1 != 0)).hold(20);
    manchester(&mut w, lsb(0x1234, 16).chain([true, false, true]), true);
    w.set(0, false).hold(200);
    let c = capture(Protocol::Manchester, &[("bitrate", 100_000), ("bits", 16), ("order", 1)], w, dt);
    c.check(&["Data  0xBEEF", "Bus error   phase violation", "Data  0x1234", "Partial word  0x5   incomplete word"]);
}

// ---- MDIO

fn mdio(w: &mut Wire, preamble: usize, bits: impl IntoIterator<Item = bool>) {
    for bit in std::iter::repeat_n(true, preamble).chain(bits) {
        w.set(0, false).set(1, bit).hold(10).set(0, true).hold(10);
    }
    w.set(0, false).set(1, true).hold(20);
}
/// Start, operation, the two addresses, the turnaround and the data.
fn mdio_frame(start: u64, operation: u64, phy: u64, register: u64, turn: u64, data: u64) -> impl Iterator<Item = bool> {
    msb(start << 30 | operation << 28 | phy << 23 | register << 18 | turn << 16 | data, 32)
}

#[test]
fn mdio_clause_22_and_45_frames() {
    let mut w = Wire::idle(2, 60);
    mdio(&mut w, 32, mdio_frame(1, 2, 0x01, 0x02, 0b10, 0x0141));
    mdio(&mut w, 32, mdio_frame(1, 1, 0x01, 0x00, 0b10, 0x8000));
    mdio(&mut w, 32, mdio_frame(1, 2, 0x1F, 0x11, 0b11, 0xFFFF));
    mdio(&mut w, 32, mdio_frame(0, 0, 0x03, 0x01, 0b10, 0xA001));
    mdio(&mut w, 32, mdio_frame(0, 2, 0x03, 0x07, 0b10, 0x1234));
    mdio(&mut w, 32, mdio_frame(0, 1, 0x03, 0x1E, 0b01, 0x5555));
    mdio(&mut w, 32, mdio_frame(1, 3, 0x03, 0x03, 0b10, 0xFFFF));
    mdio(&mut w, 32, mdio_frame(0, 3, 0x03, 0x03, 0b10, 0x00FF));
    // Too few ones, unless the setting allows it.
    mdio(&mut w, 8, mdio_frame(1, 2, 0x02, 0x01, 0b10, 0x796D));
    let mut c = capture(Protocol::Mdio, &[], w, 1e-8);
    let start = |clause: &'static str| ["Sync  preamble", clause];
    let mut expected = Vec::new();
    let mut frame = |clause, rest: &[&'static str]| {
        expected.extend(start(clause));
        expected.extend(rest);
    };
    let (c22, c45) = ("Start  Clause 22", "Start  Clause 45");
    frame(c22, &["Command  0x2  read", "ID  0x01  PHY", "Control  0x02  PHY ID 1", "Acknowledge  0x2   ACK", "Data  0x0141"]);
    frame(c22, &["Command  0x1  write", "ID  0x01  PHY", "Control  0x00  Control", "Acknowledge  0x2", "Data  0x8000"]);
    frame(c22, &["Command  0x2  read", "ID  0x1F  PHY", "Control  0x11  register", "Acknowledge  0x3   NACK   no response", "Data  0xFFFF"]);
    frame(c45, &["Command  0x0  address", "ID  0x03  port", "Control  0x01  PMA/PMD", "Acknowledge  0x2", "Data  0xA001"]);
    frame(c45, &["Command  0x2  post-read", "ID  0x03  port", "Control  0x07  Auto-negotiation", "Acknowledge  0x2   ACK", "Data  0x1234"]);
    frame(c45, &["Command  0x1  write", "ID  0x03  port", "Control  0x1E  Vendor", "Acknowledge  0x1   turnaround", "Data  0x5555"]);
    frame(c22, &["Command  0x3   invalid operation"]);
    frame(c45, &["Command  0x3  read", "ID  0x03  port", "Control  0x03  PCS", "Acknowledge  0x2   ACK", "Data  0x00FF"]);
    c.check(&expected);
    c.config.set("preamble", 1).unwrap();
    assert_eq!(c.texts().last().unwrap(), "Data  0x796D");
}

// ---- Modbus RTU

/// A frame and its checksum, at 20 samples per bit, then a silence of five characters.
fn modbus(w: &mut Wire, pin: usize, serial: Serial, body: &[u8], spoil: bool) {
    let bits: Vec<bool> = body.iter().flat_map(|b| lsb((*b).into(), 8)).collect();
    // The division leaves the checksum's high bit on the bit that is sent first.
    let crc = remainder(&bits, 16, 0x8005, 0xFFFF).reverse_bits() >> 48;
    let crc = (crc as u16 ^ u16::from(spoil)).to_le_bytes();
    body.iter().chain(&crc).for_each(|b| serial.send(w, pin, (*b).into()));
    w.hold(5 * 11 * serial.unit);
}

#[test]
fn modbus_requests_responses_exceptions_and_checksums() {
    // The published check value of the digits 1 to 9.
    assert_eq!(b"123456789".iter().fold(0xFFFF, |c, b| crc16_reflected(c, *b)), 0x4B37);
    let serial = Serial { parity: Some(false), ..SERIAL };
    let mut w = Wire::idle(3, 1500);
    modbus(&mut w, 0, serial, &[0x01, 0x03, 0x00, 0x00, 0x00, 0x0A], false);
    modbus(&mut w, 0, serial, &[0x01, 0x03, 0x04, 0x12, 0x34, 0xBE, 0xEF], false);
    modbus(&mut w, 0, serial, &[0x11, 0x01, 0x03, 0x00, 0x00, 0x18], false);
    modbus(&mut w, 0, serial, &[0x11, 0x01, 0x03, 0xCD, 0x6B, 0x05], false);
    modbus(&mut w, 0, serial, &[0x00, 0x10, 0x00, 0x01, 0x00, 0x01, 0x02, 0xCA, 0xFE], false);
    modbus(&mut w, 0, serial, &[0x01, 0x83, 0x02], false);
    modbus(&mut w, 0, serial, &[0x01, 0x06, 0x00, 0x07, 0x00, 0x03], true);
    serial.send(&mut w, 0, 0x55);
    w.hold(2000);
    let mut c = capture(Protocol::Modbus, &[("parity", 1)], w, 1. / (20. * 19_200.));
    c.check(&[
        "ID  0x01", "Command  0x03  Read holding registers", "Control  0x0000  start address", "Control  0x000A  quantity", "CRC  0xCDC5",
        "ID  0x01", "Command  0x03  Read holding registers", "Control  0x04  byte count", "Data  0x1234", "Data  0xBEEF", &c.texts()[10].clone(),
        "ID  0x11", "Command  0x01  Read coils", "Control  0x0300  start address", "Control  0x0018  quantity", &c.texts()[15].clone(),
        "ID  0x11", "Command  0x01  Read coils", "Control  0x03  byte count", "Data  0xCD", "Data  0x6B", "Data  0x05", &c.texts()[22].clone(),
        "ID  0x00  broadcast", "Command  0x10  Write multiple registers", "Control  0x0001  start address", "Control  0x0001  quantity",
        "Control  0x02  byte count", "Data  0xCAFE", &c.texts()[29].clone(),
        "ID  0x01", "Command  0x83  Read holding registers   exception", "Data  0x02  illegal data address", "CRC  0xF1C0",
        "ID  0x01", "Command  0x06  Write single register", "Control  0x0007  address", "Control  0x0003  value", &c.texts()[38].clone(),
        "Partial word   short frame",
    ]);
    let texts = c.texts();
    assert!([10, 15, 22, 29].iter().all(|i| texts[*i].starts_with("CRC") && !texts[*i].ends_with("CRC-16")) && texts[38].ends_with("   CRC-16"));
    assert_eq!(c.decode(Front::Digital).unwrap().0.note, "measured 19200 baud");
    // A record that starts inside a frame, and one wire for each direction.
    c.wire.levels.drain(..1500 + 30);
    assert_eq!(c.texts()[0], "Partial word   capture began inside");
    let mut w = Wire::idle(3, 1500);
    modbus(&mut w, 0, SERIAL, &[0x02, 0x05, 0x00, 0x01, 0xFF, 0x00], false);
    modbus(&mut w, 1, SERIAL, &[0x02, 0x05, 0x00, 0x01, 0xFF, 0x00], false);
    let mut c = capture(Protocol::Modbus, &[("baud", 9600)], w, 1. / (20. * 9600.));
    c.config.pins[1] = PinSource::Logic(1);
    let texts = c.texts();
    assert_eq!((texts.len(), texts[3].as_str(), texts[8].as_str()), (10, "Control  0xFF00  value", "1: Control  0xFF00  value"));
}

// ---- DMX512

#[test]
fn dmx_breaks_marks_start_codes_and_slots() {
    // 16 samples of 250 ns are one bit.
    let dt = 250e-9;
    let send = |w: &mut Wire, low: usize, high: usize, bytes: &[u8]| {
        w.set(0, false).hold(low).set(0, true).hold(high);
        bytes.iter().for_each(|b| Serial { unit: 16, stop: 32, ..SERIAL }.send(w, 0, (*b).into()));
        w.hold(100);
    };
    let mut w = Wire::idle(1, 200);
    // The end of a packet that began before the record has no known slots.
    SERIAL_DMX.send(&mut w, 0, 0x99);
    send(&mut w, 400, 48, &[0x00, 0xFF, 0x80, 0x00]);
    send(&mut w, 240, 16, &[0xCC, 0x01]);
    let c = capture(Protocol::Dmx, &[], w, dt);
    let full: Vec<u8> = (0..=513).map(|i| if i == 0 { 0 } else { (i % 251) as u8 }).collect();
    for front in [Front::Digital, Front::Analog, Front::Differential] {
        let seen = texts_of(&c, front);
        assert!(seen[0].starts_with("Break  ") && !seen[0].contains("short"), "{seen:?}");
        assert!(seen[1].starts_with("Sync  ") && !seen[1].contains("short"));
        assert_eq!(seen[2..6], ["Command  0x00  Dimmer", "Data  0xFF  slot 1", "Data  0x80  slot 2", "Data  0x00  slot 3"], "{front:?}");
        assert!(seen[6].ends_with("   short break") && seen[7].ends_with("   short mark"));
        assert_eq!(seen[8..], ["Command  0xCC  RDM", "Data  0x01  slot 1"]);
    }
    assert_eq!(c.texts()[..2], ["Break  100.0 µs", "Sync  12.00 µs"]);
    let mut w = Wire::idle(1, 200);
    send(&mut w, 400, 48, &full);
    let texts = capture(Protocol::Dmx, &[], w, dt).texts();
    assert_eq!(texts[514], format!("Data  0x{:02X}  slot 512", 512 % 251));
    assert!(texts[515].ends_with("slot 513   more than 512 slots"));
}
const SERIAL_DMX: Serial = Serial { bits: 8, parity: None, unit: 16, stop: 32 };

// ---- PS/2

/// A frame from the device: 40 samples of 1 µs for each half of the clock.
fn ps2(w: &mut Wire, byte: u64, spoil: bool) {
    let parity = (byte.count_ones() % 2 == 0) != spoil;
    for bit in [false].into_iter().chain(lsb(byte, 8)).chain([parity, true]) {
        w.set(1, bit).hold(20).set(0, false).hold(40).set(0, true).hold(20);
    }
    w.set(1, true).hold(600);
}
/// The host takes the clock and the data line, then the device clocks its byte out.
fn ps2_host(w: &mut Wire, byte: u64) {
    w.set(0, false).hold(110).set(1, false).hold(10).set(0, true).hold(300);
    let parity = byte.count_ones() % 2 == 0;
    for bit in lsb(byte, 8).chain([parity, true]) {
        w.set(0, false).hold(5).set(1, bit).hold(35).set(0, true).hold(40);
    }
    w.set(1, false).hold(5).set(0, false).hold(40).set(0, true).hold(5).set(1, true).hold(600);
}

#[test]
fn ps2_keys_host_commands_and_parity() {
    let mut w = Wire::idle(3, 300);
    for byte in [0x1C, 0xF0, 0x1C, 0xE0, 0x75, 0xE0, 0xF0, 0x75] {
        ps2(&mut w, byte, false);
    }
    ps2(&mut w, 0x5A, true);
    ps2_host(&mut w, 0xED);
    ps2(&mut w, 0xFA, false);
    ps2_host(&mut w, 0x02);
    ps2(&mut w, 0xFA, false);
    // The clock stops after the start bit and two more.
    for _ in 0..3 {
        w.set(1, false).hold(20).set(0, false).hold(40).set(0, true).hold(20);
    }
    w.set(1, true).hold(600);
    ps2(&mut w, 0x29, false);
    capture(Protocol::Ps2, &[], w, 1e-6).check(&[
        "Data  0x1C  A", "Data  0xF0  release", "Data  0x1C  A released",
        "Data  0xE0  extended", "Data  0x75  Up", "Data  0xE0  extended", "Data  0xF0  release", "Data  0x75  Up released",
        "Data  0x5A   parity",
        "1: Command  0xED  Set lights   ACK", "Data  0xFA  acknowledge", "1: Data  0x02   ACK", "Data  0xFA  acknowledge",
        "Partial word   clock paused",
        "Data  0x29  Space",
    ]);
}

#[test]
fn ps2_mouse_packets() {
    let mut w = Wire::idle(3, 300);
    ps2_host(&mut w, 0xF4);
    for byte in [0xFA, 0x19, 0xFB, 0x04, 0x0F, 0x28, 0x02, 0xF0, 0x01] {
        ps2(&mut w, byte, false);
    }
    capture(Protocol::Ps2, &[("device", 2)], w, 1e-6).check(&[
        "1: Command  0xF4  Enable   ACK", "Data  0xFA  acknowledge",
        "Data  0x19  left", "Data  0xFB  X -5", "Data  0x04  Y +4", "Data  0x0F  Z -1",
        "Data  0x28  no buttons", "Data  0x02  X +2", "Data  0xF0  Y -16", "Data  0x01  Z +1",
    ]);
}

// ---- SD over SPI

/// Bytes of both directions with the card selected.
fn sd(w: &mut Wire, bytes: &[(u8, u8)]) {
    w.set(2, false).hold(8);
    for (mosi, miso) in bytes {
        for (o, i) in msb((*mosi).into(), 8).zip(msb((*miso).into(), 8)) {
            w.set(1, false).set(0, o).set(3, i).hold(8).set(1, true).hold(8);
        }
        w.set(1, false);
    }
    w.set(0, true).set(3, true).hold(8).set(2, true).hold(40);
}
/// A command, a byte of waiting and what the card sends back.
fn sd_command(bytes: [u8; 6], reply: &[u8]) -> Vec<(u8, u8)> {
    let sent = bytes.into_iter().map(|b| (b, 0xFF));
    sent.chain([(0xFF, 0xFF)]).chain(reply.iter().map(|b| (0xFF, *b))).collect()
}

#[test]
fn sd_card_start_up_and_checksums() {
    // Published check values of the digits 1 to 9.
    assert_eq!(b"123456789".iter().fold(0, |c, b| spi_sd::crc7(c, *b)) >> 1, 0x75);
    assert_eq!(b"123456789".iter().fold(0, |c, b| spi_sd::crc16(c, *b)), 0x31C3);
    let mut w = Wire::idle(0b1101, 60);
    sd(&mut w, &sd_command([0x40, 0, 0, 0, 0, 0x95], &[0x01]));
    sd(&mut w, &sd_command([0x48, 0, 0, 0x01, 0xAA, 0x87], &[0x01, 0, 0, 0x01, 0xAA]));
    sd(&mut w, &sd_command([0x48, 0, 0, 0x01, 0xAA, 0x89], &[0x09]));
    sd(&mut w, &sd_command([0x77, 0, 0, 0, 0, 0x65], &[0x01]));
    // The card does not check this one, and the host sends a dummy.
    sd(&mut w, &sd_command([0x69, 0x40, 0, 0, 0, 0xFF], &[0x00]));
    sd(&mut w, &sd_command([0x7A, 0, 0, 0, 0, 0xFD], &[0x00, 0xC0, 0xFF, 0x80, 0x00]));
    capture(Protocol::SdCard, &[], w, 1e-8).check(&[
        "Command  0x00  CMD0 Go idle", "Control  0x00000000  argument", "CRC  0x4A", "1: Acknowledge  0x01  R1 idle",
        "Command  0x08  CMD8 Send interface condition", "Control  0x000001AA  argument", "CRC  0x43", "1: Acknowledge  0x01  R1 idle",
        "1: Control  0x000001AA  R7 interface",
        "Command  0x08  CMD8 Send interface condition", "Control  0x000001AA  argument", "CRC  0x44   CRC-7",
        "1: Acknowledge  0x09  R1 idle   command CRC",
        "Command  0x37  CMD55 Application command", "Control  0x00000000  argument", "CRC  0x32", "1: Acknowledge  0x01  R1 idle",
        "Command  0x29  ACMD41 Send operating condition", "Control  0x40000000  argument", "CRC  0x7F  not checked", "1: Acknowledge  0x00  R1 ready",
        "Command  0x3A  CMD58 Read OCR", "Control  0x00000000  argument", "CRC  0x7E", "1: Acknowledge  0x00  R1 ready",
        "1: Control  0xC0FF8000  R3 OCR",
    ]);
}

#[test]
fn sd_card_data_blocks_in_both_directions() {
    let block: Vec<u8> = (0..16).map(|i| i * 17).collect();
    let bits: Vec<bool> = block.iter().flat_map(|b| msb((*b).into(), 8)).collect();
    let crc = (remainder(&bits, 16, 0x1021, 0) as u16).to_be_bytes();
    let sealed = |crc: [u8; 2]| [0xFE].into_iter().chain(block.iter().copied()).chain(crc).collect::<Vec<u8>>();
    let (good, bad) = (sealed(crc), sealed([crc[0], crc[1] ^ 1]));
    let mut w = Wire::idle(0b1101, 60);
    // Blocks of 16 bytes, then one read well, one badly, and one written twice.
    sd(&mut w, &sd_command([0x50, 0, 0, 0, 16, 0xFF], &[0]));
    for data in [&good, &bad] {
        let reply: Vec<u8> = [0, 0xFF].iter().chain(data).copied().collect();
        sd(&mut w, &sd_command([0x51, 0, 0, 2, 0, 0xFF], &reply));
    }
    for (data, answer) in [(&good, 0xE5), (&bad, 0xEB)] {
        let mut bytes = sd_command([0x58, 0, 0, 2, 0, 0xFF], &[0, 0xFF]);
        bytes.extend(data.iter().map(|b| (*b, 0xFF)));
        bytes.extend([(0xFF, answer), (0xFF, 0), (0xFF, 0xFF)]);
        sd(&mut w, &bytes);
    }
    let mut c = capture(Protocol::SdCard, &[], w, 1e-8);
    let shown = |c: &Capture| c.texts().into_iter().filter(|t| !t.contains("argument") && !t.contains("0x7F")).collect::<Vec<_>>();
    let sum = |crc: [u8; 2]| format!("CRC  0x{:04X}", u16::from_be_bytes(crc));
    let (right, wrong) = (sum(crc), sum([crc[0], crc[1] ^ 1]));
    let ready = "1: Acknowledge  0x00  R1 ready".to_owned();
    let mut expected = vec!["Command  0x10  CMD16 Set block length".into(), ready.clone()];
    for sum in [&right, &format!("{wrong}   CRC-16")] {
        expected.extend(["Command  0x11  CMD17 Read single block".into(), ready.clone(), "1: Sync  0xFE  start block".into()]);
        expected.extend(block.iter().map(|b| format!("1: Data  0x{b:02X}")));
        expected.push(format!("1: {sum}"));
    }
    for (sum, answer) in [(&right, "1: Acknowledge  0xE5  accepted"), (&format!("{wrong}  not checked"), "1: Acknowledge  0xEB   CRC-16 refused")] {
        expected.extend(["Command  0x18  CMD24 Write block".into(), ready.clone(), "Sync  0xFE  start block".into()]);
        expected.extend(block.iter().map(|b| format!("Data  0x{b:02X}")));
        expected.extend([sum.to_string(), answer.into()]);
    }
    assert_eq!(shown(&c), expected);
    for front in [Front::Analog, Front::Mixed] {
        assert_eq!(texts_of(&c, front), c.texts(), "{front:?}");
    }
    c.config.set("crc", 1).unwrap();
    assert!(c.texts().contains(&format!("{wrong}   CRC-16")));
}

// ---- The front end

#[test]
fn hysteresis_rejects_noise_on_a_slow_edge() {
    use I2c::*;
    let wire = i2c(&[Start, Byte(0xA0, true), Byte(0x35, true), Stop]);
    let mut noise = Noise(3);
    // An open-drain bus charges through its pull-up, so the noise crosses the threshold often.
    let slow = |pin: usize, noise: &mut Noise| {
        let mut v = 3.3f32;
        let samples = wire.levels.iter().flat_map(|w| [w >> pin & 1; 8]).map(|high| {
            v += (f32::from(high) * 3.3 - v) / if high != 0 { 24. } else { 3. };
            v + noise.next() * 0.2
        });
        frame(samples.collect(), 1e-7, 0.)
    };
    let frames = [slow(0, &mut noise), slow(1, &mut noise), None, None];
    let read = |hysteresis_v| {
        let mut c = Config::default();
        for ch in 0..2 {
            c.pins[usize::from(ch)] = PinSource::Analog { ch, threshold_v: 1.65, hysteresis_v };
        }
        let (bus, ..) = SampledBus::capture(&c.pins, &frames, &Default::default()).unwrap();
        (bus.pulses(1).count(), texts(&decode(&bus, &c).unwrap()))
    };
    let clean = ["Start", "Address write  0xA0  7-bit 0x50   ACK", "Data  0x35   ACK", "Stop"];
    let clocks = SampledBus { levels: wire.levels.clone(), ..Default::default() }.pulses(1).count();
    let (bare, steady) = (read(0.), read(0.5));
    assert!(bare.0 > clocks && bare.1 != clean, "noise must reach a bare comparator");
    assert_eq!((steady.0, steady.1.as_slice()), (clocks, clean.map(String::from).as_slice()));
}

#[test]
fn thresholds_sources_and_settings() {
    assert_eq!(auto_threshold(&[0., 3.3, 1., f32::NAN]), Some((1.65, 0.25)));
    assert_eq!(auto_threshold(&[-0.1, 0.1]), Some((0., 0.02)));
    assert_eq!((auto_threshold(&[1.; 9]), auto_threshold(&[])), (None, None));
    for (text, label) in [("d15", "D15"), ("CH1", "CH1"), ("ch3 - ch4", "CH3−CH4"), ("CH1−CH2", "CH1−CH2"), ("off", "off")] {
        assert_eq!(PinSource::parse(text, (1., 0.1)).unwrap().label(), label);
    }
    for text in ["D16", "CH0", "CH5", "CH1-CH1", "D1-D2", "", "X3"] {
        assert_eq!(PinSource::parse(text, (1., 0.1)), None, "{text}");
    }
    for protocol in Protocol::ALL {
        let spec = protocol.spec();
        assert_eq!(Protocol::named(&spec.name.to_lowercase()), Some(protocol));
        assert!(spec.pins.len() <= MAX_PINS && spec.params.len() <= MAX_PARAMS);
        for p in spec.params {
            // Taps go round through allowed values and come back.
            let steps: Vec<_> = std::iter::successors(Some(p.next(p.default)), |v| Some(p.next(*v))).take(40).collect();
            assert!(p.allows(p.default) && steps.iter().all(|v| p.allows(*v)) && steps.contains(&p.default), "{} {}", spec.name, p.key);
            assert!(!p.text(p.default).contains([',', '—']));
        }
        // Constant lines and a two-sample record are no traffic, and no reason to panic.
        for (levels, dt) in [(vec![0; 2], 1e-8), (vec![u16::MAX; 5000], 1e-8), (vec![0; 5000], 1e-8)] {
            let bus = SampledBus { t0: 0., dt, levels, assigned: u16::MAX, differential: 0 };
            let result = decode(&bus, &Config::new(protocol)).unwrap();
            assert!(result.events.iter().all(|e| e.end < bus.len()), "{}", spec.name);
        }
    }
}

#[test]
fn random_levels_never_panic_and_stay_inside_the_record() {
    let mut noise = Noise(99);
    for scale in [2., 40., 700.] {
        let mut levels = Vec::new();
        while levels.len() < 20_000 {
            let word = (noise.next().abs() * 65535.) as u16;
            levels.resize(levels.len() + 1 + (noise.next().abs() * scale) as usize, word);
        }
        let bus = SampledBus { t0: 0., dt: 1e-7, levels, assigned: u16::MAX, differential: 0 };
        for protocol in Protocol::ALL {
            let base = Config::new(protocol);
            for (i, p) in protocol.spec().params.iter().enumerate() {
                let mut c = base;
                c.params[i] = p.next(p.default);
                for c in [base, c] {
                    // A rate too fast for the clock is an error, not a decode.
                    let Ok(result) = decode(&bus, &c) else { continue };
                    assert!(result.events.iter().all(|e| e.start <= e.end && e.end < bus.len()), "{}", c.settings_label());
                    result.events.iter().for_each(|e| assert!(!e.text().is_empty() && !e.short_text().is_empty()));
                }
            }
        }
    }
}

#[test]
fn sources_must_share_an_acquisition_and_a_time() {
    let mut c = Config::default();
    c.pins[0] = PinSource::Analog { ch: 0, threshold_v: 1., hysteresis_v: 0.1 };
    let logic = pod(vec![2; 100], 1e-6);
    let read = |t0: f64, id: u64| {
        let mut f = crate::plot::test_waveform(id);
        (f.timed_samples, f.samples, f.x_increment, f.x_origin) = (Some(true), vec![2.; 50], 1e-6, t0);
        SampledBus::capture(&c.pins, &[Some(Arc::new(f)), None, None, None], &logic)
    };
    let (bus, hardware, source) = read(ORIGIN + 80.5e-6, 7).unwrap();
    assert_eq!((bus.len(), hardware, source, bus.levels[0]), (19, 7, "digital + analog", 3));
    assert!(read(ORIGIN + 200e-6, 7).unwrap_err().contains("overlap"));
    assert!(read(ORIGIN, 8).unwrap_err().contains("acquisitions"));
    c.pins[1] = c.pins[0].with_level((2., 0.));
    assert!(SampledBus::capture(&c.pins, &Default::default(), &logic).unwrap_err().contains("distinct"));
}

#[test]
fn a_dense_record_keeps_its_first_events_and_the_count() {
    let levels: Vec<u16> = (0..MAX_EVENTS + 1001).map(|i| 2 | u16::from(i % 2 == 0)).collect();
    let bus = SampledBus { t0: 0., dt: 1e-6, levels, assigned: 3, differential: 0 };
    let result = decode(&bus, &Config::default()).unwrap();
    assert_eq!((result.events.len(), result.total_seen, result.truncated()), (MAX_EVENTS, MAX_EVENTS + 1000, true));
    assert_eq!(result.events[0].kind, Kind::Start);
    assert_eq!(result.events[MAX_EVENTS - 1].start, MAX_EVENTS);
}
