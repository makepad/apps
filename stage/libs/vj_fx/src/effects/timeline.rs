//! THE CYCLE TRANSPORT: the deck transport's model for an effect cued as a
//! deck's content (play, pause, instant reverse, rewind, the play mode,
//! beats per sweep, the jog wheel and the scrub strip), as pure state and
//! pure functions. No widget, no `Cx`, no graphics: the console's pump
//! feeds it how far run time and the song moved and hands its answer to
//! the effect view (`VjFxView::set_cycle`).
//!
//! # The three clocks
//!
//! Every parameter of an effect runs on the clock its author chose where he
//! wrote that parameter:
//!
//! - THE BEAT: the song (or, for karaoke text, the karaoke deck): the beat,
//!   phase, pulse and bar, the hits, the levels and the audio picture.
//! - RUN TIME: endless document time (the `time` signal, `time_beat.x`).
//!   It just continues, at its own tempo, always.
//! - THE CYCLE: one loop per document, present only when the document
//!   declares `loop_secs` (1 to 20 document seconds): the `cycle` uniform,
//!   the `cycle` and `cycle_secs` signals.
//!
//! THE TRANSPORT DRIVES THE CYCLE AND NOTHING ELSE. A pause holds the
//! cycle only, a rewind zeroes the cycle only; run time and the beat are
//! never held, zeroed, scrubbed, reversed or wrapped by it, and the picture
//! always keeps drawing. A document without a cycle has no transport at
//! all ([`FxTimeline::none`]): every verb is refused and the deck shows no
//! row and no strip, whatever else the document does over time.
//!
//! # Untouched means unchanged
//!
//! Until the operator touches the transport the model is NOT engaged: the
//! view derives the cycle from its own run time ([`cycle_secs_at`], run
//! time folded into the period), and the strip only shows that
//! ([`FxTimeline::show_untouched`]). So a parameter moved from `time` onto
//! the cycle looks exactly the same until the transport is touched. Pause,
//! scrub, rewind, reverse, a mode or beats pick and a jog ENGAGE it
//! ([`FxTimeline::engage`]) at the run time's place in the cycle, so
//! neither the picture nor the strip jumps; from then on the host hands
//! the view the position every frame.
//!
//! # The step law
//!
//! Each frame run time moved `drt` document seconds and the song `db`
//! beats ([`fx_beat_delta`]). The cycle moves `v = drt` when beats per
//! sweep is free (it keeps the run time's pace, SPD included) and
//! `v = period / sweep * db` otherwise, so a sweep of N beats crosses the
//! whole cycle in N song beats at any tempo. FORWARD wraps up, REVERSE
//! wraps down, BOUNCE folds at both ends, SINGLE stops at the end and
//! holds. A hand on the jog wheel moves the cycle by the platter's hand
//! curve ([`hand_velocity`]) times `v`, whether the transport plays or not.

/// The shortest and the longest cycle a document may declare
/// (`loop_secs`, document seconds). Outside this range there is no cycle.
pub const FX_LOOP_SECS_MIN: f64 = 1.0;
pub const FX_LOOP_SECS_MAX: f64 = 20.0;
/// The beats-per-sweep ladder; 0 is free (the cycle keeps run time's pace).
pub const FX_SWEEPS: [u32; 6] = [0, 1, 2, 4, 8, 16];

/// A `loop_secs` figure: the period when it is a number from 1 to 20
/// document seconds, else no cycle.
pub fn loop_secs_of(raw: f64) -> Option<f64> {
    (raw.is_finite() && (FX_LOOP_SECS_MIN..=FX_LOOP_SECS_MAX).contains(&raw)).then_some(raw)
}

/// Run time folded into a cycle of `period` seconds: `time mod period`, in
/// [0, period). The untouched cycle, and the place an engaging transport
/// starts from. No period, or a figure that is not a number: 0.
pub fn cycle_secs_at(time: f64, period: f64) -> f64 {
    if !(period > 0.0) || !period.is_finite() || !time.is_finite() {
        return 0.0;
    }
    let s = time.rem_euclid(period);
    if s >= period || !s.is_finite() {
        0.0
    } else {
        s
    }
}

/// The play mode, in the deck picker's order (Forward, Reverse, Bounce,
/// Single).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FxMode {
    #[default]
    Forward,
    Reverse,
    Bounce,
    Single,
}

impl FxMode {
    /// The picker index: 0 Forward, 1 Reverse, 2 Bounce, anything else Single.
    pub fn from_index(i: usize) -> FxMode {
        match i {
            0 => FxMode::Forward,
            1 => FxMode::Reverse,
            2 => FxMode::Bounce,
            _ => FxMode::Single,
        }
    }

