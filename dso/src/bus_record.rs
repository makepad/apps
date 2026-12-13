//! Snapshot the time axes and input frames before sending a decode to the pool.
use crate::{
    bus_decode::{self, Config, Event},
    capture::{Frame, LogicSnapshot, LogicTrace},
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
    pub t0: f64,
    pub dt: f64,
    pub levels: Vec<u8>,
    pub events: Vec<Event>,
    pub analog: Frames,
    pub digital: Option<Arc<LogicTrace>>,
    pub digital_mask: u16,
    pub source: &'static str,
}

impl Record {
    pub fn capture(c: Config, frames: Frames, logic: Arc<LogicSnapshot>) -> Result<Self, String> {
        let roles = c.protocol.roles();
        let lines = &c.lines[..roles];
        if lines.iter().any(|n| *n >= if c.analog { 4 } else { 16 })
            || (c.analog && !c.threshold.is_finite())
        {
            return Err("Invalid bus input or threshold".into());
        }
        if lines
            .iter()
            .enumerate()
            .any(|(i, n)| lines[..i].contains(n))
        {
            return Err("Choose distinct bus inputs".into());
        }
        let logic_trace = logic
            .trace
            .as_ref()
            .filter(|_| logic.enabled == Some(true) && logic.probe != Some(false));
        let (levels, hardware, dt, t0, source) = if c.analog {
            let mut signals = Vec::with_capacity(roles);
            let mut id = None;
            let mut axis = None::<(usize, f64, f64)>;
            let mut any_raw = false;
            let mut any_display = false;
            for &line in lines {
                let f = frames
                    .get(line as usize)
                    .and_then(Option::as_ref)
                    .ok_or_else(|| format!("CH{} has no waveform", line + 1))?;
                let (data, dt, t0) = timed(f)
                    .ok_or_else(|| format!("CH{} needs unclipped timed samples", line + 1))?;
                if id.is_some_and(|v| v != f.hardware_frames) {
                    return Err("Bus inputs belong to different acquisitions".into());
                }
                if axis.is_some_and(|(len, prior_dt, prior_t0)| {
                    len != data.len()
                        || ((dt - prior_dt).abs() * len as f64 + (t0 - prior_t0).abs()) > dt * 1e-3
                }) {
                    return Err("Bus inputs need aligned sample clocks and origins".into());
                }
                axis = Some((data.len(), dt, t0));
                id = Some(f.hardware_frames);
                any_display |= f.timed_samples == Some(true);
                any_raw |= f.timed_samples != Some(true);
                signals.push(data);
            }
            let (len, dt, t0) = axis.unwrap();
            let mut levels = vec![0; len];
            for (bit, data) in signals.into_iter().enumerate() {
                for (out, &v) in levels.iter_mut().zip(data) {
                    if !v.is_finite() {
                        return Err("Invalid analog sample in bus aperture".into());
                    }
                    *out |= u8::from(f64::from(v) >= c.threshold) << bit;
                }
            }
            (
                levels,
                id.unwrap(),
                dt,
                t0,
                if any_raw && any_display {
                    "aligned display + RAW"
                } else if any_raw {
                    "RAW"
                } else {
                    "display"
                },
            )
        } else {
            let r = logic_trace.ok_or_else(|| logic.status.clone())?;
            for &line in lines {
                if logic.lines & (1 << line) == 0 {
                    return Err(format!("Enable D{line} to capture this bus"));
                }
            }
            let levels = r
                .words
                .iter()
                .map(|v| {
                    lines.iter().enumerate().fold(0u8, |out, (role, line)| {
                        out | (((v >> line) & 1) as u8) << role
                    })
                })
                .collect();
            (
                levels,
                r.hardware_frames,
                r.x_increment,
                r.x_origin,
                "digital",
            )
        };
        if !t0.is_finite() || !(t0 + dt * levels.len() as f64).is_finite() {
            return Err("Invalid bus time origin".into());
        }
        let events = bus_decode::decode(&levels, dt, c)?;
        let analog =
            frames.map(|slot| slot.filter(|f| f.hardware_frames == hardware && timed(f).is_some()));
        Ok(Self {
            config: c,
            hardware,
            t0,
            dt,
            levels,
            events,
            analog,
            digital: logic_trace
                .filter(|r| r.hardware_frames == hardware)
                .cloned(),
            digital_mask: logic.lines,
            source,
        })
    }
    pub fn time(&self, i: usize) -> f64 {
        self.t0 + i as f64 * self.dt
    }
    pub fn write_csv(&self, mut out: impl Write) -> io::Result<()> {
        writeln!(out,"record,protocol,source,data,clock,select,threshold_volts,start_seconds,end_seconds,event,byte_hex,ack,error")?;
        let c = self.config;
        let line = |role: usize| {
            if role < c.protocol.roles() {
                if c.analog {
                    format!("CH{}", c.lines[role] + 1)
                } else {
                    format!("D{}", c.lines[role])
                }
            } else {
                String::new()
            }
        };
        let prefix = format!(
            "{},{},{},{},{},{},{}",
            self.hardware,
            c.protocol.name(),
            self.source,
            line(0),
            line(1),
            line(2),
            if c.analog {
                c.threshold.to_string()
            } else {
                String::new()
            }
        );
        for e in &self.events {
            writeln!(
                out,
                "{prefix},{:.16e},{:.16e},{},{},{},{}",
                self.time(e.start),
                self.time(e.end),
                e.kind.name(),
                e.value.map_or_else(String::new, |v| format!("{v:02X}")),
                e.ack.map_or("", |v| if v { "ACK" } else { "NACK" }),
                e.error
            )?;
        }
        out.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{bus_decode::Protocol, capture::PhaseSamples, plot::test_waveform};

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
        let c = Config {
            analog: true,
            ..Default::default()
        };
        let r = Record::capture(c, frames.clone(), Default::default()).unwrap();
        assert_eq!(
            (r.hardware, r.source, r.levels),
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
        let c = Config {
            protocol: Protocol::I2c,
            lines: [15, 8, 0],
            ..Default::default()
        };
        let r = Record::capture(c, Default::default(), logic.clone()).unwrap();
        let e = r.events[1];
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
            &["Address write", "96", "NACK", "not acknowledged"]
        );
        let missing = Config {
            lines: [14, 8, 0],
            ..c
        };
        assert!(Record::capture(missing, Default::default(), logic).is_err());
    }
}
