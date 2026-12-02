//! The studio mastering bus a cut's mix runs through when its output names
//! one (`output: {… mastering: @cinema}`): 28 Hz sub-rumble high-pass,
//! three-band tone EQ, mid/side sub-bass mono with a gentle widening above
//! it, a stereo-linked RMS glue compressor, subtle asymmetric tape warmth
//! and a 4x oversampled true-peak look-ahead brickwall limiter. The mix's
//! loudness gain ([`crate::mix::AudioMix::gain`]) drives the chain's input,
//! and [`crate::mix::Normalizer`] finds it by measuring the chain's own
//! output (BS.1770-4), so the master lands on its LUFS target with its true
//! peak under the ceiling.
//!
//! Pure and deterministic: sample by sample, no allocation after
//! construction, the same output whatever block sizes it is fed in.

/// `mastering: {eq: [low_db, mid_db, high_db] comp: 1 tape: 0.3 width: 1.08
/// sub_mono_hz: 120 true_peak_db: -1 lufs: -14}`; fields left out are the
/// `@cinema` preset's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MasteringSpec {
    /// Tone EQ in dB: a warm low shelf at 90 Hz, a clarity bell at 3.2 kHz
    /// and an air shelf at 11 kHz.
    pub eq: [f64; 3],
    /// Glue compression, 0 (off) .. 1 (-16 dB threshold at 2.5:1).
    pub comp: f64,
    /// Tape warmth, 0 (clean) .. 1.
    pub tape: f64,
    /// Stereo width above `sub_mono_hz`: 1 leaves it, 1.08 widens gently.
    pub width: f64,
    /// Below this the mix is mono (Hz); 0 keeps the side whole.
    pub sub_mono_hz: f64,
    /// The limiter's true-peak ceiling, dBTP.
    pub true_peak_db: f64,
    /// The integrated loudness the master is normalized to, LUFS, when the
    /// output names no `loudness` of its own.
    pub lufs: f64,
}

impl MasteringSpec {
    /// `@cinema`: a trailer's master.
    pub const CINEMA: MasteringSpec = MasteringSpec { eq: [1.0, 0.75, 1.5], comp: 1.0, tape: 0.3, width: 1.08, sub_mono_hz: 120.0, true_peak_db: -1.0, lufs: -14.0 };

    /// A preset by name.
    pub fn preset(name: &str) -> Option<MasteringSpec> {
        match name {
            "cinema" => Some(Self::CINEMA),
            _ => None,
        }
    }
}

impl Default for MasteringSpec {
    fn default() -> Self {
        Self::CINEMA
    }
}

const RATE: f64 = crate::mix::SAMPLE_RATE as f64;

