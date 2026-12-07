
    use super::*;
    use crate::error::SM_ERR;

    /// `F_i = sum_j A_ij x_j + c_i x_i^3 - b_i`.
    struct Cubic {
        a: Vec<f64>,
        c: Vec<f64>,
        b: Vec<f64>,
        calls: usize,
        fd: bool,
    }

    impl EvalNFunctions for Cubic {
        fn evaluate(
            &mut self,
            x: &[f64],
            f: &mut [f64],
            jacobian: Option<&mut Matrix>,
        ) -> Result<bool> {
            self.calls += 1;
            let n = x.len();
            for i in 0..n {
                let mut v = -self.b[i];
                for j in 0..n {
                    v += self.a[i * n + j] * x[j];
                }
                v += self.c[i] * x[i] * x[i] * x[i];
                f[i] = v;
            }
            if let Some(jac) = jacobian {
                if self.fd {
                    let mut xx = x.to_vec();
                    let ff = f.to_vec();
                    compute_jacobian(self, &mut xx, &ff, jac, None)?;
                } else {
                    for i in 0..n {
                        for j in 0..n {
                            let mut d = self.a[i * n + j];
                            if i == j {
                                d += 3.0 * self.c[i] * x[i] * x[i];
                            }
                            jac.set_at(i, j, d)?;
                        }
                    }
                }
            }
            Ok(false)
        }
    }

    fn cubic(fd: bool) -> Cubic {
        Cubic {
            a: vec![4.0, 1.0, 1.0, 3.0],
            c: vec![0.5, 0.25],
            b: vec![1.0, 2.0],
            calls: 0,
            fd,
        }
    }

    #[test]
    fn oversized_jacobian_fails_before_evaluation() {
        let mut e = cubic(false);
        let mut s = LocalSolveNd::new(&mut e, None, None);
        let guess = vec![0.0; 65_536];
        assert!(matches!(
            s.solve_it(&guess, EFF_ZERO_SQRT),
            Err(SolidError::InvalidInput {
                operation: "geom::matrix::Matrix::try_new",
                reason: "matrix too large to allocate",
            })
        ));
        assert_eq!(s.evaluator().calls, 0);
    }

    #[test]
    fn converges_on_cubic_system() {
        for fd in [false, true] {
            let mut e = cubic(fd);
            let mut s = LocalSolveNd::new(&mut e, None, None);
            let r = s.solve_it(&[0.0, 0.0], EFF_ZERO_SQRT).unwrap();
            assert!(r.found);
            assert_eq!(
                s.termination_reason(),
                TerminationReason::FoundAnswerConverged
            );
            let mut f = [0.0; 2];
            cubic(false).evaluate(&r.x, &mut f, None).unwrap();
            assert!(f[0].abs() + f[1].abs() < 1e-9);
        }
    }

    #[test]
    fn tol_scaled_zero_of_equations() {
        assert_eq!(
            crate::geom::tol::scaled_zero_of_equations(&cubic(false)),
            1.0
        );
    }

    #[test]
    fn singular_jacobian_is_bad_jacobian() {
        let mut e = Cubic {
            a: vec![1.0, 1.0, 0.0, 0.0],
            c: vec![0.0, 0.0],
            b: vec![1.0, 2.0],
            calls: 0,
            fd: false,
        };
        let mut s = LocalSolveNd::new(&mut e, None, None);
        let r = s.solve_it(&[0.0, 0.0], EFF_ZERO_SQRT).unwrap();
        assert!(!r.found);
        assert_eq!(s.termination_reason(), TerminationReason::BadJacobian);
        assert_eq!(r.x, vec![0.0, 0.0]);
        assert_eq!(s.evaluator().calls, 1);
    }

    #[test]
    fn exact_guess_returns_immediately() {
        let mut e = Cubic {
            a: vec![1.0],
            c: vec![0.0],
            b: vec![0.0],
            calls: 0,
            fd: false,
        };
        let mut s = LocalSolveNd::new(&mut e, None, None);
        let r = s.solve_it(&[0.0], EFF_ZERO).unwrap();
        assert!(r.found);
        assert_eq!(
            s.termination_reason(),
            TerminationReason::FoundAnswerConverged
        );
        assert_eq!(s.current_iteration(), 0);
    }

    struct Failing;
    impl EvalNFunctions for Failing {
        fn evaluate(&mut self, _: &[f64], _: &mut [f64], _: Option<&mut Matrix>) -> Result<bool> {
            Err(SolidError::geom("test", GeomFailure::StageFailed))
        }
    }

    /// An initial evaluation error cannot certify the zero residual left in scratch storage.
    #[test]
    fn wr20_failing_first_evaluation_finds_no_solution_by_default() {
        let mut e = Failing;
        let mut s = LocalSolveNd::new(&mut e, None, None);
        let r = s.solve_it(&[1.0, 2.0], EFF_ZERO).unwrap();
        assert!(!r.found, "an unevaluated guess is not a solution");
        assert_eq!(s.termination_reason(), TerminationReason::UnableToConverge);
        assert_eq!(r.x, vec![1.0, 2.0]);
    }

    fn bounds(extents: &[(f64, f64)]) -> ExtentNd {
        let mut out = ExtentNd::new(extents.len());
        for (i, &(lo, hi)) in extents.iter().enumerate() {
            *out.get_mut(i).unwrap() = Extent1d::from_min_max(lo, hi);
        }
        out
    }

    struct QuadraticAndLinear;

    impl EvalNFunctions for QuadraticAndLinear {
        fn evaluate(
            &mut self,
            x: &[f64],
            f: &mut [f64],
            jacobian: Option<&mut Matrix>,
        ) -> Result<bool> {
            f[0] = x[0] * x[0] - 1.0;
            f[1] = x[1] - 4.0;
            if let Some(j) = jacobian {
                j.set_at(0, 0, 2.0 * x[0])?;
                j.set_at(0, 1, 0.0)?;
                j.set_at(1, 0, 0.0)?;
                j.set_at(1, 1, 1.0)?;
            }
            Ok(false)
        }
    }

    /// A scaled candidate carries its own Jacobian into the next Newton step.
    #[test]
    fn scaled_step_uses_the_jacobian_at_its_own_point() {
        let mut e = QuadraticAndLinear;
        let ivls = bounds(&[(0.0, 1.5), (0.0, 1.0)]);
        let mut s = LocalSolveNd::new(&mut e, Some(&ivls), None);
        s.set_maximum_iterations(2);
        let r = s.solve_it(&[0.5, 0.0], EFF_ZERO).unwrap();
        // The first Newton point is (1.25, 4). Clamping gives (1.25, 1),
        // scaling gives (11/16, 1), whose residual is smaller. The next x is
        // Newton's (x + 1/x)/2 at 11/16, not at the rejected clamped point.
        let expected = (11.0 / 16.0 + 16.0 / 11.0) / 2.0;
        assert!((r.x[0] - expected).abs() < 1e-14, "{r:?}");
        assert_eq!(r.x[1], 1.0);
        assert!(!r.found); // y = 4 is outside the bounds.
    }

    struct BoundedLinear {
        reject_scaled: bool,
    }

    impl EvalNFunctions for BoundedLinear {
        fn evaluate(
            &mut self,
            x: &[f64],
            f: &mut [f64],
            jacobian: Option<&mut Matrix>,
        ) -> Result<bool> {
            if x[0] == 1.0 && ((x[1] < 0.25) == self.reject_scaled) {
                // Failed evaluators may leave apparently converged output.
                f.fill(0.0);
                return Err(SolidError::sm_err("test::bounded_linear"));
            }
            f[0] = x[0] - 3.0;
            f[1] = x[1] - 0.5;
            if let Some(j) = jacobian {
                j.set_at(0, 0, 1.0)?;
                j.set_at(0, 1, 0.0)?;
                j.set_at(1, 0, 0.0)?;
                j.set_at(1, 1, 1.0)?;
            }
            Ok(false)
        }
    }

    /// A failed scaled evaluation cannot overwrite a successfully evaluated clamped candidate.
    #[test]
    fn failed_scaled_evaluation_cannot_replace_the_valid_clamped_step() {
        let mut e = BoundedLinear {
            reject_scaled: true,
        };
        let ivls = bounds(&[(0.0, 1.0), (0.0, 1.0)]);
        let mut s = LocalSolveNd::new(&mut e, Some(&ivls), None);
        let r = s.solve_it(&[0.0, 0.0], EFF_ZERO).unwrap();
        assert!(!r.found, "{r:?}");
        assert_eq!(r.x, [1.0, 0.5]);
    }

    /// A failed clamped evaluation preserves the last fully evaluated scaled candidate.
    #[test]
    fn failed_clamped_evaluation_keeps_the_last_valid_scaled_point() {
        let mut e = BoundedLinear {
            reject_scaled: false,
        };
        let ivls = bounds(&[(0.0, 1.0), (0.0, 1.0)]);
        let mut s = LocalSolveNd::new(&mut e, Some(&ivls), None);
        let r = s.solve_it(&[0.0, 0.0], EFF_ZERO).unwrap();
        assert!(!r.found, "{r:?}");
        assert_eq!(r.x[0], 1.0);
        assert!((r.x[1] - 1.0 / 6.0).abs() < 1e-14, "{r:?}");
    }

    struct OnlyInitialIsEvaluable;

    impl EvalNFunctions for OnlyInitialIsEvaluable {
        fn evaluate(
            &mut self,
            x: &[f64],
            f: &mut [f64],
            jacobian: Option<&mut Matrix>,
        ) -> Result<bool> {
            if x[0] != 0.0 {
                f.fill(0.0);
                return Err(SolidError::sm_err("test::only_initial"));
            }
            f[0] = -2.0;
            if let Some(j) = jacobian {
                j.set_at(0, 0, 1.0)?;
            }
            Ok(false)
        }
    }

    /// A later evaluation error cannot turn stale residuals into a successful solution.
    #[test]
    fn a_failed_next_evaluation_cannot_create_a_solution() {
        for bounded in [false, true] {
            let mut e = OnlyInitialIsEvaluable;
            let ivls = bounds(&[(0.0, 1.0)]);
            let mut s = LocalSolveNd::new(&mut e, bounded.then_some(&ivls), None);
            let r = s.solve_it(&[0.0], EFF_ZERO).unwrap();
            assert!(!r.found, "bounded {bounded}: {r:?}");
            assert_eq!(r.x, [0.0]);
            assert_eq!(s.termination_reason(), TerminationReason::UnableToConverge);
        }
    }

    struct BestReevaluationFails {
        calls: usize,
    }

    impl EvalNFunctions for BestReevaluationFails {
        fn evaluate(
            &mut self,
            x: &[f64],
            f: &mut [f64],
            jacobian: Option<&mut Matrix>,
        ) -> Result<bool> {
            self.calls += 1;
            if self.calls == 4 {
                f.fill(0.0);
                return Err(SolidError::sm_err("test::best_reevaluation"));
            }
            f[0] = x[0] * x[0] * x[0] - 2.0 * x[0] + 2.0;
            if let Some(j) = jacobian {
                j.set_at(0, 0, 3.0 * x[0] * x[0] - 2.0)?;
            }
            Ok(false)
        }
    }

    /// The saved best point must still evaluate successfully before it can be returned.
    #[test]
    fn a_best_point_that_fails_reevaluation_is_not_a_solution() {
        let mut e = BestReevaluationFails { calls: 0 };
        let mut s = LocalSolveNd::new(&mut e, None, None);
        s.set_maximum_iterations(2);
        // Newton cycles 0 -> 1 -> 0. The best point is 1, with residual 1,
        // but its mandatory reevaluation fails before it can be accepted.
        let r = s.solve_it(&[0.0], 1.5).unwrap();
        assert!(!r.found, "{r:?}");
        assert_eq!(r.x, [1.0]);
        assert_eq!(s.termination_reason(), TerminationReason::UnableToConverge);
    }

    struct Unported;
    impl EvalNFunctions for Unported {
        fn evaluate(&mut self, _: &[f64], _: &mut [f64], _: Option<&mut Matrix>) -> Result<bool> {
            Err(SolidError::Unported {
                upstream: "X",
                unit: "y",
            })
        }
    }

    #[test]
    fn unported_propagates() {
        let mut e = Unported;
        let mut s = LocalSolveNd::new(&mut e, None, None);
        assert!(matches!(
            s.solve_it(&[1.0], EFF_ZERO),
            Err(SolidError::Unported { .. })
        ));
    }

    #[test]
    fn set_intervals_default_fails() {
        struct WantsIntervals;
        impl EvalNFunctions for WantsIntervals {
            fn has_intervals(&self) -> bool {
                true
            }
            fn evaluate(
                &mut self,
                _: &[f64],
                f: &mut [f64],
                _: Option<&mut Matrix>,
            ) -> Result<bool> {
                f.fill(0.0);
                Ok(true)
            }
        }
        let mut e = WantsIntervals;
        let mut s = LocalSolveNd::new(&mut e, None, None);
        let e = s.solve_it(&[1.0], EFF_ZERO).unwrap_err();
        assert!(matches!(e.geom_failure(), Some(GeomFailure::Defect { .. })));
        assert!(e.is_defect());
        assert_eq!(e.upstream_status(), Some(SM_ERR));
    }

    #[test]
    fn jacobian_by_central_differences() {
        let mut e = cubic(false);
        let x0 = [0.5, -1.0];
        let mut f = [0.0; 2];
        e.evaluate(&x0, &mut f, None).unwrap();
        let mut x = x0;
        let mut j = Matrix::new(2, 2);
        compute_jacobian(&mut e, &mut x, &f, &mut j, None).unwrap();
        assert_eq!(x, x0);
        assert!((j.at(0, 0).unwrap() - (4.0 + 1.5 * 0.25)).abs() < 1e-6);
        assert!((j.at(1, 1).unwrap() - (3.0 + 0.75)).abs() < 1e-6);
        assert!((j.at(0, 1).unwrap() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn jacobian_on_degenerate_interval_fails() {
        let mut e = cubic(false);
        let mut x = [0.5, -1.0];
        let f = [0.0; 2];
        let mut j = Matrix::new(2, 2);
        let ivls = [Extent1d::from_value(0.5), Extent1d::from_min_max(-2.0, 2.0)];
        let r = compute_jacobian(&mut e, &mut x, &f, &mut j, Some(&ivls));
        let e = r.unwrap_err();
        assert_eq!(
            e.geom_failure(),
            Some(&GeomFailure::ZeroDifferenceStep {
                parameter: 0,
                at: 0.5
            })
        );
        assert_eq!(e.upstream_status(), Some(SM_ERR));
        // as upstream, the parameter stays perturbed
        assert_eq!(x, [0.5, -1.0]);
    }

    /// The iteration ends as a bad Jacobian on the cause the linear solve gives: a
    /// singular matrix, found by the decomposition (a zero row) or by the back
    /// substitution (a zero diagonal). A failure of another cause is not a bad Jacobian,
    /// though it reports the same `SM_ERR`.
    #[test]
    fn bad_jacobian_is_a_singular_matrix() {
        let decomposed = Matrix::new(2, 2)
            .solve_linear_system(&[1.0, 1.0])
            .unwrap_err();
        assert!(is_bad_jacobian(&decomposed), "{decomposed:?}");
        let substituted = Matrix::new(2, 2)
            .solve_with_lu(&[0, 1], &[1.0, 1.0])
            .unwrap_err();
        assert!(is_bad_jacobian(&substituted), "{substituted:?}");
        let other = SolidError::geom(
            "geom::local_solve_nd::compute_jacobian",
            GeomFailure::ZeroDifferenceStep {
                parameter: 0,
                at: 0.5,
            },
        );
        assert!(!is_bad_jacobian(&other), "{other:?}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
