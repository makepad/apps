//! The model's mouth and ears: text to speech into the duck's voice, and the computer's microphone to
//! text. Both engines run on a hub or in the system, on threads of their own; the screen hands over
//! and collects, and never waits.
use crate::audio::{rms, Meter, Resampler, Voice, SPEECH_RATE};
use makepad_ai_hub::speech::{PcmSpscRing, RtMonoDecimator, SpeechAudio, SttConfig, SttEngine, SttEvent, SttSession, TtsConfig, TtsEvent, TtsSession, WakeHook, STT_SAMPLE_RATE};
use makepad_widgets::makepad_platform::audio::{AudioDeviceId, AudioInputOptions};
use makepad_widgets::makepad_platform::permission::{Permission, PermissionResult, PermissionStatus};
use makepad_widgets::*;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Speaks texts in their order. The engine is looked for at the first one.
#[derive(Default)]
pub struct Mouth {
    session: Option<TtsSession>,
    /// The number of the newest text, and of the newest that was called off.
    said: u64,
    hushed: u64,
    /// The newest text whose sound came in parts: its whole take is then not played again.
    in_parts: u64,
    /// Sound that waits for room, and how far the first of it is handed over.
    waiting: VecDeque<Vec<f32>>,
    handed: usize,
    /// Why there is no speech.
    pub failed: Option<String>,
}

/// The sample rates an engine may speak at.
const RATES: std::ops::RangeInclusive<u32> = 8_000..=192_000;
/// The longest sound played in one piece, in samples at the duck's speech rate: two minutes, far more
/// than an answer.
const LONGEST: usize = SPEECH_RATE as usize * 120;

/// Mono samples at the duck's speech rate. The engine may run on another computer, so what it sends is
/// not trusted: broken samples are silent, and sound at an impossible rate is not played.
fn at_speech_rate(audio: SpeechAudio) -> Vec<f32> {
    let SpeechAudio { mut samples, sample_rate } = audio;
    if !RATES.contains(&sample_rate) {
        log!("duck: speech at {sample_rate} samples a second is not played");
        return Vec::new();
    }
    let count = samples.len() as u64 * u64::from(SPEECH_RATE) / u64::from(sample_rate);
    if count > LONGEST as u64 {
        log!("duck: {} s of speech in one piece, cut short", count / u64::from(SPEECH_RATE));
    }
    let count = count.min(LONGEST as u64) as usize;
    if sample_rate == SPEECH_RATE {
        samples.truncate(count);
        samples.iter_mut().for_each(|v| *v = sound_sample(*v));
        return samples;
    }
    let (mut resampler, mut input) = (Resampler::default(), samples.iter().copied().map(sound_sample));
    let step = sample_rate as f32 / SPEECH_RATE as f32;
    (0..count).map(|_| resampler.next(step, || input.next().unwrap_or(0.))).collect()
}

fn sound_sample(value: f32) -> f32 {
    if value.is_finite() { value.clamp(-1., 1.) } else { 0. }
}

impl Mouth {
    /// Falls silent. An engine that failed has ended for good, so another one is looked for at the next text.
    pub fn restart(&mut self, voice: Option<&mut Voice>) {
        self.hush(voice);
        if self.failed.is_some() {
            // A new session numbers its texts from the start.
            *self = Self::default();
        }
    }

    pub fn say(&mut self, text: &str, wake: &WakeHook) {
        if text.trim().is_empty() || self.failed.is_some() {
            return;
        }
        let session = self.session.get_or_insert_with(|| TtsSession::start(TtsConfig { stream: true, wake: Some(wake.clone()), ..TtsConfig::default() }));
        self.said = session.say(text);
    }

    /// Falls silent now, and forgets what was still to be said.
    pub fn hush(&mut self, voice: Option<&mut Voice>) {
        if let Some(session) = &self.session {
            session.cancel();
        }
        self.hushed = self.said;
        self.waiting.clear();
        self.handed = 0;
        if let Some(voice) = voice {
            voice.hush();
        }
    }

