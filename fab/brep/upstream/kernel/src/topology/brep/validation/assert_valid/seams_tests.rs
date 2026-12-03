
    use super::*;
    use crate::math::Vec3;
    use crate::primitive::api_primitives::create_box;
    use crate::topology::{vertex, vertexuse};

    #[test]
    fn vertex_face_gap_is_not_the_ideal_corner_displacement() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Vec3::ZERO, 1.0, 2.0, 3.0).unwrap();
        let v = b
            .vertex_list()
            .iter()
            .copied()
            .find(|&v| b.vertex(v).unwrap().point == Vec3::ZERO)
            .unwrap();
        // Prepare trim caches before changing the recorded vertex point.
        vertex::corner::is_on_face_corner(&k, &mut b, v).unwrap();
        let offset = 1.3e-5;
        let radius = 2.1e-5;
        b.vertex_mut(v).unwrap().point = Vec3::new(offset, offset, offset);
        b.vertex_mut(v).unwrap().tolerance = radius;
        for vu in vertex::vertexuses(&b, v).unwrap() {
            vertexuse::init_vertex_face_gap(&mut b, vu).unwrap();
        }
        let (_, corner) = vertex::corner::is_on_face_corner(&k, &mut b, v).unwrap();
        assert!(corner.found_point);
        assert!(corner.best_point.distance(b.vertex(v).unwrap().point) > radius);
        // The ideal intersection is outside the ball, but (1e-5, 1e-5, 1e-5)
        // is inside it and inside all three face bands. Report actual face gaps;
        // the independent whole-body tolerance checks retain their own bounds.
        let band = b.tolerance();
        let witness = Vec3::new(band, band, band);
        assert!(witness.distance(b.vertex(v).unwrap().point) < radius);
        assert!(corner.best_point.distance(Vec3::ZERO) < 1e-12);
        let (passed, gap) = assert_test_vertex1(&mut k, &mut b, v).unwrap();
        assert!(passed, "face gap {gap}");
        assert!((gap - offset).abs() < 1e-12, "face gap {gap}");
        assert_eq!(b.vertex(v).unwrap().tolerance, radius);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
