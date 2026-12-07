
    use super::*;

    #[test]
    fn a_power_of_a_zero_constant_is_a_typed_failure() {
        let error = t2_pow(&T2::new(1, 1, 0.0), 0.5).unwrap_err();
        assert_eq!(
            error,
            SolidError::blend(
                OP,
                BlendFailure::SectionDegenerate(SectionDegeneracy::WeightOrLengthZero)
            )
        );
        assert_eq!(error.upstream_status(), Some(crate::error::SM_ERR));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