    pub fn index(self) -> usize {
        match self {
            FxMode::Forward => 0,
            FxMode::Reverse => 1,
            FxMode::Bounce => 2,
            FxMode::Single => 3,
        }
    }

    /// The profile word.
    pub fn word(self) -> &'static str {
        match self {
            FxMode::Forward => "forward",
            FxMode::Reverse => "reverse",
            FxMode::Bounce => "bounce",
            FxMode::Single => "single",
        }
    }

    pub fn from_word(w: &str) -> Option<FxMode> {
        match w.trim() {
            "forward" => Some(FxMode::Forward),
            "reverse" => Some(FxMode::Reverse),
            "bounce" => Some(FxMode::Bounce),
            "single" => Some(FxMode::Single),
            _ => None,
        }
    }
}

/// The beats-per-sweep profile word: "free" for 0, else the number.
pub fn sweep_word(n: u32) -> String {
    if n == 0 {
        "free".to_string()
    } else {
        n.to_string()
    }
}

/// The beats-per-sweep profile word back; anything off the ladder is None.
pub fn sweep_from_word(w: &str) -> Option<u32> {
    let w = w.trim();
    if w == "free" {
        return Some(0);
    }
    let n: u32 = w.parse().ok()?;
    (n != 0 && FX_SWEEPS.contains(&n)).then_some(n)
}

/// How the cycle runs once the mode and the instant reverse are combined.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FxRun {
    /// A loop, carrying its sign: +1 up, -1 down.
    Loop(f64),
    Bounce,
    Once,
}

/// The mode plus the instant reverse, exactly as a clip resolves them:
/// Forward and Reverse swap, Single flipped becomes a reverse loop, and
/// Bounce stays a bounce (the flip reverses its current leg instead).
pub fn resolve(mode: FxMode, flip: bool) -> FxRun {
    match (mode, flip) {
        (FxMode::Forward, false) | (FxMode::Reverse, true) => FxRun::Loop(1.0),
        (FxMode::Forward, true) | (FxMode::Reverse, false) => FxRun::Loop(-1.0),
        (FxMode::Bounce, _) => FxRun::Bounce,
        (FxMode::Single, false) => FxRun::Once,
        (FxMode::Single, true) => FxRun::Loop(-1.0),
    }
}

/// The platter's hand curve (the console's `platter::hand_velocity`,
/// repeated here so the effects modules stay free of the app): a
/// deflection -1..1 of the jog wheel to a signed rate, a floored creep near
/// the centre, 1x at 0.7 and 2x at the rim.
pub fn hand_velocity(pos: f32) -> f64 {
    let t = pos.abs() as f64;
    let mag = if t <= 0.7 {
        let n = t / 0.7;
        (n * n).max(0.02)
    } else {
        1.0 + (t - 0.7) / 0.3
    };
    if pos < 0.0 {
        -mag
    } else {
        mag
    }
}

/// One step's motion: `dp` the continuous signed motion in cycle seconds
/// (0 on a seek, a rewind or a pause; the wrap jump excluded), `wrapped`
/// when a loop crossed an end this step.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct FxStep {
    pub dp: f64,
    pub wrapped: bool,
}

/// What an engaged transport hands the view each frame
/// ([`FxTimeline::feed`]): the seconds into the cycle and the direction it
/// runs, +1 or -1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FxFeed {
    pub secs: f64,
    pub dir: f64,
}

/// THE TRANSPORT of one deck's effect: its cycle and every verb on it.
#[derive(Clone, Debug, PartialEq)]
pub struct FxTimeline {
    /// The cycle in document seconds (the document's `loop_secs`, 1..=20);
    /// 0 for a document without a cycle.
    pub period: f64,
    /// The engaged position in cycle seconds: [0, period) when looping,
    /// [0, period] for Bounce and Single.
    pub pos: f64,
    /// What the strip shows this frame (the engaged position, or the
    /// untouched run time's place in the cycle).
    pub shown: f64,
    pub engaged: bool,
    /// A stored profile asked for a mode other than Forward or a sweep other
    /// than free: the pump engages on the first frame after the cue.
    pub engage_due: bool,
    /// True at cue.
    pub playing: bool,
    pub mode: FxMode,
    /// The live instant reverse; never stored.
    pub flip: bool,
    /// The Bounce travel, +1 or -1.
    pub leg: f64,
    /// Beats per sweep: 0 free, else 1, 2, 4, 8 or 16.
    pub sweep: u32,
    /// Single reached its end stop.
    pub held: bool,
    /// The hand on the jog wheel (deflection -1..1), if any.
    pub scratch: Option<f32>,
}

impl Default for FxTimeline {
    fn default() -> Self {
        FxTimeline::none()
    }
}

