
    use super::*;
    #[test]
    fn standard_core_refusals_keep_the_portable_invalid_and_budget_seam() {
        let knots = [0.0, 0.0, 1.0, 1.0];
        let controls = [[0.0, 0.0, 0.0, 1.0], [1.0, 0.0, 0.0, 1.0]];
        let curve = Curve {
            degree: 1,
            knots: &knots,
            ctrl: &controls,
        };
        let pieces = [([0.0, 1.0], curve)];
        assert!(matches!(
            rational_rim_gap(&pieces, &pieces, [false; 2], 0.001, &mut 0),
            Err(SplineError::TooLarge(_))
        ));
        let invalid = [([0.0, 1.0], Curve { degree: 0, ..curve })];
        assert!(matches!(
            rational_rim_gap(&invalid, &pieces, [false; 2], 0.001, &mut 100),
            Err(SplineError::Invalid(_))
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
