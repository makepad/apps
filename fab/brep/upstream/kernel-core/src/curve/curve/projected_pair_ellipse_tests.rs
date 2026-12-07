
    use super::*;
    use crate::curve::ellipse::{Ellipse, EllipseOptions};

    #[test]
    fn edge_isolation_proves_unique_maximum_and_excludes_minimum() {
        let roots = isolate(&Kernel::default(), Ivl::new(-2.0, 2.0), |x| {
            Ok((Ivl::from(0.3) - x, Ivl::from(-1.0)))
        })
        .unwrap();
        assert_eq!(roots.len(), 1);
        assert!(roots[0].parameter.lo <= 0.3 && roots[0].parameter.hi >= 0.3);
        assert!(roots[0].parameter.hi - roots[0].parameter.lo < 1e-14);
        assert_eq!(roots[0].original_bracket, Ivl::new(-2.0, 2.0));
        assert!(isolate(&Kernel::default(), Ivl::new(-2.0, 2.0), |x| {
            Ok((x, Ivl::from(1.0)))
        })
        .unwrap()
        .is_empty());
    }

    #[test]
    fn edge_isolation_refuses_unresolved_endpoint_and_continuum() {
        assert!(isolate(&Kernel::default(), Ivl::new(0.0, 1.0), |x| {
            Ok((Ivl::from(0.0) - x, Ivl::from(-1.0)))
        })
        .is_err());
        assert!(isolate(&Kernel::default(), Ivl::new(0.0, 1.0), |_| {
            Ok((Ivl::from(0.0), Ivl::from(0.0)))
        })
        .is_err());
    }

    #[test]
    fn edge_subdivision_covers_two_maxima_and_refuses_a_multiple_root() {
        // g=x-x^3 is the derivative of x^2/2-x^4/4: strict maxima
        // at -1 and +1, and a minimum at zero. Asymmetric limits keep
        // those roots off artificial bisection boundaries.
        let roots = isolate(&Kernel::default(), Ivl::new(-1.8, 1.9), |x| {
            Ok((x - x * x * x, Ivl::from(1.0) - Ivl::from(3.0) * x * x))
        })
        .unwrap();
        assert_eq!(roots.len(), 2);
        for (root, expected) in roots.iter().zip([-1.0, 1.0]) {
            assert!(root.parameter.lo <= expected && expected <= root.parameter.hi);
            assert!(root.parameter.hi - root.parameter.lo < 1e-12);
        }
        // The quartic's flat maximum has a repeated stationary root. A
        // sign-changing g alone cannot replace the required uniqueness proof.
        assert!(isolate(&Kernel::default(), Ivl::new(-0.7, 1.1), |x| {
            Ok((Ivl::from(0.0) - x * x * x, Ivl::from(-3.0) * x * x))
        })
        .is_err());
    }

    #[test]
    fn projected_conic_frame_and_closed_seam_boundaries_are_explicit() {
        let kernel = Kernel::default();
        let make = |rx, ry, end, inside_out| {
            Curve::from(
                Ellipse::new(
                    &kernel,
                    Vec3::ZERO,
                    Vec3::X,
                    Vec3::Y,
                    Extent1d::from_min_max(-90.0, end),
                    rx,
                    ry,
                    &EllipseOptions {
                        inside_out,
                        ..EllipseOptions::default()
                    },
                )
                .unwrap(),
            )
        };
        let circle = make(2.0, 2.0, 100.0, false);
        assert!(!supports(
            [&circle, &circle],
            [circle.natural_interval(); 2]
        ));
        let circle_definition = Definition::of(&circle, circle.natural_interval()).unwrap();
        assert!(projected_frame(&circle, &circle_definition, Vec3::Z).is_err());
        let reversed = make(4.0, 2.0, 100.0, true);
        let reversed_definition = Definition::of(&reversed, reversed.natural_interval()).unwrap();
        projected_frame(&reversed, &reversed_definition, Vec3::new(0.0, 0.0, 2.0)).unwrap();
        let closed = make(4.0, 2.0, 270.0, false);
        assert!(!supports(
            [&closed, &closed],
            [closed.natural_interval(); 2]
        ));
        let query = Query {
            kernel: &kernel,
            curves: [&closed, &closed],
            definitions: [
                Definition::of(&closed, closed.natural_interval()).unwrap(),
                Definition::of(&closed, closed.natural_interval()).unwrap(),
            ],
            normal: Vec3::Z,
        };
        // Closed seam aliases require an endpoint construction; the current
        // finite strict-classifier must refuse instead of inventing an All set.
        assert!(finite_candidates(&query, [closed.natural_interval(); 2]).is_err());
    }

    fn original_ellipse(kernel: &Kernel) -> Curve {
        Curve::from(
            Ellipse::new(
                kernel,
                Vec3::new(1.9892188469923955, -3.246996295465655, -3.4858186076942532),
                Vec3::X,
                Vec3::Y,
                Extent1d::from_min_max(-90.0, 101.59684508222117),
                4.723327346620286,
                2.505285780586296,
                &EllipseOptions::default(),
            )
            .unwrap(),
        )
    }

    #[test]
    fn public_original_ellipse_all_constructs_complete_pairs_and_propagates_refusal() {
        use crate::curve::curve::p9::CurveSolveOptions;
        use crate::geom::global_solver::{SolutionRequested, SolverOperation};
        use crate::geom::solution_array::OperandObject;
        let requested = Extent1d::from_min_max(-12.067776972579878, 65.71806952381752);
        {
            let kernel = Kernel::default();
            let curve = original_ellipse(&kernel);
            let handle = OperandObject::Curve(0, curve.natural_interval());
            for scale in [1.0, 2.0] {
                let normal = [Vec3::Z * scale];
                let tolerance = 1e-5 * scale * scale;
                let expected = 6.327472493603755 * scale * scale;
                let options = CurveSolveOptions {
                    handles: [Some(handle); 2],
                    opt_vectors: Some(&normal),
                    target_distance: None,
                };
                let answers = curve
                    .global_curve_solve(
                        &kernel,
                        &requested,
                        &curve,
                        &requested,
                        SolverOperation::ProjectedMaximize,
                        tolerance,
                        &options,
                        SolutionRequested::All,
                    )
                    .unwrap();
                assert_eq!(answers.len(), 2);
                for answer in answers.as_slice() {
                    let s = answer.start.parameters[0];
                    let t = answer.start.parameters[1];
                    assert!(curve.natural_interval().contains_value(s, 0.0));
                    assert!(curve.natural_interval().contains_value(t, 0.0));
                    assert!((answer.start.solution_value - expected).abs() < 1e-12 * scale * scale);
                    let delta = curve.evaluate_point(&kernel, s).unwrap()
                        - curve.evaluate_point(&kernel, t).unwrap();
                    assert_eq!(
                        answer.start.solution_value,
                        normal[0].cross(delta).cross(normal[0]).length()
                    );
                }
                let options = CurveSolveOptions {
                    target_distance: Some(expected + 1.0),
                    ..options
                };
                assert!(curve
                    .global_curve_solve(
                        &kernel,
                        &requested,
                        &curve,
                        &requested,
                        SolverOperation::ProjectedMaximize,
                        tolerance,
                        &options,
                        SolutionRequested::All,
                    )
                    .unwrap()
                    .is_empty());
            }
            let normal = [Vec3::X];
            let result = curve.global_curve_solve(
                &kernel,
                &requested,
                &curve,
                &requested,
                SolverOperation::ProjectedMaximize,
                1e-5,
                &CurveSolveOptions {
                    handles: [Some(handle); 2],
                    opt_vectors: Some(&normal),
                    target_distance: None,
                },
                SolutionRequested::All,
            );
            assert!(matches!(
                result,
                Err(SolidError::Unsupported {
                    operation: "curve::curve::projected_pair_ellipse",
                    ..
                })
            ));
        }
    }

    #[test]
    fn original_ellipse_edge_encloses_the_stronger_native_parameter_witness() {
        let kernel = Kernel::default();
        let curve = original_ellipse(&kernel);
        assert!(supports([&curve, &curve], [curve.natural_interval(); 2]));
        let definition = Definition::of(&curve, curve.natural_interval()).unwrap();
        projected_frame(&curve, &definition, Vec3::Z).unwrap();
        assert!(projected_frame(&curve, &definition, Vec3::ZERO).is_err());
        assert!(projected_frame(&curve, &definition, Vec3::X).is_err());
        let (fixed, _) = definition.jet(Ivl::from(1.0), None).unwrap();
        let mut roots = Vec::new();
        for piece in definition.pieces(curve.natural_interval()).unwrap() {
            roots.extend(
                isolate(&kernel, piece.range, |t| {
                    edge_jet(&definition, piece, fixed, Vec3::Z, t)
                })
                .unwrap(),
            );
        }
        assert_eq!(roots.len(), 1);
        let root = roots[0].parameter;
        assert!(root.lo < 0.381209626 && root.hi > 0.381209624);
        assert!(root.hi - root.lo < 1e-10);
        // This tests the original native parameter map, not STEP degrees.
        let (point, _) = definition.jet(root, None).unwrap();
        let distance = norm_squared(project(sub(point, fixed), V3::from_vec3(Vec3::Z))).sqrt();
        assert!(distance.lo <= 6.327472493603755 && distance.hi >= 6.327472493603755);
        let piece = definition
            .pieces(curve.natural_interval())
            .unwrap()
            .into_iter()
            .find(|piece| piece.range.lo <= root.lo && root.hi <= piece.range.hi)
            .unwrap();
        let objective = edge_value_over(&definition, piece, fixed, Vec3::Z, root).unwrap();
        assert!(objective.lo <= 6.327472493603755 && objective.hi >= 6.327472493603755);
        assert!(objective.hi - objective.lo < 2e-11);
        let query = Query {
            kernel: &kernel,
            curves: [&curve, &curve],
            definitions: [
                Definition::of(&curve, curve.natural_interval()).unwrap(),
                Definition::of(&curve, curve.natural_interval()).unwrap(),
            ],
            normal: Vec3::Z,
        };
        let maxima = finite_candidates(&query, [curve.natural_interval(); 2]).unwrap();
        let best_lower = maxima
            .iter()
            .map(|maximum| maximum.point.lower)
            .fold(0.0_f64, f64::max);
        for maximum in &maxima {
            if maximum.objective.hi >= best_lower - 0.5 {
                assert!(
                    maximum.objective.hi <= maximum.point.upper,
                    "root parameters={:?}, objective={:?}, point=[{},{}], reported={}",
                    maximum.point.parameters,
                    maximum.objective,
                    maximum.point.lower,
                    maximum.point.upper,
                    maximum.point.reported
                );
            }
        }
        for tolerance in [0.0, 1e-5, 0.5] {
            let answers = solve::<crate::geom::solution_array::OperandObject>(
                &kernel,
                [&curve, &curve],
                [curve.natural_interval(); 2],
                Vec3::Z,
                tolerance,
                [None, None],
                None,
            )
            .unwrap();
            assert!(!answers.is_empty());
            if tolerance > 0.0 {
                assert_eq!(answers.len(), 2);
            }
            for answer in answers.as_slice() {
                assert!((answer.start.solution_value - 6.327472493603755).abs() < 1e-12);
            }
        }

        let global_upper = maxima
            .iter()
            .map(|m| m.objective.hi)
            .fold(0.0_f64, f64::max);
        let retained: Vec<_> = maxima
            .iter()
            .filter(|m| m.point.reported >= global_upper - 1e-5)
            .collect();
        assert_eq!(retained.len(), 2);
        for maximum in retained {
            assert!((maximum.point.reported - 6.327472493603755).abs() < 1e-12);
            assert!(maximum.point.parameters.contains(&1.0));
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
