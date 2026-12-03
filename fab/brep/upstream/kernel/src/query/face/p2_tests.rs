
    use super::*;
    use crate::curve::curve::Curve;
    use crate::curve::line::{BoundedLineOptions, Line};
    use crate::geom::extent1d::Extent1d;
    use crate::geom::vector2d::Vec2;
    use crate::nurbs::b_spline_surface_n_lib::p2::OrientType;
    use crate::surface::plane::Plane;
    use crate::topology::{
        Edge, Edgeuse, EdgeuseId, EdgeuseOwner, Face, Faceuse, FaceuseId, Loop, Loopuse, LoopuseId,
        LoopuseStart, Vertex, Vertexuse, VertexuseId, VertexuseOwner,
    };

    /// A unit-square planar face over `[0, 1]^2` with UV trim lines.
    pub(crate) fn square(b: &mut Brep) -> FaceId {
        let s = b.add_shell().unwrap();
        let o = Point3::new(0.0, 0.0, 0.0);
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let plane = Plane::new(o, Vec3::X, Vec3::Y, Vec2::new(1.0, 1.0), &dom);
        let f = b
            .add_face_record(Face {
                surface: Some(Surface::from(plane)),
                faceuse: Some(FaceuseId::from_index(0)),
                uv_domain: dom,
                tolerance: 1e-6,
                ..Face::new(s)
            })
            .unwrap();
        let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
        for &(x, y) in &corners {
            b.add_vertex_record(Vertex {
                point: Point3::new(x, y, 0.0),
                tolerance: 1e-6,
                ..Vertex::default()
            })
            .unwrap();
        }
        b.add_faceuse_record(Faceuse {
            shell: Some(s),
            face: Some(f),
            mate: None,
            orientation: OrientType::Same,
            loopuses: vec![LoopuseId::from_index(0)],
            sibling_links: None,
        })
        .unwrap();
        b.add_loopuse_record(Loopuse {
            faceuse: Some(FaceuseId::from_index(0)),
            loop_: Some(LoopId::from_index(0)),
            mate: None,
            start: LoopuseStart::Edgeuse(Some(EdgeuseId::from_index(0))),
            ..Loopuse::default()
        })
        .unwrap();
        b.add_loop_record(Loop {
            face: f,
            edges: Vec::new(),
            loopuse: Some(LoopuseId::from_index(0)),
        })
        .unwrap();
        for i in 0..4u32 {
            let (x0, y0) = corners[i as usize];
            let (x1, y1) = corners[((i + 1) % 4) as usize];
            let a = Point3::new(x0, y0, 0.0);
            let c = Point3::new(x1, y1, 0.0);
            let unit = Extent1d::from_min_max(0.0, 1.0);
            let line = |a: Point3, c: Point3| {
                Curve::from(Line::bounded(
                    a,
                    c - a,
                    &unit,
                    &BoundedLineOptions::default(),
                ))
            };
            b.add_edge_record(Edge {
                vertices: [VertexId::from_index(i), VertexId::from_index((i + 1) % 4)],
                edgeuses: vec![EdgeuseId::from_index(i)],
                interval: Extent1d::from_min_max(0.0, 1.0),
                tolerance: 1e-6,
                curve: Some(line(a, c)),
            })
            .unwrap();
            let uv_line = Curve::from(Line::bounded(
                a,
                c - a,
                &unit,
                &BoundedLineOptions {
                    dim: 2,
                    ..BoundedLineOptions::default()
                },
            ));
            b.add_edgeuse_record(Edgeuse {
                edge: Some(EdgeId::from_index(i)),
                owner: EdgeuseOwner::Loopuse(Some(LoopuseId::from_index(0))),
                ccw: Some(EdgeuseId::from_index((i + 1) % 4)),
                cw: Some(EdgeuseId::from_index((i + 3) % 4)),
                vertexuse: Some(VertexuseId::from_index(i)),
                orientation: OrientType::Same,
                uv_trim_curve: Some(uv_line),
                ..Edgeuse::default()
            })
            .unwrap();
            b.add_vertexuse_record(Vertexuse {
                vertex: Some(VertexId::from_index(i)),
                owner: VertexuseOwner::Edgeuse(Some(EdgeuseId::from_index(i))),
                ..Vertexuse::default()
            })
            .unwrap();
        }
        f
    }

    fn classify(
        b: &mut Brep,
        f: FaceId,
        uv: Point2,
    ) -> (Result<()>, PointClassification<EntityRef>) {
        let k = Kernel::default();
        let mut pc = PointClassification::new(1e-6);
        let r = point_classify(&k, b, f, uv, &mut pc, PointClassifyOptions::default());
        (r, pc)
    }

    /// The seam failure stays the `SM_ERR` it replaced, about the face, with a typed
    /// reason.
    #[test]
    fn no_loop_classifying_the_point_is_a_query_failure_at_the_face() {
        let face = EntityRef::Face(FaceId::from_index(3));
        let e = no_loop_classifies(face);
        assert_eq!(e.operation(), OP_CLASSIFY);
        assert_eq!(e.upstream_status(), Some(crate::error::SM_ERR));
        assert_eq!(e.sm_status(), Some(crate::error::SM_ERR));
        assert_eq!(e.entity(), Some(face));
        assert_eq!(e.kind(), crate::error::ErrorKind::Failed);
        assert!(matches!(
            e.query_failure(),
            Some(QueryFailure::NoLoopClassifies)
        ));
    }

    #[test]
    fn outside_the_domain_is_unknown_without_work() {
        let mut b = Brep::new();
        let f = square(&mut b);
        let (r, pc) = classify(&mut b, f, Point2::new(2.0, 0.5));
        assert!(r.is_ok());
        assert_eq!(pc.point_class(), PointClassType::Unknown);
        assert_eq!(pc.object(), None);
    }

    #[test]
    fn vertices_are_found_first() {
        let mut b = Brep::new();
        let f = square(&mut b);
        assert_eq!(
            face_vertices(&b, f, false, None).unwrap(),
            (0..4).map(VertexId::from_index).collect::<Vec<_>>()
        );
        let (r, pc) = classify(&mut b, f, Point2::new(1.0, 1.0));
        assert!(r.is_ok());
        assert_eq!(pc.point_class(), PointClassType::Vertex);
        assert_eq!(
            pc.object(),
            Some(EntityRef::Vertex(VertexId::from_index(2)))
        );
        assert_eq!(pc.pre_snap_param(), BIG_DOUBLE);
    }

    #[test]
    fn interior_point_is_on_the_face() {
        let mut b = Brep::new();
        let f = square(&mut b);
        let (r, pc) = classify(&mut b, f, Point2::new(0.25, 0.5));
        r.unwrap();
        assert_eq!(pc.point_class(), PointClassType::Face);
        assert_eq!(pc.object(), Some(EntityRef::Face(f)));
        assert_eq!(pc.uv_param(), Point2::new(0.25, 0.5));
        assert_eq!(pc.src_zone_tol_3d(), 1e-6);
    }

    #[test]
    fn face_surface_cache_is_kept_on_the_surface_and_reused() {
        let k = Kernel::default();
        let mut b = Brep::new();
        let f = square(&mut b);
        let surface = || b.face(f).unwrap().surface.as_ref().unwrap();
        assert!(!surface().has_trim_cache());

        // the first lookup makes the cache and keeps it on the surface
        let mut lease = face_surface_cache(&k, &mut b, f).unwrap();
        assert!(lease.trimmed);
        let surface = b.face(f).unwrap().surface.as_ref().unwrap();
        assert!(surface.trim_cache_in_use());
        // a lookup while it is in use gets a cache that is not kept
        let nested = face_surface_cache(&k, &mut b, f).unwrap();
        assert!(!nested.kept);
        nested.release();
        // a later lookup finds the same object, with what its use did to it
        lease.cache.base_mut().process_boundary_curves = true;
        let flag_before = lease.cache.base().point_test_enabled;
        lease.cache.base_mut().point_test_enabled = !flag_before;
        lease.release();
        let surface = b.face(f).unwrap().surface.as_ref().unwrap();
        assert!(surface.has_trim_cache() && !surface.trim_cache_in_use());
        let mut lease = face_surface_cache(&k, &mut b, f).unwrap();
        assert!(lease.kept);
        assert_eq!(lease.cache.base().point_test_enabled, !flag_before);

        // a modified face while its B-rep is edited: still reused
        lease.cache.base_mut().face_was_modified = true;
        lease.release();
        b.set_editing_enabled(true);
        let lease = face_surface_cache(&k, &mut b, f).unwrap();
        assert!(lease.cache.base().face_was_modified);
        lease.release();
        // editing over: deleted and made again
        b.set_editing_enabled(false);
        let lease = face_surface_cache(&k, &mut b, f).unwrap();
        assert!(!lease.cache.base().face_was_modified);
        assert_eq!(lease.cache.base().point_test_enabled, flag_before);
        lease.release();

        // a pre-edit notification marks the kept cache modified, also while in use
        let surface = b.face(f).unwrap().surface.as_ref().unwrap();
        surface.mark_trim_cache_face_modified();
        let lease = face_surface_cache(&k, &mut b, f).unwrap();
        // (editing is off: the modified cache was made again)
        assert!(!lease.cache.base().face_was_modified);
        b.face(f)
            .unwrap()
            .surface
            .as_ref()
            .unwrap()
            .mark_trim_cache_face_modified();
        lease.release();
        b.set_editing_enabled(true);
        let lease = face_surface_cache(&k, &mut b, f).unwrap();
        assert!(lease.cache.base().face_was_modified);
        lease.release();
    }

    #[test]
    fn a_cache_made_while_the_owner_is_cleared_is_standalone_and_kept() {
        let k = Kernel::default();
        let mut b = Brep::new();
        let f = square(&mut b);
        b.begin_surface_owner_cleared(f);
        let lease = face_surface_cache(&k, &mut b, f).unwrap();
        assert!(lease.kept && !lease.cache.base().have_t_surface_cache);
        lease.release();
        b.end_surface_owner_cleared(f);
        // reused as it is: no face data, so IntersectTSBound walks the loop uses
        let lease = face_surface_cache(&k, &mut b, f).unwrap();
        assert!(lease.kept && !lease.cache.base().have_t_surface_cache);
        lease.release();
    }

    #[test]
    fn a_classification_snapshot_shares_the_surface_caches() {
        let mut b = Brep::new();
        let f = square(&mut b);
        let snapshot = b.clone_sharing_surface_caches();
        let original = b.face(f).unwrap().surface.as_ref().unwrap();
        let copy = snapshot.face(f).unwrap().surface.as_ref().unwrap();
        assert!(copy.shares_cache_slot_with(original));
    }

    #[test]
    fn prepared_classification_matches_mutable_state() {
        let k = Kernel::default();
        let mut b = Brep::new();
        let f = square(&mut b);
        let targets = [LoopId::from_index(0)];
        for tgt_loops_only in [false, true] {
            for (uv, expected) in [
                (Point2::new(2.0, 0.5), PointClassType::Unknown),
                (Point2::new(1.0, 1.0), PointClassType::Vertex),
                (Point2::new(0.25, 0.5), PointClassType::Face),
                (Point2::new(0.5, 0.0), PointClassType::Edge),
                (Point2::new(1.0, 0.5), PointClassType::Edge),
            ] {
                let mut prepared = PointClassification::new(7e-6);
                prepared.set_face(Some(EntityRef::Face(f)));
                prepared.set_t_param(0.125, false);
                prepared.set_uv_param(Point2::new(0.75, 0.25));
                prepared.set_sss_point(Point3::new(3.0, 4.0, 5.0));
                let mut mutable = prepared;
                let options = || PointClassifyOptions {
                    tgt_loops_only,
                    tgt_loops: Some(&targets),
                    src_zone_tol_3d: 0.25, // ignored upstream: pc's tolerance is used
                    do_boundary_intersections: true,
                    use_uv_classification: true,
                    uv_space_okay: false,
                    ..PointClassifyOptions::default()
                };
                point_classify_prepared(&k, &b, f, uv, &mut prepared, options()).unwrap();
                point_classify(&k, &mut b, f, uv, &mut mutable, options()).unwrap();
                assert_eq!(prepared.point_class(), expected);
                assert_eq!(prepared, mutable, "uv={uv:?}, target-only={tgt_loops_only}");
            }
        }
    }

    #[test]
    fn prepared_classification_does_not_require_unvisited_trims() {
        let k = Kernel::default();
        let mut b = Brep::new();
        let f = square(&mut b);
        for i in 0..4 {
            b.edgeuse_mut(EdgeuseId::from_index(i))
                .unwrap()
                .uv_trim_curve = None;
        }
        for (uv, expected) in [
            (Point2::new(2.0, 0.5), PointClassType::Unknown),
            (Point2::new(1.0, 1.0), PointClassType::Vertex),
        ] {
            let mut prepared = PointClassification::new(1e-6);
            let mut mutable = prepared;
            point_classify_prepared(
                &k,
                &b,
                f,
                uv,
                &mut prepared,
                PointClassifyOptions::default(),
            )
            .unwrap();
            point_classify(
                &k,
                &mut b,
                f,
                uv,
                &mut mutable,
                PointClassifyOptions::default(),
            )
            .unwrap();
            assert_eq!(prepared.point_class(), expected);
            assert_eq!(prepared, mutable);
        }
        let mut pc = PointClassification::new(1e-6);
        assert!(matches!(
            point_classify_prepared(
                &k,
                &b,
                f,
                Point2::new(0.5, 0.5),
                &mut pc,
                PointClassifyOptions::default(),
            ),
            Err(SolidError::Unported {
                unit: "topology.edgeuse_p3",
                ..
            })
        ));
        assert!(b
            .edgeuses()
            .iter()
            .all(|(_, eu)| eu.uv_trim_curve.is_none()));
    }

    #[test]
    fn out_of_bounds_evaluation_copy_keeps_surface_tolerance() {
        let mut b = Brep::new();
        let f = square(&mut b);
        let surface = b.face_mut(f).unwrap().surface.as_mut().unwrap();
        let SurfaceKind::Plane(plane) = surface.kind_mut() else {
            panic!("expected plane")
        };
        *plane.out_of_bounds_enabled_mut() = false;
        surface.set_owner(Some(crate::geom::object::ObjectRef {
            type_code: crate::geom::assert_array::labels::FACE_TYPE,
            key: crate::geom::attribute::ObjectKey(u64::from(f.index())),
        }));
        surface.set_owner_zone_tol_3d(Some(0.03125));
        let copy = with_out_of_bounds_enabled(surface).unwrap().unwrap();
        assert_eq!(copy.owner(), surface.owner());
        assert_eq!(copy.owner_zone_tol_3d(), Some(0.03125));
        let SurfaceKind::Plane(copy_plane) = copy.kind() else {
            panic!("expected plane")
        };
        assert!(copy_plane.base().is_out_of_bounds_enabled());
        let SurfaceKind::Plane(original_plane) = surface.kind() else {
            panic!("expected plane")
        };
        assert!(!original_plane.base().is_out_of_bounds_enabled());
    }

    #[test]
    fn classify_param_on_faces_by_domain() {
        let mut b = Brep::new();
        let f = square(&mut b);
        let k = Kernel::default();
        let d1 = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let d2 = Extent2d::from_bounds(2.0, 2.0, 3.0, 3.0);
        let uv = Point2::new(0.5, 0.5);
        assert_eq!(
            classify_param_on_faces(&k, &mut b, uv, 0.0, f, &d1, f, &d2).unwrap(),
            1
        );
        assert_eq!(
            classify_param_on_faces(&k, &mut b, uv, 0.0, f, &d2, f, &d1).unwrap(),
            2
        );
        assert_eq!(
            classify_param_on_faces(&k, &mut b, uv, 0.0, f, &d1, f, &d1).unwrap(),
            1
        );
    }

    #[test]
    fn missing_surface_is_a_null_pointer() {
        let mut b = Brep::new();
        let f = square(&mut b);
        b.face_mut(f).unwrap().surface = None;
        let (r, _) = classify(&mut b, f, Point2::new(0.5, 0.5));
        assert!(
            matches!(&r, Err(e) if e.upstream_status() == Some(crate::error::SM_ERR_NULL_POINTER)),
            "{r:?}"
        );
        assert_eq!(
            r.as_ref().err().and_then(SolidError::query_failure),
            Some(&QueryFailure::FaceWithoutSurface)
        );
    }

    #[test]
    fn proto_vertex_containment_uses_the_larger_tolerance() {
        let e = Brep::new();
        let mut mgr: ProtoTopologyManager<EntityRef> = ProtoTopologyManager::new(
            &Kernel::default(),
            (EntityRef::Face(FaceId::from_index(0)), &e),
            (EntityRef::Face(FaceId::from_index(1)), &e),
            EntityRef::Face(FaceId::from_index(2)),
            1e-3,
            0.5,
            0.0,
        )
        .unwrap();
        let id = mgr
            .new_proto_vertex(Point3::new(0.0, 0.0, 0.0), 0.1)
            .unwrap();
        let pv = mgr.proto_vertex(id).unwrap().clone();
        assert!(proto_vertex_contains_point(
            &mgr,
            &pv,
            Point3::new(0.4, 0.0, 0.0)
        ));
        assert!(!proto_vertex_contains_point(
            &mgr,
            &pv,
            Point3::new(0.6, 0.0, 0.0)
        ));
        assert_eq!(
            proto_vertex_distance_to(&pv, Point3::new(3.0, 4.0, 0.0)),
            5.0
        );
        mgr.set_capture_distance(0.0);
        assert_eq!(proto_vertex_capture_distance(&mgr), 0.0);
        assert!(!proto_vertex_contains_point(
            &mgr,
            &pv,
            Point3::new(0.4, 0.0, 0.0)
        ));
    }
    #[derive(Clone, Copy, PartialEq)]
    enum Handle {
        Topology(EntityRef),
        Source,
        EdgeCurve(EdgeId),
        Trim(EdgeuseId),
        Surface(FaceId),
    }
    impl ClassObject for Handle {
        fn class_kind(&self) -> ClassObjectKind {
            match self {
                Self::Topology(entity) => entity.class_kind(),
                Self::Source | Self::EdgeCurve(_) | Self::Trim(_) => ClassObjectKind::Curve,
                Self::Surface(_) => ClassObjectKind::Surface,
            }
        }
    }
    struct Handles<'a> {
        b: &'a Brep,
        source: Curve,
    }
    impl ClassGeometry<Handle> for Handles<'_> {
        fn curve(&self, h: Handle) -> Option<&Curve> {
            match h {
                Handle::Source => Some(&self.source),
                Handle::EdgeCurve(e) => self.b.edge(e).ok()?.curve.as_ref(),
                Handle::Trim(eu) => eu1::uv_trim_curve(self.b, eu).ok()?.0,
                _ => None,
            }
        }
        fn surface(&self, h: Handle) -> Option<&Surface> {
            if let Handle::Surface(f) = h {
                self.b.face(f).ok()?.surface.as_ref()
            } else {
                None
            }
        }
        fn volume(&self, _: Handle) -> Option<&crate::surface::volume::Volume> {
            None
        }
        fn point(&self, _: Handle) -> Option<Point3> {
            None
        }
        fn topology_zone_tol_3d(&self, h: Handle) -> Option<f64> {
            match h {
                Handle::Topology(EntityRef::Vertex(v)) => {
                    self.b.vertex(v).ok().map(|v| v.tolerance)
                }
                Handle::Topology(EntityRef::Edge(e)) => self.b.edge(e).ok().map(|e| e.tolerance),
                _ => None,
            }
        }
    }
    impl CurveOnClassifyObjects<Handle> for Handles<'_> {
        fn face(&self, f: FaceId) -> Handle {
            Handle::Topology(EntityRef::Face(f))
        }
        fn vertex(&self, v: VertexId) -> Handle {
            Handle::Topology(EntityRef::Vertex(v))
        }
        fn edge(&self, e: EdgeId) -> Handle {
            Handle::Topology(EntityRef::Edge(e))
        }
        fn vertexuse(&self, vu: VertexuseId) -> Handle {
            Handle::Topology(EntityRef::Vertexuse(vu))
        }
        fn edgeuse(&self, eu: EdgeuseId) -> Handle {
            Handle::Topology(EntityRef::Edgeuse(eu))
        }
        fn edge_curve(&self, e: EdgeId) -> Handle {
            Handle::EdgeCurve(e)
        }
        fn trim_curve(&self, eu: EdgeuseId) -> Handle {
            Handle::Trim(eu)
        }
        fn face_surface(&self, f: FaceId) -> Option<Handle> {
            Some(Handle::Surface(f))
        }
        fn loop_id(&self, _: Handle) -> Option<LoopId> {
            None
        }
    }

    fn with_same_face_sibling(b: &mut Brep) -> (FaceId, VertexuseId) {
        let f = square(b);
        for i in 0..4 {
            b.vertex_mut(VertexId::from_index(i))
                .unwrap()
                .vertexuses
                .push(VertexuseId::from_index(i));
        }
        let sibling = b
            .add_vertexuse_record(Vertexuse {
                vertex: Some(VertexId::from_index(0)),
                owner: VertexuseOwner::Loopuse(Some(LoopuseId::from_index(0))),
                ..Vertexuse::default()
            })
            .unwrap();
        b.vertex_mut(VertexId::from_index(0))
            .unwrap()
            .vertexuses
            .push(sibling);
        b.vertexuse_mut(sibling).unwrap().vertex_face_gap = crate::heal::gap::VertexFaceGap {
            gap_3d: 7.0,
            vertexuse: Some(sibling),
            face_uv: Point2::ZERO,
        };
        (f, sibling)
    }

    #[test]
    fn query_gap_state_retains_sibling_invalidation_after_classification_error() {
        let k = Kernel::default();
        let mut b = Brep::new();
        let (f, sibling) = with_same_face_sibling(&mut b);
        let objects = Handles {
            b: &b,
            source: Curve::from(Line::from_points(Vec3::ZERO, Vec3::X, 3)),
        };
        let mut cc = CurveClassification::with_curve_interval(
            &k,
            Handle::Source,
            Extent1d::from_min_max(0.0, 1.0),
            1e-6,
        );
        let mut cache = CurveOnClassifyCache::default();
        // Handles deliberately supplies no vertex points: IntersectVertices fails,
        // but its preceding lazy gap queries have already written their caches.
        let result = curve_on_classify_cached(
            &k, &b, f, &objects, false, &mut cc, true, false, false, &mut cache,
        );
        assert!(matches!(result, Err(SolidError::InvalidInput { .. })));
        assert_eq!(b.vertexuse(sibling).unwrap().vertex_face_gap.gap_3d, 7.0);
        let snapshot = cache.snapshot.as_ref().unwrap();
        let first = VertexuseId::from_index(0);
        assert!(snapshot.vertexuse(first).unwrap().vertex_face_gap.is_init());
        assert_eq!(
            snapshot.vertexuse(sibling).unwrap().vertex_face_gap,
            crate::heal::gap::VertexFaceGap::new()
        );
        cache.apply_gap_updates(&mut b).unwrap();
        assert!(b.vertexuse(first).unwrap().vertex_face_gap.is_init());
        assert_eq!(
            b.vertexuse(sibling).unwrap().vertex_face_gap,
            crate::heal::gap::VertexFaceGap::new()
        );
        assert_eq!(b.vertex(VertexId::from_index(0)).unwrap().point, Vec3::ZERO);
    }

    #[test]
    fn query_gap_state_keeps_resets_before_a_failed_projection() {
        let k = Kernel::default();
        let mut b = Brep::new();
        let (f, sibling) = with_same_face_sibling(&mut b);
        let first = VertexuseId::from_index(0);
        b.vertexuse_mut(first).unwrap().vertex_face_gap = crate::heal::gap::VertexFaceGap {
            gap_3d: 3.0,
            vertexuse: Some(first),
            face_uv: Point2::ZERO,
        };
        b.face_mut(f).unwrap().surface = None;
        let mut cache = CurveOnClassifyCache {
            snapshot: Some(b.clone_standing_for_self().unwrap()),
        };
        let result = crate::topology::vertexuse::calc_vertex_face_gap(
            &k,
            cache.snapshot.as_mut().unwrap(),
            first,
            false,
            true,
        );
        assert!(result.is_err());
        cache.apply_gap_updates(&mut b).unwrap();
        for vu in [first, sibling] {
            assert_eq!(
                b.vertexuse(vu).unwrap().vertex_face_gap,
                crate::heal::gap::VertexFaceGap::new()
            );
        }
    }

    #[test]
    fn unused_query_cache_does_not_force_gap_calculation() {
        let mut b = Brep::new();
        let (_, sibling) = with_same_face_sibling(&mut b);
        let before = *b.vertexuse(sibling).unwrap();
        CurveOnClassifyCache::default()
            .apply_gap_updates(&mut b)
            .unwrap();
        assert_eq!(b.vertexuse(sibling).unwrap(), &before);
        assert!(!b
            .vertexuse(VertexuseId::from_index(0))
            .unwrap()
            .vertex_face_gap
            .is_init());
    }

    #[test]
    fn nonempty_boundary_adapters_reach_both_part9_methods() {
        let k = Kernel::default();
        let mut b = Brep::new();
        let f = square(&mut b);
        // Edge-loop UV computation retains its genuine NormalizedEvaluate
        // dependency. An isolated vertex loop can use the existing projection.
        b.vertexuse_mut(VertexuseId::from_index(0)).unwrap().owner =
            VertexuseOwner::Loopuse(Some(LoopuseId::from_index(0)));
        b.loopuse_mut(LoopuseId::from_index(0)).unwrap().start =
            LoopuseStart::Vertexuse(Some(VertexuseId::from_index(0)));
        let objects = Handles {
            b: &b,

            source: Curve::from(Line::from_points(
                Point3::new(0.2, 1.5, 0.),
                Point3::new(0.8, 1.5, 0.),
                2,
            )),
        };
        let mut copy = b.clone_standing_for_self().unwrap();
        let loops = boundary_loops(
            &k,
            &mut SnapshotObjects::new(&objects, &b, &mut copy),
            &mut Vec::new(),
            f,
            false,
        )
        .unwrap();
        assert_eq!(loops.len(), 1);
        assert_eq!(loops[0].vertices.len(), 1);
        assert!(loops[0].edges.is_empty());
        assert!(
            loops[0].vertices[0].vertex
                == Handle::Topology(EntityRef::Vertex(VertexId::from_index(0)))
        );
        let mut cc = CurveClassification::with_curve_interval(
            &k,
            Handle::Source,
            Extent1d::from_min_max(0., 1.),
            1e-6,
        );
        let mut snapshot = b.clone_standing_for_self().unwrap();
        let mut made = Vec::new();
        intersect_ts_bound(
            &k,
            &mut SnapshotObjects::new(&objects, &b, &mut snapshot),
            &mut made,
            &mut cc,
            f,
            false,
        )
        .unwrap();
        assert_eq!(cc.size(), 1);
        let objects = Handles {
            b: &b,

            source: Curve::from(Line::from_points(
                Point3::new(0.2, 0.5, 2.),
                Point3::new(0.8, 0.5, 2.),
                3,
            )),
        };
        let mut copy = b.clone_standing_for_self().unwrap();
        intersect_edges(
            &k,
            &mut SnapshotObjects::new(&objects, &b, &mut copy),
            &mut cc,
            &[EdgeId::from_index(0)],
            f,
            false,
        )
        .unwrap();
        assert_eq!(cc.size(), 1);
    }
    /// A failed boundary intersection stays upstream's `SM_ERR` and keeps its cause.
    #[test]
    fn a_failed_boundary_intersection_keeps_its_cause() {
        let cause = SolidError::query(OP_CURVE, QueryFailure::FaceWithoutSurface);
        // invalid input is neither a refusal nor a defect, so neither is the wrapper
        assert!(!cause.is_refusal() && !cause.is_defect());
        let e = boundary_not_intersected(cause);
        assert_eq!(e.kind(), crate::error::ErrorKind::Failed);
        assert!(!e.is_refusal());
        assert!(!e.is_defect());
        assert_eq!(
            e.query_failure(),
            Some(&QueryFailure::BoundaryNotIntersected)
        );
        assert_eq!(e.sm_status(), Some(crate::error::SM_ERR));
        assert_eq!(
            e.cause().and_then(SolidError::query_failure),
            Some(&QueryFailure::FaceWithoutSurface)
        );
        let defect = crate::error::Failure::new(
            OP_CURVE,
            QueryFailure::Defect {
                why: "a test defect",
            },
        )
        .into_error();
        let e = boundary_not_intersected(defect);
        assert_eq!(e.kind(), crate::error::ErrorKind::Failed);
        assert!(e.is_defect());
        // a refusal cause makes the wrapper a refusal, keeping its own class
        let refusal = SolidError::blend(
            "blend::op",
            crate::error::blend::BlendFailure::NoRoom(
                crate::blend::fillet_executive::NoRoomReason::TangentContinuationEndUnsupported,
            ),
        );
        assert!(refusal.is_refusal());
        let e = boundary_not_intersected(refusal);
        assert_eq!(e.kind(), crate::error::ErrorKind::Failed);
        assert!(e.is_refusal() && !e.is_defect());
    }

    /// Each broken link of the caller's body the boundary walk reads is named, keeping
    /// upstream's `SM_ERR_NULL_POINTER` (the edge use's missing edge through the
    /// status override, as its cause defaults to `SM_ERR`).
    #[test]
    fn broken_boundary_links_are_named_null_pointers() {
        let k = Kernel::default();
        let walk = |b: &Brep, f: FaceId| {
            let objects = Handles {
                b,
                source: Curve::from(Line::from_points(Vec3::ZERO, Vec3::X, 2)),
            };
            let mut copy = b.clone_standing_for_self().unwrap();
            boundary_loops(
                &k,
                &mut SnapshotObjects::new(&objects, b, &mut copy),
                &mut Vec::new(),
                f,
                true,
            )
            .map(|_| ())
        };
        let check = |r: Result<()>, want: QueryFailure| {
            let e = r.unwrap_err();
            assert_eq!(e.query_failure(), Some(&want), "{e:?}");
            assert_eq!(e.sm_status(), Some(crate::error::SM_ERR_NULL_POINTER));
            assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
        };

        let mut b = Brep::new();
        let f = square(&mut b);
        b.face_mut(f).unwrap().faceuse = None;
        check(walk(&b, f), QueryFailure::FaceWithoutFaceuse);

        let mut b = Brep::new();
        let f = square(&mut b);
        b.edgeuse_mut(EdgeuseId::from_index(1)).unwrap().vertexuse = None;
        check(walk(&b, f), QueryFailure::LoopuseWithoutVertexuse);

        let mut b = Brep::new();
        let f = square(&mut b);
        b.vertexuse_mut(VertexuseId::from_index(2)).unwrap().vertex = None;
        check(walk(&b, f), QueryFailure::VertexuseWithoutVertex);

        let mut b = Brep::new();
        let f = square(&mut b);
        b.edgeuse_mut(EdgeuseId::from_index(3)).unwrap().edge = None;
        check(walk(&b, f), QueryFailure::EdgeuseWithoutEdge);
    }

    #[test]
    fn cached_boundary_views_resolve_real_edge_and_trim_handles() {
        let k = Kernel::default();
        let mut b = Brep::new();
        let f = square(&mut b);
        let objects = Handles {
            b: &b,
            source: Curve::from(Line::from_points(Vec3::ZERO, Vec3::X, 2)),
        };
        let mut copy = b.clone_standing_for_self().unwrap();
        let loops = boundary_loops(
            &k,
            &mut SnapshotObjects::new(&objects, &b, &mut copy),
            &mut Vec::new(),
            f,
            true,
        )
        .unwrap();
        assert_eq!(loops[0].vertices.len(), 4);
        assert_eq!(loops[0].edges.len(), 4);
        for eu in &loops[0].edges {
            assert_eq!(objects.curve(eu.edge.curve).unwrap().dim(), 3);
            assert_eq!(objects.curve(eu.trim_curve.unwrap()).unwrap().dim(), 2);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
