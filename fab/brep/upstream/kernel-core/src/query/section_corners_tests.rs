
    use super::*;

    #[test]
    fn a_line_leaves_a_round_bar_at_its_far_side() {
        // The bar of radius 10 about the X axis. From the axis straight up: out at 10; from 30 below at 45°
        // across it: out where it meets z = 10 on the far side, 40·√2 along.
        let axis = (Point3::new(0.0, 0.0, 0.0), Point3::new(100.0, 0.0, 0.0));
        let up = exit_through_round(
            Point3::new(5.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 2.0),
            axis,
            10.0,
        )
        .unwrap();
        assert!((up.unwrap() - 10.0).abs() < 1e-12, "{up:?}");
        let across = exit_through_round(
            Point3::new(0.0, 0.0, -30.0),
            Vec3::new(1.0, 0.0, 1.0),
            axis,
            10.0,
        )
        .unwrap();
        assert!(
            (across.unwrap() - 40.0 * 2f64.sqrt()).abs() < 1e-9,
            "{across:?}"
        );
        // Along it, past it, a zero direction and a bad radius.
        assert_eq!(
            exit_through_round(
                Point3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                axis,
                10.0
            )
            .unwrap(),
            None
        );
        assert_eq!(
            exit_through_round(
                Point3::new(0.0, 0.0, 20.0),
                Vec3::new(0.0, 1.0, 0.0),
                axis,
                10.0
            )
            .unwrap(),
            None
        );
        assert!(exit_through_round(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 0.0),
            axis,
            10.0
        )
        .is_err());
        assert!(exit_through_round(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            axis,
            f64::NAN
        )
        .is_err());
        // A non-finite start or axis is refused, not measured as NaN.
        assert!(exit_through_round(
            Point3::new(0.0, f64::NAN, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            axis,
            10.0
        )
        .is_err());
        assert!(exit_through_round(
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            (
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(f64::INFINITY, 0.0, 0.0)
            ),
            10.0
        )
        .is_err());
    }

    #[test]
    fn an_end_reaches_past_the_bars_it_lies_in_by_its_farthest_point() {
        // An end at the X axis heading up, its section the rectangle 10 across X and Y (z = -3 to 2 on a
        // slant); the bar of radius 10 about the X axis is left where y² + z² = 100, the bar about a line
        // 100 off is not met.
        let end = Point3::new(50.0, 0.0, 0.0);
        let rect = [
            Point3::new(45.0, -5.0, -3.0),
            Point3::new(55.0, -5.0, -3.0),
            Point3::new(55.0, 5.0, 2.0),
            Point3::new(45.0, 5.0, 2.0),
        ];
        let near = (
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(100.0, 0.0, 0.0),
            10.0,
        );
        let far = (
            Point3::new(0.0, 100.0, 0.0),
            Point3::new(100.0, 100.0, 0.0),
            10.0,
        );
        let up = Vec3::new(0.0, 0.0, 1.0);
        let reach = reach_through_rounds(end, up, &[rect], &[near, far], 1000.0).unwrap();
        // Along the slanted edge z = -0.5 + 0.5y the exit is √(100 − y²) + 0.5 − 0.5y, greatest at y = −√20:
        // 5√5 + 0.5, just past the lowest corners' √75 + 3.
        assert!((reach - (5.0 * 5f64.sqrt() + 0.5)).abs() < 1e-9, "{reach}");
        assert_eq!(
            reach_through_rounds(end, up, &[rect], &[far], 1000.0).unwrap(),
            0.0
        );
        assert_eq!(
            reach_through_rounds(end, up, &[rect], &[near], 4.0).unwrap(),
            4.0
        );
        assert!(reach_through_rounds(end, up, &[rect], &[near], f64::NAN).is_err());
        assert!(
            reach_through_rounds(end, Vec3::new(0.0, 0.0, 0.0), &[rect], &[near], 1.0).is_err()
        );
        let bad = [rect[0], rect[1], rect[2], Point3::new(f64::NAN, 0.0, 0.0)];
        assert!(reach_through_rounds(end, up, &[bad], &[near], 1.0).is_err());
    }

    #[test]
    fn a_point_along_an_edge_can_leave_a_bar_later_than_every_corner() {
        // The bar of radius 10 about the X axis, an end at the origin heading (1, 0, 1)/√2 and a section
        // 10 across along u = (1, 0, -1)/√2 and 4 along Y: the edge's middle leaves later than its ends.
        // The farthest exit matches a fine sweep of the whole rectangle, and beats the corners'.
        let end = Point3::new(0.0, 0.0, 0.0);
        let r2 = std::f64::consts::FRAC_1_SQRT_2;
        let (u, v) = (Vec3::new(r2, 0.0, -r2), Vec3::new(0.0, 1.0, 0.0));
        let corner = |a: f64, b: f64| end + u * a + v * b;
        let rect = [
            corner(-5.0, -2.0),
            corner(5.0, -2.0),
            corner(5.0, 2.0),
            corner(-5.0, 2.0),
        ];
        let bar = (
            Point3::new(-100.0, 0.0, 0.0),
            Point3::new(100.0, 0.0, 0.0),
            10.0,
        );
        let toward = Vec3::new(r2, 0.0, r2);
        let reach = reach_through_rounds(end, toward, &[rect], &[bar], 1000.0).unwrap();
        let exit = |p: Point3| {
            exit_through_round(p, toward, (bar.0, bar.1), bar.2)
                .unwrap()
                .unwrap_or(0.0)
        };
        let corners = rect.iter().map(|p| exit(*p)).fold(0.0, f64::max);
        let n = 400;
        let mut swept = 0.0f64;
        for i in 0..=n {
            for j in 0..=n {
                let (a, b) = (
                    -5.0 + 10.0 * f64::from(i) / f64::from(n),
                    -2.0 + 4.0 * f64::from(j) / f64::from(n),
                );
                swept = swept.max(exit(corner(a, b)));
            }
        }
        assert!(reach > corners + 0.1, "edge {reach} vs corners {corners}");
        assert!(
            reach >= swept - 1e-9 && reach - swept < 1e-3,
            "{reach} vs swept {swept}"
        );
    }

    #[test]
    fn square_axes_make_a_plane_with_the_direction_as_its_normal() {
        let d = Vec3::new(1.0, 2.0, -2.0);
        let (x, y) = square_axes(d).unwrap();
        let n = x.cross(y);
        assert!((n - d * (1.0 / 3.0)).length() < 1e-12, "{n:?}");
        assert!(x.dot(d).abs() < 1e-12 && y.dot(d).abs() < 1e-12);
        assert!(square_axes(Vec3::new(0.0, 0.0, 0.0)).is_err());
    }

    #[test]
    fn an_edge_whose_middle_leaves_a_bar_last_reaches_its_full_radius() {
        // The bar of radius 10 about the line y = 0.5, z = 0, an end at the origin heading +Z and
        // a section x in [-1, 1], y in [-9.4, 2.1]: the points at y = 0.5 leave at z = 10. Along the
        // x = ±1 edges the exit's turning point is a double root, whose discriminant rounds below 0.
        let end = Point3::new(0.0, 0.0, 0.0);
        let rect = [
            Point3::new(-1.0, -9.4, 0.0),
            Point3::new(1.0, -9.4, 0.0),
            Point3::new(1.0, 2.1, 0.0),
            Point3::new(-1.0, 2.1, 0.0),
        ];
        let bar = (
            Point3::new(-100.0, 0.5, 0.0),
            Point3::new(100.0, 0.5, 0.0),
            10.0,
        );
        let reach =
            reach_through_rounds(end, Vec3::new(0.0, 0.0, 1.0), &[rect], &[bar], 1000.0).unwrap();
        assert!((reach - 10.0).abs() < 1e-12, "{reach}");
    }

    #[test]
    fn an_end_heading_into_a_box_corner_reaches_farthest_between_its_corners() {
        // The box x < 10, y < 16 (along Z without end), an end at the origin heading (1, 1, 0)/√2 and a
        // section 16√2 across along (1, -1, 0) and 2 along Z. A point's exit is the nearer of
        // (10 − x)√2 and (16 − y)√2: equal at (−3, 3), 13√2, where the edge crosses y = x + 6. The
        // corners leave at 8√2 and 2√2, the end at 10√2.
        let end = Point3::new(0.0, 0.0, 0.0);
        let r2 = std::f64::consts::SQRT_2;
        let rect = [
            Point3::new(-100.0, -100.0, 0.0),
            Point3::new(10.0, -100.0, 0.0),
            Point3::new(10.0, 16.0, 0.0),
            Point3::new(-100.0, 16.0, 0.0),
        ];
        let section = [
            Point3::new(-8.0, 8.0, -1.0),
            Point3::new(8.0, -8.0, -1.0),
            Point3::new(8.0, -8.0, 1.0),
            Point3::new(-8.0, 8.0, 1.0),
        ];
        let toward = Vec3::new(1.0, 1.0, 0.0);
        let reach = reach_through_box(end, toward, &[section], &rect)
            .unwrap()
            .unwrap();
        assert!((reach - 13.0 * r2).abs() < 1e-9, "{reach}");
        let corners = section
            .iter()
            .filter_map(|p| exit_through_box(*p, toward, &rect).unwrap())
            .fold(f64::NEG_INFINITY, f64::max);
        assert!((corners - 8.0 * r2).abs() < 1e-9, "{corners}");
        // Without a section, the end alone; along the box, nothing; a zero direction is refused.
        let alone = reach_through_box(end, toward, &[], &rect).unwrap().unwrap();
        assert!((alone - 10.0 * r2).abs() < 1e-9, "{alone}");
        let along = Vec3::new(0.0, 0.0, 1.0);
        assert_eq!(
            reach_through_box(end, along, &[section], &rect).unwrap(),
            None
        );
        assert!(reach_through_box(end, Vec3::new(0.0, 0.0, 0.0), &[section], &rect).is_err());
        // A non-finite point is refused, not measured.
        let far = Point3::new(f64::INFINITY, 0.0, 0.0);
        assert!(reach_through_box(far, toward, &[], &rect).is_err());
        let bad = [section[0], section[1], section[2], far];
        assert!(reach_through_box(end, toward, &[bad], &rect).is_err());
        assert!(
            reach_through_box(end, toward, &[section], &[rect[0], rect[1], rect[2], far]).is_err()
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
