
    use super::*;
    use crate::primitive::api_curves::create_arc;
    use crate::primitive::api_primitives::create_plane;
    use crate::primitive::api_trim_ops::create_planar_faces;

    fn line(a: [f64; 2], b: [f64; 2]) -> Curve {
        Curve::from(
            create_line_segment(Point3::new(a[0], a[1], 0.0), Point3::new(b[0], b[1], 0.0))
                .expect("line"),
        )
    }

    /// The one face of the planar body bounded by `curves`.
    fn planar(k: &mut Kernel, curves: &[Curve]) -> (Brep, FaceId) {
        let b = create_planar_faces(k, curves).expect("planar face");
        let f = *b.face_list().first().expect("a face");
        (b, f)
    }

    /// The edge of `b` whose ends are `p` and `q` (either way round).
    fn edge_between(b: &Brep, p: [f64; 2], q: [f64; 2]) -> EdgeId {
        let at = |v, w: [f64; 2]| {
            let pt = b.vertex(v).expect("vertex").point;
            (pt.x - w[0]).abs() < 1e-9 && (pt.y - w[1]).abs() < 1e-9
        };
        *b.edge_list()
            .iter()
            .find(|&&e| {
                let [a, z] = b.edge(e).expect("edge").vertices;
                (at(a, p) && at(z, q)) || (at(a, q) && at(z, p))
            })
            .expect("the edge")
    }

    /// The box of the body's vertices, `[x0, y0, x1, y1]`.
    fn bounds(b: &Brep) -> [f64; 4] {
        let mut r = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for &v in b.vertex_list() {
            let p = b.vertex(v).expect("vertex").point;
            r = [r[0].min(p.x), r[1].min(p.y), r[2].max(p.x), r[3].max(p.y)];
        }
        r
    }

    fn near(a: [f64; 4], b: [f64; 4]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
    }

    /// Each side of the 9 by 8 rectangle sheet moves 5 out, its neighbours lengthened: every old
    /// edge has its new edge, none added.
    #[test]
    fn a_rectangle_grows_on_the_side_of_its_edge() {
        let mut k = Kernel::default();
        let b = create_plane(&mut k, Point3::new(0.0, 0.0, 0.0), 9.0, 8.0).expect("plane");
        let f = *b.face_list().first().expect("face");
        for (p, q, want) in [
            ([0.0, 0.0], [9.0, 0.0], [0.0, -5.0, 9.0, 8.0]),
            ([9.0, 0.0], [9.0, 8.0], [0.0, 0.0, 14.0, 8.0]),
            ([9.0, 8.0], [0.0, 8.0], [0.0, 0.0, 9.0, 13.0]),
            ([0.0, 8.0], [0.0, 0.0], [-5.0, 0.0, 9.0, 8.0]),
        ] {
            let e = edge_between(&b, p, q);
            let out = extend_trim(&mut k, &b, f, e, 5.0).expect("extended");
            assert!(
                near(bounds(&out.brep), want),
                "{p:?}-{q:?}: {:?}",
                bounds(&out.brep)
            );
            assert_eq!(out.edges.len(), 4);
            assert!(out.added.is_empty());
            assert!(matches!(
                out.brep
                    .face(out.face)
                    .expect("face")
                    .surface
                    .as_ref()
                    .map(Surface::kind),
                Some(SurfaceKind::Plane(_))
            ));
        }
    }

    /// The trapezoid (0, 0)-(10, 0)-(7, 6)-(2, 6): its top moved up 5, its leaning sides carried
    /// up to y = 11 (the top gets shorter: from (2 + 5/3, 11) to (7 - 5/2, 11)).
    #[test]
    fn a_trapezoid_s_sides_are_carried_along() {
        let mut k = Kernel::default();
        let (b, f) = planar(
            &mut k,
            &[
                line([0.0, 0.0], [10.0, 0.0]),
                line([10.0, 0.0], [7.0, 6.0]),
                line([7.0, 6.0], [2.0, 6.0]),
                line([2.0, 6.0], [0.0, 0.0]),
            ],
        );
        let e = edge_between(&b, [7.0, 6.0], [2.0, 6.0]);
        let out = extend_trim(&mut k, &b, f, e, 5.0).expect("extended");
        assert!(
            near(bounds(&out.brep), [0.0, 0.0, 10.0, 11.0]),
            "{:?}",
            bounds(&out.brep)
        );
        let top = out
            .edges
            .iter()
            .find(|(old, _)| *old == e)
            .map(|(_, new)| *new)
            .expect("the moved edge");
        let [a, z] = out.brep.edge(top).expect("edge").vertices;
        let mut xs = [
            out.brep.vertex(a).expect("vertex").point.x,
            out.brep.vertex(z).expect("vertex").point.x,
        ];
        xs.sort_by(f64::total_cmp);
        assert!((xs[0] - (2.0 + 5.0 / 3.0)).abs() < 1e-9, "{xs:?}");
        assert!((xs[1] - 4.5).abs() < 1e-9, "{xs:?}");
    }

    /// The arched sheet (a line and a half circle of radius 5 about (5, 5)): its arc moves to
    /// the circle of radius 10, its sides carried up to meet it at y = 5 + 5 sqrt 3.
    #[test]
    fn an_arc_is_offset_and_its_neighbours_meet_it() {
        let mut k = Kernel::default();
        let arc =
            Curve::from(create_arc(Point3::new(5.0, 5.0, 0.0), 5.0, 0.0, 180.0).expect("arc"));
        let (b, f) = planar(
            &mut k,
            &[
                line([0.0, 0.0], [10.0, 0.0]),
                line([10.0, 0.0], [10.0, 5.0]),
                arc,
                line([0.0, 5.0], [0.0, 0.0]),
            ],
        );
        let e = edge_between(&b, [10.0, 5.0], [0.0, 5.0]);
        let out = extend_trim(&mut k, &b, f, e, 5.0).expect("extended");
        let top = 5.0 + 5.0 * 3f64.sqrt();
        assert!(
            near(bounds(&out.brep), [0.0, 0.0, 10.0, top]),
            "{:?}",
            bounds(&out.brep)
        );
        assert!(out.added.is_empty());
        // the arc's side refuses: the arc leaves its corner along x = 0
        let side = edge_between(&b, [0.0, 5.0], [0.0, 0.0]);
        assert!(matches!(
            extend_trim(&mut k, &b, f, side, 5.0),
            Err(SolidError::Unsupported { .. })
        ));
    }

    /// The quarter disc (0, 0)-(10, 0), the arc about the origin to (0, 10), back down x = 0:
    /// its bottom moved down 5, the arc kept with a straight edge added along its tangent at
    /// (10, 0) down to (10, -5).
    #[test]
    fn a_curved_neighbour_gets_an_edge_along_its_tangent() {
        let mut k = Kernel::default();
        let arc =
            Curve::from(create_arc(Point3::new(0.0, 0.0, 0.0), 10.0, 0.0, 90.0).expect("arc"));
        let (b, f) = planar(
            &mut k,
            &[
                line([0.0, 0.0], [10.0, 0.0]),
                arc,
                line([0.0, 10.0], [0.0, 0.0]),
            ],
        );
        let e = edge_between(&b, [0.0, 0.0], [10.0, 0.0]);
        let out = extend_trim(&mut k, &b, f, e, 5.0).expect("extended");
        assert!(
            near(bounds(&out.brep), [0.0, -5.0, 10.0, 10.0]),
            "{:?}",
            bounds(&out.brep)
        );
        assert_eq!(out.added.len(), 1);
        assert_eq!(out.edges.len(), 3);
    }

    /// Moved through a point, an edge goes where the distance to that point would take it: the
    /// rectangle's top through (3, 13) is its top moved up 5, edge for edge; a point inside the
    /// face, or one off every carried neighbour's line, is refused, and so is a curved edge.
    #[test]
    fn an_edge_moved_through_a_point_is_the_edge_moved_by_its_distance() {
        let mut k = Kernel::default();
        let b = create_plane(&mut k, Point3::new(0.0, 0.0, 0.0), 9.0, 8.0).expect("plane");
        let f = *b.face_list().first().expect("face");
        let top = edge_between(&b, [9.0, 8.0], [0.0, 8.0]);
        let by = extend_trim(&mut k, &b, f, top, 5.0).expect("by the distance");
        // the corner the left side, carried up, meets the moved top at
        let through =
            extend_trim_through(&mut k, &b, f, top, Point3::new(0.0, 13.0, 0.0)).expect("through");
        assert!(
            near(bounds(&through.brep), bounds(&by.brep)),
            "{:?}",
            bounds(&through.brep)
        );
        assert_eq!(through.edges.len(), by.edges.len());
        assert!(through.added.is_empty());
        // inside the face
        assert!(matches!(
            extend_trim_through(&mut k, &b, f, top, Point3::new(3.0, 4.0, 0.0)),
            Err(SolidError::Unsupported { .. })
        ));
        // outside, but on no carried neighbour: the sides run up x = 0 and x = 9
        assert!(matches!(
            extend_trim_through(&mut k, &b, f, top, Point3::new(3.0, 13.0, 0.0)),
            Err(SolidError::Unsupported { .. })
        ));
        // a curved edge
        let arc =
            Curve::from(create_arc(Point3::new(5.0, 5.0, 0.0), 5.0, 0.0, 180.0).expect("arc"));
        let (b, f) = planar(
            &mut k,
            &[
                line([0.0, 0.0], [10.0, 0.0]),
                line([10.0, 0.0], [10.0, 5.0]),
                arc,
                line([0.0, 5.0], [0.0, 0.0]),
            ],
        );
        let e = edge_between(&b, [10.0, 5.0], [0.0, 5.0]);
        assert!(matches!(
            extend_trim_through(&mut k, &b, f, e, Point3::new(5.0, 15.0, 0.0)),
            Err(SolidError::Unsupported { .. })
        ));
    }

    #[test]
    fn a_distance_not_positive_is_refused() {
        let mut k = Kernel::default();
        let b = create_plane(&mut k, Point3::new(0.0, 0.0, 0.0), 9.0, 8.0).expect("plane");
        let f = *b.face_list().first().expect("face");
        let e = *b.edge_list().first().expect("edge");
        for d in [0.0, -1.0, f64::NAN] {
            assert!(matches!(
                extend_trim(&mut k, &b, f, e, d),
                Err(SolidError::InvalidInput { .. })
            ));
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
