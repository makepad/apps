//! The model's mouth and ears: text to speech into the duck's voice, and the computer's microphone to
//! text, or the robot's alone while one is linked. The engines run in this process, in the system or, for the ears, on
//! this computer's hub: neither what is heard in the room nor whose name is said leaves the machine. They have
//! threads of their own; the screen hands over and collects, and never waits.
use super::wake::names_duck;
use crate::audio::{rms, Meter, Resampler, Voice, SPEECH_RATE};
use crate::home::store;
use crate::stream::audio_duplex::{from_robot, BeakEnvelope, DcBlock, NlmsAec, RobotLevel, BLOCK};
use makepad_ai_speech::doa::{estimate_azimuth_rad, DOA_MAX_FRAME};
use makepad_ai_hub::speech::weights::{is_kokoro_voice_id, kokoro_voice, kokoro_voice_catalogue};
use makepad_ai_hub::speech::{PcmSpscRing, RtMonoDecimator, SayOptions, SpeechAudio, SpeechReach, SttConfig, SttEngine, SttEvent, SttSession, TtsConfig, TtsEngineInfo, TtsEvent, TtsSession, WakeHook, STT_SAMPLE_RATE};
use makepad_widgets::makepad_platform::audio::{AudioDeviceId, AudioInputOptions};
use makepad_widgets::makepad_platform::permission::{Permission, PermissionResult, PermissionStatus};
use makepad_widgets::*;
use std::borrow::Cow;
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What the duck says so often, and must say so soon, that its sound is made beforehand.
#[derive(Clone, Debug, PartialEq)]
pub enum QuickReply {
    Yes,
    /// Yes, to somebody it knows.
    YesTo(String),
    WhoAreYou,
    Coming,
    Following,
    KickBall,
    Dancing,
    Stop,
    Thinking,
}

impl QuickReply {
    /// All that name nobody.
    const COMMON: [Self; 8] = [Self::Yes, Self::Stop, Self::Coming, Self::WhoAreYou, Self::Following, Self::KickBall, Self::Dancing, Self::Thinking];

    pub fn text(&self) -> Cow<'static, str> {
        Cow::Borrowed(match self {
            Self::Yes => "Yes?",
            Self::YesTo(name) => return format!("Yes, {name}!").into(),
            Self::WhoAreYou => "Who are you?",
            Self::Coming => "Yes! Coming!",
            Self::Following => "Yes! Right behind you!",
            Self::KickBall => "Yes! Watch this!",
            Self::Dancing => "Yes! Let's dance!",
            Self::Stop => "Okay!",
            Self::Thinking => "Ooh, great question! Let me think really hard about that!",
        })
    }
}

/// What the duck says has people's names in it, so only this machine says it: the engine in this process, another
/// one here that has it loaded already, or the system's.
fn speaks_here(voice: &str) -> TtsConfig {
    TtsConfig { reach: SpeechReach::Machine, on_device_only: true, voice: Some(voice.into()), ..TtsConfig::default() }
}

/// The voice that the duck has until somebody chooses another, and what it says to let one be heard.
const FIRST_VOICE: &str = "bm_fable";
pub const SAMPLE: &str = "Hi! I'm Elvis!";
/// The file with the chosen voice, in the duck's folder.
const VOICE_FILE: &str = "voice.txt";
/// How the file of a Kokoro voice ends, and the pipe that speaks with them.
const PACK: &str = ".mkvoice";
const KOKORO: &str = "tts.kokoro";

fn is_kokoro(engine: &TtsEngineInfo) -> bool {
    engine.pipe.0.as_str() == KOKORO
}

/// Whether that can be the name of a voice. A system may call one as it likes, also by a key of the Windows
/// registry; but a Kokoro voice's becomes that of a file, which must not lead out of its folder.
fn is_voice_id(id: &str) -> bool {
    let is_key = id.starts_with("HKEY_");
    !id.is_empty() && id.len() <= 256 && !id.chars().any(|c| c.is_control() || c == '/' || c == '\\' && !is_key) && id.split('\\').all(|part| part != "..")
}

/// The voice that was chosen last, and those there are.
pub struct Choice {
    /// What the engine calls the voice that speaks.
    pub id: String,
    /// The one that was chosen: it speaks wherever it is there. A Kokoro voice whose name does not tell that it is
    /// one keeps its `.mkvoice`.
    wanted: String,
    /// The Kokoro voices that are known to be there.
    packs: Vec<String>,
    /// The engine, once there is one.
    pub engine: Option<String>,
    /// The ids, and what people call them, in the same order.
    pub ids: Vec<String>,
    pub names: Vec<String>,
}

impl Default for Choice {
    fn default() -> Self {
        let mut choice = Self { id: FIRST_VOICE.into(), wanted: FIRST_VOICE.into(), packs: Vec::new(), engine: None, ids: Vec::new(), names: Vec::new() };
        choice.offer(&kokoro_voice_catalogue());
        choice
    }
}

impl Choice {
    fn choose(&mut self, id: &str) {
        let name = id.strip_suffix(PACK).unwrap_or(id);
        let needs_suffix = !is_kokoro_voice_id(name) && (name.len() < id.len() || self.packs.iter().any(|pack| pack == name));
        self.wanted = if needs_suffix { format!("{name}{PACK}") } else { name.into() };
        self.id = name.into();
    }

    /// What to write down of it for the next time.
    pub fn kept(&self) -> &str {
        &self.wanted
    }

    /// These are Kokoro's voices: now a chosen one is known as one of them, whatever it is called.
    fn know_packs(&mut self, voices: &[makepad_ai_hub::speech::Voice]) {
        self.packs = voices.iter().map(|voice| voice.id.clone()).collect();
        let id = std::mem::take(&mut self.id);
        self.choose(&self.wanted.clone());
        self.id = id;
    }

    /// The voice that speaks if that engine has it or has told nothing yet, else the one of its voices that is most
    /// like the chosen one.
    fn voice_of<'a>(&'a self, engine: Option<&'a TtsEngineInfo>) -> &'a str {
        match engine {
            Some(engine) if engine.voices.iter().all(|voice| voice.id != self.id) => self.most_like(&engine.voices, is_kokoro(engine)),
            _ => &self.id,
        }
    }

    /// The chosen voice if it is one of these or there are none, else the one most like it: English before all, then
    /// from the same country, then as high or low. `are_packs`: these are Kokoro's.
    fn most_like<'a>(&'a self, voices: &'a [makepad_ai_hub::speech::Voice], are_packs: bool) -> &'a str {
        let name = self.wanted.strip_suffix(PACK).unwrap_or(&self.wanted);
        // A voice of the system that is called like a pack is another one.
        let wanted = if are_packs { name } else { &self.wanted };
        let like = is_kokoro_voice_id(&self.wanted).then(|| kokoro_voice(&self.wanted));
        let differs = |voice: &&makepad_ai_hub::speech::Voice| {
            let is_english = voice.language.get(..2).is_some_and(|language| language.eq_ignore_ascii_case("en"));
            let [land, gender] = like.as_ref().map_or([false; 2], |like| [!voice.language.eq_ignore_ascii_case(&like.language), voice.gender != like.gender]);
            (voice.id != wanted, !is_english, land, gender)
        };
        voices.iter().min_by_key(differs).map_or(name, |voice| &voice.id)
    }

    fn offer(&mut self, voices: &[makepad_ai_hub::speech::Voice]) {
        self.ids = voices.iter().map(|voice| voice.id.clone()).collect();
        self.names = voices.iter().map(|voice| format!("{} ({})", voice.name, voice.language)).collect();
        if !self.ids.contains(&self.id) {
            // This engine does not have it, and speaks as it likes.
            self.ids.insert(0, self.id.clone());
            self.names.insert(0, "Standard".into());
        }
    }

    /// `here`: the Kokoro voices that this machine has. The engine does not start with one that is missing, so
    /// another one that speaks English takes its place. Without any of them the system speaks.
    pub fn settle(&mut self, here: &[makepad_ai_hub::speech::Voice]) {
        self.know_packs(here);
        if here.iter().all(|voice| !voice.language.starts_with("en")) {
            return;
        }
        if is_kokoro_voice_id(&self.wanted) {
            self.id = self.most_like(here, true).into();
        }
        self.offer(here);
    }

    /// The engine has told what it is and has. A voice that it does not have would be silent, and one that needs
    /// a network would tell others what is said.
    fn meet(&mut self, mut engine: TtsEngineInfo) {
        engine.voices.retain(|voice| voice.offline);
        if is_kokoro(&engine) {
            self.know_packs(&engine.voices);
        }
        self.id = self.most_like(&engine.voices, is_kokoro(&engine)).into();
        self.engine = Some(match engine.pipe.0.as_str() {
            KOKORO => "Kokoro".into(),
            _ if engine.engine.starts_with("apple") => "Apple".into(),
            _ => engine.engine,
        });
        self.offer(&engine.voices);
    }

    pub fn index(&self) -> usize {
        self.ids.iter().position(|id| *id == self.id).unwrap_or(0)
    }

    /// Takes the voice that was kept in that folder, if one was.
    pub fn load(&mut self, dir: &Path) {
        let Ok(kept) = std::fs::read_to_string(dir.join(VOICE_FILE)) else { return };
        let kept = kept.trim();
        if is_voice_id(kept.strip_suffix(PACK).unwrap_or(kept)) {
            self.choose(kept);
            self.offer(&kokoro_voice_catalogue());
        }
    }

    /// Keeps it there for the next time. It waits for the disk: not for the screen's thread.
    pub fn save(dir: &Path, id: &str) -> Result<(), String> {
        store::save(dir, VOICE_FILE, id)
    }
}

/// The sounds of the [`QuickReply`]s. They are made by a session of their own, whose sound goes nowhere
/// else: it cannot be heard, and no speech waits behind it.
#[derive(Default)]
struct Primed {
    session: Option<TtsSession>,
    ready: Vec<(QuickReply, Vec<f32>)>,
    /// Those being made, by the session's numbers.
    coming: Vec<(u64, QuickReply)>,
    /// There is no engine: the replies are said like anything else.
    failed: bool,
    /// The engine of this session or the last one, which need not be the one that says everything else.
    engine: Option<TtsEngineInfo>,
    /// The voice of all of them: the one that speaks, or what this engine has instead.
    voice: String,
}

impl Primed {
    fn has(&self, reply: &QuickReply) -> bool {
        self.ready.iter().any(|(of, _)| of == reply) || self.coming.iter().any(|(_, of)| of == reply)
    }

    fn make(&mut self, reply: QuickReply, choice: &Choice, wake: &WakeHook) {
        if self.failed || self.has(&reply) {
            return;
        }
        self.match_voice(choice);
        let session = self.session.get_or_insert_with(|| TtsSession::start(TtsConfig { wake: Some(wake.clone()), ..speaks_here(&choice.id) }));
        self.coming.push((session.say_with(reply.text(), SayOptions::voice(&self.voice)), reply));
    }

    fn hear_engine(&mut self, event: TtsEvent) {
        let mut take = |utterance: u64| self.coming.iter().position(|(of, _)| *of == utterance).map(|at| self.coming.swap_remove(at).1);
        match event {
            TtsEvent::Audio { utterance, audio, .. } => {
                if let Some(reply) = take(utterance) {
                    let pcm = at_speech_rate(audio);
                    if !pcm.is_empty() {
                        self.ready.push((reply, without_silence(pcm)));
                    }
                }
            }
            TtsEvent::Error { utterance, .. } => _ = take(utterance),
            TtsEvent::Failed(_) => (self.failed, self.session) = (true, None),
            _ => {}
        }
    }

    /// Forgets all of them: they are in the voice from before. What is still made of them is not waited for.
    fn clear(&mut self) {
        if let Some(session) = &self.session {
            session.cancel();
        }
        self.ready.clear();
        self.coming.clear();
    }

    /// Has all of them made again if they are not in the voice that they should have by now.
    fn match_voice(&mut self, choice: &Choice) {
        let voice = choice.voice_of(self.engine.as_ref());
        if self.voice == voice {
            return;
        }
        self.voice = voice.into();
        let replies: Vec<_> = self.ready.drain(..).map(|(reply, _)| reply).chain(self.coming.drain(..).map(|(_, reply)| reply)).collect();
        // Without a session nobody waits for them: the next priming brings them back.
        let Some(session) = &self.session else { return };
        session.cancel();
        self.coming.extend(replies.into_iter().map(|reply| (session.say_with(reply.text(), SayOptions::voice(&self.voice)), reply)));
    }

    /// The engine is there. What it lacks the voice for is asked for again before anything else that it tells is
    /// looked at: an error of the first asking then has a number that nobody waits for. `leads`: nothing else was
    /// said yet, so the voice that speaks is one of this engine too.
    fn meet(&mut self, mut engine: TtsEngineInfo, choice: &mut Choice, leads: bool) {
        engine.voices.retain(|voice| voice.offline);
        if leads {
            choice.meet(engine.clone());
        }
        self.engine = Some(engine);
        self.match_voice(choice);
    }

    fn hear_all(&mut self, events: Vec<TtsEvent>, choice: &mut Choice, leads: bool) {
        for event in events {
            match event {
                TtsEvent::Ready(engine) => self.meet(engine, choice, leads),
                event => self.hear_engine(event),
            }
        }
    }

    fn tick(&mut self, choice: &mut Choice, leads: bool) {
        let events = self.session.as_ref().map(TtsSession::poll).unwrap_or_default();
        self.hear_all(events, choice, leads);
        if self.coming.is_empty() || self.failed {
            // Its thread ends; the next name begins another.
            self.session = None;
            self.coming.clear();
        }
    }
}

/// What the robot says with its own loudspeaker, as it would sound here: no sound of it is played on this
/// computer, but the beak moves with it and the ears must know of it.
#[derive(Default)]
struct Afar {
    /// The same of what the link has not taken yet: nothing of it sounds.
    waits: Vec<(f32, u16)>,
    /// How loud each [`Self::BLOCK`] samples of it are, RMS. The first sounds until `until`.
    blocks: VecDeque<(f32, u16)>,
    queued_samples: usize,
    waiting_samples: usize,
    until: Option<Instant>,
    beak: BeakEnvelope,
    open: f32,
    /// From when to when the robot says something, each until it is over or was called off. What its microphones
    /// heard is looked at later, so the ones before count too.
    spoke: VecDeque<(Instant, Instant)>,
}

