//! A standalone file's transport: one unwrapped phase `q` (seconds of path
//! travelled from the range start) mapped to a picture position. Constant
//! space; owned by the decode worker, the only clock of a file. Decoder
//! repositions never move `q`.
//!
//! - **Once** (Single): `start + clamp(q, 0, len)` over the IN/OUT range, as
//!   the donor transport's Once (OUT at or before IN, the default, is the
//!   whole clip). Reaching an end in the direction of travel is `done`;
//!   reversing leaves it again.
//! - **Loop**: a sawtooth, `start + q mod len`; overshoot is kept, so a wrap
//!   lands where the elapsed time says.
//! - **Bounce**: a triangle of period `2·len`; one leg is one sweep.
//!
//! `reverse` flips the velocity of `q` without moving the picture. In beat
//! mode (`loop_beats > 0` while looping or bouncing) the velocity follows the
//! acknowledged audio clock, `len · bpm / 60 / beats`, with a bounded velocity
//! trim toward its phase: engaging, a new epoch, a cue or a range change
//! re-anchors the phase instead of teleporting the picture. A clock stopped,
//! absent or older than [`STALE`] holds the picture; time is integrated only
//! up to the stale frontier, never invented past it.

use crate::source::{ControlSnapshot, PlaybackSnapshot, VideoBeatClock};
use std::time::{Duration, Instant};

/// A clock observation older than this, in seconds, holds the picture.
const STALE: f64 = 0.4;
/// Continuous motion republishes at most this often, in seconds; discrete
/// changes (cue, wrap, range, mode, leg, stop, staleness) publish at once.
const PUBLISH: f64 = 0.02;
/// Largest velocity correction, relative to the beat velocity.
const TRIM: f64 = 0.08;
/// Correction per second of phase error, in range lengths.
const TRIM_GAIN: f64 = 2.0;
/// Whole periods `q` may travel before it is rebased (numerics only).
const REBASE_PERIODS: f64 = 1.0e6;
/// The end of a clip whose duration is not known (the control maximum).
const UNKNOWN_END: f64 = 36_000.0;

/// A monotonic time a transport is advanced by: the decode worker's
/// `Instant`, or the renderer tick's platform seconds ([`Seconds`]), which
/// exists on every target (no `Instant::now` on the reader path).
pub(crate) trait Stamp: Copy + PartialOrd {
    /// Seconds from `earlier` to `self`; 0 when `earlier` is not earlier.
    fn since(self, earlier: Self) -> f64;
    fn after(self, seconds: f64) -> Self;
}

impl Stamp for Instant {
    fn since(self, earlier: Self) -> f64 {
        self.saturating_duration_since(earlier).as_secs_f64()
    }
    fn after(self, seconds: f64) -> Self {
        self + Duration::from_secs_f64(seconds.max(0.0))
    }
}

/// Platform seconds, as `FrameRenderer::tick` receives them.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub(crate) struct Seconds(pub f64);

impl Stamp for Seconds {
    fn since(self, earlier: Self) -> f64 {
        (self.0 - earlier.0).max(0.0)
    }
    fn after(self, seconds: f64) -> Self {
        Seconds(self.0 + seconds.max(0.0))
    }
}

fn earliest<T: Stamp>(a: T, b: T) -> T {
    if b < a { b } else { a }
}

/// An acknowledged musical clock sample on the transport's own time.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BeatSample<T> {
    pub beats: f64,
    pub bpm: f64,
    pub playing: bool,
    pub epoch: u64,
    pub observed_at: T,
}

