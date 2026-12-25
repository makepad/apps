//! One front end for every decoder: each bus pin names a pod line, a scope input or the
//! difference of two inputs, and all pins come out as logic levels on one clock.
use crate::{
    bus_record::timed,
    capture::{LogicSnapshot, LogicTrace},
    record_history::Frames,
};
use std::sync::Arc;

/// Where a bus pin gets its level. Thresholds are volts at the probe tip. `hysteresis_v`
/// is the full width of the comparator's dead band, centred on the threshold.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum PinSource {
    #[default]
    Unassigned,
    Logic(u8),
    Analog { ch: u8, threshold_v: f32, hysteresis_v: f32 },
    Differential { pos: u8, neg: u8, threshold_v: f32, hysteresis_v: f32 },
}

pub const LOGIC_LINES: u8 = 16;
pub const ANALOG_INPUTS: u8 = 4;
/// The input pairs offered as differential sources.
pub const PAIRS: [(u8, u8); 2] = [(0, 1), (2, 3)];

impl PinSource {
    pub fn assigned(self) -> bool {
        self != Self::Unassigned
    }
    pub fn is_logic(self) -> bool {
        matches!(self, Self::Logic(_))
    }
    pub fn is_differential(self) -> bool {
        matches!(self, Self::Differential { .. })
    }
    /// The comparator's threshold and hysteresis, for a source that has one.
    pub fn level(self) -> Option<(f32, f32)> {
        match self {
            Self::Analog { threshold_v, hysteresis_v, .. } | Self::Differential { threshold_v, hysteresis_v, .. } => Some((threshold_v, hysteresis_v)),
            _ => None,
        }
    }
    /// The same input with other comparator levels. A pod line has none and stays as it is.
    pub fn with_level(self, (threshold_v, hysteresis_v): (f32, f32)) -> Self {
        match self {
            Self::Analog { ch, .. } => Self::Analog { ch, threshold_v, hysteresis_v },
            Self::Differential { pos, neg, .. } => Self::Differential { pos, neg, threshold_v, hysteresis_v },
            other => other,
        }
    }
    /// The positive input and the one subtracted from it, for an analog source.
    pub fn inputs(self) -> Option<(u8, Option<u8>)> {
        match self {
            Self::Analog { ch, .. } => Some((ch, None)),
            Self::Differential { pos, neg, .. } => Some((pos, Some(neg))),
            _ => None,
        }
    }
    pub fn same_input(self, other: Self) -> bool {
        match (self, other) {
            (Self::Logic(a), Self::Logic(b)) => a == b,
            _ => self.inputs().is_some() && self.inputs() == other.inputs(),
        }
    }
    pub fn label(self) -> String {
        match self {
            Self::Unassigned => "off".into(),
            Self::Logic(n) => format!("D{n}"),
            Self::Analog { ch, .. } => format!("CH{}", ch + 1),
            Self::Differential { pos, neg, .. } => format!("CH{}−CH{}", pos + 1, neg + 1),
        }
    }
    /// Reads `D3`, `CH1`, `CH1-CH2` or `off`. An analog source takes the given levels.
    pub fn parse(text: &str, level: (f32, f32)) -> Option<Self> {
        let text = text.trim().to_ascii_uppercase().replace('−', "-");
        let number = |s: &str, prefix: &str| -> Option<u8> { s.trim().strip_prefix(prefix)?.parse().ok() };
        let input = |s: &str| number(s, "CH").filter(|n| (1..=ANALOG_INPUTS).contains(n)).map(|n| n - 1);
        let source = if text == "OFF" {
            Self::Unassigned
        } else if let Some((pos, neg)) = text.split_once('-') {
            let (pos, neg) = (input(pos)?, input(neg)?);
            if pos == neg {
                return None;
            }
            Self::Differential { pos, neg, threshold_v: 0., hysteresis_v: 0. }
        } else if let Some(ch) = input(&text) {
            Self::Analog { ch, threshold_v: 0., hysteresis_v: 0. }
        } else {
            Self::Logic(number(&text, "D").filter(|n| *n < LOGIC_LINES)?)
        };
        Some(source.with_level(level))
    }
    fn check(self) -> Result<(), String> {
        let inputs = match self {
            Self::Unassigned => true,
            Self::Logic(n) => n < LOGIC_LINES,
            Self::Analog { ch, .. } => ch < ANALOG_INPUTS,
            Self::Differential { pos, neg, .. } => pos < ANALOG_INPUTS && neg < ANALOG_INPUTS && pos != neg,
        };
        let levels = self.level().is_none_or(|(t, h)| t.is_finite() && h.is_finite() && h >= 0.);
        (inputs && levels).then_some(()).ok_or_else(|| "Invalid bus input or threshold".into())
    }
}

