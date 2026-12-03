
    use std::f64::consts::PI;

    use super::*;

    const SMOOTH: f64 = 1e-6;

    /// A contour profile lying 1 into a sheet 2 thick, with the material on the right of the
    /// travel. A line along x to (10, 0) meets, at a right angle, a quarter turn of radius 10
    /// about the origin up to (0, 10). The line's surface is y = 1 and the arc's the circle of
    /// radius 9 (the material is outside it), so they cross at (√80, 1): the line ends there and
    /// the arc starts at atan2(1, √80) and still ends at (0, 9).
    #[test]
    fn a_sharp_corner_at_an_arc_meets_where_the_shifted_line_and_circle_cross() {
        let segs = [
            Seg2::Line {
                a: Vec2::ZERO,
                b: Vec2::new(10.0, 0.0),
            },
            Seg2::Arc {
                center: Vec2::ZERO,
                radius: 10.0,
                start: 0.0,
                sweep: PI / 2.0,
            },
        ];
        let out = offset_contour(&segs, 1.0, 2.0, false, SMOOTH).unwrap();
        let x = 80f64.sqrt();
        let Seg2::Line { a, b } = out[0] else {
            panic!("{out:?}")
        };
        assert!(a.dist(Vec2::new(0.0, 1.0)) < 1e-12, "{a:?}");
        assert!(
            (b.x - x).abs() < 1e-12 && (b.y - 1.0).abs() < 1e-12,
            "{b:?}"
        );
        let Seg2::Arc {
            center,
            radius,
            start,
            sweep,
        } = out[1]
        else {
            panic!("{out:?}")
        };
        let begin = det::atan2(1f64, x);
        assert_eq!((center, radius), (Vec2::ZERO, 9.0));
        assert!(
            (start - begin).abs() < 1e-12 && (sweep - (PI / 2.0 - begin)).abs() < 1e-12,
            "{start} {sweep}"
        );
        // The other way round (material on the left) the surfaces swap sides: y = −1 and
        // radius 11.
        let out = offset_contour(&segs, 1.0, 2.0, true, SMOOTH).unwrap();
        let Seg2::Arc { radius, start, .. } = out[1] else {
            panic!("{out:?}")
        };
        assert_eq!(radius, 11.0);
        assert!(
            (start - det::atan2(-1f64, 120f64.sqrt())).abs() < 1e-12,
            "{start}"
        );
    }

    /// Two quarter turns of radius 10 meeting at a right angle at (10, 0): up round the origin
    /// from (0, −10), then on round (10, 10) to (20, 10). With the material on the right both
    /// surfaces are circles of radius 9, whose centers are 10√2 apart: they cross at
    /// (5 ± k, 5 ∓ k) with k = √15.5, and the one by the corner is (5 + k, 5 − k).
    #[test]
    fn a_sharp_corner_between_two_arcs_meets_where_the_shifted_circles_cross() {
        let segs = [
            Seg2::Arc {
                center: Vec2::ZERO,
                radius: 10.0,
                start: -PI / 2.0,
                sweep: PI / 2.0,
            },
            Seg2::Arc {
                center: Vec2::new(10.0, 10.0),
                radius: 10.0,
                start: -PI / 2.0,
                sweep: PI / 2.0,
            },
        ];
        let out = offset_contour(&segs, 1.0, 2.0, false, SMOOTH).unwrap();
        let k = 15.5f64.sqrt();
        let meet = Vec2::new(5.0 + k, 5.0 - k);
        let Seg2::Arc {
            radius,
            start,
            sweep,
            ..
        } = out[0]
        else {
            panic!("{out:?}")
        };
        assert_eq!((radius, start), (9.0, -PI / 2.0));
        assert!(
            (sweep - (det::atan2(meet.y, meet.x) + PI / 2.0)).abs() < 1e-12,
            "{sweep}"
        );
        let Seg2::Arc {
            radius,
            start,
            sweep,
            ..
        } = out[1]
        else {
            panic!("{out:?}")
        };
        let begin = det::atan2(meet.y - 10.0, meet.x - 10.0);
        assert_eq!(radius, 9.0);
        assert!(
            (start - begin).abs() < 1e-12 && (start + sweep).abs() < 1e-12,
            "{start} {sweep}"
        );
    }

    /// Two lines at a right angle shift to meet at `corner + depth·(n1+n2)`; lines that turn
    /// back on each other, an arc thinner than the sheet and an empty profile are refused; a
    /// depth of zero gives the profile back.
    #[test]
    fn lines_meet_on_the_bisector_and_bad_profiles_are_refused() {
        let ell = [
            Seg2::Line {
                a: Vec2::ZERO,
                b: Vec2::new(10.0, 0.0),
            },
            Seg2::Line {
                a: Vec2::new(10.0, 0.0),
                b: Vec2::new(10.0, 10.0),
            },
        ];
        let out = offset_contour(&ell, 1.0, 2.0, false, SMOOTH).unwrap();
        let Seg2::Line { b, .. } = out[0] else {
            panic!("{out:?}")
        };
        assert!(b.dist(Vec2::new(9.0, 1.0)) < 1e-12, "{b:?}");
        assert_eq!(
            offset_contour(&ell, 0.0, 2.0, false, SMOOTH),
            Ok(ell.to_vec())
        );
        let back = [
            Seg2::Line {
                a: Vec2::ZERO,
                b: Vec2::new(10.0, 0.0),
            },
            Seg2::Line {
                a: Vec2::new(10.0, 0.0),
                b: Vec2::new(0.0, 0.0),
            },
        ];
        assert_eq!(
            offset_contour(&back, 1.0, 2.0, false, SMOOTH),
            Err(ContourRefusal::TurnsBack)
        );
        // Material inside a radius 1.5 arc, the sheet 2 thick: the inner face would pass the axis.
        let thin = [Seg2::Arc {
            center: Vec2::ZERO,
            radius: 1.5,
            start: 0.0,
            sweep: -PI / 2.0,
        }];
        assert_eq!(
            offset_contour(&thin, 0.4, 2.0, false, SMOOTH),
            Err(ContourRefusal::RadiusTooSmall)
        );
        assert_eq!(
            offset_contour(&[], 1.0, 2.0, false, SMOOTH),
            Err(ContourRefusal::ZeroLength)
        );
    }

    /// A quarter disc of radius 10 run counter-clockwise, its arc first: from (10, 0) round the
    /// origin to (0, 10), down the y axis, and along the x axis back to (10, 0), where the loop
    /// closes at a sharp corner beside the arc. Moved 1 to the left of the travel (inside), the
    /// lines are x = 1 and y = 1 and the arc's circle has radius 9; with s = √80 they cross at
    /// (1, s), (1, 1) and, where the loop closes, (s, 1). So the arc runs from atan2(1, s) to
    /// atan2(s, 1), and both lines end at those crossings. Moved 1 to the right (outside), the
    /// lines are x = −1 and y = −1, the circle has radius 11, and the loop closes at (√120, −1).
    #[test]
    fn a_closed_profile_meets_where_its_last_and_first_pieces_cross_beside_an_arc() {
        let quarter = [
            Seg2::Arc {
                center: Vec2::ZERO,
                radius: 10.0,
                start: 0.0,
                sweep: PI / 2.0,
            },
            Seg2::Line {
                a: Vec2::new(0.0, 10.0),
                b: Vec2::ZERO,
            },
            Seg2::Line {
                a: Vec2::ZERO,
                b: Vec2::new(10.0, 0.0),
            },
        ];
        let near = |p: Vec2, x: f64, y: f64| p.dist(Vec2::new(x, y)) < 1e-12;
        let out = offset_closed_contour(&quarter, 1.0, 0.0, false, SMOOTH).unwrap();
        let s = 80f64.sqrt();
        let [Seg2::Arc {
            center,
            radius,
            start,
            sweep,
        }, Seg2::Line { a: a1, b: b1 }, Seg2::Line { a: a2, b: b2 }] = out[..]
        else {
            panic!("{out:?}")
        };
        assert_eq!((center, radius), (Vec2::ZERO, 9.0));
        let begin = det::atan2(1f64, s);
        assert!(
            (start - begin).abs() < 1e-12 && (sweep - (det::atan2(s, 1.0) - begin)).abs() < 1e-12,
            "{start} {sweep}"
        );
        assert!(near(a1, 1.0, s) && near(b1, 1.0, 1.0), "{a1:?} {b1:?}");
        assert!(near(a2, 1.0, 1.0) && near(b2, s, 1.0), "{a2:?} {b2:?}");
        let out = offset_closed_contour(&quarter, 1.0, 0.0, true, SMOOTH).unwrap();
        let s = 120f64.sqrt();
        let [Seg2::Arc {
            radius,
            start,
            sweep,
            ..
        }, Seg2::Line { a: a1, b: b1 }, Seg2::Line { a: a2, b: b2 }] = out[..]
        else {
            panic!("{out:?}")
        };
        let begin = det::atan2(-1f64, s);
        assert_eq!(radius, 11.0);
        assert!(
            (start - begin).abs() < 1e-12 && (sweep - (det::atan2(s, -1.0) - begin)).abs() < 1e-12,
            "{start} {sweep}"
        );
        assert!(near(a1, -1.0, s) && near(b1, -1.0, -1.0), "{a1:?} {b1:?}");
        assert!(near(a2, -1.0, -1.0) && near(b2, s, -1.0), "{a2:?} {b2:?}");
        // Moved 6 inside, the line y = 6 misses the circle of radius 4.
        assert_eq!(
            offset_closed_contour(&quarter, 6.0, 0.0, false, SMOOTH),
            Err(ContourRefusal::CornersMiss)
        );
        // A depth that is not a number moves the line nowhere, so it meets no circle either.
        assert_eq!(
            offset_closed_contour(&quarter, f64::NAN, 0.0, false, SMOOTH),
            Err(ContourRefusal::CornersMiss)
        );
    }

    /// A circle of radius 10 cut by the chord y = −6, run counter-clockwise: the long arc from
    /// (8, −6) round to (−8, −6), sweeping π + 2·atan2(6, 8), then the chord back. Moved 7.875
    /// inside, the circle has radius 2.125 and the chord is y = 1.875, crossing at (±1, 1.875):
    /// the arc is now the short one from atan2(1.875, 1) to atan2(1.875, −1), not a whole turn
    /// longer.
    #[test]
    fn a_long_arc_cut_short_by_its_corners_keeps_less_than_a_turn() {
        let k = det::atan2(6f64, 8.0);
        let cut = [
            Seg2::Arc {
                center: Vec2::ZERO,
                radius: 10.0,
                start: -k,
                sweep: PI + 2.0 * k,
            },
            Seg2::Line {
                a: Vec2::new(-8.0, -6.0),
                b: Vec2::new(8.0, -6.0),
            },
        ];
        let out = offset_closed_contour(&cut, 7.875, 0.0, false, SMOOTH).unwrap();
        let [Seg2::Arc {
            center,
            radius,
            start,
            sweep,
        }, Seg2::Line { a, b }] = out[..]
        else {
            panic!("{out:?}")
        };
        let begin = det::atan2(1.875f64, 1.0);
        assert_eq!((center, radius), (Vec2::ZERO, 2.125));
        assert!(
            (start - begin).abs() < 1e-12
                && (sweep - (det::atan2(1.875f64, -1.0) - begin)).abs() < 1e-12,
            "{start} {sweep}"
        );
        assert!(
            a.dist(Vec2::new(-1.0, 1.875)) < 1e-12 && b.dist(Vec2::new(1.0, 1.875)) < 1e-12,
            "{a:?} {b:?}"
        );
    }

    /// A lens of two arcs of radius 5 run counter-clockwise: about (0, 3) from (−4, 0) to (4, 0),
    /// then about (0, −3) back, where the loop closes at a sharp corner. Moved 1 inside, both
    /// circles have radius 4 and cross at (±√7, 0): each arc runs between those, the lower from
    /// atan2(−3, −√7) to atan2(−3, √7) and the upper from atan2(3, √7) to atan2(3, −√7). A whole
    /// circle closes smoothly on itself and stays a whole circle of radius 9.
    #[test]
    fn a_closed_lens_of_two_arcs_meets_where_the_shifted_circles_cross() {
        let k = det::atan2(3f64, 4.0);
        let lens = [
            Seg2::Arc {
                center: Vec2::new(0.0, 3.0),
                radius: 5.0,
                start: -PI + k,
                sweep: PI - 2.0 * k,
            },
            Seg2::Arc {
                center: Vec2::new(0.0, -3.0),
                radius: 5.0,
                start: k,
                sweep: PI - 2.0 * k,
            },
        ];
        let out = offset_closed_contour(&lens, 1.0, 0.0, false, SMOOTH).unwrap();
        let r7 = 7f64.sqrt();
        let [Seg2::Arc {
            center: c0,
            radius: r0,
            start: s0,
            sweep: w0,
        }, Seg2::Arc {
            center: c1,
            radius: r1,
            start: s1,
            sweep: w1,
        }] = out[..]
        else {
            panic!("{out:?}")
        };
        assert_eq!(
            (c0, r0, c1, r1),
            (Vec2::new(0.0, 3.0), 4.0, Vec2::new(0.0, -3.0), 4.0)
        );
        let (b0, b1) = (det::atan2(-3f64, -r7), det::atan2(3f64, r7));
        assert!(
            (s0 - b0).abs() < 1e-12 && (w0 - (det::atan2(-3f64, r7) - b0)).abs() < 1e-12,
            "{s0} {w0}"
        );
        assert!(
            (s1 - b1).abs() < 1e-12 && (w1 - (det::atan2(3f64, -r7) - b1)).abs() < 1e-12,
            "{s1} {w1}"
        );
        let circle = [Seg2::Arc {
            center: Vec2::ZERO,
            radius: 10.0,
            start: 0.0,
            sweep: TAU,
        }];
        assert_eq!(
            offset_closed_contour(&circle, 1.0, 0.0, false, SMOOTH),
            Ok(vec![Seg2::Arc {
                center: Vec2::ZERO,
                radius: 9.0,
                start: 0.0,
                sweep: TAU,
            }])
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
