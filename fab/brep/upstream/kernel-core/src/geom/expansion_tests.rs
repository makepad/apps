
    use super::*;
    use crate::math::det;

    #[test]
    fn product_difference_sign_covers_underflow_subnormals_and_overflow() {
        let tiny = f64::from_bits(1);
        assert_eq!(diff_products_sign(1.0, 1.0, 1.0, 1e-300), Some(1));
        assert_eq!(diff_products_sign(tiny, tiny, 0.0, 1.0), Some(1));
        assert_eq!(diff_products_sign(tiny, tiny, tiny, 2.0 * tiny), Some(-1));
        assert_eq!(diff_products_sign(f64::MAX, 2.0, f64::MAX, 1.0), Some(1));
        assert_eq!(
            diff_products_sign(f64::MAX, f64::MAX, 2.0, f64::MAX),
            Some(1)
        );
        assert_eq!(diff_products_sign(tiny, f64::MAX, tiny, f64::MAX), Some(0));
    }

    #[test]
    fn product_difference_sign_keeps_the_low_bits_after_cancellation() {
        let eps = f64::EPSILON;
        // (1 + eps)(1 - eps) - 1 = -eps^2 exactly, though each product rounds to 1.
        assert_eq!(diff_products_sign(1.0 + eps, 1.0 - eps, 1.0, 1.0), Some(-1));
        assert_eq!(diff_products_sign(1.0, 1.0, 1.0 + eps, 1.0 - eps), Some(1));
        assert_eq!(
            diff_products_sign(-1.0 - eps, 1.0 - eps, -1.0, 1.0),
            Some(1)
        );
    }

    #[test]
    fn product_difference_sign_orders_negative_and_mixed_products() {
        for (a1, b1, a2, b2, expected) in [
            (2.0, 3.0, -2.0, 3.0, 1),
            (-2.0, 3.0, 2.0, 3.0, -1),
            (-2.0, -3.0, 2.0, 3.0, 0),
            (-2.0, 3.0, -3.0, 3.0, 1),
            (-3.0, 3.0, -2.0, 3.0, -1),
        ] {
            assert_eq!(diff_products_sign(a1, b1, a2, b2), Some(expected));
        }
    }

    #[test]
    fn product_difference_sign_ignores_signed_zeros_and_factor_scaling() {
        for zero in [0.0, -0.0] {
            for other_zero in [0.0, -0.0] {
                assert_eq!(diff_products_sign(zero, -3.0, other_zero, 5.0), Some(0));
                assert_eq!(diff_products_sign(zero, -3.0, -1.0, 5.0), Some(1));
                assert_eq!(diff_products_sign(-1.0, 5.0, zero, -3.0), Some(-1));
            }
        }
        let tiny = f64::from_bits(1);
        assert_eq!(diff_products_sign(tiny, 2.0, tiny + tiny, 1.0), Some(0));
        assert_eq!(
            diff_products_sign(f64::MAX, 2.0, f64::MAX * 0.5, 4.0),
            Some(0)
        );
        assert_eq!(diff_products_sign(1.5, 8.0, 3.0, 4.0), Some(0));
    }

    #[test]
    fn product_difference_sign_rejects_non_finite_factors_even_with_zero() {
        for bad in [f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
            assert_eq!(diff_products_sign(bad, 0.0, 0.0, 0.0), None);
            assert_eq!(diff_products_sign(0.0, bad, 0.0, 0.0), None);
            assert_eq!(diff_products_sign(0.0, 0.0, bad, 0.0), None);
            assert_eq!(diff_products_sign(0.0, 0.0, 0.0, bad), None);
        }
    }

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
