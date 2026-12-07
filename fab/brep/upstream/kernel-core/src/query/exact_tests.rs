
    use super::*;

    /// `TwoSum` retains the lost unit in `2^53 + 1`, including cancellation to zero.
    #[test]
    fn the_sum_keeps_its_residual() {
        let a = det::powi(2.0_f64, 53);
        let (s, e) = two_sum(a, 1.0);
        assert_eq!((s, e), (a, 1.0));
        assert_eq!(
            Exact::of(s).add(&Exact::of(e)).sub(&Exact::of(a)).0,
            vec![1.0]
        );
        assert_eq!(Exact::of(a).sub(&Exact::of(a)).sign(), Ordering::Equal);
    }

    /// `(1+2^-27)(1-2^-27)-1 = -2^-54` despite the rounded product being 1.
    #[test]
    fn the_product_keeps_its_cancellation_sign() {
        let d = det::powi(2.0_f64, -27);
        let (p, e) = two_product(1.0 + d, 1.0 - d);
        assert_eq!((p, e), (1.0, -det::powi(2.0_f64, -54)));
        let difference = Exact::of(1.0 + d)
            .mul(&Exact::of(1.0 - d))
            .sub(&Exact::of(1.0));
        assert_eq!(difference.0, vec![-det::powi(2.0_f64, -54)]);
    }

    /// The binary64 inputs `0.1 + 0.2 - 0.3` sum exactly to `2^-55`, not zero.
    #[test]
    fn decimal_inputs_are_compared_as_exact_binary_values() {
        let e = Exact::of(0.1).add(&Exact::of(0.2)).sub(&Exact::of(0.3));
        assert_eq!(e.0, vec![det::powi(2.0_f64, -55)]);
        assert_eq!(e.sign(), Ordering::Greater);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
