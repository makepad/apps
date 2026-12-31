//! Speaking and listening at the same time: how far the voice opens the beak, when a microphone would
//! hear the duck itself, and when somebody begins to talk to it. Plain numbers, stepped by whoever has
//! the samples; nothing here allocates or waits.
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

/// How much a value nears its goal in `dt`, when it covers two thirds of the way in `time`.
fn nearing(dt: f32, time: f32) -> f32 {
    1. - (-dt / time).exp()
}

/// Whether time went on by that much. By a step that is none nothing changes.
fn is_step(dt: f32) -> bool {
    dt > 0. && dt.is_finite()
}

/// How far the voice opens the beak, from its loudness. It opens fast and closes a little slower, and
/// measures loudness against the voice's own, so that a quiet voice moves it as far as a loud one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BeakEnvelope {
    open: f32,
    /// The loudest of the last moments, and the loudness on average, RMS.
    peak: f32,
    mean: f32,
    accent: f32,
}

impl BeakEnvelope {
    const OPENS_S: f32 = 0.015;
    const CLOSES_S: f32 = 0.03;
    /// The time in which a loud word is forgotten, and that over which the average goes.
    const PEAK_S: f32 = 2.;
    const MEAN_S: f32 = 0.3;
    /// Silence, and the quietest voice that opens the beak all the way, RMS.
    const SILENCE: f32 = 0.01;
    const QUIET_VOICE: f32 = 0.08;
    /// Shares of the peak at which the beak is closed and all open: the pause between two syllables is not
    /// silent.
    const SHUT: f32 = 0.15;
    const WIDE: f32 = 0.85;

    /// Takes the loudness of the last `dt` seconds, and returns how open the beak is, 0 to 1.
    pub fn step(&mut self, rms: f32, dt: f32) -> f32 {
        if !is_step(dt) {
            return self.open;
        }
        // A number that is none is silence.
        let rms = if rms > Self::SILENCE { rms.min(1.) } else { 0. };
        self.peak = (self.peak * (-dt / Self::PEAK_S).exp()).max(rms).max(Self::QUIET_VOICE);
        let goal = ((rms / self.peak - Self::SHUT) / (Self::WIDE - Self::SHUT)).clamp(0., 1.);
        self.open += (goal - self.open) * nearing(dt, if goal > self.open { Self::OPENS_S } else { Self::CLOSES_S });
        if goal == 0. && self.open < 0.02 {
            self.open = 0.;
        }
        self.accent = ((rms - self.mean) / self.peak).clamp(0., 1.);
        self.mean += (rms - self.mean) * nearing(dt, Self::MEAN_S);
        self.open
    }

    /// How much this moment stands out from the last ones, 0 to 1: a stressed syllable, for a nod.
    pub fn accent(&self) -> f32 {
        self.accent
    }
}

/// Whether a microphone hears the duck's own voice.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Echo {
    #[default]
    Quiet,
    Voice,
    /// The voice has ended, but not yet its way through the loudspeaker and the room: that long, s.
    Ringing(f32),
}

impl Echo {
    /// Longer than a loudspeaker's buffers and a living room's echo.
    pub const RINGS_S: f32 = 0.25;
    /// How much of a microphone is still played while the duck speaks.
    pub const DUCKED: f32 = 0.1;
    /// The voice is heard above this, RMS.
    const HEARD: f32 = 0.003;

    /// Takes the voice's loudness over the last `dt` seconds.
    pub fn step(self, voice_rms: f32, dt: f32) -> Self {
        match self {
            _ if voice_rms > Self::HEARD => Self::Voice,
            _ if !is_step(dt) => self,
            Self::Quiet => Self::Quiet,
            // These `dt` seconds were the first of the silence.
            Self::Voice => Self::Ringing(Self::RINGS_S).step(0., dt),
            // What rounding leaves over is no step of its own.
            Self::Ringing(left) if left > dt * 1.001 => Self::Ringing(left - dt),
            Self::Ringing(_) => Self::Quiet,
        }
    }

    /// What a microphone hears now is not to be taken for somebody else.
    pub fn rings(self) -> bool {
        self != Self::Quiet
    }

    /// How loud to play a microphone.
    pub fn gain(self) -> f32 {
        if self.rings() { Self::DUCKED } else { 1. }
    }
}

/// What the audio thread tells of the voice 50 times a second. Any thread may read it. A loudspeaker that
/// is unplugged says no goodbye, so what was told holds only for [`Self::HOLDS_MS`].
#[derive(Clone)]
pub struct VoiceTap(Arc<Told>);

