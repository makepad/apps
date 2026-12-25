
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

    fn v(x: f64, y: f64) -> Vec2 {
        Vec2::new(x, y)
    }

    /// A unit circle's quarter from angle `a` as a conic: control at the corner of the tangents,
    /// weight cos 45 degrees.
    fn quarter(a: f64) -> Piece {
        let h = std::f64::consts::FRAC_PI_4;
        let w = det::cos(h);
        let at = |t: f64| v(det::cos(t), det::sin(t));
        Piece::Conic {
            a: at(a),
            apex: at(a + h) * (1.0 / w),
            b: at(a + 2.0 * h),
            rho: w / (1.0 + w),
        }
    }

    #[test]
    fn four_quarter_conics_of_a_circle_are_the_circle() {
        let h = std::f64::consts::FRAC_PI_2;
        let out = round_conics((0..4).map(|k| quarter(f64::from(k) * h)).collect());
        let [Piece::Circle(c, r)] = out.as_slice() else {
            panic!("{out:?}")
        };
        assert!(len(*c) < 1e-12 && (r - 1.0).abs() < 1e-12, "{out:?}");
    }

    #[test]
    fn a_tiny_arc_whose_ends_meet_stays_an_arc() {
        let at = |t: f64| v(det::cos(t), det::sin(t));
        let tiny = Piece::Arc {
            c: v(0.0, 0.0),
            a: at(0.0),
            b: at(1e-10),
        };
        assert_eq!(round_conics(vec![tiny.clone()]), vec![tiny]);
    }

    #[test]
    fn arcs_over_opposite_parts_of_a_circle_are_both_kept() {
        let at = |t: f64| v(det::cos(t), det::sin(t));
        let short = Piece::Arc {
            c: v(0.0, 0.0),
            a: at(0.0),
            b: at(5e-8),
        };
        let long = Piece::Arc {
            c: v(0.0, 0.0),
            a: at(5e-8),
            b: at(0.0),
        };
        assert_eq!(
            drop_coincident(vec![short.clone(), long.clone()], 1e-7).len(),
            2
        );
        assert_eq!(drop_coincident(vec![short.clone(), short], 1e-7).len(), 1);
    }

    #[test]
    fn a_quarter_conic_is_a_counter_clockwise_arc_and_lies_on_it() {
        let out = round_conics(vec![quarter(0.0)]);
        let [arc @ Piece::Arc { c, a, b }] = out.as_slice() else {
            panic!("{out:?}")
        };
        assert!(len(*c) < 1e-12 && dist(*a, v(1.0, 0.0)) < 1e-12 && dist(*b, v(0.0, 1.0)) < 1e-12);
        let m = std::f64::consts::FRAC_PI_4;
        assert!(near(arc, v(det::cos(m), det::sin(m)), 1e-12));
        assert!(
            !near(arc, v(-1.0, 0.0), 1e-6),
            "the other side of the circle"
        );
    }

    #[test]
    fn a_rational_spline_with_double_knots_is_its_conic_spans() {
        let (a, b) = (quarter(0.0), quarter(std::f64::consts::FRAC_PI_2));
        let (
            Piece::Conic {
                a: p0,
                apex: p1,
                b: p2,
                rho,
            },
            Piece::Conic {
                apex: p3, b: p4, ..
            },
        ) = (&a, &b)
        else {
            unreachable!()
        };
        let w = rho / (1.0 - rho);
        // Two quarter conics as one spline with a double knot between them.
        let spline = Piece::Spline {
            pts: vec![*p0, *p1, *p2, *p3, *p4],
            control: true,
            degree: 2,
            periodic: false,
            nurbs: Some((
                vec![0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0],
                vec![1.0, w, 1.0, w, 1.0],
            )),
        };
        let spans = conic_spans(spline);
        assert_eq!(spans.len(), 2, "{spans:?}");
        for (got, want) in spans.iter().zip([a, b]) {
            let (Piece::Conic { rho: r1, .. }, Piece::Conic { rho: r2, .. }) = (got, &want) else {
                panic!("{got:?}")
            };
            assert!((r1 - r2).abs() < 1e-15);
        }
        // Single inner knots are not spans of conics.
        let smooth = Piece::Spline {
            pts: vec![v(0.0, 0.0), v(1.0, 1.0), v(2.0, 0.0), v(3.0, 1.0)],
            control: true,
            degree: 2,
            periodic: false,
            nurbs: Some((vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0], vec![1.0; 4])),
        };
        assert_eq!(conic_spans(smooth.clone()), vec![smooth]);
    }

    #[test]
    fn a_conic_seen_edge_on_is_the_line_it_covers() {
        // Its control past its end: the curve runs out beyond b and back.
        let g = flat_conic(Piece::Conic {
            a: v(0.0, 0.0),
            apex: v(4.0, 0.0),
            b: v(2.0, 0.0),
            rho: 0.4,
        });
        let Piece::Line(p, q) = g else {
            panic!("{g:?}")
        };
        assert!(
            dist(p, v(0.0, 0.0)) < 1e-12 && q.x > 2.0 && q.y.abs() < 1e-12,
            "{g:?}"
        );
    }

    #[test]
    fn lines_on_one_line_and_repeated_pieces_are_drawn_once() {
        let out = drop_coincident(
            vec![
                Piece::Line(v(0.0, 0.0), v(2.0, 0.0)),
                Piece::Circle(v(5.0, 5.0), 1.0),
                Piece::Line(v(3.0, 0.0), v(1.0, 0.0)),
                Piece::Circle(v(5.0, 5.0), 1.0),
                Piece::Line(v(0.0, 1.0), v(1.0, 1.0)),
            ],
            1e-9,
        );
        assert_eq!(
            out,
            vec![
                Piece::Line(v(0.0, 0.0), v(3.0, 0.0)),
                Piece::Line(v(0.0, 1.0), v(1.0, 1.0)),
                Piece::Circle(v(5.0, 5.0), 1.0),
            ]
        );
    }

    #[test]
    fn ends_within_the_gap_meet_at_the_first() {
        let mut g = vec![
            Piece::Line(v(0.0, 0.0), v(1.0, 0.0)),
            Piece::Line(v(1.0 + 1e-6, 0.0), v(1.0, 1.0)),
        ];
        meet_at_shared_ends(&mut g, 1e-5);
        assert_eq!(g[1], Piece::Line(v(1.0, 0.0), v(1.0, 1.0)));
    }

    /// A line across two other pieces, farther than the tolerance from their ends, is the one
    /// named. A line that meets them at an end, or that lies on only one of them, is not.
    #[test]
    fn a_line_across_the_inside_of_two_pieces_is_named() {
        let across = vec![
            Piece::Line(v(0.0, 0.0), v(10.0, 0.0)),
            Piece::Line(v(0.0, 5.0), v(10.0, 5.0)),
            Piece::Line(v(2.0, 0.0), v(2.0, 5.0)),
        ];
        assert_eq!(interior_line_indexes(&across, 1e-6), Some(vec![2]));
        let at_the_end = vec![
            Piece::Line(v(0.0, 0.0), v(10.0, 0.0)),
            Piece::Line(v(0.0, 5.0), v(10.0, 5.0)),
            Piece::Line(v(0.0, 0.0), v(0.0, 5.0)),
        ];
        assert_eq!(interior_line_indexes(&at_the_end, 1e-6), None);
        let one_host = vec![
            Piece::Line(v(0.0, 0.0), v(10.0, 0.0)),
            Piece::Line(v(0.0, 5.0), v(10.0, 5.0)),
            Piece::Line(v(2.0, 0.0), v(2.0, 1.0)),
        ];
        assert_eq!(interior_line_indexes(&one_host, 1e-6), None);
        assert_eq!(interior_line_indexes(&across[..2], 1e-6), None);
        assert_eq!(interior_line_indexes(&across, f64::NAN), None);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
