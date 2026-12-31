//! The animatronics: every emotion is a small loop of head and beak movement with a weight. The
//! weights glide, the loops add up, and the sum lies over whatever the operator asks of the head.
use crate::types::{Emotion, EMOTIONS};
use std::f32::consts::TAU;

/// Offsets for the head (rad), the beak (0 to 1) and how far the knees give (rad).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Gesture {
    pub neck: f32,
    pub pitch: f32,
    pub yaw: f32,
    pub roll: f32,
    pub beak: f32,
    pub crouch: f32,
}

/// An asked-for emotion fades back to neutral after this long.
const HOLD_S: f32 = 5.;
/// Weight a second.
const GLIDE: f32 = 2.5;

#[derive(Clone, Copy, Debug)]
pub struct Blender {
    pub weights: [f32; EMOTIONS],
    wanted: Emotion,
    left_s: f32,
    time_s: f32,
}

impl Default for Blender {
    fn default() -> Self {
        let mut weights = [0.; EMOTIONS];
        weights[Emotion::Neutral as usize] = 1.;
        Self { weights, wanted: Emotion::Neutral, left_s: 0., time_s: 0. }
    }
}

/// An emotion's loop at time `t`, at full weight.
fn gesture(emotion: Emotion, t: f32) -> Gesture {
    let wave = |hz: f32| (t * hz * TAU).sin();
    let none = Gesture::default();
    match emotion {
        // Breathing, and small glances whose periods never line up.
        Emotion::Neutral => Gesture { pitch: 0.02 * wave(0.25), yaw: 0.05 * wave(0.071) * wave(0.17), roll: 0.015 * wave(0.11), ..none },
        Emotion::Happy => Gesture { pitch: -0.12 + 0.08 * wave(1.8), roll: 0.14 * wave(0.9), beak: 0.25 * wave(1.8).max(0.), ..none },
        Emotion::Curious => Gesture { neck: 0.12, pitch: 0.1, yaw: 0.28 * wave(0.22), roll: 0.22, ..none },
        Emotion::Alert => Gesture { neck: -0.08, pitch: -0.18, yaw: 0.35 * (2.5 * wave(0.45)).clamp(-1., 1.), ..none },
        Emotion::Sleepy => Gesture { neck: 0.15, pitch: 0.32 + 0.06 * wave(0.2), beak: 0.5 * (wave(0.1) - 0.8).max(0.) * 5., crouch: 0.2, ..none },
        Emotion::Excited => Gesture { pitch: 0.14 * wave(2.6), yaw: 0.18 * wave(1.3), beak: 0.5 * wave(2.6).max(0.), ..none },
        Emotion::HeadTilt => Gesture { pitch: 0.04, roll: 0.38, ..none },
        Emotion::Celebrate => Gesture { pitch: -0.25 + 0.1 * wave(2.), yaw: 0.4 * wave(1.), roll: 0.2 * wave(2.), beak: 0.6 * wave(3.).max(0.), crouch: 0.08 * wave(1.).max(0.), ..none },
    }
}

impl Blender {
    pub fn express(&mut self, emotion: Emotion) {
        (self.wanted, self.left_s) = (emotion, HOLD_S);
    }

    /// Moves the weights on and adds the loops up.
    pub fn tick(&mut self, seconds: f32) -> Gesture {
        self.time_s += seconds;
        self.left_s -= seconds;
        if self.left_s <= 0. {
            self.wanted = Emotion::Neutral;
        }
        let mut sum = 0.;
        for (weight, emotion) in self.weights.iter_mut().zip(Emotion::ALL) {
            let target = if emotion == self.wanted { 1. } else { 0. };
            *weight += (target - *weight).clamp(-GLIDE * seconds, GLIDE * seconds);
            sum += *weight;
        }
        let mut out = Gesture::default();
        for (weight, emotion) in self.weights.iter().zip(Emotion::ALL).filter(|(weight, _)| **weight > 0.) {
            let (share, g) = (weight / sum, gesture(emotion, self.time_s));
            out.neck += share * g.neck;
            out.pitch += share * g.pitch;
            out.yaw += share * g.yaw;
            out.roll += share * g.roll;
            out.beak += share * g.beak;
            out.crouch += share * g.crouch;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emotions_glide_in_and_fade_out_without_a_jump() {
        let mut blender = Blender::default();
        let mut last = blender.tick(0.02);
        for (emotion, next) in Emotion::ALL.into_iter().zip(Emotion::ALL.into_iter().cycle().skip(3)) {
            for now in [emotion, next] {
                blender.express(now);
                for _ in 0..60 {
                    let g = blender.tick(0.02);
                    for (now, before) in [(g.neck, last.neck), (g.pitch, last.pitch), (g.yaw, last.yaw), (g.roll, last.roll), (g.crouch, last.crouch)] {
                        assert!((now - before).abs() < 0.08, "{emotion:?}: {before} to {now}");
                        assert!(now.abs() < 0.55);
                    }
                    assert!((0. ..=1.).contains(&g.beak));
                    last = g;
                }
                assert_eq!(blender.weights[now as usize], 1.);
                assert_eq!(blender.weights.iter().sum::<f32>(), 1.);
            }
        }
        (0..400).for_each(|_| _ = blender.tick(0.02));
        assert_eq!(blender.weights[Emotion::Neutral as usize], 1., "back to neutral by itself");
    }
}
