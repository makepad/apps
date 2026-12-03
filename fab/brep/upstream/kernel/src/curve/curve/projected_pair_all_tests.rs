
    use super::*;
    use crate::geom::solution_array::ObjectKind;
    use crate::nurbs::b_spline_curve::BSplineCurve;

    #[derive(Clone, Copy, PartialEq)]
    struct Handle;
    impl SolutionObject for Handle {
        fn kind(&self) -> ObjectKind {
            ObjectKind::Curve
        }
    }
    fn segment(a: [f64; 3], b: [f64; 3]) -> Curve {
        Curve::from(
            BSplineCurve::create_line_segment(3, Vec3::from_array(a), Vec3::from_array(b)).unwrap(),
        )
    }
    fn run(a: &Curve, b: &Curve, tolerance: f64) -> Result<SolutionArray<Handle>> {
        solve(
            &Kernel::default(),
            [a, b],
            [a.natural_interval(), b.natural_interval()],
            Vec3::new(0.0, 0.0, 1.0),
            tolerance,
            [None, None],
            None,
        )
    }
    #[test]
    fn all_retains_both_isolated_equal_maxima() {
        let a = segment([-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let b = segment([-0.5, 0.5, 0.0], [0.5, 0.5, 0.0]);
        let answers = run(&a, &b, 1e-8).unwrap();
        assert_eq!(answers.len(), 2);
        for answer in answers.as_slice() {
            assert!((answer.start.solution_value - 2.5_f64.sqrt()).abs() < 1e-8);
        }
        assert_ne!(
            answers.as_slice()[0].start.parameters,
            answers.as_slice()[1].start.parameters
        );
    }
    #[test]
    fn all_refuses_unresolved_reported_value_ordering_without_borrowing_rounding() {
        let a = segment([-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let b = segment([-0.5, 0.5, 0.0], [0.5 + 4.0 * f64::EPSILON, 0.5, 0.0]);
        // The two exact constrained extrema differ by only a few ulps. A
        // reported-value winner does not prove the other is outside zero slack
        // when their definition intervals still overlap.
        assert!(matches!(
            run(&a, &b, 0.0),
            Err(SolidError::Unsupported { .. })
        ));
        assert_eq!(run(&a, &b, 1e-8).unwrap().len(), 2);
    }

    #[test]
    fn all_zero_retention_slack_accepts_its_own_arithmetic_enclosure() {
        let a = segment([-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let b = segment([-0.5, 0.5, 0.0], [0.5, 0.5, 0.0]);
        let result = run(&a, &b, 0.0).unwrap();
        assert_eq!(result.len(), 2);
        assert_eq!(result.as_slice()[0].start.solution_value, 2.5_f64.sqrt());
    }
    #[test]
    fn structural_selector_excludes_unowned_geometric_classes() {
        use crate::nurbs::math::{CPoint, NOW};
        let line = segment([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let points = [
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(1.0, 1.0, 0.0, NOW),
            CPoint::new(2.0, 0.0, 0.0, NOW),
        ];
        let polyline = Curve::from(
            BSplineCurve::from_data(3, 2, 4, 1, &points, &[0.0, 0.0, 0.5, 1.0, 1.0]).unwrap(),
        );
        let quadratic = Curve::from(
            BSplineCurve::from_data(3, 2, 5, 2, &points, &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap(),
        );
        let weighted = Curve::from(
            BSplineCurve::from_data(
                3,
                1,
                3,
                1,
                &[points[0], CPoint::new(1.0, 1.0, 0.0, 2.0)],
                &[0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
        );
        let whole = Extent1d::from_min_max(0.0, 1.0);
        assert!(supports([&line, &line], [whole, whole]));
        assert!(!supports([&polyline, &line], [whole, whole]));
        assert!(supports(
            [&polyline, &line],
            [Extent1d::from_min_max(0.1, 0.4), whole]
        ));
        assert!(!supports([&weighted, &line], [whole, whole]));
        assert!(!supports([&quadratic, &line], [whole, whole]));
    }

    #[test]
    fn all_preserves_existing_ordered_parameter_duplicate_rule() {
        let a = segment([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let small = Extent1d::from_min_max(0.3, 0.30001);
        let result = solve::<Handle>(
            &Kernel::default(),
            [&a, &a],
            [small, small],
            Vec3::new(0.0, 0.0, 1.0),
            1e-8,
            [None, None],
            None,
        )
        .unwrap();
        // Ordered endpoints differ, but by less than the existing 1e-4 of
        // the natural parameter domain. This is a duplicate, not a new root.
        assert_eq!(result.len(), 1);
    }
    #[test]
    fn all_band_retains_or_excludes_second_maximum_by_caller_tolerance() {
        let a = segment([-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let b = segment([-0.4, 0.5, 0.0], [0.6, 0.5, 0.0]);
        assert_eq!(run(&a, &b, 0.01).unwrap().len(), 1);
        assert_eq!(run(&a, &b, 0.25).unwrap().len(), 2);
    }
    #[test]
    fn all_refuses_a_continuous_projected_maximum_set() {
        let a = segment([0.0, 0.0, -1.0], [0.0, 0.0, 1.0]);
        let b = segment([1.0, 0.0, -1.0], [1.0, 0.0, 1.0]);
        assert!(matches!(
            run(&a, &b, 1e-8),
            Err(SolidError::Unsupported { .. })
        ));
    }

    #[test]
    fn all_applies_an_external_incumbent_without_blanket_refusal() {
        let a = segment([-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let b = segment([-0.4, 0.5, 0.0], [0.6, 0.5, 0.0]);
        let solve_target = |target| {
            solve::<Handle>(
                &Kernel::default(),
                [&a, &b],
                [a.natural_interval(), b.natural_interval()],
                Vec3::new(0.0, 0.0, 1.0),
                0.25,
                [None, None],
                Some(target),
            )
        };
        assert_eq!(solve_target(1.8).unwrap().len(), 1);
        assert!(solve_target(2.0).unwrap().is_empty());
        assert_eq!(solve_target(1.0).unwrap().len(), 2);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