impl Afar {
    const BLOCK: usize = SPEECH_RATE as usize / 50;
    const TAKES: Duration = Duration::from_millis(20);

    fn line_up(&mut self, pcm: &[f32]) {
        self.waiting_samples += pcm.len();
        self.waits.extend(pcm.chunks(Self::BLOCK).map(|block| (rms(block.iter().copied().map(sound_sample)), block.len() as u16)));
    }

    /// The link took all that was lined up: it sounds from now on, after what sounds already.
    fn begin(&mut self, now: Instant) -> Instant {
        // What was over while the screen stood still takes no time from this.
        self.tick(now);
        let starts = self.spoke.back().map_or(now, |&(_, until)| until.max(now));
        if self.blocks.is_empty() && !self.waits.is_empty() {
            while self.spoke.front().is_some_and(|(_, until)| now.saturating_duration_since(*until) > ROBOT_FORGETS) {
                self.spoke.pop_front();
            }
            self.spoke.push_back((now, now));
        }
        self.queued_samples += std::mem::take(&mut self.waiting_samples);
        self.blocks.extend(self.waits.drain(..));
        self.tick(now);
        starts
    }

    fn clear(&mut self, now: Instant) {
        self.waits.clear();
        self.blocks.clear();
        (self.until, self.open, self.queued_samples, self.waiting_samples) = (None, 0., 0, 0);
        if let Some((_, until)) = self.spoke.back_mut() {
            *until = (*until).min(now);
        }
    }

    fn tick(&mut self, now: Instant) {
        let Some(&(first, samples)) = self.blocks.front() else { return };
        let duration = |samples: usize| Duration::from_secs_f64(samples as f64 / f64::from(SPEECH_RATE));
        if self.until.is_none() {
            let time = duration(usize::from(samples));
            self.until = Some(now + time);
            self.open = self.beak.step(first, time.as_secs_f32());
        }
        // Known beforehand: the screen may stand still until long after.
        if let (Some(until), Some((_, over))) = (self.until, self.spoke.back_mut()) {
            *over = until + duration(self.queued_samples - usize::from(samples));
        }
        while let Some(until) = self.until.filter(|until| *until <= now) {
            self.queued_samples -= usize::from(self.blocks.pop_front().unwrap().1);
            let Some(&(next, samples)) = self.blocks.front() else {
                (self.until, self.open) = (None, 0.);
                return;
            };
            let time = duration(usize::from(samples));
            self.until = Some(until + time);
            self.open = self.beak.step(next, time.as_secs_f32());
        }
    }

    /// The robot itself says that it still speaks: it is not over yet.
    fn goes_on(&mut self, now: Instant) {
        match self.spoke.back_mut() {
            Some((_, until)) => *until = now.max(*until),
            None => self.spoke.push_back((now, now)),
        }
    }

    fn left(&self) -> Duration {
        Duration::from_secs_f64((self.queued_samples + self.waiting_samples) as f64 / f64::from(SPEECH_RATE))
    }

    fn is_empty(&self) -> bool {
        self.blocks.is_empty() && self.waits.is_empty()
    }
}

/// Sample positions in the robot speaker timeline. A rejected send has no playout time.
struct Playout {
    at: Instant,
    first: u64,
    end: u64,
}

impl Playout {
    fn until(&self) -> Instant {
        self.at + Duration::from_secs_f64((self.end - self.first) as f64 / f64::from(SPEECH_RATE))
    }
}

/// Keep the same quantized samples sent to the link. Clock them into the short NLMS history
/// as the microphones hear them, even when the decoder produces a whole sentence at once.
#[derive(Default)]
struct FarEnd {
    pcm: Vec<i16>,
    written: u64,
    sent: u64,
    playout: VecDeque<Playout>,
    next_mic: Option<Instant>,
}

impl FarEnd {
    // Matches the Omni session's playout window. If output runs further ahead, the uncovered
    // part still plays and the microphone uses its ordinary own-voice gate for that interval.
    const SAMPLES: usize = 131_072;

    fn stage(&mut self, pcm: &[i16]) {
        self.pcm.resize(Self::SAMPLES, 0);
        let end = self.written + pcm.len() as u64;
        let keep = pcm.len().min(Self::SAMPLES);
        let start = (end - keep as u64) as usize & (Self::SAMPLES - 1);
        let part = keep.min(Self::SAMPLES - start);
        let tail = &pcm[pcm.len() - keep..];
        self.pcm[start..start + part].copy_from_slice(&tail[..part]);
        self.pcm[..keep - part].copy_from_slice(&tail[part..]);
        self.written = end;
    }

    fn begin(&mut self, now: Instant) {
        if self.sent == self.written {
            return;
        }
        while self.playout.front().is_some_and(|p| now.saturating_duration_since(p.until()) > ROBOT_LATE) {
            self.playout.pop_front();
        }
        match self.playout.back_mut().filter(|p| p.until() >= now) {
            Some(p) => p.end = self.written,
            None => self.playout.push_back(Playout { at: now, first: self.sent, end: self.written }),
        }
        self.sent = self.written;
    }

    fn clear(&mut self) {
        self.pcm.clear();
        self.playout.clear();
        (self.next_mic, self.written, self.sent) = (None, 0, 0);
    }

    /// The reference during this microphone block, from the sample clock between packets.
    /// Returns whether played speech (including its acoustic tail) is covered by the tap.
    fn read(&mut self, mic_end: Instant, out: &mut [f32; Afar::BLOCK]) -> bool {
        out.fill(0.);
        let mic_end = self.next_mic.filter(|p| mic_end.saturating_duration_since(*p).max(p.saturating_duration_since(mic_end)) <= Afar::TAKES * 2).unwrap_or(mic_end);
        self.next_mic = Some(mic_end + Afar::TAKES);
        let block_at = mic_end - Afar::TAKES;
        while self.playout.front().is_some_and(|p| p.until() + ROBOT_LATE <= block_at) {
            self.playout.pop_front();
        }
        let oldest = self.written.saturating_sub(self.pcm.len() as u64);
        let samples = |dt: Duration| (dt.as_secs_f64() * f64::from(SPEECH_RATE)).round() as u64;
        let mut covered = false;
        for p in &self.playout {
            if p.at >= mic_end {
                break;
            }
            let start = p.first + samples(block_at.saturating_duration_since(p.at));
            if start < oldest || p.end <= oldest {
                return false;
            }
            covered = true;
            let skip = samples(p.at.saturating_duration_since(block_at)) as usize;
            let len = (p.end.saturating_sub(start) as usize).min(out.len().saturating_sub(skip));
            for (i, dst) in out[skip.min(Afar::BLOCK)..].iter_mut().take(len).enumerate() {
                *dst = f32::from(self.pcm[(start as usize + i) & (Self::SAMPLES - 1)]) / 32768.;
            }
        }
        covered
    }
}

/// Without the silence before the first sound, which engines like to make: a quick reply has no time for it.
fn without_silence(mut pcm: Vec<f32>) -> Vec<f32> {
    let first = pcm.iter().position(|v| v.abs() > 0.01).unwrap_or(0);
    // Five ms of it stay, so that it does not begin with a click.
    pcm.drain(..first.saturating_sub(SPEECH_RATE as usize / 200));
    pcm
}

/// A text that the engine was given, by its number, and the voice it is to have.
#[derive(Debug, PartialEq)]
struct Awaited {
    utterance: u64,
    text: String,
    voice: String,
}

/// Speaks texts in their order. The engine is looked for at the first one.
#[derive(Default)]
pub struct Mouth {
    session: Option<TtsSession>,
    /// The number of the newest text, and of the newest that was called off.
    said: u64,
    hushed: u64,
    /// The texts whose sound is not all there yet.
    awaited: Vec<Awaited>,
    /// The newest text whose sound came in parts: its whole take is then not played again.
    in_parts: u64,
    /// Sound that waits for room, and how far the first of it is handed over.
    waiting: VecDeque<Vec<f32>>,
    handed: usize,
    raw_buffer: Vec<f32>,
    /// Why there is no speech.
    pub failed: Option<String>,
    primed: Primed,
    pub choice: Choice,
    /// The robot has a loudspeaker, and it alone plays what is said: that is put down in `for_robot` until the
    /// app takes it. See [`Self::speak_through`].
    pub robot_speaks: bool,
    pub for_robot: Vec<i16>,
    /// The robot is to fall silent, before it is given what is in `for_robot`.
    pub hushes_robot: bool,
    /// The robot still says something, whatever is heard here.
    pub robot_sounds: bool,
    afar: Afar,
    far_end: FarEnd,
    /// Something was lined up to be heard since [`Self::take_began`] was last asked.
    began: bool,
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
            *self = Self { robot_speaks: self.robot_speaks, hushes_robot: self.hushes_robot, robot_sounds: self.robot_sounds, choice: std::mem::take(&mut self.choice), ..Self::default() };
        }
    }

    /// Falls silent, and speaks with that voice from now on. The quick replies must be [primed](Self::prime) again.
    pub fn choose(&mut self, id: &str, voice: Option<&mut Voice>) {
        self.restart(voice);
        self.choice.choose(id);
        self.primed.clear();
    }

    /// The robot's loudspeaker says it from now on, or this computer's. The other one falls silent at once:
    /// what it still had to say is not heard from two places, nor too late.
    pub fn speak_through(&mut self, robot: bool, voice: &mut Voice) {
        if std::mem::replace(&mut self.robot_speaks, robot) == robot {
            return;
        }
        if robot {
            self.waiting.clear();
            self.handed = 0;
            voice.hush();
        } else {
            self.for_robot.clear();
            self.afar.clear(Instant::now());
            self.far_end.clear();
        }
    }

    /// The link took what was in `for_robot`.
    pub fn robot_took(&mut self) {
        let now = Instant::now();
        let starts = self.afar.begin(now);
        self.far_end.begin(starts);
    }

    /// Lets the chosen voice be heard, over whatever was being said.
    pub fn sample(&mut self, voice: Option<&mut Voice>, wake: &WakeHook) {
        self.restart(voice);
        self.say(SAMPLE, wake);
    }

    pub fn say(&mut self, text: &str, wake: &WakeHook) {
        if text.trim().is_empty() || self.failed.is_some() {
            return;
        }
        let session = self.session.get_or_insert_with(|| TtsSession::start(TtsConfig { stream: true, wake: Some(wake.clone()), ..speaks_here(&self.choice.id) }));
        self.said = session.say_with(text, SayOptions::voice(&self.choice.id));
        self.awaited.push(Awaited { utterance: self.said, text: text.into(), voice: self.choice.id.clone() });
    }

    /// The engine still makes the sound of something, or is only being looked for. It can be called off.
    pub fn awaits_sound(&self) -> bool {
        !self.awaited.is_empty()
    }

    /// The engine is there. If it lacks the voice, all quick replies are made with the one it has.
    fn meet(&mut self, engine: TtsEngineInfo) {
        self.choice.meet(engine);
        self.primed.match_voice(&self.choice);
    }

    /// What was asked for before the engine was there may be in a voice that it lacks: it is asked for again.
    /// Nothing of it has sounded yet.
    fn ask_again(&mut self) {
        let id = &self.choice.id;
        let Some(session) = self.session.as_ref().filter(|_| self.awaited.iter().any(|awaited| awaited.voice != *id)) else { return };
        session.cancel();
        self.hushed = self.said;
        for Awaited { utterance, text, voice } in &mut self.awaited {
            voice.clone_from(id);
            *utterance = session.say_with(text.as_str(), SayOptions::voice(id));
            self.said = *utterance;
        }
    }

    /// Forgets the sound of that name.
    pub fn forget(&mut self, name: &str) {
        let is_theirs = |reply: &QuickReply| matches!(reply, QuickReply::YesTo(of) if of.eq_ignore_ascii_case(name));
        self.primed.ready.retain(|(reply, _)| !is_theirs(reply));
        self.primed.coming.retain(|(_, reply)| !is_theirs(reply));
    }

    /// Whether anything was lined up to be heard since the last time, here or by the robot.
    pub fn take_began(&mut self) -> bool {
        std::mem::take(&mut self.began)
    }

    /// Lines up a sound for the one loudspeaker that it is for.
    fn play(&mut self, pcm: Vec<f32>) {
        self.began = true;
        if self.robot_speaks {
            let first = self.for_robot.len();
            self.for_robot.extend(pcm.iter().map(|v| (v.clamp(-1., 1.) * 32767.) as i16));
            self.afar.line_up(&pcm);
            if !self.far_end.pcm.is_empty() {
                self.far_end.stage(&self.for_robot[first..]);
            }
        } else {
            self.waiting.push_back(pcm);
        }
    }

    const PLAYOUT: usize = SPEECH_RATE as usize / 5;

    /// Keep a fifth of a second ahead at the physical sink. The transport retains excess
    /// output and can deliver an interruption even when this credit is exhausted.
    pub(super) fn omni_playout_room(&self, voice: &Voice) -> usize {
        let queued = if self.robot_speaks {
            self.for_robot.len() + self.afar.queued_samples
        } else {
            let waits = self.waiting.iter().map(Vec::len).sum::<usize>() - self.handed;
            waits.saturating_add(voice.unplayed() as usize)
        };
        Self::PLAYOUT.saturating_sub(queued)
    }

    /// Streams model output in the speaker's native mono format. Local playback uses Voice's
    /// existing ring and beak meter. The robot's reference starts when its link accepts the PCM.
    pub fn push_raw_pcm_24k(&mut self, pcm: &[f32]) {
        if pcm.is_empty() {
            return;
        }
        self.began = true;
        if self.robot_speaks {
            let first = if self.far_end.pcm.is_empty() { 0 } else { self.for_robot.len() };
            self.for_robot.extend(pcm.iter().map(|&v| (sound_sample(v) * 32767.) as i16));
            self.afar.line_up(pcm);
            self.far_end.stage(&self.for_robot[first..]);
        } else {
            if self.waiting.back().is_none_or(|last| last.len() >= Self::PLAYOUT) {
                self.waiting.push_back(Vec::new());
                std::mem::swap(self.waiting.back_mut().unwrap(), &mut self.raw_buffer);
            }
            self.waiting.back_mut().unwrap().extend(pcm.iter().copied().map(sound_sample));
        }
    }

    /// The duck has something to say or says it, here or with the robot's loudspeaker.
    pub fn is_speaking(&self, voice: &Voice) -> bool {
        self.speaks_afar() || voice.is_speaking()
    }

    fn speaks_afar(&self) -> bool {
        self.robot_sounds || !self.afar.is_empty()
    }

    /// Whether what the robot heard at that moment may be what it says itself. Played here it would be speech from
    /// this computer after all.
    pub fn echoes_afar(&self, at: Instant) -> bool {
        let last = self.afar.spoke.len().wrapping_sub(1);
        // What the link has not taken yet sounds nowhere. What sounds now does so since it began.
        self.afar.spoke.iter().enumerate().any(|(i, (from, until))| *from <= at && (at < *until + ROBOT_LATE || i == last && self.robot_sounds))
    }

    /// How far what it says opens the beak now, 0 to 1.
    pub fn beak(&self, voice: &Voice) -> f32 {
        self.afar.open.max(f32::from_bits(voice.level.load(Ordering::Relaxed)))
    }

    /// How loud what it says is now, RMS.
    pub fn loudness(&self, voice: &Voice) -> f32 {
        self.afar.blocks.front().map_or(0., |&(level, _)| level).max(voice.meter.rms())
    }

    /// Has the quick replies made, also those to the people it knows. None of it is heard.
    pub fn prime(&mut self, names: impl IntoIterator<Item = String>, wake: &WakeHook) {
        QuickReply::COMMON.into_iter().chain(names.into_iter().map(QuickReply::YesTo)).for_each(|reply| self.primed.make(reply, &self.choice, wake));
    }

    /// Says it at once, over whatever was being said. If its sound is not made yet it is said like any text.
    /// Returns whether it sounds already.
    pub fn say_quick(&mut self, reply: &QuickReply, mut voice: Option<&mut Voice>, wake: &WakeHook) -> bool {
        self.hush(voice.as_deref_mut());
        let made = self.primed.ready.iter().find(|(of, _)| of == reply).map(|(_, pcm)| pcm.clone());
        let is_made = made.is_some();
        match made {
            Some(pcm) => {
                self.play(pcm);
                if let Some(voice) = voice {
                    self.hand_over(voice);
                }
            }
            None => self.say(&reply.text(), wake),
        }
        is_made
    }

    /// Falls silent now, and forgets what was still to be said.
    pub fn hush(&mut self, voice: Option<&mut Voice>) {
        if let Some(session) = &self.session {
            session.cancel();
        }
        self.hushed = self.said;
        self.waiting.clear();
        self.awaited.clear();
        self.for_robot.clear();
        self.afar.clear(Instant::now());
        self.far_end.clear();
        self.hushes_robot = self.robot_speaks;
        self.handed = 0;
        if let Some(voice) = voice {
            voice.hush();
        }
    }

    fn hear_engine(&mut self, event: TtsEvent) {
        if let TtsEvent::Audio { utterance, .. } | TtsEvent::Error { utterance, .. } = &event {
            self.awaited.retain(|awaited| awaited.utterance != *utterance);
        }
        let audio = match event {
            TtsEvent::AudioChunk { utterance, audio, .. } if utterance > self.hushed => {
                self.in_parts = utterance;
                audio
            }
            TtsEvent::Audio { utterance, audio, .. } if utterance > self.hushed && utterance != self.in_parts => audio,
            TtsEvent::Ready(engine) => {
                self.meet(engine);
                return self.ask_again();
            }
            TtsEvent::Failed(why) => {
                log!("duck: no speech: {why}");
                self.failed = Some(why);
                self.awaited.clear();
                return;
            }
            TtsEvent::Error { utterance, message } if utterance > self.hushed => return log!("duck: a text was not spoken: {message}"),
            _ => return,
        };
        let pcm = at_speech_rate(audio);
        if !pcm.is_empty() {
            self.play(pcm);
        }
    }

    /// How long what is lined up still sounds, here or with the robot's loudspeaker. What waits for a
    /// loudspeaker that is gone does not.
    pub fn left(&self, voice: &Voice) -> Duration {
        let afar = self.afar.left();
        if !voice.is_speaking() {
            return afar;
        }
        let waiting = self.waiting.iter().map(Vec::len).sum::<usize>() - self.handed;
        afar.max(Duration::from_secs_f64((waiting as u64 + voice.unplayed()) as f64 / f64::from(SPEECH_RATE)))
    }

    /// Passes on what came from the engine, as far as there is room.
    pub fn tick(&mut self, voice: &mut Voice) {
        // An empty list of events costs no allocation.
        for event in self.session.as_ref().map(TtsSession::poll).unwrap_or_default() {
            self.hear_engine(event);
        }
        self.primed.tick(&mut self.choice, self.session.is_none());
        let now = Instant::now();
        self.afar.tick(now);
        if self.robot_sounds {
            self.afar.goes_on(now);
        }
        self.hand_over(voice);
    }

    fn hand_over(&mut self, voice: &mut Voice) {
        while let Some(pcm) = self.waiting.front() {
            let took = voice.speak_pcm(&pcm[self.handed..]);
            self.handed += took;
            if self.handed < pcm.len() {
                break;
            }
            let mut done = self.waiting.pop_front().unwrap();
            if done.capacity() <= Self::PLAYOUT.next_power_of_two() && done.capacity() > self.raw_buffer.capacity() {
                done.clear();
                self.raw_buffer = done;
            }
            self.handed = 0;
        }
    }
}

