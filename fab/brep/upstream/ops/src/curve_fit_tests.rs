
    use super::*;
    use crate::curve::{curve_comb, cv_curve};
    use solidcore::nurbs::crv_basic::Curve as NurbCurve;
    use solidcore::nurbs::math::{CPoint, NOW};

    /// The point of `c` at `t`, by the kernel's evaluator.
    fn at(c: &Curve, t: f64) -> [f64; 3] {
        let p = nurb_of(c).unwrap().eval(t, Side::Left).unwrap();
        [p.x, p.y, p.z]
    }

    fn passes_through(c: &Curve, points: &[[f64; 3]], params: &[f64]) {
        for (p, t) in points.iter().zip(params) {
            let q = at(c, *t);
            assert!(
                p.iter().zip(q).all(|(a, b)| (a - b).abs() < 1e-12),
                "at {t}: {q:?}, not {p:?}"
            );
        }
    }

    #[test]
    fn a_cubic_passes_through_its_points_at_their_share_of_the_length() {
        // Chords of 5, 12 and 5: the points at 0, 5/22, 17/22 and 1 (uniform parameters would
        // put the second at 1/3).
        let points = [
            [0.0, 0.0, 0.0],
            [3.0, 4.0, 0.0],
            [3.0, 4.0, 12.0],
            [6.0, 8.0, 12.0],
        ];
        let (c, bound) = ep_curve(&points, 3).unwrap();
        assert!(bound < 1e-12, "{bound}");
        let Curve::Spline { knots, points: cvs } = &c else {
            panic!("a spline: {c:?}")
        };
        assert_eq!(knots, &vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
        assert_eq!(cvs.len(), 4);
        passes_through(&c, &points, &[0.0, 5.0 / 22.0, 17.0 / 22.0, 1.0]);
    }

    #[test]
    fn more_points_than_the_degree_make_interior_knots() {
        // Six points with chords of 5: parameters i / 5, interior knots the averages of three.
        let points = [
            [0.0, 0.0, 0.0],
            [3.0, 4.0, 0.0],
            [6.0, 0.0, 0.0],
            [9.0, 4.0, 0.0],
            [12.0, 0.0, 0.0],
            [15.0, 4.0, 0.0],
        ];
        let params: Vec<f64> = (0..6).map(|i| f64::from(i) / 5.0).collect();
        let (c, bound) = ep_curve(&points, 3).unwrap();
        assert!(bound < 1e-12, "{bound}");
        let Curve::Spline { knots, points: cvs } = &c else {
            panic!("a spline: {c:?}")
        };
        assert_eq!(cvs.len(), 6);
        assert_eq!(knots.len(), 10);
        for (k, want) in knots[4..6].iter().zip([0.4, 0.6]) {
            assert!((k - want).abs() < 1e-12, "{knots:?}");
        }
        passes_through(&c, &points, &params);

        let (quadratic, _) = ep_curve(&points, 2).unwrap();
        passes_through(&quadratic, &points, &params);
    }

    #[test]
    fn two_points_make_a_line() {
        let ends = [[1.0, 2.0, 3.0], [4.0, 6.0, 3.0]];
        let (line, bound) = ep_curve(&ends, 1).unwrap();
        assert_eq!(
            line,
            Curve::Spline {
                knots: vec![0.0, 0.0, 1.0, 1.0],
                points: ends.to_vec(),
            }
        );
        assert!(bound < 1e-12, "{bound}");
    }

    #[test]
    fn bad_points_are_refused() {
        let ends = [[0.0; 3], [1.0, 0.0, 0.0]];
        assert_eq!(ep_curve(&ends[..1], 3), Err(Error::Argument));
        assert_eq!(
            ep_curve(&[[0.0; 3], [f64::NAN, 0.0, 0.0]], 1),
            Err(Error::Argument)
        );
        assert_eq!(
            ep_curve(&[[0.0; 3], [1.0, 0.0, 0.0], [1.0, 0.0, 0.0]], 2),
            Err(Error::Argument)
        );
        assert_eq!(ep_curve(&ends, 0), Err(Error::Argument));
        // a degree not below the number of points is refused, not lowered
        assert_eq!(ep_curve(&ends, 2), Err(Error::Argument));
        assert_eq!(ep_curve(&ends[..], 3), Err(Error::Argument));
        assert_eq!(ep_curve(&ends, MAX_DEGREE + 1), Err(Error::Argument));
    }

    const SQUARE: [[f64; 3]; 4] = [
        [0.0, 0.0, 0.0],
        [10.0, 0.0, 0.0],
        [10.0, 10.0, 0.0],
        [0.0, 10.0, 0.0],
    ];

    /// The kernel's curve of a spline record as it is, clamped or not.
    fn unclamped(c: &Curve) -> NurbCurve {
        let Curve::Spline { knots, points } = c else {
            panic!("a spline: {c:?}")
        };
        let pw = points
            .iter()
            .map(|&[x, y, z]| CPoint::new(x, y, z, NOW))
            .collect();
        NurbCurve::new(pw, knots.len() - points.len() - 1, knots.clone()).unwrap()
    }

    #[test]
    fn a_closed_curve_joins_itself_smoothly() {
        let c = closed_cv_curve(&SQUARE, 3).unwrap();
        let Curve::Spline { knots, points } = &c else {
            panic!("a spline: {c:?}")
        };
        assert_eq!(points.len(), 7);
        assert_eq!(&points[4..], &SQUARE[..3]);
        assert_eq!(knots.len(), 11);
        assert_eq!((knots[3], knots[7]), (0.0, 1.0));
        let k = unclamped(&c);
        // the uniform cubic starts at (P0 + 4 P1 + P2) / 6 (the basis at a knot of a uniform
        // cubic is 1/6, 4/6, 1/6), and ends there: read through `derivs`, the general basis
        // (the NLib `eval` keeps upstream's clamped reading of the domain's ends)
        let start = k.derivs(0.0, Side::Right, 0).unwrap()[0];
        let end = k.derivs(1.0, Side::Left, 0).unwrap()[0];
        assert!((start.x - 50.0 / 6.0).abs() < 1e-12 && (start.y - 10.0 / 6.0).abs() < 1e-12);
        assert!((end.x - 50.0 / 6.0).abs() < 1e-12 && (end.y - 10.0 / 6.0).abs() < 1e-12);
        // position, first and second derivatives meet across the seam
        let (a, b) = (
            k.derivs(0.0, Side::Right, 2).unwrap(),
            k.derivs(1.0, Side::Left, 2).unwrap(),
        );
        for (x, y) in a.iter().zip(&b) {
            assert!(
                (x.x - y.x).abs() < 1e-9 && (x.y - y.y).abs() < 1e-9 && (x.z - y.z).abs() < 1e-9,
                "{a:?} and {b:?}"
            );
        }
        // the kernel takes it as an edge's curve: its comb's end teeth stand on one point
        let comb = curve_comb(&c, [0.0, 1.0], 9).unwrap();
        let (first, last) = (comb.first().unwrap(), comb.last().unwrap());
        assert!(
            first
                .at
                .iter()
                .zip(last.at)
                .all(|(x, y)| (x - y).abs() < 1e-9),
            "{:?} and {:?}",
            first.at,
            last.at
        );
        // a degree not below the number of points is refused, not lowered; two points make no
        // closed curve
        let Curve::Spline { knots, points } = closed_cv_curve(&SQUARE[..3], 2).unwrap() else {
            panic!()
        };
        assert_eq!(knots.len() - points.len() - 1, 2);
        assert_eq!(closed_cv_curve(&SQUARE[..3], 3), Err(Error::Argument));
        assert_eq!(closed_cv_curve(&SQUARE[..2], 1), Err(Error::Argument));
        assert_eq!(closed_cv_curve(&SQUARE, 0), Err(Error::Argument));
    }

    #[test]
    fn a_closed_curve_of_degree_p_is_c_p_minus_1_across_its_seam() {
        let hexagon = [
            [10.0, 0.0, 0.0],
            [5.0, 8.0, 1.0],
            [-5.0, 8.0, 0.0],
            [-10.0, 0.0, -1.0],
            [-5.0, -8.0, 0.0],
            [5.0, -8.0, 2.0],
        ];
        for p in 1..=5 {
            let k = unclamped(&closed_cv_curve(&hexagon, p).unwrap());
            // every derivative of order below p meets across the seam
            let (a, b) = (
                k.derivs(0.0, Side::Right, p - 1).unwrap(),
                k.derivs(1.0, Side::Left, p - 1).unwrap(),
            );
            assert_eq!(a.len(), p);
            for (order, (x, y)) in a.iter().zip(&b).enumerate() {
                for (u, v) in [(x.x, y.x), (x.y, y.y), (x.z, y.z)] {
                    assert!(
                        (u - v).abs() <= 1e-9 * (1.0 + u.abs()),
                        "degree {p}, derivative {order}: {x:?} and {y:?}"
                    );
                }
            }
        }
    }

    const WAVE: [[f64; 3]; 6] = [
        [0.0, 0.0, 0.0],
        [1.0, 2.0, 0.0],
        [2.0, -1.0, 0.0],
        [3.0, 3.0, 0.0],
        [4.0, 0.0, 1.0],
        [5.0, 1.0, 0.0],
    ];

    #[test]
    fn a_curve_rebuilt_in_its_own_space_is_itself() {
        let c = cv_curve(&WAVE, 3).unwrap();
        let (r, bound) = rebuild(&c, 3, 3).unwrap();
        assert!(bound < 1e-9, "{bound}");
        let (Curve::Spline { knots: k0, .. }, Curve::Spline { knots: k1, .. }) = (&c, &r) else {
            panic!("splines")
        };
        assert_eq!(k0, k1);
    }

    #[test]
    fn a_rebuilt_curves_bound_holds_its_gap_everywhere() {
        let c = cv_curve(&WAVE, 3).unwrap();
        let (r, bound) = rebuild(&c, 3, 1).unwrap();
        let Curve::Spline { knots, points } = &r else {
            panic!("a spline: {r:?}")
        };
        assert_eq!(points.len(), 4);
        assert_eq!(knots, &vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
        assert!(bound > 0.0);
        let mut largest = 0.0_f64;
        for i in 0..=400 {
            let t = f64::from(i) / 400.0;
            let (p, q) = (at(&c, t), at(&r, t));
            let gap2: f64 = p.iter().zip(q).map(|(a, b)| (a - b) * (a - b)).sum();
            largest = largest.max(gap2);
        }
        assert!(largest <= bound * bound, "{largest} past {bound}²");
        // the ends stay put
        for (t, end) in [(0.0, WAVE[0]), (1.0, WAVE[5])] {
            let p = at(&r, t);
            assert!(
                p.iter().zip(end).all(|(a, b)| (a - b).abs() < 1e-12),
                "{p:?}"
            );
        }
    }

    #[test]
    fn a_curve_on_another_domain_is_rebuilt_on_zero_to_one() {
        let c = Curve::Spline {
            knots: vec![0.0, 0.0, 0.0, 0.0, 2.0, 2.0, 2.0, 2.0],
            points: WAVE[..4].to_vec(),
        };
        let (r, bound) = rebuild(&c, 3, 1).unwrap();
        assert!(bound < 1e-9, "{bound}");
        assert_eq!(r.natural(), Natural::Range(0.0, 1.0));
    }

    #[test]
    fn a_rebuild_with_bad_arguments_is_refused() {
        let c = cv_curve(&WAVE, 3).unwrap();
        assert_eq!(rebuild(&c, 0, 3), Err(Error::Argument));
        assert_eq!(rebuild(&c, 3, 0), Err(Error::Argument));
        assert_eq!(rebuild(&c, 1, 1), Err(Error::Argument));
        assert_eq!(rebuild(&c, MAX_SPLINE_DEGREE + 1, 1), Err(Error::Argument));
        let closed = closed_cv_curve(&SQUARE, 3).unwrap();
        assert_eq!(rebuild(&closed, 3, 3), Err(Error::Argument));
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let arc = Curve::RationalSpline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            homogeneous: vec![
                [10.0, 0.0, 0.0, 1.0],
                [10.0 * w, 10.0 * w, 0.0, w],
                [0.0, 10.0, 0.0, 1.0],
            ],
        };
        assert_eq!(rebuild(&arc, 3, 2), Err(Error::Argument));
    }

    /// One arch over the x axis, y = 3 s (1 - s) at x = 3 s: against its chord the control
    /// points differ by (0, 1), which bounds the bulge (the arch itself rises 0.75). A point
    /// standing for a fit point is bounded by its distance from it; without one the deviation
    /// is 0.
    #[test]
    fn a_fit_spline_is_bounded_against_its_polygon_and_its_merged_points() {
        let arch = [[[0., 0., 0.], [1., 1., 0.], [2., 1., 0.], [3., 0., 0.]]];
        let b = fit_spline_bounds(&arch, &[]).unwrap();
        assert_eq!(b.deviation, 0.0);
        assert!(b.bulge >= 1.0 && b.bulge < 1.0 + 1e-9, "{b:?}");
        let b = fit_spline_bounds(&arch, &[(1, [3., 0.5, 0.]), (0, [0.25, 0., 0.])]).unwrap();
        assert!(b.deviation >= 0.5 && b.deviation < 0.5 + 1e-9, "{b:?}");
        // Two spans: a straight one adds nothing, and the second fit point is the join.
        let two = [
            [[0., 0., 0.], [1., 1., 0.], [2., 1., 0.], [3., 0., 0.]],
            [[3., 0., 0.], [4., 0., 0.], [5., 0., 0.], [6., 0., 0.]],
        ];
        let b = fit_spline_bounds(&two, &[(1, [3., 0., 0.125])]).unwrap();
        assert!(b.bulge >= 1.0 && b.bulge < 1.0 + 1e-9, "{b:?}");
        assert!(b.deviation >= 0.125 && b.deviation < 0.125 + 1e-9, "{b:?}");
        let straight = [two[1]];
        let b = fit_spline_bounds(&straight, &[]).unwrap();
        assert!(b.bulge < 1e-9, "{b:?}");
    }

    #[test]
    fn bad_fit_spline_pieces_are_refused() {
        let arch = [[0., 0., 0.], [1., 1., 0.], [2., 1., 0.], [3., 0., 0.]];
        assert_eq!(fit_spline_bounds(&[], &[]), Err(Error::Argument));
        let apart = [
            arch,
            [[3., 1., 0.], [4., 0., 0.], [5., 0., 0.], [6., 0., 0.]],
        ];
        assert_eq!(fit_spline_bounds(&apart, &[]), Err(Error::Argument));
        let mut nan = arch;
        nan[1][1] = f64::NAN;
        assert_eq!(fit_spline_bounds(&[nan], &[]), Err(Error::Argument));
        assert_eq!(
            fit_spline_bounds(&[arch], &[(2, [0., 0., 0.])]),
            Err(Error::Argument)
        );
        assert_eq!(
            fit_spline_bounds(&[arch], &[(0, [f64::INFINITY, 0., 0.])]),
            Err(Error::Argument)
        );
    }

    /// Whether `a` and `b` are within `tol` of each other in every coordinate.
    fn near(a: [f64; 3], b: [f64; 3], tol: f64) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tol)
    }

    #[test]
    fn a_box_edge_is_its_line() {
        let b = crate::make_box([0.0; 3], [30.0, 20.0, 10.0]).unwrap();
        let (rec, order) = b.to_record().unwrap();
        assert_eq!(rec.edges.len(), 12);
        for (i, e) in rec.edges.iter().enumerate() {
            assert!(matches!(e.curve, Curve::Line { .. }), "{:?}", e.curve);
            // a straight edge, refitted at one span: no distance but the rounding
            let refit = edge_as_curve(&b, &order, i, 3, 1, 1e-9);
            let Ok((fit, bound)) = &refit else {
                panic!("edge {i} refused: {refit:?}")
            };
            assert!(*bound < 1e-10, "{bound}");
            let Curve::Spline { knots, points } = fit else {
                panic!("a spline: {fit:?}")
            };
            assert_eq!(knots, &vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
            let [v0, v1] = e.vertices.map(|v| rec.vertices[v as usize].point);
            let (first, last) = (points[0], points[3]);
            assert!(
                (near(first, v0, 1e-10) && near(last, v1, 1e-10))
                    || (near(first, v1, 1e-10) && near(last, v0, 1e-10)),
                "edge {i}: {points:?} between {v0:?} and {v1:?}"
            );
            // every control point on the edge's line: (p - v0) x (v1 - v0) = 0
            let d = [v1[0] - v0[0], v1[1] - v0[1], v1[2] - v0[2]];
            for p in points {
                let q = [p[0] - v0[0], p[1] - v0[1], p[2] - v0[2]];
                let cross = [
                    q[1] * d[2] - q[2] * d[1],
                    q[2] * d[0] - q[0] * d[2],
                    q[0] * d[1] - q[1] * d[0],
                ];
                assert!(near(cross, [0.0; 3], 1e-9), "edge {i}: {p:?} off the line");
            }
        }
    }

    /// The cubic Bézier wave drawn at z = 5 across the sheet [0, 20]^2: control points evenly
    /// spaced in x from -5 to 25 (x = -5 + 30 s), y from the Bernstein polynomial of
    /// 10, 14, 6, 10.
    const CUTTER: [[f64; 3]; 4] = [
        [-5.0, 10.0, 5.0],
        [5.0, 14.0, 5.0],
        [15.0, 6.0, 5.0],
        [25.0, 10.0, 5.0],
    ];

    /// The wave's y at x.
    fn wave_y(x: f64) -> f64 {
        let s = (x + 5.0) / 30.0;
        let r = 1.0 - s;
        10.0 * r * r * r + 3.0 * 14.0 * s * r * r + 3.0 * 6.0 * s * s * r + 10.0 * s * s * s
    }

    /// The sheet [0, 20]^2 at z = 0 cut in two along the wave projected onto it, and the record
    /// index of the cut's edge (the one spline edge; the rest are the square's lines).
    fn cut_sheet() -> (Body, Order, usize) {
        use crate::sweep::{planar_faces, project_curves, Curve as Path};
        let corners = [
            [0.0, 0.0, 0.0],
            [20.0, 0.0, 0.0],
            [20.0, 20.0, 0.0],
            [0.0, 20.0, 0.0],
        ];
        let square: Vec<Path> = (0..4)
            .map(|i| Path::Line {
                start: corners[i],
                end: corners[(i + 1) % 4],
            })
            .collect();
        let sheet = planar_faces(&square).unwrap();
        let (_, o) = sheet.to_record().unwrap();
        let wave = Path::Nurbs {
            degree: 3,
            points: CUTTER.iter().map(|&[x, y, z]| [x, y, z, 1.0]).collect(),
            knots: vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        };
        let projected: Vec<Path> = project_curves(&sheet, &o, 0, &[wave], [0.0, 0.0, -1.0], 1e-6)
            .unwrap()
            .into_iter()
            .map(|(c, _)| c)
            .collect();
        let (cut, _) = crate::trim::split_face_by_curves(&sheet, &o, 0, &projected, 1e-6).unwrap();
        let (rec, order) = cut.to_record().unwrap();
        let splines: Vec<usize> = (0..rec.edges.len())
            .filter(|&i| matches!(rec.edges[i].curve, Curve::Spline { .. }))
            .collect();
        assert_eq!(splines.len(), 1, "{:?}", rec.edges);
        (cut, order, splines[0])
    }

    #[test]
    fn a_trimmed_edge_is_refitted_on_it_within_its_bound() {
        // A cubic of four spans: CI measured the certified bound of the refit against the edge
        // at one parameter (rebuild's) at 4.998e-4, an upper bound of the distance between the
        // shapes, so the measured distance is within the pinned 5e-4.
        const REACHED: f64 = 5e-4;
        let (cut, order, edge) = cut_sheet();
        let refit = edge_as_curve(&cut, &order, edge, 3, 4, REACHED);
        let Ok((fit, bound)) = &refit else {
            panic!("refused: {refit:?}")
        };
        assert!((0.0..=REACHED).contains(bound), "{bound}");
        let Curve::Spline { knots, points } = fit else {
            panic!("a spline: {fit:?}")
        };
        assert_eq!((points.len(), knots.len()), (7, 11));
        // within REACHED of the edge, the edge within the projection's 1e-6 of the wave: a gap
        // along y is at most the distance times 1 + |dy/dx| (at most 0.4 on the wave)
        let allowed = (REACHED + 1e-6) * 1.4;
        for i in 0..=200 {
            let p = at(fit, f64::from(i) / 200.0);
            assert!(p[2].abs() <= allowed, "{p:?} off the sheet");
            assert!(
                (-allowed..=20.0 + allowed).contains(&p[0]),
                "{p:?} past the sheet"
            );
            assert!((p[1] - wave_y(p[0])).abs() <= allowed, "{p:?} off the wave");
        }
        // from one side of the sheet to the other
        let (a, b) = (at(fit, 0.0)[0], at(fit, 1.0)[0]);
        let (lo, hi) = (a.min(b), a.max(b));
        assert!(
            lo.abs() <= allowed && (hi - 20.0).abs() <= allowed,
            "{a} {b}"
        );
        // too few spans: a quadratic of one span has no inflection, the wave has one at x = 10
        assert!(matches!(
            edge_as_curve(&cut, &order, edge, 2, 1, 1e-6),
            Err(Error::PastTolerance { bound }) if bound > 1e-6
        ));
    }

    #[test]
    fn a_circular_edge_waits_and_bad_asks_are_refused() {
        let cylinder = crate::make_cylinder([0.0; 3], 5.0, 10.0).unwrap();
        let (rec, order) = cylinder.to_record().unwrap();
        let circle = rec
            .edges
            .iter()
            .position(|e| matches!(e.curve, Curve::Circle { .. }))
            .unwrap();
        assert!(matches!(
            edge_as_curve(&cylinder, &order, circle, 3, 4, 1e-3),
            Err(Error::Unsupported(_))
        ));

        let b = crate::make_box([0.0; 3], [30.0, 20.0, 10.0]).unwrap();
        let (rec, order) = b.to_record().unwrap();
        let past = rec.edges.len();
        for (edge, degree, spans, tol) in [
            (0, 1, 1, 1e-6),
            (0, 4, 1, 1e-6),
            (0, 3, 0, 1e-6),
            (0, 3, 1, f64::NAN),
            (0, 3, 1, -1.0),
            (past, 3, 1, 1e-6),
        ] {
            assert_eq!(
                edge_as_curve(&b, &order, edge, degree, spans, tol),
                Err(Error::Argument),
                "{edge} {degree} {spans} {tol}"
            );
        }
    }

    #[test]
    fn ep_curve_with_end_derivatives_preserves_direction_and_length() {
        let pts = [
            [0.0, 0.0, 0.0],
            [4.0, 1.0, 0.0],
            [6.0, 4.0, 0.0],
            [3.0, 7.0, 0.0],
            [0.0, 5.0, 0.0],
        ];
        let ds = [2.0, 0.0, 0.0];
        let de = [0.0, -7.0, 0.0];
        let (c, bound) = ep_curve_with_end_derivatives(&pts, 3, Some(ds), Some(de)).unwrap();
        assert!(bound < 1e-11, "bound {bound}");
        let k = nurb_of(&c).unwrap();
        let d0 = k.derivs(0.0, Side::Right, 1).unwrap();
        let d1 = k.derivs(1.0, Side::Left, 1).unwrap();
        assert!(near([d0[0].x, d0[0].y, d0[0].z], pts[0], 1e-12));
        assert!(near([d1[0].x, d1[0].y, d1[0].z], pts[4], 1e-12));
        assert!(near([d0[1].x, d0[1].y, d0[1].z], ds, 1e-11), "{:?}", d0[1]);
        assert!(near([d1[1].x, d1[1].y, d1[1].z], de, 1e-11), "{:?}", d1[1]);

        // Scaling the end derivative length changes the exact end derivative proportionally.
        let ds_long = [8.0, 0.0, 0.0];
        let (c_long, bound_long) =
            ep_curve_with_end_derivatives(&pts, 3, Some(ds_long), Some(de)).unwrap();
        assert!(bound_long < 1e-11, "bound_long {bound_long}");
        let k_long = nurb_of(&c_long).unwrap();
        let d0_long = k_long.derivs(0.0, Side::Right, 1).unwrap()[1];
        assert!(
            near([d0_long.x, d0_long.y, d0_long.z], ds_long, 1e-11),
            "{d0_long:?}"
        );
        assert!(!near(at(&c, 0.1), at(&c_long, 0.1), 1e-3));

        // Start-only, end-only, and neither (matching `ep_curve`).
        let (c_start, b_s) = ep_curve_with_end_derivatives(&pts, 3, Some(ds), None).unwrap();
        assert!(b_s < 1e-11);
        let d_s = nurb_of(&c_start)
            .unwrap()
            .derivs(0.0, Side::Right, 1)
            .unwrap()[1];
        assert!(near([d_s.x, d_s.y, d_s.z], ds, 1e-11));

        let (c_end, b_e) = ep_curve_with_end_derivatives(&pts, 3, None, Some(de)).unwrap();
        assert!(b_e < 1e-11);
        let d_e = nurb_of(&c_end).unwrap().derivs(1.0, Side::Left, 1).unwrap()[1];
        assert!(near([d_e.x, d_e.y, d_e.z], de, 1e-11));

        assert_eq!(
            ep_curve_with_end_derivatives(&pts, 3, None, None).unwrap(),
            ep_curve(&pts, 3).unwrap()
        );

        // Two-point cubic Hermite curve: exact analytical cubic on [0, 1].
        let seg = [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0]];
        let (hermite, hb) =
            ep_curve_with_end_derivatives(&seg, 3, Some([0.0, 6.0, 0.0]), Some([0.0, -6.0, 0.0]))
                .unwrap();
        assert!(hb < 1e-12);
        // At t = 0.5: x = 10*(3*0.25 - 2*0.125) = 5, y = 6*(0.5*0.25) - (-6)*(0.25*0.5) = 1.5
        assert!(near(at(&hermite, 0.5), [5.0, 1.5, 0.0], 1e-12));

        // Invalid inputs refused with Error::Argument.
        assert_eq!(
            ep_curve_with_end_derivatives(&pts, 1, Some(ds), None),
            Err(Error::Argument)
        );
        assert_eq!(
            ep_curve_with_end_derivatives(&seg, 3, Some(ds), None),
            Err(Error::Argument)
        );
        assert_eq!(
            ep_curve_with_end_derivatives(&pts, 3, Some([f64::NAN, 0.0, 0.0]), None),
            Err(Error::Argument)
        );
        assert_eq!(
            ep_curve_with_end_derivatives(&pts[..1], 3, Some(ds), Some(de)),
            Err(Error::Argument)
        );
    }

    #[test]
    fn closed_ep_curve_interpolates_points_with_c_p_minus_1_join() {
        let pts = [
            [0.0, 0.0, 0.0],
            [4.0, 1.0, 0.0],
            [6.0, 4.0, 0.0],
            [3.0, 7.0, 0.0],
            [0.0, 5.0, 0.0],
        ];
        let (c, bound) = closed_ep_curve(&pts, 3).unwrap();
        assert!(bound < 1e-11, "bound {bound}");
        let k = nurb_of(&c).unwrap();
        let (a, b) = (
            k.derivs(0.0, Side::Right, 2).unwrap(),
            k.derivs(1.0, Side::Left, 2).unwrap(),
        );
        for (order, (x, y)) in a.iter().zip(&b).enumerate() {
            assert!(
                near([x.x, x.y, x.z], [y.x, y.y, y.z], 1e-10),
                "deriv {order}: {x:?} vs {y:?}"
            );
        }
        // Check interpolation at chord-length parameters.
        let mut closed_v: Vec<Vec3> = pts.iter().map(|&[x, y, z]| Vec3::new(x, y, z)).collect();
        closed_v.push(closed_v[0]);
        let params = param_values(&closed_v, ParamMethod::ChordLength).unwrap();
        for (&t, &want) in params
            .iter()
            .zip(pts.iter().chain(std::iter::once(&pts[0])))
        {
            assert!(near(at(&c, t), want, bound + 1e-12), "at {t}: {want:?}");
        }
        // Clamped closed spline works directly with `rebuild`.
        let (_, rbound) = rebuild(&c, 3, 16).unwrap();
        assert!(rbound < 1e-2, "rebuild bound {rbound}");

        // Degrees 1..=5 on 3D hexagon and degree 3 on 3-point triangle.
        let hexagon = [
            [10.0, 0.0, 0.0],
            [5.0, 8.0, 1.0],
            [-5.0, 8.0, 0.0],
            [-10.0, 0.0, -1.0],
            [-5.0, -8.0, 0.0],
            [5.0, -8.0, 2.0],
        ];
        for p in 1..=5 {
            let (hc, hb) = closed_ep_curve(&hexagon, p).unwrap();
            assert!(hb < 1e-9, "degree {p}: bound {hb}");
            let hk = nurb_of(&hc).unwrap();
            let (ha, hb_d) = (
                hk.derivs(0.0, Side::Right, p - 1).unwrap(),
                hk.derivs(1.0, Side::Left, p - 1).unwrap(),
            );
            for (order, (x, y)) in ha.iter().zip(&hb_d).enumerate() {
                for (u, v) in [(x.x, y.x), (x.y, y.y), (x.z, y.z)] {
                    assert!(
                        (u - v).abs() <= 1e-8 * (1.0 + u.abs()),
                        "degree {p}, deriv {order}: {x:?} vs {y:?}"
                    );
                }
            }
        }
        let tri = [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [5.0, 8.0, 0.0]];
        let (_, tb) = closed_ep_curve(&tri, 3).unwrap();
        assert!(tb < 1e-11, "triangle cubic bound {tb}");

        // Invalid inputs refused with Error::Argument.
        assert_eq!(closed_ep_curve(&tri[..2], 2), Err(Error::Argument));
        assert_eq!(closed_ep_curve(&tri, 0), Err(Error::Argument));
        assert_eq!(closed_ep_curve(&tri, 4), Err(Error::Argument));
        let repeated_close = [tri[0], tri[1], tri[2], tri[0]];
        assert_eq!(closed_ep_curve(&repeated_close, 3), Err(Error::Argument));
        let dup_adj = [tri[0], tri[0], tri[1], tri[2]];
        assert_eq!(closed_ep_curve(&dup_adj, 3), Err(Error::Argument));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
