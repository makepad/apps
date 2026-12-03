
    use super::*;
    use crate::curve::cv_curve;
    use solidcore::nurbs::knots::Side;

    /// Six control points no cubic with fewer knots passes through.
    const WAVE: [[f64; 3]; 6] = [
        [0.0, 0.0, 0.0],
        [1.0, 2.0, 0.0],
        [2.0, -1.0, 0.0],
        [3.0, 3.0, 0.0],
        [4.0, 0.0, 1.0],
        [5.0, 1.0, 0.0],
    ];

    /// The point of `c` at `t`, by the kernel's evaluator.
    fn at(c: &Curve, t: f64) -> [f64; 3] {
        let p = nurb_of(c).unwrap().eval(t, Side::Left).unwrap();
        [p.x, p.y, p.z]
    }

    /// `a` and `b` are the same curve: the same point at 101 parameters across `[0, 1]`.
    fn same_shape(a: &Curve, b: &Curve, tol: f64) {
        for i in 0..=100 {
            let t = f64::from(i) / 100.0;
            let (p, q) = (at(a, t), at(b, t));
            assert!(
                p.iter().zip(q).all(|(x, y)| (x - y).abs() <= tol),
                "at {t}: {p:?} and {q:?}"
            );
        }
    }

    /// A spline's knots and control point count.
    fn parts(c: &Curve) -> (&[f64], usize) {
        match c {
            Curve::Spline { knots, points } => (knots, points.len()),
            Curve::RationalSpline { knots, homogeneous } => (knots, homogeneous.len()),
            _ => panic!("a spline: {c:?}"),
        }
    }

    #[test]
    fn an_inserted_knot_adds_a_point_and_keeps_the_shape() {
        let c = cv_curve(&WAVE, 3).unwrap();
        let more = insert_knot(&c, 0.3).unwrap();
        let (knots, count) = parts(&more);
        assert_eq!(count, WAVE.len() + 1);
        assert_eq!(multiplicity(knots, 0.3), 1);
        assert_eq!(knots.len(), parts(&c).0.len() + 1);
        same_shape(&c, &more, 1e-12);

        // Up to the degree at one value; one more is refused.
        let mut c3 = c.clone();
        for _ in 0..3 {
            c3 = insert_knot(&c3, 0.5).unwrap();
        }
        assert_eq!(multiplicity(parts(&c3).0, 0.5), 3);
        same_shape(&c, &c3, 1e-12);
        assert_eq!(insert_knot(&c3, 0.5), Err(Error::Argument));
    }

    /// The cubic on six points has three spans (inner knots 1/3 and 2/3): halved, the knots
    /// 1/6, 1/2 and 5/6 come in, three points more, the same curve. A quarter circle's one span
    /// halved stays rational, on its circle.
    #[test]
    fn halved_spans_keep_the_shape() {
        let c = cv_curve(&WAVE, 3).unwrap();
        let halved = halve_spans(&c).unwrap();
        let (knots, count) = parts(&halved);
        assert_eq!(count, WAVE.len() + 3);
        for t in [1.0 / 6.0, 0.5, 5.0 / 6.0] {
            assert!(
                knots.iter().any(|k| (k - t).abs() < 1e-15),
                "{t}: {knots:?}"
            );
        }
        same_shape(&c, &halved, 1e-12);
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let arc = Curve::RationalSpline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            homogeneous: vec![
                [10.0, 0.0, 0.0, 1.0],
                [10.0 * w, 10.0 * w, 0.0, w],
                [0.0, 10.0, 0.0, 1.0],
            ],
        };
        let halved = halve_spans(&arc).unwrap();
        assert!(matches!(halved, Curve::RationalSpline { .. }), "{halved:?}");
        assert_eq!(parts(&halved).1, 4);
        same_shape(&arc, &halved, 1e-12);
        let line = Curve::Line {
            start: [0.0; 3],
            end: [1.0; 3],
        };
        assert_eq!(halve_spans(&line), Err(Error::Argument));
    }

    #[test]
    fn a_knot_outside_the_domain_or_on_a_curve_without_knots_is_refused() {
        let c = cv_curve(&WAVE, 3).unwrap();
        for t in [0.0, 1.0, -0.5, 1.5, f64::NAN, f64::INFINITY] {
            assert_eq!(insert_knot(&c, t), Err(Error::Argument), "{t}");
        }
        let line = Curve::Line {
            start: [0.0; 3],
            end: [1.0; 3],
        };
        assert_eq!(insert_knot(&line, 0.5), Err(Error::Argument));
        assert_eq!(remove_knot(&line, 0.5, 1.0), Err(Error::Argument));
        assert_eq!(set_degree(&line, 3, 0.0), Err(Error::Argument));
    }

    #[test]
    fn a_knot_inserted_then_removed_gives_the_curve_back() {
        let c = cv_curve(&WAVE, 3).unwrap();
        let more = insert_knot(&c, 0.3).unwrap();
        let (back, bound) = remove_knot(&more, 0.3, 1e-9).unwrap();
        assert!(bound < 1e-12, "{bound}");
        let (knots, count) = parts(&back);
        assert_eq!(knots, parts(&c).0);
        assert_eq!(count, WAVE.len());
        same_shape(&c, &back, 1e-9);
    }

    #[test]
    fn an_inserted_knot_moves_the_curve_by_no_more_than_rounding() {
        let c = cv_curve(&WAVE, 3).unwrap();
        let more = insert_knot(&c, 0.3).unwrap();
        let bound = certified_distance(&nurb_of(&c).unwrap(), &nurb_of(&more).unwrap()).unwrap();
        assert!(bound < 1e-12, "{bound}");
        for i in 0..=200 {
            let t = f64::from(i) / 200.0;
            let (p, q) = (at(&c, t), at(&more, t));
            let gap2: f64 = p.iter().zip(q).map(|(a, b)| (a - b) * (a - b)).sum();
            assert!(gap2 <= bound * bound, "at {t}: {gap2} past {bound}²");
        }
    }

    #[test]
    fn a_repeated_knot_is_removed_one_copy_at_a_time() {
        let c = cv_curve(&WAVE, 3).unwrap();
        let twice = insert_knot(&insert_knot(&c, 0.5).unwrap(), 0.5).unwrap();
        assert_eq!(multiplicity(parts(&twice).0, 0.5), 2);
        let (once, _) = remove_knot(&twice, 0.5, 1e-9).unwrap();
        assert_eq!(multiplicity(parts(&once).0, 0.5), 1);
        assert_eq!(parts(&once).1, WAVE.len() + 1);
        let (none, bound) = remove_knot(&once, 0.5, 1e-9).unwrap();
        assert_eq!(multiplicity(parts(&none).0, 0.5), 0);
        assert_eq!(parts(&none).0, parts(&c).0);
        // measured against the curve it started from, within rounding of it
        assert!(bound < 1e-9, "{bound}");
        same_shape(&c, &none, 1e-9);
    }

    #[test]
    fn a_knot_the_shape_needs_is_not_removed() {
        let c = cv_curve(&WAVE, 3).unwrap();
        // The interior knots of six points' cubic are 1/3 and 2/3.
        let first = parts(&c).0[4];
        assert!(first > 0.0 && first < 1.0, "{first}");
        assert!(
            matches!(remove_knot(&c, first, 1e-6), Err(Error::PastTolerance { bound }) if bound > 1e-6)
        );
        // Not a knot, an end knot, or a bad tolerance.
        assert_eq!(remove_knot(&c, 0.25, 1.0), Err(Error::Argument));
        assert_eq!(remove_knot(&c, 0.0, 1.0), Err(Error::Argument));
        assert_eq!(remove_knot(&c, first, -1.0), Err(Error::Argument));
        assert_eq!(remove_knot(&c, first, f64::NAN), Err(Error::Argument));
    }

    #[test]
    fn a_raised_degree_keeps_the_shape() {
        let c = cv_curve(&WAVE, 3).unwrap();
        let (quintic, bound) = set_degree(&c, 5, 0.0).unwrap();
        assert!(bound.is_some_and(|b| b < 1e-12), "{bound:?}");
        let (knots, count) = parts(&quintic);
        assert_eq!(knots.len() - count - 1, 5);
        assert_eq!(knots.first(), Some(&0.0));
        assert_eq!(knots.last(), Some(&1.0));
        same_shape(&c, &quintic, 1e-12);
        assert_eq!(set_degree(&c, 3, 0.0), Ok((c.clone(), Some(0.0))));
        assert_eq!(set_degree(&c, 0, 0.0), Err(Error::Argument));
        assert_eq!(
            set_degree(&c, MAX_SPLINE_DEGREE + 1, 0.0),
            Err(Error::Argument)
        );
        assert_eq!(set_degree(&c, 5, f64::NAN), Err(Error::Argument));
    }

    #[test]
    fn a_degree_is_lowered_only_within_the_certified_tolerance() {
        let c = cv_curve(&WAVE, 3).unwrap();
        // a raised curve comes back down to its own degree, within rounding
        let (quintic, bound) = set_degree(&c, 5, 0.0).unwrap();
        assert!(bound.is_some_and(|b| b < 1e-12), "{bound:?}");
        let (back, bound) = set_degree(&quintic, 3, 1e-9).unwrap();
        assert!(bound.is_some_and(|b| b <= 1e-9), "{bound:?}");
        let (knots, count) = parts(&back);
        assert_eq!(knots.len() - count - 1, 3);
        same_shape(&c, &back, 1e-9);
        // the wave is no quadratic
        assert!(
            matches!(set_degree(&c, 2, 1e-6), Err(Error::PastTolerance { bound }) if bound > 1e-6)
        );
    }

    #[test]
    fn a_raised_arc_stays_on_its_circle() {
        // A quarter circle of radius 10 about the origin, as a rational quadratic.
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let arc = Curve::RationalSpline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            homogeneous: vec![
                [10.0, 0.0, 0.0, 1.0],
                [10.0 * w, 10.0 * w, 0.0, w],
                [0.0, 10.0, 0.0, 1.0],
            ],
        };
        let (cubic, bound) = set_degree(&arc, 3, 0.0).unwrap();
        assert_eq!(bound, None);
        assert!(matches!(cubic, Curve::RationalSpline { .. }));
        assert_eq!(parts(&cubic).1, 4);
        same_shape(&arc, &cubic, 1e-12);
        for i in 0..=20 {
            let p = at(&cubic, f64::from(i) / 20.0);
            let r2 = p[0] * p[0] + p[1] * p[1];
            assert!((r2 - 100.0).abs() < 1e-9, "r² = {r2}");
        }
        // a rational curve's removal and lowering wait for a certified rational bound
        assert_eq!(set_degree(&cubic, 2, 1.0), Err(Error::Argument));
        let more = insert_knot(&arc, 0.5).unwrap();
        assert_eq!(remove_knot(&more, 0.5, 1.0), Err(Error::Argument));
    }

    #[test]
    fn unclamped_knots_are_refused() {
        let floating = Curve::Spline {
            knots: (0..10).map(f64::from).collect(),
            points: WAVE.to_vec(),
        };
        assert_eq!(nurb_of(&floating).err(), Some(Error::Argument));
        assert_eq!(insert_knot(&floating, 4.5), Err(Error::Argument));
    }

    /// The degree and domain of a clamped spline.
    fn degree_and_domain(c: &Curve) -> (usize, [f64; 2]) {
        let (knots, count) = parts(c);
        (knots.len() - count - 1, [knots[0], knots[knots.len() - 1]])
    }

    /// `piece` is `whole` over the piece's domain: the same point at 101 parameters.
    fn same_over(piece: &Curve, whole: &Curve, tol: f64) {
        let (_, [a, b]) = degree_and_domain(piece);
        for i in 0..=100 {
            let t = a + (b - a) * f64::from(i) / 100.0;
            let (p, q) = (at(piece, t), at(whole, t));
            assert!(
                p.iter().zip(q).all(|(x, y)| (x - y).abs() <= tol),
                "at {t}: {p:?} and {q:?}"
            );
        }
    }

    #[test]
    fn the_two_pieces_of_a_split_are_the_curve_on_each_side() {
        let c = cv_curve(&WAVE, 3).unwrap();
        let (before, after) = split_at(&c, 0.4).unwrap();
        assert_eq!(degree_and_domain(&before), (3, [0.0, 0.4]));
        assert_eq!(degree_and_domain(&after), (3, [0.4, 1.0]));
        same_over(&before, &c, 1e-12);
        same_over(&after, &c, 1e-12);
        // clamped: the pieces start and end on their end points, and meet
        let (Curve::Spline { points: p0, .. }, Curve::Spline { points: p1, .. }) =
            (&before, &after)
        else {
            panic!("splines: {before:?} {after:?}")
        };
        assert_eq!(p0[0], WAVE[0]);
        assert_eq!(p1[p1.len() - 1], WAVE[5]);
        let (m0, m1) = (p0[p0.len() - 1], p1[0]);
        assert!(m0.iter().zip(m1).all(|(a, b)| (a - b).abs() < 1e-12));
        assert!(m0
            .iter()
            .zip(at(&c, 0.4))
            .all(|(a, b)| (a - b).abs() < 1e-12));

        // at an interior knot (1/3 for six points' cubic)
        let knot = parts(&c).0[4];
        let (before, after) = split_at(&c, knot).unwrap();
        assert_eq!(degree_and_domain(&before).1, [0.0, knot]);
        same_over(&before, &c, 1e-12);
        same_over(&after, &c, 1e-12);
    }

    #[test]
    fn a_split_arc_stays_rational_on_its_circle() {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let arc = Curve::RationalSpline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            homogeneous: vec![
                [10.0, 0.0, 0.0, 1.0],
                [10.0 * w, 10.0 * w, 0.0, w],
                [0.0, 10.0, 0.0, 1.0],
            ],
        };
        let (before, after) = split_at(&arc, 0.5).unwrap();
        for piece in [&before, &after] {
            assert!(matches!(piece, Curve::RationalSpline { .. }), "{piece:?}");
            assert_eq!(degree_and_domain(piece).0, 2);
            same_over(piece, &arc, 1e-12);
            let (_, [a, b]) = degree_and_domain(piece);
            for i in 0..=20 {
                let p = at(piece, a + (b - a) * f64::from(i) / 20.0);
                let r2 = p[0] * p[0] + p[1] * p[1];
                assert!((r2 - 100.0).abs() < 1e-9, "r² = {r2}");
            }
        }
    }

    #[test]
    fn a_split_at_an_end_outside_or_of_a_closed_curve_is_refused() {
        let c = cv_curve(&WAVE, 3).unwrap();
        for t in [0.0, 1.0, -0.5, 1.5, f64::NAN, f64::INFINITY] {
            assert_eq!(split_at(&c, t), Err(Error::Argument), "{t}");
        }
        // within the kernel's snap of an end: moved onto it, so no piece is left
        assert_eq!(split_at(&c, 1e-8), Err(Error::Argument));
        assert_eq!(split_at(&c, 1.0 - 1e-8), Err(Error::Argument));
        let closed = crate::curve_fit::closed_cv_curve(&WAVE, 3).unwrap();
        assert_eq!(split_at(&closed, 0.5), Err(Error::Argument));
        let line = Curve::Line {
            start: [0.0; 3],
            end: [1.0; 3],
        };
        assert_eq!(split_at(&line, 0.5), Err(Error::Argument));
    }

    #[test]
    fn joints_are_the_knots_held_as_many_times_as_the_degree() {
        // The cubic on WAVE has the inner knots 1/3 and 2/3 once each: no joint. With 0.5
        // inserted three times, the degree, it has one there, and only strictly inside.
        let mut c = cv_curve(&WAVE, 3).unwrap();
        assert_eq!(joints(&c, [0.0, 1.0]), Ok(vec![]));
        for _ in 0..3 {
            c = insert_knot(&c, 0.5).unwrap();
        }
        assert_eq!(joints(&c, [0.0, 1.0]), Ok(vec![0.5]));
        assert_eq!(joints(&c, [0.5, 1.0]), Ok(vec![]));
        // Unclamped knots are read as they are: 0 to 9 under 6 points, a cubic, each held once.
        let floating = Curve::Spline {
            knots: (0..10).map(f64::from).collect(),
            points: WAVE.to_vec(),
        };
        assert_eq!(joints(&floating, [3.0, 6.0]), Ok(vec![]));
        // Not a spline, or fewer knots than its points need: refused.
        let line = Curve::Line {
            start: [0.0; 3],
            end: [1.0; 3],
        };
        assert_eq!(joints(&line, [0.0, 1.0]), Err(Error::Argument));
        let short = Curve::Spline {
            knots: vec![0.0, 1.0],
            points: WAVE.to_vec(),
        };
        assert_eq!(joints(&short, [0.0, 1.0]), Err(Error::Argument));
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
