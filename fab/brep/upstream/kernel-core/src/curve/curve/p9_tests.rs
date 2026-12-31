
    use super::*;

    fn segment(a: [f64; 3], b: [f64; 3]) -> Curve {
        Curve::from(
            BSplineCurve::create_line_segment(3, Vec3::from_array(a), Vec3::from_array(b)).unwrap(),
        )
    }

    fn handles(c1: &Curve, c2: &Curve) -> [Option<CurveHandle>; 2] {
        [
            Some(CurveHandle::curve(0, c1.natural_interval())),
            Some(CurveHandle::curve(0, c2.natural_interval())),
        ]
    }

    /// The u = 0 side of `query.brep` gen0128's patch: a quadratic B-spline whose control
    /// points all lie on the z axis, so it runs up the axis, stops and runs back down.
    const TURNING_Z: [f64; 5] = [
        0.336_409_316_230_782_1,
        0.448_428_932_357_200_6,
        0.412_240_069_159_368_5,
        -0.128_554_999_916_893,
        -0.388_250_346_477_554_63,
    ];
    /// Its knots.
    const TURNING_KNOTS: [f64; 8] = [
        0.0,
        0.0,
        0.0,
        0.324_471_410_413_183_8,
        0.897_412_383_425_158_5,
        1.0,
        1.0,
        1.0,
    ];
    /// Its peak, from exact rational arithmetic on these control points and knots (Bezier
    /// subdivision and convex hulls in `Fraction`s, to a width of 6e-22), rounded outward.
    const TURNING_PEAK: (f64, f64) = (0.436_712_872_774_132_9, 0.436_712_872_774_132_95);

    /// (#17685) A coordinate's extreme where the curve stops is in its tight box. The
    /// curve's tangent is +z or -z wherever it moves, never perpendicular to z, and the
    /// perpendicular analyses refuse the parameters where it has stopped: the box ended
    /// at 0.43534, 1.4e-3 below the peak. With the turning points (the roots of `C' . z`,
    /// isolated by subdivision) it reaches the peak to within 4 ulp and stays on the curve
    /// (no higher than the peak but for the evaluation's rounding).
    #[test]
    fn tight_box_reaches_the_peak_where_a_curve_turns_back() {
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::{CPoint, NOW};
        let pw = TURNING_Z
            .iter()
            .map(|&z| CPoint::new(0.0, 0.0, z, NOW))
            .collect();
        let nl = NlCurve::new(pw, 2, TURNING_KNOTS.to_vec()).unwrap();
        let curve = Curve::from(BSplineCurve::from_nurb(nl, 3, false));
        let k = Kernel::default();
        let bx = curve
            .calculate_tight_bounding_box(&k, &curve.natural_interval())
            .unwrap();
        let (lo, hi) = (bx.min(), bx.max());
        let (peak_lo, peak_hi) = TURNING_PEAK;
        // The side is the curve at a parameter where z changes by at most its rounding
        // from the peak: within 4 ulp of the exact interval, on both sides.
        assert!(
            hi.z >= peak_lo - 4.0 * f64::EPSILON * peak_lo,
            "box top {} below the peak {peak_lo}",
            hi.z
        );
        assert!(
            hi.z <= peak_hi + 4.0 * f64::EPSILON,
            "box top {} above the peak",
            hi.z
        );
        assert_eq!(lo.z, TURNING_Z[4], "the least is the end");
        assert_eq!((lo.x, lo.y, hi.x, hi.y), (0.0, 0.0, 0.0, 0.0));
    }

    #[test]
    fn perspective_culling_keeps_a_projected_curve_intersection() {
        use crate::curve::line::{BoundedLineOptions, Line};
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::math::{CPoint, NOW};
        // Existing native gen0415: the reference culls this entire sub-domain.
        let k = Kernel::default();
        let end = 3.066334533625111;
        let a = Curve::from(
            BSplineCurve::from_data(
                2,
                2,
                5,
                2,
                &[
                    CPoint::new(
                        -75.26250629633024,
                        97.47471433423402,
                        -96.4853230967887,
                        NOW,
                    ),
                    CPoint::new(
                        106.83943715202776,
                        -85.98632559252543,
                        -92.48715344473686,
                        NOW,
                    ),
                    CPoint::new(
                        79.32494730910105,
                        81.21198890959349,
                        -27.56301636148916,
                        NOW,
                    ),
                ],
                &[0.0, 0.0, 0.0, end, end, end],
            )
            .unwrap(),
        );
        let b_interval = Extent1d::from_min_max(-1.2053506543218062, 1.496161033133057);
        let b = Curve::from(Line::bounded(
            Vec3::new(46.02891374423513, 2.8018565682500896, -79.79499635658999),
            Vec3::new(-2.4780729014824168, 1.814640352630617, -1.7427761407404312),
            &b_interval,
            &BoundedLineOptions {
                scale: 2.0,
                ..BoundedLineOptions::default()
            },
        ));
        let view = [
            Vec3::new(45.60954593743767, 4.1857714751382185, -86.49128048389895),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(45.60954593743767, 4.1857714751382185, -61.09184272346882),
        ];
        let interval = Extent1d::from_min_max(1.3133174130867764, 1.3925062245994866);
        let opts = CurveSolveOptions {
            opt_vectors: Some(&view),
            handles: handles(&a, &b),
            ..CurveSolveOptions::default()
        };
        let sols = a
            .global_curve_solve(
                &k,
                &interval,
                &b,
                &b_interval,
                SolverOperation::PerspectiveIntersect,
                0.01,
                &opts,
                SolutionRequested::All,
            )
            .unwrap();
        assert!(!sols.is_empty());
        for s in sols.as_slice() {
            let ta = s.start.parameters[0];
            let tb = s.start.parameters[1];
            assert!(ta >= interval.min() && ta <= interval.max());
            assert!(tb >= b_interval.min() && tb <= b_interval.max());
            let pa = a
                .evaluate_point(&k, ta)
                .unwrap()
                .perspective_project_point_to_plane(view[0], view[1], view[2]);
            let pb = b
                .evaluate_point(&k, tb)
                .unwrap()
                .perspective_project_point_to_plane(view[0], view[1], view[2]);
            assert!(
                pa.distance(pb) <= 0.01,
                "projected residual {}",
                pa.distance(pb)
            );
        }
    }

    #[test]
    fn projected_pair_maximum_respects_projection_scale_and_trimmed_domains() {
        let k = Kernel::default();
        let a = segment([-1.0, 0.0, -8.0], [1.0, 0.0, 12.0]);
        let b = segment([-0.5, 0.5, 20.0], [0.5, 0.5, -40.0]);
        let ia = Extent1d::from_min_max(0.25, 0.75);
        let ib = Extent1d::from_min_max(0.1, 0.9);
        for scale in [0.001, 1.0, 1000.0, 0.0] {
            let normal = [Vec3::new(0.0, 0.0, scale)];
            let tolerance = 1e-8 * (scale * scale).max(1.0);
            let opts = CurveSolveOptions {
                handles: handles(&a, &b),
                opt_vectors: Some(&normal),
                ..CurveSolveOptions::default()
            };
            let sols = a
                .global_curve_solve(
                    &k,
                    &ia,
                    &b,
                    &ib,
                    SolverOperation::ProjectedMaximize,
                    tolerance,
                    &opts,
                    SolutionRequested::Single,
                )
                .unwrap();
            let found = &sols.as_slice()[0];
            let [ta, tb] = [found.start.parameters[0], found.start.parameters[1]];
            assert!(ia.contains_value(ta, 0.0) && ib.contains_value(tb, 0.0));
            let delta = a.evaluate_point(&k, ta).unwrap() - b.evaluate_point(&k, tb).unwrap();
            let measured = normal[0].cross(delta).cross(normal[0]).length();
            assert!((found.start.solution_value - measured).abs() <= tolerance);
            let expected = 1.06_f64.sqrt() * scale * scale;
            assert!(
                (measured - expected).abs() <= tolerance,
                "scale={scale}, got={measured}"
            );
        }
    }

    #[test]
    fn projected_pair_maximum_same_curve_distinct_intervals_and_target() {
        let k = Kernel::default();
        let a = segment([-1.0, 0.0, 8.0], [1.0, 0.0, -12.0]);
        let ia = Extent1d::from_min_max(0.1, 0.2);
        let ib = Extent1d::from_min_max(0.7, 0.9);
        let normal = [Vec3::new(0.0, 0.0, 1.0)];
        for (target, count) in [(None, 1), (Some(1.5), 1), (Some(2.0), 0)] {
            let opts = CurveSolveOptions {
                handles: handles(&a, &a),
                opt_vectors: Some(&normal),
                target_distance: target,
            };
            let sols = a
                .global_curve_solve(
                    &k,
                    &ia,
                    &a,
                    &ib,
                    SolverOperation::ProjectedMaximize,
                    1e-8,
                    &opts,
                    SolutionRequested::Single,
                )
                .unwrap();
            assert_eq!(sols.len(), count);
            for found in sols.as_slice() {
                assert!((found.start.solution_value - 1.6).abs() <= 1e-8);
                assert!(ia.contains_value(found.start.parameters[0], 0.0));
                assert!(ib.contains_value(found.start.parameters[1], 0.0));
            }
        }
    }

    #[test]
    fn projected_pair_maximum_zero_retention_and_cancellation_propagate() {
        let a = segment([-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let normal = [Vec3::new(0.0, 0.0, 1.0)];
        let mut k = Kernel::default();
        let opts = CurveSolveOptions {
            handles: handles(&a, &a),
            opt_vectors: Some(&normal),
            ..CurveSolveOptions::default()
        };
        let solve = |k: &Kernel, tol| {
            a.global_curve_solve(
                k,
                &a.natural_interval(),
                &a,
                &a.natural_interval(),
                SolverOperation::ProjectedMaximize,
                tol,
                &opts,
                SolutionRequested::Single,
            )
        };
        let zero = solve(&k, 0.0).unwrap();
        assert_eq!(zero.len(), 1);
        assert!((zero.as_slice()[0].start.solution_value - 2.0).abs() <= f64::EPSILON);
        let token = crate::kernel::CancelToken::new();
        token.cancel();
        k.set_cancel_token(token);
        assert!(matches!(solve(&k, 1e-8), Err(SolidError::Cancelled { .. })));
    }

    #[test]
    fn projected_pair_maximum_rational_quadratic_single_variant_1839() {
        use crate::nurbs::math::CPoint;
        // Single variant: the original generated record requests All and stays open.
        let k = Kernel::default();
        let a = Curve::from(
            BSplineCurve::from_data(
                3,
                2,
                5,
                2,
                &[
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
                ],
                &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .unwrap(),
        );
        let ia = Extent1d::from_min_max(0.11409671825899509, 0.43561427937496744);
        let ib = Extent1d::from_min_max(0.03474215986040488, 0.4670833692125368);
        let normal = [Vec3::new(0.0, 0.0, 1.0)];
        let opts = CurveSolveOptions {
            handles: handles(&a, &a),
            opt_vectors: Some(&normal),
            ..CurveSolveOptions::default()
        };
        let sols = a
            .global_curve_solve(
                &k,
                &ia,
                &a,
                &ib,
                SolverOperation::ProjectedMaximize,
                1e-4,
                &opts,
                SolutionRequested::Single,
            )
            .unwrap();
        let found = &sols.as_slice()[0];
        assert!((found.start.solution_value - 4.40801559960347).abs() <= 1e-4);
        assert!(ia.contains_value(found.start.parameters[0], 0.0));
        assert!(ib.contains_value(found.start.parameters[1], 0.0));
    }

    #[test]
    fn projected_pair_maximum_ellipse_definition_and_stale_form() {
        use crate::curve::ellipse::{Ellipse, EllipseOptions};
        let k = Kernel::default();
        let mut ellipse = Ellipse::new(
            &k,
            Vec3::new(0.0, 0.0, 5.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Extent1d::from_min_max(0.0, 180.0),
            2.0,
            1.0,
            &EllipseOptions {
                dim: 3,
                nurb: None,
                inside_out: false,
            },
        )
        .unwrap();
        let normal = [Vec3::new(0.0, 0.0, 1.0)];
        let a = Curve::from(ellipse.clone());
        let solve = |a: &Curve| {
            a.global_curve_solve(
                &k,
                &a.natural_interval(),
                a,
                &a.natural_interval(),
                SolverOperation::ProjectedMaximize,
                1e-6,
                &CurveSolveOptions {
                    handles: handles(a, a),
                    opt_vectors: Some(&normal),
                    ..CurveSolveOptions::default()
                },
                SolutionRequested::Single,
            )
        };
        let sols = solve(&a).unwrap();
        assert!((sols.as_slice()[0].start.solution_value - 4.0).abs() <= 1e-6);
        ellipse.set_radius(9.0); // Deliberately leaves the old net attached.
        assert!(matches!(
            solve(&Curve::from(ellipse)),
            Err(SolidError::Unsupported { .. })
        ));
    }

    #[test]
    fn projected_pair_maximum_generated_line_0844_clips_to_natural_domain() {
        use crate::curve::line::{BoundedLineOptions, Line};
        let k = Kernel::default();
        let natural = Extent1d::from_min_max(-2.44896896704292, 3.5766624083285947);
        let a = Curve::from(Line::bounded(
            Vec3::new(-4.587438706180511, -9.529818190209767, 5.027155732575041),
            Vec3::new(-2.480820988853792, -1.517644966092429, -0.08450541636227982),
            &natural,
            &BoundedLineOptions {
                scale: 2.0,
                ..BoundedLineOptions::default()
            },
        ));
        let b = a.clone();
        let ia = Extent1d::from_min_max(-2.9807734864734265, 3.2785985252214527);
        let ib = Extent1d::from_min_max(1.63857830683894, 3.043140518489156);
        let normal = [Vec3::new(0.0, 0.0, 1.0)];
        let opts = CurveSolveOptions {
            handles: handles(&a, &b),
            opt_vectors: Some(&normal),
            ..CurveSolveOptions::default()
        };
        let sols = a
            .global_curve_solve(
                &k,
                &ia,
                &b,
                &ib,
                SolverOperation::ProjectedMaximize,
                0.5,
                &opts,
                SolutionRequested::Single,
            )
            .unwrap();
        let found = &sols.as_slice()[0];
        assert_eq!(found.start.parameters[0], natural.min());
        assert_eq!(found.start.parameters[1], ib.max());
        let delta =
            a.evaluate_point(&k, natural.min()).unwrap() - b.evaluate_point(&k, ib.max()).unwrap();
        let expected = normal[0].cross(delta).cross(normal[0]).length();
        assert!((found.start.solution_value - expected).abs() <= 1e-10);
    }

    #[test]
    fn projected_pair_maximum_repeated_knot_keeps_isolated_upper_value() {
        use crate::nurbs::math::{CPoint, NOW};
        let k = Kernel::default();
        let a = Curve::from(
            BSplineCurve::from_data(
                3,
                3,
                5,
                1,
                &[
                    CPoint::new(0.0, 0.0, 0.0, NOW),
                    CPoint::new(1.0, 0.0, 0.0, NOW),
                    CPoint::new(5.0, 0.0, 0.0, NOW),
                    CPoint::new(6.0, 0.0, 0.0, NOW),
                ],
                &[0.0, 0.0, 0.5, 0.5, 1.0, 1.0],
            )
            .unwrap(),
        );
        let b = segment([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let normal = [Vec3::new(0.0, 0.0, 1.0)];
        let opts = CurveSolveOptions {
            handles: handles(&a, &b),
            opt_vectors: Some(&normal),
            ..CurveSolveOptions::default()
        };
        let sols = a
            .global_curve_solve(
                &k,
                &Extent1d::from_min_max(0.0, 0.5),
                &b,
                &b.natural_interval(),
                SolverOperation::ProjectedMaximize,
                1e-8,
                &opts,
                SolutionRequested::Single,
            )
            .unwrap();
        let found = &sols.as_slice()[0];
        assert_eq!(found.start.parameters[0], 0.5);
        assert!((found.start.solution_value - 5.0).abs() <= 1e-8);
    }

    #[test]
    fn projected_pair_maximum_refuses_rounded_incumbent_boundary() {
        let k = Kernel::default();
        let a = segment([-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let normal = [Vec3::new(0.0, 0.0, 1.0)];
        // f64 subtraction rounds 2.1 - 0.1 to 2.0, though the exact
        // difference of those represented inputs is strictly greater than 2.
        let opts = CurveSolveOptions {
            handles: handles(&a, &a),
            opt_vectors: Some(&normal),
            target_distance: Some(2.1),
        };
        let result = a.global_curve_solve(
            &k,
            &a.natural_interval(),
            &a,
            &a.natural_interval(),
            SolverOperation::ProjectedMaximize,
            0.1,
            &opts,
            SolutionRequested::Single,
        );
        assert!(matches!(
            result,
            Err(SolidError::Unsupported {
                reason: "maximum enclosure straddles the incumbent cutoff",
                ..
            })
        ));
    }

    #[test]
    fn projected_pair_maximum_preserves_coordinate_guard() {
        let k = Kernel::default();
        let a = segment([0.0, 0.0, 0.0], [1e151, 0.0, 0.0]);
        let normal = [Vec3::new(0.0, 0.0, 1.0)];
        let result = a.global_curve_solve(
            &k,
            &a.natural_interval(),
            &a,
            &a.natural_interval(),
            SolverOperation::ProjectedMaximize,
            1e-6,
            &CurveSolveOptions {
                handles: handles(&a, &a),
                opt_vectors: Some(&normal),
                ..CurveSolveOptions::default()
            },
            SolutionRequested::Single,
        );
        assert!(matches!(
            result,
            Err(SolidError::InvalidInput {
                operation: OP_GCS,
                reason: "curve solve of a curve with a coordinate beyond 1e150",
                ..
            })
        ));
    }

    #[test]
    fn projected_pair_maximum_keeps_stored_z_despite_dimension_metadata() {
        use crate::nurbs::math::{CPoint, NOW};
        let k = Kernel::default();
        // The native evaluator reads the homogeneous controls' NOZ markers,
        // rather than discarding stored Z merely because dim is two.
        let a = Curve::from(
            BSplineCurve::from_data(
                2,
                1,
                3,
                1,
                &[
                    CPoint::new(0.0, 0.0, -2.0, NOW),
                    CPoint::new(0.0, 0.0, 3.0, NOW),
                ],
                &[0.0, 0.0, 1.0, 1.0],
            )
            .unwrap(),
        );
        let normal = [Vec3::new(0.0, 1.0, 0.0)];
        let sols = a
            .global_curve_solve(
                &k,
                &a.natural_interval(),
                &a,
                &a.natural_interval(),
                SolverOperation::ProjectedMaximize,
                1e-8,
                &CurveSolveOptions {
                    handles: handles(&a, &a),
                    opt_vectors: Some(&normal),
                    ..CurveSolveOptions::default()
                },
                SolutionRequested::Single,
            )
            .unwrap();
        assert!((sols.as_slice()[0].start.solution_value - 5.0).abs() <= 1e-8);
    }

    #[test]
    fn projected_pair_maximum_refuses_nonclamped_definition_domain() {
        use crate::nurbs::math::{CPoint, NOW};
        let k = Kernel::default();
        let a = Curve::from(
            BSplineCurve::from_data(
                3,
                2,
                5,
                2,
                &[
                    CPoint::new(10.0, 0.0, 0.0, NOW),
                    CPoint::new(0.0, 0.0, 0.0, NOW),
                    CPoint::new(0.0, 0.0, 0.0, NOW),
                ],
                &[-2.0, -1.0, 0.0, 1.0, 2.0, 3.0],
            )
            .unwrap(),
        );
        let b = segment([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let normal = [Vec3::new(0.0, 0.0, 1.0)];
        let result = a.global_curve_solve(
            &k,
            &a.natural_interval(),
            &b,
            &b.natural_interval(),
            SolverOperation::ProjectedMaximize,
            1e-8,
            &CurveSolveOptions {
                handles: handles(&a, &b),
                opt_vectors: Some(&normal),
                ..CurveSolveOptions::default()
            },
            SolutionRequested::Single,
        );
        assert!(matches!(
            result,
            Err(SolidError::Unsupported {
                reason: "projected pair enclosure requires clamped knot ends",
                ..
            })
        ));
    }

    #[test]
    fn projected_pair_maximum_empty_natural_domain_is_empty_success() {
        let k = Kernel::default();
        let a = segment([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let normal = [Vec3::new(0.0, 0.0, 1.0)];
        let sols = a
            .global_curve_solve(
                &k,
                &Extent1d::from_min_max(2.0, 3.0),
                &a,
                &a.natural_interval(),
                SolverOperation::ProjectedMaximize,
                0.0,
                &CurveSolveOptions {
                    handles: handles(&a, &a),
                    opt_vectors: Some(&normal),
                    ..CurveSolveOptions::default()
                },
                SolutionRequested::Single,
            )
            .unwrap();
        assert!(sols.is_empty());
    }

    #[test]
    fn projected_pair_all_public_dispatch_preserves_ties_and_refusals() {
        let a = segment([-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let b = segment([-0.5, 0.5, 0.0], [0.5, 0.5, 0.0]);
        let vertical = segment([0.0, 0.0, -1.0], [0.0, 0.0, 1.0]);
        let normal = [Vec3::new(0.0, 0.0, 1.0)];
        let k = Kernel::default();
        let solve = |other: &Curve| {
            a.global_curve_solve(
                &k,
                &a.natural_interval(),
                other,
                &other.natural_interval(),
                SolverOperation::ProjectedMaximize,
                0.0,
                &CurveSolveOptions {
                    handles: handles(&a, other),
                    opt_vectors: Some(&normal),
                    ..CurveSolveOptions::default()
                },
                SolutionRequested::All,
            )
        };
        let sols = solve(&b).unwrap();
        assert_eq!(sols.len(), 2);
        for solution in sols.as_slice() {
            assert_eq!(solution.start.solution_value, 2.5_f64.sqrt());
        }
        assert!(matches!(
            solve(&vertical),
            Err(SolidError::Unsupported {
                operation: "curve::curve::projected_pair_all",
                ..
            })
        ));
    }

    #[test]
    fn projected_pair_maximum_retention_does_not_relax_interior_peak() {
        use crate::curve::hermite_curve::HermiteCurve;
        let k = Kernel::default();
        let a = segment([-1.0, 0.0, 7.0], [1.0, 0.0, -9.0]);
        // y(t) = 1 - (t - 0.3)^2 has its strict maximum between the
        // initial endpoint/midpoint samples. Projection discards varying z.
        let b = Curve::from(HermiteCurve::new(
            Vec3::new(0.0, 0.91, 2.0),
            Vec3::new(0.0, 0.6, 3.0),
            Vec3::new(0.0, 0.51, 5.0),
            Vec3::new(0.0, -1.4, 3.0),
            3,
        ));
        let normal = [Vec3::new(0.0, 0.0, 1.0)];
        let opts = CurveSolveOptions {
            handles: handles(&a, &b),
            opt_vectors: Some(&normal),
            ..CurveSolveOptions::default()
        };
        let solve = |tolerance| {
            a.global_curve_solve(
                &k,
                &a.natural_interval(),
                &b,
                &b.natural_interval(),
                SolverOperation::ProjectedMaximize,
                tolerance,
                &opts,
                SolutionRequested::Single,
            )
        };
        let zero = solve(0.0).unwrap();
        let slack = solve(0.5).unwrap();
        let exact = 2.0_f64.sqrt();
        let point = &zero.as_slice()[0].start;
        assert!((point.solution_value - exact).abs() < 2e-14);
        assert_eq!(point.parameters, slack.as_slice()[0].start.parameters);
        assert_eq!(
            point.solution_value,
            slack.as_slice()[0].start.solution_value
        );
    }

    #[test]
    fn projected_pair_maximum_includes_constrained_corners() {
        let k = Kernel::default();
        let a = segment([-1.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let b = segment([-0.5, 0.5, 0.0], [0.5, 0.5, 0.0]);
        let normal = [Vec3::new(0.0, 0.0, 1.0)];
        let opts = CurveSolveOptions {
            handles: handles(&a, &b),
            opt_vectors: Some(&normal),
            ..CurveSolveOptions::default()
        };
        let sols = a
            .global_curve_solve(
                &k,
                &a.natural_interval(),
                &b,
                &b.natural_interval(),
                SolverOperation::ProjectedMaximize,
                1e-8,
                &opts,
                SolutionRequested::Single,
            )
            .unwrap();
        assert_eq!(sols.len(), 1);
        let solution = &sols.as_slice()[0];
        let expected = 2.5_f64.sqrt();
        assert!(
            (solution.start.solution_value - expected).abs() <= 1e-8,
            "reported={}, expected={expected}",
            solution.start.solution_value
        );
        let ta = solution.start.parameters[0];
        let tb = solution.start.parameters[1];
        assert!(a.natural_interval().contains_value(ta, 0.0));
        assert!(b.natural_interval().contains_value(tb, 0.0));
        let measured = a
            .evaluate_point(&k, ta)
            .unwrap()
            .distance(b.evaluate_point(&k, tb).unwrap());
        assert!((solution.start.solution_value - measured).abs() <= 1e-8);
    }

    #[test]
    fn minimum_between_parallel_segments() {
        let k = Kernel::default();
        let a = segment([0.0, 0.0, 0.0], [4.0, 0.0, 0.0]);
        let b = segment([0.0, 3.0, 0.0], [4.0, 3.0, 0.0]);
        let opts = CurveSolveOptions {
            handles: handles(&a, &b),
            ..CurveSolveOptions::default()
        };
        let sols = a
            .global_curve_solve(
                &k,
                &a.natural_interval(),
                &b,
                &b.natural_interval(),
                SolverOperation::Minimize,
                1e-5,
                &opts,
                SolutionRequested::All,
            )
            .unwrap();
        assert!(!sols.is_empty());
        for s in sols.as_slice() {
            assert!((s.start.solution_value - 3.0).abs() < 1e-9);
        }
    }

    #[test]
    fn at_distance_needs_a_target() {
        let k = Kernel::default();
        let a = segment([0.0, 0.0, 0.0], [4.0, 0.0, 0.0]);
        let b = segment([0.0, 3.0, 0.0], [4.0, 3.0, 0.0]);
        let opts = CurveSolveOptions {
            handles: handles(&a, &b),
            ..CurveSolveOptions::default()
        };
        let ivl = a.natural_interval();
        let r = a.global_curve_solve(
            &k,
            &ivl,
            &b,
            &ivl,
            SolverOperation::AtDistance,
            1e-5,
            &opts,
            SolutionRequested::All,
        );
        assert!(r.is_err());
    }

    #[test]
    fn tight_box_of_a_segment() {
        let k = Kernel::default();
        let a = segment([1.0, -2.0, 0.5], [4.0, 3.0, 0.5]);
        let bx = a
            .calculate_tight_bounding_box(&k, &a.natural_interval())
            .unwrap();
        assert_eq!(
            [
                bx.u_min(),
                bx.v_min(),
                bx.w_min(),
                bx.u_max(),
                bx.v_max(),
                bx.w_max()
            ],
            [1.0, -2.0, 0.5, 4.0, 3.0, 0.5]
        );
    }

    #[test]
    fn tight_box_over_a_sub_interval_holds_the_knots_inside() {
        // Regression for #1054: `CalculateTightBoundingBox` used to add a B-spline's last
        // (and any tangent-discontinuous) knot whatever the queried interval was, so an
        // edge on part of a NURBS arc pulled its box out to the arc's far end. Only the
        // knots strictly inside the interval may be added; the interval's ends are already
        // in the box. The correction is opt-in; default behavior matches pinned C++.
        use crate::geom::axis2_placement::Axis2Placement;
        use crate::nurbs::b_spline_curve::NurbCircleParam;

        let k = Kernel::default();
        let frame = Axis2Placement::new(
            Vec3::from_array([0.0, 0.0, 0.0]),
            Vec3::from_array([1.0, 0.0, 0.0]),
            Vec3::from_array([0.0, 1.0, 0.0]),
        );
        let arc = Curve::from(
            BSplineCurve::create_circle_segment(
                3,
                &frame,
                50.0,
                0.0,
                90.0,
                NurbCircleParam::Quadratic,
            )
            .unwrap(),
        );
        let ivl = arc.natural_interval();
        // Half the arc: from its start to the midpoint of its interval (0 deg to 45 deg).
        let half = Extent1d::from_min_max(ivl.min(), 0.5 * (ivl.max() - ivl.min()) + ivl.min());
        let bx = arc
            .calculate_tight_bounding_box(&k, &half)
            .expect("tight box over a sub-interval");
        // The arc's own point at 45 deg is (50 cos45, 50 sin45) = (35.355, 35.355); the
        // buggy box reached the 90 deg endpoint (0, 50), so its u_min was 0 and v_max 50.
        let r = 50.0 / sqrt(2.0);
        assert!(
            (bx.u_min() - r).abs() < 1e-6,
            "u_min {} should be {}",
            bx.u_min(),
            r
        );
        assert!(
            (bx.v_max() - r).abs() < 1e-6,
            "v_max {} should be {}",
            bx.v_max(),
            r
        );
    }

    #[test]
    fn planar_segment_is_on_its_plane() {
        let k = Kernel::default();
        let a = segment([1.0, -2.0, 0.5], [4.0, 3.0, 0.5]);
        let z = Vec3::new(0.0, 0.0, 1.0);
        let on = a
            .is_on_plane(&k, Vec3::new(0.0, 0.0, 0.5), z, 1e-6, None)
            .unwrap();
        assert!(on.on_plane);
        let off = a
            .is_on_plane(&k, Vec3::new(0.0, 0.0, 2.0), z, 1e-6, None)
            .unwrap();
        assert!(!off.on_plane);
    }

    #[test]
    fn segment_on_positive_side() {
        let k = Kernel::default();
        let a = segment([1.0, -2.0, 0.5], [4.0, 3.0, 0.5]);
        let below = [Vec3::new(0.0, 0.0, -1.0)];
        let up = [Vec3::new(0.0, 0.0, 1.0)];
        assert!(a.is_on_positive_side_of_planes(&k, &below, &up).unwrap());
        let down = [Vec3::new(0.0, 0.0, -1.0)];
        assert!(!a.is_on_positive_side_of_planes(&k, &below, &down).unwrap());
    }

    /// WR-647 (review r3, M2): a parallel projected solve of two curves that are not a
    /// line pair, given no projection vector, fails in the solver's own box test
    /// (`GlobalSolver::opt_vector`, reached by the root branch's box test before any leaf
    /// solve) and returns no solutions, as upstream's port did before WR-647. So the
    /// projected crossings step, which runs only on the solutions of a solve that
    /// returned, always has its projection vector, and its own refusal of a missing one
    /// cannot be reached. With the vector, the same solve returns the overlap of the
    /// curves seen along z.
    #[test]
    fn a_parallel_projected_solve_without_its_vector_fails_in_the_solver() {
        use crate::nurbs::crv_basic::Curve as NlCurve;
        use crate::nurbs::math::{CPoint, NOW};
        let arch = |z: f64| {
            let pw = [(0.0, 0.0), (1.0, 1.0), (2.0, 0.0)]
                .iter()
                .map(|&(x, y)| CPoint::new(x, y, z, NOW))
                .collect();
            let nl = NlCurve::new(pw, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]).unwrap();
            Curve::from(BSplineCurve::from_nurb(nl, 3, false))
        };
        let (a, b) = (arch(0.0), arch(5.0));
        let k = Kernel::default();
        let (ia, ib) = (a.natural_interval(), b.natural_interval());
        let solve = |vectors: Option<&[Vec3]>| {
            let opts = CurveSolveOptions {
                handles: handles(&a, &b),
                opt_vectors: vectors,
                ..CurveSolveOptions::default()
            };
            a.global_curve_solve(
                &k,
                &ia,
                &b,
                &ib,
                SolverOperation::ProjectedIntersect,
                1e-6,
                &opts,
                SolutionRequested::All,
            )
        };
        for vectors in [None, Some(&[][..])] {
            match solve(vectors) {
                Err(SolidError::InvalidInput { operation, .. }) => {
                    assert_eq!(operation, "geom::global_solver::GlobalSolver::opt_vector");
                }
                other => panic!("{vectors:?}: {other:?}"),
            }
        }
        let along = [Vec3::new(0.0, 0.0, 1.0)];
        let sols = solve(Some(&along)).unwrap();
        assert!(
            sols.as_slice()
                .iter()
                .any(|s| s.solution_type == SolutionType::RangeOfValues),
            "{sols:?}"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
