
    use super::*;

    #[test]
    fn a_group_refusal_does_not_report_a_fit_on_a_reverted_edge() {
        let edge = EdgeId::from_index(42);
        let operation = "separate_ends::test_group";
        let code = crate::error::SM_ERR;
        let error = without_group_fit(SolidError::FilletRefused {
            operation,
            code,
            entity: Some(EntityRef::Edge(edge)),
            reason: Some(NoRoomReason::RailLeavesFace),
            fit: FitSize {
                size: 3.0,
                edge: Some(edge),
                kind: FitKind::Radius,
            },
        });
        assert!(matches!(
            error.blend_failure(),
            Some(BlendFailure::NoRoom(NoRoomReason::RailLeavesFace))
        ));
        assert_eq!(error.operation(), operation);
        assert_eq!(error.sm_status(), Some(code));
        assert_eq!(error.entity(), None);
        assert!(!matches!(error, SolidError::FilletRefused { .. }));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
