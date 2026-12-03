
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
        let far = |y: f64| line(Vec3::new(-10., y, 0.), Vec3::new(1., 0., 0.), 1.);
        // misses and crossings in turn: reuse after misses, a rebuild after each hit
        let targets = vec![
            far(20.),
            line(Vec3::new(1., -5., 0.), up, 10.),
            far(30.),
            far(40.),
            line(Vec3::new(2.5, -5., 0.), up, 10.),
            line(Vec3::new(4., -5., 0.), up, 10.),
            far(50.),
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
            let solve = |cache: &mut Option<CurveCache<Side>>| {
                cc.edge_solutions(
                    &k,
                    &geometry,
                    working,
                    E::Source,
                    source_zone,
                    &edge,
                    IntersectEdgesOptions::default(),
                    cache,
                )
                .unwrap()
            };
            let fresh = solve(&mut None);
            if kept.is_some() {
                reused += 1;
            }
            let with_kept = solve(&mut kept);
            assert!(kept.is_some());
            assert_eq!(format!("{with_kept:?}"), format!("{fresh:?}"), "edge {i}");
            if !with_kept.0.is_empty() {
                hits += 1;
                kept = None;
            }
        }
        assert_eq!(hits, 3);
        assert!(reused >= 3);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
