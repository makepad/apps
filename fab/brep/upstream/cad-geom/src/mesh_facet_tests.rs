
    use super::*;

    #[test]
    fn mesh_facet_queries_use_only_the_requested_group() {
        let mesh = Mesh {
            positions: vec![
                Vec3::ZERO,
                Vec3::new(4.0, 0.0, 0.0),
                Vec3::new(0.0, 4.0, 0.0),
                Vec3::new(0.0, 0.0, 3.0),
            ],
            triangles: vec![[99, 1, 2], [0, 1, 2], [3, 1, 2]],
            tri_face: vec![7, 7, 8],
            ..Default::default()
        };
        assert_eq!(point(&mesh, 7), Some(Vec3::ZERO));
        assert_eq!(distance(&mesh, 7, Vec3::new(1.0, 1.0, 3.0)), 3.0);
        assert_eq!(distance(&mesh, 8, Vec3::new(0.0, 0.0, 3.0)), 0.0);
        assert_eq!(point(&mesh, 9), None);
        assert_eq!(distance(&mesh, 9, Vec3::ZERO), f64::INFINITY);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
