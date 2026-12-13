//! Measured CH1 → series resistor → CH2/DUT → common ground.
//! Calculations use voltages at the two fixture nodes, independent of AFG settings.
use crate::{
    bus_record::timed,
    capture::{Channel, Coupling, Frame},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Continuity,
    Resistance,
    Capacitance,
    Diode,
    Impedance,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Interval {
    /// First and last observed open sample. A single-sample opening has zero
    /// observed span; its physical duration is unresolved.
    pub start_seconds: f64,
    pub end_seconds: f64,
    /// Both ends have an adjacent observed closed sample with uninterrupted excitation.
    pub complete: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Open,
    Short,
    Resistance {
        ohms: f64,
    },
    Continuity {
        ohms: Option<f64>,
        closed: Option<bool>,
        breaks: Vec<Interval>,
        observed_seconds: f64,
    },
    Capacitance {
        farads: f64,
        tau_seconds: f64,
    },
    Diode {
        forward_volts: f64,
        current_amps: f64,
    },
    Impedance {
        hz: f64,
        real_ohms: f64,
        imag_ohms: f64,
        magnitude_ohms: f64,
        phase_degrees: f64,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Reading {
    pub record: u64,
    pub samples: usize,
    pub origin_seconds: f64,
    pub step_seconds: f64,
    pub value: Value,
}

struct Pair<'a> {
    src: &'a [f32],
    dut: &'a [f32],
    dt: f64,
    origin: f64,
    series: f64,
    source_floor: f64,
    dut_floor: f64,
}
impl Pair<'_> {
    fn drop_floor(&self) -> f64 {
        self.source_floor + self.dut_floor
    }
    fn t(&self, i: usize) -> f64 {
        self.origin + i as f64 * self.dt
    }
}

pub(crate) fn measure(
    mode: Mode,
    source: Option<&Frame>,
    dut: Option<&Frame>,
    series_ohms: f64,
    continuity_ohms: f64,
) -> Result<Reading, &'static str> {
    let source = source.ok_or("CH1 source waveform unavailable")?;
    let dut = dut.ok_or("CH2 DUT waveform unavailable")?;
    if source.channel != Channel::Ch1
        || dut.channel != Channel::Ch2
        || ![source, dut]
            .iter()
            .all(|f| f.channel_enabled[0] && f.channel_enabled[1])
    {
        return Err("Enable CH1 source and CH2 DUT");
    }
    if source.hardware_frames != dut.hardware_frames || source.sequence != dut.sequence {
        return Err("CH1 and CH2 belong to different acquisitions");
    }
    if source.clipped || dut.clipped {
        return Err("Input clipped; increase its voltage range");
    }
    if source.coupling != Coupling::DC || dut.coupling != Coupling::DC {
        return Err("Use high-impedance DC coupling on both inputs");
    }
    if !series_ohms.is_finite()
        || series_ohms <= 0.
        || (mode == Mode::Continuity && !(continuity_ohms.is_finite() && continuity_ohms > 0.))
    {
        return Err("Enter a positive finite resistance");
    }
    if ![source, dut]
        .iter()
        .all(|f| f.volts_per_div.is_finite() && f.volts_per_div > 0.)
    {
        return Err("Input voltage calibration unavailable");
    }
    let x = timed(source).ok_or("CH1 needs calibrated timed samples")?;
    let y = timed(dut).ok_or("CH2 needs calibrated timed samples")?;
    let aligned = |a: (&[f32], f64, f64), b: (&[f32], f64, f64)| {
        let n = a.0.len();
        n >= 8
            && n == b.0.len()
            && a.1 > 0.
            && b.1 > 0.
            && (a.1 - b.1).abs() * n as f64 + (a.2 - b.2).abs() <= a.1 * 0.001
            && (a.2 + a.1 * (n - 1) as f64).is_finite()
    };
    // A short opening can lie entirely between two certified display samples.
    // Prefer a finer, shared RAW aperture for contact timing and report its own duration.
    let mut samples = (x, y);
    if mode == Mode::Continuity {
        if let (Some(a), Some(b)) = (&source.phase_raw, &dut.phase_raw) {
            let raw = (
                (a.samples.as_slice(), a.x_increment, a.x_origin),
                (b.samples.as_slice(), b.x_increment, b.x_origin),
            );
            if (a.x_increment < x.1 || !aligned(x, y)) && aligned(raw.0, raw.1) {
                samples = raw;
            }
        }
    }
    if !aligned(samples.0, samples.1) {
        return Err("CH1 and CH2 need aligned sample clocks and apertures");
    }
    let ((x, dt, origin), (y, _, _)) = samples;
    if origin + dt <= origin {
        return Err("Sample interval is unresolved on the calibrated time axis");
    }
    // Two nominal input codes over eight divisions on the DHO924S 12-bit ADC.
    // This is a decision floor, not a component-accuracy specification.
    let p = Pair {
        src: x,
        dut: y,
        dt,
        origin,
        series: series_ohms,
        source_floor: source.volts_per_div / 256.,
        dut_floor: dut.volts_per_div / 256.,
    };
    if mode != Mode::Continuity && x.iter().chain(y).any(|v| !v.is_finite()) {
        return Err("Acquisition contains a gap");
    }
    let value = match mode {
        Mode::Continuity => continuity(&p, continuity_ohms)?,
        Mode::Impedance => impedance(&p, source, dut)?,
        Mode::Capacitance => capacitance(&p)?,
        Mode::Resistance | Mode::Diode => plateau_reading(&p, mode)?,
    };
    Ok(Reading {
        record: source.hardware_frames,
        samples: x.len(),
        origin_seconds: origin,
        step_seconds: dt,
        value,
    })
}

