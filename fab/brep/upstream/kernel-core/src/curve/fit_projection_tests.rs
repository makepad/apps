
    use super::*;

    #[test]
    fn directed_rounding_preserves_binary64_boundary_values() {
        for (x, expected) in [
            (0.0, f64::from_bits(1)),
            (-0.0, f64::from_bits(1)),
            (-f64::from_bits(1), -0.0),
            (
                f64::MIN_POSITIVE,
                f64::from_bits(f64::MIN_POSITIVE.to_bits() + 1),
            ),
            (1.0, f64::from_bits(1.0f64.to_bits() + 1)),
            (-1.0, f64::from_bits((-1.0f64).to_bits() - 1)),
            (f64::MAX, f64::INFINITY),
            (f64::NEG_INFINITY, -f64::MAX),
            (f64::INFINITY, f64::INFINITY),
        ] {
            assert_eq!(next_up(x).to_bits(), expected.to_bits());
            assert_eq!(next_down(-x).to_bits(), (-expected).to_bits());
        }
        assert!(next_up(f64::NAN).is_nan());
        assert!(next_down(f64::NAN).is_nan());
    }

    #[test]
    fn scalar_range_encloses_interior_and_rational_extrema() {
        let ctrl: Vec<_> = [0., 90., 17., 0.]
            .into_iter()
            .map(|x| [x, 0., 0., 1.])
            .collect();
        let [lo, hi] = bezier_scalar_range(&ctrl, 1e-10, &mut 100_000).unwrap();
        let exact = 44.05262897859362;
        assert!(lo <= 0. && lo > -1e-10);
        assert!(hi >= exact && hi - exact < 1e-10, "{hi}");
        for ratio in [1., 1e6, 1e12] {
            let ctrl = [[0., 0., 0., 1.], [ratio, 0., 0., ratio], [0., 0., 0., 1.]];
            let exact = ratio / (ratio + 1.);
            let r = bezier_scalar_range(&ctrl, 1e-10, &mut 100_000).unwrap();
            assert!(r[0] <= 0. && r[0] > -1e-10);
            assert!(r[1] >= exact && r[1] - exact < 1e-10, "{ratio}: {r:?}");
        }
        assert!(bezier_scalar_range(&ctrl, 1e-10, &mut 0).is_err());
        assert!(bezier_scalar_range(&[[0.; 4]; 4], 1e-10, &mut 100).is_err());
    }

    #[test]
    fn compact_fit_reconstructs_whole_bezier_coefficients() {
        for periodic in [false, true] {
            for count in [4usize, 8, 168, 498, 499, 500] {
                let mut points: Vec<_> = (0..count)
                    .map(|i| {
                        if periodic {
                            let a = std::f64::consts::TAU * i as f64 / (count - 1) as f64;
                            Vec2::new(10. * det::cos(a), 7. * det::sin(a))
                        } else {
                            Vec2::new(
                                0.01 * (i * i) as f64 + i as f64 * 0.1,
                                det::sin(i as f64 * 0.37) * 3.,
                            )
                        }
                    })
                    .collect();
                if periodic {
                    points[count - 1] = points[0];
                }
                let expected = fit_beziers(&points, periodic).unwrap();
                let curves = fit_splines(&points, periodic, 500).unwrap();
                if count <= 498 {
                    assert_eq!(curves.len(), 1);
                    assert_eq!(curves[0].points.len(), count + 2);
                }
                let mut actual = Vec::new();
                for curve in curves {
                    assert!(curve.points.len() <= 500);
                    let h = homogeneous_controls(&curve.points, &curve.weights).unwrap();
                    actual.extend(
                        crate::curve::spline_projection::bezier_spans(3, &curve.knots, &h).unwrap(),
                    );
                }
                assert_eq!(actual.len(), expected.len());
                for (actual, expected) in actual.into_iter().zip(expected) {
                    for ([x, y, _, w], expected) in actual.into_iter().zip(expected) {
                        assert!(
                            Vec2::new(x / w, y / w).distance(expected) < 1e-8,
                            "count={count}, periodic={periodic}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn cyclic_fit_is_c2_on_unequal_chords() {
        let p = [
            Vec2::new(0., 0.),
            Vec2::new(4., 0.),
            Vec2::new(3., 2.),
            Vec2::new(-1., 1.),
            Vec2::new(0., 0.),
        ];
        let curves = fit_beziers(&p, true).unwrap();
        for i in 0..curves.len() {
            let j = (i + 1) % curves.len();
            let (a, b) = (curves[i], curves[j]);
            let (ha, hb) = (p[i].distance(p[i + 1]), p[j].distance(p[j + 1]));
            assert_eq!(a[3], b[0]);
            assert!(((a[3] - a[2]) * (3. / ha) - (b[1] - b[0]) * (3. / hb)).length() < 1e-12);
            assert!(
                ((a[3] - a[2] * 2. + a[1]) * (6. / (ha * ha))
                    - (b[2] - b[1] * 2. + b[0]) * (6. / (hb * hb)))
                    .length()
                    < 1e-12
            );
        }
    }

    #[test]
    fn line_extent_ignores_shared_weight_scale_and_refuses_planar_controls() {
        let controls = [
            Vec2::new(0., 0.),
            Vec2::new(90., 0.),
            Vec2::new(17., 0.),
            Vec2::new(0., 0.),
        ];
        let knots = [0., 0., 0., 0., 1., 1., 1., 1.];
        for scale in [1e-320, 1., 1e300] {
            let [a, b] = linear_image(&controls, 3, &knots, &[scale; 4], 1e-12)
                .unwrap()
                .unwrap();
            assert!(a.x <= 0. && a.x > -1e-8);
            assert!(b.x >= 44.05262897859362 && b.x - 44.05262897859362 < 1e-8);
        }
        let p = [
            Vec2::new(0., 0.),
            Vec2::new(90., 1.),
            Vec2::new(17., 0.),
            Vec2::new(0., 0.),
        ];
        assert!(linear_image(&p, 3, &knots, &[], 1e-12).unwrap().is_none());
        let p = [Vec2::new(5., 0.); 4];
        assert_eq!(
            linear_image(&p, 3, &knots, &[], 1e-12).unwrap(),
            Some([p[0]; 2])
        );
    }

    #[test]
    fn control_metadata_rejects_hostile_values_and_limits_effective_degree() {
        assert_eq!(uniform_knots(2, 9).unwrap(), (1, vec![0., 0., 1., 1.]));
        let knots = [0., 0., 0., 1., 1., 1.];
        assert!(check_control(3, 2, &knots, &[1., 1e12, 1.], 500).is_ok());
        assert!(check_control(3, 2, &knots, &[1., 1e13, 1.], 500).is_err());
        assert!(check_control(3, 2, &knots, &[1., 0., 1.], 500).is_err());
        assert!(check_control(3, 2, &[0., 0., f64::NAN, 1., 1., 1.], &[], 500).is_err());
        assert!(fit_splines(&[Vec2::ZERO; 4], true, 500).is_err());
        assert!(fit_splines(&[Vec2::ZERO, Vec2::new(1., 0.)], false, 3).is_err());
        assert!(uniform_knots(MAX_CONTROLS + 1, 3).is_err());
        assert!(check_control(MAX_CONTROLS + 1, 3, &[], &[], MAX_CONTROLS).is_err());
        assert!(natural_spans(&vec![Vec2::ZERO; MAX_CONTROLS + 1]).is_err());
    }

    /// #33568: at a corner the sign was that of the tangent of whichever span was searched
    /// first. The foot of (7.351, 1.229) on this degree-1 spline is the vertex (5.294, 0.515),
    /// where the line turns left by about 150 degrees: the point is outside the bend, on the
    /// right, so its distance is negative. Mirrored (a right turn, the point on the left) it is
    /// positive, and so it is for the same line run the other way; a closed line gives the same
    /// at the corner where it closes.
    #[test]
    fn bspline_closest_gives_the_side_of_a_corner_by_the_way_the_spline_turns() {
        let pts = [
            [-5.575, -4.112],
            [-1.388, -9.244],
            [9.693, -2.215],
            [-0.232, -3.410],
            [9.615, -6.526],
            [-7.991, 4.233],
            [5.294, 0.515],
            [-6.714, 7.122],
        ];
        let ctrl: Vec<Vec2> = pts.iter().map(|[x, y]| Vec2::new(*x, *y)).collect();
        let q = Vec2::new(7.351, 1.229);
        let d = distance(q, Vec2::new(5.294, 0.515));
        assert!((d - 2.177394).abs() < 1e-6, "{d}");
        let side = |ctrl: &[Vec2], periodic: bool, q: Vec2| {
            let hit = bspline_closest(ctrl, 1, periodic, None, None, q).unwrap();
            assert!((hit.signed_dist.abs() - d).abs() < 1e-12, "{hit:?}");
            assert!(!hit.analytic_grad_ok, "{hit:?}");
            hit.signed_dist > 0.0
        };
        assert!(!side(&ctrl, false, q));
        let reversed: Vec<Vec2> = ctrl.iter().rev().copied().collect();
        assert!(side(&reversed, false, q));
        let mirror = |p: &Vec2| Vec2::new(p.x, -p.y);
        let mirrored: Vec<Vec2> = ctrl.iter().map(mirror).collect();
        assert!(side(&mirrored, false, mirror(&q)));
        // closed, with the corner where the line closes: the vertex first, then last
        for turn in [6, 7] {
            let mut closed = ctrl.clone();
            closed.rotate_left(turn);
            assert!(!side(&closed, true, q), "turned {turn}");
            closed.reverse();
            assert!(side(&closed, true, q), "turned {turn}, reversed");
        }
        // a corner 5e-8 of the way along the knots is a corner all the same (it was taken for
        // the end of the curve): a left turn at (0, 0), the point outside it
        let ctrl = [Vec2::new(-1., -1.), Vec2::ZERO, Vec2::new(-2., 0.)];
        let knots = [0., 0., 5e-8, 1., 1.];
        let hit = bspline_closest(&ctrl, 1, false, Some(&knots), None, Vec2::new(1., 2.)).unwrap();
        assert!((hit.signed_dist + det::sqrt(5.0)).abs() < 1e-12, "{hit:?}");
        // a foot inside a span, very near the corner, keeps that span's side: left of the
        // first leg here, where the turn rule would say right
        let big = 1048576.0;
        let ctrl = [Vec2::new(-big, 0.), Vec2::ZERO, Vec2::new(-big, big)];
        let q = Vec2::new(-0.015625, 0.0009765625);
        let hit = bspline_closest(&ctrl, 1, false, None, None, q).unwrap();
        assert_eq!(hit.signed_dist, 0.0009765625, "{hit:?}");
    }

    #[test]
    fn bspline_closest_retains_narrow_spans_and_all_subspan_minima() {
        // CodeRabbit #26025 finding 1: a strictly increasing span narrower than 1e-15 must not be
        // skipped when finding the closest point on a custom-knot spline.
        let narrow_ctrl = [
            Vec2::new(0.0, 0.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(10.0, 10.0),
        ];
        let narrow_knots = [0.0, 0.0, 5e-16, 1.0, 1.0];
        let narrow_weights = [1.0, 1.0, 1.0];
        let hit = bspline_closest(
            &narrow_ctrl,
            1,
            false,
            Some(&narrow_knots),
            Some(&narrow_weights),
            Vec2::new(5.0, 0.0),
        )
        .unwrap();
        assert!(hit.signed_dist.abs() < 1e-12, "narrow span hit={hit:?}");

        // CodeRabbit #26025 finding 2: a quadratic with two close minima inside [0, 1/12] where
        // C(0.035) = (0, 0) and a secondary minimum sits near t = 0.05495 (d ≈ 0.02).
        let sharp_ctrl = [
            Vec2::new(1.925, -0.035),
            Vec2::new(-43.075, 0.465),
            Vec2::new(911.925, 0.965),
        ];
        let hit = bspline_closest(&sharp_ctrl, 2, false, None, None, Vec2::ZERO).unwrap();
        assert!(
            hit.signed_dist.abs() < 1e-12,
            "missed on-curve minimum: {hit:?}"
        );
        assert!(
            hit.analytic_grad_ok,
            "expected unique interior minimum: {hit:?}"
        );

        // Envelope-theorem gradient matches central finite differences across open degrees 1..=9
        // and periodic quintics.
        for &(deg, count, periodic) in &[
            (1u8, 5usize, false),
            (2, 7, false),
            (3, 10, false),
            (5, 16, false),
            (7, 12, false),
            (9, 10, false),
            (5, 10, true),
        ] {
            let ctrl: Vec<Vec2> = (0..count)
                .map(|i| {
                    if periodic {
                        let a = std::f64::consts::TAU * (i as f64) / (count as f64);
                        let r = 20.0 + 3.0 * det::cos(2.0 * a);
                        Vec2::new(r * det::cos(a), r * det::sin(a))
                    } else {
                        let x = i as f64 * 4.0;
                        let y = 8.0 * det::sin((i as f64) * 0.55);
                        Vec2::new(x, y)
                    }
                })
                .collect();
            let q = if periodic {
                Vec2::new(22.5, 4.0)
            } else {
                Vec2::new((count as f64) * 2.0 + 0.3, 2.5)
            };
            let hit = bspline_closest(&ctrl, deg, periodic, None, None, q).unwrap();
            assert!(
                hit.analytic_grad_ok,
                "deg={deg} periodic={periodic}: {hit:?}"
            );
            let h = 1e-6;
            let dq_x = (bspline_closest(&ctrl, deg, periodic, None, None, Vec2::new(q.x + h, q.y))
                .unwrap()
                .signed_dist
                - bspline_closest(&ctrl, deg, periodic, None, None, Vec2::new(q.x - h, q.y))
                    .unwrap()
                    .signed_dist)
                / (2.0 * h);
            let dq_y = (bspline_closest(&ctrl, deg, periodic, None, None, Vec2::new(q.x, q.y + h))
                .unwrap()
                .signed_dist
                - bspline_closest(&ctrl, deg, periodic, None, None, Vec2::new(q.x, q.y - h))
                    .unwrap()
                    .signed_dist)
                / (2.0 * h);
            assert!(
                (dq_x - hit.normal.x).abs() < 1e-6 && (dq_y - hit.normal.y).abs() < 1e-6,
                "deg={deg} periodic={periodic}: dq=({dq_x},{dq_y}) vs {:?}",
                hit.normal
            );
            for j in 0..count {
                let mut plus = ctrl.clone();
                let mut minus = ctrl.clone();
                plus[j].y += h;
                minus[j].y -= h;
                let fd = (bspline_closest(&plus, deg, periodic, None, None, q)
                    .unwrap()
                    .signed_dist
                    - bspline_closest(&minus, deg, periodic, None, None, q)
                        .unwrap()
                        .signed_dist)
                    / (2.0 * h);
                let mut analytic = 0.0;
                for r in 0..=hit.degree {
                    if hit.cp_indices[r] == j {
                        analytic -= hit.basis[r] * hit.normal.y;
                    }
                }
                assert!(
                    (fd - analytic).abs() < 1e-6,
                    "deg={deg} periodic={periodic} j={j}: fd={fd} analytic={analytic}"
                );
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
