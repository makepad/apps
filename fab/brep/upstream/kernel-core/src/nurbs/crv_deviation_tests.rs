
    use super::*;
    use crate::math::det;
    use crate::nurbs::knots::clamped_uniform;

    fn spline(points: &[[f64; 3]], degree: usize) -> Curve {
        let pw = points
            .iter()
            .map(|&[x, y, z]| CPoint::from_point(Vec3::new(x, y, z)))
            .collect();
        Curve::new(pw, degree, clamped_uniform(points.len(), degree).unwrap()).unwrap()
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
    fn a_curve_is_no_distance_from_itself_or_its_refinements() {
        let c = spline(&WAVE, 3);
        let d = certified_distance(&c, &c).unwrap();
        assert!(d < 1e-12, "{d}");
        let more = c.insert_knot(0.3, 2).unwrap();
        let higher = c.elevate_degree(2).unwrap();
        for other in [&more, &higher] {
            let d = certified_distance(&c, other).unwrap();
            assert!(d < 1e-12, "{d}");
            let d = certified_distance(other, &c).unwrap();
            assert!(d < 1e-12, "{d}");
        }
    }

    #[test]
    fn a_moved_control_point_is_bounded_by_its_move_and_not_less_than_the_curves_gap() {
        let c = spline(&WAVE, 3);
        let mut moved = WAVE;
        moved[2][2] += 1.0;
        let m = spline(&moved, 3);
        let d = certified_distance(&c, &m).unwrap();
        // the gap is the moved point's basis function times 1: at most 1, and the bound
        // holds every sampled gap
        assert!(d <= 1.0 + 1e-12, "{d}");
        for i in 0..=200 {
            let t = f64::from(i) / 200.0;
            let (p, r) = (
                c.eval(t, Side::Left).unwrap(),
                m.eval(t, Side::Left).unwrap(),
            );
            let gap2 = det::powi(p.x - r.x, 2) + det::powi(p.y - r.y, 2) + det::powi(p.z - r.z, 2);
            assert!(gap2 <= d * d, "at {t}: {gap2} past {d}²");
        }
    }

    #[test]
    fn curves_of_other_degrees_and_knots_are_compared_on_common_pieces() {
        // a line from 0 to 5 along x at speed 5, as a polyline of six points (knots at
        // fifths) and as one segment, and that segment raised to a cubic
        let polyline = spline(&[0.0, 1.0, 2.0, 3.0, 4.0, 5.0].map(|x| [x, 0.0, 0.0]), 1);
        let line = spline(&[[0.0, 0.0, 0.0], [5.0, 0.0, 0.0]], 1);
        let d = certified_distance(&polyline, &line).unwrap();
        assert!(d < 1e-12, "{d}");
        let cubic = line.elevate_degree(2).unwrap();
        let d = certified_distance(&polyline, &cubic).unwrap();
        assert!(d < 1e-12, "{d}");
        // moved off the line by 2 in y at its middle: at least the gap there
        let bent = spline(&[[0.0, 0.0, 0.0], [2.5, 4.0, 0.0], [5.0, 0.0, 0.0]], 2);
        let d = certified_distance(&polyline, &bent).unwrap();
        assert!(d >= 2.0, "{d}");
    }

    #[test]
    fn a_periodic_curves_ends_are_read_through_the_general_basis() {
        // the periodic uniform cubic on a square's corners (polygon wrapped, knots unclamped)
        // starts and ends at (P0 + 4 P1 + P2) / 6; the NLib eval would answer P0 and P2
        let square = [
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [10.0, 10.0, 0.0],
            [0.0, 10.0, 0.0],
        ];
        let pw = square
            .iter()
            .chain(&square[..3])
            .map(|&[x, y, z]| CPoint::from_point(Vec3::new(x, y, z)))
            .collect();
        let knots = crate::nurbs::knots::periodic_uniform(4, 3).unwrap();
        let closed = Curve::new(pw, 3, knots).unwrap();
        let start = Vec3::new(50.0 / 6.0, 10.0 / 6.0, 0.0);
        let d = interpolation_bound(&closed, &[0.0, 1.0], &[start, start]).unwrap();
        assert!(d < 1e-12, "{d}");
    }

    #[test]
    fn an_interpolants_bound_holds_its_misses_and_counts_them() {
        let c = spline(&WAVE, 3);
        let params = [0.0, 0.25, 0.5, 1.0];
        let on: Vec<Vec3> = params
            .iter()
            .map(|&u| c.eval(u, Side::Left).unwrap())
            .collect();
        let d = interpolation_bound(&c, &params, &on).unwrap();
        assert!(d < 1e-12, "{d}");
        let mut off = on.clone();
        off[2].z += 0.5;
        let d = interpolation_bound(&c, &params, &off).unwrap();
        assert!((0.5..0.5 + 1e-12).contains(&d), "{d}");
        assert!(interpolation_bound(&c, &params[..3], &on).is_err());
    }

    #[test]
    fn numbers_not_finite_are_refused_not_dropped() {
        let c = spline(&WAVE, 3);
        let params = [0.0, 0.5, 1.0];
        let mut on: Vec<Vec3> = params
            .iter()
            .map(|&u| c.eval(u, Side::Left).unwrap())
            .collect();
        assert!(matches!(
            interpolation_bound(&c, &[0.0, f64::NAN, 1.0], &on),
            Err(SolidError::InvalidInput { .. })
        ));
        on[1].y = f64::NAN;
        assert!(matches!(
            interpolation_bound(&c, &params, &on),
            Err(SolidError::InvalidInput { .. })
        ));
        let mut bad = WAVE;
        bad[2][0] = f64::NAN;
        let nan = spline(&bad, 3);
        assert!(matches!(
            certified_distance(&c, &nan),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            interpolation_bound(&nan, &params, &on[..]),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    /// Finite curves too far apart for the bound: each difference of control points is
    /// finite, its length is not.
    #[test]
    fn curves_too_far_apart_for_the_bound_overflow_by_name() {
        use crate::error::query::QueryFailure;
        let a = spline(&[[8e307, 8e307, 0.0], [8e307, 8e307, 1.0]], 1);
        let b = spline(&[[-8e307, -8e307, 0.0], [-8e307, -8e307, 1.0]], 1);
        for e in [
            certified_distance(&a, &b).unwrap_err(),
            certified_hausdorff(&a, [0.0, 1.0], &b, [0.0, 1.0]).unwrap_err(),
        ] {
            assert_eq!(
                e.query_failure(),
                Some(&QueryFailure::BoundOverflows),
                "{e}"
            );
            assert_eq!(e.sm_status(), Some(crate::error::SM_ERR));
            assert!(!e.is_defect());
        }
    }

    #[test]
    fn an_extreme_degree_is_refused_not_overflowed() {
        let c = spline(&WAVE, 3);
        let pw = WAVE
            .iter()
            .map(|&[x, y, z]| CPoint::from_point(Vec3::new(x, y, z)))
            .collect();
        let wild = Curve::new(pw, usize::MAX, clamped_uniform(6, 3).unwrap()).unwrap();
        assert!(matches!(
            certified_distance(&c, &wild),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            certified_distance(&wild, &c),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            interpolation_bound(&wild, &[0.0], &[Vec3::new(0.0, 0.0, 0.0)]),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    #[test]
    fn a_gap_near_the_bottom_of_the_floating_range_is_not_lost_to_underflow() {
        // a line of length 1e-200 and points 1e-200 off it: squaring 1e-200 underflows to 0
        let line = spline(&[[0.0, 0.0, 0.0], [1e-200, 0.0, 0.0]], 1);
        let off = Vec3::new(0.0, 1e-200, 0.0);
        let d = interpolation_bound(&line, &[0.0], &[off]).unwrap();
        assert!(d >= 1e-200, "{d}");
        let beside = spline(&[[0.0, 1e-200, 0.0], [1e-200, 1e-200, 0.0]], 1);
        let d = certified_distance(&line, &beside).unwrap();
        assert!(d >= 1e-200, "{d}");
        assert!(d <= 1.0001e-200, "{d}");
    }

    #[test]
    fn the_bound_follows_the_curves_size_not_their_place() {
        // the wave a thousand kilometres along x, against itself and its refinement: the
        // rounding counted is the wave's, not 1e9's
        let far: Vec<[f64; 3]> = WAVE.iter().map(|&[x, y, z]| [x + 1e9, y, z]).collect();
        let c = spline(&far, 3);
        let d = certified_distance(&c, &c).unwrap();
        assert!(d < 1e-9, "{d}");
        let higher = c.elevate_degree(1).unwrap();
        let d = certified_distance(&c, &higher).unwrap();
        // the raise itself rounds at 1e9 (u 1e9 is about 1e-7): the bound holds that, no more
        assert!(d < 1e-5, "{d}");
    }

    /// The proof's path, sampled: with the arguments in either order, each curve's point at
    /// `t` is within the bound of the other curve's point at `t` held to the other's interval.
    /// Returns the larger of the two bounds.
    fn held_both_ways(a: &Curve, ia: [f64; 2], b: &Curve, ib: [f64; 2]) -> f64 {
        let bounds = [
            certified_hausdorff(a, ia, b, ib).unwrap(),
            certified_hausdorff(b, ib, a, ia).unwrap(),
        ];
        for d in bounds {
            for (x, ix, y, iy) in [(a, ia, b, ib), (b, ib, a, ia)] {
                for i in 0..=400 {
                    let t = ix[0] + (ix[1] - ix[0]) * f64::from(i) / 400.0;
                    let p = x.eval(t, Side::Left).unwrap();
                    let r = y.eval(t.clamp(iy[0], iy[1]), Side::Left).unwrap();
                    assert!(p.distance(r) <= d, "at {t}: {} past {d}", p.distance(r));
                }
            }
        }
        bounds[0].max(bounds[1])
    }

    /// Over intervals that differ, a piece past the common interval is bounded from the
    /// curve's point at the common end, at either end and for either argument. The wave
    /// against itself on a domain ending a few bits short is within rounding; over halves of
    /// its domain against the whole, the bound holds every sampled point and is at least the
    /// far end's distance. A curve that runs off and comes back near the common end is
    /// bounded by how far it runs, not by its end. A quadratic against its cubic elevation
    /// compares raised pieces. Intervals that do not overlap, are reversed or not finite, or
    /// reach past the domain, are refused.
    #[test]
    fn intervals_that_differ_are_bounded_through_the_common_ends() {
        let c = spline(&WAVE, 3);
        let mut knots = c.knots().to_vec();
        let short = 1.0 - 4.0 * f64::EPSILON;
        for k in knots.iter_mut().filter(|k| **k == 1.0) {
            *k = short;
        }
        let rounded = Curve::new(c.cpts().to_vec(), 3, knots).unwrap();
        let d = held_both_ways(&c, [0.0, 1.0], &rounded, [0.0, short]);
        assert!(d < 1e-12, "{d}");
        let at = |t: f64| c.eval(t, Side::Left).unwrap();
        for (part, far, common) in [([0.0, 0.5], 1.0, 0.5), ([0.5, 1.0], 0.0, 0.5)] {
            let d = held_both_ways(&c, [0.0, 1.0], &c, part);
            assert!(d >= at(far).distance(at(common)), "{d}");
        }
        // a polyline through its points at quarters: past the middle out to x = 6 and back to
        // 0.1, its far end 0.1 from its middle
        let back = spline(
            &[
                [-2.0, 0.0, 0.0],
                [-1.0, 0.0, 0.0],
                [0.0, 0.0, 0.0],
                [6.0, 0.0, 0.0],
                [0.1, 0.0, 0.0],
            ],
            1,
        );
        let ends = back
            .eval(1.0, Side::Left)
            .unwrap()
            .distance(back.eval(0.5, Side::Left).unwrap());
        let d = held_both_ways(&back, [0.0, 1.0], &back, [0.0, 0.5]);
        assert!(d > 2.0 * ends, "{d} against the ends' {ends}");
        let quadratic = spline(&WAVE, 2);
        let cubic = quadratic.elevate_degree(1).unwrap();
        let d = held_both_ways(&quadratic, [0.0, 1.0], &cubic, [0.0, 1.0]);
        assert!(d < 1e-12, "{d}");
        held_both_ways(&quadratic, [0.0, 1.0], &cubic, [0.25, 0.75]);
        for (ia, ib) in [
            ([0.0, 0.5], [0.5, 1.0]),
            ([0.0, 1.0], [0.5, 1.5]),
            ([0.6, 0.4], [0.0, 1.0]),
            ([0.0, f64::NAN], [0.0, 1.0]),
        ] {
            assert!(matches!(
                certified_hausdorff(&c, ia, &c, ib),
                Err(SolidError::InvalidInput { .. })
            ));
        }
    }

    #[test]
    fn rational_or_other_domains_are_refused() {
        let c = spline(&WAVE, 3);
        let mut other = c.clone();
        other
            .reparam_to_interval(crate::nurbs::geom::Interval { ul: 0.0, ur: 2.0 })
            .unwrap();
        assert!(matches!(
            certified_distance(&c, &other),
            Err(SolidError::InvalidInput { .. })
        ));
        let mut rational = c.clone();
        rational.non_rat_to_rat();
        assert!(matches!(
            certified_distance(&c, &rational),
            Err(SolidError::InvalidInput { .. })
        ));
    }

    /// A line in two pieces that do not meet, x 0 to 4 and 6 to 10, joined at a knot of
    /// multiplicity above the degree: its outer ends are the segment's and every control point
    /// lies on it, but the segment's middle (5, 0, 0) is 1 from the curve. Both bounds that
    /// compare only the outer ends of the pieces refuse it; a 2D rational curve is refused
    /// before its weights are divided out, which would hide the 2D marker.
    #[test]
    fn a_curve_in_pieces_that_do_not_meet_or_a_2d_rational_one_is_refused() {
        let pw = [0.0, 4.0, 6.0, 10.0]
            .iter()
            .map(|&x| CPoint::from_point(Vec3::new(x, 0.0, 0.0)))
            .collect();
        let broken = Curve::new(pw, 1, vec![0.0, 0.0, 0.5, 0.5, 1.0, 1.0]).unwrap();
        let seg = [Vec3::new(0.0, 0.0, 0.0), Vec3::new(10.0, 0.0, 0.0)];
        let e = certified_segment_hausdorff(seg, 0.0, &broken, [0.0, 1.0]).unwrap_err();
        assert!(matches!(e, SolidError::InvalidInput { .. }), "{e}");
        let line = spline(&[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0]], 1);
        let e = certified_chain_hausdorff(&line, [0.0, 1.0], &broken, [0.0, 1.0]).unwrap_err();
        assert!(matches!(e, SolidError::InvalidInput { .. }), "{e}");
        // the same line in one piece is within rounding of the segment
        let whole = spline(&[[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [10.0, 0.0, 0.0]], 1);
        let d = certified_segment_hausdorff(seg, 0.0, &whole, [0.0, 1.0]).unwrap();
        assert!(d < 1e-12, "{d}");
        let flat = WAVE
            .iter()
            .map(|&[x, y, _]| CPoint::new(2.0 * x, 2.0 * y, NOZ, 2.0))
            .collect();
        let flat = Curve::new(flat, 3, clamped_uniform(6, 3).unwrap()).unwrap();
        let e = unweighted(&flat).unwrap_err();
        assert!(matches!(e, SolidError::InvalidInput { .. }), "{e}");
    }

    /// `WAVE` with the weights `w`, each point `(w x, w y, w z, w)`.
    fn weighted(w: [f64; 6]) -> Curve {
        let pw = WAVE
            .iter()
            .zip(w)
            .map(|(&[x, y, z], w)| CPoint::new(w * x, w * y, w * z, w))
            .collect();
        Curve::new(pw, 3, clamped_uniform(6, 3).unwrap()).unwrap()
    }

    /// A rational curve is within `unweighted`'s bound of its non-rational twin at every
    /// parameter, whether its weights are a hair off equal (a STEP straight edge written as a
    /// rational spline) or far apart; a non-rational curve is its own twin at no distance,
    /// and a weight not positive has no twin.
    #[test]
    fn a_rational_curve_is_within_its_bound_of_its_unweighted_twin() {
        let c = spline(&WAVE, 3);
        let (same, d) = unweighted(&c).unwrap();
        assert_eq!((same, d), (c, 0.0));
        let hair = 1.0 - 3e-11;
        for w in [
            [1.0, hair, hair, 1.0, hair, 1.0],
            [1.0, 1.3, 0.7, 2.0, 1.0, 0.9],
        ] {
            let r = weighted(w);
            let (plain, d) = unweighted(&r).unwrap();
            assert!(plain.cpts().iter().all(|p| p.w == NOW));
            let mut largest = 0.0_f64;
            for i in 0..=400 {
                let t = f64::from(i) / 400.0;
                let (p, q) = (
                    r.eval(t, Side::Left).unwrap(),
                    plain.eval(t, Side::Left).unwrap(),
                );
                let gap = p.distance(q);
                assert!(gap <= d, "at {t}: {gap} > {d}");
                largest = largest.max(gap);
            }
            // a hair's spread of the weights gives a hair's bound
            assert!(w[1] != hair || d < 1e-9, "{d} for a largest gap {largest}");
        }
        assert!(d_of(&weighted([1.0, 1.0, 0.0, 1.0, 1.0, 1.0])).is_err());
        assert!(d_of(&weighted([1.0, 1.0, -1.0, 1.0, 1.0, 1.0])).is_err());
    }

    /// Two edges along one curve written over unrelated parameter ranges, one lifted by `h`
    /// off the other's plane (their Hausdorff distance is `h`): the pairing of equal parameters
    /// has no bound for them, the chain's is `h` and a little bend, either way round and with
    /// one reversed. An edge running along half the other is as far as the other's far end;
    /// numbers not finite and intervals outside the domain are refused.
    #[test]
    fn edges_along_one_curve_over_unrelated_ranges_are_bounded_by_their_gap() {
        let h = 1e-4;
        let bow = [
            [0.0, 0.0, 0.0],
            [1.0, 0.3, 0.0],
            [2.0, 0.3, 0.0],
            [3.0, 0.0, 0.0],
        ];
        let a = spline(&bow, 3);
        let over = |points: &[[f64; 3]], lo: f64, hi: f64| {
            let pw = points
                .iter()
                .map(|&[x, y, z]| CPoint::from_point(Vec3::new(x, y, z + h)))
                .collect();
            let knots = [lo, lo, lo, lo, hi, hi, hi, hi].to_vec();
            Curve::new(pw, 3, knots).unwrap()
        };
        let b = over(&bow, 2.656, 2.957);
        let mut back = bow;
        back.reverse();
        let r = over(&back, 2.656, 2.957);
        let (ia, ib) = ([0.0, 1.0], [2.656, 2.957]);
        assert!(certified_hausdorff(&a, ia, &b, ib).is_err());
        for (x, ix, y, iy) in [
            (&a, ia, &b, ib),
            (&b, ib, &a, ia),
            (&a, ia, &r, ib),
            (&r, ib, &a, ia),
        ] {
            let d = certified_chain_hausdorff(x, ix, y, iy).unwrap();
            assert!((h..=1.05 * h).contains(&d), "{d}");
        }
        // `b` over its first half ends at (1.5, 0.225, h): `a`'s end is 1.5 and more from it,
        // so a bound, if any (`a`'s far points project past `b`'s end: none), is no less
        let half = certified_chain_hausdorff(&a, ia, &b, [2.656, 2.8065]);
        assert!(half.as_ref().map_or(true, |&d| d >= 1.5), "{half:?}");
        for bad in [[f64::NAN, 1.0], [0.0, 2.0], [0.5, 0.5], [1.0, 0.0]] {
            assert!(certified_chain_hausdorff(&a, bad, &b, ib).is_err());
        }
    }

    fn d_of(c: &Curve) -> Result<f64> {
        unweighted(c).map(|(_, d)| d)
    }

    /// The pairs of curves the tests above compare, and pairs of other degrees and knots on
    /// one domain.
    fn pairs() -> Vec<(Curve, Curve)> {
        let c = spline(&WAVE, 3);
        let mut moved = WAVE;
        moved[2][2] += 1.0;
        let far: Vec<[f64; 3]> = WAVE.iter().map(|&[x, y, z]| [x + 1e9, y, z]).collect();
        let far = spline(&far, 3);
        let polyline = spline(&[0.0, 1.0, 2.0, 3.0, 4.0, 5.0].map(|x| [x, 0.0, 0.0]), 1);
        let line = spline(&[[0.0, 0.0, 0.0], [5.0, 0.0, 0.0]], 1);
        let bent = spline(&[[0.0, 0.0, 0.0], [2.5, 4.0, 0.0], [5.0, 0.0, 0.0]], 2);
        let tiny = spline(&[[0.0, 0.0, 0.0], [1e-200, 0.0, 0.0]], 1);
        let beside = spline(&[[0.0, 1e-200, 0.0], [1e-200, 1e-200, 0.0]], 1);
        let quadratic = spline(&WAVE, 2);
        // the wave's points on knots that are not the uniform ones
        let uneven = Curve::new(
            c.cpts().to_vec(),
            3,
            vec![0.0, 0.0, 0.0, 0.0, 0.1, 0.75, 1.0, 1.0, 1.0, 1.0],
        )
        .unwrap();
        let more = c.insert_knot(0.3, 2).unwrap();
        let higher = c.elevate_degree(2).unwrap();
        vec![
            (c.clone(), c.clone()),
            (c.clone(), more.clone()),
            (more, c.clone()),
            (c.clone(), higher.clone()),
            (higher, c.clone()),
            (c.clone(), spline(&moved, 3)),
            (polyline.clone(), line.clone()),
            (polyline.clone(), line.elevate_degree(2).unwrap()),
            (polyline.clone(), bent.clone()),
            (bent, polyline),
            (far.clone(), far.elevate_degree(1).unwrap()),
            (tiny, beside),
            (quadratic.clone(), quadratic.elevate_degree(1).unwrap()),
            (c.clone(), quadratic.clone()),
            (quadratic, uneven.clone()),
            (c, uneven.clone()),
            (spline(&WAVE[..4], 1), uneven),
        ]
    }

    /// The whole curves' bound formed as it was formed before the spans: one largest
    /// difference over every pair of pieces, then one bound from it.
    fn bound_of_the_largest_gap(a: &Curve, b: &Curve) -> f64 {
        let (a, b) = in_own_frame(a, b, OP).unwrap();
        let q = a.degree().max(b.degree());
        let size = largest_coordinate(&a).max(largest_coordinate(&b));
        let moved = gamma(2) * size;
        let (pa, ea) = pieces(&a, &b, &[], q, size, OP).unwrap();
        let (pb, eb) = pieces(&b, &a, &[], q, size, OP).unwrap();
        let (ea, eb) = (ea + moved, eb + moved);
        let mut largest = 0.0_f64;
        for (x, y) in pa.iter().zip(&pb) {
            for (p, r) in x.cpts().iter().zip(y.cpts()) {
                largest = largest.max(norm_up(p.x - r.x, p.y - r.y, p.z - r.z).unwrap());
            }
        }
        (largest + 2.0 * (ea + eb)) * (1.0 + gamma(2))
    }

    /// The largest span bound is the whole curves' bound to the bit, by both routes: the one
    /// `certified_distance` takes now, and the largest difference first, as it was formed
    /// before. Rounding is monotone, so the span of the largest difference has the largest
    /// bound, and it is formed by the same operations on the same numbers.
    #[test]
    fn the_largest_span_bound_is_the_certified_distance_bit_for_bit() {
        for (a, b) in pairs() {
            let whole = certified_distance(&a, &b).unwrap();
            let spans = certified_distance_by_span(&a, &b).unwrap();
            let largest = spans
                .iter()
                .map(|s| s.bound)
                .fold(f64::NEG_INFINITY, f64::max);
            assert_eq!(
                largest.to_bits(),
                whole.to_bits(),
                "{largest} against {whole}"
            );
            let before = bound_of_the_largest_gap(&a, &b);
            assert_eq!(
                whole.to_bits(),
                before.to_bits(),
                "{whole} against {before}"
            );
        }
    }

    /// The spans are the spans of the union of the two curves' breakpoints, in order, each
    /// once: they start at the domain's start, end at its end and chain without a gap.
    #[test]
    fn the_spans_are_the_union_of_the_breakpoints_in_order() {
        for (a, b) in pairs() {
            let spans = certified_distance_by_span(&a, &b).unwrap();
            let mut breaks: Vec<f64> = a.knots().iter().chain(b.knots()).copied().collect();
            breaks.sort_by(f64::total_cmp);
            breaks.dedup();
            assert_eq!(spans.len(), breaks.len() - 1);
            for (s, w) in spans.iter().zip(breaks.windows(2)) {
                assert_eq!((s.from, s.to), (w[0], w[1]));
            }
            assert_eq!(spans[0].from, a.knots()[0]);
            assert_eq!(spans[spans.len() - 1].to, a.knots()[a.knots().len() - 1]);
            for w in spans.windows(2) {
                assert_eq!(w[0].to, w[1].from);
                assert!(w[0].from < w[0].to);
            }
        }
    }

    /// `|a(t) - b(t)|` as computed at `t` (each point by the general basis, as
    /// `interpolation_bound` evaluates), and what the two evaluations and the distance may
    /// round past the curves' own difference: each coordinate of a point carries
    /// `γ_(12 q + 4)` of the nets' largest coordinate `M` (module docs), so each point moves by
    /// at most twice that and the two by four times.
    fn sampled_gap(a: &Curve, b: &Curve, t: f64) -> (f64, f64) {
        let pa = a.derivs(t, Side::Left, 0).unwrap()[0];
        let pb = b.derivs(t, Side::Left, 0).unwrap()[0];
        let q = a.degree().max(b.degree());
        let size = largest_coordinate(a).max(largest_coordinate(b));
        (pa.distance(pb), 4.0 * gamma(12 * q + 4) * size)
    }

    /// Whether a sampled gap is within a bound: the computed distance (squares, a sum and a
    /// root) rounds by `γ_4` and the sum and product here by two more roundings, so the bound
    /// plus the evaluations' slack, grown by `γ_8`, holds it.
    fn held(gap: f64, slack: f64, bound: f64) -> bool {
        gap <= (bound + slack) * (1.0 + gamma(8))
    }

    #[test]
    fn each_span_bound_holds_the_gaps_sampled_in_its_span() {
        for (a, b) in pairs() {
            for s in certified_distance_by_span(&a, &b).unwrap() {
                for i in 0..=16 {
                    // held inside the span: the sum may round past its end
                    let t = (s.from + (s.to - s.from) * f64::from(i) / 16.0).clamp(s.from, s.to);
                    let (gap, slack) = sampled_gap(&a, &b, t);
                    assert!(
                        held(gap, slack, s.bound),
                        "at {t} in [{}, {}]: {gap} past {}",
                        s.from,
                        s.to,
                        s.bound
                    );
                }
            }
        }
    }

    /// The pair of `a_gap_near_the_bottom_of_the_floating_range_is_not_lost_to_underflow`,
    /// span by span: the curves are 1e-200 apart at every parameter. The square of that
    /// underflows, so a distance sampled with squares reads 0 and holds under any bound; the
    /// span's bound itself still has to enclose the gap, and not by much.
    #[test]
    fn a_span_bound_near_the_bottom_of_the_floating_range_is_not_lost_to_underflow() {
        let tiny = spline(&[[0.0, 0.0, 0.0], [1e-200, 0.0, 0.0]], 1);
        let beside = spline(&[[0.0, 1e-200, 0.0], [1e-200, 1e-200, 0.0]], 1);
        let spans = certified_distance_by_span(&tiny, &beside).unwrap();
        assert_eq!(spans.len(), 1);
        assert!(spans[0].bound >= 1e-200, "{}", spans[0].bound);
        assert!(spans[0].bound <= 1.0001e-200, "{}", spans[0].bound);
    }

    /// No bound is below the floor of the first curve, for the whole curves and for every
    /// span. A curve of one span against itself has the floor as its bound, to the bit: no
    /// knot is inserted, nothing is raised and no control point differs, so the bound is the
    /// rounding terms alone, formed as the floor forms them. The floor follows the curve's
    /// size in its own frame, not its place.
    #[test]
    fn no_bound_is_below_the_floor_of_the_first_curve() {
        for (a, b) in pairs() {
            let floor = certified_distance_floor(&a).unwrap();
            assert!(floor >= 0.0 && floor.is_finite(), "{floor}");
            for s in certified_distance_by_span(&a, &b).unwrap() {
                assert!(s.bound >= floor, "{} below the floor {floor}", s.bound);
            }
            assert!(certified_distance(&a, &b).unwrap() >= floor);
        }
        let line = spline(&[[0.0, 0.0, 0.0], [5.0, 0.0, 0.0]], 1);
        let cubic = spline(&WAVE[..4], 3);
        for c in [&line, &cubic] {
            assert_eq!(
                certified_distance(c, c).unwrap().to_bits(),
                certified_distance_floor(c).unwrap().to_bits()
            );
        }
        let far: Vec<[f64; 3]> = WAVE[..4].iter().map(|&[x, y, z]| [x + 1e9, y, z]).collect();
        let far = spline(&far, 3);
        let (here, there) = (
            certified_distance_floor(&cubic).unwrap(),
            certified_distance_floor(&far).unwrap(),
        );
        assert!(there <= here * 1.0001, "{there} against {here}");
        // what the bound refuses, the floor refuses under its own name
        let mut rational = cubic.clone();
        rational.non_rat_to_rat();
        let e = certified_distance_floor(&rational).unwrap_err();
        assert!(matches!(e, SolidError::InvalidInput { .. }), "{e}");
        assert_eq!(e.operation(), OP_FLOOR);
    }

    /// The wave against a copy with its last control point raised by 1 in z. That point's
    /// basis function is zero before its first knot (The NURBS Book, P2.1: `N_(i,p)` is zero
    /// outside `[u_i, u_(i+p+1))`), and the Bézier extraction forms each piece from the
    /// control points of its own span only, so the pieces before that knot are equal and
    /// their difference is 0. The largest coordinate of both nets in the first's frame is
    /// still the wave's (5, the last point's x), so the rounding terms are the wave's against
    /// itself: those spans' bound is `certified_distance` of the wave and itself, to the bit.
    /// The span inside the support holds the sampled gaps, and at its end, where both curves
    /// end on their last control points 1 apart, it holds 1.
    #[test]
    fn spans_outside_a_moved_control_points_support_are_at_rounding_level() {
        let c = spline(&WAVE, 3);
        let mut raised = WAVE;
        raised[5][2] += 1.0;
        let m = spline(&raised, 3);
        let alone = certified_distance(&c, &c).unwrap();
        let start = c.knots()[5];
        let spans = certified_distance_by_span(&c, &m).unwrap();
        let (outside, inside): (Vec<SpanDistance>, Vec<SpanDistance>) =
            spans.iter().partition(|s| s.to <= start);
        // six points of a cubic: interior knots 1/3 and 2/3, the support from 2/3 on
        assert_eq!(outside.len(), 2);
        assert_eq!(inside.len(), 1);
        for s in &outside {
            assert_eq!(
                s.bound.to_bits(),
                alone.to_bits(),
                "{} against {alone}",
                s.bound
            );
        }
        for s in &inside {
            assert!(s.bound > alone, "{} against {alone}", s.bound);
            for i in 0..=16 {
                let t = (s.from + (s.to - s.from) * f64::from(i) / 16.0).clamp(s.from, s.to);
                let (gap, slack) = sampled_gap(&c, &m, t);
                assert!(held(gap, slack, s.bound), "at {t}: {gap} past {}", s.bound);
            }
        }
        assert!(spans[spans.len() - 1].bound >= 1.0);
    }

    /// The refusals are `certified_distance`'s, in its order, under the new function's own
    /// name; `certified_distance` keeps its name.
    #[test]
    fn span_bounds_refuse_what_the_distance_refuses_under_their_own_name() {
        let c = spline(&WAVE, 3);
        let mut nan = WAVE;
        nan[2][0] = f64::NAN;
        let mut infinite = WAVE;
        infinite[3][1] = f64::INFINITY;
        let mut other = c.clone();
        other
            .reparam_to_interval(crate::nurbs::geom::Interval { ul: 0.0, ur: 2.0 })
            .unwrap();
        let mut rational = c.clone();
        rational.non_rat_to_rat();
        let flat_points = WAVE
            .iter()
            .map(|&[x, y, _]| CPoint::new(x, y, NOZ, NOW))
            .collect();
        let flat = Curve::new(flat_points, 3, c.knots().to_vec()).unwrap();
        let square = [
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [10.0, 10.0, 0.0],
            [0.0, 10.0, 0.0],
        ];
        let pw = square
            .iter()
            .chain(&square[..3])
            .map(|&[x, y, z]| CPoint::from_point(Vec3::new(x, y, z)))
            .collect();
        let periodic = crate::nurbs::knots::periodic_uniform(4, 3).unwrap();
        let closed = Curve::new(pw, 3, periodic).unwrap();
        let wild = Curve::new(c.cpts().to_vec(), usize::MAX, c.knots().to_vec()).unwrap();
        for bad in [
            spline(&nan, 3),
            spline(&infinite, 3),
            other,
            rational,
            flat,
            closed,
            wild,
        ] {
            for (x, y) in [(&c, &bad), (&bad, &c)] {
                let e = certified_distance_by_span(x, y).unwrap_err();
                assert!(matches!(e, SolidError::InvalidInput { .. }), "{e}");
                assert_eq!(e.operation(), OP_BY_SPAN);
                let e = certified_distance(x, y).unwrap_err();
                assert!(matches!(e, SolidError::InvalidInput { .. }), "{e}");
                assert_eq!(e.operation(), OP);
            }
        }
        // too far apart: each difference finite, its length not
        let a = spline(&[[8e307, 8e307, 0.0], [8e307, 8e307, 1.0]], 1);
        let b = spline(&[[-8e307, -8e307, 0.0], [-8e307, -8e307, 1.0]], 1);
        let e = certified_distance_by_span(&a, &b).unwrap_err();
        assert_eq!(
            e.query_failure(),
            Some(&QueryFailure::BoundOverflows),
            "{e}"
        );
        assert_eq!(e.operation(), OP_BY_SPAN);
        let e = certified_distance(&a, &b).unwrap_err();
        assert_eq!(
            e.query_failure(),
            Some(&QueryFailure::BoundOverflows),
            "{e}"
        );
        assert_eq!(e.operation(), OP);
    }

    /// Hostile numbers give an answer or an error, never a panic; an answer's spans chain and
    /// its bounds are finite and not negative.
    #[test]
    fn hostile_numbers_never_panic_the_span_bounds() {
        let big = f64::MAX;
        let tiny = f64::from_bits(1);
        let nets: [[[f64; 3]; 2]; 6] = [
            [[big, big, big], [-big, -big, -big]],
            [[big, 0.0, 0.0], [big, 0.0, 0.0]],
            [[tiny, -tiny, 0.0], [0.0, tiny, tiny]],
            [[0.0, 0.0, 0.0], [0.0, 0.0, 0.0]],
            [[1e300, -1e300, 1e300], [-1e-300, 1e-300, 0.0]],
            [[f64::NEG_INFINITY, 0.0, 0.0], [0.0, f64::NAN, 0.0]],
        ];
        let curves: Vec<Curve> = nets.iter().map(|n| spline(n, 1)).collect();
        let knots = [
            vec![0.0, 0.0, 1.0, 1.0],
            vec![big, big, big, big],
            vec![-big, -big, big, big],
            vec![1.0, 1.0, 0.0, 0.0],
            vec![0.0, 0.0, tiny, tiny],
            vec![0.0, 0.0],
            vec![f64::NAN, f64::NAN, 1.0, 1.0],
        ];
        let line = spline(&[[0.0, 0.0, 0.0], [1.0, 1.0, 1.0]], 1);
        let mut all = curves;
        for k in knots {
            all.push(Curve::new(line.cpts().to_vec(), 1, k).unwrap());
        }
        for x in &all {
            for y in &all {
                let Ok(spans) = certified_distance_by_span(x, y) else {
                    continue;
                };
                for s in &spans {
                    assert!(s.bound.is_finite() && s.bound >= 0.0, "{}", s.bound);
                }
                for w in spans.windows(2) {
                    assert_eq!(w[0].to, w[1].from);
                }
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
