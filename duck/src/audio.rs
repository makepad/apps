//! The duck's voice: quacks and chirps made on the audio thread, and the robot's microphone when it
//! is listened to. The callback owns its state; it takes no lock and allocates nothing.
use makepad_lock_free::{ring, Consumer, Producer};
use makepad_widgets::makepad_platform::audio::AudioBuffer;
use std::f32::consts::TAU;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    Quack,
    Chirp,
    Trill,
    Squawk,
}

impl Call {
    fn seconds(self) -> f32 {
        match self {
            Self::Quack => 0.32,
            Self::Chirp => 0.14,
            Self::Trill => 0.5,
            Self::Squawk => 0.4,
        }
    }

    /// The pitch in Hz `t` seconds in, and how rough the voice is, 0 to 1.
    fn pitch(self, t: f32) -> (f32, f32) {
        let part = t / self.seconds();
        match self {
            Self::Quack => (290. + 60. * (part * TAU * 0.5).sin() - 90. * part, 0.55),
            Self::Chirp => (900. + 900. * part, 0.),
            Self::Trill => (1000. + 240. * (t * 22. * TAU).sin() + 200. * part, 0.),
            Self::Squawk => (430. + 170. * (t * 9. * TAU).sin(), 0.9),
        }
    }
}

/// The robot's microphone, samples a second.
const MIC_RATE: f32 = 16_000.;
/// Loudness is measured 50 times a second, as often as the beak moves.
const LEVEL_HZ: f32 = 50.;

/// The screen's side.
pub struct Voice {
    calls: Producer<Call>,
    mic: Producer<i16>,
    /// How loud the voice is now, f32 bits from 0 to 1.
    pub level: Arc<AtomicU32>,
}

impl Voice {
    pub fn new() -> (Self, Synth) {
        let ((calls, called), (mic, heard)) = (ring(8), ring(MIC_RATE as usize / 2));
        let level = Arc::new(AtomicU32::new(0));
        let synth = Synth { calls: called, mic: heard, level: level.clone(), call: None, phase: 0., body: [Resonance::default(); 2], mic_at: 0., mic_now: 0., mic_next: 0., sum: 0., summed: 0 };
        (Self { calls, mic, level }, synth)
    }

    /// Eight calls wait at most: a ninth in that second is not missed.
    pub fn say(&mut self, call: Call) {
        let _ = self.calls.push(call);
    }

    /// Half a second waits at most, so what is heard stays close to now.
    pub fn hear(&mut self, pcm: &[i16]) {
        self.mic.push_slice(pcm);
    }
}

/// A two-pole band-pass: one resonance of the duck's throat.
#[derive(Clone, Copy, Default)]
struct Resonance {
    a: f32,
    b: f32,
}

impl Resonance {
    fn pass(&mut self, input: f32, hz: f32, width_hz: f32, rate: f32) -> f32 {
        let r = (-std::f32::consts::PI * width_hz / rate).exp();
        let out = input * (1. - r) + 2. * r * (TAU * hz / rate).cos() * self.a - r * r * self.b;
        (self.b, self.a) = (self.a, out);
        out
    }
}

/// The audio thread's side.
pub struct Synth {
    calls: Consumer<Call>,
    mic: Consumer<i16>,
    level: Arc<AtomicU32>,
    /// The call being made and how far it is, in s.
    call: Option<(Call, f32)>,
    phase: f32,
    body: [Resonance; 2],
    /// Between which two samples of the microphone the output is.
    mic_at: f32,
    mic_now: f32,
    mic_next: f32,
    sum: f32,
    summed: u32,
}