/// How loud a voice begins and goes on in the computer's microphone, RMS. The robot's has a [`RobotLevel`].
const LOUD_RMS: f32 = 0.003;
const QUIET_RMS: f32 = 0.0024;
/// Blocks: of quiet that end a call or an order, and that end a longer sentence, whose speaker thinks in
/// between; how long a short one is; of sound that make an utterance, and kept from before it.
const SHORT_PAUSE: usize = 10;
const PAUSE_BLOCKS: usize = 22;
const SHORT_BLOCKS: usize = 60;
const SPEECH_BLOCKS: usize = 8;
const BEFORE_BLOCKS: usize = 15;

/// Finds utterances in what an open microphone hears.
#[derive(Default)]
struct Gate {
    before: VecDeque<f32>,
    talks: bool,
    loud: usize,
    quiet: usize,
    /// Blocks since it began.
    long: usize,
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
    /// `rms` is how loud the block is, against the loudness at which a voice begins and that at which it goes on.
    fn pass(&mut self, block: &[f32; BLOCK], rms: f32, [begins, goes_on]: [f32; 2], out: &mut Vec<f32>) -> Gated {
        if !self.talks {
            if rms < begins {
                self.before.extend(block);
                let over = self.before.len().saturating_sub(BEFORE_BLOCKS * BLOCK);
                self.before.drain(..over);
                return Gated::Quiet;
            }
            (self.talks, self.loud, self.quiet, self.long) = (true, 0, 0, 0);
            out.extend(self.before.drain(..));
        }
        out.extend_from_slice(block);
        self.long += 1;
        if rms > goes_on {
            (self.loud, self.quiet) = (self.loud + 1, 0);
            return Gated::Talk;
        }
        self.quiet += 1;
        if self.quiet < if self.long - self.quiet <= SHORT_BLOCKS { SHORT_PAUSE } else { PAUSE_BLOCKS } {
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

/// Which microphone heard it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    /// Whichever listened while the button or the key was held.
    #[default]
    Key,
    /// The computer's, always open.
    Room,
    Robot,
}

/// One utterance as it was heard, for who wants to know whose voice it is.
#[derive(Debug, Default, PartialEq)]
pub struct Clip {
    pub utterance: u64,
    /// Mono at 16 kHz, its first seconds.
    pub pcm: Vec<f32>,
    /// When its last sound was.
    pub ended: Option<Instant>,
    pub source: Source,
    /// The duck spoke meanwhile, so it may be the duck itself. All that counts of it is a stop.
    pub over_speech: bool,
}

impl Clip {
    /// It came through a microphone that is always open, and not from under a held key.
    pub fn is_open(&self) -> bool {
        self.source != Source::Key
    }
}

/// A text with the very sound that it was read from.
#[derive(Debug, PartialEq)]
pub struct Utterance {
    pub text: String,
    pub clip: Clip,
}

/// Where somebody talks, as the robot hears it: rad from where its head looks, left positive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Direction {
    pub left: f32,
    /// They have just begun.
    pub is_onset: bool,
}

/// As much of an utterance as is kept: a voice is known from less.
const CLIP: usize = STT_SAMPLE_RATE as usize * 4;

/// The robot's two microphones: how far they are apart, m, and how much is heard before a direction counts.
const ROBOT_MICS_M: f32 = 0.03;
const SURE: f32 = 0.25;
/// After this many blocks of an utterance, and every so many to its end, its direction is looked for: somebody
/// else may go on where the first one stopped.
const DIRECTION_EVERY: usize = 3;
/// The robot is heard this long after it was sent: its own voice arrives that much later than the
/// computer's.
pub const ROBOT_LATE: Duration = Duration::from_millis(400);
/// How long it hears its own quack.
pub const ROBOT_QUACKS: Duration = Duration::from_millis(800);
/// Sound of the robot's microphones is never looked at later than this after it came.
const ROBOT_FORGETS: Duration = Duration::from_secs(60);
/// A robot that sends no sound for this long hears nobody any more.
const ROBOT_GONE: Duration = Duration::from_millis(500);

/// How long it may still ring after it was told to fall silent because somebody wants to talk.
const ROBOT_RINGS: Duration = Duration::from_millis(120);
/// Blocks of the robot's sound that are kept from before the key was pressed: 200 ms.
const KEPT_BLOCKS: usize = 10;

/// The last blocks that nobody has listened to, in room that is there from the start.
struct Kept {
    blocks: [[f32; BLOCK]; KEPT_BLOCKS],
    /// Where the next one goes, and how many there are.
    next: usize,
    count: usize,
}

impl Default for Kept {
    fn default() -> Self {
        Self { blocks: [[0.; BLOCK]; KEPT_BLOCKS], next: 0, count: 0 }
    }
}

impl Kept {
    fn push(&mut self, block: &[f32; BLOCK]) {
        self.blocks[self.next] = *block;
        (self.next, self.count) = ((self.next + 1) % KEPT_BLOCKS, (self.count + 1).min(KEPT_BLOCKS));
    }

    /// All of them, the oldest first.
    fn take(&mut self) -> Vec<f32> {
        let (first, count) = (self.next + KEPT_BLOCKS - self.count, std::mem::take(&mut self.count));
        (first..first + count).flat_map(|i| self.blocks[i % KEPT_BLOCKS]).collect()
    }
}

/// The robot's microphones. They are open all the time while it is linked, and stay warm whoever listens.
#[derive(Default)]
struct RobotEar {
    gate: Gate,
    meter: Meter,
    /// What each side needs, and what both together do.
    dc: [DcBlock; 2],
    level: RobotLevel,
    kept: Kept,
    /// What does not fill a block yet, and the newest of both sides for the direction.
    mono: Vec<f32>,
    sides: [Vec<f32>; 2],
    blocks: usize,
    /// The direction of the one who talks was told.
    is_placed: bool,
    /// When it last sent any.
    fed: Option<Instant>,
}

impl RobotEar {
    /// Nothing that was heard until now goes on. How loud the room is stays known.
    fn cut(&mut self) {
        (self.gate, self.kept.count, self.blocks, self.is_placed) = (Gate::default(), 0, 0, false);
        self.mono.clear();
        self.sides.iter_mut().for_each(Vec::clear);
    }
}

/// A partial robot PCM block and its clean 16 kHz output until the next screen tick.
struct OmniMic {
    aec: NlmsAec,
    block: [f32; BLOCK],
    side: [f32; BLOCK],
    voice_active: bool,
    fill: usize,
    clean: VecDeque<f32>,
    overrun: bool,
}

impl OmniMic {
    /// Four seconds, the same capture window as the hardware microphone.
    const SAMPLES: usize = 65_536;

    fn new() -> Self {
        Self { aec: NlmsAec::default(), block: [0.; BLOCK], side: [0.; BLOCK], voice_active: false, fill: 0, clean: VecDeque::with_capacity(Self::SAMPLES), overrun: false }
    }

    fn reset(&mut self) {
        self.aec = NlmsAec::default();
        self.voice_active = false;
        self.fill = 0;
        self.clean.clear();
        self.overrun = false;
    }

    fn keep_block(&mut self) {
        if self.clean.len() + BLOCK > Self::SAMPLES {
            if !self.overrun {
                log!("duck: microphone backlog exceeded its capture window");
                self.overrun = true;
            }
            self.clean.drain(..BLOCK);
        }
        self.clean.extend(self.block.iter().copied());
    }
}

/// Words the duck will hear, so that Whisper writes them so.
const HINT: &str = "Elvis, hey Elvis, yes, my name is, I'm, come here, come over, follow me, kick the ball, dance, stop.";

/// Listens to the operator. The engine is looked for at the first use.
#[derive(Default)]
pub struct Ears {
    omni: Option<Box<OmniMic>>,
    session: Option<SttSession>,
    pub mic: Mic,
    /// A robot is linked: its microphones are the only ones, and the computer's is never opened. See
    /// [`Self::listen_through`].
    through_robot: bool,
    device: Option<AudioDeviceId>,
    permission: Option<i32>,
    /// One for each capture: a late callback of the last one cannot write into it.
    ring: Option<Arc<MicRing>>,
    live: Arc<AtomicBool>,
    meter: Meter,
    gate: Gate,
    /// Samples passed on for the utterance under way, and how many of them are from before the key was pressed.
    fed: usize,
    early: usize,
    /// Counts the times all was thrown away, and how often that was when the utterance under way
    /// began. If it has happened since, the rest of that utterance is not heard either: "do not walk"
    /// must not become "walk".
    generation: u64,
    begun: u64,
    /// The utterances whose texts are awaited.
    awaited: Vec<u64>,
    /// The sound of the utterance under way, and of those that are awaited.
    recording: Vec<f32>,
    clips: Vec<Clip>,
    /// The duck speaks now, and did so during the utterance under way.
    speaks: bool,
    over_speech: bool,
    robot: RobotEar,
    /// From when to when the robot hears the duck itself, oldest first. What it heard then may be looked at
    /// only later.
    robot_deaf: VecDeque<(Instant, Instant)>,
    direction: Option<Direction>,
    /// The small model did not work here.
    small_failed: bool,
    wake: Option<WakeHook>,
    /// What is understood so far.
    pub partial: String,
    pub trouble: Option<String>,
}

impl Ears {
    pub(super) fn capture_generation(&self) -> u64 {
        self.generation
    }