struct Told {
    began: Instant,
    rings: AtomicBool,
    accent: AtomicU32,
    /// When, in ms since it began.
    at_ms: AtomicU64,
}

impl Default for VoiceTap {
    fn default() -> Self {
        Self(Arc::new(Told { began: Instant::now(), rings: AtomicBool::new(false), accent: AtomicU32::new(0), at_ms: AtomicU64::new(0) }))
    }
}

impl VoiceTap {
    /// Longer than any loudspeaker takes between two buffers.
    pub const HOLDS_MS: u64 = 1000;

    pub fn now_ms(&self) -> u64 {
        self.0.began.elapsed().as_millis() as u64
    }

    pub fn tell(&self, echo: Echo, beak: &BeakEnvelope) {
        self.0.rings.store(echo.rings(), Ordering::Relaxed);
        self.0.accent.store(beak.accent().to_bits(), Ordering::Relaxed);
        self.0.at_ms.store(self.now_ms(), Ordering::Relaxed);
    }

    /// Nothing sounds, and nothing will until the next [`Self::tell`].
    pub fn end(&self) {
        self.0.rings.store(false, Ordering::Relaxed);
        self.0.accent.store(0, Ordering::Relaxed);
    }

    /// Whether the loudspeaker still played shortly before `now_ms`.
    pub fn plays_at(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.0.at_ms.load(Ordering::Relaxed)) < Self::HOLDS_MS
    }

    pub fn rings_at(&self, now_ms: u64) -> bool {
        self.0.rings.load(Ordering::Relaxed) && self.plays_at(now_ms)
    }

    /// See [`Echo::rings`].
    pub fn rings(&self) -> bool {
        self.rings_at(self.now_ms())
    }

    /// See [`BeakEnvelope::accent`].
    pub fn accent(&self) -> f32 {
        if self.plays_at(self.now_ms()) { f32::from_bits(self.0.accent.load(Ordering::Relaxed)) } else { 0. }
    }
}

/// The robot's samples as the ear takes them.
pub fn from_robot(pcm: &[i16]) -> impl Iterator<Item = f32> + '_ {
    pcm.iter().map(|v| f32::from(*v) / 32768.)
}

/// Samples in one block that an [`Ear`] judges: 20 ms at 16 kHz, the rate of the robot's microphone and
/// of speech recognition.
pub const BLOCK: usize = 320;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    Quiet,
    /// Somebody has begun to talk: the block with which that became certain, 60 ms in.
    Onset,
    Talk,
    /// They have stopped for longer than between two words.
    End,
    /// The duck speaks itself, so nobody else is heard.
    OwnVoice,
}

/// Hears that somebody talks, from the robot's microphone or the computer's, and never takes the duck
/// for one. It learns how loud the room is, so that a fan is not a voice for long.
pub struct Ear {
    block: [f32; BLOCK],
    filled: usize,
    /// The duck sounded in a part of the block.
    own_voice: bool,
    /// How loud the room is by itself, RMS.
    room: f32,
    talks: bool,
    /// Blocks in a row that speak against what `talks` says.
    against: u32,
}

impl Default for Ear {
    fn default() -> Self {
        Self { block: [0.; BLOCK], filled: 0, own_voice: false, room: Self::STILL, talks: false, against: 0 }
    }
}

impl Ear {
    /// The stillest room, RMS.
    const STILL: f32 = 0.001;
    /// Blocks: of sound that make a voice, not a click, and of quiet that end it.
    const BEGINS: u32 = 3;
    const ENDS: u32 = 28;

    /// Takes samples as they come, and tells `tell` of every full block. `own_voice` is whether the duck
    /// [sounds](VoiceTap::rings) meanwhile.
    pub fn hear(&mut self, samples: impl IntoIterator<Item = f32>, own_voice: bool, mut tell: impl FnMut(Heard, &[f32; BLOCK])) {
        for sample in samples {
            self.block[self.filled] = if sample.is_finite() { sample } else { 0. };
            self.filled += 1;
            self.own_voice |= own_voice;
            if self.filled == BLOCK {
                self.filled = 0;
                let heard = if std::mem::take(&mut self.own_voice) { self.ignore() } else { self.judge() };
                tell(heard, &self.block);
            }
        }
    }

    fn ignore(&mut self) -> Heard {
        (self.talks, self.against) = (false, 0);
        Heard::OwnVoice
    }

