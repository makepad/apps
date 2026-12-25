
    use super::*;

    #[test]
    fn line_plane_point_is_the_point_on_both_inputs() {
        let origin = Vec3::new(4.0, 5.0, 7.0);
        let plane = Vec3::new(0.0, 0.0, 3.0);
        let direction = Vec3::new(1.0, 0.0, -2.0);
        assert_eq!(
            line_plane_point(origin, direction, plane, Vec3::X, Vec3::Y),
            Some(Vec3::new(6.0, 5.0, 3.0))
        );
        assert_eq!(
            line_plane_point(origin, Vec3::X, plane, Vec3::X, Vec3::Y),
            None
        );
    }

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    /// The ellipse `centre + 3 cos u * x + 2 sin u * y` in a tilted plane, for the
    /// line/ellipse touch tests: its centre, axes and radii.
    fn tilted_ellipse() -> (Point3, Vec3, Vec3, [f64; 2]) {
        let x = v(1.0, 1.0, 0.0).unitize_or_z();
        let y = v(-1.0, 1.0, 1.0).unitize_or_z();
        let y = (y - x * y.dot(x)).unitize_or_z();
        (v(10.0, -4.0, 2.5), x, y, [3.0, 2.0])
    }

    /// The point of the tilted ellipse at angle `u` and its unit tangent there.
    fn ellipse_at(u: f64) -> (Point3, Vec3) {
        let (c, x, y, [a, b]) = tilted_ellipse();
        let p = c + a * det::cos(u) * x + b * det::sin(u) * y;
        let t = (-a * det::sin(u) * x + b * det::cos(u) * y).unitize_or_z();
        (p, t)
    }

    /// Where the line from `p` along `dir` touches the tilted ellipse, if it does.
    fn ellipse_touch(p: Point3, dir: Vec3, contact: f64) -> Option<Point3> {
        let (c, x, y, r) = tilted_ellipse();
        line_coplanar_ellipse_touch(p, dir, c, x, y, r, contact)
            .unwrap()
            .map(|t| p + t * dir)
    }

    /// Not upstream (#18828): the line/ellipse touch rule. A tangent touches at its tangent
    /// point whatever its direction and wherever it starts; a line a hair inside a tangent
    /// touches at the drop of the tangent point only within the contact tolerance; a line
    /// outside the ellipse comes nearest it at the drop of the support point; a line
    /// through the centre and a chord between two well-separated points cut through it.
    #[test]
    fn a_line_touches_an_ellipse_only_within_the_contact_tolerance_of_tangent() {
        let (c, x, y, _) = tilted_ellipse();
        for u in [0.0, 0.5 * PI, 0.7, 2.0, 4.1] {
            let (p, t) = ellipse_at(u);
            for (start, dir) in [(p - 0.8 * t, t), (p + 1.3 * t, -2.0 * t)] {
                // (a tangent's rounding can put it a hair inside: the boolean's contact
                // tolerance takes it, as for a circle)
                let touch = ellipse_touch(start, dir, 1e-5).expect("a tangent touches");
                assert!(touch.distance(p) < 1e-12, "u {u}: {touch:?} vs {p:?}");
                // and with no contact tolerance its rounding alone does not make it a cut
                let touch = ellipse_touch(start, dir, 0.0).expect("a tangent touches");
                assert!(touch.distance(p) < 1e-12, "u {u}: {touch:?} vs {p:?}");
            }
        }
        // 1e-6 inside the tangent at u = 0.7: a touch within a contact tolerance of 1e-5,
        // at the tangent point's drop; a cut with none, or with a contact tolerance of 1e-7
        let (p, t) = ellipse_at(0.7);
        let inward = (c - p - t * (c - p).dot(t)).unitize_or_z();
        let inside = p + 1e-6 * inward;
        let touch = ellipse_touch(inside - t, t, 1e-5).expect("within the contact tolerance");
        assert!(touch.distance(inside) < 1e-9, "{touch:?}");
        assert!(ellipse_touch(inside - t, t, 0.0).is_none());
        assert!(ellipse_touch(inside - t, t, 1e-7).is_none());
        // 1e-3 outside the tangent at u = 2.0: nearest at the tangent point's drop
        let (p, t) = ellipse_at(2.0);
        let outward = (p - c - t * (p - c).dot(t)).unitize_or_z();
        let near = ellipse_touch(p + 1e-3 * outward, t, 0.0).expect("outside");
        assert!(near.distance(p + 1e-3 * outward) < 1e-12);
        // through the centre, and a chord between u = 0.3 and u = 2.6, cut through it
        for dir in [x, y, x + y] {
            assert!(ellipse_touch(c + 0.25 * dir, dir, 1e-5).is_none());
        }
        let (p0, _) = ellipse_at(0.3);
        let (p1, _) = ellipse_at(2.6);
        assert!(ellipse_touch(p0, p1 - p0, 1e-5).is_none());
        // a tiny ellipse within the contact tolerance of the line all round is cut, as a
        // circle is
        let tiny = line_coplanar_ellipse_touch(
            v(-1.0, 0.0, 0.0),
            Vec3::X,
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            [3e-6, 2e-6],
            1e-5,
        )
        .unwrap();
        assert!(tiny.is_none());
        // an ellipse with one radius zero is a segment: along the line's direction it has
        // no extent across the line and no support point to touch at
        let flat = |radii| {
            line_coplanar_ellipse_touch(
                v(0.0, 1.0, 0.0),
                Vec3::X,
                Point3::ZERO,
                Vec3::X,
                Vec3::Y,
                radii,
                1e-5,
            )
            .unwrap()
        };
        assert!(flat([2.0, 0.0]).is_none());
        assert!(flat([0.0, 0.0]).is_none());
        // and a line with no direction in the ellipse's plane is refused, as for a circle
        let along_normal = line_coplanar_ellipse_touch(
            p,
            Vec3::Z,
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            [3.0, 2.0],
            0.0,
        );
        assert!(along_normal.is_err());
    }

    /// Not upstream (#18828): an ellipse whose radii differ by 1e-9 touches a line exactly
    /// where the circle rule says the circle of the same radius does, and at the same point.
    #[test]
    fn a_near_circle_ellipse_touches_where_its_circle_does() {
        let (c, r) = (v(1.0, 2.0, 3.0), 5.0);
        for (p, dir, contact) in [
            (v(-10.0, 7.0, 3.0), Vec3::X, 0.0),
            (v(-10.0, 7.0 - 1e-6, 3.0), Vec3::X, 1e-5),
            (v(-10.0, 7.0 - 1e-6, 3.0), Vec3::X, 0.0),
            (v(-10.0, 7.2, 3.0), Vec3::X, 1e-5),
            (v(-10.0, 3.5, 3.0), v(1.0, 0.1, 0.0), 1e-5),
        ] {
            let circle =
                line_coplanar_circle_intersect_distinct(p, dir, c, Vec3::Z, r, 0.0, 0.0, contact)
                    .unwrap();
            let ellipse =
                line_coplanar_ellipse_touch(p, dir, c, Vec3::X, Vec3::Y, [r + 1e-9, r], contact)
                    .unwrap();
            match (circle.as_slice(), ellipse) {
                ([t], Some(e)) => assert!(((t - e) * dir.length()).abs() < 1e-6, "{p:?}"),
                // (the circle rule with no band finds no point for a miss; the touch rule
                // names where the line comes nearest)
                ([], Some(_)) => assert!(p.y > 7.0, "{p:?}"),
                ([_, _], None) => {}
                (cs, e) => panic!("{p:?}: circle {cs:?}, ellipse {e:?}"),
            }
        }
    }

    #[test]
    fn polygon_area_unit_square() {
        let pts = [v(0., 0., 0.), v(1., 0., 0.), v(1., 1., 0.), v(0., 1., 0.)];
        assert_eq!(polygon_area(&pts, Vec3::Z).unwrap(), 1.0);
        assert_eq!(polygon_area(&pts, -Vec3::Z).unwrap(), -1.0);
        assert!(polygon_area(&[], Vec3::Z).is_err());
    }

    /// Regression for #31749: a tiny polygon far from the origin (`r = 0.0002` at
    /// `(100_000, -200_000, 50_000)`) must preserve its exact signed area and orientation
    /// without cancellation from world-origin cross products.
    #[test]
    fn polygon_area_tiny_loop_far_from_origin() {
        let n_sides = 24usize;
        let r = 0.0002_f64;
        let center = v(100_000.0, -200_000.0, 50_000.0);
        let pts: Vec<Point3> = (0..n_sides)
            .map(|i| {
                let a = 2.0 * PI * (i as f64) / (n_sides as f64);
                center + v(r * det::cos(a), r * det::sin(a), 0.0)
            })
            .collect();
        let want = 0.5 * (n_sides as f64) * r * r * det::sin(2.0 * PI / (n_sides as f64));
        let pos = polygon_area(&pts, Vec3::Z).unwrap();
        let neg = polygon_area(&pts, -Vec3::Z).unwrap();
        assert!(
            pos > 0.0 && (pos - want).abs() < 1e-6 * want,
            "pos={pos:.12e}, want={want:.12e}"
        );
        assert!(
            neg < 0.0 && (neg + want).abs() < 1e-6 * want,
            "neg={neg:.12e}, want={want:.12e}"
        );
    }

    #[test]
    fn triangle_measures() {
        let a2 = triangle_area_squared(v(0., 0., 0.), v(2., 0., 0.), v(0., 2., 0.));
        assert_eq!(a2, 4.0);
        let (along, h) = triangle_decomposition(2.0, 5.0f64.sqrt(), 5.0f64.sqrt()).unwrap();
        assert!((along - 1.0).abs() < 1e-12 && (h - 2.0).abs() < 1e-12);
        assert!(triangle_decomposition(0.0, 1.0, 1.0).is_err());
        assert!(triangle_decomposition(4.0, 1.0, 1.0).is_err());
    }

    #[test]
    fn line_helpers() {
        let (d, t) = line_point_distance(Vec3::ZERO, v(2., 0., 0.), v(1., 1., 0.));
        assert_eq!((d, t), (1.0, 0.5));
        let (d, t) = line_point_distance(Vec3::ZERO, Vec3::ZERO, v(0., 3., 4.));
        assert_eq!((d, t), (5.0, 0.0));
        let (t1, t2) =
            line_line_closest_point(Vec3::ZERO, Vec3::X, v(0., 0., 1.), Vec3::Y).unwrap();
        assert!(t1.abs() < 1e-15 && t2.abs() < 1e-15);
        assert!(line_line_closest_point(Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::X).is_err());
        assert_eq!(
            line_plane_intersect(Vec3::ZERO, Vec3::Z, v(0., 0., 3.), Vec3::Z).unwrap(),
            3.0
        );
        assert!(matches!(
            line_plane_intersect(Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, Vec3::Z),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            line_plane_intersect(Vec3::ZERO, Vec3::X, Vec3::ZERO, Vec3::Z),
            Err(e) if e.upstream_status() == Some(1001)
        ));
        let (t, u, w) =
            line_plane_intersect_uv(v(1., 2., 5.), -Vec3::Z, Vec3::ZERO, Vec3::X, Vec3::Y).unwrap();
        assert_eq!((t, u, w), (5.0, 1.0, 2.0));
        let (d, p) = segment_point_distance(Vec3::ZERO, Vec3::X, v(2., 1., 0.));
        assert_eq!(p, 1.0);
        assert!((d - 2f64.sqrt()).abs() < 1e-15);
        let (a, p) = segment_point_angle_deg_to_perp(Vec3::ZERO, Vec3::X, v(0.5, 1., 0.));
        assert_eq!((a, p), (0.0, 0.5));
        let (a, p) = segment_point_angle_deg_to_perp(Vec3::ZERO, Vec3::X, v(2., 1., 0.));
        assert_eq!(p, 1.0);
        assert!((a - 45.0).abs() < 1e-12);
    }

    #[test]
    fn circles() {
        let c = circle_center_from_3_points(
            Point2::new(1., 0.),
            Point2::new(0., 1.),
            Point2::new(-1., 0.),
        )
        .unwrap();
        assert!(c.x.abs() < 1e-15 && c.y.abs() < 1e-15);
        assert!(matches!(
            circle_center_from_3_points(
                Point2::new(1., 0.),
                Point2::new(1., 0.),
                Point2::new(2., 0.)
            ),
            Err(e) if e.upstream_status() == Some(0)
        ));
        let c =
            circle_from_3_points(v(1., 0., 0.), v(0., 1., 0.), v(-1., 0., 0.), 3, false).unwrap();
        assert!((c.radius - 1.0).abs() < 1e-15);
        assert!((c.domain.max() - 180.0).abs() < 1e-9);
        assert!(
            circle_from_3_points(v(1., 0., 0.), v(0., 1., 0.), v(-1., 0., 0.), 4, false).is_err()
        );
        assert!(
            circle_from_3_points(v(0., 0., 0.), v(1., 0., 0.), v(2., 0., 0.), 3, false).is_err()
        );

        let hits =
            line_coplanar_circle_intersect(v(-5., 0., 1.), Vec3::X, Vec3::ZERO, Vec3::Z, 1.0, 1e-6)
                .unwrap();
        assert_eq!(hits, vec![4.0, 6.0]);
        let r =
            circle_coplanar_circle_intersect(Vec3::Z, Vec3::ZERO, 1.0, v(2., 0., 0.), 1.0, 1e-6)
                .unwrap();
        assert_eq!(r, CircleCircle::Tangent(v(1., 0., 0.)));
        let r = circle_coplanar_circle_intersect(Vec3::Z, Vec3::ZERO, 1.0, Vec3::ZERO, 1.0, 1e-6)
            .unwrap();
        assert_eq!(r.count(), 3);
        let r =
            circle_coplanar_circle_intersect(Vec3::Z, Vec3::ZERO, 1.0, v(1., 0., 0.), 1.0, 1e-6)
                .unwrap();
        assert_eq!(r.count(), 2);
    }

    /// WR-787: two circles overlapping past touching by δ below the contact tolerance touch
    /// midway between their nearest points, as circles that far apart do, also where δ is
    /// beyond the near-miss band: from outside (radii 2.5, and 2 and 3 about centres far
    /// from the origin, circle 2 a hair off circle 1's plane) and one inside the other
    /// (radii 3 and 1, either way round). Without a contact tolerance (upstream's) and past
    /// it they cross at two points `2√(2δ r1 r2 / (r1 ± r2))` apart.
    #[test]
    fn circles_overlapping_below_the_contact_tolerance_touch() {
        let far = v(1e3, -2e3, 50.0);
        let in_contact = |c1: Vec3, r1: f64, c2: Vec3, r2: f64| {
            circle_coplanar_circle_intersect_in_contact(Vec3::Z, c1, r1, c2, r2, 1e-5, 2e-5)
                .unwrap()
        };
        let touch = |r: CircleCircle, want: Vec3| match r {
            CircleCircle::Tangent(p) => assert!(p.distance(want) < 1e-12, "{p:?}, want {want:?}"),
            other => panic!("{other:?}, want a tangent point at {want:?}"),
        };
        for delta in [1e-9, 1.5e-5] {
            touch(
                in_contact(Vec3::ZERO, 2.5, v(5.0 - delta, 0., 0.), 2.5),
                v(2.5 - delta / 2.0, 0., 0.),
            );
            touch(
                in_contact(far, 2.0, far + v(0., 5.0 - delta, 0.), 3.0),
                far + v(0., 2.0 - delta / 2.0, 0.),
            );
            touch(
                in_contact(Vec3::ZERO, 2.5, v(5.0 - delta, 0., 1e-3), 2.5),
                v(2.5 - delta / 2.0, 0., 0.5e-3),
            );
            touch(
                in_contact(Vec3::ZERO, 3.0, v(2.0 + delta, 0., 0.), 1.0),
                v(3.0 + delta / 2.0, 0., 0.),
            );
            touch(
                in_contact(v(2.0 + delta, 0., 0.), 1.0, Vec3::ZERO, 3.0),
                v(3.0 + delta / 2.0, 0., 0.),
            );
        }
        // nested circles within the contact tolerance all round (equal radii, centres 7e-6
        // apart) keep their two crossings, on either side of the line of centres
        let hit = circle_coplanar_circle_intersect_in_contact(
            Vec3::Z,
            Vec3::ZERO,
            2.5,
            v(7e-6, 0., 0.),
            2.5,
            5e-6,
            1e-5,
        )
        .unwrap();
        let CircleCircle::Crossing(p, q) = hit else {
            panic!("nearly coincident: two crossings expected, {hit:?}");
        };
        assert!(
            (p.y + q.y).abs() < 1e-9 && (p.y.abs() - 2.5).abs() < 1e-6,
            "{p:?} {q:?}"
        );
        // without a contact tolerance, an overlap from outside below upstream's zero (2e-12
        // at radius 1) touches midway on the outside, not a radius off towards circle 1
        touch(
            circle_coplanar_circle_intersect(
                Vec3::Z,
                Vec3::ZERO,
                1.0,
                v(2.0 - 2e-12, 0., 0.),
                1.0,
                1e-6,
            )
            .unwrap(),
            v(1.0 - 1e-12, 0., 0.),
        );
        // without a contact tolerance (δ = 1e-9, within the band) and past it (δ = 1e-4):
        // two crossings, 2√(2δ r1 r2 / (r1 + r2)) apart from outside and
        // 2√(2δ r1 r2 / (r1 − r2)) inside, to first order in δ
        for (delta, contact) in [(1e-9, 0.0), (1e-4, 2e-5)] {
            for (r1, c2, r2, denom) in [
                (2.5, v(5.0 - delta, 0., 0.), 2.5, 5.0),
                (3.0, v(2.0 + delta, 0., 0.), 1.0, 2.0),
            ] {
                let hit = circle_coplanar_circle_intersect_in_contact(
                    Vec3::Z,
                    Vec3::ZERO,
                    r1,
                    c2,
                    r2,
                    1e-5,
                    contact,
                )
                .unwrap();
                let CircleCircle::Crossing(p, q) = hit else {
                    panic!("{c2:?}, contact {contact}: two crossings expected, {hit:?}");
                };
                let want = 2.0 * (2.0 * delta * r1 * r2 / denom).sqrt();
                assert!(
                    (p.distance(q) - want).abs() < 1e-3 * want,
                    "{} vs {want}",
                    p.distance(q)
                );
            }
        }
    }

    /// A line 1.2e-5 inside a circle of radius 3e-4 crosses it twice, 1.66e-4 apart.
    /// With a near-miss band of 2e-4 (ten intersection tolerances, as the circle
    /// intersectors pass) the upstream merge made that one point mid-chord, 1.2e-5 off the
    /// circle; merged only when the midpoint is on the circle within the intersection
    /// tolerance 5e-6, both crossings stay.
    #[test]
    fn crossings_farther_apart_than_the_point_tolerance_stay_two() {
        let (r, d) = (3e-4, 3e-4 - 1.2e-5);
        let line = v(-1e-3, d, 0.0);
        let merged =
            line_coplanar_circle_intersect(line, Vec3::X, Vec3::ZERO, Vec3::Z, r, 2e-4).unwrap();
        assert_eq!(merged.len(), 1);
        assert!((merged[0] - 1e-3).abs() < 1e-15);
        let hits = line_coplanar_circle_intersect_distinct(
            line,
            Vec3::X,
            Vec3::ZERO,
            Vec3::Z,
            r,
            2e-4,
            5e-6,
            0.0,
        )
        .unwrap();
        assert_eq!(hits.len(), 2);
        for t in hits {
            let p = line + t * Vec3::X;
            assert!((p.length() - r).abs() < 1e-15, "{t}");
        }
    }

    /// A contact at the tolerance is one decision whichever copy of the circles a site has.
    /// A boss of radius 2.4 at x = 17.60001 on the flat top (z = 15) of a ball of radius 25
    /// cut at that height (stress corpus S0051) overhangs the rim, a circle of radius 20, by
    /// exactly the contact tolerance, 1e-5. The boolean meets that pair as the edges' own
    /// circles and as the faces' intersection curves, whose centres and radii differ by a
    /// few roundings: the overlap read 9.99999999962e-6 from one copy and 1.0000000000673e-5
    /// from another, so one site touched where another crossed. Every copy now touches,
    /// at the point midway, 5e-6 past the rim, and so does a line exactly the tolerance
    /// inside a circle; an overlap proved past the tolerance (by 1e-11) crosses at every
    /// copy, `2√(2δ r1 r2 / (r1 − r2))` = 0.0148 apart to first order.
    #[test]
    fn a_contact_at_the_tolerance_is_one_decision_at_every_copy() {
        let boss = (v(17.60001, 0.0, 15.0), 2.4);
        let copies = [
            (
                v(
                    -4.139_201_635_374_940_5e-14,
                    -1.024_462_510_578_263_2e-14,
                    14.999_999_999_999_964,
                ),
                20.000_000_000_000_004,
            ),
            (
                v(-1.065_814_103_640_150_3e-14, 0.0, 15.0),
                20.000_000_000_000_001,
            ),
            (v(0.0, 0.0, 15.0), 20.0),
        ];
        for (centre, radius) in copies {
            for (c1, r1, c2, r2) in [
                (centre, radius, boss.0, boss.1),
                (boss.0, boss.1, centre, radius),
            ] {
                let hit = circle_coplanar_circle_intersect_in_contact(
                    Vec3::Z,
                    c1,
                    r1,
                    c2,
                    r2,
                    1e-5,
                    1e-5,
                )
                .unwrap();
                let CircleCircle::Tangent(p) = hit else {
                    panic!("{c1:?} r {r1} and {c2:?} r {r2}: {hit:?}, want a touch");
                };
                assert!(p.distance(v(20.000_005, 0.0, 15.0)) < 1e-9, "{p:?}");
            }
        }
        let past = v(17.600_010_000_01, 0.0, 15.0);
        let hit = circle_coplanar_circle_intersect_in_contact(
            Vec3::Z,
            v(0.0, 0.0, 15.0),
            20.0,
            past,
            2.4,
            1e-5,
            1e-5,
        )
        .unwrap();
        let CircleCircle::Crossing(p, q) = hit else {
            panic!("an overlap past the tolerance crosses: {hit:?}");
        };
        let delta: f64 = 1.000_001e-5;
        let chord = 2.0 * (2.0 * delta * 20.0 * 2.4 / (20.0 - 2.4)).sqrt();
        // (to first order in δ)
        assert!((p.distance(q) - chord).abs() < 1e-4 * chord, "{p:?} {q:?}");
        // a line the tolerance inside a circle of radius 20 about (17.6, 3, 15)
        let hits = line_coplanar_circle_intersect_distinct(
            v(0.0, 3.0 + 20.0 - 1e-5, 15.0),
            Vec3::X,
            v(17.6, 3.0, 15.0),
            Vec3::Z,
            20.0,
            1e-4,
            1e-5,
            1e-5,
        )
        .unwrap();
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!((hits[0] - 17.6).abs() < 1e-9, "{hits:?}");
    }

    /// A line tangent to a circle of radius 3 up to rounding (1e-12 inside) has a
    /// numerical chord of 4.9e-6, more than a point tolerance of 1e-6, but its
    /// midpoint is on the circle: one tangent point, as upstream gives.
    #[test]
    fn line_tangent_up_to_rounding_stays_one_point() {
        let r = 3.0;
        let line = v(-10.0, r - 1e-12, 0.0);
        let hits = line_coplanar_circle_intersect_distinct(
            line,
            Vec3::X,
            Vec3::ZERO,
            Vec3::Z,
            r,
            1e-5,
            1e-6,
            0.0,
        )
        .unwrap();
        assert_eq!(hits.len(), 1);
        assert!((hits[0] - 10.0).abs() < 1e-12);
    }

    /// WR-787 for a line: a line δ inside a circle below the contact tolerance (1e-5) touches
    /// it at the chord's midpoint, also where the chord `2√(2rδ)` passes the band of 2e-4
    /// (radius 10.5667 and δ = 5.8e-10 as in #14599, and radius 500 about a centre far from
    /// the origin). Without a contact tolerance (upstream's) and past it the two crossings
    /// stay, and so do those of a circle the line stays within the contact tolerance of all
    /// round (radius 3e-6).
    #[test]
    fn lines_overlapping_a_circle_below_the_contact_tolerance_touch() {
        let far = v(1e3, -2e3, 50.0);
        let hits = |c: Vec3, r: f64, delta: f64, contact: f64| {
            let line = c + v(-2.0 * r, r - delta, 0.0);
            let t = line_coplanar_circle_intersect_distinct(
                line,
                Vec3::X,
                c,
                Vec3::Z,
                r,
                2e-4,
                2e-5,
                contact,
            )
            .unwrap();
            (t, line)
        };
        for (c, r) in [(Vec3::ZERO, 10.566_666_676_584_8), (far, 500.0)] {
            for delta in [5.8e-10, 9.9e-6] {
                let (t, line) = hits(c, r, delta, 1e-5);
                assert_eq!(t.len(), 1, "r {r}, δ {delta}: {t:?}");
                let p = line + t[0] * Vec3::X;
                assert!(p.distance(c + v(0.0, r - delta, 0.0)) < 1e-9, "{p:?}");
            }
            for (delta, contact) in [(5.8e-10, 0.0), (2e-5, 1e-5)] {
                let (t, line) = hits(c, r, delta, contact);
                let [t0, t1] = t[..] else {
                    panic!("r {r}, δ {delta}, contact {contact}: two crossings expected, {t:?}");
                };
                let want = 2.0 * (2.0 * r * delta).sqrt();
                assert!(
                    ((t1 - t0) - want).abs() < 1e-2 * want,
                    "{} vs {want}",
                    t1 - t0
                );
                for t in [t0, t1] {
                    let p = line + t * Vec3::X;
                    assert!((p.distance(c) - r).abs() < 1e-9, "{p:?}");
                }
            }
        }
        // a circle within the contact tolerance of the line all round, with a band below
        // its size
        let t = line_coplanar_circle_intersect_distinct(
            v(-1e-5, 1e-7, 0.0),
            Vec3::X,
            Vec3::ZERO,
            Vec3::Z,
            3e-6,
            1e-7,
            1e-8,
            1e-5,
        )
        .unwrap();
        assert_eq!(t.len(), 2, "{t:?}");
    }

    #[test]
    fn sphere_and_planes() {
        let r = line_intersect_sphere(v(-5., 0., 0.), Vec3::X, Vec3::ZERO, 1.0, 1e-6).unwrap();
        assert_eq!(r, LineSphere::Through(4.0, 6.0));
        let r = line_intersect_sphere(v(-5., 2., 0.), Vec3::X, Vec3::ZERO, 1.0, 1e-6).unwrap();
        assert_eq!(r, LineSphere::Miss);
        assert!(line_intersect_sphere(Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, 1.0, 1e-6).is_err());
        let p = intersect_three_planes(
            v(1., 0., 0.),
            Vec3::X,
            v(0., 2., 0.),
            Vec3::Y,
            v(0., 0., 3.),
            Vec3::Z,
        )
        .unwrap();
        assert_eq!(p, v(1., 2., 3.));
        assert!(intersect_three_planes(
            Vec3::ZERO,
            Vec3::X,
            Vec3::ZERO,
            Vec3::X,
            Vec3::ZERO,
            Vec3::Z
        )
        .is_err());
        assert_eq!(
            plane_point_distance(Vec3::ZERO, Vec3::Z, v(1., 1., -2.)).unwrap(),
            2.0
        );
        assert!(plane_point_distance(Vec3::ZERO, v(0., 0., 2.), Vec3::Z).is_err());
        assert_eq!(
            point_project_to_plane(v(1., 1., 5.), Vec3::ZERO, v(0., 0., 2.)),
            v(1., 1., 0.)
        );
        let a2p = Axis2Placement::new(v(1., 1., 1.), Vec3::X, Vec3::Y);
        let p = plane_evaluate_point(&a2p, Point2::new(2., 3.));
        assert_eq!(p, v(3., 4., 1.));
        assert_eq!(plane_drop_point(&a2p, p), Point2::new(2., 3.));
    }

    #[test]
    fn start_plane() {
        let a2p = Axis2Placement::new(Vec3::ZERO, Vec3::X, Vec3::Y);
        let sweep = Extent1d::from_min_max(0.0, 360.0);
        let r = transform_point_to_start_plane(v(0., 2., 1.), &a2p, &sweep, 1e-6, true).unwrap();
        assert_eq!(r.angles_deg.len(), 1);
        assert!((r.angles_deg[0] - 90.0).abs() < 1e-12);
        assert!((r.point - v(2., 0., 1.)).length() < 1e-12);
        let r = transform_point_to_start_plane(v(2., 0., 1.), &a2p, &sweep, 1e-6, true).unwrap();
        assert_eq!(r.angles_deg, vec![0.0, 360.0]);
        let r = transform_point_to_start_plane(v(0., 0., 1.), &a2p, &sweep, 1e-6, true).unwrap();
        assert_eq!(r.angles_deg, vec![0.0, 360.0]);
    }

    #[test]
    fn start_plane_keeps_near_seam_angles_inside_the_exact_sweep() {
        let a2p = Axis2Placement::new(Vec3::ZERO, Vec3::X, Vec3::Y);
        let sweep = Extent1d::from_min_max(90.0, 450.0);
        // (epsilon, 1, 0) is just clockwise from 90 degrees, so its
        // representative in [90, 450] is just below 450 degrees.
        let r =
            transform_point_to_start_plane(v(1e-8, 1., 0.), &a2p, &sweep, 1e-12, false).unwrap();
        assert!(r.inside);
        assert_eq!(r.angles_deg.len(), 1);
        assert!(r.angles_deg[0] > 449.9999 && r.angles_deg[0] < 450.0);
    }

    #[test]
    fn best_fit() {
        let r = best_fit_point_to_points(&[], 1e-6);
        assert_eq!(r.set_type, PointSetType::Void);
        let pts = [v(0., 0., 0.), v(1., 0., 0.), v(2., 0., 0.), v(3., 0., 0.)];
        let l = best_fit_line_to_points(&pts, 1e-6).unwrap();
        // WR-10: the line runs along the points (pinned v1.0.1 gave a perpendicular
        // direction and called them scattered).
        assert_eq!(l.set_type, PointSetType::Linear);
        assert!(l.line_vec.x.abs() > 1.0 - 1e-12);
        assert!(l.max_line_gap <= 1e-15);
        assert!(l.m.is_some());
        let pts = [v(0., 0., 0.), v(1., 0., 0.), v(0., 1., 0.)];
        let l = best_fit_line_to_points(&pts, 1e-6).unwrap();
        assert_eq!(l.set_type, PointSetType::Scattered);
    }

    #[test]
    fn small_matrices() {
        let m = [[2.0, 0.0, 0.0], [0.0, 4.0, 0.0], [0.0, 0.0, 8.0]];
        assert_eq!(copy_3x3(&m), m);
        assert_eq!(determinate_3x3(2., 0., 0., 0., 4., 0., 0., 0., 8.), 64.0);
        let inv = inverse_3x3(&m[0], &m[1], &m[2]).unwrap();
        assert_eq!(inv, [[0.5, 0.0, 0.0], [0.0, 0.25, 0.0], [0.0, 0.0, 0.125]]);
        assert!(inverse_3x3(&[1., 0., 0.], &[1., 0., 0.], &[0., 0., 1.]).is_err());
        let mut id4 = [[0.0; 4]; 4];
        for (i, row) in id4.iter_mut().enumerate() {
            row[i] = 2.0;
        }
        assert_eq!(determinate_4x4(&id4), 16.0);
        assert_eq!(copy_4x4(&id4), id4);
        assert_eq!(determinant_3_vectors(Vec3::X, Vec3::Y, Vec3::Z), 1.0);
        assert_eq!(
            vec_triple_product(&[1., 0., 0.], &[0., 1., 0.], &[0., 0., 1.]),
            1.0
        );
        assert_eq!(
            &*solve_quadratic_eqn(&[-1.0, 0.0, 1.0], 1e-12),
            &[1.0, -1.0]
        );
    }

    #[test]
    fn derivs() {
        // f(u, v) = (u, v, u*v): layout [u][v] with hu = hv = 1.
        let d = [Vec3::ZERO, Vec3::Y, Vec3::X, Vec3::Z];
        let r = directional_derivs(Vec2::new(3.0, 0.0), 1, 1, &d).unwrap();
        assert_eq!(r, vec![Vec3::ZERO, Vec3::X]);
        assert!(directional_derivs(Vec2::new(1.0, 0.0), 2, 2, &d).is_err());
        let mut vd = vec![Vec3::ZERO; 8];
        vd[4] = Vec3::X; // Du
        vd[2] = Vec3::Y; // Dv
        vd[1] = Vec3::Z; // Dw
        let r = vol_directional_derivs(v(0., 0., 2.), 1, &vd).unwrap();
        assert_eq!(r, vec![Vec3::ZERO, Vec3::Z]);
    }

    #[test]
    fn derivs_address_overflow() {
        let surface_op = "geom::geom_utility::p1::directional_derivs";
        let volume_op = "geom::geom_utility::p1::vol_directional_derivs";
        assert_eq!(
            directional_derivs(Vec2::new(1.0, 0.0), 1, usize::MAX, &[Vec3::ZERO; 2]),
            Err(invalid(surface_op, "derivative index overflow"))
        );
        assert_eq!(
            vol_directional_derivs(Vec3::Z, usize::MAX, &[Vec3::ZERO; 4]),
            Err(invalid(volume_op, "derivative index overflow"))
        );
        let k = 1usize << (usize::BITS / 2);
        assert_eq!(
            vol_directional_derivs(Vec3::Z, k, &[Vec3::ZERO]),
            Err(invalid(volume_op, "derivative index overflow"))
        );
        // Zero coefficients still consume the same derivative entries.
        assert_eq!(
            directional_derivs(Vec2::ZERO, 1, usize::MAX, &[Vec3::ZERO; 2]),
            Err(invalid(surface_op, "derivative index overflow"))
        );
        // Surface position is read before its branch-local stride arithmetic.
        assert_eq!(
            directional_derivs(Vec2::ZERO, 1, usize::MAX, &[]),
            Err(invalid(surface_op, "derivative array too short"))
        );
        // Volume checks n+1 before reading position, but not unused products.
        assert_eq!(
            vol_directional_derivs(Vec3::ZERO, usize::MAX, &[]),
            Err(invalid(volume_op, "derivative index overflow"))
        );
        assert_eq!(
            vol_directional_derivs(Vec3::ZERO, k, &[]),
            Err(invalid(volume_op, "derivative array too short"))
        );
    }

    #[test]
    fn derivs_position_short_and_zero_directions() {
        let p = v(7.0, -2.0, 5.0);
        let surface_op = "geom::geom_utility::p1::directional_derivs";
        let volume_op = "geom::geom_utility::p1::vol_directional_derivs";
        for (hu, hv) in [(0, 0), (0, usize::MAX), (usize::MAX, 0), (0, 4), (4, 0)] {
            assert_eq!(directional_derivs(Vec2::ZERO, hu, hv, &[p]), Ok(vec![p]));
            assert_eq!(
                directional_derivs(Vec2::ZERO, hu, hv, &[]),
                Err(invalid(surface_op, "derivative array too short"))
            );
        }
        assert_eq!(vol_directional_derivs(Vec3::ZERO, 0, &[p]), Ok(vec![p]));
        assert_eq!(
            vol_directional_derivs(Vec3::ZERO, 0, &[]),
            Err(invalid(volume_op, "derivative array too short"))
        );
        for order in 1..=4 {
            assert_eq!(
                directional_derivs(Vec2::ZERO, order, order, &[p]),
                Err(invalid(surface_op, "derivative array too short"))
            );
            assert_eq!(
                vol_directional_derivs(Vec3::ZERO, order, &[p]),
                Err(invalid(volume_op, "derivative array too short"))
            );
        }
        let mut surface = [v(2.0, 3.0, 4.0); 16];
        surface[0] = p;
        assert_eq!(
            directional_derivs(Vec2::ZERO, 3, 3, &surface),
            Ok(vec![p, Vec3::ZERO, Vec3::ZERO, Vec3::ZERO])
        );
        let volume = [v(2.0, 3.0, 4.0); 64];
        assert_eq!(
            vol_directional_derivs(Vec3::ZERO, 3, &volume),
            vol_directional_derivs(Vec3::Z, 3, &volume)
        );
        assert_eq!(
            vol_directional_derivs(Vec3::ZERO, 3, &volume).unwrap(),
            vec![volume[0]; 4]
        );
    }

    fn mixed_deriv(u: usize, v: usize, w: usize) -> Vec3 {
        let (u, v, w) = (u as f64, v as f64, w as f64);
        Vec3::new(
            1.0 + u + 4.0 * v + 16.0 * w,
            2.0 + u * v + w,
            3.0 + u - v * w,
        )
    }

    #[test]
    fn derivs_surface_mixed_orders_and_strides() {
        let dir = Vec2::new(3.0, -4.0);
        let unit = dir.unitize().unwrap();
        let (x, y) = (unit.x, unit.y);
        let d = |u, v| mixed_deriv(u, v, 0);
        let expected = [
            d(0, 0),
            x * d(1, 0) + y * d(0, 1),
            x * x * d(2, 0) + 2.0 * x * y * d(1, 1) + y * y * d(0, 2),
            x * x * x * d(3, 0)
                + 3.0 * x * x * y * d(2, 1)
                + 3.0 * x * y * y * d(1, 2)
                + y * y * y * d(0, 3),
        ];
        // Order four is a Rust layout control, not an upstream order-four guarantee.
        for (hu, hv) in [(1, 1), (2, 2), (3, 3), (4, 4), (1, 4), (4, 2)] {
            let mut buffer = [Vec3::ZERO; 25];
            for u in 0..=hu {
                for v in 0..=hv {
                    buffer[u * (hv + 1) + v] = d(u, v);
                }
            }
            let order = hu.min(hv).min(3);
            // Only the consumed prefix is needed, not the full declared rectangle.
            let end = order * (hv + 1) + 1;
            assert_eq!(
                directional_derivs(dir, hu, hv, &buffer[..end]).unwrap(),
                expected[..=order]
            );
        }
    }

    #[test]
    fn derivs_volume_mixed_orders_and_strides() {
        let dir = v(2.0, -3.0, 6.0);
        let unit = dir.unitize_or_z();
        let (x, y, z) = (unit.x, unit.y, unit.z);
        let d = mixed_deriv;
        let expected = [
            d(0, 0, 0),
            x * d(1, 0, 0) + y * d(0, 1, 0) + z * d(0, 0, 1),
            x * x * d(2, 0, 0)
                + 2.0 * x * y * d(1, 1, 0)
                + 2.0 * x * z * d(1, 0, 1)
                + y * y * d(0, 2, 0)
                + 2.0 * y * z * d(0, 1, 1)
                + z * z * d(0, 0, 2),
            x * x * x * d(3, 0, 0)
                + 3.0 * x * x * y * d(2, 1, 0)
                + 3.0 * x * x * z * d(2, 0, 1)
                + 3.0 * x * y * y * d(1, 2, 0)
                + 6.0 * x * y * z * d(1, 1, 1)
                + 3.0 * x * z * z * d(1, 0, 2)
                + y * y * y * d(0, 3, 0)
                + 3.0 * y * y * z * d(0, 2, 1)
                + 3.0 * y * z * z * d(0, 1, 2)
                + z * z * z * d(0, 0, 3),
        ];
        // Order four preserves the existing Rust stride, not an upstream guarantee.
        for order in 1usize..=4 {
            let n1 = order + 1;
            let mut buffer = [Vec3::ZERO; 125];
            for u in 0..=order {
                for v in 0..=order {
                    for w in 0..=order {
                        buffer[(u * n1 + v) * n1 + w] = d(u, v, w);
                    }
                }
            }
            let consumed_order = order.min(3);
            let end = consumed_order * n1 * n1 + 1;
            assert_eq!(
                vol_directional_derivs(dir, order, &buffer[..end]).unwrap(),
                expected[..=consumed_order]
            );
        }
    }

    #[test]
    fn misc() {
        assert!(cones_are_disjoint_perpen(Vec3::X, 0.1, Vec3::X, 0.1));
        assert!(!cones_are_disjoint_perpen(Vec3::X, 0.1, Vec3::Y, 0.1));
        let mut s = vec![1.0, 3.0];
        let mut ix = vec![0, 1];
        add_sorted(2.0, 7, true, &mut s, Some(&mut ix));
        assert_eq!(s, vec![1.0, 2.0, 3.0]);
        assert_eq!(ix, vec![0, 7, 1]);
        let mut a = [5.0, -1.0, 3.0, 3.0, 0.0, 9.0, -7.0];
        shell_sort_double_array(&mut a);
        assert_eq!(a, [-7.0, -1.0, 0.0, 3.0, 3.0, 5.0, 9.0]);
        assert!(double_less_than(1.0, 2.0));
        assert!(is_dog_leg(
            Vec2::new(0., 0.),
            Vec2::new(0., 1.),
            Vec2::new(3., 1.),
            Vec2::new(3., 2.),
            35.0,
            45.0
        ));
        let mut pts = Vec::new();
        add_point(&mut pts, 1e-6, Vec3::ZERO).unwrap();
        add_point(&mut pts, 1e-6, Vec3::ZERO).unwrap();
        add_point(&mut pts, 1e-6, Vec3::X).unwrap();
        assert!(add_point(&mut pts, 1e-6, Vec3::Y).is_err());
        assert_eq!(pts.len(), 2);
        let mut cp = ClosestPoints::default();
        cp.add(2.0, 0.1, 0.2, 1e-3);
        cp.add(1.0, 0.3, 0.4, 1e-3);
        assert_eq!(cp.count, 1);
        assert_eq!(cp.distances[0], 1.0);
        cp.add(1.0005, 0.5, 0.6, 1e-3);
        assert_eq!(cp.count, 2);
        let (p1, p2) = circle_find_silhouette_points(Vec3::ZERO, Vec3::Z, 1.0, false, Vec3::X)
            .unwrap()
            .unwrap();
        assert_eq!((p1, p2), (Vec3::Y, -Vec3::Y));
        assert!(
            circle_find_silhouette_points(Vec3::ZERO, Vec3::Z, 1.0, true, v(0.5, 0., 1.))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn wr11_perspective_origin_circle_to_eye_sign() {
        let c = Vec3::ZERO;
        let n = Vec3::Z;
        let r = 1.0;
        let eye = v(2.0, 0.0, 3.0);
        let half_rt3 = 3.0f64.sqrt() * 0.5;

        let fixed = circle_find_silhouette_points(c, n, r, true, eye);
        let (p1, p2) = fixed.unwrap().unwrap();
        assert!((p1 - v(0.5, half_rt3, 0.0)).length() < 1e-14);
        assert!((p2 - v(0.5, -half_rt3, 0.0)).length() < 1e-14);
        for p in [p1, p2] {
            assert!(p.x > 0.0);
            assert!(((p - c).length() - r).abs() < 1e-14);
            assert!((p - c).dot(n).abs() < 1e-14);
            assert!((p - eye).dot(p - c).abs() < 1e-14);
        }
    }

    #[test]
    fn wr11_perspective_translated_tilted_circle_and_non_unit_normal() {
        let c = v(10.0, -4.0, 3.0);
        let n_unit = v(1.0 / 3.0, 2.0 / 3.0, 2.0 / 3.0);
        let n_scaled = v(2.0, 4.0, 4.0);
        let u1 = v(2.0 / 3.0, -2.0 / 3.0, 1.0 / 3.0);
        let v1 = v(2.0 / 3.0, 1.0 / 3.0, -2.0 / 3.0);
        let r = 3.0;
        let eye = c + 5.0 * u1 + 7.0 * n_unit;

        let fixed = circle_find_silhouette_points(c, n_unit, r, true, eye);
        let (p1, p2) = fixed.unwrap().unwrap();
        let exp1 = c + r * (0.6 * u1 + 0.8 * v1);
        let exp2 = c + r * (0.6 * u1 - 0.8 * v1);
        assert!((p1 - exp1).length() < 1e-13);
        assert!((p2 - exp2).length() < 1e-13);
        for p in [p1, p2] {
            assert!(((p - c).length() - r).abs() < 1e-13);
            assert!((p - c).dot(n_unit).abs() < 1e-13);
            assert!((p - eye).dot(p - c).abs() < 1e-13);
        }

        let scaled = circle_find_silhouette_points(c, n_scaled, r, true, eye);
        let (s1, s2) = scaled.unwrap().unwrap();
        assert!((s1 - p1).length() < 1e-13);
        assert!((s2 - p2).length() < 1e-13);
    }

    #[test]
    fn wr11_inside_radius_parallel_and_degenerate() {
        let c = v(10.0, -4.0, 3.0);
        let n = v(1.0 / 3.0, 2.0 / 3.0, 2.0 / 3.0);
        let u1 = v(2.0 / 3.0, -2.0 / 3.0, 1.0 / 3.0);
        let r = 3.0;

        for dist in [0.0, 1.5, r] {
            let inside_eye = c + dist * u1 + 4.0 * n;
            let on = circle_find_silhouette_points(c, n, r, true, inside_eye);
            assert_eq!(on.unwrap(), None);
        }

        let far_eye = c + 5.0 * u1 + 4.0 * n;
        let zero_n = circle_find_silhouette_points(c, Vec3::ZERO, r, true, far_eye);
        assert_eq!(zero_n.unwrap(), None);
        let neg_r = circle_find_silhouette_points(c, n, -1.0, true, far_eye);
        assert_eq!(neg_r.unwrap(), None);

        let view_dir = v(1.0, -0.5, 0.25);
        let par_on = circle_find_silhouette_points(c, n, r, false, view_dir);
        let (q1, q2) = par_on.unwrap().unwrap();
        for q in [q1, q2] {
            assert!(((q - c).length() - r).abs() < 1e-13);
            assert!((q - c).dot(n).abs() < 1e-13);
            assert!((q - c).dot(view_dir).abs() < 1e-13);
        }
        let par_axis = circle_find_silhouette_points(c, n, r, false, n);
        assert_eq!(par_axis.unwrap(), None);

        assert!(circle_find_silhouette_points(c, n, r, true, far_eye)
            .unwrap()
            .is_some());
    }

    /// WR-10: collinear points along each axis are Linear, along the points; pinned
    /// v1.0.1 returned the perpendicular `perp_v101` with gap 3 and called them
    /// Scattered (Planar for the plane fit).
    #[test]
    fn wr10_axis_aligned_collinear_points() {
        use crate::geom::geom_utility::p2::best_fit_plane_to_points;

        let tol = 1e-6;
        for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
            let pts = [-3.0 * axis, Vec3::ZERO, 3.0 * axis];

            let line = best_fit_line_to_points(&pts, tol).unwrap();
            assert_eq!(line.set_type, PointSetType::Linear);
            assert!(line.line_vec.dot(axis).abs() > 1.0 - 1e-12);
            assert!(line.max_line_gap <= 1e-15);

            let plane = best_fit_plane_to_points(&pts, tol).unwrap();
            assert_eq!(plane.set_type, PointSetType::Linear);
            assert!(plane.normal.dot(axis).abs() > 1.0 - 1e-12);
            assert!(plane.max_plane_gap <= 1e-15);
        }

        // Asymmetric translated X-axis collinear set (pinned v1.0.1: +z, gap 8/3).
        let shift = v(5.0, -4.0, 2.0);
        let asym = [shift - 2.0 * Vec3::X, shift, shift + 3.0 * Vec3::X];
        let asym_line = best_fit_line_to_points(&asym, tol).unwrap();
        assert_eq!(asym_line.set_type, PointSetType::Linear);
        assert!(asym_line.line_vec.dot(Vec3::X).abs() > 1.0 - 1e-12);
        assert!(asym_line.max_line_gap <= 1e-15);

        // Void and PointSized early exits.
        let void = best_fit_line_to_points(&[], tol).unwrap();
        assert_eq!(void.set_type, PointSetType::Void);
        let tiny = [v(1.0, 2.0, 3.0), v(1.0 + 1e-8, 2.0, 3.0)];
        let tiny_line = best_fit_line_to_points(&tiny, tol).unwrap();
        assert_eq!(tiny_line.set_type, PointSetType::PointSized);
        assert_eq!(tiny_line.line_vec, Vec3::ZERO);
        assert!(tiny_line.m.is_none());
    }

    /// The sum of squared orthogonal distances from `pts` to the line through their
    /// centroid along unit `dir`, recomputed from the points.
    fn squared_residual(pts: &[Point3], dir: Vec3) -> f64 {
        let c = pts.iter().fold(Vec3::ZERO, |a, p| a + *p) * (1.0 / pts.len() as f64);
        pts.iter()
            .map(|p| {
                let d = *p - c;
                d.dot(d) - d.dot(dir) * d.dot(dir)
            })
            .sum()
    }

    /// WR-10 (golden `best_fit_line_rect`, a 10 x 6 rectangle): the line runs along the
    /// long side, gap 3, and no other direction has a smaller squared residual. Pinned
    /// v1.0.1 returned the short side, gap 5.83.
    #[test]
    fn wr10_rectangle_line_minimises_squared_residual() {
        let rect = [
            v(0.0, 0.0, 0.0),
            v(10.0, 0.0, 0.0),
            v(10.0, 6.0, 0.0),
            v(0.0, 6.0, 0.0),
        ];
        let line = best_fit_line_to_points(&rect, 1e-6).unwrap();
        assert_eq!(line.set_type, PointSetType::Scattered);
        assert!(line.line_vec.dot(Vec3::X).abs() > 1.0 - 1e-12);
        assert!((line.max_line_gap - 3.0).abs() < 1e-12);
        let best = squared_residual(&rect, line.line_vec);
        for i in 0..360 {
            let a = f64::from(i).to_radians();
            let dir = v(det::cos(a), det::sin(a), 0.0);
            assert!(best <= squared_residual(&rect, dir) + 1e-9);
        }
        assert!(best < squared_residual(&rect, Vec3::Y));
    }

    #[test]
    fn wr10_general_oblique_collinear_and_noisy_line() {
        use crate::geom::geom_utility::p2::best_fit_plane_to_points;

        // Oblique collinear line where all off-diagonal entries of M are non-zero.
        let dir = v(2.0, 1.0, -3.0);
        let unit_dir = dir.unitize().unwrap();
        let origin = v(4.0, -1.5, 2.0);
        let pts = [-2.0, -0.5, 1.0, 3.5].map(|t| origin + t * dir);

        let line = best_fit_line_to_points(&pts, 1e-6).unwrap();
        let m = line.m.as_ref().unwrap();
        assert!(m.at(0, 1).unwrap().abs() > 1.0);
        assert!(m.at(0, 2).unwrap().abs() > 1.0);
        assert!(m.at(1, 2).unwrap().abs() > 1.0);
        assert_eq!(line.set_type, PointSetType::Linear);
        assert!(line.line_vec.dot(unit_dir).abs() > 1.0 - 1e-12);
        assert!(line.max_line_gap < 1e-14);

        let plane = best_fit_plane_to_points(&pts, 1e-6).unwrap();
        assert_eq!(plane.set_type, PointSetType::Linear);
        assert!(plane.normal.dot(unit_dir).abs() > 1.0 - 1e-12);
        assert!(plane.max_plane_gap < 1e-14);

        // Noisy near-collinear points with orthogonal perturbation eps = 1e-4.
        let perp = dir.cross(Vec3::Y).unitize().unwrap();
        let eps = 1e-4;
        let noisy = [
            origin - 10.0 * unit_dir + eps * perp,
            origin - 5.0 * unit_dir - eps * perp,
            origin + 5.0 * unit_dir - eps * perp,
            origin + 10.0 * unit_dir + eps * perp,
        ];
        let noisy_tight = best_fit_line_to_points(&noisy, 1e-5).unwrap();
        assert_eq!(noisy_tight.set_type, PointSetType::Scattered);
        assert!(noisy_tight.line_vec.dot(unit_dir).abs() > 1.0 - 1e-12);
        assert!((noisy_tight.max_line_gap - eps).abs() < 1e-13);

        let noisy_loose = best_fit_line_to_points(&noisy, 2e-4).unwrap();
        assert_eq!(noisy_loose.set_type, PointSetType::Linear);
        assert!(noisy_loose.line_vec.dot(unit_dir).abs() > 1.0 - 1e-12);
        assert!((noisy_loose.max_line_gap - eps).abs() < 1e-13);

        // Tilted planar rectangle on x + 2y - z = 4: BestFitLine.m stays unmodified
        // so best_fit_plane_to_points recovers the exact plane normal.
        let n_unit = v(1.0, 2.0, -1.0).unitize().unwrap();
        let u1 = v(2.0, -1.0, 0.0).unitize().unwrap();
        let u2 = n_unit.cross(u1);
        let center = v(1.0, 1.0, -1.0);
        let rect = [
            center - 4.0 * u1 - 1.5 * u2,
            center + 4.0 * u1 - 1.5 * u2,
            center + 4.0 * u1 + 1.5 * u2,
            center - 4.0 * u1 + 1.5 * u2,
        ];
        let rect_line = best_fit_line_to_points(&rect, 1e-6).unwrap();
        assert_eq!(rect_line.set_type, PointSetType::Scattered);
        assert!(rect_line.line_vec.dot(u1).abs() > 1.0 - 1e-12);

        let rect_plane = best_fit_plane_to_points(&rect, 1e-6).unwrap();
        assert_eq!(rect_plane.set_type, PointSetType::Planar);
        assert!(rect_plane.normal.dot(n_unit).abs() > 1.0 - 1e-12);
        assert!(rect_plane.max_plane_gap < 1e-13);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
