//! Audio-reactive envelopes: smoothed 0..1 curves of the kick, the bass,
//! the snare, the hi-hats and the spectral flux, per frame at
//! [`crate::RATE`], for shaders and Motion kits that pulse with the music.
//!
//! The drums are read as rises of their bands' energies (a hit is energy
//! arriving, not energy present): the kick in sub and bass, the snare in the
//! low and mid bands, the hats in the high mids and highs; the flux is the
//! rise over all six. Each is scaled by the track's own strong hits (its
//! 98th percentile), so a quiet track pulses as fully as a loud one, then
//! followed with a fast attack and a slower release: it jumps to a hit
//! within a frame or two and falls back smoothly, without the frame to
//! frame jitter of the raw values. The bass is a level, followed the same
//! way. A pure function of the bands, so a cached analysis gives the same
//! curves.

use crate::frames::quantile;
use crate::RATE;

/// The five curves, each one value per band frame, all in `0..=1`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Envelopes {
    pub kick: Vec<f32>,
    pub bass: Vec<f32>,
    pub snare: Vec<f32>,
    pub hihat: Vec<f32>,
    pub flux: Vec<f32>,
}

/// Attack and release time constants in seconds, per curve.
pub const KICK: (f64, f64) = (0.008, 0.16);
pub const BASS: (f64, f64) = (0.04, 0.25);
pub const SNARE: (f64, f64) = (0.008, 0.18);
pub const HIHAT: (f64, f64) = (0.005, 0.08);
pub const FLUX: (f64, f64) = (0.01, 0.12);

/// One-pole coefficient of a time constant at the frame rate.
fn coef(seconds: f64) -> f32 {
    (1.0 - (-1.0 / (seconds * RATE).max(1e-6)).exp()) as f32
}

/// `raw` (0..1) followed: up at the attack's rate, down at the release's.
pub fn follow(raw: &[f32], (attack, release): (f64, f64)) -> Vec<f32> {
    let (up, down) = (coef(attack), coef(release));
    let mut level = 0.0f32;
    raw.iter()
        .map(|&x| {
            let x = if x.is_finite() { x.clamp(0.0, 1.0) } else { 0.0 };
            level += (x - level) * if x > level { up } else { down };
            level
        })
        .collect()
}

/// `values` over the track's strong ones (the 98th percentile), within 0..1.
fn scaled(values: Vec<f32>) -> Vec<f32> {
    let strong = quantile(&values, 0.98).max(1e-6);
    values.into_iter().map(|v| (v / strong).clamp(0.0, 1.0)).collect()
}

