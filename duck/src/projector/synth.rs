//! Music and sounds written as a score: rendered whole on the pool, then played by the audio thread or
//! sent to the robot, while the screen shows what sounds.
use super::faults;
use crate::audio::{Resampler, SPEECH_RATE};
use makepad_lock_free::{ring, Consumer, Producer};
use makepad_score_live::render::{natural_length, render_loaded};
use makepad_score_live::{load_controlled, NoSamples, PrepareControl, RenderOpts};
use makepad_widgets::makepad_platform::audio::AudioBuffer;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Weak};

/// No piece is longer, s: the rest is cut off.
pub const LONGEST_S: f64 = 60.;
const RATE: f32 = 48_000.;
/// Quieter than this is no music.
const SILENCE: f32 = 1e-3;
/// How many bars the whole piece's waveform has.
pub const WAVE: usize = 160;

/// A piece of music, ready to be heard.
pub struct Track {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub rate: f32,
    /// The loudest moment of each part of it.
    pub wave: [f32; WAVE],
    /// The same for the robot's loudspeaker, see [`for_robot`]; empty if it is not to sound there.
    pub robot: Vec<i16>,
}

impl Track {
    pub fn seconds(&self) -> f64 {
        self.left.len() as f64 / f64::from(self.rate)
    }
}

/// Plays the score into memory.
pub fn render(source: &str, control: &PrepareControl) -> Result<Track, String> {
    let told = |all: Vec<makepad_score_live::Diag>| faults(all.iter().map(ToString::to_string));
    let loaded = load_controlled(source, control).map_err(|why| why.describe(told))?;
    let seconds = natural_length(&loaded.doc).min(LONGEST_S);
    let options = RenderOpts { rate: RATE, seconds: Some(seconds), ..Default::default() };
    let played = render_loaded(loaded, &options, &NoSamples, control, &mut |_, _| {}).map_err(|why| why.describe(told))?;
    if !played.errors.is_empty() {
        return Err(told(played.errors));
    }
    let mut wave = [0f32; WAVE];
    let count = played.left.len().max(1);
    for (i, (l, r)) in played.left.iter().zip(&played.right).enumerate() {
        let bar = &mut wave[i * WAVE / count];
        *bar = bar.max(l.abs()).max(r.abs());
    }
    if !wave.iter().any(|v| *v > SILENCE) {
        return Err("the score was read, but nothing sounds: a Section must name its loops, and the Score its sections in arrange".into());
    }
    Ok(Track { left: played.left, right: played.right, rate: played.rate, wave, robot: Vec::new() })
}

/// For the robot's loudspeaker: one channel of whole numbers at [`SPEECH_RATE`].
pub fn for_robot(track: &Track) -> Vec<i16> {
    let step = track.rate / SPEECH_RATE as f32;
    let count = (track.left.len() as f32 / step) as usize;
    let mut input = track.left.iter().zip(&track.right).map(|(l, r)| (l + r) * 0.5);
    // Above 12 kHz nothing can be told apart from lower tones: two halvings of a soft low pass.
    let (mut a, mut b) = (0f32, 0f32);
    let mut resampler = Resampler::default();
    (0..count).map(|_| {
        let v = resampler.next(step, || {
            let new = input.next().unwrap_or(0.);
            let out = (new + 2. * a + b) * 0.25;
            (b, a) = (a, new);
            out
        });
        (v.clamp(-1., 1.) * 32767.) as i16
    }).collect()
}

/// What is to sound from now on: each one replaces the one before. The piece itself is held by [`Music`]
/// alone until the audio thread takes it, so that one which was replaced meanwhile is gone at once.
struct Cue {
    turn: u32,
    track: Weak<Track>,
    /// From that sample.
    from: u32,
}

/// What the audio thread is done with: it must not free it itself.
struct Gone {
    _track: Option<Arc<Track>>,
    _cue: Weak<Track>,
}

/// What both sides see at once, however full the rings are.
#[derive(Default)]
struct Shared {
    /// The newest cue's. A piece of an older one is silent.
    turn: AtomicU32,
    plays: AtomicBool,
    /// The turn, and the sample that sounds in it.
    at: AtomicU64,
}

