
    use super::*;
    use crate::geom::extent3d::Extent3d;

    #[test]
    fn plane_boundary_planes() {
        use crate::surface::plane::Plane;
        let k = Kernel::default();
        let dom = Extent2d::from_bounds(0.0, 0.0, 10.0, 6.0);
        let surface = Surface::from(Plane::new(
            Vec3::new(-5.0, -3.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &dom,
        ));
        let mut bp = PatchBoundaryBoundingPlanes::new(dom);
        // the iso curve of a plane is its SmLine
        let c = bp.create_boundary_curve_for_index(&k, &surface, 0).unwrap();
        assert!(matches!(c.kind(), CurveKind::Line(_)));
        bp.compute_bounding_planes(&k, &surface).unwrap();
    }

    #[test]
    fn cull_keeps_first_and_last() {
        let mut a = vec![0.0, 1.0, 2.0, 3.0, 4.0];
        cull_array(&mut a);
        assert_eq!(a, vec![0.0, 2.0, 4.0]);
        let mut b = vec![0.0, 1.0, 2.0, 3.0];
        cull_array(&mut b);
        assert_eq!(b, vec![0.0, 2.0, 3.0]);
        let mut c: Vec<f64> = vec![];
        cull_array(&mut c);
        assert_eq!(c, vec![0.0]);
        let mut d = vec![5.0];
        cull_array(&mut d);
        assert_eq!(d, vec![5.0]);
    }

    #[test]
    fn plane_from_points() {
        let p = compute_plane_from_3_points(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            1e-4,
        )
        .unwrap();
        assert!(p.plane_exists && !p.collinear);
        let n = p.normal.unwrap();
        assert!((n.z.abs() - 1.0).abs() < 1e-12);
        let c = compute_plane_from_3_points(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            1e-4,
        )
        .unwrap();
        assert!(c.collinear && !c.plane_exists);
    }

    #[test]
    fn alt_cache_matching() {
        let key = AltCacheKey {
            vec: Some(Vec3::new(1.0, 2.0, 3.0)),
            long: Some(7),
            ..AltCacheKey::default()
        };
        let c = AltSrfCache::new(None, None, AltSrfCacheType::Silhouette, 0.1, 0.2, &key);
        assert!(c.match_cache(AltSrfCacheType::Silhouette, 0.1, 0.2, &key));
        assert!(c.match_cache(
            AltSrfCacheType::Silhouette,
            0.1,
            0.2,
            &AltCacheKey::default()
        ));
        assert!(!c.match_cache(AltSrfCacheType::TrimmedSilhouette, 0.1, 0.2, &key));
        let other = AltCacheKey {
            long: Some(8),
            ..key
        };
        assert!(!c.match_cache(AltSrfCacheType::Silhouette, 0.1, 0.2, &other));
        assert!(c.copy_of_curves(true, false).is_err());
        assert!(c.copy_of_curves(false, false).is_ok());
    }

    /// One `PoleMemo` reused over many sub-domains gives the Bezier approximations
    /// of the lazy singularity test, on a surface with a pole (a degenerate v-min
    /// side) and without one.
    #[test]
    fn pole_memo_matches_lazy_singularity_test() {
        use crate::nurbs::math::CPoint;
        use crate::nurbs::nurbs_srf::allocate_nurb_surface;
        let k = Kernel::default();
        let net = |pole: bool| {
            (0..3_i32)
                .map(|i| {
                    (0..3_i32)
                        .map(|j| {
                            let (x, y) = if pole && j == 0 {
                                (0.0, 0.0)
                            } else {
                                (f64::from(i) - 1.0, f64::from(j))
                            };
                            CPoint::new(x, y, 0.1 * f64::from(i * j), NOW)
                        })
                        .collect()
                })
                .collect()
        };
        for pole in [true, false] {
            let knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
            let nurb = NurbSurface::new(net(pole), 2, 2, knots.clone(), knots).unwrap();
            let surface = Surface::from(BSplineSurface::from_nurb(nurb, false));
            let mut memo = PoleMemo::default();
            for (u0, v0, u1, v1) in [
                (0.0, 0.0, 1.0, 1.0),
                (0.0, 0.0, 0.5, 0.5),
                (0.5, 0.0, 1.0, 0.25),
                (0.25, 0.5, 0.75, 1.0),
                (0.0, 0.75, 0.125, 1.0),
            ] {
                let dom = Extent2d::from_bounds(u0, v0, u1, v1);
                let mut lazy = allocate_nurb_surface(3, 3, 3, 3, 7, 7).unwrap();
                let mut memoised = allocate_nurb_surface(3, 3, 3, 3, 7, 7).unwrap();
                let r1 = compute_bezier_approximation(&k, &surface, &dom, &mut lazy);
                let r2 = compute_bezier_approximation_memo(
                    &k,
                    &surface,
                    &dom,
                    &mut memoised,
                    Some(&mut memo),
                );
                assert_eq!(format!("{r1:?}"), format!("{r2:?}"));
                assert_eq!(format!("{lazy:?}"), format!("{memoised:?}"));
            }
            assert!(matches!(memo, PoleMemo::Poles(sides, _) if (sides != SS_NONE) == pole));
        }
    }

    fn bilinear_cache() -> SurfaceCache<i64> {
        use crate::nurbs::math::CPoint;
        let net = vec![
            vec![
                CPoint::new(0.0, 0.0, 0.0, NOW),
                CPoint::new(0.0, 1.0, 0.0, NOW),
            ],
            vec![
                CPoint::new(1.0, 0.0, 0.0, NOW),
                CPoint::new(1.0, 1.0, 0.0, NOW),
            ],
        ];
        let nurb = NurbSurface::new(
            net,
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .unwrap();
        let surface = Surface::from(BSplineSurface::from_nurb(nurb, false));
        let d = surface.natural_uv_domain_if_built();
        let mut c = SurfaceCache::new(surface, d, SurfaceCacheOptions::default());
        c.set_surface_handle(Some(-1));
        c
    }

    /// A 2x2 grid of first generation patches combined into a tree.
    #[test]
    fn tree_top_and_classification() {
        let mut c = bilinear_cache();
        let mut tree: Tree<i64> = Tree::new(Some(crate::geom::tree::TreeOwner::SurfaceCache));
        let mut first = Vec::new();
        for (k, (u, v)) in [(0.0, 0.0), (0.0, 0.5), (0.5, 0.0), (0.5, 0.5)]
            .into_iter()
            .enumerate()
        {
            let id = tree.add_node(TreeNode {
                parent: None,
                child1: None,
                child2: None,
                bbox: Extent3d::from_bounds(u, v, 0.0, u + 0.5, v + 0.5, 0.0),
                aux_type: AuxDataType::BezierSurface,
                data: NodeData::Surface(SurfaceAux {
                    split_dir: SplitDir::Unknown,
                    is_marked: k == 0,
                    node_class: if k == 0 {
                        NodeClass::Inside
                    } else {
                        NodeClass::Unknown
                    },
                    face: (k == 0).then_some(4),
                    surface: Some(-1),
                    slot: Some(k),
                }),
                geom_type: NodeGeomType::Default,
            });
            c.patches_mut().push(BezierPatch {
                aux: BezierAux2d {
                    uv_domain: Extent2d::from_bounds(u, v, u + 0.5, v + 0.5),
                    owning_tree_node: Some(id),
                    ..BezierAux2d::default()
                },
                ..BezierPatch::default()
            });
            first.push(id);
        }
        c.set_tree(Some(tree));
        c.build_tree_top(&first, 2, 2).unwrap();
        let t = c.tree().unwrap();
        assert_eq!(t.nodes().len(), 7);
        let top = t.top_node().unwrap();
        assert_eq!(
            c.aux(top).unwrap().uv_domain,
            Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0)
        );
        assert_eq!(t.owner_object().unwrap(), Some(-1));
        // the top's surface is null: no shape anywhere
        assert!(c.first_bezier_patch(first[0]).unwrap().is_none());

        // every unknown leaf is reached from the inside one
        let k = Kernel::default();
        c.mark_face_containment(&k).unwrap();
        for id in &first {
            match c.tree().unwrap().node(*id).unwrap().data {
                NodeData::Surface(a) => {
                    assert_eq!(a.node_class, NodeClass::Inside);
                    assert_eq!(a.face, Some(4));
                    assert!(a.is_marked);
                }
                _ => panic!("no data"),
            }
        }
        assert_eq!(
            c.patch_at(1, 1, 2, 2).unwrap().aux.owning_tree_node,
            Some(first[3])
        );
        assert!(c.patch_at(2, 0, 2, 2).is_err());
    }

    /// A solve's modes override the cache's for its point test without changing the
    /// cache's stored flags; `None` is the cache's own.
    #[test]
    fn solve_modes_override_the_point_test_and_leave_the_flags() {
        let mut c = bilinear_cache();
        c.point_test_enabled = true;
        let built = c.solve_modes();
        assert_eq!(
            built,
            SolveModes {
                point_test_enabled: true,
                process_boundary_curves: c.process_boundary_curves(),
            }
        );
        let off = SolveModes {
            point_test_enabled: false,
            ..built
        };
        let outside = Point2::new(5.0, 5.0);
        assert!(!c.point_test(outside).unwrap());
        assert!(c.point_test_under(off, outside).unwrap());
        let k = Kernel::default();
        assert!(
            c.point_test_with_under(&k, off, outside, None, None)
                .unwrap()
                .0
        );
        assert!(!c.point_test_with(&k, outside, None, None).unwrap().0);
        assert_eq!(SolveModes::of(&c, Some(off)), off);
        assert_eq!(SolveModes::of(&c, None), built);
        assert_eq!(c.solve_modes(), built);
        assert!(c.point_test_enabled);
    }

    #[test]
    fn base_class_queries() {
        let mut c = bilinear_cache();
        assert!(c.point_test(Point2::new(5.0, 5.0)).unwrap());
        c.point_test_enabled = true;
        assert!(!c.point_test(Point2::new(5.0, 5.0)).unwrap());
        assert!(c.point_classify(Point2::new(0.5, 0.5), 0.0).is_err());
        assert_eq!(c.face().unwrap(), None);
        assert!(c.is_kind_of(TYPE) && c.is_kind_of(object::OBJECT_TYPE) && !c.is_kind_of(15001));
        let k = Kernel::default();
        let d = c.uv_domain();
        // a reader keeps the curves it makes; the cache it reads keeps none
        let mut reader = CacheReader::in_place_of_a_copy(&c).unwrap().unwrap();
        let read = reader.iso_boundary_curves(&k, &d, 0.001).unwrap();
        assert!(read.cached && c.iso_boundary_curves.is_none());
        let copy = reader.map_handles(Ok).unwrap();
        assert!(copy.iso_boundary_curves.is_some());
        let first = c.iso_boundary_curves(&k, &d, 0.001).unwrap();
        assert!(first.cached);
        assert_eq!(format!("{:?}", first.curves), format!("{:?}", read.curves));
        assert_eq!(copy.iso_curve_tolerance(), c.iso_curve_tolerance());
        let again = c.iso_boundary_curves(&k, &d, 0.01).unwrap();
        assert!(again.cached);
        let finer = c.iso_boundary_curves(&k, &d, 0.0001).unwrap();
        assert!(!finer.cached);
        assert_eq!(c.iso_curve_tolerance(), 0.0001);
    }

    #[test]
    fn iso_boundary_curves_forward_approximation_tolerance() {
        use crate::nurbs::math::CPoint;
        use crate::surface::offset_surface::OffsetSurface;

        let k = Kernel::default();
        let net = (0..3_i32)
            .map(|i| {
                (0..3_i32)
                    .map(|j| {
                        CPoint::new(
                            f64::from(i),
                            f64::from(j),
                            0.5 * f64::from(i * i)
                                + 0.3 * f64::from(j * j)
                                + 0.2 * f64::from(i * j),
                            NOW,
                        )
                    })
                    .collect()
            })
            .collect();
        let knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let nurb = NurbSurface::new(net, 2, 2, knots.clone(), knots).unwrap();
        let base = Surface::from(BSplineSurface::from_nurb(nurb, false));
        // An offset uses the approximating base implementation, not the exact
        // B-spline or plane iso-curve overrides.
        let surface = Surface::from(
            OffsetSurface::new(&k, 0.4, base, true, crate::geom::extent2d::SS_NONE).unwrap(),
        );
        let domain = Extent2d::from_bounds(0.1, 0.15, 0.85, 0.9);
        let boundaries = [
            (SurfParamType::U, domain.min().x),
            (SurfParamType::V, domain.min().y),
            (SurfParamType::U, domain.max().x),
            (SurfParamType::V, domain.max().y),
        ];
        let curve_data = |curve: &Curve| {
            let spline = bspline_curve_of(curve).unwrap();
            (
                spline.control_points().unwrap().to_vec(),
                spline.knots(None).unwrap(),
            )
        };
        let direct = |tol| {
            boundaries.map(|(param, iso)| {
                let curve = surface
                    .create_iso_parametric_curve(&k, param, iso, tol, Some(&domain), false)
                    .unwrap()
                    .curve;
                curve_data(&curve)
            })
        };
        let automatic = direct(0.0);
        let tight = direct(1e-9);
        let loose = direct(1e-5);
        for i in 0..4 {
            assert_ne!(tight[i], loose[i], "boundary {i} must depend on tolerance");
            assert_ne!(
                tight[i], automatic[i],
                "tight boundary {i} must differ from default"
            );
            assert_ne!(
                loose[i], automatic[i],
                "loose boundary {i} must differ from default"
            );
        }
        for (tol, expected) in [(1e-9, tight), (1e-5, loose)] {
            // Fresh caches prevent reuse of a tighter curve for a looser request.
            let mut cache =
                SurfaceCache::<u32>::new(surface.clone(), domain, SurfaceCacheOptions::default());
            // (evaluating an offset surface can change it: it is not read in place)
            assert!(CacheReader::in_place_of_a_copy(&cache).unwrap().is_none());
            let actual = cache.iso_boundary_curves(&k, &domain, tol).unwrap();
            for (i, curve) in actual.curves.iter().enumerate() {
                assert_eq!(
                    curve_data(curve),
                    expected[i],
                    "boundary {i}, tolerance {tol}"
                );
            }
        }
    }

    #[test]
    fn size_tolerances() {
        let s = SurfaceCache::<u32>::size_tolerances_from_corners(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(2.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        assert_eq!(s.max_side_length_3d, Vec2::new(2.0, 1.0));
        assert_eq!(s.aspect_ratio, Vec2::new(2.0, 0.5));
        let o = Vec3::new(0.0, 0.0, 0.0);
        let z = SurfaceCache::<u32>::size_tolerances_from_corners(o, o, o, o);
        assert_eq!(z.aspect_ratio, Vec2::new(0.5, 0.5));
    }

    /// A node box of an offset surface with basis guesses (the polar box chain of
    /// `BuildPolarBox` passes the parent's box) runs `SmOffsetSurface::
    /// CalculateBoundingBox`, which hands the guesses to its base surface: the polar
    /// box is the base's, computed with the same guess.
    #[test]
    fn offset_node_boxes_pass_the_basis_guesses_to_the_base() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::nurbs::b_spline_surface::BoundingBoxRequest;
        use crate::surface::offset_surface::OffsetSurface;
        use crate::surface::torus::{Torus, TorusOptions};
        let k = Kernel::default();
        let torus = Torus::create_canonical(
            &k,
            &Axis2Placement::IDENTITY,
            3.0,
            1.0,
            TorusOptions::default(),
            None,
        )
        .unwrap();
        let base = Surface::from(torus);
        let natural = base.natural_uv_domain_with_nurb(&k).unwrap();
        let sub = |a: f64, b: f64, c: f64, d: f64| {
            Extent2d::from_points(natural.evaluate(a, b), natural.evaluate(c, d))
        };
        let wide = sub(0.1, 0.1, 0.6, 0.6);
        let node = sub(0.2, 0.25, 0.35, 0.4);
        let guess = base
            .calculate_bounding_box(&k, &wide, [false, false, true], true)
            .unwrap()
            .polar_box
            .unwrap();
        let offset = Surface::from(
            OffsetSurface::new(&k, 0.5, base.clone(), true, crate::geom::extent2d::SS_NONE)
                .unwrap(),
        );
        let req = BoundingBoxRequest {
            normal: false,
            pseudo: false,
            polar: true,
            pseudo_guess: None,
            polar_guess: Some(&guess),
            expand_by_zone_tol: true,
            expand_tolerance: None,
        };
        let boxes = calculate_bounding_box(&k, &offset, &node, &req).unwrap();
        let from_base = base
            .calculate_bounding_box_with_guesses(
                &k,
                &node,
                [true, true, true],
                true,
                None,
                Some(&guess),
            )
            .unwrap();
        assert_eq!(boxes.polar, from_base.polar_box);
    }

    fn make_wr42_cache() -> SurfaceCache<u32> {
        use crate::nurbs::b_spline_curve::KnotType;
        use crate::nurbs::b_spline_surface::p1::{BSplineSurfaceForm, CanonicalSurfaceData};
        let pts: Vec<Point3> = (0..10)
            .map(|k| Point3::new(f64::from(k / 5), f64::from(k % 5), 0.0))
            .collect();
        let data = CanonicalSurfaceData {
            u_degree: 1,
            v_degree: 1,
            control_points: &pts,
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &[2, 2],
            v_multiplicities: &[2, 1, 1, 1, 2],
            u_knots: &[0.0, 1.0],
            v_knots: &[0.0, 1.0, 2.0, 3.0, 4.0],
            knot_type: KnotType::PiecewiseBezierKnots,
            weights: None,
            uv_domain: None,
        };
        let bss = BSplineSurface::create_canonical(&data).unwrap();
        let surface = Surface::from(bss);
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 4.0);
        let mut cache = SurfaceCache::<u32>::new(surface, domain, SurfaceCacheOptions::default());
        // U continuities: boundary knots at 0.0 and 1.0
        let u_conts = vec![ContinuityType::CInfinity, ContinuityType::CInfinity];
        // V continuities: knots at 0.0 (boundary), 1.0 (internal, C1), 2.0 (internal, C1), 3.0 (last internal, C0), 4.0 (boundary)
        let v_conts = vec![
            ContinuityType::CInfinity,
            ContinuityType::C1,
            ContinuityType::C1,
            ContinuityType::C0,
            ContinuityType::CInfinity,
        ];
        cache.set_continuities(u_conts, v_conts);
        cache
    }

    #[test]
    fn wr42_surface_continuity_checks_the_last_v_knot() {
        let cache = make_wr42_cache();
        let domain = Extent2d::from_bounds(0.0, 0.0, 1.0, 4.0);

        // Every internal knot is checked, the last V one (3.0, C0) included.
        assert_eq!(
            cache.surface_continuity(&domain).unwrap(),
            ContinuityType::C0
        );
    }

    #[test]
    fn wr42_surface_continuity_subdomain_filtering() {
        let cache = make_wr42_cache();

        // Subdomain [0.0, 1.0] x [0.0, 2.5] excludes knot 3.0: only knots 1.0 and 2.0 (C1).
        let sub_early = Extent2d::from_bounds(0.0, 0.0, 1.0, 2.5);
        assert_eq!(
            cache.surface_continuity(&sub_early).unwrap(),
            ContinuityType::C1
        );

        // Subdomain [0.0, 1.0] x [2.5, 4.0] includes only knot 3.0 (C0).
        let sub_late = Extent2d::from_bounds(0.0, 2.5, 1.0, 4.0);
        assert_eq!(
            cache.surface_continuity(&sub_late).unwrap(),
            ContinuityType::C0
        );
    }

    /// The surface cache's failures keep the operation, status and entity of the bare
    /// `Upstream` statuses they replace, with the class of their named cause (a sample).
    #[test]
    fn typed_surface_failures_keep_their_upstream_answers() {
        use crate::error::surface::SurfaceFailure;
        use crate::error::ErrorKind;
        let samples: [(&'static str, SurfaceFailure, i32, ErrorKind); 3] = [
            (
                OP_CLASSIFY,
                SurfaceFailure::UnsupportedCacheKind,
                crate::error::SM_ERR,
                ErrorKind::Unsupported,
            ),
            (
                OP_PLANES,
                SurfaceFailure::SurfaceNotBSplineKind,
                SM_ERR_NULL_POINTER,
                ErrorKind::Unsupported,
            ),
            (
                OP_IMPLANT_EU,
                SurfaceFailure::UnsupportedCacheKind,
                crate::error::SM_ERR,
                ErrorKind::Unsupported,
            ),
        ];
        for (operation, failure, code, kind) in samples {
            let typed = SolidError::surface(operation, failure);
            let before = SolidError::Upstream {
                operation,
                code,
                entity: None,
            };
            assert_eq!(typed.sm_status(), before.sm_status(), "{typed:?}");
            assert_eq!(typed.upstream_status(), Some(code), "{typed:?}");
            assert_eq!(typed.kind(), kind, "{typed:?}");
            assert_eq!(typed.operation(), before.operation(), "{typed:?}");
            assert_eq!(typed.entity(), None, "{typed:?}");
            assert_eq!(typed.is_port_failure(), before.is_port_failure());
            assert_eq!(typed.is_status_answer(), before.is_status_answer());
            assert_eq!(typed.surface_failure(), Some(&failure));
        }
    }

    /// The nesting check [`SurfaceCache::mapped_state`] makes in place of the copy
    /// fails exactly when the copy ([`SurfaceCache::map_handles`]) fails, with the same
    /// error, on an offset surface holding a pending extension (one a `&self` evaluation
    /// made), which the copy takes and the check does not walk: the extension is a leaf
    /// at the depth of the offset's base, which both walk. Each nesting level is a
    /// plane whose corner definition owns the next surface.
    #[test]
    fn mapped_state_depth_check_fails_as_the_copy_with_a_pending_extension() {
        use crate::surface::cone::Cone;
        use crate::surface::offset_surface::OffsetSurface;
        use crate::surface::plane::Plane;
        use crate::surface::procedural_blend::corner::{CornerDefinition, EndDefinition};
        use crate::surface::surface::p2::MAX_GEOMETRY_NESTING;

        let k = Kernel::default();
        let mut half = Cone::new_cylinder_bounded(
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            5.0,
            0.0,
            180.0,
            10.0,
            false,
            false,
            false,
        );
        half.make_nurb(&k).unwrap();
        let half = Surface::from(half);
        let d = half.natural_uv_domain_with_nurb(&k).unwrap();
        let beyond = Point2::new(
            d.max().x + 0.1 * (d.max().x - d.min().x),
            0.5 * (d.min().y + d.max().y),
        );
        // the offset at nesting depth `depth`, its base (and extension) one deeper
        let nested = |depth: usize| {
            let mut offset =
                OffsetSurface::new(&k, 4.0, half.clone(), true, crate::geom::extent2d::SS_NONE)
                    .unwrap();
            offset.set_allow_extension(true);
            offset.evaluate_point(&k, beyond).unwrap();
            assert!(offset.extended_base_surface().is_none());
            assert!(offset.with_extended_base_surface(|e| e.is_some()));
            let mut surface = Surface::from(offset);
            for _ in 0..depth {
                let mut outer = Surface::from(Plane::from_normal(Vec3::ZERO, Vec3::Z));
                outer.set_corner_definition(CornerDefinition::End(EndDefinition {
                    support: Box::new(surface),
                    boundary: Vec::new(),
                }));
                surface = outer;
            }
            SurfaceCache::<u32>::new(surface, d, SurfaceCacheOptions::default())
        };
        // the depths on both sides of the bound (where the offset's base crosses it)
        let mut answered = [false; 2];
        for depth in MAX_GEOMETRY_NESTING - 4..=MAX_GEOMETRY_NESTING {
            let cache = nested(depth);
            let read = cache.mapped_state(|o| o);
            let copy = cache.map_handles(Ok).and_then(|c| c.state());
            assert_eq!(format!("{read:?}"), format!("{copy:?}"), "depth {depth}");
            if let Err(e) = &read {
                assert!(matches!(e, SolidError::InvalidInput { .. }), "{e:?}");
            }
            answered[usize::from(read.is_ok())] = true;
        }
        assert_eq!(answered, [true, true]);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
