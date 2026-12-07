
    use super::*;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    /// The box of half-side `half` about `centre`.
    fn cube(centre: Vec3, half: f64) -> Extent3d {
        Extent3d::from_points(centre - v(half, half, half), centre + v(half, half, half))
    }

    /// `same_surface(a, b)`, checked to be `same_surface(b, a)`.
    fn same(a: Analytic, b: Analytic, tol: f64, region: &Extent3d) -> bool {
        let (Ok(x), Ok(y)) = (
            same_surface(&a, &b, tol, region),
            same_surface(&b, &a, tol, region),
        ) else {
            panic!("refused: {a:?} {b:?}");
        };
        assert_eq!(x, y, "not symmetric: {a:?} {b:?}");
        x
    }

    fn plane(point: Vec3, normal: Vec3) -> Analytic {
        Analytic::Plane { point, normal }
    }

    #[test]
    fn a_plane_is_one_surface_with_itself_turned_over_and_moved_along_it() {
        let region = cube(v(0.0, 0.0, 0.0), 50.0);
        let p = plane(v(0.0, 0.0, 2.0), v(0.0, 0.0, 1.0));
        assert!(same(p, p, 1e-9, &region));
        assert!(same(
            p,
            plane(v(5.0, -3.0, 2.0), v(0.0, 0.0, -2.0)),
            1e-9,
            &region
        ));
        // 1e-6 above: within a tolerance of 1.1e-6, not of 1e-7
        let above = plane(v(0.0, 0.0, 2.0 + 1e-6), v(0.0, 0.0, 1.0));
        assert!(same(p, above, 1.1e-6, &region));
        assert!(!same(p, above, 1e-7, &region));
        // an oblique plane given by another point and a longer normal
        let oblique = plane(v(1.0, 2.0, 3.0), v(1.0, 2.0, 3.0));
        assert!(same(
            oblique,
            plane(v(4.0, 2.0, 2.0), v(3.0, 6.0, 9.0)),
            1e-9,
            &region
        ));
        // a plane at right angles is never the same
        assert!(!same(
            p,
            plane(v(0.0, 0.0, 2.0), v(1.0, 0.0, 0.0)),
            1.0,
            &region
        ));
    }

    #[test]
    fn a_tilted_plane_is_one_surface_only_while_it_stays_within_the_tolerance_in_the_box() {
        // tilted by the angle whose sine is 1e-8 about the x axis, through the origin: at
        // |y| = 50, the box's side, it is 5e-7 off
        let s: f64 = 1e-8;
        let c = (1.0 - s * s).sqrt();
        let p = plane(v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0));
        let tilted = plane(v(0.0, 0.0, 0.0), v(0.0, s, c));
        let region = cube(v(0.0, 0.0, 0.0), 50.0);
        assert!(same(p, tilted, 5.1e-7, &region));
        assert!(!same(p, tilted, 4.9e-7, &region));
        // a box of half-side 5 about (1000, 0, 0) with the plane tilted about the y axis by
        // 5e-8: the plane's own points lie at the origin, but the body is 5e-5 off at x = 1000
        let body = cube(v(1000.0, 0.0, 0.0), 5.0);
        let far_tilt = plane(v(0.0, 0.0, 0.0), v(-5e-8, 0.0, (1.0 - 2.5e-15_f64).sqrt()));
        assert!(!same(p, far_tilt, 1e-6, &body));
        assert!(same(p, far_tilt, 5.1e-5, &body));
    }

    #[test]
    fn an_identical_surface_is_one_surface_at_no_tolerance_however_far_the_box() {
        let region = cube(v(1e9, -1e9, 1e9), 5.0);
        for s in [
            plane(v(0.0, 0.0, 0.0), v(1.0, 2.0, 3.0)),
            cylinder(v(3.0, 1.0, 2.0), v(1.0, 2.0, 3.0), 4.0),
            cone(v(-1.0, 0.0, 5.0), v(3.0, -1.0, 2.0), 0.3),
            torus(v(1e9, -1e9, 1e9), v(3.0, -1.0, 2.0), 5.0, 1.0),
        ] {
            assert!(same(s, s, 0.0, &region), "{s:?}");
        }
    }

    #[test]
    fn far_from_the_origin_planes_a_hair_apart_compare_by_their_gap() {
        let far = 1e6;
        let region = cube(v(far, far, far), 10.0);
        let n = v(1.0, 2.0, 2.0);
        let p = plane(v(far, far, far), n);
        // moved 3e-7 along the unit normal (1, 2, 2)/3
        let q = plane(v(far + 1e-7, far + 2e-7, far + 2e-7), n * 4.0);
        assert!(same(p, q, 1e-6, &region));
        assert!(!same(p, q, 1e-7, &region));
    }

    fn cylinder(origin: Vec3, axis: Vec3, radius: f64) -> Analytic {
        Analytic::Cylinder {
            origin,
            axis,
            radius,
        }
    }

    #[test]
    fn a_cylinder_is_one_surface_with_one_on_the_same_axis_line_either_way_round() {
        let region = cube(v(0.0, 0.0, 0.0), 25.0);
        let c = cylinder(v(1.0, 2.0, 0.0), v(0.0, 0.0, 1.0), 3.0);
        assert!(same(
            c,
            cylinder(v(1.0, 2.0, -40.0), v(0.0, 0.0, -5.0), 3.0),
            1e-9,
            &region
        ));
        let wider = cylinder(v(1.0, 2.0, 0.0), v(0.0, 0.0, 1.0), 3.0 + 2e-6);
        assert!(same(c, wider, 3e-6, &region));
        assert!(!same(c, wider, 1e-6, &region));
        // the axis moved 2e-6 across
        let beside = cylinder(v(1.0 + 2e-6, 2.0, 0.0), v(0.0, 0.0, 1.0), 3.0);
        assert!(same(c, beside, 3e-6, &region));
        assert!(!same(c, beside, 1e-6, &region));
        // the axis tilted by 1e-9 about its origin: 8.7e-8 off at the box's diagonal, 86.6
        let s: f64 = 1e-9;
        let tilted = cylinder(v(1.0, 2.0, 0.0), v(s, 0.0, (1.0 - s * s).sqrt()), 3.0);
        assert!(same(c, tilted, 1e-7, &region));
        assert!(!same(c, tilted, 1e-8, &region));
        // the same tilt of 5e-8 about the origin, read in a box of half-side 5 about
        // (0, 0, 1000): the axes are 5e-5 apart there
        let far = cube(v(0.0, 0.0, 1000.0), 5.0);
        let z = cylinder(v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0), 3.0);
        let s: f64 = 5e-8;
        let leaning = cylinder(v(0.0, 0.0, 0.0), v(s, 0.0, (1.0 - s * s).sqrt()), 3.0);
        assert!(!same(z, leaning, 1e-6, &far));
        assert!(same(z, leaning, 6e-5, &far));
        // a cylinder given by another point of its axis is the same cylinder
        let s: f64 = 1e-8;
        let axis = v(s, 0.0, (1.0 - s * s).sqrt());
        let low = cylinder(v(0.0, 0.0, 0.0), axis, 5.0);
        let high = cylinder(axis * 1000.0, axis, 5.0);
        let near = cube(v(0.0, 0.0, 0.0), 5.0);
        assert!(same(low, high, 1e-9, &near));
        // and within 1e-6 of the untilted one of its radius over that box
        let upright = cylinder(v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0), 5.0);
        assert!(same(upright, high, 1e-6, &near));
    }

    fn cone(apex: Vec3, axis: Vec3, half_angle: f64) -> Analytic {
        Analytic::Cone {
            apex,
            axis,
            half_angle,
        }
    }

    #[test]
    fn a_cone_is_one_surface_with_the_same_apex_axis_and_half_angle() {
        let half = 0.5_f64;
        let region = cube(v(0.0, 0.0, 0.0), 10.0);
        let c = cone(v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0), half);
        assert!(same(
            c,
            cone(v(0.0, 0.0, 0.0), v(0.0, 0.0, 7.0), half),
            1e-9,
            &region
        ));
        // the other nappe is the same surface, as the boolean takes it
        assert!(same(
            c,
            cone(v(0.0, 0.0, 0.0), v(0.0, 0.0, -1.0), half),
            1e-9,
            &region
        ));
        // a half-angle whose tangent is 1e-7 larger: radii 1e-6 apart at the box's ends
        let k = det::atan(det::tan(half) + 1e-7);
        let wider = cone(v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0), k);
        assert!(same(c, wider, 1.01e-6, &region));
        assert!(!same(c, wider, 0.99e-6, &region));
        // the apex moved 1e-5 along the axis: radii tan(0.5) 1e-5 apart
        let moved = cone(v(0.0, 0.0, 1e-5), v(0.0, 0.0, 1.0), half);
        assert!(!same(c, moved, 1e-6, &region));
        // the axis tilted by 1e-6
        let s: f64 = 1e-6;
        let tilted = cone(v(0.0, 0.0, 0.0), v(s, 0.0, (1.0 - s * s).sqrt()), half);
        assert!(!same(c, tilted, 1e-6, &region));
        // a cylinder is a cone of half-angle 0: never this one
        assert!(!same(
            c,
            cylinder(v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0), 1.0),
            1e-3,
            &region
        ));
    }

    #[test]
    fn spheres_compare_their_centres_and_radii() {
        let region = cube(v(0.0, 0.0, 0.0), 10.0);
        let s = Analytic::Sphere {
            centre: v(1.0, 1.0, 1.0),
            radius: 2.0,
        };
        let moved = |d: f64| Analytic::Sphere {
            centre: v(1.0, 1.0, 1.0 + d),
            radius: 2.0,
        };
        assert!(same(s, moved(1e-6), 2e-6, &region));
        assert!(!same(s, moved(1e-5), 2e-6, &region));
        let bigger = Analytic::Sphere {
            centre: v(1.0, 1.0, 1.0),
            radius: 2.0 + 1e-5,
        };
        assert!(!same(s, bigger, 2e-6, &region));
    }

    fn torus(centre: Vec3, axis: Vec3, major: f64, minor: f64) -> Analytic {
        Analytic::Torus {
            centre,
            axis,
            major,
            minor,
        }
    }

    #[test]
    fn tori_compare_their_centres_axes_and_both_radii() {
        let region = cube(v(0.0, 0.0, 0.0), 10.0);
        let o = v(0.0, 0.0, 0.0);
        let t = torus(o, v(0.0, 1.0, 0.0), 5.0, 1.0);
        assert!(same(
            t,
            torus(o, v(0.0, -1.0, 0.0), 5.0, 1.0),
            1e-9,
            &region
        ));
        assert!(!same(
            t,
            torus(v(0.0, 0.0, 1e-5), v(0.0, 1.0, 0.0), 5.0, 1.0),
            1e-6,
            &region
        ));
        assert!(!same(
            t,
            torus(o, v(0.0, 1.0, 0.0), 5.0 + 1e-5, 1.0),
            1e-6,
            &region
        ));
        assert!(!same(
            t,
            torus(o, v(0.0, 1.0, 0.0), 5.0, 1.0 + 1e-5),
            1e-6,
            &region
        ));
        assert!(!same(
            t,
            torus(o, v(1.0, 0.0, 0.0), 5.0, 1.0),
            1e-3,
            &region
        ));
        // a ring of radius 1000 read in a box of half-side 5 at (1000, 0, 0): an axis tilted
        // by 5e-8 moves the ring there by 5e-5
        let ring = cube(v(1000.0, 0.0, 0.0), 5.0);
        let s: f64 = 5e-8;
        let big = torus(o, v(0.0, 0.0, 1.0), 1000.0, 2.0);
        let leaning = torus(o, v(s, 0.0, (1.0 - s * s).sqrt()), 1000.0, 2.0);
        assert!(!same(big, leaning, 1e-6, &ring));
        assert!(same(big, leaning, 6e-5, &ring));
        // a torus with no hole is the sphere of its minor radius
        let ball = Analytic::Sphere {
            centre: o,
            radius: 1.0,
        };
        assert!(same(
            torus(o, v(0.0, 0.0, 1.0), 0.0, 1.0),
            ball,
            1e-9,
            &region
        ));
        assert!(!same(t, ball, 1e-3, &region));
    }

    #[test]
    fn surfaces_of_two_kinds_are_never_one() {
        let region = cube(v(0.0, 0.0, 0.0), 1.0);
        let ball = Analytic::Sphere {
            centre: v(0.0, 0.0, 0.0),
            radius: 1.0,
        };
        let flat = plane(v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0));
        let round = cylinder(v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0), 1.0);
        let ring = torus(v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0), 3.0, 1.0);
        for (a, b) in [
            (flat, ball),
            (flat, round),
            (round, ball),
            (round, ring),
            (flat, ring),
        ] {
            assert!(!same(a, b, 1.0, &region), "{a:?} {b:?}");
        }
    }

    #[test]
    fn directions_of_any_finite_length_are_made_unit() {
        let region = cube(v(0.0, 0.0, 0.0), 20.0);
        for scale in [1e200, 1e-200] {
            let x = v(scale, 0.0, 0.0);
            // x = 0 and x = 10 stay two planes, x = 0 stays itself
            let at = |d: f64, normal: Vec3| plane(v(d, 0.0, 0.0), normal);
            assert!(!same(at(0.0, x), at(10.0, x), 1e-6, &region), "{scale}");
            assert!(same(at(0.0, x), at(0.0, v(1.0, 0.0, 0.0)), 1e-9, &region));
            // a cylinder's axis likewise
            let along = |axis: Vec3, r: f64| cylinder(v(0.0, 0.0, 0.0), axis, r);
            assert!(same(
                along(x, 3.0),
                along(v(-1.0, 0.0, 0.0), 3.0),
                1e-9,
                &region
            ));
            assert!(!same(
                along(x, 3.0),
                along(v(0.0, 1.0, 0.0), 3.0),
                1e-6,
                &region
            ));
        }
    }

    #[test]
    fn bad_numbers_are_refused() {
        let region = cube(v(0.0, 0.0, 0.0), 1.0);
        let p = plane(v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0));
        let zero = plane(v(0.0, 0.0, 0.0), v(0.0, 0.0, 0.0));
        let nan = Analytic::Sphere {
            centre: v(f64::NAN, 0.0, 0.0),
            radius: 1.0,
        };
        let inf = cylinder(v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0), f64::INFINITY);
        let flat_cone = cone(
            v(0.0, 0.0, 0.0),
            v(0.0, 0.0, 1.0),
            core::f64::consts::FRAC_PI_2,
        );
        let point = Extent3d::from_points(v(1.0, 1.0, 1.0), v(1.0, 1.0, 1.0));
        let unbounded = Extent3d::from_points(v(0.0, 0.0, 0.0), v(f64::INFINITY, 1.0, 1.0));
        for (a, b, tol, region) in [
            (p, zero, 1.0, &region),
            (nan, nan, 1.0, &region),
            (inf, inf, 1.0, &region),
            (flat_cone, flat_cone, 1.0, &region),
            (p, p, -1.0, &region),
            (p, p, f64::NAN, &region),
            (p, p, 1.0, &Extent3d::new()),
            (p, p, 1.0, &point),
            (p, p, 1.0, &unbounded),
        ] {
            assert!(
                matches!(
                    same_surface(&a, &b, tol, region),
                    Err(SolidError::InvalidInput { .. })
                ),
                "{a:?} {b:?} {tol} {region:?}"
            );
        }
    }

    #[test]
    fn same_revolution_matches_rotated_and_reversed_halves_and_rejects_opposite_sides() {
        use crate::eval::{Curve as RecordCurve, Surface as RecordSurface};
        let identity = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let rev =
            |pts: Vec<[f64; 3]>, axis: [f64; 3], forward: bool| RecordSurface::PlacedRevolution {
                profile: Box::new(RecordCurve::Spline {
                    knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                    points: pts,
                }),
                origin: [0.0, 0.0, 0.0],
                axis,
                matrix: identity,
                forward,
            };
        let half_pos = rev(
            vec![[20.0, 0.0, 0.0], [24.0, 0.0, 15.0], [20.0, 0.0, 30.0]],
            [0.0, 0.0, 1.0],
            false,
        );
        // Second 180-degree half in the -X half-plane.
        let half_neg = rev(
            vec![[-20.0, 0.0, 0.0], [-24.0, 0.0, 15.0], [-20.0, 0.0, 30.0]],
            [0.0, 0.0, 1.0],
            false,
        );
        // Same wall with reversed v parameterization and flipped forward flag.
        let half_rev_v = rev(
            vec![[0.0, 20.0, 30.0], [0.0, 24.0, 15.0], [0.0, 20.0, 0.0]],
            [0.0, 0.0, 1.0],
            true,
        );
        let thicker = rev(
            vec![[20.0, 0.0, 0.0], [25.0, 0.0, 15.0], [20.0, 0.0, 30.0]],
            [0.0, 0.0, 1.0],
            false,
        );
        assert!(same_revolution(&half_pos, true, &half_neg, true, 1e-6).unwrap());
        assert!(same_revolution(&half_pos, true, &half_rev_v, true, 1e-6).unwrap());
        // Opposite outward side must not merge.
        assert!(!same_revolution(&half_pos, true, &half_neg, false, 1e-6).unwrap());
        // Distinct profile bulge must not merge.
        assert!(!same_revolution(&half_pos, true, &thicker, true, 1e-6).unwrap());

        // Axis-gap check must be symmetric when origins sit far apart along the axis.
        let tilt = 1e-6_f64;
        let rev_origin = |origin: [f64; 3], axis: [f64; 3], pts: Vec<[f64; 3]>| {
            RecordSurface::PlacedRevolution {
                profile: Box::new(RecordCurve::Spline {
                    knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                    points: pts,
                }),
                origin,
                axis,
                matrix: identity,
                forward: false,
            }
        };
        let high_a = rev_origin(
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            vec![
                [20.0, 0.0, 1000.0],
                [20.0, 0.0, 1000.5],
                [20.0, 0.0, 1001.0],
            ],
        );
        let high_b = rev_origin(
            [0.0, 0.0, 1000.0],
            [tilt, 0.0, (1.0 - tilt * tilt).sqrt()],
            vec![
                [20.0, 0.0, 1000.0],
                [20.0, 0.0, 1000.5],
                [20.0, 0.0, 1001.0],
            ],
        );
        assert_eq!(
            same_revolution(&high_a, true, &high_b, true, 1e-4).unwrap(),
            same_revolution(&high_b, true, &high_a, true, 1e-4).unwrap()
        );

        // Parallel axes offset by 0.75 * tol sharing a world-space line differ by 1.5 * tol on the
        // opposite side and must not merge.
        let tol = 1e-3;
        let off_a = rev_origin(
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            vec![[20.0, 0.0, 0.0], [20.0, 0.0, 15.0], [20.0, 0.0, 30.0]],
        );
        let off_b = rev_origin(
            [0.75 * tol, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            vec![[20.0, 0.0, 0.0], [20.0, 0.0, 15.0], [20.0, 0.0, 30.0]],
        );
        assert!(!same_revolution(&off_a, true, &off_b, true, tol).unwrap());

        // Profiles far from the origin with a small axis tilt drift by ~1.0 at z = 1e6 and must
        // not merge at tol = 1e-3.
        let far_a = rev_origin(
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            vec![
                [20.0, 0.0, 1e6],
                [20.0, 0.0, 1e6 + 15.0],
                [20.0, 0.0, 1e6 + 30.0],
            ],
        );
        let far_b = rev_origin(
            [0.0, 0.0, 0.0],
            [tilt, 0.0, (1.0 - tilt * tilt).sqrt()],
            vec![
                [20.0, 0.0, 1e6],
                [20.0, 0.0, 1e6 + 15.0],
                [20.0, 0.0, 1e6 + 30.0],
            ],
        );
        assert!(!same_revolution(&far_a, true, &far_b, true, 1e-3).unwrap());

        // A small middle-weight perturbation shifts the barrel's midpoint past tol = 1e-12 and
        // must not pass the control-net fast path.
        let w1 = 1.0 + f64::from_bits(0x3E00_0000_0000_0000); // 1 + 2^-31
        let rat_b = RecordSurface::PlacedRevolution {
            profile: Box::new(RecordCurve::RationalSpline {
                knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                homogeneous: vec![
                    [20.0, 0.0, 0.0, 1.0],
                    [24.0 * w1, 0.0, 15.0 * w1, w1],
                    [20.0, 0.0, 30.0, 1.0],
                ],
            }),
            origin: [0.0, 0.0, 0.0],
            axis: [0.0, 0.0, 1.0],
            matrix: identity,
            forward: false,
        };
        assert!(!same_revolution(&half_pos, true, &rat_b, true, 1e-12).unwrap());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