impl From<VideoBeatClock> for BeatSample<Instant> {
    fn from(clock: VideoBeatClock) -> Self {
        Self { beats: clock.beats, bpm: clock.bpm, playing: clock.playing, epoch: clock.epoch, observed_at: clock.observed_at }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    Once,
    Loop,
    Bounce,
}

impl Shape {
    fn of(controls: &ControlSnapshot) -> Self {
        match (controls.loop_enabled, controls.bounce) {
            (false, _) => Self::Once,
            (true, false) => Self::Loop,
            (true, true) => Self::Bounce,
        }
    }
}

pub(crate) struct Transport<T: Stamp = Instant> {
    /// Seconds; 0 while unknown (unless `bounded`).
    duration: f64,
    /// A reader source's playable extent: `floor..duration`, set by
    /// [`Self::set_extent`]. A legacy file is never bounded.
    bounded: bool,
    /// The first retained second of a bounded extent.
    floor: f64,
    /// A bounded extent that will not grow any more.
    complete: bool,
    /// Forward Once is held at the end of an extent that is still growing.
    waiting: bool,
    /// One frame, seconds: the shortest range.
    period: f64,
    controls: ControlSnapshot,
    shape: Shape,
    range: [f64; 2],
    q: f64,
    at: T,
    /// Velocity of `q` over the last advanced interval.
    rate: f64,
    done: bool,
    stale: bool,
    clock: Option<BeatSample<T>>,
    /// `(epoch, q - target)` when beat mode engaged on `epoch`.
    anchor: Option<(u64, f64)>,
    /// The picture jumped (cue, wrap, range): the decoder repositions.
    jumped: bool,
    /// Something discrete changed since the last publication.
    discrete: bool,
    published: Option<(PlaybackSnapshot, T)>,
}

fn finite(value: f32, fallback: f64) -> f64 {
    if value.is_finite() { value as f64 } else { fallback }
}

impl Transport<Instant> {
    /// A legacy worker's clock sample.
    pub fn set_clock(&mut self, now: Instant, clock: VideoBeatClock) {
        self.set_beat(now, clock.into());
    }
}

impl<T: Stamp> Transport<T> {
    pub fn new(duration_100ns: i64, period_100ns: i64, controls: ControlSnapshot, now: T) -> Self {
        let mut transport = Self {
            duration: duration_100ns.max(0) as f64 / 1e7,
            bounded: false,
            floor: 0.0,
            complete: true,
            waiting: false,
            period: (period_100ns.max(1) as f64 / 1e7).max(1e-4),
            controls,
            shape: Shape::of(&controls),
            range: [0.0, 1.0],
            q: 0.0,
            at: now,
            rate: 0.0,
            done: false,
            stale: false,
            clock: None,
            anchor: None,
            jumped: false,
            discrete: true,
            published: None,
        };
        transport.range = transport.range_of(&controls, transport.shape);
        // Reverse Once and Loop start at OUT (a Loop's last frame) and travel
        // back; Bounce and forward travel start at IN.
        if controls.reverse && transport.shape != Shape::Bounce {
            transport.q = transport.q_at(transport.range[1], true);
        }
        // The candidate picture is time 0: any other start is a jump.
        transport.jumped = transport.position() > 0.0;
        transport
    }

    fn end(&self) -> f64 {
        if self.bounded {
            self.duration.max(self.floor)
        } else if self.duration > 0.0 {
            self.duration
        } else {
            UNKNOWN_END
        }
    }

    /// OUT at or before IN: the range ends where the clip (or extent) does.
    fn implicit_out(&self) -> bool {
        !(finite(self.controls.loop_out, 0.0) > finite(self.controls.loop_in, 0.0))
    }

    /// IN/OUT clamped to the clip and at least one frame long; OUT at or
    /// before IN means the clip's end.
    fn range_of(&self, controls: &ControlSnapshot, _shape: Shape) -> [f64; 2] {
        let end = self.end();
        let mut start = finite(controls.loop_in, 0.0).clamp(self.floor.min(end), end);
        let out = finite(controls.loop_out, 0.0);
        let mut stop = if out > start { out.min(end) } else { end };
        let shortest = self.period.min(end).max(1e-6);
        if stop - start < shortest {
            stop = (start + shortest).min(end);
            start = (stop - shortest).max(self.floor.min(stop));
        }
        [start, stop]
    }

    fn len(&self) -> f64 {
        (self.range[1] - self.range[0]).max(1e-6)
    }

