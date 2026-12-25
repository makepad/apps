//! Snapshot the time axes and input frames before sending a decode to the pool.
use crate::{
    bus_decode::{self, Config, DecodeResult, Detail, Event, SampledBus},
    capture::{Frame, LogicSnapshot, LogicTrace},
    protocols::signal::live_trace,
    record_history::Frames,
};
use std::{
    io::{self, Write},
    sync::Arc,
};

pub fn timed(f: &Frame) -> Option<(&[f32], f64, f64)> {
    if f.clipped {
        return None;
    }
    let (samples, dt, t0) = if f.timed_samples == Some(true) {
        (f.samples.as_slice(), f.x_increment, f.x_origin)
    } else {
        let raw = f.phase_raw.as_ref()?;
        (raw.samples.as_slice(), raw.x_increment, raw.x_origin)
    };
    (samples.len() >= 2
        && dt.is_finite()
        && dt > 0.
        && t0.is_finite()
        && (t0 + dt * (samples.len() - 1) as f64).is_finite())
    .then_some((samples, dt, t0))
}

pub struct Record {
    pub config: Config,
    pub hardware: u64,
    pub bus: SampledBus,
    pub decoded: DecodeResult,
    pub analog: Frames,
    pub digital: Option<Arc<LogicTrace>>,
    pub digital_mask: u16,
    pub source: &'static str,
}

impl Record {
    pub fn capture(c: Config, frames: Frames, logic: Arc<LogicSnapshot>) -> Result<Self, String> {
        let (bus, hardware, source) = SampledBus::capture(&c.pins, &frames, &logic)?;
        let decoded = bus_decode::decode(&bus, &c)?;
        let analog =
            frames.map(|slot| slot.filter(|f| f.hardware_frames == hardware && timed(f).is_some()));
        Ok(Self {
            config: c,
            hardware,
            bus,
            decoded,
            analog,
            digital: live_trace(&logic)
                .filter(|r| r.hardware_frames == hardware)
                .cloned(),
            digital_mask: logic.lines,
            source,
        })
    }
    pub fn events(&self) -> &[Event] {
        &self.decoded.events
    }
    pub fn time(&self, i: usize) -> f64 {
        self.bus.t0 + i as f64 * self.bus.dt
    }
    pub fn write_csv(&self, mut out: impl Write) -> io::Result<()> {
        writeln!(out,"record,protocol,source,data,clock,select,threshold_volts,start_seconds,end_seconds,event,byte_hex,ack,error,lane,value,detail,inputs,settings")?;
        let c = self.config;
        // The columns of the first three pins have the names that I²C and SPI give them.
        let line = |i: usize| if c.pins[i].assigned() { c.pins[i].label() } else { String::new() };
        let prefix = format!(
            "{},{},{},{},{},{},{}",
            self.hardware,
            c.protocol.name(),
            self.source,
            line(0),
            line(1),
            line(2),
            c.pins
                .iter()
                .find_map(|p| p.level())
                .map_or_else(String::new, |(threshold, _)| threshold.to_string())
        );
        let suffix = format!("{},{}", c.input_label(), c.settings_label());
        for e in self.events() {
            writeln!(
                out,
                "{prefix},{:.16e},{:.16e},{},{},{},{},{},{},{},{suffix}",
                self.time(e.start),
                self.time(e.end),
                e.kind.name(),
                e.value.map_or_else(String::new, |v| format!("{v:0digits$X}", digits = usize::from(e.bits.div_ceil(4)))),
                e.ack.map_or("", |v| if v { "ACK" } else { "NACK" }),
                e.error,
                c.protocol.spec().lane(e.lane),
                e.value_text(),
                Csv(e.detail),
            )?;
        }
        if self.decoded.truncated() {
            // A reader must not take the shortened list for the whole record.
            writeln!(out, "{prefix},,,Truncated,,,first {} of {} events,,,,{suffix}", self.events().len(), self.decoded.total_seen)?;
        }
        out.flush()
    }
}

