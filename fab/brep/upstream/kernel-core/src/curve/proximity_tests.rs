
    use super::*;
    use crate::curve::ellipse::{Ellipse, EllipseOptions};
    use crate::curve::line::Line;
    use crate::math::Point3;

    #[test]
    fn subnormal_split_rounding_cannot_prove_crossing_curves_disjoint() {
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::CPoint;

        let k = Kernel::default();
        let domain = Extent1d::from_min_max(0.0, 1.0);
        let left = Extent1d::from_min_max(0.0, 0.5);
        let crossing = Curve::from(Line::from_points(
            Point3::new(3.0 / 10.0, 1.0 / 40.0, 0.0),
            Point3::new(9.0 / 20.0, 1.0 / 40.0, 0.0),
            3,
        ));
        for weight in [f64::from_bits(16), f64::MIN_POSITIVE, 1.0] {
            // Equal weights define exactly (u, u/16, 0). At the smallest
            // weight, splitting at 1/2 rounds the weighted y = 2^-1075 to zero.
            let curve = Curve::from(BSplineCurve::from_nurb(
                NurbCurve::new(
                    vec![
                        CPoint::new(0.0, 0.0, 0.0, weight),
                        CPoint::new(weight, weight / 16.0, 0.0, weight),
                    ],
                    1,
                    vec![0.0, 0.0, 1.0, 1.0],
                )
                .unwrap(),
                3,
                false,
            ));
            if let Some(bounds) = native_piece_box(&curve, &left) {
                assert!(
                    bounds.contains_point(Point3::new(0.5, 1.0 / 32.0, 0.0), 0.0),
                    "weight {weight}: {bounds:?} misses the exact endpoint"
                );
            }
            // At the stored horizontal y = fl(1/40), x = 16y is strictly inside
            // both pieces. This is an exact intersection of the stored inputs.
            assert!(!curve.proved_disjoint(&k, left, &crossing, domain).unwrap());
        }
    }

    #[test]
    fn disjoint_curves_need_whole_span_separation() {
        use crate::nurbs::b_spline_curve::BSplineCurve;
        use crate::nurbs::crv_basic::Curve as NurbCurve;
        use crate::nurbs::math::{CPoint, NOW};

        let k = Kernel::default();
        let seam = Curve::from(Line::from_points(
            Point3::new(-1.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
            3,
        ));
        let cubic = |heights: [f64; 4]| {
            let points = [-1.0, -1.0 / 3.0, 1.0 / 3.0, 1.0]
                .into_iter()
                .zip(heights)
                .map(|(x, y)| CPoint::new(x, y, 0.0, NOW))
                .collect();
            Curve::from(BSplineCurve::from_nurb(
                NurbCurve::new(points, 3, vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]).unwrap(),
                3,
                false,
            ))
        };
        let domain = Extent1d::from_min_max(0.0, 1.0);
        // Negative controls, but y(t) = 1 - 3.3t(1-t) >= 0.175 everywhere.
        let apart = cubic([1.0, -0.1, -0.1, 1.0]);
        assert!(seam.proved_disjoint(&k, domain, &apart, domain).unwrap());
        // All three stations are positive, but y(1/4) = -13/32: two crossings.
        let crossing = cubic([1.0, -3.0, 3.0, 1.0]);
        for t in [0.0, 0.5, 1.0] {
            assert!(crossing.evaluate_point(&k, t).unwrap().y > 0.0);
        }
        assert!(!seam.proved_disjoint(&k, domain, &crossing, domain).unwrap());
        assert!(seam
            .proved_disjoint(&k, domain, &crossing, Extent1d::from_min_max(0.5, 1.0))
            .unwrap());
        assert!(!seam.proved_disjoint(&k, domain, &seam, domain).unwrap());
        let tangent = cubic([3.0, -1.0, -1.0, 3.0]);
        assert!(!seam.proved_disjoint(&k, domain, &tangent, domain).unwrap());
        assert!(!seam
            .proved_disjoint(&k, domain, &apart, Extent1d::from_min_max(-1.0, 1.0))
            .unwrap());
    }

    /// A full circle or ellipse about `centre` in the plane z = `centre.z`.
    fn ellipse(k: &Kernel, centre: Point3, rx: f64, ry: f64) -> Curve {
        circle_along(k, centre, Vec3::X, Vec3::Y, rx, ry)
    }

    /// A full circle or ellipse about `centre`, radius `rx` along `x` (its seam, angle 0, at
    /// `centre + rx x`) and `ry` along `y` (angle 90 degrees).
    fn circle_along(k: &Kernel, centre: Point3, x: Vec3, y: Vec3, rx: f64, ry: f64) -> Curve {
        let domain = Extent1d::from_min_max(0.0, 360.0);
        let opts = EllipseOptions::default();
        Curve::from(Ellipse::new(k, centre, x, y, domain, rx, ry, &opts).unwrap())
    }

    /// The parameter of `curve` nearest `p`.
    fn at(k: &Kernel, curve: &Curve, p: Point3) -> f64 {
        let ivl = curve.natural_interval();
        curve
            .drop_point(k, &ivl, p, None, 1e-9, None, SolverOperation::Minimize)
            .unwrap()
            .parameter
    }

    /// The seat tube's end circle and the top tube's wall cut by its plane (WR-579): a
    /// circle of radius 16 and an ellipse of radii 71 and 16 whose centres are 1.6e-3
    /// apart along the long axis. Near their common top, `y = 16 - u^2 / 32` against
    /// `16 - 16 (u - 1.6e-3)^2 / (2 71^2)`: 4.1e-9 apart at `u = 0`, 1.2e-7 at `u = 2e-3`,
    /// 4.7e-6 at `u = 1.25e-2`.
    #[test]
    fn a_circle_and_an_ellipse_through_one_top_are_together_as_far_as_their_gap() {
        let k = Kernel::default();
        let circle = ellipse(&k, Point3::new(0.0, 0.0, 0.0), 16.0, 16.0);
        let other = ellipse(&k, Point3::new(1.6e-3, 0.0, 0.0), 71.0, 16.0);
        let on_circle = |u: f64| Point3::new(u, (256.0 - u * u).sqrt(), 0.0);
        let on_other = |u: f64| {
            let s = (u - 1.6e-3) / 71.0;
            Point3::new(u, 16.0 * (1.0 - s * s).sqrt(), 0.0)
        };
        let piece = |c: &Curve, p: Point3, q: Point3| {
            let (s, t) = (at(&k, c, p), at(&k, c, q));
            Extent1d::from_min_max(s.min(t), s.max(t))
        };
        let gap = |u: f64| (on_circle(u).y - on_other(u).y).abs();
        // from the corner to the crossing, the stretch of WR-579
        let (u0, u1) = (-8.6e-5, 2.94e-4);
        let (ic, io) = (
            piece(&circle, on_circle(u0), on_circle(u1)),
            piece(&other, on_other(u0), on_other(u1)),
        );
        let widest = gap(0.0).max(gap(u0)).max(gap(u1));
        assert!(widest < 5e-9, "{widest}");
        assert!(circle
            .proved_together(&k, &ic, &other, &io, 1e-8, &[])
            .unwrap());
        assert!(!circle
            .proved_together(&k, &ic, &other, &io, 1e-9, &[])
            .unwrap());
        // a longer stretch parts farther: together within 5e-6, not within 2e-6
        let (u0, u1) = (0.0, 1.25e-2);
        let (ic, io) = (
            piece(&circle, on_circle(u0), on_circle(u1)),
            piece(&other, on_other(u0), on_other(u1)),
        );
        assert!((gap(u1) - 4.7e-6).abs() < 1e-7, "{}", gap(u1));
        assert!(circle
            .proved_together(&k, &ic, &other, &io, 5e-6, &[])
            .unwrap());
        assert!(!circle
            .proved_together(&k, &ic, &other, &io, 2e-6, &[])
            .unwrap());
    }

    #[test]
    fn a_spline_with_a_gap_does_not_prove_an_unbroken_seam() {
        use crate::nurbs::crv_basic::Curve as Nurb;
        use crate::nurbs::math::{CPoint, NOW};

        let k = Kernel::default();
        let line = Curve::from(Line::from_points(Point3::ZERO, Vec3::X, 3));
        let spline = |xs: &[f64], knots: &[f64]| {
            let points = xs.iter().map(|&x| CPoint::new(x, 0.0, 0.0, NOW)).collect();
            let nurb = Nurb::new(points, 1, knots.to_vec()).unwrap();
            Curve::from(BSplineCurve::from_nurb(nurb, 3, true))
        };
        let broken = spline(&[0.0, 0.1, 0.9, 1.0], &[0.0, 0.0, 0.5, 0.5, 1.0, 1.0]);
        let whole = Extent1d::from_min_max(0.0, 1.0);
        // The line midpoint is 0.4 from either component.
        assert!(matches!(
            line.proved_overlap(&k, &whole, &broken, &whole, 0.01)
                .unwrap(),
            Overlap::Unproved(_)
        ));
        assert!(!line
            .proved_near(&k, &whole, &broken, &whole, 0.01, &[])
            .unwrap());
        assert!(!broken
            .proved_together(&k, &whole, &line, &whole, 0.01, &[])
            .unwrap());

        // A subinterval away from the break and a continuous spline still certify.
        let first = Extent1d::from_min_max(0.0, 0.25);
        let first_line = Extent1d::from_min_max(0.0, 0.05);
        assert!(line
            .proved_together(&k, &first_line, &broken, &first, 1e-8, &[])
            .unwrap());
        let joined = spline(&[0.0, 0.5, 1.0], &[0.0, 0.0, 0.5, 1.0, 1.0]);
        assert!(line
            .proved_together(&k, &whole, &joined, &whole, 1e-8, &[])
            .unwrap());
        // A repeated knot is also continuous when its two endpoint controls agree.
        let touching = spline(&[0.0, 0.5, 0.5, 1.0], &[0.0, 0.0, 0.5, 0.5, 1.0, 1.0]);
        assert!(line
            .proved_together(&k, &whole, &touching, &whole, 1e-8, &[])
            .unwrap());
        let broken_form = form(&broken).unwrap();
        assert!(broken_form.tube(0.0, 0.5).unwrap().is_none());
        assert!(broken_form.tube(0.5, 1.0).unwrap().is_none());
        // The last two interior knots coincide, one representable step after the first.
        let t = 0.5_f64.next_up();
        let clustered = spline(&[0.0, 0.1, 0.1, 0.9, 1.0], &[0.0, 0.0, 0.5, t, t, 1.0, 1.0]);
        assert!(form(&clustered).unwrap().tube(0.0, 1.0).unwrap().is_none());
    }

    /// #27212: a piece's tube, its span found by bisection, is the one built on the span a
    /// scan of the knots finds ([`Span::of`]), to the last bit: a rational cubic with single,
    /// double and triple knots, for pieces inside each span and ending on its knots. A piece
    /// across a knot is not read off one span.
    #[test]
    fn a_tube_is_read_off_the_span_a_scan_finds() {
        use crate::nurbs::crv_basic::Curve as Nurb;
        use crate::nurbs::math::CPoint;

        let mut knots = vec![0.0; 4];
        for i in 1..=30_u32 {
            let u = f64::from(i) + 0.03 * f64::from(i % 5);
            knots.extend(std::iter::repeat_n(u, 1 + i as usize % 3));
        }
        knots.extend([31.5; 4]);
        let points = (0..knots.len() - 4)
            .map(|i| {
                let i = i as f64;
                let w = 1.0 + 0.25 * (i % 4.0);
                CPoint::new(w * i, w * ((i * i) % 7.0), w * (0.1 * i), w)
            })
            .collect();
        let curve = Curve::from(BSplineCurve::from_nurb(
            Nurb::new(points, 3, knots.clone()).unwrap(),
            3,
            true,
        ));
        let CurveKind::BSpline(spline) = curve.kind() else {
            panic!("a B-spline");
        };
        let form = form(&curve).unwrap();
        let mut spans = 0;
        for w in knots.windows(2).filter(|w| w[0] < w[1]) {
            let at = |s: f64| w[0] + s * (w[1] - w[0]);
            for (a, b) in [
                (w[0], w[1]),
                (w[0], at(0.3)),
                (at(0.3), at(0.4)),
                (at(0.9), w[1]),
            ] {
                let span = Span::of(spline, 0.5 * (a + b)).unwrap();
                let want = span.hull_with(a, b, tube_from_hull).flatten().unwrap();
                let got = form.tube(a, b).unwrap().unwrap();
                assert_eq!(
                    (got.a, got.b, got.rho),
                    (want.a, want.b, want.rho),
                    "[{a}, {b}]"
                );
            }
            spans += 1;
        }
        assert_eq!(spans, 31);
        // over the knot at 1.03 the hull holds both spans' points: a wider tube than either's
        let across = form.tube(0.5, 1.5).unwrap().unwrap();
        for (a, b) in [(0.5, 1.03), (1.03, 1.5)] {
            assert!(across.rho > form.tube(a, b).unwrap().unwrap().rho);
        }
    }

    /// #27249: two parallel segments of length 10 one unit apart. Along the x axis they are
    /// proved apart by 0.5 and by 0.9 but not by 1.0 or 1.5, and disjoint (`proved_disjoint`, a
    /// gap of 0). Turned to run along (1, 1, 0), the boxes that prove a gap separate on one
    /// coordinate axis, where facing pieces are only 1 / sqrt 2 apart: proved apart by 0.5,
    /// not by 0.9 though they are 1 apart (the limit `faces_that_meet` takes for a touch). A
    /// gap that is not finite or is negative proves nothing.
    #[test]
    fn parallel_segments_are_proved_apart_by_less_than_their_axis_separation_only() {
        let k = Kernel::default();
        let pair = |along: Vec3, across: Vec3| {
            let start = Point3::new(3.0, -2.0, 1.0);
            (
                Curve::from(Line::from_points(start, start + along * 10.0, 3)),
                Curve::from(Line::from_points(
                    start + across,
                    start + across + along * 10.0,
                    3,
                )),
            )
        };
        let axis = pair(Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0));
        let diagonal = pair(
            Vec3::new(1.0, 1.0, 0.0).unitize().unwrap(),
            Vec3::new(-1.0, 1.0, 0.0).unitize().unwrap(),
        );
        for ((one, other), gaps) in [
            (
                &axis,
                [
                    (0.0, true),
                    (0.5, true),
                    (0.9, true),
                    (1.0, false),
                    (1.5, false),
                ],
            ),
            (
                &diagonal,
                [
                    (0.0, true),
                    (0.5, true),
                    (0.9, false),
                    (1.0, false),
                    (1.5, false),
                ],
            ),
        ] {
            let (i, j) = (one.natural_interval(), other.natural_interval());
            for (gap, proved) in gaps {
                assert_eq!(
                    one.proved_apart(&k, i, other, j, gap).unwrap(),
                    proved,
                    "gap {gap}"
                );
            }
            assert!(one.proved_disjoint(&k, i, other, j).unwrap());
            for gap in [-0.1, f64::NAN, f64::INFINITY] {
                assert!(
                    !one.proved_apart(&k, i, other, j, gap).unwrap(),
                    "gap {gap}"
                );
            }
        }
    }

    /// #27249: the long close sides of `faces_with_long_close_diagonal_sides_are_not_grouped`
    /// (solidcore-ops' prism tests): (0, 1) to (100, 101) and (0, 1.1) to (100, 101.1), 0.07
    /// apart along (1, 1) for 141. The proof runs out of pieces before it shows them apart even
    /// by 1e-6, so `faces_that_meet` intersects them instead.
    #[test]
    fn long_close_diagonal_segments_are_not_proved_apart() {
        let k = Kernel::default();
        let one = Curve::from(Line::from_points(
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(100.0, 101.0, 0.0),
            3,
        ));
        let other = Curve::from(Line::from_points(
            Point3::new(0.0, 1.1, 0.0),
            Point3::new(100.0, 101.1, 0.0),
            3,
        ));
        let (i, j) = (one.natural_interval(), other.natural_interval());
        assert!(!one.proved_apart(&k, i, &other, j, 1e-6).unwrap());
    }

    /// A chord of a circle strays from its arc by the sagitta, and the arc from the chord
    /// by as much: 1.25e-3 for a chord 0.2 long on a radius of 4.
    #[test]
    fn a_chord_and_its_arc_are_together_within_the_sagitta() {
        let k = Kernel::default();
        let circle = ellipse(&k, Point3::new(1.0, -2.0, 3.0), 4.0, 4.0);
        let half = det::asin(0.1_f64 / 4.0);
        // about the circle's top, away from its seam
        let p = Point3::new(1.0 - 0.1, -2.0 + 4.0 * det::cos(half), 3.0);
        let q = Point3::new(1.0 + 0.1, -2.0 + 4.0 * det::cos(half), 3.0);
        let line = Curve::from(Line::from_points(p, q, 3));
        let (s, t) = (at(&k, &circle, p), at(&k, &circle, q));
        let arc = Extent1d::from_min_max(s.min(t), s.max(t));
        let (s, t) = (at(&k, &line, p), at(&k, &line, q));
        let seg = Extent1d::from_min_max(s.min(t), s.max(t));
        let sagitta = 4.0 * (1.0 - det::cos(half));
        assert!((sagitta - 1.25e-3).abs() < 1e-6);
        for (a, ia, b, ib) in [(&line, &seg, &circle, &arc), (&circle, &arc, &line, &seg)] {
            assert!(a.proved_near(&k, ia, b, ib, sagitta * 1.001, &[]).unwrap());
            assert!(!a.proved_near(&k, ia, b, ib, sagitta * 0.999, &[]).unwrap());
        }
        // the whole circle is not within the chord's reach, nor of a kind refused
        let whole = circle.natural_interval();
        assert!(!circle
            .proved_near(&k, &whole, &line, &seg, 1.0, &[])
            .unwrap());
        assert!(!line
            .proved_near(&k, &seg, &circle, &arc, f64::NAN, &[])
            .unwrap());
        // within half the sagitta only where the chord is in a ball about an end of the arc:
        // balls that reach the chord's middle hold all of it, shorter ones leave the middle
        let half_way = 0.5 * sagitta;
        let balls = |r: f64| [(p, r), (q, r)];
        let within = |ends: &[(Vec3, f64)]| {
            line.proved_near(&k, &seg, &circle, &arc, half_way, ends)
                .unwrap()
        };
        assert!(!within(&[]));
        assert!(within(&balls(0.11)));
        assert!(!within(&balls(0.04)));
    }

    /// Two lines along x: one from 0 to 10, one from 5 to 15 (either way along), run together
    /// from 5 to 10, the second half of the first and the first half of the second; a copy
    /// of the first runs with it all along; one half a unit off runs with neither at a
    /// hundredth; one meeting it end to end only touches.
    #[test]
    fn lines_along_one_another_run_together_over_their_shared_part() {
        let k = Kernel::default();
        let line = |a: f64, b: f64, y: f64| {
            Curve::from(Line::from_points(
                Point3::new(a, y, 0.0),
                Point3::new(b, y, 0.0),
                3,
            ))
        };
        let a = line(0.0, 10.0, 0.0);
        let ia = a.natural_interval();
        for (b, same) in [(line(5.0, 15.0, 0.0), true), (line(15.0, 5.0, 0.0), false)] {
            let ib = b.natural_interval();
            let Overlap::Proved(run) = a.proved_overlap(&k, &ia, &b, &ib, 1e-2).unwrap() else {
                panic!("not proved");
            };
            assert_eq!(run.same_sense, same);
            let near = |x: [f64; 2], y: [f64; 2]| {
                (x[0] - y[0]).abs() <= 1e-12 && (x[1] - y[1]).abs() <= 1e-12
            };
            assert!(near(run.fractions[0], [0.5, 1.0]), "{run:?}");
            let theirs = if same { [0.0, 0.5] } else { [0.5, 1.0] };
            assert!(near(run.fractions[1], theirs), "{run:?}");
        }
        let copy = line(0.0, 10.0, 0.0);
        let Overlap::Proved(run) = a
            .proved_overlap(&k, &ia, &copy, &copy.natural_interval(), 1e-2)
            .unwrap()
        else {
            panic!("not proved");
        };
        assert_eq!(run.fractions, [[0.0, 1.0]; 2]);
        let off = line(0.0, 10.0, 0.5);
        assert_eq!(
            a.proved_overlap(&k, &ia, &off, &off.natural_interval(), 1e-2)
                .unwrap(),
            Overlap::Apart
        );
        let after = line(10.0, 20.0, 0.0);
        assert_eq!(
            a.proved_overlap(&k, &ia, &after, &after.natural_interval(), 1e-2)
                .unwrap(),
            Overlap::Apart
        );
        assert!(a.proved_overlap(&k, &ia, &copy, &ia, f64::NAN).is_err());
        assert!(a.proved_overlap(&k, &ia, &copy, &ia, 0.0).is_err());
    }

    /// Two circles of radius 4 about the origin in z = 0 (#18163): a closed curve has no ends,
    /// and its two ends, at its seam, are one point; the run is the whole of both, whether
    /// their seams fall together (angle 0 of both along x), apart (the other's along y) or
    /// the other runs the other way (its angle 90 along -y). A circle that touches it at one
    /// point, (0, 4, 0) away from both seams or (4, 0, 0) where both seams are, is apart.
    #[test]
    fn two_closed_curves_along_one_another_run_together_over_the_whole_of_each() {
        let k = Kernel::default();
        let o = Point3::new(0.0, 0.0, 0.0);
        let a = ellipse(&k, o, 4.0, 4.0);
        let ia = a.natural_interval();
        // 1e-3: the circles' tubes are proved in pieces of about sqrt(8 * 4 * 1e-3) = 0.18
        let radius = 1e-3;
        for (x, y, same) in [
            (Vec3::X, Vec3::Y, true),
            (Vec3::Y, -Vec3::X, true),
            (Vec3::X, -Vec3::Y, false),
        ] {
            let b = circle_along(&k, o, x, y, 4.0, 4.0);
            let ib = b.natural_interval();
            let Overlap::Proved(run) = a.proved_overlap(&k, &ia, &b, &ib, radius).unwrap() else {
                panic!("not proved: x {x:?}, y {y:?}");
            };
            assert_eq!(run.intervals, [ia, ib], "x {x:?}, y {y:?}");
            assert_eq!(run.fractions, [[0.0, 1.0]; 2], "x {x:?}, y {y:?}");
            assert_eq!(run.same_sense, same, "x {x:?}, y {y:?}");
        }
        for (centre, x) in [
            (Point3::new(0.0, 8.0, 0.0), Vec3::X),
            (Point3::new(8.0, 0.0, 0.0), -Vec3::X),
        ] {
            let b = circle_along(&k, centre, x, Vec3::Y, 4.0, 4.0);
            assert_eq!(
                a.proved_overlap(&k, &ia, &b, &b.natural_interval(), radius)
                    .unwrap(),
                Overlap::Apart,
                "{centre:?}"
            );
        }
    }

    /// An arc and its chord share their ends but part by the sagitta between them: at a
    /// radius below it the run's ends are found and the run is not proved; above it, proved.
    #[test]
    fn a_chord_and_its_arc_run_together_only_within_the_sagitta() {
        let k = Kernel::default();
        let circle = ellipse(&k, Point3::new(0.0, 0.0, 0.0), 4.0, 4.0);
        let half = det::asin(0.1_f64 / 4.0);
        let p = Point3::new(-0.1, 4.0 * det::cos(half), 0.0);
        let q = Point3::new(0.1, 4.0 * det::cos(half), 0.0);
        let chord = Curve::from(Line::from_points(p, q, 3));
        let (s, t) = (at(&k, &circle, p), at(&k, &circle, q));
        let arc = Extent1d::from_min_max(s.min(t), s.max(t));
        let sagitta = 4.0 * (1.0 - det::cos(half));
        let seg = chord.natural_interval();
        assert!(matches!(
            chord
                .proved_overlap(&k, &seg, &circle, &arc, 0.5 * sagitta)
                .unwrap(),
            Overlap::Unproved(_)
        ));
        assert!(matches!(
            chord
                .proved_overlap(&k, &seg, &circle, &arc, 1.01 * sagitta)
                .unwrap(),
            Overlap::Proved(_)
        ));
    }

    /// A line across a circle of radius 2 at the origin: the crossing's reach along the
    /// circle is the tolerance over the sine of the angle, enclosed. At 30 degrees it is
    /// within a hair of `1e-5 / sin 30`; at 0.16 degrees (sine 0.0028), where the first
    /// order gives 3.6e-3, the circle turns by more than that angle within the reach and
    /// nothing is proved; a line along the tangent proves nothing either.
    #[test]
    fn a_crossing_s_reach_is_enclosed_and_a_grazing_one_has_none() {
        let k = Kernel::default();
        let circle = ellipse(&k, Point3::new(0.0, 0.0, 0.0), 2.0, 2.0);
        // the circle's top, away from its seam: tangent along x
        let p = Point3::new(0.0, 2.0, 0.0);
        let s = at(&k, &circle, p);
        let reach = |degrees: f64| {
            let (sin, cos) = det::sin_cos(degrees.to_radians());
            let d = Vec3::new(cos, sin, 0.0);
            let line = Curve::from(Line::from_points(p - d, p + d, 3));
            let t = at(&k, &line, p);
            line.crossing_reach(&k, t, &circle, s, p, 1e-5).unwrap()
        };
        let steep = reach(30.0).unwrap();
        assert!((2e-5..2.001e-5).contains(&steep), "{steep}");
        let stray = circle
            .stray_from_line(&k, s, Vec3::new(1.0, 0.0, 0.0), p, steep)
            .unwrap()
            .unwrap();
        assert!(stray < 1e-9, "{stray}");
        assert_eq!(reach(0.16), None);
        assert_eq!(reach(0.0), None);
    }

    /// A line that cuts a shallow cap of depth `d` off a circle of radius 0.08 crosses it twice,
    /// `2 h` apart, `h = sqrt(2 r d - d^2)` (tangency-labs/solidcraft#32231). Going from a
    /// crossing towards the other, the circle is `sqrt(r^2 - (h - x)^2) - (r - d)` off the line
    /// at `x`: with the tolerance for that distance, `x` is how far the crossing is truly known, so
    /// the reach is at least that; and it is short of `h` by more than the tolerance, so that the
    /// regions of the two crossings, `2 h` apart, are proved apart, either curve the edge. A cap no
    /// deeper than the tolerance leaves the line within it from one crossing to the other: no
    /// reach. Nor is there one where the crossing is at the circle's seam, past which the
    /// chords do not look.
    #[test]
    fn a_line_cutting_a_shallow_cap_off_a_circle_has_a_reach_short_of_the_other_crossing() {
        let k = Kernel::default();
        let (r, tol) = (0.08_f64, 1e-5_f64);
        // `turn`: from the circle's seam to the cap's middle
        let reach = |d: f64, turn: f64| {
            let h = (2.0 * r * d - d * d).sqrt();
            let (sin, cos) = det::sin_cos(turn);
            let (out, along) = (Vec3::new(cos, sin, 0.0), Vec3::new(-sin, cos, 0.0));
            let circle = ellipse(&k, Point3::new(0.0, 0.0, 0.0), r, r);
            let foot = out * (r - d);
            let line = Curve::from(Line::from_points(
                foot - along * 0.17,
                foot + along * 0.17,
                3,
            ));
            [h, -h].map(|x| {
                let p = foot + along * x;
                let (t, s) = (at(&k, &circle, p), at(&k, &line, p));
                [
                    circle
                        .crossing_reach_by_chords(&k, t, &line, s, p, tol)
                        .unwrap(),
                    line.crossing_reach_by_chords(&k, s, &circle, t, p, tol)
                        .unwrap(),
                ]
            })
        };
        for d in [1.8e-5, 2e-5, 2.2e-5, 3e-5, 5e-5, 1e-4, 5e-4] {
            let h = (2.0 * r * d - d * d).sqrt();
            let known = h - (r * r - (r - d + tol) * (r - d + tol)).sqrt();
            for turn in [2.0, 2.7, 4.0] {
                for found in reach(d, turn).into_iter().flatten() {
                    let found = found.unwrap_or_else(|| panic!("cap {d}, turn {turn}: none"));
                    assert!(
                        (known..h - tol).contains(&found),
                        "cap {d}, turn {turn}: {found} not in {known} to {h}"
                    );
                }
            }
        }
        for d in [2e-6, 0.99e-5] {
            assert_eq!(reach(d, 2.0), [[None; 2]; 2], "cap {d}");
        }
        // the crossing at the seam
        let d = 2e-5;
        let turn = det::atan2((2.0 * r * d - d * d).sqrt(), r - d);
        assert_eq!(reach(d, turn)[1], [None; 2]);
    }

    /// A circle biting past a line by more than `2 * tol` (where the symmetric `4^n`
    /// tangent-cone window still has a dead zone up to ~`2.67 * tol`) gets a certified reach
    /// strictly less than half the chord in both directions, while a bite at or below
    /// `2 * tol` (`xsect_tol`) returns `None` on the full circle so grazing contacts stay
    /// merged. When the circle's domain is restricted to the inside-face side of the crossing
    /// (`crossing_reach_within`), even `bite = 2 * tol` certifies its tight one-sided reach.
    #[test]
    fn a_shallow_arc_biting_past_tolerance_has_a_certified_crossing_reach() {
        let k = Kernel::default();
        let tol = 1e-5;
        let r = 0.05;
        for (bite, expect_some) in [
            (0.5e-5, false),
            (1.5e-5, false),
            (2.0e-5, false),
            (2.05e-5, true),
            (2.2e-5, true),
            (2.5e-5, true),
        ] {
            let cx = 0.03 + r - bite;
            let circle = ellipse(&k, Point3::new(cx, 0.2, 0.03), r, r);
            let line = Curve::from(Line::from_points(
                Point3::new(0.03, 0.03, 0.03),
                Point3::new(0.03, 0.37, 0.03),
                3,
            ));
            let dy = (r * r - (r - bite) * (r - bite)).sqrt();
            let p = Point3::new(0.03, 0.2 + dy, 0.03);
            let t = at(&k, &circle, p);
            let s = at(&k, &line, p);
            let reach_cl = circle.crossing_reach(&k, t, &line, s, p, tol).unwrap();
            let reach_lc = line.crossing_reach(&k, s, &circle, t, p, tol).unwrap();
            if expect_some {
                let r_cl = reach_cl.unwrap_or_else(|| panic!("bite={bite:e}: circle->line None"));
                let r_lc = reach_lc.unwrap_or_else(|| panic!("bite={bite:e}: line->circle None"));
                assert!(r_cl < dy, "bite={bite:e}: r_cl={r_cl:e} >= dy={dy:e}");
                assert!(r_lc < dy, "bite={bite:e}: r_lc={r_lc:e} >= dy={dy:e}");
            } else {
                assert_eq!(reach_cl, None, "bite={bite:e}: circle->line must be None");
                assert_eq!(reach_lc, None, "bite={bite:e}: line->circle must be None");
            }
            if (bite - 2.0e-5).abs() < 1e-12 {
                // Restricted to the inside-face side `[0, t]`: proves tight reach `< dy`.
                let dom = circle.natural_interval();
                let inside = Extent1d::from_min_max(dom.min(), t);
                let r_in = circle
                    .crossing_reach_within(&k, t, &line, s, p, tol, Some(inside))
                    .unwrap()
                    .expect("inside-face domain should certify reach at bite=2e-5");
                assert!(r_in < dy, "r_in={r_in:e} >= dy={dy:e}");
            }
        }
    }

    /// A unit circle strays from its tangent line at its top by `1 - cos a` at the angle
    /// `a` from it: over a reach of 1e-3 the stray enclosed is at least the 5e-7 of the
    /// circle's points there (the point at 5e-4 rad is 1.25e-7 off, which a stray of zero
    /// left outside a region of radius 1e-8) and within a few times it; a line does not
    /// stray at all, to its rounding; a reach of zero or NaN encloses nothing.
    #[test]
    fn a_curved_edge_s_stray_from_its_tangent_is_enclosed() {
        let k = Kernel::default();
        let circle = ellipse(&k, Point3::new(0.0, 0.0, 0.0), 1.0, 1.0);
        let top = Point3::new(0.0, 1.0, 0.0);
        let s = at(&k, &circle, top);
        let reach = 1e-3;
        let stray = circle
            .stray_from_line(&k, s, Vec3::new(1.0, 0.0, 0.0), top, reach)
            .unwrap()
            .unwrap();
        for a in [5e-4_f64, -5e-4, 0.999e-3, -0.999e-3] {
            let off = 1.0 - det::cos(a);
            assert!(stray >= off, "stray {stray:e} below {off:e} at {a}");
        }
        assert!(stray < 4.0 * (1.0 - det::cos(1e-3_f64)), "{stray:e}");
        let line = Curve::from(Line::from_points(top - Vec3::X, top + Vec3::X, 3));
        let t = at(&k, &line, top);
        let flat = line
            .stray_from_line(&k, t, Vec3::new(1.0, 0.0, 0.0), top, reach)
            .unwrap()
            .unwrap();
        assert!(flat < 1e-13, "{flat:e}");
        for bad in [0.0, f64::NAN] {
            assert_eq!(
                circle
                    .stray_from_line(&k, s, Vec3::new(1.0, 0.0, 0.0), top, bad)
                    .unwrap(),
                None
            );
        }
    }

    fn optional_linear_spline() -> Curve {
        use crate::nurbs::crv_basic::Curve as Nurb;
        use crate::nurbs::math::{CPoint, NOW};
        let points = [0.0, 5.0, 10.0]
            .into_iter()
            .map(|x| CPoint::new(x, 0.0, 0.0, NOW))
            .collect();
        let nurb = Nurb::new(points, 2, vec![7.0, 7.0, 7.0, 19.0, 19.0, 19.0]).unwrap();
        Curve::from(BSplineCurve::from_nurb(nurb, 3, true))
    }

    fn assert_optional_pair(
        k: &Kernel,
        a: &Curve,
        ia: &Extent1d,
        b: &Curve,
        ib: &Extent1d,
        radius: f64,
        expected: bool,
    ) {
        use crate::geom::context::ProofWork;
        assert_eq!(
            a.proved_together(k, ia, b, ib, radius, &[]).unwrap(),
            expected,
            "plain geometric control"
        );
        let work = ProofWork::new(crate::prism::sheet::READ_WORK);
        assert_eq!(
            a.proved_together_with_work(k, ia, (b, ib), radius, &[], &work)
                .unwrap(),
            expected,
            "optional finite proof owner: {work:?}"
        );
        assert!(
            !work.is_disabled(),
            "a negative geometry verdict must not be quota exhaustion"
        );
    }

    #[test]
    fn optional_finite_proof_covers_full_reversed_and_reparameterized_domains() {
        let k = Kernel::default();
        let a = Curve::from(Line::from_points(
            Point3::ZERO,
            Point3::new(10.0, 0.0, 0.0),
            3,
        ));
        let whole = a.natural_interval();
        let forward = Curve::from(Line::from_points(
            Point3::ZERO,
            Point3::new(10.0, 0.0, 0.0),
            3,
        ));
        let reversed = Curve::from(Line::from_points(
            Point3::new(10.0, 0.0, 0.0),
            Point3::ZERO,
            3,
        ));
        let spline = optional_linear_spline();
        assert_ne!(
            whole,
            spline.natural_interval(),
            "the reparameterized control must use a different numeric domain"
        );
        for b in [&forward, &reversed, &spline] {
            assert_optional_pair(&k, &a, &whole, b, &b.natural_interval(), 1e-4, true);
            assert_optional_pair(&k, b, &b.natural_interval(), &a, &whole, 1e-4, true);
        }
    }

    #[test]
    fn optional_finite_proof_rejects_strict_subspans_and_disjoint_domains() {
        let k = Kernel::default();
        let a = Curve::from(Line::from_points(
            Point3::ZERO,
            Point3::new(10.0, 0.0, 0.0),
            3,
        ));
        let b = Curve::from(Line::from_points(
            Point3::ZERO,
            Point3::new(10.0, 0.0, 0.0),
            3,
        ));
        let whole = a.natural_interval();
        let half = Extent1d::from_min_max(whole.min(), whole.evaluate(0.5));
        // The missing half is five units long; a 1e-4 radius cannot cover it.
        assert_optional_pair(&k, &a, &whole, &b, &half, 1e-4, false);
        assert_optional_pair(&k, &b, &half, &a, &whole, 1e-4, false);
        let offset = Curve::from(Line::from_points(
            Point3::new(0.0, 1.0, 0.0),
            Point3::new(10.0, 1.0, 0.0),
            3,
        ));
        assert_optional_pair(
            &k,
            &a,
            &whole,
            &offset,
            &offset.natural_interval(),
            1e-4,
            false,
        );
    }

    #[test]
    fn optional_finite_proof_handles_closed_curves_without_matching_seams() {
        let k = Kernel::default();
        let a = circle_along(&k, Point3::ZERO, Vec3::X, Vec3::Y, 4.0, 4.0);
        for (x, y) in [(Vec3::Y, -Vec3::X), (Vec3::X, -Vec3::Y)] {
            let b = circle_along(&k, Point3::ZERO, x, y, 4.0, 4.0);
            // Both finite point sets are the same radius-four circle, despite seam/direction.
            assert_optional_pair(
                &k,
                &a,
                &a.natural_interval(),
                &b,
                &b.natural_interval(),
                1e-3,
                true,
            );
        }
    }

    #[test]
    fn optional_finite_proof_exhaustion_is_shared_and_does_not_change_the_plain_query() {
        use crate::geom::context::ProofWork;
        let k = Kernel::default();
        let a = Curve::from(Line::from_points(
            Point3::ZERO,
            Point3::new(10.0, 0.0, 0.0),
            3,
        ));
        let b = Curve::from(Line::from_points(
            Point3::new(10.0, 0.0, 0.0),
            Point3::ZERO,
            3,
        ));
        let ia = a.natural_interval();
        let ib = b.natural_interval();
        let work = ProofWork::new(crate::prism::sheet::READ_WORK);
        let shared = work.clone();
        assert!(work.same_operation(&shared));
        assert!(a
            .proved_together_with_work(&k, &ia, (&b, &ib), 1e-4, &[], &shared)
            .unwrap());
        // Exceed the whole operation allowance, without assuming the query's exact charge.
        assert!(!work.charge(Some(crate::prism::sheet::READ_WORK as u64 + 1)));
        assert!(shared.is_disabled());
        assert!(!b
            .proved_together_with_work(&k, &ib, (&a, &ia), 1e-4, &[], &shared)
            .unwrap());
        assert!(!a
            .proved_together_with_work(&k, &ia, (&b, &ib), 1e-4, &[], &work)
            .unwrap());
        assert!(a.proved_together(&k, &ia, &b, &ib, 1e-4, &[]).unwrap());
        let fresh = ProofWork::new(crate::prism::sheet::READ_WORK);
        assert!(!fresh.same_operation(&work));
        assert!(b
            .proved_together_with_work(&k, &ib, (&a, &ia), 1e-4, &[], &fresh)
            .unwrap());
    }

    #[test]
    fn optional_finite_proof_budget_sweep_preserves_a_nonanalytic_spline() {
        use crate::geom::context::ProofWork;
        let k = Kernel::default();
        let a = Curve::from(Line::from_points(
            Point3::ZERO,
            Point3::new(10.0, 0.0, 0.0),
            3,
        ));
        let b = optional_linear_spline();
        let ia = a.natural_interval();
        let ib = b.natural_interval();
        let allowance = crate::prism::sheet::READ_WORK;
        let mut trace = Vec::new();
        // These are varied headrooms, not expected implementation charges or stage names.
        for headroom in [0, 64, 512, 4096, 32768, 262144, allowance] {
            let work = ProofWork::new(allowance);
            let _ = work.charge(Some((allowance - headroom) as u64));
            let proved = a
                .proved_together_with_work(&k, &ia, (&b, &ib), 1e-4, &[], &work)
                .unwrap();
            assert_eq!(
                proved,
                !work.is_disabled(),
                "a matching spline either proves or runs out of optional work"
            );
            if headroom == 0 {
                assert!(!proved);
            }
            if headroom == allowance {
                assert!(proved);
            }
            assert!(a.proved_together(&k, &ia, &b, &ib, 1e-4, &[]).unwrap());
            trace.push((headroom, proved, work.is_disabled()));
        }
        // A native/wasm run may compare this deterministic trace; no platform sizes enter it.
        eprintln!("optional-finite-proof-headroom-trace: {trace:?}");
    }

    #[test]
    fn optional_finite_proof_does_not_draw_geometry_keys() {
        use crate::geom::context::ProofWork;
        fn next_key(k: &mut Kernel) -> crate::geom::attribute::ObjectKey {
            let mut marker = Curve::from(Line::from_points(Point3::ZERO, Vec3::X, 3));
            k.context
                .geometry_key(marker.notify_identity_slot())
                .unwrap()
        }
        let mut control = Kernel::default();
        let mut queried = Kernel::default();
        assert_eq!(next_key(&mut control), next_key(&mut queried));
        let a = Curve::from(Line::from_points(
            Point3::ZERO,
            Point3::new(10.0, 0.0, 0.0),
            3,
        ));
        let b = optional_linear_spline();
        let ia = a.natural_interval();
        let ib = b.natural_interval();
        assert!(a.notify_key().is_none());
        assert!(b.notify_key().is_none());
        let work = ProofWork::new(crate::prism::sheet::READ_WORK);
        assert!(a
            .proved_together_with_work(&queried, &ia, (&b, &ib), 1e-4, &[], &work)
            .unwrap());
        assert!(!work.charge(Some(crate::prism::sheet::READ_WORK as u64 + 1)));
        assert!(!a
            .proved_together_with_work(&queried, &ia, (&b, &ib), 1e-4, &[], &work)
            .unwrap());
        assert!(a.notify_key().is_none());
        assert!(b.notify_key().is_none());
        assert_eq!(
            next_key(&mut control),
            next_key(&mut queried),
            "optional success/exhaustion must not advance the model's geometry-key sequence"
        );
    }

    fn optional_point_kernel_with_headroom(headroom: usize) -> (Kernel, ProofWork) {
        let original = Kernel::default();
        assert!(original.cancel.is_none());
        let allowance = crate::prism::sheet::READ_WORK;
        let work = ProofWork::new(allowance);
        let query = original.optional_proof_view(&work).unwrap();
        // Owner64 + this uncancelled query view4096 are paid before headroom.
        let setup = 64 + 4096;
        let debit = allowance.checked_sub(setup + headroom).unwrap();
        assert!(work.charge(Some(u64::try_from(debit).unwrap())));
        (query, work)
    }

    #[test]
    fn optional_native_point_on_a_clamped_circle_keeps_the_point_and_general_routes_separate() {
        use crate::error::SolidError;
        use crate::nurbs::crv_basic::Curve as Nurb;
        use crate::nurbs::knots::Side;
        use crate::nurbs::math::CPoint;
        use crate::nurbs::nurbs_crv::crv_eval;

        let knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 3.0, 3.0, 4.0, 4.0, 4.0];
        // Four rational quadratic quarter circles. At the first span's midpoint,
        // Bernstein weights1/4,1/2,1/4 give (2sqrt(2), +/-2sqrt(2), 0).
        // Six256-byte classes separate the proved native Point credit1354 from
        // the unchanged generic-family2250 and the unclamped derivative fallback.
        let headroom = 6 * 256;
        for y_sign in [1.0, -1.0] {
            let w = 0.5_f64.sqrt();
            let xy = [
                (4.0, 0.0),
                (4.0, 4.0),
                (0.0, 4.0),
                (-4.0, 4.0),
                (-4.0, 0.0),
                (-4.0, -4.0),
                (0.0, -4.0),
                (4.0, -4.0),
                (4.0, 0.0),
            ];
            let pw = xy
                .into_iter()
                .enumerate()
                .map(|(i, (x, y))| {
                    let weight = if i % 2 == 0 { 1.0 } else { w };
                    CPoint::new(x * weight, y_sign * y * weight, 0.0, weight)
                })
                .collect();
            // Borrowed=true preserves the authored clamping, without knot fixup.
            let curve = Curve::from(BSplineCurve::from_nurb(
                Nurb::new(pw, 2, knots.clone()).unwrap(),
                3,
                true,
            ));
            let CurveKind::BSpline(native) = curve.kind() else {
                panic!("raw circle fixture kind")
            };
            assert_eq!(native.nurb_ref().unwrap().knots(), knots.as_slice());
            assert_eq!(native.natural_interval(), Extent1d::from_min_max(0.0, 4.0));
            let expected = Point3::new(2.0 * 2.0_f64.sqrt(), y_sign * 2.0 * 2.0_f64.sqrt(), 0.0);
            let ordinary = Kernel::default();
            let plain = curve.evaluate_point(&ordinary, 0.5).unwrap();
            assert!((plain - expected).length() < 1e-12);
            assert_eq!(
                crv_eval(native.nurb_ref().unwrap(), 0.5, Side::Left).unwrap(),
                plain
            );
            for (t, point) in [
                (0.0, Point3::new(4.0, 0.0, 0.0)),
                (0.5, plain),
                (1.0, Point3::new(0.0, y_sign * 4.0, 0.0)),
                (4.0, Point3::new(4.0, 0.0, 0.0)),
            ] {
                assert_eq!(curve.evaluate_point(&ordinary, t).unwrap(), point);
                let (query, work) = optional_point_kernel_with_headroom(headroom);
                assert_eq!(
                    curve.evaluate_point(&query, t).unwrap(),
                    point,
                    "{t}: {work:?}"
                );
                assert!(!work.is_disabled(), "{t}: {work:?}");
            }
            // Generic Evaluate(0) retains its distinct conservative family guard.
            let (query, work) = optional_point_kernel_with_headroom(headroom);
            assert!(matches!(
                curve.evaluate(&query, 0.5, 0, true, false),
                Err(SolidError::OutOfFuel { .. })
            ));
            assert!(work.is_disabled());
            let (query, work) =
                optional_point_kernel_with_headroom(crate::prism::sheet::READ_WORK - 64 - 4096);
            assert_eq!(
                curve.evaluate(&query, 0.5, 0, true, false).unwrap(),
                vec![plain]
            );
            assert!(!work.is_disabled());
            assert_eq!(native.nurb_ref().unwrap().knots(), knots.as_slice());
        }
    }

    #[test]
    fn optional_native_point_keeps_the_unclamped_inner_end_derivative_guard() {
        use crate::error::SolidError;
        use crate::nurbs::crv_basic::Curve as Nurb;
        use crate::nurbs::knots::Side;
        use crate::nurbs::math::{CPoint, NOW, NOZ};
        use crate::nurbs::nurbs_crv::{crv_derivs_into, crv_eval};

        // The unchanged existing p1 unclamped-end fixture and its hand-derived
        // 3/4,1/4 basis weights: borrowed=true must not repair these knots.
        let knots = vec![0.0, 0.1, 0.2, 0.5, 0.8, 0.9, 1.0];
        let controls = [(0.1, 0.2), (0.5, 0.9), (0.9, 0.3), (0.6, 0.1)];
        for (weights, expected) in [
            (
                None,
                [Vec3::new(0.2, 0.375, 0.0), Vec3::new(0.675, 0.15, 0.0)],
            ),
            (
                Some([2.0, 1.0, 3.0, 1.0]),
                [Vec3::new(11.0 / 70.0, 0.3, 0.0), Vec3::new(0.75, 0.2, 0.0)],
            ),
        ] {
            let pw = controls
                .iter()
                .enumerate()
                .map(|(i, &(x, y))| match weights {
                    Some(w) => CPoint::new(x * w[i], y * w[i], NOZ, w[i]),
                    None => CPoint::new(x, y, NOZ, NOW),
                })
                .collect();
            let curve = Curve::from(BSplineCurve::from_nurb(
                Nurb::new(pw, 2, knots.clone()).unwrap(),
                2,
                true,
            ));
            let CurveKind::BSpline(native) = curve.kind() else {
                panic!("unclamped fixture kind")
            };
            assert_eq!(native.nurb_ref().unwrap().knots(), knots.as_slice());
            assert_eq!(native.natural_interval(), Extent1d::from_min_max(0.0, 1.0));
            let ordinary = Kernel::default();
            for (t, expected) in [0.2, 0.8].into_iter().zip(expected) {
                assert!(0.0 < t && t < 1.0);
                let raw = native.nurb_ref().unwrap();
                assert!(
                    raw.knots().get(2) == Some(&t) || raw.knots().iter().rev().nth(2) == Some(&t)
                );
                // Actual legacy Point rejects this valid inner end. The successful
                // model Point therefore needs the real derivative fallback.
                assert!(crv_eval(raw, t, Side::Left).is_err());
                let plain = curve.evaluate_point(&ordinary, t).unwrap();
                assert!((plain - expected).length() < 1e-12, "{t}: {plain:?}");
                let mut from_derivative = [Vec3::ZERO];
                crv_derivs_into(raw, t, Side::Left, &mut from_derivative).unwrap();
                assert_eq!(from_derivative[0], plain);
                let (query, work) = optional_point_kernel_with_headroom(6 * 256);
                // This must stop at the charged heavy branch before its matrix work.
                assert!(matches!(
                    curve.evaluate_point(&query, t),
                    Err(SolidError::OutOfFuel { .. })
                ));
                assert!(work.is_disabled());
                let (query, work) =
                    optional_point_kernel_with_headroom(crate::prism::sheet::READ_WORK - 64 - 4096);
                assert_eq!(curve.evaluate_point(&query, t).unwrap(), plain);
                assert!(!work.is_disabled());
            }
            assert_eq!(native.nurb_ref().unwrap().knots(), knots.as_slice());
        }
    }

    #[test]
    fn optional_circle_certificate_checks_the_native_base_instead_of_the_ellipse_label() {
        use crate::nurbs::circle_deviation::{hausdorff_about_circle_with_work, RefCircle};

        let k = Kernel::default();
        let domain = Extent1d::from_min_max(0.0, 360.0);
        let mut stale = Ellipse::new(
            &k,
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            domain,
            4.0,
            4.0,
            &EllipseOptions::default(),
        )
        .unwrap();
        let actual = Ellipse::new(
            &k,
            Point3::ZERO,
            Vec3::X,
            Vec3::Y,
            domain,
            5.0,
            5.0,
            &EllipseOptions::default(),
        )
        .unwrap();
        // Keep the radius-four analytic reference and Polar table, but install
        // the actual radius-five native curve through the existing base seam.
        *stale.base_mut() = actual.base().clone_exact();
        assert_eq!(stale.radius_x, 4.0);
        let a = ellipse(&k, Point3::ZERO, 4.0, 4.0);
        let CurveKind::Ellipse(reference) = a.kind() else {
            panic!("ellipse fixture")
        };
        let whole = a.natural_interval();
        let quarter = Extent1d::from_min_max(whole.min(), whole.evaluate(0.25));
        assert_eq!(
            reference.base().evaluate_point(quarter.min()).unwrap(),
            Point3::new(4.0, 0.0, 0.0)
        );
        assert_eq!(
            stale.base().evaluate_point(quarter.min()).unwrap(),
            Point3::new(5.0, 0.0, 0.0)
        );
        let circle = RefCircle {
            center: Point3::ZERO,
            x_axis: Vec3::X,
            y_axis: Vec3::Y,
            radius: 4.0,
        };
        let work = ProofWork::new(crate::prism::sheet::READ_WORK);
        let bound = hausdorff_about_circle_with_work(
            reference.base().nurb_ref().unwrap(),
            [quarter.min(), quarter.max()],
            stale.base().nurb_ref().unwrap(),
            [quarter.min(), quarter.max()],
            &circle,
            &work,
        )
        .unwrap()
        .unwrap();
        // The concentric arcs are one unit apart, regardless of the stale label.
        assert!(bound >= 1.0);
        assert!(!work.is_disabled());
        let b = Curve::from(stale);
        // These arcs are separated by the independently checked native geometry.
        // A bounded proof may decline on work exhaustion; false does not certify
        // separation, but these point sets must not be certified at this radius.
        assert!(!a
            .proved_together(&k, &quarter, &b, &quarter, 1e-3, &[])
            .unwrap());
        let pair_work = ProofWork::new(crate::prism::sheet::READ_WORK);
        assert!(
            !a.proved_together_with_work(&k, &quarter, (&b, &quarter), 1e-3, &[], &pair_work)
                .unwrap(),
            "a stale ellipse label must not certify its changed native base: {pair_work:?}"
        );
    }

    #[test]
    fn optional_circle_certificate_keeps_strict_subspans_and_disjoint_arcs_apart() {
        use crate::nurbs::circle_deviation::{hausdorff_about_circle_with_work, RefCircle};

        let k = Kernel::default();
        let a = ellipse(&k, Point3::ZERO, 4.0, 4.0);
        let CurveKind::Ellipse(native) = a.kind() else {
            panic!("ellipse fixture")
        };
        let whole = a.natural_interval();
        let quarter = Extent1d::from_min_max(whole.min(), whole.evaluate(0.25));
        let half_quarter = Extent1d::from_min_max(whole.min(), whole.evaluate(0.125));
        let opposite = Extent1d::from_min_max(whole.evaluate(0.5), whole.evaluate(0.75));
        let circle = RefCircle {
            center: Point3::ZERO,
            x_axis: Vec3::X,
            y_axis: Vec3::Y,
            radius: 4.0,
        };
        let nurb = native.base().nurb_ref().unwrap();
        let work = ProofWork::new(crate::prism::sheet::READ_WORK);
        let bound = hausdorff_about_circle_with_work(
            nurb,
            [quarter.min(), quarter.max()],
            nurb,
            [half_quarter.min(), half_quarter.max()],
            &circle,
            &work,
        )
        .unwrap()
        .unwrap();
        // The 90-degree end is more than one unit from the 0..45-degree arc.
        assert!(bound > 1.0);
        assert_eq!(
            hausdorff_about_circle_with_work(
                nurb,
                [quarter.min(), quarter.max()],
                nurb,
                [opposite.min(), opposite.max()],
                &circle,
                &work,
            )
            .unwrap(),
            None,
            "opposite arcs have no common strict half-turn chart"
        );
        assert!(!work.is_disabled());
        // The closed-form arc extents establish separation; the direct bounds
        // above exercise coefficient handling independently. The optional API's
        // false means unproved, including exhausted work; these
        // cases require no false positive, not a definitive separation verdict.
        for (left, right) in [
            (&quarter, &half_quarter),
            (&half_quarter, &quarter),
            (&quarter, &opposite),
        ] {
            assert!(!a.proved_together(&k, left, &a, right, 1e-3, &[]).unwrap());
            let pair_work = ProofWork::new(crate::prism::sheet::READ_WORK);
            assert!(
                !a.proved_together_with_work(&k, left, (&a, right), 1e-3, &[], &pair_work)
                    .unwrap(),
                "a strict subspan or disjoint arc must not be certified: {pair_work:?}"
            );
        }
    }

    #[test]
    fn optional_circle_certificate_declines_a_whole_turn_while_the_finite_cover_still_proves_it() {
        use crate::nurbs::circle_deviation::{hausdorff_about_circle_with_work, RefCircle};

        let k = Kernel::default();
        let a = ellipse(&k, Point3::ZERO, 4.0, 4.0);
        let CurveKind::Ellipse(native) = a.kind() else {
            panic!("ellipse fixture")
        };
        let whole = a.natural_interval();
        let circle = RefCircle {
            center: Point3::ZERO,
            x_axis: Vec3::X,
            y_axis: Vec3::Y,
            radius: 4.0,
        };
        let work = ProofWork::new(crate::prism::sheet::READ_WORK);
        assert_eq!(
            hausdorff_about_circle_with_work(
                native.base().nurb_ref().unwrap(),
                [whole.min(), whole.max()],
                native.base().nurb_ref().unwrap(),
                [whole.min(), whole.max()],
                &circle,
                &work,
            )
            .unwrap(),
            None,
            "the existing coefficient certificate covers finite charts, not a whole turn"
        );
        assert!(!work.is_disabled());
        // The same finite-piece path as the original unchanged seam regression
        // remains responsible for the full curve. The total allowance stays 2M.
        assert_optional_pair(&k, &a, &whole, &a, &whole, 1e-3, true);
    }

    #[test]
    fn real_cancellation_escapes_an_already_declined_optional_pair() {
        use crate::geom::context::ProofWork;
        use crate::kernel::CancelToken;
        use crate::SolidError;
        let a = Curve::from(Line::from_points(
            Point3::ZERO,
            Point3::new(1.0, 0.0, 0.0),
            3,
        ));
        let b = Curve::from(Line::from_points(
            Point3::ZERO,
            Point3::new(1.0, 0.0, 0.0),
            3,
        ));
        for declined in [false, true] {
            let token = CancelToken::with_fuel(3);
            let mut k = Kernel::default();
            k.set_cancel_token(token.clone());
            let work = ProofWork::new(crate::prism::sheet::READ_WORK);
            if declined {
                work.disable();
            }
            token.cancel();
            let error = a
                .proved_together_with_work(
                    &k,
                    &a.natural_interval(),
                    (&b, &b.natural_interval()),
                    1e-4,
                    &[],
                    &work,
                )
                .unwrap_err();
            assert!(matches!(error, SolidError::Cancelled { .. }));
            assert_eq!(
                token.polls(),
                Some(0),
                "observing a real flag spends no geometry fuel"
            );
        }
    }

    #[test]
    fn piece_ball_prep_matches_curve_piece_ball_bit_for_bit() {
        use crate::curve::ellipse::{Ellipse, EllipseOptions};
        use crate::nurbs::math::CPoint;

        // 1. Rational circle (Ellipse): 4 quadratic spans, subdivide 4 levels deep.
        let k = Kernel::default();
        let circle = Curve::from(
            Ellipse::new_circle(
                &k,
                Point3::new(1.5, -2.5, 3.0),
                Vec3::new(3.0, 4.0, 0.0).unitize().unwrap(),
                Vec3::new(-4.0, 3.0, 0.0).unitize().unwrap(),
                Extent1d::from_min_max(0.0, 360.0),
                2.5,
                &EllipseOptions::default(),
            )
            .unwrap(),
        );
        // 2. Cubic polynomial B-spline with multiple spans.
        let cubic = Curve::from(
            BSplineCurve::from_data(
                3,
                3,
                8,
                5,
                &[
                    CPoint::new(0.0, 0.0, 0.0, 1.0),
                    CPoint::new(1.0, 2.0, 0.5, 1.0),
                    CPoint::new(2.0, -1.0, 1.0, 1.0),
                    CPoint::new(3.0, 1.5, -0.5, 1.0),
                    CPoint::new(4.0, 0.0, 0.25, 1.0),
                    CPoint::new(5.0, 2.0, 1.5, 1.0),
                ],
                &[0.0, 0.0, 0.0, 0.0, 0.3, 0.7, 1.0, 1.0, 1.0, 1.0],
            )
            .unwrap(),
        );
        // 3. Bounded Line.
        let line = Curve::from(Line::from_points(
            Point3::new(-1.0, 2.0, 3.0),
            Point3::new(4.0, -5.0, 6.0),
            3,
        ));

        for curve in [&circle, &cubic, &line] {
            let ivl = curve.natural_interval();
            let mut prep = PieceBallPrep::of(curve, ivl.min(), ivl.max())
                .unwrap()
                .expect("prep succeeds");
            let mut stack = prep.initial_pieces();
            assert!(!stack.is_empty());
            let mut checked = 0usize;
            while let Some((x, y, idx)) = stack.pop() {
                let fast = prep.piece_ball(idx, x, y).unwrap();
                let ref_ball = curve.piece_ball(x, y).unwrap();
                match (fast, ref_ball) {
                    (Some((fc, fr)), Some((rc, rr))) => {
                        assert_eq!(fc.x.to_bits(), rc.x.to_bits());
                        assert_eq!(fc.y.to_bits(), rc.y.to_bits());
                        assert_eq!(fc.z.to_bits(), rc.z.to_bits());
                        assert_eq!(fr.to_bits(), rr.to_bits());
                    }
                    (None, None) => {}
                    other => panic!("mismatch on [{x}, {y}]: {other:?}"),
                }
                checked += 1;
                if y - x > 0.125 * (ivl.max() - ivl.min()) {
                    let mid = 0.5 * (x + y);
                    stack.push((mid, y, idx));
                    stack.push((x, mid, idx));
                }
            }
            assert!(checked >= 4);
        }

        // 4. Disconnected C^{-1} spline (full-multiplicity interior knot with jump): both return None.
        let jump = Curve::from(
            BSplineCurve::from_data(
                3,
                1,
                5,
                3,
                &[
                    CPoint::new(0.0, 0.0, 0.0, 1.0),
                    CPoint::new(1.0, 0.0, 0.0, 1.0),
                    CPoint::new(2.0, 1.0, 0.0, 1.0),
                    CPoint::new(3.0, 1.0, 0.0, 1.0),
                ],
                &[0.0, 0.0, 0.5, 0.5, 1.0, 1.0],
            )
            .unwrap(),
        );
        let mut prep = PieceBallPrep::of(&jump, 0.0, 1.0).unwrap().unwrap();
        for (x, y, idx) in prep.initial_pieces() {
            assert_eq!(
                prep.piece_ball(idx, x, y).unwrap(),
                jump.piece_ball(x, y).unwrap()
            );
            assert_eq!(prep.piece_ball(idx, x, y).unwrap(), None);
        }

        // 5. Unloaded span entries stay compact (no inline `Span` array reserved per span).
        assert!(size_of::<SpanState>() <= 16);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
