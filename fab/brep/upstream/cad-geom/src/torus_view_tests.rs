
    use super::*;

    /// A ring of radius 17.5 about (300, 20, 7.5) with its axis along Z, seen from the front
    /// (the view's normal -Y): `normal × axis` = (-1, 0, 0), so the tube's circles are centred
    /// at x = 282.5 and x = 317.5. Seen from above, or leaning, there is none.
    #[test]
    fn a_torus_shows_its_tube_circles_only_square_to_its_axis() {
        let v = Vec3::new;
        let centre = v(300.0, 20.0, 7.5);
        assert_eq!(
            tube_centres(centre, v(0.0, 0.0, 1.0), 17.5, v(0.0, -1.0, 0.0), 1e-6),
            Ok([v(282.5, 20.0, 7.5), v(317.5, 20.0, 7.5)])
        );
        assert_eq!(
            tube_centres(centre, v(0.0, 0.0, 1.0), 17.5, v(0.0, 0.0, 1.0), 1e-6),
            Err(NoTubeCircle::Leans)
        );
        assert_eq!(
            tube_centres(centre, v(0.0, 0.0, 1.0), 17.5, v(0.0, -1.0, 0.1), 1e-6),
            Err(NoTubeCircle::Leans)
        );
        assert_eq!(
            tube_centres(centre, v(0.0, 0.0, 0.0), 17.5, v(0.0, -1.0, 0.0), 1e-6),
            Err(NoTubeCircle::NoDirection)
        );
    }

    /// A barrel's side: a tube of radius 50 on a ring of radius 30 about Z. Along X its tangents
    /// square to X reach 80, 20, -20 and -80, farthest first; a way that leans off square to the
    /// axis is refused, and one a hair off is put square so the points stay on the torus.
    #[test]
    fn a_torus_touches_planes_square_to_a_way_across_its_axis_at_four_points() {
        let v = Vec3::new;
        let got = tangents_along(
            v(0.0, 0.0, 0.0),
            v(0.0, 0.0, 2.0),
            30.0,
            50.0,
            v(1.0, 0.0, 0.0),
            1e-6,
        )
        .unwrap();
        let want = [80.0, 20.0, -20.0, -80.0];
        for ((reach, point), want) in got.into_iter().zip(want) {
            assert_eq!(reach, want);
            assert_eq!(point, v(want, 0.0, 0.0));
        }
        let ring = tangents_along(
            v(1.0, 2.0, 3.0),
            v(0.0, 0.0, 1.0),
            17.5,
            2.5,
            v(0.0, -1.0, 1e-9),
            1e-6,
        )
        .unwrap();
        assert_eq!(ring.map(|p| p.0), [20.0, 15.0, -15.0, -20.0]);
        assert!(
            ring[1].1.dist(v(1.0, -13.0, 3.0)) < 1e-12,
            "{:?}",
            ring[1].1
        );
        assert_eq!(
            tangents_along(
                v(0.0, 0.0, 0.0),
                v(0.0, 0.0, 1.0),
                30.0,
                50.0,
                v(1.0, 0.0, 0.1),
                1e-6
            ),
            Err(NoTubeCircle::Leans)
        );
        assert_eq!(
            tangents_along(
                v(0.0, 0.0, 0.0),
                v(0.0, 0.0, 1.0),
                30.0,
                50.0,
                v(0.0, 0.0, 0.0),
                1e-6
            ),
            Err(NoTubeCircle::NoDirection)
        );
    }

    /// A quarter turn from the view's x towards its y: on a circle of radius 2.5 about
    /// (317.5, 20, 7.5) with x = X and y = Z, the point (317.5, 20, 10).
    #[test]
    fn a_circle_point_turns_from_x_towards_y() {
        let v = Vec3::new;
        let centre = v(317.5, 20.0, 7.5);
        let at = |a: f64| circle_point(centre, v(1.0, 0.0, 0.0), v(0.0, 0.0, 1.0), 2.5, a);
        assert_eq!(at(0.0), v(320.0, 20.0, 7.5));
        assert!(at(std::f64::consts::FRAC_PI_2).dist(v(317.5, 20.0, 10.0)) < 1e-12);
    }

    #[test]
    fn a_torus_is_the_same_turned_over_and_another_with_another_radius() {
        let v = Vec3::new;
        let a = (v(0.0, 0.0, 0.0), v(0.0, 0.0, 1.0), 17.5, 2.5);
        assert!(same_torus(
            a,
            (a.0, v(0.0, 0.0, -1.0), 17.5, 2.5),
            1e-6,
            0.999_999
        ));
        assert!(!same_torus(a, (a.0, a.1, 17.5, 3.0), 1e-6, 0.999_999));
        assert!(!same_torus(
            a,
            (a.0, v(1.0, 0.0, 0.0), 17.5, 2.5),
            1e-6,
            0.999_999
        ));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