    fn judge(&mut self) -> Heard {
        let rms = (self.block.iter().map(|v| v * v).sum::<f32>() / BLOCK as f32).sqrt();
        let loud = rms > if self.talks { (self.room * 2.).max(0.0025) } else { (self.room * 3.).max(0.004) };
        // The room is what is left between the words: found at once, and forgotten slowly.
        self.room = if rms < self.room { self.room + (rms - self.room) * 0.3 } else { (self.room * 1.01).min(rms) }.max(Self::STILL);
        self.against = if loud == self.talks { 0 } else { self.against + 1 };
        if self.against == if self.talks { Self::ENDS } else { Self::BEGINS } {
            (self.talks, self.against) = (!self.talks, 0);
            return if self.talks { Heard::Onset } else { Heard::End };
        }
        if self.talks { Heard::Talk } else { Heard::Quiet }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_alloc::measured;

    const DT: f32 = 0.02;

    #[test]
    fn the_beak_follows_every_syllable_of_a_loud_and_a_quiet_voice() {
        for loud in [0.03, 0.1, 0.4] {
            let (mut beak, mut widest) = (BeakEnvelope::default(), 0f32);
            let allocations = measured(|| {
                for syllable in 0..10 {
                    // 120 ms of voice, then 80 ms in which it is not quite silent.
                    let (mut open, mut shut) = (0f32, 1f32);
                    (0..6).for_each(|_| open = open.max(beak.step(loud, DT)));
                    (0..4).for_each(|_| shut = shut.min(beak.step(loud * 0.15, DT)));
                    if syllable > 0 {
                        assert!(open > shut + 0.25 && shut < 0.1, "{loud}: {open} then {shut}");
                    }
                    widest = widest.max(open);
                }
            });
            assert_eq!(allocations, 0);
            assert!(widest <= 1. && widest > if loud < BeakEnvelope::QUIET_VOICE { 0.25 } else { 0.95 }, "{loud}: {widest}");
            let closed = (0..10).map(|_| beak.step(0., DT)).last();
            assert_eq!(closed, Some(0.), "all shut 0.2 s after the last word");
        }
    }

    #[test]
    fn the_beak_is_in_time_and_survives_any_number() {
        let mut beak = BeakEnvelope::default();
        let opening = [0; 3].map(|_| beak.step(0.3, DT));
        assert!(opening[0] > 0.7 && opening[1] > 0.9, "within two steps: {opening:?}");
        let closing = [0; 4].map(|_| beak.step(0., DT));
        assert!(closing[0] < 0.6 && closing[3] < 0.1, "{closing:?}");
        // The rate of the steps changes little: 20 ms are 20 ms.
        let (mut fine, mut coarse) = (BeakEnvelope::default(), BeakEnvelope::default());
        (0..4).for_each(|_| _ = fine.step(0.3, DT / 4.));
        assert!((fine.open - coarse.step(0.3, DT)).abs() < 1e-3);
        for rms in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1., 1e9] {
            assert!((0. ..=1.).contains(&beak.step(rms, DT)) && (0. ..=1.).contains(&beak.accent()), "{rms}");
        }
        let before = beak;
        for dt in [0., -1., f32::NAN, f32::INFINITY] {
            assert_eq!((beak.step(0.3, dt), beak), (before.open, before), "{dt}");
        }
    }

    #[test]
    fn a_stressed_syllable_stands_out() {
        let mut beak = BeakEnvelope::default();
        (0..100).for_each(|_| _ = beak.step(0.1, DT));
        assert!(beak.accent() < 0.01, "an even voice has none");
        beak.step(0.3, DT);
        assert!(beak.accent() > 0.6, "{}", beak.accent());
        (0..50).for_each(|_| _ = beak.step(0.3, DT));
        assert!(beak.accent() < 0.05);
    }

    #[test]
    fn the_ears_stay_shut_until_the_room_is_quiet() {
        let mut echo = Echo::default();
        assert_eq!((echo.rings(), echo.gain()), (false, 1.));
        echo = echo.step(0.2, DT);
        assert_eq!((echo, echo.gain()), (Echo::Voice, Echo::DUCKED));
        // A pause between two words is no end.
        for _ in 0..5 {
            echo = echo.step(0., DT);
            assert!(matches!(echo, Echo::Ringing(_)));
        }
        echo = echo.step(0.2, DT);
        assert_eq!(echo, Echo::Voice);
        // To the first step that ends no earlier than the ringing, the first silent one counted.
        for (dt, want) in [(DT, 13), (0.05, 5), (0.3, 1)] {
            let mut echo = Echo::Voice;
            let steps = (1..).find(|_| { echo = echo.step(0., dt); !echo.rings() }).unwrap();
            assert_eq!(steps, want, "steps of {dt} s");
        }
        assert_eq!(Echo::Quiet.step(f32::NAN, DT), Echo::Quiet);
        for dt in [0., -1., f32::NAN, f32::INFINITY] {
            assert_eq!([Echo::Quiet, Echo::Voice, Echo::Ringing(0.1)].map(|echo| echo.step(0., dt)), [Echo::Quiet, Echo::Voice, Echo::Ringing(0.1)], "{dt}");
            assert_eq!(Echo::Quiet.step(0.2, dt), Echo::Voice);
        }
        let tap = VoiceTap::default();
        tap.clone().tell(Echo::Voice, &BeakEnvelope { accent: 0.5, ..Default::default() });
        assert_eq!((tap.rings(), tap.accent()), (true, 0.5));
        // The loudspeaker is gone and tells nothing more.
        let told = tap.0.at_ms.load(Ordering::Relaxed);
        assert!(tap.rings_at(told + VoiceTap::HOLDS_MS - 1) && !tap.rings_at(told + VoiceTap::HOLDS_MS));
        tap.end();
        assert_eq!((tap.rings(), tap.accent()), (false, 0.));
    }

