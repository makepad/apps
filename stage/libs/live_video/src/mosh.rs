//! The datamosh transition as a crossfader unit: a `makepad-datamosh`
//! engine between deck A and deck B, played by the crossfader the way a VJ
//! mixer's is.
//!
//! - The transition follows the fader at its own pace (a full travel takes
//!   [`FULL_TRAVEL_SECS`]), so a flick plays a whole cut, a slow hand plays
//!   it slowly, and an AUTOWIPE ramp is followed as it goes.
//! - The fader scrubs the drift: it plays as far as the fader travels and
//!   stands still when it does, and the incoming deck carries the reverse
//!   of the drift still to go, so it lands on its own framing.
//! - Turning the fader round mid-way carries on from what is on screen and
//!   repairs toward the deck it now heads for.
//! - At an end the unit passes that deck through, its motion history warm
//!   for the next cut.

use makepad_datamosh::{
    Datamosh, DriftMode, MoshMode, MoshParams, TransitionEase, TransitionMotion, TransitionParams,
    TransitionPhase, TransitionTiming,
};
use makepad_widgets::*;

/// The bundled transition whose name runs this engine in a
/// `FrameTransition`; its document is the stand-in everywhere else.
pub const DATAMOSH_TRANSITION: &str = "139_trans_datamosh";

/// Seconds a full crossfader travel takes the transition.
const FULL_TRAVEL_SECS: f32 = 1.0;
/// The decks' nominal frame rate: the drift's pace.
const PACE_FPS: f32 = 60.0;
/// Slots on the DRIFT dial: none, five patterns each way round, random.
const RANDOM_SLOT: usize = 1 + 2 * DriftMode::PATTERNS.len();

/// What the card sets, already resolved to values (a dial left unset takes
/// the document's default, the constants here).
#[derive(Clone, Copy, Debug)]
pub(crate) struct MoshDials {
    /// P1, DRIFT: a VJ mixer's slot, none at 0, then each pattern forwards
    /// and reversed, random at the top.
    pub drift: f32,
    /// P2, AMOUNT: the drift's strength, 0..1 of 8 px a step.
    pub amount: f32,
    /// P3, DIRTY: codec damage and the incoming deck's residual, and how
    /// soon the repair starts (the pure-mosh hold is 1 - dirty).
    pub dirty: f32,
    /// SPEED 0..4: the block size, 1 px at 1 up to 64 px at 4.
    pub speed: f32,
    /// The crossfader, 0 deck A .. 1 deck B.
    pub mix: f32,
}

impl MoshDials {
    pub const DRIFT: f32 = 0.636;
    pub const AMOUNT: f32 = 0.375;
    pub const DIRTY: f32 = 0.1;
}

impl Default for MoshDials {
    fn default() -> Self {
        Self {
            drift: Self::DRIFT,
            amount: Self::AMOUNT,
            dirty: Self::DIRTY,
            speed: 1.0,
            mix: 0.0,
        }
    }
}

/// One run of the fader: where it started and the end it heads for.
#[derive(Clone, Copy)]
struct Leg {
    from: f32,
    end: f32,
    /// 1 playing the drift forward (away from the resting deck), -1 back.
    drift_sign: f32,
    /// Started from a mosh already on screen: repairs from the start.
    turned: bool,
}

pub(crate) struct MoshUnit {
    pub mosh: Datamosh,
    dials: MoshDials,
    /// Where the transition is, 0..1: it glides toward the fader.
    fader: f32,
    /// The end (0 or 1) whose deck rests on screen.
    rest: f32,
    leg: Option<Leg>,
    /// Travel since the decoder last stepped, in frames at the pace.
    drift_scrub: f32,
    /// The motion deck's frame stamp at the last step.
    stamp: Option<u64>,
    last_time: Option<f64>,
    started: bool,
    random: Option<(DriftMode, f32)>,
    rng: u32,
}

impl MoshUnit {
    pub fn new(mosh: Datamosh) -> Self {
        Self {
            mosh,
            dials: MoshDials::default(),
            fader: 0.0,
            rest: 0.0,
            leg: None,
            drift_scrub: 0.0,
            stamp: None,
            last_time: None,
            started: false,
            random: None,
            rng: 0x2545_f491,
        }
    }

    pub fn set_dials(&mut self, dials: MoshDials) {
        let slot = |drift: f32| (drift.clamp(0.0, 1.0) * RANDOM_SLOT as f32).round() as usize;
        // Random picks when the dial arrives at the top.
        if slot(dials.drift) == RANDOM_SLOT && slot(self.dials.drift) != RANDOM_SLOT {
            self.roll();
        }
        self.dials = dials;
    }

    fn slot_drift(slot: usize) -> (DriftMode, f32) {
        match slot {
            0 => (DriftMode::None, 0.0),
            n => {
                let pattern = DriftMode::PATTERNS[((n - 1) / 2).min(DriftMode::PATTERNS.len() - 1)];
                (pattern, if n % 2 == 1 { 1.0 } else { -1.0 })
            }
        }
    }

    fn roll(&mut self) {
        let mut x = self.rng ^ (Cx::monotonic_now() * 1000.0) as u32;
        loop {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            let pick = Self::slot_drift(x as usize % RANDOM_SLOT);
            if Some(pick) != self.random {
                self.random = Some(pick);
                break;
            }
        }
        self.rng = x;
    }

