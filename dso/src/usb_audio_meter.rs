//! Measures USB audio: a short history of each stream, the columns of its waveform, and its
//! levels, spectrum, fundamental and distortion. Full scale is 1.0 and 0 dBFS.
#![forbid(unsafe_code)]
use crate::spectrum::{RealFft, SHORTEST};

/// Frames kept of each channel: 0.7 s at 48 kHz.
pub const HISTORY: usize = 32_768;
/// 170 ms and bins of 5.9 Hz at 48 kHz.
pub const FFT: usize = SHORTEST;
/// Columns of a spectrum on its logarithmic frequency axis, which begins at `LOWEST_HZ`.
pub const COLUMNS: usize = 384;
pub const LOWEST_HZ: f32 = 20.;
/// Columns of a waveform; each has a lowest and a highest sample.
pub const WAVE_COLUMNS: usize = 1024;
/// Where nothing was measured.
pub const FLOOR_DB: f32 = -160.;

pub fn db(power: f32) -> f32 {
    if power > 1e-16 { 10. * power.log10() } else { FLOOR_DB }
}
/// The frequency at the right end of a spectrum, from the rates in use.
pub fn top_hz(rate: u32) -> f32 {
    match rate {
        0..=50_000 => 24_000.,
        50_001..=100_000 => 48_000.,
        _ => 96_000.,
    }
}

/// The newest frames of a stream's first two channels, by frame number.
pub struct History {
    rings: [Box<[f32]>; 2],
    pub channels: usize,
    /// The number behind the newest frame, and how many frames before it have no gap.
    pub end: u64,
    pub run: usize,
}
impl Default for History {
    fn default() -> Self {
        Self { rings: std::array::from_fn(|_| vec![0.; HISTORY].into()), channels: 1, end: 0, run: 0 }
    }
}
impl History {
    pub fn clear(&mut self, channels: usize) {
        (self.channels, self.end, self.run) = (channels.clamp(1, 2), 0, 0);
    }
    /// Interleaved frames of `channels` channels, the first of them numbered `start`.
    pub fn push(&mut self, start: u64, samples: &[f32], channels: usize) {
        if start != self.end {
            (self.end, self.run) = (start, 0);
        }
        for frame in samples.chunks_exact(channels.max(1)) {
            let at = self.end as usize % HISTORY;
            for (ring, v) in self.rings.iter_mut().zip(frame) {
                ring[at] = *v;
            }
            self.end += 1;
        }
        self.run = (self.run + samples.len() / channels.max(1)).min(HISTORY);
    }
    pub fn start(&self) -> u64 {
        self.end - self.run as u64
    }
    fn at(&self, channel: usize, frame: u64) -> f32 {
        self.rings[channel][frame as usize % HISTORY]
    }
    /// The newest `n` frames that have no gap, the oldest first.
    pub fn newest(&self, channel: usize, n: usize) -> impl Iterator<Item = f32> + '_ {
        (self.end - n.min(self.run) as u64..self.end).map(move |frame| self.at(channel, frame))
    }
    /// The last rising edge through zero from which `span` frames follow before `end`. A signal
    /// has to come from below a tenth of its peak, so noise at the edge does not trigger.
    pub fn edge(&self, channel: usize, span: f64, end: f64) -> Option<f64> {
        /// Tones from 12 Hz at 48 kHz have an edge in here.
        const SEARCH: u64 = 4096;
        let last = (end - span).floor();
        if last <= self.start() as f64 {
            return None;
        }
        let last = (last as u64).min(self.end - 1);
        let first = last.saturating_sub(SEARCH).max(self.start());
        let peak = (first..=last).fold(0f32, |peak, i| peak.max(self.at(channel, i).abs()));
        if peak < 1e-5 {
            return None;
        }
        let (mut armed, mut found) = (false, None);
        let mut before = self.at(channel, first);
        for i in first + 1..=last {
            let v = self.at(channel, i);
            armed |= before < peak * -0.1;
            if armed && before < 0. && v >= 0. {
                found = Some((i - 1) as f64 + f64::from(-before / (v - before)));
                armed = false;
            }
            before = v;
        }
        found
    }
    /// The lowest and highest value in each column from the frame `from` on, `step` frames a
    /// column. Lines join the samples, so neighbouring columns meet. Columns without a signal
    /// have a low above their high.
    pub fn columns(&self, channel: usize, from: f64, step: f64, low: &mut [f32], high: &mut [f32]) {
        let (first, last) = (self.start() as f64, self.end as f64 - 1.);
        let between = |x: f64| {
            let i = x.floor();
            let a = self.at(channel, i as u64);
            let b = self.at(channel, (i as u64 + 1).min(self.end - 1));
            a + (b - a) * (x - i) as f32
        };
        for (n, (low, high)) in low.iter_mut().zip(high).enumerate() {
            let a = from + step * n as f64;
            let b = a + step;
            if a < first || b > last || self.run == 0 {
                (*low, *high) = (2., -2.);
                continue;
            }
            let (p, q) = (between(a), between(b));
            (*low, *high) = (p.min(q), p.max(q));
            for i in a.ceil() as u64..=b.floor() as u64 {
                let v = self.at(channel, i);
                (*low, *high) = (low.min(v), high.max(v));
            }
        }
    }
}