/// The screen's side of the music.
pub struct Music {
    cues: Producer<Cue>,
    done: Consumer<Gone>,
    shared: Arc<Shared>,
    /// The piece that is wanted, and from where.
    track: Option<Arc<Track>>,
    from: u32,
    /// The ring had no room for it yet.
    waits: bool,
}

/// The audio thread's side. It takes no lock, and neither allocates nor frees.
pub struct MusicOut {
    cues: Consumer<Cue>,
    done: Producer<Gone>,
    shared: Arc<Shared>,
    turn: u32,
    track: Option<Arc<Track>>,
    next: usize,
    gain: f32,
    ears: [Resampler; 2],
}

/// How long the music takes to fall silent or to come back, s: without that it clicks.
const FADE_S: f32 = 0.01;

pub fn music() -> (Music, MusicOut) {
    let ((cues, cued), (gone, done)) = (ring(4), ring(16));
    let shared = Arc::new(Shared::default());
    (
        Music { cues, done, shared: shared.clone(), track: None, from: 0, waits: false },
        MusicOut { cues: cued, done: gone, shared, turn: 0, track: None, next: 0, gain: 0., ears: Default::default() },
    )
}

impl Music {
    fn cue(&mut self, from: u64) {
        self.from = from as u32;
        self.shared.turn.fetch_add(1, Ordering::Release);
        self.waits = true;
        self.flush();
    }

    /// Hands over what waited for room and frees what is done with; call it every frame.
    pub fn flush(&mut self) {
        while self.done.pop().is_some() {}
        if self.waits {
            let track = self.track.as_ref().map_or_else(Weak::new, Arc::downgrade);
            self.waits = self.cues.push(Cue { turn: self.shared.turn.load(Ordering::Relaxed), track, from: self.from }).is_err();
        }
    }

    /// Another piece, or none. It stands until it is told to play.
    pub fn load(&mut self, track: Option<Arc<Track>>) {
        self.shared.plays.store(false, Ordering::Release);
        self.track = track;
        self.cue(0);
    }

    /// Goes on, or falls silent with the next sound that is asked for.
    pub fn play(&mut self, plays: bool) {
        self.shared.plays.store(plays, Ordering::Release);
    }

    pub fn seek(&mut self, at: u64) {
        self.cue(at);
    }

    /// The sample that sounds now.
    pub fn at(&self) -> u64 {
        let at = self.shared.at.load(Ordering::Acquire);
        u64::from(if (at >> 32) as u32 == self.shared.turn.load(Ordering::Relaxed) { at as u32 } else { self.from })
    }
}

impl MusicOut {
    fn heed_cues(&mut self) {
        // A piece can only be let go of where there is room for it to be freed.
        while self.done.free() > 0 {
            let Some(cue) = self.cues.pop() else { return };
            let old = std::mem::replace(&mut self.track, cue.track.upgrade());
            (self.turn, self.next, self.gain, self.ears) = (cue.turn, cue.from as usize, 0., Default::default());
            let _ = self.done.push(Gone { _track: old, _cue: cue.track });
        }
    }

    /// Adds the music to what sounds already.
    pub fn mix(&mut self, rate: f32, out: &mut AudioBuffer) {
        self.heed_cues();
        let plays = self.shared.plays.load(Ordering::Acquire) && self.turn == self.shared.turn.load(Ordering::Acquire);
        let Some(track) = &self.track else { return };
        if !(rate > 0. && rate.is_finite()) || !plays && self.gain < 1e-3 || self.next >= track.left.len() {
            return;
        }
        let (step, fade) = (track.rate / rate, 1. - (-1. / (FADE_S * rate)).exp());
        for frame in 0..out.frame_count() {
            self.gain += (f32::from(u8::from(plays)) - self.gain) * fade;
            let next = self.next;
            let mut sounds = [0f32; 2];
            for ((sound, ear), samples) in sounds.iter_mut().zip(&mut self.ears).zip([&track.left, &track.right]) {
                let mut at = next;
                *sound = self.gain * ear.next(step, || { at += 1; samples.get(at - 1).copied().unwrap_or(0.) });
                self.next = at;
            }
            let single = out.channel_count() == 1;
            for channel in 0..out.channel_count().min(2) {
                let sound = if single { (sounds[0] + sounds[1]) * 0.5 } else { sounds[channel] };
                let v = &mut out.channel_mut(channel)[frame];
                *v = (*v + sound).clamp(-1., 1.);
            }
        }
        self.shared.at.store(u64::from(self.turn) << 32 | self.next.min(track.left.len()) as u64, Ordering::Release);
    }
}

