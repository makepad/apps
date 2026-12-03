
    use super::*;
    use crate::math::det;

    #[test]
    fn a_rounded_sum_is_not_zero_but_its_exact_one_is() {
        // 0.1 + 0.2 - 0.3 rounds to 5.6e-17; exactly it is that too (the doubles are
        // not the decimals), while 1e16 + 1 - 1e16 is 1, not the 0 or 2 of rounding
        assert!(!is_zero(&sub(&add(&[0.1], &[0.2]), &[0.3])));
        assert_eq!(sub(&add(&[1e16], &[1.0]), &[1e16]).iter().sum::<f64>(), 1.0);
        let (p, q) = (product(3.0, 0.1).unwrap(), product(0.1, 3.0).unwrap());
        assert!(is_zero(&sub(&p, &q)));
    }

    #[test]
    fn a_determinant_is_zero_exactly_only_for_dependent_vectors() {
        let a = Vec3::new(0.1, 0.7, 0.3);
        let b = Vec3::new(0.9, 0.2, 0.4);
        assert!(is_zero(&det3(a, b, a).unwrap()));
        let c = Vec3::new(0.1, 0.7, 0.3 + 1e-16 * 0.3);
        assert!(!is_zero(&det3(a, b, c).unwrap()));
    }

    /// A product whose rounding error is not a double is out of range: one that
    /// underflows (rounded to zero, its `fma` error zero too, so it read as zero), one
    /// of a subnormal factor, one that overflows. A zero factor's product is zero, and
    /// one just in range is exact.
    #[test]
    fn a_product_that_could_underflow_is_out_of_range() {
        assert_eq!(LEAST_EXACT_PRODUCT, det::powi(2.0_f64, -968));
        assert!(product(1e-200, 1e-200).is_none());
        assert!(product(1e-160, 1e-160).is_none());
        assert!(product(1e-310, 1.0).is_none());
        assert!(product(1.0, -5e-324).is_none());
        assert!(product(f64::MAX, 2.0).is_none());
        assert!(product(f64::NAN, 1.0).is_none());
        assert_eq!(product(0.0, 1e-310), Some(vec![0.0]));
        let h = det::powi(2.0_f64, -484);
        assert_eq!(product(h, h), Some(vec![0.0, LEAST_EXACT_PRODUCT]));
        assert!(product(1e-140, 1e-140).is_some());
        let z = Vec3::new(0.0, 0.0, 1e-310);
        assert!(det3(Vec3::X, Vec3::Y, z).is_none());
    }

    #[test]
    fn zero_elimination_keeps_expansions_compact_and_exact() {
        let mut acc = Vec::new();
        for _ in 0..32 {
            grow_into(&mut acc, 1.0);
            grow_into(&mut acc, -1.0);
        }
        assert!(acc.is_empty());
        assert!(is_zero(&acc));
        assert_eq!(sign(&acc), 0);

        let e = add(&[1e16], &[1.0]);
        let f = sub(&[0.3], &[0.1]);
        let mut prod = Vec::new();
        add_mul_into(&mut prod, &e, &f).unwrap();
        // Exact comparison: (1e16 + 1) * (0.3 - 0.1) == 1e16*(0.3-0.1) + (0.3-0.1)
        let mut ref_p = scale(&f, 1e16).unwrap();
        add_into(&mut ref_p, &f);
        assert!(is_zero(&sub(&prod, &ref_p)));
        assert!(
            prod.len() <= 8,
            "expected compact expansion, got {}",
            prod.len()
        );
    }

    #[test]
    fn non_finite_scales_and_accumulation_overflow_return_none() {
        // Non-finite scale on an empty expansion must be rejected.
        let mut acc = Vec::new();
        assert!(add_scaled_into(&mut acc, &[], f64::NAN).is_none());
        assert!(add_scaled_into(&mut acc, &[], f64::INFINITY).is_none());
        assert!(scale(&[], f64::NAN).is_none());
        assert!(det3(Vec3::X, Vec3::Y, Vec3::new(f64::NAN, 0.0, 1.0)).is_none());
        assert!(det3(Vec3::X, Vec3::Y, Vec3::new(f64::INFINITY, 0.0, 1.0)).is_none());

        // Overflow during accumulation must return None.
        let mut big = vec![f64::MAX];
        assert!(add_scaled_into(&mut big, &[f64::MAX], 1.0).is_none());
        assert!(dot(Vec3::new(f64::MAX, f64::MAX, 0.0), Vec3::new(1.0, 1.0, 0.0)).is_none());

        // Exact cancellation of MAX + (-MAX) stays finite and yields 0.
        let mut cancel = vec![f64::MAX];
        add_scaled_into(&mut cancel, &[f64::MAX], -1.0).unwrap();
        assert!(is_zero(&cancel));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