    fn cycle(&self) -> f64 {
        if self.shape == Shape::Bounce { 2.0 * self.len() } else { self.len() }
    }

    /// Position and leg of `q`.
    fn locate(&self) -> (f64, bool) {
        let (start, len) = (self.range[0], self.len());
        match self.shape {
            Shape::Once => (start + self.q.clamp(0.0, len), true),
            Shape::Loop => (start + self.q.rem_euclid(len), true),
            Shape::Bounce => {
                let phase = self.q.rem_euclid(2.0 * len);
                if phase < len { (start + phase, true) } else { (start + 2.0 * len - phase, false) }
            }
        }
    }

    /// The `q` of `position` on `leg` in the current period. A Loop's OUT is
    /// exclusive: a target at OUT lands on its last frame, not on IN.
    fn q_at(&self, position: f64, leg_forward: bool) -> f64 {
        let (start, len) = (self.range[0], self.len());
        let offset = (position - start).clamp(0.0, len);
        match self.shape {
            Shape::Once => offset,
            Shape::Loop => {
                let base = (self.q / len).floor() * len;
                base + offset.min((len - self.period).max(0.0))
            }
            Shape::Bounce => {
                let base = (self.q / (2.0 * len)).floor() * 2.0 * len;
                base + if leg_forward { offset } else { 2.0 * len - offset }
            }
        }
    }

    fn beat_mode(&self) -> bool {
        self.shape != Shape::Once && self.controls.loop_beats.is_finite() && self.controls.loop_beats > 0.0
    }

    fn sign(&self) -> f64 {
        if self.controls.reverse { -1.0 } else { 1.0 }
    }

    /// When the current clock stops being usable (beat mode only).
    fn frontier(&self) -> Option<T> {
        let clock = self.clock.filter(|clock| clock.playing && self.beat_mode() && self.controls.play)?;
        Some(clock.observed_at.after(STALE))
    }

    /// Velocity of `q` at `at`, and whether a beat clock is missing.
    fn velocity(&mut self, at: T) -> (f64, bool) {
        if !self.controls.play {
            return (0.0, false);
        }
        if !self.beat_mode() {
            return (self.sign() * finite(self.controls.speed, 1.0).clamp(0.25, 4.0), false);
        }
        let Some(clock) = self.clock else { return (0.0, true) };
        let age = at.since(clock.observed_at);
        if !clock.playing || age >= STALE {
            return (0.0, true);
        }
        let (len, beats) = (self.len(), self.controls.loop_beats as f64);
        let beat_now = clock.beats + age * clock.bpm / 60.0;
        let base = len * clock.bpm / 60.0 / beats;
        let target = self.sign() * beat_now / beats * len;
        if !target.is_finite() || !base.is_finite() {
            return (0.0, true);
        }
        if self.anchor.map(|(epoch, _)| epoch) != Some(clock.epoch) {
            // Engage or a new epoch: re-anchor, the picture does not move.
            self.anchor = Some((clock.epoch, self.q - target));
        }
        let offset = self.anchor.map_or(0.0, |(_, offset)| offset);
        let cycle = self.cycle();
        let error = (target + offset - self.q + cycle / 2.0).rem_euclid(cycle) - cycle / 2.0;
        (self.sign() * base + (TRIM_GAIN * error / len).clamp(-TRIM, TRIM) * base, false)
    }

    /// Move `q` by the elapsed time. A decoder stall does not slow this; a
    /// beat clock's motion ends at its stale frontier.
    pub fn advance(&mut self, now: T) {
        if let Some(frontier) = self.frontier() {
            if frontier > self.at && frontier < now {
                self.step_to(frontier);
            }
        }
        self.step_to(now);
    }

