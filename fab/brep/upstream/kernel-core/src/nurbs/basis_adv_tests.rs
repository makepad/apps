
    use super::*;
    use crate::nurbs::basis_basic::basis_derivs;

    fn kv(k: &[f64]) -> KnotVector<'_> {
        KnotVector::from_slice(k).unwrap()
    }

    #[test]
    fn mult_merge_keeps_multiplicities() {
        let mut r = vec![0., 0., 0., 0.3, 0.5, 0.5, 1., 1., 1.];
        let mut s = vec![0., 0., 0., 0.2, 0.5, 0.7, 0.7, 1., 1., 1.];
        let (xr, xs) = compatible_knot_array_mult(&mut r, &mut s, 2).unwrap();
        assert_eq!(xr, vec![0.2, 0.7, 0.7]);
        assert_eq!(xs, vec![0.3, 0.5]);
    }

    #[test]
    fn mult_merge_rescales_shorter_range() {
        let mut r = vec![0., 0., 1., 2., 2.];
        let mut s = vec![0., 0., 0.25, 1., 1.];
        let (xr, xs) = compatible_knot_array_mult(&mut r, &mut s, 1).unwrap();
        assert_eq!(s, vec![0., 0., 0.5, 2., 2.]);
        assert_eq!(xr, vec![0.5]);
        assert_eq!(xs, vec![1.0]);
        let mut a = vec![0., 0., f64::NAN, 1., 1.];
        let mut b = vec![0., 0., 0.5, 1., 1.];
        assert!(matches!(
            compatible_knot_array_mult(&mut a, &mut b, 1),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn insert_merges_and_checks_range() {
        let r = [0., 0., 0., 0.5, 1., 1., 1.];
        let s = insert_knots(&r, 2, &[0.25, 0.5, 0.75]).unwrap();
        assert_eq!(s, vec![0., 0., 0., 0.25, 0.5, 0.5, 0.75, 1., 1., 1.]);
        assert!(matches!(
            insert_knots(&r, 2, &[0.0, 0.5]),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Knots))
        ));
        assert!(matches!(
            insert_knots(&r, 2, &[0.5, 1.0]),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Knots))
        ));
        assert!(matches!(
            insert_knots(&r, 2, &[]),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(insert_knots(&[0.0, 1.0], 3, &[0.5]).is_err());
    }

    #[test]
    fn increase_mult_repeats_inner_knots() {
        let u = [0., 0., 0., 0., 0.3, 0.5, 0.5, 1., 1., 1., 1.];
        assert_eq!(increase_knot_mult(&u, 3, 1).unwrap(), vec![0.3, 0.5]);
        // The fixture's `edge_inc_mult_err`: a caller's knots, so `InvalidInput` (#21871).
        assert!(matches!(
            increase_knot_mult(&u, 3, 2),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Knots))
                && e.kind() == crate::error::ErrorKind::InvalidInput
        ));
        assert_eq!(
            increase_knot_mult(&[0., 0., 1., 1.], 1, 5).unwrap(),
            Vec::<f64>::new()
        );
    }

    #[test]
    fn compatible_mult_rejects_degree_that_overflows_signed_index() {
        let Ok(p) = usize::try_from(i64::MAX) else {
            return;
        };
        let mut r = [0.0, 0.0, 1.0, 1.0];
        let mut s = r;
        assert!(matches!(
            compatible_knot_array_mult(&mut r, &mut s, p),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn increase_mult_rejects_degree_that_overflows_signed_index() {
        let Ok(p) = usize::try_from(i64::MAX) else {
            return;
        };
        assert!(matches!(
            increase_knot_mult(&[0.0, 0.0, 1.0, 1.0], p, 1),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn increase_mult_rejects_increment_that_overflows_signed_sum() {
        let Ok(t) = usize::try_from(i64::MAX) else {
            return;
        };
        for (u, p) in [
            (&[0.0, 0.0, 0.5, 1.0, 1.0][..], 1),
            (&[0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0][..], 2),
        ] {
            // A single inner knot overflows the final +1; a repeated knot
            // overflows the preceding addition of t as well.
            assert!(matches!(
                increase_knot_mult(u, p, t),
                Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Knots))
            ));
        }
    }

    #[test]
    fn derivs_array_matches_single_derivs() {
        let k = [0.0, 0.0, 0.0, 0.0, 0.3, 0.5, 0.5, 0.7, 1.0, 1.0, 1.0, 1.0];
        let knt = kv(&k);
        let u = [0.0, 0.1, 0.3, 0.42, 0.5, 0.6, 0.99, 1.0];
        for side in [Side::Left, Side::Right] {
            let arr = basis_derivs_array(&knt, 3, &u, side, 4).unwrap();
            assert_eq!(arr.derivs.len(), 5);
            for (j, &uj) in u.iter().enumerate() {
                let one = basis_derivs(&knt, 3, uj, side, 4).unwrap();
                assert_eq!(one.span, arr.spans[j], "u = {uj}");
                for kd in 0..=4 {
                    for i in 0..=3 {
                        let (a, b) = (arr.derivs[kd][i][j], one.derivs[kd][i]);
                        assert!((a - b).abs() <= 1e-9 * a.abs().max(1.0), "{a} {b}");
                    }
                }
            }
        }
    }

    #[test]
    fn derivs_array_refuses_runaway_derivative_storage() {
        // The saved fuzz input reached a successful virtual reservation, then
        // tried to materialize billions of nested vectors on macOS.
        let knots = [
            -0.6825879003318405,
            1.7695994926457606,
            4.848088756954498,
            6.2545297135587035,
            18.924315562186447,
            19.636574334775027,
            22.704326541087685,
            26.36179241269924,
        ];
        let u = [
            4.848088756954498,
            11.33749281771211,
            17.706121534281504,
            18.584008024367456,
            18.924315562186447,
            19.63657433477503,
        ];
        for der in [1usize << 31, usize::MAX] {
            assert!(matches!(
                basis_derivs_array(&kv(&knots), 3, &u, Side::Right, der),
                Err(SolidError::InvalidInput {
                    operation: OP_DERIVS_ARRAY,
                    reason: "basis derivative storage exceeds MAX_DERIVS_ARRAY_BYTES",
                })
            ));
        }
    }

    #[test]
    fn derivs_array_budget_includes_vector_metadata_and_square_workspace() {
        // Values alone would fit, but the two levels of vector headers do not.
        let rows = MAX_DERIVS_ARRAY_BYTES / size_of::<Vec<f64>>();
        assert!(rows * size_of::<f64>() < MAX_DERIVS_ARRAY_BYTES);
        assert!(matches!(
            basis_derivs_array(&kv(&[0.0, 1.0]), 0, &[0.5], Side::Left, rows - 1),
            Err(SolidError::InvalidInput { .. })
        ));

        // One output row is small; the degree-squared temporary matrix is not.
        let degree = 4096;
        let mut knots = vec![0.0; degree + 1];
        knots.extend(vec![1.0; degree + 1]);
        assert!(matches!(
            basis_derivs_array(&kv(&knots), degree, &[0.5], Side::Left, 0),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn derivs_array_storage_allocation_fails_softly() {
        assert!(matches!(
            filled(usize::MAX, 0.0f64, OP_DERIVS_ARRAY),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Memory))
        ));
    }

    #[test]
    fn derivs_array_errors() {
        let k = [0.0, 0.0, 0.5, 1.0, 1.0];
        assert!(basis_derivs_array(&kv(&k), 1, &[], Side::Left, 1).is_err());
        // An inner parameter at the domain end walks past U[m] with NL_LEFT.
        assert!(matches!(
            basis_derivs_array(&kv(&k), 1, &[0.2, 1.0, 1.0], Side::Left, 1),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(basis_derivs_array(&kv(&k), 1, &[0.2, 1.0, 1.0], Side::Right, 1).is_ok());
        let mut long = vec![0.0; 14];
        long.extend(vec![1.0; 14]);
        assert!(basis_derivs_array(&kv(&long), 13, &[0.5], Side::Left, 10).is_err());
        assert!(basis_derivs_array(&kv(&long), 13, &[0.5], Side::Left, 9).is_ok());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
