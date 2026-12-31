//! What the duck does about a fall: it lets go before it lands, waits until it lies still, takes its
//! standing pose, and only then lets the policy stand it up, again if that fails.
//!
//! A standing policy gets up well from a still duck in a known pose, and badly out of a tumble. The
//! numbers are the ones the stock robot is configured with.

use crate::control::CONTROL_PERIOD;
use crate::JOINTS;

/// Milliseconds in one control step.
const TICK_MS: u16 = (CONTROL_PERIOD * 1000. + 0.5) as u16;

/// When a fall counts, and how long each part of the recovery takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FallRecoveryConfig {
    /// Gravity's z in the body's frame, a unit vector, below which the duck is upright (-1 is level).
    pub upright_z: f32,
    /// Upright for this long, it is standing: falls are watched for from then on.
    pub arm_ms: u16,
    /// A fall has begun when gravity's z, carried on this far by the turning rate, passes `predict_z`.
    pub lookahead_s: f32,
    pub predict_z: f32,
    pub debounce_ms: u16,
    /// Turning slower than this for `still_ms` is lying still.
    pub still_rad_s: f32,
    pub still_ms: u16,
    /// The limp ends after this time however it turns, as when somebody holds it.
    pub limp_max_ms: u16,
    pub pose_ms: u16,
    /// How long the policy has to stand it up.
    pub stand_up_ms: u16,
    pub retries: u8,
    /// Parked, it goes on once put upright and still for this long.
    pub resume_ms: u16,
    /// Position P Gain while limp, and while taking or holding the standing pose.
    pub limp_gain: u16,
    pub pose_gain: u16,
}

