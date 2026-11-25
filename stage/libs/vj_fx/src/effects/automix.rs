//! AUTOMIX: a transition's mix run from where it stands to the far end,
//! over a set time and along a set curve, as a hand on the crossfader would.
//!
//! The effect gallery (`examples/effect_gallery.rs`) shows a transition
//! with a mixer slider, AUTOMIX, DURATION and EASE. AUTOMIX starts an
//! [`AutoMix`] from the slider's mix to the far end; every frame the run's
//! [`AutoMix::value`] goes into the slider and the host's lever (p3) until
//! it has arrived. DURATION is a knob read through [`duration_secs`] and
//! EASE a knob read through [`ease`].
//!
//! Pure: no `Cx`, no clock of its own; the caller hands in the time.

/// How far an EASE knob bends a run, `x` the run's progress (0..1) and `e`
/// the knob (0..1). From 0 to 0.5 the curve goes from straight to the
/// smooth S (`x*x*(3-2x)`); from 0.5 to 1 it goes on from the smooth S to a
/// snap, a smoothstep `2 * W` wide about the middle, so at 1 the run holds
/// at its start, cuts across in the middle and holds at its end. Exactly 0
/// at 0 and exactly 1 at 1 for every knob, and never falls back.
pub fn ease(x: f32, e: f32) -> f32 {
    /// Half the snap's width, in progress.
    const W: f32 = 0.08;
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let e = e.clamp(0.0, 1.0);
    let smooth = x * x * (3.0 - 2.0 * x);
    if e <= 0.5 {
        lerp(x, smooth, e * 2.0)
    } else {
        let snap = smoothstep(0.5 - W, 0.5 + W, x);
        lerp(smooth, snap, (e - 0.5) * 2.0)
    }
}

/// The DURATION knob (0..1) in seconds: 0.25 s at 0, 8 s at 1, each step
/// of the knob the same factor longer (1.41 s at the middle).
pub fn duration_secs(knob: f32) -> f32 {
    0.25 * 32f32.powf(knob.clamp(0.0, 1.0))
}

/// One AUTOMIX run: from `from` to `to` (mixes, 0 deck A to 1 deck B),
/// begun at `started` (the caller's clock, seconds), lasting `duration`
/// seconds along the EASE knob `ease`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AutoMix {
    pub from: f32,
    pub to: f32,
    pub started: f64,
    pub duration: f32,
    pub ease: f32,
}

impl AutoMix {
    /// The mix at `now` (the clock `started` is on) and whether the run has
    /// arrived: `from` until it starts, `to` exactly once its time is up.
    pub fn value(&self, now: f64) -> (f32, bool) {
        let progress = ((now - self.started) / self.duration.max(1e-6) as f64).clamp(0.0, 1.0) as f32;
        if progress >= 1.0 {
            return (self.to, true);
        }
        (lerp(self.from, self.to, ease(progress, self.ease)), false)
    }
}

/// `a` at `t` 0 and `b` at `t` 1, each exactly.
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a * (1.0 - t) + b * t
}

/// 0 below `lo`, 1 above `hi`, the smooth S between.
fn smoothstep(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The EASE knobs the tests read: straight, the smooth S, the snap.
    const KNOBS: [f32; 3] = [0.0, 0.5, 1.0];

    /// Every curve starts at exactly 0 and ends at exactly 1.
    #[test]
    fn ease_ends_exact() {
        for e in KNOBS {
            assert_eq!(ease(0.0, e), 0.0, "e {e} at 0");
            assert_eq!(ease(1.0, e), 1.0, "e {e} at 1");
        }
    }

    /// No curve falls back: 101 points over the run never go down.
    #[test]
    fn ease_never_falls_back() {
        for e in KNOBS {
            let mut last = ease(0.0, e);
            for i in 1..=100 {
                let x = i as f32 / 100.0;
                let y = ease(x, e);
                assert!(y >= last, "e {e}: {y} at {x} below {last}");
                last = y;
            }
        }
    }

    /// The knob's three marks: straight at 0, the smooth S at the middle,
    /// and at 1 a snap that holds before the middle and after it.
    #[test]
    fn ease_bends_from_straight_to_snap() {
        assert!((ease(0.25, 0.0) - 0.25).abs() < 1e-6);
        assert!((ease(0.25, 0.5) - 0.15625).abs() < 1e-6);
        assert_eq!(ease(0.25, 1.0), 0.0);
        assert_eq!(ease(0.75, 1.0), 1.0);
        assert!((ease(0.5, 1.0) - 0.5).abs() < 1e-6);
    }

    /// DURATION: a quarter second at 0, eight at 1, 1.41 at the middle.
    #[test]
    fn duration_runs_a_quarter_to_eight_seconds() {
        assert!((duration_secs(0.0) - 0.25).abs() < 1e-6);
        assert!((duration_secs(1.0) - 8.0).abs() < 1e-5);
        assert!((duration_secs(0.5) - 1.4142).abs() < 1e-3);
    }

    /// A run is at its start value when it starts, at its end value and
    /// arrived when its time is up (and after), and on the way between.
    #[test]
    fn automix_runs_from_its_start_to_its_end() {
        let run = AutoMix { from: 0.3, to: 1.0, started: 10.0, duration: 2.0, ease: 0.5 };
        assert_eq!(run.value(10.0), (0.3, false));
        assert_eq!(run.value(9.0), (0.3, false), "before it starts");
        let (mid, arrived) = run.value(11.0);
        assert!(!arrived && mid > 0.3 && mid < 1.0, "{mid} {arrived}");
        assert!((mid - 0.65).abs() < 1e-6, "the smooth S is half way at half time: {mid}");
        assert_eq!(run.value(12.0), (1.0, true));
        assert_eq!(run.value(20.0), (1.0, true));
        let back = AutoMix { from: 1.0, to: 0.0, started: 0.0, duration: 0.25, ease: 0.0 };
        assert_eq!(back.value(0.0), (1.0, false));
        assert_eq!(back.value(0.25), (0.0, true));
    }
}
