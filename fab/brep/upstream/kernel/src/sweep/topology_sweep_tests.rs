
    use super::*;

    #[test]
    fn defaults() {
        let g = SweepGeometryCreation::default();
        assert!(g.make_analytics);
        assert_eq!(g.eps, ZONE_TOL_3D);
        let mut h = SweepGeometryCreation::new(1e-3);
        h.set_make_analytics(false);
        assert!(!h.make_analytics);
        assert_eq!(SweepCheckType::Unknown.code(), 4);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
