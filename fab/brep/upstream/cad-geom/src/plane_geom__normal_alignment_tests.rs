
    use super::*;

    #[test]
    fn mesh_facet_normal_alignment_respects_direction() {
        assert!(normals_aligned(Vec3::Z, Vec3::Z, 1e-6));
        assert!(!normals_aligned(Vec3::Z, -Vec3::Z, 1e-6));
        assert!(!normals_aligned(Vec3::Z, Vec3::X, 1e-6));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
