
    use super::drop_unsupported_knots;

    /// The curve at `t`, by the basis recurrence on the span that holds `t`.
    fn at(degree: usize, knots: &[f64], points: &[f64], t: f64) -> f64 {
        let span = crate::find_span(knots, degree, points.len(), t).unwrap();
        let mut d: Vec<f64> = (0..=degree).map(|j| points[span - degree + j]).collect();
        for r in 1..=degree {
            for j in (r..=degree).rev() {
                let (lo, hi) = (knots[span - degree + j], knots[span + 1 + j - r]);
                let a = (t - lo) / (hi - lo);
                d[j] = (1.0 - a) * d[j - 1] + a * d[j];
            }
        }
        d[degree]
    }

    #[test]
    fn a_run_past_degree_plus_one_goes_and_the_curve_stays() {
        let cases: [(usize, Vec<f64>); 5] = [
            // At the start, inside and at the end.
            (1, vec![0., 0., 0., 1., 2., 2.]),
            (1, vec![0., 0., 1., 1., 1., 2., 2.]),
            (1, vec![0., 0., 1., 2., 2., 2.]),
            (3, vec![0., 0., 0., 0., 0., 1., 2., 2., 2., 2., 2., 2.]),
            (3, vec![0., 0., 0., 0., 1., 1., 1., 1., 1., 2., 2., 2., 2.]),
        ];
        for (degree, knots) in cases {
            let points: Vec<f64> = (0..knots.len() - degree - 1)
                .map(|i| (i * i) as f64 - 3.0 * i as f64)
                .collect();
            let (mut k, mut p) = (knots.clone(), points.clone());
            assert!(drop_unsupported_knots(degree, &mut k, &mut p), "{knots:?}");
            assert_eq!(k.len(), p.len() + degree + 1);
            assert!((0..p.len()).all(|i| k[i] < k[i + degree + 1]), "{k:?}");
            for s in 0..=64 {
                let t = f64::from(s) / 32.0;
                let (was, now) = (at(degree, &knots, &points, t), at(degree, &k, &p, t));
                assert!((was - now).abs() <= 1e-12, "{knots:?} at {t}: {was} {now}");
            }
        }
    }

    #[test]
    fn a_vector_within_degree_plus_one_is_untouched() {
        let (mut knots, mut points) = (vec![0., 0., 1., 1., 2., 2.], vec![1, 2, 3, 4]);
        assert!(!drop_unsupported_knots(1, &mut knots, &mut points));
        assert_eq!((knots.len(), points.len()), (6, 4));
    }

    #[test]
    fn insert_knot_rejects_domain_rounding_slack_outside_domain() {
        let p = 2;
        let ctrl3 = [
            [0.0, 0.0, 0.0, 1.0],
            [1.0, 2.0, 0.0, 1.0],
            [2.0, 0.0, 0.0, 1.0],
        ];
        let ctrl5 = [
            [0.0, 0.0, 0.0, 1.0],
            [1.0, 1.0, 0.0, 1.0],
            [2.0, 0.0, 0.0, 1.0],
            [3.0, 1.0, 0.0, 1.0],
            [4.0, 0.0, 0.0, 1.0],
        ];
        let cases: &[(&[f64], &[[f64; 4]])] = &[
            (&[0.0, 0.0, 0.0, 1.0, 1.0, 1.0], &ctrl3),
            (&[-1.0, 0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &ctrl5),
        ];
        for &(knots, ctrl) in cases {
            let n = ctrl.len();
            let (lo, hi) = (knots[p], knots[n]);
            let slack = lo.abs().max(hi.abs()).max(1.0) * f64::EPSILON;
            for u in [lo - slack, lo - 4.0 * slack, hi + slack, hi + 4.0 * slack] {
                assert!(crate::find_span(knots, p, n, u).is_some());
                assert_eq!(
                    super::insert_knot(p, knots, ctrl, u),
                    Err(super::SegmentError::Knot(u))
                );
                assert!(super::insert_guide_knot(p, knots, ctrl, u).is_err());
                assert_eq!(
                    super::insert_knot_with(p, knots, ctrl, u, super::guide_factors),
                    Err(super::SegmentError::Knot(u))
                );
            }
            for u in [lo, hi] {
                let (nk, nq) = super::insert_knot(p, knots, ctrl, u).unwrap();
                assert!(
                    nk.windows(2).all(|w| w[0] <= w[1]),
                    "non-monotonic knots: {nk:?}"
                );
                assert_eq!(nq.len(), n + 1);
                let (gk, gq) = super::insert_guide_knot(p, knots, ctrl, u).unwrap();
                assert!(
                    gk.windows(2).all(|w| w[0] <= w[1]),
                    "non-monotonic guide knots: {gk:?}"
                );
                assert_eq!(gq.len(), n + 1);
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
