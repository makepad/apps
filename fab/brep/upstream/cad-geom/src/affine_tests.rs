
    use super::*;

    /// A quarter turn about Z sends X to Y, so the factor 2 of X acts along Y: (1, 3, 5) about
    /// (1, 1, 0) goes to (1, 1 + 2·2, 5). Turned by a, the direction u = (cos a, sin a, 0) is
    /// doubled and the one square to it stays.
    #[test]
    fn a_turned_scale_acts_along_the_turned_axes_and_keeps_its_point() {
        let near = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(p, q)| (p - q).abs() < 1e-12);
        let fixed = [1.0, 1.0, 0.0];
        let quarter = rotation([0.0; 3], [0.0, 0.0, 1.0], std::f64::consts::FRAC_PI_2).unwrap();
        let m = scaling(fixed, [2.0, 1.0, 1.0], Some(&quarter));
        assert!(near(apply_point(&m, [1.0, 3.0, 5.0]), [1.0, 5.0, 5.0]));
        let m = scaling(fixed, [2.0, 1.0, 1.0], None);
        assert!(near(apply_point(&m, [3.0, 3.0, 5.0]), [5.0, 3.0, 5.0]));

        let angle = std::f64::consts::FRAC_PI_6;
        let turn = rotation([0.0; 3], [0.0, 0.0, 1.0], angle).unwrap();
        let (s, c) = crate::det::sin_cos(angle);
        let m = scaling(fixed, [2.0, 1.0, 1.0], Some(&turn));
        assert!(near(apply_point(&m, fixed), fixed));
        assert!(near(
            apply_point(&m, [1.0 + c, 1.0 + s, 0.0]),
            [1.0 + 2.0 * c, 1.0 + 2.0 * s, 0.0]
        ));
        assert!(near(
            apply_point(&m, [1.0 - s, 1.0 + c, 4.0]),
            [1.0 - s, 1.0 + c, 4.0]
        ));
        assert!((linear_determinant(&m) - 2.0).abs() < 1e-12);
    }

    #[test]
    fn recentring_encloses_a_displacement_smaller_than_one_ulp() {
        let far = 9e11;
        let small = 2.5e-5;
        let a = translation_of([far, 0.0, 0.0]);
        let b = translation_of([-small, 0.0, 0.0]);
        let ([a_local, b_local], error) = recenter_pair(&a, &b).unwrap();
        assert_eq!(a_local, IDENTITY);
        assert_eq!(b_local[3], [-far, 0.0, 0.0, 1.0]);
        assert!(error >= small && error < 2e-4, "{error}");
    }

    /// The preimage undoes the similarity at every scale and turn, far points included.
    #[test]
    fn a_similarity_preimage_gives_each_point_back() {
        let shift = Vec2::new(185.0, -143.5);
        for (scale, angle) in [
            (0.5_f64, 0.0_f64),
            (2.0, 1.0),
            (1e-3, -2.5),
            (1e3, std::f64::consts::PI),
        ] {
            let (sin, cos) = crate::det::sin_cos(angle);
            let (c, s) = (cos * scale, sin * scale);
            for q in [
                Vec2::new(0.0, 0.0),
                Vec2::new(-40.0, 10.0),
                Vec2::new(1e6, -3.0),
            ] {
                let p = Vec2::new(c * q.x - s * q.y + shift.x, s * q.x + c * q.y + shift.y);
                let back = similarity_preimage(c, s, shift, p);
                let error = crate::det::hypot(back.x - q.x, back.y - q.y);
                assert!(
                    error <= 1e-9 * crate::det::hypot(q.x, q.y).max(1.0),
                    "{scale} {angle}: {q:?} -> {back:?}"
                );
            }
        }
    }

    /// A similarity with no scale has no preimage: the result is not finite, never a panic.
    #[test]
    fn a_similarity_with_no_scale_gives_no_finite_point() {
        let back = similarity_preimage(0.0, 0.0, Vec2::ZERO, Vec2::new(1.0, 2.0));
        assert!(!back.x.is_finite() || !back.y.is_finite());
        let nan = similarity_preimage(f64::NAN, 1.0, Vec2::ZERO, Vec2::new(1.0, 2.0));
        assert!(!nan.x.is_finite());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
