
    use super::*;

    #[test]
    fn junction_branch_limit_has_its_own_refusal_reason() {
        assert!(matches!(
            clearance(&[([Vec3::ZERO, Vec3::X], 1.0); 7]),
            Err(solidcore::SolidError::InvalidInput {
                reason: "pipe junction supports at most six branches",
                ..
            })
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