/// The envelopes of a track's normalized band energies (sub, bass, low mid,
/// mid, high mid, high; 0..1 per frame).
pub fn envelopes(bands: &[[f32; 6]]) -> Envelopes {
    // How much each band rose into each frame.
    let rises: Vec<[f32; 6]> = bands
        .iter()
        .enumerate()
        .map(|(i, now)| {
            let before = if i == 0 { [0.0; 6] } else { bands[i - 1] };
            std::array::from_fn(|b| (now[b] - before[b]).max(0.0))
        })
        .collect();
    let mix = |weights: [f32; 6]| -> Vec<f32> { rises.iter().map(|rise| rise.iter().zip(weights).map(|(r, w)| r * w).sum()).collect() };
    let kick = scaled(mix([0.6, 0.4, 0.0, 0.0, 0.0, 0.0]));
    let snare = scaled(mix([0.0, 0.0, 0.4, 0.4, 0.2, 0.0]));
    let hihat = scaled(mix([0.0, 0.0, 0.0, 0.0, 0.3, 0.7]));
    let flux = scaled(mix([1.0; 6]));
    let bass: Vec<f32> = bands.iter().map(|b| 0.5 * (b[0] + b[1])).collect();
    Envelopes { kick: follow(&kick, KICK), bass: follow(&bass, BASS), snare: follow(&snare, SNARE), hihat: follow(&hihat, HIHAT), flux: follow(&flux, FLUX) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyze_music;

    /// Four seconds at 120 BPM: a kick on every beat, a snare on 2 and 4,
    /// hats on every eighth, a bass note under it all.
    fn drums(rate: f64) -> Vec<f32> {
        let mut seed = 0x1234_5678_9abc_def0u64;
        let mut noise = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
        };
        (0..(4.0 * rate) as usize)
            .map(|i| {
                let s = i as f64 / rate;
                let beat = s % 0.5;
                let kick = (std::f64::consts::TAU * (50.0 + 80.0 * (-beat / 0.02).exp()) * beat).sin() * (-beat / 0.12).exp();
                let bar = s % 1.0;
                let snare = if bar >= 0.5 { noise() * (-(bar - 0.5) / 0.06).exp() * 0.5 } else { 0.0 };
                let eighth = s % 0.25;
                let hat = noise() * (-eighth / 0.015).exp() * 0.05;
                let bass = (std::f64::consts::TAU * 55.0 * s).sin() * 0.2;
                (0.5 * kick + snare + hat + bass) as f32
            })
            .collect()
    }

    #[test]
    fn audio_features_envelopes_are_smooth_and_bounded() {
        let music = analyze_music(&drums(48_000.0), 48_000.0);
        let frames = music.bands.len();
        let curves = [("kick", &music.kick_env), ("bass", &music.bass_env), ("snare", &music.snare_env), ("hihat", &music.hihat_env), ("flux", &music.flux_env)];
        for (name, curve) in curves {
            assert_eq!(curve.len(), frames, "{name}: one value per band frame");
            assert!(curve.iter().all(|v| v.is_finite() && (0.0..=1.0).contains(v)), "{name}: within 0..1");
            assert!(curve.iter().any(|v| *v > 0.3), "{name}: it moves");
        }
        // The kick pulses on the beat: high just after each kick, low just
        // before the next.
        for beat in 1..7 {
            let at = |t: f64| music.kick_env[(t * RATE).round() as usize];
            let hit = at(beat as f64 * 0.5 + 0.03);
            let before = at(beat as f64 * 0.5 + 0.48);
            assert!(hit > 0.4 && hit > before * 2.0, "beat {beat}: {hit} after the kick, {before} before the next");
        }
        // Smooth: a release never drops faster than its time constant
        // allows, and the curves are calmer than the raw rises they follow.
        for (name, curve, (_, release)) in [("kick", &music.kick_env, KICK), ("snare", &music.snare_env, SNARE), ("hihat", &music.hihat_env, HIHAT), ("flux", &music.flux_env, FLUX), ("bass", &music.bass_env, BASS)] {
            let down = coef(release);
            for pair in curve.windows(2) {
                if pair[1] < pair[0] {
                    assert!(pair[0] - pair[1] <= pair[0] * down + 1e-6, "{name}: a drop of {} from {}", pair[0] - pair[1], pair[0]);
                }
            }
        }
        let variation = |v: &[f32]| v.windows(2).map(|p| (p[1] - p[0]).abs() as f64).sum::<f64>();
        let raw_flux: Vec<f32> = music.bands.iter().enumerate().map(|(i, b)| {
            let before = if i == 0 { [0.0; 6] } else { music.bands[i - 1] };
            (0..6).map(|k| (b[k] - before[k]).max(0.0)).sum()
        }).collect();
        let strong = quantile(&raw_flux, 0.98).max(1e-6);
        let raw_flux: Vec<f32> = raw_flux.iter().map(|v| (v / strong).min(1.0)).collect();
        assert!(variation(&music.flux_env) < 0.5 * variation(&raw_flux), "flux: {} against raw {}", variation(&music.flux_env), variation(&raw_flux));
        // Pure in the bands: the same curves from the bands alone (what a
        // cached analysis recomputes).
        let again = envelopes(&music.bands);
        assert_eq!((&again.kick, &again.bass, &again.snare, &again.hihat, &again.flux), (&music.kick_env, &music.bass_env, &music.snare_env, &music.hihat_env, &music.flux_env));
        // Silence stays at zero.
        let quiet = envelopes(&vec![[0.0; 6]; 50]);
        assert!(quiet.kick.iter().chain(&quiet.flux).chain(&quiet.bass).all(|v| *v == 0.0));
    }
}
