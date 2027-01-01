//! The duck's voice: quacks and chirps made on the audio thread, the speech it is given, and the
//! robot's microphone when it is listened to. The callback owns its state; it takes no lock and allocates nothing.
use crate::stream::audio_duplex::{BeakEnvelope, Echo, VoiceTap};
use makepad_lock_free::{ring, Consumer, Producer};
use makepad_widgets::makepad_platform::audio::AudioBuffer;
use std::f32::consts::TAU;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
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
pub const MIC_RATE: f32 = 16_000.;
/// Loudness is measured 50 times a second, as often as the beak moves.
const LEVEL_HZ: f32 = 50.;
/// Speech waits for the audio thread at this rate, samples a second.
pub const SPEECH_RATE: u32 = 24_000;
/// Speech handed over ahead of its playing, s: longer than any pause between two frames.
const SPEECH_AHEAD_S: usize = 2;
/// How fast the robot's microphone gives way to the voice, s.
const MIC_FADE_S: f32 = 0.005;

/// How loud a sound is, RMS from 0 to 1, for a meter: up at once, down by and by. One thread hears,
/// any other reads.
#[derive(Clone, Default)]
pub struct Meter(Arc<AtomicU32>);

impl Meter {
    /// The time in which it falls to a third, s, and what is as good as silence.
    const FALL_S: f32 = 0.15;
    const SILENCE: f32 = 1e-4;

    /// Takes the loudness of the last `seconds`.
    pub fn hear(&self, rms: f32, seconds: f32) {
        // First, as a number that is none loses against it.
        let now = (self.rms() * (-seconds / Self::FALL_S).exp()).max(rms).min(1.);
        self.0.store(if now > Self::SILENCE { now.to_bits() } else { 0 }, Ordering::Relaxed);
    }

    pub fn rms(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }

    pub fn clear(&self) {
        self.0.store(0, Ordering::Relaxed);
    }
}

pub fn rms(samples: impl Iterator<Item = f32>) -> f32 {
    let (sum, count) = samples.fold((0., 0), |(sum, count), v| (sum + v * v, count + 1));
    (sum / count.max(1) as f32).sqrt()
}

/// The screen's side.
pub struct Voice {
    calls: Producer<Call>,
    mic: Producer<i16>,
    speech: Producer<f32>,
    /// Speech samples handed over so far.
    spoken: u64,
    /// When the last of them was, on the tap's clock.
    spoken_ms: u64,
    marks: Arc<SpeechMarks>,
    /// How far the voice opens the beak now, f32 bits from 0 to 1.
    pub level: Arc<AtomicU32>,
    /// The calls and the speech, without the microphone.
    pub meter: Meter,
    /// What else the audio thread knows of the voice.
    pub tap: VoiceTap,
    /// The speech sounds from the robot: here it only moves the beak and the meter.
    elsewhere: Arc<AtomicBool>,
}

/// How far the speech is, both counted in samples since the start.
#[derive(Default)]
struct SpeechMarks {
    /// Everything before this is thrown away unheard. Written by the screen.
    hushed: AtomicU64,
    /// Played or thrown away. Written by the audio thread.
    played: AtomicU64,
}

impl Voice {
    pub fn new() -> (Self, Synth) {
        let ((calls, called), (mic, heard)) = (ring(8), ring(MIC_RATE as usize / 2));
        let (speech, said) = ring(SPEECH_RATE as usize * SPEECH_AHEAD_S);
        let (level, marks, meter) = (Arc::new(AtomicU32::new(0)), Arc::new(SpeechMarks::default()), Meter::default());
        let (tap, elsewhere) = (VoiceTap::default(), Arc::new(AtomicBool::new(false)));
        let speaking = Speech { ring: said, marks: marks.clone(), popped: 0, resampler: Resampler::default() };
        let synth = Synth { elsewhere: elsewhere.clone(), calls: called, mic: heard, speech: speaking, level: level.clone(), meter: meter.clone(), tap: tap.clone(), beak: BeakEnvelope::default(), echo: Echo::default(), mic_gain: 1., call: None, phase: 0., body: [Resonance::default(); 2], mic_at: 0., mic_now: 0., mic_next: 0., sum: 0., summed: 0 };
        (Self { calls, mic, speech, spoken: 0, spoken_ms: 0, marks, level, meter, tap, elsewhere }, synth)
    }

