
    use super::*;
    use crate::math::det;
    use crate::nurbs::knots::Side;
    use crate::nurbs::math::NOW;

    /// Bicubic-by-quadratic surface over a 5 x 4 net with interior knots.
    fn sample() -> Surface {
        let net: Net = (0..5)
            .map(|i| {
                (0..4)
                    .map(|j| {
                        let (x, y) = (f64::from(i), f64::from(j));
                        CPoint::new(x, y, det::sin(x * 0.7 - y * 0.3), NOW)
                    })
                    .collect()
            })
            .collect();
        let u = vec![0.0, 0.0, 0.0, 0.0, 0.4, 1.0, 1.0, 1.0, 1.0];
        let v = vec![0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0];
        Surface::new(net, 3, 2, u, v).unwrap()
    }

    fn max_dist(a: &Surface, b: &Surface) -> f64 {
        let mut d: f64 = 0.0;
        for k in 0..=10 {
            for l in 0..=10 {
                let (u, v) = (f64::from(k) / 10.0, f64::from(l) / 10.0);
                let pa = a.eval(u, v, Side::Left, Side::Left).unwrap();
                let pb = b.eval(u, v, Side::Left, Side::Left).unwrap();
                d = d.max((pa - pb).length());
            }
        }
        d
    }

    #[test]
    fn elevate_then_remove_round_trips() {
        let s = sample();
        let e = elevate_degree(&s, 1, Direction::U).unwrap();
        assert_eq!(e.p(), 4);
        assert_eq!(e.n(), 4 + 2);
        assert_eq!(
            e.u_knots(),
            &[0.0, 0.0, 0.0, 0.0, 0.0, 0.4, 0.4, 1.0, 1.0, 1.0, 1.0, 1.0]
        );
        assert!(max_dist(&s, &e) < 1e-12);

        // An inserted knot is removable again.
        let ins = super::super::p1::insert_knot(&e, 0.7, 2, Direction::U).unwrap();
        let rm = remove_knot_conditional(&ins, 0.7, 3, 1e-9, Direction::U).unwrap();
        assert_eq!(rm.removed, 2);
        assert_eq!(rm.surface.n(), e.n());
        assert!(max_dist(&s, &rm.surface) < 1e-9);

        let ev = elevate_degree(&s, 2, Direction::V).unwrap();
        assert_eq!(ev.q(), 4);
        assert_eq!(ev.m(), 3 + 2 * 2);
        assert!(max_dist(&s, &ev) < 1e-12);
    }

    /// Elevation in either direction keeps the surface when two knots are a few
    /// ulps apart (the curve case: `Curve::elevate_degree`).
    #[test]
    fn elevate_keeps_the_surface_when_knots_are_ulps_apart() {
        let a = 0.5_f64;
        let b = f64::from_bits(a.to_bits() + 3);
        let net: Net = (0..7)
            .map(|i| {
                (0..7)
                    .map(|j| {
                        let (x, y) = (f64::from(i), f64::from(j));
                        CPoint::new(x, y, det::sin(x * 1.3 - y * 0.7), NOW)
                    })
                    .collect()
            })
            .collect();
        let u = vec![0.0, 0.0, 0.0, 0.0, 0.3, a, b, 1.0, 1.0, 1.0, 1.0];
        let s = Surface::new(net, 3, 3, u.clone(), u).unwrap();
        for dir in [Direction::U, Direction::V] {
            for t in 1..=3 {
                let e = elevate_degree(&s, t, dir).unwrap();
                assert!(
                    max_dist(&s, &e) < 1e-12,
                    "{dir:?} by {t}: {}",
                    max_dist(&s, &e)
                );
            }
        }
    }

    #[test]
    fn elevate_errors_and_zero() {
        let s = sample();
        assert_eq!(elevate_degree(&s, 0, Direction::U).unwrap(), s);
        assert!(matches!(
            elevate_degree(&s, 15, Direction::U),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Degree))
        ));
        assert!(matches!(
            elevate_degree(&s, 1, Direction::UV),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::CallFailed))
        ));
    }

    #[test]
    fn remove_conditional_respects_tolerance() {
        let s = sample();
        // 0.4 is a genuine knot of the cubic: not removable at a tight tolerance.
        let rm = remove_knot_conditional(&s, 0.4, 1, 1e-12, Direction::U).unwrap();
        assert_eq!(rm.removed, 0);
        assert_eq!(rm.surface, s);
        // A non-knot parameter has multiplicity 0.
        let rm = remove_knot_conditional(&s, 0.3, 1, 1.0, Direction::V).unwrap();
        assert_eq!(rm.removed, 0);
        assert!(matches!(
            remove_knot_conditional(&s, 0.0, 1, 1.0, Direction::U),
            Err(ref e) if matches!(e.nurbs_failure(), Some(NurbsFailure::Parameter))
        ));
    }

    #[test]
    fn remove_one_knot_bounds() {
        let s = sample();
        let e = super::super::p1::insert_knot(&s, 0.7, 1, Direction::U).unwrap();
        // Knot 0.7 is U[5] of e (multiplicity 1).
        let mr = remove_one_knot(&e, 5, 1, 0, 3, Direction::U, f64::MAX).unwrap();
        assert!((0.0..1e-9).contains(&mr));
        // A genuine knot has a positive error bound.
        let mr = remove_one_knot(&s, 4, 1, 0, 3, Direction::U, f64::MAX).unwrap();
        assert!(mr > 1e-6);
        let mr2 = remove_one_knot(&s, 4, 1, 0, 3, Direction::U, 1e9).unwrap();
        assert_eq!(mr2, 1e9);
        assert!(remove_one_knot(&s, 3, 1, 0, 9, Direction::V, -1.0).is_err());
    }

    #[test]
    fn absurd_degree_is_an_error() {
        // fuzz (nlib.srf_tool_p2 fuzz00301): `2 * max(p, q)` overflowed.
        let s = sample();
        let (u, v) = (s.u_knots().to_vec(), s.v_knots().to_vec());
        let bad = Surface::new(s.cpts(), i64::MAX as usize, s.q(), u, v).unwrap();
        assert!(remove_one_knot(&bad, 4, 1, 0, 1, Direction::U, f64::MAX).is_err());
        assert!(elevate_degree(&bad, 1, Direction::V).is_err());
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
