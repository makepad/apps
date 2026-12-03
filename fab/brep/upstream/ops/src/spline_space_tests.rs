
    use super::*;
    #[test]
    fn portable_refusal_categories_preserve_unsupported_limit_and_invalid_input() {
        assert_eq!(
            Space::polynomial(usize::MAX, 0.0, 1.0).unwrap_err(),
            SplineFailure::UnsupportedDegree
        );
        assert_eq!(
            Space::with_breaks(1, &vec![0.0; MAX_SPACE_DIMENSION + 1]).unwrap_err(),
            SplineFailure::TooLarge
        );
        assert_eq!(
            Space::new(1, vec![0.0, 0.0, f64::NAN, 1.0]).unwrap_err(),
            SplineFailure::InvalidKnots
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