impl Default for FallRecoveryConfig {
    fn default() -> Self {
        Self {
            upright_z: -0.9,
            arm_ms: 200,
            lookahead_s: 0.3,
            predict_z: -0.5,
            debounce_ms: 60,
            still_rad_s: 1.,
            still_ms: 200,
            limp_max_ms: 1500,
            pose_ms: 600,
            stand_up_ms: 3000,
            retries: 3,
            resume_ms: 1000,
            limp_gain: 50,
            pose_gain: 160,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FallRecoveryState {
    /// The policy drives; the duck has not stood long enough for a fall to count.
    Disarmed,
    /// The policy drives, and falls are watched for.
    Armed,
    /// Falling: the joints go where they are pushed.
    Limp { elapsed_ms: u16, still_ms: u16 },
    /// Moving from where it lay to the standing pose. Angles in [`crate::cad::Joint::ALL`]'s order.
    PoseRamp { elapsed_ms: u16, start_angles: [f32; JOINTS], retries_used: u8 },
    /// The policy stands it up.
    StandUpWatch { elapsed_ms: u16, upright_ms: u16, retries_used: u8 },
    /// Given up: stiff in the standing pose until somebody puts it on its feet.
    Parked { upright_still_ms: u16 },
}

/// Who moves the joints in this control step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FallAction {
    /// The policy. `standing_up`: with no command but to stand. `restart`: it takes over from the
    /// standing pose in this step, and must forget what it did before.
    Policy { standing_up: bool, restart: bool },
    /// These goals, at this Position P Gain.
    Hold { goals: [f32; JOINTS], gain: u16 },
}

/// The fall's state machine, stepped once a control step before the policy.
#[derive(Clone, Copy, Debug)]
pub struct LimpFallController {
    pub config: FallRecoveryConfig,
    state: FallRecoveryState,
    /// How long what the state waits for has held: standing while disarmed, tipping while armed.
    held_ms: u16,
}
const _: () = assert!(size_of::<LimpFallController>() <= 128 && !std::mem::needs_drop::<LimpFallController>());

impl Default for LimpFallController {
    fn default() -> Self {
        Self::new(FallRecoveryConfig::default())
    }
}

/// `ms` one step on while `holds`, and back to nothing when not.
fn held(ms: u16, holds: bool) -> u16 {
    if holds { ms.saturating_add(TICK_MS) } else { 0 }
}

impl LimpFallController {
    pub fn new(config: FallRecoveryConfig) -> Self {
        Self { config, state: FallRecoveryState::Disarmed, held_ms: 0 }
    }

    pub fn state(&self) -> &FallRecoveryState {
        &self.state
    }

    fn enter(&mut self, state: FallRecoveryState) {
        (self.state, self.held_ms) = (state, 0);
    }

    /// Forgets the fall, as when the policy is taken off the joints.
    pub fn disarm(&mut self) {
        self.enter(FallRecoveryState::Disarmed);
    }

    /// Stands up from wherever it lies, its joints at these angles.
    pub fn stand_up(&mut self, measured: &[f32; JOINTS]) {
        self.enter(FallRecoveryState::PoseRamp { elapsed_ms: 0, start_angles: *measured, retries_used: 0 });
    }

    /// Whether the duck is tipping over and about to be past saving. Gravity turns against the body,
    /// so its rate of change is `-(gyro x gravity)`.
    fn is_falling(&self, gravity: [f32; 3], gyro: [f32; 3]) -> bool {
        let rate = gyro[1] * gravity[0] - gyro[0] * gravity[1];
        gravity[2] > self.config.upright_z && rate > 0. && gravity[2] + self.config.lookahead_s * rate > self.config.predict_z
    }

    /// One control step. `gravity` is the unit vector down and `gyro` the turning rate, both in the
    /// body's frame; `measured` and `standing` are joint angles in [`crate::cad::Joint::ALL`]'s order.
    ///
    /// `on_purpose`: the policy tumbles because it was told to ([`crate::policy_set::PolicySet::tumbles`]),
    /// which is no fall.
    pub fn tick(&mut self, gravity: [f32; 3], gyro: [f32; 3], measured: &[f32; JOINTS], standing: &[f32; JOINTS], on_purpose: bool) -> FallAction {
        use FallRecoveryState::*;
        let config = self.config;
        let upright = gravity[2] < config.upright_z;
        let still = gyro.iter().map(|v| v * v).sum::<f32>().sqrt() < config.still_rad_s;
        let drive = FallAction::Policy { standing_up: false, restart: false };
        let stand = FallAction::Policy { standing_up: true, restart: false };
        let hold = FallAction::Hold { goals: *standing, gain: config.pose_gain };
        match self.state {
            Disarmed | Armed if on_purpose => {
                self.disarm();
                drive
            }
            Disarmed => {
                self.held_ms = held(self.held_ms, upright);
                if self.held_ms >= config.arm_ms {
                    self.enter(Armed);
                }
                drive
            }
            Armed => {
                self.held_ms = held(self.held_ms, self.is_falling(gravity, gyro));
                if self.held_ms < config.debounce_ms {
                    return drive;
                }
                self.enter(Limp { elapsed_ms: 0, still_ms: 0 });
                FallAction::Hold { goals: *measured, gain: config.limp_gain }
            }
            Limp { elapsed_ms, still_ms } => {
                let (elapsed_ms, still_ms) = (elapsed_ms.saturating_add(TICK_MS), held(still_ms, still));
                if still_ms >= config.still_ms || elapsed_ms >= config.limp_max_ms {
                    self.stand_up(measured);
                    return FallAction::Hold { goals: *measured, gain: config.pose_gain };
                }
                self.state = Limp { elapsed_ms, still_ms };
                FallAction::Hold { goals: *measured, gain: config.limp_gain }
            }
            PoseRamp { elapsed_ms, start_angles, retries_used } => {
                let elapsed_ms = elapsed_ms.saturating_add(TICK_MS);
                if elapsed_ms > config.pose_ms {
                    self.enter(StandUpWatch { elapsed_ms: 0, upright_ms: 0, retries_used });
                    return FallAction::Policy { standing_up: true, restart: true };
                }
                self.state = PoseRamp { elapsed_ms, start_angles, retries_used };
                let part = f32::from(elapsed_ms) / f32::from(config.pose_ms);
                FallAction::Hold { goals: std::array::from_fn(|i| start_angles[i] + part * (standing[i] - start_angles[i])), gain: config.pose_gain }
            }
            StandUpWatch { elapsed_ms, upright_ms, retries_used } => {
                let (elapsed_ms, upright_ms) = (elapsed_ms.saturating_add(TICK_MS), held(upright_ms, upright));
                if upright_ms >= config.arm_ms {
                    // It stands, which is also what arms the watch for the next fall.
                    self.enter(Armed);
                    return drive;
                }
                if elapsed_ms < config.stand_up_ms {
                    self.state = StandUpWatch { elapsed_ms, upright_ms, retries_used };
                    return stand;
                }
                if retries_used < config.retries {
                    self.enter(PoseRamp { elapsed_ms: 0, start_angles: *measured, retries_used: retries_used + 1 });
                    return FallAction::Hold { goals: *measured, gain: config.pose_gain };
                }
                self.enter(Parked { upright_still_ms: 0 });
                hold
            }
            Parked { upright_still_ms } => {
                let upright_still_ms = held(upright_still_ms, upright && still);
                if upright_still_ms >= config.resume_ms {
                    self.enter(Armed);
                    return FallAction::Policy { standing_up: false, restart: true };
                }
                self.state = Parked { upright_still_ms };
                hold
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::FallRecoveryState::*;
    use super::*;

    const STANDING: [f32; JOINTS] = [0.4; JOINTS];
    const LYING: [f32; JOINTS] = [-0.2; JOINTS];
    const UP: [f32; 3] = [0., 0., -1.];
    const DOWN: [f32; 3] = [1., 0., 0.];
    const DRIVE: FallAction = FallAction::Policy { standing_up: false, restart: false };
    const STAND: FallAction = FallAction::Policy { standing_up: true, restart: false };

    fn tick(fall: &mut LimpFallController, gravity: [f32; 3], gyro: [f32; 3]) -> FallAction {
        fall.tick(gravity, gyro, &LYING, &STANDING, false)
    }

    fn ticks(fall: &mut LimpFallController, count: usize, gravity: [f32; 3], gyro: [f32; 3]) -> FallAction {
        (0..count).map(|_| tick(fall, gravity, gyro)).last().unwrap()
    }

    fn armed() -> LimpFallController {
        let mut fall = LimpFallController::default();
        assert_eq!(ticks(&mut fall, 9, UP, [0.; 3]), DRIVE);
        assert_eq!(fall.state(), &Disarmed, "180 ms are not enough");
        tick(&mut fall, UP, [0.; 3]);
        assert_eq!(fall.state(), &Armed);
        fall
    }

    /// Leaning by this much nose down, and turning further at this rate.
    fn lean(rad: f32) -> [f32; 3] {
        [rad.sin(), 0., -rad.cos()]
    }

    #[test]
    fn a_fall_is_seen_before_it_lands() {
        let nose_down = |rate| [0., rate, 0.];
        // Fast but within the lean of a walk; far over but coming back; over, but slowly.
        for (rad, rate) in [(0.4, 6.), (0.7, -3.), (0.5, 0.5)] {
            let mut fall = armed();
            assert_eq!(ticks(&mut fall, 50, lean(rad), nose_down(rate)), DRIVE, "{rad} at {rate}");
            assert_eq!(fall.state(), &Armed);
        }
        // To every side: gravity's z rises though it is still far from the floor.
        for (gravity, gyro) in [(lean(0.5), [0., 3., 0.]), ([-0.479, 0., -0.878], [0., -3., 0.]), ([0., 0.479, -0.878], [-3., 0., 0.]), ([0., -0.479, -0.878], [3., 0., 0.])] {
            let mut fall = armed();
            assert_eq!(ticks(&mut fall, 2, gravity, gyro), DRIVE, "two steps may be a footfall");
            // One step of holding still starts the count again.
            tick(&mut fall, gravity, [0.; 3]);
            assert_eq!(ticks(&mut fall, 2, gravity, gyro), DRIVE);
            assert_eq!(tick(&mut fall, gravity, gyro), FallAction::Hold { goals: LYING, gain: 50 });
            assert_eq!(fall.state(), &Limp { elapsed_ms: 0, still_ms: 0 });
        }
        // Not from the floor, nor while it rolls because it was told to.
        let mut fall = LimpFallController::default();
        assert_eq!(ticks(&mut fall, 50, DOWN, [0., 3., 0.]), DRIVE);
        let mut fall = armed();
        assert!((0..50).all(|_| fall.tick(lean(0.5), [0., 3., 0.], &LYING, &STANDING, true) == DRIVE));
        assert_eq!(fall.state(), &Disarmed);
    }

    fn limp() -> LimpFallController {
        let mut fall = armed();
        ticks(&mut fall, 3, lean(0.5), [0., 3., 0.]);
        assert!(matches!(fall.state(), Limp { .. }));
        fall
    }

    #[test]
    fn it_lies_still_takes_its_pose_and_stands_up() {
        let mut fall = limp();
        // It follows the joints while it moves; a moment's rest is not lying still.
        assert_eq!(fall.tick(DOWN, [0., 3., 0.], &[0.7; JOINTS], &STANDING, false), FallAction::Hold { goals: [0.7; JOINTS], gain: 50 });
        ticks(&mut fall, 9, DOWN, [0.; 3]);
        ticks(&mut fall, 1, DOWN, [0.8, 0.8, 0.]);
        assert_eq!(ticks(&mut fall, 9, DOWN, [0.5, 0.5, 0.]), FallAction::Hold { goals: LYING, gain: 50 });
        assert_eq!(tick(&mut fall, DOWN, [0.; 3]), FallAction::Hold { goals: LYING, gain: 160 });
        // 600 ms in a straight line, from where it lay whatever the joints do meanwhile.
        for step in 1..=30 {
            let FallAction::Hold { goals, gain: 160 } = fall.tick(DOWN, [0.; 3], &[9.; JOINTS], &STANDING, false) else { panic!("{step}") };
            assert!(goals.iter().all(|goal| (goal - (-0.2 + 0.6 * step as f32 / 30.)).abs() < 1e-6), "{step}: {goals:?}");
        }
        assert_eq!(tick(&mut fall, DOWN, [0.; 3]), FallAction::Policy { standing_up: true, restart: true });
        assert_eq!(ticks(&mut fall, 40, DOWN, [0., 3., 0.]), STAND, "getting up is no fall");
        assert_eq!(ticks(&mut fall, 9, UP, [0.; 3]), STAND);
        assert_eq!(tick(&mut fall, UP, [0.; 3]), DRIVE);
        assert_eq!(fall.state(), &Armed);
    }

    #[test]
    fn a_duck_that_never_lies_still_is_not_limp_for_ever() {
        let mut fall = limp();
        ticks(&mut fall, 74, DOWN, [0., 3., 0.]);
        assert!(matches!(fall.state(), Limp { elapsed_ms: 1480, .. }), "{:?}", fall.state());
        tick(&mut fall, DOWN, [0., 3., 0.]);
        assert!(matches!(fall.state(), PoseRamp { .. }));
    }

    #[test]
    fn it_tries_four_times_then_parks_until_it_is_put_up() {
        let mut fall = LimpFallController::default();
        fall.stand_up(&LYING);
        for used in 0..=3 {
            assert!(matches!(*fall.state(), PoseRamp { retries_used, .. } if retries_used == used), "{:?}", fall.state());
            ticks(&mut fall, 31, DOWN, [0.; 3]);
            assert_eq!(ticks(&mut fall, 149, DOWN, [0.; 3]), STAND);
            tick(&mut fall, DOWN, [0.; 3]);
        }
        let parked = FallAction::Hold { goals: STANDING, gain: 160 };
        assert_eq!(fall.state(), &Parked { upright_still_ms: 0 });
        assert_eq!(ticks(&mut fall, 500, DOWN, [0.; 3]), parked);
        // Held upright by a moving hand it waits on.
        ticks(&mut fall, 49, UP, [0.; 3]);
        assert_eq!(tick(&mut fall, UP, [2., 0., 0.]), parked);
        assert_eq!(ticks(&mut fall, 49, UP, [0.; 3]), parked);
        assert_eq!(tick(&mut fall, UP, [0.; 3]), FallAction::Policy { standing_up: false, restart: true });
        assert_eq!(fall.state(), &Armed);
    }

    #[test]
    fn readings_that_are_no_numbers_move_nothing_on() {
        let nan = [f32::NAN; 3];
        let mut fall = armed();
        assert_eq!(ticks(&mut fall, 50, nan, nan), DRIVE);
        let mut fall = LimpFallController::default();
        fall.enter(Parked { upright_still_ms: 0 });
        ticks(&mut fall, 100, nan, [0.; 3]);
        ticks(&mut fall, 100, UP, nan);
        assert_eq!(fall.state(), &Parked { upright_still_ms: 0 });
    }
}
