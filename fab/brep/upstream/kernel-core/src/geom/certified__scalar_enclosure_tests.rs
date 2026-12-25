
    use super::{product_bounds, quotient_bounds, sum_bounds};

    #[test]
    fn underflow_still_encloses_nonzero_exact_result() {
        let x = f64::from_bits((1023_u64 - 600) << 52);
        let tiny = f64::from_bits(1);
        assert_eq!(product_bounds(x, x), (0.0, tiny));
        assert_eq!(product_bounds(-x, x), (-tiny, 0.0));
        assert_eq!(quotient_bounds(tiny, 4.0), (0.0, tiny));
        assert_eq!(quotient_bounds(-tiny, 4.0), (-tiny, 0.0));
    }

    #[test]
    fn overflow_encloses_finite_exact_result_from_both_sides() {
        let big = f64::MAX;
        assert_eq!(sum_bounds(big, big), (big, f64::INFINITY));
        assert_eq!(product_bounds(-big, 2.0), (f64::NEG_INFINITY, -big));
        assert_eq!(quotient_bounds(big, 0.5), (big, f64::INFINITY));
    }

    #[test]
    fn exact_cancellation_is_a_point_interval() {
        assert_eq!(sum_bounds(1000.0, -1000.0), (0.0, 0.0));
        assert_eq!(sum_bounds(0.5, 0.25), (0.75, 0.75));
        assert_eq!(product_bounds(1.0, f64::MAX), (f64::MAX, f64::MAX));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