    fn params(&self) -> MoshParams {
        let slot = (self.dials.drift.clamp(0.0, 1.0) * RANDOM_SLOT as f32).round() as usize;
        let (drift_mode, sign) = if slot == RANDOM_SLOT {
            self.random.unwrap_or((DriftMode::None, 0.0))
        } else {
            Self::slot_drift(slot)
        };
        let leg_sign = self.leg.map_or(1.0, |leg| leg.drift_sign);
        MoshParams {
            mode: MoshMode::Decode,
            block_size: 4f32.powf(self.dials.speed.clamp(1.0, 4.0) - 1.0).round(),
            drift: self.dials.amount.clamp(0.0, 1.0) * 8.0 * sign * leg_sign,
            drift_mode,
            entropy: self.dials.dirty.clamp(0.0, 1.0),
            ..MoshParams::default()
        }
    }

    fn transition(&self) -> TransitionParams {
        let dirty = self.dials.dirty.clamp(0.0, 1.0);
        let turned = self.leg.is_some_and(|leg| leg.turned);
        TransitionParams {
            hold: if turned { 0.0 } else { (1.0 - dirty).min(0.9) },
            refresh_peak: 0.3,
            residual: dirty,
            fade_out: 0.58,
            motion: TransitionMotion::Incoming,
            follow_drift: true,
            ease: TransitionEase::Linear,
        }
    }

    /// One display frame: glide, legs, then drive and render the engine
    /// over `decks` (A, B) with their frame stamps.
    pub fn render(&mut self, cx: &mut Cx2d, decks: [&Texture; 2], stamps: [Option<u64>; 2], size: (u32, u32)) {
        let now = Cx::monotonic_now();
        let dt = self.last_time.map_or(0.0, |last| (now - last).clamp(0.0, 0.1)) as f32;
        self.last_time = Some(now);
        let target = self.dials.mix.clamp(0.0, 1.0);
        if !self.started {
            // A unit made mid-way starts from the nearer end and glides.
            self.started = true;
            self.rest = if target >= 0.5 { 1.0 } else { 0.0 };
            self.fader = self.rest;
        }
        let pace = dt / FULL_TRAVEL_SECS;
        let delta = (target - self.fader).clamp(-pace, pace);
        self.fader += delta;
        let pace_frames = FULL_TRAVEL_SECS * PACE_FPS;
        self.drift_scrub += delta.abs() * pace_frames;

        match self.leg {
            None if (self.fader - self.rest).abs() > 1e-4 => {
                self.leg = Some(Leg {
                    from: self.rest,
                    end: 1.0 - self.rest,
                    drift_sign: 1.0,
                    turned: false,
                });
            }
            Some(leg) if target != self.fader && (target - self.fader).signum() != (leg.end - leg.from).signum() => {
                // Turned round: a new leg from exactly what is on screen to
                // the other deck, over the travel that is left.
                let end = 1.0 - leg.end;
                self.leg = Some(Leg {
                    from: self.fader,
                    end,
                    drift_sign: if end == self.rest { -1.0 } else { 1.0 },
                    turned: true,
                });
                self.drift_scrub = 0.0;
                self.mosh.keyframe_from_output();
            }
            _ => {}
        }

        self.mosh.set_params(self.params());
        let transition = self.transition();
        let deck = |end: f32| if end >= 0.5 { 1 } else { 0 };
        match self.leg {
            Some(leg) => {
                let to = deck(leg.end);
                let advanced = stamps[to].is_none_or(|stamp| self.stamp != Some(stamp));
                self.stamp = stamps[to];
                let timing = TransitionTiming {
                    // Along the leg; never 0, which would key the outgoing
                    // deck over a leg that starts from the screen.
                    progress: ((self.fader - leg.from) / (leg.end - leg.from)).clamp(1e-4, 1.0),
                    steps_left: (leg.end - self.fader).abs() * pace_frames,
                    frames: advanced as u32,
                    drift_frames: if advanced { std::mem::take(&mut self.drift_scrub) } else { 0.0 },
                };
                let phase = self.mosh.drive_transition(decks[1 - to], decks[to], &transition, timing);
                if phase == TransitionPhase::After {
                    self.rest = leg.end;
                    self.leg = None;
                }
            }
            None => {
                // Resting: the deck clean, the motion history following the
                // deck that would come in.
                let (from, to) = (deck(self.rest), 1 - deck(self.rest));
                let advanced = stamps[to].is_none_or(|stamp| self.stamp != Some(stamp));
                self.stamp = stamps[to];
                self.drift_scrub = 0.0;
                self.mosh.drive_transition(decks[from], decks[to], &transition, TransitionTiming::timed(0.0, 0.0, advanced as u32));
            }
        }
        self.mosh.set_frame_size(size.0 as usize, size.1 as usize);
        self.mosh.render(cx);
    }

    pub fn output_texture(&self) -> Option<Texture> {
        self.mosh.output_texture()
    }

    pub fn pass_span(&self) -> Option<(DrawPassId, DrawPassId)> {
        self.mosh.pass_span()
    }
}