fn bounds(data: &[f32]) -> (f64, f64) {
    data.iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &v| {
            (lo.min(v.into()), hi.max(v.into()))
        })
}
fn mean(data: &[f32]) -> f64 {
    data.iter().map(|&v| f64::from(v)).sum::<f64>() / data.len() as f64
}

#[derive(Clone, Copy)]
struct Plateau {
    first: usize,
    end: usize,
    high: bool,
}
enum Excitation {
    Dc,
    Steps(Vec<Plateau>),
}

fn excitation(p: &Pair) -> Result<Excitation, &'static str> {
    let (lo, hi) = bounds(p.src);
    let span = hi - lo;
    if span <= (4. * p.source_floor).max(0.01 * hi.abs().max(lo.abs())) {
        return Ok(Excitation::Dc);
    }
    if span < 8. * p.drop_floor() {
        return Err("Source step is below the measurement resolution");
    }
    let limit = (0.04 * span).max(2. * p.source_floor);
    let mut runs = Vec::new();
    let mut counts = [0usize; 2];
    let mut start = 0;
    let classify = |v: f32| {
        if f64::from(v) <= lo + limit {
            Some(false)
        } else if f64::from(v) >= hi - limit {
            Some(true)
        } else {
            None
        }
    };
    while start < p.src.len() {
        let level = classify(p.src[start]);
        let mut end = start + 1;
        while end < p.src.len() && classify(p.src[end]) == level {
            end += 1;
        }
        if let Some(high) = level.filter(|_| end - start >= 8) {
            counts[usize::from(high)] += end - start;
            runs.push(Plateau {
                first: start,
                end,
                high,
            });
        }
        start = end;
    }
    if counts.contains(&0) || counts.iter().sum::<usize>() < p.src.len() * 4 / 5 {
        return Err("Need two steady source plateaus or measured DC");
    }
    Ok(Excitation::Steps(runs))
}

fn steady_level(p: &Pair, first: usize, end: usize) -> Result<(f64, f64), &'static str> {
    let s = mean(&p.src[first..end]);
    let ys = &p.dut[first..end];
    let output = mean(ys);
    let (lo, hi) = bounds(ys);
    if hi - lo > (4. * p.dut_floor).max(0.012 * (s.abs().max(output.abs()))) {
        return Err("DUT voltage has not settled on the source plateau");
    }
    Ok((s, output))
}
fn divider(p: &Pair, vs: f64, vd: f64) -> Result<Value, &'static str> {
    if vs.abs() < 8. * p.drop_floor() {
        return Err("Insufficient measured excitation");
    }
    let drop = vs - vd;
    if drop.abs() <= p.drop_floor() {
        return Ok(Value::Open);
    }
    if vd.abs() <= p.dut_floor {
        return Ok(Value::Short);
    }
    let ohms = p.series * (vd / drop);
    if !ohms.is_finite() || ohms <= 0. {
        return Err("Voltages do not describe a passive resistance");
    }
    Ok(Value::Resistance { ohms })
}

