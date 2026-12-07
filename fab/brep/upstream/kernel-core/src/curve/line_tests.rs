
    use super::*;
    use crate::math::det;

    /// `segments_apart` says "apart" only where `intersect_with_line` finds nothing, on
    /// segments of every relative placement: crossing, touching, overlapping, within
    /// and beyond the tolerance, parallel and skew (#14329).
    #[test]
    fn segments_apart_only_where_line_line_finds_nothing() {
        let tol = 1e-3;
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 11) as f64 / (1u64 << 53) as f64
        };
        let (mut apart, mut near) = (0, 0);
        for _ in 0..20_000 {
            let mut point =
                |scale: f64| Vec3::new(next() * scale, next() * scale, (next() - 0.5) * 4.0 * tol);
            let (a, b) = (point(4.0), point(4.0));
            let (c, d) = (point(4.0), point(4.0));
            let line = |p: Vec3, q: Vec3| {
                let domain = Extent1d::from_min_max(0.0, (q - p).length());
                Line::bounded(p, q - p, &domain, &BoundedLineOptions::default())
            };
            let (l1, l2) = (line(a, b), line(c, d));
            let i1 = l1.natural_interval();
            let i2 = l2.natural_interval();
            let found = l1
                .intersect_with_line::<u8>(&i1, &l2, &i2, tol, None, None)
                .unwrap();
            if l1.segments_apart(&i1, &l2, &i2, tol) {
                apart += 1;
                assert!(found.solutions.is_empty(), "{a:?} {b:?} / {c:?} {d:?}");
                assert!(!found.needs_more_intersections);
            } else {
                near += 1;
            }
        }
        // both answers occur
        assert!(apart > 1_000 && near > 1_000, "{apart} apart, {near} near");
        // a line is never apart from itself
        let l = seg();
        let ivl = l.natural_interval();
        assert!(!l.segments_apart(&ivl, &l, &ivl, tol));
    }

    fn seg() -> Line {
        Line::bounded(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            &Extent1d::from_min_max(2.0, 7.0),
            &BoundedLineOptions {
                scale: 2.0,
                ..BoundedLineOptions::default()
            },
        )
    }

    #[test]
    fn tessellate_rejects_unallocatable_segment_counts() {
        // fuzz (curve_p1): `min_segments = i64::MAX` aborted on allocation
        let l = seg();
        let ivl = l.natural_interval();
        let all = TessellationRequest {
            parameters: true,
            points: true,
            tangents: true,
        };
        assert!(matches!(
            l.tessellate(&ivl, u64::MAX, all),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            l.tessellate(&ivl, u64::MAX >> 1, all),
            Err(SolidError::InvalidInput { .. })
        ));
        let t = l.tessellate(&ivl, 4, all).unwrap();
        assert_eq!(t.parameters.len(), 5);
        assert_eq!(t.points.len(), 5);
        assert_eq!(t.tangents.len(), 5);
    }

    #[test]
    fn bounded_line_maps_domains() {
        let mut l = seg();
        assert_eq!(l.natural_interval(), Extent1d::from_min_max(2.0, 7.0));
        assert_eq!(l.evaluate_point(2.0), Vec3::new(4.0, 0.0, 0.0));
        assert_eq!(l.evaluate_point(7.0), Vec3::new(14.0, 0.0, 0.0));
        let e = l.ends().unwrap();
        assert_eq!(e.start, Vec3::new(4.0, 0.0, 0.0));
        assert_eq!(e.end, Vec3::new(14.0, 0.0, 0.0));
        assert_eq!(l.length(&l.natural_interval()), 10.0);
        assert!(l.is_kind_of(Line::TYPE));
        assert!(l.is_kind_of(BSplineCurve::TYPE));
    }

    #[test]
    fn inside_out_reverses_nurb() {
        let mut l = Line::bounded(
            Vec3::ZERO,
            Vec3::new(1.0, 0.0, 0.0),
            &Extent1d::from_min_max(0.0, 2.0),
            &BoundedLineOptions {
                inside_out: true,
                ..BoundedLineOptions::default()
            },
        );
        let e = l.ends().unwrap();
        assert_eq!(e.start, Vec3::new(2.0, 0.0, 0.0));
        assert_eq!(e.end, Vec3::ZERO);
        assert_eq!(l.evaluate_point(0.0), Vec3::new(2.0, 0.0, 0.0));
        assert_eq!(l.evaluate(0.0, 1)[1], Vec3::new(-1.0, 0.0, 0.0));
    }

    #[test]
    fn two_point_line_has_no_nurb() {
        let l = Line::from_points(Vec3::ZERO, Vec3::new(0.0, 3.0, 4.0), 3);
        assert!(l.base().gw_nurb().is_none());
        assert_eq!(l.line_scale(), 5.0);
        assert_eq!(l.natural_interval(), Extent1d::from_min_max(0.0, 1.0));
        assert_eq!(l.length(&l.natural_interval()), 5.0);
        let d = Line::from_points(Vec3::ZERO, Vec3::ZERO, 3);
        assert_eq!(d.step_interval(), Extent1d::from_min_max(0.0, 0.0));
        assert!(d.is_degenerate(0.0, None));
    }

    #[test]
    fn reversed_line_join() {
        // prog_test my_test_reversed_line_join, one case
        let mut l = seg();
        let other = Line::bounded(
            Vec3::new(14.0, 0.0, 0.0),
            Vec3::new(6.0, 0.0, 0.0),
            &Extent1d::from_min_max(0.0, 2.0),
            &BoundedLineOptions {
                scale: 3.0,
                ..BoundedLineOptions::default()
            },
        );
        l.join_with(1, &Curve::from(other), 0, Some(1e-7)).unwrap();
        let e = l.ends().unwrap();
        assert!(e.end.distance(Vec3::new(20.0, 0.0, 0.0)) < 1e-7);
    }

    #[test]
    fn line_join_refusals_name_the_check() {
        // seg() runs from (4, 0, 0) to (14, 0, 0); its end 1 is joined
        let x = |a: f64, b: f64| Vec3::new(a, b, 0.0);
        // a line that starts 1 past the end
        let apart = Curve::from(Line::from_points(x(15.0, 0.0), x(20.0, 0.0), 3));
        let err = seg().join_with(1, &apart, 0, Some(1e-7)).unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::JoinMismatch {
                check: JoinCheck::JoinPoint,
                off: 1.0,
                tolerance: 1e-7
            })
        );
        assert_eq!(crate::error::upstream_status(&err), Some(1001));
        // a line from the end that turns off the line through both
        let bent = Curve::from(Line::from_points(x(14.0, 0.0), x(20.0, 1.0), 3));
        let err = seg().join_with(1, &bent, 0, Some(1e-7)).unwrap_err();
        // the join point's distance from the line from (4, 0, 0) to (20, 1, 0)
        let off = 10.0 / 257f64.sqrt();
        match err.curve_failure() {
            Some(&CurveFailure::JoinMismatch {
                check: JoinCheck::Collinear,
                off: o,
                tolerance,
            }) => {
                assert!((o - off).abs() < 1e-12, "{o} {off}");
                assert_eq!(tolerance, 1e-7);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(crate::error::upstream_status(&err), Some(1001));
        // a quarter circle from the end
        let k = Kernel::default();
        let arc = Ellipse::new_circle(
            &k,
            x(14.0, 1.0),
            Vec3::new(0.0, -1.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Extent1d::from_min_max(0.0, 90.0),
            1.0,
            &crate::curve::ellipse::EllipseOptions::default(),
        )
        .unwrap();
        let err = seg()
            .join_with(1, &Curve::from(arc), 0, Some(1e-7))
            .unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::JoinOtherNotStraight { tolerance: 1e-7 })
        );
        assert_eq!(crate::error::upstream_status(&err), Some(1001));
    }

    #[test]
    fn drop_and_solve() {
        let l = seg();
        let s = l
            .drop_point_fast::<u8>(
                &l.natural_interval(),
                SolverOperation::Minimize,
                Vec3::new(20.0, 1.0, 0.0),
                1e-6,
                None,
                None,
            )
            .unwrap();
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].start.parameters[0], 7.0);
        let err = l
            .drop_point_fast::<u8>(
                &l.natural_interval(),
                SolverOperation::Maximize,
                Vec3::new(20.0, 1.0, 0.0),
                1e-6,
                None,
                None,
            )
            .unwrap_err();
        assert_eq!(
            err.curve_failure(),
            Some(&CurveFailure::FastDropUnavailable {
                reason: FastDropBlock::Operation
            })
        );
        assert_eq!(crate::error::upstream_status(&err), Some(1001));
        let g = l.global_point_solve_step::<u8>(
            &l.step_interval(),
            SolverOperation::Maximize,
            Vec3::new(9.0, 0.0, 0.0),
            1e-6,
            None,
        );
        assert_eq!(g.len(), 2);
        let (t, loc) = l.step_inversion(Vec3::new(6.0, 0.0, 0.0));
        assert_eq!(t, 3.0);
        assert_eq!(loc, CurveLocationType::Interior);
    }

    #[test]
    fn line_line_intersection() {
        let a = Line::from_points(Vec3::ZERO, Vec3::new(2.0, 0.0, 0.0), 3);
        let b = Line::from_points(Vec3::new(1.0, -1.0, 0.0), Vec3::new(1.0, 1.0, 0.0), 3);
        let r = a
            .intersect_with_line::<u8>(
                &a.natural_interval(),
                &b,
                &b.natural_interval(),
                1e-6,
                None,
                None,
            )
            .unwrap();
        assert_eq!(r.solutions.len(), 1);
        assert!((r.solutions[0].start.parameters[0] - 0.5).abs() < 1e-12);
        assert!(!r.needs_more_intersections);
    }

    #[test]
    fn trim_and_reverse() {
        let mut l = seg();
        l.trim(&Extent1d::from_min_max(3.0, 5.0), TrimMode::Notify)
            .unwrap();
        assert_eq!(l.step_interval(), Extent1d::from_min_max(3.0, 5.0));
        assert_eq!(l.natural_interval(), Extent1d::from_min_max(3.0, 5.0));
        let n = l.reverse_parameterization(&Extent1d::from_min_max(3.0, 5.0));
        assert_eq!(n, Extent1d::from_min_max(3.0, 5.0));
        assert_eq!(l.line_vector(), Vec3::new(-1.0, 0.0, 0.0));
    }

    #[test]
    fn segment_requires_distinct_points() {
        assert!(Line::create_line_segment(3, Vec3::ZERO, Vec3::ZERO, None).is_err());
        let s = Line::create_line_segment(
            3,
            Vec3::ZERO,
            Vec3::X,
            Some(&Extent1d::from_min_max(0.0, 4.0)),
        )
        .unwrap();
        assert_eq!(s.natural_interval(), Extent1d::from_min_max(0.0, 4.0));
        assert_eq!(s.step_interval(), Extent1d::from_min_max(0.0, 1.0));
    }

    #[test]
    fn an_exact_line_point_requires_an_exact_parameter_and_coordinates() {
        let analytic_domain = Extent1d::from_min_max(0.0, 1.0);
        let natural_domain = Extent1d::from_min_max(1.0, 7.0);
        let start = Vec3::new(10.0, 5.0, 4.0);
        let end = Vec3::new(15.0, 5.0, 4.0);
        for inside_out in [false, true] {
            let mut line = Line::bounded(
                start,
                Vec3::X,
                &analytic_domain,
                &BoundedLineOptions {
                    scale: 5.0,
                    inside_out,
                    ..BoundedLineOptions::default()
                },
            );
            line.edit_parameterization(&natural_domain).unwrap();
            let (first, last) = if inside_out {
                (end, start)
            } else {
                (start, end)
            };
            assert_eq!(line.exact_point_at_parameter(1.0), Some(first));
            assert_eq!(line.exact_point_at_parameter(7.0), Some(last));
            assert_eq!(line.exact_point_at_parameter(4.0), None);
        }

        let line = Line::infinite(Vec3::X, Vec3::X, 3, true);
        assert_eq!(line.exact_point_at_parameter(1.0), Some(Vec3::ZERO));
        // The exact coordinate 1 - 2^-54 lies between adjacent doubles.
        assert_eq!(line.exact_point_at_parameter(f64::EPSILON / 4.0), None);
    }

    /// A parameter whose conversion to the STEP domain rounds away (review on
    /// #16146): on `[-1, 1]` both ways, `t = 2^-54` gives `t + 1 = 1` and the STEP
    /// parameter `0`, while the exact one is `2^-54`; at scale `1e12` the exact end is
    /// `5.55e-5` from the computed one. Its error bound covers that distance (it was `0`).
    #[test]
    fn segment_over_encloses_the_parameter_conversion() {
        let domain = Extent1d::from_min_max(-1.0, 1.0);
        let l = Line::bounded(
            Vec3::ZERO,
            Vec3::X,
            &domain,
            &BoundedLineOptions {
                scale: 1e12,
                ..BoundedLineOptions::default()
            },
        );
        assert_eq!(l.natural_interval(), domain);
        let t = det::powi(2f64, -54);
        assert_eq!(l.convert_t_from_nurbs_to_step(t), 0.0);
        let [lo, hi] = l
            .segment_over(&Extent1d::from_min_max(0.0, t))
            .expect("finite line");
        // the exact ends: x = 0 and x = 1e12 * 2^-54
        let exact_hi = 1e12 * t;
        assert_eq!(hi.0, Vec3::ZERO);
        assert!(hi.1 >= exact_hi, "bound {} below the miss {exact_hi}", hi.1);
        assert!(lo.0.x.abs() <= lo.1);
        // still tight: about 8 ulps of the parameter, times the scale
        assert!(hi.1 < 1e-2);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
