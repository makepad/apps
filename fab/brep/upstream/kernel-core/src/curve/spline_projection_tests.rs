
    use super::*;
    use crate::eval::{CurveEval, EvalCurve};
    use crate::math::det;
    use crate::math::Vec2;
    use crate::prism::profile::to_local;

    fn at(c: &Curve, t: f64) -> Vec3 {
        CurveEval::new(c).unwrap().point(t).unwrap()
    }
    fn frame() -> Frame {
        Frame {
            origin: [0.0; 3],
            x_axis: [1.0, 0.0, 0.0],
            y_axis: [0.0, 1.0, 0.0],
        }
    }
    fn project(
        c: &Curve,
        interval: [f64; 2],
        forward: bool,
        frame: &Frame,
    ) -> Option<Vec<PlanarPiece>> {
        let ends = [at(c, interval[0]), at(c, interval[1])];
        let ends = if forward { ends } else { [ends[1], ends[0]] };
        project_curve(c, interval, forward, ends, frame, 1e-6, &mut 262_144)
    }

    #[test]
    fn an_edge_curve_off_its_vertex_within_the_edge_tolerance_is_read_between_its_own_ends() {
        // A short cubic edge, as a STEP part had one: its curve starts 4e-3 mm from its start
        // vertex, inside the record's 1e-2 mm edge tolerance, far outside the reading's 1e-6.
        let curve = Curve::Spline {
            knots: vec![0., 0., 0., 0., 1e-3, 1e-3, 1e-3, 1e-3],
            points: vec![
                [0., 0., 0.],
                [3e-4, 2e-4, 0.],
                [6e-4, 2e-4, 0.],
                [1e-3, 0., 0.],
            ],
        };
        let interval = [0., 1e-3];
        let (start, end) = (at(&curve, 0.), at(&curve, 1e-3));
        let off = start + Vec3::new(0., 4e-3, 0.);
        let read = |ends| project_curve(&curve, interval, true, ends, &frame(), 1e-6, &mut 262_144);
        assert!(
            read([off, end]).is_none(),
            "the vertex itself is beyond the reading's tolerance"
        );

        let ends = edge_ends(&curve, interval, [off, end], 1e-6, 1e-2).unwrap();
        assert_eq!(
            ends,
            [start, end],
            "the curve's own start replaces the vertex off it"
        );
        let pieces = read(ends).expect("the curve is read between its own ends");
        let [PlanarPiece::Spline(s)] = pieces.as_slice() else {
            panic!("{pieces:?}")
        };
        assert!(
            s.points
                .first()
                .unwrap()
                .distance(to_local(&frame(), start))
                < 1e-15
        );
        assert!(s.points.last().unwrap().distance(to_local(&frame(), end)) < 1e-15);

        // A vertex the curve reaches within the reading's tolerance is kept as it is.
        let near = start + Vec3::new(0., 5e-7, 0.);
        assert_eq!(
            edge_ends(&curve, interval, [near, end], 1e-6, 1e-2),
            Some([near, end])
        );
        // Beyond the record's tolerance the curve is not this edge's: nothing is read.
        assert_eq!(edge_ends(&curve, interval, [off, end], 1e-6, 1e-3), None);
        assert_eq!(
            edge_ends(&curve, interval, [off, end], 1e-6, f64::INFINITY),
            None
        );
    }

    fn projected_curve(s: &PlanarSpline) -> Curve {
        Curve::RationalSpline {
            knots: s.knots.clone(),
            homogeneous: s
                .points
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let w = s.weights.get(i).copied().unwrap_or(1.0);
                    [p.x * w, p.y * w, 0.0, w]
                })
                .collect(),
        }
    }

    #[test]
    fn cylinder_support_recovers_marched_minor_and_major_arcs_without_extra_turns() {
        use crate::prism::profile::Seg2;
        use std::f64::consts::FRAC_PI_2;

        // The unit quarter-circle cubic has squared radial error
        // (9k² + 6k - 6)t²(1-t)²(2t-1)², at most (9k² + 6k - 6)/108.
        // Thus its radial error is below 0.000273, but it is not an exact
        // rational circle. Only its analytic cylinder supplies that circle.
        let k = 4.0 / 3.0 * (2.0_f64.sqrt() - 1.0);
        assert!((9.0 * k * k + 6.0 * k - 6.0) / 216.0 < 0.000273);
        for quarters in [1u32, 3, 5] {
            let mut points = Vec::new();
            let mut knots = vec![0.0; 4];
            for quarter in 0..quarters {
                if quarter > 0 {
                    knots.extend([f64::from(quarter); 3]);
                }
                for (i, [x, y]) in [[1.0, 0.0], [1.0, k], [k, 1.0], [0.0, 1.0]]
                    .into_iter()
                    .enumerate()
                {
                    if quarter > 0 && i == 0 {
                        continue;
                    }
                    let [x, y] = match quarter % 4 {
                        0 => [x, y],
                        1 => [-y, x],
                        2 => [-x, -y],
                        _ => [y, -x],
                    };
                    points.push([x, y, 0.0]);
                }
            }
            knots.extend([f64::from(quarters); 4]);
            let curve = Curve::Spline { knots, points };
            let interval = [0.0, f64::from(quarters)];
            let ends = interval.map(|t| at(&curve, t));
            let image = |radius| {
                cylinder_projection(&curve, interval, ends, (&frame(), radius), &frame(), 0.001)
            };
            assert!(image(1.1).is_none(), "a different support is not this rim");
            if quarters == 5 {
                assert!(
                    image(1.0).is_none(),
                    "a turn and a quarter is not a quarter arc"
                );
                continue;
            }
            let pieces = image(1.0).unwrap();
            let [PlanarPiece::Seg(Seg2::Arc {
                center,
                radius,
                sweep,
                ..
            })] = pieces.as_slice()
            else {
                panic!("{pieces:?}")
            };
            assert!(center.length() < 1e-12);
            assert_eq!(*radius, 1.0);
            assert!((*sweep - f64::from(quarters) * FRAC_PI_2).abs() < 1e-12);
        }
    }

    #[test]
    fn a_curve_square_to_one_circle_at_both_ends_reads_as_it_where_it_keeps_to_it() {
        use crate::prism::profile::Seg2;
        use std::f64::consts::FRAC_PI_2;

        // The unit quarter-circle cubic of the test above: its ends and its directions there are
        // the circle's exactly, and between them it stands up to (9k^2 + 6k - 6)/216, 0.000273,
        // off it. So it reads as that circle within 0.001, from no cylinder, and not within
        // 0.00025. Three of them end to end read as three quarters of it.
        let k = 4.0 / 3.0 * (2.0_f64.sqrt() - 1.0);
        let error = (9.0 * k * k + 6.0 * k - 6.0) / 216.0;
        assert!(error > 0.00025 && error < 0.000273);
        let quarter = [[1.0, 0.0], [1.0, k], [k, 1.0], [0.0, 1.0]];
        let turned = |quarters: u32| {
            let mut points = Vec::new();
            let mut knots = vec![0.0; 4];
            for q in 0..quarters {
                if q > 0 {
                    knots.extend([f64::from(q); 3]);
                }
                for (i, [x, y]) in quarter.into_iter().enumerate() {
                    if q > 0 && i == 0 {
                        continue;
                    }
                    let [x, y] = match q % 4 {
                        0 => [x, y],
                        1 => [-y, x],
                        2 => [-x, -y],
                        _ => [y, -x],
                    };
                    points.push([x, y, 0.0]);
                }
            }
            knots.extend([f64::from(quarters); 4]);
            Curve::Spline { knots, points }
        };
        let read = |c: &Curve, interval: [f64; 2], tol: f64| {
            let ends = interval.map(|t| at(c, t));
            end_tangent_circle_projection(c, interval, ends, &frame(), tol)
        };
        for quarters in [1u32, 3] {
            let curve = turned(quarters);
            let interval = [0.0, f64::from(quarters)];
            let pieces = read(&curve, interval, 0.001).unwrap();
            let [PlanarPiece::Seg(Seg2::Arc {
                center,
                radius,
                sweep,
                ..
            })] = pieces.as_slice()
            else {
                panic!("{pieces:?}")
            };
            assert!(center.length() < 1e-12, "{pieces:?}");
            assert!((*radius - 1.0).abs() < 1e-12, "{pieces:?}");
            assert!(
                (*sweep - f64::from(quarters) * FRAC_PI_2).abs() < 1e-12,
                "{pieces:?}"
            );
            assert!(read(&curve, interval, 0.00025).is_none(), "{quarters}");
        }
        // A whole turn ends where it starts: one point gives no one circle. So does an exact
        // circle stopped 0.0001 of a quarter short of a whole turn, its ends 0.00014 apart; three
        // quarters of it read.
        assert!(read(&turned(4), [0.0, 4.0], 0.001).is_none());
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let circle = Curve::RationalSpline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 3.0, 3.0, 4.0, 4.0, 4.0],
            homogeneous: vec![
                [1.0, 0.0, 0.0, 1.0],
                [w, w, 0.0, w],
                [0.0, 1.0, 0.0, 1.0],
                [-w, w, 0.0, w],
                [-1.0, 0.0, 0.0, 1.0],
                [-w, -w, 0.0, w],
                [0.0, -1.0, 0.0, 1.0],
                [w, -w, 0.0, w],
                [1.0, 0.0, 0.0, 1.0],
            ],
        };
        assert!(read(&circle, [0.0, 3.0], 0.001).is_some());
        assert!(read(&circle, [0.0, 4.0 - 1e-4], 0.001).is_none());
        let cubic = |points: Vec<[f64; 3]>| Curve::Spline {
            knots: vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            points,
        };
        // Twice as wide: the circle its start gives is centred at (0.75, 0) with radius 1.25,
        // and its end, along -x, is 0.6 off square to that circle's radius there.
        let wide = cubic(vec![
            [2.0, 0.0, 0.0],
            [2.0, k, 0.0],
            [2.0 * k, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ]);
        assert!(read(&wide, [0.0, 1.0], 0.001).is_none());
        // The quarter with its third control 0.00055 higher keeps within 0.00048 of the unit
        // circle its start gives, but its end is 0.001 off square to that circle's radius: its
        // end data give no one circle.
        let turned_end = cubic(vec![
            [1.0, 0.0, 0.0],
            [1.0, k, 0.0],
            [k, 1.00055, 0.0],
            [0.0, 1.0, 0.0],
        ]);
        assert!(read(&turned_end, [0.0, 1.0], 0.001).is_none());
        // A straight curve leaves its start along its chord: no circle. One that leaves it and
        // meets its end 1e-6 off its chord gives a circle of radius 1.5e6 that stands only 7.5e-7
        // off the chord: the curve is as much its chord, so no radius either.
        for points in [
            [
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [2.0, 0.0, 0.0],
                [3.0, 0.0, 0.0],
            ],
            [
                [0.0, 0.0, 0.0],
                [1.0, 1e-6, 0.0],
                [2.0, 1e-6, 0.0],
                [3.0, 0.0, 0.0],
            ],
        ] {
            assert!(read(&cubic(points.to_vec()), [0.0, 1.0], 0.001).is_none());
        }
        // A quarter between two straight pieces that meet it at corners, read on the quarter's
        // span alone: each end is read on the quarter's side of its knot.
        let cornered = Curve::Spline {
            knots: vec![
                0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 3.0, 3.0, 3.0, 3.0,
            ],
            points: vec![
                [2.0, -1.0, 0.0],
                [5.0 / 3.0, -2.0 / 3.0, 0.0],
                [4.0 / 3.0, -1.0 / 3.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, k, 0.0],
                [k, 1.0, 0.0],
                [0.0, 1.0, 0.0],
                [-1.0 / 3.0, 4.0 / 3.0, 0.0],
                [-2.0 / 3.0, 5.0 / 3.0, 0.0],
                [-1.0, 2.0, 0.0],
            ],
        };
        let pieces = read(&cornered, [1.0, 2.0], 0.001).unwrap();
        let [PlanarPiece::Seg(Seg2::Arc { center, radius, .. })] = pieces.as_slice() else {
            panic!("{pieces:?}")
        };
        assert!(
            center.length() < 1e-12 && (*radius - 1.0).abs() < 1e-12,
            "{pieces:?}"
        );
    }

    #[test]
    fn parallel_projection_eligibility_follows_the_selected_spline_interval() {
        let knots = vec![0., 0., 0., 0.5, 0.5, 1., 1., 1.];
        let points = vec![
            [0., 0., 0., 1.],
            [1., 1., 0., 1.],
            [2., 0., 0., 1.],
            [3., -1., 1., 1.],
            [4., 0., 1., 1.],
        ];
        let curve = Curve::RationalSpline {
            knots: knots.clone(),
            homogeneous: points.clone(),
        };
        let parallel = |c: &Curve, interval: [f64; 2]| {
            has_parallel_projection(
                c,
                interval,
                [at(c, interval[0]), at(c, interval[1])],
                &frame(),
                1e-6,
                &mut 262_144,
            )
        };
        assert!(
            parallel(&curve, [0., 0.5]),
            "the selected first span is parallel"
        );
        assert!(
            !parallel(&curve, [0., 1.]),
            "the later span leaves the plane"
        );
        assert!(
            project(&curve, [0., 1.], true, &frame()).is_some(),
            "general projection still preserves a nonplanar curve"
        );
        let planar = Curve::RationalSpline {
            knots,
            homogeneous: points
                .into_iter()
                .map(|[x, y, _, w]| [x, y, 7. * w, w])
                .collect(),
        };
        assert!(
            parallel(&planar, [0., 1.]),
            "a shifted multi-span curve is parallel"
        );
    }

    #[test]
    fn closed_circle_projects_as_one_circle_while_outline_keeps_two_halves() {
        use std::f64::consts::{FRAC_1_SQRT_2, PI, TAU};
        let circle = Curve::Circle {
            frame: frame(),
            radius: 2.,
        };
        let assert_whole = |c: &Curve, interval: [f64; 2], forward: bool| {
            let pieces = project(c, interval, forward, &frame()).unwrap();
            let [PlanarPiece::Seg(crate::prism::profile::Seg2::Arc { sweep, radius, .. })] =
                pieces.as_slice()
            else {
                panic!("{pieces:?}")
            };
            assert!((*sweep - if forward { TAU } else { -TAU }).abs() < 1e-12);
            assert!((*radius - 2.).abs() < 1e-12);
        };
        assert_whole(&circle, [0., TAU], true);
        assert_whole(&circle, [0., TAU], false);
        let pts = [
            [2., 0.],
            [2., 2.],
            [0., 2.],
            [-2., 2.],
            [-2., 0.],
            [-2., -2.],
            [0., -2.],
            [2., -2.],
            [2., 0.],
        ];
        let rational = Curve::RationalSpline {
            knots: vec![0., 0., 0., 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1., 1., 1.],
            homogeneous: pts
                .iter()
                .enumerate()
                .map(|(i, [x, y])| {
                    let w = if i % 2 == 0 { 1. } else { FRAC_1_SQRT_2 };
                    [x * w, y * w, 0., w]
                })
                .collect(),
        };
        assert_whole(&rational, [0., 1.], true);
        assert_whole(&rational, [0., 1.], false);
        let partial = project(&circle, [0., PI], true, &frame()).unwrap();
        assert!(
            matches!(partial.as_slice(), [PlanarPiece::Seg(crate::prism::profile::Seg2::Arc { sweep, .. })] if (*sweep-PI).abs()<1e-12)
        );
        let k = crate::Kernel::default();
        let native =
            crate::curve::from_parameters::from_parameters(&k, &circle, [0., TAU]).unwrap();
        let ends = [at(&circle, 0.), at(&circle, TAU)];
        let run = Run {
            curve: &native.curve,
            interval: native.interval,
            forward: true,
            ends,
        };
        let outline =
            crate::prism::read::planar_pieces(&k, &run, &frame(), 1e-6, &mut 262_144, false)
                .unwrap();
        assert_eq!(outline.len(), 2);
        assert!(outline.iter().all(|p| matches!(p, crate::prism::profile::Seg2::Arc { sweep, .. } if (*sweep-PI).abs()<1e-12)));
    }

    fn labelled_ellipse() -> (Curve, Curve) {
        let definition = Curve::Ellipse {
            frame: frame(),
            radii: [3.0, 2.0],
        };
        let points = [
            [3., 0.],
            [3., 2.],
            [0., 2.],
            [-3., 2.],
            [-3., 0.],
            [-3., -2.],
            [0., -2.],
            [3., -2.],
            [3., 0.],
        ];
        let homogeneous = points
            .into_iter()
            .enumerate()
            .map(|(i, [x, y])| {
                let w = if i % 2 == 0 {
                    1.0
                } else {
                    core::f64::consts::FRAC_1_SQRT_2
                };
                [x * w, y * w, 0.0, w]
            })
            .collect();
        let form = Curve::RationalSpline {
            knots: vec![2., 2., 2., 3., 3., 4., 4., 5., 5., 6., 6., 6.],
            homogeneous,
        };
        (definition, form)
    }

    #[test]
    fn analytic_ellipse_keeps_its_shifted_nurbs_interval_and_projected_image() {
        use super::super::conic_projection::Projection;
        let (definition, form) = labelled_ellipse();
        for target in [
            frame(),
            Frame {
                origin: [1., 2., 3.],
                x_axis: [0.6, 0.8, 0.],
                y_axis: [-0.48, 0.36, 0.8],
            },
        ] {
            let geometry =
                full_ellipse_projection(&definition, Some(&form), [2., 6.], &target, 1e9)
                    .unwrap()
                    .unwrap();
            let [Projection::Ellipse {
                center,
                major,
                minor,
            }] = geometry.as_slice()
            else {
                panic!("{geometry:?}")
            };
            let a = major.distance(*center);
            let axis = (*major - *center) / a;
            let Curve::RationalSpline { homogeneous, .. } = &form else {
                unreachable!()
            };
            for span in homogeneous.windows(3).step_by(2) {
                let h: Vec<_> = span
                    .iter()
                    .map(|p| {
                        let q =
                            to_local(&target, Vec3::new(p[0] / p[3], p[1] / p[3], 0.0)) - *center;
                        [
                            q.dot(axis) / a * p[3],
                            (-q.x * axis.y + q.y * axis.x) / minor * p[3],
                            p[3],
                        ]
                    })
                    .collect();
                for k in 0..=4 {
                    let mut coefficient = 0.0;
                    for i in 0..=2 {
                        if k >= i && k - i <= 2 {
                            let j = k - i;
                            let product = h[i][0] * h[j][0] + h[i][1] * h[j][1] - h[i][2] * h[j][2];
                            coefficient += [1., 2., 1.][i] * [1., 2., 1.][j]
                                / [1., 4., 6., 4., 1.][k]
                                * product;
                        }
                    }
                    assert!(
                        coefficient.abs() < 2e-14,
                        "whole-span coefficient {coefficient}"
                    );
                }
            }
        }
        for interval in [
            [2., 5.9],
            [2.1, 6.],
            [2., f64::from_bits(6.0_f64.to_bits() - 1)],
        ] {
            assert!(
                full_ellipse_projection(&definition, Some(&form), interval, &frame(), 1e9)
                    .unwrap()
                    .is_none()
            );
        }
        assert!(
            full_ellipse_projection(&form, None, [2., 6.], &frame(), 1e9)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn ellipse_label_does_not_hide_a_perturbed_form_or_a_collapsed_image() {
        let (definition, mut form) = labelled_ellipse();
        let edge_on = Frame {
            origin: [0.; 3],
            x_axis: [1., 0., 0.],
            y_axis: [0., 0., 1.],
        };
        assert!(
            full_ellipse_projection(&definition, Some(&form), [2., 6.], &edge_on, 1e9)
                .unwrap()
                .is_none()
        );
        if let Curve::RationalSpline { homogeneous, .. } = &mut form {
            homogeneous[1][0] += 1e-8;
        }
        assert!(
            full_ellipse_projection(&definition, Some(&form), [2., 6.], &frame(), 1e9).is_err()
        );
    }

    #[test]
    fn unclamped_ellipse_controls_do_not_prove_the_selected_curve_is_closed() {
        let (definition, _) = labelled_ellipse();
        let points = [
            [3., -2.],
            [3., 0.],
            [3., 2.],
            [0., 2.],
            [-3., 2.],
            [-3., 0.],
            [-3., -2.],
            [0., -2.],
            [3., -2.],
        ];
        let homogeneous = points
            .into_iter()
            .enumerate()
            .map(|(i, [x, y])| {
                let w = if i % 2 == 1 {
                    1.0
                } else {
                    core::f64::consts::FRAC_1_SQRT_2
                };
                [x * w, y * w, 0.0, w]
            })
            .collect();
        let form = Curve::RationalSpline {
            knots: vec![-1., -1., 0., 0., 1., 1., 2., 2., 3., 3., 4., 4.],
            homogeneous,
        };
        assert!(
            full_ellipse_projection(&definition, Some(&form), [0., 3.], &frame(), 1e9)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn projected_ellipse_respects_the_sketch_ceiling_and_storage_precision() {
        let mut source = frame();
        let boundary = Curve::Ellipse {
            frame: source.clone(),
            radii: [1e9, 1e8],
        };
        assert!(full_ellipse_projection(
            &boundary,
            None,
            [0., core::f64::consts::TAU],
            &frame(),
            1e9
        )
        .is_err());
        source.origin = [9e8, 0., 0.];
        let tiny = Curve::Ellipse {
            frame: source,
            radii: [1.3e-7, 1.1e-7],
        };
        assert!(
            full_ellipse_projection(&tiny, None, [0., core::f64::consts::TAU], &frame(), 1e9)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn planar_rational_spline_keeps_unequal_endpoint_weights_and_speed() {
        let curve = Curve::RationalSpline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            homogeneous: vec![
                [0.0, 0.0, 0.0, 1.0],
                [0.0, 20.0, 0.0, 2.0],
                [40.0, 40.0, 0.0, 4.0],
            ],
        };
        let pieces = project(&curve, [0.0, 1.0], true, &frame()).unwrap();
        let [PlanarPiece::Spline(s)] = pieces.as_slice() else {
            panic!("source NURBS must remain a spline: {pieces:?}")
        };
        let projected = projected_curve(s);
        for i in 0..=32 {
            let t = f64::from(i) / 32.0;
            assert!(at(&curve, t).distance(at(&projected, t)) < 1e-12);
        }
        assert!(at(&projected, 0.5).distance(Vec3::new(40.0 / 9.0, 80.0 / 9.0, 0.0)) < 1e-12);
    }

    #[test]
    fn tilted_spline_projection_preserves_the_selected_interval() {
        let frame = Frame {
            origin: [2.0, 3.0, 4.0],
            x_axis: [0.8, 0.0, 0.6],
            y_axis: [0.0, 1.0, 0.0],
        };
        for multispan in [false, true] {
            let mut points = vec![
                [0.0, 0.0, 0.0],
                [6.0, 18.0, 5.0],
                [18.0, -12.0, -3.0],
                [40.0, 9.0, 12.0],
            ];
            let knots = if multispan {
                points.extend([[48.0, -4.0, 3.0], [55.0, 2.0, 8.0]]);
                vec![0.0, 0.0, 0.0, 0.0, 0.3, 0.7, 1.0, 1.0, 1.0, 1.0]
            } else {
                vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]
            };
            for rational in [false, true] {
                let curve = if rational {
                    Curve::RationalSpline {
                        knots: knots.clone(),
                        homogeneous: points
                            .iter()
                            .zip([1.0, 0.8, 1.4, 1.0, 0.9, 1.2])
                            .map(|(p, w)| [p[0] * w, p[1] * w, p[2] * w, w])
                            .collect(),
                    }
                } else {
                    Curve::Spline {
                        knots: knots.clone(),
                        points: points.clone(),
                    }
                };
                for interval in [[0.0, 1.0], [0.2, 0.8], [0.3, 0.7], [0.35, 0.65]] {
                    for forward in [false, true] {
                        let pieces = project(&curve, interval, forward, &frame);
                        assert!(
                            pieces.is_some(),
                            "a spline must project exactly over {interval:?}, forward={forward}"
                        );
                        let pieces = pieces.unwrap();
                        let [PlanarPiece::Spline(s)] = pieces.as_slice() else {
                            panic!("expected one spline: {pieces:?}")
                        };
                        let projected = projected_curve(s);
                        let (lo, hi) = (s.knots[s.degree], s.knots[s.points.len()]);
                        for i in 0..=32 {
                            let u = f64::from(i) / 32.0;
                            let t = if forward { u } else { 1.0 - u };
                            let expected = to_local(
                                &frame,
                                at(&curve, interval[0] + (interval[1] - interval[0]) * t),
                            );
                            let actual = at(&projected, lo + (hi - lo) * u);
                            assert!(
                                Vec2::new(actual.x, actual.y).distance(expected) < 1e-8,
                                "interval={interval:?}, forward={forward}, u={u}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn splitting_preserves_knots_geometry_and_shared_endpoints() {
        let knots = [0.0, 0.0, 0.0, 0.0, 0.2, 0.7, 0.7, 1.0, 1.0, 1.0, 1.0];
        let controls: Vec<_> = (0..7)
            .map(|i| {
                let x = f64::from(i);
                let w = 1.0 + x * 0.1;
                [x * w, det::sin(x) * w, 0.0, w]
            })
            .collect();
        let pieces = split_clamped(3, &knots, &controls, 5).unwrap();
        assert_eq!(pieces.len(), 2);
        assert_eq!(pieces[0].1.last(), pieces[1].1.first());
        let source = EvalCurve::new(3, knots.to_vec(), controls.clone());
        for (knots, controls) in &pieces {
            assert!(controls.len() <= 5);
            let (a, b) = (knots[3], knots[controls.len()]);
            let curve = EvalCurve::new(3, knots.clone(), controls.clone());
            for i in 0..=64 {
                let t = a + (b - a) * f64::from(i) / 64.0;
                assert!(source.eval(t).unwrap().0.distance(curve.eval(t).unwrap().0) < 1e-12);
            }
        }
        let controls = [0.0, 1.0, 2.0, 3.0].map(|x| [x, 0.0, 0.0, 1.0]);
        assert!(split_clamped(
            2,
            &[-1e308, -1e308, -1e308, 0.0, 1e308, 1e308, 1e308],
            &controls,
            3
        )
        .is_err());
    }

    #[test]
    fn heavy_weight_knot_insertion_keeps_the_small_blend_factor() {
        let knots = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let controls = [
            [0.0, 0.0, 0.0, 1.0],
            [0.0, 1e12, 0.0, 1e12],
            [10.0, 0.0, 0.0, 1.0],
        ];
        let u = 1.0 - f64::EPSILON;
        let (k, c) = insert_knot(2, &knots, &controls, u).unwrap();
        let source = EvalCurve::new(2, knots.to_vec(), controls.to_vec());
        let curve = EvalCurve::new(2, k, c);
        for t in [0.0, 0.2, 0.7, u, 1.0] {
            assert!(source.eval(t).unwrap().0.distance(curve.eval(t).unwrap().0) < 1e-11);
        }
        let (_, trim) = segment(2, &knots, &controls, 0.0, u).unwrap();
        assert!(trim.last().unwrap()[3] > 1.0);
    }

    /// The merge of a spline is charged one unit for each control for each distinct interior
    /// knot, and nothing where it merges nothing. Degree 3 on 7 controls, knots 0 0 0 0 1 2 3 4
    /// 4 4 4 (11 knots, 7 controls): the interior knots 1, 2, 3 are 3 distinct, 3 * 7 = 21. With
    /// 1 and 3 doubled (0 0 0 0 1 1 2 3 3 4 4 4 4: 13 knots, 9 controls) the distinct ones are
    /// still 1, 2, 3 and the cost is 3 * 9 = 27. A degree 1 spline, and a rational one
    /// (a weight other than 1), cost nothing.
    #[test]
    fn the_merge_cost_counts_distinct_interior_knots_on_every_control() {
        let spline = |degree: usize, knots: &[f64], weights: Vec<f64>| PlanarSpline {
            degree,
            knots: knots.to_vec(),
            points: (0..knots.len() - degree - 1)
                .map(|i| Vec2::new(i as f64, 0.0))
                .collect(),
            weights,
        };
        let simple = [0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 4.0, 4.0, 4.0, 4.0];
        assert_eq!(merge_planar_joints_cost(&spline(3, &simple, vec![])), 21);
        let doubled = [
            0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 3.0, 3.0, 4.0, 4.0, 4.0, 4.0,
        ];
        assert_eq!(merge_planar_joints_cost(&spline(3, &doubled, vec![])), 27);
        let line = [0.0, 0.0, 1.0, 2.0, 3.0, 3.0];
        assert_eq!(merge_planar_joints_cost(&spline(1, &line, vec![])), 0);
        let mut weights = vec![1.0; 7];
        weights[3] = 2.0;
        assert_eq!(merge_planar_joints_cost(&spline(3, &simple, weights)), 0);
    }

    /// The control cap of `insert_knot` is `MAX_CONTROLS` = 131072 + 2 * 32 = 131136, past the
    /// record's 131072: a net of 131135 controls takes a knot (it then has 131136) and a net of
    /// 131136 is refused. The net is degree 1 over `n` controls, whose `n + 2` knots are
    /// 0, 0, 1, ..., n - 2, n - 1, n - 1 (clamped, the domain 0 to n - 1, a span of 1 each); 0.5
    /// is inside the first span, 1.5 the second.
    #[test]
    fn insert_knot_grows_a_net_past_the_record_cap_to_the_edge_of_its_own() {
        let net = |n: usize| {
            let mut knots = vec![0.0];
            knots.extend((0..n).map(|i| i as f64));
            knots.push((n - 1) as f64);
            let controls: Vec<[f64; 4]> = (0..n).map(|i| [i as f64, 0.0, 0.0, 1.0]).collect();
            (knots, controls)
        };
        assert_eq!(MAX_CONTROLS, 131_136);
        let (knots, controls) = net(MAX_CONTROLS - 1);
        assert_eq!(knots.len(), controls.len() + 2);
        let (k, c) = insert_knot(1, &knots, &controls, 0.5).unwrap();
        assert_eq!(
            c.len(),
            131_136,
            "one control more than the net had, past 131072"
        );
        assert_eq!(k.len(), c.len() + 2);
        assert!(
            insert_knot(1, &k, &c, 1.5).is_err(),
            "refused at the cap itself"
        );
    }

    /// Hermite pieces of an ellipse, one per station, each interior knot three times: a
    /// fillet's rail is stored so, hundreds of pieces long.
    fn hermite_ellipse(pieces: usize) -> PlanarSpline {
        let at = |t: f64| Vec2::new(30.0 * det::cos(t), 18.0 * det::sin(t));
        let speed = |t: f64| Vec2::new(-30.0 * det::sin(t), 18.0 * det::cos(t));
        let step = std::f64::consts::TAU / pieces as f64;
        let mut points = vec![at(0.0)];
        let mut knots = vec![0.0; 4];
        for i in 0..pieces {
            let (a, b) = (i as f64 * step, (i + 1) as f64 * step);
            let (pa, pb) = (at(a), if i + 1 == pieces { at(0.0) } else { at(b) });
            let (da, db) = (speed(a), speed(b));
            points.push(Vec2::new(
                pa.x + da.x * step / 3.0,
                pa.y + da.y * step / 3.0,
            ));
            points.push(Vec2::new(
                pb.x - db.x * step / 3.0,
                pb.y - db.y * step / 3.0,
            ));
            points.push(pb);
            knots.extend([(i + 1) as f64 * step; 3]);
        }
        knots.truncate(knots.len() - 3);
        knots.extend([std::f64::consts::TAU; 4]);
        PlanarSpline {
            degree: 3,
            knots,
            points,
            weights: Vec::new(),
        }
    }

    fn eval_planar(s: &PlanarSpline) -> EvalCurve {
        let controls = s.points.iter().map(|p| [p.x, p.y, 0.0, 1.0]).collect();
        EvalCurve::new(s.degree, s.knots.clone(), controls)
    }

    #[test]
    fn hermite_pieces_merge_into_one_spline_in_place() {
        let source = hermite_ellipse(40);
        let merged = merge_planar_joints(&source).unwrap();
        // One copy of each of the 39 interior knots goes: 3 n + 1 controls become 2 n + 2.
        assert_eq!(source.points.len(), 121);
        assert_eq!(merged.points.len(), 82);
        let mut distinct = merged.knots.clone();
        distinct.dedup();
        assert_eq!(distinct.len(), 41, "every station keeps its knot");
        for u in &distinct[1..40] {
            assert_eq!(merged.knots.iter().filter(|k| *k == u).count(), 2, "{u}");
        }
        assert_eq!(merged.points.first(), source.points.first());
        assert_eq!(merged.points.last(), source.points.last());
        let (a, b) = (eval_planar(&source), eval_planar(&merged));
        for i in 0..=2000 {
            let t = std::f64::consts::TAU * f64::from(i) / 2000.0;
            let moved = a.eval(t).unwrap().0.distance(b.eval(t).unwrap().0);
            assert!(moved < 1e-9, "{moved} at {t}");
        }
    }

    #[test]
    fn a_spline_that_turns_at_a_knot_keeps_it_there() {
        // An L of two cubic pieces meeting at a right angle at (3, 0).
        let corner = PlanarSpline {
            degree: 3,
            knots: vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 2.0],
            points: [
                (0.0, 0.0),
                (1.0, 0.0),
                (2.0, 0.0),
                (3.0, 0.0),
                (3.0, 1.0),
                (3.0, 2.0),
                (3.0, 3.0),
            ]
            .iter()
            .map(|(x, y)| Vec2::new(*x, *y))
            .collect(),
            weights: Vec::new(),
        };
        assert_eq!(merge_planar_joints(&corner).unwrap(), corner);
        // A rational spline is given back as it is.
        let mut rational = hermite_ellipse(4);
        rational.weights = vec![1.0; rational.points.len()];
        rational.weights[1] = 2.0;
        assert_eq!(merge_planar_joints(&rational).unwrap(), rational);
    }

    #[test]
    fn a_merged_spline_cuts_back_into_its_saved_pieces() {
        let source = hermite_ellipse(40);
        let merged = merge_planar_joints(&source).unwrap();
        // The point at station 25 (a knot of both), where a saved split met.
        let u = source.knots[4 + 3 * 24];
        let joint = eval_planar(&source).eval(u).unwrap().0;
        let at = [Vec2::new(joint.x, joint.y)];
        let pieces = split_planar_at(&merged, &at, 1e-9).unwrap().unwrap();
        assert_eq!(pieces.len(), 2);
        let (head, tail) = (&pieces[0], &pieces[1]);
        assert_eq!(head.points.first(), merged.points.first());
        assert_eq!(tail.points.last(), merged.points.last());
        assert!(head.points.last().unwrap().distance(at[0]) < 1e-9);
        assert_eq!(head.points.last(), tail.points.first());
        assert_eq!((head.knots[0], *head.knots.last().unwrap()), (0.0, u));
        // The pieces are the spline: points along each match it at the same parameter.
        let whole = eval_planar(&merged);
        for (piece, (lo, hi)) in [(head, (0.0, u)), (tail, (u, std::f64::consts::TAU))] {
            let e = eval_planar(piece);
            for i in 0..=100 {
                let t = lo + (hi - lo) * f64::from(i) / 100.0;
                assert!(e.eval(t).unwrap().0.distance(whole.eval(t).unwrap().0) < 1e-9);
            }
        }
        // A held end a little off the knot (the edge moved) still cuts at the nearest knot.
        let near = [Vec2::new(joint.x + 1e-4, joint.y)];
        let moved = split_planar_at(&merged, &near, 1e-3).unwrap().unwrap();
        assert_eq!(moved, pieces);
        // The same curve re-read on other knots (its stations moved): a saved joint no knot
        // passes cuts it at its nearest point, exactly there.
        let other = hermite_ellipse(37);
        let off_knot = split_planar_at(&other, &at, 1e-3).unwrap().unwrap();
        assert_eq!(off_knot.len(), 2);
        let (h2, t2) = (&off_knot[0], &off_knot[1]);
        assert_eq!(h2.points.last(), t2.points.first());
        let cut = *h2.points.last().unwrap();
        // the ellipse's pieces lie within about 1e-5 of it at 37 stations: the cut is on the
        // curve, nearest the saved joint, so within that of it
        assert!(cut.distance(at[0]) < 1e-4, "{cut:?} against {:?}", at[0]);
        let u2 = *h2.knots.last().unwrap();
        assert!(!other.knots.contains(&u2), "cut between knots");
        let whole2 = eval_planar(&other);
        assert!(
            eval_planar(h2)
                .eval(u2)
                .unwrap()
                .0
                .distance(whole2.eval(u2).unwrap().0)
                < 1e-12
        );
        // An end of the spline, or a point away from it, cuts nothing.
        let end = merged.points[0];
        assert!(split_planar_at(&merged, &[end], 1e-9).unwrap().is_none());
        assert!(split_planar_at(&merged, &[Vec2::new(0.0, 0.0)], 1e-9)
            .unwrap()
            .is_none());
        assert!(split_planar_at(&merged, &at, f64::NAN).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
