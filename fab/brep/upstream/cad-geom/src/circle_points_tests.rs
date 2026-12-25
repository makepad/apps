
    use super::*;

    const TOL: f64 = 1e-6;

    fn on_circle(centre: Vec2, radius: f64, degrees: &[f64]) -> Vec<Vec2> {
        degrees
            .iter()
            .map(|d| centre + Vec2::from_angle(d.to_radians()) * radius)
            .collect()
    }

    #[test]
    fn open_arc_radii_follow_the_view_and_exclude_full_or_edge_on_rims() {
        let plane = Plane {
            origin: Vec3::ZERO,
            x: Vec3::X,
            y: Vec3::Y,
        };
        let read =
            |axis, angle, view: &Plane| projected_arc_radii(axis, angle, 5.0, view, 1e-9, 1e-6);
        let half = std::f64::consts::PI;
        let axis = Vec3::new(4.0, 0.0, 3.0);
        let [rx, ry] = read(axis, half, &plane).unwrap();
        assert!((rx - 3.0).abs() < 1e-12 && (ry - 5.0).abs() < 1e-12);
        let turned = Plane {
            x: Vec3::Y,
            y: -Vec3::X,
            ..plane
        };
        assert_eq!(read(-axis, half, &turned), Some([ry, rx]));
        assert_eq!(read(Vec3::Z, half, &plane), Some([5.0; 2]));
        assert_eq!(read(Vec3::X, half, &plane), None);
        assert_eq!(read(Vec3::new(1.0, 0.0, 5e-7), half, &plane), None);
        assert!(read(Vec3::new(1.0, 0.0, 2e-6), half, &plane).is_some());
        assert_eq!(read(axis, std::f64::consts::TAU, &plane), None);
        assert_eq!(read(axis, 1e-10, &plane), None);
    }

    #[test]
    fn projected_cross_extends_each_arm_from_its_own_rim() {
        let ends = centre_cross_ends(Vec2::ZERO, [3.0, 5.0], [1.0, 2.0, 3.0, 4.0], 0.0);
        assert_eq!(
            ends,
            Some([
                [Vec2::new(-6.0, 0.0), Vec2::new(4.0, 0.0)],
                [Vec2::new(0.0, -9.0), Vec2::new(0.0, 7.0)],
            ])
        );
    }

    /// The left of a line is positive, its right negative, and a point on it is nothing.
    #[test]
    fn off_line_is_signed_by_side() {
        let (a, along) = (Vec2::new(1.0, 1.0), Vec2::new(1.0, 0.0));
        assert_eq!(off_line(a, along, Vec2::new(5.0, 3.0)), 2.0);
        assert_eq!(off_line(a, along, Vec2::new(-5.0, -2.0)), -3.0);
        assert_eq!(off_line(a, along, Vec2::new(9.0, 1.0)), 0.0);
    }

    /// A square of four: the first, the opposite one, then the one farthest from the line between
    /// them (of two as far, the last listed, as `max_by` keeps).
    #[test]
    fn the_three_spread_farthest_are_chosen() {
        let mut square = on_circle(Vec2::ZERO, 25.0, &[0.0, 90.0, 180.0, 270.0]);
        assert_eq!(spread_three(&square, TOL), Some([0, 2, 3]));
        square[1] += Vec2::new(0.0, 0.1);
        assert_eq!(
            spread_three(&square, TOL),
            Some([0, 2, 1]),
            "the one moved farther out"
        );
        let fan = on_circle(Vec2::new(40.0, -12.5), 25.0, &[0.0, 5.0, 10.0]);
        assert_eq!(spread_three(&fan, TOL), Some([0, 2, 1]));
    }

    /// Points on one line, or all on one point, or none, have no three to make a circle.
    #[test]
    fn points_on_one_line_or_one_point_have_no_three() {
        let line = [
            Vec2::new(0.0, 0.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(20.0, TOL / 2.0),
            Vec2::new(30.0, 0.0),
        ];
        assert_eq!(spread_three(&line, TOL), None);
        assert_eq!(spread_three(&[Vec2::new(3.0, 4.0); 3], TOL), None);
        assert_eq!(spread_three(&[], TOL), None);
        let bent = [
            Vec2::new(0.0, 0.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(20.0, 2.0 * TOL),
            Vec2::new(30.0, 0.0),
        ];
        assert_eq!(
            spread_three(&bent, TOL),
            Some([0, 3, 2]),
            "just past the tolerance"
        );
    }

    /// The ends of points on one line are found whatever order they come in, a middle point
    /// first included; one point is both ends, and no points have none.
    #[test]
    fn the_ends_of_points_on_one_line_are_found() {
        let line = [
            Vec2::new(20.0, 10.0),
            Vec2::new(40.0, 20.0),
            Vec2::new(0.0, 0.0),
            Vec2::new(30.0, 15.0),
        ];
        assert_eq!(
            line_ends(&line),
            Some([2, 1]),
            "a middle point listed first"
        );
        assert_eq!(line_ends(&line[1..]), Some([1, 0]));
        assert_eq!(line_ends(&[Vec2::new(3.0, 4.0)]), Some([0, 0]));
        assert_eq!(line_ends(&[]), None);
    }

    /// Each point is checked; the first one off is named with how far off it is, and the boundary
    /// (exactly `tol` off) is on.
    #[test]
    fn the_first_point_off_the_circle_is_named() {
        let mut points = on_circle(Vec2::ZERO, 25.0, &[0.0, 90.0, 180.0, 270.0]);
        assert_eq!(first_off_circle(&points, Vec2::ZERO, 25.0, TOL), None);
        points[3] = Vec2::new(0.0, -25.5);
        points[2] = Vec2::new(-25.25, 0.0);
        assert_eq!(
            first_off_circle(&points, Vec2::ZERO, 25.0, TOL),
            Some((2, 0.25))
        );
        assert_eq!(
            first_off_circle(&[Vec2::new(26.0, 0.0)], Vec2::ZERO, 25.0, 1.0),
            None,
            "exactly tol off is on"
        );
    }

    /// Nothing hostile passes: a point, centre, radius or tolerance that isn't finite is off, and a
    /// point that isn't finite has no three.
    #[test]
    fn hostile_values_are_never_on_a_circle() {
        let points = on_circle(Vec2::ZERO, 25.0, &[0.0, 120.0, 240.0]);
        for bad in [f64::NAN, f64::INFINITY, -f64::INFINITY] {
            for i in 0..points.len() {
                let mut moved = points.clone();
                moved[i] = Vec2::new(bad, moved[i].y);
                assert!(
                    first_off_circle(&moved, Vec2::ZERO, 25.0, TOL).is_some(),
                    "{bad} at {i}"
                );
            }
            assert!(
                first_off_circle(&points, Vec2::new(bad, 0.0), 25.0, TOL).is_some(),
                "centre {bad}"
            );
            assert!(
                first_off_circle(&points, Vec2::ZERO, bad, TOL).is_some(),
                "radius {bad}"
            );
            let mut first = points.clone();
            first[1] = Vec2::new(bad, 0.0);
            assert_eq!(
                spread_three(&[points[0], first[1], points[2]], TOL),
                None,
                "far point {bad}"
            );
        }
        assert!(
            first_off_circle(&points, Vec2::ZERO, 25.0, f64::NAN).is_some(),
            "a NaN tolerance accepts nothing"
        );
        assert!(
            spread_three(&points, f64::NAN).is_some(),
            "a NaN tolerance never calls points a line"
        );
    }

    /// The radial line runs through the point along the radius, `half` each way, and its angle is
    /// the point's about the centre; a point on the centre, or not finite, has none.
    #[test]
    fn a_radial_line_runs_straight_out_through_its_point() {
        let centre = Vec2::new(10.0, 5.0);
        let ([a, b], angle) = radial_through(centre, Vec2::new(10.0, 25.0), 3.0).unwrap();
        assert!(
            a.dist(Vec2::new(10.0, 22.0)) < 1e-12 && b.dist(Vec2::new(10.0, 28.0)) < 1e-12,
            "{a:?} {b:?}"
        );
        assert!((angle - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
        let ([a, b], angle) = radial_through(centre, Vec2::new(7.0, 1.0), 2.5).unwrap();
        assert!(
            a.dist(Vec2::new(8.5, 3.0)) < 1e-12 && b.dist(Vec2::new(5.5, -1.0)) < 1e-12,
            "{a:?} {b:?}"
        );
        assert!((angle - crate::det::atan2(-4.0, -3.0)).abs() < 1e-12);
        assert_eq!(radial_through(centre, centre, 1.0), None);
        for bad in [f64::NAN, f64::INFINITY] {
            assert_eq!(radial_through(centre, Vec2::new(bad, 0.0), 1.0), None);
            assert_eq!(radial_through(Vec2::new(bad, 0.0), Vec2::ZERO, 1.0), None);
            assert_eq!(radial_through(centre, Vec2::ZERO, bad), None);
        }
    }

    /// A dragged end follows the pointer only along its own stroke: across it, nowhere; back
    /// towards the far end, negative. It moves along the stroke by what it is given. A stroke
    /// with no length, or a value that isn't finite, gives neither.
    #[test]
    fn an_end_moves_only_along_its_own_stroke() {
        // A stroke 5 long, its way (0.6, 0.8).
        let (from, end) = (Vec2::new(1.0, 1.0), Vec2::new(4.0, 5.0));
        assert!((along(from, end, Vec2::new(3.0, 4.0)).unwrap() - 5.0).abs() < 1e-12);
        assert!(
            along(from, end, Vec2::new(4.0, -3.0)).unwrap().abs() < 1e-12,
            "across"
        );
        assert!(
            (along(from, end, Vec2::new(-0.6, -0.8)).unwrap() + 1.0).abs() < 1e-12,
            "back"
        );
        let moved = moved_along(from, end, 10.0).unwrap();
        assert!(moved.dist(Vec2::new(10.0, 13.0)) < 1e-12, "{moved:?}");
        let back = moved_along(from, end, -5.0).unwrap();
        assert!(back.dist(from) < 1e-12, "{back:?}");
        assert_eq!(along(from, from, Vec2::new(1.0, 0.0)), None);
        assert_eq!(moved_along(from, from, 1.0), None);
        for bad in [f64::NAN, f64::INFINITY] {
            assert_eq!(along(from, end, Vec2::new(bad, 0.0)), None);
            assert_eq!(along(Vec2::new(bad, 0.0), end, Vec2::ZERO), None);
            assert_eq!(moved_along(from, end, bad), None);
            assert_eq!(moved_along(from, Vec2::new(0.0, bad), 1.0), None);
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
