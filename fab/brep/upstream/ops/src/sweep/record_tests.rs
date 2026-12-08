
    use super::*;
    use solidcore::math::det;
    use solidcore_record::brep::{Curve as Record, Frame};

    fn near(a: [f64; 3], b: [f64; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
    }

    /// The point of a record curve at `t`, by the kernel's evaluator.
    fn record_at(c: &Record, t: f64) -> [f64; 3] {
        let e = solidcore::eval::CurveEval::new(&solidcore_convert::curve(c).unwrap()).unwrap();
        let p = e.point(t).unwrap();
        [p.x, p.y, p.z]
    }

    /// The point of one sweep curve at the fraction `s` of it, through the record's own
    /// kinds (a NURBS as a rational spline, an arc by its angle).
    fn sweep_at(c: &Curve, s: f64) -> [f64; 3] {
        match c {
            Curve::Line { start, end } => [0, 1, 2].map(|i| start[i] + s * (end[i] - start[i])),
            Curve::Arc {
                center,
                axis,
                reference,
                radius,
                start,
                end,
            } => {
                let t = start + s * (end - start);
                let y = [
                    axis[1] * reference[2] - axis[2] * reference[1],
                    axis[2] * reference[0] - axis[0] * reference[2],
                    axis[0] * reference[1] - axis[1] * reference[0],
                ];
                [0, 1, 2]
                    .map(|i| center[i] + radius * (det::cos(t) * reference[i] + det::sin(t) * y[i]))
            }
            Curve::Nurbs { points, knots, .. } => {
                let homogeneous = points
                    .iter()
                    .map(|p| [p[0] * p[3], p[1] * p[3], p[2] * p[3], p[3]])
                    .collect();
                let r = Record::RationalSpline {
                    knots: knots.clone(),
                    homogeneous,
                };
                let (a, b) = (knots[0], knots[knots.len() - 1]);
                record_at(&r, a + s * (b - a))
            }
        }
    }

    /// The pieces' points at fractions of each against the record's at the same parameter
    /// (each piece spanning `spans[i]` of the record's parameter, linearly for lines and
    /// arcs; the NURBS keep the record's parameter).
    fn same(record: &Record, pieces: &[Curve], spans: &[[f64; 2]]) {
        assert_eq!(pieces.len(), spans.len(), "{pieces:?}");
        for (c, [a, b]) in pieces.iter().zip(spans) {
            for i in 0..=8 {
                let s = f64::from(i) / 8.0;
                let (p, q) = (sweep_at(c, s), record_at(record, a + s * (b - a)));
                assert!(near(p, q), "{c:?} at {s}: {p:?} against {q:?}");
            }
        }
    }

    #[test]
    fn a_line_is_its_points_at_the_interval_ends() {
        let r = Record::Line {
            start: [1.0, 2.0, 3.0],
            end: [4.0, 6.0, 3.0],
        };
        let c = Curve::from_record(&r, [-1.0, 2.0]).unwrap();
        same(&r, &c, &[[-1.0, 2.0]]);
    }

    #[test]
    fn a_polyline_is_a_line_a_segment_cut_to_the_interval() {
        let r = Record::Polyline {
            points: vec![[0.0; 3], [5.0, 0.0, 0.0], [5.0, 5.0, 0.0], [0.0, 5.0, 2.0]],
        };
        let c = Curve::from_record(&r, [0.5, 2.25]).unwrap();
        same(&r, &c, &[[0.5, 1.0], [1.0, 2.0], [2.0, 2.25]]);
        // past either end of its range [0, 3]: refused, not cut short
        assert_eq!(Curve::from_record(&r, [-0.5, 1.0]), Err(Error::Argument));
        assert_eq!(Curve::from_record(&r, [2.0, 3.5]), Err(Error::Argument));
        // its whole range
        let c = Curve::from_record(&r, [0.0, 3.0]).unwrap();
        same(&r, &c, &[[0.0, 1.0], [1.0, 2.0], [2.0, 3.0]]);
    }

    #[test]
    fn a_circle_becomes_an_arc() {
        let r = Record::Circle {
            frame: Frame {
                origin: [1.0, 2.0, 3.0],
                x_axis: [0.0, 1.0, 0.0],
                y_axis: [0.0, 0.0, 1.0],
            },
            radius: 4.0,
        };
        let c = Curve::from_record(&r, [0.5, 2.5]).unwrap();
        assert!(matches!(c[..], [Curve::Arc { .. }]), "{c:?}");
        same(&r, &c, &[[0.5, 2.5]]);
        // past a full turn: no arc
        assert_eq!(Curve::from_record(&r, [0.0, 7.0]), Err(Error::Argument));
    }

    #[test]
    fn splines_and_ellipses_are_their_nets_cut_to_the_interval() {
        let spline = Record::Spline {
            knots: vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0],
            points: vec![[0.0; 3], [2.0, 3.0, 0.0], [5.0, -1.0, 1.0], [8.0, 2.0, 0.0]],
        };
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let quarter = Record::RationalSpline {
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            homogeneous: vec![
                [10.0, 0.0, 0.0, 1.0],
                [10.0 * w, 10.0 * w, 0.0, w],
                [0.0, 10.0, 0.0, 1.0],
            ],
        };
        for (r, interval) in [
            (&spline, [0.0, 1.0]),
            (&spline, [0.2, 0.7]),
            (&quarter, [0.1, 0.9]),
        ] {
            let c = Curve::from_record(r, interval).unwrap();
            assert!(matches!(c[..], [Curve::Nurbs { .. }]), "{c:?}");
            // the cut net keeps the record's parameter
            let Curve::Nurbs { knots, .. } = &c[0] else {
                unreachable!()
            };
            assert!(
                (knots[0] - interval[0]).abs() < 1e-12
                    && (knots[knots.len() - 1] - interval[1]).abs() < 1e-12
            );
            same(r, &c, &[interval]);
        }
        let ellipse = Record::Ellipse {
            frame: Frame {
                origin: [0.0; 3],
                x_axis: [1.0, 0.0, 0.0],
                y_axis: [0.0, 1.0, 0.0],
            },
            radii: [6.0, 3.0],
        };
        let c = Curve::from_record(&ellipse, [0.3, 2.0]).unwrap();
        assert!(matches!(c[..], [Curve::Nurbs { .. }]), "{c:?}");
        // on the ellipse, from its point at 0.3 to its point at 2.0
        let on =
            |p: [f64; 3]| (det::powi(p[0] / 6.0, 2) + det::powi(p[1] / 3.0, 2) - 1.0).abs() < 1e-9;
        for i in 0..=8 {
            assert!(on(sweep_at(&c[0], f64::from(i) / 8.0)));
        }
        assert!(near(sweep_at(&c[0], 0.0), record_at(&ellipse, 0.3)));
        assert!(near(sweep_at(&c[0], 1.0), record_at(&ellipse, 2.0)));
    }

    #[test]
    fn bad_intervals_and_traced_curves_are_refused() {
        let r = Record::Line {
            start: [0.0; 3],
            end: [1.0, 0.0, 0.0],
        };
        assert_eq!(Curve::from_record(&r, [1.0, 1.0]), Err(Error::Argument));
        assert_eq!(
            Curve::from_record(&r, [0.0, f64::NAN]),
            Err(Error::Argument)
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
