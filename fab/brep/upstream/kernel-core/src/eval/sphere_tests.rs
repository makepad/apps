
    use super::*;

    #[test]
    fn circle_membership_checks_radius_and_plane() {
        // A radius-five circle in the yz plane: 3² + 4² = 5².
        let axes = [[0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]];
        assert!(point_on_circle([0.0, 3.0, 4.0], axes, 5.0, 1e-9));
        assert!(!point_on_circle([0.0, 3.0, 4.01], axes, 5.0, 1e-9));
        assert!(!point_on_circle([0.01, 3.0, 4.0], axes, 5.0, 1e-9));
        assert!(!point_on_circle([f64::NAN, 3.0, 4.0], axes, 5.0, 1e-9));
    }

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
    fn a_wider_fit_must_hold_on_the_whole_trim() {
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let mid = 0.5 * (1.0 + h);
        // Insert a simple knot halfway along a unit quarter circle. At the double knot,
        // continue with a different arc that leaves the circle's plane.
        let knots = [0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.25, 1.25, 1.25];
        let points = [
            [1.0, 0.0, 0.0, 1.0],
            [mid, 0.5 * h, 0.0, mid],
            [0.5 * h, mid, 0.0, mid],
            [0.0, 1.0, 0.0, 1.0],
            [0.0, 1.0, 1.0, 1.0],
            [0.0, 2.0, 1.0, 1.0],
        ];
        let (_, radius, _) = refine_circle(&knots, &points, [0.5, 1.0], [0.0, 1.0], None).unwrap();
        assert!((radius - 1.0).abs() < 1e-14, "{radius}");
        assert!(refine_circle(&knots, &points, [0.5, 1.0], [0.0, 1.25], None).is_none());
    }

    #[test]
    fn a_wider_fit_cannot_skip_a_jump_at_the_trim_end() {
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let mid = 0.5 * (1.0 + h);
        // At the triple knot, the curve jumps from the end of the unit arc to radius two.
        let knots = [0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.25, 1.25, 1.25];
        let points = [
            [1.0, 0.0, 0.0, 1.0],
            [mid, 0.5 * h, 0.0, mid],
            [0.5 * h, mid, 0.0, mid],
            [0.0, 1.0, 0.0, 1.0],
            [0.0, 2.0, 0.0, 1.0],
            [2.0 * h, 2.0 * h, 0.0, h],
            [2.0, 0.0, 0.0, 1.0],
        ];
        assert!(refine_circle(&knots, &points, [0.5, 1.0], [0.0, 1.0], None).is_none());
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