/// Usual switching levels of a logic family.
pub struct Preset {
    pub name: &'static str,
    pub threshold_v: f32,
    pub hysteresis_v: f32,
}
pub const PRESETS: [Preset; 6] = [
    Preset { name: "3.3 V CMOS", threshold_v: 1.65, hysteresis_v: 0.3 },
    Preset { name: "1.8 V CMOS", threshold_v: 0.9, hysteresis_v: 0.15 },
    Preset { name: "TTL", threshold_v: 1.4, hysteresis_v: 0.3 },
    Preset { name: "5 V CMOS", threshold_v: 2.5, hysteresis_v: 0.5 },
    Preset { name: "Diff 0 V", threshold_v: 0., hysteresis_v: 0.2 },
    // ISO 11898-2 receivers read a dominant bit above 0.9 V and a recessive one below 0.5 V.
    Preset { name: "CAN diff", threshold_v: 0.7, hysteresis_v: 0.4 },
];

const DIFFERENTIAL: &Preset = &PRESETS[4];
const CAN_PAIR: &Preset = &PRESETS[5];
/// What a pin compares with once it reads a pair, whose levels lie around zero volts.
pub fn pair_level(protocol: super::Protocol) -> (f32, f32) {
    let preset = if matches!(protocol, super::Protocol::Can | super::Protocol::CanFd) { CAN_PAIR } else { DIFFERENTIAL };
    (preset.threshold_v, preset.hysteresis_v)
}

/// Halfway between the extremes, with a dead band of 8 % of the swing. None for a flat line.
pub fn auto_threshold(samples: &[f32]) -> Option<(f32, f32)> {
    threshold_of(samples.iter().copied())
}
fn threshold_of(samples: impl Iterator<Item = f32>) -> Option<(f32, f32)> {
    let (lo, hi) = samples.filter(|v| v.is_finite()).fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)));
    let swing = hi - lo;
    (swing >= 0.05).then(|| ((lo + hi) * 0.5, (swing * 0.08).clamp(0.02, 0.25)))
}

/// `auto_threshold` of the input a pin reads.
pub fn auto_level(pin: PinSource, frames: &Frames) -> Option<(f32, f32)> {
    let (pos, neg) = pin.inputs()?;
    let samples = |ch: u8| Some(timed(frames.get(usize::from(ch))?.as_ref()?)?.0);
    match neg {
        None => auto_threshold(samples(pos)?),
        Some(neg) => threshold_of(samples(pos)?.iter().zip(samples(neg)?).map(|(a, b)| a - b)),
    }
}

/// The pod's samples, while it is on and its probe is not known to be absent.
pub fn live_trace(logic: &LogicSnapshot) -> Option<&Arc<LogicTrace>> {
    logic.trace.as_ref().filter(|_| logic.enabled == Some(true) && logic.probe != Some(false))
}

#[derive(Clone, Copy, Debug)]
struct Axis {
    len: usize,
    dt: f64,
    t0: f64,
}
impl Axis {
    fn end(self) -> f64 {
        self.t0 + self.dt * (self.len - 1) as f64
    }
    /// True when no sample of either axis is displaced by a thousandth of a sample.
    fn matches(self, o: Self) -> bool {
        self.len == o.len && (self.dt - o.dt).abs() * self.len as f64 + (self.t0 - o.t0).abs() <= self.dt * 1e-3
    }
    /// The faster axis, cut to the time both cover.
    fn overlap(self, o: Self) -> Option<Self> {
        let fast = if self.dt <= o.dt { self } else { o };
        let first = ((self.t0.max(o.t0) - fast.t0) / fast.dt - 1e-3).ceil().max(0.);
        let last = ((self.end().min(o.end()) - fast.t0) / fast.dt + 1e-3).floor();
        (last > first).then(|| Self { len: (last - first) as usize + 1, dt: fast.dt, t0: fast.t0 + first * fast.dt })
    }
    /// Where sample `i` of `out` lies on this axis, in samples.
    fn position(self, out: Self) -> impl Fn(usize) -> f64 {
        let first = (out.t0 - self.t0) / self.dt;
        let step = out.dt / self.dt;
        // A shared clock reads its own samples rather than a rounding error between two.
        let (first, step) = if (step - 1.).abs() * out.len as f64 <= 1e-3 { (first.round(), 1.) } else { (first, step) };
        move |i| (first + i as f64 * step).max(0.)
    }
}

