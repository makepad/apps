
    use super::*;
    use crate::nurbs::math::NOW;

    fn cp(x: f64, y: f64, z: f64) -> CPoint {
        CPoint::new(x, y, z, NOW)
    }

    #[test]
    fn pascal_table_matches_upstream_rows() {
        assert_eq!(PASCAL_TRI[17][8], 24310);
        assert_eq!(
            PASCAL_TRI[4],
            [1, 4, 6, 4, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
        );
        assert!(binomial(18, 0).is_err());
    }

    #[test]
    fn elevation_matrix_rows_sum_to_one() {
        let dm = elevation_matrix(3, 2).unwrap();
        for i in 0..=5usize {
            let mut s = 0.0;
            for j in i.saturating_sub(2)..=i.min(3) {
                s += dm.get(i, j).unwrap();
            }
            assert!((s - 1.0).abs() < 1e-15, "row {i}: {s}");
        }
        assert!(elevation_matrix(10, 8).is_err());
    }

    #[test]
    fn elevate_keeps_ends_and_shape() {
        let pw = [cp(0.0, 0.0, 0.0), cp(1.0, 2.0, 0.0), cp(3.0, 0.0, 1.0)];
        let mut qw = vec![CPoint::ZERO; 4];
        elevate_degree(&pw, 2, 1, &RealMatrix::null(), 0, 3, &mut qw).unwrap();
        assert_eq!(qw[0], pw[0]);
        assert_eq!(qw[3], pw[2]);
        // Q1 = 1/3 P0 + 2/3 P1
        assert!((qw[1].x - 2.0 / 3.0).abs() < 1e-15);
    }

    #[test]
    fn one_basis_partition_of_unity() {
        let s: f64 = (0..=5).map(|i| eval_one_basis(5, i, 0.3).unwrap()).sum();
        assert!((s - 1.0).abs() < 1e-14);
        assert!(eval_one_basis(3, 4, 0.5).is_err());
        assert!(eval_one_basis(3, 1, 1.5).is_err());
        assert!(eval_one_basis(3, 1, f64::NAN).unwrap().is_nan());
    }

    #[test]
    fn split_and_length_of_line() {
        let pw = [cp(0.0, 0.0, 0.0), cp(1.0, 0.0, 0.0), cp(3.0, 0.0, 0.0)];
        let (l, r) = split(&pw, 2, 0.5).unwrap();
        assert_eq!(l[0], pw[0]);
        assert_eq!(r[2], pw[2]);
        assert_eq!(l[2], r[0]);
        let len = calc_length(&pw, 2, 1e-9).unwrap();
        assert!((len - 3.0).abs() < 1e-12);
    }

    #[test]
    fn arc_length_recursion_limit() {
        let pw = [cp(0.0, 0.0, 0.0), cp(1.0, 1.0, 0.0), cp(2.0, 0.0, 0.0)];
        assert!(matches!(
            calc_length(&pw, 2, 0.0),
            Err(SolidError::NotConverged { .. })
        ));
    }

    #[test]
    fn reduce_elevated_curve_is_exact() {
        let pw = [
            cp(0.0, 0.0, 0.0),
            cp(1.0, 2.0, 0.0),
            cp(3.0, 0.0, 1.0),
            cp(4.0, 1.0, 2.0),
        ];
        for t in [1usize, 2] {
            let mut qw = vec![CPoint::ZERO; 4 + t];
            elevate_degree(&pw, 3, t, &RealMatrix::null(), 0, 3 + t, &mut qw).unwrap();
            let mut cur = qw;
            for p in (4..=3 + t).rev() {
                let red = reduce_degree(&cur, p, &degree_reduce_coefs(p).unwrap()).unwrap();
                assert!(red.err < 1e-12);
                cur = red.qw;
            }
            for (a, b) in cur.iter().zip(&pw) {
                assert!((a.x - b.x).abs() < 1e-12 && (a.y - b.y).abs() < 1e-12);
            }
        }
        assert!(reduce_degree(&pw, 1, &degree_reduce_coefs(1).unwrap()).is_err());
    }

    #[test]
    fn extend_line_continues_it() {
        let pw = [cp(0.0, 0.0, 0.0), cp(1.0, 0.0, 0.0)];
        let q = crv_extend(&pw, 1, ExtendAt::End, false).unwrap();
        assert_eq!(q[0], pw[1]);
        assert_eq!(q[1].x, 2.0);
        let q = crv_extend(&pw, 1, ExtendAt::Start, false).unwrap();
        assert_eq!(q[1], pw[0]);
        assert_eq!(q[0].x, -1.0);
    }

    #[test]
    fn crv_extend_huge_degree_rejects_short_input() {
        let pw = [cp(1.0, 2.0, 3.0)];
        for input in [&pw[..0], &pw[..]] {
            for p in [usize::MAX - 1, usize::MAX] {
                for whr in [ExtendAt::Start, ExtendAt::End] {
                    for rev in [false, true] {
                        assert!(matches!(
                            crv_extend(input, p, whr, rev),
                            Err(SolidError::InvalidInput { .. })
                        ));
                    }
                }
            }
        }
    }

    #[test]
    fn crv_extend_requires_complete_prefix() {
        let pw = [cp(0.0, 0.0, 0.0), cp(1.0, 2.0, 3.0)];
        for input in [&pw[..0], &pw[..1], &pw[..]] {
            for whr in [ExtendAt::Start, ExtendAt::End] {
                for rev in [false, true] {
                    assert!(matches!(
                        crv_extend(input, 2, whr, rev),
                        Err(SolidError::InvalidInput { .. })
                    ));
                }
            }
        }
    }

    #[test]
    fn crv_extend_degree_zero_preserves_point() {
        let pw = [cp(1.0, 2.0, 3.0)];
        for whr in [ExtendAt::Start, ExtendAt::End] {
            for rev in [false, true] {
                assert_eq!(crv_extend(&pw, 0, whr, rev).unwrap(), pw);
                assert!(matches!(
                    crv_extend(&[], 0, whr, rev),
                    Err(SolidError::InvalidInput { .. })
                ));
            }
        }
    }

    #[test]
    fn crv_extend_degree_seventeen_reverses_and_ignores_extra_points() {
        let mut pw: Vec<_> = (0..18)
            .map(|i| cp(f64::from(i), f64::from(i % 3), f64::from(i % 5)))
            .collect();
        pw.push(cp(999.0, -999.0, 123.0));
        for whr in [ExtendAt::Start, ExtendAt::End] {
            // NL_Bezier.cpp:5417-5558 seeds the chosen endpoint and builds
            // outward from it. Without rev, the point at distance i from the
            // seed is sum_j C(i,j) * 2^(i-j) * (-1)^j * P[j] (Start), or
            // the same sum using P[17-j] (End). Check the seed, the first
            // point that differs from rev for this fixture, and the far end.
            // These integer-valued sums are exactly representable in f64.
            let forward = crv_extend(&pw[..18], 17, whr, false).unwrap();
            assert_eq!(forward.len(), 18);
            match whr {
                ExtendAt::Start => {
                    assert_eq!(forward[17], pw[0]);
                    assert_eq!(forward[13], cp(-4.0, 17.0, -4.0));
                    assert_eq!(forward[0], cp(-17.0, -17_539_616.0, 49_838_048.0));
                }
                ExtendAt::End => {
                    assert_eq!(forward[0], pw[17]);
                    assert_eq!(forward[4], cp(21.0, -15.0, -29.0));
                    assert_eq!(forward[17], cp(34.0, 17_539_618.0, 22_894_754.0));
                }
            }
            let reversed = crv_extend(&pw[..18], 17, whr, true).unwrap();
            assert_eq!(reversed.len(), 18);
            // The rev branches instead scale Dw by -1 (Start) or by
            // alternating +1/-1 (End). Substitution in the binomial recurrence
            // gives Q[j] = 2 * endpoint - P[j], NOT forward[17-j] or -P[j].
            // Check every coordinate, including the unchanged unit weight.
            for (j, point) in reversed.iter().enumerate() {
                let j = i32::try_from(j).unwrap();
                let (x, y, z) = match whr {
                    ExtendAt::Start => (-j, -(j % 3), -(j % 5)),
                    ExtendAt::End => (34 - j, 4 - j % 3, 4 - j % 5),
                };
                assert_eq!(*point, cp(f64::from(x), f64::from(y), f64::from(z)));
            }
            // Only P[0..=17] participates: P[18] is dropped, not clamped
            // into the endpoint or included in either recurrence.
            for rev in [false, true] {
                assert_eq!(
                    crv_extend(&pw, 17, whr, rev).unwrap(),
                    crv_extend(&pw[..18], 17, whr, rev).unwrap()
                );
            }
        }
    }

    #[test]
    fn product_of_functions() {
        // (1-u+u) * (2(1-u) + 4u) = 2 + 2u -> Bezier deg 2 coefficients [2, 3, 4]
        let mut fg = [0.0; 3];
        func_multiply_func(
            &[1.0, 1.0],
            1,
            &[2.0, 4.0],
            1,
            &RealMatrix::null(),
            0,
            2,
            &mut fg,
        )
        .unwrap();
        assert_eq!(fg, [2.0, 3.0, 4.0]);
        assert!(
            func_multiply_func(&[1.0], 0, &[1.0], 0, &RealMatrix::null(), 1, 0, &mut fg).is_err()
        );
    }

    #[test]
    fn srf_extend_requires_bezier_direction() {
        let net = vec![
            vec![cp(0.0, 0.0, 0.0), cp(0.0, 1.0, 0.0)],
            vec![cp(1.0, 0.0, 0.0), cp(1.0, 1.0, 0.0)],
        ];
        let sur = Surface::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let e = srf_extend_4d(&sur, Direction::V, ExtendAt::End, false).unwrap();
        assert_eq!(e.cpt(0, 1).unwrap().y, 2.0);
        assert!(srf_extend_4d(&sur, Direction::UV, ExtendAt::End, false).is_err());
    }

    /// Fuzz regression: degrees beyond upstream's `short` `NL_DEGREE` used to size
    /// allocations (capacity overflow / out-of-memory abort).
    #[test]
    fn huge_degree_is_an_error_not_an_allocation() {
        for p in [
            MAX_SHORT_DEGREE + 1,
            1 << 31,
            1 << 32,
            i64::MAX as usize,
            usize::MAX,
        ] {
            assert!(matches!(
                eval_one_basis(p, 0, 0.5),
                Err(SolidError::InvalidInput { .. })
            ));
            assert!(matches!(
                degree_reduce_coefs(p),
                Err(SolidError::InvalidInput { .. })
            ));
            let pw = [CPoint::ZERO; 3];
            let c = degree_reduce_coefs(2).unwrap();
            assert!(matches!(
                reduce_degree(&pw, p, &c),
                Err(SolidError::InvalidInput { .. })
            ));
        }
        assert!(degree_reduce_coefs(MAX_SHORT_DEGREE).is_ok());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
