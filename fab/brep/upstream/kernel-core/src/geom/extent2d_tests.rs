
    use super::*;
    use crate::math::INFINITE_PARAMETER;

    fn p(x: f64, y: f64) -> Point2 {
        Vec2::new(x, y)
    }

    /// SCX catalogue 152: a point is on the boundary of [0,1]^2 only where it is on a side,
    /// not merely on a side's line. (100, 0) lies on the line y = 0, 100 past the box, so
    /// it is not on the boundary and inversion refuses it. (1, 0) is a corner, (0.5, 1 +
    /// 1e-10) is on the top side within the tolerance, and (1 + 1e-10, -1e-10) is a corner
    /// within the tolerance on both axes.
    #[test]
    fn a_point_on_a_sides_line_past_the_side_is_not_on_the_boundary() {
        let e = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let tol = 1e-9;
        for q in [p(100.0, 0.0), p(-3.0, 1.0), p(0.0, 7.0), p(1.0, -0.5)] {
            assert_eq!(
                e.is_point_on_boundary(q, tol),
                (false, p(0.0, 0.0)),
                "{q:?}"
            );
            assert!(e.inversion(q, tol).is_err(), "{q:?}");
        }
        assert_eq!(
            e.is_point_on_boundary(p(1.0, 0.0), tol),
            (true, p(-1.0, 1.0))
        );
        assert_eq!(
            e.is_point_on_boundary(p(0.5, 1.0 + 1e-10), tol),
            (true, p(0.0, -1.0))
        );
        assert_eq!(
            e.is_point_on_boundary(p(1.0 + 1e-10, -1e-10), tol),
            (true, p(-1.0, 1.0))
        );
        assert_eq!(e.inversion(p(0.5, 1.0 + 1e-10), tol).unwrap(), p(0.5, 1.0));
    }

    /// `Scale` (#1765): bounded ends scale, by the V factor in y when given; an unbounded
    /// end stays, and the call chains.
    #[test]
    fn scale_scales_the_bounded_ends() {
        let mut e = Extent2d::from_points(p(-1.0, 2.0), p(3.0, 4.0));
        e.scale(2.0, None);
        assert_eq!((e.min(), e.max()), (p(-2.0, 4.0), p(6.0, 8.0)));
        e.scale(0.5, Some(-1.0)).scale(1.0, None);
        assert_eq!((e.min(), e.max()), (p(-1.0, -4.0), p(3.0, -8.0)));
        let mut u = Extent2d::from_bounds(-2.0, 1.0, INFINITE_PARAMETER, INFINITE_PARAMETER);
        u.scale(3.0, Some(2.0));
        assert_eq!(
            (u.min(), u.max()),
            (p(-6.0, 2.0), p(INFINITE_PARAMETER, INFINITE_PARAMETER))
        );
    }

    /// `my_test_extent2d` (`tests/prog_test/src/smCurveTest.cpp:2688`), owned parts.
    #[test]
    fn upstream_my_test_extent2d() {
        let e1 = Extent2d::from_points(p(1.0, 2.0), p(3.0, 4.0));
        assert_eq!(e1.min(), p(1.0, 2.0));
        assert_eq!(e1.max(), p(3.0, 4.0));
        let e3 = Extent2d::from_bounds(11.0, 12.0, 13.0, 14.0);
        assert_eq!((e3.min(), e3.max()), (p(11.0, 12.0), p(13.0, 14.0)));
        let e4 = Extent2d::from_point(p(1.0, 2.0));
        assert_eq!(e4.max(), p(1.0, 2.0));
        let x3 = Extent3d::from_bounds(1.0, 2.0, 3.0, 4.0, 5.0, 6.0);
        assert_eq!(Extent2d::from(x3).max(), p(4.0, 5.0));
        let mut e2 = Extent2d::new();
        assert!(e2.is_init());

        e2 = e1;
        e2.add_point(p(5.0, 6.0));
        assert_eq!(e2.max(), p(5.0, 6.0));
        e2.set_min_max_coords(1.0, 2.0, 3.0, 4.0).unwrap();
        e2.set_min_max(p(1.0, 2.0), p(3.0, 4.0)).unwrap();
        assert_eq!(e2.min(), p(1.0, 2.0));

        let e6 = Extent2d::from_bounds(-3.0, -2.0, 0.0, 1.0);
        assert!(!e1.are_disjoint(&e6, 2.0));
        assert!(e1.are_disjoint(&e6, 0.0));

        let e6 = Extent2d::from_bounds(-4.0, -2.0, -3.0, -1.0);
        let u = e1.union(&e6);
        assert_eq!((u.min(), u.max()), (p(-4.0, -2.0), p(3.0, 4.0)));
        let i = e1
            .intersect(&Extent2d::from_bounds(0.0, 0.0, 4.0, 3.0))
            .unwrap();
        assert_eq!(i.max(), p(3.0, 3.0));
        assert!(e1.intersect(&e6).is_err());

        e2.set_u_interval(&Extent1d::from_min_max(7.0, 8.0));
        e2.set_v_interval(&Extent1d::from_min_max(4.0, 5.0));
        assert_eq!((e2.min(), e2.max()), (p(7.0, 4.0), p(8.0, 5.0)));

        let mut e2 = Extent2d::from_bounds(2.0, 3.0, 5.0, 6.0);
        e2.transpose();
        assert_eq!(e2.min(), p(3.0, 2.0));
        e2.expand_absolute(1.0);
        assert_eq!(e2.min(), p(2.0, 1.0));
        e2.expand_relative(1.0);
        assert_eq!((e2.min(), e2.max()), (p(-3.0, -4.0), p(12.0, 11.0)));
        assert_eq!(e2.size(), p(15.0, 15.0));
        assert_eq!(e2.u_interval(), Extent1d::from_min_max(-3.0, 12.0));
        assert_eq!(e2.v_interval(), Extent1d::from_min_max(-4.0, 11.0));
        assert_eq!((e2.x_length(), e2.y_length()), (15.0, 15.0));
        assert_eq!(e2.max_dimension(), 12.0);

        let e2 = Extent2d::from_bounds(1.0, 2.1, 3.0, 4.0);
        assert!(e1.are_equal(&e2, 0.2));
        assert!(!e1.are_equal(&e2, 0.0));
        assert!(e1.are_same(&e1));

        let e2 = Extent2d::from_bounds(4.0, 5.0, 4.1, 5.1);
        assert!(e2.is_degenerate(0.2));
        assert!(!e2.is_degenerate(0.0));
        let mut e2 = Extent2d::from_bounds(0.0, 0.0, 0.0, 0.0);
        e2.expand_absolute(-0.1);
        assert!(e2.has_negative_area());

        let mut e2 = e1;
        e2.expand_absolute(0.01);
        assert!(e2.is_contained_by(&e1, 0.1));
        assert!(!e2.is_contained_by(&e1, 0.0));

        assert!(e1.contains_point(p(0.9, 3.0), 0.2));
        assert!(!e1.contains_point(p(0.9, 3.0), 0.0));

        let e2 = Extent2d::from_bounds(4.0, 5.0, 4.1, 5.1);
        let (cu, cv) = e2.classify_point(p(1.1, 2.1), 0.2, None);
        assert_eq!(
            (cu, cv),
            (ExtentPointType::Outside, ExtentPointType::Outside)
        );
        let (cu, cv) = e1.classify_point(p(1.1, 2.1), 0.2, None);
        assert_eq!((cu, cv), (ExtentPointType::Start, ExtentPointType::Start));
        let (cu, cv) = e1.classify_point(p(1.1, 2.1), EFF_ZERO, None);
        assert_eq!((cu, cv), (ExtentPointType::Inside, ExtentPointType::Inside));

        assert_eq!(
            e1.is_point_on_boundary(p(1.1, 2.1), 0.2),
            (true, p(1.0, 1.0))
        );
        assert!(!e1.is_point_on_boundary(p(1.1, 2.1), EFF_ZERO).0);

        // u = 8.9 is 0.9 a period down, within the tolerance of [1, 3]: it keeps 0.9
        // (WR-509, #1518; upstream's MyTest expects the start, 1.0)
        let (inside, q) = e1.contains_periodic_point(p(8.9, 3.0), 4.0, 0.0, 0.2);
        assert!(inside);
        assert!((q.x - 0.9).abs() <= 1e-12, "{}", q.x);
        assert_eq!(q.y, 3.0);
        assert!(!e1.contains_periodic_point(p(8.9, 3.0), 4.0, 0.0, 0.0).0);

        assert_eq!(e1.evaluate(0.5, 0.5), p(2.0, 3.0));
        assert_eq!(e1.inversion(p(2.0, 3.0), 0.1).unwrap(), p(0.5, 0.5));
        assert_eq!(e1.inversion(p(2.0, 3.0), EFF_ZERO).unwrap(), p(0.5, 0.5));
        assert_eq!(e1.clamp_point(p(0.0, 0.0)), p(1.0, 2.0));
        assert_eq!(e1.clip_line(p(2.0, 3.0), p(0.0, 1.0), 4.0), 1.0);

        let ivl = e1
            .intersect_with_infinite_line(p(0.0, 3.1), p(1.0, 1.0), Some(0.2), None)
            .unwrap();
        assert!((ivl.min() - 0.9).abs() <= EFF_ZERO);
        assert_eq!(ivl.max(), 1.0);
        assert!(e1
            .intersect_with_infinite_line(p(0.0, 3.1), p(1.0, 1.0), None, None)
            .is_none());

        assert!(!e1.u_left_eval(2.5));
        assert!(e1.v_left_eval(2.5));

        let e2 = Extent2d::from_bounds(4.0, 0.0, 10.0, 8.0);
        assert_eq!(
            e1.point_map_to_domain(p(2.0, 3.0), &e2, false).unwrap(),
            p(7.0, 4.0)
        );
    }

    #[test]
    fn set_min_max_rejects_inverted() {
        let mut e = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        assert!(e.set_min_max(p(2.0, 0.0), p(1.0, 1.0)).is_err());
        assert!(e.set_min_max_coords(0.0, 2.0, 1.0, 1.0).is_err());
        assert_eq!(e, Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0));
    }

    #[test]
    fn unbounded_ends_do_not_expand() {
        let mut e = Extent2d::from_bounds(-INFINITE_PARAMETER, 0.0, 1.0, INFINITE_PARAMETER);
        assert_eq!(
            e.boundary_types(),
            [BoundaryType::UnboundedMin, BoundaryType::UnboundedMax]
        );
        assert!(!e.is_bounded());
        e.expand_absolute(1.0);
        assert_eq!(
            e,
            Extent2d::from_bounds(-INFINITE_PARAMETER, -1.0, 2.0, INFINITE_PARAMETER)
        );
    }

    #[test]
    fn point_boundaries_and_distance() {
        let e = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        assert_eq!(e.point_boundaries(p(0.0, 1.0), EFF_ZERO), SS_UMIN | SS_VMAX);
        assert_eq!(e.point_boundaries(p(0.5, 0.5), EFF_ZERO), SS_NONE);
        assert_eq!(e.contains_point_dist(p(4.0, 5.0), 0.0), (false, 5.0));
        assert_eq!(e.contains_point_dist(p(0.5, 0.5), 0.0), (true, 0.0));
    }

    #[test]
    fn inversion_of_degenerate_side() {
        let e = Extent2d::from_bounds(0.0, 0.0, 0.0, 1.0);
        assert_eq!(e.inversion(p(0.0, 0.5), EFF_ZERO).unwrap(), p(1.0, 0.5));
        let outside = e.inversion(p(2.0, 0.5), EFF_ZERO).unwrap_err();
        assert_eq!(
            outside.geom_failure(),
            Some(&crate::error::geom::GeomFailure::PointOutsideExtent { u: 2.0, v: 0.5 })
        );
        assert_eq!(outside.upstream_status(), Some(crate::error::SM_ERR));
        let mapped = e
            .point_map_to_domain(
                p(2.0, 0.5),
                &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
                false,
            )
            .unwrap_err();
        assert_eq!(mapped.geom_failure(), outside.geom_failure());
        assert_eq!(mapped.upstream_status(), Some(crate::error::SM_ERR));
    }

    #[test]
    fn scaled_zero_of_extent() {
        let e = Extent2d::from_bounds(-3.0, 1.0, 2.0, 1.0);
        assert_eq!(e.scaled_zero(), EFF_ZERO * 4.0);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