impl Synth {
    fn voice(&mut self, rate: f32) -> f32 {
        let Some((call, t)) = self.call.or_else(|| self.calls.pop().map(|call| (call, 0.))) else { return 0. };
        self.call = (t < call.seconds()).then_some((call, t + 1. / rate));
        let (hz, rough) = call.pitch(t);
        self.phase = (self.phase + hz / rate).fract();
        // Softly in and out; the beak follows this shape.
        let shape = (t / 0.015).min((call.seconds() - t) / 0.07).clamp(0., 1.);
        let sound = if rough > 0. {
            let reed = (2. * self.phase - 1.) * (1. - rough * 0.5 * (1. + (t * 58. * TAU).sin()));
            let [nose, throat] = &mut self.body;
            1.6 * nose.pass(reed, 1150., 180., rate) + 1.1 * throat.pass(reed, 2300., 300., rate) + 0.18 * reed
        } else {
            0.35 * (self.phase * TAU).sin() + 0.08 * (self.phase * 2. * TAU).sin()
        };
        (sound * shape).clamp(-0.9, 0.9)
    }

    fn microphone(&mut self, rate: f32) -> f32 {
        self.mic_at += MIC_RATE / rate;
        while self.mic_at >= 1. {
            self.mic_at -= 1.;
            (self.mic_now, self.mic_next) = (self.mic_next, f32::from(self.mic.pop().unwrap_or(0)) / 32768.);
        }
        self.mic_now + (self.mic_next - self.mic_now) * self.mic_at
    }

    pub fn fill(&mut self, rate: f32, out: &mut AudioBuffer) {
        // A device that is going away may tell no rate.
        if !(rate > 0. && rate.is_finite()) {
            return out.zero();
        }
        for frame in 0..out.frame_count() {
            let voice = self.voice(rate);
            let sound = (voice + self.microphone(rate)).clamp(-1., 1.);
            for channel in 0..out.channel_count() {
                out.channel_mut(channel)[frame] = sound;
            }
            self.sum += voice * voice;
            self.summed += 1;
            if self.summed as f32 >= rate / LEVEL_HZ {
                let loud = (self.sum / self.summed as f32).sqrt();
                self.level.store((loud * 4.).min(1.).to_bits(), Ordering::Relaxed);
                (self.sum, self.summed) = (0., 0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_alloc::measured;

    #[test]
    fn calls_sound_move_the_beak_and_end() {
        const RATE: f32 = 48_000.;
        let (mut voice, mut synth) = Voice::new();
        let mut out = AudioBuffer::default();
        out.resize(480, 2);
        for call in [Call::Quack, Call::Chirp, Call::Trill, Call::Squawk] {
            voice.say(call);
            let (mut peak, mut wide) = (0f32, 0f32);
            let allocations = measured(|| {
                for _ in 0..60 {
                    synth.fill(RATE, &mut out);
                    peak = out.data.iter().fold(peak, |peak, v| peak.max(v.abs()));
                    wide = wide.max(f32::from_bits(voice.level.load(Ordering::Relaxed)));
                }
            });
            assert_eq!(allocations, 0);
            assert!((0.1..=0.9).contains(&peak) && wide > 0.3, "{call:?}: peak {peak}, beak {wide}");
            assert_eq!(voice.level.load(Ordering::Relaxed), 0, "{call:?} ends with the beak closed");
            assert!(out.data.iter().all(|v| *v == 0.));
        }
        // The microphone is heard at its own speed and does not move the beak.
        voice.hear(&[16384; 1600]);
        synth.fill(RATE, &mut out);
        assert!((out.data[400] - 0.5).abs() < 1e-3);
        assert_eq!(voice.level.load(Ordering::Relaxed), 0);
        (0..9).for_each(|_| synth.fill(RATE, &mut out));
        synth.fill(RATE, &mut out);
        assert_eq!(out.data[479], 0., "0.1 s of it is over after 0.1 s");
    }

    #[test]
    fn a_loud_mix_is_clamped_and_no_rate_is_silence() {
        let (mut voice, mut synth) = Voice::new();
        let mut out = AudioBuffer::default();
        out.resize(4800, 1);
        voice.hear(&[i16::MIN; 1600]);
        voice.say(Call::Squawk);
        synth.fill(48_000., &mut out);
        assert!(out.data.iter().all(|v| (-1. ..=1.).contains(v)) && out.data.contains(&-1.));
        for rate in [0., -1., f32::NAN, f32::INFINITY] {
            out.data.fill(0.5);
            synth.fill(rate, &mut out);
            assert!(out.data.iter().all(|v| *v == 0.), "{rate}");
        }
    }
}
