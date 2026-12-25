
    use super::*;
    use std::f64::consts::{FRAC_PI_2, PI, TAU};

    fn line(a: (f64, f64), b: (f64, f64)) -> Seg2 {
        Seg2::Line {
            a: Point2::new(a.0, a.1),
            b: Point2::new(b.0, b.1),
        }
    }

    fn arc(c: (f64, f64), radius: f64, start: f64, sweep: f64) -> Seg2 {
        Seg2::Arc {
            center: Point2::new(c.0, c.1),
            radius,
            start,
            sweep,
        }
    }

    /// The rectangle `[0, w] x [0, h]`, counter-clockwise from the origin.
    fn rectangle(w: f64, h: f64) -> Loop2 {
        Loop2 {
            segs: vec![
                line((0.0, 0.0), (w, 0.0)),
                line((w, 0.0), (w, h)),
                line((w, h), (0.0, h)),
                line((0.0, h), (0.0, 0.0)),
            ],
        }
    }

    /// The rectangle `[0, w] x [0, h]` with its corners rounded to radius `r`.
    fn rounded(w: f64, h: f64, r: f64) -> Loop2 {
        Loop2 {
            segs: vec![
                line((r, 0.0), (w - r, 0.0)),
                arc((w - r, r), r, -FRAC_PI_2, FRAC_PI_2),
                line((w, r), (w, h - r)),
                arc((w - r, h - r), r, 0.0, FRAC_PI_2),
                line((w - r, h), (r, h)),
                arc((r, h - r), r, FRAC_PI_2, FRAC_PI_2),
                line((0.0, h - r), (0.0, r)),
                arc((r, r), r, PI, FRAC_PI_2),
            ],
        }
    }

    fn area(lp: &Loop2) -> f64 {
        lp.signed_area().unwrap().value
    }

    #[test]
    fn a_rectangle_moves_in_by_the_wall_on_every_side() {
        let inner = inset_convex_loop(&rectangle(10.0, 6.0), 1.0, 1e-9).unwrap();
        assert_eq!(inner.segs.len(), 4);
        let ends: Vec<(f64, f64)> = inner
            .segs
            .iter()
            .map(|s| (s.start().x, s.start().y))
            .collect();
        let want = [(1.0, 1.0), (9.0, 1.0), (9.0, 5.0), (1.0, 5.0)];
        for (got, want) in ends.iter().zip(want) {
            assert!(
                (got.0 - want.0).abs() < 1e-12 && (got.1 - want.1).abs() < 1e-12,
                "{ends:?}"
            );
        }
        assert!((area(&inner) - 8.0 * 4.0).abs() < 1e-9);
    }

    /// A rounded rectangle keeps its arcs' centres; each radius loses the wall, and the area is
    /// the closed form `(w - 2t)(h - 2t) - (4 - pi)(r - t)^2`.
    #[test]
    fn a_rounded_rectangle_keeps_its_centres_and_loses_the_wall_from_each_radius() {
        let (w, h, r, t) = (95.0, 66.0, 6.0, 2.0);
        let inner = inset_convex_loop(&rounded(w, h, r), t, 1e-9).unwrap();
        assert_eq!(inner.segs.len(), 8);
        for (s, o) in inner.segs.iter().zip(&rounded(w, h, r).segs) {
            if let (
                Seg2::Arc {
                    center,
                    radius,
                    start,
                    sweep,
                },
                Seg2::Arc {
                    center: c0,
                    start: s0,
                    sweep: w0,
                    ..
                },
            ) = (*s, *o)
            {
                assert_eq!((center, start, sweep), (c0, s0, w0));
                assert!((radius - (r - t)).abs() < 1e-12);
            }
        }
        let want = (w - 2.0 * t) * (h - 2.0 * t) - (4.0 - PI) * (r - t) * (r - t);
        assert!(
            (area(&inner) - want).abs() < 1e-9,
            "{} against {want}",
            area(&inner)
        );
    }

    #[test]
    fn a_circle_keeps_its_centre() {
        let circle = Loop2 {
            segs: vec![arc((3.0, 4.0), 5.0, 0.3, TAU)],
        };
        let inner = inset_convex_loop(&circle, 2.0, 1e-9).unwrap();
        assert!((area(&inner) - PI * 9.0).abs() < 1e-9);
    }

    /// Where a side or an arc would vanish or turn round, nothing is inset: the caller's general
    /// route decides.
    #[test]
    fn a_wall_that_closes_a_side_or_an_arc_is_not_inset() {
        assert!(
            inset_convex_loop(&rectangle(10.0, 6.0), 3.0, 1e-9).is_none(),
            "the short sides vanish"
        );
        assert!(
            inset_convex_loop(&rectangle(10.0, 6.0), 4.0, 1e-9).is_none(),
            "they turn round"
        );
        assert!(
            inset_convex_loop(&rounded(20.0, 20.0, 3.0), 3.0, 1e-9).is_none(),
            "the arcs close"
        );
        assert!(inset_convex_loop(&rounded(20.0, 20.0, 3.0), 2.9, 1e-9).is_some());
    }

    /// Only a convex loop of lines and counter-clockwise arcs is covered: a right turn, a
    /// clockwise loop, an arc meeting a line at a corner, or a cubic is left to the general route.
    /// A circle, a line or a rounded rectangle with a NaN or infinite coordinate is not inset:
    /// every acceptance test rejects NaN (#33419).
    #[test]
    fn a_loop_with_a_coordinate_not_finite_is_not_inset() {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let circle = Loop2 {
                segs: vec![arc((bad, 0.0), 5.0, 0.0, TAU)],
            };
            assert!(inset_convex_loop(&circle, 1.0, 1e-6).is_none(), "{bad}");
            let circle = Loop2 {
                segs: vec![arc((0.0, bad), 5.0, 0.0, TAU)],
            };
            assert!(inset_convex_loop(&circle, 1.0, 1e-6).is_none(), "{bad}");
            let mut r = rounded(20.0, 10.0, 2.0);
            if let Some(Seg2::Arc { center, .. }) =
                r.segs.iter_mut().find(|s| matches!(s, Seg2::Arc { .. }))
            {
                center.x = bad;
            }
            assert!(inset_convex_loop(&r, 1.0, 1e-6).is_none(), "{bad}");
            let mut q = rectangle(20.0, 10.0);
            if let Some(Seg2::Line { a, .. }) = q.segs.first_mut() {
                a.y = bad;
            }
            assert!(inset_convex_loop(&q, 1.0, 1e-6).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_loop_the_inset_does_not_cover_is_not_inset() {
        let l_shape = Loop2 {
            segs: vec![
                line((0.0, 0.0), (10.0, 0.0)),
                line((10.0, 0.0), (10.0, 4.0)),
                line((10.0, 4.0), (4.0, 4.0)),
                line((4.0, 4.0), (4.0, 10.0)),
                line((4.0, 10.0), (0.0, 10.0)),
                line((0.0, 10.0), (0.0, 0.0)),
            ],
        };
        assert!(
            inset_convex_loop(&l_shape, 1.0, 1e-9).is_none(),
            "a right turn"
        );
        assert!(
            inset_convex_loop(&rectangle(10.0, 6.0).reversed(), 1.0, 1e-9).is_none(),
            "clockwise"
        );
        let d_shape = Loop2 {
            segs: vec![
                line((0.0, -5.0), (0.0, 5.0)),
                arc((0.0, 0.0), 5.0, FRAC_PI_2, PI),
            ],
        };
        assert!(
            inset_convex_loop(&d_shape, 1.0, 1e-9).is_none(),
            "a line meets an arc at a corner"
        );
        let cubic = Loop2 {
            segs: vec![
                line((0.0, 0.0), (10.0, 0.0)),
                Seg2::Cubic {
                    p0: Point2::new(10.0, 0.0),
                    p1: Point2::new(10.0, 5.0),
                    p2: Point2::new(0.0, 5.0),
                    p3: Point2::new(0.0, 0.0),
                },
            ],
        };
        assert!(inset_convex_loop(&cubic, 1.0, 1e-9).is_none(), "a cubic");
        assert!(
            inset_convex_loop(&rectangle(10.0, 6.0), 0.0, 1e-9).is_none(),
            "no wall"
        );
        assert!(inset_convex_loop(&rectangle(10.0, 6.0), f64::NAN, 1e-9).is_none());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
