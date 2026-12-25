
    use super::*;
    use crate::curve::line::Line;
    use crate::math::det;

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct H(usize, ClassObjectKind);

    impl ClassObject for H {
        fn class_kind(&self) -> ClassObjectKind {
            self.1
        }
    }

    struct Geo(Vec<Curve>);

    impl ClassGeometry<H> for Geo {
        fn curve(&self, o: H) -> Option<&Curve> {
            self.0.get(o.0)
        }
        fn surface(&self, _: H) -> Option<&Surface> {
            None
        }
        fn volume(&self, _: H) -> Option<&crate::surface::volume::Volume> {
            None
        }
        fn point(&self, _: H) -> Option<Point3> {
            None
        }
    }

    fn setup(k: &Kernel, bounds: &[f64]) -> (Geo, CurveClassification<H>) {
        let line = Line::from_points(Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 0.0, 0.0), 3);
        let geo = Geo(vec![Curve::from(line)]);
        let mut cc = CurveClassification::<H>::new(k);
        cc.set_curve(Some(H(0, ClassObjectKind::Curve)), false);
        let n = bounds.len() - 1;
        cc.set_size(k, n).expect("size");
        for (i, w) in bounds.windows(2).enumerate() {
            let ivl = cc.at_mut(i).expect("interval");
            ivl.interval = Extent1d::from_min_max(w[0], w[1]);
        }
        (geo, cc)
    }

    #[test]
    fn nan_curve_ends_skip_the_edge_lookup() {
        let k = Kernel::default();
        let (geometry, _) = setup(&k, &[0.0, 1.0]);
        let missing_edge = H(1, ClassObjectKind::Edge);
        let edge_curve = &geometry.0[0];
        let curve = Curve::from(Line::from_points(
            Point3::new(-f64::MAX, 0.0, 0.0),
            Point3::new(f64::MAX, 0.0, 0.0),
            3,
        ));
        let interval = Extent1d::from_min_max(0.0, 1.0);
        let a = curve.evaluate_point(&k, interval.min()).unwrap();
        let b = curve.evaluate_point(&k, interval.max()).unwrap();
        assert!(a.distance(b).is_nan());
        let runs = curve_piece_runs_along_edge(
            &k,
            &geometry,
            (missing_edge, edge_curve),
            &curve,
            &interval,
            1e-5,
        )
        .unwrap();
        assert!(!runs);
    }

    #[test]
    fn find_interval_inside_and_boundary() {
        let k = Kernel::default();
        let (geo, cc) = setup(&k, &[0.0, 1.0, 2.0]);
        let tol = 1e-6;
        let r = cc
            .find_interval(&k, &geo, 0.5, BIG_DOUBLE, tol)
            .expect("inside");
        assert_eq!((r.index, r.position), (0, IntervalPosition::Inside));
        let r = cc
            .find_interval(&k, &geo, 1.0, BIG_DOUBLE, tol)
            .expect("boundary");
        assert_eq!((r.index, r.position), (0, IntervalPosition::End));
        let r = cc
            .find_interval(&k, &geo, 1.5, BIG_DOUBLE, tol)
            .expect("inside");
        assert_eq!((r.index, r.position), (1, IntervalPosition::Inside));
    }

    /// #18342: on a line 2 469 134 long over [0, 1] (a loop bisector across an
    /// infinite cylinder's ±1234567 axial sentinel range), a parameter 1.43e-9 inside
    /// an interval end is within `SM_EFF_ZERO_PARAM` of it yet 3.5e-3 away in 3D: it is
    /// an interior point, not that end. Within the 3D tolerance it still snaps.
    #[test]
    fn find_interval_does_not_snap_a_3d_distinct_point_on_a_fast_curve() {
        let k = Kernel::default();
        let line = Line::from_points(
            Point3::new(0.0, 0.0, 1_234_567.0),
            Point3::new(0.0, 0.0, -1_234_567.0),
            3,
        );
        let geo = Geo(vec![Curve::from(line)]);
        let mut cc = CurveClassification::<H>::new(&k);
        cc.set_curve(Some(H(0, ClassObjectKind::Curve)), false);
        cc.set_size(&k, 2).expect("size");
        for (i, w) in [0.0, 0.5, 1.0].windows(2).enumerate() {
            cc.at_mut(i).expect("interval").interval = Extent1d::from_min_max(w[0], w[1]);
        }
        let tol = 1e-7;
        // 3.538e-3 above the end at 0.5 (z = 0): a distinct point inside interval 0
        let far = 0.5 - 3.538e-3 / 2_469_134.0;
        assert!(0.5 - far < crate::math::EFF_ZERO_PARAM);
        let r = cc
            .find_interval(&k, &geo, far, BIG_DOUBLE, tol)
            .expect("far");
        assert_eq!((r.index, r.position), (0, IntervalPosition::Inside));
        // the same distance past the end, at the start of interval 1
        let far = 0.5 + 3.538e-3 / 2_469_134.0;
        let r = cc
            .find_interval(&k, &geo, far, BIG_DOUBLE, tol)
            .expect("far");
        assert_eq!((r.index, r.position), (1, IntervalPosition::Inside));
        // 1e-9 in 3D: the same point, snapped as before
        let near = 0.5 - 1e-9 / 2_469_134.0;
        let r = cc
            .find_interval(&k, &geo, near, BIG_DOUBLE, tol)
            .expect("near");
        assert_eq!((r.index, r.position), (0, IntervalPosition::End));
    }

    /// #31831: on an interval shorter than `EFF_ZERO_PARAM` (e.g. a 1e-4 seam stub on an
    /// `R = 10_000` sphere), `param == ivl.min()` lies within `EFF_ZERO_PARAM` of `ivl.max()`
    /// too, and must match `Start` rather than `End`.
    #[test]
    fn find_interval_prefers_nearer_end_on_short_interval() {
        let k = Kernel::default();
        let line = Line::from_points(
            Point3::new(0.0, 0.0, -10_000.0),
            Point3::new(0.0, 0.0, 10_000.0),
            3,
        );
        let geo = Geo(vec![Curve::from(line)]);
        let mut cc = CurveClassification::<H>::new(&k);
        cc.set_curve(Some(H(0, ClassObjectKind::Curve)), false);
        cc.set_size(&k, 2).expect("size");
        let stub = 3.5e-9;
        assert!(stub < crate::math::EFF_ZERO_PARAM);
        cc.at_mut(0).expect("stub").interval = Extent1d::from_min_max(0.0, stub);
        cc.at_mut(1).expect("rest").interval = Extent1d::from_min_max(stub, 1.0);
        let tol = 1e-5;
        let r0 = cc
            .find_interval(&k, &geo, 0.0, BIG_DOUBLE, tol)
            .expect("start");
        assert_eq!((r0.index, r0.position), (0, IntervalPosition::Start));
        let r1 = cc
            .find_interval(&k, &geo, stub, BIG_DOUBLE, tol)
            .expect("end");
        assert_eq!((r1.index, r1.position), (0, IntervalPosition::End));
    }

    /// #31831: inserting a sub-`EFF_ZERO_PARAM` interior vertex before the endpoint vertex
    /// must split the short interval in monotone parameter order without inverting endpoints
    /// or overlapping intervals.
    #[test]
    fn insert_point_class_keeps_monotone_intervals_for_reversed_presnap_vertices() {
        let k = Kernel::default();
        let mut brep = crate::topology::Brep::new();
        let mut add_v = |x: f64| {
            brep.add_vertex_record(crate::topology::Vertex {
                point: Point3::new(x, 0.0, 0.0),
                tolerance: 1e-5,
                ..Default::default()
            })
            .expect("vertex")
        };
        let v_start = add_v(0.0);
        let v_near_start = add_v(2e-5);
        let v_near_end = add_v(10_000.0 - 2e-5);
        let v_end = add_v(10_000.0);
        let line = Line::from_points(
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(10_000.0, 0.0, 0.0),
            3,
        );
        let geo = EditedBox {
            brep,
            curve: Curve::from(line),
            records: crate::topology::topology::NotifyRecords::default(),
            attributes: crate::geom::attribute::AttributeStore::default(),
        };
        let mut cc = CurveClassification::<T>::new(&k);
        cc.set_curve(Some(T::Curve), false);
        cc.set_size(&k, 1).expect("size");
        cc.at_mut(0).expect("ivl").interval = Extent1d::from_min_max(0.0, 1.0);
        let make_pc = |v: VertexId, t: f64| {
            let mut pc = PointClassification::new(1e-5);
            pc.set_class_object(
                PointClassType::Vertex,
                Some(T::Entity(EntityRef::Vertex(v))),
            );
            pc.set_pre_snap_param(t);
            pc
        };
        let dt = 2e-9;
        assert!(dt < crate::math::EFF_ZERO_PARAM);
        // Insert inner vertices first (snapping to 0.0 and 1.0), then endpoint vertices.
        cc.insert_point_class(&k, &geo, &make_pc(v_near_start, dt), dt, BIG_DOUBLE, false)
            .expect("near start");
        cc.insert_point_class(
            &k,
            &geo,
            &make_pc(v_near_end, 1.0 - dt),
            1.0 - dt,
            BIG_DOUBLE,
            false,
        )
        .expect("near end");
        cc.insert_point_class(&k, &geo, &make_pc(v_start, 0.0), 0.0, BIG_DOUBLE, false)
            .expect("start");
        cc.insert_point_class(&k, &geo, &make_pc(v_end, 1.0), 1.0, BIG_DOUBLE, false)
            .expect("end");

        assert_eq!(cc.size(), 3);
        let ivls: Vec<_> = (0..cc.size()).map(|i| *cc.at(i).expect("ivl")).collect();
        assert_eq!(ivls[0].interval.min(), 0.0);
        assert_eq!(ivls[0].interval.max(), dt);
        assert_eq!(
            ivls[0].start.object(),
            Some(T::Entity(EntityRef::Vertex(v_start)))
        );
        assert_eq!(
            ivls[0].end.object(),
            Some(T::Entity(EntityRef::Vertex(v_near_start)))
        );
        assert_eq!(ivls[1].interval.min(), dt);
        assert_eq!(ivls[1].interval.max(), 1.0 - dt);
        assert_eq!(
            ivls[1].start.object(),
            Some(T::Entity(EntityRef::Vertex(v_near_start)))
        );
        assert_eq!(
            ivls[1].end.object(),
            Some(T::Entity(EntityRef::Vertex(v_near_end)))
        );
        assert_eq!(ivls[2].interval.min(), 1.0 - dt);
        assert_eq!(ivls[2].interval.max(), 1.0);
        assert_eq!(
            ivls[2].start.object(),
            Some(T::Entity(EntityRef::Vertex(v_near_end)))
        );
        assert_eq!(
            ivls[2].end.object(),
            Some(T::Entity(EntityRef::Vertex(v_end)))
        );

        // A rejected reversed boundary split (mid already classified to another object)
        // must leave the interval bounds and existing boundary classification unchanged.
        let mut rejected = CurveClassification::<T>::new(&k);
        rejected.set_curve(Some(T::Curve), false);
        rejected.set_size(&k, 1).expect("size");
        {
            let slot = rejected.at_mut(0).expect("ivl");
            slot.interval = Extent1d::from_min_max(dt, 1.0);
            slot.start = make_pc(v_near_start, dt);
            slot.mid.set_class_object(
                PointClassType::Vertex,
                Some(T::Entity(EntityRef::Vertex(v_end))),
            );
        }
        let inserted = rejected
            .insert_point_class(&k, &geo, &make_pc(v_start, 0.0), 0.0, BIG_DOUBLE, false)
            .expect("rejected start");
        assert!(!inserted);
        assert_eq!(rejected.size(), 1);
        let unchanged = *rejected.at(0).expect("ivl");
        assert_eq!(unchanged.interval.min(), dt);
        assert_eq!(
            unchanged.start.object(),
            Some(T::Entity(EntityRef::Vertex(v_near_start)))
        );
    }

    #[test]
    fn find_interval_snaps_on_the_parameter_without_a_curve() {
        // no classification curve: no 3D separation to measure, so upstream's
        // parameter snap stands instead of failing on the missing curve
        let k = Kernel::default();
        let geo = Geo(Vec::new());
        let mut cc = CurveClassification::<H>::new(&k);
        cc.set_size(&k, 2).expect("size");
        for (i, w) in [0.0, 0.5, 1.0].windows(2).enumerate() {
            cc.at_mut(i).expect("interval").interval = Extent1d::from_min_max(w[0], w[1]);
        }
        let r = cc
            .find_interval(&k, &geo, 0.5 - 1e-9, BIG_DOUBLE, 1e-6)
            .expect("snaps to the end");
        assert_eq!((r.index, r.position), (0, IntervalPosition::End));
        let r = cc
            .find_interval(&k, &geo, 0.5 + 1e-9, BIG_DOUBLE, 1e-6)
            .expect("snaps to the start");
        assert_eq!((r.index, r.position), (1, IntervalPosition::Start));
    }

    #[test]
    fn find_interval_beyond_the_ends_snaps_on_a_straight_curve() {
        // upstream tests the signed distance along the tangent against the end point, which
        // is on the wrong side for a parameter beyond a monotone curve: it always snaps
        let k = Kernel::default();
        let (geo, cc) = setup(&k, &[0.0, 1.0]);
        let r = cc
            .find_interval(&k, &geo, 5.0, BIG_DOUBLE, 1e-6)
            .expect("snaps to the end");
        assert_eq!((r.index, r.position), (0, IntervalPosition::End));
        assert_eq!(r.end_dist_3d, 4.0);
        let r = cc
            .find_interval(&k, &geo, -5.0, BIG_DOUBLE, 1e-6)
            .expect("snaps to the start");
        assert_eq!((r.index, r.position), (0, IntervalPosition::Start));
        assert_eq!(r.end_dist_3d, 5.0);
    }

    #[test]
    fn insert_splits_the_interval() {
        let k = Kernel::default();
        let (geo, mut cc) = setup(&k, &[0.0, 1.0]);
        let pc = PointClassification::<H>::new(1e-6);
        let r = cc.insert_point_class(&k, &geo, &pc, 0.5, BIG_DOUBLE, false);
        assert!(r.is_ok(), "{r:?}");
    }

    #[test]
    fn remove_end_resets_classification() {
        let k = Kernel::default();
        let (_, mut cc) = setup(&k, &[0.0, 1.0]);
        let ivl = cc.at_mut(0).expect("ivl");
        ivl.start
            .set_class_object(PointClassType::Curve, Some(H(0, ClassObjectKind::Curve)));
        cc.remove_point_class(0, IntervalPosition::Start)
            .expect("remove");
        assert_eq!(
            cc.at(0).expect("ivl").start.point_class(),
            PointClassType::Unknown
        );
        let e = cc
            .remove_point_class(0, IntervalPosition::Inside)
            .unwrap_err();
        assert_eq!(
            e.intersect_failure(),
            Some(&IntersectFailure::PositionNotAnEnd)
        );
        assert_eq!(e.sm_status(), Some(crate::error::SM_ERR));
        let e = cc
            .remove_point_class(3, IntervalPosition::Start)
            .unwrap_err();
        assert_eq!(
            e.intersect_failure(),
            Some(&IntersectFailure::IntervalIndexPastEnd { index: 3, size: 1 })
        );
    }

    /// A parameter off an end of the classified curve, whose end point (a surf/surf/surf
    /// point) lies a unit beyond it, is refused with the distance and the tolerance it would
    /// snap within.
    #[test]
    fn a_parameter_off_the_curve_names_the_end_and_its_distance() {
        let k = Kernel::default();
        let (geo, mut cc) = setup(&k, &[0.0, 1.0]);
        let ivl = cc.at_mut(0).expect("ivl");
        ivl.start.set_sss_point(Point3::new(-3.0, 0.0, 0.0));
        ivl.end.set_sss_point(Point3::new(3.0, 0.0, 0.0));
        for (param, past_end) in [(-2.0, false), (2.0, true)] {
            let e = cc
                .find_interval(&k, &geo, param, BIG_DOUBLE, 1e-6)
                .unwrap_err();
            let Some(&IntersectFailure::ParameterOffClassifiedCurve {
                past_end: end,
                distance,
                tolerance,
            }) = e.intersect_failure()
            else {
                panic!("{e}");
            };
            assert_eq!(end, past_end);
            assert!((distance - 1.0).abs() < 1e-9, "{distance}");
            assert!(tolerance > 0.0 && tolerance < distance, "{tolerance}");
            assert_eq!(e.sm_status(), Some(crate::error::SM_ERR_OUTSIDE_OF_DOMAIN));
        }
    }

    #[test]
    fn find_interval_without_intervals_is_an_error() {
        let k = Kernel::default();
        let (geo, _) = setup(&k, &[0.0, 1.0]);
        let mut cc = CurveClassification::<H>::new(&k);
        cc.set_curve(Some(H(0, ClassObjectKind::Curve)), false);
        // upstream reads m_pData[0]: undefined
        assert!(cc.find_interval(&k, &geo, 0.5, BIG_DOUBLE, 1e-6).is_err());
        assert!(cc.find_point_class(&k, &geo, 0.5, 1e-6).is_err());
    }

    #[test]
    fn find_point_class_returns_the_boundary_or_interior() {
        let k = Kernel::default();
        let (geo, mut cc) = setup(&k, &[0.0, 1.0, 2.0]);
        let edge = H(1, ClassObjectKind::Edge);
        cc.at_mut(0)
            .expect("ivl")
            .mid
            .set_class_object(PointClassType::Edge, Some(edge));
        let pc = cc.find_point_class(&k, &geo, 0.5, 1e-6).expect("inside");
        assert_eq!(pc.point_class(), PointClassType::Edge);
        let pc = cc.find_point_class(&k, &geo, 1.5, 1e-6).expect("inside");
        assert_eq!(pc.point_class(), PointClassType::Unknown);
    }

    #[test]
    fn is_coincident_follows_the_interval_interiors() {
        let k = Kernel::default();
        let (geo, mut cc) = setup(&k, &[0.0, 1.0, 2.0]);
        let edge = H(1, ClassObjectKind::Edge);
        for j in 0..2 {
            cc.at_mut(j)
                .expect("ivl")
                .mid
                .set_class_object(PointClassType::Edge, Some(edge));
        }
        let tol = 1e-6;
        let all = Extent1d::from_min_max(0.2, 1.8);
        assert!(cc.is_coincident(&k, &geo, &all, tol).expect("walk"));
        // an interval that only touches the second interval at its start skips it
        let first = Extent1d::from_min_max(0.2, 1.0);
        assert!(cc.is_coincident(&k, &geo, &first, tol).expect("walk"));
        cc.at_mut(1)
            .expect("ivl")
            .mid
            .set_class_object(PointClassType::Unknown, None);
        assert!(!cc.is_coincident(&k, &geo, &all, tol).expect("walk"));
        assert!(cc.is_coincident(&k, &geo, &first, tol).expect("walk"));
    }

    #[test]
    fn squeeze_without_overlaps_changes_nothing() {
        let k = Kernel::default();
        let (geo, mut cc) = setup(&k, &[0.0, 1.0, 2.0]);
        let (_, mut other) = setup(&k, &[0.0, 1.0, 2.0]);
        let before = cc.clone();
        fix_problems_by_squeezing(&k, &geo, &mut cc, &mut other).expect("squeeze");
        assert_eq!(cc.size(), before.size());
        // a zero-length interval maps to one boundary of `other`: it is squeezed out
        // (ConnectIntervals)
        let (_, mut squeezed) = setup(&k, &[0.0, 1.0, 1.0, 2.0]);
        fix_problems_by_squeezing(&k, &geo, &mut squeezed, &mut other).expect("squeeze");
        assert_eq!(squeezed.size(), 2);
    }

    /// A unit box with handles for its entities, `H(index into entities, kind)`, and the
    /// classification curves after them.
    struct BoxGeo {
        brep: crate::topology::Brep,
        entities: Vec<EntityRef>,
        curves: Vec<Curve>,
    }

    impl BoxGeo {
        fn handle(&self, e: EntityRef) -> H {
            let kind = match e {
                EntityRef::Vertex(_) => ClassObjectKind::Vertex,
                EntityRef::Edge(_) => ClassObjectKind::Edge,
                _ => ClassObjectKind::Face,
            };
            let i = self.entities.iter().position(|&x| x == e).expect("listed");
            H(i, kind)
        }
        fn vertex_at(&self, p: Point3) -> VertexId {
            crate::topology::brep::p1::vertices(&self.brep, None)
                .expect("vertices")
                .into_iter()
                .find(|&v| {
                    topo_vertex::point(&self.brep, v)
                        .expect("point")
                        .distance(p)
                        < 1e-12
                })
                .expect("a vertex there")
        }
    }

    impl ClassGeometry<H> for BoxGeo {
        fn curve(&self, o: H) -> Option<&Curve> {
            self.curves.get(o.0.checked_sub(self.entities.len())?)
        }
        fn surface(&self, _: H) -> Option<&Surface> {
            None
        }
        fn volume(&self, _: H) -> Option<&crate::surface::volume::Volume> {
            None
        }
        fn point(&self, _: H) -> Option<Point3> {
            None
        }
        fn topology_entity(&self, o: H) -> Option<(&crate::topology::Brep, EntityRef)> {
            self.entities.get(o.0).map(|&e| (&self.brep, e))
        }
        fn topology_handle(&self, e: EntityRef) -> Option<H> {
            self.entities.contains(&e).then(|| self.handle(e))
        }
    }

    /// The top face of the unit box, its edge from (0, 0, 1) to (1, 0, 1) and the vertex
    /// (1, 0, 1); a classification of the line from `from` to (1, 0, 1) on that face, one
    /// interval, its start unclassified and its end on the vertex.
    fn along_top_edge(from: Point3) -> (Kernel, BoxGeo, CurveClassification<H>, H) {
        along_top_edge_by(Curve::from(Line::from_points(
            from,
            Point3::new(1.0, 0.0, 1.0),
            3,
        )))
    }

    /// [`along_top_edge`] for `curve`, which ends at (1, 0, 1) at parameter 1 and is
    /// classified over `[0, 1]`.
    fn along_top_edge_by(curve: Curve) -> (Kernel, BoxGeo, CurveClassification<H>, H) {
        let mut k = Kernel::default();
        let brep = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(0.0, 0.0, 0.0),
            1.0,
            1.0,
            1.0,
        )
        .expect("box");
        let mut entities = Vec::new();
        for v in crate::topology::brep::p1::vertices(&brep, None).expect("vertices") {
            entities.push(EntityRef::Vertex(v));
        }
        for e in crate::topology::brep::p1::edges(&brep, None).expect("edges") {
            entities.push(EntityRef::Edge(e));
        }
        for f in crate::topology::brep::p1::faces(&brep, None).expect("faces") {
            entities.push(EntityRef::Face(f));
        }
        let end = Point3::new(1.0, 0.0, 1.0);
        let geo = BoxGeo {
            brep,
            entities,
            curves: vec![curve],
        };
        let (corner, other, far) = (
            geo.vertex_at(end),
            geo.vertex_at(Point3::new(0.0, 0.0, 1.0)),
            geo.vertex_at(Point3::new(0.0, 1.0, 1.0)),
        );
        let faces_of = |v| topo_vertex::faces(&geo.brep, v).expect("faces");
        let top = faces_of(corner)
            .into_iter()
            .find(|f| faces_of(other).contains(f) && faces_of(far).contains(f))
            .expect("top face");
        let edge = topo_vertex::edges(&geo.brep, corner, Some(top))
            .expect("edges")
            .into_iter()
            .find(|&e| {
                [
                    topo_edge::start_vertex(&geo.brep, e),
                    topo_edge::end_vertex(&geo.brep, e),
                ]
                .into_iter()
                .any(|v| v.expect("vertex") == Some(other))
            })
            .expect("the edge along x");
        let mut cc = CurveClassification::<H>::new(&k);
        cc.set_curve(Some(H(geo.entities.len(), ClassObjectKind::Curve)), false);
        cc.set_face(Some(geo.handle(EntityRef::Face(top))));
        cc.set_size(&k, 1).expect("size");
        let ivl = cc.at_mut(0).expect("interval");
        ivl.interval = Extent1d::from_min_max(0.0, 1.0);
        ivl.end.set_class_object(
            PointClassType::Vertex,
            Some(geo.handle(EntityRef::Vertex(corner))),
        );
        let edge = geo.handle(EntityRef::Edge(edge));
        (k, geo, cc, edge)
    }

    /// A handle that is its entity (the vertices and edges a split makes have theirs), or
    /// the classification's curve.
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum T {
        Entity(EntityRef),
        Curve,
    }

    impl ClassObject for T {
        fn class_kind(&self) -> ClassObjectKind {
            match self {
                Self::Entity(EntityRef::Vertex(_)) => ClassObjectKind::Vertex,
                Self::Entity(EntityRef::Edge(_)) => ClassObjectKind::Edge,
                Self::Entity(_) => ClassObjectKind::Face,
                Self::Curve => ClassObjectKind::Curve,
            }
        }
    }

    /// A unit box that a classification's merges edit, and the classification's curve.
    struct EditedBox {
        brep: crate::topology::Brep,
        curve: Curve,
        records: crate::topology::topology::NotifyRecords,
        attributes: crate::geom::attribute::AttributeStore,
    }

    fn entity_key(e: EntityRef) -> crate::geom::object::ObjectRef {
        let (kind, index) = match e {
            EntityRef::Brep(v) => (16011, v.index()),
            EntityRef::Shell(v) => (16013, v.index()),
            EntityRef::Face(v) => (16002, v.index()),
            EntityRef::Loop(v) => (16003, v.index()),
            EntityRef::Edge(v) => (16016, v.index()),
            EntityRef::Vertex(v) => (16021, v.index()),
            EntityRef::Region(v) => (16012, v.index()),
            EntityRef::Faceuse(v) => (16022, v.index()),
            EntityRef::Loopuse(v) => (16004, v.index()),
            EntityRef::Edgeuse(v) => (16005, v.index()),
            EntityRef::Vertexuse(v) => (16006, v.index()),
        };
        crate::geom::object::ObjectRef {
            key: crate::geom::attribute::ObjectKey((kind as u64) << 32 | u64::from(index)),
            type_code: kind,
        }
    }

    fn edge_curve_key(e: crate::topology::EdgeId, kind: i64) -> crate::geom::object::ObjectRef {
        crate::geom::object::ObjectRef {
            key: crate::geom::attribute::ObjectKey((1 << 48) | u64::from(e.index())),
            type_code: kind,
        }
    }

    impl ClassGeometry<T> for EditedBox {
        fn curve(&self, o: T) -> Option<&Curve> {
            (o == T::Curve).then_some(&self.curve)
        }
        fn surface(&self, _: T) -> Option<&Surface> {
            None
        }
        fn volume(&self, _: T) -> Option<&crate::surface::volume::Volume> {
            None
        }
        fn point(&self, _: T) -> Option<Point3> {
            None
        }
        fn topology_entity(&self, o: T) -> Option<(&crate::topology::Brep, EntityRef)> {
            match o {
                T::Entity(e) => Some((&self.brep, e)),
                T::Curve => None,
            }
        }
        fn topology_handle(&self, e: EntityRef) -> Option<T> {
            Some(T::Entity(e))
        }
    }

    impl crate::intersect::curve_class::p5::ClassGeometryMut<T> for EditedBox {
        fn curve_mut(&mut self, o: T) -> Option<&mut Curve> {
            (o == T::Curve).then_some(&mut self.curve)
        }
        fn topology_entity_mut(&mut self, o: T) -> Option<(&mut crate::topology::Brep, EntityRef)> {
            match o {
                T::Entity(e) => Some((&mut self.brep, e)),
                T::Curve => None,
            }
        }
    }

    impl MergeIntervalBrep<T> for EditedBox {
        fn merge_context(
            &mut self,
            o: T,
        ) -> Option<crate::intersect::curve_class::p6::MergeContext<'_, T>> {
            let T::Entity(target) = o else {
                return None;
            };
            Some(crate::intersect::curve_class::p6::MergeContext {
                brep: &mut self.brep,
                target,
                handle: Box::new(T::Entity),
                notifications: topo_edge::NotifyEnv {
                    records: &mut self.records,
                    attributes: &mut self.attributes,
                    context: None,
                    key_of: &entity_key,
                },
                curve_ref: &edge_curve_key,
            })
        }
    }

    /// A curve along the unit box's top edge from (0, 0, 1) to (1, 0, 1), classified in `n`
    /// intervals that all run along that edge, their inner ends on it; then those ends
    /// merged in turn, each splitting the edge. Returns the polls the merges made, having
    /// checked that every interval ended up on the piece of the edge between its own ends.
    fn polls_of_splitting_an_edge_under(n: usize) -> u64 {
        let mut k = Kernel::default();
        let mut brep = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(0.0, 0.0, 0.0),
            1.0,
            1.0,
            1.0,
        )
        .expect("box");
        brep.set_editing_enabled(true);
        let at = |p: Point3| {
            crate::topology::brep::p1::vertices(&brep, None)
                .expect("vertices")
                .into_iter()
                .find(|&v| topo_vertex::point(&brep, v).expect("point").distance(p) < 1e-12)
                .expect("a vertex there")
        };
        let (from, to) = (
            at(Point3::new(0.0, 0.0, 1.0)),
            at(Point3::new(1.0, 0.0, 1.0)),
        );
        let ends_of = |b: &crate::topology::Brep, e| {
            [
                topo_edge::start_vertex(b, e).expect("vertex"),
                topo_edge::end_vertex(b, e).expect("vertex"),
            ]
        };
        let edge = crate::topology::brep::p1::edges(&brep, None)
            .expect("edges")
            .into_iter()
            .find(|&e| {
                let ends = ends_of(&brep, e);
                ends.contains(&Some(from)) && ends.contains(&Some(to))
            })
            .expect("the top edge along x");
        let faces_of = |v| topo_vertex::faces(&brep, v).expect("faces");
        let far = at(Point3::new(0.0, 1.0, 1.0));
        let face = faces_of(from)
            .into_iter()
            .find(|f| faces_of(to).contains(f) && faces_of(far).contains(f))
            .expect("the top face");
        // the classification's curve runs the way the edge does, over [0, 1]
        let span = topo_edge::interval(&brep, edge).expect("interval");
        let on_edge = |s: f64| span.evaluate(s);
        let [origin, end] = [0.0, 1.0].map(|s| {
            topo_edge::curve(&brep, edge)
                .expect("curve")
                .expect("a curve")
                .evaluate_point(&k, on_edge(s))
                .expect("point")
        });
        let (first, last) = if origin.distance(Point3::new(0.0, 0.0, 1.0)) < 1e-12 {
            (from, to)
        } else {
            (to, from)
        };
        let mut geo = EditedBox {
            curve: Curve::from(Line::from_points(origin, end, 3)),
            brep,
            records: crate::topology::topology::NotifyRecords::default(),
            attributes: crate::geom::attribute::AttributeStore::default(),
        };
        let mut cc = CurveClassification::<T>::new(&k);
        cc.set_curve(Some(T::Curve), false);
        cc.set_face(Some(T::Entity(EntityRef::Face(face))));
        cc.set_size(&k, n).expect("size");
        let whole = T::Entity(EntityRef::Edge(edge));
        let bound = |j: usize| j as f64 / n as f64;
        for i in 0..n {
            let ivl = cc.at_mut(i).expect("interval");
            ivl.interval = Extent1d::from_min_max(bound(i), bound(i + 1));
            ivl.mid.set_class_object(PointClassType::Edge, Some(whole));
            if i == 0 {
                let v = T::Entity(EntityRef::Vertex(first));
                ivl.start.set_class_object(PointClassType::Vertex, Some(v));
            } else {
                ivl.start
                    .set_class_object(PointClassType::Edge, Some(whole));
                ivl.start.set_t_param(on_edge(bound(i)), false);
            }
            if i + 1 == n {
                let v = T::Entity(EntityRef::Vertex(last));
                ivl.end.set_class_object(PointClassType::Vertex, Some(v));
            } else {
                ivl.end.set_class_object(PointClassType::Edge, Some(whole));
                ivl.end.set_t_param(on_edge(bound(i + 1)), false);
            }
        }

        let counted = crate::kernel::CancelToken::after_polls(u64::MAX);
        k.cancel = Some(counted.clone());
        let mut pieces = Vec::new();
        for index in 1..n {
            cc.merge_point_class_mut(&mut k, &mut geo, index, Some(&mut pieces), None)
                .expect("merge");
        }
        k.cancel = None;

        // every interval runs along the piece between its own two ends
        assert_eq!(pieces.len(), n, "the edge in {n} pieces");
        for i in 0..n {
            let ivl = cc.at(i).expect("interval");
            assert_eq!(ivl.mid.point_class(), PointClassType::Edge, "interval {i}");
            let Some(T::Entity(EntityRef::Edge(piece))) = ivl.mid.object() else {
                panic!("interval {i} is on {:?}", ivl.mid.object());
            };
            let mut xs: Vec<f64> = ends_of(&geo.brep, piece)
                .into_iter()
                .map(|v| topo_vertex::point(&geo.brep, v.expect("an end")).expect("point"))
                .map(|p| p.distance(origin))
                .collect();
            xs.sort_by(f64::total_cmp);
            assert!(
                (xs[0] - bound(i)).abs() < 1e-9 && (xs[1] - bound(i + 1)).abs() < 1e-9,
                "interval {i} of {n} is on the piece from {} to {}",
                xs[0],
                xs[1]
            );
        }
        counted.polls().expect("a counting token")
    }

    /// Merging the ends of a curve that runs along an edge in many intervals splits the edge
    /// once per end. An interval's own ends say which piece it runs along, so a split does
    /// not send every interval's midpoint through a closest-point solve against both
    /// pieces (#29150: 191 intervals along a wall's top edge). The work grows with the
    /// intervals, not with their square: four times the intervals poll about four times as
    /// often, where it was eleven times (56 polls for 8 intervals, 620 for 32).
    #[test]
    fn splitting_an_edge_under_many_intervals_drops_none_of_them_again() {
        let (few, many) = (
            polls_of_splitting_an_edge_under(8),
            polls_of_splitting_an_edge_under(32),
        );
        assert!(
            many <= 6 * few.max(1),
            "{few} polls for 8 intervals, {many} for 32"
        );
    }

    /// #32351: a curve runs once round a cylinder's rim, a closed edge, in two intervals that
    /// meet a third of the way round. Their other ends are at the rim's own vertex, which is
    /// on the rim at both ends of its parameter range, and each is classified with the
    /// parameter of the other interval's side. The split at the meeting point leaves two
    /// pieces with the same two vertices; each interval is on the piece its middle is on,
    /// not on the piece its end's parameter names.
    #[test]
    fn splitting_a_closed_edge_puts_each_interval_on_the_piece_it_runs_along() {
        let mut k = Kernel::default();
        let mut brep = crate::primitive::api_primitives::create_cylinder(
            &mut k,
            Point3::new(0.0, 0.0, 0.0),
            12.2,
            32.0,
        )
        .expect("cylinder");
        brep.set_editing_enabled(true);
        let rim = crate::topology::brep::p1::edges(&brep, None)
            .expect("edges")
            .into_iter()
            .find(|&e| {
                let start = topo_edge::start_vertex(&brep, e).expect("vertex");
                start.is_some() && start == topo_edge::end_vertex(&brep, e).expect("vertex")
            })
            .expect("a rim");
        let span = topo_edge::interval(&brep, rim).expect("interval");
        let curve = topo_edge::curve(&brep, rim)
            .expect("curve")
            .expect("a curve")
            .copy(&k)
            .expect("copy");
        let meet = span.evaluate(1.0 / 3.0);
        let mut geo = EditedBox {
            brep,
            curve,
            records: crate::topology::topology::NotifyRecords::default(),
            attributes: crate::geom::attribute::AttributeStore::default(),
        };
        let whole = T::Entity(EntityRef::Edge(rim));
        let mut cc = CurveClassification::<T>::new(&k);
        cc.set_curve(Some(T::Curve), false);
        cc.set_size(&k, 2).expect("size");
        let pieces = [(span.min(), meet), (meet, span.max())];
        for (i, (from, to)) in pieces.into_iter().enumerate() {
            let ivl = cc.at_mut(i).expect("interval");
            ivl.interval = Extent1d::from_min_max(from, to);
            let (start, end) = if i == 0 {
                (span.max(), meet)
            } else {
                (meet, span.min())
            };
            for pc in [&mut ivl.start, &mut ivl.mid, &mut ivl.end] {
                pc.set_class_object(PointClassType::Edge, Some(whole));
            }
            ivl.start.set_t_param(start, false);
            ivl.end.set_t_param(end, false);
        }

        cc.merge_point_class_mut(&mut k, &mut geo, 1, None, None)
            .expect("merge");

        for (i, (from, to)) in pieces.into_iter().enumerate() {
            let Some(T::Entity(EntityRef::Edge(piece))) = cc.at(i).expect("interval").mid.object()
            else {
                panic!("interval {i} is on no edge");
            };
            let on = topo_edge::interval(&geo.brep, piece).expect("interval");
            assert!(
                (on.min() - from).abs() < 1e-9 && (on.max() - to).abs() < 1e-9,
                "interval {i}, {from} to {to}, is on the piece from {} to {}",
                on.min(),
                on.max()
            );
        }
    }

    /// The curve `(x1 - len (1 - t), curv (len (1 - t))^2 / 2, 1)` over `[0, 1]`: a parabola
    /// tangent to the box's top edge along x at its end `(x1, 0, 1)`.
    fn parabola_onto_top_edge(x1: f64, len: f64, curv: f64) -> Curve {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::{CPoint, NOW};
        let pw = vec![
            CPoint::new(x1 - len, 0.5 * curv * len * len, 1.0, NOW),
            CPoint::new(x1 - 0.5 * len, 0.0, 1.0, NOW),
            CPoint::new(x1, 0.0, 1.0, NOW),
        ];
        let knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(pw, 2, knots).expect("curve"),
            3,
            false,
        ))
    }

    /// A point solution of the classification's curve at `t` against `edge`, as the
    /// intersector gives it: the curve's parameter, the edge's parameter of its drop, and
    /// the distance between the two.
    fn touch_at(
        k: &Kernel,
        geo: &BoxGeo,
        edge: H,
        t: f64,
    ) -> crate::geom::solution_array::Solution<H> {
        let curve = geo
            .curve(H(geo.entities.len(), ClassObjectKind::Curve))
            .expect("curve");
        let crv = edge_curve(geo, edge).expect("edge").expect("curve");
        let p = curve.evaluate_point(k, t).expect("point");
        let (d, s) = drop_onto_edge(k, geo, (edge, crv), p, 1e-5)
            .expect("drop")
            .expect("dropped");
        let mut sol = crate::geom::solution_array::Solution::new();
        sol.solution_type = crate::geom::solution_array::SolutionType::SingleValue;
        *sol.start.param_mut(0).expect("param") = t;
        *sol.start.param_mut(1).expect("param") = s;
        sol.start.solution_value = d;
        sol
    }

    /// #26813: a curve arrives at an edge tangent to it and ends on it; the intersector's
    /// point is 2.6e-4 before the end, 8.5e-9 off the edge. The touch reaches the curve's
    /// end (the curve is within the band, 1e-5, for 8.9e-3 either side of it), so the
    /// solution is the end's: one point on the edge, not two with a piece between them.
    #[test]
    fn a_tangent_touch_that_reaches_the_curve_s_end_is_placed_at_that_end() {
        let (len, curv) = (0.2, 0.25);
        let (k, geo, mut cc, edge) = along_top_edge_by(parabola_onto_top_edge(0.5, len, curv));
        cc.set_interval(&Extent1d::from_min_max(0.0, 1.0))
            .expect("interval");
        let t = 1.0 - 2.6e-4 / len;
        let mut sol = touch_at(&k, &geo, edge, t);
        assert!((sol.start.solution_value - 8.45e-9).abs() < 1e-12);
        snap_tangent_touch_to_end(&k, &geo, &cc, &mut sol, edge, 1e-5).expect("snap");
        assert_eq!(sol.start.param(0).expect("param"), 1.0);
        let on_edge = edge_curve(&geo, edge)
            .expect("edge")
            .expect("curve")
            .evaluate_point(&k, sol.start.param(1).expect("param"))
            .expect("point");
        assert!(
            on_edge.distance(Point3::new(0.5, 0.0, 1.0)) < 1e-12,
            "{on_edge:?}"
        );
        assert!(sol.start.solution_value < 1e-12);
    }

    /// The same curve touched within the tolerance of its end is that end already, and one
    /// touched 0.05 before it (3.1e-4 off the edge there, outside the band) does not reach
    /// it: neither moves.
    #[test]
    fn a_tangent_touch_at_the_end_or_out_of_its_reach_stays_where_it_is() {
        let (len, curv) = (0.2, 0.25);
        let (k, geo, mut cc, edge) = along_top_edge_by(parabola_onto_top_edge(0.5, len, curv));
        cc.set_interval(&Extent1d::from_min_max(0.0, 1.0))
            .expect("interval");
        for before_end in [5e-6, 0.05] {
            let t = 1.0 - before_end / len;
            let mut sol = touch_at(&k, &geo, edge, t);
            let was = sol;
            snap_tangent_touch_to_end(&k, &geo, &cc, &mut sol, edge, 1e-5).expect("snap");
            assert_eq!(sol.start.param(0).expect("param"), t, "{before_end}");
            assert_eq!(
                sol.start.param(1).expect("param"),
                was.start.param(1).expect("param")
            );
            assert_eq!(sol.start.solution_value, was.start.solution_value);
        }
    }

    /// A line that crosses the edge at 1e-6 rad, 2.6e-4 before its end (2.6e-10 past the
    /// edge there): the piece to the end and the one before the crossing are within the
    /// band, and the line is out of it a twentieth of its length away, but the crossing is
    /// on the edge and the end is not. It stays.
    #[test]
    fn a_crossing_at_a_small_angle_near_the_curve_s_end_stays_where_it_is() {
        let (cross, slope) = (0.5, 1e-6);
        let at = |x: f64| Point3::new(x, slope * (cross - x), 1.0);
        let curve = Curve::from(Line::from_points(
            at(cross - 199.99974),
            at(cross + 2.6e-4),
            3,
        ));
        let (k, geo, mut cc, edge) = along_top_edge_by(curve);
        cc.set_interval(&Extent1d::from_min_max(0.0, 1.0))
            .expect("interval");
        let t = 199.99974 / 200.0;
        let mut sol = touch_at(&k, &geo, edge, t);
        assert!(sol.start.solution_value < 1e-12);
        snap_tangent_touch_to_end(&k, &geo, &cc, &mut sol, edge, 1e-5).expect("snap");
        assert_eq!(sol.start.param(0).expect("param"), t);
    }

    /// The same touch on a curve that ends at the edge's vertex (1, 0, 1): that end is the
    /// vertex's, and the solution stays.
    #[test]
    fn a_tangent_touch_before_an_end_at_the_edge_s_vertex_stays_where_it_is() {
        let len = 0.2;
        let (k, geo, mut cc, edge) = along_top_edge_by(parabola_onto_top_edge(1.0, len, 0.25));
        cc.set_interval(&Extent1d::from_min_max(0.0, 1.0))
            .expect("interval");
        let t = 1.0 - 2.6e-4 / len;
        let mut sol = touch_at(&k, &geo, edge, t);
        snap_tangent_touch_to_end(&k, &geo, &cc, &mut sol, edge, 1e-5).expect("snap");
        assert_eq!(sol.start.param(0).expect("param"), t);
    }

    /// The same touch on a curve that ends 5e-4 before the edge's vertex (1, 0, 1): the end
    /// takes the solution while the vertex is exact, and not once the vertex's tolerance
    /// (1e-3) reaches the end, which is then the vertex's.
    #[test]
    fn a_tangent_touch_before_an_end_inside_a_tolerant_vertex_stays_where_it_is() {
        let len = 0.2;
        for (vertex_tol, moved) in [(0.0, true), (1e-3, false)] {
            let (k, mut geo, mut cc, edge) =
                along_top_edge_by(parabola_onto_top_edge(1.0 - 5e-4, len, 0.25));
            let corner = geo.vertex_at(Point3::new(1.0, 0.0, 1.0));
            topo_vertex::set_tolerance(&mut geo.brep, corner, vertex_tol, true, true)
                .expect("tolerance");
            cc.set_interval(&Extent1d::from_min_max(0.0, 1.0))
                .expect("interval");
            let t = 1.0 - 2.6e-4 / len;
            let mut sol = touch_at(&k, &geo, edge, t);
            snap_tangent_touch_to_end(&k, &geo, &cc, &mut sol, edge, 1e-5).expect("snap");
            let at = sol.start.param(0).expect("param");
            assert_eq!(
                at,
                if moved { 1.0 } else { t },
                "vertex tolerance {vertex_tol}"
            );
        }
    }

    /// The same touch on a curve of nearly the edge's curvature (0.01: still 5e-10 off the
    /// edge a twentieth of the curve before the touch) is a stretch of near coincidence, not
    /// a touch: it stays.
    #[test]
    fn a_touch_in_a_long_stretch_of_near_coincidence_stays_where_it_is() {
        let len = 0.2;
        let (k, geo, mut cc, edge) = along_top_edge_by(parabola_onto_top_edge(0.5, len, 0.01));
        cc.set_interval(&Extent1d::from_min_max(0.0, 1.0))
            .expect("interval");
        let t = 1.0 - 2.6e-4 / len;
        let mut sol = touch_at(&k, &geo, edge, t);
        snap_tangent_touch_to_end(&k, &geo, &cc, &mut sol, edge, 1e-5).expect("snap");
        assert_eq!(sol.start.param(0).expect("param"), t);
    }

    /// A curve that comes onto the edge tangentially at x = 0.4 and then runs along it to
    /// its end at x = 0.5: a point of the run 0.09 before the end has the curve within the
    /// band all the way to the end, but 0.09 before that point the curve is 8e-4 off the
    /// edge. That is a run along the edge, which starts where the curve comes into the
    /// band, not a touch: the point stays.
    #[test]
    fn a_point_of_a_run_along_an_edge_is_not_a_touch_that_reaches_its_end() {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::{CPoint, NOW};
        // two quadratic spans, x linear in t: y = 0.125 (0.4 - x)^2 up to x = 0.4, then 0
        let pw = vec![
            CPoint::new(0.3, 1.25e-3, 1.0, NOW),
            CPoint::new(0.35, 0.0, 1.0, NOW),
            CPoint::new(0.45, 0.0, 1.0, NOW),
            CPoint::new(0.5, 0.0, 1.0, NOW),
        ];
        let knots = vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0];
        let curve = Curve::from(BSplineCurve::from_nurb(
            NurbCurve::new(pw, 2, knots).expect("curve"),
            3,
            false,
        ));
        let (k, geo, mut cc, edge) = along_top_edge_by(curve);
        cc.set_interval(&Extent1d::from_min_max(0.0, 1.0))
            .expect("interval");
        let off_edge = |t: f64| {
            geo.curve(H(geo.entities.len(), ClassObjectKind::Curve))
                .expect("curve")
                .evaluate_point(&k, t)
                .expect("point")
                .y
        };
        assert!((off_edge(0.1) - 8e-4).abs() < 1e-12);
        assert!(off_edge(0.55).abs() < 1e-15);
        let mut sol = touch_at(&k, &geo, edge, 0.55);
        snap_tangent_touch_to_end(&k, &geo, &cc, &mut sol, edge, 1e-5).expect("snap");
        assert_eq!(sol.start.param(0).expect("param"), 0.55);
    }

    #[test]
    fn an_unclassified_end_along_an_edge_is_on_that_edge() {
        // 1e-11 off the edge, halfway along it: the interval runs along the edge
        let (k, geo, mut cc, edge) = along_top_edge(Point3::new(0.5, 1e-11, 1.0));
        cc.classify_edge_interval(&k, &geo, 0).expect("classify");
        let ivl = cc.at(0).expect("interval");
        assert_eq!(ivl.mid.point_class(), PointClassType::Edge);
        assert_eq!(ivl.mid.object(), Some(edge));
        assert_eq!(ivl.start.point_class(), PointClassType::Edge);
        assert_eq!(ivl.start.object(), Some(edge));
        assert_eq!(ivl.end.point_class(), PointClassType::Vertex);
        // the start keeps its parameter on the edge: the edge's point there is the start's
        // projection onto it
        assert!(ivl.start.are_parameters_set());
        let on_edge = edge_curve(&geo, edge)
            .expect("edge")
            .expect("curve")
            .evaluate_point(&k, ivl.start.t_param())
            .expect("point");
        let off = on_edge.distance(Point3::new(0.5, 0.0, 1.0));
        assert!(off < 1e-12, "{on_edge:?}");
    }

    #[test]
    fn an_unclassified_end_of_a_curve_that_bows_out_of_the_band_is_left_alone() {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::{CPoint, NOW};
        // y(t) = 1e-6 (1 - t) + 1.25e-3 t (1 - t) (1 - 2 t) from x = 0.5 to the vertex at
        // x = 1: the start is 1e-6 off the edge and the middle 5e-7, both inside the band
        // (1e-5), but at t = 0.25 the curve is 1.179375e-4 off it
        let (k3, y3) = (1.25e-3 / 3.0, 1e-6 / 3.0);
        let pw = vec![
            CPoint::new(0.5, 3.0 * y3, 1.0, NOW),
            CPoint::new(2.0 / 3.0, 2.0 * y3 + k3, 1.0, NOW),
            CPoint::new(5.0 / 6.0, y3 - k3, 1.0, NOW),
            CPoint::new(1.0, 0.0, 1.0, NOW),
        ];
        let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let bezier =
            BSplineCurve::from_nurb(NurbCurve::new(pw, 3, knots).expect("curve"), 3, false);
        let (k, geo, mut cc, edge) = along_top_edge_by(Curve::from(bezier));
        let curve = geo
            .curve(H(geo.entities.len(), ClassObjectKind::Curve))
            .expect("curve");
        let off_edge = |t: f64| curve.evaluate_point(&k, t).expect("point").y.abs();
        assert!((off_edge(0.5) - 5e-7).abs() < 1e-12);
        assert!((off_edge(0.25) - 1.179375e-4).abs() < 1e-12);
        cc.classify_edge_interval(&k, &geo, 0).expect("classify");
        let ivl = cc.at(0).expect("interval");
        assert_eq!(ivl.mid.point_class(), PointClassType::Unknown);
        assert_eq!(ivl.start.point_class(), PointClassType::Unknown);
        assert_ne!(ivl.mid.object(), Some(edge));
    }

    #[test]
    fn a_short_piece_that_crosses_the_edge_into_its_end_is_left_alone() {
        // the line arrives at the corner at 2.9 degrees to the edge (the angle tolerance is
        // 0.5) and starts 5e-6 off it, 1e-4 from the corner: inside the band (1e-5) all
        // along and clear of the vertex, but it crosses the edge, it does not run along it
        // (a cut passing a hair off a sheet metal flange's corner, where classifying such an
        // end onto the edge left an edge whose curve ends 1e-5 from its vertex)
        let (k, geo, mut cc, _) = along_top_edge(Point3::new(1.0 - 1e-4, 5e-6, 1.0));
        cc.classify_edge_interval(&k, &geo, 0).expect("classify");
        let ivl = cc.at(0).expect("interval");
        assert_eq!(ivl.mid.point_class(), PointClassType::Unknown);
        assert_eq!(ivl.start.point_class(), PointClassType::Unknown);
    }

    #[test]
    fn an_edge_without_a_curve_is_skipped_not_an_error() {
        // the start 1e-11 off the edge runs along it (as in
        // `an_unclassified_end_along_an_edge_is_on_that_edge`), but the caller's edge has no
        // curve: it proves nothing, the other edge at the corner does not take the interval,
        // and nothing fails for want of the curve
        let (k, mut geo, mut cc, edge) = along_top_edge(Point3::new(0.5, 1e-11, 1.0));
        let Some(&EntityRef::Edge(e)) = geo.entities.get(edge.0) else {
            panic!("not an edge handle");
        };
        geo.brep.edge_mut(e).expect("edge").curve = None;
        let raise = cc.classify_edge_interval(&k, &geo, 0).expect("classify");
        assert!(raise.is_none());
        let ivl = cc.at(0).expect("interval");
        assert_eq!(ivl.mid.point_class(), PointClassType::Unknown);
        assert_eq!(ivl.start.point_class(), PointClassType::Unknown);
        assert_eq!(ivl.end.point_class(), PointClassType::Vertex);
    }

    #[test]
    fn an_unclassified_end_off_the_edge_or_at_its_vertex_is_left_alone() {
        // 1e-4 off the edge (the band is 1e-5), and 1e-5 from the edge's far vertex
        for from in [Point3::new(0.5, 1e-4, 1.0), Point3::new(1e-5, 0.0, 1.0)] {
            let (k, geo, mut cc, _) = along_top_edge(from);
            cc.classify_edge_interval(&k, &geo, 0).expect("classify");
            let ivl = cc.at(0).expect("interval");
            assert_eq!(ivl.mid.point_class(), PointClassType::Unknown, "{from:?}");
            assert_eq!(ivl.start.point_class(), PointClassType::Unknown, "{from:?}");
        }
    }

    /// The cubic Bézier from (0.5, y0, 1) to the corner (1, 0, 1) whose control points lie at
    /// x = 0.5, 2/3, 5/6, 1 with heights `ys`, on [`along_top_edge_by`]'s face, its start
    /// classified onto the edge along x.
    fn bezier_with_start_on_the_edge(ys: [f64; 4]) -> (Kernel, BoxGeo, CurveClassification<H>, H) {
        bezier_from_the_edge([0.5, 2.0 / 3.0, 5.0 / 6.0, 1.0], ys)
    }

    /// [`bezier_with_start_on_the_edge`] with control points at `xs` (the last at 1).
    fn bezier_from_the_edge(
        xs: [f64; 4],
        ys: [f64; 4],
    ) -> (Kernel, BoxGeo, CurveClassification<H>, H) {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::{CPoint, NOW};
        let pw = xs
            .into_iter()
            .zip(ys)
            .map(|(x, y)| CPoint::new(x, y, 1.0, NOW))
            .collect();
        let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let bezier =
            BSplineCurve::from_nurb(NurbCurve::new(pw, 3, knots).expect("curve"), 3, false);
        let (k, geo, mut cc, edge) = along_top_edge_by(Curve::from(bezier));
        cc.at_mut(0)
            .expect("interval")
            .start
            .set_class_object(PointClassType::Edge, Some(edge));
        (k, geo, cc, edge)
    }

    #[test]
    fn a_curved_piece_along_the_edge_with_both_ends_on_it_is_on_that_edge() {
        // within 1e-11 of the edge all along (its control points are): the whole piece lies
        // in the band (1e-5), so the interval runs along the edge
        let (k, geo, mut cc, edge) = bezier_with_start_on_the_edge([0.0, 1e-11, 1e-11, 0.0]);
        let curve = geo
            .curve(H(geo.entities.len(), ClassObjectKind::Curve))
            .expect("curve");
        assert!(
            !matches!(curve.kind(), CurveKind::Line(_)),
            "a curved piece"
        );
        cc.classify_edge_interval(&k, &geo, 0).expect("classify");
        let ivl = cc.at(0).expect("interval");
        assert_eq!(ivl.mid.point_class(), PointClassType::Edge);
        assert_eq!(ivl.mid.object(), Some(edge));
        assert_eq!(ivl.start.point_class(), PointClassType::Edge);
        assert_eq!(ivl.start.object(), Some(edge));
        assert_eq!(ivl.end.point_class(), PointClassType::Vertex);
        // by the curved piece's certificate
        assert_eq!(k.work_counters.curved_edge_runs(), 1);
    }

    #[test]
    fn a_curved_piece_with_both_ends_on_the_edge_that_bows_out_of_the_band_is_left_alone() {
        // the curve of `an_unclassified_end_of_a_curve_that_bows_out_of_the_band_is_left_alone`
        // with its start classified onto the edge: both ends and the middle (5e-7 off) lie in
        // the band (1e-5), but at t = 0.25 the curve is 1.179375e-4 off the edge, so it does
        // not run along it. The fork's midpoint test took it as on the edge.
        let (k3, y3) = (1.25e-3 / 3.0, 1e-6 / 3.0);
        let (k, geo, mut cc, edge) =
            bezier_with_start_on_the_edge([3.0 * y3, 2.0 * y3 + k3, y3 - k3, 0.0]);
        let curve = geo
            .curve(H(geo.entities.len(), ClassObjectKind::Curve))
            .expect("curve");
        let off_edge = |t: f64| curve.evaluate_point(&k, t).expect("point").y.abs();
        assert!((off_edge(0.5) - 5e-7).abs() < 1e-12);
        assert!((off_edge(0.25) - 1.179375e-4).abs() < 1e-12);
        cc.classify_edge_interval(&k, &geo, 0).expect("classify");
        let ivl = cc.at(0).expect("interval");
        assert_eq!(ivl.mid.point_class(), PointClassType::Unknown);
        assert_ne!(ivl.mid.object(), Some(edge));
        assert_eq!(k.work_counters.curved_edge_runs(), 0);
    }

    /// A polyline (degree 1) along the top edge ending at `x_end`, by a knot at 0.25 up 4e-6
    /// at 45 degrees, down again and along the edge, over [0.25, 1] with its start on the
    /// edge: the whole piece lies in the band (1e-5) and meets its end along the edge, but
    /// at its start the piece's own direction (the span after the knot) crosses the edge,
    /// and only the span before it, outside the piece, runs along it.
    fn piece_leaving_a_knot_across_the_edge(
        x_end: f64,
    ) -> (Kernel, BoxGeo, CurveClassification<H>, H) {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::{CPoint, NOW};
        let pw = [
            (x_end - 2e-5, 0.0),
            (x_end - 1.5e-5, 0.0),
            (x_end - 1.1e-5, 4e-6),
            (x_end - 7e-6, 0.0),
            (x_end, 0.0),
        ]
        .into_iter()
        .map(|(x, y)| CPoint::new(x, y, 1.0, NOW))
        .collect();
        let knots = vec![0.0, 0.0, 0.25, 0.5, 0.75, 1.0, 1.0];
        let polyline =
            BSplineCurve::from_nurb(NurbCurve::new(pw, 1, knots).expect("curve"), 3, false);
        let (k, geo, mut cc, edge) = along_top_edge_by(Curve::from(polyline));
        let ivl = cc.at_mut(0).expect("interval");
        ivl.interval = Extent1d::from_min_max(0.25, 1.0);
        ivl.start.set_class_object(PointClassType::Edge, Some(edge));
        let curve = geo
            .curve(H(geo.entities.len(), ClassObjectKind::Curve))
            .expect("curve");
        // `from_left` picks the knot span `[U[i], U[i+1])` holding `t` (`Side::Left`), so
        // at a knot `true` reads the span starting there and `false` the span ending there
        let dir = |t: f64, from_left: bool| {
            let d = curve
                .evaluate(&k, t, 1, from_left, true)
                .expect("derivative")[1];
            d.y / d.x
        };
        assert!(
            (dir(0.25, true) - 1.0).abs() < 1e-6,
            "leaves the knot at 45 degrees"
        );
        assert!(
            dir(0.25, false).abs() < 1e-12,
            "the span before runs along the edge"
        );
        assert!(
            dir(1.0, false).abs() < 1e-12,
            "meets its end along the edge"
        );
        (k, geo, cc, edge)
    }

    #[test]
    fn a_piece_leaving_a_knot_across_the_edge_onto_its_vertex_is_on_the_edge() {
        // ending on the edge's corner vertex: both ends are classified, 1.5e-5 apart (more
        // than the band, 1e-5), and the whole piece is proved within 4e-6 of the edge, so the
        // curved piece's certificate accepts it, whatever its direction at the knot
        let (k, geo, mut cc, edge) = piece_leaving_a_knot_across_the_edge(1.0);
        cc.classify_edge_interval(&k, &geo, 0).expect("classify");
        let ivl = cc.at(0).expect("interval");
        assert_eq!(ivl.mid.point_class(), PointClassType::Edge);
        assert_eq!(ivl.mid.object(), Some(edge));
        assert_eq!(k.work_counters.curved_edge_runs(), 1);
    }

    #[test]
    fn an_unclassified_end_of_a_piece_leaving_a_knot_across_the_edge_is_left_alone() {
        // ending unclassified halfway along the edge: the unclassified end's check refuses
        let (k, geo, mut cc, edge) = piece_leaving_a_knot_across_the_edge(0.5);
        cc.at_mut(0)
            .expect("interval")
            .end
            .set_class_object(PointClassType::Unknown, None);
        cc.classify_edge_interval(&k, &geo, 0).expect("classify");
        let ivl = cc.at(0).expect("interval");
        assert_eq!(ivl.mid.point_class(), PointClassType::Unknown);
        assert_eq!(ivl.end.point_class(), PointClassType::Unknown);
        assert_ne!(ivl.mid.object(), Some(edge));
        assert_eq!(k.work_counters.curved_edge_runs(), 0);
    }

    /// The cubic Bézier from the edge to its corner over `x_len`, leaving and meeting the edge
    /// at 45 degrees and at most `x_len / 4` off it (its control points at heights 0,
    /// `x_len / 3`, `x_len / 3`, 0).
    fn lens_to_the_corner(x_len: f64) -> (Kernel, BoxGeo, CurveClassification<H>, H) {
        let (s1, s2) = (x_len / 3.0, 2.0 * x_len / 3.0);
        let (k, geo, cc, edge) =
            bezier_from_the_edge([1.0 - x_len, 1.0 - s2, 1.0 - s1, 1.0], [0.0, s1, s1, 0.0]);
        let curve = geo
            .curve(H(geo.entities.len(), ClassObjectKind::Curve))
            .expect("curve");
        let off_edge = |t: f64| curve.evaluate_point(&k, t).expect("point").y.abs();
        assert!((off_edge(0.5) - 0.25 * x_len).abs() < 1e-15);
        let slope = |t: f64| {
            let d = curve.evaluate(&k, t, 1, false, true).expect("derivative")[1];
            (d.y / d.x).abs()
        };
        assert!((slope(0.0) - 1.0).abs() < 1e-9 && (slope(1.0) - 1.0).abs() < 1e-9);
        (k, geo, cc, edge)
    }

    #[test]
    fn a_curved_piece_whose_ends_are_within_the_band_of_each_other_is_left_alone() {
        // 8e-6 long, from the edge to its corner, at most 2e-6 off it: its ends lie within
        // the band (1e-5) of each other, so they are one point at the tolerance and the piece
        // has no length along the edge to run (a sphere clipping a box corner by about the
        // tolerance, whose arc on a side face cuts across the corner: goldens `tess0033`)
        let (k, geo, mut cc, edge) = lens_to_the_corner(8e-6);
        cc.classify_edge_interval(&k, &geo, 0).expect("classify");
        let ivl = cc.at(0).expect("interval");
        assert_eq!(ivl.mid.point_class(), PointClassType::Unknown);
        assert_ne!(ivl.mid.object(), Some(edge));
        assert_eq!(k.work_counters.curved_edge_runs(), 0);
    }

    #[test]
    fn a_curved_piece_longer_than_the_band_and_within_it_is_on_the_edge() {
        // 1.5e-5 long, at most 3.75e-6 off the edge: its ends are farther apart than the
        // band (1e-5) and the whole piece is proved within it, so it runs along the edge
        // however steeply it leaves it (tangency is not asked of a classified end)
        let (k, geo, mut cc, edge) = lens_to_the_corner(1.5e-5);
        cc.classify_edge_interval(&k, &geo, 0).expect("classify");
        let ivl = cc.at(0).expect("interval");
        assert_eq!(ivl.mid.point_class(), PointClassType::Edge);
        assert_eq!(ivl.mid.object(), Some(edge));
        assert_eq!(k.work_counters.curved_edge_runs(), 1);
    }

    /// The cubic `y = h t^3` over the last 1e-2 of the edge, leaving it tangentially at its
    /// start and ending `h` off the edge's corner vertex, with that vertex's tolerance
    /// `corner_tol` (a round's arc running off a straight edge into its end vertex's ball).
    fn tangent_tail_to_the_corner(
        h: f64,
        corner_tol: f64,
    ) -> (Kernel, BoxGeo, CurveClassification<H>, H) {
        let len = 1e-2;
        let (k, mut geo, cc, edge) = bezier_from_the_edge(
            [1.0 - len, 1.0 - 2.0 * len / 3.0, 1.0 - len / 3.0, 1.0],
            [0.0, 0.0, 0.0, h],
        );
        let corner = geo.vertex_at(Point3::new(1.0, 0.0, 1.0));
        topo_vertex::set_tolerance(&mut geo.brep, corner, corner_tol, true, true)
            .expect("tolerance");
        (k, geo, cc, edge)
    }

    #[test]
    fn a_curved_piece_leaving_the_edge_tangentially_into_its_vertex_ball_raises_the_edge() {
        // 1.5e-5 off the edge at its end, past the band (1e-5) over the last 1.3e-3 of the
        // piece, inside the corner's ball (2e-5): the edge needs the piece's certified
        // distance, past the band and within that ball, and the interval waits for the raise
        let (k, geo, mut cc, edge) = tangent_tail_to_the_corner(1.5e-5, 2e-5);
        let raise = cc
            .classify_edge_interval(&k, &geo, 0)
            .expect("classify")
            .expect("a raise");
        let gap = raise.tolerance;
        assert_eq!((raise.index, raise.edge), (0, edge));
        assert!((1.5e-5..=2e-5).contains(&gap), "{gap}");
        assert_eq!(
            cc.at(0).expect("interval").mid.point_class(),
            PointClassType::Unknown
        );
        cc.set_edge_interval(&raise).expect("set");
        assert_eq!(cc.at(0).expect("interval").mid.object(), Some(edge));
    }

    #[test]
    fn a_curved_piece_leaving_the_edge_past_its_vertex_ball_is_left_alone() {
        // the same piece with the corner's ball no wider than the band: nothing at the edge's
        // end tolerates the 1.5e-5, so the edge is not raised and the interval is left alone
        let (k, geo, mut cc, _) = tangent_tail_to_the_corner(1.5e-5, 1e-5);
        let raise = cc.classify_edge_interval(&k, &geo, 0).expect("classify");
        assert_eq!(raise, None);
        assert_eq!(
            cc.at(0).expect("interval").mid.point_class(),
            PointClassType::Unknown
        );
    }

    #[test]
    fn a_curved_piece_bowing_off_the_edge_farther_than_its_vertex_ball_is_left_alone() {
        // ends 1.5e-5 off the corner, inside its ball (2e-5), but the piece bows about 4e-5
        // off the edge before it (y = 3c t^2 (1-t) + h t^3 at t = 3/4): its certified distance
        // is past that ball, so the edge is not raised and the interval is left alone
        let len = 1e-2;
        let (k, mut geo, mut cc, _) = bezier_from_the_edge(
            [1.0 - len, 1.0 - 2.0 * len / 3.0, 1.0 - len / 3.0, 1.0],
            [0.0, 0.0, 8e-5, 1.5e-5],
        );
        let corner = geo.vertex_at(Point3::new(1.0, 0.0, 1.0));
        topo_vertex::set_tolerance(&mut geo.brep, corner, 2e-5, true, true).expect("tolerance");
        let raise = cc.classify_edge_interval(&k, &geo, 0).expect("classify");
        assert_eq!(raise, None);
        assert_eq!(
            cc.at(0).expect("interval").mid.point_class(),
            PointClassType::Unknown
        );
    }

    /// The circles of #18065's half-torus seam test: a boss's top circle (its radius as the
    /// design's record round trip left it) overhanging the face's closed circular edge by the
    /// band `tol`, the edge's seam turned away from the overhang.
    fn boss_and_edge(k: &Kernel, cx: f64) -> (Curve, Curve) {
        use crate::curve::ellipse::{Ellipse, EllipseOptions};
        let circle = |c: Point3, x: Vec3, y: Vec3, r: f64| {
            let e = Ellipse::new_circle(
                k,
                c,
                x,
                y,
                Extent1d::from_raw(0.0, 360.0),
                r,
                &EllipseOptions::default(),
            )
            .expect("circle");
            Curve::from(e)
        };
        let boss = circle(
            Point3::new(cx, 0.0, 0.0),
            Vec3::new(0.8178681931579774, 0.5754056122601738, 0.0),
            Vec3::new(-0.5754056122601738, 0.8178681931579774, 0.0),
            0.07000000000000013,
        );
        let edge = circle(
            Point3::ZERO,
            Vec3::new(-1.0, 0.0, 0.0),
            Vec3::new(0.0, -1.0, 0.0),
            2.4,
        );
        (boss, edge)
    }

    /// The boss's arc about its apex (its point farthest from the edge's centre) and the edge's
    /// parameters at the drops of the arc's ends.
    fn apex_piece(k: &Kernel, boss: &Curve, edge: &Curve, tol: f64) -> (Extent1d, Extent1d) {
        let drop = |c: &Curve, p: Point3| {
            let d = c
                .drop_point(
                    k,
                    &c.natural_interval(),
                    p,
                    None,
                    tol,
                    None,
                    SolverOperation::Minimize,
                )
                .expect("drop");
            assert!(d.success);
            d.parameter
        };
        let apex = drop(boss, Point3::new(3.0, 0.0, 0.0));
        let piece = Extent1d::from_min_max(apex - 0.0016, apex + 0.0016);
        let (s0, s1) = (
            drop(edge, boss.evaluate_point(k, piece.min()).expect("start")),
            drop(edge, boss.evaluate_point(k, piece.max()).expect("end")),
        );
        (piece, Extent1d::from_min_max(s0.min(s1), s0.max(s1)))
    }

    /// #18065: the closed-form gap of the overhanging arc is `cx + ra - re`, above the band by
    /// the stored radius's rounding (`4.2e-16`) and within the coordinates' resolution
    /// `√3 ulp(2.4) = 7.7e-16`; the chord enclosures' certified bound is no lower than it (it is
    /// a bound) and above the band, so only the closed form proves the run.
    #[test]
    fn an_arc_overhanging_a_circular_edge_by_the_band_runs_along_it_in_closed_form() {
        use crate::geom::expansion::{add, sign, sub, to_f64};
        let k = Kernel::default();
        let tol = 2.0e-5;
        let cx = 2.33002;
        let (boss, edge) = boss_and_edge(&k, cx);
        let excess = sub(&add(&add(&[cx], &[0.07000000000000013]), &[-2.4]), &[tol]);
        let resolution = coordinate_resolution(next_up(2.4)).expect("resolution");
        assert_eq!(sign(&excess), 1, "the closed-form gap is above the band");
        assert!(
            to_f64(&excess) < 0.6 * resolution,
            "{:e} within {resolution:e}",
            to_f64(&excess)
        );
        assert!((resolution - 7.69e-16).abs() < 1e-18, "{resolution:e}");
        let (piece, edge_piece) = apex_piece(&k, &boss, &edge, tol);
        let certified = run_along_gap_bound(&k, &boss, &piece, &edge, &edge_piece, tol)
            .expect("bound")
            .expect("certified");
        assert!(
            certified >= tol + to_f64(&excess),
            "the certificate {certified:e} bounds the closed-form gap"
        );
        assert!(certified > tol, "the chords alone refuse: {certified:e}");
        assert!(curve_runs_along(&k, &boss, &piece, &edge, &edge_piece, tol).expect("run"));
    }

    /// #18065: the closed form refuses a real defect near the accepted case: the boss's centre
    /// a few units further out puts its gap past the band by more than the resolution.
    #[test]
    fn an_arc_overhanging_a_circular_edge_past_the_resolution_does_not_run_along_it() {
        let k = Kernel::default();
        let tol = 2.0e-5;
        // `+ 1e-15` puts the gap about `1.4e-15` past the band, just past the resolution
        for cx in [
            2.33002 + 1.0e-15,
            2.33002 + 2.0e-15,
            2.33002 + 1.0e-12,
            2.33002 + 1.0e-7,
        ] {
            let (boss, edge) = boss_and_edge(&k, cx);
            let (piece, edge_piece) = apex_piece(&k, &boss, &edge, tol);
            assert!(
                !curve_runs_along(&k, &boss, &piece, &edge, &edge_piece, tol).expect("run"),
                "centre {cx}"
            );
        }
    }

    /// #18065: what is proved is the stored NURB, not the analytic circle: a boss whose circle
    /// lies well within the band but whose NURB is a larger circle's, bulging `1e-9` past the
    /// band, does not run along the edge.
    #[test]
    fn an_arc_whose_nurb_bulges_past_the_band_does_not_run_along_it() {
        use crate::curve::ellipse::{Ellipse, EllipseOptions};
        let k = Kernel::default();
        let tol = 2.0e-5;
        let (cx, ra) = (2.33002 - 1.0e-9, 0.07000000000000013);
        let (x, y) = (
            Vec3::new(0.8178681931579774, 0.5754056122601738, 0.0),
            Vec3::new(-0.5754056122601738, 0.8178681931579774, 0.0),
        );
        let circle = |r: f64, nurb: Option<&crate::nurbs::b_spline_curve::BSplineCurve>| {
            Curve::from(
                Ellipse::new_circle(
                    &k,
                    Point3::new(cx, 0.0, 0.0),
                    x,
                    y,
                    Extent1d::from_raw(0.0, 360.0),
                    r,
                    &EllipseOptions {
                        nurb,
                        ..EllipseOptions::default()
                    },
                )
                .expect("circle"),
            )
        };
        let larger = circle(ra + 2.0e-9, None);
        let boss = circle(ra, larger.b_spline_base());
        let (_, edge) = boss_and_edge(&k, cx);
        let (piece, edge_piece) = apex_piece(&k, &boss, &edge, tol);
        let apex = boss
            .evaluate_point(&k, 0.5 * (piece.min() + piece.max()))
            .expect("apex");
        assert!(
            apex.length() > 2.4 + tol + 5.0e-10,
            "the NURB bulges: {apex:?}"
        );
        let (_, outward) = radial_deviation(
            &boss,
            (Point3::new(cx, 0.0, 0.0), ra),
            (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)),
            [piece.min(), piece.max()],
        )
        .expect("a circle's NURB is bounded");
        assert!(outward >= 1.9e-9, "the bulge is counted: {outward:e}");
        assert!(!circle_arcs_within(
            &boss,
            &piece,
            &edge,
            [edge_piece.min(), edge_piece.max()],
            tol
        ));
        assert!(!curve_runs_along(&k, &boss, &piece, &edge, &edge_piece, tol).expect("run"));
    }

    /// #18065: a NURB lifted out of its circle's plane is refused: a circle of radius
    /// `sqrt(r² - h²)` at height `h` is at distance `r` from the centre everywhere, so only its
    /// plane tells it apart from the edge it stands `h` away from.
    #[test]
    fn an_arc_whose_nurb_leaves_its_circles_plane_does_not_run_along_it() {
        use crate::curve::ellipse::{Ellipse, EllipseOptions};
        let k = Kernel::default();
        let tol = 2.0e-5;
        let (r, h) = (2.4_f64, 0.01_f64);
        let (x, y) = (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0));
        let circle =
            |c: Point3, r: f64, nurb: Option<&crate::nurbs::b_spline_curve::BSplineCurve>| {
                Curve::from(
                    Ellipse::new_circle(
                        &k,
                        c,
                        x,
                        y,
                        Extent1d::from_raw(0.0, 360.0),
                        r,
                        &EllipseOptions {
                            nurb,
                            ..EllipseOptions::default()
                        },
                    )
                    .expect("circle"),
                )
            };
        let lifted = circle(Point3::new(0.0, 0.0, h), (r * r - h * h).sqrt(), None);
        let boss = circle(Point3::ZERO, r, lifted.b_spline_base());
        let edge = circle(Point3::ZERO, r, None);
        let piece = Extent1d::from_min_max(0.001, 0.003);
        let mid = boss.evaluate_point(&k, 0.002).expect("mid");
        assert!((mid.z - h).abs() < 1e-12, "the NURB is lifted: {mid:?}");
        assert!(radial_deviation(&boss, (Point3::ZERO, r), (x, y), [0.001, 0.003]).is_none());
        assert!(!circle_arcs_within(
            &boss,
            &piece,
            &edge,
            [0.001, 0.003],
            tol
        ));
        assert!(!curve_runs_along(&k, &boss, &piece, &edge, &piece, tol).expect("run"));
    }

    /// #20543: a NURB's equal weights scaled by `2^513` (the same curve) square past the
    /// doubles' range; `W²` overflowing made the radial bound `0` for a NURB bulging `1e-6`
    /// off its circle. It is refused instead.
    #[test]
    fn a_nurb_whose_weights_square_past_the_doubles_is_not_bounded() {
        use crate::curve::ellipse::{Ellipse, EllipseOptions};
        let k = Kernel::default();
        let r = 0.05;
        let (x, y) = (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0));
        let circle = |r: f64, nurb: Option<&crate::nurbs::b_spline_curve::BSplineCurve>| {
            Curve::from(
                Ellipse::new_circle(
                    &k,
                    Point3::ZERO,
                    x,
                    y,
                    Extent1d::from_raw(0.0, 360.0),
                    r,
                    &EllipseOptions {
                        nurb,
                        ..EllipseOptions::default()
                    },
                )
                .expect("circle"),
            )
        };
        let larger = circle(r + 1.0e-6, None);
        let mut scaled = larger.b_spline_base().expect("a NURB").clone_exact();
        let scale = det::powi(2.0_f64, 513);
        for p in scaled.get_or_create_gw_nurb().expect("nurb").cpts_mut() {
            assert!(
                p.w != crate::nurbs::math::NOW,
                "a circle's NURB is rational"
            );
            p.x *= scale;
            p.y *= scale;
            if p.z != crate::nurbs::math::NOZ {
                p.z *= scale;
            }
            p.w *= scale;
        }
        let range = [0.001, 0.003];
        let unscaled = circle(r, larger.b_spline_base());
        let (_, outward) = radial_deviation(&unscaled, (Point3::ZERO, r), (x, y), range)
            .expect("the unscaled NURB is bounded");
        assert!(outward >= 0.9e-6, "the bulge is counted: {outward:e}");
        let boss = circle(r, Some(&scaled));
        let mid = boss.evaluate_point(&k, 0.002).expect("mid");
        assert!(mid.length() > r + 0.9e-6, "the same curve: {mid:?}");
        match radial_deviation(&boss, (Point3::ZERO, r), (x, y), range) {
            None => {}
            Some((_, outward)) => assert!(outward >= 0.9e-6, "the bulge is lost: {outward:e}"),
        }
    }

    /// #20543: a classification that may not set tolerances (the seam checks) gets no raise
    /// for a piece that would raise its edge: the interval is left for the face classification.
    #[test]
    fn a_classification_that_may_not_set_tolerances_gets_no_raise() {
        let (k, geo, mut cc, _) = tangent_tail_to_the_corner(1.5e-5, 2e-5);
        cc.set_ok_to_set_tolerance(false);
        let raise = cc.classify_edge_interval(&k, &geo, 0).expect("classify");
        assert_eq!(raise, None);
        assert_eq!(
            cc.at(0).expect("interval").mid.point_class(),
            PointClassType::Unknown
        );
    }

    /// #20543: the angle and cosine the circle certificate uses come from basic operations,
    /// within their stated bounds: exact angles, and the platform's values as a cross-check
    /// (within the two bounds together, as the platform's are within a few ulps).
    #[test]
    fn the_enclosed_angle_and_cosine_bound_their_values() {
        use core::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};
        for (y, x, exact) in [
            (1.0, 1.0, FRAC_PI_4),
            (1.0, 0.0, FRAC_PI_2),
            (0.0, -1.0, PI),
            (-0.0, -1.0, -PI),
            (-3.0, 0.0, -FRAC_PI_2),
            (0.0, 2.0, 0.0),
        ] {
            let a = atan2_enclosed(y, x).expect("an angle");
            assert!((a - exact).abs() <= ATAN2_ERR, "atan2({y}, {x}) = {a}");
        }
        assert_eq!(atan2_enclosed(0.0, 0.0), None);
        assert_eq!(atan2_enclosed(f64::NAN, 1.0), None);
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        for _ in 0..10_000 {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let t = (state >> 11) as f64 / (1_u64 << 53) as f64;
            let (y, x) = (det::sin(t * 7.0) * (1.0 + t), det::cos(t * 7.0) * (2.0 - t));
            let a = atan2_enclosed(y, x).expect("an angle");
            assert!(
                (a - det::atan2(y, x)).abs() <= ATAN2_ERR + 8.0 * ROUNDOFF,
                "{y} {x}"
            );
            let g = t * FRAC_PI_2;
            let c = cos_lower(g).expect("a cosine");
            assert!(
                c <= det::cos(g) + 4.0 * ROUNDOFF,
                "{g}: {c} above {}",
                det::cos(g)
            );
            let pad = ROUNDOFF * (8.0 + 48.0 * g * g);
            assert!(c >= det::cos(g) - pad, "{g}: {c} far below {}", det::cos(g));
        }
        assert_eq!(cos_lower(0.0), Some(1.0 - 3.0 * ROUNDOFF));
        assert_eq!(cos_lower(FRAC_PI_2), None);
        assert_eq!(cos_lower(-1.0), None);
    }

    /// #22137: a circular arc tangent to a planar face's boundary edge, curving outside the face
    /// and clipped at a padded UV domain side within the intersection tolerance, stays
    /// unclassified rather than being promoted onto the edge.
    #[test]
    fn a_tangent_arc_clipped_at_a_padded_face_domain_is_left_alone() {
        use crate::curve::ellipse::{Ellipse, EllipseOptions};
        let mut k = Kernel::default();
        let mut brep = crate::primitive::api_primitives::create_box(
            &mut k,
            Point3::new(0.0, -60.0, -56.0),
            32.0,
            120.0,
            112.0,
        )
        .expect("box");
        let mut entities = Vec::new();
        for v in crate::topology::brep::p1::vertices(&brep, None).expect("vertices") {
            entities.push(EntityRef::Vertex(v));
        }
        for e in crate::topology::brep::p1::edges(&brep, None).expect("edges") {
            entities.push(EntityRef::Edge(e));
        }
        for f in crate::topology::brep::p1::faces(&brep, None).expect("faces") {
            entities.push(EntityRef::Face(f));
        }
        let find_v = |b: &crate::topology::Brep, p: Point3| {
            crate::topology::brep::p1::vertices(b, None)
                .expect("vertices")
                .into_iter()
                .find(|&v| topo_vertex::point(b, v).expect("pt").distance(p) < 1e-9)
                .expect("vertex")
        };
        let v_bot = find_v(&brep, Point3::new(0.0, -60.0, -56.0));
        let v_top = find_v(&brep, Point3::new(0.0, -60.0, 56.0));
        let v_far = find_v(&brep, Point3::new(32.0, -60.0, -56.0));
        let faces_of = |b: &crate::topology::Brep, v| topo_vertex::faces(b, v).expect("faces");
        let side_face = faces_of(&brep, v_bot)
            .into_iter()
            .find(|f| faces_of(&brep, v_top).contains(f) && faces_of(&brep, v_far).contains(f))
            .expect("y = -60 face");
        let edge_id = topo_vertex::edges(&brep, v_bot, Some(side_face))
            .expect("edges")
            .into_iter()
            .find(|&e| {
                [
                    topo_edge::start_vertex(&brep, e),
                    topo_edge::end_vertex(&brep, e),
                ]
                .into_iter()
                .any(|v| v.expect("vertex") == Some(v_top))
            })
            .expect("x = 0 edge");
        let pad = 3.3032e-5;
        let mut padded = brep.face(side_face).expect("face").uv_domain;
        padded.set_u_min(padded.min().x - pad).expect("u_min");
        padded.set_u_max(padded.max().x + pad).expect("u_max");
        padded.set_v_min(padded.min().y - pad).expect("v_min");
        padded.set_v_max(padded.max().y + pad).expect("v_max");
        brep.face_mut(side_face).expect("face").uv_domain = padded;
        topo_edge::set_tolerance(&mut brep, edge_id, 2e-5, true, true).expect("edge tol");

        let radius = 4.5_f64;
        let sweep_deg = det::acos((radius - pad) / radius).to_degrees();
        let arc = Curve::from(
            Ellipse::new_circle(
                &k,
                Point3::new(-radius, -60.0, 45.5),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
                Extent1d::from_raw(0.0, sweep_deg),
                radius,
                &EllipseOptions::default(),
            )
            .expect("arc"),
        );
        let arc_ivl = arc.natural_interval();
        let geo = BoxGeo {
            brep,
            entities,
            curves: vec![arc],
        };
        let mut cc = CurveClassification::<H>::new(&k);
        cc.set_curve(Some(H(geo.entities.len(), ClassObjectKind::Curve)), false);
        cc.set_face(Some(geo.handle(EntityRef::Face(side_face))));
        cc.set_src_zone_tol_3d(4e-5);
        cc.set_size(&k, 1).expect("size");
        let edge_h = geo.handle(EntityRef::Edge(edge_id));
        let ivl = cc.at_mut(0).expect("interval");
        ivl.interval = arc_ivl;
        ivl.start
            .set_class_object(PointClassType::Edge, Some(edge_h));
        let raise = cc.classify_edge_interval(&k, &geo, 0).expect("classify");
        assert_eq!(raise, None);
        let ivl = cc.at(0).expect("interval");
        assert_eq!(ivl.mid.point_class(), PointClassType::Unknown);
        assert_eq!(ivl.end.point_class(), PointClassType::Unknown);
    }

    /// The two classifications of `cleanup_degenerate_interval_*`: a circle arc of radius 5e-4
    /// and sweep 3.6 degrees, split at its middle into two pieces whose ends are
    /// 2 * 5e-4 * sin(0.9 deg) = 1.5707e-5 apart, shorter than `xsect_tol_3d` (the sum of the
    /// zone tolerances) at both tolerances used. `a` lies on a face with an edge, a vertex and an
    /// edge at its boundaries; `b` lies on another face at four distinct UV points. Both
    /// classifications get `zone_tol` and the pair is cleaned (`b` first for `swap`).
    fn cleaned_partner_pair(
        zone_tol: f64,
        swap: bool,
    ) -> (CurveClassification<H>, CurveClassification<H>, Extent1d) {
        use crate::curve::ellipse::{Ellipse, EllipseOptions};
        use crate::math::Point2;
        let mut k = Kernel::default();
        let brep =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 1.0, 1.0, 1.0)
                .expect("box");
        let mut entities = Vec::new();
        for v in crate::topology::brep::p1::vertices(&brep, None).expect("vertices") {
            entities.push(EntityRef::Vertex(v));
        }
        for e in crate::topology::brep::p1::edges(&brep, None).expect("edges") {
            entities.push(EntityRef::Edge(e));
        }
        for f in crate::topology::brep::p1::faces(&brep, None).expect("faces") {
            entities.push(EntityRef::Face(f));
        }
        let v0 = crate::topology::brep::p1::vertices(&brep, None).expect("vertices")[0];
        let e0 = crate::topology::brep::p1::edges(&brep, None).expect("edges")[0];
        let f0 = crate::topology::brep::p1::faces(&brep, None).expect("faces")[0];
        let f1 = crate::topology::brep::p1::faces(&brep, None).expect("faces")[1];

        let arc = Curve::from(
            Ellipse::new_circle(
                &k,
                Point3::ZERO,
                Vec3::X,
                Vec3::Y,
                Extent1d::from_raw(0.0, 3.6),
                5.0e-4,
                &EllipseOptions::default(),
            )
            .expect("arc"),
        );
        let nat = arc.natural_interval();
        let mid = nat.mid();
        let geo = BoxGeo {
            brep,
            entities,
            curves: vec![arc],
        };
        let curve_h = H(geo.entities.len(), ClassObjectKind::Curve);
        let v_h = geo.handle(EntityRef::Vertex(v0));
        let e_h = geo.handle(EntityRef::Edge(e0));
        let f0_h = geo.handle(EntityRef::Face(f0));
        let f1_h = geo.handle(EntityRef::Face(f1));

        let mut a = CurveClassification::<H>::new(&k);
        a.set_curve(Some(curve_h), false);
        a.set_face(Some(f0_h));
        a.set_src_zone_tol_3d(zone_tol);
        a.set_size(&k, 2).expect("size");
        a.at_mut(0).expect("i0").interval = Extent1d::from_min_max(nat.min(), mid);
        a.at_mut(0)
            .expect("i0")
            .start
            .set_class_object(PointClassType::Edge, Some(e_h));
        a.at_mut(0)
            .expect("i0")
            .mid
            .set_class_object(PointClassType::Face, Some(f0_h));
        a.at_mut(0)
            .expect("i0")
            .end
            .set_class_object(PointClassType::Vertex, Some(v_h));
        a.at_mut(1).expect("i1").interval = Extent1d::from_min_max(mid, nat.max());
        a.at_mut(1)
            .expect("i1")
            .start
            .set_class_object(PointClassType::Vertex, Some(v_h));
        a.at_mut(1)
            .expect("i1")
            .mid
            .set_class_object(PointClassType::Face, Some(f0_h));
        a.at_mut(1)
            .expect("i1")
            .end
            .set_class_object(PointClassType::Edge, Some(e_h));

        let mut b = CurveClassification::<H>::new(&k);
        b.set_curve(Some(curve_h), false);
        b.set_face(Some(f1_h));
        b.set_src_zone_tol_3d(zone_tol);
        b.set_size(&k, 2).expect("size");
        b.at_mut(0).expect("i0").interval = Extent1d::from_min_max(nat.min(), mid);
        b.at_mut(0)
            .expect("i0")
            .start
            .set_class_object(PointClassType::Face, Some(f1_h));
        b.at_mut(0)
            .expect("i0")
            .start
            .set_uv_param(Point2::new(0.1, 0.2));
        b.at_mut(0)
            .expect("i0")
            .mid
            .set_class_object(PointClassType::Face, Some(f1_h));
        b.at_mut(0)
            .expect("i0")
            .end
            .set_class_object(PointClassType::Face, Some(f1_h));
        b.at_mut(0)
            .expect("i0")
            .end
            .set_uv_param(Point2::new(0.3, 0.4));
        b.at_mut(1).expect("i1").interval = Extent1d::from_min_max(mid, nat.max());
        b.at_mut(1)
            .expect("i1")
            .start
            .set_class_object(PointClassType::Face, Some(f1_h));
        b.at_mut(1)
            .expect("i1")
            .start
            .set_uv_param(Point2::new(0.3, 0.4));
        b.at_mut(1)
            .expect("i1")
            .mid
            .set_class_object(PointClassType::Face, Some(f1_h));
        b.at_mut(1)
            .expect("i1")
            .end
            .set_class_object(PointClassType::Face, Some(f1_h));
        b.at_mut(1)
            .expect("i1")
            .end
            .set_uv_param(Point2::new(0.5, 0.6));

        if swap {
            b.cleanup_and_validate(&k, &geo, &mut a).expect("cleanup");
        } else {
            a.cleanup_and_validate(&k, &geo, &mut b).expect("cleanup");
        }
        (a, b, nat)
    }

    /// tangency-labs/solidcore#3700: at zone tolerances of 1e-5 the two pieces of
    /// `cleaned_partner_pair` are degenerate (1.5707e-5, under the sum 2e-5) but their ends are
    /// two points (farther apart than every tolerance they carry, 1e-5), and their middles lie on
    /// a face in both classifications, so `cleanup_and_validate` keeps both pieces with their
    /// ends where they were ("One point or two", `docs/booleans.md`).
    #[test]
    fn cleanup_degenerate_interval_keeps_matched_partner_end() {
        use crate::math::Point2;
        // The rule's premise in closed form: the pieces' ends lie between the larger tolerance
        // (1e-5) and the sum of the tolerances (2e-5).
        let chord = 2.0 * 5.0e-4 * det::sin(0.9_f64.to_radians());
        assert!(chord > 1.0e-5 && chord < 2.0e-5, "chord {chord}");
        for swap in [false, true] {
            let (a, b, nat) = cleaned_partner_pair(1.0e-5, swap);
            let mid = nat.mid();
            assert_eq!(a.size(), 2);
            assert_eq!(b.size(), 2);
            for cc in [&a, &b] {
                assert_eq!(
                    cc.at(0).expect("i0").interval,
                    Extent1d::from_min_max(nat.min(), mid)
                );
                assert_eq!(
                    cc.at(1).expect("i1").interval,
                    Extent1d::from_min_max(mid, nat.max())
                );
            }
            let a0 = a.at(0).expect("i0");
            let a1 = a.at(1).expect("i1");
            assert_eq!(a0.start.point_class(), PointClassType::Edge);
            assert_eq!(a0.end.point_class(), PointClassType::Vertex);
            assert_eq!(a1.start.point_class(), PointClassType::Vertex);
            assert_eq!(a1.end.point_class(), PointClassType::Edge);
            let b0 = b.at(0).expect("i0");
            let b1 = b.at(1).expect("i1");
            assert_eq!(b0.start.uv_param(), Point2::new(0.1, 0.2));
            assert_eq!(b0.end.uv_param(), Point2::new(0.3, 0.4));
            assert_eq!(b1.start.uv_param(), Point2::new(0.3, 0.4));
            assert_eq!(b1.end.uv_param(), Point2::new(0.5, 0.6));
        }
    }

    /// #30044: when `cleanup_and_validate` collapses a degenerate interval and one side picks
    /// Start or End by strictly lower topology dimension while the partner ties in dimension
    /// (for instance both ends on the same face at two distinct UV points), the tied partner
    /// copies the same end so the surviving boundary stays a matched curve-parameter pair. At
    /// zone tolerances of 2e-5 the pieces' ends (1.5707e-5 apart) are one point, so the squeeze
    /// collapses the first piece (tangency-labs/solidcore#3700).
    #[test]
    fn cleanup_degenerate_interval_one_point_keeps_matched_partner_end() {
        use crate::math::Point2;
        for swap in [false, true] {
            let (a, b, _) = cleaned_partner_pair(2.0e-5, swap);
            assert_eq!(a.size(), 1);
            assert_eq!(b.size(), 1);
            assert_eq!(
                a.at(0).expect("i0").start.point_class(),
                PointClassType::Vertex
            );
            assert_eq!(b.at(0).expect("i0").start.uv_param(), Point2::new(0.3, 0.4));
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
