
    use super::{DEFAULT_REL, ExpectedMeasure, MEASURE_ACCURACY};

    /// A value is met within `rel` (and the measurement's accuracy) of its size: 5200 mm² at
    /// 1e-3 takes 5194.8 to 5205.2.
    #[test]
    fn a_value_is_met_within_its_relative_tolerance() {
        let w = ExpectedMeasure::Value(5200.0);
        let a = MEASURE_ACCURACY;
        assert!(w.admits(5200.0, DEFAULT_REL, a));
        assert!(w.admits(5205.2, DEFAULT_REL, a) && w.admits(5194.8, DEFAULT_REL, a));
        assert!(!w.admits(5205.3, DEFAULT_REL, a) && !w.admits(5194.7, DEFAULT_REL, a));
        // the same sheet 4 mm short of 5 on each of its two 40 mm high walls: 5520 against 5600
        assert!(!ExpectedMeasure::Value(5600.0).admits(5520.0, DEFAULT_REL, a));
    }

    /// A tolerance as fine as the measurement still admits an exact result: an exact 1e4 mm²
    /// measured 5e-9 off (within the 1e-8 accuracy) meets a value graded at 1e-9, which alone
    /// would take only 1e-5 mm²; 2e-8 off is past both.
    #[test]
    fn the_measurements_accuracy_is_added_to_the_tolerance() {
        let w = ExpectedMeasure::Value(1e4);
        assert!(w.admits(1e4 * (1.0 + 5e-9), 1e-9, MEASURE_ACCURACY));
        assert!(!w.admits(1e4 * (1.0 + 5e-9), 1e-9, 0.0));
        assert!(!w.admits(1e4 * (1.0 + 2e-8), 1e-9, MEASURE_ACCURACY));
    }

    /// A value near 0 is graded to `rel` itself: a sheet's volume 0 takes up to 1e-3.
    #[test]
    fn a_value_near_zero_is_graded_absolutely() {
        let w = ExpectedMeasure::Value(0.0);
        assert!(w.admits(1e-3, DEFAULT_REL, 0.0) && w.admits(-1e-3, DEFAULT_REL, 0.0));
        assert!(!w.admits(1.1e-3, DEFAULT_REL, MEASURE_ACCURACY));
    }

    /// A range holds both its ends and nothing past them, whatever the tolerance and accuracy.
    #[test]
    fn a_range_holds_its_ends_and_is_not_widened() {
        let r = ExpectedMeasure::Range([22500.0, 24000.0]);
        assert!(r.admits(22500.0, 0.0, 0.0) && r.admits(24000.0, 0.0, 0.0));
        assert!(r.admits(23000.0, 0.0, 0.0));
        assert!(!r.admits(22499.9, 1.0, 1.0) && !r.admits(24000.1, 1.0, 1.0));
        assert!(
            !ExpectedMeasure::Range([2.0, 1.0]).admits(1.5, 1.0, 1.0),
            "ends out of order"
        );
    }

    /// A measure that is not finite meets no expectation.
    #[test]
    fn a_measure_that_is_not_finite_meets_nothing() {
        for got in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(!ExpectedMeasure::Value(1.0).admits(got, f64::INFINITY, 0.0));
            let all = ExpectedMeasure::Range([f64::NEG_INFINITY, f64::INFINITY]);
            assert!(!all.admits(got, 0.0, 0.0));
        }
    }

    

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
