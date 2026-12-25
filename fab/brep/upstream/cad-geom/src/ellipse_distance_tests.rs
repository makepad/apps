
    use super::*;

    fn flat(a: f64, b: f64) -> Ellipse {
        Ellipse {
            center: Vec3::new(0.0, 0.0, 0.0),
            u: Vec3::new(a, 0.0, 0.0),
            v: Vec3::new(0.0, b, 0.0),
        }
    }

    /// A line of unit normal `n` at offset `h` clear of the ellipse lies `h − √(a²nx² + b²ny²)`
    /// from it: the support function of the ellipse.
    #[test]
    fn a_line_clear_of_an_ellipse_lies_its_support_distance_away() {
        let e = flat(500.0, 100.0);
        for deg in [5.0f64, 30.0, 47.0, 80.0] {
            let (nx, ny) = (deg.to_radians().det_cos(), deg.to_radians().det_sin());
            let h = 600.0;
            let foot = Vec3::new(nx * h, ny * h, 0.0);
            let along = Vec3::new(-ny, nx, 0.0) * 2000.0;
            let c = closest(&e, &Target::Segment(foot - along, foot + along)).unwrap();
            let (d, p, q) = (c.distance, c.on_ellipse, c.on_target);
            let want = h - (250_000.0 * nx * nx + 10_000.0 * ny * ny).sqrt();
            assert!(c.certified, "{deg}°: {c:?}");
            assert!(c.gap <= TOLERANCE * 500.0, "{deg}°: {c:?}");
            assert!((d - want).abs() < 1e-9, "{deg}°: {d} want {want}");
            assert!(
                (p.x * p.x / 250_000.0 + p.y * p.y / 10_000.0 - 1.0).abs() < 1e-12,
                "{p:?} is on the ellipse"
            );
            assert!(
                (q.x * nx + q.y * ny - h).abs() < 1e-9,
                "{q:?} is on the line"
            );
        }
    }

    /// A point on the major axis beyond the end, and one on the minor axis, are as far as the
    /// nearer vertex; a point inside, at (x, 0) with x < a − b²/a, comes nearest off the axes, at
    /// distance b·√(1 − x²/(a² − b²)).
    #[test]
    fn a_point_comes_nearest_where_the_closed_form_says() {
        let e = flat(5.0, 3.0);
        let d = |p: Vec3| {
            let c = closest(&e, &Target::Point(p)).unwrap();
            assert!(c.certified && c.gap == 0.0, "{c:?}");
            c.distance
        };
        assert!((d(Vec3::new(9.0, 0.0, 0.0)) - 4.0).abs() < 1e-12);
        assert!((d(Vec3::new(0.0, 7.0, 0.0)) - 4.0).abs() < 1e-12);
        let x: f64 = 1.0;
        let want = 3.0 * (1.0 - x * x / (25.0 - 9.0)).sqrt();
        assert!(
            (d(Vec3::new(x, 0.0, 0.0)) - want).abs() < 1e-12,
            "{} want {want}",
            d(Vec3::new(x, 0.0, 0.0))
        );
        // Off the plane the height adds in quadrature.
        assert!((d(Vec3::new(9.0, 0.0, 3.0)) - 5.0).abs() < 1e-12);
    }

    /// On a 1000 by 1 ellipse, a point inside near the end of the major axis, at (x, 0) with
    /// x < a − b²/a = 999.999, comes nearest off the axis at b·√(1 − x²/(a² − b²)), with the
    /// nearest point at x·a²/(a² − b²) along the major axis. Eberly's root gives it to rounding.
    #[test]
    fn a_point_near_the_end_of_a_long_thin_ellipse() {
        let e = flat(1000.0, 1.0);
        for x in [999.0f64, 999.9, 999.99] {
            let c = closest(&e, &Target::Point(Vec3::new(x, 0.0, 0.0))).unwrap();
            let want = (1.0 - x * x / (1e6 - 1.0)).sqrt();
            assert!((c.distance - want).abs() < 1e-12, "{x}: {c:?} want {want}");
            let foot = x * 1e6 / (1e6 - 1.0);
            assert!(
                (c.on_ellipse.x - foot).abs() < 1e-9,
                "{x}: {c:?} want x {foot}"
            );
        }
    }

    /// The case the old search (360 samples, golden section inside the two steps either side of
    /// each sampled dip) got wrong. On a 1000 by 1 ellipse, a segment runs between a point 0.01
    /// inside the ellipse at t = 1.5° and a point 0.001 inside it at t = −0.35°. Both dips lie
    /// in the one sampled bracket round t = 0, and the golden section there followed the
    /// shallower one, reading 0.01. The segment heads into the ellipse from each end (its
    /// direction has a negative dot with the outward normal there), so its nearest approach is
    /// the deeper end's: exactly 0.001, its distance along the normal at t = −0.35°, well inside
    /// the radius of curvature there (about 0.24).
    #[test]
    fn two_dips_in_one_sample_step_both_get_looked_at() {
        let e = flat(1000.0, 1.0);
        let inside = |deg: f64, depth: f64| {
            let p = e.at(deg.to_radians());
            let n = Vec3::new(p.x / 1e6, p.y, 0.0).normalized().unwrap();
            p - n * depth
        };
        let (a, b) = (inside(1.5, 0.01), inside(-0.35, 0.001));
        let c = closest(&e, &Target::Segment(a, b)).unwrap();
        assert!(c.certified, "{c:?}");
        assert!((c.distance - 0.001).abs() < 1e-9, "{c:?}");
        assert!(
            c.on_target.dist(b) < 1e-6,
            "{c:?}: nearest at the deeper end"
        );
    }

    /// Stopped after a handful of splits the search can't close its bound: it says so, and its
    /// gap covers the distance it would have found.
    #[test]
    fn a_search_stopped_at_its_cap_says_it_is_approximate() {
        let e = flat(500.0, 100.0);
        let (nx, ny) = (80f64.to_radians().det_cos(), 80f64.to_radians().det_sin());
        let foot = Vec3::new(nx * 600.0, ny * 600.0, 0.0);
        let along = Vec3::new(-ny, nx, 0.0) * 2000.0;
        let line = Target::Segment(foot - along, foot + along);
        let want = 600.0 - (250_000.0 * nx * nx + 10_000.0 * ny * ny).sqrt();
        let c = capped(&e, [0.0, TAU], &line, 10, &|| false)
            .unwrap()
            .unwrap();
        assert!(!c.certified, "{c:?}");
        assert!(c.gap > TOLERANCE * 500.0, "{c:?}");
        assert!(
            c.distance >= want - 1e-9,
            "{c:?}: never below the true distance"
        );
        assert!(
            c.distance - c.gap <= want + 1e-9,
            "{c:?}: the gap reaches the true distance"
        );
        // A distance the same all round never closes within the cap: a round ellipse of radius
        // 10 against a circle of radius 20 about the same centre is 10 everywhere.
        let round = flat(10.0, 10.0);
        let up = UnitVec3::new(Vec3::new(0.0, 0.0, 1.0)).unwrap();
        let ring = Target::Circle {
            center: Vec3::new(0.0, 0.0, 0.0),
            axis: up,
            radius: 20.0,
        };
        let c = closest(&round, &ring).unwrap();
        assert!(!c.certified, "{c:?}");
        assert!((c.distance - 10.0).abs() < 1e-12, "{c:?}");
        assert!(c.gap > 0.0 && c.gap < 1e-3, "{c:?}");
    }

    /// Two ellipses, one the other moved 30 along X: the gap between them is 30 − 2·10 along the
    /// major axis. A circle round the centre of radius 20 touches the ellipse at its major ends.
    /// A plane 2 above the ellipse's plane is 2 from it; one tilted through it crosses it.
    #[test]
    fn an_ellipse_or_circle_against_an_ellipse() {
        let e = flat(10.0, 4.0);
        let moved = Ellipse {
            center: Vec3::new(30.0, 0.0, 0.0),
            ..e
        };
        let c = closest(&e, &Target::Ellipse(moved)).unwrap();
        assert!(c.certified, "{c:?}");
        assert!((c.distance - 10.0).abs() < 1e-9, "{c:?}");
        let up = UnitVec3::new(Vec3::new(0.0, 0.0, 1.0)).unwrap();
        let c = closest(
            &e,
            &Target::Circle {
                center: Vec3::new(0.0, 0.0, 0.0),
                axis: up,
                radius: 20.0,
            },
        )
        .unwrap();
        assert!(c.certified, "{c:?}");
        assert!((c.distance - 10.0).abs() < 1e-9, "{c:?}");
        let c = closest(
            &e,
            &Target::Plane {
                point: Vec3::new(0.0, 0.0, 2.0),
                normal: up,
            },
        )
        .unwrap();
        assert!((c.distance - 2.0).abs() < 1e-12, "{c:?}");
        // Tilted 45° about Y through (5, 0, 0): the ellipse runs from x = −10 to 10 so it
        // crosses; the crossing point lies on both.
        let tilted = UnitVec3::new(Vec3::new(1.0, 0.0, 1.0)).unwrap();
        let c = closest(
            &e,
            &Target::Plane {
                point: Vec3::new(5.0, 0.0, 0.0),
                normal: tilted,
            },
        )
        .unwrap();
        assert!(c.distance < 1e-12, "{c:?}");
        assert!((c.on_ellipse.x - 5.0).abs() < 1e-12, "{c:?}");
        // Tilted the same way through (15, 0, 0), clear of it: the ellipse's height over it is
        // (10·cos t − 15)/√2, least in size at the end (10, 0, 0), (15 − 10)/√2 away.
        let c = closest(
            &e,
            &Target::Plane {
                point: Vec3::new(15.0, 0.0, 0.0),
                normal: tilted,
            },
        )
        .unwrap();
        assert!((c.distance - 5.0 / 2f64.sqrt()).abs() < 1e-12, "{c:?}");
    }

    /// Axes given at an angle to each other describe the same ellipse; its nearest point to a
    /// point is found in its own axes all the same.
    #[test]
    fn axes_that_are_not_perpendicular_are_turned_into_its_own() {
        let e = flat(5.0, 3.0);
        let t0: f64 = 0.4;
        let skew = Ellipse {
            center: e.center,
            u: e.u * t0.det_cos() + e.v * t0.det_sin(),
            v: e.u * (t0 + 1.0).det_cos() + e.v * (t0 + 1.0).det_sin(),
        };
        let p = Vec3::new(7.0, 2.0, 0.0);
        let q = skew.nearest(p);
        let brute = (0..200_000)
            .map(|i| skew.at(TAU * f64::from(i) / 200_000.0).dist(p))
            .fold(f64::INFINITY, f64::min);
        let on = (0..200_000)
            .map(|i| skew.at(TAU * f64::from(i) / 200_000.0).dist(q))
            .fold(f64::INFINITY, f64::min);
        assert!(
            on < 1e-3,
            "{q:?} lies on the ellipse ({on} from its samples)"
        );
        assert!(q.dist(p) <= brute + 1e-12, "{} vs {brute}", q.dist(p));
        assert!(brute - q.dist(p) < 1e-6, "{} vs {brute}", q.dist(p));
    }

    /// Over a quarter turn that leaves out Eberly's foot the nearest point is found on the range:
    /// a 5 by 3 ellipse over t in [π/2, π] against (9, 0). The whole ellipse comes nearest at
    /// (5, 0), t = 0, outside it; on the range the squared distance (5·cos t − 9)² + 9·sin² t
    /// grows from t = π/2 (its derivative there is 2·9·5 = 90 > 0, and it has no other critical
    /// point in the range), so the nearest is the end (0, 3), √90 away.
    #[test]
    fn a_range_that_leaves_out_the_foot_is_searched() {
        let e = flat(5.0, 3.0);
        let c = closest_over(
            &e,
            [FRAC_PI_2, PI],
            &Target::Point(Vec3::new(9.0, 0.0, 0.0)),
            &|| false,
        )
        .unwrap()
        .unwrap();
        assert!(c.certified, "{c:?}");
        assert!((c.distance - 90f64.sqrt()).abs() < 1e-9, "{c:?}");
        assert!((c.parameter - FRAC_PI_2).abs() < 1e-6, "{c:?}");
        // A range that holds the foot gives Eberly's answer as the whole ellipse does.
        let c = closest_over(
            &e,
            [-0.5, 0.5],
            &Target::Point(Vec3::new(9.0, 0.0, 0.0)),
            &|| false,
        )
        .unwrap()
        .unwrap();
        assert!(
            (c.distance - 4.0).abs() < 1e-12 && c.parameter.abs() < 1e-12,
            "{c:?}"
        );
    }

    /// An arc is measured as an arc. The ellipse (semi-axes 10 and 4, centred at (5, 0)) comes
    /// nearest a whole circle of radius 20 about the origin at (20, 0); the arc leaves out
    /// 0.05 rad either side of it, so its nearest point is an end, at (20·cos 0.05, ±20·sin 0.05),
    /// and the distance is that end's to the ellipse, by Eberly's method.
    #[test]
    fn an_arc_with_its_nearest_piece_left_out_is_measured_to_its_end() {
        let e = Ellipse {
            center: Vec3::new(5.0, 0.0, 0.0),
            ..flat(10.0, 4.0)
        };
        let up = UnitVec3::new(Vec3::new(0.0, 0.0, 1.0)).unwrap();
        let half: f64 = 0.05;
        let arc = Target::Arc {
            center: Vec3::new(0.0, 0.0, 0.0),
            axis: up,
            start: Vec3::new(half.det_cos(), half.det_sin(), 0.0),
            radius: 20.0,
            angle: TAU - 2.0 * half,
        };
        let c = closest(&e, &arc).unwrap();
        let end = Vec3::new(20.0 * half.det_cos(), 20.0 * half.det_sin(), 0.0);
        let want = e.nearest(end).dist(end);
        assert!(c.certified, "{c:?}");
        assert!((c.distance - want).abs() < 1e-9, "{c:?} want {want}");
        assert!(c.distance > 5.0 + 1e-3, "{c:?}: not the whole circle's 5");
        assert!(
            c.on_target.dist(end) < 1e-6 || c.on_target.dist(Vec3::new(end.x, -end.y, 0.0)) < 1e-6,
            "{c:?}"
        );
        // The whole circle, as an arc of a full turn, is 5 away.
        let whole = Target::Arc {
            center: Vec3::new(0.0, 0.0, 0.0),
            axis: up,
            start: Vec3::new(1.0, 0.0, 0.0),
            radius: 20.0,
            angle: TAU,
        };
        assert!((closest(&e, &whole).unwrap().distance - 5.0).abs() < 1e-9);
    }

    /// The search asks its caller whether to stop: told to at once, it stops before it starts;
    /// told to after the first ask, it stops at the next.
    #[test]
    fn a_cancelled_search_stops() {
        let e = flat(10.0, 10.0);
        let up = UnitVec3::new(Vec3::new(0.0, 0.0, 1.0)).unwrap();
        let ring = Target::Circle {
            center: Vec3::new(0.0, 0.0, 0.0),
            axis: up,
            radius: 20.0,
        };
        assert_eq!(
            closest_over(&e, [0.0, TAU], &ring, &|| true),
            Err(Cancelled)
        );
        let asks = std::cell::Cell::new(0);
        let later = || {
            asks.set(asks.get() + 1);
            asks.get() > 1
        };
        assert_eq!(closest_over(&e, [0.0, TAU], &ring, &later), Err(Cancelled));
        assert_eq!(asks.get(), 2, "stopped at the first ask inside the loop");
        // A closed form never asks.
        assert!(
            closest_over(
                &e,
                [0.0, TAU],
                &Target::Point(Vec3::new(30.0, 0.0, 0.0)),
                &|| true
            )
            .is_ok()
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
