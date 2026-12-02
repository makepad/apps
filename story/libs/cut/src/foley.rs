//! Procedural cinema foley: the `Foley` node's cues, synthesized as 48 kHz
//! stereo. Every sound is a pure function of its cue (kind, length, pitch,
//! weight, pan sweep, gain and seed), so a render, a preview and a test hear
//! the same samples, and a mix may render a cue once and keep it.
//!
//! Each generator is band-limited (sines, filtered noise, a polyBLEP saw),
//! runs through a DC blocker, and is shaped by a raised-cosine fade in and
//! out that starts and ends at exactly zero (no click, no pop). The result
//! is panned from `pan` to `pan_to` with an equal-power law and scaled so
//! its peak is `gain_db` under -3 dBFS (never past -0.2 dBFS). Rendering
//! allocates the output once; nothing in a sample loop allocates.

/// The rate every cue renders at: the mix's.
pub const FOLEY_RATE: u32 = 48_000;

/// The eleven sounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FoleyKind {
    /// Air rushing past: band-passed noise sweeping up and back down.
    Whoosh,
    /// A heavy hit: a falling sine thump, a click and a short room tail.
    Impact,
    /// A sub-bass sweep falling to 30 Hz.
    SubDrop,
    /// Tension building: rising filtered noise and rising tones.
    Riser,
    /// The reverse: falling noise and tones fading out.
    Downlifter,
    /// Breaking glass: a bright crash and a shower of glassy grains.
    Shatter,
    /// An interface click.
    UiClick,
    /// A mechanical key: press and release.
    KeyTap,
    /// A rotary detent's tick.
    Detent,
    /// A glittering, slowly beating high chord.
    Shimmer,
    /// A buzzing energy beam: a filtered saw with vibrato over a hum.
    LaserHum,
}

impl FoleyKind {
    pub const ALL: [FoleyKind; 11] = [
        Self::Whoosh, Self::Impact, Self::SubDrop, Self::Riser, Self::Downlifter, Self::Shatter,
        Self::UiClick, Self::KeyTap, Self::Detent, Self::Shimmer, Self::LaserHum,
    ];

    /// The source spelling: `@whoosh`, `@sub_drop`, …
    pub fn id(self) -> &'static str {
        match self {
            Self::Whoosh => "whoosh",
            Self::Impact => "impact",
            Self::SubDrop => "sub_drop",
            Self::Riser => "riser",
            Self::Downlifter => "downlifter",
            Self::Shatter => "shatter",
            Self::UiClick => "ui_click",
            Self::KeyTap => "key_tap",
            Self::Detent => "detent",
            Self::Shimmer => "shimmer",
            Self::LaserHum => "laser_hum",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.id() == id)
    }

    /// The length a cue has when it names none, in seconds.
    pub fn default_dur(self) -> f64 {
        match self {
            Self::Whoosh => 0.6,
            Self::Impact => 1.2,
            Self::SubDrop => 1.6,
            Self::Riser => 2.0,
            Self::Downlifter => 1.5,
            Self::Shatter => 1.2,
            Self::UiClick => 0.05,
            Self::KeyTap => 0.12,
            Self::Detent => 0.04,
            Self::Shimmer => 1.8,
            Self::LaserHum => 1.2,
        }
    }
}

/// `cue(@kind, at: …, dur: …, pan: …, pan_to: …, gain_db: …, pitch: …,
/// weight: …, seed: …)`: one sound of a `Foley` node.
#[derive(Clone, Debug, PartialEq)]
pub struct FoleyCue {
    pub kind: FoleyKind,
    /// When it starts, in cut seconds.
    pub at: f64,
    /// Its whole length (its decay included), seconds.
    pub dur: f64,
    /// Where it sits at its start and at its end, -1 left .. 1 right.
    pub pan: f64,
    pub pan_to: f64,
    /// Level against the generator's nominal -3 dBFS peak.
    pub gain_db: f64,
    /// Frequency scale: 2 is an octave up.
    pub pitch: f64,
    /// How heavy, 0.05..4: lower, longer and denser as it grows.
    pub weight: f64,
    /// Varies the noise and the grains; equal seeds sound the same.
    pub seed: u64,
}

