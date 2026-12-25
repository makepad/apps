
    use super::*;

    fn kv(k: &[f64]) -> KnotVector<'_> {
        KnotVector::from_slice(k).unwrap()
    }

    /// The union at a resolution: knots of different vectors closer than it become the least
    /// of them (moved in place, no copy inserted), equal knots keep their bits, knots that far
    /// apart or farther are both kept; the knot fix-up then moves none of the union's knots.
    #[test]
    fn the_resolved_union_merges_only_knots_closer_than_the_resolution() {
        let res = crate::math::EFF_ZERO_PARAM;
        let ends = |mid: &[f64]| {
            let mut k = vec![0.0; 4];
            k.extend_from_slice(mid);
            k.extend([1.0; 4]);
            k
        };
        let third = 0.1 + 0.2; // 0.30000000000000004, kept bit for bit
        let mut knots = vec![
            ends(&[third, 0.5, 0.7]),
            ends(&[third, 0.5 + 1e-9, 0.7 + 2.0 * res]),
        ];
        let insert = compatible_knot_vectors_resolved(&mut knots, res).unwrap();
        // 0.5 + 1e-9 moved to 0.5; 0.7 and 0.7 + 2 res each inserted into the other
        assert_eq!(knots[0], ends(&[third, 0.5, 0.7]));
        assert_eq!(knots[1], ends(&[third, 0.5, 0.7 + 2.0 * res]));
        assert_eq!(insert, vec![vec![0.7 + 2.0 * res], vec![0.7]]);
        let mut union = ends(&[third, 0.5, 0.7, 0.7 + 2.0 * res]);
        let made = union.clone();
        crate::nurbs::nurbs_crv::fixup_knot_vector(&mut union, res);
        assert_eq!(
            union, made,
            "the knot fix-up moves none of the union's knots"
        );
        // the exact union keeps both close knots, which the fix-up then moves
        let mut exact = vec![ends(&[0.5]), ends(&[0.5 + 1e-9])];
        assert_eq!(
            compatible_knot_vectors_exact(&mut exact).unwrap(),
            vec![vec![0.5 + 1e-9], vec![0.5]]
        );
        let mut both = ends(&[0.5, 0.5 + 1e-9]);
        let kept = both.clone();
        crate::nurbs::nurbs_crv::fixup_knot_vector(&mut both, res);
        assert_ne!(both, kept);
    }

    #[test]
    fn derivs_partition_of_unity_and_zero_derivative_sum() {
        let k = [0.0, 0.0, 0.0, 0.0, 0.3, 0.5, 0.5, 0.7, 1.0, 1.0, 1.0, 1.0];
        let b = basis_derivs(&kv(&k), 3, 0.42, Side::Left, 5).unwrap();
        assert_eq!(b.span, 4);
        assert_eq!(b.derivs.len(), 6);
        let sum: f64 = b.derivs[0].iter().sum();
        assert!((sum - 1.0).abs() < 1e-14);
        for row in &b.derivs[1..=3] {
            let s: f64 = row.iter().sum();
            assert!(s.abs() < 1e-9, "{s}");
        }
        assert!(b.derivs[4].iter().chain(&b.derivs[5]).all(|&v| v == 0.0));
    }

    #[test]
    fn derivs_match_single_function_derivs() {
        let k = [0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 4.0, 4.0, 5.0, 5.0, 5.0];
        let knt = kv(&k);
        let b = basis_derivs(&knt, 2, 2.5, Side::Left, 2).unwrap();
        for r in 0..=2 {
            let one = knt
                .basis_i_derivs(b.span - 2 + r, 2, 2.5, Side::Left, 2)
                .unwrap();
            for (d, v) in one.iter().enumerate() {
                assert!((v - b.derivs[d][r]).abs() < 1e-12);
            }
        }
    }

    #[test]
    fn derivs_degree_zero_and_errors() {
        let k = [0.0, 1.0, 2.0];
        let b = basis_derivs(&kv(&k), 0, 0.5, Side::Left, 2).unwrap();
        assert_eq!(b.derivs, vec![vec![1.0], vec![0.0], vec![0.0]]);
        // Too short for the degree.
        assert!(matches!(
            basis_derivs(&kv(&[0.0, 1.0]), 3, 0.5, Side::Left, 1),
            Err(SolidError::InvalidInput { .. })
        ));
        // Factor overflow (13!/0! does not fit an i32) is rejected.
        let mut long = vec![0.0; 14];
        long.extend(vec![1.0; 14]);
        assert!(matches!(
            basis_derivs(&kv(&long), 13, 0.5, Side::Left, 13),
            Err(SolidError::InvalidInput { .. })
        ));
        // ... including the unused final product (13!/2! at k = 10).
        assert!(basis_derivs(&kv(&long), 13, 0.5, Side::Left, 10).is_err());
        assert!(basis_derivs(&kv(&long), 13, 0.5, Side::Left, 9).is_ok());
    }

    /// A derivative order too large to allocate is `NL_MEM_ERR`, as upstream's
    /// `N_AllocReal2dArray`, not a capacity-overflow panic or an abort (issue #206).
    #[test]
    fn derivs_huge_order_is_memory_error() {
        let k = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        for der in [1 << 56, 1 << 60, i64::MAX as usize, usize::MAX / 2] {
            assert!(
                matches!(
                    basis_derivs(&kv(&k), 3, 0.5, Side::Left, der),
                    Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Memory))
                ),
                "der = {der}"
            );
        }
    }

    #[test]
    fn derivs_representable_order_and_square_workspace_are_bounded() {
        let cubic = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        // Previously each reservation could succeed under overcommit (>100 GiB).
        assert!(matches!(
            basis_derivs(&kv(&cubic), 3, 0.5, Side::Left, 2_147_483_648),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Memory))
        ));
        assert!(matches!(
            basis_derivs(&kv(&cubic), 3, 0.5, Side::Left, usize::MAX),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Memory))
        ));
        let mut square = vec![0.0; 1024];
        square.extend(vec![1.0; 1024]);
        // A tiny output does not excuse the square workspace from the budget.
        assert!(matches!(
            basis_derivs(&kv(&square), 1023, 0.5, Side::Left, 0),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Memory))
        ));
    }

    #[test]
    fn derivs_budget_includes_metadata_and_all_workspace_at_boundary() {
        let row = size_of::<f64>() + size_of::<Vec<f64>>();
        let workspace = 3 * row + 2 * size_of::<f64>();
        let max_rows = (BASIS_DERIVS_MAX_BYTES - workspace) / row;
        assert!(check_derivs_allocation(max_rows, 1, "test").is_ok());
        for (rows, w) in [
            (max_rows + 1, 1),
            (BASIS_DERIVS_MAX_BYTES / size_of::<f64>(), 1),
            (1, 1024),
            (usize::MAX, 1),
            (1, usize::MAX),
            (usize::MAX / 2, 2),
        ] {
            assert!(
                matches!(
                    check_derivs_allocation(rows, w, "test"),
                    Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Memory))
                ),
                "rows={rows}, w={w}"
            );
        }
    }

    #[test]
    fn derivs_bounded_high_orders_preserve_full_output_shape() {
        for (knots, p) in [
            (&[0.0, 1.0][..], 0),
            (&[0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0][..], 3),
        ] {
            let b = basis_derivs(&kv(knots), p, 0.5, Side::Left, 4096).unwrap();
            assert_eq!(b.derivs.len(), 4097);
            assert!(b.derivs.iter().all(|row| row.len() == p + 1));
            assert!(b.derivs.iter().skip(p + 1).flatten().all(|&v| v == 0.0));
            assert_eq!(b.derivs[0].iter().sum::<f64>(), 1.0);
        }
    }

    /// A row allocation that fails after earlier ones succeeded is `NL_MEM_ERR` too, not
    /// an abort (review of PR #214).
    #[test]
    fn zeros2_row_failure_midway_is_memory_error() {
        for fail_at in 1..=4 {
            let mut calls = 0;
            let got = zeros2_with(4, 4, "test", |r, n| {
                calls += 1;
                if calls == fail_at {
                    // A real reservation error, without allocating.
                    Vec::<f64>::new().try_reserve(usize::MAX)
                } else {
                    r.try_reserve_exact(n)
                }
            });
            assert!(
                matches!(
                    got,
                    Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Memory))
                ),
                "fail_at = {fail_at}"
            );
            assert_eq!(calls, fail_at);
        }
        assert_eq!(zeros2(4, 3, "test").unwrap(), vec![vec![0.0; 3]; 4]);
    }

    fn assert_cause<T: core::fmt::Debug>(
        got: Result<T>,
        cause: &NurbsFailure,
        kind: crate::error::ErrorKind,
    ) {
        let e = got.unwrap_err();
        assert_eq!(e.nurbs_failure(), Some(cause), "{e:?}");
        assert_eq!(e.kind(), kind, "{e:?}");
    }

    /// The negative cases of the NLib fixtures (`global_max_{zero,big}_tol`, the
    /// `DropCurveCurve` index sweep), plus a zero-length span, as typed causes (#21871).
    #[test]
    fn maxima_and_derivs_name_their_cause() {
        use crate::error::ErrorKind::{Failed, InvalidInput, NotConverged};
        use NurbsFailure::{Index, Numerical};
        // A tolerance the Newton iteration can never meet: 0, or above the maximum.
        let k = [0.0, 0.0, 0.0, 1.0, 3.0, 3.0, 3.0];
        for tol in [0.0, 0.9] {
            assert_cause(
                find_global_max(&kv(&k), 1, 2, tol),
                &NurbsFailure::NotConverged,
                NotConverged,
            );
        }
        assert_cause(
            find_all_span_maxima(&kv(&k), 1, 2, 0.0),
            &NurbsFailure::NotConverged,
            NotConverged,
        );
        // Index past the last basis function of a linear knot vector.
        let line = [0.0, 0.0, 84.578_121_761_980_9, 84.578_121_761_980_9];
        assert_cause(
            find_global_max(&kv(&line), 2, 1, 1e-12),
            &Index,
            InvalidInput,
        );
        assert_cause(
            find_all_span_maxima(&kv(&line), 2, 1, 1e-12),
            &Index,
            InvalidInput,
        );
        // A support so wide the second derivative underflows to zero.
        let wide = [0.0, 0.0, 0.0, 1e200, 3e200, 3e200, 3e200];
        assert_cause(find_global_max(&kv(&wide), 1, 2, 0.0), &Numerical, Failed);
        // A span shorter than the 1e-24 knot-difference guard.
        let tiny = [0.0, 0.0, 0.0, 1e-30, 1e-30, 1e-30];
        assert_cause(
            basis_derivs(&kv(&tiny), 2, 5e-31, Side::Left, 1),
            &Numerical,
            Failed,
        );
    }

    #[test]
    fn global_max_cubic_bezier_middle() {
        // N[1,3] of the cubic Bezier basis peaks at u = 1/3 with 4/9.
        let k = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let (max, u) = find_global_max(&kv(&k), 1, 3, 1e-12).unwrap();
        assert!((u - 1.0 / 3.0).abs() < 1e-9);
        assert!((max - 4.0 / 9.0).abs() < 1e-12);
        // Index out of range.
        assert!(matches!(
            find_global_max(&kv(&k), 4, 3, 1e-12),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Index))
        ));
        // Linear and p-fold knots.
        assert_eq!(find_global_max(&kv(&k), 0, 1, 1e-9).unwrap(), (1.0, 0.0));
        assert_eq!(find_global_max(&kv(&k), 0, 3, 1e-9).unwrap(), (1.0, 0.0));
    }

    #[test]
    fn global_max_stalled_step_is_an_error() {
        let k = [
            1e17,
            1e17,
            1e17,
            1e17 + 16.0,
            1e17 + 32.0,
            1e17 + 32.0,
            1e17 + 32.0,
        ];
        assert!(matches!(
            find_global_max(&kv(&k), 1, 2, 1e-12),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn span_maxima_shapes() {
        let k = [0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 3.0, 3.0];
        let sm = find_all_span_maxima(&kv(&k), 1, 2, 1e-12).unwrap();
        assert_eq!(sm.min.len(), 3);
        assert_eq!(sm.max.len(), 3);
        assert!(sm.max.iter().all(|&v| v <= 1.0));
        let lin = find_all_span_maxima(&kv(&k), 1, 1, 1e-12).unwrap();
        assert_eq!(lin.max, vec![1.0, 1.0]);
    }

    #[test]
    fn reparam_maps_ends_and_inner() {
        let mut k = vec![2.0, 2.0, 3.0, 4.0, 6.0, 6.0];
        reparam(&mut k, 1, Interval::new(0.0, 1.0)).unwrap();
        assert_eq!(k, vec![0.0, 0.0, 0.25, 0.5, 1.0, 1.0]);
        let before = k.clone();
        reparam(&mut k, 1, Interval::new(0.0, 1.0)).unwrap();
        assert_eq!(k, before);
        assert!(reparam(&mut [0.0, 1.0], 2, Interval::new(0.0, 2.0)).is_err());
        assert!(reparam(&mut [], 0, Interval::new(0.0, 2.0)).is_err());
    }

    #[test]
    fn compatible_doc_example() {
        // Example from the upstream N_GetCompatibleKnotVector documentation.
        let mut k = vec![
            vec![0., 0., 0., 0.2, 0.5, 0.5, 1., 1., 1.],
            vec![
                0., 0., 0., 0., 0.2, 0.2, 0.4, 0.4, 0.4, 0.7, 0.7, 1., 1., 1., 1.,
            ],
            vec![0., 0., 0., 0.3, 0.3, 0.3, 0.8, 0.8, 1., 1., 1.],
        ];
        let x = compatible_knot_array(&mut k).unwrap();
        // Multiplicities are carried over (unlike the doc comment says).
        assert_eq!(
            x[0],
            vec![0.0, 0.2, 0.3, 0.3, 0.3, 0.4, 0.4, 0.4, 0.7, 0.7, 0.8, 0.8, 1.0]
        );
        assert!(x.iter().all(|v| v.windows(2).all(|w| w[0] <= w[1])));
    }

    #[test]
    fn compatible_tolerant_merge_and_endless() {
        let mut k = vec![
            vec![0., 0., 0.40200000001, 0.40200000001, 1., 1.],
            vec![0., 0., 0.402, 1., 1.],
        ];
        let x = compatible_knot_vectors_to_tol(&mut k, 1e-7).unwrap();
        assert_eq!(k[0][2], k[1][2]);
        assert_eq!(x[1], vec![k[1][2]]);
        assert!(x[0].is_empty());
        let mut k = vec![vec![0., 0., 1., 1.]];
        assert!(matches!(
            compatible_knot_vectors_to_tol(&mut k, 0.0),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(compatible_knot_vectors_to_tol(&mut [], 1e-8).is_err());
        let mut single = vec![vec![1.0]];
        assert_eq!(
            compatible_knot_vectors_to_tol(&mut single, 0.0).unwrap(),
            vec![Vec::<f64>::new()]
        );
    }

    #[test]
    fn compatible_different_ranges_is_input_error() {
        // Upstream assumes a common parameter range: the shorter vector runs out.
        let mut k = vec![vec![0., 0., 1., 1.], vec![0., 0., 0.5, 2., 2.]];
        assert!(matches!(
            compatible_knot_array(&mut k),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
    }

    #[test]
    fn make_compatible_doc_example() {
        let mut r = vec![0., 0., 0., 0., 0.3, 0.5, 0.5, 0.7, 1., 1., 1., 1.];
        let mut s = vec![0., 0., 0., 0.2, 0.2, 0.5, 0.6, 1., 1., 1.];
        let (xr, xs) = make_knots_compatible(&mut r, &mut s, 3, 2).unwrap();
        assert_eq!(xr, vec![0.2, 0.6]);
        assert_eq!(xs, vec![0.3, 0.7]);
    }

    #[test]
    fn make_compatible_rescales_shorter_range() {
        let mut r = vec![0., 0., 1., 2., 2.];
        let mut s = vec![0., 0., 0.25, 1., 1.];
        let (xr, xs) = make_knots_compatible(&mut r, &mut s, 1, 1).unwrap();
        assert_eq!(s, vec![0., 0., 0.5, 2., 2.]);
        assert_eq!(xr, vec![0.5]);
        assert_eq!(xs, vec![1.0]);
        let mut a = vec![0., f64::NAN, 1.];
        let mut b = vec![0., 0.5, 1.];
        assert!(make_knots_compatible(&mut a, &mut b, 0, 0).is_err());
    }

    #[test]
    fn make_compatible_huge_degree_is_an_error_not_a_panic() {
        let mut r = vec![1., 1., 1., 1., 2., 2., 2., 2.];
        let mut s = vec![1., 2.];
        let huge = usize::try_from(i64::MAX).unwrap();
        for (p, q) in [(3, huge), (huge, 0), (usize::MAX, 3)] {
            assert!(matches!(
                make_knots_compatible(&mut r, &mut s, p, q),
                Err(SolidError::InvalidInput { .. })
            ));
        }
        let k = [0., 0., 1., 1.];
        assert!(find_global_max(&kv(&k), 0, usize::MAX, 1e-9).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
