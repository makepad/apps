
    use super::*;
    use crate::math::BOUNDED_INFINITE_PARAM;

    fn p(x: f64, y: f64, z: f64) -> Point3 {
        Vec3::new(x, y, z)
    }

    #[test]
    fn finite_point_bounds_are_tight_and_the_center_does_not_overflow() {
        let finite = [p(8.0, -2.0, 3.0), p(4.0, 6.0, 11.0), p(5.0, 0.0, 2.0)];
        assert_eq!(
            Extent3d::point_bounds_center(finite),
            Some(p(6.0, 2.0, 6.5))
        );
        assert_eq!(Extent3d::point_bounds_center([p(f64::NAN, 0.0, 0.0)]), None);
        let large = p(f64::MAX, -f64::MAX, 0.0);
        assert_eq!(Extent3d::point_bounds_center([large, large]), Some(large));
    }

    /// An endless line meets a box it runs through, one that grazes a side within the given
    /// share of the box's size, and never one that passes farther off, a zero direction or a
    /// fresh box.
    #[test]
    fn a_line_meets_a_box_it_runs_through_or_grazes_within_the_share() {
        let e = Extent3d::from_points(p(0.0, 0.0, 0.0), p(20.0, 20.0, 10.0));
        let up = p(0.0, 0.0, 1.0);
        assert!(
            e.meets_line(p(10.0, 10.0, -5.0), up, 1e-6),
            "through the middle"
        );
        assert!(e.meets_line(p(20.0, 10.0, 0.0), up, 1e-6), "along a side");
        assert!(
            e.meets_line(p(20.0 + 1e-6, 10.0, 0.0), up, 1e-6),
            "a millionth off"
        );
        assert!(!e.meets_line(p(20.1, 10.0, 0.0), up, 1e-6), "farther off");
        assert!(
            !e.meets_line(p(10.0, 10.0, 0.0), Vec3::ZERO, 1e-6),
            "no direction"
        );
        let mut fresh = e;
        fresh.init();
        assert!(
            !fresh.meets_line(p(10.0, 10.0, 0.0), up, 1e-6),
            "a fresh box"
        );
    }

    /// The farthest point of a box from a point is its farthest corner, from inside, from
    /// outside and from a corner itself.
    #[test]
    fn the_largest_distance_to_a_point_is_to_the_farthest_corner() {
        let e = Extent3d::from_points(p(-1.0, 0.0, 2.0), p(3.0, 5.0, 4.0));
        for at in [
            p(0.0, 1.0, 3.0),
            p(10.0, -2.0, 0.0),
            p(-1.0, 0.0, 2.0),
            p(1.0, 2.5, 3.0),
        ] {
            let want = e
                .corners()
                .iter()
                .map(|c| (*c - at).length())
                .fold(0.0, f64::max);
            assert!((e.max_distance_to_point(at) - want).abs() < 1e-12, "{at:?}");
        }
        assert!((e.max_distance_to_point(p(-1.0, 0.0, 2.0)) - e.max_distance(&e)).abs() < 1e-12);
    }

    /// A box's reach along a direction runs from its lowest corner to its highest, each axis
    /// taking the bound on its side, along an axis, a slanted direction, one pointing back, a
    /// longer one and from an origin inside the box.
    #[test]
    fn the_span_along_a_direction_runs_from_the_lowest_corner_to_the_highest() {
        let e = Extent3d::from_points(p(-1.0, 0.0, 2.0), p(3.0, 5.0, 4.0));
        for (origin, direction, want) in [
            (p(0.0, 0.0, 0.0), p(0.0, 0.0, 1.0), [2.0, 4.0]),
            (p(0.0, 0.0, 0.0), p(0.6, 0.0, -0.8), [-3.8, 0.2]),
            (p(1.0, 1.0, 1.0), p(-1.0, 0.0, 0.0), [-2.0, 2.0]),
            (p(1.0, 1.0, 1.0), p(1.0, 2.0, 2.0), [-2.0, 16.0]),
        ] {
            let got = e.span_along(origin, direction);
            let corners = e.corners().map(|c| c.distance_along(origin, direction));
            let lowest = corners.iter().copied().fold(f64::INFINITY, f64::min);
            let highest = corners.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            for (a, b) in [
                (got[0], want[0]),
                (got[1], want[1]),
                (lowest, want[0]),
                (highest, want[1]),
            ] {
                assert!((a - b).abs() < 1e-12, "{direction:?}: {got:?} vs {want:?}");
            }
        }
    }

    /// upstream `my_test_extent3d` (`tests/prog_test/src/smCurveTest.cpp`).
    #[test]
    fn upstream_my_test_extent3d() {
        let (v1, v2) = (p(1.0, 1.0, 1.0), p(2.0, 2.0, 1.0));
        let e1 = Extent3d::from_points(v1, v2);
        assert_eq!(e1.min(), v1);
        assert_eq!(Extent3d::from_point(v2).max(), v2);
        let mut e4 = Extent3d::new();
        assert!(e4.is_init() && e4.has_negative_volume());
        let (v3, v4, v5) = (p(6.0, 6.0, 6.0), p(5.0, 5.0, 5.0), p(7.0, 7.0, 7.0));
        e4.add_point(v3);
        e4.add_point(v4);
        e4.add_point(v5);
        assert_eq!((e4.min(), e4.max()), (v4, v5));
        let mut e5 = Extent3d::new();
        e5.set_min_max(v4, v5).unwrap();
        let e6 = Extent3d::from_points(-v5, -v4);
        assert!(e5.are_disjoint(&e6, 0.0));
        let u = e5.union(&e6);
        assert_eq!((u.min(), u.max()), (-v5, v5));
        let e7 = Extent3d::from_points(v4, v5);
        assert_eq!(e4.intersect(&e7).unwrap(), e7);
        assert!(e5.intersect(&e6).is_err());
    }

    #[test]
    fn swap_and_setters() {
        let e = Extent3d::from_points(p(3.0, -1.0, 2.0), p(1.0, 4.0, -2.0));
        assert_eq!(e.min(), p(1.0, -1.0, -2.0));
        assert_eq!(e.max(), p(3.0, 4.0, 2.0));
        let mut f = e;
        assert!(f.set_min_max(p(1.0, 0.0, 0.0), p(0.0, 1.0, 1.0)).is_err());
        assert_eq!(f, e);
        assert!(f.set_u_min(5.0).is_err());
        f.set_u_max(10.0).unwrap();
        f.set_u_min(5.0).unwrap();
        assert!(f.set_v_max(-3.0).is_err());
        f.set_v_min(4.0).unwrap();
        assert_eq!(f.min(), p(5.0, 4.0, -2.0));
        assert_eq!(f.min_at(7), 0.0);
        assert_eq!(f.max_at(2), 2.0);
    }

    #[test]
    fn evaluate_exact_ends_and_corners() {
        let e = Extent3d::from_points(p(0.1, 0.2, 0.3), p(0.7, 1.9, 2.3));
        assert_eq!(e.evaluate(1.0, 1.0, 1.0), e.max());
        assert_eq!(e.corners()[3], p(0.7, 1.9, 0.3));
        let edges = e.edges();
        assert_eq!(edges[23], p(0.7, 1.9, 0.3));
        let (pts, nrm) = e.planes();
        assert_eq!((pts[4], nrm[4]), (e.max(), p(0.0, -1.0, 0.0)));
    }

    #[test]
    fn distances() {
        let a = Extent3d::from_points(p(0.0, 0.0, 0.0), p(1.0, 1.0, 1.0));
        let b = Extent3d::from_points(p(4.0, 5.0, 1.0), p(6.0, 6.0, 2.0));
        assert_eq!(a.min_distance_squared(&b), 9.0 + 16.0);
        assert_eq!(a.min_distance(&b), 5.0);
        assert_eq!(a.max_distance_squared(&b), 36.0 + 36.0 + 4.0);
        assert_eq!(a.min_distance(&a), 0.0);
    }

    #[test]
    fn line_intersections() {
        let e = Extent3d::from_points(p(0.0, 0.0, 0.0), p(1.0, 1.0, 1.0));
        let hit = e
            .intersect_line(p(-1.0, 0.5, 0.5), p(1.0, 0.0, 0.0))
            .unwrap();
        assert_eq!(
            hit,
            LineHit::Through {
                enter: 1.0,
                exit: 2.0
            }
        );
        assert_eq!(
            e.intersect_line(p(-1.0, 2.0, 0.5), p(1.0, 0.0, 0.0))
                .unwrap(),
            LineHit::Miss
        );
        let graze = e
            .intersect_line(p(0.0, 0.0, 0.0), p(1.0, -1.0, 0.0))
            .unwrap();
        assert_eq!(graze.count(), 1);
        assert!(e.intersect_line(p(0.0, 0.0, 0.0), Vec3::ZERO).is_err());
    }

    #[test]
    fn bounded_and_approximation() {
        let mut e = Extent3d::new();
        e.set_unbounded();
        assert!(!e.is_bounded() && !e.any_bounds());
        let a = e.approximate_unbounded(None, BOUNDED_INFINITE_PARAM);
        assert_eq!(a.min(), p(-33.0, -33.0, -33.0));
        let half = Extent3d::from_bounds(-INFINITE_PARAMETER, 0.0, 0.0, 2.0, 1.0, 1.0);
        assert_eq!(
            half.boundary_types(),
            [
                BoundaryType::UnboundedMin,
                BoundaryType::Bounded,
                BoundaryType::Bounded
            ]
        );
        assert!(half.any_bounds());
        let (a, x) = half.approximate_unbounded_expanded(None, 10.0);
        assert_eq!((a.u_min(), a.u_max()), (-18.0, 2.0));
        let x = x.unwrap();
        assert_eq!(x.u_min(), -18.0 - 10.0 / 12.0);
        // A bounded extent is copied unchanged.
        let b = Extent3d::from_points(p(0.0, 0.0, 0.0), p(1.0, 2.0, 3.0));
        assert_eq!(b.approximate_unbounded(None, 1.0), b);
    }

    #[test]
    fn sphere_and_cone() {
        let a = Extent3d::from_points(p(0.0, 0.0, 0.0), p(2.0, 2.0, 2.0));
        let s = a.sphere_bound();
        assert_eq!(s.center, p(1.0, 1.0, 1.0));
        assert_eq!(s.min_radius, 1.0);
        let (axis, ang) = a.cone_bound_to(&a).unwrap();
        assert_eq!((axis, ang), (Vec3::Z, PI));
        let far = Extent3d::from_points(p(100.0, 0.0, 0.0), p(102.0, 2.0, 2.0));
        let (axis, ang) = a.cone_bound_to(&far).unwrap();
        assert_eq!(axis, p(100.0, 0.0, 0.0));
        assert!(ang > 0.0 && ang < 0.1);
    }

    #[test]
    fn predicates() {
        let e = Extent3d::from_points(p(0.0, 0.0, 0.0), p(1.0, 1.0, 1.0));
        assert!(e.contains_point(p(1.0 + 1e-13, 0.5, 0.5), 1e-12));
        assert!(!e.contains_point(p(1.1, 0.5, 0.5), 0.0));
        // Upstream bug kept: one end inside is enough.
        assert!(e.contains_line_seg(p(0.5, 0.5, 0.5), p(9.0, 9.0, 9.0), 0.0));
        let (on, bn) = e.is_point_on_boundary(p(0.0, 1.0, 0.5), EFF_ZERO);
        assert!(on);
        assert_eq!(bn, p(1.0, -1.0, 0.0));
        assert!(Extent3d::from_point(p(1.0, 1.0, 1.0)).is_point_sized(EFF_ZERO));
        assert!(e.is_contained_by(&e, 0.0));
        assert!(e.is_defined());
        let mut g = e;
        g.expand_absolute(1.0);
        assert_eq!(g.min(), p(-1.0, -1.0, -1.0));
        g.expand_relative(0.5);
        assert_eq!(g.max(), p(3.5, 3.5, 3.5));
        assert_eq!(g.max_length(), 6.0);
        assert_eq!(g.max_dimension(), 3.5);
        assert_eq!(e.mid(), p(0.5, 0.5, 0.5));
    }

    /// Upstream's literal two-step `SmExtent3d::ApproximateUnbounded` axis evaluation
    /// (`SmExtent3d.cpp:1784-1849`), which mutates `sMin` in place before computing `sMax`.
    fn upstream_mutated_approx_axis(
        ty: BoundaryType,
        min: f64,
        max: f64,
        center: Option<f64>,
        c: f64,
        h: f64,
    ) -> (f64, f64) {
        let max_near_center = center.is_none_or(|pc| max < pc + h);
        let min_near_center = center.is_none_or(|pc| min > pc - h);
        let new_min = match (ty, center) {
            (BoundaryType::UnboundedMin, Some(pc)) if !max_near_center => pc - h,
            (BoundaryType::UnboundedMin, _) => max - 2.0 * h,
            (BoundaryType::UnboundedMax, Some(pc)) if !min_near_center => pc - h,
            (BoundaryType::Unbounded, _) => c - h,
            (BoundaryType::UnboundedMax | BoundaryType::Bounded | BoundaryType::Unknown, _) => min,
        };
        let new_min_near_center = center.is_none_or(|pc| new_min > pc - h);
        let new_max = match (ty, center) {
            (BoundaryType::UnboundedMin, Some(pc)) if !max_near_center => pc + h,
            (BoundaryType::UnboundedMax, Some(pc)) if !new_min_near_center => pc + h,
            (BoundaryType::UnboundedMax, _) => new_min + 2.0 * h,
            (BoundaryType::Unbounded, _) => c + h,
            (BoundaryType::UnboundedMin | BoundaryType::Bounded | BoundaryType::Unknown, _) => max,
        };
        (new_min, new_max)
    }

    fn same_bits(a: f64, b: f64) -> bool {
        (a.is_nan() && b.is_nan()) || a.to_bits() == b.to_bits()
    }

    #[test]
    fn wr4_unbounded_max_center_regimes_and_expanded() {
        // 1. center = None: keeps original min, max = min + 2*h, expanded pushes max by h/12.
        let e = Extent3d::from_bounds(-5.0, 1.0, -2.0, INFINITE_PARAMETER, 3.0, 4.0);
        let (a, x) = e.approximate_unbounded_expanded(None, 10.0);
        assert_eq!(a, Extent3d::from_bounds(-5.0, 1.0, -2.0, 15.0, 3.0, 4.0));
        assert_eq!(e.approximate_unbounded(None, 10.0), a);
        assert_eq!(
            x,
            Some(Extent3d::from_bounds(
                -5.0,
                1.0,
                -2.0,
                15.0 + 10.0 / 12.0,
                3.0,
                4.0
            ))
        );

        // 2. center = Some(pc) with min > pc - h (-5.0 > -10.0): keeps original min.
        let (a, x) = e.approximate_unbounded_expanded(Some(p(0.0, 50.0, 50.0)), 10.0);
        assert_eq!(a, Extent3d::from_bounds(-5.0, 1.0, -2.0, 15.0, 3.0, 4.0));
        assert_eq!(
            x,
            Some(Extent3d::from_bounds(
                -5.0,
                1.0,
                -2.0,
                15.0 + 10.0 / 12.0,
                3.0,
                4.0
            ))
        );

        // 3. center = Some(pc) with min == pc - h (-10.0 == -10.0): focuses on [pc - h, pc + h].
        let tie = Extent3d::from_bounds(-10.0, 1.0, -2.0, INFINITE_PARAMETER, 3.0, 4.0);
        let (a, x) = tie.approximate_unbounded_expanded(Some(p(0.0, 50.0, 50.0)), 10.0);
        assert_eq!(a, Extent3d::from_bounds(-10.0, 1.0, -2.0, 10.0, 3.0, 4.0));
        assert_eq!(
            x,
            Some(Extent3d::from_bounds(
                -10.0,
                1.0,
                -2.0,
                10.0 + 10.0 / 12.0,
                3.0,
                4.0
            ))
        );

        // 4. center = Some(pc) with min < pc - h (-100.0 < -6.0): focuses on [pc - h, pc + h].
        let deep = Extent3d::from_bounds(-100.0, 1.0, -2.0, INFINITE_PARAMETER, 3.0, 4.0);
        let (a, x) = deep.approximate_unbounded_expanded(Some(p(4.0, 50.0, 50.0)), 10.0);
        assert_eq!(a, Extent3d::from_bounds(-6.0, 1.0, -2.0, 14.0, 3.0, 4.0));
        assert_eq!(
            x,
            Some(Extent3d::from_bounds(
                -6.0,
                1.0,
                -2.0,
                14.0 + 10.0 / 12.0,
                3.0,
                4.0
            ))
        );

        // 5. 1-ULP witness where `(pc - h) + 2*h != pc + h` (`pc = 1.0, h = 0.3`):
        // because `(pc - h) > (pc - h)` is false, both upstream's mutated-`sMin`
        // expression and `approx_axis` select `pc + h` directly.
        let (pc, h) = (1.0_f64, 0.3_f64);
        assert_ne!(((pc - h) + 2.0 * h).to_bits(), (pc + h).to_bits());
        let (lo_dir, hi_dir) = approx_axis(
            BoundaryType::UnboundedMax,
            -10.0,
            INFINITE_PARAMETER,
            Some(pc),
            pc,
            h,
        );
        let (lo_mut, hi_mut) = upstream_mutated_approx_axis(
            BoundaryType::UnboundedMax,
            -10.0,
            INFINITE_PARAMETER,
            Some(pc),
            pc,
            h,
        );
        assert_eq!(lo_dir.to_bits(), (pc - h).to_bits());
        assert_eq!(hi_dir.to_bits(), (pc + h).to_bits());
        assert_eq!(lo_dir.to_bits(), lo_mut.to_bits());
        assert_eq!(hi_dir.to_bits(), hi_mut.to_bits());
    }

    #[test]
    fn wr4_mixed_boundary_types_and_negative_half_size() {
        // X: UnboundedMin [-inf, 2], Y: UnboundedMax [-50, +inf], Z: Unbounded [-inf, +inf].
        let mixed = Extent3d::from_bounds(
            -INFINITE_PARAMETER,
            -50.0,
            -INFINITE_PARAMETER,
            2.0,
            INFINITE_PARAMETER,
            INFINITE_PARAMETER,
        );
        let (a0, x0) = mixed.approximate_unbounded_expanded(None, 12.0);
        assert_eq!(
            a0,
            Extent3d::from_bounds(-22.0, -50.0, -12.0, 2.0, -26.0, 12.0)
        );
        assert_eq!(
            x0,
            Some(Extent3d::from_bounds(-23.0, -50.0, -13.0, 2.0, -25.0, 13.0))
        );

        let (a1, x1) = mixed.approximate_unbounded_expanded(Some(p(-20.0, 5.0, 3.0)), 12.0);
        assert_eq!(
            a1,
            Extent3d::from_bounds(-32.0, -7.0, -9.0, -8.0, 17.0, 15.0)
        );
        assert_eq!(
            x1,
            Some(Extent3d::from_bounds(-33.0, -7.0, -10.0, -8.0, 18.0, 16.0))
        );

        // Bounded extent is returned unchanged even when a center is supplied.
        let bounded = Extent3d::from_points(p(-2.0, 0.0, 1.0), p(3.0, 4.0, 5.0));
        let (ab, xb) = bounded.approximate_unbounded_expanded(Some(p(100.0, 200.0, 300.0)), 12.0);
        assert_eq!(ab, bounded);
        assert_eq!(xb, Some(bounded));

        // Negative half_size: primary extent swaps per-axis via `from_points`, whereas
        // `SetMinMax` rejects the inverted expanded extent (`None`).
        let umax = Extent3d::from_bounds(3.0, 0.0, 0.0, INFINITE_PARAMETER, 1.0, 1.0);
        let (an0, xn0) = umax.approximate_unbounded_expanded(None, -6.0);
        assert_eq!(an0, Extent3d::from_bounds(-9.0, 0.0, 0.0, 3.0, 1.0, 1.0));
        assert_eq!(xn0, None);

        let (an1, xn1) = umax.approximate_unbounded_expanded(Some(p(0.0, 0.0, 0.0)), -6.0);
        assert_eq!(an1, Extent3d::from_bounds(-6.0, 0.0, 0.0, 6.0, 1.0, 1.0));
        assert_eq!(xn1, None);
    }

    #[test]
    fn wr4_approx_axis_bit_identical_to_mutated_min_across_ieee754() {
        let vals = [
            f64::NEG_INFINITY,
            -1.0e300,
            -INFINITE_PARAMETER,
            -100.0,
            -10.0,
            -1.0,
            -0.3,
            -1.0e-300,
            -0.0,
            0.0,
            1.0e-300,
            0.1,
            0.3,
            1.0 / 3.0,
            1.0,
            10.0,
            100.0,
            INFINITE_PARAMETER,
            1.0e300,
            f64::INFINITY,
            f64::NAN,
        ];
        let centers: Vec<Option<f64>> = core::iter::once(None)
            .chain(vals.into_iter().map(Some))
            .collect();

        for v in vals {
            for &center in &centers {
                let c = center.unwrap_or(0.0);
                for h in vals {
                    for (ty, min, max) in [
                        (BoundaryType::UnboundedMax, v, INFINITE_PARAMETER),
                        (BoundaryType::UnboundedMin, -INFINITE_PARAMETER, v),
                        (
                            BoundaryType::Unbounded,
                            -INFINITE_PARAMETER,
                            INFINITE_PARAMETER,
                        ),
                        (BoundaryType::Bounded, v, 5.0),
                        (BoundaryType::Unknown, v, 5.0),
                    ] {
                        let (lo_a, hi_a) = approx_axis(ty, min, max, center, c, h);
                        let (lo_b, hi_b) = upstream_mutated_approx_axis(ty, min, max, center, c, h);
                        assert!(
                            same_bits(lo_a, lo_b) && same_bits(hi_a, hi_b),
                            "mismatch for {ty:?} min={min} max={max} center={center:?} h={h}: \
                             direct=({lo_a}, {hi_a}) vs mutated=({lo_b}, {hi_b})"
                        );
                    }
                }
            }
        }

        // NaN coordinate / center / half_size through the public API neither panics nor diverges.
        let nan_ext = Extent3d::from_bounds(f64::NAN, 0.0, 0.0, INFINITE_PARAMETER, 1.0, 1.0);
        let (a_nan, x_nan) = nan_ext.approximate_unbounded_expanded(Some(p(2.0, 0.0, 0.0)), 5.0);
        assert_eq!(a_nan, Extent3d::from_bounds(-3.0, 0.0, 0.0, 7.0, 1.0, 1.0));
        assert_eq!(
            x_nan,
            Some(Extent3d::from_bounds(
                -3.0,
                0.0,
                0.0,
                7.0 + 5.0 / 12.0,
                1.0,
                1.0
            ))
        );
    }

    #[test]
    fn meets_ray_handles_hits_misses_interior_and_degenerate_boxes() {
        let b = Extent3d::from_bounds(0.0, 0.0, 0.0, 10.0, 10.0, 10.0);
        assert!(b.meets_ray(p(5.0, 5.0, 50.0), p(0.0, 0.0, -1.0), 1e-6));
        assert!(b.meets_ray(p(5.0, 5.0, 50.0), p(0.0, 0.0, -7.0), 1e-6));
        assert!(b.meets_ray(p(5.0, 5.0, 5.0), p(1.0, 0.0, 0.0), 1e-6));
        assert!(b.meets_ray(p(-10.0, -10.0, 5.0), p(1.0, 1.0, 0.0), 1e-6));
        // Grazing just outside the exact face is still kept within the conservative tolerance pad.
        assert!(b.meets_ray(p(10.05, 5.0, 50.0), p(0.0, 0.0, -1.0), 0.01));
        assert!(!b.meets_ray(p(5.0, 5.0, 50.0), p(0.0, 0.0, 1.0), 1e-6));
        assert!(!b.meets_ray(p(25.0, 5.0, 50.0), p(0.0, 0.0, -1.0), 1e-6));
        assert!(!Extent3d::new().meets_ray(p(5.0, 5.0, 50.0), p(0.0, 0.0, -1.0), 1e-6));
        // Non-finite inputs return true conservatively.
        let nan_box = Extent3d::from_bounds(f64::NAN, 0.0, 0.0, 10.0, 10.0, 10.0);
        assert!(nan_box.meets_ray(p(5.0, 5.0, 50.0), p(0.0, 0.0, -1.0), 1e-6));
        assert!(b.meets_ray(p(f64::NAN, 5.0, 50.0), p(0.0, 0.0, -1.0), 1e-6));
    }

    /// The entry is the distance along the ray to the padded box (the pad here is 1e-4, the
    /// floor), whatever the length of the direction; 0 from inside; `None` exactly where
    /// `meets_ray` is false; 0 for the inputs `meets_ray` keeps without clipping.
    #[test]
    fn ray_entry_is_the_distance_to_the_padded_box_and_agrees_with_meets_ray() {
        let b = Extent3d::from_bounds(0.0, 0.0, 0.0, 10.0, 10.0, 10.0);
        let near = |got: Option<f64>, want: f64| got.is_some_and(|t| (t - want).abs() < 1e-9);
        assert!(near(
            b.ray_entry(p(5.0, 5.0, 50.0), p(0.0, 0.0, -1.0), 1e-6),
            40.0 - 1e-4
        ));
        assert!(near(
            b.ray_entry(p(5.0, 5.0, 50.0), p(0.0, 0.0, -7.0), 1e-6),
            40.0 - 1e-4
        ));
        assert!(near(
            b.ray_entry(p(5.0, 5.0, 5.0), p(1.0, 0.0, 0.0), 1e-6),
            0.0
        ));
        // Along the diagonal of the xy plane: the corner (0, 0) is 10·√2 away, less the pad
        // along that diagonal.
        let diagonal = b.ray_entry(p(-10.0, -10.0, 5.0), p(1.0, 1.0, 0.0), 1e-6);
        assert!(near(diagonal, (10.0 - 1e-4) * 2.0_f64.sqrt()));
        for (o, d) in [
            (p(5.0, 5.0, 50.0), p(0.0, 0.0, 1.0)),
            (p(25.0, 5.0, 50.0), p(0.0, 0.0, -1.0)),
            (p(5.0, 5.0, 50.0), p(0.0, 0.0, -1.0)),
            (p(-10.0, -10.0, 5.0), p(1.0, 1.0, 0.0)),
            (p(f64::NAN, 5.0, 50.0), p(0.0, 0.0, -1.0)),
        ] {
            assert_eq!(
                b.ray_entry(o, d, 1e-6).is_some(),
                b.meets_ray(o, d, 1e-6),
                "{o:?} {d:?}"
            );
        }
        assert_eq!(
            Extent3d::new().ray_entry(p(5.0, 5.0, 50.0), p(0.0, 0.0, -1.0), 1e-6),
            None
        );
        assert_eq!(
            b.ray_entry(p(f64::NAN, 5.0, 50.0), p(0.0, 0.0, -1.0), 1e-6),
            Some(0.0)
        );
        let nan_box = Extent3d::from_bounds(f64::NAN, 0.0, 0.0, 10.0, 10.0, 10.0);
        assert_eq!(
            nan_box.ray_entry(p(5.0, 5.0, 50.0), p(0.0, 0.0, -1.0), 1e-6),
            Some(0.0)
        );
    }

    /// (#29324) A point is ruled out only past `reach` and the rounding margin on some axis; an
    /// empty box, numbers that are not finite and huge coordinates keep it.
    #[test]
    fn may_reach_point_rules_out_only_points_past_reach() {
        let b = Extent3d::from_bounds(0.0, 0.0, 0.0, 10.0, 10.0, 10.0);
        assert!(b.may_reach_point(p(5.0, 5.0, 5.0), 0.0));
        assert!(b.may_reach_point(p(11.0, 5.0, 5.0), 1.0));
        assert!(b.may_reach_point(p(11.0 + 1e-6, 5.0, 5.0), 1.0));
        assert!(!b.may_reach_point(p(11.1, 5.0, 5.0), 1.0));
        assert!(!b.may_reach_point(p(5.0, -1.1, 5.0), 1.0));
        assert!(!b.may_reach_point(p(5.0, 5.0, 12.0), 1.0));
        // Diagonally off a corner by more than `reach` but within it on each axis: kept.
        assert!(b.may_reach_point(p(10.9, 10.9, 10.9), 1.0));
        let inside_out = Extent3d::from_bounds(1.0, 0.0, 0.0, 0.0, 1.0, 1.0);
        assert!(inside_out.may_reach_point(p(50.0, 0.0, 0.0), 1.0));
        assert!(Extent3d::new().may_reach_point(p(50.0, 0.0, 0.0), 1.0));
        assert!(b.may_reach_point(p(f64::NAN, 50.0, 0.0), 1.0));
        assert!(b.may_reach_point(p(f64::INFINITY, 0.0, 0.0), 1.0));
        assert!(b.may_reach_point(p(50.0, 0.0, 0.0), f64::NAN));
        assert!(b.may_reach_point(p(50.0, 0.0, 0.0), -1.0));
        assert!(b.may_reach_point(p(1e101, 0.0, 0.0), 1.0));
        // The margin grows with the coordinates: 1e-6 of 1e6 is 1.
        let far = Extent3d::from_bounds(1e6, 0.0, 0.0, 1e6, 0.0, 0.0);
        assert!(far.may_reach_point(p(1e6 + 1.5, 0.0, 0.0), 0.5));
        assert!(!far.may_reach_point(p(1e6 + 1.6, 0.0, 0.0), 0.5));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
