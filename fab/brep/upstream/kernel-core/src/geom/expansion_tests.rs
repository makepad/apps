
    use super::*;
    use crate::math::det;

    #[test]
    fn two_sum_error_stays_finite_when_s_minus_a_rounds_past_max() {
        let pow2 = |k: i32| f64::from_bits(((1023 + k) as u64) << 52);
        let a = -3.0 * pow2(970);
        let b = f64::MAX;
        // `s` rounds up to the even neighbour, `(2^53 - 2) 2^971`, so the exact error is
        // `-2^970`; Knuth's `s - a` alone would be the tie `f64::MAX + 2^970`, which is infinite.
        let s = f64::MAX - pow2(971);
        assert_eq!(two_sum(a, b), (s, -pow2(970)));
        assert_eq!(two_sum(b, a), (s, -pow2(970)));
        // `grow_into` calls `two_sum(new, existing)`, the order that used to fail.
        let sum = add(&[b], &[a]);
        assert!(sum.iter().all(|c| c.is_finite()));
        assert_eq!(sum, vec![-pow2(970), s]);
        assert_eq!(sign(&sum), 1);
    }

    #[test]
    fn two_product_keeps_positive_and_negative_exact_residuals() {
        let pow2 = |k| f64::from_bits(((1023_i32 + k) as u64) << 52);
        let x = 1.0 + pow2(-30);
        let rounded = 1.0 + pow2(-29);
        let residual = pow2(-60);
        assert_eq!(two_product(x, x), Some((rounded, residual)));
        assert_eq!(two_product(x, -x), Some((-rounded, -residual)));
        let (rounded, residual) = two_product(2.0, -3.0).unwrap();
        assert_eq!(rounded, -6.0);
        assert_eq!(residual.to_bits(), 0.0_f64.to_bits());

        // The differing low bit cannot be represented before scaling.
        let b = pow2(-500);
        let a = b * (1.0 + f64::EPSILON);
        let c = b * (1.0 + 2.0 * f64::EPSILON);
        assert_eq!(two_product(a, a), None);
        assert_eq!(two_product(b, c), None);
        let scale = pow2(50);
        let ax = a * scale;
        assert_eq!(two_product(ax, ax), Some((ax * ax, pow2(-1004))));
        let bx = b * scale;
        let cx = c * scale;
        assert_eq!(two_product(bx, cx), Some((bx * cx, 0.0)));

        // Both products are admitted, on opposite sides of the splitter limit.
        for k in [995, 996] {
            let a = pow2(k) * (1.0 + pow2(-30));
            let b = pow2(-k) * (1.0 + pow2(-30));
            assert_eq!(two_product(a, b), Some((1.0 + pow2(-29), pow2(-60))));
        }
    }

    #[test]
    fn two_product_certified_bounds_enclose_exact_dyadic_products() {
        use crate::geom::certified::{next_down, next_up, product_bounds};

        let pow2 = |k: i32| {
            if k < -1022 {
                f64::from_bits(1 << (k + 1074))
            } else {
                f64::from_bits(((1023 + k) as u64) << 52)
            }
        };
        let x = 1.0 + pow2(-30);
        // (2^i*x)(2^j*x) = 2^(i+j) + 2^(i+j-29) + 2^(i+j-60).
        // The last positive term is less than one ulp of the first two.
        // These inputs straddle the splitter's low, high and per-factor limits.
        for (i, j) in [
            (0, 0),
            (-485, -484),
            (-484, -484),
            (500, 519),
            (500, 520),
            (995, -995),
            (996, -996),
        ] {
            // Just below the split range, a larger significand keeps the
            // rounded product above the public admission floor of 2^-968.
            let (sig, hi) = if i + j == -969 {
                (1.5 + pow2(-30), pow2(i + j) * (2.25 + 3.0 * pow2(-30)))
            } else {
                (x, pow2(i + j) + pow2(i + j - 29))
            };
            let a = pow2(i) * sig;
            let b = pow2(j) * sig;
            let lo = pow2(i + j - 60);
            let (p, e) = two_product(a, b).unwrap();
            assert_eq!((p, e), (hi, lo));
            let (lower, upper) = product_bounds(a, b);
            assert!(lower <= hi && upper >= next_up(hi));

            let (p, e) = two_product(-a, b).unwrap();
            assert_eq!((p, e), (-hi, -lo));
            let (lower, upper) = product_bounds(-a, b);
            assert!(lower <= next_down(-hi) && upper >= -hi);
        }

        assert_eq!(two_product(pow2(-485) * x, pow2(-484) * x), None);

        // 2^-1200 is positive but below the least subnormal binary64.
        let tiny = pow2(-600);
        let min_subnormal = f64::from_bits(1);
        assert_eq!(two_product(tiny, tiny), None);
        assert_eq!(two_product(-tiny, tiny), None);
        assert_eq!(product_bounds(tiny, tiny), (0.0, min_subnormal));
        assert_eq!(product_bounds(-tiny, tiny), (-min_subnormal, 0.0));

        #[cfg(target_arch = "wasm32")]
        {
            assert!(!split_product_is_safe(pow2(-485), pow2(-484)));
            assert!(split_product_is_safe(pow2(-484), pow2(-484)));
            assert!(split_product_is_safe(pow2(500), pow2(519)));
            assert!(!split_product_is_safe(pow2(500), pow2(520)));
            assert!(split_product_is_safe(pow2(995), pow2(-995)));
            assert!(!split_product_is_safe(pow2(996), pow2(-996)));
        }
    }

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
