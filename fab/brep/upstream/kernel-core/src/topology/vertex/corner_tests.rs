
    use super::*;
    use crate::primitive::api_primitives::create_box;

    /// A 1 x 2 x 3 box and its vertex at the origin corner.
    fn box_corner() -> (Kernel, Brep, VertexId) {
        let mut k = Kernel::default();
        let b = create_box(&mut k, Vec3::ZERO, 1.0, 2.0, 3.0).unwrap();
        let v = b
            .vertices()
            .ids()
            .find(|&v| b.vertex(v).unwrap().point.distance(Vec3::ZERO) == 0.0)
            .unwrap();
        (k, b, v)
    }

    /// Moves the vertex by `d` and clears its uses' gap caches.
    fn move_vertex(b: &mut Brep, v: VertexId, d: Vec3) {
        let p = b.vertex(v).unwrap().point;
        b.vertex_mut(v).unwrap().point = p + d;
        for vu in super::super::vertexuses(b, v).unwrap() {
            vertexuse::init_vertex_face_gap(b, vu).unwrap();
        }
    }

    #[test]
    fn box_corner_passes() {
        let (k, mut b, v) = box_corner();
        let (within, gap, _) = is_within_xsect_tol_3d_of_faces(&k, &mut b, v, false).unwrap();
        assert!(within);
        assert_eq!(gap, 0.0);
        let (on, corner) = is_on_face_corner(&k, &mut b, v).unwrap();
        assert!(on);
        assert!(corner.found_point);
        assert!(corner.max_gap_3d.abs() <= vertex_scaled_zero(&b, v).unwrap());
        let (passed, gap, _) = assert_test_vertex1(&k, &mut b, v).unwrap();
        assert!(passed);
        assert_eq!(gap, 0.0);
        let p = has_parallel_faces(&k, &mut b, v, None).unwrap();
        assert!(!p.parallel);
        assert!((p.min_dihedral_ang_deg - 90.0).abs() < 1e-9);
    }

    // tangency-labs/smlib 7a35f33 (SmVertex::HasParallelFaces): a face pair whose
    // points or normals cannot be evaluated is not compared. Here one face's surface
    // is swapped for one that cannot be evaluated after its gap was cached.
    #[test]
    fn issue_2009_parallel_faces_skip_an_unevaluable_pair() {
        let (k, mut b, v) = box_corner();
        let _ = is_within_xsect_tol_3d_of_faces(&k, &mut b, v, false).unwrap();
        let f = super::super::faces(&b, v).unwrap()[0];
        b.face_mut(f).unwrap().surface = Some(Surface::from(
            crate::nurbs::b_spline_surface::BSplineSurface::default(),
        ));
        let on = has_parallel_faces(&Kernel::default(), &mut b, v, None).unwrap();
        assert!(!on.parallel, "{on:?}");
        assert!((on.min_dihedral_ang_deg - 90.0).abs() < 1e-9, "{on:?}");
    }

    #[test]
    fn vertex_off_its_faces_fails_the_gap_test() {
        let (k, mut b, v) = box_corner();
        // 1e-3 off the x = 0 face: beyond XSectTol3d = 2 * the B-rep tolerance
        move_vertex(&mut b, v, Vec3::new(1.0e-3, 0.0, 0.0));
        let xsect = brep_xsect_tol_3d(&k, &b, v).unwrap();
        assert!(xsect < 1.0e-3);
        let (passed, gap, face) = assert_test_vertex1(&k, &mut b, v).unwrap();
        assert!(!passed);
        assert!((gap - 1.0e-3).abs() <= 1e-15, "{gap}");
        assert!(face.is_some());
    }

    #[test]
    fn vertex_within_xsect_tol_but_off_the_corner_fails() {
        let (k, mut b, v) = box_corner();
        // 1e-7: below XSectTol3d, above the vertex's scaled zero
        move_vertex(&mut b, v, Vec3::new(0.0, 1.0e-7, 0.0));
        let (within, gap, _) = is_within_xsect_tol_3d_of_faces(&k, &mut b, v, false).unwrap();
        assert!(within);
        assert!((gap - 1.0e-7).abs() <= 1e-18, "{gap}");
        let (on, corner) = is_on_face_corner(&k, &mut b, v).unwrap();
        assert!(!on);
        assert!(corner.found_point);
        assert!(
            (corner.max_gap_3d - 1.0e-7).abs() <= 1e-15,
            "{}",
            corner.max_gap_3d
        );
        assert!(corner.best_point.distance(Vec3::ZERO) <= 1e-12);
        let (passed, gap, _) = assert_test_vertex1(&k, &mut b, v).unwrap();
        assert!(!passed);
        assert!((gap - 1.0e-7).abs() <= 1e-18, "{gap}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