    fn step_to(&mut self, now: T) {
        if !(now > self.at) {
            return;
        }
        let dt = now.since(self.at);
        let (velocity, stale) = self.velocity(self.at);
        self.at = now;
        let (_, leg_before) = self.locate();
        let was = (self.done, self.stale, self.rate == 0.0, self.rate > 0.0, self.waiting);
        self.stale = stale;
        self.rate = velocity;
        let before = self.q;
        self.q += velocity * dt;
        let len = self.len();
        match self.shape {
            Shape::Once => {
                let held = self.done && velocity == 0.0;
                self.q = self.q.clamp(0.0, len);
                // The implicit end of an extent still growing is not an end:
                // forward travel waits there for more.
                let open = self.bounded && !self.complete && self.implicit_out();
                let at_end = self.q >= len;
                self.waiting = open && at_end && (velocity > 0.0 || self.waiting);
                self.done = (at_end && velocity > 0.0 && !open) || (self.q <= 0.0 && velocity < 0.0)
                    || (held && ((at_end && !open) || self.q <= 0.0));
            }
            Shape::Loop => {
                if (before / len).floor() != (self.q / len).floor() {
                    self.jumped = true;
                }
                self.done = false;
                self.waiting = false;
            }
            Shape::Bounce => {
                self.done = false;
                self.waiting = false;
            }
        }
        if self.shape != Shape::Once && self.q.abs() > REBASE_PERIODS * self.cycle() {
            let rebased = self.q.rem_euclid(self.cycle());
            if let Some((_, offset)) = self.anchor.as_mut() {
                *offset -= self.q - rebased;
            }
            self.q = rebased;
        }
        if !self.q.is_finite() {
            self.q = 0.0;
            self.jumped = true;
        }
        if self.jumped || was != (self.done, self.stale, self.rate == 0.0, self.rate > 0.0, self.waiting) || self.locate().1 != leg_before {
            self.discrete = true;
        }
    }

    /// New controls apply from their arrival `now`: the time before it ran at
    /// the old ones. A shape change keeps the position (and leg); a range
    /// change keeps the full-period phase, return leg included.
    pub fn set_controls(&mut self, now: T, controls: ControlSnapshot) {
        self.advance(now);
        let (position, leg) = self.locate();
        let (old_shape, old_range, old_len, old) = (self.shape, self.range, self.len(), self.controls);
        self.controls = controls;
        self.shape = Shape::of(&controls);
        self.range = self.range_of(&controls, self.shape);
        if self.shape != old_shape {
            // Position and leg kept; a Loop's exclusive OUT becomes its last
            // frame rather than a jump back to IN.
            self.q = 0.0;
            self.q = self.q_at(position, leg);
            self.done = false;
        } else if self.range != old_range {
            // As the donor's set_range: the normalized full-period phase
            // (return leg included) is kept in every shape; Once clamps.
            self.q *= self.len() / old_len;
            if self.shape == Shape::Once {
                self.q = self.q.clamp(0.0, self.len());
            }
            self.done = false;
        }
        if (self.locate().0 - position).abs() > self.period / 2.0 {
            self.jumped = true;
        }
        if self.range != old_range || self.shape != old_shape || old.reverse != controls.reverse
            || old.loop_beats.to_bits() != controls.loop_beats.to_bits()
        {
            self.anchor = None;
        }
        if old != controls {
            self.discrete = true;
        }
    }

    /// An acknowledged audio clock sample. Non-finite ones are ignored (the
    /// held one ages to stale). The old sample governs time up to the new
    /// one's observation, so a stop is not applied retroactively nor late.
    pub fn set_beat(&mut self, now: T, clock: BeatSample<T>) {
        if !clock.beats.is_finite() || !clock.bpm.is_finite() || clock.bpm <= 0.0 {
            return;
        }
        // Observations are monotonic: an older or repeated one (a retry, a
        // reordered lane) never regresses the clock or freshens it.
        if self.clock.is_some_and(|old| clock.observed_at < old.observed_at
            || (clock.observed_at == old.observed_at && clock.epoch == old.epoch))
        {
            return;
        }
        // The old sample governs time only up to the new observation: a stop
        // takes effect when it was observed, not when it arrived.
        self.advance(earliest(clock.observed_at, now));
        self.clock = Some(clock);
        self.advance(now);
    }

