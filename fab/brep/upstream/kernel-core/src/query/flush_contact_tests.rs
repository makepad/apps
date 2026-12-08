
    use super::*;

    #[test]
    fn opposite_coplanar_faces_are_a_flush_contact() {
        let n_tool = Vec3::new(0.0, -1.0, 0.0);
        let n_target = Vec3::new(0.0, 1.0, 0.0);
        let tool_c = Point3::new(5.0, 10.0, 5.0);
        let target_c = Point3::new(5.0, 10.0, 5.0);
        assert!(faces_are_flush_contact(
            n_tool, tool_c, n_target, target_c, 1e-3
        ));
        // Same-direction faces are not back-to-back.
        assert!(!faces_are_flush_contact(
            n_target, tool_c, n_target, target_c, 1e-3
        ));
        // A centroid a centimetre off the plane is not a flush contact at 1e-3 mm.
        let off = Point3::new(5.0, 10.1, 5.0);
        assert!(!faces_are_flush_contact(
            n_tool, off, n_target, target_c, 1e-3
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