/// Sends a piece to the robot as fast as it sounds.
pub struct Tune {
    track: Arc<Track>,
    sent: usize,
}

/// How far ahead of its sounding the robot gets it, s: longer than a hiccup of the screen or the link.
const AHEAD_S: f64 = 0.25;

impl Tune {
    pub fn new(track: Arc<Track>) -> Self {
        Self { track, sent: 0 }
    }

    /// What is due once it has sounded for `at` s; what the taker had no room for is due again.
    pub fn feed(&mut self, at: f64, take: impl FnOnce(&[i16]) -> usize) {
        let until = (((at + AHEAD_S) * f64::from(SPEECH_RATE)) as usize).min(self.track.robot.len());
        if self.sent < until {
            self.sent += take(&self.track.robot[self.sent..until]);
        }
    }

    /// Goes on from there: what was sent ahead is thrown away on its way.
    pub fn seek(&mut self, at: f64) {
        self.sent = ((at.max(0.) * f64::from(SPEECH_RATE)) as usize).min(self.track.robot.len());
    }
}

/// Samples that one look at the spectrum covers.
const WINDOW: usize = 2048;
pub const BANDS: usize = 40;
const LOWEST_HZ: f32 = 50.;
const HIGHEST_HZ: f32 = 14_000.;

/// How loud each band of tones is around a moment of the piece, 0 to 1.
pub struct Spectrum {
    re: [f32; WINDOW],
    im: [f32; WINDOW],
    pub bands: [f32; BANDS],
}

impl Default for Spectrum {
    fn default() -> Self {
        Self { re: [0.; WINDOW], im: [0.; WINDOW], bands: [0.; BANDS] }
    }
}

impl Spectrum {
    /// Up at once, down by and by. O(WINDOW log WINDOW), and nothing on the heap.
    pub fn look(&mut self, track: &Track, at: u64, sounds: bool, seconds: f32) {
        let first = (at as usize).saturating_sub(WINDOW / 2);
        for i in 0..WINDOW {
            let hann = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / WINDOW as f32).cos();
            let v = |side: &[f32]| side.get(first + i).copied().unwrap_or(0.);
            self.re[i] = if sounds { (v(&track.left) + v(&track.right)) * 0.5 * hann } else { 0. };
            self.im[i] = 0.;
        }
        fft(&mut self.re, &mut self.im);
        let fall = (-seconds.max(0.) / 0.18).exp();
        let edge = |band: usize| LOWEST_HZ * (HIGHEST_HZ / LOWEST_HZ).powf(band as f32 / BANDS as f32) * WINDOW as f32 / track.rate;
        for (i, band) in self.bands.iter_mut().enumerate() {
            let (low, high) = (edge(i) as usize, (edge(i + 1) as usize).max(edge(i) as usize + 1));
            let power = (low..high.min(WINDOW / 2)).map(|k| self.re[k] * self.re[k] + self.im[k] * self.im[k]).fold(0f32, f32::max);
            // From -60 dB of a full tone up to -6.
            let db = 10. * (power / (WINDOW * WINDOW) as f32 * 16.).max(1e-9).log10();
            *band = (*band * fall).max(((db + 60.) / 54.).clamp(0., 1.));
        }
    }
}

