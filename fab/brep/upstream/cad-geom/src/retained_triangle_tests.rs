
    use super::*;

    #[test]
    fn mesh_facet_edges_keep_face_labels_and_skip_seams_and_missing_data() {
        let boundary = vec![Vec3::ZERO, Vec3::X];
        let mesh = cad_mesh::Mesh {
            positions: vec![Vec3::ZERO, Vec3::X * 3.0, Vec3::Y * 3.0, Vec3::Z],
            triangles: vec![[0, 1, 3], [0, 1, 2], [0, 1, 99], [0, 1, 2]],
            tri_face: vec![8, 7, 7],
            edges: vec![boundary.clone(), vec![Vec3::Y], vec![Vec3::Z]],
            edge_faces: vec![vec![7], vec![7], vec![8], vec![7]],
            seams: vec![false, true],
            ..Default::default()
        };
        assert_eq!(mesh_facet_edges(&mesh, 7), vec![boundary]);
        assert_eq!(mesh_facet_edges(&mesh, 8), vec![vec![Vec3::Z]]);
        assert!(mesh_facet_edges(&mesh, 9).is_empty());
    }

    fn widen(p: Packed) -> Vec3 {
        Vec3::new(f64::from(p[0]), f64::from(p[1]), f64::from(p[2]))
    }

    #[test]
    fn exact_triangle_normals_and_clearance() {
        let a = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]].map(widen);
        assert_eq!(triangle_unit_normal(a), Some(Vec3::Z));
        assert_eq!(triangle_unit_normal([a[0], a[0], a[2]]), None);
        let b = a.map(|p| p + Vec3::Z);
        assert!(triangle_gap_exceeds_clearance(a, b, 0.9));
        assert!(!triangle_gap_exceeds_clearance(a, b, 1.0));
    }

    #[test]
    fn shell_contribution_respects_winding_and_keeps_area() {
        let points = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]].map(widen);
        let origin = widen([0.; 3]);
        let (area, volume) = area_and_signed_volume6(points, origin);
        assert_eq!(area.to_bits(), crate::det::sqrt(3.).to_bits());
        assert_eq!(volume.to_bits(), 1_f64.to_bits());
        let (reversed_area, reversed_volume) =
            area_and_signed_volume6([points[1], points[0], points[2]], origin);
        assert_eq!(reversed_area.to_bits(), area.to_bits());
        assert_eq!(reversed_volume.to_bits(), (-1_f64).to_bits());
    }

    #[test]
    fn far_corner_subtraction_recovers_only_a_valid_cyclic_winding() {
        let points = [[100., 100., 0.], [1., 1., 0.], [1. + f32::EPSILON, 1., 0.]];
        assert_eq!(
            cross(sub(points[1], points[0]), sub(points[2], points[0])),
            [0.; 3]
        );
        let (order, normal) = stable_packed_winding(points, points.map(widen)).unwrap();
        assert_eq!(order, [1, 2, 0]);
        assert_eq!(normal[2].to_bits(), (99. * f32::EPSILON).to_bits());
        let collapsed = [points[0], points[1], points[1]];
        assert!(stable_packed_winding(collapsed, points.map(widen)).is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
