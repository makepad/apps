
    use super::*;
    use crate::curve::hermite_curve::HermiteCurve;
    use crate::geom::local_solve_nd::EvalNFunctions;
    use crate::nurbs::b_spline_curve::NurbCircleParam;
    use crate::nurbs::nurbs_crv::allocate_nurb_curve;

    /// A degree 1 B-spline from `a` to `b`.
    fn bseg(a: [f64; 3], b: [f64; 3]) -> Curve {
        let mut cur = allocate_nurb_curve(1, 1, 3).unwrap();
        for (d, s) in cur.cpts_mut().iter_mut().zip([a, b]) {
            d.x = s[0];
            d.y = s[1];
            d.z = s[2];
            d.w = -f64::MAX;
        }
        cur.knots_mut().copy_from_slice(&[0.0, 0.0, 1.0, 1.0]);
        Curve::from(BSplineCurve::from_nurb(cur, 3, false))
    }

    fn hermite(p1: [f64; 3], d1: [f64; 3], p2: [f64; 3], d2: [f64; 3]) -> Curve {
        Curve::from(HermiteCurve::new(
            Vec3::from_array(p1),
            Vec3::from_array(d1),
            Vec3::from_array(p2),
            Vec3::from_array(d2),
            3,
        ))
    }

    fn arc(radius: f64, a0: f64, a1: f64) -> Curve {
        let frame = Axis2Placement::new(
            Vec3::new(1.0, 2.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        Curve::from(
            BSplineCurve::create_circle_segment(
                3,
                &frame,
                radius,
                a0,
                a1,
                NurbCircleParam::Quadratic,
            )
            .unwrap(),
        )
    }

    /// A curve that cannot be evaluated: a B-spline without its NURB.
    fn unevaluable() -> Curve {
        Curve::from(BSplineCurve::new(3))
    }

    #[test]
    fn issue_2009_unevaluable_curve_is_kept_by_cleanup() {
        // tangency-labs/smlib 8311f8e (SmCurve::CrvsCleanup): a curve that cannot be
        // evaluated is not shown tiny, it is kept; upstream compares unset points,
        // which coincide, and removes it.
        let on = Kernel::default();
        let mut b = vec![unevaluable(), bseg([0.0; 3], [1.0, 0.0, 0.0])];
        let r_on = crvs_cleanup(&on, &mut b, 1e-3).unwrap();
        assert_eq!((r_on.removed, b.len()), (0, 2));
    }

    #[test]
    fn issue_2009_unevaluable_curves_are_not_duplicates() {
        // tangency-labs/smlib 8311f8e (SmCurve::RemoveDuplicateCurves): points that
        // cannot be evaluated do not show a duplicate; upstream compares unset points
        // and drops the second curve.
        let on = Kernel::default();
        let mut b = vec![Some(unevaluable()), Some(unevaluable())];
        assert_eq!(remove_duplicate_curves(&on, &mut b).unwrap().len(), 2);
    }

    #[test]
    fn issue_2009_unevaluable_curve_is_not_linear_arc_or_line() {
        // tangency-labs/smlib 8311f8e (IsLinear, IsArc, IsLine): a curve that cannot
        // be evaluated is shown none of these.
        let k = &Kernel::default();
        let c = unevaluable();
        assert!(!c.is_linear(k, 1e-6, false).unwrap().linear);
        assert!(is_arc_base(k, &c, |_, _| Ok(false), 10, 1e-6)
            .unwrap()
            .is_none());
        assert!(curve_is_line_base(k, &c, 5, 1e-6).unwrap().is_none());
    }

    #[test]
    fn issue_2009_unevaluable_end_length_is_passed_on() {
        // tangency-labs/smlib 8311f8e (SmCurve::Length): the end-point distance of a
        // curve that does not tessellate passes on its evaluations; upstream measures
        // between unset points.
        let on = Kernel::default();
        let c = unevaluable();
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        assert!(c.length(&on, &ivl, 1e-6).is_err());
    }

    #[test]
    fn cleanup_removes_tiny_curves() {
        let k = Kernel::default();
        let mut curves = vec![
            bseg([0.0, 0.0, 0.0], [5.0, 0.0, 0.0]),
            bseg([5.0, 0.0, 0.0], [5.0, 1e-4, 0.0]),
            bseg([5.0, 0.0, 0.0], [5.0, 3.0, 0.0]),
        ];
        let r = crvs_cleanup(&k, &mut curves, 1e-3).unwrap();
        assert_eq!(r.removed, 1);
        assert_eq!(r.origin, vec![0, 2]);
        assert_eq!(curves.len(), 2);
    }

    #[test]
    fn duplicates_are_removed() {
        let k = &Kernel::default();
        let mut curves = vec![
            Some(bseg([0.0; 3], [1.0, 0.0, 0.0])),
            None,
            Some(bseg([0.0; 3], [1.0, 0.0, 0.0])),
            Some(bseg([0.0; 3], [0.0, 1.0, 0.0])),
        ];
        let origin = remove_duplicate_curves(k, &mut curves).unwrap();
        assert_eq!(origin, vec![0, 3]);
        assert_eq!(curves.len(), 2);
        let mut single = vec![None];
        assert_eq!(remove_duplicate_curves(k, &mut single).unwrap(), vec![0]);
        assert_eq!(single.len(), 1);
    }

    #[test]
    fn arc_and_line_recognition() {
        let k = &Kernel::default();
        let c = arc(3.0, 0.0, 90.0);
        let (frame, r, s, e) = c.is_arc(k, 5, 1e-9).unwrap().unwrap();
        assert!((r - 3.0).abs() < 1e-9);
        assert!(frame.origin().distance(Vec3::new(1.0, 2.0, 0.0)) < 1e-9);
        assert_eq!(s, 0.0);
        assert!((e - 90.0).abs() < 1e-6, "{e}");
        let l = bseg([0.0; 3], [2.0, 1.0, 0.0]);
        assert!(l.is_arc(k, 5, 1e-9).unwrap().is_none());
        assert!(l.is_line(k, 5, 1e-9).unwrap().is_some());
        assert!(c.is_line(k, 5, 1e-9).unwrap().is_none());
    }

    #[test]
    fn periodicity_and_domain_boundary() {
        let k = &Kernel::default();
        let full = arc(2.0, 0.0, 360.0);
        assert!(full.is_periodic(k, &full.natural_interval()).unwrap());
        let half = arc(2.0, 0.0, 180.0);
        assert!(!half.is_periodic(k, &half.natural_interval()).unwrap());
        let domain = Extent2d::from_bounds(-5.0, -3.0, 5.0, 3.0);
        let edge = bseg([-5.0, -3.0, 0.0], [-5.0, 3.0, 0.0]);
        assert_eq!(
            edge.is_domain_boundary(k, &domain, 1e-12).unwrap(),
            SurfParamType::UMin
        );
        let inner = bseg([0.0, -3.0, 0.0], [0.0, 3.0, 0.0]);
        assert_eq!(
            inner.is_domain_boundary(k, &domain, 1e-12).unwrap(),
            SurfParamType::Neither
        );
    }

    #[test]
    fn length_of_linear_and_curved_spans() {
        let k = Kernel::default();
        let l = bseg([0.0; 3], [3.0, 4.0, 0.0]);
        let len = l
            .length(&k, &Extent1d::from_min_max(0.0, 1.0), 1e-8)
            .unwrap();
        assert!((len - 5.0).abs() < 1e-12);
        // a degenerate interval: the end point distance
        let h = hermite([0.0; 3], [1.0, 1.0, 0.0], [1.0, 0.0, 0.0], [1.0, -1.0, 0.0]);
        let r = h.length(&k, &Extent1d::from_min_max(0.5, 0.5), 1e-8);
        assert_eq!(r.unwrap(), 0.0);
        let c = arc(1.0, 0.0, 90.0);
        let length = c.length(&k, &c.natural_interval(), 1e-8).unwrap();
        assert!((length - core::f64::consts::FRAC_PI_2).abs() < 1e-8);
    }

    /// The parabola `(2t, 4t(1 - t))` seen from `P = (1, 0.2)` along `z`: its apex
    /// `t = 0.5` is a maximum of the projected distance (0.8) and `t = 0.5 +- 0.274` are
    /// minima. A projected maximum search finds the apex from a guess on its side, and
    /// still finds it from a guess that Newton takes to a minimum. On a segment, whose
    /// only stationary point is a minimum, it finds nothing.
    #[test]
    fn projected_maximum_is_a_maximum_of_the_projected_distance() {
        let k = &Kernel::default();
        let parabola = hermite([0.0; 3], [2.0, 4.0, 0.0], [2.0, 0.0, 0.0], [2.0, -4.0, 0.0]);
        let vectors = [Vec3::new(1.0, 0.2, 0.0), Vec3::new(0.0, 0.0, 1.0)];
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        for guess in [0.45, 0.75] {
            let mut sol: Solution<()> = Solution::new();
            let found = local_property_analysis(
                k,
                &parabola,
                &ivl,
                CurvePropertyType::ProjectedPointMaximize,
                guess,
                None,
                &vectors,
                &mut sol,
            )
            .unwrap();
            assert!(found, "from {guess}");
            assert!(
                (sol.start.param(0).unwrap() - 0.5).abs() < 1e-7,
                "from {guess}"
            );
            assert!(
                (sol.start.solution_value - 0.8).abs() < 1e-7,
                "from {guess}"
            );
        }

        let segment = bseg([0.0; 3], [2.0, 0.0, 0.0]);
        let mut sol: Solution<()> = Solution::new();
        let found = local_property_analysis(
            k,
            &segment,
            &ivl,
            CurvePropertyType::ProjectedPointMaximize,
            0.4,
            None,
            &vectors,
            &mut sol,
        )
        .unwrap();
        assert!(
            !found,
            "a segment's stationary point is its nearest point, no maximum"
        );

        // The polyline (0, 0), (1, 1), (2, 0) seen from (1, -1): the distance has a
        // corner maximum at its vertex, t = 0.5, where F jumps without a root.
        let mut cur = allocate_nurb_curve(2, 1, 4).unwrap();
        for (d, s) in cur
            .cpts_mut()
            .iter_mut()
            .zip([[0.0, 0.0], [1.0, 1.0], [2.0, 0.0]])
        {
            d.x = s[0];
            d.y = s[1];
            d.z = 0.0;
            d.w = -f64::MAX;
        }
        cur.knots_mut().copy_from_slice(&[0.0, 0.0, 0.5, 1.0, 1.0]);
        let polyline = Curve::from(BSplineCurve::from_nurb(cur, 3, false));
        let vectors = [Vec3::new(1.0, -1.0, 0.0), Vec3::new(0.0, 0.0, 1.0)];
        let mut sol: Solution<()> = Solution::new();
        let found = local_property_analysis(
            k,
            &polyline,
            &ivl,
            CurvePropertyType::ProjectedPointMaximize,
            0.2,
            None,
            &vectors,
            &mut sol,
        )
        .unwrap();
        assert!(found, "a corner maximum is found");
        assert!((sol.start.param(0).unwrap() - 0.5).abs() <= 1e-15);
        assert!((sol.start.solution_value - 2.0).abs() < 1e-9);
    }

    #[test]
    fn point_inversion_and_plane_guess() {
        let k = &Kernel::default();
        let h = hermite([0.0; 3], [3.0, 3.0, 0.0], [4.0, 0.0, 0.0], [3.0, -3.0, 0.0]);
        let mut sol: Solution<()> = Solution::new();
        let target = h.evaluate_point(k, 0.3).unwrap();
        let found = local_property_analysis(
            k,
            &h,
            &Extent1d::from_min_max(0.0, 1.0),
            CurvePropertyType::PointInversion,
            0.5,
            None,
            &[target],
            &mut sol,
        )
        .unwrap();
        assert!(found);
        assert!((sol.start.param(0).unwrap() - 0.3).abs() < 1e-7);
        // a plane nearly tangent at the apex of the hermite: no extra guess for a
        // perpendicular crossing
        let g = find_additional_cp_guess(
            k,
            &h,
            &Extent1d::from_min_max(0.0, 1.0),
            Vec3::new(1.0, 0.0, 0.0),
            0.5,
        )
        .unwrap();
        assert!(g.is_none());
    }

    #[test]
    fn curve_curve_equations() {
        let k = &Kernel::default();
        let a = bseg([0.0, 0.0, 0.0], [2.0, 0.0, 0.0]);
        let b = bseg([1.0, -1.0, 0.0], [1.0, 1.0, 0.0]);
        let mut e = CcIntersectEnfo::new(k, &a, &b, EFF_ZERO_SQ);
        let mut f = [9.0; 2];
        let mut j = Matrix::new(2, 2);
        assert!(!e.evaluate(&[0.5, 0.5], &mut f, Some(&mut j)).unwrap());
        assert!(f[0].abs() < 1e-15 && f[1].abs() < 1e-15);
        assert!(e.is_converged());
        let mut n = FindCcNormalEnfo::new(k, &a, &b, 1e-12, 0.0, SolverOperation::Normalize, None);
        let mut f = [9.0; 2];
        assert!(n.evaluate_equations(k, &[0.25, 0.5], &mut f, None).is_ok());
        assert_eq!(n.count, 0);
        assert!(n
            .evaluate_equations(k, &[0.25, 0.5], &mut f, Some(&mut j))
            .is_ok());
        assert_eq!(n.count, 1);
        // a missing pivot point is invalid input, a missing plane normal SM_ERR
        let mut p = FindCcNormalEnfo::new(
            k,
            &a,
            &b,
            1e-12,
            0.0,
            SolverOperation::SignedPivotMinimize,
            None,
        );
        assert!(matches!(
            p.evaluate_equations(k, &[0.25, 0.5], &mut f, None),
            Err(SolidError::InvalidInput { .. })
        ));
        let mut q = FindCcNormalEnfo::new(
            k,
            &a,
            &b,
            1e-12,
            0.0,
            SolverOperation::ProjectedMinimize,
            None,
        );
        assert!(matches!(
            q.evaluate_equations(k, &[0.25, 0.5], &mut f, None),
            Err(e) if crate::error::upstream_status(&e).is_some()
        ));
    }

    #[test]
    fn seam_and_cache_validation() {
        let k = &Kernel::default();
        let full = arc(2.0, 0.0, 360.0);
        let ivl = full.natural_interval();
        let line = bseg([3.0, -1.0, 0.0], [3.0, 5.0, 0.0]);
        let mut sol: Solution<()> = Solution::new();
        sol.solution_type = SolutionType::SingleValue;
        sol.start.parameters[0] = ivl.max();
        sol.start.parameters[1] = 0.5;
        let r = is_point_solution_across_closed_seam_boundary(
            k,
            &sol,
            &full,
            &ivl,
            &line,
            &line.natural_interval(),
            true,
        );
        assert!(r.is_ok());
        assert!(validate_curve_cache(ObjectCacheType::Brep, None).is_err());
        assert_eq!(
            validate_curve_cache(ObjectCacheType::Curve, None).unwrap(),
            None
        );
        let pt = line.evaluate_step_point(k, 0.5).unwrap();
        assert!(pt.distance(Vec3::new(3.0, 2.0, 0.0)) < 1e-12);
    }

    /// A closed cubic through 8 points of an ellipse.
    fn ellipse_spline() -> Curve {
        let mut pts: Vec<Point3> = (0..8)
            .map(|i| {
                let t = core::f64::consts::PI * f64::from(i) / 4.0;
                Point3::new(5.0 * det::cos(t), 3.0 * det::sin(t), 0.5 * t)
            })
            .collect();
        pts.push(pts[0]);
        let c = BSplineCurve::interpolate_points(
            &pts,
            None,
            3,
            None,
            None,
            true,
            crate::nurbs::crv_fit::p1::ParamMethod::ChordLength,
        )
        .unwrap();
        Curve::from(c)
    }

    #[test]
    fn memo_hit_is_the_fresh_build() {
        let k = Kernel {
            memoize_curve_caches: true,
            ..Kernel::default()
        };
        let off = Kernel {
            memoize_curve_caches: false,
            ..Kernel::default()
        };
        for c in [
            bseg([0.0, 0.0, 0.0], [1.0, 2.0, 3.0]),
            ellipse_spline(),
            hermite([0.0; 3], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]),
        ] {
            let fresh = format!("{:?}", make_curve_cache(&off, &c, Some(7u32)).unwrap());
            let key = CurveMemoKey::of(&k, &c, None).unwrap();
            assert!(c.memo().lookup(&key, None::<u32>).is_none());
            let miss = format!("{:?}", make_curve_cache(&k, &c, Some(7u32)).unwrap());
            assert!(c.memo().lookup(&key, None::<u32>).is_some());
            let hit = format!("{:?}", make_curve_cache(&k, &c, Some(7u32)).unwrap());
            // another handle space and a clone: the same as their fresh builds
            let copy = c.clone();
            let hit_copy = format!("{:?}", make_curve_cache(&k, &copy, Some(-1i64)).unwrap());
            let fresh_copy = format!("{:?}", make_curve_cache(&off, &copy, Some(-1i64)).unwrap());
            assert_eq!(miss, fresh);
            assert_eq!(hit, fresh);
            assert_eq!(hit_copy, fresh_copy);
            // the memo was off for `off`, so it stored nothing
            assert!(CurveMemoKey::of(&off, &c, None).is_none());
        }
    }

    #[test]
    fn memo_hit_shares_completed_curve_tree_data() {
        let k = Kernel {
            memoize_curve_caches: true,
            ..Kernel::default()
        };
        let curve = ellipse_spline();
        let first = make_curve_cache(&k, &curve, Some(7u32)).unwrap();
        let hit = make_curve_cache(&k, &curve, Some(-1i64)).unwrap();
        assert!(!first.spans().is_empty());
        assert!(!first.parents().is_empty());
        assert_eq!(first.spans(), hit.spans());
        assert_eq!(first.parents(), hit.parents());
        assert!(
            std::ptr::eq(first.spans().as_ptr(), hit.spans().as_ptr()),
            "memo hit copied completed curve spans"
        );
        assert!(
            std::ptr::eq(first.parents().as_ptr(), hit.parents().as_ptr()),
            "memo hit copied completed curve parents"
        );
        assert_eq!(first.tree().unwrap().owner_object().unwrap(), Some(7));
        assert_eq!(hit.tree().unwrap().owner_object().unwrap(), Some(-1));
    }

    #[test]
    fn memo_follows_edits_and_kernel_state() {
        let k = Kernel {
            memoize_curve_caches: true,
            ..Kernel::default()
        };
        let mut c = ellipse_spline();
        let key = CurveMemoKey::of(&k, &c, None).unwrap();
        let _ = make_curve_cache(&k, &c, None::<u32>).unwrap();
        let copy = c.clone();
        assert!(copy.memo().lookup(&key, None::<u32>).is_some());
        // an edit of one copy empties its memo only
        c.reverse_parameterization(&k, &c.natural_interval())
            .unwrap();
        assert!(c.memo().lookup(&key, None::<u32>).is_none());
        assert!(copy.memo().lookup(&key, None::<u32>).is_some());
        let off = Kernel {
            memoize_curve_caches: false,
            ..Kernel::default()
        };
        let edited = format!("{:?}", make_curve_cache(&k, &c, None::<u32>).unwrap());
        let edited_fresh = format!("{:?}", make_curve_cache(&off, &c, None::<u32>).unwrap());
        assert_eq!(edited, edited_fresh);
        // other tolerances do not match the stored key
        let mut loose = Kernel {
            memoize_curve_caches: true,
            ..Kernel::default()
        };
        loose.tolerances.zone_tol_3d *= 10.0;
        let loose_key = CurveMemoKey::of(&loose, &copy, None).unwrap();
        assert!(copy.memo().lookup(&loose_key, None::<u32>).is_none());
        // a Hermite curve is a pure value and memoised
        let h = hermite([0.0; 3], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]);
        assert!(CurveMemoKey::of(&k, &h, None).is_some());
    }

    #[test]
    fn owner_zone_tol_sets_the_approximation_tolerance_and_the_memo_key() {
        let k = Kernel {
            memoize_curve_caches: true,
            ..Kernel::default()
        };
        // at 1e10 the Bezier spans' rounding (above half the system tolerance) splits
        // spans, half an edge tolerance of 1 does not; a Hermite curve, since spans cut
        // from a B-spline skip the distance check (v1.0.1)
        let big = hermite(
            [1.2e9, 0.0, 0.0],
            [3e10, 6e10, 0.0],
            [6.1e10, 0.0, 2e10],
            [3e10, -6e10, 3e10],
        );
        let system = make_curve_cache(&k, &big, None::<u32>).unwrap();
        let edge = make_curve_cache_with_zone_tol(&k, &big, None::<u32>, Some(1.0)).unwrap();
        assert!(system.span_count() > edge.span_count());
        // each tolerance has its own key: no hit across them
        let again = make_curve_cache(&k, &big, None::<u32>).unwrap();
        assert_eq!(again.span_count(), system.span_count());
        let key = CurveMemoKey::of(&k, &big, Some(1.0)).unwrap();
        assert!(big.memo().lookup(&key, None::<u32>).is_none());
    }

    /// A planar degree-4 B-spline `C(t) = (x(s(t)), s(t), 0)` over `[-1, 12]` with
    /// `x(s) = (1-s)^3 - 2(1-s) + 2` integrated, so `C'(t) . (1, 0, 0) =
    /// (1-s)^3 - 2(1-s) + 2` where `s(t) = t`: from 0, Newton on it cycles between
    /// 0 and 1 (`F = 1, F' = -1` at 0; `F = 2, F' = 2` at 1; the mirror of the
    /// `t^3 - 2t + 2` cycle) without a root nearby (`F > 0.9` on `[0, 1]`). `s` is
    /// piecewise linear with C0 joints: it stalls (`C' = 0`, so the perpendicular
    /// property cannot be evaluated) on `[stall, 0.992]`, catches up on
    /// `[0.992, 0.996]`, and is `s = t` elsewhere. The pieces holding 0 and 1 do not
    /// depend on `stall`, so neither do the Newton iterates.
    fn stalled_quartic(stall: f64) -> Curve {
        let (a, b, c) = (stall, 0.992, 0.996);
        // (s0, s1) per Bezier piece; the knots are -1, 0.5, a, b, c, 12
        let pieces = [(-1.0, 0.5), (0.5, a), (a, a), (a, c), (c, 12.0)];
        // x(s) = -(1-s)^4/4 + (1-s)^2 + 2s and its derivatives
        let x = |s: f64| {
            (-((1.0 - s) * (1.0 - s) * (1.0 - s) * (1.0 - s)) / 4.0 + (1.0 - s) * (1.0 - s))
                + 2.0 * s
        };
        let dx = |s: f64| ((1.0 - s) * (1.0 - s) * (1.0 - s) - 2.0 * (1.0 - s)) + 2.0;
        let d2x = |s: f64| -3.0 * (1.0 - s) * (1.0 - s) + 2.0;
        let d3x = |s: f64| 6.0 * (1.0 - s);
        let binom = |n: usize, k: usize| -> f64 {
            (0..k).fold(1.0, |acc, j| acc * (n - j) as f64 / (j + 1) as f64)
        };
        let mut cps = Vec::new();
        for (i, &(s0, s1)) in pieces.iter().enumerate() {
            // Bezier points of q(u) = P(s0 + d u) from its Taylor coefficients
            let d = s1 - s0;
            let cx = [
                x(s0),
                dx(s0) * d,
                d2x(s0) / 2.0 * d * d,
                d3x(s0) / 6.0 * d * d * d,
                -(d * d * d * d) / 4.0,
            ];
            let cy = [s0, d, 0.0, 0.0, 0.0];
            for j in usize::from(i > 0)..=4 {
                let bx: f64 = (0..=j).map(|k| binom(j, k) / binom(4, k) * cx[k]).sum();
                let by: f64 = (0..=j).map(|k| binom(j, k) / binom(4, k) * cy[k]).sum();
                cps.push([bx, by]);
            }
        }
        let mut cur = allocate_nurb_curve(20, 4, 25).unwrap();
        for (dst, src) in cur.cpts_mut().iter_mut().zip(&cps) {
            dst.x = src[0];
            dst.y = src[1];
            dst.z = 0.0;
            dst.w = -f64::MAX;
        }
        let mut knots = vec![-1.0; 5];
        for t in [0.5, a, b, c] {
            knots.extend([t; 4]);
        }
        knots.extend([12.0; 5]);
        cur.knots_mut().copy_from_slice(&knots);
        Curve::from(BSplineCurve::from_nurb(cur, 3, false))
    }

    /// `PerpendicularToVector` to `(1, 0, 0)` on [`stalled_quartic`] from 0.
    fn perpendicular_on_stalled_quartic(k: &Kernel, stall: f64) -> Result<(bool, f64, f64)> {
        let curve = stalled_quartic(stall);
        let mut sol: Solution<()> = Solution::new();
        let found = local_property_analysis(
            k,
            &curve,
            &Extent1d::from_min_max(-1.0, 12.0),
            CurvePropertyType::PerpendicularToVector,
            0.0,
            None,
            &[Vec3::new(1.0, 0.0, 0.0)],
            &mut sol,
        )?;
        Ok((found, sol.start.param(0).unwrap(), sol.start.solution_value))
    }

    /// Where the Newton cycle of [`stalled_quartic`] puts `SolveOscillating`'s last
    /// interior guess (0.99 of the way from 0 to 1, as the iterates round): the
    /// stall starts exactly there, so that guess alone cannot be evaluated, and
    /// every point the bisection tries below it can.
    const STALL_AT_LAST_GUESS: f64 = 0.989_999_999_999_999_2;

    /// WR-253 (tangency-labs/solidcore#481, #2574): the failed last guess is no sign
    /// change, so the perpendicular solve on a curve whose `F` stays above 0.9 finds
    /// nothing. Upstream reads the failed guess's zeroed `F` as a sign change, brackets
    /// it, and reports a root exactly at the unevaluable point with value 0, although
    /// `F` is near 1.98 on both sides of it.
    #[test]
    fn issue_481_the_failed_last_guess_is_no_root() {
        let k = Kernel::default();
        let (found, _, _) = perpendicular_on_stalled_quartic(&k, STALL_AT_LAST_GUESS).unwrap();
        assert!(!found);

        // the point really cannot be evaluated, and its neighbour below is far from 0
        let curve = stalled_quartic(STALL_AT_LAST_GUESS);
        let v = [Vec3::new(1.0, 0.0, 0.0)];
        let mut efo = CurvePropertyEfo::new(
            &k,
            &curve,
            CurvePropertyType::PerpendicularToVector,
            None,
            Some(&v),
            EFF_ZERO_SQ,
        );
        let mut out = FunctionValue::default();
        assert!(efo.evaluate(STALL_AT_LAST_GUESS, &mut out, true).is_err());
        efo.evaluate(
            f64::from_bits(STALL_AT_LAST_GUESS.to_bits() - 1),
            &mut out,
            true,
        )
        .unwrap();
        assert!(out.f > 1.9, "{out:?}");
        // a stall that misses the guess finds no root either
        assert!(!perpendicular_on_stalled_quartic(&k, 0.991).unwrap().0);
    }

    #[test]
    fn optional_finite_proof_preserves_empty_and_populated_source_memos() {
        use crate::geom::context::ProofWork;
        pub type Snapshot = Option<(usize, Option<(CurveMemoKey, usize, usize, String)>)>;
        fn snapshot(curve: &Curve) -> Snapshot {
            let slot = curve.memo().0.get()?;
            let state = slot.lock().unwrap();
            let entry = state.build.as_ref().map(|e| {
                (
                    e.key,
                    e.cache.spans().as_ptr() as usize,
                    e.cache.parents().as_ptr() as usize,
                    format!("{:?}", e.cache),
                )
            });
            Some((Arc::as_ptr(slot) as usize, entry))
        }
        fn native_bits(curve: &Curve) -> (Vec<[u64; 4]>, Vec<u64>) {
            let CurveKind::BSpline(b) = curve.kind() else {
                panic!("the fixture is a native spline")
            };
            let n = b.gw_nurb().unwrap();
            (
                n.cpts()
                    .iter()
                    .map(|p| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits(), p.w.to_bits()])
                    .collect(),
                n.knots().iter().map(|v| v.to_bits()).collect(),
            )
        }
        for populated in [false, true] {
            let k = Kernel {
                memoize_curve_caches: true,
                ..Kernel::default()
            };
            let a = bseg([0.0, 0.0, 0.0], [10.0, 0.0, 0.0]);
            let b = bseg([10.0, 0.0, 0.0], [0.0, 0.0, 0.0]);
            if populated {
                make_curve_cache::<()>(&k, &a, None).unwrap();
                make_curve_cache::<()>(&k, &b, None).unwrap();
            }
            let before_a = snapshot(&a);
            let before_b = snapshot(&b);
            assert_eq!(before_a.is_some(), populated);
            assert_eq!(before_b.is_some(), populated);
            let native_a = native_bits(&a);
            let native_b = native_bits(&b);
            let ia = a.natural_interval();
            let ib = b.natural_interval();
            let allowance = crate::prism::sheet::READ_WORK;
            for headroom in [0, 512, allowance] {
                let work = ProofWork::new(allowance);
                let _ = work.charge(Some((allowance - headroom) as u64));
                let proved = a
                    .proved_together_with_work(&k, &ia, (&b, &ib), 1e-4, &[], &work)
                    .unwrap();
                assert_eq!(proved, !work.is_disabled());
                if headroom == allowance {
                    assert!(proved);
                }
                assert_eq!(
                    snapshot(&a),
                    before_a,
                    "query changed the first source memo (populated={populated})"
                );
                assert_eq!(
                    snapshot(&b),
                    before_b,
                    "query changed the second source memo (populated={populated})"
                );
                assert_eq!(native_bits(&a), native_a);
                assert_eq!(native_bits(&b), native_b);
                assert!(a.notify_key().is_none());
                assert!(b.notify_key().is_none());
            }
            // Check the old path after observing the source state, so the cold control stays cold.
            assert!(a.proved_together(&k, &ia, &b, &ib, 1e-4, &[]).unwrap());
        }
    }

    #[test]
    fn arc_recognition_names_its_own_optional_work_stop() {
        use crate::geom::context::ProofWork;
        let mut query = Kernel::default();
        query.context.set_proof_work(Some(ProofWork::new(0)));
        let error = is_arc_base(&query, &unevaluable(), |_, _| Ok(false), 10, 1e-6).unwrap_err();
        assert!(matches!(error, SolidError::OutOfFuel { operation, .. }
            if operation == "curve::curve::p5::is_arc_base"));
    }

    #[test]
    fn curve_memo_key_binary_digest_distinguishes_every_field_and_fix_flag() {
        let digest_of = |k: &Kernel, key: CurveMemoKey| {
            let mut d = crate::geom::content::Digest::new();
            key.write_debug(k, &mut d);
            d.finish()
        };

        let k = Kernel::default();
        let base_key = CurveMemoKey::of_kernel(&k).unwrap();
        let base = digest_of(&k, base_key);

        // Determinism across repeated calls.
        assert_eq!(base, digest_of(&k, base_key));

        // Signed zero distinction on tolerances and owner zone tolerance.
        let mut neg_zero = base_key;
        neg_zero.tolerances.zone_tol_3d = 0.0;
        let d_pos = digest_of(&k, neg_zero);
        neg_zero.tolerances.zone_tol_3d = -0.0;
        let d_neg = digest_of(&k, neg_zero);
        assert_ne!(d_pos, d_neg);

        // None vs Some(0.0) on owner_zone_tol_bits.
        assert_ne!(base, digest_of(&k, base_key.with_owner_zone_tol(Some(0.0))));
        assert_ne!(
            digest_of(&k, base_key.with_owner_zone_tol(Some(0.0))),
            digest_of(&k, base_key.with_owner_zone_tol(Some(-0.0)))
        );

        // Each context bit and doing_boolean flag changes the digest.
        for i in 0..base_key.context_bits.len() {
            let mut changed = base_key;
            changed.context_bits[i] ^= 1;
            assert_ne!(base, digest_of(&k, changed), "context_bits[{i}]");
        }
        let mut flipped_bool = base_key;
        flipped_bool.context_flags[0] = !flipped_bool.context_flags[0];
        assert_ne!(base, digest_of(&k, flipped_bool));

        // Flipping every single UpstreamFixes flag produces a distinct digest from base.
        for &name in crate::kernel::UpstreamFixes::NAMES {
            let mut changed = base_key;
            let flag = changed.fixes.flag_mut(name).unwrap();
            *flag = !*flag;
            assert_ne!(base, digest_of(&k, changed), "UpstreamFixes::{name}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