impl FxTimeline {
    /// A fresh transport at cue for a cycle of `period` document seconds:
    /// playing, untouched, at the start of its cycle; a stored mode or
    /// sweep makes it due to engage on the first frame. A period that is
    /// not a legal cycle gives [`FxTimeline::none`].
    pub fn new(period: f64, mode: FxMode, sweep: u32) -> FxTimeline {
        let Some(period) = loop_secs_of(period) else { return FxTimeline::none() };
        let sweep = if FX_SWEEPS.contains(&sweep) { sweep } else { 0 };
        FxTimeline {
            period,
            engage_due: mode != FxMode::Forward || sweep != 0,
            mode,
            sweep,
            ..FxTimeline::none()
        }
    }

    /// The transport of a document without a cycle: playing, Forward and
    /// free for good, never engaged, every verb refused.
    pub fn none() -> FxTimeline {
        FxTimeline {
            period: 0.0,
            pos: 0.0,
            shown: 0.0,
            engaged: false,
            engage_due: false,
            playing: true,
            mode: FxMode::Forward,
            flip: false,
            leg: 1.0,
            sweep: 0,
            held: false,
            scratch: None,
        }
    }

    /// The document declares a cycle: the deck wears the transport.
    pub fn has_cycle(&self) -> bool {
        self.period > 0.0
    }

    pub fn run(&self) -> FxRun {
        resolve(self.mode, self.flip)
    }

    /// The cycle seconds one frame moves: `drt` (the run time moved) when
    /// free, else `period / sweep` per song beat of `db`. A figure that is
    /// not a number, or negative, counts as 0.
    pub fn velocity(&self, drt: f64, db: f64) -> f64 {
        let v = if self.sweep == 0 {
            drt
        } else {
            self.period / self.sweep as f64 * db
        };
        if v.is_finite() {
            v.max(0.0)
        } else {
            0.0
        }
    }

    /// Engage at the view's current run time: the position is the run
    /// time's place in the cycle ([`cycle_secs_at`], what the view showed
    /// untouched). A no-op when already engaged or without a cycle.
    pub fn engage(&mut self, run_time: f64) {
        if self.engaged || !self.has_cycle() {
            return;
        }
        let pos = cycle_secs_at(run_time, self.period);
        self.pos = pos;
        self.shown = pos;
        self.engaged = true;
        self.engage_due = false;
        self.leg = 1.0;
        self.held = false;
    }

    /// Move the cycle by one frame: run time moved `drt` document seconds
    /// and the song `db` beats (the step law of the module docs). Nothing
    /// moves unless engaged.
    pub fn step(&mut self, drt: f64, db: f64) -> FxStep {
        if !self.engaged {
            return FxStep::default();
        }
        let l = self.period;
        let v = self.velocity(drt, db);
        if v <= 0.0 {
            return FxStep::default();
        }
        let old = self.pos;
        if let Some(s) = self.scratch {
            let dp = hand_velocity(s) * v;
            return match self.run() {
                FxRun::Loop(_) => self.move_loop(dp),
                FxRun::Bounce | FxRun::Once => {
                    self.pos = (old + dp).clamp(0.0, l);
                    self.held = self.run() == FxRun::Once && self.pos >= l;
                    FxStep { dp: self.pos - old, wrapped: false }
                }
            };
        }
        if !self.playing || self.held {
            return FxStep::default();
        }
        match self.run() {
            FxRun::Loop(sign) => self.move_loop(sign * v),
            FxRun::Bounce => {
                let (pos, leg) = bounce_fold(old, self.leg, v, l);
                self.pos = pos;
                self.leg = leg;
                FxStep { dp: pos - old, wrapped: false }
            }
            FxRun::Once => {
                let new = (old + v).min(l);
                self.pos = new;
                if new >= l {
                    self.held = true;
                }
                FxStep { dp: new - old, wrapped: false }
            }
        }
    }

    fn move_loop(&mut self, dp: f64) -> FxStep {
        let l = self.period;
        let raw = self.pos + dp;
        let wrapped = raw >= l || raw < 0.0;
        let mut pos = raw.rem_euclid(l);
        if pos >= l {
            pos = 0.0;
        }
        self.pos = pos;
        FxStep { dp, wrapped }
    }

    /// Play or pause the cycle; refused without a cycle, never engages by
    /// itself.
    pub fn set_playing(&mut self, on: bool) -> bool {
        if !self.has_cycle() {
            return false;
        }
        self.playing = on;
        true
    }

    /// The cycle back to 0 (engage first). Never changes `playing`.
    /// Refused without a cycle.
    pub fn rewind(&mut self) -> bool {
        if !self.has_cycle() {
            return false;
        }
        self.pos = 0.0;
        self.shown = 0.0;
        self.held = false;
        self.leg = 1.0;
        true
    }