    fn hear_engine(&mut self, event: TtsEvent) {
        let audio = match event {
            TtsEvent::AudioChunk { utterance, audio, .. } if utterance > self.hushed => {
                self.in_parts = utterance;
                audio
            }
            TtsEvent::Audio { utterance, audio, .. } if utterance > self.hushed && utterance != self.in_parts => audio,
            TtsEvent::Failed(why) => {
                log!("duck: no speech: {why}");
                self.failed = Some(why);
                return;
            }
            TtsEvent::Error { message, .. } => return log!("duck: a text was not spoken: {message}"),
            _ => return,
        };
        let pcm = at_speech_rate(audio);
        if !pcm.is_empty() {
            self.waiting.push_back(pcm);
        }
    }

    /// Passes on what came from the engine, as far as there is room.
    pub fn tick(&mut self, voice: &mut Voice) {
        // An empty list of events costs no allocation.
        for event in self.session.as_ref().map(TtsSession::poll).unwrap_or_default() {
            self.hear_engine(event);
        }
        while let Some(pcm) = self.waiting.front() {
            self.handed += voice.speak_pcm(&pcm[self.handed..]);
            if self.handed < pcm.len() {
                break;
            }
            self.waiting.pop_front();
            self.handed = 0;
        }
    }
}

/// Samples in one block that is judged loud or quiet: 20 ms.
const BLOCK: usize = 320;
const LOUD_RMS: f32 = 0.003;
const QUIET_RMS: f32 = 0.0024;
/// Blocks: of quiet that end an utterance, of sound that make one, and kept from before it.
const PAUSE_BLOCKS: usize = 28;
const SPEECH_BLOCKS: usize = 8;
const BEFORE_BLOCKS: usize = 15;