/// In place; the length is a power of two.
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let shift = usize::BITS - n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> shift;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut size = 2;
    while size <= n {
        for k in 0..size / 2 {
            let (s, c) = (-std::f32::consts::TAU * k as f32 / size as f32).sin_cos();
            for a in (k..n).step_by(size) {
                let b = a + size / 2;
                let (x, y) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                (re[b], im[b]) = (re[a] - x, im[a] - y);
                (re[a], im[a]) = (re[a] + x, im[a] + y);
            }
        }
        size *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::super::presets::{CHIPTUNE, HINT_SCORE};
    use super::*;
    use crate::audio::rms;
    use crate::test_alloc::measured;

    fn tone(hz: f32, seconds: f32) -> Track {
        let side: Vec<f32> = (0..(seconds * RATE) as usize).map(|i| 0.5 * (std::f32::consts::TAU * hz * i as f32 / RATE).sin()).collect();
        Track { left: side.clone(), right: side, rate: RATE, wave: [0.5; WAVE], robot: Vec::new() }
    }

    #[test]
    fn the_scores_that_come_with_the_app_sound_here_and_on_the_robot() {
        for (source, seconds) in [(CHIPTUNE, 6.8..12.), (HINT_SCORE, 4. ..8.)] {
            let track = render(source, &PrepareControl::default()).unwrap_or_else(|why| panic!("{why}"));
            assert!(seconds.contains(&track.seconds()), "{} s", track.seconds());
            let (loud, peak) = (rms(track.left.iter().copied()), track.wave.iter().fold(0f32, |peak, v| peak.max(*v)));
            assert!(loud > 0.02 && (0.1..=1.).contains(&peak), "rms {loud}, peak {peak}");
            let pcm: Vec<i16> = for_robot(&track);
            assert!((pcm.len() as f64 / 24_000. - track.seconds()).abs() < 0.001);
            let there = rms(pcm.iter().map(|v| f32::from(*v) / 32768.));
            assert!((0.4..1.3).contains(&(there / loud)), "{there} of {loud}");
        }
    }

    #[test]
    fn a_tone_keeps_its_pitch_on_the_robot_and_in_the_spectrum() {
        let track = tone(440., 1.);
        let pcm = for_robot(&track);
        let crossings = pcm.windows(2).filter(|pair| pair[0] <= 0 && pair[1] > 0).count();
        assert!((438..=441).contains(&crossings) && pcm.len() == 24_000, "{crossings}");
        let mut spectrum = Spectrum::default();
        assert_eq!(measured(|| spectrum.look(&track, 24_000, true, 0.016)), 0);
        let loudest = (0..BANDS).max_by(|a, b| spectrum.bands[*a].total_cmp(&spectrum.bands[*b])).unwrap();
        let band = (440f32 / LOWEST_HZ).ln() / (HIGHEST_HZ / LOWEST_HZ).ln() * BANDS as f32;
        assert!((loudest as f32 + 0.5 - band).abs() < 1.5 && spectrum.bands[loudest] > 0.8 && spectrum.bands[BANDS - 1] < 0.2, "{:?}", spectrum.bands);
        (0..200).for_each(|_| spectrum.look(&track, 24_000, false, 0.016));
        assert!(spectrum.bands.iter().all(|v| *v < 0.01));
    }

    #[test]
    fn music_plays_pauses_and_goes_without_the_heap() {
        let (mut music, mut out) = music();
        let mut buffer = AudioBuffer::default();
        buffer.resize(480, 2);
        let track = Arc::new(tone(1000., 0.5));
        let fill = |out: &mut MusicOut, buffer: &mut AudioBuffer, times: usize| {
            let mut peak = 0f32;
            let heap = measured(|| (0..times).for_each(|_| {
                buffer.data.fill(0.);
                out.mix(RATE, buffer);
                peak = buffer.data.iter().fold(peak, |peak, v| peak.max(v.abs()));
            }));
            assert_eq!(heap, 0);
            peak
        };
        assert_eq!(fill(&mut out, &mut buffer, 2), 0.);
        music.load(Some(track.clone()));
        music.play(true);
        assert!(fill(&mut out, &mut buffer, 20) > 0.45);
        assert!((9500..=9700).contains(&music.at()), "{}", music.at());
        music.play(false);
        fill(&mut out, &mut buffer, 20);
        let stood = music.at();
        assert_eq!((fill(&mut out, &mut buffer, 5), music.at()), (0., stood));
        music.play(true);
        fill(&mut out, &mut buffer, 60);
        assert_eq!((music.at(), fill(&mut out, &mut buffer, 1)), (24_000, 0.), "it ends");
        music.seek(0);
        assert!(fill(&mut out, &mut buffer, 5) > 0.4);
        // It is freed here, not there.
        music.load(None);
        fill(&mut out, &mut buffer, 1);
        assert_eq!(Arc::strong_count(&track), 2);
        music.flush();
        assert_eq!(Arc::strong_count(&track), 1);
    }

    #[test]
    fn a_stalled_audio_thread_keeps_one_piece_beside_the_wanted_one() {
        let (mut music, mut out) = music();
        let mut buffer = AudioBuffer::default();
        buffer.resize(480, 2);
        let mut mixed = |out: &mut MusicOut| {
            buffer.data.fill(0.);
            assert_eq!(measured(|| out.mix(RATE, &mut buffer)), 0);
            buffer.data.iter().fold(0f32, |peak, v| peak.max(v.abs()))
        };
        let first = Arc::new(tone(1000., 0.5));
        let mut all = vec![Arc::downgrade(&first)];
        music.load(Some(first));
        music.play(true);
        assert!((0..5).map(|_| mixed(&mut out)).fold(0f32, f32::max) > 0.4);
        // From here on nobody asks for sound.
        for i in 0..50 {
            let track = Arc::new(tone(500. + i as f32, 0.1));
            all.push(Arc::downgrade(&track));
            music.load(Some(track));
            music.play(true);
            music.seek(480);
            music.flush();
            let alive = all.iter().filter(|track| track.strong_count() > 0).count();
            assert_eq!(alive, 2, "the one that sounds and the newest");
        }
        assert_eq!(music.at(), 480);
        // A stop passes whatever waits, and lets go of the wanted one here.
        music.load(None);
        assert_eq!(all.iter().filter(|track| track.strong_count() > 0).count(), 1);
        assert!((0..20).map(|_| mixed(&mut out)).fold(0f32, f32::max) == 0., "no old piece sounds");
        (0..20).for_each(|_| { music.flush(); mixed(&mut out); });
        music.flush();
        assert!(all.iter().all(|track| track.strong_count() == 0));
        // The newest sounds once it is asked for again.
        let track = Arc::new(tone(1000., 0.5));
        music.load(Some(track.clone()));
        music.play(true);
        assert!((0..5).map(|_| mixed(&mut out)).fold(0f32, f32::max) > 0.4);
        music.play(false);
        (0..20).for_each(|_| _ = mixed(&mut out));
        assert_eq!(mixed(&mut out), 0.);
    }

    #[test]
    fn the_robot_gets_a_tune_as_fast_as_it_sounds() {
        let mut track = tone(440., 1.);
        track.robot = for_robot(&track);
        let mut tune = Tune::new(Arc::new(track));
        let mut got = 0;
        tune.feed(0., |pcm| { got += pcm.len(); pcm.len() });
        assert_eq!(got, 6000);
        tune.feed(0., |_| panic!("nothing is due"));
        // It has room for half.
        tune.feed(0.25, |pcm| { got += pcm.len() / 2; pcm.len() / 2 });
        tune.feed(0.25, |pcm| { got += pcm.len(); pcm.len() });
        assert_eq!(got, 12_000);
        tune.feed(9., |pcm| { got += pcm.len(); pcm.len() });
        assert_eq!(got, 24_000);
        tune.seek(0.5);
        tune.feed(0.5, |pcm| { got += pcm.len(); pcm.len() });
        assert_eq!(got, 30_000, "again from the middle");
        tune.seek(0.);
        tune.feed(0., |pcm| { got += pcm.len(); 0 });
        assert_eq!(got, 36_000);
    }
}