    /// Jump to `fraction` of the cycle (clamped to 0..1). Refused without a
    /// cycle or not a number. Single at the end is held there.
    pub fn seek(&mut self, fraction: f64) -> bool {
        if !self.has_cycle() || !fraction.is_finite() {
            return false;
        }
        self.pos = fraction.clamp(0.0, 1.0) * self.period;
        self.shown = self.pos;
        self.held = self.run() == FxRun::Once && self.pos >= self.period;
        true
    }

    /// The instant reverse: Forward and Reverse swap, Single becomes a
    /// reverse loop, Bounce turns its current leg. Refused without a cycle.
    pub fn flip_now(&mut self) -> bool {
        if !self.has_cycle() {
            return false;
        }
        self.flip = !self.flip;
        if self.mode == FxMode::Bounce {
            self.leg = -self.leg;
        }
        self.held = false;
        true
    }

    /// A mode pick. Refused without a cycle.
    pub fn set_mode(&mut self, m: FxMode) -> bool {
        if !self.has_cycle() {
            return false;
        }
        self.mode = m;
        self.held = false;
        if m == FxMode::Bounce {
            self.leg = if self.flip { -1.0 } else { 1.0 };
        }
        true
    }

    /// A beats-per-sweep pick (0 free, or 1, 2, 4, 8, 16). Refused without
    /// a cycle or off the ladder.
    pub fn set_sweep(&mut self, n: u32) -> bool {
        if !self.has_cycle() || !FX_SWEEPS.contains(&n) {
            return false;
        }
        self.sweep = n;
        true
    }

    /// The jog wheel: 0 releases the hand (always accepted, never engages);
    /// any other deflection is refused without a cycle.
    pub fn jog(&mut self, deflection: f32) -> bool {
        if deflection == 0.0 || !deflection.is_finite() {
            self.scratch = None;
            return true;
        }
        if !self.has_cycle() {
            return false;
        }
        self.scratch = Some(deflection.clamp(-1.0, 1.0));
        true
    }

    /// The untouched strip: the view's run time folded into the cycle
    /// ([`cycle_secs_at`]). A time that is not a number leaves the strip
    /// where it is.
    pub fn show_untouched(&mut self, run_time: f64) {
        if run_time.is_finite() && self.has_cycle() {
            self.shown = cycle_secs_at(run_time, self.period);
        }
    }