    /// Hand capture to exactly one recognizer. An in-progress turn belongs to its old session.
    pub fn set_omni_active(&mut self, active: bool) {
        if self.omni.is_some() == active {
            return;
        }
        self.drain();
        self.forget();
        self.gate = Gate::default();
        self.robot.cut();
        self.begun = self.generation;
        self.omni = active.then(|| Box::new(OmniMic::new()));
        if active {
            self.session = None;
            self.trouble = None;
        } else if self.wake.is_some() && (self.mic != Mic::Off || self.through_robot) {
            self.look_for_engine();
        }
    }

    /// Drain continuous mono audio once per tick. The computer's capture ring already contains
    /// hardware echo-cancelled 16 kHz samples. Robot blocks are cancelled as they arrive.
    pub fn tap_omni_pcm(&mut self, out: &mut Vec<f32>) {
        out.clear();
        let Some(omni) = &mut self.omni else { return };
        if self.mic == Mic::Off {
            return;
        }
        if self.through_robot {
            out.extend(omni.clean.drain(..));
            omni.overrun = false;
        } else if let Some(ring) = &self.ring {
            let count = ring.available();
            out.resize(count, 0.);
            let took = ring.pop_slice(out);
            out.truncate(took);
        }
    }

    /// Listens through the robot's microphones alone from now on, or through the computer's. What was heard by the
    /// others is forgotten. The engine is looked for right away, so that the first word does not wait for it.
    pub fn listen_through(&mut self, cx: &mut Cx, robot: bool, wake: &WakeHook) {
        if self.through_robot == robot {
            return;
        }
        let mic = self.mic;
        self.forget();
        self.close(cx);
        (self.through_robot, self.robot) = (robot, RobotEar::default());
        if robot {
            self.wake = Some(wake.clone());
            self.look_for_engine();
        }
        if mic != Mic::Off {
            self.open(cx, mic, wake);
        }
    }

    pub fn open(&mut self, cx: &mut Cx, mic: Mic, wake: &WakeHook) {
        self.hand_in();
        self.close(cx);
        self.trouble = None;
        self.wake = Some(wake.clone());
        self.look_for_engine();
        self.begin(mic);
        if !self.through_robot {
            self.open_computer(cx);
        }
    }

    /// Whoever talks is listened to from now on. The robot's microphones are open already: what they heard just
    /// before is the beginning of the first word.
    fn begin(&mut self, mic: Mic) {
        (self.mic, self.begun) = (mic, self.generation);
        if !self.through_robot {
            return;
        }
        if mic == Mic::Held {
            self.undeafen_robot(ROBOT_RINGS);
        }
        if self.omni.is_some() {
            return;
        }
        if !self.robot_feeds() {
            return self.robot.cut();
        }
        let before = self.robot.kept.take();
        if mic == Mic::Held {
            self.early = before.len();
            self.feed(before);
        } else {
            self.robot.gate.before.extend(before);
        }
    }

