
    #![allow(clippy::unwrap_used, clippy::float_cmp)]
    use super::*;

    /// #13790: iso curves asked in a direction that is neither u nor v are the caller's
    /// input, a typed cause that keeps the `SM_ERR_NULL_POINTER` status of the bare
    /// `Upstream` it replaced.
    #[test]
    fn iso_curves_in_neither_direction_are_an_input_check() {
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0)
            .unwrap();
        let f = crate::topology::brep::p1::faces(&b, None)
            .unwrap()
            .first()
            .copied()
            .unwrap();
        let s = face::p2::surface(&b, f).unwrap().unwrap();
        let error = iso_boundaries(&k, s, SurfParamType::Both, 1e-6).unwrap_err();
        assert_eq!(
            error.blend_failure(),
            Some(&BlendFailure::IsoDirectionNotUOrV)
        );
        assert_eq!(error.kind(), crate::error::ErrorKind::InvalidInput);
        assert_eq!(error.sm_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(error.upstream_status(), error.sm_status());
        assert_eq!(error.operation(), OP);
    }

    /// `F(t) = t^3 - 2t + 2`: Newton from 0 cycles between two values, with no root
    /// between them, so `SolveIt` falls back on `SolveOscillating`.
    struct Cycle;
    impl EvalFunction for Cycle {
        fn evaluate(&mut self, t: f64, out: &mut FunctionValue, _: bool) -> Result<()> {
            out.f = (t * t - 2.0) * t + 2.0;
            out.f_prime = 3.0 * t * t - 2.0;
            out.found_answer = false;
            Ok(())
        }
    }

    /// The two values `Cycle` settles between from 0 within [-3, 3] and
    /// `SolveOscillating`'s last interior guess between them, 0.99 of the way (as in
    /// `geom::local_solve1d`'s tests).
    const CYCLE_PREV: f64 = 0.475_200_000_000_989_94;
    const CYCLE_CURR: f64 = 0.950_400_000_001_979_9;
    const LAST_GUESS: f64 = CYCLE_PREV + 0.99 * (CYCLE_CURR - CYCLE_PREV);

    /// `Cycle`, failing at `LAST_GUESS` after zeroing its outputs (an injected failure,
    /// as `SmCurvePropertyEFO::Evaluate` fails).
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

    /// WR-253 / tangency-labs/solidcore#2009 (the fork's tangency-labs/smlib@d2757e1,
    /// #2574): `FindFilletMinMaxRadii`'s solve takes no value from a failed guess, so the
    /// failed last guess is no sign change and the solve finds nothing, as on the clean
    /// function. Upstream brackets the zeroed `F` there and reports it as a root.
    #[test]
    fn issue_2009_radii_solve_takes_no_value_from_a_failed_guess() {
        let domain = Extent1d::from_min_max(-3.0, 3.0);
        let r = radii_solver(domain)
            .solve_it(&mut CycleFailingAtLastGuess, 0.0, 1e-9)
            .unwrap();
        assert!(!r.found, "{r:?}");
        assert_ne!(r.t.to_bits(), LAST_GUESS.to_bits());

        // the clean function has no root either
        assert!(
            !radii_solver(domain)
                .solve_it(&mut Cycle, 0.0, 1e-9)
                .unwrap()
                .found
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
