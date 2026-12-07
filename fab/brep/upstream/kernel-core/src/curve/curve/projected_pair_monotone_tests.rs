
    use super::*;
    use crate::geom::solution_array::ObjectKind;
    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::nurbs::math::{CPoint, NOW};

    #[derive(Clone, Copy, PartialEq)]
    struct Handle;
    impl SolutionObject for Handle {
        fn kind(&self) -> ObjectKind {
            ObjectKind::Curve
        }
    }
    fn quadratic(points: [CPoint; 3]) -> Curve {
        Curve::from(
            BSplineCurve::from_data(3, 2, 5, 2, &points, &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap(),
        )
    }
    fn run(a: &Curve, b: &Curve, normal: Vec3) -> Result<SolutionArray<Handle>> {
        solve(
            &Kernel::default(),
            [a, b],
            [a.natural_interval(), b.natural_interval()],
            normal,
            0.0,
            [None, None],
            None,
        )
    }

    fn original_gen1839() -> (Curve, [Extent1d; 2]) {
        // Exact original homogeneous controls, checked by an independent Fraction oracle
        // (`projected_pair_monotone_witness_3060.py`, at the tag `port-history`).
        let a = quadratic([
            CPoint::new(11.842545634155265, 7.344713691606567, 5.46251826429733, 1.0),
            CPoint::new(
                6.776096256477461,
                10.257732173030126,
                5.881478943491939,
                0.829018189211171,
            ),
            CPoint::new(
                1.8974778199934033,
                11.021078891759203,
                6.655645433105123,
                1.0,
            ),
        ]);
        let domains = [
            Extent1d::from_min_max(0.11409671825899509, 0.43561427937496744),
            Extent1d::from_min_max(0.03474215986040488, 0.4670833692125368),
        ];
        (a, domains)
    }

    #[test]
    fn original_gen1839_identical_rational_all_has_the_opposite_corner_maximum() {
        let (a, domains) = original_gen1839();
        let b = a.clone();
        assert!(supports([&a, &b], domains));
        let result = solve::<Handle>(
            &Kernel::default(),
            [&a, &b],
            domains,
            Vec3::Z,
            1e-4,
            [None, None],
            None,
        )
        .unwrap();
        assert_eq!(result.len(), 1);
        let answer = &result.as_slice()[0];
        assert!((answer.start.solution_value - 4.408015599603469).abs() < 1e-12);
        assert_eq!(answer.start.parameters[0], domains[0].max());
        assert_eq!(answer.start.parameters[1], domains[1].min());
    }

    #[test]
    fn public_api_original_gen1839_all_is_green_and_selected_refusals_propagate() {
        use crate::curve::curve::p9::CurveSolveOptions;
        use crate::geom::global_solver::{SolutionRequested, SolverOperation};
        let k = Kernel::default();
        let normal = [Vec3::Z];
        let opts = CurveSolveOptions::<Handle> {
            opt_vectors: Some(&normal),
            ..Default::default()
        };
        let (a, [ia, ib]) = original_gen1839();
        let b = a.clone();
        let answers = a
            .global_curve_solve(
                &k,
                &ia,
                &b,
                &ib,
                SolverOperation::ProjectedMaximize,
                1e-4,
                &opts,
                SolutionRequested::All,
            )
            .unwrap();
        assert_eq!(answers.len(), 1);
        let answer = &answers.as_slice()[0];
        assert!((answer.start.solution_value - 4.408015599603469).abs() < 1e-12);
        assert!(ia.contains_value(answer.start.parameters[0], 0.0));
        assert!(ib.contains_value(answer.start.parameters[1], 0.0));
        assert!(a
            .natural_interval()
            .contains_value(answer.start.parameters[0], 0.0));
        assert!(b
            .natural_interval()
            .contains_value(answer.start.parameters[1], 0.0));

        let nonmonotone = quadratic([
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(0.5, 1.0, 0.0, NOW),
            CPoint::new(1.0, 0.0, 0.0, NOW),
        ]);
        let domain = nonmonotone.natural_interval();
        assert!(matches!(
            nonmonotone.global_curve_solve(
                &k,
                &domain,
                &nonmonotone,
                &domain,
                SolverOperation::ProjectedMaximize,
                1e-4,
                &opts,
                SolutionRequested::All
            ),
            Err(SolidError::Unsupported { .. })
        ));
    }

    #[test]
    fn offset_circle_all_fixture_stays_on_its_unchanged_path() {
        use crate::curve::curve::p9::CurveSolveOptions;
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::geom::global_solver::{SolutionRequested, SolverOperation};
        use crate::nurbs::b_spline_curve::NurbCircleParam;
        let circle = |center, radius| {
            Curve::from(
                BSplineCurve::create_circle_segment(
                    3,
                    &Axis2Placement::new(center, Vec3::X, Vec3::Y),
                    radius,
                    0.0,
                    360.0,
                    NurbCircleParam::Quadratic,
                )
                .unwrap(),
            )
        };
        let a = circle(Vec3::ZERO, 1.0);
        let b = circle(Vec3::new(3.0, 0.0, 2.0), 0.5);
        let intervals = [a.natural_interval(), b.natural_interval()];
        assert!(!supports([&a, &b], intervals));
        assert!(!super::super::projected_pair_all::supports(
            [&a, &b],
            intervals
        ));
        let normal = [Vec3::Z];
        let opts = CurveSolveOptions::<Handle> {
            opt_vectors: Some(&normal),
            ..Default::default()
        };
        let answers = a
            .global_curve_solve(
                &Kernel::default(),
                &intervals[0],
                &b,
                &intervals[1],
                SolverOperation::ProjectedMaximize,
                1e-5,
                &opts,
                SolutionRequested::All,
            )
            .unwrap();
        assert!(!answers.is_empty());
        assert!(answers
            .as_slice()
            .iter()
            .all(|answer| (answer.start.solution_value - 4.5).abs() <= 1e-5));
    }

    #[test]
    fn monotone_certificate_is_not_limited_to_axis_projection() {
        let a = quadratic([
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(0.5, 5.0, 0.0, NOW),
            CPoint::new(1.0, 12.0, 0.0, NOW),
        ]);
        let n = Vec3::new(1.0, 1.0, 1.0);
        let result = run(&a, &a, n).unwrap();
        assert_eq!(result.len(), 2);
        let expected = n.cross(Vec3::new(1.0, 12.0, 0.0)).cross(n).length();
        for answer in result.as_slice() {
            assert!((answer.start.solution_value - expected).abs() < 1e-12);
        }
    }

    #[test]
    fn selected_nonmonotone_definition_refuses_instead_of_falling_back() {
        let a = quadratic([
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(0.5, 1.0, 0.0, NOW),
            CPoint::new(1.0, 0.0, 0.0, NOW),
        ]);
        assert!(supports(
            [&a, &a],
            [a.natural_interval(), a.natural_interval()]
        ));
        assert!(matches!(
            run(&a, &a, Vec3::Z),
            Err(SolidError::Unsupported { .. })
        ));
    }

    #[test]
    fn distinct_definitions_are_outside_the_structural_class() {
        let a = quadratic([
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(0.5, 1.0, 0.0, NOW),
            CPoint::new(1.0, 3.0, 0.0, NOW),
        ]);
        let b = quadratic([
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(0.5, 1.0, 0.0, NOW),
            CPoint::new(1.0, 3.00000001, 0.0, NOW),
        ]);
        assert!(!supports(
            [&a, &b],
            [a.natural_interval(), b.natural_interval()]
        ));
    }

    #[test]
    fn ordered_parameter_extrema_cover_disjoint_overlap_and_touching_intervals() {
        let a = quadratic([
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(0.5, 0.5, 0.0, NOW),
            CPoint::new(1.0, 2.0, 0.0, NOW),
        ]);
        for (first, second, expected) in [
            ([0.0, 0.2], [0.7, 1.0], vec![[0.0, 1.0]]),
            ([0.7, 1.0], [0.0, 0.2], vec![[1.0, 0.0]]),
            ([0.0, 0.7], [0.3, 1.0], vec![[0.0, 1.0], [0.7, 0.3]]),
            ([0.0, 0.5], [0.5, 1.0], vec![[0.0, 1.0]]),
        ] {
            let domains = [
                Extent1d::from_min_max(first[0], first[1]),
                Extent1d::from_min_max(second[0], second[1]),
            ];
            assert!(supports([&a, &a], domains));
            // Large retention makes the classifier, rather than scalar pruning,
            // responsible for excluding all the nonmaximal corners.
            let result = solve::<Handle>(
                &Kernel::default(),
                [&a, &a],
                domains,
                Vec3::Z,
                100.0,
                [None, None],
                None,
            )
            .unwrap();
            assert_eq!(result.len(), expected.len(), "{first:?} x {second:?}");
            for wanted in expected {
                assert!(result
                    .as_slice()
                    .iter()
                    .any(
                        |answer| [answer.start.parameters[0], answer.start.parameters[1]] == wanted
                    ));
            }
        }
    }

    #[test]
    fn zero_normal_refuses_a_nonisolated_projected_solution_set() {
        let a = quadratic([
            CPoint::new(0.0, 0.0, 0.0, NOW),
            CPoint::new(0.5, 0.5, 0.0, NOW),
            CPoint::new(1.0, 2.0, 0.0, NOW),
        ]);
        assert!(matches!(
            run(&a, &a, Vec3::ZERO),
            Err(SolidError::Unsupported { .. })
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
