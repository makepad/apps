
    use super::*;
    use crate::curve::line::{BoundedLineOptions, Line};
    use crate::intersect::point_class::ClassObjectKind;
    use crate::math::Vec3;
    use crate::surface::plane::Plane;
    use crate::surface::surface_cache::p1::SurfaceCacheOptions;
    use crate::surface::volume::Volume;

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum H {
        Source,
        Target,
        Edge,
    }
    impl ClassObject for H {
        fn class_kind(&self) -> ClassObjectKind {
            if *self == Self::Edge {
                ClassObjectKind::Edge
            } else {
                ClassObjectKind::Curve
            }
        }
    }
    struct Geometry {
        source: Curve,
        target: Curve,
    }
    impl ClassGeometry<H> for Geometry {
        fn topology_zone_tol_3d(&self, h: H) -> Option<f64> {
            (h == H::Edge).then_some(1e-6)
        }
        fn curve(&self, h: H) -> Option<&Curve> {
            match h {
                H::Source => Some(&self.source),
                H::Target => Some(&self.target),
                H::Edge => None,
            }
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
    fn geometry() -> Geometry {
        let line = |a: Vec3, dir: Vec3| {
            Curve::from(Line::bounded(
                a,
                dir,
                &Extent1d::from_min_max(0., 1.),
                &BoundedLineOptions {
                    scale: 1.,
                    dim: 3,
                    ..Default::default()
                },
            ))
        };
        Geometry {
            source: line(Vec3::ZERO, Vec3::new(1., 0., 0.)),
            target: line(Vec3::new(0.5, -0.5, 2.1e-6), Vec3::new(0., 1., 0.)),
        }
    }
    fn classification(k: &Kernel) -> CurveClassification<H> {
        CurveClassification::with_curve_interval(k, H::Source, Extent1d::from_min_max(0., 1.), 1e-6)
    }
    #[test]
    fn face_gap_threshold_changes_the_intersection_tolerance() {
        let k = Kernel::default();
        let geometry = geometry();
        let surface = Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::new(0., 0., 1.)));
        let mut edge = BoundaryEdge {
            edge: H::Edge,
            curve: H::Target,
            interval: Extent1d::from_min_max(0., 1.),
            face_gap: Some(2e-6),
            zone_tol_3d: 1e-6,
            seam: None,
        };
        let options = IntersectEdgesOptions {
            has_big_gaps: true,
            ..Default::default()
        };
        let mut cc = classification(&k);
        let original = cc.intervals().to_vec();
        cc.intersect_edges(&k, &geometry, &[edge], &surface, options)
            .unwrap();
        assert_eq!(cc.intervals(), original);
        edge.face_gap = Some(2.01e-6);
        let error = cc
            .intersect_edges(&k, &geometry, &[edge], &surface, options)
            .unwrap_err();
        assert!(
            matches!(
                error,
                SolidError::Unported {
                    upstream: "SmEdge::GetCurve",
                    unit: "topology.edge",
                }
            ),
            "{error:?}"
        );
        assert_eq!(cc.intervals(), original);
    }
    #[test]
    fn missing_trim_does_not_mean_lazy_creation_in_the_fallback() {
        let k = Kernel::default();
        let mut geometry = geometry();
        geometry.source = Curve::from(Line::bounded(
            Vec3::ZERO,
            Vec3::new(1., 0., 0.),
            &Extent1d::from_min_max(0., 1.),
            &BoundedLineOptions {
                dim: 2,
                ..Default::default()
            },
        ));
        let surface = Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::new(0., 0., 1.)));
        let cache = TrimSrfCache::new(surface.clone(), SurfaceCacheOptions::default());
        let loops = [BoundaryLoop {
            vertices: Vec::new(),
            edges: vec![BoundaryEdgeuse {
                edgeuse: H::Edge,
                edge: BoundaryEdge {
                    edge: H::Edge,
                    curve: H::Target,
                    interval: Extent1d::from_min_max(0., 1.),
                    face_gap: None,
                    zone_tol_3d: 1e-6,
                    seam: None,
                },
                trim_curve: None,
            }],
        }];
        let mut cc = classification(&k);
        assert!(matches!(
            cc.intersect_ts_bound(
                &k,
                &geometry,
                &BoundaryFace {
                    surface: &surface,
                    loops: &loops,
                    cache: &cache,
                    cache_handle: &Some,
                },
                false
            ),
            Err(ref e) if e.intersect_failure()
                == Some(&IntersectFailure::EdgeuseWithoutTrimCurve)
                && e.sm_status() == Some(crate::error::SM_ERR_NULL_POINTER)
        ));
    }
    #[test]
    fn checked_drop_preserves_the_native_aliased_zero_guess() {
        use crate::nurbs::b_spline_surface::BSplineSurface;
        use crate::nurbs::math::{CPoint, NOW};
        use crate::nurbs::srf_basic::Surface as NlSurface;
        let k = Kernel::default();
        let net = (0..2)
            .map(|u| {
                (0..2)
                    .map(|v| CPoint::new(1e6 * f64::from(u), 1e6 * f64::from(v), 0., NOW))
                    .collect()
            })
            .collect();
        let knots = vec![0., 0., 1., 1.];
        let surface = Surface::from(BSplineSurface::from_nurb(
            NlSurface::new(net, 1, 1, knots.clone(), knots).unwrap(),
            false,
        ));
        let source = Curve::from(Line::from_points(
            Vec3::new(0.2, 0.5, 0.),
            Vec3::new(0.8, 0.5, 0.),
            2,
        ));
        let lift = lifted(&k, &source, &surface).unwrap();
        // Native aliased-call probes return these exact parameter/gap pairs.
        // Keeping the UV guess instead returns gap 0 for both points.
        for (u, parameter) in [
            (0.6315271935871615, 0.7192119893119358),
            (0.7485310025864422, 0.9142183376440705),
        ] {
            let found = checked_vertex_drop(
                &k,
                &lift,
                &Extent1d::from_min_max(0., 1.),
                Vec3::new(1e6 * u, 5e5, 0.),
                0.19999999999999998,
            )
            .unwrap();
            assert!(found.success);
            assert_eq!(found.parameter, parameter);
            assert_eq!(found.distance, 1.1641532182693481e-10);
        }
    }

    /// Handles of [`a_kept_source_cache_intersects_edges_as_fresh_caches`].
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum E {
        Source,
        Target(usize),
        Edge(usize),
    }
    impl ClassObject for E {
        fn class_kind(&self) -> ClassObjectKind {
            match self {
                Self::Edge(_) => ClassObjectKind::Edge,
                _ => ClassObjectKind::Curve,
            }
        }
    }
    struct Edges {
        source: Curve,
        targets: Vec<Curve>,
    }
    impl ClassGeometry<E> for Edges {
        fn topology_zone_tol_3d(&self, h: E) -> Option<f64> {
            matches!(h, E::Edge(_)).then_some(1e-6)
        }
        fn curve(&self, h: E) -> Option<&Curve> {
            match h {
                E::Source => Some(&self.source),
                E::Target(i) => self.targets.get(i),
                E::Edge(_) => None,
            }
        }
        fn surface(&self, _: E) -> Option<&Surface> {
            None
        }
        fn volume(&self, _: E) -> Option<&Volume> {
            None
        }
        fn point(&self, _: E) -> Option<Point3> {
            None
        }
    }

    impl ClassGeometryMut<E> for Edges {
        fn curve_mut(&mut self, h: E) -> Option<&mut Curve> {
            match h {
                E::Source => Some(&mut self.source),
                E::Target(i) => self.targets.get_mut(i),
                E::Edge(_) => None,
            }
        }
        fn topology_entity_mut(&mut self, _: E) -> Option<(&mut Brep, EntityRef)> {
            None
        }
    }

    /// The watch the mutable edge loop puts around the geometry for an insertion (#25640)
    /// hands every read on as it is and records nothing for it; it records a possible write
    /// for a mutable curve and for a mutable entity that is not a vertex (one it cannot
    /// resolve counted too, so a write is never missed), and for an edge curve set.
    #[test]
    fn the_write_watch_records_every_way_a_curve_could_be_written() {
        let line = |a: Vec3| {
            Curve::from(Line::bounded(
                a,
                Vec3::new(1., 0., 0.),
                &Extent1d::from_min_max(0., 1.),
                &BoundedLineOptions {
                    scale: 1.,
                    dim: 3,
                    ..Default::default()
                },
            ))
        };
        let mut geometry = Edges {
            source: line(Vec3::ZERO),
            targets: vec![line(Vec3::new(0., 1., 0.))],
        };
        let read = |g: &WriteWatch<'_, Edges>| {
            (
                g.curve(E::Source).is_some(),
                g.curve(E::Target(0)).is_some(),
                g.topology_zone_tol_3d(E::Edge(0)),
            )
        };
        let mut watched = WriteWatch {
            geometry: &mut geometry,
            wrote: false,
        };
        assert_eq!(read(&watched), (true, true, Some(1e-6)));
        assert!(!watched.wrote, "a read writes nothing");
        assert!(watched.curve_mut(E::Target(0)).is_some());
        assert!(watched.wrote, "a mutable curve");

        let mut watched = WriteWatch {
            geometry: &mut geometry,
            wrote: false,
        };
        assert!(watched.topology_entity_mut(E::Edge(0)).is_none());
        assert!(watched.wrote, "an entity it cannot resolve");

        let mut watched = WriteWatch {
            geometry: &mut geometry,
            wrote: false,
        };
        let _ = watched.set_filleting_edge_curve(E::Edge(0), line(Vec3::ZERO));
        assert!(watched.wrote, "an edge curve set");
    }

    /// The source curve's cache kept across the edges (and dropped after an edge with
    /// hits, as the edge loops do) gives the solutions of a fresh cache for each edge.
    #[test]
    fn a_kept_source_cache_intersects_edges_as_fresh_caches() {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::math::{CPoint, NOW};
        use crate::nurbs::nurbs_crv::allocate_nurb_curve;

        let k = Kernel::default();
        // a planar cubic B-spline (not analytic, so the intersection reads the caches)
        let pts = [[0.0, 0.0], [1.0, 2.0], [3.0, -1.0], [4.0, 1.0], [6.0, 0.0]];
        let mut nurb = allocate_nurb_curve(4, 3, 8).unwrap();
        for (d, s) in nurb.cpts_mut().iter_mut().zip(pts) {
            *d = CPoint::new(s[0], s[1], 0.0, NOW);
        }
        nurb.knots_mut()
            .copy_from_slice(&[0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0]);
        let source = Curve::from(BSplineCurve::from_nurb(nurb, 3, false));
        let line = |a: Vec3, dir: Vec3, len: f64| {
            Curve::from(Line::bounded(
                a,
                dir,
                &Extent1d::from_min_max(0., len),
                &BoundedLineOptions {
                    scale: 1.,
                    dim: 3,
                    ..Default::default()
                },
            ))
        };
        let up = Vec3::new(0., 1., 0.);
        // Misses inside `source`'s control-point box `[0, 6] x [-1, 2]` so certified
        // hull-box culling leaves them to the global solve and exercises cache reuse.
        let near_miss = |x: f64| line(Vec3::new(x, 1.9, 0.), Vec3::new(1., 0., 0.), 0.5);
        // A disjoint edge outside `source`'s hull box is culled without building a cache.
        let far = line(Vec3::new(-10., 20., 0.), Vec3::new(1., 0., 0.), 1.);
        // misses and crossings in turn: reuse after misses, a rebuild after each hit
        let targets = vec![
            far,
            near_miss(0.5),
            line(Vec3::new(1., -5., 0.), up, 10.),
            near_miss(2.0),
            near_miss(3.5),
            line(Vec3::new(2.5, -5., 0.), up, 10.),
            line(Vec3::new(4., -5., 0.), up, 10.),
            near_miss(4.5),
        ];
        let geometry = Edges { source, targets };
        let cc = CurveClassification::with_curve_interval(
            &k,
            E::Source,
            Extent1d::from_min_max(0., 1.),
            1e-6,
        );
        let source_zone = src_zone_tol_3d_of(&k, Some(&cc));
        let working = &geometry.source;
        let mut kept = None;
        let mut kept_support = OnceCell::new();
        let (mut hits, mut reused) = (0, 0);
        for (i, target) in geometry.targets.iter().enumerate() {
            let interval = target.natural_interval();
            let edge = BoundaryEdge {
                edge: E::Edge(i),
                curve: E::Target(i),
                interval,
                face_gap: None,
                zone_tol_3d: 1e-6,
                seam: None,
            };
            let solve = |cache: &mut Option<CurveCache<Side>>, support: &mut OnceCell<_>| {
                cc.edge_solutions(
                    &k,
                    &geometry,
                    working,
                    E::Source,
                    source_zone,
                    &edge,
                    IntersectEdgesOptions::default(),
                    cache,
                    support,
                    &mut OnceCell::new(),
                )
                .unwrap()
            };
            let fresh = solve(&mut None, &mut OnceCell::new());
            if kept.is_some() {
                reused += 1;
            }
            let with_kept = solve(&mut kept, &mut kept_support);
            if i == 0 {
                assert!(kept.is_none(), "disjoint edge must not build source cache");
            } else {
                assert!(kept.is_some(), "edge {i} inside hull should build cache");
            }
            assert_eq!(format!("{with_kept:?}"), format!("{fresh:?}"), "edge {i}");
            if !with_kept.0.is_empty() {
                hits += 1;
                kept = None;
                kept_support = OnceCell::new();
            }
        }
        assert_eq!(hits, 3);
        assert!(reused >= 3);
    }

    /// A circle of radius 10 resting on a line touches it at one point. The range the solve
    /// reports around the touch, where the two are within tolerance, becomes that point; a
    /// range along a parallel line as near as the tolerance allows, or around a line
    /// crossing it at a small angle, stays a range.
    #[test]
    fn a_tangential_touch_is_the_point_of_closest_approach() {
        use crate::curve::ellipse::Ellipse;
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::math::det;
        let k = Kernel::default();
        let frame = Axis2Placement::new(
            Vec3::new(0., 10., 0.),
            Vec3::new(0., 1., 0.),
            Vec3::new(-1., 0., 0.),
        );
        let Ok(circle) = Ellipse::create_canonical_circle(&k, &frame, 10., None, None) else {
            panic!("a circle of radius 10");
        };
        let circle = Curve::from(circle);
        // The line from `a` along the unit `dir`, its parameter the distance from `a`.
        let line = |a: Vec3, dir: Vec3, length: f64| {
            Curve::from(Line::bounded(
                a,
                dir,
                &Extent1d::from_min_max(0., length),
                &BoundedLineOptions {
                    scale: 1.,
                    dim: 3,
                    ..Default::default()
                },
            ))
        };
        let range = |t: [f64; 2], u: [f64; 2]| {
            let mut s = Solution::<H>::new();
            s.solution_type = SolutionType::RangeOfValues;
            s.num_variables = 2;
            s.start.parameters[0] = t[0];
            s.start.parameters[1] = u[0];
            s.end.parameters[0] = t[1];
            s.end.parameters[1] = u[1];
            s
        };
        // The circle touches y = 0 at (0, 0, 0). The point at angle a from there is
        // (10 sin a, 10 (1 - cos a)): 2.0e-5 above the line at a = 0.002, 5.0e-6 at
        // a = -0.001. Its circle parameter is found by an exact drop, whatever the
        // circle's parameterisation.
        let tangent = line(Vec3::new(-5., 0., 0.), Vec3::new(1., 0., 0.), 10.);
        let span = Extent1d::from_min_max(0., 10.);
        let on_circle = |a: f64| {
            let p = Vec3::new(10. * det::sin(a), 10. * (1. - det::cos(a)), 0.);
            let dropped = circle
                .drop_point(
                    &k,
                    &circle.natural_interval(),
                    p,
                    None,
                    1e-12,
                    None,
                    SolverOperation::Minimize,
                )
                .unwrap();
            assert!(dropped.success);
            dropped.parameter
        };
        let (a, b) = (-0.001_f64, 0.002_f64);
        let mut s = range(
            [on_circle(a), on_circle(b)],
            [5. + 10. * det::sin(a), 5. + 10. * det::sin(b)],
        );
        collapse_tangent_touch(&k, &circle, &tangent, &span, 4e-5, &mut s).unwrap();
        assert_eq!(s.solution_type, SolutionType::SingleValue);
        let (t, u) = (s.start.parameters[0], s.start.parameters[1]);
        let touch = circle.evaluate_point(&k, t).unwrap();
        assert!(touch.length() < 1e-4, "touch at {touch:?}");
        assert!((u - 5.).abs() < 1e-4, "line parameter {u}");
        let gap = circle
            .evaluate_point(&k, t)
            .unwrap()
            .distance(tangent.evaluate_point(&k, u).unwrap());
        assert!(gap < 1e-9, "gap {gap}");
        // Two parallel lines 3e-5 apart overlap within the tolerance: no touch.
        let near = line(Vec3::new(-5., 3e-5, 0.), Vec3::new(1., 0., 0.), 10.);
        let mut s = range([2., 8.], [2., 8.]);
        let before = s;
        collapse_tangent_touch(&k, &near, &tangent, &span, 4e-5, &mut s).unwrap();
        assert_eq!(s, before);
        // A line crossing it at a small angle, 3e-5 off at the range's ends: it meets the
        // line, but crossing, not touching.
        let slope = 1e-5_f64;
        let length = 10. * (1. + slope * slope).sqrt();
        let crossing = line(
            Vec3::new(-5., -5. * slope, 0.),
            Vec3::new(10., 10. * slope, 0.) * (1. / length),
            length,
        );
        let mut s = range([2. * length / 10., 8. * length / 10.], [2., 8.]);
        let before = s;
        collapse_tangent_touch(&k, &crossing, &tangent, &span, 4e-5, &mut s).unwrap();
        assert_eq!(s, before);
        // A line just above the touch, at height h, cuts the circle twice, at
        // x = +-sqrt(20 h) (the circle's height there is x^2 / 20, to first order): two
        // crossings, not a touch, though the curves stay within the tolerance over the
        // whole range. The range runs to where the circle is 4e-5 above the line, at angle
        // a with 10 (1 - cos a) = h + 4e-5 either side. Between the crossings the line
        // cuts a lens of depth h, above the floor of a touch (4e-7) for every h here.
        for h in [5e-7_f64, 1e-6, 2e-6, 5e-6, 1e-5, 2e-5, 3.5e-5] {
            let secant = line(Vec3::new(-5., h, 0.), Vec3::new(1., 0., 0.), 10.);
            let a = det::acos(1. - (h + 4e-5) / 10.);
            let mut s = range(
                [on_circle(-a), on_circle(a)],
                [5. - 10. * det::sin(a), 5. + 10. * det::sin(a)],
            );
            let before = s;
            collapse_tangent_touch(&k, &circle, &secant, &span, 4e-5, &mut s).unwrap();
            assert_eq!(s, before, "a secant at height {h} collapsed to a point");
        }
        // Below the floor the lens is no deeper than a touch's own gap may be: the curves
        // stay within 2e-7 of each other between the crossings, and the range is a touch.
        let h = 2e-7_f64;
        let shallow = line(Vec3::new(-5., h, 0.), Vec3::new(1., 0., 0.), 10.);
        let a = det::acos(1. - (h + 4e-5) / 10.);
        let mut s = range(
            [on_circle(-a), on_circle(a)],
            [5. - 10. * det::sin(a), 5. + 10. * det::sin(a)],
        );
        collapse_tangent_touch(&k, &circle, &shallow, &span, 4e-5, &mut s).unwrap();
        assert_eq!(s.solution_type, SolutionType::SingleValue);
    }

    /// #32800: when a curve's whole-curve reach is unbounded (e.g. a Viviani curve near-tangent
    /// at the equator), `edge_solutions` on a sphere's seam edge must still localize the crossing
    /// reach at `on_seam` so a curve passing `2e-5` past an orthogonal sphere pole does not
    /// register a spurious seam-edge contact, while a curve passing within `1e-5` does.
    #[test]
    fn seam_edge_solutions_localize_crossing_reach_near_sphere_pole() {
        use crate::intersect::curve_class::ClassificationInit;
        use crate::math::Point3;
        use crate::primitive::api_primitives::{create_cylinder, create_sphere};
        use crate::topology::{Brep, EdgeId, FaceId};

        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
        enum TestObj {
            Curve,
            EdgeCurve,
            SphereFace,
            CylFace,
            SeamEdge,
        }

        impl ClassObject for TestObj {
            fn class_kind(&self) -> ClassObjectKind {
                match self {
                    Self::Curve | Self::EdgeCurve => ClassObjectKind::Curve,
                    Self::SphereFace | Self::CylFace => ClassObjectKind::Face,
                    Self::SeamEdge => ClassObjectKind::Edge,
                }
            }
        }

        struct TwoBodyGeom<'a> {
            sphere: &'a Brep,
            sphere_face: FaceId,
            seam_edge: EdgeId,
            cyl: &'a Brep,
            cyl_face: FaceId,
            source: &'a Curve,
        }

        impl ClassGeometry<TestObj> for TwoBodyGeom<'_> {
            fn curve(&self, handle: TestObj) -> Option<&Curve> {
                match handle {
                    TestObj::Curve => Some(self.source),
                    TestObj::EdgeCurve => self.sphere.edge(self.seam_edge).ok()?.curve.as_ref(),
                    _ => None,
                }
            }
            fn surface(&self, _handle: TestObj) -> Option<&Surface> {
                None
            }
            fn volume(&self, _handle: TestObj) -> Option<&Volume> {
                None
            }
            fn point(&self, _handle: TestObj) -> Option<Point3> {
                None
            }
            fn topology_entity(&self, handle: TestObj) -> Option<(&Brep, EntityRef)> {
                match handle {
                    TestObj::SphereFace => Some((self.sphere, EntityRef::Face(self.sphere_face))),
                    TestObj::CylFace => Some((self.cyl, EntityRef::Face(self.cyl_face))),
                    TestObj::SeamEdge => Some((self.sphere, EntityRef::Edge(self.seam_edge))),
                    _ => None,
                }
            }
            fn topology_handle(&self, _entity: EntityRef) -> Option<TestObj> {
                None
            }
        }

        let mut k = Kernel::default();
        let sphere = create_sphere(&mut k, Point3::ZERO, 10_000.0).unwrap();
        let sphere_face = sphere.faces().ids().next().unwrap();
        let seam_edge = sphere.edges().ids().next().unwrap();
        let cyl = create_cylinder(
            &mut k,
            Point3::new(4999.99998, 0.0, -15_000.0),
            5000.0,
            30_000.0,
        )
        .unwrap();
        let cyl_face = cyl
            .faces()
            .ids()
            .find(|&f| {
                !matches!(
                    cyl.face(f).unwrap().surface.as_ref().map(Surface::kind),
                    Some(crate::surface::surface::p2::SurfaceKind::Plane(_))
                )
            })
            .unwrap();
        let edge_ivl = sphere.edge(seam_edge).unwrap().interval;
        let edge_zone = sphere.edge(seam_edge).unwrap().tolerance;
        let boundary_edge = BoundaryEdge {
            edge: TestObj::SeamEdge,
            curve: TestObj::EdgeCurve,
            interval: edge_ivl,
            zone_tol_3d: edge_zone,
            face_gap: None,
            seam: Some([None, None]),
        };

        for (x_off, expect_hit) in [(-2.0e-5_f64, false), (-5.0e-6_f64, true)] {
            let source = Curve::from(Line::from_points(
                Point3::new(x_off, -1.0, -10_000.0),
                Point3::new(x_off, 1.0, -10_000.0),
                3,
            ));
            let geom = TwoBodyGeom {
                sphere: &sphere,
                sphere_face,
                seam_edge,
                cyl: &cyl,
                cyl_face,
                source: &source,
            };
            let init = ClassificationInit {
                curve: Some(TestObj::Curve),
                interval: source.natural_interval(),
                uv_curve: None,
                src_zone_tol_3d: 1.0e-5,
                opt_data_size: 0,
                is_curve_owned: false,
                is_curve_current: true,
                surface1: None,
                surface2: None,
                uv_curve2: None,
                ti: None,
            };
            let mut cc = CurveClassification::with_curve(&k, &init).unwrap();
            cc.set_face(Some(TestObj::SphereFace));
            cc.set_tangency_partner(Some(TestObj::CylFace));
            cc.set_source_reach(SourceReach::Unbounded);

            let mut cache = None;
            let mut support = OnceCell::new();
            let mut hull = OnceCell::new();
            let (sols, _) = cc
                .edge_solutions(
                    &k,
                    &geom,
                    &source,
                    TestObj::Curve,
                    1.0e-5,
                    &boundary_edge,
                    IntersectEdgesOptions::default(),
                    &mut cache,
                    &mut support,
                    &mut hull,
                )
                .unwrap();
            assert_eq!(
                !sols.is_empty(),
                expect_hit,
                "x_off={x_off}: expected hit={expect_hit}, got {} solution(s)",
                sols.len()
            );
        }
    }

    #[test]
    fn uv_hull_and_apart_pruning_handle_rational_arcs_boundaries_and_non_finite() {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::{CPoint, NOZ};

        let k = Kernel::default();
        let iso = Curve::from(
            BSplineCurve::create_line_segment(
                2,
                Point3::new(0.5, 0.0, 0.0),
                Point3::new(0.5, 10.0, 0.0),
            )
            .unwrap(),
        );
        let iso_ivl = iso.natural_interval();

        // Rational degree-2 2D quarter-circle arc with `NOZ = f64::MAX` in z and weight < 1:
        // `uv_hull` must succeed without overflowing `NOZ / w`.
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let arc_nl = NlCurve::new(
            vec![
                CPoint::new(5.0, 2.0, NOZ, 1.0),
                CPoint::new(5.0 * w, 3.0 * w, NOZ, w),
                CPoint::new(4.0, 3.0, NOZ, 1.0),
            ],
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let arc = Curve::from(BSplineCurve::from_nurb(arc_nl, 2, false));
        let arc_ivl = arc.natural_interval();
        assert_eq!(uv_hull(&k, &arc, &arc_ivl), Some([4.0, 2.0, 5.0, 3.0]));
        assert!(uv_hulls_apart(&k, &iso, &iso_ivl, &arc, &arc_ivl, 1e-4));
        assert!(!uv_hulls_apart(&k, &iso, &iso_ivl, &arc, &arc_ivl, 3.5));

        // Near-boundary point and non-finite / negative / huge tolerances never falsely prune.
        assert!(uv_far_from_curve(
            &k,
            &iso,
            &iso_ivl,
            Point3::new(2.0, 5.0, 0.0),
            1e-4
        ));
        assert!(!uv_far_from_curve(
            &k,
            &iso,
            &iso_ivl,
            Point3::new(0.5 + 1e-4, 5.0, 0.0),
            1e-4
        ));
        for bad_tol in [-1.0, f64::NAN, f64::INFINITY, 1e200] {
            assert!(!uv_far_from_curve(
                &k,
                &iso,
                &iso_ivl,
                Point3::new(100.0, 5.0, 0.0),
                bad_tol
            ));
            assert!(!uv_hulls_apart(&k, &iso, &iso_ivl, &arc, &arc_ivl, bad_tol));
        }
        assert!(!uv_far_from_curve(
            &k,
            &iso,
            &iso_ivl,
            Point3::new(f64::NAN, 5.0, 0.0),
            1e-4
        ));
        // Uninitialized / inverted interval (`Extent1d::new()`) returns None -> conservative false.
        let empty = Extent1d::new();
        assert_eq!(uv_hull(&k, &iso, &empty), None);
        assert!(!uv_far_from_curve(
            &k,
            &iso,
            &empty,
            Point3::new(100.0, 5.0, 0.0),
            1e-4
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