impl FoleyCue {
    /// A cue of `kind` at `at` with every other field at its default.
    pub fn new(kind: FoleyKind, at: f64) -> Self {
        Self { kind, at, dur: kind.default_dur(), pan: 0.0, pan_to: 0.0, gain_db: 0.0, pitch: 1.0, weight: 1.0, seed: 0 }
    }

    /// Its stereo frames at [`FOLEY_RATE`].
    pub fn frames(&self) -> usize {
        ((self.dur.max(0.0) * FOLEY_RATE as f64).round() as usize).max(1)
    }

    /// Its first frame on the mix's sample grid.
    pub fn first_frame(&self) -> i64 {
        (self.at * FOLEY_RATE as f64).round() as i64
    }

    /// A key of everything the samples depend on (not `at`): equal keys,
    /// equal samples.
    pub fn sound_key(&self) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        let mut eat = |bits: u64| {
            for byte in bits.to_le_bytes() {
                hash ^= byte as u64;
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        eat(self.kind as u64);
        for value in [self.dur, self.pan, self.pan_to, self.gain_db, self.pitch, self.weight] {
            eat(value.to_bits());
        }
        eat(self.seed);
        hash
    }
}

/// xorshift64*: deterministic noise.
struct Rng(u64);

impl Rng {
    fn new(seed: u64, kind: FoleyKind) -> Self {
        // Never zero; the kind decorrelates kinds sharing a seed.
        Self((seed ^ 0x9e37_79b9_7f4a_7c15).wrapping_mul(0xbf58_476d_1ce4_e5b9) ^ ((kind as u64 + 1) << 32) | 1)
    }

