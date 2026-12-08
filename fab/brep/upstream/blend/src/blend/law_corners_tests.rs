
    use super::*;

    /// #13790: a sphere zone whose two centers coincide is refused with a typed blend
    /// failure that keeps the `SM_ERR` status of the bare `Upstream` it replaced.
    #[test]
    fn a_zone_with_coincident_centers_is_a_typed_failure() {
        let p = Point3::new(1.0, 0.0, 0.0);
        let error = sphere_zone(Point3::ZERO, 1.0, p, p, p, p).unwrap_err();
        assert_eq!(
            error,
            SolidError::blend_trace(OP_ZONE, TraceFailure::ZoneEndsCoincide { distance: 0.0 })
        );
        assert_eq!(error.sm_status(), Some(crate::error::SM_ERR));
        assert_eq!(error.upstream_status(), Some(crate::error::SM_ERR));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
