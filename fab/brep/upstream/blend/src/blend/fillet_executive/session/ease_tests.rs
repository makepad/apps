
    use super::*;
    use crate::error::{SM_ERR, SM_ERR_NULL_POINTER};

    /// Each ease failure names what was missing or where the ease stopped, and keeps its
    /// status (#19825: typed causes, not phrases).
    #[test]
    fn ease_failures_name_what_failed_and_keep_their_status() {
        let missing = missing(EaseInput::CornerVertex);
        assert_eq!(
            missing.to_string(),
            "blend::fillet_executive::session::ease: invalid_input: an eased corner has no filleted vertex"
        );
        assert_eq!(missing.sm_status(), Some(SM_ERR_NULL_POINTER));
        let failed = stop(EaseStop::EasePastEdgeEnd);
        assert_eq!(
            failed.to_string(),
            "blend::fillet_executive::session::ease: outside_domain: the setback plus the ease \
             runs past the end of the filleted edge"
        );
        assert_eq!(failed.sm_status(), Some(SM_ERR));
        assert_eq!(failed.kind(), crate::error::ErrorKind::OutsideDomain);
        let cast = not_bspline(EaseGeometry::RailCurve);
        assert_eq!(cast.sm_status(), Some(SM_ERR_NULL_POINTER));
        assert_eq!(cast.kind(), crate::error::ErrorKind::Unsupported);
        let defect = null_defect(SOLVER_EDGES);
        assert!(defect.is_defect(), "{defect:?}");
        assert_eq!(defect.sm_status(), Some(SM_ERR_NULL_POINTER));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
