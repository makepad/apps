
    use super::*;

    fn rational() -> TensorBasis {
        TensorBasis::new(
            [1, 1],
            [vec![0., 0., 1., 1.], vec![0., 0., 1., 1.]],
            vec![1., 2., 1., 2.],
        )
        .unwrap()
    }
    #[test]
    fn rational_tensor_rows_match_closed_form_through_guided_fifth_order() {
        let basis = rational();
        let points = [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::new(1., 1., 0.)];
        for u in [0., 0.125, 0.5, 0.875, 1.] {
            for v in [0., 0.3, 1.] {
                let row = basis.row([u, v], [0, 0], [false; 2]).unwrap();
                let point = basis.apply(&points, &row, |p| *p).unwrap();
                assert!((point.x - 2. * u / (1. + u)).abs() < 1e-14);
                assert!((point.y - v).abs() < 1e-14);
                assert!((row.iter().map(|&(_, _, c)| c).sum::<f64>() - 1.).abs() < 1e-14);
                let mut factorial = 1.;
                for order in 1..=5 {
                    factorial *= order as f64;
                    let row = basis.row([u, v], [order, 0], [false; 2]).unwrap();
                    let actual = basis.apply(&points, &row, |p| *p).unwrap();
                    let expected =
                        2. * if order % 2 == 1 {
                            factorial
                        } else {
                            -factorial
                        } / crate::math::det::powi(1. + u, order as i32 + 1);
                    assert!(
                        (actual.x - expected).abs() < 1e-11,
                        "u={u},v={v},order={order}: {} != {expected}",
                        actual.x
                    );
                    assert!(actual.y.abs() < 1e-11);
                    assert!(row.iter().map(|&(_, _, c)| c).sum::<f64>().abs() < 1e-11);
                }
                let mixed = basis
                    .apply(
                        &points,
                        &basis.row([u, v], [2, 1], [false; 2]).unwrap(),
                        |p| *p,
                    )
                    .unwrap();
                assert!(mixed.length() < 1e-12);
                assert!(
                    basis
                        .normal(&points, [u, v], |p| *p)
                        .unwrap()
                        .distance(Vec3::Z)
                        < 1e-12
                );
            }
        }
    }

    #[test]
    fn one_sided_rows_preserve_c0_knot_ownership_and_mutable_coordinate_updates() {
        let basis = TensorBasis::new(
            [1, 1],
            [vec![0., 0., 0.5, 1., 1.], vec![0., 0., 1., 1.]],
            vec![1.; 6],
        )
        .unwrap();
        let mut points = [
            Vec3::ZERO,
            Vec3::X,
            Vec3::X * 3.,
            Vec3::Y,
            Vec3::new(1., 1., 0.),
            Vec3::new(3., 1., 0.),
        ];
        let left = basis.row([0.5, 0.3], [1, 0], [true, false]).unwrap();
        let right = basis.row([0.5, 0.3], [1, 0], [false; 2]).unwrap();
        assert!(
            basis
                .apply(&points, &left, |p| *p)
                .unwrap()
                .distance(Vec3::X * 2.)
                < 1e-14
        );
        assert!(
            basis
                .apply(&points, &right, |p| *p)
                .unwrap()
                .distance(Vec3::X * 4.)
                < 1e-14
        );
        let saved = basis.weights.clone();
        for point in &mut points {
            *point += Vec3::new(7., 8., 9.);
        }
        assert!(
            basis
                .apply(&points, &right, |p| *p)
                .unwrap()
                .distance(Vec3::X * 4.)
                < 1e-12
        );
        assert_eq!(basis.weights, saved);
        assert!(basis.row([0.5, 0.3], [usize::MAX, 0], [false; 2]).is_err());
        assert!(basis.row([f64::NAN, 0.3], [0, 0], [false; 2]).is_err());
        assert!(basis
            .apply(&points, &[(usize::MAX, 0, 1.)], |p| *p)
            .is_err());
        assert!(TensorBasis::new([usize::MAX, 1], [vec![], vec![]], vec![]).is_err());
        assert!(TensorBasis::new(
            [1, 1],
            [vec![0., 0., 1., 1.], vec![0., 0., 1., 1.]],
            vec![1., 0., 1., 1.]
        )
        .is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