/// Logic levels of up to 16 pins, pin `n` in bit `n`, on one evenly sampled clock.
#[derive(Clone, Debug, Default)]
pub struct SampledBus {
    pub t0: f64,
    pub dt: f64,
    pub levels: Vec<u16>,
    /// Pins that have a source.
    pub assigned: u16,
    /// Pins read from the difference of two inputs.
    pub differential: u16,
}

/// A stretch of constant level, `end` exclusive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pulse {
    pub high: bool,
    pub start: usize,
    pub end: usize,
    /// False when the record's edge cuts it off.
    pub whole: bool,
}
impl Pulse {
    pub fn len(self) -> usize {
        self.end - self.start
    }
}

impl SampledBus {
    /// Compares each pin on the finest clock its sources offer. Returns the bus, the
    /// acquisition it came from and what kind of samples it used.
    pub fn capture(pins: &[PinSource], frames: &Frames, logic: &LogicSnapshot) -> Result<(Self, u64, &'static str), String> {
        for (i, pin) in pins.iter().enumerate() {
            pin.check()?;
            if pins[..i].iter().any(|p| p.same_input(*pin)) {
                return Err("Choose distinct bus inputs".into());
            }
        }
        let mut analog = None::<(u64, Axis)>;
        let (mut any_raw, mut any_display) = (false, false);
        for ch in pins.iter().filter_map(|p| p.inputs()).flat_map(|(a, b)| [Some(a), b]).flatten() {
            let f = frames[usize::from(ch)].as_ref().ok_or_else(|| format!("CH{} has no waveform", ch + 1))?;
            let (data, dt, t0) = timed(f).ok_or_else(|| format!("CH{} needs unclipped timed samples", ch + 1))?;
            let axis = Axis { len: data.len(), dt, t0 };
            if let Some((id, prior)) = analog {
                if id != f.hardware_frames {
                    return Err("Bus inputs belong to different acquisitions".into());
                }
                if !axis.matches(prior) {
                    return Err("Bus inputs need aligned sample clocks and origins".into());
                }
            }
            analog.get_or_insert((f.hardware_frames, axis));
            any_display |= f.timed_samples == Some(true);
            any_raw |= f.timed_samples != Some(true);
        }
        let digital = if pins.iter().any(|p| p.is_logic()) {
            let trace = live_trace(logic).ok_or_else(|| logic.status.clone())?;
            if let Some(n) = pins.iter().find_map(|p| match p {
                PinSource::Logic(n) if logic.lines & (1 << n) == 0 => Some(n),
                _ => None,
            }) {
                return Err(format!("Enable D{n} to capture this bus"));
            }
            let axis = Axis { len: trace.words.len(), dt: trace.x_increment, t0: trace.x_origin };
            if axis.len < 2 || !(axis.dt.is_finite() && axis.dt > 0. && axis.end().is_finite()) {
                return Err("Invalid digital time axis".into());
            }
            Some((trace, axis))
        } else {
            None
        };
        let (hardware, axis, source) = match (analog, &digital) {
            (None, None) => return Err("Choose a bus input".into()),
            (Some((id, axis)), None) => (
                id,
                axis,
                match (any_raw, any_display) {
                    (true, true) => "aligned display + RAW",
                    (true, false) => "RAW",
                    _ => "display",
                },
            ),
            (None, Some((trace, axis))) => (trace.hardware_frames, *axis, "digital"),
            (Some((id, a)), Some((trace, d))) => {
                if id != trace.hardware_frames {
                    return Err("Analog and digital inputs belong to different acquisitions".into());
                }
                (id, a.overlap(*d).ok_or("Analog and digital samples do not overlap in time")?, "digital + analog")
            }
        };
        let mut bus = Self { t0: axis.t0, dt: axis.dt, levels: vec![0; axis.len], assigned: 0, differential: 0 };
        for (i, pin) in pins.iter().enumerate() {
            let bit = 1u16 << i;
            match *pin {
                PinSource::Unassigned => continue,
                PinSource::Logic(n) => {
                    let (trace, from) = digital.as_ref().unwrap();
                    let at = from.position(axis);
                    let last = trace.words.len() - 1;
                    for (k, out) in bus.levels.iter_mut().enumerate() {
                        if trace.words[(at(k).round() as usize).min(last)] >> n & 1 != 0 {
                            *out |= bit;
                        }
                    }
                }
                PinSource::Analog { ch, threshold_v, hysteresis_v } => {
                    let data = input(frames, ch);
                    let at = analog.unwrap().1.position(axis);
                    bus.compare(bit, (threshold_v, hysteresis_v), |k| between(data, at(k)))?;
                }
                PinSource::Differential { pos, neg, threshold_v, hysteresis_v } => {
                    let (p, n) = (input(frames, pos), input(frames, neg));
                    let at = analog.unwrap().1.position(axis);
                    bus.compare(bit, (threshold_v, hysteresis_v), |k| between(p, at(k)) - between(n, at(k)))?;
                    bus.differential |= bit;
                }
            }
            bus.assigned |= bit;
        }
        Ok((bus, hardware, source))
    }

