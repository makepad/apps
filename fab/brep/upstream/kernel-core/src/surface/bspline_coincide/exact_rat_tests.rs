
    use super::*;

    #[test]
    fn exact_rat_handles_extreme_gauges_and_tiny_shifts() {
        let big = ExactRat::from_f64(crate::math::det::powi(2.0, 600)).unwrap();
        let small = ExactRat::from_f64(crate::math::det::powi(2.0, -600)).unwrap();
        assert_eq!(big.mul(&small).unwrap(), ExactRat::one());
        assert!(big.sub(&big).unwrap().is_zero());

        let a = ExactRat::from_f64(1000.0).unwrap();
        let shift = crate::math::det::powi(2.0, -38);
        let b = ExactRat::from_f64(1000.0 + shift).unwrap();
        let diff = b.sub(&a).unwrap();
        assert!(!diff.is_zero());
        assert_eq!(diff, ExactRat::from_f64(shift).unwrap());
    }

    #[test]
    fn exact_rat_matches_i128_arithmetic() {
        let vals = [
            0.0,
            1.0,
            -1.0,
            0.5,
            -0.375,
            16384.0,
            1e-10,
            1e10,
            0.3,
            1.0 / 3.0,
        ];
        for &a in &vals {
            let ra = ExactRat::from_f64(a).unwrap();
            assert!((ra.to_f64_approx() - a).abs() <= 1e-15 * a.abs().max(1.0));
            for &b in &vals {
                let rb = ExactRat::from_f64(b).unwrap();
                let sum = ra.add(&rb).unwrap();
                assert_eq!(sum.sub(&rb).unwrap(), ra);
                assert_eq!(ra.add(&rb).unwrap(), rb.add(&ra).unwrap());
                assert_eq!(ra.mul(&rb).unwrap(), rb.mul(&ra).unwrap());
                if !rb.is_zero() {
                    assert_eq!(ra.mul(&rb).unwrap().div(&rb).unwrap(), ra);
                }
                assert_eq!(ra.cmp_val(&rb).unwrap(), a.total_cmp(&b));
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
