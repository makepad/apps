//! What makes the duck look alive between the things it is asked for: it breathes, glances around, and
//! minds being picked up or tumbling over.
use super::gaze::{look, Head};
use super::{CompanionInputs, Cue};
use crate::daemon::emotion::{Blender, Gesture};
use crate::link::SkillRequest;
use crate::types::{Emotion, EMOTIONS};
use std::f32::consts::TAU;

/// How long the duck lies before it asks its legs to get up, s: the robot may do so by itself.
const LIES_S: f32 = 1.5;
/// How long it wiggles in a hand, s.
const WIGGLE_S: f32 = 2.6;
/// How fast one movement fades into another, share a second.
const EASE: f32 = 2.5;

/// Moves a share towards 0 or 1.
pub fn ease(share: &mut f32, on: bool, seconds: f32) {
    let to = if on { 1. } else { 0. };
    *share += (to - *share).clamp(-EASE * seconds, EASE * seconds);
}

/// What the body itself wants said or done.
#[derive(Clone, Copy, Debug, Default)]
pub struct Reaction {
    pub cue: Option<Cue>,
    pub skill: Option<SkillRequest>,
}

#[derive(Clone, Copy, Debug)]
pub struct MicroLife {
    blender: Blender,
    /// Xorshift state: the same duck lives the same life in every test.
    dice: u32,
    glance: Head,
    glance_in: f32,
    time: f32,
    breath: f32,
    held: bool,
    held_s: f32,
    wiggle: f32,
    fell: bool,
    lies_s: f32,
    asked_up: bool,
    /// Until it next moves its beak by itself, s; below 0 it does.
    mumbles_in: f32,
}

impl Default for MicroLife {
    fn default() -> Self {
        Self {
            blender: Blender::default(), dice: 0x2545_f491, glance: [0.; 4], glance_in: 0., time: 0., breath: 0.,
            held: false, held_s: 0., wiggle: 0., fell: false, lies_s: 0., asked_up: false, mumbles_in: 6.,
        }
    }
}

impl MicroLife {
    /// From -1 to 1.
    fn roll_dice(&mut self) -> f32 {
        self.dice ^= self.dice << 13;
        self.dice ^= self.dice >> 17;
        self.dice ^= self.dice << 5;
        self.dice as f32 / u32::MAX as f32 * 2. - 1.
    }

    /// Notices hands and falls. Call it once a step.
    pub fn react(&mut self, i: &CompanionInputs, seconds: f32) -> Reaction {
        let mut out = Reaction::default();
        if i.in_hand && !self.held {
            (self.held_s, out.cue) = (0., Some(Cue::PickedUp));
        }
        self.held = i.in_hand;
        self.held_s += seconds;
        ease(&mut self.wiggle, i.in_hand && self.held_s < WIGGLE_S, 2. * seconds);
        if i.fallen {
            self.fell = true;
            // In a hand, or while its legs already try, there is nothing to ask for.
            self.lies_s = if i.in_hand || i.rising { 0. } else { self.lies_s + seconds };
            if self.lies_s > LIES_S && i.can_rise && !self.asked_up {
                (self.asked_up, out.skill) = (true, Some(SkillRequest::StandUp));
            }
        } else if self.fell && i.balancing && !i.rising {
            (self.fell, self.lies_s, self.asked_up) = (false, 0., false);
            out.cue = Some(Cue::Recovered);
        }
        out
    }

    /// Something happens that the duck shows by itself.
    pub fn is_stirred(&self) -> bool {
        self.held || self.fell || self.wiggle > 0.
    }

    /// Where it glances with nothing to look at: somewhere else every few seconds, often straight ahead.
    pub fn glance(&mut self, seconds: f32) -> Head {
        self.glance_in -= seconds;
        if self.glance_in <= 0. {
            self.glance_in = 3.2 + 1.6 * self.roll_dice();
            let home = self.roll_dice() < -0.3;
            let (yaw, down, roll) = (0.55 * self.roll_dice(), 0.05 + 0.22 * self.roll_dice(), 0.14 * self.roll_dice());
            self.glance = if home { [0.; 4] } else { look(yaw, down, roll) };
        }
        self.glance
    }

    /// Now and then it opens its beak a little, twice, with nothing to say.
    pub fn mumble(&mut self, seconds: f32) -> f32 {
        const LASTS_S: f32 = 0.5;
        self.mumbles_in -= seconds;
        if self.mumbles_in < -LASTS_S {
            self.mumbles_in = 14. + 8. * self.roll_dice();
        }
        if self.mumbles_in < 0. { 0.18 * (self.mumbles_in / LASTS_S * TAU).sin().abs() } else { 0. }
    }

    /// Breathing: height (m), roll and pitch (rad). Not while the legs have other work.
    pub fn breathe(&mut self, calm: bool, seconds: f32) -> [f32; 3] {
        self.time += seconds;
        ease(&mut self.breath, calm, seconds);
        let wave = |hz: f32| (self.time * hz * TAU).sin();
        // Not quite in step, so that it never looks like a machine.
        [self.breath * (0.0022 * wave(0.28) - 0.0022), self.breath * 0.008 * wave(0.09), self.breath * 0.012 * wave(0.28)]
    }

    /// The happy wiggle in a hand, laid over the head's pose.
    pub fn wiggle(&self) -> Head {
        let wave = |hz: f32| self.wiggle * (self.held_s * hz * TAU).sin();
        [0., 0.05 * wave(1.1), 0.16 * wave(1.1), 0.2 * wave(2.2)]
    }

    /// Feelings glide into each other. The weights are in [`Self::feelings`].
    pub fn feel(&mut self, emotion: Emotion, seconds: f32) -> Gesture {
        self.blender.express(emotion);
        self.blender.tick(seconds)
    }

    pub fn feelings(&self) -> [f32; EMOTIONS] {
        self.blender.weights
    }
}
