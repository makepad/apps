
    use super::*;

    #[test]
    fn integer_constants_are_the_documented_ones() {
        assert_eq!(
            Decimal::new(DEPTH_MILLIONTHS, 6),
            Decimal::from_f64_repr(DEPTH_FACTOR)
        );
        assert_eq!(
            Decimal::new(CREST_SEGMENT_MILLIONTHS, 6),
            Decimal::from_f64_repr(CREST_SEGMENT_FACTOR)
        );
        assert_eq!(
            Decimal::new(ALLOWANCE_TEN_MILLIONTHS, 7),
            Decimal::from_f64_repr(ALLOWANCE_FACTOR)
        );
        for (fit, a, b) in CLASS_FACTORS {
            assert_eq!(fit.factor(), (a, b));
        }
    }

    #[test]
    fn rounding_and_names() {
        assert_eq!(round_half_even(5, 2).unwrap(), 2);
        assert_eq!(round_half_even(7, 2).unwrap(), 4);
        assert_eq!(round_half_even(-5, 2).unwrap(), -2);
        assert_eq!(Exact::of_size(7).unwrap(), Exact(2188));
        assert_eq!(Exact::of_size(9).unwrap(), Exact(2812));
        assert_eq!(Exact::of_size(3).unwrap(), Exact(938));
        assert_eq!(size_label(36), "1-1/8");
        assert_eq!(parse_size("1 1/8"), Some(36));
        assert_eq!(parse_size("1-1/8"), Some(36));
        assert_eq!(parse_size("6"), Some(192));
        assert_eq!(parse_eighths("2.875"), Some(23));
        assert_eq!(parse_eighths("4 1/2"), Some(36));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