/// A channel's loudness in dBFS. A sine at full scale peaks at 0 and has -3.01 RMS.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    pub peak: f32,
    pub rms: f32,
    /// The highest peak, which falls slowly.
    pub hold: f32,
    /// A sample reached full scale a moment ago.
    pub clipped: bool,
    clip_left: f32,
}
impl Default for Level {
    fn default() -> Self {
        Self { peak: FLOOR_DB, rms: FLOOR_DB, hold: FLOOR_DB, clipped: false, clip_left: 0. }
    }
}
impl Level {
    /// Measure the newest `fresh` frames' peak and the RMS over the time of a transform.
    pub fn update(&mut self, history: &History, channel: usize, fresh: usize, seconds: f32) {
        const FALL_DB: f32 = 20.;
        const CLIP_SHOWN: f32 = 1.5;
        let peak = history.newest(channel, fresh).fold(0f32, |peak, v| peak.max(v.abs()));
        let n = FFT.min(history.run);
        let sum: f64 = history.newest(channel, n).map(|v| f64::from(v) * f64::from(v)).sum();
        self.peak = db(peak * peak);
        self.rms = if n == 0 { FLOOR_DB } else { db((sum / n as f64) as f32) };
        self.hold = (self.hold - FALL_DB * seconds).max(self.peak);
        self.clip_left = if peak >= 0.999_9 { CLIP_SHOWN } else { (self.clip_left - seconds).max(0.) };
        self.clipped = self.clip_left > 0.;
    }
}

/// The strongest tone of a channel, and what its harmonics add to it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tone {
    pub hz: Option<f32>,
    /// Harmonics 2 to 10 against the fundamental, as a ratio of amplitudes. `None` for a signal
    /// that is more than one tone, where the number would mean nothing.
    pub thd: Option<f32>,
}

