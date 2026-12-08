
    use super::*;

    #[test]
    fn cancellation_status_face_assertion_failures_are_not_inconclusive() {
        assert_eq!(ignored_assert_result(Ok(7)), Ok(Some(7)));
        assert_eq!(
            ignored_assert_result::<()>(Err(SolidError::sm_err("ordinary-solve"))),
            Ok(None)
        );
        for error in [
            SolidError::cancelled("face-assert-solve"),
            SolidError::unported("face-assert-solve", "unit"),
            SolidError::FaceTrimsUnavailable {
                operation: "face-assert-solve",
                entity: crate::error::EntityRef::Face(FaceId::from_index(0)),
            },
        ] {
            assert_eq!(ignored_assert_result::<()>(Err(error.clone())), Err(error));
        }
    }
    use crate::boolean::api_brep::boolean_difference;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::math::{Point3, Vec3};
    use crate::primitive::api_primitives::{create_box, create_cylinder};
    use crate::topology::face::{p2, p4};

    fn all_pass(k: &Kernel, b: &mut Brep) {
        let faces = crate::topology::brep::p1::faces(b, None).unwrap();
        for f in faces {
            assert!(assert_test_face32(b, f).unwrap(), "{f:?} test 32");
            assert!(assert_test_face33(k, b, f).unwrap(), "{f:?} test 33");
            assert!(assert_test_face38(k, b, f).unwrap(), "{f:?} test 38");
        }
    }

    fn edge_between(b: &Brep, f: FaceId, v1: VertexId, v2: VertexId) -> EdgeId {
        p4::edges(b, f, None, false, None)
            .unwrap()
            .into_iter()
            .find(|&e| {
                let s = edge::start_vertex(b, e).unwrap();
                let t = edge::end_vertex(b, e).unwrap();
                (s, t) == (Some(v1), Some(v2)) || (s, t) == (Some(v2), Some(v1))
            })
            .unwrap()
    }

    /// A box passes tests 32, 33 and 38 on every face.
    #[test]
    fn box_faces_pass() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 2.0, 3.0, 4.0).unwrap();
        all_pass(&k, &mut b);
    }

    /// A box face whose third corner is moved onto its first and whose second edge is
    /// given the first edge's curve has one coincident vertex pair (test 32) and one
    /// coincident edge pair (test 33).
    #[test]
    fn coincident_vertices_and_edges_fail() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 2.0, 3.0, 4.0).unwrap();
        let f = b.faces().ids().next().unwrap();
        let vs = p4::vertices(&b, f, None, false, None).unwrap();
        let (v0, v1, v2) = (vs[0], vs[1], vs[2]);
        let e01 = edge_between(&b, f, v0, v1);
        let e12 = edge_between(&b, f, v1, v2);

        // test 32 only: the corner moved, the curves untouched
        let p0 = b.vertex(v0).unwrap().point;
        b.vertex_mut(v2).unwrap().point = p0;
        assert!(!assert_test_face32(&b, f).unwrap());
        let pairs = has_coincident_vertices(&b, f, false).unwrap();
        assert_eq!(
            pairs,
            CoincidentVertices {
                found: true,
                to_survive: vec![v0],
                to_delete: vec![v2],
            }
        );
        assert!(assert_test_face33(&k, &b, f).unwrap());

        // test 33: the edge from v1 to v2 (now at v0) on the curve from v0 to v1
        let (curve, interval) = {
            let e = b.edge(e01).unwrap();
            (e.curve.clone(), e.interval)
        };
        let e = b.edge_mut(e12).unwrap();
        e.curve = curve;
        e.interval = interval;
        assert!(!assert_test_face33(&k, &b, f).unwrap());
        let pairs = has_coincident_edges(&k, &b, f, false).unwrap();
        assert!(pairs.found);
        assert_eq!(pairs.to_survive.len(), 1);
        let pair = [pairs.to_survive[0], pairs.to_delete[0]];
        assert!(pair == [e01, e12] || pair == [e12, e01], "{pair:?}");
    }

    /// The top face of a box with a through hole has two disjoint loops (test 38
    /// passes); moving the hole across the face boundary makes them cross (fails).
    #[test]
    fn loops_crossing_in_uv_fail() {
        let mut k = Kernel::default();
        let a = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0).unwrap();
        let c = create_cylinder(&mut k, Point3::new(5.0, 5.0, -1.0), 2.0, 12.0).unwrap();
        let mut b = boolean_difference(&mut k, a, c).unwrap();
        all_pass(&k, &mut b);

        let faces = crate::topology::brep::p1::faces(&b, None).unwrap();
        let mut two_loop_faces = 0;
        for f in faces {
            let loops = p2::loops(&b, f, false, None).unwrap();
            if loops.len() != 2 {
                continue;
            }
            two_loop_faces += 1;
            let mut b = b.clone_standing_for_self().unwrap();
            // move the inner loop's edge (and its vertex) 4 along x, dropping its UV
            // trims so they are rebuilt from the moved curve
            let inner = loopuse::loop_edges(&b, loops[1]).unwrap();
            let shift = Axis2Placement::new(
                Point3::new(4.0, 0.0, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
                Vec3::new(1.0, 0.0, 0.0),
            );
            for e in inner.into_iter().flatten() {
                let mut curve = b.edge(e).unwrap().curve.clone().unwrap();
                curve.transform(&k, &shift, None).unwrap();
                b.edge_mut(e).unwrap().curve = Some(curve);
                for v in b.edge(e).unwrap().vertices {
                    let p = b.vertex(v).unwrap().point;
                    b.vertex_mut(v).unwrap().point = Point3::new(p.x + 4.0, p.y, p.z);
                }
                for eu in b.edge(e).unwrap().edgeuses.clone() {
                    b.edgeuse_mut(eu).unwrap().uv_trim_curve = None;
                }
            }
            assert!(!assert_test_face38(&k, &mut b, f).unwrap(), "{f:?}");
        }
        assert_eq!(two_loop_faces, 2);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
