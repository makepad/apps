
    use super::*;

    const BRANCHES: Refusal = Refusal::no_room(
        NoRoomReason::CliffBoundaryBranches,
        "Fillet Error: a cliff overflow's fillet boundary branches on a face",
    );

    #[test]
    fn a_refusal_is_noted_and_a_typed_failure() {
        let mut note = None;
        let error = refuse::<()>(
            &mut note,
            NoRoomReason::CliffBoundaryBranches,
            BRANCHES.comment,
        )
        .unwrap_err();
        assert_eq!(note, Some(BRANCHES));
        assert_eq!(
            error,
            SolidError::blend(
                OP,
                BlendFailure::NoRoom(NoRoomReason::CliffBoundaryBranches)
            )
        );
        assert!(error.is_refusal(), "{error:?}");
        assert_eq!(error.upstream_status(), Some(crate::error::SM_ERR));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
