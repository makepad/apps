
    use super::*;
    use crate::geom::solution_array::ObjectKind;

    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    struct Edge(u8);

    impl ClassObject for Edge {
        fn class_kind(&self) -> ClassObjectKind {
            ClassObjectKind::Edge
        }
    }

    impl SolutionObject for Edge {
        fn kind(&self) -> ObjectKind {
            ObjectKind::Edge
        }
    }

    #[test]
    fn squeezed_edges_leave_both_mate_maps_even_when_only_one_side_deletes() {
        let pairs = [(Edge(0), Edge(1)), (Edge(2), Edge(3)), (Edge(4), Edge(5))];
        for (deleted_primary, deleted_other, remaining) in [
            (Some(Edge(0)), None, vec![pairs[1], pairs[2]]),
            (None, Some(Edge(1)), vec![pairs[1], pairs[2]]),
            (Some(Edge(0)), Some(Edge(1)), vec![pairs[1], pairs[2]]),
            (Some(Edge(0)), Some(Edge(3)), vec![pairs[2]]),
            (None, None, pairs.to_vec()),
            (Some(Edge(6)), Some(Edge(7)), pairs.to_vec()),
        ] {
            let mut ti = TopologyIntersector::new(None, None, 1e-5, 0.1);
            ti.seed_mates_for_test(&pairs);
            ti.forget_deleted_edge_relationships(deleted_primary, deleted_other)
                .unwrap();
            assert_eq!(
                ti.mapped_brep_objects(ClassObjectKind::Edge).unwrap(),
                remaining.iter().map(|&(a, _)| a).collect::<Vec<_>>(),
                "deleted {deleted_primary:?} / {deleted_other:?}"
            );
            for (primary, other) in pairs {
                let kept = remaining.contains(&(primary, other));
                assert_eq!(ti.other_mate(Some(primary)), kept.then_some(other));
                assert_eq!(ti.brep_mate(Some(other)), kept.then_some(primary));
            }
            // Repeating cleanup is harmless; a deleted edge has no remaining mate.
            ti.forget_deleted_edge_relationships(deleted_primary, deleted_other)
                .unwrap();
        }
    }

    /// The glue failure of an edge-face coincidence is reported as its named cause (same
    /// operation and status), keeping the glue's error as its cause, whose class it takes
    /// (#13790, #19856).
    #[test]
    fn an_unresolved_edge_face_coincidence_keeps_the_glue_error() {
        let reason = crate::error::Reason::Boolean(BooleanFailure::CoincidenceUnresolved);
        for cause in [
            SolidError::sm_err("glue"),
            SolidError::blend("glue", crate::error::blend::BlendFailure::StageFailed),
            SolidError::PreparationRequired { operation: "glue" },
        ] {
            let e = coincidence_unresolved(cause.clone());
            assert_eq!(e.operation(), OP_EDGE_FACE_COIN, "{e:?}");
            assert_eq!(e.failure().map(|f| &f.reason), Some(&reason), "{e:?}");
            assert_eq!(e.sm_status(), Some(crate::error::SM_ERR), "{e:?}");
            assert_eq!(e.kind(), crate::error::ErrorKind::Failed, "{e:?}");
            assert_eq!(e.cause(), Some(&cause), "{e:?}");
            let source = std::error::Error::source(e.failure().unwrap()).map(ToString::to_string);
            assert_eq!(source, Some(cause.to_string()));
            assert_eq!(
                e.to_string(),
                format!("{OP_EDGE_FACE_COIN}: {reason}; caused by {cause}")
            );
            assert_eq!(e.is_defect(), cause.is_defect(), "{e:?}");
            assert_eq!(e.is_refusal(), cause.is_refusal(), "{e:?}");
            assert_eq!(e.is_port_failure(), cause.is_port_failure(), "{e:?}");
        }
        // a bare status under it leaves it unclassed, as it was; a stage failure under it
        // reads as a defect, a solidcore-side failure as no status answer
        let bare = coincidence_unresolved(SolidError::sm_err("glue"));
        assert!(!bare.is_defect() && !bare.is_refusal() && bare.is_status_answer());
        let stage = coincidence_unresolved(SolidError::blend(
            "glue",
            crate::error::blend::BlendFailure::StageFailed,
        ));
        assert!(stage.is_defect() && stage.is_status_answer());
        let port = coincidence_unresolved(SolidError::PreparationRequired { operation: "glue" });
        assert!(port.is_port_failure() && !port.is_status_answer());
    }

    /// Reference heap-based `clip_to_slab` matching the pre-optimization implementation for
    /// bit-exact parity testing of the stack + fast-exit path across inside, outside,
    /// straddling, degenerate, negative-margin, and non-finite cases.
    fn clip_to_slab_reference(
        b: &Extent3d,
        (origin, n): (Point3, Point3),
        margin: f64,
    ) -> Option<Extent3d> {
        let corner = |c: usize| {
            let at = |axis: usize| {
                if c >> axis & 1 == 0 {
                    b.min_at(axis)
                } else {
                    b.max_at(axis)
                }
            };
            Point3::new(at(0), at(1), at(2))
        };
        let corners: Vec<(Point3, f64)> = (0..8)
            .map(|c| (corner(c), (corner(c) - origin).dot(n)))
            .collect();
        if corners
            .iter()
            .any(|(p, d)| !(p.x.is_finite() && p.y.is_finite() && p.z.is_finite() && d.is_finite()))
        {
            return Some(*b);
        }
        let mut out: Option<Extent3d> = None;
        let mut add = |p: Point3| match &mut out {
            Some(o) => o.add_point(p),
            None => out = Some(Extent3d::from_points(p, p)),
        };
        for &(p, d) in &corners {
            if d.abs() <= margin {
                add(p);
            }
        }
        for (i, &(pi, di)) in corners.iter().enumerate() {
            for axis in 0..3 {
                if i >> axis & 1 == 1 {
                    continue;
                }
                let Some(&(pj, dj)) = corners.get(i | 1 << axis) else {
                    continue;
                };
                for side in [margin, -margin] {
                    if (di - side) * (dj - side) < 0.0 {
                        add(pi + (pj - pi) * ((side - di) / (dj - di)));
                    }
                }
            }
        }
        out
    }

    #[test]
    fn clip_to_slab_stack_fast_path_matches_reference_bit_for_bit() {
        let boxes = [
            Extent3d::from_points(Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 2.0, 3.0)),
            Extent3d::from_points(Point3::new(5.0, 5.0, 5.0), Point3::new(6.0, 7.0, 8.0)),
            Extent3d::from_points(Point3::new(-10.0, -2.0, -3.0), Point3::new(-4.0, 1.0, 2.0)),
            Extent3d::from_points(Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 0.0, 0.0)),
            Extent3d::from_points(
                Point3::new(-1e-6, -1e-6, -1e-6),
                Point3::new(1e-6, 1e-6, 1e-6),
            ),
            Extent3d::from_points(Point3::new(f64::NAN, 0.0, 0.0), Point3::new(1.0, 1.0, 1.0)),
            Extent3d::from_points(
                Point3::new(f64::NEG_INFINITY, 0.0, 0.0),
                Point3::new(1.0, 1.0, 1.0),
            ),
        ];
        let planes = [
            (Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 0.0, 1.0)),
            (
                Point3::new(0.5, 1.0, 1.5),
                Point3::new(1.0, 1.0, 1.0)
                    .unitize()
                    .unwrap_or(Point3::new(1.0, 0.0, 0.0)),
            ),
            (Point3::new(0.0, 0.0, 10.0), Point3::new(0.0, 0.0, 1.0)),
            (Point3::new(0.0, 0.0, -10.0), Point3::new(0.0, 0.0, 1.0)),
        ];
        let margins = [0.0, 1e-5, 0.5, 20.0, -1.0, f64::NAN, f64::INFINITY];
        for b in &boxes {
            for &plane in &planes {
                for &margin in &margins {
                    let got = clip_to_slab(b, plane, margin);
                    let expected = clip_to_slab_reference(b, plane, margin);
                    assert_eq!(
                        got.is_some(),
                        expected.is_some(),
                        "{b:?} {plane:?} {margin}"
                    );
                    if let (Some(g), Some(e)) = (got, expected) {
                        for axis in 0..3 {
                            assert_eq!(
                                g.min_at(axis).to_bits(),
                                e.min_at(axis).to_bits(),
                                "min axis {axis}: {b:?} {plane:?} {margin}"
                            );
                            assert_eq!(
                                g.max_at(axis).to_bits(),
                                e.max_at(axis).to_bits(),
                                "max axis {axis}: {b:?} {plane:?} {margin}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct TestHandle(usize, ClassObjectKind);

    impl TestHandle {
        const fn kind_rank(self) -> u8 {
            match self.1 {
                ClassObjectKind::Point => 0,
                ClassObjectKind::Curve => 1,
                ClassObjectKind::Surface => 2,
                ClassObjectKind::Volume => 3,
                ClassObjectKind::Vertex => 4,
                ClassObjectKind::Edge => 5,
                ClassObjectKind::Face => 6,
                ClassObjectKind::Loop => 7,
                ClassObjectKind::Region => 8,
                ClassObjectKind::Vertexuse => 9,
                ClassObjectKind::Edgeuse => 10,
                ClassObjectKind::Faceuse => 11,
                ClassObjectKind::Loopuse => 12,
                ClassObjectKind::Other => 13,
            }
        }
    }

    impl Ord for TestHandle {
        fn cmp(&self, other: &Self) -> std::cmp::Ordering {
            (self.0, self.kind_rank()).cmp(&(other.0, other.kind_rank()))
        }
    }

    impl PartialOrd for TestHandle {
        fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
            Some(self.cmp(other))
        }
    }

    impl ClassObject for TestHandle {
        fn class_kind(&self) -> ClassObjectKind {
            self.1
        }
    }

    impl SolutionObject for TestHandle {
        fn kind(&self) -> ObjectKind {
            match self.1 {
                ClassObjectKind::Curve => ObjectKind::Curve,
                ClassObjectKind::Edge => ObjectKind::Edge,
                ClassObjectKind::Face => ObjectKind::Face,
                _ => ObjectKind::Vertex,
            }
        }
    }

    #[derive(Clone, Default)]
    struct MiniProtoBrep {
        curves: Vec<Curve>,
        points: Vec<Point3>,
    }

    impl ClassGeometry<TestHandle> for MiniProtoBrep {
        fn curve(&self, o: TestHandle) -> Option<&Curve> {
            (o.1 == ClassObjectKind::Curve)
                .then(|| self.curves.get(o.0))
                .flatten()
        }
        fn surface(&self, _o: TestHandle) -> Option<&crate::surface::surface::Surface> {
            None
        }
        fn volume(&self, _o: TestHandle) -> Option<&crate::surface::volume::Volume> {
            None
        }
        fn point(&self, o: TestHandle) -> Option<Point3> {
            (o.1 == ClassObjectKind::Point)
                .then(|| self.points.get(o.0))
                .flatten()
                .copied()
        }
        fn classification_vertex_point(&self, vertex: TestHandle) -> Option<Point3> {
            (vertex.1 == ClassObjectKind::Vertex)
                .then(|| self.points.get(vertex.0))
                .flatten()
                .copied()
        }
    }

    impl crate::topology::proto_topology::ProtoGeometry<TestHandle> for MiniProtoBrep {
        fn curve_mut(&mut self, o: TestHandle) -> Option<&mut Curve> {
            (o.1 == ClassObjectKind::Curve)
                .then(|| self.curves.get_mut(o.0))
                .flatten()
        }
    }

    impl crate::topology::proto_topology::p1::ProtoTopology<TestHandle> for MiniProtoBrep {
        fn vertex_use_faces(&self, _v: TestHandle) -> Result<Vec<Option<TestHandle>>> {
            Ok(Vec::new())
        }
        fn edge_use_faces(&self, _e: TestHandle) -> Result<Vec<Option<TestHandle>>> {
            Ok(Vec::new())
        }
        fn edge_start_vertex(&self, _e: TestHandle) -> Result<Option<TestHandle>> {
            Ok(None)
        }
        fn edge_other_vertex(
            &self,
            _e: TestHandle,
            _v: Option<TestHandle>,
        ) -> Result<Option<TestHandle>> {
            Ok(None)
        }
        fn vertex_point(&self, v: TestHandle) -> Result<Point3> {
            self.points
                .get(v.0)
                .copied()
                .ok_or_else(|| SolidError::invalid_input("test", "no point"))
        }
        fn edge_brep(&self, _e: TestHandle) -> Result<Option<crate::geom::attribute::ObjectKey>> {
            Ok(None)
        }
        fn edge_faces(&self, _e: TestHandle) -> Result<Vec<TestHandle>> {
            Ok(Vec::new())
        }
    }

    impl ProtoBrep<TestHandle> for MiniProtoBrep {
        fn edge_interval(&self, _e: TestHandle) -> Option<crate::geom::extent1d::Extent1d> {
            None
        }
        fn edge_curve(&self, _e: TestHandle) -> Option<Option<TestHandle>> {
            None
        }
        fn topology_tolerance(&self, _t: TestHandle) -> Option<f64> {
            Some(1e-6)
        }
        fn face_uv_domain(&self, _f: TestHandle) -> Option<crate::geom::extent2d::Extent2d> {
            None
        }
        fn face_trim_uv_domain(
            &mut self,
            _k: &Kernel,
            _f: TestHandle,
        ) -> Result<crate::geom::extent2d::Extent2d> {
            Err(SolidError::invalid_input("test", "no face"))
        }
        fn face_point_classify_uv(
            &mut self,
            _k: &Kernel,
            _f: TestHandle,
            _uv: crate::math::Point2,
            _tol: f64,
        ) -> Result<PointClassType> {
            Err(SolidError::invalid_input("test", "no face"))
        }
        fn set_face_uv_domain(
            &mut self,
            _f: TestHandle,
            _d: crate::geom::extent2d::Extent2d,
        ) -> Option<()> {
            None
        }
        fn face_surface(&self, _f: TestHandle) -> Option<Option<TestHandle>> {
            None
        }
        fn edge_edgeuse_of_face(
            &self,
            _e: TestHandle,
            _f: TestHandle,
        ) -> Result<Option<TestHandle>> {
            Ok(None)
        }
        fn edge_is_connected_to_face(&self, _e: TestHandle, _f: TestHandle) -> Result<bool> {
            Ok(false)
        }
        fn insert_curve(&mut self, curve: Curve) -> Option<TestHandle> {
            self.curves.push(curve);
            Some(TestHandle(self.curves.len() - 1, ClassObjectKind::Curve))
        }
        fn vertex_common_edges(&self, _v1: TestHandle, _v2: TestHandle) -> Result<Vec<TestHandle>> {
            Ok(Vec::new())
        }
        fn brep_squeeze_edge(
            &mut self,
            _k: &mut Kernel,
            _b: TestHandle,
            _e: TestHandle,
            _s: TestHandle,
        ) -> Result<()> {
            Err(SolidError::invalid_input("test", "unimplemented"))
        }
        fn face_curve_on_classify(
            &self,
            _k: &Kernel,
            _f: TestHandle,
            _do_pt: bool,
            _cc: &mut CurveClassification<TestHandle>,
        ) -> Result<bool> {
            Ok(false)
        }
        fn brep_point_3d_classify(
            &mut self,
            _k: &Kernel,
            _b: TestHandle,
            point: Point3,
            tolerance: f64,
            _boundary: bool,
        ) -> Result<PointClassification<TestHandle>> {
            let idx = self.points.len();
            self.points.push(point);
            let v = TestHandle(idx, ClassObjectKind::Vertex);
            let mut pc = PointClassification::new(tolerance);
            pc.set_class_object(PointClassType::Vertex, Some(v));
            Ok(pc)
        }
        fn brep_make_edge_in_face(
            &mut self,
            _k: &Kernel,
            _b: TestHandle,
            _f: TestHandle,
            _s: TestHandle,
            _e: TestHandle,
            _c: Curve,
            _uv: Option<Curve>,
            _ivl: crate::geom::extent1d::Extent1d,
            _o: OrientType,
            _tol: f64,
        ) -> Result<(Option<TestHandle>, Option<TestHandle>, Option<TestHandle>)> {
            Err(SolidError::invalid_input("test", "unimplemented"))
        }
        fn edgeuse_evaluate_binormal(
            &mut self,
            _k: &Kernel,
            _eu: TestHandle,
            _t: f64,
        ) -> Result<crate::math::Vec3> {
            Err(SolidError::invalid_input("test", "unimplemented"))
        }
    }

    fn add_line_proto_edge(
        k: &Kernel,
        brep: &mut MiniProtoBrep,
        mgr: &mut ProtoTopologyManager<TestHandle>,
        p0: Point3,
        p1: Point3,
        start_pv: Option<ProtoVertexId>,
        end_pv: Option<ProtoVertexId>,
        face_idx: usize,
    ) -> ProtoEdgeId {
        let line = crate::curve::line::Line::create_line_segment(3, p0, p1, None).unwrap();
        let curve = Curve::from(line);
        let ivl = curve.natural_interval();
        let ch = brep.insert_curve(curve).unwrap();
        let sv = if let Some(v) = start_pv {
            v
        } else {
            let v = mgr.new_proto_vertex(p0, 1e-5).unwrap();
            mgr.add_proto_vertex(v);
            v
        };
        let ev = if let Some(v) = end_pv {
            v
        } else {
            let v = mgr.new_proto_vertex(p1, 1e-5).unwrap();
            mgr.add_proto_vertex(v);
            v
        };
        let pe = mgr.new_proto_edge(k, Some(sv), Some(ev), ivl).unwrap();
        let ed = mgr
            .insert_edge_definition(crate::topology::proto_topology::EdgeDefinition::new(
                Some(ch),
                ivl,
                TestHandle(face_idx, ClassObjectKind::Face),
                TestHandle(face_idx + 1000, ClassObjectKind::Face),
                1e-5,
                None,
                None,
                Some(pe),
            ))
            .unwrap();
        mgr.add_edge_definition(k, brep, pe, ed).unwrap();
        mgr.add_proto_edge(pe);
        mgr.proto_vertex_mut(sv).unwrap().add_proto_edge(pe);
        mgr.proto_vertex_mut(ev).unwrap().add_proto_edge(pe);
        pe
    }

    #[test]
    fn split_proto_edge_pairs_spatial_matches_naive_including_shared_pv_fold_and_splits() {
        let k = Kernel::default();
        let dummy = TestHandle(0, ClassObjectKind::Other);
        let empty = crate::topology::Brep::new();
        let mut mgr_spatial = ProtoTopologyManager::new(
            &k,
            (dummy, &empty),
            (dummy, &empty),
            dummy,
            1e-5,
            1e-3,
            -1.0,
        )
        .unwrap();
        let mut brep_spatial = MiniProtoBrep::default();

        // 20 spaced horizontal lines (exceeding PE_SPATIAL_THRESHOLD = 16).
        for i in 0..20usize {
            let y = i as f64 * 10.0;
            add_line_proto_edge(
                &k,
                &mut brep_spatial,
                &mut mgr_spatial,
                Point3::new(0.0, y, 0.0),
                Point3::new(10.0, y, 0.0),
                None,
                None,
                i,
            );
        }
        // Two crossing vertical lines intersecting y = 0, 10, 20, 30 -> multiple splits & children.
        add_line_proto_edge(
            &k,
            &mut brep_spatial,
            &mut mgr_spatial,
            Point3::new(3.0, -1.0, 0.0),
            Point3::new(3.0, 35.0, 0.0),
            None,
            None,
            100,
        );
        add_line_proto_edge(
            &k,
            &mut brep_spatial,
            &mut mgr_spatial,
            Point3::new(7.0, -1.0, 0.0),
            Point3::new(7.0, 35.0, 0.0),
            None,
            None,
            101,
        );
        // Shared-PV folded copy: two lines leaving `shared_pv` along +X (one a copy of half the other).
        let shared_pv = mgr_spatial
            .new_proto_vertex(Point3::new(300.0, 0.0, 0.0), 1e-5)
            .unwrap();
        mgr_spatial.add_proto_vertex(shared_pv);
        add_line_proto_edge(
            &k,
            &mut brep_spatial,
            &mut mgr_spatial,
            Point3::new(300.0, 0.0, 0.0),
            Point3::new(310.0, 0.0, 0.0),
            Some(shared_pv),
            None,
            200,
        );
        add_line_proto_edge(
            &k,
            &mut brep_spatial,
            &mut mgr_spatial,
            Point3::new(300.0, 0.0, 0.0),
            Point3::new(305.0, 0.0, 0.0),
            Some(shared_pv),
            None,
            201,
        );
        assert!(mgr_spatial.proto_edges().len() > PE_SPATIAL_THRESHOLD);

        let mut mgr_naive = mgr_spatial.clone();
        let mut brep_naive = brep_spatial.clone();

        k.work_counters.reset();
        let (del_spatial, _) =
            split_proto_edge_pairs(&k, &mut brep_spatial, &mut mgr_spatial).unwrap();
        let xsects_spatial = k.work_counters.proto_edge_intersections();

        // Naive O(N^2) reference loop.
        k.work_counters.reset();
        let mut del_naive = Vec::new();
        let mut ii = 0usize;
        while ii < mgr_naive.proto_edges().len() {
            let pe1 = mgr_naive.proto_edges()[ii];
            let mut jj = ii + 1;
            while jj < mgr_naive.proto_edges().len() {
                if mgr_naive.proto_edge(pe1).is_none() {
                    break;
                }
                let pe2 = mgr_naive.proto_edges()[jj];
                let d = mgr_naive
                    .split_intersecting_proto_edges(&k, &mut brep_naive, pe1, pe2)
                    .unwrap();
                del_naive.extend(d);
                if mgr_naive.proto_edge(pe1).is_none() {
                    break;
                }
                if mgr_naive.proto_edge(pe2).is_some() {
                    jj += 1;
                }
            }
            if mgr_naive.proto_edge(pe1).is_some() {
                ii += 1;
            }
        }
        let xsects_naive = k.work_counters.proto_edge_intersections();

        assert_eq!(xsects_spatial, xsects_naive);
        assert_eq!(del_spatial.len(), del_naive.len());
        assert_eq!(
            mgr_spatial.proto_edges().len(),
            mgr_naive.proto_edges().len()
        );
        assert_eq!(
            mgr_spatial.proto_vertices().len(),
            mgr_naive.proto_vertices().len()
        );
        let summary = |m: &ProtoTopologyManager<TestHandle>| -> Vec<_> {
            m.proto_edges()
                .iter()
                .map(|&pe| {
                    let e = m.proto_edge(pe).unwrap();
                    let iv = e.xsect_interval();
                    (
                        pe,
                        e.start_proto_vertex(),
                        e.end_proto_vertex(),
                        iv.min().to_bits(),
                        iv.max().to_bits(),
                    )
                })
                .collect()
        };
        assert_eq!(summary(&mgr_spatial), summary(&mgr_naive));
    }

    #[test]
    fn remove_coincident_proto_vertices_hoists_edged_and_prunes_edgeless() {
        let k = Kernel::default();
        let dummy = TestHandle(0, ClassObjectKind::Other);
        let empty = crate::topology::Brep::new();
        let mut mgr_fast = ProtoTopologyManager::new(
            &k,
            (dummy, &empty),
            (dummy, &empty),
            dummy,
            1e-5,
            1e-3,
            -1.0,
        )
        .unwrap();
        let mut brep = MiniProtoBrep::default();

        // 24 spaced PEs (exceeding PE_SPATIAL_THRESHOLD = 16) with 48 edged end PVs.
        for i in 0..24usize {
            let y = i as f64 * 10.0;
            add_line_proto_edge(
                &k,
                &mut brep,
                &mut mgr_fast,
                Point3::new(0.0, y, 0.0),
                Point3::new(10.0, y, 0.0),
                None,
                None,
                i,
            );
        }
        // Two edge-less PVs lying on PE 3 (y=30) and PE 19 (y=190): must be removed.
        let on_pe3 = mgr_fast
            .new_proto_vertex(Point3::new(5.0, 30.0, 0.0), 1e-5)
            .unwrap();
        let on_pe19 = mgr_fast
            .new_proto_vertex(Point3::new(2.5, 190.0, 0.0), 1e-5)
            .unwrap();
        // Two distant finite edge-less PVs: must stay with 0 point solves.
        let far_a = mgr_fast
            .new_proto_vertex(Point3::new(500.0, 500.0, 0.0), 1e-5)
            .unwrap();
        let far_b = mgr_fast
            .new_proto_vertex(Point3::new(-200.0, 50.0, 0.0), 1e-5)
            .unwrap();
        for pv in [on_pe3, on_pe19, far_a, far_b] {
            mgr_fast.add_proto_vertex(pv);
        }
        let mut mgr_naive = mgr_fast.clone();

        k.work_counters.reset();
        remove_coincident_proto_vertices(&k, &brep, &mut mgr_fast, &PeBoxCache::new()).unwrap();
        let fast_solves = k.work_counters.proto_vertex_point_solves();

        // Naive O(V * E) reference.
        let pes = mgr_naive.proto_edges().to_vec();
        let mut ii = mgr_naive.proto_vertices().len();
        while ii > 0 {
            let pv = mgr_naive.proto_vertices()[ii - 1];
            for &pe in &pes {
                let removed = ignore_soft(
                    mgr_naive.remove_coincident_no_edge_proto_vertex(&k, &brep, pe, pv),
                )
                .unwrap()
                .unwrap_or(false);
                if removed {
                    break;
                }
            }
            ii -= 1;
        }

        assert_eq!(mgr_fast.proto_vertices(), mgr_naive.proto_vertices());
        assert!(!mgr_fast.proto_vertices().contains(&on_pe3));
        assert!(!mgr_fast.proto_vertices().contains(&on_pe19));
        assert!(mgr_fast.proto_vertices().contains(&far_a));
        assert!(mgr_fast.proto_vertices().contains(&far_b));
        // Only the 2 coincident edge-less PVs hit a candidate PE box (0 solves for all 48 edged
        // PVs and 0 solves for both distant edge-less PVs).
        assert_eq!(fast_solves, 2);

        // Non-finite edge-less PV falls back to the full PE list and matches naive behavior
        // identically without panicking.
        let nan_pv_fast = mgr_fast
            .new_proto_vertex(Point3::new(f64::NAN, 0.0, 0.0), 1e-5)
            .unwrap();
        mgr_fast.add_proto_vertex(nan_pv_fast);
        let mut mgr_nan_naive = mgr_fast.clone();
        remove_coincident_proto_vertices(&k, &brep, &mut mgr_fast, &PeBoxCache::new()).unwrap();
        let pes_nan = mgr_nan_naive.proto_edges().to_vec();
        let mut jj = mgr_nan_naive.proto_vertices().len();
        while jj > 0 {
            let pv = mgr_nan_naive.proto_vertices()[jj - 1];
            for &pe in &pes_nan {
                let removed = ignore_soft(
                    mgr_nan_naive.remove_coincident_no_edge_proto_vertex(&k, &brep, pe, pv),
                )
                .unwrap()
                .unwrap_or(false);
                if removed {
                    break;
                }
            }
            jj -= 1;
        }
        assert_eq!(mgr_fast.proto_vertices(), mgr_nan_naive.proto_vertices());

        // Cancelled kernel must propagate `Cancelled` immediately (not discard the stop and
        // fall back to scanning or removing vertices).
        let mut k_cancel = Kernel::default();
        let cancel = crate::kernel::CancelToken::new();
        cancel.cancel();
        k_cancel.set_cancel_token(cancel);
        assert!(matches!(
            remove_coincident_proto_vertices(&k_cancel, &brep, &mut mgr_fast, &PeBoxCache::new()),
            Err(SolidError::Cancelled { .. })
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
