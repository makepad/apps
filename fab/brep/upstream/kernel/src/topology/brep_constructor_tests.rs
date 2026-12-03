
    use super::*;
    use crate::curve::line::Line;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::math::Vec3;
    use crate::surface::plane::Plane;
    use crate::topology::brep::p1 as bp1;

    fn line(a: Point3, b: Point3) -> Curve {
        Curve::from(Line::create_canonical(a, b - a))
    }

    /// A unit cube from six planar faces with shared edges (outward normals).
    fn cube(k: &mut Kernel) -> Brep {
        let p = |i: usize| {
            let x = (i & 1) as f64;
            let y = ((i >> 1) & 1) as f64;
            let z = ((i >> 2) & 1) as f64;
            Point3::new(x, y, z)
        };
        // faces as CCW vertex cycles seen from outside
        let faces: [[usize; 4]; 6] = [
            [0, 2, 3, 1], // z = 0
            [4, 5, 7, 6], // z = 1
            [0, 1, 5, 4], // y = 0
            [2, 6, 7, 3], // y = 1
            [0, 4, 6, 2], // x = 0
            [1, 3, 7, 5], // x = 1
        ];
        let mut c = BrepConstructor::new();
        c.start_brep(k, USE_DEFAULT).unwrap();
        c.start_region(true, None).unwrap();
        c.start_shell().unwrap();
        let vs: Vec<VertexId> = (0..8)
            .map(|i| c.start_vertex_of_loop(p(i)).unwrap())
            .collect();
        let mut edges: Vec<((usize, usize), EdgeId)> = Vec::new();
        for f in faces {
            let (a, b0, c0) = (p(f[0]), p(f[1]), p(f[3]));
            let frame = Axis2Placement::new(a, b0 - a, c0 - a);
            let plane = Surface::from(Plane::create_canonical(&frame).unwrap());
            c.start_face(OrientType::Same).unwrap();
            c.set_face_surface(plane, &Extent2d::from_bounds(-2.0, -2.0, 2.0, 2.0))
                .unwrap();
            c.start_loop(OrientType::Same).unwrap();
            for j in 0..4 {
                let (s, t) = (f[j], f[(j + 1) % 4]);
                let key = (s.min(t), s.max(t));
                let existing = edges.iter().find(|(x, _)| *x == key).map(|(_, e)| *e);
                let orient = if s < t {
                    OrientType::Same
                } else {
                    OrientType::Opposite
                };
                let e = c
                    .start_edge(k, orient, existing, Some(vs[key.0]), Some(vs[key.1]))
                    .unwrap();
                if existing.is_none() {
                    c.set_edge_curve(k, Some(line(p(key.0), p(key.1))), false)
                        .unwrap();
                    c.set_limits(
                        k,
                        &VertexNode::from_point(p(key.0)),
                        &VertexNode::from_point(p(key.1)),
                    )
                    .unwrap();
                    edges.push((key, e));
                }
                c.end_edge().unwrap();
            }
            c.end_loop(k).unwrap();
            c.end_face().unwrap();
        }
        c.end_shell(k, false).unwrap();
        c.end_region().unwrap();
        c.end_brep().unwrap()
    }

    #[test]
    fn cube_counts_and_closure() {
        let mut k = Kernel::default();
        let b = cube(&mut k);
        assert_eq!(bp1::faces(&b, None).unwrap().len(), 6);
        assert_eq!(bp1::edges(&b, None).unwrap().len(), 12);
        assert_eq!(bp1::vertices(&b, None).unwrap().len(), 8);
        for e in bp1::edges(&b, None).unwrap() {
            assert_eq!(b.edge(e).unwrap().edgeuses.len(), 4);
            let ivl = b.edge(e).unwrap().interval;
            assert!((ivl.max() - ivl.min() - 1.0).abs() < 1e-12);
        }
        assert!(crate::topology::brep::p2::is_manifold_solid(&b).unwrap());
    }

    #[test]
    fn state_errors() {
        let mut k = Kernel::default();
        let mut c = BrepConstructor::new();
        assert!(c.end_brep().is_err());
        assert!(c.start_shell().is_err());
        assert!(c.start_face(OrientType::Same).is_err());
        c.start_brep(&mut k, USE_DEFAULT).unwrap();
        assert!(c.start_brep(&mut k, USE_DEFAULT).is_err());
        assert!(c.start_loop(OrientType::Same).is_err());
        assert!(c.end_loop(&k).is_err());
        assert!(c.end_edge().is_err());
        assert!(c
            .set_face_surface(
                Surface::from(Plane::create_canonical(&Axis2Placement::default()).unwrap()),
                &Extent2d::new()
            )
            .is_err());
        c.start_shell().unwrap();
        assert!(c.start_shell().is_err());
        assert!(c.end_brep().is_err());
        c.end_shell(&mut k, false).unwrap();
        assert!(c.end_brep().is_ok());
        let _ = Vec3::new(0.0, 0.0, 0.0);
    }

    /// A call out of order names what is not open or still open, with upstream's status.
    #[test]
    fn a_call_out_of_order_names_the_part() {
        use crate::error::{SM_ERR, SM_ERR_NULL_POINTER};
        use ConstructorPart as P;
        let check = |r: Result<()>, cause: TopologyFailure, status: i32| {
            let e = r.unwrap_err();
            assert_eq!(e.topology_failure(), Some(&cause));
            assert_eq!(e.upstream_status(), Some(status));
        };
        let not_open = |call, part| TopologyFailure::ConstructorNotOpen { call, part };
        let still_open = |call, part| TopologyFailure::ConstructorStillOpen { call, part };
        let mut k = Kernel::default();
        let mut c = BrepConstructor::new();
        check(c.end_brep().map(drop), not_open("EndBrep", P::Brep), SM_ERR);
        check(
            c.start_region(true, None).map(drop),
            not_open("StartRegion", P::Brep),
            SM_ERR_NULL_POINTER,
        );
        check(
            c.start_shell().map(drop),
            not_open("StartShell", P::Brep),
            SM_ERR,
        );
        c.start_brep(&mut k, USE_DEFAULT).unwrap();
        check(
            c.start_brep(&mut k, USE_DEFAULT).map(drop),
            still_open("StartBrep", P::Brep),
            SM_ERR_NULL_POINTER,
        );
        check(
            c.start_face(OrientType::Same).map(drop),
            not_open("StartFace", P::Shell),
            SM_ERR,
        );
        check(c.end_face(), not_open("EndFace", P::Face), SM_ERR);
        c.start_region(true, None).unwrap();
        check(
            c.start_region(true, None).map(drop),
            still_open("StartRegion", P::Region),
            SM_ERR_NULL_POINTER,
        );
        c.start_shell().unwrap();
        check(c.end_region(), still_open("EndRegion", P::Shell), SM_ERR);
        c.start_face(OrientType::Same).unwrap();
        check(
            c.end_shell(&mut k, false),
            still_open("EndShell", P::Face),
            SM_ERR,
        );
        check(
            c.end_brep().map(drop),
            still_open("EndBrep", P::Region),
            SM_ERR,
        );
        check(c.end_loop(&k), not_open("EndLoop", P::Loop), SM_ERR);
        check(c.end_edge(), not_open("EndEdge", P::Edge), SM_ERR);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