    /// A comparator with hysteresis: it leaves a level only past the far side of the dead band.
    fn compare(&mut self, bit: u16, (threshold, hysteresis): (f32, f32), volts: impl Fn(usize) -> f32) -> Result<(), String> {
        let (rise, fall) = (threshold + hysteresis * 0.5, threshold - hysteresis * 0.5);
        let mut high = volts(0) >= threshold;
        for (k, out) in self.levels.iter_mut().enumerate() {
            let v = volts(k);
            if !v.is_finite() {
                return Err("Invalid analog sample in bus aperture".into());
            }
            high = v >= if high { fall } else { rise };
            if high {
                *out |= bit;
            }
        }
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.levels.len()
    }
    pub fn has(&self, pin: usize) -> bool {
        self.assigned >> pin & 1 != 0
    }
    pub fn high(&self, pin: usize, i: usize) -> bool {
        self.levels[i] >> pin & 1 != 0
    }
    /// The first sample at or after `from` whose level differs from the sample before it.
    pub fn next_change(&self, pin: usize, from: usize) -> Option<usize> {
        let from = from.max(1);
        let mask = 1u16 << pin;
        let prior = self.levels.get(from - 1)? & mask;
        self.levels[from..].iter().position(|v| v & mask != prior).map(|n| from + n)
    }
    /// The next change to the given level.
    pub fn next_edge(&self, pin: usize, from: usize, high: bool) -> Option<usize> {
        let i = self.next_change(pin, from)?;
        if self.high(pin, i) == high { Some(i) } else { self.next_change(pin, i + 1) }
    }
    pub fn pulses(&self, pin: usize) -> impl Iterator<Item = Pulse> + '_ {
        let mut at = Some(0).filter(|_| !self.levels.is_empty());
        std::iter::from_fn(move || {
            let start = at?;
            at = self.next_change(pin, start + 1);
            Some(Pulse { high: self.high(pin, start), start, end: at.unwrap_or(self.len()), whole: start > 0 && at.is_some() })
        })
    }

    /// The width of one bit in samples, from the shortest pulse width that recurs.
    pub fn bit_width(&self, pins: &[usize]) -> Option<f64> {
        const PULSES: usize = 65_536;
        let mut widths: Vec<f64> = pins
            .iter()
            .flat_map(|&pin| self.pulses(pin).filter(|p| p.whole).take(PULSES))
            .map(|p| p.len() as f64)
            .collect();
        widths.sort_unstable_by(f64::total_cmp);
        // One narrow glitch is not a bit, so among many pulses a width has to come back.
        let recurs = (widths.len() / 50).max(1);
        let mut unit = widths.iter().enumerate().find(|(i, w)| widths.partition_point(|v| *v <= *w * 1.25 + 1.) - i >= recurs).map(|(_, w)| *w)?;
        for _ in 0..3 {
            let (mut samples, mut bits) = (0., 0.);
            for w in &widths[..widths.partition_point(|w| *w < unit * 10.5)] {
                let n = (w / unit).round();
                if n >= 1. && (w / unit - n).abs() < 0.25 {
                    samples += w;
                    bits += n;
                }
            }
            if bits > 0. {
                unit = samples / bits;
            }
        }
        Some(unit)
    }
}

fn input(frames: &Frames, ch: u8) -> &[f32] {
    frames[usize::from(ch)].as_ref().and_then(|f| timed(f)).map_or(&[], |(samples, ..)| samples)
}

/// The voltage at a fractional sample position.
fn between(data: &[f32], at: f64) -> f32 {
    let k = (at as usize).min(data.len() - 1);
    let part = (at - k as f64) as f32;
    match data.get(k + 1) {
        Some(next) if part > 0. => data[k] + (next - data[k]) * part.min(1.),
        _ => data[k],
    }
}
