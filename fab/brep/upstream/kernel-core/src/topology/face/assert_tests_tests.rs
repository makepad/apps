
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

    #[test]
    fn assert_test_face38_indexed_prunes_multi_hole_and_catches_high_index_overlap() {
        use crate::primitive::api_curves::create_line_segment;
        use crate::primitive::api_trim_ops::create_planar_faces;

        let mut k = Kernel::default();
        let mut curves = Vec::new();
        let add_rect = |curves: &mut Vec<Curve>, x0: f64, y0: f64, x1: f64, y1: f64| {
            let pts = [
                Point3::new(x0, y0, 0.0),
                Point3::new(x1, y0, 0.0),
                Point3::new(x1, y1, 0.0),
                Point3::new(x0, y1, 0.0),
                Point3::new(x0, y0, 0.0),
            ];
            for w in pts.windows(2) {
                curves.push(Curve::from(create_line_segment(w[0], w[1]).unwrap()));
            }
        };
        add_rect(&mut curves, 0.0, 0.0, 100.0, 100.0);
        for ix in 0..4 {
            for iy in 0..4 {
                let cx = 12.5 + 25.0 * f64::from(ix);
                let cy = 12.5 + 25.0 * f64::from(iy);
                add_rect(&mut curves, cx - 5.0, cy - 5.0, cx + 5.0, cy + 5.0);
            }
        }
        let mut base = create_planar_faces(&mut k, &curves).unwrap();
        crate::topology::brep::p2::create_missing_uv_trim_curves(&k, &mut base).unwrap();
        let f = base.face_list()[0];
        let loops = p2::loops(&base, f, false, None).unwrap();
        assert_eq!(loops.len(), 17);

        // 1. Disjoint 16 holes: passes, and inner-loop SpatialIndex visits far fewer than
        //    all 17 * 16 / 2 = 136 loop pairs (only the 16 outer-vs-inner pairs).
        let mut b_ok = base.clone_standing_for_self().unwrap();
        let (ok, counts) = assert_test_face38_counted(&k, &mut b_ok, f).unwrap();
        assert!(ok);
        assert_eq!(counts.loop_pairs, 16, "expected only outer-vs-inner pairs");

        // 2. Shift hole #15 across adjacent hole #14 -> caught by inner-loop SpatialIndex.
        let mut b_overlap = base.clone_standing_for_self().unwrap();
        let center_of = |b: &Brep, l: LoopId| {
            let mut sx = 0.0;
            let mut sy = 0.0;
            let mut n = 0usize;
            for v in loopuse::loop_vertices(b, l).unwrap().into_iter().flatten() {
                let p = b.vertex(v).unwrap().point;
                sx += p.x;
                sy += p.y;
                n += 1;
            }
            (sx / n as f64, sy / n as f64)
        };
        let (cx14, cy14) = center_of(&b_overlap, loops[14]);
        let (cx15, cy15) = center_of(&b_overlap, loops[15]);
        let dx = cx14 - cx15 + 3.0;
        let dy = cy14 - cy15;
        let shift = Axis2Placement::new(
            Point3::new(dx, dy, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        let mut moved_verts = std::collections::BTreeSet::new();
        for e in loopuse::loop_edges(&b_overlap, loops[15])
            .unwrap()
            .into_iter()
            .flatten()
        {
            let mut curve = b_overlap.edge(e).unwrap().curve.clone().unwrap();
            curve.transform(&k, &shift, None).unwrap();
            b_overlap.edge_mut(e).unwrap().curve = Some(curve);
            for v in b_overlap.edge(e).unwrap().vertices {
                if moved_verts.insert(v) {
                    let p = b_overlap.vertex(v).unwrap().point;
                    b_overlap.vertex_mut(v).unwrap().point = Point3::new(p.x + dx, p.y + dy, p.z);
                }
            }
            for eu in b_overlap.edge(e).unwrap().edgeuses.clone() {
                b_overlap.edgeuse_mut(eu).unwrap().uv_trim_curve = None;
            }
        }
        assert!(!assert_test_face38(&k, &mut b_overlap, f).unwrap());

        // 3. Even if hole #14 has a non-finite trim control point (bbox -> None / unbounded in
        //    SpatialIndex), the inner-loop index still visits (14, 15) and catches the overlap.
        let mut b_unbounded = b_overlap.clone_standing_for_self().unwrap();
        let eu14 = loopuse::loop_edgeuses(&b_unbounded, loops[14]).unwrap()[0];
        if let Some(trim) = b_unbounded
            .edgeuse_mut(eu14)
            .unwrap()
            .uv_trim_curve
            .as_mut()
        {
            if let CurveKind::BSpline(bs) = trim.kind_mut() {
                if let Some(nurb) = bs.nurb.as_mut() {
                    if let Some(cp) = nurb.cpts_mut().first_mut() {
                        cp.x = f64::NAN;
                    }
                }
            }
        }
        assert!(!assert_test_face38(&k, &mut b_unbounded, f).unwrap());
    }

    /// Two disjoint face loops 5e-6 apart fail test 38 at the default 1e-5 zone tolerance
    /// and pass when the face's own zone tolerance is tightened to 1e-6 (cloning the face
    /// surface before reading `zone_tol_3d` drops `owner_zone_tol_3d` and fell back to 1e-5).
    #[test]
    fn face38_honors_tightened_face_zone_tolerance() {
        let mut k = Kernel::default();
        let a = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 10.0).unwrap();
        let c = create_cylinder(&mut k, Point3::new(5.0, 5.0, -1.0), 2.0, 12.0).unwrap();
        let b = boolean_difference(&mut k, a, c).unwrap();
        let two_loop: Vec<FaceId> = crate::topology::brep::p1::faces(&b, None)
            .unwrap()
            .into_iter()
            .filter(|&f| p2::loops(&b, f, false, None).unwrap().len() == 2)
            .collect();
        assert_eq!(two_loop.len(), 2);
        // Move the inner circle (radius 2 centred at x = 5) to x = 2.000005, leaving a
        // 5e-6 gap to the outer boundary x = 0.
        let dx = -2.999995;
        let shift = Axis2Placement::new(Point3::new(dx, 0.0, 0.0), Vec3::X, Vec3::Y);
        for f in two_loop {
            let mut b = b.clone_standing_for_self().unwrap();
            let loops = p2::loops(&b, f, false, None).unwrap();
            let inner = loopuse::loop_edges(&b, loops[1]).unwrap();
            for e in inner.into_iter().flatten() {
                let mut curve = b.edge(e).unwrap().curve.clone().unwrap();
                curve.transform(&k, &shift, None).unwrap();
                b.edge_mut(e).unwrap().curve = Some(curve);
                for v in b.edge(e).unwrap().vertices {
                    let p = b.vertex(v).unwrap().point;
                    b.vertex_mut(v).unwrap().point = Point3::new(p.x + dx, p.y, p.z);
                }
                for eu in b.edge(e).unwrap().edgeuses.clone() {
                    b.edgeuse_mut(eu).unwrap().uv_trim_curve = None;
                }
            }
            assert!(!assert_test_face38(&k, &mut b, f).unwrap(), "{f:?} at 1e-5");
            crate::topology::face::p3::set_tolerance(&mut b, f, 1e-6, false, false).unwrap();
            assert!(assert_test_face38(&k, &mut b, f).unwrap(), "{f:?} at 1e-6");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
