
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

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
