
    use super::*;

    #[test]
    fn mirror_point_and_vector_reflect_in_the_xy_plane() {
        // the plane z = 2
        let p = Axis2Placement::new(Vec3::new(0.0, 0.0, 2.0), Vec3::X, Vec3::Y);
        assert_eq!(
            p.mirror_point(Vec3::new(1.0, 5.0, 3.0)),
            Vec3::new(1.0, 5.0, 1.0)
        );
        assert_eq!(
            p.mirror_vector(Vec3::new(1.0, 5.0, 3.0)),
            Vec3::new(1.0, 5.0, -3.0)
        );
        // agrees with the mirror matrix
        let m = p.mirror_matrix();
        let q = Vec3::new(0.5, -1.5, 7.0);
        let by_matrix = Vec3::new(
            m[0][0] * q.x + m[0][1] * q.y + m[0][2] * q.z + m[0][3],
            m[1][0] * q.x + m[1][1] * q.y + m[1][2] * q.z + m[1][3],
            m[2][0] * q.x + m[2][1] * q.y + m[2][2] * q.z + m[2][3],
        );
        assert!((p.mirror_point(q) - by_matrix).length() < 1e-12);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