fn plateau_reading(p: &Pair, mode: Mode) -> Result<Value, &'static str> {
    let (low, high) = match excitation(p)? {
        Excitation::Dc => (None, steady_level(p, 0, p.src.len())?),
        Excitation::Steps(runs) => {
            let mut sums = [(0., 0., 0usize); 2];
            let mut extrema = [(f64::INFINITY, f64::NEG_INFINITY); 2];
            for r in runs {
                let n = ((r.end - r.first) / 4).max(4);
                let (s, d) = steady_level(p, r.end - n, r.end)?;
                let k = usize::from(r.high);
                let group = &mut sums[k];
                group.0 += s * n as f64;
                group.1 += d * n as f64;
                group.2 += n;
                extrema[k] = (extrema[k].0.min(d), extrema[k].1.max(d));
            }
            let values = sums.map(|(s, d, n)| (s / n as f64, d / n as f64));
            if extrema
                .iter()
                .any(|&(lo, hi)| hi - lo > (4. * p.dut_floor).max(0.02 * (values[1].0 - values[0].0)))
            {
                return Err("DUT changed between source plateaus");
            }
            (Some(values[0]), values[1])
        }
    };
    if mode == Mode::Resistance {
        let (s, d) = low.unwrap_or((0., 0.));
        return divider(p, high.0 - s, high.1 - d);
    }
    // The higher positive-current plateau is the actual operating point.
    let forward = low.filter(|&(s, d)| s - d > high.0 - high.1).unwrap_or(high);
    let (s, d) = forward;
    if s.abs() < 8. * p.drop_floor() {
        return Err("Need positive measured forward excitation");
    }
    let drop = s - d;
    if drop.abs() <= p.drop_floor() {
        return Ok(Value::Open);
    }
    if drop <= 0. || d < -p.dut_floor {
        return Err("No measured positive diode operating point");
    }
    if d.abs() <= p.dut_floor {
        return Ok(Value::Short);
    }
    let current_amps = drop / p.series;
    if !current_amps.is_finite() {
        return Err("Forward current exceeds the usable range");
    }
    Ok(Value::Diode {
        forward_volts: d,
        current_amps,
    })
}

fn continuity(p: &Pair, threshold: f64) -> Result<Value, &'static str> {
    let mut breaks = Vec::new();
    let mut first_open: Option<(usize, bool)> = None;
    let mut last_drive = 0.;
    let mut previous = None;
    let mut last_ohms = None;
    let mut observed_steps = 0usize;
    let mut known = false;
    // Rthreshold/(Rseries + Rthreshold) without overflowing the resistance sum.
    let fraction = if threshold > p.series {
        1. / (1. + p.series / threshold)
    } else {
        let ratio = threshold / p.series;
        ratio / (1. + ratio)
    };
    for (i, (&s, &d)) in p.src.iter().zip(p.dut).enumerate() {
        let (s, d) = (f64::from(s), f64::from(d));
        let drop = s - d;
        let mut closed = None;
        last_ohms = None;
        if s.is_finite() && d.is_finite() && s.abs() >= 8. * p.drop_floor() {
            let aligned = if s < 0. { -d } else { d };
            if aligned >= -p.dut_floor && aligned <= s.abs() + p.drop_floor() {
                // Compare voltage drops directly. The band represents unresolved readings at the threshold.
                let boundary = fraction * s;
                let distance = (d - boundary) * s.signum();
                let band = p.dut_floor + fraction * p.source_floor;
                if distance.abs() > band {
                    closed = Some(distance < 0.);
                }
                if aligned > p.dut_floor && drop.abs() > p.drop_floor() {
                    let ohms = p.series * (d / drop);
                    last_ohms = (ohms.is_finite() && ohms >= 0.).then_some(ohms);
                }
            }
        }
        known |= closed.is_some();
        // A drive-polarity reversal passes through an unmeasurable zero-current interval.
        let adjacent = previous.is_some() && closed.is_some() && s.signum() == last_drive;
        observed_steps += usize::from(adjacent);
        if !adjacent || closed != Some(false) {
            if let Some((start, left_closed)) = first_open.take() {
                breaks.push(Interval {
                    start_seconds: p.t(start),
                    end_seconds: p.t(i - 1),
                    complete: left_closed && adjacent && closed == Some(true),
                });
            }
        }
        if closed == Some(false) {
            first_open.get_or_insert((i, adjacent && previous == Some(true)));
        }
        previous = closed;
        last_drive = s.signum();
    }
    if let Some((start, _)) = first_open {
        breaks.push(Interval {
            start_seconds: p.t(start),
            end_seconds: p.t(p.src.len() - 1),
            complete: false,
        });
    }
    if !known {
        return Err("No samples resolve the continuity threshold at this excitation");
    }
    Ok(Value::Continuity {
        ohms: last_ohms,
        closed: previous,
        breaks,
        observed_seconds: observed_steps as f64 * p.dt,
    })
}

