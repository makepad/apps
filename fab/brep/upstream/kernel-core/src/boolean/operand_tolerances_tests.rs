
    use super::*;

    /// Only the displaced diagonal corner has two distinct interior feet within
    /// the wide search band. A point on a single edge or its end keeps that contact.
    #[test]
    fn separate_drops_at_a_planar_corner_set_its_resolution() {
        let mut k = Kernel::default();
        let body =
            crate::primitive::api_primitives::create_box(&mut k, Point3::ZERO, 70.0, 35.0, 0.3)
                .unwrap();
        let zone = 1e-5;
        let feature = |q| {
            let other = Balls {
                by_x: vec![(q, zone)],
                widest: zone,
            };
            distinct_corner_feet(&k, &body, &other, zone).unwrap()
        };
        let d = 2e-5;
        let diagonal = feature(Point3::new(d, d, 0.0));
        assert!((diagonal - d).abs() < 1e-10);
        assert!(feature(Point3::new(d, 0.0, 0.0)).is_infinite());
        assert!(feature(Point3::ZERO).is_infinite());
    }

    #[test]
    fn translating_a_planar_corner_keeps_its_distinct_drops() {
        let mut k = Kernel::default();
        let zone = 1e-5;
        // The spacing at 1e9 is 2^-23. This shift is represented exactly both
        // there and at zero and lies strictly inside the 2e-5 intersection band.
        let d = 167.0 / 8_388_608.0;
        for x in [0.0, 1e9] {
            let corner = Point3::new(x, 0.0, 0.0);
            let body =
                crate::primitive::api_primitives::create_box(&mut k, corner, 70.0, 35.0, 0.3)
                    .unwrap();
            let feature = |q| {
                let other = Balls {
                    by_x: vec![(q, zone)],
                    widest: zone,
                };
                distinct_corner_feet(&k, &body, &other, zone).unwrap()
            };
            assert!((feature(corner + Point3::new(d, d, 0.0)) - d).abs() < 1e-10);
            assert!(feature(corner + Point3::new(d, 0.0, 0.0)).is_infinite());
            // A corner actually off the plane must stay off it after translation.
            assert!(feature(corner + Point3::new(d, d, 1e-7)).is_infinite());
        }
    }

    #[test]
    fn displaced_plate_union_has_the_nine_analytic_boundary_faces() {
        use crate::boolean::api_brep::boolean_union_constrained;
        use crate::geom::tol::USE_DEFAULT;
        use crate::mass::integrator::properties::brep_volume_default;
        use crate::primitive::api_curves::create_line_segment;
        use crate::primitive::primitive_creation::p1::PrimitiveCreation;
        use crate::topology::brep::{p1, p2::is_manifold_solid, p3::new_brep};
        use crate::topology::face::p4::vertices;
        use std::collections::BTreeSet;

        let mut k = Kernel::default();
        let d = 2e-5;
        let ring = |shift, z| {
            [
                Point3::new(shift, shift, z),
                Point3::new(70.0, 0.0, z),
                Point3::new(70.0, 35.0, z),
                Point3::new(0.0, 35.0, z),
            ]
        };
        let mut plate = |corners: [Point3; 4], height| {
            let curves = (0..4)
                .map(|i| {
                    Curve::from(create_line_segment(corners[i], corners[(i + 1) % 4]).unwrap())
                })
                .collect();
            let mut b = new_brep(&mut k, USE_DEFAULT, USE_DEFAULT).unwrap();
            PrimitiveCreation::new(b.infinite_region(), 0, true)
                .create_linear_sweep(&mut k, &mut b, curves, Point3::Z, height, true)
                .unwrap();
            b.refresh_cached_topology();
            b
        };
        let mut upper = plate(ring(0.0, 0.0), 0.3);
        let mut lower = plate(ring(d, -0.6), 0.6);
        sized_tolerances(&mut k, &mut upper, &mut lower).unwrap();
        matched_tolerances(&mut k, &mut upper, &mut lower).unwrap();
        let mut joined = boolean_union_constrained(&mut k, upper, lower).unwrap();
        update_tolerances_after_boolean(&mut k, &mut joined).unwrap();
        assert!(is_manifold_solid(&joined).unwrap());
        assert!(check_brep(&mut k, &mut joined, CheckLevel::Level2)
            .unwrap()
            .is_valid());

        // Top and bottom rings supply eight corners. The interface supplies the
        // two displaced corners and both ends of the exposed ledge. The far back
        // corner continues straight through the interface and has no vertex there.
        let upper = ring(0.0, 0.3);
        let lower = ring(d, -0.6);
        let ledge = [
            Point3::ZERO,
            Point3::new(70.0, 0.0, 0.0),
            Point3::new(d, d, 0.0),
            Point3::new(0.0, 35.0, 0.0),
        ];
        let points = [upper, lower, ledge].concat();
        // Faces are top, bottom, ledge, two upper walls, two lower walls,
        // and the unbroken right and back walls. Euler then gives 19 edges.
        let borders: [&[usize]; 9] = [
            &[0, 1, 2, 3],
            &[4, 5, 6, 7],
            &[8, 9, 10, 11],
            &[0, 1, 8, 9],
            &[0, 3, 8, 11],
            &[4, 5, 9, 10],
            &[4, 7, 10, 11],
            &[1, 2, 5, 6, 9],
            &[2, 3, 6, 7, 11],
        ];
        let mut expected: BTreeSet<Vec<usize>> =
            borders.into_iter().map(<[usize]>::to_vec).collect();
        let faces = p1::faces(&joined, None).unwrap();
        assert_eq!(
            (
                faces.len(),
                p1::edges(&joined, None).unwrap().len(),
                p1::vertices(&joined, None).unwrap().len()
            ),
            (9, 19, 12)
        );
        let accuracy = gamma(128) * 70.0;
        for f in faces {
            let Some(SurfaceKind::Plane(plane)) =
                joined.face(f).unwrap().surface.as_ref().map(Surface::kind)
            else {
                panic!("each boundary patch has an analytic plane");
            };
            let pos = plane.position();
            let normal = pos.z_axis();
            let mut boundary = BTreeSet::new();
            for id in vertices(&joined, f, None, false, None).unwrap() {
                let p = joined.vertex(id).unwrap().point;
                let i = points
                    .iter()
                    .position(|q| p.distance(*q) <= accuracy)
                    .expect("vertex on the designed boundary");
                // The designed vertices enclose the entire trimmed planar patch:
                // their signed distances test the surface as well as its polygon.
                assert!((points[i] - pos.origin()).dot(normal).abs() <= accuracy * normal.length());
                boundary.insert(i);
            }
            assert!(expected.remove(&boundary.into_iter().collect::<Vec<_>>()));
        }
        assert!(expected.is_empty());
        let volume = brep_volume_default(&k, &mut joined, 1e-8).unwrap();
        let want = 70.0 * 35.0 * 0.3 + (70.0 * 35.0 - (70.0 + 35.0) * d / 2.0) * 0.6;
        assert!((volume - want).abs() < 1e-8);
    }

    /// The unit ball about the origin does not hold (1, 2^-27, 0) (2^27 = 134 217 728): the point lies
    /// sqrt(1 + 2^-54) from the centre, but that rounds to 1, so a plain comparison of the
    /// computed distance takes it in. The enclosed distance keeps it out, and a point a
    /// rounding's width inside still counts.
    #[test]
    fn a_point_a_rounding_past_the_ball_is_not_in_it() {
        let at = Point3::new(0.0, 0.0, 0.0);
        let past = Point3::new(1.0, 1.0 / 134_217_728.0, 0.0);
        assert!(
            past.distance(at) <= 1.0,
            "the plain distance rounds into the ball"
        );
        assert!(!within(past, at, 1.0));
        assert!(within(Point3::new(1.0 - 1e-12, 0.0, 0.0), at, 1.0));
    }

    /// The window of balls near an x holds every ball whose point is within the widest
    /// tolerance of it, in the order of x, and leaves out the balls farther than twice it.
    #[test]
    fn the_balls_near_an_x_hold_every_ball_that_can_reach_it() {
        let ball = |x: f64, tol: f64| (Point3::new(x, 1.0, 2.0), tol);
        let balls = Balls {
            by_x: vec![
                ball(-1.0, 1e-5),
                ball(9.9998, 1e-5),
                ball(10.0, 1e-4),
                ball(10.0001, 1e-5),
                ball(10.5, 1e-5),
            ],
            widest: 1e-4,
        };
        let near: Vec<f64> = balls.near(10.00005).iter().map(|b| b.0.x).collect();
        assert_eq!(near, vec![10.0, 10.0001]);
        let near: Vec<f64> = balls.near(9.9999).iter().map(|b| b.0.x).collect();
        assert_eq!(near, vec![9.9998, 10.0, 10.0001]);
        assert!(balls.near(5.0).is_empty());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
