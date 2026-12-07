
    use super::*;

    fn cylinder() -> Cylinder {
        Cylinder {
            origin: Vec3::new(0.0, 0.0, 0.0),
            axis: Vec3::new(0.0, 0.0, 1.0),
            radius: 2.0,
        }
    }

    #[test]
    fn a_circle_about_the_axis_at_its_height_is_on_the_cylinder() {
        let (ex, ey) = (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0));
        assert!(cylinder().is_circle_at(Vec3::new(0.0, 0.0, 5.0), ex, ey, 2.0, 5.0, 1e-9));
    }

    #[test]
    fn a_tilted_or_off_axis_or_other_radius_circle_is_not() {
        let c = cylinder();
        let (ex, ey) = (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0));
        let at = Vec3::new(0.0, 0.0, 5.0);
        let s = 1.0 / 2f64.sqrt();
        // Its normal x × y is (s, 0, s): tilted 45 degrees.
        let (tx, ty) = (Vec3::new(0.0, 1.0, 0.0), Vec3::new(-s, 0.0, s));
        assert!(!c.is_circle_at(at, tx, ty, 2.0, 5.0, 1e-9), "tilted");
        assert!(
            !c.is_circle_at(Vec3::new(0.5, 0.0, 5.0), ex, ey, 2.0, 5.0, 1e-9),
            "off the axis"
        );
        assert!(!c.is_circle_at(at, ex, ey, 3.0, 5.0, 1e-9), "other radius");
        assert!(!c.is_circle_at(at, ex, ey, 2.0, 6.0, 1e-9), "other height");
    }

    #[test]
    fn the_frame_at_a_point_starts_on_its_radial_side() {
        let c = cylinder();
        let p = Vec3::new(0.0, 2.0, 5.0);
        let (x, y) = c.frame_at(p);
        assert!(x.dot(c.axis).abs() < 1e-12, "x square to the axis");
        assert!((x.length() - 1.0).abs() < 1e-12, "x unit");
        assert!((y - c.axis.cross(x)).length() < 1e-12, "y is axis × x");
        assert!((p - c.centre_at(p)).dot(x) > 0.0, "p on the +x side");
        assert!(
            (x - Vec3::new(0.0, 1.0, 0.0)).length() < 1e-12,
            "x points at p"
        );
    }

    #[test]
    fn points_at_one_height_share_a_circle() {
        let c = cylinder();
        assert!(c.same_circle(Vec3::new(1.0, 0.0, 3.0), Vec3::new(0.0, 2.0, 3.0), 1e-9));
        assert!(!c.same_circle(Vec3::new(0.0, 0.0, 3.0), Vec3::new(0.0, 0.0, 3.5), 0.1));
    }

    #[test]
    fn a_short_arc_on_a_large_circle_is_not_a_full_turn() {
        let r = 1.0e5;
        let (a, b) = (
            Vec3::new(r, 0.0, 0.0),
            Vec3::new(r * det::cos(0.02), r * det::sin(0.02), 0.0),
        );
        let arc = arc_toward(
            a,
            b,
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, 0.0),
            0.024,
        )
        .unwrap();
        assert!((arc.sweep - 0.02).abs() < 1e-12, "{}", arc.sweep);
    }

    #[test]
    fn a_short_arc_through_its_midpoint_is_an_arc() {
        let at = |deg: f64| {
            let t = deg.to_radians();
            Vec3::new(10.0 * det::cos(t), 10.0 * det::sin(t), 0.0)
        };
        let arc = circle_arc_through(
            at(0.0),
            at(1.0),
            at(2.0),
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            1e-3,
        )
        .unwrap();
        assert!(
            (arc.sweep - 2f64.to_radians()).abs() < 1e-9,
            "{}",
            arc.sweep
        );
    }

    #[test]
    fn a_half_circle_through_its_top_point_goes_the_top_way() {
        let z = Vec3::new(0.0, 0.0, 1.0);
        let arc = circle_arc_through(
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(0.0, 2.0, 0.0),
            Vec3::new(-2.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 0.0),
            z,
            1e-9,
        )
        .unwrap();
        assert!(
            (arc.sweep - std::f64::consts::PI).abs() < 1e-12,
            "{}",
            arc.sweep
        );
        let half = arc.sweep / 2.0;
        let mid = (arc.x_axis * det::cos(half) + arc.y_axis * det::sin(half)) * arc.radius;
        assert!((mid - Vec3::new(0.0, 2.0, 0.0)).length() < 1e-9, "{mid:?}");
    }

    #[test]
    fn the_arc_goes_round_on_the_side_asked() {
        let (a, b) = (Vec3::new(0.0, 10.0, 0.0), Vec3::new(0.0, -10.0, 0.0));
        let z = Vec3::new(0.0, 0.0, 1.0);
        for (out, mid_x) in [(1.0, 10.0), (-1.0, -10.0)] {
            let arc = arc_toward(
                a,
                b,
                Vec3::new(0.0, 0.0, 0.0),
                z,
                Vec3::new(out, 0.0, 0.0),
                1e-9,
            )
            .unwrap();
            let half = arc.sweep / 2.0;
            let mid = (arc.x_axis * det::cos(half) + arc.y_axis * det::sin(half)) * arc.radius;
            assert!((mid.x - mid_x).abs() < 1e-9, "{mid:?}");
        }
        assert!(arc_toward(
            a,
            a,
            Vec3::new(0.0, 0.0, 0.0),
            z,
            Vec3::new(0.0, 0.0, 0.0),
            1e-9
        )
        .is_none());
    }

    #[test]
    fn a_plane_square_to_the_axis_cuts_the_circle_its_points_lie_on() {
        let c = Cylinder {
            origin: Vec3::new(0.0, 0.0, 0.0),
            axis: Vec3::new(0.0, 0.0, 1.0),
            radius: 10.0,
        };
        let z = Vec3::new(0.0, 0.0, 1.0);
        let (a, b) = (Vec3::new(10.0, 0.0, 4.0), Vec3::new(0.0, 10.0, 4.0));
        assert_eq!(
            c.plane_circle(z, 4.0, a, b, 1e-9),
            Some(Vec3::new(0.0, 0.0, 4.0))
        );
        assert_eq!(c.plane_circle(z, 5.0, a, b, 1e-9), None);
        assert_eq!(
            c.plane_circle(Vec3::new(1.0, 0.0, 0.0), 4.0, a, b, 1e-9),
            None
        );
        assert!(c.on_circle(a, 4.0, 1e-9) && !c.on_circle(a, 3.0, 1e-9));
        let origin = Vec3::new(0.0, 0.0, 0.0);
        assert!(
            c.is_ruling(origin, z * -3.0, 1e-9)
                && !c.is_ruling(origin, Vec3::new(1.0, 0.0, 1.0), 1e-9)
        );
    }

    #[test]
    fn a_ruling_tilted_just_inside_tol_is_one_and_just_outside_is_not() {
        let c = cylinder();
        let start = Vec3::new(2.0, 0.0, 0.0);
        let tol = 0.01;
        let end = |dx: f64| start + Vec3::new(dx, 0.0, 10.0);
        assert!(c.is_ruling(start, end(0.009), tol), "inside tol");
        assert!(!c.is_ruling(start, end(0.011), tol), "outside tol");
    }

    #[test]
    fn a_circle_tilted_just_inside_tol_is_one_and_just_outside_is_not() {
        let c = cylinder();
        let at = Vec3::new(0.0, 0.0, 5.0);
        let x = Vec3::new(1.0, 0.0, 0.0);
        let tilted = |s: f64| Vec3::new(0.0, (1.0 - s * s).sqrt(), s);
        let tol = 0.02;
        assert!(
            c.is_circle_at(at, x, tilted(0.009), 2.0, 5.0, tol),
            "inside tol"
        );
        assert!(
            !c.is_circle_at(at, x, tilted(0.011), 2.0, 5.0, tol),
            "outside tol"
        );
    }

    #[test]
    fn two_planes_meet_in_a_line_on_both_planes() {
        let (p0, u) = plane_pair_line(
            Vec3::new(1.0, 0.0, 0.0),
            2.0,
            Vec3::new(0.0, 1.0, 0.0),
            3.0,
            1e-9,
        )
        .expect("the planes meet");
        assert!(
            (p0 - Vec3::new(2.0, 3.0, 0.0)).length() < 1e-12,
            "p0 on both planes"
        );
        assert!(
            (u - Vec3::new(0.0, 0.0, 1.0)).length() < 1e-12,
            "u along the line"
        );
        assert!(
            plane_pair_line(
                Vec3::new(1.0, 0.0, 0.0),
                2.0,
                Vec3::new(2.0, 0.0, 0.0),
                3.0,
                1e-9
            )
            .is_none(),
            "parallel planes"
        );
    }

    #[test]
    fn a_line_meets_the_cylinder_at_its_two_roots_or_misses() {
        let c = cylinder();
        let hits = c.line_hits(Vec3::new(0.0, 0.0, 7.0), Vec3::new(1.0, 0.0, 0.0), 1e-9);
        assert_eq!(hits.len(), 2);
        assert!((hits[0] - Vec3::new(-2.0, 0.0, 7.0)).length() < 1e-12);
        assert!((hits[1] - Vec3::new(2.0, 0.0, 7.0)).length() < 1e-12);
        assert!(c
            .line_hits(Vec3::new(0.0, 5.0, 7.0), Vec3::new(1.0, 0.0, 0.0), 1e-9)
            .is_empty());
    }

    #[test]
    fn planes_are_parallel_by_the_sine_between_them_at_any_size() {
        let tilted = |s: f64| Vec3::new(s, 0.0, (1.0 - s * s).sqrt());
        let z = Vec3::new(0.0, 0.0, 1.0);
        for d in [1.0e-3, 2.0e5] {
            assert!(plane_pair_line(z, d, tilted(0.1), d, 1e-6).is_some(), "{d}");
            assert!(
                plane_pair_line(z, d, tilted(1e-7), d, 1e-6).is_none(),
                "{d}"
            );
        }
    }

    #[test]
    fn a_line_runs_along_the_cylinder_by_its_drift_over_one_radius() {
        let leaning = |s: f64| Vec3::new(s, 0.0, (1.0 - s * s).sqrt());
        for r in [5.0e-4, 1.0e5] {
            let c = Cylinder {
                radius: r,
                ..cylinder()
            };
            // A length tolerance of 1e-6 of the diameter.
            let tol = 2.0 * r * 1e-6;
            let p0 = Vec3::new(0.0, 0.0, 0.0);
            assert_eq!(c.line_hits(p0, leaning(0.1), tol).len(), 2, "{r}");
            assert!(c.line_hits(p0, leaning(1e-6), tol).is_empty(), "{r}");
        }
    }

    #[test]
    fn a_cylinder_with_the_same_axis_and_radius_is_the_same_one() {
        let c = cylinder();
        let shifted = Cylinder {
            origin: Vec3::new(0.0, 0.0, 9.0),
            ..c
        };
        assert!(c.same_cylinder(&shifted, 1e-9), "a point of the same axis");
        let off = Cylinder {
            origin: Vec3::new(0.5, 0.0, 0.0),
            ..c
        };
        assert!(!c.same_cylinder(&off, 1e-9), "another axis");
        let wider = Cylinder { radius: 3.0, ..c };
        assert!(!c.same_cylinder(&wider, 1e-9), "another radius");
    }

    #[test]
    fn a_point_on_the_wall_is_within_tol_of_it() {
        let c = cylinder();
        assert!(c.on_wall(Vec3::new(2.0, 0.0, 5.0), 1e-9));
        assert!(!c.on_wall(Vec3::new(1.0, 0.0, 5.0), 1e-9));
    }

    #[test]
    fn a_line_runs_along_the_axis_only_within_tol() {
        let c = cylinder();
        let (o, up) = (Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.1, 0.0, 3.0));
        assert!(c.runs_along_axis(o, Vec3::new(0.0, 0.0, 3.0), 1e-6));
        assert!(!c.runs_along_axis(o, up, 1e-6), "leans off the axis");
        assert!(c.runs_along_axis(o, up, 0.2), "within a looser tol");
    }

    #[test]
    fn a_round_edge_arcs_about_the_axis_on_the_middle_samples_side() {
        let c = cylinder();
        let at = |deg: f64, z: f64| {
            let t = deg.to_radians();
            Vec3::new(2.0 * det::cos(t), 2.0 * det::sin(t), z)
        };
        let pts: Vec<Vec3> = (0..=4).map(|i| at(f64::from(i) * 22.5, 5.0)).collect();
        let (centre, out) = c
            .round_side(&pts, at(0.0, 5.0), at(90.0, 5.0), 1e-9)
            .expect("round");
        assert!(
            (centre - Vec3::new(0.0, 0.0, 5.0)).length() < 1e-12,
            "centre on the axis"
        );
        assert!(
            out.dot(Vec3::new(1.0, 1.0, 0.0)) > 0.0,
            "the middle's side of the chord"
        );
        assert!(
            c.round_side(&pts, at(0.0, 5.0), at(90.0, 6.0), 1e-9)
                .is_none(),
            "b off the height"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
