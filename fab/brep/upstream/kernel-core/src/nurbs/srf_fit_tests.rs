
    use super::*;
    use crate::math::det;

    fn grid(n: usize, m: usize, f: impl Fn(f64, f64) -> [f64; 3]) -> Vec<Vec<Vec3>> {
        (0..=n)
            .map(|i| {
                (0..=m)
                    .map(|j| {
                        let c = f(i as f64, j as f64);
                        Vec3::new(c[0], c[1], c[2])
                    })
                    .collect()
            })
            .collect()
    }

    fn eval(s: &Surface, u: f64, v: f64) -> Vec3 {
        let (ku, kv) = s.knot_vectors().unwrap();
        let bu = ku.basis_eval(s.p(), u, Side::Left).unwrap();
        let bv = kv.basis_eval(s.q(), v, Side::Left).unwrap();
        let mut acc = Vec3::ZERO;
        for (a, nu) in bu.values.iter().enumerate() {
            for (b, nv) in bv.values.iter().enumerate() {
                let pw = s.cpt(bu.span - s.p() + a, bv.span - s.q() + b).unwrap();
                acc += Vec3::new(pw.x, pw.y, pw.z) * (nu * nv);
            }
        }
        acc
    }

    #[test]
    fn params_uniform_and_chord() {
        let a = grid(2, 3, |i, j| [i * i, j, 0.0]);
        let (u, v) = param_values(&a, ParamMethod::Uniform).unwrap();
        assert_eq!(u, vec![0.0, 0.5, 1.0]);
        assert_eq!(v, vec![0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0]);
        let (u, v) = param_values(&a, ParamMethod::ChordLength).unwrap();
        assert_eq!(u, vec![0.0, 0.25, 1.0]);
        assert!((v[1] - 1.0 / 3.0).abs() < 1e-15);
        let t = interp_params(&a, ParamMethod::ChordLength, DataDir::U).unwrap();
        assert_eq!(t, u);
        let t = interp_params(&a, ParamMethod::ChordLength, DataDir::V).unwrap();
        assert_eq!(t, v);
        // Single row: chord parameters fail, interp_params keeps zeros.
        let one = grid(0, 2, |_, j| [j, 0.0, 0.0]);
        assert!(matches!(
            param_values(&one, ParamMethod::ChordLength),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
        let z = grid(2, 2, |_, _| [1.0, 1.0, 1.0]);
        assert_eq!(
            interp_params(&z, ParamMethod::Centripetal, DataDir::U).unwrap(),
            vec![0.0, 0.0, 1.0]
        );
        assert!(param_values::<Vec3>(&[], ParamMethod::Uniform).is_err());
    }

    /// `i64::MAX` as a `usize` where `usize` is wide enough; on a 32-bit target every
    /// `usize` fits the signed index, so the knot-count comparison rejects it.
    fn huge_count() -> usize {
        usize::try_from(i64::MAX).unwrap_or(usize::MAX)
    }

    /// An overflowing u count `n + p + 1` cannot equal `knu`'s last index, so the
    /// comparison is the `NL_INP_ERR` mismatch (`NurbsFailure::Input`); `q = 1` makes the
    /// v count `m + q + 1 = 3` match `knv`, so only the u sum is under test.
    #[test]
    fn huge_u_degree_is_rejected_as_input_mismatch() {
        let a = grid(0, 1, |_, _| [0.0, 0.0, 0.0]);
        let u = [0.0, 1.0];
        let v = [0.0, 1.0];
        let kn = KnotVector::from_slice(&[0.0, 0.0, 1.0, 1.0]).unwrap();
        assert!(matches!(
            interp_given_knots(&a, &u, &v, &kn, &kn, huge_count(), 1),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
    }

    /// An overflowing v count `m + q + 1` cannot equal `knv`'s last index; `n = 1`,
    /// `m = 0` and `p = 1` make the u count `n + p + 1 = 3` match `knu`, so the raw
    /// `||` reaches the v sum. Asserted separately from the u case so one overflow
    /// cannot mask the other.
    #[test]
    fn huge_v_degree_is_rejected_as_input_mismatch() {
        let a = grid(1, 0, |_, _| [0.0, 0.0, 0.0]);
        let u = [0.0, 1.0];
        let v = [0.0, 1.0];
        let kn = KnotVector::from_slice(&[0.0, 0.0, 1.0, 1.0]).unwrap();
        assert!(matches!(
            interp_given_knots(&a, &u, &v, &kn, &kn, 1, huge_count()),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
    }

    /// A count that does not fit the signed index is a conversion error
    /// (`InvalidInput`), not the knot-count mismatch; `usize::MAX` is a safe error on
    /// every target width.
    #[test]
    fn oversized_degrees_are_rejected_by_conversion() {
        let a = grid(0, 0, |_, _| [0.0, 0.0, 0.0]);
        let u = [0.0, 1.0];
        let v = [0.0, 1.0];
        let kn = KnotVector::from_slice(&[0.0, 0.0, 1.0, 1.0]).unwrap();
        assert!(interp_given_knots(&a, &u, &v, &kn, &kn, usize::MAX, usize::MAX).is_err());
        #[cfg(target_pointer_width = "64")]
        assert!(matches!(
            interp_given_knots(&a, &u, &v, &kn, &kn, usize::MAX, usize::MAX),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn interpolation_hits_points() {
        let a = grid(4, 3, |i, j| [i, j, det::sin(i * 0.7) + j * j * 0.1]);
        let (u, v) = param_values(&a, ParamMethod::ChordLength).unwrap();
        let ku = interp_knot_vector(&u, 3).unwrap();
        let kv = interp_knot_vector(&v, 2).unwrap();
        let s = interp_given_knots(
            &a,
            &u,
            &v,
            &KnotVector::from_slice(&ku).unwrap(),
            &KnotVector::from_slice(&kv).unwrap(),
            3,
            2,
        )
        .unwrap();
        for (i, row) in a.iter().enumerate() {
            for (j, pt) in row.iter().enumerate() {
                assert!((eval(&s, u[i], v[j]) - *pt).length() < 1e-9);
            }
        }
        // Wrong knot count.
        assert!(matches!(
            interp_given_knots(
                &a,
                &u,
                &v,
                &KnotVector::from_slice(&kv).unwrap(),
                &KnotVector::from_slice(&kv).unwrap(),
                3,
                2,
            ),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Input))
        ));
    }

    #[test]
    fn approximation_of_plane_is_exact() {
        let a = grid(8, 6, |i, j| [i, 2.0 * j, 0.5 * i - j]);
        let s = lst_sq_approx(&a, 5, 4, 3, 2, ParamMethod::ChordLength).unwrap();
        assert_eq!(s.array_sizes(), (5, 4, 9, 7));
        let (u, v) = param_values(&a, ParamMethod::ChordLength).unwrap();
        for (i, row) in a.iter().enumerate() {
            for (j, pt) in row.iter().enumerate() {
                assert!((eval(&s, u[i], v[j]) - *pt).length() < 1e-9);
            }
        }
        // Ruled and bilinear cases.
        let s = lst_sq_approx(&a, 1, 3, 1, 2, ParamMethod::Uniform).unwrap();
        assert_eq!(s.cpt(1, 0).unwrap(), CPoint::from_point(a[8][0]));
        let s = lst_sq_approx(&a, 4, 1, 2, 1, ParamMethod::Centripetal).unwrap();
        assert_eq!(s.cpt(0, 1).unwrap(), CPoint::from_point(a[0][6]));
        let s = lst_sq_approx(&a, 1, 1, 1, 1, ParamMethod::Uniform).unwrap();
        assert_eq!(s.cpt(1, 1).unwrap(), CPoint::from_point(a[8][6]));
        assert!(lst_sq_approx(&a, 9, 3, 2, 2, ParamMethod::Uniform).is_err());
        // The input is left alone.
        assert_eq!(a[1][0], Vec3::new(1.0, 0.0, 0.5));
    }

    #[test]
    fn function_interpolation() {
        let f: Vec<Vec<f64>> = (0..5)
            .map(|i| (0..4).map(|j| f64::from(i * i - j)).collect())
            .collect();
        let u = [0.0, 0.2, 0.5, 0.7, 1.0];
        let v = [0.0, 0.3, 0.6, 1.0];
        let sf = func_interp(&f, 3, 2, &u, &v).unwrap();
        for (i, row) in f.iter().enumerate() {
            for (j, x) in row.iter().enumerate() {
                let e = sf.eval(u[i], v[j], Side::Left, Side::Left).unwrap();
                assert!((e - x).abs() < 1e-9);
            }
        }
        assert!(func_interp(&f, 5, 2, &u, &v).is_err());
        assert!(func_interp(&f, 0, 2, &u, &v).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