    /// Jump to `seconds` (clamped to the range) on the current bounce leg.
    pub fn cue(&mut self, now: T, seconds: f64) {
        if !seconds.is_finite() {
            return;
        }
        self.advance(now);
        let (_, leg) = self.locate();
        self.q = self.q_at(seconds.clamp(self.range[0], self.range[1]), leg);
        self.done = false;
        self.jumped = true;
        self.discrete = true;
        self.anchor = None;
    }

    /// The decoder ended at `seconds` in a clip whose duration was unknown:
    /// that is its end, so the transport clamps or wraps there instead of
    /// the decoder meeting end of stream again and again.
    pub fn learn_end(&mut self, now: T, seconds: f64) {
        if self.bounded || self.duration > 0.0 || !seconds.is_finite() || seconds <= 0.0 {
            return;
        }
        self.advance(now);
        let (position, leg) = self.locate();
        self.duration = seconds;
        self.range = self.range_of(&self.controls, self.shape);
        self.q = self.q_at(position.min(self.range[1]), leg);
        self.anchor = None;
        self.discrete = true;
    }

    pub fn position(&self) -> f64 {
        self.locate().0
    }

    /// Seconds of picture per second, signed.
    pub fn position_rate(&self) -> f64 {
        if self.shape == Shape::Once && self.done {
            return 0.0;
        }
        if self.locate().1 { self.rate } else { -self.rate }
    }

    pub fn done(&self) -> bool {
        self.done
    }

    pub fn take_jump(&mut self) -> bool {
        std::mem::take(&mut self.jumped)
    }

    pub fn snapshot(&self) -> PlaybackSnapshot {
        let (position, leg_forward) = self.locate();
        PlaybackSnapshot {
            position,
            q: self.q,
            leg_forward,
            rate: self.position_rate(),
            range: self.range,
            done: self.done,
            clock_stale: self.stale,
        }
    }

    /// A snapshot to publish: a discrete change at once, motion at most
    /// every [`PUBLISH`], nothing while nothing changes.
    pub fn publish(&self, now: T) -> Option<PlaybackSnapshot> {
        let snapshot = self.snapshot();
        match self.published {
            _ if self.discrete => Some(snapshot),
            Some((old, _)) if old == snapshot => None,
            Some((_, at)) if now.since(at) < PUBLISH => None,
            _ => Some(snapshot),
        }
    }

    pub fn mark_published(&mut self, snapshot: PlaybackSnapshot, now: T) {
        self.published = Some((snapshot, now));
        self.discrete = false;
    }

    /// A reader source's playable extent, in seconds: history retained from
    /// `floor`, committed data up to `end`, `complete` once it stops
    /// growing. Growth never moves the position (paused or not), never
    /// rescales an explicit IN/OUT (it is clamped to the committed data)
    /// and keeps the loop's period base; only the implicit OUT follows the
    /// end. A position before a newly retained floor is clamped: a jump.
    pub fn set_extent(&mut self, now: T, floor: f64, end: f64, complete: bool) {
        if !floor.is_finite() || !end.is_finite() || floor < 0.0 || end < floor {
            return;
        }
        if self.bounded && (self.floor, self.duration, self.complete) == (floor, end, complete) {
            return;
        }
        self.advance(now);
        let (position, leg) = self.locate();
        let old_range = self.range;
        self.bounded = true;
        self.floor = floor;
        self.duration = end;
        self.complete = complete;
        self.range = self.range_of(&self.controls, self.shape);
        if self.range != old_range {
            let kept = position.clamp(self.range[0], self.range[1]);
            self.q = self.q_at(kept, leg);
            if (kept - position).abs() > self.period / 2.0 {
                self.jumped = true;
                self.anchor = None;
            }
            self.done = false;
            self.discrete = true;
        }
        if complete || !self.implicit_out() {
            self.waiting = false;
        }
    }

    /// Forward Once is held at the end of a still-growing extent.
    pub fn waiting(&self) -> bool {
        self.waiting
    }
}
