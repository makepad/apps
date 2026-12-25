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
                Front::Analog => {
                    let samples = probe(levels, i, (0., 3.3), &mut noise);
                    let level = auto_threshold(&samples).unwrap();
                    frames[i] = frame(samples, self.dt, ORIGIN);
                    analog(level)
                }
                Front::Mixed if i % 2 == 0 => {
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
        if front == Front::Differential && c.protocol == Protocol::Can {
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
            let bus = SampledBus { t0: 0., dt, levels, assigned: 0xF, differential: 0 };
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
        let bus = SampledBus { t0: 0., dt: 1e-7, levels, assigned: 0xF, differential: 0 };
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
