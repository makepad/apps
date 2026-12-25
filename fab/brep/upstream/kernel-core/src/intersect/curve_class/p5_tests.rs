
    use super::*;
    use crate::curve::line::{BoundedLineOptions, Line};
    use crate::math::Vec3;
    use crate::surface::volume::Volume;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct H;
    impl ClassObject for H {
        fn class_kind(&self) -> ClassObjectKind {
            ClassObjectKind::Curve
        }
    }
    struct Geometry(Curve);
    impl ClassGeometry<H> for Geometry {
        fn curve(&self, _: H) -> Option<&Curve> {
            Some(&self.0)
        }
        fn surface(&self, _: H) -> Option<&Surface> {
            None
        }
        fn volume(&self, _: H) -> Option<&Volume> {
            None
        }
        fn point(&self, _: H) -> Option<Point3> {
            None
        }
    }
    fn classification(k: &Kernel, count: usize) -> CurveClassification<H> {
        let mut cc = CurveClassification::new(k);
        cc.set_curve(Some(H), false);
        cc.set_src_zone_tol_3d(1e-6);
        cc.set_size(k, count).unwrap();
        for j in 0..count {
            cc.at_mut(j).unwrap().set_interval(&Extent1d::from_min_max(
                j as f64 / count as f64,
                (j + 1) as f64 / count as f64,
            ));
        }
        cc
    }
    fn geometry() -> Geometry {
        Geometry(Curve::from(Line::bounded(
            Vec3::ZERO,
            Vec3::new(1., 0., 0.),
            &Extent1d::from_min_max(0., 1.),
            &BoundedLineOptions::default(),
        )))
    }

    #[derive(Clone, Copy, PartialEq)]
    enum VertexTestObject {
        Curve,
        Vertex,
        Face,
    }

    impl ClassObject for VertexTestObject {
        fn class_kind(&self) -> ClassObjectKind {
            match self {
                Self::Curve => ClassObjectKind::Curve,
                Self::Vertex => ClassObjectKind::Vertex,
                Self::Face => ClassObjectKind::Face,
            }
        }
    }

    struct VertexGeometry {
        curve: Curve,
        point: Option<Point3>,
        gap_calls: core::cell::Cell<usize>,
        body_vertex: Option<(Brep, crate::topology::VertexId)>,
    }

    impl ClassGeometry<VertexTestObject> for VertexGeometry {
        fn curve(&self, object: VertexTestObject) -> Option<&Curve> {
            (object == VertexTestObject::Curve).then_some(&self.curve)
        }
        fn surface(&self, _: VertexTestObject) -> Option<&Surface> {
            None
        }
        fn volume(&self, _: VertexTestObject) -> Option<&Volume> {
            None
        }
        fn point(&self, _: VertexTestObject) -> Option<Point3> {
            None
        }
        fn classification_vertex_point(&self, _: VertexTestObject) -> Option<Point3> {
            self.point
        }
        fn topology_entity(&self, object: VertexTestObject) -> Option<(&Brep, EntityRef)> {
            let (body, vertex) = self.body_vertex.as_ref()?;
            (object == VertexTestObject::Vertex).then_some((body, EntityRef::Vertex(*vertex)))
        }
        fn topology_zone_tol_3d(&self, _: VertexTestObject) -> Option<f64> {
            Some(0.0)
        }
        fn vertex_face_gap(
            &self,
            _: VertexTestObject,
            _: &Surface,
            _: Option<VertexTestObject>,
        ) -> Option<f64> {
            self.gap_calls.set(self.gap_calls.get() + 1);
            None
        }
    }

    fn vertex_classification(k: &Kernel) -> CurveClassification<VertexTestObject> {
        let mut cc = CurveClassification::new(k);
        cc.set_curve(Some(VertexTestObject::Curve), false);
        cc.set_interval(&Extent1d::from_min_max(0., 1.)).unwrap();
        cc
    }

    #[test]
    fn blend_vertex_contact_does_not_use_the_curve_allowance_as_body_resolution() {
        for filleting in [false, true] {
            for (body_tol, distance) in [
                (1e-5, 0.0),
                (1e-5, 1e-6),
                (1e-5, 2e-5),
                (1e-5, 3e-5),
                (1e-4, 3e-5),
            ] {
                let k = Kernel::default();
                let point = Vec3::new(0.5, distance, 0.0);
                let mut body = Brep::new();
                body.set_tolerance(body_tol);
                let vertex = body.add_vertex(point).unwrap();
                let g = VertexGeometry {
                    curve: geometry().0,
                    point: Some(point),
                    gap_calls: core::cell::Cell::new(0),
                    body_vertex: Some((body, vertex)),
                };
                let surface = Surface::from(crate::surface::plane::Plane::from_normal(
                    Vec3::ZERO,
                    Vec3::new(0.0, 0.0, 1.0),
                ));
                let mut cc = vertex_classification(&k);
                cc.set_size(&k, 1).unwrap();
                cc.at_mut(0)
                    .unwrap()
                    .set_interval(&Extent1d::from_min_max(0.0, 1.0));
                cc.set_src_zone_tol_3d(4e-5);
                cc.set_fillet_data(None, filleting);
                cc.intersect_vertices(&k, &g, &[VertexTestObject::Vertex], &surface, false, true)
                    .unwrap();
                let contact = cc.intervals().iter().any(|i| {
                    i.start.object() == Some(VertexTestObject::Vertex)
                        || i.end.object() == Some(VertexTestObject::Vertex)
                });
                assert_eq!(
                    contact,
                    !(filleting && distance >= 2.0 * body_tol),
                    "filleting={filleting} distance={distance}"
                );
                assert_eq!(cc.src_zone_tol_3d(), 4e-5);
            }
        }
    }

    #[test]
    fn unresolved_vertex_point_is_invalid_input() {
        let k = Kernel::default();
        let g = VertexGeometry {
            curve: geometry().0,
            point: None,
            gap_calls: core::cell::Cell::new(0),
            body_vertex: None,
        };
        let surface = Surface::from(crate::surface::plane::Plane::from_normal(
            Vec3::ZERO,
            Vec3::new(0., 0., 1.),
        ));
        let result = vertex_classification(&k).intersect_vertices(
            &k,
            &g,
            &[VertexTestObject::Vertex],
            &surface,
            false,
            true,
        );
        assert!(matches!(result, Err(SolidError::InvalidInput { .. })));
        assert_eq!(g.gap_calls.get(), 0);
    }

    #[test]
    fn large_gap_adapter_is_only_required_when_a_face_exists() {
        use crate::geom::assert_array::labels::FACE_TYPE;
        use crate::geom::attribute::ObjectKey;
        use crate::geom::object::{ObjectRef, OBJECT_TYPE};

        let k = Kernel::default();
        for face_mode in 0..4 {
            let g = VertexGeometry {
                curve: geometry().0,
                // The vertex is far from the curve, so the ordinary limited solve
                // produces no intersection after the adapter preconditions pass.
                point: Some(Vec3::new(0., 10., 0.)),
                gap_calls: core::cell::Cell::new(0),
                body_vertex: None,
            };
            let mut cc = vertex_classification(&k);
            let mut surface = Surface::from(crate::surface::plane::Plane::from_normal(
                Vec3::ZERO,
                Vec3::new(0., 0., 1.),
            ));
            if face_mode == 1 {
                cc.set_face(Some(VertexTestObject::Face));
            } else if face_mode >= 2 {
                surface.set_owner(Some(ObjectRef {
                    type_code: if face_mode == 2 {
                        FACE_TYPE
                    } else {
                        OBJECT_TYPE
                    },
                    key: ObjectKey(1),
                }));
            }
            let result =
                cc.intersect_vertices(&k, &g, &[VertexTestObject::Vertex], &surface, true, true);
            if face_mode == 1 || face_mode == 2 {
                assert!(matches!(result, Err(SolidError::InvalidInput { .. })));
                assert_eq!(g.gap_calls.get(), 1);
            } else {
                assert!(result.is_ok());
                assert_eq!(g.gap_calls.get(), 0);
            }
        }
    }

    #[test]
    fn no_face_large_gap_keeps_default_cutoff() {
        let mut k = Kernel::default();
        let g = VertexGeometry {
            curve: geometry().0,
            point: None,
            gap_calls: core::cell::Cell::new(0),
            body_vertex: None,
        };
        let surface = Surface::from(crate::surface::plane::Plane::from_normal(
            Vec3::ZERO,
            Vec3::new(0., 0., 1.),
        ));
        let ordinary = 1e-5;
        let cutoff = vertex_big_gap_tolerance(
            &k,
            &g,
            VertexTestObject::Vertex,
            &surface,
            None,
            true,
            ordinary,
        )
        .unwrap();
        assert_eq!(cutoff, 2e-5);
        assert!(1.5e-5 > ordinary && 1.5e-5 < cutoff);
        assert!(2.5e-5 > cutoff);
        assert_eq!(
            vertex_big_gap_tolerance(
                &k,
                &g,
                VertexTestObject::Vertex,
                &surface,
                None,
                false,
                ordinary,
            )
            .unwrap(),
            ordinary
        );
        k.tolerances.zone_tol_3d = 4e-5;
        assert_eq!(
            vertex_big_gap_tolerance(
                &k,
                &g,
                VertexTestObject::Vertex,
                &surface,
                None,
                true,
                ordinary,
            )
            .unwrap(),
            8e-5
        );
        assert_eq!(g.gap_calls.get(), 0);
    }

    #[test]
    fn read_only_edits_defer_to_the_mutable_owning_context() {
        let g = geometry();
        let mut access = ReadOnly(&g);
        for e in [
            access.set_vertex_tolerance(H, 1e-3).unwrap_err(),
            access.curve_mut(H).map(|_| ()).unwrap_err(),
            access.delete_uv_trim_curve(H).unwrap_err(),
        ] {
            assert!(
                matches!(
                    e,
                    SolidError::Unported {
                        unit: "topology.brep_p1",
                        ..
                    }
                ),
                "{e:?}"
            );
        }
    }

    #[test]
    fn paired_classification_lengths_fail_before_mutation() {
        let k = Kernel::default();
        let g = geometry();
        for other_count in [1, 3] {
            let mut cc = classification(&k, 2);
            let mut other = classification(&k, other_count);
            let before = cc.intervals().to_vec();
            let other_before = other.intervals().to_vec();
            assert!(matches!(
                cc.merge_classifications(&k, &g, &mut other, true),
                Err(ref e) if e.intersect_failure()
                    == Some(&IntersectFailure::IntervalCountsDiffer {
                        this: 2,
                        other: other_count,
                    })
                    && e.sm_status() == Some(1001)
            ));
            assert_eq!(cc.intervals(), before);
            assert_eq!(other.intervals(), other_before);
        }
        let mut cc = classification(&k, 2);
        let mut other = classification(&k, 2);
        let (a, b) = cc.merge_classifications(&k, &g, &mut other, false).unwrap();
        assert_eq!(a, MergedTopology::default());
        assert_eq!(b, MergedTopology::default());
    }

    #[test]
    fn collapsed_range_keeps_end_and_unrelated_parameters() {
        let k = &Kernel::default();
        let g = geometry();
        for (ratio, expected) in [(0.79, 0.6e-6), (0.8, 0.55e-6), (1.2, 0.5e-6)] {
            let mut sol = Solution::new();
            sol.solution_type = SolutionType::RangeOfValues;
            sol.objects[0] = Some(H);
            sol.num_objects = 1;
            sol.num_variables = 2;
            *sol.start.param_mut(0).unwrap() = 0.5e-6;
            *sol.end.param_mut(0).unwrap() = 0.6e-6;
            *sol.start.param_mut(1).unwrap() = 0.5e-6;
            *sol.end.param_mut(1).unwrap() = 0.6e-6;
            *sol.start.param_mut(2).unwrap() = 42.;
            sol.start.solution_value = 1.;
            sol.end.solution_value = ratio;
            let end = sol.end;
            collapse_short_range(k, &g, &mut sol, 1e-6).unwrap();
            assert_eq!(sol.solution_type, SolutionType::SingleValue);
            assert_eq!(sol.start.param(0).unwrap(), expected);
            assert_eq!(sol.start.param(2).unwrap(), 42.);
            assert_eq!(sol.end, end);
        }
    }
    #[test]
    fn failed_merge_retains_completed_intervals_in_native_visit_order() {
        for vertices_only in [true, false] {
            let k = Kernel::default();
            let mut cc = classification(&k, 3);
            for j in 0..3 {
                cc.at_mut(j)
                    .unwrap()
                    .start
                    .set_class_object(PointClassType::Curve, Some(H));
            }
            let mut visited = Vec::new();
            let failure = cc
                .merge_intervals_using(vertices_only, |_, index, vertex_pass| {
                    visited.push((index, vertex_pass));
                    if index == 1 && (vertices_only || !vertex_pass) {
                        return Err(SolidError::sm_err(OP));
                    }
                    Ok(MergedTopology {
                        faces: vec![H],
                        edges: vec![H, H],
                        vertices: vec![H, H, H],
                    })
                })
                .unwrap_err();
            let completed = if vertices_only { 1 } else { 4 };
            assert!(matches!(
                failure.error,
                SolidError::Upstream { code: 1001, .. }
            ));
            assert_eq!(failure.merged.faces.len(), completed);
            assert_eq!(failure.merged.edges.len(), 2 * completed);
            assert_eq!(failure.merged.vertices.len(), 3 * completed);
            let mut expected = vec![(0, true), (1, true)];
            if !vertices_only {
                expected = vec![(0, true), (1, true), (2, true), (0, false), (1, false)];
            }
            assert_eq!(visited, expected);
        }
    }

    /// Handles of [`a_kept_curve_cache_intersects_vertices_as_fresh_caches`].
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum V {
        Curve,
        Vertex(usize),
        Surface1,
        Surface2,
    }
    impl ClassObject for V {
        fn class_kind(&self) -> ClassObjectKind {
            match self {
                Self::Curve => ClassObjectKind::Curve,
                Self::Vertex(_) => ClassObjectKind::Vertex,
                Self::Surface1 | Self::Surface2 => ClassObjectKind::Surface,
            }
        }
    }
    struct Vertices {
        curve: Curve,
        points: Vec<Point3>,
        surfaces: [Surface; 2],
    }
    impl ClassGeometry<V> for Vertices {
        fn curve(&self, o: V) -> Option<&Curve> {
            (o == V::Curve).then_some(&self.curve)
        }
        fn surface(&self, o: V) -> Option<&Surface> {
            match o {
                V::Surface1 => self.surfaces.first(),
                V::Surface2 => self.surfaces.get(1),
                _ => None,
            }
        }
        fn volume(&self, _: V) -> Option<&Volume> {
            None
        }
        fn point(&self, _: V) -> Option<Point3> {
            None
        }
        fn classification_vertex_point(&self, o: V) -> Option<Point3> {
            match o {
                V::Vertex(i) => self.points.get(i).copied(),
                _ => None,
            }
        }
        fn topology_zone_tol_3d(&self, _: V) -> Option<f64> {
            Some(1e-4)
        }
        fn vertex_face_gap(&self, _: V, _: &Surface, _: Option<V>) -> Option<f64> {
            None
        }
    }

    /// The classification curve's cache kept across the vertex drops (dropped when a
    /// vertex enters the surf/surf/surf refinement, which may edit the curve) classifies
    /// the vertices as a fresh cache for each drop does.
    #[test]
    fn a_kept_curve_cache_intersects_vertices_as_fresh_caches() {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::math::{CPoint, NOW};
        use crate::nurbs::nurbs_crv::allocate_nurb_curve;
        use crate::surface::plane::Plane;

        let k = Kernel::default();
        // a planar cubic B-spline in z = 0 (not analytic, so the drops read the cache)
        let pts = [[0.0, 0.0], [1.0, 2.0], [3.0, -1.0], [4.0, 1.0], [6.0, 0.0]];
        let mut nurb = allocate_nurb_curve(4, 3, 8).unwrap();
        for (d, s) in nurb.cpts_mut().iter_mut().zip(pts) {
            *d = CPoint::new(s[0], s[1], 0.0, NOW);
        }
        nurb.knots_mut()
            .copy_from_slice(&[0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0]);
        let curve = Curve::from(BSplineCurve::from_nurb(nurb, 3, false));
        let on = |t: f64| curve.evaluate_point(&k, t).unwrap();
        // vertex 1 lies 1e-6 off the curve (normal to its plane): one drop point in
        // [LOOSE_CRV_DROP_SIZE, tolerance], so the refinement runs (and the slot is
        // dropped); it is 1e-6 off surface 1 and 5 off surface 2, so the refinement
        // makes no edit. Vertices 0 and 3 miss, vertex 2 lies on the curve.
        let points = vec![
            Vec3::new(-20., 30., 0.),
            on(0.3) + Vec3::new(0., 0., 1e-6),
            on(0.7),
            Vec3::new(40., -30., 0.),
        ];
        let plane = |z: f64| Surface::from(Plane::from_normal(Vec3::new(0., 0., z), Vec3::Z));
        let g = Vertices {
            curve,
            points,
            surfaces: [plane(0.), plane(5.)],
        };
        let face_surface = plane(0.);
        let vertices: Vec<V> = (0..4).map(V::Vertex).collect();

        // vertex 1's drop lies in the refinement band of IntersectVertices: one drop
        // point farther than LOOSE_CRV_DROP_SIZE and within the curve+vertex tolerance
        let ivl = Extent1d::from_min_max(0., 1.);
        let tolerance = xsect_tol_3d_from_zones(&k, 1e-6, 1e-4);
        let band = g
            .curve
            .global_point_solve::<NoObject>(
                &k,
                &ivl,
                SolverOperation::Minimize,
                g.points[1],
                tolerance,
                SolutionRequested::All,
                &crate::curve::curve::p1::GlobalPointSolveOptions {
                    target_distance: Some(0.0),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(band.len(), 1);
        let gap = band.as_slice().first().unwrap().start.solution_value;
        assert!(
            gap > LOOSE_CRV_DROP_SIZE && gap < tolerance,
            "{gap} {tolerance}"
        );

        let classify = |keep: bool| {
            // one unclassified interval over the curve, as the classifiers start
            let mut cc = CurveClassification::with_curve_interval(&k, V::Curve, ivl, 1e-6);
            cc.set_surface1(Some(V::Surface1));
            cc.set_surface2(Some(V::Surface2));
            let r = cc.intersect_vertices_in(
                &k,
                &mut ReadOnly(&g),
                &vertices,
                &face_surface,
                false,
                true,
                keep,
            );
            format!("{r:?} {:?}", cc.intervals())
        };
        let fresh = classify(false);
        assert!(fresh.starts_with("Ok"), "{fresh}");
        // the near and the on-curve vertex are classified (the refinement made no edit)
        assert!(
            fresh.contains("Vertex(1)") && fresh.contains("Vertex(2)"),
            "{fresh}"
        );
        assert_eq!(classify(true), fresh);
    }

    /// The box the vertex drops can reach holds the whole curve where a cubic Bezier's middle
    /// control points lie past its ends on the line through them, rational or not: there
    /// the curve runs past its ends, which the B-spline's own box, taking such a span for a
    /// line, does not reach (#7942).
    #[test]
    fn drop_reach_box_holds_a_cubic_running_past_its_ends() {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::CPoint;

        let k = Kernel::default();
        let xs = [0.0, 4.0, -3.0, 1.0];
        for weights in [[1.0; 4], [1.0, 2.0, 0.5, 1.0], [1.0, 0.5, 3.0, 1.0]] {
            for (dy, dz) in [(0.0, 0.0), (1e-9, 0.0), (0.5, 0.25)] {
                let pw = xs
                    .iter()
                    .zip(weights)
                    .enumerate()
                    .map(|(i, (&x, w))| {
                        let (y, z) = if i == 1 || i == 2 {
                            (dy, dz)
                        } else {
                            (0.0, 0.0)
                        };
                        CPoint::new(x * w, y * w, z * w, w)
                    })
                    .collect();
                let nl = NlCurve::new(pw, 3, vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]).unwrap();
                let spline = BSplineCurve::from_nurb(nl, 3, false);
                let curve = Curve::from(spline.clone());
                let natural = curve.natural_interval();
                let b = drop_reach_box(&k, &curve, &natural).unwrap();
                let (lo, hi) = (b.min(), b.max());
                let (mut least, mut most) = (f64::INFINITY, f64::NEG_INFINITY);
                for i in 0..=200 {
                    let p = spline.evaluate_point(f64::from(i) / 200.0).unwrap();
                    least = least.min(p.x);
                    most = most.max(p.x);
                    for (v, l, h) in [(p.x, lo.x, hi.x), (p.y, lo.y, hi.y), (p.z, lo.z, hi.z)] {
                        assert!(
                            v >= l - 1e-12 && v <= h + 1e-12,
                            "{p:?} outside {b:?} ({weights:?}, {dy}, {dz})"
                        );
                    }
                }
                // the curve does run past its ends
                assert!(
                    least < -1e-3 || most > 1.0 + 1e-3,
                    "{least} {most} ({weights:?})"
                );
            }
        }
    }

    /// On a trim-boundary classification the classification curve is a 2D UV curve while the
    /// pole vertex lies in 3D world space. `edge_end_vertex_snap` must lift the 2D curve
    /// through the face surface before computing reach and measuring `src_pt.distance(vertex_point)`,
    /// otherwise a valid pole snap is skipped.
    #[test]
    fn edge_end_vertex_snap_lifts_2d_trim_curve_at_sphere_pole() {
        use crate::curve::line::Line;
        use crate::error::EntityRef;
        use crate::geom::solution_array::{Solution, SolutionEnd};
        use crate::intersect::curve_class::p4::ClassificationInit;
        use crate::intersect::point_class::ClassGeometry;
        use crate::primitive::api_primitives::create_sphere;
        use crate::topology::brep_cache::CacheObject;

        struct SphereUvGeom<'a> {
            b: &'a Brep,
            uv: &'a Curve,
        }
        impl ClassGeometry<CacheObject> for SphereUvGeom<'_> {
            fn curve(&self, o: CacheObject) -> Option<&Curve> {
                match o {
                    CacheObject::Other(_) => Some(self.uv),
                    CacheObject::Edge(e) | CacheObject::Curve(e) => {
                        self.b.edge(e).ok()?.curve.as_ref()
                    }
                    _ => None,
                }
            }
            fn surface(&self, o: CacheObject) -> Option<&Surface> {
                match o {
                    CacheObject::Face(f) | CacheObject::Surface(f) => {
                        self.b.face(f).ok()?.surface.as_ref()
                    }
                    _ => None,
                }
            }
            fn volume(&self, _: CacheObject) -> Option<&Volume> {
                None
            }
            fn point(&self, o: CacheObject) -> Option<Point3> {
                match o {
                    CacheObject::Vertex(v) => Some(self.b.vertex(v).ok()?.point),
                    _ => None,
                }
            }
            fn classification_vertex_point(&self, o: CacheObject) -> Option<Point3> {
                self.point(o)
            }
            fn topology_zone_tol_3d(&self, o: CacheObject) -> Option<f64> {
                match o {
                    CacheObject::Vertex(v) => Some(self.b.vertex(v).ok()?.tolerance),
                    CacheObject::Edge(e) => Some(self.b.edge(e).ok()?.tolerance),
                    CacheObject::Face(f) => Some(self.b.face(f).ok()?.tolerance),
                    _ => None,
                }
            }
            fn topology_entity(&self, o: CacheObject) -> Option<(&Brep, EntityRef)> {
                match o {
                    CacheObject::Vertex(v) => Some((self.b, EntityRef::Vertex(v))),
                    CacheObject::Edge(e) => Some((self.b, EntityRef::Edge(e))),
                    CacheObject::Face(f) => Some((self.b, EntityRef::Face(f))),
                    _ => None,
                }
            }
            fn topology_handle(&self, entity: EntityRef) -> Option<CacheObject> {
                match entity {
                    EntityRef::Vertex(v) => Some(CacheObject::Vertex(v)),
                    EntityRef::Edge(e) => Some(CacheObject::Edge(e)),
                    EntityRef::Face(f) => Some(CacheObject::Face(f)),
                    _ => None,
                }
            }
        }

        let mut k = Kernel::default();
        let b = create_sphere(&mut k, Point3::ZERO, 10.0).unwrap();
        let face_id = b.faces().ids().next().unwrap();
        let edge_id = b.edges().ids().next().unwrap();
        let start_vtx = crate::topology::edge::start_vertex(&b, edge_id)
            .unwrap()
            .unwrap();
        let face_dom = crate::topology::face::p2::uv_domain(&b, face_id).unwrap();
        let surf = b.face(face_id).unwrap().surface.as_ref().unwrap();
        let vtx_pt = b.vertex(start_vtx).unwrap().point;

        // Pick the UV boundary (v_min or v_max) that evaluates to `start_vtx`'s pole.
        let v_min = face_dom.v_interval().min();
        let v_max = face_dom.v_interval().max();
        let u_min = face_dom.u_interval().min();
        let u_mid = face_dom.u_interval().mid();
        let v_pole = if surf
            .evaluate_point(&k, Point2::new(u_min, v_min))
            .unwrap()
            .distance(vtx_pt)
            < 1e-6
        {
            v_min
        } else {
            v_max
        };
        let v_mid = face_dom.v_interval().mid();
        let uv_curve = Curve::from(Line::from_points(
            Point3::new(u_min, v_pole, 0.0),
            Point3::new(u_mid, v_mid, 0.0),
            2,
        ));
        assert_eq!(uv_curve.dim(), 2);
        // Sanity check: the raw 2D UV coordinate is far from the 3D pole in world space.
        assert!(
            uv_curve.evaluate_point(&k, 0.0).unwrap().distance(vtx_pt) > 1.0,
            "UV point must differ from 3D world-space pole"
        );

        let geom = SphereUvGeom {
            b: &b,
            uv: &uv_curve,
        };
        let curve_handle = CacheObject::Other(crate::geom::object::ObjectRef {
            type_code: Line::TYPE,
            key: crate::geom::attribute::ObjectKey(0),
        });
        let ivl = uv_curve.natural_interval();
        let init = ClassificationInit {
            curve: Some(curve_handle),
            interval: ivl,
            uv_curve: None,
            src_zone_tol_3d: 1e-5,
            opt_data_size: 0,
            is_curve_owned: false,
            is_curve_current: true,
            surface1: None,
            surface2: None,
            uv_curve2: None,
            ti: None,
        };
        let mut cc = CurveClassification::with_curve(&k, &init).unwrap();
        cc.set_face(Some(CacheObject::Face(face_id)));
        let edge_dom = b.edge(edge_id).unwrap().interval;
        let mut sol = Solution::<CacheObject>::default();
        let mut end = SolutionEnd::default();
        end.parameters[0] = ivl.min();
        end.parameters[1] = edge_dom.min();
        sol.start = end;
        sol.objects[0] = Some(curve_handle);
        sol.objects[1] = Some(CacheObject::Edge(edge_id));

        let snapped = edge_end_vertex_snap(
            &k,
            &mut ReadOnly(&geom),
            &mut cc,
            &sol,
            CacheObject::Edge(edge_id),
            1e-5,
            2e-5,
        )
        .unwrap();
        assert!(snapped, "2D trim curve meeting sphere pole must snap");
        let start_pc = cc.at(0).unwrap().start;
        assert_eq!(start_pc.point_class(), PointClassType::Vertex);
        assert_eq!(
            start_pc.vertex_object(),
            Some(CacheObject::Vertex(start_vtx))
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
