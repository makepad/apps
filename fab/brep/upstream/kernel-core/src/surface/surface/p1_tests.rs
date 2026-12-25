
    use super::*;

    #[test]
    fn cancellation_status_trim_cache_failure_does_not_select_an_untrimmed_cache() {
        assert_eq!(ignored_trim_cache_result(Ok(7)), Ok(Some(7)));
        assert_eq!(
            ignored_trim_cache_result::<()>(Err(SolidError::sm_err("ordinary-cache-error"))),
            Ok(None)
        );
        for error in [
            SolidError::cancelled("trim-cache"),
            SolidError::unported("trim-cache", "unit"),
            SolidError::FaceTrimsUnavailable {
                operation: "trim-cache",
                entity: crate::error::EntityRef::Face(crate::topology::FaceId::from_index(0)),
            },
            SolidError::invalid_input("trim-cache", "invalid topology"),
            SolidError::NotFound {
                operation: "trim-cache",
                entity: crate::error::EntityRef::Face(crate::topology::FaceId::from_index(0)),
            },
        ] {
            assert_eq!(
                ignored_trim_cache_result::<()>(Err(error.clone())),
                Err(error)
            );
        }
    }

    #[test]
    fn cancellation_status_ignored_surface_result_preserves_control_errors() {
        assert_eq!(ignored_surface_result(Ok(7)), Ok(Some(7)));
        assert_eq!(
            ignored_surface_result::<()>(Err(SolidError::sm_err("ordinary-surface-error"))),
            Ok(None)
        );
        for error in [
            SolidError::cancelled("cancelled-callee"),
            SolidError::PreparationRequired {
                operation: "surface-cache",
            },
            SolidError::unported("callee", "unit"),
            SolidError::FaceTrimsUnavailable {
                operation: "face-classification",
                entity: crate::error::EntityRef::Face(crate::topology::FaceId::from_index(0)),
            },
        ] {
            assert_eq!(ignored_surface_result::<()>(Err(error.clone())), Err(error));
        }
    }

    #[test]
    fn issue_2009_unevaluable_surface_is_not_shown_degenerate_or_a_flat_corner() {
        // tangency-labs/smlib 21dcf69 (IsDegeneratePoint, IsDegenerateCurve,
        // IsFlatCorner): a surface that cannot be evaluated is not shown degenerate or
        // flat (upstream reads the unset derivatives).
        let s = Surface::from(BSplineSurface::default());
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let uv = Point2::new(0.0, 0.0);
        let k = Kernel::default();
        assert!(s.evaluate_point(&k, uv).is_err());
        assert!(!base_is_degenerate_point(&k, &s, 1e-6, Some(&dom)).unwrap());
        assert!(!base_is_degenerate_curve(&k, &s, 1.0, Some(&dom), 0.0).unwrap());
        assert!(!s.is_flat_corner(&k, uv, 1.0).unwrap());
    }

    #[test]
    fn issue_2009_unevaluable_surface_is_not_shown_periodic() {
        // tangency-labs/smlib 21dcf69 (IsPeriodic): a surface that cannot be evaluated
        // is not shown periodic (upstream compares the unset samples, which agree).
        let s = Surface::from(BSplineSurface::default());
        let dom = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let k = Kernel::default();
        assert!(!s.is_periodic(&k, &dom, SurfParamType::U).unwrap());
    }

    #[test]
    fn issue_2009_unevaluable_param_direction_is_passed_on() {
        // tangency-labs/smlib 21dcf69 (ComputeParamDirection: SER on the evaluation).
        let s = Surface::from(BSplineSurface::default());
        let uv = Point2::new(0.5, 0.5);
        let k = Kernel::default();
        assert!(s
            .compute_param_direction(&k, uv, Vec3::new(1.0, 0.0, 0.0))
            .is_err());
    }

    /// A bilinear patch over `[0, 1]^2` spanning `(0,0,0)..(2,1,0)` with a twist.
    fn bilinear() -> Surface {
        Surface::from(
            BSplineSurface::create_bilinear_surface(
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(2.0, 0.0, 0.0),
                Point3::new(0.0, 1.0, 0.0),
                Point3::new(2.0, 1.0, 0.5),
            )
            .unwrap(),
        )
    }

    #[test]
    fn approx_eq_compares_spheres_and_tori_by_their_own_operator() {
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::surface::sphere::Sphere;
        use crate::surface::torus::{Torus, TorusOptions};
        let k = &Kernel::default();
        let frame = Axis2Placement::IDENTITY;
        let sphere = |r: f64| Surface::from(Sphere::create_canonical(k, &frame, r).unwrap());
        let torus = |major: f64, minor: f64| {
            Surface::from(
                Torus::create_canonical(k, &frame, major, minor, TorusOptions::default(), None)
                    .unwrap(),
            )
        };
        // distinct objects, so the pointer-identity shortcut does not apply
        assert!(sphere(2.0).approx_eq(k, &sphere(2.0)).unwrap());
        assert!(torus(4.0, 0.5).approx_eq(k, &torus(4.0, 0.5)).unwrap());
        assert!(!sphere(2.0).approx_eq(k, &torus(4.0, 0.5)).unwrap());
        assert!(!torus(4.0, 0.5).approx_eq(k, &sphere(2.0)).unwrap());
        assert!(!sphere(2.0).approx_eq(k, &sphere(3.0)).unwrap());
        assert!(!torus(4.0, 0.5).approx_eq(k, &torus(4.0, 0.75)).unwrap());
    }

    #[test]
    fn map_to_2d_on_curve_uses_the_uv_curve_of_a_curve_on_this_surface() {
        use crate::curve::crv_on_surf::CrvOnSurf;
        let k = &Kernel::default();
        let crv = CrvOnSurf::from_uv_line(
            k,
            Point2::new(0.1, 0.2),
            Point2::new(0.8, 0.6),
            bilinear(),
            None,
            0,
        )
        .unwrap();
        let curve = Curve::from(crv);
        let CurveKind::CrvOnSurf(c) = curve.kind() else {
            panic!("curve on surface")
        };
        let base = c.surface();
        let d = c.uv_curve().evaluate(k, 0.5, 1, true, true).unwrap();
        let uv = Point2::new(d[0].x, d[0].y);
        let dir = Vec2::new(d[1].x, d[1].y);
        let expected = map_to_2d_dir(k, 1e-3, uv, dir, base).unwrap();
        // the curve's own base surface: the UV curve is evaluated
        let got = map_to_2d_on_curve(k, 1e-3, 0.5, &curve, base).unwrap();
        assert_eq!(got, expected);
        // another surface object: the curve's 3D point and tangent are dropped
        let other = bilinear();
        assert!(map_to_2d_on_curve(k, 1e-3, 0.5, &curve, &other).is_ok());
    }

    #[test]
    fn evaluation_wrappers() {
        let k = &Kernel::default();
        let s = bilinear();
        let uv = Point2::new(0.25, 0.5);
        let (p, du, dv) = s.evaluate_1st_derivatives(k, uv, true, true).unwrap();
        let d2 = s.evaluate_2nd_derivatives(k, uv, true, true).unwrap();
        assert_eq!(p, d2[0]);
        assert_eq!(du, d2[1]);
        assert_eq!(dv, d2[2]);
        assert_eq!(s.evaluate_step_point(k, uv).unwrap(), p);
        let step = s.evaluate_step(k, uv, 1, 1, upper_flags(false)).unwrap();
        assert_eq!(at(&step, 1, 0), du);
    }

    /// The caller-held cache overload of `GetDomainWithContinuity` returns the same
    /// domain as the one that builds the cache itself.
    #[test]
    fn domain_with_continuity_from_cache_matches_direct() {
        let k = &Kernel::default();
        let s = bilinear();
        let uv = Point2::new(0.5, 0.5);
        let dir = Vec2::new(1.0, 0.0);
        let cache =
            get_surface_cache::<crate::surface::surface::p4::NoObject>(k, &s, None).unwrap();
        assert_eq!(
            s.domain_with_continuity(k, ContinuityType::G1, uv, dir)
                .unwrap(),
            s.domain_with_continuity_from_cache(k, ContinuityType::G1, uv, dir, &cache)
                .unwrap()
        );
    }

    fn same_points(a: &Surface, b: &Surface) {
        let k = &Kernel::default();
        for uv in [(0.0, 0.0), (0.25, 0.5), (1.0, 0.75)] {
            let uv = Point2::new(uv.0, uv.1);
            assert_eq!(
                a.evaluate_point(k, uv).unwrap(),
                b.evaluate_point(k, uv).unwrap()
            );
        }
    }

    /// `CreateOffsetSurface` is virtual: a plane offsets to a moved plane, not to an
    /// `SmOffsetSurface` over it.
    #[test]
    fn create_offset_surface_dispatches_to_plane() {
        let k = Kernel::default();
        let plane = Plane::from_normal(Point3::new(1.0, 2.0, 3.0), Vec3::Z);
        let off = Surface::from(plane.clone())
            .create_offset_surface(&k, 2.0, 1e-3)
            .unwrap()
            .unwrap();
        assert!(matches!(off.kind(), SurfaceKind::Plane(_)));
        same_points(
            &off,
            &Surface::from(plane.create_offset_surface(&k, 2.0).unwrap()),
        );
        let base = Surface::from(plane)
            .evaluate_point(&k, Point2::new(0.25, 0.5))
            .unwrap();
        let moved = off.evaluate_point(&k, Point2::new(0.25, 0.5)).unwrap();
        assert_eq!(moved - base, Vec3::new(0.0, 0.0, 2.0));
    }

    /// A surface of revolution offsets its generator, with the caller's tolerance.
    #[test]
    fn create_offset_surface_dispatches_to_revolution() {
        let k = Kernel::default();
        let mut l = Line::from_points(Point3::new(1.0, 0.0, 0.0), Point3::new(1.0, 0.0, 2.0), 3);
        l.make_nurb().unwrap();
        let rev = crate::surface::surf_of_revolution::SurfOfRevolution::create_canonical(
            &k,
            Curve::from(l),
            Vec3::ZERO,
            Vec3::Z,
            false,
        )
        .unwrap();
        for tol in [1e-6, 1e-2] {
            let off = Surface::from(rev.clone())
                .create_offset_surface(&k, 0.25, tol)
                .unwrap()
                .unwrap();
            assert!(matches!(off.kind(), SurfaceKind::SurfOfRevolution(_)));
            let direct = Surface::from(rev.create_offset_surface(&k, 0.25, tol).unwrap());
            same_points(&off, &direct);
        }
    }

    /// `IsPeriodic` answers only from what it evaluated: on a bicubic surface collapsed
    /// to one point the zero-tangent repair fails, so neither direction is shown
    /// periodic, as the fork has it (`Evaluate(..) != SM_SUCCESS` returns `FALSE`,
    /// tangency-labs/smlib 21dcf69; upstream ignored the status and compared the raw
    /// derivatives); the offset constructor that asks then succeeds.
    #[test]
    fn is_periodic_is_false_after_failed_tangent_repairs() {
        use crate::nurbs::math::{CPoint, NOW};
        use crate::nurbs::srf_basic::Surface as NlSurface;
        let k = &Kernel::default();
        let net = vec![vec![CPoint::new(1.0, 2.0, 3.0, NOW); 4]; 4];
        let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let nl = NlSurface::new(net, 3, 3, knots.clone(), knots).unwrap();
        let s = Surface::from(BSplineSurface::from_nurb(nl, false));
        let dom = s.natural_uv_domain_if_built();
        // the plain evaluation reports the failed repair
        assert!(s
            .evaluate(k, Point2::new(0.5, 0.5), 1, 1, upper_flags(true))
            .is_err());
        assert!(!s.is_periodic(k, &dom, SurfParamType::U).unwrap());
        assert!(!s.is_periodic(k, &dom, SurfParamType::V).unwrap());
        let k = Kernel::default();
        let off = OffsetSurface::new(&k, 1.0, s, true, 0).unwrap();
        assert_eq!(off.is_periodic(), [0, 0]);
    }

    /// A B-spline surface runs the base body: an owning `SmOffsetSurface`.
    #[test]
    fn create_offset_surface_wraps_b_spline() {
        let k = Kernel::default();
        let off = bilinear()
            .create_offset_surface(&k, 0.5, 1e-3)
            .unwrap()
            .unwrap();
        let SurfaceKind::OffsetSurface(o) = off.kind() else {
            panic!("expected an offset surface");
        };
        assert_eq!(o.offset_distance(), 0.5);
    }

    #[test]
    fn step_surface_wraps_base() {
        let k = &Kernel::default();
        let base = bilinear();
        let st = Surface::new(SurfaceKind::Step(
            StepSurface::new(base.clone(), true).unwrap(),
        ));
        assert_eq!(st.type_code(), STEP_SURFACE_TYPE);
        assert!(st.is_kind_of(STEP_SURFACE_TYPE).unwrap());
        let uv = Point2::new(0.5, 0.5);
        assert_eq!(
            st.evaluate_point(k, uv).unwrap(),
            base.evaluate_point(k, uv).unwrap()
        );
        let (knots, mults) = st.knots(SurfParamType::U, None).unwrap();
        assert_eq!(knots, vec![0.0, 1.0]);
        assert_eq!(mults, vec![2, 2]);
        assert!(st.approx_eq(k, &st.clone()).unwrap());
        assert!(!st.approx_eq(k, &base).unwrap());
        let empty = StepSurface::empty();
        assert!(empty.evaluate_point(k, uv).is_err());
    }

    #[test]
    fn degeneracy_and_periodicity() {
        let k = &Kernel::default();
        let s = bilinear();
        assert!(!base_is_degenerate_point(k, &s, DEGENERATE_TOL_3D, None).unwrap());
        assert!(!base_is_degenerate_curve(k, &s, EFF_ZERO_DEG, None, DEGENERATE_TOL_3D).unwrap());
        let line = Extent2d::from_bounds(0.5, 0.0, 0.5, 1.0);
        assert!(
            base_is_degenerate_curve(k, &s, EFF_ZERO_DEG, Some(&line), DEGENERATE_TOL_3D).unwrap()
        );
        let d = s.natural_uv_domain_if_built();
        assert!(!s.is_periodic(k, &d, SurfParamType::U).unwrap());
        assert!(!s.is_analytic().unwrap());
    }

    /// #32979: a surface whose first derivatives are nearly parallel everywhere (below
    /// `EFF_ZERO_DEG`) still has real 2D area when its cross-span width exceeds the 3D
    /// tolerance, and must not be called degenerate. Nets collapsed onto a line or curve
    /// (or narrower than the 3D tolerance) must still be refused.
    #[test]
    fn issue_32979_nearly_parallel_derivatives_with_real_area_not_degenerate() {
        use crate::geom::assert_array::labels::SURFACE_TYPE;
        use crate::geom::assert_array::{AssertArray, ObjectKey};
        use crate::nurbs::math::CPoint;
        use crate::nurbs::srf_basic::Surface as NlSurface;

        let k = &Kernel::default();
        let make_bilinear = |p00: [f64; 3], p10: [f64; 3], p01: [f64; 3], p11: [f64; 3]| {
            Surface::from(
                BSplineSurface::create_bilinear_surface(
                    Point3::from_array(p00),
                    Point3::from_array(p10),
                    Point3::from_array(p01),
                    Point3::from_array(p11),
                )
                .unwrap(),
            )
        };

        // Exact #32979 parallelogram: S(u, v) = (1000u + 1000v, 0.001v, 0), area 1 mm^2,
        // derivative angle ~5.7e-5 deg < EFF_ZERO_DEG (1e-4 deg).
        let para = make_bilinear(
            [0.0, 0.0, 0.0],
            [1000.0, 0.0, 0.0],
            [1000.0, 0.001, 0.0],
            [2000.0, 0.001, 0.0],
        );
        assert!(
            !para
                .is_degenerate_curve(k, EFF_ZERO_DEG, None, DEGENERATE_TOL_3D)
                .unwrap(),
            "#32979 parallelogram of 1 mm^2 must not be degenerate at DEGENERATE_TOL_3D"
        );
        assert!(
            !para
                .is_degenerate_curve(k, EFF_ZERO_DEG, None, 1.0e-5)
                .unwrap(),
            "#32979 parallelogram of 1 mm^2 must not be degenerate at 1e-5"
        );
        let mut para_reports = AssertArray::default();
        let _ = para
            .assert_valid(k, Some(&mut para_reports), 2, ObjectKey(0))
            .unwrap();
        assert!(
            !para_reports
                .reports()
                .iter()
                .any(|e| !e.ok && e.reporting_type == SURFACE_TYPE && e.test_index == 3),
            "#32979 parallelogram must not fail SmSurface::Test #3 (degenerate curve): {:?}",
            para_reports.reports()
        );

        // Same parallelogram shifted far from the origin, including z0 = 1e12 where an
        // absolute-coordinate rounding term would otherwise drown the 0.001 mm width.
        let shift = [100_000.0, -200_000.0, 50_000.0];
        for s in [shift, [0.0, 0.0, 1.0e12]] {
            let shifted = make_bilinear(
                [s[0], s[1], s[2]],
                [s[0] + 1000.0, s[1], s[2]],
                [s[0] + 1000.0, s[1] + 0.001, s[2]],
                [s[0] + 2000.0, s[1] + 0.001, s[2]],
            );
            assert!(
                !shifted
                    .is_degenerate_curve(k, EFF_ZERO_DEG, None, DEGENERATE_TOL_3D)
                    .unwrap(),
                "shifted {s:?} #32979 parallelogram must match origin verdict"
            );
        }

        // 2D tensor Bezier surface whose S_u vanishes at u in {0, 1} (all corners) and
        // whose S_v vanishes at v in {0.333, 0.5, 0.666} (all interior probes), while
        // spanning a genuine 2D rectangle: must not be called a degenerate curve.
        let f_bern = [0.0_f64, 0.0, 1.0, 1.0]; // f(u) = 3u^2 - 2u^3, f'(u) = 6u(1-u)
        let mut g_prime = vec![1000.0_f64];
        for r in [0.333_f64, 0.333, 0.5, 0.5, 0.666, 0.666] {
            let mut next = vec![0.0; g_prime.len() + 1];
            for (idx, &coeff) in g_prime.iter().enumerate() {
                next[idx] -= coeff * r;
                next[idx + 1] += coeff;
            }
            g_prime = next;
        }
        let mut g_mono = vec![0.0_f64; g_prime.len() + 1];
        for (idx, &coeff) in g_prime.iter().enumerate() {
            g_mono[idx + 1] = coeff / (idx + 1) as f64;
        }
        let deg_v = g_mono.len() - 1;
        let comb = |n: usize, r: usize| -> f64 {
            (0..r).fold(1.0_f64, |acc, t| acc * (n - t) as f64 / (t + 1) as f64)
        };
        let g_bern: Vec<f64> = (0..=deg_v)
            .map(|j| {
                (0..=j)
                    .map(|idx| comb(j, idx) / comb(deg_v, idx) * g_mono[idx])
                    .sum()
            })
            .collect();
        let grid: Vec<Vec<CPoint>> = f_bern
            .iter()
            .map(|&x| {
                g_bern
                    .iter()
                    .map(|&y| CPoint::new(x, y, 0.0, 1.0))
                    .collect()
            })
            .collect();
        let mixed_zero = Surface::from(BSplineSurface::from_nurb(
            NlSurface::new(
                grid,
                3,
                deg_v,
                vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
                [vec![0.0; deg_v + 1], vec![1.0; deg_v + 1]].concat(),
            )
            .unwrap(),
            false,
        ));
        assert!(
            !mixed_zero
                .is_degenerate_curve(k, EFF_ZERO_DEG, None, DEGENERATE_TOL_3D)
                .unwrap(),
            "2D surface with alternating zero derivatives across probes must not be degenerate"
        );

        // Reparametrized onto [0, 1000] x [0, 1000] (parameterization invariance).
        let nl_reparam = NlSurface::new(
            vec![
                vec![
                    CPoint::new(0.0, 0.0, 0.0, 1.0),
                    CPoint::new(1000.0, 0.001, 0.0, 1.0),
                ],
                vec![
                    CPoint::new(1000.0, 0.0, 0.0, 1.0),
                    CPoint::new(2000.0, 0.001, 0.0, 1.0),
                ],
            ],
            1,
            1,
            vec![0.0, 0.0, 1000.0, 1000.0],
            vec![0.0, 0.0, 1000.0, 1000.0],
        )
        .unwrap();
        let reparam = Surface::from(BSplineSurface::from_nurb(nl_reparam, false));
        assert!(
            !reparam
                .is_degenerate_curve(k, EFF_ZERO_DEG, None, DEGENERATE_TOL_3D)
                .unwrap(),
            "reparametrized #32979 parallelogram must not be degenerate"
        );

        // Thinner valid parallelogram (width 1e-4 mm >> 1e-6 mm, angle ~5.7e-6 deg).
        let thin_valid = make_bilinear(
            [0.0, 0.0, 0.0],
            [1000.0, 0.0, 0.0],
            [1000.0, 1.0e-4, 0.0],
            [2000.0, 1.0e-4, 0.0],
        );
        assert!(
            !thin_valid
                .is_degenerate_curve(k, EFF_ZERO_DEG, None, DEGENERATE_TOL_3D)
                .unwrap(),
            "valid 1000 x 1e-4 parallelogram must not be degenerate"
        );

        // Non-planar sheared saddle with real area.
        let saddle = make_bilinear(
            [0.0, 0.0, 0.0],
            [1000.0, 0.0, 0.0],
            [1000.0, 0.001, 0.0],
            [2000.0, 0.001, 0.001],
        );
        assert!(
            !saddle
                .is_degenerate_curve(k, EFF_ZERO_DEG, None, DEGENERATE_TOL_3D)
                .unwrap(),
            "sheared saddle with real area must not be degenerate"
        );

        // Non-degenerate triangle (one collapsed corner, real 50 mm^2 area).
        let valid_tri = make_bilinear(
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [0.0, 10.0, 0.0],
            [0.0, 10.0, 0.0],
        );
        assert!(
            !valid_tri
                .is_degenerate_curve(k, EFF_ZERO_DEG, None, DEGENERATE_TOL_3D)
                .unwrap(),
            "valid triangle with one collapsed corner must not be degenerate"
        );

        // Collapsed nets that must still be refused as degenerate:
        // 1. Collinear net on a single line (axis-aligned and tilted in 3D).
        let on_line = make_bilinear(
            [0.0, 0.0, 0.0],
            [1000.0, 0.0, 0.0],
            [1000.0, 0.0, 0.0],
            [2000.0, 0.0, 0.0],
        );
        assert!(
            on_line
                .is_degenerate_curve(k, EFF_ZERO_DEG, None, DEGENERATE_TOL_3D)
                .unwrap(),
            "collinear bilinear net must be degenerate"
        );
        let mut line_reports = AssertArray::default();
        let _ = on_line
            .assert_valid(k, Some(&mut line_reports), 2, ObjectKey(0))
            .unwrap();
        assert!(
            line_reports
                .reports()
                .iter()
                .any(|e| !e.ok && e.reporting_type == SURFACE_TYPE && e.test_index == 3),
            "collinear bilinear net must fail SmSurface::Test #3 (degenerate curve): {:?}",
            line_reports.reports()
        );
        let dir = Vec3::new(1.0, 2.0, -3.0);
        let on_tilted_line = make_bilinear(
            [0.0, 0.0, 0.0],
            (dir * 1000.0).to_array(),
            (dir * 1000.0).to_array(),
            (dir * 2000.0).to_array(),
        );
        assert!(
            on_tilted_line
                .is_degenerate_curve(k, EFF_ZERO_DEG, None, DEGENERATE_TOL_3D)
                .unwrap(),
            "tilted 3D collinear bilinear net must be degenerate"
        );
        // 2. Collinear net shifted far from the origin.
        let on_line_far = make_bilinear(
            [shift[0], shift[1], shift[2]],
            [shift[0] + 1000.0, shift[1], shift[2]],
            [shift[0] + 1000.0, shift[1], shift[2]],
            [shift[0] + 2000.0, shift[1], shift[2]],
        );
        assert!(
            on_line_far
                .is_degenerate_curve(k, EFF_ZERO_DEG, None, DEGENERATE_TOL_3D)
                .unwrap(),
            "far-from-origin collinear net must be degenerate"
        );
        // 3. Strip genuinely narrower than DEGENERATE_TOL_3D (width 1e-8 < 1e-6).
        let sub_tol = make_bilinear(
            [0.0, 0.0, 0.0],
            [1000.0, 0.0, 0.0],
            [1000.0, 1.0e-8, 0.0],
            [2000.0, 1.0e-8, 0.0],
        );
        assert!(
            sub_tol
                .is_degenerate_curve(k, EFF_ZERO_DEG, None, DEGENERATE_TOL_3D)
                .unwrap(),
            "strip narrower than 3D tolerance must be degenerate"
        );
        // 4. Tiny sub-domain of `para` whose width is 5e-7 < DEGENERATE_TOL_3D (1e-6).
        let tiny_dom = Extent2d::from_bounds(0.0, 0.0, 0.0005, 0.0005);
        assert!(
            para.is_degenerate_curve(k, EFF_ZERO_DEG, Some(&tiny_dom), DEGENERATE_TOL_3D)
                .unwrap(),
            "sub-domain narrower than 3D tolerance must be degenerate"
        );
        // 5. Constant-in-v collapsed strip (S_v = 0 everywhere; caught by consistent-direction zero loop).
        let collapsed_const_v = make_bilinear(
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
        );
        assert!(
            collapsed_const_v
                .is_degenerate_curve(k, EFF_ZERO_DEG, None, DEGENERATE_TOL_3D)
                .unwrap(),
            "constant-in-v collapsed strip must be degenerate"
        );
        // 6. Quadratic surface collapsed onto the parabola y = x^2: S(u, v) = (u+v, (u+v)^2, 0).
        // In Bernstein basis on [0, 1]^2, u+v has coefficients i/2 + j/2, and
        // (u+v)^2 = u^2 + 2uv + v^2 has exact Bezier ordinates:
        // (i,j)=(0,0)->0, (0,1)->0, (0,2)->1, (1,0)->0, (1,1)->1/2, (1,2)->2,
        // (2,0)->1, (2,1)->2, (2,2)->4.
        let y_vals = [[0.0, 0.0, 1.0], [0.0, 0.5, 2.0], [1.0, 2.0, 4.0]];
        let mut net = Vec::with_capacity(3);
        for (i, row) in y_vals.iter().enumerate() {
            let mut r = Vec::with_capacity(3);
            for (j, &y) in row.iter().enumerate() {
                let x = 0.5 * (i as f64 + j as f64);
                r.push(CPoint::new(x, y, 0.0, 1.0));
            }
            net.push(r);
        }
        let nl_curve = NlSurface::new(
            net,
            2,
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let on_curve = Surface::from(BSplineSurface::from_nurb(nl_curve, false));
        assert!(
            on_curve
                .is_degenerate_curve(k, EFF_ZERO_DEG, None, DEGENERATE_TOL_3D)
                .unwrap(),
            "quadratic surface collapsed onto parabola must be degenerate"
        );
    }

    #[test]
    fn snap_and_seams() {
        let s = bilinear();
        let p = s
            .snap_to_knots(&Kernel::default(), Point2::new(0.999, 0.4), 0.01)
            .unwrap();
        assert_eq!(p, Point2::new(1.0, 0.4));
        let d = s.natural_uv_domain_if_built();
        // bilinear: never a seam
        assert!(!crossed_seam_or_pole(
            &Kernel::default(),
            &s,
            Point2::new(0.0, 0.0),
            Point2::new(1.0, 1.0),
            &d
        )
        .unwrap());
    }

    #[test]
    fn cache_validation() {
        assert_eq!(
            validate_surface_cache(ObjectCacheType::Surface, None, false, false).unwrap(),
            None
        );
        assert!(validate_surface_cache(ObjectCacheType::Curve, None, false, false).is_err());
    }

    #[test]
    fn faces_of_owners() {
        let mut s = bilinear();
        assert_eq!(s.face().unwrap(), None);
        let face = ObjectRef {
            type_code: FACE_TYPE,
            key: crate::geom::attribute::ObjectKey(0),
        };
        assert_eq!(s.set_owner(Some(face)), None);
        assert_eq!(s.face().unwrap(), Some(face));
    }

    /// `GetDomainWithContinuity` on the roof `S(u, v) = (2u, v, 1 - |2u - 1|)` (a C0
    /// crease at u = 1/2) gives the same domain under each of the cache histories the
    /// `surface.surface_p1` `domhist` cases had (none; a cache made during a Boolean
    /// operation, so without tree; the same with its tree then built; the call itself
    /// during a Boolean operation): the C1 domain around a point left of the crease ends
    /// at the crease, and the one around a point off the natural domain is the span next
    /// to it, clamped by the end knot (#20239). Upstream answers the whole domain after the second
    /// history, from the empty arrays of the cache without tree (#20054).
    #[test]
    fn domain_with_continuity_is_the_same_under_every_cache_history() {
        let domain = |history: u8, uv: Point2| {
            let s = roof();
            let mut k = Kernel::default();
            if matches!(history, 1 | 2) {
                k.context.set_doing_boolean(true);
                let mut cache = get_surface_cache::<()>(&k, &s, None).unwrap();
                assert!(cache.tree().is_none());
                k.context.set_doing_boolean(false);
                if history == 2 {
                    cache.get_tree(&k).unwrap();
                }
            }
            k.context.set_doing_boolean(history == 3);
            s.domain_with_continuity(&k, ContinuityType::C1, uv, Vec2::new(1.0, 0.25))
        };
        let left = Point2::new(0.25, 0.5);
        let crease = Extent2d::from_points(Point2::new(0.0, 0.0), Point2::new(0.5, 1.0));
        let off = Point2::new(1.4, 0.5);
        let fresh_off = domain(0, off);
        let right_span = Extent2d::from_points(Point2::new(0.5, 0.0), Point2::new(1.0, 1.0));
        assert_eq!(fresh_off, Ok(right_span));
        assert_eq!(domain(0, left).unwrap(), crease);
        for history in 1..=3 {
            assert_eq!(domain(history, left).unwrap(), crease, "history {history}");
            assert_eq!(
                format!("{:?}", domain(history, off)),
                format!("{fresh_off:?}"),
                "history {history}"
            );
        }
    }
    /// #20239: off the natural domain, `GetDomainWithContinuity` clamps at an end knot
    /// from the side of that knot the start point is on, so the answer is the span next
    /// to the point and does not depend on the direction's length. Upstream compared the
    /// direction's component with the knot (WR-20239), so the same request with the
    /// direction scaled by 1e-3, 1 or 1e3 answered a zero-width box or the span.
    ///
    /// The issue's cases: a single-span surface with u knots `[-0.7286 x3, 1.778 x3]`
    /// and v knots `[0.04241 x2, 1.67 x2]`, started at u = -1.18 with `du = -0.235`
    /// (`domhist0011`); and the roof (C0 crease at u = 1/2) started off both ends with
    /// the direction `(0.82, 0.52)` pointing into the domain (the start point and
    /// direction of `domhist0067`, whose own surface differs), and its mirror past the
    /// far ends. Every span is worked from the knots: the end knots are
    /// discontinuities (multiplicity degree + 1), the crease a C0 knot, so the C1 span
    /// next to a point before the first knot runs to the first discontinuity after it,
    /// and the one after the last knot from the last discontinuity before it.
    #[test]
    fn domain_with_continuity_off_the_domain_is_the_span_next_to_the_point() {
        use crate::nurbs::math::CPoint;
        let k = &Kernel::default();
        let (u0, u1, v0, v1) = (-0.7286, 1.778, 0.04241, 1.67);
        let row = |x: f64, z: f64| vec![CPoint::new(x, v0, z, 1.0), CPoint::new(x, v1, z, 1.0)];
        let single_span = Surface::from(
            BSplineSurface::from_data(
                2,
                1,
                2,
                1,
                5,
                3,
                &[row(u0, 0.0), row(0.5, 0.7), row(u1, 0.1)],
                &[u0, u0, u0, u1, u1, u1],
                &[v0, v0, v1, v1],
            )
            .unwrap(),
        );
        let cases = [
            (
                single_span,
                Point2::new(-1.18, 0.8),
                Vec2::new(-0.235, 0.3),
                Extent2d::from_points(Point2::new(u0, v0), Point2::new(u1, v1)),
            ),
            (
                roof(),
                Point2::new(-0.66, -0.64),
                Vec2::new(0.82, 0.52),
                Extent2d::from_points(Point2::new(0.0, 0.0), Point2::new(0.5, 1.0)),
            ),
            (
                roof(),
                Point2::new(1.66, 1.64),
                Vec2::new(-0.82, -0.52),
                Extent2d::from_points(Point2::new(0.5, 0.0), Point2::new(1.0, 1.0)),
            ),
        ];
        for (s, uv, dir, want) in cases {
            for f in [1e-3, 1.0, 1e3] {
                let got = s
                    .domain_with_continuity(k, ContinuityType::C1, uv, dir * f)
                    .unwrap();
                assert_eq!(got, want, "start {uv:?}, direction {dir:?} x {f}");
                // the reverse direction too: the side of the knot decides, not the sign
                let got = s
                    .domain_with_continuity(k, ContinuityType::C1, uv, dir * -f)
                    .unwrap();
                assert_eq!(got, want, "start {uv:?}, direction {dir:?} x {}", -f);
            }
        }
    }

    /// The roof `S(u, v) = (2u, v, 1 - |2u - 1|)`: degree 1 in u with a C0 crease at
    /// u = 1/2, degree 1 in v.
    fn roof() -> Surface {
        use crate::nurbs::math::CPoint;
        let row = |x: f64, z: f64| vec![CPoint::new(x, 0.0, z, 1.0), CPoint::new(x, 1.0, z, 1.0)];
        Surface::from(
            BSplineSurface::from_data(
                2,
                1,
                1,
                1,
                4,
                3,
                &[row(0.0, 0.0), row(1.0, 1.0), row(2.0, 0.0)],
                &[0.0, 0.0, 0.5, 1.0, 1.0],
                &[0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
        )
    }

    /// `basis` bounded by no curves (its natural domain implicitly the outer boundary).
    fn bounded(basis: Surface) -> Surface {
        Surface::from(
            crate::surface::curve_bounded_surface::CurveBoundedSurface::new(
                basis,
                Vec::new(),
                Vec::new(),
                true,
            )
            .unwrap(),
        )
    }

    /// A surface made fresh for each query.
    type MakeSurface = fn() -> Surface;

    /// `GetDomainWithContinuity` of a curve-bounded surface over the roof, and of one
    /// nested in another, is the bare roof's answered fresh: left of, at (from each side)
    /// and right of the crease, beside it, under each cache history of
    /// [`domain_with_continuity_is_the_same_under_every_cache_history`] (a history step
    /// the kind refuses, such as its tree build, is left out as the `domhist` cases mark
    /// it), and read through the surface's cache where one was made.
    #[test]
    fn curve_bounded_domain_with_continuity_is_the_basis_s() {
        let queries = [
            (Point2::new(0.25, 0.5), Vec2::new(1.0, 0.25)),
            (Point2::new(0.5, 0.5), Vec2::new(1.0, 0.0)),
            (Point2::new(0.5, 0.5), Vec2::new(-1.0, 0.0)),
            (Point2::new(0.5 + 1e-4, 0.5), Vec2::new(-1.0, 0.0)),
            (Point2::new(0.5 - 1e-4, 0.5), Vec2::new(1.0, 0.0)),
            (Point2::new(0.75, 0.5), Vec2::new(-1.0, 0.25)),
        ];
        let makes: [(&str, MakeSurface); 2] = [
            ("curve-bounded", || bounded(roof())),
            ("nested", || bounded(bounded(roof()))),
        ];
        let mut through_cache = 0;
        for (name, make) in makes {
            for history in 0..=3_u8 {
                for &(uv, vec) in &queries {
                    let want = roof()
                        .domain_with_continuity(&Kernel::default(), ContinuityType::C1, uv, vec)
                        .unwrap();
                    let s = make();
                    let mut k = Kernel::default();
                    let mut cache = None;
                    if matches!(history, 1 | 2) {
                        k.context.set_doing_boolean(true);
                        cache = get_surface_cache::<()>(&k, &s, None).ok();
                        k.context.set_doing_boolean(false);
                        if history == 2 {
                            if let Some(c) = cache.as_mut() {
                                let _ = c.get_tree(&k);
                            }
                        }
                    }
                    k.context.set_doing_boolean(history == 3);
                    let got = s.domain_with_continuity(&k, ContinuityType::C1, uv, vec);
                    assert_eq!(got.unwrap(), want, "{name}, history {history}, {uv:?}");
                    if let Some(c) = &cache {
                        let got =
                            s.domain_with_continuity_from_cache(&k, ContinuityType::C1, uv, vec, c);
                        assert_eq!(
                            got.unwrap(),
                            want,
                            "{name} cache, history {history}, {uv:?}"
                        );
                        through_cache += 1;
                    }
                }
            }
        }
        assert!(through_cache > 0, "no history made a cache of the kind");
        // (the crease bounds the answers: the domain left of it ends there)
        let left = roof()
            .domain_with_continuity(
                &Kernel::default(),
                ContinuityType::C1,
                Point2::new(0.25, 0.5),
                Vec2::new(1.0, 0.25),
            )
            .unwrap();
        assert_eq!(
            left,
            Extent2d::from_points(Point2::new(0.0, 0.0), Point2::new(0.5, 1.0))
        );
    }

    /// The change above is scoped to the continuity domain: the knot queries of a
    /// curve-bounded surface (and so its continuities) are still the base class's error.
    #[test]
    fn curve_bounded_knots_stay_the_base_error() {
        let k = Kernel::default();
        let base = format!("{:?}", super::super::p2::base_knots());
        for s in [bounded(roof()), bounded(bounded(roof()))] {
            for param in [SurfParamType::U, SurfParamType::V] {
                assert_eq!(format!("{:?}", s.knots(param, None)), base);
                assert_eq!(format!("{:?}", s.knots_with_nurb(&k, param, None)), base);
            }
            assert!(s.continuities(&k).is_err());
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
