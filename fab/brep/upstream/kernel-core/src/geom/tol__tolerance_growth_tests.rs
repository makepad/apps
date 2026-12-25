
    use super::*;

    #[test]
    fn a_bound_is_the_two_tolerances_summed() {
        let k = Kernel::default();
        assert_eq!(constructed_gap_bound(&k, 1.0e-7, 2.0e-7), 3.0e-7);
        assert_eq!(constructed_gap_bound(&k, 0.0, 0.0), 0.0);
    }

    #[test]
    fn a_gap_is_past_only_above_the_bound_or_without_a_certificate() {
        assert!(!gap_past_bound(0.5, 1.0));
        // the bound includes its edge
        assert!(!gap_past_bound(1.0, 1.0));
        assert!(gap_past_bound(1.000_000_1, 1.0));
        // a NaN gap or bound has no certificate to be within
        assert!(gap_past_bound(f64::NAN, 1.0));
        assert!(gap_past_bound(1.0, f64::NAN));
        // an infinite bound is no refusal: imported data has no certificate to check
        assert!(!gap_past_bound(1.0, f64::INFINITY));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
