
    use super::*;

    #[test]
    fn a_weight_not_proved_positive_is_a_typed_failure() {
        // A(t) is inf - inf at t = 1e200: the weight's bound is not finite
        let error = gn_weight_range(2, [1e200, 1e200], [0.5, 0.5], [0.5, 0.5]).unwrap_err();
        assert_eq!(
            error,
            SolidError::blend(
                OP,
                BlendFailure::SectionNotProved(SectionProof::SectionWeightPositive)
            )
        );
        assert_eq!(error.upstream_status(), Some(crate::error::SM_ERR));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
