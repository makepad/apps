
    use super::*;
    use crate::math::det;

    #[test]
    fn audit_483_singularity_alignment_skips_a_failed_angle() {
        let s = plane();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let k = Kernel::default();
        let si = SurfaceIntersector::new(&k, &s, &d, &s, &d, false).unwrap();
        let mut point = TsectPnt::new();
        point.surface_pv[0] = eval(Vec3::X, Vec3::Y, Vec3::ZERO, Vec3::ZERO, Vec3::ZERO);
        point.surface_pv[1] = eval(Vec3::X, Vec3::Y, Vec3::Z, Vec3::ZERO, Vec3::ZERO);
        let result =
            si.adv_compute_singularity_point([Point2::ZERO; 2], &mut point, Some(Vec3::ZERO));
        // fork e7ebc8d (`ALIGN_DIR_WITH_PREVIOUS_POINT`): without an angle nothing is
        // aligned
        result.unwrap();
        assert_eq!(point.point_type, IntersectionPointType::TangentCurve);
    }

    #[test]
    /// fork e7ebc8d (`ALIGN_DIR_WITH_PREVIOUS_POINT`): a direction without an angle to
    /// the previous one is left as it is, and the trace goes on.
    fn audit_483_alignment_skips_failed_angles_without_flipping() {
        for (current, previous) in [
            (Vec3::ZERO, Vec3::X),
            (Vec3::X, Vec3::ZERO),
            (Vec3::X * 1e-30, Vec3::X),
        ] {
            let mut point = TsectPnt::new();
            *point.crv_deriv_mut() = current;
            assert!(current.angle_between(previous).is_err());
            align_with_previous(&mut point, Some(previous), 0.01);
            assert_eq!(point.crv_deriv(), current);
        }
        let mut point = TsectPnt::new();
        *point.crv_deriv_mut() = Vec3::X;
        align_with_previous(&mut point, Some(-Vec3::X), 0.01);
        assert_eq!(point.crv_deriv(), -Vec3::X);
        *point.crv_deriv_mut() = Vec3::ZERO;
        align_with_previous(&mut point, None, 0.01);
        *point.crv_deriv_mut() = Vec3::X * 1e300;
        align_with_previous(&mut point, Some(Vec3::X), 0.01);
        assert_eq!(point.crv_deriv(), Vec3::X * 1e300);
    }

    use crate::geom::vector2d::Vec2;
    use crate::surface::plane::Plane;

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct H;
    impl SolutionObject for H {
        fn kind(&self) -> crate::geom::solution_array::ObjectKind {
            crate::geom::solution_array::ObjectKind::Surface
        }
    }

    fn plane() -> Surface {
        Surface::from(Plane::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ))
    }

    fn eval(du: Vec3, dv: Vec3, duu: Vec3, duv: Vec3, dvv: Vec3) -> [[Vec3; 3]; 3] {
        let n = du.cross(dv).unitize().unwrap();
        let z = Vec3::new(0.0, 0.0, 0.0);
        [[z, dv, dvv], [du, duv, Vec3::UNDEF], [duu, Vec3::UNDEF, n]]
    }

    /// The plane `y = 0.5`, `(u, v)` in `[0, 1]^2` at `(u, 0.5, v - 0.5)`: it meets
    /// [`plane`] (`z = 0`) at right angles in the line `(x, 0.5, 0)`, `x` in `[0, 1]`,
    /// which is `(u, v) = (x, 0.5)` on both.
    fn wall() -> Surface {
        Surface::from(Plane::new(
            Vec3::new(0.0, 0.5, -0.5),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec2::new(1.0, 1.0),
            &Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0),
        ))
    }

    /// WR-80: a tangent start point that already lies on a found curve gives
    /// `TraceCurve` nothing to add, so the curve stays empty and open (`curve_is_closed`
    /// keeps what the last trace left, here the initial `false`) in the direction it
    /// started in, from an unbounded start point: the trace-back condition of
    /// `FindInteriorCurves` holds. Reversing the empty curve is `SM_ERR_NULL_POINTER`,
    /// which failed the whole intersection; an empty trace is not traced back.
    #[test]
    fn tangent_start_on_a_found_curve_is_not_traced_back() {
        let k = &Kernel::default();
        let (a, b) = (plane(), wall());
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut si: AdvSurfaceIntersector<'_, '_, H> =
            AdvSurfaceIntersector::new(k, &a, &d, &b, &d, false).unwrap();
        // a single point curve already found at (0.5, 0.5, 0), on the line
        let at = Vec3::new(0.5, 0.5, 0.0);
        let found = [Curve::from(
            BSplineCurve::create_degenerate_curve(3, at).unwrap(),
        )];
        let mut p = TsectPnt::new();
        p.point_type = IntersectionPointType::TangentPoint;
        p.curve_pv[0] = at;
        let start = si.base.alloc_point(p);
        assert!(!si.base.point(start).unwrap().is_bounded());
        assert_eq!(si.base.curve_trace_direction, 1.0);
        si.base.start_point = Some(start);

        let r = trace_both_ways(k, &mut si.base, start, &found);
        assert!(r.is_ok(), "the empty trace is traced back: {r:?}");
        assert!(si.base.curve_points().is_empty());
        assert!(!si.base.curve_is_closed);
        assert_eq!(si.base.curve_trace_direction, 1.0);
    }

    /// A crossing start point inside both domains is traced both ways: from
    /// `(0.5, 0.5, 0)` on the line `(x, 0.5, 0)` where [`plane`] and [`wall`] meet, the
    /// curve reaches both ends, `x = 0` and `x = 1`, its points on the line and in order
    /// along the first trace's direction (the start point's `crv_deriv`). The direction
    /// stays negated, as upstream leaves it.
    #[test]
    fn crossing_start_is_traced_both_ways() {
        let k = &Kernel::default();
        let (a, b) = (plane(), wall());
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut si: AdvSurfaceIntersector<'_, '_, H> =
            AdvSurfaceIntersector::new(k, &a, &d, &b, &d, false).unwrap();
        let start = si.base.alloc_point(TsectPnt::zeroed());
        si.base.curve_trace_direction = 1.0;
        let mid = Point2::new(0.5, 0.5);
        compute_point_values(k, &mut si.base, [mid, mid], start).unwrap();
        assert_eq!(
            si.base.point(start).unwrap().point_type,
            IntersectionPointType::Crossing
        );
        si.base.start_point = Some(start);
        let forward_x = si.base.point(start).unwrap().crv_deriv().x;
        assert!(forward_x.abs() > 0.5, "{forward_x}");

        trace_both_ways(k, &mut si.base, start, &[]).unwrap();
        assert_eq!(si.base.curve_trace_direction, -1.0);
        let xs: Vec<f64> = si
            .base
            .curve_points()
            .iter()
            .map(|&id| si.base.point(id).unwrap().crv_pos().x)
            .collect();
        let lo = xs.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = xs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        assert!(lo < 1e-6 && hi > 1.0 - 1e-6, "{xs:?}");
        let in_order = if forward_x > 0.0 {
            xs.windows(2).all(|w| w[1] > w[0])
        } else {
            xs.windows(2).all(|w| w[1] < w[0])
        };
        assert!(in_order, "{xs:?} against crv_deriv.x {forward_x}");
        for &id in si.base.curve_points() {
            let q = si.base.point(id).unwrap().crv_pos();
            assert!(
                (q.y - 0.5).abs() < 1e-9 && q.z.abs() < 1e-9,
                "{q:?} is off the line"
            );
        }
    }

    /// #27461 (a review finding on #27932): the start points go unsolved only for two surfaces whose
    /// met leaf pairs are all proved apart, never in a self intersection. There the pairs
    /// whose domains overlap, touch or neighbour across the closure are rejected before the
    /// hull test, so "every tested pair apart" does not cover the surface, and a start may
    /// still lead Newton to a crossing among the rejected pairs. Before, a self intersection
    /// skipped its starts on the same flag.
    #[test]
    fn only_two_surfaces_proved_apart_skip_their_start_points() {
        let k = &Kernel::default();
        let s = plane();
        let other = plane();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut itself: AdvSurfaceIntersector<'_, '_, H> =
            AdvSurfaceIntersector::new(k, &s, &d, &s, &d, false).unwrap();
        let mut two: AdvSurfaceIntersector<'_, '_, H> =
            AdvSurfaceIntersector::new(k, &s, &d, &other, &d, false).unwrap();
        assert!(itself.base.doing_self_intersection && !two.base.doing_self_intersection);
        for si in [&mut itself, &mut two] {
            si.all_pairs_apart = false;
            assert!(!si.skips_start_points());
        }
        itself.all_pairs_apart = true;
        two.all_pairs_apart = true;
        assert!(
            !itself.skips_start_points(),
            "a self intersection skipped its start points"
        );
        assert!(two.skips_start_points());
    }

    #[test]
    fn construct_defaults() {
        let k = &Kernel::default();
        let s = plane();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let si: AdvSurfaceIntersector<'_, '_, H> =
            AdvSurfaceIntersector::new(k, &s, &d, &s, &d, false).unwrap();
        assert_eq!(si.closest_value(), BIG_DOUBLE);
        assert!(si.separate_gauss_maps());
        assert_eq!(si.solver.num_trees, 2);
        assert_eq!(si.solver.solution_requested, SolutionRequested::Nodes);
        assert!(si.is_kind_of(TYPE));
        assert!(!si.is_kind_of(7));
    }

    #[test]
    fn solve_depth_guard_rejects_before_touching_branch_state() {
        let s = plane();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let mut tree = crate::geom::tree::Tree::new(None);
        for _ in 0..global_solver::MAX_SOLVE_DEPTH {
            tree.add_node(TreeNode::new());
        }
        let k = &Kernel::default();
        let mut si: AdvSurfaceIntersector<'_, '_, H> =
            AdvSurfaceIntersector::new(k, &s, &d, &s, &d, false).unwrap();
        si.solver.trees[0] = Some(&tree);
        si.solve_depth = global_solver::MAX_SOLVE_DEPTH + 1;
        si.separate_gauss_maps = false;
        assert!(matches!(
            si.solve_branch(&[None; global_solver::MAX_SOLVER_TREES]),
            Err(SolidError::InvalidInput { .. })
        ));
        assert_eq!(si.solve_depth, global_solver::MAX_SOLVE_DEPTH + 1);
        assert!(!si.separate_gauss_maps);
    }

    #[test]
    fn dupin_kinds() {
        let k = &Kernel::default();
        let s = plane();
        let d = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let si: AdvSurfaceIntersector<'_, '_, H> =
            AdvSurfaceIntersector::new(k, &s, &d, &s, &d, false).unwrap();
        let x = Vec3::new(1.0, 0.0, 0.0);
        let y = Vec3::new(0.0, 1.0, 0.0);
        let z = Vec3::new(0.0, 0.0, 1.0);
        let zero = Vec3::new(0.0, 0.0, 0.0);
        // bowl: one ellipse above
        let mut e = eval(x, y, z, zero, z * 2.0);
        let dp = si.make_dupin(&mut e, z).unwrap();
        assert_eq!(dp.above.len(), 1);
        assert!(dp.below.is_empty());
        // saddle: 2 above, 2 below
        let mut e = eval(x, y, z, zero, -z);
        let dp = si.make_dupin(&mut e, z).unwrap();
        assert_eq!((dp.above.len(), dp.below.len()), (2, 2));
        // cylinder: two lines
        let mut e = eval(x, y, z, zero, zero);
        let dp = si.make_dupin(&mut e, -z).unwrap();
        assert_eq!((dp.above.len(), dp.below.len()), (0, 2));
        // plane: nothing
        let mut e = eval(x, y, zero, zero, zero);
        let dp = si.make_dupin(&mut e, z).unwrap();
        assert!(dp.above.is_empty() && dp.below.is_empty());
    }

    #[test]
    fn plane_against_saddle_is_singular() {
        let k = &Kernel::default();
        let s = plane();
        let d = Extent2d::from_bounds(-1.0, -1.0, 1.0, 1.0);
        let mut si: AdvSurfaceIntersector<'_, '_, H> =
            AdvSurfaceIntersector::new(k, &s, &d, &s, &d, false).unwrap();
        let x = Vec3::new(1.0, 0.0, 0.0);
        let y = Vec3::new(0.0, 1.0, 0.0);
        let z = Vec3::new(0.0, 0.0, 1.0);
        let zero = Vec3::new(0.0, 0.0, 0.0);
        let mut p = TsectPnt::new();
        p.surface_pv[0] = eval(x, y, zero, zero, zero);
        p.surface_pv[1] = eval(x, y, z, zero, -z);
        *p.crv_pos_mut() = zero;
        *p.uv_pos_mut(SrfIndex::First) = Point2::new(0.0, 0.0);
        *p.uv_pos_mut(SrfIndex::Second) = Point2::new(0.0, 0.0);
        let id = si.base.alloc_point(p);
        si.compute_singularity_point([Point2::new(0.0, 0.0); 2], id, None)
            .unwrap();
        let p = si.base.point(id).unwrap();
        assert_eq!(p.point_type, IntersectionPointType::Singularity);
        assert!((p.crv_deriv().length() - 1.0).abs() < 1e-12);
    }

    /// The plane-vs-saddle singular directions of
    /// [`plane_against_saddle_is_singular`] for `curve_trace_direction = -1`, in the
    /// order `ComputeSingularityPoint` stores them: `-x - y`, `x + y`, `-x + y`,
    /// `x - y` (the two asymptotic directions of the saddle and their negations).
    const SING: f64 = core::f64::consts::FRAC_1_SQRT_2;

    /// Runs the production start-point path (`compute_singularity_point` with an arena
    /// previous point) using supplied plane-vs-saddle differential values at the origin.
    /// The surfaces provide the domains; their cached point derivatives are set below
    /// rather than obtained by evaluating a modeled saddle. Returns the point's type
    /// and selected curve derivative.
    fn singular_start(k: &Kernel, domain1: Extent2d, prev: Vec3) -> (IntersectionPointType, Vec3) {
        let s = plane();
        let domain2 = Extent2d::from_bounds(-1.0, -1.0, 1.0, 1.0);
        // `from_fillet_intersector` keeps the given domains: the plane's natural domain
        // is [0, 1]^2, and the point sits on the u = 0 and v = 0 edges the test varies.
        let mut si: AdvSurfaceIntersector<'_, '_, H> =
            AdvSurfaceIntersector::new(k, &s, &domain1, &s, &domain2, true).unwrap();
        // The stored order above is the one for -1.
        si.base.curve_trace_direction = -1.0;
        let x = Vec3::new(1.0, 0.0, 0.0);
        let y = Vec3::new(0.0, 1.0, 0.0);
        let z = Vec3::new(0.0, 0.0, 1.0);
        let zero = Vec3::new(0.0, 0.0, 0.0);
        let mut p = TsectPnt::new();
        p.surface_pv[0] = eval(x, y, zero, zero, zero);
        p.surface_pv[1] = eval(x, y, z, zero, -z);
        *p.crv_pos_mut() = zero;
        *p.uv_pos_mut(SrfIndex::First) = Point2::new(0.0, 0.0);
        *p.uv_pos_mut(SrfIndex::Second) = Point2::new(0.0, 0.0);
        let mut prev_pnt = TsectPnt::new();
        *prev_pnt.crv_deriv_mut() = prev;
        let prev_id = si.base.alloc_point(prev_pnt);
        let id = si.base.alloc_point(p);
        si.compute_singularity_point([Point2::new(0.0, 0.0); 2], id, Some(prev_id))
            .unwrap();
        let p = si.base.point(id).unwrap();
        (p.point_type, p.crv_deriv())
    }

    #[test]
    fn singular_start_uses_the_only_inside_direction_when_fixed() {
        // Only +x +y points into the plane's [0, 1] x [0, 1] domain, and it is the
        // second stored direction: upstream leaves the result at the first (-x -y),
        // which points into neither domain.
        let domain1 = Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0);
        let inside = Vec3::new(SING, SING, 0.0);

        let on = singular_start(&Kernel::default(), domain1, inside);
        assert_eq!(on.0, IntersectionPointType::Singularity);
        assert!((on.1 - inside).length() < 1e-6, "fixed: {:?}", on.1);
    }

    #[test]
    fn singular_start_uses_the_nearest_first_inside_direction_when_fixed() {
        // The plane's [0, 1] x [-1, 1] domain holds +x +y and +x -y; the first inside
        // direction is +x +y and it is the nearest to the previous one.
        let domain1 = Extent2d::from_bounds(0.0, -1.0, 1.0, 1.0);
        let nearest = Vec3::new(SING, SING, 0.0);

        let on = singular_start(&Kernel::default(), domain1, nearest);
        assert!((on.1 - nearest).length() < 1e-6, "fixed: {:?}", on.1);
    }

    #[test]
    fn singular_start_still_takes_a_later_inside_direction_when_fixed() {
        // The first inside direction is +x +y, but +x -y is the nearest to the previous
        // one: the later-angle search must still replace the initial choice.
        let domain1 = Extent2d::from_bounds(0.0, -1.0, 1.0, 1.0);
        let later = Vec3::new(SING, -SING, 0.0);

        let on = singular_start(&Kernel::default(), domain1, later);
        assert!((on.1 - later).length() < 1e-6, "fixed: {:?}", on.1);
    }

    #[test]
    fn singular_start_keeps_the_first_direction_when_it_is_inside() {
        // With every direction inside, the first stored direction already is inside and
        // the nearest to the previous one, which is taken.
        let domain1 = Extent2d::from_bounds(-1.0, -1.0, 1.0, 1.0);
        let nearest = Vec3::new(-SING, -SING, 0.0);

        let on = singular_start(&Kernel::default(), domain1, nearest);
        assert_eq!(on.0, IntersectionPointType::Singularity);
        assert!((on.1 - nearest).length() < 1e-6, "fixed: {:?}", on.1);
    }

    #[test]
    fn add_sing_dir_dedupes_and_bounds() {
        let mut dirs = [Vec3::UNDEF; MAX_SING_DIRS];
        let mut n = 0;
        let x = Vec3::new(1.0, 0.0, 0.0);
        add_sing_dir(x, &mut n, &mut dirs).unwrap();
        add_sing_dir(x, &mut n, &mut dirs).unwrap();
        assert_eq!(n, 1);
        for i in 1..8 {
            let a = f64::from(i) * 0.7;
            add_sing_dir(Vec3::new(det::cos(a), det::sin(a), 0.0), &mut n, &mut dirs).unwrap();
        }
        assert_eq!(n, 8);
        assert!(add_sing_dir(Vec3::new(0.0, 0.0, 1.0), &mut n, &mut dirs).is_err());
    }

    /// Two rounds of radius 2 touching at a knife edge's top (#2695) cross in branches
    /// 2 atan(1 / sqrt(21)) = 24.6 degrees apart: two directions, not one.
    #[test]
    fn add_sing_dir_keeps_close_branches() {
        let mut dirs = [Vec3::UNDEF; MAX_SING_DIRS];
        let mut n = 0;
        let a = det::atan(1.0_f64 / 21.0_f64.sqrt());
        add_sing_dir(Vec3::new(det::cos(a), det::sin(a), 0.0), &mut n, &mut dirs).unwrap();
        add_sing_dir(Vec3::new(det::cos(a), -det::sin(a), 0.0), &mut n, &mut dirs).unwrap();
        assert_eq!(n, 2);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