    /// The strip's fraction, 0..1 (0 without a cycle).
    pub fn fraction(&self) -> f64 {
        if self.has_cycle() {
            (self.shown / self.period).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// The REV face: the Bounce leg running down, otherwise the flip;
    /// never without a cycle.
    pub fn rev_lit(&self) -> bool {
        self.has_cycle()
            && if self.run() == FxRun::Bounce {
                self.leg < 0.0
            } else {
                self.flip
            }
    }

    /// The jog wheel's motion figure: the shown position in seconds.
    pub fn motion_secs(&self) -> f32 {
        self.shown as f32
    }

    /// The position the view is shown: `pos`, kept just inside the cycle,
    /// so Single's end hold, seek(1.0) and a Bounce turn show the last
    /// moment of this cycle.
    pub fn render_pos(&self) -> f64 {
        self.pos.clamp(0.0, self.period * (1.0 - 1e-6))
    }

    /// The way the cycle runs: the hand's while the jog is held, else the
    /// loop's sign, the Bounce leg, or forward for Single.
    pub fn direction(&self) -> f64 {
        if let Some(s) = self.scratch {
            return if s < 0.0 { -1.0 } else { 1.0 };
        }
        match self.run() {
            FxRun::Loop(sign) => sign,
            FxRun::Bounce => self.leg,
            FxRun::Once => 1.0,
        }
    }

    /// ONE FRAME of an engaged transport: step by `drt` run seconds and
    /// `db` song beats (pass 0 for both while the strip is being dragged)
    /// and answer the cycle the view is shown. None while untouched.
    pub fn feed(&mut self, drt: f64, db: f64) -> Option<FxFeed> {
        if !self.engaged {
            return None;
        }
        self.step(drt, db);
        self.shown = self.pos;
        Some(FxFeed { secs: self.render_pos(), dir: self.direction() })
    }
}

/// The Bounce fold in closed form: unfold the triangle into a saw of
/// period 2L, move there, fold back. Bounded for any step.
fn bounce_fold(pos: f64, leg: f64, v: f64, l: f64) -> (f64, f64) {
    let s0 = if leg >= 0.0 { pos } else { 2.0 * l - pos };
    let s1 = (s0 + v).rem_euclid(2.0 * l);
    if s1 < l {
        (s1, 1.0)
    } else {
        ((2.0 * l - s1).clamp(0.0, l), -1.0)
    }
}

/// One sample of the song clock the pump steps the sweeps by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FxClockSample {
    /// The beat clock runs (else the house tempo on the wall clock).
    pub running: bool,
    pub beat: f64,
    /// App seconds.
    pub secs: f64,
    pub bpm: f64,
}

/// The song-beat delta between two samples: the beat difference (0..1)
/// while the clock runs, the wall step (0..0.1 s) at the house tempo while
/// it is stopped, and 0 with no previous sample, on the frame the source
/// switches, or for anything not a number.
pub fn fx_beat_delta(prev: Option<FxClockSample>, now: FxClockSample) -> f64 {
    let Some(prev) = prev else { return 0.0 };
    if prev.running != now.running {
        return 0.0;
    }
    let d = if now.running {
        (now.beat - prev.beat).clamp(0.0, 1.0)
    } else {
        (now.secs - prev.secs).clamp(0.0, 0.1) * now.bpm / 60.0
    };
    if d.is_finite() {
        d.max(0.0)
    } else {
        0.0
    }
}

/// The run time a frame moved, from the last pump's reading to this one:
/// never negative (a reload starts run time again at 0) and 0 with no
/// previous reading or anything not a number.
pub fn fx_run_delta(prev: Option<f64>, now: f64) -> f64 {
    match prev {
        Some(p) if p.is_finite() && now.is_finite() => (now - p).max(0.0),
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 6-second cycle, engaged at run time 0.
    fn engaged(mode: FxMode, sweep: u32) -> FxTimeline {
        let mut t = FxTimeline::new(6.0, mode, sweep);
        t.engage(0.0);
        t
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn loop_secs_takes_one_to_twenty_seconds_only() {
        assert_eq!(loop_secs_of(1.0), Some(1.0));
        assert_eq!(loop_secs_of(6.2832), Some(6.2832));
        assert_eq!(loop_secs_of(20.0), Some(20.0));
        for bad in [0.0, 0.99, 20.01, 60.0, -3.0, f64::NAN, f64::INFINITY] {
            assert_eq!(loop_secs_of(bad), None, "{bad}");
        }
        let t = FxTimeline::new(0.5, FxMode::Bounce, 8);
        assert!(!t.has_cycle());
        assert_eq!(t, FxTimeline::none(), "no cycle: the bare transport");
        assert_eq!(FxTimeline::default(), FxTimeline::none());
    }

    #[test]
    fn untouched_the_cycle_is_run_time_folded() {
        assert_eq!(cycle_secs_at(0.0, 6.0), 0.0);
        assert_eq!(cycle_secs_at(7.5, 6.0), 1.5);
        assert_eq!(cycle_secs_at(12.0, 6.0), 0.0, "a whole cycle is its start");
        assert_eq!(cycle_secs_at(-0.5, 6.0), 5.5);
        assert_eq!(cycle_secs_at(3.0, 0.0), 0.0);
        assert_eq!(cycle_secs_at(f64::NAN, 6.0), 0.0);
        let mut t = FxTimeline::new(6.0, FxMode::Forward, 0);
        t.show_untouched(20.0);
        assert_eq!(t.shown, 2.0);
        assert!(close(t.fraction(), 2.0 / 6.0));
        t.show_untouched(f64::NAN);
        assert_eq!(t.shown, 2.0, "not a number leaves it");
        assert_eq!(t.motion_secs(), 2.0);
        let untouched = t.clone();
        assert_eq!(t.step(0.5, 1.0), FxStep::default());
        assert_eq!(t.feed(0.5, 1.0), None);
        assert_eq!(t, untouched, "untouched, stepping moves nothing");
    }

    /// Engaging takes the position from the run time (its place in the
    /// cycle, what the untouched view showed): nothing jumps.
    #[test]
    fn engage_is_continuous() {
        let mut t = FxTimeline::new(6.0, FxMode::Forward, 0);
        t.show_untouched(21.0);
        let shown = t.shown;
        t.engage(21.0);
        assert_eq!((t.pos, t.shown), (3.0, shown));
        assert_eq!(t.feed(0.0, 0.0), Some(FxFeed { secs: 3.0, dir: 1.0 }));
        let once = t.clone();
        t.engage(5.0);
        assert_eq!(t, once, "engaging twice is a no-op");
        // Engaged and free, the cycle keeps the run time's pace: it still
        // equals run time folded.
        let mut run = 21.0;
        for _ in 0..600 {
            run += 1.0 / 60.0;
            let f = t.feed(1.0 / 60.0, 0.03).unwrap();
            let d = (t.pos - cycle_secs_at(run, 6.0)).abs();
            assert!(d.min(6.0 - d) < 1e-9, "{} against {run}", t.pos);
            assert!((f.secs - t.pos).abs() < 1e-5, "the view is shown the position");
        }
    }

    #[test]
    fn a_transport_without_a_cycle_refuses_everything() {
        let mut t = FxTimeline::none();
        assert!(!t.has_cycle() && t.playing && !t.engage_due);
        let fresh = t.clone();
        t.engage(9.0);
        t.show_untouched(9.0);
        assert!(!t.set_playing(false));
        assert!(!t.rewind());
        assert!(!t.seek(0.25));
        assert!(!t.flip_now());
        assert!(!t.set_mode(FxMode::Bounce));
        assert!(!t.set_sweep(8));
        assert!(!t.jog(-0.5));
        assert_eq!(t.step(1.0, 1.0), FxStep::default());
        assert_eq!(t.feed(1.0, 1.0), None);
        assert_eq!(t, fresh, "nothing moved");
        assert!(t.jog(0.0));
        assert!(!t.rev_lit());
        assert_eq!(t.fraction(), 0.0);
    }

    #[test]
    fn forward_loop_wraps_and_reports() {
        let mut t = engaged(FxMode::Forward, 0);
        t.pos = 5.5;
        let st = t.step(1.0, 0.0);
        assert!(close(t.pos, 0.5) && st.wrapped && st.dp == 1.0);
        let st = t.step(1.0, 0.0);
        assert!(!st.wrapped && close(t.pos, 1.5));
    }

    #[test]
    fn reverse_loop_runs_down_and_wraps() {
        let mut t = engaged(FxMode::Reverse, 0);
        t.pos = 2.0;
        let st = t.step(1.0, 0.0);
        assert!(close(t.pos, 1.0) && !st.wrapped && st.dp == -1.0);
        t.step(0.5, 0.0);
        let st = t.step(1.0, 0.0);
        assert!(st.wrapped && close(t.pos, 5.5));
        assert_eq!(t.direction(), -1.0);
    }

    #[test]
    fn bounce_reflects_at_both_ends() {
        let mut t = engaged(FxMode::Bounce, 0);
        t.pos = 5.5;
        let st = t.step(1.0, 0.0);
        assert!(close(t.pos, 5.5), "folded at the end: {}", t.pos);
        assert!(t.leg == -1.0 && !st.wrapped && t.rev_lit() && t.direction() == -1.0);
        for _ in 0..5 {
            t.step(1.0, 0.0);
            assert!((0.0..=6.0).contains(&t.pos));
        }
        assert!(close(t.pos, 0.5));
        t.step(1.0, 0.0);
        assert!(close(t.pos, 0.5), "folded at 0: {}", t.pos);
        assert!(t.leg == 1.0 && !t.rev_lit());
    }

    #[test]
    fn bounce_fold_stays_bounded_for_huge_steps() {
        for v in [1.0, 0.999, 0.37, 256.0, 1e6] {
            let (p, leg) = bounce_fold(0.3, 1.0, v, 1.0);
            assert!((0.0..=1.0).contains(&p), "{p}");
            assert!(leg == 1.0 || leg == -1.0);
        }
        assert_eq!(bounce_fold(0.25, 1.0, 256.0, 1.0), (0.25, 1.0));
        assert_eq!(bounce_fold(0.25, -1.0, 2.0, 1.0), (0.25, -1.0));
    }

    #[test]
    fn single_plays_once_and_holds_at_end() {
        let mut t = engaged(FxMode::Single, 0);
        t.pos = 5.0;
        let st = t.step(1.5, 0.0);
        assert_eq!((t.pos, t.held, st.dp), (6.0, true, 1.0));
        let still = t.clone();
        assert_eq!(t.step(1.0, 0.0), FxStep::default());
        assert_eq!(t, still);
        assert!(t.render_pos() < 6.0 && t.render_pos() > 5.99, "the last moment of the cycle");
        assert!(t.rewind());
        assert!(!t.held && t.pos == 0.0);
        t.step(1.0, 0.0);
        assert!(close(t.pos, 1.0));
    }

    #[test]
    fn flip_resolution_mirrors_the_clip() {
        use FxMode::*;
        assert_eq!(resolve(Forward, false), FxRun::Loop(1.0));
        assert_eq!(resolve(Forward, true), FxRun::Loop(-1.0));
        assert_eq!(resolve(Reverse, false), FxRun::Loop(-1.0));
        assert_eq!(resolve(Reverse, true), FxRun::Loop(1.0));
        assert_eq!(resolve(Bounce, false), FxRun::Bounce);
        assert_eq!(resolve(Bounce, true), FxRun::Bounce);
        assert_eq!(resolve(Single, false), FxRun::Once);
        assert_eq!(resolve(Single, true), FxRun::Loop(-1.0));
        let mut t = engaged(Bounce, 0);
        t.pos = 4.0;
        assert!(t.flip_now());
        assert_eq!(t.leg, -1.0);
        t.step(1.0, 0.0);
        assert!(close(t.pos, 3.0));
        let mut s = engaged(Single, 0);
        s.pos = 6.0;
        s.held = true;
        s.flip_now();
        assert!(!s.held);
        s.step(1.0, 0.0);
        assert!(close(s.pos, 5.0));
    }

    /// A sweep of N beats crosses the whole cycle in N song beats, whatever
    /// the run time did.
    #[test]
    fn sweep_spans_cycle_in_n_beats() {
        for n in [1u32, 2, 4, 8, 16] {
            let mut t = engaged(FxMode::Forward, n);
            let mut wraps = 0;
            for _ in 0..(n * 4) {
                if t.step(123.0, 0.25).wrapped {
                    wraps += 1;
                }
            }
            assert_eq!(wraps, 1, "sweep {n}");
            assert!(t.pos.abs() < 1e-9 || (6.0 - t.pos).abs() < 1e-9, "sweep {n}: {}", t.pos);
        }
    }

    #[test]
    fn free_sweep_keeps_the_run_time_pace() {
        let mut t = engaged(FxMode::Forward, 0);
        for _ in 0..3 {
            t.step(1.0, 7.0);
        }
        assert_eq!(t.pos, 3.0);
        assert_eq!(t.velocity(0.25, 9.0), 0.25);
        for bad in [-1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(t.velocity(bad, 0.0), 0.0);
        }
    }

    #[test]
    fn pause_holds_the_cycle() {
        let mut t = engaged(FxMode::Forward, 0);
        t.step(1.0, 0.0);
        t.set_playing(false);
        let at = t.feed(1.0, 1.0).unwrap();
        for _ in 0..10 {
            assert_eq!(t.feed(1.0, 1.0).unwrap(), at);
        }
        assert_eq!(t.pos, 1.0);
    }

    #[test]
    fn seek_is_exact_and_clamped() {
        let mut t = engaged(FxMode::Forward, 0);
        assert!(t.seek(0.25));
        assert_eq!(t.feed(0.0, 0.0).unwrap().secs, 1.5);
        assert!(t.seek(-1.0));
        assert_eq!(t.pos, 0.0);
        assert!(t.seek(2.0));
        assert_eq!(t.pos, 6.0);
        assert!(!t.held, "a loop is never held");
        assert!(!t.seek(f64::NAN));
        let mut s = engaged(FxMode::Single, 0);
        s.seek(1.0);
        assert!(s.held);
        s.seek(0.5);
        assert!(!s.held);
    }

    #[test]
    fn rewind_restarts_the_cycle_at_zero() {
        let mut t = engaged(FxMode::Bounce, 0);
        t.pos = 4.0;
        t.leg = -1.0;
        t.set_playing(false);
        assert!(t.rewind());
        assert_eq!((t.pos, t.leg, t.playing), (0.0, 1.0, false));
    }

    #[test]
    fn jog_moves_even_when_paused() {
        let mut t = engaged(FxMode::Forward, 4);
        t.pos = 3.0;
        t.set_playing(false);
        assert!(t.jog(0.7));
        let st = t.step(0.0, 0.5);
        let v = 6.0 / 4.0 * 0.5;
        assert!(close(st.dp, hand_velocity(0.7) * v));
        t.jog(-1.0);
        assert!(t.step(0.0, 0.5).dp < 0.0);
        assert_eq!(t.direction(), -1.0);
    }

    #[test]
    fn jog_zero_releases_without_engaging() {
        let mut t = FxTimeline::new(6.0, FxMode::Forward, 0);
        assert!(t.jog(0.0));
        assert!(!t.engaged && t.scratch.is_none());
        t.jog(0.3);
        assert_eq!(t.scratch, Some(0.3));
        t.jog(0.0);
        assert_eq!(t.scratch, None);
    }

    #[test]
    fn jog_in_loop_wraps_in_bounce_clamps() {
        let mut t = engaged(FxMode::Forward, 0);
        t.pos = 5.8;
        t.jog(1.0);
        assert!(t.step(0.5, 0.0).wrapped);
        assert!(close(t.pos, 0.8));
        let mut b = engaged(FxMode::Bounce, 0);
        b.pos = 5.8;
        b.jog(1.0);
        let st = b.step(0.5, 0.0);
        assert_eq!(b.pos, 6.0);
        assert!(!st.wrapped && close(st.dp, 0.2));
        b.jog(-1.0);
        b.pos = 0.1;
        b.step(0.5, 0.0);
        assert_eq!(b.pos, 0.0);
    }

    #[test]
    fn rev_lit_tracks_bounce_leg_else_flip() {
        let mut t = engaged(FxMode::Forward, 0);
        assert!(!t.rev_lit());
        t.flip_now();
        assert!(t.rev_lit());
        t.set_mode(FxMode::Bounce);
        assert_eq!(t.leg, -1.0, "a flipped bounce starts down");
        assert!(t.rev_lit());
        t.flip_now();
        assert!(!t.rev_lit());
    }

    #[test]
    fn profile_mode_engages_on_first_frame() {
        assert!(FxTimeline::new(6.0, FxMode::Bounce, 0).engage_due);
        assert!(FxTimeline::new(6.0, FxMode::Forward, 8).engage_due);
        assert!(!FxTimeline::new(6.0, FxMode::Forward, 0).engage_due);
        assert_eq!(FxTimeline::new(6.0, FxMode::Forward, 3).sweep, 0, "off the ladder is free");
        let mut t = FxTimeline::new(6.0, FxMode::Bounce, 0);
        t.engage(1.0);
        assert!(!t.engage_due);
    }

    #[test]
    fn mode_and_sweep_words_round_trip() {
        for i in 0..4 {
            let m = FxMode::from_index(i);
            assert_eq!(m.index(), i);
            assert_eq!(FxMode::from_word(m.word()), Some(m));
        }
        assert_eq!(FxMode::from_index(9), FxMode::Single);
        assert_eq!(FxMode::from_word("sideways"), None);
        for n in FX_SWEEPS {
            assert_eq!(sweep_from_word(&sweep_word(n)), Some(n));
        }
        assert_eq!(sweep_from_word("3"), None);
        assert_eq!(sweep_from_word("0"), None);
        assert_eq!(sweep_from_word("x"), None);
    }

    #[test]
    fn hand_curve_matches_the_platter() {
        assert!((hand_velocity(0.0) - 0.02).abs() < 1e-6);
        assert!((hand_velocity(0.7) - 1.0).abs() < 1e-6);
        assert!((hand_velocity(1.0) - 2.0).abs() < 1e-6);
        assert!((hand_velocity(-0.7) + 1.0).abs() < 1e-6);
        // The console's platter law at the same deflections (the platter
        // lives in the app, which this library does not link): a square
        // curve to 1x at 0.7 floored at 0.02, then linear to 2x at the rim.
        let platter = |d: f32| {
            let t = d.abs() as f64;
            let mag = if t <= 0.7 { ((t / 0.7) * (t / 0.7)).max(0.02) } else { 1.0 + (t - 0.7) / 0.3 };
            if d < 0.0 { -mag } else { mag }
        };
        for d in [-1.0f32, -0.5, -0.1, 0.0, 0.2, 0.69, 0.71, 1.0] {
            assert_eq!(hand_velocity(d), platter(d));
        }
    }

    #[test]
    fn run_delta_never_runs_backwards() {
        assert_eq!(fx_run_delta(None, 3.0), 0.0);
        assert_eq!(fx_run_delta(Some(3.0), 3.25), 0.25);
        assert_eq!(fx_run_delta(Some(3.0), 0.0), 0.0, "a reload");
        assert_eq!(fx_run_delta(Some(f64::NAN), 1.0), 0.0);
        assert_eq!(fx_run_delta(Some(1.0), f64::INFINITY), 0.0);
    }

    #[test]
    fn beat_delta_running() {
        let a = FxClockSample { running: true, beat: 10.0, secs: 1.0, bpm: 120.0 };
        let b = FxClockSample { beat: 10.25, secs: 1.125, ..a };
        assert_eq!(fx_beat_delta(Some(a), b), 0.25);
        assert_eq!(fx_beat_delta(Some(b), a), 0.0, "a clock that jumped back moves nothing");
        let c = FxClockSample { beat: 30.0, ..a };
        assert_eq!(fx_beat_delta(Some(a), c), 1.0, "clamped to one beat");
    }

    #[test]
    fn beat_delta_free_floor_uses_wall_dt() {
        let a = FxClockSample { running: false, beat: 0.0, secs: 1.0, bpm: 120.0 };
        let b = FxClockSample { secs: 1.05, ..a };
        assert!(close(fx_beat_delta(Some(a), b), 0.1));
        let c = FxClockSample { secs: 3.0, ..a };
        assert!(close(fx_beat_delta(Some(a), c), 0.2), "a stall counts 0.1 s at most");
    }

    #[test]
    fn beat_delta_zero_on_source_switch_or_without_previous() {
        let a = FxClockSample { running: false, beat: 0.0, secs: 1.0, bpm: 120.0 };
        let b = FxClockSample { running: true, beat: 5.0, secs: 1.02, bpm: 128.0 };
        assert_eq!(fx_beat_delta(Some(a), b), 0.0);
        assert_eq!(fx_beat_delta(Some(b), a), 0.0);
        assert_eq!(fx_beat_delta(None, b), 0.0);
        let n = FxClockSample { beat: f64::NAN, ..b };
        assert_eq!(fx_beat_delta(Some(b), n), 0.0);
    }
}