    fn open_computer(&mut self, cx: &mut Cx) {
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

    /// The small model hears a call or an order in a few hundredths of a second. Its own thread looks for it, and
    /// where it is not there Whisper takes its place. Either
    /// runs on this computer: what an open microphone hears is nobody else's.
    fn look_for_engine(&mut self) {
        if self.omni.is_some() || self.session.is_some() {
            return;
        }
        let common = SttConfig { timestamps: false, single_segment: true, partial_results: true, on_device_only: true, reach: SpeechReach::Machine, wake: self.wake.clone(), ..SttConfig::default() };
        self.session = Some(SttSession::start(if !self.small_failed {
            SttConfig { engine: SttEngine::Moonshine, partial_interval_ms: 160, max_tokens: 96, ..common }
        } else {
            SttConfig { engine: SttEngine::Whisper, partial_interval_ms: 140, max_tokens: 96, silence_threshold: Some(0.6), prompt: HINT.into(), ..common }
        }));
    }

    fn arm(&mut self, cx: &mut Cx) {
        if let (true, Some(device)) = (self.ring.is_some(), self.device) {
            // An open microphone would hear the duck itself.
            cx.use_audio_inputs_with_options(&[device], AudioInputOptions { echo_cancellation: self.mic == Mic::Open || self.omni.is_some() });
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
        } else if !self.through_robot {
            self.forget();
            self.close(cx);
            self.trouble = Some("The microphone may not be used: allow it in the system's settings.".into());
        }
    }

    fn close(&mut self, cx: &mut Cx) {
        if self.ring.take().is_some() {
            self.live.store(false, Ordering::Relaxed);
            cx.use_audio_inputs(&[]);
        }
        self.rest();
    }

    /// Nobody is listened to any more. The robot's microphones stay warm.
    fn rest(&mut self) {
        if let Some(omni) = &mut self.omni {
            omni.reset();
            self.generation = self.generation.wrapping_add(1);
        }
        (self.mic, self.gate, self.robot.gate, self.direction, self.over_speech) = (Mic::Off, Gate::default(), Gate::default(), None, false);
    }

    /// Ends the utterance under way as what it was heard as: what the open microphone heard of a room is no word
    /// of whoever presses the key next, nor the other way round.
    fn hand_in(&mut self) {
        self.listen();
        if self.mic != Mic::Off && self.fed > 0 {
            self.end();
        }
    }

    /// Switches the microphone off. What was said is still understood.
    pub fn release(&mut self, cx: &mut Cx) {
        self.hand_in();
        self.close(cx);
    }

    /// Throws away what was heard and not yet understood, and the rest of the utterance under way. The
    /// microphone stays as it is.
    pub fn forget(&mut self) {
        if let Some(omni) = &mut self.omni {
            omni.reset();
        }
        // The gate must know whether someone is speaking just now.
        self.listen();
        if let Some(session) = &self.session {
            session.cancel();
        }
        self.generation = self.generation.wrapping_add(1);
        (self.fed, self.early) = (0, 0);
        self.gate.before.clear();
        self.robot.gate.before.clear();
        self.robot.kept.count = 0;
        self.robot.mono.clear();
        self.recording.clear();
        self.clips.clear();
        (self.direction, self.over_speech) = (None, false);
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
        // Also a tap is ended: a cancel would take the utterances before it along.
        let utterance = self.session.as_ref().filter(|_| self.begun == self.generation).map(SttSession::end_utterance);
        self.await_final(utterance);
    }

    /// The utterance under way has that number with the engine, or none where no engine heard it. Nothing of it
    /// is left for the next one.
    fn await_final(&mut self, utterance: Option<u64>) {
        let over_speech = std::mem::take(&mut self.over_speech);
        let (fed, pcm) = (std::mem::take(&mut self.fed).saturating_sub(std::mem::take(&mut self.early)), std::mem::take(&mut self.recording));
        let Some(utterance) = utterance.filter(|_| fed >= STT_SAMPLE_RATE as usize / 4) else { return };
        self.awaited.push(utterance);
        let source = match self.mic {
            Mic::Open if self.through_robot => Source::Robot,
            Mic::Open => Source::Room,
            _ => Source::Key,
        };
        self.clips.push(Clip { utterance, pcm, ended: Some(Instant::now()), source, over_speech });
    }

    /// Passes on what the microphone heard since the last time.
    fn listen(&mut self) {
        if self.omni.is_some() {
            return;
        }
        if self.through_robot {
            if self.robot.fed.is_some() && !self.robot_feeds() {
                self.robot.fed = None;
                self.cut_robot();
            }
            return;
        }
        let Some(ring) = self.ring.clone() else { return };
        let (mut block, mut heard) = ([0.; BLOCK], Vec::new());
        while ring.available() >= BLOCK {
            ring.pop_slice(&mut block);
            let gated = if self.mic == Mic::Open {
                let talked = self.gate.talks;
                let gated = self.gate.pass(&block, rms(block.iter().copied()), [LOUD_RMS, QUIET_RMS], &mut heard);
                if !talked && gated != Gated::Quiet {
                    (self.begun, self.over_speech) = (self.generation, self.speaks);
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

    /// The robot's microphones send sound.
    pub fn robot_feeds(&self) -> bool {
        self.robot.fed.is_some_and(|at| at.elapsed() <= ROBOT_GONE)
    }

    /// Somebody is to be listened to, and the robot sends no sound: no other microphone takes its place.
    pub fn lacks_sound(&self) -> bool {
        self.through_robot && self.mic != Mic::Off && !self.robot_feeds()
    }

    fn feed(&mut self, heard: Vec<f32>) {
        if heard.is_empty() || self.begun != self.generation {
            return;
        }
        self.fed += heard.len();
        let room = CLIP.saturating_sub(self.recording.len());
        self.recording.extend_from_slice(&heard[..heard.len().min(room)]);
        if let Some(session) = &self.session {
            session.feed(heard);
        }
    }

    /// Capture against the speaker samples the link actually accepted. The filter keeps
    /// learning during gated playback so the microphones can reopen as soon as it converges.
    pub fn feed_robot_pcm_with_mouth(&mut self, pcm: &[i16], channels: u8, at: Instant, mouth: &mut Mouth) {
        let Some(omni) = &mut self.omni else { return self.feed_robot_pcm(pcm, channels, at) };
        if !self.through_robot || !(channels == 1 || channels == 2) {
            return;
        }
        if self.robot.fed.is_some_and(|last| at.saturating_duration_since(last) > ROBOT_GONE) {
            omni.reset();
            self.robot.dc = [DcBlock::default(); 2];
            (self.robot.blocks, self.robot.is_placed, self.direction) = (0, false, None);
            self.generation = self.generation.wrapping_add(1);
        }
        self.robot.fed = Some(at);
        if self.mic == Mic::Off {
            return;
        }
        let frames = pcm.chunks_exact(usize::from(channels));
        let count = frames.len();
        for (i, frame) in frames.enumerate() {
            let left = self.robot.dc[0].step(f32::from(frame[0]) / 32768.);
            omni.block[omni.fill] = if channels == 2 {
                let right = self.robot.dc[1].step(f32::from(frame[1]) / 32768.);
                omni.side[omni.fill] = (left - right) * 0.5;
                (left + right) * 0.5
            } else {
                left
            };
            omni.fill += 1;
            if omni.fill < BLOCK {
                continue;
            }
            omni.fill = 0;
            let block_end = at - Duration::from_secs_f64((count - i - 1) as f64 / f64::from(STT_SAMPLE_RATE));
            let mut reference = [0.; Afar::BLOCK];
            let tracked = mouth.far_end.read(block_end, &mut reference);
            omni.aec.push_reference_24k(&reference);
            omni.aec.process_block(&mut omni.block);
            while self.robot_deaf.front().is_some_and(|(_, until)| *until <= block_end) {
                self.robot_deaf.pop_front();
            }
            let own_voice = self.robot_deaf.front().is_some_and(|(from, _)| *from <= block_end);
            if own_voice && (!tracked || omni.aec.fallback()) {
                omni.block.fill(0.);
                omni.voice_active = false;
            } else {
                let level = rms(omni.block.iter().copied());
                omni.voice_active = level >= self.robot.level.bars()[usize::from(omni.voice_active)];
                if omni.voice_active && channels == 2 && self.robot.blocks % DIRECTION_EVERY == 0 {
                    // The internal speaker is centered. Retain the stereo difference while
                    // removing its common echo before placing a person who talks over it.
                    let left: [f32; BLOCK] = std::array::from_fn(|i| omni.block[i] + omni.side[i]);
                    let right: [f32; BLOCK] = std::array::from_fn(|i| omni.block[i] - omni.side[i]);
                    if let Some(from) = estimate_azimuth_rad(&left, &right, STT_SAMPLE_RATE, ROBOT_MICS_M).filter(|from| from.confidence >= SURE) {
                        let is_onset = !self.robot.is_placed || self.direction.is_some_and(|d| d.is_onset);
                        self.robot.is_placed = true;
                        self.direction = Some(Direction { left: -from.azimuth_rad, is_onset });
                    }
                }
                self.robot.level.step(&mut omni.block);
            }
            if omni.voice_active {
                self.robot.blocks = self.robot.blocks.wrapping_add(1);
            } else {
                (self.robot.blocks, self.robot.is_placed) = (0, false);
            }
            self.robot.meter.hear(rms(omni.block.iter().copied()), Afar::TAKES.as_secs_f32());
            omni.keep_block();
        }
    }

    /// Takes what the robot's microphones heard, interleaved at 16 kHz. While nobody is to be listened to, only the
    /// last moment of it is kept. Where two hear somebody talk while the microphone is open, they tell from where.
    /// `at` is when it came from the robot: what it heard of the duck itself is nobody else, however late it is
    /// looked at.
    pub fn feed_robot_pcm(&mut self, pcm: &[i16], channels: u8, at: Instant) {
        if !self.through_robot {
            return;
        }
        // It comes in order.
        while self.robot_deaf.front().is_some_and(|(_, until)| *until <= at) {
            self.robot_deaf.pop_front();
        }
        self.robot.fed = Some(Instant::now());
        let RobotEar { dc, mono, sides, .. } = &mut self.robot;
        match channels {
            1 => mono.extend(from_robot(pcm).map(|v| dc[0].step(v))),
            2 => {
                for pair in pcm.as_chunks::<2>().0 {
                    let [left, right] = pair.map(|v| f32::from(v) / 32768.);
                    let (left, right) = (dc[0].step(left), dc[1].step(right));
                    mono.push((left + right) * 0.5);
                    sides[0].push(left);
                    sides[1].push(right);
                }
                let over = sides[0].len().saturating_sub(DOA_MAX_FRAME);
                sides.iter_mut().for_each(|side| _ = side.drain(..over));
            }
            _ => return,
        }
        if self.robot_deaf.front().is_some_and(|(from, _)| *from <= at) {
            return self.cut_robot();
        }
        // Taken out and put back: its room is used again.
        let (mut mono, mut heard) = (std::mem::take(&mut self.robot.mono), Vec::new());
        let (blocks, rest) = mono.as_chunks_mut::<BLOCK>();
        for block in blocks {
            self.hear_robot(block, channels, &mut heard);
        }
        let rest = rest.len();
        mono.drain(..mono.len() - rest);
        self.robot.mono = mono;
        self.feed(heard);
    }

    /// Takes the next block of the robot's sound. What belongs to an utterance goes to `heard`.
    fn hear_robot(&mut self, block: &mut [f32; BLOCK], channels: u8, heard: &mut Vec<f32>) {
        let (loud, bars) = self.robot.level.step(block);
        self.robot.meter.hear(rms(block.iter().copied()), BLOCK as f32 / STT_SAMPLE_RATE as f32);
        match self.mic {
            Mic::Off => return self.robot.kept.push(block),
            Mic::Held => return heard.extend_from_slice(block),
            Mic::Open => {}
        }
        let talked = self.robot.gate.talks;
        let gated = self.robot.gate.pass(block, loud, bars, heard);
        if gated == Gated::Quiet {
            // The key may be pressed next.
            return self.robot.kept.push(block);
        }
        self.robot.kept.count = 0;
        if !talked {
            (self.robot.blocks, self.robot.is_placed) = (0, false);
            (self.begun, self.over_speech) = (self.generation, false);
        }
        self.robot.blocks = self.robot.blocks.wrapping_add(1);
        // In a pause it is the room that would be placed.
        let is_voice = gated == Gated::Talk && self.robot.gate.quiet == 0;
        if is_voice && channels == 2 && self.robot.blocks % DIRECTION_EVERY == 0 {
            let [left, right] = &self.robot.sides;
            if let Some(from) = estimate_azimuth_rad(left, right, STT_SAMPLE_RATE, ROBOT_MICS_M).filter(|from| from.confidence >= SURE) {
                let is_onset = !std::mem::replace(&mut self.robot.is_placed, true) || self.direction.is_some_and(|direction| direction.is_onset);
                // The duck counts to its left.
                self.direction = Some(Direction { left: -from.azimuth_rad, is_onset });
            }
        }
        if matches!(gated, Gated::End | Gated::Noise) {
            self.feed(std::mem::take(heard));
            if gated == Gated::Noise {
                self.fed = 0;
            }
            self.end();
        }
    }

    /// The robot makes a sound of its own for that long from now: what its microphones hear is nobody else, and
    /// comes from nowhere. Not while the key is held: the duck was told to fall silent, and whoever holds it talks.
    pub fn deafen_robot(&mut self, for_duration: Duration) {
        if self.mic == Mic::Held {
            return;
        }
        let now = Instant::now();
        let until = now + for_duration;
        // One that says nothing takes none of them away.
        while self.robot_deaf.front().is_some_and(|(_, until)| now.duration_since(*until) > ROBOT_FORGETS) {
            self.robot_deaf.pop_front();
        }
        match self.robot_deaf.back_mut().filter(|(_, until)| *until >= now) {
            Some((_, last)) => *last = until.max(*last),
            None => self.robot_deaf.push_back((now, until)),
        }
        self.direction = None;
    }

    /// The robot makes no sound of its own after that long from now, whatever was said before.
    pub fn undeafen_robot(&mut self, after: Duration) {
        if let Some((_, until)) = self.robot_deaf.back_mut() {
            *until = (*until).min(Instant::now() + after);
        }
    }

    /// What the robot heard so far to the open microphone is its own voice, or the rest of it is missing. Under a held
    /// key the sentence goes on with what comes next.
    fn cut_robot(&mut self) {
        let drop = self.mic == Mic::Open && self.fed > 0;
        self.robot.cut();
        self.direction = None;
        if drop {
            self.forget();
        }
    }

    /// The robot is gone, or another one.
    pub fn leave_robot(&mut self) {
        if let Some(omni) = &mut self.omni {
            omni.reset();
            self.generation = self.generation.wrapping_add(1);
        }
        self.cut_robot();
        self.robot = RobotEar::default();
    }

    /// Where somebody talks now, once. Ask in every frame: an old one is of a head that was turned otherwise.
    pub fn take_direction(&mut self) -> Option<Direction> {
        self.direction.take()
    }

    /// The duck's name is among the words of the utterance under way.
    pub fn partial_wake_hit(&self) -> bool {
        names_duck(&self.partial)
    }

    /// Somebody talks, and these are the words so far.
    #[cfg(test)]
    pub(super) fn hear_somebody(&mut self, words: &str) {
        self.gate.talks = true;
        self.partial = words.into();
    }

    fn hear_engine(&mut self, event: SttEvent) -> Option<Utterance> {
        match event {
            // The duck does not call itself.
            SttEvent::Partial(_) if self.over_speech => {}
            SttEvent::Partial(text) if self.fed > 0 || self.awaits() => self.partial = text,
            SttEvent::Final { utterance, transcript, .. } if self.awaited.contains(&utterance) => {
                self.awaited.retain(|awaited| *awaited != utterance);
                self.partial.clear();
                let clip = self.clips.iter().position(|clip| clip.utterance == utterance).map(|at| self.clips.remove(at)).unwrap_or_default();
                let text = transcript.text().trim().to_string();
                return (!text.is_empty()).then_some(Utterance { text, clip });
            }
            SttEvent::Error { utterance, message } if utterance.is_none_or(|utterance| self.awaited.contains(&utterance)) => {
                self.awaited.retain(|awaited| Some(*awaited) != utterance);
                self.clips.retain(|clip| Some(clip.utterance) != utterance);
                self.trouble = Some(format!("Not understood: {message}"));
            }
            SttEvent::Failed(why) => {
                self.session = None;
                self.awaited.clear();
                self.clips.clear();
                if !std::mem::replace(&mut self.small_failed, true) && (self.mic != Mic::Off || self.through_robot) {
                    log!("duck: the small speech model does not work here: {why}");
                    self.look_for_engine();
                    return None;
                }
                self.trouble = Some(format!("Nothing here can turn speech into text: {why}"));
            }
            _ => {}
        }
        None
    }

    /// Goes on listening. Returns what was understood since the last time, each text with its own sound. While
    /// the duck speaks an open microphone hears nothing else, unless `may_interrupt`: then the computer's, which
    /// takes out its own loudspeaker, still hears a stop, see [`Clip::over_speech`].
    pub fn tick(&mut self, speaking: bool, may_interrupt: bool) -> Vec<Utterance> {
        self.speaks = speaking;
        if speaking {
            self.deafen_robot(ROBOT_LATE);
        }
        self.over_speech |= self.mic == Mic::Open && speaking && self.gate.talks;
        if self.mic == Mic::Open && speaking && !may_interrupt {
            if self.fed > 0 {
                self.forget();
            }
            self.drain();
            (self.gate, self.over_speech) = (Gate::default(), false);
        } else {
            self.listen();
        }
        // Without events, or without a text among them, this costs no allocation.
        let mut understood = Vec::new();
        for event in self.session.as_ref().map(SttSession::poll).unwrap_or_default() {
            understood.extend(self.hear_engine(event));
        }
        understood
    }

    /// How loud the microphone hears it now, while it is open.
    pub fn loudness(&self) -> Option<f32> {
        (self.mic != Mic::Off).then(|| if self.through_robot { self.robot.meter.rms() } else { self.meter.rms() })
    }

    /// Whether someone is talking to it just now: known within a block of sound, long before the words.
    pub fn hears(&self) -> bool {
        self.mic == Mic::Held || self.gate.talks && !self.over_speech || self.robot.gate.talks || self.omni.as_ref().is_some_and(|omni| omni.voice_active)
    }

    /// Whether a text is on its way that may be for the duck.
    pub fn awaits(&self) -> bool {
        self.awaited.iter().any(|awaited| !self.clips.iter().any(|clip| clip.utterance == *awaited && clip.over_speech))
    }
}

#[cfg(test)]
impl Ears {
    pub(super) fn listen_to_robot_for_test(&mut self) {
        self.through_robot = true;
        self.mic = Mic::Open;
    }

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
    fn raw_audio_credits_the_sink_and_clocks_only_accepted_robot_samples() {
        let (mut mouth, (mut voice, _)) = (Mouth::default(), Voice::new());
        let credit = mouth.omni_playout_room(&voice);
        let chunk = [0.5; Afar::BLOCK + 83];
        mouth.push_raw_pcm_24k(&chunk);
        assert_eq!(mouth.omni_playout_room(&voice), credit - chunk.len());
        mouth.tick(&mut voice);
        assert_eq!(voice.unplayed(), chunk.len() as u64);
        assert_eq!(mouth.omni_playout_room(&voice), credit - chunk.len());

        mouth.speak_through(true, &mut voice);
        mouth.push_raw_pcm_24k(&chunk);
        mouth.push_raw_pcm_24k(&[-0.25; Afar::BLOCK - 83]);
        assert_eq!(mouth.for_robot.len(), Afar::BLOCK * 2);
        let now = Instant::now();
        let mut reference = [0.; Afar::BLOCK];
        assert!(!mouth.far_end.read(now, &mut reference));
        assert_eq!(reference, [0.; Afar::BLOCK]);
        mouth.for_robot.clear();
        mouth.far_end.begin(now);
        mouth.afar.begin(now);
        assert_eq!(mouth.omni_playout_room(&voice), credit - 2 * Afar::BLOCK);
        assert_eq!(mouth.afar.left(), 2 * Afar::TAKES);
        assert!(mouth.far_end.read(now + Afar::TAKES, &mut reference));
        assert_eq!(reference, [16383. / 32768.; Afar::BLOCK]);
        assert!(mouth.far_end.read(now + 2 * Afar::TAKES, &mut reference));
        assert_eq!(&reference[..83], &[16383. / 32768.; 83]);
        assert_eq!(&reference[83..], &[-8191. / 32768.; Afar::BLOCK - 83]);

        mouth.hush(Some(&mut voice));
        assert!(!mouth.far_end.read(now + 3 * Afar::TAKES, &mut reference));
        assert_eq!(mouth.omni_playout_room(&voice), credit);
    }

    #[test]
    fn omni_capture_preserves_timing_through_deafening_and_releases_the_legacy_mic() {
        let (mut ears, mut mouth) = (Ears::default(), Mouth::default());
        ears.listen_to_robot_for_test();
        ears.set_omni_active(true);
        ears.deafen_robot(ROBOT_LATE);
        let mut out = Vec::with_capacity(BLOCK);
        let tone: [i16; BLOCK] = std::array::from_fn(|i| if i % 23 < 12 { 1650 } else { -1530 });
        let at = Instant::now();
        assert_eq!(measured(|| {
            ears.feed_robot_pcm_with_mouth(&tone[..129], 1, at, &mut mouth);
            ears.feed_robot_pcm_with_mouth(&tone[129..], 1, at, &mut mouth);
            ears.tap_omni_pcm(&mut out);
        }), 0);
        assert_eq!(out, [0.; BLOCK]);
        ears.feed_robot_pcm_with_mouth(&tone, 1, at + ROBOT_LATE, &mut mouth);
        ears.tap_omni_pcm(&mut out);
        assert!(rms(out.iter().copied()) > 0.01);
        ears.tap_omni_pcm(&mut out);
        assert!(out.is_empty() && ears.fed == 0 && ears.session.is_none());
        ears.set_omni_active(false);
        ears.mic = Mic::Held;
        ears.feed_robot_pcm_with_mouth(&tone, 1, at + ROBOT_LATE, &mut mouth);
        assert_eq!(ears.fed, BLOCK);
    }

    #[test]
    fn computer_capture_uses_the_existing_hardware_aec_ring() {
        let ring = Arc::new(MicRing::new());
        let mut ears = Ears { mic: Mic::Open, ring: Some(ring.clone()), ..Ears::default() };
        let mut out = vec![1.; BLOCK];
        ring.push(0.75);
        ears.set_omni_active(true);
        for value in [0.25, 0., -0.75] {
            ring.push(value);
        }
        assert_eq!(measured(|| ears.tap_omni_pcm(&mut out)), 0);
        assert_eq!(out, [0.25, 0., -0.75]);
        ears.tap_omni_pcm(&mut out);
        assert!(out.is_empty() && ears.session.is_none());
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
            assert_eq!(ears.tick(false, false), []);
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
        let mut hear = |level: f32, blocks: usize, out: &mut Vec<f32>| (0..blocks).map(|_| gate.pass(&[level; BLOCK], level, [LOUD_RMS, QUIET_RMS], out)).last().unwrap();
        assert_eq!((hear(0.001, 100, &mut out), out.len()), (Gated::Quiet, 0));
        assert_eq!(hear(0.1, 50, &mut out), Gated::Talk);
        assert_eq!(out.len(), (BEFORE_BLOCKS + 50) * BLOCK, "with a little from before");
        // 200 ms after a call or an order, and 440 ms after a sentence, whose speaker takes a breath.
        assert_eq!(hear(0.001, SHORT_PAUSE - 1, &mut out), Gated::Talk);
        assert_eq!(hear(0.001, 1, &mut out), Gated::End);
        assert_eq!(hear(0.1, SHORT_BLOCKS + 1, &mut out), Gated::Talk);
        assert_eq!(hear(0.001, PAUSE_BLOCKS - 1, &mut out), Gated::Talk);
        assert_eq!(hear(0.1, 5, &mut out), Gated::Talk, "it was only a breath");
        assert_eq!(hear(0.001, PAUSE_BLOCKS, &mut out), Gated::End);
        assert_eq!([SHORT_PAUSE, PAUSE_BLOCKS].map(|blocks| blocks * BLOCK * 1000 / STT_SAMPLE_RATE as usize), [200, 440]);
        assert_eq!(hear(0.1, 2, &mut out), Gated::Talk);
        assert_eq!(hear(0.001, SHORT_PAUSE, &mut out), Gated::Noise);
        assert_eq!(hear(f32::NAN, 1, &mut out), Gated::Talk, "a broken block is passed on, not kept waiting");
    }

    #[test]
    fn only_the_awaited_text_is_heard() {
        let mut ears = Ears { awaited: vec![4], ..Ears::default() };
        let text = |utterance, text: &str| SttEvent::Final { utterance, transcript: makepad_ai_hub::speech::Transcript::from_text(text), secs: 0. };
        assert_eq!(ears.hear_engine(SttEvent::Partial("walk to".into())), None);
        assert_eq!(ears.partial, "walk to");
        assert_eq!(ears.hear_engine(text(3, "old")), None);
        assert_eq!(ears.hear_engine(text(4, " Walk to me. ")), Some(Utterance { text: "Walk to me.".into(), clip: Clip::default() }));
        assert!(ears.partial.is_empty() && !ears.awaits());
        assert_eq!(ears.hear_engine(text(4, "again")), None);
        ears.hear_engine(SttEvent::Partial("late".into()));
        assert!(ears.partial.is_empty());
        // A stop throws away what was on its way.
        ears.awaited = vec![5];
        ears.forget();
        assert_eq!(ears.hear_engine(text(5, "walk")), None);
        // Each text comes with its own sound, in whatever order; one that was not understood takes its own along.
        let clip = |utterance| Clip { utterance, pcm: vec![utterance as f32], source: Source::Room, ..Clip::default() };
        (ears.awaited, ears.clips) = (vec![7, 8, 9], [7, 8, 9].map(clip).into());
        ears.hear_engine(SttEvent::Error { utterance: Some(7), message: "noise".into() });
        assert_eq!(ears.hear_engine(text(9, "nine")), Some(Utterance { text: "nine".into(), clip: clip(9) }));
        assert_eq!(ears.hear_engine(text(8, "")), None);
        assert!(ears.clips.is_empty() && !ears.awaits());
        ears.small_failed = true;
        ears.hear_engine(SttEvent::Failed("no hub".into()));
        assert!(ears.trouble.is_some_and(|trouble| trouble.contains("no hub")));
    }

    fn made(reply: QuickReply) -> (QuickReply, Vec<f32>) {
        (reply, vec![0.4; 2_400])
    }

    #[test]
    fn a_quick_reply_sounds_at_once_without_an_engine_and_over_older_speech() {
        let (mut voice, _synth) = Voice::new();
        let wake: WakeHook = Arc::new(|| {});
        let mut mouth = Mouth { robot_speaks: true, ..Mouth::default() };
        mouth.primed.ready = vec![made(QuickReply::Yes), made(QuickReply::YesTo("Alice".into()))];
        mouth.waiting.push_back(vec![0.1; 90_000]);
        for reply in [QuickReply::Yes, QuickReply::YesTo("Alice".into())] {
            assert!(mouth.say_quick(&reply, Some(&mut voice), &wake));
            assert!(mouth.is_speaking(&voice) && mouth.waiting.is_empty() && mouth.session.is_none(), "no engine is asked");
            assert_eq!(mouth.for_robot.len(), 2_400, "nothing older");
        }
        // One that is not made yet is said like any text. Without an engine nothing is, and nothing waits.
        mouth.failed = Some("none".into());
        assert!(!mouth.say_quick(&QuickReply::Coming, Some(&mut voice), &wake));
        assert!(mouth.waiting.is_empty());
    }

    #[test]
    fn one_loudspeaker_alone_says_it_and_the_beak_and_the_ears_follow_either() {
        let (mut voice, _synth) = Voice::new();
        let mut mouth = Mouth::default();
        mouth.play(vec![0.4; 2_400]);
        assert_eq!((mouth.waiting.len(), mouth.for_robot.len(), mouth.afar.is_empty()), (1, 0, true));
        mouth.speak_through(true, &mut voice);
        mouth.play(vec![0.4; 2_400]);
        assert_eq!((mouth.waiting.len(), mouth.for_robot.len()), (0, 2_400));
        // As long as the link does not take it, it does not sound and is not over either.
        let now = Instant::now();
        mouth.afar.tick(now - Duration::from_secs(9));
        mouth.afar.tick(now);
        assert!(mouth.is_speaking(&voice) && mouth.beak(&voice) == 0. && mouth.left(&voice) == Duration::from_millis(100));
        mouth.afar.begin(now);
        assert_eq!(measured(|| mouth.afar.tick(now)), 0);
        mouth.hand_over(&mut voice);
        assert!(!voice.is_speaking() && mouth.is_speaking(&voice) && mouth.beak(&voice) > 0.3 && mouth.loudness(&voice) > 0.3);
        assert_eq!(mouth.left(&voice), Duration::from_millis(100));
        mouth.afar.tick(now + Duration::from_millis(50));
        assert_eq!(mouth.left(&voice), Duration::from_millis(60));
        mouth.afar.tick(now + Duration::from_millis(100));
        assert!(!mouth.is_speaking(&voice) && mouth.beak(&voice) == 0. && mouth.left(&voice).is_zero());
        // What it still has in its own buffers counts, and a hush or a robot that is gone ends all of it.
        mouth.robot_sounds = true;
        assert!(mouth.is_speaking(&voice));
        mouth.robot_sounds = false;
        mouth.play(vec![0.4; 2_400]);
        mouth.hush(Some(&mut voice));
        assert!(!mouth.is_speaking(&voice) && mouth.for_robot.is_empty());
        mouth.play(vec![0.4; 2_400]);
        mouth.tick(&mut voice);
        mouth.speak_through(false, &mut voice);
        assert!(!mouth.is_speaking(&voice) && mouth.for_robot.is_empty());
        assert!(mouth.echoes_afar(Instant::now()) && !mouth.echoes_afar(Instant::now() + ROBOT_LATE));
    }

    #[test]
    fn this_computer_falls_silent_in_the_middle_of_a_word_once_the_robot_has_a_loudspeaker() {
        let (mut voice, mut synth) = Voice::new();
        let mut out = makepad_widgets::makepad_platform::audio::AudioBuffer::default();
        out.resize(480, 1);
        let mut mouth = Mouth { said: 1, ..Mouth::default() };
        let part = |index| TtsEvent::AudioChunk { utterance: 1, index, audio: sound(3 * SPEECH_RATE as usize, SPEECH_RATE) };
        mouth.hear_engine(part(0));
        mouth.tick(&mut voice);
        (0..3).for_each(|_| synth.fill(48_000., &mut out));
        assert!(out.data.iter().any(|v| *v != 0.) && mouth.waiting.len() == 1, "some sounds, some waits for room");
        mouth.speak_through(true, &mut voice);
        mouth.tick(&mut voice);
        synth.fill(48_000., &mut out);
        assert!(out.data.iter().all(|v| *v == 0.) && mouth.waiting.is_empty() && voice.unplayed() == 0);
        // The rest of the same sentence is the robot's. Told again in every frame, it cuts nothing off.
        mouth.hear_engine(part(1));
        mouth.speak_through(true, &mut voice);
        mouth.tick(&mut voice);
        assert_eq!((mouth.for_robot.len(), mouth.waiting.len(), voice.unplayed()), (3 * SPEECH_RATE as usize, 0, 0));
    }

    #[test]
    fn what_the_robot_said_while_the_screen_stood_still_is_still_known_as_its_own() {
        let ms = Duration::from_millis;
        let mut mouth = Mouth { robot_speaks: true, ..Mouth::default() };
        let began = Instant::now();
        mouth.play(vec![0.4; SPEECH_RATE as usize]);
        mouth.afar.begin(began);
        // Three seconds without a frame, in which it said all of it.
        mouth.afar.tick(began + ms(3_000));
        assert!(mouth.afar.is_empty() && mouth.afar.open == 0.);
        for (at, is_echo) in [(0, true), (999, true), (1_399, true), (1_400, false), (2_900, false)] {
            assert_eq!(mouth.echoes_afar(began + ms(at)), is_echo, "{at} ms after it began");
        }
        // What comes after that begins then, and has all of its time.
        mouth.play(vec![0.4; 2_400]);
        mouth.afar.begin(began + ms(6_000));
        assert!(mouth.afar.open > 0. && mouth.afar.left() == ms(100));
        // Called off, it is over at that moment.
        mouth.afar.clear(began + ms(6_020));
        assert!(mouth.echoes_afar(began + ms(6_419)) && !mouth.echoes_afar(began + ms(6_420)));
    }

    #[test]
    fn a_text_can_be_called_off_before_it_sounds() {
        let wake: WakeHook = Arc::new(|| {});
        let whole = |utterance| TtsEvent::Audio { utterance, audio: sound(100, SPEECH_RATE), timings: None, secs: 0. };
        let error = |utterance| TtsEvent::Error { utterance, message: "none".into() };
        for (end, ends) in [(whole(1), true), (error(1), true), (TtsEvent::Failed("none".into()), true), (whole(9), false)] {
            let mut mouth = Mouth { session: Some(idle_session()), ..Mouth::default() };
            assert!(!mouth.awaits_sound());
            mouth.sample(None, &wake);
            assert!(mouth.awaits_sound(), "from the first moment, without any sound");
            mouth.hear_engine(end);
            assert_eq!(mouth.awaits_sound(), !ends);
            mouth.hush(None);
            assert!(!mouth.awaits_sound());
        }
    }

    #[test]
    fn a_chosen_voice_is_kept_and_everything_is_said_with_it() {
        let dir = std::env::temp_dir().join(format!("duck-voice-{}", std::process::id()));
        let mut mouth = Mouth::default();
        mouth.choice.load(&dir);
        assert_eq!((mouth.choice.id.as_str(), mouth.choice.names[mouth.choice.index()].as_str()), (FIRST_VOICE, "Fable (en-GB)"));
        mouth.primed.ready = vec![made(QuickReply::Yes)];
        mouth.primed.coming = vec![(7, QuickReply::Stop)];
        mouth.choose("af_bella", None);
        assert!(!mouth.primed.has(&QuickReply::Yes) && !mouth.primed.has(&QuickReply::Stop), "they are made anew");
        mouth.primed.hear_engine(TtsEvent::Audio { utterance: 7, audio: sound(100, SPEECH_RATE), timings: None, secs: 0. });
        assert!(mouth.primed.ready.is_empty(), "one in the voice from before comes too late");
        let config = speaks_here(&mouth.choice.id);
        assert!(config.voice.as_deref() == Some("af_bella") && config.reach < SpeechReach::Lan && config.on_device_only);
        Choice::save(&dir, &mouth.choice.id).unwrap();
        let mut kept = Choice::default();
        kept.load(&dir);
        assert_eq!(kept.id, "af_bella");
        // An engine that failed is looked for again, for the same voice.
        mouth.hear_engine(TtsEvent::Failed("none".into()));
        mouth.restart(None);
        assert_eq!(mouth.choice.id, "af_bella");
        // A system calls its voices as it likes.
        for id in ["com.apple.voice.compact.en-US.Samantha", "English_(America)", "Zoë (Premium)", r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Speech_OneCore\Voices\Tokens\MSTTS_V110_enUS_ZiraM", "af_bella"] {
            Choice::save(&dir, id).unwrap();
            kept.load(&dir);
            assert_eq!(kept.id, id);
        }
        // What is no voice's name is no file's either.
        for id in ["", "../../secret", "../secret.mkvoice", r"..\secret.mkvoice", r"HKEY_A\..\..\secret", "..", "/etc/secret", "a\0b", "a\nb", &"a".repeat(257)] {
            std::fs::write(dir.join(VOICE_FILE), id).unwrap();
            kept.load(&dir);
            assert_eq!(kept.id, "af_bella", "{id:?}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_voice_that_is_not_installed_gives_way_to_one_that_is() {
        let here = ["zf_xiaobei", "ef_dora", "af_heart", "bf_lily"].map(kokoro_voice);
        // The one most like it, and English in any case, also for a voice of another tongue.
        for (id, here, is) in [(FIRST_VOICE, &here[..], "bf_lily"), ("am_adam", &here[..], "af_heart"), ("jf_alpha", &here[..], "af_heart"), ("bf_lily", &here[..], "bf_lily"), ("com.system.voice", &here[..], "com.system.voice"), (FIRST_VOICE, &here[..0], FIRST_VOICE)] {
            let mut choice = Choice::default();
            choice.choose(id);
            choice.settle(here);
            assert_eq!((choice.id.as_str(), choice.ids[choice.index()].as_str()), (is, is));
        }
    }

    #[test]
    fn the_engine_tells_its_name_and_its_voices() {
        let mut mouth = Mouth::default();
        let info = |pipe: &str, engine: &str, ids: &[&str]| TtsEvent::Ready(engine_with(pipe, engine, ids.iter().map(|id| kokoro_voice(id)).collect()));
        mouth.hear_engine(info("tts.kokoro", "kokoro (x)", &["af_bella", FIRST_VOICE]));
        assert_eq!((mouth.choice.engine.as_deref(), mouth.choice.index(), mouth.choice.ids.len()), (Some("Kokoro"), 1, 2));
        mouth.hear_engine(info("tts.system", "apple-avspeech", &["other"]));
        assert_eq!((mouth.choice.engine.as_deref(), mouth.choice.index(), mouth.choice.names[0].as_str()), (Some("Apple"), 0, "Other (en)"));
        // One that names no voices speaks as it likes.
        mouth.hear_engine(info("tts.system", "apple-avspeech", &[]));
        assert_eq!((mouth.choice.index(), mouth.choice.names.as_slice()), (0, &["Standard".to_string()][..]));
    }

    fn engine_with(pipe: &str, engine: &str, voices: Vec<makepad_ai_hub::speech::Voice>) -> TtsEngineInfo {
        TtsEngineInfo { pipe: makepad_ai_hub::pipe::PipeId::new(pipe), engine: engine.into(), remote: None, sample_rate: 0, voices }
    }

    /// A session that loads no model, and whose events nobody takes: the tests tell their own.
    fn idle_session() -> TtsSession {
        TtsSession::start(TtsConfig { engine: makepad_ai_hub::speech::TtsEngine::System, reach: SpeechReach::Local, ..TtsConfig::default() })
    }

    #[test]
    fn a_voice_that_the_engine_lacks_is_replaced_before_anything_is_lost() {
        let wake: WakeHook = Arc::new(|| {});
        let hub = |ids: &[&str]| engine_with("tts.kokoro", "kokoro (hub)", ids.iter().map(|id| kokoro_voice(id)).collect());
        let mut mouth = Mouth { session: Some(idle_session()), ..Mouth::default() };
        mouth.primed.session = Some(idle_session());
        (mouth.primed.ready, mouth.primed.coming) = (vec![made(QuickReply::Yes)], vec![(1, QuickReply::Stop)]);
        // Asked for while the engine was still being looked for.
        mouth.say("One.", &wake);
        mouth.say("Two.", &wake);
        mouth.hear_engine(TtsEvent::Ready(hub(&["zf_xiaobei", "af_heart"])));
        assert_eq!((mouth.choice.id.as_str(), mouth.choice.names[mouth.choice.index()].as_str()), ("af_heart", "Heart (en-US)"));
        let again = |utterance, text: &str| Awaited { utterance, text: text.into(), voice: "af_heart".into() };
        assert_eq!((mouth.hushed, mouth.awaited.as_slice()), (2, &[again(3, "One."), again(4, "Two.")][..]), "both are asked for again");
        assert!(mouth.primed.ready.is_empty() && mouth.primed.coming.len() == 2);
        // What the engine says to the first asking is not heard; the second is.
        mouth.hear_engine(TtsEvent::Error { utterance: 1, message: "no such voice".into() });
        mouth.hear_engine(TtsEvent::Audio { utterance: 3, audio: sound(100, SPEECH_RATE), timings: None, secs: 0. });
        assert_eq!((mouth.waiting.len(), mouth.awaited.len()), (1, 1));
        // The chosen one is not forgotten, and nothing is asked for again where it is already right.
        mouth.hear_engine(TtsEvent::Ready(hub(&["af_heart", FIRST_VOICE])));
        assert_eq!((mouth.choice.id.as_str(), mouth.said), (FIRST_VOICE, 5));
        mouth.hear_engine(TtsEvent::Ready(hub(&[FIRST_VOICE])));
        assert_eq!(mouth.said, 5);
    }

    #[test]
    fn a_quick_reply_outlives_the_error_of_its_first_asking() {
        let error = |utterance| TtsEvent::Error { utterance, message: "no such voice".into() };
        let wake: WakeHook = Arc::new(|| {});
        let mut mouth = Mouth::default();
        mouth.primed.session = Some(idle_session());
        for reply in [QuickReply::Yes, QuickReply::Stop] {
            mouth.primed.make(reply, &mouth.choice, &wake);
        }
        let hub = engine_with("tts.kokoro", "kokoro (hub)", vec![kokoro_voice("af_heart")]);
        // All in one poll: the engine was quick to refuse the voice that it lacks.
        mouth.primed.hear_all(vec![TtsEvent::Ready(hub), error(1), error(2)], &mut mouth.choice, true);
        assert_eq!(mouth.primed.coming, [(3, QuickReply::Yes), (4, QuickReply::Stop)]);
        assert_eq!((mouth.choice.id.as_str(), mouth.primed.voice.as_str()), ("af_heart", "af_heart"));
        // An error of the second asking is one.
        mouth.primed.hear_engine(TtsEvent::Audio { utterance: 3, audio: sound(100, SPEECH_RATE), timings: None, secs: 0. });
        mouth.primed.hear_engine(error(4));
        assert!(mouth.primed.coming.is_empty() && mouth.primed.ready.len() == 1);
    }

    #[test]
    fn the_engine_of_the_quick_replies_leaves_the_voice_that_speaks_alone() {
        let hub = |ids: &[&str]| engine_with("tts.kokoro", "kokoro (hub)", ids.iter().map(|id| kokoro_voice(id)).collect());
        let system = || engine_with("tts.system", "apple-avspeech", vec![kokoro_voice("other")]);
        let wake: WakeHook = Arc::new(|| {});
        for speaks_first in [true, false] {
            let mut mouth = Mouth { session: Some(idle_session()), ..Mouth::default() };
            mouth.primed.session = Some(idle_session());
            mouth.primed.make(QuickReply::Yes, &mouth.choice, &wake);
            mouth.say("One.", &wake);
            if speaks_first {
                mouth.hear_engine(TtsEvent::Ready(hub(&[FIRST_VOICE, "af_heart"])));
            }
            mouth.primed.hear_all(vec![TtsEvent::Ready(system())], &mut mouth.choice, false);
            if !speaks_first {
                mouth.hear_engine(TtsEvent::Ready(hub(&[FIRST_VOICE, "af_heart"])));
            }
            assert_eq!((mouth.choice.id.as_str(), mouth.choice.engine.as_deref(), mouth.choice.ids.len()), (FIRST_VOICE, Some("Kokoro"), 2));
            assert_eq!((mouth.said, mouth.awaited.len()), (1, 1), "nothing is said again for it");
            // They are asked for once more, in what their own engine has, and not once more after that.
            assert_eq!((mouth.primed.voice.as_str(), mouth.primed.coming.as_slice()), ("other", &[(2, QuickReply::Yes)][..]));
            mouth.primed.make(QuickReply::Stop, &mouth.choice, &wake);
            assert_eq!(mouth.primed.coming.len(), 2);
            // Once their engine has the voice that speaks, they are in that.
            mouth.primed.hear_all(vec![TtsEvent::Ready(hub(&["af_heart", FIRST_VOICE]))], &mut mouth.choice, false);
            assert_eq!((mouth.primed.voice.as_str(), mouth.primed.coming.len()), (FIRST_VOICE, 2));
        }
    }

    #[test]
    fn a_pack_that_somebody_made_is_known_as_one_whatever_it_is_called() {
        let dir = std::env::temp_dir().join(format!("duck-pack-{}", std::process::id()));
        let load = |kept: &str| {
            Choice::save(&dir, kept).unwrap();
            let mut choice = Choice::default();
            choice.load(&dir);
            choice
        };
        let here = ["af_heart", "bf_lily", "mine"].map(kokoro_voice);
        for (kept, here, is, keeps) in [
            ("mine.mkvoice", &here[..], "mine", "mine.mkvoice"),
            // The name alone was kept: the pack that is there tells.
            ("mine", &here[..], "mine", "mine.mkvoice"),
            // Gone: an engine that is told of it would not start.
            ("mine.mkvoice", &here[..2], "af_heart", "mine.mkvoice"),
            ("bf_lily.mkvoice", &here[..], "bf_lily", "bf_lily"),
            ("com.system.voice", &here[..], "com.system.voice", "com.system.voice"),
        ] {
            let mut choice = load(kept);
            choice.settle(here);
            assert_eq!((choice.id.as_str(), choice.kept()), (is, keeps), "{kept}");
        }
        // Chosen from the list, where it has only its name.
        let mut choice = Choice::default();
        choice.settle(&here);
        choice.choose("mine");
        assert_eq!((choice.id.as_str(), choice.kept()), ("mine", "mine.mkvoice"));
        // A voice of the system that is called like it is another one; the system is told one of its own.
        choice.meet(engine_with("tts.system", "espeak-ng", vec![kokoro_voice("near"), kokoro_voice("mine")]));
        assert_eq!((choice.id.as_str(), choice.kept()), ("near", "mine.mkvoice"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn what_was_heard_before_the_robot_began_to_speak_is_somebody() {
        let ms = Duration::from_millis;
        let (mut voice, _synth) = Voice::new();
        let mut mouth = Mouth { robot_speaks: true, ..Mouth::default() };
        mouth.play(vec![0.4; 2_400]);
        mouth.tick(&mut voice);
        // The link has no room for it yet: it is something to say, and sounds nowhere.
        assert!(mouth.is_speaking(&voice) && !mouth.echoes_afar(Instant::now()));
        let began = Instant::now() + ms(1_000);
        mouth.afar.begin(began);
        let echoes = |mouth: &Mouth, at: u64| mouth.echoes_afar(began - ms(1_000) + ms(at));
        assert_eq!([0, 999, 1_000, 1_499, 1_500].map(|at| echoes(&mouth, at)), [false, false, true, true, false]);
        // Longer, if the robot says so.
        mouth.robot_sounds = true;
        assert_eq!([999, 1_000, 9_000].map(|at| echoes(&mouth, at)), [false, true, true]);
        mouth.robot_sounds = false;
        // More to say is not taken yet, and then it is: neither changes what was before, nor the pause between.
        mouth.afar.tick(began + ms(3_000));
        mouth.play(vec![0.4; 2_400]);
        assert_eq!([1_499, 1_500, 4_000].map(|at| echoes(&mouth, at)), [true, false, false]);
        mouth.afar.begin(began + ms(3_000));
        assert_eq!([999, 1_499, 1_500, 3_999, 4_000, 4_499, 4_500].map(|at| echoes(&mouth, at)), [false, true, false, false, true, true, false]);
    }

    #[test]
    fn a_voice_that_needs_a_network_is_not_offered() {
        let far = makepad_ai_hub::speech::Voice { offline: false, ..kokoro_voice("far") };
        let mut choice = Choice::default();
        choice.choose("far");
        choice.meet(engine_with("tts.system", "android-tts", vec![far, kokoro_voice("near")]));
        assert_eq!((choice.id.as_str(), choice.ids.as_slice()), ("near", &["near".to_string()][..]));
    }

    #[test]
    fn what_is_made_beforehand_is_never_heard() {
        let (mut voice, _synth) = Voice::new();
        let mut mouth = Mouth::default();
        mouth.primed.coming = QuickReply::COMMON.into_iter().zip(1..).map(|(reply, utterance)| (utterance, reply)).collect();
        let quiet_first = |rate: u32| SpeechAudio { samples: [vec![0.; rate as usize / 10], vec![0.5; rate as usize / 10]].concat(), sample_rate: rate };
        for utterance in 1..=8 {
            mouth.primed.hear_engine(TtsEvent::Audio { utterance, audio: quiet_first(SPEECH_RATE), timings: None, secs: 0. });
            mouth.tick(&mut voice);
            assert!(!voice.is_speaking() && mouth.waiting.is_empty() && mouth.for_robot.is_empty());
        }
        assert_eq!(mouth.primed.ready.len(), QuickReply::COMMON.len());
        assert!(mouth.primed.ready.iter().all(|(_, pcm)| pcm.len() == 2_400 + 120), "without the pause before it");
        assert!(mouth.primed.coming.is_empty() && mouth.primed.has(&QuickReply::Yes) && !mouth.primed.has(&QuickReply::YesTo("Bob".into())));
    }

    fn robot_ears(mic: Mic) -> Ears {
        Ears { mic, through_robot: true, ..Ears::default() }
    }

    /// Noise from the side of `lag` samples: positive reaches the left microphone first.
    fn robot_hears(ears: &mut Ears, lag: isize, blocks: usize) {
        let mut state = 1u32;
        let noise: Vec<i16> = (0..blocks * BLOCK + 64).map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((state >> 16) as i16) / 8
        }).collect();
        let at = |i: usize, late: isize| noise[(i as isize + 32 - late) as usize];
        let pcm: Vec<i16> = (0..blocks * BLOCK).flat_map(|i| [at(i, 0), at(i, lag)]).collect();
        pcm.chunks(2 * 500).for_each(|part| ears.feed_robot_pcm(part, 2, Instant::now()));
    }

    #[test]
    fn the_robot_hears_from_where_it_is_called_but_never_itself() {
        for (lag, side) in [(1, 1.), (-1, -1.)] {
            let mut ears = robot_ears(Mic::Open);
            robot_hears(&mut ears, lag, 8);
            let from = ears.take_direction().expect("a direction");
            assert!(from.is_onset && from.left * side > 0.3 && from.left.abs() < 1.6, "{from:?}");
            assert!(ears.take_direction().is_none(), "told once");
            // They talk on for long, and then somebody on the other side does, without a pause.
            for (lag, side) in [(lag, side), (-lag, -side)] {
                robot_hears(&mut ears, lag, 150);
                let from = ears.take_direction().expect("a direction");
                assert!(!from.is_onset && from.left * side > 0.3, "{from:?}");
            }
            assert!(ears.fed > 0 && ears.hears());
            // It begins to speak itself: neither what it heard nor what comes now is anybody else.
            ears.tick(true, false);
            robot_hears(&mut ears, lag, 8);
            assert_eq!((ears.fed, ears.take_direction(), ears.robot.gate.talks), (0, None, false));
        }
        let mut ears = robot_ears(Mic::Off);
        robot_hears(&mut ears, 1, 8);
        assert_eq!((ears.fed, ears.take_direction()), (0, None), "it listens only where the operator lets it");
    }

    #[test]
    fn a_sound_that_the_robot_makes_itself_comes_from_nowhere() {
        let mut ears = robot_ears(Mic::Open);
        ears.deafen_robot(ROBOT_QUACKS);
        // A shorter one does not end it sooner.
        ears.deafen_robot(Duration::ZERO);
        robot_hears(&mut ears, 1, 8);
        assert_eq!((ears.fed, ears.take_direction()), (0, None));
        ears.robot_deaf[0].1 = Instant::now();
        robot_hears(&mut ears, 1, 8);
        assert!(ears.fed > 0 && ears.take_direction().is_some());
    }

    #[test]
    fn the_robot_hears_a_reply_of_this_computer_alone_and_takes_it_for_nobody_however_late() {
        let (mut brain, _script, _, mut voice) = super::super::tests::brain();
        let wake: WakeHook = Arc::new(|| {});
        (brain.ears.mic, brain.ears.through_robot) = (Mic::Open, true);
        brain.mouth.primed.ready = vec![made(QuickReply::Yes)];
        brain.cover_own_voice(false, Some(&voice));
        assert!(brain.ears.robot_deaf.is_empty(), "nothing was said");
        // The robot has microphones and no loudspeaker.
        assert!(!brain.mouth.robot_speaks && brain.mouth.say_quick(&QuickReply::Yes, Some(&mut voice), &wake));
        brain.cover_own_voice(false, Some(&voice));
        let (from, until) = brain.ears.robot_deaf[0];
        assert!(until - from >= ROBOT_LATE && brain.mouth.for_robot.is_empty());
        // A second reply comes long after the first, before what was heard of that one was looked at.
        let later = until + Duration::from_secs(2);
        brain.ears.robot_deaf.push_back((later, later + ROBOT_LATE));
        let loud: Vec<i16> = (0..8 * BLOCK as i32).map(|i| if i % 7 < 3 { 4_000 } else { -3_000 }).collect();
        let ms = Duration::from_millis(1);
        for (at, hears) in [(from, false), (until - ms, false), (until + ms, true), (later + ms, false), (later + ROBOT_LATE, true)] {
            brain.ears.feed_robot_pcm(&loud, 1, at);
            assert_eq!(brain.ears.fed > 0, hears, "{:?} after it began", at - from);
        }
        // What came before it began to speak was somebody.
        brain.ears.leave_robot();
        brain.ears.robot_deaf = [(from, until)].into();
        brain.ears.feed_robot_pcm(&loud, 1, from - ms);
        assert!(brain.ears.fed > 0);
    }

    #[test]
    fn a_long_reply_of_this_computer_is_covered_to_its_end_though_the_screen_stands_still() {
        let (mut brain, _script, _, mut voice) = super::super::tests::brain();
        (brain.ears.mic, brain.ears.through_robot) = (Mic::Open, true);
        // Five seconds, of which two find room with the loudspeaker.
        brain.mouth.play(vec![0.4; 5 * SPEECH_RATE as usize]);
        brain.mouth.hand_over(&mut voice);
        assert_eq!(brain.mouth.waiting.len(), 1);
        brain.cover_own_voice(false, Some(&voice));
        let (from, until) = brain.ears.robot_deaf[0];
        let ms = Duration::from_millis(1);
        assert!((Duration::from_secs(5) + ROBOT_LATE..Duration::from_secs(5) + ROBOT_LATE + 100 * ms).contains(&(until - from)), "{:?}", until - from);
        // No frame for all that time: then everything that the robot heard is looked at.
        let loud: Vec<i16> = (0..8 * BLOCK as i32).map(|i| if i % 7 < 3 { 4_000 } else { -3_000 }).collect();
        for after in [0, 450, 2_500, 5_000, 5_350] {
            brain.ears.feed_robot_pcm(&loud, 1, from + after * ms);
            assert_eq!((brain.ears.fed, brain.ears.robot_deaf.len()), (0, 1), "{after} ms after it began");
        }
        // Called off, it is not waited for; what a quack covers is.
        brain.mouth.hush(Some(&mut voice));
        brain.cover_own_voice(false, Some(&voice));
        assert!(brain.ears.robot_deaf[0].1 <= Instant::now() + ROBOT_QUACKS);
        brain.ears.feed_robot_pcm(&loud, 1, Instant::now() + ROBOT_QUACKS + ms);
        assert!(brain.ears.fed > 0);
    }

    #[test]
    fn what_was_heard_before_the_microphone_changed_over_is_no_part_of_what_comes_after() {
        let text = |utterance, text: &str| SttEvent::Final { utterance, transcript: makepad_ai_hub::speech::Transcript::from_text(text), secs: 0. };
        for (before, after, was, is) in [(Mic::Open, Mic::Held, Source::Room, Source::Key), (Mic::Held, Mic::Open, Source::Key, Source::Room)] {
            let ring = Arc::new(MicRing::new());
            let mut ears = Ears { mic: before, ring: Some(ring.clone()), ..Ears::default() };
            let hear = |ears: &mut Ears, level: f32| {
                (0..20 * BLOCK).for_each(|_| _ = ring.push(level));
                ears.listen();
            };
            hear(&mut ears, 0.1);
            assert_eq!(ears.fed, 20 * BLOCK);
            // Without an engine it is thrown away.
            (0..3 * BLOCK).for_each(|_| _ = ring.push(0.1));
            ears.hand_in();
            assert_eq!((ears.fed, ears.recording.len(), ring.available(), ears.awaits()), (0, 0, 0, false));
            // With one it is a text of its own, and of its own source.
            hear(&mut ears, 0.1);
            ears.await_final(Some(1));
            (ears.mic, ears.gate) = (after, Gate::default());
            hear(&mut ears, 0.2);
            assert!(ears.recording.len() == 20 * BLOCK && ears.recording.iter().all(|v| *v == 0.2));
            ears.await_final(Some(2));
            let heard = [text(1, "walk to the door"), text(2, "hello")].map(|event| ears.hear_engine(event).unwrap());
            assert_eq!(heard.each_ref().map(|heard| (heard.text.as_str(), heard.clip.source)), [("walk to the door", was), ("hello", is)]);
            assert!(heard[1].clip.pcm.iter().all(|v| *v == 0.2));
        }
    }

    /// An engine that hears nothing, in the place of one that would be looked for.
    fn deaf_engine() -> Option<SttSession> {
        Some(SttSession::start(SttConfig { engine: SttEngine::Moonshine, hubs: vec!["none".into()], reach: SpeechReach::Local, ..SttConfig::default() }))
    }

    #[test]
    fn while_a_robot_is_linked_the_computers_microphone_stays_closed() {
        let (mut cx, wake) = (Cx::new(Box::new(|_, _| {})), Arc::new(|| {}) as WakeHook);
        let mut ears = Ears { session: deaf_engine(), ..Ears::default() };
        ears.set_device(&mut cx, Some(AudioDeviceId(LiveId(1))));
        ears.listen_through(&mut cx, true, &wake);
        let is_closed = |ears: &Ears| ears.ring.is_none() && ears.permission.is_none() && !ears.live.load(Ordering::Relaxed);
        for mic in [Mic::Held, Mic::Open, Mic::Held] {
            // Not before its first sound either.
            ears.robot.fed = None;
            ears.open(&mut cx, mic, &wake);
            ears.listen();
            assert!(is_closed(&ears) && ears.lacks_sound() && ears.fed == 0, "{mic:?}");
            robot_hears(&mut ears, 0, 8);
            assert!(is_closed(&ears) && !ears.lacks_sound() && ears.fed >= 7 * BLOCK, "{mic:?}");
            // It hears itself, or its sound stays away for long: nothing else takes its place. Under a held key the
            // sentence goes on; of one to an open microphone the beginning is gone, so the rest is not heard either.
            let fed = ears.fed;
            for is_lost in [false, true] {
                if is_lost {
                    ears.robot.fed = Instant::now().checked_sub(ROBOT_GONE * 2);
                } else {
                    ears.robot_deaf = [(Instant::now(), Instant::now() + ROBOT_LATE)].into();
                    robot_hears(&mut ears, 0, 2);
                    ears.robot_deaf.clear();
                }
                ears.listen();
                assert_eq!((is_closed(&ears), ears.fed), (true, if mic == Mic::Held { fed } else { 0 }), "{mic:?}");
            }
        }
        ears.release(&mut cx);
        assert!(is_closed(&ears) && ears.mic == Mic::Off);
    }

    #[test]
    fn what_the_robot_heard_just_before_the_key_was_pressed_is_the_beginning_of_the_word() {
        // One listened all the time, the other from some moment on, in the middle of a block.
        let (mut always, mut ears) = (robot_ears(Mic::Held), robot_ears(Mic::Off));
        let pcm: Vec<i16> = (0..60 * BLOCK as i32).map(|i| ((i * 7_919) % 1_200 - 600 + 300) as i16).collect();
        let (before, after) = pcm.split_at(30 * BLOCK + 100);
        let hear = |ears: &mut Ears, pcm: &[i16]| pcm.chunks(271).for_each(|part| ears.feed_robot_pcm(part, 1, Instant::now()));
        hear(&mut always, &pcm);
        hear(&mut ears, &before[..20 * BLOCK]);
        // While nobody listens it costs nothing, and nothing of it is passed on.
        assert_eq!(measured(|| hear(&mut ears, &before[20 * BLOCK..])), 0);
        assert!(ears.fed == 0 && ears.recording.is_empty());
        ears.begin(Mic::Held);
        assert_eq!((ears.fed, KEPT_BLOCKS * BLOCK * 1000 / STT_SAMPLE_RATE as usize), (KEPT_BLOCKS * BLOCK, 200), "at once");
        hear(&mut ears, after);
        assert!(ears.recording.len() == 40 * BLOCK && always.recording.ends_with(&ears.recording), "no sample is lost, and none comes twice");
        // Let go and pressed again: its microphones are still warm, and only what came since is from before.
        ears.hand_in();
        ears.rest();
        assert!(ears.robot_feeds() && ears.fed == 0 && ears.recording.is_empty());
        hear(&mut ears, &pcm[..3 * BLOCK]);
        ears.begin(Mic::Held);
        assert_eq!(ears.fed, 3 * BLOCK);
        // A tap of the key is none the longer for it.
        ears.session = deaf_engine();
        ears.hand_in();
        assert!(!ears.awaits() && ears.fed == 0 && ears.early == 0);
        // The open microphone has it too, and a key pressed then, and the open one again after that.
        ears.rest();
        for (mic, from_before) in [(Mic::Open, 0), (Mic::Held, 4), (Mic::Open, 0)] {
            ears.feed_robot_pcm(&[300; 4 * BLOCK], 1, Instant::now());
            ears.hand_in();
            ears.rest();
            ears.begin(mic);
            assert_eq!(ears.fed, from_before * BLOCK, "{mic:?}");
        }
        // What is thrown away does not come back as a beginning.
        ears.rest();
        hear(&mut ears, &pcm);
        ears.forget();
        ears.begin(Mic::Held);
        assert_eq!(ears.fed, 0);
    }

    #[test]
    fn a_pressed_key_listens_at_once_though_the_robot_just_spoke() {
        let (mut ears, now, ms) = (robot_ears(Mic::Off), Instant::now(), Duration::from_millis(1));
        let loud: Vec<i16> = (0..8 * BLOCK as i32).map(|i| if i % 7 < 3 { 4_000 } else { -3_000 }).collect();
        ears.deafen_robot(Duration::from_secs(5));
        ears.feed_robot_pcm(&loud, 1, now + ms);
        ears.begin(Mic::Held);
        assert_eq!(ears.fed, 0, "its own voice is no beginning");
        // It still says so for a moment, and the last of it rings.
        ears.tick(true, false);
        ears.deafen_robot(ROBOT_LATE);
        ears.feed_robot_pcm(&loud, 1, now + ms);
        assert_eq!(ears.fed, 0);
        ears.feed_robot_pcm(&loud, 1, Instant::now() + ROBOT_RINGS);
        assert_eq!(ears.fed, 8 * BLOCK);
        // Let go, it is not taken for somebody again.
        ears.rest();
        ears.tick(true, false);
        assert!(ears.robot_deaf.back().is_some_and(|(_, until)| *until > Instant::now() + ROBOT_RINGS));
    }

    #[test]
    fn a_quiet_voice_near_the_robot_is_an_utterance_and_its_fans_are_none() {
        let mut ears = robot_ears(Mic::Open);
        let mut state = 1u32;
        let mut hear = |ears: &mut Ears, most: i32, blocks: usize| {
            let pcm: Vec<i16> = (0..blocks * BLOCK).map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                ((state >> 16) as i32 % (2 * most + 1) - most + 300) as i16
            }).collect();
            ears.feed_robot_pcm(&pcm, 1, Instant::now());
        };
        hear(&mut ears, 168, 250);
        assert!(ears.fed == 0 && !ears.hears());
        hear(&mut ears, 600, 20);
        assert!(ears.hears() && ears.fed >= 20 * BLOCK);
        let said = &ears.recording[ears.recording.len() - 10 * BLOCK..];
        assert!(rms(said.iter().copied()) > 0.08 && said.iter().all(|v| v.abs() <= 1.));
        hear(&mut ears, 168, SHORT_PAUSE);
        assert!(!ears.hears() && ears.fed == 0, "it is over");
    }

    #[test]
    fn while_it_speaks_only_a_stop_can_still_be_heard() {
        let ring = Arc::new(MicRing::new());
        let mut ears = Ears { mic: Mic::Open, ring: Some(ring.clone()), ..Ears::default() };
        let talk = |ears: &mut Ears, may_interrupt| {
            (0..8 * BLOCK).for_each(|_| _ = ring.push(0.1));
            ears.tick(true, may_interrupt);
        };
        talk(&mut ears, true);
        assert!(ears.fed == 8 * BLOCK && ears.over_speech && !ears.hears(), "it does not look up at its own voice");
        talk(&mut ears, false);
        assert_eq!((ears.fed, ears.over_speech), (0, false));
    }

    #[test]
    fn it_looks_at_whoever_talks_without_being_called_and_on_a_desk_too() {
        use super::super::tests::{brain, now};
        use crate::types::{DuckSource, Motion, UiCmd};
        for (lag, side) in [(1, 1.), (-1, -1.)] {
            let (mut brain, script, mut duck, mut voice) = brain();
            (duck.source, duck.session) = (DuckSource::LiveLink, 1);
            brain.follow(&duck, None);
            brain.companion.idle = crate::companion::host::Idle::HeadOnly;
            (brain.ears.mic, brain.ears.through_robot) = (Mic::Open, true);
            let mut yaw = 0f32;
            for frame in 0..90 {
                robot_hears(&mut brain.ears, lag, 2);
                brain.tick(&now(f64::from(frame) / 60., &duck), &mut voice);
                for act in brain.acts.drain(..) {
                    match act {
                        super::super::tools::Act::Send(UiCmd::Scoped(_, Motion::Head(head))) => yaw = head[2],
                        super::super::tools::Act::Send(UiCmd::Drive(stick)) => assert_eq!(stick.speeds, [0.; 3]),
                        _ => {}
                    }
                }
            }
            assert!(yaw * side > 0.1, "{yaw} for a voice at {side}");
            assert!(script.told().is_empty() && !brain.is_busy() && !brain.talk.is_awake(), "nobody called it");
        }
    }

    #[test]
    fn its_name_is_heard_before_the_sentence_ends() {
        let mut ears = Ears { fed: 1, ..Ears::default() };
        for (partial, hits) in [("hey", false), ("Hey Elvis", true), ("hey alvis come", true), ("the twelves", false)] {
            ears.hear_engine(SttEvent::Partial(partial.into()));
            assert_eq!(ears.partial_wake_hit(), hits, "{partial}");
        }
    }
}