/// Finds utterances in what an open microphone hears.
#[derive(Default)]
struct Gate {
    before: VecDeque<f32>,
    talks: bool,
    loud: usize,
    quiet: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gated {
    Quiet,
    /// The block belongs to an utterance and was passed on.
    Talk,
    End,
    /// It was too short for speech.
    Noise,
}

impl Gate {
    fn pass(&mut self, block: &[f32; BLOCK], out: &mut Vec<f32>) -> Gated {
        let rms = (block.iter().map(|v| v * v).sum::<f32>() / BLOCK as f32).sqrt();
        if !self.talks {
            if rms < LOUD_RMS {
                self.before.extend(block);
                let over = self.before.len().saturating_sub(BEFORE_BLOCKS * BLOCK);
                self.before.drain(..over);
                return Gated::Quiet;
            }
            (self.talks, self.loud, self.quiet) = (true, 0, 0);
            out.extend(self.before.drain(..));
        }
        out.extend_from_slice(block);
        if rms > QUIET_RMS {
            (self.loud, self.quiet) = (self.loud + 1, 0);
            return Gated::Talk;
        }
        self.quiet += 1;
        if self.quiet < PAUSE_BLOCKS {
            return Gated::Talk;
        }
        self.talks = false;
        if self.loud < SPEECH_BLOCKS { Gated::Noise } else { Gated::End }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mic {
    #[default]
    Off,
    /// As long as the button or the key is held.
    Held,
    /// Until it is switched off; pauses end an utterance.
    Open,
}

/// Four seconds: a screen that stands still for a moment loses nothing.
type MicRing = PcmSpscRing<65536>;

/// Listens to the operator. The engine is looked for at the first use.
#[derive(Default)]
pub struct Ears {
    session: Option<SttSession>,
    pub mic: Mic,
    device: Option<AudioDeviceId>,
    permission: Option<i32>,
    /// One for each capture: a late callback of the last one cannot write into it.
    ring: Option<Arc<MicRing>>,
    live: Arc<AtomicBool>,
    meter: Meter,
    gate: Gate,
    /// Samples passed on for the utterance under way.
    fed: usize,
    /// Counts the times all was thrown away, and how often that was when the utterance under way
    /// began. If it has happened since, the rest of that utterance is not heard either: "do not walk"
    /// must not become "walk".
    generation: u64,
    begun: u64,
    /// The utterances whose texts are awaited.
    awaited: Vec<u64>,
    /// What is understood so far.
    pub partial: String,
    pub trouble: Option<String>,
}

impl Ears {
    pub fn open(&mut self, cx: &mut Cx, mic: Mic, wake: &WakeHook) {
        self.close(cx);
        self.trouble = None;
        self.session.get_or_insert_with(|| {
            SttSession::start(SttConfig { engine: SttEngine::Whisper, timestamps: false, single_segment: true, silence_threshold: Some(0.6), wake: Some(wake.clone()), ..SttConfig::default() })
        });
        (self.mic, self.begun) = (mic, self.generation);
        let ring = Arc::new(MicRing::new());
        self.ring = Some(ring.clone());
        self.live.store(true, Ordering::Relaxed);
        self.meter.clear();
        let (live, meter, mut mono) = (self.live.clone(), self.meter.clone(), RtMonoDecimator::default());
        cx.audio_input(0, move |info, buffer| {
            if live.load(Ordering::Relaxed) {
                mono.push_buffer(info.sample_rate, &buffer.data, buffer.channel_count(), &ring);
                if info.sample_rate > 0. {
                    meter.hear(rms(buffer.data.iter().copied()), (buffer.frame_count() as f64 / info.sample_rate) as f32);
                }
            }
        });
        self.permission = Some(cx.request_permission(Permission::AudioInput));
        self.arm(cx);
    }

    fn arm(&mut self, cx: &mut Cx) {
        if let (true, Some(device)) = (self.mic != Mic::Off, self.device) {
            // An open microphone would hear the duck itself.
            cx.use_audio_inputs_with_options(&[device], AudioInputOptions { echo_cancellation: self.mic == Mic::Open });
        }
    }

    pub fn set_device(&mut self, cx: &mut Cx, device: Option<AudioDeviceId>) {
        self.device = device;
        self.arm(cx);
    }

    pub fn permission(&mut self, cx: &mut Cx, result: &PermissionResult) {
        if result.permission != Permission::AudioInput || self.permission != Some(result.request_id) {
            return;
        }
        if result.status == PermissionStatus::Granted {
            self.arm(cx);
        } else {
            self.forget();
            self.close(cx);
            self.trouble = Some("The microphone may not be used: allow it in the system's settings.".into());
        }
    }

    fn close(&mut self, cx: &mut Cx) {
        if self.mic != Mic::Off {
            self.mic = Mic::Off;
            self.live.store(false, Ordering::Relaxed);
            cx.use_audio_inputs(&[]);
        }
        (self.ring, self.gate) = (None, Gate::default());
    }

    /// Switches the microphone off. What was said is still understood.
    pub fn release(&mut self, cx: &mut Cx) {
        self.listen();
        if self.mic != Mic::Off && self.fed > 0 {
            self.end();
        }
        self.close(cx);
    }

    /// Throws away what was heard and not yet understood, and the rest of the utterance under way. The
    /// microphone stays as it is.
    pub fn forget(&mut self) {
        // The gate must know whether someone is speaking just now.
        self.listen();
        if let Some(session) = &self.session {
            session.cancel();
        }
        self.generation += 1;
        self.fed = 0;
        self.gate.before.clear();
        self.awaited.clear();
        self.partial.clear();
        self.drain();
    }

    fn drain(&mut self) {
        let mut block = [0.; BLOCK];
        while self.ring.as_ref().is_some_and(|ring| ring.pop_slice(&mut block) > 0) {}
    }

    /// The utterance is over: its text comes later, unless it was only a tap of the key.
    fn end(&mut self) {
        if self.begun != self.generation {
            return;
        }
        let Some(session) = &self.session else { return };
        // Also a tap is ended: a cancel would take the utterances before it along.
        let utterance = session.end_utterance();
        if std::mem::take(&mut self.fed) >= STT_SAMPLE_RATE as usize / 4 {
            self.awaited.push(utterance);
        }
    }

    /// Passes on what the microphone heard since the last time.
    fn listen(&mut self) {
        let Some(ring) = self.ring.clone() else { return };
        let (mut block, mut heard) = ([0.; BLOCK], Vec::new());
        while ring.available() >= BLOCK {
            ring.pop_slice(&mut block);
            let gated = if self.mic == Mic::Open {
                let talked = self.gate.talks;
                let gated = self.gate.pass(&block, &mut heard);
                if !talked && gated != Gated::Quiet {
                    self.begun = self.generation;
                }
                gated
            } else {
                heard.extend_from_slice(&block);
                Gated::Talk
            };
            if matches!(gated, Gated::End | Gated::Noise) {
                self.feed(std::mem::take(&mut heard));
                if gated == Gated::Noise {
                    self.fed = 0;
                }
                self.end();
            }
        }
        self.feed(heard);
    }

    fn feed(&mut self, heard: Vec<f32>) {
        if heard.is_empty() || self.begun != self.generation {
            return;
        }
        self.fed += heard.len();
        if let Some(session) = &self.session {
            session.feed(heard);
        }
    }

    fn hear_engine(&mut self, event: SttEvent) -> Option<String> {
        match event {
            SttEvent::Partial(text) if self.fed > 0 || self.awaits() => self.partial = text,
            SttEvent::Final { utterance, transcript, .. } if self.awaited.contains(&utterance) => {
                self.awaited.retain(|awaited| *awaited != utterance);
                self.partial.clear();
                let text = transcript.text();
                return Some(text.trim().to_string()).filter(|text| !text.is_empty());
            }
            SttEvent::Error { utterance, message } if utterance.is_none_or(|utterance| self.awaited.contains(&utterance)) => {
                self.awaited.retain(|awaited| Some(*awaited) != utterance);
                self.trouble = Some(format!("Not understood: {message}"));
            }
            SttEvent::Failed(why) => {
                self.session = None;
                self.awaited.clear();
                self.trouble = Some(format!("Nothing here can turn speech into text: {why}"));
            }
            _ => {}
        }
        None
    }

    /// Goes on listening. Returns a text once one is understood. While the duck speaks an open
    /// microphone hears nothing else.
    pub fn tick(&mut self, speaking: bool) -> Option<String> {
        if self.mic == Mic::Open && speaking {
            if self.fed > 0 {
                self.forget();
            }
            self.drain();
            self.gate = Gate::default();
        } else {
            self.listen();
        }
        let mut understood: Option<String> = None;
        for event in self.session.as_ref().map(SttSession::poll).unwrap_or_default() {
            if let Some(text) = self.hear_engine(event) {
                // Two sentences in one breath are one question, but a stop among them is still one.
                understood = Some(understood.map_or(text.clone(), |before| format!("{before}\n{text}")));
            }
        }
        understood
    }

    /// How loud the microphone hears it now, while it is open.
    pub fn loudness(&self) -> Option<f32> {
        (self.mic != Mic::Off).then(|| self.meter.rms())
    }

    /// Whether someone is talking to it just now: known within a block of sound, long before the words.
    pub fn hears(&self) -> bool {
        self.mic == Mic::Held || self.gate.talks
    }

    pub fn awaits(&self) -> bool {
        !self.awaited.is_empty()
    }
}

#[cfg(test)]
impl Ears {
    /// As if that utterance had been heard and its text were on its way.
    pub fn await_text(&mut self, utterance: u64) {
        self.awaited.push(utterance);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_alloc::measured;

    fn sound(count: usize, sample_rate: u32) -> SpeechAudio {
        SpeechAudio { samples: vec![0.5; count], sample_rate }
    }

    #[test]
    fn speech_is_played_once_in_order_and_not_after_a_hush() {
        let (mut voice, _synth) = Voice::new();
        let mut mouth = Mouth { said: 2, ..Mouth::default() };
        let part = |utterance, index| TtsEvent::AudioChunk { utterance, index, audio: sound(30_000, SPEECH_RATE) };
        let whole = |utterance, rate| TtsEvent::Audio { utterance, audio: sound(rate as usize, rate), timings: None, secs: 0. };
        // In parts, whose whole take comes last; then one that comes only whole.
        for event in [part(1, 0), part(1, 1), whole(1, SPEECH_RATE), whole(2, 48_000)] {
            mouth.hear_engine(event);
        }
        assert_eq!(mouth.waiting.iter().map(Vec::len).collect::<Vec<_>>(), [30_000, 30_000, 24_000]);
        mouth.tick(&mut voice);
        assert_eq!((mouth.waiting.len(), mouth.handed), (2, 18_000), "two seconds wait at the audio thread");
        assert_eq!(measured(|| mouth.tick(&mut voice)), 0);
        assert!(voice.is_speaking());
        mouth.hush(Some(&mut voice));
        mouth.hear_engine(part(2, 0));
        mouth.tick(&mut voice);
        assert!(mouth.waiting.is_empty() && !voice.is_speaking());
        mouth.said = 3;
        mouth.hear_engine(part(3, 0));
        assert_eq!(mouth.waiting.len(), 1);
        mouth.hear_engine(TtsEvent::Failed("none".into()));
        assert_eq!(mouth.failed.as_deref(), Some("none"));
    }

    #[test]
    fn other_rates_keep_their_length_and_level() {
        for rate in [16_000, 22_050, 48_000] {
            let pcm = at_speech_rate(sound(rate as usize, rate));
            assert!(pcm.len().abs_diff(SPEECH_RATE as usize) <= 1, "{rate}: {}", pcm.len());
            assert!(pcm[8..pcm.len() - 8].iter().all(|v| (v - 0.5).abs() < 1e-3));
        }
        assert!(at_speech_rate(sound(0, 48_000)).is_empty());
    }

    #[test]
    fn broken_speech_is_silent_and_never_grows() {
        for rate in [0, 1, 7_999, 192_001, u32::MAX] {
            assert!(at_speech_rate(sound(50_000, rate)).is_empty(), "{rate}");
        }
        assert_eq!(at_speech_rate(sound(LONGEST + 9, SPEECH_RATE)).len(), LONGEST);
        assert_eq!(at_speech_rate(sound(LONGEST / 2, 8_000)).len(), LONGEST);
        for sample_rate in [8_000, SPEECH_RATE, 192_000] {
            let samples = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX, f32::MIN, 0.5].repeat(500);
            let pcm = at_speech_rate(SpeechAudio { samples, sample_rate });
            assert!(!pcm.is_empty() && pcm.iter().all(|v| v.abs() <= 2.), "{sample_rate}");
        }
    }

    #[test]
    fn a_failed_engine_is_looked_for_again_and_its_numbers_start_anew() {
        let mut mouth = Mouth { said: 7, in_parts: 7, ..Mouth::default() };
        mouth.restart(None);
        assert_eq!((mouth.said, mouth.hushed), (7, 7), "one that works goes on");
        mouth.hear_engine(TtsEvent::Failed("none".into()));
        mouth.restart(None);
        assert!(mouth.failed.is_none() && mouth.session.is_none());
        for utterance in [1, 2] {
            mouth.hear_engine(TtsEvent::Audio { utterance, audio: sound(100, SPEECH_RATE), timings: None, secs: 0. });
        }
        assert_eq!(mouth.waiting.len(), 2);
    }

    #[test]
    fn what_was_said_to_one_duck_never_moves_another() {
        let ring = Arc::new(MicRing::new());
        let hear = |ears: &mut Ears, level: f32, blocks: usize| {
            (0..blocks * BLOCK).for_each(|_| _ = ring.push(level));
            assert_eq!(ears.tick(false), None);
        };
        for mic in [Mic::Held, Mic::Open] {
            let mut brain = crate::ai::Brain::default();
            (brain.ears.mic, brain.ears.ring) = (mic, Some(ring.clone()));
            hear(&mut brain.ears, 0.1, 20);
            assert_eq!(brain.ears.fed, 20 * BLOCK);
            // One text is on its way, and some sound was not looked at yet.
            brain.ears.awaited = vec![5];
            (0..10 * BLOCK).for_each(|_| _ = ring.push(0.1));
            brain.change_duck(None);
            assert_eq!((brain.ears.fed, ring.available(), brain.ears.awaits()), (0, 0, false));
            let late = SttEvent::Final { utterance: 5, transcript: makepad_ai_hub::speech::Transcript::from_text("walk"), secs: 0. };
            assert_eq!(brain.ears.hear_engine(late), None);
            // Nor is the rest of the sentence heard.
            hear(&mut brain.ears, 0.1, 20);
            assert_eq!(brain.ears.fed, 0);
            // A new one is: after a pause, or when the key is pressed again.
            hear(&mut brain.ears, 0., PAUSE_BLOCKS);
            if mic == Mic::Held {
                brain.ears.begun = brain.ears.generation;
            }
            hear(&mut brain.ears, 0.1, 20);
            assert!(brain.ears.fed >= 20 * BLOCK, "{mic:?}");
        }
        // Nobody was speaking: the next word counts.
        let mut ears = Ears { mic: Mic::Open, ring: Some(ring.clone()), ..Ears::default() };
        hear(&mut ears, 0., 20);
        ears.forget();
        hear(&mut ears, 0.1, 9);
        assert_eq!(ears.fed, 9 * BLOCK);
    }

    #[test]
    fn a_pause_ends_an_utterance_and_a_click_is_none() {
        let (mut gate, mut out) = (Gate::default(), vec![]);
        let mut hear = |level: f32, blocks: usize, out: &mut Vec<f32>| (0..blocks).map(|_| gate.pass(&[level; BLOCK], out)).last().unwrap();
        assert_eq!((hear(0.001, 100, &mut out), out.len()), (Gated::Quiet, 0));
        assert_eq!(hear(0.1, 50, &mut out), Gated::Talk);
        assert_eq!(out.len(), (BEFORE_BLOCKS + 50) * BLOCK, "with a little from before");
        assert_eq!(hear(0.001, PAUSE_BLOCKS - 1, &mut out), Gated::Talk);
        assert_eq!(hear(0.001, 1, &mut out), Gated::End);
        assert_eq!(hear(0.1, 2, &mut out), Gated::Talk);
        assert_eq!(hear(0.001, PAUSE_BLOCKS, &mut out), Gated::Noise);
        assert_eq!(hear(f32::NAN, 1, &mut out), Gated::Talk, "a broken block is passed on, not kept waiting");
    }

    #[test]
    fn only_the_awaited_text_is_heard() {
        let mut ears = Ears { awaited: vec![4], ..Ears::default() };
        let text = |utterance, text: &str| SttEvent::Final { utterance, transcript: makepad_ai_hub::speech::Transcript::from_text(text), secs: 0. };
        assert_eq!(ears.hear_engine(SttEvent::Partial("walk to".into())), None);
        assert_eq!(ears.partial, "walk to");
        assert_eq!(ears.hear_engine(text(3, "old")), None);
        assert_eq!(ears.hear_engine(text(4, " Walk to me. ")), Some("Walk to me.".into()));
        assert!(ears.partial.is_empty() && !ears.awaits());
        assert_eq!(ears.hear_engine(text(4, "again")), None);
        ears.hear_engine(SttEvent::Partial("late".into()));
        assert!(ears.partial.is_empty());
        // A stop throws away what was on its way.
        ears.awaited = vec![5];
        ears.forget();
        assert_eq!(ears.hear_engine(text(5, "walk")), None);
        ears.hear_engine(SttEvent::Failed("no hub".into()));
        assert!(ears.trouble.is_some_and(|trouble| trouble.contains("no hub")));
    }
}