    /// Uniform in [0, 1).
    fn unit(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Uniform in [-1, 1).
    fn bipolar(&mut self) -> f64 {
        self.unit() * 2.0 - 1.0
    }
}

/// A trapezoidal state-variable filter (zero-delay feedback): stable under
/// per-sample cutoff sweeps.
#[derive(Default)]
struct Svf {
    ic1: f64,
    ic2: f64,
}

/// Low, band and high pass outputs of one [`Svf`] step.
struct SvfOut {
    low: f64,
    band: f64,
    high: f64,
}

impl Svf {
    fn run(&mut self, x: f64, cutoff: f64, q: f64) -> SvfOut {
        let fc = cutoff.clamp(10.0, FOLEY_RATE as f64 * 0.45);
        let g = (std::f64::consts::PI * fc / FOLEY_RATE as f64).tan();
        let k = 1.0 / q.max(0.05);
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        SvfOut { low: v2, band: v1, high: x - k * v1 - v2 }
    }
}

/// A band-limited sawtooth (polyBLEP), phase in cycles.
struct Saw {
    phase: f64,
}

impl Saw {
    fn run(&mut self, freq: f64) -> f64 {
        let dt = (freq / FOLEY_RATE as f64).clamp(0.0, 0.45);
        let t = self.phase;
        let mut value = 2.0 * t - 1.0;
        if t < dt {
            let u = t / dt;
            value -= u + u - u * u - 1.0;
        } else if t > 1.0 - dt {
            let u = (t - 1.0) / dt;
            value -= u * u + u + u + 1.0;
        }
        self.phase += dt;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        value
    }
}

/// A sine oscillator by phase accumulation (for swept frequencies).
struct Sine {
    phase: f64,
}

impl Sine {
    fn run(&mut self, freq: f64) -> f64 {
        let value = (std::f64::consts::TAU * self.phase).sin();
        self.phase = (self.phase + freq / FOLEY_RATE as f64).fract();
        value
    }
}

/// One glass grain of a shatter.
struct Grain {
    start: f64,
    freq: f64,
    decay: f64,
    amp: f64,
    side: f64,
}

/// The cue's samples, `[left, right]`, [`FoleyCue::frames`] of them.
pub fn render(cue: &FoleyCue) -> Vec<[f32; 2]> {
    let n = cue.frames();
    let rate = FOLEY_RATE as f64;
    let pitch = if cue.pitch.is_finite() && cue.pitch > 0.0 { cue.pitch.clamp(0.125, 8.0) } else { 1.0 };
    let weight = if cue.weight.is_finite() { cue.weight.clamp(0.05, 4.0) } else { 1.0 };
    let dur = n as f64 / rate;
    let mut rng = Rng::new(cue.seed, cue.kind);
    // Mid and side, before the DC blocker, the fades and the pan.
    let mut ms = vec![[0.0f64; 2]; n];
    let tau = std::f64::consts::TAU;
    match cue.kind {
        FoleyKind::Whoosh => {
            let (mut band, mut side, mut rumble) = (Svf::default(), Svf::default(), Svf::default());
            for (i, frame) in ms.iter_mut().enumerate() {
                let u = i as f64 / n as f64;
                let swell = (std::f64::consts::PI * u).sin().powi(2);
                let fc = 250.0 * pitch * (1.0 + 14.0 * swell);
                let air = band.run(rng.bipolar(), fc, 0.9).band;
                let wide = side.run(rng.bipolar(), fc * 1.1, 0.9).band;
                let low = rumble.run(rng.bipolar(), 380.0 * pitch, 0.7).low * 0.5 * weight.sqrt();
                *frame = [(air + low) * swell, wide * 0.35 * swell];
            }
        }
        FoleyKind::Impact => {
            let (mut thump, mut click, mut body, mut room, mut room_side) = (Sine { phase: 0.0 }, Svf::default(), Svf::default(), Svf::default(), Svf::default());
            let decay = 0.22 * weight.sqrt();
            for (i, frame) in ms.iter_mut().enumerate() {
                let s = i as f64 / rate;
                let freq = (42.0 + 75.0 * (-s / 0.045).exp()) * pitch / weight.powf(0.25);
                let low = thump.run(freq) * (-s / decay).exp();
                let snap = click.run(rng.bipolar(), 4200.0 * pitch, 0.7).low * (-s / 0.012).exp() * 0.8;
                let knock = body.run(rng.bipolar(), 180.0 * pitch, 2.0).band * (-s / 0.12).exp() * 1.5;
                let tail = room.run(rng.bipolar(), 1400.0 * pitch, 0.6).low * (-s / (0.45 * weight.sqrt())).exp() * 0.18;
                let wide = room_side.run(rng.bipolar(), 1600.0 * pitch, 0.6).low * (-s / (0.45 * weight.sqrt())).exp() * 0.12;
                *frame = [low + snap + knock + tail, wide];
            }
        }
        FoleyKind::SubDrop => {
            let mut osc = Sine { phase: 0.0 };
            for (i, frame) in ms.iter_mut().enumerate() {
                let s = i as f64 / rate;
                let freq = (30.0 + 90.0 * (-s / (0.25 * dur)).exp()) * pitch;
                let x = osc.run(freq) * (-s / (0.6 * dur * weight.sqrt().min(1.5))).exp();
                *frame = [(1.6 * x).tanh() / 1.6f64.tanh(), 0.0];
            }
        }
        FoleyKind::Riser | FoleyKind::Downlifter => {
            let rising = cue.kind == FoleyKind::Riser;
            let (mut band, mut band_side) = (Svf::default(), Svf::default());
            let mut tones = [Sine { phase: 0.0 }, Sine { phase: 0.33 }, Sine { phase: 0.66 }];
            for (i, frame) in ms.iter_mut().enumerate() {
                let u = i as f64 / n as f64;
                let (fc, amp, tone_freq) = if rising {
                    (300.0 * pitch * (8000.0f64 / 300.0).powf(u.powf(1.5)), u * u, 110.0 * pitch * 2f64.powf(3.0 * u))
                } else {
                    (6000.0 * pitch * (200.0f64 / 6000.0).powf(u.powf(0.7)), (1.0 - u).powf(1.5), 880.0 * pitch * 2f64.powf(-3.0 * u))
                };
                let noise = band.run(rng.bipolar(), fc, 2.5).band;
                let wide = band_side.run(rng.bipolar(), fc * 1.05, 2.5).band;
                let detune = [0.994, 1.0, 1.006];
                let mut tone = 0.0;
                let mut tone_side = 0.0;
                for (k, osc) in tones.iter_mut().enumerate() {
                    let v = osc.run(tone_freq * detune[k]);
                    tone += v;
                    tone_side += v * (k as f64 - 1.0);
                }
                *frame = [(noise + tone * 0.12 * weight.sqrt()) * amp, (wide * 0.4 + tone_side * 0.05) * amp];
            }
        }
        FoleyKind::Shatter => {
            let count = (30.0 + 50.0 * weight).round() as usize;
            let mut grains = Vec::with_capacity(count);
            for _ in 0..count {
                let start = rng.unit().powi(2) * 0.6 * dur;
                grains.push(Grain {
                    start,
                    freq: (2000.0 + 7000.0 * rng.unit()) * pitch,
                    decay: 0.01 + 0.05 * rng.unit(),
                    amp: (0.2 + 0.8 * rng.unit()) * (-start / 0.3).exp(),
                    side: rng.bipolar(),
                });
            }
            let mut crash = Svf::default();
            for (i, frame) in ms.iter_mut().enumerate() {
                let s = i as f64 / rate;
                let mut mid = crash.run(rng.bipolar(), 2500.0 * pitch, 0.7).high * (-s / 0.08).exp() * 0.9;
                let mut side = 0.0;
                for grain in &grains {
                    let age = s - grain.start;
                    if age < 0.0 || age > grain.decay * 8.0 {
                        continue;
                    }
                    let v = (tau * grain.freq * age).sin() * (-age / grain.decay).exp() * grain.amp * (age / 0.0005).min(1.0);
                    mid += v * 0.25;
                    side += v * 0.25 * grain.side;
                }
                *frame = [mid, side];
            }
        }
        FoleyKind::UiClick => {
            for (i, frame) in ms.iter_mut().enumerate() {
                let s = i as f64 / rate;
                let tone = (tau * 2200.0 * pitch * s).sin() * (-s / 0.006).exp() + 0.3 * (tau * 4400.0 * pitch * s).sin() * (-s / 0.003).exp();
                *frame = [tone + rng.bipolar() * 0.2 * (-s / 0.001).exp(), 0.0];
            }
        }
        FoleyKind::KeyTap => {
            let (mut press, mut release) = (Svf::default(), Svf::default());
            let up = 0.55 * dur;
            for (i, frame) in ms.iter_mut().enumerate() {
                let s = i as f64 / rate;
                let mut x = press.run(rng.bipolar(), 3500.0 * pitch, 3.0).band * (-s / 0.004).exp() * 2.0
                    + (tau * 180.0 * pitch * s).sin() * (-s / 0.012).exp() * 0.6;
                if s >= up {
                    let r = s - up;
                    x += release.run(rng.bipolar(), 4200.0 * pitch, 3.0).band * (-r / 0.003).exp() * 0.8;
                }
                *frame = [x, 0.0];
            }
        }
        FoleyKind::Detent => {
            for (i, frame) in ms.iter_mut().enumerate() {
                let s = i as f64 / rate;
                let x = (tau * 1400.0 * pitch * s).sin() * (-s / 0.003).exp()
                    + (tau * 260.0 * pitch * s).sin() * (-s / 0.008).exp() * 0.5
                    + rng.bipolar() * (-s / 0.0008).exp() * 0.3;
                *frame = [x, 0.0];
            }
        }
        FoleyKind::Shimmer => {
            const RATIOS: [f64; 6] = [1.0, 1.5, 2.0, 3.0, 4.0, 6.0];
            for (i, frame) in ms.iter_mut().enumerate() {
                let s = i as f64 / rate;
                let u = i as f64 / n as f64;
                let rise = (u / 0.3).min(1.0);
                let env = rise * rise * (3.0 - 2.0 * rise) * (1.0 - u).powf(1.2);
                let tremolo = 1.0 + 0.15 * (tau * 5.5 * s).sin();
                let (mut left, mut right) = (0.0, 0.0);
                for (k, ratio) in RATIOS.iter().enumerate() {
                    let f = 660.0 * pitch * ratio;
                    let amp = 1.0 / (k as f64 + 1.0);
                    left += (tau * f * 0.9975 * s).sin() * amp;
                    right += (tau * f * 1.0025 * s + k as f64).sin() * amp;
                }
                let (left, right) = (left * env * tremolo, right * env * tremolo);
                *frame = [(left + right) * 0.5, (left - right) * 0.5];
            }
        }
        FoleyKind::LaserHum => {
            let (mut saw, mut saw_side, mut hum) = (Saw { phase: 0.0 }, Saw { phase: 0.5 }, Sine { phase: 0.0 });
            let (mut filter, mut filter_side) = (Svf::default(), Svf::default());
            for (i, frame) in ms.iter_mut().enumerate() {
                let s = i as f64 / rate;
                let f = 110.0 * pitch * (1.0 + 0.01 * (tau * 5.0 * s).sin());
                let fc = (1200.0 + 800.0 * (tau * 0.7 * s).sin()) * pitch;
                let beam = filter.run(saw.run(f), fc, 1.2).low;
                let wide = filter_side.run(saw_side.run(f * 1.007), fc, 1.2).low * 0.3;
                let body = hum.run(55.0 * pitch) * 0.3 * weight.sqrt();
                let attack = (s / 0.03).min(1.0);
                *frame = [(beam + body) * attack, wide * attack];
            }
        }
    }
    finish(&mut ms, cue, n)
}

/// DC block, fades, pan sweep and level: the common tail of every
/// generator.
fn finish(ms: &mut [[f64; 2]], cue: &FoleyCue, n: usize) -> Vec<[f32; 2]> {
    let rate = FOLEY_RATE as f64;
    // A one-pole DC blocker (about 8 Hz) on mid and side.
    let r = 1.0 - std::f64::consts::TAU * 8.0 / rate;
    let mut prev = [[0.0f64; 2]; 2];
    for frame in ms.iter_mut() {
        for c in 0..2 {
            let x = frame[c];
            let y = x - prev[c][0] + r * prev[c][1];
            prev[c] = [x, y];
            frame[c] = y;
        }
    }
    // Raised-cosine fades that start and end at exactly zero.
    let fade_in = ((0.003 * rate) as usize).min(n / 10).max(1);
    let fade_out = ((0.02 * rate) as usize).min(n / 4).max(1);
    let last = n.saturating_sub(1).max(1) as f64;
    let mut out = vec![[0.0f32; 2]; n];
    let mut stereo: Vec<[f64; 2]> = Vec::with_capacity(n);
    let mut envelope: Vec<f64> = Vec::with_capacity(n);
    for (i, frame) in ms.iter().enumerate() {
        let mut env = 1.0;
        if i < fade_in {
            env *= 0.5 - 0.5 * (std::f64::consts::PI * i as f64 / fade_in as f64).cos();
        }
        let from_end = n - 1 - i;
        if from_end < fade_out {
            env *= 0.5 - 0.5 * (std::f64::consts::PI * from_end as f64 / fade_out as f64).cos();
        }
        // Equal power, centre unity on each side.
        let u = i as f64 / last;
        let pan = (cue.pan + (cue.pan_to - cue.pan) * u).clamp(-1.0, 1.0);
        let angle = (pan + 1.0) * std::f64::consts::FRAC_PI_4;
        let (gl, gr) = (angle.cos() * std::f64::consts::SQRT_2, angle.sin() * std::f64::consts::SQRT_2);
        let [mid, side] = [frame[0] * env, frame[1] * env];
        stereo.push([mid * gl + side, mid * gr - side]);
        envelope.push(env);
    }
    // What DC a short sound keeps past the blocker (a click is over before
    // an 8 Hz filter acts) comes out exactly: each side less its mean,
    // spread over the fade envelope, so it still starts and ends at zero.
    let weight: f64 = envelope.iter().sum();
    if weight > 0.0 {
        for c in 0..2 {
            let mean = stereo.iter().map(|lr| lr[c]).sum::<f64>() / weight;
            for (lr, env) in stereo.iter_mut().zip(&envelope) {
                lr[c] -= mean * env;
            }
        }
    }
    let peak = stereo.iter().fold(0.0f64, |m, lr| m.max(lr[0].abs()).max(lr[1].abs()));
    if !(peak > 1e-12) {
        return out;
    }
    let level = 10f64.powf(cue.gain_db.clamp(-96.0, 24.0) / 20.0) * std::f64::consts::FRAC_1_SQRT_2;
    let scale = level.min(0.977) / peak;
    for (slot, lr) in out.iter_mut().zip(&stereo) {
        *slot = [(lr[0] * scale) as f32, (lr[1] * scale) as f32];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cinema_foley_generates_bounded_dc_free_stereo_for_all_11_kinds() {
        assert_eq!(FoleyKind::ALL.len(), 11);
        for kind in FoleyKind::ALL {
            assert_eq!(FoleyKind::from_id(kind.id()), Some(kind), "{kind:?} round-trips its id");
            let cue = FoleyCue { pan: -0.7, pan_to: 0.7, seed: 7, ..FoleyCue::new(kind, 0.0) };
            let frames = render(&cue);
            assert_eq!(frames.len(), cue.frames(), "{kind:?}: one frame per sample of its length");
            assert!(frames.iter().all(|f| f[0].is_finite() && f[1].is_finite()), "{kind:?}: finite samples");
            let peak = frames.iter().fold(0.0f32, |m, f| m.max(f[0].abs()).max(f[1].abs()));
            assert!(peak > 0.3 && peak <= 0.98, "{kind:?}: bounded and audible, peak {peak}");
            // No click: it starts and ends at silence.
            assert_eq!(frames[0], [0.0, 0.0], "{kind:?}: starts at zero");
            assert_eq!(frames[frames.len() - 1], [0.0, 0.0], "{kind:?}: ends at zero");
            // No DC: each side's mean is far under its peak.
            for c in 0..2 {
                let mean = frames.iter().map(|f| f[c] as f64).sum::<f64>() / frames.len() as f64;
                assert!(mean.abs() < 2e-3, "{kind:?}: channel {c} DC {mean}");
            }
            // The pan sweeps left to right: the left side leads early, the
            // right late (UiClick and Detent are too short to tell apart
            // by halves, but sweep all the same).
            let energy = |range: std::ops::Range<usize>, c: usize| frames[range].iter().map(|f| (f[c] as f64).powi(2)).sum::<f64>();
            let half = frames.len() / 2;
            if frames.len() > 4800 {
                assert!(energy(0..half, 0) > energy(0..half, 1), "{kind:?}: left first");
                assert!(energy(half..frames.len(), 1) > energy(half..frames.len(), 0), "{kind:?}: right last");
            }
            // Deterministic: the same cue, the same samples; another seed
            // differs for the noisy kinds.
            assert_eq!(render(&cue), frames, "{kind:?}: deterministic");
        }
        let a = render(&FoleyCue::new(FoleyKind::Whoosh, 0.0));
        let b = render(&FoleyCue { seed: 3, ..FoleyCue::new(FoleyKind::Whoosh, 0.0) });
        assert_ne!(a, b, "the seed varies the noise");
        // gain_db scales the peak, and a large gain is still bounded.
        let quiet = render(&FoleyCue { gain_db: -12.0, ..FoleyCue::new(FoleyKind::Impact, 0.0) });
        let loud = render(&FoleyCue { gain_db: 24.0, ..FoleyCue::new(FoleyKind::Impact, 0.0) });
        let peak = |f: &[[f32; 2]]| f.iter().fold(0.0f32, |m, f| m.max(f[0].abs()).max(f[1].abs()));
        assert!((peak(&quiet) as f64 - 0.7071 * 10f64.powf(-12.0 / 20.0)).abs() < 1e-3, "{}", peak(&quiet));
        assert!(peak(&loud) <= 0.98, "{}", peak(&loud));
    }
}
