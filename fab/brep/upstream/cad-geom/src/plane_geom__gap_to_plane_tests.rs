
    use super::*;

    fn points<const N: usize>(p: [Vec3; N]) -> [[Vec3; 3]; N] {
        p.map(|p| [p, p, p])
    }

    #[test]
    fn the_farthest_point_is_the_highest_off_the_plane_on_either_side() {
        let pts = [
            Vec3::new(30.0, 40.0, 5.0),
            Vec3::new(0.0, 0.0, -8.0),
            Vec3::new(500.0, 0.0, 1.0),
        ];
        let (d, on_plane, on_item) =
            farthest_from_plane(Vec3::ZERO, Vec3::Z, pts).expect("farthest");
        assert_eq!((d, on_item), (8.0, pts[1]));
        assert_eq!(on_plane, Vec3::ZERO);
        assert!(farthest_from_plane(Vec3::ZERO, Vec3::Z, []).is_none());
        assert!(
            farthest_from_plane(Vec3::ZERO, Vec3::Z, [Vec3::new(0.0, 0.0, f64::NAN)]).is_none()
        );
        // coordinates the largest double apart along x, 1 apart along the normal y: 1 off
        let wide = farthest_from_plane(
            Vec3::new(-f64::MAX, 0.0, 0.0),
            Vec3::Y,
            [Vec3::new(f64::MAX, 1.0, 0.0)],
        );
        assert_eq!(wide.map(|(d, _, _)| d), Some(1.0));
        // the largest double apart on every axis, the normal (1, 1, -1.2) made unit: the first
        // two products alone pass the largest double, the third brings the height back under it
        // (2 M (2 - 1.2) / sqrt(3.44) = 0.8627 M). Its point on the plane is past the largest
        // double (z = M + 0.647 * 0.8627 M), so there is no answer (#35917).
        let m = f64::MAX;
        let n = Vec3::new(1.0, 1.0, -1.2).normalized().expect("a direction");
        let d = height_above(Vec3::new(-m, -m, -m), n, Vec3::new(m, m, m));
        assert!((d / m - 1.6 / 3.44f64.sqrt()).abs() < 1e-12, "{}", d / m);
        assert!(farthest_from_plane(Vec3::new(-m, -m, -m), n, [Vec3::new(m, m, m)]).is_none());
        // A finite height from a point near the largest double whose point on the plane is past
        // it (#35917): y is M + 0.447 M * 0.447.
        let tilted = Vec3::new(1.0, -0.5, 0.0).normalized().expect("unit");
        let far = Vec3::new(m, m, 0.0);
        assert!(height_above(Vec3::ZERO, tilted, far).is_finite());
        assert!(farthest_from_plane(Vec3::ZERO, tilted, [far]).is_none());
        assert!(gap_to_plane(Vec3::ZERO, tilted, [[far, far, far]]).is_none());
        // a height past the largest double
        assert!(
            farthest_from_plane(
                Vec3::new(-f64::MAX, 0.0, 0.0),
                Vec3::X,
                [Vec3::new(f64::MAX, 0.0, 0.0)]
            )
            .is_none()
        );
        // A ball of radius 5 about (0, 0, -20), and one farther off than the search's step.
        for (centre, want) in [
            (Vec3::new(0.0, 0.0, -20.0), 25.0),
            (Vec3::new(3.0, 0.0, 2e4), 2e4 + 5.0),
        ] {
            let closest = |p: Vec3| (p - centre).normalized().map(|to| centre + to * 5.0);
            let reach = (centre.z - 5.0, centre.z + 5.0);
            let bounds = (
                centre - Vec3::new(5.0, 5.0, 5.0),
                centre + Vec3::new(5.0, 5.0, 5.0),
            );
            let (d, _, x) = farthest_from_plane_in_box(Vec3::ZERO, Vec3::Z, bounds, reach, closest)
                .expect("ball");
            assert!(
                (d - want).abs() < 1e-6 && (x.dist(centre) - 5.0).abs() < 1e-6,
                "{d} {x:?}"
            );
        }
    }

    /// The XY plane drawn at the origin, and points far from it.
    #[test]
    fn a_plane_runs_on_for_ever_so_its_gap_is_the_height_of_the_nearest_point() {
        let above = [Vec3::new(30.0, 40.0, 5.0), Vec3::new(40.0, 50.0, 15.0)];
        let (d, on_plane, on_item) = gap_to_plane(Vec3::ZERO, Vec3::Z, points(above)).expect("gap");
        assert_eq!(d, 5.0);
        assert_eq!(on_plane, Vec3::new(30.0, 40.0, 0.0));
        assert_eq!(on_item, above[0]);
        let below = [Vec3::new(1.0, 2.0, -7.0), Vec3::new(1.0, 2.0, -3.0)];
        assert_eq!(
            gap_to_plane(Vec3::ZERO, Vec3::Z, points(below)).map(|g| g.0),
            Some(3.0)
        );
        // A plane through (0, 0, 2) facing -Z: the same heights, mirrored.
        let normal = Vec3::new(0.0, 0.0, -1.0);
        assert_eq!(
            gap_to_plane(
                Vec3::new(0.0, 0.0, 2.0),
                normal,
                points([Vec3::new(9.0, 9.0, 5.0)])
            )
            .map(|g| g.0),
            Some(3.0)
        );
    }

    /// A triangle that reaches both sides meets the plane: the gap is 0 and both points are
    /// where its side crosses.
    #[test]
    fn a_triangle_across_the_plane_has_no_gap() {
        let across = [[
            Vec3::new(30.0, 40.0, -5.0),
            Vec3::new(30.0, 40.0, 5.0),
            Vec3::new(36.0, 40.0, 5.0),
        ]];
        let (d, a, b) = gap_to_plane(Vec3::ZERO, Vec3::Z, across).expect("gap");
        assert_eq!(d, 0.0);
        assert_eq!(a, b);
        assert_eq!(a, Vec3::new(30.0, 40.0, 0.0));
        // Heights near the largest double whose difference overflows still cross in the
        // middle, not at a corner.
        let big = Vec3::new(0.45 * f64::MAX, 0.45 * f64::MAX, 0.0);
        let tilted = Vec3::new(1.0, 1.0, 0.0).normalized().expect("unit");
        assert!(!(big.dot(tilted) - (-big).dot(tilted)).is_finite());
        let (d, a, _) = gap_to_plane(Vec3::ZERO, tilted, [[big, -big, -big]]).expect("gap");
        assert_eq!((d, a), (0.0, Vec3::ZERO));
        // A corner on the plane and the rest above it: touching.
        let touching = points([Vec3::new(1.0, 1.0, 0.0), Vec3::new(1.0, 1.0, 4.0)]);
        assert_eq!(
            gap_to_plane(Vec3::ZERO, Vec3::Z, touching).map(|g| g.0),
            Some(0.0)
        );
    }

    /// Pieces on opposite sides that never meet the plane stand off it by the nearer one.
    #[test]
    fn pieces_on_both_sides_are_not_a_crossing() {
        let apart = points([Vec3::new(1.0, 1.0, -3.0), Vec3::new(1.0, 1.0, 2.0)]);
        let (d, on_plane, on_item) = gap_to_plane(Vec3::ZERO, Vec3::Z, apart).expect("gap");
        assert_eq!(d, 2.0);
        assert_eq!(on_plane, Vec3::new(1.0, 1.0, 0.0));
        assert_eq!(on_item, Vec3::new(1.0, 1.0, 2.0));
    }

    /// No triangles, or a corner that isn't a number, gives no gap.
    #[test]
    fn nothing_to_measure_gives_no_gap() {
        assert!(gap_to_plane(Vec3::ZERO, Vec3::Z, []).is_none());
        let nan = points([Vec3::new(0.0, 0.0, f64::NAN)]);
        assert!(gap_to_plane(Vec3::ZERO, Vec3::Z, nan).is_none());
    }

    #[test]
    fn levels_give_the_gap_and_the_side() {
        assert_eq!(gap_of_levels(2.0, 5.0), (2.0, 1.0));
        assert_eq!(gap_of_levels(-5.0, -2.0), (2.0, -1.0));
        assert_eq!(gap_of_levels(-1.0, 1.0), (0.0, 0.0));
    }

    /// A ball of radius 5 centred at (7, 0, `z`).
    fn ball(z: f64) -> impl Fn(Vec3) -> Option<Vec3> {
        let centre = Vec3::new(7.0, 0.0, z);
        move |p| Some(centre + (p - centre) * (5.0 / p.dist(centre)))
    }

    #[test]
    fn the_nearest_point_of_a_ball_is_found_from_any_point_of_it() {
        let start = Vec3::new(12.0, 0.0, 20.0);
        let x = lowest_point(Vec3::ZERO, Vec3::Z, start, 15.0, ball(20.0));
        assert!(x.dist(Vec3::new(7.0, 0.0, 15.0)) < 1e-3, "{x:?}");
        assert!((x.z - 15.0).abs() <= 1e-8, "{x:?}");
    }

    #[test]
    fn a_point_on_both_a_ball_and_a_plane() {
        let x = point_on_both(Vec3::ZERO, Vec3::Z, Vec3::new(12.0, 1.0, 0.0), ball(3.0))
            .expect("they meet");
        assert!(x.z.abs() <= 1e-7, "{x:?}");
        assert!(
            (x.dist(Vec3::new(7.0, 0.0, 3.0)) - 5.0).abs() <= 1e-7,
            "{x:?}"
        );
        assert!(point_on_both(Vec3::ZERO, Vec3::Z, Vec3::ZERO, ball(30.0)).is_none());
    }

    #[test]
    fn a_surface_is_searched_from_its_box() {
        let around = |z: f64| (Vec3::new(2.0, -5.0, z - 5.0), Vec3::new(12.0, 5.0, z + 5.0));
        let x = lowest_point_in_box(Vec3::ZERO, Vec3::Z, around(20.0), 15.0, ball(20.0));
        assert!(
            x.is_some_and(|x| x.dist(Vec3::new(7.0, 0.0, 15.0)) < 1e-3),
            "{x:?}"
        );
        // A level the surface never comes down to.
        assert!(lowest_point_in_box(Vec3::ZERO, Vec3::Z, around(20.0), 1.0, ball(20.0)).is_none());
        let x = point_on_both_in_box(Vec3::ZERO, Vec3::Z, around(3.0), ball(3.0));
        assert!(x.is_some_and(|x| x.z.abs() <= 1e-7), "{x:?}");
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
