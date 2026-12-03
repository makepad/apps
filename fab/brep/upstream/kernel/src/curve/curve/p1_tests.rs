
    use super::*;

    /// tangency-labs/solidcore#527 (WR-383): a forward range whose end sits 0.001 off
    /// the crossing; the local intersection moves the end by 0.001 of the range, which
    /// the end-relative shift check (|1 - frac|) accepts by default.
    #[test]
    fn issue_527_refine_cc_range_end() {
        use crate::geom::attribute::ObjectKey;
        use crate::geom::solution_array::{ObjectKind, Solution, SolutionType};
        use crate::topology::ObjectHandle;
        let line = |a: [f64; 3], b: [f64; 3]| {
            let p = |c: [f64; 3]| Vec3::new(c[0], c[1], c[2]);
            Curve::from(BSplineCurve::create_line_segment(3, p(a), p(b)).unwrap())
        };
        // crv1 along x; crv2 crosses it at x = 0.999, at t2 = 1 / 1.001
        let crv1 = line([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let crv2 = line([0.999, 1.0, 0.0], [0.999, -0.001, 0.0]);
        let h = |key| ObjectHandle {
            kind: ObjectKind::Curve,
            key: ObjectKey(key),
        };
        let run = |k: &Kernel| {
            let mut sol = Solution::<ObjectHandle>::new();
            sol.solution_type = SolutionType::RangeOfValues;
            sol.num_variables = 2;
            sol.num_objects = 2;
            sol.objects[0] = Some(h(1));
            sol.objects[1] = Some(h(2));
            sol.start.parameters[0] = 0.0;
            sol.start.parameters[1] = 0.0;
            sol.start.solution_value = 0.0;
            sol.end.parameters[0] = 1.0;
            sol.end.parameters[1] = 1.0;
            sol.end.solution_value = 0.001;
            let mut sols = SolutionArray::with_capacity(1);
            sols.try_set_size(1).unwrap();
            sols.set_at(0, &sol).unwrap();
            refine_cc_solutions(k, &mut sols, |o| match o.map(|o| o.key) {
                Some(ObjectKey(1)) => Some(&crv1),
                Some(ObjectKey(2)) => Some(&crv2),
                _ => None,
            })
            .unwrap();
            sols.get(0).unwrap().end
        };
        let k = Kernel::default();
        let end = run(&k);
        assert!((end.parameters[0] - 0.999).abs() < 1e-9, "{end:?}");
        assert!(end.solution_value < 1e-9, "{end:?}");
    }

    fn cubic() -> Curve {
        Curve::from(HermiteCurve::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(3.0, 3.0, 0.0),
            Vec3::new(4.0, 0.0, 0.0),
            Vec3::new(3.0, -3.0, 0.0),
            3,
        ))
    }

    #[test]
    fn tessellation_covers_the_interval() {
        let k = &Kernel::default();
        let c = cubic();
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        let t = c.tessellate_by_bisection(k, &ivl, 0.01, 5.0, 0.0).unwrap();
        assert!(t.parameters.len() > 2);
        assert_eq!(t.parameters.first().copied(), Some(0.0));
        assert!((t.parameters.last().copied().unwrap() - 1.0).abs() < 1e-12);
        assert!(t.parameters.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(t.points.len(), t.parameters.len());
    }

    #[test]
    fn approximation_is_within_tolerance() {
        let k = &Kernel::default();
        let c = cubic();
        let r = c
            .approximate_curve(
                &Kernel::default(),
                &[0.0, 1.0],
                1e-3,
                &ApproximateCurveOptions::default(),
            )
            .unwrap();
        assert!(r.achieved_tol.unwrap() <= 1e-3);
        let p = r.curve.evaluate_point(k, 0.5).unwrap();
        assert!(p.distance(c.evaluate_point(k, 0.5).unwrap()) < 1e-2);
    }

    #[test]
    fn approximation_bounds_outside_domain_refinement_without_rejecting_tolerance() {
        let k = Kernel::default();
        let c = Curve::from(BSplineCurve::create_line_segment(3, Vec3::ZERO, Vec3::X).unwrap());
        let opts = ApproximateCurveOptions {
            create_analytics: false,
            match_parameterization: true,
            just_copy_bsplines: false,
        };
        // A negative tolerance still follows native subdivision and force-pass
        // semantics over the fitted interval; it is not replaced or rejected.
        let natural = c
            .approximate_curve_base(&k, &[0.0, 1.0], -1e300, &opts)
            .unwrap();
        assert_eq!(natural.curve.natural_interval(), c.natural_interval());
        assert_eq!(
            natural.curve.evaluate_point(&k, 0.5).unwrap(),
            Vec3::X * 0.5
        );

        // The shortest tested span is relative to the fitted interval, so an
        // enormous interval stops at the same depth as `[0, 1]` (#21657): the fit
        // keeps the line, as over the natural interval.
        let enormous = c
            .approximate_curve_base(&k, &[0.0, 1e100], -1e300, &opts)
            .unwrap();
        assert_eq!(
            format!("{:?}", enormous.curve),
            format!("{:?}", natural.curve)
        );
    }

    #[test]
    fn approximation_fails_when_native_midpoint_overflows() {
        let c = Curve::from(BSplineCurve::create_line_segment(3, Vec3::ZERO, Vec3::X).unwrap());
        let opts = ApproximateCurveOptions {
            create_analytics: false,
            match_parameterization: true,
            just_copy_bsplines: false,
        };
        assert!(matches!(
            c.approximate_curve_base(&Kernel::default(), &[f64::MAX * 0.75, f64::MAX], 0.0, &opts,),
            Err(e) if crate::error::upstream_status(&e) == Some(1001)
        ));
    }

    #[test]
    fn global_point_solve_finds_closest_point() {
        let k = Kernel::default();
        let c = cubic();
        let ivl = Extent1d::from_min_max(0.0, 1.0);
        let sols = c
            .global_point_solve::<Obj>(
                &k,
                &ivl,
                SolverOperation::Maximize,
                Vec3::new(2.0, -5.0, 0.0),
                1e-6,
                SolutionRequested::Single,
                &GlobalPointSolveOptions::default(),
            )
            .unwrap();
        assert_eq!(sols.len(), 1);
    }

    /// The projected answers `(parameter, value)` of `op` for `point` seen along Z.
    fn projected_answers(
        curve: &Curve,
        interval: (f64, f64),
        op: SolverOperation,
        point: Vec3,
        tolerance: f64,
        requested: SolutionRequested,
    ) -> Vec<(f64, f64)> {
        let options = GlobalPointSolveOptions {
            opt_vectors: Some(&[Vec3::Z]),
            ..Default::default()
        };
        let interval = Extent1d::from_min_max(interval.0, interval.1);
        let answers = curve
            .global_point_solve::<Obj>(
                &Kernel::default(),
                &interval,
                op,
                point,
                tolerance,
                requested,
                &options,
            )
            .unwrap();
        answers
            .as_slice()
            .iter()
            .map(|s| (s.start.parameters[0], s.start.solution_value))
            .collect()
    }

    /// #13658: the nearest (farthest) point seen along a direction is an end of the
    /// interval when the distance still falls (rises) there. The line runs from x = -1
    /// to x = 1 over [0, 1]; the expected values are plain Pythagoras.
    #[test]
    fn projected_extremum_at_an_end_of_the_interval_is_a_solution() {
        use SolutionRequested::{All, Single};
        use SolverOperation::{ProjectedMaximize, ProjectedMinimize};
        let line = Curve::from(
            BSplineCurve::create_line_segment(3, Vec3::new(-1.0, 0.0, 0.0), Vec3::X).unwrap(),
        );
        let whole = (0.0, 1.0);
        let close = |got: &[(f64, f64)], want: &[(f64, f64)]| {
            got.len() == want.len()
                && got
                    .iter()
                    .zip(want)
                    .all(|(g, w)| (g.0 - w.0).abs() < 1e-9 && (g.1 - w.1).abs() < 1e-9)
        };
        // beyond either end, whatever the height along the direction: the near end
        for (point, want) in [
            (Vec3::new(2.0, 0.5, 0.0), (1.0, 1.25_f64.sqrt())),
            (Vec3::new(-3.0, 1.0, 5.0), (0.0, 5.0_f64.sqrt())),
        ] {
            for requested in [Single, All] {
                let got =
                    projected_answers(&line, whole, ProjectedMinimize, point, 1e-6, requested);
                assert!(close(&got, &[want]), "{point:?} {requested:?}: {got:?}");
            }
        }
        // the ends of a part of the line count the same way
        let got = projected_answers(
            &line,
            (0.25, 0.75),
            ProjectedMinimize,
            Vec3::new(2.0, 0.5, 0.0),
            1e-6,
            Single,
        );
        assert!(close(&got, &[(0.75, 2.5_f64.sqrt())]), "{got:?}");
        // a foot inside the line is the one minimum however wide the tolerance: the
        // ends are the farthest points, not near ones
        let above = Vec3::new(0.25, 0.5, 0.0);
        for (tolerance, requested) in [(1e-6, Single), (1e-6, All), (50.0, All)] {
            let got =
                projected_answers(&line, whole, ProjectedMinimize, above, tolerance, requested);
            assert!(
                close(&got, &[(0.625, 0.5)]),
                "{tolerance} {requested:?}: {got:?}"
            );
        }
        // the farthest point is the far end; with a wide tolerance both ends, and never
        // the foot
        let far = (0.0, 1.8125_f64.sqrt());
        let near = (1.0, 0.8125_f64.sqrt());
        let got = projected_answers(&line, whole, ProjectedMaximize, above, 1e-6, Single);
        assert!(close(&got, &[far]), "{got:?}");
        let mut got = projected_answers(&line, whole, ProjectedMaximize, above, 50.0, All);
        got.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert!(close(&got, &[far, near]), "{got:?}");
    }

    /// An interval that starts at a corner of the curve: the tangent that says whether the
    /// start is the nearest point is the one inside the interval. The polyline runs
    /// (-1, 0) to (0, 0) to (0, 1) with its corner at 0.5; the interval [0.5, 1] is the
    /// second leg, along +y.
    #[test]
    fn projected_extremum_at_an_interval_starting_at_a_corner_uses_the_inside_tangent() {
        use crate::nurbs::crv_basic::Curve as Net;
        use crate::nurbs::math::{CPoint, NOW};
        use SolutionRequested::{All, Single};
        let controls = vec![
            CPoint::new(-1.0, 0.0, 0.0, NOW),
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(0.0, 1.0, 0.0, NOW),
        ];
        let net = Net::new(controls, 1, vec![0.0, 0.0, 0.5, 1.0, 1.0]).unwrap();
        let corner = Curve::from(BSplineCurve::from_nurb(net, 3, false));
        let leg = (0.5, 1.0);
        let op = SolverOperation::ProjectedMinimize;
        // below the leg: the corner is the nearest point, although the first leg's
        // tangent there points towards the query point
        let below = Vec3::new(0.3, -1.0, 0.0);
        for requested in [Single, All] {
            let got = projected_answers(&corner, leg, op, below, 1e-6, requested);
            assert_eq!(got.len(), 1, "{requested:?}: {got:?}");
            assert!((got[0].0 - 0.5).abs() < 1e-12, "{got:?}");
            assert!((got[0].1 - 1.09_f64.sqrt()).abs() < 1e-12, "{got:?}");
        }
        // beside the leg: the foot (0, 0.5) is the one minimum; the corner is farther
        // and the distance falls from it into the interval
        let beside = Vec3::new(-0.5, 0.5, 0.0);
        for (tolerance, requested) in [(1e-6, Single), (50.0, All)] {
            let got = projected_answers(&corner, leg, op, beside, tolerance, requested);
            assert_eq!(got.len(), 1, "{tolerance} {requested:?}: {got:?}");
            assert!((got[0].0 - 0.75).abs() < 1e-9, "{got:?}");
            assert!((got[0].1 - 0.5).abs() < 1e-9, "{got:?}");
        }
        // the same for an interval that ends at the corner: the first leg, along +x.
        // Right of the corner the corner is nearest; above the leg its foot is.
        let first = (0.0, 0.5);
        let right = Vec3::new(1.0, 0.3, 0.0);
        let got = projected_answers(&corner, first, op, right, 1e-6, Single);
        assert_eq!(got.len(), 1, "{got:?}");
        assert!((got[0].0 - 0.5).abs() < 1e-6, "{got:?}");
        assert!((got[0].1 - 1.09_f64.sqrt()).abs() < 1e-9, "{got:?}");
        let above = Vec3::new(-0.5, 0.5, 0.0);
        for (tolerance, requested) in [(1e-6, Single), (50.0, All)] {
            let got = projected_answers(&corner, first, op, above, tolerance, requested);
            assert_eq!(got.len(), 1, "{tolerance} {requested:?}: {got:?}");
            assert!((got[0].0 - 0.25).abs() < 1e-9, "{got:?}");
            assert!((got[0].1 - 0.5).abs() < 1e-9, "{got:?}");
        }
    }

    /// #13677's curve: a straight projected spline with a knot at 0.5, seen from the
    /// origin. The squared distance is 1 + ((t - 0.5) / 1536)^2 on [0.5, 2] and falls
    /// on [0, 0.5], so the two ends are the only maxima.
    #[test]
    fn projected_maximum_of_a_straight_spline_is_at_its_ends() {
        use crate::curve::projected_curve::{OwnsCurve, ProjectedCurve};
        use crate::nurbs::b_spline_curve::ProjectionType;
        use crate::nurbs::crv_basic::Curve as Net;
        use crate::nurbs::math::{CPoint, NOW};
        let a = 1.0 / 1024.0;
        let controls = vec![
            CPoint::new(-a, 1.0, 0.0, NOW),
            CPoint::new(0.0, 1.0, 0.0, NOW),
            CPoint::new(a, 1.0, 0.0, NOW),
        ];
        let net = Net::new(controls, 1, vec![0.0, 0.0, 0.5, 2.0, 2.0]).unwrap();
        let base = Curve::from(BSplineCurve::from_nurb(net, 3, false));
        let curve = Curve::from(
            ProjectedCurve::new(
                base,
                Some(Vec3::ZERO),
                Some(Vec3::Z),
                None,
                ProjectionType::Parallel,
                OwnsCurve::Yes,
            )
            .unwrap(),
        );
        let value = (1.0 + a * a).sqrt();
        // 1.0 is the tolerance of #13677: wide enough to hold every point of the curve
        for (tolerance, requested) in [
            (1e-9, SolutionRequested::Single),
            (1e-9, SolutionRequested::All),
            (1.0, SolutionRequested::All),
        ] {
            let mut got = projected_answers(
                &curve,
                (0.0, 2.0),
                SolverOperation::ProjectedMaximize,
                Vec3::ZERO,
                tolerance,
                requested,
            );
            got.sort_by(|a, b| a.0.total_cmp(&b.0));
            assert!(!got.is_empty(), "{tolerance} {requested:?}");
            assert!(
                got.iter()
                    .all(|(t, v)| (*t == 0.0 || *t == 2.0) && (v - value).abs() < 1e-12),
                "{tolerance} {requested:?}: {got:?}"
            );
            if requested == SolutionRequested::All {
                assert_eq!(got.len(), 2, "{tolerance}: {got:?}");
            }
        }
    }

    /// #13675: a tangent field with the same vector stored at both ends evaluates to
    /// that vector in a strip at each end and to zero between them, and its knots name
    /// neither strip. Seen from 2Z along Y the field is 1 away in the strips and 2 away
    /// between them, so every interval has a nearest and a farthest point; the projected
    /// queries returned an empty success for all of them.
    #[test]
    fn projected_extremum_on_a_tangent_field_is_refused() {
        use crate::curve::projected_curve::{OwnsCurve, ProjectedCurve};
        use crate::curve::tangent_field::{TangentDirType, TangentFieldCurve};
        use crate::geom::extent2d::Extent2d;
        use crate::math::Vec2;
        use crate::nurbs::b_spline_curve::ProjectionType;
        use crate::surface::plane::Plane;
        use crate::surface::surface::p2::Surface;
        let k = Kernel::default();
        let field = || {
            let uv =
                Curve::from(BSplineCurve::create_line_segment(3, Vec3::ZERO, Vec3::X).unwrap());
            let domain = Extent2d::from_points(Vec2::new(-2.0, -2.0), Vec2::new(2.0, 2.0));
            let plane = Plane::new(Vec3::ZERO, Vec3::X, Vec3::Y, Vec2::new(1.0, 1.0), &domain);
            let field = TangentFieldCurve::new(
                &k,
                uv,
                Surface::from(plane),
                TangentDirType::Interpolate,
                Vec3::Z,
                Vec3::Z,
                None,
            );
            Curve::from(field.unwrap())
        };
        let wrapped = Curve::from(
            ProjectedCurve::new(
                field(),
                Some(Vec3::ZERO),
                Some(Vec3::Y),
                None,
                ProjectionType::Parallel,
                OwnsCurve::Yes,
            )
            .unwrap(),
        );
        let field = field();
        let query = Vec3::new(0.0, 0.0, 2.0);
        let solve = |curve: &Curve, interval: (f64, f64), op, requested| {
            let options = GlobalPointSolveOptions {
                opt_vectors: Some(&[Vec3::Y]),
                ..Default::default()
            };
            let interval = Extent1d::from_min_max(interval.0, interval.1);
            curve.global_point_solve::<Obj>(&k, &interval, op, query, 1e-12, requested, &options)
        };
        for curve in [&field, &wrapped] {
            for interval in [(0.0, 1.0), (0.0, 1e-8), (0.2, 0.8)] {
                for op in [
                    SolverOperation::ProjectedMaximize,
                    SolverOperation::ProjectedMinimize,
                ] {
                    for requested in [SolutionRequested::All, SolutionRequested::Single] {
                        assert!(
                            matches!(
                                solve(curve, interval, op, requested),
                                Err(SolidError::Unsupported { .. })
                            ),
                            "{interval:?} {op:?} {requested:?}"
                        );
                    }
                }
            }
        }
        // the other operations on the field are not refused
        let nearest = solve(
            &field,
            (0.0, 1.0),
            SolverOperation::Minimize,
            SolutionRequested::Single,
        )
        .unwrap();
        assert_eq!(nearest.len(), 1);
    }

    /// #13677: with a tolerance wide enough to hold every point of that curve, All
    /// returns only the points where the distance is smallest (for nearest) or largest
    /// (for farthest), plain and projected, on the spline and on its projected wrapper.
    /// The one minimum is the knot at 0.5 (distance 1); the two maxima are the ends.
    #[test]
    fn all_with_a_wide_tolerance_keeps_only_minima_or_only_maxima() {
        use crate::curve::projected_curve::{OwnsCurve, ProjectedCurve};
        use crate::nurbs::b_spline_curve::ProjectionType;
        use crate::nurbs::crv_basic::Curve as Net;
        use crate::nurbs::math::{CPoint, NOW};
        use SolverOperation::{Maximize, Minimize, ProjectedMaximize, ProjectedMinimize};
        let a = 1.0 / 1024.0;
        let controls = vec![
            CPoint::new(-a, 1.0, 0.0, NOW),
            CPoint::new(0.0, 1.0, 0.0, NOW),
            CPoint::new(a, 1.0, 0.0, NOW),
        ];
        let net = Net::new(controls, 1, vec![0.0, 0.0, 0.5, 2.0, 2.0]).unwrap();
        let base = Curve::from(BSplineCurve::from_nurb(net, 3, false));
        let wrapped = Curve::from(
            ProjectedCurve::new(
                base.clone(),
                Some(Vec3::ZERO),
                Some(Vec3::Z),
                None,
                ProjectionType::Parallel,
                OwnsCurve::Yes,
            )
            .unwrap(),
        );
        let far = (1.0 + a * a).sqrt();
        for (name, curve) in [("spline", &base), ("wrapper", &wrapped)] {
            for op in [Minimize, ProjectedMinimize] {
                let got = projected_answers(
                    curve,
                    (0.0, 2.0),
                    op,
                    Vec3::ZERO,
                    1.0,
                    SolutionRequested::All,
                );
                assert_eq!(got, vec![(0.5, 1.0)], "{name} {op:?}");
            }
            for op in [Maximize, ProjectedMaximize] {
                let mut got = projected_answers(
                    curve,
                    (0.0, 2.0),
                    op,
                    Vec3::ZERO,
                    1.0,
                    SolutionRequested::All,
                );
                got.sort_by(|a, b| a.0.total_cmp(&b.0));
                assert_eq!(got.len(), 2, "{name} {op:?}: {got:?}");
                assert!(got[0].0 == 0.0 && got[1].0 == 2.0, "{name} {op:?}: {got:?}");
                assert!(
                    got.iter().all(|(_, v)| (v - far).abs() < 1e-12),
                    "{name} {op:?}: {got:?}"
                );
            }
        }
    }

    /// A corner that is the farthest point of a polyline stays an answer although the
    /// distance bends up along both legs: (-1, 0) to (0, 1) to (1, 0), seen from (0, -1).
    /// The corner at 0.5 is 2 away, the ends sqrt(2). Seen from (0, 3) the corner is the
    /// nearest point, 2 away, and the ends are the farthest.
    #[test]
    fn a_corner_stays_the_farthest_or_nearest_point_of_a_polyline() {
        use crate::nurbs::crv_basic::Curve as Net;
        use crate::nurbs::math::{CPoint, NOW};
        use SolutionRequested::{All, Single};
        use SolverOperation::{Maximize, Minimize, ProjectedMaximize, ProjectedMinimize};
        let controls = vec![
            CPoint::new(-1.0, 0.0, 0.0, NOW),
            CPoint::new(0.0, 1.0, 0.0, NOW),
            CPoint::new(1.0, 0.0, 0.0, NOW),
        ];
        let net = Net::new(controls, 1, vec![0.0, 0.0, 0.5, 1.0, 1.0]).unwrap();
        let roof = Curve::from(BSplineCurve::from_nurb(net, 3, false));
        let whole = (0.0, 1.0);
        for (tolerance, requested) in [(1e-6, Single), (1e-6, All), (0.1, All)] {
            for op in [Maximize, ProjectedMaximize] {
                let below = Vec3::new(0.0, -1.0, 0.0);
                let got = projected_answers(&roof, whole, op, below, tolerance, requested);
                assert_eq!(got.len(), 1, "{op:?} {tolerance} {requested:?}: {got:?}");
                assert!(
                    (got[0].0 - 0.5).abs() < 1e-9 && (got[0].1 - 2.0).abs() < 1e-9,
                    "{op:?} {tolerance} {requested:?}: {got:?}"
                );
            }
            for op in [Minimize, ProjectedMinimize] {
                let above = Vec3::new(0.0, 3.0, 0.0);
                let got = projected_answers(&roof, whole, op, above, tolerance, requested);
                assert_eq!(got.len(), 1, "{op:?} {tolerance} {requested:?}: {got:?}");
                assert!(
                    (got[0].0 - 0.5).abs() < 1e-9 && (got[0].1 - 2.0).abs() < 1e-9,
                    "{op:?} {tolerance} {requested:?}: {got:?}"
                );
            }
        }
    }

    #[test]
    fn point_solution_range_is_degenerate() {
        let k = &Kernel::default();
        let c = cubic();
        let mut s: Solution<Obj> = Solution::new();
        s.solution_type = SolutionType::SingleValue;
        assert_eq!(
            c.classify_intersecting_range_solution(k, &c, &s).unwrap(),
            (true, None)
        );
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Obj;
    impl SolutionObject for Obj {
        fn kind(&self) -> crate::geom::solution_array::ObjectKind {
            crate::geom::solution_array::ObjectKind::Other
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct CurveId(usize);
    impl SolutionObject for CurveId {
        fn kind(&self) -> crate::geom::solution_array::ObjectKind {
            crate::geom::solution_array::ObjectKind::Other
        }
    }

    fn range_solution(start: [f64; 2], end: [f64; 2]) -> Solution<CurveId> {
        let mut sol = Solution::new();
        sol.solution_type = SolutionType::RangeOfValues;
        sol.num_variables = 2;
        sol.num_objects = 2;
        sol.objects[0] = Some(CurveId(0));
        sol.objects[1] = Some(CurveId(1));
        sol.start.parameters[..2].copy_from_slice(&start);
        sol.end.parameters[..2].copy_from_slice(&end);
        sol
    }

    #[test]
    fn range_refinement_polishes_both_ends_in_each_parameter_direction() {
        let k = Kernel::default();
        // The line and quadratic bow meet exactly at x=0 and x=1.
        for reverse1 in [false, true] {
            for reverse2 in [false, true] {
                let line = Curve::from(HermiteCurve::new(
                    if reverse1 { Vec3::X } else { Vec3::ZERO },
                    if reverse1 { -Vec3::X } else { Vec3::X },
                    if reverse1 { Vec3::ZERO } else { Vec3::X },
                    if reverse1 { -Vec3::X } else { Vec3::X },
                    3,
                ));
                let bow = Curve::from(HermiteCurve::new(
                    if reverse2 { Vec3::X } else { Vec3::ZERO },
                    Vec3::new(if reverse2 { -1.0 } else { 1.0 }, 0.1, 0.0),
                    if reverse2 { Vec3::ZERO } else { Vec3::X },
                    Vec3::new(if reverse2 { -1.0 } else { 1.0 }, -0.1, 0.0),
                    3,
                ));
                let parameter = |x: f64, reverse| if reverse { 1.0 - x } else { x };
                let mut sol = range_solution(
                    [parameter(0.0001, reverse1), parameter(0.0001, reverse2)],
                    [parameter(0.9999, reverse1), parameter(0.9999, reverse2)],
                );
                for end in [&mut sol.start, &mut sol.end] {
                    end.solution_value = line
                        .evaluate_point(&k, end.parameters[0])
                        .unwrap()
                        .distance(bow.evaluate_point(&k, end.parameters[1]).unwrap());
                    assert!(end.solution_value > 1e-6);
                }
                let mut solutions = SolutionArray::new();
                solutions.add(&sol);
                let curves = [&line, &bow];
                refine_cc_solutions(&k, &mut solutions, |id| {
                    id.and_then(|CurveId(i)| curves.get(i).copied())
                })
                .unwrap();
                let refined = solutions.get(0).unwrap();
                for (end, x) in [(refined.start, 0.0), (refined.end, 1.0)] {
                    assert!(
                        end.solution_value < 1e-10,
                        "{reverse1:?}, {reverse2:?}: {end:?}"
                    );
                    assert!((end.parameters[0] - parameter(x, reverse1)).abs() < 1e-8);
                    assert!((end.parameters[1] - parameter(x, reverse2)).abs() < 1e-8);
                }
            }
        }
    }

    #[test]
    fn range_refinement_rejects_an_end_jump_to_the_start() {
        let k = Kernel::default();
        let line = Curve::from(HermiteCurve::new(Vec3::ZERO, Vec3::X, Vec3::X, Vec3::X, 3));
        let direction = Vec3::new(1.0, 0.1, 0.0);
        let crossing = Curve::from(HermiteCurve::new(
            Vec3::ZERO,
            direction,
            direction,
            direction,
            3,
        ));
        // The only intersection is at zero. The end solve converges there too,
        // but accepting it would collapse almost the entire candidate range.
        let mut sol = range_solution([0.0001; 2], [0.9; 2]);
        sol.start.solution_value = 0.00001;
        sol.end.solution_value = 0.09;
        let mut solutions = SolutionArray::new();
        solutions.add(&sol);
        let curves = [&line, &crossing];
        refine_cc_solutions(&k, &mut solutions, |id| {
            id.and_then(|CurveId(i)| curves.get(i).copied())
        })
        .unwrap();
        let refined = solutions.get(0).unwrap();
        assert!(refined.start.solution_value < 1e-10);
        assert_eq!(refined.end, sol.end);
    }

    #[test]
    fn span_accuracy_of_exact_hermite_passes() {
        let k = &Kernel::default();
        let c = cubic();
        let a = c.evaluate(k, 0.0, 1, true, false).unwrap();
        let b = c.evaluate(k, 1.0, 1, false, false).unwrap();
        let r = test_span_accuracy(k, &c, 1.0, 0.0, [a[0], a[1]], 1.0, [b[0], b[1]], 1e-9, true)
            .unwrap();
        assert!(r.passes);
        assert!(r.max_dist < 1e-12);
    }

    #[test]
    fn optional_fast_line_result_array_is_priced_before_returning() {
        use crate::curve::line::Line;
        use crate::geom::context::ProofWork;
        let original = Kernel::default();
        let curve = Curve::from(Line::from_points(Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0), 3));
        let interval = curve.natural_interval();
        let point = Vec3::new(2.5, 2.0, 0.0);
        let expected = curve
            .drop_point(
                &original,
                &interval,
                point,
                None,
                1e-8,
                None,
                SolverOperation::Minimize,
            )
            .unwrap();
        assert!(expected.success);
        assert!((expected.parameter - 0.25).abs() < 1e-9);
        assert!((expected.distance - 2.0).abs() < 1e-9);
        let allowance = crate::prism::sheet::READ_WORK;
        let work = ProofWork::new(allowance);
        let query = original.optional_proof_view(&work).unwrap();
        // The simple line takes the existing immediate fast return, never a tree.
        // This headroom admits its one-result Vec but not the outer result array.
        assert!(work.charge(Some(u64::try_from(allowance - 6400).unwrap())));
        assert!(!work.is_disabled());
        assert!(matches!(
            curve.drop_point(
                &query,
                &interval,
                point,
                None,
                1e-8,
                None,
                SolverOperation::Minimize,
            ),
            Err(SolidError::OutOfFuel { .. })
        ));
        assert!(work.is_disabled());
        let ample = ProofWork::new(allowance);
        let query = original.optional_proof_view(&ample).unwrap();
        let actual = curve
            .drop_point(
                &query,
                &interval,
                point,
                None,
                1e-8,
                None,
                SolverOperation::Minimize,
            )
            .unwrap();
        assert_eq!(actual.success, expected.success);
        assert_eq!(actual.parameter.to_bits(), expected.parameter.to_bits());
        assert_eq!(actual.distance.to_bits(), expected.distance.to_bits());
        assert!(!ample.is_disabled());
        let after = curve
            .drop_point(
                &original,
                &interval,
                point,
                None,
                1e-8,
                None,
                SolverOperation::Minimize,
            )
            .unwrap();
        assert_eq!(after.parameter.to_bits(), expected.parameter.to_bits());
        assert_eq!(after.distance.to_bits(), expected.distance.to_bits());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