    /// What the ear says to `blocks` blocks of a hum at that level, handed over in uneven pieces.
    fn hear(ear: &mut Ear, level: f32, blocks: usize, own: bool) -> Vec<Heard> {
        let pcm: Vec<i16> = (0..blocks * BLOCK).map(|i| if i % 2 == 0 { level } else { -level }).map(|v| (v * 32768.) as i16).collect();
        let mut out = Vec::with_capacity(blocks);
        let allocations = measured(|| pcm.chunks(271).for_each(|part| ear.hear(from_robot(part), own, |heard, _| out.push(heard))));
        assert_eq!(allocations, 0);
        out
    }

    #[test]
    fn a_voice_is_noticed_within_60_ms_and_a_click_is_none() {
        let mut ear = Ear::default();
        assert!(hear(&mut ear, 0.002, 50, false).iter().all(|heard| *heard == Heard::Quiet));
        assert_eq!(hear(&mut ear, 0.3, 2, false), [Heard::Quiet; 2], "a click");
        hear(&mut ear, 0.002, 5, false);
        assert_eq!(hear(&mut ear, 0.05, 5, false), [Heard::Quiet, Heard::Quiet, Heard::Onset, Heard::Talk, Heard::Talk]);
        // Between two words it goes on.
        assert!(hear(&mut ear, 0.002, 20, false).iter().all(|heard| *heard == Heard::Talk));
        assert_eq!(hear(&mut ear, 0.05, 1, false), [Heard::Talk]);
        let after = hear(&mut ear, 0.002, 30, false);
        assert_eq!((after.iter().position(|heard| *heard == Heard::End), after[29]), (Some(27), Heard::Quiet));
        ear.hear([f32::NAN; BLOCK], false, |heard, block| assert!(heard == Heard::Quiet && block.iter().all(|v| *v == 0.)));
    }

    #[test]
    fn the_duck_never_hears_itself_and_hears_you_right_after() {
        let mut ear = Ear::default();
        hear(&mut ear, 0.05, 5, false);
        assert_eq!(hear(&mut ear, 0.5, 100, true), [Heard::OwnVoice; 100]);
        // It falls silent, or begins, within a block: all of that block is its own.
        let mut said = Vec::new();
        for (samples, own) in [(BLOCK / 2, true), (BLOCK, false), (BLOCK / 2 + 1, true), (BLOCK - 1, false)] {
            ear.hear(vec![0.5; samples], own, |heard, _| said.push(heard));
        }
        assert_eq!(said, [Heard::OwnVoice, Heard::OwnVoice, Heard::OwnVoice]);
        // Its own loud voice taught it nothing about the room.
        assert_eq!(hear(&mut ear, 0.02, 3, false), [Heard::Quiet, Heard::Quiet, Heard::Onset]);
    }

    #[test]
    fn a_fan_is_a_voice_only_for_a_moment() {
        let mut ear = Ear::default();
        let heard = hear(&mut ear, 0.02, 500, false);
        assert!(heard.contains(&Heard::End) && heard[400..].iter().all(|heard| *heard == Heard::Quiet));
        assert_eq!(hear(&mut ear, 0.1, 3, false)[2], Heard::Onset, "a voice above it still counts");
        // A long speech with its pauses is not mistaken for a fan.
        let mut ear = Ear::default();
        for word in 0..60 {
            let mut heard = hear(&mut ear, 0.05, 20, false);
            heard.extend(hear(&mut ear, 0.002, 5, false));
            assert!(word == 0 || heard.iter().all(|heard| *heard == Heard::Talk), "word {word}");
        }
    }
}
