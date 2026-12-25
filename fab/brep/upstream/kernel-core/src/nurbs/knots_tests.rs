
    use super::{KnotVector, Side, MAX_DEGREE};

    /// A uniform cubic on unclamped knots 0, 1, ..., 7 (four functions, domain [3, 4]): at the
    /// domain's start the non-zero functions are 1/6, 4/6, 1/6 (the uniform cubic B-spline's
    /// values at its knots), at its end the same moved one on, not a lone 1 as on clamped
    /// knots. Clamped knots keep their lone 1.
    #[test]
    fn the_basis_at_an_unclamped_domains_ends_is_the_splines_own() {
        let unclamped: Vec<f64> = (0..8).map(f64::from).collect();
        let k = KnotVector::new(&unclamped, 7).unwrap();
        let sixth = [1.0 / 6.0, 4.0 / 6.0, 1.0 / 6.0];
        for (u, side, span, want) in [
            (3.0, Side::Right, 3, [sixth[0], sixth[1], sixth[2], 0.0]),
            (3.0, Side::Left, 3, [sixth[0], sixth[1], sixth[2], 0.0]),
            (4.0, Side::Left, 3, [0.0, sixth[0], sixth[1], sixth[2]]),
        ] {
            let mut n = [0.0; MAX_DEGREE + 2];
            assert_eq!(
                k.basis_eval_into(3, u, side, &mut n).unwrap(),
                span,
                "u {u}"
            );
            for (got, want) in n.iter().zip(want) {
                assert!(
                    (got - want).abs() < 1e-15,
                    "u {u}: {:?}, want {want:?}",
                    &n[..4]
                );
            }
            for (i, want) in want.iter().enumerate() {
                let got = k.basis_i_eval(i, 3, u, side).unwrap();
                assert!(
                    (got - want).abs() < 1e-15,
                    "u {u}, N{i}: {got}, want {want}"
                );
                let free = super::super::nurbs_crv::basis_i_eval(&k, i, 3, u, side).unwrap();
                assert!(
                    (free - want).abs() < 1e-15,
                    "u {u}, N{i} (curve module): {free}, want {want}"
                );
            }
        }
        let clamped = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let k = KnotVector::new(&clamped, 7).unwrap();
        let mut n = [0.0; MAX_DEGREE + 2];
        assert_eq!(k.basis_eval_into(3, 0.0, Side::Left, &mut n).unwrap(), 3);
        assert_eq!(&n[..4], &[1.0, 0.0, 0.0, 0.0]);
        assert_eq!(k.basis_eval_into(3, 1.0, Side::Left, &mut n).unwrap(), 3);
        assert_eq!(&n[..4], &[0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn span_midpoints_halve_each_span_inside_the_interval() {
        // A cubic on [0, 0, 0, 0, 1, 3, 3, 3, 3]: spans [0, 1] and [1, 3], middles 0.5 and 2.
        let cubic = [0.0, 0.0, 0.0, 0.0, 1.0, 3.0, 3.0, 3.0, 3.0];
        assert_eq!(span_midpoints(&cubic, [0.0, 3.0]), vec![0.5, 2.0]);
        // Only the spans inside the interval.
        assert_eq!(span_midpoints(&cubic, [1.0, 3.0]), vec![2.0]);
        // A repeated inner knot has no span of its own.
        let twice = [0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 2.0];
        assert_eq!(span_midpoints(&twice, [0.0, 2.0]), vec![0.5, 1.5]);
        // No span, or knots that are not numbers: none.
        assert!(span_midpoints(&[1.0, 1.0], [0.0, 2.0]).is_empty());
        assert!(span_midpoints(&[0.0, f64::NAN, 1.0], [0.0, 1.0]).is_empty());
        // Knots near the largest finite number, whose sum overflows: the middle is still
        // (a + z) / 2, 1.1e308 and 0, inside the span.
        let huge = span_midpoints(&[1e308, 1.2e308], [1e308, 1.2e308]);
        assert!(
            huge.len() == 1 && huge.iter().all(|m| (m / 1.1e308 - 1.0).abs() < 1e-15),
            "{huge:?}"
        );
        assert_eq!(
            span_midpoints(&[-1.5e308, 1.5e308], [-1.5e308, 1.5e308]),
            vec![0.0]
        );
    }

    #[test]
    fn periodic_knots_repeat_their_spans_one_period_on() {
        for (count, degree) in [(3, 1), (4, 3), (7, 2), (12, 5)] {
            let knots = periodic_uniform(count, degree).unwrap();
            assert!(is_periodic(&knots, degree), "{count}, {degree}");
            // shifted and scaled, still periodic
            let moved: Vec<f64> = knots.iter().map(|k| 3.0 * k - 7.0).collect();
            assert!(is_periodic(&moved, degree), "{count}, {degree}");
        }
        // unclamped but not periodic: the spans past the domain differ from those in it
        assert!(!is_periodic(&[-2.0, -1.0, 0.0, 1.0, 2.0, 4.0, 5.0, 6.0], 2));
        // clamped, or too few knots for the degree, or not finite
        assert!(!is_periodic(&[0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0], 2));
        assert!(!is_periodic(&[0.0, 1.0, 2.0, 3.0], 2));
        assert!(!is_periodic(
            &[0.0, f64::NAN, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0],
            2
        ));
    }

    #[test]
    fn periodic_uniform_knots_are_evenly_spaced_with_the_domain_zero_to_one() {
        let knots = periodic_uniform(4, 3).unwrap();
        assert_eq!(knots.len(), 4 + 2 * 3 + 1);
        assert_eq!(knots[3], 0.0);
        assert_eq!(knots[7], 1.0);
        assert_eq!(knots[0], -0.75);
        assert_eq!(knots[10], 1.75);
        for w in knots.windows(2) {
            assert!((w[1] - w[0] - 0.25).abs() < 1e-15, "{knots:?}");
        }
        // the periodic contract, which the clamped validator (rightly) refuses
        assert!(is_periodic(&knots, 3));
        assert!(KnotVector::from_slice(&knots).unwrap().validate(3).is_err());
        for (count, degree) in [(3, 3), (5, 0), (1, 1), (usize::MAX / 2, 1), (usize::MAX, 3)] {
            assert!(
                periodic_uniform(count, degree).is_err(),
                "{count}, {degree}"
            );
        }
    }

    #[test]
    fn clamped_uniform_knots_clamp_both_ends_and_space_the_rest_evenly() {
        assert_eq!(
            clamped_uniform(4, 3).unwrap(),
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]
        );
        assert_eq!(
            clamped_uniform(5, 2).unwrap(),
            vec![0.0, 0.0, 0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0, 1.0, 1.0]
        );
        assert_eq!(clamped_uniform(2, 1).unwrap(), vec![0.0, 0.0, 1.0, 1.0]);
        for (count, degree) in [(3, 3), (5, 0), (1, 1)] {
            assert!(clamped_uniform(count, degree).is_err(), "{count}, {degree}");
        }
        for (count, degree) in [(7, 3), (12, 5)] {
            let knots = clamped_uniform(count, degree).unwrap();
            assert_eq!(knots.len(), count + degree + 1);
            KnotVector::from_slice(&knots)
                .unwrap()
                .validate(degree)
                .unwrap();
        }
    }

    #[test]
    fn joints_are_the_inner_knots_held_as_many_times_as_the_degree() {
        // Degree 2 on [0, 0, 0, 1, 1, 2, 2, 2]: 1 is held twice, the degree, so the curve is
        // 2 − 2 = 0 times differentiable there, a joint; the ends 0 and 2 are not inside.
        let twice = [0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 2.0];
        assert_eq!(joints(&twice, 2, [0.0, 2.0]), vec![1.0]);
        // A cubic with 1 held twice and 2 three times: 2 is a joint, and 1 is not (the curve is
        // 3 − 2 = 1 times differentiable there).
        let cubic = [
            0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 2.0, 3.0, 3.0, 3.0, 3.0,
        ];
        assert_eq!(joints(&cubic, 3, [0.0, 3.0]), vec![2.0]);
        // A knot held past the degree (3 times at degree 2: a break) is a joint too.
        let broken = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0];
        assert_eq!(joints(&broken, 2, [0.0, 2.0]), vec![1.0]);
        // A chain of three degree-7 pieces, its inner knots 1 and 2 held 7 times each: both are
        // joints, and only those strictly inside the interval count (on [1, 3] the one at 1 is
        // its start; on [0.5, 1.5] only 1 is inside).
        let mut chain = vec![0.0; 8];
        chain.extend([1.0; 7]);
        chain.extend([2.0; 7]);
        chain.extend([3.0; 8]);
        assert_eq!(joints(&chain, 7, [0.0, 3.0]), vec![1.0, 2.0]);
        assert_eq!(joints(&chain, 7, [1.0, 3.0]), vec![2.0]);
        assert_eq!(joints(&chain, 7, [0.5, 1.5]), vec![1.0]);
        // Degree 1, a polyline: every inner knot is a joint.
        let polyline = [0.0, 0.0, 1.0, 2.0, 3.0, 3.0];
        assert_eq!(joints(&polyline, 1, [0.0, 3.0]), vec![1.0, 2.0]);
        // No inner knot, or inner knots that are not numbers: none.
        let ends = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        assert!(joints(&ends, 2, [0.0, 1.0]).is_empty());
        let nan = [0.0, 0.0, f64::NAN, f64::NAN, 1.0, 1.0];
        assert!(joints(&nan, 1, [0.0, 1.0]).is_empty());
    }
    use super::*;

    use crate::nurbs::math::{CPoint, NOW};
    use crate::nurbs::srf_basic::Surface;

    /// The NURBS Book, example 2.3: U = {0,0,0,1,2,3,4,4,5,5,5}, p = 2.
    const EX23: [f64; 11] = [0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 4.0, 4.0, 5.0, 5.0, 5.0];

    fn kv(k: &[f64]) -> KnotVector<'_> {
        KnotVector::from_slice(k).unwrap()
    }

    #[test]
    fn construction_and_last_index() {
        let buf = [0.0, 0.0, 1.0, 1.0, 9.0];
        let mut k = KnotVector::new(&buf, 3).unwrap();
        assert_eq!(k.last_index(), 3);
        assert_eq!(k.knots(), &[0.0, 0.0, 1.0, 1.0]);
        k.set_last_index(1).unwrap();
        assert_eq!(k.knots(), &[0.0, 0.0]);
        k.set_last_index(4).unwrap();
        assert_eq!(k.knots(), &buf);
        assert!(k.set_last_index(5).is_err());
        assert!(KnotVector::new(&buf, 5).is_err());
        assert!(KnotVector::from_slice(&[]).is_err());
    }

    #[test]
    fn bounds_and_end_params() {
        let k = kv(&EX23);
        assert!(!k.is_param_out_of_bounds(0.0));
        assert!(!k.is_param_out_of_bounds(5.0));
        assert!(k.is_param_out_of_bounds(-1e-300));
        assert!(k.is_param_out_of_bounds(5.000_000_1));
        assert!(k.is_end_param(0.0));
        assert!(k.is_end_param(5.0));
        assert!(!k.is_end_param(2.5));
    }

    #[test]
    fn validate_clamped() {
        assert!(kv(&EX23).validate(2).is_ok());
        assert!(kv(&EX23).validate(3).is_err());
        // Decreasing interior knot.
        let bad = [0.0, 0.0, 0.0, 2.0, 1.0, 3.0, 3.0, 3.0];
        assert_eq!(
            kv(&bad).validate(2),
            Err(SolidError::nurbs(
                OP_VALIDATE,
                NurbsFailure::KnotsDecrease { index: 4 }
            ))
        );
        // Interior multiplicity p + 1.
        let mult = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0];
        assert!(kv(&mult).validate(2).is_err());
        // Unclamped.
        assert!(kv(&[0.0, 1.0, 2.0, 3.0, 4.0, 5.0]).validate(2).is_err());
        // Single knot, degree 0: no span (WR-24; upstream accepts it).
        assert!(kv(&[1.0]).validate(0).is_err());
    }

    #[test]
    fn spans() {
        let k = kv(&EX23);
        assert_eq!(k.find_span(2, 2.5, Side::Left).unwrap(), 4);
        assert_eq!(k.find_span(2, 2.0, Side::Left).unwrap(), 4);
        assert_eq!(k.find_span(2, 2.0, Side::Right).unwrap(), 3);
        assert_eq!(k.find_span(2, 5.0, Side::Left).unwrap(), 7);
        assert_eq!(k.find_span(2, 0.0, Side::Right).unwrap(), 2);
        assert_eq!(k.find_span(2, -3.0, Side::Left).unwrap(), 2);
        assert_eq!(k.find_span(2, 7.0, Side::Left).unwrap(), 7);
        assert_eq!(k.find_span_and_mult(2, 4.0, Side::Left).unwrap(), (7, 2));
        assert_eq!(k.find_span_and_mult(2, 4.0, Side::Right).unwrap(), (5, 2));
        assert_eq!(k.find_span_and_mult(2, 2.5, Side::Left).unwrap(), (4, 0));
        assert_eq!(k.find_span_and_mult(2, 5.0, Side::Left).unwrap(), (7, 3));
        assert_eq!(k.find_span_and_mult(2, 0.0, Side::Right).unwrap(), (2, 3));
        assert_eq!(k.span_count(2), 5);
        assert_eq!(k.span_count(20), 0);
    }

    #[test]
    fn degenerate_end_spans_are_skipped() {
        // Seven equal end knots for a cubic: zero-length end spans.
        let k = [0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0, 1.0];
        let kv = kv(&k);
        assert_eq!(kv.find_span(3, 0.0, Side::Left).unwrap(), 4);
        assert_eq!(kv.find_span(3, 1.0, Side::Left).unwrap(), 5);
    }

    #[test]
    fn basis_eval_nurbs_book() {
        let b = kv(&EX23).basis_eval(2, 2.5, Side::Left).unwrap();
        assert_eq!(b.span, 4);
        assert_eq!(b.values, vec![0.125, 0.75, 0.125]);
        let end = kv(&EX23).basis_eval(2, 5.0, Side::Left).unwrap();
        assert_eq!(end.span, 7);
        assert_eq!(end.values, vec![0.0, 0.0, 1.0]);
        let start = kv(&EX23).basis_eval(2, 0.0, Side::Right).unwrap();
        assert_eq!(start.span, 2);
        assert_eq!(start.values, vec![1.0, 0.0, 0.0]);
    }

    #[test]
    fn basis_eval_into_matches_basis_eval_bitwise() {
        let k = kv(&EX23);
        for s in -5..=55 {
            let u = f64::from(s) * 0.1;
            for side in [Side::Left, Side::Right] {
                for p in 0..=2 {
                    // a dirty buffer: every used entry must be overwritten
                    let mut n = [7.0_f64; MAX_DEGREE + 2];
                    let r = k.basis_eval_into(p, u, side, &mut n);
                    match k.basis_eval(p, u, side) {
                        Ok(b) => {
                            assert_eq!(r.unwrap(), b.span);
                            let bits: Vec<u64> = b.values.iter().map(|x| x.to_bits()).collect();
                            let got: Vec<u64> = n[..=p].iter().map(|x| x.to_bits()).collect();
                            assert_eq!(got, bits, "u={u} p={p}");
                        }
                        Err(e) => assert_eq!(r.unwrap_err(), e),
                    }
                }
            }
        }
        let mut short = [0.0; 2];
        assert!(k.basis_eval_into(2, 0.5, Side::Left, &mut short).is_err());
        let mut n = [0.0; MAX_DEGREE + 3];
        assert_eq!(
            k.basis_eval_into(MAX_DEGREE + 2, 0.5, Side::Left, &mut n)
                .unwrap_err(),
            k.basis_eval(MAX_DEGREE + 2, 0.5, Side::Left).unwrap_err()
        );
    }

    #[test]
    fn basis_eval_partition_of_unity() {
        let k = kv(&EX23);
        for s in 0..=50 {
            let u = f64::from(s) * 0.1;
            for side in [Side::Left, Side::Right] {
                let b = k.basis_eval(2, u, side).unwrap();
                let sum: f64 = b.values.iter().sum();
                assert!((sum - 1.0).abs() < 1e-14, "u={u} sum={sum}");
                for (j, v) in b.values.iter().enumerate() {
                    let i = b.span - 2 + j;
                    let single = k.basis_i_eval(i, 2, u, side).unwrap();
                    assert!((single - v).abs() < 1e-14, "u={u} i={i}");
                }
            }
        }
    }

    #[test]
    fn basis_eval_zero_span_errors() {
        // Too many equal interior knots with an unclamped start: zero delta, from either
        // side (the goldens' `zero_delta_eval{,_right}` cases).
        let k = [0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 2.0];
        for (u, side) in [(1.000_000_1, Side::Left), (0.999_999_9, Side::Right)] {
            let e = kv(&k).basis_eval(2, u, side).unwrap_err();
            assert_eq!(e.nurbs_failure(), Some(&NurbsFailure::Numerical), "{e}");
            assert_eq!(e.operation(), OP_BASIS_EVAL);
        }
    }

    #[test]
    fn basis_i_eval_errors() {
        let k = kv(&EX23);
        assert!(matches!(
            k.basis_i_eval(0, 2, -1.0, Side::Left),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::ParameterOutside { .. }))
        ));
        assert!(matches!(
            k.basis_i_eval(8, 2, 1.0, Side::Left),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::IndexOutOfRange { .. }))
        ));
        assert_eq!(k.basis_i_eval(0, 2, 0.0, Side::Left).unwrap(), 1.0);
        assert_eq!(k.basis_i_eval(7, 2, 5.0, Side::Left).unwrap(), 1.0);
        assert_eq!(k.basis_i_eval(6, 2, 5.0, Side::Left).unwrap(), 0.0);
    }

    #[test]
    fn basis_i_derivs_nurbs_book() {
        // N[4,2] on U(ex 2.3) at u = 2.5: N = 1/8, N' = 1/2, N'' = 1, N''' = 0.
        let d = kv(&EX23).basis_i_derivs(4, 2, 2.5, Side::Left, 3).unwrap();
        assert_eq!(d, vec![0.125, 0.5, 1.0, 0.0]);
        // Outside the support: zeros.
        let z = kv(&EX23).basis_i_derivs(0, 2, 2.5, Side::Left, 2).unwrap();
        assert_eq!(z, vec![0.0, 0.0, 0.0]);
        // Left derivative at the domain end.
        let e = kv(&EX23).basis_i_derivs(7, 2, 5.0, Side::Left, 1).unwrap();
        assert_eq!(e, vec![1.0, 2.0]);
    }

    #[test]
    fn basis_i_eval_rejects_excessive_degrees() {
        let k = kv(&EX23);
        for p in [k.last_index(), k.last_index() + 1, usize::MAX] {
            for side in [Side::Left, Side::Right] {
                assert_eq!(
                    k.basis_i_eval(0, p, 2.5, side),
                    Err(SolidError::nurbs(
                        OP_BASIS_I_EVAL,
                        NurbsFailure::IndexOutOfRange { index: 0, len: 0 }
                    ))
                );
                assert_eq!(
                    k.basis_i_eval(0, p, -1.0, side),
                    Err(SolidError::nurbs(
                        OP_BASIS_I_EVAL,
                        NurbsFailure::ParameterOutside {
                            parameter: -1.0,
                            lo: 0.0,
                            hi: 5.0
                        }
                    ))
                );
            }
        }
    }

    #[test]
    fn basis_i_derivs_rejects_excessive_degrees() {
        let k = kv(&EX23);
        for p in [k.last_index(), k.last_index() + 1, usize::MAX] {
            for side in [Side::Left, Side::Right] {
                assert_eq!(
                    k.basis_i_derivs(0, p, 2.5, side, 3),
                    Err(SolidError::nurbs(
                        OP_BASIS_I_DERIVS,
                        NurbsFailure::IndexOutOfRange { index: 0, len: 0 }
                    ))
                );
                assert_eq!(
                    k.basis_i_derivs(0, p, -1.0, side, 3),
                    Err(SolidError::nurbs(
                        OP_BASIS_I_DERIVS,
                        NurbsFailure::ParameterOutside {
                            parameter: -1.0,
                            lo: 0.0,
                            hi: 5.0
                        }
                    ))
                );
            }
        }
    }

    #[test]
    fn basis_i_quadratic_endpoints_and_derivatives() {
        let k = kv(&[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        assert_eq!(k.basis_i_eval(0, 2, 0.0, Side::Right).unwrap(), 1.0);
        assert_eq!(k.basis_i_eval(2, 2, 1.0, Side::Left).unwrap(), 1.0);
        assert_eq!(
            k.basis_i_derivs(0, 2, 0.0, Side::Right, 3).unwrap(),
            vec![1.0, -2.0, 2.0, 0.0]
        );
        assert_eq!(
            k.basis_i_derivs(2, 2, 1.0, Side::Left, 3).unwrap(),
            vec![1.0, 2.0, 2.0, 0.0]
        );
    }

    #[test]
    fn short_knot_vectors_error_instead_of_panicking() {
        let k = kv(&[0.0, 1.0]);
        for p in 0..4 {
            for side in [Side::Left, Side::Right] {
                for u in [-1.0, 0.0, 0.5, 1.0, 2.0, f64::NAN] {
                    let _ = k.find_span(p, u, side);
                    let _ = k.find_span_and_mult(p, u, side);
                    let _ = k.basis_eval(p, u, side);
                    let _ = k.basis_i_eval(0, p, u, side);
                    let _ = k.basis_i_derivs(0, p, u, side, 3);
                    let _ = k.validate(p);
                    let _ = k.span_count(p);
                }
            }
        }
        assert!(kv(&[0.0, 1.0]).basis_eval(1, 0.5, Side::Left).is_err());
        let big = vec![0.0; 2 * (MAX_DEGREE + 2) + 2];
        assert!(kv(&big)
            .basis_eval(MAX_DEGREE + 2, 0.5, Side::Left)
            .is_err());
    }

    #[test]
    fn wr24_degenerate_clamped_vectors_rejected() {
        let expected_err = Err(SolidError::nurbs(OP_VALIDATE, NurbsFailure::Knots));
        let degen_cases: [(&[f64], usize); 5] = [
            (&[2.0, 2.0, 2.0, 2.0], 3),
            (&[2.0, 2.0], 1),
            (&[1.0], 0),
            (&[0.0, 0.0, 0.0], 2),
            (&[f64::NAN], 0),
        ];
        for (knots, p) in degen_cases {
            let v = kv(knots);
            assert_eq!(v.span_count(p), 0, "{knots:?} p={p}");
            assert_eq!(v.validate(p), expected_err, "{knots:?} p={p}");
        }
    }

    #[test]
    fn wr24_valid_and_invalid_vectors_and_extreme_degree() {
        let expected_err = Err(SolidError::nurbs(OP_VALIDATE, NurbsFailure::Knots));

        // Valid clamped vectors of degree >= 1 pass.
        let valid_both: [(&[f64], usize); 3] = [
            (&[0.0, 0.0, 1.0, 1.0], 1),
            (&[0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0], 2),
            (&[0.0, 0.0, 0.0, 0.0, 2.0, 2.0, 2.0, 2.0], 3),
        ];
        for (knots, p) in valid_both {
            let v = kv(knots);
            assert_eq!(v.validate(p), Ok(()), "{knots:?} p={p}");
        }

        // Degree 0 single-span `[0.0, 1.0]` has no interior knots (`m = 1`): it is
        // accepted, whereas upstream's `ie <= m - p` loop runs `1 > p` at `i == m - p`.
        let v_deg0 = kv(&[0.0, 1.0]);
        assert_eq!(v_deg0.span_count(0), 1);
        assert_eq!(v_deg0.validate(0), Ok(()));

        // Invalid multiplicity, unclamped, unsorted, and NaN end-knot vectors fail.
        let invalid_both: [(&[f64], usize); 8] = [
            (&[0.0, 0.5, 1.0], 0),
            (&[0.0, 1.0, 2.0, 3.0], 1),
            (&[0.0, 0.0, 0.0, 1.0, 1.0], 1),
            (&[0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0], 2),
            (&[0.0, 0.0, 0.0, 2.0, 1.0, 3.0, 3.0, 3.0], 2),
            (&[f64::NAN, f64::NAN, 1.0, 1.0], 1),
            (&[0.0, 0.0, f64::NAN, f64::NAN], 1),
            (&[f64::NAN, 1.0], 0),
        ];
        for (knots, p) in invalid_both {
            let v = kv(knots);
            // the decreasing vector names the knot that is smaller than its predecessor
            let expected_err = if knots.get(3..5) == Some(&[2.0, 1.0][..]) {
                Err(SolidError::nurbs(
                    OP_VALIDATE,
                    NurbsFailure::KnotsDecrease { index: 4 },
                ))
            } else {
                expected_err.clone()
            };
            assert_eq!(v.validate(p), expected_err, "{knots:?} p={p}");
        }

        // Extreme degrees fail cleanly with `NurbsFailure::Knots` without arithmetic overflow.
        for p in [usize::MAX / 2, usize::MAX - 1, usize::MAX] {
            let v = kv(&[0.0, 0.0, 1.0, 1.0]);
            assert_eq!(v.validate(p), expected_err, "p={p}");
        }

        // `nurbs::srf_basic::Surface::is_valid` checks both knot vectors the same way.
        let bilinear = Surface::new(
            vec![
                vec![
                    CPoint::new(0.0, 0.0, 0.0, NOW),
                    CPoint::new(0.0, 1.0, 0.0, NOW),
                ],
                vec![
                    CPoint::new(1.0, 0.0, 0.0, NOW),
                    CPoint::new(1.0, 1.0, 0.0, NOW),
                ],
            ],
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        assert_eq!(bilinear.is_valid(), Ok(()));

        let constant_patch = Surface::new(
            vec![vec![CPoint::new(0.0, 0.0, 0.0, NOW)]],
            0,
            0,
            vec![0.0, 1.0],
            vec![0.0, 1.0],
        )
        .unwrap();
        assert_eq!(constant_patch.is_valid(), Ok(()));

        let bad_surface = Surface::new(
            vec![vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(0.0, 1.0, 0.0, NOW),
            ]],
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        assert_eq!(bad_surface.is_valid(), expected_err);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
