
    use super::*;

    #[test]
    fn a_relative_tolerance_is_its_fraction_of_the_size_at_least_the_floor() {
        assert!((Tolerance::Relative(1e-4).resolve(40.0) - 4e-3).abs() < 1e-15);
        assert_eq!(
            Tolerance::Relative(1e-4).resolve(1e-3),
            RELATIVE_TOLERANCE_FLOOR
        );
        assert_eq!(Tolerance::Absolute(0.5).resolve(1e6), 0.5);
        assert!(!Tolerance::Relative(f64::NAN).is_valid());
        assert!(!Tolerance::Absolute(0.0).is_valid());
    }

    #[test]
    fn a_polyline_keeps_its_points_in_order_as_a_degree_one_curve() {
        let pts = [
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(1.0, 2.0, 0.0),
        ];
        let c = polyline(&pts).unwrap();
        let plain = Plain::of(&c).unwrap();
        assert_eq!(plain.degree, 1);
        assert_eq!(plain.points, pts);
        assert_eq!(plain.knots.len(), pts.len() + 2);
        assert!(plain.weights.is_none());
        assert!(polyline(&pts[..1]).is_err());
    }

    /// The square of half side 10 at z = 0 as four lines, each from corner `i` to corner `i + 1`.
    fn square_lines() -> Vec<SectionCurve> {
        let c = [(10.0, 10.0), (-10.0, 10.0), (-10.0, -10.0), (10.0, -10.0)];
        (0..4)
            .map(|i| {
                let (a, b) = (c[i], c[(i + 1) % 4]);
                SectionCurve {
                    degree: 1,
                    knots: vec![0.0, 0.0, 1.0, 1.0],
                    points: vec![[a.0, a.1, 0.0, 1.0], [b.0, b.1, 0.0, 1.0]],
                }
            })
            .collect()
    }

    fn wire_at(curves: &[SectionCurve], g: f64) -> Point3 {
        let curves: Vec<(Plain, NurbCurve)> = curves
            .iter()
            .map(|c| {
                let p = plain_of(c).unwrap();
                let n = p.nurb().unwrap();
                (p, n)
            })
            .collect();
        wire_point(&curves, g).unwrap()
    }

    /// Refined for four rails, each line of a square becomes a cubic of eight even spans
    /// (`WARP_SPANS`) that is still the line: its point at every eighth of the way is the
    /// line's. Warped onto its corners pulled halfway in, the square is that smaller square
    /// (the affine move fits four points of a square exactly); with one corner pulled further,
    /// every guided corner still lands on its rail's point.
    #[test]
    fn a_square_refined_and_warped_onto_four_rails() {
        let square = square_lines();
        let columns: Vec<Vec<SectionCurve>> = square.iter().map(|c| vec![c.clone()]).collect();
        let refined: Vec<SectionCurve> = refine_for_rails(&columns, 4)
            .unwrap()
            .into_iter()
            .map(|mut col| col.remove(0))
            .collect();
        for (before, after) in square.iter().zip(&refined) {
            assert_eq!(after.degree, 3);
            assert_eq!(after.points.len(), 3 + 8);
            for i in 0..=8 {
                let f = f64::from(i) / 8.0;
                let (a, b) = (
                    wire_at(std::slice::from_ref(before), f),
                    wire_at(std::slice::from_ref(after), f),
                );
                assert!(a.distance(b) < 1e-12, "{a:?} vs {b:?}");
            }
        }
        let gs = [0.0, 1.0, 2.0, 3.0];
        let corners: Vec<Point3> = gs.iter().map(|&g| wire_at(&refined, g)).collect();
        let half: Vec<(Point3, Point3)> = corners.iter().map(|&p| (p, p * 0.5)).collect();
        let warped = warp_rail_station(&refined, &gs, &half, Vec3::Z, 20.0, false).unwrap();
        for (a, b) in refined.iter().zip(&warped) {
            for (p, q) in a.points.iter().zip(&b.points) {
                assert!(
                    (p[0] * 0.5 - q[0]).abs() < 1e-9
                        && (p[1] * 0.5 - q[1]).abs() < 1e-9
                        && q[2].abs() < 1e-9
                );
            }
        }
        let mut pulled = half.clone();
        pulled[0].1 = Point3::new(3.0, 3.0, 0.0);
        let warped = warp_rail_station(&refined, &gs, &pulled, Vec3::Z, 20.0, false).unwrap();
        for (&g, (_, q)) in gs.iter().zip(&pulled) {
            assert!(wire_at(&warped, g).distance(*q) < 1e-9);
        }
        // two rails do not warp a station
        assert!(warp_rail_station(&refined, &gs[..2], &half[..2], Vec3::Z, 20.0, false).is_err());
        // a normal not finite is refused, not turned into points not finite
        let nan = Vec3::new(f64::NAN, 0.0, 1.0);
        assert!(warp_rail_station(&refined, &gs, &half, nan, 20.0, false).is_err());
        // a line whose knots span nothing is not a curve to refine
        let mut flat = square[0].clone();
        flat.knots = vec![0.0; 4];
        assert!(refine_for_rails(&[vec![flat]], 4).is_err());
    }

    #[test]
    fn collinear_points_are_the_straight_ones() {
        let line = [
            Point3::new(10.0, 0.0, 0.0),
            Point3::new(5.0, 5.0, 0.0),
            Point3::new(0.0, 10.0, 0.0),
        ];
        assert!(collinear(&line));
        let bent = [line[0], Point3::new(10.0, 10.0, 0.0), line[2]];
        assert!(!collinear(&bent));
    }

    #[test]
    fn arc_nurbs_builds_exact_rational_quadratic_arcs() {
        let (knots, ctrl) = arc_nurbs(
            Point3::new(10.0, 0.0, 0.0),
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 2.0),
            std::f64::consts::FRAC_PI_2,
        )
        .unwrap();
        assert_eq!(knots, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        assert_eq!(ctrl.len(), 3);
        let w = std::f64::consts::FRAC_1_SQRT_2;
        assert!((ctrl[0][0] - 10.0).abs() < 1e-12 && ctrl[0][1].abs() < 1e-12);
        assert!((ctrl[1][3] - w).abs() < 1e-12);
        assert!((ctrl[1][0] / w - 10.0).abs() < 1e-12 && (ctrl[1][1] / w - 10.0).abs() < 1e-12);
        assert!(ctrl[2][0].abs() < 1e-12 && (ctrl[2][1] - 10.0).abs() < 1e-12);

        let (k2, c2) = arc_nurbs(
            Point3::new(5.0, 0.0, 0.0),
            Point3::new(0.0, 0.0, 0.0),
            Vec3::Z,
            std::f64::consts::PI,
        )
        .unwrap();
        assert_eq!(c2.len(), 5);
        assert_eq!(k2.len(), 8);

        assert!(arc_nurbs(Point3::ZERO, Point3::ZERO, Vec3::Z, 1.0).is_err());
        assert!(arc_nurbs(Point3::new(1.0, 0.0, 0.0), Point3::ZERO, Vec3::ZERO, 1.0).is_err());
        assert!(arc_nurbs(Point3::new(1.0, 0.0, 0.0), Point3::ZERO, Vec3::X, 1.0).is_err());
        assert!(arc_nurbs(Point3::new(1.0, 0.0, 0.0), Point3::ZERO, Vec3::Z, 0.0).is_err());
    }

    fn line_curve(a: Point3, b: Point3) -> Curve {
        Plain {
            degree: 1,
            knots: vec![0.0, 0.0, 1.0, 1.0],
            points: vec![a, b],
            weights: None,
        }
        .curve()
        .unwrap()
    }

    fn arc_curve(start: Point3, center: Point3, axis: Vec3, sweep: f64) -> Curve {
        let (knots, ctrl) = arc_nurbs(start, center, axis, sweep).unwrap();
        let (points, weights): (Vec<Point3>, Vec<f64>) = ctrl
            .into_iter()
            .map(|h| (Point3::new(h[0] / h[3], h[1] / h[3], h[2] / h[3]), h[3]))
            .unzip();
        Plain {
            degree: 2,
            knots,
            points,
            weights: Some(weights),
        }
        .curve()
        .unwrap()
    }

    #[test]
    fn a_rail_that_only_touches_a_plane_does_not_cross_it_there() {
        let k = Kernel::default();
        // touches z = 0 at x = 1, crosses it at x = 2.5
        let rail = Plain {
            degree: 1,
            knots: vec![0.0, 0.0, 1.0, 2.0, 3.0, 3.0],
            points: vec![
                Point3::new(0.0, 0.0, 1.0),
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(2.0, 0.0, 1.0),
                Point3::new(3.0, 0.0, -1.0),
            ],
            weights: None,
        }
        .curve()
        .unwrap();
        let hits = rail_crossings_all(&k, &rail, Point3::ZERO, Vec3::Z).unwrap();
        assert!(
            matches!(hits.as_slice(), [(t, p)] if (t - 2.5).abs() < 1e-12 && (p.x - 2.5).abs() < 1e-12),
            "{hits:?}"
        );
        let in_span = |span| rail_crossing_in(&k, &rail, Point3::ZERO, Vec3::Z, span, 1e-3);
        assert!(
            in_span((0.5, 1.5)).is_err(),
            "only the touch is in the span"
        );
        assert!((in_span((0.5, 3.0)).unwrap().0 - 2.5).abs() < 1e-12);

        // the rail's own end in the plane is a crossing: a rail may start on its first section
        let start = Point3::new(0.0, 0.0, 1.0);
        let hits = rail_crossings_all(&k, &rail, start, Vec3::Z).unwrap();
        assert!(
            matches!(hits.as_slice(), [(t, _)] if *t == 0.0),
            "the start crosses, the touch at x = 2 does not: {hits:?}"
        );

        // a section on the touch is refused, though the rail crosses its plane elsewhere
        let on_touch = line_curve(Point3::new(0.9, 0.0, 0.0), Point3::new(1.1, 0.0, 0.0));
        let below = line_curve(Point3::new(2.65, 0.0, -0.5), Point3::new(2.85, 0.0, -0.5));
        let section = |z: f64, x: f64, curve| RailSection {
            origin: Point3::new(x, 0.0, z),
            normal: Vec3::Z,
            curves: vec![curve],
        };
        let err = loft_rails(
            &mut Kernel::default(),
            &[section(0.0, 1.0, &on_touch), section(-0.5, 2.75, &below)],
            &[&rail],
            &RailLoftOptions::new(1e-3),
        )
        .unwrap_err();
        assert!(
            err.to_string()
                .contains("a rail has to pass through every section"),
            "{err}"
        );
    }

    #[test]
    fn a_rails_only_crossing_counts_only_in_its_span() {
        let k = Kernel::default();
        let rail = line_curve(Point3::ZERO, Point3::new(0.0, 0.0, 10.0));
        let at = Point3::new(0.0, 0.0, 5.0);
        let in_span = |span| rail_crossing_in(&k, &rail, at, Vec3::Z, span, 1e-3);
        assert!((in_span((0.4, 0.6)).unwrap().0 - 0.5).abs() < 1e-12);
        assert!((in_span((0.6, 0.4)).unwrap().0 - 0.5).abs() < 1e-12);
        // 1 mm past the span's end, and 0.0005 mm past it, within the loft's tolerance
        assert!(in_span((0.0, 0.4)).is_err());
        assert!((in_span((0.0, 0.49995)).unwrap().0 - 0.5).abs() < 1e-12);

        // a rail that goes 1 mm away and comes back within the tolerance of the span's start:
        // its crossing there is not the span's
        let looping = Plain {
            degree: 1,
            knots: vec![0.0, 0.0, 1.0, 2.0, 3.0, 4.0, 4.0],
            points: vec![
                Point3::new(0.0, 0.0, 1e-4),
                Point3::new(0.0, 0.0, 1.0),
                Point3::new(1.0, 0.0, 1.0),
                Point3::new(5e-4, 0.0, -1e-4),
                Point3::new(10.0, 0.0, 1.0),
            ],
            weights: None,
        }
        .curve()
        .unwrap();
        let low = Point3::new(0.0, 0.0, 6e-5);
        assert_eq!(
            rail_crossings_all(&k, &looping, low, Vec3::Z)
                .unwrap()
                .len(),
            2
        );
        assert!(rail_crossing_in(&k, &looping, low, Vec3::Z, (0.0, 1.0), 1e-3).is_err());
    }

    #[test]
    fn a_u_bend_railed_loft_brackets_crossings_to_each_span() {
        let mut k = Kernel::default();
        let l0 = line_curve(Point3::new(9.0, 0.0, 0.0), Point3::new(11.0, 0.0, 0.0));
        let l1 = line_curve(Point3::new(0.0, 0.0, 9.0), Point3::new(0.0, 0.0, 11.0));
        let l2 = line_curve(Point3::new(-9.0, 0.0, 0.0), Point3::new(-11.0, 0.0, 0.0));
        let rail = arc_curve(
            Point3::new(11.0, 0.0, 0.0),
            Point3::ZERO,
            Vec3::new(0.0, -1.0, 0.0),
            std::f64::consts::PI,
        );
        let s0 = RailSection {
            origin: Point3::new(10.0, 0.0, 0.0),
            normal: Vec3::Z,
            curves: vec![&l0],
        };
        let s1 = RailSection {
            origin: Point3::new(0.0, 0.0, 10.0),
            normal: Vec3::new(-1.0, 0.0, 0.0),
            curves: vec![&l1],
        };
        let s2 = RailSection {
            origin: Point3::new(-10.0, 0.0, 0.0),
            normal: Vec3::new(0.0, 0.0, -1.0),
            curves: vec![&l2],
        };
        let opts = RailLoftOptions::new(1e-3);
        let loft = loft_rails(
            &mut k,
            &[s0.clone(), s1.clone(), s2.clone()],
            &[&rail],
            &opts,
        )
        .expect("U-bend railed loft must bracket crossings to each span");
        assert!(loft.bounds[0] <= 1e-3, "{:?}", loft.bounds);

        // Non-monotonic planar section order must be rejected.
        let err = loft_rails(&mut k, &[s0, s2, s1], &[&rail], &opts).unwrap_err();
        assert!(
            err.to_string()
                .contains("a guide rail turns back between sections"),
            "unexpected error for non-monotonic planar order: {err}"
        );

        // Two rails meeting at a closed section's seam (g = 0 vs g = n) must be rejected.
        let a0 = arc_curve(
            Point3::new(10.0, 0.0, 0.0),
            Point3::ZERO,
            Vec3::Z,
            std::f64::consts::PI,
        );
        let a1 = arc_curve(
            Point3::new(-10.0, 0.0, 0.0),
            Point3::ZERO,
            Vec3::Z,
            std::f64::consts::PI,
        );
        let b0 = arc_curve(
            Point3::new(10.0, 0.0, 10.0),
            Point3::new(0.0, 0.0, 10.0),
            Vec3::Z,
            std::f64::consts::PI,
        );
        let b1 = arc_curve(
            Point3::new(-10.0, 0.0, 10.0),
            Point3::new(0.0, 0.0, 10.0),
            Vec3::Z,
            std::f64::consts::PI,
        );
        let r_plus = line_curve(
            Point3::new(10.0, 1e-13, 0.0),
            Point3::new(10.0, 1e-13, 10.0),
        );
        let r_minus = line_curve(
            Point3::new(10.0, -1e-13, 0.0),
            Point3::new(10.0, -1e-13, 10.0),
        );
        let (g_plus, _, _) =
            closest_on_section(&k, &[&a0, &a1], None, Point3::new(10.0, 1e-13, 0.0)).unwrap();
        let (g_minus, _, _) =
            closest_on_section(&k, &[&a0, &a1], None, Point3::new(10.0, -1e-13, 0.0)).unwrap();
        assert!(
            g_plus < 0.5 && g_minus > 1.5,
            "expected opposite sides of closed seam: g_plus={g_plus}, g_minus={g_minus}"
        );
        let c0 = RailSection {
            origin: Point3::ZERO,
            normal: Vec3::Z,
            curves: vec![&a0, &a1],
        };
        let c1 = RailSection {
            origin: Point3::new(0.0, 0.0, 10.0),
            normal: Vec3::Z,
            curves: vec![&b0, &b1],
        };
        let closed_opts = RailLoftOptions {
            closed: true,
            ..RailLoftOptions::new(1e-3)
        };
        let err = loft_rails(&mut k, &[c0, c1], &[&r_plus, &r_minus], &closed_opts).unwrap_err();
        assert!(
            err.to_string()
                .contains("the two guide rails meet a section at the same point"),
            "unexpected error for closed-seam duplicate rails: {err}"
        );

        // Directly verify check_distinct_anchors uses physical points instead of wire parameters:
        // distinct physical points 10 mm apart with |g_a - g_b| = 1e-14 pass, while opposite-seam
        // parameters (g = 0.0 vs g = 2.0) at 2e-13 physical separation are rejected.
        let distinct = [
            vec![Anchor {
                g: 0.0,
                nudge: Vec3::ZERO,
                t: 0.0,
                hit: Point3::new(0.0, 0.0, 0.0),
            }],
            vec![Anchor {
                g: 1e-14,
                nudge: Vec3::ZERO,
                t: 0.0,
                hit: Point3::new(10.0, 0.0, 0.0),
            }],
        ];
        assert!(check_distinct_anchors(&distinct, 20.0).is_ok());

        let seam_dup = [
            vec![Anchor {
                g: 0.0,
                nudge: Vec3::ZERO,
                t: 0.0,
                hit: Point3::new(10.0, 1e-13, 0.0),
            }],
            vec![Anchor {
                g: 2.0,
                nudge: Vec3::ZERO,
                t: 0.0,
                hit: Point3::new(10.0, -1e-13, 0.0),
            }],
        ];
        let err = check_distinct_anchors(&seam_dup, 20.0).unwrap_err();
        assert!(
            err.to_string()
                .contains("the two guide rails meet a section at the same point"),
            "unexpected error for seam duplicate anchors: {err}"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
