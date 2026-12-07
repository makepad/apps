
    use super::*;
    use crate::error::SM_ERR;

    /// `F(t) = t^2 - 2`, never failing.
    struct Sq;
    impl EvalFunction for Sq {
        fn evaluate(&mut self, t: f64, out: &mut FunctionValue, _: bool) -> Result<()> {
            out.f = t * t - 2.0;
            out.f_prime = 2.0 * t;
            out.found_answer = false;
            Ok(())
        }
    }

    /// `F(t) = t^3 - 2t + 2`: Newton from 0 cycles 0, 1, 0, 1, ...
    struct Cycle;
    impl EvalFunction for Cycle {
        fn evaluate(&mut self, t: f64, out: &mut FunctionValue, _: bool) -> Result<()> {
            out.f = (t * t - 2.0) * t + 2.0;
            out.f_prime = 3.0 * t * t - 2.0;
            out.found_answer = false;
            Ok(())
        }
    }

    /// The two values `Cycle` settles between from 0 within [-3, 3] (Newton's
    /// steps are capped at 0.08 of the interval) and the last interior guess of
    /// `SolveOscillating` between them, 0.99 of the way.
    const CYCLE_PREV: f64 = 0.475_200_000_000_989_94;
    const CYCLE_CURR: f64 = 0.950_400_000_001_979_9;
    const LAST_GUESS: f64 = CYCLE_PREV + 0.99 * (CYCLE_CURR - CYCLE_PREV);

    /// `Cycle`, except that the evaluation at `LAST_GUESS` fails after zeroing its
    /// outputs, as `SmCurvePropertyEFO::Evaluate` does (`SmCurve.cpp:14918`).
    struct CycleFailingAtLastGuess;
    impl EvalFunction for CycleFailingAtLastGuess {
        fn evaluate(&mut self, t: f64, out: &mut FunctionValue, s: bool) -> Result<()> {
            if t.to_bits() == LAST_GUESS.to_bits() {
                *out = FunctionValue::default();
                return Err(SolidError::sm_err("test: no value here"));
            }
            Cycle.evaluate(t, out, s)
        }
    }

    /// `Sq`, except that the evaluation at 1 fails after zeroing its outputs, as
    /// `SmCurvePropertyEFO::Evaluate` does.
    struct SqFailingAtOne;
    impl EvalFunction for SqFailingAtOne {
        fn evaluate(&mut self, t: f64, out: &mut FunctionValue, s: bool) -> Result<()> {
            if t.to_bits() == 1f64.to_bits() {
                *out = FunctionValue::default();
                return Err(SolidError::sm_err("test: no value here"));
            }
            Sq.evaluate(t, out, s)
        }
    }

    /// WR-253 (the fork's tangency-labs/smlib@d2757e1, tangency-labs/solidcore#2574): a
    /// failed first evaluation without an interval returns the evaluator's status, as the
    /// interval case does when its tweaked start fails too. Upstream iterates from it
    /// instead, and its zeroed `F` reads as converged, reporting `t = 1` as a root of
    /// `t^2 - 2`. A good start is unaffected.
    #[test]
    fn failed_first_evaluation_without_interval_has_no_value() {
        let mut s = LocalSolve1d::new();
        let e = s.solve_it(&mut SqFailingAtOne, 1.0, 1e-9).unwrap_err();
        assert!(
            matches!(
                e,
                SolidError::Upstream {
                    code: SM_ERR,
                    operation: "test: no value here",
                    ..
                }
            ),
            "{e:?}"
        );

        // A start whose evaluation succeeds solves as without the flag.
        let r = s.solve_it(&mut SqFailingAtOne, 1.5, 1e-9).unwrap();
        let plain = LocalSolve1d::new().solve_it(&mut Sq, 1.5, 1e-9).unwrap();
        assert_eq!((r.found, r.t.to_bits()), (plain.found, plain.t.to_bits()));
    }

    struct Unp;
    impl EvalFunction for Unp {
        fn evaluate(&mut self, _: f64, _: &mut FunctionValue, _: bool) -> Result<()> {
            Err(SolidError::Unported {
                upstream: "X",
                unit: "y",
            })
        }
    }

    struct Base;
    impl EvalFunction for Base {}

    #[test]
    fn newton_sqrt2() {
        let mut s = LocalSolve1d::with_interval(Extent1d::from_min_max(0.0, 3.0), false);
        let r = s.solve_it(&mut Sq, 1.0, 1e-9).unwrap();
        assert!(r.found);
        assert!((r.t - 2f64.sqrt()).abs() < 1e-10);
        assert_eq!(
            s.termination_reason(),
            TerminationReason::FoundAnswerConverged
        );
    }

    #[test]
    fn oscillation_is_resolved() {
        let mut s = LocalSolve1d::with_interval(Extent1d::from_min_max(-3.0, 3.0), false);
        let r = s.solve_it(&mut Cycle, 0.0, 1e-9).unwrap();
        assert!(r.t.is_finite());
    }

    /// tangency-labs/solidcore#481 (WR-253): the failed last guess is no sign change, and
    /// the solve finds nothing, as on the clean function. `F = t^3 - 2t + 2` has no root
    /// between the two values Newton cycles on. Upstream reads the `F` the failed
    /// evaluation left behind, brackets that guess with `F = 0` and reports it converged
    /// there, although `F` is about 0.95 at that parameter.
    #[test]
    fn issue_481_failed_guess_is_no_sign_change() {
        let mut clean_solver =
            LocalSolve1d::with_interval(Extent1d::from_min_max(-3.0, 3.0), false);
        let clean = clean_solver.solve_it(&mut Cycle, 0.0, 1e-9).unwrap();
        assert!(!clean.found);
        assert_eq!(
            clean_solver.termination_reason(),
            TerminationReason::UnableToConverge
        );

        let mut s = LocalSolve1d::with_interval(Extent1d::from_min_max(-3.0, 3.0), false);
        let r = s.solve_it(&mut CycleFailingAtLastGuess, 0.0, 1e-9).unwrap();
        assert!(!r.found, "{r:?}");
        assert_ne!(r.t.to_bits(), LAST_GUESS.to_bits());
        assert_ne!(s.lower_bracket_t.to_bits(), LAST_GUESS.to_bits());
        assert_eq!(s.termination_reason(), TerminationReason::UnableToConverge);

        // F really is about 0.95 there.
        let mut out = FunctionValue::default();
        Cycle.evaluate(LAST_GUESS, &mut out, true).unwrap();
        assert!(out.f > 0.9);
    }

    /// A failed final sample must not replace the valid, same-sign samples with
    /// a fabricated zero (WR-253 / #481).
    #[test]
    fn failed_guess_does_not_supply_a_sign_change() {
        let interval = Extent1d::from_min_max(-3.0, 3.0);
        let mut clean_solver = LocalSolve1d::with_interval(interval, false);
        let clean = clean_solver.solve_it(&mut Cycle, 0.0, 1e-9).unwrap();
        assert!(!clean.found);
        let mut solver = LocalSolve1d::with_interval(interval, false);
        let result = solver
            .solve_it(&mut CycleFailingAtLastGuess, 0.0, 1e-9)
            .unwrap();
        assert!(!result.found);
        assert_eq!(result.t.to_bits(), clean.t.to_bits());
        assert_eq!(solver.curr.f, clean_solver.curr.f);
        assert_eq!(
            solver.termination_reason(),
            TerminationReason::UnableToConverge
        );
        assert_eq!(solver.have_lower_bracket, clean_solver.have_lower_bracket);
        assert_eq!(solver.have_upper_bracket, clean_solver.have_upper_bracket);
    }

    #[test]
    fn failed_interior_samples_cannot_create_a_bracket() {
        struct FailedSamples(f64);
        impl EvalFunction for FailedSamples {
            fn evaluate(&mut self, t: f64, out: &mut FunctionValue, _: bool) -> Result<()> {
                if [0.25, 0.75, 0.13, 0.38, 0.82, 0.87, 0.01, 0.99].contains(&t) {
                    out.f = self.0;
                    return Err(SolidError::sm_err("test: failed interior sample"));
                }
                out.f = t * t + 1.0;
                out.f_prime = 2.0 * t;
                out.found_answer = false;
                Ok(())
            }
        }
        for failed_value in [0.0, -1.0] {
            let mut solver = LocalSolve1d::new();
            solver.prev1 = IterationValue {
                t: 0.0,
                f: 1.0,
                ..IterationValue::default()
            };
            solver.curr = IterationValue {
                t: 1.0,
                f: 2.0,
                ..IterationValue::default()
            };
            let result = solver
                .solve_oscillating(&mut FailedSamples(failed_value), 0.9)
                .unwrap();
            assert!(!result.found);
            assert_eq!(solver.curr.f, result.t * result.t + 1.0);
            assert!(!solver.have_lower_bracket);
            assert!(!solver.have_upper_bracket);
        }
    }

    #[test]
    fn successful_sample_after_a_failure_can_still_bracket_a_root() {
        struct FailedQuarter;
        impl EvalFunction for FailedQuarter {
            fn evaluate(&mut self, t: f64, out: &mut FunctionValue, _: bool) -> Result<()> {
                if t == 0.25 {
                    *out = FunctionValue::default();
                    return Err(SolidError::sm_err("test: failed quarter sample"));
                }
                out.f = (t - 0.75) * (t - 0.75) - 0.01;
                out.f_prime = 2.0 * (t - 0.75);
                out.found_answer = false;
                Ok(())
            }
        }
        let mut solver = LocalSolve1d::new();
        solver.prev1 = IterationValue {
            t: 0.0,
            f: 0.5525,
            ..IterationValue::default()
        };
        solver.curr = IterationValue {
            t: 1.0,
            f: 0.0525,
            ..IterationValue::default()
        };
        solver.set_desired_accuracy(1e-10);
        let result = solver.solve_oscillating(&mut FailedQuarter, 0.9).unwrap();
        assert!(result.found);
        assert!((result.t - 0.85).abs() < 1e-8);
        assert!(solver.curr.f.abs() < 1e-10);
    }

    #[test]
    fn queue_oscillation() {
        let mut q = IterQueue1d::new(8);
        for i in 0..6 {
            let step = if i % 2 == 0 { 1.0 } else { -1.0 };
            assert!(!q.is_oscillating(2));
            q.add(&IterationValue {
                prev_step: step,
                ..IterationValue::default()
            });
        }
        assert!(q.is_oscillating(2));
        assert!(!q.is_oscillating(3));
        let mut z = IterQueue1d::new(0);
        z.add(&IterationValue::default());
        assert!(!z.is_oscillating(2));
        assert_eq!(IterQueue1d::try_new(8).unwrap(), IterQueue1d::new(8));
        // fuzz regression: a caller-chosen size that cannot be allocated fails softly
        assert!(matches!(
            IterQueue1d::try_new(u64::MAX),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(IterQueue1d::try_new(1 << 60).is_err());
    }

    #[test]
    fn bisection_and_brent() {
        let s = LocalSolve1d::new();
        let (t, f) = s
            .solve_by_bisection(&mut Sq, 40, 1.0, 2.0, -1.0, 2.0)
            .unwrap();
        assert!((t - 2f64.sqrt()).abs() < 1e-9 && f.abs() < 1e-8);
        let (t, _) = s
            .solve_by_brent(&mut Sq, -1.0, 0.3, 2.0, 1e-12, false)
            .unwrap();
        assert!(t.abs() < 1e-6);
        assert_eq!(
            s.solve_by_bisection(&mut Sq, 0, 1.0, 2.0, -1.0, 2.0)
                .unwrap(),
            (1.0, -1.0)
        );
    }

    #[test]
    fn errors() {
        let mut s = LocalSolve1d::with_interval(Extent1d::from_min_max(0.0, 1.0), false);
        assert!(matches!(
            s.solve_it(&mut Unp, 0.5, 1e-9),
            Err(SolidError::Unported { .. })
        ));
        assert!(matches!(
            s.solve_it(&mut Base, 0.5, 1e-9),
            Err(e) if e.upstream_status() == Some(1001)
        ));
        assert_eq!(
            SolverAlgorithm::from_code(2),
            Some(SolverAlgorithm::BrentMaximize)
        );
        assert_eq!(SolverAlgorithm::BrentMinimize.code(), 3);
    }

    /// Evaluates `(t) -> (f, f_prime)` and records each evaluated `t`.
    struct RecordingEval<F> {
        func: F,
        evaluated_ts: Vec<f64>,
    }

    impl<F: FnMut(f64) -> (f64, f64)> RecordingEval<F> {
        fn new(func: F) -> Self {
            Self {
                func,
                evaluated_ts: Vec::new(),
            }
        }
    }

    impl<F: FnMut(f64) -> (f64, f64)> EvalFunction for RecordingEval<F> {
        fn evaluate(&mut self, t: f64, out: &mut FunctionValue, _: bool) -> Result<()> {
            self.evaluated_ts.push(t);
            let (f, f_prime) = (self.func)(t);
            out.f = f;
            out.f_prime = f_prime;
            out.found_answer = false;
            Ok(())
        }
    }

    /// WR-19 (#2150): solving without an interval skips the interval-length clamp and converges cleanly on
    /// linear, nonlinear positive/negative, and large-scale roots.
    #[test]
    fn wr19_unbounded_newton_converges_positive_and_negative_roots() {
        // Linear `f(t) = t - 3.0` from `guess_t = 0.0` converges in 1 Newton step.
        let mut s_lin = LocalSolve1d::new();
        let mut eval_lin = RecordingEval::new(|t| (t - 3.0, 1.0));
        let out_lin = s_lin.solve_it(&mut eval_lin, 0.0, 1e-9).unwrap();
        assert!(out_lin.found);
        assert!((out_lin.t - 3.0).abs() < 1e-12);
        assert_eq!(eval_lin.evaluated_ts, vec![0.0, 3.0]);
        assert_eq!(
            s_lin.termination_reason(),
            TerminationReason::FoundAnswerConverged
        );

        // Nonlinear positive root `f(t) = t^3 - 27.0` from `guess_t = 10.0`.
        let mut s_pos = LocalSolve1d::new();
        let mut eval_pos = RecordingEval::new(|t| (t * t * t - 27.0, 3.0 * t * t));
        let out_pos = s_pos.solve_it(&mut eval_pos, 10.0, 1e-9).unwrap();
        assert!(out_pos.found);
        assert!((out_pos.t - 3.0).abs() < 1e-12);
        assert!(eval_pos.evaluated_ts.len() <= 10);

        // Nonlinear negative root `f(t) = t^3 + 125.0` from `guess_t = -10.0`
        let mut s_neg = LocalSolve1d::new();
        let mut eval_neg = RecordingEval::new(|t| (t * t * t + 125.0, 3.0 * t * t));
        let out_neg = s_neg.solve_it(&mut eval_neg, -10.0, 1e-9).unwrap();
        assert!(out_neg.found);
        assert!((out_neg.t + 5.0).abs() < 1e-12);
        assert!(eval_neg.evaluated_ts.len() <= 10);

        // Large-scale root `f(t) = t - 1.0e6` from `guess_t = 0.0` without step clamping.
        let mut s_large = LocalSolve1d::new();
        let mut eval_large = RecordingEval::new(|t| (t - 1.0e6, 1.0));
        let out_large = s_large.solve_it(&mut eval_large, 0.0, 1e-9).unwrap();
        assert!(out_large.found);
        assert!((out_large.t - 1.0e6).abs() < 1e-12);
        assert_eq!(eval_large.evaluated_ts, vec![0.0, 1.0e6]);
    }

    /// WR-19 (#2150): when `use_interval` is `true`, `with_interval` still
    /// clamps Newton steps exceeding `0.08 * interval.length() + EFF_ZERO` by `0.99`,
    /// matching upstream bit-for-bit.
    #[test]
    fn wr19_bounded_interval_still_clamps_newton_step() {
        let interval = Extent1d::from_min_max(0.0, 10.0);
        let expected_clamped_step = (interval.length() * 0.08 + EFF_ZERO) * 0.99;

        // Positive step (`delta_t = +9.0 > 0.8` from `guess_t = 0.0`): first step `0.792`.
        let mut s_on = LocalSolve1d::with_interval(interval, false);
        let mut eval_on = RecordingEval::new(|t| (t - 9.0, 1.0));
        let out_on = s_on.solve_it(&mut eval_on, 0.0, 1e-9).unwrap();
        assert_eq!(eval_on.evaluated_ts[1], expected_clamped_step);
        assert!((eval_on.evaluated_ts[1] - 0.792).abs() < 1e-11);
        assert!(out_on.found);
        assert!((out_on.t - 9.0).abs() < 1e-12);

        // Negative step (`delta_t = -9.0 < -0.8` from `guess_t = 10.0`): first step `9.208`.
        let mut s_on_neg = LocalSolve1d::with_interval(interval, false);
        let mut eval_on_neg = RecordingEval::new(|t| (t - 1.0, 1.0));
        let out_on_neg = s_on_neg.solve_it(&mut eval_on_neg, 10.0, 1e-9).unwrap();
        assert_eq!(eval_on_neg.evaluated_ts[1], 10.0 - expected_clamped_step);
        assert!((eval_on_neg.evaluated_ts[1] - 9.208).abs() < 1e-11);
        assert!(out_on_neg.found);
        assert!((out_on_neg.t - 1.0).abs() < 1e-12);
    }

    /// WR-253's "a failed evaluation has no value" (#2574) and WR-19's unbounded
    /// steps without an interval.
    #[test]
    fn wr19_failed_first_evaluation_and_valid_start() {
        let mut s = LocalSolve1d::new();

        // Failed first evaluation without an interval returns `Err` (WR-253), and a
        // valid start now converges to `sqrt(2)` instead of stepping `-1.584e19` (WR-19).
        let err = s.solve_it(&mut SqFailingAtOne, 1.0, 1e-9).unwrap_err();
        assert!(
            matches!(
                err,
                SolidError::Upstream {
                    code: SM_ERR,
                    operation: "test: no value here",
                    ..
                }
            ),
            "{err:?}"
        );
        let ok = s.solve_it(&mut SqFailingAtOne, 1.5, 1e-9).unwrap();
        assert!(ok.found);
        assert!((ok.t - 2.0_f64.sqrt()).abs() < 1e-12);

        // With an interval, WR-253's rule holds too.
        let mut s_ivl = LocalSolve1d::with_interval(Extent1d::from_min_max(-3.0, 3.0), false);
        let r_ivl = s_ivl
            .solve_it(&mut CycleFailingAtLastGuess, 0.0, 1e-9)
            .unwrap();
        assert!(!r_ivl.found);
        assert_ne!(r_ivl.t.to_bits(), LAST_GUESS.to_bits());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
