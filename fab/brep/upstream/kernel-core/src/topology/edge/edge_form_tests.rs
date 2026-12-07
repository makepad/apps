
    use super::*;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::math::Vec3;
    use crate::primitive::api_primitives::create_box;
    use crate::topology::vertex;

    fn box_brep(k: &mut Kernel) -> Brep {
        create_box(k, Vec3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0).unwrap()
    }

    // A box edge lies exactly on both of its planes: test 13 passes with zero gap.
    #[test]
    fn box_edges_are_on_their_face_edge_form() {
        let mut k = Kernel::default();
        let mut b = box_brep(&mut k);
        let edges: Vec<EdgeId> = b.edges().ids().collect();
        assert_eq!(edges.len(), 12);
        for e in edges {
            assert_eq!(assert_test_edge13(&k, &mut b, e).unwrap(), (true, 0.0));
        }
    }

    // Move one edge curve 0.01 off one of its planes (the box's zone tolerance is
    // far smaller): the gap exceeds XSectTol3d and test 13 fails, reporting the gap.
    #[test]
    fn offset_edge_curve_fails_test_13() {
        let mut k = Kernel::default();
        let mut b = box_brep(&mut k);
        let e = b.edges().ids().next().unwrap();
        let (v1, v2) = super::super::start_end_vertices(&b, e).unwrap();
        let p1 = vertex::point(&b, v1.unwrap()).unwrap();
        let p2 = vertex::point(&b, v2.unwrap()).unwrap();
        let dir = p2 - p1;
        // move 0.01 toward the box centre along the first axis across the edge: off
        // one face's plane, still inside the other face
        let toward = |c: f64| if c < 5.0 { 0.01 } else { -0.01 };
        let shift = if dir.x == 0.0 {
            Vec3::new(toward(p1.x), 0.0, 0.0)
        } else {
            Vec3::new(0.0, toward(p1.y), 0.0)
        };
        let mut place = Axis2Placement::default();
        place.translate(shift);
        let curve = b.edge_mut(e).unwrap().curve.as_mut().unwrap();
        curve.transform(&k, &place, None).unwrap();
        let tol = super::super::tolerance(&b, e).unwrap();
        assert!(0.01 > 2.0 * tol);
        let (ok, gap) = assert_test_edge13(&k, &mut b, e).unwrap();
        assert!(!ok);
        assert!((gap - 0.01).abs() <= 1e-15, "gap {gap}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
