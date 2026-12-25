
    use super::{across, ball_at_cylinder, common_radius, rolls_outside, CentreCircle};
    use crate::blend::fillet_exact::{BlendQuadric, QuadricKind};
    use crate::math::{det, Point3, Vec3};

    const TOL: f64 = 1e-6;

    /// The centres 3 from the z axis, from (3, 0, 0) on towards +y.
    fn circle() -> CentreCircle {
        CentreCircle {
            origin: Point3::ZERO,
            axis: Vec3::new(0.0, 0.0, 1.0),
            major: 3.0,
            start: Point3::new(3.0, 0.0, 0.0),
            along_wall: Vec3::new(0.0, -1.0, 0.0),
        }
    }

    fn cylinder(point: Point3, dir: Vec3, radius: f64) -> BlendQuadric {
        BlendQuadric {
            kind: QuadricKind::Cylinder,
            point,
            dir: dir.unitize().unwrap(),
            radius,
            ..BlendQuadric::default()
        }
    }

    #[test]
    fn the_ball_stops_where_it_first_touches_an_upright_cylinder() {
        // 6 from the axis through (0, 8): 9 + 64 - 16 y = 36, met at x > 0 before x < 0
        let h = cylinder(Point3::new(0.0, 8.0, 0.0), Vec3::new(0.0, 0.0, 1.0), 5.0);
        let (c, n) = ball_at_cylinder(&circle(), &h, true, 1.0, TOL, TOL).unwrap();
        let y = 37.0 / 16.0;
        let want = Point3::new((9.0_f64 - y * y).sqrt(), y, 0.0);
        assert!(c.distance(want) < 1e-12, "{c:?}");
        // the ball rolls outside: the cylinder's normal out of the material is to its axis
        let to_axis = (h.point - c).unitize().unwrap();
        assert!((n - to_axis).length() < 1e-12, "{n:?}");
    }

    #[test]
    fn the_ball_stops_at_the_first_touch_of_cylinders_in_any_direction() {
        let mut met = 0;
        for (point, dir, radius, outside) in [
            ([0.0, 8.0, 0.0], [0.0, 0.3, 1.0], 5.0, true),
            ([0.0, 8.0, 0.0], [1.0, 0.0, 0.2], 5.0, true),
            ([0.0, 5.0, 4.0], [1.0, 0.0, 0.0], 3.6, true),
            ([-1.0, 4.0, 1.0], [1.0, -0.4, 0.7], 1.5, true),
            ([1.0, -1.0, 0.0], [0.1, 0.0, 1.0], 4.0, false),
            ([2.0, -50.0, 0.0], [0.3, 0.0, 1.0], 53.0, false),
            // hardly wider than the ball, which is as good as in place at the start
            ([2.9, 0.0, 0.0], [0.0, 0.2, 1.0], 1.25, false),
            ([3.0, 0.005, 0.0], [0.0, 0.2, 1.0], 1.01, false),
        ] {
            let at = |p: [f64; 3]| Vec3::new(p[0], p[1], p[2]);
            let h = cylinder(at(point), at(dir), radius);
            let (c, n) = ball_at_cylinder(&circle(), &h, outside, 1.0, TOL, TOL)
                .unwrap_or_else(|| panic!("no ball at {point:?} along {dir:?}"));
            // on the circle, and its contact on the cylinder
            assert!(c.z.abs() < 1e-12 && (c.length() - 3.0).abs() < 1e-12);
            let contact = across(c + n - h.point, h.dir).length();
            assert!(
                (contact - radius).abs() < 1e-11,
                "{contact}, {radius} wanted"
            );
            // clear of the cylinder all the way there
            let turn = det::atan2(c.y, c.x);
            assert!(turn > 0.0);
            for i in 0..999 {
                let (sin, cos) = det::sin_cos(turn * f64::from(i) / 1000.0);
                let p = Point3::new(3.0 * cos, 3.0 * sin, 0.0);
                let gap = across(p - h.point, h.dir).length();
                let clear = if outside {
                    gap > radius + 1.0
                } else {
                    gap < radius - 1.0
                };
                assert!(clear, "touched at {i} of 1000 of the way");
            }
            met += 1;
        }
        assert_eq!(met, 8);
    }

    #[test]
    fn the_ball_stops_just_short_of_half_a_turn() {
        // the cylinder's offset passes `short` beyond the circle's far point (-3, 0): from
        // there the distance to its axis grows by 3 / sqrt(26) per radian back along the circle
        let slope = 3.0 / 26.0_f64.sqrt();
        for short in [1e-3, 1e-5, 1e-7, 1e-9] {
            let radius = 26.0_f64.sqrt() + short - 1.0;
            let h = cylinder(
                Point3::new(-8.0, -1.0, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
                radius,
            );
            let (c, _) = ball_at_cylinder(&circle(), &h, true, 1.0, TOL, TOL)
                .unwrap_or_else(|| panic!("no ball {short} short"));
            assert!((c.distance(h.point) - radius - 1.0).abs() < 1e-12);
            let back = det::atan2(c.y, -c.x);
            assert!((back * slope / short - 1.0).abs() < 1e-2, "{back}");
        }
    }

    #[test]
    fn the_ball_stops_at_the_first_of_two_touches_the_other_at_half_a_turn() {
        // the centres' distance d from (-3, 8): d^2 = 82 + 18 cos t - 48 sin t, 8 at the far
        // point t = pi, where it grows, and first at tan(t / 2) = 3 / 8
        let first = Point3::new(165.0 / 73.0, 144.0 / 73.0, 0.0);
        for more in [0.0, 1e-4, 1e-7, 1e-10, 1e-13, -1e-4, -1e-7, -1e-10, -1e-13] {
            let h = cylinder(
                Point3::new(-3.0, 8.0, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
                7.0 + more,
            );
            let (c, _) = ball_at_cylinder(&circle(), &h, true, 1.0, TOL, TOL)
                .unwrap_or_else(|| panic!("no ball at {more}"));
            let off = c.distance(first);
            assert!(off < 2.0 * more.abs() + 1e-12, "{more}: {off} off");
        }
    }

    #[test]
    fn no_ball_where_the_centres_miss_graze_or_start_at_the_cylinder() {
        let up = Vec3::new(0.0, 0.0, 1.0);
        let none = |y: f64, x: f64, radius: f64, outside: bool| {
            let h = cylinder(Point3::new(x, y, 0.0), up, radius);
            ball_at_cylinder(&circle(), &h, outside, 1.0, TOL, 1e-3).is_none()
        };
        assert!(none(10.0, 0.0, 5.0, true), "missed by 1");
        assert!(none(9.0, 0.0, 5.0, true), "grazed");
        assert!(none(0.0, 10.0, 6.0, true), "touched at the start");
        assert!(none(0.0, 5.0, 3.0, true), "through it at the start");
        assert!(none(-8.0, 0.0, 5.0, true), "on the wall's side only");
        assert!(
            none(0.0, 3.0, 0.9, false),
            "within one narrower than the ball"
        );
    }

    #[test]
    fn a_ball_within_a_cylinder_thinner_than_half_its_radius_is_not_outside_it() {
        let h = |radius| cylinder(Point3::ZERO, Vec3::new(0.0, 0.0, 1.0), radius);
        for radius in [0.4, 1.0, 1.5, 4.0] {
            let within = Point3::new((radius - 1.0_f64).abs(), 0.0, 7.0);
            assert!(!rolls_outside(&h(radius), within, 1.0), "{radius}");
            let beyond = Point3::new(radius + 1.0, 0.0, 7.0);
            assert!(rolls_outside(&h(radius), beyond, 1.0), "{radius}");
        }
    }

    #[test]
    fn rounds_each_within_tolerance_of_the_first_share_a_radius() {
        let got = common_radius(&[(2.0, 1e-3), (2.0005, 1e-3), (1.9995, 1e-3)]);
        assert_eq!(got, Some((2.0, 1e-3)));
    }

    #[test]
    fn a_chain_of_near_radii_that_drifts_past_the_tolerance_is_not_one_radius() {
        // adjacent radii differ by 0.8 tol, the first and last by 1.6 tol
        assert_eq!(
            common_radius(&[(2.0, 1e-3), (2.0008, 1e-3), (2.0016, 1e-3)]),
            None
        );
    }

    #[test]
    fn the_least_tolerance_decides() {
        assert_eq!(
            common_radius(&[(2.0, 1e-3), (2.0005, 1e-4), (2.0, 1e-3)]),
            None
        );
        assert_eq!(common_radius(&[(2.0, 1e-3), (f64::NAN, 1e-3)]), None);
        assert_eq!(common_radius(&[]), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
