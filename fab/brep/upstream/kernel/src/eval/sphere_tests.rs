
    use super::*;

    /// A quarter of the unit circle about `o` in the plane z = o.z, rational quadratic.
    fn quarter(o: [f64; 3]) -> Curve {
        let h = std::f64::consts::FRAC_1_SQRT_2;
        Curve::RationalSpline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            homogeneous: vec![
                [o[0] + 1.0, o[1], o[2], 1.0],
                [(o[0] + 1.0) * h, (o[1] + 1.0) * h, o[2] * h, h],
                [o[0], o[1] + 1.0, o[2], 1.0],
            ],
        }
    }

    #[test]
    fn a_great_circle_arc_is_on_its_sphere_near_and_far() {
        for o in [[0.0; 3], [1e5, -7e4, 3e4]] {
            curve_on_sphere(&quarter(o), o, 1.0, ON_SPHERE_REL_TOL).unwrap();
            assert!(curve_on_sphere(&quarter(o), o, 1.0 + 1e-9, ON_SPHERE_REL_TOL).is_err());
        }
    }

    #[test]
    fn hostile_numbers_are_refused() {
        let mut c = quarter([0.0; 3]);
        if let Curve::RationalSpline { homogeneous, .. } = &mut c {
            homogeneous[1][3] = f64::NAN;
        }
        assert!(curve_on_sphere(&c, [0.0; 3], 1.0, ON_SPHERE_REL_TOL).is_err());
        assert!(curve_on_sphere(
            &quarter([0.0; 3]),
            [f64::NAN, 0.0, 0.0],
            1.0,
            ON_SPHERE_REL_TOL
        )
        .is_err());
        assert!(curve_on_sphere(
            &quarter([0.0; 3]),
            [0.0; 3],
            f64::INFINITY,
            ON_SPHERE_REL_TOL
        )
        .is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