/// A detail as one CSV cell. Received characters can be separators or quotes.
struct Csv(Detail);
impl std::fmt::Display for Csv {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let text = self.0.to_string();
        if text.contains([',', '"']) {
            write!(f, "\"{}\"", text.replace('"', "\"\""))
        } else {
            f.write_str(&text)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{bus_decode::PinSource, capture::PhaseSamples, plot::test_waveform};

    fn input(id: u64, samples: Vec<f32>) -> Frame {
        let mut f = test_waveform(id);
        f.timed_samples = Some(true);
        f.samples = samples;
        f.x_increment = 1e-6;
        f.x_origin = -5e-6;
        f
    }
    #[test]
    fn aligned_raw_and_display_are_pinned_and_cross_record_traces_are_omitted() {
        let mut raw = input(23, vec![0.; 30]);
        raw.timed_samples = Some(false);
        raw.phase_raw = Some(Arc::new(PhaseSamples {
            samples: vec![2.; 16],
            x_increment: 1e-6,
            x_origin: -5e-6,
        }));
        let clock = input(23, vec![0.; 16]);
        let frames = [
            Some(Arc::new(raw)),
            Some(Arc::new(clock)),
            Some(Arc::new(input(22, vec![2.; 16]))),
            None,
        ];
        let analog = |ch| PinSource::Analog { ch, threshold_v: 1.4, hysteresis_v: 0.1 };
        let mut c = Config::default();
        c.pins[..2].copy_from_slice(&[analog(0), analog(1)]);
        let r = Record::capture(c, frames.clone(), Default::default()).unwrap();
        assert_eq!(
            (r.hardware, r.source, r.bus.levels),
            (23, "aligned display + RAW", vec![1; 16])
        );
        assert!(r.analog[2].is_none());
        for (id, shift, clipped) in [(22, 0., false), (23, 1e-6, false), (23, 0., true)] {
            let mut f = input(id, vec![0.; 16]);
            f.x_origin += shift;
            f.clipped = clipped;
            let mut invalid = frames.clone();
            invalid[1] = Some(Arc::new(f));
            assert!(Record::capture(c, invalid, Default::default()).is_err());
        }
    }

    #[test]
    fn remapped_high_pod_lines_preserve_csv_byte_ack_errors_and_calibrated_times() {
        let mut levels = vec![3u8, 2];
        for n in (0..8).rev().map(|bit| (0x96 >> bit) & 1).chain([1]) {
            levels.extend([n, n | 2, n]);
        }
        levels.extend([0, 2, 3]);
        let words = levels
            .iter()
            .map(|&n| (u16::from(n & 1) << 15) | (u16::from(n & 2) << 7))
            .collect();
        let logic = Arc::new(LogicSnapshot {
            enabled: Some(true),
            probe: Some(true),
            lines: 0x8100,
            trace: Some(Arc::new(LogicTrace {
                words,
                x_increment: 2e-6,
                x_origin: -1e-5,
                hardware_frames: 12,
            })),
            ..Default::default()
        });
        let mut c = Config::default();
        c.pins[..2].copy_from_slice(&[PinSource::Logic(15), PinSource::Logic(8)]);
        let r = Record::capture(c, Default::default(), logic.clone()).unwrap();
        let e = r.events()[1];
        assert_eq!(
            (e.value, e.ack, e.error),
            (Some(0x96), Some(false), "not acknowledged")
        );
        let mut csv = Vec::new();
        r.write_csv(&mut csv).unwrap();
        let csv = String::from_utf8(csv).unwrap();
        let row: Vec<_> = csv.lines().nth(2).unwrap().split(',').collect();
        assert_eq!(&row[..7], &["12", "I2C", "digital", "D15", "D8", "", ""]);
        assert_eq!(row[7].parse::<f64>().unwrap(), r.time(e.start));
        assert_eq!(
            &row[9..],
            &["Address write", "96", "NACK", "not acknowledged", "", "0x96", "", "SDA D15 · SCL D8", "No PEC"]
        );
        let mut missing = c;
        missing.pins[0] = PinSource::Logic(14);
        assert!(Record::capture(missing, Default::default(), logic).is_err());
    }

    #[test]
    fn csv_names_each_stream_and_keeps_received_separators_in_one_cell() {
        // A comma on TX and a quote on RX, five samples a bit.
        let character = |value: u16, start: usize, bit: usize| {
            let mut line = vec![1u16; 120];
            for (i, level) in line[start..start + 50].iter_mut().enumerate() {
                *level = (value << 1 | 0x200) >> (i / 5) & 1;
            }
            line.into_iter().map(move |v| v << bit)
        };
        let words = character(0x2C, 10, 0).zip(character(0x22, 30, 1)).map(|(a, b)| a | b).collect();
        let trace = LogicTrace { words, x_increment: 1e-6, x_origin: 0., hardware_frames: 3 };
        let logic = LogicSnapshot { enabled: Some(true), lines: 3, trace: Some(Arc::new(trace)), ..Default::default() };
        let mut c = Config::new(bus_decode::Protocol::Uart);
        c.pins[1] = PinSource::Logic(1);
        c.set("baud", 200_000).unwrap();
        let mut r = Record::capture(c, Default::default(), Arc::new(logic)).unwrap();
        r.decoded.total_seen = 9;
        let mut csv = Vec::new();
        r.write_csv(&mut csv).unwrap();
        let csv = String::from_utf8(csv).unwrap();
        let lines: Vec<_> = csv.lines().collect();
        assert!(lines[1].contains(",Data,2C,,,TX,0x2C,\"','\",TX D0 · RX D1,200000 baud"), "{}", lines[1]);
        assert!(lines[2].contains(",Data,22,,,RX,0x22,\"'\"\"'\",TX D0"), "{}", lines[2]);
        assert!(lines[3].contains(",Truncated,,,first 2 of 9 events,"));
        assert_eq!(lines[3].split(',').count(), lines[0].split(',').count());
    }
}