fn impedance(p: &Pair, source: &Frame, dut: &Frame) -> Result<Value, &'static str> {
    let (lo, hi) = bounds(p.src);
    if hi - lo <= 8. * p.drop_floor() {
        return Err("Need a resolved AC excitation");
    }
    let (low_dut, high_dut) = bounds(p.dut);
    if high_dut - low_dut <= 2. * p.dut_floor {
        // A resolved periodic drive with no resolved AC response bounds the AC impedance.
        source.timing()?;
        return Ok(Value::Short);
    }
    let tone = crate::fra::measure(source, dut)?;
    let h = tone.peak[1] / tone.peak[0];
    let (sine, cosine) = tone.phase_deg.to_radians().sin_cos();
    let (x, y) = (h * cosine, h * sine);
    let drop = (1. - x).hypot(y);
    // Distinguish a resolved, almost-zero differential from a noisy subtraction.
    let (min_drop, max_drop) =
        p.src
            .iter()
            .zip(p.dut)
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), (&a, &b)| {
                let d = f64::from(a) - f64::from(b);
                (lo.min(d), hi.max(d))
            });
    if max_drop - min_drop <= 2. * p.drop_floor() {
        return Ok(Value::Open);
    }
    let residual = (0..2)
        .map(|i| tone.peak[i] * ((1. - tone.fraction[i]) / tone.fraction[i]).sqrt())
        .sum::<f64>();
    if drop * tone.peak[0] <= p.drop_floor().max(2. * residual) {
        return Err("Series-resistor AC voltage is unresolved");
    }
    // H = Vdut / Vsource. Z = Rs H / (1 - H), including the measured sign of phase.
    let den = drop * drop;
    let re = p.series * ((x * (1. - x) - y * y) / den);
    let im = p.series * (y / den);
    let magnitude = re.hypot(im);
    if !magnitude.is_finite() {
        return Err("Impedance exceeds the usable range");
    }
    Ok(Value::Impedance {
        hz: tone.frequency,
        real_ohms: re,
        imag_ohms: im,
        magnitude_ohms: magnitude,
        phase_degrees: im.atan2(re).to_degrees(),
    })
}

