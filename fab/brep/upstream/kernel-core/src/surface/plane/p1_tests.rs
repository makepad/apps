
    use super::*;
    use crate::error::SM_ERR_INVALID_INPUT;

    fn unit_plane() -> Plane {
        Plane::new(
            Point3::new(1.0, 2.0, 3.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(2.0, 3.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        )
    }

    /// A plane reversed in either direction evaluates as its own NURB, the point at
    /// (u, v) the one the plane had at (lo + hi - u, v) (or in v): its origin is placed
    /// along the reversed axis (upstream's old axis moved it by the domain's width).
    #[test]
    fn a_reversed_plane_evaluates_as_its_nurb() {
        let original = Plane::new(
            Point3::new(1.0, 2.0, 3.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(2.0, 3.0),
            &Extent2d::from_bounds(-1.0, -2.0, 3.0, 5.0),
        );
        for param in [SurfParamType::U, SurfParamType::V] {
            let mut p = original.clone();
            p.reverse(param).unwrap();
            let d = p.natural_uv_domain();
            for (s, t) in [(0.0, 0.0), (0.5, 0.5), (1.0, 0.25), (0.3, 1.0)] {
                let uv = d.evaluate(s, t);
                let turned = match param {
                    SurfParamType::U => d.evaluate(1.0 - s, t),
                    _ => d.evaluate(s, 1.0 - t),
                };
                let (a, n, o) = (
                    p.evaluate_point(uv),
                    p.base.evaluate_point(uv).unwrap(),
                    original.evaluate_point(turned),
                );
                assert!(
                    a.distance(n) <= 1e-14 && a.distance(o) <= 1e-14,
                    "{param:?} {a:?} {n:?} {o:?}"
                );
            }
        }
    }

    /// A plane on a turned frame, reversed in each direction and back again: after every
    /// reversal it evaluates as its own NURB, and twice reversed as the original. The origin
    /// is placed along the axes the plane is rebuilt on, not its old ones.
    #[test]
    fn a_turned_plane_reversed_and_back_evaluates_as_its_nurb() {
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let original = Plane::new(
            Point3::new(1.0, 2.0, 3.0),
            Vec3::new(h, h, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec2::new(2.0, 3.0),
            &Extent2d::from_bounds(-1.0, -2.0, 3.0, 5.0),
        );
        let samples = [(0.0, 0.0), (0.5, 0.5), (1.0, 0.25), (0.3, 1.0)];
        for param in [SurfParamType::U, SurfParamType::V] {
            let mut p = original.clone();
            for _ in 0..2 {
                p.reverse(param).unwrap();
                let d = p.natural_uv_domain();
                for (s, t) in samples {
                    let uv = d.evaluate(s, t);
                    let (a, n) = (p.evaluate_point(uv), p.base.evaluate_point(uv).unwrap());
                    assert!(a.distance(n) <= 1e-13, "{param:?} {a:?} {n:?}");
                }
            }
            let d = p.natural_uv_domain();
            for (s, t) in samples {
                let uv = d.evaluate(s, t);
                let (a, o) = (p.evaluate_point(uv), original.evaluate_point(uv));
                assert!(a.distance(o) <= 1e-13, "{param:?} twice: {a:?} {o:?}");
            }
        }
    }

    /// A plane whose NURB is turned a quarter about z and then rebuilt from it: the analytic
    /// plane is placed on the NURB's own axes and evaluates as it everywhere on a domain
    /// away from the origin (on its old axes the origin moved by the domain's low corner).
    #[test]
    fn a_plane_rebuilt_from_a_turned_nurb_evaluates_as_it() {
        let mut p = Plane::new(
            Point3::new(1.0, 2.0, 3.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(2.0, 3.0),
            &Extent2d::from_bounds(-1.0, -2.0, 3.0, 5.0),
        );
        p.ensure_nurb();
        let quarter = Axis2Placement::new(
            Vec3::ZERO,
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(-1.0, 0.0, 0.0),
        );
        p.base.transform(&quarter, None).unwrap();
        p.rebuild_step_from_nurb_parameters().unwrap();
        let d = p.natural_uv_domain();
        for (s, t) in [(0.0, 0.0), (0.5, 0.5), (1.0, 0.25), (0.3, 1.0)] {
            let uv = d.evaluate(s, t);
            let (a, n) = (p.evaluate_point(uv), p.base.evaluate_point(uv).unwrap());
            assert!(a.distance(n) <= 1e-13, "{a:?} {n:?}");
        }
    }

    /// `SER(SM_ERR_INVALID_INPUT)` for a zero line vector, the exact status.
    #[test]
    fn zero_line_vector_is_sm_err_invalid_input() {
        use crate::surface::surface::p4::NoObject;
        let p = unit_plane();
        let r = p.global_line_intersect::<NoObject>(
            &Kernel::default(),
            NoObject,
            &p.step_uv_domain(),
            Point3::new(1.0, 2.0, 0.0),
            Vec3::new(0.0, 1e-300, 0.0),
            None,
            false,
            1e-6,
        );
        let e = r.err().unwrap();
        assert_eq!(e.sm_status(), Some(SM_ERR_INVALID_INPUT));
        assert_eq!(
            e.surface_failure(),
            Some(&SurfaceFailure::LineDirectionZero)
        );
        assert_eq!(e.kind(), crate::error::ErrorKind::InvalidInput);
    }

    /// solidcraft#38403: a ray 1.089e-6 rad off a plane, 4.5e-5 above it at its start, comes down
    /// through it after 4.5e-5 / 1.089e-6 = 41.32. Inside the plane's domain that is a crossing,
    /// not a miss; where the domain ends before it, or for the ray fired the other way, it stays
    /// a miss, and a line within the tolerance all along stays a coincident stretch.
    #[test]
    fn a_ray_almost_along_a_plane_that_comes_through_it_crosses_it() {
        let p = Plane::new(
            Point3::ZERO,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(-62.0, -62.0, 62.0, 62.0),
        );
        let (height, slope) = (4.5e-5, 1.089e-6);
        let fire = |reach: f64, way: f64, height: f64| {
            let direction = Vec3::new(way, 0.0, -way * slope);
            p.global_line_intersect::<NoObject>(
                &Kernel::default(),
                NoObject,
                &Extent2d::from_bounds(-reach, -reach, reach, reach),
                Point3::new(0.0, 0.0, height),
                direction,
                None,
                true,
                2e-5,
            )
            .unwrap()
        };
        let crossing = fire(62.0, 1.0, height);
        assert_eq!(crossing.len(), 1);
        let hit = &crossing.as_slice()[0];
        assert_eq!(hit.solution_type, SolutionType::SingleValue);
        let t = height / slope;
        assert!((hit.start.parameters[0] - t).abs() < 1e-8, "{hit:?}");
        assert!((hit.start.parameters[1] - t).abs() < 1e-8, "{hit:?}");
        assert_eq!(fire(20.0, 1.0, height).len(), 0);
        assert_eq!(fire(62.0, -1.0, height).len(), 0);
        let along = fire(5.0, 1.0, 1e-6);
        assert_eq!(along.len(), 1);
        assert_eq!(
            along.as_slice()[0].solution_type,
            SolutionType::RangeOfValues
        );
    }

    /// A line square to a plane whose u and v scales are 1e-7 crosses it at a determinant
    /// of 1e-14, below the kernel's zero: the crossing is singular to solve for, with
    /// upstream's `SM_ERR`; the fast drop refuses an operation it does not take.
    #[test]
    fn a_crossing_too_small_to_solve_and_an_operation_not_taken_are_named() {
        use crate::geom::global_solver::SolverOperation;
        use crate::surface::surface::p4::NoObject;
        let tiny = Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1e-7, 1e-7),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        );
        let e = tiny
            .global_line_intersect::<NoObject>(
                &Kernel::default(),
                NoObject,
                &tiny.step_uv_domain(),
                Point3::new(0.0, 0.0, 1.0),
                Vec3::new(0.0, 0.0, 1.0),
                None,
                false,
                1e-6,
            )
            .unwrap_err();
        assert_eq!(e.sm_status(), Some(crate::error::SM_ERR));
        assert_eq!(
            e.surface_failure(),
            Some(&SurfaceFailure::LineCrossingSingular)
        );
        let p = unit_plane();
        let e = p
            .drop_point_fast::<NoObject>(
                &p.step_uv_domain(),
                SolverOperation::Maximize,
                Point3::new(1.0, 2.0, 4.0),
                1e-6,
                None,
                None,
            )
            .unwrap_err();
        assert_eq!(e.sm_status(), Some(crate::error::SM_ERR));
        assert_eq!(
            e.surface_failure(),
            Some(&SurfaceFailure::OperationNotTaken)
        );
        assert_eq!(e.kind(), crate::error::ErrorKind::Unsupported);
    }

    #[test]
    fn evaluate_and_project() {
        let p = unit_plane();
        let pt = p.evaluate_point(Point2::new(0.5, 0.5));
        assert_eq!(pt, Point3::new(2.0, 3.5, 3.0));
        // clamped
        let pt = p.evaluate_point(Point2::new(2.0, -1.0));
        assert_eq!(pt, Point3::new(3.0, 2.0, 3.0));
        let uv = p.project_point_to_uv_domain(Point3::new(2.0, 3.5, 7.0));
        assert_eq!(uv, Point2::new(0.5, 0.5));
        let d = p.evaluate(Point2::new(0.2, 0.3), 2, 2, false).unwrap();
        assert_eq!(d[1][0], Vec3::new(2.0, 0.0, 0.0));
        assert_eq!(d[0][1], Vec3::new(0.0, 3.0, 0.0));
        assert_eq!(d[1][1], Vec3::ZERO);
        assert!(p.evaluate(Point2::new(0.0, 0.0), 2, 1, true).is_err());
        assert_eq!(p.evaluate_normal(), Vec3::new(0.0, 0.0, 1.0));
    }

    #[test]
    fn nurb_and_queries() {
        let mut p = unit_plane();
        assert!(p.base().gw_nurb().is_none());
        assert_eq!(
            p.natural_uv_domain(),
            Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0)
        );
        // GetNaturalUVDomain makes the NURB and the plane keeps it
        assert!(p.base().gw_nurb().is_some());
        p.make_nurb().unwrap();
        assert!(p.base().is_bilinear());
        assert!(p.is_kind_of(Plane::TYPE).unwrap());
        assert!(p.is_kind_of(BSplineSurface::TYPE).unwrap());
        assert!(p.is_bounded());
        assert!(!Plane::from_normal(Point3::ZERO, Vec3::new(0.0, 0.0, 2.0)).is_bounded());
        assert!(p.approx_eq(&p.copy()));
    }

    #[test]
    fn drop_point_and_line() {
        let p = unit_plane();
        let dom = p.step_uv_domain();
        let sols = p
            .drop_point_fast::<NoObject>(
                &dom,
                SolverOperation::Minimize,
                Point3::new(2.0, 3.5, 5.0),
                1e-6,
                None,
                None,
            )
            .unwrap();
        assert_eq!(sols.len(), 1);
        assert_eq!(sols.as_slice()[0].start.solution_value, 2.0);
        let sols = p
            .global_line_intersect::<NoObject>(
                &Kernel::default(),
                NoObject,
                &dom,
                Point3::new(2.0, 3.5, 5.0),
                Vec3::new(0.0, 0.0, -1.0),
                None,
                false,
                1e-6,
            )
            .unwrap();
        assert_eq!(sols.len(), 1);
        assert_eq!(sols.as_slice()[0].start.parameters[0], 2.0);
        assert!(p
            .drop_point_fast::<NoObject>(
                &dom,
                SolverOperation::Maximize,
                Point3::ZERO,
                1e-6,
                None,
                None
            )
            .is_err());
    }

    #[test]
    fn toggle_and_trim() {
        let mut p = unit_plane();
        let before = p.evaluate_point(Point2::new(0.25, 0.75));
        p.toggle_swap_uv_bit();
        let after = p.evaluate_point(Point2::new(0.75, 0.25));
        assert!(before.distance(after) < 1e-12);
        let p = unit_plane();
        let (a, b) = p
            .trim_plane_line_to_plane_domain(
                &p.step_uv_domain(),
                Point3::new(0.0, 3.0, 3.0),
                Point3::new(5.0, 3.0, 3.0),
                0.0,
            )
            .unwrap();
        assert!(a.distance(Point3::new(1.0, 3.0, 3.0)) < 1e-12);
        assert!(b.distance(Point3::new(3.0, 3.0, 3.0)) < 1e-12);
    }

    #[test]
    fn coincidence_of_planes() {
        let k = Kernel::default();
        let p = unit_plane();
        let q = Surface::from(Plane::new(
            Point3::new(1.5, 2.0, 3.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(2.0, 3.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ));
        let c = p.coincidence_check(&k, &q, 1e-6, false).unwrap();
        assert!(c.are_coincident);
        let c = p.coincidence_check(&k, &q, 1e-6, true).unwrap();
        assert!(!c.are_coincident);
        let b = Surface::from(p.base_with_nurb().unwrap().into_owned());
        // (a B-spline other surface runs SmSurface::IsPlanar, surface.surface_p7; since
        // SMLib v1.0.1 its pseudo box is unpadded (SmSurface.cpp:22371 at 3fd5b95), so the
        // plane's own B-spline passes a 1e-6 planarity test and is coincident)
        assert!(
            p.coincidence_check(&k, &b, 1e-6, true)
                .unwrap()
                .are_coincident
        );
    }

    #[test]
    fn evaluate_rejects_huge_derivative_orders() {
        // regression: usize::MAX overflowed the size computation and usize::MAX / 8
        // overflowed the allocation (both panicked)
        let p = Plane::new(
            Point3::ZERO,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        );
        let uv = Point2::new(0.0, 0.0);
        assert!(p.evaluate(uv, usize::MAX, 0, false).is_err());
        assert!(p.evaluate(uv, 0, usize::MAX / 8, false).is_err());
        assert!(p.evaluate(uv, MAX_DERIVATIVE + 1, 0, false).is_err());
        assert!(p.evaluate(uv, 0, MAX_DERIVATIVE + 1, true).is_err());
        assert!(p
            .evaluate(uv, MAX_DERIVATIVE, MAX_DERIVATIVE, false)
            .is_ok());
    }

    #[test]
    fn wr41_plane_identity_reparam_keeps_origin_exactly() {
        // A non-representable scale and domain, so recomputing the origin through the
        // upper corner would round; the same domain must leave the plane bit for bit.
        let domain = Extent2d::from_bounds(-0.3, 1.7, 2.9, 4.1);
        let mut p = Plane::new(
            Point3::new(10.1, -20.3, 30.7),
            Vec3::new(0.6, 0.8, 0.0),
            Vec3::new(-0.8, 0.6, 0.0),
            Vec2::new(2.3, 3.1),
            &domain,
        );
        let before = p.clone();
        p.reparameterize(&domain).unwrap();
        assert_eq!(p.position(), before.position());
        assert_eq!(p.step_uv_domain(), before.step_uv_domain());
        for uv in [domain.min(), domain.max(), Point2::new(1.1, 2.2)] {
            assert_eq!(p.evaluate_point(uv), before.evaluate_point(uv));
        }
    }

    #[test]
    fn wr41_plane_reparam_moves_origin_matches_nurb() {
        let mut p = Plane::new(
            Point3::new(10.0, 20.0, 30.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(2.0, 3.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        );
        let old_mid_pt = p.evaluate_point(Point2::new(0.5, 0.5));

        let new_domain = Extent2d::from_bounds(2.0, 3.0, 5.0, 7.0);
        p.reparameterize(&new_domain).unwrap();

        // Closed form: the scales become (2 / 3, 3 / 4) and the upper corner (12, 23, 30)
        // stays at (5, 7), so the origin is (12 - 10 / 3, 23 - 21 / 4, 30).
        let expected = Point3::new(26.0 / 3.0, 17.75, 30.0);
        assert!(p.position().origin().distance(expected) < 1e-12);

        // Origin moved away from initial (10, 20, 30)
        assert_ne!(p.position().origin(), Point3::new(10.0, 20.0, 30.0));

        // Midpoint of new domain [2, 5] x [3, 7] is (3.5, 5.0), which maps to the same 3D point
        let new_mid_pt = p.evaluate_point(Point2::new(3.5, 5.0));
        assert!(old_mid_pt.distance(new_mid_pt) < 1e-12);

        // Across the entire reparameterized domain, analytic plane and base NURB evaluate identically
        let u_steps = [2.0, 2.75, 3.5, 4.25, 5.0];
        let v_steps = [3.0, 4.0, 5.0, 6.0, 7.0];
        for &u in &u_steps {
            for &v in &v_steps {
                let uv = Point2::new(u, v);
                let pt_analytic = p.evaluate_point(uv);
                let pt_nurb = p.base_with_nurb().unwrap().evaluate_point(uv).unwrap();
                assert!(
                    pt_analytic.distance(pt_nurb) < 1e-12,
                    "mismatch at uv=({u}, {v}): analytic={pt_analytic:?}, nurb={pt_nurb:?}"
                );
            }
        }
    }

    #[test]
    fn wr41_plane_reparam_via_surface_dispatcher() {
        let domain = Extent2d::from_bounds(2.0, 3.0, 6.0, 7.0);

        let mut s = Surface::from(Plane::new(
            Point3::new(5.0, 5.0, 5.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ));
        s.reparameterize(&Kernel::default(), &domain).unwrap();
        if let SurfaceKind::Plane(plane) = s.kind() {
            // Scales 1/4, upper corner (6, 6, 5) kept at (6, 7): origin (4.5, 4.25, 5).
            assert_eq!(plane.position().origin(), Point3::new(4.5, 4.25, 5.0));
            let pt_analytic = plane.evaluate_point(Point2::new(4.0, 5.0));
            let pt_nurb = plane
                .base_with_nurb()
                .unwrap()
                .evaluate_point(Point2::new(4.0, 5.0))
                .unwrap();
            assert!(pt_analytic.distance(pt_nurb) < 1e-12);
        } else {
            panic!("expected SurfaceKind::Plane");
        }
    }

    #[test]
    fn wr41_plane_reparam_huge_scale_stays_on_nurb() {
        // Origin ~1e7, domain moved so the origin moves ~1e6. Analytic plane and NURB
        // are both affine in (u, v): three corners agreeing means the surfaces agree.
        let mut p = Plane::new(
            Point3::new(1.2e7, -8.7e6, 3.1e6),
            Vec3::new(0.6, 0.8, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec2::new(1.3e3, 7.1e2),
            &Extent2d::from_bounds(-150.0, 20.0, 450.0, 900.0),
        );
        let origin = p.position().origin();
        let new_domain = Extent2d::from_bounds(1.0e3, -4.0e3, 1.7e3, -2.5e3);
        p.reparameterize(&new_domain).unwrap();
        let moved = p.position().origin().distance(origin);
        assert!(moved > 1.0e6, "origin moved {moved:e}");

        let w = p.base_with_nurb().unwrap();
        for uv in [
            new_domain.evaluate(0.0, 0.0),
            new_domain.evaluate(1.0, 0.0),
            new_domain.evaluate(0.0, 1.0),
        ] {
            let n = w.evaluate_point(uv).unwrap();
            let gap = p.evaluate_point(uv).distance(n);
            assert!(
                gap <= 1.0e-15 * n.length().max(origin.length()) * 4.0,
                "gap {gap:e} at {n:?}"
            );
        }
    }

    #[test]
    fn wr41_plane_reparam_arbitrary_frame_and_scale() {
        let mut p = Plane::new(
            Point3::new(-15.0, 4.2, 100.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec2::new(3.5, 7.2),
            &Extent2d::from_bounds(-2.0, -1.0, 4.0, 5.0),
        );
        let new_domain = Extent2d::from_bounds(10.0, 20.0, 30.0, 60.0);
        p.reparameterize(&new_domain).unwrap();

        for u in [10.0, 15.0, 20.0, 25.0, 30.0] {
            for v in [20.0, 30.0, 40.0, 50.0, 60.0] {
                let uv = Point2::new(u, v);
                let pt_analytic = p.evaluate_point(uv);
                let pt_nurb = p.base_with_nurb().unwrap().evaluate_point(uv).unwrap();
                assert!(
                    pt_analytic.distance(pt_nurb) < 1e-11,
                    "mismatch at uv=({u}, {v}): analytic={pt_analytic:?}, nurb={pt_nurb:?}"
                );
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
