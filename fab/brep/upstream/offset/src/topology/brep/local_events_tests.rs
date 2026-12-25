
    use super::*;
    use crate::math::Point3;
    use crate::primitive::api_primitives::create_box;
    use crate::topology::brep::p1 as bp1;

    /// The face of `b` whose plane holds `at`, and that plane.
    fn face_plane_at(b: &Brep, at: Point3) -> (FaceId, Plane) {
        bp1::faces(b, None)
            .unwrap()
            .into_iter()
            .find_map(|f| {
                let s = face_ops::surface(b, f).unwrap()?;
                let SurfaceKind::Plane(p) = s.kind() else {
                    return None;
                };
                let (n, q) = plane_parts(p);
                (n.dot(at - q).abs() < 1e-9 && on_face(b, f, at)).then(|| (f, p.clone()))
            })
            .unwrap()
    }

    /// Whether `at` is inside the box of the face's vertices (enough for boxes).
    fn on_face(b: &Brep, f: FaceId, at: Point3) -> bool {
        let vs = crate::topology::face::p4::vertices(b, f, None, false, None).unwrap();
        let ps: Vec<Point3> = vs
            .into_iter()
            .map(|v| vertex::point(b, v).unwrap())
            .collect();
        let lo = |g: fn(&Point3) -> f64| ps.iter().map(g).fold(f64::INFINITY, f64::min) - 1e-9;
        let hi = |g: fn(&Point3) -> f64| ps.iter().map(g).fold(f64::NEG_INFINITY, f64::max) + 1e-9;
        [
            (lo(|p| p.x), hi(|p| p.x), at.x),
            (lo(|p| p.y), hi(|p| p.y), at.y),
            (lo(|p| p.z), hi(|p| p.z), at.z),
        ]
        .iter()
        .all(|&(l, h, v)| l <= v && v <= h)
    }

    fn plane_at(b: &Brep, at: Point3) -> Plane {
        face_plane_at(b, at).1
    }

    #[test]
    fn a_box_corner_follows_its_moved_top() {
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 15.0).unwrap();
        let top = plane_at(&b, Point3::new(5.0, 5.0, 15.0));
        let east = plane_at(&b, Point3::new(10.0, 5.0, 7.5));
        let north = plane_at(&b, Point3::new(5.0, 10.0, 7.5));
        let motion = FaceMotion::new(Vec3::new(0.0, 0.0, -20.0), Vec3::ZERO, Vec3::Z, 0.0).unwrap();
        let (track, basis) = vertex_track(&top, [&east, &north], &motion).unwrap();
        for t in [0.0, 0.25, 0.75, 1.0] {
            let p = track.at(basis, Ivl::from(t)).unwrap();
            for (got, want) in p.iter().zip([10.0, 10.0, 15.0 - 20.0 * t]) {
                assert!(
                    got.lo <= want && want <= got.hi,
                    "t = {t}: {got:?} misses {want}"
                );
                assert!(got.hi - got.lo <= 1e-12, "t = {t}: {got:?} is too wide");
            }
        }
    }

    /// The events and unclassified items of moving the box's top by `(0, 0, dz)`.
    fn box_top_moved(dz: f64) -> (Brep, EventReport) {
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 15.0).unwrap();
        let top = face_plane_at(&b, Point3::new(5.0, 5.0, 15.0)).0;
        let motion = FaceMotion::new(Vec3::new(0.0, 0.0, dz), Vec3::ZERO, Vec3::Z, 0.0).unwrap();
        let report = classify_planar(&k, &b, &[top], &motion).unwrap();
        (b, report)
    }

    /// The box's four vertical edges.
    fn vertical_edges(b: &Brep) -> Vec<EdgeId> {
        let mut out: Vec<EdgeId> = bp1::edges(b, None)
            .unwrap()
            .into_iter()
            .filter(|&e| {
                let vs = edge::vertices(b, e, None).unwrap();
                let [Some(v), Some(w)] = vs[..] else {
                    return false;
                };
                let (p, q) = (vertex::point(b, v).unwrap(), vertex::point(b, w).unwrap());
                p.x == q.x && p.y == q.y
            })
            .collect();
        out.sort();
        out
    }

    fn assert_vanish_at(report: &EventReport, edges: &[EdgeId], t: f64) {
        let mut got: Vec<EdgeId> = report
            .events
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::EdgeVanishes { edge } => Some(edge),
                _ => None,
            })
            .collect();
        got.sort();
        assert_eq!(got, edges, "{report:?}");
        for e in &report.events {
            assert!(
                e.at.lo <= t && t <= e.at.hi && e.at.hi - e.at.lo <= 1e-12,
                "{e:?} misses {t}"
            );
            assert_eq!(e.decided, Decision::Exact, "{e:?}");
        }
    }

    /// The faces of `report` that close to an edge, sorted.
    fn closing_to_edges(report: &EventReport) -> Vec<FaceId> {
        let mut out: Vec<FaceId> = report
            .events
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::FaceToEdge { face } => Some(face),
                _ => None,
            })
            .collect();
        out.sort();
        out
    }

    /// The 10 x 10 x 15 box's four sides, sorted.
    fn box_sides(b: &Brep) -> Vec<FaceId> {
        let mut out: Vec<FaceId> = [(10.0, 5.0), (0.0, 5.0), (5.0, 0.0), (5.0, 10.0)]
            .into_iter()
            .map(|(x, y)| face_plane_at(b, Point3::new(x, y, 7.5)).0)
            .collect();
        out.sort();
        out
    }

    #[test]
    fn a_box_top_moved_past_the_bottom_makes_its_side_edges_vanish() {
        let (b, report) = box_top_moved(-20.0);
        assert_vanish_at(&report, &vertical_edges(&b), 0.75);
        assert!(report.unclassified.is_empty(), "{report:?}");
        // each side loses both its vertical edges there: its top and bottom edges meet
        assert_eq!(closing_to_edges(&report), box_sides(&b), "{report:?}");
    }

    #[test]
    fn a_box_top_moved_less_than_its_height_has_no_event() {
        let (_, report) = box_top_moved(-10.0);
        assert!(
            report.events.is_empty() && report.unclassified.is_empty(),
            "{report:?}"
        );
    }

    #[test]
    fn an_event_at_the_end_of_the_move_is_reported() {
        let (b, report) = box_top_moved(-15.0);
        assert_vanish_at(&report, &vertical_edges(&b), 1.0);
        assert_eq!(closing_to_edges(&report), box_sides(&b), "{report:?}");
    }

    #[test]
    fn a_vertex_of_four_faces_is_unclassified() {
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_pyramid(
            &mut k,
            Point3::new(0.0, 0.0, 0.0),
            10.0,
            10.0,
        )
        .unwrap();
        let base = face_plane_at(&b, Point3::new(0.0, 0.0, 0.0)).0;
        let down = FaceMotion::new(Vec3::new(0.0, 0.0, -1.0), Vec3::ZERO, Vec3::Z, 0.0).unwrap();
        let report = classify_planar(&k, &b, &[base], &down).unwrap();
        assert!(
            report.events.is_empty() && report.unclassified.is_empty(),
            "{report:?}"
        );

        // the side through (5, 0, 0) and the apex: its middle is the triangle's centroid
        let middle = Point3::new(10.0 / 3.0, 0.0, 10.0 / 3.0);
        let (side, plane) = face_plane_at(&b, middle);
        let (n, _) = plane_parts(&plane);
        let out = FaceMotion::new(n, Vec3::ZERO, Vec3::Z, 0.0).unwrap();
        let report = classify_planar(&k, &b, &[side], &out).unwrap();
        assert!(
            report
                .unclassified
                .iter()
                .any(|u| matches!(u, Unclassified::VertexDegree { degree: 4, .. })),
            "{report:?}"
        );
    }

    /// The report of turning the box's top by `angle` about the line `x = 0, z = 15`.
    fn box_top_turned(angle: f64) -> (Brep, EventReport) {
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 15.0).unwrap();
        let top = face_plane_at(&b, Point3::new(5.0, 5.0, 15.0)).0;
        let motion = FaceMotion::new(
            Vec3::ZERO,
            Point3::new(0.0, 0.0, 15.0),
            Vec3::new(0.0, 1.0, 0.0),
            angle,
        )
        .unwrap();
        let report = classify_planar(&k, &b, &[top], &motion).unwrap();
        (b, report)
    }

    /// The box's vertical edges at `x = 10`.
    fn far_vertical_edges(b: &Brep) -> Vec<EdgeId> {
        vertical_edges(b)
            .into_iter()
            .filter(|&e| {
                let Some(v) = edge::vertices(b, e, None).unwrap()[0] else {
                    return false;
                };
                vertex::point(b, v).unwrap().x == 10.0
            })
            .collect()
    }

    fn vanishing(report: &EventReport) -> Vec<(EdgeId, Ivl, Decision)> {
        let mut out: Vec<_> = report
            .events
            .iter()
            .filter_map(|e| match e.kind {
                EventKind::EdgeVanishes { edge } => Some((edge, e.at, e.decided)),
                _ => None,
            })
            .collect();
        out.sort_by_key(|x| x.0);
        out
    }

    #[test]
    fn a_box_top_turned_about_an_edge_drops_its_far_side_edges() {
        let angle = det::atan(3.0);
        let (b, report) = box_top_turned(angle);
        let want = det::atan(1.5) / angle;
        let got = vanishing(&report);
        assert_eq!(
            got.iter().map(|x| x.0).collect::<Vec<_>>(),
            far_vertical_edges(&b),
            "{report:?}"
        );
        // the turned top's own four edges have a line that turns: no closed form in L2a
        let not_closed = report
            .unclassified
            .iter()
            .filter(|u| matches!(u, Unclassified::NotClosedForm { .. }))
            .count();
        assert_eq!(not_closed, 4, "{report:?}");
        for (_, at, decided) in got {
            assert!(
                at.lo <= want && want <= at.hi && at.hi - at.lo <= 1e-12,
                "{at:?} misses {want}"
            );
            assert_eq!(decided, Decision::Certified);
        }
        // the side at x = 10 loses both its vertical edges at one fraction (their scaled
        // lengths are the same wave): its top edge comes down onto its bottom edge. That top
        // edge is the turned top's own, whose length L2 does not follow, so the closure is
        // not decided
        let east = face_plane_at(&b, Point3::new(10.0, 5.0, 7.5)).0;
        assert_eq!(closing_to_edges(&report), vec![east], "{report:?}");
        for e in report
            .events
            .iter()
            .filter(|e| e.kind == (EventKind::FaceToEdge { face: east }))
        {
            assert!(
                e.at.lo <= want && want <= e.at.hi && e.at.hi - e.at.lo <= 1e-12,
                "{e:?}"
            );
            assert_eq!(e.decided, Decision::Ambiguous, "{e:?}");
        }
    }

    #[test]
    fn a_turn_short_of_the_event_has_none() {
        let (_, report) = box_top_turned(det::atan(1.0));
        assert!(report.events.is_empty(), "{report:?}");
        assert!(
            !report
                .unclassified
                .iter()
                .any(|u| matches!(u, Unclassified::Degenerate { .. })),
            "{report:?}"
        );
    }

    #[test]
    fn planes_that_become_parallel_are_unclassified() {
        let angle = 0.6 * std::f64::consts::PI;
        let (b, report) = box_top_turned(angle);
        let want = det::atan(1.5) / angle;
        let got = vanishing(&report);
        assert_eq!(
            got.iter().map(|x| x.0).collect::<Vec<_>>(),
            far_vertical_edges(&b),
            "{report:?}"
        );
        for (_, at, _) in &got {
            assert!(at.lo <= want && want <= at.hi, "{at:?} misses {want}");
            assert!(at.lo.is_finite() && at.hi.is_finite());
        }
        // the two far top corners leave for infinity at the quarter turn
        for e in far_vertical_edges(&b) {
            let far_top = edge::vertices(&b, e, None)
                .unwrap()
                .into_iter()
                .flatten()
                .find(|&v| vertex::point(&b, v).unwrap().z == 15.0)
                .unwrap();
            assert!(
                report
                    .unclassified
                    .contains(&Unclassified::Degenerate { vertex: far_top }),
                "{report:?}"
            );
        }
    }

    #[test]
    fn trig_roots_lists_each_root_in_order() {
        let tau = std::f64::consts::TAU;
        let roots = trig_roots([Ivl::from(0.0), Ivl::from(1.0), Ivl::from(0.0)], tau);
        assert_eq!(roots.len(), 2, "{roots:?}");
        for ((at, decided), want) in roots.iter().zip([0.25, 0.75]) {
            assert!(
                at.lo <= want && want <= at.hi && at.hi - at.lo <= 1e-12,
                "{at:?} misses {want}"
            );
            assert_eq!(*decided, Decision::Certified);
        }
    }

    #[test]
    fn a_turn_of_many_turns_answers_at_once() {
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut k = Kernel::default();
            let b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 15.0).unwrap();
            let top = face_plane_at(&b, Point3::new(5.0, 5.0, 15.0)).0;
            let m = FaceMotion::new(
                Vec3::ZERO,
                Point3::new(0.0, 0.0, 15.0),
                Vec3::new(0.0, 1.0, 0.0),
                1e17,
            )
            .unwrap();
            let _ = send.send(classify_planar(&k, &b, &[top], &m).unwrap());
        });
        let report = receive
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("a turn of 1e17 rad is answered within 10 s");
        assert!(report.events.is_empty(), "{report:?}");
        assert_eq!(report.unclassified, vec![Unclassified::Motion]);
    }

    #[test]
    fn an_edge_that_ends_within_tolerance_of_zero_is_an_event() {
        // the top's z rounds: 0.1 + 1.0 is 1.1000000000000000888, so the top moved down 1.0
        // lands at 0.10000000000000009, within rounding of the bottom at 0.1, short of it
        let mut k = Kernel::default();
        let b = create_box(&mut k, Point3::new(0.0, 0.0, 0.1), 1.0, 1.0, 1.0).unwrap();
        let top = face_plane_at(&b, Point3::new(0.5, 0.5, 1.1)).0;
        let m = FaceMotion::new(Vec3::new(0.0, 0.0, -1.0), Vec3::ZERO, Vec3::Z, 0.0).unwrap();
        let report = classify_planar(&k, &b, &[top], &m).unwrap();
        let edges = report
            .events
            .iter()
            .filter(|e| matches!(e.kind, EventKind::EdgeVanishes { .. }))
            .count();
        assert_eq!(edges, 4, "{report:?}");
        // the four sides close to an edge with them, as undecided as their edges
        assert_eq!(closing_to_edges(&report).len(), 4, "{report:?}");
        for e in &report.events {
            assert!(e.at.hi >= 1.0 - 1e-9, "{e:?}");
        }
    }

    #[test]
    fn trig_roots_certifies_a_root_of_a_small_turn() {
        // 0.3 cos(phi) + 1.1 sin(phi) - its value at 5e-4, over a turn of 1e-3: a root half way
        let angle = 1e-3;
        let (sh, ch) = det::sin_cos(0.5 * angle);
        let c0 = -(0.3 * ch + 1.1 * sh);
        let roots = trig_roots([Ivl::from(c0), Ivl::from(0.3), Ivl::from(1.1)], angle);
        assert_eq!(roots.len(), 1, "{roots:?}");
        let (at, decided) = roots[0];
        assert!(
            at.lo <= 0.5 && 0.5 <= at.hi && at.hi - at.lo <= 1e-9,
            "{at:?}"
        );
        assert_eq!(decided, Decision::Certified);
    }

    /// The events of `report` as (kind, enclosure, decision), sorted by kind.
    fn kinds(report: &EventReport) -> Vec<(EventKind, Ivl, Decision)> {
        let mut out: Vec<_> = report
            .events
            .iter()
            .map(|e| (e.kind, e.at, e.decided))
            .collect();
        out.sort_by_key(|(kind, _, _)| event_key(kind));
        out
    }

    /// The edges of `f` whose two ends have the same `coord`.
    fn edges_level_in(b: &Brep, f: FaceId, coord: fn(&Point3) -> f64) -> Vec<EdgeId> {
        let mut out: Vec<EdgeId> = face4::edges(b, f, None, false, None)
            .unwrap()
            .into_iter()
            .filter(|&e| {
                let vs = edge::vertices(b, e, None).unwrap();
                let [Some(v), Some(w)] = vs[..] else {
                    return false;
                };
                coord(&vertex::point(b, v).unwrap()) == coord(&vertex::point(b, w).unwrap())
            })
            .collect();
        out.sort();
        out
    }

    /// Every event is exactly at `t` and decided exactly.
    fn assert_all_exact_at(report: &EventReport, t: f64) {
        for e in &report.events {
            assert!(
                e.at.lo <= t && t <= e.at.hi && e.at.hi - e.at.lo <= 1e-12,
                "{e:?}"
            );
            assert_eq!(e.decided, Decision::Exact, "{e:?}");
        }
    }

    /// A prism 20 long in z whose section is the trapezoid with base x in [0, 10] at y = 0
    /// and top x in [4, 6] at y = 4: its band at y = 4 is 2 wide, between sides at 45 degrees.
    /// The right side moved 4 in -x moves the band's right edge 4 in -x, so its two long
    /// edges meet half way: the band closes to an edge, and its two short edges vanish.
    #[test]
    fn a_wedge_band_closes_to_an_edge() {
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_wedge(
            &mut k,
            Point3::new(0.0, 0.0, 0.0),
            [10.0, 4.0, 20.0],
            [4.0, 6.0],
            [0.0, 20.0],
        )
        .unwrap();
        let band = face_plane_at(&b, Point3::new(5.0, 4.0, 10.0)).0;
        let right = face_plane_at(&b, Point3::new(8.0, 2.0, 10.0)).0;
        let motion = FaceMotion::new(Vec3::new(-4.0, 0.0, 0.0), Vec3::ZERO, Vec3::Z, 0.0).unwrap();
        let report = classify_planar(&k, &b, &[right], &motion).unwrap();
        let short = edges_level_in(&b, band, |p| p.z);
        assert_eq!(short.len(), 2);
        let got: Vec<EventKind> = kinds(&report)
            .into_iter()
            .map(|(kind, _, _)| kind)
            .collect();
        let mut want: Vec<EventKind> = short
            .iter()
            .map(|&edge| EventKind::EdgeVanishes { edge })
            .collect();
        want.push(EventKind::FaceToEdge { face: band });
        assert_eq!(got, want, "{report:?}");
        assert_all_exact_at(&report, 0.5);
        assert!(report.unclassified.is_empty(), "{report:?}");
    }

    /// The frustum with base x and z in [0, 10] at y = 0 and top x and z in [4, 6] at y = 4:
    /// its top is 2 by 2 and its sides are at 45 degrees, so each unit of rise takes 1 off the
    /// top's half width. The top moved up 2 closes to a point half way.
    #[test]
    fn a_pyramid_frustum_top_closes_to_a_point() {
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_wedge(
            &mut k,
            Point3::new(0.0, 0.0, 0.0),
            [10.0, 4.0, 10.0],
            [4.0, 6.0],
            [4.0, 6.0],
        )
        .unwrap();
        let top = face_plane_at(&b, Point3::new(5.0, 4.0, 5.0)).0;
        let motion = FaceMotion::new(Vec3::new(0.0, 2.0, 0.0), Vec3::ZERO, Vec3::Z, 0.0).unwrap();
        let report = classify_planar(&k, &b, &[top], &motion).unwrap();
        let mut edges = face4::edges(&b, top, None, false, None).unwrap();
        edges.sort();
        let got: Vec<EventKind> = kinds(&report)
            .into_iter()
            .map(|(kind, _, _)| kind)
            .collect();
        let mut want: Vec<EventKind> = edges
            .iter()
            .map(|&edge| EventKind::EdgeVanishes { edge })
            .collect();
        want.push(EventKind::FaceToPoint { face: top });
        assert_eq!(got, want, "{report:?}");
        assert_all_exact_at(&report, 0.5);
        assert!(report.unclassified.is_empty(), "{report:?}");
    }

    /// An L block 20 by 10 (x by y) with a lower step at z = 10 over x in [10, 20] and an
    /// upper top at z = 15 over x in [0, 10], the riser between them at x = 10.
    fn l_block(k: &mut Kernel) -> Brep {
        use crate::curve::curve::Curve;
        use crate::primitive::api_curves::create_line_segment;
        let section = [
            (0.0, 0.0),
            (20.0, 0.0),
            (20.0, 10.0),
            (10.0, 10.0),
            (10.0, 15.0),
            (0.0, 15.0),
        ];
        let curves: Vec<Curve> = (0..section.len())
            .map(|i| {
                let (ax, az) = section[i];
                let (bx, bz) = section[(i + 1) % section.len()];
                Curve::from(
                    create_line_segment(Vec3::new(ax, 0.0, az), Vec3::new(bx, 0.0, bz)).unwrap(),
                )
            })
            .collect();
        let refs: Vec<Option<&Curve>> = curves.iter().map(Some).collect();
        crate::sweep::api_brep::create_linear_sweep(k, &refs, Vec3::Y, 10.0, true).unwrap()
    }

    /// The lower step of [`l_block`] moved up 5 lies on the upper top's plane at the end of the
    /// move; the riser between them closes to an edge there.
    #[test]
    fn a_step_face_moved_flush_becomes_one_plane_with_its_neighbour() {
        let mut k = Kernel::default();
        let b = l_block(&mut k);
        let step = face_plane_at(&b, Point3::new(15.0, 5.0, 10.0)).0;
        let upper = face_plane_at(&b, Point3::new(5.0, 5.0, 15.0)).0;
        let riser = face_plane_at(&b, Point3::new(10.0, 5.0, 12.5)).0;
        let motion = FaceMotion::new(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::Z, 0.0).unwrap();
        let report = classify_planar(&k, &b, &[step], &motion).unwrap();
        let got: Vec<EventKind> = kinds(&report)
            .into_iter()
            .map(|(kind, _, _)| kind)
            .collect();
        let mut want: Vec<EventKind> = edges_level_in(&b, riser, |p| p.x)
            .into_iter()
            .filter(|&e| {
                let vs = edge::vertices(&b, e, None).unwrap();
                let [Some(v), Some(w)] = vs[..] else {
                    return false;
                };
                vertex::point(&b, v).unwrap().y == vertex::point(&b, w).unwrap().y
            })
            .map(|edge| EventKind::EdgeVanishes { edge })
            .collect();
        assert_eq!(want.len(), 2);
        want.push(EventKind::FaceToEdge { face: riser });
        want.push(EventKind::Cosurface {
            faces: [step, upper],
        });
        assert_eq!(got, want, "{report:?}");
        assert_all_exact_at(&report, 1.0);
        assert!(report.unclassified.is_empty(), "{report:?}");
    }

    /// The L block's riser turned by -2 about the line x = 10, z = 10 (along y), where it
    /// meets the step. Its normal +x turns to (cos phi, 0, -sin phi), and its plane holds the
    /// line, as the step's plane z = 10 does: the gap between the planes is 10 cos phi, zero at
    /// phi = -pi / 2, a fraction pi / 4 of the turn, the normals both +z there. Two conditions
    /// at once under a turn are not certified by one sign change: the event is ambiguous.
    #[test]
    fn a_riser_turned_onto_its_step_becomes_one_plane_with_it() {
        let mut k = Kernel::default();
        let b = l_block(&mut k);
        let step = face_plane_at(&b, Point3::new(15.0, 5.0, 10.0)).0;
        let riser = face_plane_at(&b, Point3::new(10.0, 5.0, 12.5)).0;
        let motion =
            FaceMotion::new(Vec3::ZERO, Point3::new(10.0, 0.0, 10.0), Vec3::Y, -2.0).unwrap();
        let report = classify_planar(&k, &b, &[riser], &motion).unwrap();
        let want = std::f64::consts::FRAC_PI_4;
        let found: Vec<&LocalEvent> = report
            .events
            .iter()
            .filter(|e| matches!(e.kind, EventKind::Cosurface { .. }))
            .collect();
        assert_eq!(found.len(), 1, "{report:?}");
        for e in found {
            assert_eq!(
                e.kind,
                EventKind::Cosurface {
                    faces: [riser, step]
                }
            );
            assert!(
                e.at.lo <= want && want <= e.at.hi && e.at.hi - e.at.lo <= 1e-9,
                "{e:?}"
            );
            assert_eq!(e.decided, Decision::Ambiguous, "{e:?}");
        }
    }

    /// The L block of [`l_block`] made by cutting the box 20 x 10 x 15 with a box over the
    /// step: the step's face lies on the tool's bottom, whose surface normal is -z, so only
    /// the face's use turns it to +z. Moved up 5 it lies on the upper top's plane at the end
    /// of the move, both faces facing +z.
    #[test]
    fn a_step_face_cut_by_a_boolean_moved_flush_becomes_one_plane_with_its_neighbour() {
        let mut k = Kernel::default();
        let block = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 20.0, 10.0, 15.0).unwrap();
        let tool = create_box(&mut k, Point3::new(10.0, -1.0, 10.0), 11.0, 12.0, 6.0).unwrap();
        let b = crate::boolean::api_brep::boolean_difference(&mut k, block, tool).unwrap();
        let step = face_plane_at(&b, Point3::new(15.0, 5.0, 10.0)).0;
        let upper = face_plane_at(&b, Point3::new(5.0, 5.0, 15.0)).0;
        let motion = FaceMotion::new(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::Z, 0.0).unwrap();
        let report = classify_planar(&k, &b, &[step], &motion).unwrap();
        let found: Vec<&LocalEvent> = report
            .events
            .iter()
            .filter(|e| matches!(e.kind, EventKind::Cosurface { .. }))
            .collect();
        assert_eq!(found.len(), 1, "{report:?}");
        for e in found {
            assert_eq!(
                e.kind,
                EventKind::Cosurface {
                    faces: [step, upper]
                }
            );
            assert_eq!(
                (e.at.lo, e.at.hi, e.decided),
                (1.0, 1.0, Decision::Exact),
                "{e:?}"
            );
        }
    }

    /// The step moved up 4.999999999999999 stops short of the upper top by the rounding of
    /// that number: its plane is within tolerance of the upper top's at the end of the move,
    /// so they are one plane there, undecided (§3.4: "same plane within tolerance").
    #[test]
    fn a_step_face_moved_within_rounding_of_its_neighbour_is_an_ambiguous_event() {
        let mut k = Kernel::default();
        let b = l_block(&mut k);
        let step = face_plane_at(&b, Point3::new(15.0, 5.0, 10.0)).0;
        let upper = face_plane_at(&b, Point3::new(5.0, 5.0, 15.0)).0;
        let motion = FaceMotion::new(
            Vec3::new(0.0, 0.0, 4.999999999999999),
            Vec3::ZERO,
            Vec3::Z,
            0.0,
        )
        .unwrap();
        let report = classify_planar(&k, &b, &[step], &motion).unwrap();
        let found: Vec<&LocalEvent> = report
            .events
            .iter()
            .filter(|e| matches!(e.kind, EventKind::Cosurface { .. }))
            .collect();
        assert_eq!(found.len(), 1, "{report:?}");
        for e in found {
            assert_eq!(
                e.kind,
                EventKind::Cosurface {
                    faces: [step, upper]
                }
            );
            assert_eq!(
                (e.at.lo, e.at.hi, e.decided),
                (1.0, 1.0, Decision::Ambiguous),
                "{e:?}"
            );
        }
    }

    /// The box's top and its side at x = 10 moved together, with the side at y = 0 (beside
    /// both) given no known orientation: that side is named once, not once for each moved
    /// face beside it.
    #[test]
    fn a_neighbour_of_two_moved_faces_is_named_once() {
        let mut k = Kernel::default();
        let mut b = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 15.0).unwrap();
        let top = face_plane_at(&b, Point3::new(5.0, 5.0, 15.0)).0;
        let east = face_plane_at(&b, Point3::new(10.0, 5.0, 7.5)).0;
        let south = face_plane_at(&b, Point3::new(5.0, 0.0, 7.5)).0;
        let fu = face_ops::outer_faceuse(&b, south).unwrap().unwrap();
        b.faceuse_mut(fu).unwrap().orientation = OrientType::Unknown;
        let motion = FaceMotion::new(Vec3::new(0.0, 0.0, -1.0), Vec3::ZERO, Vec3::Z, 0.0).unwrap();
        let report = classify_planar(&k, &b, &[top, east], &motion).unwrap();
        let named = report
            .unclassified
            .iter()
            .filter(|u| **u == Unclassified::Orientation { face: south })
            .count();
        assert_eq!(named, 1, "{report:?}");
    }

    /// The box's side at x = 10 with a pocket cut into it has two loops: the top moved down
    /// past the bottom takes its vertical edges, but L2 does not follow a face of two loops,
    /// so it is named, not passed over. The other three sides close to an edge.
    #[test]
    fn a_face_of_two_loops_is_named_not_passed_over() {
        let mut k = Kernel::default();
        let block = create_box(&mut k, Point3::new(0.0, 0.0, 0.0), 10.0, 10.0, 15.0).unwrap();
        let tool = create_box(&mut k, Point3::new(9.0, 4.0, 6.0), 2.0, 2.0, 2.0).unwrap();
        let b = crate::boolean::api_brep::boolean_difference(&mut k, block, tool).unwrap();
        let top = face_plane_at(&b, Point3::new(5.0, 5.0, 15.0)).0;
        let east = face_plane_at(&b, Point3::new(10.0, 1.0, 1.0)).0;
        let motion = FaceMotion::new(Vec3::new(0.0, 0.0, -20.0), Vec3::ZERO, Vec3::Z, 0.0).unwrap();
        let report = classify_planar(&k, &b, &[top], &motion).unwrap();
        assert!(
            report
                .unclassified
                .contains(&Unclassified::Loops { face: east }),
            "{report:?}"
        );
        let closing = closing_to_edges(&report);
        assert_eq!(closing.len(), 3, "{report:?}");
        assert!(!closing.contains(&east), "{report:?}");
    }

    /// The band of [`a_wedge_band_closes_to_an_edge`] with one of its long edges taken as not
    /// measured: what that edge does is unknown, so the closure is not exact.
    #[test]
    fn a_closure_resting_on_an_edge_not_measured_is_ambiguous() {
        let mut k = Kernel::default();
        let b = crate::primitive::api_primitives::create_wedge(
            &mut k,
            Point3::new(0.0, 0.0, 0.0),
            [10.0, 4.0, 20.0],
            [4.0, 6.0],
            [0.0, 20.0],
        )
        .unwrap();
        let band = face_plane_at(&b, Point3::new(5.0, 4.0, 10.0)).0;
        let right = face_plane_at(&b, Point3::new(8.0, 2.0, 10.0)).0;
        let motion = FaceMotion::new(Vec3::new(-4.0, 0.0, 0.0), Vec3::ZERO, Vec3::Z, 0.0).unwrap();
        let report = classify_planar(&k, &b, &[right], &motion).unwrap();
        let edges: Vec<LocalEvent> = report
            .events
            .iter()
            .filter(|e| matches!(e.kind, EventKind::EdgeVanishes { .. }))
            .cloned()
            .collect();
        assert_eq!(edges.len(), 2);
        let long = edges_level_in(&b, band, |p| p.x);
        let Some(&one_long) = long.first() else {
            panic!("the band has no long edge: {long:?}")
        };
        // both short edges as the one length -1 + 2t: proven to vanish together at 1/2
        let half = Wave([vec![-1.0], vec![2.0], Exp::new()]);
        let roots: Vec<Option<Wave>> = vec![Some(half); edges.len()];
        let unmeasured: BTreeSet<EdgeId> = [one_long].into_iter().collect();
        let closures = face_closures(&b, &edges, &roots, Basis::Translation, &unmeasured).unwrap();
        let band_closures: Vec<&LocalEvent> = closures
            .iter()
            .filter(|e| e.kind == (EventKind::FaceToEdge { face: band }))
            .collect();
        assert_eq!(band_closures.len(), 1, "{closures:?}");
        for e in band_closures {
            assert_eq!(e.decided, Decision::Ambiguous, "{e:?}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