fn step_tau(p: &Pair, before: Plateau, after: Plateau) -> Result<f64, &'static str> {
    let level = mean(&p.src[after.end - 4..after.end]);
    let initial = mean(&p.dut[before.end - 4..before.end]);
    let swing = level - initial;
    if swing.abs() < 8. * p.drop_floor() {
        return Err("Capacitor step has too little voltage swing");
    }
    let start = before.end - 1;
    let fractions = [0.2, 0.35, 0.5, 0.65, 0.8];
    let mut at = [0.; 5];
    let mut count = 0;
    for i in start + 1..after.end {
        let a = (f64::from(p.dut[i - 1]) - initial) / swing;
        let b = (f64::from(p.dut[i]) - initial) / swing;
        while count < at.len() && a <= fractions[count] && fractions[count] <= b && b > a {
            at[count] = (i - 1 - start) as f64 + (fractions[count] - a) / (b - a);
            count += 1;
        }
        if count == at.len() {
            break;
        }
    }
    if count != at.len() {
        return Err("Need a complete 20–80% capacitor edge");
    }
    let span = at[4] - at[0];
    if span < 6. {
        return Err("Capacitor edge is below the time resolution");
    }
    if (after.first - before.end) as f64 > 0.15 * span {
        return Err("Source edge is too slow for this capacitor");
    }
    let tau_samples = span / 4_f64.ln();
    for i in 1..4 {
        let predicted = at[0] + tau_samples * (0.8_f64 / (1. - fractions[i])).ln();
        if (predicted - at[i]).abs() > (0.045 * span).max(0.6) {
            return Err("DUT edge does not fit a single RC time constant");
        }
    }
    // Integrate measured (Vs - Vdut) between the two interpolated crossings.
    // Charge divided by the observed change in voltage produces C; tau = Rs*C.
    let drop_at = |i: usize| f64::from(p.src[start + i]) - f64::from(p.dut[start + i]);
    let mut area = 0.;
    for i in (at[0].floor() as usize)..(at[4].ceil() as usize) {
        let left = (at[0] - i as f64).max(0.);
        let right = (at[4] - i as f64).min(1.);
        let a = drop_at(i);
        let delta = drop_at(i + 1) - a;
        area += (right - left) * (a + 0.5 * (left + right) * delta);
    }
    let tau = p.dt * area / (0.6 * swing);
    if !tau.is_finite() || tau <= 0. || (tau / (p.dt * tau_samples) - 1.).abs() > 0.08 {
        return Err("Measured current and RC time constant disagree");
    }
    Ok(tau)
}

