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

/// Takes what does not sound out of a microphone's samples: a constant offset, and the rumble of fans and servos
/// below speech.
#[derive(Clone, Copy, Debug, Default)]
pub struct DcBlock {
    /// The last sample that came; the first one of all makes no step.
    last: Option<f32>,
    out: f32,
}

impl DcBlock {
    /// One pole at 80 Hz, at 16 kHz.
    const POLE: f32 = 0.969;

    pub fn step(&mut self, sample: f32) -> f32 {
        if !sample.is_finite() {
            return 0.;
        }
        self.out = sample - self.last.replace(sample).unwrap_or(sample) + Self::POLE * self.out;
        self.out
    }
}

/// Brings the robot's quiet microphones to the level of speech from nearby, block by block, and tells a voice from
/// the room by how far it stands out. It judges what came, not what it made of it.
#[derive(Clone, Copy, Debug)]
pub struct RobotLevel {
    /// How loud the room is by itself, and whoever talks in it, RMS.
    room: f32,
    voice: f32,
    gain: f32,
}

impl Default for RobotLevel {
    fn default() -> Self {
        Self { room: 0.003, voice: 0.015, gain: 8. }
    }
}

impl RobotLevel {
    const STILL: f32 = 0.0003;
    /// How far above the room a voice begins and goes on, and the least for either, RMS.
    const BEGINS: (f32, f32) = (2.2, 0.0035);
    const GOES_ON: (f32, f32) = (1.5, 0.0024);
    /// How loud a voice is to be and how loud the room may become, RMS, and the most it is amplified.
    const SPEECH: f32 = 0.12;
    const HUM: f32 = 0.03;
    const MOST: f32 = 16.;
    /// Up to here a sample stays as it is. Louder ones come near 1 and never pass it.
    const KNEE: f32 = 0.8;

    /// The loudness at which a voice begins, and that at which it goes on.
    pub fn bars(&self) -> [f32; 2] {
        [Self::BEGINS, Self::GOES_ON].map(|(times, least)| (self.room * times).max(least))
    }

    /// Amplifies the block. Returns how loud it was before, and the [bars](Self::bars) that held for it.
    pub fn step(&mut self, block: &mut [f32; BLOCK]) -> (f32, [f32; 2]) {
        let (sum, peak) = block.iter_mut().fold((0., 0f32), |(sum, peak), v| {
            if !v.is_finite() {
                *v = 0.;
            }
            (sum + *v * *v, peak.max(v.abs()))
        });
        let (rms, bars) = ((sum / BLOCK as f32).sqrt(), self.bars());
        // Found at once between two words, and forgotten slowly: a fan is a voice for seconds only.
        self.room = if rms < self.room { self.room + (rms - self.room) * 0.3 } else { (self.room * 1.006).min(rms) }.max(Self::STILL);
        if rms >= bars[0] {
            let capped = rms.min(Self::SPEECH);
            self.voice += (capped - self.voice) * if capped > self.voice { 0.3 } else { 0.08 };
        } else {
            let rest = (self.room * 5.).max(0.015);
            self.voice += (rest - self.voice) * 0.02;
        }
        let goal = (Self::SPEECH / self.voice).min(Self::HUM / self.room).clamp(1., Self::MOST);
        // Louder by and by, softer at once.
        let to = goal.min(self.gain * 1.05).min(0.95 / peak.max(1e-6));
        let step = (to - self.gain) / BLOCK as f32;
        for sample in block {
            self.gain += step;
            *sample = Self::limited(*sample * self.gain);
        }
        self.gain = to;
        (rms, bars)
    }

    fn limited(v: f32) -> f32 {
        let over = v.abs() - Self::KNEE;
        if over <= 0. { v } else { (Self::KNEE + (1. - Self::KNEE) * (over / (1. - Self::KNEE)).tanh()).copysign(v) }
    }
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

    /// Noise up to that many steps of an i16, around `offset`.
    fn noise(state: &mut u32, most: i32, offset: i32) -> i16 {
        *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        ((*state >> 16) as i32 % (2 * most + 1) - most + offset) as i16
    }

    /// What becomes of `blocks` blocks: how loud the last half is, its peak, and whether the last one is a voice.
    fn level(dc: &mut DcBlock, level: &mut RobotLevel, blocks: usize, mut sample: impl FnMut() -> i16) -> (f32, f32, bool) {
        let (mut sum, mut peak, mut is_voice) = (0., 0f32, false);
        let allocations = measured(|| {
            for i in 0..blocks {
                let mut block = [0i16; BLOCK].map(|_| dc.step(f32::from(sample()) / 32768.));
                let (rms, [begins, _]) = level.step(&mut block);
                is_voice = rms >= begins;
                peak = block.iter().fold(peak, |peak, v| peak.max(v.abs()));
                if i >= blocks / 2 {
                    sum += block.iter().map(|v| v * v).sum::<f32>();
                }
            }
        });
        assert_eq!(allocations, 0);
        ((sum / ((blocks - blocks / 2) * BLOCK) as f32).sqrt(), peak, is_voice)
    }

    #[test]
    fn the_robots_quiet_microphone_becomes_clear_speech_and_its_room_stays_quiet() {
        let (mut dc, mut robot, mut state) = (DcBlock::default(), RobotLevel::default(), 1);
        // A room as loud as the robot measured one: 84 steps on average. An offset changes nothing.
        let (room, _, is_voice) = level(&mut dc, &mut robot, 250, || noise(&mut state, 168, 900));
        assert!(!is_voice && room < 0.035, "{room}");
        // Somebody 2 m away, in a room that is a little quieter.
        level(&mut dc, &mut robot, 100, || noise(&mut state, 60, 900));
        let (speech, peak, is_voice) = level(&mut dc, &mut robot, 50, || noise(&mut state, 600, 900));
        assert!(is_voice && (0.08..0.25).contains(&speech) && peak < 1., "{speech}, {peak}");
        // And right in front of it: softer at once, and never cut off.
        let (close, peak, is_voice) = level(&mut dc, &mut robot, 50, || noise(&mut state, 30_000, 900));
        assert!(is_voice && close < 0.7 && peak <= 1., "{close}, {peak}");
        // After a brief loud burst and 3 s of quiet room, a 600 ms distant command recovers full gain at once.
        level(&mut dc, &mut robot, 150, || noise(&mut state, 60, 900));
        let (recovered, peak, is_voice) = level(&mut dc, &mut robot, 30, || noise(&mut state, 600, 900));
        assert!(is_voice && (0.08..0.25).contains(&recovered) && peak < 1., "{recovered}, {peak}");
        // Non-finite inputs never poison the DC blocker or AGC state.
        assert_eq!(dc.step(f32::NAN), 0.);
        assert_eq!(dc.step(f32::INFINITY), 0.);
        let mut bad = [f32::NAN; BLOCK];
        let (rms, _) = robot.step(&mut bad);
        assert!(rms.is_finite() && bad.iter().all(|v| v.is_finite()));
        // A fan that begins is a voice for seconds only, and one above it still counts.
        assert!(level(&mut dc, &mut robot, 1, || noise(&mut state, 1_000, 900)).2);
        assert!(!level(&mut dc, &mut robot, 500, || noise(&mut state, 1_000, 900)).2);
        assert!(level(&mut dc, &mut robot, 3, || noise(&mut state, 5_000, 900)).2);
    }
}