/// An RBJ-cookbook biquad, transposed direct form II, in f64.
#[derive(Clone, Copy, Debug)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad {
    fn identity() -> Self {
        Self { b: [1.0, 0.0, 0.0], a: [0.0, 0.0], z: [0.0; 2] }
    }

    fn from(b: [f64; 3], a: [f64; 3]) -> Self {
        Self { b: [b[0] / a[0], b[1] / a[0], b[2] / a[0]], a: [a[1] / a[0], a[2] / a[0]], z: [0.0; 2] }
    }

    fn high_pass(freq: f64, q: f64) -> Self {
        let w = std::f64::consts::TAU * (freq / RATE).clamp(1e-5, 0.49);
        let (cos, alpha) = (w.cos(), w.sin() / (2.0 * q));
        Self::from([(1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0], [1.0 + alpha, -2.0 * cos, 1.0 - alpha])
    }

    fn peak(freq: f64, q: f64, db: f64) -> Self {
        if db == 0.0 {
            return Self::identity();
        }
        let w = std::f64::consts::TAU * (freq / RATE).clamp(1e-5, 0.49);
        let a = 10f64.powf(db / 40.0);
        let (cos, alpha) = (w.cos(), w.sin() / (2.0 * q));
        Self::from([1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a], [1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a])
    }

    /// A shelf of slope 1: low (`high` false) or high.
    fn shelf(freq: f64, db: f64, high: bool) -> Self {
        if db == 0.0 {
            return Self::identity();
        }
        let w = std::f64::consts::TAU * (freq / RATE).clamp(1e-5, 0.49);
        let a = 10f64.powf(db / 40.0);
        let (cos, sin) = (w.cos(), w.sin());
        let alpha = sin / 2.0 * std::f64::consts::SQRT_2;
        let root = 2.0 * a.sqrt() * alpha;
        if high {
            Self::from(
                [a * ((a + 1.0) + (a - 1.0) * cos + root), -2.0 * a * ((a - 1.0) + (a + 1.0) * cos), a * ((a + 1.0) + (a - 1.0) * cos - root)],
                [(a + 1.0) - (a - 1.0) * cos + root, 2.0 * ((a - 1.0) - (a + 1.0) * cos), (a + 1.0) - (a - 1.0) * cos - root],
            )
        } else {
            Self::from(
                [a * ((a + 1.0) - (a - 1.0) * cos + root), 2.0 * a * ((a - 1.0) - (a + 1.0) * cos), a * ((a + 1.0) - (a - 1.0) * cos - root)],
                [(a + 1.0) + (a - 1.0) * cos + root, -2.0 * ((a - 1.0) + (a + 1.0) * cos), (a + 1.0) + (a - 1.0) * cos - root],
            )
        }
    }

    #[inline]
    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// Taps either side of an interpolated point in the true-peak detector.
const TP_HALF: usize = 8;
const TP_TAPS: usize = 2 * TP_HALF;
/// Interpolated points between samples (4x oversampling: three between).
const TP_PHASES: usize = 3;
/// The limiter's look-ahead: 3 ms.
const LOOKAHEAD: usize = 144;
/// Headroom under the ceiling the limiter aims at, dB: what a smooth gain
/// curve may let the band-limited signal overshoot between samples.
const TP_MARGIN_DB: f64 = 0.1;

/// The 4x oversampled true-peak look-ahead brickwall limiter.
struct Limiter {
    /// Interpolation weights: phase k is the point k/4 past the middle
    /// sample of the history.
    phases: [[f64; TP_TAPS]; TP_PHASES],
    /// Input history per channel (ring of [`TP_TAPS`]).
    history: [[f64; TP_TAPS]; 2],
    at: usize,
    /// The peak of the last interval (sample to sample), for the gain the
    /// next sample needs (an inter-sample peak touches both ends).
    last_peak: f64,
    /// Required gains for the look-ahead window (ring of [`LOOKAHEAD`]).
    required: [f64; LOOKAHEAD],
    /// Released gains for the smoothing box (ring of [`LOOKAHEAD`]) and
    /// their running sum.
    released: [f64; LOOKAHEAD],
    released_sum: f64,
    release_gain: f64,
    release_coef: f64,
    /// The signal, delayed to meet its gain (ring of [`LOOKAHEAD`]).
    delay: [[f64; 2]; LOOKAHEAD],
    count: usize,
    ceiling: f64,
    hard: f64,
}

impl Limiter {
    fn new(true_peak_db: f64) -> Self {
        let mut phases = [[0.0; TP_TAPS]; TP_PHASES];
        for (k, phase) in phases.iter_mut().enumerate() {
            let frac = (k + 1) as f64 / 4.0;
            let mut sum = 0.0;
            for (j, tap) in phase.iter_mut().enumerate() {
                // Tap j is history sample (newest - j); the point lies
                // `frac` past sample (newest - TP_HALF).
                let d = (TP_HALF as f64 - frac) - j as f64;
                let sinc = if d.abs() < 1e-12 { 1.0 } else { (std::f64::consts::PI * d).sin() / (std::f64::consts::PI * d) };
                let u = d / (TP_HALF as f64 + 1.0);
                let window = if u.abs() >= 1.0 { 0.0 } else { 0.42 + 0.5 * (std::f64::consts::PI * u).cos() + 0.08 * (std::f64::consts::TAU * u).cos() };
                *tap = sinc * window;
                sum += *tap;
            }
            for tap in phase.iter_mut() {
                *tap /= sum;
            }
        }
        let hard = 10f64.powf(true_peak_db / 20.0);
        Self {
            phases,
            history: [[0.0; TP_TAPS]; 2],
            at: 0,
            last_peak: 0.0,
            required: [1.0; LOOKAHEAD],
            released: [1.0; LOOKAHEAD],
            released_sum: LOOKAHEAD as f64,
            release_gain: 1.0,
            // About 60 ms of release.
            release_coef: 1.0 - (-1.0 / (0.06 * RATE)).exp(),
            delay: [[0.0; 2]; LOOKAHEAD],
            count: 0,
            ceiling: 10f64.powf((true_peak_db - TP_MARGIN_DB) / 20.0),
            hard,
        }
    }

    /// Samples from an input to its output.
    const LATENCY: usize = TP_HALF + LOOKAHEAD - 1;

    #[inline]
    fn run(&mut self, x: [f64; 2]) -> [f64; 2] {
        // The history; the newest sample at `at`.
        self.at = (self.at + 1) % TP_TAPS;
        self.history[0][self.at] = x[0];
        self.history[1][self.at] = x[1];
        // The interval after sample m = newest - TP_HALF: its own value and
        // the three points inside, on both channels.
        let m_index = (self.at + TP_TAPS - TP_HALF) % TP_TAPS;
        let mut peak = self.history[0][m_index].abs().max(self.history[1][m_index].abs());
        for phase in &self.phases {
            for channel in &self.history {
                let mut y = 0.0;
                for (j, tap) in phase.iter().enumerate() {
                    y += tap * channel[(self.at + TP_TAPS - j) % TP_TAPS];
                }
                peak = peak.max(y.abs());
            }
        }
        // Sample m needs the gain of both intervals it bounds.
        let need = peak.max(self.last_peak);
        self.last_peak = peak;
        let required = if need > self.ceiling { self.ceiling / need } else { 1.0 };
        let slot = self.count % LOOKAHEAD;
        self.required[slot] = required;
        // The window [m - LOOKAHEAD + 1, m]: the gain sample m - LOOKAHEAD
        // + 1 must be at or under so that the box below reaches every peak
        // in time.
        let window_min = self.required.iter().fold(1.0f64, |m, g| m.min(*g));
        self.release_gain = if window_min < self.release_gain { window_min } else { self.release_gain + (window_min - self.release_gain) * self.release_coef };
        self.released_sum += self.release_gain - self.released[slot];
        self.released[slot] = self.release_gain;
        let gain = (self.released_sum / LOOKAHEAD as f64).min(1.0);
        // The sample the gain belongs to: m - LOOKAHEAD + 1, which the
        // delay line gives back as m enters.
        let m = [self.history[0][m_index], self.history[1][m_index]];
        let out = self.delay[slot];
        self.delay[slot] = m;
        self.count += 1;
        [(out[0] * gain).clamp(-self.hard, self.hard), (out[1] * gain).clamp(-self.hard, self.hard)]
    }
}

/// The chain's running state. Feed it the mix sample by sample; each
/// output is the master of the input [`MasterChain::LATENCY`] samples
/// earlier.
pub struct MasterChain {
    gain: f64,
    high_pass: [Biquad; 2],
    eq: [[Biquad; 3]; 2],
    side_high_pass: [Biquad; 2],
    side_width: f64,
    sub_mono: bool,
    comp_on: bool,
    comp_power: f64,
    comp_attack: f64,
    comp_release: f64,
    comp_ratio: f64,
    tape: f64,
    tape_dc: [[f64; 2]; 2],
    limiter: Limiter,
}

/// The glue compressor's threshold (RMS dBFS) and soft knee width (dB).
const COMP_THRESHOLD_DB: f64 = -16.0;
const COMP_KNEE_DB: f64 = 6.0;
/// The tape curve's drive and bias.
const TAPE_DRIVE: f64 = 1.6;
const TAPE_BIAS: f64 = 0.12;

impl MasterChain {
    /// Samples from an input to its output.
    pub const LATENCY: usize = Limiter::LATENCY;

    /// The chain for `spec`, its input scaled by `gain` (the loudness
    /// normalization's).
    pub fn new(spec: &MasteringSpec, gain: f64) -> Self {
        let channel_eq = || [
            Biquad::shelf(90.0, spec.eq[0], false),
            Biquad::peak(3200.0, 0.9, spec.eq[1]),
            Biquad::shelf(11_000.0, spec.eq[2], true),
        ];
        let butterworth = std::f64::consts::FRAC_1_SQRT_2;
        let sub_mono = spec.sub_mono_hz > 0.0;
        let comp = spec.comp.clamp(0.0, 1.0);
        Self {
            gain,
            high_pass: [Biquad::high_pass(28.0, butterworth); 2],
            eq: [channel_eq(), channel_eq()],
            // Linkwitz-Riley: two Butterworth sections.
            side_high_pass: [Biquad::high_pass(spec.sub_mono_hz.max(1.0), butterworth); 2],
            side_width: spec.width.clamp(0.0, 2.0),
            sub_mono,
            comp_on: comp > 0.0,
            comp_power: 0.0,
            comp_attack: 1.0 - (-1.0 / (0.012 * RATE)).exp(),
            comp_release: 1.0 - (-1.0 / (0.120 * RATE)).exp(),
            comp_ratio: 1.0 + 1.5 * comp,
            tape: spec.tape.clamp(0.0, 1.0),
            tape_dc: [[0.0; 2]; 2],
            limiter: Limiter::new(spec.true_peak_db.clamp(-20.0, 0.0)),
        }
    }

    /// One stereo frame in; the master of the frame [`Self::LATENCY`]
    /// samples earlier out.
    #[inline]
    pub fn process(&mut self, left: f64, right: f64) -> [f64; 2] {
        let mut x = [left * self.gain, right * self.gain];
        // Sub rumble out, then the tone.
        for c in 0..2 {
            x[c] = self.high_pass[c].run(x[c]);
            for band in &mut self.eq[c] {
                x[c] = band.run(x[c]);
            }
        }
        // Mid/side: the side's lows out (mono bass), the rest a little
        // wider.
        let mid = 0.5 * (x[0] + x[1]);
        let mut side = 0.5 * (x[0] - x[1]);
        if self.sub_mono {
            let [first, second] = &mut self.side_high_pass;
            side = second.run(first.run(side));
        }
        side *= self.side_width;
        x = [mid + side, mid - side];
        // Glue: stereo-linked RMS with a soft knee.
        if self.comp_on {
            let power = 0.5 * (x[0] * x[0] + x[1] * x[1]);
            let coef = if power > self.comp_power { self.comp_attack } else { self.comp_release };
            self.comp_power += (power - self.comp_power) * coef;
            let level = 10.0 * (self.comp_power + 1e-20).log10();
            let over = level - COMP_THRESHOLD_DB;
            let slope = 1.0 / self.comp_ratio - 1.0;
            let reduction = if 2.0 * over < -COMP_KNEE_DB {
                0.0
            } else if 2.0 * over.abs() <= COMP_KNEE_DB {
                slope * (over + COMP_KNEE_DB / 2.0).powi(2) / (2.0 * COMP_KNEE_DB)
            } else {
                slope * over
            };
            let gain = 10f64.powf(reduction / 20.0);
            x = [x[0] * gain, x[1] * gain];
        }
        // Tape: an asymmetric tanh, unity at small levels, its DC removed.
        if self.tape > 0.0 {
            let bias = TAPE_BIAS.tanh();
            let norm = TAPE_DRIVE * (1.0 - bias * bias);
            let r = 1.0 - std::f64::consts::TAU * 5.0 / RATE;
            for c in 0..2 {
                let warm = ((TAPE_DRIVE * x[c] + TAPE_BIAS).tanh() - bias) / norm;
                let y = x[c] + (warm - x[c]) * self.tape;
                let [prev_x, prev_y] = self.tape_dc[c];
                let blocked = y - prev_x + r * prev_y;
                self.tape_dc[c] = [y, blocked];
                x[c] = blocked;
            }
        }
        self.limiter.run(x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mix::{AudioMix, SAMPLE_RATE};
    use crate::{AssetRef, CutDoc, MediaRef};
    use makepad_stage_audio_media::pcm::TrackPcm;
    use std::collections::HashMap;
    use std::sync::Arc;

    const A: &str = "ast_yqzlg4xa4mbgpzs6e2qsuqwhsu";
    const A_REV: &str = "arev_5ab3f998fd4a7b6860a9337b9924be40ad341d12276e341079ce2093539c715f";

    fn deinterleave(samples: &[f32]) -> [Vec<f32>; 2] {
        [samples.iter().step_by(2).copied().collect(), samples.iter().skip(1).step_by(2).copied().collect()]
    }

    #[test]
    fn studio_mastering_chain_hits_lufs_and_respects_true_peak_ceiling() {
        // Three seconds of drums and bass: a kick every half second (a
        // falling sine with a sharp attack), a bass line, hats and a hot
        // square-ish lead with inter-sample overs, at a quiet level.
        let rate = 48_000.0;
        let frames: Vec<[i16; 2]> = (0..(3.0 * rate) as usize).map(|i| {
            let s = i as f64 / rate;
            let beat = s % 0.5;
            let kick = (std::f64::consts::TAU * (50.0 + 90.0 * (-beat / 0.03).exp()) * beat).sin() * (-beat / 0.15).exp();
            let bass = (std::f64::consts::TAU * 55.0 * s).sin() * 0.35;
            let lead = ((std::f64::consts::TAU * 1250.0 * s).sin() * 3.0).tanh() * 0.25;
            let hat = ((i as u64).wrapping_mul(2_654_435_761) % 1000) as f64 / 500.0 - 1.0;
            let hat = hat * (-(s % 0.25) / 0.02).exp() * 0.15;
            let l = (kick * 0.5 + bass + lead + hat) * 0.12;
            let r = (kick * 0.5 + bass - lead * 0.5 + hat) * 0.12;
            [(l * 32767.0) as i16, (r * 32767.0) as i16]
        }).collect();
        let source = format!(
            "use mod.flow.*\nuse mod.cut.*\nlet music = AudioClip{{src: asset(\"{A}\", \"{A_REV}\") span: [0.0, 3.0]}}\nlet title = Title{{text: \"t\"}}\n\
             let out = CutOutput{{frame: title.out(@frame) audio: [conn(1, music.out(@audio))]}}\n\
             Flow{{\n kind: @cut\n output: {{width: 64 height: 36 fps: 30 mastering: @cinema}}\n duration: 3.0\n music, title, out\n}}\n"
        );
        let doc = Arc::new(CutDoc::load(&source).unwrap_or_else(|errors| panic!("{errors:?}")));
        assert_eq!(doc.output.mastering, Some(MasteringSpec::CINEMA), "`mastering: @cinema` is the cinema preset");
        let media = MediaRef::Asset(AssetRef { id: A.into(), rev: A_REV.into() });
        let mut mix = AudioMix::new(doc, HashMap::from([(media, Arc::new(TrackPcm { frames, sample_rate: SAMPLE_RATE }))]));
        let total = 3 * SAMPLE_RATE as u64;
        let (raw, _) = mix.normalize(total).expect("measured");
        assert!(raw < -20.0, "the source is quiet: {raw} LUFS");
        let whole = mix.output_f32(0, total as usize);
        // Loudness: on target.
        let lufs = makepad_audio_dsp::loudness::integrated_lufs(&whole, SAMPLE_RATE).expect("loud");
        assert!((lufs - MasteringSpec::CINEMA.lufs).abs() < 0.5, "master at {lufs} LUFS");
        // True peak: under the ceiling, measured by the shared meter's own
        // 4x interpolator.
        let [left, right] = deinterleave(&whole);
        let true_peak = makepad_audio_dsp::loudness::true_peak(&left).max(makepad_audio_dsp::loudness::true_peak(&right));
        let true_peak_db = 20.0 * true_peak.log10();
        assert!(true_peak_db <= MasteringSpec::CINEMA.true_peak_db + 0.05, "true peak {true_peak_db} dBTP");
        // Chunked as an export pushes it (a video frame at a time), the
        // master is the same, sample for sample.
        let mut chunks = Vec::new();
        let mut at = 0u64;
        while at < total {
            let n = 1600.min(total - at) as usize;
            chunks.extend(mix.output_f32(at, n));
            at += n as u64;
        }
        assert_eq!(chunks, whole, "the master does not depend on how it is cut into blocks");
        // The sub-bass is mono: 50 Hz only in the side (left against
        // right) comes out with (almost) no side at all; 2 kHz in the side
        // comes out wider.
        let side_out = |freq: f64| {
            let mut chain = MasterChain::new(&MasteringSpec { comp: 0.0, tape: 0.0, eq: [0.0; 3], ..MasteringSpec::CINEMA }, 0.25);
            let mut energy = 0.0;
            for i in 0..48_000 {
                let v = (std::f64::consts::TAU * freq * i as f64 / rate).sin();
                let [l, r] = chain.process(v, -v);
                if i > 24_000 {
                    energy += (0.5 * (l - r)).powi(2);
                }
            }
            (energy / 23_999.0).sqrt() / (0.25 * std::f64::consts::FRAC_1_SQRT_2)
        };
        assert!(side_out(50.0) < 0.2, "50 Hz side kept at {}", side_out(50.0));
        assert!((side_out(2000.0) - 1.08).abs() < 0.03, "2 kHz side widened to {}", side_out(2000.0));
    }
}