    /// Eight calls wait at most: a ninth in that second is not missed.
    pub fn say(&mut self, call: Call) {
        let _ = self.calls.push(call);
    }

    /// Half a second waits at most, so what is heard stays close to now.
    pub fn hear(&mut self, pcm: &[i16]) {
        self.mic.push_slice(pcm);
    }

    /// Whether the robot's own loudspeaker plays the speech, so that this computer's must not.
    pub fn speak_elsewhere(&self, is_elsewhere: bool) {
        self.elsewhere.store(is_elsewhere, Ordering::Relaxed);
    }

    /// Speaks mono samples at [`SPEECH_RATE`]. Returns how many there was room for; the rest is to be
    /// given again later.
    pub fn speak_pcm(&mut self, pcm: &[f32]) -> usize {
        let took = self.speech.push_slice(pcm);
        self.spoken += took as u64;
        if took > 0 {
            self.spoken_ms = self.tap.now_ms();
        }
        took
    }

    /// Falls silent: what was handed over and not yet played never sounds.
    pub fn hush(&mut self) {
        self.marks.hushed.store(self.spoken, Ordering::Release);
    }

    /// Speech samples that were handed over and are still to sound.
    pub fn unplayed(&self) -> u64 {
        self.spoken.saturating_sub(self.marks.hushed.load(Ordering::Relaxed).max(self.marks.played.load(Ordering::Acquire)))
    }

    /// It has something to say, says it, or the room still rings with it: what a microphone hears now
    /// may be the duck itself. What waits for a loudspeaker that is gone is not heard, and does not count.
    pub fn is_speaking(&self) -> bool {
        self.is_speaking_at(self.tap.now_ms())
    }

    fn is_speaking_at(&self, now_ms: u64) -> bool {
        let plays = self.tap.plays_at(now_ms) || now_ms.saturating_sub(self.spoken_ms) < VoiceTap::HOLDS_MS;
        self.tap.rings_at(now_ms) || plays && self.unplayed() > 0
    }
}

/// Reads samples at one rate as if they had been taken at another: a cubic curve through the four
/// around each moment.
#[derive(Clone, Copy, Default)]
pub struct Resampler {
    around: [f32; 4],
    /// Between the middle two, 0 to 1.
    at: f32,
}

impl Resampler {
    /// The next output sample. `step` is how many inputs one output covers.
    pub fn next(&mut self, step: f32, mut input: impl FnMut() -> f32) -> f32 {
        self.at += step;
        while self.at >= 1. {
            self.at -= 1.;
            self.around = [self.around[1], self.around[2], self.around[3], input()];
        }
        let ([a, b, c, d], t) = (self.around, self.at);
        (((0.5 * (d - a) + 1.5 * (b - c)) * t + a - 2.5 * b + 2. * c - 0.5 * d) * t + 0.5 * (c - a)) * t + b
    }
}

/// The audio thread's end of the speech.
struct Speech {
    ring: Consumer<f32>,
    marks: Arc<SpeechMarks>,
    popped: u64,
    resampler: Resampler,
}

impl Speech {
    /// Throws away what was hushed since the last buffer.
    fn heed_hush(&mut self) {
        let hushed = self.marks.hushed.load(Ordering::Acquire);
        if self.popped < hushed {
            while self.popped < hushed && self.ring.pop().is_some() {
                self.popped += 1;
            }
            self.resampler = Resampler::default();
        }
    }

