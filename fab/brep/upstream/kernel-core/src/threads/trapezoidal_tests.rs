
    use super::*;

    #[test]
    fn plan_counts() {
        assert_eq!(plan().len(), 65);
        assert_eq!(Series::Tr.threads().len(), 185);
        assert_eq!(Pitch::ALL.len(), PITCHES_UM.len());
        assert!(PITCHES_UM.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn r40_rounding_by_ratio() {
        // 1.03 is just above the geometric mean of 1 and 1.06 (1.0296), so it goes up.
        assert_eq!(r40_index(1.03), Some(1));
        assert_eq!(r40_index(1.029), Some(0));
        assert_eq!(r40_um(r40_index(116.0).unwrap()).unwrap(), 118);
        assert_eq!(r40_index(0.0), None);
        assert_eq!(r40_index(f64::NAN), None);
        assert_eq!(r40_index(1e9), Some(R40_LEN - 1));
        assert_eq!(r40_index(95000.0), Some(R40_LEN - 1));
        assert_eq!(r40_index(9500.0), Some(159));
        assert_eq!(r40_index(f64::MAX), Some(R40_LEN - 1));
        assert_eq!(r40_index(5e-324), Some(0));
    }

    #[test]
    fn five_quarters_rounding() {
        assert_eq!(five_quarters(170), Some(212)); // 212.5 down
        assert_eq!(five_quarters(190), Some(238)); // 237.5 up
        assert_eq!(five_quarters(200), Some(250));
        assert_eq!(five_quarters(u32::MAX), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