/// The transform of one channel at a time.
pub struct Analyzer {
    fft: RealFft,
    window: Box<[f32]>,
    input: Box<[f32]>,
    /// Of bins 1 to N/2 - 1, a full-scale sine being 1.
    power: Vec<f32>,
}
impl Default for Analyzer {
    fn default() -> Self {
        let turn = std::f32::consts::TAU / FFT as f32;
        Self {
            fft: RealFft::default(),
            window: (0..FFT).map(|i| 0.5 - 0.5 * (turn * i as f32).cos()).collect(),
            input: vec![0.; FFT].into(),
            power: Vec::with_capacity(FFT / 2),
        }
    }
}
impl Analyzer {
    /// False until the history holds a whole transform.
    pub fn transform(&mut self, history: &History, channel: usize) -> bool {
        if history.run < FFT {
            return false;
        }
        for ((input, w), v) in self.input.iter_mut().zip(&self.window).zip(history.newest(channel, FFT)) {
            *input = v * w;
        }
        const FULL: f64 = (FFT * FFT) as f64 / 16.;
        self.power.clear();
        self.power.extend(self.fft.interior_powers(&self.input).map(|p| (p / FULL) as f32));
        true
    }
    fn bin(&self, k: usize) -> f32 {
        self.power.get(k.wrapping_sub(1)).copied().unwrap_or(0.)
    }
    /// The loudest bin of each column in dBFS. Where bins are wider than columns, lines join them.
    pub fn columns(&self, rate: u32, top: f32, out: &mut [f32]) {
        let bins_per_hz = FFT as f32 / rate.max(1) as f32;
        let ratio = (top / LOWEST_HZ).powf(1. / out.len() as f32);
        let mut a = LOWEST_HZ * bins_per_hz;
        for out in out {
            let b = a * ratio;
            let (first, last) = (a.ceil() as usize, b.floor() as usize);
            *out = if a >= (FFT / 2) as f32 {
                FLOOR_DB
            } else if last >= first {
                db((first..=last).fold(0f32, |most, k| most.max(self.bin(k))))
            } else {
                let mid = (a + b) * 0.5;
                let k = mid as usize;
                let (low, high) = (db(self.bin(k)), db(self.bin(k + 1)));
                low + (high - low) * mid.fract()
            };
            a = b;
        }
    }
    pub fn tone(&self, rate: u32) -> Tone {
        /// Bins on each side of a tone that its window spreads it over.
        const LOBE: usize = 3;
        /// Nearer to its harmonics the window's skirt would count as distortion.
        const APART: f32 = 10.;
        let hz_per_bin = rate as f32 / FFT as f32;
        let first = (LOWEST_HZ / hz_per_bin).ceil() as usize;
        let lobe = |k: usize| (k.saturating_sub(LOBE).max(1)..=k + LOBE).map(|k| self.bin(k)).sum::<f32>();
        let (mut peak, mut total) = (first, 0.);
        for k in first..FFT / 2 {
            total += self.bin(k);
            if self.bin(k) > self.bin(peak) {
                peak = k;
            }
        }
        // 96 dB under full scale there is only noise.
        if self.bin(peak) < 2.5e-10 {
            return Tone::default();
        }
        // The ratio of a Hann window's two largest bins says where between them the tone is.
        let (left, right) = (self.bin(peak - 1), self.bin(peak + 1));
        let ratio = (left.max(right) / self.bin(peak)).sqrt();
        let shift = ((2. * ratio - 1.) / (ratio + 1.)).clamp(0., 0.5);
        let at = peak as f32 + if right > left { shift } else { -shift };
        let fundamental = lobe(peak);
        let harmonics: f32 = (2..=10).map(|n| (at * n as f32).round() as usize)
            .take_while(|k| k + LOBE < FFT / 2).map(lobe).sum();
        let tonal = at >= APART && at * 2. < (FFT / 2 - LOBE) as f32 && fundamental + harmonics > 0.5 * total && harmonics < 0.25 * fundamental;
        Tone { hz: Some(at * hz_per_bin), thd: tonal.then(|| (harmonics / fundamental).sqrt()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two channels: a tone with harmonics 2 and 3 at the left, a quieter one at the right.
    fn signal(rate: u32, hz: f32, frames: usize) -> History {
        let mut h = History::default();
        h.clear(2);
        let samples: Vec<f32> = (0..frames).flat_map(|i| {
            let x = std::f64::consts::TAU * f64::from(hz) * i as f64 / f64::from(rate);
            [(0.5 * x.sin() + 0.004 * (2. * x).sin() + 0.003 * (3. * x).sin()) as f32, (0.05 * (2.5 * x).sin()) as f32]
        }).collect();
        for (i, block) in samples.chunks(480 * 2).enumerate() {
            h.push(i as u64 * 480, block, 2);
        }
        h
    }
    #[test]
    fn a_tone_has_its_level_frequency_and_distortion_at_every_rate() {
        let mut a = Analyzer::default();
        for rate in [44_100, 48_000, 96_000] {
            for hz in [220., 997., 3333.3] {
                let h = signal(rate, hz, 24_000);
                let mut level = Level::default();
                level.update(&h, 0, 4800, 0.1);
                assert!((level.peak + 6.02).abs() < 0.15 && (level.rms + 9.03).abs() < 0.1, "{rate} {hz} {level:?}");
                assert!(a.transform(&h, 0));
                let tone = a.tone(rate);
                assert!((tone.hz.unwrap() / hz - 1.).abs() < 2e-3, "{rate} {hz} {tone:?}");
                assert!((tone.thd.unwrap() - 0.01).abs() < 3e-4, "{rate} {hz} {tone:?}");
                let mut columns = [0.; COLUMNS];
                let top = top_hz(rate);
                a.columns(rate, top, &mut columns);
                let best = (0..COLUMNS).max_by(|a, b| columns[*a].total_cmp(&columns[*b])).unwrap();
                let at = LOWEST_HZ * (top / LOWEST_HZ).powf((best as f32 + 0.5) / COLUMNS as f32);
                assert!((at / hz - 1.).abs() < 0.04 && (columns[best] + 6.).abs() < 1.6, "{rate} {hz}: {at} {}", columns[best]);
                a.transform(&h, 1);
                assert!((a.tone(rate).hz.unwrap() / (2.5 * hz) - 1.).abs() < 2e-3);
            }
        }
    }
    #[test]
    fn noise_silence_and_chords_claim_no_distortion() {
        let mut h = History::default();
        h.push(0, &[0.; FFT], 1);
        let mut a = Analyzer::default();
        a.transform(&h, 0);
        assert_eq!(a.tone(48_000), Tone::default());
        let mut seed = 1u32;
        let noise: Vec<f32> = (0..FFT).map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed as i32 as f32 / i32::MAX as f32 * 0.3
        }).collect();
        h.push(FFT as u64, &noise, 1);
        a.transform(&h, 0);
        assert!(a.tone(48_000).hz.is_some() && a.tone(48_000).thd.is_none());
        let chord: Vec<f32> = (0..FFT).map(|i| {
            let x = std::f32::consts::TAU * 0.01 * i as f32;
            0.3 * x.sin() + 0.2 * (2. * x).sin()
        }).collect();
        h.push(2 * FFT as u64, &chord, 1);
        a.transform(&h, 0);
        assert!((a.tone(48_000).hz.unwrap() - 480.).abs() < 1. && a.tone(48_000).thd.is_none());
    }
    #[test]
    fn a_gap_starts_a_new_run() {
        let mut h = signal(48_000, 997., 9600);
        assert_eq!((h.start(), h.end, h.run), (0, 9600, 9600));
        h.push(10_000, &[0.25; 200], 2);
        assert_eq!((h.start(), h.end, h.run), (10_000, 10_100, 100));
        assert!(!Analyzer::default().transform(&h, 0));
        let (mut low, mut high) = ([0.; 4], [0.; 4]);
        h.columns(0, 9_950., 25., &mut low, &mut high);
        assert_eq!((low, high), ([2., 2., 0.25, 0.25], [-2., -2., 0.25, 0.25]));
    }
    #[test]
    fn the_edge_holds_a_wave_still_and_its_columns_meet() {
        let h = signal(48_000, 997., 24_000);
        for end in [23_000., 23_333., 24_000.] {
            let edge = h.edge(0, 960., end).unwrap();
            let turns = edge * 997. / 48_000.;
            assert!((turns - turns.round()).abs() < 2e-3 && edge + 960. <= end, "{turns}");
        }
        assert_eq!(h.edge(0, 24_000., 24_000.), None);
        for step in [0.23, 4.7] {
            let (mut low, mut high) = ([0.; WAVE_COLUMNS], [0.; WAVE_COLUMNS]);
            h.columns(0, 5000.4, step, &mut low, &mut high);
            assert!((0..WAVE_COLUMNS).all(|i| low[i] <= high[i]));
            assert!((1..WAVE_COLUMNS).all(|i| low[i] <= high[i - 1] + 1e-4 && high[i] >= low[i - 1] - 1e-4));
            assert!(high.iter().fold(0f32, |a, b| a.max(*b)) > 0.45);
        }
    }
    #[test]
    fn a_peak_is_held_and_falls_and_a_clip_shows_for_a_while() {
        let mut h = History::default();
        h.push(0, &[1.; 100], 1);
        let mut level = Level::default();
        level.update(&h, 0, 100, 0.1);
        assert_eq!((level.peak, level.hold, level.clipped), (0., 0., true));
        h.push(100, &[0.1; 100], 1);
        level.update(&h, 0, 100, 0.5);
        assert!((level.peak + 20.).abs() < 0.01 && (level.hold + 10.).abs() < 0.01 && level.clipped);
        level.update(&h, 0, 100, 1.);
        assert!((level.hold + 20.).abs() < 0.01 && !level.clipped);
    }
}