    fn next(&mut self, rate: f32) -> f32 {
        let (ring, popped) = (&mut self.ring, &mut self.popped);
        self.resampler.next(SPEECH_RATE as f32 / rate, || match ring.pop() {
            Some(sample) => {
                *popped += 1;
                sample
            }
            None => 0.,
        })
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
    elsewhere: Arc<AtomicBool>,
    calls: Consumer<Call>,
    mic: Consumer<i16>,
    speech: Speech,
    level: Arc<AtomicU32>,
    meter: Meter,
    tap: VoiceTap,
    beak: BeakEnvelope,
    echo: Echo,
    /// How much of the robot's microphone is let through now.
    mic_gain: f32,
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
            self.echo = Echo::Quiet;
            self.tap.end();
            return out.zero();
        }
        self.speech.heed_hush();
        // In a few ms, so that it does not click.
        let fade = 1. - (-1. / (MIC_FADE_S * rate)).exp();
        let is_elsewhere = self.elsewhere.load(Ordering::Relaxed);
        for frame in 0..out.frame_count() {
            let (call, speech) = (self.voice(rate), self.speech.next(rate));
            let voice = call + speech;
            self.mic_gain += (self.echo.gain() - self.mic_gain) * fade;
            let here = if is_elsewhere { call } else { voice };
            let sound = (here + self.microphone(rate) * self.mic_gain).clamp(-1., 1.);
            for channel in 0..out.channel_count() {
                out.channel_mut(channel)[frame] = sound;
            }
            self.sum += voice * voice;
            self.summed += 1;
            if self.summed as f32 >= rate / LEVEL_HZ {
                let loud = (self.sum / self.summed as f32).sqrt();
                self.level.store(self.beak.step(loud, 1. / LEVEL_HZ).to_bits(), Ordering::Relaxed);
                self.echo = self.echo.step(loud, 1. / LEVEL_HZ);
                self.tap.tell(self.echo, &self.beak);
                self.meter.hear(loud, 1. / LEVEL_HZ);
                (self.sum, self.summed) = (0., 0);
            }
        }
        self.speech.marks.played.store(self.speech.popped, Ordering::Release);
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
        // Once the last call has faded from the room, the microphone is heard at its own speed and does not
        // move the beak.
        (0..20).for_each(|_| synth.fill(RATE, &mut out));
        voice.hear(&[16384; 1600]);
        synth.fill(RATE, &mut out);
        assert!((out.data[400] - 0.5).abs() < 1e-3);
        assert_eq!(voice.level.load(Ordering::Relaxed), 0);
        (0..9).for_each(|_| synth.fill(RATE, &mut out));
        synth.fill(RATE, &mut out);
        assert_eq!(out.data[479], 0., "0.1 s of it is over after 0.1 s");
    }

    #[test]
    fn speech_sounds_at_any_rate_moves_the_beak_and_is_hushed_at_once() {
        for rate in [16_000., 44_100., 48_000.] {
            let (mut voice, mut synth) = Voice::new();
            let mut out = AudioBuffer::default();
            out.resize(rate as usize / 100, 2);
            // Half a second of 300 Hz, then as much silence.
            let pcm: Vec<f32> = (0..SPEECH_RATE).map(|i| if i < SPEECH_RATE / 2 { 0.4 * (i as f32 * 300. * TAU / SPEECH_RATE as f32).sin() } else { 0. }).collect();
            let (mut crossings, mut last, mut peak, mut open, mut closed) = (0, 0f32, 0f32, 1f32, 1f32);
            let allocations = measured(|| {
                assert_eq!(voice.speak_pcm(&pcm), pcm.len());
                assert!(voice.is_speaking());
                for buffer in 0..101 {
                    synth.fill(rate, &mut out);
                    for sample in &out.data[..out.data.len() / 2] {
                        crossings += (last <= 0. && *sample > 0.) as u32;
                        (last, peak) = (*sample, peak.max(sample.abs()));
                    }
                    let level = f32::from_bits(voice.level.load(Ordering::Relaxed));
                    match buffer {
                        4..48 => open = open.min(level),
                        55.. => closed = level,
                        _ => {}
                    }
                }
            });
            assert_eq!(allocations, 0);
            assert!((149..=151).contains(&crossings), "{rate}: {crossings}");
            assert!((0.39..0.41).contains(&peak) && open > 0.9 && closed == 0., "{rate}: peak {peak}, beak {open} then {closed}");
            assert!(!voice.is_speaking());

            // The ring takes what it has room for, and a hush spares what is said after it.
            let long = vec![0.5; SPEECH_RATE as usize * (SPEECH_AHEAD_S + 1)];
            assert_eq!(voice.speak_pcm(&long), SPEECH_RATE as usize * SPEECH_AHEAD_S);
            synth.fill(rate, &mut out);
            voice.hush();
            assert!(voice.is_speaking(), "{rate}: the room still rings with it");
            let allocations = measured(|| synth.fill(rate, &mut out));
            assert_eq!(allocations, 0);
            assert!(out.data.iter().all(|v| *v == 0.));
            (0..40).for_each(|_| synth.fill(rate, &mut out));
            assert!(!voice.is_speaking());
            assert_eq!(voice.speak_pcm(&[0.25; 2400]), 2400);
            (0..3).for_each(|_| synth.fill(rate, &mut out));
            assert!((out.data[10] - 0.25).abs() < 1e-3 && voice.is_speaking());
        }
    }

    #[test]
    fn a_meter_rises_at_once_falls_slowly_and_shows_the_voice_alone() {
        let meter = Meter::default();
        meter.hear(0.5, 0.02);
        assert_eq!(meter.rms(), 0.5);
        meter.hear(f32::NAN, 0.15);
        assert!((meter.rms() - 0.5 / std::f32::consts::E).abs() < 1e-4, "{}", meter.rms());
        (0..100).for_each(|_| meter.hear(0., 0.02));
        assert_eq!(meter.rms(), 0.);
        assert_eq!((rms([].into_iter()), rms([0.5, -0.5].into_iter())), (0., 0.5));

        let (mut voice, mut synth) = Voice::new();
        let mut out = AudioBuffer::default();
        out.resize(4800, 2);
        voice.hear(&[16384; 1600]);
        synth.fill(48_000., &mut out);
        assert_eq!(voice.meter.rms(), 0.);
        voice.speak_pcm(&[0.25; 4800]);
        synth.fill(48_000., &mut out);
        assert!((voice.meter.rms() - 0.25).abs() < 0.01, "{}", voice.meter.rms());
    }

    #[test]
    fn the_robots_microphone_gives_way_to_the_voice_and_comes_back() {
        let (mut voice, mut synth) = Voice::new();
        let mut out = AudioBuffer::default();
        out.resize(480, 1);
        // Quiet speech for 0.3 s, over a microphone that always hears the same.
        voice.speak_pcm(&[0.1; 7200]);
        let mut heard = [0f32; 80];
        for level in &mut heard {
            voice.hear(&[16384; 160]);
            synth.fill(48_000., &mut out);
            *level = out.data[479];
        }
        assert!((heard[0] - 0.6).abs() < 0.01, "{}", heard[0]);
        assert!(heard[5..28].iter().all(|v| (v - 0.1 - 0.5 * Echo::DUCKED).abs() < 0.01), "{heard:?}");
        assert!(heard[32..50].iter().all(|v| (v - 0.5 * Echo::DUCKED).abs() < 0.01), "it waits for the room: {heard:?}");
        assert!(heard[64..].iter().all(|v| (v - 0.5).abs() < 0.01), "{heard:?}");
        assert!(!voice.is_speaking());
        // The device goes in the middle of a call: nothing rings for ever.
        voice.say(Call::Quack);
        (0..5).for_each(|_| synth.fill(48_000., &mut out));
        assert!(voice.is_speaking());
        synth.fill(0., &mut out);
        assert!(!voice.is_speaking());
        // Or it goes without a word, with speech still to play. When it is back, so is the speech.
        voice.speak_pcm(&[0.1; 24_000]);
        synth.fill(48_000., &mut out);
        (0..2).for_each(|_| synth.fill(48_000., &mut out));
        let gone = voice.tap.now_ms();
        assert!(voice.is_speaking_at(gone) && !voice.is_speaking_at(gone + VoiceTap::HOLDS_MS));
        (0..2).for_each(|_| synth.fill(48_000., &mut out));
        assert!(voice.is_speaking());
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