fn capacitance(p: &Pair) -> Result<Value, &'static str> {
    let Excitation::Steps(runs) = excitation(p)? else {
        return Err("Use a square step to measure capacitance");
    };
    if p.src
        .iter()
        .zip(p.dut)
        .all(|(&x, &y)| (f64::from(x) - f64::from(y)).abs() <= p.drop_floor())
    {
        return Ok(Value::Open);
    }
    if p.dut.iter().all(|&v| f64::from(v).abs() <= p.dut_floor) {
        return Ok(Value::Short);
    }
    let mut taus = Vec::new();
    for pair in runs.windows(2).filter(|r| r[0].high != r[1].high) {
        match step_tau(p, pair[0], pair[1]) {
            Ok(tau) => taus.push(tau),
            Err(e)
                if pair[1].end == p.src.len()
                    && !taus.is_empty()
                    && e == "Need a complete 20–80% capacitor edge" => {}
            Err(e) => return Err(e),
        }
    }
    if taus.is_empty() {
        return Err("Need a resolved charge or discharge edge");
    }
    taus.sort_by(f64::total_cmp);
    let tau = taus[taus.len() / 2];
    if taus[taus.len() - 1] - taus[0] > 0.12 * tau {
        return Err("Charge and discharge time constants disagree");
    }
    let farads = tau / p.series;
    if !farads.is_finite() || farads <= 0. {
        return Err("Capacitance exceeds the usable range");
    }
    Ok(Value::Capacitance {
        farads,
        tau_seconds: tau,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{capture::PhaseSamples, plot::test_waveform};
    use std::{f64::consts::TAU, sync::Arc};

    fn fixture(x: Vec<f32>, y: Vec<f32>, dt: f64) -> (Frame, Frame) {
        let frame = |ch, data| {
            let mut f = test_waveform(97);
            f.channel = ch;
            f.channel_enabled = [true, true, false, false];
            f.coupling = Coupling::DC;
            f.volts_per_div = 0.25;
            f.x_increment = dt;
            f.x_origin = -0.003;
            f.samples = data;
            f.timed_samples = Some(true);
            f
        };
        (frame(Channel::Ch1, x), frame(Channel::Ch2, y))
    }
    fn read(mode: Mode, a: &Frame, b: &Frame) -> Result<Value, &'static str> {
        measure(mode, Some(a), Some(b), 1000., 30.).map(|r| r.value)
    }
    fn close(actual: f64, expected: f64, error: f64) {
        assert!(
            (actual - expected).abs() <= error,
            "got {actual}, expected {expected} ± {error}"
        );
    }

    #[test]
    fn measures_dc_and_uses_the_difference_between_plateaus_to_cancel_offsets() {
        let (a, b) = fixture(vec![1.5; 200], vec![0.5; 200], 1e-5);
        assert_eq!(
            read(Mode::Resistance, &a, &b),
            Ok(Value::Resistance { ohms: 500. })
        );
        let x: Vec<_> = (0..1297)
            .map(|i| if i % 400 < 160 { 0.25 } else { 1.75 })
            .collect();
        let y = x.iter().map(|v| 0.04 + v / 3.).collect();
        let (a, mut b) = fixture(x, y, 1e-5);
        let Value::Resistance { ohms } = read(Mode::Resistance, &a, &b).unwrap() else {
            panic!()
        };
        close(ohms, 500., 1e-4);
        b.samples.copy_from_slice(&a.samples);
        assert_eq!(read(Mode::Resistance, &a, &b), Ok(Value::Open));
        b.samples.fill(0.);
        assert_eq!(read(Mode::Resistance, &a, &b), Ok(Value::Short));
        let (a, b) = fixture(vec![0.; 64], vec![0.; 64], 1e-5);
        assert!(read(Mode::Resistance, &a, &b).is_err());
    }

    #[test]
    fn diode_reads_actual_operating_current_and_rejects_reverse_current() {
        let x: Vec<f32> = (0..800).map(|i| if i % 160 < 60 { 0. } else { 1.7 }).collect();
        let y = x.iter().map(|v| if *v > 0. { 0.68 } else { 0. }).collect();
        let (a, b) = fixture(x, y, 1e-5);
        let Value::Diode {
            forward_volts,
            current_amps,
        } = read(Mode::Diode, &a, &b).unwrap()
        else {
            panic!()
        };
        close(forward_volts, 0.68, 1e-7);
        close(current_amps, 0.00102, 1e-9);
        let (a, b) = fixture(vec![-1.; 80], vec![-0.6; 80], 1e-5);
        assert!(read(Mode::Diode, &a, &b).is_err());
    }

    #[test]
    fn contact_breaks_are_bounded_by_samples_and_split_at_gaps_and_unexcited_portions() {
        let mut x = vec![1.; 30];
        let mut y = vec![0.005; 30];
        y[2..8].fill(1.);
        y[10] = 1.;
        y[12..20].fill(1.);
        y[15] = f32::NAN;
        x[17] = 0.;
        y[17] = 0.;
        x[29] = 0.;
        y[29] = 0.;
        let (a, b) = fixture(x, y, 1e-5);
        let Value::Continuity {
            ohms,
            closed,
            breaks,
            observed_seconds,
        } = read(Mode::Continuity, &a, &b).unwrap()
        else {
            panic!()
        };
        assert_eq!((ohms, closed), (None, None));
        let expected = [(2, 7), (10, 10), (12, 14), (16, 16), (18, 19)];
        assert_eq!(breaks.len(), expected.len());
        assert_eq!(
            breaks.iter().map(|v| v.complete).collect::<Vec<_>>(),
            [true, true, false, false, false]
        );
        for (interval, (first, last)) in breaks.iter().zip(expected) {
            close(interval.start_seconds, -0.003 + first as f64 * 1e-5, 1e-15);
            close(interval.end_seconds, -0.003 + last as f64 * 1e-5, 1e-15);
        }
        close(observed_seconds, 24. * 1e-5, 1e-15);
        let (a, ambiguous) = fixture(vec![1.; 30], vec![30. / 1030.; 30], 2e-6);
        assert!(read(Mode::Continuity, &a, &ambiguous).is_err());
        let (a, b) = fixture(vec![1.; 30], vec![0.005; 30], 2e-6);
        let Value::Continuity {
            ohms, closed, breaks, ..
        } = read(Mode::Continuity, &a, &b).unwrap()
        else {
            panic!()
        };
        assert_eq!(closed, Some(true));
        assert!(breaks.is_empty());
        close(ohms.unwrap(), 1000. * 0.005 / 0.995, 1e-5);
    }

    #[test]
    fn a_polarity_reversal_and_record_boundaries_do_not_complete_a_contact_interval() {
        let (a, b) = fixture(
            vec![1., 1., 1., 1., -1., -1., -1., -1.],
            vec![1., 1., 1., 1., -1., -1., -1., -1.],
            1e-6,
        );
        let Value::Continuity {
            closed,
            breaks,
            observed_seconds,
            ..
        } = read(Mode::Continuity, &a, &b).unwrap()
        else {
            panic!()
        };
        assert_eq!(closed, Some(false));
        assert_eq!(breaks.len(), 2);
        assert!(breaks.iter().all(|v| !v.complete));
        close(observed_seconds, 6e-6, 1e-15);
        close(breaks[0].end_seconds - breaks[0].start_seconds, 3e-6, 1e-15);
    }

    #[test]
    fn returns_measured_capacitance_on_both_polarities_and_rejects_a_ramp_or_unresolved_step() {
        let dt = 2e-6;
        let farads = 100e-9;
        let tau = 1000. * farads;
        let mut state = 0.2;
        let mut src = Vec::new();
        let mut out = Vec::new();
        for i in 0..2550 {
            let input = if i / 500 % 2 == 0 { 0.2 } else { 1.7 };
            src.push(input as f32);
            out.push(state as f32);
            state = input + (state - input) * (-dt / tau as f64).exp();
        }
        let (a, mut b) = fixture(src, out, dt);
        let Value::Capacitance {
            farads: measured,
            tau_seconds,
        } = read(Mode::Capacitance, &a, &b).unwrap()
        else {
            panic!()
        };
        close(measured, farads, farads * 0.002);
        close(tau_seconds, tau, tau * 0.002);
        b.samples = a.samples.iter().map(|x| 0.5 * x).collect();
        assert!(read(Mode::Capacitance, &a, &b).is_err());
        b.samples = (0..a.samples.len())
            .map(|i| {
                let f = ((i % 500) as f32 / 200.).min(1.);
                if i < 500 {
                    0.2
                } else if i / 500 % 2 != 0 {
                    0.2 + 1.5 * f
                } else {
                    1.7 - 1.5 * f
                }
            })
            .collect();
        assert!(read(Mode::Capacitance, &a, &b).is_err());
        b.samples.clone_from(&a.samples);
        assert_eq!(read(Mode::Capacitance, &a, &b), Ok(Value::Open));
        b.samples.fill(0.);
        assert_eq!(read(Mode::Capacitance, &a, &b), Ok(Value::Short));
    }

    #[test]
    fn measured_sine_impedance_recovers_resistor_inductor_and_capacitor_signs() {
        for hz in [100., 300., 1000., 3000., 10000.] {
            let dt = 1. / (hz * 61.7);
            for (r, x) in [
                (470., 0.),
                (22., TAU * hz * 0.1),
                (15., -1. / (TAU * hz * 330e-9)),
            ] {
                // Specify DUT current; derive excitation and both node voltages independently.
                let mut src = Vec::new();
                let mut out = Vec::new();
                let amps = 0.5 / (1000_f64 + r).hypot(x);
                for i in 0..1003 {
                    let (si, co) = (TAU * hz * dt * i as f64 + 0.31).sin_cos();
                    let vd = amps * (r * si + x * co);
                    out.push((0.17 + vd) as f32);
                    src.push((0.41 + vd + 1000. * amps * si) as f32);
                }
                let (a, b) = fixture(src, out, dt);
                let Value::Impedance {
                    hz: f,
                    real_ohms,
                    imag_ohms,
                    magnitude_ohms,
                    phase_degrees,
                } = read(Mode::Impedance, &a, &b).unwrap()
                else {
                    panic!()
                };
                close(f, hz, 0.0001 * hz);
                close(real_ohms, r, 0.05);
                close(imag_ohms, x, 0.05);
                close(magnitude_ohms, r.hypot(x), 0.05);
                close(phase_degrees, x.atan2(r).to_degrees(), 0.02);
            }
        }
        let dt = 1. / 64000.;
        let x: Vec<_> = (0..1024).map(|i| (TAU * i as f64 / 64.).sin() as f32).collect();
        let (a, mut b) = fixture(x.clone(), x, dt);
        assert_eq!(read(Mode::Impedance, &a, &b), Ok(Value::Open));
        b.samples.fill(0.);
        assert_eq!(read(Mode::Impedance, &a, &b), Ok(Value::Short));
    }

    #[test]
    fn a_break_between_display_samples_is_timed_on_the_finer_common_raw_aperture() {
        let (mut a, mut b) = fixture(vec![1.; 32], vec![0.; 32], 10e-6);
        let mut output = vec![0.; 64];
        output[21..24].fill(1.);
        for (f, samples) in [(&mut a, vec![1.; 64]), (&mut b, output)] {
            f.phase_raw = Some(Arc::new(PhaseSamples {
                samples,
                x_origin: 0.001,
                x_increment: 1e-6,
            }));
        }
        let reading = measure(Mode::Continuity, Some(&a), Some(&b), 1000., 50.).unwrap();
        assert_eq!(
            (reading.samples, reading.origin_seconds, reading.step_seconds),
            (64, 0.001, 1e-6)
        );
        let Value::Continuity {
            breaks,
            observed_seconds,
            ..
        } = reading.value
        else {
            panic!()
        };
        assert_eq!(breaks.len(), 1);
        assert!(breaks[0].complete);
        close(breaks[0].end_seconds - breaks[0].start_seconds, 2e-6, 1e-15);
        close(observed_seconds, 63e-6, 1e-15);
        Arc::get_mut(b.phase_raw.as_mut().unwrap()).unwrap().x_origin += 1e-6;
        let reading = measure(Mode::Continuity, Some(&a), Some(&b), 1000., 50.).unwrap();
        assert_eq!(reading.samples, 32);
        let Value::Continuity { breaks, .. } = reading.value else {
            panic!()
        };
        assert!(breaks.is_empty());
    }

    #[test]
    fn rejects_unmatched_uncalibrated_or_clipped_inputs_and_prefers_certified_raw_over_envelopes() {
        let (mut a, mut b) = fixture(vec![1.; 128], vec![0.5; 128], 1e-5);
        assert!(measure(Mode::Resistance, None, Some(&b), 1000., 30.).is_err());
        assert!(measure(Mode::Resistance, Some(&a), None, 1000., 30.).is_err());
        assert!(measure(Mode::Resistance, Some(&a), Some(&b), 0., 30.).is_err());
        assert!(measure(Mode::Continuity, Some(&a), Some(&b), 1000., f64::NAN).is_err());
        b.hardware_frames += 1;
        assert!(read(Mode::Resistance, &a, &b).is_err());
        b.hardware_frames -= 1;
        b.sequence += 1;
        assert!(read(Mode::Resistance, &a, &b).is_err());
        b.sequence -= 1;
        b.clipped = true;
        assert!(read(Mode::Continuity, &a, &b).is_err());
        b.clipped = false;
        b.coupling = Coupling::AC;
        assert!(read(Mode::Resistance, &a, &b).is_err());
        b.coupling = Coupling::DC;
        b.x_origin += b.x_increment;
        assert!(read(Mode::Resistance, &a, &b).is_err());
        b.x_origin = a.x_origin;
        b.x_increment *= 1.001;
        assert!(read(Mode::Resistance, &a, &b).is_err());
        b.x_increment = a.x_increment;
        b.timed_samples = None;
        assert!(read(Mode::Resistance, &a, &b).is_err());
        for f in [&mut a, &mut b] {
            f.timed_samples = Some(false);
            f.phase_raw = Some(Arc::new(PhaseSamples {
                samples: f.samples.clone(),
                x_increment: f.x_increment,
                x_origin: f.x_origin,
            }));
            f.samples.fill(-193.);
        }
        assert_eq!(
            read(Mode::Resistance, &a, &b),
            Ok(Value::Resistance { ohms: 1000. })
        );
    }
}
