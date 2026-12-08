
    use super::*;
    use crate::math::det;

    fn arc(n: usize) -> Vec<Vec3> {
        (0..n)
            .map(|i| {
                let t = i as f64 / (n - 1) as f64 * 1.5;
                Vec3::new(det::cos(t), det::sin(t), 0.1 * t)
            })
            .collect()
    }

    #[test]
    fn knots_are_clamped_and_increasing() {
        let u: Vec<f64> = (0..=10).map(|i| f64::from(i) / 10.0).collect();
        let k = knots_end_derivs(&u, 6, 3, 1, 1).unwrap();
        assert_eq!(k.len(), 6 + 3 + 2);
        assert!(k.windows(2).all(|w| w[0] <= w[1]));
        assert_eq!(k[0], 0.0);
        assert_eq!(k[10], 1.0);
    }

    #[test]
    fn approximation_passes_through_the_ends() {
        let a = arc(20);
        let c = approx_end_derivs(&a, &[], &[], 7, 3, ParamMethod::Uniform).unwrap();
        let p0 = c.cpts()[0].to_euclid();
        let pn = c.cpts()[7].to_euclid();
        assert!((p0 - a[0]).length() < 1e-12);
        assert!((pn - a[19]).length() < 1e-12);
    }

    #[test]
    fn no_points_is_an_input_error() {
        let e = approx_end_derivs(&[], &[], &[], 3, 3, ParamMethod::Uniform).unwrap_err();
        assert!(matches!(e.nurbs_failure(), Some(NurbsFailure::Input)));
        let e = knots_end_derivs(&[], 0, 3, 0, 0).unwrap_err();
        assert!(matches!(e.nurbs_failure(), Some(NurbsFailure::Input)));
    }

    #[test]
    fn input_checks() {
        let a = arc(5);
        assert!(approx_end_derivs(&a, &[], &[], 2, 3, ParamMethod::Uniform).is_err());
        assert!(approx_end_derivs(&a, &[], &[], 6, 3, ParamMethod::Uniform).is_err());
        let d = [Vec3::new(1.0, 0.0, 0.0)];
        assert!(approx_end_derivs(&a, &d, &d, 2, 2, ParamMethod::Uniform).is_err());
    }

    /// `i64::MAX` as a `usize` where `usize` is wide enough; on a 32-bit target every
    /// `usize` fits the signed index, so the size check or the allocation rejects it
    /// instead of the sum.
    fn huge_count() -> usize {
        usize::try_from(i64::MAX).unwrap_or(usize::MAX)
    }

    #[test]
    fn huge_counts_are_rejected_without_overflow() {
        // `k + l` and `n + p + 1` are caller counts; the checked sums must not panic.
        assert!(knots_end_derivs(&[0.0, 1.0], 1, huge_count(), 0, 0).is_err());
        assert!(knots_end_derivs(&[0.0, 1.0], 1, 1, huge_count(), huge_count()).is_err());
        // `usize::MAX` itself is a safe error on every target width.
        assert!(knots_end_derivs(&[0.0, 1.0], 1, usize::MAX, 0, 0).is_err());
        #[cfg(target_pointer_width = "64")]
        {
            assert!(matches!(
                knots_end_derivs(&[0.0, 1.0], 1, huge_count(), 0, 0),
                Err(SolidError::InvalidInput { .. })
            ));
            assert!(matches!(
                knots_end_derivs(&[0.0, 1.0], 1, 1, huge_count(), huge_count()),
                Err(SolidError::InvalidInput { .. })
            ));
        }
        // A count that fits the index but not the allocation still fails softly.
        assert!(matches!(
            knots_end_derivs(&[0.0, 1.0], 1, 1 << 30, 0, 0),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Memory))
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
