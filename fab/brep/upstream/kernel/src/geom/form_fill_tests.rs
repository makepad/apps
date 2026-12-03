
    use super::*;

    #[test]
    fn guided_fairing_scales_with_the_diagonal_of_the_whole_fit() {
        let controls = [Vec3::ZERO];
        let guides = [Vec3::new(3000.0, 4000.0, 0.0)];
        let weight = guide_regularization(controls.into_iter(), guides.into_iter(), 0.001);
        assert!((weight - 2e-9).abs() < 1e-22);
        assert_eq!(
            guide_regularization(controls.into_iter(), [].into_iter(), 0.001),
            1e-7
        );
    }

    #[test]
    fn coons_preserves_directed_rational_quarter_cylinder_rows() {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let bottom = [[1., 0., 0., 1.], [w, w, 0., w], [0., 1., 0., 1.]];
        let top = bottom.map(|[x, y, z, w]| [x, y, z + 2. * w, w]);
        let left = [bottom[0], top[0]];
        let right = [bottom[2], top[2]];
        let u = [0., 0., 0., 1., 1., 1.];
        let v = [0., 0., 1., 1.];
        let net = coons([2, 1], [&u, &v], [&bottom, &top, &left, &right]).unwrap();
        assert_eq!(net.weights, [1., w, 1., 1., w, 1.]);
        assert_eq!(
            net.points,
            [
                Vec3::X,
                Vec3::new(1., 1., 0.),
                Vec3::Y,
                Vec3::new(1., 0., 2.),
                Vec3::new(1., 1., 2.),
                Vec3::new(0., 1., 2.)
            ]
        );
        assert!(net.rational);
    }

    #[test]
    fn coons_has_exact_bilinear_reproduction_and_checked_input_budgets() {
        let knots = [0., 0., 0., 0., 1., 1., 1., 1.];
        let t = [0., 1. / 3., 2. / 3., 1.];
        let bottom = t.map(|x| [x, 0., 0., 1.]);
        let top = t.map(|x| [x, 1., x, 1.]);
        let left = t.map(|y| [0., y, 0., 1.]);
        let right = t.map(|y| [1., y, y, 1.]);
        let net = coons([3, 3], [&knots, &knots], [&bottom, &top, &left, &right]).unwrap();
        for (point, (y, x)) in net.points.iter().zip(
            t.into_iter()
                .flat_map(|y| t.into_iter().map(move |x| (y, x))),
        ) {
            assert!((point.x - x).abs() < 1e-15);
            assert!((point.y - y).abs() < 1e-15);
            assert!((point.z - x * y).abs() < 1e-15);
        }
        assert!(!net.rational);
        assert!(coons(
            [usize::MAX, 3],
            [&knots, &knots],
            [&bottom, &top, &left, &right]
        )
        .is_err());
        assert!(coons(
            [3, 3],
            [&knots, &knots],
            [&bottom[..3], &top, &left, &right]
        )
        .is_err());
        let mut bad = bottom;
        bad[0][3] = -1.;
        assert!(coons([3, 3], [&knots, &knots], [&bad, &top, &left, &right]).is_err());
    }

    #[test]
    fn coons_refuses_nonunit_domains_and_every_invalid_overwritten_endpoint() {
        let knots = [0., 0., 1., 1.];
        let bottom = [[0., 0., 0., 1.], [1., 0., 0., 1.]];
        let top = [[0., 1., 0., 1.], [1., 1., 0., 1.]];
        let left = [bottom[0], top[0]];
        let right = [bottom[1], top[1]];
        assert!(coons(
            [1, 1],
            [&[2., 2., 3., 3.], &knots],
            [&bottom, &top, &left, &right]
        )
        .is_err());
        for endpoint in 0..2 {
            for weight in [0., -1., f64::NAN, f64::INFINITY] {
                let mut invalid = left;
                invalid[endpoint][3] = weight;
                assert!(
                    coons([1, 1], [&knots, &knots], [&bottom, &top, &invalid, &right]).is_err()
                );
                let mut invalid = right;
                invalid[endpoint][3] = weight;
                assert!(coons([1, 1], [&knots, &knots], [&bottom, &top, &left, &invalid]).is_err());
            }
        }
    }

    #[test]
    fn coons_qualifies_tolerated_corner_joins_and_preserves_their_existing_owner() {
        let knots = [0., 0., 1., 1.];
        let bottom = [[0., 0., 0., 1.], [1., 0., 0., 1.]];
        let top = [[0., 1., 0., 1.], [1., 1., 0., 1.]];
        let mut left = [bottom[0], top[0]];
        let right = [bottom[1], top[1]];
        left[0][0] = 1e-10;
        left[0][3] = 1. + 128. * f64::EPSILON;
        let accepted = coons([1, 1], [&knots, &knots], [&bottom, &top, &left, &right]).unwrap();
        assert_eq!(accepted.points[0], Vec3::ZERO);
        assert_eq!(accepted.weights[0], 1.);
        left[0][0] = 1e-3;
        assert!(coons([1, 1], [&knots, &knots], [&bottom, &top, &left, &right]).is_err());
        left[0][0] = 0.;
        left[0][3] = 1. + 512. * f64::EPSILON;
        assert!(coons([1, 1], [&knots, &knots], [&bottom, &top, &left, &right]).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
