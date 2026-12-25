
    use super::*;

    /// A square corner turning left, (1, 0) then (0, 1), at the origin, the walls moved 1 to the
    /// right (outwards, so they open out): the incoming end moves to (0, -1) and the outgoing start
    /// to (1, 0). Round joins them by the quarter arc of radius 1 about the corner, from -90 deg
    /// through +90 deg; Tangent runs the line y = -1 on and the line x = 1 back to where they
    /// cross, (1, -1).
    #[test]
    fn an_opening_corner_is_closed_round_or_by_its_tangents() {
        let (o, tin, tout) = (
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(0.0, 1.0),
        );
        let round = opening_corner(o, tin, o, tout, 1.0, true);
        assert_eq!(
            (round.end, round.start),
            (Vec2::new(0.0, -1.0), Vec2::new(1.0, 0.0))
        );
        let [Some(arc), None] = round.pieces else {
            panic!("{round:?}")
        };
        assert!(
            matches!(arc, Seg2::Arc { radius, .. } if radius == 1.0),
            "{arc:?}"
        );
        assert!(
            arc.start().dist(round.end) < 1e-15 && arc.end().dist(round.start) < 1e-15,
            "{arc:?}"
        );
        let flat = opening_corner(o, tin, o, tout, 1.0, false);
        let [Some(Seg2::Line { a, b }), Some(Seg2::Line { a: c, b: e })] = flat.pieces else {
            panic!("{flat:?}")
        };
        assert_eq!(
            (a, b, c, e),
            (
                flat.end,
                Vec2::new(1.0, -1.0),
                Vec2::new(1.0, -1.0),
                flat.start
            )
        );
    }

    /// A circle of radius 1e6 about (-1e6, 0) and one of radius 0.002 about (0, -0.001) cross
    /// 0.001 from the small one's centre (#32786 review): the point lies on both circles, within
    /// their rounding. The plain formula lost `l^2 - r^2` of the large one and gave a point
    /// 0.001 off the small circle.
    #[test]
    fn circles_of_very_different_radii_cross_on_both() {
        let (c0, r0) = (Vec2::new(-1e6, 0.0), 1e6);
        let (c1, r1) = (Vec2::new(0.0, -0.001), 0.002);
        let p = circles_cross(c0, r0, c1, r1, 0.0, Vec2::new(0.0, 0.0)).unwrap();
        assert!(
            (p.dist(c1) - r1).abs() < 1e-12,
            "{} off the small circle",
            p.dist(c1) - r1
        );
        assert!(
            (p.dist(c0) - r0).abs() < 1e-9,
            "{} off the large circle",
            p.dist(c0) - r0
        );
        assert_eq!(
            circles_cross(c1, r1, c0, r0, 0.0, Vec2::new(0.0, 0.0)),
            Some(p)
        );
    }

    /// Circles of radius 1 and 2 touch when their centres lie 1 or 3 apart, and the allowance is
    /// on that distance, as kernel-solidcore's all-arc sections took it (#32786 review): 0.75e-9
    /// inside an inner touch is a touch with a slack of 1e-9, and 1.25e-9 past an outer one is a
    /// miss. A slack on the crossing's offset from the small centre turned both the other way.
    #[test]
    fn circles_touch_within_the_slack_on_their_centres_distance() {
        let o = Vec2::new(0.0, 0.0);
        let inner = circles_cross(o, 2.0, Vec2::new(1.0 - 0.75e-9, 0.0), 1.0, 1e-9, o);
        assert!(
            inner.is_some_and(|p| (p.dist(o) - 2.0).abs() < 1e-8),
            "{inner:?}"
        );
        assert_eq!(
            circles_cross(o, 2.0, Vec2::new(3.0 + 1.25e-9, 0.0), 1.0, 1e-9, o),
            None
        );
        assert!(circles_cross(o, 2.0, Vec2::new(3.0 + 0.75e-9, 0.0), 1.0, 1e-9, o).is_some());
        assert_eq!(
            circles_cross(o, 2.0, Vec2::new(1.0 - 1.25e-9, 0.0), 1.0, 1e-9, o),
            None
        );
    }

    /// An arc of TAU - 0.4 (radius 0.11, from 0.2) cut between its circle's crossings with its
    /// moved chord, (-0.0893, +-0.0642), keeps the short arc of 1.246 on the same side (#32786
    /// review): its sweep shrank by more than PI, which the old test refused. The same points
    /// the other way round give the arc over the other side, which is still refused.
    #[test]
    fn a_long_arc_cut_much_shorter_is_kept_and_one_turned_round_is_not() {
        let arc = Seg2::Arc {
            center: Vec2::new(0.0, 0.0),
            radius: 0.11,
            start: 0.2,
            sweep: std::f64::consts::TAU - 0.4,
        };
        let (a, b) = (
            Vec2::new(-0.089_334_22, 0.064_182_53),
            Vec2::new(-0.089_334_22, -0.064_182_53),
        );
        let Some(Seg2::Arc { sweep, .. }) = arc_between(&arc, a, b) else {
            panic!("the shortened arc must be kept");
        };
        assert!((sweep - 1.246_008_24).abs() < 1e-6, "{sweep}");
        assert!(arc_between(&arc, b, a).is_none());
    }

    /// A half disc of radius 11 on the x axis, its arc moved in by 1 (radius 10) and its diameter
    /// moved up by 1 (y = 1): the corners go to where the circle crosses the line, x = ±sqrt(99),
    /// not to the old ends' (±10, 0). Two arcs of different circles meet where the circles cross.
    #[test]
    fn a_moved_arc_and_line_meet_where_circle_and_line_cross() {
        let o = Vec2::new(0.0, 0.0);
        let arc = Seg2::Arc {
            center: o,
            radius: 11.0,
            start: 0.0,
            sweep: std::f64::consts::PI,
        };
        let moved = Seg2::Arc {
            center: o,
            radius: 10.0,
            start: 0.0,
            sweep: std::f64::consts::PI,
        };
        // the diameter from (-11, 0) to (11, 0): its right is -y, so a move of -1 lifts it to y = 1
        let line = Seg2::Line {
            a: Vec2::new(-11.0, 0.0),
            b: Vec2::new(11.0, 0.0),
        };
        let at =
            moved_corner(&arc, Some(&moved), &line, None, Vec2::new(-11.0, 0.0), -1.0).unwrap();
        assert!(
            (at.x + 99f64.sqrt()).abs() < 1e-12 && (at.y - 1.0).abs() < 1e-12,
            "{at:?}"
        );
        let at = moved_corner(&line, None, &arc, Some(&moved), Vec2::new(11.0, 0.0), -1.0).unwrap();
        assert!(
            (at.x - 99f64.sqrt()).abs() < 1e-12 && (at.y - 1.0).abs() < 1e-12,
            "{at:?}"
        );
        // a line from far away to a small circle (the review of #32789): from (-100000, 0) to
        // (0.001, 0), moved 0.0001 to its right (y = -0.0001), meets the circle of radius 0.0011
        // at x = sqrt(0.0011^2 - 0.0001^2); the old `b^2 - (|w|^2 - r^2)` gave 0.00138
        let small = Seg2::Arc {
            center: o,
            radius: 0.0011,
            start: 0.0,
            sweep: 1.0,
        };
        let far = Seg2::Line {
            a: Vec2::new(-100_000.0, 0.0),
            b: Vec2::new(0.001, 0.0),
        };
        let at = moved_corner(
            &far,
            None,
            &small,
            Some(&small),
            Vec2::new(0.001, 0.0),
            0.0001,
        )
        .unwrap();
        let x = (0.0011f64 * 0.0011 - 0.0001 * 0.0001).sqrt();
        assert!(
            (at.x - x).abs() < 1e-12 && (at.y + 0.0001).abs() < 1e-15,
            "{at:?}, expected ({x}, -0.0001)"
        );
        // a diagonal line from far away (the second review): from (-1e9, -1e9) to (s, s) on y = x,
        // moved 0.0001 to its right, meets the same circle at the foot of the origin on it plus
        // sqrt(r^2 - d^2) along it; anchored at its far end it was 1.7e-7 off
        let s = 0.000_707_106_781;
        let diag = Seg2::Line {
            a: Vec2::new(-1e9, -1e9),
            b: Vec2::new(s, s),
        };
        let at = moved_corner(&diag, None, &small, Some(&small), Vec2::new(s, s), 0.0001).unwrap();
        let u = std::f64::consts::FRAC_1_SQRT_2;
        let along = (0.0011f64 * 0.0011 - 0.0001 * 0.0001).sqrt();
        let want = Vec2::new(0.0001 * u + u * along, -0.0001 * u + u * along);
        assert!(at.dist(want) < 1e-15, "{at:?}, expected {want:?}");
        // nearly touching, from the third review: an arc of radius 100 about the origin, moved
        // -99.99 to radius 0.01, after a line from (99.980001000025, -0.9998) to its start (100, 0)
        // moved the same; the line lands 1e-14 off the circle by rounding, a touch, not a miss
        let big = Seg2::Arc {
            center: o,
            radius: 100.0,
            start: 0.0,
            sweep: 1.0,
        };
        let shrunk = Seg2::Arc {
            center: o,
            radius: 100.0 - 99.99,
            start: 0.0,
            sweep: 1.0,
        };
        let chord = Seg2::Line {
            a: Vec2::new(99.980_001_000_025, -0.9998),
            b: Vec2::new(100.0, 0.0),
        };
        let at = moved_corner(
            &chord,
            None,
            &big,
            Some(&shrunk),
            Vec2::new(100.0, 0.0),
            -99.99,
        )
        .expect("the moved line touches the shrunk circle");
        assert!((at.dist(o) - (100.0 - 99.99)).abs() < 1e-12, "{at:?}");
        // a line touching the circle (y = -0.0011) still meets it, at its foot
        let at = moved_corner(
            &far,
            None,
            &small,
            Some(&small),
            Vec2::new(0.001, 0.0),
            0.0011,
        )
        .unwrap();
        assert!(at.x.abs() < 1e-9 && (at.y + 0.0011).abs() < 1e-15, "{at:?}");
        // circles of radius 5 about (0, 0) and (6, 0) cross at x = 3, y = ±4: the one nearest (3, 5)
        let c1 = Seg2::Arc {
            center: Vec2::new(6.0, 0.0),
            radius: 5.0,
            start: 0.0,
            sweep: 1.0,
        };
        let c0 = Seg2::Arc {
            center: o,
            radius: 5.0,
            start: 0.0,
            sweep: 1.0,
        };
        let at = moved_corner(&c0, Some(&c0), &c1, Some(&c1), Vec2::new(3.0, 5.0), 0.0).unwrap();
        assert!(
            (at.x - 3.0).abs() < 1e-12 && (at.y - 4.0).abs() < 1e-12,
            "{at:?}"
        );
        // two lines are not this corner's; a line that misses the circle has none
        assert!(moved_corner(&line, None, &line, None, o, 1.0).is_none());
        assert!(moved_corner(&arc, Some(&moved), &line, None, o, -20.0).is_none());
    }

    /// The moved arc cut between the corners keeps its turn: from sqrt(99) round to -sqrt(99)
    /// through the top, counter-clockwise; a cut to one point keeps nothing.
    #[test]
    fn an_arc_cut_between_two_points_keeps_its_turn() {
        let o = Vec2::new(0.0, 0.0);
        let moved = Seg2::Arc {
            center: o,
            radius: 10.0,
            start: 0.0,
            sweep: std::f64::consts::PI,
        };
        let (a, b) = (
            Vec2::new(99f64.sqrt(), 1.0),
            Vec2::new(-(99f64.sqrt()), 1.0),
        );
        let Some(Seg2::Arc {
            start,
            sweep,
            radius,
            ..
        }) = arc_between(&moved, a, b)
        else {
            panic!("no arc");
        };
        let half = 1.0f64.det_atan2(99f64.sqrt());
        assert!(
            (start - half).abs() < 1e-12
                && (sweep - (std::f64::consts::PI - 2.0 * half)).abs() < 1e-12
        );
        assert!((radius - 10.0).abs() < 1e-15);
        assert!(arc_between(&moved, a, a).is_none());
        let line = Seg2::Line { a, b };
        assert!(arc_between(&line, a, b).is_none());
    }

    #[test]
    fn arc_between_keeps_asymmetric_sub_arcs_and_rejects_reversed_near_zero_cuts() {
        let pt = |angle: f64| Vec2::new(angle.det_cos(), angle.det_sin());
        let o = Vec2::new(0.0, 0.0);
        // 240° CCW arc trimmed asymmetrically to [0°, 40°] and [200°, 240°].
        let wide_ccw = Seg2::Arc {
            center: o,
            radius: 1.0,
            start: 0.0,
            sweep: 240.0_f64.to_radians(),
        };
        let Some(Seg2::Arc { sweep: s_first, .. }) =
            arc_between(&wide_ccw, pt(0.0), pt(40.0_f64.to_radians()))
        else {
            panic!("first 40° sub-arc of 240° CCW arc must be kept");
        };
        assert!((s_first - 40.0_f64.to_radians()).abs() < 1e-12, "{s_first}");
        let Some(Seg2::Arc { sweep: s_last, .. }) = arc_between(
            &wide_ccw,
            pt(200.0_f64.to_radians()),
            pt(240.0_f64.to_radians()),
        ) else {
            panic!("last 40° sub-arc of 240° CCW arc must be kept");
        };
        assert!((s_last - 40.0_f64.to_radians()).abs() < 1e-12, "{s_last}");
        assert!(arc_between(&wide_ccw, pt(40.0_f64.to_radians()), pt(0.0)).is_none());

        // 240° CW arc trimmed asymmetrically to [0°, -40°].
        let wide_cw = Seg2::Arc {
            center: o,
            radius: 1.0,
            start: 0.0,
            sweep: -240.0_f64.to_radians(),
        };
        let Some(Seg2::Arc { sweep: s_cw, .. }) =
            arc_between(&wide_cw, pt(0.0), pt(-40.0_f64.to_radians()))
        else {
            panic!("first 40° sub-arc of 240° CW arc must be kept");
        };
        assert!((s_cw + 40.0_f64.to_radians()).abs() < 1e-12, "{s_cw}");
        assert!(arc_between(&wide_cw, pt(-40.0_f64.to_radians()), pt(0.0)).is_none());

        // Slightly reversed near-zero cut near the start of a long arc must be rejected.
        let long_arc = Seg2::Arc {
            center: o,
            radius: 1.0,
            start: 0.0,
            sweep: 4.0,
        };
        assert!(arc_between(&long_arc, pt(0.1), pt(0.1 - 1e-12)).is_none());

        // Extension past original endpoints of a 90° arc.
        let quarter = Seg2::Arc {
            center: o,
            radius: 1.0,
            start: 0.0,
            sweep: std::f64::consts::FRAC_PI_2,
        };
        let Some(Seg2::Arc { sweep: s_ext, .. }) = arc_between(
            &quarter,
            pt(-15.0_f64.to_radians()),
            pt(105.0_f64.to_radians()),
        ) else {
            panic!("extended arc must be kept");
        };
        assert!((s_ext - 120.0_f64.to_radians()).abs() < 1e-12, "{s_ext}");
        assert!(
            arc_between(
                &quarter,
                pt(105.0_f64.to_radians()),
                pt(-15.0_f64.to_radians())
            )
            .is_none()
        );

        // Moving-gap extension: a 350° CCW unit arc closed through (0.4, 0) and offset by
        // d = 0.1 extends `start` past the original 355° gap midpoint (-5.216°) while `end`
        // extends to -5.327°, leaving a valid ~359.889° CCW arc.
        let almost_full = Seg2::Arc {
            center: o,
            radius: 1.0,
            start: 0.0,
            sweep: 350.0_f64.to_radians(),
        };
        let almost_full_moved = Seg2::Arc {
            center: o,
            radius: 1.1,
            start: 0.0,
            sweep: 350.0_f64.to_radians(),
        };
        let apex = Vec2::new(0.4, 0.0);
        let line_in = Seg2::Line {
            a: apex,
            b: almost_full.start(),
        };
        let line_out = Seg2::Line {
            a: almost_full.end(),
            b: apex,
        };
        let a_ext = moved_corner(
            &line_in,
            None,
            &almost_full,
            Some(&almost_full_moved),
            almost_full.start(),
            0.1,
        )
        .unwrap();
        let b_ext = moved_corner(
            &almost_full,
            Some(&almost_full_moved),
            &line_out,
            None,
            almost_full.end(),
            0.1,
        )
        .unwrap();
        let Some(Seg2::Arc {
            sweep: s_moving, ..
        }) = arc_between(&almost_full_moved, a_ext, b_ext)
        else {
            panic!("moving-gap extension past original midpoint must be kept");
        };
        assert!(
            (s_moving - 359.88877262_f64.to_radians()).abs() < 1e-6,
            "{s_moving}"
        );
        assert!(arc_between(&almost_full_moved, b_ext, a_ext).is_none());
        // Over-extending past a full turn across the gap must still be rejected.
        assert!(
            arc_between(
                &almost_full_moved,
                pt(-6.0_f64.to_radians()) * 1.1,
                pt(-5.0_f64.to_radians()) * 1.1,
            )
            .is_none()
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
