
    use super::*;

    const TOL: f64 = 1e-6;
    const SIN: f64 = 1.745_329_243_133_368e-4;

    /// The floor's arc of #18064's corner round: centre (4, 248, 7), radius 1.15, in z = 7.
    fn round() -> Carrier {
        Carrier::Circle {
            origin: Point3::new(4.0, 248.0, 7.0),
            x: Point3::new(1.0, 0.0, 0.0),
            y: Point3::new(0.0, 1.0, 0.0),
            normal: Point3::new(0.0, 0.0, 1.0),
            radius: 1.15,
        }
    }

    fn line(point: [f64; 3], direction: [f64; 3]) -> Carrier {
        let (_, direction) = Point3::from_array(direction).length_and_unit().unwrap();
        Carrier::Line {
            point: Point3::from_array(point),
            direction,
        }
    }

    /// The round's quarter from (2.85, 248, 7) to (4, 249.15, 7), with its middle.
    fn quarter() -> [Point3; 3] {
        let h = core::f64::consts::FRAC_1_SQRT_2 * 1.15;
        [
            Point3::new(2.85, 248.0, 7.0),
            Point3::new(4.0 - h, 248.0 + h, 7.0),
            Point3::new(4.0, 249.15, 7.0),
        ]
    }

    fn points(k: Carrier) -> Option<Vec<Point3>> {
        let [a, m, b] = quarter();
        match meet(round(), k, [a, b], TOL, SIN) {
            Meet::Points(ps) => Some(
                ps.into_iter()
                    .filter(|&p| on_stretch(round(), [a, m, b], p, TOL))
                    .collect(),
            ),
            _ => None,
        }
    }

    #[test]
    fn a_line_tangent_to_the_arc_meets_it_at_the_touching_point() {
        // #18064's K: the floor's line y = 249.15 in z = 7
        let ps = points(line([0.0, 249.15, 7.0], [1.0, 0.0, 0.0])).unwrap();
        assert_eq!(ps.len(), 1);
        assert!((ps[0] - Point3::new(4.0, 249.15, 7.0)).length() <= 1e-12);
    }

    #[test]
    fn a_line_crossing_the_arc_meets_it_twice() {
        // y = 248.5 crosses the circle at x = 4 -+ sqrt(1.15^2 - 0.25); only the -x one is
        // on the quarter
        let x = (1.15_f64 * 1.15 - 0.25).sqrt();
        let [a, m, b] = quarter();
        let Meet::Points(all) = meet(
            round(),
            line([0.0, 248.5, 7.0], [1.0, 0.0, 0.0]),
            [a, b],
            TOL,
            SIN,
        ) else {
            panic!("decided");
        };
        assert_eq!(all.len(), 2);
        let on: Vec<_> = all
            .into_iter()
            .filter(|&p| on_stretch(round(), [a, m, b], p, TOL))
            .collect();
        assert_eq!(on.len(), 1);
        assert!((on[0] - Point3::new(4.0 - x, 248.5, 7.0)).length() <= 1e-12);
    }

    #[test]
    fn a_line_apart_from_the_arc_does_not_meet_it() {
        assert!(points(line([0.0, 249.5, 7.0], [1.0, 0.0, 0.0]))
            .unwrap()
            .is_empty());
        // parallel to the plane, above it
        assert!(points(line([0.0, 249.15, 7.5], [1.0, 0.0, 0.0]))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn a_line_through_the_plane_meets_the_arc_where_it_pierces_it() {
        // the vertical line through (4, 249.15)
        let ps = points(line([4.0, 249.15, 0.0], [0.0, 0.0, 1.0])).unwrap();
        assert_eq!(ps.len(), 1);
        assert!((ps[0] - Point3::new(4.0, 249.15, 7.0)).length() <= 1e-12);
    }

    #[test]
    fn a_near_coplanar_line_crossing_the_arc_inside_is_undecided() {
        // the review's case: the right half of the unit circle in z = 0, and a line through
        // its midpoint (1, 0, 0) rising 1e-4 per unit, below the angle tolerance. The feet
        // of both arc ends sit 1e-4 below the plane, but the line crosses the arc
        let e = Carrier::Circle {
            origin: Point3::new(0.0, 0.0, 0.0),
            x: Point3::new(1.0, 0.0, 0.0),
            y: Point3::new(0.0, 1.0, 0.0),
            normal: Point3::new(0.0, 0.0, 1.0),
            radius: 1.0,
        };
        let stretch = [Point3::new(0.0, -1.0, 0.0), Point3::new(0.0, 1.0, 0.0)];
        let k = line([1.0, 0.0, 0.0], [1.0, 0.0, 1e-4]);
        assert!(matches!(meet(e, k, stretch, TOL, SIN), Meet::Undecided));
        // in the plane the tangent line is still decided, at its touching point
        let Meet::Points(ps) = meet(e, line([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]), stretch, TOL, SIN)
        else {
            panic!("decided");
        };
        assert_eq!(ps.len(), 1);
        assert!((ps[0] - Point3::new(1.0, 0.0, 0.0)).length() <= 1e-12);
        // and a line below the plane over the whole circle stays apart
        let k = line([1.0, 0.0, -0.5], [1.0, 0.0, 1e-4]);
        let Meet::Points(ps) = meet(e, k, stretch, TOL, SIN) else {
            panic!("decided");
        };
        assert!(ps.is_empty());
    }

    #[test]
    fn a_shallow_line_through_the_plane_near_the_circle_is_undecided() {
        // the delta review's case: the unit circle in z = 0 and a line through
        // (1.001, 0, 0) with direction (-1, 0, 2e-4), just past the angle tolerance. It
        // crosses the plane 1e-3 off the circle but passes within 2e-7 of it near (1, 0, 0)
        let e = Carrier::Circle {
            origin: Point3::new(0.0, 0.0, 0.0),
            x: Point3::new(1.0, 0.0, 0.0),
            y: Point3::new(0.0, 1.0, 0.0),
            normal: Point3::new(0.0, 0.0, 1.0),
            radius: 1.0,
        };
        let stretch = [Point3::new(0.0, -1.0, 0.0), Point3::new(0.0, 1.0, 0.0)];
        let k = line([1.001, 0.0, 0.0], [-1.0, 0.0, 2e-4]);
        assert!(matches!(meet(e, k, stretch, TOL, SIN), Meet::Undecided));
        // steep through the circle: the crossing itself
        let Meet::Points(ps) = meet(e, line([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]), stretch, TOL, SIN)
        else {
            panic!("decided");
        };
        assert_eq!(ps.len(), 1);
        assert!((ps[0] - Point3::new(1.0, 0.0, 0.0)).length() <= 1e-12);
        // steep and 1e-3 off the circle: apart
        let Meet::Points(ps) = meet(
            e,
            line([1.001, 0.0, 0.0], [0.0, 0.0, 1.0]),
            stretch,
            TOL,
            SIN,
        ) else {
            panic!("decided");
        };
        assert!(ps.is_empty());
    }

    #[test]
    fn a_shallow_line_meeting_the_circle_twice_within_its_window_is_undecided() {
        // the second delta review's case: the line leaves the unit circle at (1, 0, 0)
        // along the chord to (cos 4e-3, sin 4e-3, 0), rising 8e-7 over it, so dn is about
        // 2e-4. It crosses the plane on the circle, and comes back within 8e-7 of the
        // circle 4e-3 away: x alone would hide that second contact
        let e = Carrier::Circle {
            origin: Point3::new(0.0, 0.0, 0.0),
            x: Point3::new(1.0, 0.0, 0.0),
            y: Point3::new(0.0, 1.0, 0.0),
            normal: Point3::new(0.0, 0.0, 1.0),
            radius: 1.0,
        };
        let stretch = [
            Point3::new(1.0, 0.0, 0.0),
            Point3::new(det::cos(0.01f64), det::sin(0.01f64), 0.0),
        ];
        let t = 4e-3f64;
        let k = line([1.0, 0.0, 0.0], [det::cos(t) - 1.0, det::sin(t), 8e-7]);
        assert!(matches!(meet(e, k, stretch, TOL, SIN), Meet::Undecided));
        // steeper (dn about 0.24), the same chord is far outside the window: the crossing
        let k = line([1.0, 0.0, 0.0], [det::cos(t) - 1.0, det::sin(t), 1e-3]);
        let Meet::Points(ps) = meet(e, k, stretch, TOL, SIN) else {
            panic!("decided");
        };
        assert_eq!(ps.len(), 1);
        assert!((ps[0] - Point3::new(1.0, 0.0, 0.0)).length() <= 1e-12);
    }

    #[test]
    fn a_tilted_circle_is_flattened_only_within_the_tolerance() {
        // a circle of the round's radius crossing it, tilted about the x axis by sin θ
        let [a, _, b] = quarter();
        let tilted = |sin: f64| {
            let cos = (1.0 - sin * sin).sqrt();
            Carrier::Circle {
                origin: Point3::new(4.5, 248.0, 7.0),
                x: Point3::new(1.0, 0.0, 0.0),
                y: Point3::new(0.0, cos, sin),
                normal: Point3::new(0.0, -sin, cos),
                radius: 1.15,
            }
        };
        // below the angle tolerance, but 2 r sin θ = 2.3e-4 strays past TOL: undecided
        assert!(matches!(
            meet(round(), tilted(1e-4), [a, b], TOL, SIN),
            Meet::Undecided
        ));
        // 2 r sin θ = 2.3e-8: decided, with both crossings at x = 4.25 on the round
        let Meet::Points(ps) = meet(round(), tilted(1e-8), [a, b], TOL, SIN) else {
            panic!("decided");
        };
        assert_eq!(ps.len(), 2);
        for p in ps {
            assert!((p.x - 4.25).abs() <= 1e-12);
            assert!(((p - Point3::new(4.0, 248.0, 7.0)).length() - 1.15).abs() <= 1e-12);
        }
        // an offset of the centre from the plane counts too
        let lifted = Carrier::Circle {
            origin: Point3::new(4.5, 248.0, 7.0 + 2.0 * TOL),
            x: Point3::new(1.0, 0.0, 0.0),
            y: Point3::new(0.0, 1.0, 0.0),
            normal: Point3::new(0.0, 0.0, 1.0),
            radius: 1.15,
        };
        assert!(matches!(
            meet(round(), lifted, [a, b], TOL, SIN),
            Meet::Undecided
        ));
    }

    #[test]
    fn a_face_with_a_wider_zone_meets_e_within_its_own_gap() {
        let k = Kernel::default();
        // Z's zone wider than the range's tolerance: the gap E may have from Z rules
        let wide = z_tolerance(&k, TOL, 1e-6, 1e-4);
        assert!((wide - xsect_tol_3d_from_zones(&k, 1e-6, 1e-4)).abs() <= 0.0);
        assert!(wide > TOL);
        // a narrower Z keeps the range's tolerance
        assert!((z_tolerance(&k, TOL, 1e-9, 1e-9) - TOL).abs() <= 0.0);
        // a K line through the quarter's interior 5 TOL off the round's plane: apart at the
        // range's tolerance, met (so the witness refuses) at Z's
        let [a, m, b] = quarter();
        let kl = [Curve::new(CurveKind::Line(
            crate::curve::line::Line::create_canonical(
                Point3::new(0.0, 248.5, 7.0 + 5.0 * TOL),
                Point3::new(1.0, 0.0, 0.0),
            ),
        ))];
        let narrow = stretch_points(round(), &kl, [a, m, b], TOL, SIN).unwrap();
        assert!(narrow.is_empty());
        let at_z = stretch_points(round(), &kl, [a, m, b], wide, SIN).unwrap();
        assert_eq!(at_z.len(), 1);
    }

    #[test]
    fn the_arc_itself_overlaps() {
        let [a, _, b] = quarter();
        assert!(matches!(
            meet(round(), round(), [a, b], TOL, SIN),
            Meet::Overlap
        ));
    }

    #[test]
    fn circles_tangent_externally_and_internally_meet_once() {
        let [a, _, b] = quarter();
        let other = |cx: f64, r: f64| Carrier::Circle {
            origin: Point3::new(cx, 248.0, 7.0),
            x: Point3::new(1.0, 0.0, 0.0),
            y: Point3::new(0.0, 1.0, 0.0),
            normal: Point3::new(0.0, 0.0, 1.0),
            radius: r,
        };
        for (cx, r, want) in [(0.85, 2.0, 2.85), (3.35, 0.5, 2.85)] {
            let Meet::Points(ps) = meet(round(), other(cx, r), [a, b], TOL, SIN) else {
                panic!("decided");
            };
            // exactly tangent: one point, or two that rounding splits by no more than
            // sqrt(2 r eps)
            assert!(!ps.is_empty() && ps.len() <= 2);
            for p in ps {
                assert!((p - Point3::new(want, 248.0, 7.0)).length() <= 1e-6);
            }
        }
    }

    #[test]
    fn circles_inside_the_tangent_band_that_cross_give_their_true_crossings() {
        // radii 1.15 and 1.149, centres 0.001 + 5e-7 apart: |d - (r1 - r2)| <= TOL, but the
        // circles cross well away from the touching point
        let [a, _, b] = quarter();
        let inner = Carrier::Circle {
            origin: Point3::new(4.0 + 0.001 + 5e-7, 248.0, 7.0),
            x: Point3::new(1.0, 0.0, 0.0),
            y: Point3::new(0.0, 1.0, 0.0),
            normal: Point3::new(0.0, 0.0, 1.0),
            radius: 1.149,
        };
        let Meet::Points(ps) = meet(round(), inner, [a, b], TOL, SIN) else {
            panic!("decided");
        };
        assert_eq!(ps.len(), 2);
        let touch = Point3::new(4.0 + 1.15, 248.0, 7.0);
        for p in ps {
            assert!((p - touch).length() > 1e-3, "{p:?}");
        }
    }

    #[test]
    fn a_line_inside_the_tangent_band_gives_both_crossings() {
        // y = 249.15 - 5e-7: within TOL of tangent, crossing twice sqrt(2 r 5e-7) either side
        let [a, _, b] = quarter();
        let Meet::Points(ps) = meet(
            round(),
            line([0.0, 249.15 - 5e-7, 7.0], [1.0, 0.0, 0.0]),
            [a, b],
            TOL,
            SIN,
        ) else {
            panic!("decided");
        };
        assert_eq!(ps.len(), 2);
        let half = (1.15_f64 * 1.15 - (1.15 - 5e-7) * (1.15 - 5e-7)).sqrt();
        assert!((ps[0].x - (4.0 - half)).abs() <= 1e-9);
        assert!((ps[1].x - (4.0 + half)).abs() <= 1e-9);
    }

    #[test]
    fn a_near_parallel_line_that_changes_side_along_the_stretch_is_undecided() {
        let e = line([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let stretch = [Point3::new(0.0, 0.0, 0.0), Point3::new(2.0, 0.0, 0.0)];
        // through (1, 0) at a slope below the angle tolerance: 1e-5 off at either end, on
        // opposite sides
        let k = line([1.0, 0.0, 0.0], [1.0, 1e-5, 0.0]);
        assert!(matches!(meet(e, k, stretch, TOL, SIN), Meet::Undecided));
        // the same slope wholly on one side stays apart
        let k = line([1.0, 1e-3, 0.0], [1.0, 1e-5, 0.0]);
        let Meet::Points(ps) = meet(e, k, stretch, TOL, SIN) else {
            panic!("decided");
        };
        assert!(ps.is_empty());
    }

    #[test]
    fn a_line_along_the_plane_that_leaves_it_along_the_stretch_is_undecided() {
        // a line tilted out of z = 7 below the angle tolerance, in the plane at one end of the
        // quarter and 1e-5 above it at the other
        let [a, _, b] = quarter();
        let dir = b - a;
        let rise = 1e-5 / dir.length();
        let k = line([a.x, a.y, 7.0], [dir.x, dir.y, rise * dir.length()]);
        assert!(matches!(
            meet(round(), k, [a, b], TOL, SIN),
            Meet::Undecided
        ));
    }

    #[test]
    fn a_stretch_inside_the_band_of_nearly_equal_circles_is_kept() {
        // radii 1.15 and 1.14 touching inside: R = r1 r2 / |r1 - r2| ~ 131, so the band is
        // 2 sqrt(2 R TOL) ~ 0.032, well past the 2 sqrt(2 r TOL) ~ 0.003 of the larger radius
        let k = [Curve::from(
            crate::curve::ellipse::Ellipse::new_circle(
                &Kernel::default(),
                Point3::new(4.01, 248.0, 7.0),
                Vec3::X,
                Vec3::Y,
                Extent1d::from_raw(0.0, 360.0),
                1.14,
                &crate::curve::ellipse::EllipseOptions::default(),
            )
            .unwrap(),
        )];
        let at = |angle: f64| {
            Point3::new(
                4.0 + 1.15 * det::cos(angle),
                248.0 + 1.15 * det::sin(angle),
                7.0,
            )
        };
        let s = 0.01 / 1.15;
        assert!(stretch_points(round(), &k, [at(s), at(s / 2.0), at(0.0)], TOL, SIN).is_none());
    }

    #[test]
    fn circles_in_crossed_planes_are_undecided() {
        let [a, _, b] = quarter();
        let upright = Carrier::Circle {
            origin: Point3::new(4.0, 248.0, 7.0),
            x: Point3::new(1.0, 0.0, 0.0),
            y: Point3::new(0.0, 0.0, 1.0),
            normal: Point3::new(0.0, -1.0, 0.0),
            radius: 1.15,
        };
        assert!(matches!(
            meet(round(), upright, [a, b], TOL, SIN),
            Meet::Undecided
        ));
    }

    #[test]
    fn a_line_edge_meets_a_line_once_or_overlaps_it() {
        let e = line([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let stretch = [Point3::new(0.0, 0.0, 0.0), Point3::new(2.0, 0.0, 0.0)];
        let Meet::Points(ps) = meet(
            e,
            line([1.0, -1.0, 0.0], [0.0, 1.0, 0.0]),
            stretch,
            TOL,
            SIN,
        ) else {
            panic!("decided");
        };
        assert_eq!(ps.len(), 1);
        assert!((ps[0] - Point3::new(1.0, 0.0, 0.0)).length() <= 1e-12);
        assert!(matches!(
            meet(
                e,
                line([5.0, 0.0, 0.0], [-1.0, 0.0, 0.0]),
                stretch,
                TOL,
                SIN
            ),
            Meet::Overlap
        ));
        // skew lines a unit apart
        let Meet::Points(ps) = meet(e, line([1.0, 0.0, 1.0], [0.0, 1.0, 0.0]), stretch, TOL, SIN)
        else {
            panic!("decided");
        };
        assert!(ps.is_empty());
    }

    #[test]
    fn a_stretch_inside_the_tolerance_band_of_a_touch_is_kept() {
        // the band along which y = 249.15 stays within TOL of the round: 2 sqrt(2 r TOL)
        let band = 2.0 * (2.0 * 1.15 * TOL).sqrt();
        let k = [Curve::new(CurveKind::Line(
            crate::curve::line::Line::create_canonical(
                Point3::new(0.0, 249.15, 7.0),
                Point3::new(1.0, 0.0, 0.0),
            ),
        ))];
        let at = |angle: f64| {
            Point3::new(
                4.0 + 1.15 * det::cos(angle),
                248.0 + 1.15 * det::sin(angle),
                7.0,
            )
        };
        let top = core::f64::consts::FRAC_PI_2;
        let short = band / 1.15 * 0.9;
        assert!(stretch_points(
            round(),
            &k,
            [at(top + short), at(top + short / 2.0), at(top)],
            TOL,
            SIN
        )
        .is_none());
        let long = band / 1.15 * 2.0;
        let ps = stretch_points(
            round(),
            &k,
            [at(top + long), at(top + long / 2.0), at(top)],
            TOL,
            SIN,
        )
        .unwrap();
        assert_eq!(ps.len(), 1);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
